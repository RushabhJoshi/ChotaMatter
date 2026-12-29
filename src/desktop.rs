use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use clap::{ArgAction, Parser, error::ErrorKind};
use gpui_kit::WindowDecorations;
use serde::{Deserialize, Deserializer, Serialize};

use crate::servers::{
    CredentialScope, default_data_dir, load_desktop_settings, save_desktop_settings,
};

pub const MIN_ZOOM_FACTOR: f64 = 0.5;
pub const MAX_ZOOM_FACTOR: f64 = 2.0;
pub const DEFAULT_ZOOM_FACTOR: f64 = 1.0;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliArgs {
    pub data_dir: Option<PathBuf>,
    pub disable_dev_mode: bool,
    pub fullscreen: bool,
    pub deep_link_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliOutcome {
    Run(CliArgs),
    Exit { output: String, code: i32 },
}

#[derive(Debug, Parser)]
#[command(
    name = "ChotaMatter",
    version,
    about = "Native desktop client for Mattermost servers",
    disable_version_flag = true,
    disable_help_flag = true
)]
struct RawCliArgs {
    /// Override the local Data Directory for config, bounds, IPC, and credentials
    #[arg(
        short = 'd',
        long = "dataDir",
        visible_alias = "data-dir",
        value_name = "DIR"
    )]
    data_dir: Option<PathBuf>,

    /// Disable development-mode behavior even in debug builds
    #[arg(
        short = 'p',
        long = "disableDevMode",
        visible_alias = "disable-dev-mode"
    )]
    disable_dev_mode: bool,

    /// Start the main window in fullscreen mode
    #[arg(short = 'f', long = "fullscreen")]
    fullscreen: bool,

    /// Print version
    #[arg(short = 'v', long = "version", action = ArgAction::Version)]
    version: Option<bool>,

    /// Print help
    #[arg(short = 'h', long = "help", action = ArgAction::Help)]
    help: Option<bool>,

    /// Optional mattermost:// or mattermost-dev:// deep link URL
    #[arg(value_name = "URL")]
    deep_link_url: Option<String>,
}

pub fn is_supported_deep_link_url(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix("mattermost://") {
        rest
    } else if let Some(rest) = lower.strip_prefix("mattermost-dev://") {
        rest
    } else {
        return false;
    };
    !rest.is_empty()
        && !value
            .chars()
            .any(|c| c.is_ascii_whitespace() || c.is_control())
}

fn filter_known_cli_args(raw_args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut iter = raw_args.into_iter();
    let mut filtered = Vec::new();
    let mut deep_link: Option<OsString> = None;
    let mut after_double_dash = false;

    if let Some(program) = iter.next() {
        filtered.push(program);
    }

    while let Some(arg) = iter.next() {
        if let Some(text) = arg.to_str() {
            if after_double_dash {
                if deep_link.is_none() && is_supported_deep_link_url(text) {
                    deep_link = Some(arg);
                }
                continue;
            }

            if text == "--" {
                after_double_dash = true;
                continue;
            }

            if matches!(text, "--dataDir" | "--data-dir" | "-d") {
                filtered.push(arg);
                if let Some(value) = iter.next() {
                    filtered.push(value);
                }
                continue;
            }

            if text.starts_with("--dataDir=")
                || text.starts_with("--data-dir=")
                || is_short_value_flag(text)
            {
                filtered.push(arg);
                continue;
            }

            if matches!(
                text,
                "--disableDevMode"
                    | "--disable-dev-mode"
                    | "-p"
                    | "--fullscreen"
                    | "-f"
                    | "--version"
                    | "-v"
                    | "--help"
                    | "-h"
            ) {
                filtered.push(arg);
                continue;
            }

            if is_known_short_cluster(text) {
                let needs_value = takes_separate_value_in_short_cluster(text);
                filtered.push(arg);
                if needs_value && let Some(value) = iter.next() {
                    filtered.push(value);
                }
                continue;
            }

            if is_supported_deep_link_url(text) {
                if deep_link.is_none() {
                    deep_link = Some(arg);
                }
            }
        }
    }

    if let Some(url) = deep_link {
        filtered.push(OsString::from("--"));
        filtered.push(url);
    }

    filtered
}

