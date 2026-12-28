use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, TITLE_BAR_HEIGHT,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    label::Label,
    menu::{ContextMenuExt as _, PopupMenuItem},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, DragMoveEvent, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use crate::LoginApp;
use crate::icons::icon;
use crate::mattermost::TlsFailureKind;
use crate::zoom::rem;

use super::config::ServerConfigEntry;
use super::runtime::{
    ActiveSessionContext, ConnectionErrorViewState, ConnectionRetryBannerState,
    IncompatibleErrorViewState, LoadingScreenViewState, RuntimeEffects, RuntimeError,
    ServerConfirmAction, ServerId, ServerRowBadge, ServerRuntime,
};
use super::tabs::{ViewId, clamp_tab_drag_x};
use super::validation::{
    ServerRemoteInfo, UrlValidationResult, derive_server_name_from_url, is_safe_browser_url,
    normalize_server_url,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalServerShortcut {
    ToggleSwitcher,
    SwitchToNumber(usize),
}

pub fn parse_shortcut_digit(key: &str) -> Option<usize> {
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

pub fn parse_global_server_shortcut(
    key: &str,
    control: bool,
    shift: bool,
    alt: bool,
    platform: bool,
    is_macos: bool,
) -> Option<GlobalServerShortcut> {
    let modifiers_match = if is_macos {
        platform && control && !alt && !shift
    } else {
        control && shift && !alt && !platform
    };
    if !modifiers_match {
        return None;
    }
    if key.eq_ignore_ascii_case("s") {
        return Some(GlobalServerShortcut::ToggleSwitcher);
    }
    parse_shortcut_digit(key).map(GlobalServerShortcut::SwitchToNumber)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerSwitcherKeyAction {
    Ignored,
    Handled,
    SwitchToServer(ServerId),
}

#[derive(Debug, Clone, Default)]
pub struct ServerSwitcherState {
    pub is_open: bool,
    pub selected_index: Option<usize>,
}

impl ServerSwitcherState {
    #[cfg(test)]
    pub fn toggle(&mut self) {
        if self.is_open {
            self.close();
        } else {
            self.is_open = true;
        }
    }

    pub fn toggle_with_active(&mut self, active_index: Option<usize>, server_count: usize) {
        if self.is_open {
            self.close();
        } else {
            self.is_open = true;
            self.selected_index = if server_count == 0 {
                None
            } else {
                Some(active_index.unwrap_or(0).min(server_count - 1))
            };
        }
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.selected_index = None;
    }

    pub fn handle_key_down(
        &mut self,
        key: &str,
        has_modifiers: bool,
        runtime: &ServerRuntime,
    ) -> ServerSwitcherKeyAction {
        if !self.is_open {
            return ServerSwitcherKeyAction::Ignored;
        }
        if key == "escape" {
            self.close();
            return ServerSwitcherKeyAction::Handled;
        }
        if has_modifiers {
            return ServerSwitcherKeyAction::Ignored;
        }
        let count = runtime.len();
        match key {
            "down" => {
                if count > 0 {
                    let next = match self.selected_index {
                        Some(idx) => (idx + 1).min(count - 1),
                        None => 0,
                    };
                    self.selected_index = Some(next);
                }
                ServerSwitcherKeyAction::Handled
            }
            "up" => {
                if count > 0 {
                    let next = match self.selected_index {
                        Some(idx) => idx.saturating_sub(1),
                        None => count - 1,
                    };
                    self.selected_index = Some(next);
                }
                ServerSwitcherKeyAction::Handled
            }
            "enter" => {
                let target = self
                    .selected_index
                    .and_then(|idx| runtime.server_id_at_index(idx.min(count.saturating_sub(1))));
                self.close();
                match target {
                    Some(id) => ServerSwitcherKeyAction::SwitchToServer(id),
                    None => ServerSwitcherKeyAction::Handled,
                }
            }
            other => {
                if let Some(num) = parse_shortcut_digit(other)
                    && matches!(other, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
                {
                    if let Some(id) = runtime.server_id_at_shortcut_number(num) {
                        self.close();
                        return ServerSwitcherKeyAction::SwitchToServer(id);
                    }
                    return ServerSwitcherKeyAction::Handled;
                }
                ServerSwitcherKeyAction::Ignored
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AddServerFormState {
    pub is_modal_open: bool,
    pub url_text: String,
    pub name_text: String,
    pub name_manually_edited: bool,
    pub is_validating: bool,
    pub validation_generation: u64,
    pub validation: Option<UrlValidationResult>,
}

impl AddServerFormState {
    pub fn reset_fields(&mut self) {
        self.url_text.clear();
        self.name_text.clear();
        self.name_manually_edited = false;
        self.is_validating = false;
        self.validation_generation = self.validation_generation.wrapping_add(1);
        self.validation = None;
    }

    pub fn open_modal(&mut self) {
        self.reset_fields();
        self.is_modal_open = true;
    }

    pub fn close_modal(&mut self) {
        self.is_modal_open = false;
        self.reset_fields();
    }

    pub fn on_url_changed(&mut self, new_url: String) -> u64 {
        self.url_text = new_url;
        self.validation_generation = self.validation_generation.wrapping_add(1);
        if self.url_text.trim().is_empty() {
            self.is_validating = false;
            self.validation = None;
        } else {
            self.is_validating = true;
        }
        self.validation_generation
    }

    pub fn on_name_changed(&mut self, new_name: String) {
        self.name_manually_edited = !new_name.trim().is_empty();
        self.name_text = new_name;
    }

    pub fn apply_validation_result(
        &mut self,
        generation: u64,
        result: UrlValidationResult,
    ) -> bool {
        if generation != self.validation_generation {
            return false;
        }
        self.is_validating = false;
        if !self.name_manually_edited
            && let Some(suggested) = result.suggested_name.as_ref()
        {
            self.name_text = suggested.clone();
        }
        self.validation = Some(result);
        true
    }

    pub fn can_connect(&self) -> bool {
        if self.is_validating {
            return false;
        }
        self.validation
            .as_ref()
            .is_some_and(UrlValidationResult::is_connectable)
    }

    pub fn commit(
        &mut self,
        runtime: &mut ServerRuntime,
        leaving: Option<ActiveSessionContext>,
    ) -> Result<(ServerId, RuntimeEffects), RuntimeError> {
        let Some(validation) = self.validation.as_ref() else {
            return Err(RuntimeError::InvalidOperation(
                "Validate the server URL first.".to_string(),
            ));
        };
        if !validation.is_connectable() {
            return Err(RuntimeError::InvalidOperation(validation.message.clone()));
        }
        let Some(validated_url) = validation.validated_url.as_ref() else {
            return Err(RuntimeError::InvalidOperation(
                "Missing validated server URL.".to_string(),
            ));
        };
        let name = if !self.name_text.trim().is_empty() {
            self.name_text.trim().to_string()
        } else if let Some(suggested) = validation.suggested_name.as_ref() {
            suggested.clone()
        } else {
            derive_server_name_from_url(validated_url)
        };
        let remote_info = validation.remote_info.clone();
        let outcome = runtime.add_server(name, validated_url.clone(), remote_info, leaving)?;
        self.close_modal();
        Ok(outcome)
    }
}

#[derive(Debug, Clone, Default)]
pub struct EditServerFormState {
    pub is_modal_open: bool,
    pub editing_server_id: Option<ServerId>,
    pub original_url: String,
    pub url_text: String,
    pub name_text: String,
    pub name_manually_edited: bool,
    pub is_validating: bool,
    pub validation_generation: u64,
    pub validation: Option<UrlValidationResult>,
    pub cached_version_warning: Option<String>,
}

impl EditServerFormState {
    pub fn reset_fields(&mut self) {
        self.editing_server_id = None;
        self.original_url.clear();
        self.url_text.clear();
        self.name_text.clear();
        self.name_manually_edited = false;
        self.is_validating = false;
        self.validation_generation = self.validation_generation.wrapping_add(1);
        self.validation = None;
        self.cached_version_warning = None;
    }

    pub fn open_for_server(
        &mut self,
        server: &ServerConfigEntry,
        remote_info: Option<&ServerRemoteInfo>,
    ) {
        self.reset_fields();
        self.is_modal_open = true;
        self.editing_server_id = Some(ServerId(server.id.clone()));
        self.original_url = server.url.clone();
        self.url_text = server.url.clone();
        self.name_text = server.name.clone();
        self.name_manually_edited = !server.name.trim().is_empty();
        self.cached_version_warning = remote_info.and_then(ServerRemoteInfo::version_warning);
    }

    pub fn active_version_warning(&self) -> Option<String> {
        if self.is_validating {
            return None;
        }
        if let Some(validation) = self.validation.as_ref() {
            return validation.version_warning();
        }
        if self.is_url_unchanged() {
            return self.cached_version_warning.clone();
        }
        None
    }

    pub fn close_modal(&mut self) {
        self.is_modal_open = false;
        self.reset_fields();
    }

    pub fn is_url_unchanged(&self) -> bool {
        normalize_server_url(&self.url_text) == normalize_server_url(&self.original_url)
    }

    pub fn on_url_changed(&mut self, new_url: String) -> Option<u64> {
        self.url_text = new_url;
        self.validation_generation = self.validation_generation.wrapping_add(1);
        if self.url_text.trim().is_empty() || self.is_url_unchanged() {
            self.is_validating = false;
            self.validation = None;
            None
        } else {
            self.is_validating = true;
            Some(self.validation_generation)
        }
    }

    pub fn on_name_changed(&mut self, new_name: String) {
        self.name_manually_edited = !new_name.trim().is_empty();
        self.name_text = new_name;
    }

    pub fn apply_validation_result(
        &mut self,
        generation: u64,
        result: UrlValidationResult,
    ) -> bool {
        if generation != self.validation_generation {
            return false;
        }
        self.is_validating = false;
        if !self.name_manually_edited
            && let Some(suggested) = result.suggested_name.as_ref()
        {
            self.name_text = suggested.clone();
        }
        self.validation = Some(result);
        true
    }

    pub fn can_save(&self) -> bool {
        if self.is_validating || self.editing_server_id.is_none() {
            return false;
        }
        if self.is_url_unchanged() {
            return !self.original_url.is_empty();
        }
        self.validation
            .as_ref()
            .is_some_and(UrlValidationResult::is_connectable)
    }

    pub fn commit(
        &mut self,
        runtime: &mut ServerRuntime,
    ) -> Result<(ServerId, RuntimeEffects), RuntimeError> {
        let Some(server_id) = self.editing_server_id.clone() else {
            return Err(RuntimeError::InvalidOperation(
                "No server selected for editing.".to_string(),
            ));
        };

        let target_url = if self.is_url_unchanged() {
            self.original_url.clone()
        } else {
            let Some(validation) = self.validation.as_ref() else {
                return Err(RuntimeError::InvalidOperation(
                    "Validate the server URL first.".to_string(),
                ));
            };
            if !validation.is_connectable() {
                return Err(RuntimeError::InvalidOperation(validation.message.clone()));
            }
            let Some(validated_url) = validation.validated_url.as_ref() else {
                return Err(RuntimeError::InvalidOperation(
                    "Missing validated server URL.".to_string(),
                ));
            };
            validated_url.clone()
        };

        let name = if !self.name_text.trim().is_empty() {
            self.name_text.trim().to_string()
        } else if let Some(suggested) = self
            .validation
            .as_ref()
            .and_then(|v| v.suggested_name.as_ref())
        {
            suggested.clone()
        } else {
            derive_server_name_from_url(&target_url)
        };

        let outcome = runtime.edit_server(&server_id, name, target_url)?;
        self.close_modal();
        Ok((server_id, outcome))
    }
}

fn render_badge_pill(
    badge: &ServerRowBadge,
    primary: gpui_kit::Hsla,
    danger: gpui_kit::Hsla,
    fg_on_accent: gpui_kit::Hsla,
) -> Option<gpui_kit::AnyElement> {
    match badge {
        ServerRowBadge::None => None,
        ServerRowBadge::UnreadDot => Some(
            div()
                .w(px(7.))
                .h(px(7.))
                .rounded_full()
                .bg(primary)
                .into_any_element(),
        ),
        ServerRowBadge::Mentions(count) => Some(
            div()
                .px_1p5()
                .py(px(1.))
                .rounded_full()
                .bg(danger)
                .child(
                    Label::new(count.clone())
                        .text_xs()
                        .font_semibold()
                        .text_color(fg_on_accent),
                )
                .into_any_element(),
        ),
        ServerRowBadge::SessionExpired => Some(
            div()
                .px_1p5()
                .py(px(1.))
                .rounded_full()
                .bg(danger)
                .child(
                    Label::new("Session Expired")
                        .text_xs()
                        .font_semibold()
                        .text_color(fg_on_accent),
                )
                .into_any_element(),
        ),
    }
}

pub(crate) fn render_server_switcher_button(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let snap = app.server_runtime.switcher_snapshot();
    let is_open = app.server_switcher.is_open;
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let hover_bg = cx.theme().secondary_hover;
    let active_bg = cx.theme().secondary;
    let primary = cx.theme().primary;
    let danger = cx.theme().danger;
    let fg_on_accent = cx.theme().primary_foreground;

    let active_indicator =
        render_badge_pill(&snap.badges.active.pill(), primary, danger, fg_on_accent);
    let other_indicator = render_badge_pill(
        &snap.badges.background.pill(),
        primary,
        danger,
        fg_on_accent,
    );

    div()
        .id("server-switcher-button")
        .h_flex()
        .items_center()
        .gap_1p5()
        .px_2()
        .py_1()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .when(is_open, |s| s.bg(active_bg))
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.server_switcher.toggle_with_active(
                this.server_runtime.active_server_index(),
                this.server_runtime.len(),
            );
            cx.notify();
        }))
        .child(icon(AssetIconName::Globe, 13., muted, cx))
        .child(
            Label::new(snap.active_label)
                .text_xs()
                .font_medium()
                .text_color(fg),
        )
        .children(active_indicator)
        .when_some(other_indicator, |this, indicator| {
            this.child(
                div()
                    .h_flex()
                    .items_center()
                    .pl_1()
                    .border_l_1()
                    .border_color(cx.theme().border)
                    .child(indicator),
            )
        })
        .child(icon(AssetIconName::ChevronDown, 12., muted, cx))
}

#[derive(Debug, Clone)]
pub struct TabDragState {
    pub view_id: ViewId,
    pub label: String,
    pub grab_offset_x: f32,
    pub pill_width: f32,
    pub x: f32,
}

#[derive(Clone)]
struct DraggedTab {
    view_id: ViewId,
    source_index: usize,
    label: String,
}

struct InvisibleDragPreview;

impl Render for InvisibleDragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(crate) fn render_tab_bar(app: &LoginApp, cx: &mut Context<LoginApp>) -> impl IntoElement {
    let Some(server_id) = app.server_runtime.active_server_id() else {
        return div().id("tab-bar").h_flex().flex_1().min_w_0();
    };
    let Some(snap) = app.server_runtime.tab_bar_snapshot(&server_id) else {
        return div().id("tab-bar").h_flex().flex_1().min_w_0();
    };

    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let active_bg = cx.theme().background;
    let border = cx.theme().border;
    let hover_bg = cx.theme().secondary_hover;
    let primary = cx.theme().primary;
    let danger = cx.theme().danger;
    let fg_on_accent = cx.theme().primary_foreground;
    let radius = cx.theme().radius;
    let app_entity = cx.entity().downgrade();
    let active_drag = app.tab_drag.clone().filter(|_| cx.has_active_drag());

    let mut bar = div()
        .id("tab-bar")
        .relative()
        .h_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .gap_1()
        .pl_1p5()
        .pr_2()
        .overflow_hidden()
        .on_drag_move::<DraggedTab>(cx.listener(
            move |this, event: &DragMoveEvent<DraggedTab>, _, cx| {
                let dragged = event.drag(cx);
                let bar_origin_x = f32::from(event.bounds.origin.x);
                let bar_width = f32::from(event.bounds.size.width);
                let cursor_x = f32::from(event.event.position.x);
                if let Some(drag) = this.tab_drag.as_mut() {
                    if drag.view_id == dragged.view_id {
                        let next_x = clamp_tab_drag_x(
                            cursor_x,
                            bar_origin_x,
                            bar_width,
                            drag.grab_offset_x,
                            drag.pill_width,
                        );
                        if (next_x - drag.x).abs() > 0.5 {
                            drag.x = next_x;
                            cx.notify();
                        }
                    }
                }
            },
        ));

    for (idx, tab) in snap.tabs.iter().enumerate() {
        let is_active = tab.is_active;
        let has_mentions = matches!(tab.badge, ServerRowBadge::Mentions(_));
        let is_dragging_this = active_drag.as_ref().is_some_and(|d| d.view_id == tab.id);
        let badge_el = match &tab.badge {
            ServerRowBadge::SessionExpired => Some(
                div()
                    .px_1()
                    .rounded_full()
                    .bg(danger)
                    .child(
                        Label::new("!")
                            .text_xs()
                            .font_semibold()
                            .text_color(fg_on_accent),
                    )
                    .into_any_element(),
            ),
            other => render_badge_pill(other, primary, danger, fg_on_accent),
        };
        let tab_id_click = tab.id.clone();
        let tab_id_close = tab.id.clone();
        let tab_id_drag = tab.id.clone();
        let tab_id_drag_over = tab.id.clone();
        let tab_id_drop = tab.id.clone();
        let tab_id_copy = tab.id.clone();
        let tab_id_move = tab.id.clone();
        let tab_id_menu_close = tab.id.clone();
        let tab_drag_label = tab.title.clone();
        let can_close = tab.can_close;
        let has_channel = tab.channel_id.is_some();
        let app_for_drag = app_entity.clone();
        let app_for_menu = app_entity.clone();

        let pill = div()
            .id(("tab-item", idx))
            .h_flex()
            .h(px(28.))
            .min_w(if has_mentions { px(66.) } else { px(60.) })
            .max_w(px(224.))
            .px_2()
            .gap_1p5()
            .items_center()
            .rounded(radius)
            .border_1()
            .border_color(if is_active {
                border
            } else {
                gpui_kit::transparent_black()
            })
            .cursor_pointer()
            .when(is_active, |s| s.bg(active_bg))
            .when(!is_active, |s| s.hover(move |h| h.bg(hover_bg)))
            .when(is_dragging_this, |s| s.opacity(0.35))
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                // Prevent TitleBar from turning a Tab drag/click into a window move,
                // while letting the event bubble to `on_drag`.
                window.prevent_default();
            })
            .on_drag(
                DraggedTab {
                    view_id: tab_id_drag,
                    source_index: idx,
                    label: tab_drag_label,
                },
                move |dragged, cursor_offset, _, cx| {
                    let grab_offset_x = f32::from(cursor_offset.x).clamp(0.0, 224.0);
                    let pill_width = (grab_offset_x + 48.0).clamp(96.0, 224.0);
                    let view_id = dragged.view_id.clone();
                    let label = dragged.label.clone();
                    let _ = app_for_drag.update(cx, |this, cx| {
                        this.tab_drag = Some(TabDragState {
                            view_id,
                            label,
                            grab_offset_x,
                            pill_width,
                            x: 0.0,
                        });
                        cx.notify();
                    });
                    cx.new(|_| InvisibleDragPreview)
                },
            )
            .drag_over::<DraggedTab>(move |style, dragged, _, _cx| {
                if dragged.view_id == tab_id_drag_over {
                    style
                } else if dragged.source_index > idx {
                    style.border_l_2().border_color(primary)
                } else {
                    style.border_r_2().border_color(primary)
                }
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                this.tab_drag = None;
                this.reorder_tab_by_id(&dragged.view_id, &tab_id_drop, window, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.tab_drag = None;
                this.switch_to_tab(tab_id_click.clone(), window, cx);
            }))
            .child(
                div().flex_1().min_w_0().overflow_hidden().child(
                    Label::new(tab.title.clone())
                        .text_xs()
                        .font_medium()
                        .text_color(if is_active { fg } else { muted })
                        .truncate(),
                ),
            )
            .children(badge_el)
            .when(can_close, |s| {
                s.child(
                    div()
                        .id(("tab-close", idx))
                        .flex()
                        .w(px(16.))
                        .h(px(16.))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.))
                        .cursor_pointer()
                        .hover(move |h| h.bg(hover_bg).text_color(fg))
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(tab_id_close.clone(), window, cx);
                        }))
                        .child(Label::new("×").text_xs().font_medium().text_color(muted)),
                )
            })
            .context_menu(move |menu, _window, _cx| {
                let app_copy = app_for_menu.clone();
                let copy_id = tab_id_copy.clone();
                let app_move = app_for_menu.clone();
                let move_id = tab_id_move.clone();
                let app_close = app_for_menu.clone();
                let close_id = tab_id_menu_close.clone();
                menu.item(PopupMenuItem::new("Copy Link").on_click(move |_, _, cx| {
                    let _ = app_copy.update(cx, |this, cx| {
                        this.copy_tab_link(copy_id.clone(), cx);
                    });
                }))
                .item(
                    PopupMenuItem::new("Move to New Window")
                        .disabled(!can_close || !has_channel)
                        .on_click(move |_, window, cx| {
                            let _ = app_move.update(cx, |this, cx| {
                                this.move_tab_to_new_window(move_id.clone(), window, cx);
                            });
                        }),
                )
                .when(can_close, |m| {
                    m.separator()
                        .item(PopupMenuItem::new("Close Tab").danger().on_click(
                            move |_, window, cx| {
                                let _ = app_close.update(cx, |this, cx| {
                                    this.close_tab(close_id.clone(), window, cx);
                                });
                            },
                        ))
                })
            });
        bar = bar.child(pill);
    }

    if let Some(drag) = active_drag {
        bar = bar.child(
            div()
                .absolute()
                .top(px(4.))
                .left(px(drag.x))
                .h(px(28.))
                .w(px(drag.pill_width))
                .max_w(px(224.))
                .px_2()
                .h_flex()
                .items_center()
                .rounded(radius)
                .border_1()
                .border_color(primary)
                .bg(active_bg)
                .shadow_md()
                .overflow_hidden()
                .child(
                    Label::new(drag.label)
                        .text_xs()
                        .font_medium()
                        .text_color(fg)
                        .truncate(),
                ),
        );
    }

    if snap.is_view_limit_reached {
        bar = bar
            .child(
                div()
                    .id("tab-bar-new-tab-btn")
                    .flex()
                    .w(px(26.))
                    .h(px(26.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(radius)
                    .opacity(0.45)
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .child(icon(AssetIconName::Plus, 13., muted, cx)),
            )
            .child(
                div().flex_shrink_0().pl_1().child(
                    Label::new(format!(
                        "{}/{} across all servers",
                        snap.total_views, snap.view_limit
                    ))
                    .text_xs()
                    .text_color(muted),
                ),
            );
    } else {
        bar = bar.child(
            div()
                .id("tab-bar-new-tab-btn")
                .flex()
                .w(px(26.))
                .h(px(26.))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(radius)
                .cursor_pointer()
                .hover(move |h| h.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_new_tab(window, cx);
                }))
                .child(icon(AssetIconName::Plus, 13., muted, cx)),
        );
    }

    bar
}

