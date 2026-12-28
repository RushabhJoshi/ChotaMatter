use std::ops::Range;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, rgb,
};

use crate::LoginApp;
use crate::chat::{format_file_size, render_emoji_glyph};
use crate::icons::icon;
use crate::mattermost::{CustomEmoji, FileInfo, PostPriorityMetadata};
use crate::zoom::rem;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerTarget {
    Channel { channel_id: String },
    Thread { channel_id: String, root_id: String },
}

impl ComposerTarget {
    pub fn channel_id(&self) -> &str {
        match self {
            Self::Channel { channel_id } | Self::Thread { channel_id, .. } => channel_id,
        }
    }

    pub fn root_id(&self) -> Option<&str> {
        match self {
            Self::Channel { .. } => None,
            Self::Thread { root_id, .. } => Some(root_id),
        }
    }

    pub fn draft_key(&self) -> String {
        match self {
            Self::Channel { channel_id } => format!("channel:{channel_id}"),
            Self::Thread { root_id, .. } => format!("thread:{root_id}"),
        }
    }

    pub fn is_thread(&self) -> bool {
        matches!(self, Self::Thread { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MessagePriorityLevel {
    #[default]
    Standard,
    Important,
    Urgent,
}

impl MessagePriorityLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Important => "Important",
            Self::Urgent => "Urgent",
        }
    }

    pub fn api_value(self) -> &'static str {
        match self {
            Self::Standard => "",
            Self::Important => "important",
            Self::Urgent => "urgent",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MessagePriorityState {
    pub level: MessagePriorityLevel,
    pub requested_ack: bool,
    pub persistent_notifications: bool,
}

impl MessagePriorityState {
    pub fn is_default(&self) -> bool {
        self.level == MessagePriorityLevel::Standard
            && !self.requested_ack
            && !self.persistent_notifications
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn to_post_metadata(&self) -> Option<PostPriorityMetadata> {
        if self.is_default() {
            return None;
        }
        Some(PostPriorityMetadata {
            priority: self.level.api_value().to_string(),
            requested_ack: self.requested_ack,
            persistent_notifications: self.level == MessagePriorityLevel::Urgent
                && self.persistent_notifications,
        })
    }
}

#[derive(Debug, Clone)]
pub enum AttachmentStatus {
    Uploading,
    Uploaded(FileInfo),
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct PendingAttachment {
    pub local_id: u64,
    pub filename: String,
    pub size_bytes: u64,
    pub status: AttachmentStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerTab {
    Emoji,
    Gif,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerPopover {
    Priority,
    EmojiGif(PickerTab),
}

#[derive(Debug, Clone, Default)]
pub struct ComposerDraft {
    pub text: String,
    pub priority: MessagePriorityState,
    pub attachments: Vec<PendingAttachment>,
    pub show_formatting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GifItem {
    pub id: String,
    pub title: String,
    pub url: String,
    pub preview_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmojiCategory {
    Smileys,
    Gestures,
    Hearts,
    Objects,
    Symbols,
}

impl EmojiCategory {
    pub const ALL: [Self; 5] = [
        Self::Smileys,
        Self::Gestures,
        Self::Hearts,
        Self::Objects,
        Self::Symbols,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Smileys => "Smileys",
            Self::Gestures => "Gestures",
            Self::Hearts => "Hearts",
            Self::Objects => "Objects",
            Self::Symbols => "Symbols",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiEntry {
    pub name: String,
    pub glyph: String,
    pub category: Option<EmojiCategory>,
    pub is_custom: bool,
}

pub struct ComposerState {
    pub input: Entity<TextareaState>,
    pub submit_on_enter: bool,
    pub show_formatting: bool,
    pub priority: MessagePriorityState,
    pub attachments: Vec<PendingAttachment>,
    pub active_popover: Option<ComposerPopover>,
    pub emoji_query_input: Entity<InputState>,
    pub emoji_query: String,
    pub emoji_category: Option<EmojiCategory>,
    pub gif_query_input: Entity<InputState>,
    pub gif_query: String,
    pub gif_url_input: Entity<InputState>,
    pub gif_results: Vec<GifItem>,
    pub gif_loading: bool,
    pub gif_error: Option<String>,
    pub is_sending: bool,
    pub error: Option<String>,
    pub next_attachment_id: u64,
}

impl ComposerState {
    pub fn new(placeholder: &str, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.to_string();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(placeholder)
                .auto_grow(1, 6)
                .submit_on_enter(true)
        });
        let emoji_query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search emojis..."));
        let gif_query_input = cx.new(|cx| {
            let placeholder = if has_giphy_api_key() {
                "Search Giphy or curated GIFs..."
            } else {
                "Search curated GIFs..."
            };
            InputState::new(window, cx).placeholder(placeholder)
        });
        let gif_url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Paste GIF URL (https://...)"));

        Self {
            input,
            submit_on_enter: true,
            show_formatting: true,
            priority: MessagePriorityState::default(),
            attachments: Vec::new(),
            active_popover: None,
            emoji_query_input,
            emoji_query: String::new(),
            emoji_category: None,
            gif_query_input,
            gif_query: String::new(),
            gif_url_input,
            gif_results: filter_curated_gifs(""),
            gif_loading: false,
            gif_error: None,
            is_sending: false,
            error: None,
            next_attachment_id: 1,
        }
    }

    pub fn has_uploading_attachments(&self) -> bool {
        self.attachments
            .iter()
            .any(|a| matches!(a.status, AttachmentStatus::Uploading))
    }

    pub fn uploaded_file_ids(&self) -> Vec<String> {
        self.attachments
            .iter()
            .filter_map(|a| match &a.status {
                AttachmentStatus::Uploaded(info) => Some(info.id.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn can_send(&self, cx: &App) -> bool {
        if self.is_sending || self.has_uploading_attachments() {
            return false;
        }
        let has_text = !self.input.read(cx).value().trim().is_empty();
        let has_uploaded = !self.uploaded_file_ids().is_empty();
        has_text || has_uploaded
    }

    pub fn alloc_attachment_id(&mut self) -> u64 {
        let id = self.next_attachment_id;
        self.next_attachment_id += 1;
        id
    }

    pub fn to_draft(&self, cx: &App) -> ComposerDraft {
        ComposerDraft {
            text: self.input.read(cx).value().to_string(),
            priority: self.priority.clone(),
            attachments: self.attachments.clone(),
            show_formatting: self.show_formatting,
        }
    }

    pub fn apply_draft(&mut self, draft: Option<ComposerDraft>, window: &mut Window, cx: &mut App) {
        self.active_popover = None;
        self.error = None;
        self.is_sending = false;
        match draft {
            Some(d) => {
                self.input
                    .update(cx, |state, cx| state.set_value(d.text, window, cx));
                self.priority = d.priority;
                self.attachments = d.attachments;
                self.show_formatting = d.show_formatting;
            }
            None => {
                self.input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.priority.reset();
                self.attachments.clear();
            }
        }
    }

    pub fn clear_after_send(&mut self, window: &mut Window, cx: &mut App) {
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.priority.reset();
        self.attachments.clear();
        self.active_popover = None;
        self.error = None;
        self.is_sending = false;
    }

    pub fn insert_text_at_cursor(&mut self, snippet: &str, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |state, cx| {
            state.insert(snippet, window, cx);
            state.focus(window, cx);
        });
    }

    pub fn apply_format(&mut self, action: FormatAction, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |state, cx| {
            let current = state.value().to_string();
            let sel = state.selected_range();
            let (updated, new_sel) = apply_markdown_format(&current, sel, action);
            state.set_value(updated, window, cx);
            state.set_selected_range(new_sel, cx);
            state.focus(window, cx);
        });
    }

    pub fn handle_shift_enter(&mut self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |state, cx| {
            let current = state.value().to_string();
            let sel = state.selected_range();
            if let Some((updated, new_sel)) = continue_list_on_shift_enter(&current, sel.start) {
                state.set_value(updated, window, cx);
                state.set_selected_range(new_sel, cx);
            }
        });
    }

    pub fn sync_submit_on_enter(
        &mut self,
        mode: crate::settings::SendOnCtrlEnterMode,
        cx: &mut App,
    ) {
        let should_submit = {
            let state = self.input.read(cx);
            let text = state.value().to_string();
            let cursor = state.cursor();
            should_submit_on_plain_enter(&text, cursor, mode)
        };
        if self.submit_on_enter != should_submit {
            self.submit_on_enter = should_submit;
            self.input.update(cx, |state, cx| {
                state.set_submit_on_enter(should_submit, cx);
            });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerEnterKey {
    Enter,
    ShiftEnter,
    CtrlOrCmdEnter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerKeyDecision {
    Submit { updated_text: Option<String> },
    InsertNewline { continue_list: bool },
}

pub fn is_caret_in_code_block(text: &str, cursor: usize) -> bool {
    let cursor = clamp_range_to_char_bounds(text, cursor..cursor).start;
    text[..cursor].matches("```").count() % 2 == 1
}

pub fn should_submit_on_plain_enter(
    text: &str,
    cursor: usize,
    mode: crate::settings::SendOnCtrlEnterMode,
) -> bool {
    match mode {
        crate::settings::SendOnCtrlEnterMode::On => false,
        crate::settings::SendOnCtrlEnterMode::CodeBlocksOnly => {
            !is_caret_in_code_block(text, cursor)
        }
        crate::settings::SendOnCtrlEnterMode::Off => true,
    }
}

pub fn resolve_composer_key_action(
    text: &str,
    cursor: usize,
    key: ComposerEnterKey,
    mode: crate::settings::SendOnCtrlEnterMode,
) -> ComposerKeyDecision {
    match key {
        ComposerEnterKey::ShiftEnter => ComposerKeyDecision::InsertNewline {
            continue_list: true,
        },
        ComposerEnterKey::Enter => {
            if should_submit_on_plain_enter(text, cursor, mode) {
                ComposerKeyDecision::Submit { updated_text: None }
            } else {
                ComposerKeyDecision::InsertNewline {
                    continue_list: false,
                }
            }
        }
        ComposerEnterKey::CtrlOrCmdEnter => {
            let updated_text = if mode == crate::settings::SendOnCtrlEnterMode::CodeBlocksOnly
                && is_caret_in_code_block(text, cursor)
                && text.matches("```").count() % 2 == 1
                && text.contains('\n')
                && text
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .is_some_and(|last| !last.contains("```"))
            {
                if text.ends_with('\n') {
                    Some(format!("{text}```"))
                } else {
                    Some(format!("{text}\n```"))
                }
            } else {
                None
            };
            ComposerKeyDecision::Submit { updated_text }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatAction {
    Bold,
    Italic,
    Strikethrough,
    Heading,
    Code,
    Link,
    BulletedList,
    NumberedList,
    Quote,
}

fn clamp_range_to_char_bounds(text: &str, range: Range<usize>) -> Range<usize> {
    let len = text.len();
    let mut start = range.start.min(len);
    let mut end = range.end.min(len);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    while end < len && !text.is_char_boundary(end) {
        end += 1;
    }
    if start > end {
        end = start;
    }
    start..end
}

fn wrap_inline(
    text: &str,
    range: Range<usize>,
    prefix: &str,
    suffix: &str,
    placeholder: &str,
) -> (String, Range<usize>) {
    let range = clamp_range_to_char_bounds(text, range);
    let before = &text[..range.start];
    let selected = &text[range.start..range.end];
    let after = &text[range.end..];

    if selected.is_empty() {
        let out = format!("{before}{prefix}{placeholder}{suffix}{after}");
        let sel_start = before.len() + prefix.len();
        let sel_end = sel_start + placeholder.len();
        (out, sel_start..sel_end)
    } else if selected.starts_with(prefix)
        && selected.ends_with(suffix)
        && selected.len() >= prefix.len() + suffix.len()
    {
        let inner = &selected[prefix.len()..selected.len() - suffix.len()];
        let out = format!("{before}{inner}{after}");
        let sel_start = before.len();
        let sel_end = sel_start + inner.len();
        (out, sel_start..sel_end)
    } else {
        let out = format!("{before}{prefix}{selected}{suffix}{after}");
        let sel_start = before.len() + prefix.len();
        let sel_end = sel_start + selected.len();
        (out, sel_start..sel_end)
    }
}

fn toggle_line_prefix(text: &str, range: Range<usize>, prefix: &str) -> (String, Range<usize>) {
    let range = clamp_range_to_char_bounds(text, range);
    let line_start = text[..range.start].rfind('\n').map_or(0, |idx| idx + 1);
    let line_end = text[range.end..]
        .find('\n')
        .map_or(text.len(), |idx| range.end + idx);

    let before = &text[..line_start];
    let block = &text[line_start..line_end];
    let after = &text[line_end..];

    let lines: Vec<&str> = block.split('\n').collect();
    let all_prefixed = lines
        .iter()
        .all(|line| line.is_empty() || line.starts_with(prefix));

    let transformed: Vec<String> = lines
        .iter()
        .map(|line| {
            if all_prefixed {
                line.strip_prefix(prefix).unwrap_or(line).to_string()
            } else if line.starts_with(prefix) {
                (*line).to_string()
            } else {
                format!("{prefix}{line}")
            }
        })
        .collect();

    let joined = transformed.join("\n");
    let out = format!("{before}{joined}{after}");
    let new_end = before.len() + joined.len();
    if range.is_empty() && lines.len() == 1 {
        (out, new_end..new_end)
    } else {
        (out, line_start..new_end)
    }
}

pub fn apply_markdown_format(
    text: &str,
    range: Range<usize>,
    action: FormatAction,
) -> (String, Range<usize>) {
    let range = clamp_range_to_char_bounds(text, range);
    match action {
        FormatAction::Bold => wrap_inline(text, range, "**", "**", "bold"),
        FormatAction::Italic => wrap_inline(text, range, "*", "*", "italic"),
        FormatAction::Strikethrough => wrap_inline(text, range, "~~", "~~", "strikethrough"),
        FormatAction::Heading => toggle_line_prefix(text, range, "### "),
        FormatAction::BulletedList => toggle_line_prefix(text, range, "- "),
        FormatAction::NumberedList => toggle_line_prefix(text, range, "1. "),
        FormatAction::Quote => toggle_line_prefix(text, range, "> "),
        FormatAction::Code => {
            let selected = &text[range.start..range.end];
            if selected.contains('\n') {
                let before = &text[..range.start];
                let after = &text[range.end..];
                let out = format!("{before}```\n{selected}\n```{after}");
                let sel_start = before.len() + 4;
                let sel_end = sel_start + selected.len();
                (out, sel_start..sel_end)
            } else {
                wrap_inline(text, range, "`", "`", "code")
            }
        }
        FormatAction::Link => {
            let before = &text[..range.start];
            let selected = &text[range.start..range.end];
            let after = &text[range.end..];
            let label = if selected.is_empty() {
                "text"
            } else {
                selected
            };
            let out = format!("{before}[{label}](url){after}");
            let url_start = before.len() + label.len() + 3;
            let url_end = url_start + 3;
            (out, url_start..url_end)
        }
    }
}

pub fn continue_list_on_shift_enter(text: &str, cursor: usize) -> Option<(String, Range<usize>)> {
    let cursor = clamp_range_to_char_bounds(text, cursor..cursor).start;
    let before_cursor = &text[..cursor];
    let before_nl = before_cursor.strip_suffix('\n')?;
    let prev_line_start = before_nl.rfind('\n').map_or(0, |idx| idx + 1);
    let prev_line = &before_nl[prev_line_start..];
    let after_cursor = &text[cursor..];

    let indent_len = prev_line
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    let indent = &prev_line[..indent_len];
    let rest = &prev_line[indent_len..];

    // Unordered list: "- ", "* ", "+ "
    for marker in ["- ", "* ", "+ "] {
        if let Some(content) = rest.strip_prefix(marker) {
            if content.trim().is_empty() {
                let out = format!("{}{after_cursor}", &text[..prev_line_start]);
                let pos = prev_line_start;
                return Some((out, pos..pos));
            }
            let next_prefix = format!("{indent}{marker}");
            let out = format!("{before_cursor}{next_prefix}{after_cursor}");
            let pos = cursor + next_prefix.len();
            return Some((out, pos..pos));
        }
    }

    // Ordered list: "<digits>. "
    let digit_count = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_count > 0
        && let Some(after_digits) = rest[digit_count..].strip_prefix(". ")
        && let Ok(num) = rest[..digit_count].parse::<u64>()
    {
        if after_digits.trim().is_empty() {
            let out = format!("{}{after_cursor}", &text[..prev_line_start]);
            let pos = prev_line_start;
            return Some((out, pos..pos));
        }
        let next_prefix = format!("{indent}{}. ", num + 1);
        let out = format!("{before_cursor}{next_prefix}{after_cursor}");
        let pos = cursor + next_prefix.len();
        return Some((out, pos..pos));
    }

    None
}

const BUILTIN_EMOJIS: &[(&str, &str, EmojiCategory)] = &[
    ("grinning", "😀", EmojiCategory::Smileys),
    ("smiley", "😃", EmojiCategory::Smileys),
    ("joy", "😂", EmojiCategory::Smileys),
    ("rofl", "🤣", EmojiCategory::Smileys),
    ("blush", "😊", EmojiCategory::Smileys),
    ("wink", "😉", EmojiCategory::Smileys),
    ("heart_eyes", "😍", EmojiCategory::Smileys),
    ("thinking", "🤔", EmojiCategory::Smileys),
    ("sunglasses", "😎", EmojiCategory::Smileys),
    ("partying_face", "🥳", EmojiCategory::Smileys),
    ("sweat_smile", "😅", EmojiCategory::Smileys),
    ("sob", "😭", EmojiCategory::Smileys),
    ("thumbsup", "👍", EmojiCategory::Gestures),
    ("thumbsdown", "👎", EmojiCategory::Gestures),
    ("clap", "👏", EmojiCategory::Gestures),
    ("raised_hands", "🙌", EmojiCategory::Gestures),
    ("pray", "🙏", EmojiCategory::Gestures),
    ("wave", "👋", EmojiCategory::Gestures),
    ("ok_hand", "👌", EmojiCategory::Gestures),
    ("muscle", "💪", EmojiCategory::Gestures),
    ("heart", "❤️", EmojiCategory::Hearts),
    ("orange_heart", "🧡", EmojiCategory::Hearts),
    ("yellow_heart", "💛", EmojiCategory::Hearts),
    ("green_heart", "💚", EmojiCategory::Hearts),
    ("blue_heart", "💙", EmojiCategory::Hearts),
    ("purple_heart", "💜", EmojiCategory::Hearts),
    ("sparkling_heart", "💖", EmojiCategory::Hearts),
    ("rocket", "🚀", EmojiCategory::Objects),
    ("tada", "🎉", EmojiCategory::Objects),
    ("birthday", "🎂", EmojiCategory::Objects),
    ("fire", "🔥", EmojiCategory::Objects),
    ("sparkles", "✨", EmojiCategory::Objects),
    ("bulb", "💡", EmojiCategory::Objects),
    ("wrench", "🔧", EmojiCategory::Objects),
    ("bug", "🐛", EmojiCategory::Objects),
    ("package", "📦", EmojiCategory::Objects),
    ("speech_balloon", "💬", EmojiCategory::Objects),
    ("calendar", "📅", EmojiCategory::Objects),
    ("hamburger", "🍔", EmojiCategory::Objects),
    ("house", "🏠", EmojiCategory::Objects),
    ("palm_tree", "🌴", EmojiCategory::Objects),
    ("sneezing_face", "🤧", EmojiCategory::Smileys),
    ("check", "✅", EmojiCategory::Symbols),
    ("x", "❌", EmojiCategory::Symbols),
    ("warning", "⚠️", EmojiCategory::Symbols),
    ("eyes", "👀", EmojiCategory::Symbols),
    ("100", "💯", EmojiCategory::Symbols),
    ("question", "❓", EmojiCategory::Symbols),
    ("exclamation", "❗", EmojiCategory::Symbols),
];

pub fn filter_emojis(
    query: &str,
    category: Option<EmojiCategory>,
    custom_emojis: &[CustomEmoji],
) -> Vec<EmojiEntry> {
    let q = query.trim().to_ascii_lowercase();
    let mut results: Vec<EmojiEntry> = BUILTIN_EMOJIS
        .iter()
        .filter(|(name, _, cat)| {
            category.is_none_or(|c| c == *cat) && (q.is_empty() || name.contains(&q))
        })
        .map(|(name, glyph, cat)| EmojiEntry {
            name: (*name).to_string(),
            glyph: (*glyph).to_string(),
            category: Some(*cat),
            is_custom: false,
        })
        .collect();

    if category.is_none() {
        for custom in custom_emojis {
            if custom.name.is_empty() {
                continue;
            }
            if q.is_empty() || custom.name.to_ascii_lowercase().contains(&q) {
                results.push(EmojiEntry {
                    name: custom.name.clone(),
                    glyph: format!(":{}:", custom.name),
                    category: None,
                    is_custom: true,
                });
            }
        }
    }

    results
}

const CURATED_GIFS: &[(&str, &str, &str, &str)] = &[
    (
        "ship-it",
        "Ship It",
        "https://media.giphy.com/media/143v0Z4767T15e/giphy.gif",
        "🚀 Ship It",
    ),
    (
        "thumbs-up",
        "Thumbs Up",
        "https://media.giphy.com/media/111ebonMs90YLu/giphy.gif",
        "👍 Thumbs Up",
    ),
    (
        "celebrate",
        "Celebration",
        "https://media.giphy.com/media/g9582DNuQppxC/giphy.gif",
        "🎉 Celebrate",
    ),
    (
        "mind-blown",
        "Mind Blown",
        "https://media.giphy.com/media/xT0xeJpnrWC4XWblEk/giphy.gif",
        "🤯 Mind Blown",
    ),
    (
        "applause",
        "Applause",
        "https://media.giphy.com/media/QTAVEex4ANH1pcdg16/giphy.gif",
        "👏 Applause",
    ),
    (
        "coffee",
        "Coffee Time",
        "https://media.giphy.com/media/3oriO04qxVReM5rJEA/giphy.gif",
        "☕ Coffee",
    ),
    (
        "facepalm",
        "Facepalm",
        "https://media.giphy.com/media/XsUtdIeJ0MWMo/giphy.gif",
        "🤦 Facepalm",
    ),
    (
        "high-five",
        "High Five",
        "https://media.giphy.com/media/3oEjHV0z8S7WM4MwnK/giphy.gif",
        "🙌 High Five",
    ),
];

pub fn filter_curated_gifs(query: &str) -> Vec<GifItem> {
    let q = query.trim().to_ascii_lowercase();
    CURATED_GIFS
        .iter()
        .filter(|(id, title, _, _)| {
            q.is_empty()
                || title.to_ascii_lowercase().contains(&q)
                || id.to_ascii_lowercase().contains(&q)
        })
        .map(|(id, title, url, preview_text)| GifItem {
            id: (*id).to_string(),
            title: (*title).to_string(),
            url: (*url).to_string(),
            preview_text: (*preview_text).to_string(),
        })
        .collect()
}

pub fn has_giphy_api_key() -> bool {
    std::env::var("GIPHY_API_KEY")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false)
}

#[derive(serde::Deserialize)]
struct GiphyResponse {
    #[serde(default)]
    data: Vec<GiphyGifObject>,
}

#[derive(serde::Deserialize)]
struct GiphyGifObject {
    id: String,
    #[serde(default)]
    title: String,
    images: GiphyImages,
}

#[derive(serde::Deserialize)]
struct GiphyImages {
    #[serde(default)]
    fixed_height: Option<GiphyImageVariant>,
    #[serde(default)]
    original: Option<GiphyImageVariant>,
}

#[derive(serde::Deserialize)]
struct GiphyImageVariant {
    #[serde(default)]
    url: String,
}

pub fn search_gifs(query: &str) -> Result<Vec<GifItem>, String> {
    let Ok(api_key) = std::env::var("GIPHY_API_KEY") else {
        return Ok(filter_curated_gifs(query));
    };
    let key = api_key.trim();
    if key.is_empty() {
        return Ok(filter_curated_gifs(query));
    }

    let trimmed = query.trim();
    let endpoint = if trimmed.is_empty() {
        format!("https://api.giphy.com/v1/gifs/trending?api_key={key}&limit=12&rating=g")
    } else {
        let encoded = trimmed.replace(' ', "+");
        format!("https://api.giphy.com/v1/gifs/search?api_key={key}&q={encoded}&limit=12&rating=g")
    };

    let mut response = ureq::get(&endpoint)
        .header("Accept", "application/json")
        .call()
        .map_err(|err| format!("GIF search failed: {err}"))?;

    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|err| format!("Failed to read GIF response: {err}"))?;
    let parsed: GiphyResponse =
        serde_json::from_str(&text).map_err(|err| format!("Invalid GIF response: {err}"))?;

    let items: Vec<GifItem> = parsed
        .data
        .into_iter()
        .filter_map(|gif| {
            let url = gif
                .images
                .fixed_height
                .as_ref()
                .map(|v| v.url.clone())
                .filter(|u| !u.is_empty())
                .or_else(|| gif.images.original.map(|v| v.url))
                .filter(|u| !u.is_empty())?;
            let title = if gif.title.trim().is_empty() {
                "GIF".to_string()
            } else {
                gif.title.trim().to_string()
            };
            Some(GifItem {
                id: gif.id,
                preview_text: format!("🎞️ {title}"),
                title,
                url,
            })
        })
        .collect();

    if items.is_empty() {
        Ok(filter_curated_gifs(query))
    } else {
        Ok(items)
    }
}

fn format_toolbar_button(
    id: impl Into<gpui_kit::SharedString>,
    icon_name: AssetIconName,
    target: ComposerTarget,
    action: FormatAction,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let icon_el = icon(icon_name, 14., cx.theme().muted_foreground, cx);
    div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_center()
        .size(rem(26.))
        .rounded(rem(5.))
        .cursor_pointer()
        .hover(|s| s.bg(cx.theme().secondary_hover))
        .child(icon_el)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_composer_format(&target, action, window, cx);
        }))
        .into_any_element()
}

fn render_formatting_toolbar(
    target: &ComposerTarget,
    id_prefix: &str,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let buttons = [
        ("bold", AssetIconName::Bold, FormatAction::Bold),
        ("italic", AssetIconName::Italic, FormatAction::Italic),
        (
            "strike",
            AssetIconName::Strikethrough,
            FormatAction::Strikethrough,
        ),
        ("heading", AssetIconName::Heading, FormatAction::Heading),
        ("code", AssetIconName::Code, FormatAction::Code),
        ("link", AssetIconName::Link, FormatAction::Link),
        ("bullet", AssetIconName::List, FormatAction::BulletedList),
        (
            "ordered",
            AssetIconName::ListOrdered,
            FormatAction::NumberedList,
        ),
        ("quote", AssetIconName::Quote, FormatAction::Quote),
    ];

    div()
        .h_flex()
        .w_full()
        .px_2p5()
        .py_1()
        .gap_0p5()
        .items_center()
        .border_b_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .children(buttons.into_iter().map(|(name, icon_name, action)| {
            format_toolbar_button(
                format!("{id_prefix}-fmt-{name}"),
                icon_name,
                target.clone(),
                action,
                cx,
            )
        }))
        .into_any_element()
}

fn render_priority_popover(
    state: &ComposerState,
    target: &ComposerTarget,
    id_prefix: &str,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let levels = [
        (
            MessagePriorityLevel::Standard,
            "Standard",
            "Regular notification behavior",
        ),
        (
            MessagePriorityLevel::Important,
            "Important",
            "Marks message with an Important badge",
        ),
        (
            MessagePriorityLevel::Urgent,
            "Urgent",
            "Highlights message urgently and supports persistent alerts",
        ),
    ];

    let show_ack = state.priority.level != MessagePriorityLevel::Standard;
    let show_persistent = state.priority.level == MessagePriorityLevel::Urgent;
    let ack_target = target.clone();
    let persistent_target = target.clone();
    let close_target = target.clone();

    div()
        .v_flex()
        .w(rem(280.))
        .p_3()
        .gap_2()
        .rounded(cx.theme().radius_lg)
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_lg()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    Label::new("Message Priority")
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .child(
                    div()
                        .id(gpui_kit::SharedString::from(format!(
                            "{id_prefix}-priority-close"
                        )))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(rem(20.))
                        .rounded(rem(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .child(icon(AssetIconName::X, 12., cx.theme().muted_foreground, cx))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_composer_popover(
                                &close_target,
                                ComposerPopover::Priority,
                                cx,
                            );
                        })),
                ),
        )
        .children(levels.into_iter().map(|(level, title, subtitle)| {
            let selected = state.priority.level == level;
            let row_target = target.clone();
            let accent = match level {
                MessagePriorityLevel::Standard => cx.theme().foreground,
                MessagePriorityLevel::Important => rgb(0x2563eb).into(),
                MessagePriorityLevel::Urgent => rgb(0xdc2626).into(),
            };
            div()
                .id(gpui_kit::SharedString::from(format!(
                    "{id_prefix}-prio-{}",
                    title.to_lowercase()
                )))
                .h_flex()
                .items_start()
                .gap_2()
                .px_2p5()
                .py_1p5()
                .rounded(rem(6.))
                .cursor_pointer()
                .when(selected, |s| s.bg(cx.theme().secondary))
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(
                    div()
                        .mt(rem(3.))
                        .size(rem(10.))
                        .rounded_full()
                        .border_1()
                        .border_color(if selected { accent } else { cx.theme().border })
                        .when(selected, |d| d.bg(accent)),
                )
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new(title)
                                .text_xs()
                                .font_semibold()
                                .text_color(accent),
                        )
                        .child(
                            Label::new(subtitle)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_composer_priority(&row_target, level, cx);
                }))
        }))
        .when(show_ack, |this| {
            let checked = state.priority.requested_ack;
            this.child(
                div()
                    .id(gpui_kit::SharedString::from(format!(
                        "{id_prefix}-prio-ack"
                    )))
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .pt_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .cursor_pointer()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(rem(15.))
                            .rounded(rem(4.))
                            .border_1()
                            .border_color(if checked {
                                cx.theme().primary
                            } else {
                                cx.theme().border
                            })
                            .when(checked, |d| {
                                d.bg(cx.theme().primary).child(icon(
                                    AssetIconName::Check,
                                    10.,
                                    cx.theme().primary_foreground,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        Label::new("Request acknowledgement")
                            .text_xs()
                            .text_color(cx.theme().foreground),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_composer_ack(&ack_target, cx);
                    })),
            )
        })
        .when(show_persistent, |this| {
            let checked = state.priority.persistent_notifications;
            this.child(
                div()
                    .id(gpui_kit::SharedString::from(format!(
                        "{id_prefix}-prio-persistent"
                    )))
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(rem(15.))
                            .rounded(rem(4.))
                            .border_1()
                            .border_color(if checked {
                                cx.theme().primary
                            } else {
                                cx.theme().border
                            })
                            .when(checked, |d| {
                                d.bg(cx.theme().primary).child(icon(
                                    AssetIconName::Check,
                                    10.,
                                    cx.theme().primary_foreground,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        Label::new("Send persistent notifications")
                            .text_xs()
                            .text_color(cx.theme().foreground),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_composer_persistent(&persistent_target, cx);
                    })),
            )
        })
        .into_any_element()
}

fn render_emoji_gif_popover(
    app: &LoginApp,
    state: &ComposerState,
    target: &ComposerTarget,
    active_tab: PickerTab,
    id_prefix: &str,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let emoji_tab_target = target.clone();
    let gif_tab_target = target.clone();
    let close_target = target.clone();

    div()
        .v_flex()
        .w(rem(330.))
        .p_3()
        .gap_2()
        .rounded(cx.theme().radius_lg)
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_lg()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .h_flex()
                        .gap_1()
                        .child(
                            Button::new(gpui_kit::SharedString::from(format!(
                                "{id_prefix}-tab-emoji"
                            )))
                            .xsmall()
                            .when(active_tab == PickerTab::Emoji, |b| b.primary())
                            .when(active_tab != PickerTab::Emoji, |b| b.ghost())
                            .label("Emoji")
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.set_composer_picker_tab(
                                        &emoji_tab_target,
                                        PickerTab::Emoji,
                                        cx,
                                    );
                                },
                            )),
                        )
                        .child(
                            Button::new(gpui_kit::SharedString::from(format!(
                                "{id_prefix}-tab-gif"
                            )))
                            .xsmall()
                            .when(active_tab == PickerTab::Gif, |b| b.primary())
                            .when(active_tab != PickerTab::Gif, |b| b.ghost())
                            .label("GIFs")
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.set_composer_picker_tab(
                                        &gif_tab_target,
                                        PickerTab::Gif,
                                        cx,
                                    );
                                },
                            )),
                        ),
                )
                .child(
                    div()
                        .id(gpui_kit::SharedString::from(format!(
                            "{id_prefix}-picker-close"
                        )))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(rem(22.))
                        .rounded(rem(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .child(icon(AssetIconName::X, 13., cx.theme().muted_foreground, cx))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_composer_popover(&close_target, cx);
                        })),
                ),
        )
        .map(|this| match active_tab {
            PickerTab::Emoji => {
                let emojis =
                    filter_emojis(&state.emoji_query, state.emoji_category, &app.custom_emojis);
                let all_cat_target = target.clone();
                this.child(Input::new(&state.emoji_query_input).small())
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .gap_1()
                            .child(
                                Button::new(gpui_kit::SharedString::from(format!(
                                    "{id_prefix}-ecat-all"
                                )))
                                .xsmall()
                                .when(state.emoji_category.is_none(), |b| b.primary())
                                .when(state.emoji_category.is_some(), |b| b.ghost())
                                .label("All")
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.set_emoji_category(&all_cat_target, None, cx);
                                    },
                                )),
                            )
                            .children(EmojiCategory::ALL.into_iter().map(|cat| {
                                let cat_target = target.clone();
                                let active = state.emoji_category == Some(cat);
                                Button::new(gpui_kit::SharedString::from(format!(
                                    "{id_prefix}-ecat-{}",
                                    cat.label()
                                )))
                                .xsmall()
                                .when(active, |b| b.primary())
                                .when(!active, |b| b.ghost())
                                .label(cat.label())
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.set_emoji_category(&cat_target, Some(cat), cx);
                                    },
                                ))
                            })),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .gap_1()
                            .max_h(rem(190.))
                            .overflow_hidden()
                            .when(emojis.is_empty(), |d| {
                                d.child(
                                    Label::new("No matching emojis")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                )
                            })
                            .children(emojis.into_iter().take(48).enumerate().map(
                                |(idx, entry)| {
                                    let insert_target = target.clone();
                                    let glyph = entry.glyph.clone();
                                    let label_text = if entry.is_custom {
                                        format!(":{}:", entry.name)
                                    } else {
                                        entry.glyph.clone()
                                    };
                                    div()
                                        .id(gpui_kit::SharedString::from(format!(
                                            "{id_prefix}-emoji-{idx}-{}",
                                            entry.name
                                        )))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .px_1p5()
                                        .py_1()
                                        .min_w(rem(30.))
                                        .rounded(rem(5.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(render_emoji_glyph(
                                            label_text,
                                            16.,
                                            entry.is_custom,
                                            cx,
                                        ))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.insert_composer_emoji(
                                                &insert_target,
                                                &glyph,
                                                window,
                                                cx,
                                            );
                                        }))
                                },
                            )),
                    )
            }
            PickerTab::Gif => {
                let url_target = target.clone();
                this.child(Input::new(&state.gif_query_input).small())
                    .when(state.gif_loading, |d| {
                        d.child(
                            Label::new("Searching GIFs...")
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                    })
                    .when_some(state.gif_error.as_ref(), |d, err| {
                        d.child(
                            Label::new(err.clone())
                                .text_xs()
                                .text_color(cx.theme().danger),
                        )
                    })
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .max_h(rem(170.))
                            .overflow_hidden()
                            .when(state.gif_results.is_empty(), |d| {
                                d.child(
                                    Label::new("No matching GIFs")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                )
                            })
                            .children(state.gif_results.iter().take(6).enumerate().map(
                                |(idx, gif)| {
                                    let insert_target = target.clone();
                                    let title = gif.title.clone();
                                    let url = gif.url.clone();
                                    div()
                                        .id(gpui_kit::SharedString::from(format!(
                                            "{id_prefix}-gif-{idx}-{}",
                                            gif.id
                                        )))
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded(rem(6.))
                                        .bg(cx.theme().secondary)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(
                                            Label::new(gif.preview_text.clone())
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().foreground),
                                        )
                                        .child(
                                            Label::new("Insert")
                                                .text_xs()
                                                .text_color(cx.theme().primary),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.insert_composer_gif(
                                                &insert_target,
                                                &title,
                                                &url,
                                                window,
                                                cx,
                                            );
                                        }))
                                },
                            )),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1p5()
                            .pt_1()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&state.gif_url_input).small()),
                            )
                            .child(
                                Button::new(gpui_kit::SharedString::from(format!(
                                    "{id_prefix}-gif-url-insert"
                                )))
                                .xsmall()
                                .primary()
                                .label("Add URL")
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.insert_composer_gif_url(&url_target, window, cx);
                                    },
                                )),
                            ),
                    )
            }
        })
        .into_any_element()
}

