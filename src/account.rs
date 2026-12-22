use std::collections::HashMap;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, TITLE_BAR_HEIGHT, label::Label};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use crate::LoginApp;
use crate::chat::{emoji_display, render_emoji_glyph};
use crate::custom_status::{DEFAULT_CUSTOM_STATUS_EMOJI, format_expiry_summary};
use crate::icons::{icon, render_avatar_image};
use crate::mattermost::LoginSuccess;
use crate::sidebar::status_color;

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

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingStatusRollback {
    previous_own_status: Option<String>,
    previous_sidebar_status: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AccountMenuState {
    pub is_open: bool,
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
    }

    pub fn toggle(&mut self) {
        self.is_open = !self.is_open;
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
        .size(px(size_px))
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
                .size(px(badge_px))
                .rounded_full()
                .border_1()
                .border_color(cx.theme().background)
                .bg(dot_color),
        )
        .into_any_element()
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
            let emoji_name = if cs.emoji.trim().is_empty() {
                DEFAULT_CUSTOM_STATUS_EMOJI
            } else {
                cs.emoji.trim()
            };
            let is_custom = app
                .custom_emojis
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(emoji_name));
            let glyph = if is_custom {
                format!(":{emoji_name}:")
            } else {
                emoji_display(emoji_name)
            };
            this.child(
                div()
                    .id("topnav-custom-status-btn")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(26.))
                    .rounded(px(6.))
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
                .p(px(2.))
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
        (
            PresenceStatus::DoNotDisturb,
            Some("Disables all notifications"),
        ),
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
                .items_end()
                .pt(TITLE_BAR_HEIGHT + px(42.))
                .pr_3()
                .child(
                    div()
                        .id("account-menu-popover")
                        .v_flex()
                        .w(px(264.))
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
                                .h_flex()
                                .w_full()
                                .items_center()
                                .gap_2p5()
                                .px_3()
                                .py_2()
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
                        .when(custom_status_enabled, |this| {
                            this.child(match active_custom_status {
                                Some(cs) => {
                                    let emoji_name = if cs.emoji.trim().is_empty() {
                                        DEFAULT_CUSTOM_STATUS_EMOJI
                                    } else {
                                        cs.emoji.trim()
                                    };
                                    let is_custom = app
                                        .custom_emojis
                                        .iter()
                                        .any(|e| e.name.eq_ignore_ascii_case(emoji_name));
                                    let glyph = if is_custom {
                                        format!(":{emoji_name}:")
                                    } else {
                                        emoji_display(emoji_name)
                                    };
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
                                                                .text_color(cx.theme().foreground)
                                                                .truncate(),
                                                        )
                                                        .when_some(expiry_label, |col, exp| {
                                                            col.child(
                                                                Label::new(exp)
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
                                                .id("account-menu-clear-custom-status-btn")
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .size(px(22.))
                                                .rounded(px(4.))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(cx.theme().accent))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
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
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap_2p5()
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            div()
                                                .size(px(9.))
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
                                                        Label::new(sub).text_xs().text_color(
                                                            cx.theme().muted_foreground,
                                                        ),
                                                    )
                                                }),
                                        ),
                                )
                                .when(is_selected, |this| {
                                    this.child(icon(
                                        AssetIconName::Check,
                                        14.,
                                        cx.theme().primary,
                                        cx,
                                    ))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_own_presence_status(status, cx);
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
        )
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
}
