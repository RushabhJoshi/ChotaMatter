use gpui_kit::component::GlobalState;
use gpui_kit::component::input;
use gpui_kit::{Action, App, Menu, MenuItem, OsAction, OsMenu, OwnedMenu, OwnedMenuItem, actions};
use serde::Deserialize;

use crate::close_lifecycle::ClosePlatform;
use crate::servers::{ServerId, ServerRuntime, ViewId, is_safe_browser_url};
use crate::zoom::ZoomShortcut;

pub const APP_NAME: &str = "ChotaMatter";
pub const DESKTOP_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MAX_DYNAMIC_SERVERS: usize = 9;
pub const MAX_DYNAMIC_TABS: usize = 9;
pub const TAB_INDENT: &str = "    ";
pub const DEFAULT_USER_GUIDE_URL: &str = "https://docs.mattermost.com/";
pub const DEFAULT_REPORT_PROBLEM_URL: &str = "https://mattermost.com/support/";

actions!(
    app_menu,
    [
        About,
        OpenSettings,
        SignInToAnotherServer,
        HideApp,
        HideOthers,
        ShowAll,
        Quit,
        NewWindow,
        NewTab,
        CloseTab,
        CloseWindow,
        Find,
        Reload,
        HardReload,
        ToggleFullScreen,
        ActualSize,
        ZoomIn,
        ZoomOut,
        ClearCurrentServerData,
        ClearAllData,
        MinimizeWindow,
        ZoomWindow,
        ShowServers,
        SelectNextTab,
        SelectPreviousTab,
        BringAllToFront,
        PopoutCopyLink,
        PopoutMoveToMainWindow,
        Noop,
    ]
);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Action)]
#[action(namespace = app_menu, no_json)]
pub struct SwitchServer {
    pub server_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Action)]
#[action(namespace = app_menu, no_json)]
pub struct SwitchTab {
    pub view_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Action)]
#[action(namespace = app_menu, no_json)]
pub struct OpenExternalUrl {
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Action)]
#[action(namespace = app_menu, no_json)]
pub struct CopyText {
    pub text: String,
}

pub type MenuPlatform = ClosePlatform;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBarMenuMode {
    /// macOS exposes the **Application Menu** via the native system menu bar (`App::set_menus`).
    SystemMenuBar,
    /// Windows and Linux custom title bars show a compact three-dot button opening the menu
    /// via `NativeMenu` / `PopupMenu`; standalone `Alt` opens it without permanent bar chrome.
    CustomTitleBarButton,
    /// Linux with `use_native_title_bar` (`WindowDecorations::Server`): standalone `Alt`
    /// toggles an in-window `AppMenuBar` (or compact Popout Menu strip).
    AltToggledMenuBar,
}

impl TitleBarMenuMode {
    pub fn for_window(platform: MenuPlatform, use_server_decorations: bool) -> Self {
        match platform {
            MenuPlatform::MacOs => Self::SystemMenuBar,
            MenuPlatform::Windows => Self::CustomTitleBarButton,
            MenuPlatform::Linux if use_server_decorations => Self::AltToggledMenuBar,
            MenuPlatform::Linux => Self::CustomTitleBarButton,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltMenuAction {
    None,
    OpenPopupMenu,
    ShowMenuBar,
    HideMenuBar,
}

fn is_alt_key_name(key: &str) -> bool {
    matches!(
        key.trim().to_ascii_lowercase().as_str(),
        "alt" | "alt_l" | "alt_r" | "left_alt" | "right_alt" | "option"
    )
}

/// Tracks standalone `Alt` press/release gestures so chords like `Alt+Tab`, `Alt+Left`,
/// or `Ctrl+Alt+T` never spuriously open or toggle the **Application Menu**.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AltMenuToggle {
    alt_down: bool,
    cancelled: bool,
}

impl AltMenuToggle {
    pub fn on_modifiers_changed(&mut self, alt: bool, other_modifier_held: bool) -> bool {
        if alt {
            if !self.alt_down {
                self.alt_down = true;
                self.cancelled = other_modifier_held;
            } else if other_modifier_held {
                self.cancelled = true;
            }
            return false;
        }

        let triggered = self.alt_down && !self.cancelled;
        self.reset();
        triggered
    }

    pub fn on_key_down(&mut self, key: &str) {
        if self.alt_down && !is_alt_key_name(key) {
            self.cancelled = true;
        }
    }

    pub fn reset(&mut self) {
        self.alt_down = false;
        self.cancelled = false;
    }
}

/// Per-window UI state driving **Application Menu** and **Popout Window** menu toggling
/// across custom and native title-bar modes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppMenuUiState {
    alt_tracker: AltMenuToggle,
    menu_bar_visible: bool,
}

impl AppMenuUiState {
    pub fn is_menu_bar_visible(&self, mode: TitleBarMenuMode) -> bool {
        mode == TitleBarMenuMode::AltToggledMenuBar && self.menu_bar_visible
    }

    pub fn handle_modifiers_changed(
        &mut self,
        alt: bool,
        other_modifier_held: bool,
        mode: TitleBarMenuMode,
    ) -> AltMenuAction {
        if mode == TitleBarMenuMode::SystemMenuBar {
            self.alt_tracker.reset();
            return AltMenuAction::None;
        }
        if !self
            .alt_tracker
            .on_modifiers_changed(alt, other_modifier_held)
        {
            return AltMenuAction::None;
        }
        match mode {
            TitleBarMenuMode::SystemMenuBar => AltMenuAction::None,
            TitleBarMenuMode::CustomTitleBarButton => AltMenuAction::OpenPopupMenu,
            TitleBarMenuMode::AltToggledMenuBar => {
                self.menu_bar_visible = !self.menu_bar_visible;
                if self.menu_bar_visible {
                    AltMenuAction::ShowMenuBar
                } else {
                    AltMenuAction::HideMenuBar
                }
            }
        }
    }

    pub fn handle_key_down(&mut self, key: &str) {
        self.alt_tracker.on_key_down(key);
    }

    pub fn dismiss_menu_bar(&mut self) -> bool {
        if self.menu_bar_visible {
            self.menu_bar_visible = false;
            true
        } else {
            false
        }
    }