#[derive(Clone)]
struct DraggedServerRow {
    server_id: ServerId,
    label: String,
}

struct DraggedServerPreview {
    label: String,
}

impl Render for DraggedServerPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2p5()
            .py_1p5()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().primary)
            .bg(cx.theme().background)
            .shadow_md()
            .child(
                Label::new(self.label.clone())
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().foreground),
            )
    }
}

pub(crate) fn render_server_switcher_dropdown(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let snap = app.server_runtime.switcher_snapshot();
    let rows = snap.rows;
    let selected_index = app.server_switcher.selected_index;
    let bg = cx.theme().background;
    let border = cx.theme().border;
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let primary = cx.theme().primary;
    let danger = cx.theme().danger;
    let fg_on_accent = cx.theme().primary_foreground;
    let hover_bg = cx.theme().secondary_hover;
    let active_row_bg = cx.theme().secondary;
    let shortcut_hint = if cfg!(target_os = "macos") {
        "⌘⌃1–9"
    } else {
        "Ctrl+Shift+1–9"
    };

    div()
        .id("server-switcher-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.server_switcher.close();
                cx.notify();
            }),
        )
        .child(
            div()
                .flex()
                .pt(TITLE_BAR_HEIGHT + px(4.))
                .pl(px(12.))
                .child(
                    div()
                        .id("server-switcher-menu")
                        .v_flex()
                        .w(rem(320.))
                        .p_1p5()
                        .gap_1()
                        .rounded(cx.theme().radius_lg)
                        .border_1()
                        .border_color(border)
                        .bg(bg)
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_between()
                                .px_2()
                                .py_1()
                                .child(
                                    Label::new("Servers")
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(muted),
                                )
                                .child(Label::new(shortcut_hint).text_xs().text_color(muted)),
                        )
                        .when(rows.is_empty(), |this| {
                            this.child(
                                div().px_2().py_2().child(
                                    Label::new("No servers configured")
                                        .text_xs()
                                        .text_color(muted),
                                ),
                            )
                        })
                        .children(rows.iter().cloned().enumerate().map(|(idx, row)| {
                            let server_id = row.id.clone();
                            let edit_server_id = row.id.clone();
                            let remove_server_id = row.id.clone();
                            let drag_server_id = row.id.clone();
                            let drag_over_server_id = row.id.clone();
                            let drop_target_id = row.id.clone();
                            let display_name = if row.name.is_empty() {
                                row.url.clone()
                            } else {
                                row.name.clone()
                            };
                            let drag_label = display_name.clone();
                            let is_active = row.is_active;
                            let badge_el =
                                render_badge_pill(&row.badge, primary, danger, fg_on_accent);
                            let is_selected = selected_index == Some(idx);
                            div()
                                .id(SharedString::from(format!("server-row-{}", row.id)))
                                .h_flex()
                                .w_full()
                                .items_center()
                                .gap_1p5()
                                .px_2()
                                .py_1p5()
                                .rounded(cx.theme().radius)
                                .border_1()
                                .border_color(gpui_kit::transparent_black())
                                .cursor_pointer()
                                .when(is_active, |s| s.bg(active_row_bg))
                                .when(is_selected, |s| s.bg(hover_bg).border_color(primary))
                                .hover(move |s| s.bg(hover_bg))
                                .on_drag(
                                    DraggedServerRow {
                                        server_id: drag_server_id,
                                        label: drag_label,
                                    },
                                    |dragged, _, _, cx| {
                                        let label = dragged.label.clone();
                                        cx.new(|_| DraggedServerPreview { label })
                                    },
                                )
                                .drag_over::<DraggedServerRow>(move |style, dragged, _, _cx| {
                                    if dragged.server_id == drag_over_server_id {
                                        style
                                    } else {
                                        style.border_t_2().border_color(primary)
                                    }
                                })
                                .on_drop(cx.listener(
                                    move |this, dragged: &DraggedServerRow, _window, cx| {
                                        this.reorder_server_by_id(
                                            &dragged.server_id,
                                            &drop_target_id,
                                            cx,
                                        );
                                    },
                                ))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.server_switcher.close();
                                    this.switch_to_server(server_id.clone(), window, cx);
                                }))
                                .child(if is_active {
                                    icon(AssetIconName::Check, 14., primary, cx)
                                } else {
                                    icon(AssetIconName::Globe, 14., muted, cx)
                                })
                                .child(
                                    div()
                                        .v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            Label::new(display_name)
                                                .text_sm()
                                                .font_medium()
                                                .text_color(fg),
                                        )
                                        .child(Label::new(row.url).text_xs().text_color(muted)),
                                )
                                .children(badge_el)
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "edit-server-{}",
                                        row.id
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .label("Edit")
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.server_switcher.close();
                                        this.open_edit_server_modal(&edit_server_id, window, cx);
                                    })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "remove-server-{}",
                                        row.id
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .label("Remove")
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.server_switcher.close();
                                        this.prompt_remove_server(&remove_server_id, cx);
                                    })),
                                )
                                .when_some(row.shortcut_number, |this, num| {
                                    this.child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(cx.theme().radius)
                                            .bg(active_row_bg)
                                            .child(
                                                Label::new(format!("{num}"))
                                                    .text_xs()
                                                    .text_color(muted),
                                            ),
                                    )
                                })
                        }))
                        .child(div().h_px().w_full().my_0p5().bg(border))
                        .child(
                            div()
                                .id("server-switcher-add-server")
                                .h_flex()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .py_1p5()
                                .rounded(cx.theme().radius)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.server_switcher.close();
                                    this.open_add_server_modal(window, cx);
                                }))
                                .child(icon(AssetIconName::Plus, 14., primary, cx))
                                .child(
                                    Label::new("Add a server")
                                        .text_sm()
                                        .font_medium()
                                        .text_color(fg),
                                ),
                        )
                        .when(!rows.is_empty(), |this| {
                            let danger = cx.theme().danger;
                            this.child(
                                div()
                                    .id("server-switcher-clear-all-data")
                                    .h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .py_1p5()
                                    .rounded(cx.theme().radius)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.server_switcher.close();
                                        this.prompt_clear_all_data(cx);
                                    }))
                                    .child(icon(AssetIconName::X, 14., danger, cx))
                                    .child(
                                        Label::new("Clear All Data")
                                            .text_sm()
                                            .font_medium()
                                            .text_color(danger),
                                    ),
                            )
                        })
                        .child(div().h_px().w_full().my_0p5().bg(border))
                        .child(
                            div()
                                .id("server-switcher-desktop-settings")
                                .h_flex()
                                .w_full()
                                .items_center()
                                .gap(rem(8.))
                                .px(rem(8.))
                                .py(rem(6.))
                                .rounded(cx.theme().radius)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.server_switcher.close();
                                    this.open_desktop_settings(cx);
                                }))
                                .child(icon(AssetIconName::Settings, 14., muted, cx))
                                .child(
                                    Label::new("Desktop Settings…")
                                        .text_sm()
                                        .font_medium()
                                        .text_color(fg),
                                ),
                        ),
                ),
        )
}

