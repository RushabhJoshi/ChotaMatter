use std::collections::{HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ureq::config::Config;

#[derive(Debug, Clone, Serialize)]
struct LoginRequest<'a> {
    login_id: &'a str,
    password: &'a str,
    token: &'a str,
    #[serde(rename = "deviceId")]
    device_id: &'a str,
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
struct ApiErrorBody {
    #[serde(default)]
    message: String,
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
struct StatusOkResponse {
    #[serde(default)]
    status: String,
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

#[cfg(test)]
pub fn parse_logout_response(raw: &str) -> Result<(), String> {
    let parsed: StatusOkResponse =
        serde_json::from_str(raw).map_err(|e| format!("Failed to parse logout response: {e}"))?;
    let _ = parsed.status;
    Ok(())
}

#[cfg(test)]
pub fn parse_user_statuses(raw: &str) -> Result<Vec<UserStatus>, String> {
    serde_json::from_str::<Vec<UserStatus>>(raw)
        .map_err(|e| format!("Failed to parse user statuses response: {e}"))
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

fn build_agent() -> ureq::Agent {
    ureq::Agent::new_with_config(Config::builder().http_status_as_error(false).build())
}

fn extract_auth_token_from_cookies(headers: &ureq::http::HeaderMap) -> Option<String> {
    for value in headers.get_all("Set-Cookie") {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some(token) = trimmed.strip_prefix("MMAUTHTOKEN=") {
                let token = token.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

pub fn login(server_url: &str, login_id: &str, password: &str) -> Result<LoginSuccess, String> {
    let base = server_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Server URL is required.".to_string());
    }
    if login_id.trim().is_empty() {
        return Err("Email or username is required.".to_string());
    }
    if password.is_empty() {
        return Err("Password is required.".to_string());
    }

    let url = format!("{base}/api/v4/users/login");
    let payload = LoginRequest {
        login_id: login_id.trim(),
        password,
        token: "",
        device_id: "",
    };

    let body = serde_json::to_vec(&payload)
        .map_err(|err| format!("Failed to encode login payload: {err}"))?;

    let agent = build_agent();

    let mut response = agent
        .post(&url)
        .header("Accept", "*/*")
        .header("Accept-Language", "en")
        .header("Content-Type", "application/json")
        .header("Origin", base)
        .header("X-Requested-With", "XMLHttpRequest")
        .send(&body[..])
        .map_err(|err| format!("Network error: {err}"))?;

    let status = response.status().as_u16();
    let token = response
        .headers()
        .get("Token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .or_else(|| extract_auth_token_from_cookies(response.headers()));

    let response_text = response
        .body_mut()
        .with_config()
        .limit(50 * 1024 * 1024)
        .read_to_string()
        .map_err(|err| format!("Failed to read server response: {err}"))?;

    if (200..300).contains(&status) {
        let user: MattermostUser = serde_json::from_str(&response_text)
            .map_err(|err| format!("Unexpected server response: {err}"))?;
        Ok(LoginSuccess {
            user,
            token,
            server_url: base.to_string(),
        })
    } else {
        let message = serde_json::from_str::<ApiErrorBody>(&response_text)
            .ok()
            .map(|e| e.message)
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| format!("Login failed with HTTP {status}"));
        Err(message)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreSessionError {
    Unauthorized(String),
    Other(String),
}

pub fn restore_session(server_url: &str, token: &str) -> Result<LoginSuccess, RestoreSessionError> {
    let base = server_url.trim().trim_end_matches('/');
    let token = token.trim();
    if base.is_empty() {
        return Err(RestoreSessionError::Other(
            "Server URL is required.".to_string(),
        ));
    }
    if token.is_empty() {
        return Err(RestoreSessionError::Unauthorized(
            "Missing session token.".to_string(),
        ));
    }

    let url = format!("{base}/api/v4/users/me");
    let agent = build_agent();
    let mut response = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .header("Origin", base)
        .header("X-Requested-With", "XMLHttpRequest")
        .call()
        .map_err(|err| RestoreSessionError::Other(format!("Network error: {err}")))?;

    let status = response.status().as_u16();
    let response_text = response.body_mut().read_to_string().map_err(|err| {
        RestoreSessionError::Other(format!("Failed to read server response: {err}"))
    })?;

    if (200..300).contains(&status) {
        let user: MattermostUser = serde_json::from_str(&response_text).map_err(|err| {
            RestoreSessionError::Other(format!("Unexpected server response: {err}"))
        })?;
        Ok(LoginSuccess {
            user,
            token: Some(token.to_string()),
            server_url: base.to_string(),
        })
    } else {
        let message = serde_json::from_str::<ApiErrorBody>(&response_text)
            .ok()
            .map(|e| e.message)
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| format!("Session validation failed with HTTP {status}"));
        if status == 401 || status == 403 {
            Err(RestoreSessionError::Unauthorized(message))
        } else {
            Err(RestoreSessionError::Other(message))
        }
    }
}

fn require_token(session: &LoginSuccess) -> Result<&str, String> {
    session
        .token
        .as_deref()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "Missing session token.".to_string())
}

fn parse_json_response_with_status<T: DeserializeOwned>(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<T, RestoreSessionError> {
    let status = response.status().as_u16();
    let response_text = response
        .body_mut()
        .with_config()
        .limit(50 * 1024 * 1024)
        .read_to_string()
        .map_err(|err| {
            RestoreSessionError::Other(format!("Failed to read server response: {err}"))
        })?;

    if (200..300).contains(&status) {
        serde_json::from_str::<T>(&response_text)
            .map_err(|err| RestoreSessionError::Other(format!("Unexpected server response: {err}")))
    } else {
        let message = serde_json::from_str::<ApiErrorBody>(&response_text)
            .ok()
            .map(|e| e.message)
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| format!("Request failed with HTTP {status}"));
        if status == 401 || status == 403 {
            Err(RestoreSessionError::Unauthorized(message))
        } else {
            Err(RestoreSessionError::Other(message))
        }
    }
}

fn parse_json_response<T: DeserializeOwned>(
    response: ureq::http::Response<ureq::Body>,
) -> Result<T, String> {
    parse_json_response_with_status(response).map_err(|err| match err {
        RestoreSessionError::Unauthorized(m) | RestoreSessionError::Other(m) => m,
    })
}

fn auth_get_json_with_status<T: DeserializeOwned>(
    session: &LoginSuccess,
    path: &str,
) -> Result<T, RestoreSessionError> {
    let token = session
        .token
        .as_deref()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| RestoreSessionError::Unauthorized("Missing session token.".to_string()))?;
    let url = format!("{}{}", session.server_url, path);
    let agent = build_agent();
    let response = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .header("Origin", &session.server_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .call()
        .map_err(|err| RestoreSessionError::Other(format!("Network error: {err}")))?;

    parse_json_response_with_status(response)
}

fn auth_get_json<T: DeserializeOwned>(session: &LoginSuccess, path: &str) -> Result<T, String> {
    auth_get_json_with_status(session, path).map_err(|err| match err {
        RestoreSessionError::Unauthorized(m) | RestoreSessionError::Other(m) => m,
    })
}

fn auth_post_json<B: Serialize, T: DeserializeOwned>(
    session: &LoginSuccess,
    path: &str,
    body: &B,
) -> Result<T, String> {
    let token = require_token(session)?;
    let url = format!("{}{}", session.server_url, path);
    let encoded =
        serde_json::to_vec(body).map_err(|err| format!("Failed to encode request body: {err}"))?;
    let agent = build_agent();
    let response = agent
        .post(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .header("Origin", &session.server_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .send(&encoded[..])
        .map_err(|err| format!("Network error: {err}"))?;

    parse_json_response(response)
}

fn auth_put_json<B: Serialize, T: DeserializeOwned>(
    session: &LoginSuccess,
    path: &str,
    body: &B,
) -> Result<T, String> {
    let token = require_token(session)?;
    let url = format!("{}{}", session.server_url, path);
    let encoded =
        serde_json::to_vec(body).map_err(|err| format!("Failed to encode request body: {err}"))?;
    let agent = build_agent();
    let response = agent
        .put(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .header("Origin", &session.server_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .send(&encoded[..])
        .map_err(|err| format!("Network error: {err}"))?;

    parse_json_response(response)
}

fn auth_delete_json<T: DeserializeOwned>(session: &LoginSuccess, path: &str) -> Result<T, String> {
    let token = require_token(session)?;
    let url = format!("{}{}", session.server_url, path);
    let agent = build_agent();
    let response = agent
        .delete(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .header("Origin", &session.server_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .call()
        .map_err(|err| format!("Network error: {err}"))?;

    parse_json_response(response)
}

pub fn fetch_teams(session: &LoginSuccess) -> Result<Vec<Team>, String> {
    let teams: Vec<Team> = auth_get_json(session, "/api/v4/users/me/teams")?;
    Ok(teams.into_iter().filter(|t| t.delete_at == 0).collect())
}

pub fn fetch_teams_unread(session: &LoginSuccess) -> Result<Vec<TeamUnread>, RestoreSessionError> {
    auth_get_json_with_status(session, "/api/v4/users/me/teams/unread")
}

pub fn fetch_preferences(session: &LoginSuccess) -> Result<Vec<Preference>, String> {
    auth_get_json(session, "/api/v4/users/me/preferences")
}

pub fn fetch_server_client_config(session: &LoginSuccess) -> Result<ServerClientConfig, String> {
    auth_get_json(session, "/api/v4/config/client?format=old")
}

#[derive(Debug, Deserialize)]
struct RawServerRemoteConfig {
    #[serde(
        rename = "Version",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    version: String,
    #[serde(
        rename = "SiteName",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    site_name: String,
    #[serde(
        rename = "SiteURL",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    site_url: String,
    #[serde(
        rename = "HelpLink",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    help_link: String,
    #[serde(
        rename = "ReportAProblemLink",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    report_a_problem_link: String,
}

pub fn classify_probe_http_failure(
    status: u16,
    www_authenticate: Option<&str>,
    x_reject_reason: Option<&str>,
) -> crate::servers::ProbeError {
    if status == 401 && www_authenticate.is_some_and(|v| v.to_ascii_lowercase().contains("basic")) {
        return crate::servers::ProbeError::BasicAuthRequired;
    }
    if status == 403 && x_reject_reason.is_some_and(|v| v.to_ascii_lowercase().contains("pre-auth"))
    {
        return crate::servers::ProbeError::PreAuthRequired;
    }
    crate::servers::ProbeError::NotMattermost
}

pub fn classify_probe_transport_error(err_msg: &str) -> crate::servers::ProbeError {
    let lower = err_msg.to_ascii_lowercase();
    if lower.contains("certificaterequired")
        || lower.contains("certificate required")
        || lower.contains("client cert")
        || lower.contains("client_cert")
        || lower.contains("err_ssl_client_auth_cert_needed")
    {
        return crate::servers::ProbeError::ClientCertRequired;
    }
    crate::servers::ProbeError::Unreachable(err_msg.to_string())
}

pub fn parse_server_remote_info_from_config_json(
    body: &str,
) -> Result<crate::servers::ServerRemoteInfo, crate::servers::ProbeError> {
    let parsed: RawServerRemoteConfig =
        serde_json::from_str(body).map_err(|_| crate::servers::ProbeError::NotMattermost)?;
    Ok(crate::servers::ServerRemoteInfo {
        server_version: parsed.version,
        site_name: parsed.site_name,
        site_url: parsed.site_url,
        help_link: parsed.help_link,
        report_a_problem_link: parsed.report_a_problem_link,
    })
}

fn unauthenticated_probe_get(
    agent: &ureq::Agent,
    url: &str,
) -> Result<String, crate::servers::ProbeError> {
    let mut response = agent
        .get(url)
        .header("Accept", "application/json")
        .call()
        .map_err(|err| classify_probe_transport_error(&err.to_string()))?;

    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let www_auth = response
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let reject_reason = response
            .headers()
            .get("x-reject-reason")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        return Err(classify_probe_http_failure(
            status,
            www_auth.as_deref(),
            reject_reason.as_deref(),
        ));
    }

    response
        .body_mut()
        .read_to_string()
        .map_err(|err| classify_probe_transport_error(&err.to_string()))
}

#[derive(Debug, Default, Clone, Copy)]
pub struct UreqServerProbe;

impl crate::servers::ServerProbe for UreqServerProbe {
    fn probe(
        &self,
        base_url: &str,
    ) -> Result<crate::servers::ServerRemoteInfo, crate::servers::ProbeError> {
        let base = base_url.trim().trim_end_matches('/');
        let agent = ureq::Agent::new_with_config(
            Config::builder()
                .http_status_as_error(false)
                .timeout_global(Some(std::time::Duration::from_secs(5)))
                .build(),
        );

        let ping_body = unauthenticated_probe_get(&agent, &format!("{base}/api/v4/system/ping"))?;
        let ping_json: serde_json::Value = serde_json::from_str(&ping_body)
            .map_err(|_| crate::servers::ProbeError::NotMattermost)?;
        if !ping_json.is_object() {
            return Err(crate::servers::ProbeError::NotMattermost);
        }

        let config_body =
            unauthenticated_probe_get(&agent, &format!("{base}/api/v4/config/client?format=old"))?;
        parse_server_remote_info_from_config_json(&config_body)
    }
}

pub fn fetch_client_license(session: &LoginSuccess) -> Result<ClientLicense, String> {
    auth_get_json(session, "/api/v4/license/client?format=old")
}

pub fn fetch_current_user(session: &LoginSuccess) -> Result<MattermostUser, String> {
    auth_get_json(session, "/api/v4/users/me")
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PatchUserTimezoneRequest {
    pub timezone: UserTimezone,
}

pub fn patch_current_user_timezone(
    session: &LoginSuccess,
    timezone: &UserTimezone,
) -> Result<MattermostUser, String> {
    let body = PatchUserTimezoneRequest {
        timezone: timezone.clone(),
    };
    auth_put_json(session, "/api/v4/users/me/patch", &body)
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

/// Safely updates `notify_props` via read-modify-write:
/// 1. Re-fetches `GET /api/v4/users/me` so concurrent edits / unknown keys aren't lost.
/// 2. Overwrites only the edited section's owned keys in the freshly fetched map.
/// 3. Sends the complete merged map via `PUT /api/v4/users/me/patch`.
pub fn patch_current_user_notify_props(
    session: &LoginSuccess,
    updates: &[(String, String)],
) -> Result<MattermostUser, String> {
    let fresh_user = fetch_current_user(session)?;
    let merged = merge_notify_props(&fresh_user.notify_props, updates);
    let body = PatchUserNotifyPropsRequest {
        notify_props: merged,
    };
    auth_put_json(session, "/api/v4/users/me/patch", &body)
}

pub fn save_preferences(session: &LoginSuccess, preferences: &[Preference]) -> Result<(), String> {
    if preferences.is_empty() {
        return Ok(());
    }
    let _: serde_json::Value =
        auth_put_json(session, "/api/v4/users/me/preferences", &preferences)?;
    Ok(())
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

pub fn update_current_user_profile(
    session: &LoginSuccess,
    patch: &UpdateUserProfileRequest,
) -> Result<MattermostUser, String> {
    auth_put_json(session, "/api/v4/users/me/patch", patch)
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

fn user_password_path(user_id: &str) -> Result<String, String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required to update password.".to_string());
    }
    Ok(format!(
        "/api/v4/users/{}/password",
        percent_encode_path_segment(trimmed_id)
    ))
}

pub fn update_user_password(
    session: &LoginSuccess,
    user_id: &str,
    request: &UpdatePasswordRequest,
) -> Result<(), String> {
    if request.new_password.is_empty() {
        return Err("New password is required.".to_string());
    }
    let path = user_password_path(user_id)?;
    let _: serde_json::Value = auth_put_json(session, &path, request)?;
    Ok(())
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

fn user_sessions_path(user_id: &str) -> Result<String, String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required to fetch active sessions.".to_string());
    }
    Ok(format!(
        "/api/v4/users/{}/sessions",
        percent_encode_path_segment(trimmed_id)
    ))
}

pub fn fetch_user_sessions(
    session: &LoginSuccess,
    user_id: &str,
) -> Result<Vec<UserSession>, String> {
    let path = user_sessions_path(user_id)?;
    auth_get_json(session, &path)
}

fn revoke_user_session_path(user_id: &str) -> Result<String, String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required to revoke a session.".to_string());
    }
    Ok(format!(
        "/api/v4/users/{}/sessions/revoke",
        percent_encode_path_segment(trimmed_id)
    ))
}

pub fn revoke_user_session(
    session: &LoginSuccess,
    user_id: &str,
    session_id: &str,
) -> Result<(), String> {
    let trimmed_session_id = session_id.trim();
    if trimmed_session_id.is_empty() {
        return Err("Session ID is required to revoke a session.".to_string());
    }
    let path = revoke_user_session_path(user_id)?;
    let _: serde_json::Value = auth_post_json(
        session,
        &path,
        &RevokeSessionRequest {
            session_id: trimmed_session_id.to_string(),
        },
    )?;
    Ok(())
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

fn user_audits_path(user_id: &str) -> Result<String, String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required to fetch access history.".to_string());
    }
    Ok(format!(
        "/api/v4/users/{}/audits",
        percent_encode_path_segment(trimmed_id)
    ))
}

pub fn fetch_user_audits(session: &LoginSuccess, user_id: &str) -> Result<Vec<UserAudit>, String> {
    let path = user_audits_path(user_id)?;
    auth_get_json(session, &path)
}

pub(crate) fn build_profile_image_multipart_body(
    boundary: &str,
    filename: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let safe_name = filename.replace(['"', '\r', '\n'], "_");
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"{safe_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

pub fn upload_user_profile_image(
    session: &LoginSuccess,
    user_id: &str,
    filename: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required to upload a profile picture.".to_string());
    }
    if bytes.is_empty() {
        return Err("Selected image file is empty.".to_string());
    }
    let token = require_token(session)?;
    let boundary = format!(
        "----MattermostProfileImageBoundary{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let body = build_profile_image_multipart_body(&boundary, filename, bytes);
    let encoded_id = percent_encode_path_segment(trimmed_id);
    let url = format!("{}/api/v4/users/{encoded_id}/image", session.server_url);
    let agent = build_agent();
    let response = agent
        .post(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .header("Origin", &session.server_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .send(&body[..])
        .map_err(|err| format!("Network error: {err}"))?;

    let _: serde_json::Value = parse_json_response(response)?;
    Ok(())
}

pub fn delete_user_profile_image(session: &LoginSuccess, user_id: &str) -> Result<(), String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required to remove a profile picture.".to_string());
    }
    let encoded_id = percent_encode_path_segment(trimmed_id);
    let path = format!("/api/v4/users/{encoded_id}/image");
    let _: serde_json::Value = auth_delete_json(session, &path)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateUserActiveRequest {
    pub active: bool,
}

pub fn update_user_active(
    session: &LoginSuccess,
    user_id: &str,
    active: bool,
) -> Result<(), String> {
    let trimmed = user_id.trim();
    if trimmed.is_empty() {
        return Err("User ID is required to update account active status.".to_string());
    }
    let path = format!("/api/v4/users/{trimmed}/active");
    let _: serde_json::Value = auth_put_json(session, &path, &UpdateUserActiveRequest { active })?;
    Ok(())
}

pub fn revoke_all_sessions_for_user(session: &LoginSuccess, user_id: &str) -> Result<(), String> {
    let trimmed = user_id.trim();
    if trimmed.is_empty() {
        return Err("User ID is required to revoke sessions.".to_string());
    }
    let path = format!("/api/v4/users/{trimmed}/sessions/revoke/all");
    let _: serde_json::Value = auth_post_json(session, &path, &serde_json::json!({}))?;
    Ok(())
}

/// Runs the sequential account-deactivation contract:
/// 1. Deactivate the user (`active = false`); abort on failure without revoking sessions.
/// 2. Revoke all sessions; even if session revocation fails (e.g., because the server
///    already invalidated the token), allow local sign-out to proceed.
pub fn run_deactivate_account_sequence(
    update_active: impl FnOnce() -> Result<(), String>,
    revoke_sessions: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    update_active()?;
    let _ = revoke_sessions();
    Ok(())
}

pub fn deactivate_account(session: &LoginSuccess, user_id: &str) -> Result<(), String> {
    run_deactivate_account_sequence(
        || update_user_active(session, user_id, false),
        || revoke_all_sessions_for_user(session, user_id),
    )
}

fn synthesize_default_categories(
    user_id: &str,
    team_id: &str,
    channels: &[Channel],
    preferences: &[Preference],
) -> OrderedSidebarCategories {
    let favorite_ids: HashSet<&str> = preferences
        .iter()
        .filter(|p| p.category == "favorite_channel" && p.value == "true")
        .map(|p| p.name.as_str())
        .collect();

    let mut fav_ids = Vec::new();
    let mut ch_ids = Vec::new();
    let mut dm_ids = Vec::new();

    for ch in channels {
        if ch.delete_at != 0 {
            continue;
        }
        if favorite_ids.contains(ch.id.as_str()) {
            fav_ids.push(ch.id.clone());
        } else if ch.channel_type == "D" || ch.channel_type == "G" {
            dm_ids.push(ch.id.clone());
        } else {
            ch_ids.push(ch.id.clone());
        }
    }

    let fav_id = format!("local_favorites_{team_id}");
    let ch_id = format!("local_channels_{team_id}");
    let dm_id = format!("local_direct_messages_{team_id}");

    OrderedSidebarCategories {
        order: vec![fav_id.clone(), ch_id.clone(), dm_id.clone()],
        categories: vec![
            SidebarCategory {
                id: fav_id,
                user_id: user_id.to_string(),
                team_id: team_id.to_string(),
                sort_order: 0,
                sorting: String::new(),
                category_type: "favorites".to_string(),
                display_name: "Favorites".to_string(),
                muted: false,
                collapsed: false,
                channel_ids: fav_ids,
            },
            SidebarCategory {
                id: ch_id,
                user_id: user_id.to_string(),
                team_id: team_id.to_string(),
                sort_order: 10,
                sorting: String::new(),
                category_type: "channels".to_string(),
                display_name: "Channels".to_string(),
                muted: false,
                collapsed: false,
                channel_ids: ch_ids,
            },
            SidebarCategory {
                id: dm_id,
                user_id: user_id.to_string(),
                team_id: team_id.to_string(),
                sort_order: 20,
                sorting: "recent".to_string(),
                category_type: "direct_messages".to_string(),
                display_name: "Direct Messages".to_string(),
                muted: false,
                collapsed: false,
                channel_ids: dm_ids,
            },
        ],
    }
}

pub fn fetch_team_sidebar(
    session: &LoginSuccess,
    team_id: &str,
    preferences: &[Preference],
) -> Result<TeamSidebarData, String> {
    let channels_path = format!("/api/v4/users/me/teams/{team_id}/channels?include_deleted=false");
    let channels: Vec<Channel> = auth_get_json(session, &channels_path)?;

    let members_path = format!("/api/v4/users/me/teams/{team_id}/channels/members");
    let members: Vec<ChannelMember> = auth_get_json(session, &members_path).unwrap_or_default();
    let members_by_channel: HashMap<String, ChannelMember> = members
        .into_iter()
        .map(|m| (m.channel_id.clone(), m))
        .collect();

    let categories_path = format!("/api/v4/users/me/teams/{team_id}/channels/categories");
    let categories: OrderedSidebarCategories = auth_get_json(session, &categories_path)
        .unwrap_or_else(|_| {
            synthesize_default_categories(&session.user.id, team_id, &channels, preferences)
        });

    let mut user_ids_set: HashSet<String> = HashSet::new();
    for ch in &channels {
        if ch.channel_type == "D"
            && let Some(teammate_id) = get_user_id_from_channel_name(&session.user.id, &ch.name)
        {
            user_ids_set.insert(teammate_id);
        }
    }

    let mut users_by_id: HashMap<String, MattermostUser> = HashMap::new();
    users_by_id.insert(session.user.id.clone(), session.user.clone());

    let fetch_ids: Vec<String> = user_ids_set
        .iter()
        .filter(|id| *id != &session.user.id)
        .cloned()
        .collect();

    for (id, profile) in fetch_users_by_ids(session, &fetch_ids) {
        users_by_id.insert(id, profile);
    }

    let mut status_ids: Vec<String> = user_ids_set.into_iter().collect();
    if !status_ids.contains(&session.user.id) {
        status_ids.push(session.user.id.clone());
    }

    let statuses_by_user_id: HashMap<String, String> = fetch_user_statuses(session, &status_ids)
        .unwrap_or_default()
        .into_iter()
        .map(|st| (st.user_id, st.status))
        .collect();

    Ok(TeamSidebarData {
        team_id: team_id.to_string(),
        channels,
        members_by_channel,
        categories,
        users_by_id,
        statuses_by_user_id,
        preferences: preferences.to_vec(),
    })
}

pub fn fetch_user_statuses(
    session: &LoginSuccess,
    user_ids: &[String],
) -> Result<Vec<UserStatus>, String> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut all_statuses = Vec::new();
    for chunk in user_ids.chunks(200) {
        let statuses = auth_post_json::<Vec<String>, Vec<UserStatus>>(
            session,
            "/api/v4/users/status/ids",
            &chunk.to_vec(),
        )?;
        all_statuses.extend(statuses);
    }
    Ok(all_statuses)
}

pub fn update_user_status(
    session: &LoginSuccess,
    user_id: &str,
    status: &str,
    dnd_end_time: Option<i64>,
) -> Result<UserStatus, String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required to update user status.".to_string());
    }
    let encoded_id = percent_encode_path_segment(trimmed_id);
    let path = format!("/api/v4/users/{encoded_id}/status");
    let body = UpdateUserStatusRequest::new(trimmed_id, status, dnd_end_time);
    auth_put_json(session, &path, &body)
}

pub fn custom_status_path(user_id: &str) -> Result<String, String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required for custom status.".to_string());
    }
    let encoded_id = percent_encode_path_segment(trimmed_id);
    Ok(format!("/api/v4/users/{encoded_id}/status/custom"))
}

pub fn recent_custom_status_delete_path(user_id: &str) -> Result<String, String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required to remove a recent custom status.".to_string());
    }
    let encoded_id = percent_encode_path_segment(trimmed_id);
    Ok(format!(
        "/api/v4/users/{encoded_id}/status/custom/recent/delete"
    ))
}

pub fn update_custom_status(
    session: &LoginSuccess,
    user_id: &str,
    status: &CustomStatus,
) -> Result<(), String> {
    let path = custom_status_path(user_id)?;
    let resp: StatusOkResponse = auth_put_json(session, &path, status)?;
    let _ = resp.status;
    Ok(())
}

pub fn unset_custom_status(session: &LoginSuccess, user_id: &str) -> Result<(), String> {
    let path = custom_status_path(user_id)?;
    let resp: StatusOkResponse = auth_delete_json(session, &path)?;
    let _ = resp.status;
    Ok(())
}

pub fn remove_recent_custom_status(
    session: &LoginSuccess,
    user_id: &str,
    status: &CustomStatus,
) -> Result<(), String> {
    let path = recent_custom_status_delete_path(user_id)?;
    let resp: StatusOkResponse = auth_post_json(session, &path, status)?;
    let _ = resp.status;
    Ok(())
}

pub fn logout_user(session: &LoginSuccess) -> Result<(), String> {
    let resp: StatusOkResponse =
        auth_post_json(session, "/api/v4/users/logout", &serde_json::json!({}))?;
    let _ = resp.status;
    Ok(())
}

pub fn fetch_users_by_ids(
    session: &LoginSuccess,
    user_ids: &[String],
) -> HashMap<String, MattermostUser> {
    let mut users = HashMap::new();
    for chunk in user_ids.chunks(200) {
        if let Ok(profiles) = auth_post_json::<Vec<String>, Vec<MattermostUser>>(
            session,
            "/api/v4/users/ids",
            &chunk.to_vec(),
        ) {
            for profile in profiles {
                users.insert(profile.id.clone(), profile);
            }
        }
    }
    users
}

pub fn fetch_users_by_usernames(
    session: &LoginSuccess,
    usernames: &[String],
) -> HashMap<String, MattermostUser> {
    let mut users = HashMap::new();
    for chunk in usernames.chunks(200) {
        if let Ok(profiles) = auth_post_json::<Vec<String>, Vec<MattermostUser>>(
            session,
            "/api/v4/users/usernames",
            &chunk.to_vec(),
        ) {
            for profile in profiles {
                users.insert(profile.id.clone(), profile);
            }
        }
    }
    users
}

pub fn channel_path(channel_id: &str) -> String {
    format!("/api/v4/channels/{channel_id}")
}

pub fn fetch_channel(session: &LoginSuccess, channel_id: &str) -> Result<Channel, String> {
    auth_get_json(session, &channel_path(channel_id))
}

pub fn fetch_channel_stats(
    session: &LoginSuccess,
    channel_id: &str,
) -> Result<ChannelStats, String> {
    let path = format!("/api/v4/channels/{channel_id}/stats");
    auth_get_json(session, &path)
}

pub fn fetch_channel_posts(
    session: &LoginSuccess,
    channel_id: &str,
    before_post_id: Option<&str>,
    per_page: usize,
    known_user_ids: &HashSet<String>,
    gm_usernames_to_resolve: &[String],
    include_stats: bool,
) -> Result<ChannelPostsPayload, String> {
    let mut path = format!("/api/v4/channels/{channel_id}/posts?per_page={per_page}");
    if let Some(before_id) = before_post_id.filter(|id| !id.is_empty()) {
        path.push_str(&format!("&before={before_id}"));
    }

    let post_list: PostList = auth_get_json(session, &path)?;
    let mut users = HashMap::new();

    for post in post_list.posts.values() {
        for participant in &post.participants {
            if !participant.id.is_empty() {
                users.insert(participant.id.clone(), participant.clone());
            }
        }
    }

    let missing_ids: Vec<String> = post_list
        .posts
        .values()
        .map(|p| p.user_id.as_str())
        .filter(|id| !id.is_empty() && !known_user_ids.contains(*id) && !users.contains_key(*id))
        .map(str::to_string)
        .collect::<HashSet<String>>()
        .into_iter()
        .collect();

    if !missing_ids.is_empty() {
        users.extend(fetch_users_by_ids(session, &missing_ids));
    }

    if !gm_usernames_to_resolve.is_empty() {
        users.extend(fetch_users_by_usernames(session, gm_usernames_to_resolve));
    }

    let stats = if include_stats {
        fetch_channel_stats(session, channel_id).ok()
    } else {
        None
    };

    Ok(ChannelPostsPayload {
        post_list,
        users,
        stats,
    })
}

pub fn fetch_post_thread(
    session: &LoginSuccess,
    root_post_id: &str,
    known_user_ids: &HashSet<String>,
) -> Result<ChannelPostsPayload, String> {
    let path = format!("/api/v4/posts/{root_post_id}/thread?perPage=100");
    let post_list: PostList = auth_get_json(session, &path)?;
    let mut users = HashMap::new();

    for post in post_list.posts.values() {
        for participant in &post.participants {
            if !participant.id.is_empty() {
                users.insert(participant.id.clone(), participant.clone());
            }
        }
    }

    let missing_ids: Vec<String> = post_list
        .posts
        .values()
        .map(|p| p.user_id.as_str())
        .filter(|id| !id.is_empty() && !known_user_ids.contains(*id) && !users.contains_key(*id))
        .map(str::to_string)
        .collect::<HashSet<String>>()
        .into_iter()
        .collect();

    if !missing_ids.is_empty() {
        users.extend(fetch_users_by_ids(session, &missing_ids));
    }

    Ok(ChannelPostsPayload {
        post_list,
        users,
        stats: None,
    })
}

pub const FLAGGED_POSTS_PER_PAGE: usize = 60;

pub fn search_posts_path(team_id: Option<&str>) -> String {
    match team_id.map(str::trim).filter(|id| !id.is_empty()) {
        Some(tid) => format!("/api/v4/teams/{tid}/posts/search"),
        None => "/api/v4/posts/search".to_string(),
    }
}

pub fn flagged_posts_path(user_id: &str, page: usize, per_page: usize) -> String {
    format!("/api/v4/users/{user_id}/posts/flagged?page={page}&per_page={per_page}")
}

fn hydrate_post_list_users(
    session: &LoginSuccess,
    post_list: &PostList,
    known_user_ids: &HashSet<String>,
) -> HashMap<String, MattermostUser> {
    let mut users = HashMap::new();

    for post in post_list.posts.values() {
        for participant in &post.participants {
            if !participant.id.is_empty() {
                users.insert(participant.id.clone(), participant.clone());
            }
        }
    }

    let missing_ids: Vec<String> = post_list
        .posts
        .values()
        .map(|p| p.user_id.as_str())
        .filter(|id| !id.is_empty() && !known_user_ids.contains(*id) && !users.contains_key(*id))
        .map(str::to_string)
        .collect::<HashSet<String>>()
        .into_iter()
        .collect();

    if !missing_ids.is_empty() {
        users.extend(fetch_users_by_ids(session, &missing_ids));
    }

    users
}

pub fn search_posts(
    session: &LoginSuccess,
    team_id: Option<&str>,
    request: &PostSearchRequest,
    known_user_ids: &HashSet<String>,
) -> Result<PostSearchPayload, String> {
    if request.terms.trim().is_empty() {
        return Err("Enter a search query or filter.".to_string());
    }

    let path = search_posts_path(team_id);

    let post_list: PostList = auth_post_json(session, &path, request)?;
    let users = hydrate_post_list_users(session, &post_list, known_user_ids);

    Ok(PostSearchPayload { post_list, users })
}

pub fn fetch_flagged_posts(
    session: &LoginSuccess,
    known_user_ids: &HashSet<String>,
) -> Result<PostSearchPayload, String> {
    let path = flagged_posts_path(&session.user.id, 0, FLAGGED_POSTS_PER_PAGE);
    let post_list: PostList = auth_get_json(session, &path)?;
    let users = hydrate_post_list_users(session, &post_list, known_user_ids);
    Ok(PostSearchPayload { post_list, users })
}

#[derive(Serialize)]
struct ViewChannelRequest<'a> {
    channel_id: &'a str,
    prev_channel_id: &'a str,
}

pub fn mark_channel_viewed(
    session: &LoginSuccess,
    channel_id: &str,
    prev_channel_id: Option<&str>,
) -> Result<(), String> {
    let body = ViewChannelRequest {
        channel_id,
        prev_channel_id: prev_channel_id.unwrap_or(""),
    };
    let _: serde_json::Value = auth_post_json(session, "/api/v4/channels/members/me/view", &body)?;
    Ok(())
}

/// Optimistically clears local unread, mention, and urgent mention counts for the given channels.
pub fn mark_channels_read_optimistically(data: &mut TeamSidebarData, channel_ids: &[String]) {
    for channel_id in channel_ids {
        let Some(channel) = data.channels.iter().find(|c| &c.id == channel_id) else {
            continue;
        };
        let total = channel.total_msg_count;
        let total_root = channel.total_msg_count_root;
        if let Some(member) = data.members_by_channel.get_mut(channel_id) {
            member.msg_count = total;
            member.msg_count_root = total_root;
            member.mention_count = 0;
            member.mention_count_root = 0;
            member.urgent_mention_count = 0;
        }
    }
}

/// Updates local channel and member message/mention counts when a WebSocket `posted` event arrives.
pub fn apply_posted_to_sidebar(
    data: &mut TeamSidebarData,
    current_user_id: &str,
    post: &Post,
    mentions: &[String],
    is_active_channel: bool,
    is_active_thread: bool,
    crt_enabled: bool,
) -> bool {
    let Some(channel) = data.channels.iter_mut().find(|c| c.id == post.channel_id) else {
        return false;
    };

    let is_root = post.root_id.is_empty();
    channel.total_msg_count += 1;
    channel.last_post_at = channel.last_post_at.max(post.create_at);
    if is_root {
        channel.total_msg_count_root += 1;
        channel.last_root_post_at = channel.last_root_post_at.max(post.create_at);
    }

    let total = channel.total_msg_count;
    let total_root = channel.total_msg_count_root;

    if let Some(member) = data.members_by_channel.get_mut(&post.channel_id) {
        let is_own_post = post.user_id == current_user_id;
        let is_viewed_here =
            is_own_post || (is_active_channel && (!crt_enabled || is_root || is_active_thread));
        if is_viewed_here {
            member.msg_count = total;
            if is_root {
                member.msg_count_root = total_root;
            }
        } else if mentions.iter().any(|id| id == current_user_id) {
            member.mention_count += 1;
            if is_root {
                member.mention_count_root += 1;
            }
        }
    }

    true
}

pub fn update_sidebar_category(
    session: &LoginSuccess,
    team_id: &str,
    category: &SidebarCategory,
) -> Result<SidebarCategory, String> {
    let path = format!(
        "/api/v4/users/me/teams/{team_id}/channels/categories/{}",
        category.id
    );
    auth_put_json(session, &path, category)
}

pub fn create_post(session: &LoginSuccess, request: &CreatePostRequest) -> Result<Post, String> {
    auth_post_json(session, "/api/v4/posts", request)
}

pub fn fetch_custom_emojis(session: &LoginSuccess) -> Result<Vec<CustomEmoji>, String> {
    auth_get_json(session, "/api/v4/emoji?page=0&per_page=100")
}

fn percent_encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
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

#[derive(Serialize)]
struct AddReactionRequest<'a> {
    user_id: &'a str,
    post_id: &'a str,
    emoji_name: &'a str,
}

pub fn add_reaction(
    session: &LoginSuccess,
    post_id: &str,
    emoji_name: &str,
) -> Result<Reaction, String> {
    let body = AddReactionRequest {
        user_id: &session.user.id,
        post_id,
        emoji_name,
    };
    auth_post_json(session, "/api/v4/reactions", &body)
}

pub fn remove_reaction(
    session: &LoginSuccess,
    post_id: &str,
    emoji_name: &str,
) -> Result<(), String> {
    let encoded_emoji = percent_encode_path_segment(emoji_name);
    let path = format!("/api/v4/users/me/posts/{post_id}/reactions/{encoded_emoji}");
    let _: serde_json::Value = auth_delete_json(session, &path)?;
    Ok(())
}

pub fn is_post_saved(preferences: &[Preference], post_id: &str) -> bool {
    preferences
        .iter()
        .any(|p| p.is_flagged_post_saved() && p.name == post_id)
}

pub fn save_post(session: &LoginSuccess, post_id: &str) -> Result<(), String> {
    let body = vec![Preference::flagged_post(&session.user.id, post_id)];
    let _: serde_json::Value = auth_put_json(session, "/api/v4/users/me/preferences", &body)?;
    Ok(())
}

pub fn unsave_post(session: &LoginSuccess, post_id: &str) -> Result<(), String> {
    let body = vec![Preference::flagged_post(&session.user.id, post_id)];
    let _: serde_json::Value =
        auth_post_json(session, "/api/v4/users/me/preferences/delete", &body)?;
    Ok(())
}

pub fn pin_post(session: &LoginSuccess, post_id: &str) -> Result<(), String> {
    let path = format!("/api/v4/posts/{post_id}/pin");
    let _: serde_json::Value = auth_post_json(session, &path, &serde_json::json!({}))?;
    Ok(())
}

pub fn unpin_post(session: &LoginSuccess, post_id: &str) -> Result<(), String> {
    let path = format!("/api/v4/posts/{post_id}/unpin");
    let _: serde_json::Value = auth_post_json(session, &path, &serde_json::json!({}))?;
    Ok(())
}

pub fn mark_post_unread(session: &LoginSuccess, post_id: &str) -> Result<ChannelUnreadAt, String> {
    let path = format!("/api/v4/users/me/posts/{post_id}/set_unread");
    auth_post_json(session, &path, &serde_json::json!({}))
}

#[derive(Serialize)]
struct PostReminderRequest {
    target_time: i64,
}

pub fn set_post_reminder(
    session: &LoginSuccess,
    post_id: &str,
    target_time_secs: i64,
) -> Result<(), String> {
    let path = format!("/api/v4/users/me/posts/{post_id}/reminder");
    let body = PostReminderRequest {
        target_time: target_time_secs,
    };
    let _: serde_json::Value = auth_post_json(session, &path, &body)?;
    Ok(())
}

pub fn post_permalink(server_url: &str, team_name: &str, post_id: &str) -> String {
    let base = server_url.trim_end_matches('/');
    if team_name.trim().is_empty() {
        format!("{base}/_redirect/pl/{post_id}")
    } else {
        format!("{base}/{}/pl/{post_id}", team_name.trim())
    }
}

pub(crate) fn build_multipart_file_body(
    boundary: &str,
    channel_id: &str,
    filename: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let safe_name = filename.replace(['"', '\r', '\n'], "_");
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"channel_id\"\r\n\r\n{channel_id}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"{safe_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

pub fn upload_file(
    session: &LoginSuccess,
    channel_id: &str,
    filename: &str,
    bytes: &[u8],
) -> Result<FileInfo, String> {
    let token = require_token(session)?;
    let boundary = format!(
        "----MattermostUploadBoundary{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let body = build_multipart_file_body(&boundary, channel_id, filename, bytes);
    let url = format!("{}/api/v4/files", session.server_url);
    let agent = build_agent();
    let response = agent
        .post(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .header("Origin", &session.server_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .send(&body[..])
        .map_err(|err| format!("Network error: {err}"))?;

    let parsed: FileUploadResponse = parse_json_response(response)?;
    parsed
        .file_infos
        .into_iter()
        .next()
        .ok_or_else(|| "Server did not return uploaded file metadata.".to_string())
}

pub fn fetch_initial_workspace(session: &LoginSuccess) -> Result<WorkspaceLoadResult, String> {
    let teams = fetch_teams(session)?;
    let preferences = fetch_preferences(session).unwrap_or_default();
    let server_client_config = fetch_server_client_config(session).unwrap_or_default();
    let client_license = fetch_client_license(session).unwrap_or_default();
    let active_team_id = teams.first().map(|t| t.id.clone());

    let sidebar = match active_team_id.as_deref() {
        Some(team_id) => Some(fetch_team_sidebar(session, team_id, &preferences)?),
        None => None,
    };

    let mut own_status = sidebar
        .as_ref()
        .and_then(|s| s.statuses_by_user_id.get(&session.user.id).cloned());
    let mut own_dnd_end_time = None;
    if (own_status.is_none() || own_status.as_deref() == Some("dnd"))
        && let Ok(statuses) = fetch_user_statuses(session, std::slice::from_ref(&session.user.id))
        && let Some(st) = statuses
            .into_iter()
            .find(|st| st.user_id == session.user.id)
    {
        if st.status == "dnd" {
            own_dnd_end_time = Some(st.dnd_end_time);
        }
        own_status = Some(st.status);
    }

    Ok(WorkspaceLoadResult {
        teams,
        active_team_id,
        preferences,
        server_client_config,
        client_license,
        sidebar,
        own_status,
        own_dnd_end_time,
    })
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

pub fn resolve_group_unread_channels(
    preferences: &[Preference],
    config: &ServerClientConfig,
) -> bool {
    if let Some(value) = find_preference(preferences, "sidebar_settings", "show_unread_section") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed == "true";
        }
    }

    if let Some(legacy_raw) = find_preference(preferences, "sidebar_settings", "") {
        let trimmed = legacy_raw.trim();
        if !trimmed.is_empty()
            && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed)
            && let Some(unreads_at_top) = parsed.get("unreads_at_top").and_then(|v| v.as_str())
        {
            return unreads_at_top == "true";
        }
    }

    config
        .experimental_group_unread_channels
        .trim()
        .eq_ignore_ascii_case("default_on")
}

fn calculate_unread(
    channel: &Channel,
    member: Option<&ChannelMember>,
    crt_enabled: bool,
    category_muted: bool,
) -> (bool, i64, bool, bool) {
    let Some(member) = member else {
        return (false, 0, false, category_muted);
    };

    let is_muted = category_muted || member.notify_props.mark_unread == "mention";
    let (messages, mentions) = if crt_enabled {
        (
            (channel.total_msg_count_root - member.msg_count_root).max(0),
            member.mention_count_root.max(0),
        )
    } else {
        (
            (channel.total_msg_count - member.msg_count).max(0),
            member.mention_count.max(0),
        )
    };
    let has_urgent = member.urgent_mention_count > 0;
    let is_unread = mentions > 0 || (!is_muted && messages > 0);

    (is_unread, mentions, has_urgent, is_muted)
}

fn resolve_channel_display(
    channel: &Channel,
    current_user: &MattermostUser,
    data: &TeamSidebarData,
    name_format: &str,
) -> (String, SidebarChannelKind) {
    match channel.channel_type.as_str() {
        "P" => {
            let name = if !channel.display_name.trim().is_empty() {
                channel.display_name.clone()
            } else {
                channel.name.clone()
            };
            (name, SidebarChannelKind::Private)
        }
        "D" => {
            let teammate_id = get_user_id_from_channel_name(&current_user.id, &channel.name)
                .unwrap_or_else(|| current_user.id.clone());
            let is_self = teammate_id == current_user.id;
            let teammate = data.users_by_id.get(&teammate_id);
            let base_name = teammate
                .map(|u| u.formatted_name(name_format))
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    if !channel.display_name.trim().is_empty() {
                        Some(channel.display_name.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| teammate_id.clone());

            let display_name = if is_self {
                format!("{base_name} (you)")
            } else {
                base_name
            };

            let status = data
                .statuses_by_user_id
                .get(&teammate_id)
                .cloned()
                .unwrap_or_else(|| "offline".to_string());
            let initials = teammate
                .map(MattermostUser::initials)
                .filter(|i| !i.is_empty())
                .unwrap_or_else(|| "DM".to_string());

            (
                display_name,
                SidebarChannelKind::Direct {
                    teammate_id,
                    status,
                    is_self,
                    initials,
                },
            )
        }
        "G" => {
            let parts: Vec<&str> = channel
                .display_name
                .split(", ")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            let member_count = parts.len().max(2);
            let mut names: Vec<String> = parts
                .into_iter()
                .filter(|username| *username != current_user.username)
                .map(|username| {
                    data.users_by_id
                        .values()
                        .find(|u| u.username == username)
                        .map(|u| u.formatted_name(name_format))
                        .unwrap_or_else(|| username.to_string())
                })
                .collect();
            names.sort_by_key(|a| a.to_lowercase());
            let display_name = if names.is_empty() {
                if !channel.display_name.trim().is_empty() {
                    channel.display_name.clone()
                } else {
                    "Group Message".to_string()
                }
            } else {
                names.join(", ")
            };
            (display_name, SidebarChannelKind::Group { member_count })
        }
        _ => {
            let name = if !channel.display_name.trim().is_empty() {
                channel.display_name.clone()
            } else {
                channel.name.clone()
            };
            (name, SidebarChannelKind::Public)
        }
    }
}

fn default_section_title(category: &SidebarCategory) -> String {
    if !category.display_name.trim().is_empty() {
        return category.display_name.clone();
    }
    match category.category_type.as_str() {
        "favorites" => "Favorites".to_string(),
        "channels" => "Channels".to_string(),
        "direct_messages" => "Direct Messages".to_string(),
        _ => "Category".to_string(),
    }
}

fn dm_last_viewed_at(
    channel_id: &str,
    member: Option<&ChannelMember>,
    preferences: &[Preference],
) -> i64 {
    let member_ts = member.map(|m| m.last_viewed_at).unwrap_or(0);
    let approx_ts = find_preference(preferences, "channel_approximate_view_time", channel_id)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let open_ts = find_preference(preferences, "channel_open_time", channel_id)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    member_ts.max(approx_ts).max(open_ts)
}

#[allow(clippy::too_many_arguments)]
fn should_show_dm_or_gm(
    channel: &Channel,
    category_type: &str,
    current_user: &MattermostUser,
    data: &TeamSidebarData,
    selected_channel_id: Option<&str>,
    is_unread: bool,
    has_dm_show_prefs: bool,
    has_gm_show_prefs: bool,
) -> bool {
    if is_unread || selected_channel_id == Some(channel.id.as_str()) {
        return true;
    }

    if channel.channel_type == "D" {
        let teammate_id = get_user_id_from_channel_name(&current_user.id, &channel.name);
        if category_type == "direct_messages"
            && let Some(tid) = teammate_id.as_deref()
            && let Some(teammate) = data.users_by_id.get(tid)
        {
            let last_viewed = dm_last_viewed_at(
                &channel.id,
                data.members_by_channel.get(&channel.id),
                &data.preferences,
            );
            if teammate.delete_at > 0 && teammate.delete_at > last_viewed {
                return false;
            }
        }

        if has_dm_show_prefs && let Some(tid) = teammate_id.as_deref() {
            return matches!(
                find_preference(&data.preferences, "direct_channel_show", tid),
                Some(val) if val != "false"
            );
        }
    } else if channel.channel_type == "G" && has_gm_show_prefs {
        return matches!(
            find_preference(&data.preferences, "group_channel_show", &channel.id),
            Some(val) if val != "false"
        );
    }

    true
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn build_sidebar_sections(
    data: &TeamSidebarData,
    current_user: &MattermostUser,
    selected_channel_id: Option<&str>,
    filter_query: &str,
    unread_only: bool,
) -> Vec<SidebarSection> {
    let crt_enabled = is_crt_enabled(&data.preferences);
    let name_format = teammate_name_display(&data.preferences);
    build_sidebar_sections_with_display(
        data,
        current_user,
        selected_channel_id,
        filter_query,
        unread_only,
        crt_enabled,
        name_format,
    )
}

pub const UNREADS_CATEGORY_TYPE: &str = "unreads";

fn channel_activity_timestamp(channel: &Channel, crt_enabled: bool) -> i64 {
    if crt_enabled && channel.last_root_post_at > 0 {
        channel.last_root_post_at
    } else {
        channel.last_post_at
    }
    .max(channel.create_at)
}

#[derive(Clone, Copy, Debug)]
pub struct SidebarSectionOptions<'a> {
    pub selected_channel_id: Option<&'a str>,
    pub filter_query: &'a str,
    pub unread_only: bool,
    pub crt_enabled: bool,
    pub name_format: &'a str,
    pub group_unread_channels: bool,
}

pub fn build_sidebar_sections_with_display(
    data: &TeamSidebarData,
    current_user: &MattermostUser,
    selected_channel_id: Option<&str>,
    filter_query: &str,
    unread_only: bool,
    crt_enabled: bool,
    name_format: &str,
) -> Vec<SidebarSection> {
    build_sidebar_sections_with_settings(
        data,
        current_user,
        SidebarSectionOptions {
            selected_channel_id,
            filter_query,
            unread_only,
            crt_enabled,
            name_format,
            group_unread_channels: false,
        },
    )
}

pub fn build_sidebar_sections_with_settings(
    data: &TeamSidebarData,
    current_user: &MattermostUser,
    options: SidebarSectionOptions<'_>,
) -> Vec<SidebarSection> {
    let SidebarSectionOptions {
        selected_channel_id,
        filter_query,
        unread_only,
        crt_enabled,
        name_format,
        group_unread_channels,
    } = options;
    let effective_unread_only = if group_unread_channels {
        false
    } else {
        unread_only
    };
    let dm_limit = visible_dm_limit(&data.preferences);
    let query = filter_query.trim().to_lowercase();

    let has_dm_show_prefs = data
        .preferences
        .iter()
        .any(|p| p.category == "direct_channel_show");
    let has_gm_show_prefs = data
        .preferences
        .iter()
        .any(|p| p.category == "group_channel_show");

    let channels_by_id: HashMap<&str, &Channel> =
        data.channels.iter().map(|c| (c.id.as_str(), c)).collect();

    // Order categories using OrderedSidebarCategories.order, appending any remaining by sort_order.
    let by_cat_id: HashMap<&str, &SidebarCategory> = data
        .categories
        .categories
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    let mut ordered_categories: Vec<SidebarCategory> = Vec::new();
    let mut seen_cat_ids: HashSet<String> = HashSet::new();

    for cat_id in &data.categories.order {
        if let Some(cat) = by_cat_id.get(cat_id.as_str())
            && seen_cat_ids.insert(cat.id.clone())
        {
            ordered_categories.push((*cat).clone());
        }
    }

    let mut remaining: Vec<&SidebarCategory> = data
        .categories
        .categories
        .iter()
        .filter(|c| !seen_cat_ids.contains(&c.id))
        .collect();
    remaining.sort_by_key(|c| c.sort_order);
    for cat in remaining {
        ordered_categories.push(cat.clone());
    }

    // Ensure Favorites, Channels, and Direct Messages sections always exist.
    if !ordered_categories
        .iter()
        .any(|c| c.category_type == "favorites")
    {
        ordered_categories.insert(
            0,
            SidebarCategory {
                id: format!("local_favorites_{}", data.team_id),
                user_id: current_user.id.clone(),
                team_id: data.team_id.clone(),
                sort_order: 0,
                sorting: String::new(),
                category_type: "favorites".to_string(),
                display_name: "Favorites".to_string(),
                muted: false,
                collapsed: false,
                channel_ids: Vec::new(),
            },
        );
    }
    if !ordered_categories
        .iter()
        .any(|c| c.category_type == "channels")
    {
        ordered_categories.push(SidebarCategory {
            id: format!("local_channels_{}", data.team_id),
            user_id: current_user.id.clone(),
            team_id: data.team_id.clone(),
            sort_order: 10,
            sorting: String::new(),
            category_type: "channels".to_string(),
            display_name: "Channels".to_string(),
            muted: false,
            collapsed: false,
            channel_ids: Vec::new(),
        });
    }
    if !ordered_categories
        .iter()
        .any(|c| c.category_type == "direct_messages")
    {
        ordered_categories.push(SidebarCategory {
            id: format!("local_direct_messages_{}", data.team_id),
            user_id: current_user.id.clone(),
            team_id: data.team_id.clone(),
            sort_order: 20,
            sorting: "recent".to_string(),
            category_type: "direct_messages".to_string(),
            display_name: "Direct Messages".to_string(),
            muted: false,
            collapsed: false,
            channel_ids: Vec::new(),
        });
    }

    // Collect favorite channel IDs and track all categorized channel IDs for orphan fallback.
    let favorite_ids: HashSet<String> = ordered_categories
        .iter()
        .filter(|c| c.category_type == "favorites")
        .flat_map(|c| c.channel_ids.iter().cloned())
        .collect();

    let categorized_ids: HashSet<String> = ordered_categories
        .iter()
        .flat_map(|c| c.channel_ids.iter().cloned())
        .collect();

    let mut orphan_regular_ids: Vec<String> = Vec::new();
    let mut orphan_dm_ids: Vec<String> = Vec::new();
    for ch in &data.channels {
        if !categorized_ids.contains(&ch.id) {
            if ch.channel_type == "D" || ch.channel_type == "G" {
                orphan_dm_ids.push(ch.id.clone());
            } else {
                orphan_regular_ids.push(ch.id.clone());
            }
        }
    }

    let mut sections: Vec<SidebarSection> = ordered_categories
        .into_iter()
        .map(|mut category| {
            if category.category_type == "channels" && !orphan_regular_ids.is_empty() {
                category.channel_ids.append(&mut orphan_regular_ids);
            } else if category.category_type == "direct_messages" && !orphan_dm_ids.is_empty() {
                category.channel_ids.append(&mut orphan_dm_ids);
            }

            let mut resolved_items: Vec<SidebarChannelItem> = Vec::new();
            let mut dm_unread_count = 0usize;

            for channel_id in &category.channel_ids {
                let Some(&channel) = channels_by_id.get(channel_id.as_str()) else {
                    continue;
                };
                if channel.delete_at != 0 && selected_channel_id != Some(channel.id.as_str()) {
                    continue;
                }

                let member = data.members_by_channel.get(&channel.id);
                let (is_unread, mentions, has_urgent, is_muted) =
                    calculate_unread(channel, member, crt_enabled, category.muted);

                if (channel.channel_type == "D" || channel.channel_type == "G")
                    && !should_show_dm_or_gm(
                        channel,
                        &category.category_type,
                        current_user,
                        data,
                        selected_channel_id,
                        is_unread,
                        has_dm_show_prefs,
                        has_gm_show_prefs,
                    )
                {
                    continue;
                }

                if is_unread {
                    dm_unread_count += 1;
                }

                let (display_name, kind) =
                    resolve_channel_display(channel, current_user, data, name_format);

                resolved_items.push(SidebarChannelItem {
                    channel: channel.clone(),
                    display_name,
                    kind,
                    is_unread,
                    mentions,
                    has_urgent,
                    is_muted,
                    is_favorite: favorite_ids.contains(&channel.id),
                });
            }

            // Apply Mattermost's autoclose DM limit in the Direct Messages category.
            if category.category_type == "direct_messages" {
                let max_visible = dm_limit.max(dm_unread_count);
                if resolved_items.len() > max_visible {
                    resolved_items.sort_by(|a, b| {
                        let a_sel = selected_channel_id == Some(a.channel.id.as_str());
                        let b_sel = selected_channel_id == Some(b.channel.id.as_str());
                        b.is_unread
                            .cmp(&a.is_unread)
                            .then_with(|| b_sel.cmp(&a_sel))
                            .then_with(|| {
                                let a_lv = dm_last_viewed_at(
                                    &a.channel.id,
                                    data.members_by_channel.get(&a.channel.id),
                                    &data.preferences,
                                );
                                let b_lv = dm_last_viewed_at(
                                    &b.channel.id,
                                    data.members_by_channel.get(&b.channel.id),
                                    &data.preferences,
                                );
                                b_lv.cmp(&a_lv)
                            })
                    });
                    resolved_items.truncate(max_visible);
                }
            }

            // Sort items according to category.sorting.
            match category.sorting.as_str() {
                "recent" => {
                    resolved_items.sort_by(|a, b| {
                        let a_ts = channel_activity_timestamp(&a.channel, crt_enabled);
                        let b_ts = channel_activity_timestamp(&b.channel, crt_enabled);
                        b_ts.cmp(&a_ts)
                    });
                }
                "manual" => {
                    // Keep category.channel_ids order.
                }
                _ => {
                    // "alpha" or default: muted channels last, then alphabetical.
                    resolved_items.sort_by(|a, b| {
                        a.is_muted
                            .cmp(&b.is_muted)
                            .then_with(|| {
                                a.display_name
                                    .to_lowercase()
                                    .cmp(&b.display_name.to_lowercase())
                            })
                            .then_with(|| a.display_name.cmp(&b.display_name))
                    });
                }
            }

            // Apply search query and unread-only filter.
            if !query.is_empty() || effective_unread_only {
                resolved_items.retain(|item| {
                    if effective_unread_only && !item.is_unread {
                        return false;
                    }
                    if !query.is_empty() {
                        let matches_display = item.display_name.to_lowercase().contains(&query);
                        let matches_name = item.channel.name.to_lowercase().contains(&query);
                        if !matches_display && !matches_name {
                            return false;
                        }
                    }
                    true
                });
            }

            SidebarSection {
                category_id: category.id.clone(),
                category_type: category.category_type.clone(),
                title: default_section_title(&category),
                collapsed: category.collapsed,
                muted: category.muted,
                items: resolved_items,
            }
        })
        .collect();

    if group_unread_channels {
        let mut unread_items: Vec<SidebarChannelItem> = Vec::new();
        let mut seen_unread_ids: HashSet<String> = HashSet::new();

        for section in &mut sections {
            let mut kept = Vec::with_capacity(section.items.len());
            for item in section.items.drain(..) {
                if item.is_unread {
                    if seen_unread_ids.insert(item.channel.id.clone()) {
                        unread_items.push(item);
                    }
                } else {
                    kept.push(item);
                }
            }
            section.items = kept;
        }

        if !unread_items.is_empty() {
            unread_items.sort_by(|a, b| {
                b.has_urgent
                    .cmp(&a.has_urgent)
                    .then_with(|| (b.mentions > 0).cmp(&(a.mentions > 0)))
                    .then_with(|| {
                        channel_activity_timestamp(&b.channel, crt_enabled)
                            .cmp(&channel_activity_timestamp(&a.channel, crt_enabled))
                    })
                    .then_with(|| {
                        a.display_name
                            .to_lowercase()
                            .cmp(&b.display_name.to_lowercase())
                    })
                    .then_with(|| a.display_name.cmp(&b.display_name))
            });

            sections.insert(
                0,
                SidebarSection {
                    category_id: "unreads".to_string(),
                    category_type: UNREADS_CATEGORY_TYPE.to_string(),
                    title: "Unreads".to_string(),
                    collapsed: false,
                    muted: false,
                    items: unread_items,
                },
            );
        }
    }

    sections
}

#[derive(Debug, Clone)]
pub struct FetchedImage {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
}

fn fetch_authenticated_image(
    session: &LoginSuccess,
    token: &str,
    url: &str,
    label: &str,
) -> Result<FetchedImage, String> {
    let agent = build_agent();
    let response = agent
        .get(url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Origin", &session.server_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .call()
        .map_err(|err| format!("Network error: {err}"))?;

    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Failed to load {label} (HTTP {status})"));
    }

    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or(s).trim().to_ascii_lowercase());

    let bytes = response
        .into_body()
        .read_to_vec()
        .map_err(|err| format!("Failed to read {label} bytes: {err}"))?;

    if bytes.is_empty() {
        return Err(format!("Empty {label} response"));
    }

    Ok(FetchedImage {
        bytes,
        content_type,
    })
}

pub fn fetch_user_avatar(session: &LoginSuccess, user_id: &str) -> Result<FetchedImage, String> {
    let trimmed_id = user_id.trim();
    if trimmed_id.is_empty() {
        return Err("User ID is required".to_string());
    }
    let token = require_token(session)?;
    let encoded_id = percent_encode_path_segment(trimmed_id);
    let url = format!("{}/api/v4/users/{encoded_id}/image", session.server_url);
    fetch_authenticated_image(session, &token, &url, "avatar")
}

pub fn file_preview_candidate_urls(
    server_url: &str,
    file_id: &str,
    has_preview_image: bool,
) -> Vec<String> {
    let encoded_id = percent_encode_path_segment(file_id.trim());
    let base = format!("{server_url}/api/v4/files/{encoded_id}");
    if has_preview_image {
        vec![format!("{base}/preview"), base]
    } else {
        vec![base]
    }
}

pub fn fetch_file_preview(
    session: &LoginSuccess,
    file_id: &str,
    has_preview_image: bool,
) -> Result<FetchedImage, String> {
    let trimmed_id = file_id.trim();
    if trimmed_id.is_empty() {
        return Err("File ID is required".to_string());
    }
    let token = require_token(session)?;
    let urls = file_preview_candidate_urls(&session.server_url, trimmed_id, has_preview_image);
    let mut last_err = String::from("Failed to load file preview");
    for url in urls {
        match fetch_authenticated_image(session, &token, &url, "file preview") {
            Ok(img) => return Ok(img),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_user(id: &str, username: &str, first: &str, last: &str) -> MattermostUser {
        MattermostUser {
            id: id.into(),
            username: username.into(),
            email: format!("{username}@example.com"),
            first_name: first.into(),
            last_name: last.into(),
            ..Default::default()
        }
    }

    fn sample_channel(id: &str, ch_type: &str, name: &str, display_name: &str) -> Channel {
        Channel {
            id: id.into(),
            team_id: if ch_type == "D" || ch_type == "G" {
                String::new()
            } else {
                "team1".into()
            },
            channel_type: ch_type.into(),
            display_name: display_name.into(),
            name: name.into(),
            total_msg_count: 10,
            total_msg_count_root: 5,
            ..Default::default()
        }
    }

    fn base_sidebar_data(current_user: &MattermostUser) -> TeamSidebarData {
        let alice = sample_user("u_alice", "alice", "Alice", "Smith");
        let bob = sample_user("u_bob", "bob", "Bob", "Jones");

        let ch_town = sample_channel("c_town", "O", "town-square", "Town Square");
        let ch_priv = sample_channel("c_priv", "P", "secret-ops", "Secret Ops");
        let ch_fav = sample_channel("c_fav", "O", "announcements", "Announcements");
        let mut ch_dm_alice = sample_channel("c_dm_alice", "D", "u_alice__u_me", "");
        ch_dm_alice.last_post_at = 2000;
        let mut ch_dm_self = sample_channel("c_dm_self", "D", "u_me__u_me", "");
        ch_dm_self.last_post_at = 1000;
        let mut ch_gm = sample_channel("c_gm", "G", "gm_hash", "alice, bob, me");
        ch_gm.last_post_at = 3000;

        let mut members_by_channel = HashMap::new();
        members_by_channel.insert(
            "c_town".to_string(),
            ChannelMember {
                channel_id: "c_town".into(),
                msg_count: 8,
                mention_count: 2,
                ..Default::default()
            },
        );
        members_by_channel.insert(
            "c_priv".to_string(),
            ChannelMember {
                channel_id: "c_priv".into(),
                msg_count: 10,
                mention_count: 0,
                ..Default::default()
            },
        );
        members_by_channel.insert(
            "c_fav".to_string(),
            ChannelMember {
                channel_id: "c_fav".into(),
                msg_count: 10,
                mention_count: 0,
                ..Default::default()
            },
        );

        let mut users_by_id = HashMap::new();
        users_by_id.insert(current_user.id.clone(), current_user.clone());
        users_by_id.insert(alice.id.clone(), alice);
        users_by_id.insert(bob.id.clone(), bob);

        let mut statuses_by_user_id = HashMap::new();
        statuses_by_user_id.insert("u_alice".to_string(), "online".to_string());
        statuses_by_user_id.insert("u_me".to_string(), "away".to_string());

        let categories = OrderedSidebarCategories {
            order: vec!["cat_fav".into(), "cat_chan".into(), "cat_dm".into()],
            categories: vec![
                SidebarCategory {
                    id: "cat_dm".into(),
                    team_id: "team1".into(),
                    sorting: "recent".into(),
                    category_type: "direct_messages".into(),
                    display_name: "Direct Messages".into(),
                    channel_ids: vec!["c_dm_alice".into(), "c_dm_self".into(), "c_gm".into()],
                    ..Default::default()
                },
                SidebarCategory {
                    id: "cat_fav".into(),
                    team_id: "team1".into(),
                    sorting: "alpha".into(),
                    category_type: "favorites".into(),
                    display_name: "Favorites".into(),
                    channel_ids: vec!["c_fav".into()],
                    ..Default::default()
                },
                SidebarCategory {
                    id: "cat_chan".into(),
                    team_id: "team1".into(),
                    sorting: "alpha".into(),
                    category_type: "channels".into(),
                    display_name: "Channels".into(),
                    channel_ids: vec!["c_town".into(), "c_priv".into()],
                    ..Default::default()
                },
            ],
        };

        TeamSidebarData {
            team_id: "team1".into(),
            channels: vec![ch_town, ch_priv, ch_fav, ch_dm_alice, ch_dm_self, ch_gm],
            members_by_channel,
            categories,
            users_by_id,
            statuses_by_user_id,
            preferences: Vec::new(),
        }
    }

    #[test]
    fn display_name_prefers_full_name_then_nickname_then_username() {
        let mut user = MattermostUser {
            id: "u1".into(),
            username: "jdoe".into(),
            email: "jdoe@example.com".into(),
            first_name: "John".into(),
            last_name: "Doe".into(),
            nickname: "Johnny".into(),
            ..Default::default()
        };
        assert_eq!(user.display_name(), "John Doe");

        user.first_name.clear();
        user.last_name.clear();
        assert_eq!(user.display_name(), "Johnny");

        user.nickname.clear();
        assert_eq!(user.display_name(), "jdoe");
    }

    #[test]
    fn login_validates_required_fields() {
        assert_eq!(
            login("", "user", "pass").unwrap_err(),
            "Server URL is required."
        );
        assert_eq!(
            login("https://mm.indianic.com", "  ", "pass").unwrap_err(),
            "Email or username is required."
        );
        assert_eq!(
            login("https://mm.indianic.com", "user", "").unwrap_err(),
            "Password is required."
        );
    }

    #[test]
    fn get_user_id_from_channel_name_handles_both_orders_and_self_dm() {
        assert_eq!(
            get_user_id_from_channel_name("u_me", "u_me__u_other").as_deref(),
            Some("u_other")
        );
        assert_eq!(
            get_user_id_from_channel_name("u_me", "u_other__u_me").as_deref(),
            Some("u_other")
        );
        assert_eq!(
            get_user_id_from_channel_name("u_me", "u_me__u_me").as_deref(),
            Some("u_me")
        );
        assert_eq!(get_user_id_from_channel_name("u_me", "town-square"), None);
    }

    #[test]
    fn build_sidebar_sections_orders_categories_and_resolves_channel_kinds() {
        let me = sample_user("u_me", "me", "Me", "User");
        let data = base_sidebar_data(&me);

        let sections = build_sidebar_sections(&data, &me, None, "", false);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].category_type, "favorites");
        assert_eq!(sections[1].category_type, "channels");
        assert_eq!(sections[2].category_type, "direct_messages");

        // Favorites
        assert_eq!(sections[0].items.len(), 1);
        assert_eq!(sections[0].items[0].display_name, "Announcements");
        assert!(sections[0].items[0].is_favorite);

        // Channels (sorted alphabetically: Secret Ops, Town Square)
        assert_eq!(sections[1].items.len(), 2);
        assert_eq!(sections[1].items[0].display_name, "Secret Ops");
        assert_eq!(sections[1].items[0].kind, SidebarChannelKind::Private);
        assert_eq!(sections[1].items[1].display_name, "Town Square");
        assert_eq!(sections[1].items[1].kind, SidebarChannelKind::Public);
        assert!(sections[1].items[1].is_unread);
        assert_eq!(sections[1].items[1].mentions, 2);

        // Direct Messages (sorted by recency: GM 3000, Alice 2000, Self 1000)
        assert_eq!(sections[2].items.len(), 3);
        assert_eq!(sections[2].items[0].display_name, "Alice Smith, Bob Jones");
        assert_eq!(
            sections[2].items[0].kind,
            SidebarChannelKind::Group { member_count: 3 }
        );
        assert_eq!(sections[2].items[1].display_name, "Alice Smith");
        assert!(matches!(
            sections[2].items[1].kind,
            SidebarChannelKind::Direct {
                ref status,
                is_self: false,
                ..
            } if status == "online"
        ));
        assert_eq!(sections[2].items[2].display_name, "Me User (you)");
        assert!(matches!(
            sections[2].items[2].kind,
            SidebarChannelKind::Direct { is_self: true, .. }
        ));
    }

    #[test]
    fn build_sidebar_sections_always_includes_favorites_even_when_omitted_by_server() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&me);
        data.categories.order = vec!["cat_chan".into(), "cat_dm".into()];
        data.categories
            .categories
            .retain(|c| c.category_type != "favorites");

        let sections = build_sidebar_sections(&data, &me, None, "", false);
        assert_eq!(sections[0].category_type, "favorites");
        assert!(sections[0].items.is_empty());
        assert_eq!(sections[1].category_type, "channels");
        assert_eq!(sections[2].category_type, "direct_messages");
    }

    #[test]
    fn build_sidebar_sections_filters_closed_dms_unless_unread_or_selected() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&me);
        data.preferences.push(Preference {
            user_id: "u_me".into(),
            category: "direct_channel_show".into(),
            name: "u_alice".into(),
            value: "false".into(),
        });
        data.preferences.push(Preference {
            user_id: "u_me".into(),
            category: "direct_channel_show".into(),
            name: "u_me".into(),
            value: "true".into(),
        });

        // Closed DM (u_alice) is hidden when neither selected nor unread
        let sections = build_sidebar_sections(&data, &me, None, "", false);
        let dm_names: Vec<&str> = sections[2]
            .items
            .iter()
            .map(|i| i.display_name.as_str())
            .collect();
        assert!(!dm_names.contains(&"Alice Smith"));
        assert!(dm_names.contains(&"Me User (you)"));

        // Closed DM reappears when selected
        let sections_selected = build_sidebar_sections(&data, &me, Some("c_dm_alice"), "", false);
        let dm_names_sel: Vec<&str> = sections_selected[2]
            .items
            .iter()
            .map(|i| i.display_name.as_str())
            .collect();
        assert!(dm_names_sel.contains(&"Alice Smith"));
    }

    #[test]
    fn build_sidebar_sections_applies_search_and_unread_filters_and_muted_sorting() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&me);
        // Mute c_priv ("Secret Ops"): in alpha sort, muted channels sort after non-muted
        data.members_by_channel.insert(
            "c_priv".to_string(),
            ChannelMember {
                channel_id: "c_priv".into(),
                msg_count: 5, // would be unread if not muted
                mention_count: 0,
                notify_props: ChannelNotifyProps {
                    mark_unread: "mention".into(),
                    ..ChannelNotifyProps::default()
                },
                ..Default::default()
            },
        );

        let sections = build_sidebar_sections(&data, &me, None, "", false);
        assert_eq!(sections[1].items[0].display_name, "Town Square");
        assert_eq!(sections[1].items[1].display_name, "Secret Ops");
        assert!(sections[1].items[1].is_muted);
        assert!(!sections[1].items[1].is_unread);

        let unread_sections = build_sidebar_sections(&data, &me, None, "", true);
        assert_eq!(unread_sections[1].items.len(), 1);
        assert_eq!(unread_sections[1].items[0].display_name, "Town Square");

        let searched_sections = build_sidebar_sections(&data, &me, None, "alice", false);
        assert!(searched_sections[0].items.is_empty());
        assert!(searched_sections[1].items.is_empty());
        assert_eq!(searched_sections[2].items.len(), 2); // GM + Alice DM
    }

    #[test]
    fn build_sidebar_sections_places_orphan_channels_into_default_sections() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&me);
        data.channels
            .push(sample_channel("c_orphan", "O", "off-topic", "Off-Topic"));

        let sections = build_sidebar_sections(&data, &me, None, "", false);
        assert!(
            sections[1]
                .items
                .iter()
                .any(|item| item.channel.id == "c_orphan" && item.display_name == "Off-Topic")
        );
    }

    #[test]
    fn post_list_deserializes_go_null_fields_safely() {
        let raw = r#"{
            "order": ["p1"],
            "posts": {
                "p1": {
                    "id": "p1",
                    "create_at": 1700000000000,
                    "user_id": "u1",
                    "channel_id": "c1",
                    "message": "Hello world",
                    "type": "",
                    "props": null,
                    "file_ids": null,
                    "participants": null,
                    "metadata": {
                        "files": null,
                        "reactions": null,
                        "embeds": null
                    }
                }
            },
            "next_post_id": "",
            "prev_post_id": "p0",
            "has_next": false
        }"#;

        let list: PostList = serde_json::from_str(raw).expect("PostList should deserialize");
        assert_eq!(list.order, vec!["p1"]);
        assert_eq!(list.prev_post_id, "p0");
        let post = &list.posts["p1"];
        assert!(post.file_ids.is_empty());
        assert!(post.participants.is_empty());
        assert!(post.metadata.as_ref().unwrap().files.is_empty());
        assert!(post.metadata.as_ref().unwrap().reactions.is_empty());
    }

    #[test]
    fn post_helpers_detect_system_webhook_override_and_attachments() {
        let mut sys = Post::default();
        sys.post_type = "system_join_channel".into();
        assert!(sys.is_system());

        let mut hook = Post::default();
        hook.props = serde_json::json!({
            "from_webhook": "true",
            "override_username": "GitHub Bot",
            "attachments": [
                {
                    "color": "#36a64f",
                    "title": "PR #42 merged",
                    "text": "Fix chat timeline",
                    "fields": [
                        { "title": "Repo", "value": "matter_most", "short": true }
                    ]
                }
            ]
        });
        assert!(!hook.is_system());
        assert!(hook.is_from_webhook());
        assert_eq!(hook.override_username(), Some("GitHub Bot"));
        let atts = hook.attachments();
        assert_eq!(atts.len(), 1);
        assert_eq!(atts[0].title, "PR #42 merged");
        assert_eq!(atts[0].fields.len(), 1);
    }

    #[test]
    fn use_military_time_parses_display_preference() {
        let prefs = vec![Preference {
            user_id: "u1".into(),
            category: "display_settings".into(),
            name: "use_military_time".into(),
            value: "true".into(),
        }];
        assert!(use_military_time(&prefs));
        assert!(!use_military_time(&[]));
    }

    #[test]
    fn create_post_request_serializes_priority_files_and_root_id() {
        let req = CreatePostRequest {
            channel_id: "ch1".into(),
            message: "Server alert".into(),
            root_id: Some("root1".into()),
            file_ids: vec!["f1".into(), "f2".into()],
            metadata: Some(CreatePostMetadata {
                priority: Some(PostPriorityMetadata {
                    priority: "urgent".into(),
                    requested_ack: true,
                    persistent_notifications: true,
                }),
            }),
        };
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["channel_id"], "ch1");
        assert_eq!(json["root_id"], "root1");
        assert_eq!(json["file_ids"], serde_json::json!(["f1", "f2"]));
        assert_eq!(json["metadata"]["priority"]["priority"], "urgent");
        assert_eq!(json["metadata"]["priority"]["requested_ack"], true);
        assert_eq!(
            json["metadata"]["priority"]["persistent_notifications"],
            true
        );
    }

    #[test]
    fn file_upload_response_and_custom_emoji_deserialize() {
        let upload_raw = r#"{
            "file_infos": [{
                "id": "file123",
                "name": "report.pdf",
                "extension": "pdf",
                "size": 2048,
                "mime_type": "application/pdf"
            }]
        }"#;
        let parsed: FileUploadResponse = serde_json::from_str(upload_raw).unwrap();
        assert_eq!(parsed.file_infos.len(), 1);
        assert_eq!(parsed.file_infos[0].id, "file123");
        assert_eq!(parsed.file_infos[0].name, "report.pdf");

        let emoji_raw = r#"[{"id":"e1","name":"shipit"}]"#;
        let emojis: Vec<CustomEmoji> = serde_json::from_str(emoji_raw).unwrap();
        assert_eq!(emojis[0].name, "shipit");
    }

    #[test]
    fn build_multipart_file_body_contains_channel_and_file_parts() {
        let body = build_multipart_file_body("bound1", "ch1", "hello\"world.txt", b"abc");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("--bound1\r\n"));
        assert!(text.contains("name=\"channel_id\"\r\n\r\nch1\r\n"));
        assert!(text.contains("filename=\"hello_world.txt\""));
        assert!(text.contains("abc\r\n--bound1--\r\n"));
    }

    #[test]
    fn saved_post_preferences_and_permalink_helpers() {
        let prefs = vec![Preference {
            user_id: "u1".into(),
            category: "flagged_post".into(),
            name: "p1".into(),
            value: "true".into(),
        }];
        assert!(is_post_saved(&prefs, "p1"));
        assert!(!is_post_saved(&prefs, "p2"));

        assert_eq!(
            post_permalink("https://mm.example.com/", "eng", "post123"),
            "https://mm.example.com/eng/pl/post123"
        );
        assert_eq!(
            post_permalink("https://mm.example.com", "", "post123"),
            "https://mm.example.com/_redirect/pl/post123"
        );
        assert_eq!(percent_encode_path_segment("+1"), "%2B1");
    }

    #[test]
    fn channel_unread_at_deserializes() {
        let raw = r#"{
            "team_id": "t1",
            "channel_id": "c1",
            "msg_count": 4,
            "mention_count": 1,
            "msg_count_root": 2,
            "mention_count_root": 1,
            "last_viewed_at": 1700000000000
        }"#;
        let parsed: ChannelUnreadAt = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.channel_id, "c1");
        assert_eq!(parsed.msg_count, 4);
        assert_eq!(parsed.last_viewed_at, 1700000000000);
    }

    #[test]
    fn post_search_request_serializes_and_search_results_deserialize_matches() {
        let req = PostSearchRequest {
            terms: "from:alice in:town-square after:2026-01-01 \"deploy fix\"".to_string(),
            is_or_search: false,
            time_zone_offset: 19800,
            include_deleted_channels: true,
            page: 0,
            per_page: 25,
        };
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(
            json["terms"],
            "from:alice in:town-square after:2026-01-01 \"deploy fix\""
        );
        assert_eq!(json["is_or_search"], false);
        assert_eq!(json["time_zone_offset"], 19800);
        assert_eq!(json["include_deleted_channels"], true);
        assert_eq!(json["page"], 0);
        assert_eq!(json["per_page"], 25);

        let raw_response = r#"{
            "order": ["p2", "p1"],
            "posts": {
                "p1": {"id": "p1", "channel_id": "c1", "user_id": "u1", "message": "deploy fix"},
                "p2": {"id": "p2", "channel_id": "c1", "user_id": "u2", "message": "another deploy"}
            },
            "matches": {
                "p1": ["deploy", "fix"],
                "p2": ["deploy"]
            }
        }"#;
        let parsed: PostList = serde_json::from_str(raw_response).unwrap();
        assert_eq!(parsed.order, vec!["p2", "p1"]);
        assert_eq!(parsed.matches.get("p1").unwrap(), &vec!["deploy", "fix"]);

        let null_matches = r#"{"order": [], "posts": {}, "matches": null}"#;
        let parsed_null: PostList = serde_json::from_str(null_matches).unwrap();
        assert!(parsed_null.matches.is_empty());
    }

    #[test]
    fn post_list_deserializes_null_priority_embed_user_and_list_fields() {
        let raw = r#"{
            "order": ["p1", null],
            "posts": {
                "p1": {
                    "id": "p1",
                    "create_at": null,
                    "user_id": null,
                    "channel_id": "c1",
                    "root_id": null,
                    "message": null,
                    "type": null,
                    "participants": [
                        null,
                        {
                            "id": "u1",
                            "username": null,
                            "email": null,
                            "first_name": null,
                            "last_name": null
                        }
                    ],
                    "metadata": {
                        "files": [
                            {
                                "id": "f1",
                                "name": null,
                                "extension": null,
                                "size": null,
                                "mime_type": null,
                                "width": null,
                                "height": null
                            }
                        ],
                        "reactions": [
                            {
                                "user_id": "u1",
                                "post_id": "p1",
                                "emoji_name": "+1",
                                "create_at": null
                            }
                        ],
                        "embeds": [
                            {
                                "type": "message_attachment",
                                "url": null
                            }
                        ],
                        "priority": {
                            "priority": null,
                            "requested_ack": null,
                            "persistent_notifications": true
                        }
                    }
                }
            },
            "next_post_id": null,
            "prev_post_id": null,
            "has_next": null
        }"#;

        let list: PostList = serde_json::from_str(raw).expect("PostList with nulls should parse");
        assert_eq!(list.order, vec!["p1"]);
        assert_eq!(list.next_post_id, "");
        assert_eq!(list.prev_post_id, "");
        assert!(!list.has_next);

        let post = &list.posts["p1"];
        assert_eq!(post.participants.len(), 1);
        assert_eq!(post.participants[0].id, "u1");
        let meta = post.metadata.as_ref().unwrap();
        assert_eq!(meta.files.len(), 1);
        assert_eq!(meta.embeds.len(), 1);
        let priority = meta.priority.as_ref().unwrap();
        assert_eq!(priority.priority, "");
        assert!(!priority.requested_ack);
        assert!(priority.persistent_notifications);
    }

    #[test]
    fn fetch_user_avatar_rejects_empty_user_id() {
        let session = LoginSuccess {
            user: sample_user("u1", "alice", "Alice", "Smith"),
            token: Some("tok".to_string()),
            server_url: "https://mm.example.com".to_string(),
        };
        let err = fetch_user_avatar(&session, "   ").unwrap_err();
        assert_eq!(err, "User ID is required");
    }

    #[test]
    fn file_info_has_preview_image_deserializes_bool_null_and_missing() {
        let with_preview: FileInfo = serde_json::from_str(
            r#"{
                "id": "f1",
                "name": "photo.png",
                "extension": "png",
                "size": 1024,
                "mime_type": "image/png",
                "width": 800,
                "height": 600,
                "has_preview_image": true
            }"#,
        )
        .unwrap();
        assert!(with_preview.has_preview_image);

        let without_preview: FileInfo = serde_json::from_str(
            r#"{
                "id": "f2",
                "has_preview_image": false
            }"#,
        )
        .unwrap();
        assert!(!without_preview.has_preview_image);

        let null_preview: FileInfo = serde_json::from_str(
            r#"{
                "id": "f3",
                "has_preview_image": null
            }"#,
        )
        .unwrap();
        assert!(!null_preview.has_preview_image);

        let missing_preview: FileInfo = serde_json::from_str(r#"{"id": "f4"}"#).unwrap();
        assert!(!missing_preview.has_preview_image);
    }

    #[test]
    fn fetch_file_preview_rejects_empty_file_id() {
        let session = LoginSuccess {
            user: sample_user("u1", "alice", "Alice", "Smith"),
            token: Some("tok".to_string()),
            server_url: "https://mm.example.com".to_string(),
        };
        let err = fetch_file_preview(&session, "   ", true).unwrap_err();
        assert_eq!(err, "File ID is required");
    }

    #[test]
    fn file_preview_urls_prefer_preview_when_available_and_fall_back_to_raw_file() {
        assert_eq!(
            file_preview_candidate_urls("https://mm.example.com", "file123", true),
            vec![
                "https://mm.example.com/api/v4/files/file123/preview".to_string(),
                "https://mm.example.com/api/v4/files/file123".to_string(),
            ]
        );
        assert_eq!(
            file_preview_candidate_urls("https://mm.example.com", "file123", false),
            vec!["https://mm.example.com/api/v4/files/file123".to_string()]
        );
    }

    #[test]
    fn is_image_file_checks_image_mime_type_case_insensitively() {
        let png = FileInfo {
            mime_type: "image/png".to_string(),
            ..Default::default()
        };
        let upper = FileInfo {
            mime_type: "IMAGE/JPEG".to_string(),
            ..Default::default()
        };
        let pdf = FileInfo {
            mime_type: "application/pdf".to_string(),
            ..Default::default()
        };
        assert!(is_image_file(&png));
        assert!(is_image_file(&upper));
        assert!(!is_image_file(&pdf));
    }

    #[test]
    fn server_client_config_enable_emoji_picker_deserializes() {
        let raw = r#"{"EnableEmojiPicker": "false"}"#;
        let config: ServerClientConfig =
            serde_json::from_str(raw).expect("ServerClientConfig should deserialize");
        assert_eq!(config.enable_emoji_picker, "false");

        let raw_null = r#"{"EnableEmojiPicker": null}"#;
        let parsed_null: ServerClientConfig = serde_json::from_str(raw_null).unwrap();
        assert_eq!(parsed_null.enable_emoji_picker, "");
    }

    #[test]
    fn server_client_config_experimental_group_unread_channels_deserializes() {
        let on: ServerClientConfig =
            serde_json::from_str(r#"{"ExperimentalGroupUnreadChannels": "default_on"}"#).unwrap();
        assert_eq!(on.experimental_group_unread_channels, "default_on");

        let off: ServerClientConfig =
            serde_json::from_str(r#"{"ExperimentalGroupUnreadChannels": "default_off"}"#).unwrap();
        assert_eq!(off.experimental_group_unread_channels, "default_off");

        let null_val: ServerClientConfig =
            serde_json::from_str(r#"{"ExperimentalGroupUnreadChannels": null}"#).unwrap();
        assert_eq!(null_val.experimental_group_unread_channels, "");

        let missing: ServerClientConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.experimental_group_unread_channels, "");
    }

    #[test]
    fn server_client_config_enable_user_deactivation_and_user_auth_service_deserialize() {
        let config_true: ServerClientConfig =
            serde_json::from_str(r#"{"EnableUserDeactivation": "true"}"#).unwrap();
        assert_eq!(config_true.enable_user_deactivation, "true");

        let config_false: ServerClientConfig =
            serde_json::from_str(r#"{"EnableUserDeactivation": "false"}"#).unwrap();
        assert_eq!(config_false.enable_user_deactivation, "false");

        let config_null: ServerClientConfig =
            serde_json::from_str(r#"{"EnableUserDeactivation": null}"#).unwrap();
        assert_eq!(config_null.enable_user_deactivation, "");

        let config_missing: ServerClientConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config_missing.enable_user_deactivation, "");

        let user_saml: MattermostUser =
            serde_json::from_str(r#"{"id": "u1", "auth_service": "saml"}"#).unwrap();
        assert_eq!(user_saml.auth_service, "saml");

        let user_email: MattermostUser =
            serde_json::from_str(r#"{"id": "u1", "auth_service": ""}"#).unwrap();
        assert_eq!(user_email.auth_service, "");

        let user_null: MattermostUser =
            serde_json::from_str(r#"{"id": "u1", "auth_service": null}"#).unwrap();
        assert_eq!(user_null.auth_service, "");

        let user_missing: MattermostUser = serde_json::from_str(r#"{"id": "u1"}"#).unwrap();
        assert_eq!(user_missing.auth_service, "");
    }

    #[test]
    fn deactivate_account_sequence_contract_and_endpoint_validation() {
        let req = UpdateUserActiveRequest { active: false };
        assert_eq!(serde_json::to_string(&req).unwrap(), r#"{"active":false}"#);

        let dummy_session = LoginSuccess {
            server_url: "https://example.com".to_string(),
            user: sample_user("u1", "alice", "Alice", "Smith"),
            token: Some("tok".to_string()),
        };
        assert!(update_user_active(&dummy_session, "   ", false).is_err());
        assert!(revoke_all_sessions_for_user(&dummy_session, "   ").is_err());

        let mut step2_called = false;
        let err = run_deactivate_account_sequence(
            || Err("permission denied".to_string()),
            || {
                step2_called = true;
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(err, "permission denied");
        assert!(
            !step2_called,
            "step 2 must not run when updateUserActive(false) fails"
        );

        let steps = std::cell::RefCell::new(Vec::new());
        run_deactivate_account_sequence(
            || {
                steps.borrow_mut().push("update_active_false");
                Ok(())
            },
            || {
                steps.borrow_mut().push("revoke_all_sessions");
                Ok(())
            },
        )
        .expect("both steps succeeding should succeed");
        assert_eq!(
            *steps.borrow(),
            vec!["update_active_false", "revoke_all_sessions"]
        );

        let mut step2_ran = false;
        run_deactivate_account_sequence(
            || Ok(()),
            || {
                step2_ran = true;
                Err("401 Invalid or expired session".to_string())
            },
        )
        .expect("step 2 failure after step 1 success must still allow local sign-out");
        assert!(step2_ran);
    }

    #[test]
    fn server_client_config_enable_join_leave_message_by_default_deserializes() {
        let on: ServerClientConfig =
            serde_json::from_str(r#"{"EnableJoinLeaveMessageByDefault": "true"}"#).unwrap();
        assert_eq!(on.enable_join_leave_message_by_default, "true");

        let off: ServerClientConfig =
            serde_json::from_str(r#"{"EnableJoinLeaveMessageByDefault": "false"}"#).unwrap();
        assert_eq!(off.enable_join_leave_message_by_default, "false");

        let null_val: ServerClientConfig =
            serde_json::from_str(r#"{"EnableJoinLeaveMessageByDefault": null}"#).unwrap();
        assert_eq!(null_val.enable_join_leave_message_by_default, "");

        let missing: ServerClientConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.enable_join_leave_message_by_default, "");
    }

    #[test]
    fn server_client_config_and_license_deserialize_strings_nulls_and_missing_fields() {
        let config_raw = r#"{
            "CollapsedThreads": "default_on",
            "TeammateNameDisplay": "nickname_full_name",
            "LockTeammateNameDisplay": "true"
        }"#;
        let config: ServerClientConfig =
            serde_json::from_str(config_raw).expect("ServerClientConfig should deserialize");
        assert_eq!(config.collapsed_threads, "default_on");
        assert_eq!(config.teammate_name_display, "nickname_full_name");
        assert_eq!(config.lock_teammate_name_display, "true");

        let config_nulls = r#"{
            "CollapsedThreads": null,
            "TeammateNameDisplay": null,
            "LockTeammateNameDisplay": null
        }"#;
        let parsed_nulls: ServerClientConfig = serde_json::from_str(config_nulls).unwrap();
        assert_eq!(parsed_nulls, ServerClientConfig::default());

        let config_empty: ServerClientConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config_empty, ServerClientConfig::default());

        let license_raw = r#"{
            "IsLicensed": "true",
            "LockTeammateNameDisplay": "true"
        }"#;
        let license: ClientLicense =
            serde_json::from_str(license_raw).expect("ClientLicense should deserialize");
        assert_eq!(license.is_licensed, "true");
        assert_eq!(license.lock_teammate_name_display, "true");

        let license_nulls: ClientLicense =
            serde_json::from_str(r#"{"IsLicensed": null, "LockTeammateNameDisplay": null}"#)
                .unwrap();
        assert_eq!(license_nulls, ClientLicense::default());

        let license_empty: ClientLicense = serde_json::from_str("{}").unwrap();
        assert_eq!(license_empty, ClientLicense::default());
    }

    #[test]
    fn build_sidebar_sections_with_display_applies_resolved_crt_and_name_format() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&me);
        // Set raw preferences opposite to what we pass via resolved Display Settings.
        data.preferences.push(Preference {
            user_id: "u_me".into(),
            category: "display_settings".into(),
            name: "name_format".into(),
            value: "full_name".into(),
        });
        if let Some(m) = data.members_by_channel.get_mut("c_town") {
            m.msg_count = 10;
            m.msg_count_root = 4;
        }
        if let Some(ch) = data.channels.iter_mut().find(|c| c.id == "c_town") {
            ch.total_msg_count = 10; // non-CRT unread: false
            ch.total_msg_count_root = 5; // CRT unread: true
        }

        let sections =
            build_sidebar_sections_with_display(&data, &me, None, "", false, true, "username");
        let town = sections[1]
            .items
            .iter()
            .find(|i| i.channel.id == "c_town")
            .unwrap();
        assert!(town.is_unread);

        let alice_dm = sections[2]
            .items
            .iter()
            .find(|i| i.channel.id == "c_dm_alice")
            .unwrap();
        assert_eq!(alice_dm.display_name, "alice");
    }

    #[test]
    fn user_timezone_and_patch_request_roundtrip_and_handle_nulls() {
        let user_raw = r#"{
            "id": "u1",
            "username": "alice",
            "timezone": {
                "useAutomaticTimezone": "false",
                "automaticTimezone": "America/New_York",
                "manualTimezone": "Asia/Tokyo"
            }
        }"#;
        let user: MattermostUser =
            serde_json::from_str(user_raw).expect("MattermostUser with timezone should parse");
        assert_eq!(user.timezone.use_automatic_timezone, "false");
        assert_eq!(user.timezone.automatic_timezone, "America/New_York");
        assert_eq!(user.timezone.manual_timezone, "Asia/Tokyo");
        assert!(!user.timezone.uses_automatic());

        let user_null_tz: MattermostUser =
            serde_json::from_str(r#"{"id": "u2", "timezone": null}"#).unwrap();
        assert_eq!(user_null_tz.timezone, UserTimezone::default());
        assert!(user_null_tz.timezone.uses_automatic());

        let user_missing_tz: MattermostUser = serde_json::from_str(r#"{"id": "u3"}"#).unwrap();
        assert_eq!(user_missing_tz.timezone, UserTimezone::default());

        let inner_nulls: UserTimezone = serde_json::from_str(
            r#"{"useAutomaticTimezone": null, "automaticTimezone": null, "manualTimezone": null}"#,
        )
        .unwrap();
        assert_eq!(inner_nulls, UserTimezone::default());
        assert!(inner_nulls.uses_automatic());

        let manual_implied = UserTimezone {
            use_automatic_timezone: String::new(),
            automatic_timezone: String::new(),
            manual_timezone: "Europe/London".to_string(),
        };
        assert!(!manual_implied.uses_automatic());

        let patch = PatchUserTimezoneRequest {
            timezone: UserTimezone {
                use_automatic_timezone: "true".to_string(),
                automatic_timezone: "Asia/Kolkata".to_string(),
                manual_timezone: "Europe/London".to_string(),
            },
        };
        let json = serde_json::to_value(&patch).unwrap();
        let obj = json.as_object().unwrap();
        assert_eq!(obj.len(), 1);
        assert_eq!(obj["timezone"]["useAutomaticTimezone"], "true");
        assert_eq!(obj["timezone"]["automaticTimezone"], "Asia/Kolkata");
        assert_eq!(obj["timezone"]["manualTimezone"], "Europe/London");
    }

    #[test]
    fn batch_user_status_deserialization_and_missing_id_deduplication() {
        let raw = r#"[
            {"user_id": "u1", "status": "online"},
            {"user_id": "u2", "status": "away"},
            {"user_id": "u3", "status": "dnd"},
            {"user_id": "u4", "status": "offline"},
            {"user_id": "u5", "status": null}
        ]"#;
        let parsed = parse_user_statuses(raw).expect("batch user statuses should parse");
        assert_eq!(parsed.len(), 5);
        assert_eq!(parsed[0].user_id, "u1");
        assert_eq!(parsed[0].status, "online");
        assert_eq!(parsed[1].status, "away");
        assert_eq!(parsed[2].status, "dnd");
        assert_eq!(parsed[3].status, "offline");
        assert_eq!(parsed[4].status, "");

        let mut known = HashMap::new();
        known.insert("u1".to_string(), "online".to_string());
        let mut in_flight = HashSet::new();
        in_flight.insert("u2".to_string());

        let missing = collect_missing_status_user_ids(
            ["u1", "u2", "", "u3", "u4", "u3", "u1"],
            &known,
            &in_flight,
        );
        assert_eq!(missing, vec!["u3".to_string(), "u4".to_string()]);
    }

    #[test]
    fn dm_limit_defaults_to_40_and_leaves_favorites_and_custom_categories_unaffected() {
        let current_user = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&current_user);
        data.channels.clear();
        data.members_by_channel.clear();
        data.categories.categories.clear();
        data.categories.order.clear();

        let mut push_dm = |idx: usize, last_post_at: Option<i64>, last_viewed_at: i64| {
            let other_id = format!("u_dm_{idx:02}");
            data.users_by_id.insert(
                other_id.clone(),
                sample_user(
                    &other_id,
                    &format!("user{idx:02}"),
                    "User",
                    &format!("{idx:02}"),
                ),
            );
            let ch_id = format!("dm_{idx:02}");
            let mut ch = sample_channel(&ch_id, "D", &format!("u_me__{other_id}"), "");
            if let Some(ts) = last_post_at {
                ch.last_post_at = ts;
            }
            data.channels.push(ch);
            data.members_by_channel.insert(
                ch_id.clone(),
                ChannelMember {
                    channel_id: ch_id.clone(),
                    user_id: "u_me".to_string(),
                    msg_count: 10,
                    msg_count_root: 5,
                    mention_count: 0,
                    mention_count_root: 0,
                    urgent_mention_count: 0,
                    last_viewed_at,
                    notify_props: ChannelNotifyProps::default(),
                },
            );
            data.preferences.push(Preference {
                user_id: "u_me".to_string(),
                category: "direct_channel_show".to_string(),
                name: other_id,
                value: "true".to_string(),
            });
            ch_id
        };

        let mut dm_ids = Vec::new();
        for idx in 0..45 {
            let ts = 1_000 + idx as i64;
            dm_ids.push(push_dm(idx, Some(ts), ts));
        }

        // Put 2 additional DMs in Favorites and 2 in a custom category.
        let mut fav_ids = Vec::new();
        let mut custom_ids = Vec::new();
        for idx in 45..=48 {
            let ch_id = push_dm(idx, None, 500);
            if idx <= 46 {
                fav_ids.push(ch_id);
            } else {
                custom_ids.push(ch_id);
            }
        }

        data.categories.categories = vec![
            SidebarCategory {
                id: "cat_fav".to_string(),
                team_id: "team1".to_string(),
                user_id: "u_me".to_string(),
                category_type: "favorites".to_string(),
                display_name: "Favorites".to_string(),
                sorting: "manual".to_string(),
                sort_order: 0,
                channel_ids: fav_ids.clone(),
                muted: false,
                collapsed: false,
            },
            SidebarCategory {
                id: "cat_custom".to_string(),
                team_id: "team1".to_string(),
                user_id: "u_me".to_string(),
                category_type: "custom".to_string(),
                display_name: "VIP DMs".to_string(),
                sorting: "manual".to_string(),
                sort_order: 10,
                channel_ids: custom_ids.clone(),
                muted: false,
                collapsed: false,
            },
            SidebarCategory {
                id: "cat_dm".to_string(),
                team_id: "team1".to_string(),
                user_id: "u_me".to_string(),
                category_type: "direct_messages".to_string(),
                display_name: "Direct Messages".to_string(),
                sorting: "recent".to_string(),
                sort_order: 20,
                channel_ids: dm_ids,
                muted: false,
                collapsed: false,
            },
        ];
        data.categories.order = vec![
            "cat_fav".to_string(),
            "cat_custom".to_string(),
            "cat_dm".to_string(),
        ];

        for invalid_pref in [None, Some(""), Some("0"), Some("not-a-number")] {
            let mut test_data = data.clone();
            if let Some(val) = invalid_pref {
                test_data.preferences.push(Preference {
                    user_id: "u_me".to_string(),
                    category: "sidebar_settings".to_string(),
                    name: "limit_visible_dms_gms".to_string(),
                    value: val.to_string(),
                });
            }
            let sections = build_sidebar_sections_with_display(
                &test_data,
                &current_user,
                None,
                "",
                false,
                false,
                "username",
            );
            let fav = sections
                .iter()
                .find(|s| s.category_id == "cat_fav")
                .unwrap();
            let custom = sections
                .iter()
                .find(|s| s.category_id == "cat_custom")
                .unwrap();
            let dms = sections.iter().find(|s| s.category_id == "cat_dm").unwrap();
            assert_eq!(fav.items.len(), 2);
            assert_eq!(custom.items.len(), 2);
            assert_eq!(
                dms.items.len(),
                40,
                "expected 40 DMs for pref {invalid_pref:?}"
            );
        }

        let mut all_data = data.clone();
        all_data.preferences.push(Preference {
            user_id: "u_me".to_string(),
            category: "sidebar_settings".to_string(),
            name: "limit_visible_dms_gms".to_string(),
            value: "10000".to_string(),
        });
        let sections_all = build_sidebar_sections_with_display(
            &all_data,
            &current_user,
            None,
            "",
            false,
            false,
            "username",
        );
        let dms_all = sections_all
            .iter()
            .find(|s| s.category_id == "cat_dm")
            .unwrap();
        assert_eq!(dms_all.items.len(), 45);
    }

    #[test]
    fn unreads_category_extracts_deduplicates_respects_muted_and_omits_when_empty() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&me);

        // Add a muted channel with a mention (should appear in UNREADS)
        // and a muted channel without mentions (should stay in home category).
        let mut c_muted_mention =
            sample_channel("c_muted_mention", "O", "muted-mention", "Muted Mention");
        c_muted_mention.total_msg_count = 10;
        let mut c_muted_plain = sample_channel("c_muted_plain", "O", "muted-plain", "Muted Plain");
        c_muted_plain.total_msg_count = 10;
        data.channels.push(c_muted_mention);
        data.channels.push(c_muted_plain);

        // Add a custom category containing c_town (unread) to verify zero duplicates.
        data.categories.categories.push(SidebarCategory {
            id: "cat_custom".to_string(),
            user_id: "u_me".to_string(),
            team_id: "team1".to_string(),
            sort_order: 15,
            sorting: "alpha".to_string(),
            category_type: "custom".to_string(),
            display_name: "Custom".to_string(),
            muted: false,
            collapsed: false,
            channel_ids: vec!["c_town".to_string()],
        });
        data.categories.order.push("cat_custom".to_string());
        if let Some(cat_ch) = data
            .categories
            .categories
            .iter_mut()
            .find(|c| c.category_type == "channels")
        {
            cat_ch.channel_ids.push("c_muted_mention".to_string());
            cat_ch.channel_ids.push("c_muted_plain".to_string());
        }

        // Make c_fav, c_priv, c_dm_alice, c_gm unread; c_town read.
        data.members_by_channel.insert(
            "c_fav".to_string(),
            ChannelMember {
                channel_id: "c_fav".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 8,
                msg_count_root: 5,
                mention_count: 0,
                mention_count_root: 0,
                urgent_mention_count: 0,
                last_viewed_at: 100,
                notify_props: ChannelNotifyProps::default(),
            },
        );
        data.members_by_channel.insert(
            "c_dm_alice".to_string(),
            ChannelMember {
                channel_id: "c_dm_alice".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 9,
                msg_count_root: 5,
                mention_count: 1,
                mention_count_root: 0,
                urgent_mention_count: 0,
                last_viewed_at: 100,
                notify_props: ChannelNotifyProps::default(),
            },
        );
        data.members_by_channel.insert(
            "c_gm".to_string(),
            ChannelMember {
                channel_id: "c_gm".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 9,
                msg_count_root: 5,
                mention_count: 0,
                mention_count_root: 0,
                urgent_mention_count: 0,
                last_viewed_at: 100,
                notify_props: ChannelNotifyProps::default(),
            },
        );
        data.members_by_channel.insert(
            "c_muted_mention".to_string(),
            ChannelMember {
                channel_id: "c_muted_mention".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 5,
                msg_count_root: 5,
                mention_count: 1,
                mention_count_root: 0,
                urgent_mention_count: 0,
                last_viewed_at: 100,
                notify_props: ChannelNotifyProps {
                    mark_unread: "mention".to_string(),
                    ..ChannelNotifyProps::default()
                },
            },
        );
        data.members_by_channel.insert(
            "c_muted_plain".to_string(),
            ChannelMember {
                channel_id: "c_muted_plain".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 5,
                msg_count_root: 5,
                mention_count: 0,
                mention_count_root: 0,
                urgent_mention_count: 0,
                last_viewed_at: 100,
                notify_props: ChannelNotifyProps {
                    mark_unread: "mention".to_string(),
                    ..ChannelNotifyProps::default()
                },
            },
        );

        let sections = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "",
                unread_only: false,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert_eq!(sections[0].category_type, UNREADS_CATEGORY_TYPE);
        assert_eq!(sections[0].title, "Unreads");
        assert!(!sections[0].collapsed);

        let unread_ids: HashSet<&str> = sections[0]
            .items
            .iter()
            .map(|i| i.channel.id.as_str())
            .collect();
        assert_eq!(
            unread_ids,
            HashSet::from(["c_fav", "c_town", "c_dm_alice", "c_gm", "c_muted_mention"])
        );
        assert_eq!(sections[0].items.len(), 5, "no duplicates in UNREADS");

        // Home categories must not contain any of the unread channels.
        for home in &sections[1..] {
            for item in &home.items {
                assert!(
                    !unread_ids.contains(item.channel.id.as_str()),
                    "unread channel {} leaked into home category {}",
                    item.channel.id,
                    home.category_id
                );
            }
        }
        // Muted plain channel stays in its home category.
        let channels_sec = sections
            .iter()
            .find(|s| s.category_type == "channels")
            .unwrap();
        assert!(
            channels_sec
                .items
                .iter()
                .any(|i| i.channel.id == "c_muted_plain")
        );

        // When all channels are read, UNREADS is omitted completely.
        for member in data.members_by_channel.values_mut() {
            member.msg_count = 10;
            member.msg_count_root = 5;
            member.mention_count = 0;
            member.mention_count_root = 0;
            member.urgent_mention_count = 0;
        }
        let empty_unreads_sections = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "",
                unread_only: false,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert!(
            empty_unreads_sections
                .iter()
                .all(|s| s.category_type != UNREADS_CATEGORY_TYPE)
        );
    }

    #[test]
    fn unreads_category_sorts_urgent_then_mentions_then_recency_respecting_crt() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&me);

        // Configure 4 unread channels:
        // - c_fav: urgent mention, older post (last_post_at = 100)
        // - c_town: regular mention, older post (last_post_at = 200)
        // - c_priv: plain unread, newer root post (last_post_at = 300, last_root_post_at = 900)
        // - c_gm: plain unread, newer non-root post (last_post_at = 500, last_root_post_at = 400)
        for ch in &mut data.channels {
            match ch.id.as_str() {
                "c_fav" => {
                    ch.last_post_at = 100;
                    ch.last_root_post_at = 100;
                }
                "c_town" => {
                    ch.last_post_at = 200;
                    ch.last_root_post_at = 200;
                }
                "c_priv" => {
                    ch.last_post_at = 300;
                    ch.last_root_post_at = 900;
                }
                "c_gm" => {
                    ch.last_post_at = 500;
                    ch.last_root_post_at = 400;
                }
                _ => {}
            }
        }
        data.members_by_channel.insert(
            "c_fav".to_string(),
            ChannelMember {
                channel_id: "c_fav".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 8,
                msg_count_root: 4,
                mention_count: 1,
                mention_count_root: 1,
                urgent_mention_count: 1,
                last_viewed_at: 50,
                notify_props: ChannelNotifyProps::default(),
            },
        );
        data.members_by_channel.insert(
            "c_town".to_string(),
            ChannelMember {
                channel_id: "c_town".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 8,
                msg_count_root: 4,
                mention_count: 2,
                mention_count_root: 2,
                urgent_mention_count: 0,
                last_viewed_at: 50,
                notify_props: ChannelNotifyProps::default(),
            },
        );
        data.members_by_channel.insert(
            "c_priv".to_string(),
            ChannelMember {
                channel_id: "c_priv".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 8,
                msg_count_root: 4,
                mention_count: 0,
                mention_count_root: 0,
                urgent_mention_count: 0,
                last_viewed_at: 50,
                notify_props: ChannelNotifyProps::default(),
            },
        );
        data.members_by_channel.insert(
            "c_gm".to_string(),
            ChannelMember {
                channel_id: "c_gm".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 8,
                msg_count_root: 4,
                mention_count: 0,
                mention_count_root: 0,
                urgent_mention_count: 0,
                last_viewed_at: 50,
                notify_props: ChannelNotifyProps::default(),
            },
        );

        // With CRT off: c_gm (last_post_at=500) precedes c_priv (last_post_at=300).
        let crt_off = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "",
                unread_only: false,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        let ids_off: Vec<&str> = crt_off[0]
            .items
            .iter()
            .map(|i| i.channel.id.as_str())
            .collect();
        assert_eq!(ids_off, vec!["c_fav", "c_town", "c_gm", "c_priv"]);

        // With CRT on: c_priv (last_root_post_at=900) precedes c_gm (last_root_post_at=400).
        let crt_on = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "",
                unread_only: false,
                crt_enabled: true,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        let ids_on: Vec<&str> = crt_on[0]
            .items
            .iter()
            .map(|i| i.channel.id.as_str())
            .collect();
        assert_eq!(ids_on, vec!["c_fav", "c_town", "c_priv", "c_gm"]);
    }

    #[test]
    fn unreads_category_applies_dm_limit_before_extraction_and_filters_search_without_unread_only()
    {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = TeamSidebarData {
            team_id: "team1".to_string(),
            channels: Vec::new(),
            members_by_channel: HashMap::new(),
            categories: OrderedSidebarCategories::default(),
            users_by_id: HashMap::new(),
            statuses_by_user_id: HashMap::new(),
            preferences: vec![Preference {
                user_id: "u_me".to_string(),
                category: "sidebar_settings".to_string(),
                name: "limit_visible_dms_gms".to_string(),
                value: "2".to_string(),
            }],
        };

        let mut dm_ids = Vec::new();
        for i in 0..5 {
            let uid = format!("u_{i}");
            let cid = format!("c_dm_{i}");
            data.users_by_id.insert(
                uid.clone(),
                sample_user(&uid, &format!("user{i}"), "U", &i.to_string()),
            );
            let mut ch = sample_channel(&cid, "D", &format!("u_me__{uid}"), "");
            ch.last_post_at = 100 + i as i64;
            data.channels.push(ch);
            // Make DMs 0, 1, 2 unread (3 unread > limit 2) and DMs 3, 4 read.
            let msg_count = if i < 3 { 8 } else { 10 };
            data.members_by_channel.insert(
                cid.clone(),
                ChannelMember {
                    channel_id: cid.clone(),
                    user_id: "u_me".to_string(),
                    msg_count,
                    msg_count_root: 5,
                    last_viewed_at: 1000 + i as i64,
                    ..Default::default()
                },
            );
            dm_ids.push(cid);
        }
        data.categories.categories = vec![SidebarCategory {
            id: "cat_dm".to_string(),
            user_id: "u_me".to_string(),
            team_id: "team1".to_string(),
            category_type: "direct_messages".to_string(),
            display_name: "Direct Messages".to_string(),
            sorting: "recent".to_string(),
            sort_order: 20,
            channel_ids: dm_ids,
            muted: false,
            collapsed: false,
        }];
        data.categories.order = vec!["cat_dm".to_string()];

        // Even with unread_only=true passed in, group_unread_channels=true ignores unread_only
        // so read DMs remain in Direct Messages, while max(limit=2, unread_dm_count=3) = 3
        // keeps all 3 unread DMs (and 0 read DMs).
        let sections = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "",
                unread_only: true,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert_eq!(sections[0].category_type, UNREADS_CATEGORY_TYPE);
        assert_eq!(sections[0].items.len(), 3);
        let dm_sec = sections
            .iter()
            .find(|s| s.category_type == "direct_messages")
            .unwrap();
        assert_eq!(dm_sec.items.len(), 0);

        // With 1 unread DM and limit=2, max(2, 1) = 2: 1 unread moves to UNREADS, 1 read stays in DM.
        data.members_by_channel.get_mut("c_dm_1").unwrap().msg_count = 10;
        data.members_by_channel.get_mut("c_dm_2").unwrap().msg_count = 10;
        let sections_bounded = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "",
                unread_only: true,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert_eq!(sections_bounded[0].items.len(), 1);
        assert_eq!(sections_bounded[0].items[0].channel.id, "c_dm_0");
        let dm_bounded = sections_bounded
            .iter()
            .find(|s| s.category_type == "direct_messages")
            .unwrap();
        assert_eq!(dm_bounded.items.len(), 1);

        // Search query filters both UNREADS and regular categories; non-matching search omits UNREADS.
        let search_hit = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "user0",
                unread_only: false,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert_eq!(search_hit[0].category_type, UNREADS_CATEGORY_TYPE);
        assert_eq!(search_hit[0].items.len(), 1);
        assert_eq!(search_hit[0].items[0].channel.id, "c_dm_0");

        let search_miss = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "user4",
                unread_only: false,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert!(
            search_miss
                .iter()
                .all(|s| s.category_type != UNREADS_CATEGORY_TYPE),
            "UNREADS should be omitted when no unread channels match search query"
        );
    }

    #[test]
    fn mark_channels_read_optimistically_clears_unreads_mentions_and_urgent_across_channels() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = base_sidebar_data(&me);

        // Make c_town (plain unread), c_priv (mention + urgent), and c_dm_alice (CRT root unread + mention_root) unread.
        {
            let m_town = data.members_by_channel.get_mut("c_town").unwrap();
            m_town.msg_count = 7;
            m_town.msg_count_root = 3;
        }
        {
            let m_priv = data.members_by_channel.get_mut("c_priv").unwrap();
            m_priv.msg_count = 8;
            m_priv.msg_count_root = 4;
            m_priv.mention_count = 2;
            m_priv.mention_count_root = 1;
            m_priv.urgent_mention_count = 1;
        }
        data.members_by_channel.insert(
            "c_dm_alice".to_string(),
            ChannelMember {
                channel_id: "c_dm_alice".to_string(),
                user_id: "u_me".to_string(),
                msg_count: 9,
                msg_count_root: 4,
                mention_count: 1,
                mention_count_root: 1,
                urgent_mention_count: 0,
                last_viewed_at: 0,
                notify_props: Default::default(),
            },
        );

        let before = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "",
                unread_only: false,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert_eq!(before[0].category_type, UNREADS_CATEGORY_TYPE);
        let unread_ids: Vec<String> = before[0]
            .items
            .iter()
            .map(|item| item.channel.id.clone())
            .collect();
        assert_eq!(unread_ids.len(), 3);

        mark_channels_read_optimistically(&mut data, &unread_ids);

        for id in &unread_ids {
            let channel = data.channels.iter().find(|c| &c.id == id).unwrap();
            let member = data.members_by_channel.get(id).unwrap();
            assert_eq!(member.msg_count, channel.total_msg_count);
            assert_eq!(member.msg_count_root, channel.total_msg_count_root);
            assert_eq!(member.mention_count, 0);
            assert_eq!(member.mention_count_root, 0);
            assert_eq!(member.urgent_mention_count, 0);
        }

        let after = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: None,
                filter_query: "",
                unread_only: false,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert!(
            after
                .iter()
                .all(|s| s.category_type != UNREADS_CATEGORY_TYPE),
            "UNREADS category should be omitted once all unread channels are marked read"
        );
        let all_items: Vec<&SidebarChannelItem> =
            after.iter().flat_map(|s| s.items.iter()).collect();
        for id in &unread_ids {
            let item = all_items.iter().find(|i| &i.channel.id == id).unwrap();
            assert!(!item.is_unread);
            assert_eq!(item.mentions, 0);
            assert!(!item.has_urgent);
        }
    }

    #[test]
    fn resolve_group_unread_channels_falls_through_when_legacy_json_lacks_string_unreads_at_top() {
        let config_on = ServerClientConfig {
            experimental_group_unread_channels: "default_on".to_string(),
            ..ServerClientConfig::default()
        };
        let empty_legacy = vec![Preference {
            user_id: "u_me".to_string(),
            category: "sidebar_settings".to_string(),
            name: String::new(),
            value: "{}".to_string(),
        }];
        assert!(
            resolve_group_unread_channels(&empty_legacy, &config_on),
            "legacy {{}} without unreads_at_top should fall through to ExperimentalGroupUnreadChannels"
        );

        let non_string_legacy = vec![Preference {
            user_id: "u_me".to_string(),
            category: "sidebar_settings".to_string(),
            name: String::new(),
            value: r#"{"unreads_at_top":false}"#.to_string(),
        }];
        assert!(
            resolve_group_unread_channels(&non_string_legacy, &config_on),
            "non-string unreads_at_top should fall through to ExperimentalGroupUnreadChannels"
        );
    }

    #[test]
    fn dm_truncation_keeps_all_unread_dms_when_read_dm_is_selected() {
        let me = sample_user("u_me", "me", "Me", "User");
        let mut data = TeamSidebarData {
            team_id: "team1".to_string(),
            channels: Vec::new(),
            members_by_channel: HashMap::new(),
            categories: OrderedSidebarCategories::default(),
            users_by_id: HashMap::new(),
            statuses_by_user_id: HashMap::new(),
            preferences: vec![Preference {
                user_id: "u_me".to_string(),
                category: "sidebar_settings".to_string(),
                name: "limit_visible_dms_gms".to_string(),
                value: "2".to_string(),
            }],
        };

        let mut dm_ids = Vec::new();
        for i in 0..3 {
            let uid = format!("u_{i}");
            let cid = format!("c_dm_{i}");
            data.users_by_id.insert(
                uid.clone(),
                sample_user(&uid, &format!("user{i}"), "U", &i.to_string()),
            );
            let mut ch = sample_channel(&cid, "D", &format!("u_me__{uid}"), "");
            ch.last_post_at = 100 + i as i64;
            data.channels.push(ch);
            // Make DMs 0 and 1 unread (dm_unread_count == dm_limit == 2), and DM 2 read.
            let msg_count = if i < 2 { 8 } else { 10 };
            data.members_by_channel.insert(
                cid.clone(),
                ChannelMember {
                    channel_id: cid.clone(),
                    user_id: "u_me".to_string(),
                    msg_count,
                    msg_count_root: 5,
                    last_viewed_at: 1000 + i as i64,
                    ..Default::default()
                },
            );
            dm_ids.push(cid);
        }
        data.categories.categories = vec![SidebarCategory {
            id: "cat_dm".to_string(),
            user_id: "u_me".to_string(),
            team_id: "team1".to_string(),
            category_type: "direct_messages".to_string(),
            display_name: "Direct Messages".to_string(),
            sorting: "recent".to_string(),
            sort_order: 20,
            channel_ids: dm_ids,
            muted: false,
            collapsed: false,
        }];
        data.categories.order = vec!["cat_dm".to_string()];

        // Select the read DM (c_dm_2) while dm_unread_count == dm_limit (2).
        let sections = build_sidebar_sections_with_settings(
            &data,
            &me,
            SidebarSectionOptions {
                selected_channel_id: Some("c_dm_2"),
                filter_query: "",
                unread_only: false,
                crt_enabled: false,
                name_format: "username",
                group_unread_channels: true,
            },
        );
        assert_eq!(sections[0].category_type, UNREADS_CATEGORY_TYPE);
        let unread_ids: HashSet<&str> = sections[0]
            .items
            .iter()
            .map(|i| i.channel.id.as_str())
            .collect();
        assert_eq!(unread_ids, HashSet::from(["c_dm_0", "c_dm_1"]));
    }

    #[test]
    fn mattermost_user_notify_props_deserializes_handles_nulls_and_preserves_unknown_keys() {
        let raw = r#"{
            "id": "u1",
            "username": "alice",
            "notify_props": {
                "desktop": "mention",
                "push": "all",
                "push_status": "away",
                "calls_mobile_sound": "true",
                "custom_plugin_key": "custom_val"
            }
        }"#;
        let user: MattermostUser = serde_json::from_str(raw).unwrap();
        assert_eq!(
            user.notify_props.get("desktop").map(String::as_str),
            Some("mention")
        );
        assert_eq!(
            user.notify_props.get("push").map(String::as_str),
            Some("all")
        );
        assert_eq!(
            user.notify_props.get("push_status").map(String::as_str),
            Some("away")
        );
        assert_eq!(
            user.notify_props
                .get("calls_mobile_sound")
                .map(String::as_str),
            Some("true")
        );
        assert_eq!(
            user.notify_props
                .get("custom_plugin_key")
                .map(String::as_str),
            Some("custom_val")
        );

        let roundtrip: MattermostUser =
            serde_json::from_str(&serde_json::to_string(&user).unwrap()).unwrap();
        assert_eq!(roundtrip.notify_props, user.notify_props);

        let null_props: MattermostUser =
            serde_json::from_str(r#"{"id": "u2", "notify_props": null}"#).unwrap();
        assert!(null_props.notify_props.is_empty());

        let missing_props: MattermostUser = serde_json::from_str(r#"{"id": "u3"}"#).unwrap();
        assert!(missing_props.notify_props.is_empty());
    }

    #[test]
    fn channel_notify_props_deserializes_all_notification_fields_and_handles_nulls() {
        let raw = r#"{
            "mark_unread": "mention",
            "desktop": "all",
            "push": "none",
            "email": "default",
            "desktop_sound": "off",
            "desktop_notification_sound": "Bing",
            "desktop_threads": "all",
            "push_threads": "mention",
            "ignore_channel_mentions": "on",
            "channel_auto_follow_threads": "on"
        }"#;
        let props: ChannelNotifyProps = serde_json::from_str(raw).unwrap();
        assert_eq!(props.mark_unread, "mention");
        assert_eq!(props.desktop, "all");
        assert_eq!(props.push, "none");
        assert_eq!(props.email, "default");
        assert_eq!(props.desktop_sound, "off");
        assert_eq!(props.desktop_notification_sound, "Bing");
        assert_eq!(props.desktop_threads, "all");
        assert_eq!(props.push_threads, "mention");
        assert_eq!(props.ignore_channel_mentions, "on");
        assert_eq!(props.channel_auto_follow_threads, "on");

        let nulls: ChannelNotifyProps = serde_json::from_str(
            r#"{
                "mark_unread": null,
                "desktop": null,
                "push": null,
                "email": null,
                "desktop_sound": null,
                "desktop_notification_sound": null,
                "desktop_threads": null,
                "push_threads": null,
                "ignore_channel_mentions": null,
                "channel_auto_follow_threads": null
            }"#,
        )
        .unwrap();
        assert_eq!(nulls.mark_unread, "");
        assert_eq!(nulls.desktop, "");
        assert_eq!(nulls.channel_auto_follow_threads, "");

        let empty: ChannelNotifyProps = serde_json::from_str("{}").unwrap();
        assert_eq!(empty.mark_unread, "");
        assert_eq!(empty.desktop, "");
    }

    #[test]
    fn server_client_config_and_license_notification_flags_and_sku_helper() {
        let config_raw = r#"{
            "SendPushNotifications": "true",
            "SendEmailNotifications": "true",
            "EnableEmailBatching": "false",
            "ExperimentalEnableAutomaticReplies": "true",
            "BuildEnterpriseReady": "true"
        }"#;
        let config: ServerClientConfig = serde_json::from_str(config_raw).unwrap();
        assert_eq!(config.send_push_notifications, "true");
        assert_eq!(config.send_email_notifications, "true");
        assert_eq!(config.enable_email_batching, "false");
        assert_eq!(config.experimental_enable_automatic_replies, "true");
        assert_eq!(config.build_enterprise_ready, "true");

        let config_nulls: ServerClientConfig = serde_json::from_str(
            r#"{
                "SendPushNotifications": null,
                "SendEmailNotifications": null,
                "EnableEmailBatching": null,
                "ExperimentalEnableAutomaticReplies": null,
                "BuildEnterpriseReady": null
            }"#,
        )
        .unwrap();
        assert_eq!(config_nulls, ServerClientConfig::default());

        let license_starter: ClientLicense =
            serde_json::from_str(r#"{"IsLicensed": "true", "SkuShortName": "starter"}"#).unwrap();
        assert_eq!(license_starter.sku_short_name, "starter");
        assert!(license_starter.is_enterprise_or_sku_starter_free());

        let license_unlicensed: ClientLicense =
            serde_json::from_str(r#"{"IsLicensed": "false", "SkuShortName": null}"#).unwrap();
        assert!(license_unlicensed.is_enterprise_or_sku_starter_free());
        assert!(ClientLicense::default().is_enterprise_or_sku_starter_free());

        let license_pro: ClientLicense =
            serde_json::from_str(r#"{"IsLicensed": "true", "SkuShortName": "professional"}"#)
                .unwrap();
        assert!(!license_pro.is_enterprise_or_sku_starter_free());

        let license_ent: ClientLicense =
            serde_json::from_str(r#"{"IsLicensed": "true", "SkuShortName": "enterprise"}"#)
                .unwrap();
        assert!(!license_ent.is_enterprise_or_sku_starter_free());
    }

    #[test]
    fn merge_notify_props_overwrites_owned_keys_and_preserves_unknown_keys() {
        let mut existing = HashMap::new();
        existing.insert("desktop".to_string(), "all".to_string());
        existing.insert("desktop_sound".to_string(), "true".to_string());
        existing.insert("push".to_string(), "mention".to_string());
        existing.insert("push_status".to_string(), "online".to_string());
        existing.insert("calls_mobile_sound".to_string(), "true".to_string());
        existing.insert("unknown_custom_key".to_string(), "keep_me".to_string());

        let updates = vec![
            ("desktop".to_string(), "mention".to_string()),
            ("mention_keys".to_string(), "alice,@here".to_string()),
        ];

        let merged = merge_notify_props(&existing, &updates);
        assert_eq!(merged.get("desktop").map(String::as_str), Some("mention"));
        assert_eq!(
            merged.get("mention_keys").map(String::as_str),
            Some("alice,@here")
        );
        assert_eq!(
            merged.get("desktop_sound").map(String::as_str),
            Some("true")
        );
        assert_eq!(merged.get("push").map(String::as_str), Some("mention"));
        assert_eq!(
            merged.get("push_status").map(String::as_str),
            Some("online")
        );
        assert_eq!(
            merged.get("calls_mobile_sound").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            merged.get("unknown_custom_key").map(String::as_str),
            Some("keep_me")
        );

        let req = PatchUserNotifyPropsRequest {
            notify_props: merged.clone(),
        };
        let encoded = serde_json::to_value(&req).unwrap();
        assert_eq!(encoded["notify_props"]["desktop"], "mention");
        assert_eq!(encoded["notify_props"]["calls_mobile_sound"], "true");
        assert_eq!(encoded["notify_props"]["unknown_custom_key"], "keep_me");
    }

    #[test]
    fn apply_posted_to_sidebar_updates_unreads_respecting_muted_and_crt() {
        let me = MattermostUser {
            id: "u-me".into(),
            username: "me".into(),
            ..Default::default()
        };
        let mut data = base_sidebar_data(&me);

        // Normal channel: ch_public (id = "ch1"), muted channel: ch_muted ("ch2")
        let ch1 = Channel {
            id: "ch1".into(),
            team_id: "t1".into(),
            channel_type: "O".into(),
            display_name: "Town Square".into(),
            name: "town-square".into(),
            total_msg_count: 10,
            total_msg_count_root: 5,
            ..Default::default()
        };
        let mut ch2 = ch1.clone();
        ch2.id = "ch2".into();
        ch2.name = "muted-chan".into();

        data.channels = vec![ch1, ch2];
        data.members_by_channel.insert(
            "ch1".into(),
            ChannelMember {
                channel_id: "ch1".into(),
                user_id: "u-me".into(),
                msg_count: 10,
                msg_count_root: 5,
                ..Default::default()
            },
        );
        data.members_by_channel.insert(
            "ch2".into(),
            ChannelMember {
                channel_id: "ch2".into(),
                user_id: "u-me".into(),
                msg_count: 10,
                msg_count_root: 5,
                notify_props: ChannelNotifyProps {
                    mark_unread: "mention".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );

        // 1. Thread reply in ch1 when CRT is enabled -> not unread unless mentioned
        let reply_post = Post {
            id: "p1".into(),
            channel_id: "ch1".into(),
            user_id: "u-other".into(),
            root_id: "root-1".into(),
            create_at: 2_000,
            ..Default::default()
        };
        assert!(apply_posted_to_sidebar(
            &mut data,
            "u-me",
            &reply_post,
            &[],
            false,
            false,
            true,
        ));
        let (unread_crt, mentions_crt, _, _) = calculate_unread(
            &data.channels[0],
            data.members_by_channel.get("ch1"),
            true,
            false,
        );
        assert!(!unread_crt);
        assert_eq!(mentions_crt, 0);

        // With CRT disabled, that same post marks ch1 unread
        let (unread_no_crt, _, _, _) = calculate_unread(
            &data.channels[0],
            data.members_by_channel.get("ch1"),
            false,
            false,
        );
        assert!(unread_no_crt);

        // 2. Non-mention in muted ch2 -> stays read
        let muted_post = Post {
            id: "p2".into(),
            channel_id: "ch2".into(),
            user_id: "u-other".into(),
            create_at: 3_000,
            ..Default::default()
        };
        assert!(apply_posted_to_sidebar(
            &mut data,
            "u-me",
            &muted_post,
            &[],
            false,
            false,
            true,
        ));
        let (unread_muted, mentions_muted, _, is_muted) = calculate_unread(
            &data.channels[1],
            data.members_by_channel.get("ch2"),
            true,
            false,
        );
        assert!(is_muted);
        assert!(!unread_muted);
        assert_eq!(mentions_muted, 0);

        // 3. Mention in muted ch2 -> increments mention count and marks unread
        let mention_post = Post {
            id: "p3".into(),
            channel_id: "ch2".into(),
            user_id: "u-other".into(),
            create_at: 4_000,
            ..Default::default()
        };
        assert!(apply_posted_to_sidebar(
            &mut data,
            "u-me",
            &mention_post,
            &["u-me".to_string()],
            false,
            false,
            true,
        ));
        let (unread_muted_mention, mentions_muted_after, _, _) = calculate_unread(
            &data.channels[1],
            data.members_by_channel.get("ch2"),
            true,
            false,
        );
        assert!(unread_muted_mention);
        assert_eq!(mentions_muted_after, 1);
    }

    #[test]
    fn apply_posted_to_sidebar_crt_thread_reply_mention_does_not_increment_root_mentions() {
        let me = MattermostUser {
            id: "u-me".into(),
            username: "me".into(),
            ..Default::default()
        };
        let mut data = base_sidebar_data(&me);
        data.channels = vec![Channel {
            id: "ch1".into(),
            team_id: "t1".into(),
            channel_type: "O".into(),
            display_name: "Town Square".into(),
            name: "town-square".into(),
            total_msg_count: 10,
            total_msg_count_root: 5,
            ..Default::default()
        }];
        data.members_by_channel.insert(
            "ch1".into(),
            ChannelMember {
                channel_id: "ch1".into(),
                user_id: "u-me".into(),
                msg_count: 10,
                msg_count_root: 5,
                ..Default::default()
            },
        );

        let thread_reply_mention = Post {
            id: "p-reply".into(),
            channel_id: "ch1".into(),
            user_id: "u-other".into(),
            root_id: "root-1".into(),
            create_at: 2_000,
            ..Default::default()
        };
        assert!(apply_posted_to_sidebar(
            &mut data,
            "u-me",
            &thread_reply_mention,
            &["u-me".to_string()],
            true,
            false,
            true,
        ));

        let member = data.members_by_channel.get("ch1").unwrap();
        assert_eq!(member.mention_count, 1);
        assert_eq!(member.mention_count_root, 0);

        let (unread_crt, mentions_crt, _, _) =
            calculate_unread(&data.channels[0], Some(member), true, false);
        assert!(!unread_crt);
        assert_eq!(mentions_crt, 0);
    }

    #[test]
    fn apply_posted_to_sidebar_non_crt_open_channel_reply_marks_viewed() {
        let me = MattermostUser {
            id: "u-me".into(),
            username: "me".into(),
            ..Default::default()
        };
        let mut data = base_sidebar_data(&me);
        data.channels = vec![Channel {
            id: "ch1".into(),
            team_id: "t1".into(),
            channel_type: "O".into(),
            display_name: "Town Square".into(),
            name: "town-square".into(),
            total_msg_count: 10,
            total_msg_count_root: 5,
            ..Default::default()
        }];
        data.members_by_channel.insert(
            "ch1".into(),
            ChannelMember {
                channel_id: "ch1".into(),
                user_id: "u-me".into(),
                msg_count: 10,
                msg_count_root: 5,
                ..Default::default()
            },
        );

        let reply_in_open_channel = Post {
            id: "p-reply".into(),
            channel_id: "ch1".into(),
            user_id: "u-other".into(),
            root_id: "root-1".into(),
            create_at: 2_000,
            ..Default::default()
        };
        assert!(apply_posted_to_sidebar(
            &mut data,
            "u-me",
            &reply_in_open_channel,
            &[],
            true,
            false,
            false,
        ));

        let member = data.members_by_channel.get("ch1").unwrap();
        assert_eq!(member.msg_count, 11);
        let (unread_no_crt, mentions_no_crt, _, _) =
            calculate_unread(&data.channels[0], Some(member), false, false);
        assert!(!unread_no_crt);
        assert_eq!(mentions_no_crt, 0);
    }

    #[test]
    fn cross_team_mention_search_request_and_response_handling() {
        assert_eq!(search_posts_path(None), "/api/v4/posts/search");
        assert_eq!(search_posts_path(Some("  ")), "/api/v4/posts/search");
        assert_eq!(
            search_posts_path(Some("team-1")),
            "/api/v4/teams/team-1/posts/search"
        );

        let req = PostSearchRequest::recent_mentions("\"@alice\" \"deploy\"", -18_000, 1);
        assert_eq!(req.terms, "\"@alice\" \"deploy\"");
        assert!(req.is_or_search);
        assert!(req.include_deleted_channels);
        assert_eq!(req.time_zone_offset, -18_000);
        assert_eq!(req.page, 1);
        assert_eq!(req.per_page, 20);

        let serialized = serde_json::to_value(&req).unwrap();
        assert_eq!(serialized["is_or_search"], true);
        assert_eq!(serialized["include_deleted_channels"], true);
        assert_eq!(serialized["per_page"], 20);
        assert_eq!(serialized["page"], 1);

        let payload_json = r#"{
            "order": ["p1"],
            "posts": {
                "p1": {
                    "id": "p1",
                    "channel_id": "ch-other-team",
                    "user_id": "u2",
                    "message": "Hey @alice please deploy",
                    "create_at": 1700000000000
                }
            },
            "matches": {
                "p1": ["@alice", "deploy"]
            }
        }"#;
        let post_list: PostList = serde_json::from_str(payload_json).unwrap();
        assert_eq!(post_list.order, vec!["p1"]);
        assert_eq!(
            post_list.matches.get("p1"),
            Some(&vec!["@alice".to_string(), "deploy".to_string()])
        );
    }

    #[test]
    fn on_demand_channel_metadata_endpoint_and_json_parsing() {
        assert_eq!(
            channel_path("ch-other-team"),
            "/api/v4/channels/ch-other-team"
        );

        let channel_json = r#"{
            "id": "ch-other-team",
            "team_id": "team-2",
            "type": "P",
            "display_name": "Release Ops",
            "name": "release-ops",
            "header": null,
            "purpose": null,
            "create_at": 1700000000000,
            "last_post_at": 1700000001000,
            "delete_at": 0
        }"#;
        let ch: Channel = serde_json::from_str(channel_json).unwrap();
        assert_eq!(ch.id, "ch-other-team");
        assert_eq!(ch.team_id, "team-2");
        assert_eq!(ch.channel_type, "P");
        assert_eq!(ch.display_name, "Release Ops");
        assert_eq!(ch.name, "release-ops");

        let dm_json = r#"{
            "id": "dm-1",
            "team_id": null,
            "type": "D",
            "display_name": "",
            "name": "u1__u2"
        }"#;
        let dm: Channel = serde_json::from_str(dm_json).unwrap();
        assert_eq!(dm.id, "dm-1");
        assert_eq!(dm.team_id, "");
        assert_eq!(dm.channel_type, "D");
        assert_eq!(dm.name, "u1__u2");
    }

    #[test]
    fn flagged_posts_request_path_and_newest_first_order_parsing() {
        assert_eq!(FLAGGED_POSTS_PER_PAGE, 60);
        assert_eq!(
            flagged_posts_path("user-42", 0, FLAGGED_POSTS_PER_PAGE),
            "/api/v4/users/user-42/posts/flagged?page=0&per_page=60"
        );

        let payload_json = r#"{
            "order": ["p-newest", "p-older"],
            "posts": {
                "p-older": {
                    "id": "p-older",
                    "channel_id": "ch-team-a",
                    "user_id": "u1",
                    "message": "Older saved note",
                    "create_at": 1700000001000
                },
                "p-newest": {
                    "id": "p-newest",
                    "channel_id": "ch-team-b",
                    "user_id": "u2",
                    "message": "Newest saved note",
                    "create_at": 1700000009000
                }
            }
        }"#;
        let post_list: PostList = serde_json::from_str(payload_json).unwrap();
        assert_eq!(post_list.order, vec!["p-newest", "p-older"]);
        assert_eq!(post_list.posts["p-newest"].message, "Newest saved note");
        assert_eq!(post_list.posts["p-older"].message, "Older saved note");
        assert!(post_list.matches.is_empty());
    }

    #[test]
    fn update_user_status_request_serializes_without_dnd_end_time_when_none() {
        let req = UpdateUserStatusRequest::new("u-1", "dnd", None);
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["user_id"], "u-1");
        assert_eq!(json["status"], "dnd");
        assert_eq!(json["manual"], true);
        assert!(json.get("dnd_end_time").is_none());

        let timed = UpdateUserStatusRequest::new("u-1", "dnd", Some(1700003600));
        let timed_json = serde_json::to_value(&timed).unwrap();
        assert_eq!(timed_json["dnd_end_time"], 1700003600);

        let clear = UpdateUserStatusRequest::new("u-1", "dnd", Some(0));
        let clear_json = serde_json::to_value(&clear).unwrap();
        assert_eq!(clear_json["dnd_end_time"], 0);
    }

    #[test]
    fn auto_reset_manual_status_preference_helper_detects_saved_preference() {
        let mut prefs = Vec::new();
        assert!(!has_auto_reset_manual_status(&prefs, "u-1"));

        prefs.push(Preference::auto_reset_manual_status("u-1"));
        assert_eq!(prefs[0].category, CATEGORY_AUTO_RESET_MANUAL_STATUS);
        assert_eq!(prefs[0].name, "u-1");
        assert_eq!(prefs[0].value, PREFERENCE_VALUE_TRUE);
        assert!(has_auto_reset_manual_status(&prefs, "u-1"));
        assert!(!has_auto_reset_manual_status(&prefs, "u-2"));
    }

    #[test]
    fn user_status_response_deserializes_with_optional_fields() {
        let raw = r#"{
            "user_id": "u-1",
            "status": "dnd",
            "manual": true,
            "dnd_end_time": 1700003600,
            "last_activity_at": 1700000000000
        }"#;
        let parsed: UserStatus = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.user_id, "u-1");
        assert_eq!(parsed.status, "dnd");
        assert!(parsed.manual);
        assert_eq!(parsed.dnd_end_time, 1700003600);
    }

    #[test]
    fn logout_response_parses_ok_and_rejects_invalid_json() {
        let ok = parse_logout_response(r#"{"status":"OK"}"#);
        assert!(ok.is_ok());

        let err = parse_logout_response("not-json");
        assert!(err.is_err());
    }

    #[test]
    fn custom_status_config_gating_user_props_and_recent_list_parsing() {
        let cfg: ServerClientConfig =
            serde_json::from_str(r#"{"EnableCustomUserStatuses":"true"}"#).unwrap();
        assert!(cfg.is_custom_status_enabled());

        let disabled_cfg: ServerClientConfig =
            serde_json::from_str(r#"{"EnableCustomUserStatuses":"false"}"#).unwrap();
        assert!(!disabled_cfg.is_custom_status_enabled());
        assert!(!ServerClientConfig::default().is_custom_status_enabled());

        let now: jiff::Timestamp = "2026-12-22T10:00:00Z".parse().unwrap();
        let active_user: MattermostUser = serde_json::from_str(
            r#"{
                "id": "u-1",
                "username": "alice",
                "props": {
                    "customStatus": "{\"emoji\":\"calendar\",\"text\":\"In a meeting\",\"duration\":\"one_hour\",\"expires_at\":\"2026-12-22T11:00:00Z\"}"
                }
            }"#,
        )
        .unwrap();
        let parsed = parse_custom_status_from_user(&active_user, now).unwrap();
        assert_eq!(parsed.emoji, "calendar");
        assert_eq!(parsed.text, "In a meeting");
        assert_eq!(parsed.duration.as_deref(), Some("one_hour"));

        let expired_user: MattermostUser = serde_json::from_str(
            r#"{
                "id": "u-1",
                "username": "alice",
                "props": {
                    "customStatus": "{\"emoji\":\"calendar\",\"text\":\"In a meeting\",\"duration\":\"one_hour\",\"expires_at\":\"2026-12-22T09:59:59Z\"}"
                }
            }"#,
        )
        .unwrap();
        assert!(parse_custom_status_from_user(&expired_user, now).is_none());

        let prefs = vec![Preference {
            user_id: "u-1".to_string(),
            category: CUSTOM_STATUS_PREF_CATEGORY.to_string(),
            name: RECENT_CUSTOM_STATUSES_PREF_NAME.to_string(),
            value: serde_json::to_string(&vec![
                CustomStatus::new("1", "One", None, None),
                CustomStatus::new("2", "Two", None, None),
                CustomStatus::new("3", "Three", None, None),
                CustomStatus::new("4", "Four", None, None),
                CustomStatus::new("5", "Five", None, None),
                CustomStatus::new("6", "Six", None, None),
            ])
            .unwrap(),
        }];
        let recents = parse_recent_custom_statuses(&prefs);
        assert_eq!(recents.len(), 5);
        assert_eq!(recents[0].text, "One");
        assert_eq!(recents[4].text, "Five");
    }

    #[test]
    fn custom_status_endpoint_paths_and_payload_serialization() {
        assert_eq!(
            custom_status_path("user-9").unwrap(),
            "/api/v4/users/user-9/status/custom"
        );
        assert_eq!(
            recent_custom_status_delete_path("user-9").unwrap(),
            "/api/v4/users/user-9/status/custom/recent/delete"
        );
        assert_eq!(
            custom_status_path(" user/9 ").unwrap(),
            "/api/v4/users/user%2F9/status/custom"
        );
        assert_eq!(
            recent_custom_status_delete_path(" user/9 ").unwrap(),
            "/api/v4/users/user%2F9/status/custom/recent/delete"
        );
        assert!(custom_status_path("   ").is_err());
        assert!(recent_custom_status_delete_path("").is_err());

        let no_expiry =
            CustomStatus::new("speech_balloon", "Heads down", Some(String::new()), None);
        let no_expiry_json = serde_json::to_value(&no_expiry).unwrap();
        assert_eq!(no_expiry_json["emoji"], "speech_balloon");
        assert_eq!(no_expiry_json["text"], "Heads down");
        assert_eq!(no_expiry_json["duration"], "");
        assert!(no_expiry_json.get("expires_at").is_none());

        let timed = CustomStatus::new(
            "calendar",
            "In a meeting",
            Some("one_hour".to_string()),
            Some("2026-12-22T11:00:00Z".to_string()),
        );
        let timed_json = serde_json::to_value(&timed).unwrap();
        assert_eq!(timed_json["duration"], "one_hour");
        assert_eq!(timed_json["expires_at"], "2026-12-22T11:00:00Z");
    }

    #[test]
    fn server_client_config_deserializes_profile_lock_flags() {
        let raw = r#"{
            "LdapFirstNameAttributeSet": "true",
            "LdapLastNameAttributeSet": "false",
            "LdapNicknameAttributeSet": "true",
            "LdapPositionAttributeSet": "true",
            "LdapEmailAttributeSet": "true",
            "LdapUsernameAttributeSet": "true",
            "LdapPictureAttributeSet": "true",
            "SamlFirstNameAttributeSet": "true",
            "SamlLastNameAttributeSet": "true",
            "SamlNicknameAttributeSet": "false",
            "SamlPositionAttributeSet": "false",
            "SamlEmailAttributeSet": "true",
            "SamlUsernameAttributeSet": "true",
            "MaxFileSize": "52428800"
        }"#;
        let cfg: ServerClientConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(cfg.ldap_first_name_attribute_set, "true");
        assert_eq!(cfg.ldap_last_name_attribute_set, "false");
        assert_eq!(cfg.ldap_nickname_attribute_set, "true");
        assert_eq!(cfg.ldap_position_attribute_set, "true");
        assert_eq!(cfg.ldap_email_attribute_set, "true");
        assert_eq!(cfg.ldap_username_attribute_set, "true");
        assert_eq!(cfg.ldap_picture_attribute_set, "true");
        assert_eq!(cfg.saml_first_name_attribute_set, "true");
        assert_eq!(cfg.saml_last_name_attribute_set, "true");
        assert_eq!(cfg.saml_nickname_attribute_set, "false");
        assert_eq!(cfg.saml_position_attribute_set, "false");
        assert_eq!(cfg.saml_email_attribute_set, "true");
        assert_eq!(cfg.saml_username_attribute_set, "true");
        assert_eq!(cfg.max_file_size, "52428800");
    }

    #[test]
    fn update_user_profile_request_omits_none_fields() {
        let req = UpdateUserProfileRequest {
            first_name: Some("Ada".to_string()),
            last_name: Some("Lovelace".to_string()),
            username: None,
            nickname: Some("ada".to_string()),
            position: None,
            email: None,
        };
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["first_name"], "Ada");
        assert_eq!(json["last_name"], "Lovelace");
        assert_eq!(json["nickname"], "ada");
        assert!(json.get("username").is_none());
        assert!(json.get("position").is_none());
        assert!(json.get("email").is_none());
    }

    #[test]
    fn build_profile_image_multipart_body_uses_image_field() {
        let body = build_profile_image_multipart_body("bound123", "avatar.png", b"PNGDATA");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("--bound123\r\n"));
        assert!(
            text.contains(
                "Content-Disposition: form-data; name=\"image\"; filename=\"avatar.png\""
            )
        );
        assert!(text.contains("PNGDATA"));
        assert!(text.ends_with("--bound123--\r\n"));
    }

    #[test]
    fn profile_image_helpers_reject_empty_inputs() {
        let session = LoginSuccess {
            server_url: "https://chat.example.com".to_string(),
            token: Some("tok".to_string()),
            user: MattermostUser::default(),
        };
        assert!(upload_user_profile_image(&session, "   ", "a.png", b"123").is_err());
        assert!(upload_user_profile_image(&session, "u1", "a.png", b"").is_err());
        assert!(delete_user_profile_image(&session, "  ").is_err());
    }

    #[test]
    fn server_client_config_parses_password_rules() {
        let raw = serde_json::json!({
            "PasswordMinimumLength": "10",
            "PasswordMaximumLength": "64",
            "PasswordRequireLowercase": "true",
            "PasswordRequireUppercase": "true",
            "PasswordRequireNumber": "true",
            "PasswordRequireSymbol": "false"
        });
        let cfg: ServerClientConfig = serde_json::from_value(raw).unwrap();
        assert_eq!(cfg.password_minimum_length, "10");
        assert_eq!(cfg.password_maximum_length, "64");
        assert_eq!(cfg.password_require_lowercase, "true");
        assert_eq!(cfg.password_require_uppercase, "true");
        assert_eq!(cfg.password_require_number, "true");
        assert_eq!(cfg.password_require_symbol, "false");
    }

    #[test]
    fn update_password_request_serializes_and_redacts_debug() {
        let req = UpdatePasswordRequest {
            current_password: "old-secret-password".to_string(),
            new_password: "New-Secret-Password1!".to_string(),
        };
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["current_password"], "old-secret-password");
        assert_eq!(json["new_password"], "New-Secret-Password1!");

        let debug_str = format!("{req:?}");
        assert!(!debug_str.contains("old-secret-password"));
        assert!(!debug_str.contains("New-Secret-Password1!"));
        assert!(debug_str.contains("REDACTED"));
    }

    #[test]
    fn user_session_and_audit_deserialize_without_exposing_token() {
        let sessions_json = serde_json::json!([
            {
                "id": "sess-1",
                "token": "secret-session-token-do-not-leak",
                "create_at": 1700000000000_i64,
                "expires_at": 1702592000000_i64,
                "last_activity_at": 1700001234000_i64,
                "user_id": "u1",
                "device_id": "",
                "roles": "system_user",
                "is_oauth": false,
                "props": {
                    "os": "Linux",
                    "platform": "Linux",
                    "browser": "Desktop App",
                    "ip": "192.168.1.10"
                }
            }
        ]);
        let sessions: Vec<UserSession> = serde_json::from_value(sessions_json).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "sess-1");
        assert_eq!(sessions[0].last_activity_at, 1700001234000);
        assert_eq!(
            sessions[0].props.get("ip").and_then(|v| v.as_str()),
            Some("192.168.1.10")
        );
        let session_debug = format!("{:?}", sessions[0]);
        assert!(!session_debug.contains("secret-session-token-do-not-leak"));

        let audits_json = serde_json::json!([
            {
                "id": "aud-1",
                "create_at": 1700001234000_i64,
                "user_id": "u1",
                "action": "/api/v4/users/login",
                "extra_info": "success",
                "ip_address": "192.168.1.10",
                "session_id": "sess-1"
            }
        ]);
        let audits: Vec<UserAudit> = serde_json::from_value(audits_json).unwrap();
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].id, "aud-1");
        assert_eq!(audits[0].action, "/api/v4/users/login");
        assert_eq!(audits[0].ip_address, "192.168.1.10");
        assert_eq!(audits[0].extra_info, "success");
    }

    #[test]
    fn security_api_helpers_reject_empty_inputs() {
        let session = LoginSuccess {
            server_url: "https://chat.example.com".to_string(),
            token: Some("tok".to_string()),
            user: MattermostUser::default(),
        };
        let pw_req = UpdatePasswordRequest {
            current_password: "old".to_string(),
            new_password: "new".to_string(),
        };
        assert!(update_user_password(&session, "  ", &pw_req).is_err());
        assert!(
            update_user_password(
                &session,
                "u1",
                &UpdatePasswordRequest {
                    current_password: "old".to_string(),
                    new_password: "".to_string(),
                }
            )
            .is_err()
        );
        assert!(fetch_user_sessions(&session, " ").is_err());
        assert!(revoke_user_session(&session, " ", "s1").is_err());
        assert!(revoke_user_session(&session, "u1", "").is_err());
        assert!(fetch_user_audits(&session, "").is_err());
    }

    #[test]
    fn security_api_paths_percent_encode_user_id_and_match_v4_routes() {
        assert_eq!(
            user_password_path("u/1?x").unwrap(),
            "/api/v4/users/u%2F1%3Fx/password"
        );
        assert_eq!(
            user_sessions_path("u/1?x").unwrap(),
            "/api/v4/users/u%2F1%3Fx/sessions"
        );
        assert_eq!(
            revoke_user_session_path("u/1?x").unwrap(),
            "/api/v4/users/u%2F1%3Fx/sessions/revoke"
        );
        assert_eq!(
            user_audits_path("u/1?x").unwrap(),
            "/api/v4/users/u%2F1%3Fx/audits"
        );
    }

    #[test]
    fn server_probe_helpers_classify_headers_tls_errors_and_remote_info() {
        use crate::servers::{ProbeError, ServerRemoteInfo};

        assert_eq!(
            classify_probe_http_failure(401, Some("Basic realm=\"Mattermost\""), None),
            ProbeError::BasicAuthRequired
        );
        assert_eq!(
            classify_probe_http_failure(403, None, Some("pre-auth-required")),
            ProbeError::PreAuthRequired
        );
        assert_eq!(
            classify_probe_http_failure(404, None, None),
            ProbeError::NotMattermost
        );

        assert_eq!(
            classify_probe_transport_error("tls handshake failed: CertificateRequired"),
            ProbeError::ClientCertRequired
        );
        assert!(matches!(
            classify_probe_transport_error("connection refused"),
            ProbeError::Unreachable(_)
        ));

        let raw = r#"{
            "Version": "10.5.1",
            "SiteName": "Engineering",
            "SiteURL": "https://chat.example.com",
            "HelpLink": "https://docs.example.com/help",
            "ReportAProblemLink": "https://support.example.com/report"
        }"#;
        assert_eq!(
            parse_server_remote_info_from_config_json(raw),
            Ok(ServerRemoteInfo {
                server_version: "10.5.1".to_string(),
                site_name: "Engineering".to_string(),
                site_url: "https://chat.example.com".to_string(),
                help_link: "https://docs.example.com/help".to_string(),
                report_a_problem_link: "https://support.example.com/report".to_string(),
            })
        );
        let client_cfg: ServerClientConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(client_cfg.version, "10.5.1");
        assert_eq!(client_cfg.site_name, "Engineering");
        assert_eq!(client_cfg.site_url, "https://chat.example.com");
        assert_eq!(client_cfg.help_link, "https://docs.example.com/help");
        assert_eq!(
            client_cfg.report_a_problem_link,
            "https://support.example.com/report"
        );
        assert_eq!(
            parse_server_remote_info_from_config_json("<html>not mattermost</html>"),
            Err(ProbeError::NotMattermost)
        );
    }

    #[test]
    fn team_unread_deserializes_and_aggregates_with_and_without_crt() {
        let payload = r#"[
            {
                "team_id": "t1",
                "msg_count": 4,
                "mention_count": 2,
                "mention_count_root": 1,
                "msg_count_root": 3,
                "thread_count": 1,
                "thread_mention_count": 2,
                "thread_urgent_mention_count": 0
            },
            {
                "team_id": "t2",
                "msg_count": 0,
                "mention_count": 0,
                "mention_count_root": 0,
                "msg_count_root": 0,
                "thread_count": 0,
                "thread_mention_count": 0,
                "thread_urgent_mention_count": 0
            }
        ]"#;

        let unreads: Vec<TeamUnread> = serde_json::from_str(payload).expect("parse TeamUnread");
        assert_eq!(unreads.len(), 2);
        assert_eq!(unreads[0].team_id, "t1");

        // CRT disabled: uses msg_count and mention_count
        let summary_no_crt = aggregate_team_unreads(&unreads, false);
        assert_eq!(
            summary_no_crt,
            ServerUnreadSummary {
                has_unreads: true,
                mentions: 2,
            }
        );

        // CRT enabled: uses msg_count_root + thread_count and mention_count_root + thread_mention_count
        let summary_crt = aggregate_team_unreads(&unreads, true);
        assert_eq!(
            summary_crt,
            ServerUnreadSummary {
                has_unreads: true,
                mentions: 3,
            }
        );

        // Empty or all-zero unreads
        assert_eq!(
            aggregate_team_unreads(&unreads[1..], false),
            ServerUnreadSummary {
                has_unreads: false,
                mentions: 0,
            }
        );
    }
}