    pub fn reset_alt_tracker(&mut self) {
        self.alt_tracker.reset();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppMenuServer {
    pub id: ServerId,
    pub name: String,
    pub url: String,
    pub is_active: bool,
    pub version: Option<String>,
    pub help_link: Option<String>,
    pub report_a_problem_link: Option<String>,
}

impl AppMenuServer {
    pub fn display_label(&self) -> &str {
        let name = self.name.trim();
        if name.is_empty() {
            self.url.trim()
        } else {
            name
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppMenuTab {
    pub id: ViewId,
    pub title: String,
    pub is_active: bool,
}

impl AppMenuTab {
    pub fn display_label(&self) -> &str {
        let title = self.title.trim();
        if title.is_empty() { "Tab" } else { title }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppMenuState {
    pub app_version: String,
    pub servers: Vec<AppMenuServer>,
    pub active_server_tabs: Vec<AppMenuTab>,
    pub can_create_view: bool,
}

impl AppMenuState {
    pub fn from_runtime(runtime: &ServerRuntime) -> Self {
        let switcher = runtime.switcher_snapshot();
        let active_server_id = switcher
            .rows
            .iter()
            .find(|row| row.is_active)
            .map(|row| row.id.clone());
        let tab_bar = active_server_id
            .as_ref()
            .and_then(|id| runtime.tab_bar_snapshot(id));

        let servers = switcher
            .rows
            .into_iter()
            .map(|row| {
                let (version, help_link, report_a_problem_link) = match row.remote_info {
                    Some(info) => (
                        non_empty_trimmed(&info.server_version),
                        non_empty_trimmed(&info.help_link),
                        non_empty_trimmed(&info.report_a_problem_link),
                    ),
                    None => (None, None, None),
                };
                AppMenuServer {
                    id: row.id,
                    name: row.name,
                    url: row.url,
                    is_active: row.is_active,
                    version,
                    help_link,
                    report_a_problem_link,
                }
            })
            .collect();

        let (active_server_tabs, can_create_view) = match tab_bar {
            Some(tb) => (
                tb.tabs
                    .into_iter()
                    .map(|tab| AppMenuTab {
                        id: tab.id,
                        title: tab.title,
                        is_active: tab.is_active,
                    })
                    .collect(),
                !tb.is_view_limit_reached,
            ),
            None => (Vec::new(), false),
        };

        Self {
            app_version: DESKTOP_APP_VERSION.to_string(),
            servers,
            active_server_tabs,
            can_create_view,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditActionKind {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuCommand {
    About,
    OpenSettings,
    SignInToAnotherServer,
    HideApp,
    HideOthers,
    ShowAll,
    Quit,
    NewWindow,
    NewTab,
    CloseTab,
    CloseWindow,
    Find,
    Reload,
    HardReload,
    ToggleFullScreen,
    ActualSize,
    ZoomIn,
    ZoomOut,
    ClearCurrentServerData,
    ClearAllData,
    MinimizeWindow,
    ZoomWindow,
    ShowServers,
    SwitchServer(ServerId),
    SwitchTab(ViewId),
    SelectNextTab,
    SelectPreviousTab,
    BringAllToFront,
    PopoutCopyLink,
    PopoutMoveToMainWindow,
    OpenUrl(String),
    CopyText(String),
    Noop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuRoute {
    About,
    OpenSettings,
    SignInToAnotherServer,
    HideApp,
    HideOthers,
    ShowAll,
    Quit,
    NewWindow,
    NewTab,
    CloseTab,
    CloseWindow,
    Find,
    Reload,
    HardReload,
    ToggleFullScreen,
    Zoom(ZoomShortcut),
    ClearCurrentServerData,
    ClearAllData,
    MinimizeWindow,
    ZoomWindow,
    ShowServers,
    SwitchServer(ServerId),
    SwitchTab(ViewId),
    SelectNextTab,
    SelectPreviousTab,
    BringAllToFront,
    PopoutCopyLink,
    PopoutMoveToMainWindow,
    OpenExternalUrl(String),
    CopyText(String),
    Ignore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry {
    Separator,
    Command {
        label: String,
        command: MenuCommand,
        checked: bool,
        disabled: bool,
    },
    Edit {
        label: String,
        role: EditActionKind,
    },
}

impl MenuEntry {
    fn cmd(label: impl Into<String>, command: MenuCommand) -> Self {
        Self::Command {
            label: label.into(),
            command,
            checked: false,
            disabled: false,
        }
    }

    fn cmd_disabled(label: impl Into<String>, command: MenuCommand, disabled: bool) -> Self {
        Self::Command {
            label: label.into(),
            command,
            checked: false,
            disabled,
        }
    }

    fn cmd_checked(label: impl Into<String>, command: MenuCommand, checked: bool) -> Self {
        Self::Command {
            label: label.into(),
            command,
            checked,
            disabled: false,
        }
    }

    fn edit(label: impl Into<String>, role: EditActionKind) -> Self {
        Self::Edit {
            label: label.into(),
            role,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuSection {
    pub name: String,
    pub items: Vec<MenuEntry>,
}

fn non_empty_trimmed(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Validates a **Server Remote Info** link override (or the provided default) as an
/// `http`/`https` browser URL. Returns `None` if the resolved candidate is unsafe.
pub fn resolve_safe_help_url(server_override: Option<&str>, default_url: &str) -> Option<String> {
    let candidate = server_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_url.trim());
    is_safe_browser_url(candidate).then(|| candidate.to_string())
}

pub fn format_desktop_version_copy(version: &str) -> String {
    format!("Desktop App Version {}", version.trim())
}

pub fn format_server_version_copy(version: &str) -> String {
    format!("Server Version {}", version.trim())
}

pub fn route_menu_command(command: MenuCommand) -> MenuRoute {
    match command {
        MenuCommand::About => MenuRoute::About,
        MenuCommand::OpenSettings => MenuRoute::OpenSettings,
        MenuCommand::SignInToAnotherServer => MenuRoute::SignInToAnotherServer,
        MenuCommand::HideApp => MenuRoute::HideApp,
        MenuCommand::HideOthers => MenuRoute::HideOthers,
        MenuCommand::ShowAll => MenuRoute::ShowAll,
        MenuCommand::Quit => MenuRoute::Quit,
        MenuCommand::NewWindow => MenuRoute::NewWindow,
        MenuCommand::NewTab => MenuRoute::NewTab,
        MenuCommand::CloseTab => MenuRoute::CloseTab,
        MenuCommand::CloseWindow => MenuRoute::CloseWindow,
        MenuCommand::Find => MenuRoute::Find,
        MenuCommand::Reload => MenuRoute::Reload,
        MenuCommand::HardReload => MenuRoute::HardReload,
        MenuCommand::ToggleFullScreen => MenuRoute::ToggleFullScreen,
        MenuCommand::ActualSize => MenuRoute::Zoom(ZoomShortcut::Reset),
        MenuCommand::ZoomIn => MenuRoute::Zoom(ZoomShortcut::ZoomIn),
        MenuCommand::ZoomOut => MenuRoute::Zoom(ZoomShortcut::ZoomOut),
        MenuCommand::ClearCurrentServerData => MenuRoute::ClearCurrentServerData,
        MenuCommand::ClearAllData => MenuRoute::ClearAllData,
        MenuCommand::MinimizeWindow => MenuRoute::MinimizeWindow,
        MenuCommand::ZoomWindow => MenuRoute::ZoomWindow,
        MenuCommand::ShowServers => MenuRoute::ShowServers,
        MenuCommand::SwitchServer(id) => MenuRoute::SwitchServer(id),
        MenuCommand::SwitchTab(id) => MenuRoute::SwitchTab(id),
        MenuCommand::SelectNextTab => MenuRoute::SelectNextTab,
        MenuCommand::SelectPreviousTab => MenuRoute::SelectPreviousTab,
        MenuCommand::BringAllToFront => MenuRoute::BringAllToFront,
        MenuCommand::PopoutCopyLink => MenuRoute::PopoutCopyLink,
        MenuCommand::PopoutMoveToMainWindow => MenuRoute::PopoutMoveToMainWindow,
        MenuCommand::OpenUrl(url) => {
            let trimmed = url.trim();
            if is_safe_browser_url(trimmed) {
                MenuRoute::OpenExternalUrl(trimmed.to_string())
            } else {
                MenuRoute::Ignore
            }
        }
        MenuCommand::CopyText(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                MenuRoute::Ignore
            } else {
                MenuRoute::CopyText(trimmed.to_string())
            }
        }
        MenuCommand::Noop => MenuRoute::Ignore,
    }
}

pub fn build_app_menu_model(state: &AppMenuState, platform: MenuPlatform) -> Vec<MenuSection> {
    let mut sections = Vec::with_capacity(if platform == MenuPlatform::MacOs {
        6
    } else {
        5
    });
    if platform == MenuPlatform::MacOs {
        sections.push(build_macos_app_menu(state));
    }
    sections.push(build_file_menu(state, platform));
    sections.push(build_edit_menu());
    sections.push(build_view_menu(state));
    sections.push(build_window_menu(state, platform));
    sections.push(build_help_menu(state));
    sections
}

fn build_macos_app_menu(state: &AppMenuState) -> MenuSection {
    let mut items = vec![
        MenuEntry::cmd(format!("About {APP_NAME}"), MenuCommand::About),
        MenuEntry::Separator,
        MenuEntry::cmd("Preferences…", MenuCommand::OpenSettings),
    ];
    if !state.servers.is_empty() {
        items.push(MenuEntry::cmd(
            "Sign in to Another Server",
            MenuCommand::SignInToAnotherServer,
        ));
    }
    items.extend([
        MenuEntry::Separator,
        MenuEntry::cmd(format!("Hide {APP_NAME}"), MenuCommand::HideApp),
        MenuEntry::cmd("Hide Others", MenuCommand::HideOthers),
        MenuEntry::cmd("Show All", MenuCommand::ShowAll),
        MenuEntry::Separator,
        MenuEntry::cmd(format!("Quit {APP_NAME}"), MenuCommand::Quit),
    ]);
    MenuSection {
        name: APP_NAME.to_string(),
        items,
    }
}

fn build_file_menu(state: &AppMenuState, platform: MenuPlatform) -> MenuSection {
    let has_servers = !state.servers.is_empty();
    let has_active_server = state.servers.iter().any(|s| s.is_active);
    let disable_new_view = !has_active_server || !state.can_create_view;

    let mut items = vec![
        MenuEntry::cmd_disabled("New Window", MenuCommand::NewWindow, disable_new_view),
        MenuEntry::cmd_disabled("New Tab", MenuCommand::NewTab, disable_new_view),
    ];
    if state.active_server_tabs.len() > 1 {
        items.push(MenuEntry::cmd("Close Tab", MenuCommand::CloseTab));
    }
    items.push(MenuEntry::cmd("Close Window", MenuCommand::CloseWindow));

    if platform != MenuPlatform::MacOs {
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::cmd("Settings…", MenuCommand::OpenSettings));
        if has_servers {
            items.push(MenuEntry::cmd(
                "Sign in to Another Server",
                MenuCommand::SignInToAnotherServer,
            ));
        }
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::cmd("Exit", MenuCommand::Quit));
    }

    MenuSection {
        name: "File".to_string(),
        items,
    }
}

fn build_edit_menu() -> MenuSection {
    MenuSection {
        name: "Edit".to_string(),
        items: vec![
            MenuEntry::edit("Undo", EditActionKind::Undo),
            MenuEntry::edit("Redo", EditActionKind::Redo),
            MenuEntry::Separator,
            MenuEntry::edit("Cut", EditActionKind::Cut),
            MenuEntry::edit("Copy", EditActionKind::Copy),
            MenuEntry::edit("Paste", EditActionKind::Paste),
            MenuEntry::Separator,
            MenuEntry::edit("Select All", EditActionKind::SelectAll),
        ],
    }
}

fn build_view_menu(state: &AppMenuState) -> MenuSection {
    let has_active_server = state.servers.iter().any(|s| s.is_active);
    MenuSection {
        name: "View".to_string(),
        items: vec![
            MenuEntry::cmd("Find…", MenuCommand::Find),
            MenuEntry::Separator,
            MenuEntry::cmd_disabled("Reload", MenuCommand::Reload, !has_active_server),
            MenuEntry::cmd_disabled("Hard Reload", MenuCommand::HardReload, !has_active_server),
            MenuEntry::Separator,
            MenuEntry::cmd("Toggle Full Screen", MenuCommand::ToggleFullScreen),
            MenuEntry::Separator,
            MenuEntry::cmd("Actual Size", MenuCommand::ActualSize),
            MenuEntry::cmd("Zoom In", MenuCommand::ZoomIn),
            MenuEntry::cmd("Zoom Out", MenuCommand::ZoomOut),
            MenuEntry::Separator,
            MenuEntry::cmd_disabled(
                "Clear Data for Current Server",
                MenuCommand::ClearCurrentServerData,
                !has_active_server,
            ),
            MenuEntry::cmd("Clear All Data", MenuCommand::ClearAllData),
        ],
    }
}

fn build_window_menu(state: &AppMenuState, platform: MenuPlatform) -> MenuSection {
    let has_servers = !state.servers.is_empty();
    let has_active_server = state.servers.iter().any(|s| s.is_active);

    let mut items = vec![MenuEntry::cmd("Minimize", MenuCommand::MinimizeWindow)];
    if platform == MenuPlatform::MacOs {
        items.push(MenuEntry::cmd("Zoom", MenuCommand::ZoomWindow));
    }

    if has_servers {
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::cmd("Show Servers", MenuCommand::ShowServers));
        for server in state.servers.iter().take(MAX_DYNAMIC_SERVERS) {
            items.push(MenuEntry::cmd_checked(
                server.display_label().to_string(),
                MenuCommand::SwitchServer(server.id.clone()),
                server.is_active,
            ));
            if server.is_active {
                for tab in state.active_server_tabs.iter().take(MAX_DYNAMIC_TABS) {
                    items.push(MenuEntry::cmd_checked(
                        format!("{TAB_INDENT}{}", tab.display_label()),
                        MenuCommand::SwitchTab(tab.id.clone()),
                        tab.is_active,
                    ));
                }
            }
        }
    }

    if has_active_server {
        let can_cycle_tabs = state.active_server_tabs.len() > 1;
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::cmd_disabled(
            "Select Next Tab",
            MenuCommand::SelectNextTab,
            !can_cycle_tabs,
        ));
        items.push(MenuEntry::cmd_disabled(
            "Select Previous Tab",
            MenuCommand::SelectPreviousTab,
            !can_cycle_tabs,
        ));
    }

    if platform == MenuPlatform::MacOs {
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::cmd(
            "Bring All to Front",
            MenuCommand::BringAllToFront,
        ));
    }

    MenuSection {
        name: "Window".to_string(),
        items,
    }
}

fn build_help_menu(state: &AppMenuState) -> MenuSection {
    let active_server = state.servers.iter().find(|s| s.is_active);
    let user_guide_url = resolve_safe_help_url(
        active_server.and_then(|s| s.help_link.as_deref()),
        DEFAULT_USER_GUIDE_URL,
    );
    let report_problem_url = resolve_safe_help_url(
        active_server.and_then(|s| s.report_a_problem_link.as_deref()),
        DEFAULT_REPORT_PROBLEM_URL,
    );

    let mut items = Vec::new();
    if let Some(url) = user_guide_url {
        items.push(MenuEntry::cmd("User Guide", MenuCommand::OpenUrl(url)));
    }
    if let Some(url) = report_problem_url {
        items.push(MenuEntry::cmd(
            "Report a Problem",
            MenuCommand::OpenUrl(url),
        ));
    }
    if !items.is_empty() {
        items.push(MenuEntry::Separator);
    }

    let desktop_version = format_desktop_version_copy(&state.app_version);
    items.push(MenuEntry::cmd(
        desktop_version.clone(),
        MenuCommand::CopyText(desktop_version),
    ));

    if !state.servers.is_empty() {
        items.push(MenuEntry::Separator);
        for server in &state.servers {
            items.push(MenuEntry::cmd_disabled(
                server.display_label().to_string(),
                MenuCommand::Noop,
                true,
            ));
            match server.version.as_deref().and_then(non_empty_trimmed) {
                Some(version) => {
                    let text = format_server_version_copy(&version);
                    items.push(MenuEntry::cmd(
                        format!("{TAB_INDENT}{text}"),
                        MenuCommand::CopyText(text),
                    ));
                }
                None => {
                    items.push(MenuEntry::cmd_disabled(
                        format!("{TAB_INDENT}Server Version Unavailable"),
                        MenuCommand::Noop,
                        true,
                    ));
                }
            }
        }
    }

    MenuSection {
        name: "Help".to_string(),
        items,
    }
}

fn command_to_menu_item(
    label: String,
    command: MenuCommand,
    checked: bool,
    disabled: bool,
) -> MenuItem {
    let item = match command {
        MenuCommand::About => MenuItem::action(label, About),
        MenuCommand::OpenSettings => MenuItem::action(label, OpenSettings),
        MenuCommand::SignInToAnotherServer => MenuItem::action(label, SignInToAnotherServer),
        MenuCommand::HideApp => MenuItem::action(label, HideApp),
        MenuCommand::HideOthers => MenuItem::action(label, HideOthers),
        MenuCommand::ShowAll => MenuItem::action(label, ShowAll),
        MenuCommand::Quit => MenuItem::action(label, Quit),
        MenuCommand::NewWindow => MenuItem::action(label, NewWindow),
        MenuCommand::NewTab => MenuItem::action(label, NewTab),
        MenuCommand::CloseTab => MenuItem::action(label, CloseTab),
        MenuCommand::CloseWindow => MenuItem::action(label, CloseWindow),
        MenuCommand::Find => MenuItem::action(label, Find),
        MenuCommand::Reload => MenuItem::action(label, Reload),
        MenuCommand::HardReload => MenuItem::action(label, HardReload),
        MenuCommand::ToggleFullScreen => MenuItem::action(label, ToggleFullScreen),
        MenuCommand::ActualSize => MenuItem::action(label, ActualSize),
        MenuCommand::ZoomIn => MenuItem::action(label, ZoomIn),
        MenuCommand::ZoomOut => MenuItem::action(label, ZoomOut),
        MenuCommand::ClearCurrentServerData => MenuItem::action(label, ClearCurrentServerData),
        MenuCommand::ClearAllData => MenuItem::action(label, ClearAllData),
        MenuCommand::MinimizeWindow => MenuItem::action(label, MinimizeWindow),
        MenuCommand::ZoomWindow => MenuItem::action(label, ZoomWindow),
        MenuCommand::ShowServers => MenuItem::action(label, ShowServers),
        MenuCommand::SwitchServer(server_id) => MenuItem::action(
            label,
            SwitchServer {
                server_id: server_id.0,
            },
        ),
        MenuCommand::SwitchTab(view_id) => {
            MenuItem::action(label, SwitchTab { view_id: view_id.0 })
        }
        MenuCommand::SelectNextTab => MenuItem::action(label, SelectNextTab),
        MenuCommand::SelectPreviousTab => MenuItem::action(label, SelectPreviousTab),
        MenuCommand::BringAllToFront => MenuItem::action(label, BringAllToFront),
        MenuCommand::PopoutCopyLink => MenuItem::action(label, PopoutCopyLink),
        MenuCommand::PopoutMoveToMainWindow => MenuItem::action(label, PopoutMoveToMainWindow),
        MenuCommand::OpenUrl(url) => MenuItem::action(label, OpenExternalUrl { url }),
        MenuCommand::CopyText(text) => MenuItem::action(label, CopyText { text }),
        MenuCommand::Noop => MenuItem::action(label, Noop),
    };
    item.checked(checked).disabled(disabled)
}

fn edit_to_menu_item(label: String, role: EditActionKind) -> MenuItem {
    match role {
        EditActionKind::Undo => MenuItem::os_action(label, input::Undo, OsAction::Undo),
        EditActionKind::Redo => MenuItem::os_action(label, input::Redo, OsAction::Redo),
        EditActionKind::Cut => MenuItem::os_action(label, input::Cut, OsAction::Cut),
        EditActionKind::Copy => MenuItem::os_action(label, input::Copy, OsAction::Copy),
        EditActionKind::Paste => MenuItem::os_action(label, input::Paste, OsAction::Paste),
        EditActionKind::SelectAll => {
            MenuItem::os_action(label, input::SelectAll, OsAction::SelectAll)
        }
    }
}

pub fn build_gpui_menus(sections: Vec<MenuSection>) -> Vec<Menu> {
    sections
        .into_iter()
        .map(|section| {
            let items = section.items.into_iter().map(|entry| match entry {
                MenuEntry::Separator => MenuItem::separator(),
                MenuEntry::Command {
                    label,
                    command,
                    checked,
                    disabled,
                } => command_to_menu_item(label, command, checked, disabled),
                MenuEntry::Edit { label, role } => edit_to_menu_item(label, role),
            });
            Menu::new(section.name).items(items)
        })
        .collect()
}

/// Builds the compact **Popout Window** menu model shared across Windows, Linux, and macOS.
pub fn build_popout_menu_model(can_copy_link: bool) -> MenuSection {
    MenuSection {
        name: "Popout Menu".to_string(),
        items: vec![
            MenuEntry::cmd_disabled("Copy Link", MenuCommand::PopoutCopyLink, !can_copy_link),
            MenuEntry::cmd("Move to Main Window", MenuCommand::PopoutMoveToMainWindow),
            MenuEntry::Separator,
            MenuEntry::cmd("Close Window", MenuCommand::CloseWindow),
        ],
    }
}

/// Converts [`build_popout_menu_model`] into a GPUI [`Menu`] for `NativeMenu` / popup display.
pub fn build_popout_gpui_menu(can_copy_link: bool) -> Menu {
    build_gpui_menus(vec![build_popout_menu_model(can_copy_link)])
        .into_iter()
        .next()
        .expect("popout menu section is always non-empty")
}

/// Wraps the full **Application Menu** sections as submenus inside a single root [`Menu`]
/// suitable for `gpui_kit::component::native_menu::NativeMenu::from(...)` on Windows and Linux.
pub fn build_app_popup_menu(state: &AppMenuState, platform: MenuPlatform) -> Menu {
    let sections = build_app_menu_model(state, platform);
    let submenus = build_gpui_menus(sections)
        .into_iter()
        .map(MenuItem::submenu);
    Menu::new(APP_NAME).items(submenus)
}

fn owned_menu_to_menu(menu: OwnedMenu) -> Menu {
    let items = menu.items.into_iter().map(|item| match item {
        OwnedMenuItem::Separator => MenuItem::Separator,
        OwnedMenuItem::Submenu(sub) => MenuItem::Submenu(owned_menu_to_menu(sub)),
        OwnedMenuItem::SystemMenu(sys) => MenuItem::SystemMenu(OsMenu {
            name: sys.name,
            menu_type: sys.menu_type,
        }),
        OwnedMenuItem::Action {
            name,
            action,
            os_action,
            checked,
            disabled,
        } => MenuItem::Action {
            name: name.into(),
            action,
            os_action,
            checked,
            disabled,
        },
    });
    Menu::new(menu.name).items(items).disabled(menu.disabled)
}

/// Installs the **Application Menu** into both GPUI's native menu bar (`App::set_menus`, used
/// by macOS `NSMenu`) and `gpui-component`'s `GlobalState::app_menus` (read by `AppMenuBar`).
pub fn install_app_menus(state: &AppMenuState, platform: MenuPlatform, cx: &mut App) {
    let sections = build_app_menu_model(state, platform);
    let owned: Vec<OwnedMenu> = build_gpui_menus(sections)
        .into_iter()
        .map(Menu::owned)
        .collect();
    cx.set_menus(owned.iter().cloned().map(owned_menu_to_menu));
    GlobalState::global_mut(cx).set_app_menus(owned);
}

/// Registers global GPUI action listeners for every non-`Edit` **Application Menu** action.
/// `Edit` actions (`Undo`/`Redo`/`Cut`/`Copy`/`Paste`/`SelectAll`) intentionally remain routed
/// to the focused `InputState` and macOS `OsAction` selectors.
pub fn register_menu_action_handlers<F>(cx: &mut App, dispatch: F)
where
    F: Fn(MenuCommand, &mut App) + Clone + 'static,
{
    macro_rules! on_unit {
        ($action:ty, $cmd:expr) => {{
            let dispatch = dispatch.clone();
            cx.on_action::<$action>(move |_, cx| dispatch($cmd, cx));
        }};
    }

    on_unit!(About, MenuCommand::About);
    on_unit!(OpenSettings, MenuCommand::OpenSettings);
    on_unit!(SignInToAnotherServer, MenuCommand::SignInToAnotherServer);
    on_unit!(HideApp, MenuCommand::HideApp);
    on_unit!(HideOthers, MenuCommand::HideOthers);
    on_unit!(ShowAll, MenuCommand::ShowAll);
    on_unit!(Quit, MenuCommand::Quit);
    on_unit!(NewWindow, MenuCommand::NewWindow);
    on_unit!(NewTab, MenuCommand::NewTab);
    on_unit!(CloseTab, MenuCommand::CloseTab);
    on_unit!(CloseWindow, MenuCommand::CloseWindow);
    on_unit!(Find, MenuCommand::Find);
    on_unit!(Reload, MenuCommand::Reload);
    on_unit!(HardReload, MenuCommand::HardReload);
    on_unit!(ToggleFullScreen, MenuCommand::ToggleFullScreen);
    on_unit!(ActualSize, MenuCommand::ActualSize);
    on_unit!(ZoomIn, MenuCommand::ZoomIn);
    on_unit!(ZoomOut, MenuCommand::ZoomOut);
    on_unit!(ClearCurrentServerData, MenuCommand::ClearCurrentServerData);
    on_unit!(ClearAllData, MenuCommand::ClearAllData);
    on_unit!(MinimizeWindow, MenuCommand::MinimizeWindow);
    on_unit!(ZoomWindow, MenuCommand::ZoomWindow);
    on_unit!(ShowServers, MenuCommand::ShowServers);
    on_unit!(SelectNextTab, MenuCommand::SelectNextTab);
    on_unit!(SelectPreviousTab, MenuCommand::SelectPreviousTab);
    on_unit!(BringAllToFront, MenuCommand::BringAllToFront);
    on_unit!(PopoutCopyLink, MenuCommand::PopoutCopyLink);
    on_unit!(PopoutMoveToMainWindow, MenuCommand::PopoutMoveToMainWindow);

    {
        let dispatch = dispatch.clone();
        cx.on_action::<SwitchServer>(move |action, cx| {
            dispatch(
                MenuCommand::SwitchServer(ServerId(action.server_id.clone())),
                cx,
            );
        });
    }
    {
        let dispatch = dispatch.clone();
        cx.on_action::<SwitchTab>(move |action, cx| {
            dispatch(MenuCommand::SwitchTab(ViewId(action.view_id.clone())), cx);
        });
    }
    {
        let dispatch = dispatch.clone();
        cx.on_action::<OpenExternalUrl>(move |action, cx| {
            dispatch(MenuCommand::OpenUrl(action.url.clone()), cx);
        });
    }
    {
        let dispatch = dispatch.clone();
        cx.on_action::<CopyText>(move |action, cx| {
            dispatch(MenuCommand::CopyText(action.text.clone()), cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::OwnedMenuItem;

    use super::*;
    use crate::servers::{InMemoryCredentialStore, RuntimeConfig, ServerRemoteInfo};

    fn sample_server(idx: usize, is_active: bool, version: Option<&str>) -> AppMenuServer {
        AppMenuServer {
            id: ServerId(format!("srv-{idx}")),
            name: format!("Server {idx}"),
            url: format!("https://mm{idx}.example.com"),
            is_active,
            version: version.map(str::to_string),
            help_link: None,
            report_a_problem_link: None,
        }
    }

    fn sample_tab(idx: usize, is_active: bool) -> AppMenuTab {
        AppMenuTab {
            id: ViewId(format!("tab-{idx}")),
            title: format!("Channel {idx}"),
            is_active,
        }
    }

    fn section<'a>(sections: &'a [MenuSection], name: &str) -> &'a MenuSection {
        sections
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("missing menu section '{name}'"))
    }

    fn labels(section: &MenuSection) -> Vec<&str> {
        section
            .items
            .iter()
            .filter_map(|item| match item {
                MenuEntry::Command { label, .. } | MenuEntry::Edit { label, .. } => {
                    Some(label.as_str())
                }
                MenuEntry::Separator => None,
            })
            .collect()
    }

    fn find_cmd<'a>(section: &'a MenuSection, label: &str) -> (&'a MenuCommand, bool, bool) {
        section
            .items
            .iter()
            .find_map(|item| match item {
                MenuEntry::Command {
                    label: l,
                    command,
                    checked,
                    disabled,
                } if l == label => Some((command, *checked, *disabled)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing menu item '{label}' in '{}'", section.name))
    }

    #[test]
    fn os_conditional_top_level_menus_match_spec() {
        let state = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![sample_server(1, true, Some("10.0.0"))],
            active_server_tabs: vec![sample_tab(1, true)],
            can_create_view: true,
        };

        let mac_names: Vec<String> = build_app_menu_model(&state, MenuPlatform::MacOs)
            .into_iter()
            .map(|s| s.name)
            .collect();
        let win_names: Vec<String> = build_app_menu_model(&state, MenuPlatform::Windows)
            .into_iter()
            .map(|s| s.name)
            .collect();
        let linux_names: Vec<String> = build_app_menu_model(&state, MenuPlatform::Linux)
            .into_iter()
            .map(|s| s.name)
            .collect();

        assert_eq!(
            mac_names,
            vec!["ChotaMatter", "File", "Edit", "View", "Window", "Help"]
        );
        assert_eq!(win_names, vec!["File", "Edit", "View", "Window", "Help"]);
        assert_eq!(linux_names, vec!["File", "Edit", "View", "Window", "Help"]);
    }

    #[test]
    fn macos_app_menu_gates_sign_in_to_another_server() {
        let empty = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![],
            active_server_tabs: vec![],
            can_create_view: false,
        };
        let mac_empty = build_app_menu_model(&empty, MenuPlatform::MacOs);
        assert_eq!(
            labels(section(&mac_empty, "ChotaMatter")),
            vec![
                "About ChotaMatter",
                "Preferences…",
                "Hide ChotaMatter",
                "Hide Others",
                "Show All",
                "Quit ChotaMatter",
            ]
        );

        let with_server = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![sample_server(1, true, None)],
            active_server_tabs: vec![sample_tab(1, true)],
            can_create_view: true,
        };
        let mac_with = build_app_menu_model(&with_server, MenuPlatform::MacOs);
        assert_eq!(
            labels(section(&mac_with, "ChotaMatter")),
            vec![
                "About ChotaMatter",
                "Preferences…",
                "Sign in to Another Server",
                "Hide ChotaMatter",
                "Hide Others",
                "Show All",
                "Quit ChotaMatter",
            ]
        );
    }

    #[test]
    fn file_menu_gates_close_tab_platform_items_and_view_limit() {
        let one_tab_limited = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![sample_server(1, true, None)],
            active_server_tabs: vec![sample_tab(1, true)],
            can_create_view: false,
        };

        let mac = build_app_menu_model(&one_tab_limited, MenuPlatform::MacOs);
        let mac_file = section(&mac, "File");
        assert_eq!(
            labels(mac_file),
            vec!["New Window", "New Tab", "Close Window"]
        );
        assert!(find_cmd(mac_file, "New Window").2);
        assert!(find_cmd(mac_file, "New Tab").2);

        let linux = build_app_menu_model(&one_tab_limited, MenuPlatform::Linux);
        let linux_file = section(&linux, "File");
        assert_eq!(
            labels(linux_file),
            vec![
                "New Window",
                "New Tab",
                "Close Window",
                "Settings…",
                "Sign in to Another Server",
                "Exit",
            ]
        );

        let two_tabs_no_limit = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![sample_server(1, true, None)],
            active_server_tabs: vec![sample_tab(1, true), sample_tab(2, false)],
            can_create_view: true,
        };
        let win = build_app_menu_model(&two_tabs_no_limit, MenuPlatform::Windows);
        let win_file = section(&win, "File");
        assert_eq!(
            labels(win_file),
            vec![
                "New Window",
                "New Tab",
                "Close Tab",
                "Close Window",
                "Settings…",
                "Sign in to Another Server",
                "Exit",
            ]
        );
        assert!(!find_cmd(win_file, "New Window").2);
        assert!(!find_cmd(win_file, "New Tab").2);

        let no_servers = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![],
            active_server_tabs: vec![],
            can_create_view: false,
        };
        let win_empty = build_app_menu_model(&no_servers, MenuPlatform::Windows);
        assert_eq!(
            labels(section(&win_empty, "File")),
            vec!["New Window", "New Tab", "Close Window", "Settings…", "Exit"]
        );
    }

    #[test]
    fn edit_and_view_menus_omit_electron_and_deferred_items_and_keep_fullscreen_on_all_oses() {
        let state = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![sample_server(1, true, None)],
            active_server_tabs: vec![sample_tab(1, true)],
            can_create_view: true,
        };

        for platform in [
            MenuPlatform::MacOs,
            MenuPlatform::Windows,
            MenuPlatform::Linux,
        ] {
            let model = build_app_menu_model(&state, platform);
            assert_eq!(
                labels(section(&model, "Edit")),
                vec!["Undo", "Redo", "Cut", "Copy", "Paste", "Select All"]
            );
            assert_eq!(
                labels(section(&model, "View")),
                vec![
                    "Find…",
                    "Reload",
                    "Hard Reload",
                    "Toggle Full Screen",
                    "Actual Size",
                    "Zoom In",
                    "Zoom Out",
                    "Clear Data for Current Server",
                    "Clear All Data",
                ]
            );
        }

        let no_server = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![],
            active_server_tabs: vec![],
            can_create_view: false,
        };
        let model = build_app_menu_model(&no_server, MenuPlatform::Linux);
        let view = section(&model, "View");
        assert!(find_cmd(view, "Reload").2);
        assert!(find_cmd(view, "Hard Reload").2);
        assert!(find_cmd(view, "Clear Data for Current Server").2);
        assert!(!find_cmd(view, "Clear All Data").2);
    }

    #[test]
    fn window_menu_caps_servers_and_indented_active_tabs_at_nine() {
        let servers: Vec<AppMenuServer> =
            (1..=12).map(|i| sample_server(i, i == 2, None)).collect();
        let tabs: Vec<AppMenuTab> = (1..=11).map(|i| sample_tab(i, i == 3)).collect();
        let state = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers,
            active_server_tabs: tabs,
            can_create_view: true,
        };

        let mac = build_app_menu_model(&state, MenuPlatform::MacOs);
        let mac_window = section(&mac, "Window");
        let mac_labels = labels(mac_window);
        assert_eq!(mac_labels[0], "Minimize");
        assert_eq!(mac_labels[1], "Zoom");
        assert_eq!(mac_labels[2], "Show Servers");
        assert_eq!(mac_labels[3], "Server 1");
        assert_eq!(mac_labels[4], "Server 2");
        assert_eq!(mac_labels[5], "    Channel 1");
        assert_eq!(mac_labels[13], "    Channel 9");
        assert!(!mac_labels.contains(&"    Channel 10"));
        assert_eq!(mac_labels[14], "Server 3");
        assert_eq!(mac_labels[20], "Server 9");
        assert!(!mac_labels.contains(&"Server 10"));
        assert_eq!(
            &mac_labels[21..],
            &[
                "Select Next Tab",
                "Select Previous Tab",
                "Bring All to Front"
            ]
        );

        assert!(find_cmd(mac_window, "Server 2").1);
        assert!(!find_cmd(mac_window, "Server 1").1);
        assert!(find_cmd(mac_window, "    Channel 3").1);
        assert!(!find_cmd(mac_window, "    Channel 1").1);
        assert!(!find_cmd(mac_window, "Select Next Tab").2);

        let linux = build_app_menu_model(&state, MenuPlatform::Linux);
        let linux_labels = labels(section(&linux, "Window"));
        assert!(!linux_labels.contains(&"Zoom"));
        assert!(!linux_labels.contains(&"Bring All to Front"));
    }

    #[test]
    fn help_menu_validates_urls_and_formats_copyable_versions() {
        assert_eq!(
            resolve_safe_help_url(None, DEFAULT_USER_GUIDE_URL).as_deref(),
            Some(DEFAULT_USER_GUIDE_URL)
        );
        assert_eq!(
            resolve_safe_help_url(Some("   "), DEFAULT_USER_GUIDE_URL).as_deref(),
            Some(DEFAULT_USER_GUIDE_URL)
        );
        assert_eq!(
            resolve_safe_help_url(Some("https://docs.corp.test/guide"), DEFAULT_USER_GUIDE_URL)
                .as_deref(),
            Some("https://docs.corp.test/guide")
        );
        assert_eq!(
            resolve_safe_help_url(Some("http://intranet.local/help"), DEFAULT_USER_GUIDE_URL)
                .as_deref(),
            Some("http://intranet.local/help")
        );
        assert_eq!(
            resolve_safe_help_url(Some("javascript:alert(1)"), DEFAULT_USER_GUIDE_URL),
            None
        );
        assert_eq!(
            resolve_safe_help_url(Some("file:///etc/passwd"), DEFAULT_REPORT_PROBLEM_URL),
            None
        );

        let mut active = sample_server(1, true, Some("10.2.1"));
        active.help_link = Some("https://help.corp.test".to_string());
        active.report_a_problem_link = Some("javascript:alert(1)".to_string());
        let unknown = sample_server(2, false, Some("   "));
        let state = AppMenuState {
            app_version: "1.4.2".to_string(),
            servers: vec![active, unknown],
            active_server_tabs: vec![sample_tab(1, true)],
            can_create_view: true,
        };

        let model = build_app_menu_model(&state, MenuPlatform::Linux);
        let help = section(&model, "Help");
        let help_labels = labels(help);
        assert_eq!(
            help_labels,
            vec![
                "User Guide",
                "Desktop App Version 1.4.2",
                "Server 1",
                "    Server Version 10.2.1",
                "Server 2",
                "    Server Version Unavailable",
            ]
        );
        assert_eq!(
            find_cmd(help, "User Guide").0,
            &MenuCommand::OpenUrl("https://help.corp.test".to_string())
        );
        assert_eq!(
            find_cmd(help, "Desktop App Version 1.4.2").0,
            &MenuCommand::CopyText("Desktop App Version 1.4.2".to_string())
        );
        assert!(find_cmd(help, "Server 1").2);
        assert!(!find_cmd(help, "    Server Version 10.2.1").2);
        assert_eq!(
            find_cmd(help, "    Server Version 10.2.1").0,
            &MenuCommand::CopyText("Server Version 10.2.1".to_string())
        );
        assert!(find_cmd(help, "    Server Version Unavailable").2);

        // Ensure deferred Help items are omitted
        for forbidden in ["Check for Updates", "Show Logs", "Run Diagnostics"] {
            assert!(!help_labels.contains(&forbidden));
        }
    }

    #[test]
    fn gpui_menu_builder_attaches_real_actions_and_macos_os_actions() {
        let state = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![sample_server(1, true, Some("9.11.0"))],
            active_server_tabs: vec![sample_tab(1, true), sample_tab(2, false)],
            can_create_view: true,
        };

        let owned: Vec<OwnedMenu> =
            build_gpui_menus(build_app_menu_model(&state, MenuPlatform::MacOs))
                .into_iter()
                .map(Menu::owned)
                .collect();

        let edit = owned.iter().find(|m| m.name.as_ref() == "Edit").unwrap();
        let os_actions: Vec<Option<OsAction>> = edit
            .items
            .iter()
            .filter_map(|item| match item {
                OwnedMenuItem::Action { os_action, .. } => Some(*os_action),
                _ => None,
            })
            .collect();
        assert!(
            os_actions
                == vec![
                    Some(OsAction::Undo),
                    Some(OsAction::Redo),
                    Some(OsAction::Cut),
                    Some(OsAction::Copy),
                    Some(OsAction::Paste),
                    Some(OsAction::SelectAll),
                ]
        );

        let window = owned.iter().find(|m| m.name.as_ref() == "Window").unwrap();
        let server_action = window.items.iter().find_map(|item| match item {
            OwnedMenuItem::Action { name, action, .. } if name == "Server 1" => Some(action),
            _ => None,
        });
        let downcast = server_action
            .expect("Server 1 action")
            .as_any()
            .downcast_ref::<SwitchServer>()
            .expect("SwitchServer downcast");
        assert_eq!(downcast.server_id, "srv-1");

        // Ensure every menu section across all 3 platforms has a real action for every entry.
        for platform in [
            MenuPlatform::MacOs,
            MenuPlatform::Windows,
            MenuPlatform::Linux,
        ] {
            let model = build_app_menu_model(&state, platform);
            let expected_count: usize = model
                .iter()
                .map(|s| {
                    s.items
                        .iter()
                        .filter(|e| !matches!(e, MenuEntry::Separator))
                        .count()
                })
                .sum();
            let built: Vec<OwnedMenu> = build_gpui_menus(model)
                .into_iter()
                .map(Menu::owned)
                .collect();
            let actual_count: usize = built
                .iter()
                .map(|m| {
                    m.items
                        .iter()
                        .filter(|item| matches!(item, OwnedMenuItem::Action { .. }))
                        .count()
                })
                .sum();
            assert_eq!(actual_count, expected_count);
        }
    }

    #[test]
    fn route_menu_command_validates_urls_and_maps_zoom_and_copy() {
        assert_eq!(
            route_menu_command(MenuCommand::ActualSize),
            MenuRoute::Zoom(ZoomShortcut::Reset)
        );
        assert_eq!(
            route_menu_command(MenuCommand::ZoomIn),
            MenuRoute::Zoom(ZoomShortcut::ZoomIn)
        );
        assert_eq!(
            route_menu_command(MenuCommand::ZoomOut),
            MenuRoute::Zoom(ZoomShortcut::ZoomOut)
        );
        assert_eq!(
            route_menu_command(MenuCommand::OpenUrl("https://mattermost.com".to_string())),
            MenuRoute::OpenExternalUrl("https://mattermost.com".to_string())
        );
        assert_eq!(
            route_menu_command(MenuCommand::OpenUrl("javascript:alert(1)".to_string())),
            MenuRoute::Ignore
        );
        assert_eq!(
            route_menu_command(MenuCommand::CopyText("   ".to_string())),
            MenuRoute::Ignore
        );
        assert_eq!(
            route_menu_command(MenuCommand::CopyText("Server Version 10.0.0".to_string())),
            MenuRoute::CopyText("Server Version 10.0.0".to_string())
        );
        assert_eq!(route_menu_command(MenuCommand::Noop), MenuRoute::Ignore);
    }

    #[test]
    fn app_menu_state_reads_servers_tabs_and_remote_info_from_runtime() {
        let mut runtime = ServerRuntime::empty(
            RuntimeConfig::with_path(None),
            Box::new(InMemoryCredentialStore::default()),
        );
        let (srv_id, _) = runtime
            .add_server(
                "Alpha".to_string(),
                "https://alpha.example.com".to_string(),
                Some(ServerRemoteInfo {
                    server_version: "10.3.0".to_string(),
                    site_name: "Alpha".to_string(),
                    site_url: "https://alpha.example.com".to_string(),
                    help_link: "https://help.alpha.example.com".to_string(),
                    report_a_problem_link: String::new(),
                }),
                None,
            )
            .expect("add server");

        let state = AppMenuState::from_runtime(&runtime);
        assert_eq!(state.servers.len(), 1);
        assert_eq!(state.servers[0].id, srv_id);
        assert_eq!(state.servers[0].name, "Alpha");
        assert!(state.servers[0].is_active);
        assert_eq!(state.servers[0].version.as_deref(), Some("10.3.0"));
        assert_eq!(
            state.servers[0].help_link.as_deref(),
            Some("https://help.alpha.example.com")
        );
        assert_eq!(state.servers[0].report_a_problem_link, None);
        assert_eq!(state.active_server_tabs.len(), 1);
        assert!(state.can_create_view);
    }

    #[test]
    fn popout_menu_model_gates_copy_link_and_routes_shared_actions() {
        let with_link = build_popout_menu_model(true);
        assert_eq!(with_link.name, "Popout Menu");
        assert_eq!(
            labels(&with_link),
            vec!["Copy Link", "Move to Main Window", "Close Window"]
        );
        let (copy_cmd, copy_checked, copy_disabled) = find_cmd(&with_link, "Copy Link");
        assert_eq!(copy_cmd, &MenuCommand::PopoutCopyLink);
        assert!(!copy_checked);
        assert!(!copy_disabled);
        let (move_cmd, _, move_disabled) = find_cmd(&with_link, "Move to Main Window");
        assert_eq!(move_cmd, &MenuCommand::PopoutMoveToMainWindow);
        assert!(!move_disabled);
        let (close_cmd, _, close_disabled) = find_cmd(&with_link, "Close Window");
        assert_eq!(close_cmd, &MenuCommand::CloseWindow);
        assert!(!close_disabled);

        let without_link = build_popout_menu_model(false);
        assert!(find_cmd(&without_link, "Copy Link").2);
        assert!(!find_cmd(&without_link, "Move to Main Window").2);
        assert!(!find_cmd(&without_link, "Close Window").2);

        let built = build_popout_gpui_menu(false).owned();
        assert_eq!(built.name.as_ref(), "Popout Menu");
        let copy_item = built.items.iter().find_map(|item| match item {
            OwnedMenuItem::Action {
                name,
                action,
                disabled,
                ..
            } if name == "Copy Link" => Some((action, *disabled)),
            _ => None,
        });
        let (action, disabled) = copy_item.expect("Copy Link action");
        assert!(disabled);
        assert!(action.as_any().is::<PopoutCopyLink>());

        assert_eq!(
            route_menu_command(MenuCommand::PopoutCopyLink),
            MenuRoute::PopoutCopyLink
        );
        assert_eq!(
            route_menu_command(MenuCommand::PopoutMoveToMainWindow),
            MenuRoute::PopoutMoveToMainWindow
        );
    }

    #[test]
    fn alt_menu_toggle_triggers_only_on_standalone_alt_tap() {
        let mut toggle = AltMenuToggle::default();

        // Standalone Alt press/release fires once.
        assert!(!toggle.on_modifiers_changed(true, false));
        assert!(toggle.on_modifiers_changed(false, false));
        assert!(!toggle.on_modifiers_changed(false, false));

        // Pressing Alt key event itself does not cancel the tap.
        assert!(!toggle.on_modifiers_changed(true, false));
        toggle.on_key_down("alt");
        toggle.on_key_down("option");
        assert!(toggle.on_modifiers_changed(false, false));

        // AltGraph (international AltGr) cancels the gesture instead of toggling the menu.
        assert!(!toggle.on_modifiers_changed(true, false));
        toggle.on_key_down("AltGraph");
        assert!(!toggle.on_modifiers_changed(false, false));

        // Alt+Tab / Alt+Left / Alt+f cancel the gesture.
        assert!(!toggle.on_modifiers_changed(true, false));
        toggle.on_key_down("tab");
        assert!(!toggle.on_modifiers_changed(false, false));

        assert!(!toggle.on_modifiers_changed(true, false));
        toggle.on_key_down("left");
        assert!(!toggle.on_modifiers_changed(false, false));

        // Alt combined with another modifier before or during hold cancels the gesture.
        assert!(!toggle.on_modifiers_changed(true, true));
        assert!(!toggle.on_modifiers_changed(true, false));
        assert!(!toggle.on_modifiers_changed(false, false));

        assert!(!toggle.on_modifiers_changed(true, false));
        assert!(!toggle.on_modifiers_changed(true, true));
        assert!(!toggle.on_modifiers_changed(false, false));

        // Blur reset cancels an in-flight Alt press.
        assert!(!toggle.on_modifiers_changed(true, false));
        toggle.reset();
        assert!(!toggle.on_modifiers_changed(false, false));
    }

    #[test]
    fn title_bar_menu_mode_and_alt_ui_state_transitions() {
        assert_eq!(
            TitleBarMenuMode::for_window(MenuPlatform::MacOs, false),
            TitleBarMenuMode::SystemMenuBar
        );
        assert_eq!(
            TitleBarMenuMode::for_window(MenuPlatform::MacOs, true),
            TitleBarMenuMode::SystemMenuBar
        );
        assert_eq!(
            TitleBarMenuMode::for_window(MenuPlatform::Windows, false),
            TitleBarMenuMode::CustomTitleBarButton
        );
        assert_eq!(
            TitleBarMenuMode::for_window(MenuPlatform::Windows, true),
            TitleBarMenuMode::CustomTitleBarButton
        );
        assert_eq!(
            TitleBarMenuMode::for_window(MenuPlatform::Linux, false),
            TitleBarMenuMode::CustomTitleBarButton
        );
        assert_eq!(
            TitleBarMenuMode::for_window(MenuPlatform::Linux, true),
            TitleBarMenuMode::AltToggledMenuBar
        );

        let mut ui = AppMenuUiState::default();
        // macOS ignores standalone Alt.
        assert_eq!(
            ui.handle_modifiers_changed(true, false, TitleBarMenuMode::SystemMenuBar),
            AltMenuAction::None
        );
        assert_eq!(
            ui.handle_modifiers_changed(false, false, TitleBarMenuMode::SystemMenuBar),
            AltMenuAction::None
        );
        assert!(!ui.is_menu_bar_visible(TitleBarMenuMode::SystemMenuBar));

        // Custom title bar opens popup menu without making menu bar visible.
        assert_eq!(
            ui.handle_modifiers_changed(true, false, TitleBarMenuMode::CustomTitleBarButton),
            AltMenuAction::None
        );
        assert_eq!(
            ui.handle_modifiers_changed(false, false, TitleBarMenuMode::CustomTitleBarButton),
            AltMenuAction::OpenPopupMenu
        );
        assert!(!ui.is_menu_bar_visible(TitleBarMenuMode::CustomTitleBarButton));

        // Linux native title bar toggles AppMenuBar visibility on standalone Alt taps.
        assert!(!ui.is_menu_bar_visible(TitleBarMenuMode::AltToggledMenuBar));
        assert_eq!(
            ui.handle_modifiers_changed(true, false, TitleBarMenuMode::AltToggledMenuBar),
            AltMenuAction::None
        );
        assert_eq!(
            ui.handle_modifiers_changed(false, false, TitleBarMenuMode::AltToggledMenuBar),
            AltMenuAction::ShowMenuBar
        );
        assert!(ui.is_menu_bar_visible(TitleBarMenuMode::AltToggledMenuBar));

        // Chorded Alt+f does not hide the open menu bar.
        assert_eq!(
            ui.handle_modifiers_changed(true, false, TitleBarMenuMode::AltToggledMenuBar),
            AltMenuAction::None
        );
        ui.handle_key_down("f");
        assert_eq!(
            ui.handle_modifiers_changed(false, false, TitleBarMenuMode::AltToggledMenuBar),
            AltMenuAction::None
        );
        assert!(ui.is_menu_bar_visible(TitleBarMenuMode::AltToggledMenuBar));

        // Second standalone Alt hides it.
        assert_eq!(
            ui.handle_modifiers_changed(true, false, TitleBarMenuMode::AltToggledMenuBar),
            AltMenuAction::None
        );
        assert_eq!(
            ui.handle_modifiers_changed(false, false, TitleBarMenuMode::AltToggledMenuBar),
            AltMenuAction::HideMenuBar
        );
        assert!(!ui.is_menu_bar_visible(TitleBarMenuMode::AltToggledMenuBar));

        // dismiss_menu_bar returns true only when transitioning from visible -> hidden.
        assert!(!ui.dismiss_menu_bar());
        assert_eq!(
            ui.handle_modifiers_changed(true, false, TitleBarMenuMode::AltToggledMenuBar),
            AltMenuAction::None
        );
        assert_eq!(
            ui.handle_modifiers_changed(false, false, TitleBarMenuMode::AltToggledMenuBar),
            AltMenuAction::ShowMenuBar
        );
        assert!(ui.dismiss_menu_bar());
        assert!(!ui.is_menu_bar_visible(TitleBarMenuMode::AltToggledMenuBar));
    }

    #[test]
    fn app_popup_menu_wraps_win_and_linux_sections_as_submenus() {
        let state = AppMenuState {
            app_version: "0.1.0".to_string(),
            servers: vec![sample_server(1, true, Some("10.0.0"))],
            active_server_tabs: vec![sample_tab(1, true)],
            can_create_view: true,
        };

        for platform in [MenuPlatform::Windows, MenuPlatform::Linux] {
            let root = build_app_popup_menu(&state, platform).owned();
            assert_eq!(root.name.as_ref(), APP_NAME);
            let names: Vec<&str> = root
                .items
                .iter()
                .filter_map(|item| match item {
                    OwnedMenuItem::Submenu(sub) => Some(sub.name.as_ref()),
                    _ => None,
                })
                .collect();
            assert_eq!(names, vec!["File", "Edit", "View", "Window", "Help"]);
            for item in &root.items {
                if let OwnedMenuItem::Submenu(sub) = item {
                    assert!(
                        sub.items
                            .iter()
                            .any(|entry| matches!(entry, OwnedMenuItem::Action { .. })),
                        "submenu '{}' should contain actionable items",
                        sub.name
                    );
                }
            }
        }
    }
}
