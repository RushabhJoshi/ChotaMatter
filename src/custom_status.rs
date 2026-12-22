use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    label::Label,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use jiff::{SignedDuration, ToSpan as _, ZonedDateTime};

use crate::LoginApp;
use crate::chat::{emoji_display, render_emoji_glyph};
use crate::composer::{EmojiCategory, filter_emojis};
use crate::icons::icon;
use crate::mattermost::{CustomStatus, parse_recent_custom_statuses};

pub const DEFAULT_CUSTOM_STATUS_EMOJI: &str = "speech_balloon";
pub const CUSTOM_STATUS_TEXT_LIMIT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomStatusDuration {
    DontClear,
    ThirtyMinutes,
    OneHour,
    FourHours,
    Today,
    ThisWeek,
    DateAndTime,
}

impl CustomStatusDuration {
    pub const ALL: [Self; 7] = [
        Self::DontClear,
        Self::ThirtyMinutes,
        Self::OneHour,
        Self::FourHours,
        Self::Today,
        Self::ThisWeek,
        Self::DateAndTime,
    ];

    pub fn from_api_str(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("thirty_minutes") => Self::ThirtyMinutes,
            Some("one_hour") => Self::OneHour,
            Some("four_hours") => Self::FourHours,
            Some("today") => Self::Today,
            Some("this_week") => Self::ThisWeek,
            Some("date_and_time") | Some("custom_date_time") => Self::DateAndTime,
            _ => Self::DontClear,
        }
    }

    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::DontClear => "",
            Self::ThirtyMinutes => "thirty_minutes",
            Self::OneHour => "one_hour",
            Self::FourHours => "four_hours",
            Self::Today => "today",
            Self::ThisWeek => "this_week",
            Self::DateAndTime => "date_and_time",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DontClear => "Don't clear",
            Self::ThirtyMinutes => "30 minutes",
            Self::OneHour => "1 hour",
            Self::FourHours => "4 hours",
            Self::Today => "Today",
            Self::ThisWeek => "This week",
            Self::DateAndTime => "Choose date and time",
        }
    }

    pub fn calculate_expiry(
        self,
        now: &ZonedDateTime,
        custom_date: &str,
        custom_time: &str,
    ) -> Result<Option<jiff::Timestamp>, String> {
        match self {
            Self::DontClear => Ok(None),
            Self::ThirtyMinutes => {
                let target = now
                    .checked_add(SignedDuration::from_mins(30))
                    .map_err(|e| format!("Failed to compute expiry: {e}"))?;
                let rounded = zero_subminute(&target)?;
                Ok(Some(rounded.timestamp()))
            }
            Self::OneHour => {
                let target = now
                    .checked_add(SignedDuration::from_hours(1))
                    .map_err(|e| format!("Failed to compute expiry: {e}"))?;
                let rounded = zero_subminute(&target)?;
                Ok(Some(rounded.timestamp()))
            }
            Self::FourHours => {
                let target = now
                    .checked_add(SignedDuration::from_hours(4))
                    .map_err(|e| format!("Failed to compute expiry: {e}"))?;
                let rounded = zero_subminute(&target)?;
                Ok(Some(rounded.timestamp()))
            }
            Self::Today => {
                let tomorrow = now
                    .date()
                    .tomorrow()
                    .map_err(|e| format!("Failed to compute end of day: {e}"))?;
                let midnight = tomorrow
                    .at(0, 0, 0, 0)
                    .to_zoned_datetime(now.time_zone().clone())
                    .map_err(|e| format!("Failed to compute end of day: {e}"))?;
                Ok(Some(midnight.timestamp()))
            }
            Self::ThisWeek => {
                // End of week: Sunday 23:59:59 -> Monday 00:00:00 in user's local timezone.
                let days_from_monday = now.weekday().to_monday_zero_offset();
                let days_until_next_monday = 7 - days_from_monday;
                let next_monday = now
                    .date()
                    .checked_add(days_until_next_monday.days())
                    .map_err(|e| format!("Failed to compute end of week: {e}"))?;
                let end_of_week = next_monday
                    .at(0, 0, 0, 0)
                    .to_zoned_datetime(now.time_zone().clone())
                    .map_err(|e| format!("Failed to compute end of week: {e}"))?;
                Ok(Some(end_of_week.timestamp()))
            }
            Self::DateAndTime => {
                let date_trimmed = custom_date.trim();
                let time_trimmed = custom_time.trim();
                if date_trimmed.is_empty() || time_trimmed.is_empty() {
                    return Err("Enter both a date (YYYY-MM-DD) and time (HH:MM).".to_string());
                }
                let date: jiff::civil::Date = date_trimmed
                    .parse()
                    .map_err(|_| "Invalid date format. Use YYYY-MM-DD.".to_string())?;
                let time: jiff::civil::Time = time_trimmed
                    .parse()
                    .map_err(|_| "Invalid time format. Use HH:MM (24-hour).".to_string())?;
                let zoned = date
                    .to_datetime(time)
                    .to_zoned_datetime(now.time_zone().clone())
                    .map_err(|e| format!("Invalid date/time: {e}"))?;
                if zoned.timestamp() <= now.timestamp() {
                    return Err("Expiration time must be in the future.".to_string());
                }
                Ok(Some(zoned.timestamp()))
            }
        }
    }
}

