use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    label::Label,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, hsla,
};

use crate::LoginApp;
use crate::autostart::{
    self, AutoLaunchPort, AutostartUpdate, SystemAutoLaunch, is_dev_mode_blocked_now,
};
use crate::close_lifecycle::ClosePlatform;
use crate::desktop::{DesktopLifecycle, DesktopSettings, TrayIconTheme};
use crate::icons::{app_emblem, icon};
use crate::servers::{RuntimeEffects, ServerRuntime};
use crate::zoom::{ZoomShortcut, rem};

pub const TRAY_REQUIRED_NOTE: &str = "Requires System Tray";
pub const TITLE_BAR_RESTART_NOTICE: &str = "Restart required for title bar change to take effect.";
pub const VIEW_LIMIT_DESCRIPTION: &str =
    "Maximum number of open tabs and popout windows across all servers.";

/// Sans-I/O view-model state for the single-page **Desktop Settings** modal.
///
/// Lives strictly outside **User Settings** (`GLOSSARY.md`).
#[derive(Debug, Clone)]
pub struct DesktopSettingsModalState {
    pub is_open: bool,
    pub autostart_dev_mode_blocked: bool,
    pub autostart_error: Option<String>,
    pub os_autostart_status: Option<bool>,
    pub view_limit_value: usize,
    pub view_limit_floor: usize,
    pub view_limit_error: Option<String>,
    pub settings_error: Option<String>,
    pub platform: ClosePlatform,
    pub show_native_title_bar_option: bool,
    pub tray_active: bool,
    pub restart_required: bool,
}

impl Default for DesktopSettingsModalState {
    fn default() -> Self {
        let platform = ClosePlatform::current();
        Self {
            is_open: false,
            autostart_dev_mode_blocked: false,
            autostart_error: None,
            os_autostart_status: None,
            view_limit_value: 1,
            view_limit_floor: 1,
            view_limit_error: None,
            settings_error: None,
            platform,
            show_native_title_bar_option: matches!(platform, ClosePlatform::Linux),
            tray_active: false,
            restart_required: false,
        }
    }
}

impl DesktopSettingsModalState {
    pub fn open(
        &mut self,
        desktop: &mut DesktopLifecycle,
        port: Option<&dyn AutoLaunchPort>,
        server_count: usize,
        tray_active: bool,
    ) {
        self.open_with_platform(
            desktop,
            port,
            server_count,
            tray_active,
            is_dev_mode_blocked_now(desktop.disable_dev_mode()),
            ClosePlatform::current(),
        );
    }

    #[cfg(test)]
    pub fn open_with_env(
        &mut self,
        desktop: &mut DesktopLifecycle,
        port: Option<&dyn AutoLaunchPort>,
        server_count: usize,
        tray_active: bool,
        autostart_dev_mode_blocked: bool,
        is_linux: bool,
    ) {
        let platform = if is_linux {
            ClosePlatform::Linux
        } else {
            ClosePlatform::Windows
        };
        self.open_with_platform(
            desktop,
            port,
            server_count,
            tray_active,
            autostart_dev_mode_blocked,
            platform,
        );
    }

    pub fn open_with_platform(
        &mut self,
        desktop: &mut DesktopLifecycle,
        port: Option<&dyn AutoLaunchPort>,
        server_count: usize,
        tray_active: bool,
        autostart_dev_mode_blocked: bool,
        platform: ClosePlatform,
    ) {
        self.is_open = true;
        self.autostart_dev_mode_blocked = autostart_dev_mode_blocked;
        self.autostart_error = None;
        self.os_autostart_status = None;
        self.view_limit_floor = server_count.max(1);
        self.view_limit_value = self.view_limit_value.max(self.view_limit_floor);
        self.view_limit_error = None;
        self.settings_error = None;
        self.platform = platform;
        self.show_native_title_bar_option = matches!(platform, ClosePlatform::Linux);
        self.tray_active = tray_active;
        self.restart_required = desktop.requires_restart_for_title_bar();

        if let Some(port) = port {
            match desktop.refresh_autostart_status(port) {
                Ok(enabled) => {
                    self.os_autostart_status = Some(enabled);
                }
                Err(err) => {
                    self.autostart_error = Some(err);
                }
            }
        }
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.autostart_error = None;
        self.view_limit_error = None;
        self.settings_error = None;
    }

    pub fn sync_view_limit(&mut self, view_limit: usize, server_count: usize) {
        self.view_limit_floor = server_count.max(1);
        self.view_limit_value = view_limit.max(self.view_limit_floor);
    }

    pub fn autostart_checked(&self, settings: &DesktopSettings) -> bool {
        self.os_autostart_status.unwrap_or(settings.autostart)
    }

    pub const fn autostart_checkbox_enabled(&self) -> bool {
        !self.autostart_dev_mode_blocked
    }

