use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::SelectableText;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    label::Label,
    message_scroller::MessageScroller,
    scroll::ScrollableElement as _,
    text::TextView,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::FilePreviewState;
use crate::LoginApp;
use crate::composer::{
    ComposerTarget, EmojiCategory, filter_emojis, render_composer, render_post_priority_badge,
};
use crate::icons::{icon, icon_filled, render_avatar_image};
use crate::mattermost::{
    ChannelPostsPayload, ChannelStats, FileInfo, LoginSuccess, MattermostUser, MessageAttachment,
    Post, PostPriorityMetadata, SidebarChannelItem, SidebarChannelKind,
    build_sidebar_sections_with_display, is_image_file, is_post_saved,
};
#[cfg(test)]
use crate::mattermost::{Preference, is_crt_enabled, teammate_name_display, use_military_time};
use crate::sidebar::{GOLD_STAR, status_color};
use crate::zoom::rem;

const POST_COLLAPSE_TIMEOUT_MS: i64 = 300_000;
const MAX_COLLAPSED_POST_HEIGHT: f32 = 360.0;
const COLLAPSE_VISUAL_LINE_THRESHOLD: usize = 18;
const COLLAPSE_CHARS_PER_LINE: usize = 78;
const COLLAPSE_CHAR_THRESHOLD: usize = 1400;
const NEW_MESSAGES_COLOR: u32 = 0xd24b4e;
const BOT_BADGE_BG: u32 = 0x1e325c;
const PIN_BADGE_COLOR: u32 = 0xd97706;

const USERNAME_COLORS_LIGHT: [u32; 8] = [
    0x1d4ed8, // blue
    0x047857, // emerald
    0xb45309, // amber
    0x7e22ce, // purple
    0xbe123c, // rose
    0x0f766e, // teal
    0xc2410c, // orange
    0x4338ca, // indigo
];

const USERNAME_COLORS_DARK: [u32; 8] = [
    0x60a5fa, // blue
    0x34d399, // emerald
    0xfbbf24, // amber
    0xc084fc, // purple
    0xfb7185, // rose
    0x2dd4bf, // teal
    0xfb923c, // orange
    0x818cf8, // indigo
];

pub fn author_username_color(author_key: &str, dark_theme: bool) -> u32 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in author_key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let palette = if dark_theme {
        &USERNAME_COLORS_DARK
    } else {
        &USERNAME_COLORS_LIGHT
    };
    palette[(hash as usize) % palette.len()]
}

