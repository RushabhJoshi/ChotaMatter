use std::collections::HashMap;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _, TITLE_BAR_HEIGHT,
    button::{Button, ButtonVariants as _},
    input::Input,
    label::Label,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use crate::LoginApp;
use crate::chat::{emoji_display, render_emoji_glyph};
use crate::custom_status::{
    DEFAULT_CUSTOM_STATUS_EMOJI, format_expiry_summary, format_until_datetime_label,
    parse_future_local_datetime,
};
use crate::icons::{icon, render_avatar_image};
use crate::mattermost::LoginSuccess;
use crate::sidebar::status_color;
use crate::zoom::rem;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceStatus {
    Online,
    Away,
    DoNotDisturb,
    Offline,
    OutOfOffice,
}

impl PresenceStatus {
    pub fn from_str_or_offline(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("online") => Self::Online,
            Some("away") => Self::Away,
            Some("dnd") => Self::DoNotDisturb,
            Some("ooo") => Self::OutOfOffice,
            _ => Self::Offline,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Away => "away",
            Self::DoNotDisturb => "dnd",
            Self::Offline => "offline",
            Self::OutOfOffice => "ooo",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Away => "Away",
            Self::DoNotDisturb => "Do Not Disturb",
            Self::Offline => "Offline",
            Self::OutOfOffice => "Out of Office",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DndDuration {
    DontClear,
    ThirtyMinutes,
    OneHour,
    TwoHours,
    Tomorrow,
}

impl DndDuration {
    pub fn label(self) -> &'static str {
        match self {
            Self::DontClear => "Don't clear",
            Self::ThirtyMinutes => "30 mins",
            Self::OneHour => "1 hour",
            Self::TwoHours => "2 hours",
            Self::Tomorrow => "Tomorrow",
        }
    }
}

/// Computes `dnd_end_time` in Unix seconds (`0` for `DontClear`).
pub fn compute_dnd_end_time(
    duration: DndDuration,
    now_unix_secs: i64,
    tz: &jiff::tz::TimeZone,
) -> i64 {
    match duration {
        DndDuration::DontClear => 0,
        DndDuration::ThirtyMinutes => now_unix_secs.saturating_add(30 * 60),
        DndDuration::OneHour => now_unix_secs.saturating_add(60 * 60),
        DndDuration::TwoHours => now_unix_secs.saturating_add(2 * 60 * 60),
        DndDuration::Tomorrow => {
            let Ok(now_ts) = jiff::Timestamp::from_second(now_unix_secs) else {
                return now_unix_secs.saturating_add(24 * 60 * 60);
            };
            let local_today = now_ts.to_zoned_datetime(tz.clone()).date();
            let Some(tomorrow) = local_today.checked_add(jiff::Span::new().days(1)).ok() else {
                return now_unix_secs.saturating_add(24 * 60 * 60);
            };
            tomorrow
                .at(9, 0, 0, 0)
                .to_zoned_datetime(tz.clone())
                .map(|zdt| zdt.timestamp().as_second())
                .unwrap_or_else(|_| now_unix_secs.saturating_add(24 * 60 * 60))
        }
    }
}

pub fn default_custom_dnd_date_time(
    now_unix_secs: i64,
    tz: &jiff::tz::TimeZone,
) -> (String, String) {
    let target_secs = now_unix_secs.saturating_add(60 * 60);
    if let Ok(ts) = jiff::Timestamp::from_second(target_secs) {
        let local = ts.to_zoned_datetime(tz.clone());
        return (
            format!(
                "{:04}-{:02}-{:02}",
                local.year(),
                local.month(),
                local.day()
            ),
            format!("{:02}:{:02}", local.hour(), local.minute()),
        );
    }
    ("2026-01-01".to_string(), "09:00".to_string())
}

pub fn parse_and_validate_custom_dnd_datetime(
    date_str: &str,
    time_str: &str,
    now_unix_secs: i64,
    tz: &jiff::tz::TimeZone,
) -> Result<i64, String> {
    let now_ts = jiff::Timestamp::from_second(now_unix_secs)
        .map_err(|_| "Invalid current timestamp".to_string())?;
    let now = now_ts.to_zoned_datetime(tz.clone());
    let target = parse_future_local_datetime(date_str, time_str, &now)?;
    Ok(target.as_second())
}

pub fn format_dnd_until_label(
    dnd_end_time: i64,
    now_unix_secs: i64,
    tz: &jiff::tz::TimeZone,
) -> String {
    if dnd_end_time <= 0 {
        return "Until indefinitely".to_string();
    }
    let (Ok(end_ts), Ok(now_ts)) = (
        jiff::Timestamp::from_second(dnd_end_time),
        jiff::Timestamp::from_second(now_unix_secs),
    ) else {
        return "Until indefinitely".to_string();
    };
    let end_local = end_ts.to_zoned_datetime(tz.clone());
    let now_local = now_ts.to_zoned_datetime(tz.clone());
    format_until_datetime_label(&end_local, &now_local, true)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DndCustomTimeModalState {
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OooResetConfirmModalState {
    pub target_status: PresenceStatus,
    pub target_dnd_end_time: Option<i64>,
    pub dont_ask_again: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusChangeAction {
    Ignored,
    PromptOooReset,
    Apply {
        status: PresenceStatus,
        dnd_end_time: Option<i64>,
        disable_auto_responder: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingStatusRollback {
    previous_own_status: Option<String>,
    previous_sidebar_status: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AccountMenuState {
    pub is_open: bool,
    pub dnd_submenu_open: bool,
    pub dnd_custom_modal: Option<DndCustomTimeModalState>,
    pub ooo_reset_modal: Option<OooResetConfirmModalState>,
    pub is_updating_status: bool,
    pub error: Option<String>,
    pending_rollback: Option<PendingStatusRollback>,
}

impl AccountMenuState {
    #[cfg(test)]
    pub fn open(&mut self) {
        self.is_open = true;
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.dnd_submenu_open = false;
    }

    pub fn toggle(&mut self) {
        self.is_open = !self.is_open;
        if !self.is_open {
            self.dnd_submenu_open = false;
        }
    }

    pub fn open_dnd_custom_modal(&mut self) {
        self.is_open = false;
        self.dnd_submenu_open = false;
        self.dnd_custom_modal = Some(DndCustomTimeModalState::default());
    }

    pub fn close_dnd_custom_modal(&mut self) {
        if !self.is_updating_status {
            self.dnd_custom_modal = None;
        }
    }

    pub fn request_status_change(
        &mut self,
        current_status: PresenceStatus,
        target_status: PresenceStatus,
        dnd_end_time: Option<i64>,
        has_auto_reset_pref: bool,
    ) -> StatusChangeAction {
        if self.is_updating_status {
            return StatusChangeAction::Ignored;
        }
        if current_status == PresenceStatus::OutOfOffice && !has_auto_reset_pref {
            self.is_open = false;
            self.dnd_submenu_open = false;
            self.dnd_custom_modal = None;
            self.ooo_reset_modal = Some(OooResetConfirmModalState {
                target_status,
                target_dnd_end_time: dnd_end_time,
                dont_ask_again: false,
                error: None,
            });
            return StatusChangeAction::PromptOooReset;
        }
        self.dnd_custom_modal = None;
        self.ooo_reset_modal = None;
        StatusChangeAction::Apply {
            status: target_status,
            dnd_end_time,
            disable_auto_responder: current_status == PresenceStatus::OutOfOffice,
        }
    }

    pub fn toggle_ooo_dont_ask_again(&mut self) {
        if let Some(modal) = self.ooo_reset_modal.as_mut() {
            modal.dont_ask_again = !modal.dont_ask_again;
        }
    }

    pub fn cancel_ooo_reset(&mut self) {
        if !self.is_updating_status {
            self.ooo_reset_modal = None;
        }
    }

    pub fn confirm_ooo_reset(&self) -> Option<(PresenceStatus, Option<i64>, bool)> {
        if self.is_updating_status {
            return None;
        }
        self.ooo_reset_modal
            .as_ref()
            .map(|m| (m.target_status, m.target_dnd_end_time, m.dont_ask_again))
    }

    /// Optimistically applies `target` to `own_status` and `sidebar_statuses`,
    /// saving prior values for rollback if the server request fails.
    pub fn begin_status_update(
        &mut self,
        user_id: &str,
        target: PresenceStatus,
        own_status: &mut Option<String>,
        sidebar_statuses: Option<&mut HashMap<String, String>>,
    ) -> bool {
        if self.is_updating_status {
            return false;
        }
        let previous_own_status = own_status.clone();
        let previous_sidebar_status = sidebar_statuses
            .as_ref()
            .and_then(|map| map.get(user_id).cloned());

        self.pending_rollback = Some(PendingStatusRollback {
            previous_own_status,
            previous_sidebar_status,
        });
        self.is_updating_status = true;
        self.error = None;
        self.is_open = false;
        self.dnd_submenu_open = false;
        self.dnd_custom_modal = None;
        self.ooo_reset_modal = None;

        let next = target.as_str().to_string();
        *own_status = Some(next.clone());
        if let Some(map) = sidebar_statuses {
            map.insert(user_id.to_string(), next);
        }
        true
    }

    pub fn finish_status_update_ok(
        &mut self,
        user_id: &str,
        server_status: &str,
        own_status: &mut Option<String>,
        sidebar_statuses: Option<&mut HashMap<String, String>>,
    ) {
        self.is_updating_status = false;
        self.pending_rollback = None;
        self.error = None;
        let normalized = server_status.to_string();
        *own_status = Some(normalized.clone());
        if let Some(map) = sidebar_statuses {
            map.insert(user_id.to_string(), normalized);
        }
    }

    pub fn finish_status_update_err(
        &mut self,
        user_id: &str,
        err: String,
        own_status: &mut Option<String>,
        sidebar_statuses: Option<&mut HashMap<String, String>>,
    ) {
        self.is_updating_status = false;
        self.error = Some(err);
        if let Some(rollback) = self.pending_rollback.take() {
            *own_status = rollback.previous_own_status;
            if let Some(map) = sidebar_statuses {
                match rollback.previous_sidebar_status {
                    Some(prev) => {
                        map.insert(user_id.to_string(), prev);
                    }
                    None => {
                        map.remove(user_id);
                    }
                }
            }
        }
    }
}

fn render_avatar_with_status_badge(
    app: &LoginApp,
    session: &LoginSuccess,
    size_px: f32,
    badge_px: f32,
    status: PresenceStatus,
    cx: &Context<LoginApp>,
) -> AnyElement {
    let avatar = app.avatar_image(&session.user.id);
    let initials = session.user.initials();
    let dot_color = status_color(status.as_str());

    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .size(rem(size_px))
        .rounded_full()
        .bg(cx.theme().muted)
        .flex_shrink_0()
        .child(match avatar {
            Some(image) => render_avatar_image(image),
            None => Label::new(initials)
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .into_any_element(),
        })
        .child(
            div()
                .absolute()
                .right(px(-1.))
                .bottom(px(-1.))
                .size(rem(badge_px))
                .rounded_full()
                .border_1()
                .border_color(cx.theme().background)
                .bg(dot_color),
        )
        .into_any_element()
}

fn resolve_custom_status_emoji(
    cs: &crate::mattermost::CustomStatus,
    custom_emojis: &[crate::mattermost::CustomEmoji],
) -> (String, bool) {
    let emoji_name = if cs.emoji.trim().is_empty() {
        DEFAULT_CUSTOM_STATUS_EMOJI
    } else {
        cs.emoji.trim()
    };
    let is_custom = custom_emojis
        .iter()
        .any(|e| e.name.eq_ignore_ascii_case(emoji_name));
    let glyph = if is_custom {
        format!(":{emoji_name}:")
    } else {
        emoji_display(emoji_name)
    };
    (glyph, is_custom)
}

pub fn render_account_menu_trigger(
    app: &LoginApp,
    session: &LoginSuccess,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let status = PresenceStatus::from_str_or_offline(app.own_status.as_deref());
    let is_open = app.account_menu.is_open;
    let active_custom_status = if app.server_client_config.is_custom_status_enabled() {
        app.active_custom_status()
    } else {
        None
    };

    div()
        .h_flex()
        .items_center()
        .gap_1p5()
        .when_some(active_custom_status, |this, cs| {
            let (glyph, is_custom) = resolve_custom_status_emoji(&cs, &app.custom_emojis);
            this.child(
                div()
                    .id("topnav-custom-status-btn")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(rem(26.))
                    .rounded(rem(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary_hover))
                    .child(render_emoji_glyph(glyph, 16., is_custom, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_custom_status_modal(Some(window), cx);
                    })),
            )
        })
        .child(
            div()
                .id("topnav-account-menu-btn")
                .flex()
                .items_center()
                .justify_center()
                .p(rem(2.))
                .rounded_full()
                .cursor_pointer()
                .when(is_open, |s| s.bg(cx.theme().accent))
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(render_avatar_with_status_badge(
                    app, session, 26., 9., status, cx,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_account_menu(cx);
                })),
        )
}

pub fn render_account_menu_popover(
    app: &LoginApp,
    session: &LoginSuccess,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let current_status = PresenceStatus::from_str_or_offline(app.own_status.as_deref());
    let display_name = session.user.display_name();
    let username = format!("@{}", session.user.username);
    let now_secs = jiff::Timestamp::now().as_second();
    let tz = app.display_settings().timezone;
    let dnd_subtitle = if current_status == PresenceStatus::DoNotDisturb {
        format_dnd_until_label(app.own_dnd_end_time.unwrap_or(0), now_secs, &tz)
    } else {
        "Disables all notifications".to_string()
    };
    let custom_status_enabled = app.server_client_config.is_custom_status_enabled();
    let active_custom_status = if custom_status_enabled {
        app.active_custom_status()
    } else {
        None
    };
    let now = app.current_zoned_now();
    let statuses = [
        (PresenceStatus::Online, None),
        (PresenceStatus::Away, None),
        (PresenceStatus::DoNotDisturb, Some(dnd_subtitle)),
        (PresenceStatus::Offline, None),
    ];

    div()
        .id("account-menu-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_account_menu(cx);
            }),
        )
        .child(
            div()
                .v_flex()
                .w_full()
                .pt(TITLE_BAR_HEIGHT)
                .child(div().h(rem(42.)).flex_shrink_0())
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .justify_end()
                        .items_start()
                        .gap_1p5()
                        .pr_3()
                        .when(app.account_menu.dnd_submenu_open, |this| {
                            this.child(render_dnd_clear_after_submenu(cx))
                        })
                        .child(
                            div()
                                .id("account-menu-popover")
                                .v_flex()
                                .w(rem(264.))
                                .py_1p5()
                                .rounded(cx.theme().radius_lg)
                                .border_1()
                                .border_color(cx.theme().border)
                                .bg(cx.theme().popover)
                                .shadow_lg()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    div()
                                        .id("account-menu-identity-header")
                                        .h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2p5()
                                        .px_3()
                                        .py_2()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_profile_modal(cx);
                                        }))
                                        .child(render_avatar_with_status_badge(
                                            app,
                                            session,
                                            36.,
                                            10.,
                                            current_status,
                                            cx,
                                        ))
                                        .child(
                                            div()
                                                .v_flex()
                                                .min_w_0()
                                                .flex_1()
                                                .child(
                                                    Label::new(display_name)
                                                        .text_sm()
                                                        .font_semibold()
                                                        .text_color(cx.theme().foreground)
                                                        .truncate(),
                                                )
                                                .child(
                                                    Label::new(username)
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .truncate(),
                                                )
                                                .child(
                                                    Label::new(current_status.label())
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground),
                                                ),
                                        ),
                                )
                                .child(div().h(px(1.)).w_full().my_1().bg(cx.theme().border))
                                .when(current_status == PresenceStatus::OutOfOffice, |this| {
                                    this.child(
                                        div()
                                            .id("account-status-ooo")
                                            .h_flex()
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .px_3()
                                            .py_1p5()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(cx.theme().secondary_hover))
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_2p5()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .size(rem(9.))
                                                            .rounded_full()
                                                            .bg(status_color("ooo"))
                                                            .flex_shrink_0(),
                                                    )
                                                    .child(
                                                        div()
                                                            .v_flex()
                                                            .min_w_0()
                                                            .child(
                                                                Label::new("Out of Office")
                                                                    .text_sm()
                                                                    .text_color(
                                                                        cx.theme().foreground,
                                                                    ),
                                                            )
                                                            .child(
                                                                Label::new(
                                                                    "Automatic replies are enabled",
                                                                )
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                ),
                                                            ),
                                                    ),
                                            )
                                            .child(icon(
                                                AssetIconName::Check,
                                                14.,
                                                cx.theme().primary,
                                                cx,
                                            ))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_own_presence_status(
                                                    PresenceStatus::Online,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(div().h(px(1.)).w_full().my_1().bg(cx.theme().border))
                                })
                                .when(custom_status_enabled, |this| {
                                    this.child(match active_custom_status {
                                        Some(cs) => {
                                            let (glyph, is_custom) = resolve_custom_status_emoji(
                                                &cs,
                                                &app.custom_emojis,
                                            );
                                            let expiry_label = format_expiry_summary(&cs, &now);
                                            let status_text = if cs.text.trim().is_empty() {
                                                "Custom status".to_string()
                                            } else {
                                                cs.text.clone()
                                            };

                                            div()
                                                .id("account-menu-custom-status-row")
                                                .h_flex()
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .px_3()
                                                .py_1p5()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                                .child(
                                                    div()
                                                        .h_flex()
                                                        .items_center()
                                                        .gap_2p5()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(render_emoji_glyph(
                                                            glyph, 15., is_custom, cx,
                                                        ))
                                                        .child(
                                                            div()
                                                                .v_flex()
                                                                .min_w_0()
                                                                .flex_1()
                                                                .child(
                                                                    Label::new(status_text)
                                                                        .text_sm()
                                                                        .text_color(
                                                                            cx.theme().foreground,
                                                                        )
                                                                        .truncate(),
                                                                )
                                                                .when_some(
                                                                    expiry_label,
                                                                    |col, exp| {
                                                                        col.child(
                                                                Label::new(exp)
                                                                    .text_xs()
                                                                    .text_color(
                                                                        cx.theme().muted_foreground,
                                                                    ),
                                                            )
                                                                    },
                                                                ),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id("account-menu-clear-custom-status-btn")
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .size(rem(22.))
                                                        .rounded(rem(4.))
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(cx.theme().accent))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| {
                                                                cx.stop_propagation();
                                                            },
                                                        )
                                                        .child(icon(
                                                            AssetIconName::Close,
                                                            12.,
                                                            cx.theme().muted_foreground,
                                                            cx,
                                                        ))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.clear_custom_status(cx);
                                                        })),
                                                )
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_custom_status_modal(Some(window), cx);
                                                }))
                                                .into_any_element()
                                        }
                                        None => div()
                                            .id("account-menu-set-custom-status-btn")
                                            .h_flex()
                                            .w_full()
                                            .items_center()
                                            .gap_2p5()
                                            .px_3()
                                            .py_1p5()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(cx.theme().secondary_hover))
                                            .child(render_emoji_glyph(
                                                emoji_display(DEFAULT_CUSTOM_STATUS_EMOJI),
                                                15.,
                                                false,
                                                cx,
                                            ))
                                            .child(
                                                Label::new("Set custom status")
                                                    .text_sm()
                                                    .text_color(cx.theme().foreground),
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_custom_status_modal(Some(window), cx);
                                            }))
                                            .into_any_element(),
                                    })
                                    .child(div().h(px(1.)).w_full().my_1().bg(cx.theme().border))
                                })
                                .children(statuses.into_iter().map(|(status, subtitle)| {
                                    let is_selected = current_status == status;
                                    let is_dnd = status == PresenceStatus::DoNotDisturb;
                                    let row_id = format!("account-status-{}", status.as_str());
                                    let dot_color = status_color(status.as_str());

                                    div()
                                        .id(row_id)
                                        .h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .px_3()
                                        .py_1p5()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .on_hover(cx.listener(move |this, hovered, _, cx| {
                                            if is_dnd && *hovered {
                                                if !this.account_menu.dnd_submenu_open {
                                                    this.account_menu.dnd_submenu_open = true;
                                                    cx.notify();
                                                }
                                            } else if !is_dnd
                                                && *hovered
                                                && this.account_menu.dnd_submenu_open
                                            {
                                                this.account_menu.dnd_submenu_open = false;
                                                cx.notify();
                                            }
                                        }))
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap_2p5()
                                                .min_w_0()
                                                .flex_1()
                                                .child(
                                                    div()
                                                        .size(rem(9.))
                                                        .rounded_full()
                                                        .bg(dot_color)
                                                        .flex_shrink_0(),
                                                )
                                                .child(
                                                    div()
                                                        .v_flex()
                                                        .min_w_0()
                                                        .child(
                                                            Label::new(status.label())
                                                                .text_sm()
                                                                .text_color(cx.theme().foreground),
                                                        )
                                                        .when_some(subtitle, |this, sub| {
                                                            this.child(
                                                                Label::new(sub)
                                                                    .text_xs()
                                                                    .text_color(
                                                                        cx.theme().muted_foreground,
                                                                    ),
                                                            )
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap_1()
                                                .when(is_selected, |this| {
                                                    this.child(icon(
                                                        AssetIconName::Check,
                                                        14.,
                                                        cx.theme().primary,
                                                        cx,
                                                    ))
                                                })
                                                .when(is_dnd, |this| {
                                                    this.child(icon(
                                                        AssetIconName::ChevronRight,
                                                        14.,
                                                        cx.theme().muted_foreground,
                                                        cx,
                                                    ))
                                                }),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if is_dnd {
                                                this.set_dnd_with_duration(
                                                    DndDuration::DontClear,
                                                    cx,
                                                );
                                            } else {
                                                this.set_own_presence_status(status, cx);
                                            }
                                        }))
                                }))
                                .when_some(app.account_menu.error.as_ref(), |this, err| {
                                    this.child(
                                        div().px_3().py_1().child(
                                            Label::new(err.clone())
                                                .text_xs()
                                                .text_color(cx.theme().danger),
                                        ),
                                    )
                                })
                                .child(div().h(px(1.)).w_full().my_1().bg(cx.theme().border))
                                .child(
                                    div()
                                        .id("account-menu-profile-btn")
                                        .h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2p5()
                                        .px_3()
                                        .py_1p5()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(icon(
                                            AssetIconName::User,
                                            14.,
                                            cx.theme().muted_foreground,
                                            cx,
                                        ))
                                        .child(
                                            Label::new("Profile")
                                                .text_sm()
                                                .text_color(cx.theme().foreground),
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_profile_modal(cx);
                                        })),
                                )
                                .child(div().h(px(1.)).w_full().my_1().bg(cx.theme().border))
                                .child(
                                    div()
                                        .id("account-menu-logout-btn")
                                        .h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2p5()
                                        .px_3()
                                        .py_1p5()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(icon(
                                            AssetIconName::LogOut,
                                            14.,
                                            cx.theme().muted_foreground,
                                            cx,
                                        ))
                                        .child(
                                            Label::new("Log out")
                                                .text_sm()
                                                .text_color(cx.theme().foreground),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sign_out(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
}

fn render_dnd_clear_after_submenu(cx: &mut Context<LoginApp>) -> AnyElement {
    let presets = [
        (DndDuration::DontClear, None),
        (DndDuration::ThirtyMinutes, None),
        (DndDuration::OneHour, None),
        (DndDuration::TwoHours, None),
        (DndDuration::Tomorrow, Some("9:00 AM")),
    ];

    div()
        .id("dnd-clear-after-submenu")
        .v_flex()
        .w(rem(210.))
        .py_1p5()
        .mt(rem(88.))
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
        .shadow_lg()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(
            div().px_3().py_1().child(
                Label::new("Clear after:")
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground),
            ),
        )
        .children(presets.into_iter().map(|(duration, hint)| {
            let row_id = SharedString::from(format!(
                "dnd-preset-{}",
                duration.label().to_ascii_lowercase().replace(' ', "-")
            ));
            div()
                .id(row_id)
                .h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px_3()
                .py_1p5()
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(
                    Label::new(duration.label())
                        .text_sm()
                        .text_color(cx.theme().foreground),
                )
                .when_some(hint, |this, text| {
                    this.child(
                        Label::new(text)
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_dnd_with_duration(duration, cx);
                }))
        }))
        .child(div().h(px(1.)).w_full().my_1().bg(cx.theme().border))
        .child(
            div()
                .id("dnd-preset-custom-datetime")
                .h_flex()
                .w_full()
                .items_center()
                .px_3()
                .py_1p5()
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(
                    Label::new("Choose date and time")
                        .text_sm()
                        .text_color(cx.theme().foreground),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_dnd_custom_time_modal(window, cx);
                })),
        )
        .into_any_element()
}

