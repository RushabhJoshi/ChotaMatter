use std::path::Path;
#[cfg(test)]
use std::sync::{Arc, Mutex};

use auto_launch::{
    AutoLaunch, AutoLaunchBuilder, LinuxLaunchMode, MacOSLaunchMode, WindowsEnableMode,
};

use crate::desktop::DesktopLifecycle;

pub const APP_NAME: &str = "ChotaMatter";

#[allow(dead_code)]
pub const DEV_MODE_SKIP_NOTICE: &str =
    "Autostart registration is skipped in debug builds unless --disableDevMode is passed.";

/// Narrow port abstracting OS-native login-item registration (`auto-launch 0.6` in production,
/// `InMemoryAutoLaunch` in tests).
pub trait AutoLaunchPort: Send + Sync {
    fn is_enabled(&self) -> Result<bool, String>;
    fn enable(&self) -> Result<(), String>;
    fn disable(&self) -> Result<(), String>;
}

/// Outcome of attempting to toggle login-item autostart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum AutostartUpdate {
    /// OS registration and `config.json` were updated to the returned state.
    Applied(bool),
    /// Skipped OS mutation because this is a debug build without `--disableDevMode`.
    SkippedDevMode,
}

impl AutostartUpdate {
    #[allow(dead_code)]
    pub const fn notice(self) -> Option<&'static str> {
        match self {
            Self::Applied(_) => None,
            Self::SkippedDevMode => Some(DEV_MODE_SKIP_NOTICE),
        }
    }
}

/// Returns `true` when OS autostart registration must be skipped (debug builds unless
/// `--disableDevMode` is explicitly passed).
#[allow(dead_code)]
pub const fn is_dev_mode_blocked(disable_dev_mode: bool, is_debug_build: bool) -> bool {
    is_debug_build && !disable_dev_mode
}

/// Returns `true` when OS autostart registration is blocked for the current build configuration.
#[allow(dead_code)]
pub const fn is_dev_mode_blocked_now(disable_dev_mode: bool) -> bool {
    is_dev_mode_blocked(disable_dev_mode, cfg!(debug_assertions))
}

/// Selects `SMAppService` for `.app` bundles on macOS (falling back to `LaunchAgent` when
/// unavailable), and `LaunchAgent` for standalone executables.
pub(crate) fn preferred_macos_launch_mode(app_path: &Path) -> MacOSLaunchMode {
    let normalized = app_path.to_string_lossy().replace('\\', "/");
    if normalized.contains(".app/Contents/MacOS/") || normalized.ends_with(".app") {
        MacOSLaunchMode::SMAppService
    } else {
        MacOSLaunchMode::LaunchAgent
    }
}

/// Production [`AutoLaunchPort`] adapter backed by `auto-launch 0.6`:
/// - macOS: `SMAppService` (macOS 13+ `.app` bundles) or `LaunchAgent` plist
/// - Windows: `windows-registry` `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run`
/// - Linux: XDG autostart `~/.config/autostart/*.desktop`
#[derive(Debug, Clone)]
pub struct SystemAutoLaunch {
    inner: AutoLaunch,
}

impl SystemAutoLaunch {
    pub fn for_current_exe() -> Result<Self, String> {
        let exe = std::env::current_exe()
            .map_err(|err| format!("Failed to resolve current executable path: {err}"))?;
        Self::new(APP_NAME, exe)
    }

    pub fn new(app_name: &str, app_path: impl AsRef<Path>) -> Result<Self, String> {
        let path = app_path.as_ref();
        let path_str = path
            .to_str()
            .ok_or_else(|| format!("Executable path is not valid UTF-8: {}", path.display()))?;
        let macos_mode = preferred_macos_launch_mode(path);
        let inner = build_auto_launch(app_name, path_str, macos_mode)
            .or_else(|err| {
                if cfg!(target_os = "macos") && macos_mode == MacOSLaunchMode::SMAppService {
                    build_auto_launch(app_name, path_str, MacOSLaunchMode::LaunchAgent)
                } else {
                    Err(err)
                }
            })
            .map_err(|err| format!("Failed to configure OS autostart: {err}"))?;
        Ok(Self { inner })
    }
}

fn build_auto_launch(
    app_name: &str,
    app_path: &str,
    macos_mode: MacOSLaunchMode,
) -> auto_launch::Result<AutoLaunch> {
    AutoLaunchBuilder::new()
        .set_app_name(app_name)
        .set_app_path(app_path)
        .set_macos_launch_mode(macos_mode)
        .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
        .set_linux_launch_mode(LinuxLaunchMode::XdgAutostart)
        .build()
}