pub fn channel_stream_max_width(mode: crate::settings::ChannelDisplayMode) -> Option<f32> {
    match mode {
        crate::settings::ChannelDisplayMode::Full => None,
        crate::settings::ChannelDisplayMode::Centered => Some(960.0),
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChannelChatCache {
    pub chronological_ids: Vec<String>,
    pub posts_by_id: HashMap<String, Post>,
    pub has_older: bool,
    pub oldest_post_id: Option<String>,
    pub stats: Option<ChannelStats>,
    pub is_loading: bool,
    pub is_loading_older: bool,
    pub error: Option<SharedString>,
    pub initial_last_viewed_at: i64,
    pub has_loaded_once: bool,
}

#[derive(Debug, Clone)]
pub struct ActiveThreadState {
    pub channel_id: String,
    pub root_post_id: String,
    pub posts_by_id: HashMap<String, Post>,
    pub chronological_ids: Vec<String>,
    pub is_loading: bool,
    pub error: Option<SharedString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostOverlayKind {
    ActionMenu,
    EmojiPicker,
    RemindMenu,
}

#[derive(Debug, Clone)]
pub struct PostOverlayState {
    pub post_id: String,
    pub row_key: String,
    pub channel_id: String,
    pub kind: PostOverlayKind,
    pub anchor: Point<Pixels>,
}

#[derive(Debug, Clone)]
pub struct ForwardModalState {
    pub post_id: String,
    pub selected_channel_id: Option<String>,
    pub is_submitting: bool,
    pub error: Option<SharedString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyContext {
    pub root_id: String,
    pub root_author_name: String,
    pub root_snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupedReaction {
    pub emoji_name: String,
    pub display: String,
    pub count: usize,
    pub reacted_by_me: bool,
}

#[derive(Debug, Clone)]
pub enum TimelineRow {
    LoadOlder {
        is_loading: bool,
    },
    ChannelIntro {
        title: String,
        subtitle: String,
        description: String,
        kind: SidebarChannelKind,
    },
    DateSeparator {
        label: String,
    },
    NewMessagesSeparator,
    SystemMessage {
        post_id: String,
        timestamp: String,
        message: String,
    },
    Post {
        post_id: String,
        root_id: String,
        author_user_id: String,
        author_name: String,
        author_initials: String,
        author_is_bot: bool,
        author_status: Option<String>,
        timestamp: String,
        short_timestamp: String,
        consecutive: bool,
        compact: bool,
        colorize_username: bool,
        is_pinned: bool,
        is_edited: bool,
        is_deleted: bool,
        message: String,
        reply_context: Option<ReplyContext>,
        reply_count: i64,
        files: Vec<FileInfo>,
        attachments: Vec<MessageAttachment>,
        reactions: Vec<GroupedReaction>,
        priority: Option<PostPriorityMetadata>,
    },
}

impl TimelineRow {
    pub fn post_id(&self) -> Option<&str> {
        match self {
            Self::SystemMessage { post_id, .. } | Self::Post { post_id, .. } => {
                Some(post_id.as_str())
            }
            _ => None,
        }
    }
}

pub fn merge_posts_into_cache(
    cache: &mut ChannelChatCache,
    payload: ChannelPostsPayload,
    is_older_page: bool,
) {
    let prev_post_id = payload.post_list.prev_post_id.clone();

    for (id, post) in payload.post_list.posts {
        cache.posts_by_id.insert(id, post);
    }

    if let Some(stats) = payload.stats {
        cache.stats = Some(stats);
    }

    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut merged_ids: Vec<String> =
        Vec::with_capacity(cache.chronological_ids.len() + payload.post_list.order.len());

    for id in cache
        .chronological_ids
        .drain(..)
        .chain(payload.post_list.order.into_iter())
    {
        if cache.posts_by_id.contains_key(&id) && seen.insert(id.clone()) {
            merged_ids.push(id);
        }
    }

    merged_ids.sort_by(|a, b| {
        let pa = &cache.posts_by_id[a];
        let pb = &cache.posts_by_id[b];
        pa.create_at.cmp(&pb.create_at).then_with(|| a.cmp(b))
    });

    cache.chronological_ids = merged_ids;
    cache.oldest_post_id = cache.chronological_ids.first().cloned();

    if !cache.has_loaded_once || is_older_page {
        cache.has_older = !prev_post_id.is_empty();
    }

    cache.has_loaded_once = true;
    cache.error = None;
}

fn upsert_sorted_post(
    posts_by_id: &mut HashMap<String, Post>,
    chronological_ids: &mut Vec<String>,
    post: Post,
) -> bool {
    if posts_by_id.contains_key(&post.id) {
        return false;
    }
    let post_id = post.id.clone();
    posts_by_id.insert(post_id.clone(), post);
    chronological_ids.push(post_id);
    chronological_ids.sort_by(|a, b| {
        let pa = &posts_by_id[a];
        let pb = &posts_by_id[b];
        pa.create_at.cmp(&pb.create_at).then_with(|| a.cmp(b))
    });
    true
}

pub fn append_realtime_post_to_cache(cache: &mut ChannelChatCache, post: Post) -> bool {
    let root_id = post.root_id.clone();
    if !upsert_sorted_post(&mut cache.posts_by_id, &mut cache.chronological_ids, post) {
        return false;
    }
    if !root_id.is_empty()
        && let Some(root) = cache.posts_by_id.get_mut(&root_id)
    {
        root.reply_count += 1;
    }
    cache.oldest_post_id = cache.chronological_ids.first().cloned();
    true
}

pub fn append_realtime_post_to_thread(thread: &mut ActiveThreadState, post: Post) -> bool {
    if thread.channel_id != post.channel_id
        || (post.root_id != thread.root_post_id && post.id != thread.root_post_id)
    {
        return false;
    }
    upsert_sorted_post(&mut thread.posts_by_id, &mut thread.chronological_ids, post)
}

fn apply_post_edited_in_map(posts_by_id: &mut HashMap<String, Post>, edited_post: &Post) -> bool {
    let Some(existing) = posts_by_id.get_mut(&edited_post.id) else {
        return false;
    };
    crate::mattermost::merge_edited_post(existing, edited_post);
    true
}

fn apply_post_deleted_in_store(
    posts_by_id: &mut HashMap<String, Post>,
    chronological_ids: &mut Vec<String>,
    post_id: &str,
) -> bool {
    let Some(removed) = posts_by_id.remove(post_id) else {
        return false;
    };
    chronological_ids.retain(|id| id != post_id);
    if !removed.root_id.is_empty()
        && let Some(root) = posts_by_id.get_mut(&removed.root_id)
    {
        root.reply_count = (root.reply_count - 1).max(0);
    }
    true
}

pub fn apply_post_edited_to_cache(cache: &mut ChannelChatCache, edited_post: &Post) -> bool {
    apply_post_edited_in_map(&mut cache.posts_by_id, edited_post)
}

pub fn apply_post_deleted_to_cache(cache: &mut ChannelChatCache, post_id: &str) -> bool {
    if !apply_post_deleted_in_store(
        &mut cache.posts_by_id,
        &mut cache.chronological_ids,
        post_id,
    ) {
        return false;
    }
    cache.oldest_post_id = cache.chronological_ids.first().cloned();
    true
}

pub fn apply_post_edited_to_thread(thread: &mut ActiveThreadState, edited_post: &Post) -> bool {
    apply_post_edited_in_map(&mut thread.posts_by_id, edited_post)
}

pub fn apply_post_deleted_to_thread(thread: &mut ActiveThreadState, post_id: &str) -> bool {
    apply_post_deleted_in_store(
        &mut thread.posts_by_id,
        &mut thread.chronological_ids,
        post_id,
    )
}

pub fn format_date_separator(date: jiff::civil::Date, today: jiff::civil::Date) -> String {
    if date == today {
        "Today".to_string()
    } else if today.yesterday().ok() == Some(date) {
        "Yesterday".to_string()
    } else if date.year() == today.year() {
        date.strftime("%A, %b %-d").to_string()
    } else {
        date.strftime("%a, %b %-d, %Y").to_string()
    }
}

pub fn format_post_time(ms: i64, tz: &jiff::tz::TimeZone, military: bool) -> String {
    let Ok(ts) = jiff::Timestamp::from_millisecond(ms) else {
        return String::new();
    };
    let zoned = ts.to_zoned_datetime(tz.clone());
    if military {
        zoned.strftime("%H:%M").to_string()
    } else {
        zoned.strftime("%-I:%M %p").to_string()
    }
}

fn format_created_date(ms: i64, tz: &jiff::tz::TimeZone) -> Option<String> {
    if ms <= 0 {
        return None;
    }
    let ts = jiff::Timestamp::from_millisecond(ms).ok()?;
    let zoned = ts.to_zoned_datetime(tz.clone());
    Some(zoned.strftime("%B %-d, %Y").to_string())
}

pub fn format_file_size(bytes: i64) -> String {
    let bytes = bytes.max(0) as f64;
    if bytes < 1024.0 {
        format!("{:.0} B", bytes)
    } else if bytes < 1024.0 * 1024.0 {
        format!("{:.1} KB", bytes / 1024.0)
    } else if bytes < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", bytes / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes / (1024.0 * 1024.0 * 1024.0))
    }
}

fn resolved_emoji_font(cx: &App) -> Font {
    static EMOJI_FONT: std::sync::OnceLock<Font> = std::sync::OnceLock::new();
    EMOJI_FONT
        .get_or_init(|| {
            #[cfg(target_os = "macos")]
            {
                Font {
                    family: cx.theme().font_family.clone(),
                    fallbacks: Some(FontFallbacks::from_fonts(vec![
                        "Apple Color Emoji".to_string(),
                    ])),
                    ..Font::default()
                }
            }
            #[cfg(target_os = "windows")]
            {
                Font {
                    family: cx.theme().font_family.clone(),
                    fallbacks: Some(FontFallbacks::from_fonts(vec![
                        "Segoe UI Emoji".to_string(),
                    ])),
                    ..Font::default()
                }
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            {
                let installed = cx.text_system().all_font_names();
                let primary = [
                    "Cantarell",
                    "Liberation Sans",
                    "Carlito",
                    "Ubuntu",
                    "Noto Sans",
                ]
                .into_iter()
                .find(|name| installed.iter().any(|f| f == name))
                .map(SharedString::from)
                .unwrap_or_else(|| cx.theme().font_family.clone());

                let emoji_family = [
                    "Noto Color Emoji",
                    "Twemoji",
                    "Twitter Color Emoji",
                    "JoyPixels",
                ]
                .into_iter()
                .find(|name| installed.iter().any(|f| f == name))
                .unwrap_or("Noto Color Emoji")
                .to_string();

                Font {
                    family: primary,
                    fallbacks: Some(FontFallbacks::from_fonts(vec![emoji_family])),
                    ..Font::default()
                }
            }
        })
        .clone()
}

pub(crate) fn render_emoji_glyph(
    glyph: impl Into<SharedString>,
    size_px: f32,
    is_custom: bool,
    cx: &App,
) -> AnyElement {
    let text = glyph.into();
    if is_custom || (text.starts_with(':') && text.ends_with(':')) {
        Label::new(text)
            .text_xs()
            .text_color(cx.theme().foreground)
            .into_any_element()
    } else {
        div()
            .font(resolved_emoji_font(cx))
            .text_size(rem(size_px))
            .child(text)
            .into_any_element()
    }
}

pub fn emoji_display(name: &str) -> String {
    match name {
        "+1" | "thumbsup" => "👍".to_string(),
        "-1" | "thumbsdown" => "👎".to_string(),
        "heart" | "red_heart" => "❤️".to_string(),
        "orange_heart" => "🧡".to_string(),
        "yellow_heart" => "💛".to_string(),
        "green_heart" => "💚".to_string(),
        "blue_heart" => "💙".to_string(),
        "purple_heart" => "💜".to_string(),
        "sparkling_heart" => "💖".to_string(),
        "tada" => "🎉".to_string(),
        "birthday" | "cake" => "🎂".to_string(),
        "smile" => "😄".to_string(),
        "smiley" => "😃".to_string(),
        "grinning" => "😀".to_string(),
        "slightly_smiling_face" => "🙂".to_string(),
        "joy" => "😂".to_string(),
        "rofl" => "🤣".to_string(),
        "blush" => "😊".to_string(),
        "wink" => "😉".to_string(),
        "heart_eyes" => "😍".to_string(),
        "sunglasses" => "😎".to_string(),
        "sweat_smile" => "😅".to_string(),
        "laughing" | "satisfied" => "😆".to_string(),
        "eyes" => "👀".to_string(),
        "fire" => "🔥".to_string(),
        "rocket" => "🚀".to_string(),
        "100" => "💯".to_string(),
        "white_check_mark" | "check" => "✅".to_string(),
        "heavy_check_mark" => "✔️".to_string(),
        "x" => "❌".to_string(),
        "clap" => "👏".to_string(),
        "thinking" | "thinking_face" => "🤔".to_string(),
        "wave" => "👋".to_string(),
        "pray" => "🙏".to_string(),
        "muscle" => "💪".to_string(),
        "sparkles" => "✨".to_string(),
        "star" => "⭐".to_string(),
        "warning" => "⚠️".to_string(),
        "question" => "❓".to_string(),
        "exclamation" => "❗".to_string(),
        "bulb" => "💡".to_string(),
        "wrench" => "🔧".to_string(),
        "bug" => "🐛".to_string(),
        "package" => "📦".to_string(),
        "memo" => "📝".to_string(),
        "raised_hands" => "🙌".to_string(),
        "ok_hand" => "👌".to_string(),
        "saluting_face" => "🫡".to_string(),
        "sob" => "😭".to_string(),
        "angry" => "😠".to_string(),
        "partying_face" => "🥳".to_string(),
        "speech_balloon" => "💬".to_string(),
        "calendar" => "📅".to_string(),
        "hamburger" => "🍔".to_string(),
        "sneezing_face" => "🤧".to_string(),
        "house" => "🏠".to_string(),
        "palm_tree" => "🌴".to_string(),
        other => format!(":{other}:"),
    }
}

pub(crate) fn initials_from_name(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('?');
        let b = words[1].chars().next().unwrap_or(' ');
        format!("{a}{b}").trim().to_uppercase()
    } else {
        let chars: String = name
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(2)
            .collect();
        if chars.is_empty() {
            "?".to_string()
        } else {
            chars.to_uppercase()
        }
    }
}

pub(crate) fn resolve_post_author(
    post: &Post,
    users_by_id: &HashMap<String, MattermostUser>,
    name_format: &str,
) -> (String, String, bool) {
    let user = users_by_id.get(&post.user_id);
    let is_bot = post.is_from_bot() || post.is_from_webhook() || user.is_some_and(|u| u.is_bot);

    if let Some(override_name) = post.override_username() {
        return (
            override_name.to_string(),
            initials_from_name(override_name),
            is_bot,
        );
    }

    if let Some(u) = user {
        let name = u.formatted_name(name_format);
        let initials = u.initials();
        (
            name,
            if initials.is_empty() {
                "?".to_string()
            } else {
                initials
            },
            is_bot,
        )
    } else if !post.user_id.is_empty() {
        let fallback = post.user_id.chars().take(8).collect::<String>();
        (fallback.clone(), initials_from_name(&fallback), is_bot)
    } else {
        ("System".to_string(), "SY".to_string(), false)
    }
}

fn group_reactions(post: &Post, current_user_id: &str) -> Vec<GroupedReaction> {
    let Some(metadata) = &post.metadata else {
        return Vec::new();
    };
    let mut order: Vec<String> = Vec::new();
    let mut counts: HashMap<String, (usize, bool)> = HashMap::new();

    for reaction in &metadata.reactions {
        if reaction.emoji_name.is_empty() {
            continue;
        }
        let entry = counts
            .entry(reaction.emoji_name.clone())
            .or_insert_with(|| {
                order.push(reaction.emoji_name.clone());
                (0, false)
            });
        entry.0 += 1;
        if reaction.user_id == current_user_id {
            entry.1 = true;
        }
    }

    order
        .into_iter()
        .map(|emoji_name| {
            let (count, reacted_by_me) = counts[&emoji_name];
            GroupedReaction {
                display: emoji_display(&emoji_name),
                emoji_name,
                count,
                reacted_by_me,
            }
        })
        .collect()
}

fn snippet_from_message(msg: &str) -> String {
    let single_line = msg.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let truncated: String = chars.by_ref().take(90).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

fn build_channel_intro(
    item: &SidebarChannelItem,
    users_by_id: &HashMap<String, MattermostUser>,
    tz: &jiff::tz::TimeZone,
) -> TimelineRow {
    let created_label = format_created_date(item.channel.create_at, tz);
    let (title, subtitle, description) = match &item.kind {
        SidebarChannelKind::Public => (
            format!("Beginning of {}", item.display_name),
            match &created_label {
                Some(date) => format!("Public channel created on {date}"),
                None => "Public channel".to_string(),
            },
            if !item.channel.purpose.trim().is_empty() {
                item.channel.purpose.trim().to_string()
            } else if !item.channel.header.trim().is_empty() {
                item.channel.header.trim().to_string()
            } else {
                "This is the start of the channel. Messages posted here are visible to all team members.".to_string()
            },
        ),
        SidebarChannelKind::Private => (
            format!("Beginning of {}", item.display_name),
            match &created_label {
                Some(date) => format!("Private channel created on {date}"),
                None => "Private channel".to_string(),
            },
            if !item.channel.purpose.trim().is_empty() {
                item.channel.purpose.trim().to_string()
            } else if !item.channel.header.trim().is_empty() {
                item.channel.header.trim().to_string()
            } else {
                "This is the start of this private channel. Only invited members can see messages here.".to_string()
            },
        ),
        SidebarChannelKind::Direct {
            teammate_id,
            is_self,
            ..
        } => {
            if *is_self {
                (
                    item.display_name.clone(),
                    "Your personal space".to_string(),
                    "This is your personal direct message space for drafts, links, and notes."
                        .to_string(),
                )
            } else {
                let teammate = users_by_id.get(teammate_id);
                let position = teammate
                    .map(|u| u.position.trim())
                    .filter(|p| !p.is_empty())
                    .map(str::to_string);
                let username = teammate
                    .map(|u| format!("@{}", u.username))
                    .unwrap_or_else(|| "Direct Message".to_string());
                let subtitle = match position {
                    Some(pos) => format!("{username}  •  {pos}"),
                    None => username,
                };
                (
                    item.display_name.clone(),
                    subtitle,
                    format!(
                        "This is the start of your direct message history with {}.",
                        item.display_name
                    ),
                )
            }
        }
        SidebarChannelKind::Group { member_count } => (
            item.display_name.clone(),
            format!("Group message • {member_count} members"),
            format!(
                "This is the start of your group message history with {}.",
                item.display_name
            ),
        ),
    };

    TimelineRow::ChannelIntro {
        title,
        subtitle,
        description,
        kind: item.kind.clone(),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn resolve_post_author_status(
    user_id: &str,
    author_is_bot: bool,
    availability_status_on_posts: bool,
    statuses_by_user_id: &HashMap<String, String>,
) -> Option<String> {
    if !availability_status_on_posts || author_is_bot {
        return None;
    }
    Some(
        statuses_by_user_id
            .get(user_id)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| "offline".to_string()),
    )
}

struct TimelineBuildOptions<'a> {
    crt_enabled: bool,
    name_format: &'a str,
    military_time: bool,
    compact: bool,
    colorize_username: bool,
    availability_status_on_posts: bool,
    show_join_leave: bool,
    tz: &'a jiff::tz::TimeZone,
    today: jiff::civil::Date,
}

#[cfg(test)]
pub fn build_timeline_rows_with_tz(
    cache: &ChannelChatCache,
    item: &SidebarChannelItem,
    users_by_id: &HashMap<String, MattermostUser>,
    current_user: &MattermostUser,
    preferences: &[Preference],
    tz: &jiff::tz::TimeZone,
    today: jiff::civil::Date,
) -> Vec<TimelineRow> {
    let empty_statuses = HashMap::new();
    build_timeline_rows_core(
        cache,
        item,
        users_by_id,
        current_user,
        TimelineBuildOptions {
            crt_enabled: is_crt_enabled(preferences),
            name_format: teammate_name_display(preferences),
            military_time: use_military_time(preferences),
            compact: false,
            colorize_username: false,
            availability_status_on_posts: true,
            show_join_leave: true,
            tz,
            today,
        },
        &empty_statuses,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreadScrollTarget {
    Row(usize),
    Bottom,
}

/// Resolves the initial scroll target for a freshly opened or loaded channel timeline.
pub fn resolve_unread_scroll_target(
    rows: &[TimelineRow],
    cache: &ChannelChatCache,
    unread_scroll_position: crate::settings::UnreadScrollPosition,
) -> UnreadScrollTarget {
    if unread_scroll_position == crate::settings::UnreadScrollPosition::StartFromNewest
        || rows.is_empty()
        || cache.initial_last_viewed_at <= 0
    {
        return UnreadScrollTarget::Bottom;
    }

    if let Some(separator_idx) = rows
        .iter()
        .position(|row| matches!(row, TimelineRow::NewMessagesSeparator))
    {
        return UnreadScrollTarget::Row(separator_idx);
    }

    let all_loaded_unread = !cache.chronological_ids.is_empty()
        && cache
            .chronological_ids
            .iter()
            .filter_map(|id| cache.posts_by_id.get(id))
            .all(|post| post.create_at > cache.initial_last_viewed_at);

    if all_loaded_unread {
        UnreadScrollTarget::Row(0)
    } else {
        UnreadScrollTarget::Bottom
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn build_timeline_rows_with_display(
    cache: &ChannelChatCache,
    item: &SidebarChannelItem,
    users_by_id: &HashMap<String, MattermostUser>,
    current_user: &MattermostUser,
    display: &crate::settings::DisplaySettings,
    statuses_by_user_id: &HashMap<String, String>,
    tz: &jiff::tz::TimeZone,
    today: jiff::civil::Date,
) -> Vec<TimelineRow> {
    build_timeline_rows_core(
        cache,
        item,
        users_by_id,
        current_user,
        TimelineBuildOptions {
            crt_enabled: display.collapsed_reply_threads,
            name_format: display.teammate_name_display.as_str(),
            military_time: display.use_military_time,
            compact: display.is_compact(),
            colorize_username: display.colorizes_usernames(),
            availability_status_on_posts: display.availability_status_on_posts,
            show_join_leave: true,
            tz,
            today,
        },
        statuses_by_user_id,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_timeline_rows_with_settings(
    cache: &ChannelChatCache,
    item: &SidebarChannelItem,
    users_by_id: &HashMap<String, MattermostUser>,
    current_user: &MattermostUser,
    display: &crate::settings::DisplaySettings,
    advanced: &crate::settings::AdvancedSettings,
    statuses_by_user_id: &HashMap<String, String>,
    tz: &jiff::tz::TimeZone,
    today: jiff::civil::Date,
) -> Vec<TimelineRow> {
    build_timeline_rows_core(
        cache,
        item,
        users_by_id,
        current_user,
        TimelineBuildOptions {
            crt_enabled: display.collapsed_reply_threads,
            name_format: display.teammate_name_display.as_str(),
            military_time: display.use_military_time,
            compact: display.is_compact(),
            colorize_username: display.colorizes_usernames(),
            availability_status_on_posts: display.availability_status_on_posts,
            show_join_leave: advanced.join_leave,
            tz,
            today,
        },
        statuses_by_user_id,
    )
}

fn is_join_leave_post_type(post_type: &str) -> bool {
    matches!(
        post_type,
        "system_join_leave"
            | "system_join_channel"
            | "system_leave_channel"
            | "system_add_remove"
            | "system_add_to_channel"
            | "system_remove_from_channel"
            | "system_join_team"
            | "system_leave_team"
            | "system_add_to_team"
            | "system_remove_from_team"
            | "system_combined_user_activity"
    )
}

fn props_involve_username(props: &serde_json::Value, username: &str) -> bool {
    if username.is_empty() {
        return false;
    }
    let direct_match = ["username", "addedUsername", "removedUsername"]
        .iter()
        .any(|key| props.get(key).and_then(|v| v.as_str()) == Some(username));
    if direct_match {
        return true;
    }
    props
        .get("user_activity_posts")
        .and_then(|v| v.as_array())
        .is_some_and(|nested| {
            nested.iter().any(|entry| {
                entry
                    .get("props")
                    .is_some_and(|nested_props| props_involve_username(nested_props, username))
            })
        })
}

fn should_filter_join_leave_post(
    post: &Post,
    show_join_leave: bool,
    current_username: &str,
) -> bool {
    if show_join_leave || !is_join_leave_post_type(&post.post_type) {
        return false;
    }
    !props_involve_username(&post.props, current_username)
}

fn build_timeline_rows_core(
    cache: &ChannelChatCache,
    item: &SidebarChannelItem,
    users_by_id: &HashMap<String, MattermostUser>,
    current_user: &MattermostUser,
    options: TimelineBuildOptions<'_>,
    statuses_by_user_id: &HashMap<String, String>,
) -> Vec<TimelineRow> {
    let TimelineBuildOptions {
        crt_enabled,
        name_format,
        military_time,
        compact,
        colorize_username,
        availability_status_on_posts,
        show_join_leave,
        tz,
        today,
    } = options;
    let mut rows = Vec::new();
    if cache.has_older {
        rows.push(TimelineRow::LoadOlder {
            is_loading: cache.is_loading_older,
        });
    } else {
        rows.push(build_channel_intro(item, users_by_id, tz));
    }

    let mut last_date: Option<jiff::civil::Date> = None;
    let mut new_messages_inserted = false;
    let mut prev_post_id: Option<String> = None;
    let mut prev_had_intervening_separator = false;

    for post_id in &cache.chronological_ids {
        let Some(post) = cache.posts_by_id.get(post_id) else {
            continue;
        };

        // Soft-deleted posts with no replies are hidden from the timeline.
        if post.delete_at > 0 && post.reply_count == 0 {
            continue;
        }

        // In Collapsed Reply Threads mode, replies live in the thread RHS panel.
        if crt_enabled && !post.root_id.is_empty() {
            continue;
        }

        if should_filter_join_leave_post(post, show_join_leave, &current_user.username) {
            continue;
        }

        let post_date = jiff::Timestamp::from_millisecond(post.create_at)
            .ok()
            .map(|ts| ts.to_zoned_datetime(tz.clone()).date());

        if let Some(date) = post_date
            && last_date != Some(date)
        {
            rows.push(TimelineRow::DateSeparator {
                label: format_date_separator(date, today),
            });
            last_date = Some(date);
            prev_had_intervening_separator = true;
        }

        if !new_messages_inserted
            && cache.initial_last_viewed_at > 0
            && post.create_at > cache.initial_last_viewed_at
            && post.user_id != current_user.id
        {
            rows.push(TimelineRow::NewMessagesSeparator);
            new_messages_inserted = true;
            prev_had_intervening_separator = true;
        }

        let timestamp = format_post_time(post.create_at, tz, military_time);

        if post.is_system() {
            rows.push(TimelineRow::SystemMessage {
                post_id: post.id.clone(),
                timestamp,
                message: post.message.clone(),
            });
            prev_post_id = Some(post.id.clone());
            prev_had_intervening_separator = true;
            continue;
        }

        let prev_post = prev_post_id
            .as_deref()
            .and_then(|id| cache.posts_by_id.get(id));

        let consecutive = !prev_had_intervening_separator
            && prev_post.is_some_and(|prev| {
                let same_thread_as_prev = prev.id == post.root_id
                    || (!post.root_id.is_empty() && prev.root_id == post.root_id)
                    || (post.root_id.is_empty() && prev.root_id.is_empty());
                prev.user_id == post.user_id
                    && !prev.user_id.is_empty()
                    && (post.create_at - prev.create_at).abs() <= POST_COLLAPSE_TIMEOUT_MS
                    && same_thread_as_prev
                    && !post.is_from_webhook()
                    && !prev.is_from_webhook()
                    && !prev.is_system()
            });

        let (author_name, author_initials, author_is_bot) =
            resolve_post_author(post, users_by_id, name_format);

        let reply_context = if !post.root_id.is_empty() {
            let same_thread_as_prev = prev_post
                .is_some_and(|prev| prev.id == post.root_id || prev.root_id == post.root_id);
            if !same_thread_as_prev {
                cache.posts_by_id.get(&post.root_id).map(|root| {
                    let (root_author_name, _, _) =
                        resolve_post_author(root, users_by_id, name_format);
                    ReplyContext {
                        root_id: root.id.clone(),
                        root_author_name,
                        root_snippet: if root.delete_at > 0 {
                            "(message deleted)".to_string()
                        } else {
                            snippet_from_message(&root.message)
                        },
                    }
                })
            } else {
                None
            }
        } else {
            None
        };

        let files = post
            .metadata
            .as_ref()
            .map(|m| m.files.clone())
            .unwrap_or_default();
        let priority = post.metadata.as_ref().and_then(|m| m.priority.clone());
        let attachments = post.attachments();
        let reactions = group_reactions(post, &current_user.id);
        let is_edited = post.edit_at > post.create_at && post.delete_at == 0;
        let is_deleted = post.delete_at > 0;

        let short_timestamp = timestamp
            .split_whitespace()
            .next()
            .unwrap_or(&timestamp)
            .to_string();

        let author_status = resolve_post_author_status(
            &post.user_id,
            author_is_bot,
            availability_status_on_posts,
            statuses_by_user_id,
        );

        rows.push(TimelineRow::Post {
            post_id: post.id.clone(),
            root_id: post.root_id.clone(),
            author_user_id: post.user_id.clone(),
            author_name,
            author_initials,
            author_is_bot,
            author_status,
            timestamp,
            short_timestamp,
            consecutive,
            compact,
            colorize_username,
            is_pinned: post.is_pinned,
            is_edited,
            is_deleted,
            message: post.message.clone(),
            reply_context,
            reply_count: post.reply_count,
            files,
            attachments,
            reactions,
            priority,
        });

        prev_post_id = Some(post.id.clone());
        prev_had_intervening_separator = false;
    }

    rows
}

fn render_header_channel_icon(
    kind: &SidebarChannelKind,
    avatar: Option<Arc<gpui_kit::Image>>,
    cx: &App,
) -> AnyElement {
    match kind {
        SidebarChannelKind::Public => icon(AssetIconName::Globe, 17., cx.theme().foreground, cx),
        SidebarChannelKind::Private => icon(AssetIconName::Lock, 17., cx.theme().foreground, cx),
        SidebarChannelKind::Direct {
            status, initials, ..
        } => {
            let dot_color = status_color(status);
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .size(rem(26.))
                .rounded_full()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .flex_shrink_0()
                .child(match avatar {
                    Some(image) => render_avatar_image(image),
                    None => Label::new(initials.clone())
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
                        .size(rem(8.))
                        .rounded_full()
                        .border_1()
                        .border_color(cx.theme().background)
                        .bg(dot_color),
                )
                .into_any_element()
        }
        SidebarChannelKind::Group { member_count } => div()
            .flex()
            .items_center()
            .justify_center()
            .size(rem(24.))
            .rounded(rem(5.))
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
            .flex_shrink_0()
            .child(
                Label::new(member_count.to_string())
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().foreground),
            )
            .into_any_element(),
    }
}

fn channel_kind_badge(kind: &SidebarChannelKind) -> &'static str {
    match kind {
        SidebarChannelKind::Public => "Channel",
        SidebarChannelKind::Private => "Private",
        SidebarChannelKind::Direct { .. } => "Direct",
        SidebarChannelKind::Group { .. } => "Group",
    }
}

fn status_display_label(status: &str) -> &'static str {
    match status {
        "online" => "Online",
        "away" => "Away",
        "dnd" => "Do Not Disturb",
        _ => "Offline",
    }
}

/// Normalizes a channel header or purpose into a single line for the 56px header bar.
fn format_channel_header_note(header: &str, purpose: &str) -> String {
    let raw = if !header.trim().is_empty() {
        header
    } else {
        purpose
    };
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn render_channel_header(
    app: &LoginApp,
    item: &SidebarChannelItem,
    cache: Option<&ChannelChatCache>,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let channel_id = item.channel.id.clone();
    let is_favorite = item.is_favorite;
    let header_note = format_channel_header_note(&item.channel.header, &item.channel.purpose);

    let dm_meta = match &item.kind {
        SidebarChannelKind::Direct {
            teammate_id,
            status,
            is_self,
            ..
        } => {
            let username = app
                .active_cache()
                .and_then(|c| c.users_by_id.get(teammate_id))
                .map(|u| format!("@{}", u.username));
            Some((username, status.clone(), *is_self))
        }
        _ => None,
    };

    let stats = cache.and_then(|c| c.stats.as_ref());
    let is_dm = matches!(item.kind, SidebarChannelKind::Direct { .. });
    let member_count = stats.map(|s| s.member_count).unwrap_or(0);
    let pinned_count = stats.map(|s| s.pinnedpost_count).unwrap_or(0);

    div()
        .h_flex()
        .w_full()
        .h(rem(56.))
        .overflow_hidden()
        .px_4()
        .items_center()
        .justify_between()
        .gap_3()
        .flex_shrink_0()
        .bg(cx.theme().background)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("chat-header-favorite-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(rem(26.))
                        .rounded(rem(5.))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .child(icon_filled(
                            AssetIconName::Star,
                            15.,
                            if is_favorite {
                                rgb(GOLD_STAR).into()
                            } else {
                                cx.theme().muted_foreground
                            },
                            is_favorite,
                            cx,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_favorite_channel(channel_id.clone(), cx);
                        })),
                )
                .child(render_header_channel_icon(
                    &item.kind,
                    match &item.kind {
                        SidebarChannelKind::Direct { teammate_id, .. } => {
                            app.avatar_image(teammate_id)
                        }
                        _ => None,
                    },
                    cx,
                ))
                .child(
                    div().flex_shrink_0().child(
                        Label::new(item.display_name.clone())
                            .text_base()
                            .font_semibold()
                            .text_color(cx.theme().foreground),
                    ),
                )
                .when_some(dm_meta, |this, (username, status, is_self)| {
                    this.when_some(username, |this, uname| {
                        this.child(
                            Label::new(uname)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                    })
                    .when(!is_self, |this| {
                        this.child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_1()
                                .px_1p5()
                                .py_0p5()
                                .rounded(rem(4.))
                                .bg(cx.theme().secondary)
                                .child(div().size(rem(6.)).rounded_full().bg(status_color(&status)))
                                .child(
                                    Label::new(status_display_label(&status))
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                    })
                })
                .when(!header_note.is_empty(), |this| {
                    this.child(
                        div()
                            .h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(1.))
                                    .h(rem(16.))
                                    .flex_shrink_0()
                                    .bg(cx.theme().border),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(header_note),
                            ),
                    )
                }),
        )
        .child(
            div()
                .h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .when(!is_dm && member_count > 0, |this| {
                    this.child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded(rem(5.))
                            .bg(cx.theme().secondary)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(icon(
                                AssetIconName::Users,
                                12.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new(member_count.to_string())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                })
                .when(pinned_count > 0, |this| {
                    this.child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded(rem(5.))
                            .bg(cx.theme().secondary)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(icon(
                                AssetIconName::Pin,
                                12.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new(pinned_count.to_string())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                })
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded(rem(5.))
                        .bg(cx.theme().secondary)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(
                            Label::new(channel_kind_badge(&item.kind))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child({
                    let at_limit = app.server_runtime.is_view_limit_reached();
                    let icon_color = if at_limit {
                        cx.theme().muted_foreground.opacity(0.45)
                    } else {
                        cx.theme().muted_foreground
                    };
                    Button::new("popout-channel-btn")
                        .xsmall()
                        .ghost()
                        .tooltip(if at_limit {
                            SharedString::from(crate::servers::format_view_limit_message(
                                app.server_runtime.view_limit(),
                            ))
                        } else {
                            SharedString::from("Pop Out")
                        })
                        .disabled(at_limit)
                        .child(icon(AssetIconName::ExternalLink, 14., icon_color, cx))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pop_out_active_channel(window, cx);
                        }))
                })
                .child(
                    div()
                        .id("chat-header-refresh-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(rem(28.))
                        .rounded(rem(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .child(icon(
                            AssetIconName::RefreshCw,
                            14.,
                            cx.theme().muted_foreground,
                            cx,
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_active_channel(cx);
                        })),
                ),
        )
}

const IMAGE_PREVIEW_MAX_WIDTH: f32 = 420.0;
const IMAGE_PREVIEW_MAX_HEIGHT: f32 = 300.0;

pub(crate) fn resolve_image_preview_expanded(
    collapse_previews: bool,
    override_state: Option<bool>,
) -> bool {
    override_state.unwrap_or(!collapse_previews)
}

pub(crate) fn bounded_image_preview_size(width: i32, height: i32) -> (f32, f32) {
    if width <= 0 || height <= 0 {
        return (320.0, 180.0);
    }
    let w = width as f32;
    let h = height as f32;
    let scale = (IMAGE_PREVIEW_MAX_WIDTH / w)
        .min(IMAGE_PREVIEW_MAX_HEIGHT / h)
        .min(1.0);
    ((w * scale).round(), (h * scale).round())
}

fn render_non_image_file_chip(file: &FileInfo, cx: &App) -> AnyElement {
    let ext = if file.extension.trim().is_empty() {
        "FILE".to_string()
    } else {
        file.extension.trim().to_uppercase()
    };
    let meta = format!("{ext} • {}", format_file_size(file.size));

    div()
        .h_flex()
        .items_center()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .max_w(rem(280.))
        .rounded(rem(6.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(rem(28.))
                .rounded(rem(5.))
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .flex_shrink_0()
                .child(icon(AssetIconName::FileText, 14., cx.theme().primary, cx)),
        )
        .child(
            div()
                .v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().foreground)
                        .child(if file.name.is_empty() {
                            "Attachment".to_string()
                        } else {
                            file.name.clone()
                        }),
                )
                .child(
                    Label::new(meta)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .into_any_element()
}

fn render_image_attachment(
    file: &FileInfo,
    app_ref: Option<&LoginApp>,
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> AnyElement {
    let ext = if file.extension.trim().is_empty() {
        "IMAGE".to_string()
    } else {
        file.extension.trim().to_uppercase()
    };
    let meta = format!("{ext} • {}", format_file_size(file.size));
    let file_name = if file.name.is_empty() {
        "Image attachment".to_string()
    } else {
        file.name.clone()
    };

    let (is_expanded, preview_state) = if let Some(app) = app_ref {
        (
            app.is_image_preview_expanded(&file.id),
            app.file_preview_state(&file.id).cloned(),
        )
    } else {
        app_weak
            .and_then(|w| w.upgrade())
            .map(|entity| {
                let app = entity.read(cx);
                (
                    app.is_image_preview_expanded(&file.id),
                    app.file_preview_state(&file.id).cloned(),
                )
            })
            .unwrap_or((true, None))
    };

    let toggle_icon = if is_expanded {
        AssetIconName::ChevronDown
    } else {
        AssetIconName::ChevronRight
    };
    let toggle_label = if is_expanded { "Collapse" } else { "Expand" };
    let file_id = file.id.clone();
    let has_preview_image = file.has_preview_image;
    let toggle_weak = app_weak.cloned();
    let toggle_id = SharedString::from(format!("image-preview-toggle-{}", file.id));

    let header = div()
        .h_flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .flex_1()
                .child(icon(AssetIconName::Image, 14., cx.theme().primary, cx))
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().foreground)
                        .child(file_name),
                )
                .child(
                    Label::new(meta)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .when(!file.id.is_empty(), |this| {
            this.child(
                div()
                    .id(toggle_id)
                    .h_flex()
                    .items_center()
                    .gap_1()
                    .px_1p5()
                    .py_0p5()
                    .rounded(rem(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().background))
                    .child(icon(toggle_icon, 12., cx.theme().muted_foreground, cx))
                    .child(
                        Label::new(toggle_label)
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(weak) = &toggle_weak {
                            let _ = weak.update(cx, |app, cx| {
                                app.toggle_image_preview(&file_id, has_preview_image, cx);
                            });
                        }
                    }),
            )
        });

    let (box_w, box_h) = bounded_image_preview_size(file.width, file.height);

    div()
        .v_flex()
        .max_w(rem(IMAGE_PREVIEW_MAX_WIDTH + 16.0))
        .rounded(rem(6.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .overflow_hidden()
        .child(header)
        .when(is_expanded, |this| {
            this.child(
                div().px_2().pb_2().child(match preview_state {
                    Some(FilePreviewState::Ready(image)) => div()
                        .w(rem(box_w))
                        .h(rem(box_h))
                        .max_w(rem(IMAGE_PREVIEW_MAX_WIDTH))
                        .max_h(rem(IMAGE_PREVIEW_MAX_HEIGHT))
                        .rounded(rem(4.))
                        .bg(cx.theme().background)
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(image).size_full().object_fit(ObjectFit::Contain))
                        .into_any_element(),
                    Some(FilePreviewState::Failed) => div()
                        .px_2()
                        .py_1p5()
                        .rounded(rem(4.))
                        .bg(cx.theme().background)
                        .child(
                            Label::new("Preview unavailable")
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .into_any_element(),
                    Some(FilePreviewState::Loading) | None => div()
                        .w(rem(box_w.min(240.0)))
                        .h(rem(box_h.min(120.0)))
                        .rounded(rem(4.))
                        .bg(cx.theme().background)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Label::new("Loading preview...")
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .into_any_element(),
                }),
            )
        })
        .into_any_element()
}

fn render_file_chips(
    files: &[FileInfo],
    app_ref: Option<&LoginApp>,
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> impl IntoElement {
    let non_images: Vec<&FileInfo> = files.iter().filter(|f| !is_image_file(f)).collect();
    let images: Vec<&FileInfo> = files.iter().filter(|f| is_image_file(f)).collect();

    div()
        .v_flex()
        .gap_2()
        .mt_1p5()
        .when(!images.is_empty(), |this| {
            this.child(
                div().v_flex().gap_2().children(
                    images
                        .into_iter()
                        .map(|file| render_image_attachment(file, app_ref, app_weak, cx)),
                ),
            )
        })
        .when(!non_images.is_empty(), |this| {
            this.child(
                div().h_flex().flex_wrap().gap_2().children(
                    non_images
                        .into_iter()
                        .map(|file| render_non_image_file_chip(file, cx)),
                ),
            )
        })
}

fn parse_hex_color(raw: &str) -> Option<Rgba> {
    let trimmed = raw.trim().trim_start_matches('#');
    if trimmed.len() == 6 {
        let val = u32::from_str_radix(trimmed, 16).ok()?;
        Some(rgb(val))
    } else {
        None
    }
}

fn attach_message_link_handlers(
    text_view: TextView,
    app_ref: Option<&LoginApp>,
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> TextView {
    let Some(app_weak) = app_weak else {
        return text_view;
    };
    let bridge = app_ref.map(|app| app.url_hover_bridge.clone()).or_else(|| {
        app_weak
            .upgrade()
            .map(|entity| entity.read(cx).url_hover_bridge.clone())
    });
    let click_app = app_weak.clone();
    let text_view = text_view.on_link_click(move |url, event, window, cx| {
        let is_middle = matches!(
            event,
            ClickEvent::Mouse(mouse) if mouse.down.button == MouseButton::Middle
        );
        let mods = event.modifiers();
        let open_mode = crate::links::link_open_mode(
            is_middle,
            mods.control,
            mods.platform,
            cfg!(target_os = "macos"),
        );
        let _ = click_app.update(cx, |this, cx| {
            this.handle_message_link_click(url.as_ref(), open_mode, window, cx);
        });
    });
    if let Some(bridge) = bridge {
        let hover_app = app_weak.clone();
        text_view.link_tooltip(move |url, window, cx| {
            crate::links::create_link_hover_tooltip(
                url.clone(),
                hover_app.clone(),
                bridge.clone(),
                window,
                cx,
            )
        })
    } else {
        text_view
    }
}

fn attachment_image_url(att: &MessageAttachment) -> Option<&str> {
    [att.image_url.trim(), att.thumb_url.trim()]
        .into_iter()
        .find(|url| {
            let lower = url.to_ascii_lowercase();
            lower.starts_with("http://") || lower.starts_with("https://")
        })
}

fn render_message_attachments(
    attachments: &[MessageAttachment],
    app_ref: Option<&LoginApp>,
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> impl IntoElement {
    div()
        .v_flex()
        .w_full()
        .gap_1p5()
        .mt_1p5()
        .children(attachments.iter().enumerate().map(|(idx, att)| {
            let accent = parse_hex_color(&att.color).unwrap_or_else(|| rgb(0x5d89ea));
            let title = if !att.title.trim().is_empty() {
                att.title.trim().to_string()
            } else if !att.author_name.trim().is_empty() {
                att.author_name.trim().to_string()
            } else {
                String::new()
            };
            let body = if !att.text.trim().is_empty() {
                att.text.trim().to_string()
            } else {
                att.fallback.trim().to_string()
            };

            div()
                .v_flex()
                .w_full()
                .gap_1()
                .when(!att.pretext.trim().is_empty(), |this| {
                    this.child(
                        Label::new(att.pretext.trim().to_string())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                })
                .child(
                    div()
                        .h_flex()
                        .w_full()
                        .rounded(rem(5.))
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().secondary)
                        .overflow_hidden()
                        .child(div().w(rem(3.)).flex_shrink_0().bg(accent))
                        .child(
                            div()
                                .v_flex()
                                .flex_1()
                                .min_w_0()
                                .px_3()
                                .py_2()
                                .gap_1()
                                .when(!title.is_empty(), |this| {
                                    this.child(
                                        Label::new(title.clone())
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(cx.theme().foreground),
                                    )
                                })
                                .when(!body.is_empty(), |this| {
                                    this.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(cx.theme().foreground)
                                            .child(attach_message_link_handlers(
                                                TextView::markdown(
                                                    SharedString::from(format!("att-md-{idx}")),
                                                    body,
                                                )
                                                .selectable(true),
                                                app_ref,
                                                app_weak,
                                                cx,
                                            )),
                                    )
                                })
                                .when(!att.fields.is_empty(), |this| {
                                    this.child(div().h_flex().flex_wrap().gap_3().pt_1().children(
                                        att.fields.iter().map(|field| {
                                            let val_str = match &field.value {
                                                serde_json::Value::String(s) => s.clone(),
                                                other => other.to_string(),
                                            };
                                            div()
                                                .v_flex()
                                                .min_w(rem(120.))
                                                .child(
                                                    Label::new(field.title.clone())
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(cx.theme().foreground),
                                                )
                                                .child(
                                                    Label::new(val_str)
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground),
                                                )
                                        }),
                                    ))
                                })
                                .when_some(
                                    attachment_image_url(att).map(ToOwned::to_owned),
                                    |this, url| {
                                        this.child(
                                            div()
                                                .max_w(rem(IMAGE_PREVIEW_MAX_WIDTH))
                                                .max_h(rem(IMAGE_PREVIEW_MAX_HEIGHT))
                                                .rounded(rem(4.))
                                                .overflow_hidden()
                                                .bg(cx.theme().background)
                                                .child(
                                                    img(SharedUri::from(url))
                                                        .max_w(rem(IMAGE_PREVIEW_MAX_WIDTH))
                                                        .max_h(rem(IMAGE_PREVIEW_MAX_HEIGHT))
                                                        .object_fit(ObjectFit::Contain),
                                                ),
                                        )
                                    },
                                )
                                .when(!att.footer.trim().is_empty(), |this| {
                                    this.child(
                                        Label::new(att.footer.trim().to_string())
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                }),
                        ),
                )
        }))
}

fn render_reactions(
    post_id: &str,
    row_key: &str,
    reactions: &[GroupedReaction],
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> impl IntoElement {
    div()
        .h_flex()
        .flex_wrap()
        .gap_1p5()
        .mt_1p5()
        .children(reactions.iter().enumerate().map(|(idx, reaction)| {
            let active = reaction.reacted_by_me;
            let pid = post_id.to_string();
            let ename = reaction.emoji_name.clone();
            let weak = app_weak.cloned();
            div()
                .id(SharedString::from(format!("reaction-{row_key}-{idx}")))
                .h_flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .border_1()
                .border_color(if active {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .bg(if active {
                    cx.theme().accent
                } else {
                    cx.theme().secondary
                })
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(render_emoji_glyph(reaction.display.clone(), 13., false, cx))
                .child(
                    Label::new(reaction.count.to_string())
                        .text_xs()
                        .font_medium()
                        .text_color(if active {
                            cx.theme().primary
                        } else {
                            cx.theme().muted_foreground
                        }),
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if let Some(weak) = &weak {
                        let _ = weak.update(cx, |app, cx| {
                            app.toggle_post_reaction(pid.clone(), ename.clone(), cx);
                        });
                    }
                })
        }))
}

fn is_long_message(message: &str) -> bool {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.chars().count() >= COLLAPSE_CHAR_THRESHOLD {
        return true;
    }
    let mut visual_lines = 0usize;
    for line in trimmed.split('\n') {
        let len = line.chars().count();
        visual_lines += len.div_ceil(COLLAPSE_CHARS_PER_LINE).max(1);
        if visual_lines >= COLLAPSE_VISUAL_LINE_THRESHOLD {
            return true;
        }
    }
    false
}

fn render_show_more_button(
    post_id: &str,
    is_expanded: bool,
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> impl IntoElement {
    let label = if is_expanded {
        "Show less"
    } else {
        "Show more"
    };
    let icon_name = if is_expanded {
        AssetIconName::ChevronUp
    } else {
        AssetIconName::ChevronDown
    };
    let pid = post_id.to_string();
    let weak = app_weak.cloned();

    div().h_flex().w_full().justify_center().pt_1().child(
        div()
            .id(SharedString::from(format!("show-more-btn-{post_id}")))
            .h_flex()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .rounded_full()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .cursor_pointer()
            .hover(|s| s.bg(cx.theme().secondary_hover))
            .child(icon(icon_name, 12., cx.theme().primary, cx))
            .child(
                Label::new(label)
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().primary),
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if let Some(weak) = &weak {
                    let _ = weak.update(cx, |app, cx| {
                        app.toggle_post_expanded(pid.clone(), cx);
                    });
                }
            }),
    )
}

const ASCII_EMOTICONS: &[(&str, &str)] = &[
    ("O:-)", "😇"),
    ("O:)", "😇"),
    (">:-(", "😠"),
    (">:(", "😠"),
    (">:-)", "😈"),
    (">:)", "😈"),
    (":'-(", "😢"),
    (":'(", "😢"),
    ("</3", "💔"),
    ("<3", "❤️"),
    (":-)", "🙂"),
    (":)", "🙂"),
    (":-D", "😀"),
    (":D", "😀"),
    (";-)", "😉"),
    (";)", "😉"),
    (":-P", "😛"),
    (":P", "😛"),
    (":-p", "😛"),
    (":p", "😛"),
    (":-(", "🙁"),
    (":(", "🙁"),
    (":-O", "😮"),
    (":O", "😮"),
    (":-o", "😮"),
    (":o", "😮"),
    (":-S", "😖"),
    (":S", "😖"),
    (":-s", "😖"),
    (":s", "😖"),
    (":-|", "😐"),
    (":|", "😐"),
    (":-/", "😕"),
    (":/", "😕"),
    (":-*", "😘"),
    (":*", "😘"),
    ("B-)", "😎"),
    ("B)", "😎"),
    ("8-)", "😎"),
    ("8)", "😎"),
    ("XD", "😆"),
    ("xD", "😆"),
];

fn is_emoticon_trailing_boundary(rest: &str) -> bool {
    match rest.chars().next() {
        None => true,
        Some(ch) => {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '.' | ',' | '!' | '?' | ';' | ':' | ')' | ']' | '"' | '\''
                )
        }
    }
}

fn replace_emoticons_in_prose(segment: &str, out: &mut String) {
    let mut i = 0;
    while i < segment.len() {
        let prev_ok = i == 0
            || segment[..i]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);

        if prev_ok {
            let tail = &segment[i..];
            if let Some(&(ascii, emoji)) = ASCII_EMOTICONS.iter().find(|&&(pat, _)| {
                tail.starts_with(pat) && is_emoticon_trailing_boundary(&tail[pat.len()..])
            }) {
                out.push_str(emoji);
                i += ascii.len();
                continue;
            }
        }

        let ch = segment[i..].chars().next().expect("valid utf-8 boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
}

fn strip_up_to_three_leading_spaces(line: &str) -> &str {
    line.strip_prefix("   ")
        .or_else(|| line.strip_prefix("  "))
        .or_else(|| line.strip_prefix(' '))
        .unwrap_or(line)
}

fn parse_fence_opener(line: &str) -> Option<(char, usize)> {
    let trimmed = strip_up_to_three_leading_spaces(line);
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    // Backtick info strings cannot contain backticks in CommonMark.
    if first == '`' && trimmed[count..].contains('`') {
        return None;
    }
    Some((first, count))
}

fn is_fence_closer(line: &str, fence_char: char, min_len: usize) -> bool {
    let trimmed = strip_up_to_three_leading_spaces(line);
    let count = trimmed.chars().take_while(|&c| c == fence_char).count();
    count >= min_len && trimmed[count * fence_char.len_utf8()..].trim().is_empty()
}

fn find_closing_backticks(text: &str, tick_len: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            if i - start == tick_len {
                return Some(i);
            }
        } else {
            i += 1;
        }
    }
    None
}

fn replace_emoticons_outside_inline_code(text: &str, out: &mut String) {
    let mut prose_start = 0;
    let mut i = 0;
    let bytes = text.as_bytes();

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let tick_start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let tick_len = i - tick_start;
            if let Some(close_rel) = find_closing_backticks(&text[i..], tick_len) {
                replace_emoticons_in_prose(&text[prose_start..tick_start], out);
                let code_end = i + close_rel;
                out.push_str(&text[tick_start..code_end]);
                i = code_end;
                prose_start = code_end;
            }
        } else {
            let ch = text[i..].chars().next().expect("valid utf-8 boundary");
            i += ch.len_utf8();
        }
    }

    if prose_start < text.len() {
        replace_emoticons_in_prose(&text[prose_start..], out);
    }
}

pub(crate) fn format_post_message_text<'a>(
    message: &'a str,
    render_emoticons_as_emoji: bool,
) -> std::borrow::Cow<'a, str> {
    if !render_emoticons_as_emoji || message.is_empty() {
        return std::borrow::Cow::Borrowed(message);
    }

    let mut out = String::with_capacity(message.len());
    let mut active_fence: Option<(char, usize)> = None;
    let mut prose_buf = String::new();

    for line in message.split_inclusive('\n') {
        let line_no_nl = line.strip_suffix('\n').unwrap_or(line);
        let line_no_cr = line_no_nl.strip_suffix('\r').unwrap_or(line_no_nl);

        if let Some((fence_char, min_len)) = active_fence {
            out.push_str(line);
            if is_fence_closer(line_no_cr, fence_char, min_len) {
                active_fence = None;
            }
        } else if let Some(fence) = parse_fence_opener(line_no_cr) {
            if !prose_buf.is_empty() {
                replace_emoticons_outside_inline_code(&prose_buf, &mut out);
                prose_buf.clear();
            }
            out.push_str(line);
            active_fence = Some(fence);
        } else {
            prose_buf.push_str(line);
        }
    }

    if !prose_buf.is_empty() {
        replace_emoticons_outside_inline_code(&prose_buf, &mut out);
    }

    std::borrow::Cow::Owned(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PostBodyRenderMode {
    Markdown,
    PlainText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PostBodyProjection {
    pub mode: PostBodyRenderMode,
    pub text: String,
    pub highlight_ranges: Vec<std::ops::Range<usize>>,
    pub is_long: bool,
}

#[cfg(test)]
pub(crate) fn project_post_body(
    message: &str,
    enable_formatting: bool,
    render_emoticons_as_emoji: bool,
) -> PostBodyProjection {
    project_post_body_with_keywords(message, enable_formatting, render_emoticons_as_emoji, &[])
}

pub(crate) fn project_post_body_with_keywords(
    message: &str,
    enable_formatting: bool,
    render_emoticons_as_emoji: bool,
    highlight_keys: &[crate::keywords::KeywordPattern],
) -> PostBodyProjection {
    let is_long = is_long_message(message);
    if !enable_formatting {
        let highlight_ranges = crate::keywords::find_highlight_ranges(message, highlight_keys);
        return PostBodyProjection {
            mode: PostBodyRenderMode::PlainText,
            text: message.to_string(),
            highlight_ranges,
            is_long,
        };
    }

    let rendered = format_post_message_text(message, render_emoticons_as_emoji);
    let highlighted = crate::keywords::highlight_markdown_prose(&rendered, highlight_keys);
    PostBodyProjection {
        mode: PostBodyRenderMode::Markdown,
        text: highlighted.into_owned(),
        highlight_ranges: Vec::new(),
        is_long,
    }
}

fn render_post_message_body(
    post_id: &str,
    message: &str,
    is_expanded: bool,
    enable_formatting: bool,
    render_emoticons_as_emoji: bool,
    highlight_keys: &[crate::keywords::KeywordPattern],
    app_ref: Option<&LoginApp>,
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> AnyElement {
    let projection = project_post_body_with_keywords(
        message,
        enable_formatting,
        render_emoticons_as_emoji,
        highlight_keys,
    );
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    projection.text.hash(&mut hasher);
    projection.highlight_ranges.hash(&mut hasher);
    let text_hash = hasher.finish();

    let body_element: AnyElement = match projection.mode {
        PostBodyRenderMode::Markdown => attach_message_link_handlers(
            TextView::markdown(
                SharedString::from(format!("post-md-{post_id}-{text_hash:x}")),
                projection.text,
            )
            .selectable(true),
            app_ref,
            app_weak,
            cx,
        )
        .into_any_element(),
        PostBodyRenderMode::PlainText => {
            let mut plain = SelectableText::new(
                SharedString::from(format!("post-plain-{post_id}-{text_hash:x}")),
                projection.text,
            );
            if !projection.highlight_ranges.is_empty() {
                let highlight_style = HighlightStyle {
                    background_color: Some(cx.theme().warning.opacity(0.28)),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                };
                plain = plain.highlights(
                    projection
                        .highlight_ranges
                        .into_iter()
                        .map(move |range| (range, highlight_style)),
                );
            }
            plain.into_any_element()
        }
    };

    if !projection.is_long {
        return div()
            .w_full()
            .min_w_0()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(body_element)
            .into_any_element();
    }

    if is_expanded {
        div()
            .v_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .child(body_element),
            )
            .child(render_show_more_button(post_id, true, app_weak, cx))
            .into_any_element()
    } else {
        div()
            .v_flex()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .max_h(rem(MAX_COLLAPSED_POST_HEIGHT))
                    .overflow_hidden()
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .child(body_element)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(rem(56.))
                            .bg(linear_gradient(
                                0.,
                                linear_color_stop(cx.theme().background, 0.),
                                linear_color_stop(cx.theme().background.opacity(0.), 1.),
                            )),
                    ),
            )
            .child(render_show_more_button(post_id, false, app_weak, cx))
            .into_any_element()
    }
}

fn click_anchor(event: &ClickEvent) -> Point<Pixels> {
    match event {
        ClickEvent::Mouse(mouse) => point(mouse.down.position.x, mouse.down.position.y + px(14.)),
        _ => point(px(480.), px(160.)),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_post_hover_actions(
    post_id: &str,
    row_key: &str,
    channel_id: &str,
    quick_emojis: &[String],
    show_quick_reactions: bool,
    reactions: &[GroupedReaction],
    is_saved: bool,
    open_overlay_kind: Option<&PostOverlayKind>,
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> impl IntoElement {
    let emoji_active = matches!(open_overlay_kind, Some(PostOverlayKind::EmojiPicker));
    let menu_active = matches!(
        open_overlay_kind,
        Some(PostOverlayKind::ActionMenu | PostOverlayKind::RemindMenu)
    );

    div()
        .id(SharedString::from(format!("post-actions-{row_key}")))
        .absolute()
        .top(rem(2.))
        .right(rem(16.))
        .h_flex()
        .items_center()
        .gap_0p5()
        .px_1()
        .py_0p5()
        .rounded(rem(7.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .shadow_md()
        .on_click(|_, _, cx| cx.stop_propagation())
        .when(show_quick_reactions, |this| {
            this.children(quick_emojis.iter().enumerate().map(|(idx, emoji_name)| {
                let reacted = reactions.iter().any(|r| {
                    r.reacted_by_me
                        && (r.emoji_name == *emoji_name
                            || (matches!(r.emoji_name.as_str(), "+1" | "thumbsup")
                                && matches!(emoji_name.as_str(), "+1" | "thumbsup")))
                });
                let pid = post_id.to_string();
                let ename = emoji_name.clone();
                let weak = app_weak.cloned();
                div()
                    .id(SharedString::from(format!("quick-react-{row_key}-{idx}")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(rem(26.))
                    .rounded(rem(5.))
                    .cursor_pointer()
                    .when(reacted, |s| s.bg(cx.theme().accent))
                    .hover(|s| s.bg(cx.theme().secondary_hover))
                    .child(render_emoji_glyph(
                        emoji_display(emoji_name),
                        15.,
                        false,
                        cx,
                    ))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(weak) = &weak {
                            let _ = weak.update(cx, |app, cx| {
                                app.toggle_post_reaction(pid.clone(), ename.clone(), cx);
                            });
                        }
                    })
            }))
            .child(div().w(px(1.)).h(rem(16.)).bg(cx.theme().border).mx_0p5())
        })
        .child({
            let pid = post_id.to_string();
            let rkey = row_key.to_string();
            let ch_id = channel_id.to_string();
            let weak = app_weak.cloned();
            div()
                .id(SharedString::from(format!("post-emoji-btn-{row_key}")))
                .flex()
                .items_center()
                .justify_center()
                .size(rem(26.))
                .rounded(rem(5.))
                .cursor_pointer()
                .when(emoji_active, |s| s.bg(cx.theme().secondary_hover))
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(icon(
                    AssetIconName::Sticker,
                    14.,
                    if emoji_active {
                        cx.theme().primary
                    } else {
                        cx.theme().muted_foreground
                    },
                    cx,
                ))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    let anchor = click_anchor(event);
                    if let Some(weak) = &weak {
                        let _ = weak.update(cx, |app, cx| {
                            app.open_post_overlay(
                                pid.clone(),
                                rkey.clone(),
                                ch_id.clone(),
                                PostOverlayKind::EmojiPicker,
                                anchor,
                                Some(window),
                                cx,
                            );
                        });
                    }
                })
        })
        .child({
            let pid = post_id.to_string();
            let weak = app_weak.cloned();
            div()
                .id(SharedString::from(format!("post-save-btn-{row_key}")))
                .flex()
                .items_center()
                .justify_center()
                .size(rem(26.))
                .rounded(rem(5.))
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(icon_filled(
                    AssetIconName::Bookmark,
                    14.,
                    if is_saved {
                        rgb(GOLD_STAR).into()
                    } else {
                        cx.theme().muted_foreground
                    },
                    is_saved,
                    cx,
                ))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if let Some(weak) = &weak {
                        let _ = weak.update(cx, |app, cx| {
                            app.toggle_save_post(pid.clone(), cx);
                        });
                    }
                })
        })
        .child({
            let pid = post_id.to_string();
            let weak = app_weak.cloned();
            div()
                .id(SharedString::from(format!("post-reply-btn-{row_key}")))
                .flex()
                .items_center()
                .justify_center()
                .size(rem(26.))
                .rounded(rem(5.))
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(icon(
                    AssetIconName::Reply,
                    14.,
                    cx.theme().muted_foreground,
                    cx,
                ))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    if let Some(weak) = &weak {
                        let _ = weak.update(cx, |app, cx| {
                            app.reply_to_post(pid.clone(), Some(window), cx);
                        });
                    }
                })
        })
        .child({
            let pid = post_id.to_string();
            let rkey = row_key.to_string();
            let ch_id = channel_id.to_string();
            let weak = app_weak.cloned();
            div()
                .id(SharedString::from(format!("post-more-btn-{row_key}")))
                .flex()
                .items_center()
                .justify_center()
                .size(rem(26.))
                .rounded(rem(5.))
                .cursor_pointer()
                .when(menu_active, |s| s.bg(cx.theme().secondary_hover))
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .child(icon(
                    AssetIconName::Ellipsis,
                    14.,
                    if menu_active {
                        cx.theme().primary
                    } else {
                        cx.theme().muted_foreground
                    },
                    cx,
                ))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    let anchor = click_anchor(event);
                    if let Some(weak) = &weak {
                        let _ = weak.update(cx, |app, cx| {
                            app.open_post_overlay(
                                pid.clone(),
                                rkey.clone(),
                                ch_id.clone(),
                                PostOverlayKind::ActionMenu,
                                anchor,
                                Some(window),
                                cx,
                            );
                        });
                    }
                })
        })
}

pub(crate) fn should_open_thread_on_post_click(
    allow_reply_action: bool,
    is_deleted: bool,
    click_to_reply: bool,
) -> bool {
    allow_reply_action && !is_deleted && click_to_reply
}

struct PostRowInput<'a> {
    post_id: &'a str,
    row_key: &'a str,
    expand_key: &'a str,
    channel_id: &'a str,
    root_id: &'a str,
    author_user_id: &'a str,
    author_name: &'a str,
    author_initials: &'a str,
    author_is_bot: bool,
    timestamp: &'a str,
    short_timestamp: &'a str,
    message: &'a str,
    reply_context: Option<&'a ReplyContext>,
    reply_count: i64,
    files: &'a [FileInfo],
    attachments: &'a [MessageAttachment],
    reactions: &'a [GroupedReaction],
    priority: Option<&'a PostPriorityMetadata>,
}

struct PostDisplayOptions<'a> {
    author_avatar: Option<Arc<gpui_kit::Image>>,
    author_status: Option<&'a str>,
    consecutive: bool,
    compact: bool,
    colorize_username: bool,
    is_pinned: bool,
    is_edited: bool,
    is_deleted: bool,
    is_expanded: bool,
    allow_reply_action: bool,
    show_thread_chip: bool,
    is_last: bool,
    highlight_keys: &'a [crate::keywords::KeywordPattern],
}

fn attach_author_and_badges(
    container: Div,
    author_name: &str,
    author_name_color: Hsla,
    author_is_bot: bool,
    timestamp: Option<&str>,
    is_pinned: bool,
    is_saved: bool,
    priority: Option<&PostPriorityMetadata>,
    show_badge_labels: bool,
    cx: &App,
) -> Div {
    container
        .child(
            Label::new(author_name.to_string())
                .text_sm()
                .font_semibold()
                .text_color(author_name_color),
        )
        .when(author_is_bot, |this| {
            let badge = if show_badge_labels {
                div().px_1p5()
            } else {
                div().px_1()
            };
            this.child(
                badge.py_0p5().rounded(rem(4.)).bg(rgb(BOT_BADGE_BG)).child(
                    Label::new("BOT")
                        .text_xs()
                        .font_bold()
                        .text_color(rgb(0xffffff)),
                ),
            )
        })
        .when_some(timestamp, |this, ts| {
            this.child(
                Label::new(ts.to_string())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
        })
        .when(is_pinned, |this| {
            let pin_icon = icon(AssetIconName::Pin, 11., rgb(PIN_BADGE_COLOR), cx);
            if show_badge_labels {
                this.child(
                    div().h_flex().items_center().gap_1().child(pin_icon).child(
                        Label::new("Pinned")
                            .text_xs()
                            .text_color(rgb(PIN_BADGE_COLOR)),
                    ),
                )
            } else {
                this.child(pin_icon)
            }
        })
        .when(is_saved, |this| {
            let bookmark_icon = icon_filled(AssetIconName::Bookmark, 11., rgb(GOLD_STAR), true, cx);
            if show_badge_labels {
                this.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .child(bookmark_icon)
                        .child(Label::new("Saved").text_xs().text_color(rgb(GOLD_STAR))),
                )
            } else {
                this.child(bookmark_icon)
            }
        })
        .when_some(
            priority.and_then(|p| render_post_priority_badge(p, cx)),
            |this, badge| this.child(badge),
        )
}

struct PostRowUiState {
    hovered: bool,
    focused: bool,
    overlay_kind: Option<PostOverlayKind>,
    saved: bool,
    quick_emojis: Vec<String>,
    click_to_reply: bool,
    show_quick_reactions: bool,
    enable_formatting: bool,
    render_emoticons_as_emoji: bool,
}

fn post_row_ui_state(app: &LoginApp, row_key: &str, post_id: &str) -> PostRowUiState {
    let hovered = app.hovered_post_key.as_deref() == Some(row_key);
    let focused = app
        .highlighted_post_id
        .as_ref()
        .is_some_and(|(id, _)| id == post_id);
    let overlay_kind = app
        .post_overlay
        .as_ref()
        .filter(|o| o.row_key == row_key)
        .map(|o| o.kind.clone());
    let saved = is_post_saved(&app.preferences, post_id);
    let quick_emojis = app.quick_reaction_emojis.clone();
    let display = app.display_settings();
    let advanced = app.advanced_settings();
    PostRowUiState {
        hovered,
        focused,
        overlay_kind,
        saved,
        quick_emojis,
        click_to_reply: display.click_to_reply,
        show_quick_reactions: display.quick_reactions_active(),
        enable_formatting: advanced.formatting,
        render_emoticons_as_emoji: display.render_emoticons_as_emoji,
    }
}

fn render_post_row_element(
    post: PostRowInput<'_>,
    display: PostDisplayOptions<'_>,
    app_ref: Option<&LoginApp>,
    app_weak: Option<WeakEntity<LoginApp>>,
    cx: &App,
) -> AnyElement {
    let PostRowInput {
        post_id,
        row_key,
        expand_key,
        channel_id,
        root_id,
        author_user_id,
        author_name,
        author_initials,
        author_is_bot,
        timestamp,
        short_timestamp,
        message,
        reply_context,
        reply_count,
        files,
        attachments,
        reactions,
        priority,
    } = post;
    let PostDisplayOptions {
        author_avatar,
        author_status,
        consecutive,
        compact,
        colorize_username,
        is_pinned,
        is_edited,
        is_deleted,
        is_expanded,
        allow_reply_action,
        show_thread_chip,
        is_last,
        highlight_keys,
    } = display;
    let post_id_owned = post_id.to_string();
    let row_key_owned = row_key.to_string();
    let is_inline_reply = allow_reply_action && !root_id.is_empty();
    let thread_root_id = if root_id.is_empty() {
        post_id.to_string()
    } else {
        root_id.to_string()
    };
    let row_id = SharedString::from(format!("chat-post-{row_key}"));

    let ui_state = if let Some(app) = app_ref {
        post_row_ui_state(app, row_key, post_id)
    } else {
        app_weak
            .as_ref()
            .and_then(|w| w.upgrade())
            .map(|entity| post_row_ui_state(entity.read(cx), row_key, post_id))
            .unwrap_or_else(|| PostRowUiState {
                hovered: false,
                focused: false,
                overlay_kind: None,
                saved: false,
                quick_emojis: vec!["+1".into(), "birthday".into(), "tada".into()],
                click_to_reply: true,
                show_quick_reactions: true,
                enable_formatting: true,
                render_emoticons_as_emoji: true,
            })
    };
    let is_hovered = ui_state.hovered;
    let open_overlay_kind = ui_state.overlay_kind;
    let is_saved = ui_state.saved;
    let quick_emojis = ui_state.quick_emojis;
    let click_to_reply = ui_state.click_to_reply;
    let show_quick_reactions = ui_state.show_quick_reactions;
    let enable_formatting = ui_state.enable_formatting;
    let render_emoticons_as_emoji = ui_state.render_emoticons_as_emoji;
    let show_hover_bar = !is_deleted && (is_hovered || open_overlay_kind.is_some());
    let is_dark = cx.theme().mode.is_dark();
    let author_name_color = if compact && colorize_username {
        let key = if author_user_id.is_empty() {
            author_name
        } else {
            author_user_id
        };
        rgb(author_username_color(key, is_dark)).into()
    } else {
        cx.theme().foreground
    };

    let hover_weak = app_weak.clone();
    let hover_row_key = row_key_owned.clone();

    div()
        .id(row_id)
        .relative()
        .h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .px_5()
        .when(compact, |this| {
            this.pt_1()
                .pb(if is_last { rem(20.) } else { rem(2.) })
                .gap_2()
        })
        .when(!compact, |this| {
            this.when(!consecutive, |this| this.pt_3())
                .when(consecutive, |this| this.pt_0p5())
                .pb(if is_last { rem(20.) } else { rem(4.) })
                .gap_3()
        })
        .when(ui_state.focused, |this| {
            this.bg(cx.theme().primary.opacity(0.12))
        })
        .when(show_hover_bar && !ui_state.focused, |this| {
            this.bg(cx.theme().secondary.opacity(0.45))
        })
        .hover(|s| s.bg(cx.theme().secondary.opacity(0.45)))
        .on_hover(move |hovered, _window, cx| {
            if let Some(weak) = &hover_weak {
                let _ = weak.update(cx, |app, cx| {
                    if *hovered {
                        if app.hovered_post_key.as_deref() != Some(hover_row_key.as_str()) {
                            app.hovered_post_key = Some(hover_row_key.clone());
                            cx.notify();
                        }
                    } else if app.hovered_post_key.as_deref() == Some(hover_row_key.as_str()) {
                        app.hovered_post_key = None;
                        cx.notify();
                    }
                });
            }
        })
        .when(
            should_open_thread_on_post_click(allow_reply_action, is_deleted, click_to_reply),
            |this| {
                let reply_target_id = thread_root_id.clone();
                let weak = app_weak.clone();
                this.cursor_pointer().on_click(move |event, window, cx| {
                    // Ignore drag-releases so selecting message text does not open the thread.
                    if let ClickEvent::Mouse(mouse) = event {
                        let dx = f32::from(mouse.up.position.x - mouse.down.position.x);
                        let dy = f32::from(mouse.up.position.y - mouse.down.position.y);
                        if dx * dx + dy * dy > 16.0 {
                            return;
                        }
                    }
                    if let Some(weak) = &weak {
                        let _ = weak.update(cx, |app, cx| {
                            app.open_thread(reply_target_id.clone(), Some(window), cx);
                        });
                    }
                })
            },
        )
        .when(!compact, |this| {
            this.child(
                // Left gutter: 36px avatar on full posts, or subtle timestamp spacer on consecutive posts.
                div()
                    .w(rem(36.))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .when(!consecutive, |this| {
                        this.pt_0p5().child(
                            div()
                                .relative()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(rem(34.))
                                .rounded_full()
                                .bg(cx.theme().secondary)
                                .border_1()
                                .border_color(cx.theme().border)
                                .child(if let Some(image) = author_avatar {
                                    render_avatar_image(image)
                                } else if author_is_bot {
                                    icon(AssetIconName::Bot, 16., cx.theme().primary, cx)
                                } else {
                                    Label::new(author_initials.to_string())
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground)
                                        .into_any_element()
                                })
                                .when_some(author_status, |this, status| {
                                    this.child(
                                        div()
                                            .absolute()
                                            .right(px(-1.))
                                            .bottom(px(-1.))
                                            .size(rem(10.))
                                            .rounded_full()
                                            .border_2()
                                            .border_color(cx.theme().background)
                                            .bg(status_color(status)),
                                    )
                                }),
                        )
                    })
                    .when(consecutive, |this| {
                        this.pt_1().child(
                            Label::new(short_timestamp.to_string())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground.opacity(0.65)),
                        )
                    }),
            )
        })
        .child(
            div()
                .v_flex()
                .flex_1()
                .min_w_0()
                .when(!compact && !consecutive, |this| {
                    this.child(attach_author_and_badges(
                        div().h_flex().items_center().flex_wrap().gap_2().mb_0p5(),
                        author_name,
                        author_name_color,
                        author_is_bot,
                        Some(timestamp),
                        is_pinned,
                        is_saved,
                        priority,
                        true,
                        cx,
                    ))
                })
                .child({
                    let body_column = div()
                        .v_flex()
                        .flex_1()
                        .w_full()
                        .min_w_0()
                        .when(is_inline_reply, |this| {
                            this.mt_0p5()
                                .pl_2p5()
                                .border_l_2()
                                .border_color(cx.theme().muted_foreground.opacity(0.45))
                        })
                        .when_some(reply_context, |this, reply| {
                            let reply_root_id = reply.root_id.clone();
                            let weak = app_weak.clone();
                            this.child(
                                div()
                                    .id(SharedString::from(format!("reply-context-{row_key}")))
                                    .h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .mb_1()
                                    .pr_1p5()
                                    .py_0p5()
                                    .rounded(rem(4.))
                                    .when(allow_reply_action, |this| {
                                        this.cursor_pointer()
                                            .hover(|s| s.bg(cx.theme().secondary.opacity(0.7)))
                                            .on_click(move |_, window, cx| {
                                                cx.stop_propagation();
                                                if let Some(weak) = &weak {
                                                    let _ = weak.update(cx, |app, cx| {
                                                        app.open_thread(
                                                            reply_root_id.clone(),
                                                            Some(window),
                                                            cx,
                                                        );
                                                    });
                                                }
                                            })
                                    })
                                    .child(icon(
                                        AssetIconName::CornerDownRight,
                                        12.,
                                        cx.theme().muted_foreground,
                                        cx,
                                    ))
                                    .child(
                                        Label::new(format!(
                                            "Replying to {}",
                                            reply.root_author_name
                                        ))
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().muted_foreground),
                                    )
                                    .when(!reply.root_snippet.is_empty(), |this| {
                                        this.child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(reply.root_snippet.clone()),
                                        )
                                    }),
                            )
                        })
                        .when(is_deleted, |this| {
                            this.child(
                                Label::new("(message deleted)")
                                    .text_sm()
                                    .italic()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        })
                        .when(!is_deleted && !message.trim().is_empty(), |this| {
                            this.child(render_post_message_body(
                                expand_key,
                                message,
                                is_expanded,
                                enable_formatting,
                                render_emoticons_as_emoji,
                                &highlight_keys,
                                app_ref,
                                app_weak.as_ref(),
                                cx,
                            ))
                        })
                        .when(is_edited, |this| {
                            this.child(
                                Label::new("(edited)")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        })
                        .when(!files.is_empty(), |this| {
                            this.child(render_file_chips(files, app_ref, app_weak.as_ref(), cx))
                        })
                        .when(!attachments.is_empty(), |this| {
                            this.child(render_message_attachments(
                                attachments,
                                app_ref,
                                app_weak.as_ref(),
                                cx,
                            ))
                        })
                        .when(!reactions.is_empty(), |this| {
                            this.child(render_reactions(
                                post_id,
                                row_key,
                                reactions,
                                app_weak.as_ref(),
                                cx,
                            ))
                        });

                    if compact {
                        div()
                            .h_flex()
                            .w_full()
                            .min_w_0()
                            .items_start()
                            .gap_2()
                            .child(attach_author_and_badges(
                                div()
                                    .h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1p5()
                                    .pt_0p5()
                                    .child(
                                        Label::new(short_timestamp.to_string())
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground.opacity(0.8)),
                                    ),
                                author_name,
                                author_name_color,
                                author_is_bot,
                                None,
                                is_pinned,
                                is_saved,
                                priority,
                                false,
                                cx,
                            ))
                            .child(body_column)
                            .into_any_element()
                    } else {
                        body_column.into_any_element()
                    }
                })
                .when(show_thread_chip && reply_count > 0, |this| {
                    let reply_label = if reply_count == 1 {
                        "1 reply".to_string()
                    } else {
                        format!("{reply_count} replies")
                    };
                    let pid = post_id_owned.clone();
                    let weak = app_weak.clone();
                    this.child(
                        div()
                            .id(SharedString::from(format!("thread-chip-{row_key}")))
                            .h_flex()
                            .items_center()
                            .gap_1p5()
                            .mt_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded(rem(6.))
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().secondary)
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().secondary_hover))
                            .child(icon(
                                AssetIconName::MessageSquare,
                                12.,
                                cx.theme().primary,
                                cx,
                            ))
                            .child(
                                Label::new(reply_label)
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().primary),
                            )
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                if let Some(weak) = &weak {
                                    let _ = weak.update(cx, |app, cx| {
                                        app.open_thread(pid.clone(), Some(window), cx);
                                    });
                                }
                            }),
                    )
                }),
        )
        .when(show_hover_bar, |this| {
            this.child(render_post_hover_actions(
                post_id,
                row_key,
                channel_id,
                &quick_emojis,
                show_quick_reactions,
                reactions,
                is_saved,
                open_overlay_kind.as_ref(),
                app_weak.as_ref(),
                cx,
            ))
        })
        .into_any_element()
}

