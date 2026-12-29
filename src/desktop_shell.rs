//! OS-boundary port (`DesktopShellPort`), global **System Tray** state projection,
//! theme resolution, and real/fake shell adapters.

// Public surface consumed by #67 and #68 once the headless shell wires tray/badges in.
#![allow(dead_code)]

#[cfg(test)]
use std::sync::Arc;
use std::sync::Mutex;
use std::thread::ThreadId;

use crate::close_lifecycle::ClosePlatform;
use crate::desktop::{DesktopSettings, TrayIconTheme};
use crate::servers::ShellBadgeSnapshot;
use crate::tray_icons::{RgbaImageBuffer, TrayIconVariant, TrayVisualState, render_tray_icon};

pub const DEFAULT_APP_NAME: &str = "ChotaMatter";
pub const DEFAULT_TRAY_ICON_SIZE: u32 = 32;

pub const TRAY_TOOLTIP_UNREAD: &str = "You have unread channels";
pub const TRAY_TOOLTIP_MENTION: &str = "You have been mentioned";
pub const TRAY_TOOLTIP_SESSION_EXPIRED: &str =
    "Session Expired: Please sign in to continue receiving notifications.";

/// Global aggregate **System Tray** status using upstream `mattermost/desktop`
/// precedence: `Mentions > Unread > SessionExpired > Normal`.
///
/// This is intentionally separate from `ServerRuntime`'s per-server
/// `ServerRowBadge` precedence (`SessionExpired > Mentions > UnreadDot`),
/// which remains unchanged for the **Server Switcher**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayStatus {
    #[default]
    Normal,
    Unread,
    Mention,
    SessionExpired,
}

impl TrayStatus {
    /// Visual emblem variant for this status.
    /// Per upstream `tray.ts`, `SessionExpired` reuses the `Mention` icon with a distinct tooltip.
    pub const fn visual_state(self) -> TrayVisualState {
        match self {
            Self::Normal => TrayVisualState::Normal,
            Self::Unread => TrayVisualState::Unread,
            Self::Mention | Self::SessionExpired => TrayVisualState::Mention,
        }
    }

    /// Upstream tooltip string for this **System Tray** status.
    pub fn tooltip(self, app_name: &str) -> String {
        match self {
            Self::Normal => app_name.to_string(),
            Self::Unread => TRAY_TOOLTIP_UNREAD.to_string(),
            Self::Mention => TRAY_TOOLTIP_MENTION.to_string(),
            Self::SessionExpired => TRAY_TOOLTIP_SESSION_EXPIRED.to_string(),
        }
    }
}

/// Projects global aggregate server badges into the **System Tray** status using
/// upstream `Mentions > Unread > SessionExpired > Normal` precedence.
pub fn project_tray_status(badges: &ShellBadgeSnapshot) -> TrayStatus {
    if badges.total.mentions > 0 {
        TrayStatus::Mention
    } else if badges.total.has_unreads {
        TrayStatus::Unread
    } else if badges.total.has_session_expired {
        TrayStatus::SessionExpired
    } else {
        TrayStatus::Normal
    }
}

/// Returns whether the **System Tray** icon should be active for the given platform.
/// Windows always forces the tray icon on (matching upstream `shouldShowTrayIcon()`).
pub const fn should_show_tray_icon(show_tray_icon: bool, platform: ClosePlatform) -> bool {
    show_tray_icon || matches!(platform, ClosePlatform::Windows)
}

/// Resolves the concrete [`TrayIconVariant`] for a platform, setting, and OS dark-mode state.
///
/// - macOS always uses [`TrayIconVariant::Template`] so AppKit tints the icon to match the menu bar.
/// - Windows and Linux map `UseSystem` to `Light` on dark taskbars/panels and `Dark` on light ones
///   (fixing upstream `mattermost/desktop`'s Linux `use_system` fallback bug).
pub const fn resolve_tray_variant(
    platform: ClosePlatform,
    theme: TrayIconTheme,
    system_is_dark: bool,
) -> TrayIconVariant {
    match platform {
        ClosePlatform::MacOs => TrayIconVariant::Template,
        ClosePlatform::Windows | ClosePlatform::Linux => match theme {
            TrayIconTheme::Light => TrayIconVariant::Light,
            TrayIconTheme::Dark => TrayIconVariant::Dark,
            TrayIconTheme::UseSystem => {
                if system_is_dark {
                    TrayIconVariant::Light
                } else {
                    TrayIconVariant::Dark
                }
            }
        },
    }
}