pub fn render_post_priority_badge(priority: &PostPriorityMetadata, cx: &App) -> Option<AnyElement> {
    let normalized = priority.priority.trim().to_ascii_lowercase();
    if normalized != "important" && normalized != "urgent" {
        return None;
    }
    let is_urgent = normalized == "urgent";
    let accent = if is_urgent {
        rgb(0xdc2626)
    } else {
        rgb(0x2563eb)
    };
    let label = if is_urgent {
        if priority.requested_ack {
            "URGENT · ACK"
        } else {
            "URGENT"
        }
    } else if priority.requested_ack {
        "IMPORTANT · ACK"
    } else {
        "IMPORTANT"
    };

    Some(
        div()
            .h_flex()
            .items_center()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .rounded(rem(4.))
            .border_1()
            .border_color(accent)
            .child(icon(AssetIconName::TriangleAlert, 10., accent, cx))
            .child(
                Label::new(label)
                    .text_xs()
                    .font_semibold()
                    .text_color(accent),
            )
            .into_any_element(),
    )
}

pub fn render_composer(
    app: &LoginApp,
    state: &ComposerState,
    target: ComposerTarget,
    placeholder_hint: &str,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let id_prefix = if target.is_thread() {
        "thread-composer"
    } else {
        "channel-composer"
    };

    let can_send = state.can_send(cx);
    let has_status_strip =
        !state.priority.is_default() || !state.attachments.is_empty() || state.error.is_some();

    let fmt_toggle_target = target.clone();
    let attach_target = target.clone();
    let emoji_target = target.clone();
    let prio_target = target.clone();
    let send_target = target.clone();
    let prio_reset_target = target.clone();
    let err_dismiss_target = target.clone();

    let popover_el = state.active_popover.map(|popover| match popover {
        ComposerPopover::Priority => render_priority_popover(state, &target, id_prefix, cx),
        ComposerPopover::EmojiGif(tab) => {
            render_emoji_gif_popover(app, state, &target, tab, id_prefix, cx)
        }
    });

    div()
        .relative()
        .v_flex()
        .w_full()
        .px_4()
        .pb_3()
        .pt_2()
        .bg(cx.theme().background)
        .child(
            div()
                .v_flex()
                .w_full()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .overflow_hidden()
                .when(has_status_strip, |this| {
                    this.child(
                        div()
                            .v_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .gap_1p5()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().secondary)
                            .when(!state.priority.is_default(), |strip| {
                                let is_urgent =
                                    state.priority.level == MessagePriorityLevel::Urgent;
                                let accent = if is_urgent {
                                    rgb(0xdc2626)
                                } else {
                                    rgb(0x2563eb)
                                };
                                let mut text = state.priority.level.label().to_string();
                                if state.priority.requested_ack {
                                    text.push_str(" · Ack requested");
                                }
                                if is_urgent && state.priority.persistent_notifications {
                                    text.push_str(" · Persistent");
                                }
                                strip.child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .self_start()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(rem(999.))
                                        .border_1()
                                        .border_color(accent)
                                        .child(icon(AssetIconName::TriangleAlert, 11., accent, cx))
                                        .child(
                                            Label::new(text)
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(accent),
                                        )
                                        .child(
                                            div()
                                                .id(gpui_kit::SharedString::from(format!(
                                                    "{id_prefix}-prio-reset"
                                                )))
                                                .cursor_pointer()
                                                .child(icon(AssetIconName::X, 11., accent, cx))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.reset_composer_priority(
                                                        &prio_reset_target,
                                                        cx,
                                                    );
                                                })),
                                        ),
                                )
                            })
                            .when(!state.attachments.is_empty(), |strip| {
                                strip.child(div().h_flex().flex_wrap().gap_1p5().children(
                                    state.attachments.iter().map(|att| {
                                        let remove_target = target.clone();
                                        let local_id = att.local_id;
                                        let (status_label, is_err) = match &att.status {
                                            AttachmentStatus::Uploading => (
                                                format!(
                                                    "Uploading ({})",
                                                    format_file_size(att.size_bytes as i64)
                                                ),
                                                false,
                                            ),
                                            AttachmentStatus::Uploaded(info) => {
                                                (format_file_size(info.size), false)
                                            }
                                            AttachmentStatus::Failed(err) => {
                                                (format!("Failed: {err}"), true)
                                            }
                                        };
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .px_2()
                                            .py_1()
                                            .rounded(rem(6.))
                                            .bg(cx.theme().background)
                                            .border_1()
                                            .border_color(if is_err {
                                                cx.theme().danger
                                            } else {
                                                cx.theme().border
                                            })
                                            .child(icon(
                                                AssetIconName::File,
                                                12.,
                                                cx.theme().muted_foreground,
                                                cx,
                                            ))
                                            .child(
                                                Label::new(att.filename.clone())
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(cx.theme().foreground),
                                            )
                                            .child(Label::new(status_label).text_xs().text_color(
                                                if is_err {
                                                    cx.theme().danger
                                                } else {
                                                    cx.theme().muted_foreground
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .id(gpui_kit::SharedString::from(format!(
                                                        "{id_prefix}-att-rm-{local_id}"
                                                    )))
                                                    .cursor_pointer()
                                                    .child(icon(
                                                        AssetIconName::X,
                                                        11.,
                                                        cx.theme().muted_foreground,
                                                        cx,
                                                    ))
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.remove_composer_attachment(
                                                                &remove_target,
                                                                local_id,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                    }),
                                ))
                            })
                            .when_some(state.error.as_ref(), |strip, err| {
                                strip.child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            Label::new(err.clone())
                                                .text_xs()
                                                .text_color(cx.theme().danger),
                                        )
                                        .child(
                                            div()
                                                .id(gpui_kit::SharedString::from(format!(
                                                    "{id_prefix}-err-dismiss"
                                                )))
                                                .cursor_pointer()
                                                .child(icon(
                                                    AssetIconName::X,
                                                    12.,
                                                    cx.theme().danger,
                                                    cx,
                                                ))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.dismiss_composer_error(
                                                        &err_dismiss_target,
                                                        cx,
                                                    );
                                                })),
                                        ),
                                )
                            }),
                    )
                })
                .when(state.show_formatting, |this| {
                    this.child(render_formatting_toolbar(&target, id_prefix, cx))
                })
                .child(
                    div().w_full().px_2().py_1().child(
                        Textarea::new(&state.input)
                            .appearance(false)
                            .bordered(false)
                            .aria_label(placeholder_hint.to_string()),
                    ),
                )
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .id(gpui_kit::SharedString::from(format!(
                                            "{id_prefix}-toggle-fmt"
                                        )))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(rem(28.))
                                        .rounded(rem(6.))
                                        .cursor_pointer()
                                        .when(state.show_formatting, |s| s.bg(cx.theme().secondary))
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(icon(
                                            AssetIconName::ALargeSmall,
                                            15.,
                                            if state.show_formatting {
                                                cx.theme().primary
                                            } else {
                                                cx.theme().muted_foreground
                                            },
                                            cx,
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_composer_formatting(&fmt_toggle_target, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .id(gpui_kit::SharedString::from(format!(
                                            "{id_prefix}-attach"
                                        )))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(rem(28.))
                                        .rounded(rem(6.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(icon(
                                            AssetIconName::Paperclip,
                                            15.,
                                            cx.theme().muted_foreground,
                                            cx,
                                        ))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.pick_and_upload_files(
                                                attach_target.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    div()
                                        .id(gpui_kit::SharedString::from(format!(
                                            "{id_prefix}-emoji"
                                        )))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(rem(28.))
                                        .rounded(rem(6.))
                                        .cursor_pointer()
                                        .when(
                                            matches!(
                                                state.active_popover,
                                                Some(ComposerPopover::EmojiGif(_))
                                            ),
                                            |s| s.bg(cx.theme().secondary),
                                        )
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(icon(
                                            AssetIconName::Sticker,
                                            15.,
                                            cx.theme().muted_foreground,
                                            cx,
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_composer_popover(
                                                &emoji_target,
                                                ComposerPopover::EmojiGif(PickerTab::Emoji),
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    div()
                                        .id(gpui_kit::SharedString::from(format!(
                                            "{id_prefix}-priority"
                                        )))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(rem(28.))
                                        .rounded(rem(6.))
                                        .cursor_pointer()
                                        .when(
                                            matches!(
                                                state.active_popover,
                                                Some(ComposerPopover::Priority)
                                            ),
                                            |s| s.bg(cx.theme().secondary),
                                        )
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(icon(
                                            AssetIconName::TriangleAlert,
                                            15.,
                                            if state.priority.level == MessagePriorityLevel::Urgent
                                            {
                                                rgb(0xdc2626).into()
                                            } else if state.priority.level
                                                == MessagePriorityLevel::Important
                                            {
                                                rgb(0x2563eb).into()
                                            } else {
                                                cx.theme().muted_foreground
                                            },
                                            cx,
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_composer_popover(
                                                &prio_target,
                                                ComposerPopover::Priority,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Label::new("Ctrl+Alt+T formatting")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .ml_2(),
                                ),
                        )
                        .child(
                            div()
                                .id(gpui_kit::SharedString::from(format!("{id_prefix}-send")))
                                .h_flex()
                                .items_center()
                                .justify_center()
                                .px_2p5()
                                .h(rem(28.))
                                .gap_1()
                                .rounded(rem(6.))
                                .when(can_send, |s| {
                                    s.bg(cx.theme().primary)
                                        .cursor_pointer()
                                        .hover(|h| h.opacity(0.9))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.send_composer_message(
                                                send_target.clone(),
                                                window,
                                                cx,
                                            );
                                        }))
                                })
                                .when(!can_send, |s| s.bg(cx.theme().secondary).opacity(0.6))
                                .child(icon(
                                    if state.is_sending {
                                        AssetIconName::LoaderCircle
                                    } else {
                                        AssetIconName::SendHorizontal
                                    },
                                    14.,
                                    if can_send {
                                        cx.theme().primary_foreground
                                    } else {
                                        cx.theme().muted_foreground
                                    },
                                    cx,
                                ))
                                .child(
                                    Label::new(if state.is_sending {
                                        "Sending..."
                                    } else {
                                        "Send"
                                    })
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if can_send {
                                        cx.theme().primary_foreground
                                    } else {
                                        cx.theme().muted_foreground
                                    }),
                                ),
                        ),
                ),
        )
        .when_some(popover_el, |this, popover| {
            this.child(div().absolute().left_4().bottom(rem(96.)).child(popover))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_markdown_format_wraps_and_toggles_inline_styles() {
        let (out, sel) = apply_markdown_format("hello world", 6..11, FormatAction::Bold);
        assert_eq!(out, "hello **world**");
        assert_eq!(sel, 8..13);

        let (unwrapped, usel) = apply_markdown_format(&out, 6..15, FormatAction::Bold);
        assert_eq!(unwrapped, "hello world");
        assert_eq!(usel, 6..11);

        let (empty_italic, esel) = apply_markdown_format("hi ", 3..3, FormatAction::Italic);
        assert_eq!(empty_italic, "hi *italic*");
        assert_eq!(esel, 4..10);

        let (strike, ssel) = apply_markdown_format("old", 0..3, FormatAction::Strikethrough);
        assert_eq!(strike, "~~old~~");
        assert_eq!(ssel, 2..5);
    }

    #[test]
    fn apply_markdown_format_handles_code_blocks_and_links() {
        let (inline_code, csel) = apply_markdown_format("x", 0..1, FormatAction::Code);
        assert_eq!(inline_code, "`x`");
        assert_eq!(csel, 1..2);

        let (block_code, bsel) = apply_markdown_format("a\nb", 0..3, FormatAction::Code);
        assert_eq!(block_code, "```\na\nb\n```");
        assert_eq!(bsel, 4..7);

        let (link, lsel) = apply_markdown_format("click here", 0..5, FormatAction::Link);
        assert_eq!(link, "[click](url) here");
        assert_eq!(lsel, 8..11);
    }

    #[test]
    fn apply_markdown_format_toggles_line_prefixes() {
        let (h, hsel) = apply_markdown_format("Title", 5..5, FormatAction::Heading);
        assert_eq!(h, "### Title");
        assert_eq!(hsel, 9..9);

        let (h2, h2sel) = apply_markdown_format(&h, 0..9, FormatAction::Heading);
        assert_eq!(h2, "Title");
        assert_eq!(h2sel, 0..5);

        let (list, _) = apply_markdown_format("one\ntwo", 0..7, FormatAction::BulletedList);
        assert_eq!(list, "- one\n- two");

        let (num, _) = apply_markdown_format("step", 0..4, FormatAction::NumberedList);
        assert_eq!(num, "1. step");

        let (quote, _) = apply_markdown_format("cited", 0..5, FormatAction::Quote);
        assert_eq!(quote, "> cited");
    }

    #[test]
    fn priority_state_serializes_only_when_non_standard() {
        let mut p = MessagePriorityState::default();
        assert!(p.is_default());
        assert_eq!(p.to_post_metadata(), None);

        p.level = MessagePriorityLevel::Important;
        p.requested_ack = true;
        p.persistent_notifications = true; // ignored for non-urgent
        let meta = p.to_post_metadata().unwrap();
        assert_eq!(meta.priority, "important");
        assert!(meta.requested_ack);
        assert!(!meta.persistent_notifications);

        p.level = MessagePriorityLevel::Urgent;
        let urgent_meta = p.to_post_metadata().unwrap();
        assert_eq!(urgent_meta.priority, "urgent");
        assert!(urgent_meta.persistent_notifications);
    }

    #[test]
    fn emoji_and_gif_filters_match_queries_and_custom_emojis() {
        let custom = vec![CustomEmoji {
            id: "c1".into(),
            name: "shipit".into(),
        }];
        let rockets = filter_emojis("ship", None, &custom);
        assert_eq!(rockets.len(), 1);
        assert!(rockets[0].is_custom);
        assert_eq!(rockets[0].glyph, ":shipit:");

        let smileys = filter_emojis("", Some(EmojiCategory::Smileys), &custom);
        assert!(!smileys.is_empty());
        assert!(smileys.iter().all(|e| !e.is_custom));

        let gifs = filter_curated_gifs("ship");
        assert_eq!(gifs.len(), 1);
        assert_eq!(gifs[0].id, "ship-it");
    }

    #[test]
    fn shift_enter_continues_unordered_and_ordered_lists() {
        let (out, sel) = continue_list_on_shift_enter("- first\n", 8).unwrap();
        assert_eq!(out, "- first\n- ");
        assert_eq!(sel, 10..10);

        let (out, sel) = continue_list_on_shift_enter("  * nested\n", 11).unwrap();
        assert_eq!(out, "  * nested\n  * ");
        assert_eq!(sel, 15..15);

        let (out, sel) = continue_list_on_shift_enter("1. first\n", 9).unwrap();
        assert_eq!(out, "1. first\n2. ");
        assert_eq!(sel, 12..12);

        let (out, sel) = continue_list_on_shift_enter("1. first\n9. ninth\n", 18).unwrap();
        assert_eq!(out, "1. first\n9. ninth\n10. ");
        assert_eq!(sel, 22..22);

        let (out, sel) = continue_list_on_shift_enter("- first\n- \n", 11).unwrap();
        assert_eq!(out, "- first\n");
        assert_eq!(sel, 8..8);

        let (out, sel) = continue_list_on_shift_enter("1. first\n2. \n", 13).unwrap();
        assert_eq!(out, "1. first\n");
        assert_eq!(sel, 9..9);

        assert_eq!(continue_list_on_shift_enter("plain text\n", 11), None);
    }

    #[test]
    fn composer_key_handling_enforces_all_three_send_modes_and_code_blocks() {
        use crate::settings::SendOnCtrlEnterMode;

        // 1. On for all messages: Enter inserts plain newline, Ctrl/Cmd+Enter submits, Shift+Enter continues list.
        assert_eq!(
            resolve_composer_key_action(
                "- item",
                6,
                ComposerEnterKey::Enter,
                SendOnCtrlEnterMode::On
            ),
            ComposerKeyDecision::InsertNewline {
                continue_list: false
            }
        );
        assert_eq!(
            resolve_composer_key_action(
                "hello",
                5,
                ComposerEnterKey::CtrlOrCmdEnter,
                SendOnCtrlEnterMode::On
            ),
            ComposerKeyDecision::Submit { updated_text: None }
        );
        assert_eq!(
            resolve_composer_key_action(
                "- item",
                6,
                ComposerEnterKey::ShiftEnter,
                SendOnCtrlEnterMode::On
            ),
            ComposerKeyDecision::InsertNewline {
                continue_list: true
            }
        );

        // 2. CodeBlocksOnly: outside code block Enter submits; inside unclosed code block Enter inserts plain newline.
        assert_eq!(
            resolve_composer_key_action(
                "hello",
                5,
                ComposerEnterKey::Enter,
                SendOnCtrlEnterMode::CodeBlocksOnly
            ),
            ComposerKeyDecision::Submit { updated_text: None }
        );
        let unclosed = "```rust\nlet x = 1;";
        assert_eq!(
            resolve_composer_key_action(
                unclosed,
                unclosed.len(),
                ComposerEnterKey::Enter,
                SendOnCtrlEnterMode::CodeBlocksOnly
            ),
            ComposerKeyDecision::InsertNewline {
                continue_list: false
            }
        );

        // Caret-aware: closed code block with caret inside vs after closing fence.
        let closed = "```\nlet x = 1;\n```\nafter";
        // Caret at "let x = 1;" (inside)
        let inside_pos = "```\nlet x".len();
        assert_eq!(
            resolve_composer_key_action(
                closed,
                inside_pos,
                ComposerEnterKey::Enter,
                SendOnCtrlEnterMode::CodeBlocksOnly
            ),
            ComposerKeyDecision::InsertNewline {
                continue_list: false
            }
        );
        // Caret at end (outside)
        assert_eq!(
            resolve_composer_key_action(
                closed,
                closed.len(),
                ComposerEnterKey::Enter,
                SendOnCtrlEnterMode::CodeBlocksOnly
            ),
            ComposerKeyDecision::Submit { updated_text: None }
        );

        // Ctrl/Cmd+Enter inside unclosed multi-line code block auto-closes ``` when last non-empty line lacks ```.
        assert_eq!(
            resolve_composer_key_action(
                unclosed,
                unclosed.len(),
                ComposerEnterKey::CtrlOrCmdEnter,
                SendOnCtrlEnterMode::CodeBlocksOnly
            ),
            ComposerKeyDecision::Submit {
                updated_text: Some("```rust\nlet x = 1;\n```".to_string())
            }
        );
        // Does NOT auto-close single-line code block or when last non-empty line already contains ```.
        let single_line = "```hello";
        assert_eq!(
            resolve_composer_key_action(
                single_line,
                single_line.len(),
                ComposerEnterKey::CtrlOrCmdEnter,
                SendOnCtrlEnterMode::CodeBlocksOnly
            ),
            ComposerKeyDecision::Submit { updated_text: None }
        );
        let fence_only = "```\n";
        assert_eq!(
            resolve_composer_key_action(
                fence_only,
                fence_only.len(),
                ComposerEnterKey::CtrlOrCmdEnter,
                SendOnCtrlEnterMode::CodeBlocksOnly
            ),
            ComposerKeyDecision::Submit { updated_text: None }
        );

        // 3. Off: Enter submits even inside a fenced code block; Shift+Enter still continues list.
        assert_eq!(
            resolve_composer_key_action(
                unclosed,
                unclosed.len(),
                ComposerEnterKey::Enter,
                SendOnCtrlEnterMode::Off
            ),
            ComposerKeyDecision::Submit { updated_text: None }
        );
        assert_eq!(
            resolve_composer_key_action(
                "- item",
                6,
                ComposerEnterKey::ShiftEnter,
                SendOnCtrlEnterMode::Off
            ),
            ComposerKeyDecision::InsertNewline {
                continue_list: true
            }
        );
    }
}
