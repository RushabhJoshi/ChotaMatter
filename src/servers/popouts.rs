use super::runtime::ServerId;
use super::tabs::{ViewId, format_tab_link};

/// Global cooldown (milliseconds) between creating new **Popout Windows**.
pub const POPOUT_CREATION_COOLDOWN_MS: u64 = 1_000;

/// Default width (logical px) for Right-Hand Sidebar **Popout Windows**.
pub const DEFAULT_RHS_POPOUT_WIDTH: f32 = 800.0;

/// Default dimensions and offset (logical px) for Channel/DM **Popout Windows**.
pub const DEFAULT_CHANNEL_POPOUT_WIDTH: f32 = 1280.0;
pub const DEFAULT_CHANNEL_POPOUT_HEIGHT: f32 = 800.0;
pub const CHANNEL_POPOUT_OFFSET_X: f32 = 40.0;
pub const CHANNEL_POPOUT_OFFSET_Y: f32 = 40.0;

/// Minimum dimensions (logical px) for native **Popout Windows**.
pub const MIN_POPOUT_WIDTH: f32 = 600.0;
pub const MIN_POPOUT_HEIGHT: f32 = 500.0;

/// Target surface hosted by a **Popout Window**.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PopoutTarget {
    Channel {
        team_id: Option<String>,
        channel_id: String,
    },
    Thread {
        team_id: Option<String>,
        channel_id: String,
        root_post_id: String,
    },
    Search {
        team_id: Option<String>,
        query: String,
        search_team_id: Option<String>,
        is_cross_team: bool,
    },
    RecentMentions {
        team_id: Option<String>,
        is_cross_team: bool,
    },
    SavedMessages {
        team_id: Option<String>,
        is_cross_team: bool,
    },
}

impl PopoutTarget {
    pub fn is_rhs(&self) -> bool {
        match self {
            Self::Channel { .. } => false,
            Self::Thread { .. }
            | Self::Search { .. }
            | Self::RecentMentions { .. }
            | Self::SavedMessages { .. } => true,
        }
    }

    pub fn team_id(&self) -> Option<&str> {
        match self {
            Self::Channel { team_id, .. }
            | Self::Thread { team_id, .. }
            | Self::Search { team_id, .. }
            | Self::RecentMentions { team_id, .. }
            | Self::SavedMessages { team_id, .. } => team_id.as_deref(),
        }
    }

    pub fn channel_id(&self) -> Option<&str> {
        match self {
            Self::Channel { channel_id, .. } | Self::Thread { channel_id, .. } => {
                Some(channel_id.as_str())
            }
            Self::Search { .. } | Self::RecentMentions { .. } | Self::SavedMessages { .. } => None,
        }
    }

    pub fn thread_root_id(&self) -> Option<&str> {
        match self {
            Self::Thread { root_post_id, .. } => Some(root_post_id.as_str()),
            Self::Channel { .. }
            | Self::Search { .. }
            | Self::RecentMentions { .. }
            | Self::SavedMessages { .. } => None,
        }
    }
}

/// Pure rectangle in logical pixels for window placement calculations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Computes bounds for an RHS **Popout Window**: `800px` wide, right-aligned to `main`,
/// with `height = main.height - title_bar_height`.
pub fn rhs_popout_bounds(main: WindowRect, title_bar_height: f32) -> WindowRect {
    let width = DEFAULT_RHS_POPOUT_WIDTH;
    let height = (main.height - title_bar_height).max(0.0);
    let x = main.x + main.width - width;
    let y = main.y + title_bar_height;
    WindowRect {
        x,
        y,
        width,
        height,
    }
}

/// Computes bounds for a Channel/DM **Popout Window**: `1280×800`, offset `(+40, +40)` px
/// from the main window.
pub fn channel_popout_bounds(main: WindowRect) -> WindowRect {
    WindowRect {
        x: main.x + CHANNEL_POPOUT_OFFSET_X,
        y: main.y + CHANNEL_POPOUT_OFFSET_Y,
        width: DEFAULT_CHANNEL_POPOUT_WIDTH,
        height: DEFAULT_CHANNEL_POPOUT_HEIGHT,
    }
}

