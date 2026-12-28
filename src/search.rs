use std::collections::HashMap;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, TITLE_BAR_HEIGHT,
    button::{Button, ButtonVariants as _},
    input::{Input, InputState},
    label::Label,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::LoginApp;
use crate::chat::{format_date_separator, format_post_time, resolve_post_author};
use crate::icons::{icon, render_avatar_image};
use crate::mattermost::{
    Channel, LoginSuccess, MattermostUser, Post, get_user_id_from_channel_name,
};
use crate::zoom::rem;

pub const SEARCH_PAGE_SIZE: usize = 20;
const MAX_RECENT_QUERIES: usize = 6;

/// Mutually exclusive contextual views displayed in the Right-Hand Sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RhsMode {
    #[default]
    Closed,
    SearchResults,
    RecentMentions,
    SavedMessages,
    Thread,
}

/// User or navigation actions that drive Right-Hand Sidebar state transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RhsAction {
    ToggleRecentMentions,
    ToggleSavedMessages,
    OpenSearchResults,
    OpenThread,
    Close,
    SwitchChannel,
    SwitchTeam,
}

/// Outcome of a Right-Hand Sidebar state transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RhsTransition {
    pub next_mode: RhsMode,
    pub clear_thread: bool,
    pub clear_search_query: bool,
    pub should_fetch: bool,
}

fn toggle_rhs_mode(current: RhsMode, target: RhsMode) -> RhsTransition {
    if current == target {
        RhsTransition {
            next_mode: RhsMode::Closed,
            clear_thread: true,
            clear_search_query: false,
            should_fetch: false,
        }
    } else {
        RhsTransition {
            next_mode: target,
            clear_thread: true,
            clear_search_query: true,
            should_fetch: true,
        }
    }
}

