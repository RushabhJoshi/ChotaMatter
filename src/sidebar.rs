use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, input::Input, label::Label,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::LoginApp;
use crate::icons::{icon, render_avatar_image};
use crate::mattermost::{
    LoginSuccess, SidebarChannelItem, SidebarChannelKind, SidebarSection,
    build_sidebar_sections_with_display,
};

// Official Mattermost Denim theme colors
const TEAM_RAIL_BG: u32 = 0x162545;
const SIDEBAR_BG: u32 = 0x1e325c;
const SIDEBAR_HEADER_BG: u32 = 0x192a4d;
const SIDEBAR_HOVER_BG: u32 = 0x28427b;
const SIDEBAR_ACTIVE_BG: u32 = 0xffffff29;
const SIDEBAR_ACTIVE_BORDER: u32 = 0x5d89ea;
const SIDEBAR_TEXT: u32 = 0xffffffb8;
const SIDEBAR_TEXT_BRIGHT: u32 = 0xffffff;
const SIDEBAR_TEXT_MUTED: u32 = 0xffffff66;
const SIDEBAR_DIVIDER: u32 = 0xffffff18;

const STATUS_ONLINE: u32 = 0x3db887;
const STATUS_AWAY: u32 = 0xffbc1f;
const STATUS_DND: u32 = 0xd24b4e;
const STATUS_OFFLINE: u32 = 0x8b95a5;

const MENTION_BG: u32 = 0xffffff;
const MENTION_FG: u32 = 0x1e325c;
const URGENT_BG: u32 = 0xd24b4e;
pub(crate) const GOLD_STAR: u32 = 0xffbc1f;

pub(crate) fn status_color(status: &str) -> Rgba {
    match status {
        "online" => rgb(STATUS_ONLINE),
        "away" => rgb(STATUS_AWAY),
        "dnd" => rgb(STATUS_DND),
        _ => rgb(STATUS_OFFLINE),
    }
}

fn empty_section_placeholder(category_type: &str, filter_active: bool) -> &'static str {
    if filter_active {
        return "No matching channels";
    }
    match category_type {
        "favorites" => "No favorite channels",
        "direct_messages" => "No direct messages",
        _ => "No channels",
    }
}

fn render_channel_icon(
    kind: &SidebarChannelKind,
    avatar: Option<Arc<gpui_kit::Image>>,
    color: Hsla,
    cx: &App,
) -> AnyElement {
    match kind {
        SidebarChannelKind::Public => icon(AssetIconName::Globe, 15., color, cx),
        SidebarChannelKind::Private => icon(AssetIconName::Lock, 15., color, cx),
        SidebarChannelKind::Direct {
            status, initials, ..
        } => {
            let dot_color = status_color(status);
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .size(px(20.))
                .rounded_full()
                .bg(rgba(0xffffff22))
                .flex_shrink_0()
                .child(match avatar {
                    Some(image) => render_avatar_image(image),
                    None => Label::new(initials.clone())
                        .text_xs()
                        .font_semibold()
                        .text_color(rgb(SIDEBAR_TEXT_BRIGHT))
                        .into_any_element(),
                })
                .child(
                    div()
                        .absolute()
                        .right(px(-1.))
                        .bottom(px(-1.))
                        .size(px(7.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(SIDEBAR_BG))
                        .bg(dot_color),
                )
                .into_any_element()
        }
        SidebarChannelKind::Group { member_count } => div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(18.))
            .rounded(px(4.))
            .bg(rgba(0xffffff22))
            .flex_shrink_0()
            .child(
                Label::new(member_count.to_string())
                    .text_xs()
                    .font_semibold()
                    .text_color(rgb(SIDEBAR_TEXT_BRIGHT)),
            )
            .into_any_element(),
    }
}

