//! OS-boundary port (`DesktopShellPort`), global **System Tray** state projection,
//! theme resolution, and real/fake shell adapters.

#[cfg(test)]
use std::sync::Arc;
use std::sync::Mutex;
use std::thread::ThreadId;

use crate::close_lifecycle::ClosePlatform;
use crate::desktop::{DesktopSettings, TrayIconTheme};
use crate::servers::{ServerId, ShellBadgeSnapshot};
use crate::tray_icons::{RgbaImageBuffer, TrayIconVariant, TrayVisualState, render_tray_icon};
use crate::wake_channel;

pub const DEFAULT_APP_NAME: &str = "ChotaMatter";
pub const DEFAULT_TRAY_ICON_SIZE: u32 = 32;

pub const MAX_TRAY_SERVERS: usize = 9;
pub const MAX_TRAY_SERVER_NAME_CHARS: usize = 50;
pub const TRAY_MENU_ID_SETTINGS: &str = "chotamatter.tray.settings";
pub const TRAY_MENU_ID_QUIT: &str = "chotamatter.tray.quit";
pub const TRAY_MENU_ID_SERVER_PREFIX: &str = "chotamatter.tray.server:";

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
#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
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

/// Menu item specification sent across [`DesktopShellPort`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayMenuItemSpec {
    Server { id: String, label: String },
    Settings { label: String },
    Quit { label: String },
    Separator,
}

/// Truncates a **Server** name for the **System Tray** context menu at
/// [`MAX_TRAY_SERVER_NAME_CHARS`] Unicode scalar values with ASCII `...`.
pub fn truncate_tray_server_label(name: &str) -> String {
    if name.chars().count() > MAX_TRAY_SERVER_NAME_CHARS {
        let mut truncated: String = name.chars().take(MAX_TRAY_SERVER_NAME_CHARS).collect();
        truncated.push_str("...");
        truncated
    } else {
        name.to_string()
    }
}

/// OS-conventional Settings label for the **System Tray** context menu.
pub const fn tray_settings_label(platform: ClosePlatform) -> &'static str {
    match platform {
        ClosePlatform::MacOs => "Preferences…",
        ClosePlatform::Windows | ClosePlatform::Linux => "Settings…",
    }
}

/// Builds the **System Tray** context menu specification:
/// up to the first 9 ordered **Servers** (truncated at 50 chars with `...`),
/// separator, `Preferences…` (macOS) / `Settings…` (Windows/Linux),
/// separator, and `Quit`.
pub fn build_tray_menu_spec(
    servers: &[(ServerId, String)],
    platform: ClosePlatform,
) -> Vec<TrayMenuItemSpec> {
    let server_count = servers.len().min(MAX_TRAY_SERVERS);
    let mut items = Vec::with_capacity(server_count + usize::from(server_count > 0) + 3);
    for (id, name) in servers.iter().take(MAX_TRAY_SERVERS) {
        items.push(TrayMenuItemSpec::Server {
            id: id.0.clone(),
            label: truncate_tray_server_label(name),
        });
    }
    if server_count > 0 {
        items.push(TrayMenuItemSpec::Separator);
    }
    items.push(TrayMenuItemSpec::Settings {
        label: tray_settings_label(platform).to_string(),
    });
    items.push(TrayMenuItemSpec::Separator);
    items.push(TrayMenuItemSpec::Quit {
        label: "Quit".to_string(),
    });
    items
}

/// Typed **System Tray** click and menu events forwarded onto the GPUI UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEvent {
    Click,
    SwitchServer(ServerId),
    OpenSettings,
    Quit,
}

/// Guarded action produced after checking close-confirmation modal state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    RestoreMainWindow,
    SwitchServer(ServerId),
    OpenSettings,
    Quit,
    Ignore,
}

/// Parses a `muda` menu item ID emitted by the **System Tray** context menu.
pub fn parse_tray_menu_event(menu_id: &str) -> Option<TrayEvent> {
    if menu_id == TRAY_MENU_ID_SETTINGS {
        Some(TrayEvent::OpenSettings)
    } else if menu_id == TRAY_MENU_ID_QUIT {
        Some(TrayEvent::Quit)
    } else if let Some(rest) = menu_id.strip_prefix(TRAY_MENU_ID_SERVER_PREFIX)
        && !rest.is_empty()
    {
        Some(TrayEvent::SwitchServer(ServerId(rest.to_string())))
    } else {
        None
    }
}

/// Maps a raw `tray-icon` click event to [`TrayEvent`] according to OS convention.
///
/// - macOS left-click opens the context menu (handled natively via `with_menu_on_left_click(true)`).
/// - Windows/Linux left-click release (`MouseButtonState::Up`) restores/recreates the **Main Window**.
/// - Right-clicks open the context menu natively and do not emit [`TrayEvent::Click`].
pub const fn map_tray_click_event(
    platform: ClosePlatform,
    button: tray_icon::MouseButton,
    button_state: tray_icon::MouseButtonState,
) -> Option<TrayEvent> {
    match platform {
        ClosePlatform::MacOs => None,
        ClosePlatform::Windows | ClosePlatform::Linux => {
            if matches!(button, tray_icon::MouseButton::Left)
                && matches!(button_state, tray_icon::MouseButtonState::Up)
            {
                Some(TrayEvent::Click)
            } else {
                None
            }
        }
    }
}

/// Resolves a [`TrayEvent`] against whether a close/minimize confirmation dialog is open.
///
/// Both `OpenSettings` and `SwitchServer` are ignored while a confirmation dialog is open so
/// tray clicks cannot bypass or stack behind the modal prompt.
pub fn resolve_tray_event(event: TrayEvent, close_dialog_open: bool) -> TrayAction {
    match event {
        TrayEvent::Click => TrayAction::RestoreMainWindow,
        TrayEvent::SwitchServer(server_id) => {
            if close_dialog_open {
                TrayAction::Ignore
            } else {
                TrayAction::SwitchServer(server_id)
            }
        }
        TrayEvent::OpenSettings => {
            if close_dialog_open {
                TrayAction::Ignore
            } else {
                TrayAction::OpenSettings
            }
        }
        TrayEvent::Quit => TrayAction::Quit,
    }
}

