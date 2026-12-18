use std::collections::HashMap;
use std::sync::OnceLock;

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
    AnyElement, Context, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgba,
};

use crate::LoginApp;
use crate::icons::icon;
use crate::mattermost::{
    ClientLicense, MattermostUser, Preference, ServerClientConfig, UserTimezone, find_preference,
    resolve_group_unread_channels, visible_dm_limit,
};
use crate::sound::{NotificationSound, preview_notification_sound};

pub const DISPLAY_SETTINGS_CATEGORY: &str = "display_settings";
pub const PREF_COLLAPSED_REPLY_THREADS: &str = "collapsed_reply_threads";
pub const PREF_USE_MILITARY_TIME: &str = "use_military_time";
pub const PREF_NAME_FORMAT: &str = "name_format";
pub const PREF_COLLAPSE_CATEGORY_WITH_UNREADS: &str = "collapse_category_with_unreads";
pub const PREF_MESSAGE_DISPLAY: &str = "message_display";
pub const PREF_COLORIZE_USERNAMES: &str = "colorize_usernames";
pub const PREF_CHANNEL_DISPLAY_MODE: &str = "channel_display_mode";
pub const PREF_COLLAPSE_PREVIEWS: &str = "collapse_previews";
pub const PREF_AVAILABILITY_STATUS_ON_POSTS: &str = "availability_status_on_posts";
pub const PREF_CLICK_TO_REPLY: &str = "click_to_reply";
pub const PREF_ONE_CLICK_REACTIONS_ENABLED: &str = "one_click_reactions_enabled";
pub const PREF_RENDER_EMOTICONS_AS_EMOJI: &str = "render_emoticons_as_emoji";

pub const SIDEBAR_SETTINGS_CATEGORY: &str = "sidebar_settings";
pub const PREF_SHOW_UNREAD_SECTION: &str = "show_unread_section";
pub const PREF_LIMIT_VISIBLE_DMS_GMS: &str = "limit_visible_dms_gms";
pub const STANDARD_DM_LIMITS: [usize; 4] = [10, 15, 20, 40];
pub const HIGHEST_DM_SHOW_COUNT: usize = 10_000;

pub const ADVANCED_SETTINGS_CATEGORY: &str = "advanced_settings";
pub const PREF_SEND_ON_CTRL_ENTER: &str = "send_on_ctrl_enter";
pub const PREF_CODE_BLOCK_CTRL_ENTER: &str = "code_block_ctrl_enter";
pub const PREF_FORMATTING: &str = "formatting";
pub const PREF_JOIN_LEAVE: &str = "join_leave";
pub const PREF_UNREAD_SCROLL_POSITION: &str = "unread_scroll_position";
pub const MAX_MENTION_KEYS: usize = 500;
pub const MAX_MENTION_KEYS_BYTES: usize = 50_000;

pub const NOTIFICATIONS_CATEGORY: &str = "notifications";
pub const PREF_EMAIL_INTERVAL: &str = "email_interval";
pub const EMAIL_INTERVAL_IMMEDIATE: u64 = 30;
pub const EMAIL_INTERVAL_FIFTEEN_MINUTES: u64 = 900;
pub const EMAIL_INTERVAL_HOUR: u64 = 3600;
pub const EMAIL_INTERVAL_NEVER: u64 = 0;
pub const DEFAULT_AUTO_RESPONDER_MESSAGE: &str =
    "Hello, I am out of office and unable to respond to messages.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSettingsTab {
    Notifications,
    Display,
    Sidebar,
    Advanced,
}

impl UserSettingsTab {
    pub const ALL: [Self; 4] = [
        Self::Notifications,
        Self::Display,
        Self::Sidebar,
        Self::Advanced,
    ];