/// Parses `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\SystemUsesLightTheme`.
/// Returns `true` when the Windows taskbar is in dark mode (`0`).
pub const fn parse_windows_system_uses_light_theme(value: u32) -> bool {
    value == 0
}

/// Parses XDG Desktop Portal `org.freedesktop.appearance` / `color-scheme` (`u32`).
/// Per spec: `1` = prefer dark, `2` = prefer light, `0` = no preference.
pub const fn parse_portal_color_scheme(value: u32) -> Option<bool> {
    match value {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Parses `gsettings get org.gnome.desktop.interface color-scheme` output.
pub fn parse_gsettings_color_scheme(output: &str) -> Option<bool> {
    let trimmed = output.trim().trim_matches('\'').trim_matches('"');
    match trimmed {
        "prefer-dark" => Some(true),
        "prefer-light" | "default" => Some(false),
        _ => None,
    }
}

/// Parses `gsettings get org.gnome.desktop.interface gtk-theme` output as a fallback.
pub fn parse_gsettings_gtk_theme(output: &str) -> Option<bool> {
    let trimmed = output
        .trim()
        .trim_matches('\'')
        .trim_matches('"')
        .to_ascii_lowercase();
    if trimmed.is_empty() {
        None
    } else if trimmed.contains("dark") {
        Some(true)
    } else {
        Some(false)
    }
}

/// Menu item specification sent across [`DesktopShellPort`] (populated by #68).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayMenuItemSpec {
    Server { id: String, label: String },
    Settings { label: String },
    Quit { label: String },
    Separator,
}

/// Full **System Tray** update request applied through [`DesktopShellPort`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayApplyRequest {
    pub visible: bool,
    pub status: TrayStatus,
    pub variant: TrayIconVariant,
    pub tooltip: String,
    pub icon: RgbaImageBuffer,
    pub is_template: bool,
    pub menu: Vec<TrayMenuItemSpec>,
}

/// OS-agnostic **App Badge** payload delivered across [`DesktopShellPort`] (wired in #67).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AppBadgePayload {
    #[default]
    Clear,
    UnreadDot,
    MentionCount(u64),
    SessionExpired,
    MentionCountAndExpired(u64),
}

/// Single OS-boundary trait seam isolating **System Tray**, **App Badge**, and OS theme queries.
pub trait DesktopShellPort: Send + Sync {
    /// Applies the desired **System Tray** state (visibility, RGBA icon, tooltip, menu).
    /// Returns live `tray_active` (`false` when hidden, unsupported, or no Linux StatusNotifier host).
    fn apply_tray(&self, request: &TrayApplyRequest) -> bool;

    /// Applies the OS **App Badge** payload (Dock tile, taskbar overlay, or launcher entry).
    fn apply_app_badge(&self, _payload: &AppBadgePayload) {}

    /// Queries the OS/taskbar dark mode preference (`true` when taskbar/panel is dark).
    fn is_system_dark_mode(&self) -> bool;
}

/// Sans-I/O coordinator that projects settings, badges, menu items, and OS appearance
/// updates into [`DesktopShellPort`], preserving active `unread`/`mention`/`sessionExpired`
/// state across theme changes in both directions.
#[derive(Debug, Clone)]
pub struct DesktopShellCoordinator {
    platform: ClosePlatform,
    app_name: String,
    icon_size: u32,
    tray_active: bool,
    last_visible: bool,
    last_status: TrayStatus,
    last_variant: TrayIconVariant,
    last_system_dark: bool,
    last_menu: Vec<TrayMenuItemSpec>,
}