pub fn render_dnd_custom_time_modal(
    app: &LoginApp,
    modal: &DndCustomTimeModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_busy = app.account_menu.is_updating_status;
    div()
        .id("dnd-custom-time-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.account_menu.close_dnd_custom_modal();
                cx.notify();
            }),
        )
        .child(
            div()
                .id("dnd-custom-time-modal")
                .v_flex()
                .w(rem(380.))
                .p_5()
                .gap_3()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .shadow_xl()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    Label::new("Disable Notifications")
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .child(
                    Label::new("Choose when Do Not Disturb should clear (local time).")
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .gap_2p5()
                        .child(
                            div()
                                .v_flex()
                                .flex_1()
                                .gap_1()
                                .child(
                                    Label::new("Date (YYYY-MM-DD)")
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground),
                                )
                                .child(Input::new(&app.views().dnd_custom_date_input)),
                        )
                        .child(
                            div()
                                .v_flex()
                                .w(rem(120.))
                                .gap_1()
                                .child(
                                    Label::new("Time (HH:MM)")
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground),
                                )
                                .child(Input::new(&app.views().dnd_custom_time_input)),
                        ),
                )
                .when_some(modal.error.as_ref(), |this, err| {
                    this.child(
                        Label::new(err.clone())
                            .text_xs()
                            .text_color(cx.theme().danger),
                    )
                })
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .pt_1()
                        .child(
                            Button::new("dnd-custom-cancel")
                                .outline()
                                .disabled(is_busy)
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.account_menu.close_dnd_custom_modal();
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("dnd-custom-submit")
                                .primary()
                                .disabled(is_busy)
                                .label(if is_busy {
                                    "Saving..."
                                } else {
                                    "Disable Notifications"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_dnd_custom_time(cx);
                                })),
                        ),
                ),
        )
        .into_any_element()
}