    pub const fn autostart_dev_mode_notice(&self) -> Option<&'static str> {
        if self.autostart_dev_mode_blocked {
            Some(autostart::DEV_MODE_SKIP_NOTICE)
        } else {
            None
        }
    }

    pub fn set_tray_active(&mut self, tray_active: bool) {
        self.tray_active = tray_active;
    }

    #[cfg(test)]
    pub const fn show_system_tray_section(&self) -> bool {
        true
    }

    pub const fn show_tray_icon_option(&self) -> bool {
        matches!(self.platform, ClosePlatform::MacOs | ClosePlatform::Linux)
    }

    pub const fn show_tray_icon_label(&self) -> &'static str {
        match self.platform {
            ClosePlatform::MacOs => "Show icon in the menu bar",
            ClosePlatform::Linux | ClosePlatform::Windows => "Show icon in the notification area",
        }
    }

    pub const fn show_tray_icon_theme_option(&self) -> bool {
        matches!(self.platform, ClosePlatform::Windows | ClosePlatform::Linux)
    }

    pub const fn show_hide_on_start_option(&self) -> bool {
        matches!(self.platform, ClosePlatform::Windows | ClosePlatform::Linux)
    }

    pub const fn show_minimize_to_tray_option(&self) -> bool {
        matches!(self.platform, ClosePlatform::Windows | ClosePlatform::Linux)
    }

    pub const fn show_badges_section(&self) -> bool {
        self.show_unread_badge_option()
    }

    pub const fn show_unread_badge_option(&self) -> bool {
        matches!(self.platform, ClosePlatform::MacOs | ClosePlatform::Windows)
    }

    pub const fn tray_options_enabled(&self) -> bool {
        self.tray_active
    }

    pub const fn tray_icon_theme_enabled(&self) -> bool {
        self.show_tray_icon_theme_option() && self.tray_active
    }

    pub const fn tray_note(&self) -> Option<&'static str> {
        if self.tray_active {
            None
        } else {
            Some(TRAY_REQUIRED_NOTE)
        }
    }

    pub const fn confirm_before_closing(settings: &DesktopSettings) -> bool {
        !settings.always_close
    }

    pub const fn title_bar_restart_notice(&self) -> Option<&'static str> {
        if self.show_native_title_bar_option && self.restart_required {
            Some(TITLE_BAR_RESTART_NOTICE)
        } else {
            None
        }
    }

    pub const fn can_decrement_view_limit(&self) -> bool {
        self.view_limit_value > self.view_limit_floor
    }

    pub fn decrement_view_limit_target(&self) -> usize {
        self.view_limit_value
            .saturating_sub(1)
            .max(self.view_limit_floor)
    }

    pub fn increment_view_limit_target(&self) -> usize {
        self.view_limit_value
            .saturating_add(1)
            .max(self.view_limit_floor)
    }

    pub fn toggle_autostart_with_mode(
        &mut self,
        enabled: bool,
        desktop: &mut DesktopLifecycle,
        port: &dyn AutoLaunchPort,
        is_debug_build: bool,
    ) -> bool {
        match desktop.set_autostart_with_mode(enabled, port, is_debug_build) {
            Ok(AutostartUpdate::Applied(actual)) => {
                self.os_autostart_status = Some(actual);
                self.autostart_error = None;
                self.autostart_dev_mode_blocked = false;
                true
            }
            Ok(AutostartUpdate::SkippedDevMode) => {
                self.autostart_dev_mode_blocked = true;
                self.autostart_error = None;
                false
            }
            Err(err) => {
                self.autostart_error = Some(err);
                false
            }
        }
    }

    pub fn set_show_tray_icon(&mut self, enabled: bool, desktop: &mut DesktopLifecycle) -> bool {
        if !self.show_tray_icon_option() {
            return false;
        }
        self.persist_change(desktop, |next| next.show_tray_icon = enabled)
    }

    pub fn set_tray_icon_theme(
        &mut self,
        theme: TrayIconTheme,
        desktop: &mut DesktopLifecycle,
    ) -> bool {
        if !self.tray_icon_theme_enabled() {
            return false;
        }
        self.persist_change(desktop, |next| next.tray_icon_theme = theme)
    }

    pub fn set_show_unread_badge(&mut self, enabled: bool, desktop: &mut DesktopLifecycle) -> bool {
        if !self.show_unread_badge_option() {
            return false;
        }
        self.persist_change(desktop, |next| next.show_unread_badge = enabled)
    }

    pub fn set_hide_on_start(&mut self, enabled: bool, desktop: &mut DesktopLifecycle) -> bool {
        if !self.show_hide_on_start_option() || !self.tray_active {
            return false;
        }
        self.persist_change(desktop, |next| next.hide_on_start = enabled)
    }

    pub fn set_minimize_to_tray(&mut self, enabled: bool, desktop: &mut DesktopLifecycle) -> bool {
        if !self.show_minimize_to_tray_option() || !self.tray_active {
            return false;
        }
        self.persist_change(desktop, |next| next.minimize_to_tray = enabled)
    }

    pub fn set_start_in_fullscreen(
        &mut self,
        enabled: bool,
        desktop: &mut DesktopLifecycle,
    ) -> bool {
        self.persist_change(desktop, |next| next.start_in_fullscreen = enabled)
    }

    pub fn set_use_native_title_bar(
        &mut self,
        enabled: bool,
        desktop: &mut DesktopLifecycle,
    ) -> bool {
        if !self.show_native_title_bar_option {
            return false;
        }
        let saved = self.persist_change(desktop, |next| next.use_native_title_bar = enabled);
        self.restart_required = desktop.requires_restart_for_title_bar();
        saved
    }

    pub fn set_confirm_before_closing(
        &mut self,
        confirm: bool,
        desktop: &mut DesktopLifecycle,
    ) -> bool {
        self.persist_change(desktop, |next| next.always_close = !confirm)
    }

    pub fn apply_view_limit(
        &mut self,
        requested: usize,
        runtime: &mut ServerRuntime,
    ) -> Result<RuntimeEffects, String> {
        let floor = runtime.len().max(1);
        self.view_limit_floor = floor;
        let clamped = requested.max(floor);
        match runtime.set_view_limit(clamped) {
            Ok(effects) => {
                self.view_limit_value = runtime.view_limit();
                self.view_limit_error = None;
                Ok(effects)
            }
            Err(err) => {
                let message = err.to_string();
                self.view_limit_error = Some(message.clone());
                Err(message)
            }
        }
    }

    pub fn persist_change(
        &mut self,
        desktop: &mut DesktopLifecycle,
        mutate: impl FnOnce(&mut DesktopSettings),
    ) -> bool {
        let previous = desktop.settings().clone();
        let mut next = previous.clone();
        mutate(&mut next);
        desktop.update_settings(next);
        match desktop.save_settings() {
            Ok(()) => {
                self.settings_error = None;
                true
            }
            Err(err) => {
                desktop.update_settings(previous);
                self.settings_error = Some(err);
                false
            }
        }
    }
}

impl LoginApp {
    pub(crate) fn open_desktop_settings(&mut self, cx: &mut Context<Self>) {
        self.server_switcher.close();
        let server_count = self.server_runtime.len();
        let tray_active = self.close_lifecycle.tray_active();
        let view_limit = self.server_runtime.view_limit();

        match SystemAutoLaunch::for_current_exe() {
            Ok(port) => {
                self.desktop_settings_modal.open(
                    &mut self.desktop,
                    Some(&port),
                    server_count,
                    tray_active,
                );
            }
            Err(err) => {
                self.desktop_settings_modal.open(
                    &mut self.desktop,
                    None,
                    server_count,
                    tray_active,
                );
                self.desktop_settings_modal.autostart_error = Some(err);
            }
        }
        self.desktop_settings_modal
            .sync_view_limit(view_limit, server_count);
        cx.notify();
    }