fn render_url_validation_feedback(
    is_validating: bool,
    validation: Option<&UrlValidationResult>,
    version_warning: Option<String>,
    cx: &Context<LoginApp>,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let danger = cx.theme().danger;
    let warning = gpui_kit::hsla(38. / 360., 0.92, 0.50, 1.0);
    let info = cx.theme().primary;
    let success = gpui_kit::hsla(142. / 360., 0.71, 0.40, 1.0);

    div()
        .v_flex()
        .gap_1()
        .when(is_validating, |this| {
            this.child(
                Label::new("Checking server connection...")
                    .text_xs()
                    .text_color(muted),
            )
        })
        .when(!is_validating, |this| {
            this.when_some(validation, |this, res| {
                let status_color = if res.is_error() {
                    danger
                } else if res.is_warning() {
                    warning
                } else if res.is_info() {
                    info
                } else {
                    success
                };
                let text = if res.message.is_empty() {
                    res.validated_url
                        .as_deref()
                        .map(|u| format!("Connected to {u}"))
                        .unwrap_or_else(|| "Server is reachable.".to_string())
                } else {
                    res.message.clone()
                };
                this.child(Label::new(text).text_xs().text_color(status_color))
            })
            .when_some(version_warning, |this, warn| {
                this.child(Label::new(warn).text_xs().text_color(warning))
            })
        })
}