impl DesktopShellCoordinator {
    pub fn new(platform: ClosePlatform, app_name: impl Into<String>) -> Self {
        let initial_variant = resolve_tray_variant(platform, TrayIconTheme::UseSystem, false);
        Self {
            platform,
            app_name: app_name.into(),
            icon_size: DEFAULT_TRAY_ICON_SIZE,
            tray_active: false,
            last_visible: false,
            last_status: TrayStatus::Normal,
            last_variant: initial_variant,
            last_system_dark: false,
            last_menu: Vec::new(),
        }
    }

    pub const fn with_icon_size(mut self, size: u32) -> Self {
        self.icon_size = size;
        self
    }

    pub const fn tray_active(&self) -> bool {
        self.tray_active
    }

    pub const fn status(&self) -> TrayStatus {
        self.last_status
    }

    pub const fn variant(&self) -> TrayIconVariant {
        self.last_variant
    }

    pub const fn system_is_dark(&self) -> bool {
        self.last_system_dark
    }

    pub const fn visible(&self) -> bool {
        self.last_visible
    }

    /// Performs a full sync against OS dark mode, settings, aggregate badges, and menu spec.
    pub fn sync(
        &mut self,
        settings: &DesktopSettings,
        badges: &ShellBadgeSnapshot,
        menu: Vec<TrayMenuItemSpec>,
        port: &dyn DesktopShellPort,
    ) -> bool {
        self.last_system_dark = port.is_system_dark_mode();
        self.last_status = project_tray_status(badges);
        self.last_menu = menu;
        self.apply_current(settings, port)
    }

    /// Updates tray state when aggregate server badges change.
    pub fn on_badges_changed(
        &mut self,
        settings: &DesktopSettings,
        badges: &ShellBadgeSnapshot,
        port: &dyn DesktopShellPort,
    ) -> bool {
        self.last_status = project_tray_status(badges);
        self.apply_current(settings, port)
    }

    /// Updates tray state when Desktop Settings (`show_tray_icon`, `tray_icon_theme`) change.
    pub fn on_settings_changed(
        &mut self,
        settings: &DesktopSettings,
        port: &dyn DesktopShellPort,
    ) -> bool {
        self.last_system_dark = port.is_system_dark_mode();
        self.apply_current(settings, port)
    }

    /// Handles OS/taskbar appearance changes in **both** directions (`dark -> light` and
    /// `light -> dark`) while preserving the active `Unread`, `Mention`, or `SessionExpired` icon.
    pub fn on_system_theme_changed(
        &mut self,
        settings: &DesktopSettings,
        system_is_dark: bool,
        port: &dyn DesktopShellPort,
    ) -> bool {
        self.last_system_dark = system_is_dark;
        self.apply_current(settings, port)
    }

    /// Updates the tray context menu spec while preserving active icon, status, and theme.
    pub fn on_menu_changed(
        &mut self,
        settings: &DesktopSettings,
        menu: Vec<TrayMenuItemSpec>,
        port: &dyn DesktopShellPort,
    ) -> bool {
        self.last_menu = menu;
        self.apply_current(settings, port)
    }

    fn apply_current(&mut self, settings: &DesktopSettings, port: &dyn DesktopShellPort) -> bool {
        let visible = should_show_tray_icon(settings.show_tray_icon, self.platform);
        let variant = resolve_tray_variant(
            self.platform,
            settings.tray_icon_theme,
            self.last_system_dark,
        );
        let icon = render_tray_icon(self.icon_size, variant, self.last_status.visual_state());
        let request = TrayApplyRequest {
            visible,
            status: self.last_status,
            variant,
            tooltip: self.last_status.tooltip(&self.app_name),
            icon,
            is_template: matches!(variant, TrayIconVariant::Template),
            menu: self.last_menu.clone(),
        };
        self.last_visible = visible;
        self.last_variant = variant;
        self.tray_active = port.apply_tray(&request);
        self.tray_active
    }
}