fn render_timeline_row(
    row: &TimelineRow,
    is_last: bool,
    channel_id: &str,
    crt_enabled: bool,
    expanded_post_ids: &HashSet<String>,
    highlight_keys: &[crate::keywords::KeywordPattern],
    app_weak: &WeakEntity<LoginApp>,
    cx: &App,
) -> AnyElement {
    match row {
        TimelineRow::LoadOlder { is_loading } => {
            let is_loading = *is_loading;
            let ch_id = channel_id.to_string();
            let weak = app_weak.clone();
            div()
                .h_flex()
                .w_full()
                .justify_center()
                .py_3()
                .child(
                    div()
                        .id(SharedString::from(format!("load-older-{channel_id}")))
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .px_3p5()
                        .py_1p5()
                        .rounded_full()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().secondary)
                        .when(!is_loading, |this| {
                            this.cursor_pointer()
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                        })
                        .when(is_loading, |this| {
                            this.child(icon(
                                AssetIconName::LoaderCircle,
                                13.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                        })
                        .child(
                            Label::new(if is_loading {
                                "Loading older messages..."
                            } else {
                                "Load older messages"
                            })
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().foreground),
                        )
                        .on_click(move |_, _, cx| {
                            if !is_loading {
                                let _ = weak.update(cx, |app, cx| {
                                    app.load_older_posts(ch_id.clone(), cx);
                                });
                            }
                        }),
                )
                .into_any_element()
        }
        TimelineRow::ChannelIntro {
            title,
            subtitle,
            description,
            kind,
            ..
        } => div()
            .v_flex()
            .w_full()
            .px_5()
            .pt_6()
            .pb(if is_last { rem(24.) } else { rem(16.) })
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(rem(44.))
                            .rounded_full()
                            .bg(cx.theme().secondary)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(render_header_channel_icon(
                                kind,
                                match kind {
                                    SidebarChannelKind::Direct { teammate_id, .. } => app_weak
                                        .upgrade()
                                        .and_then(|e| e.read(cx).avatar_image(teammate_id)),
                                    _ => None,
                                },
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap_0p5()
                            .child(
                                Label::new(title.clone())
                                    .text_lg()
                                    .font_bold()
                                    .text_color(cx.theme().foreground),
                            )
                            .child(
                                Label::new(subtitle.clone())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            )
            .child(
                Label::new(description.clone())
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            )
            .into_any_element(),
        TimelineRow::DateSeparator { label } => div()
            .h_flex()
            .w_full()
            .items_center()
            .px_5()
            .py_3()
            .gap_3()
            .child(div().flex_1().h(px(1.)).bg(cx.theme().border))
            .child(
                div()
                    .px_3()
                    .py_0p5()
                    .rounded_full()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(
                        Label::new(label.clone())
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(div().flex_1().h(px(1.)).bg(cx.theme().border))
            .into_any_element(),
        TimelineRow::NewMessagesSeparator => div()
            .h_flex()
            .w_full()
            .items_center()
            .px_5()
            .py_2()
            .gap_2()
            .child(div().flex_1().h(px(1.)).bg(rgb(NEW_MESSAGES_COLOR)))
            .child(
                Label::new("New Messages")
                    .text_xs()
                    .font_semibold()
                    .text_color(rgb(NEW_MESSAGES_COLOR)),
            )
            .child(div().flex_1().h(px(1.)).bg(rgb(NEW_MESSAGES_COLOR)))
            .into_any_element(),
        TimelineRow::SystemMessage {
            post_id,
            timestamp,
            message,
        } => div()
            .id(SharedString::from(format!("sys-post-{post_id}")))
            .h_flex()
            .w_full()
            .items_start()
            .px_5()
            .py_1p5()
            .pb(if is_last { rem(20.) } else { rem(6.) })
            .gap_3()
            .child(
                div()
                    .w(rem(36.))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .pt_0p5()
                    .child(icon(
                        AssetIconName::Info,
                        14.,
                        cx.theme().muted_foreground,
                        cx,
                    )),
            )
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(message.clone()),
                    )
                    .child(
                        Label::new(timestamp.clone())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground.opacity(0.75)),
                    ),
            )
            .into_any_element(),
        TimelineRow::Post {
            post_id,
            root_id,
            author_user_id,
            author_name,
            author_initials,
            author_is_bot,
            author_status,
            timestamp,
            short_timestamp,
            consecutive,
            compact,
            colorize_username,
            is_pinned,
            is_edited,
            is_deleted,
            message,
            reply_context,
            reply_count,
            files,
            attachments,
            reactions,
            priority,
            ..
        } => {
            let author_avatar = app_weak
                .upgrade()
                .and_then(|e| e.read(cx).avatar_image(author_user_id));
            render_post_row_element(
                PostRowInput {
                    post_id,
                    row_key: &format!("chat:{post_id}"),
                    expand_key: post_id,
                    channel_id,
                    root_id,
                    author_user_id,
                    author_name,
                    author_initials,
                    author_is_bot: *author_is_bot,
                    timestamp,
                    short_timestamp,
                    message,
                    reply_context: reply_context.as_ref(),
                    reply_count: *reply_count,
                    files,
                    attachments,
                    reactions,
                    priority: priority.as_ref(),
                },
                PostDisplayOptions {
                    author_avatar,
                    author_status: author_status.as_deref(),
                    consecutive: *consecutive,
                    compact: *compact,
                    colorize_username: *colorize_username,
                    is_pinned: *is_pinned,
                    is_edited: *is_edited,
                    is_deleted: *is_deleted,
                    is_expanded: expanded_post_ids.contains(post_id),
                    allow_reply_action: true,
                    show_thread_chip: crt_enabled,
                    is_last,
                    highlight_keys,
                },
                None,
                Some(app_weak.clone()),
                cx,
            )
        }
    }
}

fn render_thread_panel(
    app: &LoginApp,
    session: &LoginSuccess,
    thread: &ActiveThreadState,
    channel_title: &str,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let display = app.display_settings();
    let tz = &display.timezone;
    let name_format = display.teammate_name_display.as_str();
    let military_time = display.use_military_time;
    let compact = display.is_compact();
    let colorize_username = display.colorizes_usernames();
    let empty_statuses = HashMap::new();
    let statuses_by_user_id = app
        .sidebar_data
        .as_ref()
        .map(|d| &d.statuses_by_user_id)
        .unwrap_or(&empty_statuses);
    let root_post_id = thread.root_post_id.clone();
    let highlight_keys = crate::keywords::build_all_highlightable_keys(&session.user);

    let mut post_elements: Vec<AnyElement> = Vec::new();
    let total = thread.chronological_ids.len();
    for (idx, post_id) in thread.chronological_ids.iter().enumerate() {
        let Some(post) = thread.posts_by_id.get(post_id) else {
            continue;
        };
        if post.delete_at > 0 && idx > 0 {
            continue;
        }
        let (author_name, author_initials, author_is_bot) = match app.active_cache() {
            Some(cache) => resolve_post_author(post, &cache.users_by_id, name_format),
            None => ("Unknown User".to_string(), "?".to_string(), false),
        };
        let timestamp = format_post_time(post.create_at, tz, military_time);
        let short_timestamp = timestamp
            .split_whitespace()
            .next()
            .unwrap_or(&timestamp)
            .to_string();
        let files = post
            .metadata
            .as_ref()
            .map(|m| m.files.clone())
            .unwrap_or_default();
        let priority = post.metadata.as_ref().and_then(|m| m.priority.as_ref());
        let attachments = post.attachments();
        let reactions = group_reactions(post, &session.user.id);
        let is_edited = post.edit_at > post.create_at && post.delete_at == 0;
        let is_deleted = post.delete_at > 0;

        let thread_post_id = format!("thread-{}", post.id);
        let is_expanded = app
            .active_cache()
            .is_some_and(|c| c.expanded_post_ids.contains(&thread_post_id));
        let author_avatar = app.avatar_image(&post.user_id);
        let author_status = resolve_post_author_status(
            &post.user_id,
            author_is_bot,
            display.availability_status_on_posts,
            statuses_by_user_id,
        );
        post_elements.push(render_post_row_element(
            PostRowInput {
                post_id: &post.id,
                row_key: &format!("thread:{}", post.id),
                expand_key: &thread_post_id,
                channel_id: &thread.channel_id,
                root_id: "",
                author_user_id: &post.user_id,
                author_name: &author_name,
                author_initials: &author_initials,
                author_is_bot,
                timestamp: &timestamp,
                short_timestamp: &short_timestamp,
                message: &post.message,
                reply_context: None,
                reply_count: 0,
                files: &files,
                attachments: &attachments,
                reactions: &reactions,
                priority,
            },
            PostDisplayOptions {
                author_avatar,
                author_status: author_status.as_deref(),
                consecutive: false,
                compact,
                colorize_username,
                is_pinned: post.is_pinned,
                is_edited,
                is_deleted,
                is_expanded,
                allow_reply_action: false,
                show_thread_chip: false,
                is_last: idx + 1 == total,
                highlight_keys: &highlight_keys,
            },
            Some(app),
            Some(cx.entity().downgrade()),
            cx,
        ));

        if idx == 0 && total > 1 {
            let count = total - 1;
            let label = if count == 1 {
                "1 reply".to_string()
            } else {
                format!("{count} replies")
            };
            post_elements.push(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .px_5()
                    .py_2()
                    .gap_2()
                    .child(
                        Label::new(label)
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(div().flex_1().h(px(1.)).bg(cx.theme().border))
                    .into_any_element(),
            );
        }
    }

    div()
        .v_flex()
        .w(rem(360.))
        .h_full()
        .flex_shrink_0()
        .bg(cx.theme().background)
        .border_l_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .h_flex()
                .w_full()
                .h(rem(56.))
                .px_4()
                .items_center()
                .justify_between()
                .gap_2()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new("Thread")
                                .text_base()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .child(
                            Label::new(channel_title.to_string())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .child({
                            let at_limit = app.server_runtime.is_view_limit_reached();
                            let icon_color = if at_limit {
                                cx.theme().muted_foreground.opacity(0.45)
                            } else {
                                cx.theme().muted_foreground
                            };
                            Button::new("popout-thread-btn")
                                .xsmall()
                                .ghost()
                                .tooltip(if at_limit {
                                    SharedString::from(crate::servers::format_view_limit_message(
                                        app.server_runtime.view_limit(),
                                    ))
                                } else {
                                    SharedString::from("Pop Out")
                                })
                                .disabled(at_limit)
                                .child(icon(AssetIconName::ExternalLink, 14., icon_color, cx))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pop_out_active_thread(window, cx);
                                }))
                        })
                        .child(
                            div()
                                .id("close-thread-btn")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(rem(28.))
                                .rounded(rem(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                .child(icon(AssetIconName::X, 15., cx.theme().muted_foreground, cx))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_thread(cx);
                                })),
                        ),
                ),
        )
        .child(
            div()
                .id("thread-scroll-body")
                .v_flex()
                .flex_1()
                .min_h_0()
                .track_scroll(&app.thread_scroller)
                .overflow_y_scrollbar()
                .when(thread.is_loading && post_elements.is_empty(), |this| {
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
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new("Loading thread...")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                })
                .when_some(thread.error.as_ref(), |this, err| {
                    let pid = root_post_id.clone();
                    this.child(
                        div()
                            .v_flex()
                            .m_4()
                            .p_3()
                            .gap_2()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().danger)
                            .bg(cx.theme().secondary)
                            .child(
                                Label::new(err.clone())
                                    .text_xs()
                                    .text_color(cx.theme().danger),
                            )
                            .child(
                                Button::new("retry-thread-btn")
                                    .xsmall()
                                    .label("Retry")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_thread(pid.clone(), Some(window), cx);
                                    })),
                            ),
                    )
                })
                .children(post_elements),
        )
        .child(render_composer(
            app,
            &app.views().thread_composer,
            ComposerTarget::Thread {
                channel_id: thread.channel_id.clone(),
                root_id: thread.root_post_id.clone(),
            },
            "Reply to this thread...",
            cx,
        ))
}