fn render_add_server_card(
    app: &LoginApp,
    is_modal: bool,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let form = &app.add_server_form;
    let can_connect = form.can_connect();
    let is_validating = form.is_validating;
    let validation = form.validation.as_ref();
    let version_warning = if is_validating {
        None
    } else {
        validation.and_then(UrlValidationResult::version_warning)
    };
    let show_feedback = is_validating || validation.is_some() || version_warning.is_some();

    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;

    div()
        .id(if is_modal {
            "add-server-modal-card"
        } else {
            "add-server-onboarding-card"
        })
        .v_flex()
        .w(rem(440.))
        .p_6()
        .gap_4()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(border)
        .bg(bg)
        .shadow_lg()
        .when(is_modal, |this| {
            this.on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
        })
        .child(
            h_flex()
                .items_start()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(Label::new("Add a Server").text_xl().font_semibold())
                        .child(
                            Label::new("Enter your Mattermost server URL to get started.")
                                .text_sm()
                                .text_color(muted),
                        ),
                )
                .when(is_modal, |this| {
                    this.child(
                        Button::new("close-add-server-modal")
                            .ghost()
                            .xsmall()
                            .label("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_add_server_modal(cx);
                            })),
                    )
                }),
        )
        .child(
            div()
                .v_flex()
                .gap_1p5()
                .child(Label::new("Server URL").text_sm().font_medium())
                .child(Input::new(&app.add_server_url_input))
                .when(show_feedback, |this| {
                    this.child(render_url_validation_feedback(
                        is_validating,
                        validation,
                        version_warning,
                        cx,
                    ))
                }),
        )
        .child(
            div()
                .v_flex()
                .gap_1p5()
                .child(Label::new("Server Display Name").text_sm().font_medium())
                .child(Input::new(&app.add_server_name_input))
                .child(
                    Label::new(
                        "Shown in the Server Switcher. Auto-filled from the server if left blank.",
                    )
                    .text_xs()
                    .text_color(muted),
                ),
        )
        .child(
            h_flex()
                .justify_end()
                .gap_2()
                .when(is_modal, |this| {
                    this.child(
                        Button::new("cancel-add-server")
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_add_server_modal(cx);
                            })),
                    )
                })
                .child(
                    Button::new("connect-add-server")
                        .primary()
                        .label("Connect")
                        .disabled(!can_connect)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.commit_add_server_form(window, cx);
                        })),
                ),
        )
}