/// Computes the next Right-Hand Sidebar state from `current` and `action`.
pub fn transition_rhs(current: RhsMode, action: RhsAction) -> RhsTransition {
    match action {
        RhsAction::ToggleRecentMentions => toggle_rhs_mode(current, RhsMode::RecentMentions),
        RhsAction::ToggleSavedMessages => toggle_rhs_mode(current, RhsMode::SavedMessages),
        RhsAction::OpenSearchResults => RhsTransition {
            next_mode: RhsMode::SearchResults,
            clear_thread: true,
            clear_search_query: false,
            should_fetch: true,
        },
        RhsAction::OpenThread => RhsTransition {
            next_mode: RhsMode::Thread,
            clear_thread: false,
            clear_search_query: false,
            should_fetch: true,
        },
        RhsAction::Close => RhsTransition {
            next_mode: RhsMode::Closed,
            clear_thread: true,
            clear_search_query: false,
            should_fetch: false,
        },
        RhsAction::SwitchChannel | RhsAction::SwitchTeam => {
            if current == RhsMode::Thread {
                RhsTransition {
                    next_mode: RhsMode::Closed,
                    clear_thread: true,
                    clear_search_query: false,
                    should_fetch: false,
                }
            } else {
                RhsTransition {
                    next_mode: current,
                    clear_thread: false,
                    clear_search_query: false,
                    should_fetch: false,
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RhsJumpPlan {
    pub switch_to_team_id: Option<String>,
    pub select_channel_id: Option<String>,
    pub open_thread_root_id: Option<String>,
    pub next_rhs_mode: RhsMode,
}

pub fn plan_rhs_jump(
    post: &Post,
    channel_team_id: Option<&str>,
    active_team_id: Option<&str>,
    selected_channel_id: Option<&str>,
    current_rhs_mode: RhsMode,
) -> RhsJumpPlan {
    let switch_to_team_id = channel_team_id
        .map(str::trim)
        .filter(|tid| !tid.is_empty() && active_team_id != Some(*tid))
        .map(str::to_string);

    let select_channel_id =
        if switch_to_team_id.is_some() || selected_channel_id != Some(post.channel_id.as_str()) {
            Some(post.channel_id.clone())
        } else {
            None
        };

    let (open_thread_root_id, next_rhs_mode) = if !post.root_id.is_empty() {
        (
            Some(post.root_id.clone()),
            transition_rhs(current_rhs_mode, RhsAction::OpenThread).next_mode,
        )
    } else {
        (None, current_rhs_mode)
    };

    RhsJumpPlan {
        switch_to_team_id,
        select_channel_id,
        open_thread_root_id,
        next_rhs_mode,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RhsReplyPlan {
    pub thread_channel_id: String,
    pub thread_root_post_id: String,
    pub switch_center_channel: bool,
    pub next_rhs_mode: RhsMode,
}

pub fn plan_rhs_reply(post: &Post, current_rhs_mode: RhsMode) -> RhsReplyPlan {
    let thread_root_post_id = if post.root_id.is_empty() {
        post.id.clone()
    } else {
        post.root_id.clone()
    };
    RhsReplyPlan {
        thread_channel_id: post.channel_id.clone(),
        thread_root_post_id,
        switch_center_channel: false,
        next_rhs_mode: transition_rhs(current_rhs_mode, RhsAction::OpenThread).next_mode,
    }
}

/// Applies a save/unsave state change for `post_id` to an open Saved Messages list.
/// Returns `Some((removed_index, removed_item))` when an item is removed so callers
/// can restore it at its original position on rollback.
pub fn apply_saved_post_to_rhs_list(
    mode: RhsMode,
    results: &mut Vec<SearchResultItem>,
    post: Option<Post>,
    post_id: &str,
    is_saved: bool,
    restore_index: Option<usize>,
) -> Option<(usize, SearchResultItem)> {
    if mode != RhsMode::SavedMessages {
        return None;
    }

    if is_saved {
        if !results.iter().any(|item| item.post.id == post_id)
            && let Some(post) = post
        {
            let insert_at = restore_index.unwrap_or(0).min(results.len());
            results.insert(
                insert_at,
                SearchResultItem {
                    post,
                    matches: Vec::new(),
                },
            );
        }
        None
    } else if let Some(idx) = results.iter().position(|item| item.post.id == post_id) {
        Some((idx, results.remove(idx)))
    } else {
        None
    }
}

fn is_list_rhs_mode(mode: RhsMode) -> bool {
    matches!(
        mode,
        RhsMode::SearchResults | RhsMode::RecentMentions | RhsMode::SavedMessages
    )
}

/// Updates an existing post in an open list-style Right-Hand Sidebar view on `post_edited`.
/// Preserves existing post metadata when the WebSocket payload omits it.
pub fn apply_post_edited_to_rhs_list(
    mode: RhsMode,
    results: &mut [SearchResultItem],
    edited_post: &Post,
) -> bool {
    if !is_list_rhs_mode(mode) {
        return false;
    }
    let mut updated = false;
    for item in results.iter_mut() {
        if item.post.id == edited_post.id {
            crate::mattermost::merge_edited_post(&mut item.post, edited_post);
            updated = true;
        }
    }
    updated
}

/// Removes a deleted post from an open list-style Right-Hand Sidebar view on `post_deleted`.
pub fn apply_post_deleted_to_rhs_list(
    mode: RhsMode,
    results: &mut Vec<SearchResultItem>,
    post_id: &str,
) -> bool {
    if !is_list_rhs_mode(mode) {
        return false;
    }
    let before = results.len();
    results.retain(|item| item.post.id != post_id);
    results.len() != before
}

/// Incoming `posted` events never auto-insert into open Recent Mentions, Saved Messages,
/// or Search Results lists (matching Mattermost Desktop).
pub fn apply_posted_to_rhs_list(
    _mode: RhsMode,
    _results: &mut Vec<SearchResultItem>,
    _post: &Post,
) -> bool {
    false
}

fn is_channel_wide_mention(key: &str) -> bool {
    matches!(
        key.trim().to_ascii_lowercase().as_str(),
        "@channel" | "@all" | "@here"
    )
}

/// Collects deduplicated mention patterns for Recent Mentions, explicitly
/// excluding `@channel`, `@all`, and `@here`.
pub fn recent_mentions_keys(user: &MattermostUser) -> Vec<crate::keywords::KeywordPattern> {
    let mut keys = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for kp in crate::keywords::build_mention_keys_for_channel(user, true) {
        let trimmed = kp.pattern.trim();
        if trimmed.is_empty() || is_channel_wide_mention(trimmed) {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            keys.push(crate::keywords::KeywordPattern::new(
                trimmed,
                kp.case_sensitive,
            ));
        }
    }
    keys
}

/// Builds the quoted OR search query for Recent Mentions (`"k1" "k2" ...`).
///
/// Returns `None` when the user has no eligible mention keys, allowing callers
/// to short-circuit without issuing an HTTP search request.
pub fn build_recent_mentions_query(user: &MattermostUser) -> Option<String> {
    let keys = recent_mentions_keys(user);
    if keys.is_empty() {
        return None;
    }
    let quoted: Vec<String> = keys
        .into_iter()
        .map(|kp| format!("\"{}\"", kp.pattern.replace('"', "\\\"")))
        .collect();
    Some(quoted.join(" "))
}

/// Returns highlight patterns for a Recent Mentions result card, preferring
/// server-reported `matches` and falling back to the user's mention keys.
pub fn mention_highlight_patterns(
    user: &MattermostUser,
    matches: &[String],
) -> Vec<crate::keywords::KeywordPattern> {
    let mut patterns = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for m in matches {
        let trimmed = m.trim();
        if !trimmed.is_empty()
            && !is_channel_wide_mention(trimmed)
            && seen.insert(trimmed.to_string())
        {
            patterns.push(crate::keywords::KeywordPattern::new(trimmed, false));
        }
    }
    if patterns.is_empty() {
        return recent_mentions_keys(user);
    }
    patterns
}

#[derive(Debug, Clone)]
pub struct SearchResultItem {
    pub post: Post,
    pub matches: Vec<String>,
}

pub struct SearchState {
    pub mode: RhsMode,
    pub dropdown_open: bool,
    pub input: Entity<InputState>,
    pub query: String,
    pub is_or_search: bool,
    pub include_deleted_channels: bool,
    pub is_loading: bool,
    pub error: Option<SharedString>,
    pub last_submitted_query: Option<String>,
    pub results: Vec<SearchResultItem>,
    pub has_searched: bool,
    pub page: usize,
    pub has_more: bool,
    pub request_seq: u64,
    pub scroller: ScrollHandle,
    pub recent_queries: Vec<String>,
}

impl SearchState {
    pub fn new(window: &mut Window, cx: &mut Context<LoginApp>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search messages (from:, in:, on:, before:, after:)")
        });
        Self {
            mode: RhsMode::Closed,
            dropdown_open: false,
            input,
            query: String::new(),
            is_or_search: false,
            include_deleted_channels: false,
            is_loading: false,
            error: None,
            last_submitted_query: None,
            results: Vec::new(),
            has_searched: false,
            page: 0,
            has_more: false,
            request_seq: 0,
            scroller: ScrollHandle::new(),
            recent_queries: Vec::new(),
        }
    }

    pub fn push_recent_query(&mut self, query: &str) {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_queries.retain(|q| q != trimmed);
        self.recent_queries.insert(0, trimmed.to_string());
        self.recent_queries.truncate(MAX_RECENT_QUERIES);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateModifier {
    On,
    Before,
    After,
}

impl DateModifier {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::On => "on:",
            Self::Before => "before:",
            Self::After => "after:",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchTokenKind {
    From { value: String, negated: bool },
    In { value: String, negated: bool },
    On { date: String, negated: bool },
    Before { date: String, negated: bool },
    After { date: String, negated: bool },
    Phrase { value: String, negated: bool },
    Hashtag { value: String, negated: bool },
    Term { value: String, negated: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchToken {
    pub raw: String,
    pub kind: SearchTokenKind,
}

impl SearchToken {
    pub fn is_filter(&self) -> bool {
        match &self.kind {
            SearchTokenKind::From { .. }
            | SearchTokenKind::In { .. }
            | SearchTokenKind::On { .. }
            | SearchTokenKind::Before { .. }
            | SearchTokenKind::After { .. } => true,
            SearchTokenKind::Phrase { negated, .. }
            | SearchTokenKind::Hashtag { negated, .. }
            | SearchTokenKind::Term { negated, .. } => *negated,
        }
    }

    pub fn chip_label(&self) -> String {
        self.raw.clone()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedSearchQuery {
    pub tokens: Vec<SearchToken>,
}

impl ParsedSearchQuery {
    pub fn filter_tokens(&self) -> Vec<(usize, &SearchToken)> {
        self.tokens
            .iter()
            .enumerate()
            .filter(|(_, token)| token.is_filter())
            .collect()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn positive_terms(&self) -> Vec<String> {
        self.tokens
            .iter()
            .filter_map(|token| match &token.kind {
                SearchTokenKind::Phrase {
                    value,
                    negated: false,
                } => Some(value.clone()),
                SearchTokenKind::Hashtag {
                    value,
                    negated: false,
                } => Some(format!("#{value}")),
                SearchTokenKind::Term {
                    value,
                    negated: false,
                } => Some(value.trim_end_matches('*').to_string()),
                _ => None,
            })
            .filter(|term| !term.is_empty())
            .collect()
    }
}

/// Tokenizes a Mattermost search query, respecting double-quoted phrases and `-` exclusions.
pub fn parse_search_query(raw: &str) -> ParsedSearchQuery {
    let mut raw_tokens = Vec::new();
    let mut chars = raw.char_indices().peekable();

    while let Some(&(start, ch)) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }

        let mut end = start;
        let mut in_quotes = false;
        while let Some(&(idx, c)) = chars.peek() {
            if c == '"' {
                in_quotes = !in_quotes;
                chars.next();
                end = idx + c.len_utf8();
                continue;
            }
            if c.is_whitespace() && !in_quotes {
                break;
            }
            chars.next();
            end = idx + c.len_utf8();
        }

        let slice = raw[start..end].trim();
        if !slice.is_empty() {
            raw_tokens.push(slice.to_string());
        }
    }

    let tokens = raw_tokens
        .into_iter()
        .filter_map(|token_raw| classify_token(&token_raw))
        .collect();

    ParsedSearchQuery { tokens }
}

fn classify_token(raw: &str) -> Option<SearchToken> {
    let (negated, body) = if let Some(rest) = raw.strip_prefix('-') {
        if rest.is_empty() {
            return None;
        }
        (true, rest)
    } else {
        (false, raw)
    };

    if let Some(quoted) = body.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let value = quoted.trim().to_string();
        if value.is_empty() {
            return None;
        }
        return Some(SearchToken {
            raw: raw.to_string(),
            kind: SearchTokenKind::Phrase { value, negated },
        });
    }

    if let Some((key, val)) = body.split_once(':') {
        let lower_key = key.to_ascii_lowercase();
        let trimmed_val = val.trim().trim_matches('"').to_string();
        match lower_key.as_str() {
            "from" => {
                let value = trimmed_val.trim_start_matches('@').to_string();
                if value.is_empty() {
                    return None;
                }
                return Some(SearchToken {
                    raw: raw.to_string(),
                    kind: SearchTokenKind::From { value, negated },
                });
            }
            "in" => {
                if trimmed_val.is_empty() {
                    return None;
                }
                return Some(SearchToken {
                    raw: raw.to_string(),
                    kind: SearchTokenKind::In {
                        value: trimmed_val,
                        negated,
                    },
                });
            }
            "on" => {
                if trimmed_val.is_empty() {
                    return None;
                }
                return Some(SearchToken {
                    raw: raw.to_string(),
                    kind: SearchTokenKind::On {
                        date: trimmed_val,
                        negated,
                    },
                });
            }
            "before" => {
                if trimmed_val.is_empty() {
                    return None;
                }
                return Some(SearchToken {
                    raw: raw.to_string(),
                    kind: SearchTokenKind::Before {
                        date: trimmed_val,
                        negated,
                    },
                });
            }
            "after" => {
                if trimmed_val.is_empty() {
                    return None;
                }
                return Some(SearchToken {
                    raw: raw.to_string(),
                    kind: SearchTokenKind::After {
                        date: trimmed_val,
                        negated,
                    },
                });
            }
            _ => {}
        }
    }

    if let Some(tag) = body.strip_prefix('#')
        && !tag.is_empty()
    {
        return Some(SearchToken {
            raw: raw.to_string(),
            kind: SearchTokenKind::Hashtag {
                value: tag.to_string(),
                negated,
            },
        });
    }

    Some(SearchToken {
        raw: raw.to_string(),
        kind: SearchTokenKind::Term {
            value: body.to_string(),
            negated,
        },
    })
}

pub fn remove_token_at(raw: &str, token_index: usize) -> String {
    let parsed = parse_search_query(raw);
    parsed
        .tokens
        .into_iter()
        .enumerate()
        .filter(|(idx, _)| *idx != token_index)
        .map(|(_, tok)| tok.raw)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn insert_modifier_prefix(raw: &str, prefix: &str) -> String {
    let trimmed_end = raw.trim_end();
    if trimmed_end.is_empty() {
        prefix.to_string()
    } else {
        format!("{trimmed_end} {prefix}")
    }
}

pub fn apply_autocomplete_suggestion(raw: &str, completed_token: &str) -> String {
    if raw.ends_with(char::is_whitespace) || raw.is_empty() {
        let trimmed = raw.trim_end();
        if trimmed.is_empty() {
            return format!("{completed_token} ");
        }
        return format!("{trimmed} {completed_token} ");
    }

    match raw.rfind(char::is_whitespace) {
        Some(ws_idx) => {
            let prefix = &raw[..=ws_idx];
            format!("{prefix}{completed_token} ")
        }
        None => format!("{completed_token} "),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutocompleteContext {
    From {
        prefix: String,
        negated: bool,
    },
    In {
        prefix: String,
        negated: bool,
    },
    Date {
        modifier: DateModifier,
        prefix: String,
        negated: bool,
    },
}

/// Detects if the trailing token in `raw` is an active filter modifier (`from:`, `in:`, `on:`, `before:`, `after:`).
pub fn detect_autocomplete_context(raw: &str) -> Option<AutocompleteContext> {
    if raw.is_empty() || raw.ends_with(char::is_whitespace) {
        return None;
    }

    let last = raw.split_whitespace().last()?;
    let (negated, body) = match last.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, last),
    };

    let (key, val) = body.split_once(':')?;
    match key.to_ascii_lowercase().as_str() {
        "from" => Some(AutocompleteContext::From {
            prefix: val.trim_start_matches('@').to_string(),
            negated,
        }),
        "in" => Some(AutocompleteContext::In {
            prefix: val.to_string(),
            negated,
        }),
        "on" => Some(AutocompleteContext::Date {
            modifier: DateModifier::On,
            prefix: val.to_string(),
            negated,
        }),
        "before" => Some(AutocompleteContext::Date {
            modifier: DateModifier::Before,
            prefix: val.to_string(),
            negated,
        }),
        "after" => Some(AutocompleteContext::Date {
            modifier: DateModifier::After,
            prefix: val.to_string(),
            negated,
        }),
        _ => None,
    }
}

pub fn date_presets(today: jiff::civil::Date) -> Vec<(&'static str, String)> {
    let yesterday = today
        .checked_sub(jiff::Span::new().days(1))
        .unwrap_or(today);
    let week_ago = today
        .checked_sub(jiff::Span::new().days(7))
        .unwrap_or(today);
    let month_ago = today
        .checked_sub(jiff::Span::new().days(30))
        .unwrap_or(today);
    let month_start = jiff::civil::date(today.year(), today.month(), 1);

    vec![
        ("Today", today.to_string()),
        ("Yesterday", yesterday.to_string()),
        ("7 days ago", week_ago.to_string()),
        ("30 days ago", month_ago.to_string()),
        ("Start of month", month_start.to_string()),
    ]
}

pub fn time_zone_offset_seconds(tz: &jiff::tz::TimeZone) -> i32 {
    jiff::Timestamp::now()
        .to_zoned_datetime(tz.clone())
        .offset()
        .seconds()
}

pub fn format_search_result_timestamp(
    create_at_ms: i64,
    tz: &jiff::tz::TimeZone,
    today: jiff::civil::Date,
    military_time: bool,
) -> String {
    let time_str = format_post_time(create_at_ms, tz, military_time);
    let date_str = post_local_date(create_at_ms, tz)
        .map(|d| format_date_separator(d, today))
        .unwrap_or_default();
    if date_str.is_empty() {
        time_str
    } else {
        format!("{date_str} · {time_str}")
    }
}

fn post_local_date(create_at_ms: i64, tz: &jiff::tz::TimeZone) -> Option<jiff::civil::Date> {
    let ts = jiff::Timestamp::from_millisecond(create_at_ms).ok()?;
    Some(ts.to_zoned_datetime(tz.clone()).date())
}

#[cfg_attr(not(test), allow(dead_code))]
fn parse_civil_date(raw: &str) -> Option<jiff::civil::Date> {
    raw.trim().parse::<jiff::civil::Date>().ok()
}

#[cfg_attr(not(test), allow(dead_code))]
fn matches_term(haystack_lower: &str, term: &str) -> bool {
    let needle = term.to_lowercase();
    if let Some(prefix) = needle.strip_suffix('*') {
        if prefix.is_empty() {
            return true;
        }
        haystack_lower
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .any(|word| word.starts_with(prefix))
    } else {
        haystack_lower.contains(&needle)
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn matches_hashtag(haystack_lower: &str, tag: &str) -> bool {
    let needle = format!("#{}", tag.to_lowercase());
    haystack_lower.split_whitespace().any(|word| {
        word.trim_matches(|c: char| !c.is_alphanumeric() && c != '#' && c != '_' && c != '-')
            == needle
    })
}

/// Evaluates a `Post` against a `ParsedSearchQuery` using Mattermost's search filter rules.
/// Strict modifiers (`from:`, `in:`, `on:`, `before:`, `after:`) and `-` exclusions always constrain
/// the result; `is_or_search` controls whether positive text/phrase/hashtag terms use OR vs AND.
#[cfg_attr(not(test), allow(dead_code))]
pub fn matches_parsed_query(
    post: &Post,
    parsed: &ParsedSearchQuery,
    users_by_id: &HashMap<String, MattermostUser>,
    channels_by_id: &HashMap<String, Channel>,
    current_user_id: &str,
    tz: &jiff::tz::TimeZone,
    is_or_search: bool,
) -> bool {
    if post.delete_at > 0 {
        return false;
    }

    let message_lower = post.message.to_lowercase();
    let author = users_by_id.get(&post.user_id);
    let channel = channels_by_id.get(&post.channel_id);
    let post_date = post_local_date(post.create_at, tz);

    let mut positive_text_checks = Vec::new();

    for token in &parsed.tokens {
        match &token.kind {
            SearchTokenKind::From { value, negated } => {
                let target = value.to_lowercase();
                let matched = author.is_some_and(|u| {
                    u.username.eq_ignore_ascii_case(&target)
                        || u.id == *value
                        || u.display_name().to_lowercase() == target
                });
                if (*negated && matched) || (!*negated && !matched) {
                    return false;
                }
            }
            SearchTokenKind::In { value, negated } => {
                let target = value.trim_start_matches('@').to_lowercase();
                let matched = channel.is_some_and(|ch| {
                    if ch.name.eq_ignore_ascii_case(&target)
                        || ch.display_name.eq_ignore_ascii_case(&target)
                        || ch.id == *value
                    {
                        return true;
                    }
                    if ch.channel_type == "D"
                        && let Some(teammate_id) =
                            get_user_id_from_channel_name(current_user_id, &ch.name)
                        && let Some(teammate) = users_by_id.get(&teammate_id)
                    {
                        return teammate.username.eq_ignore_ascii_case(&target);
                    }
                    false
                });
                if (*negated && matched) || (!*negated && !matched) {
                    return false;
                }
            }
            SearchTokenKind::On { date, negated } => {
                let Some(target_date) = parse_civil_date(date) else {
                    return false;
                };
                let matched = post_date == Some(target_date);
                if (*negated && matched) || (!*negated && !matched) {
                    return false;
                }
            }
            SearchTokenKind::Before { date, negated } => {
                let Some(target_date) = parse_civil_date(date) else {
                    return false;
                };
                let matched = post_date.is_some_and(|d| d < target_date);
                if (*negated && matched) || (!*negated && !matched) {
                    return false;
                }
            }
            SearchTokenKind::After { date, negated } => {
                let Some(target_date) = parse_civil_date(date) else {
                    return false;
                };
                let matched = post_date.is_some_and(|d| d > target_date);
                if (*negated && matched) || (!*negated && !matched) {
                    return false;
                }
            }
            SearchTokenKind::Phrase { value, negated } => {
                let matched = message_lower.contains(&value.to_lowercase());
                if *negated {
                    if matched {
                        return false;
                    }
                } else {
                    positive_text_checks.push(matched);
                }
            }
            SearchTokenKind::Hashtag { value, negated } => {
                let matched = matches_hashtag(&message_lower, value);
                if *negated {
                    if matched {
                        return false;
                    }
                } else {
                    positive_text_checks.push(matched);
                }
            }
            SearchTokenKind::Term { value, negated } => {
                let matched = matches_term(&message_lower, value);
                if *negated {
                    if matched {
                        return false;
                    }
                } else {
                    positive_text_checks.push(matched);
                }
            }
        }
    }

    if positive_text_checks.is_empty() {
        return true;
    }
    if is_or_search {
        positive_text_checks.into_iter().any(|m| m)
    } else {
        positive_text_checks.into_iter().all(|m| m)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelCardLabel {
    pub channel_name: String,
    pub team_name: Option<String>,
    pub is_private: bool,
}

pub fn resolve_channel_card_label(
    channel: Option<&Channel>,
    teams: &[crate::mattermost::Team],
    current_user_id: &str,
    users_by_id: &HashMap<String, MattermostUser>,
) -> ChannelCardLabel {
    let Some(ch) = channel else {
        return ChannelCardLabel {
            channel_name: "Channel".to_string(),
            team_name: None,
            is_private: false,
        };
    };

    match ch.channel_type.as_str() {
        "D" => {
            let channel_name = get_user_id_from_channel_name(current_user_id, &ch.name)
                .and_then(|teammate_id| users_by_id.get(&teammate_id))
                .map(|user| format!("@{}", user.username))
                .unwrap_or_else(|| "Direct Message".to_string());
            ChannelCardLabel {
                channel_name,
                team_name: None,
                is_private: false,
            }
        }
        "G" => ChannelCardLabel {
            channel_name: if ch.display_name.is_empty() {
                "Group Message".to_string()
            } else {
                ch.display_name.clone()
            },
            team_name: None,
            is_private: false,
        },
        channel_type => {
            let team_name = teams
                .iter()
                .find(|t| t.id == ch.team_id)
                .map(|t| t.label().to_string())
                .filter(|s| !s.is_empty());
            ChannelCardLabel {
                channel_name: if ch.display_name.is_empty() {
                    ch.name.clone()
                } else {
                    ch.display_name.clone()
                },
                team_name,
                is_private: channel_type == "P",
            }
        }
    }
}

pub(crate) fn channel_label_for_post(
    app: &LoginApp,
    session: &LoginSuccess,
    channel_id: &str,
) -> ChannelCardLabel {
    let ch = app.resolve_channel(channel_id);
    let empty_users = std::collections::HashMap::new();
    let users = app
        .active_cache()
        .map(|c| &c.users_by_id)
        .unwrap_or(&empty_users);
    resolve_channel_card_label(ch, &app.teams, &session.user.id, users)
}

fn channel_autocomplete_candidates(
    app: &LoginApp,
    session: &LoginSuccess,
    prefix: &str,
) -> Vec<(String, String, String)> {
    let Some(data) = app.sidebar_data.as_ref() else {
        return Vec::new();
    };
    let needle = prefix.trim_start_matches('@').to_lowercase();
    let mut out = Vec::new();

    for ch in &data.channels {
        if ch.delete_at > 0 && !app.search.include_deleted_channels {
            continue;
        }
        let (display, slug, badge) = match ch.channel_type.as_str() {
            "D" => {
                let Some(teammate_id) = get_user_id_from_channel_name(&session.user.id, &ch.name)
                else {
                    continue;
                };
                let Some(user) = app
                    .active_cache()
                    .and_then(|c| c.users_by_id.get(&teammate_id))
                else {
                    continue;
                };
                (
                    user.display_name(),
                    format!("@{}", user.username),
                    "DM".to_string(),
                )
            }
            "P" => (
                ch.display_name.clone(),
                ch.name.clone(),
                "Private".to_string(),
            ),
            "G" => (ch.display_name.clone(), ch.name.clone(), "GM".to_string()),
            _ => (
                ch.display_name.clone(),
                ch.name.clone(),
                "Public".to_string(),
            ),
        };

        if !needle.is_empty()
            && !display.to_lowercase().contains(&needle)
            && !slug.to_lowercase().contains(&needle)
        {
            continue;
        }
        out.push((display, slug, badge));
        if out.len() >= 6 {
            break;
        }
    }

    out
}

fn user_autocomplete_candidates(app: &LoginApp, prefix: &str) -> Vec<(String, String)> {
    let needle = prefix.to_lowercase();
    let empty_users = std::collections::HashMap::new();
    let users_by_id = app
        .active_cache()
        .map(|c| &c.users_by_id)
        .unwrap_or(&empty_users);
    let mut users: Vec<&MattermostUser> = users_by_id
        .values()
        .filter(|u| !u.username.is_empty())
        .filter(|u| {
            needle.is_empty()
                || u.username.to_lowercase().contains(&needle)
                || u.display_name().to_lowercase().contains(&needle)
        })
        .collect();
    users.sort_by(|a, b| a.username.cmp(&b.username));
    users
        .into_iter()
        .take(6)
        .map(|u| (u.display_name(), u.username.clone()))
        .collect()
}

fn render_autocomplete_dropdown(
    app: &LoginApp,
    session: &LoginSuccess,
    ctx: AutocompleteContext,
    cx: &mut Context<LoginApp>,
) -> Option<AnyElement> {
    let items: Vec<AnyElement> = match ctx {
        AutocompleteContext::From { prefix, negated } => {
            let candidates = user_autocomplete_candidates(app, &prefix);
            if candidates.is_empty() {
                return None;
            }
            candidates
                .into_iter()
                .enumerate()
                .map(|(idx, (display, username))| {
                    let prefix_str = if negated { "-from:" } else { "from:" };
                    let completed = format!("{prefix_str}{username}");
                    div()
                        .id(("search-ac-from", idx))
                        .h_flex()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .rounded(rem(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_search_autocomplete(&completed, window, cx);
                        }))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(icon(
                                    AssetIconName::User,
                                    13.,
                                    cx.theme().muted_foreground,
                                    cx,
                                ))
                                .child(
                                    Label::new(display)
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground),
                                ),
                        )
                        .child(
                            Label::new(format!("@{username}"))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .into_any_element()
                })
                .collect()
        }
        AutocompleteContext::In { prefix, negated } => {
            let candidates = channel_autocomplete_candidates(app, session, &prefix);
            if candidates.is_empty() {
                return None;
            }
            candidates
                .into_iter()
                .enumerate()
                .map(|(idx, (display, slug, badge))| {
                    let prefix_str = if negated { "-in:" } else { "in:" };
                    let completed = format!("{prefix_str}{slug}");
                    div()
                        .id(("search-ac-in", idx))
                        .h_flex()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .rounded(rem(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_search_autocomplete(&completed, window, cx);
                        }))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(icon(
                                    if badge == "Private" {
                                        AssetIconName::Lock
                                    } else {
                                        AssetIconName::Globe
                                    },
                                    13.,
                                    cx.theme().muted_foreground,
                                    cx,
                                ))
                                .child(
                                    Label::new(display)
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground),
                                ),
                        )
                        .child(
                            Label::new(slug)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .into_any_element()
                })
                .collect()
        }
        AutocompleteContext::Date {
            modifier,
            prefix,
            negated,
        } => {
            let today = jiff::Timestamp::now()
                .to_zoned_datetime(app.display_settings().timezone)
                .date();
            let presets: Vec<_> = date_presets(today)
                .into_iter()
                .filter(|(label, date)| {
                    prefix.is_empty()
                        || date.starts_with(&prefix)
                        || label.to_lowercase().contains(&prefix.to_lowercase())
                })
                .collect();
            if presets.is_empty() {
                return None;
            }
            presets
                .into_iter()
                .enumerate()
                .map(|(idx, (label, date))| {
                    let neg = if negated { "-" } else { "" };
                    let completed = format!("{neg}{}{date}", modifier.prefix());
                    div()
                        .id(("search-ac-date", idx))
                        .h_flex()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .rounded(rem(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_search_autocomplete(&completed, window, cx);
                        }))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .child(icon(
                                    AssetIconName::Clock,
                                    13.,
                                    cx.theme().muted_foreground,
                                    cx,
                                ))
                                .child(
                                    Label::new(label)
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground),
                                ),
                        )
                        .child(
                            Label::new(date)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .into_any_element()
                })
                .collect()
        }
    };

    Some(
        div()
            .v_flex()
            .w_full()
            .p_1()
            .gap_0p5()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .shadow_md()
            .children(items)
            .into_any_element(),
    )
}

fn render_search_help(app: &LoginApp, cx: &mut Context<LoginApp>) -> impl IntoElement {
    let hints = [
        ("from:@username", "Messages from a specific person"),
        ("in:channel-name", "Messages in a channel or DM"),
        ("on:YYYY-MM-DD", "Messages on an exact date"),
        ("before:YYYY-MM-DD", "Messages before a date"),
        ("after:YYYY-MM-DD", "Messages after a date"),
        ("-term / -from:user", "Exclude words, users, or channels"),
        ("\"exact phrase\"", "Match an exact phrase"),
        ("deploy*", "Wildcard prefix match"),
    ];

    div()
        .v_flex()
        .w_full()
        .p_4()
        .gap_4()
        .when(!app.search.recent_queries.is_empty(), |this| {
            this.child(
                div()
                    .v_flex()
                    .gap_2()
                    .child(
                        Label::new("Recent Searches")
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .children(
                        app.search
                            .recent_queries
                            .iter()
                            .enumerate()
                            .map(|(idx, query)| {
                                let q = query.clone();
                                div()
                                    .id(("recent-search", idx))
                                    .h_flex()
                                    .w_full()
                                    .px_2p5()
                                    .py_1p5()
                                    .items_center()
                                    .gap_2()
                                    .rounded(rem(6.))
                                    .cursor_pointer()
                                    .bg(cx.theme().secondary)
                                    .hover(|s| s.bg(cx.theme().secondary_hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.set_search_query_and_run(q.clone(), window, cx);
                                    }))
                                    .child(icon(
                                        AssetIconName::Clock,
                                        12.,
                                        cx.theme().muted_foreground,
                                        cx,
                                    ))
                                    .child(
                                        Label::new(query.clone())
                                            .text_xs()
                                            .text_color(cx.theme().foreground),
                                    )
                            }),
                    ),
            )
        })
        .child(
            div()
                .v_flex()
                .p_3()
                .gap_2()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .child(
                    Label::new("Search Modifiers")
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .children(hints.into_iter().map(|(syntax, desc)| {
                    div()
                        .h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded(rem(4.))
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().border)
                                .child(
                                    Label::new(syntax)
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground),
                                ),
                        )
                        .child(
                            Label::new(desc)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                })),
        )
}

fn render_search_result_card(
    app: &LoginApp,
    session: &LoginSuccess,
    item: &SearchResultItem,
    idx: usize,
    tz: &jiff::tz::TimeZone,
    today: jiff::civil::Date,
    name_format: &str,
    military_time: bool,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let post = &item.post;
    let author_avatar = app.avatar_image(&post.user_id);
    let empty_users = std::collections::HashMap::new();
    let users = app
        .active_cache()
        .map(|c| &c.users_by_id)
        .unwrap_or(&empty_users);
    let (author_name, author_initials, _) = resolve_post_author(post, users, name_format);
    let author_username = users.get(&post.user_id).map(|u| format!("@{}", u.username));
    let ChannelCardLabel {
        channel_name,
        team_name,
        is_private,
    } = channel_label_for_post(app, session, &post.channel_id);
    let formatted_timestamp =
        format_search_result_timestamp(post.create_at, tz, today, military_time);
    let file_count = post
        .metadata
        .as_ref()
        .map(|m| m.files.len())
        .unwrap_or(post.file_ids.len());
    let is_reply = !post.root_id.is_empty();
    let jump_post = post.clone();
    let jump_post_btn = post.clone();
    let reply_post_btn = post.clone();

    let is_saved = crate::mattermost::is_post_saved(&app.preferences, &post.id);
    let save_post_id = post.id.clone();

    let message_preview = if post.message.trim().is_empty() && file_count > 0 {
        format!("[{file_count} attached file(s)]")
    } else {
        post.message.clone()
    };
    let highlight_patterns = if app.search.mode == RhsMode::RecentMentions {
        mention_highlight_patterns(&session.user, &item.matches)
    } else if app.search.mode == RhsMode::SavedMessages {
        Vec::new()
    } else {
        item.matches
            .iter()
            .filter(|m| !m.trim().is_empty())
            .map(|m| crate::keywords::KeywordPattern::new(m.trim(), false))
            .collect()
    };
    let highlight_ranges =
        crate::keywords::find_highlight_ranges(&message_preview, &highlight_patterns);

    div()
        .id(("search-result-card", idx))
        .v_flex()
        .w_full()
        .p_3()
        .gap_2()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .hover(|s| s.bg(cx.theme().secondary))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.jump_to_search_result(jump_post.clone(), Some(window), cx);
        }))
        .child(
            div()
                .h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_1()
                                .px_1p5()
                                .py_0p5()
                                .rounded(rem(4.))
                                .bg(cx.theme().secondary)
                                .child(icon(
                                    if is_private {
                                        AssetIconName::Lock
                                    } else {
                                        AssetIconName::Globe
                                    },
                                    11.,
                                    cx.theme().muted_foreground,
                                    cx,
                                ))
                                .child(
                                    Label::new(channel_name)
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground),
                                ),
                        )
                        .when_some(team_name, |this, team| {
                            this.child(
                                Label::new(team)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        }),
                )
                .child(
                    Label::new(formatted_timestamp)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .child(
            div()
                .h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .size(rem(22.))
                                .rounded_full()
                                .bg(cx.theme().primary)
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(match author_avatar {
                                    Some(image) => render_avatar_image(image),
                                    None => Label::new(author_initials)
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().primary_foreground)
                                        .into_any_element(),
                                }),
                        )
                        .child(
                            Label::new(author_name)
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        )
                        .when_some(author_username, |this, uname| {
                            this.child(
                                Label::new(uname)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        }),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            div()
                                .id(("rhs-save-post-btn", idx))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(rem(24.))
                                .rounded(rem(4.))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(if is_saved {
                                        "Remove from Saved"
                                    } else {
                                        "Save Message"
                                    })
                                    .build(window, cx)
                                })
                                .child(crate::icons::icon_filled(
                                    AssetIconName::Bookmark,
                                    13.,
                                    if is_saved {
                                        rgb(crate::sidebar::GOLD_STAR).into()
                                    } else {
                                        cx.theme().muted_foreground
                                    },
                                    is_saved,
                                    cx,
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_save_post(save_post_id.clone(), cx);
                                })),
                        )
                        .child(
                            Button::new(("search-reply-btn", idx))
                                .xsmall()
                                .label("Reply")
                                .tooltip("Reply")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.reply_to_search_result(
                                        reply_post_btn.clone(),
                                        Some(window),
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new(("search-jump-btn", idx))
                                .xsmall()
                                .label("Jump")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.jump_to_search_result(
                                        jump_post_btn.clone(),
                                        Some(window),
                                        cx,
                                    );
                                })),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .text_xs()
                .text_color(cx.theme().foreground)
                .child(if highlight_ranges.is_empty() {
                    message_preview.into_any_element()
                } else {
                    let highlight_style = HighlightStyle {
                        background_color: Some(cx.theme().warning.opacity(0.28)),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    };
                    StyledText::new(message_preview)
                        .with_highlights(
                            highlight_ranges
                                .into_iter()
                                .map(move |range| (range, highlight_style)),
                        )
                        .into_any_element()
                }),
        )
        .when(
            is_reply || file_count > 0 || !item.matches.is_empty(),
            |this| {
                this.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .when(is_reply, |this| {
                            this.child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_1()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(rem(4.))
                                    .bg(cx.theme().secondary)
                                    .child(icon(
                                        AssetIconName::CornerDownRight,
                                        10.,
                                        cx.theme().muted_foreground,
                                        cx,
                                    ))
                                    .child(
                                        Label::new("Reply")
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                        })
                        .when(file_count > 0, |this| {
                            this.child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_1()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(rem(4.))
                                    .bg(cx.theme().secondary)
                                    .child(icon(
                                        AssetIconName::FileText,
                                        10.,
                                        cx.theme().muted_foreground,
                                        cx,
                                    ))
                                    .child(
                                        Label::new(format!("{file_count} file(s)"))
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                        }),
                )
            },
        )
        .into_any_element()
}