    pub(crate) fn close_desktop_settings(&mut self, cx: &mut Context<Self>) {
        self.desktop_settings_modal.close();
        cx.notify();
    }

    pub(crate) fn toggle_desktop_autostart(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.desktop_settings_modal.autostart_dev_mode_blocked {
            cx.notify();
            return;
        }
        match SystemAutoLaunch::for_current_exe() {
            Ok(port) => {
                self.desktop_settings_modal.toggle_autostart_with_mode(
                    enabled,
                    &mut self.desktop,
                    &port,
                    cfg!(debug_assertions),
                );
            }
            Err(err) => {
                self.desktop_settings_modal.autostart_error = Some(err);
            }
        }
        cx.notify();
    }

    pub(crate) fn set_desktop_hide_on_start(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.desktop_settings_modal
            .set_hide_on_start(enabled, &mut self.desktop);
        cx.notify();
    }

    pub(crate) fn set_desktop_minimize_to_tray(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.desktop_settings_modal
            .set_minimize_to_tray(enabled, &mut self.desktop);
        cx.notify();
    }

    pub(crate) fn set_desktop_start_in_fullscreen(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        self.desktop_settings_modal
            .set_start_in_fullscreen(enabled, &mut self.desktop);
        cx.notify();
    }

    pub(crate) fn set_desktop_use_native_title_bar(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        self.desktop_settings_modal
            .set_use_native_title_bar(enabled, &mut self.desktop);
        cx.notify();
    }

    pub(crate) fn set_desktop_confirm_before_closing(
        &mut self,
        confirm: bool,
        cx: &mut Context<Self>,
    ) {
        self.desktop_settings_modal
            .set_confirm_before_closing(confirm, &mut self.desktop);
        cx.notify();
    }

    pub(crate) fn step_desktop_view_limit(&mut self, delta: isize, cx: &mut Context<Self>) {
        let target = if delta < 0 {
            self.desktop_settings_modal.decrement_view_limit_target()
        } else {
            self.desktop_settings_modal.increment_view_limit_target()
        };
        if let Ok(effects) = self
            .desktop_settings_modal
            .apply_view_limit(target, &mut self.server_runtime)
        {
            self.apply_runtime_effects(effects, None, cx);
        }
        cx.notify();
    }

    pub(crate) fn apply_desktop_zoom(
        &mut self,
        shortcut: ZoomShortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_handle = window.window_handle();
        self.apply_zoom_shortcut(shortcut, Some(window), active_handle, cx);
    }
}

fn section_heading(title: &'static str, cx: &Context<LoginApp>) -> impl IntoElement {
    Label::new(title)
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
}

fn render_checkbox_row(
    id: &'static str,
    label: &'static str,
    checked: bool,
    disabled: bool,
    note: Option<(&'static str, bool)>,
    on_toggle: impl Fn(&mut LoginApp, bool, &mut Context<LoginApp>) + 'static,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let entity = cx.entity().downgrade();
    let muted = cx.theme().muted_foreground;
    let danger = cx.theme().danger;

    div()
        .v_flex()
        .gap(rem(4.))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(rem(12.))
                .child(
                    Checkbox::new(id)
                        .label(label)
                        .checked(checked)
                        .disabled(disabled)
                        .on_click(move |next_checked, _, cx| {
                            if disabled {
                                return;
                            }
                            let _ = entity.update(cx, |this, cx| {
                                on_toggle(this, *next_checked, cx);
                            });
                        }),
                ),
        )
        .when_some(note, |this, (text, is_error)| {
            this.child(
                div()
                    .pl(rem(24.))
                    .child(Label::new(text).text_xs().text_color(if is_error {
                        danger
                    } else {
                        muted
                    })),
            )
        })
}

#[allow(clippy::too_many_arguments)]
fn render_tray_theme_row(
    active: TrayIconTheme,
    disabled: bool,
    note: Option<&'static str>,
    surface: gpui_kit::Hsla,
    border: gpui_kit::Hsla,
    fg: gpui_kit::Hsla,
    muted: gpui_kit::Hsla,
    primary: gpui_kit::Hsla,
    primary_fg: gpui_kit::Hsla,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let options = [
        (
            "desktop-settings-tray-theme-system",
            "Use system",
            TrayIconTheme::UseSystem,
        ),
        (
            "desktop-settings-tray-theme-light",
            "Light",
            TrayIconTheme::Light,
        ),
        (
            "desktop-settings-tray-theme-dark",
            "Dark",
            TrayIconTheme::Dark,
        ),
    ];

    div()
        .v_flex()
        .gap(rem(4.))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(rem(12.))
                .child(
                    Label::new("Tray icon theme")
                        .text_sm()
                        .font_medium()
                        .text_color(if disabled { muted } else { fg }),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(rem(2.))
                        .p(rem(2.))
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(border)
                        .bg(surface)
                        .children(options.into_iter().map(|(id, label, theme)| {
                            let selected = active == theme;
                            let entity = cx.entity().downgrade();
                            div()
                                .id(id)
                                .px(rem(8.))
                                .py(rem(4.))
                                .rounded(rem(4.))
                                .text_xs()
                                .when(selected && !disabled, |this| {
                                    this.bg(primary).text_color(primary_fg).font_medium()
                                })
                                .when(selected && disabled, |this| {
                                    this.bg(border).text_color(muted).font_medium()
                                })
                                .when(!selected, |this| this.text_color(muted))
                                .when(!disabled, |this| {
                                    this.cursor_pointer().on_click(move |_, _, cx| {
                                        let _ = entity.update(cx, |this, cx| {
                                            this.set_desktop_tray_icon_theme(theme, cx);
                                        });
                                    })
                                })
                                .when(disabled, |this| this.opacity(0.6))
                                .child(label)
                        })),
                ),
        )
        .when_some(note, |this, text| {
            this.child(Label::new(text).text_xs().text_color(muted))
        })
}