pub fn render_ooo_reset_confirm_modal(
    app: &LoginApp,
    modal: &OooResetConfirmModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_busy = app.account_menu.is_updating_status;
    let body = format!(
        "Your status is currently set to Out of Office. Would you like to disable Automatic Replies and switch to {}?",
        modal.target_status.label()
    );

    div()
        .id("ooo-reset-confirm-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.account_menu.cancel_ooo_reset();
                cx.notify();
            }),
        )
        .child(
            div()
                .id("ooo-reset-confirm-modal")
                .v_flex()
                .w(rem(400.))
                .p_5()
                .gap_3()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .shadow_xl()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    Label::new("Disable Automatic Replies?")
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .child(
                    Label::new(body)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .id("ooo-reset-dont-ask-again")
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .py_1()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.account_menu.toggle_ooo_dont_ask_again();
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(rem(16.))
                                .rounded(rem(4.))
                                .border_1()
                                .border_color(if modal.dont_ask_again {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .when(modal.dont_ask_again, |this| {
                                    this.bg(cx.theme().primary).child(icon(
                                        AssetIconName::Check,
                                        11.,
                                        cx.theme().primary_foreground,
                                        cx,
                                    ))
                                }),
                        )
                        .child(
                            Label::new("Do not ask me again")
                                .text_sm()
                                .text_color(cx.theme().foreground),
                        ),
                )
                .when_some(modal.error.as_ref(), |this, err| {
                    this.child(
                        Label::new(err.clone())
                            .text_xs()
                            .text_color(cx.theme().danger),
                    )
                })
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .pt_1()
                        .child(
                            Button::new("ooo-reset-cancel")
                                .outline()
                                .disabled(is_busy)
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.account_menu.cancel_ooo_reset();
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("ooo-reset-confirm")
                                .primary()
                                .disabled(is_busy)
                                .label(if is_busy { "Updating..." } else { "Confirm" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_ooo_reset_modal(cx);
                                })),
                        ),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{AccountMenuState, PresenceStatus};
    use std::collections::HashMap;

    #[test]
    fn presence_status_parsing_and_labels() {
        assert_eq!(
            PresenceStatus::from_str_or_offline(Some("online")),
            PresenceStatus::Online
        );
        assert_eq!(
            PresenceStatus::from_str_or_offline(Some("AWAY")),
            PresenceStatus::Away
        );
        assert_eq!(
            PresenceStatus::from_str_or_offline(Some("dnd")),
            PresenceStatus::DoNotDisturb
        );
        assert_eq!(
            PresenceStatus::from_str_or_offline(Some("offline")),
            PresenceStatus::Offline
        );
        assert_eq!(
            PresenceStatus::from_str_or_offline(Some("ooo")),
            PresenceStatus::OutOfOffice
        );
        assert_eq!(
            PresenceStatus::from_str_or_offline(None),
            PresenceStatus::Offline
        );
        assert_eq!(
            PresenceStatus::from_str_or_offline(Some("unknown")),
            PresenceStatus::Offline
        );

        assert_eq!(PresenceStatus::Online.as_str(), "online");
        assert_eq!(PresenceStatus::Away.as_str(), "away");
        assert_eq!(PresenceStatus::DoNotDisturb.as_str(), "dnd");
        assert_eq!(PresenceStatus::Offline.as_str(), "offline");
        assert_eq!(PresenceStatus::OutOfOffice.as_str(), "ooo");

        assert_eq!(PresenceStatus::Online.label(), "Online");
        assert_eq!(PresenceStatus::Away.label(), "Away");
        assert_eq!(PresenceStatus::DoNotDisturb.label(), "Do Not Disturb");
        assert_eq!(PresenceStatus::Offline.label(), "Offline");
        assert_eq!(PresenceStatus::OutOfOffice.label(), "Out of Office");
    }

    #[test]
    fn account_menu_state_open_close_toggle_transitions() {
        let mut state = AccountMenuState::default();
        assert!(!state.is_open);

        state.open();
        assert!(state.is_open);

        state.close();
        assert!(!state.is_open);

        state.toggle();
        assert!(state.is_open);

        state.toggle();
        assert!(!state.is_open);
    }

    #[test]
    fn optimistic_status_update_applies_immediately_and_commits_on_success() {
        let mut state = AccountMenuState::default();
        state.open();
        let mut own_status = Some("online".to_string());
        let mut statuses = HashMap::from([("u-1".to_string(), "online".to_string())]);

        let started = state.begin_status_update(
            "u-1",
            PresenceStatus::DoNotDisturb,
            &mut own_status,
            Some(&mut statuses),
        );
        assert!(started);
        assert!(state.is_updating_status);
        assert!(!state.is_open);
        assert_eq!(own_status.as_deref(), Some("dnd"));
        assert_eq!(statuses.get("u-1").map(String::as_str), Some("dnd"));

        state.finish_status_update_ok("u-1", "dnd", &mut own_status, Some(&mut statuses));
        assert!(!state.is_updating_status);
        assert!(state.error.is_none());
        assert_eq!(own_status.as_deref(), Some("dnd"));
        assert_eq!(statuses.get("u-1").map(String::as_str), Some("dnd"));
    }

    #[test]
    fn optimistic_status_update_rolls_back_own_and_sidebar_status_on_error() {
        let mut state = AccountMenuState::default();
        state.open();
        let mut own_status = Some("away".to_string());
        let mut statuses = HashMap::from([("u-1".to_string(), "away".to_string())]);

        assert!(state.begin_status_update(
            "u-1",
            PresenceStatus::Offline,
            &mut own_status,
            Some(&mut statuses),
        ));
        assert_eq!(own_status.as_deref(), Some("offline"));
        assert_eq!(statuses.get("u-1").map(String::as_str), Some("offline"));

        state.finish_status_update_err(
            "u-1",
            "Network error".to_string(),
            &mut own_status,
            Some(&mut statuses),
        );
        assert!(!state.is_updating_status);
        assert_eq!(state.error.as_deref(), Some("Network error"));
        assert_eq!(own_status.as_deref(), Some("away"));
        assert_eq!(statuses.get("u-1").map(String::as_str), Some("away"));
    }

    #[test]
    fn status_update_ignores_duplicate_request_while_in_flight() {
        let mut state = AccountMenuState::default();
        let mut own_status = Some("online".to_string());
        let mut statuses = HashMap::from([("u-1".to_string(), "online".to_string())]);

        assert!(state.begin_status_update(
            "u-1",
            PresenceStatus::Away,
            &mut own_status,
            Some(&mut statuses),
        ));
        assert!(!state.begin_status_update(
            "u-1",
            PresenceStatus::Offline,
            &mut own_status,
            Some(&mut statuses),
        ));
        assert_eq!(own_status.as_deref(), Some("away"));
    }

    #[test]
    fn compute_dnd_end_time_handles_presets_and_tomorrow_nine_am_local() {
        let ny_tz = jiff::tz::TimeZone::get("America/New_York").unwrap();
        // 2026-12-16 14:30:00 America/New_York (EST, UTC-5) -> 19:30:00 UTC
        let now_secs = jiff::civil::date(2026, 12, 16)
            .at(14, 30, 0, 0)
            .to_zoned_datetime(ny_tz.clone())
            .unwrap()
            .timestamp()
            .as_second();

        assert_eq!(
            super::compute_dnd_end_time(super::DndDuration::DontClear, now_secs, &ny_tz),
            0
        );
        assert_eq!(
            super::compute_dnd_end_time(super::DndDuration::ThirtyMinutes, now_secs, &ny_tz),
            now_secs + 1800
        );
        assert_eq!(
            super::compute_dnd_end_time(super::DndDuration::OneHour, now_secs, &ny_tz),
            now_secs + 3600
        );
        assert_eq!(
            super::compute_dnd_end_time(super::DndDuration::TwoHours, now_secs, &ny_tz),
            now_secs + 7200
        );

        let expected_tomorrow = jiff::civil::date(2026, 12, 17)
            .at(9, 0, 0, 0)
            .to_zoned_datetime(ny_tz.clone())
            .unwrap()
            .timestamp()
            .as_second();
        assert_eq!(
            super::compute_dnd_end_time(super::DndDuration::Tomorrow, now_secs, &ny_tz),
            expected_tomorrow
        );
    }

    #[test]
    fn custom_dnd_datetime_validation_accepts_future_and_rejects_past_or_invalid() {
        let utc = jiff::tz::TimeZone::UTC;
        let now_secs = jiff::civil::date(2026, 12, 16)
            .at(14, 30, 0, 0)
            .to_zoned_datetime(utc.clone())
            .unwrap()
            .timestamp()
            .as_second();

        // Future time on same day -> Ok
        let valid =
            super::parse_and_validate_custom_dnd_datetime("2026-12-16", "15:00", now_secs, &utc)
                .unwrap();
        assert_eq!(valid, now_secs + 1800);

        // Exact current time -> Err (must be strictly in the future)
        assert!(
            super::parse_and_validate_custom_dnd_datetime("2026-12-16", "14:30", now_secs, &utc)
                .is_err()
        );

        // Past time -> Err
        assert!(
            super::parse_and_validate_custom_dnd_datetime("2026-12-16", "14:29", now_secs, &utc)
                .is_err()
        );

        // Invalid date or time format -> Err
        assert!(
            super::parse_and_validate_custom_dnd_datetime("12/16/2026", "15:00", now_secs, &utc)
                .is_err()
        );
        assert!(
            super::parse_and_validate_custom_dnd_datetime("2026-12-16", "25:00", now_secs, &utc)
                .is_err()
        );
    }

    #[test]
    fn format_dnd_until_label_formats_indefinitely_today_tomorrow_and_future() {
        let utc = jiff::tz::TimeZone::UTC;
        let now_secs = jiff::civil::date(2026, 12, 16)
            .at(14, 0, 0, 0)
            .to_zoned_datetime(utc.clone())
            .unwrap()
            .timestamp()
            .as_second();

        assert_eq!(
            super::format_dnd_until_label(0, now_secs, &utc),
            "Until indefinitely"
        );
        assert_eq!(
            super::format_dnd_until_label(now_secs + 1800, now_secs, &utc),
            "Until 14:30"
        );
        let tomorrow_nine = jiff::civil::date(2026, 12, 17)
            .at(9, 0, 0, 0)
            .to_zoned_datetime(utc.clone())
            .unwrap()
            .timestamp()
            .as_second();
        assert_eq!(
            super::format_dnd_until_label(tomorrow_nine, now_secs, &utc),
            "Until tomorrow 09:00"
        );
        let later = jiff::civil::date(2026, 12, 20)
            .at(10, 15, 0, 0)
            .to_zoned_datetime(utc.clone())
            .unwrap()
            .timestamp()
            .as_second();
        assert_eq!(
            super::format_dnd_until_label(later, now_secs, &utc),
            "Until 2026-12-20 10:15"
        );
    }

    #[test]
    fn ooo_reset_confirmation_prompts_unless_auto_reset_preference_is_saved() {
        let mut state = AccountMenuState::default();
        state.open();

        // Non-OOO status applies directly without opening confirmation modal.
        let direct = state.request_status_change(
            PresenceStatus::Online,
            PresenceStatus::DoNotDisturb,
            Some(1800),
            false,
        );
        assert_eq!(
            direct,
            super::StatusChangeAction::Apply {
                status: PresenceStatus::DoNotDisturb,
                dnd_end_time: Some(1800),
                disable_auto_responder: false,
            }
        );
        assert!(state.ooo_reset_modal.is_none());

        // Switching out of OOO without saved preference opens confirmation modal.
        state.open();
        let prompt = state.request_status_change(
            PresenceStatus::OutOfOffice,
            PresenceStatus::Away,
            None,
            false,
        );
        assert_eq!(prompt, super::StatusChangeAction::PromptOooReset);
        assert!(!state.is_open);
        let modal = state.ooo_reset_modal.as_ref().unwrap();
        assert_eq!(modal.target_status, PresenceStatus::Away);
        assert_eq!(modal.target_dnd_end_time, None);
        assert!(!modal.dont_ask_again);

        state.toggle_ooo_dont_ask_again();
        assert_eq!(
            state.confirm_ooo_reset(),
            Some((PresenceStatus::Away, None, true))
        );

        // Canceling dismisses modal.
        state.cancel_ooo_reset();
        assert!(state.ooo_reset_modal.is_none());

        // Switching out of OOO WITH saved preference bypasses modal and disables auto responder.
        let bypassed = state.request_status_change(
            PresenceStatus::OutOfOffice,
            PresenceStatus::Online,
            None,
            true,
        );
        assert_eq!(
            bypassed,
            super::StatusChangeAction::Apply {
                status: PresenceStatus::Online,
                dnd_end_time: None,
                disable_auto_responder: true,
            }
        );
        assert!(state.ooo_reset_modal.is_none());
    }
}
