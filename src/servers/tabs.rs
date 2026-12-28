use std::sync::atomic::{AtomicU64, Ordering};

use crate::search::RhsMode;

use super::runtime::{ServerId, ServerRowBadge, badge_from_parts};
use super::ui::parse_shortcut_digit;

static VIEW_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn generate_view_id() -> ViewId {
    let seq = VIEW_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    ViewId(format!("view-{seq}"))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewId(pub String);

impl ViewId {
    #[allow(dead_code)]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ViewId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<String> for ViewId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for ViewId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

/// Logical display surface kind belonging to a **Server**.
/// `CALLS_WIDGET` is intentionally excluded (deferred to Calls).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewKind {
    #[default]
    Tab,
    #[allow(dead_code)]
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TabScrollOffset {
    pub item_ix: usize,
    /// Rounded offset inside `item_ix` in hundredths of a pixel so tab structs remain `Eq`.
    pub offset_in_item_centipx: i32,
}

impl TabScrollOffset {
    pub fn from_px(item_ix: usize, offset_in_item_px: f32) -> Self {
        let clamped = (offset_in_item_px * 100.0).round();
        let centipx = clamped.clamp(i32::MIN as f32, i32::MAX as f32) as i32;
        Self {
            item_ix,
            offset_in_item_centipx: centipx,
        }
    }

    pub fn offset_in_item_px(self) -> f32 {
        self.offset_in_item_centipx as f32 / 100.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TabContext {
    pub team_id: Option<String>,
    pub team_name: Option<String>,
    pub channel_id: Option<String>,
    pub channel_name: Option<String>,
    pub active_thread_root_id: Option<String>,
    pub rhs_mode: RhsMode,
    pub rhs_query: Option<String>,
    pub scroll_offset: Option<TabScrollOffset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabState {
    pub id: ViewId,
    pub server_id: ServerId,
    pub kind: ViewKind,
    pub is_primary: bool,
    pub team_id: Option<String>,
    pub team_name: Option<String>,
    pub channel_id: Option<String>,
    pub channel_name: Option<String>,
    pub active_thread_root_id: Option<String>,
    pub rhs_mode: RhsMode,
    pub rhs_query: Option<String>,
    pub scroll_offset: Option<TabScrollOffset>,
    pub has_unreads: bool,
    pub mentions: i64,
}

impl TabState {
    pub fn new_primary(server_id: ServerId) -> Self {
        Self {
            id: generate_view_id(),
            server_id,
            kind: ViewKind::Tab,
            is_primary: true,
            team_id: None,
            team_name: None,
            channel_id: None,
            channel_name: None,
            active_thread_root_id: None,
            rhs_mode: RhsMode::Closed,
            rhs_query: None,
            scroll_offset: None,
            has_unreads: false,
            mentions: 0,
        }
    }

    pub fn clone_secondary_from(source: &Self) -> Self {
        Self {
            id: generate_view_id(),
            server_id: source.server_id.clone(),
            kind: ViewKind::Tab,
            is_primary: false,
            team_id: source.team_id.clone(),
            team_name: source.team_name.clone(),
            channel_id: source.channel_id.clone(),
            channel_name: source.channel_name.clone(),
            active_thread_root_id: None,
            rhs_mode: RhsMode::Closed,
            rhs_query: None,
            scroll_offset: None,
            has_unreads: false,
            mentions: 0,
        }
    }

    pub fn apply_context(&mut self, ctx: TabContext) {
        self.team_id = ctx.team_id;
        self.team_name = ctx.team_name;
        self.channel_id = ctx.channel_id;
        self.channel_name = ctx.channel_name;
        self.active_thread_root_id = ctx.active_thread_root_id;
        self.rhs_mode = ctx.rhs_mode;
        self.rhs_query = ctx.rhs_query;
        self.scroll_offset = ctx.scroll_offset;
    }

    pub fn reset_for_session_teardown(&mut self) {
        self.is_primary = true;
        self.team_id = None;
        self.team_name = None;
        self.channel_id = None;
        self.channel_name = None;
        self.active_thread_root_id = None;
        self.rhs_mode = RhsMode::Closed;
        self.rhs_query = None;
        self.scroll_offset = None;
        self.has_unreads = false;
        self.mentions = 0;
    }

    pub fn badge(&self, session_expired: bool) -> ServerRowBadge {
        badge_from_parts(session_expired, self.mentions, self.has_unreads)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSnapshot {
    pub id: ViewId,
    pub title: String,
    pub is_active: bool,
    pub is_primary: bool,
    pub kind: ViewKind,
    pub badge: ServerRowBadge,
    pub can_close: bool,
    pub team_id: Option<String>,
    pub channel_id: Option<String>,
    pub active_thread_root_id: Option<String>,
    pub rhs_mode: RhsMode,
    pub rhs_query: Option<String>,
    pub scroll_offset: Option<TabScrollOffset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabBarSnapshot {
    pub server_id: ServerId,
    pub tabs: Vec<TabSnapshot>,
    pub active_tab_id: Option<ViewId>,
    pub total_views: usize,
    pub view_limit: usize,
    pub is_view_limit_reached: bool,
    pub view_limit_message: String,
}

pub fn format_view_limit_message(limit: usize) -> String {
    format!("View limit reached ({limit} across all servers). Close a tab to open another.")
}

pub fn format_tab_link(
    server_url: &str,
    team_slug: Option<&str>,
    channel_name: Option<&str>,
    channel_type: Option<&str>,
    dm_username: Option<&str>,
    thread_root_id: Option<&str>,
) -> String {
    let base = server_url.trim().trim_end_matches('/');
    let team = team_slug.map(str::trim).filter(|s| !s.is_empty());

    if let Some(root_id) = thread_root_id.map(str::trim).filter(|s| !s.is_empty()) {
        return crate::mattermost::post_permalink(base, team.unwrap_or(""), root_id);
    }

    let Some(team) = team else {
        return base.to_string();
    };

    if let Some(ch_name) = channel_name.map(str::trim).filter(|s| !s.is_empty()) {
        return match channel_type {
            Some("D") => {
                if let Some(username) = dm_username
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.trim_start_matches('@'))
                {
                    format!("{base}/{team}/messages/@{username}")
                } else {
                    format!("{base}/{team}/messages/{ch_name}")
                }
            }
            Some("G") => format!("{base}/{team}/messages/{ch_name}"),
            _ => format!("{base}/{team}/channels/{ch_name}"),
        };
    }

    format!("{base}/{team}")
}

pub fn clamp_tab_drag_x(
    cursor_x: f32,
    bar_origin_x: f32,
    bar_width: f32,
    grab_offset_x: f32,
    pill_width: f32,
) -> f32 {
    let max_x = (bar_width - pill_width).max(0.0);
    (cursor_x - bar_origin_x - grab_offset_x).clamp(0.0, max_x)
}

pub fn disambiguate_tab_title(
    tab: &TabState,
    server_tabs: &[&TabState],
    fallback_server_name: &str,
) -> String {
    let channel_name = tab
        .channel_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let team_name = tab
        .team_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(ch) = channel_name {
        let has_duplicate = server_tabs.iter().any(|other| {
            other.id != tab.id && other.channel_name.as_deref().map(str::trim) == Some(ch)
        });
        if has_duplicate && let Some(tm) = team_name {
            return format!("{ch} - {tm}");
        }
        return ch.to_string();
    }

    if let Some(tm) = team_name {
        return tm.to_string();
    }

    fallback_server_name.to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabShortcut {
    NewTab,
    NewWindow,
    CloseTab,
    CloseWindow,
    NextTab,
    PreviousTab,
    SwitchToNumber(usize),
    Reload,
    HardReload,
}

pub fn parse_tab_shortcut(
    key: &str,
    control: bool,
    shift: bool,
    alt: bool,
    platform: bool,
    is_macos: bool,
) -> Option<TabShortcut> {
    if alt {
        return None;
    }

    // Ctrl+Tab and Ctrl+Shift+Tab use Control across platforms.
    if key.eq_ignore_ascii_case("tab") {
        if control && !platform {
            return Some(if shift {
                TabShortcut::PreviousTab
            } else {
                TabShortcut::NextTab
            });
        }
        return None;
    }

    let primary = if is_macos {
        platform && !control
    } else {
        control && !platform
    };
    if !primary {
        return None;
    }

    if key.eq_ignore_ascii_case("r") {
        return Some(if shift {
            TabShortcut::HardReload
        } else {
            TabShortcut::Reload
        });
    }

    if key.eq_ignore_ascii_case("w") {
        return Some(if shift {
            TabShortcut::CloseWindow
        } else {
            TabShortcut::CloseTab
        });
    }

    if shift {
        return None;
    }

    if key.eq_ignore_ascii_case("t") {
        return Some(TabShortcut::NewTab);
    }
    if key.eq_ignore_ascii_case("n") {
        return Some(TabShortcut::NewWindow);
    }
    parse_shortcut_digit(key).map(TabShortcut::SwitchToNumber)
}