fn is_short_value_flag(text: &str) -> bool {
    text.starts_with("-d=") || text.starts_with("-d/") || text.starts_with("-d\\")
}

fn is_known_short_cluster(text: &str) -> bool {
    let Some(chars) = text.strip_prefix('-') else {
        return false;
    };
    if chars.is_empty() || chars.starts_with('-') {
        return false;
    }
    let mut iter = chars.chars();
    while let Some(ch) = iter.next() {
        match ch {
            'p' | 'f' | 'v' | 'h' => {}
            'd' => {
                let rest = iter.as_str();
                return rest.is_empty()
                    || rest.starts_with('=')
                    || rest.starts_with('/')
                    || rest.starts_with('\\');
            }
            _ => return false,
        }
    }
    true
}

fn takes_separate_value_in_short_cluster(text: &str) -> bool {
    let Some(chars) = text.strip_prefix('-') else {
        return false;
    };
    chars.ends_with('d') && !chars[..chars.len() - 1].contains('d')
}

pub fn parse_cli_args<I, T>(args: I) -> CliOutcome
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let filtered = filter_known_cli_args(args.into_iter().map(Into::into));
    match RawCliArgs::try_parse_from(filtered) {
        Ok(parsed) => CliOutcome::Run(CliArgs {
            data_dir: parsed.data_dir,
            disable_dev_mode: parsed.disable_dev_mode,
            fullscreen: parsed.fullscreen,
            deep_link_url: parsed.deep_link_url,
        }),
        Err(err) => {
            let code = match err.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => 0,
                _ => err.exit_code(),
            };
            CliOutcome::Exit {
                output: err.render().to_string(),
                code,
            }
        }
    }
}

/// Deterministic 64-bit FNV-1a lowercase hex digest (stable across Rust versions).
pub(crate) fn fnv1a_64_hex(bytes: &[u8]) -> String {
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}")
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn canonicalize_data_dir_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let normalized = normalize_lexical(&abs);
    if let Ok(canonical) = std::fs::canonicalize(&normalized) {
        return canonical;
    }

    let mut ancestor = normalized.clone();
    let mut tail = Vec::new();
    while let Some(name) = ancestor.file_name().map(OsString::from) {
        tail.push(name);
        if !ancestor.pop() {
            break;
        }
        if let Ok(mut canonical) = std::fs::canonicalize(&ancestor) {
            for part in tail.into_iter().rev() {
                canonical.push(part);
            }
            return canonical;
        }
    }
    normalized
}

/// Local **Data Directory** scoping `config.json`, `bounds-info.json`, IPC, and credentials
/// (`ADR-0005`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDir {
    path: PathBuf,
    is_custom: bool,
    profile_hash: Option<String>,
}

impl DataDir {
    pub fn default_dir() -> Result<Self, String> {
        Ok(Self {
            path: default_data_dir()?,
            is_custom: false,
            profile_hash: None,
        })
    }

    pub fn from_custom(path: impl Into<PathBuf>) -> Self {
        let canonical = canonicalize_data_dir_path(&path.into());
        let profile_hash = fnv1a_64_hex(canonical.as_os_str().as_encoded_bytes());
        Self {
            path: canonical,
            is_custom: true,
            profile_hash: Some(profile_hash),
        }
    }

    pub fn resolve(cli_data_dir: Option<&Path>) -> Result<Self, String> {
        match cli_data_dir {
            Some(path) => Ok(Self::from_custom(path)),
            None => Self::default_dir(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(test)]
    pub fn is_custom(&self) -> bool {
        self.is_custom
    }

    pub fn config_path(&self) -> PathBuf {
        self.path.join("config.json")
    }

    pub fn bounds_info_path(&self) -> PathBuf {
        self.path.join("bounds-info.json")
    }

    pub fn profile_hash(&self) -> Option<&str> {
        self.profile_hash.as_deref()
    }

    pub fn credential_scope(&self) -> CredentialScope {
        match &self.profile_hash {
            Some(hash) => CredentialScope::Profile(hash.clone()),
            None => CredentialScope::Default,
        }
    }
}

pub const fn default_minimize_to_tray() -> bool {
    cfg!(not(target_os = "linux"))
}

pub const fn default_show_tray_icon() -> bool {
    true
}

pub const fn default_show_unread_badge() -> bool {
    true
}

/// Preferred icon color theme for the **System Tray** icon.
///
/// Matches upstream `mattermost/desktop` values (`use_system`, `light`, `dark`).
/// On macOS, template rendering ignores this preference and lets AppKit tint the icon.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrayIconTheme {
    #[default]
    #[serde(alias = "useSystem", alias = "UseSystem")]
    UseSystem,
    #[serde(alias = "Light")]
    Light,
    #[serde(alias = "Dark")]
    Dark,
}

pub const fn default_zoom_factor() -> f64 {
    DEFAULT_ZOOM_FACTOR
}

pub fn clamp_zoom_factor(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(MIN_ZOOM_FACTOR, MAX_ZOOM_FACTOR)
    } else {
        DEFAULT_ZOOM_FACTOR
    }
}

