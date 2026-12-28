use gpui_kit::component::{
    ActiveTheme as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    label::Label,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Styled as _,
    div, hsla, rems,
};

use crate::LoginApp;
use crate::desktop::DesktopSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosePlatform {
    Linux,
    Windows,
    MacOs,
}

impl ClosePlatform {
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    QuitImmediately,
    HideToDock,
    HideToTray,
    ShowMinimizeToTrayDialog,
    ShowCloseConfirmDialog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDialogState {
    CloseConfirm { dont_ask_again: bool },
    MinimizeToTray { dont_show_again: bool },
}

impl CloseDialogState {
    pub const fn close_confirm() -> Self {
        Self::CloseConfirm {
            dont_ask_again: true,
        }
    }

    pub const fn minimize_to_tray() -> Self {
        Self::MinimizeToTray {
            dont_show_again: true,
        }
    }

    pub const fn checkbox_checked(&self) -> bool {
        match *self {
            Self::CloseConfirm { dont_ask_again } => dont_ask_again,
            Self::MinimizeToTray { dont_show_again } => dont_show_again,
        }
    }

    pub fn set_checkbox(&mut self, checked: bool) {
        match self {
            Self::CloseConfirm { dont_ask_again } => *dont_ask_again = checked,
            Self::MinimizeToTray { dont_show_again } => *dont_show_again = checked,
        }
    }
}

/// Returns `true` only when `hide_on_start` is enabled **and** a system tray icon is active,
/// preventing startup from stranding the user with no visible window and no tray icon.
#[allow(dead_code)]
pub const fn should_hide_on_start(hide_on_start: bool, tray_active: bool) -> bool {
    hide_on_start && tray_active
}

/// Matches the unconditional app-quit shortcut (`Cmd+Q` on macOS, `Ctrl+Q` elsewhere).
pub fn is_quit_shortcut(
    key: &str,
    control: bool,
    shift: bool,
    alt: bool,
    platform: bool,
    is_macos: bool,
) -> bool {
    if shift || alt {
        return false;
    }
    let primary = if is_macos {
        platform && !control
    } else {
        control && !platform
    };
    primary && key.eq_ignore_ascii_case("q")
}

/// Matches the close-main-window shortcut (`Cmd+Shift+W` on macOS, `Ctrl+Shift+W` elsewhere).
pub fn is_close_main_window_shortcut(
    key: &str,
    control: bool,
    shift: bool,
    alt: bool,
    platform: bool,
    is_macos: bool,
) -> bool {
    if alt || !shift {
        return false;
    }
    let primary = if is_macos {
        platform && !control
    } else {
        control && !platform
    };
    primary && key.eq_ignore_ascii_case("w")
}

/// Sans-I/O state machine governing **Main Window** close requests, explicit quit,
/// confirmation dialogs, and tray-gated hiding.
#[derive(Debug, Clone)]
pub struct CloseLifecycleState {
    tray_active: bool,
    will_app_quit: bool,
    dialog: Option<CloseDialogState>,
}

impl CloseLifecycleState {
    pub const fn new(tray_active: bool) -> Self {
        Self {
            tray_active,
            will_app_quit: false,
            dialog: None,
        }
    }

    pub const fn dialog(&self) -> Option<&CloseDialogState> {
        self.dialog.as_ref()
    }

    #[allow(dead_code)]
    pub const fn will_app_quit(&self) -> bool {
        self.will_app_quit
    }

    pub fn mark_will_quit(&mut self) {
        self.will_app_quit = true;
        self.dialog = None;
    }

    #[allow(dead_code)]
    pub const fn tray_active(&self) -> bool {
        self.tray_active
    }

    #[allow(dead_code)]
    pub fn set_tray_active(&mut self, tray_active: bool) {
        self.tray_active = tray_active;
    }

    pub fn set_dialog_checkbox(&mut self, checked: bool) {
        if let Some(dialog) = self.dialog.as_mut() {
            dialog.set_checkbox(checked);
        }
    }