fn render_team_rail(app: &LoginApp, cx: &mut Context<LoginApp>) -> impl IntoElement {
    div()
        .v_flex()
        .w(px(56.))
        .h_full()
        .flex_shrink_0()
        .bg(rgb(TEAM_RAIL_BG))
        .border_r_1()
        .border_color(rgba(SIDEBAR_DIVIDER))
        .py_3()
        .gap_2p5()
        .items_center()
        .children(app.teams.iter().map(|team| {
            let is_active = app.active_team_id.as_deref() == Some(team.id.as_str());
            let team_id = team.id.clone();
            let monogram = team.monogram();

            div()
                .id(SharedString::from(format!("team-rail-{}", team.id)))
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .size(px(36.))
                .rounded(px(8.))
                .cursor_pointer()
                .bg(if is_active {
                    rgba(0xffffff2e)
                } else {
                    rgba(0xffffff12)
                })
                .border_1()
                .border_color(if is_active {
                    rgb(SIDEBAR_ACTIVE_BORDER)
                } else {
                    rgba(0xffffff00)
                })
                .hover(|s| s.bg(rgb(SIDEBAR_HOVER_BG)))
                .when(is_active, |this| {
                    this.child(
                        div()
                            .absolute()
                            .left(px(-10.))
                            .w(px(4.))
                            .h(px(20.))
                            .rounded_r(px(3.))
                            .bg(rgb(SIDEBAR_TEXT_BRIGHT)),
                    )
                })
                .child(
                    Label::new(monogram)
                        .text_sm()
                        .font_bold()
                        .text_color(rgb(SIDEBAR_TEXT_BRIGHT)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch_team(team_id.clone(), cx);
                }))
        }))
}

fn render_sidebar_header(
    app: &LoginApp,
    session: &LoginSuccess,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let team_name = app
        .active_team_id
        .as_deref()
        .and_then(|id| app.teams.iter().find(|t| t.id == id))
        .map(|t| t.label().to_string())
        .unwrap_or_else(|| "Mattermost".to_string());

    let host_label = session
        .server_url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .to_string();

    div()
        .h_flex()
        .w_full()
        .px_3p5()
        .py_3()
        .items_center()
        .justify_between()
        .gap_2()
        .bg(rgb(SIDEBAR_HEADER_BG))
        .border_b_1()
        .border_color(rgba(SIDEBAR_DIVIDER))
        .child(
            div()
                .v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new(team_name)
                        .text_base()
                        .font_bold()
                        .text_color(rgb(SIDEBAR_TEXT_BRIGHT)),
                )
                .child(
                    Label::new(host_label)
                        .text_xs()
                        .text_color(rgba(SIDEBAR_TEXT_MUTED)),
                ),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .id("sidebar-refresh-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(SIDEBAR_HOVER_BG)))
                        .child(icon(AssetIconName::RefreshCw, 14., rgba(SIDEBAR_TEXT), cx))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_sidebar(cx);
                        })),
                )
                .child(
                    div()
                        .id("sidebar-header-signout-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(SIDEBAR_HOVER_BG)))
                        .child(icon(AssetIconName::LogOut, 14., rgba(SIDEBAR_TEXT), cx))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.sign_out(window, cx);
                        })),
                ),
        )
}

fn render_sidebar_filters(app: &LoginApp, cx: &mut Context<LoginApp>) -> impl IntoElement {
    let unread_only = app.unread_only;

    div()
        .v_flex()
        .w_full()
        .px_2p5()
        .py_2()
        .gap_2()
        .border_b_1()
        .border_color(rgba(SIDEBAR_DIVIDER))
        .child(
            div()
                .h_flex()
                .w_full()
                .items_center()
                .gap_1p5()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&app.filter_input)
                            .small()
                            .prefix(icon(
                                AssetIconName::Search,
                                13.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .when(!app.filter_query.is_empty(), |input| {
                                let clear_color = cx.theme().muted_foreground;
                                input.suffix(
                                    div()
                                        .id("sidebar-filter-clear")
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(18.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(icon(AssetIconName::X, 12., clear_color, cx))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.clear_filter(window, cx);
                                        })),
                                )
                            }),
                    ),
                )
                .child(
                    div()
                        .id("sidebar-unreads-toggle")
                        .h_flex()
                        .items_center()
                        .justify_center()
                        .h(px(28.))
                        .px_2()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .border_1()
                        .border_color(if unread_only {
                            rgb(SIDEBAR_ACTIVE_BORDER)
                        } else {
                            rgba(0xffffff22)
                        })
                        .bg(if unread_only {
                            rgba(SIDEBAR_ACTIVE_BG)
                        } else {
                            rgba(0xffffff0a)
                        })
                        .hover(|s| s.bg(rgb(SIDEBAR_HOVER_BG)))
                        .child(Label::new("Unreads").text_xs().font_medium().text_color(
                            if unread_only {
                                rgb(SIDEBAR_TEXT_BRIGHT)
                            } else {
                                rgba(SIDEBAR_TEXT)
                            },
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.unread_only = !this.unread_only;
                            cx.notify();
                        })),
                ),
        )
}