fn wrap_with_stream_max_width(
    element: AnyElement,
    stream_max_width: Option<f32>,
    bg: Option<Hsla>,
) -> AnyElement {
    let Some(max_w) = stream_max_width else {
        return element;
    };
    div()
        .w_full()
        .flex()
        .justify_center()
        .when_some(bg, |this, color| this.bg(color))
        .child(div().w_full().max_w(rem(max_w)).child(element))
        .into_any_element()
}

pub fn render_chat_session(
    app: &LoginApp,
    session: &LoginSuccess,
    selected_item: Option<&SidebarChannelItem>,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let Some(item) = selected_item else {
        let welcome = div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(cx.theme().background)
            .items_center()
            .justify_center()
            .p_6()
            .gap_2()
            .child(
                Label::new(format!("Welcome, {}!", session.user.display_name()))
                    .text_xl()
                    .font_semibold(),
            )
            .child(
                Label::new("Select a channel, group message, or direct message from the sidebar.")
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );
        return div()
            .h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(welcome)
            .when(
                matches!(
                    app.search.mode,
                    crate::search::RhsMode::SearchResults
                        | crate::search::RhsMode::RecentMentions
                        | crate::search::RhsMode::SavedMessages
                ),
                |this| this.child(crate::search::render_search_panel(app, session, cx)),
            )
            .into_any_element();
    };

    let channel_id = item.channel.id.clone();
    let active_cache = app.active_cache();
    let cache = active_cache.and_then(|c| c.chat_caches.get(&channel_id));
    let is_initial_loading = cache.is_none_or(|c| c.is_loading && !c.has_loaded_once);
    let empty_error = cache
        .filter(|c| c.chronological_ids.is_empty())
        .and_then(|c| c.error.clone());
    let inline_error = cache
        .filter(|c| !c.chronological_ids.is_empty())
        .and_then(|c| c.error.clone());

    let timeline = active_cache
        .map(|c| c.active_timeline.clone())
        .unwrap_or_else(|| Arc::new(Vec::new()));
    let row_count = timeline.len();
    let display = app.display_settings();
    let crt_enabled = display.collapsed_reply_threads;
    let stream_max_width = channel_stream_max_width(display.channel_display_mode);
    let is_scrolled_up = app.message_scroller.read(cx).is_scrolled_up();
    let app_weak = cx.entity().downgrade();
    let scroller_ch_id = channel_id.clone();
    let expanded_post_ids = active_cache
        .map(|c| c.expanded_post_ids.clone())
        .unwrap_or_default();
    let highlight_keys: Arc<[crate::keywords::KeywordPattern]> = app
        .session
        .as_ref()
        .map(|s| crate::keywords::build_all_highlightable_keys(&s.user).into())
        .unwrap_or_else(|| Arc::from([]));

    let main_pane = div()
        .v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(cx.theme().background)
        .child(render_channel_header(app, item, cache, cx))
        .when_some(inline_error, |this, err| {
            this.child(
                div()
                    .h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .bg(cx.theme().secondary)
                    .border_b_1()
                    .border_color(cx.theme().danger)
                    .child(Label::new(err).text_xs().text_color(cx.theme().danger))
                    .child(
                        Button::new("retry-inline-chat")
                            .xsmall()
                            .label("Retry")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_active_channel(cx);
                            })),
                    ),
            )
        })
        .child(
            div()
                .relative()
                .v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .map(|this| {
                    if is_initial_loading {
                        this.items_center()
                            .justify_center()
                            .gap_2()
                            .child(icon(
                                AssetIconName::LoaderCircle,
                                20.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new("Loading messages...")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            )
                    } else if let Some(err) = empty_error {
                        this.items_center().justify_center().p_6().child(
                            div()
                                .v_flex()
                                .max_w(rem(380.))
                                .p_5()
                                .gap_3()
                                .items_center()
                                .rounded(cx.theme().radius_lg)
                                .border_1()
                                .border_color(cx.theme().danger)
                                .bg(cx.theme().secondary)
                                .child(icon(AssetIconName::CircleAlert, 22., cx.theme().danger, cx))
                                .child(
                                    Label::new("Could not load messages")
                                        .text_base()
                                        .font_semibold(),
                                )
                                .child(
                                    Label::new(err)
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    Button::new("retry-chat-load")
                                        .primary()
                                        .small()
                                        .label("Retry")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_active_channel(cx);
                                        })),
                                ),
                        )
                    } else {
                        this.child(
                            MessageScroller::new(
                                SharedString::from(format!("chat-scroller-{channel_id}")),
                                app.message_scroller.clone(),
                                move |ix, _window, cx| {
                                    let Some(row) = timeline.get(ix) else {
                                        return div().into_any_element();
                                    };
                                    let is_last = ix + 1 == row_count;
                                    let row_el = render_timeline_row(
                                        row,
                                        is_last,
                                        &scroller_ch_id,
                                        crt_enabled,
                                        &expanded_post_ids,
                                        &highlight_keys,
                                        &app_weak,
                                        cx,
                                    );
                                    wrap_with_stream_max_width(row_el, stream_max_width, None)
                                },
                            )
                            .jump_button(false)
                            .with_row_style(StyleRefinement::default().px_0().pb_0())
                            .with_bottom_fade(cx.theme().background),
                        )
                        .when(is_scrolled_up, |this| {
                            this.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom(rem(14.))
                                    .flex()
                                    .justify_center()
                                    .child(
                                        div()
                                            .id("chat-jump-to-latest")
                                            .h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .px_3p5()
                                            .py_1p5()
                                            .rounded_full()
                                            .bg(cx.theme().background)
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .shadow_md()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(cx.theme().secondary_hover))
                                            .child(icon(
                                                AssetIconName::ArrowDown,
                                                13.,
                                                cx.theme().foreground,
                                                cx,
                                            ))
                                            .child(
                                                Label::new("Jump to latest")
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(cx.theme().foreground),
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.scroll_chat_to_bottom(cx);
                                            })),
                                    ),
                            )
                        })
                    }
                }),
        )
        .child({
            let composer_el = render_composer(
                app,
                &app.views().channel_composer,
                ComposerTarget::Channel {
                    channel_id: channel_id.clone(),
                },
                &format!("Write to {}", item.display_name),
                cx,
            );
            wrap_with_stream_max_width(composer_el, stream_max_width, Some(cx.theme().background))
        });

    div()
        .h_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(main_pane)
        .map(|this| match app.search.mode {
            crate::search::RhsMode::SearchResults
            | crate::search::RhsMode::RecentMentions
            | crate::search::RhsMode::SavedMessages => {
                this.child(crate::search::render_search_panel(app, session, cx))
            }
            crate::search::RhsMode::Thread => {
                if let Some(thread) = app.active_cache().and_then(|c| c.active_thread.as_ref()) {
                    let thread_channel_title = if thread.channel_id == channel_id {
                        item.display_name.clone()
                    } else {
                        crate::search::channel_label_for_post(app, session, &thread.channel_id)
                            .channel_name
                    };
                    this.child(render_thread_panel(
                        app,
                        session,
                        thread,
                        &thread_channel_title,
                        cx,
                    ))
                } else {
                    this
                }
            }
            crate::search::RhsMode::Closed => this,
        })
        .into_any_element()
}

