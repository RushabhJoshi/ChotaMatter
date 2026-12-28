mod config;
mod credentials;
mod runtime;
mod ui;
mod validation;

pub use config::default_config_path;
pub use credentials::KeyringCredentialStore;
#[cfg(test)]
pub use credentials::{CredentialStore, InMemoryCredentialStore};
pub use runtime::{
    ActiveSessionContext, ConnectionTimerEffect, NetworkTask, RuntimeConfig, RuntimeEffects,
    ServerConfirmAction, ServerId, ServerNavigationState, ServerRuntime, ShellSignal, TimerEffect,
    WebSocketEffect, WorkspaceTransition, WsGeneration,
};
#[cfg(test)]
pub use runtime::{
    ConnectionGeneration, LoadingGeneration, ServerRowBadge, SyncGeneration, format_mention_badge,
};
pub use ui::{
    AddServerFormState, EditServerFormState, GlobalServerShortcut, ServerSwitcherKeyAction,
    ServerSwitcherState, parse_global_server_shortcut,
};
pub(crate) use ui::{
    render_add_server_modal, render_add_server_onboarding, render_connection_error_view,
    render_connection_retry_banner, render_edit_server_modal, render_incompatible_error_view,
    render_loading_screen, render_server_confirm_modal, render_server_switcher_button,
    render_server_switcher_dropdown,
};
pub use validation::{
    ProbeError, ServerProbe, ServerRemoteInfo, validate_server_url_against_entries,
};
#[cfg(test)]
pub use validation::{
    UrlValidationResult, UrlValidationStatus, is_safe_browser_url, is_server_version_compatible,
};

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use crate::composer::{ComposerDraft, MessagePriorityState};
    use crate::mattermost::{
        LoginSuccess, MattermostError, MattermostUser, TeamUnread, TlsFailureKind, TransportError,
    };
    use crate::notifications::NotificationClickTarget;
    use crate::websocket::{PostedEvent, WebSocketEvent};

    use super::*;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_config_path(label: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chotamatter-rt-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir.join("config.json")
    }

    fn fake_session(url: &str, user_id: &str, token: &str) -> LoginSuccess {
        LoginSuccess {
            server_url: url.to_string(),
            user: MattermostUser {
                id: user_id.to_string(),
                username: format!("user_{user_id}"),
                ..Default::default()
            },
            token: Some(token.to_string()),
        }
    }

    fn fake_posted(channel_id: &str, post_id: &str) -> PostedEvent {
        PostedEvent {
            post: crate::mattermost::Post {
                id: post_id.to_string(),
                channel_id: channel_id.to_string(),
                user_id: "u_other".to_string(),
                message: "hello".to_string(),
                ..Default::default()
            },
            team_id: "t1".to_string(),
            channel_type: "O".to_string(),
            channel_display_name: "General".to_string(),
            sender_name: "alice".to_string(),
            mentions: Vec::new(),
            followers: Vec::new(),
        }
    }

    struct FakeProbe {
        responses: HashMap<String, Result<ServerRemoteInfo, ProbeError>>,
    }

    impl FakeProbe {
        fn new(items: Vec<(&str, Result<ServerRemoteInfo, ProbeError>)>) -> Self {
            Self {
                responses: items.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            }
        }
    }

    impl ServerProbe for FakeProbe {
        fn probe(&self, base_url: &str) -> Result<ServerRemoteInfo, ProbeError> {
            self.responses
                .get(base_url)
                .cloned()
                .unwrap_or(Err(ProbeError::Unreachable("not mocked".to_string())))
        }
    }

    fn ok_info(version: &str, site_name: &str, site_url: &str) -> ServerRemoteInfo {
        ServerRemoteInfo {
            server_version: version.to_string(),
            site_name: site_name.to_string(),
            site_url: site_url.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn open_migrates_legacy_session_persists_config_and_restores_active_first() {
        let cfg = temp_config_path("migrate");
        let creds = InMemoryCredentialStore::default();
        creds.set_legacy_session("https://legacy.example.com/", "tok-legacy");

        let (rt, fx) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg.clone())),
            Box::new(creds.clone()),
        )
        .expect("open runtime");

        assert_eq!(rt.len(), 1);
        let active = rt.active_server().expect("active server");
        assert_eq!(active.url, "https://legacy.example.com");
        assert_eq!(active.order, 0);
        assert!(creds.load_legacy_session().unwrap().is_none());
        let saved = creds
            .load_server_session(&active.id)
            .unwrap()
            .expect("migrated server token");
        assert_eq!(saved.token, "tok-legacy");
        assert!(cfg.exists());
        assert!(matches!(
            fx.tasks.iter().find(|t| matches!(t, NetworkTask::ValidateStoredSession { .. })),
            Some(NetworkTask::ValidateStoredSession { server_id, .. })
                if server_id.as_str() == active.id
        ));
    }

    #[test]
    fn adr0001_zero_reconnect_switch_instant_promotion_and_inactive_401_eviction() {
        let cfg = temp_config_path("adr0001");
        let creds = InMemoryCredentialStore::default();
        let (mut rt, _) = ServerRuntime::open(
            RuntimeConfig {
                config_path: Some(cfg.clone()),
                unread_sync_debounce: Duration::from_millis(300),
            },
            Box::new(creds.clone()),
        )
        .unwrap();

        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (id_b, _) = rt
            .add_server("Beta".into(), "https://b.example.com".into(), None, None)
            .unwrap();
        creds.seed_server_session(id_a.as_str(), "https://a.example.com", "tok-a");
        creds.seed_server_session(id_b.as_str(), "https://b.example.com", "tok-b");
        rt.switch_to(&id_a, None).unwrap();

        // Simulate cold restart.
        let (mut rt, boot) =
            ServerRuntime::open(RuntimeConfig::with_path(Some(cfg)), Box::new(creds.clone()))
                .unwrap();

        let restore_tasks: Vec<_> = boot
            .tasks
            .iter()
            .filter_map(|t| match t {
                NetworkTask::ValidateStoredSession {
                    server_id,
                    auth_generation,
                    ..
                } => Some((server_id.clone(), *auth_generation)),
                _ => None,
            })
            .collect();
        assert_eq!(restore_tasks.len(), 2);
        assert_eq!(restore_tasks[0].0, id_a);
        assert_eq!(restore_tasks[1].0, id_b);

        let eff_a = rt.on_session_restored(
            &id_a,
            restore_tasks[0].1,
            Ok(fake_session("https://a.example.com", "u1", "tok-a")),
        );
        let eff_b = rt.on_session_restored(
            &id_b,
            restore_tasks[1].1,
            Ok(fake_session("https://b.example.com", "u2", "tok-b")),
        );
        let gen_a = match &eff_a.ws[0] {
            WebSocketEffect::Connect { generation, .. } => *generation,
            other => panic!("expected Connect, got {other:?}"),
        };
        let gen_b = match &eff_b.ws[0] {
            WebSocketEffect::Connect { generation, .. } => *generation,
            other => panic!("expected Connect, got {other:?}"),
        };

        // Background Posted event on B triggers timer + notification, NOT active_ws_events.
        let bg_post = rt
            .on_ws_event(
                &id_b,
                gen_b,
                WebSocketEvent::Posted(fake_posted("ch-b", "p1")),
            )
            .expect("valid ws event");
        assert!(bg_post.active_ws_events.is_empty());
        assert_eq!(bg_post.notifications.len(), 1);
        assert_eq!(bg_post.timers.len(), 1);

        // Stale WS generation returns None so the WS loop exits cleanly.
        assert!(
            rt.on_ws_event(
                &id_b,
                WsGeneration(gen_b.0.wrapping_sub(1)),
                WebSocketEvent::ChannelViewed
            )
            .is_none()
        );

        // Switch A -> B: zero WS reconnects, instant promotion from background!
        let mut drafts_a = HashMap::new();
        drafts_a.insert(
            "ch-a".to_string(),
            ComposerDraft {
                text: "unsent draft".to_string(),
                priority: MessagePriorityState::default(),
                attachments: Vec::new(),
                show_formatting: false,
            },
        );
        let sw = rt
            .switch_to(
                &id_b,
                Some(ActiveSessionContext {
                    crt_enabled: true,
                    own_status: Some("online".into()),
                    navigation: ServerNavigationState {
                        active_team_id: Some("t-a".into()),
                        selected_channel_id: Some("ch-a".into()),
                        active_thread_root_id: Some("r-a".into()),
                        composer_drafts: drafts_a,
                    },
                }),
            )
            .unwrap();
        assert!(
            sw.ws.is_empty(),
            "must not disconnect/reconnect WS on switch"
        );
        assert!(
            !sw.tasks
                .iter()
                .any(|t| matches!(t, NetworkTask::ValidateStoredSession { .. })),
            "must skip keyring + /users/me restore for live background Server"
        );
        assert!(matches!(
            sw.workspace,
            Some(WorkspaceTransition::Activate {
                ref server_id,
                ..
            }) if server_id == &id_b
        ));

        // Now-inactive A receives WS event -> timer fires -> 401 evicts ONLY A.
        let timer_a = rt
            .on_ws_event(&id_a, gen_a, WebSocketEvent::ChannelViewed)
            .unwrap()
            .timers
            .pop()
            .unwrap();
        let req = rt.begin_unread_sync(&id_a, timer_a.generation).unwrap();
        assert_eq!(req.server_id, id_a);
        let evict = rt.finish_unread_sync(
            &id_a,
            timer_a.generation,
            Err(MattermostError::Unauthorized {
                status: Some(401),
                message: "401".into(),
            }),
        );
        assert!(evict.ws.contains(&WebSocketEffect::Disconnect {
            server_id: id_a.clone()
        }));
        assert!(evict.workspace.is_none());
        assert!(creds.load_server_session(id_a.as_str()).unwrap().is_none());
        assert!(creds.load_server_session(id_b.as_str()).unwrap().is_some());
        assert_eq!(rt.active_server_id(), Some(id_b.clone()));
        assert_eq!(
            rt.server_snapshot(&id_a).unwrap().badge,
            ServerRowBadge::SessionExpired
        );
        assert!(rt.shell_badges().background.has_session_expired);

        // Notification click on active B emits NavigateActive; on C (if present) switches.
        let nav = rt
            .on_notification_click(
                NotificationClickTarget {
                    server_id: id_b.0.clone(),
                    team_id: "t-b".into(),
                    channel_id: "ch-b".into(),
                    root_post_id: Some("root-1".into()),
                },
                None,
            )
            .unwrap();
        assert!(matches!(
            nav.workspace,
            Some(WorkspaceTransition::NavigateActive {
                team_id: Some(_),
                channel_id: Some(_),
                root_post_id: Some(_),
            })
        ));
    }

    #[test]
    fn transient_restore_error_preserves_keyring_token_and_unread_badges_cap_at_99_plus() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds.clone()));
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (id_b, _) = rt
            .add_server("Beta".into(), "https://b.example.com".into(), None, None)
            .unwrap();
        creds.seed_server_session(id_a.as_str(), "https://a.example.com", "tok-a");
        creds.seed_server_session(id_b.as_str(), "https://b.example.com", "tok-b");
        rt.sign_in(
            Some(&id_a),
            fake_session("https://a.example.com", "u1", "tok-a"),
        )
        .unwrap();

        // Transient error on B must NOT clear its token.
        let b_err = rt.finish_unread_sync(
            &id_b,
            SyncGeneration(0),
            Err(MattermostError::Transport(TransportError::Timeout(
                "network timeout".into(),
            ))),
        );
        assert!(b_err.ws.is_empty());
        assert!(creds.load_server_session(id_b.as_str()).unwrap().is_some());

        // Aggregate unread/mention counts cap at 99+.
        let (_, sign_b) = rt
            .sign_in(
                Some(&id_b),
                fake_session("https://b.example.com", "u2", "tok-b"),
            )
            .unwrap();
        let sync_gen = sign_b
            .tasks
            .iter()
            .find_map(|t| match t {
                NetworkTask::FetchTeamsUnread { generation, .. } => Some(*generation),
                _ => None,
            })
            .unwrap();
        let fin = rt.finish_unread_sync(
            &id_b,
            sync_gen,
            Ok(vec![TeamUnread {
                team_id: "t1".into(),
                msg_count: 10,
                mention_count: 120,
                ..Default::default()
            }]),
        );
        assert!(
            fin.shell
                .iter()
                .any(|s| matches!(s, ShellSignal::BadgesChanged(_)))
        );
        assert_eq!(
            rt.server_snapshot(&id_b).unwrap().badge,
            ServerRowBadge::Mentions("99+".into())
        );
        assert_eq!(format_mention_badge(5), "5");
        assert_eq!(format_mention_badge(100), "99+");
    }

    #[test]
    fn edit_remove_clear_data_and_clear_all_data_enforce_session_and_badge_cleanup() {
        let cfg = temp_config_path("lifecycle");
        let creds = InMemoryCredentialStore::default();
        let (mut rt, _) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg.clone())),
            Box::new(creds.clone()),
        )
        .unwrap();
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (id_b, _) = rt
            .add_server("Beta".into(), "https://b.example.com".into(), None, None)
            .unwrap();
        rt.sign_in(
            Some(&id_a),
            fake_session("https://a.example.com", "u1", "tok-a"),
        )
        .unwrap();
        rt.sign_in(
            Some(&id_b),
            fake_session("https://b.example.com", "u2", "tok-b"),
        )
        .unwrap();

        // Rename only preserves session.
        let rename = rt
            .edit_server(
                &id_a,
                "Alpha Renamed".into(),
                "https://a.example.com".into(),
            )
            .unwrap();
        assert!(rename.ws.is_empty());
        assert!(creds.load_server_session(id_a.as_str()).unwrap().is_some());

        // URL change clears keyring token and disconnects WS.
        let changed = rt
            .edit_server(&id_a, "Alpha New".into(), "https://a2.example.com".into())
            .unwrap();
        assert!(changed.ws.contains(&WebSocketEffect::Disconnect {
            server_id: id_a.clone()
        }));
        assert!(creds.load_server_session(id_a.as_str()).unwrap().is_none());

        // Re-sign in A and clear all data: wipes tokens and badges while preserving config.json.
        rt.sign_in(
            Some(&id_a),
            fake_session("https://a2.example.com", "u1", "tok-a2"),
        )
        .unwrap();
        let clr = rt
            .execute_confirm(ServerConfirmAction::ClearAllData)
            .unwrap();
        assert_eq!(clr.ws.len(), 2);
        assert!(creds.load_server_session(id_a.as_str()).unwrap().is_none());
        assert!(creds.load_server_session(id_b.as_str()).unwrap().is_none());
        assert_eq!(rt.len(), 2);
        assert!(!rt.shell_badges().total.has_unreads);
        assert_eq!(rt.shell_badges().total.mentions, 0);

        // Removing active last-standing server falls back to adjacent, then onboarding.
        rt.switch_to(&id_b, None).unwrap();
        let rem_b = rt
            .execute_confirm(ServerConfirmAction::RemoveServer {
                server_id: id_b.clone(),
                server_name: "Beta".into(),
            })
            .unwrap();
        assert_eq!(rt.active_server_id(), Some(id_a.clone()));
        assert!(
            rem_b
                .ws
                .contains(&WebSocketEffect::Disconnect { server_id: id_b })
        );
        let rem_a = rt
            .execute_confirm(ServerConfirmAction::RemoveServer {
                server_id: id_a,
                server_name: "Alpha New".into(),
            })
            .unwrap();
        assert!(rt.is_empty());
        assert!(matches!(
            rem_a.workspace,
            Some(WorkspaceTransition::ShowOnboarding)
        ));
    }

    #[test]
    fn remote_info_version_gating_single_hop_reconciliation_and_edit_form_warning() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        let (id, _) = rt
            .add_server("Old".into(), "https://old.example.com".into(), None, None)
            .unwrap();

        // Missing/malformed versions pass; < 9.4.0 blocks.
        assert!(is_server_version_compatible(None));
        assert!(is_server_version_compatible(Some("9.4.0")));
        assert!(is_server_version_compatible(Some("10.0.0")));
        assert!(!is_server_version_compatible(Some("9.3.9")));
        assert!(!is_server_version_compatible(Some("9.4.0-rc1")));

        // Initial remote info reports < 9.4.0 and a different SiteURL -> emits canonical probe.
        let fx = rt.on_remote_info(
            &id,
            "https://old.example.com",
            false,
            Ok(ok_info("9.3.9", "Old Co", "https://canon.example.com")),
        );
        assert!(rt.incompatible_active_view().is_some());
        assert!(fx.tasks.iter().any(|t| matches!(
            t,
            NetworkTask::FetchRemoteInfo { server_url, is_canonical_check: true, .. }
                if server_url == "https://canon.example.com"
        )));

        // EditServerFormState surfaces cached warning when URL is unchanged.
        let mut form = EditServerFormState::default();
        form.open_for_server(rt.active_server().unwrap(), rt.remote_info(&id));
        assert!(form.active_version_warning().is_some());

        // Canonical probe completion updates URL and lifts incompatibility if upgraded.
        let canon_fx = rt.on_remote_info(
            &id,
            "https://canon.example.com",
            true,
            Ok(ok_info("9.5.0", "Canon Co", "https://canon.example.com")),
        );
        assert_eq!(rt.active_server().unwrap().url, "https://canon.example.com");
        assert!(rt.incompatible_active_view().is_none());
        assert!(canon_fx.shell.iter().any(|s| matches!(
            s,
            ShellSignal::ActiveServerUrlChanged { server_url, .. }
                if server_url == "https://canon.example.com"
        )));
    }

    #[test]
    fn url_validation_handles_duplicates_http_fallback_backtracking_and_auth_errors() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        rt.add_server(
            "Existing".into(),
            "https://dup.example.com".into(),
            None,
            None,
        )
        .unwrap();

        let probe = FakeProbe::new(vec![
            (
                "https://http.example.com",
                Err(ProbeError::Unreachable("no tls".into())),
            ),
            (
                "http://http.example.com",
                Ok(ok_info("9.5.0", "Mattermost", "http://http.example.com")),
            ),
            (
                "https://deep.example.com",
                Ok(ok_info("9.5.0", "Deep Team", "https://deep.example.com")),
            ),
            (
                "https://basic.example.com",
                Err(ProbeError::BasicAuthRequired),
            ),
        ]);

        let dup = rt.validate_url("http://dup.example.com/", None, &probe);
        assert_eq!(dup.status, UrlValidationStatus::UrlExists);
        assert!(dup.message.contains("Existing"));

        let insecure = rt.validate_url("http.example.com", None, &probe);
        assert_eq!(insecure.status, UrlValidationStatus::Insecure);
        assert_eq!(insecure.suggested_name.as_deref(), Some("http"));

        let deep = rt.validate_url(
            "https://deep.example.com/team/channels/town-square",
            None,
            &probe,
        );
        assert_eq!(deep.status, UrlValidationStatus::Ok);
        assert_eq!(
            deep.validated_url.as_deref(),
            Some("https://deep.example.com")
        );
        assert_eq!(deep.suggested_name.as_deref(), Some("Deep Team"));

        let basic = rt.validate_url("https://basic.example.com", None, &probe);
        assert_eq!(basic.status, UrlValidationStatus::BasicAuthRequired);
    }

    #[test]
    fn reorder_and_shortcuts_update_indices_and_dropdown_navigation() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        let (a, _) = rt
            .add_server("A".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (b, _) = rt
            .add_server("B".into(), "https://b.example.com".into(), None, None)
            .unwrap();
        rt.move_server(&b, &a).unwrap();
        assert_eq!(rt.server_id_at_shortcut_number(1), Some(b.clone()));
        assert_eq!(rt.server_id_at_shortcut_number(2), Some(a.clone()));
        assert_eq!(
            parse_global_server_shortcut("s", true, true, false, false, false),
            Some(GlobalServerShortcut::ToggleSwitcher)
        );
        assert_eq!(
            parse_global_server_shortcut("2", true, false, false, true, true),
            Some(GlobalServerShortcut::SwitchToNumber(2))
        );

        let mut sw = ServerSwitcherState::default();
        sw.toggle();
        assert_eq!(
            sw.handle_key_down("2", false, &rt),
            ServerSwitcherKeyAction::SwitchToServer(a)
        );
        assert!(!sw.is_open);
    }

    #[test]
    fn url_validation_covers_site_url_reconciliation_mismatch_preauth_and_client_cert() {
        let creds = InMemoryCredentialStore::default();
        let rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        let probe = FakeProbe::new(vec![
            (
                "https://proxy.example.com",
                Ok(ok_info("9.5.0", "Proxy Team", "https://canon.example.com")),
            ),
            (
                "https://canon.example.com",
                Ok(ok_info("9.5.0", "Canon Team", "https://canon.example.com")),
            ),
            (
                "https://mismatch.example.com",
                Ok(ok_info(
                    "9.5.0",
                    "Mismatch Team",
                    "https://dead-site.example.com",
                )),
            ),
            (
                "https://preauth.example.com",
                Err(ProbeError::PreAuthRequired),
            ),
            (
                "https://mtls.example.com",
                Err(ProbeError::ClientCertRequired),
            ),
            ("https://notmm.example.com", Err(ProbeError::NotMattermost)),
        ]);

        assert_eq!(
            rt.validate_url("   ", None, &probe).status,
            UrlValidationStatus::Missing
        );
        assert_eq!(
            rt.validate_url("bad host name", None, &probe).status,
            UrlValidationStatus::Invalid
        );

        let updated = rt.validate_url("https://proxy.example.com", None, &probe);
        assert_eq!(updated.status, UrlValidationStatus::UrlUpdated);
        assert_eq!(
            updated.validated_url.as_deref(),
            Some("https://canon.example.com")
        );
        assert_eq!(updated.suggested_name.as_deref(), Some("Canon Team"));

        let mismatch = rt.validate_url("https://mismatch.example.com", None, &probe);
        assert_eq!(mismatch.status, UrlValidationStatus::UrlNotMatched);
        assert_eq!(
            mismatch.validated_url.as_deref(),
            Some("https://mismatch.example.com")
        );

        assert_eq!(
            rt.validate_url("https://preauth.example.com", None, &probe)
                .status,
            UrlValidationStatus::PreAuthRequired
        );
        assert_eq!(
            rt.validate_url("https://mtls.example.com", None, &probe)
                .status,
            UrlValidationStatus::ClientCertRequired
        );
        assert_eq!(
            rt.validate_url("https://notmm.example.com", None, &probe)
                .status,
            UrlValidationStatus::NotMattermost
        );
    }

    #[test]
    fn add_and_edit_form_states_handle_stale_generations_manual_name_and_live_version_warning() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        let probe = FakeProbe::new(vec![
            (
                "https://first.example.com",
                Ok(ok_info("9.5.0", "First Co", "https://first.example.com")),
            ),
            (
                "https://old.example.com",
                Ok(ok_info("9.3.9", "Old Co", "https://old.example.com")),
            ),
            (
                "https://old2.example.com",
                Ok(ok_info("9.3.8", "Old Co 2", "https://old2.example.com")),
            ),
        ]);

        let mut add = AddServerFormState::default();
        add.open_modal();
        let g1 = add.on_url_changed("https://old.example.com".into());
        let g2 = add.on_url_changed("https://first.example.com".into());
        let stale = rt.validate_url("https://old.example.com", None, &probe);
        assert!(!add.apply_validation_result(g1, stale));

        let fresh = rt.validate_url("https://first.example.com", None, &probe);
        assert!(add.apply_validation_result(g2, fresh));
        assert_eq!(add.name_text, "First Co");
        assert!(add.can_connect());

        // Manual name overrides auto-fill on subsequent validations.
        add.on_name_changed("My Custom Name".into());
        let g3 = add.on_url_changed("https://old.example.com".into());
        let old_res = rt.validate_url("https://old.example.com", None, &probe);
        assert!(add.apply_validation_result(g3, old_res));
        assert_eq!(add.name_text, "My Custom Name");
        assert!(
            add.validation
                .as_ref()
                .and_then(UrlValidationResult::version_warning)
                .is_some()
        );
        let (id, _) = add.commit(&mut rt, None).unwrap();

        // EditServerFormState surfaces live < 9.4.0 warning when validating a new URL.
        let mut edit = EditServerFormState::default();
        edit.open_for_server(rt.active_server().unwrap(), None);
        assert!(edit.active_version_warning().is_none());
        let eg = edit
            .on_url_changed("https://old2.example.com".into())
            .unwrap();
        let live_old = rt.validate_url("https://old2.example.com", Some(&id), &probe);
        assert!(edit.apply_validation_result(eg, live_old));
        assert!(edit.active_version_warning().is_some());
    }

    #[test]
    fn cross_server_notification_preserves_composer_drafts_and_sign_out_emits_logout_remote() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds.clone()));
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (id_b, _) = rt
            .add_server("Beta".into(), "https://b.example.com".into(), None, None)
            .unwrap();

        rt.sign_in(
            Some(&id_a),
            fake_session("https://a.example.com", "u1", "tok-a"),
        )
        .unwrap();
        rt.sign_in(
            Some(&id_b),
            fake_session("https://b.example.com", "u2", "tok-b"),
        )
        .unwrap();

        // Save a draft on B, switch to A, then click a notification targeting B.
        let mut drafts_b = HashMap::new();
        drafts_b.insert(
            "ch-draft".to_string(),
            ComposerDraft {
                text: "keep me".to_string(),
                priority: MessagePriorityState::default(),
                attachments: Vec::new(),
                show_formatting: false,
            },
        );
        rt.switch_to(
            &id_a,
            Some(ActiveSessionContext {
                crt_enabled: false,
                own_status: Some("online".into()),
                navigation: ServerNavigationState {
                    active_team_id: Some("t-b".into()),
                    selected_channel_id: Some("ch-old".into()),
                    active_thread_root_id: None,
                    composer_drafts: drafts_b,
                },
            }),
        )
        .unwrap();

        let nav_fx = rt
            .on_notification_click(
                NotificationClickTarget {
                    server_id: id_b.0.clone(),
                    team_id: "t-target".into(),
                    channel_id: "ch-target".into(),
                    root_post_id: Some("root-42".into()),
                },
                None,
            )
            .unwrap();
        assert!(
            nav_fx.ws.is_empty(),
            "zero-reconnect promotion on notification click"
        );
        assert!(matches!(
            nav_fx.workspace,
            Some(WorkspaceTransition::Activate {
                ref server_id,
                restore_nav: Some(ref nav),
                ..
            }) if server_id == &id_b
                && nav.active_team_id.as_deref() == Some("t-target")
                && nav.selected_channel_id.as_deref() == Some("ch-target")
                && nav.active_thread_root_id.as_deref() == Some("root-42")
                && nav.composer_drafts.get("ch-draft").map(|d| d.text.as_str()) == Some("keep me")
        ));

        // ClearServerData on A leaves B's token untouched.
        let clr_a = rt
            .execute_confirm(ServerConfirmAction::ClearServerData {
                server_id: id_a.clone(),
                server_name: "Alpha".into(),
            })
            .unwrap();
        assert!(clr_a.ws.contains(&WebSocketEffect::Disconnect {
            server_id: id_a.clone()
        }));
        assert!(creds.load_server_session(id_a.as_str()).unwrap().is_none());
        assert!(creds.load_server_session(id_b.as_str()).unwrap().is_some());

        // Sign out of active B emits LogoutRemote + Disconnect and clears keyring.
        let out_fx = rt.sign_out().unwrap();
        assert!(out_fx.ws.contains(&WebSocketEffect::Disconnect {
            server_id: id_b.clone()
        }));
        assert!(
            out_fx
                .tasks
                .iter()
                .any(|t| matches!(t, NetworkTask::LogoutRemote { .. }))
        );
        assert!(creds.load_server_session(id_b.as_str()).unwrap().is_none());
    }

    #[test]
    fn empty_runtime_switcher_snapshot_and_active_index_do_not_panic() {
        let creds = InMemoryCredentialStore::default();
        let rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        assert_eq!(rt.active_server_index(), None);
        let snap = rt.switcher_snapshot();
        assert_eq!(snap.active_index, None);
        assert_eq!(snap.active_label, "No servers configured");
        assert!(snap.rows.is_empty());
    }

    #[test]
    fn loading_screen_enforces_4s_ceiling_and_hides_on_workspace_load() {
        let cfg = temp_config_path("loading-ceiling");
        let creds = InMemoryCredentialStore::default();
        let (mut rt, _) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg.clone())),
            Box::new(creds.clone()),
        )
        .unwrap();
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        creds.seed_server_session(id_a.as_str(), "https://a.example.com", "tok-a");

        // Cold boot with stored session shows Loading Screen and schedules a 4s ceiling timer.
        let (mut rt, boot) =
            ServerRuntime::open(RuntimeConfig::with_path(Some(cfg)), Box::new(creds)).unwrap();
        assert!(rt.loading_active_view().is_some());
        let (gen_1, delay_1) = boot
            .connection_timers
            .iter()
            .find_map(|t| match t {
                ConnectionTimerEffect::LoadingCeiling {
                    server_id,
                    generation,
                    delay,
                } if server_id == &id_a => Some((*generation, *delay)),
                _ => None,
            })
            .expect("boot must schedule 4s loading ceiling");
        assert_eq!(delay_1, Duration::from_secs(4));

        // Stale ceiling generation is ignored.
        let stale_fx =
            rt.on_loading_ceiling_elapsed(&id_a, LoadingGeneration(gen_1.0.wrapping_sub(1)));
        assert!(stale_fx.is_empty());
        assert!(rt.loading_active_view().is_some());

        // Firing the matching 4s ceiling hides the Loading Screen.
        let ceiling_fx = rt.on_loading_ceiling_elapsed(&id_a, gen_1);
        assert!(
            ceiling_fx
                .shell
                .contains(&ShellSignal::ActiveServerConnectionChanged)
        );
        assert!(rt.loading_active_view().is_none());

        // Workspace load completing on a fresh restore hides Loading Screen before 4s.
        let auth_gen = boot
            .tasks
            .iter()
            .find_map(|t| match t {
                NetworkTask::ValidateStoredSession {
                    server_id,
                    auth_generation,
                    ..
                } if server_id == &id_a => Some(*auth_generation),
                _ => None,
            })
            .unwrap();
        rt.on_session_restored(
            &id_a,
            auth_gen,
            Ok(fake_session("https://a.example.com", "u1", "tok-a")),
        );
        let loaded_fx = rt.on_workspace_loaded(&id_a);
        assert!(rt.loading_active_view().is_none());
        let _ = loaded_fx;

        // Switching to a live server starts a fresh Loading Screen with a 4s ceiling.
        let (id_b, _) = rt
            .add_server("Beta".into(), "https://b.example.com".into(), None, None)
            .unwrap();
        rt.sign_in(
            Some(&id_b),
            fake_session("https://b.example.com", "u2", "tok-b"),
        )
        .unwrap();
        let sw = rt.switch_to(&id_a, None).unwrap();
        assert!(rt.loading_active_view().is_some());
        assert!(sw.connection_timers.iter().any(|t| matches!(
            t,
            ConnectionTimerEffect::LoadingCeiling {
                server_id,
                delay,
                ..
            } if server_id == &id_a && *delay == Duration::from_secs(4)
        )));
        let hide_fx = rt.on_workspace_loaded(&id_a);
        assert!(
            hide_fx
                .shell
                .contains(&ShellSignal::ActiveServerConnectionChanged)
        );
        assert!(rt.loading_active_view().is_none());
    }

    #[test]
    fn transient_connection_errors_retry_3x_at_fixed_5s_before_connection_error_view() {
        let cfg = temp_config_path("retry-3x5s");
        let creds = InMemoryCredentialStore::default();
        let (mut rt, _) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg.clone())),
            Box::new(creds.clone()),
        )
        .unwrap();
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        creds.seed_server_session(id_a.as_str(), "https://a.example.com", "tok-a");

        let (mut rt, boot) =
            ServerRuntime::open(RuntimeConfig::with_path(Some(cfg)), Box::new(creds.clone()))
                .unwrap();
        let mut auth_gen = boot
            .tasks
            .iter()
            .find_map(|t| match t {
                NetworkTask::ValidateStoredSession {
                    server_id,
                    auth_generation,
                    ..
                } if server_id == &id_a => Some(*auth_generation),
                _ => None,
            })
            .unwrap();

        for expected_attempt in 1..=3u8 {
            let err_fx = rt.on_session_restored(
                &id_a,
                auth_gen,
                Err(MattermostError::Transport(TransportError::Timeout(
                    format!("timeout #{expected_attempt}"),
                ))),
            );
            assert!(
                err_fx.workspace.is_none(),
                "transient failure must not kick user to sign-in"
            );
            assert!(
                rt.connection_error_active_view().is_none(),
                "must stay in retry state during attempt {expected_attempt}/3"
            );
            let banner = rt
                .connection_retry_banner()
                .expect("retry banner must expose attempt");
            assert_eq!(banner.attempt, expected_attempt);
            assert_eq!(banner.max_attempts, 3);
            assert!(
                banner
                    .error_detail
                    .contains(&format!("timeout #{expected_attempt}"))
            );
            assert!(creds.load_server_session(id_a.as_str()).unwrap().is_some());

            let (retry_gen, delay) = err_fx
                .connection_timers
                .iter()
                .find_map(|t| match t {
                    ConnectionTimerEffect::Retry {
                        server_id,
                        generation,
                        delay,
                    } if server_id == &id_a => Some((*generation, *delay)),
                    _ => None,
                })
                .expect("must schedule fixed 5s retry timer");
            assert_eq!(delay, Duration::from_secs(5));

            // Stale retry timer is ignored.
            assert!(
                rt.on_retry_timer_elapsed(&id_a, ConnectionGeneration(retry_gen.0.wrapping_sub(1)))
                    .is_empty()
            );

            // Matching retry timer triggers ValidateStoredSession.
            let fire_fx = rt.on_retry_timer_elapsed(&id_a, retry_gen);
            auth_gen = fire_fx
                .tasks
                .iter()
                .find_map(|t| match t {
                    NetworkTask::ValidateStoredSession {
                        server_id,
                        auth_generation,
                        ..
                    } if server_id == &id_a => Some(*auth_generation),
                    _ => None,
                })
                .expect("retry timer must re-issue ValidateStoredSession");
        }

        // 4th failure exhausts retries -> enters ConnectionErrorView and starts 5s ping loop.
        let final_fx = rt.on_session_restored(
            &id_a,
            auth_gen,
            Err(MattermostError::Transport(TransportError::Network(
                "connection refused".to_string(),
            ))),
        );
        assert!(rt.loading_active_view().is_none());
        let err_view = rt
            .connection_error_active_view()
            .expect("must enter ConnectionErrorView after 3 retries");
        assert_eq!(err_view.server_url, "https://a.example.com");
        assert!(err_view.error_detail.contains("connection refused"));
        assert!(!err_view.is_tls_error);
        assert_eq!(err_view.tls_kind, None);
        assert!(creds.load_server_session(id_a.as_str()).unwrap().is_some());
        assert!(final_fx.connection_timers.iter().any(|t| matches!(
            t,
            ConnectionTimerEffect::PingProbe {
                server_id,
                delay,
                ..
            } if server_id == &id_a && *delay == Duration::from_secs(5)
        )));
    }

    #[test]
    fn tls_errors_stop_automatic_retries_immediately_and_show_connection_error_view() {
        for kind in [
            TlsFailureKind::UntrustedCertificate,
            TlsFailureKind::ClientCertificateRequired,
            TlsFailureKind::Other,
        ] {
            let cfg = temp_config_path(&format!("tls-{kind:?}"));
            let creds = InMemoryCredentialStore::default();
            let (mut rt, _) = ServerRuntime::open(
                RuntimeConfig::with_path(Some(cfg.clone())),
                Box::new(creds.clone()),
            )
            .unwrap();
            let (id_a, _) = rt
                .add_server("Alpha".into(), "https://tls.example.com".into(), None, None)
                .unwrap();
            creds.seed_server_session(id_a.as_str(), "https://tls.example.com", "tok-a");

            let (mut rt, boot) =
                ServerRuntime::open(RuntimeConfig::with_path(Some(cfg)), Box::new(creds.clone()))
                    .unwrap();
            let auth_gen = boot
                .tasks
                .iter()
                .find_map(|t| match t {
                    NetworkTask::ValidateStoredSession {
                        server_id,
                        auth_generation,
                        ..
                    } if server_id == &id_a => Some(*auth_generation),
                    _ => None,
                })
                .unwrap();

            let fx = rt.on_session_restored(
                &id_a,
                auth_gen,
                Err(MattermostError::Transport(TransportError::Tls {
                    kind,
                    message: format!("cert failure {kind:?}"),
                })),
            );
            assert!(
                fx.connection_timers.is_empty(),
                "TLS error ({kind:?}) must NOT schedule any retry or ping timer"
            );
            assert!(rt.loading_active_view().is_none());
            assert!(creds.load_server_session(id_a.as_str()).unwrap().is_some());
            let err_view = rt
                .connection_error_active_view()
                .expect("TLS error must show ConnectionErrorView immediately");
            assert!(err_view.is_tls_error);
            assert_eq!(err_view.tls_kind, Some(kind));
            assert!(
                err_view
                    .error_detail
                    .contains(&format!("cert failure {kind:?}"))
            );
        }
    }

    #[test]
    fn background_ping_recovery_repeats_on_transient_stops_on_tls_and_recovers_on_ok() {
        let cfg = temp_config_path("ping-recovery");
        let creds = InMemoryCredentialStore::default();
        let (mut rt, _) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg.clone())),
            Box::new(creds.clone()),
        )
        .unwrap();
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        creds.seed_server_session(id_a.as_str(), "https://a.example.com", "tok-a");

        // Exhaust 3 retries to enter ConnectionErrorView.
        let (mut rt, boot) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg.clone())),
            Box::new(creds.clone()),
        )
        .unwrap();
        let mut auth_gen = boot
            .tasks
            .iter()
            .find_map(|t| match t {
                NetworkTask::ValidateStoredSession {
                    server_id,
                    auth_generation,
                    ..
                } if server_id == &id_a => Some(*auth_generation),
                _ => None,
            })
            .unwrap();
        let mut ping_gen = None;
        for i in 0..4 {
            let fx = rt.on_session_restored(
                &id_a,
                auth_gen,
                Err(MattermostError::Transport(TransportError::Network(
                    format!("down {i}"),
                ))),
            );
            if i < 3 {
                let r_gen = fx
                    .connection_timers
                    .iter()
                    .find_map(|t| match t {
                        ConnectionTimerEffect::Retry { generation, .. } => Some(*generation),
                        _ => None,
                    })
                    .unwrap();
                let fire = rt.on_retry_timer_elapsed(&id_a, r_gen);
                auth_gen = fire
                    .tasks
                    .iter()
                    .find_map(|t| match t {
                        NetworkTask::ValidateStoredSession {
                            auth_generation, ..
                        } => Some(*auth_generation),
                        _ => None,
                    })
                    .unwrap();
            } else {
                ping_gen = fx.connection_timers.iter().find_map(|t| match t {
                    ConnectionTimerEffect::PingProbe { generation, .. } => Some(*generation),
                    _ => None,
                });
            }
        }
        let ping_gen = ping_gen.expect("must schedule PingProbe after retries exhausted");

        // Stale ping timer is ignored.
        assert!(
            rt.on_ping_timer_elapsed(&id_a, ConnectionGeneration(ping_gen.0.wrapping_sub(1)))
                .is_empty()
        );

        // Matching ping timer emits PingServer task.
        let probe_fx = rt.on_ping_timer_elapsed(&id_a, ping_gen);
        assert!(probe_fx.tasks.iter().any(|t| matches!(
            t,
            NetworkTask::PingServer {
                server_id,
                generation,
                server_url,
            } if server_id == &id_a && *generation == ping_gen && server_url == "https://a.example.com"
        )));

        // Transient ping failure updates detail and re-schedules another 5s PingProbe.
        let fail_fx = rt.on_ping_result(
            &id_a,
            ping_gen,
            Err(MattermostError::HttpStatus {
                status: 502,
                message: "Bad Gateway".into(),
            }),
        );
        assert!(
            rt.connection_error_active_view()
                .unwrap()
                .error_detail
                .contains("Bad Gateway")
        );
        let ping_gen_2 = fail_fx
            .connection_timers
            .iter()
            .find_map(|t| match t {
                ConnectionTimerEffect::PingProbe {
                    server_id,
                    generation,
                    delay,
                } if server_id == &id_a && *delay == Duration::from_secs(5) => Some(*generation),
                _ => None,
            })
            .expect("must reschedule 5s ping probe on transient failure");

        // Ok ping recovers automatically: clears error, starts loading, validates stored session.
        let recover_fx = rt.on_ping_result(&id_a, ping_gen_2, Ok(()));
        assert!(rt.connection_error_active_view().is_none());
        assert!(rt.loading_active_view().is_some());
        assert!(recover_fx.connection_timers.iter().any(|t| matches!(
            t,
            ConnectionTimerEffect::LoadingCeiling {
                server_id,
                delay,
                ..
            } if server_id == &id_a && *delay == Duration::from_secs(4)
        )));
        let recovered_auth_gen = recover_fx
            .tasks
            .iter()
            .find_map(|t| match t {
                NetworkTask::ValidateStoredSession {
                    server_id,
                    auth_generation,
                    ..
                } if server_id == &id_a => Some(*auth_generation),
                _ => None,
            })
            .expect("recovery must re-validate stored session");
        rt.on_session_restored(
            &id_a,
            recovered_auth_gen,
            Ok(fake_session("https://a.example.com", "u1", "tok-a")),
        );
        rt.on_workspace_loaded(&id_a);
        assert!(rt.loading_active_view().is_none());
        assert!(rt.connection_error_active_view().is_none());

        // TLS failure during ping probe immediately stops automatic probes.
        let (mut rt2, boot2) =
            ServerRuntime::open(RuntimeConfig::with_path(Some(cfg)), Box::new(creds)).unwrap();
        let mut ag = boot2
            .tasks
            .iter()
            .find_map(|t| match t {
                NetworkTask::ValidateStoredSession {
                    auth_generation, ..
                } => Some(*auth_generation),
                _ => None,
            })
            .unwrap();
        let mut pg = None;
        for i in 0..4 {
            let fx = rt2.on_session_restored(
                &id_a,
                ag,
                Err(MattermostError::Transport(TransportError::Network(
                    format!("down {i}"),
                ))),
            );
            if i < 3 {
                let rg = fx
                    .connection_timers
                    .iter()
                    .find_map(|t| match t {
                        ConnectionTimerEffect::Retry { generation, .. } => Some(*generation),
                        _ => None,
                    })
                    .unwrap();
                ag = rt2
                    .on_retry_timer_elapsed(&id_a, rg)
                    .tasks
                    .iter()
                    .find_map(|t| match t {
                        NetworkTask::ValidateStoredSession {
                            auth_generation, ..
                        } => Some(*auth_generation),
                        _ => None,
                    })
                    .unwrap();
            } else {
                pg = fx.connection_timers.iter().find_map(|t| match t {
                    ConnectionTimerEffect::PingProbe { generation, .. } => Some(*generation),
                    _ => None,
                });
            }
        }
        let tls_stop = rt2.on_ping_result(
            &id_a,
            pg.unwrap(),
            Err(MattermostError::Transport(TransportError::Tls {
                kind: TlsFailureKind::UntrustedCertificate,
                message: "cert expired".into(),
            })),
        );
        assert!(tls_stop.connection_timers.is_empty());
        let ev = rt2.connection_error_active_view().unwrap();
        assert!(ev.is_tls_error);
        assert_eq!(ev.tls_kind, Some(TlsFailureKind::UntrustedCertificate));
    }

    #[test]
    fn manual_retry_clear_cache_isolation_and_safe_browser_url_allowlist() {
        let cfg = temp_config_path("manual-retry-clear-cache");
        let creds = InMemoryCredentialStore::default();
        let (mut rt, _) =
            ServerRuntime::open(RuntimeConfig::with_path(Some(cfg)), Box::new(creds.clone()))
                .unwrap();
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (id_b, _) = rt
            .add_server("Beta".into(), "https://b.example.com".into(), None, None)
            .unwrap();
        creds.seed_server_session(id_a.as_str(), "https://a.example.com", "tok-a");
        rt.sign_in(
            Some(&id_b),
            fake_session("https://b.example.com", "u2", "tok-b"),
        )
        .unwrap();
        rt.on_workspace_loaded(&id_b);

        // Switch to A and hit a TLS error immediately.
        let sw_a = rt.switch_to(&id_a, None).unwrap();
        let ag_a = sw_a
            .tasks
            .iter()
            .find_map(|t| match t {
                NetworkTask::ValidateStoredSession {
                    server_id,
                    auth_generation,
                    ..
                } if server_id == &id_a => Some(*auth_generation),
                _ => None,
            })
            .unwrap();
        rt.on_session_restored(
            &id_a,
            ag_a,
            Err(MattermostError::Transport(TransportError::Tls {
                kind: TlsFailureKind::UntrustedCertificate,
                message: "self-signed".into(),
            })),
        );
        assert!(rt.connection_error_active_view().is_some());

        // Switching to healthy B immediately hides A's error screen and keeps B usable.
        rt.switch_to(&id_b, None).unwrap();
        assert!(rt.connection_error_active_view().is_none());
        rt.on_workspace_loaded(&id_b);

        // Switching back to A preserves A's ConnectionErrorView.
        rt.switch_to(&id_a, None).unwrap();
        assert!(rt.connection_error_active_view().is_some());

        // Retry Now clears error, preserves token, starts 4s loading, re-validates session.
        let retry_fx = rt.retry_connection(&id_a).unwrap();
        assert!(rt.connection_error_active_view().is_none());
        assert!(rt.loading_active_view().is_some());
        assert!(creds.load_server_session(id_a.as_str()).unwrap().is_some());
        assert!(retry_fx.tasks.iter().any(|t| matches!(
            t,
            NetworkTask::ValidateStoredSession { server_id, .. } if server_id == &id_a
        )));
        assert!(retry_fx.connection_timers.iter().any(|t| matches!(
            t,
            ConnectionTimerEffect::LoadingCeiling {
                server_id,
                delay,
                ..
            } if server_id == &id_a && *delay == Duration::from_secs(4)
        )));

        // Clear Cache & Reload on live server B keeps token and emits ReloadActive { clear_caches: true }.
        rt.switch_to(&id_b, None).unwrap();
        let clr_fx = rt.clear_cache_and_reload(&id_b).unwrap();
        assert!(creds.load_server_session(id_b.as_str()).unwrap().is_some());
        assert!(matches!(
            clr_fx.workspace,
            Some(WorkspaceTransition::ReloadActive {
                ref server_id,
                clear_caches: true,
            }) if server_id == &id_b
        ));
        assert!(rt.loading_active_view().is_some());

        // Workspace load failure drives the same retry/TLS state machine.
        let ws_tls = rt.on_workspace_load_failed(
            &id_b,
            MattermostError::Transport(TransportError::Tls {
                kind: TlsFailureKind::Other,
                message: "handshake failed".into(),
            }),
        );
        assert!(ws_tls.connection_timers.is_empty());
        assert!(rt.connection_error_active_view().unwrap().is_tls_error);

        // Open in Browser allowlist: http/https only.
        assert!(is_safe_browser_url("https://mm.example.com"));
        assert!(is_safe_browser_url("http://localhost:8065/team"));
        assert!(is_safe_browser_url("HTTPS://MM.EXAMPLE.COM"));
        assert!(!is_safe_browser_url("javascript:alert(1)"));
        assert!(!is_safe_browser_url("file:///etc/passwd"));
        assert!(!is_safe_browser_url("mailto:admin@example.com"));
        assert!(!is_safe_browser_url(""));
        assert!(!is_safe_browser_url("not a url"));
    }
}