fn deserialize_zoom_factor<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = f64::deserialize(deserializer)?;
    Ok(clamp_zoom_factor(raw))
}

/// Local, machine-only **Desktop Settings** stored at the top level of `config.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DesktopSettings {
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub hide_on_start: bool,
    #[serde(default)]
    pub start_in_fullscreen: bool,
    #[serde(default)]
    pub use_native_title_bar: bool,
    #[serde(default = "default_minimize_to_tray")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_show_tray_icon")]
    pub show_tray_icon: bool,
    #[serde(default)]
    pub tray_icon_theme: TrayIconTheme,
    #[serde(default = "default_show_unread_badge")]
    pub show_unread_badge: bool,
    #[serde(default)]
    pub always_minimize: bool,
    #[serde(default)]
    pub always_close: bool,
    #[serde(
        default = "default_zoom_factor",
        deserialize_with = "deserialize_zoom_factor"
    )]
    pub zoom_factor: f64,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            autostart: false,
            hide_on_start: false,
            start_in_fullscreen: false,
            use_native_title_bar: false,
            minimize_to_tray: default_minimize_to_tray(),
            show_tray_icon: default_show_tray_icon(),
            tray_icon_theme: TrayIconTheme::UseSystem,
            show_unread_badge: default_show_unread_badge(),
            always_minimize: false,
            always_close: false,
            zoom_factor: DEFAULT_ZOOM_FACTOR,
        }
    }
}

impl DesktopSettings {
    pub fn normalized(mut self) -> Self {
        self.zoom_factor = clamp_zoom_factor(self.zoom_factor);
        self
    }

    /// Returns whether the **System Tray** icon should be shown on the current OS.
    /// Windows always forces the tray icon on (matching upstream `shouldShowTrayIcon()`).
    #[allow(dead_code)]
    pub const fn effective_show_tray_icon(&self) -> bool {
        self.show_tray_icon || cfg!(target_os = "windows")
    }
}

/// Sans-I/O coordinator foundation for Section 3.3 window management and app lifecycle.
#[derive(Debug, Clone)]
pub struct DesktopLifecycle {
    data_dir: Option<DataDir>,
    settings: DesktopSettings,
    startup_use_native_title_bar: bool,
    disable_dev_mode: bool,
    cli_fullscreen: bool,
    pending_deep_link: Option<String>,
}

impl DesktopLifecycle {
    pub fn load(data_dir: Option<DataDir>, cli: &CliArgs) -> Result<Self, String> {
        let settings = match data_dir.as_ref() {
            Some(dir) => load_desktop_settings(&dir.config_path())?,
            None => DesktopSettings::default(),
        };
        let startup_use_native_title_bar = settings.use_native_title_bar;
        Ok(Self {
            data_dir,
            settings,
            startup_use_native_title_bar,
            disable_dev_mode: cli.disable_dev_mode,
            cli_fullscreen: cli.fullscreen,
            pending_deep_link: cli.deep_link_url.clone(),
        })
    }

    pub fn load_or_default(data_dir: Option<DataDir>, cli: &CliArgs) -> (Self, Option<String>) {
        match Self::load(data_dir.clone(), cli) {
            Ok(lifecycle) => (lifecycle, None),
            Err(err) => {
                let lifecycle = Self {
                    data_dir,
                    settings: DesktopSettings::default(),
                    startup_use_native_title_bar: false,
                    disable_dev_mode: cli.disable_dev_mode,
                    cli_fullscreen: cli.fullscreen,
                    pending_deep_link: cli.deep_link_url.clone(),
                };
                (lifecycle, Some(err))
            }
        }
    }