fn render_channel_row(
    app: &LoginApp,
    item: &SidebarChannelItem,
    is_selected: bool,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let channel_id = item.channel.id.clone();
    let text_color: Hsla = if is_selected || item.is_unread {
        rgb(SIDEBAR_TEXT_BRIGHT).into()
    } else if item.is_muted {
        rgba(SIDEBAR_TEXT_MUTED).into()
    } else {
        rgba(SIDEBAR_TEXT).into()
    };

    let icon_color: Hsla = if is_selected || item.is_unread {
        rgb(SIDEBAR_TEXT_BRIGHT).into()
    } else if item.is_muted {
        rgba(SIDEBAR_TEXT_MUTED).into()
    } else {
        rgba(SIDEBAR_TEXT).into()
    };

    div()
        .id(SharedString::from(format!(
            "sidebar-ch-{}",
            item.channel.id
        )))
        .relative()
        .h_flex()
        .h(px(30.))
        .mx_1p5()
        .px_2()
        .gap_2()
        .items_center()
        .rounded(px(5.))
        .cursor_pointer()
        .when(is_selected, |this| {
            this.bg(rgba(SIDEBAR_ACTIVE_BG)).child(
                div()
                    .absolute()
                    .left(px(-6.))
                    .w(px(3.))
                    .h(px(18.))
                    .rounded_r(px(2.))
                    .bg(rgb(SIDEBAR_ACTIVE_BORDER)),
            )
        })
        .when(!is_selected, |this| {
            this.hover(|s| s.bg(rgb(SIDEBAR_HOVER_BG)))
        })
        .child(render_channel_icon(
            &item.kind,
            match &item.kind {
                SidebarChannelKind::Direct { teammate_id, .. } => app.avatar_image(teammate_id),
                _ => None,
            },
            icon_color,
            cx,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_sm()
                .text_color(text_color)
                .when(item.is_unread || is_selected, |this| this.font_semibold())
                .child(item.display_name.clone()),
        )
        .when(item.mentions > 0, |this| {
            this.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(px(18.))
                    .h(px(16.))
                    .px_1()
                    .rounded_full()
                    .bg(if item.has_urgent {
                        rgb(URGENT_BG)
                    } else {
                        rgb(MENTION_BG)
                    })
                    .child(
                        Label::new(item.mentions.to_string())
                            .text_xs()
                            .font_bold()
                            .text_color(if item.has_urgent {
                                rgb(SIDEBAR_TEXT_BRIGHT)
                            } else {
                                rgb(MENTION_FG)
                            }),
                    ),
            )
        })
        .when(item.mentions == 0 && item.is_muted, |this| {
            this.child(icon(
                AssetIconName::BellOff,
                12.,
                rgba(SIDEBAR_TEXT_MUTED),
                cx,
            ))
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select_channel(channel_id.clone(), cx);
        }))
}

