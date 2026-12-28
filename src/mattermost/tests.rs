use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::mattermost::client::percent_encode_path_segment;
use crate::mattermost::sidebar::{build_sidebar_sections, calculate_unread};
use crate::mattermost::transport::test_support::InMemoryTransport;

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
        serde_json::from_str(r#"{"IsLicensed": null, "LockTeammateNameDisplay": null}"#).unwrap();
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
    let parsed: Vec<UserStatus> =
        serde_json::from_str(raw).expect("batch user statuses should parse");
    assert_eq!(parsed.len(), 5);
    assert_eq!(parsed[0].user_id, "u1");
    assert_eq!(parsed[0].status, "online");
    assert_eq!(parsed[1].user_id, "u2");
    assert_eq!(parsed[1].status, "away");
    assert_eq!(parsed[2].user_id, "u3");
    assert_eq!(parsed[2].status, "dnd");
    assert_eq!(parsed[3].user_id, "u4");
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
fn unreads_category_applies_dm_limit_before_extraction_and_filters_search_without_unread_only() {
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
    let all_items: Vec<&SidebarChannelItem> = after.iter().flat_map(|s| s.items.iter()).collect();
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
        serde_json::from_str(r#"{"IsLicensed": "true", "SkuShortName": "professional"}"#).unwrap();
    assert!(!license_pro.is_enterprise_or_sku_starter_free());

    let license_ent: ClientLicense =
        serde_json::from_str(r#"{"IsLicensed": "true", "SkuShortName": "enterprise"}"#).unwrap();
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
fn on_demand_channel_metadata_json_parsing() {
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
fn flagged_posts_newest_first_order_parsing() {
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
fn custom_status_payload_serialization() {
    let no_expiry = CustomStatus::new("speech_balloon", "Heads down", Some(String::new()), None);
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

fn sample_login(server_url: &str, token: Option<&str>, user_id: &str) -> LoginSuccess {
    LoginSuccess {
        user: sample_user(user_id, "alice", "Alice", "Smith"),
        token: token.map(str::to_string),
        server_url: server_url.to_string(),
    }
}

#[test]
fn login_validates_inputs_extracts_token_and_maps_error_statuses() {
    let transport = Arc::new(InMemoryTransport::new());
    let client = MattermostClient::with_transport(transport.clone());

    assert!(matches!(
        client.login("", "alice", "pw"),
        Err(MattermostError::InvalidInput(msg)) if msg == "Server URL is required."
    ));
    assert!(matches!(
        client.login("https://mm.example.com", "  ", "pw"),
        Err(MattermostError::InvalidInput(msg)) if msg == "Email or username is required."
    ));
    assert!(matches!(
        client.login("https://mm.example.com", "alice", ""),
        Err(MattermostError::InvalidInput(msg)) if msg == "Password is required."
    ));
    assert!(transport.requests().is_empty());

    // Token header extraction
    let t_header = Arc::new(
        InMemoryTransport::new().on_response(
            HttpMethod::Post,
            "/api/v4/users/login",
            HttpResponse::status(200)
                .with_header("Token", "hdr-tok-1")
                .with_body(r#"{"id":"u1","username":"alice"}"#),
        ),
    );
    let ok = MattermostClient::with_transport(t_header.clone())
        .login("https://mm.example.com/", "alice", "pw")
        .expect("login via Token header");
    assert_eq!(ok.token.as_deref(), Some("hdr-tok-1"));
    assert_eq!(ok.server_url, "https://mm.example.com");
    assert_eq!(
        t_header.requests()[0].header("Origin"),
        Some("https://mm.example.com")
    );
    assert_eq!(
        t_header.requests()[0].header("X-Requested-With"),
        Some("XMLHttpRequest")
    );

    // Multi-header Set-Cookie fallback
    let t_cookie = Arc::new(
        InMemoryTransport::new().on_response(
            HttpMethod::Post,
            "/api/v4/users/login",
            HttpResponse::status(200)
                .with_header("Set-Cookie", "OTHER=foo; Path=/")
                .with_header("Set-Cookie", "MMAUTHTOKEN=cookie-tok-2; HttpOnly; Path=/")
                .with_body(r#"{"id":"u1","username":"alice"}"#),
        ),
    );
    let ok_cookie = MattermostClient::with_transport(t_cookie)
        .login("https://mm.example.com", "alice", "pw")
        .expect("login via Set-Cookie");
    assert_eq!(ok_cookie.token.as_deref(), Some("cookie-tok-2"));

    // 401 -> Unauthorized, 500 -> HttpStatus with ApiErrorBody.message
    let t_err = Arc::new(InMemoryTransport::new().on_sequence(
        HttpMethod::Post,
        "/api/v4/users/login",
        vec![
                        Ok(HttpResponse::status(401)
                            .with_body(r#"{"message":"Enter a valid email or username."}"#)),
                        Ok(HttpResponse::status(403).with_body(r#"{"message":"Forbidden"}"#)),
                        Ok(HttpResponse::status(500).with_body(r#"{"message":"Database down"}"#)),
                    ],
    ));
    let c_err = MattermostClient::with_transport(t_err);
    let e401 = c_err.login("https://mm.example.com", "a", "b").unwrap_err();
    assert!(e401.is_unauthorized());
    assert_eq!(e401.to_string(), "Enter a valid email or username.");
    let e403 = c_err.login("https://mm.example.com", "a", "b").unwrap_err();
    assert!(e403.is_unauthorized());
    let e500 = c_err.login("https://mm.example.com", "a", "b").unwrap_err();
    assert!(!e500.is_unauthorized());
    assert_eq!(
        e500,
        MattermostError::HttpStatus {
            status: 500,
            message: "Database down".to_string(),
        }
    );
}

#[test]
fn restore_session_distinguishes_unauthorized_from_timeout() {
    let transport = Arc::new(InMemoryTransport::new().on_sequence(
        HttpMethod::Get,
        "/api/v4/users/me",
        vec![
            Ok(HttpResponse::status(200).with_body(r#"{"id":"u1","username":"alice"}"#)),
            Ok(HttpResponse::status(401).with_body(r#"{"message":"Session expired"}"#)),
            Ok(HttpResponse::status(403).with_body(r#"{"message":"Forbidden"}"#)),
            Err(TransportError::Timeout("timed out".to_string())),
        ],
    ));
    let client = MattermostClient::with_transport(transport.clone());

    // Empty token never hits the network.
    let empty = client
        .restore_session("https://mm.example.com", "   ")
        .unwrap_err();
    assert!(empty.is_unauthorized());
    assert!(transport.requests().is_empty());

    let ok = client
        .restore_session("https://mm.example.com/", "tok-1")
        .unwrap();
    assert_eq!(ok.user.id, "u1");
    assert_eq!(ok.token.as_deref(), Some("tok-1"));
    assert_eq!(ok.server_url, "https://mm.example.com");

    assert!(
        client
            .restore_session("https://mm.example.com", "tok-1")
            .unwrap_err()
            .is_unauthorized()
    );
    assert!(
        client
            .restore_session("https://mm.example.com", "tok-1")
            .unwrap_err()
            .is_unauthorized()
    );
    let timeout_err = client
        .restore_session("https://mm.example.com", "tok-1")
        .unwrap_err();
    assert!(!timeout_err.is_unauthorized());
    assert!(matches!(
        timeout_err,
        MattermostError::Transport(TransportError::Timeout(_))
    ));
}

#[test]
fn server_probe_enforces_timeout_and_classifies_http_and_tls_errors() {
    use crate::servers::{ProbeError, ServerProbe as _, ServerRemoteInfo};

    let ok_transport = Arc::new(
        InMemoryTransport::new()
            .on_json(
                HttpMethod::Get,
                "/api/v4/system/ping",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/config/client?format=old",
                200,
                &serde_json::json!({
                    "Version": "10.5.1",
                    "SiteName": "Engineering",
                    "SiteURL": "https://chat.example.com",
                    "HelpLink": "https://docs.example.com/help",
                    "ReportAProblemLink": "https://support.example.com/report"
                }),
            ),
    );
    let client = MattermostClient::with_transport(ok_transport.clone());
    assert_eq!(
        client.probe("https://chat.example.com/"),
        Ok(ServerRemoteInfo {
            server_version: "10.5.1".to_string(),
            site_name: "Engineering".to_string(),
            site_url: "https://chat.example.com".to_string(),
            help_link: "https://docs.example.com/help".to_string(),
            report_a_problem_link: "https://support.example.com/report".to_string(),
        })
    );
    let reqs = ok_transport.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].timeout, Some(Duration::from_secs(5)));
    assert_eq!(reqs[1].timeout, Some(Duration::from_secs(5)));

    // Non-object ping -> NotMattermost
    let non_obj = Arc::new(InMemoryTransport::new().on_response(
        HttpMethod::Get,
        "/api/v4/system/ping",
        HttpResponse::status(200).with_body("[]"),
    ));
    assert_eq!(
        MattermostClient::with_transport(non_obj).probe("https://chat.example.com"),
        Err(ProbeError::NotMattermost)
    );

    // 401 Basic Auth
    let basic = Arc::new(InMemoryTransport::new().on_response(
        HttpMethod::Get,
        "/api/v4/system/ping",
        HttpResponse::status(401).with_header("WWW-Authenticate", "Basic realm=\"MM\""),
    ));
    assert_eq!(
        MattermostClient::with_transport(basic).probe("https://chat.example.com"),
        Err(ProbeError::BasicAuthRequired)
    );

    // 403 Pre-auth
    let preauth = Arc::new(InMemoryTransport::new().on_response(
        HttpMethod::Get,
        "/api/v4/system/ping",
        HttpResponse::status(403).with_header("X-Reject-Reason", "pre-auth-required"),
    ));
    assert_eq!(
        MattermostClient::with_transport(preauth).probe("https://chat.example.com"),
        Err(ProbeError::PreAuthRequired)
    );

    // Client cert required
    let cert = Arc::new(InMemoryTransport::new().on_error(
        HttpMethod::Get,
        "/api/v4/system/ping",
        TransportError::Tls {
            kind: TlsFailureKind::ClientCertificateRequired,
            message: "certificate required".to_string(),
        },
    ));
    assert_eq!(
        MattermostClient::with_transport(cert).probe("https://chat.example.com"),
        Err(ProbeError::ClientCertRequired)
    );

    // Network error -> Unreachable
    let net = Arc::new(InMemoryTransport::new().on_error(
        HttpMethod::Get,
        "/api/v4/system/ping",
        TransportError::Network("connection refused".to_string()),
    ));
    assert!(matches!(
        MattermostClient::with_transport(net).probe("https://chat.example.com"),
        Err(ProbeError::Unreachable(msg)) if msg.contains("connection refused")
    ));
}

#[test]
fn teams_unreads_sends_auth_headers_and_maps_401_to_unauthorized() {
    let transport = Arc::new(InMemoryTransport::new().on_sequence(
            HttpMethod::Get,
            "/api/v4/users/me/teams/unread",
            vec![
                Ok(HttpResponse::status(200).with_body(
                    r#"[{"team_id":"t1","msg_count":2,"mention_count":1,"msg_count_root":1,"mention_count_root":0}]"#,
                )),
                Ok(HttpResponse::status(401).with_body(r#"{"message":"expired"}"#)),
            ],
        ));
    let client = MattermostClient::with_transport(transport.clone());
    let mm = client
        .session(&sample_login("https://mm.example.com", Some("tok-u"), "u1"))
        .unwrap();

    let unreads = mm.teams().unreads().expect("unreads should parse");
    assert_eq!(unreads.len(), 1);
    assert_eq!(unreads[0].team_id, "t1");
    assert_eq!(unreads[0].mention_count, 1);

    let err = mm.teams().unreads().unwrap_err();
    assert!(err.is_unauthorized());

    let req = &transport.requests()[0];
    assert_eq!(req.header("Authorization"), Some("Bearer tok-u"));
    assert_eq!(req.header("Origin"), Some("https://mm.example.com"));
    assert_eq!(req.header("X-Requested-With"), Some("XMLHttpRequest"));
}

#[test]
fn deactivate_account_aborts_on_step1_error_and_tolerates_step2_401() {
    // Step 1 fails -> step 2 is never called
    let t_fail = Arc::new(
        InMemoryTransport::new()
            .on_json(
                HttpMethod::Put,
                "/api/v4/users/u1/active",
                403,
                &serde_json::json!({"message": "permission denied"}),
            )
            .on_json(
                HttpMethod::Post,
                "/api/v4/users/u1/sessions/revoke/all",
                200,
                &serde_json::json!({"status": "OK"}),
            ),
    );
    let mm_fail = MattermostClient::with_transport(t_fail.clone())
        .session(&sample_login("https://mm.example.com", Some("tok"), "u1"))
        .unwrap();
    let err = mm_fail.me().deactivate_account().unwrap_err();
    assert!(err.is_unauthorized());
    assert_eq!(err.to_string(), "permission denied");
    assert_eq!(t_fail.requests().len(), 1);

    // Step 1 succeeds, step 2 returns 401 -> still succeeds
    let t_ok = Arc::new(
        InMemoryTransport::new()
            .on_json(
                HttpMethod::Put,
                "/api/v4/users/u1/active",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Post,
                "/api/v4/users/u1/sessions/revoke/all",
                401,
                &serde_json::json!({"message": "token invalidated"}),
            ),
    );
    let mm_ok = MattermostClient::with_transport(t_ok.clone())
        .session(&sample_login("https://mm.example.com", Some("tok"), "u1"))
        .unwrap();
    mm_ok.me().deactivate_account().expect("should succeed");
    let reqs = t_ok.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].method, HttpMethod::Put);
    assert_eq!(
        reqs[0].body.as_deref(),
        Some(br#"{"active":false}"#.as_slice())
    );
    assert_eq!(reqs[1].method, HttpMethod::Post);
    assert!(
        reqs[1]
            .url
            .ends_with("/api/v4/users/u1/sessions/revoke/all")
    );
}

#[test]
fn patch_notify_props_preserves_unknown_keys_via_read_modify_write() {
    let transport = Arc::new(
        InMemoryTransport::new()
            .on_json(
                HttpMethod::Get,
                "/api/v4/users/me",
                200,
                &serde_json::json!({
                    "id": "u1",
                    "username": "alice",
                    "notify_props": {
                        "desktop": "mention",
                        "calls_mobile_sound": "true",
                        "custom_plugin_key": "keep-me"
                    }
                }),
            )
            .on_json(
                HttpMethod::Put,
                "/api/v4/users/me/patch",
                200,
                &serde_json::json!({"id": "u1", "username": "alice"}),
            ),
    );
    let mm = MattermostClient::with_transport(transport.clone())
        .session(&sample_login("https://mm.example.com", Some("tok"), "u1"))
        .unwrap();
    mm.me()
        .patch_notify_props(&[("desktop".to_string(), "all".to_string())])
        .expect("patch_notify_props should succeed");

    let reqs = transport.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].method, HttpMethod::Get);
    let sent: serde_json::Value = serde_json::from_slice(reqs[1].body.as_deref().unwrap()).unwrap();
    assert_eq!(sent["notify_props"]["desktop"], "all");
    assert_eq!(sent["notify_props"]["calls_mobile_sound"], "true");
    assert_eq!(sent["notify_props"]["custom_plugin_key"], "keep-me");
}

#[test]
fn me_scope_validates_inputs_encodes_user_id_and_frames_profile_image_multipart() {
    let transport = Arc::new(
        InMemoryTransport::new()
            .on_json(
                HttpMethod::Post,
                "/api/v4/users/u%2F1%3Fx/image",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Delete,
                "/api/v4/users/u%2F1%3Fx/image",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Put,
                "/api/v4/users/u%2F1%3Fx/password",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/users/u%2F1%3Fx/sessions",
                200,
                &serde_json::json!([]),
            )
            .on_json(
                HttpMethod::Post,
                "/api/v4/users/u%2F1%3Fx/sessions/revoke",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/users/u%2F1%3Fx/audits",
                200,
                &serde_json::json!([]),
            )
            .on_json(
                HttpMethod::Put,
                "/api/v4/users/u%2F1%3Fx/status/custom",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Delete,
                "/api/v4/users/u%2F1%3Fx/status/custom",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Post,
                "/api/v4/users/u%2F1%3Fx/status/custom/recent/delete",
                200,
                &serde_json::json!({"status": "OK"}),
            )
            .on_json(
                HttpMethod::Post,
                "/api/v4/users/logout",
                200,
                &serde_json::json!({"status": "OK"}),
            ),
    );
    let mm = MattermostClient::with_transport(transport.clone())
        .session(&sample_login(
            "https://mm.example.com",
            Some("tok"),
            "u/1?x",
        ))
        .unwrap();

    assert!(matches!(
        mm.me().upload_profile_image("a.png", b""),
        Err(MattermostError::InvalidInput(_))
    ));
    assert!(matches!(
        mm.me().update_password(&UpdatePasswordRequest::default()),
        Err(MattermostError::InvalidInput(_))
    ));
    assert!(matches!(
        mm.me().revoke_session("  "),
        Err(MattermostError::InvalidInput(_))
    ));
    assert!(transport.requests().is_empty());

    mm.me().upload_profile_image("my\"pic.png", b"PNG").unwrap();
    let upload_req = &transport.requests()[0];
    assert!(
        upload_req
            .header("Content-Type")
            .unwrap()
            .starts_with("multipart/form-data; boundary=")
    );
    let body_text = String::from_utf8_lossy(upload_req.body.as_deref().unwrap());
    assert!(body_text.contains("name=\"image\"; filename=\"my_pic.png\""));
    assert!(body_text.contains("PNG"));

    mm.me().delete_profile_image().unwrap();
    mm.me()
        .update_password(&UpdatePasswordRequest {
            current_password: "old".into(),
            new_password: "new".into(),
        })
        .unwrap();
    assert!(mm.me().sessions().unwrap().is_empty());
    mm.me().revoke_session("s1").unwrap();
    assert!(mm.me().audits().unwrap().is_empty());
    let cs = CustomStatus::new("smile", "Hi", None, None);
    mm.me().update_custom_status(&cs).unwrap();
    mm.me().unset_custom_status().unwrap();
    mm.me().remove_recent_custom_status(&cs).unwrap();
    mm.me().logout().unwrap();
    assert_eq!(transport.requests().len(), 10);
}

#[test]
fn fetch_initial_workspace_synthesizes_categories_chunks_200_and_loads_dnd() {
    let user_ids: Vec<String> = (0..205).map(|i| format!("peer_{i}")).collect();
    let dm_channels: Vec<serde_json::Value> = user_ids
        .iter()
        .map(|id| {
            serde_json::json!({
                "id": format!("dm_{id}"),
                "type": "D",
                "name": format!("u1__{id}"),
                "delete_at": 0
            })
        })
        .collect();

    let transport = Arc::new(
        InMemoryTransport::new()
            .on_json(
                HttpMethod::Get,
                "/api/v4/users/me/teams",
                200,
                &serde_json::json!([
                    {"id": "t_active", "name": "eng", "display_name": "Eng", "delete_at": 0},
                    {"id": "t_deleted", "name": "old", "display_name": "Old", "delete_at": 100}
                ]),
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/users/me/preferences",
                200,
                &serde_json::json!([]),
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/config/client?format=old",
                200,
                &serde_json::json!({"Version": "10.5.0"}),
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/license/client?format=old",
                200,
                &serde_json::json!({"IsLicensed": "false"}),
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/users/me/teams/t_active/channels?include_deleted=false",
                200,
                &dm_channels,
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/users/me/teams/t_active/channels/members",
                200,
                &serde_json::json!([]),
            )
            .on_json(
                HttpMethod::Get,
                "/api/v4/users/me/teams/t_active/channels/categories",
                404,
                &serde_json::json!({"message": "not found"}),
            )
            .with_fallback(|req| match (req.method, req.url.as_str()) {
                (HttpMethod::Post, u) if u.ends_with("/api/v4/users/ids") => {
                    let ids: Vec<String> =
                        serde_json::from_slice(req.body.as_deref().unwrap()).unwrap();
                    let users: Vec<serde_json::Value> = ids
                        .into_iter()
                        .map(|id| serde_json::json!({"id": id, "username": id}))
                        .collect();
                    Ok(HttpResponse::status(200).with_body(serde_json::to_vec(&users).unwrap()))
                }
                (HttpMethod::Post, u) if u.ends_with("/api/v4/users/status/ids") => {
                    let ids: Vec<String> =
                        serde_json::from_slice(req.body.as_deref().unwrap()).unwrap();
                    let statuses: Vec<serde_json::Value> = ids
                        .into_iter()
                        .map(|id| {
                            if id == "u1" {
                                serde_json::json!({
                                    "user_id": "u1",
                                    "status": "dnd",
                                    "dnd_end_time": 1700009999
                                })
                            } else {
                                serde_json::json!({"user_id": id, "status": "online"})
                            }
                        })
                        .collect();
                    Ok(HttpResponse::status(200).with_body(serde_json::to_vec(&statuses).unwrap()))
                }
                _ => panic!("unexpected request: {req:?}"),
            }),
    );

    let me = sample_user("u1", "alice", "Alice", "Smith");
    let mm = MattermostClient::with_transport(transport.clone())
        .session(&sample_login("https://mm.example.com", Some("tok"), "u1"))
        .unwrap();
    let ws = mm
        .fetch_initial_workspace(Some(&me))
        .expect("workspace load");
    assert_eq!(ws.teams.len(), 1);
    assert_eq!(ws.active_team_id.as_deref(), Some("t_active"));
    assert_eq!(ws.own_status.as_deref(), Some("dnd"));
    assert_eq!(ws.own_dnd_end_time, Some(1700009999));

    let sidebar = ws.sidebar.expect("sidebar present");
    assert!(!sidebar.categories.categories.is_empty());
    assert_eq!(sidebar.users_by_id.get("u1").unwrap().username, "alice");
    assert_eq!(sidebar.users_by_id.len(), 206); // 205 peers + seeded current user

    let user_id_calls = transport
        .requests()
        .into_iter()
        .filter(|r| r.url.ends_with("/api/v4/users/ids"))
        .count();
    assert_eq!(user_id_calls, 2); // 200 + 5
}

#[test]
fn files_preview_fallback_upload_multipart_and_avatar_validation() {
    let transport = Arc::new(
        InMemoryTransport::new()
            .on_response(
                HttpMethod::Get,
                "/api/v4/files/f1/preview",
                HttpResponse::status(404),
            )
            .on_response(
                HttpMethod::Get,
                "/api/v4/files/f1",
                HttpResponse::status(200)
                    .with_header("Content-Type", "image/PNG; charset=utf-8")
                    .with_body(b"RAWIMG".to_vec()),
            )
            .on_response(
                HttpMethod::Get,
                "/api/v4/files/f_empty",
                HttpResponse::status(200).with_header("Content-Type", "image/png"),
            )
            .on_json(
                HttpMethod::Post,
                "/api/v4/files",
                201,
                &serde_json::json!({
                    "file_infos": [{"id": "new_f1", "name": "hello_world.txt"}]
                }),
            ),
    );
    let mm = MattermostClient::with_transport(transport.clone())
        .session(&sample_login("https://mm.example.com", Some("tok"), "u1"))
        .unwrap();

    assert!(matches!(
        mm.users().avatar("   "),
        Err(MattermostError::InvalidInput(_))
    ));
    assert!(matches!(
        mm.files().preview("   ", true),
        Err(MattermostError::InvalidInput(_))
    ));

    let img = mm
        .files()
        .preview("f1", true)
        .expect("fallback to base file");
    assert_eq!(img.bytes, b"RAWIMG");
    assert_eq!(img.content_type.as_deref(), Some("image/png"));

    assert!(matches!(
        mm.files().preview("f_empty", false),
        Err(MattermostError::Decode(_))
    ));

    let uploaded = mm
        .files()
        .upload("ch1", "hello\"world.txt", b"abc")
        .expect("file upload");
    assert_eq!(uploaded.id, "new_f1");
    let upload_req = transport
        .requests()
        .into_iter()
        .find(|r| r.url.ends_with("/api/v4/files"))
        .unwrap();
    let body_text = String::from_utf8_lossy(upload_req.body.as_deref().unwrap());
    assert!(body_text.contains("name=\"channel_id\"\r\n\r\nch1\r\n"));
    assert!(body_text.contains("name=\"files\"; filename=\"hello_world.txt\""));
    assert!(body_text.contains("abc"));
}

#[test]
fn channels_posts_search_and_saved_hydrate_missing_authors() {
    let transport = Arc::new(
            InMemoryTransport::new()
                .on_json(
                    HttpMethod::Get,
                    "/api/v4/channels/ch1/posts?per_page=10&before=p_old",
                    200,
                    &serde_json::json!({
                        "order": ["p1"],
                        "posts": {
                            "p1": {"id": "p1", "channel_id": "ch1", "user_id": "u_missing", "message": "hi"}
                        }
                    }),
                )
                .on_json(
                    HttpMethod::Get,
                    "/api/v4/channels/ch1/stats",
                    200,
                    &serde_json::json!({"channel_id": "ch1", "member_count": 7}),
                )
                .on_json(
                    HttpMethod::Post,
                    "/api/v4/teams/t1/posts/search",
                    200,
                    &serde_json::json!({
                        "order": ["p1"],
                        "posts": {
                            "p1": {"id": "p1", "channel_id": "ch1", "user_id": "u_missing", "message": "found"}
                        }
                    }),
                )
                .on_json(
                    HttpMethod::Get,
                    "/api/v4/users/u1/posts/flagged?page=0&per_page=60",
                    200,
                    &serde_json::json!({"order": [], "posts": {}}),
                )
                .on_json(
                    HttpMethod::Post,
                    "/api/v4/users/ids",
                    200,
                    &serde_json::json!([{"id": "u_missing", "username": "bob"}]),
                ),
        );
    let mm = MattermostClient::with_transport(transport)
        .session(&sample_login("https://mm.example.com", Some("tok"), "u1"))
        .unwrap();
    let known = HashSet::new();

    let query = ChannelPostsQuery::new("ch1", &known)
        .before(Some("p_old"))
        .per_page(10)
        .with_stats(true);
    let ch_posts = mm.channels().posts(&query).expect("channel posts");
    assert_eq!(ch_posts.users.get("u_missing").unwrap().username, "bob");
    assert_eq!(ch_posts.stats.unwrap().member_count, 7);

    let empty_req = PostSearchRequest {
        terms: "   ".to_string(),
        ..Default::default()
    };
    assert!(matches!(
        mm.posts().search(Some("t1"), &empty_req, &known),
        Err(MattermostError::InvalidInput(_))
    ));

    let search_req = PostSearchRequest {
        terms: "found".to_string(),
        ..Default::default()
    };
    let search_res = mm
        .posts()
        .search(Some("t1"), &search_req, &known)
        .expect("team search");
    assert_eq!(search_res.users.get("u_missing").unwrap().username, "bob");

    let saved_res = mm.posts().saved(&known).expect("saved posts");
    assert!(saved_res.post_list.order.is_empty());
}

#[test]
fn debug_formatting_redacts_tokens_cookies_preauth_and_bodies() {
    let req = HttpRequest {
        method: HttpMethod::Post,
        url: "https://mm.example.com/api/v4/users/login".to_string(),
        headers: vec![
            (
                "Authorization".to_string(),
                "Bearer super-secret-token".to_string(),
            ),
            (
                "Cookie".to_string(),
                "MMAUTHTOKEN=secret-cookie".to_string(),
            ),
            (
                "Proxy-Authorization".to_string(),
                "Basic secret-proxy".to_string(),
            ),
            (
                "X-Mattermost-Preauth-Secret".to_string(),
                "secret-preauth".to_string(),
            ),
            ("Accept".to_string(), "application/json".to_string()),
        ],
        body: Some(b"{\"password\":\"my-plain-password\"}".to_vec()),
        timeout: Some(Duration::from_secs(5)),
        max_response_bytes: Some(1024),
    };
    let req_dbg = format!("{req:?}");
    assert!(!req_dbg.contains("super-secret-token"));
    assert!(!req_dbg.contains("secret-cookie"));
    assert!(!req_dbg.contains("secret-proxy"));
    assert!(!req_dbg.contains("secret-preauth"));
    assert!(!req_dbg.contains("my-plain-password"));
    assert!(req_dbg.contains("<redacted>"));
    assert!(req_dbg.contains("application/json"));

    let mm = MattermostClient::with_transport(Arc::new(InMemoryTransport::new()))
        .session(&sample_login(
            "https://mm.example.com",
            Some("super-secret-session-token"),
            "u1",
        ))
        .unwrap();
    let sess_dbg = format!("{mm:?}");
    assert!(!sess_dbg.contains("super-secret-session-token"));
    assert!(sess_dbg.contains("<redacted>"));
    assert!(sess_dbg.contains("https://mm.example.com"));
    assert!(sess_dbg.contains("u1"));
}

#[test]
fn client_ping_checks_endpoint_and_preserves_tls_failure_kinds() {
    let ok_transport = Arc::new(InMemoryTransport::new().on_json(
        HttpMethod::Get,
        "/api/v4/system/ping",
        200,
        &serde_json::json!({ "status": "OK" }),
    ));
    let client = MattermostClient::with_transport(ok_transport.clone());
    assert_eq!(client.ping("https://mm.example.com/"), Ok(()));
    let reqs = ok_transport.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method, HttpMethod::Get);
    assert_eq!(reqs[0].url, "https://mm.example.com/api/v4/system/ping");
    assert_eq!(reqs[0].timeout, Some(Duration::from_secs(5)));

    for kind in [
        TlsFailureKind::UntrustedCertificate,
        TlsFailureKind::ClientCertificateRequired,
        TlsFailureKind::Other,
    ] {
        let transport = Arc::new(InMemoryTransport::new().on_error(
            HttpMethod::Get,
            "/api/v4/system/ping",
            TransportError::Tls {
                kind,
                message: format!("tls failed: {kind:?}"),
            },
        ));
        let err = MattermostClient::with_transport(transport)
            .ping("https://mm.example.com")
            .expect_err("TLS failure must return Err");
        assert_eq!(err.tls_failure_kind(), Some(kind));
    }

    let timeout_transport = Arc::new(InMemoryTransport::new().on_error(
        HttpMethod::Get,
        "/api/v4/system/ping",
        TransportError::Timeout("timed out".to_string()),
    ));
    let timeout_err = MattermostClient::with_transport(timeout_transport)
        .ping("https://mm.example.com")
        .expect_err("timeout must return Err");
    assert_eq!(timeout_err.tls_failure_kind(), None);
    assert!(matches!(
        timeout_err,
        MattermostError::Transport(TransportError::Timeout(_))
    ));

    let http_503 = Arc::new(InMemoryTransport::new().on_json(
        HttpMethod::Get,
        "/api/v4/system/ping",
        503,
        &serde_json::json!({ "message": "Service unavailable" }),
    ));
    let status_err = MattermostClient::with_transport(http_503)
        .ping("https://mm.example.com")
        .expect_err("503 must return Err");
    assert_eq!(status_err.tls_failure_kind(), None);
    assert!(matches!(
        status_err,
        MattermostError::HttpStatus { status: 503, .. }
    ));

    let non_object = Arc::new(InMemoryTransport::new().on_json(
        HttpMethod::Get,
        "/api/v4/system/ping",
        200,
        &serde_json::json!(["not", "an", "object"]),
    ));
    let decode_err = MattermostClient::with_transport(non_object)
        .ping("https://mm.example.com")
        .expect_err("non-object ping JSON must return Err");
    assert!(matches!(decode_err, MattermostError::Decode(_)));

    let empty_url_err = client.ping("   ").expect_err("empty URL must fail");
    assert!(matches!(empty_url_err, MattermostError::InvalidInput(_)));
}

#[test]
fn rejects_invalid_path_segments_in_channel_and_post_scopes() {
    let transport = Arc::new(InMemoryTransport::new());
    let client = MattermostClient::with_transport(transport);
    let session = client
        .session(&LoginSuccess {
            server_url: "https://mm.example.com".to_string(),
            token: Some("tok".to_string()),
            user: MattermostUser {
                id: "u1".to_string(),
                username: "alice".to_string(),
                ..Default::default()
            },
        })
        .expect("valid session");

    for bad in ["", "a/b", "a?b", "a#b", "a b", "a\nb", "..", "."] {
        assert!(
            matches!(
                session.channels().by_name_for_team("team1", bad),
                Err(MattermostError::InvalidInput(_))
            ),
            "expected InvalidInput for channel_name={bad:?}"
        );
        assert!(
            matches!(
                session.channels().by_name_for_team(bad, "general"),
                Err(MattermostError::InvalidInput(_))
            ),
            "expected InvalidInput for team_id={bad:?}"
        );
        assert!(
            matches!(
                session.posts().get(bad),
                Err(MattermostError::InvalidInput(_))
            ),
            "expected InvalidInput for post_id={bad:?}"
        );
        assert!(
            matches!(
                session.posts().mark_thread_read(bad, "root1", 12345),
                Err(MattermostError::InvalidInput(_))
            ),
            "expected InvalidInput for mark_thread_read team_id={bad:?}"
        );
        assert!(
            matches!(
                session.posts().mark_thread_read("team1", bad, 12345),
                Err(MattermostError::InvalidInput(_))
            ),
            "expected InvalidInput for mark_thread_read thread_id={bad:?}"
        );
    }
}

#[test]
fn message_attachment_deserializes_image_and_thumb_urls() {
    let raw = r#"{
        "title": "Screenshot",
        "image_url": "https://example.com/full.png",
        "thumb_url": null
    }"#;
    let parsed: MessageAttachment = serde_json::from_str(raw).expect("valid attachment");
    assert_eq!(parsed.image_url, "https://example.com/full.png");
    assert_eq!(parsed.thumb_url, "");

    let minimal: MessageAttachment = serde_json::from_str(r#"{"text":"hi"}"#).unwrap();
    assert_eq!(minimal.image_url, "");
    assert_eq!(minimal.thumb_url, "");
}