/// Real OS adapter backed by `tray-icon` (non-GTK `ksni` backend on Linux).
///
/// `tray_icon::TrayIcon` is `!Send` because AppKit and Win32 require main-thread affinity,
/// so the live handle lives in a thread-local slot checked against `owner_thread`, keeping
/// `OsDesktopShellAdapter` `Send + Sync` with zero `unsafe`.
pub struct OsDesktopShellAdapter {
    owner_thread: ThreadId,
    state: Mutex<OsTrayState>,
}

#[derive(Default)]
struct OsTrayState {
    last_active: bool,
    last_error: Option<String>,
}

thread_local! {
    static LIVE_TRAY_ICON: std::cell::RefCell<Option<tray_icon::TrayIcon>> =
        const { std::cell::RefCell::new(None) };
}

impl Default for OsDesktopShellAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl OsDesktopShellAdapter {
    /// Creates an adapter bound to the calling thread (must be the UI/main thread).
    pub fn new() -> Self {
        Self {
            owner_thread: std::thread::current().id(),
            state: Mutex::new(OsTrayState::default()),
        }
    }

    pub fn last_error(&self) -> Option<String> {
        self.state.lock().ok().and_then(|s| s.last_error.clone())
    }

    fn apply_tray_on_owner_thread(&self, request: &TrayApplyRequest) -> bool {
        if !request.visible {
            LIVE_TRAY_ICON.with(|slot| {
                if let Some(tray) = slot.borrow().as_ref() {
                    let _ = tray.set_visible(false);
                }
            });
            if let Ok(mut st) = self.state.lock() {
                st.last_active = false;
                st.last_error = None;
            }
            return false;
        }

        // On Linux, `tray-icon`'s `ksni` backend sets `.assume_sni_available(true)`, so we
        // explicitly check for an active `StatusNotifierWatcher` before reporting `tray_active = true`.
        #[cfg(target_os = "linux")]
        if !linux_status_notifier_available() {
            LIVE_TRAY_ICON.with(|slot| {
                slot.borrow_mut().take();
            });
            if let Ok(mut st) = self.state.lock() {
                st.last_active = false;
                st.last_error = Some(
                    "org.kde.StatusNotifierWatcher is not available on session bus".to_string(),
                );
            }
            return false;
        }

        let icon = match request.icon.to_tray_icon() {
            Ok(icon) => icon,
            Err(err) => {
                if let Ok(mut st) = self.state.lock() {
                    st.last_active = false;
                    st.last_error = Some(format!("failed to construct tray icon: {err}"));
                }
                return false;
            }
        };

        let result = LIVE_TRAY_ICON.with(|slot| -> Result<(), String> {
            let mut borrow = slot.borrow_mut();
            if let Some(existing) = borrow.as_ref() {
                #[cfg(target_os = "macos")]
                if request.is_template {
                    existing
                        .set_icon_templated(Some(icon))
                        .map_err(|e| format!("set_icon_templated failed: {e}"))?;
                } else {
                    existing
                        .set_icon(Some(icon))
                        .map_err(|e| format!("set_icon failed: {e}"))?;
                }
                #[cfg(not(target_os = "macos"))]
                existing
                    .set_icon(Some(icon))
                    .map_err(|e| format!("set_icon failed: {e}"))?;

                existing
                    .set_tooltip(Some(request.tooltip.as_str()))
                    .map_err(|e| format!("set_tooltip failed: {e}"))?;
                existing
                    .set_visible(true)
                    .map_err(|e| format!("set_visible failed: {e}"))?;
                Ok(())
            } else {
                let builder = tray_icon::TrayIconBuilder::new()
                    .with_id(crate::single_instance::APP_ID)
                    .with_tooltip(request.tooltip.as_str())
                    .with_menu_on_left_click(cfg!(target_os = "macos"));

                #[cfg(target_os = "macos")]
                let builder = if request.is_template {
                    builder.with_icon_templated(icon)
                } else {
                    builder.with_icon(icon)
                };
                #[cfg(not(target_os = "macos"))]
                let builder = builder.with_icon(icon);

                let tray = builder
                    .build()
                    .map_err(|e| format!("tray build failed: {e}"))?;
                *borrow = Some(tray);
                Ok(())
            }
        });

        match result {
            Ok(()) => {
                if let Ok(mut st) = self.state.lock() {
                    st.last_active = true;
                    st.last_error = None;
                }
                true
            }
            Err(err) => {
                if let Ok(mut st) = self.state.lock() {
                    st.last_active = false;
                    st.last_error = Some(err);
                }
                false
            }
        }
    }
}