    pub fn header_title(self) -> &'static str {
        match self {
            Self::Notifications => "Notification Settings",
            Self::Display => "Display Settings",
            Self::Sidebar => "Sidebar Settings",
            Self::Advanced => "Advanced Settings",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplaySection {
    ThreadedDiscussions,
    ClockDisplay,
    TeammateNameDisplay,
    Timezone,
    CollapseCategoryWithUnreads,
    MessageDisplay,
    ChannelDisplay,
    CollapsePreviews,
    AvailabilityStatusOnPosts,
    ClickToOpenThreads,
    QuickReactions,
    RenderEmoticonsAsEmoji,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarSection {
    GroupUnreadChannels,
    LimitVisibleDmsGms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvancedSection {
    SendOnCtrlEnter,
    Formatting,
    JoinLeave,
    UnreadScrollPosition,
    DeactivateAccount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationSection {
    DesktopAndMobile,
    DesktopSounds,
    Email,
    AutoFollowChannelMentions,
    MentionKeywords,
    HighlightKeywords,
    ReplyNotifications,
    AutomaticReplies,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HighlightKeywordsVisibility {
    Hidden,
    Editable,
    UpsellAtBottom,
}

pub fn resolve_highlight_keywords_visibility(
    config: &ServerClientConfig,
    license: &ClientLicense,
) -> HighlightKeywordsVisibility {
    if config.build_enterprise_ready != "true" {
        HighlightKeywordsVisibility::Hidden
    } else if license.is_enterprise_or_sku_starter_free() {
        HighlightKeywordsVisibility::UpsellAtBottom
    } else {
        HighlightKeywordsVisibility::Editable
    }
}

/// Parses a comma/tab/newline-separated keyword string, trimming whitespace,
/// dropping empty entries, and deduplicating case-insensitively while preserving order.
pub fn parse_keyword_list(raw: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for part in raw.split([',', '\t', '\n', '\r']) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !keys.iter().any(|k| k.eq_ignore_ascii_case(trimmed)) {
            keys.push(trimmed.to_string());
        }
    }
    keys
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionKeywordsSettings {
    pub has_first_name: bool,
    pub first_name: String,
    pub username: String,
    pub first_name_enabled: bool,
    pub username_enabled: bool,
    pub channel_enabled: bool,
    pub custom_keys_enabled: bool,
    pub custom_keys: Vec<String>,
}

impl MentionKeywordsSettings {
    pub fn resolve(user: &MattermostUser) -> Self {
        let first_name = user.first_name.trim().to_string();
        let has_first_name = !first_name.is_empty();
        let username = user.username.trim().to_string();
        let at_username = format!("@{username}");

        let first_name_enabled = user
            .notify_props
            .get("first_name")
            .is_some_and(|v| v == "true");
        let channel_enabled = user
            .notify_props
            .get("channel")
            .is_some_and(|v| v == "true");

        let parsed_keys = user
            .notify_props
            .get("mention_keys")
            .map(|raw| parse_keyword_list(raw))
            .unwrap_or_default();

        let username_enabled = !username.is_empty()
            && parsed_keys
                .iter()
                .any(|k| k.eq_ignore_ascii_case(&username) || k.eq_ignore_ascii_case(&at_username));

        let custom_keys: Vec<String> = parsed_keys
            .into_iter()
            .filter(|k| {
                username.is_empty()
                    || (!k.eq_ignore_ascii_case(&username) && !k.eq_ignore_ascii_case(&at_username))
            })
            .collect();

        let custom_keys_enabled = !custom_keys.is_empty();

        Self {
            has_first_name,
            first_name,
            username,
            first_name_enabled,
            username_enabled,
            channel_enabled,
            custom_keys_enabled,
            custom_keys,
        }
    }

    pub fn collapsed_summary(&self) -> String {
        let mut quoted = Vec::new();
        if !self.username.is_empty() {
            quoted.push(format!("\"@{}\"", self.username));
        }
        if self.has_first_name && self.first_name_enabled {
            quoted.push(format!("\"{}\"", self.first_name));
        }
        if self.channel_enabled {
            quoted.push("\"@channel\"".to_string());
            quoted.push("\"@all\"".to_string());
            quoted.push("\"@here\"".to_string());
        }
        if self.custom_keys_enabled {
            for key in &self.custom_keys {
                quoted.push(format!("\"{key}\""));
            }
        }
        if quoted.is_empty() {
            "None".to_string()
        } else {
            quoted.join(", ")
        }
    }

    pub fn to_draft(&self) -> MentionKeywordsDraft {
        MentionKeywordsDraft {
            first_name_enabled: self.first_name_enabled,
            username_enabled: self.username_enabled,
            channel_enabled: self.channel_enabled,
            custom_keys_enabled: self.custom_keys_enabled,
            custom_keys_input: self.custom_keys.join(", "),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionKeywordsDraft {
    pub first_name_enabled: bool,
    pub username_enabled: bool,
    pub channel_enabled: bool,
    pub custom_keys_enabled: bool,
    pub custom_keys_input: String,
}

impl MentionKeywordsDraft {
    pub fn to_notify_props_updates(
        &self,
        user: &MattermostUser,
    ) -> Result<Vec<(String, String)>, String> {
        let username = user.username.trim();
        let at_username = format!("@{username}");

        let mut mention_keys: Vec<String> = Vec::new();
        if self.username_enabled && !username.is_empty() {
            mention_keys.push(username.to_string());
        }
        if self.custom_keys_enabled {
            for key in parse_keyword_list(&self.custom_keys_input) {
                if !username.is_empty()
                    && (key.eq_ignore_ascii_case(username)
                        || key.eq_ignore_ascii_case(&at_username))
                {
                    continue;
                }
                if !mention_keys.iter().any(|k| k.eq_ignore_ascii_case(&key)) {
                    mention_keys.push(key);
                }
            }
        }

        if mention_keys.len() > MAX_MENTION_KEYS {
            return Err(format!(
                "Mention keywords cannot exceed {MAX_MENTION_KEYS} keys."
            ));
        }

        let joined = mention_keys.join(",");
        if joined.len() > MAX_MENTION_KEYS_BYTES {
            return Err(format!(
                "Mention keywords cannot exceed {MAX_MENTION_KEYS_BYTES} bytes."
            ));
        }

        let first_name_val = if !user.first_name.trim().is_empty() && self.first_name_enabled {
            "true"
        } else {
            "false"
        };
        let channel_val = if self.channel_enabled {
            "true"
        } else {
            "false"
        };

        Ok(vec![
            ("first_name".to_string(), first_name_val.to_string()),
            ("channel".to_string(), channel_val.to_string()),
            ("mention_keys".to_string(), joined),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightKeywordsSettings {
    pub visibility: HighlightKeywordsVisibility,
    pub keys: Vec<String>,
}

impl HighlightKeywordsSettings {
    pub fn resolve(
        user: &MattermostUser,
        config: &ServerClientConfig,
        license: &ClientLicense,
    ) -> Self {
        let visibility = resolve_highlight_keywords_visibility(config, license);
        let keys = user
            .notify_props
            .get("highlight_keys")
            .map(|raw| parse_keyword_list(raw))
            .unwrap_or_default();
        Self { visibility, keys }
    }

    pub fn collapsed_summary(&self) -> String {
        if self.keys.is_empty() {
            "None".to_string()
        } else {
            self.keys.join(", ")
        }
    }

    pub fn to_draft(&self) -> HighlightKeywordsDraft {
        HighlightKeywordsDraft {
            keys_input: self.keys.join(", "),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightKeywordsDraft {
    pub keys_input: String,
}

impl HighlightKeywordsDraft {
    pub fn to_notify_props_updates(&self) -> Vec<(String, String)> {
        let joined = parse_keyword_list(&self.keys_input).join(",");
        vec![("highlight_keys".to_string(), joined)]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopNotifyLevel {
    All,
    Mention,
    None,
}

impl DesktopNotifyLevel {
    pub const ALL_OPTIONS: [Self; 3] = [Self::All, Self::Mention, Self::None];

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "mention" => Some(Self::Mention),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Mention => "mention",
            Self::None => "none",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All new messages",
            Self::Mention => "Mentions, direct messages, and group messages",
            Self::None => "Nothing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadNotifyLevel {
    All,
    Mention,
}

impl ThreadNotifyLevel {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "mention" => Some(Self::Mention),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Mention => "mention",
        }
    }

    pub fn is_all(self) -> bool {
        self == Self::All
    }

    pub fn from_bool(all: bool) -> Self {
        if all { Self::All } else { Self::Mention }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushStatusLevel {
    Online,
    Away,
    Offline,
}

impl PushStatusLevel {
    pub const ALL_OPTIONS: [Self; 3] = [Self::Online, Self::Away, Self::Offline];

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "online" => Some(Self::Online),
            "away" => Some(Self::Away),
            "offline" => Some(Self::Offline),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Away => "away",
            Self::Offline => "offline",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "Online, away, or offline",
            Self::Away => "Away or offline",
            Self::Offline => "Offline",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyNotificationLevel {
    Any,
    Root,
    Never,
}

impl ReplyNotificationLevel {
    pub fn from_prop(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("any") => Self::Any,
            Some("root") => Self::Root,
            _ => Self::Never,
        }
    }

    pub fn as_prop(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Root => "root",
            Self::Never => "never",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => {
                "Trigger notifications on messages in reply threads that I start or participate in"
            }
            Self::Root => "Trigger notifications on messages in threads that I start",
            Self::Never => {
                "Do not trigger notifications on messages in reply threads unless I'm mentioned"
            }
        }
    }
}

pub fn normalize_email_interval(
    email_enabled: bool,
    enable_email_batching: bool,
    raw_interval: Option<&str>,
) -> u64 {
    if !email_enabled {
        return EMAIL_INTERVAL_NEVER;
    }
    if !enable_email_batching {
        return EMAIL_INTERVAL_IMMEDIATE;
    }
    match raw_interval.and_then(|s| s.trim().parse::<u64>().ok()) {
        Some(EMAIL_INTERVAL_IMMEDIATE) | Some(EMAIL_INTERVAL_NEVER) => EMAIL_INTERVAL_IMMEDIATE,
        Some(EMAIL_INTERVAL_FIFTEEN_MINUTES) => EMAIL_INTERVAL_FIFTEEN_MINUTES,
        Some(EMAIL_INTERVAL_HOUR) => EMAIL_INTERVAL_HOUR,
        _ => EMAIL_INTERVAL_FIFTEEN_MINUTES,
    }
}

pub fn are_desktop_and_mobile_settings_different(
    notify_props: &HashMap<String, String>,
    crt_enabled: bool,
) -> bool {
    let desktop = notify_props
        .get("desktop")
        .and_then(|v| DesktopNotifyLevel::parse(v));
    let push = notify_props
        .get("push")
        .and_then(|v| DesktopNotifyLevel::parse(v));
    let desktop_threads = notify_props
        .get("desktop_threads")
        .and_then(|v| ThreadNotifyLevel::parse(v));
    let push_threads = notify_props
        .get("push_threads")
        .and_then(|v| ThreadNotifyLevel::parse(v));

    match (desktop, push, desktop_threads, push_threads) {
        (Some(d), Some(p), Some(dt), Some(pt)) => d != p || (crt_enabled && dt != pt),
        _ => true,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationSettings {
    pub desktop: DesktopNotifyLevel,
    pub desktop_threads: ThreadNotifyLevel,
    pub push: DesktopNotifyLevel,
    pub push_threads: ThreadNotifyLevel,
    pub push_status: PushStatusLevel,
    pub different_mobile: bool,
    pub send_push_notifications: bool,
    pub crt_enabled: bool,
    pub desktop_sound: bool,
    pub desktop_notification_sound: NotificationSound,
    pub send_email_notifications: bool,
    pub enable_email_batching: bool,
    pub email_enabled: bool,
    pub email_interval: u64,
    pub email_threads: bool,
    pub channel_mention_auto_follow_threads: bool,
    pub comments: ReplyNotificationLevel,
    pub show_automatic_replies: bool,
    pub auto_responder_active: bool,
    pub auto_responder_message: String,
}

impl NotificationSettings {
    pub fn resolve(
        notify_props: &HashMap<String, String>,
        preferences: &[Preference],
        server_config: &ServerClientConfig,
        crt_enabled: bool,
    ) -> Self {
        let desktop = notify_props
            .get("desktop")
            .and_then(|v| DesktopNotifyLevel::parse(v))
            .unwrap_or(DesktopNotifyLevel::Mention);
        let desktop_threads = notify_props
            .get("desktop_threads")
            .and_then(|v| ThreadNotifyLevel::parse(v))
            .unwrap_or(ThreadNotifyLevel::All);
        let push = notify_props
            .get("push")
            .and_then(|v| DesktopNotifyLevel::parse(v))
            .unwrap_or(DesktopNotifyLevel::Mention);
        let push_threads = notify_props
            .get("push_threads")
            .and_then(|v| ThreadNotifyLevel::parse(v))
            .unwrap_or(ThreadNotifyLevel::All);
        let push_status = notify_props
            .get("push_status")
            .and_then(|v| PushStatusLevel::parse(v))
            .unwrap_or(PushStatusLevel::Away);
        let different_mobile = are_desktop_and_mobile_settings_different(notify_props, crt_enabled);
        let send_push_notifications = server_config
            .send_push_notifications
            .trim()
            .eq_ignore_ascii_case("true");
        let desktop_sound = notify_props
            .get("desktop_sound")
            .map(|v| !v.trim().eq_ignore_ascii_case("false"))
            .unwrap_or(true);
        let desktop_notification_sound = NotificationSound::from_str_or_default(
            notify_props
                .get("desktop_notification_sound")
                .map(String::as_str)
                .unwrap_or("default"),
        );
        let send_email_notifications = server_config.send_email_notifications == "true";
        let enable_email_batching = server_config.enable_email_batching == "true";
        let email_enabled = notify_props
            .get("email")
            .map(|v| v != "false")
            .unwrap_or(true);
        let raw_interval =
            find_preference(preferences, NOTIFICATIONS_CATEGORY, PREF_EMAIL_INTERVAL);
        let email_interval =
            normalize_email_interval(email_enabled, enable_email_batching, raw_interval);
        let email_threads = notify_props
            .get("email_threads")
            .map(|v| v != "mention")
            .unwrap_or(true);
        let channel_mention_auto_follow_threads = notify_props
            .get("channel_mention_auto_follow_threads")
            .map(|v| v != "false")
            .unwrap_or(true);
        let comments =
            ReplyNotificationLevel::from_prop(notify_props.get("comments").map(String::as_str));
        let show_automatic_replies = server_config.experimental_enable_automatic_replies == "true";
        let auto_responder_active = notify_props
            .get("auto_responder_active")
            .map(|v| v == "true")
            .unwrap_or(false);
        let auto_responder_message = notify_props
            .get("auto_responder_message")
            .filter(|v| !v.is_empty())
            .cloned()
            .unwrap_or_else(|| DEFAULT_AUTO_RESPONDER_MESSAGE.to_string());

        Self {
            desktop,
            desktop_threads,
            push,
            push_threads,
            push_status,
            different_mobile,
            send_push_notifications,
            crt_enabled,
            desktop_sound,
            desktop_notification_sound,
            send_email_notifications,
            enable_email_batching,
            email_enabled,
            email_interval,
            email_threads,
            channel_mention_auto_follow_threads,
            comments,
            show_automatic_replies,
            auto_responder_active,
            auto_responder_message,
        }
    }

    pub fn desktop_and_mobile_summary(&self) -> String {
        if !self.send_push_notifications {
            return self.desktop.label().to_string();
        }

        match (self.desktop, self.push) {
            (DesktopNotifyLevel::All, DesktopNotifyLevel::All) => "All new messages".to_string(),
            (DesktopNotifyLevel::Mention, DesktopNotifyLevel::Mention) => {
                "Mentions, direct messages, and group messages".to_string()
            }
            (DesktopNotifyLevel::None, DesktopNotifyLevel::None) => "Nothing".to_string(),
            (DesktopNotifyLevel::All, DesktopNotifyLevel::Mention) => {
                "All new messages on desktop; mentions, direct messages, and group messages on mobile"
                    .to_string()
            }
            (DesktopNotifyLevel::All, DesktopNotifyLevel::None) => {
                "All new messages on desktop; nothing on mobile".to_string()
            }
            (DesktopNotifyLevel::Mention, DesktopNotifyLevel::All) => {
                "Mentions, direct messages, and group messages on desktop; all new messages on mobile"
                    .to_string()
            }
            (DesktopNotifyLevel::Mention, DesktopNotifyLevel::None) => {
                "Mentions, direct messages, and group messages on desktop; nothing on mobile"
                    .to_string()
            }
            (DesktopNotifyLevel::None, DesktopNotifyLevel::All) => {
                "Nothing on desktop; all new messages on mobile".to_string()
            }
            (DesktopNotifyLevel::None, DesktopNotifyLevel::Mention) => {
                "Nothing on desktop; mentions, direct messages, and group messages on mobile"
                    .to_string()
            }
        }
    }

    pub fn desktop_sounds_summary(&self) -> String {
        if self.desktop_sound {
            format!(
                "\"{}\" for messages",
                self.desktop_notification_sound.as_str()
            )
        } else {
            "No sound".to_string()
        }
    }

    pub fn show_reply_notifications(&self) -> bool {
        !self.crt_enabled
    }

    pub fn can_edit(&self, section: NotificationSection) -> bool {
        match section {
            NotificationSection::DesktopAndMobile => true,
            NotificationSection::DesktopSounds => true,
            NotificationSection::Email => true,
            NotificationSection::AutoFollowChannelMentions => true,
            NotificationSection::MentionKeywords => true,
            NotificationSection::HighlightKeywords => true,
            NotificationSection::ReplyNotifications => self.show_reply_notifications(),
            NotificationSection::AutomaticReplies => self.show_automatic_replies,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopAndMobileDraft {
    pub desktop: DesktopNotifyLevel,
    pub desktop_threads: ThreadNotifyLevel,
    pub different_mobile: bool,
    pub push: DesktopNotifyLevel,
    pub push_threads: ThreadNotifyLevel,
    pub push_status: PushStatusLevel,
}

impl DesktopAndMobileDraft {
    pub fn from_resolved(resolved: &NotificationSettings) -> Self {
        Self {
            desktop: resolved.desktop,
            desktop_threads: resolved.desktop_threads,
            different_mobile: resolved.different_mobile,
            push: resolved.push,
            push_threads: resolved.push_threads,
            push_status: resolved.push_status,
        }
    }

    pub fn effective_push(&self) -> DesktopNotifyLevel {
        if self.different_mobile {
            self.push
        } else {
            self.desktop
        }
    }

    pub fn to_notify_props_updates(&self) -> Vec<(String, String)> {
        let (push, push_threads) = if self.different_mobile {
            (self.push, self.push_threads)
        } else {
            (self.desktop, self.desktop_threads)
        };
        vec![
            ("desktop".to_string(), self.desktop.as_str().to_string()),
            (
                "desktop_threads".to_string(),
                self.desktop_threads.as_str().to_string(),
            ),
            ("push".to_string(), push.as_str().to_string()),
            (
                "push_threads".to_string(),
                push_threads.as_str().to_string(),
            ),
            (
                "push_status".to_string(),
                self.push_status.as_str().to_string(),
            ),
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopSoundsDraft {
    pub desktop_sound: bool,
    pub desktop_notification_sound: NotificationSound,
}

impl DesktopSoundsDraft {
    pub fn from_resolved(resolved: &NotificationSettings) -> Self {
        Self {
            desktop_sound: resolved.desktop_sound,
            desktop_notification_sound: resolved.desktop_notification_sound,
        }
    }

    pub fn to_notify_props_updates(&self) -> Vec<(String, String)> {
        vec![
            (
                "desktop_sound".to_string(),
                if self.desktop_sound { "true" } else { "false" }.to_string(),
            ),
            (
                "desktop_notification_sound".to_string(),
                self.desktop_notification_sound.as_str().to_string(),
            ),
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationSectionDraft {
    DesktopAndMobile(DesktopAndMobileDraft),
    DesktopSounds(DesktopSoundsDraft),
    Email { interval: u64, email_threads: bool },
    AutoFollowChannelMentions(bool),
    MentionKeywords(MentionKeywordsDraft),
    HighlightKeywords(HighlightKeywordsDraft),
    ReplyNotifications(ReplyNotificationLevel),
    AutomaticReplies { active: bool, message: String },
}

impl NotificationSectionDraft {
    pub fn section(&self) -> NotificationSection {
        match self {
            Self::DesktopAndMobile(_) => NotificationSection::DesktopAndMobile,
            Self::DesktopSounds(_) => NotificationSection::DesktopSounds,
            Self::Email { .. } => NotificationSection::Email,
            Self::AutoFollowChannelMentions(_) => NotificationSection::AutoFollowChannelMentions,
            Self::MentionKeywords(_) => NotificationSection::MentionKeywords,
            Self::HighlightKeywords(_) => NotificationSection::HighlightKeywords,
            Self::ReplyNotifications(_) => NotificationSection::ReplyNotifications,
            Self::AutomaticReplies { .. } => NotificationSection::AutomaticReplies,
        }
    }

    pub fn to_notify_props_updates(
        &self,
        user: &MattermostUser,
    ) -> Result<Vec<(String, String)>, String> {
        match self {
            Self::DesktopAndMobile(d) => Ok(d.to_notify_props_updates()),
            Self::DesktopSounds(d) => Ok(d.to_notify_props_updates()),
            Self::MentionKeywords(d) => d.to_notify_props_updates(user),
            Self::HighlightKeywords(d) => Ok(d.to_notify_props_updates()),
            Self::Email { .. } => Ok(Vec::new()),
            Self::AutoFollowChannelMentions(enabled) => Ok(vec![(
                "channel_mention_auto_follow_threads".to_string(),
                if *enabled { "true" } else { "false" }.to_string(),
            )]),
            Self::ReplyNotifications(level) => {
                Ok(vec![("comments".to_string(), level.as_prop().to_string())])
            }
            Self::AutomaticReplies { active, message } => {
                let final_message = if message.trim().is_empty() {
                    DEFAULT_AUTO_RESPONDER_MESSAGE.to_string()
                } else {
                    message.clone()
                };
                Ok(vec![
                    (
                        "auto_responder_active".to_string(),
                        if *active { "true" } else { "false" }.to_string(),
                    ),
                    ("auto_responder_message".to_string(), final_message),
                ])
            }
        }
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageDisplay {
    Clean,
    Compact,
}

impl MessageDisplay {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "clean" => Some(Self::Clean),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Compact => "compact",
        }
    }

    pub fn summary_label(self) -> &'static str {
        match self {
            Self::Clean => "Standard",
            Self::Compact => "Compact",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelDisplayMode {
    Full,
    Centered,
}

impl ChannelDisplayMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "full" => Some(Self::Full),
            "centered" => Some(Self::Centered),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Centered => "centered",
        }
    }

    pub fn summary_label(self) -> &'static str {
        match self {
            Self::Full => "Full width",
            Self::Centered => "Fixed width, centered",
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
    pub user_timezone: UserTimezone,
    pub timezone: jiff::tz::TimeZone,
    pub collapse_category_with_unreads: bool,
    pub message_display: MessageDisplay,
    pub colorize_usernames: bool,
    pub channel_display_mode: ChannelDisplayMode,
    pub collapse_previews: bool,
    pub availability_status_on_posts: bool,
    pub click_to_reply: bool,
    pub one_click_reactions_enabled: bool,
    pub emoji_picker_enabled: bool,
    pub render_emoticons_as_emoji: bool,
}

pub fn system_iana_timezone() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .map(str::to_string)
        .unwrap_or_default()
}

pub fn resolve_timezone(
    user_tz: &UserTimezone,
    system_tz: &jiff::tz::TimeZone,
) -> jiff::tz::TimeZone {
    if !user_tz.uses_automatic() {
        let manual = user_tz.manual_timezone.trim();
        if !manual.is_empty()
            && let Ok(tz) = jiff::tz::TimeZone::get(manual)
        {
            return tz;
        }
    }
    system_tz.clone()
}

pub fn available_iana_timezones() -> &'static [String] {
    static ZONES: OnceLock<Vec<String>> = OnceLock::new();
    ZONES.get_or_init(|| {
        let mut zones: Vec<String> = jiff::tz::db()
            .available()
            .map(|name| name.as_str().to_string())
            .collect();
        zones.sort();
        zones.dedup();
        zones
    })
}

pub fn filter_iana_timezones(query: &str, limit: usize) -> Vec<&'static str> {
    let zones = available_iana_timezones();
    let normalized = query.trim().to_ascii_lowercase().replace(' ', "_");
    if normalized.is_empty() {
        return zones.iter().take(limit).map(String::as_str).collect();
    }

    let mut prefix_matches: Vec<&'static str> = Vec::new();
    let mut substring_matches: Vec<&'static str> = Vec::new();

    for zone in zones {
        let lower = zone.to_ascii_lowercase();
        if let Some(city) = lower.rsplit('/').next()
            && city.starts_with(&normalized)
        {
            prefix_matches.push(zone.as_str());
        } else if lower.starts_with(&normalized) {
            prefix_matches.push(zone.as_str());
        } else if lower.contains(&normalized) {
            substring_matches.push(zone.as_str());
        }
    }

    prefix_matches.extend(substring_matches);
    prefix_matches.truncate(limit);
    prefix_matches
}

fn pref_bool_in_category(
    preferences: &[Preference],
    category: &str,
    key: &str,
    default: bool,
) -> bool {
    match find_preference(preferences, category, key) {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn pref_bool(preferences: &[Preference], key: &str, default: bool) -> bool {
    pref_bool_in_category(preferences, DISPLAY_SETTINGS_CATEGORY, key, default)
}

fn bool_str(enabled: bool) -> &'static str {
    if enabled { "true" } else { "false" }
}

impl DisplaySettings {
    pub fn resolve(
        preferences: &[Preference],
        user_timezone: &UserTimezone,
        config: &ServerClientConfig,
        license: &ClientLicense,
    ) -> Self {
        let system_tz = jiff::tz::TimeZone::system();
        Self::resolve_with_system_tz(preferences, user_timezone, config, license, &system_tz)
    }

    pub fn resolve_with_system_tz(
        preferences: &[Preference],
        user_timezone: &UserTimezone,
        config: &ServerClientConfig,
        license: &ClientLicense,
        system_tz: &jiff::tz::TimeZone,
    ) -> Self {
        let crt_policy = CollapsedThreadsPolicy::from_config(&config.collapsed_threads);
        let show_collapsed_reply_threads = crt_policy.allows_user_preference();
        let collapsed_reply_threads = match crt_policy {
            CollapsedThreadsPolicy::Disabled => false,
            CollapsedThreadsPolicy::AlwaysOn => true,
            CollapsedThreadsPolicy::DefaultOn => match find_preference(
                preferences,
                DISPLAY_SETTINGS_CATEGORY,
                PREF_COLLAPSED_REPLY_THREADS,
            ) {
                Some("off" | "false") => false,
                Some("on" | "true") => true,
                _ => true,
            },
            CollapsedThreadsPolicy::DefaultOff => matches!(
                find_preference(
                    preferences,
                    DISPLAY_SETTINGS_CATEGORY,
                    PREF_COLLAPSED_REPLY_THREADS,
                ),
                Some("on" | "true")
            ),
        };

        let use_military_time = pref_bool(preferences, PREF_USE_MILITARY_TIME, false);

        let server_name_default = TeammateNameDisplay::parse(&config.teammate_name_display)
            .unwrap_or(TeammateNameDisplay::Username);
        let teammate_name_display_locked = config.lock_teammate_name_display == "true"
            && license.lock_teammate_name_display == "true";
        let teammate_name_display = if teammate_name_display_locked {
            server_name_default
        } else {
            find_preference(preferences, DISPLAY_SETTINGS_CATEGORY, PREF_NAME_FORMAT)
                .and_then(TeammateNameDisplay::parse)
                .unwrap_or(server_name_default)
        };

        let timezone = resolve_timezone(user_timezone, system_tz);
        let collapse_category_with_unreads =
            pref_bool(preferences, PREF_COLLAPSE_CATEGORY_WITH_UNREADS, false);
        let collapse_previews = pref_bool(preferences, PREF_COLLAPSE_PREVIEWS, false);
        let availability_status_on_posts =
            pref_bool(preferences, PREF_AVAILABILITY_STATUS_ON_POSTS, true);
        let click_to_reply = pref_bool(preferences, PREF_CLICK_TO_REPLY, true);
        let one_click_reactions_enabled =
            pref_bool(preferences, PREF_ONE_CLICK_REACTIONS_ENABLED, true);
        let emoji_picker_enabled = !matches!(
            config
                .enable_emoji_picker
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "false" | "off" | "0"
        );
        let render_emoticons_as_emoji =
            pref_bool(preferences, PREF_RENDER_EMOTICONS_AS_EMOJI, true);

        let message_display =
            find_preference(preferences, DISPLAY_SETTINGS_CATEGORY, PREF_MESSAGE_DISPLAY)
                .and_then(MessageDisplay::parse)
                .unwrap_or(MessageDisplay::Clean);
        let colorize_usernames = pref_bool(preferences, PREF_COLORIZE_USERNAMES, true);
        let channel_display_mode = find_preference(
            preferences,
            DISPLAY_SETTINGS_CATEGORY,
            PREF_CHANNEL_DISPLAY_MODE,
        )
        .and_then(ChannelDisplayMode::parse)
        .unwrap_or(ChannelDisplayMode::Full);

        Self {
            collapsed_reply_threads,
            show_collapsed_reply_threads,
            use_military_time,
            teammate_name_display,
            teammate_name_display_locked,
            user_timezone: user_timezone.clone(),
            timezone,
            collapse_category_with_unreads,
            message_display,
            colorize_usernames,
            channel_display_mode,
            collapse_previews,
            availability_status_on_posts,
            click_to_reply,
            one_click_reactions_enabled,
            emoji_picker_enabled,
            render_emoticons_as_emoji,
        }
    }

    pub fn can_edit(&self, section: DisplaySection) -> bool {
        match section {
            DisplaySection::ThreadedDiscussions => self.show_collapsed_reply_threads,
            DisplaySection::ClockDisplay
            | DisplaySection::Timezone
            | DisplaySection::CollapseCategoryWithUnreads
            | DisplaySection::MessageDisplay
            | DisplaySection::ChannelDisplay
            | DisplaySection::CollapsePreviews
            | DisplaySection::AvailabilityStatusOnPosts
            | DisplaySection::ClickToOpenThreads
            | DisplaySection::RenderEmoticonsAsEmoji => true,
            DisplaySection::TeammateNameDisplay => !self.teammate_name_display_locked,
            DisplaySection::QuickReactions => self.emoji_picker_enabled,
        }
    }

    pub fn quick_reactions_active(&self) -> bool {
        self.emoji_picker_enabled && self.one_click_reactions_enabled
    }

    pub fn is_compact(&self) -> bool {
        self.message_display == MessageDisplay::Compact
    }

    pub fn colorizes_usernames(&self) -> bool {
        self.is_compact() && self.colorize_usernames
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

    pub fn collapse_category_with_unreads_summary(&self) -> &'static str {
        if self.collapse_category_with_unreads {
            "On"
        } else {
            "Off"
        }
    }

    pub fn message_display_summary(&self) -> &'static str {
        self.message_display.summary_label()
    }

    pub fn channel_display_mode_summary(&self) -> &'static str {
        self.channel_display_mode.summary_label()
    }

    pub fn collapse_previews_summary(&self) -> &'static str {
        if self.collapse_previews {
            "Collapsed"
        } else {
            "Expanded"
        }
    }

    pub fn timezone_summary(&self) -> String {
        let iana = self.timezone.iana_name();
        if self.user_timezone.uses_automatic() {
            match iana {
                Some(name) => format!("{name} (Automatic)"),
                None => "System timezone (Automatic)".to_string(),
            }
        } else {
            let manual = self.user_timezone.manual_timezone.trim();
            if !manual.is_empty() {
                manual.to_string()
            } else {
                iana.unwrap_or("System timezone").to_string()
            }
        }
    }

    pub fn availability_status_on_posts_summary(&self) -> &'static str {
        if self.availability_status_on_posts {
            "On"
        } else {
            "Off"
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarSettings {
    pub show_unread_section: bool,
    pub limit_visible_dms_gms: usize,
}

impl SidebarSettings {
    pub fn resolve(preferences: &[Preference], config: &ServerClientConfig) -> Self {
        Self {
            show_unread_section: resolve_group_unread_channels(preferences, config),
            limit_visible_dms_gms: visible_dm_limit(preferences),
        }
    }

    pub fn group_unread_channels_summary(&self) -> &'static str {
        if self.show_unread_section {
            "On"
        } else {
            "Off"
        }
    }

    pub fn format_dm_limit_label(limit: usize) -> String {
        if limit == HIGHEST_DM_SHOW_COUNT {
            "All".to_string()
        } else {
            limit.to_string()
        }
    }

    pub fn limit_visible_dms_gms_summary(&self) -> String {
        Self::format_dm_limit_label(self.limit_visible_dms_gms)
    }

    pub fn limit_visible_dms_gms_options(&self) -> Vec<(usize, String)> {
        let mut options: Vec<(usize, String)> = STANDARD_DM_LIMITS
            .iter()
            .map(|&v| (v, Self::format_dm_limit_label(v)))
            .collect();
        if !STANDARD_DM_LIMITS.contains(&self.limit_visible_dms_gms) {
            options.push((
                self.limit_visible_dms_gms,
                Self::format_dm_limit_label(self.limit_visible_dms_gms),
            ));
        }
        options
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOnCtrlEnterMode {
    On,
    CodeBlocksOnly,
    Off,
}

impl SendOnCtrlEnterMode {
    pub fn summary_label(self) -> &'static str {
        match self {
            Self::On => "On for all messages",
            Self::CodeBlocksOnly => "On only for code blocks starting with ```",
            Self::Off => "Off",
        }
    }

    pub fn to_pref_values(self) -> (&'static str, &'static str) {
        match self {
            Self::On => ("true", "true"),
            Self::CodeBlocksOnly => ("false", "true"),
            Self::Off => ("false", "false"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreadScrollPosition {
    StartFromLeftOff,
    StartFromNewest,
}

impl UnreadScrollPosition {
    pub fn from_pref_value(value: &str) -> Self {
        match value.trim() {
            "start_from_newest" => Self::StartFromNewest,
            _ => Self::StartFromLeftOff,
        }
    }

    pub fn summary_label(self) -> &'static str {
        match self {
            Self::StartFromLeftOff => "Start me where I left off",
            Self::StartFromNewest => "Start me at the newest message",
        }
    }

    pub fn to_pref_value(self) -> &'static str {
        match self {
            Self::StartFromLeftOff => "start_from_left_off",
            Self::StartFromNewest => "start_from_newest",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancedSettings {
    pub send_on_ctrl_enter: SendOnCtrlEnterMode,
    pub formatting: bool,
    pub join_leave: bool,
    pub unread_scroll_position: UnreadScrollPosition,
    pub show_deactivate_account: bool,
}

impl AdvancedSettings {
    #[cfg(test)]
    pub fn resolve(preferences: &[Preference], config: &ServerClientConfig) -> Self {
        Self::resolve_with_config(preferences, config, None)
    }

    pub fn resolve_with_config(
        preferences: &[Preference],
        config: &ServerClientConfig,
        user: Option<&MattermostUser>,
    ) -> Self {
        let send_all = pref_bool_in_category(
            preferences,
            ADVANCED_SETTINGS_CATEGORY,
            PREF_SEND_ON_CTRL_ENTER,
            false,
        );
        let code_blocks = pref_bool_in_category(
            preferences,
            ADVANCED_SETTINGS_CATEGORY,
            PREF_CODE_BLOCK_CTRL_ENTER,
            true,
        );
        let send_on_ctrl_enter = if send_all {
            SendOnCtrlEnterMode::On
        } else if code_blocks {
            SendOnCtrlEnterMode::CodeBlocksOnly
        } else {
            SendOnCtrlEnterMode::Off
        };
        let formatting = pref_bool_in_category(
            preferences,
            ADVANCED_SETTINGS_CATEGORY,
            PREF_FORMATTING,
            true,
        );
        let join_leave_default = if config
            .enable_join_leave_message_by_default
            .trim()
            .is_empty()
        {
            true
        } else {
            config.enable_join_leave_message_by_default == "true"
        };
        let join_leave = pref_bool_in_category(
            preferences,
            ADVANCED_SETTINGS_CATEGORY,
            PREF_JOIN_LEAVE,
            join_leave_default,
        );
        let unread_scroll_position = find_preference(
            preferences,
            ADVANCED_SETTINGS_CATEGORY,
            PREF_UNREAD_SCROLL_POSITION,
        )
        .map(UnreadScrollPosition::from_pref_value)
        .unwrap_or(UnreadScrollPosition::StartFromLeftOff);
        let show_deactivate_account = user.is_some_and(|u| u.auth_service.trim().is_empty())
            && config
                .enable_user_deactivation
                .trim()
                .eq_ignore_ascii_case("true");
        Self {
            send_on_ctrl_enter,
            formatting,
            join_leave,
            unread_scroll_position,
            show_deactivate_account,
        }
    }

    pub fn send_on_ctrl_enter_summary(&self) -> &'static str {
        self.send_on_ctrl_enter.summary_label()
    }

    pub fn formatting_summary(&self) -> &'static str {
        if self.formatting { "On" } else { "Off" }
    }

    pub fn join_leave_summary(&self) -> &'static str {
        if self.join_leave { "On" } else { "Off" }
    }

    pub fn unread_scroll_position_summary(&self) -> &'static str {
        self.unread_scroll_position.summary_label()
    }

    pub fn unread_scroll_position_title() -> &'static str {
        "Scroll position when viewing an unread channel"
    }

    pub fn send_on_ctrl_enter_title() -> &'static str {
        if cfg!(target_os = "macos") {
            "Send Messages on ⌘+ENTER"
        } else {
            "Send Messages on CTRL+ENTER"
        }
    }

    pub fn send_on_ctrl_enter_help() -> &'static str {
        if cfg!(target_os = "macos") {
            "When enabled, ⌘ + ENTER will send the message and ENTER inserts a new line."
        } else {
            "When enabled, CTRL + ENTER will send the message and ENTER inserts a new line."
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdvancedSectionDraft {
    SendOnCtrlEnter(SendOnCtrlEnterMode),
    Formatting(bool),
    JoinLeave(bool),
    UnreadScrollPosition(UnreadScrollPosition),
}

impl AdvancedSectionDraft {
    pub fn section(&self) -> AdvancedSection {
        match self {
            Self::SendOnCtrlEnter(_) => AdvancedSection::SendOnCtrlEnter,
            Self::Formatting(_) => AdvancedSection::Formatting,
            Self::JoinLeave(_) => AdvancedSection::JoinLeave,
            Self::UnreadScrollPosition(_) => AdvancedSection::UnreadScrollPosition,
        }
    }

    pub fn to_preferences(&self, user_id: &str) -> Vec<Preference> {
        match self {
            Self::SendOnCtrlEnter(mode) => {
                let (send_on_ctrl_enter, code_block_ctrl_enter) = mode.to_pref_values();
                vec![
                    Preference {
                        user_id: user_id.to_string(),
                        category: ADVANCED_SETTINGS_CATEGORY.to_string(),
                        name: PREF_SEND_ON_CTRL_ENTER.to_string(),
                        value: send_on_ctrl_enter.to_string(),
                    },
                    Preference {
                        user_id: user_id.to_string(),
                        category: ADVANCED_SETTINGS_CATEGORY.to_string(),
                        name: PREF_CODE_BLOCK_CTRL_ENTER.to_string(),
                        value: code_block_ctrl_enter.to_string(),
                    },
                ]
            }
            Self::Formatting(enabled) => vec![Preference {
                user_id: user_id.to_string(),
                category: ADVANCED_SETTINGS_CATEGORY.to_string(),
                name: PREF_FORMATTING.to_string(),
                value: enabled.to_string(),
            }],
            Self::JoinLeave(enabled) => vec![Preference {
                user_id: user_id.to_string(),
                category: ADVANCED_SETTINGS_CATEGORY.to_string(),
                name: PREF_JOIN_LEAVE.to_string(),
                value: enabled.to_string(),
            }],
            Self::UnreadScrollPosition(position) => {
                vec![Preference {
                    user_id: user_id.to_string(),
                    category: ADVANCED_SETTINGS_CATEGORY.to_string(),
                    name: PREF_UNREAD_SCROLL_POSITION.to_string(),
                    value: position.to_pref_value().to_string(),
                }]
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimezoneDraft {
    pub use_automatic: bool,
    pub automatic_timezone: String,
    pub manual_timezone: String,
}

impl TimezoneDraft {
    pub fn to_user_timezone(&self) -> UserTimezone {
        UserTimezone {
            use_automatic_timezone: if self.use_automatic {
                "true".to_string()
            } else {
                "false".to_string()
            },
            automatic_timezone: self.automatic_timezone.clone(),
            manual_timezone: self.manual_timezone.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplaySectionDraft {
    ThreadedDiscussions(bool),
    ClockDisplay(bool),
    TeammateNameDisplay(TeammateNameDisplay),
    Timezone(TimezoneDraft),
    CollapseCategoryWithUnreads(bool),
    MessageDisplay {
        compact: bool,
        colorize_usernames: bool,
    },
    ChannelDisplay(ChannelDisplayMode),
    CollapsePreviews(bool),
    AvailabilityStatusOnPosts(bool),
    ClickToOpenThreads(bool),
    QuickReactions(bool),
    RenderEmoticonsAsEmoji(bool),
}

impl DisplaySectionDraft {
    pub fn section(&self) -> DisplaySection {
        match self {
            Self::ThreadedDiscussions(_) => DisplaySection::ThreadedDiscussions,
            Self::ClockDisplay(_) => DisplaySection::ClockDisplay,
            Self::TeammateNameDisplay(_) => DisplaySection::TeammateNameDisplay,
            Self::Timezone(_) => DisplaySection::Timezone,
            Self::CollapseCategoryWithUnreads(_) => DisplaySection::CollapseCategoryWithUnreads,
            Self::MessageDisplay { .. } => DisplaySection::MessageDisplay,
            Self::ChannelDisplay(_) => DisplaySection::ChannelDisplay,
            Self::CollapsePreviews(_) => DisplaySection::CollapsePreviews,
            Self::AvailabilityStatusOnPosts(_) => DisplaySection::AvailabilityStatusOnPosts,
            Self::ClickToOpenThreads(_) => DisplaySection::ClickToOpenThreads,
            Self::QuickReactions(_) => DisplaySection::QuickReactions,
            Self::RenderEmoticonsAsEmoji(_) => DisplaySection::RenderEmoticonsAsEmoji,
        }
    }

    pub fn to_preferences(&self, user_id: &str) -> Option<Vec<Preference>> {
        match self {
            Self::MessageDisplay {
                compact,
                colorize_usernames,
            } => {
                return Some(vec![
                    Preference {
                        user_id: user_id.to_string(),
                        category: DISPLAY_SETTINGS_CATEGORY.to_string(),
                        name: PREF_MESSAGE_DISPLAY.to_string(),
                        value: if *compact {
                            MessageDisplay::Compact.as_str()
                        } else {
                            MessageDisplay::Clean.as_str()
                        }
                        .to_string(),
                    },
                    Preference {
                        user_id: user_id.to_string(),
                        category: DISPLAY_SETTINGS_CATEGORY.to_string(),
                        name: PREF_COLORIZE_USERNAMES.to_string(),
                        value: bool_str(*colorize_usernames).to_string(),
                    },
                ]);
            }
            Self::ChannelDisplay(mode) => {
                return Some(vec![Preference {
                    user_id: user_id.to_string(),
                    category: DISPLAY_SETTINGS_CATEGORY.to_string(),
                    name: PREF_CHANNEL_DISPLAY_MODE.to_string(),
                    value: mode.as_str().to_string(),
                }]);
            }
            _ => {}
        }

        let (name, value) = match self {
            Self::ThreadedDiscussions(enabled) => (
                PREF_COLLAPSED_REPLY_THREADS,
                if *enabled { "on" } else { "off" },
            ),
            Self::ClockDisplay(military) => (PREF_USE_MILITARY_TIME, bool_str(*military)),
            Self::TeammateNameDisplay(fmt) => (PREF_NAME_FORMAT, fmt.as_str()),
            Self::CollapsePreviews(collapsed) => (PREF_COLLAPSE_PREVIEWS, bool_str(*collapsed)),
            Self::CollapseCategoryWithUnreads(enabled) => {
                (PREF_COLLAPSE_CATEGORY_WITH_UNREADS, bool_str(*enabled))
            }
            Self::AvailabilityStatusOnPosts(enabled) => {
                (PREF_AVAILABILITY_STATUS_ON_POSTS, bool_str(*enabled))
            }
            Self::ClickToOpenThreads(enabled) => (PREF_CLICK_TO_REPLY, bool_str(*enabled)),
            Self::QuickReactions(enabled) => (PREF_ONE_CLICK_REACTIONS_ENABLED, bool_str(*enabled)),
            Self::RenderEmoticonsAsEmoji(enabled) => {
                (PREF_RENDER_EMOTICONS_AS_EMOJI, bool_str(*enabled))
            }
            Self::Timezone(_) | Self::MessageDisplay { .. } | Self::ChannelDisplay(_) => {
                return None;
            }
        };

        Some(vec![Preference {
            user_id: user_id.to_string(),
            category: DISPLAY_SETTINGS_CATEGORY.to_string(),
            name: name.to_string(),
            value: value.to_string(),
        }])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarSectionDraft {
    GroupUnreadChannels(bool),
    LimitVisibleDmsGms(usize),
}

impl SidebarSectionDraft {
    pub fn section(&self) -> SidebarSection {
        match self {
            Self::GroupUnreadChannels(_) => SidebarSection::GroupUnreadChannels,
            Self::LimitVisibleDmsGms(_) => SidebarSection::LimitVisibleDmsGms,
        }
    }

    pub fn to_preferences(&self, user_id: &str) -> Vec<Preference> {
        match self {
            Self::GroupUnreadChannels(enabled) => vec![Preference {
                user_id: user_id.to_string(),
                category: SIDEBAR_SETTINGS_CATEGORY.to_string(),
                name: PREF_SHOW_UNREAD_SECTION.to_string(),
                value: if *enabled { "true" } else { "false" }.to_string(),
            }],
            Self::LimitVisibleDmsGms(limit) => vec![Preference {
                user_id: user_id.to_string(),
                category: SIDEBAR_SETTINGS_CATEGORY.to_string(),
                name: PREF_LIMIT_VISIBLE_DMS_GMS.to_string(),
                value: limit.to_string(),
            }],
        }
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
    pub payload: Vec<Preference>,
    pub backup: Vec<PreferenceBackupEntry>,
}

pub fn apply_optimistic_preferences(
    preferences: &mut Vec<Preference>,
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

    PendingPreferenceSave { payload, backup }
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
pub struct PendingTimezoneSave {
    pub payload: UserTimezone,
    pub previous: UserTimezone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingNotifyPropsSave {
    pub updates: Vec<(String, String)>,
    pub previous_notify_props: std::collections::HashMap<String, String>,
    pub refresh_own_status: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEmailNotificationsSave {
    pub preference_save: Option<PendingPreferenceSave>,
    pub notify_props_save: PendingNotifyPropsSave,
}

pub fn execute_email_notifications_save<FPref, FNotify>(
    preference_payload: Option<&[Preference]>,
    notify_updates: &[(String, String)],
    mut save_prefs: FPref,
    mut patch_notify: FNotify,
) -> Result<MattermostUser, String>
where
    FPref: FnMut(&[Preference]) -> Result<(), String>,
    FNotify: FnMut(&[(String, String)]) -> Result<MattermostUser, String>,
{
    if let Some(prefs) = preference_payload
        && !prefs.is_empty()
    {
        save_prefs(prefs)?;
    }
    patch_notify(notify_updates)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingSettingsSave {
    Preferences(PendingPreferenceSave),
    Timezone(PendingTimezoneSave),
    NotifyProps(PendingNotifyPropsSave),
    EmailNotifications(PendingEmailNotificationsSave),
}

impl PendingSettingsSave {
    pub fn clears_image_preview_overrides(&self) -> bool {
        match self {
            Self::Preferences(pref_pending) => pref_pending.payload.iter().any(|p| {
                p.category == DISPLAY_SETTINGS_CATEGORY && p.name == PREF_COLLAPSE_PREVIEWS
            }),
            Self::Timezone(_) | Self::NotifyProps(_) | Self::EmailNotifications(_) => false,
        }
    }

    pub fn rollback(&self, preferences: &mut Vec<Preference>, user_timezone: &mut UserTimezone) {
        match self {
            Self::Preferences(pref_pending) => {
                rollback_preferences(preferences, pref_pending);
            }
            Self::Timezone(tz_pending) => {
                rollback_timezone(user_timezone, tz_pending);
            }
            Self::NotifyProps(_) | Self::EmailNotifications(_) => {}
        }
    }

    pub fn rollback_with_notify_props(
        &self,
        preferences: &mut Vec<Preference>,
        user_timezone: &mut UserTimezone,
        user_notify_props: &mut std::collections::HashMap<String, String>,
    ) {
        match self {
            Self::NotifyProps(np_pending) => {
                *user_notify_props = np_pending.previous_notify_props.clone();
            }
            Self::EmailNotifications(email_pending) => {
                if let Some(pref_pending) = &email_pending.preference_save {
                    rollback_preferences(preferences, pref_pending);
                }
                *user_notify_props = email_pending
                    .notify_props_save
                    .previous_notify_props
                    .clone();
            }
            other => other.rollback(preferences, user_timezone),
        }
    }
}

pub fn rollback_timezone(user_timezone: &mut UserTimezone, pending: &PendingTimezoneSave) {
    *user_timezone = pending.previous.clone();
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSettingsModalState {
    pub active_tab: UserSettingsTab,
    pub expanded_notification_section: Option<NotificationSection>,
    pub notification_draft: Option<NotificationSectionDraft>,
    pub expanded_section: Option<DisplaySection>,
    pub draft: Option<DisplaySectionDraft>,
    pub expanded_sidebar_section: Option<SidebarSection>,
    pub sidebar_draft: Option<SidebarSectionDraft>,
    pub expanded_advanced_section: Option<AdvancedSection>,
    pub advanced_draft: Option<AdvancedSectionDraft>,
    pub confirm_deactivate_account: bool,
    pub is_deactivating: bool,
    pub is_refreshing: bool,
    pub is_saving: bool,
    pub error: Option<String>,
}

impl UserSettingsModalState {
    pub fn open() -> Self {
        Self {
            active_tab: UserSettingsTab::Notifications,
            expanded_notification_section: None,
            notification_draft: None,
            expanded_section: None,
            draft: None,
            expanded_sidebar_section: None,
            sidebar_draft: None,
            expanded_advanced_section: None,
            advanced_draft: None,
            confirm_deactivate_account: false,
            is_deactivating: false,
            is_refreshing: true,
            is_saving: false,
            error: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.is_saving || self.is_deactivating
    }

    pub fn can_close(&self) -> bool {
        !self.is_busy()
    }

    pub fn finish_refresh(&mut self, error: Option<String>) {
        self.is_refreshing = false;
        if let Some(err) = error {
            self.error = Some(err);
        }
    }

    pub fn begin_edit(&mut self, section: DisplaySection, resolved: &DisplaySettings) -> bool {
        if self.is_busy() || !resolved.can_edit(section) {
            return false;
        }
        let draft = match section {
            DisplaySection::ThreadedDiscussions => {
                DisplaySectionDraft::ThreadedDiscussions(resolved.collapsed_reply_threads)
            }
            DisplaySection::ClockDisplay => {
                DisplaySectionDraft::ClockDisplay(resolved.use_military_time)
            }
            DisplaySection::TeammateNameDisplay => {
                DisplaySectionDraft::TeammateNameDisplay(resolved.teammate_name_display)
            }
            DisplaySection::CollapsePreviews => {
                DisplaySectionDraft::CollapsePreviews(resolved.collapse_previews)
            }
            DisplaySection::Timezone => {
                let detected = system_iana_timezone();
                let automatic_timezone = if detected.is_empty() {
                    resolved.user_timezone.automatic_timezone.clone()
                } else {
                    detected
                };
                let manual_timezone = if !resolved.user_timezone.manual_timezone.trim().is_empty() {
                    resolved.user_timezone.manual_timezone.clone()
                } else if let Some(iana) = resolved.timezone.iana_name() {
                    iana.to_string()
                } else {
                    "UTC".to_string()
                };
                DisplaySectionDraft::Timezone(TimezoneDraft {
                    use_automatic: resolved.user_timezone.uses_automatic(),
                    automatic_timezone,
                    manual_timezone,
                })
            }
            DisplaySection::CollapseCategoryWithUnreads => {
                DisplaySectionDraft::CollapseCategoryWithUnreads(
                    resolved.collapse_category_with_unreads,
                )
            }
            DisplaySection::MessageDisplay => DisplaySectionDraft::MessageDisplay {
                compact: resolved.message_display == MessageDisplay::Compact,
                colorize_usernames: resolved.colorize_usernames,
            },
            DisplaySection::ChannelDisplay => {
                DisplaySectionDraft::ChannelDisplay(resolved.channel_display_mode)
            }
            DisplaySection::AvailabilityStatusOnPosts => {
                DisplaySectionDraft::AvailabilityStatusOnPosts(
                    resolved.availability_status_on_posts,
                )
            }
            DisplaySection::ClickToOpenThreads => {
                DisplaySectionDraft::ClickToOpenThreads(resolved.click_to_reply)
            }
            DisplaySection::QuickReactions => {
                DisplaySectionDraft::QuickReactions(resolved.one_click_reactions_enabled)
            }
            DisplaySection::RenderEmoticonsAsEmoji => {
                DisplaySectionDraft::RenderEmoticonsAsEmoji(resolved.render_emoticons_as_emoji)
            }
        };

        self.set_draft(draft);
        true
    }

    pub fn begin_edit_sidebar(
        &mut self,
        section: SidebarSection,
        resolved: &SidebarSettings,
    ) -> bool {
        if self.is_busy() {
            return false;
        }
        let draft = match section {
            SidebarSection::GroupUnreadChannels => {
                SidebarSectionDraft::GroupUnreadChannels(resolved.show_unread_section)
            }
            SidebarSection::LimitVisibleDmsGms => {
                SidebarSectionDraft::LimitVisibleDmsGms(resolved.limit_visible_dms_gms)
            }
        };
        self.set_sidebar_draft(draft);
        true
    }

    pub fn set_draft(&mut self, draft: DisplaySectionDraft) {
        self.cancel_edit();
        self.expanded_section = Some(draft.section());
        self.draft = Some(draft);
    }

    pub fn set_sidebar_draft(&mut self, draft: SidebarSectionDraft) {
        self.cancel_edit();
        self.expanded_sidebar_section = Some(draft.section());
        self.sidebar_draft = Some(draft);
    }

    pub fn begin_edit_advanced(
        &mut self,
        section: AdvancedSection,
        resolved: &AdvancedSettings,
    ) -> bool {
        if self.is_busy()
            || (section == AdvancedSection::DeactivateAccount && !resolved.show_deactivate_account)
        {
            return false;
        }
        let draft = match section {
            AdvancedSection::SendOnCtrlEnter => Some(AdvancedSectionDraft::SendOnCtrlEnter(
                resolved.send_on_ctrl_enter,
            )),
            AdvancedSection::Formatting => {
                Some(AdvancedSectionDraft::Formatting(resolved.formatting))
            }
            AdvancedSection::JoinLeave => {
                Some(AdvancedSectionDraft::JoinLeave(resolved.join_leave))
            }
            AdvancedSection::UnreadScrollPosition => Some(
                AdvancedSectionDraft::UnreadScrollPosition(resolved.unread_scroll_position),
            ),
            AdvancedSection::DeactivateAccount => None,
        };
        if let Some(draft) = draft {
            self.set_advanced_draft(draft);
        } else {
            self.cancel_edit();
            self.expanded_advanced_section = Some(section);
        }
        true
    }

    pub fn begin_edit_notification(
        &mut self,
        section: NotificationSection,
        resolved: &NotificationSettings,
    ) -> bool {
        if self.is_busy() || !resolved.can_edit(section) {
            return false;
        }
        if section == NotificationSection::Email && !resolved.send_email_notifications {
            self.cancel_edit();
            self.expanded_notification_section = Some(NotificationSection::Email);
            return true;
        }
        let draft = match section {
            NotificationSection::DesktopAndMobile => NotificationSectionDraft::DesktopAndMobile(
                DesktopAndMobileDraft::from_resolved(resolved),
            ),
            NotificationSection::DesktopSounds => {
                NotificationSectionDraft::DesktopSounds(DesktopSoundsDraft::from_resolved(resolved))
            }
            NotificationSection::Email => NotificationSectionDraft::Email {
                interval: resolved.email_interval,
                email_threads: resolved.email_threads,
            },
            NotificationSection::AutoFollowChannelMentions => {
                NotificationSectionDraft::AutoFollowChannelMentions(
                    resolved.channel_mention_auto_follow_threads,
                )
            }
            NotificationSection::ReplyNotifications => {
                NotificationSectionDraft::ReplyNotifications(resolved.comments)
            }
            NotificationSection::AutomaticReplies => NotificationSectionDraft::AutomaticReplies {
                active: resolved.auto_responder_active,
                message: resolved.auto_responder_message.clone(),
            },
            NotificationSection::MentionKeywords | NotificationSection::HighlightKeywords => {
                return false;
            }
        };
        self.set_notification_draft(draft);
        true
    }

    pub fn begin_edit_notification_keywords(
        &mut self,
        section: NotificationSection,
        user: &MattermostUser,
        config: &ServerClientConfig,
        license: &ClientLicense,
    ) -> bool {
        if self.is_busy() {
            return false;
        }
        let draft = match section {
            NotificationSection::MentionKeywords => NotificationSectionDraft::MentionKeywords(
                MentionKeywordsSettings::resolve(user).to_draft(),
            ),
            NotificationSection::HighlightKeywords => {
                let resolved = HighlightKeywordsSettings::resolve(user, config, license);
                if resolved.visibility != HighlightKeywordsVisibility::Editable {
                    return false;
                }
                NotificationSectionDraft::HighlightKeywords(resolved.to_draft())
            }
            NotificationSection::DesktopAndMobile
            | NotificationSection::DesktopSounds
            | NotificationSection::Email
            | NotificationSection::AutoFollowChannelMentions
            | NotificationSection::ReplyNotifications
            | NotificationSection::AutomaticReplies => {
                return false;
            }
        };
        self.set_notification_draft(draft);
        true
    }

    pub fn set_notification_draft(&mut self, draft: NotificationSectionDraft) {
        if self.is_busy() {
            return;
        }
        self.cancel_edit();
        self.expanded_notification_section = Some(draft.section());
        self.notification_draft = Some(draft);
    }

    pub fn set_advanced_draft(&mut self, draft: AdvancedSectionDraft) {
        self.cancel_edit();
        self.expanded_advanced_section = Some(draft.section());
        self.advanced_draft = Some(draft);
    }

    pub fn cancel_edit(&mut self) {
        if self.is_busy() {
            return;
        }
        self.error = None;
        self.expanded_notification_section = None;
        self.notification_draft = None;
        self.expanded_section = None;
        self.draft = None;
        self.expanded_sidebar_section = None;
        self.sidebar_draft = None;
        self.expanded_advanced_section = None;
        self.advanced_draft = None;
        self.expanded_notification_section = None;
        self.notification_draft = None;
        self.confirm_deactivate_account = false;
    }

    pub fn switch_tab(&mut self, tab: UserSettingsTab) -> bool {
        if self.is_busy() {
            return false;
        }
        self.active_tab = tab;
        self.cancel_edit();
        true
    }

    pub fn open_deactivate_confirmation(&mut self, resolved: &AdvancedSettings) -> bool {
        if self.is_busy() || !resolved.show_deactivate_account {
            return false;
        }
        self.error = None;
        self.confirm_deactivate_account = true;
        true
    }

    pub fn dismiss_deactivate_confirmation(&mut self) -> bool {
        if self.is_deactivating {
            return false;
        }
        self.confirm_deactivate_account = false;
        true
    }

    pub fn start_deactivating(&mut self) -> bool {
        if !self.confirm_deactivate_account || self.is_busy() {
            return false;
        }
        self.error = None;
        self.is_deactivating = true;
        true
    }

    pub fn finish_deactivate_err(&mut self, err: impl Into<String>) {
        self.is_deactivating = false;
        self.confirm_deactivate_account = false;
        self.error = Some(err.into());
    }

    pub fn prepare_save(
        &mut self,
        user_id: &str,
        resolved: &DisplaySettings,
        preferences: &mut Vec<Preference>,
        user_timezone: &mut UserTimezone,
    ) -> Option<PendingSettingsSave> {
        if self.is_busy() {
            return None;
        }
        let draft = self.draft.take()?;
        let section = draft.section();
        if !resolved.can_edit(section) {
            self.expanded_section = None;
            return None;
        }

        let pending = match draft {
            DisplaySectionDraft::Timezone(tz_draft) => {
                let payload = tz_draft.to_user_timezone();
                let previous = user_timezone.clone();
                *user_timezone = payload.clone();
                PendingSettingsSave::Timezone(PendingTimezoneSave { payload, previous })
            }
            other => {
                let payload = other.to_preferences(user_id)?;
                PendingSettingsSave::Preferences(apply_optimistic_preferences(preferences, payload))
            }
        };

        self.start_saving();
        Some(pending)
    }

    pub fn prepare_sidebar_save(
        &mut self,
        user_id: &str,
        preferences: &mut Vec<Preference>,
    ) -> Option<PendingSettingsSave> {
        if self.is_busy() {
            return None;
        }
        let draft = self.sidebar_draft.take()?;
        let payload = draft.to_preferences(user_id);
        let pending =
            PendingSettingsSave::Preferences(apply_optimistic_preferences(preferences, payload));
        self.start_saving();
        Some(pending)
    }

    pub fn prepare_advanced_save(
        &mut self,
        user_id: &str,
        preferences: &mut Vec<Preference>,
    ) -> Option<PendingSettingsSave> {
        if self.is_busy() {
            return None;
        }
        let draft = self.advanced_draft.take()?;
        let payload = draft.to_preferences(user_id);
        let pending =
            PendingSettingsSave::Preferences(apply_optimistic_preferences(preferences, payload));
        self.start_saving();
        Some(pending)
    }

    pub fn prepare_notify_props_save(
        &mut self,
        user_notify_props: &mut std::collections::HashMap<String, String>,
        updates: Vec<(String, String)>,
    ) -> PendingSettingsSave {
        let np_pending = Self::apply_notify_props_updates(user_notify_props, updates, false);
        self.start_saving();
        PendingSettingsSave::NotifyProps(np_pending)
    }

    fn apply_notify_props_updates(
        user_notify_props: &mut std::collections::HashMap<String, String>,
        updates: Vec<(String, String)>,
        refresh_own_status: bool,
    ) -> PendingNotifyPropsSave {
        let previous_notify_props = user_notify_props.clone();
        for (key, value) in &updates {
            user_notify_props.insert(key.clone(), value.clone());
        }
        PendingNotifyPropsSave {
            updates,
            previous_notify_props,
            refresh_own_status,
        }
    }

    pub fn prepare_notification_save(
        &mut self,
        user_id: &str,
        resolved: &NotificationSettings,
        preferences: &mut Vec<Preference>,
        user_notify_props: &mut std::collections::HashMap<String, String>,
    ) -> Option<PendingSettingsSave> {
        if self.is_busy() {
            return None;
        }
        let draft = self.notification_draft.take()?;
        let pending = match draft {
            NotificationSectionDraft::DesktopAndMobile(d) => {
                let updates = d.to_notify_props_updates();
                PendingSettingsSave::NotifyProps(Self::apply_notify_props_updates(
                    user_notify_props,
                    updates,
                    false,
                ))
            }
            NotificationSectionDraft::DesktopSounds(d) => {
                let updates = d.to_notify_props_updates();
                PendingSettingsSave::NotifyProps(Self::apply_notify_props_updates(
                    user_notify_props,
                    updates,
                    false,
                ))
            }
            NotificationSectionDraft::Email {
                interval,
                email_threads,
            } => {
                if !resolved.send_email_notifications {
                    self.expanded_notification_section = None;
                    return None;
                }
                let next_enabled = interval != EMAIL_INTERVAL_NEVER;
                let preference_save = if interval != resolved.email_interval
                    || next_enabled != resolved.email_enabled
                {
                    Some(apply_optimistic_preferences(
                        preferences,
                        vec![Preference {
                            user_id: user_id.to_string(),
                            category: NOTIFICATIONS_CATEGORY.to_string(),
                            name: PREF_EMAIL_INTERVAL.to_string(),
                            value: interval.to_string(),
                        }],
                    ))
                } else {
                    None
                };
                let updates = vec![
                    (
                        "email".to_string(),
                        if next_enabled { "true" } else { "false" }.to_string(),
                    ),
                    (
                        "email_threads".to_string(),
                        if email_threads { "all" } else { "mention" }.to_string(),
                    ),
                ];
                let notify_props_save =
                    Self::apply_notify_props_updates(user_notify_props, updates, false);
                PendingSettingsSave::EmailNotifications(PendingEmailNotificationsSave {
                    preference_save,
                    notify_props_save,
                })
            }
            NotificationSectionDraft::AutoFollowChannelMentions(enabled) => {
                let updates = vec![(
                    "channel_mention_auto_follow_threads".to_string(),
                    if enabled { "true" } else { "false" }.to_string(),
                )];
                PendingSettingsSave::NotifyProps(Self::apply_notify_props_updates(
                    user_notify_props,
                    updates,
                    false,
                ))
            }
            NotificationSectionDraft::MentionKeywords(d) => {
                let updates = d
                    .to_notify_props_updates(&MattermostUser::default())
                    .unwrap_or_default();
                PendingSettingsSave::NotifyProps(Self::apply_notify_props_updates(
                    user_notify_props,
                    updates,
                    false,
                ))
            }
            NotificationSectionDraft::HighlightKeywords(d) => {
                let updates = d.to_notify_props_updates();
                PendingSettingsSave::NotifyProps(Self::apply_notify_props_updates(
                    user_notify_props,
                    updates,
                    false,
                ))
            }
            NotificationSectionDraft::ReplyNotifications(level) => {
                if !resolved.show_reply_notifications() {
                    self.expanded_notification_section = None;
                    return None;
                }
                let updates = vec![("comments".to_string(), level.as_prop().to_string())];
                PendingSettingsSave::NotifyProps(Self::apply_notify_props_updates(
                    user_notify_props,
                    updates,
                    false,
                ))
            }
            NotificationSectionDraft::AutomaticReplies { active, message } => {
                if !resolved.show_automatic_replies {
                    self.expanded_notification_section = None;
                    return None;
                }
                let final_message = if message.trim().is_empty() {
                    DEFAULT_AUTO_RESPONDER_MESSAGE.to_string()
                } else {
                    message
                };
                let updates = vec![
                    (
                        "auto_responder_active".to_string(),
                        if active { "true" } else { "false" }.to_string(),
                    ),
                    ("auto_responder_message".to_string(), final_message),
                ];
                PendingSettingsSave::NotifyProps(Self::apply_notify_props_updates(
                    user_notify_props,
                    updates,
                    true,
                ))
            }
        };
        self.start_saving();
        Some(pending)
    }

    pub fn prepare_notification_save_for_user(
        &mut self,
        user: &MattermostUser,
        user_notify_props: &mut std::collections::HashMap<String, String>,
    ) -> Result<Option<PendingSettingsSave>, String> {
        if self.is_busy() {
            return Ok(None);
        }
        let Some(draft) = self.notification_draft.as_ref() else {
            return Ok(None);
        };
        let updates = draft.to_notify_props_updates(user)?;
        self.notification_draft = None;
        Ok(Some(
            self.prepare_notify_props_save(user_notify_props, updates),
        ))
    }

    fn start_saving(&mut self) {
        self.expanded_notification_section = None;
        self.expanded_section = None;
        self.expanded_sidebar_section = None;
        self.expanded_advanced_section = None;
        self.expanded_notification_section = None;
        self.is_saving = true;
        self.error = None;
    }

    pub fn finish_save_ok(&mut self) {
        self.is_saving = false;
    }

    pub fn finish_save_err(
        &mut self,
        err: String,
        preferences: &mut Vec<Preference>,
        user_timezone: &mut UserTimezone,
        pending: &PendingSettingsSave,
    ) {
        self.is_saving = false;
        self.error = Some(err);
        pending.rollback(preferences, user_timezone);
    }

    pub fn finish_save_err_with_notify_props(
        &mut self,
        err: String,
        preferences: &mut Vec<Preference>,
        user_timezone: &mut UserTimezone,
        user_notify_props: &mut std::collections::HashMap<String, String>,
        pending: &PendingSettingsSave,
    ) {
        self.is_saving = false;
        self.error = Some(err);
        pending.rollback_with_notify_props(preferences, user_timezone, user_notify_props);
    }
}

fn render_advanced_bool_radio_options(
    id_prefix: &'static str,
    selected: bool,
    make_draft: fn(bool) -> AdvancedSectionDraft,
    cx: &mut Context<LoginApp>,
) -> Vec<AnyElement> {
    [("on", "On", true), ("off", "Off", false)]
        .into_iter()
        .map(|(suffix, label, val)| {
            render_radio_option(
                format!("{id_prefix}-{suffix}"),
                label,
                selected == val,
                move |this, cx| {
                    this.update_advanced_settings_draft(make_draft(val), cx);
                },
                cx,
            )
        })
        .collect()
}

fn render_checkbox_option(
    id: impl Into<SharedString>,
    label: &str,
    checked: bool,
    disabled: bool,
    on_toggle: impl Fn(&mut LoginApp, &mut Context<LoginApp>) + 'static,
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
        .border_color(if checked && !disabled {
            cx.theme().primary
        } else {
            cx.theme().border
        })
        .bg(if disabled {
            cx.theme().muted
        } else if checked {
            cx.theme().accent
        } else {
            cx.theme().background
        })
        .when(!disabled, |this| {
            this.cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    on_toggle(this, cx);
                }))
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded(px(4.))
                .border_1()
                .border_color(if disabled {
                    cx.theme().border
                } else if checked {
                    cx.theme().primary
                } else {
                    cx.theme().muted_foreground
                })
                .when(checked, |this| {
                    this.bg(if disabled {
                        cx.theme().muted_foreground
                    } else {
                        cx.theme().primary
                    })
                    .child(icon(
                        AssetIconName::Check,
                        10.,
                        cx.theme().primary_foreground,
                        cx,
                    ))
                }),
        )
        .child(
            Label::new(label.to_string())
                .text_sm()
                .text_color(if disabled {
                    cx.theme().muted_foreground
                } else {
                    cx.theme().foreground
                }),
        )
        .into_any_element()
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

fn render_notification_keyword_sections(
    app: &LoginApp,
    modal: &UserSettingsModalState,
    cx: &mut Context<LoginApp>,
) -> Option<(AnyElement, Option<AnyElement>, bool)> {
    let user = app.session.as_ref().map(|s| &s.user)?;

    let mention_settings = MentionKeywordsSettings::resolve(user);
    let mention_draft = match &modal.notification_draft {
        Some(NotificationSectionDraft::MentionKeywords(d)) => d.clone(),
        _ => mention_settings.to_draft(),
    };

    let mut mention_options: Vec<AnyElement> = Vec::new();
    if mention_settings.has_first_name {
        let next_draft = MentionKeywordsDraft {
            first_name_enabled: !mention_draft.first_name_enabled,
            ..mention_draft.clone()
        };
        mention_options.push(render_checkbox_option(
            "settings-notif-first-name",
            &format!(
                "Your case-sensitive first name \"{}\"",
                mention_settings.first_name
            ),
            mention_draft.first_name_enabled,
            false,
            move |this, cx| {
                this.update_notification_settings_draft(
                    NotificationSectionDraft::MentionKeywords(next_draft.clone()),
                    cx,
                );
            },
            cx,
        ));
    }

    let next_username_draft = MentionKeywordsDraft {
        username_enabled: !mention_draft.username_enabled,
        ..mention_draft.clone()
    };
    mention_options.push(render_checkbox_option(
        "settings-notif-username",
        &format!(
            "Your non case-sensitive username \"{}\"",
            mention_settings.username
        ),
        mention_draft.username_enabled,
        false,
        move |this, cx| {
            this.update_notification_settings_draft(
                NotificationSectionDraft::MentionKeywords(next_username_draft.clone()),
                cx,
            );
        },
        cx,
    ));

    let next_channel_draft = MentionKeywordsDraft {
        channel_enabled: !mention_draft.channel_enabled,
        ..mention_draft.clone()
    };
    mention_options.push(render_checkbox_option(
        "settings-notif-channel-mentions",
        "Channel-wide mentions \"@channel\", \"@all\", \"@here\"",
        mention_draft.channel_enabled,
        false,
        move |this, cx| {
            this.update_notification_settings_draft(
                NotificationSectionDraft::MentionKeywords(next_channel_draft.clone()),
                cx,
            );
        },
        cx,
    ));

    let next_custom_draft = MentionKeywordsDraft {
        custom_keys_enabled: !mention_draft.custom_keys_enabled,
        ..mention_draft.clone()
    };
    mention_options.push(render_checkbox_option(
        "settings-notif-custom-keys",
        "Other non case-sensitive words, press Tab or use commas to separate keywords:",
        mention_draft.custom_keys_enabled,
        false,
        move |this, cx| {
            this.update_notification_settings_draft(
                NotificationSectionDraft::MentionKeywords(next_custom_draft.clone()),
                cx,
            );
        },
        cx,
    ));

    if mention_draft.custom_keys_enabled {
        mention_options.push(
            div()
                .w_full()
                .pl_6()
                .child(Input::new(&app.mention_keywords_input).small())
                .into_any_element(),
        );
    }

    let mention_description = format!(
        "Notifications are triggered when someone sends a message that includes your username (\"@{}\") or any of the options selected above.",
        mention_settings.username
    );
    let mention_section = render_notification_setting_section_with_notice(
        NotificationSection::MentionKeywords,
        "Keywords that trigger notifications",
        &mention_settings.collapsed_summary(),
        &mention_description,
        None,
        modal,
        mention_options,
        cx,
    );

    let highlight_settings =
        HighlightKeywordsSettings::resolve(user, &app.server_client_config, &app.client_license);

    match highlight_settings.visibility {
        HighlightKeywordsVisibility::Hidden => Some((mention_section, None, false)),
        HighlightKeywordsVisibility::Editable => {
            let highlight_options = vec![
                Label::new(
                    "Enter non case-sensitive keywords, press Tab or use commas to separate them:",
                )
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
                Input::new(&app.highlight_keywords_input)
                    .small()
                    .into_any_element(),
            ];
            let highlight_section = render_notification_setting_section_with_notice(
                NotificationSection::HighlightKeywords,
                "Keywords that get highlighted (without notifications)",
                &highlight_settings.collapsed_summary(),
                "These keywords will be shown to you with a highlight when anyone sends a message that includes them.",
                None,
                modal,
                highlight_options,
                cx,
            );
            Some((mention_section, Some(highlight_section), false))
        }
        HighlightKeywordsVisibility::UpsellAtBottom => {
            let upsell_section = render_notification_setting_section_with_notice(
                NotificationSection::HighlightKeywords,
                "Keywords that get highlighted (without notifications)",
                "Highlight keywords without notifications with Mattermost Professional",
                "",
                Some("Professional feature"),
                modal,
                Vec::new(),
                cx,
            );
            Some((mention_section, Some(upsell_section), true))
        }
    }
}

struct SettingSectionFrame<'a> {
    key: &'a str,
    is_expanded: bool,
    title: &'a str,
    summary: &'a str,
    description: &'a str,
    locked_notice: Option<&'a str>,
    is_saving: bool,
}

fn render_setting_section_frame(
    frame: SettingSectionFrame<'_>,
    options: Vec<AnyElement>,
    on_edit: impl Fn(&mut LoginApp, &mut gpui_kit::Window, &mut Context<LoginApp>) + 'static,
    on_save: impl Fn(&mut LoginApp, &mut gpui_kit::Window, &mut Context<LoginApp>) + 'static,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let SettingSectionFrame {
        key,
        is_expanded,
        title,
        summary,
        description,
        locked_notice,
        is_saving,
    } = frame;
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
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_edit(this, window, cx);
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
        .when(!description.is_empty(), |this| {
            this.child(
                Label::new(description.to_string())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
        })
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
                        .disabled(is_saving)
                        .label(if is_saving { "Saving..." } else { "Save" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_save(this, window, cx);
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("settings-cancel-{key}")))
                        .small()
                        .ghost()
                        .disabled(is_saving)
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.cancel_settings_edit(Some(window), cx);
                        })),
                ),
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
        DisplaySection::Timezone => "timezone",
        DisplaySection::CollapseCategoryWithUnreads => "collapse-category-with-unreads",
        DisplaySection::MessageDisplay => "message-display",
        DisplaySection::ChannelDisplay => "channel-display",
        DisplaySection::CollapsePreviews => "collapse-previews",
        DisplaySection::AvailabilityStatusOnPosts => "availability",
        DisplaySection::ClickToOpenThreads => "click-to-reply",
        DisplaySection::QuickReactions => "quick-reactions",
        DisplaySection::RenderEmoticonsAsEmoji => "emoticons",
    };

    render_setting_section_frame(
        SettingSectionFrame {
            key,
            is_expanded,
            title,
            summary,
            description,
            locked_notice,
            is_saving: modal.is_saving,
        },
        options,
        move |this, window, cx| {
            this.edit_display_settings_section(section, Some(window), cx);
        },
        |this, window, cx| {
            this.save_display_settings_section(Some(window), cx);
        },
        cx,
    )
}

fn render_notification_setting_section_with_notice(
    section: NotificationSection,
    title: &str,
    summary: &str,
    description: &str,
    locked_notice: Option<&str>,
    modal: &UserSettingsModalState,
    options: Vec<AnyElement>,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_expanded = modal.expanded_notification_section == Some(section);
    let key = match section {
        NotificationSection::DesktopAndMobile => "desktop-and-mobile-notifications",
        NotificationSection::DesktopSounds => "desktop-notification-sounds",
        NotificationSection::Email => "notif-email",
        NotificationSection::AutoFollowChannelMentions => "notif-autofollow",
        NotificationSection::MentionKeywords => "notification-mention-keywords",
        NotificationSection::HighlightKeywords => "notification-highlight-keywords",
        NotificationSection::ReplyNotifications => "notif-replies",
        NotificationSection::AutomaticReplies => "notif-ooo",
    };

    render_setting_section_frame(
        SettingSectionFrame {
            key,
            is_expanded,
            title,
            summary,
            description,
            locked_notice,
            is_saving: modal.is_saving,
        },
        options,
        move |this, window, cx| {
            this.edit_notification_settings_section(section, Some(window), cx);
        },
        |this, window, cx| {
            this.save_notification_settings_section(Some(window), cx);
        },
        cx,
    )
}

fn render_desktop_notification_sections(
    modal: &UserSettingsModalState,
    resolved: &NotificationSettings,
    cx: &mut Context<LoginApp>,
) -> Vec<AnyElement> {
    let desktop_mobile_draft = match &modal.notification_draft {
        Some(NotificationSectionDraft::DesktopAndMobile(d)) => d.clone(),
        _ => DesktopAndMobileDraft::from_resolved(&resolved),
    };
    let mut desktop_mobile_options: Vec<AnyElement> = vec![
        Label::new("Send notifications for:")
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .into_any_element(),
    ];
    for level in DesktopNotifyLevel::ALL_OPTIONS {
        let draft_next = {
            let mut d = desktop_mobile_draft.clone();
            d.desktop = level;
            d
        };
        desktop_mobile_options.push(render_radio_option(
            format!("settings-notif-desktop-{}", level.as_str()),
            level.label(),
            desktop_mobile_draft.desktop == level,
            move |this, cx| {
                this.update_notification_settings_draft(
                    NotificationSectionDraft::DesktopAndMobile(draft_next.clone()),
                    cx,
                );
            },
            cx,
        ));
    }

    if resolved.crt_enabled && desktop_mobile_draft.desktop == DesktopNotifyLevel::Mention {
        let draft_next = {
            let mut d = desktop_mobile_draft.clone();
            d.desktop_threads = ThreadNotifyLevel::from_bool(!d.desktop_threads.is_all());
            d
        };
        desktop_mobile_options.push(render_checkbox_option(
            "settings-notif-desktop-threads",
            "Notify me about replies to threads I'm following",
            desktop_mobile_draft.desktop_threads.is_all(),
            false,
            move |this, cx| {
                this.update_notification_settings_draft(
                    NotificationSectionDraft::DesktopAndMobile(draft_next.clone()),
                    cx,
                );
            },
            cx,
        ));
    }

    if resolved.send_push_notifications {
        let draft_diff_toggle = {
            let mut d = desktop_mobile_draft.clone();
            d.different_mobile = !d.different_mobile;
            d
        };
        desktop_mobile_options.push(render_checkbox_option(
            "settings-notif-different-mobile",
            "Use different settings for my mobile devices",
            desktop_mobile_draft.different_mobile,
            false,
            move |this, cx| {
                this.update_notification_settings_draft(
                    NotificationSectionDraft::DesktopAndMobile(draft_diff_toggle.clone()),
                    cx,
                );
            },
            cx,
        ));

        if desktop_mobile_draft.different_mobile {
            desktop_mobile_options.push(
                Label::new("Send mobile notifications for:")
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .into_any_element(),
            );
            for level in DesktopNotifyLevel::ALL_OPTIONS {
                let draft_next = {
                    let mut d = desktop_mobile_draft.clone();
                    d.push = level;
                    d
                };
                desktop_mobile_options.push(render_radio_option(
                    format!("settings-notif-push-{}", level.as_str()),
                    level.label(),
                    desktop_mobile_draft.push == level,
                    move |this, cx| {
                        this.update_notification_settings_draft(
                            NotificationSectionDraft::DesktopAndMobile(draft_next.clone()),
                            cx,
                        );
                    },
                    cx,
                ));
            }
            if resolved.crt_enabled && desktop_mobile_draft.push == DesktopNotifyLevel::Mention {
                let draft_next = {
                    let mut d = desktop_mobile_draft.clone();
                    d.push_threads = ThreadNotifyLevel::from_bool(!d.push_threads.is_all());
                    d
                };
                desktop_mobile_options.push(render_checkbox_option(
                    "settings-notif-push-threads",
                    "Notify me on mobile about replies to threads I'm following",
                    desktop_mobile_draft.push_threads.is_all(),
                    false,
                    move |this, cx| {
                        this.update_notification_settings_draft(
                            NotificationSectionDraft::DesktopAndMobile(draft_next.clone()),
                            cx,
                        );
                    },
                    cx,
                ));
            }
        }

        if desktop_mobile_draft.effective_push() != DesktopNotifyLevel::None {
            desktop_mobile_options.push(
                Label::new("Trigger mobile notifications when I am:")
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .into_any_element(),
            );
            for status in PushStatusLevel::ALL_OPTIONS {
                let draft_next = {
                    let mut d = desktop_mobile_draft.clone();
                    d.push_status = status;
                    d
                };
                desktop_mobile_options.push(render_radio_option(
                    format!("settings-notif-push-status-{}", status.as_str()),
                    status.label(),
                    desktop_mobile_draft.push_status == status,
                    move |this, cx| {
                        this.update_notification_settings_draft(
                            NotificationSectionDraft::DesktopAndMobile(draft_next.clone()),
                            cx,
                        );
                    },
                    cx,
                ));
            }
        }
    } else {
        desktop_mobile_options.push(
            Label::new(
                "Mobile push notifications haven't been enabled by your system administrator.",
            )
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .into_any_element(),
        );
    }

    let sounds_draft = match &modal.notification_draft {
        Some(NotificationSectionDraft::DesktopSounds(d)) => d.clone(),
        _ => DesktopSoundsDraft::from_resolved(&resolved),
    };
    let toggle_sound_draft = DesktopSoundsDraft {
        desktop_sound: !sounds_draft.desktop_sound,
        desktop_notification_sound: sounds_draft.desktop_notification_sound,
    };
    let mut sound_options: Vec<AnyElement> = vec![
        render_checkbox_option(
            "settings-notif-desktop-sound-toggle",
            "Message notification sound",
            sounds_draft.desktop_sound,
            false,
            move |this, cx| {
                this.update_notification_settings_draft(
                    NotificationSectionDraft::DesktopSounds(toggle_sound_draft.clone()),
                    cx,
                );
            },
            cx,
        ),
        Label::new("Select a sound")
            .text_xs()
            .font_semibold()
            .text_color(if sounds_draft.desktop_sound {
                cx.theme().foreground
            } else {
                cx.theme().muted_foreground
            })
            .into_any_element(),
    ];

    for sound in NotificationSound::ALL {
        let selected = sounds_draft.desktop_notification_sound == sound;
        let disabled = !sounds_draft.desktop_sound;
        let next_draft = DesktopSoundsDraft {
            desktop_sound: sounds_draft.desktop_sound,
            desktop_notification_sound: sound,
        };
        sound_options.push(
            div()
                .id(SharedString::from(format!(
                    "settings-notif-sound-{}",
                    sound.as_str().to_ascii_lowercase()
                )))
                .h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px_2p5()
                .py_2()
                .rounded(px(6.))
                .border_1()
                .border_color(if selected && !disabled {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .bg(if disabled {
                    cx.theme().muted
                } else if selected {
                    cx.theme().accent
                } else {
                    cx.theme().background
                })
                .when(!disabled, |this| {
                    this.cursor_pointer()
                        .hover(|s| s.bg(cx.theme().secondary_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            preview_notification_sound(sound);
                            this.update_notification_settings_draft(
                                NotificationSectionDraft::DesktopSounds(next_draft.clone()),
                                cx,
                            );
                        }))
                })
                .child(
                    Label::new(sound.as_str())
                        .text_sm()
                        .text_color(if disabled {
                            cx.theme().muted_foreground
                        } else {
                            cx.theme().foreground
                        }),
                )
                .when(selected, |this| {
                    this.child(icon(
                        AssetIconName::Check,
                        14.,
                        if disabled {
                            cx.theme().muted_foreground
                        } else {
                            cx.theme().primary
                        },
                        cx,
                    ))
                })
                .into_any_element(),
        );
    }

    let sections = vec![
        render_notification_setting_section(
            NotificationSection::DesktopAndMobile,
            "Desktop and mobile notifications",
            &resolved.desktop_and_mobile_summary(),
            "",
            true,
            modal,
            desktop_mobile_options,
            cx,
        ),
        render_notification_setting_section(
            NotificationSection::DesktopSounds,
            "Desktop notification sounds",
            &resolved.desktop_sounds_summary(),
            "",
            true,
            modal,
            sound_options,
            cx,
        ),
    ];

    sections
}

fn render_sidebar_setting_section(
    section: SidebarSection,
    title: &str,
    summary: &str,
    description: &str,
    modal: &UserSettingsModalState,
    options: Vec<AnyElement>,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_expanded = modal.expanded_sidebar_section == Some(section);
    let key = match section {
        SidebarSection::GroupUnreadChannels => "group-unread-channels",
        SidebarSection::LimitVisibleDmsGms => "limit-visible-dms-gms",
    };

    render_setting_section_frame(
        SettingSectionFrame {
            key,
            is_expanded,
            title,
            summary,
            description,
            locked_notice: None,
            is_saving: modal.is_saving,
        },
        options,
        move |this, window, cx| {
            this.edit_sidebar_settings_section(section, Some(window), cx);
        },
        |this, window, cx| {
            this.save_sidebar_settings_section(Some(window), cx);
        },
        cx,
    )
}

fn render_notification_setting_section(
    section: NotificationSection,
    title: &str,
    summary: &str,
    description: &str,
    can_save: bool,
    modal: &UserSettingsModalState,
    options: Vec<AnyElement>,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_expanded = modal.expanded_notification_section == Some(section);
    let key = match section {
        NotificationSection::DesktopAndMobile => "desktop-and-mobile-notifications",
        NotificationSection::DesktopSounds => "desktop-notification-sounds",
        NotificationSection::Email => "notif-email",
        NotificationSection::AutoFollowChannelMentions => "notif-autofollow",
        NotificationSection::MentionKeywords => "notification-mention-keywords",
        NotificationSection::HighlightKeywords => "notification-highlight-keywords",
        NotificationSection::ReplyNotifications => "notif-replies",
        NotificationSection::AutomaticReplies => "notif-ooo",
    };

    if is_expanded && !can_save {
        return div()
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
                div().h_flex().items_center().gap_2().pt_1().child(
                    Button::new(SharedString::from(format!("settings-cancel-{key}")))
                        .small()
                        .ghost()
                        .disabled(modal.is_saving)
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.cancel_settings_edit(Some(window), cx);
                        })),
                ),
            )
            .into_any_element();
    }

    render_setting_section_frame(
        SettingSectionFrame {
            key,
            is_expanded,
            title,
            summary,
            description,
            locked_notice: None,
            is_saving: modal.is_saving,
        },
        options,
        move |this, window, cx| {
            this.edit_notification_settings_section(section, Some(window), cx);
        },
        |this, window, cx| {
            this.save_notification_settings_section(Some(window), cx);
        },
        cx,
    )
}

fn render_notification_sections(
    app: &LoginApp,
    modal: &UserSettingsModalState,
    notifications: &NotificationSettings,
    cx: &mut Context<LoginApp>,
) -> Vec<AnyElement> {
    let mut items = render_desktop_notification_sections(modal, notifications, cx);

    // Section 3: Email notifications
    let email_summary = if !notifications.send_email_notifications {
        "Email notifications are not enabled"
    } else if notifications.enable_email_batching {
        match notifications.email_interval {
            EMAIL_INTERVAL_IMMEDIATE => "As soon as you're away for 5 minutes",
            EMAIL_INTERVAL_FIFTEEN_MINUTES => "Every 15 minutes",
            EMAIL_INTERVAL_HOUR => "Every hour",
            _ => "Never",
        }
    } else if notifications.email_interval != EMAIL_INTERVAL_NEVER {
        "On"
    } else {
        "Off"
    };
    let (selected_interval, selected_email_threads) = match modal.notification_draft {
        Some(NotificationSectionDraft::Email {
            interval,
            email_threads,
        }) => (interval, email_threads),
        _ => (notifications.email_interval, notifications.email_threads),
    };
    let mut email_options: Vec<AnyElement> = Vec::new();
    let email_description = if !notifications.send_email_notifications {
        email_options.push(
            Label::new("Email notifications have not been enabled by your System Administrator.")
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
        );
        ""
    } else {
        if notifications.enable_email_batching {
            for (suffix, label, interval_val) in [
                (
                    "30",
                    "As soon as you're away for 5 minutes",
                    EMAIL_INTERVAL_IMMEDIATE,
                ),
                ("900", "Every 15 minutes", EMAIL_INTERVAL_FIFTEEN_MINUTES),
                ("3600", "Every hour", EMAIL_INTERVAL_HOUR),
                ("0", "Never", EMAIL_INTERVAL_NEVER),
            ] {
                email_options.push(render_radio_option(
                    format!("settings-notif-email-{suffix}"),
                    label,
                    selected_interval == interval_val,
                    move |this, cx| {
                        this.update_notification_settings_draft(
                            NotificationSectionDraft::Email {
                                interval: interval_val,
                                email_threads: selected_email_threads,
                            },
                            cx,
                        );
                    },
                    cx,
                ));
            }
        } else {
            email_options.push(
                Label::new("Send email notifications")
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().foreground)
                    .into_any_element(),
            );
            for (suffix, label, interval_val) in [
                ("on", "On", EMAIL_INTERVAL_IMMEDIATE),
                ("off", "Off", EMAIL_INTERVAL_NEVER),
            ] {
                email_options.push(render_radio_option(
                    format!("settings-notif-email-{suffix}"),
                    label,
                    (selected_interval != EMAIL_INTERVAL_NEVER)
                        == (interval_val != EMAIL_INTERVAL_NEVER),
                    move |this, cx| {
                        this.update_notification_settings_draft(
                            NotificationSectionDraft::Email {
                                interval: interval_val,
                                email_threads: selected_email_threads,
                            },
                            cx,
                        );
                    },
                    cx,
                ));
            }
        }
        if notifications.crt_enabled && selected_interval != EMAIL_INTERVAL_NEVER {
            email_options.push(render_checkbox_option(
                "settings-notif-email-threads",
                "Notify me about replies to threads I'm following",
                selected_email_threads,
                false,
                move |this, cx| {
                    this.update_notification_settings_draft(
                        NotificationSectionDraft::Email {
                            interval: selected_interval,
                            email_threads: !selected_email_threads,
                        },
                        cx,
                    );
                },
                cx,
            ));
        }
        if notifications.enable_email_batching {
            "Email notifications are sent for mentions and direct messages when you are offline or away for more than 5 minutes."
        } else {
            "When enabled, email notifications are sent for mentions and direct messages when you are offline or away for more than 5 minutes."
        }
    };
    items.push(render_notification_setting_section(
        NotificationSection::Email,
        "Email notifications",
        email_summary,
        email_description,
        notifications.send_email_notifications,
        modal,
        email_options,
        cx,
    ));

    // Section 4: Auto-follow threads on channel-wide mentions
    let selected_autofollow = match modal.notification_draft {
        Some(NotificationSectionDraft::AutoFollowChannelMentions(v)) => v,
        _ => notifications.channel_mention_auto_follow_threads,
    };
    let autofollow_options = [("on", "On", true), ("off", "Off", false)]
        .into_iter()
        .map(|(suffix, label, val)| {
            render_radio_option(
                format!("settings-notif-autofollow-{suffix}"),
                label,
                selected_autofollow == val,
                move |this, cx| {
                    this.update_notification_settings_draft(
                        NotificationSectionDraft::AutoFollowChannelMentions(val),
                        cx,
                    );
                },
                cx,
            )
        })
        .collect();
    items.push(render_notification_setting_section(
        NotificationSection::AutoFollowChannelMentions,
        "Auto-follow threads on channel-wide mentions",
        if notifications.channel_mention_auto_follow_threads {
            "On"
        } else {
            "Off"
        },
        "When enabled, @channel, @all, and @here mentions auto-follow the thread. Disabling stops the auto-follow. Notifications may still trigger based on your keyword settings.",
        true,
        modal,
        autofollow_options,
        cx,
    ));

    // Sections 5 & 6: Mention keywords and Highlight keywords
    let keyword_sections = render_notification_keyword_sections(app, modal, cx);
    let mut highlight_upsell_at_bottom: Option<AnyElement> = None;
    if let Some((mention_section, highlight_section, highlight_at_bottom)) = keyword_sections {
        items.push(mention_section);
        if let Some(hs) = highlight_section {
            if highlight_at_bottom {
                highlight_upsell_at_bottom = Some(hs);
            } else {
                items.push(hs);
            }
        }
    }

    // Section 7: Reply notifications (CRT off only)
    if notifications.show_reply_notifications() {
        let selected_comments = match modal.notification_draft {
            Some(NotificationSectionDraft::ReplyNotifications(v)) => v,
            _ => notifications.comments,
        };
        let reply_options = [
            ReplyNotificationLevel::Any,
            ReplyNotificationLevel::Root,
            ReplyNotificationLevel::Never,
        ]
        .into_iter()
        .map(|level| {
            render_radio_option(
                format!("settings-notif-comments-{}", level.as_prop()),
                level.label(),
                selected_comments == level,
                move |this, cx| {
                    this.update_notification_settings_draft(
                        NotificationSectionDraft::ReplyNotifications(level),
                        cx,
                    );
                },
                cx,
            )
        })
        .collect();
        items.push(render_notification_setting_section(
            NotificationSection::ReplyNotifications,
            "Reply notifications",
            notifications.comments.label(),
            "In addition to notifications for when you're mentioned, select if you would like to receive notifications on reply threads.",
            true,
            modal,
            reply_options,
            cx,
        ));
    }

    // Section 8: Automatic direct message replies (ExperimentalEnableAutomaticReplies gated)
    if notifications.show_automatic_replies {
        let (selected_active, selected_message) = match &modal.notification_draft {
            Some(NotificationSectionDraft::AutomaticReplies { active, message }) => {
                (*active, message.clone())
            }
            _ => (
                notifications.auto_responder_active,
                notifications.auto_responder_message.clone(),
            ),
        };
        let ooo_options = vec![
            render_checkbox_option(
                "settings-notif-ooo-active",
                "Enabled",
                selected_active,
                false,
                move |this, cx| {
                    this.update_notification_settings_draft(
                        NotificationSectionDraft::AutomaticReplies {
                            active: !selected_active,
                            message: selected_message.clone(),
                        },
                        cx,
                    );
                },
                cx,
            ),
            Label::new("Message")
                .text_xs()
                .font_medium()
                .text_color(cx.theme().foreground)
                .into_any_element(),
            Input::new(&app.auto_responder_message_input)
                .small()
                .into_any_element(),
        ];
        items.push(render_notification_setting_section(
            NotificationSection::AutomaticReplies,
            "Automatic direct message replies",
            if notifications.auto_responder_active {
                "Enabled"
            } else {
                "Disabled"
            },
            "Set a custom message that will be automatically sent in response to Direct Messages. Mentions in Public and Private Channels will not trigger the automated reply. Enabling Automatic Replies sets your status to Out of Office and disables email and push notifications.",
            true,
            modal,
            ooo_options,
            cx,
        ));
    }

    if let Some(upsell_section) = highlight_upsell_at_bottom {
        items.push(upsell_section);
    }

    items
}

fn render_advanced_setting_section(
    section: AdvancedSection,
    title: &str,
    summary: &str,
    description: &str,
    modal: &UserSettingsModalState,
    options: Vec<AnyElement>,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_expanded = modal.expanded_advanced_section == Some(section);
    let key = match section {
        AdvancedSection::SendOnCtrlEnter => "send-on-ctrl-enter",
        AdvancedSection::Formatting => "formatting",
        AdvancedSection::JoinLeave => "join-leave",
        AdvancedSection::UnreadScrollPosition => "unread-scroll-position",
        AdvancedSection::DeactivateAccount => "deactivate-account",
    };

    render_setting_section_frame(
        SettingSectionFrame {
            key,
            is_expanded,
            title,
            summary,
            description,
            locked_notice: None,
            is_saving: modal.is_saving,
        },
        options,
        move |this, window, cx| {
            this.edit_advanced_settings_section(section, Some(window), cx);
        },
        |this, window, cx| {
            this.save_advanced_settings_section(Some(window), cx);
        },
        cx,
    )
}

fn render_deactivate_account_section(
    modal: &UserSettingsModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_expanded = modal.expanded_advanced_section == Some(AdvancedSection::DeactivateAccount);
    let is_busy = modal.is_busy();

    if !is_expanded {
        return div()
            .id("settings-row-deactivate-account")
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
                        Label::new("Deactivate Account")
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground),
                    )
                    .child(
                        Label::new("Click 'Edit' to deactivate your account")
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                Button::new("settings-edit-deactivate-account")
                    .small()
                    .ghost()
                    .disabled(is_busy)
                    .label("Edit")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.edit_advanced_settings_section(
                            AdvancedSection::DeactivateAccount,
                            Some(window),
                            cx,
                        );
                    })),
            )
            .into_any_element();
    }

    div()
        .id("settings-editor-deactivate-account")
        .v_flex()
        .w_full()
        .gap_3()
        .p_4()
        .bg(cx.theme().secondary)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            Label::new("Deactivate Account")
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground),
        )
        .child(
            Label::new(
                "Deactivating your account removes your ability to log in to this server and disables your access to all teams and channels. An administrator can reactivate your account later if needed.",
            )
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
                    Button::new("settings-deactivate-account-btn")
                        .small()
                        .danger()
                        .disabled(is_busy)
                        .label("Deactivate")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_deactivate_account_confirmation(cx);
                        })),
                )
                .child(
                    Button::new("settings-cancel-deactivate-account")
                        .small()
                        .ghost()
                        .disabled(is_busy)
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.cancel_settings_edit(Some(window), cx);
                        })),
                ),
        )
        .into_any_element()
}

fn render_deactivate_account_confirm_overlay(
    modal: &UserSettingsModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    let is_deactivating = modal.is_deactivating;
    div()
        .id("deactivate-account-confirm-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .bg(rgba(0x00000099))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.dismiss_deactivate_confirmation(cx);
            }),
        )
        .child(
            div()
                .id("deactivate-account-confirm-card")
                .w(px(440.))
                .max_w_full()
                .mx_4()
                .v_flex()
                .gap_4()
                .p_5()
                .rounded(px(12.))
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .shadow_lg()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Label::new("Confirm Deactivation")
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().foreground),
                )
                .child(
                    Label::new(
                        "Are you sure you want to deactivate your account? All of your active sessions will be signed out immediately, and you will no longer be able to sign in unless an administrator reactivates your account.",
                    )
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .pt_1()
                        .child(
                            Button::new("deactivate-confirm-cancel")
                                .small()
                                .ghost()
                                .disabled(is_deactivating)
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dismiss_deactivate_confirmation(cx);
                                })),
                        )
                        .child(
                            Button::new("deactivate-confirm-submit")
                                .small()
                                .danger()
                                .disabled(is_deactivating)
                                .label(if is_deactivating {
                                    "Deactivating..."
                                } else {
                                    "Yes, deactivate my account"
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_deactivate_account(window, cx);
                                })),
                        ),
                ),
        )
        .into_any_element()
}

fn render_settings_tab_button(
    id: &'static str,
    tab: UserSettingsTab,
    icon_name: AssetIconName,
    label: &'static str,
    modal: &UserSettingsModalState,
    cx: &mut Context<LoginApp>,
) -> AnyElement {
    div()
        .id(id)
        .h_flex()
        .w_full()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(px(6.))
        .cursor_pointer()
        .when(modal.active_tab == tab, |s| s.bg(cx.theme().accent))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.switch_user_settings_tab(tab, Some(window), cx);
        }))
        .child(icon(icon_name, 15., cx.theme().foreground, cx))
        .child(
            Label::new(label)
                .text_sm()
                .font_medium()
                .text_color(cx.theme().foreground),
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

    {
        let tz_draft = match &modal.draft {
            Some(DisplaySectionDraft::Timezone(draft)) => draft.clone(),
            _ => TimezoneDraft {
                use_automatic: resolved.user_timezone.uses_automatic(),
                automatic_timezone: system_iana_timezone(),
                manual_timezone: resolved.user_timezone.manual_timezone.clone(),
            },
        };
        let detected_label = if tz_draft.automatic_timezone.trim().is_empty() {
            "System timezone".to_string()
        } else {
            tz_draft.automatic_timezone.clone()
        };

        let mut tz_controls: Vec<AnyElement> = Vec::new();

        let toggle_draft = tz_draft.clone();
        tz_controls.push(
            div()
                .id("settings-tz-auto-checkbox")
                .h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2p5()
                .py_2()
                .rounded(px(6.))
                .border_1()
                .border_color(if tz_draft.use_automatic {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .bg(cx.theme().background)
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let mut next = toggle_draft.clone();
                    next.use_automatic = !next.use_automatic;
                    if !next.use_automatic && next.manual_timezone.trim().is_empty() {
                        next.manual_timezone = if !next.automatic_timezone.trim().is_empty() {
                            next.automatic_timezone.clone()
                        } else {
                            "UTC".to_string()
                        };
                    }
                    this.update_display_settings_draft(DisplaySectionDraft::Timezone(next), cx);
                }))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(16.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(if tz_draft.use_automatic {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .when(tz_draft.use_automatic, |this| {
                                    this.bg(cx.theme().primary).child(icon(
                                        AssetIconName::Check,
                                        11.,
                                        cx.theme().primary_foreground,
                                        cx,
                                    ))
                                }),
                        )
                        .child(
                            Label::new("Set automatically")
                                .text_sm()
                                .text_color(cx.theme().foreground),
                        ),
                )
                .child(
                    Label::new(format!("Detected: {detected_label}"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .into_any_element(),
        );

        if tz_draft.use_automatic {
            tz_controls.push(
                Label::new(format!(
                    "Using your operating system timezone ({detected_label})."
                ))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
            );
        } else {
            let matches = filter_iana_timezones(&app.timezone_search_query, 60);
            let selected_display = if tz_draft.manual_timezone.trim().is_empty() {
                "None".to_string()
            } else {
                tz_draft.manual_timezone.clone()
            };
            tz_controls.push(
                Label::new(format!("Selected: {selected_display}"))
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().foreground)
                    .into_any_element(),
            );
            tz_controls.push(
                Input::new(&app.timezone_search_input)
                    .small()
                    .into_any_element(),
            );
            tz_controls.push(
                div()
                    .id("settings-tz-list")
                    .v_flex()
                    .w_full()
                    .max_h(px(180.))
                    .overflow_y_scrollbar()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .p_1()
                    .gap_0p5()
                    .when(matches.is_empty(), |this| {
                        this.child(
                            div().p_2().child(
                                Label::new("No matching timezones")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                        )
                    })
                    .children(matches.into_iter().map(|tz_name| {
                        let is_selected = tz_draft.manual_timezone == tz_name;
                        let mut next_draft = tz_draft.clone();
                        next_draft.manual_timezone = tz_name.to_string();
                        div()
                            .id(SharedString::from(format!("settings-tz-opt-{tz_name}")))
                            .h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .when(is_selected, |s| s.bg(cx.theme().accent))
                            .hover(|s| s.bg(cx.theme().secondary_hover))
                            .child(
                                Label::new(tz_name.to_string())
                                    .text_xs()
                                    .text_color(cx.theme().foreground),
                            )
                            .when(is_selected, |this| {
                                this.child(icon(AssetIconName::Check, 13., cx.theme().primary, cx))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.update_display_settings_draft(
                                    DisplaySectionDraft::Timezone(next_draft.clone()),
                                    cx,
                                );
                            }))
                    }))
                    .into_any_element(),
            );
        }

        let summary = resolved.timezone_summary();
        sections.push(render_setting_section(
            DisplaySection::Timezone,
            "Timezone",
            &summary,
            "Select the timezone used for timestamps and date separators.",
            None,
            modal,
            tz_controls,
            cx,
        ));
    }

    {
        let (compact, colorize_usernames) = match modal.draft {
            Some(DisplaySectionDraft::MessageDisplay {
                compact,
                colorize_usernames,
            }) => (compact, colorize_usernames),
            _ => (
                resolved.message_display == MessageDisplay::Compact,
                resolved.colorize_usernames,
            ),
        };
        let mut options = vec![
            render_radio_option(
                "settings-message-display-clean",
                MessageDisplay::Clean.summary_label(),
                !compact,
                move |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::MessageDisplay {
                            compact: false,
                            colorize_usernames,
                        },
                        cx,
                    );
                },
                cx,
            ),
            render_radio_option(
                "settings-message-display-compact",
                MessageDisplay::Compact.summary_label(),
                compact,
                move |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::MessageDisplay {
                            compact: true,
                            colorize_usernames,
                        },
                        cx,
                    );
                },
                cx,
            ),
        ];

        if compact {
            options.push(
                div()
                    .id("settings-colorize-usernames-checkbox")
                    .h_flex()
                    .w_full()
                    .items_center()
                    .gap_2p5()
                    .pl_6()
                    .pr_2p5()
                    .py_2()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if colorize_usernames {
                        cx.theme().primary
                    } else {
                        cx.theme().border
                    })
                    .bg(cx.theme().background)
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_display_settings_draft(
                            DisplaySectionDraft::MessageDisplay {
                                compact: true,
                                colorize_usernames: !colorize_usernames,
                            },
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(16.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(if colorize_usernames {
                                cx.theme().primary
                            } else {
                                cx.theme().muted_foreground
                            })
                            .when(colorize_usernames, |this| {
                                this.bg(cx.theme().primary).child(icon(
                                    AssetIconName::Check,
                                    11.,
                                    cx.theme().primary_foreground,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        Label::new("Colorize usernames")
                            .text_sm()
                            .text_color(cx.theme().foreground),
                    )
                    .into_any_element(),
            );
        }

        sections.push(render_setting_section(
            DisplaySection::MessageDisplay,
            "Message Display",
            resolved.message_display_summary(),
            "Select how messages in a channel should be laid out.",
            None,
            modal,
            options,
            cx,
        ));
    }

    {
        let current = match modal.draft {
            Some(DisplaySectionDraft::ChannelDisplay(mode)) => mode,
            _ => resolved.channel_display_mode,
        };
        let options = vec![
            render_radio_option(
                "settings-channel-display-full",
                ChannelDisplayMode::Full.summary_label(),
                current == ChannelDisplayMode::Full,
                |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::ChannelDisplay(ChannelDisplayMode::Full),
                        cx,
                    );
                },
                cx,
            ),
            render_radio_option(
                "settings-channel-display-centered",
                ChannelDisplayMode::Centered.summary_label(),
                current == ChannelDisplayMode::Centered,
                |this, cx| {
                    this.update_display_settings_draft(
                        DisplaySectionDraft::ChannelDisplay(ChannelDisplayMode::Centered),
                        cx,
                    );
                },
                cx,
            ),
        ];
        sections.push(render_setting_section(
            DisplaySection::ChannelDisplay,
            "Channel Display",
            resolved.channel_display_mode_summary(),
            "Select the width of the center channel.",
            None,
            modal,
            options,
            cx,
        ));
    }

    struct BoolRadioSectionSpec {
        section: DisplaySection,
        title: &'static str,
        description: &'static str,
        summary: &'static str,
        current_value: bool,
        make_draft: fn(bool) -> DisplaySectionDraft,
        first_option: (&'static str, &'static str, bool),
        second_option: (&'static str, &'static str, bool),
        visible: bool,
    }

    for spec in [
        BoolRadioSectionSpec {
            section: DisplaySection::CollapsePreviews,
            title: "Default Appearance of Image Previews",
            description: "Set whether image previews are shown expanded or collapsed by default.",
            summary: resolved.collapse_previews_summary(),
            current_value: match modal.draft {
                Some(DisplaySectionDraft::CollapsePreviews(val)) => val,
                _ => resolved.collapse_previews,
            },
            make_draft: DisplaySectionDraft::CollapsePreviews,
            first_option: ("settings-collapse-previews-expanded", "Expanded", false),
            second_option: ("settings-collapse-previews-collapsed", "Collapsed", true),
            visible: true,
        },
        BoolRadioSectionSpec {
            section: DisplaySection::AvailabilityStatusOnPosts,
            title: "Show Online Availability on Profile Images",
            description: "When enabled, displays online, away, Do Not Disturb, or offline status indicators on user profile images in posts.",
            summary: resolved.availability_status_on_posts_summary(),
            current_value: match modal.draft {
                Some(DisplaySectionDraft::AvailabilityStatusOnPosts(val)) => val,
                _ => resolved.availability_status_on_posts,
            },
            make_draft: DisplaySectionDraft::AvailabilityStatusOnPosts,
            first_option: ("settings-availability-on", "On", true),
            second_option: ("settings-availability-off", "Off", false),
            visible: true,
        },
        BoolRadioSectionSpec {
            section: DisplaySection::CollapseCategoryWithUnreads,
            title: "Collapse Category with Unread Channels",
            description: "When collapsed, hide unread channels in the sidebar except the currently selected channel.",
            summary: resolved.collapse_category_with_unreads_summary(),
            current_value: match modal.draft {
                Some(DisplaySectionDraft::CollapseCategoryWithUnreads(val)) => val,
                _ => resolved.collapse_category_with_unreads,
            },
            make_draft: DisplaySectionDraft::CollapseCategoryWithUnreads,
            first_option: ("settings-collapse-category-unreads-on", "On", true),
            second_option: ("settings-collapse-category-unreads-off", "Off", false),
            visible: true,
        },
        BoolRadioSectionSpec {
            section: DisplaySection::ClickToOpenThreads,
            title: "Click to Open Threads",
            description: "When enabled, clicking anywhere on a message opens its reply thread.",
            summary: if resolved.click_to_reply { "On" } else { "Off" },
            current_value: match modal.draft {
                Some(DisplaySectionDraft::ClickToOpenThreads(val)) => val,
                _ => resolved.click_to_reply,
            },
            make_draft: DisplaySectionDraft::ClickToOpenThreads,
            first_option: ("settings-click-to-reply-on", "On", true),
            second_option: ("settings-click-to-reply-off", "Off", false),
            visible: true,
        },
        BoolRadioSectionSpec {
            section: DisplaySection::QuickReactions,
            title: "Quick Reactions on Messages",
            description: "Show quick reaction buttons on message hover and enable 1, 2, and 3 keyboard shortcuts.",
            summary: if resolved.one_click_reactions_enabled {
                "On"
            } else {
                "Off"
            },
            current_value: match modal.draft {
                Some(DisplaySectionDraft::QuickReactions(val)) => val,
                _ => resolved.one_click_reactions_enabled,
            },
            make_draft: DisplaySectionDraft::QuickReactions,
            first_option: ("settings-quick-reactions-on", "On", true),
            second_option: ("settings-quick-reactions-off", "Off", false),
            visible: resolved.emoji_picker_enabled,
        },
        BoolRadioSectionSpec {
            section: DisplaySection::RenderEmoticonsAsEmoji,
            title: "Render Emoticons as Emojis",
            description: "Convert standard ASCII emoticons like :) and :D into emojis when viewing messages.",
            summary: if resolved.render_emoticons_as_emoji {
                "On"
            } else {
                "Off"
            },
            current_value: match modal.draft {
                Some(DisplaySectionDraft::RenderEmoticonsAsEmoji(val)) => val,
                _ => resolved.render_emoticons_as_emoji,
            },
            make_draft: DisplaySectionDraft::RenderEmoticonsAsEmoji,
            first_option: ("settings-emoticons-on", "On", true),
            second_option: ("settings-emoticons-off", "Off", false),
            visible: true,
        },
    ] {
        if !spec.visible {
            continue;
        }
        let make_draft = spec.make_draft;
        let options = [spec.first_option, spec.second_option]
            .into_iter()
            .map(|(id, label, value)| {
                render_radio_option(
                    id,
                    label,
                    spec.current_value == value,
                    move |this, cx| {
                        this.update_display_settings_draft(make_draft(value), cx);
                    },
                    cx,
                )
            })
            .collect();
        sections.push(render_setting_section(
            spec.section,
            spec.title,
            spec.summary,
            spec.description,
            None,
            modal,
            options,
            cx,
        ));
    }

    div()
        .id("user-settings-modal-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000066))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.close_user_settings(Some(window), cx);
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
                .occlude()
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
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_user_settings(Some(window), cx);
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
                                .child(render_settings_tab_button(
                                    "user-settings-tab-notifications",
                                    UserSettingsTab::Notifications,
                                    AssetIconName::Bell,
                                    "Notifications",
                                    modal,
                                    cx,
                                ))
                                .child(render_settings_tab_button(
                                    "user-settings-tab-display",
                                    UserSettingsTab::Display,
                                    AssetIconName::Monitor,
                                    "Display",
                                    modal,
                                    cx,
                                ))
                                .child(render_settings_tab_button(
                                    "user-settings-tab-sidebar",
                                    UserSettingsTab::Sidebar,
                                    AssetIconName::List,
                                    "Sidebar",
                                    modal,
                                    cx,
                                ))
                                .child(render_settings_tab_button(
                                    "user-settings-tab-advanced",
                                    UserSettingsTab::Advanced,
                                    AssetIconName::Settings,
                                    "Advanced",
                                    modal,
                                    cx,
                                )),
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
                                            Label::new(modal.active_tab.header_title())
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
                                        .v_flex()
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .overflow_y_scrollbar()
                                        .id(match modal.active_tab {
                                            UserSettingsTab::Notifications => {
                                                "user-settings-notifications-scroll"
                                            }
                                            UserSettingsTab::Display => {
                                                "user-settings-display-scroll"
                                            }
                                            UserSettingsTab::Sidebar => {
                                                "user-settings-sidebar-scroll"
                                            }
                                            UserSettingsTab::Advanced => {
                                                "user-settings-advanced-scroll"
                                            }
                                        })
                                        .children(match modal.active_tab {
                                            UserSettingsTab::Notifications => {
                                                let notifications = app.notification_settings();
                                                render_notification_sections(
                                                    app,
                                                    modal,
                                                    &notifications,
                                                    cx,
                                                )
                                            }
                                            UserSettingsTab::Display => sections,
                                            UserSettingsTab::Sidebar => {
                                                let sidebar = app.sidebar_settings();
                                                let selected_group_unreads = match modal.sidebar_draft {
                                                    Some(SidebarSectionDraft::GroupUnreadChannels(
                                                        v,
                                                    )) => v,
                                                    _ => sidebar.show_unread_section,
                                                };
                                                let group_unreads_options = vec![
                                                    render_radio_option(
                                                        "settings-group-unreads-on",
                                                        "On",
                                                        selected_group_unreads,
                                                        |this, cx| {
                                                            this.update_sidebar_settings_draft(
                                                                SidebarSectionDraft::GroupUnreadChannels(true),
                                                                cx,
                                                            );
                                                        },
                                                        cx,
                                                    ),
                                                    render_radio_option(
                                                        "settings-group-unreads-off",
                                                        "Off",
                                                        !selected_group_unreads,
                                                        |this, cx| {
                                                            this.update_sidebar_settings_draft(
                                                                SidebarSectionDraft::GroupUnreadChannels(false),
                                                                cx,
                                                            );
                                                        },
                                                        cx,
                                                    ),
                                                ];
                                                let selected_limit = match modal.sidebar_draft {
                                                    Some(SidebarSectionDraft::LimitVisibleDmsGms(
                                                        v,
                                                    )) => v,
                                                    _ => sidebar.limit_visible_dms_gms,
                                                };
                                                let dm_limit_options = sidebar
                                                    .limit_visible_dms_gms_options()
                                                    .into_iter()
                                                    .map(|(value, label)| {
                                                        render_radio_option(
                                                            format!("settings-dm-limit-{value}"),
                                                            &label,
                                                            selected_limit == value,
                                                            move |this, cx| {
                                                                this.update_sidebar_settings_draft(
                                                                    SidebarSectionDraft::LimitVisibleDmsGms(value),
                                                                    cx,
                                                                );
                                                            },
                                                            cx,
                                                        )
                                                    })
                                                    .collect();
                                                vec![
                                                    render_sidebar_setting_section(
                                                        SidebarSection::GroupUnreadChannels,
                                                        "Group unread channels separately",
                                                        sidebar.group_unread_channels_summary(),
                                                        "When enabled, all unread channels and direct messages will be grouped together in the sidebar.",
                                                        modal,
                                                        group_unreads_options,
                                                        cx,
                                                    ),
                                                    render_sidebar_setting_section(
                                                        SidebarSection::LimitVisibleDmsGms,
                                                        "Number of direct messages to show",
                                                        &sidebar.limit_visible_dms_gms_summary(),
                                                        "",
                                                        modal,
                                                        dm_limit_options,
                                                        cx,
                                                    ),
                                                ]
                                            }
                                            UserSettingsTab::Advanced => {
                                                let advanced = app.advanced_settings();
                                                let selected_send_mode = match modal.advanced_draft {
                                                    Some(AdvancedSectionDraft::SendOnCtrlEnter(
                                                        mode,
                                                    )) => mode,
                                                    _ => advanced.send_on_ctrl_enter,
                                                };
                                                let ctrl_send_options = [
                                                    (
                                                        "settings-ctrl-send-on",
                                                        SendOnCtrlEnterMode::On,
                                                    ),
                                                    (
                                                        "settings-ctrl-send-code-blocks",
                                                        SendOnCtrlEnterMode::CodeBlocksOnly,
                                                    ),
                                                    (
                                                        "settings-ctrl-send-off",
                                                        SendOnCtrlEnterMode::Off,
                                                    ),
                                                ]
                                                .into_iter()
                                                .map(|(id, mode)| {
                                                    render_radio_option(
                                                        id,
                                                        mode.summary_label(),
                                                        selected_send_mode == mode,
                                                        move |this, cx| {
                                                            this.update_advanced_settings_draft(
                                                                AdvancedSectionDraft::SendOnCtrlEnter(
                                                                    mode,
                                                                ),
                                                                cx,
                                                            );
                                                        },
                                                        cx,
                                                    )
                                                })
                                                .collect();

                                                let selected_formatting = match modal.advanced_draft
                                                {
                                                    Some(AdvancedSectionDraft::Formatting(val)) => {
                                                        val
                                                    }
                                                    _ => advanced.formatting,
                                                };
                                                let formatting_options =
                                                    render_advanced_bool_radio_options(
                                                        "settings-formatting",
                                                        selected_formatting,
                                                        AdvancedSectionDraft::Formatting,
                                                        cx,
                                                    );

                                                let selected_join_leave = match modal.advanced_draft
                                                {
                                                    Some(AdvancedSectionDraft::JoinLeave(val)) => {
                                                        val
                                                    }
                                                    _ => advanced.join_leave,
                                                };
                                                let join_leave_options =
                                                    render_advanced_bool_radio_options(
                                                        "settings-join-leave",
                                                        selected_join_leave,
                                                        AdvancedSectionDraft::JoinLeave,
                                                        cx,
                                                    );
                                                let selected_unread_scroll = match modal
                                                    .advanced_draft
                                                {
                                                    Some(
                                                        AdvancedSectionDraft::UnreadScrollPosition(
                                                            position,
                                                        ),
                                                    ) => position,
                                                    _ => advanced.unread_scroll_position,
                                                };
                                                let unread_scroll_options = [
                                                    (
                                                        "settings-unread-scroll-left-off",
                                                        UnreadScrollPosition::StartFromLeftOff,
                                                    ),
                                                    (
                                                        "settings-unread-scroll-newest",
                                                        UnreadScrollPosition::StartFromNewest,
                                                    ),
                                                ]
                                                .into_iter()
                                                .map(|(id, position)| {
                                                    render_radio_option(
                                                        id,
                                                        position.summary_label(),
                                                        selected_unread_scroll == position,
                                                        move |this, cx| {
                                                            this.update_advanced_settings_draft(
                                                                AdvancedSectionDraft::UnreadScrollPosition(
                                                                    position,
                                                                ),
                                                                cx,
                                                            );
                                                        },
                                                        cx,
                                                    )
                                                })
                                                .collect();

                                                let mut advanced_sections = vec![
                                                    render_advanced_setting_section(
                                                        AdvancedSection::SendOnCtrlEnter,
                                                        AdvancedSettings::send_on_ctrl_enter_title(),
                                                        advanced.send_on_ctrl_enter_summary(),
                                                        AdvancedSettings::send_on_ctrl_enter_help(),
                                                        modal,
                                                        ctrl_send_options,
                                                        cx,
                                                    ),
                                                    render_advanced_setting_section(
                                                        AdvancedSection::Formatting,
                                                        "Enable Post Formatting",
                                                        advanced.formatting_summary(),
                                                        "If enabled, posts will be formatted to create links, show emoji, style the text, and add line breaks. By default, this setting is enabled.",
                                                        modal,
                                                        formatting_options,
                                                        cx,
                                                    ),
                                                    render_advanced_setting_section(
                                                        AdvancedSection::JoinLeave,
                                                        "Enable Join/Leave Messages",
                                                        advanced.join_leave_summary(),
                                                        "When \"On\", System Messages saying a user has joined or left a channel will be visible. When \"Off\", System Messages about joining or leaving a channel will be hidden. A message will still show up when you are added to a channel, so you can receive a notification.",
                                                        modal,
                                                        join_leave_options,
                                                        cx,
                                                    ),
                                                    render_advanced_setting_section(
                                                        AdvancedSection::UnreadScrollPosition,
                                                        AdvancedSettings::unread_scroll_position_title(),
                                                        advanced.unread_scroll_position_summary(),
                                                        "Choose where to scroll when opening an unread channel.",
                                                        modal,
                                                        unread_scroll_options,
                                                        cx,
                                                    ),
                                                ];
                                                if advanced.show_deactivate_account {
                                                    advanced_sections.push(
                                                        render_deactivate_account_section(
                                                            modal, cx,
                                                        ),
                                                    );
                                                }
                                                advanced_sections
                                            }
                                        }),
                                ),
                        ),
                ),
        )
        .when(modal.confirm_deactivate_account, |this| {
            this.child(render_deactivate_account_confirm_overlay(modal, cx))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mattermost::{
        ClientLicense, MattermostUser, Preference, ServerClientConfig, UserTimezone,
    };

    fn pref(category: &str, name: &str, value: &str) -> Preference {
        Preference {
            user_id: "u1".to_string(),
            category: category.to_string(),
            name: name.to_string(),
            value: value.to_string(),
        }
    }

    fn resolve_test_settings(
        preferences: &[Preference],
        config: &ServerClientConfig,
        license: &ClientLicense,
    ) -> DisplaySettings {
        DisplaySettings::resolve(preferences, &UserTimezone::default(), config, license)
    }

    #[test]
    fn display_settings_resolve_defaults_and_user_preferences() {
        let resolved_default = resolve_test_settings(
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
        let resolved_custom = resolve_test_settings(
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
            resolve_test_settings(&on_pref, &disabled, &ClientLicense::default());
        assert!(!resolved_disabled.show_collapsed_reply_threads);
        assert!(!resolved_disabled.collapsed_reply_threads);

        let always_on = ServerClientConfig {
            collapsed_threads: "always_on".to_string(),
            ..Default::default()
        };
        let resolved_always_on =
            resolve_test_settings(&off_pref, &always_on, &ClientLicense::default());
        assert!(!resolved_always_on.show_collapsed_reply_threads);
        assert!(resolved_always_on.collapsed_reply_threads);

        let default_on = ServerClientConfig {
            collapsed_threads: "default_on".to_string(),
            ..Default::default()
        };
        let resolved_default_on_unset =
            resolve_test_settings(&[], &default_on, &ClientLicense::default());
        assert!(resolved_default_on_unset.show_collapsed_reply_threads);
        assert!(resolved_default_on_unset.collapsed_reply_threads);

        let resolved_default_on_off =
            resolve_test_settings(&off_pref, &default_on, &ClientLicense::default());
        assert!(resolved_default_on_off.show_collapsed_reply_threads);
        assert!(!resolved_default_on_off.collapsed_reply_threads);

        let default_off = ServerClientConfig {
            collapsed_threads: "default_off".to_string(),
            ..Default::default()
        };
        let resolved_default_off_unset =
            resolve_test_settings(&[], &default_off, &ClientLicense::default());
        assert!(resolved_default_off_unset.show_collapsed_reply_threads);
        assert!(!resolved_default_off_unset.collapsed_reply_threads);

        let resolved_default_off_on =
            resolve_test_settings(&on_pref, &default_off, &ClientLicense::default());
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
            resolve_test_settings(&[], &config, &ClientLicense::default());
        assert_eq!(
            resolved_server_default.teammate_name_display,
            TeammateNameDisplay::NicknameFullName
        );
        // Config lock alone (without license flag) does not lock.
        assert!(!resolved_server_default.teammate_name_display_locked);

        let resolved_unlocked_user =
            resolve_test_settings(&user_pref, &config, &ClientLicense::default());
        assert!(!resolved_unlocked_user.teammate_name_display_locked);
        assert_eq!(
            resolved_unlocked_user.teammate_name_display,
            TeammateNameDisplay::FullName
        );

        // Config + license lock forces server setting and marks section locked.
        let locked_license = ClientLicense {
            is_licensed: "true".to_string(),
            lock_teammate_name_display: "true".to_string(),
            ..Default::default()
        };
        let resolved_locked = resolve_test_settings(&user_pref, &config, &locked_license);
        assert!(resolved_locked.teammate_name_display_locked);
        assert_eq!(
            resolved_locked.teammate_name_display,
            TeammateNameDisplay::NicknameFullName
        );
    }

    #[test]
    fn user_settings_modal_single_section_draft_and_immediate_revert() {
        let resolved = resolve_test_settings(
            &[],
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        let mut modal = UserSettingsModalState::open();
        assert_eq!(modal.active_tab, UserSettingsTab::Notifications);
        assert!(modal.switch_tab(UserSettingsTab::Display));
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
            ..Default::default()
        };
        let locked_license = ClientLicense {
            is_licensed: "true".to_string(),
            lock_teammate_name_display: "true".to_string(),
            ..Default::default()
        };
        let resolved = resolve_test_settings(&[], &hidden_crt, &locked_license);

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
        let mut user_tz = UserTimezone::default();
        let resolved = resolve_test_settings(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.begin_edit(DisplaySection::ClockDisplay, &resolved));
        modal.set_draft(DisplaySectionDraft::ClockDisplay(true));

        let pending = modal
            .prepare_save("u1", &resolved, &mut prefs, &mut user_tz)
            .expect("save should produce pending payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preference save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(
            pref_pending.payload[0],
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
        modal.finish_save_err(
            "Server rejected".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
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
        let resolved_after = resolve_test_settings(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(modal.begin_edit(DisplaySection::ThreadedDiscussions, &resolved_after));
        modal.set_draft(DisplaySectionDraft::ThreadedDiscussions(true));
        let pending_crt = modal
            .prepare_save("u1", &resolved_after, &mut prefs, &mut user_tz)
            .expect("CRT save should produce pending payload");
        let PendingSettingsSave::Preferences(crt_pending) = &pending_crt else {
            panic!("expected preference save");
        };
        assert_eq!(
            crt_pending.payload,
            vec![pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_COLLAPSED_REPLY_THREADS,
                "on"
            )]
        );
        assert_eq!(prefs.len(), 4);
        modal.finish_save_err(
            "Network error".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending_crt,
        );
        assert_eq!(prefs.len(), 3);
        assert!(!prefs.iter().any(|p| p.name == PREF_COLLAPSED_REPLY_THREADS));

        // Teammate name display emits only name_format.
        assert!(modal.begin_edit(DisplaySection::TeammateNameDisplay, &resolved_after));
        modal.set_draft(DisplaySectionDraft::TeammateNameDisplay(
            TeammateNameDisplay::FullName,
        ));
        let pending_name = modal
            .prepare_save("u1", &resolved_after, &mut prefs, &mut user_tz)
            .expect("Name format save should produce pending payload");
        let PendingSettingsSave::Preferences(name_pending) = &pending_name else {
            panic!("expected preference save");
        };
        assert_eq!(
            name_pending.payload,
            vec![pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_NAME_FORMAT,
                "full_name"
            )]
        );
        modal.finish_save_ok();
        assert!(!modal.is_saving);
    }

    #[test]
    fn resolve_timezone_handles_automatic_manual_and_unrecognized_fallback() {
        let system_tz = jiff::tz::TimeZone::get("America/Los_Angeles").unwrap();

        let auto_tz = crate::mattermost::UserTimezone {
            use_automatic_timezone: "true".to_string(),
            automatic_timezone: "America/Los_Angeles".to_string(),
            manual_timezone: "Asia/Tokyo".to_string(),
        };
        assert_eq!(resolve_timezone(&auto_tz, &system_tz), system_tz);

        let manual_valid = crate::mattermost::UserTimezone {
            use_automatic_timezone: "false".to_string(),
            automatic_timezone: "America/Los_Angeles".to_string(),
            manual_timezone: "Asia/Tokyo".to_string(),
        };
        assert_eq!(
            resolve_timezone(&manual_valid, &system_tz),
            jiff::tz::TimeZone::get("Asia/Tokyo").unwrap()
        );

        let manual_invalid = crate::mattermost::UserTimezone {
            use_automatic_timezone: "false".to_string(),
            automatic_timezone: "America/Los_Angeles".to_string(),
            manual_timezone: "Mars/Olympus".to_string(),
        };
        assert_eq!(resolve_timezone(&manual_invalid, &system_tz), system_tz);

        let manual_empty = crate::mattermost::UserTimezone {
            use_automatic_timezone: "false".to_string(),
            automatic_timezone: "America/Los_Angeles".to_string(),
            manual_timezone: String::new(),
        };
        assert_eq!(resolve_timezone(&manual_empty, &system_tz), system_tz);

        let default_resolved = DisplaySettings::resolve_with_system_tz(
            &[],
            &crate::mattermost::UserTimezone::default(),
            &ServerClientConfig::default(),
            &ClientLicense::default(),
            &system_tz,
        );
        assert_eq!(default_resolved.timezone, system_tz);
        assert!(default_resolved.timezone_summary().ends_with("(Automatic)"));
    }

    #[test]
    fn filter_iana_timezones_matches_case_insensitively_and_normalizes_spaces() {
        let all = available_iana_timezones();
        assert!(!all.is_empty());
        assert!(all.iter().any(|z| z == "UTC"));
        assert!(all.iter().any(|z| z == "America/New_York"));

        let ny = filter_iana_timezones("new york", 20);
        assert!(ny.contains(&"America/New_York"));

        let tokyo = filter_iana_timezones("tokyo", 20);
        assert!(tokyo.contains(&"Asia/Tokyo"));

        let limited = filter_iana_timezones("", 5);
        assert_eq!(limited.len(), 5);
    }

    #[test]
    fn save_timezone_section_applies_optimistically_and_rolls_back_on_error() {
        let mut prefs = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_USE_MILITARY_TIME,
            "false",
        )];
        let mut user_tz = UserTimezone {
            use_automatic_timezone: "true".to_string(),
            automatic_timezone: "America/Los_Angeles".to_string(),
            manual_timezone: "UTC".to_string(),
        };
        let resolved = DisplaySettings::resolve(
            &prefs,
            &user_tz,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.begin_edit(DisplaySection::Timezone, &resolved));
        modal.set_draft(DisplaySectionDraft::Timezone(TimezoneDraft {
            use_automatic: false,
            automatic_timezone: "America/Los_Angeles".to_string(),
            manual_timezone: "Europe/London".to_string(),
        }));
        modal.cancel_edit();
        assert!(user_tz.uses_automatic());
        assert_eq!(user_tz.manual_timezone, "UTC");

        // Re-open, select manual Europe/London, and prepare_save.
        assert!(modal.begin_edit(DisplaySection::Timezone, &resolved));
        modal.set_draft(DisplaySectionDraft::Timezone(TimezoneDraft {
            use_automatic: false,
            automatic_timezone: "America/Los_Angeles".to_string(),
            manual_timezone: "Europe/London".to_string(),
        }));
        let pending = modal
            .prepare_save("u1", &resolved, &mut prefs, &mut user_tz)
            .expect("timezone save should produce pending patch");
        let PendingSettingsSave::Timezone(tz_pending) = &pending else {
            panic!("expected timezone pending save");
        };
        assert_eq!(
            tz_pending.payload,
            UserTimezone {
                use_automatic_timezone: "false".to_string(),
                automatic_timezone: "America/Los_Angeles".to_string(),
                manual_timezone: "Europe/London".to_string(),
            }
        );
        // Optimistic update applied immediately, preferences untouched.
        assert!(!user_tz.uses_automatic());
        assert_eq!(user_tz.manual_timezone, "Europe/London");
        assert_eq!(prefs.len(), 1);
        assert!(modal.is_saving);

        // API error rolls back user_timezone.
        modal.finish_save_err(
            "Patch rejected".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert!(!modal.is_saving);
        assert_eq!(modal.error.as_deref(), Some("Patch rejected"));
        assert!(user_tz.uses_automatic());
        assert_eq!(user_tz.manual_timezone, "UTC");

        // Saving automatic emits useAutomaticTimezone = "true".
        let resolved_auto = DisplaySettings::resolve(
            &prefs,
            &user_tz,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(modal.begin_edit(DisplaySection::Timezone, &resolved_auto));
        modal.set_draft(DisplaySectionDraft::Timezone(TimezoneDraft {
            use_automatic: true,
            automatic_timezone: "Asia/Kolkata".to_string(),
            manual_timezone: "UTC".to_string(),
        }));
        let pending_auto = modal
            .prepare_save("u1", &resolved_auto, &mut prefs, &mut user_tz)
            .expect("automatic timezone save should produce pending patch");
        let PendingSettingsSave::Timezone(auto_payload) = &pending_auto else {
            panic!("expected timezone pending save");
        };
        assert_eq!(auto_payload.payload.use_automatic_timezone, "true");
        assert_eq!(auto_payload.payload.automatic_timezone, "Asia/Kolkata");
        modal.finish_save_ok();
    }

    #[test]
    fn display_settings_resolve_message_and_channel_display_preferences() {
        let defaults = resolve_test_settings(
            &[],
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert_eq!(defaults.message_display, MessageDisplay::Clean);
        assert!(defaults.colorize_usernames);
        assert_eq!(defaults.channel_display_mode, ChannelDisplayMode::Full);

        let custom_prefs = vec![
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_MESSAGE_DISPLAY, "compact"),
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_COLORIZE_USERNAMES, "false"),
            pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_CHANNEL_DISPLAY_MODE,
                "centered",
            ),
        ];
        let custom = resolve_test_settings(
            &custom_prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert_eq!(custom.message_display, MessageDisplay::Compact);
        assert!(!custom.colorize_usernames);
        assert_eq!(custom.channel_display_mode, ChannelDisplayMode::Centered);

        let invalid_prefs = vec![
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_MESSAGE_DISPLAY, "unknown"),
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_COLORIZE_USERNAMES, "maybe"),
            pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_CHANNEL_DISPLAY_MODE,
                "narrow",
            ),
        ];
        let fallback = resolve_test_settings(
            &invalid_prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert_eq!(fallback.message_display, MessageDisplay::Clean);
        assert!(fallback.colorize_usernames);
        assert_eq!(fallback.channel_display_mode, ChannelDisplayMode::Full);
    }

    #[test]
    fn save_message_display_emits_surgical_payload_and_rolls_back_on_error() {
        let mut prefs = vec![
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME, "true"),
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_MESSAGE_DISPLAY, "clean"),
        ];
        let mut user_tz = UserTimezone::default();
        let resolved = resolve_test_settings(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.begin_edit(DisplaySection::MessageDisplay, &resolved));
        assert_eq!(modal.expanded_section, Some(DisplaySection::MessageDisplay));
        assert_eq!(
            modal.draft,
            Some(DisplaySectionDraft::MessageDisplay {
                compact: false,
                colorize_usernames: true,
            })
        );

        modal.set_draft(DisplaySectionDraft::MessageDisplay {
            compact: true,
            colorize_usernames: false,
        });
        let pending = modal
            .prepare_save("u1", &resolved, &mut prefs, &mut user_tz)
            .expect("message display save should produce pending payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preference save");
        };
        assert_eq!(pref_pending.payload.len(), 2);
        assert_eq!(
            pref_pending.payload,
            vec![
                pref(DISPLAY_SETTINGS_CATEGORY, PREF_MESSAGE_DISPLAY, "compact"),
                pref(DISPLAY_SETTINGS_CATEGORY, PREF_COLORIZE_USERNAMES, "false"),
            ]
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_MESSAGE_DISPLAY),
            Some("compact")
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_COLORIZE_USERNAMES),
            Some("false")
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME),
            Some("true")
        );

        modal.finish_save_err(
            "Network error".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_MESSAGE_DISPLAY),
            Some("clean")
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_COLORIZE_USERNAMES),
            None
        );
    }

    #[test]
    fn save_channel_display_emits_surgical_payload_and_rolls_back_on_error() {
        let mut prefs = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_MESSAGE_DISPLAY,
            "compact",
        )];
        let mut user_tz = UserTimezone::default();
        let resolved = resolve_test_settings(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.begin_edit(DisplaySection::ChannelDisplay, &resolved));
        assert_eq!(modal.expanded_section, Some(DisplaySection::ChannelDisplay));
        assert_eq!(
            modal.draft,
            Some(DisplaySectionDraft::ChannelDisplay(
                ChannelDisplayMode::Full
            ))
        );

        modal.set_draft(DisplaySectionDraft::ChannelDisplay(
            ChannelDisplayMode::Centered,
        ));
        let pending = modal
            .prepare_save("u1", &resolved, &mut prefs, &mut user_tz)
            .expect("channel display save should produce pending payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preference save");
        };
        assert_eq!(
            pref_pending.payload,
            vec![pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_CHANNEL_DISPLAY_MODE,
                "centered",
            )]
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_CHANNEL_DISPLAY_MODE),
            Some("centered")
        );

        modal.finish_save_err("Server 500".to_string(), &mut prefs, &mut user_tz, &pending);
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_CHANNEL_DISPLAY_MODE),
            None
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_MESSAGE_DISPLAY),
            Some("compact")
        );
    }

    #[test]
    fn collapse_previews_defaults_to_expanded_and_respects_preference() {
        let default_resolved = DisplaySettings::resolve(
            &[],
            &UserTimezone::default(),
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(!default_resolved.collapse_previews);
        assert_eq!(default_resolved.collapse_previews_summary(), "Expanded");
        assert!(default_resolved.can_edit(DisplaySection::CollapsePreviews));

        let collapsed_prefs = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_COLLAPSE_PREVIEWS,
            "true",
        )];
        let collapsed_resolved = DisplaySettings::resolve(
            &collapsed_prefs,
            &UserTimezone::default(),
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(collapsed_resolved.collapse_previews);
        assert_eq!(collapsed_resolved.collapse_previews_summary(), "Collapsed");

        let expanded_prefs = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_COLLAPSE_PREVIEWS,
            "false",
        )];
        let expanded_resolved = DisplaySettings::resolve(
            &expanded_prefs,
            &UserTimezone::default(),
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(!expanded_resolved.collapse_previews);
        assert_eq!(expanded_resolved.collapse_previews_summary(), "Expanded");
    }

    #[test]
    fn collapse_previews_edit_save_and_rollback_cycle() {
        let mut prefs = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_USE_MILITARY_TIME,
            "true",
        )];
        let mut user_tz = UserTimezone::default();
        let resolved = DisplaySettings::resolve(
            &prefs,
            &user_tz,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );

        let mut modal = UserSettingsModalState::open();
        assert!(modal.begin_edit(DisplaySection::CollapsePreviews, &resolved));
        assert_eq!(
            modal.expanded_section,
            Some(DisplaySection::CollapsePreviews)
        );
        assert_eq!(
            modal.draft,
            Some(DisplaySectionDraft::CollapsePreviews(false))
        );

        modal.set_draft(DisplaySectionDraft::CollapsePreviews(true));
        let pending = modal
            .prepare_save("u1", &resolved, &mut prefs, &mut user_tz)
            .expect("collapse_previews save should produce pending preferences");

        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preferences pending save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(pref_pending.payload[0].category, DISPLAY_SETTINGS_CATEGORY);
        assert_eq!(pref_pending.payload[0].name, PREF_COLLAPSE_PREVIEWS);
        assert_eq!(pref_pending.payload[0].value, "true");
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_COLLAPSE_PREVIEWS),
            Some("true")
        );

        modal.finish_save_err(
            "Network failure".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert!(!modal.is_saving);
        assert_eq!(modal.error.as_deref(), Some("Network failure"));
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_COLLAPSE_PREVIEWS),
            None
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME),
            Some("true")
        );
    }

    #[test]
    fn should_clear_image_preview_overrides_only_when_collapse_previews_is_saved() {
        let collapse_pending = PendingSettingsSave::Preferences(PendingPreferenceSave {
            payload: vec![pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_COLLAPSE_PREVIEWS,
                "true",
            )],
            backup: Vec::new(),
        });
        assert!(collapse_pending.clears_image_preview_overrides());

        let clock_pending = PendingSettingsSave::Preferences(PendingPreferenceSave {
            payload: vec![pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_USE_MILITARY_TIME,
                "true",
            )],
            backup: Vec::new(),
        });
        assert!(!clock_pending.clears_image_preview_overrides());

        let tz_pending = PendingSettingsSave::Timezone(PendingTimezoneSave {
            payload: UserTimezone::default(),
            previous: UserTimezone::default(),
        });
        assert!(!tz_pending.clears_image_preview_overrides());
    }

    #[test]
    fn display_settings_click_reactions_emoticons_resolve_gate_and_save_surgically() {
        let defaults = resolve_test_settings(
            &[],
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(defaults.click_to_reply);
        assert!(defaults.one_click_reactions_enabled);
        assert!(defaults.emoji_picker_enabled);
        assert!(defaults.quick_reactions_active());
        assert!(defaults.render_emoticons_as_emoji);
        assert!(defaults.can_edit(DisplaySection::ClickToOpenThreads));
        assert!(defaults.can_edit(DisplaySection::QuickReactions));
        assert!(defaults.can_edit(DisplaySection::RenderEmoticonsAsEmoji));

        let prefs = vec![
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_CLICK_TO_REPLY, "false"),
            pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_ONE_CLICK_REACTIONS_ENABLED,
                "false",
            ),
            pref(
                DISPLAY_SETTINGS_CATEGORY,
                PREF_RENDER_EMOTICONS_AS_EMOJI,
                "false",
            ),
        ];
        let custom = resolve_test_settings(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(!custom.click_to_reply);
        assert!(!custom.one_click_reactions_enabled);
        assert!(!custom.quick_reactions_active());
        assert!(!custom.render_emoticons_as_emoji);

        let disabled_picker = ServerClientConfig {
            enable_emoji_picker: "false".to_string(),
            ..Default::default()
        };
        let gated = resolve_test_settings(&[], &disabled_picker, &ClientLicense::default());
        assert!(!gated.emoji_picker_enabled);
        assert!(!gated.quick_reactions_active());
        assert!(!gated.can_edit(DisplaySection::QuickReactions));

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(!modal.begin_edit(DisplaySection::QuickReactions, &gated));

        // Surgical save & rollback for each of the three sections.
        let mut stored_prefs = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_USE_MILITARY_TIME,
            "true",
        )];
        let mut user_tz = UserTimezone::default();

        for (section, draft, expected_name) in [
            (
                DisplaySection::ClickToOpenThreads,
                DisplaySectionDraft::ClickToOpenThreads(false),
                PREF_CLICK_TO_REPLY,
            ),
            (
                DisplaySection::QuickReactions,
                DisplaySectionDraft::QuickReactions(false),
                PREF_ONE_CLICK_REACTIONS_ENABLED,
            ),
            (
                DisplaySection::RenderEmoticonsAsEmoji,
                DisplaySectionDraft::RenderEmoticonsAsEmoji(false),
                PREF_RENDER_EMOTICONS_AS_EMOJI,
            ),
        ] {
            let resolved = DisplaySettings::resolve(
                &stored_prefs,
                &user_tz,
                &ServerClientConfig::default(),
                &ClientLicense::default(),
            );
            assert!(modal.begin_edit(section, &resolved));
            modal.set_draft(draft);
            let pending = modal
                .prepare_save("u1", &resolved, &mut stored_prefs, &mut user_tz)
                .expect("section save should produce pending preferences");
            let PendingSettingsSave::Preferences(pref_pending) = &pending else {
                panic!("expected preferences pending save");
            };
            assert_eq!(pref_pending.payload.len(), 1);
            assert_eq!(pref_pending.payload[0].name, expected_name);
            assert_eq!(pref_pending.payload[0].value, "false");
            assert_eq!(
                find_preference(&stored_prefs, DISPLAY_SETTINGS_CATEGORY, expected_name),
                Some("false")
            );

            modal.finish_save_err(
                "Save failed".to_string(),
                &mut stored_prefs,
                &mut user_tz,
                &pending,
            );
            assert_eq!(
                find_preference(&stored_prefs, DISPLAY_SETTINGS_CATEGORY, expected_name),
                None
            );
        }
        assert_eq!(
            find_preference(
                &stored_prefs,
                DISPLAY_SETTINGS_CATEGORY,
                PREF_USE_MILITARY_TIME
            ),
            Some("true")
        );
    }

    #[test]
    fn availability_status_on_posts_defaults_true_and_saves_surgically_with_rollback() {
        let default_resolved = resolve_test_settings(
            &[],
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(default_resolved.availability_status_on_posts);
        assert_eq!(
            default_resolved.availability_status_on_posts_summary(),
            "On"
        );
        assert!(default_resolved.can_edit(DisplaySection::AvailabilityStatusOnPosts));

        let mut prefs = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_AVAILABILITY_STATUS_ON_POSTS,
            "false",
        )];
        let resolved_off = resolve_test_settings(
            &prefs,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(!resolved_off.availability_status_on_posts);
        assert_eq!(resolved_off.availability_status_on_posts_summary(), "Off");

        let mut modal = UserSettingsModalState::open();
        let mut user_tz = UserTimezone::default();
        assert!(modal.begin_edit(DisplaySection::AvailabilityStatusOnPosts, &resolved_off));
        assert_eq!(
            modal.draft,
            Some(DisplaySectionDraft::AvailabilityStatusOnPosts(false))
        );

        modal.set_draft(DisplaySectionDraft::AvailabilityStatusOnPosts(true));
        let pending = modal
            .prepare_save("u1", &resolved_off, &mut prefs, &mut user_tz)
            .expect("availability status save should produce pending preferences");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preference pending save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(
            pref_pending.payload[0].name,
            PREF_AVAILABILITY_STATUS_ON_POSTS
        );
        assert_eq!(pref_pending.payload[0].value, "true");
        assert_eq!(
            find_preference(
                &prefs,
                DISPLAY_SETTINGS_CATEGORY,
                PREF_AVAILABILITY_STATUS_ON_POSTS
            ),
            Some("true")
        );

        modal.finish_save_err(
            "Network timeout".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert_eq!(
            find_preference(
                &prefs,
                DISPLAY_SETTINGS_CATEGORY,
                PREF_AVAILABILITY_STATUS_ON_POSTS
            ),
            Some("false")
        );
    }

    #[test]
    fn collapse_category_with_unreads_defaults_false_and_saves_surgically_with_rollback() {
        let mut prefs = vec![Preference {
            user_id: "u1".to_string(),
            category: DISPLAY_SETTINGS_CATEGORY.to_string(),
            name: PREF_USE_MILITARY_TIME.to_string(),
            value: "true".to_string(),
        }];
        let mut user_tz = UserTimezone::default();
        let resolved = DisplaySettings::resolve(
            &prefs,
            &user_tz,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(!resolved.collapse_category_with_unreads);
        assert_eq!(resolved.collapse_category_with_unreads_summary(), "Off");
        assert!(resolved.can_edit(DisplaySection::CollapseCategoryWithUnreads));

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.begin_edit(DisplaySection::CollapseCategoryWithUnreads, &resolved));
        assert_eq!(
            modal.draft,
            Some(DisplaySectionDraft::CollapseCategoryWithUnreads(false))
        );
        modal.set_draft(DisplaySectionDraft::CollapseCategoryWithUnreads(true));

        let pending = modal
            .prepare_save("u1", &resolved, &mut prefs, &mut user_tz)
            .expect("collapse_category_with_unreads save should produce pending payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preferences pending save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(
            pref_pending.payload[0].name,
            PREF_COLLAPSE_CATEGORY_WITH_UNREADS
        );
        assert_eq!(pref_pending.payload[0].value, "true");

        let resolved_optimistic = DisplaySettings::resolve(
            &prefs,
            &user_tz,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(resolved_optimistic.collapse_category_with_unreads);
        assert_eq!(
            resolved_optimistic.collapse_category_with_unreads_summary(),
            "On"
        );

        modal.finish_save_err(
            "Network error".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        let resolved_rolled_back = DisplaySettings::resolve(
            &prefs,
            &user_tz,
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        assert!(!resolved_rolled_back.collapse_category_with_unreads);
        assert_eq!(prefs.len(), 1);
    }

    #[test]
    fn sidebar_settings_resolve_limit_visible_dms_gms_defaults_40_and_preserves_all_and_custom() {
        for invalid in [None, Some(""), Some("0"), Some("abc")] {
            let prefs = invalid
                .map(|v| {
                    vec![pref(
                        SIDEBAR_SETTINGS_CATEGORY,
                        PREF_LIMIT_VISIBLE_DMS_GMS,
                        v,
                    )]
                })
                .unwrap_or_default();
            let resolved = SidebarSettings::resolve(&prefs, &ServerClientConfig::default());
            assert_eq!(resolved.limit_visible_dms_gms, 40);
            assert_eq!(resolved.limit_visible_dms_gms_summary(), "40");
            assert_eq!(
                resolved.limit_visible_dms_gms_options(),
                vec![
                    (10, "10".to_string()),
                    (15, "15".to_string()),
                    (20, "20".to_string()),
                    (40, "40".to_string()),
                ]
            );
        }

        for std_val in [10usize, 15, 20, 40] {
            let prefs = vec![pref(
                SIDEBAR_SETTINGS_CATEGORY,
                PREF_LIMIT_VISIBLE_DMS_GMS,
                &std_val.to_string(),
            )];
            let resolved = SidebarSettings::resolve(&prefs, &ServerClientConfig::default());
            assert_eq!(resolved.limit_visible_dms_gms, std_val);
            assert_eq!(
                resolved.limit_visible_dms_gms_summary(),
                std_val.to_string()
            );
            assert_eq!(resolved.limit_visible_dms_gms_options().len(), 4);
        }

        let prefs_all = vec![pref(
            SIDEBAR_SETTINGS_CATEGORY,
            PREF_LIMIT_VISIBLE_DMS_GMS,
            "10000",
        )];
        let resolved_all = SidebarSettings::resolve(&prefs_all, &ServerClientConfig::default());
        assert_eq!(resolved_all.limit_visible_dms_gms, 10000);
        assert_eq!(resolved_all.limit_visible_dms_gms_summary(), "All");
        assert_eq!(
            resolved_all.limit_visible_dms_gms_options(),
            vec![
                (10, "10".to_string()),
                (15, "15".to_string()),
                (20, "20".to_string()),
                (40, "40".to_string()),
                (10000, "All".to_string()),
            ]
        );

        let prefs_custom = vec![pref(
            SIDEBAR_SETTINGS_CATEGORY,
            PREF_LIMIT_VISIBLE_DMS_GMS,
            "75",
        )];
        let resolved_custom =
            SidebarSettings::resolve(&prefs_custom, &ServerClientConfig::default());
        assert_eq!(resolved_custom.limit_visible_dms_gms, 75);
        assert_eq!(resolved_custom.limit_visible_dms_gms_summary(), "75");
        assert_eq!(
            resolved_custom.limit_visible_dms_gms_options(),
            vec![
                (10, "10".to_string()),
                (15, "15".to_string()),
                (20, "20".to_string()),
                (40, "40".to_string()),
                (75, "75".to_string()),
            ]
        );
    }

    #[test]
    fn user_settings_modal_switch_tab_discards_draft_clears_error_and_blocks_while_saving() {
        let resolved = resolve_test_settings(
            &Vec::new(),
            &ServerClientConfig::default(),
            &ClientLicense::default(),
        );
        let mut modal = UserSettingsModalState::open();
        assert_eq!(modal.active_tab, UserSettingsTab::Notifications);
        assert!(modal.switch_tab(UserSettingsTab::Display));
        assert_eq!(modal.active_tab, UserSettingsTab::Display);
        modal.finish_refresh(Some("Refresh failed".to_string()));
        assert!(modal.begin_edit(DisplaySection::ClockDisplay, &resolved));
        modal.set_draft(DisplaySectionDraft::ClockDisplay(true));
        modal.error = Some("Stale error".to_string());

        assert!(modal.switch_tab(UserSettingsTab::Sidebar));
        assert_eq!(modal.active_tab, UserSettingsTab::Sidebar);
        assert_eq!(modal.expanded_section, None);
        assert_eq!(modal.draft, None);
        assert_eq!(modal.error, None);

        modal.is_saving = true;
        modal.error = Some("In flight".to_string());
        assert!(!modal.switch_tab(UserSettingsTab::Display));
        assert_eq!(modal.active_tab, UserSettingsTab::Sidebar);
        assert_eq!(modal.error.as_deref(), Some("In flight"));

        modal.finish_save_ok();
        assert!(modal.switch_tab(UserSettingsTab::Display));
        assert_eq!(modal.active_tab, UserSettingsTab::Display);
        assert_eq!(modal.error, None);
    }

    #[test]
    fn sidebar_settings_limit_visible_dms_gms_edit_save_and_rollback_cycle() {
        let mut prefs = vec![
            pref(
                SIDEBAR_SETTINGS_CATEGORY,
                PREF_LIMIT_VISIBLE_DMS_GMS,
                "10000",
            ),
            pref(DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME, "true"),
        ];
        let mut user_tz = UserTimezone::default();
        let resolved_sidebar = SidebarSettings::resolve(&prefs, &ServerClientConfig::default());
        assert_eq!(resolved_sidebar.limit_visible_dms_gms, 10000);

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.switch_tab(UserSettingsTab::Sidebar));
        assert!(modal.begin_edit_sidebar(SidebarSection::LimitVisibleDmsGms, &resolved_sidebar));
        assert_eq!(
            modal.expanded_sidebar_section,
            Some(SidebarSection::LimitVisibleDmsGms)
        );
        assert_eq!(
            modal.sidebar_draft,
            Some(SidebarSectionDraft::LimitVisibleDmsGms(10000))
        );

        modal.set_sidebar_draft(SidebarSectionDraft::LimitVisibleDmsGms(15));
        let pending = modal
            .prepare_sidebar_save("u1", &mut prefs)
            .expect("sidebar limit save should produce pending payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preferences pending save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(pref_pending.payload[0].user_id, "u1");
        assert_eq!(pref_pending.payload[0].category, SIDEBAR_SETTINGS_CATEGORY);
        assert_eq!(pref_pending.payload[0].name, PREF_LIMIT_VISIBLE_DMS_GMS);
        assert_eq!(pref_pending.payload[0].value, "15");
        assert!(modal.is_saving);
        assert_eq!(modal.expanded_sidebar_section, None);

        let optimistic_sidebar = SidebarSettings::resolve(&prefs, &ServerClientConfig::default());
        assert_eq!(optimistic_sidebar.limit_visible_dms_gms, 15);
        assert_eq!(optimistic_sidebar.limit_visible_dms_gms_summary(), "15");
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME),
            Some("true")
        );

        modal.finish_save_err(
            "Server rejected".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert!(!modal.is_saving);
        assert_eq!(modal.error.as_deref(), Some("Server rejected"));
        let rolled_back = SidebarSettings::resolve(&prefs, &ServerClientConfig::default());
        assert_eq!(rolled_back.limit_visible_dms_gms, 10000);
        assert_eq!(rolled_back.limit_visible_dms_gms_summary(), "All");

        // Switching tabs discards any active sidebar draft too.
        assert!(modal.begin_edit_sidebar(SidebarSection::LimitVisibleDmsGms, &rolled_back));
        assert!(modal.switch_tab(UserSettingsTab::Display));
        assert_eq!(modal.expanded_sidebar_section, None);
        assert_eq!(modal.sidebar_draft, None);
    }

    #[test]
    fn advanced_settings_resolve_send_on_ctrl_enter_defaults_and_modes() {
        let config = ServerClientConfig::default();
        let default_resolved = AdvancedSettings::resolve(&[], &config);
        assert_eq!(
            default_resolved.send_on_ctrl_enter,
            SendOnCtrlEnterMode::CodeBlocksOnly
        );
        assert_eq!(
            default_resolved.send_on_ctrl_enter_summary(),
            "On only for code blocks starting with ```"
        );

        let on_prefs = vec![
            pref(ADVANCED_SETTINGS_CATEGORY, PREF_SEND_ON_CTRL_ENTER, "true"),
            pref(
                ADVANCED_SETTINGS_CATEGORY,
                PREF_CODE_BLOCK_CTRL_ENTER,
                "false",
            ),
        ];
        assert_eq!(
            AdvancedSettings::resolve(&on_prefs, &config).send_on_ctrl_enter,
            SendOnCtrlEnterMode::On
        );
        assert_eq!(
            AdvancedSettings::resolve(&on_prefs, &config).send_on_ctrl_enter_summary(),
            "On for all messages"
        );

        let code_only_prefs = vec![
            pref(ADVANCED_SETTINGS_CATEGORY, PREF_SEND_ON_CTRL_ENTER, "false"),
            pref(
                ADVANCED_SETTINGS_CATEGORY,
                PREF_CODE_BLOCK_CTRL_ENTER,
                "true",
            ),
        ];
        assert_eq!(
            AdvancedSettings::resolve(&code_only_prefs, &config).send_on_ctrl_enter,
            SendOnCtrlEnterMode::CodeBlocksOnly
        );

        let off_prefs = vec![
            pref(ADVANCED_SETTINGS_CATEGORY, PREF_SEND_ON_CTRL_ENTER, "false"),
            pref(
                ADVANCED_SETTINGS_CATEGORY,
                PREF_CODE_BLOCK_CTRL_ENTER,
                "false",
            ),
        ];
        assert_eq!(
            AdvancedSettings::resolve(&off_prefs, &config).send_on_ctrl_enter,
            SendOnCtrlEnterMode::Off
        );
        assert_eq!(
            AdvancedSettings::resolve(&off_prefs, &config).send_on_ctrl_enter_summary(),
            "Off"
        );

        let invalid_prefs = vec![
            pref(
                ADVANCED_SETTINGS_CATEGORY,
                PREF_SEND_ON_CTRL_ENTER,
                "invalid",
            ),
            pref(
                ADVANCED_SETTINGS_CATEGORY,
                PREF_CODE_BLOCK_CTRL_ENTER,
                "invalid",
            ),
        ];
        assert_eq!(
            AdvancedSettings::resolve(&invalid_prefs, &config).send_on_ctrl_enter,
            SendOnCtrlEnterMode::CodeBlocksOnly
        );
    }

    #[test]
    fn advanced_settings_send_on_ctrl_enter_edit_save_rollback_and_3_tab_lifecycle() {
        let config = ServerClientConfig::default();
        let mut prefs = vec![pref(
            DISPLAY_SETTINGS_CATEGORY,
            PREF_USE_MILITARY_TIME,
            "true",
        )];
        let mut user_tz = UserTimezone::default();
        let resolved_adv = AdvancedSettings::resolve(&prefs, &config);
        assert_eq!(
            resolved_adv.send_on_ctrl_enter,
            SendOnCtrlEnterMode::CodeBlocksOnly
        );

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.switch_tab(UserSettingsTab::Advanced));
        assert_eq!(modal.active_tab, UserSettingsTab::Advanced);

        assert!(modal.begin_edit_advanced(AdvancedSection::SendOnCtrlEnter, &resolved_adv));
        assert_eq!(
            modal.expanded_advanced_section,
            Some(AdvancedSection::SendOnCtrlEnter)
        );
        assert_eq!(
            modal.advanced_draft,
            Some(AdvancedSectionDraft::SendOnCtrlEnter(
                SendOnCtrlEnterMode::CodeBlocksOnly
            ))
        );

        modal.set_advanced_draft(AdvancedSectionDraft::SendOnCtrlEnter(
            SendOnCtrlEnterMode::On,
        ));
        let pending = modal
            .prepare_advanced_save("u1", &mut prefs)
            .expect("advanced save should produce paired preference payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preferences pending save");
        };
        assert_eq!(pref_pending.payload.len(), 2);
        assert_eq!(pref_pending.payload[0].user_id, "u1");
        assert_eq!(pref_pending.payload[0].category, ADVANCED_SETTINGS_CATEGORY);
        assert_eq!(pref_pending.payload[0].name, PREF_SEND_ON_CTRL_ENTER);
        assert_eq!(pref_pending.payload[0].value, "true");
        assert_eq!(pref_pending.payload[1].user_id, "u1");
        assert_eq!(pref_pending.payload[1].category, ADVANCED_SETTINGS_CATEGORY);
        assert_eq!(pref_pending.payload[1].name, PREF_CODE_BLOCK_CTRL_ENTER);
        assert_eq!(pref_pending.payload[1].value, "true");
        assert!(modal.is_saving);
        assert_eq!(modal.expanded_advanced_section, None);

        // In-flight save blocks tab switching and editing.
        assert!(!modal.switch_tab(UserSettingsTab::Display));
        assert_eq!(modal.active_tab, UserSettingsTab::Advanced);
        assert!(!modal.begin_edit_advanced(AdvancedSection::SendOnCtrlEnter, &resolved_adv));

        // Optimistic apply is immediately visible while unrelated prefs remain untouched.
        assert_eq!(
            AdvancedSettings::resolve(&prefs, &config).send_on_ctrl_enter,
            SendOnCtrlEnterMode::On
        );
        assert_eq!(
            find_preference(&prefs, DISPLAY_SETTINGS_CATEGORY, PREF_USE_MILITARY_TIME),
            Some("true")
        );

        // Server error rolls back both paired preferences and surfaces inline error.
        modal.finish_save_err(
            "Server rejected".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert!(!modal.is_saving);
        assert_eq!(modal.error.as_deref(), Some("Server rejected"));
        assert_eq!(
            AdvancedSettings::resolve(&prefs, &config).send_on_ctrl_enter,
            SendOnCtrlEnterMode::CodeBlocksOnly
        );

        // Switching across tabs discards active advanced draft and clears error.
        let rolled_back = AdvancedSettings::resolve(&prefs, &config);
        assert!(modal.begin_edit_advanced(AdvancedSection::SendOnCtrlEnter, &rolled_back));
        modal.error = Some("Stale".to_string());
        assert!(modal.switch_tab(UserSettingsTab::Sidebar));
        assert_eq!(modal.active_tab, UserSettingsTab::Sidebar);
        assert_eq!(modal.expanded_advanced_section, None);
        assert_eq!(modal.advanced_draft, None);
        assert_eq!(modal.error, None);
    }

    #[test]
    fn advanced_settings_formatting_resolution_and_surgical_save_rollback() {
        let config = ServerClientConfig::default();
        let default_resolved = AdvancedSettings::resolve(&[], &config);
        assert!(default_resolved.formatting);
        assert_eq!(default_resolved.formatting_summary(), "On");

        let off_prefs = vec![pref(ADVANCED_SETTINGS_CATEGORY, PREF_FORMATTING, "false")];
        let off_resolved = AdvancedSettings::resolve(&off_prefs, &config);
        assert!(!off_resolved.formatting);
        assert_eq!(off_resolved.formatting_summary(), "Off");

        let invalid_prefs = vec![pref(
            ADVANCED_SETTINGS_CATEGORY,
            PREF_FORMATTING,
            "not-a-bool",
        )];
        assert!(AdvancedSettings::resolve(&invalid_prefs, &config).formatting);

        let mut prefs = vec![pref(
            ADVANCED_SETTINGS_CATEGORY,
            PREF_SEND_ON_CTRL_ENTER,
            "true",
        )];
        let mut user_tz = UserTimezone::default();
        let resolved = AdvancedSettings::resolve(&prefs, &config);
        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.switch_tab(UserSettingsTab::Advanced));
        assert!(modal.begin_edit_advanced(AdvancedSection::Formatting, &resolved));
        assert_eq!(
            modal.expanded_advanced_section,
            Some(AdvancedSection::Formatting)
        );
        assert_eq!(
            modal.advanced_draft,
            Some(AdvancedSectionDraft::Formatting(true))
        );

        modal.set_advanced_draft(AdvancedSectionDraft::Formatting(false));
        let pending = modal
            .prepare_advanced_save("u1", &mut prefs)
            .expect("formatting save should produce payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preferences pending save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(pref_pending.payload[0].category, ADVANCED_SETTINGS_CATEGORY);
        assert_eq!(pref_pending.payload[0].name, PREF_FORMATTING);
        assert_eq!(pref_pending.payload[0].value, "false");
        assert!(!AdvancedSettings::resolve(&prefs, &config).formatting);
        assert_eq!(
            find_preference(&prefs, ADVANCED_SETTINGS_CATEGORY, PREF_SEND_ON_CTRL_ENTER),
            Some("true")
        );

        modal.finish_save_err(
            "Network error".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert!(AdvancedSettings::resolve(&prefs, &config).formatting);
        assert_eq!(modal.error.as_deref(), Some("Network error"));
    }

    #[test]
    fn advanced_settings_join_leave_fallback_and_surgical_save_rollback() {
        let config_default = ServerClientConfig::default();
        assert!(AdvancedSettings::resolve(&[], &config_default).join_leave);
        assert_eq!(
            AdvancedSettings::resolve(&[], &config_default).join_leave_summary(),
            "On"
        );

        let config_off = ServerClientConfig {
            enable_join_leave_message_by_default: "false".to_string(),
            ..ServerClientConfig::default()
        };
        assert!(!AdvancedSettings::resolve(&[], &config_off).join_leave);
        assert_eq!(
            AdvancedSettings::resolve(&[], &config_off).join_leave_summary(),
            "Off"
        );

        let config_on = ServerClientConfig {
            enable_join_leave_message_by_default: "true".to_string(),
            ..ServerClientConfig::default()
        };
        assert!(AdvancedSettings::resolve(&[], &config_on).join_leave);

        // Explicit user preference overrides ServerClientConfig fallback.
        let explicit_on = vec![pref(ADVANCED_SETTINGS_CATEGORY, PREF_JOIN_LEAVE, "true")];
        assert!(AdvancedSettings::resolve(&explicit_on, &config_off).join_leave);

        let explicit_off = vec![pref(ADVANCED_SETTINGS_CATEGORY, PREF_JOIN_LEAVE, "false")];
        assert!(!AdvancedSettings::resolve(&explicit_off, &config_on).join_leave);

        // Surgical save + rollback.
        let mut prefs = vec![pref(ADVANCED_SETTINGS_CATEGORY, PREF_FORMATTING, "true")];
        let mut user_tz = UserTimezone::default();
        let resolved = AdvancedSettings::resolve(&prefs, &config_off);
        assert!(!resolved.join_leave);

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.switch_tab(UserSettingsTab::Advanced));
        assert!(modal.begin_edit_advanced(AdvancedSection::JoinLeave, &resolved));
        assert_eq!(
            modal.expanded_advanced_section,
            Some(AdvancedSection::JoinLeave)
        );
        assert_eq!(
            modal.advanced_draft,
            Some(AdvancedSectionDraft::JoinLeave(false))
        );

        modal.set_advanced_draft(AdvancedSectionDraft::JoinLeave(true));
        let pending = modal
            .prepare_advanced_save("u1", &mut prefs)
            .expect("join_leave save should produce payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preferences pending save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(pref_pending.payload[0].category, ADVANCED_SETTINGS_CATEGORY);
        assert_eq!(pref_pending.payload[0].name, PREF_JOIN_LEAVE);
        assert_eq!(pref_pending.payload[0].value, "true");
        assert!(AdvancedSettings::resolve(&prefs, &config_off).join_leave);

        modal.finish_save_err(
            "Save failed".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert!(!AdvancedSettings::resolve(&prefs, &config_off).join_leave);
        assert_eq!(
            find_preference(&prefs, ADVANCED_SETTINGS_CATEGORY, PREF_FORMATTING),
            Some("true")
        );
    }

    #[test]
    fn advanced_settings_resolve_unread_scroll_position_defaults_and_modes() {
        let config = ServerClientConfig::default();
        let default_resolved = AdvancedSettings::resolve(&[], &config);
        assert_eq!(
            default_resolved.unread_scroll_position,
            UnreadScrollPosition::StartFromLeftOff
        );
        assert_eq!(
            default_resolved.unread_scroll_position_summary(),
            "Start me where I left off"
        );

        let newest_prefs = vec![pref(
            ADVANCED_SETTINGS_CATEGORY,
            PREF_UNREAD_SCROLL_POSITION,
            "start_from_newest",
        )];
        let newest_resolved = AdvancedSettings::resolve(&newest_prefs, &config);
        assert_eq!(
            newest_resolved.unread_scroll_position,
            UnreadScrollPosition::StartFromNewest
        );
        assert_eq!(
            newest_resolved.unread_scroll_position_summary(),
            "Start me at the newest message"
        );

        let left_off_prefs = vec![pref(
            ADVANCED_SETTINGS_CATEGORY,
            PREF_UNREAD_SCROLL_POSITION,
            "start_from_left_off",
        )];
        assert_eq!(
            AdvancedSettings::resolve(&left_off_prefs, &config).unread_scroll_position,
            UnreadScrollPosition::StartFromLeftOff
        );

        let invalid_prefs = vec![pref(
            ADVANCED_SETTINGS_CATEGORY,
            PREF_UNREAD_SCROLL_POSITION,
            "invalid",
        )];
        assert_eq!(
            AdvancedSettings::resolve(&invalid_prefs, &config).unread_scroll_position,
            UnreadScrollPosition::StartFromLeftOff
        );
    }

    #[test]
    fn advanced_settings_unread_scroll_position_edit_save_and_rollback() {
        let config = ServerClientConfig::default();
        let mut prefs = vec![pref(
            ADVANCED_SETTINGS_CATEGORY,
            PREF_SEND_ON_CTRL_ENTER,
            "true",
        )];
        let resolved_adv = AdvancedSettings::resolve(&prefs, &config);
        assert_eq!(
            resolved_adv.unread_scroll_position,
            UnreadScrollPosition::StartFromLeftOff
        );

        let mut modal = UserSettingsModalState::open();
        assert!(modal.switch_tab(UserSettingsTab::Advanced));
        assert!(modal.begin_edit_advanced(AdvancedSection::UnreadScrollPosition, &resolved_adv));
        assert_eq!(
            modal.expanded_advanced_section,
            Some(AdvancedSection::UnreadScrollPosition)
        );
        assert_eq!(
            modal.advanced_draft,
            Some(AdvancedSectionDraft::UnreadScrollPosition(
                UnreadScrollPosition::StartFromLeftOff
            ))
        );

        modal.set_advanced_draft(AdvancedSectionDraft::UnreadScrollPosition(
            UnreadScrollPosition::StartFromNewest,
        ));
        let pending = modal
            .prepare_advanced_save("u1", &mut prefs)
            .expect("expected pending save");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preference save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(pref_pending.payload[0].category, ADVANCED_SETTINGS_CATEGORY);
        assert_eq!(pref_pending.payload[0].name, PREF_UNREAD_SCROLL_POSITION);
        assert_eq!(pref_pending.payload[0].value, "start_from_newest");

        // Optimistic apply updated prefs immediately while preserving unrelated prefs.
        assert_eq!(
            AdvancedSettings::resolve(&prefs, &config).unread_scroll_position,
            UnreadScrollPosition::StartFromNewest
        );
        assert_eq!(
            find_preference(&prefs, ADVANCED_SETTINGS_CATEGORY, PREF_SEND_ON_CTRL_ENTER),
            Some("true")
        );

        // Simulated save error rolls back prefs and surfaces inline error.
        let mut tz = UserTimezone::default();
        modal.finish_save_err("network failure".to_string(), &mut prefs, &mut tz, &pending);
        assert_eq!(modal.error.as_deref(), Some("network failure"));
        assert_eq!(modal.expanded_advanced_section, None);
        assert_eq!(
            AdvancedSettings::resolve(&prefs, &config).unread_scroll_position,
            UnreadScrollPosition::StartFromLeftOff
        );
    }

    #[test]
    fn sidebar_settings_resolve_group_unread_channels_3_step_fallback() {
        let config_off = ServerClientConfig::default();
        let config_on = ServerClientConfig {
            experimental_group_unread_channels: "DEFAULT_ON".to_string(),
            ..ServerClientConfig::default()
        };

        // Step 3: fallback to ServerClientConfig.ExperimentalGroupUnreadChannels == "default_on".
        assert!(
            !SidebarSettings::resolve(&[], &config_off).show_unread_section,
            "default without config or prefs should be false"
        );
        let from_config = SidebarSettings::resolve(&[], &config_on);
        assert!(from_config.show_unread_section);
        assert_eq!(from_config.group_unread_channels_summary(), "On");

        // Step 2: legacy sidebar_settings / "" JSON .unreads_at_top overrides config.
        let legacy_on = vec![pref(
            SIDEBAR_SETTINGS_CATEGORY,
            "",
            r#"{"unreads_at_top":"true"}"#,
        )];
        assert!(SidebarSettings::resolve(&legacy_on, &config_off).show_unread_section);

        let legacy_off = vec![pref(
            SIDEBAR_SETTINGS_CATEGORY,
            "",
            r#"{"unreads_at_top":"false"}"#,
        )];
        assert!(!SidebarSettings::resolve(&legacy_off, &config_on).show_unread_section);

        // Invalid legacy JSON falls through to config.
        let legacy_invalid = vec![pref(SIDEBAR_SETTINGS_CATEGORY, "", "not-json")];
        assert!(SidebarSettings::resolve(&legacy_invalid, &config_on).show_unread_section);

        // Step 1: explicit sidebar_settings / show_unread_section overrides both legacy and config.
        let explicit_false = vec![
            pref(SIDEBAR_SETTINGS_CATEGORY, PREF_SHOW_UNREAD_SECTION, "false"),
            pref(
                SIDEBAR_SETTINGS_CATEGORY,
                "",
                r#"{"unreads_at_top":"true"}"#,
            ),
        ];
        let resolved_false = SidebarSettings::resolve(&explicit_false, &config_on);
        assert!(!resolved_false.show_unread_section);
        assert_eq!(resolved_false.group_unread_channels_summary(), "Off");

        let explicit_true = vec![
            pref(SIDEBAR_SETTINGS_CATEGORY, PREF_SHOW_UNREAD_SECTION, "true"),
            pref(
                SIDEBAR_SETTINGS_CATEGORY,
                "",
                r#"{"unreads_at_top":"false"}"#,
            ),
        ];
        assert!(SidebarSettings::resolve(&explicit_true, &config_off).show_unread_section);

        // Empty explicit preference falls through to legacy/config.
        let empty_explicit = vec![pref(
            SIDEBAR_SETTINGS_CATEGORY,
            PREF_SHOW_UNREAD_SECTION,
            "",
        )];
        assert!(SidebarSettings::resolve(&empty_explicit, &config_on).show_unread_section);
    }

    #[test]
    fn sidebar_settings_group_unread_channels_edit_save_and_rollback_cycle() {
        let mut prefs = vec![pref(
            SIDEBAR_SETTINGS_CATEGORY,
            PREF_LIMIT_VISIBLE_DMS_GMS,
            "20",
        )];
        let config = ServerClientConfig::default();
        let mut user_tz = UserTimezone::default();
        let resolved = SidebarSettings::resolve(&prefs, &config);
        assert!(!resolved.show_unread_section);

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.switch_tab(UserSettingsTab::Sidebar));
        assert!(modal.begin_edit_sidebar(SidebarSection::GroupUnreadChannels, &resolved));
        assert_eq!(
            modal.expanded_sidebar_section,
            Some(SidebarSection::GroupUnreadChannels)
        );
        assert_eq!(
            modal.sidebar_draft,
            Some(SidebarSectionDraft::GroupUnreadChannels(false))
        );

        modal.set_sidebar_draft(SidebarSectionDraft::GroupUnreadChannels(true));
        let pending = modal
            .prepare_sidebar_save("u1", &mut prefs)
            .expect("group unread channels save should produce pending payload");
        let PendingSettingsSave::Preferences(pref_pending) = &pending else {
            panic!("expected preferences pending save");
        };
        assert_eq!(pref_pending.payload.len(), 1);
        assert_eq!(pref_pending.payload[0].user_id, "u1");
        assert_eq!(pref_pending.payload[0].category, SIDEBAR_SETTINGS_CATEGORY);
        assert_eq!(pref_pending.payload[0].name, PREF_SHOW_UNREAD_SECTION);
        assert_eq!(pref_pending.payload[0].value, "true");

        let optimistic = SidebarSettings::resolve(&prefs, &config);
        assert!(optimistic.show_unread_section);
        assert_eq!(optimistic.group_unread_channels_summary(), "On");
        // Unrelated sidebar preference is preserved.
        assert_eq!(optimistic.limit_visible_dms_gms, 20);

        modal.finish_save_err(
            "Network error".to_string(),
            &mut prefs,
            &mut user_tz,
            &pending,
        );
        assert!(!modal.is_saving);
        assert_eq!(modal.error.as_deref(), Some("Network error"));
        let rolled_back = SidebarSettings::resolve(&prefs, &config);
        assert!(!rolled_back.show_unread_section);
        assert_eq!(rolled_back.group_unread_channels_summary(), "Off");
    }

    #[test]
    fn advanced_settings_deactivate_account_visibility_gating() {
        let email_user = MattermostUser {
            id: "u1".to_string(),
            auth_service: String::new(),
            ..MattermostUser::default()
        };
        let saml_user = MattermostUser {
            id: "u2".to_string(),
            auth_service: "saml".to_string(),
            ..MattermostUser::default()
        };
        let config_enabled = ServerClientConfig {
            enable_user_deactivation: "true".to_string(),
            ..ServerClientConfig::default()
        };
        let config_disabled = ServerClientConfig {
            enable_user_deactivation: "false".to_string(),
            ..ServerClientConfig::default()
        };

        assert!(
            AdvancedSettings::resolve_with_config(&[], &config_enabled, Some(&email_user))
                .show_deactivate_account
        );
        assert!(
            !AdvancedSettings::resolve_with_config(&[], &config_enabled, Some(&saml_user))
                .show_deactivate_account
        );
        assert!(
            !AdvancedSettings::resolve_with_config(&[], &config_disabled, Some(&email_user))
                .show_deactivate_account
        );
        assert!(
            !AdvancedSettings::resolve_with_config(
                &[],
                &ServerClientConfig::default(),
                Some(&email_user)
            )
            .show_deactivate_account
        );
        assert!(
            !AdvancedSettings::resolve_with_config(&[], &config_enabled, None)
                .show_deactivate_account
        );
    }

    #[test]
    fn advanced_settings_deactivate_account_confirmation_and_in_flight_guard() {
        let email_user = MattermostUser {
            id: "u1".to_string(),
            auth_service: String::new(),
            ..MattermostUser::default()
        };
        let config_enabled = ServerClientConfig {
            enable_user_deactivation: "true".to_string(),
            ..ServerClientConfig::default()
        };
        let visible =
            AdvancedSettings::resolve_with_config(&[], &config_enabled, Some(&email_user));
        let hidden = AdvancedSettings::resolve(&[], &ServerClientConfig::default());

        let mut modal = UserSettingsModalState::open();
        modal.finish_refresh(None);
        assert!(modal.switch_tab(UserSettingsTab::Advanced));

        // Hidden section cannot be edited or confirmed.
        assert!(!modal.begin_edit_advanced(AdvancedSection::DeactivateAccount, &hidden));
        assert!(!modal.open_deactivate_confirmation(&hidden));
        assert!(!modal.confirm_deactivate_account);

        // Visible section expands and opens confirmation overlay.
        assert!(modal.begin_edit_advanced(AdvancedSection::DeactivateAccount, &visible));
        assert_eq!(
            modal.expanded_advanced_section,
            Some(AdvancedSection::DeactivateAccount)
        );
        modal.error = Some("Stale".to_string());
        assert!(modal.open_deactivate_confirmation(&visible));
        assert!(modal.confirm_deactivate_account);
        assert_eq!(modal.error, None);

        // Dismissing confirmation leaves User Settings open.
        assert!(modal.dismiss_deactivate_confirmation());
        assert!(!modal.confirm_deactivate_account);

        // Switching tabs dismisses confirmation cleanly when not in flight.
        assert!(modal.open_deactivate_confirmation(&visible));
        assert!(modal.switch_tab(UserSettingsTab::Display));
        assert!(!modal.confirm_deactivate_account);
        assert_eq!(modal.expanded_advanced_section, None);

        // Re-open on Advanced tab and start deactivation.
        assert!(modal.switch_tab(UserSettingsTab::Advanced));
        assert!(modal.begin_edit_advanced(AdvancedSection::DeactivateAccount, &visible));
        assert!(!modal.start_deactivating()); // Cannot start without confirmation open.
        assert!(modal.open_deactivate_confirmation(&visible));
        assert!(modal.start_deactivating());
        assert!(modal.is_deactivating);
        assert!(!modal.can_close());

        // In-flight guard blocks duplicate submissions, dismissal, tab switch, and edits.
        assert!(!modal.start_deactivating());
        assert!(!modal.dismiss_deactivate_confirmation());
        assert!(modal.confirm_deactivate_account);
        assert!(!modal.switch_tab(UserSettingsTab::Display));
        assert_eq!(modal.active_tab, UserSettingsTab::Advanced);
        assert!(!modal.begin_edit_advanced(AdvancedSection::SendOnCtrlEnter, &visible));
        modal.cancel_edit();
        assert_eq!(
            modal.expanded_advanced_section,
            Some(AdvancedSection::DeactivateAccount)
        );

        // Step-1 failure clears in-flight state, dismisses confirmation, and surfaces inline error.
        modal.finish_deactivate_err("Failed to deactivate account");
        assert!(!modal.is_deactivating);
        assert!(!modal.confirm_deactivate_account);
        assert_eq!(modal.error.as_deref(), Some("Failed to deactivate account"));
        assert!(modal.can_close());
        assert!(modal.switch_tab(UserSettingsTab::Display));
    }

    #[test]
    fn user_settings_modal_defaults_to_notifications_tab_and_preserves_tab_guards() {
        let mut modal = UserSettingsModalState::open();
        assert_eq!(modal.active_tab, UserSettingsTab::Notifications);
        assert_eq!(modal.active_tab.header_title(), "Notification Settings");
        assert_eq!(
            UserSettingsTab::ALL,
            [
                UserSettingsTab::Notifications,
                UserSettingsTab::Display,
                UserSettingsTab::Sidebar,
                UserSettingsTab::Advanced,
            ]
        );

        assert!(modal.switch_tab(UserSettingsTab::Display));
        assert_eq!(modal.active_tab, UserSettingsTab::Display);
        assert_eq!(modal.active_tab.header_title(), "Display Settings");

        modal.is_saving = true;
        assert!(!modal.switch_tab(UserSettingsTab::Notifications));
        assert_eq!(modal.active_tab, UserSettingsTab::Display);

        modal.finish_save_ok();
        assert!(modal.switch_tab(UserSettingsTab::Notifications));
        assert_eq!(modal.active_tab, UserSettingsTab::Notifications);
    }

    #[test]
    fn notify_props_optimistic_apply_and_rollback_on_error_preserves_unknown_keys() {
        let mut prefs = Vec::new();
        let mut tz = UserTimezone::default();
        let mut notify_props = std::collections::HashMap::new();
        notify_props.insert("desktop".to_string(), "all".to_string());
        notify_props.insert("calls_mobile_sound".to_string(), "true".to_string());

        let mut modal = UserSettingsModalState::open();
        let pending = modal.prepare_notify_props_save(
            &mut notify_props,
            vec![("desktop".to_string(), "mention".to_string())],
        );
        assert!(modal.is_saving);
        assert_eq!(
            notify_props.get("desktop").map(String::as_str),
            Some("mention")
        );
        assert_eq!(
            notify_props.get("calls_mobile_sound").map(String::as_str),
            Some("true")
        );

        modal.finish_save_err_with_notify_props(
            "Network error".to_string(),
            &mut prefs,
            &mut tz,
            &mut notify_props,
            &pending,
        );
        assert!(!modal.is_saving);
        assert_eq!(modal.error.as_deref(), Some("Network error"));
        assert_eq!(notify_props.get("desktop").map(String::as_str), Some("all"));
        assert_eq!(
            notify_props.get("calls_mobile_sound").map(String::as_str),
            Some("true")
        );
    }

    #[test]
    fn notification_section5_mention_keywords_parse_summary_save_and_limits() {
        let mut notify_props = std::collections::HashMap::new();
        notify_props.insert("first_name".to_string(), "true".to_string());
        notify_props.insert("channel".to_string(), "true".to_string());
        notify_props.insert(
            "mention_keys".to_string(),
            "@alice, urgent, alice, deploy , , ".to_string(),
        );
        let user = MattermostUser {
            id: "u1".to_string(),
            username: "alice".to_string(),
            first_name: "Alice".to_string(),
            notify_props,
            ..Default::default()
        };

        let resolved = MentionKeywordsSettings::resolve(&user);
        assert!(resolved.has_first_name);
        assert!(resolved.first_name_enabled);
        assert!(resolved.username_enabled);
        assert!(resolved.channel_enabled);
        assert!(resolved.custom_keys_enabled);
        assert_eq!(resolved.custom_keys, vec!["urgent", "deploy"]);
        assert_eq!(
            resolved.collapsed_summary(),
            "\"@alice\", \"Alice\", \"@channel\", \"@all\", \"@here\", \"urgent\", \"deploy\""
        );

        let mut draft = resolved.to_draft();
        draft.first_name_enabled = false;
        draft.custom_keys_input = "ops, @alice, ops, SRE".to_string();
        let updates = draft.to_notify_props_updates(&user).unwrap();
        assert_eq!(
            updates,
            vec![
                ("first_name".to_string(), "false".to_string()),
                ("channel".to_string(), "true".to_string()),
                ("mention_keys".to_string(), "alice,ops,SRE".to_string()),
            ]
        );

        // Enforce 500-key limit
        let too_many = (0..=MAX_MENTION_KEYS)
            .map(|i| format!("k{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let over_count_draft = MentionKeywordsDraft {
            first_name_enabled: false,
            username_enabled: false,
            channel_enabled: false,
            custom_keys_enabled: true,
            custom_keys_input: too_many,
        };
        assert!(over_count_draft.to_notify_props_updates(&user).is_err());

        // Enforce 50,000-byte limit
        let long_key = "x".repeat(MAX_MENTION_KEYS_BYTES + 1);
        let over_bytes_draft = MentionKeywordsDraft {
            first_name_enabled: false,
            username_enabled: false,
            channel_enabled: false,
            custom_keys_enabled: true,
            custom_keys_input: long_key,
        };
        assert!(over_bytes_draft.to_notify_props_updates(&user).is_err());
    }

    #[test]
    fn notification_section6_highlight_keywords_license_gating_and_summary() {
        let mut notify_props = std::collections::HashMap::new();
        notify_props.insert("highlight_keys".to_string(), "outage, sev1".to_string());
        let user = MattermostUser {
            id: "u1".to_string(),
            username: "alice".to_string(),
            notify_props,
            ..Default::default()
        };

        // 1. Non-enterprise-ready: Hidden
        let non_ent = ServerClientConfig {
            build_enterprise_ready: "false".to_string(),
            ..ServerClientConfig::default()
        };
        let pro_license = ClientLicense {
            is_licensed: "true".to_string(),
            sku_short_name: "professional".to_string(),
            ..ClientLicense::default()
        };
        assert_eq!(
            resolve_highlight_keywords_visibility(&non_ent, &pro_license),
            HighlightKeywordsVisibility::Hidden
        );

        // 2. Enterprise-ready + starter/unlicensed: UpsellAtBottom, cannot edit
        let ent_ready = ServerClientConfig {
            build_enterprise_ready: "true".to_string(),
            ..ServerClientConfig::default()
        };
        let free_license = ClientLicense {
            is_licensed: "true".to_string(),
            sku_short_name: "starter".to_string(),
            ..ClientLicense::default()
        };
        assert_eq!(
            resolve_highlight_keywords_visibility(&ent_ready, &free_license),
            HighlightKeywordsVisibility::UpsellAtBottom
        );
        let mut modal = UserSettingsModalState::open();
        assert!(!modal.begin_edit_notification_keywords(
            NotificationSection::HighlightKeywords,
            &user,
            &ent_ready,
            &free_license,
        ));

        // 3. Enterprise-ready + licensed (non-starter): Editable, summary, save
        assert_eq!(
            resolve_highlight_keywords_visibility(&ent_ready, &pro_license),
            HighlightKeywordsVisibility::Editable
        );
        let resolved = HighlightKeywordsSettings::resolve(&user, &ent_ready, &pro_license);
        assert_eq!(resolved.collapsed_summary(), "outage, sev1");
        assert!(modal.begin_edit_notification_keywords(
            NotificationSection::HighlightKeywords,
            &user,
            &ent_ready,
            &pro_license,
        ));
        let empty_user = MattermostUser::default();
        assert_eq!(
            HighlightKeywordsSettings::resolve(&empty_user, &ent_ready, &pro_license)
                .collapsed_summary(),
            "None"
        );
    }

    #[test]
    fn are_desktop_and_mobile_settings_different_checks_missing_invalid_and_crt_mismatch() {
        let mut props = std::collections::HashMap::new();
        assert!(are_desktop_and_mobile_settings_different(&props, false));

        props.insert("desktop".to_string(), "mention".to_string());
        props.insert("push".to_string(), "mention".to_string());
        props.insert("desktop_threads".to_string(), "all".to_string());
        props.insert("push_threads".to_string(), "all".to_string());
        assert!(!are_desktop_and_mobile_settings_different(&props, false));
        assert!(!are_desktop_and_mobile_settings_different(&props, true));

        props.insert("push".to_string(), "all".to_string());
        assert!(are_desktop_and_mobile_settings_different(&props, false));

        props.insert("push".to_string(), "mention".to_string());
        props.insert("push_threads".to_string(), "mention".to_string());
        assert!(!are_desktop_and_mobile_settings_different(&props, false));
        assert!(are_desktop_and_mobile_settings_different(&props, true));

        props.insert("push".to_string(), "bogus".to_string());
        props.insert("push_threads".to_string(), "all".to_string());
        assert!(are_desktop_and_mobile_settings_different(&props, false));
    }

    #[test]
    fn desktop_and_mobile_draft_copies_desktop_to_push_when_unified_and_preserves_calls_keys() {
        let mut notify_props = std::collections::HashMap::new();
        notify_props.insert("desktop".to_string(), "mention".to_string());
        notify_props.insert("desktop_threads".to_string(), "all".to_string());
        notify_props.insert("push".to_string(), "none".to_string());
        notify_props.insert("push_threads".to_string(), "mention".to_string());
        notify_props.insert("calls_desktop_sound".to_string(), "true".to_string());
        notify_props.insert("calls_notification_sound".to_string(), "Calm".to_string());

        let config = ServerClientConfig {
            send_push_notifications: "true".to_string(),
            ..Default::default()
        };
        let resolved = NotificationSettings::resolve(&notify_props, &[], &config, true);
        assert!(resolved.different_mobile);

        let mut modal = UserSettingsModalState::open();
        assert!(modal.begin_edit_notification(NotificationSection::DesktopAndMobile, &resolved));
        modal.set_notification_draft(NotificationSectionDraft::DesktopAndMobile(
            DesktopAndMobileDraft {
                desktop: DesktopNotifyLevel::All,
                desktop_threads: ThreadNotifyLevel::Mention,
                different_mobile: false,
                push: DesktopNotifyLevel::None,
                push_threads: ThreadNotifyLevel::All,
                push_status: PushStatusLevel::Offline,
            },
        ));

        let mut prefs = Vec::new();
        let pending = modal
            .prepare_notification_save("u1", &resolved, &mut prefs, &mut notify_props)
            .expect("pending notification save");
        assert!(matches!(pending, PendingSettingsSave::NotifyProps(_)));
        assert_eq!(notify_props.get("desktop").map(String::as_str), Some("all"));
        assert_eq!(notify_props.get("push").map(String::as_str), Some("all"));
        assert_eq!(
            notify_props.get("desktop_threads").map(String::as_str),
            Some("mention")
        );
        assert_eq!(
            notify_props.get("push_threads").map(String::as_str),
            Some("mention")
        );
        assert_eq!(
            notify_props.get("push_status").map(String::as_str),
            Some("offline")
        );
        assert_eq!(
            notify_props.get("calls_desktop_sound").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            notify_props
                .get("calls_notification_sound")
                .map(String::as_str),
            Some("Calm")
        );
    }

    #[test]
    fn desktop_and_mobile_and_sounds_collapsed_summaries_match_upstream_matrix() {
        let mut notify_props = std::collections::HashMap::new();
        notify_props.insert("desktop".to_string(), "all".to_string());
        notify_props.insert("push".to_string(), "none".to_string());
        notify_props.insert(
            "desktop_notification_sound".to_string(),
            "default".to_string(),
        );

        let push_enabled = ServerClientConfig {
            send_push_notifications: "true".to_string(),
            ..Default::default()
        };
        let resolved = NotificationSettings::resolve(&notify_props, &[], &push_enabled, false);
        assert_eq!(
            resolved.desktop_and_mobile_summary(),
            "All new messages on desktop; nothing on mobile"
        );
        assert_eq!(resolved.desktop_sounds_summary(), "\"Bing\" for messages");

        notify_props.insert("push".to_string(), "all".to_string());
        notify_props.insert("desktop_sound".to_string(), "false".to_string());
        let resolved_same = NotificationSettings::resolve(&notify_props, &[], &push_enabled, false);
        assert_eq!(
            resolved_same.desktop_and_mobile_summary(),
            "All new messages"
        );
        assert_eq!(resolved_same.desktop_sounds_summary(), "No sound");

        let push_disabled = ServerClientConfig::default();
        notify_props.insert("desktop".to_string(), "mention".to_string());
        notify_props.insert("push".to_string(), "none".to_string());
        let resolved_no_push =
            NotificationSettings::resolve(&notify_props, &[], &push_disabled, false);
        assert_eq!(
            resolved_no_push.desktop_and_mobile_summary(),
            "Mentions, direct messages, and group messages"
        );
    }

    #[test]
    fn normalize_email_interval_matches_upstream_get_email_interval() {
        // Email disabled always normalizes to 0 regardless of batching or stored pref.
        assert_eq!(normalize_email_interval(false, true, Some("900")), 0);
        assert_eq!(normalize_email_interval(false, false, Some("30")), 0);
        assert_eq!(normalize_email_interval(false, true, None), 0);

        // Email enabled with batching on: 30, 900, 3600 kept; 0 -> 30; invalid/absent -> 900.
        assert_eq!(normalize_email_interval(true, true, Some("30")), 30);
        assert_eq!(normalize_email_interval(true, true, Some("900")), 900);
        assert_eq!(normalize_email_interval(true, true, Some("3600")), 3600);
        assert_eq!(normalize_email_interval(true, true, Some("0")), 30);
        assert_eq!(normalize_email_interval(true, true, Some("123")), 900);
        assert_eq!(normalize_email_interval(true, true, None), 900);

        // Email enabled with batching off: always 30.
        assert_eq!(normalize_email_interval(true, false, Some("30")), 30);
        assert_eq!(normalize_email_interval(true, false, Some("900")), 30);
        assert_eq!(normalize_email_interval(true, false, Some("0")), 30);
        assert_eq!(normalize_email_interval(true, false, None), 30);
    }

    #[test]
    fn notification_settings_resolve_defaults_and_gating_for_sections_3_4_7_8() {
        let notify_props = std::collections::HashMap::new();
        let prefs = Vec::new();
        let config = ServerClientConfig::default();

        let resolved = NotificationSettings::resolve(&notify_props, &prefs, &config, false);
        assert!(!resolved.send_email_notifications);
        assert!(!resolved.enable_email_batching);
        assert!(!resolved.crt_enabled);
        assert!(resolved.email_enabled);
        assert_eq!(resolved.email_interval, 30);
        assert!(resolved.email_threads);
        assert!(resolved.channel_mention_auto_follow_threads);
        assert_eq!(resolved.comments, ReplyNotificationLevel::Never);
        assert!(resolved.show_reply_notifications());
        assert!(!resolved.show_automatic_replies);
        assert!(!resolved.auto_responder_active);
        assert_eq!(
            resolved.auto_responder_message,
            DEFAULT_AUTO_RESPONDER_MESSAGE
        );

        // Enable server flags + CRT + explicit notify_props + email_interval pref.
        let mut notify_props = std::collections::HashMap::new();
        notify_props.insert("email".to_string(), "true".to_string());
        notify_props.insert("email_threads".to_string(), "mention".to_string());
        notify_props.insert(
            "channel_mention_auto_follow_threads".to_string(),
            "false".to_string(),
        );
        notify_props.insert("comments".to_string(), "root".to_string());
        notify_props.insert("auto_responder_active".to_string(), "true".to_string());
        notify_props.insert("auto_responder_message".to_string(), "On PTO".to_string());

        let prefs = vec![Preference {
            user_id: "u1".to_string(),
            category: NOTIFICATIONS_CATEGORY.to_string(),
            name: PREF_EMAIL_INTERVAL.to_string(),
            value: "3600".to_string(),
        }];
        let config = ServerClientConfig {
            send_email_notifications: "true".to_string(),
            enable_email_batching: "true".to_string(),
            experimental_enable_automatic_replies: "true".to_string(),
            ..ServerClientConfig::default()
        };

        let resolved = NotificationSettings::resolve(&notify_props, &prefs, &config, true);
        assert!(resolved.send_email_notifications);
        assert!(resolved.enable_email_batching);
        assert!(resolved.crt_enabled);
        assert!(resolved.email_enabled);
        assert_eq!(resolved.email_interval, 3600);
        assert!(!resolved.email_threads);
        assert!(!resolved.channel_mention_auto_follow_threads);
        assert_eq!(resolved.comments, ReplyNotificationLevel::Root);
        assert!(!resolved.show_reply_notifications());
        assert!(resolved.show_automatic_replies);
        assert!(resolved.auto_responder_active);
        assert_eq!(resolved.auto_responder_message, "On PTO");
    }

    #[test]
    fn email_notifications_two_step_save_ordering_and_rollback() {
        let mut prefs = vec![Preference {
            user_id: "u1".to_string(),
            category: NOTIFICATIONS_CATEGORY.to_string(),
            name: PREF_EMAIL_INTERVAL.to_string(),
            value: "900".to_string(),
        }];
        let mut tz = UserTimezone::default();
        let mut notify_props = std::collections::HashMap::new();
        notify_props.insert("email".to_string(), "true".to_string());
        notify_props.insert("email_threads".to_string(), "all".to_string());
        notify_props.insert("calls_mobile_sound".to_string(), "true".to_string());

        let config = ServerClientConfig {
            send_email_notifications: "true".to_string(),
            enable_email_batching: "true".to_string(),
            ..ServerClientConfig::default()
        };
        let resolved = NotificationSettings::resolve(&notify_props, &prefs, &config, true);

        let mut modal = UserSettingsModalState::open();
        assert!(modal.begin_edit_notification(NotificationSection::Email, &resolved));
        modal.set_notification_draft(NotificationSectionDraft::Email {
            interval: 3600,
            email_threads: false,
        });

        let pending = modal
            .prepare_notification_save("u1", &resolved, &mut prefs, &mut notify_props)
            .expect("email save should prepare pending save");

        assert_eq!(
            find_preference(&prefs, NOTIFICATIONS_CATEGORY, PREF_EMAIL_INTERVAL),
            Some("3600")
        );
        assert_eq!(notify_props.get("email").map(String::as_str), Some("true"));
        assert_eq!(
            notify_props.get("email_threads").map(String::as_str),
            Some("mention")
        );

        let call_order = std::cell::RefCell::new(Vec::new());
        let email_pending = match &pending {
            PendingSettingsSave::EmailNotifications(ep) => ep,
            other => panic!("expected EmailNotifications pending save, got {other:?}"),
        };
        let pref_payload = email_pending
            .preference_save
            .as_ref()
            .map(|p| p.payload.as_slice());

        let res = execute_email_notifications_save(
            pref_payload,
            &email_pending.notify_props_save.updates,
            |p| {
                call_order.borrow_mut().push("save_prefs");
                assert_eq!(p.len(), 1);
                assert_eq!(p[0].category, NOTIFICATIONS_CATEGORY);
                assert_eq!(p[0].name, PREF_EMAIL_INTERVAL);
                assert_eq!(p[0].value, "3600");
                Ok(())
            },
            |updates| {
                call_order.borrow_mut().push("patch_notify");
                assert!(updates.contains(&("email".to_string(), "true".to_string())));
                assert!(updates.contains(&("email_threads".to_string(), "mention".to_string())));
                Ok(MattermostUser::default())
            },
        );
        assert!(res.is_ok());
        assert_eq!(*call_order.borrow(), vec!["save_prefs", "patch_notify"]);

        // If save_prefs fails, patch_notify must NOT be called.
        let call_order_err = std::cell::RefCell::new(Vec::new());
        let res_err = execute_email_notifications_save(
            pref_payload,
            &email_pending.notify_props_save.updates,
            |_| {
                call_order_err.borrow_mut().push("save_prefs");
                Err("pref failed".to_string())
            },
            |_| {
                call_order_err.borrow_mut().push("patch_notify");
                Ok(MattermostUser::default())
            },
        );
        assert_eq!(res_err.unwrap_err(), "pref failed");
        assert_eq!(*call_order_err.borrow(), vec!["save_prefs"]);

        // Rollback restores both preference and notify_props and preserves unknown keys.
        modal.finish_save_err_with_notify_props(
            "pref failed".to_string(),
            &mut prefs,
            &mut tz,
            &mut notify_props,
            &pending,
        );
        assert_eq!(
            find_preference(&prefs, NOTIFICATIONS_CATEGORY, PREF_EMAIL_INTERVAL),
            Some("900")
        );
        assert_eq!(
            notify_props.get("email_threads").map(String::as_str),
            Some("all")
        );
        assert_eq!(
            notify_props.get("calls_mobile_sound").map(String::as_str),
            Some("true")
        );
    }

    #[test]
    fn notification_sections_4_7_8_gating_save_and_auto_responder_default_fallback() {
        let mut prefs = Vec::new();
        let mut notify_props = std::collections::HashMap::new();
        let config_gated = ServerClientConfig::default();

        // Section 7 hidden/blocked when CRT is enabled; Section 8 blocked when flag != "true".
        let resolved_crt =
            NotificationSettings::resolve(&notify_props, &prefs, &config_gated, true);
        let mut modal = UserSettingsModalState::open();
        assert!(
            !modal.begin_edit_notification(NotificationSection::ReplyNotifications, &resolved_crt)
        );
        assert!(
            !modal.begin_edit_notification(NotificationSection::AutomaticReplies, &resolved_crt)
        );

        // Section 4: Auto-follow threads.
        assert!(modal.begin_edit_notification(
            NotificationSection::AutoFollowChannelMentions,
            &resolved_crt
        ));
        modal.set_notification_draft(NotificationSectionDraft::AutoFollowChannelMentions(false));
        let pending4 = modal
            .prepare_notification_save("u1", &resolved_crt, &mut prefs, &mut notify_props)
            .expect("section 4 should prepare save");
        assert_eq!(
            notify_props
                .get("channel_mention_auto_follow_threads")
                .map(String::as_str),
            Some("false")
        );
        assert!(matches!(
            pending4,
            PendingSettingsSave::NotifyProps(ref np) if !np.refresh_own_status
        ));
        modal.finish_save_ok();

        // Section 7: Reply notifications when CRT is disabled.
        let resolved_no_crt =
            NotificationSettings::resolve(&notify_props, &prefs, &config_gated, false);
        assert!(
            modal
                .begin_edit_notification(NotificationSection::ReplyNotifications, &resolved_no_crt)
        );
        modal.set_notification_draft(NotificationSectionDraft::ReplyNotifications(
            ReplyNotificationLevel::Any,
        ));
        let pending7 = modal
            .prepare_notification_save("u1", &resolved_no_crt, &mut prefs, &mut notify_props)
            .expect("section 7 should prepare save");
        assert_eq!(
            notify_props.get("comments").map(String::as_str),
            Some("any")
        );
        assert!(matches!(
            pending7,
            PendingSettingsSave::NotifyProps(ref np) if !np.refresh_own_status
        ));
        modal.finish_save_ok();

        // Section 8: Automatic replies when ExperimentalEnableAutomaticReplies == "true".
        let config_ooo = ServerClientConfig {
            experimental_enable_automatic_replies: "true".to_string(),
            ..ServerClientConfig::default()
        };
        let resolved_ooo = NotificationSettings::resolve(&notify_props, &prefs, &config_ooo, true);
        assert!(
            modal.begin_edit_notification(NotificationSection::AutomaticReplies, &resolved_ooo)
        );
        modal.set_notification_draft(NotificationSectionDraft::AutomaticReplies {
            active: true,
            message: "   ".to_string(),
        });
        let pending8 = modal
            .prepare_notification_save("u1", &resolved_ooo, &mut prefs, &mut notify_props)
            .expect("section 8 should prepare save");
        assert_eq!(
            notify_props
                .get("auto_responder_active")
                .map(String::as_str),
            Some("true")
        );
        assert_eq!(
            notify_props
                .get("auto_responder_message")
                .map(String::as_str),
            Some(DEFAULT_AUTO_RESPONDER_MESSAGE)
        );
        assert!(matches!(
            pending8,
            PendingSettingsSave::NotifyProps(ref np) if np.refresh_own_status
        ));
    }
}