fn render_top_nav_rhs_toggle_button(
    id: &'static str,
    icon_name: AssetIconName,
    tooltip_text: &'static str,
    active: bool,
    on_click: impl Fn(&mut LoginApp, &gpui::ClickEvent, &mut Window, &mut Context<LoginApp>) + 'static,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(rem(26.))
        .rounded(rem(6.))
        .cursor_pointer()
        .when(active, |s| s.bg(cx.theme().accent))
        .hover(|s| s.bg(cx.theme().secondary_hover))
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(tooltip_text).build(window, cx)
        })
        .child(icon(
            icon_name,
            15.,
            if active {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            },
            cx,
        ))
        .on_click(cx.listener(on_click))
}

pub fn render_top_nav_bar(
    app: &LoginApp,
    session: &LoginSuccess,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let team_name = app
        .active_team_id
        .as_deref()
        .and_then(|id| app.teams.iter().find(|t| t.id == id))
        .map(|t| {
            if t.display_name.is_empty() {
                t.name.clone()
            } else {
                t.display_name.clone()
            }
        })
        .unwrap_or_else(|| "Mattermost".to_string());

    div()
        .h_flex()
        .w_full()
        .h(rem(44.))
        .px_3()
        .items_center()
        .justify_between()
        .gap_3()
        .flex_shrink_0()
        .bg(cx.theme().secondary)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .h_flex()
                .w(rem(220.))
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1p5()
                        .px_2()
                        .py_1()
                        .rounded(rem(6.))
                        .bg(cx.theme().background)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(icon(
                            AssetIconName::MessageSquare,
                            13.,
                            cx.theme().foreground,
                            cx,
                        ))
                        .child(
                            Label::new(team_name)
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        ),
                ),
        )
        .child(
            div()
                .id("topnav-search-box")
                .h_flex()
                .w(rem(480.))
                .max_w(rem(540.))
                .items_center()
                .gap_1p5()
                .px_2()
                .py_0p5()
                .rounded(rem(8.))
                .bg(cx.theme().background)
                .border_1()
                .border_color(if app.search.dropdown_open {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.open_search(Some(window), cx);
                    }),
                )
                .child(icon(
                    AssetIconName::Search,
                    14.,
                    cx.theme().muted_foreground,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&app.search.input).small().appearance(false)),
                )
                .when(!app.search.query.is_empty(), |this| {
                    this.child(
                        div()
                            .id("topnav-clear-search-btn")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(rem(22.))
                            .rounded(rem(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().secondary_hover))
                            .child(icon(AssetIconName::X, 12., cx.theme().muted_foreground, cx))
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.clear_search(window, cx);
                            })),
                    )
                })
                .child(
                    div()
                        .id("topnav-search-or-toggle")
                        .px_1p5()
                        .py_0p5()
                        .rounded(rem(4.))
                        .border_1()
                        .border_color(if app.search.is_or_search {
                            cx.theme().primary
                        } else {
                            cx.theme().border
                        })
                        .bg(if app.search.is_or_search {
                            cx.theme().primary
                        } else {
                            cx.theme().secondary
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.search.is_or_search = !this.search.is_or_search;
                            if this.search.has_searched && !this.search.query.trim().is_empty() {
                                this.submit_search(0, Some(window), cx);
                            } else {
                                cx.notify();
                            }
                        }))
                        .child(
                            Label::new(if app.search.is_or_search { "OR" } else { "AND" })
                                .text_xs()
                                .font_semibold()
                                .text_color(if app.search.is_or_search {
                                    cx.theme().primary_foreground
                                } else {
                                    cx.theme().muted_foreground
                                }),
                        ),
                ),
        )
        .child(
            div()
                .h_flex()
                .min_w(rem(220.))
                .items_center()
                .justify_end()
                .gap_2()
                .child({
                    let mentions_active = app.search.mode == RhsMode::RecentMentions;
                    let tooltip_text = if cfg!(target_os = "macos") {
                        "Recent mentions (⌘+Shift+M)"
                    } else {
                        "Recent mentions (Ctrl+Shift+M)"
                    };
                    render_top_nav_rhs_toggle_button(
                        "topnav-recent-mentions-btn",
                        AssetIconName::AtSign,
                        tooltip_text,
                        mentions_active,
                        |this, _, window, cx| {
                            this.toggle_recent_mentions(Some(window), cx);
                        },
                        cx,
                    )
                })
                .child(render_top_nav_rhs_toggle_button(
                    "topnav-saved-messages-btn",
                    AssetIconName::Bookmark,
                    "Saved messages",
                    app.search.mode == RhsMode::SavedMessages,
                    |this, _, window, cx| {
                        this.toggle_saved_messages(Some(window), cx);
                    },
                    cx,
                ))
                .child(
                    div()
                        .id("topnav-user-settings-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(rem(26.))
                        .rounded(rem(6.))
                        .cursor_pointer()
                        .when(app.user_settings_modal.is_some(), |s| {
                            s.bg(cx.theme().accent)
                        })
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .child(icon(
                            AssetIconName::Settings,
                            15.,
                            if app.user_settings_modal.is_some() {
                                cx.theme().primary
                            } else {
                                cx.theme().muted_foreground
                            },
                            cx,
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_user_settings(cx);
                        })),
                )
                .child(crate::account::render_account_menu_trigger(
                    app, session, cx,
                )),
        )
}