/// Builds a `muda` context menu from [`TrayMenuItemSpec`] items.
pub fn build_muda_tray_menu(items: &[TrayMenuItemSpec]) -> Result<tray_icon::menu::Menu, String> {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};

    let menu = Menu::new();
    for item in items {
        match item {
            TrayMenuItemSpec::Server { id, label } => {
                let menu_item = MenuItem::with_id(
                    format!("{TRAY_MENU_ID_SERVER_PREFIX}{id}"),
                    label,
                    true,
                    None,
                );
                menu.append(&menu_item)
                    .map_err(|e| format!("failed to append server menu item: {e}"))?;
            }
            TrayMenuItemSpec::Settings { label } => {
                let menu_item = MenuItem::with_id(TRAY_MENU_ID_SETTINGS, label, true, None);
                menu.append(&menu_item)
                    .map_err(|e| format!("failed to append settings menu item: {e}"))?;
            }
            TrayMenuItemSpec::Quit { label } => {
                let menu_item = MenuItem::with_id(TRAY_MENU_ID_QUIT, label, true, None);
                menu.append(&menu_item)
                    .map_err(|e| format!("failed to append quit menu item: {e}"))?;
            }
            TrayMenuItemSpec::Separator => {
                menu.append(&PredefinedMenuItem::separator())
                    .map_err(|e| format!("failed to append menu separator: {e}"))?;
            }
        }
    }
    Ok(menu)
}

/// Installs global `tray-icon` click and `muda` menu event handlers forwarding typed
/// [`TrayEvent`] values over `sender`.
pub fn install_tray_event_handlers(sender: wake_channel::Sender<TrayEvent>) {
    let click_tx = sender.clone();
    tray_icon::TrayIconEvent::set_event_handler(Some(move |event: tray_icon::TrayIconEvent| {
        if let tray_icon::TrayIconEvent::Click {
            id,
            button,
            button_state,
            ..
        } = event
            && id.0 == crate::single_instance::APP_ID
            && let Some(tray_event) =
                map_tray_click_event(ClosePlatform::current(), button, button_state)
        {
            let _ = click_tx.send(tray_event);
        }
    }));

    let menu_tx = sender;
    tray_icon::menu::MenuEvent::set_event_handler(Some(std::sync::Arc::new(
        move |event: tray_icon::menu::MenuEvent| {
            if let Some(tray_event) = parse_tray_menu_event(&event.id.0) {
                let _ = menu_tx.send(tray_event);
            }
        },
    )));
}

/// Clears the global `muda` menu event handler on shutdown.
pub fn clear_tray_event_handlers() {
    tray_icon::menu::MenuEvent::set_event_handler(None);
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

/// Maximum mention count rendered verbatim on Windows taskbar overlay badges.
#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
pub const MAX_WINDOWS_BADGE_COUNT: u64 = 99;
#[cfg_attr(
    not(any(test, target_os = "windows", target_os = "macos")),
    allow(dead_code)
)]
pub const BADGE_UNREAD_DOT: &str = "•";
#[cfg_attr(
    not(any(test, target_os = "windows", target_os = "macos")),
    allow(dead_code)
)]
pub const BADGE_SESSION_EXPIRED: &str = "!";

#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
pub const BADGE_DESC_NONE: &str = "You have no unread messages";
#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
pub const BADGE_DESC_UNREAD: &str = "You have unread channels";
#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
pub const BADGE_DESC_SESSION_EXPIRED: &str =
    "Session Expired: Please sign in to continue receiving notifications.";

pub const LINUX_LAUNCHER_OBJECT_PATH: &str = "/com/chotamatter/desktop";
pub const LINUX_LAUNCHER_INTERFACE: &str = "com.canonical.Unity.LauncherEntry";

pub fn linux_desktop_entry_uri() -> String {
    format!("application://{}.desktop", crate::single_instance::APP_ID)
}

/// Windows taskbar overlay badge projection (`ITaskbarList3::SetOverlayIcon`).
#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsBadgePayload {
    pub label: Option<String>,
    /// `true` when `mentions > 99` so `"99+"` renders on a `40×40` overlay canvas instead of `32×32`.
    pub small: bool,
    pub description: String,
}

/// Linux Unity `LauncherEntry` D-Bus signal projection (`com.canonical.Unity.LauncherEntry.Update`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxLauncherBadgePayload {
    pub app_uri: String,
    pub count: i64,
    pub count_visible: bool,
    pub urgent: bool,
}

/// OS-agnostic **App Badge** payload delivered across [`DesktopShellPort`].
///
/// Preserves `has_session_expired` alongside unread/mention states so macOS/Windows can apply
/// `Mentions > Unread > SessionExpired` while Linux computes `mentions + (has_session_expired ? 1 : 0)`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AppBadgePayload {
    #[default]
    Clear,
    UnreadDot,
    UnreadDotAndExpired,
    MentionCount(u64),
    SessionExpired,
    MentionCountAndExpired(u64),
}

impl AppBadgePayload {
    /// Projects this payload for macOS `NSApplication.dockTile.setBadgeLabel`.
    /// Mention counts are uncapped; `Mentions > Unread > SessionExpired`.
    #[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
    pub fn to_macos_badge(&self) -> Option<String> {
        match self {
            Self::Clear => None,
            Self::UnreadDot | Self::UnreadDotAndExpired => Some(BADGE_UNREAD_DOT.to_string()),
            Self::SessionExpired => Some(BADGE_SESSION_EXPIRED.to_string()),
            Self::MentionCount(n) | Self::MentionCountAndExpired(n) => Some(n.to_string()),
        }
    }

    /// Projects this payload for Windows `ITaskbarList3::SetOverlayIcon`.
    /// Mention counts above `99` cap to `"99+"` (`small = true`); `Mentions > Unread > SessionExpired`.
    #[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
    pub fn to_windows_badge(&self) -> WindowsBadgePayload {
        match self {
            Self::Clear => WindowsBadgePayload {
                label: None,
                small: false,
                description: BADGE_DESC_NONE.to_string(),
            },
            Self::UnreadDot | Self::UnreadDotAndExpired => WindowsBadgePayload {
                label: Some(BADGE_UNREAD_DOT.to_string()),
                small: false,
                description: BADGE_DESC_UNREAD.to_string(),
            },
            Self::SessionExpired => WindowsBadgePayload {
                label: Some(BADGE_SESSION_EXPIRED.to_string()),
                small: false,
                description: BADGE_DESC_SESSION_EXPIRED.to_string(),
            },
            Self::MentionCount(n) | Self::MentionCountAndExpired(n) => {
                let small = *n > MAX_WINDOWS_BADGE_COUNT;
                let label = if small {
                    "99+".to_string()
                } else {
                    n.to_string()
                };
                WindowsBadgePayload {
                    label: Some(label),
                    small,
                    description: format!("You have unread mentions ({n})"),
                }
            }
        }
    }

