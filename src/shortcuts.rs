use gpui_kit::Keystroke;

use crate::zoom::ZoomShortcut;

/// Normalized keyboard event input independent of GPUI window context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInput<'a> {
    pub key: &'a str,
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    pub platform: bool,
    pub is_macos: bool,
}

impl<'a> KeyInput<'a> {
    pub fn from_gpui(ks: &'a Keystroke) -> Self {
        Self {
            key: ks.key.as_str(),
            control: ks.modifiers.control,
            shift: ks.modifiers.shift,
            alt: ks.modifiers.alt,
            platform: ks.modifiers.platform,
            is_macos: cfg!(target_os = "macos"),
        }
    }

    fn has_any_modifier(&self) -> bool {
        self.control || self.shift || self.alt || self.platform
    }

    fn matches_primary_only(&self) -> bool {
        !self.shift && !self.alt && matches_primary_modifier(self)
    }
}

/// Modal dialogs that block all Tier 3 workspace, server, tab, and post shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveModal {
    CloseDialog,
    DesktopSettings,
    ServerConfirm,
    EditServer,
    AddServer,
    Profile,
    UserSettings,
    CustomStatus,
    OooReset,
    DndCustom,
    Forward,
}

/// Non-modal workspace overlays dismissed innermost-first by `Escape`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DismissableSurface {
    ServerSwitcher,
    AccountMenu,
    PostOverlay,
    ComposerPopover,
    SearchDropdown,
    RightHandSidebar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MainWindowKeyContext {
    pub signed_in: bool,
    pub active_modal: Option<ActiveModal>,
    pub server_switcher_open: bool,
    pub active_dismissable: Option<DismissableSurface>,
    pub text_input_focused: bool,
    pub has_active_shortcut_post: bool,
    pub quick_reactions_enabled: bool,
    pub is_on_last_tab: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PopoutWindowKeyContext {
    pub menu_open: bool,
    pub inline_rhs_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDispatchContext {
    Main(MainWindowKeyContext),
    Popout(PopoutWindowKeyContext),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostKeyAction {
    Reply,
    Forward,
    MarkUnread,
    ToggleSave,
    TogglePin,
    CopyLink,
    CopyText,
    OpenEmojiPicker,
    OpenActionMenu,
    QuickReaction(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    // Tier 1: App-wide (always active, including over modals and in Popout Windows)
    Quit,
    Zoom(ZoomShortcut),
    ToggleFullscreen,

    // Tier 1.5: Desktop Settings (never stacks over another modal)
    OpenDesktopSettings,
    CloseDesktopSettings,

    // Tier 2: Modal dismissal (any open modal blocks Tier 3 shortcuts)
    DismissModal(ActiveModal),

    // Tier 3: Main Window
    ToggleServerSwitcher,
    SwitchServer(usize),
    ServerSwitcherKey,
    CloseMainWindow,
    NewTab,
    NewWindow,
    CloseActiveTab,
    NextTab,
    PreviousTab,
    SwitchTab(usize),
    ReloadView,
    HardReloadView,
    FocusChannelFilter,
    OpenSearch,
    ToggleRecentMentions,
    ToggleFormattingBar,
    DismissSurface(DismissableSurface),
    PostAction(PostKeyAction),

    // Tier 3: Popout Window
    ClosePopoutWindow,
    ReloadPopout { hard: bool },
    DismissPopoutMenu,
    DismissPopoutInlineRhs,
}

/// Resolves a keystroke against the unified **Main Window** / **Popout Window**
/// precedence rules:
/// 1. App-wide (`CmdOrCtrl+Q`, Zoom, `F11` / `Ctrl+Cmd+F`) always wins.
/// 2. `CmdOrCtrl+,` toggles **Desktop Settings** open/closed without stacking over another modal
///    (and raises/opens from **Popout Windows**).
/// 3. Any open modal handles `Escape` and blocks all Tier 3 shortcuts.
/// 4. Non-modal workspace shortcuts require exact modifiers and respect focus gating.
pub fn resolve_key(key: &KeyInput<'_>, ctx: KeyDispatchContext) -> Option<KeyAction> {
    if is_quit_shortcut(key) {
        return Some(KeyAction::Quit);
    }
    if let Some(zoom) = parse_zoom_shortcut(key) {
        return Some(KeyAction::Zoom(zoom));
    }
    if is_toggle_fullscreen_shortcut(key) {
        return Some(KeyAction::ToggleFullscreen);
    }

    match ctx {
        KeyDispatchContext::Main(main) => resolve_main_key(key, main),
        KeyDispatchContext::Popout(popout) => resolve_popout_key(key, popout),
    }
}

fn resolve_main_key(key: &KeyInput<'_>, ctx: MainWindowKeyContext) -> Option<KeyAction> {
    if let Some(modal) = ctx.active_modal {
        if modal == ActiveModal::DesktopSettings
            && (is_desktop_settings_shortcut(key) || key.key == "escape")
        {
            return Some(KeyAction::CloseDesktopSettings);
        }
        if key.key == "escape" {
            return Some(KeyAction::DismissModal(modal));
        }
        return None;
    }

    if is_desktop_settings_shortcut(key) {
        return Some(KeyAction::OpenDesktopSettings);
    }

    if let Some(action) = parse_global_server_shortcut(key) {
        return Some(action);
    }

    if ctx.server_switcher_open && is_server_switcher_key(key) {
        return Some(KeyAction::ServerSwitcherKey);
    }

    if is_close_main_window_shortcut(key) {
        return Some(KeyAction::CloseMainWindow);
    }

    if !ctx.signed_in {
        if is_close_tab_shortcut(key) {
            return Some(KeyAction::CloseMainWindow);
        }
        return None;
    }

    if let Some(action) = parse_tab_shortcut(key, ctx.is_on_last_tab) {
        return Some(action);
    }

    if key.matches_primary_only() {
        if key.key.eq_ignore_ascii_case("k") {
            return Some(KeyAction::FocusChannelFilter);
        }
        if key.key.eq_ignore_ascii_case("f") {
            return Some(KeyAction::OpenSearch);
        }
    }

    if matches_primary_modifier(key) && key.shift && !key.alt && key.key.eq_ignore_ascii_case("m") {
        return Some(KeyAction::ToggleRecentMentions);
    }

    if key.control && key.alt && !key.shift && !key.platform && key.key.eq_ignore_ascii_case("t") {
        return Some(KeyAction::ToggleFormattingBar);
    }

    if key.key == "escape" {
        return ctx.active_dismissable.map(KeyAction::DismissSurface);
    }

    if !ctx.text_input_focused && ctx.has_active_shortcut_post && !key.has_any_modifier() {
        return parse_post_action(key.key, ctx.quick_reactions_enabled).map(KeyAction::PostAction);
    }

    None
}

fn resolve_popout_key(key: &KeyInput<'_>, ctx: PopoutWindowKeyContext) -> Option<KeyAction> {
    if is_desktop_settings_shortcut(key) {
        return Some(KeyAction::OpenDesktopSettings);
    }
    if is_close_tab_shortcut(key) {
        return Some(KeyAction::ClosePopoutWindow);
    }
    if !key.alt && matches_primary_modifier(key) && key.key.eq_ignore_ascii_case("r") {
        return Some(KeyAction::ReloadPopout { hard: key.shift });
    }
    if key.key == "escape" {
        if ctx.menu_open {
            return Some(KeyAction::DismissPopoutMenu);
        }
        if ctx.inline_rhs_open {
            return Some(KeyAction::DismissPopoutInlineRhs);
        }
    }
    None
}

fn matches_primary_modifier(key: &KeyInput<'_>) -> bool {
    if key.is_macos {
        key.platform && !key.control
    } else {
        key.control && !key.platform
    }
}

fn is_quit_shortcut(key: &KeyInput<'_>) -> bool {
    key.matches_primary_only() && key.key.eq_ignore_ascii_case("q")
}

fn is_desktop_settings_shortcut(key: &KeyInput<'_>) -> bool {
    key.matches_primary_only() && key.key == ","
}

fn is_toggle_fullscreen_shortcut(key: &KeyInput<'_>) -> bool {
    if key.is_macos {
        key.control && key.platform && !key.shift && !key.alt && key.key.eq_ignore_ascii_case("f")
    } else {
        !key.has_any_modifier() && key.key.eq_ignore_ascii_case("f11")
    }
}

fn is_close_main_window_shortcut(key: &KeyInput<'_>) -> bool {
    matches_primary_modifier(key) && key.shift && !key.alt && key.key.eq_ignore_ascii_case("w")
}

fn is_close_tab_shortcut(key: &KeyInput<'_>) -> bool {
    key.matches_primary_only() && key.key.eq_ignore_ascii_case("w")
}

fn parse_zoom_shortcut(key: &KeyInput<'_>) -> Option<ZoomShortcut> {
    if key.alt || !matches_primary_modifier(key) {
        return None;
    }
    match key.key {
        "0" if !key.shift => Some(ZoomShortcut::Reset),
        "=" | "+" => Some(ZoomShortcut::ZoomIn),
        k if k.eq_ignore_ascii_case("plus") => Some(ZoomShortcut::ZoomIn),
        "-" | "_" => Some(ZoomShortcut::ZoomOut),
        _ => None,
    }
}

fn parse_global_server_shortcut(key: &KeyInput<'_>) -> Option<KeyAction> {
    let modifiers_match = if key.is_macos {
        key.platform && key.control && !key.alt && !key.shift
    } else {
        key.control && key.shift && !key.alt && !key.platform
    };
    if !modifiers_match {
        return None;
    }
    if key.key.eq_ignore_ascii_case("s") {
        return Some(KeyAction::ToggleServerSwitcher);
    }
    parse_shortcut_digit(key.key).map(KeyAction::SwitchServer)
}

fn is_server_switcher_key(key: &KeyInput<'_>) -> bool {
    if key.key == "escape" {
        return true;
    }
    if key.has_any_modifier() {
        return false;
    }
    matches!(key.key, "up" | "down" | "enter") || matches!(parse_shortcut_digit(key.key), Some(_))
}

fn parse_tab_shortcut(key: &KeyInput<'_>, is_on_last_tab: bool) -> Option<KeyAction> {
    if key.alt {
        return None;
    }

    // Ctrl+Tab and Ctrl+Shift+Tab use Control across all platforms.
    if key.key.eq_ignore_ascii_case("tab") {
        if key.control && !key.platform {
            return Some(if key.shift {
                KeyAction::PreviousTab
            } else {
                KeyAction::NextTab
            });
        }
        return None;
    }

    if !matches_primary_modifier(key) {
        return None;
    }

    if key.key.eq_ignore_ascii_case("r") {
        return Some(if key.shift {
            KeyAction::HardReloadView
        } else {
            KeyAction::ReloadView
        });
    }

    if key.shift {
        return None;
    }

    if key.key.eq_ignore_ascii_case("w") {
        return Some(if is_on_last_tab {
            KeyAction::CloseMainWindow
        } else {
            KeyAction::CloseActiveTab
        });
    }
    if key.key.eq_ignore_ascii_case("t") {
        return Some(KeyAction::NewTab);
    }
    if key.key.eq_ignore_ascii_case("n") {
        return Some(KeyAction::NewWindow);
    }
    parse_shortcut_digit(key.key).map(KeyAction::SwitchTab)
}

pub(crate) fn parse_shortcut_digit(key: &str) -> Option<usize> {
    match key {
        "1" | "!" => Some(1),
        "2" | "@" => Some(2),
        "3" | "#" => Some(3),
        "4" | "$" => Some(4),
        "5" | "%" => Some(5),
        "6" | "^" => Some(6),
        "7" | "&" => Some(7),
        "8" | "*" => Some(8),
        "9" | "(" => Some(9),
        _ => None,
    }
}

fn parse_post_action(key: &str, quick_reactions_enabled: bool) -> Option<PostKeyAction> {
    match key {
        "r" => Some(PostKeyAction::Reply),
        "f" => Some(PostKeyAction::Forward),
        "u" => Some(PostKeyAction::MarkUnread),
        "s" => Some(PostKeyAction::ToggleSave),
        "p" => Some(PostKeyAction::TogglePin),
        "k" => Some(PostKeyAction::CopyLink),
        "c" => Some(PostKeyAction::CopyText),
        "e" => Some(PostKeyAction::OpenEmojiPicker),
        "m" => Some(PostKeyAction::OpenActionMenu),
        "1" if quick_reactions_enabled => Some(PostKeyAction::QuickReaction(0)),
        "2" if quick_reactions_enabled => Some(PostKeyAction::QuickReaction(1)),
        "3" if quick_reactions_enabled => Some(PostKeyAction::QuickReaction(2)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key<'a>(
        k: &'a str,
        control: bool,
        shift: bool,
        alt: bool,
        platform: bool,
        is_macos: bool,
    ) -> KeyInput<'a> {
        KeyInput {
            key: k,
            control,
            shift,
            alt,
            platform,
            is_macos,
        }
    }

    fn main_ctx() -> MainWindowKeyContext {
        MainWindowKeyContext {
            signed_in: true,
            ..Default::default()
        }
    }

    fn popout_ctx() -> PopoutWindowKeyContext {
        PopoutWindowKeyContext::default()
    }

    const ALL_MODALS: [ActiveModal; 11] = [
        ActiveModal::CloseDialog,
        ActiveModal::DesktopSettings,
        ActiveModal::ServerConfirm,
        ActiveModal::EditServer,
        ActiveModal::AddServer,
        ActiveModal::Profile,
        ActiveModal::UserSettings,
        ActiveModal::CustomStatus,
        ActiveModal::OooReset,
        ActiveModal::DndCustom,
        ActiveModal::Forward,
    ];

    #[test]
    fn tier1_shortcuts_win_across_platforms_signed_out_modals_and_popouts() {
        let contexts = vec![
            KeyDispatchContext::Main(MainWindowKeyContext {
                signed_in: false,
                ..Default::default()
            }),
            KeyDispatchContext::Main(main_ctx()),
            KeyDispatchContext::Popout(popout_ctx()),
        ]
        .into_iter()
        .chain(ALL_MODALS.into_iter().map(|m| {
            KeyDispatchContext::Main(MainWindowKeyContext {
                active_modal: Some(m),
                ..main_ctx()
            })
        }))
        .collect::<Vec<_>>();

        for ctx in contexts {
            // Quit
            assert_eq!(
                resolve_key(&key("q", true, false, false, false, false), ctx),
                Some(KeyAction::Quit)
            );
            assert_eq!(
                resolve_key(&key("Q", false, false, false, true, true), ctx),
                Some(KeyAction::Quit)
            );
            // Zoom
            assert_eq!(
                resolve_key(&key("0", true, false, false, false, false), ctx),
                Some(KeyAction::Zoom(ZoomShortcut::Reset))
            );
            assert_eq!(
                resolve_key(&key("=", true, true, false, false, false), ctx),
                Some(KeyAction::Zoom(ZoomShortcut::ZoomIn))
            );
            assert_eq!(
                resolve_key(&key("Plus", false, false, false, true, true), ctx),
                Some(KeyAction::Zoom(ZoomShortcut::ZoomIn))
            );
            assert_eq!(
                resolve_key(&key("-", true, false, false, false, false), ctx),
                Some(KeyAction::Zoom(ZoomShortcut::ZoomOut))
            );
            assert_eq!(
                resolve_key(&key("_", false, true, false, true, true), ctx),
                Some(KeyAction::Zoom(ZoomShortcut::ZoomOut))
            );
            // Fullscreen
            assert_eq!(
                resolve_key(&key("f11", false, false, false, false, false), ctx),
                Some(KeyAction::ToggleFullscreen)
            );
            assert_eq!(
                resolve_key(&key("F", true, false, false, true, true), ctx),
                Some(KeyAction::ToggleFullscreen)
            );
        }

        // Wrong modifiers rejected for Tier 1
        let m = KeyDispatchContext::Main(main_ctx());
        assert_eq!(
            resolve_key(&key("q", true, true, false, false, false), m),
            None
        );
        assert_eq!(
            resolve_key(&key("q", false, false, false, true, false), m),
            None
        );
        assert_eq!(
            resolve_key(&key("q", true, false, false, false, true), m),
            None
        );
        assert_eq!(
            resolve_key(&key("0", true, true, false, false, false), m),
            None
        );
        assert_eq!(
            resolve_key(&key("=", true, false, true, false, false), m),
            None
        );
        assert_eq!(
            resolve_key(&key("f11", true, false, false, false, false), m),
            None
        );
        assert_eq!(
            resolve_key(&key("f", false, false, false, true, true), m),
            Some(KeyAction::OpenSearch)
        );
        assert_eq!(
            resolve_key(&key("f", true, true, false, true, true), m),
            None
        );
        // Plain typing never triggers zoom
        for ch in ["0", "=", "+", "plus", "-", "_"] {
            assert_eq!(
                resolve_key(&key(ch, false, false, false, false, false), m),
                None
            );
        }
    }

    #[test]
    fn desktop_settings_shortcut_toggles_cleanly_and_never_stacks_over_other_modals() {
        let open_ctx = KeyDispatchContext::Main(main_ctx());
        assert_eq!(
            resolve_key(&key(",", true, false, false, false, false), open_ctx),
            Some(KeyAction::OpenDesktopSettings)
        );
        assert_eq!(
            resolve_key(&key(",", false, false, false, true, true), open_ctx),
            Some(KeyAction::OpenDesktopSettings)
        );
        assert_eq!(
            resolve_key(&key(",", true, true, false, false, false), open_ctx),
            None
        );
        assert_eq!(
            resolve_key(&key(",", true, false, true, false, false), open_ctx),
            None
        );

        let ds_open = KeyDispatchContext::Main(MainWindowKeyContext {
            active_modal: Some(ActiveModal::DesktopSettings),
            ..main_ctx()
        });
        assert_eq!(
            resolve_key(&key(",", true, false, false, false, false), ds_open),
            Some(KeyAction::CloseDesktopSettings)
        );
        assert_eq!(
            resolve_key(&key("escape", false, false, false, false, false), ds_open),
            Some(KeyAction::CloseDesktopSettings)
        );

        for modal in ALL_MODALS
            .into_iter()
            .filter(|m| *m != ActiveModal::DesktopSettings)
        {
            let ctx = KeyDispatchContext::Main(MainWindowKeyContext {
                active_modal: Some(modal),
                ..main_ctx()
            });
            assert_eq!(
                resolve_key(&key(",", true, false, false, false, false), ctx),
                None,
                "CmdOrCtrl+, must not stack over {modal:?}"
            );
        }

        // Popout always raises/opens Desktop Settings (never toggles closed)
        assert_eq!(
            resolve_key(
                &key(",", true, false, false, false, false),
                KeyDispatchContext::Popout(popout_ctx())
            ),
            Some(KeyAction::OpenDesktopSettings)
        );
    }

    #[test]
    fn every_modal_blocks_all_tier3_shortcuts_and_dismisses_on_escape() {
        for modal in ALL_MODALS {
            let ctx = KeyDispatchContext::Main(MainWindowKeyContext {
                active_modal: Some(modal),
                server_switcher_open: true,
                has_active_shortcut_post: true,
                quick_reactions_enabled: true,
                ..main_ctx()
            });

            let expected_escape = if modal == ActiveModal::DesktopSettings {
                KeyAction::CloseDesktopSettings
            } else {
                KeyAction::DismissModal(modal)
            };
            assert_eq!(
                resolve_key(&key("escape", false, false, false, false, false), ctx),
                Some(expected_escape)
            );

            // Blocked workspace/server/tab/post chords
            assert_eq!(
                resolve_key(&key("s", true, true, false, false, false), ctx),
                None
            );
            assert_eq!(
                resolve_key(&key("2", true, true, false, false, false), ctx),
                None
            );
            assert_eq!(
                resolve_key(&key("w", true, true, false, false, false), ctx),
                None
            );
            assert_eq!(
                resolve_key(&key("w", true, false, false, false, false), ctx),
                None
            );
            assert_eq!(
                resolve_key(&key("t", true, false, false, false, false), ctx),
                None
            );
            assert_eq!(
                resolve_key(&key("k", true, false, false, false, false), ctx),
                None
            );
            assert_eq!(
                resolve_key(&key("f", true, false, false, false, false), ctx),
                None
            );
            assert_eq!(
                resolve_key(&key("m", true, true, false, false, false), ctx),
                None
            );
            assert_eq!(
                resolve_key(&key("t", true, false, true, false, false), ctx),
                None
            );
            for post_key in ["r", "f", "u", "s", "p", "k", "c", "e", "m", "1", "2", "3"] {
                assert_eq!(
                    resolve_key(&key(post_key, false, false, false, false, false), ctx),
                    None,
                    "post shortcut {post_key:?} leaked through modal {modal:?}"
                );
            }
        }
    }

    #[test]
    fn signed_out_allows_server_switcher_and_window_close_only() {
        let ctx = KeyDispatchContext::Main(MainWindowKeyContext {
            signed_in: false,
            has_active_shortcut_post: true,
            ..Default::default()
        });
        assert_eq!(
            resolve_key(&key("s", true, true, false, false, false), ctx),
            Some(KeyAction::ToggleServerSwitcher)
        );
        assert_eq!(
            resolve_key(&key("2", true, false, false, true, true), ctx),
            Some(KeyAction::SwitchServer(2))
        );
        assert_eq!(
            resolve_key(&key("w", true, false, false, false, false), ctx),
            Some(KeyAction::CloseMainWindow)
        );
        assert_eq!(
            resolve_key(&key("w", true, true, false, false, false), ctx),
            Some(KeyAction::CloseMainWindow)
        );
        assert_eq!(
            resolve_key(&key("t", true, false, false, false, false), ctx),
            None
        );
        assert_eq!(
            resolve_key(&key("k", true, false, false, false, false), ctx),
            None
        );
        assert_eq!(
            resolve_key(&key("r", false, false, false, false, false), ctx),
            None
        );
    }

    #[test]
    fn exact_modifiers_and_platform_server_vs_tab_separation() {
        let ctx = KeyDispatchContext::Main(main_ctx());

        // Strict CmdOrCtrl+K / F / Shift+M / Ctrl+Alt+T
        assert_eq!(
            resolve_key(&key("k", true, false, false, false, false), ctx),
            Some(KeyAction::FocusChannelFilter)
        );
        assert_eq!(
            resolve_key(&key("k", true, true, false, false, false), ctx),
            None
        );
        assert_eq!(
            resolve_key(&key("k", true, false, true, false, false), ctx),
            None
        );
        assert_eq!(
            resolve_key(&key("f", true, true, false, false, false), ctx),
            None
        );
        assert_eq!(
            resolve_key(&key("f", true, false, true, false, false), ctx),
            None
        );
        assert_eq!(
            resolve_key(&key("m", true, true, false, false, false), ctx),
            Some(KeyAction::ToggleRecentMentions)
        );
        assert_eq!(
            resolve_key(&key("m", true, true, true, false, false), ctx),
            None
        );
        assert_eq!(
            resolve_key(&key("t", true, false, true, false, false), ctx),
            Some(KeyAction::ToggleFormattingBar)
        );
        assert_eq!(
            resolve_key(&key("t", true, true, true, false, false), ctx),
            None
        );
        assert_eq!(
            resolve_key(&key("t", true, false, true, true, true), ctx),
            None
        );

        // Win/Linux: Ctrl+Shift+2 -> SwitchServer, Ctrl+2 -> SwitchTab
        assert_eq!(
            resolve_key(&key("2", true, true, false, false, false), ctx),
            Some(KeyAction::SwitchServer(2))
        );
        assert_eq!(
            resolve_key(&key("2", true, false, false, false, false), ctx),
            Some(KeyAction::SwitchTab(2))
        );

        // macOS: Cmd+Ctrl+2 -> SwitchServer, Cmd+2 -> SwitchTab, Ctrl+Tab stays Ctrl
        assert_eq!(
            resolve_key(&key("2", true, false, false, true, true), ctx),
            Some(KeyAction::SwitchServer(2))
        );
        assert_eq!(
            resolve_key(&key("3", false, false, false, true, true), ctx),
            Some(KeyAction::SwitchTab(3))
        );
        assert_eq!(
            resolve_key(&key("tab", true, false, false, false, true), ctx),
            Some(KeyAction::NextTab)
        );
        assert_eq!(
            resolve_key(&key("tab", true, true, false, false, true), ctx),
            Some(KeyAction::PreviousTab)
        );
        assert_eq!(
            resolve_key(&key("t", false, false, false, true, true), ctx),
            Some(KeyAction::NewTab)
        );
        assert_eq!(
            resolve_key(&key("n", false, false, false, true, true), ctx),
            Some(KeyAction::NewWindow)
        );
        assert_eq!(
            resolve_key(&key("r", false, false, false, true, true), ctx),
            Some(KeyAction::ReloadView)
        );
        assert_eq!(
            resolve_key(&key("r", false, true, false, true, true), ctx),
            Some(KeyAction::HardReloadView)
        );
    }

    #[test]
    fn tab_close_and_window_close_semantics() {
        let multi = KeyDispatchContext::Main(MainWindowKeyContext {
            is_on_last_tab: false,
            ..main_ctx()
        });
        let single = KeyDispatchContext::Main(MainWindowKeyContext {
            is_on_last_tab: true,
            ..main_ctx()
        });
        assert_eq!(
            resolve_key(&key("w", true, false, false, false, false), multi),
            Some(KeyAction::CloseActiveTab)
        );
        assert_eq!(
            resolve_key(&key("w", true, false, false, false, false), single),
            Some(KeyAction::CloseMainWindow)
        );
        assert_eq!(
            resolve_key(&key("w", true, true, false, false, false), multi),
            Some(KeyAction::CloseMainWindow)
        );
        assert_eq!(
            resolve_key(&key("w", false, true, false, true, true), single),
            Some(KeyAction::CloseMainWindow)
        );
    }

    #[test]
    fn post_shortcuts_require_unfocused_input_no_shift_and_quick_reactions_flag() {
        let active = KeyDispatchContext::Main(MainWindowKeyContext {
            has_active_shortcut_post: true,
            quick_reactions_enabled: true,
            ..main_ctx()
        });
        assert_eq!(
            resolve_key(&key("r", false, false, false, false, false), active),
            Some(KeyAction::PostAction(PostKeyAction::Reply))
        );
        // Shift must reject single-letter post shortcuts
        assert_eq!(
            resolve_key(&key("r", false, true, false, false, false), active),
            None
        );
        assert_eq!(
            resolve_key(&key("1", false, false, false, false, false), active),
            Some(KeyAction::PostAction(PostKeyAction::QuickReaction(0)))
        );

        let no_reactions = KeyDispatchContext::Main(MainWindowKeyContext {
            has_active_shortcut_post: true,
            quick_reactions_enabled: false,
            ..main_ctx()
        });
        assert_eq!(
            resolve_key(&key("1", false, false, false, false, false), no_reactions),
            None
        );

        let typing = KeyDispatchContext::Main(MainWindowKeyContext {
            has_active_shortcut_post: true,
            quick_reactions_enabled: true,
            text_input_focused: true,
            ..main_ctx()
        });
        assert_eq!(
            resolve_key(&key("r", false, false, false, false, false), typing),
            None
        );

        let no_post = KeyDispatchContext::Main(MainWindowKeyContext {
            has_active_shortcut_post: false,
            quick_reactions_enabled: true,
            ..main_ctx()
        });
        assert_eq!(
            resolve_key(&key("r", false, false, false, false, false), no_post),
            None
        );
    }

    #[test]
    fn server_switcher_and_dismissable_surface_routing() {
        let sw_ctx = KeyDispatchContext::Main(MainWindowKeyContext {
            server_switcher_open: true,
            active_dismissable: Some(DismissableSurface::ServerSwitcher),
            ..main_ctx()
        });
        for k in ["down", "up", "enter", "escape", "2"] {
            assert_eq!(
                resolve_key(&key(k, false, false, false, false, false), sw_ctx),
                Some(KeyAction::ServerSwitcherKey)
            );
        }

        for surface in [
            DismissableSurface::AccountMenu,
            DismissableSurface::PostOverlay,
            DismissableSurface::ComposerPopover,
            DismissableSurface::SearchDropdown,
            DismissableSurface::RightHandSidebar,
        ] {
            let ctx = KeyDispatchContext::Main(MainWindowKeyContext {
                active_dismissable: Some(surface),
                ..main_ctx()
            });
            assert_eq!(
                resolve_key(&key("escape", false, false, false, false, false), ctx),
                Some(KeyAction::DismissSurface(surface))
            );
        }
    }

    #[test]
    fn popout_window_parity_and_strict_close() {
        let both_open = KeyDispatchContext::Popout(PopoutWindowKeyContext {
            menu_open: true,
            inline_rhs_open: true,
        });
        let rhs_only = KeyDispatchContext::Popout(PopoutWindowKeyContext {
            menu_open: false,
            inline_rhs_open: true,
        });
        let plain = KeyDispatchContext::Popout(popout_ctx());

        // Strict CmdOrCtrl+W (Shift rejected)
        assert_eq!(
            resolve_key(&key("w", true, false, false, false, false), plain),
            Some(KeyAction::ClosePopoutWindow)
        );
        assert_eq!(
            resolve_key(&key("w", false, false, false, true, true), plain),
            Some(KeyAction::ClosePopoutWindow)
        );
        assert_eq!(
            resolve_key(&key("w", true, true, false, false, false), plain),
            None
        );

        // Reload
        assert_eq!(
            resolve_key(&key("r", true, false, false, false, false), plain),
            Some(KeyAction::ReloadPopout { hard: false })
        );
        assert_eq!(
            resolve_key(&key("r", false, true, false, true, true), plain),
            Some(KeyAction::ReloadPopout { hard: true })
        );

        // Escape priority: menu before inline RHS
        assert_eq!(
            resolve_key(&key("escape", false, false, false, false, false), both_open),
            Some(KeyAction::DismissPopoutMenu)
        );
        assert_eq!(
            resolve_key(&key("escape", false, false, false, false, false), rhs_only),
            Some(KeyAction::DismissPopoutInlineRhs)
        );
        assert_eq!(
            resolve_key(&key("escape", false, false, false, false, false), plain),
            None
        );
    }
}