fn compute_remind_timestamps(tz: &jiff::tz::TimeZone) -> Vec<(&'static str, i64)> {
    let zoned = jiff::Timestamp::now().to_zoned_datetime(tz.clone());
    let now_secs = zoned.timestamp().as_second();

    let tomorrow_9am = zoned
        .date()
        .tomorrow()
        .ok()
        .and_then(|d| d.at(9, 0, 0, 0).to_zoned_datetime(tz.clone()).ok())
        .map(|z| z.timestamp().as_second())
        .unwrap_or(now_secs + 86_400);

    let days_until_monday = match zoned.weekday() {
        jiff::civil::Weekday::Monday => 7,
        jiff::civil::Weekday::Tuesday => 6,
        jiff::civil::Weekday::Wednesday => 5,
        jiff::civil::Weekday::Thursday => 4,
        jiff::civil::Weekday::Friday => 3,
        jiff::civil::Weekday::Saturday => 2,
        jiff::civil::Weekday::Sunday => 1,
    };
    let next_monday_9am = zoned
        .date()
        .checked_add(jiff::Span::new().days(days_until_monday))
        .ok()
        .and_then(|d| d.at(9, 0, 0, 0).to_zoned_datetime(tz.clone()).ok())
        .map(|z| z.timestamp().as_second())
        .unwrap_or(now_secs + 7 * 86_400);

    vec![
        ("In 30 mins", now_secs + 30 * 60),
        ("In 1 hour", now_secs + 60 * 60),
        ("In 2 hours", now_secs + 2 * 60 * 60),
        ("Tomorrow at 9:00 AM", tomorrow_9am),
        ("Next Monday at 9:00 AM", next_monday_9am),
    ]
}