pub(crate) fn render_add_server_onboarding(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    render_add_server_card(app, false, cx)
}

pub(crate) fn render_add_server_modal(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    div()
        .id("add-server-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_add_server_modal(cx);
            }),
        )
        .child(render_add_server_card(app, true, cx))
}

pub(crate) fn render_loading_screen(
    _app: &LoginApp,
    state: &LoadingScreenViewState,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;
    let primary = cx.theme().primary;
    let status_text = match state.retry_attempt {
        Some((attempt, max)) => format!("Reconnecting (attempt {attempt} of {max})..."),
        None => format!("Connecting to {}...", state.server_name),
    };

    div()
        .id("loading-screen")
        .v_flex()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .v_flex()
                .w(rem(420.))
                .p_6()
                .gap_4()
                .items_center()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_md()
                .child(icon(AssetIconName::LoaderCircle, 28., primary, cx))
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .items_center()
                        .child(Label::new(status_text).text_lg().font_semibold())
                        .child(
                            Label::new(state.server_url.clone())
                                .text_xs()
                                .text_color(muted),
                        ),
                )
                .child(
                    Button::new("loading-switch-server")
                        .ghost()
                        .small()
                        .label("Switch Server")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.server_switcher.toggle_with_active(
                                this.server_runtime.active_server_index(),
                                this.server_runtime.len(),
                            );
                            cx.notify();
                        })),
                ),
        )
}

