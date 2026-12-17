use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    label::Label,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgba,
};

use crate::LoginApp;
use crate::icons::icon;
use crate::mattermost::{ClientLicense, Preference, ServerClientConfig};

pub const DISPLAY_SETTINGS_CATEGORY: &str = "display_settings";
pub const PREF_COLLAPSED_REPLY_THREADS: &str = "collapsed_reply_threads";
pub const PREF_USE_MILITARY_TIME: &str = "use_military_time";
pub const PREF_NAME_FORMAT: &str = "name_format";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSettingsTab {
    Display,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplaySection {
    ThreadedDiscussions,
    ClockDisplay,
    TeammateNameDisplay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollapsedThreadsPolicy {
    Disabled,
    DefaultOff,
    DefaultOn,
    AlwaysOn,
}

impl CollapsedThreadsPolicy {
    pub fn from_config(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "disabled" => Self::Disabled,
            "default_on" => Self::DefaultOn,
            "always_on" => Self::AlwaysOn,
            _ => Self::DefaultOff,
        }
    }

    pub fn allows_user_preference(self) -> bool {
        matches!(self, Self::DefaultOff | Self::DefaultOn)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeammateNameDisplay {
    Username,
    NicknameFullName,
    FullName,
}

impl TeammateNameDisplay {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "username" => Some(Self::Username),
            "nickname_full_name" => Some(Self::NicknameFullName),
            "full_name" => Some(Self::FullName),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Username => "username",
            Self::NicknameFullName => "nickname_full_name",
            Self::FullName => "full_name",
        }
    }

    pub fn summary_label(self) -> &'static str {
        match self {
            Self::Username => "Show username",
            Self::NicknameFullName => {
                "Show nickname if one exists, otherwise show first and last name"
            }
            Self::FullName => "Show first and last name",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplaySettings {
    pub collapsed_reply_threads: bool,
    pub show_collapsed_reply_threads: bool,
    pub use_military_time: bool,
    pub teammate_name_display: TeammateNameDisplay,
    pub teammate_name_display_locked: bool,
}

fn find_display_pref<'a>(preferences: &'a [Preference], name: &str) -> Option<&'a str> {
    preferences
        .iter()
        .find(|p| p.category == DISPLAY_SETTINGS_CATEGORY && p.name == name)
        .map(|p| p.value.as_str())
}

impl DisplaySettings {
    pub fn resolve(
        preferences: &[Preference],
        config: &ServerClientConfig,
        license: &ClientLicense,
    ) -> Self {
        let crt_policy = CollapsedThreadsPolicy::from_config(&config.collapsed_threads);
        let show_collapsed_reply_threads = crt_policy.allows_user_preference();
        let collapsed_reply_threads = match crt_policy {
            CollapsedThreadsPolicy::Disabled => false,
            CollapsedThreadsPolicy::AlwaysOn => true,
            CollapsedThreadsPolicy::DefaultOn => {
                match find_display_pref(preferences, PREF_COLLAPSED_REPLY_THREADS) {
                    Some("off" | "false") => false,
                    Some("on" | "true") => true,
                    _ => true,
                }
            }
            CollapsedThreadsPolicy::DefaultOff => {
                matches!(
                    find_display_pref(preferences, PREF_COLLAPSED_REPLY_THREADS),
                    Some("on" | "true")
                )
            }
        };

        let use_military_time =
            find_display_pref(preferences, PREF_USE_MILITARY_TIME) == Some("true");

        let server_name_default = TeammateNameDisplay::parse(&config.teammate_name_display)
            .unwrap_or(TeammateNameDisplay::Username);
        let teammate_name_display_locked = config.lock_teammate_name_display == "true"
            && license.lock_teammate_name_display == "true";
        let teammate_name_display = if teammate_name_display_locked {
            server_name_default
        } else {
            find_display_pref(preferences, PREF_NAME_FORMAT)
                .and_then(TeammateNameDisplay::parse)
                .unwrap_or(server_name_default)
        };

        Self {
            collapsed_reply_threads,
            show_collapsed_reply_threads,
            use_military_time,
            teammate_name_display,
            teammate_name_display_locked,
        }
    }

    pub fn collapsed_reply_threads_summary(&self) -> &'static str {
        if self.collapsed_reply_threads {
            "On"
        } else {
            "Off"
        }
    }

    pub fn clock_display_summary(&self) -> &'static str {
        if self.use_military_time {
            "24-hour clock (example: 16:00)"
        } else {
            "12-hour clock (example: 4:00 PM)"
        }
    }

    pub fn teammate_name_display_summary(&self) -> &'static str {
        self.teammate_name_display.summary_label()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplaySectionDraft {
    ThreadedDiscussions(bool),
    ClockDisplay(bool),
    TeammateNameDisplay(TeammateNameDisplay),
}