fn zero_subminute(zoned: &ZonedDateTime) -> Result<ZonedDateTime, String> {
    zoned
        .datetime()
        .date()
        .at(zoned.hour(), zoned.minute(), 0, 0)
        .to_zoned_datetime(zoned.time_zone().clone())
        .map_err(|e| format!("Failed to normalize expiry time: {e}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomStatusPreset {
    pub emoji: &'static str,
    pub text: &'static str,
    pub duration: CustomStatusDuration,
}

pub const DEFAULT_CUSTOM_STATUS_PRESETS: [CustomStatusPreset; 5] = [
    CustomStatusPreset {
        emoji: "calendar",
        text: "In a meeting",
        duration: CustomStatusDuration::OneHour,
    },
    CustomStatusPreset {
        emoji: "hamburger",
        text: "Out for lunch",
        duration: CustomStatusDuration::ThirtyMinutes,
    },
    CustomStatusPreset {
        emoji: "sneezing_face",
        text: "Out sick",
        duration: CustomStatusDuration::Today,
    },
    CustomStatusPreset {
        emoji: "house",
        text: "Working from home",
        duration: CustomStatusDuration::Today,
    },
    CustomStatusPreset {
        emoji: "palm_tree",
        text: "On a vacation",
        duration: CustomStatusDuration::ThisWeek,
    },
];

pub fn filtered_presets(recents: &[CustomStatus]) -> Vec<CustomStatusPreset> {
    DEFAULT_CUSTOM_STATUS_PRESETS
        .iter()
        .filter(|preset| !recents.iter().any(|r| r.text == preset.text))
        .cloned()
        .collect()
}

pub fn truncate_to_char_limit(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

pub fn format_expiry_summary(status: &CustomStatus, now: &ZonedDateTime) -> Option<String> {
    let duration = CustomStatusDuration::from_api_str(status.duration.as_deref());
    if duration == CustomStatusDuration::DontClear {
        return None;
    }
    let raw = status.expires_at.as_deref()?.trim();
    if raw.is_empty() {
        return None;
    }
    let ts: jiff::Timestamp = raw.parse().ok()?;
    let zoned = ts.to_zoned_datetime(now.time_zone().clone());
    if zoned.date() == now.date() {
        Some(format!("Until {:02}:{:02}", zoned.hour(), zoned.minute()))
    } else {
        Some(format!(
            "Until {:04}-{:02}-{:02} {:02}:{:02}",
            zoned.year(),
            zoned.month(),
            zoned.day(),
            zoned.hour(),
            zoned.minute()
        ))
    }
}

#[derive(Debug, Clone)]
pub struct CustomStatusModalState {
    pub emoji: String,
    pub emoji_explicitly_set: bool,
    pub text: String,
    pub duration: CustomStatusDuration,
    pub custom_date: String,
    pub custom_time: String,
    pub emoji_picker_open: bool,
    pub emoji_query: String,
    pub emoji_category: Option<EmojiCategory>,
    pub expiry_menu_open: bool,
    pub has_active_status: bool,
    pub is_saving: bool,
    pub error: Option<String>,
}

impl CustomStatusModalState {
    pub fn open(active: Option<&CustomStatus>, now: &ZonedDateTime) -> Self {
        let default_custom = now
            .checked_add(SignedDuration::from_hours(1))
            .unwrap_or_else(|_| now.clone());
        let default_date = format!(
            "{:04}-{:02}-{:02}",
            default_custom.year(),
            default_custom.month(),
            default_custom.day()
        );
        let default_time = format!(
            "{:02}:{:02}",
            default_custom.hour(),
            default_custom.minute()
        );

        match active {
            Some(status) if !status.is_empty() => Self {
                emoji: if status.emoji.trim().is_empty() {
                    DEFAULT_CUSTOM_STATUS_EMOJI.to_string()
                } else {
                    status.emoji.clone()
                },
                emoji_explicitly_set: !status.emoji.trim().is_empty(),
                text: truncate_to_char_limit(&status.text, CUSTOM_STATUS_TEXT_LIMIT),
                duration: CustomStatusDuration::from_api_str(status.duration.as_deref()),
                custom_date: default_date,
                custom_time: default_time,
                emoji_picker_open: false,
                emoji_query: String::new(),
                emoji_category: None,
                expiry_menu_open: false,
                has_active_status: true,
                is_saving: false,
                error: None,
            },
            _ => Self {
                emoji: String::new(),
                emoji_explicitly_set: false,
                text: String::new(),
                duration: CustomStatusDuration::Today,
                custom_date: default_date,
                custom_time: default_time,
                emoji_picker_open: false,
                emoji_query: String::new(),
                emoji_category: None,
                expiry_menu_open: false,
                has_active_status: false,
                is_saving: false,
                error: None,
            },
        }
    }

    pub fn set_text(&mut self, next: &str) {
        self.text = truncate_to_char_limit(next, CUSTOM_STATUS_TEXT_LIMIT);
        self.error = None;
    }

    pub fn select_emoji(&mut self, emoji_name: &str) {
        self.emoji = emoji_name.trim().to_string();
        self.emoji_explicitly_set = !self.emoji.is_empty();
        self.emoji_picker_open = false;
        self.error = None;
    }

    pub fn clear_input(&mut self) {
        self.emoji.clear();
        self.emoji_explicitly_set = false;
        self.text.clear();
        self.duration = CustomStatusDuration::Today;
        self.error = None;
    }

    pub fn select_preset(&mut self, preset: &CustomStatusPreset) {
        self.emoji = preset.emoji.to_string();
        self.emoji_explicitly_set = true;
        self.text = truncate_to_char_limit(preset.text, CUSTOM_STATUS_TEXT_LIMIT);
        self.duration = preset.duration;
        self.expiry_menu_open = false;
        self.emoji_picker_open = false;
        self.error = None;
    }

    pub fn select_recent(&mut self, status: &CustomStatus) {
        self.emoji = if status.emoji.trim().is_empty() {
            DEFAULT_CUSTOM_STATUS_EMOJI.to_string()
        } else {
            status.emoji.clone()
        };
        self.emoji_explicitly_set = true;
        self.text = truncate_to_char_limit(&status.text, CUSTOM_STATUS_TEXT_LIMIT);
        self.duration = CustomStatusDuration::from_api_str(status.duration.as_deref());
        self.expiry_menu_open = false;
        self.emoji_picker_open = false;
        self.error = None;
    }

    pub fn effective_emoji(&self) -> &str {
        if !self.emoji.trim().is_empty() {
            self.emoji.trim()
        } else {
            DEFAULT_CUSTOM_STATUS_EMOJI
        }
    }

    pub fn remaining_chars(&self) -> usize {
        CUSTOM_STATUS_TEXT_LIMIT.saturating_sub(self.text.chars().count())
    }

    pub fn can_save(&self, now: &ZonedDateTime) -> bool {
        if self.is_saving {
            return false;
        }
        let has_content = !self.text.trim().is_empty() || self.emoji_explicitly_set;
        if !has_content || self.text.chars().count() > CUSTOM_STATUS_TEXT_LIMIT {
            return false;
        }
        if self.duration == CustomStatusDuration::DateAndTime
            && self
                .duration
                .calculate_expiry(now, &self.custom_date, &self.custom_time)
                .is_err()
        {
            return false;
        }
        true
    }

    pub fn build_payload(&self, now: &ZonedDateTime) -> Result<CustomStatus, String> {
        let trimmed_text = self.text.trim();
        if trimmed_text.is_empty() && !self.emoji_explicitly_set {
            return Err("Select an emoji or enter a status message.".to_string());
        }
        if self.text.chars().count() > CUSTOM_STATUS_TEXT_LIMIT {
            return Err(format!(
                "Custom status must be {CUSTOM_STATUS_TEXT_LIMIT} characters or fewer."
            ));
        }

        let expiry = self
            .duration
            .calculate_expiry(now, &self.custom_date, &self.custom_time)?;
        let emoji = self.effective_emoji().to_string();
        let duration_str = self.duration.as_api_str().to_string();

        Ok(CustomStatus::new(
            emoji,
            trimmed_text,
            Some(duration_str),
            expiry.map(|ts| ts.to_string()),
        ))
    }
}

pub fn render_custom_status_modal(
    app: &LoginApp,
    modal: &CustomStatusModalState,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let now = app.current_zoned_now();
    let recents = parse_recent_custom_statuses(&app.preferences);
    let presets = filtered_presets(&recents);
    let remaining = modal.remaining_chars();
    let can_save = modal.can_save(&now);
    let custom_emojis = &app.custom_emojis;
    let emoji_entries = if modal.emoji_picker_open {
        filter_emojis(&modal.emoji_query, modal.emoji_category, custom_emojis)
    } else {
        Vec::new()
    };
    let active_emoji_name = modal.effective_emoji().to_string();
    let active_emoji_is_custom = custom_emojis
        .iter()
        .any(|e| e.name.eq_ignore_ascii_case(&active_emoji_name));
    let active_emoji_glyph = if active_emoji_is_custom {
        format!(":{active_emoji_name}:")
    } else {
        emoji_display(&active_emoji_name)
    };
    let has_clearable_input = !modal.text.is_empty() || modal.emoji_explicitly_set;

    div()
        .id("custom-status-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.45))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_custom_status_modal(cx);
            }),
        )
        .child(
            div()
                .id("custom-status-modal-card")
                .v_flex()
                .w(px(520.))
                .max_w(px(520.))
                .max_h(px(620.))
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                // Header
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            Label::new("Set a custom status")
                                .text_base()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .child(
                            div()
                                .id("custom-status-close-btn")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(26.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                .child(icon(
                                    AssetIconName::Close,
                                    14.,
                                    cx.theme().muted_foreground,
                                    cx,
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_custom_status_modal(cx);
                                })),
                        ),
                )
                // Body
                .child(
                    div()
                        .v_flex()
                        .w_full()
                        .gap_3()
                        .p_4()
                        .overflow_y_scrollbar()
                        // Emoji + text input row
                        .child(
                            div()
                                .h_flex()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("custom-status-emoji-btn")
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(36.))
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(if modal.emoji_picker_open {
                                            cx.theme().primary
                                        } else {
                                            cx.theme().border
                                        })
                                        .bg(cx.theme().background)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(render_emoji_glyph(
                                            active_emoji_glyph,
                                            18.,
                                            active_emoji_is_custom,
                                            cx,
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(modal) = this.custom_status_modal.as_mut() {
                                                modal.emoji_picker_open = !modal.emoji_picker_open;
                                                modal.expiry_menu_open = false;
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&app.custom_status_text_input).small()),
                                )
                                .child(Label::new(format!("{remaining}")).text_xs().text_color(
                                    if remaining == 0 {
                                        cx.theme().danger
                                    } else {
                                        cx.theme().muted_foreground
                                    },
                                ))
                                .when(has_clearable_input, |this| {
                                    this.child(
                                        div()
                                            .id("custom-status-clear-input-btn")
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(26.))
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(cx.theme().secondary_hover))
                                            .child(icon(
                                                AssetIconName::Close,
                                                12.,
                                                cx.theme().muted_foreground,
                                                cx,
                                            ))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.clear_custom_status_input(window, cx);
                                            })),
                                    )
                                }),
                        )
                        // Inline emoji picker
                        .when(modal.emoji_picker_open, |this| {
                            this.child(
                                div()
                                    .id("custom-status-emoji-picker")
                                    .v_flex()
                                    .w_full()
                                    .gap_2()
                                    .p_2p5()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().background)
                                    .child(Input::new(&app.custom_status_emoji_query_input).small())
                                    .child(
                                        div()
                                            .h_flex()
                                            .flex_wrap()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .id("cs-emoji-cat-all")
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded(px(4.))
                                                    .cursor_pointer()
                                                    .bg(if modal.emoji_category.is_none() {
                                                        cx.theme().accent
                                                    } else {
                                                        cx.theme().secondary
                                                    })
                                                    .child(Label::new("All").text_xs())
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if let Some(m) =
                                                            this.custom_status_modal.as_mut()
                                                        {
                                                            m.emoji_category = None;
                                                            cx.notify();
                                                        }
                                                    })),
                                            )
                                            .children(EmojiCategory::ALL.into_iter().map(|cat| {
                                                let selected = modal.emoji_category == Some(cat);
                                                div()
                                                    .id(format!("cs-emoji-cat-{}", cat.label()))
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded(px(4.))
                                                    .cursor_pointer()
                                                    .bg(if selected {
                                                        cx.theme().accent
                                                    } else {
                                                        cx.theme().secondary
                                                    })
                                                    .child(Label::new(cat.label()).text_xs())
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(m) =
                                                            this.custom_status_modal.as_mut()
                                                        {
                                                            m.emoji_category = Some(cat);
                                                            cx.notify();
                                                        }
                                                    }))
                                            })),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .flex_wrap()
                                            .gap_1()
                                            .max_h(px(140.))
                                            .overflow_y_scrollbar()
                                            .children(emoji_entries.into_iter().take(48).map(
                                                |entry| {
                                                    let name = entry.name.clone();
                                                    div()
                                                        .id(format!("cs-emoji-pick-{name}"))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .size(px(28.))
                                                        .rounded(px(4.))
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                                        .child(render_emoji_glyph(
                                                            entry.glyph,
                                                            16.,
                                                            entry.is_custom,
                                                            cx,
                                                        ))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if let Some(m) = this
                                                                    .custom_status_modal
                                                                    .as_mut()
                                                                {
                                                                    m.select_emoji(&name);
                                                                    cx.notify();
                                                                }
                                                            },
                                                        ))
                                                },
                                            )),
                                    ),
                            )
                        })
                        // Clear after selector
                        .child(
                            div()
                                .v_flex()
                                .w_full()
                                .gap_1p5()
                                .child(
                                    Label::new("Clear after")
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    div()
                                        .id("custom-status-expiry-btn")
                                        .h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .px_3()
                                        .py_1p5()
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(cx.theme().border)
                                        .bg(cx.theme().background)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(
                                            Label::new(modal.duration.label())
                                                .text_sm()
                                                .text_color(cx.theme().foreground),
                                        )
                                        .child(icon(
                                            AssetIconName::ChevronDown,
                                            14.,
                                            cx.theme().muted_foreground,
                                            cx,
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(m) = this.custom_status_modal.as_mut() {
                                                m.expiry_menu_open = !m.expiry_menu_open;
                                                m.emoji_picker_open = false;
                                                cx.notify();
                                            }
                                        })),
                                )
                                .when(modal.expiry_menu_open, |this| {
                                    this.child(
                                        div()
                                            .v_flex()
                                            .w_full()
                                            .py_1()
                                            .rounded(px(6.))
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .bg(cx.theme().background)
                                            .children(CustomStatusDuration::ALL.into_iter().map(
                                                |dur| {
                                                    let selected = modal.duration == dur;
                                                    div()
                                                        .id(format!(
                                                            "cs-expiry-opt-{}",
                                                            dur.label()
                                                        ))
                                                        .h_flex()
                                                        .w_full()
                                                        .items_center()
                                                        .justify_between()
                                                        .px_3()
                                                        .py_1()
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                                        .child(
                                                            Label::new(dur.label())
                                                                .text_sm()
                                                                .text_color(cx.theme().foreground),
                                                        )
                                                        .when(selected, |row| {
                                                            row.child(icon(
                                                                AssetIconName::Check,
                                                                14.,
                                                                cx.theme().primary,
                                                                cx,
                                                            ))
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if let Some(m) = this
                                                                    .custom_status_modal
                                                                    .as_mut()
                                                                {
                                                                    m.duration = dur;
                                                                    m.expiry_menu_open = false;
                                                                    m.error = None;
                                                                    cx.notify();
                                                                }
                                                            },
                                                        ))
                                                },
                                            )),
                                    )
                                })
                                .when(
                                    modal.duration == CustomStatusDuration::DateAndTime,
                                    |this| {
                                        this.child(
                                            div()
                                                .h_flex()
                                                .w_full()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .v_flex()
                                                        .flex_1()
                                                        .gap_1()
                                                        .child(
                                                            Label::new("Date (YYYY-MM-DD)")
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                ),
                                                        )
                                                        .child(
                                                            Input::new(
                                                                &app.custom_status_date_input,
                                                            )
                                                            .small(),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .v_flex()
                                                        .flex_1()
                                                        .gap_1()
                                                        .child(
                                                            Label::new("Time (HH:MM)")
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                ),
                                                        )
                                                        .child(
                                                            Input::new(
                                                                &app.custom_status_time_input,
                                                            )
                                                            .small(),
                                                        ),
                                                ),
                                        )
                                    },
                                ),
                        )
                        // Recent custom statuses
                        .when(!recents.is_empty(), |this| {
                            this.child(
                                div()
                                    .v_flex()
                                    .w_full()
                                    .gap_1()
                                    .child(
                                        Label::new("RECENT")
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .children(recents.into_iter().enumerate().map(
                                        |(idx, recent)| {
                                            let emoji_name = if recent.emoji.trim().is_empty() {
                                                DEFAULT_CUSTOM_STATUS_EMOJI
                                            } else {
                                                recent.emoji.trim()
                                            };
                                            let is_custom = custom_emojis
                                                .iter()
                                                .any(|e| e.name.eq_ignore_ascii_case(emoji_name));
                                            let glyph = if is_custom {
                                                format!(":{emoji_name}:")
                                            } else {
                                                emoji_display(emoji_name)
                                            };
                                            let dur_label = CustomStatusDuration::from_api_str(
                                                recent.duration.as_deref(),
                                            )
                                            .label();
                                            let click_recent = recent.clone();
                                            let delete_recent = recent.clone();

                                            div()
                                                .id(format!("cs-recent-row-{idx}"))
                                                .h_flex()
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded(px(6.))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                                .child(
                                                    div()
                                                        .h_flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(render_emoji_glyph(
                                                            glyph, 16., is_custom, cx,
                                                        ))
                                                        .child(
                                                            Label::new(recent.text.clone())
                                                                .text_sm()
                                                                .text_color(cx.theme().foreground)
                                                                .truncate(),
                                                        )
                                                        .child(
                                                            Label::new(format!("— {dur_label}"))
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                ),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id(format!("cs-recent-delete-{idx}"))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .size(px(22.))
                                                        .rounded(px(4.))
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
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.remove_recent_custom_status(
                                                                    delete_recent.clone(),
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.select_recent_custom_status(
                                                            &click_recent,
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                        },
                                    )),
                            )
                        })
                        // Suggestions (filtered presets)
                        .when(!presets.is_empty(), |this| {
                            this.child(
                                div()
                                    .v_flex()
                                    .w_full()
                                    .gap_1()
                                    .child(
                                        Label::new("SUGGESTIONS")
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .children(presets.into_iter().enumerate().map(
                                        |(idx, preset)| {
                                            let glyph = emoji_display(preset.emoji);
                                            let click_preset = preset.clone();
                                            div()
                                                .id(format!("cs-preset-row-{idx}"))
                                                .h_flex()
                                                .w_full()
                                                .items_center()
                                                .gap_2()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded(px(6.))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                                .child(render_emoji_glyph(glyph, 16., false, cx))
                                                .child(
                                                    Label::new(preset.text)
                                                        .text_sm()
                                                        .text_color(cx.theme().foreground),
                                                )
                                                .child(
                                                    Label::new(format!(
                                                        "— {}",
                                                        preset.duration.label()
                                                    ))
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground),
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.select_custom_status_preset(
                                                            &click_preset,
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                        },
                                    )),
                            )
                        })
                        .when_some(modal.error.as_ref(), |this, err| {
                            this.child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(6.))
                                    .bg(cx.theme().danger.opacity(0.12))
                                    .child(
                                        Label::new(err.clone())
                                            .text_xs()
                                            .text_color(cx.theme().danger),
                                    ),
                            )
                        }),
                )
                // Footer
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(div().when(modal.has_active_status, |this| {
                            this.child(
                                Button::new("custom-status-clear-status-btn")
                                    .outline()
                                    .small()
                                    .label("Clear Status")
                                    .disabled(modal.is_saving)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_custom_status(cx);
                                    })),
                            )
                        }))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("custom-status-cancel-btn")
                                        .ghost()
                                        .small()
                                        .label("Cancel")
                                        .disabled(modal.is_saving)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_custom_status_modal(cx);
                                        })),
                                )
                                .child(
                                    Button::new("custom-status-save-btn")
                                        .primary()
                                        .small()
                                        .label(if modal.is_saving {
                                            "Saving..."
                                        } else {
                                            "Set Status"
                                        })
                                        .disabled(!can_save)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_custom_status(cx);
                                        })),
                                ),
                        ),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_now() -> ZonedDateTime {
        let ts: jiff::Timestamp = "2026-12-22T10:15:30Z".parse().unwrap();
        ts.to_zoned_datetime(jiff::tz::TimeZone::UTC)
    }

    #[test]
    fn custom_status_text_limit_and_default_speech_balloon_emoji() {
        let now = fixed_now();
        let mut state = CustomStatusModalState::open(None, &now);
        assert_eq!(state.duration, CustomStatusDuration::Today);
        assert!(!state.can_save(&now));

        let long_text = "a".repeat(120);
        state.set_text(&long_text);
        assert_eq!(state.text.chars().count(), 100);
        assert_eq!(state.remaining_chars(), 0);
        assert!(state.can_save(&now));

        let payload = state.build_payload(&now).unwrap();
        assert_eq!(payload.emoji, "speech_balloon");
        assert_eq!(payload.text.chars().count(), 100);
        assert_eq!(payload.duration.as_deref(), Some("today"));
        assert_eq!(payload.expires_at.as_deref(), Some("2026-12-23T00:00:00Z"));
    }

    #[test]
    fn presets_and_filtered_recents_management() {
        assert_eq!(DEFAULT_CUSTOM_STATUS_PRESETS.len(), 5);
        let recents = vec![
            CustomStatus::new("calendar", "In a meeting", Some("one_hour".into()), None),
            CustomStatus::new("house", "Working from home", Some("today".into()), None),
        ];
        let filtered = filtered_presets(&recents);
        assert_eq!(filtered.len(), 3);
        assert!(filtered.iter().all(|p| p.text != "In a meeting"));
        assert!(filtered.iter().all(|p| p.text != "Working from home"));

        let now = fixed_now();
        let mut state = CustomStatusModalState::open(None, &now);
        state.select_preset(&DEFAULT_CUSTOM_STATUS_PRESETS[1]);
        assert_eq!(state.emoji, "hamburger");
        assert_eq!(state.text, "Out for lunch");
        assert_eq!(state.duration, CustomStatusDuration::ThirtyMinutes);
    }

    #[test]
    fn clear_after_durations_and_custom_datetime_validation() {
        let now = fixed_now();

        assert_eq!(
            CustomStatusDuration::DontClear
                .calculate_expiry(&now, "", "")
                .unwrap(),
            None
        );
        assert_eq!(
            CustomStatusDuration::ThirtyMinutes
                .calculate_expiry(&now, "", "")
                .unwrap()
                .unwrap()
                .to_string(),
            "2026-12-22T10:45:00Z"
        );
        assert_eq!(
            CustomStatusDuration::OneHour
                .calculate_expiry(&now, "", "")
                .unwrap()
                .unwrap()
                .to_string(),
            "2026-12-22T11:15:00Z"
        );
        assert_eq!(
            CustomStatusDuration::FourHours
                .calculate_expiry(&now, "", "")
                .unwrap()
                .unwrap()
                .to_string(),
            "2026-12-22T14:15:00Z"
        );
        assert_eq!(
            CustomStatusDuration::Today
                .calculate_expiry(&now, "", "")
                .unwrap()
                .unwrap()
                .to_string(),
            "2026-12-23T00:00:00Z"
        );
        // 2026-12-22 is a Tuesday -> next Monday is 2026-12-28T00:00:00Z.
        assert_eq!(
            CustomStatusDuration::ThisWeek
                .calculate_expiry(&now, "", "")
                .unwrap()
                .unwrap()
                .to_string(),
            "2026-12-28T00:00:00Z"
        );

        // Past or invalid custom date/time must be rejected.
        assert!(
            CustomStatusDuration::DateAndTime
                .calculate_expiry(&now, "2026-12-22", "09:00")
                .is_err()
        );
        assert!(
            CustomStatusDuration::DateAndTime
                .calculate_expiry(&now, "bad-date", "12:00")
                .is_err()
        );
        assert_eq!(
            CustomStatusDuration::DateAndTime
                .calculate_expiry(&now, "2026-12-24", "15:30")
                .unwrap()
                .unwrap()
                .to_string(),
            "2026-12-24T15:30:00Z"
        );
    }
}