    #[cfg(test)]
    pub fn empty(data_dir: Option<DataDir>) -> Self {
        Self {
            data_dir,
            settings: DesktopSettings::default(),
            startup_use_native_title_bar: false,
            disable_dev_mode: false,
            cli_fullscreen: false,
            pending_deep_link: None,
        }
    }

    pub fn window_decorations_for_linux(use_native_title_bar: bool) -> WindowDecorations {
        if use_native_title_bar {
            WindowDecorations::Server
        } else {
            WindowDecorations::Client
        }
    }

    pub fn window_decorations(&self) -> Option<WindowDecorations> {
        if cfg!(target_os = "linux") {
            Some(Self::window_decorations_for_linux(
                self.startup_use_native_title_bar,
            ))
        } else {
            None
        }
    }

    #[cfg(test)]
    pub fn startup_use_native_title_bar(&self) -> bool {
        self.startup_use_native_title_bar
    }

    pub fn requires_restart_for_title_bar(&self) -> bool {
        self.settings.use_native_title_bar != self.startup_use_native_title_bar
    }

    pub fn data_dir(&self) -> Option<&DataDir> {
        self.data_dir.as_ref()
    }

    pub fn config_path(&self) -> Option<PathBuf> {
        self.data_dir.as_ref().map(DataDir::config_path)
    }

    pub fn bounds_info_path(&self) -> Option<PathBuf> {
        self.data_dir.as_ref().map(DataDir::bounds_info_path)
    }

    pub fn credential_scope(&self) -> CredentialScope {
        self.data_dir
            .as_ref()
            .map(DataDir::credential_scope)
            .unwrap_or_default()
    }

    pub fn settings(&self) -> &DesktopSettings {
        &self.settings
    }

    pub fn disable_dev_mode(&self) -> bool {
        self.disable_dev_mode
    }

    pub fn cli_fullscreen(&self) -> bool {
        self.cli_fullscreen
    }

    pub fn pending_deep_link(&self) -> Option<&str> {
        self.pending_deep_link.as_deref()
    }

    pub fn take_pending_deep_link(&mut self) -> Option<String> {
        self.pending_deep_link.take()
    }

    pub fn update_settings(&mut self, next: DesktopSettings) {
        self.settings = next.normalized();
    }