fn render_section(
    app: &LoginApp,
    section: &SidebarSection,
    selected_channel_id: Option<&str>,
    filter_active: bool,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let category_id = section.category_id.clone();
    let total_count = section.items.len();

    let visible_items: Vec<&SidebarChannelItem> = if section.collapsed && !filter_active {
        section
            .items
            .iter()
            .filter(|item| item.is_unread || selected_channel_id == Some(item.channel.id.as_str()))
            .collect()
    } else {
        section.items.iter().collect()
    };

    let mut channel_rows: Vec<AnyElement> = Vec::with_capacity(visible_items.len());
    for item in &visible_items {
        let is_selected = selected_channel_id == Some(item.channel.id.as_str());
        channel_rows.push(render_channel_row(app, item, is_selected, cx).into_any_element());
    }

    div()
        .v_flex()
        .w_full()
        .mb_2()
        .child(
            div()
                .id(SharedString::from(format!(
                    "cat-hdr-{}",
                    section.category_id
                )))
                .h_flex()
                .h(px(28.))
                .px_2p5()
                .gap_1p5()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xffffff0d)))
                .child(
                    div()
                        .h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .child(icon(
                            if section.collapsed && !filter_active {
                                AssetIconName::ChevronRight
                            } else {
                                AssetIconName::ChevronDown
                            },
                            13.,
                            rgba(SIDEBAR_TEXT_MUTED),
                            cx,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_xs()
                                .font_bold()
                                .text_color(rgba(SIDEBAR_TEXT))
                                .child(section.title.to_uppercase()),
                        )
                        .when(section.muted, |this| {
                            this.child(icon(
                                AssetIconName::BellOff,
                                11.,
                                rgba(SIDEBAR_TEXT_MUTED),
                                cx,
                            ))
                        }),
                )
                .when(
                    section.collapsed && total_count > 0 && !filter_active,
                    |this| {
                        this.child(
                            Label::new(total_count.to_string())
                                .text_xs()
                                .text_color(rgba(SIDEBAR_TEXT_MUTED)),
                        )
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_category_collapsed(category_id.clone(), cx);
                })),
        )
        .child(
            div()
                .v_flex()
                .w_full()
                .gap_0p5()
                .when(visible_items.is_empty() && !section.collapsed, |this| {
                    this.child(
                        div().px_4().py_1().child(
                            Label::new(empty_section_placeholder(
                                &section.category_type,
                                filter_active,
                            ))
                            .text_xs()
                            .text_color(rgba(SIDEBAR_TEXT_MUTED)),
                        ),
                    )
                })
                .children(channel_rows),
        )
}

fn render_sidebar_footer(
    app: &LoginApp,
    session: &LoginSuccess,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let status = app
        .sidebar_data
        .as_ref()
        .and_then(|d| d.statuses_by_user_id.get(&session.user.id))
        .map(String::as_str)
        .unwrap_or("online");

    div()
        .h_flex()
        .w_full()
        .px_3()
        .py_2p5()
        .items_center()
        .justify_between()
        .gap_2()
        .bg(rgb(SIDEBAR_HEADER_BG))
        .border_t_1()
        .border_color(rgba(SIDEBAR_DIVIDER))
        .child(
            div()
                .h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .rounded_full()
                        .bg(rgba(0xffffff24))
                        .flex_shrink_0()
                        .child(match app.avatar_image(&session.user.id) {
                            Some(image) => render_avatar_image(image),
                            None => Label::new(session.user.initials())
                                .text_xs()
                                .font_bold()
                                .text_color(rgb(SIDEBAR_TEXT_BRIGHT))
                                .into_any_element(),
                        })
                        .child(
                            div()
                                .absolute()
                                .right(px(-1.))
                                .bottom(px(-1.))
                                .size(px(8.))
                                .rounded_full()
                                .border_1()
                                .border_color(rgb(SIDEBAR_HEADER_BG))
                                .bg(status_color(status)),
                        ),
                )
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new(session.user.display_name())
                                .text_sm()
                                .font_semibold()
                                .text_color(rgb(SIDEBAR_TEXT_BRIGHT)),
                        )
                        .child(
                            Label::new(format!("@{}", session.user.username))
                                .text_xs()
                                .text_color(rgba(SIDEBAR_TEXT_MUTED)),
                        ),
                ),
        )
        .child(
            div()
                .id("sidebar-footer-signout")
                .px_2()
                .py_1()
                .rounded(px(5.))
                .cursor_pointer()
                .bg(rgba(0xffffff14))
                .hover(|s| s.bg(rgb(SIDEBAR_HOVER_BG)))
                .child(
                    Label::new("Sign Out")
                        .text_xs()
                        .font_medium()
                        .text_color(rgb(SIDEBAR_TEXT_BRIGHT)),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.sign_out(window, cx);
                })),
        )
}