    /// Evaluates a **Main Window** close request.
    ///
    /// Returns `None` if a close/minimize confirmation dialog is already open so duplicate
    /// close presses never stack or reset the open modal.
    pub fn request_close(
        &mut self,
        platform: ClosePlatform,
        settings: &DesktopSettings,
    ) -> Option<CloseAction> {
        if self.will_app_quit {
            return Some(CloseAction::QuitImmediately);
        }
        if self.dialog.is_some() {
            return None;
        }
        match platform {
            ClosePlatform::MacOs => Some(CloseAction::HideToDock),
            ClosePlatform::Windows | ClosePlatform::Linux => {
                if self.tray_active && settings.minimize_to_tray {
                    if settings.always_minimize {
                        Some(CloseAction::HideToTray)
                    } else {
                        self.dialog = Some(CloseDialogState::minimize_to_tray());
                        Some(CloseAction::ShowMinimizeToTrayDialog)
                    }
                } else if settings.always_close {
                    self.will_app_quit = true;
                    Some(CloseAction::QuitImmediately)
                } else {
                    self.dialog = Some(CloseDialogState::close_confirm());
                    Some(CloseAction::ShowCloseConfirmDialog)
                }
            }
        }
    }

    /// Confirms *Yes* on the **Close Application** dialog.
    ///
    /// Persists `always_close = true` only when `dont_ask_again` is checked.
    /// Returns `(action, should_persist_settings)`.
    pub fn confirm_close(
        &mut self,
        dont_ask_again: bool,
        settings: &mut DesktopSettings,
    ) -> (CloseAction, bool) {
        self.dialog = None;
        self.will_app_quit = true;
        if dont_ask_again {
            settings.always_close = true;
            (CloseAction::QuitImmediately, true)
        } else {
            (CloseAction::QuitImmediately, false)
        }
    }

    /// Cancels an open close or minimize-to-tray dialog without mutating settings or quitting.
    pub fn cancel_close(&mut self) {
        self.dialog = None;
    }