pub(crate) fn render_desktop_settings_modal(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let modal = &app.desktop_settings_modal;
    let settings = app.desktop.settings();
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let surface = cx.theme().secondary;
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let danger = cx.theme().danger;
    let hover_bg = cx.theme().secondary_hover;
    let warning_bg = hsla(38. / 360., 0.92, 0.50, 0.14);
    let warning_border = hsla(38. / 360., 0.85, 0.45, 0.45);
    let warning_fg = hsla(36. / 360., 0.90, 0.35, 1.0);

    let autostart_checked = modal.autostart_checked(settings);
    let autostart_disabled = !modal.autostart_checkbox_enabled();
    let autostart_notice = modal.autostart_dev_mode_notice();
    let autostart_error = modal.autostart_error.clone();

    let tray_disabled = !modal.tray_options_enabled();
    let tray_theme_disabled = !modal.tray_icon_theme_enabled();
    let tray_note = modal.tray_note().map(|note| (note, false));
    let show_tray_icon_option = modal.show_tray_icon_option();
    let show_tray_icon_label = modal.show_tray_icon_label();
    let show_tray_icon_theme_option = modal.show_tray_icon_theme_option();
    let show_hide_on_start_option = modal.show_hide_on_start_option();
    let show_minimize_to_tray_option = modal.show_minimize_to_tray_option();
    let show_badges_section = modal.show_badges_section();
    let active_tray_theme = settings.tray_icon_theme;
    let primary = cx.theme().primary;
    let primary_fg = cx.theme().primary_foreground;

    let confirm_checked = DesktopSettingsModalState::confirm_before_closing(settings);
    let title_bar_notice = modal.title_bar_restart_notice();

    let view_limit_value = modal.view_limit_value;
    let view_limit_floor = modal.view_limit_floor;
    let can_dec_views = modal.can_decrement_view_limit();
    let view_limit_error = modal.view_limit_error.clone();

    let zoom_percent = app.desktop.zoom_percent();
    let can_zoom_out = app.desktop.can_zoom_out();
    let can_zoom_in = app.desktop.can_zoom_in();
    let can_zoom_reset = zoom_percent != 100;

    let settings_error = modal.settings_error.clone();

    div()
        .id("desktop-settings-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(rem(24.))
        .bg(hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_desktop_settings(cx);
            }),
        )
        .child(
            div()
                .id("desktop-settings-modal")
                .v_flex()
                .w(rem(520.))
                .max_w_full()
                .max_h_full()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_lg()
                .overflow_hidden()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                // Header
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .px(rem(20.))
                        .py(rem(14.))
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .items_center()
                                .gap(rem(10.))
                                .child(app_emblem(22.))
                                .child(
                                    Label::new("Desktop Settings")
                                        .text_base()
                                        .font_semibold()
                                        .text_color(fg),
                                )
                                .child(
                                    Label::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                        .text_xs()
                                        .text_color(muted),
                                ),
                        )
                        .child(
                            div()
                                .id("desktop-settings-close-btn")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(rem(28.))
                                .rounded(rem(6.))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .child(icon(AssetIconName::X, 15., muted, cx))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_desktop_settings(cx);
                                })),
                        ),
                )
                // Body
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .p(rem(20.))
                        .gap(rem(18.))
                        .overflow_y_scrollbar()
                        // System Tray & Startup
                        .child(
                            div()
                                .v_flex()
                                .gap(rem(10.))
                                .child(section_heading("System Tray & Startup", cx))
                                .when(show_tray_icon_option, |this| {
                                    this.child(render_checkbox_row(
                                        "desktop-settings-show-tray-icon",
                                        show_tray_icon_label,
                                        settings.show_tray_icon,
                                        false,
                                        None,
                                        |this, checked, cx| {
                                            this.set_desktop_show_tray_icon(checked, cx);
                                        },
                                        cx,
                                    ))
                                })
                                .when(show_tray_icon_theme_option, |this| {
                                    this.child(render_tray_theme_row(
                                        active_tray_theme,
                                        tray_theme_disabled,
                                        tray_note.map(|(text, _)| text),
                                        surface,
                                        border,
                                        fg,
                                        muted,
                                        primary,
                                        primary_fg,
                                        cx,
                                    ))
                                })
                                .child(render_checkbox_row(
                                    "desktop-settings-autostart",
                                    "Start app on login",
                                    autostart_checked,
                                    autostart_disabled,
                                    autostart_notice.map(|n| (n, false)),
                                    |this, checked, cx| this.toggle_desktop_autostart(checked, cx),
                                    cx,
                                ))
                                .when_some(autostart_error, |this, err| {
                                    this.child(
                                        div()
                                            .pl(rem(24.))
                                            .child(Label::new(err).text_xs().text_color(danger)),
                                    )
                                })
                                .when(show_hide_on_start_option, |this| {
                                    this.child(render_checkbox_row(
                                        "desktop-settings-hide-on-start",
                                        "Launch app minimized",
                                        settings.hide_on_start,
                                        tray_disabled,
                                        tray_note,
                                        |this, checked, cx| {
                                            this.set_desktop_hide_on_start(checked, cx)
                                        },
                                        cx,
                                    ))
                                })
                                .when(show_minimize_to_tray_option, |this| {
                                    this.child(render_checkbox_row(
                                        "desktop-settings-minimize-to-tray",
                                        "Minimize to system tray on close",
                                        settings.minimize_to_tray,
                                        tray_disabled,
                                        tray_note,
                                        |this, checked, cx| {
                                            this.set_desktop_minimize_to_tray(checked, cx)
                                        },
                                        cx,
                                    ))
                                })
                                .child(render_checkbox_row(
                                    "desktop-settings-start-fullscreen",
                                    "Start in fullscreen",
                                    settings.start_in_fullscreen,
                                    false,
                                    None,
                                    |this, checked, cx| {
                                        this.set_desktop_start_in_fullscreen(checked, cx)
                                    },
                                    cx,
                                ))
                                .when(modal.show_native_title_bar_option, |this| {
                                    this.child(render_checkbox_row(
                                        "desktop-settings-native-title-bar",
                                        "Use native title bar",
                                        settings.use_native_title_bar,
                                        false,
                                        None,
                                        |this, checked, cx| {
                                            this.set_desktop_use_native_title_bar(checked, cx)
                                        },
                                        cx,
                                    ))
                                    .when_some(
                                        title_bar_notice,
                                        |this, notice| {
                                            this.child(
                                                div()
                                                    .id("desktop-settings-title-bar-restart-banner")
                                                    .w_full()
                                                    .px(rem(12.))
                                                    .py(rem(8.))
                                                    .rounded(cx.theme().radius)
                                                    .border_1()
                                                    .border_color(warning_border)
                                                    .bg(warning_bg)
                                                    .child(
                                                        Label::new(notice)
                                                            .text_xs()
                                                            .font_medium()
                                                            .text_color(warning_fg),
                                                    ),
                                            )
                                        },
                                    )
                                }),
                        )
                        .when(show_badges_section, |this| {
                            this.child(div().h_px().w_full().bg(border)).child(
                                div()
                                    .v_flex()
                                    .gap(rem(10.))
                                    .child(section_heading("Badges", cx))
                                    .child(render_checkbox_row(
                                        "desktop-settings-show-unread-badge",
                                        "Show unread badge",
                                        settings.show_unread_badge,
                                        false,
                                        Some((
                                            "Show a dot on the app icon for unread channels. Mentions always show a badge.",
                                            false,
                                        )),
                                        |this, checked, cx| {
                                            this.set_desktop_show_unread_badge(checked, cx);
                                        },
                                        cx,
                                    )),
                            )
                        })
                        .child(div().h_px().w_full().bg(border))
                        // Close Behavior
                        .child(
                            div()
                                .v_flex()
                                .gap(rem(10.))
                                .child(section_heading("Behavior", cx))
                                .child(render_checkbox_row(
                                    "desktop-settings-confirm-close",
                                    "Confirm before closing",
                                    confirm_checked,
                                    false,
                                    None,
                                    |this, checked, cx| {
                                        this.set_desktop_confirm_before_closing(checked, cx)
                                    },
                                    cx,
                                )),
                        )
                        .child(div().h_px().w_full().bg(border))
                        // Global View Limit
                        .child(
                            div()
                                .v_flex()
                                .gap(rem(8.))
                                .child(section_heading("Views", cx))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(rem(16.))
                                        .child(
                                            div()
                                                .v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap(rem(2.))
                                                .child(
                                                    Label::new("Maximum open views")
                                                        .text_sm()
                                                        .font_medium()
                                                        .text_color(fg),
                                                )
                                                .child(
                                                    Label::new(VIEW_LIMIT_DESCRIPTION)
                                                        .text_xs()
                                                        .text_color(muted),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap(rem(6.))
                                                .p(rem(3.))
                                                .rounded(cx.theme().radius)
                                                .border_1()
                                                .border_color(border)
                                                .bg(surface)
                                                .child(
                                                    Button::new("desktop-settings-view-limit-dec")
                                                        .ghost()
                                                        .small()
                                                        .label("-")
                                                        .disabled(!can_dec_views)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.step_desktop_view_limit(-1, cx);
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .min_w(rem(32.))
                                                        .flex()
                                                        .justify_center()
                                                        .child(
                                                            Label::new(format!(
                                                                "{view_limit_value}"
                                                            ))
                                                            .text_sm()
                                                            .font_semibold()
                                                            .text_color(fg),
                                                        ),
                                                )
                                                .child(
                                                    Button::new("desktop-settings-view-limit-inc")
                                                        .ghost()
                                                        .small()
                                                        .label("+")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.step_desktop_view_limit(1, cx);
                                                        })),
                                                ),
                                        ),
                                )
                                .child(
                                    Label::new(format!(
                                        "Minimum: {view_limit_floor} (configured server count)"
                                    ))
                                    .text_xs()
                                    .text_color(muted),
                                )
                                .when_some(view_limit_error, |this, err| {
                                    this.child(Label::new(err).text_xs().text_color(danger))
                                }),
                        )
                        .child(div().h_px().w_full().bg(border))
                        // Zoom
                        .child(
                            div()
                                .v_flex()
                                .gap(rem(8.))
                                .child(section_heading("Zoom", cx))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(rem(16.))
                                        .child(
                                            Label::new("Content zoom level")
                                                .text_sm()
                                                .font_medium()
                                                .text_color(fg),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap(rem(6.))
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap(rem(6.))
                                                        .p(rem(3.))
                                                        .rounded(cx.theme().radius)
                                                        .border_1()
                                                        .border_color(border)
                                                        .bg(surface)
                                                        .child(
                                                            Button::new(
                                                                "desktop-settings-zoom-out",
                                                            )
                                                            .ghost()
                                                            .small()
                                                            .label("-")
                                                            .disabled(!can_zoom_out)
                                                            .on_click(cx.listener(
                                                                |this, _, window, cx| {
                                                                    this.apply_desktop_zoom(
                                                                        ZoomShortcut::ZoomOut,
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                        )
                                                        .child(
                                                            div()
                                                                .min_w(rem(48.))
                                                                .flex()
                                                                .justify_center()
                                                                .child(
                                                                    Label::new(format!(
                                                                        "{zoom_percent}%"
                                                                    ))
                                                                    .text_sm()
                                                                    .font_semibold()
                                                                    .text_color(fg),
                                                                ),
                                                        )
                                                        .child(
                                                            Button::new("desktop-settings-zoom-in")
                                                                .ghost()
                                                                .small()
                                                                .label("+")
                                                                .disabled(!can_zoom_in)
                                                                .on_click(cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.apply_desktop_zoom(
                                                                            ZoomShortcut::ZoomIn,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    Button::new("desktop-settings-zoom-reset")
                                                        .ghost()
                                                        .small()
                                                        .label("Reset")
                                                        .disabled(!can_zoom_reset)
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.apply_desktop_zoom(
                                                                    ZoomShortcut::Reset,
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                ),
                                        ),
                                ),
                        )
                )
                .when_some(settings_error, |this, err| {
                    this.child(
                        div()
                            .id("desktop-settings-error-banner")
                            .w_full()
                            .px(rem(20.))
                            .py(rem(8.))
                            .border_t_1()
                            .border_color(border)
                            .child(Label::new(err).text_xs().text_color(danger)),
                    )
                })
                // Footer
                .child(
                    h_flex()
                        .w_full()
                        .px(rem(20.))
                        .py(rem(12.))
                        .justify_end()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            Button::new("desktop-settings-done-btn")
                                .primary()
                                .small()
                                .label("Done")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_desktop_settings(cx);
                                })),
                        ),
                ),
        )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::autostart::InMemoryAutoLaunch;
    use crate::close_lifecycle::{CloseAction, CloseLifecycleState, ClosePlatform};
    use crate::desktop::{CliArgs, DataDir};
    use crate::servers::{InMemoryCredentialStore, RuntimeConfig};

    use super::*;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chotamatter-desktop-settings-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn runtime_with_servers(config_path: PathBuf, count: usize) -> ServerRuntime {
        let creds = InMemoryCredentialStore::default();
        let (mut rt, _) =
            ServerRuntime::open(RuntimeConfig::with_path(Some(config_path)), Box::new(creds))
                .expect("open runtime");
        for idx in 0..count {
            rt.add_server(
                format!("Server {}", idx + 1),
                format!("https://mm-{}.example.com", idx + 1),
                None,
                None,
            )
            .expect("add server");
        }
        rt
    }

    #[test]
    fn opening_refreshes_live_autostart_status_and_surfaces_os_errors() {
        let mut desktop = DesktopLifecycle::empty(None);
        let fake = InMemoryAutoLaunch::new(true);
        let mut modal = DesktopSettingsModalState::default();

        modal.open_with_env(&mut desktop, Some(&fake), 2, false, false, true);
        assert!(modal.is_open);
        assert_eq!(modal.os_autostart_status, Some(true));
        assert!(modal.autostart_checked(desktop.settings()));
        assert!(desktop.settings().autostart);
        assert_eq!(fake.is_enabled_calls(), 1);
        assert_eq!(fake.enable_calls(), 0);
        assert_eq!(fake.disable_calls(), 0);
        assert_eq!(modal.autostart_error, None);

        // External OS disable is picked up on reopen.
        fake.set_external_state(false);
        modal.open_with_env(&mut desktop, Some(&fake), 2, false, false, true);
        assert_eq!(modal.os_autostart_status, Some(false));
        assert!(!modal.autostart_checked(desktop.settings()));
        assert_eq!(fake.is_enabled_calls(), 2);

        // OS query failure is surfaced inline.
        fake.set_fail_is_enabled(Some("systemd unreachable"));
        modal.open_with_env(&mut desktop, Some(&fake), 2, false, false, true);
        assert_eq!(modal.os_autostart_status, None);
        assert_eq!(
            modal.autostart_error.as_deref(),
            Some("systemd unreachable")
        );

        modal.close();
        assert!(!modal.is_open);
        assert_eq!(modal.autostart_error, None);
    }

    #[test]
    fn autostart_dev_mode_notice_gates_mutation_and_allows_toggle_when_unblocked() {
        let root = temp_dir("autostart-dev");
        let data_dir = DataDir::from_custom(&root);
        let mut desktop =
            DesktopLifecycle::load(Some(data_dir), &CliArgs::default()).expect("load");
        let fake = InMemoryAutoLaunch::new(false);
        let mut modal = DesktopSettingsModalState::default();

        // Debug mode blocked: notice shown, checkbox disabled, mutation skipped.
        modal.open_with_env(&mut desktop, Some(&fake), 1, false, true, true);
        assert!(!modal.autostart_checkbox_enabled());
        assert_eq!(
            modal.autostart_dev_mode_notice(),
            Some(autostart::DEV_MODE_SKIP_NOTICE)
        );
        assert!(!modal.toggle_autostart_with_mode(true, &mut desktop, &fake, true));
        assert_eq!(fake.enable_calls(), 0);
        assert!(!desktop.settings().autostart);

        // Release / --disableDevMode: enabled and updates OS + config.
        modal.open_with_env(&mut desktop, Some(&fake), 1, false, false, true);
        assert!(modal.autostart_checkbox_enabled());
        assert_eq!(modal.autostart_dev_mode_notice(), None);
        assert!(modal.toggle_autostart_with_mode(true, &mut desktop, &fake, false));
        assert_eq!(fake.enable_calls(), 1);
        assert_eq!(modal.os_autostart_status, Some(true));
        assert!(desktop.settings().autostart);

        // OS error on disable is recorded inline without corrupting state.
        fake.set_fail_disable(Some("access denied"));
        assert!(!modal.toggle_autostart_with_mode(false, &mut desktop, &fake, false));
        assert_eq!(modal.autostart_error.as_deref(), Some("access denied"));
        assert_eq!(modal.os_autostart_status, Some(true));
        assert!(desktop.settings().autostart);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tray_options_are_disabled_with_note_until_tray_is_active() {
        let root = temp_dir("tray-gate");
        let data_dir = DataDir::from_custom(&root);
        let mut desktop =
            DesktopLifecycle::load(Some(data_dir), &CliArgs::default()).expect("load");
        let mut modal = DesktopSettingsModalState::default();

        modal.open_with_env(&mut desktop, None, 1, false, false, true);
        assert!(!modal.tray_options_enabled());
        assert_eq!(modal.tray_note(), Some(TRAY_REQUIRED_NOTE));
        assert!(!modal.set_hide_on_start(true, &mut desktop));
        assert!(!desktop.settings().hide_on_start);
        assert!(!modal.set_minimize_to_tray(true, &mut desktop));
        assert!(!desktop.settings().minimize_to_tray);

        // When tray is active, controls become editable and persist.
        modal.open_with_env(&mut desktop, None, 1, true, false, true);
        assert!(modal.tray_options_enabled());
        assert_eq!(modal.tray_note(), None);
        assert!(modal.set_hide_on_start(true, &mut desktop));
        assert!(desktop.settings().hide_on_start);
        assert!(modal.set_minimize_to_tray(true, &mut desktop));
        assert!(desktop.settings().minimize_to_tray);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn native_title_bar_is_linux_only_and_tracks_restart_required_banner() {
        let root = temp_dir("title-bar");
        let data_dir = DataDir::from_custom(&root);
        let mut desktop =
            DesktopLifecycle::load(Some(data_dir.clone()), &CliArgs::default()).expect("load");
        let mut modal = DesktopSettingsModalState::default();

        // Non-Linux hides the control and suppresses the banner; fullscreen stays enabled.
        modal.open_with_env(&mut desktop, None, 1, false, false, false);
        assert!(!modal.show_native_title_bar_option);
        assert_eq!(modal.title_bar_restart_notice(), None);
        assert!(!modal.set_use_native_title_bar(true, &mut desktop));
        assert!(!desktop.settings().use_native_title_bar);
        assert!(modal.set_start_in_fullscreen(true, &mut desktop));
        assert!(desktop.settings().start_in_fullscreen);

        // Linux shows the control, sets restart-required on change, and clears on revert.
        modal.open_with_env(&mut desktop, None, 1, false, false, true);
        assert!(modal.show_native_title_bar_option);
        assert_eq!(modal.title_bar_restart_notice(), None);
        assert!(modal.set_use_native_title_bar(true, &mut desktop));
        assert!(desktop.settings().use_native_title_bar);
        assert!(modal.restart_required);
        assert_eq!(
            modal.title_bar_restart_notice(),
            Some(TITLE_BAR_RESTART_NOTICE)
        );

        let reloaded = DesktopLifecycle::load(Some(data_dir), &CliArgs::default()).expect("reload");
        assert!(reloaded.settings().use_native_title_bar);
        assert!(reloaded.settings().start_in_fullscreen);

        assert!(modal.set_use_native_title_bar(false, &mut desktop));
        assert!(!modal.restart_required);
        assert_eq!(modal.title_bar_restart_notice(), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn confirm_before_closing_inverts_always_close_and_reenables_close_dialog() {
        let root = temp_dir("confirm-close");
        let data_dir = DataDir::from_custom(&root);
        let mut desktop =
            DesktopLifecycle::load(Some(data_dir.clone()), &CliArgs::default()).expect("load");
        let mut modal = DesktopSettingsModalState::default();
        modal.open_with_env(&mut desktop, None, 1, false, false, true);

        assert!(DesktopSettingsModalState::confirm_before_closing(
            desktop.settings()
        ));
        assert!(!desktop.settings().always_close);

        // Turning off "Confirm before closing" sets always_close = true.
        assert!(modal.set_confirm_before_closing(false, &mut desktop));
        assert!(desktop.settings().always_close);
        assert!(!DesktopSettingsModalState::confirm_before_closing(
            desktop.settings()
        ));
        let mut lifecycle = CloseLifecycleState::new(false);
        assert_eq!(
            lifecycle.request_close(ClosePlatform::Linux, desktop.settings()),
            Some(CloseAction::QuitImmediately)
        );

        // Re-enabling persists always_close = false and brings back the confirmation dialog.
        assert!(modal.set_confirm_before_closing(true, &mut desktop));
        let reloaded = DesktopLifecycle::load(Some(data_dir), &CliArgs::default()).expect("reload");
        assert!(!reloaded.settings().always_close);
        let mut reopened_lifecycle = CloseLifecycleState::new(false);
        assert_eq!(
            reopened_lifecycle.request_close(ClosePlatform::Linux, reloaded.settings()),
            Some(CloseAction::ShowCloseConfirmDialog)
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn view_limit_stepper_floors_at_server_count_and_persists_through_runtime() {
        let root = temp_dir("view-limit");
        let cfg_path = root.join("config.json");
        let mut rt = runtime_with_servers(cfg_path.clone(), 3);
        let mut modal = DesktopSettingsModalState::default();

        modal.sync_view_limit(rt.view_limit(), rt.len());
        assert_eq!(modal.view_limit_floor, 3);
        assert_eq!(modal.view_limit_value, 15);
        assert!(modal.can_decrement_view_limit());

        // Attempting to set below server count clamps at 3.
        modal.apply_view_limit(1, &mut rt).expect("clamped");
        assert_eq!(rt.view_limit(), 3);
        assert_eq!(modal.view_limit_value, 3);
        assert!(!modal.can_decrement_view_limit());
        assert_eq!(modal.decrement_view_limit_target(), 3);

        // Stepping up persists to config.json alongside desktop settings.
        let inc = modal.increment_view_limit_target();
        modal.apply_view_limit(inc, &mut rt).expect("inc");
        assert_eq!(rt.view_limit(), 4);

        let (reloaded, _) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg_path)),
            Box::new(InMemoryCredentialStore::default()),
        )
        .expect("reload runtime");
        assert_eq!(reloaded.view_limit(), 4);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn zoom_actions_match_shared_desktop_lifecycle_helpers() {
        let mut desktop = DesktopLifecycle::empty(None);
        assert_eq!(desktop.zoom_percent(), 100);

        assert!(desktop.apply_zoom_shortcut(ZoomShortcut::ZoomIn));
        assert_eq!(desktop.zoom_percent(), 110);

        assert!(desktop.apply_zoom_shortcut(ZoomShortcut::ZoomOut));
        assert!(desktop.apply_zoom_shortcut(ZoomShortcut::ZoomOut));
        assert_eq!(desktop.zoom_percent(), 90);

        assert!(desktop.apply_zoom_shortcut(ZoomShortcut::Reset));
        assert_eq!(desktop.zoom_percent(), 100);
    }

    #[test]
    fn platform_visibility_and_labels_for_tray_and_badge_sections() {
        let mut desktop = DesktopLifecycle::empty(None);
        let mut modal = DesktopSettingsModalState::default();

        // macOS: show_tray_icon ("Show icon in the menu bar") & show_unread_badge visible;
        // tray_icon_theme, hide_on_start, minimize_to_tray, and native title bar hidden.
        modal.open_with_platform(&mut desktop, None, 1, true, false, ClosePlatform::MacOs);
        assert!(modal.show_system_tray_section());
        assert!(modal.show_tray_icon_option());
        assert_eq!(modal.show_tray_icon_label(), "Show icon in the menu bar");
        assert!(!modal.show_tray_icon_theme_option());
        assert!(!modal.show_hide_on_start_option());
        assert!(!modal.show_minimize_to_tray_option());
        assert!(modal.show_badges_section());
        assert!(modal.show_unread_badge_option());
        assert!(!modal.show_native_title_bar_option);
        assert!(!modal.set_tray_icon_theme(TrayIconTheme::Dark, &mut desktop));
        assert!(!modal.set_hide_on_start(true, &mut desktop));
        assert!(!modal.set_minimize_to_tray(true, &mut desktop));

        // Windows: tray_icon_theme, hide_on_start, minimize_to_tray, show_unread_badge visible;
        // show_tray_icon hidden (always forced on) and native title bar hidden.
        modal.open_with_platform(&mut desktop, None, 1, true, false, ClosePlatform::Windows);
        assert!(modal.show_system_tray_section());
        assert!(!modal.show_tray_icon_option());
        assert!(modal.show_tray_icon_theme_option());
        assert!(modal.show_hide_on_start_option());
        assert!(modal.show_minimize_to_tray_option());
        assert!(modal.show_badges_section());
        assert!(modal.show_unread_badge_option());
        assert!(!modal.show_native_title_bar_option);
        assert!(!modal.set_show_tray_icon(false, &mut desktop));
        assert!(desktop.settings().show_tray_icon);

        // Linux: show_tray_icon ("Show icon in the notification area"), tray_icon_theme,
        // hide_on_start, minimize_to_tray, and native title bar visible; show_unread_badge hidden.
        modal.open_with_platform(&mut desktop, None, 1, true, false, ClosePlatform::Linux);
        assert!(modal.show_system_tray_section());
        assert!(modal.show_tray_icon_option());
        assert_eq!(
            modal.show_tray_icon_label(),
            "Show icon in the notification area"
        );
        assert!(modal.show_tray_icon_theme_option());
        assert!(modal.show_hide_on_start_option());
        assert!(modal.show_minimize_to_tray_option());
        assert!(!modal.show_badges_section());
        assert!(!modal.show_unread_badge_option());
        assert!(modal.show_native_title_bar_option);
        assert!(!modal.set_show_unread_badge(false, &mut desktop));
        assert!(desktop.settings().show_unread_badge);
    }

    #[test]
    fn dynamic_tray_active_transitions_gate_theme_hide_and_minimize_live() {
        let root = temp_dir("dynamic-tray-active");
        let data_dir = DataDir::from_custom(&root);
        let mut desktop =
            DesktopLifecycle::load(Some(data_dir), &CliArgs::default()).expect("load");
        let mut modal = DesktopSettingsModalState::default();

        modal.open_with_platform(&mut desktop, None, 1, false, false, ClosePlatform::Linux);
        assert!(!modal.tray_options_enabled());
        assert!(!modal.tray_icon_theme_enabled());
        assert_eq!(modal.tray_note(), Some(TRAY_REQUIRED_NOTE));
        assert!(!modal.set_tray_icon_theme(TrayIconTheme::Light, &mut desktop));
        assert_eq!(desktop.settings().tray_icon_theme, TrayIconTheme::UseSystem);
        assert!(!modal.set_hide_on_start(true, &mut desktop));
        assert!(!modal.set_minimize_to_tray(true, &mut desktop));

        // Flip tray_active on live without reopening the modal.
        modal.set_tray_active(true);
        assert!(modal.tray_options_enabled());
        assert!(modal.tray_icon_theme_enabled());
        assert_eq!(modal.tray_note(), None);
        assert!(modal.set_tray_icon_theme(TrayIconTheme::Light, &mut desktop));
        assert_eq!(desktop.settings().tray_icon_theme, TrayIconTheme::Light);
        assert!(modal.set_hide_on_start(true, &mut desktop));
        assert!(desktop.settings().hide_on_start);
        assert!(modal.set_minimize_to_tray(true, &mut desktop));
        assert!(desktop.settings().minimize_to_tray);

        // Flip tray_active back off live (e.g. show_tray_icon turned off).
        modal.set_tray_active(false);
        assert!(!modal.tray_options_enabled());
        assert!(!modal.tray_icon_theme_enabled());
        assert_eq!(modal.tray_note(), Some(TRAY_REQUIRED_NOTE));
        assert!(!modal.set_tray_icon_theme(TrayIconTheme::Dark, &mut desktop));
        assert_eq!(desktop.settings().tray_icon_theme, TrayIconTheme::Light);
        assert!(!modal.set_hide_on_start(false, &mut desktop));
        assert!(desktop.settings().hide_on_start);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tray_and_badge_toggles_roll_back_cleanly_on_save_failure() {
        let root = temp_dir("rollback");
        let data_dir = DataDir::from_custom(&root);
        let mut desktop =
            DesktopLifecycle::load(Some(data_dir.clone()), &CliArgs::default()).expect("load");
        // Make config.json unwritable by placing a directory at its path.
        std::fs::create_dir_all(data_dir.config_path()).expect("create blocking dir");

        let mut modal = DesktopSettingsModalState::default();
        modal.open_with_platform(&mut desktop, None, 1, true, false, ClosePlatform::Linux);

        assert!(!modal.set_show_tray_icon(false, &mut desktop));
        assert!(desktop.settings().show_tray_icon);
        assert!(modal.settings_error.is_some());

        modal.settings_error = None;
        assert!(!modal.set_tray_icon_theme(TrayIconTheme::Dark, &mut desktop));
        assert_eq!(desktop.settings().tray_icon_theme, TrayIconTheme::UseSystem);
        assert!(modal.settings_error.is_some());

        modal.open_with_platform(&mut desktop, None, 1, true, false, ClosePlatform::Windows);
        assert!(!modal.set_show_unread_badge(false, &mut desktop));
        assert!(desktop.settings().show_unread_badge);
        assert!(modal.settings_error.is_some());

        let _ = std::fs::remove_dir_all(&root);
    }
}