impl AutoLaunchPort for SystemAutoLaunch {
    fn is_enabled(&self) -> Result<bool, String> {
        self.inner
            .is_enabled()
            .map_err(|err| format!("Failed to query OS autostart status: {err}"))
    }

    fn enable(&self) -> Result<(), String> {
        self.inner
            .enable()
            .map_err(|err| format!("Failed to enable OS autostart: {err}"))
    }

    fn disable(&self) -> Result<(), String> {
        self.inner
            .disable()
            .map_err(|err| format!("Failed to disable OS autostart: {err}"))
    }
}

impl DesktopLifecycle {
    /// Queries the live OS login-item status without mutating OS registration, updating the
    /// in-memory `autostart` field to reflect external OS changes.
    pub fn refresh_autostart_status(&mut self, port: &dyn AutoLaunchPort) -> Result<bool, String> {
        let enabled = port.is_enabled()?;
        let mut next = self.settings().clone();
        next.autostart = enabled;
        self.update_settings(next);
        Ok(enabled)
    }

    /// Startup alias for [`Self::refresh_autostart_status`]: syncs live OS state into memory
    /// without mutating host OS login items.
    pub fn sync_autostart_from_os(&mut self, port: &dyn AutoLaunchPort) -> Result<bool, String> {
        self.refresh_autostart_status(port)
    }

    /// Updates OS autostart registration and persists `autostart` in `config.json` using the
    /// current build's debug-build guard.
    #[allow(dead_code)]
    pub fn set_autostart(
        &mut self,
        enabled: bool,
        port: &dyn AutoLaunchPort,
    ) -> Result<AutostartUpdate, String> {
        self.set_autostart_with_mode(enabled, port, cfg!(debug_assertions))
    }

    /// Updates OS autostart registration and persists `autostart` in `config.json`.
    ///
    /// - In debug builds without `--disableDevMode`, skips both OS mutation and persistence and
    ///   returns [`AutostartUpdate::SkippedDevMode`].
    /// - If the OS call fails, refuses to persist and returns the OS error.
    /// - If persisting `config.json` fails after the OS call succeeds, rolls back both the
    ///   in-memory setting and the OS registration before returning the persistence error.
    pub fn set_autostart_with_mode(
        &mut self,
        enabled: bool,
        port: &dyn AutoLaunchPort,
        is_debug_build: bool,
    ) -> Result<AutostartUpdate, String> {
        if is_dev_mode_blocked(self.disable_dev_mode(), is_debug_build) {
            return Ok(AutostartUpdate::SkippedDevMode);
        }

        let previous = self.settings().autostart;
        if enabled {
            port.enable()?;
        } else {
            port.disable()?;
        }

        let mut next = self.settings().clone();
        next.autostart = enabled;
        self.update_settings(next);

        if let Err(save_err) = self.save_settings() {
            let mut reverted = self.settings().clone();
            reverted.autostart = previous;
            self.update_settings(reverted);

            let rollback = if previous {
                port.enable()
            } else {
                port.disable()
            };
            return match rollback {
                Ok(()) => Err(save_err),
                Err(rollback_err) => Err(format!(
                    "{save_err} (rollback of OS autostart also failed: {rollback_err})"
                )),
            };
        }

        Ok(AutostartUpdate::Applied(enabled))
    }
}

#[cfg(test)]
#[derive(Debug, Default)]
struct InMemoryAutoLaunchState {
    enabled: bool,
    enable_calls: usize,
    disable_calls: usize,
    is_enabled_calls: usize,
    fail_enable: Option<String>,
    fail_disable: Option<String>,
    fail_is_enabled: Option<String>,
}

/// In-memory fake [`AutoLaunchPort`] for unit tests so `cargo test` never touches host OS login
/// items.
#[cfg(test)]
#[derive(Debug, Default, Clone)]
pub struct InMemoryAutoLaunch {
    state: Arc<Mutex<InMemoryAutoLaunchState>>,
}

#[cfg(test)]
impl InMemoryAutoLaunch {
    pub fn new(initial_enabled: bool) -> Self {
        Self {
            state: Arc::new(Mutex::new(InMemoryAutoLaunchState {
                enabled: initial_enabled,
                ..Default::default()
            })),
        }
    }

    pub fn set_external_state(&self, enabled: bool) {
        self.state.lock().expect("lock").enabled = enabled;
    }

    pub fn is_enabled_state(&self) -> bool {
        self.state.lock().expect("lock").enabled
    }

    pub fn enable_calls(&self) -> usize {
        self.state.lock().expect("lock").enable_calls
    }