    /// Projects this payload for Linux `com.canonical.Unity.LauncherEntry.Update`.
    /// Ignores `show_unread_badge`; `count = mentions + (has_session_expired ? 1 : 0)`.
    pub fn to_linux_badge(&self) -> LinuxLauncherBadgePayload {
        let (mentions, expired) = match self {
            Self::Clear | Self::UnreadDot => (0u64, false),
            Self::SessionExpired | Self::UnreadDotAndExpired => (0u64, true),
            Self::MentionCount(n) => (*n, false),
            Self::MentionCountAndExpired(n) => (*n, true),
        };
        let count_u64 = mentions.saturating_add(u64::from(expired));
        let count = count_u64.min(i64::MAX as u64) as i64;
        LinuxLauncherBadgePayload {
            app_uri: linux_desktop_entry_uri(),
            count,
            count_visible: count > 0,
            urgent: mentions > 0,
        }
    }
}

/// Projects aggregate server badges and `show_unread_badge` into an OS-agnostic [`AppBadgePayload`].
///
/// `show_unread_badge` gates **only** the unread dot (`•`); mention counts and session expiry
/// always surface. When `show_unread_badge` is `false` and both `has_unreads` and
/// `has_session_expired` are set (with `mentions == 0`), macOS/Windows fall through to `"!"`.
pub fn project_app_badge(badges: &ShellBadgeSnapshot, show_unread_badge: bool) -> AppBadgePayload {
    let mentions = badges.total.mentions.max(0) as u64;
    let expired = badges.total.has_session_expired;
    let show_unread = badges.total.has_unreads && show_unread_badge;

    if mentions > 0 {
        if expired {
            AppBadgePayload::MentionCountAndExpired(mentions)
        } else {
            AppBadgePayload::MentionCount(mentions)
        }
    } else if show_unread {
        if expired {
            AppBadgePayload::UnreadDotAndExpired
        } else {
            AppBadgePayload::UnreadDot
        }
    } else if expired {
        AppBadgePayload::SessionExpired
    } else {
        AppBadgePayload::Clear
    }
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

    /// Attaches or clears the native **Main Window** handle (used by Windows taskbar overlays).
    #[cfg(target_os = "windows")]
    fn set_main_window_hwnd(&self, _hwnd: Option<isize>) {}

    /// Tears down OS shell resources (tray icon, event handlers, overlay badge) on app quit.
    fn shutdown(&self) {}
}

/// Sans-I/O coordinator that projects settings, badges, menu items, and OS appearance
/// updates into [`DesktopShellPort`], preserving active `unread`/`mention`/`sessionExpired`
/// state across theme changes in both directions.
#[derive(Debug, Clone)]
pub struct DesktopShellCoordinator {
    platform: ClosePlatform,
    app_name: String,
    tray_active: bool,
    last_status: TrayStatus,
    last_system_dark: bool,
    last_menu: Vec<TrayMenuItemSpec>,
    last_badges: ShellBadgeSnapshot,
    last_show_unread_badge: bool,
    last_app_badge: AppBadgePayload,
}

impl DesktopShellCoordinator {
    pub fn new(platform: ClosePlatform, app_name: impl Into<String>) -> Self {
        Self {
            platform,
            app_name: app_name.into(),
            tray_active: false,
            last_status: TrayStatus::Normal,
            last_system_dark: false,
            last_menu: Vec::new(),
            last_badges: ShellBadgeSnapshot::default(),
            last_show_unread_badge: true,
            last_app_badge: AppBadgePayload::Clear,
        }
    }

    #[cfg(test)]
    pub const fn tray_active(&self) -> bool {
        self.tray_active
    }

    #[cfg(test)]
    pub const fn status(&self) -> TrayStatus {
        self.last_status
    }

    #[cfg(test)]
    pub const fn app_badge(&self) -> &AppBadgePayload {
        &self.last_app_badge
    }

    #[cfg(test)]
    pub const fn show_unread_badge(&self) -> bool {
        self.last_show_unread_badge
    }

    /// Recomputes and pushes the OS **App Badge** immediately from aggregate badges and
    /// `show_unread_badge`.
    pub fn update_badge(
        &mut self,
        badges: &ShellBadgeSnapshot,
        show_unread_badge: bool,
        port: &dyn DesktopShellPort,
    ) -> AppBadgePayload {
        self.last_badges = badges.clone();
        self.last_show_unread_badge = show_unread_badge;
        let payload = project_app_badge(badges, show_unread_badge);
        self.last_app_badge = payload.clone();
        port.apply_app_badge(&payload);
        payload
    }

    /// Updates `show_unread_badge` immediately without restart and re-applies the **App Badge**.
    pub fn set_show_unread_badge(
        &mut self,
        show_unread_badge: bool,
        port: &dyn DesktopShellPort,
    ) -> AppBadgePayload {
        self.last_show_unread_badge = show_unread_badge;
        let payload = project_app_badge(&self.last_badges, show_unread_badge);
        self.last_app_badge = payload.clone();
        port.apply_app_badge(&payload);
        payload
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
        self.update_badge(badges, settings.show_unread_badge, port);
        self.apply_current(settings, port)
    }

    /// Updates tray and **App Badge** state when aggregate server badges change.
    pub fn on_badges_changed(
        &mut self,
        settings: &DesktopSettings,
        badges: &ShellBadgeSnapshot,
        port: &dyn DesktopShellPort,
    ) -> bool {
        self.last_status = project_tray_status(badges);
        self.update_badge(badges, settings.show_unread_badge, port);
        self.apply_current(settings, port)
    }