fn render_menu_item(
    id: &str,
    icon_name: AssetIconName,
    label: &str,
    shortcut: Option<&str>,
    trailing_chevron: bool,
    on_click: impl Fn(&mut LoginApp, &mut Window, &mut Context<LoginApp>) + 'static,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    div()
        .id(SharedString::from(id.to_string()))
        .h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .px_2p5()
        .py_1p5()
        .rounded(rem(5.))
        .cursor_pointer()
        .hover(|s| s.bg(cx.theme().secondary_hover))
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(icon(icon_name, 14., cx.theme().muted_foreground, cx))
                .child(
                    Label::new(label.to_string())
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().foreground),
                ),
        )
        .when_some(shortcut, |this, sc| {
            this.child(
                Label::new(sc.to_string())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
        })
        .when(trailing_chevron, |this| {
            this.child(icon(
                AssetIconName::ChevronRight,
                13.,
                cx.theme().muted_foreground,
                cx,
            ))
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            on_click(this, window, cx);
        }))
        .into_any_element()
}

pub fn render_post_overlay(
    app: &LoginApp,
    overlay: &PostOverlayState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let post_id = overlay.post_id.clone();
    let row_key = overlay.row_key.clone();
    let channel_id = overlay.channel_id.clone();
    let anchor = overlay.anchor;

    let is_saved = is_post_saved(&app.preferences, &post_id);
    let is_pinned = app.find_post(&post_id).is_some_and(|p| p.is_pinned);

    let panel: AnyElement = match overlay.kind {
        PostOverlayKind::ActionMenu => {
            let pid_reply = post_id.clone();
            let pid_forward = post_id.clone();
            let pid_unread = post_id.clone();
            let pid_remind = post_id.clone();
            let rkey_remind = row_key.clone();
            let ch_remind = channel_id.clone();
            let pid_save = post_id.clone();
            let pid_pin = post_id.clone();
            let pid_link = post_id.clone();
            let pid_text = post_id.clone();

            div()
                .id("post-action-dropdown")
                .v_flex()
                .w(rem(220.))
                .p_1p5()
                .gap_0p5()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(render_menu_item(
                    "menu-reply",
                    AssetIconName::Reply,
                    "Reply",
                    Some("R"),
                    false,
                    move |app, window, cx| {
                        app.reply_to_post(pid_reply.clone(), Some(window), cx);
                    },
                    cx,
                ))
                .child(render_menu_item(
                    "menu-forward",
                    AssetIconName::Forward,
                    "Forward",
                    Some("F"),
                    false,
                    move |app, window, cx| {
                        app.open_forward_modal(pid_forward.clone(), Some(window), cx);
                    },
                    cx,
                ))
                .child(render_menu_item(
                    "menu-unread",
                    AssetIconName::MailOpen,
                    "Mark as Unread",
                    Some("U"),
                    false,
                    move |app, _, cx| {
                        app.close_post_overlay(cx);
                        app.mark_post_as_unread(pid_unread.clone(), cx);
                    },
                    cx,
                ))
                .child(render_menu_item(
                    "menu-remind",
                    AssetIconName::Bell,
                    "Remind",
                    None,
                    true,
                    move |app, window, cx| {
                        app.open_post_overlay(
                            pid_remind.clone(),
                            rkey_remind.clone(),
                            ch_remind.clone(),
                            PostOverlayKind::RemindMenu,
                            anchor,
                            Some(window),
                            cx,
                        );
                    },
                    cx,
                ))
                .child(render_menu_item(
                    "menu-save",
                    AssetIconName::Bookmark,
                    if is_saved {
                        "Remove from Saved"
                    } else {
                        "Save Message"
                    },
                    Some("S"),
                    false,
                    move |app, _, cx| {
                        app.close_post_overlay(cx);
                        app.toggle_save_post(pid_save.clone(), cx);
                    },
                    cx,
                ))
                .child(render_menu_item(
                    "menu-pin",
                    AssetIconName::Pin,
                    if is_pinned {
                        "Unpin from Channel"
                    } else {
                        "Pin to Channel"
                    },
                    Some("P"),
                    false,
                    move |app, _, cx| {
                        app.close_post_overlay(cx);
                        app.toggle_pin_post(pid_pin.clone(), cx);
                    },
                    cx,
                ))
                .child(render_menu_item(
                    "menu-copy-link",
                    AssetIconName::Link,
                    "Copy Link",
                    Some("K"),
                    false,
                    move |app, _, cx| {
                        app.close_post_overlay(cx);
                        app.copy_post_link(pid_link.clone(), cx);
                    },
                    cx,
                ))
                .child(div().w_full().h(px(1.)).bg(cx.theme().border).my_1())
                .child(render_menu_item(
                    "menu-copy-text",
                    AssetIconName::Copy,
                    "Copy Text",
                    Some("C"),
                    false,
                    move |app, _, cx| {
                        app.close_post_overlay(cx);
                        app.copy_post_text(pid_text.clone(), cx);
                    },
                    cx,
                ))
                .into_any_element()
        }
        PostOverlayKind::RemindMenu => {
            let pid_back = post_id.clone();
            let rkey_back = row_key.clone();
            let ch_back = channel_id.clone();
            let options = compute_remind_timestamps(&app.display_settings().timezone);

            div()
                .id("post-remind-dropdown")
                .v_flex()
                .w(rem(230.))
                .p_1p5()
                .gap_0p5()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .id("remind-back")
                        .h_flex()
                        .items_center()
                        .gap_1p5()
                        .px_2()
                        .py_1()
                        .rounded(rem(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .child(icon(
                            AssetIconName::ChevronLeft,
                            13.,
                            cx.theme().muted_foreground,
                            cx,
                        ))
                        .child(
                            Label::new("Remind me about this")
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_post_overlay(
                                pid_back.clone(),
                                rkey_back.clone(),
                                ch_back.clone(),
                                PostOverlayKind::ActionMenu,
                                anchor,
                                Some(window),
                                cx,
                            );
                        })),
                )
                .child(div().w_full().h(px(1.)).bg(cx.theme().border).my_0p5())
                .children(options.into_iter().enumerate().map(|(idx, (label, ts))| {
                    let pid_opt = post_id.clone();
                    render_menu_item(
                        &format!("remind-opt-{idx}"),
                        AssetIconName::Clock,
                        label,
                        None,
                        false,
                        move |app, _, cx| {
                            app.close_post_overlay(cx);
                            app.set_post_reminder(pid_opt.clone(), ts, label, cx);
                        },
                        cx,
                    )
                }))
                .into_any_element()
        }
        PostOverlayKind::EmojiPicker => {
            let emojis = filter_emojis(
                &app.post_emoji_query,
                app.post_emoji_category,
                &app.custom_emojis,
            );
            div()
                .id("post-emoji-picker")
                .v_flex()
                .w(rem(320.))
                .p_3()
                .gap_2()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .child(
                            Label::new("Add Reaction")
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .child(
                            Button::new("post-emoji-close")
                                .xsmall()
                                .ghost()
                                .label("Close")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_post_overlay(cx);
                                })),
                        ),
                )
                .child(Input::new(&app.views().post_emoji_query_input).small())
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new("post-ecat-all")
                                .xsmall()
                                .when(app.post_emoji_category.is_none(), |b| b.primary())
                                .when(app.post_emoji_category.is_some(), |b| b.ghost())
                                .label("All")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_post_emoji_category(None, cx);
                                })),
                        )
                        .children(EmojiCategory::ALL.into_iter().map(|cat| {
                            let active = app.post_emoji_category == Some(cat);
                            Button::new(SharedString::from(format!("post-ecat-{}", cat.label())))
                                .xsmall()
                                .when(active, |b| b.primary())
                                .when(!active, |b| b.ghost())
                                .label(cat.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_post_emoji_category(Some(cat), cx);
                                }))
                        })),
                )
                .child(
                    div()
                        .id("post-emoji-grid")
                        .h_flex()
                        .flex_wrap()
                        .gap_1()
                        .max_h(rem(190.))
                        .overflow_y_scrollbar()
                        .when(emojis.is_empty(), |d| {
                            d.child(
                                Label::new("No matching emojis")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        })
                        .children(
                            emojis
                                .into_iter()
                                .take(48)
                                .enumerate()
                                .map(|(idx, choice)| {
                                    let pid_react = post_id.clone();
                                    let ename = choice.name.clone();
                                    div()
                                        .id(SharedString::from(format!(
                                            "post-emoji-opt-{idx}-{}",
                                            choice.name
                                        )))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .min_w(rem(34.))
                                        .h(rem(30.))
                                        .px_1()
                                        .rounded(rem(6.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().secondary_hover))
                                        .child(render_emoji_glyph(
                                            if choice.is_custom {
                                                format!(":{}:", choice.name)
                                            } else {
                                                choice.glyph
                                            },
                                            16.,
                                            choice.is_custom,
                                            cx,
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.close_post_overlay(cx);
                                            this.toggle_post_reaction(
                                                pid_react.clone(),
                                                ename.clone(),
                                                cx,
                                            );
                                        }))
                                }),
                        ),
                )
                .into_any_element()
        }
    };

    div()
        .id("post-overlay-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_post_overlay(cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _, _, cx| {
                this.close_post_overlay(cx);
            }),
        )
        .child(
            anchored()
                .position(anchor)
                .anchor(Anchor::TopRight)
                .snap_to_window_with_margin(px(8.))
                .child(panel),
        )
        .into_any_element()
}

pub fn render_forward_modal(
    app: &LoginApp,
    modal: &ForwardModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let Some(session) = &app.session else {
        return div().into_any_element();
    };
    let display = app.display_settings();
    let sections = app
        .sidebar_data
        .as_ref()
        .map(|data| {
            build_sidebar_sections_with_display(
                data,
                &session.user,
                modal.selected_channel_id.as_deref(),
                &app.forward_channel_filter,
                false,
                display.collapsed_reply_threads,
                display.teammate_name_display.as_str(),
            )
        })
        .unwrap_or_default();

    let mut channels: Vec<SidebarChannelItem> = Vec::new();
    let mut seen = HashSet::new();
    for section in sections {
        for item in section.items {
            if seen.insert(item.channel.id.clone()) {
                channels.push(item);
            }
        }
    }

    let snippet = app
        .find_post(&modal.post_id)
        .map(|p| {
            let trimmed = p.message.trim();
            if trimmed.is_empty() {
                "(attachment / post)".to_string()
            } else {
                trimmed.chars().take(140).collect::<String>()
            }
        })
        .unwrap_or_default();

    div()
        .id("forward-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000066))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_forward_modal(cx);
            }),
        )
        .child(
            div()
                .id("forward-modal-card")
                .v_flex()
                .w(rem(440.))
                .max_w(rem(440.))
                .p_4()
                .gap_3()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .child(
                            Label::new("Forward message")
                                .text_base()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .child(
                            Button::new("forward-close-btn")
                                .xsmall()
                                .ghost()
                                .label("Close")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_forward_modal(cx);
                                })),
                        ),
                )
                .child(Input::new(&app.views().forward_channel_filter_input).small())
                .child(
                    div()
                        .id("forward-channel-list")
                        .v_flex()
                        .max_h(rem(200.))
                        .overflow_y_scrollbar()
                        .rounded(rem(6.))
                        .border_1()
                        .border_color(cx.theme().border)
                        .p_1()
                        .gap_0p5()
                        .when(channels.is_empty(), |this| {
                            this.child(
                                div().p_2().child(
                                    Label::new("No matching channels")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                            )
                        })
                        .children(channels.into_iter().map(|item| {
                            let ch_id = item.channel.id.clone();
                            let selected =
                                modal.selected_channel_id.as_deref() == Some(ch_id.as_str());
                            let icon_name = match item.kind {
                                SidebarChannelKind::Public => AssetIconName::Globe,
                                SidebarChannelKind::Private => AssetIconName::Lock,
                                SidebarChannelKind::Direct { .. } => AssetIconName::User,
                                SidebarChannelKind::Group { .. } => AssetIconName::Users,
                            };
                            div()
                                .id(SharedString::from(format!("fwd-ch-{ch_id}")))
                                .h_flex()
                                .items_center()
                                .justify_between()
                                .px_2p5()
                                .py_1p5()
                                .rounded(rem(5.))
                                .cursor_pointer()
                                .when(selected, |s| s.bg(cx.theme().accent))
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(icon(
                                            icon_name,
                                            13.,
                                            cx.theme().muted_foreground,
                                            cx,
                                        ))
                                        .child(
                                            Label::new(item.display_name)
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().foreground),
                                        ),
                                )
                                .when(selected, |this| {
                                    this.child(icon(
                                        AssetIconName::Check,
                                        13.,
                                        cx.theme().primary,
                                        cx,
                                    ))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_forward_channel(ch_id.clone(), cx);
                                }))
                        })),
                )
                .when(!snippet.is_empty(), |this| {
                    this.child(
                        div()
                            .px_2p5()
                            .py_2()
                            .rounded(rem(6.))
                            .bg(cx.theme().secondary)
                            .border_l_2()
                            .border_color(cx.theme().primary)
                            .child(
                                Label::new(snippet)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                })
                .child(Input::new(&app.views().forward_comment_input).small())
                .when_some(modal.error.clone(), |this, err| {
                    this.child(Label::new(err).text_xs().text_color(cx.theme().danger))
                })
                .child(
                    div()
                        .h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("forward-cancel-btn")
                                .small()
                                .ghost()
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_forward_modal(cx);
                                })),
                        )
                        .child(
                            Button::new("forward-submit-btn")
                                .small()
                                .primary()
                                .label(if modal.is_submitting {
                                    "Forwarding..."
                                } else {
                                    "Forward"
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_forward_post(window, cx);
                                })),
                        ),
                ),
        )
        .into_any_element()
}