pub fn render_search_popover(
    app: &LoginApp,
    session: &LoginSuccess,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let parsed = parse_search_query(&app.search.query);
    let active_filters = parsed.filter_tokens();
    let autocomplete = detect_autocomplete_context(&app.search.query);

    let quick_modifiers = [
        ("from:", "from:"),
        ("in:", "in:"),
        ("on:", "on:"),
        ("before:", "before:"),
        ("after:", "after:"),
        ("-exclude", "-"),
        ("\"phrase\"", "\""),
    ];

    div()
        .id("search-popover-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_search_dropdown(cx);
            }),
        )
        .child(
            div()
                .v_flex()
                .w_full()
                .items_center()
                .pt(TITLE_BAR_HEIGHT)
                .child(div().h(rem(42.)).flex_shrink_0())
                .child(
                    div()
                        .id("search-popover-card")
                        .v_flex()
                        .w(rem(520.))
                        .max_h(rem(460.))
                        .p_3()
                        .gap_2p5()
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
                                .justify_between()
                                .gap_2()
                                .child(div().h_flex().flex_wrap().items_center().gap_1().children(
                                    quick_modifiers.into_iter().enumerate().map(
                                        |(idx, (label, prefix))| {
                                            div()
                                                .id(("popover-mod-chip", idx))
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(rem(4.))
                                                .bg(cx.theme().secondary)
                                                .border_1()
                                                .border_color(cx.theme().border)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.insert_search_modifier(
                                                            prefix, window, cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    Label::new(label)
                                                        .text_xs()
                                                        .text_color(cx.theme().foreground),
                                                )
                                        },
                                    ),
                                ))
                                .child(
                                    Button::new("popover-submit-search-btn")
                                        .primary()
                                        .xsmall()
                                        .label("Search")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.submit_search(0, Some(window), cx);
                                        })),
                                ),
                        )
                        .when(!active_filters.is_empty(), |this| {
                            this.child(div().h_flex().flex_wrap().items_center().gap_1().children(
                                active_filters.into_iter().map(|(tok_idx, tok)| {
                                    div()
                                        .id(("popover-active-filter", tok_idx))
                                        .h_flex()
                                        .items_center()
                                        .gap_1()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(rem(12.))
                                        .bg(cx.theme().primary)
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.remove_search_filter(tok_idx, window, cx);
                                        }))
                                        .child(
                                            Label::new(tok.chip_label())
                                                .text_xs()
                                                .text_color(cx.theme().primary_foreground),
                                        )
                                        .child(icon(
                                            AssetIconName::X,
                                            10.,
                                            cx.theme().primary_foreground,
                                            cx,
                                        ))
                                }),
                            ))
                        })
                        .map(|this| {
                            if let Some(dropdown) = autocomplete
                                .and_then(|ctx| render_autocomplete_dropdown(app, session, ctx, cx))
                            {
                                this.child(dropdown)
                            } else {
                                this.child(render_search_help(app, cx))
                            }
                        }),
                ),
        )
}