fn render_sidebar(
    app: &LoginApp,
    session: &LoginSuccess,
    sections: &[SidebarSection],
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let filter_active = !app.filter_query.trim().is_empty() || app.unread_only;
    let mut section_elements: Vec<AnyElement> = Vec::with_capacity(sections.len());
    if app.sidebar_data.is_some() {
        for section in sections {
            section_elements.push(
                render_section(
                    app,
                    section,
                    app.selected_channel_id.as_deref(),
                    filter_active,
                    cx,
                )
                .into_any_element(),
            );
        }
    }

    div()
        .v_flex()
        .w(px(264.))
        .h_full()
        .flex_shrink_0()
        .bg(rgb(SIDEBAR_BG))
        .child(render_sidebar_header(app, session, cx))
        .child(render_sidebar_filters(app, cx))
        .child(
            div()
                .id("sidebar-categories-scroll")
                .v_flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .py_2()
                .when(app.sidebar_loading && app.sidebar_data.is_none(), |this| {
                    this.child(
                        div()
                            .v_flex()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .py_8()
                            .gap_2()
                            .child(icon(
                                AssetIconName::LoaderCircle,
                                18.,
                                rgb(SIDEBAR_TEXT_BRIGHT),
                                cx,
                            ))
                            .child(
                                Label::new("Loading channels...")
                                    .text_sm()
                                    .text_color(rgba(SIDEBAR_TEXT)),
                            ),
                    )
                })
                .when_some(app.sidebar_error.as_ref(), |this, err| {
                    this.child(
                        div()
                            .v_flex()
                            .m_3()
                            .p_3()
                            .gap_2()
                            .rounded(px(6.))
                            .bg(rgba(0xd24b4e29))
                            .border_1()
                            .border_color(rgb(URGENT_BG))
                            .child(
                                Label::new(err.clone())
                                    .text_xs()
                                    .text_color(rgb(SIDEBAR_TEXT_BRIGHT)),
                            )
                            .child(
                                Button::new("retry-sidebar")
                                    .xsmall()
                                    .label("Retry")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_sidebar(cx);
                                    })),
                            ),
                    )
                })
                .children(section_elements),
        )
        .child(render_sidebar_footer(app, session, cx))
}

pub fn render_workspace(
    app: &LoginApp,
    session: &LoginSuccess,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let display = app.display_settings();
    let sections = app
        .sidebar_data
        .as_ref()
        .map(|data| {
            build_sidebar_sections_with_display(
                data,
                &session.user,
                app.selected_channel_id.as_deref(),
                &app.filter_query,
                app.unread_only,
                display.collapsed_reply_threads,
                display.teammate_name_display.as_str(),
            )
        })
        .unwrap_or_default();

    let selected_item = app.selected_channel_id.as_deref().and_then(|sel_id| {
        sections
            .iter()
            .flat_map(|s| s.items.iter())
            .find(|item| item.channel.id == sel_id)
            .cloned()
    });

    div()
        .h_flex()
        .flex_1()
        .min_h_0()
        .w_full()
        .when(app.teams.len() > 1, |this| {
            this.child(render_team_rail(app, cx))
        })
        .child(render_sidebar(app, session, &sections, cx))
        .child(crate::chat::render_chat_session(
            app,
            session,
            selected_item.as_ref(),
            cx,
        ))
}