pub fn render_toast(message: SharedString, is_error: bool, cx: &App) -> AnyElement {
    div()
        .absolute()
        .bottom(rem(20.))
        .right(rem(24.))
        .h_flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(rem(8.))
        .border_1()
        .border_color(if is_error {
            cx.theme().danger
        } else {
            cx.theme().border
        })
        .bg(cx.theme().background)
        .shadow_lg()
        .child(icon(
            if is_error {
                AssetIconName::CircleAlert
            } else {
                AssetIconName::Check
            },
            14.,
            if is_error {
                cx.theme().danger
            } else {
                cx.theme().primary
            },
            cx,
        ))
        .child(
            Label::new(message)
                .text_xs()
                .font_medium()
                .text_color(cx.theme().foreground),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{
        ActiveThreadState, ChannelChatCache, PostBodyRenderMode, TimelineRow,
        append_realtime_post_to_cache, append_realtime_post_to_thread, author_username_color,
        bounded_image_preview_size, build_timeline_rows_with_display,
        build_timeline_rows_with_settings, build_timeline_rows_with_tz, channel_stream_max_width,
        emoji_display, format_channel_header_note, format_date_separator, format_file_size,
        format_post_message_text, format_post_time, is_long_message, merge_posts_into_cache,
        project_post_body, project_post_body_with_keywords, resolve_image_preview_expanded,
        should_open_thread_on_post_click,
    };
    use crate::mattermost::{
        Channel, ChannelPostsPayload, ChannelStats, MattermostUser, Post, PostList, PostMetadata,
        Preference, Reaction, SidebarChannelItem, SidebarChannelKind,
    };

    fn sample_user(id: &str, username: &str, first: &str, last: &str) -> MattermostUser {
        MattermostUser {
            id: id.into(),
            username: username.into(),
            first_name: first.into(),
            last_name: last.into(),
            ..Default::default()
        }
    }

    fn sample_item() -> SidebarChannelItem {
        SidebarChannelItem {
            channel: Channel {
                id: "ch1".into(),
                channel_type: "O".into(),
                display_name: "Town Square".into(),
                name: "town-square".into(),
                purpose: "Company-wide updates".into(),
                ..Default::default()
            },
            display_name: "Town Square".into(),
            kind: SidebarChannelKind::Public,
            is_unread: false,
            mentions: 0,
            has_urgent: false,
            is_muted: false,
            is_favorite: false,
        }
    }

    fn sample_post(id: &str, user_id: &str, create_at: i64, message: &str) -> Post {
        Post {
            id: id.into(),
            user_id: user_id.into(),
            channel_id: "ch1".into(),
            create_at,
            message: message.into(),
            ..Default::default()
        }
    }

    #[test]
    fn merge_posts_into_cache_sorts_chronologically_and_deduplicates() {
        let mut cache = ChannelChatCache::default();

        let p1 = sample_post("p1", "u1", 1_000, "first");
        let p2 = sample_post("p2", "u1", 2_000, "second");
        let mut posts = HashMap::new();
        posts.insert("p2".into(), p2);
        posts.insert("p1".into(), p1);

        merge_posts_into_cache(
            &mut cache,
            ChannelPostsPayload {
                post_list: PostList {
                    order: vec!["p2".into(), "p1".into()],
                    posts,
                    prev_post_id: "p0".into(),
                    ..Default::default()
                },
                users: HashMap::new(),
                stats: Some(ChannelStats {
                    channel_id: "ch1".into(),
                    member_count: 12,
                    pinnedpost_count: 1,
                }),
            },
            false,
        );

        assert_eq!(cache.chronological_ids, vec!["p1", "p2"]);
        assert_eq!(cache.oldest_post_id.as_deref(), Some("p1"));
        assert!(cache.has_older);
        assert_eq!(cache.stats.as_ref().unwrap().member_count, 12);

        // Prepend older page with empty prev_post_id -> has_older becomes false.
        let p0 = sample_post("p0", "u2", 500, "zeroth");
        let mut older_posts = HashMap::new();
        older_posts.insert("p0".into(), p0);
        older_posts.insert("p1".into(), sample_post("p1", "u1", 1_000, "first updated"));

        merge_posts_into_cache(
            &mut cache,
            ChannelPostsPayload {
                post_list: PostList {
                    order: vec!["p1".into(), "p0".into()],
                    posts: older_posts,
                    prev_post_id: String::new(),
                    ..Default::default()
                },
                users: HashMap::new(),
                stats: None,
            },
            true,
        );

        assert_eq!(cache.chronological_ids, vec!["p0", "p1", "p2"]);
        assert_eq!(cache.oldest_post_id.as_deref(), Some("p0"));
        assert!(!cache.has_older);
        assert_eq!(cache.posts_by_id["p1"].message, "first updated");
    }

    #[test]
    fn format_date_separator_handles_today_yesterday_same_year_and_prior_year() {
        let today = jiff::civil::date(2026, 12, 16);
        assert_eq!(format_date_separator(today, today), "Today");
        assert_eq!(
            format_date_separator(jiff::civil::date(2026, 12, 15), today),
            "Yesterday"
        );
        assert_eq!(
            format_date_separator(jiff::civil::date(2026, 12, 10), today),
            "Thursday, Dec 10"
        );
        assert_eq!(
            format_date_separator(jiff::civil::date(2025, 11, 5), today),
            "Wed, Nov 5, 2025"
        );
    }

    #[test]
    fn format_post_time_supports_12h_and_24h() {
        let tz = jiff::tz::TimeZone::UTC;
        // 2026-12-16 14:05:00 UTC
        let ms = jiff::civil::date(2026, 12, 16)
            .at(14, 5, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();

        assert_eq!(format_post_time(ms, &tz, false), "2:05 PM");
        assert_eq!(format_post_time(ms, &tz, true), "14:05");
    }

    #[test]
    fn format_file_size_and_emoji_display() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(1536), "1.5 KB");
        assert_eq!(format_file_size(2 * 1024 * 1024), "2.0 MB");

        assert_eq!(emoji_display("+1"), "👍");
        assert_eq!(emoji_display("rocket"), "🚀");
        assert_eq!(emoji_display("custom_parrot"), ":custom_parrot:");
    }

    #[test]
    fn build_timeline_rows_groups_consecutive_posts_and_inserts_separators() {
        let tz = jiff::tz::TimeZone::UTC;
        let today = jiff::civil::date(2026, 12, 16);
        let me = sample_user("u_me", "me", "Me", "User");
        let alice = sample_user("u_alice", "alice", "Alice", "Smith");

        let mut users = HashMap::new();
        users.insert(me.id.clone(), me.clone());
        users.insert(alice.id.clone(), alice);

        let ts_day1_a = jiff::civil::date(2026, 12, 15)
            .at(10, 0, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        let ts_day1_b = ts_day1_a + 60_000; // 1 min later -> consecutive
        let ts_day1_c = ts_day1_a + 400_000; // >5 min later -> NOT consecutive
        let ts_day2_a = jiff::civil::date(2026, 12, 16)
            .at(9, 0, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();

        let mut p1 = sample_post("p1", "u_alice", ts_day1_a, "Hello");
        p1.metadata = Some(PostMetadata {
            reactions: vec![
                Reaction {
                    user_id: "u_me".into(),
                    post_id: "p1".into(),
                    emoji_name: "+1".into(),
                    create_at: ts_day1_a,
                },
                Reaction {
                    user_id: "u_alice".into(),
                    post_id: "p1".into(),
                    emoji_name: "+1".into(),
                    create_at: ts_day1_a + 1,
                },
            ],
            ..Default::default()
        });
        let p2 = sample_post("p2", "u_alice", ts_day1_b, "Follow-up");
        let p3 = sample_post("p3", "u_alice", ts_day1_c, "Later message");
        let p4 = sample_post("p4", "u_alice", ts_day2_a, "Morning!");

        let mut posts_by_id = HashMap::new();
        posts_by_id.insert("p1".into(), p1);
        posts_by_id.insert("p2".into(), p2);
        posts_by_id.insert("p3".into(), p3);
        posts_by_id.insert("p4".into(), p4);

        let cache = ChannelChatCache {
            chronological_ids: vec!["p1".into(), "p2".into(), "p3".into(), "p4".into()],
            posts_by_id,
            has_older: false,
            initial_last_viewed_at: ts_day1_c,
            has_loaded_once: true,
            ..Default::default()
        };

        let rows =
            build_timeline_rows_with_tz(&cache, &sample_item(), &users, &me, &[], &tz, today);

        assert!(matches!(rows[0], TimelineRow::ChannelIntro { .. }));
        assert!(matches!(
            &rows[1],
            TimelineRow::DateSeparator { label } if label == "Yesterday"
        ));
        assert!(matches!(
            &rows[2],
            TimelineRow::Post { post_id, consecutive: false, reactions, .. }
            if post_id == "p1" && reactions.len() == 1 && reactions[0].count == 2 && reactions[0].reacted_by_me
        ));
        assert!(matches!(
            &rows[3],
            TimelineRow::Post { post_id, consecutive: true, .. } if post_id == "p2"
        ));
        assert!(matches!(
            &rows[4],
            TimelineRow::Post { post_id, consecutive: false, .. } if post_id == "p3"
        ));
        assert!(matches!(
            &rows[5],
            TimelineRow::DateSeparator { label } if label == "Today"
        ));
        assert!(matches!(rows[6], TimelineRow::NewMessagesSeparator));
        assert!(matches!(
            &rows[7],
            TimelineRow::Post { post_id, consecutive: false, .. } if post_id == "p4"
        ));
    }

    #[test]
    fn build_timeline_rows_respects_crt_and_reply_context() {
        let tz = jiff::tz::TimeZone::UTC;
        let today = jiff::civil::date(2026, 12, 16);
        let me = sample_user("u_me", "me", "Me", "User");
        let mut users = HashMap::new();
        users.insert(me.id.clone(), me.clone());

        let t0 = jiff::civil::date(2026, 12, 16)
            .at(10, 0, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();

        let mut root = sample_post("root", "u_me", t0, "Root question");
        root.reply_count = 1;
        let other = sample_post("other", "u_me", t0 + 10_000, "Unrelated message");
        let mut reply = sample_post("reply", "u_me", t0 + 20_000, "Thread answer");
        reply.root_id = "root".into();

        let mut posts_by_id = HashMap::new();
        posts_by_id.insert("root".into(), root);
        posts_by_id.insert("other".into(), other);
        posts_by_id.insert("reply".into(), reply);

        let cache = ChannelChatCache {
            chronological_ids: vec!["root".into(), "other".into(), "reply".into()],
            posts_by_id,
            has_older: true,
            has_loaded_once: true,
            ..Default::default()
        };

        // Non-CRT: reply appears inline with ReplyContext pointing to root.
        let rows_no_crt =
            build_timeline_rows_with_tz(&cache, &sample_item(), &users, &me, &[], &tz, today);
        assert!(matches!(rows_no_crt[0], TimelineRow::LoadOlder { .. }));
        assert!(rows_no_crt.iter().any(|r| matches!(
            r,
            TimelineRow::Post { post_id, root_id, reply_context: Some(ctx), .. }
            if post_id == "reply" && root_id == "root" && ctx.root_id == "root"
        )));
        assert!(rows_no_crt.iter().any(|r| matches!(
            r,
            TimelineRow::Post { post_id, root_id, .. }
            if post_id == "root" && root_id.is_empty()
        )));

        // CRT enabled: inline reply is omitted.
        let crt_prefs = vec![Preference {
            user_id: "u_me".into(),
            category: "display_settings".into(),
            name: "collapsed_reply_threads".into(),
            value: "on".into(),
        }];
        let rows_crt = build_timeline_rows_with_tz(
            &cache,
            &sample_item(),
            &users,
            &me,
            &crt_prefs,
            &tz,
            today,
        );
        assert!(!rows_crt.iter().any(|r| r.post_id() == Some("reply")));
        assert!(rows_crt.iter().any(|r| r.post_id() == Some("root")));
    }

    #[test]
    fn is_long_message_detects_tall_and_long_posts() {
        assert!(!is_long_message(""));
        assert!(!is_long_message("   \n\n  "));
        assert!(!is_long_message("Hello team, quick update on the release."));

        let ten_lines = (0..10)
            .map(|i| format!("Line {i}: short status update"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!is_long_message(&ten_lines));

        let twenty_lines = (0..20)
            .map(|i| format!("Line {i}: log entry"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(is_long_message(&twenty_lines));

        let long_single_paragraph = "word ".repeat(320);
        assert!(is_long_message(&long_single_paragraph));
    }

    #[test]
    fn merge_posts_into_cache_preserves_has_older_when_appending_new_post() {
        let mut cache = ChannelChatCache {
            has_older: true,
            has_loaded_once: true,
            ..Default::default()
        };

        let mut reply = sample_post("reply-1", "u_me", 2_000, "New reply");
        reply.root_id = "root-1".into();

        let mut post_list = crate::mattermost::PostList::default();
        post_list.order.push(reply.id.clone());
        post_list.posts.insert(reply.id.clone(), reply);

        let payload = ChannelPostsPayload {
            post_list,
            users: HashMap::new(),
            stats: None,
        };

        merge_posts_into_cache(&mut cache, payload, false);
        assert!(cache.has_older);
        assert_eq!(cache.chronological_ids, vec!["reply-1"]);
    }

    #[test]
    fn build_timeline_rows_collapses_consecutive_inline_reply_after_root() {
        let tz = jiff::tz::TimeZone::UTC;
        let today = jiff::civil::date(2026, 12, 16);
        let me = sample_user("u_me", "me", "Rushabh", "Joshi");
        let mut users = HashMap::new();
        users.insert(me.id.clone(), me.clone());

        let t0 = jiff::civil::date(2026, 12, 16)
            .at(12, 45, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();

        let mut root = sample_post("root", "u_me", t0, "Main message");
        root.reply_count = 1;
        let mut reply = sample_post("reply", "u_me", t0 + 10_000, "Replay");
        reply.root_id = "root".into();

        let mut posts_by_id = HashMap::new();
        posts_by_id.insert("root".into(), root);
        posts_by_id.insert("reply".into(), reply);

        let cache = ChannelChatCache {
            chronological_ids: vec!["root".into(), "reply".into()],
            posts_by_id,
            has_loaded_once: true,
            ..Default::default()
        };

        let rows =
            build_timeline_rows_with_tz(&cache, &sample_item(), &users, &me, &[], &tz, today);
        assert!(rows.iter().any(|r| matches!(
            r,
            TimelineRow::Post {
                post_id,
                root_id,
                consecutive: true,
                reply_context: None,
                ..
            } if post_id == "reply" && root_id == "root"
        )));
    }

    #[test]
    fn format_channel_header_note_collapses_multiline_headers_to_single_line() {
        let header = "MM Training: https://example.com/1\nLumen API: https://example.com/2\r\n\nDSM:\thttps://meet.google.com/abc";
        assert_eq!(
            format_channel_header_note(header, "Ignored purpose"),
            "MM Training: https://example.com/1 Lumen API: https://example.com/2 DSM: https://meet.google.com/abc"
        );
        assert_eq!(
            format_channel_header_note("  \n\t ", "Line 1\nLine 2"),
            "Line 1 Line 2"
        );
        assert_eq!(format_channel_header_note("", ""), "");
    }

    #[test]
    fn build_timeline_rows_with_display_applies_crt_clock_and_name_format() {
        let tz = jiff::tz::TimeZone::UTC;
        let today = jiff::civil::date(2026, 12, 16);
        let me = sample_user("u_me", "me", "Me", "User");
        let alice = sample_user("u_alice", "alice", "Alice", "Smith");
        let mut users = HashMap::new();
        users.insert(me.id.clone(), me.clone());
        users.insert(alice.id.clone(), alice.clone());

        let t0 = jiff::civil::date(2026, 12, 16)
            .at(16, 5, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();

        let mut root = sample_post("root", "u_alice", t0, "Root post");
        root.reply_count = 1;
        let mut reply = sample_post("reply", "u_me", t0 + 60_000, "Inline reply");
        reply.root_id = "root".into();

        let mut posts_by_id = HashMap::new();
        posts_by_id.insert("root".into(), root);
        posts_by_id.insert("reply".into(), reply);

        let cache = ChannelChatCache {
            chronological_ids: vec!["root".into(), "reply".into()],
            posts_by_id,
            has_loaded_once: true,
            ..Default::default()
        };

        let display = crate::settings::DisplaySettings {
            collapsed_reply_threads: true,
            show_collapsed_reply_threads: true,
            use_military_time: true,
            teammate_name_display: crate::settings::TeammateNameDisplay::Username,
            teammate_name_display_locked: false,
            user_timezone: crate::mattermost::UserTimezone::default(),
            timezone: tz.clone(),
            collapse_category_with_unreads: false,
            message_display: crate::settings::MessageDisplay::Clean,
            colorize_usernames: true,
            channel_display_mode: crate::settings::ChannelDisplayMode::Full,
            collapse_previews: false,
            availability_status_on_posts: true,
            click_to_reply: true,
            one_click_reactions_enabled: true,
            emoji_picker_enabled: true,
            render_emoticons_as_emoji: true,
        };

        let statuses = HashMap::new();
        let rows = build_timeline_rows_with_display(
            &cache,
            &sample_item(),
            &users,
            &me,
            &display,
            &statuses,
            &tz,
            today,
        );
        assert!(!rows.iter().any(|r| r.post_id() == Some("reply")));
        assert!(rows.iter().any(|r| matches!(
            r,
            TimelineRow::Post {
                post_id,
                author_name,
                timestamp,
                ..
            } if post_id == "root" && author_name == "alice" && timestamp == "16:05"
        )));
    }

    #[test]
    fn build_timeline_rows_with_display_formats_dates_and_times_in_user_timezone() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut users = HashMap::new();
        users.insert(me.id.clone(), me.clone());

        // 2026-12-16 22:30:00 UTC
        let epoch_ms = jiff::civil::date(2026, 12, 16)
            .at(22, 30, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond();

        let mut posts_by_id = HashMap::new();
        posts_by_id.insert(
            "p1".into(),
            sample_post("p1", "u_me", epoch_ms, "Cross-day"),
        );

        let cache = ChannelChatCache {
            chronological_ids: vec!["p1".into()],
            posts_by_id,
            has_loaded_once: true,
            ..Default::default()
        };

        let ny_tz = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let ny_display = crate::settings::DisplaySettings {
            collapsed_reply_threads: false,
            show_collapsed_reply_threads: true,
            use_military_time: false,
            teammate_name_display: crate::settings::TeammateNameDisplay::Username,
            teammate_name_display_locked: false,
            user_timezone: crate::mattermost::UserTimezone::default(),
            timezone: ny_tz.clone(),
            collapse_category_with_unreads: false,
            message_display: crate::settings::MessageDisplay::Clean,
            colorize_usernames: true,
            channel_display_mode: crate::settings::ChannelDisplayMode::Full,
            collapse_previews: false,
            availability_status_on_posts: true,
            click_to_reply: true,
            one_click_reactions_enabled: true,
            emoji_picker_enabled: true,
            render_emoticons_as_emoji: true,
        };
        let empty_statuses = HashMap::new();
        let ny_rows = build_timeline_rows_with_display(
            &cache,
            &sample_item(),
            &users,
            &me,
            &ny_display,
            &empty_statuses,
            &ny_tz,
            jiff::civil::date(2026, 12, 16),
        );
        assert!(ny_rows.iter().any(|r| matches!(
            r,
            TimelineRow::DateSeparator { label } if label == "Today"
        )));
        assert!(ny_rows.iter().any(|r| matches!(
            r,
            TimelineRow::Post { post_id, timestamp, .. } if post_id == "p1" && timestamp == "5:30 PM"
        )));

        let tokyo_tz = jiff::tz::TimeZone::get("Asia/Tokyo").unwrap();
        let tokyo_display = crate::settings::DisplaySettings {
            use_military_time: true,
            timezone: tokyo_tz.clone(),
            ..ny_display
        };
        let tokyo_rows = build_timeline_rows_with_display(
            &cache,
            &sample_item(),
            &users,
            &me,
            &tokyo_display,
            &empty_statuses,
            &tokyo_tz,
            jiff::civil::date(2026, 12, 17),
        );
        assert!(tokyo_rows.iter().any(|r| matches!(
            r,
            TimelineRow::DateSeparator { label } if label == "Today"
        )));
        assert!(tokyo_rows.iter().any(|r| matches!(
            r,
            TimelineRow::Post { post_id, timestamp, .. } if post_id == "p1" && timestamp == "07:30"
        )));
    }

    #[test]
    fn author_username_color_is_deterministic_and_distributes_across_users() {
        let c1 = author_username_color("user-alice", false);
        let c2 = author_username_color("user-alice", false);
        assert_eq!(c1, c2);

        let dark_c1 = author_username_color("user-alice", true);
        let dark_c2 = author_username_color("user-alice", true);
        assert_eq!(dark_c1, dark_c2);

        let empty = author_username_color("", false);
        assert_ne!(empty, 0);

        let mut distinct_light = std::collections::HashSet::new();
        for id in ["u1", "u2", "u3", "u4", "u5", "u6", "u7", "u8"] {
            distinct_light.insert(author_username_color(id, false));
        }
        assert!(distinct_light.len() >= 3);
    }

    #[test]
    fn build_timeline_rows_with_display_projects_compact_and_colorize_usernames() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut users = HashMap::new();
        users.insert(me.id.clone(), me.clone());

        let tz = jiff::tz::TimeZone::UTC;
        let today = jiff::civil::date(2026, 12, 17);
        let epoch_ms = today
            .at(12, 0, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();

        let mut posts_by_id = HashMap::new();
        posts_by_id.insert("p1".into(), sample_post("p1", "u_me", epoch_ms, "Hello"));

        let cache = ChannelChatCache {
            chronological_ids: vec!["p1".into()],
            posts_by_id,
            has_loaded_once: true,
            ..Default::default()
        };

        let clean_display = crate::settings::DisplaySettings {
            collapsed_reply_threads: false,
            show_collapsed_reply_threads: true,
            use_military_time: false,
            teammate_name_display: crate::settings::TeammateNameDisplay::Username,
            teammate_name_display_locked: false,
            user_timezone: crate::mattermost::UserTimezone::default(),
            timezone: tz.clone(),
            collapse_category_with_unreads: false,
            message_display: crate::settings::MessageDisplay::Clean,
            colorize_usernames: true,
            channel_display_mode: crate::settings::ChannelDisplayMode::Full,
            collapse_previews: false,
            availability_status_on_posts: true,
            click_to_reply: true,
            one_click_reactions_enabled: true,
            emoji_picker_enabled: true,
            render_emoticons_as_emoji: true,
        };
        let empty_statuses = HashMap::new();
        let clean_rows = build_timeline_rows_with_display(
            &cache,
            &sample_item(),
            &users,
            &me,
            &clean_display,
            &empty_statuses,
            &tz,
            today,
        );
        assert!(clean_rows.iter().any(|r| matches!(
            r,
            TimelineRow::Post {
                post_id,
                compact: false,
                colorize_username: false,
                ..
            } if post_id == "p1"
        )));

        let compact_colored_display = crate::settings::DisplaySettings {
            message_display: crate::settings::MessageDisplay::Compact,
            colorize_usernames: true,
            ..clean_display.clone()
        };
        let compact_colored_rows = build_timeline_rows_with_display(
            &cache,
            &sample_item(),
            &users,
            &me,
            &compact_colored_display,
            &empty_statuses,
            &tz,
            today,
        );
        assert!(compact_colored_rows.iter().any(|r| matches!(
            r,
            TimelineRow::Post {
                post_id,
                compact: true,
                colorize_username: true,
                ..
            } if post_id == "p1"
        )));

        let compact_plain_display = crate::settings::DisplaySettings {
            message_display: crate::settings::MessageDisplay::Compact,
            colorize_usernames: false,
            ..clean_display
        };
        let compact_plain_rows = build_timeline_rows_with_display(
            &cache,
            &sample_item(),
            &users,
            &me,
            &compact_plain_display,
            &empty_statuses,
            &tz,
            today,
        );
        assert!(compact_plain_rows.iter().any(|r| matches!(
            r,
            TimelineRow::Post {
                post_id,
                compact: true,
                colorize_username: false,
                ..
            } if post_id == "p1"
        )));
    }

    #[test]
    fn channel_stream_max_width_projects_full_and_centered_modes() {
        assert_eq!(
            channel_stream_max_width(crate::settings::ChannelDisplayMode::Full),
            None
        );
        assert_eq!(
            channel_stream_max_width(crate::settings::ChannelDisplayMode::Centered),
            Some(960.0)
        );
    }

    #[test]
    fn resolve_image_preview_expanded_respects_default_and_per_image_override() {
        assert!(resolve_image_preview_expanded(false, None));
        assert!(!resolve_image_preview_expanded(true, None));
        assert!(!resolve_image_preview_expanded(false, Some(false)));
        assert!(resolve_image_preview_expanded(true, Some(true)));
    }

    #[test]
    fn bounded_image_preview_dimensions_preserves_aspect_ratio_and_caps_bounds() {
        assert_eq!(bounded_image_preview_size(1600, 800), (420.0, 210.0));
        assert_eq!(bounded_image_preview_size(400, 1200), (100.0, 300.0));
        assert_eq!(bounded_image_preview_size(200, 150), (200.0, 150.0));
        assert_eq!(bounded_image_preview_size(0, 0), (320.0, 180.0));
    }

    #[test]
    fn click_to_reply_and_quick_reaction_gating_respect_display_settings() {
        assert!(should_open_thread_on_post_click(true, false, true));
        assert!(!should_open_thread_on_post_click(true, false, false));
        assert!(!should_open_thread_on_post_click(false, false, true));
        assert!(!should_open_thread_on_post_click(true, true, true));

        let mut display = crate::settings::DisplaySettings::resolve(
            &[],
            &crate::mattermost::UserTimezone::default(),
            &crate::mattermost::ServerClientConfig::default(),
            &crate::mattermost::ClientLicense::default(),
        );
        assert!(display.quick_reactions_active());

        display.one_click_reactions_enabled = false;
        assert!(!display.quick_reactions_active());

        display.one_click_reactions_enabled = true;
        display.emoji_picker_enabled = false;
        assert!(!display.quick_reactions_active());
    }

    #[test]
    fn render_emoticons_converts_prose_and_preserves_code_and_disabled_mode() {
        let prose = "Hello :) and :D and ;-) and :P!";
        assert_eq!(format_post_message_text(prose, false), prose);
        assert_eq!(
            format_post_message_text(prose, true),
            "Hello 🙂 and 😀 and 😉 and 😛!"
        );

        assert_eq!(
            format_post_message_text("Sad :( or :'( or <3 or </3", true),
            "Sad 🙁 or 😢 or ❤️ or 💔"
        );
        assert_eq!(
            format_post_message_text("Cool 8) or B-) and >:( and O:)", true),
            "Cool 😎 or 😎 and 😠 and 😇"
        );
        assert_eq!(
            format_post_message_text("Confused :/ and :| and :O and :S and :* and XD", true),
            "Confused 😕 and 😐 and 😮 and 😖 and 😘 and 😆"
        );

        // URLs, numbers, and :shortcodes: must not be mangled.
        let non_emoticons = "Check https://example.com/a:b and 2028) and :pizza:";
        assert_eq!(format_post_message_text(non_emoticons, true), non_emoticons);

        // Inline code spans (single and double backticks) must remain literal.
        let inline_code = "Use `:)` and ``:D`` in code, but :) outside";
        assert_eq!(
            format_post_message_text(inline_code, true),
            "Use `:)` and ``:D`` in code, but 🙂 outside"
        );

        // Fenced code blocks must remain literal.
        let fenced = "Before :)\n```rust\nlet x = \":) :D <3\";\n```\nAfter :D";
        assert_eq!(
            format_post_message_text(fenced, true),
            "Before 🙂\n```rust\nlet x = \":) :D <3\";\n```\nAfter 😀"
        );
    }

    #[test]
    fn build_timeline_rows_with_display_resolves_author_presence_when_enabled() {
        let tz = jiff::tz::TimeZone::UTC;
        let today = jiff::civil::date(2026, 12, 16);
        let me = sample_user("u_me", "me", "Me", "User");
        let alice = sample_user("u_alice", "alice", "Alice", "Smith");
        let bob = sample_user("u_bob", "bob", "Bob", "Jones");
        let carol = sample_user("u_carol", "carol", "Carol", "Lee");
        let mut bot = sample_user("u_bot", "bot", "Bot", "User");
        bot.is_bot = true;

        let mut users = HashMap::new();
        users.insert(me.id.clone(), me.clone());
        users.insert(alice.id.clone(), alice.clone());
        users.insert(bob.id.clone(), bob.clone());
        users.insert(carol.id.clone(), carol.clone());
        users.insert(bot.id.clone(), bot.clone());

        let t0 = jiff::civil::date(2026, 12, 16)
            .at(10, 0, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();

        let mut posts_by_id = HashMap::new();
        posts_by_id.insert("p1".into(), sample_post("p1", "u_alice", t0, "hi"));
        posts_by_id.insert("p2".into(), sample_post("p2", "u_bob", t0 + 1000, "yo"));
        posts_by_id.insert("p3".into(), sample_post("p3", "u_carol", t0 + 2000, "hey"));
        posts_by_id.insert(
            "p4".into(),
            sample_post("p4", "u_unknown", t0 + 3000, "offline"),
        );
        posts_by_id.insert("p5".into(), sample_post("p5", "u_bot", t0 + 4000, "beep"));

        let cache = ChannelChatCache {
            chronological_ids: vec![
                "p1".into(),
                "p2".into(),
                "p3".into(),
                "p4".into(),
                "p5".into(),
            ],
            posts_by_id,
            has_loaded_once: true,
            ..Default::default()
        };

        let mut statuses = HashMap::new();
        statuses.insert("u_alice".into(), "online".into());
        statuses.insert("u_bob".into(), "dnd".into());
        statuses.insert("u_carol".into(), "away".into());
        statuses.insert("u_bot".into(), "online".into());

        let display_on = crate::settings::DisplaySettings {
            collapsed_reply_threads: false,
            show_collapsed_reply_threads: true,
            use_military_time: false,
            teammate_name_display: crate::settings::TeammateNameDisplay::Username,
            teammate_name_display_locked: false,
            user_timezone: crate::mattermost::UserTimezone::default(),
            timezone: tz.clone(),
            collapse_category_with_unreads: false,
            message_display: crate::settings::MessageDisplay::Clean,
            colorize_usernames: true,
            channel_display_mode: crate::settings::ChannelDisplayMode::Full,
            collapse_previews: false,
            availability_status_on_posts: true,
            click_to_reply: true,
            one_click_reactions_enabled: true,
            emoji_picker_enabled: true,
            render_emoticons_as_emoji: true,
        };

        let rows_on = build_timeline_rows_with_display(
            &cache,
            &sample_item(),
            &users,
            &me,
            &display_on,
            &statuses,
            &tz,
            today,
        );
        let status_for = |rows: &[TimelineRow], target_id: &str| -> Option<String> {
            rows.iter().find_map(|r| match r {
                TimelineRow::Post {
                    post_id,
                    author_status,
                    ..
                } if post_id == target_id => author_status.clone(),
                _ => None,
            })
        };
        assert_eq!(status_for(&rows_on, "p1").as_deref(), Some("online"));
        assert_eq!(status_for(&rows_on, "p2").as_deref(), Some("dnd"));
        assert_eq!(status_for(&rows_on, "p3").as_deref(), Some("away"));
        assert_eq!(status_for(&rows_on, "p4").as_deref(), Some("offline"));
        assert_eq!(status_for(&rows_on, "p5"), None);

        let display_off = crate::settings::DisplaySettings {
            availability_status_on_posts: false,
            ..display_on
        };
        let rows_off = build_timeline_rows_with_display(
            &cache,
            &sample_item(),
            &users,
            &me,
            &display_off,
            &statuses,
            &tz,
            today,
        );
        for id in ["p1", "p2", "p3", "p4", "p5"] {
            assert_eq!(status_for(&rows_off, id), None);
        }
    }

    #[test]
    fn project_post_body_bypasses_markdown_and_emoticons_when_formatting_disabled() {
        let raw = "**bold** :)\nline 2";
        let formatted = project_post_body(raw, true, true);
        assert_eq!(formatted.mode, PostBodyRenderMode::Markdown);
        assert_eq!(formatted.text, "**bold** 🙂\nline 2");
        assert!(!formatted.is_long);

        let plain = project_post_body(raw, false, true);
        assert_eq!(plain.mode, PostBodyRenderMode::PlainText);
        assert_eq!(plain.text, raw);
        assert!(!plain.is_long);

        let long_raw = (0..20)
            .map(|i| format!("Line {i} :) *raw*"))
            .collect::<Vec<_>>()
            .join("\n");
        let long_plain = project_post_body(&long_raw, false, true);
        assert_eq!(long_plain.mode, PostBodyRenderMode::PlainText);
        assert_eq!(long_plain.text, long_raw);
        assert!(long_plain.is_long);
    }

    #[test]
    fn project_post_body_with_keywords_highlights_markdown_and_plaintext_without_corrupting_code() {
        let keys = vec![
            crate::keywords::KeywordPattern::new("@alice", false),
            crate::keywords::KeywordPattern::new("outage", false),
        ];
        let raw =
            "Hey @alice, `outage` in inline code and\n```\n@alice outage\n```\nbut outage here!";

        let md = project_post_body_with_keywords(raw, true, true, &keys);
        assert_eq!(md.mode, PostBodyRenderMode::Markdown);
        assert_eq!(
            md.text,
            "Hey <mark>@alice</mark>, `outage` in inline code and\n```\n@alice outage\n```\nbut <mark>outage</mark> here!"
        );
        assert!(md.highlight_ranges.is_empty());

        let plain = project_post_body_with_keywords(raw, false, true, &keys);
        assert_eq!(plain.mode, PostBodyRenderMode::PlainText);
        assert_eq!(plain.text, raw);
        assert_eq!(plain.highlight_ranges.len(), 2);
        assert_eq!(&plain.text[plain.highlight_ranges[0].clone()], "@alice");
        assert_eq!(&plain.text[plain.highlight_ranges[1].clone()], "outage");
    }

    #[test]
    fn build_timeline_rows_with_settings_filters_join_leave_posts_except_current_user() {
        let me = sample_user("u1", "alice", "Alice", "Smith");
        let bob = sample_user("u2", "bob", "Bob", "Jones");
        let users = HashMap::from([("u1".to_string(), me.clone()), ("u2".to_string(), bob)]);

        let join_leave_types = [
            "system_join_leave",
            "system_join_channel",
            "system_leave_channel",
            "system_add_remove",
            "system_add_to_channel",
            "system_remove_from_channel",
            "system_join_team",
            "system_leave_team",
            "system_add_to_team",
            "system_remove_from_team",
            "system_combined_user_activity",
        ];

        let mut posts = Vec::new();
        let mut ts = 1_700_000_000_000i64;
        for (idx, post_type) in join_leave_types.iter().enumerate() {
            let mut p = sample_post(&format!("jl-{idx}"), "u2", ts, &format!("msg {post_type}"));
            p.post_type = (*post_type).to_string();
            p.props = serde_json::json!({ "username": "bob" });
            posts.push(p);
            ts += 1_000;
        }

        // Non-join/leave system post should always remain visible.
        let mut header_post = sample_post("sys-header", "u2", ts, "updated header");
        header_post.post_type = "system_header_change".to_string();
        posts.push(header_post);
        ts += 1_000;

        // Current-user exceptions: username, addedUsername, removedUsername, and nested user_activity_posts.
        let mut self_join = sample_post("self-join", "u1", ts, "alice joined");
        self_join.post_type = "system_join_channel".to_string();
        self_join.props = serde_json::json!({ "username": "alice" });
        posts.push(self_join);
        ts += 1_000;

        let mut self_added = sample_post("self-added", "u2", ts, "alice added");
        self_added.post_type = "system_add_to_channel".to_string();
        self_added.props = serde_json::json!({ "addedUsername": "alice", "username": "bob" });
        posts.push(self_added);
        ts += 1_000;

        let mut self_removed = sample_post("self-removed", "u2", ts, "alice removed");
        self_removed.post_type = "system_remove_from_channel".to_string();
        self_removed.props = serde_json::json!({ "removedUsername": "alice", "username": "bob" });
        posts.push(self_removed);
        ts += 1_000;

        let mut combined_with_me = sample_post("combined-me", "u2", ts, "combined activity");
        combined_with_me.post_type = "system_combined_user_activity".to_string();
        combined_with_me.props = serde_json::json!({
            "user_activity_posts": [
                { "type": "system_join_channel", "props": { "username": "bob" } },
                { "type": "system_add_to_channel", "props": { "addedUsername": "alice" } }
            ]
        });
        posts.push(combined_with_me);

        let mut cache = ChannelChatCache::default();
        let order: Vec<String> = posts.iter().map(|p| p.id.clone()).collect();
        merge_posts_into_cache(
            &mut cache,
            ChannelPostsPayload {
                post_list: PostList {
                    order: order.into_iter().rev().collect(),
                    posts: posts.into_iter().map(|p| (p.id.clone(), p)).collect(),
                    next_post_id: String::new(),
                    prev_post_id: String::new(),
                    has_next: false,
                    matches: HashMap::new(),
                },
                stats: None,
                users: HashMap::new(),
            },
            false,
        );

        let display = crate::settings::DisplaySettings::resolve(
            &[],
            &crate::mattermost::UserTimezone::default(),
            &crate::mattermost::ServerClientConfig::default(),
            &crate::mattermost::ClientLicense::default(),
        );
        let tz = jiff::tz::TimeZone::UTC;
        let today = jiff::civil::date(2023, 11, 14);

        let adv_on = crate::settings::AdvancedSettings {
            send_on_ctrl_enter: crate::settings::SendOnCtrlEnterMode::CodeBlocksOnly,
            formatting: true,
            join_leave: true,
            unread_scroll_position: crate::settings::UnreadScrollPosition::StartFromLeftOff,
            show_deactivate_account: false,
        };
        let rows_on = build_timeline_rows_with_settings(
            &cache,
            &sample_item(),
            &users,
            &me,
            &display,
            &adv_on,
            &HashMap::new(),
            &tz,
            today,
        );
        let sys_ids_on: Vec<&str> = rows_on
            .iter()
            .filter_map(|r| match r {
                TimelineRow::SystemMessage { post_id, .. } => Some(post_id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(sys_ids_on.len(), 16);

        let adv_off = crate::settings::AdvancedSettings {
            join_leave: false,
            ..adv_on
        };
        let rows_off = build_timeline_rows_with_settings(
            &cache,
            &sample_item(),
            &users,
            &me,
            &display,
            &adv_off,
            &HashMap::new(),
            &tz,
            today,
        );
        let sys_ids_off: Vec<&str> = rows_off
            .iter()
            .filter_map(|r| match r {
                TimelineRow::SystemMessage { post_id, .. } => Some(post_id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            sys_ids_off,
            vec![
                "sys-header",
                "self-join",
                "self-added",
                "self-removed",
                "combined-me"
            ]
        );
    }

    #[test]
    fn resolve_unread_scroll_target_projects_separator_overflow_newest_and_read() {
        use crate::chat::{UnreadScrollTarget, resolve_unread_scroll_target};
        use crate::settings::UnreadScrollPosition;

        let mut cache = ChannelChatCache {
            chronological_ids: vec!["p1".to_string(), "p2".to_string()],
            initial_last_viewed_at: 1000,
            ..Default::default()
        };
        cache
            .posts_by_id
            .insert("p1".to_string(), sample_post("p1", "u2", 900, "older read"));
        cache
            .posts_by_id
            .insert("p2".to_string(), sample_post("p2", "u2", 1200, "unread"));

        let rows_with_separator = vec![
            TimelineRow::DateSeparator {
                label: "Today".to_string(),
            },
            TimelineRow::SystemMessage {
                post_id: "p1".to_string(),
                timestamp: "10:00 AM".to_string(),
                message: "older read".to_string(),
            },
            TimelineRow::NewMessagesSeparator,
            TimelineRow::SystemMessage {
                post_id: "p2".to_string(),
                timestamp: "10:05 AM".to_string(),
                message: "unread".to_string(),
            },
        ];

        // 1. StartFromLeftOff targets NewMessagesSeparator row index when present.
        assert_eq!(
            resolve_unread_scroll_target(
                &rows_with_separator,
                &cache,
                UnreadScrollPosition::StartFromLeftOff
            ),
            UnreadScrollTarget::Row(2)
        );

        // 2. StartFromNewest targets Bottom even when NewMessagesSeparator is present.
        assert_eq!(
            resolve_unread_scroll_target(
                &rows_with_separator,
                &cache,
                UnreadScrollPosition::StartFromNewest
            ),
            UnreadScrollTarget::Bottom
        );

        // 3. All loaded posts newer than initial_last_viewed_at without separator -> index 0.
        let mut overflow_cache = ChannelChatCache {
            chronological_ids: vec!["p1".to_string(), "p2".to_string()],
            initial_last_viewed_at: 500,
            ..Default::default()
        };
        overflow_cache
            .posts_by_id
            .insert("p1".to_string(), sample_post("p1", "u2", 900, "unread 1"));
        overflow_cache
            .posts_by_id
            .insert("p2".to_string(), sample_post("p2", "u2", 1200, "unread 2"));
        let rows_without_separator = vec![
            TimelineRow::SystemMessage {
                post_id: "p1".to_string(),
                timestamp: "10:00 AM".to_string(),
                message: "unread 1".to_string(),
            },
            TimelineRow::SystemMessage {
                post_id: "p2".to_string(),
                timestamp: "10:05 AM".to_string(),
                message: "unread 2".to_string(),
            },
        ];
        assert_eq!(
            resolve_unread_scroll_target(
                &rows_without_separator,
                &overflow_cache,
                UnreadScrollPosition::StartFromLeftOff
            ),
            UnreadScrollTarget::Row(0)
        );

        // 4. Read channel (initial_last_viewed_at == 0) -> Bottom.
        let read_cache = ChannelChatCache {
            initial_last_viewed_at: 0,
            ..overflow_cache
        };
        assert_eq!(
            resolve_unread_scroll_target(
                &rows_without_separator,
                &read_cache,
                UnreadScrollPosition::StartFromLeftOff
            ),
            UnreadScrollTarget::Bottom
        );
    }

    #[test]
    fn append_realtime_post_to_cache_deduplicates_and_updates_root_reply_count() {
        let mut cache = ChannelChatCache {
            has_loaded_once: true,
            ..Default::default()
        };
        let mut root = sample_post("root-1", "u1", 1_000, "root");
        root.channel_id = "ch-1".into();
        assert!(append_realtime_post_to_cache(&mut cache, root.clone()));
        assert!(!append_realtime_post_to_cache(&mut cache, root));
        assert_eq!(cache.chronological_ids, vec!["root-1"]);

        let mut reply = sample_post("reply-1", "u2", 2_000, "reply");
        reply.channel_id = "ch-1".into();
        reply.root_id = "root-1".into();
        assert!(append_realtime_post_to_cache(&mut cache, reply.clone()));
        assert!(!append_realtime_post_to_cache(&mut cache, reply));
        assert_eq!(cache.chronological_ids, vec!["root-1", "reply-1"]);
        assert_eq!(cache.posts_by_id["root-1"].reply_count, 1);
    }

    #[test]
    fn append_realtime_post_to_thread_filters_and_deduplicates() {
        let mut root = sample_post("root-1", "u1", 1_000, "root");
        root.channel_id = "ch-1".into();
        let mut posts_by_id = HashMap::new();
        posts_by_id.insert("root-1".into(), root);
        let mut thread = ActiveThreadState {
            channel_id: "ch-1".into(),
            root_post_id: "root-1".into(),
            posts_by_id,
            chronological_ids: vec!["root-1".into()],
            is_loading: false,
            error: None,
        };

        let mut unrelated = sample_post("other-1", "u2", 1_500, "unrelated");
        unrelated.channel_id = "ch-1".into();
        unrelated.root_id = "root-2".into();
        assert!(!append_realtime_post_to_thread(&mut thread, unrelated));

        let mut reply = sample_post("reply-1", "u2", 2_000, "reply");
        reply.channel_id = "ch-1".into();
        reply.root_id = "root-1".into();
        assert!(append_realtime_post_to_thread(&mut thread, reply.clone()));
        assert!(!append_realtime_post_to_thread(&mut thread, reply));
        assert_eq!(thread.chronological_ids, vec!["root-1", "reply-1"]);
    }

    #[test]
    fn apply_post_edited_and_deleted_updates_cache_and_thread_live() {
        let mut cache = ChannelChatCache::default();
        let mut root = sample_post("root-1", "u1", 1_000, "initial root");
        root.channel_id = "ch-1".into();
        let mut reply = sample_post("reply-1", "u2", 2_000, "initial reply");
        reply.channel_id = "ch-1".into();
        reply.root_id = "root-1".into();
        assert!(append_realtime_post_to_cache(&mut cache, root.clone()));
        assert!(append_realtime_post_to_cache(&mut cache, reply.clone()));
        assert_eq!(cache.posts_by_id["root-1"].reply_count, 1);

        let mut thread = ActiveThreadState {
            channel_id: "ch-1".into(),
            root_post_id: "root-1".into(),
            posts_by_id: cache.posts_by_id.clone(),
            chronological_ids: cache.chronological_ids.clone(),
            is_loading: false,
            error: None,
        };

        let mut edited_reply = reply.clone();
        edited_reply.message = "edited reply".into();
        edited_reply.edit_at = 2_500;
        assert!(super::apply_post_edited_to_cache(&mut cache, &edited_reply));
        assert!(super::apply_post_edited_to_thread(
            &mut thread,
            &edited_reply
        ));
        assert_eq!(cache.posts_by_id["reply-1"].message, "edited reply");
        assert_eq!(thread.posts_by_id["reply-1"].message, "edited reply");

        assert!(super::apply_post_deleted_to_cache(&mut cache, "reply-1"));
        assert!(!cache.posts_by_id.contains_key("reply-1"));
        assert_eq!(cache.chronological_ids, vec!["root-1"]);
        assert_eq!(cache.posts_by_id["root-1"].reply_count, 0);

        assert!(super::apply_post_deleted_to_thread(&mut thread, "reply-1"));
        assert!(!thread.posts_by_id.contains_key("reply-1"));
        assert_eq!(thread.chronological_ids, vec!["root-1"]);
        assert_eq!(thread.posts_by_id["root-1"].reply_count, 0);

        // Deleting missing post returns false
        assert!(!super::apply_post_deleted_to_cache(&mut cache, "reply-1"));
        assert!(!super::apply_post_deleted_to_thread(&mut thread, "reply-1"));
    }
}