impl Drop for OsDesktopShellAdapter {
    fn drop(&mut self) {
        if std::thread::current().id() == self.owner_thread {
            LIVE_TRAY_ICON.with(|slot| {
                slot.borrow_mut().take();
            });
        }
    }
}

impl DesktopShellPort for OsDesktopShellAdapter {
    fn apply_tray(&self, request: &TrayApplyRequest) -> bool {
        if std::thread::current().id() != self.owner_thread {
            if let Ok(mut st) = self.state.lock() {
                st.last_error =
                    Some("apply_tray called off owning UI thread; ignoring".to_string());
                return st.last_active;
            }
            return false;
        }
        self.apply_tray_on_owner_thread(request)
    }

    fn is_system_dark_mode(&self) -> bool {
        query_os_system_dark_mode()
    }
}

#[cfg(target_os = "linux")]
fn linux_status_notifier_available() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    let Ok(proxy) = zbus::blocking::fdo::DBusProxy::new(&conn) else {
        return false;
    };
    let Ok(name) = "org.kde.StatusNotifierWatcher".try_into() else {
        return false;
    };
    proxy.name_has_owner(name).unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn query_linux_portal_dark_mode() -> Option<bool> {
    let conn = zbus::blocking::Connection::session().ok()?;
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "Read",
            &("org.freedesktop.appearance", "color-scheme"),
        )
        .ok()?;
    let body = reply.body();
    let outer: zbus::zvariant::OwnedValue = body.deserialize().ok()?;
    // `Settings.Read` returns `v(v(u32))` per the XDG Desktop Portal spec.
    let val_u32 = u32::try_from(&outer).ok().or_else(|| {
        let inner: zbus::zvariant::Value<'_> =
            outer.downcast_ref::<zbus::zvariant::Value<'_>>().ok()?;
        u32::try_from(&inner).ok()
    })?;
    parse_portal_color_scheme(val_u32)
}

#[cfg(target_os = "linux")]
fn query_gsettings(key: &str) -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

#[cfg(target_os = "linux")]
fn query_os_system_dark_mode() -> bool {
    if let Some(dark) = query_linux_portal_dark_mode() {
        return dark;
    }
    if let Some(out) = query_gsettings("color-scheme")
        && let Some(dark) = parse_gsettings_color_scheme(&out)
    {
        return dark;
    }
    if let Some(out) = query_gsettings("gtk-theme")
        && let Some(dark) = parse_gsettings_gtk_theme(&out)
    {
        return dark;
    }
    false
}

#[cfg(target_os = "windows")]
fn query_os_system_dark_mode() -> bool {
    // Upstream bug fix: query `SystemUsesLightTheme` (taskbar theme), NOT `AppsUseLightTheme`.
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_u32("SystemUsesLightTheme"))
        .map(parse_windows_system_uses_light_theme)
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn query_os_system_dark_mode() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("dark"))
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn query_os_system_dark_mode() -> bool {
    false
}

/// In-memory recording fake for [`DesktopShellPort`], shared by unit tests across shell tickets.
#[cfg(test)]
#[derive(Debug, Clone, Default)]
pub struct RecordingDesktopShellPort {
    inner: Arc<Mutex<RecordingShellState>>,
}

#[cfg(test)]
#[derive(Debug, Clone)]
struct RecordingShellState {
    tray_host_available: bool,
    system_dark: bool,
    tray_requests: Vec<TrayApplyRequest>,
    badge_payloads: Vec<AppBadgePayload>,
}