pub(crate) fn render_connection_retry_banner(
    _app: &LoginApp,
    state: &ConnectionRetryBannerState,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;
    let warning = gpui_kit::hsla(38. / 360., 0.92, 0.50, 1.0);

    div()
        .id("connection-retry-banner")
        .h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(border)
        .bg(bg)
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .flex_1()
                .child(icon(AssetIconName::TriangleAlert, 15., warning, cx))
                .child(
                    Label::new(format!(
                        "Trouble connecting to {} — retrying ({}/{}): {}",
                        state.server_url, state.attempt, state.max_attempts, state.error_detail
                    ))
                    .text_xs()
                    .text_color(muted)
                    .truncate(),
                ),
        )
        .child(
            Button::new("retry-banner-retry-now")
                .xsmall()
                .label("Retry Now")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.retry_active_connection(window, cx);
                })),
        )
}

pub(crate) fn render_connection_error_view(
    _app: &LoginApp,
    state: &ConnectionErrorViewState,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let secondary = cx.theme().secondary;
    let muted = cx.theme().muted_foreground;
    let danger = cx.theme().danger;
    let server_id_edit = state.server_id.clone();
    let browser_url = state.server_url.clone();
    let can_open_in_browser = is_safe_browser_url(&browser_url);

    let subheader = if state.is_tls_error {
        match state.tls_kind {
            Some(TlsFailureKind::UntrustedCertificate) => {
                "Automatic retries stopped because the server's TLS certificate could not be verified. Check the server certificate or edit the server settings."
            }
            Some(TlsFailureKind::ClientCertificateRequired) => {
                "Automatic retries stopped because the server requires a client TLS certificate."
            }
            _ => {
                "Automatic retries stopped because of a TLS error while connecting to this server."
            }
        }
    } else {
        "We're having trouble connecting to this server. We'll keep checking every 5 seconds and reconnect automatically when it's reachable."
    };

    div()
        .id("connection-error-view")
        .v_flex()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .v_flex()
                .w(rem(540.))
                .p_6()
                .gap_4()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_lg()
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(icon(AssetIconName::CircleAlert, 24., danger, cx))
                        .child(
                            Label::new("Couldn't connect to this server")
                                .text_xl()
                                .font_semibold(),
                        ),
                )
                .child(Label::new(subheader).text_sm().text_color(muted))
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .p_3()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(border)
                        .bg(secondary)
                        .child(
                            Label::new(state.server_name.clone())
                                .text_sm()
                                .font_semibold(),
                        )
                        .child(
                            Label::new(state.server_url.clone())
                                .text_xs()
                                .text_color(muted),
                        ),
                )
                .child(
                    div()
                        .id("connection-error-detail")
                        .v_flex()
                        .gap_1()
                        .p_3()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(border)
                        .bg(secondary)
                        .child(
                            Label::new("Technical details")
                                .text_xs()
                                .font_medium()
                                .text_color(muted),
                        )
                        .child(
                            Label::new(state.error_detail.clone())
                                .text_xs()
                                .text_color(danger),
                        ),
                )
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(
                            Label::new("• Ensure your computer is connected to your network.")
                                .text_xs()
                                .text_color(muted),
                        )
                        .child(
                            Label::new(format!(
                                "• Verify that the URL {} is correct.",
                                state.server_url
                            ))
                            .text_xs()
                            .text_color(muted),
                        )
                        .child(
                            Label::new(
                                "• Try Clear Cache & Reload, or open the server in a browser window.",
                            )
                            .text_xs()
                            .text_color(muted),
                        ),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("connection-error-switch-server")
                                .ghost()
                                .label("Switch Server")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.server_switcher.toggle_with_active(
                                        this.server_runtime.active_server_index(),
                                        this.server_runtime.len(),
                                    );
                                    cx.notify();
                                })),
                        )
                        .when(can_open_in_browser, |this| {
                            let url = browser_url.clone();
                            this.child(
                                Button::new("connection-error-open-browser")
                                    .ghost()
                                    .label("Open in Browser")
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        if is_safe_browser_url(&url) {
                                            cx.open_url(&url);
                                        }
                                    })),
                            )
                        })
                        .child(
                            Button::new("connection-error-edit-server")
                                .label("Edit Server")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_edit_server_modal(&server_id_edit, window, cx);
                                })),
                        )
                        .child(
                            Button::new("connection-error-clear-cache")
                                .label("Clear Cache & Reload")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_cache_and_reload_active(window, cx);
                                })),
                        )
                        .child(
                            Button::new("connection-error-retry-now")
                                .primary()
                                .label("Retry Now")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.retry_active_connection(window, cx);
                                })),
                        ),
                ),
        )
}

