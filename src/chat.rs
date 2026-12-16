use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    label::Label,
    message_scroller::MessageScroller,
    scroll::ScrollableElement as _,
    text::TextView,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::LoginApp;
use crate::composer::{ComposerTarget, render_composer, render_post_priority_badge};
use crate::icons::{icon, icon_filled};
use crate::mattermost::{
    ChannelPostsPayload, ChannelStats, FileInfo, LoginSuccess, MattermostUser, MessageAttachment,
    Post, PostPriorityMetadata, Preference, SidebarChannelItem, SidebarChannelKind, is_crt_enabled,
    teammate_name_display, use_military_time,
};
use crate::sidebar::{GOLD_STAR, status_color};

const POST_COLLAPSE_TIMEOUT_MS: i64 = 300_000;
const MAX_COLLAPSED_POST_HEIGHT: f32 = 360.0;
const COLLAPSE_VISUAL_LINE_THRESHOLD: usize = 18;
const COLLAPSE_CHARS_PER_LINE: usize = 78;
const COLLAPSE_CHAR_THRESHOLD: usize = 1400;
const NEW_MESSAGES_COLOR: u32 = 0xd24b4e;
const BOT_BADGE_BG: u32 = 0x1e325c;
const PIN_BADGE_COLOR: u32 = 0xd97706;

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
        author_name: String,
        author_initials: String,
        author_is_bot: bool,
        timestamp: String,
        short_timestamp: String,
        consecutive: bool,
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

pub fn emoji_display(name: &str) -> String {
    match name {
        "+1" | "thumbsup" => "👍".to_string(),
        "-1" | "thumbsdown" => "👎".to_string(),
        "heart" | "red_heart" => "❤️".to_string(),
        "tada" => "🎉".to_string(),
        "smile" => "😄".to_string(),
        "grinning" => "😀".to_string(),
        "slightly_smiling_face" => "🙂".to_string(),
        "joy" => "😂".to_string(),
        "laughing" | "satisfied" => "😆".to_string(),
        "eyes" => "👀".to_string(),
        "fire" => "🔥".to_string(),
        "rocket" => "🚀".to_string(),
        "100" => "💯".to_string(),
        "white_check_mark" => "✅".to_string(),
        "heavy_check_mark" => "✔️".to_string(),
        "x" => "❌".to_string(),
        "clap" => "👏".to_string(),
        "thinking" | "thinking_face" => "🤔".to_string(),
        "wave" => "👋".to_string(),
        "pray" => "🙏".to_string(),
        "sparkles" => "✨".to_string(),
        "star" => "⭐".to_string(),
        "warning" => "⚠️".to_string(),
        "bulb" => "💡".to_string(),
        "wrench" => "🔧".to_string(),
        "bug" => "🐛".to_string(),
        "memo" => "📝".to_string(),
        "raised_hands" => "🙌".to_string(),
        "ok_hand" => "👌".to_string(),
        "saluting_face" => "🫡".to_string(),
        "sob" => "😭".to_string(),
        "angry" => "😠".to_string(),
        "partying_face" => "🥳".to_string(),
        other => format!(":{other}:"),
    }
}