    /// Updates tray and **App Badge** state when Desktop Settings change.
    pub fn on_settings_changed(
        &mut self,
        settings: &DesktopSettings,
        port: &dyn DesktopShellPort,
    ) -> bool {
        self.last_system_dark = port.is_system_dark_mode();
        if settings.show_unread_badge != self.last_show_unread_badge {
            self.set_show_unread_badge(settings.show_unread_badge, port);
        }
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
        let icon = render_tray_icon(
            DEFAULT_TRAY_ICON_SIZE,
            variant,
            self.last_status.visual_state(),
        );
        let request = TrayApplyRequest {
            visible,
            status: self.last_status,
            variant,
            tooltip: self.last_status.tooltip(&self.app_name),
            icon,
            is_template: matches!(variant, TrayIconVariant::Template),
            menu: self.last_menu.clone(),
        };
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
    last_applied_menu: Vec<TrayMenuItemSpec>,
    #[cfg(target_os = "windows")]
    main_window_hwnd: Option<isize>,
}

thread_local! {
    static LIVE_TRAY_ICON: std::cell::RefCell<Option<tray_icon::TrayIcon>> =
        const { std::cell::RefCell::new(None) };
    #[cfg(target_os = "windows")]
    static LIVE_WINDOWS_BADGE: std::cell::RefCell<windows_badge::WindowsBadgeState> =
        const { std::cell::RefCell::new(windows_badge::WindowsBadgeState::new()) };
    #[cfg(target_os = "linux")]
    static LINUX_SESSION_BUS: std::cell::RefCell<Option<zbus::blocking::Connection>> =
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

    #[cfg(test)]
    pub fn last_error(&self) -> Option<String> {
        self.state.lock().ok().and_then(|s| s.last_error.clone())
    }

    /// Stores the **Main Window** native `HWND` used for Windows taskbar overlay badges.
    #[cfg(target_os = "windows")]
    pub fn set_main_window_hwnd(&self, hwnd: Option<isize>) {
        if hwnd.is_none() && std::thread::current().id() == self.owner_thread {
            LIVE_WINDOWS_BADGE.with(|slot| {
                slot.borrow_mut().clear();
            });
        }
        if let Ok(mut st) = self.state.lock() {
            st.main_window_hwnd = hwnd;
        }
    }

    /// Extracts and stores the Win32 `HWND` from any window implementing `HasWindowHandle`.
    #[cfg(target_os = "windows")]
    pub fn attach_window<W: raw_window_handle::HasWindowHandle>(&self, window: &W) {
        let hwnd = window.window_handle().ok().and_then(|h| match h.as_raw() {
            raw_window_handle::RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
            _ => None,
        });
        self.set_main_window_hwnd(hwnd);
    }

    /// Explicitly destroys the live **System Tray** icon and clears Windows badge state.
    pub fn destroy_tray(&self) {
        clear_tray_event_handlers();
        if std::thread::current().id() == self.owner_thread {
            LIVE_TRAY_ICON.with(|slot| {
                slot.borrow_mut().take();
            });
            #[cfg(target_os = "windows")]
            LIVE_WINDOWS_BADGE.with(|slot| {
                slot.borrow_mut().clear();
            });
        }
        if let Ok(mut st) = self.state.lock() {
            st.last_active = false;
            st.last_applied_menu.clear();
        }
    }

    fn apply_tray_on_owner_thread(&self, request: &TrayApplyRequest) -> bool {
        if !request.visible {
            // Destroy the live tray handle so toggling `show_tray_icon` off on macOS/Linux
            // genuinely removes the System Tray icon without requiring a restart.
            LIVE_TRAY_ICON.with(|slot| {
                slot.borrow_mut().take();
            });
            if let Ok(mut st) = self.state.lock() {
                st.last_active = false;
                st.last_error = None;
                st.last_applied_menu.clear();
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
                st.last_applied_menu.clear();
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

        let menu_changed = self
            .state
            .lock()
            .map(|st| st.last_applied_menu != request.menu)
            .unwrap_or(true);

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
                if menu_changed {
                    let menu = build_muda_tray_menu(&request.menu)?;
                    existing.set_menu(Some(Box::new(menu)));
                }
                existing
                    .set_visible(true)
                    .map_err(|e| format!("set_visible failed: {e}"))?;
                Ok(())
            } else {
                let menu = build_muda_tray_menu(&request.menu)?;
                let builder = tray_icon::TrayIconBuilder::new()
                    .with_id(crate::single_instance::APP_ID)
                    .with_tooltip(request.tooltip.as_str())
                    .with_menu(Box::new(menu))
                    .with_menu_on_left_click(cfg!(target_os = "macos"))
                    .with_menu_on_right_click(true);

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
                    st.last_applied_menu = request.menu.clone();
                }
                true
            }
            Err(err) => {
                // Drop any live tray handle so visible state stays aligned with `tray_active`
                // and `QuitMode`, and clear cached menu so a later retry rebuilds it.
                LIVE_TRAY_ICON.with(|slot| {
                    slot.borrow_mut().take();
                });
                if let Ok(mut st) = self.state.lock() {
                    st.last_active = false;
                    st.last_error = Some(err);
                    st.last_applied_menu.clear();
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
            #[cfg(target_os = "windows")]
            LIVE_WINDOWS_BADGE.with(|slot| {
                slot.borrow_mut().clear();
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

    fn apply_app_badge(&self, payload: &AppBadgePayload) {
        #[cfg(target_os = "macos")]
        {
            if let Err(err) = apply_macos_app_badge(payload)
                && let Ok(mut st) = self.state.lock()
            {
                st.last_error = Some(err);
            }
        }
        #[cfg(target_os = "windows")]
        {
            if std::thread::current().id() != self.owner_thread {
                if let Ok(mut st) = self.state.lock() {
                    st.last_error =
                        Some("apply_app_badge called off owning UI thread; ignoring".to_string());
                }
                return;
            }
            let hwnd = self.state.lock().ok().and_then(|st| st.main_window_hwnd);
            if let Some(hwnd_raw) = hwnd
                && let Err(err) =
                    LIVE_WINDOWS_BADGE.with(|slot| slot.borrow_mut().apply(hwnd_raw, payload))
                && let Ok(mut st) = self.state.lock()
            {
                st.last_error = Some(err);
            }
        }
        #[cfg(target_os = "linux")]
        {
            if let Err(err) = emit_linux_launcher_badge(payload)
                && let Ok(mut st) = self.state.lock()
            {
                st.last_error = Some(err);
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = payload;
        }
    }

    fn is_system_dark_mode(&self) -> bool {
        query_os_system_dark_mode()
    }

    #[cfg(target_os = "windows")]
    fn set_main_window_hwnd(&self, hwnd: Option<isize>) {
        OsDesktopShellAdapter::set_main_window_hwnd(self, hwnd);
    }

    fn shutdown(&self) {
        self.destroy_tray();
    }
}

/// Hides a Win32 window via `ShowWindow(SW_HIDE)` so it disappears from the taskbar while
/// keeping the `HWND`, WebSockets, and taskbar overlay badge state intact.
#[cfg(target_os = "windows")]
pub fn hide_window_native<W: raw_window_handle::HasWindowHandle>(window: &W) -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

    let Some(hwnd_raw) = window.window_handle().ok().and_then(|h| match h.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
        _ => None,
    }) else {
        return false;
    };
    // SAFETY: `hwnd_raw` comes directly from GPUI's live `HasWindowHandle` on the UI thread.
    unsafe {
        let _ = ShowWindow(HWND(hwnd_raw as *mut c_void), SW_HIDE);
    }
    true
}

/// Restores a hidden or minimized Win32 window via `ShowWindow(SW_RESTORE | SW_SHOW)`.
#[cfg(target_os = "windows")]
pub fn show_window_native<W: raw_window_handle::HasWindowHandle>(window: &W) -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SW_SHOW, ShowWindow};

    let Some(hwnd_raw) = window.window_handle().ok().and_then(|h| match h.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
        _ => None,
    }) else {
        return false;
    };
    // SAFETY: `hwnd_raw` comes directly from GPUI's live `HasWindowHandle` on the UI thread.
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let cmd = if IsIconic(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, cmd);
    }
    true
}

#[cfg(target_os = "macos")]
fn apply_macos_app_badge(payload: &AppBadgePayload) -> Result<(), String> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;