pub(crate) fn render_incompatible_error_view(
    _app: &LoginApp,
    state: &IncompatibleErrorViewState,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;
    let warning = gpui_kit::hsla(38. / 360., 0.92, 0.50, 1.0);
    let server_id_edit = state.server_id.clone();
    let server_id_remove = state.server_id.clone();
    let help_link = state.help_link.clone();
    let report_link = state.report_a_problem_link.clone();

    div()
        .id("incompatible-error-view")
        .v_flex()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .v_flex()
                .w(rem(480.))
                .p_6()
                .gap_4()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_lg()
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(icon(AssetIconName::TriangleAlert, 24., warning, cx))
                        .child(
                            Label::new("Incompatible server version")
                                .text_xl()
                                .font_semibold(),
                        ),
                )
                .child(
                    Label::new(format!(
                        "The Mattermost Server \"{}\" ({}) is running version {}, which is incompatible with this version of ChotaMatter. Mattermost Server 9.4.0 or later is required.",
                        state.server_name, state.server_url, state.server_version
                    ))
                    .text_sm()
                    .text_color(muted),
                )
                .child(
                    Label::new(
                        "Contact your system administrator to upgrade the server, or choose a different server.",
                    )
                    .text_xs()
                    .text_color(muted),
                )
                .when(!help_link.is_empty(), |this| {
                    this.child(
                        Label::new(format!("Help: {help_link}"))
                            .text_xs()
                            .text_color(muted),
                    )
                })
                .when(!report_link.is_empty(), |this| {
                    this.child(
                        Label::new(format!("Report a problem: {report_link}"))
                            .text_xs()
                            .text_color(muted),
                    )
                })
                .child(
                    h_flex()
                        .flex_wrap()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("incompatible-switch-server")
                                .ghost()
                                .label("Switch Server")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.server_switcher.toggle_with_active(
                                        this.server_runtime.active_server_index(),
                                        this.server_runtime.len(),
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("incompatible-remove-server")
                                .danger()
                                .label("Remove Server")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prompt_remove_server(&server_id_remove, cx);
                                })),
                        )
                        .child(
                            Button::new("incompatible-edit-server")
                                .primary()
                                .label("Edit Server")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_edit_server_modal(&server_id_edit, window, cx);
                                })),
                        ),
                ),
        )
}