    pub fn save_settings(&self) -> Result<(), String> {
        if let Some(path) = self.config_path() {
            save_desktop_settings(&path, &self.settings)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::servers::{
        InMemoryCredentialStore, RuntimeConfig, ServerConfigEntry, ServerRuntime, load_config,
        save_config,
    };

    use super::*;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chotamatter-desktop-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn parse(args: &[&str]) -> CliOutcome {
        parse_cli_args(args.iter().copied())
    }

    #[test]
    fn cli_parses_flags_aliases_and_deep_link_ignoring_unknown_os_flags() {
        assert_eq!(
            parse(&[
                "chotamatter",
                "--ozone-platform=wayland",
                "-psn_0_12345",
                "--dataDir",
                "/tmp/profile-a",
                "--disable-dev-mode",
                "-f",
                "mattermost://team/channels/town-square",
            ]),
            CliOutcome::Run(CliArgs {
                data_dir: Some(PathBuf::from("/tmp/profile-a")),
                disable_dev_mode: true,
                fullscreen: true,
                deep_link_url: Some("mattermost://team/channels/town-square".to_string()),
            })
        );
    }

    #[test]
    fn cli_supports_short_clusters_equals_syntax_and_dev_deep_link() {
        assert_eq!(
            parse(&[
                "chotamatter",
                "--data-dir=/tmp/profile-b",
                "--disableDevMode",
                "--fullscreen",
                "MATTERMOST-DEV://open/channel",
            ]),
            CliOutcome::Run(CliArgs {
                data_dir: Some(PathBuf::from("/tmp/profile-b")),
                disable_dev_mode: true,
                fullscreen: true,
                deep_link_url: Some("MATTERMOST-DEV://open/channel".to_string()),
            })
        );

        assert_eq!(
            parse(&["chotamatter", "-fp", "-d/tmp/profile-c"]),
            CliOutcome::Run(CliArgs {
                data_dir: Some(PathBuf::from("/tmp/profile-c")),
                disable_dev_mode: true,
                fullscreen: true,
                deep_link_url: None,
            })
        );

        assert_eq!(
            parse(&["chotamatter", "-pfd", "/tmp/profile-d", "--dark-mode"]),
            CliOutcome::Run(CliArgs {
                data_dir: Some(PathBuf::from("/tmp/profile-d")),
                disable_dev_mode: true,
                fullscreen: true,
                deep_link_url: None,
            })
        );

        // Non-deep-link positional args and unknown short flags starting with -d are ignored.
        assert_eq!(
            parse(&[
                "chotamatter",
                "-dark",
                "https://example.com",
                "mattermost://"
            ]),
            CliOutcome::Run(CliArgs::default())
        );
    }

    #[test]
    fn cli_version_and_help_exit_zero_and_missing_datadir_exits_nonzero() {
        for flag in ["-v", "--version"] {
            match parse(&["chotamatter", flag]) {
                CliOutcome::Exit { output, code } => {
                    assert_eq!(code, 0, "expected exit 0 for {flag}");
                    assert!(
                        output.contains(env!("CARGO_PKG_VERSION")),
                        "expected version in output for {flag}: {output}"
                    );
                }
                other => panic!("expected exit for {flag}, got {other:?}"),
            }
        }

        for flag in ["-h", "--help"] {
            match parse(&["chotamatter", flag]) {
                CliOutcome::Exit { output, code } => {
                    assert_eq!(code, 0, "expected exit 0 for {flag}");
                    assert!(
                        output.contains("--dataDir"),
                        "expected --dataDir in help output for {flag}: {output}"
                    );
                }
                other => panic!("expected exit for {flag}, got {other:?}"),
            }
        }

        match parse(&["chotamatter", "--dataDir"]) {
            CliOutcome::Exit { code, .. } => assert_ne!(code, 0),
            other => panic!("expected nonzero exit for missing --dataDir value, got {other:?}"),
        }
    }

    #[test]
    fn fnv1a_64_hex_matches_known_reference_vectors() {
        assert_eq!(fnv1a_64_hex(b""), "cbf29ce484222325");
        assert_eq!(fnv1a_64_hex(b"a"), "af63dc4c8601ec8c");
        assert_eq!(fnv1a_64_hex(b"foobar"), "85944171f73967e8");
    }

    #[test]
    fn data_dir_resolves_canonical_isolated_profiles_and_default_scope() {
        let default_dir = DataDir::default_dir().expect("default dir");
        assert!(!default_dir.is_custom());
        assert_eq!(default_dir.profile_hash(), None);
        assert_eq!(default_dir.credential_scope(), CredentialScope::Default);
        assert_eq!(
            default_dir.config_path(),
            default_dir.path().join("config.json")
        );
        assert_eq!(
            default_dir.bounds_info_path(),
            default_dir.path().join("bounds-info.json")
        );

        let root = temp_dir("datadir");
        let direct = DataDir::from_custom(root.join("nested").join("profile"));
        let dotted = DataDir::from_custom(root.join("nested").join("x").join("..").join("profile"));
        let other = DataDir::from_custom(root.join("other-profile"));

        assert!(direct.is_custom());
        assert_eq!(direct.path(), dotted.path());
        assert_eq!(direct.profile_hash(), dotted.profile_hash());
        assert_ne!(direct.profile_hash(), other.profile_hash());
        let hash = direct.profile_hash().expect("custom profile hash");
        assert_eq!(hash.len(), 16);
        assert_eq!(
            direct.credential_scope(),
            CredentialScope::Profile(hash.to_string())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn custom_data_dir_server_runtime_skips_legacy_migration_and_preserves_default() {
        let root = temp_dir("runtime-isolation");
        let custom_dir = DataDir::from_custom(root.join("profile-a"));
        let shared_default_creds = InMemoryCredentialStore::with_scope(CredentialScope::Default);
        shared_default_creds.set_legacy_session("https://legacy.example.com", "legacy-tok");

        let custom_creds = shared_default_creds.share_with_scope(custom_dir.credential_scope());
        let (rt, _effects) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(custom_dir.config_path())),
            Box::new(custom_creds),
        )
        .expect("open custom runtime");
        assert_eq!(
            rt.active_server_id(),
            None,
            "custom profile must not migrate legacy"
        );
        assert!(
            shared_default_creds.stored_account_keys().is_empty(),
            "custom profile must not write keyring entries during open"
        );

        let default_dir = DataDir::from_custom(root.join("default-sim"));
        let default_cfg = default_dir.config_path();
        let (default_rt, _) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(default_cfg)),
            Box::new(shared_default_creds.clone()),
        )
        .expect("open default runtime");
        assert_eq!(
            default_rt
                .active_server()
                .expect("default scope migrates legacy")
                .url,
            "https://legacy.example.com"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_config_json_deserializes_with_defaults_and_roundtrips_without_data_loss() {
        let root = temp_dir("config-roundtrip");
        let cfg_path = root.join("config.json");
        let legacy_json = r#"{
            "version": 4,
            "servers": [
                {
                    "id": "srv-1",
                    "name": "Acme",
                    "url": "https://mm.acme.example/",
                    "order": 0
                }
            ],
            "last_active_server": 0,
            "view_limit": 20
        }"#;
        std::fs::write(&cfg_path, legacy_json).expect("write legacy config");

        let data_dir = DataDir::from_custom(&root);
        let cli = CliArgs {
            data_dir: Some(root.clone()),
            disable_dev_mode: true,
            fullscreen: true,
            deep_link_url: Some("mattermost://team/ch".to_string()),
        };
        let mut lifecycle = DesktopLifecycle::load(Some(data_dir), &cli).expect("load lifecycle");
        assert_eq!(
            lifecycle.settings(),
            &DesktopSettings {
                autostart: false,
                hide_on_start: false,
                start_in_fullscreen: false,
                use_native_title_bar: false,
                minimize_to_tray: cfg!(not(target_os = "linux")),
                always_minimize: false,
                always_close: false,
                zoom_factor: 1.0,
                show_tray_icon: true,
                tray_icon_theme: TrayIconTheme::UseSystem,
                show_unread_badge: true,
            }
        );
        assert!(lifecycle.disable_dev_mode());
        assert!(lifecycle.cli_fullscreen());
        assert_eq!(
            lifecycle.take_pending_deep_link().as_deref(),
            Some("mattermost://team/ch")
        );
        assert_eq!(lifecycle.pending_deep_link(), None);

        lifecycle.update_settings(DesktopSettings {
            autostart: true,
            hide_on_start: true,
            start_in_fullscreen: true,
            use_native_title_bar: true,
            minimize_to_tray: !cfg!(not(target_os = "linux")),
            always_minimize: true,
            always_close: true,
            zoom_factor: 9.0,
            show_tray_icon: false,
            tray_icon_theme: TrayIconTheme::Dark,
            show_unread_badge: false,
        });
        assert_eq!(lifecycle.settings().zoom_factor, 2.0);
        lifecycle.save_settings().expect("save settings");

        // Saving servers via save_config must preserve existing Desktop Settings fields.
        let updated_servers = vec![ServerConfigEntry {
            id: "srv-1".to_string(),
            name: "Acme Updated".to_string(),
            url: "https://mm.acme.example".to_string(),
            order: 0,
        }];
        save_config(&cfg_path, &updated_servers, 0, 22).expect("save_config");

        let (servers, last_active, view_limit) = load_config(&cfg_path)
            .expect("load_config")
            .expect("some config");
        assert_eq!(servers, updated_servers);
        assert_eq!(last_active, 0);
        assert_eq!(view_limit, 22);

        let reloaded =
            DesktopLifecycle::load(Some(DataDir::from_custom(&root)), &CliArgs::default())
                .expect("reload lifecycle");
        assert_eq!(reloaded.settings(), lifecycle.settings());

        // Tray icon theme serde roundtrip and alias support.
        let use_sys: DesktopSettings =
            serde_json::from_str(r#"{"tray_icon_theme": "use_system"}"#).expect("parse use_system");
        assert_eq!(use_sys.tray_icon_theme, TrayIconTheme::UseSystem);
        assert!(use_sys.show_tray_icon);
        let camel_alias: DesktopSettings =
            serde_json::from_str(r#"{"tray_icon_theme": "useSystem"}"#).expect("parse useSystem");
        assert_eq!(camel_alias.tray_icon_theme, TrayIconTheme::UseSystem);
        let light: DesktopSettings =
            serde_json::from_str(r#"{"tray_icon_theme": "light", "show_tray_icon": false}"#)
                .expect("parse light");
        assert_eq!(light.tray_icon_theme, TrayIconTheme::Light);
        assert!(!light.show_tray_icon);
        assert!(
            light.show_unread_badge,
            "missing show_unread_badge must default to true"
        );
        let badge_off: DesktopSettings =
            serde_json::from_str(r#"{"show_unread_badge": false}"#).expect("parse badge off");
        assert!(!badge_off.show_unread_badge);
        let roundtrip: DesktopSettings =
            serde_json::from_value(serde_json::to_value(&badge_off).expect("serialize badge off"))
                .expect("deserialize badge off");
        assert!(!roundtrip.show_unread_badge);
        assert_eq!(
            serde_json::to_value(TrayIconTheme::UseSystem).expect("serialize use_system"),
            serde_json::json!("use_system")
        );
        assert_eq!(
            serde_json::to_value(TrayIconTheme::Light).expect("serialize light"),
            serde_json::json!("light")
        );
        assert_eq!(
            serde_json::to_value(TrayIconTheme::Dark).expect("serialize dark"),
            serde_json::json!("dark")
        );

        // Out-of-range zoom values clamp cleanly on deserialization.
        let raw_low = r#"{"zoom_factor": 0.1}"#;
        let low: DesktopSettings = serde_json::from_str(raw_low).expect("parse low zoom");
        assert_eq!(low.zoom_factor, 0.5);
        assert_eq!(clamp_zoom_factor(f64::NAN), 1.0);
        assert_eq!(clamp_zoom_factor(f64::INFINITY), 1.0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn linux_window_decorations_and_title_bar_restart_tracking() {
        assert_eq!(
            DesktopLifecycle::window_decorations_for_linux(false),
            WindowDecorations::Client
        );
        assert_eq!(
            DesktopLifecycle::window_decorations_for_linux(true),
            WindowDecorations::Server
        );

        let root = temp_dir("title-bar-restart");
        let cfg_path = root.join("config.json");
        std::fs::write(
            &cfg_path,
            r#"{"version": 4, "use_native_title_bar": false}"#,
        )
        .expect("write config");

        let mut lifecycle =
            DesktopLifecycle::load(Some(DataDir::from_custom(&root)), &CliArgs::default())
                .expect("load lifecycle");
        assert!(!lifecycle.startup_use_native_title_bar());
        assert!(!lifecycle.requires_restart_for_title_bar());
        let expected_startup = if cfg!(target_os = "linux") {
            Some(WindowDecorations::Client)
        } else {
            None
        };
        assert_eq!(lifecycle.window_decorations(), expected_startup);

        let mut next = lifecycle.settings().clone();
        next.use_native_title_bar = true;
        lifecycle.update_settings(next.clone());
        assert!(lifecycle.requires_restart_for_title_bar());
        assert_eq!(
            lifecycle.window_decorations(),
            expected_startup,
            "new windows opened before restart must keep startup decoration mode"
        );

        // Reverting back to the startup value clears restart-required state.
        next.use_native_title_bar = false;
        lifecycle.update_settings(next.clone());
        assert!(!lifecycle.requires_restart_for_title_bar());

        // Persist true and reload: startup snapshot flips to true.
        next.use_native_title_bar = true;
        lifecycle.update_settings(next);
        lifecycle.save_settings().expect("save settings");

        let mut reloaded =
            DesktopLifecycle::load(Some(DataDir::from_custom(&root)), &CliArgs::default())
                .expect("reload lifecycle");
        assert!(reloaded.startup_use_native_title_bar());
        assert!(!reloaded.requires_restart_for_title_bar());
        let expected_reloaded = if cfg!(target_os = "linux") {
            Some(WindowDecorations::Server)
        } else {
            None
        };
        assert_eq!(reloaded.window_decorations(), expected_reloaded);

        let mut revert = reloaded.settings().clone();
        revert.use_native_title_bar = false;
        reloaded.update_settings(revert);
        assert!(reloaded.requires_restart_for_title_bar());
        assert_eq!(reloaded.window_decorations(), expected_reloaded);

        let _ = std::fs::remove_dir_all(&root);
    }
}