    /// Confirms the **Minimize to Notification Area** dialog.
    ///
    /// Persists `always_minimize = true` only when `dont_show_again` is checked.
    /// Returns `(action, should_persist_settings)`.
    pub fn confirm_minimize_to_tray(
        &mut self,
        dont_show_again: bool,
        settings: &mut DesktopSettings,
    ) -> (CloseAction, bool) {
        self.dialog = None;
        if dont_show_again {
            settings.always_minimize = true;
            (CloseAction::HideToTray, true)
        } else {
            (CloseAction::HideToTray, false)
        }
    }
}

pub(crate) fn render_close_dialog_modal(
    dialog: &CloseDialogState,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;

    let (title, body, checkbox_id, checkbox_label, checked, is_confirm_close) = match *dialog {
        CloseDialogState::CloseConfirm { dont_ask_again } => (
            "Close Application",
            "Are you sure you want to quit?",
            "close-confirm-dont-ask-again",
            "Don't ask again",
            dont_ask_again,
            true,
        ),
        CloseDialogState::MinimizeToTray { dont_show_again } => (
            "Minimize to Notification Area",
            "ChotaMatter will stay running in the notification area. You can reopen it from the tray icon.",
            "minimize-tray-dont-show-again",
            "Don't show again",
            dont_show_again,
            false,
        ),
    };

    let entity_for_checkbox = cx.entity().downgrade();

    div()
        .id("close-lifecycle-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.cancel_close_dialog(cx);
            }),
        )
        .child(
            div()
                .id("close-lifecycle-modal-card")
                .v_flex()
                .w(rems(25.))
                .p(rems(1.5))
                .gap(rems(1.))
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(Label::new(title).text_lg().font_semibold())
                .child(Label::new(body).text_sm().text_color(muted))
                .child(
                    Checkbox::new(checkbox_id)
                        .label(checkbox_label)
                        .checked(checked)
                        .on_click(move |next_checked, _, cx| {
                            let _ = entity_for_checkbox.update(cx, |this, cx| {
                                this.set_close_dialog_checkbox(*next_checked, cx);
                            });
                        }),
                )
                .child(h_flex().justify_end().gap(rems(0.5)).map(|footer| {
                    if is_confirm_close {
                        footer
                            .child(
                                Button::new("close-confirm-no")
                                    .ghost()
                                    .label("No")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_close_dialog(cx);
                                    })),
                            )
                            .child(
                                Button::new("close-confirm-yes")
                                    .danger()
                                    .label("Yes")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_close_dialog(window, cx);
                                    })),
                            )
                    } else {
                        footer.child(
                            Button::new("minimize-tray-ok")
                                .primary()
                                .label("OK")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_minimize_to_tray_dialog(window, cx);
                                })),
                        )
                    }
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_tray_settings() -> DesktopSettings {
        DesktopSettings {
            minimize_to_tray: false,
            always_minimize: false,
            always_close: false,
            ..DesktopSettings::default()
        }
    }

    #[test]
    fn macos_close_hides_to_dock_without_opening_dialog() {
        let mut state = CloseLifecycleState::new(false);
        let settings = no_tray_settings();

        assert_eq!(
            state.request_close(ClosePlatform::MacOs, &settings),
            Some(CloseAction::HideToDock)
        );
        assert_eq!(state.dialog(), None);
        assert!(!state.will_app_quit());
    }

    #[test]
    fn linux_and_windows_close_open_confirm_dialog_with_dont_ask_again_checked_by_default() {
        for platform in [ClosePlatform::Linux, ClosePlatform::Windows] {
            let mut state = CloseLifecycleState::new(false);
            let settings = no_tray_settings();

            assert_eq!(
                state.request_close(platform, &settings),
                Some(CloseAction::ShowCloseConfirmDialog)
            );
            assert_eq!(
                state.dialog(),
                Some(&CloseDialogState::CloseConfirm {
                    dont_ask_again: true
                })
            );
            assert!(!state.will_app_quit());
        }
    }

    #[test]
    fn duplicate_close_while_dialog_open_is_ignored_and_preserves_checkbox_state() {
        let mut state = CloseLifecycleState::new(false);
        let settings = no_tray_settings();

        assert_eq!(
            state.request_close(ClosePlatform::Linux, &settings),
            Some(CloseAction::ShowCloseConfirmDialog)
        );
        state.set_dialog_checkbox(false);

        assert_eq!(state.request_close(ClosePlatform::Linux, &settings), None);
        assert_eq!(
            state.dialog(),
            Some(&CloseDialogState::CloseConfirm {
                dont_ask_again: false
            })
        );
    }

    #[test]
    fn cancel_close_dismisses_dialog_and_leaves_always_close_untouched() {
        let mut state = CloseLifecycleState::new(false);
        let settings = no_tray_settings();

        state.request_close(ClosePlatform::Windows, &settings);
        state.cancel_close();

        assert_eq!(state.dialog(), None);
        assert!(!state.will_app_quit());
        assert!(!settings.always_close);
    }

    #[test]
    fn confirm_close_with_dont_ask_again_persists_always_close_and_skips_future_prompts() {
        let mut state = CloseLifecycleState::new(false);
        let mut settings = no_tray_settings();

        assert_eq!(
            state.request_close(ClosePlatform::Linux, &settings),
            Some(CloseAction::ShowCloseConfirmDialog)
        );
        let (action, persist) = state.confirm_close(true, &mut settings);
        assert_eq!(action, CloseAction::QuitImmediately);
        assert!(persist);
        assert!(settings.always_close);
        assert!(state.will_app_quit());
        assert_eq!(state.dialog(), None);

        // Fresh launch with persisted always_close = true skips the modal.
        let mut next_launch = CloseLifecycleState::new(false);
        assert_eq!(
            next_launch.request_close(ClosePlatform::Linux, &settings),
            Some(CloseAction::QuitImmediately)
        );
        assert_eq!(next_launch.dialog(), None);

        // Re-enabling the prompt (always_close = false) brings back the modal.
        settings.always_close = false;
        let mut reenabled = CloseLifecycleState::new(false);
        assert_eq!(
            reenabled.request_close(ClosePlatform::Linux, &settings),
            Some(CloseAction::ShowCloseConfirmDialog)
        );
    }

    #[test]
    fn confirm_close_without_dont_ask_again_quits_without_persisting_always_close() {
        let mut state = CloseLifecycleState::new(false);
        let mut settings = no_tray_settings();

        state.request_close(ClosePlatform::Windows, &settings);
        let (action, persist) = state.confirm_close(false, &mut settings);

        assert_eq!(action, CloseAction::QuitImmediately);
        assert!(!persist);
        assert!(!settings.always_close);
        assert!(state.will_app_quit());
        assert_eq!(state.dialog(), None);
    }

    #[test]
    fn will_app_quit_skips_dialog_even_on_macos_or_with_tray_active() {
        for platform in [
            ClosePlatform::Linux,
            ClosePlatform::Windows,
            ClosePlatform::MacOs,
        ] {
            let mut state = CloseLifecycleState::new(true);
            let settings = DesktopSettings {
                minimize_to_tray: true,
                always_minimize: false,
                always_close: false,
                ..DesktopSettings::default()
            };
            state.mark_will_quit();
            assert_eq!(
                state.request_close(platform, &settings),
                Some(CloseAction::QuitImmediately)
            );
            assert_eq!(state.dialog(), None);
        }
    }

    #[test]
    fn tray_gated_minimize_to_tray_transitions() {
        let mut settings = DesktopSettings {
            minimize_to_tray: true,
            always_minimize: false,
            always_close: false,
            ..DesktopSettings::default()
        };

        // Tray inactive: even with minimize_to_tray = true, falls back to Close Application.
        let mut without_tray = CloseLifecycleState::new(false);
        assert_eq!(
            without_tray.request_close(ClosePlatform::Linux, &settings),
            Some(CloseAction::ShowCloseConfirmDialog)
        );

        // Tray active + minimize_to_tray = true + always_minimize = false: opens notice modal.
        let mut with_tray = CloseLifecycleState::new(true);
        assert_eq!(
            with_tray.request_close(ClosePlatform::Windows, &settings),
            Some(CloseAction::ShowMinimizeToTrayDialog)
        );
        assert_eq!(
            with_tray.dialog(),
            Some(&CloseDialogState::MinimizeToTray {
                dont_show_again: true
            })
        );

        // Confirming with checkbox unchecked hides without persisting always_minimize.
        let (action, persist) = with_tray.confirm_minimize_to_tray(false, &mut settings);
        assert_eq!(action, CloseAction::HideToTray);
        assert!(!persist);
        assert!(!settings.always_minimize);
        assert_eq!(with_tray.dialog(), None);

        // Confirming with checkbox checked persists always_minimize = true.
        assert_eq!(
            with_tray.request_close(ClosePlatform::Linux, &settings),
            Some(CloseAction::ShowMinimizeToTrayDialog)
        );
        let (action, persist) = with_tray.confirm_minimize_to_tray(true, &mut settings);
        assert_eq!(action, CloseAction::HideToTray);
        assert!(persist);
        assert!(settings.always_minimize);

        // Subsequent close hides directly to tray without modal.
        assert_eq!(
            with_tray.request_close(ClosePlatform::Windows, &settings),
            Some(CloseAction::HideToTray)
        );
        assert_eq!(with_tray.dialog(), None);

        // Disabling minimize_to_tray switches back to Close Application even when tray is active.
        settings.minimize_to_tray = false;
        assert_eq!(
            with_tray.request_close(ClosePlatform::Windows, &settings),
            Some(CloseAction::ShowCloseConfirmDialog)
        );
    }

    #[test]
    fn should_hide_on_start_requires_active_tray() {
        assert!(!should_hide_on_start(false, false));
        assert!(!should_hide_on_start(false, true));
        assert!(!should_hide_on_start(true, false));
        assert!(should_hide_on_start(true, true));
    }

    #[test]
    fn quit_and_close_main_window_shortcuts_match_platform_conventions() {
        // CmdOrCtrl+Q
        assert!(is_quit_shortcut("q", true, false, false, false, false));
        assert!(is_quit_shortcut("Q", true, false, false, false, false));
        assert!(!is_quit_shortcut("q", false, false, false, true, false));
        assert!(!is_quit_shortcut("q", true, true, false, false, false));
        assert!(!is_quit_shortcut("q", true, false, true, false, false));

        assert!(is_quit_shortcut("q", false, false, false, true, true));
        assert!(!is_quit_shortcut("q", true, false, false, false, true));
        assert!(!is_quit_shortcut("w", true, false, false, false, false));

        // CmdOrCtrl+Shift+W
        assert!(is_close_main_window_shortcut(
            "w", true, true, false, false, false
        ));
        assert!(is_close_main_window_shortcut(
            "W", false, true, false, true, true
        ));
        assert!(!is_close_main_window_shortcut(
            "w", true, false, false, false, false
        ));
        assert!(!is_close_main_window_shortcut(
            "w", true, true, true, false, false
        ));
    }

    #[test]
    fn close_platform_current_matches_target_os() {
        let expected = if cfg!(target_os = "macos") {
            ClosePlatform::MacOs
        } else if cfg!(target_os = "windows") {
            ClosePlatform::Windows
        } else {
            ClosePlatform::Linux
        };
        assert_eq!(ClosePlatform::current(), expected);
    }
}