pub(crate) fn render_edit_server_modal(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let form = &app.edit_server_form;
    let can_save = form.can_save();
    let is_validating = form.is_validating;
    let validation = form.validation.as_ref();
    let version_warning = form.active_version_warning();
    let show_feedback = is_validating || validation.is_some() || version_warning.is_some();

    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;
    let warning = gpui_kit::hsla(38. / 360., 0.92, 0.50, 1.0);

    div()
        .id("edit-server-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_edit_server_modal(cx);
            }),
        )
        .child(
            div()
                .id("edit-server-modal-card")
                .v_flex()
                .w(rem(440.))
                .p_6()
                .gap_4()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    h_flex()
                        .items_start()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(Label::new("Edit Server").text_xl().font_semibold())
                                .child(
                                    Label::new("Update the server display name or URL.")
                                        .text_sm()
                                        .text_color(muted),
                                ),
                        )
                        .child(
                            Button::new("close-edit-server-modal")
                                .ghost()
                                .xsmall()
                                .label("Close")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_edit_server_modal(cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .v_flex()
                        .gap_1p5()
                        .child(Label::new("Server URL").text_sm().font_medium())
                        .child(Input::new(&app.edit_server_url_input))
                        .when(show_feedback, |this| {
                            this.child(render_url_validation_feedback(
                                is_validating,
                                validation,
                                version_warning,
                                cx,
                            ))
                        })
                        .when(!form.is_url_unchanged(), |this| {
                            this.child(
                                Label::new(
                                    "Changing the URL will sign you out and clear cached data for this server.",
                                )
                                .text_xs()
                                .text_color(warning),
                            )
                        }),
                )
                .child(
                    div()
                        .v_flex()
                        .gap_1p5()
                        .child(Label::new("Server Display Name").text_sm().font_medium())
                        .child(Input::new(&app.edit_server_name_input)),
                )
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            Button::new("edit-server-clear-data")
                                .danger()
                                .label("Clear Data")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.prompt_clear_server_data(cx);
                                })),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("cancel-edit-server")
                                        .ghost()
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_edit_server_modal(cx);
                                        })),
                                )
                                .child(
                                    Button::new("save-edit-server")
                                        .primary()
                                        .label("Save")
                                        .disabled(!can_save)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.commit_edit_server_form(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
}

pub(crate) fn render_server_confirm_modal(
    _app: &LoginApp,
    action: &ServerConfirmAction,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;

    let (title, body, confirm_label) = match action {
        ServerConfirmAction::RemoveServer { server_name, .. } => (
            "Remove Server".to_string(),
            format!(
                "Remove \"{server_name}\"? This will sign you out of this server and remove it from your server list."
            ),
            "Remove",
        ),
        ServerConfirmAction::ClearServerData { server_name, .. } => (
            "Clear Server Data".to_string(),
            format!(
                "Clear data for \"{server_name}\"? This will sign you out and clear cached data for this server."
            ),
            "Clear Data",
        ),
        ServerConfirmAction::ClearAllData => (
            "Clear All Data".to_string(),
            "Clear all data? This will sign you out of all servers and clear all cached data while keeping your server list."
                .to_string(),
            "Clear All Data",
        ),
    };

    div()
        .id("server-confirm-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_server_confirm_modal(cx);
            }),
        )
        .child(
            div()
                .id("server-confirm-modal-card")
                .v_flex()
                .w(rem(400.))
                .p_6()
                .gap_4()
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
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("cancel-server-confirm")
                                .ghost()
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_server_confirm_modal(cx);
                                })),
                        )
                        .child(
                            Button::new("execute-server-confirm")
                                .danger()
                                .label(confirm_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.execute_server_confirm_action(window, cx);
                                })),
                        ),
                ),
        )
}