fn initials_from_name(name: &str) -> String {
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

fn resolve_post_author(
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

pub fn build_timeline_rows(
    cache: &ChannelChatCache,
    item: &SidebarChannelItem,
    users_by_id: &HashMap<String, MattermostUser>,
    current_user: &MattermostUser,
    preferences: &[Preference],
) -> Vec<TimelineRow> {
    let tz = jiff::tz::TimeZone::system();
    let today = jiff::ZonedDateTime::now().date();
    build_timeline_rows_with_tz(
        cache,
        item,
        users_by_id,
        current_user,
        preferences,
        &tz,
        today,
    )
}

pub fn build_timeline_rows_with_tz(
    cache: &ChannelChatCache,
    item: &SidebarChannelItem,
    users_by_id: &HashMap<String, MattermostUser>,
    current_user: &MattermostUser,
    preferences: &[Preference],
    tz: &jiff::tz::TimeZone,
    today: jiff::civil::Date,
) -> Vec<TimelineRow> {
    let crt_enabled = is_crt_enabled(preferences);
    let name_format = teammate_name_display(preferences);
    let military_time = use_military_time(preferences);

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

        rows.push(TimelineRow::Post {
            post_id: post.id.clone(),
            root_id: post.root_id.clone(),
            author_name,
            author_initials,
            author_is_bot,
            timestamp,
            short_timestamp,
            consecutive,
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

fn render_header_channel_icon(kind: &SidebarChannelKind, cx: &App) -> AnyElement {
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
                .size(px(26.))
                .rounded_full()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .flex_shrink_0()
                .child(
                    Label::new(initials.clone())
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(-1.))
                        .bottom(px(-1.))
                        .size(px(8.))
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
            .size(px(24.))
            .rounded(px(5.))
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

fn render_channel_header(
    app: &LoginApp,
    item: &SidebarChannelItem,
    cache: Option<&ChannelChatCache>,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let channel_id = item.channel.id.clone();
    let is_favorite = item.is_favorite;
    let header_note = if !item.channel.header.trim().is_empty() {
        item.channel.header.trim().to_string()
    } else {
        item.channel.purpose.trim().to_string()
    };

    let dm_meta = match &item.kind {
        SidebarChannelKind::Direct {
            teammate_id,
            status,
            is_self,
            ..
        } => {
            let username = app
                .users_by_id
                .get(teammate_id)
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
        .h(px(56.))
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
                        .size(px(26.))
                        .rounded(px(5.))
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
                .child(render_header_channel_icon(&item.kind, cx))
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
                                .rounded(px(4.))
                                .bg(cx.theme().secondary)
                                .child(div().size(px(6.)).rounded_full().bg(status_color(&status)))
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
                            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border))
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
                            .rounded(px(5.))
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
                            .rounded(px(5.))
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
                        .rounded(px(5.))
                        .bg(cx.theme().secondary)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(
                            Label::new(channel_kind_badge(&item.kind))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    div()
                        .id("chat-header-refresh-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .rounded(px(6.))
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

fn render_file_chips(files: &[FileInfo], cx: &App) -> impl IntoElement {
    div()
        .h_flex()
        .flex_wrap()
        .gap_2()
        .mt_1p5()
        .children(files.iter().map(|file| {
            let is_image = file.mime_type.starts_with("image/");
            let icon_name = if is_image {
                AssetIconName::Image
            } else {
                AssetIconName::FileText
            };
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
                .max_w(px(280.))
                .rounded(px(6.))
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .rounded(px(5.))
                        .bg(cx.theme().background)
                        .border_1()
                        .border_color(cx.theme().border)
                        .flex_shrink_0()
                        .child(icon(icon_name, 14., cx.theme().primary, cx)),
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
        }))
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

fn render_message_attachments(attachments: &[MessageAttachment], cx: &App) -> impl IntoElement {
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
                        .rounded(px(5.))
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().secondary)
                        .overflow_hidden()
                        .child(div().w(px(3.)).flex_shrink_0().bg(accent))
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
                                            .child(
                                                TextView::markdown(
                                                    SharedString::from(format!("att-md-{idx}")),
                                                    body,
                                                )
                                                .selectable(true),
                                            ),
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
                                                .min_w(px(120.))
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

fn render_reactions(reactions: &[GroupedReaction], cx: &App) -> impl IntoElement {
    div()
        .h_flex()
        .flex_wrap()
        .gap_1p5()
        .mt_1p5()
        .children(reactions.iter().map(|reaction| {
            let active = reaction.reacted_by_me;
            div()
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
                .child(Label::new(reaction.display.clone()).text_xs())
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
                if let Some(weak) = &weak {
                    let _ = weak.update(cx, |app, cx| {
                        app.toggle_post_expanded(pid.clone(), cx);
                    });
                }
            }),
    )
}

fn render_post_message_body(
    post_id: &str,
    message: &str,
    is_expanded: bool,
    app_weak: Option<&WeakEntity<LoginApp>>,
    cx: &App,
) -> AnyElement {
    let md_view = TextView::markdown(
        SharedString::from(format!("post-md-{post_id}")),
        message.to_string(),
    )
    .selectable(true);

    if !is_long_message(message) {
        return div()
            .w_full()
            .min_w_0()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(md_view)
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
                    .child(md_view),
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
                    .max_h(px(MAX_COLLAPSED_POST_HEIGHT))
                    .overflow_hidden()
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .child(md_view)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(56.))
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

#[allow(clippy::too_many_arguments)]
fn render_post_row_element(
    post_id: &str,
    root_id: &str,
    author_name: &str,
    author_initials: &str,
    author_is_bot: bool,
    timestamp: &str,
    short_timestamp: &str,
    consecutive: bool,
    is_pinned: bool,
    is_edited: bool,
    is_deleted: bool,
    is_expanded: bool,
    message: &str,
    reply_context: Option<&ReplyContext>,
    reply_count: i64,
    files: &[FileInfo],
    attachments: &[MessageAttachment],
    reactions: &[GroupedReaction],
    priority: Option<&PostPriorityMetadata>,
    allow_reply_action: bool,
    show_thread_chip: bool,
    app_weak: Option<WeakEntity<LoginApp>>,
    is_last: bool,
    cx: &App,
) -> AnyElement {
    let post_id_owned = post_id.to_string();
    let is_inline_reply = allow_reply_action && !root_id.is_empty();
    let thread_root_id = if root_id.is_empty() {
        post_id.to_string()
    } else {
        root_id.to_string()
    };
    let row_id = SharedString::from(format!("chat-post-{post_id}"));
    let row_group = SharedString::from(format!("post-row-{post_id}"));

    div()
        .id(row_id)
        .group(row_group.clone())
        .relative()
        .h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .px_5()
        .when(!consecutive, |this| this.pt_3())
        .when(consecutive, |this| this.pt_0p5())
        .pb(if is_last { px(20.) } else { px(4.) })
        .gap_3()
        .hover(|s| s.bg(cx.theme().secondary.opacity(0.45)))
        .child(
            // Left gutter: 36px avatar on full posts, or subtle timestamp spacer on consecutive posts.
            div()
                .w(px(36.))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .when(!consecutive, |this| {
                    this.pt_0p5().child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(34.))
                            .rounded_full()
                            .bg(cx.theme().secondary)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(if author_is_bot {
                                icon(AssetIconName::Bot, 16., cx.theme().primary, cx)
                            } else {
                                Label::new(author_initials.to_string())
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .into_any_element()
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
        .child(
            div()
                .v_flex()
                .flex_1()
                .min_w_0()
                .when(!consecutive, |this| {
                    this.child(
                        div()
                            .h_flex()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .mb_0p5()
                            .child(
                                Label::new(author_name.to_string())
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground),
                            )
                            .when(author_is_bot, |this| {
                                this.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(4.))
                                        .bg(rgb(BOT_BADGE_BG))
                                        .child(
                                            Label::new("BOT")
                                                .text_xs()
                                                .font_bold()
                                                .text_color(rgb(0xffffff)),
                                        ),
                                )
                            })
                            .child(
                                Label::new(timestamp.to_string())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .when(is_pinned, |this| {
                                this.child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap_1()
                                        .child(icon(
                                            AssetIconName::Pin,
                                            11.,
                                            rgb(PIN_BADGE_COLOR),
                                            cx,
                                        ))
                                        .child(
                                            Label::new("Pinned")
                                                .text_xs()
                                                .text_color(rgb(PIN_BADGE_COLOR)),
                                        ),
                                )
                            })
                            .when_some(
                                priority.and_then(|p| render_post_priority_badge(p, cx)),
                                |this, badge| this.child(badge),
                            ),
                    )
                })
                .child(
                    div()
                        .v_flex()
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
                                    .id(SharedString::from(format!("reply-context-{post_id}")))
                                    .h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .mb_1()
                                    .pr_1p5()
                                    .py_0p5()
                                    .rounded(px(4.))
                                    .when(allow_reply_action, |this| {
                                        this.cursor_pointer()
                                            .hover(|s| s.bg(cx.theme().secondary.opacity(0.7)))
                                            .on_click(move |_, window, cx| {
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
                                post_id,
                                message,
                                is_expanded,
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
                            this.child(render_file_chips(files, cx))
                        })
                        .when(!attachments.is_empty(), |this| {
                            this.child(render_message_attachments(attachments, cx))
                        })
                        .when(!reactions.is_empty(), |this| {
                            this.child(render_reactions(reactions, cx))
                        }),
                )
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
                            .id(SharedString::from(format!("thread-chip-{post_id}")))
                            .h_flex()
                            .items_center()
                            .gap_1p5()
                            .mt_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded(px(6.))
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
                                if let Some(weak) = &weak {
                                    let _ = weak.update(cx, |app, cx| {
                                        app.open_thread(pid.clone(), Some(window), cx);
                                    });
                                }
                            }),
                    )
                }),
        )
        .when(allow_reply_action && !is_deleted, |this| {
            let reply_target_id = thread_root_id.clone();
            let weak = app_weak.clone();
            let reply_label = if reply_count > 0 {
                reply_count.to_string()
            } else {
                "Reply".to_string()
            };
            this.child(
                div()
                    .absolute()
                    .top_1()
                    .right_5()
                    .opacity(0.)
                    .group_hover(row_group, |s| s.opacity(1.))
                    .h_flex()
                    .items_center()
                    .gap_0p5()
                    .p_0p5()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .shadow_md()
                    .child(
                        div()
                            .id(SharedString::from(format!("reply-btn-{post_id}")))
                            .h_flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().secondary_hover))
                            .child(icon(
                                AssetIconName::Reply,
                                13.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new(reply_label)
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().foreground),
                            )
                            .on_click(move |_, window, cx| {
                                if let Some(weak) = &weak {
                                    let _ = weak.update(cx, |app, cx| {
                                        app.open_thread(reply_target_id.clone(), Some(window), cx);
                                    });
                                }
                            }),
                    ),
            )
        })
        .into_any_element()
}

fn render_timeline_row(
    row: &TimelineRow,
    is_last: bool,
    channel_id: &str,
    crt_enabled: bool,
    expanded_post_ids: &HashSet<String>,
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
            .pb(if is_last { px(24.) } else { px(16.) })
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
                            .size(px(44.))
                            .rounded_full()
                            .bg(cx.theme().secondary)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(render_header_channel_icon(kind, cx)),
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
            .pb(if is_last { px(20.) } else { px(6.) })
            .gap_3()
            .child(
                div()
                    .w(px(36.))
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
            author_name,
            author_initials,
            author_is_bot,
            timestamp,
            short_timestamp,
            consecutive,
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
        } => render_post_row_element(
            post_id,
            root_id,
            author_name,
            author_initials,
            *author_is_bot,
            timestamp,
            short_timestamp,
            *consecutive,
            *is_pinned,
            *is_edited,
            *is_deleted,
            expanded_post_ids.contains(post_id),
            message,
            reply_context.as_ref(),
            *reply_count,
            files,
            attachments,
            reactions,
            priority.as_ref(),
            true,
            crt_enabled,
            Some(app_weak.clone()),
            is_last,
            cx,
        ),
    }
}

fn render_thread_panel(
    app: &LoginApp,
    session: &LoginSuccess,
    thread: &ActiveThreadState,
    channel_title: &str,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let tz = jiff::tz::TimeZone::system();
    let name_format = teammate_name_display(&app.preferences);
    let military_time = use_military_time(&app.preferences);
    let root_post_id = thread.root_post_id.clone();

    let mut post_elements: Vec<AnyElement> = Vec::new();
    let total = thread.chronological_ids.len();
    for (idx, post_id) in thread.chronological_ids.iter().enumerate() {
        let Some(post) = thread.posts_by_id.get(post_id) else {
            continue;
        };
        if post.delete_at > 0 && idx > 0 {
            continue;
        }
        let (author_name, author_initials, author_is_bot) =
            resolve_post_author(post, &app.users_by_id, name_format);
        let timestamp = format_post_time(post.create_at, &tz, military_time);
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
        let is_expanded = app.expanded_post_ids.contains(&thread_post_id);
        post_elements.push(render_post_row_element(
            &thread_post_id,
            "",
            &author_name,
            &author_initials,
            author_is_bot,
            &timestamp,
            &short_timestamp,
            false,
            post.is_pinned,
            is_edited,
            is_deleted,
            is_expanded,
            &post.message,
            None,
            0,
            &files,
            &attachments,
            &reactions,
            priority,
            false,
            false,
            Some(cx.entity().downgrade()),
            idx + 1 == total,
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
        .w(px(360.))
        .h_full()
        .flex_shrink_0()
        .bg(cx.theme().background)
        .border_l_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .h_flex()
                .w_full()
                .h(px(56.))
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
                        .id("close-thread-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .child(icon(AssetIconName::X, 15., cx.theme().muted_foreground, cx))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_thread(cx);
                        })),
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
            &app.thread_composer,
            ComposerTarget::Thread {
                channel_id: thread.channel_id.clone(),
                root_id: thread.root_post_id.clone(),
            },
            "Reply to this thread...",
            cx,
        ))
}

pub fn render_chat_session(
    app: &LoginApp,
    session: &LoginSuccess,
    selected_item: Option<&SidebarChannelItem>,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let Some(item) = selected_item else {
        return div()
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
            )
            .into_any_element();
    };

    let channel_id = item.channel.id.clone();
    let cache = app.chat_caches.get(&channel_id);
    let is_initial_loading = cache.is_none_or(|c| c.is_loading && !c.has_loaded_once);
    let empty_error = cache
        .filter(|c| c.chronological_ids.is_empty())
        .and_then(|c| c.error.clone());
    let inline_error = cache
        .filter(|c| !c.chronological_ids.is_empty())
        .and_then(|c| c.error.clone());

    let timeline = app.active_timeline.clone();
    let row_count = timeline.len();
    let crt_enabled = is_crt_enabled(&app.preferences);
    let is_scrolled_up = app.message_scroller.read(cx).is_scrolled_up();
    let app_weak = cx.entity().downgrade();
    let scroller_ch_id = channel_id.clone();
    let expanded_post_ids = app.expanded_post_ids.clone();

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
                                .max_w(px(380.))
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
                                    render_timeline_row(
                                        row,
                                        is_last,
                                        &scroller_ch_id,
                                        crt_enabled,
                                        &expanded_post_ids,
                                        &app_weak,
                                        cx,
                                    )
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
                                    .bottom(px(14.))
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
        .child(render_composer(
            app,
            &app.channel_composer,
            ComposerTarget::Channel {
                channel_id: channel_id.clone(),
            },
            &format!("Write to {}", item.display_name),
            cx,
        ));

    div()
        .h_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(main_pane)
        .when_some(
            app.active_thread
                .as_ref()
                .filter(|t| t.channel_id == channel_id),
            |this, thread| {
                this.child(render_thread_panel(
                    app,
                    session,
                    thread,
                    &item.display_name,
                    cx,
                ))
            },
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{
        ChannelChatCache, TimelineRow, build_timeline_rows_with_tz, emoji_display,
        format_date_separator, format_file_size, format_post_time, is_long_message,
        merge_posts_into_cache,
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
}
