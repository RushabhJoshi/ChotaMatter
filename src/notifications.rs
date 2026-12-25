use crate::keywords::matches_user_mentions;
use crate::mattermost::{ChannelMember, MattermostUser, Post};
use crate::sound::NotificationSound;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    OwnPost,
    SystemMessage,
    SilentNotification,
    NoMember,
    ChannelMuted,
    UserStatus,
    NotifyLevelNone,
    NotExplicitlyMentioned,
    NotMentioned,
    NotFollowingThread,
    ChannelIsOpen,
    ThreadIsOpen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationDecision {
    Notify,
    Skip(SkipReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyLevel {
    All,
    Mention,
    None,
}

impl NotifyLevel {
    fn from_str_or_all(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Self::None,
            "mention" => Self::Mention,
            _ => Self::All,
        }
    }
}

pub struct NotificationContext<'a> {
    pub post: &'a Post,
    pub current_user: &'a MattermostUser,
    pub member: Option<&'a ChannelMember>,
    pub channel_type: &'a str,
    pub own_status: Option<&'a str>,
    pub mentions: &'a [String],
    pub followers: &'a [String],
    pub crt_enabled: bool,
    pub window_is_active: bool,
    pub active_channel_id: Option<&'a str>,
    pub active_thread_root_id: Option<&'a str>,
}