    pub fn disable_calls(&self) -> usize {
        self.state.lock().expect("lock").disable_calls
    }

    pub fn is_enabled_calls(&self) -> usize {
        self.state.lock().expect("lock").is_enabled_calls
    }

    pub fn set_fail_enable(&self, err: Option<&str>) {
        self.state.lock().expect("lock").fail_enable = err.map(ToOwned::to_owned);
    }

    pub fn set_fail_disable(&self, err: Option<&str>) {
        self.state.lock().expect("lock").fail_disable = err.map(ToOwned::to_owned);
    }

    pub fn set_fail_is_enabled(&self, err: Option<&str>) {
        self.state.lock().expect("lock").fail_is_enabled = err.map(ToOwned::to_owned);
    }
}

#[cfg(test)]
impl AutoLaunchPort for InMemoryAutoLaunch {
    fn is_enabled(&self) -> Result<bool, String> {
        let mut state = self.state.lock().expect("lock");
        state.is_enabled_calls += 1;
        if let Some(err) = state.fail_is_enabled.clone() {
            return Err(err);
        }
        Ok(state.enabled)
    }

    fn enable(&self) -> Result<(), String> {
        let mut state = self.state.lock().expect("lock");
        state.enable_calls += 1;
        if let Some(err) = state.fail_enable.clone() {
            return Err(err);
        }
        state.enabled = true;
        Ok(())
    }