pub fn render_search_panel(
    app: &LoginApp,
    session: &LoginSuccess,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let parsed = parse_search_query(&app.search.query);
    let active_filters = parsed.filter_tokens();
    let display = app.display_settings();
    let tz = &display.timezone;
    let today = jiff::Timestamp::now().to_zoned_datetime(tz.clone()).date();
    let name_format = display.teammate_name_display.as_str();
    let military_time = display.use_military_time;

    let is_recent_mentions = app.search.mode == RhsMode::RecentMentions;
    let is_saved_messages = app.search.mode == RhsMode::SavedMessages;
    let is_search_results = app.search.mode == RhsMode::SearchResults;
    let header_icon = if is_recent_mentions {
        AssetIconName::AtSign
    } else if is_saved_messages {
        AssetIconName::Bookmark
    } else {
        AssetIconName::Search
    };
    let header_title = if is_recent_mentions {
        "Recent Mentions"
    } else if is_saved_messages {
        "Saved messages"
    } else {
        "Search Results"
    };

    div()
        .v_flex()
        .w(rem(390.))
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
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .child(icon(
                            header_icon,
                            15.,
                            cx.theme().foreground,
                            cx,
                        ))
                        .child(
                            Label::new(header_title)
                                .text_base()
                                .font_semibold()
                                .text_color(cx.theme().foreground),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1p5()
                        .when(is_search_results, |this| {
                            this.child(
                                Button::new("rhs-edit-search-btn")
                                    .xsmall()
                                    .label("Edit")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_search(Some(window), cx);
                                    })),
                            )
                        })
                        .child({
                            let at_limit = app.server_runtime.is_view_limit_reached();
                            let icon_color = if at_limit {
                                cx.theme().muted_foreground.opacity(0.45)
                            } else {
                                cx.theme().muted_foreground
                            };
                            Button::new("popout-rhs-btn")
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
                                    this.pop_out_active_rhs(window, cx);
                                }))
                        })
                        .child(
                            div()
                                .id("close-search-btn")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(rem(28.))
                                .rounded(rem(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                .child(icon(
                                    AssetIconName::X,
                                    15.,
                                    cx.theme().muted_foreground,
                                    cx,
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_rhs(cx);
                                })),
                        ),
                ),
        )
        .when(
            is_search_results
                && (app.search.last_submitted_query.is_some() || !active_filters.is_empty()),
            |this| {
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
                        .when_some(app.search.last_submitted_query.as_ref(), |this, q| {
                            this.child(
                                Label::new(format!("Query: {q}"))
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().foreground),
                            )
                        })
                        .when(!active_filters.is_empty(), |this| {
                            this.child(
                                div()
                                    .h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1()
                                    .children(active_filters.into_iter().map(
                                        |(tok_idx, tok)| {
                                            div()
                                                .id(("search-active-filter", tok_idx))
                                                .h_flex()
                                                .items_center()
                                                .gap_1()
                                                .px_2()
                                                .py_0p5()
                                                .rounded(rem(12.))
                                                .bg(cx.theme().primary)
                                                .cursor_pointer()
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.remove_search_filter(
                                                            tok_idx, window, cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    Label::new(tok.chip_label())
                                                        .text_xs()
                                                        .text_color(cx.theme().primary_foreground),
                                                )
                                                .child(icon(
                                                    AssetIconName::X,
                                                    10.,
                                                    cx.theme().primary_foreground,
                                                    cx,
                                                ))
                                        },
                                    )),
                            )
                        }),
                )
            },
        )
        .child(
            div()
                .id("search-results-scroll")
                .v_flex()
                .flex_1()
                .min_h_0()
                .track_scroll(&app.search.scroller)
                .overflow_y_scrollbar()
                .map(|this| {
                    if app.search.is_loading && app.search.results.is_empty() {
                        this.items_center()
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
                                Label::new(if is_saved_messages {
                                    "Loading saved messages..."
                                } else {
                                    "Searching messages..."
                                })
                                .text_sm()
                                .text_color(cx.theme().muted_foreground),
                            )
                    } else if let Some(err) = app.search.error.as_ref() {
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
                                    Button::new("retry-search-btn")
                                        .xsmall()
                                        .label("Retry")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if is_saved_messages {
                                                this.fetch_saved_messages(cx);
                                            } else if is_recent_mentions {
                                                this.fetch_recent_mentions(0, cx);
                                            } else {
                                                this.submit_search(0, Some(window), cx);
                                            }
                                        })),
                                ),
                        )
                    } else if is_search_results && !app.search.has_searched {
                        this.child(render_search_help(app, cx))
                    } else if app.search.results.is_empty() {
                        let (empty_icon, empty_title, empty_subtitle) = if is_recent_mentions {
                            (
                                AssetIconName::AtSign,
                                "No mentions yet",
                                "Messages where someone mentions you or includes your mention keywords are saved here.",
                            )
                        } else if is_saved_messages {
                            (
                                AssetIconName::Bookmark,
                                "No saved messages yet",
                                "To save something for later, click the bookmark icon on a message. Saved messages are only visible to you.",
                            )
                        } else {
                            (
                                AssetIconName::Search,
                                "No results found",
                                "Try different keywords or adjust your from:, in:, or date filters.",
                            )
                        };
                        this.items_center()
                            .justify_center()
                            .p_6()
                            .gap_2()
                            .child(icon(
                                empty_icon,
                                22.,
                                cx.theme().muted_foreground,
                                cx,
                            ))
                            .child(
                                Label::new(empty_title)
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground),
                            )
                            .child(
                                Label::new(empty_subtitle)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                    } else {
                        let count = app.search.results.len();
                        let count_label = if app.search.has_more {
                            format!("{count}+ results")
                        } else if count == 1 {
                            "1 result".to_string()
                        } else {
                            format!("{count} results")
                        };

                        this.p_3()
                            .gap_2()
                            .child(
                                div()
                                    .h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .px_1()
                                    .child(
                                        Label::new(count_label)
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .children(app.search.results.iter().enumerate().map(|(idx, item)| {
                                render_search_result_card(
                                    app,
                                    session,
                                    item,
                                    idx,
                                    tz,
                                    today,
                                    name_format,
                                    military_time,
                                    cx,
                                )
                            }))
                            .when(app.search.has_more, |this| {
                                let next_page = app.search.page + 1;
                                this.child(
                                    div().pt_1().pb_3().child(
                                        Button::new("load-more-search-btn")
                                            .small()
                                            .label(if app.search.is_loading {
                                                "Loading..."
                                            } else {
                                                "Load more results"
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if !this.search.is_loading {
                                                    if is_recent_mentions {
                                                        this.fetch_recent_mentions(next_page, cx);
                                                    } else {
                                                        this.submit_search(
                                                            next_page,
                                                            Some(window),
                                                            cx,
                                                        );
                                                    }
                                                }
                                            })),
                                    ),
                                )
                            })
                    }
                }),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{
        AutocompleteContext, DateModifier, SearchTokenKind, apply_autocomplete_suggestion,
        detect_autocomplete_context, insert_modifier_prefix, matches_parsed_query,
        parse_search_query, remove_token_at,
    };
    use crate::mattermost::{Channel, MattermostUser, Post};

    fn sample_user(id: &str, username: &str, first: &str, last: &str) -> MattermostUser {
        MattermostUser {
            id: id.into(),
            username: username.into(),
            first_name: first.into(),
            last_name: last.into(),
            ..Default::default()
        }
    }

    fn sample_channel(id: &str, name: &str, display_name: &str, channel_type: &str) -> Channel {
        Channel {
            id: id.into(),
            name: name.into(),
            display_name: display_name.into(),
            channel_type: channel_type.into(),
            ..Default::default()
        }
    }

    fn sample_post(
        id: &str,
        user_id: &str,
        channel_id: &str,
        create_at: i64,
        message: &str,
    ) -> Post {
        Post {
            id: id.into(),
            user_id: user_id.into(),
            channel_id: channel_id.into(),
            create_at,
            message: message.into(),
            ..Default::default()
        }
    }

    #[test]
    fn parse_search_query_handles_all_modifiers_phrases_and_exclusions() {
        let q = r#"from:@alice -in:off-topic on:2026-12-01 before:2026-12-31 after:2026-11-01 "deploy fix" -rollback #release warn*"#;
        let parsed = parse_search_query(q);
        assert_eq!(parsed.tokens.len(), 9);
        assert_eq!(
            parsed.tokens[0].kind,
            SearchTokenKind::From {
                value: "alice".into(),
                negated: false
            }
        );
        assert_eq!(
            parsed.tokens[1].kind,
            SearchTokenKind::In {
                value: "off-topic".into(),
                negated: true
            }
        );
        assert_eq!(
            parsed.tokens[2].kind,
            SearchTokenKind::On {
                date: "2026-12-01".into(),
                negated: false
            }
        );
        assert_eq!(
            parsed.tokens[3].kind,
            SearchTokenKind::Before {
                date: "2026-12-31".into(),
                negated: false
            }
        );
        assert_eq!(
            parsed.tokens[4].kind,
            SearchTokenKind::After {
                date: "2026-11-01".into(),
                negated: false
            }
        );
        assert_eq!(
            parsed.tokens[5].kind,
            SearchTokenKind::Phrase {
                value: "deploy fix".into(),
                negated: false
            }
        );
        assert_eq!(
            parsed.tokens[6].kind,
            SearchTokenKind::Term {
                value: "rollback".into(),
                negated: true
            }
        );
        assert_eq!(
            parsed.tokens[7].kind,
            SearchTokenKind::Hashtag {
                value: "release".into(),
                negated: false
            }
        );
        assert_eq!(
            parsed.tokens[8].kind,
            SearchTokenKind::Term {
                value: "warn*".into(),
                negated: false
            }
        );
        assert_eq!(
            parsed.positive_terms(),
            vec!["deploy fix", "#release", "warn"]
        );
    }

    #[test]
    fn query_manipulation_and_autocomplete_detection() {
        assert_eq!(
            detect_autocomplete_context("deploy from:ali"),
            Some(AutocompleteContext::From {
                prefix: "ali".into(),
                negated: false
            })
        );
        assert_eq!(
            detect_autocomplete_context("-in:town"),
            Some(AutocompleteContext::In {
                prefix: "town".into(),
                negated: true
            })
        );
        assert_eq!(
            detect_autocomplete_context("after:2026-12"),
            Some(AutocompleteContext::Date {
                modifier: DateModifier::After,
                prefix: "2026-12".into(),
                negated: false
            })
        );
        assert_eq!(detect_autocomplete_context("from:alice "), None);

        assert_eq!(
            apply_autocomplete_suggestion("deploy from:ali", "from:alice"),
            "deploy from:alice "
        );
        assert_eq!(insert_modifier_prefix("deploy", "in:"), "deploy in:");
        assert_eq!(
            remove_token_at("from:alice deploy in:town-square", 0),
            "deploy in:town-square"
        );
    }

    #[test]
    fn matches_parsed_query_enforces_from_in_dates_exclusions_and_or() {
        let tz = jiff::tz::TimeZone::UTC;
        let mut users = HashMap::new();
        users.insert("u1".into(), sample_user("u1", "alice", "Alice", "Smith"));
        users.insert("u2".into(), sample_user("u2", "bob", "Bob", "Jones"));

        let mut channels = HashMap::new();
        channels.insert(
            "c1".into(),
            sample_channel("c1", "town-square", "Town Square", "O"),
        );
        channels.insert("c2".into(), sample_channel("c2", "u1__u2", "", "D"));

        let dec_10 = jiff::civil::date(2026, 12, 10)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        let dec_15 = jiff::civil::date(2026, 12, 15)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();

        let p1 = sample_post("p1", "u1", "c1", dec_10, "Deploy fix for #release");
        let p2 = sample_post("p2", "u2", "c2", dec_15, "Rollback planned tomorrow");

        let q1 = parse_search_query("from:alice in:town-square on:2026-12-10 \"Deploy fix\"");
        assert!(matches_parsed_query(
            &p1, &q1, &users, &channels, "u2", &tz, false
        ));
        assert!(!matches_parsed_query(
            &p2, &q1, &users, &channels, "u2", &tz, false
        ));

        let q_dates = parse_search_query("after:2026-12-09 before:2026-12-12 -rollback");
        assert!(matches_parsed_query(
            &p1, &q_dates, &users, &channels, "u2", &tz, false
        ));
        assert!(!matches_parsed_query(
            &p2, &q_dates, &users, &channels, "u2", &tz, false
        ));

        let q_dm = parse_search_query("in:@alice");
        assert!(matches_parsed_query(
            &p2, &q_dm, &users, &channels, "u2", &tz, false
        ));

        let q_or = parse_search_query("missingword rollback");
        assert!(!matches_parsed_query(
            &p2, &q_or, &users, &channels, "u2", &tz, false
        ));
        assert!(matches_parsed_query(
            &p2, &q_or, &users, &channels, "u2", &tz, true
        ));
    }

    #[test]
    fn format_search_result_timestamp_respects_user_timezone_and_clock_mode() {
        let epoch_ms = jiff::civil::date(2026, 12, 16)
            .at(22, 30, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond();

        let ny_tz = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let tokyo_tz = jiff::tz::TimeZone::get("Asia/Tokyo").unwrap();

        assert_eq!(
            super::format_search_result_timestamp(
                epoch_ms,
                &ny_tz,
                jiff::civil::date(2026, 12, 16),
                false,
            ),
            "Today · 5:30 PM"
        );
        assert_eq!(
            super::format_search_result_timestamp(
                epoch_ms,
                &tokyo_tz,
                jiff::civil::date(2026, 12, 17),
                true,
            ),
            "Today · 07:30"
        );
        assert_eq!(
            super::format_search_result_timestamp(
                epoch_ms,
                &tokyo_tz,
                jiff::civil::date(2026, 12, 16),
                false,
            ),
            "Thursday, Dec 17 · 7:30 AM"
        );

        assert_eq!(super::time_zone_offset_seconds(&ny_tz), -18_000);
        assert_eq!(super::time_zone_offset_seconds(&tokyo_tz), 32_400);
    }

    #[test]
    fn rhs_state_machine_enforces_mutual_exclusion_and_switch_persistence() {
        use super::{RhsAction, RhsMode, RhsTransition, transition_rhs};

        // Closed -> ToggleRecentMentions opens RecentMentions, clears search bar, triggers fetch
        assert_eq!(
            transition_rhs(RhsMode::Closed, RhsAction::ToggleRecentMentions),
            RhsTransition {
                next_mode: RhsMode::RecentMentions,
                clear_thread: true,
                clear_search_query: true,
                should_fetch: true,
            }
        );

        // RecentMentions -> ToggleRecentMentions closes RHS
        assert_eq!(
            transition_rhs(RhsMode::RecentMentions, RhsAction::ToggleRecentMentions),
            RhsTransition {
                next_mode: RhsMode::Closed,
                clear_thread: true,
                clear_search_query: false,
                should_fetch: false,
            }
        );

        // Thread -> ToggleRecentMentions switches to RecentMentions and clears open thread
        assert_eq!(
            transition_rhs(RhsMode::Thread, RhsAction::ToggleRecentMentions),
            RhsTransition {
                next_mode: RhsMode::RecentMentions,
                clear_thread: true,
                clear_search_query: true,
                should_fetch: true,
            }
        );

        // SearchResults -> ToggleSavedMessages switches directly to SavedMessages
        assert_eq!(
            transition_rhs(RhsMode::SearchResults, RhsAction::ToggleSavedMessages),
            RhsTransition {
                next_mode: RhsMode::SavedMessages,
                clear_thread: true,
                clear_search_query: true,
                should_fetch: true,
            }
        );

        // SavedMessages -> ToggleSavedMessages closes RHS
        assert_eq!(
            transition_rhs(RhsMode::SavedMessages, RhsAction::ToggleSavedMessages),
            RhsTransition {
                next_mode: RhsMode::Closed,
                clear_thread: true,
                clear_search_query: false,
                should_fetch: false,
            }
        );

        // OpenSearchResults from RecentMentions switches to SearchResults
        assert_eq!(
            transition_rhs(RhsMode::RecentMentions, RhsAction::OpenSearchResults),
            RhsTransition {
                next_mode: RhsMode::SearchResults,
                clear_thread: true,
                clear_search_query: false,
                should_fetch: true,
            }
        );

        // OpenThread switches to Thread without clearing thread
        assert_eq!(
            transition_rhs(RhsMode::RecentMentions, RhsAction::OpenThread),
            RhsTransition {
                next_mode: RhsMode::Thread,
                clear_thread: false,
                clear_search_query: false,
                should_fetch: true,
            }
        );

        // Close (Escape / X) closes any open mode and clears thread
        for mode in [
            RhsMode::Closed,
            RhsMode::SearchResults,
            RhsMode::RecentMentions,
            RhsMode::SavedMessages,
            RhsMode::Thread,
        ] {
            assert_eq!(
                transition_rhs(mode, RhsAction::Close),
                RhsTransition {
                    next_mode: RhsMode::Closed,
                    clear_thread: true,
                    clear_search_query: false,
                    should_fetch: false,
                }
            );
        }

        // Channel and team switches keep RecentMentions, SavedMessages, SearchResults open,
        // but close an open Thread.
        for action in [RhsAction::SwitchChannel, RhsAction::SwitchTeam] {
            for mode in [
                RhsMode::Closed,
                RhsMode::SearchResults,
                RhsMode::RecentMentions,
                RhsMode::SavedMessages,
            ] {
                assert_eq!(
                    transition_rhs(mode, action),
                    RhsTransition {
                        next_mode: mode,
                        clear_thread: false,
                        clear_search_query: false,
                        should_fetch: false,
                    }
                );
            }
            assert_eq!(
                transition_rhs(RhsMode::Thread, action),
                RhsTransition {
                    next_mode: RhsMode::Closed,
                    clear_thread: true,
                    clear_search_query: false,
                    should_fetch: false,
                }
            );
        }
    }

    #[test]
    fn recent_mentions_query_quotes_deduplicates_excludes_channel_mentions_and_short_circuits() {
        let mut user = sample_user("u1", "alice", "Alice", "Smith");
        user.notify_props.insert(
            "mention_keys".to_string(),
            "deploy, @alice, @channel, @all, @here, deploy, oncall alert".to_string(),
        );
        user.notify_props
            .insert("first_name".to_string(), "true".to_string());
        user.notify_props
            .insert("channel".to_string(), "true".to_string());

        let query = super::build_recent_mentions_query(&user)
            .expect("user with mention keys should produce a query");
        assert_eq!(query, "\"deploy\" \"@alice\" \"oncall alert\" \"Alice\"");

        // Disabling first_name omits "Alice"
        user.notify_props
            .insert("first_name".to_string(), "false".to_string());
        let without_first_name = super::build_recent_mentions_query(&user).unwrap();
        assert_eq!(without_first_name, "\"deploy\" \"@alice\" \"oncall alert\"");

        // User with only channel mentions and blank username short-circuits to None
        let mut empty_user = sample_user("u2", "", "Bob", "Jones");
        empty_user.notify_props.insert(
            "mention_keys".to_string(),
            "@channel, @ALL, @Here".to_string(),
        );
        empty_user
            .notify_props
            .insert("channel".to_string(), "true".to_string());
        assert_eq!(super::build_recent_mentions_query(&empty_user), None);

        // Highlight patterns use server matches or fallback to user mention keys
        let patterns = super::mention_highlight_patterns(&user, &["deploy".to_string()]);
        let ranges = crate::keywords::find_highlight_ranges("Please deploy now", &patterns);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&"Please deploy now"[ranges[0].clone()], "deploy");

        let fallback_patterns = super::mention_highlight_patterns(&user, &[]);
        let fallback_ranges =
            crate::keywords::find_highlight_ranges("Hey @alice check this", &fallback_patterns);
        assert_eq!(fallback_ranges.len(), 1);
        assert_eq!(
            &"Hey @alice check this"[fallback_ranges[0].clone()],
            "@alice"
        );
    }

    #[test]
    fn resolve_channel_card_label_displays_channel_and_team_for_non_dm_gm() {
        use super::{ChannelCardLabel, resolve_channel_card_label};
        use crate::mattermost::{Channel, Team};

        let teams = vec![Team {
            id: "t-eng".to_string(),
            name: "engineering".to_string(),
            display_name: "Engineering".to_string(),
            ..Default::default()
        }];
        let mut users = HashMap::new();
        users.insert("u2".to_string(), sample_user("u2", "bob", "Bob", "Jones"));

        let public_ch = Channel {
            id: "ch-pub".to_string(),
            team_id: "t-eng".to_string(),
            channel_type: "O".to_string(),
            display_name: "Town Square".to_string(),
            name: "town-square".to_string(),
            ..Default::default()
        };
        assert_eq!(
            resolve_channel_card_label(Some(&public_ch), &teams, "u1", &users),
            ChannelCardLabel {
                channel_name: "Town Square".to_string(),
                team_name: Some("Engineering".to_string()),
                is_private: false,
            }
        );

        let private_ch = Channel {
            id: "ch-priv".to_string(),
            team_id: "t-eng".to_string(),
            channel_type: "P".to_string(),
            display_name: "Release Ops".to_string(),
            name: "release-ops".to_string(),
            ..Default::default()
        };
        assert_eq!(
            resolve_channel_card_label(Some(&private_ch), &teams, "u1", &users),
            ChannelCardLabel {
                channel_name: "Release Ops".to_string(),
                team_name: Some("Engineering".to_string()),
                is_private: true,
            }
        );

        let dm_ch = Channel {
            id: "ch-dm".to_string(),
            team_id: "".to_string(),
            channel_type: "D".to_string(),
            display_name: "".to_string(),
            name: "u1__u2".to_string(),
            ..Default::default()
        };
        assert_eq!(
            resolve_channel_card_label(Some(&dm_ch), &teams, "u1", &users),
            ChannelCardLabel {
                channel_name: "@bob".to_string(),
                team_name: None,
                is_private: false,
            }
        );

        let gm_ch = Channel {
            id: "ch-gm".to_string(),
            team_id: "".to_string(),
            channel_type: "G".to_string(),
            display_name: "Bob, Carol".to_string(),
            name: "gm-hash".to_string(),
            ..Default::default()
        };
        assert_eq!(
            resolve_channel_card_label(Some(&gm_ch), &teams, "u1", &users),
            ChannelCardLabel {
                channel_name: "Bob, Carol".to_string(),
                team_name: None,
                is_private: false,
            }
        );

        assert_eq!(
            resolve_channel_card_label(None, &teams, "u1", &users),
            ChannelCardLabel {
                channel_name: "Channel".to_string(),
                team_name: None,
                is_private: false,
            }
        );
    }

    #[test]
    fn cross_team_and_same_team_jump_routing() {
        use super::{RhsJumpPlan, RhsMode, plan_rhs_jump};

        let mut root_post = sample_post("p1", "u2", "ch-other", 1700000000000, "Root message");
        root_post.root_id.clear();

        // Cross-team root post: switch team first, select channel, keep RecentMentions open
        assert_eq!(
            plan_rhs_jump(
                &root_post,
                Some("team-2"),
                Some("team-1"),
                Some("ch-current"),
                RhsMode::RecentMentions,
            ),
            RhsJumpPlan {
                switch_to_team_id: Some("team-2".to_string()),
                select_channel_id: Some("ch-other".to_string()),
                open_thread_root_id: None,
                next_rhs_mode: RhsMode::RecentMentions,
            }
        );

        // Same-team root post in another channel: no team switch, select channel, keep SavedMessages open
        assert_eq!(
            plan_rhs_jump(
                &root_post,
                Some("team-1"),
                Some("team-1"),
                Some("ch-current"),
                RhsMode::SavedMessages,
            ),
            RhsJumpPlan {
                switch_to_team_id: None,
                select_channel_id: Some("ch-other".to_string()),
                open_thread_root_id: None,
                next_rhs_mode: RhsMode::SavedMessages,
            }
        );

        // Cross-team reply post: switch team, select channel, open thread -> RhsMode::Thread
        let mut reply_post = sample_post("p2", "u2", "ch-other", 1700000000000, "Reply message");
        reply_post.root_id = "p-root".to_string();
        assert_eq!(
            plan_rhs_jump(
                &reply_post,
                Some("team-2"),
                Some("team-1"),
                Some("ch-current"),
                RhsMode::RecentMentions,
            ),
            RhsJumpPlan {
                switch_to_team_id: Some("team-2".to_string()),
                select_channel_id: Some("ch-other".to_string()),
                open_thread_root_id: Some("p-root".to_string()),
                next_rhs_mode: RhsMode::Thread,
            }
        );

        // Same-team, same-channel reply post: no team/channel switch, open thread
        let mut same_ch_reply = sample_post("p3", "u2", "ch-current", 1700000000000, "Reply here");
        same_ch_reply.root_id = "p-root-here".to_string();
        assert_eq!(
            plan_rhs_jump(
                &same_ch_reply,
                Some("team-1"),
                Some("team-1"),
                Some("ch-current"),
                RhsMode::SavedMessages,
            ),
            RhsJumpPlan {
                switch_to_team_id: None,
                select_channel_id: None,
                open_thread_root_id: Some("p-root-here".to_string()),
                next_rhs_mode: RhsMode::Thread,
            }
        );

        // DM channel (empty team_id): never switches team, selects DM channel
        let dm_post = sample_post("p4", "u2", "ch-dm", 1700000000000, "DM root");
        assert_eq!(
            plan_rhs_jump(
                &dm_post,
                Some(""),
                Some("team-1"),
                Some("ch-current"),
                RhsMode::RecentMentions,
            ),
            RhsJumpPlan {
                switch_to_team_id: None,
                select_channel_id: Some("ch-dm".to_string()),
                open_thread_root_id: None,
                next_rhs_mode: RhsMode::RecentMentions,
            }
        );
    }

    #[test]
    fn reply_routing_opens_post_channel_thread_without_switching_channel_and_closes_to_closed() {
        use super::{
            RhsAction, RhsMode, RhsReplyPlan, RhsTransition, plan_rhs_reply, transition_rhs,
        };

        let mut root_post = sample_post("p1", "u2", "ch-other-team", 1700000000000, "Hello");
        root_post.root_id.clear();

        let root_plan = plan_rhs_reply(&root_post, RhsMode::RecentMentions);
        assert_eq!(
            root_plan,
            RhsReplyPlan {
                thread_channel_id: "ch-other-team".to_string(),
                thread_root_post_id: "p1".to_string(),
                switch_center_channel: false,
                next_rhs_mode: RhsMode::Thread,
            }
        );

        let mut reply_post = sample_post("p2", "u2", "ch-other-team", 1700000001000, "Reply");
        reply_post.root_id = "p-root".to_string();

        let reply_plan = plan_rhs_reply(&reply_post, RhsMode::SavedMessages);
        assert_eq!(
            reply_plan,
            RhsReplyPlan {
                thread_channel_id: "ch-other-team".to_string(),
                thread_root_post_id: "p-root".to_string(),
                switch_center_channel: false,
                next_rhs_mode: RhsMode::Thread,
            }
        );

        // Closing the opened thread transitions directly to Closed (no back button).
        assert_eq!(
            transition_rhs(reply_plan.next_rhs_mode, RhsAction::Close),
            RhsTransition {
                next_mode: RhsMode::Closed,
                clear_thread: true,
                clear_search_query: false,
                should_fetch: false,
            }
        );
    }

    #[test]
    fn saved_messages_local_toggle_adds_removes_deduplicates_and_rolls_back() {
        use super::{RhsMode, SearchResultItem, apply_saved_post_to_rhs_list};

        let p1 = sample_post("p1", "u1", "ch1", 1000, "First saved");
        let p2 = sample_post("p2", "u2", "ch2", 2000, "Second saved");
        let p3 = sample_post("p3", "u3", "ch3", 3000, "Third saved");

        // No-op when RHS mode is not SavedMessages
        let mut other_results = vec![SearchResultItem {
            post: p1.clone(),
            matches: vec![],
        }];
        assert!(
            apply_saved_post_to_rhs_list(
                RhsMode::RecentMentions,
                &mut other_results,
                Some(p2.clone()),
                "p2",
                true,
                None,
            )
            .is_none()
        );
        assert_eq!(other_results.len(), 1);
        assert!(
            apply_saved_post_to_rhs_list(
                RhsMode::SearchResults,
                &mut other_results,
                None,
                "p1",
                false,
                None,
            )
            .is_none()
        );
        assert_eq!(other_results.len(), 1);

        // Saving in SavedMessages prepends newest-first and deduplicates
        let mut saved_results = vec![
            SearchResultItem {
                post: p2.clone(),
                matches: vec![],
            },
            SearchResultItem {
                post: p1.clone(),
                matches: vec![],
            },
        ];
        apply_saved_post_to_rhs_list(
            RhsMode::SavedMessages,
            &mut saved_results,
            Some(p3.clone()),
            "p3",
            true,
            None,
        );
        let ids: Vec<&str> = saved_results.iter().map(|i| i.post.id.as_str()).collect();
        assert_eq!(ids, vec!["p3", "p2", "p1"]);

        // Duplicate save is ignored
        apply_saved_post_to_rhs_list(
            RhsMode::SavedMessages,
            &mut saved_results,
            Some(p3.clone()),
            "p3",
            true,
            None,
        );
        assert_eq!(saved_results.len(), 3);

        // Unsaving removes p2 and returns its original index for rollback
        let removed = apply_saved_post_to_rhs_list(
            RhsMode::SavedMessages,
            &mut saved_results,
            None,
            "p2",
            false,
            None,
        );
        let (orig_idx, removed_item) = removed.expect("unsave should return removed item");
        assert_eq!(orig_idx, 1);
        assert_eq!(removed_item.post.id, "p2");
        let ids_after_unsave: Vec<&str> =
            saved_results.iter().map(|i| i.post.id.as_str()).collect();
        assert_eq!(ids_after_unsave, vec!["p3", "p1"]);

        // Rollback of unsave restores p2 at its original index
        apply_saved_post_to_rhs_list(
            RhsMode::SavedMessages,
            &mut saved_results,
            Some(removed_item.post),
            "p2",
            true,
            Some(orig_idx),
        );
        let ids_after_rollback: Vec<&str> =
            saved_results.iter().map(|i| i.post.id.as_str()).collect();
        assert_eq!(ids_after_rollback, vec!["p3", "p2", "p1"]);

        // Rollback of save removes p3
        apply_saved_post_to_rhs_list(
            RhsMode::SavedMessages,
            &mut saved_results,
            None,
            "p3",
            false,
            None,
        );
        let ids_final: Vec<&str> = saved_results.iter().map(|i| i.post.id.as_str()).collect();
        assert_eq!(ids_final, vec!["p2", "p1"]);
    }

    #[test]
    fn rhs_list_live_sync_handles_post_edit_delete_and_non_insertion_on_posted() {
        use super::{
            RhsMode, SearchResultItem, apply_post_deleted_to_rhs_list,
            apply_post_edited_to_rhs_list, apply_posted_to_rhs_list,
        };

        let make_item = |id: &str, msg: &str| SearchResultItem {
            post: Post {
                id: id.into(),
                channel_id: "c1".into(),
                message: msg.into(),
                metadata: Some(crate::mattermost::PostMetadata {
                    reactions: vec![crate::mattermost::Reaction {
                        user_id: "u1".into(),
                        post_id: id.into(),
                        emoji_name: "thumbsup".into(),
                        create_at: 1,
                    }],
                    ..Default::default()
                }),
                ..Default::default()
            },
            matches: vec!["hello".into()],
        };

        for mode in [
            RhsMode::RecentMentions,
            RhsMode::SavedMessages,
            RhsMode::SearchResults,
        ] {
            let mut results = vec![make_item("p1", "hello world"), make_item("p2", "second")];

            // post_edited updates message and preserves existing metadata when WS payload omits it
            let edited = Post {
                id: "p1".into(),
                channel_id: "c1".into(),
                message: "hello edited".into(),
                edit_at: 500,
                metadata: None,
                ..Default::default()
            };
            assert!(apply_post_edited_to_rhs_list(mode, &mut results, &edited));
            assert_eq!(results[0].post.message, "hello edited");
            assert_eq!(results[0].post.edit_at, 500);
            assert_eq!(
                results[0].post.metadata.as_ref().map(|m| m.reactions.len()),
                Some(1)
            );

            // Editing a post not in the list returns false
            let unrelated = Post {
                id: "p99".into(),
                ..Default::default()
            };
            assert!(!apply_post_edited_to_rhs_list(
                mode,
                &mut results,
                &unrelated
            ));

            // posted never auto-inserts into RecentMentions (or any RHS list)
            let new_post = Post {
                id: "p3".into(),
                channel_id: "c1".into(),
                message: "@alice new mention".into(),
                ..Default::default()
            };
            assert!(!apply_posted_to_rhs_list(mode, &mut results, &new_post));
            assert_eq!(results.len(), 2);

            // post_deleted removes the matching item
            assert!(apply_post_deleted_to_rhs_list(mode, &mut results, "p1"));
            assert_eq!(
                results
                    .iter()
                    .map(|i| i.post.id.as_str())
                    .collect::<Vec<_>>(),
                vec!["p2"]
            );
            assert!(!apply_post_deleted_to_rhs_list(mode, &mut results, "p1"));
        }

        // Closed and Thread modes do not mutate search results
        let mut closed_results = vec![make_item("p1", "hello")];
        assert!(!apply_post_edited_to_rhs_list(
            RhsMode::Closed,
            &mut closed_results,
            &Post {
                id: "p1".into(),
                message: "changed".into(),
                ..Default::default()
            }
        ));
        assert!(!apply_post_deleted_to_rhs_list(
            RhsMode::Thread,
            &mut closed_results,
            "p1"
        ));
        assert_eq!(closed_results[0].post.message, "hello");
        assert_eq!(closed_results.len(), 1);
    }
}
