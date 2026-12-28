use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub(crate) struct LoginRequest<'a> {
    pub(crate) login_id: &'a str,
    pub(crate) password: &'a str,
    pub(crate) token: &'a str,
    #[serde(rename = "deviceId")]
    pub(crate) device_id: &'a str,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

fn deserialize_vec_skip_nulls<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let opt: Option<Vec<Option<T>>> = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default().into_iter().flatten().collect())
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct UserTimezone {
    #[serde(
        rename = "useAutomaticTimezone",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub use_automatic_timezone: String,
    #[serde(
        rename = "automaticTimezone",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub automatic_timezone: String,
    #[serde(
        rename = "manualTimezone",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub manual_timezone: String,
}

impl UserTimezone {
    pub fn uses_automatic(&self) -> bool {
        match self
            .use_automatic_timezone
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "false" => false,
            "true" => true,
            "" => self.manual_timezone.trim().is_empty(),
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct MattermostUser {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub username: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub email: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub first_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub last_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub nickname: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub position: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub auth_service: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_bot: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub delete_at: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub last_picture_update: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub timezone: UserTimezone,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub notify_props: HashMap<String, String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub props: HashMap<String, String>,
}

impl MattermostUser {
    pub fn display_name(&self) -> String {
        let full_name = format!("{} {}", self.first_name.trim(), self.last_name.trim())
            .trim()
            .to_string();
        if !full_name.is_empty() {
            full_name
        } else if !self.nickname.trim().is_empty() {
            self.nickname.trim().to_string()
        } else if !self.username.trim().is_empty() {
            self.username.clone()
        } else {
            self.email.clone()
        }
    }

    pub fn formatted_name(&self, name_format: &str) -> String {
        let full_name = format!("{} {}", self.first_name.trim(), self.last_name.trim())
            .trim()
            .to_string();
        match name_format {
            "username" => {
                if !self.username.trim().is_empty() {
                    self.username.clone()
                } else {
                    self.display_name()
                }
            }
            "full_name" => {
                if !full_name.is_empty() {
                    full_name
                } else if !self.username.trim().is_empty() {
                    self.username.clone()
                } else {
                    self.display_name()
                }
            }
            _ => {
                // Mattermost default: nickname_full_name -> nickname, then full_name, then username
                if !self.nickname.trim().is_empty() {
                    self.nickname.trim().to_string()
                } else if !full_name.is_empty() {
                    full_name
                } else if !self.username.trim().is_empty() {
                    self.username.clone()
                } else {
                    self.email.clone()
                }
            }
        }
    }

    pub fn initials(&self) -> String {
        let first = self.first_name.trim().chars().next();
        let last = self.last_name.trim().chars().next();
        match (first, last) {
            (Some(f), Some(l)) => format!("{f}{l}").to_uppercase(),
            _ => {
                let source = if !self.nickname.trim().is_empty() {
                    self.nickname.trim()
                } else if !self.username.trim().is_empty() {
                    self.username.trim()
                } else {
                    self.email.trim()
                };
                source
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .take(2)
                    .collect::<String>()
                    .to_uppercase()
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoginSuccess {
    pub user: MattermostUser,
    pub token: Option<String>,
    pub server_url: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ApiErrorBody {
    #[serde(default)]
    pub(crate) message: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Team {
    pub id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub delete_at: i64,
}

impl Team {
    pub fn label(&self) -> &str {
        if !self.display_name.trim().is_empty() {
            self.display_name.trim()
        } else {
            self.name.trim()
        }
    }

    pub fn monogram(&self) -> String {
        let words: Vec<&str> = self.label().split_whitespace().collect();
        if words.len() >= 2 {
            let a = words[0].chars().next().unwrap_or('T');
            let b = words[1].chars().next().unwrap_or(' ');
            format!("{a}{b}").trim().to_uppercase()
        } else {
            self.label()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .take(2)
                .collect::<String>()
                .to_uppercase()
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct TeamUnread {
    #[serde(default)]
    pub team_id: String,
    #[serde(default)]
    pub msg_count: i64,
    #[serde(default)]
    pub mention_count: i64,
    #[serde(default)]
    pub mention_count_root: i64,
    #[serde(default)]
    pub msg_count_root: i64,
    #[serde(default)]
    pub thread_count: i64,
    #[serde(default)]
    pub thread_mention_count: i64,
    #[serde(default)]
    pub thread_urgent_mention_count: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ServerUnreadSummary {
    pub has_unreads: bool,
    pub mentions: i64,
}

pub fn aggregate_team_unreads(unreads: &[TeamUnread], crt_enabled: bool) -> ServerUnreadSummary {
    let mut total_msgs: i64 = 0;
    let mut total_mentions: i64 = 0;

    for team in unreads {
        if crt_enabled {
            total_msgs = total_msgs
                .saturating_add(team.msg_count_root.max(0))
                .saturating_add(team.thread_count.max(0));
            total_mentions = total_mentions
                .saturating_add(team.mention_count_root.max(0))
                .saturating_add(team.thread_mention_count.max(0));
        } else {
            total_msgs = total_msgs.saturating_add(team.msg_count.max(0));
            total_mentions = total_mentions.saturating_add(team.mention_count.max(0));
        }
    }

    ServerUnreadSummary {
        has_unreads: total_msgs > 0 || total_mentions > 0,
        mentions: total_mentions,
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Channel {
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub team_id: String,
    #[serde(
        rename = "type",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub channel_type: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub display_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub header: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub purpose: String,
    #[serde(default)]
    pub create_at: i64,
    #[serde(default)]
    pub last_post_at: i64,
    #[serde(default)]
    pub last_root_post_at: i64,
    #[serde(default)]
    pub total_msg_count: i64,
    #[serde(default)]
    pub total_msg_count_root: i64,
    #[serde(default)]
    pub delete_at: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ChannelNotifyProps {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub mark_unread: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub desktop: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub push: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub email: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub desktop_sound: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub desktop_notification_sound: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub desktop_threads: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub push_threads: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub ignore_channel_mentions: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub channel_auto_follow_threads: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ChannelMember {
    pub channel_id: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub msg_count: i64,
    #[serde(default)]
    pub msg_count_root: i64,
    #[serde(default)]
    pub mention_count: i64,
    #[serde(default)]
    pub mention_count_root: i64,
    #[serde(default)]
    pub urgent_mention_count: i64,
    #[serde(default)]
    pub last_viewed_at: i64,
    #[serde(default)]
    pub notify_props: ChannelNotifyProps,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct SidebarCategory {
    pub id: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub team_id: String,
    #[serde(default)]
    pub sort_order: i32,
    #[serde(default)]
    pub sorting: String,
    #[serde(rename = "type", default)]
    pub category_type: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub channel_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct OrderedSidebarCategories {
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub categories: Vec<SidebarCategory>,
}

pub const CATEGORY_FLAGGED_POST: &str = "flagged_post";
pub const CATEGORY_AUTO_RESET_MANUAL_STATUS: &str = "auto_reset_manual_status";
pub const PREFERENCE_VALUE_TRUE: &str = "true";

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct Preference {
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
}

impl Preference {
    pub fn flagged_post(user_id: impl Into<String>, post_id: impl Into<String>) -> Self {
        Self {
            user_id: user_id.into(),
            category: CATEGORY_FLAGGED_POST.to_string(),
            name: post_id.into(),
            value: PREFERENCE_VALUE_TRUE.to_string(),
        }
    }

    pub fn auto_reset_manual_status(user_id: impl Into<String>) -> Self {
        let uid = user_id.into();
        Self {
            user_id: uid.clone(),
            category: CATEGORY_AUTO_RESET_MANUAL_STATUS.to_string(),
            name: uid,
            value: PREFERENCE_VALUE_TRUE.to_string(),
        }
    }

    pub fn is_flagged_post(&self) -> bool {
        self.category == CATEGORY_FLAGGED_POST
    }

    pub fn is_flagged_post_saved(&self) -> bool {
        self.is_flagged_post() && self.value == PREFERENCE_VALUE_TRUE
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct ServerClientConfig {
    #[serde(
        rename = "CollapsedThreads",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub collapsed_threads: String,
    #[serde(
        rename = "TeammateNameDisplay",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub teammate_name_display: String,
    #[serde(
        rename = "LockTeammateNameDisplay",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub lock_teammate_name_display: String,
    #[serde(
        rename = "EnableEmojiPicker",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub enable_emoji_picker: String,
    #[serde(
        rename = "ExperimentalGroupUnreadChannels",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub experimental_group_unread_channels: String,
    #[serde(
        rename = "EnableUserDeactivation",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub enable_user_deactivation: String,
    #[serde(
        rename = "EnableJoinLeaveMessageByDefault",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub enable_join_leave_message_by_default: String,
    #[serde(
        rename = "SendPushNotifications",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub send_push_notifications: String,
    #[serde(
        rename = "SendEmailNotifications",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub send_email_notifications: String,
    #[serde(
        rename = "EnableEmailBatching",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub enable_email_batching: String,
    #[serde(
        rename = "ExperimentalEnableAutomaticReplies",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub experimental_enable_automatic_replies: String,
    #[serde(
        rename = "BuildEnterpriseReady",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub build_enterprise_ready: String,
    #[serde(
        rename = "EnableCustomUserStatuses",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub enable_custom_user_statuses: String,
    #[serde(
        rename = "LdapFirstNameAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub ldap_first_name_attribute_set: String,
    #[serde(
        rename = "LdapLastNameAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub ldap_last_name_attribute_set: String,
    #[serde(
        rename = "LdapNicknameAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub ldap_nickname_attribute_set: String,
    #[serde(
        rename = "LdapPositionAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub ldap_position_attribute_set: String,
    #[serde(
        rename = "LdapEmailAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub ldap_email_attribute_set: String,
    #[serde(
        rename = "LdapUsernameAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub ldap_username_attribute_set: String,
    #[serde(
        rename = "LdapPictureAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub ldap_picture_attribute_set: String,
    #[serde(
        rename = "SamlFirstNameAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub saml_first_name_attribute_set: String,
    #[serde(
        rename = "SamlLastNameAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub saml_last_name_attribute_set: String,
    #[serde(
        rename = "SamlNicknameAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub saml_nickname_attribute_set: String,
    #[serde(
        rename = "SamlPositionAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub saml_position_attribute_set: String,
    #[serde(
        rename = "SamlEmailAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub saml_email_attribute_set: String,
    #[serde(
        rename = "SamlUsernameAttributeSet",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub saml_username_attribute_set: String,
    #[serde(
        rename = "MaxFileSize",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub max_file_size: String,
    #[serde(
        rename = "PasswordMinimumLength",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub password_minimum_length: String,
    #[serde(
        rename = "PasswordMaximumLength",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub password_maximum_length: String,
    #[serde(
        rename = "PasswordRequireLowercase",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub password_require_lowercase: String,
    #[serde(
        rename = "PasswordRequireUppercase",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub password_require_uppercase: String,
    #[serde(
        rename = "PasswordRequireNumber",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub password_require_number: String,
    #[serde(
        rename = "PasswordRequireSymbol",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub password_require_symbol: String,
    #[serde(
        rename = "Version",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub version: String,
    #[serde(
        rename = "SiteName",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub site_name: String,
    #[serde(
        rename = "SiteURL",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub site_url: String,
    #[serde(
        rename = "HelpLink",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub help_link: String,
    #[serde(
        rename = "ReportAProblemLink",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub report_a_problem_link: String,
}

impl ServerClientConfig {
    pub fn is_custom_status_enabled(&self) -> bool {
        self.enable_custom_user_statuses == "true"
    }

    pub fn to_remote_info(&self) -> crate::servers::ServerRemoteInfo {
        crate::servers::ServerRemoteInfo {
            server_version: self.version.clone(),
            site_name: self.site_name.clone(),
            site_url: self.site_url.clone(),
            help_link: self.help_link.clone(),
            report_a_problem_link: self.report_a_problem_link.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct ClientLicense {
    #[serde(
        rename = "IsLicensed",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub is_licensed: String,
    #[serde(
        rename = "LockTeammateNameDisplay",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub lock_teammate_name_display: String,
    #[serde(
        rename = "SkuShortName",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub sku_short_name: String,
}

impl ClientLicense {
    /// Returns `true` when the server is unlicensed or on the Starter/Free SKU,
    /// matching upstream Mattermost's `isEnterpriseOrSKUStarterFree` check.
    pub fn is_enterprise_or_sku_starter_free(&self) -> bool {
        self.is_licensed != "true" || self.sku_short_name.eq_ignore_ascii_case("starter")
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct UserStatus {
    pub user_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub status: String,
    #[serde(default)]
    pub manual: bool,
    #[serde(default)]
    pub dnd_end_time: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateUserStatusRequest {
    pub user_id: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dnd_end_time: Option<i64>,
    pub manual: bool,
}

impl UpdateUserStatusRequest {
    pub fn new(
        user_id: impl Into<String>,
        status: impl Into<String>,
        dnd_end_time: Option<i64>,
    ) -> Self {
        Self {
            user_id: user_id.into(),
            status: status.into(),
            dnd_end_time,
            manual: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct StatusOkResponse {
    #[serde(default)]
    pub(crate) status: String,
}

pub const CUSTOM_STATUS_PREF_CATEGORY: &str = "custom_status";
pub const RECENT_CUSTOM_STATUSES_PREF_NAME: &str = "recent_custom_statuses";
pub const MAX_RECENT_CUSTOM_STATUSES: usize = 5;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, Default)]
pub struct CustomStatus {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub emoji: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

impl CustomStatus {
    pub fn new(
        emoji: impl Into<String>,
        text: impl Into<String>,
        duration: Option<String>,
        expires_at: Option<String>,
    ) -> Self {
        Self {
            emoji: emoji.into(),
            text: text.into(),
            duration,
            expires_at,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.emoji.trim().is_empty() && self.text.trim().is_empty()
    }
}

pub fn is_custom_status_expired(status: &CustomStatus, now: jiff::Timestamp) -> bool {
    let has_duration = status
        .duration
        .as_deref()
        .is_some_and(|d| !d.trim().is_empty());
    if !has_duration {
        return false;
    }
    let Some(raw_expiry) = status.expires_at.as_deref().map(str::trim) else {
        return false;
    };
    if raw_expiry.is_empty() {
        return false;
    }
    match raw_expiry.parse::<jiff::Timestamp>() {
        Ok(expiry) => now >= expiry,
        Err(_) => false,
    }
}

pub fn parse_custom_status_from_user(
    user: &MattermostUser,
    now: jiff::Timestamp,
) -> Option<CustomStatus> {
    let raw = user.props.get("customStatus")?.trim();
    if raw.is_empty() {
        return None;
    }
    let status: CustomStatus = serde_json::from_str(raw).ok()?;
    if status.is_empty() || is_custom_status_expired(&status, now) {
        return None;
    }
    Some(status)
}

pub fn parse_recent_custom_statuses(prefs: &[Preference]) -> Vec<CustomStatus> {
    let Some(raw) = find_preference(
        prefs,
        CUSTOM_STATUS_PREF_CATEGORY,
        RECENT_CUSTOM_STATUSES_PREF_NAME,
    )
    .map(str::trim) else {
        return Vec::new();
    };
    if raw.is_empty() {
        return Vec::new();
    }
    let mut parsed: Vec<CustomStatus> = serde_json::from_str(raw).unwrap_or_default();
    parsed.retain(|item| !item.is_empty());
    parsed.truncate(MAX_RECENT_CUSTOM_STATUSES);
    parsed
}

pub fn collect_missing_status_user_ids<'a>(
    candidate_ids: impl IntoIterator<Item = &'a str>,
    known_statuses: &HashMap<String, String>,
    in_flight: &HashSet<String>,
) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut missing = Vec::new();
    for id in candidate_ids {
        let trimmed = id.trim();
        if trimmed.is_empty()
            || known_statuses.contains_key(trimmed)
            || in_flight.contains(trimmed)
            || !seen.insert(trimmed)
        {
            continue;
        }
        missing.push(trimmed.to_string());
    }
    missing
}

#[derive(Debug, Clone)]
pub struct TeamSidebarData {
    pub team_id: String,
    pub channels: Vec<Channel>,
    pub members_by_channel: HashMap<String, ChannelMember>,
    pub categories: OrderedSidebarCategories,
    pub users_by_id: HashMap<String, MattermostUser>,
    pub statuses_by_user_id: HashMap<String, String>,
    pub preferences: Vec<Preference>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceLoadResult {
    pub teams: Vec<Team>,
    pub active_team_id: Option<String>,
    pub preferences: Vec<Preference>,
    pub server_client_config: ServerClientConfig,
    pub client_license: ClientLicense,
    pub sidebar: Option<TeamSidebarData>,
    pub own_status: Option<String>,
    pub own_dnd_end_time: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarChannelKind {
    Public,
    Private,
    Direct {
        teammate_id: String,
        status: String,
        is_self: bool,
        initials: String,
    },
    Group {
        member_count: usize,
    },
}

#[derive(Debug, Clone)]
pub struct SidebarChannelItem {
    pub channel: Channel,
    pub display_name: String,
    pub kind: SidebarChannelKind,
    pub is_unread: bool,
    pub mentions: i64,
    pub has_urgent: bool,
    pub is_muted: bool,
    pub is_favorite: bool,
}

#[derive(Debug, Clone)]
pub struct SidebarSection {
    pub category_id: String,
    pub category_type: String,
    pub title: String,
    pub collapsed: bool,
    pub muted: bool,
    pub items: Vec<SidebarChannelItem>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct FileInfo {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub extension: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub size: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub mime_type: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub width: i32,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub height: i32,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub has_preview_image: bool,
}

pub fn is_image_file(file: &FileInfo) -> bool {
    file.mime_type
        .trim()
        .to_ascii_lowercase()
        .starts_with("image/")
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Reaction {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub user_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub post_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub emoji_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub create_at: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct PostEmbed {
    #[serde(
        rename = "type",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub embed_type: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub url: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct PostPriorityMetadata {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub priority: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub requested_ack: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub persistent_notifications: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct PostMetadata {
    #[serde(default, deserialize_with = "deserialize_vec_skip_nulls")]
    pub files: Vec<FileInfo>,
    #[serde(default, deserialize_with = "deserialize_vec_skip_nulls")]
    pub reactions: Vec<Reaction>,
    #[serde(default, deserialize_with = "deserialize_vec_skip_nulls")]
    pub embeds: Vec<PostEmbed>,
    #[serde(default)]
    pub priority: Option<PostPriorityMetadata>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct CreatePostMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<PostPriorityMetadata>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct CreatePostRequest {
    pub channel_id: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<CreatePostMetadata>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FileUploadResponse {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub file_infos: Vec<FileInfo>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct CustomEmoji {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct AttachmentField {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub value: serde_json::Value,
    #[serde(default)]
    pub short: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct MessageAttachment {
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub pretext: String,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub title_link: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub fallback: String,
    #[serde(default)]
    pub footer: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub image_url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub thumb_url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub fields: Vec<AttachmentField>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Post {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub create_at: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub update_at: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub edit_at: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub delete_at: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_pinned: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub user_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub channel_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub root_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub message: String,
    #[serde(
        rename = "type",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub post_type: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub props: serde_json::Value,
    #[serde(default, deserialize_with = "deserialize_vec_skip_nulls")]
    pub file_ids: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub reply_count: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub last_reply_at: i64,
    #[serde(default, deserialize_with = "deserialize_vec_skip_nulls")]
    pub participants: Vec<MattermostUser>,
    #[serde(default)]
    pub metadata: Option<PostMetadata>,
}

impl Post {
    pub fn is_system(&self) -> bool {
        self.post_type.starts_with("system_")
    }

    pub fn is_from_webhook(&self) -> bool {
        self.props.get("from_webhook").and_then(|v| v.as_str()) == Some("true")
    }

    pub fn is_from_bot(&self) -> bool {
        self.props.get("from_bot").and_then(|v| v.as_str()) == Some("true")
    }

    pub fn override_username(&self) -> Option<&str> {
        self.props
            .get("override_username")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn attachments(&self) -> Vec<MessageAttachment> {
        self.props
            .get("attachments")
            .cloned()
            .and_then(|v| serde_json::from_value::<Vec<MessageAttachment>>(v).ok())
            .unwrap_or_default()
    }
}

/// Merges an edited post payload into `target`, preserving existing `metadata`
/// when `edited.metadata` is `None`.
pub fn merge_edited_post(target: &mut Post, edited: &Post) {
    let preserved_metadata = target.metadata.take();
    *target = edited.clone();
    if target.metadata.is_none() {
        target.metadata = preserved_metadata;
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct PostList {
    #[serde(default, deserialize_with = "deserialize_vec_skip_nulls")]
    pub order: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub posts: HashMap<String, Post>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub matches: HashMap<String, Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub next_post_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub prev_post_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub has_next: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PostSearchRequest {
    pub terms: String,
    pub is_or_search: bool,
    pub time_zone_offset: i32,
    pub include_deleted_channels: bool,
    pub page: usize,
    pub per_page: usize,
}

impl PostSearchRequest {
    pub const RECENT_MENTIONS_PER_PAGE: usize = 20;

    /// Builds a cross-team Recent Mentions search request.
    pub fn recent_mentions(terms: impl Into<String>, time_zone_offset: i32, page: usize) -> Self {
        Self {
            terms: terms.into(),
            is_or_search: true,
            time_zone_offset,
            include_deleted_channels: true,
            page,
            per_page: Self::RECENT_MENTIONS_PER_PAGE,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PostSearchPayload {
    pub post_list: PostList,
    pub users: HashMap<String, MattermostUser>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ChannelStats {
    #[serde(default)]
    pub channel_id: String,
    #[serde(default)]
    pub member_count: i64,
    #[serde(default)]
    pub pinnedpost_count: i64,
}

#[derive(Debug, Clone)]
pub struct ChannelPostsPayload {
    pub post_list: PostList,
    pub users: HashMap<String, MattermostUser>,
    pub stats: Option<ChannelStats>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PatchUserTimezoneRequest {
    pub timezone: UserTimezone,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PatchUserNotifyPropsRequest {
    pub notify_props: HashMap<String, String>,
}

/// Overwrites only `updates` in `existing`, preserving all other keys (such as
/// `calls_mobile_*`, `push_*`, and unknown server/plugin keys).
pub fn merge_notify_props(
    existing: &HashMap<String, String>,
    updates: &[(String, String)],
) -> HashMap<String, String> {
    let mut merged = existing.clone();
    for (key, value) in updates {
        merged.insert(key.clone(), value.clone());
    }
    merged
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct UpdateUserProfileRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

#[derive(Clone, Serialize, Default, PartialEq, Eq)]
pub struct UpdatePasswordRequest {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub current_password: String,
    pub new_password: String,
}

impl std::fmt::Debug for UpdatePasswordRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdatePasswordRequest")
            .field("current_password", &"[REDACTED]")
            .field("new_password", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct UserSession {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub id: String,
    #[serde(default)]
    pub create_at: i64,
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub last_activity_at: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub user_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub device_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub roles: String,
    #[serde(default)]
    pub is_oauth: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub props: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct RevokeSessionRequest {
    pub session_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq, Eq)]
pub struct UserAudit {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub id: String,
    #[serde(default)]
    pub create_at: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub user_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub action: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub extra_info: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub ip_address: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateUserActiveRequest {
    pub active: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ChannelUnreadAt {
    #[serde(default)]
    pub channel_id: String,
    #[serde(default)]
    pub msg_count: i64,
    #[serde(default)]
    pub mention_count: i64,
    #[serde(default)]
    pub msg_count_root: i64,
    #[serde(default)]
    pub mention_count_root: i64,
    #[serde(default)]
    pub last_viewed_at: i64,
}

pub fn is_post_saved(preferences: &[Preference], post_id: &str) -> bool {
    preferences
        .iter()
        .any(|p| p.is_flagged_post_saved() && p.name == post_id)
}

pub fn post_permalink(server_url: &str, team_name: &str, post_id: &str) -> String {
    let base = server_url.trim_end_matches('/');
    if team_name.trim().is_empty() {
        format!("{base}/_redirect/pl/{post_id}")
    } else {
        format!("{base}/{}/pl/{post_id}", team_name.trim())
    }
}

pub fn get_user_id_from_channel_name(current_user_id: &str, channel_name: &str) -> Option<String> {
    let mut parts = channel_name.split("__");
    let first = parts.next()?.trim();
    let second = parts.next()?.trim();
    if first.is_empty() || second.is_empty() {
        return None;
    }
    if first == current_user_id {
        Some(second.to_string())
    } else {
        Some(first.to_string())
    }
}

pub(crate) fn find_preference<'a>(
    preferences: &'a [Preference],
    category: &str,
    name: &str,
) -> Option<&'a str> {
    preferences
        .iter()
        .find(|p| p.category == category && p.name == name)
        .map(|p| p.value.as_str())
}

pub(crate) fn has_auto_reset_manual_status(preferences: &[Preference], user_id: &str) -> bool {
    matches!(
        find_preference(preferences, CATEGORY_AUTO_RESET_MANUAL_STATUS, user_id),
        Some(value) if !value.trim().is_empty() && !value.eq_ignore_ascii_case("false")
    )
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn is_crt_enabled(preferences: &[Preference]) -> bool {
    find_preference(preferences, "display_settings", "collapsed_reply_threads")
        .map(|v| v == "on" || v == "true")
        .unwrap_or(false)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn teammate_name_display(preferences: &[Preference]) -> &str {
    find_preference(preferences, "display_settings", "name_format").unwrap_or("nickname_full_name")
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn use_military_time(preferences: &[Preference]) -> bool {
    find_preference(preferences, "display_settings", "use_military_time")
        .map(|v| v == "true")
        .unwrap_or(false)
}

pub fn visible_dm_limit(preferences: &[Preference]) -> usize {
    find_preference(preferences, "sidebar_settings", "limit_visible_dms_gms")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(40)
}

#[derive(Debug, Clone)]
pub struct FetchedImage {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
}