impl DisplaySectionDraft {
    pub fn section(&self) -> DisplaySection {
        match self {
            Self::ThreadedDiscussions(_) => DisplaySection::ThreadedDiscussions,
            Self::ClockDisplay(_) => DisplaySection::ClockDisplay,
            Self::TeammateNameDisplay(_) => DisplaySection::TeammateNameDisplay,
        }
    }

    pub fn to_preferences(&self, user_id: &str) -> Vec<Preference> {
        let (name, value) = match self {
            Self::ThreadedDiscussions(enabled) => (
                PREF_COLLAPSED_REPLY_THREADS,
                if *enabled { "on" } else { "off" },
            ),
            Self::ClockDisplay(military) => (
                PREF_USE_MILITARY_TIME,
                if *military { "true" } else { "false" },
            ),
            Self::TeammateNameDisplay(fmt) => (PREF_NAME_FORMAT, fmt.as_str()),
        };

        vec![Preference {
            user_id: user_id.to_string(),
            category: DISPLAY_SETTINGS_CATEGORY.to_string(),
            name: name.to_string(),
            value: value.to_string(),
        }]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreferenceBackupEntry {
    pub category: String,
    pub name: String,
    pub previous: Option<Preference>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPreferenceSave {
    pub section: DisplaySection,
    pub payload: Vec<Preference>,
    pub backup: Vec<PreferenceBackupEntry>,
}

pub fn apply_optimistic_preferences(
    preferences: &mut Vec<Preference>,
    section: DisplaySection,
    payload: Vec<Preference>,
) -> PendingPreferenceSave {
    let mut backup = Vec::with_capacity(payload.len());
    for pref in &payload {
        if let Some(existing) = preferences
            .iter_mut()
            .find(|p| p.category == pref.category && p.name == pref.name)
        {
            backup.push(PreferenceBackupEntry {
                category: pref.category.clone(),
                name: pref.name.clone(),
                previous: Some(existing.clone()),
            });
            *existing = pref.clone();
        } else {
            backup.push(PreferenceBackupEntry {
                category: pref.category.clone(),
                name: pref.name.clone(),
                previous: None,
            });
            preferences.push(pref.clone());
        }
    }

    PendingPreferenceSave {
        section,
        payload,
        backup,
    }
}

pub fn rollback_preferences(preferences: &mut Vec<Preference>, pending: &PendingPreferenceSave) {
    for entry in &pending.backup {
        preferences.retain(|p| !(p.category == entry.category && p.name == entry.name));
        if let Some(prev) = &entry.previous {
            preferences.push(prev.clone());
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSettingsModalState {
    pub active_tab: UserSettingsTab,
    pub expanded_section: Option<DisplaySection>,
    pub draft: Option<DisplaySectionDraft>,
    pub is_refreshing: bool,
    pub is_saving: bool,
    pub error: Option<String>,
}

impl UserSettingsModalState {
    pub fn open() -> Self {
        Self {
            active_tab: UserSettingsTab::Display,
            expanded_section: None,
            draft: None,
            is_refreshing: true,
            is_saving: false,
            error: None,
        }
    }

    pub fn finish_refresh(&mut self, error: Option<String>) {
        self.is_refreshing = false;
        if let Some(err) = error {
            self.error = Some(err);
        }
    }

    pub fn begin_edit(&mut self, section: DisplaySection, resolved: &DisplaySettings) -> bool {
        if self.is_saving {
            return false;
        }
        let draft = match section {
            DisplaySection::ThreadedDiscussions => {
                if !resolved.show_collapsed_reply_threads {
                    return false;
                }
                DisplaySectionDraft::ThreadedDiscussions(resolved.collapsed_reply_threads)
            }
            DisplaySection::ClockDisplay => {
                DisplaySectionDraft::ClockDisplay(resolved.use_military_time)
            }
            DisplaySection::TeammateNameDisplay => {
                if resolved.teammate_name_display_locked {
                    return false;
                }
                DisplaySectionDraft::TeammateNameDisplay(resolved.teammate_name_display)
            }
        };

        self.error = None;
        self.expanded_section = Some(section);
        self.draft = Some(draft);
        true
    }

    pub fn set_draft(&mut self, draft: DisplaySectionDraft) {
        self.error = None;
        self.expanded_section = Some(draft.section());
        self.draft = Some(draft);
    }

    pub fn cancel_edit(&mut self) {
        self.error = None;
        self.expanded_section = None;
        self.draft = None;
    }

    pub fn prepare_save(
        &mut self,
        user_id: &str,
        resolved: &DisplaySettings,
        preferences: &mut Vec<Preference>,
    ) -> Option<PendingPreferenceSave> {
        if self.is_saving {
            return None;
        }
        let draft = self.draft.take()?;
        let section = draft.section();
        let allowed = match section {
            DisplaySection::ThreadedDiscussions => resolved.show_collapsed_reply_threads,
            DisplaySection::ClockDisplay => true,
            DisplaySection::TeammateNameDisplay => !resolved.teammate_name_display_locked,
        };
        if !allowed {
            self.expanded_section = None;
            return None;
        }

        let payload = draft.to_preferences(user_id);
        let pending = apply_optimistic_preferences(preferences, section, payload);
        self.expanded_section = None;
        self.is_saving = true;
        self.error = None;
        Some(pending)
    }

    pub fn finish_save_ok(&mut self) {
        self.is_saving = false;
    }

    pub fn finish_save_err(
        &mut self,
        err: String,
        preferences: &mut Vec<Preference>,
        pending: &PendingPreferenceSave,
    ) {
        self.is_saving = false;
        self.error = Some(err);
        rollback_preferences(preferences, pending);
    }
}

fn render_radio_option(
    id: impl Into<SharedString>,
    label: &str,
    selected: bool,
    on_select: impl Fn(&mut LoginApp, &mut Context<LoginApp>) + 'static,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    div()
        .id(id.into())
        .h_flex()
        .w_full()
        .items_center()
        .gap_2p5()
        .px_2p5()
        .py_2()
        .rounded(px(6.))
        .border_1()
        .border_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().border
        })
        .bg(if selected {
            cx.theme().accent
        } else {
            cx.theme().background
        })
        .cursor_pointer()
        .hover(|s| s.bg(cx.theme().secondary_hover))
        .on_click(cx.listener(move |this, _, _, cx| {
            on_select(this, cx);
        }))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded_full()
                .border_1()
                .border_color(if selected {
                    cx.theme().primary
                } else {
                    cx.theme().muted_foreground
                })
                .when(selected, |this| {
                    this.child(div().size(px(8.)).rounded_full().bg(cx.theme().primary))
                }),
        )
        .child(
            Label::new(label.to_string())
                .text_sm()
                .text_color(cx.theme().foreground),
        )
        .into_any_element()
}

fn render_setting_section(
    section: DisplaySection,
    title: &str,
    summary: &str,
    description: &str,
    locked_notice: Option<&str>,
    modal: &UserSettingsModalState,
    options: Vec<AnyElement>,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_expanded = modal.expanded_section == Some(section);
    let key = match section {
        DisplaySection::ThreadedDiscussions => "crt",
        DisplaySection::ClockDisplay => "clock",
        DisplaySection::TeammateNameDisplay => "name",
    };

    if !is_expanded {
        return div()
            .id(SharedString::from(format!("settings-row-{key}")))
            .h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_4()
            .px_4()
            .py_3p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        Label::new(title.to_string())
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground),
                    )
                    .child(
                        Label::new(summary.to_string())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .when_some(locked_notice, |this, notice| {
                        this.child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_1p5()
                                .pt_0p5()
                                .child(icon(
                                    AssetIconName::Lock,
                                    12.,
                                    cx.theme().muted_foreground,
                                    cx,
                                ))
                                .child(
                                    Label::new(notice.to_string())
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                    }),
            )
            .when(locked_notice.is_none(), |this| {
                this.child(
                    Button::new(SharedString::from(format!("settings-edit-{key}")))
                        .small()
                        .ghost()
                        .label("Edit")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_display_settings_section(section, cx);
                        })),
                )
            })
            .into_any_element();
    }

    div()
        .id(SharedString::from(format!("settings-editor-{key}")))
        .v_flex()
        .w_full()
        .gap_3()
        .p_4()
        .bg(cx.theme().secondary)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            Label::new(title.to_string())
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground),
        )
        .child(div().v_flex().w_full().gap_2().children(options))
        .child(
            Label::new(description.to_string())
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .pt_1()
                .child(
                    Button::new(SharedString::from(format!("settings-save-{key}")))
                        .small()
                        .primary()
                        .disabled(modal.is_saving)
                        .label(if modal.is_saving { "Saving..." } else { "Save" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save_display_settings_section(cx);
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("settings-cancel-{key}")))
                        .small()
                        .ghost()
                        .disabled(modal.is_saving)
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_display_settings_edit(cx);
                        })),
                ),
        )
        .into_any_element()
}