#[cfg(test)]
impl Default for RecordingShellState {
    fn default() -> Self {
        Self {
            tray_host_available: true,
            system_dark: false,
            tray_requests: Vec::new(),
            badge_payloads: Vec::new(),
        }
    }
}

#[cfg(test)]
impl RecordingDesktopShellPort {
    pub fn new(tray_host_available: bool, system_dark: bool) -> Self {
        Self {
            inner: Arc::new(Mutex::new(RecordingShellState {
                tray_host_available,
                system_dark,
                tray_requests: Vec::new(),
                badge_payloads: Vec::new(),
            })),
        }
    }

    pub fn set_system_dark(&self, dark: bool) {
        self.inner.lock().expect("lock").system_dark = dark;
    }

    pub fn set_tray_host_available(&self, available: bool) {
        self.inner.lock().expect("lock").tray_host_available = available;
    }

    pub fn tray_requests(&self) -> Vec<TrayApplyRequest> {
        self.inner.lock().expect("lock").tray_requests.clone()
    }

    pub fn last_tray_request(&self) -> Option<TrayApplyRequest> {
        self.inner
            .lock()
            .expect("lock")
            .tray_requests
            .last()
            .cloned()
    }

    pub fn badge_payloads(&self) -> Vec<AppBadgePayload> {
        self.inner.lock().expect("lock").badge_payloads.clone()
    }
}

#[cfg(test)]
impl DesktopShellPort for RecordingDesktopShellPort {
    fn apply_tray(&self, request: &TrayApplyRequest) -> bool {
        let mut st = self.inner.lock().expect("lock");
        st.tray_requests.push(request.clone());
        request.visible && st.tray_host_available
    }

    fn apply_app_badge(&self, payload: &AppBadgePayload) {
        self.inner
            .lock()
            .expect("lock")
            .badge_payloads
            .push(payload.clone());
    }