/// Formats the templated native window title with channel / **Team** / **Server** context.
pub fn format_popout_title(
    target: &PopoutTarget,
    channel_name: Option<&str>,
    team_name: Option<&str>,
    server_name: &str,
    is_dm_or_gm: bool,
) -> String {
    let server = server_name.trim();
    let channel = channel_name.map(str::trim).filter(|s| !s.is_empty());
    let team = team_name.map(str::trim).filter(|s| !s.is_empty());

    let mut parts: Vec<&str> = Vec::with_capacity(4);
    match target {
        PopoutTarget::Channel { .. } => {
            if let Some(ch) = channel {
                parts.push(ch);
            }
            if !is_dm_or_gm && let Some(tm) = team {
                parts.push(tm);
            }
        }
        PopoutTarget::Thread { .. } => {
            parts.push("Thread");
            if let Some(ch) = channel {
                parts.push(ch);
            }
            if !is_dm_or_gm && let Some(tm) = team {
                parts.push(tm);
            }
        }
        PopoutTarget::RecentMentions { is_cross_team, .. } => {
            parts.push("Recent Mentions");
            if !is_cross_team && let Some(tm) = team {
                parts.push(tm);
            }
        }
        PopoutTarget::SavedMessages { is_cross_team, .. } => {
            parts.push("Saved Messages");
            if !is_cross_team && let Some(tm) = team {
                parts.push(tm);
            }
        }
        PopoutTarget::Search { is_cross_team, .. } => {
            parts.push("Search Results");
            if !is_cross_team && let Some(tm) = team {
                parts.push(tm);
            }
        }
    }
    if !server.is_empty() {
        parts.push(server);
    }
    parts.join(" - ")
}