pub fn render_user_settings_modal(
    app: &LoginApp,
    modal: &UserSettingsModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let resolved = app.display_settings();

    let mut sections: Vec<AnyElement> = Vec::new();
    if resolved.show_collapsed_reply_threads {
        let current = match modal.draft {
            Some(DisplaySectionDraft::ThreadedDiscussions(val)) => val,
            _ => resolved.collapsed_reply_threads,
        };
        let options = vec![
            render_radio_option(
                "settings-crt-on",
                "On",
                current,
                |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::ThreadedDiscussions(true),
                        cx,
                    );
                },
                cx,
            ),
            render_radio_option(
                "settings-crt-off",
                "Off",
                !current,
                |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::ThreadedDiscussions(false),
                        cx,
                    );
                },
                cx,
            ),
        ];
        sections.push(render_setting_section(
            DisplaySection::ThreadedDiscussions,
            "Threaded Discussions",
            resolved.collapsed_reply_threads_summary(),
            "When enabled, reply messages are collapsed into threads and hidden from the main channel stream.",
            None,
            modal,
            options,
            cx,
        ));
    }

    {
        let current = match modal.draft {
            Some(DisplaySectionDraft::ClockDisplay(val)) => val,
            _ => resolved.use_military_time,
        };
        let options = vec![
            render_radio_option(
                "settings-clock-12h",
                "12-hour clock (example: 4:00 PM)",
                !current,
                |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::ClockDisplay(false),
                        cx,
                    );
                },
                cx,
            ),
            render_radio_option(
                "settings-clock-24h",
                "24-hour clock (example: 16:00)",
                current,
                |this, cx| {
                    this.update_display_settings_draft(DisplaySectionDraft::ClockDisplay(true), cx);
                },
                cx,
            ),
        ];
        sections.push(render_setting_section(
            DisplaySection::ClockDisplay,
            "Clock Display",
            resolved.clock_display_summary(),
            "Select how you prefer time displayed across messages, threads, and search results.",
            None,
            modal,
            options,
            cx,
        ));
    }

    {
        let current = match modal.draft {
            Some(DisplaySectionDraft::TeammateNameDisplay(val)) => val,
            _ => resolved.teammate_name_display,
        };
        let options = vec![
            render_radio_option(
                "settings-name-username",
                TeammateNameDisplay::Username.summary_label(),
                current == TeammateNameDisplay::Username,
                |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::TeammateNameDisplay(TeammateNameDisplay::Username),
                        cx,
                    );
                },
                cx,
            ),
            render_radio_option(
                "settings-name-nickname",
                TeammateNameDisplay::NicknameFullName.summary_label(),
                current == TeammateNameDisplay::NicknameFullName,
                |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::TeammateNameDisplay(
                            TeammateNameDisplay::NicknameFullName,
                        ),
                        cx,
                    );
                },
                cx,
            ),
            render_radio_option(
                "settings-name-full",
                TeammateNameDisplay::FullName.summary_label(),
                current == TeammateNameDisplay::FullName,
                |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::TeammateNameDisplay(TeammateNameDisplay::FullName),
                        cx,
                    );
                },
                cx,
            ),
        ];
        let locked_notice = resolved
            .teammate_name_display_locked
            .then_some("Managed by your system administrator");
        sections.push(render_setting_section(
            DisplaySection::TeammateNameDisplay,
            "Teammate Name Display",
            resolved.teammate_name_display_summary(),
            "Set how names appear in post headers, direct messages, and search results.",
            locked_notice,
            modal,
            options,
            cx,
        ));
    }

    div()
        .id("user-settings-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000066))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_user_settings(cx);
            }),
        )
        .child(
            div()
                .id("user-settings-modal-card")
                .v_flex()
                .w(px(760.))
                .h(px(560.))
                .max_w(px(760.))
                .max_h(px(560.))
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .shadow_lg()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .h(px(52.))
                        .px_4()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .child(icon(
                                    AssetIconName::Settings,
                                    16.,
                                    cx.theme().foreground,
                                    cx,
                                ))
                                .child(
                                    Label::new("User Settings")
                                        .text_base()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground),
                                )
                                .when(modal.is_refreshing, |this| {
                                    this.child(
                                        Label::new("Refreshing...")
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id("user-settings-close-btn")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(28.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                .child(icon(AssetIconName::X, 15., cx.theme().muted_foreground, cx))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_user_settings(cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(
                            div()
                                .v_flex()
                                .w(px(190.))
                                .h_full()
                                .p_2()
                                .gap_1()
                                .bg(cx.theme().secondary)
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .child(
                                    div()
                                        .id("user-settings-tab-display")
                                        .h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .when(modal.active_tab == UserSettingsTab::Display, |s| {
                                            s.bg(cx.theme().accent)
                                        })
                                        .child(icon(
                                            AssetIconName::Monitor,
                                            15.,
                                            cx.theme().foreground,
                                            cx,
                                        ))
                                        .child(
                                            Label::new("Display")
                                                .text_sm()
                                                .font_medium()
                                                .text_color(cx.theme().foreground),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .v_flex()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .child(
                                    div()
                                        .px_4()
                                        .py_3()
                                        .border_b_1()
                                        .border_color(cx.theme().border)
                                        .child(
                                            Label::new("Display Settings")
                                                .text_sm()
                                                .font_semibold()
                                                .text_color(cx.theme().foreground),
                                        ),
                                )
                                .when_some(modal.error.clone(), |this, err| {
                                    this.child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .mx_4()
                                            .mt_3()
                                            .px_3()
                                            .py_2()
                                            .rounded(px(6.))
                                            .border_1()
                                            .border_color(cx.theme().danger)
                                            .bg(cx.theme().secondary)
                                            .child(icon(
                                                AssetIconName::CircleAlert,
                                                14.,
                                                cx.theme().danger,
                                                cx,
                                            ))
                                            .child(
                                                Label::new(err)
                                                    .text_xs()
                                                    .text_color(cx.theme().danger),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .id("user-settings-display-scroll")
                                        .v_flex()
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .overflow_y_scrollbar()
                                        .children(sections),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mattermost::{ClientLicense, Preference, ServerClientConfig};

    fn pref(category: &str, name: &str, value: &str) -> Preference {
        Preference {
            user_id: "u1".to_string(),
            category: category.to_string(),
            name: name.to_string(),
            value: value.to_string(),
        }
    }

    #[test]
    fn display_settings_resolve_defaults_and_user_preferences() {
        let resolved_default = DisplaySettings::resolve(
            &[],
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(!resolved_default.collapsed_reply_threads);
        assert!(resolved_default.show_collapsed_reply_threads);
        assert!(!resolved_default.use_military_time);
        assert_eq!(
            resolved_default.teammate_name_display,
            TeammateNameDisplay::Username
        );
        assert!(!resolved_default.teammate_name_display_locked);

        let prefs = vec![
            pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_COLLAPSED_REPLY_THREADS,
                "on",
            ),
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME, "true"),
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_NAME_FORMAT, "full_name"),
        ];
        let resolved_custom = DisplaySettings::resolve(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(resolved_custom.collapsed_reply_threads);
        assert!(resolved_custom.show_collapsed_reply_threads);
        assert!(resolved_custom.use_military_time);
        assert_eq!(
            resolved_custom.teammate_name_display,
            TeammateNameDisplay::FullName
        );
    }

    #[test]
    fn display_settings_resolve_collapsed_threads_server_policies() {
        let on_pref = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_COLLAPSED_REPLY_THREADS,
            "on",
        )];
        let off_pref = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_COLLAPSED_REPLY_THREADS,
            "off",
        )];

        let disabled = ServerClientConfig {
            collapsed_threads: "disabled".to_string(),
            ..Default::default()
        };
        let resolved_disabled =
            DisplaySettings::resolve(&on_pref, &disabled, &ClientLicense::default());
        assert!(!resolved_disabled.show_collapsed_reply_threads);
        assert!(!resolved_disabled.collapsed_reply_threads);

        let always_on = ServerClientConfig {
            collapsed_threads: "always_on".to_string(),
            ..Default::default()
        };
        let resolved_always_on =
            DisplaySettings::resolve(&off_pref, &always_on, &ClientLicense::default());
        assert!(!resolved_always_on.show_collapsed_reply_threads);
        assert!(resolved_always_on.collapsed_reply_threads);

        let default_on = ServerClientConfig {
            collapsed_threads: "default_on".to_string(),
            ..Default::default()
        };
        let resolved_default_on_unset =
            DisplaySettings::resolve(&[], &default_on, &ClientLicense::default());
        assert!(resolved_default_on_unset.show_collapsed_reply_threads);
        assert!(resolved_default_on_unset.collapsed_reply_threads);

        let resolved_default_on_off =
            DisplaySettings::resolve(&off_pref, &default_on, &ClientLicense::default());
        assert!(resolved_default_on_off.show_collapsed_reply_threads);
        assert!(!resolved_default_on_off.collapsed_reply_threads);

        let default_off = ServerClientConfig {
            collapsed_threads: "default_off".to_string(),
            ..Default::default()
        };
        let resolved_default_off_unset =
            DisplaySettings::resolve(&[], &default_off, &ClientLicense::default());
        assert!(resolved_default_off_unset.show_collapsed_reply_threads);
        assert!(!resolved_default_off_unset.collapsed_reply_threads);

        let resolved_default_off_on =
            DisplaySettings::resolve(&on_pref, &default_off, &ClientLicense::default());
        assert!(resolved_default_off_on.show_collapsed_reply_threads);
        assert!(resolved_default_off_on.collapsed_reply_threads);
    }

    #[test]
    fn display_settings_resolve_teammate_name_default_and_admin_lock() {
        let config = ServerClientConfig {
            teammate_name_display: "nickname_full_name".to_string(),
            lock_teammate_name_display: "true".to_string(),
            ..Default::default()
        };
        let user_pref = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_NAME_FORMAT,
            "full_name",
        )];

        // Server default applies when user has no preference.
        let resolved_server_default =
            DisplaySettings::resolve(&[], &config, &ClientLicense::default());
        assert_eq!(
            resolved_server_default.teammate_name_display,
            TeammateNameDisplay::NicknameFullName
        );
        // Config lock alone (without license flag) does not lock.
        assert!(!resolved_server_default.teammate_name_display_locked);

        let resolved_unlocked_user =
            DisplaySettings::resolve(&user_pref, &config, &ClientLicense::default());
        assert!(!resolved_unlocked_user.teammate_name_display_locked);
        assert_eq!(
            resolved_unlocked_user.teammate_name_display,
            TeammateNameDisplay::FullName
        );

        // Config + license lock forces server setting and marks section locked.
        let locked_license = ClientLicense {
            is_licensed: "true".to_string(),
            lock_teammate_name_display: "true".to_string(),
        };
        let resolved_locked = DisplaySettings::resolve(&user_pref, &config, &locked_license);
        assert!(resolved_locked.teammate_name_display_locked);
        assert_eq!(
            resolved_locked.teammate_name_display,
            TeammateNameDisplay::NicknameFullName
        );
    }

    #[test]
    fn user_settings_modal_single_section_draft_and_immediate_revert() {
        let resolved = DisplaySettings::resolve(
            &[],
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        let mut modal = UserSettingsModalState::open();
        assert_eq!(modal.active_tab, UserSettingsTab::Display);
        assert_eq!(modal.expanded_section, None);
        assert_eq!(modal.draft, None);
        assert!(modal.is_refreshing);

        modal.finish_refresh(None);
        assert!(!modal.is_refreshing);
        assert_eq!(modal.error, None);

        assert!(modal.begin_edit(DisplaySection::ClockDisplay, &resolved));
        assert_eq!(modal.expanded_section, Some(DisplaySection::ClockDisplay));
        assert_eq!(modal.draft, Some(DisplaySectionDraft::ClockDisplay(false)));

        modal.set_draft(DisplaySectionDraft::ClockDisplay(true));
        assert_eq!(modal.draft, Some(DisplaySectionDraft::ClockDisplay(true)));

        // Expanding another section immediately discards the previous draft.
        assert!(modal.begin_edit(DisplaySection::TeammateNameDisplay, &resolved));
        assert_eq!(
            modal.expanded_section,
            Some(DisplaySection::TeammateNameDisplay)
        );
        assert_eq!(
            modal.draft,
            Some(DisplaySectionDraft::TeammateNameDisplay(
                TeammateNameDisplay::Username
            ))
        );

        // Cancel immediately discards the draft and collapses the section.
        modal.cancel_edit();
        assert_eq!(modal.expanded_section, None);
        assert_eq!(modal.draft, None);
    }

    #[test]
    fn user_settings_modal_blocks_editing_hidden_or_locked_sections() {
        let hidden_crt = ServerClientConfig {
            collapsed_threads: "always_on".to_string(),
            teammate_name_display: "username".to_string(),
            lock_teammate_name_display: "true".to_string(),
        };
        let locked_license = ClientLicense {
            is_licensed: "true".to_string(),
            lock_teammate_name_display: "true".to_string(),
        };
        let resolved = DisplaySettings::resolve(&[], &hidden_crt, &locked_license);

        let mut modal = UserSettingsModalState::open();
        assert!(!modal.begin_edit(DisplaySection::ThreadedDiscussions, &resolved));
        assert_eq!(modal.expanded_section, None);
        assert_eq!(modal.draft, None);

        assert!(!modal.begin_edit(DisplaySection::TeammateNameDisplay, &resolved));
        assert_eq!(modal.expanded_section, None);
        assert_eq!(modal.draft, None);
    }

    #[test]
    fn save_section_emits_surgical_payload_applies_optimistically_and_rolls_back_on_error() {
        let mut prefs = vec![
            pref("flagged_post", "p1", "true"),
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME, "false"),
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_NAME_FORMAT, "username"),
        ];
        let resolved = DisplaySettings::resolve(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.begin_edit(DisplaySection::ClockDisplay, &resolved));
        modal.set_draft(DisplaySectionDraft::ClockDisplay(true));

        let pending = modal
            .prepare_save("u1", &resolved, &mut prefs)
            .expect("save should produce pending payload");
        assert_eq!(pending.payload.len(), 1);
        assert_eq!(
            pending.payload[0],
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME, "true")
        );
        // Optimistic update applied immediately, section collapsed, saving true.
        assert_eq!(modal.expanded_section, None);
        assert_eq!(modal.draft, None);
        assert!(modal.is_saving);
        assert_eq!(
            prefs
                .iter()
                .find(|p| p.name == PREF_USE_MILITARY_TIME)
                .map(|p| p.value.as_str()),
            Some("true")
        );
        // Unrelated preferences remain untouched.
        assert_eq!(
            prefs
                .iter()
                .find(|p| p.category == "flagged_post" && p.name == "p1")
                .map(|p| p.value.as_str()),
            Some("true")
        );
        assert_eq!(
            prefs
                .iter()
                .find(|p| p.name == PREF_NAME_FORMAT)
                .map(|p| p.value.as_str()),
            Some("username")
        );

        // API error rolls back to previous value and records error.
        modal.finish_save_err("Server rejected".to_string(), &mut prefs, &pending);
        assert!(!modal.is_saving);
        assert_eq!(modal.error.as_deref(), Some("Server rejected"));
        assert_eq!(
            prefs
                .iter()
                .find(|p| p.name == PREF_USE_MILITARY_TIME)
                .map(|p| p.value.as_str()),
            Some("false")
        );
        assert_eq!(prefs.len(), 3);

        // Saving a previously absent key inserts it optimistically and rollback removes it.
        let resolved_after = DisplaySettings::resolve(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(modal.begin_edit(DisplaySection::ThreadedDiscussions, &resolved_after));
        modal.set_draft(DisplaySectionDraft::ThreadedDiscussions(true));
        let pending_crt = modal
            .prepare_save("u1", &resolved_after, &mut prefs)
            .expect("CRT save should produce pending payload");
        assert_eq!(
            pending_crt.payload,
            vec![pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_COLLAPSED_REPLY_THREADS,
                "on"
            )]
        );
        assert_eq!(prefs.len(), 4);
        modal.finish_save_err("Network error".to_string(), &mut prefs, &pending_crt);
        assert_eq!(prefs.len(), 3);
        assert!(!prefs.iter().any(|p| p.name == PREF_COLLAPSED_REPLY_THREADS));

        // Teammate name display emits only name_format.
        assert!(modal.begin_edit(DisplaySection::TeammateNameDisplay, &resolved_after));
        modal.set_draft(DisplaySectionDraft::TeammateNameDisplay(
            TeammateNameDisplay::FullName,
        ));
        let pending_name = modal
            .prepare_save("u1", &resolved_after, &mut prefs)
            .expect("Name format save should produce pending payload");
        assert_eq!(
            pending_name.payload,
            vec![pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_NAME_FORMAT,
                "full_name"
            )]
        );
        modal.finish_save_ok();
        assert!(!modal.is_saving);
    }
}