    fn is_system_dark_mode(&self) -> bool {
        self.inner.lock().expect("lock").system_dark
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::{BadgeSummary, ServerRowBadge, badge_from_parts};
    use crate::tray_icons::MENTION_BADGE_RGBA;

    fn summary(mentions: i64, has_unreads: bool, has_session_expired: bool) -> BadgeSummary {
        BadgeSummary {
            has_unreads,
            mentions,
            has_session_expired,
        }
    }

    fn shell_badges(
        mentions: i64,
        has_unreads: bool,
        has_session_expired: bool,
    ) -> ShellBadgeSnapshot {
        let total = summary(mentions, has_unreads, has_session_expired);
        ShellBadgeSnapshot {
            active: total.clone(),
            background: BadgeSummary::default(),
            total,
        }
    }

    #[test]
    fn global_tray_status_uses_upstream_precedence_while_server_switcher_stays_expired_first() {
        // Mentions > Unread > SessionExpired > Normal
        assert_eq!(
            project_tray_status(&shell_badges(0, false, false)),
            TrayStatus::Normal
        );
        assert_eq!(
            project_tray_status(&shell_badges(0, false, true)),
            TrayStatus::SessionExpired
        );
        assert_eq!(
            project_tray_status(&shell_badges(0, true, true)),
            TrayStatus::Unread
        );
        assert_eq!(
            project_tray_status(&shell_badges(3, true, true)),
            TrayStatus::Mention
        );
        assert_eq!(
            project_tray_status(&shell_badges(1, false, true)),
            TrayStatus::Mention
        );

        // Exact upstream tooltip strings & visual states
        assert_eq!(TrayStatus::Normal.tooltip(DEFAULT_APP_NAME), "ChotaMatter");
        assert_eq!(
            TrayStatus::Unread.tooltip(DEFAULT_APP_NAME),
            "You have unread channels"
        );
        assert_eq!(
            TrayStatus::Mention.tooltip(DEFAULT_APP_NAME),
            "You have been mentioned"
        );
        assert_eq!(
            TrayStatus::SessionExpired.tooltip(DEFAULT_APP_NAME),
            "Session Expired: Please sign in to continue receiving notifications."
        );
        assert_eq!(
            TrayStatus::SessionExpired.visual_state(),
            TrayVisualState::Mention
        );

        // Per-server Server Switcher precedence must remain unchanged (SessionExpired first).
        assert_eq!(
            badge_from_parts(true, 5, true),
            ServerRowBadge::SessionExpired
        );
    }

    #[test]
    fn theme_resolution_and_os_parsers_fix_upstream_quirks() {
        // Windows always shows tray even if show_tray_icon is false.
        assert!(should_show_tray_icon(false, ClosePlatform::Windows));
        assert!(!should_show_tray_icon(false, ClosePlatform::Linux));
        assert!(!should_show_tray_icon(false, ClosePlatform::MacOs));
        assert!(should_show_tray_icon(true, ClosePlatform::Linux));

        // macOS ignores theme setting and always uses Template.
        for theme in [
            TrayIconTheme::UseSystem,
            TrayIconTheme::Light,
            TrayIconTheme::Dark,
        ] {
            for dark in [false, true] {
                assert_eq!(
                    resolve_tray_variant(ClosePlatform::MacOs, theme, dark),
                    TrayIconVariant::Template
                );
            }
        }

        // Linux & Windows resolve UseSystem properly: dark taskbar -> Light icon, light taskbar -> Dark icon.
        for platform in [ClosePlatform::Linux, ClosePlatform::Windows] {
            assert_eq!(
                resolve_tray_variant(platform, TrayIconTheme::UseSystem, true),
                TrayIconVariant::Light
            );
            assert_eq!(
                resolve_tray_variant(platform, TrayIconTheme::UseSystem, false),
                TrayIconVariant::Dark
            );
            assert_eq!(
                resolve_tray_variant(platform, TrayIconTheme::Light, false),
                TrayIconVariant::Light
            );
            assert_eq!(
                resolve_tray_variant(platform, TrayIconTheme::Dark, true),
                TrayIconVariant::Dark
            );
        }

        // Windows SystemUsesLightTheme: 0 = dark taskbar, 1 = light taskbar.
        assert!(parse_windows_system_uses_light_theme(0));
        assert!(!parse_windows_system_uses_light_theme(1));

        // XDG Portal color-scheme.
        assert_eq!(parse_portal_color_scheme(1), Some(true));
        assert_eq!(parse_portal_color_scheme(2), Some(false));
        assert_eq!(parse_portal_color_scheme(0), None);

        // gsettings color-scheme & gtk-theme fallbacks.
        assert_eq!(parse_gsettings_color_scheme("'prefer-dark'\n"), Some(true));
        assert_eq!(
            parse_gsettings_color_scheme("'prefer-light'\n"),
            Some(false)
        );
        assert_eq!(parse_gsettings_color_scheme("'default'\n"), Some(false));
        assert_eq!(parse_gsettings_color_scheme(""), None);
        assert_eq!(parse_gsettings_gtk_theme("'Adwaita-dark'\n"), Some(true));
        assert_eq!(parse_gsettings_gtk_theme("'Adwaita'\n"), Some(false));
        assert_eq!(parse_gsettings_gtk_theme("''\n"), None);
    }

    #[test]
    fn coordinator_syncs_live_updates_and_preserves_state_across_theme_changes() {
        let settings = DesktopSettings::default();
        let port = RecordingDesktopShellPort::new(true, true);
        let mut coord = DesktopShellCoordinator::new(ClosePlatform::Linux, DEFAULT_APP_NAME);

        // Initial dark-panel sync with normal state.
        assert!(coord.sync(&settings, &shell_badges(0, false, false), vec![], &port));
        let first = port.last_tray_request().expect("first tray apply");
        assert!(first.visible);
        assert!(!first.is_template);
        assert_eq!(first.variant, TrayIconVariant::Light);
        assert_eq!(first.status, TrayStatus::Normal);
        assert_eq!(first.tooltip, "ChotaMatter");

        // Badge update -> Mention.
        assert!(coord.on_badges_changed(&settings, &shell_badges(2, true, false), &port));
        let mention_req = port.last_tray_request().expect("mention tray apply");
        assert_eq!(mention_req.status, TrayStatus::Mention);
        assert_eq!(mention_req.tooltip, "You have been mentioned");
        assert!(
            mention_req
                .icon
                .rgba
                .chunks_exact(4)
                .any(|p| p == MENTION_BADGE_RGBA)
        );

        // Switching dark -> light MUST update variant AND preserve active Mention state!
        assert!(coord.on_system_theme_changed(&settings, false, &port));
        let after_light = port.last_tray_request().expect("theme->light tray apply");
        assert_eq!(after_light.variant, TrayIconVariant::Dark);
        assert_eq!(after_light.status, TrayStatus::Mention);
        assert_eq!(after_light.tooltip, "You have been mentioned");

        // Switching light -> dark MUST update variant back AND preserve active Mention state!
        assert!(coord.on_system_theme_changed(&settings, true, &port));
        let after_dark = port.last_tray_request().expect("theme->dark tray apply");
        assert_eq!(after_dark.variant, TrayIconVariant::Light);
        assert_eq!(after_dark.status, TrayStatus::Mention);

        // macOS appearance change MUST preserve Unread / Mention (upstream clobber bug fix).
        let mac_port = RecordingDesktopShellPort::new(true, false);
        let mut mac_coord = DesktopShellCoordinator::new(ClosePlatform::MacOs, DEFAULT_APP_NAME);
        assert!(mac_coord.sync(&settings, &shell_badges(0, true, false), vec![], &mac_port));
        assert!(mac_coord.on_system_theme_changed(&settings, true, &mac_port));
        let mac_req = mac_port.last_tray_request().expect("mac theme change");
        assert!(mac_req.is_template);
        assert_eq!(mac_req.variant, TrayIconVariant::Template);
        assert_eq!(mac_req.status, TrayStatus::Unread);
        assert_eq!(mac_req.tooltip, "You have unread channels");

        // Switching show_tray_icon off hides on Linux and returns tray_active = false.
        let mut hidden_settings = settings.clone();
        hidden_settings.show_tray_icon = false;
        assert!(!coord.on_settings_changed(&hidden_settings, &port));
        assert!(!coord.tray_active());
        assert!(!port.last_tray_request().expect("hidden req").visible);

        // App badge recording fake works; default trait impl is a safe no-op.
        port.apply_app_badge(&AppBadgePayload::MentionCount(7));
        assert_eq!(
            port.badge_payloads(),
            vec![AppBadgePayload::MentionCount(7)]
        );

        struct NoopBadgePort;
        impl DesktopShellPort for NoopBadgePort {
            fn apply_tray(&self, request: &TrayApplyRequest) -> bool {
                request.visible
            }
            fn is_system_dark_mode(&self) -> bool {
                false
            }
        }
        NoopBadgePort.apply_app_badge(&AppBadgePayload::UnreadDot);
    }

    #[test]
    fn coordinator_degrades_gracefully_when_no_status_notifier_host_exists() {
        let settings = DesktopSettings::default();
        let port = RecordingDesktopShellPort::new(false, false);
        let mut coord = DesktopShellCoordinator::new(ClosePlatform::Linux, DEFAULT_APP_NAME);

        let active = coord.sync(
            &settings,
            &shell_badges(1, false, false),
            vec![TrayMenuItemSpec::Quit {
                label: "Quit".to_string(),
            }],
            &port,
        );
        assert!(!active);
        assert!(!coord.tray_active());
        assert_eq!(port.tray_requests().len(), 1);
        assert_eq!(coord.status(), TrayStatus::Mention);

        // If a StatusNotifier watcher later appears, the next sync activates cleanly.
        port.set_tray_host_available(true);
        assert!(coord.on_menu_changed(
            &settings,
            vec![TrayMenuItemSpec::Quit {
                label: "Quit".to_string(),
            }],
            &port,
        ));
        assert!(coord.tray_active());
    }
}