    let mtm = MainThreadMarker::new()
        .ok_or_else(|| "apply_app_badge called off main thread".to_string())?;
    let app = NSApplication::sharedApplication(mtm);
    let dock_tile = app.dockTile();
    match payload.to_macos_badge() {
        Some(label) => {
            let ns_label = NSString::from_str(&label);
            dock_tile.setBadgeLabel(Some(&ns_label));
        }
        None => {
            dock_tile.setBadgeLabel(None);
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
mod windows_badge {
    use std::ffi::c_void;
    use std::ptr;

    use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, HGDIOBJ,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, HICON, ICONINFO,
    };
    use windows::core::{BOOL, HSTRING};

    use super::AppBadgePayload;
    use crate::tray_icons::{RgbaImageBuffer, render_overlay_badge};

    pub struct WindowsBadgeState {
        com_attempted: bool,
        taskbar: Option<ITaskbarList3>,
        active_hicon: Option<HICON>,
    }

    impl WindowsBadgeState {
        pub const fn new() -> Self {
            Self {
                com_attempted: false,
                taskbar: None,
                active_hicon: None,
            }
        }

        fn ensure_taskbar(&mut self) -> Result<&ITaskbarList3, String> {
            if let Some(ref tb) = self.taskbar {
                return Ok(tb);
            }
            if !self.com_attempted {
                self.com_attempted = true;
                let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                if hr != S_OK && hr != S_FALSE && hr != RPC_E_CHANGED_MODE {
                    return Err(format!("CoInitializeEx failed: 0x{:08x}", hr.0 as u32));
                }
            }
            let taskbar: ITaskbarList3 =
                unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }
                    .map_err(|e| format!("CoCreateInstance(TaskbarList) failed: {e}"))?;
            unsafe { taskbar.HrInit() }
                .map_err(|e| format!("ITaskbarList3::HrInit failed: {e}"))?;
            self.taskbar = Some(taskbar);
            Ok(self.taskbar.as_ref().expect("taskbar initialized"))
        }

        pub fn apply(&mut self, hwnd_raw: isize, payload: &AppBadgePayload) -> Result<(), String> {
            let win = payload.to_windows_badge();
            let new_hicon = match win.label.as_deref() {
                Some(label) => {
                    let img = render_overlay_badge(label, win.small);
                    Some(create_hicon_from_rgba(&img)?)
                }
                None => None,
            };

            let taskbar = match self.ensure_taskbar() {
                Ok(tb) => tb,
                Err(err) => {
                    if let Some(hicon) = new_hicon {
                        unsafe {
                            let _ = DestroyIcon(hicon);
                        }
                    }
                    return Err(err);
                }
            };

            let hwnd = HWND(hwnd_raw as *mut c_void);
            let desc = HSTRING::from(win.description.as_str());
            let set_res =
                unsafe { taskbar.SetOverlayIcon(hwnd, new_hicon.unwrap_or_default(), &desc) };

            if let Err(err) = set_res {
                if let Some(hicon) = new_hicon {
                    unsafe {
                        let _ = DestroyIcon(hicon);
                    }
                }
                return Err(format!("ITaskbarList3::SetOverlayIcon failed: {err}"));
            }

            if let Some(prev) = self.active_hicon.replace(new_hicon.unwrap_or_default())
                && !prev.is_invalid()
            {
                unsafe {
                    let _ = DestroyIcon(prev);
                }
            }
            if new_hicon.is_none() {
                self.active_hicon = None;
            }
            Ok(())
        }

        pub fn clear(&mut self) {
            if let Some(prev) = self.active_hicon.take()
                && !prev.is_invalid()
            {
                unsafe {
                    let _ = DestroyIcon(prev);
                }
            }
            self.taskbar = None;
        }
    }

    fn create_hicon_from_rgba(img: &RgbaImageBuffer) -> Result<HICON, String> {
        let w = img.width as i32;
        let h = img.height as i32;
        let bgra = img.to_bgra_premultiplied();

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB matching RGBA buffer row order
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = ptr::null_mut();
        let color_bmp =
            unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }
                .map_err(|e| format!("CreateDIBSection failed: {e}"))?;

        if bits_ptr.is_null() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(color_bmp.0));
            }
            return Err("CreateDIBSection returned null pixel buffer".to_string());
        }

        unsafe {
            ptr::copy_nonoverlapping(bgra.as_ptr(), bits_ptr as *mut u8, bgra.len());
        }

        let mask_bmp = unsafe { CreateBitmap(w, h, 1, 1, None) };
        if mask_bmp.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(color_bmp.0));
            }
            return Err("CreateBitmap mask failed".to_string());
        }

        let icon_info = ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };

        let hicon = unsafe { CreateIconIndirect(&icon_info) }
            .map_err(|e| format!("CreateIconIndirect failed: {e}"));

        unsafe {
            let _ = DeleteObject(HGDIOBJ(mask_bmp.0));
            let _ = DeleteObject(HGDIOBJ(color_bmp.0));
        }

        hicon
    }
}

#[cfg(target_os = "linux")]
fn with_linux_session_bus<T, F>(f: F) -> Result<T, String>
where
    F: FnOnce(&zbus::blocking::Connection) -> Result<T, String>,
{
    LINUX_SESSION_BUS.with(|slot| {
        let mut borrow = slot.borrow_mut();
        if borrow.is_none() {
            let conn = zbus::blocking::Connection::session()
                .map_err(|e| format!("failed to connect to Linux session bus: {e}"))?;
            *borrow = Some(conn);
        }
        let conn = borrow.as_ref().expect("session bus initialized");
        match f(conn) {
            Ok(value) => Ok(value),
            Err(err) => {
                // Drop stale connection so future D-Bus calls can reconnect cleanly.
                *borrow = None;
                Err(err)
            }
        }
    })
}