fn value_is_truthy(val: Option<&serde_json::Value>) -> bool {
    match val {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => s.trim().eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn prop_is_true(props: &serde_json::Value, key: &str) -> bool {
    value_is_truthy(props.get(key))
}

fn is_user_added_system_message(post: &Post, current_user: &MattermostUser) -> bool {
    if !matches!(
        post.post_type.as_str(),
        "system_add_to_channel" | "system_add_to_team"
    ) {
        return false;
    }
    let added_id = post
        .props
        .get("addedUserId")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !added_id.is_empty() && added_id == current_user.id {
        return true;
    }
    let added_username = post
        .props
        .get("addedUsername")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    !added_username.is_empty() && added_username == current_user.username
}

fn is_notification_suppressed(post: &Post) -> bool {
    prop_is_true(&post.props, "suppress_notifications")
        || prop_is_true(&post.props, "silent")
        || value_is_truthy(
            post.props
                .get("notifications")
                .and_then(|n| n.get("silent")),
        )
}

fn gm_post_matches_user_mentions(
    post: &Post,
    user: &MattermostUser,
    ignore_channel_mentions: bool,
) -> bool {
    if matches_user_mentions(&post.message, user, ignore_channel_mentions) {
        return true;
    }
    let Some(attachments) = post.props.get("attachments").and_then(|v| v.as_array()) else {
        return false;
    };
    for att in attachments {
        for key in ["text", "pretext", "fallback", "title"] {
            if let Some(s) = att.get(key).and_then(|v| v.as_str())
                && matches_user_mentions(s, user, ignore_channel_mentions)
            {
                return true;
            }
        }
        if let Some(fields) = att.get("fields").and_then(|v| v.as_array()) {
            for field in fields {
                for key in ["title", "value"] {
                    if let Some(s) = field.get(key).and_then(|v| v.as_str())
                        && matches_user_mentions(s, user, ignore_channel_mentions)
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Pure port of Mattermost web app's `shouldSkipNotification` (13 checks in exact order).
pub fn should_skip_notification(ctx: &NotificationContext<'_>) -> NotificationDecision {
    // 1. Own post (unless from_webhook).
    if ctx.post.user_id == ctx.current_user.id && !ctx.post.is_from_webhook() {
        return NotificationDecision::Skip(SkipReason::OwnPost);
    }

    // 2. System message that isn't "you were added".
    if ctx.post.is_system() && !is_user_added_system_message(ctx.post, ctx.current_user) {
        return NotificationDecision::Skip(SkipReason::SystemMessage);
    }

    // 3. Silent / notification-suppressed post.
    if is_notification_suppressed(ctx.post) {
        return NotificationDecision::Skip(SkipReason::SilentNotification);
    }

    // 4. Missing channel membership.
    let Some(member) = ctx.member else {
        return NotificationDecision::Skip(SkipReason::NoMember);
    };

    // 5. post.props.force_notification short-circuits all remaining checks.
    if prop_is_true(&ctx.post.props, "force_notification") {
        return NotificationDecision::Notify;
    }

    // 6. Muted channel (mark_unread == "mention").
    if member
        .notify_props
        .mark_unread
        .trim()
        .eq_ignore_ascii_case("mention")
    {
        return NotificationDecision::Skip(SkipReason::ChannelMuted);
    }

    // 7. Own Mattermost status is dnd or ooo.
    if matches!(
        ctx.own_status
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref(),
        Some("dnd" | "ooo")
    ) {
        return NotificationDecision::Skip(SkipReason::UserStatus);
    }

    // 8. Resolve effective Notification Level.
    let channel_desktop = member.notify_props.desktop.trim();
    let user_desktop = ctx
        .current_user
        .notify_props
        .get("desktop")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("all");
    let effective_raw =
        if channel_desktop.is_empty() || channel_desktop.eq_ignore_ascii_case("default") {
            if ctx.channel_type == "G" && user_desktop.eq_ignore_ascii_case("mention") {
                "all"
            } else {
                user_desktop
            }
        } else {
            channel_desktop
        };
    let level = NotifyLevel::from_str_or_all(effective_raw);

    // 9. Effective level none.
    if level == NotifyLevel::None {
        return NotificationDecision::Skip(SkipReason::NotifyLevelNone);
    }

    // 10. Group Message + mention: client-side keyword matching over message + attachment text/fields.
    if ctx.channel_type == "G" && level == NotifyLevel::Mention {
        let ignore_channel_mentions = member
            .notify_props
            .ignore_channel_mentions
            .trim()
            .eq_ignore_ascii_case("on");
        if !gm_post_matches_user_mentions(ctx.post, ctx.current_user, ignore_channel_mentions) {
            return NotificationDecision::Skip(SkipReason::NotExplicitlyMentioned);
        }
    } else if level == NotifyLevel::Mention
        && ctx.channel_type != "D"
        && !ctx.mentions.iter().any(|id| id == &ctx.current_user.id)
    {
        // 11. Else if level mention, current user ID not in mentions, and channel is not a DM.
        return NotificationDecision::Skip(SkipReason::NotMentioned);
    }

    // 12. CRT reply at level all and current user ID not in followers.
    if ctx.crt_enabled
        && !ctx.post.root_id.is_empty()
        && level == NotifyLevel::All
        && !ctx.followers.iter().any(|id| id == &ctx.current_user.id)
    {
        return NotificationDecision::Skip(SkipReason::NotFollowingThread);
    }

    // 13. Window/view focus check.
    if ctx.window_is_active {
        if ctx.crt_enabled && !ctx.post.root_id.is_empty() {
            if ctx.active_channel_id == Some(ctx.post.channel_id.as_str())
                && ctx.active_thread_root_id == Some(ctx.post.root_id.as_str())
            {
                return NotificationDecision::Skip(SkipReason::ThreadIsOpen);
            }
        } else if ctx.active_channel_id == Some(ctx.post.channel_id.as_str()) {
            return NotificationDecision::Skip(SkipReason::ChannelIsOpen);
        }
    }

    NotificationDecision::Notify
}

pub fn is_desktop_sound_enabled(member: Option<&ChannelMember>, user: &MattermostUser) -> bool {
    if let Some(ch_sound) = member.map(|m| m.notify_props.desktop_sound.trim()) {
        if ch_sound.eq_ignore_ascii_case("on") {
            return true;
        }
        if ch_sound.eq_ignore_ascii_case("off") {
            return false;
        }
    }
    !user
        .notify_props
        .get("desktop_sound")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("false"))
}

pub fn get_desktop_notification_sound(
    member: Option<&ChannelMember>,
    user: &MattermostUser,
) -> NotificationSound {
    if let Some(ch_sound) = member
        .map(|m| m.notify_props.desktop_notification_sound.trim())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
    {
        return NotificationSound::from_str_or_default(ch_sound);
    }
    if let Some(user_sound) = user
        .notify_props
        .get("desktop_notification_sound")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
    {
        return NotificationSound::from_str_or_default(user_sound);
    }
    NotificationSound::Bing
}

pub fn parse_gnome_show_banners(output: &str) -> bool {
    output.trim().eq_ignore_ascii_case("false")
}

pub fn is_gnome_desktop_env(
    xdg_current_desktop: Option<&str>,
    desktop_session: Option<&str>,
) -> bool {
    let xdg = xdg_current_desktop.is_some_and(|v| v.to_ascii_lowercase().contains("gnome"));
    let session = desktop_session.is_some_and(|v| v.to_ascii_lowercase().contains("gnome"));
    xdg || session
}

#[cfg(target_os = "linux")]
pub fn is_os_dnd_active() -> bool {
    let xdg = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let session = std::env::var("DESKTOP_SESSION").ok();
    if !is_gnome_desktop_env(xdg.as_deref(), session.as_deref()) {
        return false;
    }
    let Ok(output) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.notifications", "show-banners"])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_gnome_show_banners(&stdout)
}

#[cfg(not(target_os = "linux"))]
pub fn is_os_dnd_active() -> bool {
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedNotification {
    pub title: String,
    pub body: String,
}

fn extract_attachment_summary(post: &Post) -> Option<String> {
    let attachments = post.props.get("attachments")?.as_array()?;
    for att in attachments {
        for key in ["fallback", "pretext", "text", "title"] {
            if let Some(text) = att
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(text.to_string());
            }
        }
    }
    None
}

pub fn notification_server_label(
    configured_server_count: usize,
    server_display_name: &str,
) -> &str {
    if configured_server_count > 1 {
        server_display_name.trim()
    } else {
        ""
    }
}

pub fn format_notification(
    server_name: &str,
    channel_display_name: &str,
    channel_type: &str,
    sender_name: &str,
    post: &Post,
) -> FormattedNotification {
    let channel_label = if channel_type == "D" {
        "Direct Message"
    } else {
        let trimmed = channel_display_name.trim();
        if trimmed.is_empty() {
            "Channel"
        } else {
            trimmed
        }
    };
    let server_trimmed = server_name.trim();
    let title = if server_trimmed.is_empty() {
        channel_label.to_string()
    } else {
        format!("{server_trimmed}: {channel_label}")
    };

    let sender = sender_name.trim().trim_start_matches('@');
    let sender_label = if sender.is_empty() { "someone" } else { sender };
    let message_text = {
        let trimmed = post.message.trim();
        if !trimmed.is_empty() {
            trimmed.to_string()
        } else if let Some(att) = extract_attachment_summary(post) {
            att
        } else if !post.file_ids.is_empty() {
            if post.file_ids.len() == 1 {
                "uploaded a file".to_string()
            } else {
                format!("uploaded {} files", post.file_ids.len())
            }
        } else {
            "sent a message".to_string()
        }
    };

    let body = format!("@{sender_label}: {message_text}");
    FormattedNotification { title, body }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationClickTarget {
    pub server_id: String,
    pub team_id: String,
    pub channel_id: String,
    pub root_post_id: Option<String>,
}

fn dispatch_desktop_notification_on_thread(
    dnd_check: impl FnOnce() -> bool + Send + 'static,
    on_allowed: impl FnOnce() + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        if dnd_check() {
            return;
        }
        on_allowed();
    })
}

pub fn send_desktop_notification(
    formatted: FormattedNotification,
    sound_enabled: bool,
    sound: NotificationSound,
    click_target: NotificationClickTarget,
    click_tx: crate::wake_channel::Sender<NotificationClickTarget>,
) {
    dispatch_desktop_notification_on_thread(is_os_dnd_active, move || {
        if sound_enabled {
            crate::sound::play_notification_sound_throttled(sound);
        }

        let mut notification = notify_rust::Notification::new();
        notification
            .summary(&formatted.title)
            .body(&formatted.body)
            .appname("ChotaMatter")
            .action("default", "Open");

        #[cfg(all(unix, not(target_os = "macos")))]
        if sound_enabled {
            notification.hint(notify_rust::Hint::SuppressSound(true));
        }

        if let Ok(handle) = notification.show() {
            handle.wait_for_action(|action| {
                if action != "__closed" {
                    let _ = click_tx.send(click_target);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn base_user() -> MattermostUser {
        let mut notify_props = HashMap::new();
        notify_props.insert("desktop".to_string(), "all".to_string());
        notify_props.insert("desktop_sound".to_string(), "true".to_string());
        notify_props.insert("channel".to_string(), "true".to_string());
        MattermostUser {
            id: "user-1".to_string(),
            username: "alice".to_string(),
            first_name: "Alice".to_string(),
            notify_props,
            ..Default::default()
        }
    }

    fn base_member() -> ChannelMember {
        ChannelMember {
            channel_id: "ch-1".to_string(),
            user_id: "user-1".to_string(),
            ..Default::default()
        }
    }

    fn base_post() -> Post {
        Post {
            id: "post-1".to_string(),
            user_id: "user-2".to_string(),
            channel_id: "ch-1".to_string(),
            message: "hello team".to_string(),
            ..Default::default()
        }
    }

    fn ctx<'a>(
        post: &'a Post,
        user: &'a MattermostUser,
        member: Option<&'a ChannelMember>,
    ) -> NotificationContext<'a> {
        NotificationContext {
            post,
            current_user: user,
            member,
            channel_type: "O",
            own_status: Some("online"),
            mentions: &[],
            followers: &[],
            crt_enabled: false,
            window_is_active: false,
            active_channel_id: None,
            active_thread_root_id: None,
        }
    }

    #[test]
    fn skips_own_post_unless_from_webhook() {
        let user = base_user();
        let member = base_member();
        let mut post = base_post();
        post.user_id = user.id.clone();

        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Skip(SkipReason::OwnPost)
        );

        post.props = serde_json::json!({ "from_webhook": "true" });
        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Notify
        );
    }

    #[test]
    fn skips_system_message_except_when_current_user_added() {
        let user = base_user();
        let member = base_member();
        let mut post = base_post();
        post.post_type = "system_join_channel".to_string();

        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Skip(SkipReason::SystemMessage)
        );

        post.post_type = "system_add_to_channel".to_string();
        post.props = serde_json::json!({ "addedUserId": "user-2" });
        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Skip(SkipReason::SystemMessage)
        );

        post.props = serde_json::json!({ "addedUserId": "user-1" });
        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Notify
        );
    }

    #[test]
    fn skips_silent_notification_and_missing_member() {
        let user = base_user();
        let member = base_member();
        let mut post = base_post();
        post.props = serde_json::json!({ "suppress_notifications": true });

        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Skip(SkipReason::SilentNotification)
        );

        post.props = serde_json::Value::Null;
        assert_eq!(
            should_skip_notification(&ctx(&post, &user, None)),
            NotificationDecision::Skip(SkipReason::NoMember)
        );
    }

    #[test]
    fn force_notification_short_circuits_muted_dnd_none_and_focus() {
        let mut user = base_user();
        user.notify_props
            .insert("desktop".to_string(), "none".to_string());
        let mut member = base_member();
        member.notify_props.mark_unread = "mention".to_string();
        let mut post = base_post();
        post.props = serde_json::json!({ "force_notification": true });

        let mut c = ctx(&post, &user, Some(&member));
        c.own_status = Some("dnd");
        c.window_is_active = true;
        c.active_channel_id = Some("ch-1");
        assert_eq!(should_skip_notification(&c), NotificationDecision::Notify);
    }

    #[test]
    fn skips_muted_channel_and_dnd_or_ooo_status_but_allows_away() {
        let user = base_user();
        let mut member = base_member();
        member.notify_props.mark_unread = "mention".to_string();
        let post = base_post();

        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Skip(SkipReason::ChannelMuted)
        );

        member.notify_props.mark_unread = "all".to_string();
        let mut c = ctx(&post, &user, Some(&member));
        c.own_status = Some("dnd");
        assert_eq!(
            should_skip_notification(&c),
            NotificationDecision::Skip(SkipReason::UserStatus)
        );

        c.own_status = Some("ooo");
        assert_eq!(
            should_skip_notification(&c),
            NotificationDecision::Skip(SkipReason::UserStatus)
        );

        c.own_status = Some("away");
        assert_eq!(should_skip_notification(&c), NotificationDecision::Notify);
    }

    #[test]
    fn channel_notify_props_overrides_user_and_gm_special_case_applies() {
        let mut user = base_user();
        user.notify_props
            .insert("desktop".to_string(), "mention".to_string());
        let mut member = base_member();
        let post = base_post();

        // Channel default + user mention on regular channel -> mention -> NotMentioned.
        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Skip(SkipReason::NotMentioned)
        );

        // Channel override "all" wins over user "mention".
        member.notify_props.desktop = "all".to_string();
        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Notify
        );

        // Channel override "none" -> NotifyLevelNone.
        member.notify_props.desktop = "none".to_string();
        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Skip(SkipReason::NotifyLevelNone)
        );

        // GM special case: GM + channel "default" + user "mention" -> treated as "all".
        member.notify_props.desktop = "default".to_string();
        let mut gm_ctx = ctx(&post, &user, Some(&member));
        gm_ctx.channel_type = "G";
        assert_eq!(
            should_skip_notification(&gm_ctx),
            NotificationDecision::Notify
        );
    }

    #[test]
    fn gm_explicit_mention_level_uses_keyword_matching_and_attachment_fields() {
        let mut user = base_user();
        user.notify_props
            .insert("mention_keys".to_string(), "deploy".to_string());
        let mut member = base_member();
        member.notify_props.desktop = "mention".to_string();
        member.notify_props.ignore_channel_mentions = "on".to_string();

        // @channel is ignored because ignore_channel_mentions == "on".
        let mut post = base_post();
        post.message = "hey @channel check this".to_string();
        let mut gm_ctx = ctx(&post, &user, Some(&member));
        gm_ctx.channel_type = "G";
        assert_eq!(
            should_skip_notification(&gm_ctx),
            NotificationDecision::Skip(SkipReason::NotExplicitlyMentioned)
        );

        // Attachment field matches "deploy".
        post.message = String::new();
        post.props = serde_json::json!({
            "attachments": [{
                "fields": [{ "title": "Status", "value": "ready to deploy" }]
            }]
        });
        assert_eq!(
            should_skip_notification(&ctx(&post, &user, Some(&member))),
            NotificationDecision::Skip(SkipReason::NotMentioned)
        );
        let mut gm_ctx = ctx(&post, &user, Some(&member));
        gm_ctx.channel_type = "G";
        assert_eq!(
            should_skip_notification(&gm_ctx),
            NotificationDecision::Notify
        );
    }

    #[test]
    fn dm_always_passes_at_mention_level_and_mentions_pass_on_regular_channels() {
        let mut user = base_user();
        user.notify_props
            .insert("desktop".to_string(), "mention".to_string());
        let member = base_member();
        let post = base_post();

        let mut dm_ctx = ctx(&post, &user, Some(&member));
        dm_ctx.channel_type = "D";
        assert_eq!(
            should_skip_notification(&dm_ctx),
            NotificationDecision::Notify
        );

        let mentions = vec!["user-1".to_string()];
        let mut mention_ctx = ctx(&post, &user, Some(&member));
        mention_ctx.mentions = &mentions;
        assert_eq!(
            should_skip_notification(&mention_ctx),
            NotificationDecision::Notify
        );
    }

    #[test]
    fn crt_reply_at_level_all_requires_follower_and_checks_thread_focus() {
        let user = base_user();
        let member = base_member();
        let mut post = base_post();
        post.root_id = "root-1".to_string();

        let mut c = ctx(&post, &user, Some(&member));
        c.crt_enabled = true;
        assert_eq!(
            should_skip_notification(&c),
            NotificationDecision::Skip(SkipReason::NotFollowingThread)
        );

        let followers = vec!["user-1".to_string()];
        c.followers = &followers;
        c.window_is_active = true;
        c.active_channel_id = Some("ch-1");
        // Viewing channel, not the thread -> still notifies!
        assert_eq!(should_skip_notification(&c), NotificationDecision::Notify);

        // Viewing the exact thread -> ThreadIsOpen.
        c.active_thread_root_id = Some("root-1");
        assert_eq!(
            should_skip_notification(&c),
            NotificationDecision::Skip(SkipReason::ThreadIsOpen)
        );

        // Non-CRT reply while viewing channel -> ChannelIsOpen.
        c.crt_enabled = false;
        assert_eq!(
            should_skip_notification(&c),
            NotificationDecision::Skip(SkipReason::ChannelIsOpen)
        );
    }

    #[test]
    fn desktop_sound_enabled_resolves_channel_override_then_user_then_true() {
        let mut user = MattermostUser::default();
        assert!(is_desktop_sound_enabled(None, &user));

        user.notify_props
            .insert("desktop_sound".to_string(), "false".to_string());
        assert!(!is_desktop_sound_enabled(None, &user));

        let mut member = base_member();
        member.notify_props.desktop_sound = "on".to_string();
        assert!(is_desktop_sound_enabled(Some(&member), &user));

        user.notify_props
            .insert("desktop_sound".to_string(), "true".to_string());
        member.notify_props.desktop_sound = "off".to_string();
        assert!(!is_desktop_sound_enabled(Some(&member), &user));

        member.notify_props.desktop_sound = "default".to_string();
        assert!(is_desktop_sound_enabled(Some(&member), &user));
    }

    #[test]
    fn desktop_notification_sound_resolves_channel_then_user_then_bing() {
        let mut user = MattermostUser::default();
        assert_eq!(
            get_desktop_notification_sound(None, &user),
            NotificationSound::Bing
        );

        user.notify_props.insert(
            "desktop_notification_sound".to_string(),
            "Ripple".to_string(),
        );
        assert_eq!(
            get_desktop_notification_sound(None, &user),
            NotificationSound::Ripple
        );

        let mut member = base_member();
        member.notify_props.desktop_notification_sound = "Crackle".to_string();
        assert_eq!(
            get_desktop_notification_sound(Some(&member), &user),
            NotificationSound::Crackle
        );

        member.notify_props.desktop_notification_sound = "default".to_string();
        assert_eq!(
            get_desktop_notification_sound(Some(&member), &user),
            NotificationSound::Ripple
        );
    }

    #[test]
    fn gnome_show_banners_parser_and_desktop_env_detection() {
        assert!(parse_gnome_show_banners("false\n"));
        assert!(parse_gnome_show_banners("false"));
        assert!(!parse_gnome_show_banners("true\n"));
        assert!(!parse_gnome_show_banners(""));
        assert!(!parse_gnome_show_banners("unexpected"));

        assert!(is_gnome_desktop_env(Some("ubuntu:GNOME"), None));
        assert!(is_gnome_desktop_env(Some("GNOME"), None));
        assert!(is_gnome_desktop_env(None, Some("gnome")));
        assert!(!is_gnome_desktop_env(Some("KDE"), Some("plasma")));
        assert!(!is_gnome_desktop_env(Some("sway"), None));
        assert!(!is_gnome_desktop_env(None, None));
    }

    #[test]
    fn formats_channel_dm_gm_and_attachment_notifications() {
        let post = base_post();
        assert_eq!(
            format_notification("Acme", "Town Square", "O", "@bob", &post),
            FormattedNotification {
                title: "Acme: Town Square".to_string(),
                body: "@bob: hello team".to_string(),
            }
        );

        assert_eq!(
            format_notification("Acme", "bob", "D", "bob", &post),
            FormattedNotification {
                title: "Acme: Direct Message".to_string(),
                body: "@bob: hello team".to_string(),
            }
        );

        assert_eq!(
            format_notification("Acme", "bob, carol", "G", "bob", &post),
            FormattedNotification {
                title: "Acme: bob, carol".to_string(),
                body: "@bob: hello team".to_string(),
            }
        );

        let mut att_post = base_post();
        att_post.message = String::new();
        att_post.props = serde_json::json!({
            "attachments": [{ "fallback": "Build #42 failed" }]
        });
        assert_eq!(
            format_notification("Acme", "Deploys", "P", "ci-bot", &att_post),
            FormattedNotification {
                title: "Acme: Deploys".to_string(),
                body: "@ci-bot: Build #42 failed".to_string(),
            }
        );

        let mut file_post = base_post();
        file_post.message = String::new();
        file_post.file_ids = vec!["f1".to_string(), "f2".to_string()];
        assert_eq!(
            format_notification("Acme", "Design", "O", "carol", &file_post),
            FormattedNotification {
                title: "Acme: Design".to_string(),
                body: "@carol: uploaded 2 files".to_string(),
            }
        );
    }

    #[test]
    fn dispatch_desktop_notification_runs_dnd_check_off_caller_thread() {
        use std::sync::mpsc;
        use std::time::Duration;

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (allowed_tx, allowed_rx) = mpsc::channel();

        let handle = super::dispatch_desktop_notification_on_thread(
            move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(2));
                false
            },
            move || {
                let _ = allowed_tx.send(());
            },
        );

        // Caller returned before DND check was released; now unblock it.
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        release_tx.send(()).unwrap();
        allowed_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let _ = handle.join();
    }

    #[test]
    fn multi_server_notification_includes_server_name_only_when_more_than_one_configured() {
        let post = base_post();

        let single_server_label = notification_server_label(1, "Work");
        assert_eq!(
            format_notification(single_server_label, "Town Square", "O", "@bob", &post),
            FormattedNotification {
                title: "Town Square".to_string(),
                body: "@bob: hello team".to_string(),
            }
        );

        let multi_server_label = notification_server_label(2, "Work");
        assert_eq!(
            format_notification(multi_server_label, "Town Square", "O", "@bob", &post),
            FormattedNotification {
                title: "Work: Town Square".to_string(),
                body: "@bob: hello team".to_string(),
            }
        );

        let target = NotificationClickTarget {
            server_id: "srv-2".to_string(),
            team_id: "t1".to_string(),
            channel_id: "c1".to_string(),
            root_post_id: Some("p1".to_string()),
        };
        assert_eq!(target.server_id, "srv-2");
    }
}
