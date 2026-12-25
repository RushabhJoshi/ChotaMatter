use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tungstenite::Message;
use tungstenite::stream::MaybeTlsStream;

use crate::mattermost::{MattermostUser, Post, Preference};
use crate::wake_channel::{self, Receiver, Sender};

const MAX_BACKOFF_SECS: u64 = 30;
const READ_TIMEOUT: Duration = Duration::from_millis(250);
const BACKOFF_POLL_STEP: Duration = Duration::from_millis(50);

pub struct WebSocketClientHandle {
    shutdown: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
}

impl WebSocketClientHandle {
    pub fn shutdown(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WebSocketClientHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn start_websocket_client(
    server_url: String,
    token: String,
) -> (WebSocketClientHandle, Receiver<WebSocketEvent>) {
    let (tx, rx) = wake_channel::channel();
    let shutdown = Arc::new(AtomicBool::new(false));
    let worker_shutdown = Arc::clone(&shutdown);

    let join_handle = thread::spawn(move || {
        run_websocket_loop(&server_url, &token, &tx, &worker_shutdown);
    });

    (
        WebSocketClientHandle {
            shutdown,
            join_handle: Some(join_handle),
        },
        rx,
    )
}

fn set_socket_read_timeout(socket: &tungstenite::WebSocket<MaybeTlsStream<std::net::TcpStream>>) {
    match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => {
            let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
        }
        MaybeTlsStream::Rustls(stream) => {
            let _ = stream.get_ref().set_read_timeout(Some(READ_TIMEOUT));
        }
        _ => {}
    }
}

fn sleep_with_shutdown(duration: Duration, shutdown: &AtomicBool) {
    let mut remaining = duration;
    while remaining > Duration::ZERO && !shutdown.load(Ordering::Acquire) {
        let step = remaining.min(BACKOFF_POLL_STEP);
        thread::sleep(step);
        remaining = remaining.saturating_sub(step);
    }
}

fn run_websocket_loop(
    server_url: &str,
    token: &str,
    tx: &Sender<WebSocketEvent>,
    shutdown: &AtomicBool,
) {
    let mut attempt: u32 = 0;
    let mut connection_id: Option<String> = None;
    let mut last_server_seq: Option<i64> = None;
    let mut client_seq: i64 = 1;

    while !shutdown.load(Ordering::Acquire) {
        let Ok(url) = websocket_url(server_url, connection_id.as_deref(), last_server_seq) else {
            break;
        };

        match tungstenite::connect(&url) {
            Ok((mut socket, _)) => {
                set_socket_read_timeout(&socket);

                let auth_payload = build_auth_challenge(client_seq, token);
                client_seq = client_seq.saturating_add(1);
                if socket.send(Message::Text(auth_payload.into())).is_err() {
                    let backoff = reconnect_backoff(attempt);
                    attempt = attempt.saturating_add(1);
                    sleep_with_shutdown(backoff, shutdown);
                    continue;
                }

                let mut disconnected_cleanly = false;
                while !shutdown.load(Ordering::Acquire) {
                    match socket.read() {
                        Ok(Message::Text(text)) => {
                            if let Ok(Some(parsed)) = parse_websocket_message(&text) {
                                if let Some(seq) = parsed.seq {
                                    last_server_seq = Some(seq);
                                }
                                match parsed.event {
                                    WebSocketEvent::Hello {
                                        connection_id: conn_id,
                                        ..
                                    } => {
                                        if !conn_id.is_empty() {
                                            connection_id = Some(conn_id.clone());
                                        }
                                        attempt = 0;
                                        if tx
                                            .send(WebSocketEvent::Hello {
                                                connection_id: conn_id,
                                            })
                                            .is_err()
                                        {
                                            let _ = socket.close(None);
                                            return;
                                        }
                                    }
                                    ev @ (WebSocketEvent::Posted(_)
                                    | WebSocketEvent::StatusChange { .. }
                                    | WebSocketEvent::UserUpdated(_)
                                    | WebSocketEvent::PreferenceChanged(_)
                                    | WebSocketEvent::PreferencesChanged(_)
                                    | WebSocketEvent::PreferencesDeleted(_)
                                    | WebSocketEvent::PostEdited(_)
                                    | WebSocketEvent::PostDeleted(_)
                                    | WebSocketEvent::ChannelViewed { .. }
                                    | WebSocketEvent::MultipleChannelsViewed
                                    | WebSocketEvent::ChannelMemberUpdated) => {
                                        if tx.send(ev).is_err() {
                                            let _ = socket.close(None);
                                            return;
                                        }
                                    }
                                    WebSocketEvent::Other => {}
                                }
                            }
                        }
                        Ok(Message::Close(_)) => {
                            disconnected_cleanly = true;
                            break;
                        }
                        Ok(_) => {}
                        Err(tungstenite::Error::Io(ref err))
                            if matches!(
                                err.kind(),
                                ErrorKind::WouldBlock | ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => break,
                    }
                }

                if shutdown.load(Ordering::Acquire) {
                    let _ = socket.close(None);
                    break;
                }

                if !disconnected_cleanly {
                    let backoff = reconnect_backoff(attempt);
                    attempt = attempt.saturating_add(1);
                    sleep_with_shutdown(backoff, shutdown);
                }
            }
            Err(_) => {
                // If resume failed, drop stale connection_id/seq so next attempt starts fresh.
                connection_id = None;
                last_server_seq = None;
                let backoff = reconnect_backoff(attempt);
                attempt = attempt.saturating_add(1);
                sleep_with_shutdown(backoff, shutdown);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct PostedEvent {
    pub post: Post,
    pub channel_type: String,
    pub channel_display_name: String,
    pub team_id: String,
    pub sender_name: String,
    pub mentions: Vec<String>,
    pub followers: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum WebSocketEvent {
    Hello { connection_id: String },
    Posted(PostedEvent),
    StatusChange { user_id: String, status: String },
    UserUpdated(MattermostUser),
    PreferenceChanged(Preference),
    PreferencesChanged(Vec<Preference>),
    PreferencesDeleted(Vec<Preference>),
    PostEdited(Post),
    PostDeleted(Post),
    ChannelViewed { channel_id: String },
    MultipleChannelsViewed,
    ChannelMemberUpdated,
    Other,
}

#[derive(Debug, Clone)]
pub struct ParsedWebSocketMessage {
    pub seq: Option<i64>,
    pub event: WebSocketEvent,
}

#[derive(Debug, serde::Deserialize)]
struct RawWebSocketEnvelope {
    #[serde(default)]
    event: Option<String>,
    #[serde(default)]
    seq: Option<i64>,
    #[serde(default)]
    data: serde_json::Value,
    #[serde(default)]
    broadcast: RawBroadcast,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawBroadcast {
    #[serde(default)]
    team_id: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawPostedData {
    #[serde(default)]
    post: String,
    #[serde(default)]
    channel_type: String,
    #[serde(default)]
    channel_display_name: String,
    #[serde(default)]
    team_id: String,
    #[serde(default)]
    sender_name: String,
    #[serde(default)]
    mentions: Option<String>,
    #[serde(default)]
    followers: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawHelloData {
    #[serde(default)]
    connection_id: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawStatusChangeData {
    #[serde(default)]
    user_id: String,
    #[serde(default)]
    status: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawUserUpdatedData {
    user: MattermostUser,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawPreferenceChangedData {
    #[serde(default)]
    preference: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawPreferencesBatchData {
    #[serde(default)]
    preferences: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawPostEventData {
    #[serde(default)]
    post: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawChannelViewedData {
    #[serde(default)]
    channel_id: String,
}

fn parse_preferences_batch_data(
    event_name: &str,
    data: serde_json::Value,
) -> Result<Vec<Preference>, String> {
    let raw: RawPreferencesBatchData = serde_json::from_value(data)
        .map_err(|err| format!("Invalid {event_name} payload: {err}"))?;
    serde_json::from_str(&raw.preferences)
        .map_err(|err| format!("Invalid {event_name}.preferences JSON: {err}"))
}

fn parse_post_event_data(event_name: &str, data: serde_json::Value) -> Result<Post, String> {
    let raw: RawPostEventData = serde_json::from_value(data)
        .map_err(|err| format!("Invalid {event_name} payload: {err}"))?;
    let post: Post = serde_json::from_str(&raw.post)
        .map_err(|err| format!("Invalid {event_name}.post JSON: {err}"))?;
    if post.id.is_empty() {
        return Err(format!("Invalid {event_name} payload: missing post id"));
    }
    Ok(post)
}

fn parse_json_string_list(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

pub fn parse_websocket_message(raw: &str) -> Result<Option<ParsedWebSocketMessage>, String> {
    let envelope: RawWebSocketEnvelope =
        serde_json::from_str(raw).map_err(|err| format!("Invalid WebSocket JSON: {err}"))?;
    let Some(event_name) = envelope.event.as_deref() else {
        return Ok(None);
    };

    let event = match event_name {
        "hello" => {
            let hello: RawHelloData = serde_json::from_value(envelope.data)
                .map_err(|err| format!("Invalid hello payload: {err}"))?;
            WebSocketEvent::Hello {
                connection_id: hello.connection_id,
            }
        }
        "posted" => {
            let posted: RawPostedData = serde_json::from_value(envelope.data)
                .map_err(|err| format!("Invalid posted payload: {err}"))?;
            let post: Post = serde_json::from_str(&posted.post)
                .map_err(|err| format!("Invalid posted.post JSON: {err}"))?;
            let team_id = if posted.team_id.is_empty() {
                envelope.broadcast.team_id
            } else {
                posted.team_id
            };
            WebSocketEvent::Posted(PostedEvent {
                post,
                channel_type: posted.channel_type,
                channel_display_name: posted.channel_display_name,
                team_id,
                sender_name: posted.sender_name,
                mentions: parse_json_string_list(posted.mentions.as_deref()),
                followers: parse_json_string_list(posted.followers.as_deref()),
            })
        }
        "status_change" => {
            let status: RawStatusChangeData = serde_json::from_value(envelope.data)
                .map_err(|err| format!("Invalid status_change payload: {err}"))?;
            WebSocketEvent::StatusChange {
                user_id: status.user_id,
                status: status.status,
            }
        }
        "user_updated" => {
            let updated: RawUserUpdatedData = serde_json::from_value(envelope.data)
                .map_err(|err| format!("Invalid user_updated payload: {err}"))?;
            WebSocketEvent::UserUpdated(updated.user)
        }
        "preference_changed" => {
            let raw: RawPreferenceChangedData = serde_json::from_value(envelope.data)
                .map_err(|err| format!("Invalid preference_changed payload: {err}"))?;
            let pref: Preference = serde_json::from_str(&raw.preference)
                .map_err(|err| format!("Invalid preference_changed.preference JSON: {err}"))?;
            if pref.category.is_empty() && pref.name.is_empty() {
                return Err("Invalid preference_changed payload: empty category and name".into());
            }
            WebSocketEvent::PreferenceChanged(pref)
        }
        "preferences_changed" => WebSocketEvent::PreferencesChanged(parse_preferences_batch_data(
            "preferences_changed",
            envelope.data,
        )?),
        "preferences_deleted" => WebSocketEvent::PreferencesDeleted(parse_preferences_batch_data(
            "preferences_deleted",
            envelope.data,
        )?),
        "post_edited" => {
            WebSocketEvent::PostEdited(parse_post_event_data("post_edited", envelope.data)?)
        }
        "post_deleted" => {
            WebSocketEvent::PostDeleted(parse_post_event_data("post_deleted", envelope.data)?)
        }
        "channel_viewed" => {
            let viewed: RawChannelViewedData =
                serde_json::from_value(envelope.data).unwrap_or_default();
            WebSocketEvent::ChannelViewed {
                channel_id: viewed.channel_id,
            }
        }
        "multiple_channels_viewed" => WebSocketEvent::MultipleChannelsViewed,
        "channel_member_updated" => WebSocketEvent::ChannelMemberUpdated,
        _ => WebSocketEvent::Other,
    };

    Ok(Some(ParsedWebSocketMessage {
        seq: envelope.seq,
        event,
    }))
}

pub fn websocket_url(
    server_url: &str,
    connection_id: Option<&str>,
    sequence_number: Option<i64>,
) -> Result<String, String> {
    let trimmed = server_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Server URL cannot be empty.".to_string());
    }

    let ws_base = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if trimmed.starts_with("wss://") || trimmed.starts_with("ws://") {
        trimmed.to_string()
    } else {
        return Err(format!("Unsupported server URL scheme: {trimmed}"));
    };

    let mut url = format!("{ws_base}/api/v4/websocket");
    if let (Some(conn_id), Some(seq)) = (connection_id.filter(|id| !id.is_empty()), sequence_number)
    {
        url.push_str(&format!("?connection_id={conn_id}&sequence_number={seq}"));
    }
    Ok(url)
}

pub fn reconnect_backoff(attempt: u32) -> Duration {
    let secs = 1u64
        .checked_shl(attempt.min(30))
        .unwrap_or(MAX_BACKOFF_SECS)
        .min(MAX_BACKOFF_SECS);
    Duration::from_secs(secs)
}

pub fn build_auth_challenge(seq: i64, token: &str) -> String {
    serde_json::json!({
        "seq": seq,
        "action": "authentication_challenge",
        "data": {
            "token": token,
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn websocket_url_converts_http_and_https_and_appends_resume_params() {
        assert_eq!(
            websocket_url("https://mm.example.com/", None, None).unwrap(),
            "wss://mm.example.com/api/v4/websocket"
        );
        assert_eq!(
            websocket_url("http://localhost:8065", None, None).unwrap(),
            "ws://localhost:8065/api/v4/websocket"
        );
        assert_eq!(
            websocket_url("https://mm.example.com/subpath", Some("conn-1"), Some(42)).unwrap(),
            "wss://mm.example.com/subpath/api/v4/websocket?connection_id=conn-1&sequence_number=42"
        );
        assert!(websocket_url("ftp://mm.example.com", None, None).is_err());
        assert!(websocket_url("   ", None, None).is_err());
    }

    #[test]
    fn reconnect_backoff_grows_exponentially_and_caps_at_max() {
        assert_eq!(reconnect_backoff(0), Duration::from_secs(1));
        assert_eq!(reconnect_backoff(1), Duration::from_secs(2));
        assert_eq!(reconnect_backoff(2), Duration::from_secs(4));
        assert_eq!(reconnect_backoff(3), Duration::from_secs(8));
        assert_eq!(reconnect_backoff(4), Duration::from_secs(16));
        assert_eq!(reconnect_backoff(5), Duration::from_secs(MAX_BACKOFF_SECS));
        assert_eq!(reconnect_backoff(20), Duration::from_secs(MAX_BACKOFF_SECS));
    }

    #[test]
    fn build_auth_challenge_formats_expected_mattermost_payload() {
        let raw = build_auth_challenge(1, "tok-secret");
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["seq"], 1);
        assert_eq!(parsed["action"], "authentication_challenge");
        assert_eq!(parsed["data"]["token"], "tok-secret");
    }

    #[test]
    fn parse_websocket_message_handles_posted_event_with_mentions_and_followers() {
        let raw = r#"{
            "event": "posted",
            "seq": 7,
            "broadcast": {
                "channel_id": "ch-1",
                "team_id": "team-broadcast"
            },
            "data": {
                "channel_display_name": "Town Square",
                "channel_type": "O",
                "team_id": "team-1",
                "sender_name": "@alice",
                "mentions": "[\"u-me\",\"u-other\"]",
                "followers": "[\"u-me\"]",
                "post": "{\"id\":\"post-1\",\"create_at\":1700000000000,\"user_id\":\"u-alice\",\"channel_id\":\"ch-1\",\"root_id\":\"root-1\",\"message\":\"Hello @me\"}"
            }
        }"#;

        let parsed = parse_websocket_message(raw).unwrap().unwrap();
        assert_eq!(parsed.seq, Some(7));
        match parsed.event {
            WebSocketEvent::Posted(ev) => {
                assert_eq!(ev.post.id, "post-1");
                assert_eq!(ev.post.channel_id, "ch-1");
                assert_eq!(ev.post.root_id, "root-1");
                assert_eq!(ev.post.message, "Hello @me");
                assert_eq!(ev.channel_type, "O");
                assert_eq!(ev.channel_display_name, "Town Square");
                assert_eq!(ev.team_id, "team-1");
                assert_eq!(ev.sender_name, "@alice");
                assert_eq!(ev.mentions, vec!["u-me", "u-other"]);
                assert_eq!(ev.followers, vec!["u-me"]);
            }
            other => panic!("expected Posted, got {other:?}"),
        }
    }

    #[test]
    fn parse_websocket_message_handles_posted_without_mentions_or_followers_and_falls_back_to_broadcast_team()
     {
        let raw = r#"{
            "event": "posted",
            "seq": 8,
            "broadcast": {
                "channel_id": "ch-dm",
                "team_id": "team-fallback"
            },
            "data": {
                "channel_display_name": "Alice",
                "channel_type": "D",
                "sender_name": "@alice",
                "post": "{\"id\":\"post-2\",\"user_id\":\"u-alice\",\"channel_id\":\"ch-dm\",\"message\":\"hi\"}"
            }
        }"#;

        let parsed = parse_websocket_message(raw).unwrap().unwrap();
        match parsed.event {
            WebSocketEvent::Posted(ev) => {
                assert_eq!(ev.post.id, "post-2");
                assert_eq!(ev.team_id, "team-fallback");
                assert!(ev.mentions.is_empty());
                assert!(ev.followers.is_empty());
            }
            other => panic!("expected Posted, got {other:?}"),
        }
    }

    #[test]
    fn parse_websocket_message_handles_hello_status_change_user_updated_and_ack() {
        let hello_raw = r#"{"event":"hello","seq":0,"data":{"connection_id":"conn-99","server_version":"9.5.0"}}"#;
        let hello = parse_websocket_message(hello_raw).unwrap().unwrap();
        assert_eq!(hello.seq, Some(0));
        match hello.event {
            WebSocketEvent::Hello { connection_id } => {
                assert_eq!(connection_id, "conn-99");
            }
            other => panic!("expected Hello, got {other:?}"),
        }

        let status_raw = r#"{"event":"status_change","seq":9,"data":{"user_id":"u-me","status":"dnd","manual":true}}"#;
        let status = parse_websocket_message(status_raw).unwrap().unwrap();
        assert_eq!(status.seq, Some(9));
        match status.event {
            WebSocketEvent::StatusChange { user_id, status } => {
                assert_eq!(user_id, "u-me");
                assert_eq!(status, "dnd");
            }
            other => panic!("expected StatusChange, got {other:?}"),
        }

        let user_raw = r#"{"event":"user_updated","seq":10,"data":{"user":{"id":"u-me","username":"me","notify_props":{"desktop":"none","mention_keys":"alert"}}}}"#;
        let user_ev = parse_websocket_message(user_raw).unwrap().unwrap();
        assert_eq!(user_ev.seq, Some(10));
        match user_ev.event {
            WebSocketEvent::UserUpdated(user) => {
                assert_eq!(user.id, "u-me");
                assert_eq!(user.username, "me");
                assert_eq!(
                    user.notify_props.get("desktop").map(String::as_str),
                    Some("none")
                );
                assert_eq!(
                    user.notify_props.get("mention_keys").map(String::as_str),
                    Some("alert")
                );
            }
            other => panic!("expected UserUpdated, got {other:?}"),
        }

        let ack_raw = r#"{"status":"OK","seq_reply":1}"#;
        assert!(parse_websocket_message(ack_raw).unwrap().is_none());
    }

    #[test]
    fn websocket_client_authenticates_receives_events_and_shuts_down_cleanly() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server_thread = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();

            let auth_msg = ws.read().unwrap();
            let auth_json: serde_json::Value =
                serde_json::from_str(auth_msg.to_text().unwrap()).unwrap();
            assert_eq!(auth_json["action"], "authentication_challenge");
            assert_eq!(auth_json["data"]["token"], "test-token");

            ws.send(Message::Text(
                r#"{"event":"hello","seq":0,"data":{"connection_id":"conn-loop","server_version":"9.0.0"}}"#
                    .into(),
            ))
            .unwrap();
            ws.send(Message::Text(
                r#"{"event":"posted","seq":1,"data":{"channel_type":"O","channel_display_name":"General","team_id":"t1","sender_name":"@bob","post":"{\"id\":\"p-ws-1\",\"channel_id\":\"c1\",\"user_id\":\"u-bob\",\"message\":\"hello from ws\"}"}}"#
                    .into(),
            ))
            .unwrap();
            ws.send(Message::Text(
                r#"{"event":"status_change","seq":2,"data":{"user_id":"u-me","status":"away"}}"#
                    .into(),
            ))
            .unwrap();

            // Wait briefly for client to close or drop
            let _ = ws.read();
        });

        let (mut handle, rx) =
            start_websocket_client(format!("http://{addr}"), "test-token".to_string());

        let ev1 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        match ev1 {
            WebSocketEvent::Posted(posted) => {
                assert_eq!(posted.post.id, "p-ws-1");
                assert_eq!(posted.post.message, "hello from ws");
            }
            other => panic!("expected Posted, got {other:?}"),
        }

        let ev2 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        match ev2 {
            WebSocketEvent::StatusChange { user_id, status } => {
                assert_eq!(user_id, "u-me");
                assert_eq!(status, "away");
            }
            other => panic!("expected StatusChange, got {other:?}"),
        }

        handle.shutdown();
        let _ = server_thread.join();
    }

    #[test]
    fn parse_websocket_message_handles_preference_events_and_malformed_payloads() {
        let single_raw = r#"{"event":"preference_changed","seq":11,"data":{"preference":"{\"user_id\":\"u-me\",\"category\":\"flagged_post\",\"name\":\"p-10\",\"value\":\"true\"}"}}"#;
        let single = parse_websocket_message(single_raw).unwrap().unwrap();
        assert_eq!(single.seq, Some(11));
        match single.event {
            WebSocketEvent::PreferenceChanged(pref) => {
                assert_eq!(pref.user_id, "u-me");
                assert_eq!(pref.category, "flagged_post");
                assert_eq!(pref.name, "p-10");
                assert_eq!(pref.value, "true");
            }
            other => panic!("expected PreferenceChanged, got {other:?}"),
        }

        let batch_raw = r#"{"event":"preferences_changed","seq":12,"data":{"preferences":"[{\"user_id\":\"u-me\",\"category\":\"flagged_post\",\"name\":\"p-11\",\"value\":\"true\"},{\"user_id\":\"u-me\",\"category\":\"display_settings\",\"name\":\"use_military_time\",\"value\":\"true\"}]"}}"#;
        let batch = parse_websocket_message(batch_raw).unwrap().unwrap();
        assert_eq!(batch.seq, Some(12));
        match batch.event {
            WebSocketEvent::PreferencesChanged(prefs) => {
                assert_eq!(prefs.len(), 2);
                assert_eq!(prefs[0].name, "p-11");
                assert_eq!(prefs[1].category, "display_settings");
            }
            other => panic!("expected PreferencesChanged, got {other:?}"),
        }

        let deleted_raw = r#"{"event":"preferences_deleted","seq":13,"data":{"preferences":"[{\"user_id\":\"u-me\",\"category\":\"flagged_post\",\"name\":\"p-10\",\"value\":\"true\"}]"}}"#;
        let deleted = parse_websocket_message(deleted_raw).unwrap().unwrap();
        assert_eq!(deleted.seq, Some(13));
        match deleted.event {
            WebSocketEvent::PreferencesDeleted(prefs) => {
                assert_eq!(prefs.len(), 1);
                assert_eq!(prefs[0].category, "flagged_post");
                assert_eq!(prefs[0].name, "p-10");
            }
            other => panic!("expected PreferencesDeleted, got {other:?}"),
        }

        // Malformed / partial preference payloads must fail gracefully (Err) without panicking.
        assert!(
            parse_websocket_message(r#"{"event":"preference_changed","seq":14,"data":{}}"#)
                .is_err()
        );
        assert!(
            parse_websocket_message(
                r#"{"event":"preference_changed","seq":15,"data":{"preference":"{bad-json"}}"#
            )
            .is_err()
        );
        assert!(
            parse_websocket_message(
                r#"{"event":"preference_changed","seq":16,"data":{"preference":"{}"}}"#
            )
            .is_err()
        );
        assert!(
            parse_websocket_message(r#"{"event":"preferences_changed","seq":17,"data":{}}"#)
                .is_err()
        );
        assert!(
            parse_websocket_message(
                r#"{"event":"preferences_deleted","seq":18,"data":{"preferences":"not-json"}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn parse_websocket_message_handles_post_edited_and_post_deleted_events() {
        let edited_raw = r#"{"event":"post_edited","seq":20,"data":{"post":"{\"id\":\"p-20\",\"channel_id\":\"c-1\",\"user_id\":\"u-1\",\"message\":\"updated body\",\"edit_at\":1700000100000}"}}"#;
        let edited = parse_websocket_message(edited_raw).unwrap().unwrap();
        assert_eq!(edited.seq, Some(20));
        match edited.event {
            WebSocketEvent::PostEdited(post) => {
                assert_eq!(post.id, "p-20");
                assert_eq!(post.channel_id, "c-1");
                assert_eq!(post.message, "updated body");
                assert_eq!(post.edit_at, 1_700_000_100_000);
            }
            other => panic!("expected PostEdited, got {other:?}"),
        }

        let deleted_raw = r#"{"event":"post_deleted","seq":21,"data":{"post":"{\"id\":\"p-21\",\"channel_id\":\"c-1\",\"delete_at\":1700000200000}"}}"#;
        let deleted = parse_websocket_message(deleted_raw).unwrap().unwrap();
        assert_eq!(deleted.seq, Some(21));
        match deleted.event {
            WebSocketEvent::PostDeleted(post) => {
                assert_eq!(post.id, "p-21");
                assert_eq!(post.channel_id, "c-1");
                assert_eq!(post.delete_at, 1_700_000_200_000);
            }
            other => panic!("expected PostDeleted, got {other:?}"),
        }

        // Malformed / partial post_edited & post_deleted payloads must fail gracefully.
        assert!(parse_websocket_message(r#"{"event":"post_edited","seq":22,"data":{}}"#).is_err());
        assert!(
            parse_websocket_message(r#"{"event":"post_edited","seq":23,"data":{"post":"{bad"}}"#)
                .is_err()
        );
        assert!(
            parse_websocket_message(r#"{"event":"post_edited","seq":24,"data":{"post":"{}"}}"#)
                .is_err()
        );
        assert!(parse_websocket_message(r#"{"event":"post_deleted","seq":25,"data":{}}"#).is_err());
        assert!(
            parse_websocket_message(r#"{"event":"post_deleted","seq":26,"data":{"post":"{}"}}"#)
                .is_err()
        );
    }

    #[test]
    fn parse_websocket_message_handles_custom_status_in_user_updated_and_preferences_changed() {
        let user_updated_raw = r#"{
            "event": "user_updated",
            "seq": 30,
            "data": {
                "user": {
                    "id": "u-me",
                    "username": "alice",
                    "props": {
                        "customStatus": "{\"emoji\":\"house\",\"text\":\"Working from home\",\"duration\":\"today\",\"expires_at\":\"2026-12-23T00:00:00Z\"}"
                    }
                }
            }
        }"#;
        let parsed_user = parse_websocket_message(user_updated_raw).unwrap().unwrap();
        match parsed_user.event {
            WebSocketEvent::UserUpdated(user) => {
                let now: jiff::Timestamp = "2026-12-22T12:00:00Z".parse().unwrap();
                let cs = crate::mattermost::parse_custom_status_from_user(&user, now).unwrap();
                assert_eq!(cs.emoji, "house");
                assert_eq!(cs.text, "Working from home");
                assert_eq!(cs.duration.as_deref(), Some("today"));
            }
            other => panic!("expected UserUpdated, got {other:?}"),
        }

        let prefs_raw = r#"{"event":"preferences_changed","seq":31,"data":{"preferences":"[{\"user_id\":\"u-me\",\"category\":\"custom_status\",\"name\":\"recent_custom_statuses\",\"value\":\"[{\\\"emoji\\\":\\\"house\\\",\\\"text\\\":\\\"Working from home\\\",\\\"duration\\\":\\\"today\\\"}]\"}]"}}"#;
        let parsed_prefs = parse_websocket_message(prefs_raw).unwrap().unwrap();
        match parsed_prefs.event {
            WebSocketEvent::PreferencesChanged(prefs) => {
                let recents = crate::mattermost::parse_recent_custom_statuses(&prefs);
                assert_eq!(recents.len(), 1);
                assert_eq!(recents[0].emoji, "house");
                assert_eq!(recents[0].text, "Working from home");
            }
            other => panic!("expected PreferencesChanged, got {other:?}"),
        }
    }

    #[test]
    fn parse_websocket_message_handles_unread_sync_events() {
        let viewed = parse_websocket_message(
            r#"{"event":"channel_viewed","seq":40,"data":{"channel_id":"c1"}}"#,
        )
        .unwrap()
        .unwrap();
        assert!(matches!(
            viewed.event,
            WebSocketEvent::ChannelViewed { ref channel_id } if channel_id == "c1"
        ));

        let multi_viewed = parse_websocket_message(
            r#"{"event":"multiple_channels_viewed","seq":41,"data":{"channel_times":{"c1":100,"c2":200}}}"#,
        )
        .unwrap()
        .unwrap();
        assert!(matches!(
            multi_viewed.event,
            WebSocketEvent::MultipleChannelsViewed
        ));

        let member_updated = parse_websocket_message(
            r#"{"event":"channel_member_updated","seq":42,"data":{"channelMember":"{}"}}"#,
        )
        .unwrap()
        .unwrap();
        assert!(matches!(
            member_updated.event,
            WebSocketEvent::ChannelMemberUpdated
        ));
    }
}