#[cfg(target_os = "linux")]
fn emit_linux_launcher_badge(payload: &AppBadgePayload) -> Result<(), String> {
    let badge = payload.to_linux_badge();
    let mut props = std::collections::HashMap::<&str, zbus::zvariant::Value<'_>>::new();
    props.insert("count", zbus::zvariant::Value::I64(badge.count));
    props.insert(
        "count-visible",
        zbus::zvariant::Value::Bool(badge.count_visible),
    );
    props.insert("urgent", zbus::zvariant::Value::Bool(badge.urgent));

    with_linux_session_bus(|conn| {
        conn.emit_signal(
            None::<&str>,
            LINUX_LAUNCHER_OBJECT_PATH,
            LINUX_LAUNCHER_INTERFACE,
            "Update",
            &(badge.app_uri.as_str(), props),
        )
        .map_err(|e| format!("failed to emit Unity LauncherEntry.Update signal: {e}"))
    })
}

#[cfg(target_os = "linux")]
fn linux_status_notifier_available() -> bool {
    with_linux_session_bus(|conn| {
        let proxy = zbus::blocking::fdo::DBusProxy::new(conn)
            .map_err(|e| format!("failed to create DBusProxy: {e}"))?;
        let name = "org.kde.StatusNotifierWatcher"
            .try_into()
            .map_err(|e| format!("invalid StatusNotifierWatcher bus name: {e}"))?;
        proxy
            .name_has_owner(name)
            .map_err(|e| format!("StatusNotifierWatcher lookup failed: {e}"))
    })
    .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn unwrap_portal_color_scheme_value(value: &zbus::zvariant::Value<'_>) -> Option<u32> {
    let mut current = value;
    while let zbus::zvariant::Value::Value(inner) = current {
        current = inner.as_ref();
    }
    match current {
        zbus::zvariant::Value::U32(code) => Some(*code),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn query_linux_portal_dark_mode() -> Option<bool> {
    with_linux_session_bus(|conn| {
        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "Read",
                &("org.freedesktop.appearance", "color-scheme"),
            )
            .map_err(|e| format!("XDG portal Settings.Read failed: {e}"))?;
        let outer: zbus::zvariant::OwnedValue = reply
            .body()
            .deserialize()
            .map_err(|e| format!("failed to deserialize portal color-scheme: {e}"))?;
        Ok(unwrap_portal_color_scheme_value(&outer).and_then(parse_portal_color_scheme))
    })
    .ok()
    .flatten()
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
    #[cfg(target_os = "windows")]
    main_window_hwnds: Vec<Option<isize>>,
    shutdown_calls: usize,
}

#[cfg(test)]
impl Default for RecordingShellState {
    fn default() -> Self {
        Self {
            tray_host_available: true,
            system_dark: false,
            tray_requests: Vec::new(),
            badge_payloads: Vec::new(),
            #[cfg(target_os = "windows")]
            main_window_hwnds: Vec::new(),
            shutdown_calls: 0,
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
                #[cfg(target_os = "windows")]
                main_window_hwnds: Vec::new(),
                shutdown_calls: 0,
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

    pub fn shutdown_calls(&self) -> usize {
        self.inner.lock().expect("lock").shutdown_calls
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

    #[cfg(target_os = "windows")]
    fn set_main_window_hwnd(&self, hwnd: Option<isize>) {
        self.inner
            .lock()
            .expect("lock")
            .main_window_hwnds
            .push(hwnd);
    }

    fn shutdown(&self) {
        self.inner.lock().expect("lock").shutdown_calls += 1;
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

        // App badge recording fake received live payloads from sync/on_badges_changed and direct calls.
        port.apply_app_badge(&AppBadgePayload::MentionCount(7));
        assert_eq!(
            port.badge_payloads(),
            vec![
                AppBadgePayload::Clear,
                AppBadgePayload::MentionCount(2),
                AppBadgePayload::MentionCount(7),
            ]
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

    #[test]
    fn app_badge_projection_computes_exact_per_os_payloads_and_gates_only_unread_dot() {
        // Clear state
        let clear = project_app_badge(&shell_badges(0, false, false), true);
        assert_eq!(clear, AppBadgePayload::Clear);
        assert_eq!(clear.to_macos_badge(), None);
        assert_eq!(
            clear.to_windows_badge(),
            WindowsBadgePayload {
                label: None,
                small: false,
                description: "You have no unread messages".to_string(),
            }
        );
        assert_eq!(
            clear.to_linux_badge(),
            LinuxLauncherBadgePayload {
                app_uri: "application://com.chotamatter.desktop.desktop".to_string(),
                count: 0,
                count_visible: false,
                urgent: false,
            }
        );

        // Unread only with show_unread_badge = true
        let unread_on = project_app_badge(&shell_badges(0, true, false), true);
        assert_eq!(unread_on, AppBadgePayload::UnreadDot);
        assert_eq!(unread_on.to_macos_badge(), Some("•".to_string()));
        assert_eq!(
            unread_on.to_windows_badge(),
            WindowsBadgePayload {
                label: Some("•".to_string()),
                small: false,
                description: "You have unread channels".to_string(),
            }
        );
        assert_eq!(
            unread_on.to_linux_badge(),
            LinuxLauncherBadgePayload {
                app_uri: "application://com.chotamatter.desktop.desktop".to_string(),
                count: 0,
                count_visible: false,
                urgent: false,
            }
        );

        // Unread only with show_unread_badge = false -> cleared
        let unread_off = project_app_badge(&shell_badges(0, true, false), false);
        assert_eq!(unread_off, AppBadgePayload::Clear);
        assert_eq!(unread_off.to_macos_badge(), None);
        assert_eq!(unread_off.to_windows_badge().label, None);
        assert_eq!(unread_off.to_linux_badge().count, 0);

        // SessionExpired only (unaffected by show_unread_badge = false)
        let expired = project_app_badge(&shell_badges(0, false, true), false);
        assert_eq!(expired, AppBadgePayload::SessionExpired);
        assert_eq!(expired.to_macos_badge(), Some("!".to_string()));
        assert_eq!(
            expired.to_windows_badge(),
            WindowsBadgePayload {
                label: Some("!".to_string()),
                small: false,
                description: "Session Expired: Please sign in to continue receiving notifications."
                    .to_string(),
            }
        );
        assert_eq!(
            expired.to_linux_badge(),
            LinuxLauncherBadgePayload {
                app_uri: "application://com.chotamatter.desktop.desktop".to_string(),
                count: 1,
                count_visible: true,
                urgent: false,
            }
        );

        // Unread + SessionExpired: Unread beats SessionExpired on macOS/Windows when enabled,
        // Linux still counts expired (+1). When show_unread_badge = false, macOS/Windows fall
        // through to SessionExpired ("!").
        let unread_and_exp_on = project_app_badge(&shell_badges(0, true, true), true);
        assert_eq!(unread_and_exp_on, AppBadgePayload::UnreadDotAndExpired);
        assert_eq!(unread_and_exp_on.to_macos_badge(), Some("•".to_string()));
        assert_eq!(
            unread_and_exp_on.to_windows_badge().label,
            Some("•".to_string())
        );
        assert_eq!(
            unread_and_exp_on.to_windows_badge().description,
            "You have unread channels"
        );
        assert_eq!(unread_and_exp_on.to_linux_badge().count, 1);
        assert!(unread_and_exp_on.to_linux_badge().count_visible);
        assert!(!unread_and_exp_on.to_linux_badge().urgent);

        let unread_and_exp_off = project_app_badge(&shell_badges(0, true, true), false);
        assert_eq!(unread_and_exp_off, AppBadgePayload::SessionExpired);
        assert_eq!(unread_and_exp_off.to_macos_badge(), Some("!".to_string()));
        assert_eq!(
            unread_and_exp_off.to_windows_badge().label,
            Some("!".to_string())
        );
        assert_eq!(unread_and_exp_off.to_linux_badge().count, 1);

        // Mentions <= 99 (unaffected by show_unread_badge = false)
        let m99 = project_app_badge(&shell_badges(99, true, false), false);
        assert_eq!(m99, AppBadgePayload::MentionCount(99));
        assert_eq!(m99.to_macos_badge(), Some("99".to_string()));
        assert_eq!(
            m99.to_windows_badge(),
            WindowsBadgePayload {
                label: Some("99".to_string()),
                small: false,
                description: "You have unread mentions (99)".to_string(),
            }
        );
        assert_eq!(
            m99.to_linux_badge(),
            LinuxLauncherBadgePayload {
                app_uri: "application://com.chotamatter.desktop.desktop".to_string(),
                count: 99,
                count_visible: true,
                urgent: true,
            }
        );

        // Mentions > 99: Windows caps at "99+" with small = true; macOS & Linux stay uncapped.
        let m150 = project_app_badge(&shell_badges(150, false, false), false);
        assert_eq!(m150, AppBadgePayload::MentionCount(150));
        assert_eq!(m150.to_macos_badge(), Some("150".to_string()));
        assert_eq!(
            m150.to_windows_badge(),
            WindowsBadgePayload {
                label: Some("99+".to_string()),
                small: true,
                description: "You have unread mentions (150)".to_string(),
            }
        );
        assert_eq!(
            m150.to_linux_badge(),
            LinuxLauncherBadgePayload {
                app_uri: "application://com.chotamatter.desktop.desktop".to_string(),
                count: 150,
                count_visible: true,
                urgent: true,
            }
        );

        // Mentions + SessionExpired: Mentions win on macOS/Windows; Linux adds +1.
        let m5_exp = project_app_badge(&shell_badges(5, true, true), false);
        assert_eq!(m5_exp, AppBadgePayload::MentionCountAndExpired(5));
        assert_eq!(m5_exp.to_macos_badge(), Some("5".to_string()));
        assert_eq!(
            m5_exp.to_windows_badge(),
            WindowsBadgePayload {
                label: Some("5".to_string()),
                small: false,
                description: "You have unread mentions (5)".to_string(),
            }
        );
        assert_eq!(
            m5_exp.to_linux_badge(),
            LinuxLauncherBadgePayload {
                app_uri: "application://com.chotamatter.desktop.desktop".to_string(),
                count: 6,
                count_visible: true,
                urgent: true,
            }
        );
    }

    #[test]
    fn coordinator_pushes_live_app_badge_updates_and_toggles_show_unread_badge() {
        let mut settings = DesktopSettings::default();
        let port = RecordingDesktopShellPort::new(true, false);
        let mut coord = DesktopShellCoordinator::new(ClosePlatform::MacOs, DEFAULT_APP_NAME);

        // Unread badges push UnreadDot immediately when show_unread_badge = true.
        let p1 = coord.update_badge(&shell_badges(0, true, false), true, &port);
        assert_eq!(p1, AppBadgePayload::UnreadDot);
        assert_eq!(coord.app_badge(), &AppBadgePayload::UnreadDot);

        // Toggling show_unread_badge off immediately clears the unread dot without restart.
        let p2 = coord.set_show_unread_badge(false, &port);
        assert_eq!(p2, AppBadgePayload::Clear);
        assert!(!coord.show_unread_badge());

        // Toggling back on restores the unread dot immediately.
        let p3 = coord.set_show_unread_badge(true, &port);
        assert_eq!(p3, AppBadgePayload::UnreadDot);

        // Mentions ignore show_unread_badge = false.
        let p4 = coord.update_badge(&shell_badges(3, true, true), false, &port);
        assert_eq!(p4, AppBadgePayload::MentionCountAndExpired(3));
        assert_eq!(
            coord.set_show_unread_badge(false, &port),
            AppBadgePayload::MentionCountAndExpired(3)
        );

        // on_settings_changed picks up show_unread_badge changes immediately.
        coord.update_badge(&shell_badges(0, true, false), true, &port);
        settings.show_unread_badge = false;
        coord.on_settings_changed(&settings, &port);
        assert_eq!(coord.app_badge(), &AppBadgePayload::Clear);

        assert_eq!(
            port.badge_payloads(),
            vec![
                AppBadgePayload::UnreadDot,
                AppBadgePayload::Clear,
                AppBadgePayload::UnreadDot,
                AppBadgePayload::MentionCountAndExpired(3),
                AppBadgePayload::MentionCountAndExpired(3),
                AppBadgePayload::UnreadDot,
                AppBadgePayload::Clear,
            ]
        );
    }

    #[test]
    fn tray_menu_spec_caps_at_nine_servers_truncates_utf8_at_50_chars_and_localizes_settings() {
        // 0 servers omits the dangling leading separator and still includes Settings/Preferences + Quit.
        assert_eq!(
            build_tray_menu_spec(&[], ClosePlatform::MacOs),
            vec![
                TrayMenuItemSpec::Settings {
                    label: "Preferences…".to_string(),
                },
                TrayMenuItemSpec::Separator,
                TrayMenuItemSpec::Quit {
                    label: "Quit".to_string(),
                },
            ]
        );
        assert_eq!(
            build_tray_menu_spec(&[], ClosePlatform::Windows),
            vec![
                TrayMenuItemSpec::Settings {
                    label: "Settings…".to_string(),
                },
                TrayMenuItemSpec::Separator,
                TrayMenuItemSpec::Quit {
                    label: "Quit".to_string(),
                },
            ]
        );

        // 11 servers: only first 9 appear; 50-char label stays exact; 51-char ASCII and
        // 51-char Unicode labels truncate at 50 Unicode scalar values + ASCII "...".
        let exact_50 = "a".repeat(50);
        let over_50_ascii = format!("{}Z", "b".repeat(50));
        let over_50_unicode = format!("{}🚀", "é".repeat(50));
        let mut servers: Vec<(crate::servers::ServerId, String)> = (1..=11)
            .map(|i| {
                (
                    crate::servers::ServerId(format!("s{i}")),
                    format!("Server {i}"),
                )
            })
            .collect();
        servers[0].1 = exact_50.clone();
        servers[1].1 = over_50_ascii;
        servers[2].1 = over_50_unicode;

        let menu = build_tray_menu_spec(&servers, ClosePlatform::Linux);
        assert_eq!(menu.len(), 9 + 4);
        assert_eq!(
            menu[0],
            TrayMenuItemSpec::Server {
                id: "s1".to_string(),
                label: exact_50,
            }
        );
        assert_eq!(
            menu[1],
            TrayMenuItemSpec::Server {
                id: "s2".to_string(),
                label: format!("{}...", "b".repeat(50)),
            }
        );
        assert_eq!(
            menu[2],
            TrayMenuItemSpec::Server {
                id: "s3".to_string(),
                label: format!("{}...", "é".repeat(50)),
            }
        );
        assert_eq!(
            menu[8],
            TrayMenuItemSpec::Server {
                id: "s9".to_string(),
                label: "Server 9".to_string(),
            }
        );
        assert_eq!(menu[9], TrayMenuItemSpec::Separator);
        assert_eq!(
            menu[10],
            TrayMenuItemSpec::Settings {
                label: "Settings…".to_string(),
            }
        );
        assert_eq!(menu[11], TrayMenuItemSpec::Separator);
        assert_eq!(
            menu[12],
            TrayMenuItemSpec::Quit {
                label: "Quit".to_string(),
            }
        );
    }

    #[test]
    fn tray_event_parsing_click_mapping_and_close_dialog_guards() {
        // Menu ID parsing round-trips cleanly.
        assert_eq!(
            parse_tray_menu_event(TRAY_MENU_ID_SETTINGS),
            Some(TrayEvent::OpenSettings)
        );
        assert_eq!(
            parse_tray_menu_event(TRAY_MENU_ID_QUIT),
            Some(TrayEvent::Quit)
        );
        assert_eq!(
            parse_tray_menu_event(&format!("{TRAY_MENU_ID_SERVER_PREFIX}srv-42")),
            Some(TrayEvent::SwitchServer(crate::servers::ServerId(
                "srv-42".to_string()
            )))
        );
        assert_eq!(parse_tray_menu_event(TRAY_MENU_ID_SERVER_PREFIX), None);
        assert_eq!(parse_tray_menu_event("unknown.id"), None);

        // macOS left click opens context menu instead of emitting TrayEvent::Click.
        assert_eq!(
            map_tray_click_event(
                ClosePlatform::MacOs,
                tray_icon::MouseButton::Left,
                tray_icon::MouseButtonState::Up,
            ),
            None
        );
        // Windows/Linux left click Up emits Click; Down and Right clicks are ignored.
        for platform in [ClosePlatform::Windows, ClosePlatform::Linux] {
            assert_eq!(
                map_tray_click_event(
                    platform,
                    tray_icon::MouseButton::Left,
                    tray_icon::MouseButtonState::Up,
                ),
                Some(TrayEvent::Click)
            );
            assert_eq!(
                map_tray_click_event(
                    platform,
                    tray_icon::MouseButton::Left,
                    tray_icon::MouseButtonState::Down,
                ),
                None
            );
            assert_eq!(
                map_tray_click_event(
                    platform,
                    tray_icon::MouseButton::Right,
                    tray_icon::MouseButtonState::Up,
                ),
                None
            );
        }

        // Close-confirmation dialog guards BOTH OpenSettings AND SwitchServer.
        assert_eq!(
            resolve_tray_event(TrayEvent::OpenSettings, true),
            TrayAction::Ignore
        );
        assert_eq!(
            resolve_tray_event(
                TrayEvent::SwitchServer(crate::servers::ServerId("s1".to_string())),
                true
            ),
            TrayAction::Ignore
        );
        assert_eq!(
            resolve_tray_event(TrayEvent::Click, true),
            TrayAction::RestoreMainWindow
        );
        assert_eq!(resolve_tray_event(TrayEvent::Quit, true), TrayAction::Quit);

        // When no dialog is open, all events route normally.
        assert_eq!(
            resolve_tray_event(TrayEvent::OpenSettings, false),
            TrayAction::OpenSettings
        );
        assert_eq!(
            resolve_tray_event(
                TrayEvent::SwitchServer(crate::servers::ServerId("s1".to_string())),
                false
            ),
            TrayAction::SwitchServer(crate::servers::ServerId("s1".to_string()))
        );
    }

    #[test]
    fn muda_tray_menu_builds_without_error_from_spec() {
        let servers = vec![
            (
                crate::servers::ServerId("srv-1".to_string()),
                "Alpha".to_string(),
            ),
            (
                crate::servers::ServerId("srv-2".to_string()),
                "Beta".to_string(),
            ),
        ];
        let spec = build_tray_menu_spec(&servers, ClosePlatform::Linux);
        assert!(build_muda_tray_menu(&spec).is_ok());
        assert_eq!(OsDesktopShellAdapter::new().last_error(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_portal_color_scheme_unwrap_handles_nested_variants() {
        use zbus::zvariant::Value;

        let direct = Value::U32(1);
        assert_eq!(unwrap_portal_color_scheme_value(&direct), Some(1));

        let single_wrapped = Value::Value(Box::new(Value::U32(2)));
        assert_eq!(unwrap_portal_color_scheme_value(&single_wrapped), Some(2));

        let double_wrapped = Value::Value(Box::new(Value::Value(Box::new(Value::U32(1)))));
        assert_eq!(unwrap_portal_color_scheme_value(&double_wrapped), Some(1));

        let wrong_type = Value::Value(Box::new(Value::Bool(true)));
        assert_eq!(unwrap_portal_color_scheme_value(&wrong_type), None);
    }
}