    fn disable(&self) -> Result<(), String> {
        let mut state = self.state.lock().expect("lock");
        state.disable_calls += 1;
        if let Some(err) = state.fail_disable.clone() {
            return Err(err);
        }
        state.enabled = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::desktop::{CliArgs, DataDir, DesktopLifecycle};

    use super::*;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chotamatter-autostart-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn dev_mode_blocks_only_debug_builds_without_disable_dev_mode_flag() {
        assert!(is_dev_mode_blocked(false, true));
        assert!(!is_dev_mode_blocked(true, true));
        assert!(!is_dev_mode_blocked(false, false));
        assert!(!is_dev_mode_blocked(true, false));
    }

    #[test]
    fn autostart_defaults_to_false_and_skips_os_mutation_in_debug_build() {
        let root = temp_dir("dev-skip");
        let data_dir = DataDir::from_custom(&root);
        let mut lifecycle = DesktopLifecycle::load(Some(data_dir.clone()), &CliArgs::default())
            .expect("load lifecycle");
        assert!(!lifecycle.settings().autostart);

        let fake = InMemoryAutoLaunch::new(false);
        let outcome = lifecycle
            .set_autostart_with_mode(true, &fake, true)
            .expect("dev skip returns ok");
        assert_eq!(outcome, AutostartUpdate::SkippedDevMode);
        assert_eq!(outcome.notice(), Some(DEV_MODE_SKIP_NOTICE));
        assert_eq!(fake.enable_calls(), 0);
        assert_eq!(fake.disable_calls(), 0);
        assert!(!fake.is_enabled_state());
        assert!(!lifecycle.settings().autostart);
        assert!(!data_dir.config_path().exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn autostart_enable_and_disable_update_os_and_persist_when_allowed() {
        let root = temp_dir("enable-disable");
        let data_dir = DataDir::from_custom(&root);
        let cli_disable_dev = CliArgs {
            disable_dev_mode: true,
            ..CliArgs::default()
        };
        let mut lifecycle = DesktopLifecycle::load(Some(data_dir.clone()), &cli_disable_dev)
            .expect("load lifecycle");
        let fake = InMemoryAutoLaunch::new(false);

        let enabled = lifecycle
            .set_autostart_with_mode(true, &fake, true)
            .expect("enable with --disableDevMode");
        assert_eq!(enabled, AutostartUpdate::Applied(true));
        assert_eq!(enabled.notice(), None);
        assert!(fake.is_enabled_state());
        assert_eq!(fake.enable_calls(), 1);
        assert!(lifecycle.settings().autostart);

        let reloaded = DesktopLifecycle::load(Some(data_dir.clone()), &CliArgs::default())
            .expect("reload after enable");
        assert!(reloaded.settings().autostart);

        // Release build allows disabling without --disableDevMode.
        let mut release_lifecycle = reloaded;
        let disabled = release_lifecycle
            .set_autostart_with_mode(false, &fake, false)
            .expect("disable in release mode");
        assert_eq!(disabled, AutostartUpdate::Applied(false));
        assert!(!fake.is_enabled_state());
        assert_eq!(fake.disable_calls(), 1);
        assert!(!release_lifecycle.settings().autostart);

        let reloaded_after_disable = DesktopLifecycle::load(Some(data_dir), &CliArgs::default())
            .expect("reload after disable");
        assert!(!reloaded_after_disable.settings().autostart);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sync_autostart_reflects_external_os_changes_without_mutating_os() {
        let mut lifecycle = DesktopLifecycle::empty(None);
        let fake = InMemoryAutoLaunch::new(true);

        let initial = lifecycle
            .sync_autostart_from_os(&fake)
            .expect("initial sync");
        assert!(initial);
        assert!(lifecycle.settings().autostart);
        assert_eq!(fake.is_enabled_calls(), 1);
        assert_eq!(fake.enable_calls(), 0);
        assert_eq!(fake.disable_calls(), 0);

        // External change (e.g., user disabled in OS System Settings / Startup Apps).
        fake.set_external_state(false);
        let refreshed = lifecycle
            .refresh_autostart_status(&fake)
            .expect("refresh after external disable");
        assert!(!refreshed);
        assert!(!lifecycle.settings().autostart);
        assert_eq!(fake.is_enabled_calls(), 2);
        assert_eq!(fake.enable_calls(), 0);
        assert_eq!(fake.disable_calls(), 0);

        fake.set_fail_is_enabled(Some("permission denied"));
        let err = lifecycle
            .refresh_autostart_status(&fake)
            .expect_err("query error surfaces cleanly");
        assert!(err.contains("permission denied"), "unexpected err: {err}");
    }

    #[test]
    fn os_error_refuses_persistence_and_preserves_prior_state() {
        let root = temp_dir("os-error");
        let data_dir = DataDir::from_custom(&root);
        let mut lifecycle = DesktopLifecycle::load(Some(data_dir.clone()), &CliArgs::default())
            .expect("load lifecycle");
        let fake = InMemoryAutoLaunch::new(false);

        fake.set_fail_enable(Some("launchd rejected request"));
        let err = lifecycle
            .set_autostart_with_mode(true, &fake, false)
            .expect_err("enable failure surfaces");
        assert!(err.contains("launchd rejected request"), "err: {err}");
        assert!(!lifecycle.settings().autostart);
        assert!(!fake.is_enabled_state());
        assert!(!data_dir.config_path().exists());

        // Succeed once, then fail disable.
        fake.set_fail_enable(None);
        lifecycle
            .set_autostart_with_mode(true, &fake, false)
            .expect("enable succeeds");
        fake.set_fail_disable(Some("registry read-only"));
        let disable_err = lifecycle
            .set_autostart_with_mode(false, &fake, false)
            .expect_err("disable failure surfaces");
        assert!(
            disable_err.contains("registry read-only"),
            "err: {disable_err}"
        );
        assert!(lifecycle.settings().autostart);
        assert!(fake.is_enabled_state());

        let reloaded = DesktopLifecycle::load(Some(data_dir), &CliArgs::default())
            .expect("reload after failed disable");
        assert!(reloaded.settings().autostart);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn config_save_failure_rolls_back_os_registration_and_in_memory_state() {
        let root = temp_dir("save-rollback");
        let data_dir = DataDir::from_custom(&root);
        // Replace config.json path with a directory so save_settings() deterministically fails.
        std::fs::create_dir_all(data_dir.config_path()).expect("create blocking dir");

        let mut lifecycle = DesktopLifecycle::empty(Some(data_dir));
        let fake = InMemoryAutoLaunch::new(false);

        let err = lifecycle
            .set_autostart_with_mode(true, &fake, false)
            .expect_err("save error surfaces");
        assert!(!err.is_empty());
        assert_eq!(fake.enable_calls(), 1);
        assert_eq!(fake.disable_calls(), 1, "rollback must call disable()");
        assert!(!fake.is_enabled_state());
        assert!(!lifecycle.settings().autostart);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn system_auto_launch_builds_without_mutating_host_login_items() {
        assert_eq!(
            preferred_macos_launch_mode(Path::new(
                "/Applications/ChotaMatter.app/Contents/MacOS/ChotaMatter"
            )),
            MacOSLaunchMode::SMAppService
        );
        assert_eq!(
            preferred_macos_launch_mode(Path::new("/usr/local/bin/chotamatter")),
            MacOSLaunchMode::LaunchAgent
        );

        let adapter = SystemAutoLaunch::new(APP_NAME, "/tmp/nonexistent-chotamatter-bin")
            .expect("build SystemAutoLaunch");
        // Constructing the adapter does not touch OS login items.
        assert_eq!(adapter.inner.get_app_name(), APP_NAME);
        assert_eq!(
            adapter.inner.get_app_path(),
            "/tmp/nonexistent-chotamatter-bin"
        );
    }
}