/// Formats a shareable Mattermost URL for a **Popout Window** target (*Copy Link*).
pub fn format_popout_link(
    server_url: &str,
    target: &PopoutTarget,
    team_slug: Option<&str>,
    channel_slug: Option<&str>,
    channel_type: Option<&str>,
    dm_username: Option<&str>,
) -> String {
    match target {
        PopoutTarget::Channel { .. } => format_tab_link(
            server_url,
            team_slug,
            channel_slug,
            channel_type,
            dm_username,
            None,
        ),
        PopoutTarget::Thread { root_post_id, .. } => format_tab_link(
            server_url,
            team_slug,
            channel_slug,
            channel_type,
            dm_username,
            Some(root_post_id.as_str()),
        ),
        PopoutTarget::Search { is_cross_team, .. }
        | PopoutTarget::RecentMentions { is_cross_team, .. }
        | PopoutTarget::SavedMessages { is_cross_team, .. } => {
            let team = if *is_cross_team { None } else { team_slug };
            format_tab_link(server_url, team, None, None, None, None)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopoutShortcut {
    CloseWindow,
}

/// Parses keyboard shortcuts scoped to a focused **Popout Window**.
pub fn parse_popout_shortcut(
    key: &str,
    control: bool,
    _shift: bool,
    alt: bool,
    platform: bool,
    is_macos: bool,
) -> Option<PopoutShortcut> {
    if alt {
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
    if key.eq_ignore_ascii_case("w") {
        Some(PopoutShortcut::CloseWindow)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopoutWindowState {
    pub view_id: ViewId,
    pub server_id: ServerId,
    pub parent_view_id: Option<ViewId>,
    pub target: PopoutTarget,
    pub title: String,
    pub channel_name: Option<String>,
    pub team_name: Option<String>,
    pub is_dm_or_gm: bool,
    pub is_rhs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopoutSnapshot {
    pub view_id: ViewId,
    pub server_id: ServerId,
    pub target: PopoutTarget,
    pub title: String,
    pub channel_name: Option<String>,
    pub team_name: Option<String>,
    pub is_dm_or_gm: bool,
    pub is_rhs: bool,
}

impl From<&PopoutWindowState> for PopoutSnapshot {
    fn from(s: &PopoutWindowState) -> Self {
        Self {
            view_id: s.view_id.clone(),
            server_id: s.server_id.clone(),
            target: s.target.clone(),
            title: s.title.clone(),
            channel_name: s.channel_name.clone(),
            team_name: s.team_name.clone(),
            is_dm_or_gm: s.is_dm_or_gm,
            is_rhs: s.is_rhs,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopoutEffect {
    Open {
        view_id: ViewId,
        server_id: ServerId,
        target: PopoutTarget,
        title: String,
        is_rhs: bool,
    },
    Focus {
        view_id: ViewId,
        server_id: ServerId,
    },
    Close {
        view_id: ViewId,
        server_id: ServerId,
    },
    UpdateTitle {
        view_id: ViewId,
        title: String,
    },
    MarkRead {
        server_id: ServerId,
        channel_id: String,
        thread_root_id: Option<String>,
    },
    FocusReplyPost {
        server_id: ServerId,
        team_id: Option<String>,
        channel_id: Option<String>,
        post_id: String,
        root_post_id: Option<String>,
    },
    DockToMainWindow {
        server_id: ServerId,
        target: PopoutTarget,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rhs_popout_bounds_is_800px_wide_right_aligned_and_subtracts_title_bar() {
        let main = WindowRect {
            x: 100.0,
            y: 50.0,
            width: 1280.0,
            height: 800.0,
        };
        let rect = rhs_popout_bounds(main, 34.0);
        assert_eq!(
            rect,
            WindowRect {
                x: 580.0,
                y: 84.0,
                width: 800.0,
                height: 766.0,
            }
        );

        let short_main = WindowRect {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 20.0,
        };
        let clamped = rhs_popout_bounds(short_main, 34.0);
        assert_eq!(clamped.width, 800.0);
        assert_eq!(clamped.x, 100.0);
        assert_eq!(clamped.height, 0.0);
    }

    #[test]
    fn channel_popout_bounds_is_1280x800_offset_by_40_40_with_min_600x500() {
        assert_eq!(DEFAULT_CHANNEL_POPOUT_WIDTH, 1280.0);
        assert_eq!(DEFAULT_CHANNEL_POPOUT_HEIGHT, 800.0);
        assert_eq!(CHANNEL_POPOUT_OFFSET_X, 40.0);
        assert_eq!(CHANNEL_POPOUT_OFFSET_Y, 40.0);
        assert_eq!(MIN_POPOUT_WIDTH, 600.0);
        assert_eq!(MIN_POPOUT_HEIGHT, 500.0);

        let main = WindowRect {
            x: 120.0,
            y: 60.0,
            width: 1440.0,
            height: 900.0,
        };
        assert_eq!(
            channel_popout_bounds(main),
            WindowRect {
                x: 160.0,
                y: 100.0,
                width: 1280.0,
                height: 800.0,
            }
        );
    }

    #[test]
    fn format_popout_title_handles_channel_and_dm_targets() {
        let ch = PopoutTarget::Channel {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
        };
        assert!(!ch.is_rhs());
        assert_eq!(ch.team_id(), Some("t1"));
        assert_eq!(ch.channel_id(), Some("c1"));
        assert_eq!(ch.thread_root_id(), None);
        assert_eq!(
            format_popout_title(&ch, Some("General"), Some("Core"), "Acme", false),
            "General - Core - Acme"
        );
        assert_eq!(
            format_popout_title(&ch, Some("@alice"), Some("Core"), "Acme", true),
            "@alice - Acme"
        );
        assert_eq!(
            format_popout_title(&ch, None, Some("Core"), "Acme", false),
            "Core - Acme"
        );
    }

    #[test]
    fn format_popout_link_handles_channel_dm_and_gm_targets() {
        let ch = PopoutTarget::Channel {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
        };
        assert_eq!(
            format_popout_link(
                "https://mm.example.com/",
                &ch,
                Some("core"),
                Some("general"),
                Some("O"),
                None
            ),
            "https://mm.example.com/core/channels/general"
        );
        assert_eq!(
            format_popout_link(
                "https://mm.example.com",
                &ch,
                Some("core"),
                Some("u1__u2"),
                Some("D"),
                Some("alice")
            ),
            "https://mm.example.com/core/messages/@alice"
        );
        assert_eq!(
            format_popout_link(
                "https://mm.example.com",
                &ch,
                Some("core"),
                Some("gm-slug"),
                Some("G"),
                None
            ),
            "https://mm.example.com/core/messages/gm-slug"
        );
    }

    #[test]
    fn format_popout_title_includes_channel_team_and_server_context() {
        let thread = PopoutTarget::Thread {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
            root_post_id: "p1".into(),
        };
        assert_eq!(
            format_popout_title(&thread, Some("General"), Some("Core"), "Acme", false),
            "Thread - General - Core - Acme"
        );
        // DM/GM omits team name.
        assert_eq!(
            format_popout_title(&thread, Some("@alice"), Some("Core"), "Acme", true),
            "Thread - @alice - Acme"
        );
        // Missing channel falls back cleanly.
        assert_eq!(
            format_popout_title(&thread, None, None, "Acme", false),
            "Thread - Acme"
        );

        let mentions = PopoutTarget::RecentMentions {
            team_id: Some("t1".into()),
            is_cross_team: false,
        };
        assert_eq!(
            format_popout_title(&mentions, None, Some("Core"), "Acme", false),
            "Recent Mentions - Core - Acme"
        );
        let mentions_all = PopoutTarget::RecentMentions {
            team_id: None,
            is_cross_team: true,
        };
        assert_eq!(
            format_popout_title(&mentions_all, None, Some("Core"), "Acme", false),
            "Recent Mentions - Acme"
        );

        let saved = PopoutTarget::SavedMessages {
            team_id: Some("t1".into()),
            is_cross_team: false,
        };
        assert_eq!(
            format_popout_title(&saved, None, Some("Core"), "Acme", false),
            "Saved Messages - Core - Acme"
        );

        let search = PopoutTarget::Search {
            team_id: Some("t1".into()),
            query: "deploy".into(),
            search_team_id: Some("t1".into()),
            is_cross_team: false,
        };
        assert_eq!(
            format_popout_title(&search, None, Some("Core"), "Acme", false),
            "Search Results - Core - Acme"
        );
    }

    #[test]
    fn format_popout_link_generates_permalink_for_thread_and_team_url_for_rhs() {
        let thread = PopoutTarget::Thread {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
            root_post_id: "root123".into(),
        };
        assert_eq!(
            format_popout_link(
                "https://mm.example.com/",
                &thread,
                Some("core"),
                Some("general"),
                Some("O"),
                None
            ),
            "https://mm.example.com/core/pl/root123"
        );

        let saved = PopoutTarget::SavedMessages {
            team_id: Some("t1".into()),
            is_cross_team: false,
        };
        assert_eq!(
            format_popout_link(
                "https://mm.example.com",
                &saved,
                Some("core"),
                None,
                None,
                None
            ),
            "https://mm.example.com/core"
        );

        let mentions_all = PopoutTarget::RecentMentions {
            team_id: None,
            is_cross_team: true,
        };
        assert_eq!(
            format_popout_link(
                "https://mm.example.com/",
                &mentions_all,
                None,
                None,
                None,
                None
            ),
            "https://mm.example.com"
        );
    }

    #[test]
    fn parse_popout_shortcut_matches_close_window_only() {
        // Linux/Windows: Ctrl+W and Ctrl+Shift+W
        assert_eq!(
            parse_popout_shortcut("w", true, false, false, false, false),
            Some(PopoutShortcut::CloseWindow)
        );
        assert_eq!(
            parse_popout_shortcut("W", true, true, false, false, false),
            Some(PopoutShortcut::CloseWindow)
        );
        assert_eq!(
            parse_popout_shortcut("w", false, false, false, true, false),
            None
        );
        assert_eq!(
            parse_popout_shortcut("w", true, false, true, false, false),
            None
        );

        // macOS: Cmd+W and Cmd+Shift+W
        assert_eq!(
            parse_popout_shortcut("w", false, false, false, true, true),
            Some(PopoutShortcut::CloseWindow)
        );
        assert_eq!(
            parse_popout_shortcut("W", false, true, false, true, true),
            Some(PopoutShortcut::CloseWindow)
        );
        assert_eq!(
            parse_popout_shortcut("w", true, false, false, false, true),
            None
        );

        // Unrelated shortcuts ignored
        assert_eq!(
            parse_popout_shortcut("t", true, false, false, false, false),
            None
        );
        assert_eq!(
            parse_popout_shortcut("n", true, false, false, false, false),
            None
        );
    }
}
