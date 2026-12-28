mod config;
mod credentials;
mod popouts;
mod runtime;
mod tabs;
mod ui;
mod validation;

pub use config::default_data_dir;
#[cfg(test)]
pub(crate) use config::{ServerConfigEntry, load_config, save_config};
pub(crate) use config::{load_desktop_settings, save_desktop_settings};
pub use credentials::{CredentialScope, KeyringCredentialStore};
#[cfg(test)]
pub use credentials::{CredentialStore, InMemoryCredentialStore};
pub use popouts::{
    MIN_POPOUT_HEIGHT, MIN_POPOUT_WIDTH, PopoutEffect, PopoutTarget, WindowRect,
    channel_popout_bounds, format_popout_link, parse_popout_shortcut, rhs_popout_bounds,
};
pub use runtime::{
    ActiveSessionContext, ConnectionTimerEffect, NavigationTarget, NetworkTask, RuntimeConfig,
    RuntimeEffects, ServerConfirmAction, ServerId, ServerNavigationState, ServerRuntime,
    ShellSignal, TimerEffect, WebSocketEffect, WorkspaceTransition, WsGeneration,
};
#[cfg(test)]
pub use runtime::{
    ConnectionGeneration, LoadingGeneration, RuntimeError, ServerRowBadge, SyncGeneration,
    format_mention_badge,
};
pub use tabs::{
    TabContext, TabScrollOffset, TabShortcut, TabSnapshot, ViewId, format_tab_link,
    format_view_limit_message, parse_tab_shortcut,
};
#[cfg(test)]
pub use tabs::{ViewKind, clamp_tab_drag_x};
pub use ui::{
    AddServerFormState, EditServerFormState, GlobalServerShortcut, ServerSwitcherKeyAction,
    ServerSwitcherState, TabDragState, parse_global_server_shortcut,
};
pub(crate) use ui::{
    render_add_server_modal, render_add_server_onboarding, render_connection_error_view,
    render_connection_retry_banner, render_edit_server_modal, render_incompatible_error_view,
    render_loading_screen, render_server_confirm_modal, render_server_switcher_button,
    render_server_switcher_dropdown, render_tab_bar,
};
pub use validation::{
    ProbeError, ServerProbe, ServerRemoteInfo, is_safe_browser_url,
    validate_server_url_against_entries,
};
#[cfg(test)]
pub use validation::{UrlValidationResult, UrlValidationStatus, is_server_version_compatible};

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

        // Background Posted event on B triggers timer + notification, NOT visible_ws_events.
        let bg_post = rt
            .on_ws_event(
                &id_b,
                gen_b,
                WebSocketEvent::Posted(fake_posted("ch-b", "p1")),
            )
            .expect("valid ws event");
        assert!(bg_post.visible_ws_events.is_empty());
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
    fn view_limit_defaults_to_15_persists_floors_at_server_count_and_tabs_are_ephemeral() {
        let cfg = temp_config_path("view-limit");
        let creds = InMemoryCredentialStore::default();

        // Write a legacy v4 config without view_limit to verify default 15.
        std::fs::write(
            &cfg,
            r#"{
                "version": 4,
                "servers": [
                    { "id": "s1", "name": "Alpha", "url": "https://a.example.com", "order": 0 },
                    { "id": "s2", "name": "Beta", "url": "https://b.example.com", "order": 1 }
                ],
                "last_active_server": 0
            }"#,
        )
        .unwrap();

        let (mut rt, _) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg.clone())),
            Box::new(creds.clone()),
        )
        .unwrap();
        assert_eq!(rt.view_limit(), 15);
        assert_eq!(rt.total_view_count(), 2);

        // Flooring: setting below server count (2) floors at 2.
        rt.set_view_limit(1).unwrap();
        assert_eq!(rt.view_limit(), 2);

        // Adding a 3rd server auto-bumps view_limit to 3 and persists it.
        rt.add_server("Gamma".into(), "https://c.example.com".into(), None, None)
            .unwrap();
        assert_eq!(rt.view_limit(), 3);
        assert_eq!(rt.total_view_count(), 3);

        // Persisted JSON contains view_limit: 3 and no tabs field.
        let raw = std::fs::read_to_string(&cfg).unwrap();
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(json["view_limit"], 3);
        assert!(json.get("tabs").is_none());

        // Set limit higher, open a secondary tab, restart -> secondary tab is NOT restored.
        rt.set_view_limit(5).unwrap();
        let id_s1 = ServerId("s1".into());
        rt.open_new_tab(&id_s1, None).unwrap();
        assert_eq!(rt.total_view_count(), 4);

        let (reloaded, _) =
            ServerRuntime::open(RuntimeConfig::with_path(Some(cfg)), Box::new(creds)).unwrap();
        assert_eq!(reloaded.view_limit(), 5);
        assert_eq!(reloaded.total_view_count(), 3);
        assert_eq!(reloaded.tab_bar_snapshot(&id_s1).unwrap().tabs.len(), 1);
    }

    #[test]
    fn tabs_primary_invariant_neighbor_promotion_cloning_and_global_view_limit() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (id_b, _) = rt
            .add_server("Beta".into(), "https://b.example.com".into(), None, None)
            .unwrap();

        // Set global view_limit = 4 across both servers (2 primary tabs already open).
        rt.set_view_limit(4).unwrap();
        assert_eq!(rt.total_view_count(), 2);

        // Closing the last tab on a server is a no-op.
        let primary_a = rt.active_tab_snapshot(&id_a).unwrap().id;
        let noop = rt.close_tab(&id_a, &primary_a, None).unwrap();
        assert!(noop.is_empty());
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 1);

        // Opening a new tab clones the current tab's active team & channel.
        let ctx_a = TabContext {
            team_id: Some("t1".into()),
            team_name: Some("Core".into()),
            channel_id: Some("c-gen".into()),
            channel_name: Some("General".into()),
            active_thread_root_id: Some("r1".into()),
            rhs_mode: crate::search::RhsMode::Thread,
            rhs_query: Some("needle".into()),
            scroll_offset: Some(TabScrollOffset::from_px(12, -4.5)),
        };
        let (tab_a2, _) = rt.open_new_tab(&id_a, Some(ctx_a)).unwrap();
        let snap_a2 = rt.active_tab_snapshot(&id_a).unwrap();
        assert_eq!(snap_a2.id, tab_a2);
        assert!(!snap_a2.is_primary);
        assert_eq!(snap_a2.team_id.as_deref(), Some("t1"));
        assert_eq!(snap_a2.channel_id.as_deref(), Some("c-gen"));
        assert!(snap_a2.active_thread_root_id.is_none());

        // Open 1 more tab on B -> hits global limit of 4 across all servers.
        let (tab_b2, _) = rt.open_new_tab(&id_b, None).unwrap();
        assert_eq!(rt.total_view_count(), 4);
        assert!(rt.is_view_limit_reached());
        assert!(
            rt.tab_bar_snapshot(&id_a)
                .unwrap()
                .view_limit_message
                .contains("across all servers")
        );

        let err = rt.open_new_tab(&id_a, None).unwrap_err();
        assert_eq!(err, RuntimeError::ViewLimitReached { limit: 4 });
        assert!(err.to_string().contains("across all servers"));

        // Close tab on B to free a slot, then open a 3rd tab on A.
        rt.close_tab(&id_b, &tab_b2, None).unwrap();
        let (tab_a3, _) = rt.open_new_tab(&id_a, None).unwrap();

        // Order on A is [primary_a, tab_a2, tab_a3].
        // Closing primary_a (index 0) promotes neighbor index + 1 (tab_a2).
        rt.close_tab(&id_a, &primary_a, None).unwrap();
        let bar = rt.tab_bar_snapshot(&id_a).unwrap();
        assert_eq!(bar.tabs.len(), 2);
        assert_eq!(bar.tabs[0].id, tab_a2);
        assert!(bar.tabs[0].is_primary);
        assert_eq!(bar.tabs[1].id, tab_a3);
        assert!(!bar.tabs[1].is_primary);

        // Now close tab_a3 (index 1) while A is active: promotes neighbor index - 1 (tab_a2).
        rt.switch_to(&id_a, None).unwrap();
        rt.switch_tab(&id_a, &tab_a3, None).unwrap();
        let close_fx = rt.close_tab(&id_a, &tab_a3, None).unwrap();
        assert!(matches!(
            close_fx.workspace,
            Some(WorkspaceTransition::ActivateTab { ref server_id, ref tab })
                if server_id == &id_a && tab.id == tab_a2
        ));
        let bar = rt.tab_bar_snapshot(&id_a).unwrap();
        assert_eq!(bar.tabs.len(), 1);
        assert_eq!(bar.tabs[0].kind, ViewKind::Tab);
        assert!(bar.tabs[0].is_primary);
        assert_eq!(bar.active_tab_id, Some(tab_a2.clone()));

        // Re-open one tab and close index 1 while it is primary -> promotes index - 1 (index 0).
        let (tab_a4, _) = rt.open_new_tab(&id_a, None).unwrap();
        rt.close_tab(&id_a, &tab_a2, None).unwrap(); // tab_a4 becomes primary (index 0)
        let (tab_a5, _) = rt.open_new_tab(&id_a, None).unwrap();
        rt.switch_tab(&id_a, &tab_a4, None).unwrap();
        rt.close_tab(&id_a, &tab_a4, None).unwrap();
        assert!(rt.tab_bar_snapshot(&id_a).unwrap().tabs[0].is_primary);
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs[0].id, tab_a5);
    }

    #[test]
    fn server_switch_restores_last_active_tab_and_cycling_wraps() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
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

        rt.switch_to(&id_a, None).unwrap();
        let tab_a1 = rt.active_tab_snapshot(&id_a).unwrap().id;
        let (tab_a2, _) = rt
            .open_new_tab(
                &id_a,
                Some(TabContext {
                    team_id: Some("t1".into()),
                    team_name: Some("Eng".into()),
                    channel_id: Some("c1".into()),
                    channel_name: Some("Town Square".into()),
                    ..Default::default()
                }),
            )
            .unwrap();
        let (tab_a3, _) = rt
            .open_new_tab(
                &id_a,
                Some(TabContext {
                    team_id: Some("t1".into()),
                    team_name: Some("Eng".into()),
                    channel_id: Some("c2".into()),
                    channel_name: Some("Off-Topic".into()),
                    ..Default::default()
                }),
            )
            .unwrap();

        // Cycle wraps: from index 2 (tab_a3) +1 -> index 0 (tab_a1); -1 -> tab_a3.
        rt.cycle_tab(&id_a, 1, None).unwrap();
        assert_eq!(rt.active_tab_snapshot(&id_a).unwrap().id, tab_a1);
        rt.cycle_tab(&id_a, -1, None).unwrap();
        assert_eq!(rt.active_tab_snapshot(&id_a).unwrap().id, tab_a3);
        rt.switch_tab_by_number(&id_a, 2, None).unwrap();
        assert_eq!(rt.active_tab_snapshot(&id_a).unwrap().id, tab_a2);

        // Switch to B and back to A -> restores tab_a2.
        rt.switch_to(&id_b, None).unwrap();
        let sw_back = rt.switch_to(&id_a, None).unwrap();
        assert!(matches!(
            sw_back.workspace,
            Some(WorkspaceTransition::Activate {
                restore_nav: Some(ref nav),
                ..
            }) if nav.selected_channel_id.as_deref() == Some("c2")
        ));
        assert_eq!(rt.active_tab_snapshot(&id_a).unwrap().id, tab_a2);
    }

    #[test]
    fn tab_title_disambiguation_and_live_per_tab_badges_cap_at_99_plus() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (_, sign_fx) = rt
            .sign_in(
                Some(&id_a),
                fake_session("https://a.example.com", "u1", "tok-a"),
            )
            .unwrap();
        let ws_gen = match &sign_fx.ws[0] {
            WebSocketEffect::Connect { generation, .. } => *generation,
            other => panic!("expected Connect, got {other:?}"),
        };

        let tab1 = rt.active_tab_snapshot(&id_a).unwrap().id;
        rt.sync_active_tab_context(
            &id_a,
            TabContext {
                team_id: Some("t1".into()),
                team_name: Some("Alpha Team".into()),
                channel_id: Some("c1".into()),
                channel_name: Some("General".into()),
                ..Default::default()
            },
        );
        // Before duplication: plain channel title.
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs[0].title, "General");

        // Second tab with same channel name on a different team -> disambiguated!
        let (tab2, _) = rt.open_new_tab(&id_a, None).unwrap();
        rt.sync_active_tab_context(
            &id_a,
            TabContext {
                team_id: Some("t2".into()),
                team_name: Some("Beta Team".into()),
                channel_id: Some("c2".into()),
                channel_name: Some("General".into()),
                ..Default::default()
            },
        );
        // Third tab with unique channel name -> NOT disambiguated.
        let (tab3, _) = rt.open_new_tab(&id_a, None).unwrap();
        rt.sync_active_tab_context(
            &id_a,
            TabContext {
                team_id: Some("t2".into()),
                team_name: Some("Beta Team".into()),
                channel_id: Some("c3".into()),
                channel_name: Some("Deploys".into()),
                ..Default::default()
            },
        );

        let bar = rt.tab_bar_snapshot(&id_a).unwrap();
        assert_eq!(bar.tabs[0].title, "General - Alpha Team");
        assert_eq!(bar.tabs[1].title, "General - Beta Team");
        assert_eq!(bar.tabs[2].title, "Deploys");

        // Live WS Posted on non-active tab1 channel bumps unread dot, and mention bumps count.
        let mut posted = fake_posted("c1", "p-1");
        posted.mentions = vec!["u1".into()];
        let fx = rt
            .on_ws_event(&id_a, ws_gen, WebSocketEvent::Posted(posted))
            .unwrap();
        assert!(fx.shell.contains(&ShellSignal::TabsChanged));
        assert_eq!(
            rt.tab_bar_snapshot(&id_a).unwrap().tabs[0].badge,
            ServerRowBadge::Mentions("1".into())
        );

        // Active tab3 is unaffected by c1 post.
        assert_eq!(
            rt.tab_bar_snapshot(&id_a).unwrap().tabs[2].badge,
            ServerRowBadge::None
        );

        // Sidebar unread sync caps mention badge at 99+ and supports plain unread dots.
        rt.update_channel_unreads_for_tabs(&id_a, "c1", true, 125);
        rt.update_channel_unreads_for_tabs(&id_a, "c2", true, 0);
        let bar = rt.tab_bar_snapshot(&id_a).unwrap();
        assert_eq!(bar.tabs[0].id, tab1);
        assert_eq!(bar.tabs[0].badge, ServerRowBadge::Mentions("99+".into()));
        assert_eq!(bar.tabs[1].id, tab2);
        assert_eq!(bar.tabs[1].badge, ServerRowBadge::UnreadDot);
        assert_eq!(bar.tabs[2].id, tab3);
        assert_eq!(bar.tabs[2].badge, ServerRowBadge::None);
    }

    #[test]
    fn shared_drafts_sync_per_server_and_channel_and_teardown_collapses_secondary_tabs() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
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
        let (_, sign_b) = rt
            .sign_in(
                Some(&id_b),
                fake_session("https://b.example.com", "u2", "tok-b"),
            )
            .unwrap();
        let sync_b = sign_b
            .tasks
            .iter()
            .find_map(|t| match t {
                NetworkTask::FetchTeamsUnread { generation, .. } => Some(*generation),
                _ => None,
            })
            .unwrap();

        let mk_draft = |text: &str| ComposerDraft {
            text: text.into(),
            priority: MessagePriorityState::default(),
            attachments: Vec::new(),
            show_formatting: false,
        };

        // Drafts keyed by (server_id, channel_or_thread_id).
        rt.save_draft(&id_a, "channel:c1".into(), mk_draft("alpha c1"));
        rt.save_draft(&id_a, "channel:c2".into(), mk_draft("alpha c2"));
        rt.save_draft(&id_b, "channel:c1".into(), mk_draft("beta c1"));
        assert_eq!(rt.draft(&id_a, "channel:c1").unwrap().text, "alpha c1");
        assert_eq!(rt.draft(&id_a, "channel:c2").unwrap().text, "alpha c2");
        assert_eq!(rt.draft(&id_b, "channel:c1").unwrap().text, "beta c1");

        // Sign out collapses secondary tabs and clears drafts on A only.
        rt.switch_to(&id_a, None).unwrap();
        rt.open_new_tab(&id_a, None).unwrap();
        rt.open_new_tab(&id_b, None).unwrap();
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 2);
        assert_eq!(rt.tab_bar_snapshot(&id_b).unwrap().tabs.len(), 2);

        rt.sign_out().unwrap();
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 1);
        assert!(rt.draft(&id_a, "channel:c1").is_none());
        assert_eq!(rt.tab_bar_snapshot(&id_b).unwrap().tabs.len(), 2);
        assert_eq!(rt.draft(&id_b, "channel:c1").unwrap().text, "beta c1");

        // ClearServerData collapses secondary tabs.
        rt.sign_in(
            Some(&id_a),
            fake_session("https://a.example.com", "u1", "tok-a2"),
        )
        .unwrap();
        rt.open_new_tab(&id_a, None).unwrap();
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 2);
        rt.execute_confirm(ServerConfirmAction::ClearServerData {
            server_id: id_a.clone(),
            server_name: "Alpha".into(),
        })
        .unwrap();
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 1);

        // Inactive 401 Unauthorized collapses secondary tabs and clears drafts on B.
        rt.switch_to(&id_a, None).unwrap();
        assert_eq!(rt.tab_bar_snapshot(&id_b).unwrap().tabs.len(), 2);
        rt.finish_unread_sync(
            &id_b,
            sync_b,
            Err(MattermostError::Unauthorized {
                status: Some(401),
                message: "401".into(),
            }),
        );
        assert_eq!(rt.tab_bar_snapshot(&id_b).unwrap().tabs.len(), 1);
        assert!(rt.draft(&id_b, "channel:c1").is_none());

        // RemoveServer removes all tabs for that server.
        rt.execute_confirm(ServerConfirmAction::RemoveServer {
            server_id: id_b.clone(),
            server_name: "Beta".into(),
        })
        .unwrap();
        assert!(rt.tab_bar_snapshot(&id_b).is_none());
        assert_eq!(rt.total_view_count(), 1);
    }

    #[test]
    fn tab_shortcuts_parse_cleanly_on_macos_and_non_macos_without_server_shortcut_conflicts() {
        // Non-macOS (Ctrl = primary)
        assert_eq!(
            parse_tab_shortcut("t", true, false, false, false, false),
            Some(TabShortcut::NewTab)
        );
        assert_eq!(
            parse_tab_shortcut("n", true, false, false, false, false),
            Some(TabShortcut::NewWindow)
        );
        assert_eq!(
            parse_tab_shortcut("n", true, true, false, false, false),
            None
        );
        assert_eq!(
            parse_tab_shortcut("w", true, false, false, false, false),
            Some(TabShortcut::CloseTab)
        );
        assert_eq!(
            parse_tab_shortcut("w", true, true, false, false, false),
            Some(TabShortcut::CloseWindow)
        );
        assert_eq!(
            parse_tab_shortcut("tab", true, false, false, false, false),
            Some(TabShortcut::NextTab)
        );
        assert_eq!(
            parse_tab_shortcut("tab", true, true, false, false, false),
            Some(TabShortcut::PreviousTab)
        );
        assert_eq!(
            parse_tab_shortcut("1", true, false, false, false, false),
            Some(TabShortcut::SwitchToNumber(1))
        );
        assert_eq!(
            parse_tab_shortcut("9", true, false, false, false, false),
            Some(TabShortcut::SwitchToNumber(9))
        );
        assert_eq!(
            parse_tab_shortcut("r", true, false, false, false, false),
            Some(TabShortcut::Reload)
        );
        assert_eq!(
            parse_tab_shortcut("r", true, true, false, false, false),
            Some(TabShortcut::HardReload)
        );
        // Ctrl+Shift+1..9 belongs to Server Switcher on Win/Linux, NOT Tab switching.
        assert_eq!(
            parse_tab_shortcut("2", true, true, false, false, false),
            None
        );
        assert_eq!(
            parse_global_server_shortcut("2", true, true, false, false, false),
            Some(GlobalServerShortcut::SwitchToNumber(2))
        );

        // macOS (Cmd = platform = primary; Ctrl+Tab stays Ctrl)
        assert_eq!(
            parse_tab_shortcut("t", false, false, false, true, true),
            Some(TabShortcut::NewTab)
        );
        assert_eq!(
            parse_tab_shortcut("n", false, false, false, true, true),
            Some(TabShortcut::NewWindow)
        );
        assert_eq!(
            parse_tab_shortcut("w", false, false, false, true, true),
            Some(TabShortcut::CloseTab)
        );
        assert_eq!(
            parse_tab_shortcut("w", false, true, false, true, true),
            Some(TabShortcut::CloseWindow)
        );
        assert_eq!(
            parse_tab_shortcut("tab", true, false, false, false, true),
            Some(TabShortcut::NextTab)
        );
        assert_eq!(
            parse_tab_shortcut("tab", true, true, false, false, true),
            Some(TabShortcut::PreviousTab)
        );
        assert_eq!(
            parse_tab_shortcut("3", false, false, false, true, true),
            Some(TabShortcut::SwitchToNumber(3))
        );
        assert_eq!(
            parse_tab_shortcut("r", false, false, false, true, true),
            Some(TabShortcut::Reload)
        );
        assert_eq!(
            parse_tab_shortcut("r", false, true, false, true, true),
            Some(TabShortcut::HardReload)
        );
        // Cmd+Ctrl+2 belongs to Server Switcher on macOS, NOT Tab switching.
        assert_eq!(
            parse_tab_shortcut("2", true, false, false, true, true),
            None
        );
        assert_eq!(
            parse_global_server_shortcut("2", true, false, false, true, true),
            Some(GlobalServerShortcut::SwitchToNumber(2))
        );
    }

    #[test]
    fn move_tab_reorders_horizontally_selects_moved_tab_and_preserves_primary() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
        let (id_a, _) = rt
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        rt.sign_in(
            Some(&id_a),
            fake_session("https://a.example.com", "u1", "tok-a"),
        )
        .unwrap();

        let tab1 = rt.active_tab_snapshot(&id_a).unwrap().id;
        rt.sync_active_tab_context(
            &id_a,
            TabContext {
                team_id: Some("t1".into()),
                team_name: Some("Eng".into()),
                channel_id: Some("c1".into()),
                channel_name: Some("Town Square".into()),
                ..Default::default()
            },
        );
        let (tab2, _) = rt.open_new_tab(&id_a, None).unwrap();
        rt.sync_active_tab_context(
            &id_a,
            TabContext {
                team_id: Some("t1".into()),
                team_name: Some("Eng".into()),
                channel_id: Some("c2".into()),
                channel_name: Some("Off-Topic".into()),
                ..Default::default()
            },
        );
        let (tab3, _) = rt.open_new_tab(&id_a, None).unwrap();
        rt.sync_active_tab_context(
            &id_a,
            TabContext {
                team_id: Some("t1".into()),
                team_name: Some("Eng".into()),
                channel_id: Some("c3".into()),
                channel_name: Some("Deploys".into()),
                ..Default::default()
            },
        );

        // Order is [tab1 (primary), tab2, tab3 (active)].
        // Move tab3 to index 0 (left of tab1) -> [tab3, tab1, tab2], selects tab3.
        let fx_left = rt
            .move_tab(
                &id_a,
                &tab3,
                &tab1,
                Some(TabContext {
                    team_id: Some("t1".into()),
                    team_name: Some("Eng".into()),
                    channel_id: Some("c3".into()),
                    channel_name: Some("Deploys".into()),
                    ..Default::default()
                }),
            )
            .unwrap();
        assert!(fx_left.shell.contains(&ShellSignal::TabsChanged));
        let bar = rt.tab_bar_snapshot(&id_a).unwrap();
        let ids: Vec<_> = bar.tabs.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, vec![tab3.clone(), tab1.clone(), tab2.clone()]);
        assert_eq!(bar.active_tab_id, Some(tab3.clone()));
        assert!(bar.tabs[1].is_primary, "primary flag must stay on tab1");
        assert!(!bar.tabs[0].is_primary);

        // Move non-active tab1 to index 2 (right of tab2) -> [tab3, tab2, tab1], selects tab1.
        let fx_right = rt.move_tab(&id_a, &tab1, &tab2, None).unwrap();
        assert!(fx_right.shell.contains(&ShellSignal::TabsChanged));
        assert!(matches!(
            fx_right.workspace,
            Some(WorkspaceTransition::ActivateTab { ref tab, .. }) if tab.id == tab1
        ));
        let bar = rt.tab_bar_snapshot(&id_a).unwrap();
        let ids: Vec<_> = bar.tabs.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, vec![tab3.clone(), tab2.clone(), tab1.clone()]);
        assert_eq!(bar.active_tab_id, Some(tab1.clone()));
        assert!(bar.tabs[2].is_primary);

        // Moving to its own position while already active is a no-op.
        let noop = rt.move_tab(&id_a, &tab1, &tab1, None).unwrap();
        assert!(noop.is_empty());

        // Moving a non-active tab onto itself still selects it.
        let self_sel = rt.move_tab(&id_a, &tab2, &tab2, None).unwrap();
        assert!(matches!(
            self_sel.workspace,
            Some(WorkspaceTransition::ActivateTab { ref tab, .. }) if tab.id == tab2
        ));
        assert_eq!(
            rt.tab_bar_snapshot(&id_a).unwrap().active_tab_id,
            Some(tab2)
        );

        // Error guards for unknown server / unknown view.
        assert!(matches!(
            rt.move_tab(&ServerId("missing".into()), &tab1, &tab3, None),
            Err(RuntimeError::UnknownServer(_))
        ));
        assert!(matches!(
            rt.move_tab(&id_a, &ViewId("ghost".into()), &tab1, None),
            Err(RuntimeError::UnknownView(_))
        ));
        assert!(matches!(
            rt.move_tab(&id_a, &tab1, &ViewId("ghost".into()), None),
            Err(RuntimeError::UnknownView(_))
        ));
    }

    #[test]
    fn open_channel_in_new_tab_sets_target_preserves_leaving_and_enforces_global_view_limit() {
        let creds = InMemoryCredentialStore::default();
        let mut rt = ServerRuntime::empty(RuntimeConfig::with_path(None), Box::new(creds));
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
        rt.switch_to(&id_a, None).unwrap();

        let tab1 = rt.active_tab_snapshot(&id_a).unwrap().id;
        let leaving = TabContext {
            team_id: Some("t1".into()),
            team_name: Some("Eng".into()),
            channel_id: Some("c-town".into()),
            channel_name: Some("Town Square".into()),
            ..Default::default()
        };
        let target = TabContext {
            team_id: Some("t1".into()),
            team_name: Some("Eng".into()),
            channel_id: Some("c-dm".into()),
            channel_name: Some("alice".into()),
            ..Default::default()
        };

        // Unknown server rejected.
        assert!(matches!(
            rt.open_channel_in_new_tab(&ServerId("missing".into()), target.clone(), None),
            Err(RuntimeError::UnknownServer(_))
        ));

        // Opens channel in new secondary Tab, selects it, preserves tab1's leaving context.
        let (tab2, fx) = rt
            .open_channel_in_new_tab(&id_a, target, Some(leaving))
            .unwrap();
        assert_ne!(tab2, tab1);
        assert!(fx.shell.contains(&ShellSignal::TabsChanged));
        assert!(matches!(
            fx.workspace,
            Some(WorkspaceTransition::ActivateTab { ref server_id, ref tab })
                if server_id == &id_a
                    && tab.id == tab2
                    && tab.channel_id.as_deref() == Some("c-dm")
                    && !tab.is_primary
        ));
        let bar = rt.tab_bar_snapshot(&id_a).unwrap();
        assert_eq!(bar.tabs.len(), 2);
        assert_eq!(bar.tabs[0].channel_id.as_deref(), Some("c-town"));
        assert!(bar.tabs[0].is_primary);
        assert_eq!(bar.tabs[1].channel_id.as_deref(), Some("c-dm"));
        assert!(!bar.tabs[1].is_primary);
        assert_eq!(bar.active_tab_id, Some(tab2));

        // Global view_limit (3 across both servers: A has 2, B has 1) blocks another Tab.
        rt.set_view_limit(3).unwrap();
        assert!(rt.is_view_limit_reached());
        let err = rt
            .open_channel_in_new_tab(
                &id_a,
                TabContext {
                    team_id: Some("t1".into()),
                    team_name: Some("Eng".into()),
                    channel_id: Some("c-off".into()),
                    channel_name: Some("Off-Topic".into()),
                    ..Default::default()
                },
                None,
            )
            .unwrap_err();
        assert!(matches!(err, RuntimeError::ViewLimitReached { limit: 3 }));
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 2);
    }

    #[test]
    fn format_tab_link_and_clamp_tab_drag_x_cover_all_cases() {
        // Channel links (public & private)
        assert_eq!(
            format_tab_link(
                "https://mm.example.com/",
                Some("eng"),
                Some("town-square"),
                Some("O"),
                None,
                None
            ),
            "https://mm.example.com/eng/channels/town-square"
        );
        assert_eq!(
            format_tab_link(
                "https://mm.example.com",
                Some("eng"),
                Some("secret"),
                Some("P"),
                None,
                None
            ),
            "https://mm.example.com/eng/channels/secret"
        );
        // DM with and without resolved teammate username
        assert_eq!(
            format_tab_link(
                "https://mm.example.com",
                Some("eng"),
                Some("u1__u2"),
                Some("D"),
                Some("alice"),
                None
            ),
            "https://mm.example.com/eng/messages/@alice"
        );
        assert_eq!(
            format_tab_link(
                "https://mm.example.com",
                Some("eng"),
                Some("u1__u2"),
                Some("D"),
                None,
                None
            ),
            "https://mm.example.com/eng/messages/u1__u2"
        );
        // Group message
        assert_eq!(
            format_tab_link(
                "https://mm.example.com",
                Some("eng"),
                Some("gm-hash"),
                Some("G"),
                None,
                None
            ),
            "https://mm.example.com/eng/messages/gm-hash"
        );
        // Thread permalink takes precedence
        assert_eq!(
            format_tab_link(
                "https://mm.example.com/",
                Some("eng"),
                Some("town-square"),
                Some("O"),
                None,
                Some("post123")
            ),
            "https://mm.example.com/eng/pl/post123"
        );
        // Fallbacks: team only, bare server URL
        assert_eq!(
            format_tab_link(
                "https://mm.example.com/",
                Some("eng"),
                None,
                None,
                None,
                None
            ),
            "https://mm.example.com/eng"
        );
        assert_eq!(
            format_tab_link("https://mm.example.com/", None, None, None, None, None),
            "https://mm.example.com"
        );

        // Horizontal X-axis drag clamping
        assert_eq!(clamp_tab_drag_x(-20.0, 0.0, 500.0, 10.0, 120.0), 0.0);
        assert_eq!(clamp_tab_drag_x(100.0, 50.0, 500.0, 10.0, 120.0), 40.0);
        assert_eq!(clamp_tab_drag_x(900.0, 50.0, 500.0, 10.0, 120.0), 380.0);
        assert_eq!(clamp_tab_drag_x(80.0, 50.0, 100.0, 10.0, 150.0), 0.0);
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

    fn setup_two_connected_servers(
        label: &str,
    ) -> (
        ServerRuntime,
        InMemoryCredentialStore,
        ServerId,
        ServerId,
        WsGeneration,
        WsGeneration,
    ) {
        let cfg = temp_config_path(label);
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
        let (_, eff_a) = rt
            .sign_in(
                Some(&id_a),
                fake_session("https://a.example.com", "u1", "tok-a"),
            )
            .unwrap();
        let (_, eff_b) = rt
            .sign_in(
                Some(&id_b),
                fake_session("https://b.example.com", "u2", "tok-b"),
            )
            .unwrap();
        let gen_a = match &eff_a.ws[0] {
            WebSocketEffect::Connect { generation, .. } => *generation,
            other => panic!("expected Connect for A, got {other:?}"),
        };
        let gen_b = match &eff_b.ws[0] {
            WebSocketEffect::Connect { generation, .. } => *generation,
            other => panic!("expected Connect for B, got {other:?}"),
        };
        rt.switch_to(&id_a, None).unwrap();
        (rt, creds, id_a, id_b, gen_a, gen_b)
    }

    #[test]
    fn adr0004_switch_away_with_zero_popout_refs_evicts_caches_keeps_background_state() {
        let (mut rt, _creds, id_a, id_b, gen_a, _gen_b) =
            setup_two_connected_servers("adr0004-switch-evict");

        assert!(rt.is_server_visible(&id_a));
        assert!(!rt.is_server_visible(&id_b));
        assert_eq!(rt.visibility_ref_count(&id_a), 0);

        let sw = rt.switch_to(&id_b, None).unwrap();
        assert_eq!(sw.evict_caches, vec![id_a.clone()]);
        assert!(sw.ws.is_empty(), "background WS must stay connected");
        assert!(!rt.is_server_visible(&id_a));
        assert!(rt.is_server_visible(&id_b));

        // Inactive Server A still runs lightweight WS unread sync + notifications,
        // without routing into visible_ws_events.
        let post_fx = rt
            .on_ws_event(
                &id_a,
                gen_a,
                WebSocketEvent::Posted(fake_posted("ch-a", "p1")),
            )
            .expect("WS event accepted for background server");
        assert!(post_fx.visible_ws_events.is_empty());
        assert_eq!(post_fx.timers.len(), 1);
        assert_eq!(post_fx.notifications.len(), 1);
    }

    #[test]
    fn adr0004_visibility_refcount_retains_caches_and_routes_ws_events_across_switch() {
        let (mut rt, _creds, id_a, id_b, gen_a, gen_b) =
            setup_two_connected_servers("adr0004-retain-ws");

        let unknown = ServerId("missing".into());
        assert!(matches!(
            rt.retain_server_visibility(&unknown),
            Err(RuntimeError::UnknownServer(id)) if id == unknown
        ));

        // Hold two visibility refs (simulating two open Popout Windows for Server A).
        assert!(rt.retain_server_visibility(&id_a).unwrap().is_empty());
        assert!(rt.retain_server_visibility(&id_a).unwrap().is_empty());
        assert_eq!(rt.visibility_ref_count(&id_a), 2);

        // Switching main window A -> B retains A's caches.
        let sw = rt.switch_to(&id_b, None).unwrap();
        assert!(sw.evict_caches.is_empty());
        assert!(rt.is_server_visible(&id_a));
        assert!(rt.is_server_visible(&id_b));

        // Live WS event on inactive-but-visible A routes to visible_ws_events keyed by id_a.
        let fx_a = rt
            .on_ws_event(
                &id_a,
                gen_a,
                WebSocketEvent::Posted(fake_posted("ch-a", "p-visible")),
            )
            .expect("visible ws event for A");
        assert_eq!(fx_a.visible_ws_events.len(), 1);
        assert_eq!(fx_a.visible_ws_events[0].server_id, id_a);
        assert!(matches!(
            fx_a.visible_ws_events[0].event,
            WebSocketEvent::Posted(_)
        ));
        assert_eq!(fx_a.notifications.len(), 1);
        assert_eq!(fx_a.timers.len(), 1);

        // Active B continues routing to visible_ws_events keyed by id_b.
        let fx_b = rt
            .on_ws_event(
                &id_b,
                gen_b,
                WebSocketEvent::Posted(fake_posted("ch-b", "p-active")),
            )
            .expect("visible ws event for B");
        assert_eq!(fx_b.visible_ws_events.len(), 1);
        assert_eq!(fx_b.visible_ws_events[0].server_id, id_b);
        assert!(fx_b.notifications.is_empty());

        // Closing first popout (2 -> 1) does NOT evict A.
        let rel1 = rt.release_server_visibility(&id_a);
        assert!(rel1.evict_caches.is_empty());
        assert_eq!(rt.visibility_ref_count(&id_a), 1);
        assert!(rt.is_server_visible(&id_a));

        // Closing last popout on inactive A (1 -> 0) evicts A immediately.
        let rel2 = rt.release_server_visibility(&id_a);
        assert_eq!(rel2.evict_caches, vec![id_a.clone()]);
        assert_eq!(rt.visibility_ref_count(&id_a), 0);
        assert!(!rt.is_server_visible(&id_a));

        // After eviction, WS events on A no longer enter visible_ws_events.
        let post_after = rt
            .on_ws_event(
                &id_a,
                gen_a,
                WebSocketEvent::Posted(fake_posted("ch-a", "p-hidden")),
            )
            .expect("background ws event for A");
        assert!(post_after.visible_ws_events.is_empty());

        // Extra release below zero is a no-op.
        assert!(rt.release_server_visibility(&id_a).is_empty());
        assert!(rt.release_server_visibility(&unknown).is_empty());
    }

    #[test]
    fn adr0004_releasing_ref_on_active_server_retains_until_switch() {
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("adr0004-active-release");

        rt.retain_server_visibility(&id_a).unwrap();
        let rel = rt.release_server_visibility(&id_a);
        assert!(rel.evict_caches.is_empty());
        assert!(rt.is_server_visible(&id_a));

        let sw = rt.switch_to(&id_b, None).unwrap();
        assert_eq!(sw.evict_caches, vec![id_a]);
    }

    #[test]
    fn adr0004_teardown_paths_evict_even_with_open_visibility_refs() {
        // sign_out
        let (mut rt, _creds, id_a, _id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("adr0004-teardown-signout");
        rt.retain_server_visibility(&id_a).unwrap();
        let fx = rt.sign_out().unwrap();
        assert_eq!(fx.evict_caches, vec![id_a.clone()]);
        assert_eq!(rt.visibility_ref_count(&id_a), 0);

        // clear_server_data
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("adr0004-teardown-clear-one");
        rt.retain_server_visibility(&id_b).unwrap();
        let fx = rt
            .execute_confirm(ServerConfirmAction::ClearServerData {
                server_id: id_b.clone(),
                server_name: "Beta".into(),
            })
            .unwrap();
        assert_eq!(fx.evict_caches, vec![id_b.clone()]);
        assert_eq!(rt.visibility_ref_count(&id_b), 0);
        assert!(rt.is_server_visible(&id_a));

        // clear_all_data
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("adr0004-teardown-clear-all");
        rt.retain_server_visibility(&id_a).unwrap();
        rt.retain_server_visibility(&id_b).unwrap();
        let fx = rt
            .execute_confirm(ServerConfirmAction::ClearAllData)
            .unwrap();
        assert!(fx.evict_caches.contains(&id_a));
        assert!(fx.evict_caches.contains(&id_b));
        assert_eq!(rt.visibility_ref_count(&id_a), 0);
        assert_eq!(rt.visibility_ref_count(&id_b), 0);

        // remove_server
        let (mut rt, _creds, _id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("adr0004-teardown-remove");
        rt.retain_server_visibility(&id_b).unwrap();
        let fx = rt
            .execute_confirm(ServerConfirmAction::RemoveServer {
                server_id: id_b.clone(),
                server_name: "Beta".into(),
            })
            .unwrap();
        assert_eq!(fx.evict_caches, vec![id_b.clone()]);
        assert_eq!(rt.visibility_ref_count(&id_b), 0);

        // edit_server with URL change
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("adr0004-teardown-edit-url");
        rt.retain_server_visibility(&id_b).unwrap();
        let same_url_fx = rt
            .edit_server(&id_b, "Beta Renamed".into(), "https://b.example.com".into())
            .unwrap();
        assert!(same_url_fx.evict_caches.is_empty());
        assert_eq!(rt.visibility_ref_count(&id_b), 1);

        let url_fx = rt
            .edit_server(&id_b, "Beta Moved".into(), "https://b2.example.com".into())
            .unwrap();
        assert_eq!(url_fx.evict_caches, vec![id_b.clone()]);
        assert_eq!(rt.visibility_ref_count(&id_b), 0);
        assert!(rt.is_server_visible(&id_a));

        // inactive 401 eviction
        let (mut rt, _creds, _id_a, id_b, _gen_a, gen_b) =
            setup_two_connected_servers("adr0004-teardown-401");
        rt.retain_server_visibility(&id_b).unwrap();
        let timer_b = rt
            .on_ws_event(&id_b, gen_b, WebSocketEvent::ChannelViewed)
            .unwrap()
            .timers
            .pop()
            .unwrap();
        let fx = rt.finish_unread_sync(
            &id_b,
            timer_b.generation,
            Err(MattermostError::Unauthorized {
                status: Some(401),
                message: "expired".into(),
            }),
        );
        assert_eq!(fx.evict_caches, vec![id_b.clone()]);
        assert_eq!(rt.visibility_ref_count(&id_b), 0);
    }

    #[test]
    fn adr0004_add_server_and_navigate_to_evict_only_unpinned_previous_server() {
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("adr0004-add-nav");

        // navigate_to B with 0 refs on A evicts A.
        let nav = rt
            .navigate_to(
                runtime::NavigationTarget {
                    server_id: id_b.clone(),
                    team_id: Some("t1".into()),
                    channel_id: Some("ch1".into()),
                    root_post_id: None,
                },
                None,
            )
            .unwrap();
        assert_eq!(nav.evict_caches, vec![id_a.clone()]);

        // add_server while B is retained does NOT evict B.
        rt.retain_server_visibility(&id_b).unwrap();
        let (_id_c, add_fx) = rt
            .add_server("Gamma".into(), "https://c.example.com".into(), None, None)
            .unwrap();
        assert!(add_fx.evict_caches.is_empty());
        assert!(rt.is_server_visible(&id_b));

        // Switching away from unpinned C back to A evicts C.
        let id_c = rt.active_server_id().unwrap();
        let back_fx = rt.switch_to(&id_a, None).unwrap();
        assert_eq!(back_fx.evict_caches, vec![id_c]);
    }

    #[test]
    fn popout_open_dedup_cooldown_and_global_view_limit() {
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-dedup-cooldown-limit");
        rt.set_view_limit(4).unwrap(); // 2 primary tabs already open
        assert_eq!(rt.total_view_count(), 2);

        let thread_a = PopoutTarget::Thread {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
            root_post_id: "root-1".into(),
        };
        let (pop1, fx1) = rt
            .open_popout(
                &id_a,
                thread_a.clone(),
                Some("General".into()),
                Some("Core".into()),
                false,
                1_000,
            )
            .unwrap();
        assert_eq!(rt.total_view_count(), 3);
        assert_eq!(rt.open_popout_count(), 1);
        assert_eq!(rt.visibility_ref_count(&id_a), 1);
        assert!(fx1.popouts.iter().any(|e| matches!(
            e,
            PopoutEffect::Open { view_id, server_id, title, is_rhs: true, .. }
                if view_id == &pop1
                    && server_id == &id_a
                    && title == "Thread - General - Core - Alpha"
        )));
        assert!(fx1.shell.contains(&ShellSignal::TabsChanged));

        // Re-opening same (server_id, target) focuses existing window even inside 1000ms cooldown.
        let (dup_id, dup_fx) = rt
            .open_popout(
                &id_a,
                thread_a.clone(),
                Some("General".into()),
                Some("Core".into()),
                false,
                1_100,
            )
            .unwrap();
        assert_eq!(dup_id, pop1);
        assert_eq!(rt.total_view_count(), 3);
        assert_eq!(
            dup_fx.popouts,
            vec![PopoutEffect::Focus {
                view_id: pop1.clone(),
                server_id: id_a.clone(),
            }]
        );

        // New popout on a different server within 1000ms hits global cooldown.
        let mentions_b = PopoutTarget::RecentMentions {
            team_id: Some("tb".into()),
            is_cross_team: false,
        };
        let err = rt
            .open_popout(
                &id_b,
                mentions_b.clone(),
                None,
                Some("Ops".into()),
                false,
                1_999,
            )
            .unwrap_err();
        assert_eq!(err, RuntimeError::PopoutCooldownActive { remaining_ms: 1 });
        assert_eq!(rt.total_view_count(), 3);

        // At exactly +1000ms creation succeeds and hits global view_limit (4).
        let (pop2, _) = rt
            .open_popout(&id_b, mentions_b, None, Some("Ops".into()), false, 2_000)
            .unwrap();
        assert_ne!(pop2, pop1);
        assert_eq!(rt.total_view_count(), 4);
        assert!(rt.is_view_limit_reached());

        // New tab is blocked by popouts counting toward global view_limit.
        assert_eq!(
            rt.open_new_tab(&id_a, None).unwrap_err(),
            RuntimeError::ViewLimitReached { limit: 4 }
        );

        // New popout after cooldown is also blocked by global view_limit.
        let saved_a = PopoutTarget::SavedMessages {
            team_id: Some("t1".into()),
            is_cross_team: false,
        };
        assert_eq!(
            rt.open_popout(&id_a, saved_a, None, Some("Core".into()), false, 3_500)
                .unwrap_err(),
            RuntimeError::ViewLimitReached { limit: 4 }
        );

        // Deduplicating an already-open popout STILL succeeds at global view_limit!
        let (dup2, dup2_fx) = rt
            .open_popout(&id_a, thread_a, None, None, false, 3_600)
            .unwrap();
        assert_eq!(dup2, pop1);
        assert_eq!(
            dup2_fx.popouts,
            vec![PopoutEffect::Focus {
                view_id: pop1,
                server_id: id_a,
            }]
        );
    }

    #[test]
    fn popout_visibility_refcount_ws_routing_and_eviction_on_close() {
        let (mut rt, _creds, id_a, id_b, gen_a, _gen_b) =
            setup_two_connected_servers("popout-visibility-evict");

        let t1 = PopoutTarget::Thread {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
            root_post_id: "r1".into(),
        };
        let t2 = PopoutTarget::Thread {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
            root_post_id: "r2".into(),
        };
        let (p1, _) = rt
            .open_popout(
                &id_a,
                t1,
                Some("Gen".into()),
                Some("Core".into()),
                false,
                1_000,
            )
            .unwrap();
        let (p2, _) = rt
            .open_popout(
                &id_a,
                t2,
                Some("Gen".into()),
                Some("Core".into()),
                false,
                2_000,
            )
            .unwrap();
        assert_eq!(rt.visibility_ref_count(&id_a), 2);

        // Switch main window to B -> A stays visible (no eviction) and receives live WS events.
        let sw = rt.switch_to(&id_b, None).unwrap();
        assert!(sw.evict_caches.is_empty());
        assert!(rt.is_server_visible(&id_a));
        let ws_fx = rt
            .on_ws_event(
                &id_a,
                gen_a,
                WebSocketEvent::Posted(fake_posted("c1", "p-live")),
            )
            .unwrap();
        assert_eq!(ws_fx.visible_ws_events.len(), 1);
        assert_eq!(ws_fx.visible_ws_events[0].server_id, id_a);

        // Closing first popout (2 -> 1) does NOT evict A.
        let c1 = rt.close_popout(&p1);
        assert!(c1.evict_caches.is_empty());
        assert_eq!(rt.visibility_ref_count(&id_a), 1);
        assert!(c1.popouts.contains(&PopoutEffect::Close {
            view_id: p1.clone(),
            server_id: id_a.clone(),
        }));

        // Re-closing already-closed popout is a no-op.
        assert!(rt.close_popout(&p1).is_empty());

        // Closing last popout on inactive A (1 -> 0) evicts A's caches.
        let c2 = rt.close_popout(&p2);
        assert_eq!(c2.evict_caches, vec![id_a.clone()]);
        assert_eq!(rt.visibility_ref_count(&id_a), 0);
        assert!(!rt.is_server_visible(&id_a));
    }

    #[test]
    fn popout_focus_marks_read_and_focus_reply_post_emits_effect() {
        let (mut rt, _creds, id_a, _id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-focus-read");

        let thread = PopoutTarget::Thread {
            team_id: Some("t1".into()),
            channel_id: "ch-1".into(),
            root_post_id: "root-9".into(),
        };
        let (p_thread, _) = rt
            .open_popout(
                &id_a,
                thread,
                Some("Gen".into()),
                Some("Core".into()),
                false,
                1_000,
            )
            .unwrap();

        let focus_fx = rt.on_popout_focused(&p_thread);
        assert_eq!(
            focus_fx.popouts,
            vec![PopoutEffect::MarkRead {
                server_id: id_a.clone(),
                channel_id: "ch-1".into(),
                thread_root_id: Some("root-9".into()),
            }]
        );

        let jump_fx = rt
            .focus_reply_post_from_popout(&p_thread, "reply-42".into(), None, None)
            .unwrap();
        assert_eq!(
            jump_fx.popouts,
            vec![PopoutEffect::FocusReplyPost {
                server_id: id_a.clone(),
                team_id: Some("t1".into()),
                channel_id: Some("ch-1".into()),
                post_id: "reply-42".into(),
                root_post_id: Some("root-9".into()),
            }]
        );

        // Non-thread RHS popout focus does not emit MarkRead.
        let search = PopoutTarget::Search {
            team_id: Some("t1".into()),
            query: "bug".into(),
            search_team_id: Some("t1".into()),
            is_cross_team: false,
        };
        let (p_search, _) = rt
            .open_popout(&id_a, search, None, Some("Core".into()), false, 2_000)
            .unwrap();
        assert!(rt.on_popout_focused(&p_search).is_empty());

        // Channel popout focus emits MarkRead with thread_root_id: None.
        let channel = PopoutTarget::Channel {
            team_id: Some("t1".into()),
            channel_id: "ch-2".into(),
        };
        let (p_channel, _) = rt
            .open_popout(
                &id_a,
                channel,
                Some("Random".into()),
                Some("Core".into()),
                false,
                3_000,
            )
            .unwrap();
        assert_eq!(
            rt.on_popout_focused(&p_channel).popouts,
            vec![PopoutEffect::MarkRead {
                server_id: id_a,
                channel_id: "ch-2".into(),
                thread_root_id: None,
            }]
        );
    }

    #[test]
    fn popout_dock_to_main_window_switches_server_without_evicting_caches() {
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-dock");

        let target = PopoutTarget::SavedMessages {
            team_id: Some("t1".into()),
            is_cross_team: false,
        };
        let (p_saved, _) = rt
            .open_popout(
                &id_a,
                target.clone(),
                None,
                Some("Core".into()),
                false,
                1_000,
            )
            .unwrap();

        // Switch main window to B, then dock A's popout back into the main window.
        rt.switch_to(&id_b, None).unwrap();
        let dock_fx = rt.dock_popout_to_main_window(&p_saved, None).unwrap();
        assert_eq!(rt.active_server_id(), Some(id_a.clone()));
        assert_eq!(rt.open_popout_count(), 0);
        assert_eq!(rt.visibility_ref_count(&id_a), 0);
        // Server A became active during dock so its caches must NOT be evicted.
        assert!(!dock_fx.evict_caches.contains(&id_a));
        // Unpinned Server B (left behind) IS evicted.
        assert_eq!(dock_fx.evict_caches, vec![id_b]);
        assert!(dock_fx.popouts.contains(&PopoutEffect::DockToMainWindow {
            server_id: id_a.clone(),
            target,
        }));
        assert!(dock_fx.popouts.contains(&PopoutEffect::Close {
            view_id: p_saved,
            server_id: id_a,
        }));
    }

    #[test]
    fn popout_update_title_and_close_all_popouts() {
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-title-close-all");

        let thread = PopoutTarget::Thread {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
            root_post_id: "r1".into(),
        };
        let (p_a, _) = rt
            .open_popout(&id_a, thread, None, Some("Core".into()), false, 1_000)
            .unwrap();
        let title_fx =
            rt.update_popout_title(&p_a, Some("Town Square".into()), Some("Core".into()), false);
        assert_eq!(
            title_fx.popouts,
            vec![PopoutEffect::UpdateTitle {
                view_id: p_a.clone(),
                title: "Thread - Town Square - Core - Alpha".into(),
            }]
        );
        // Identical title update produces no redundant effect.
        assert!(
            rt.update_popout_title(&p_a, Some("Town Square".into()), Some("Core".into()), false)
                .is_empty()
        );

        let mentions_b = PopoutTarget::RecentMentions {
            team_id: Some("tb".into()),
            is_cross_team: false,
        };
        let (p_b, _) = rt
            .open_popout(&id_b, mentions_b, None, Some("Ops".into()), false, 2_000)
            .unwrap();

        let close_all = rt.close_all_popouts();
        assert_eq!(rt.open_popout_count(), 0);
        assert_eq!(rt.total_view_count(), 2); // only the 2 primary tabs remain
        assert!(close_all.popouts.contains(&PopoutEffect::Close {
            view_id: p_a,
            server_id: id_a,
        }));
        assert!(close_all.popouts.contains(&PopoutEffect::Close {
            view_id: p_b,
            server_id: id_b,
        }));
    }

    #[test]
    fn popout_teardown_on_sign_out_clear_remove_url_change_and_401() {
        let mk_thread = |root: &str| PopoutTarget::Thread {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
            root_post_id: root.into(),
        };

        // sign_out closes only active server's popouts.
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-teardown-signout");
        let (p_a, _) = rt
            .open_popout(&id_a, mk_thread("1"), None, None, false, 1_000)
            .unwrap();
        let (p_b, _) = rt
            .open_popout(&id_b, mk_thread("2"), None, None, false, 2_000)
            .unwrap();
        let so = rt.sign_out().unwrap();
        assert!(so.popouts.contains(&PopoutEffect::Close {
            view_id: p_a,
            server_id: id_a.clone(),
        }));
        assert_eq!(rt.open_popout_count(), 1);
        assert!(rt.popout_snapshot(&p_b).is_some());

        // clear_server_data closes popouts for that server.
        let (mut rt, _creds, _id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-teardown-clear");
        let (p_b, _) = rt
            .open_popout(&id_b, mk_thread("3"), None, None, false, 1_000)
            .unwrap();
        let fx = rt
            .execute_confirm(ServerConfirmAction::ClearServerData {
                server_id: id_b.clone(),
                server_name: "Beta".into(),
            })
            .unwrap();
        assert!(fx.popouts.contains(&PopoutEffect::Close {
            view_id: p_b,
            server_id: id_b,
        }));
        assert_eq!(rt.open_popout_count(), 0);

        // clear_all_data closes popouts for all servers.
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-teardown-clear-all");
        let (p_a, _) = rt
            .open_popout(&id_a, mk_thread("4"), None, None, false, 1_000)
            .unwrap();
        let (p_b, _) = rt
            .open_popout(&id_b, mk_thread("5"), None, None, false, 2_000)
            .unwrap();
        let fx = rt
            .execute_confirm(ServerConfirmAction::ClearAllData)
            .unwrap();
        assert!(fx.popouts.contains(&PopoutEffect::Close {
            view_id: p_a,
            server_id: id_a,
        }));
        assert!(fx.popouts.contains(&PopoutEffect::Close {
            view_id: p_b,
            server_id: id_b,
        }));
        assert_eq!(rt.open_popout_count(), 0);

        // remove_server closes popouts for removed server.
        let (mut rt, _creds, _id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-teardown-remove");
        let (p_b, _) = rt
            .open_popout(&id_b, mk_thread("6"), None, None, false, 1_000)
            .unwrap();
        let fx = rt
            .execute_confirm(ServerConfirmAction::RemoveServer {
                server_id: id_b.clone(),
                server_name: "Beta".into(),
            })
            .unwrap();
        assert!(fx.popouts.contains(&PopoutEffect::Close {
            view_id: p_b,
            server_id: id_b,
        }));
        assert_eq!(rt.open_popout_count(), 0);

        // edit_server URL change closes popouts for that server.
        let (mut rt, _creds, _id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("popout-teardown-url");
        let (p_b, _) = rt
            .open_popout(&id_b, mk_thread("7"), None, None, false, 1_000)
            .unwrap();
        let fx = rt
            .edit_server(&id_b, "Beta2".into(), "https://beta2.example.com".into())
            .unwrap();
        assert!(fx.popouts.contains(&PopoutEffect::Close {
            view_id: p_b,
            server_id: id_b,
        }));
        assert_eq!(rt.open_popout_count(), 0);

        // 401 Unauthorized on background unread sync closes popouts for that server.
        let (mut rt, _creds, _id_a, id_b, _gen_a, gen_b) =
            setup_two_connected_servers("popout-teardown-401");
        let (p_b, _) = rt
            .open_popout(&id_b, mk_thread("8"), None, None, false, 1_000)
            .unwrap();
        let timer_b = rt
            .on_ws_event(&id_b, gen_b, WebSocketEvent::ChannelViewed)
            .unwrap()
            .timers
            .pop()
            .unwrap();
        let fx = rt.finish_unread_sync(
            &id_b,
            timer_b.generation,
            Err(MattermostError::Unauthorized {
                status: Some(401),
                message: "expired".into(),
            }),
        );
        assert!(fx.popouts.contains(&PopoutEffect::Close {
            view_id: p_b,
            server_id: id_b,
        }));
        assert_eq!(rt.open_popout_count(), 0);
    }

    #[test]
    fn move_tab_to_new_window_rejects_last_tab_and_reparents_at_view_limit() {
        let (mut rt, _creds, id_a, _id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("move-tab-to-window");

        // Single tab on A -> moving it must fail to preserve Primary Tab invariant.
        let primary_a = rt.active_tab_snapshot(&id_a).unwrap().id;
        rt.sync_active_tab_context(
            &id_a,
            TabContext {
                team_id: Some("t1".into()),
                team_name: Some("Core".into()),
                channel_id: Some("c-gen".into()),
                channel_name: Some("General".into()),
                ..Default::default()
            },
        );
        let views_before = rt.total_view_count();
        let err = rt
            .move_tab_to_new_window(
                &id_a,
                &primary_a,
                None,
                Some("General".into()),
                Some("Core".into()),
                false,
                1_000,
            )
            .unwrap_err();
        assert!(matches!(err, RuntimeError::InvalidOperation(_)));
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 1);
        assert!(rt.active_tab_snapshot(&id_a).unwrap().is_primary);
        assert_eq!(rt.open_popout_count(), 0);
        assert_eq!(rt.total_view_count(), views_before);

        // Open a secondary tab on A and cap view_limit right at current total_view_count().
        let (tab_2, _) = rt
            .open_channel_in_new_tab(
                &id_a,
                TabContext {
                    team_id: Some("t1".into()),
                    team_name: Some("Core".into()),
                    channel_id: Some("c-rand".into()),
                    channel_name: Some("Random".into()),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let total_at_limit = rt.total_view_count();
        rt.set_view_limit(total_at_limit).unwrap();
        assert!(rt.is_view_limit_reached());

        // Moving active secondary tab converts it into a Channel popout with net view delta = 0.
        let (popout_id, fx) = rt
            .move_tab_to_new_window(
                &id_a,
                &tab_2,
                None,
                Some("Random".into()),
                Some("Core".into()),
                false,
                1_050,
            )
            .unwrap();
        assert_eq!(rt.total_view_count(), total_at_limit);
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 1);
        assert_eq!(rt.active_tab_snapshot(&id_a).unwrap().id, primary_a);
        assert_eq!(rt.open_popout_count(), 1);
        assert_eq!(
            rt.popouts_for_server(&id_a).first().map(|p| &p.view_id),
            Some(&popout_id)
        );
        assert!(matches!(
            fx.workspace,
            Some(WorkspaceTransition::ActivateTab { ref tab, .. }) if tab.id == primary_a
        ));
        assert!(fx.popouts.contains(&PopoutEffect::Open {
            view_id: popout_id.clone(),
            server_id: id_a.clone(),
            target: PopoutTarget::Channel {
                team_id: Some("t1".into()),
                channel_id: "c-rand".into(),
            },
            title: "Random - Core - Alpha".into(),
            is_rhs: false,
        }));

        // Moving the Primary Tab when another tab exists promotes the neighbor to Primary.
        // Raise limit by 1 to create tab_3, then cap again.
        rt.set_view_limit(total_at_limit + 1).unwrap();
        let (tab_3, _) = rt
            .open_channel_in_new_tab(
                &id_a,
                TabContext {
                    team_id: Some("t1".into()),
                    team_name: Some("Core".into()),
                    channel_id: Some("c-ops".into()),
                    channel_name: Some("Ops".into()),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        rt.set_view_limit(rt.total_view_count()).unwrap();
        let total_with_3 = rt.total_view_count();
        let (_, fx_primary) = rt
            .move_tab_to_new_window(
                &id_a,
                &primary_a,
                None,
                Some("General".into()),
                Some("Core".into()),
                false,
                2_000,
            )
            .unwrap();
        assert_eq!(rt.total_view_count(), total_with_3);
        let remaining = rt.tab_bar_snapshot(&id_a).unwrap().tabs;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, tab_3);
        assert!(remaining[0].is_primary);
        assert!(fx_primary.popouts.iter().any(|p| matches!(
            p,
            PopoutEffect::Open {
                target: PopoutTarget::Channel { channel_id, .. },
                is_rhs: false,
                ..
            } if channel_id == "c-gen"
        )));

        // Deduplication: moving a tab whose (server_id, Channel) already has an open popout
        // focuses the existing popout without closing the tab or exceeding view_limit.
        rt.set_view_limit(rt.total_view_count() + 1).unwrap();
        let (dup_tab, _) = rt
            .open_channel_in_new_tab(
                &id_a,
                TabContext {
                    team_id: Some("t1".into()),
                    team_name: Some("Core".into()),
                    channel_id: Some("c-rand".into()),
                    channel_name: Some("Random".into()),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let total_before_dup = rt.total_view_count();
        let (focused_id, fx_dup) = rt
            .move_tab_to_new_window(
                &id_a,
                &dup_tab,
                None,
                Some("Random".into()),
                Some("Core".into()),
                false,
                3_000,
            )
            .unwrap();
        assert_eq!(focused_id, popout_id);
        assert_eq!(rt.total_view_count(), total_before_dup);
        assert_eq!(rt.tab_bar_snapshot(&id_a).unwrap().tabs.len(), 2);
        assert_eq!(
            fx_dup.popouts,
            vec![PopoutEffect::Focus {
                view_id: popout_id,
                server_id: id_a,
            }]
        );
    }

    #[test]
    fn dock_channel_popout_converts_back_to_tab_same_and_cross_server_without_extra_view() {
        // Same-server dock at exact view_limit.
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("dock-channel-popout");
        let ch_target = PopoutTarget::Channel {
            team_id: Some("t1".into()),
            channel_id: "c-dev".into(),
        };
        let (popout_a, _) = rt
            .open_popout(
                &id_a,
                ch_target,
                Some("Dev".into()),
                Some("Core".into()),
                false,
                1_000,
            )
            .unwrap();
        let total_at_limit = rt.total_view_count();
        rt.set_view_limit(total_at_limit).unwrap();

        let fx_same = rt.dock_popout_to_main_window(&popout_a, None).unwrap();
        assert_eq!(rt.total_view_count(), total_at_limit);
        assert_eq!(rt.open_popout_count(), 0);
        assert!(fx_same.evict_caches.is_empty());
        assert!(fx_same.popouts.contains(&PopoutEffect::Close {
            view_id: popout_a,
            server_id: id_a.clone(),
        }));
        let active_a = rt.active_tab_snapshot(&id_a).unwrap();
        assert_eq!(active_a.channel_id.as_deref(), Some("c-dev"));
        assert_eq!(active_a.team_id.as_deref(), Some("t1"));
        assert!(!active_a.is_primary);
        assert!(matches!(
            fx_same.workspace,
            Some(WorkspaceTransition::ActivateTab { ref tab, .. }) if tab.id == active_a.id
        ));

        // Cross-server dock: popout on A while B is active in main window.
        rt.set_view_limit(rt.total_view_count() + 1).unwrap();
        let ch_cross = PopoutTarget::Channel {
            team_id: Some("t2".into()),
            channel_id: "c-design".into(),
        };
        let (popout_cross, _) = rt
            .open_popout(
                &id_a,
                ch_cross,
                Some("Design".into()),
                Some("Product".into()),
                false,
                2_000,
            )
            .unwrap();
        let sw = rt.switch_to(&id_b, None).unwrap();
        assert!(sw.evict_caches.is_empty()); // A still retained by popout_cross.
        rt.set_view_limit(rt.total_view_count()).unwrap();
        let total_cross = rt.total_view_count();

        let fx_cross = rt.dock_popout_to_main_window(&popout_cross, None).unwrap();
        assert_eq!(rt.total_view_count(), total_cross);
        assert_eq!(rt.active_server_id(), Some(id_a.clone()));
        assert_eq!(rt.open_popout_count(), 0);
        assert_eq!(rt.visibility_ref_count(&id_a), 0);
        // A's caches stay warm (no spurious eviction); B (inactive, 0 popouts) IS evicted.
        assert!(!fx_cross.evict_caches.contains(&id_a));
        assert!(fx_cross.evict_caches.contains(&id_b));
        assert!(fx_cross.popouts.contains(&PopoutEffect::Close {
            view_id: popout_cross,
            server_id: id_a.clone(),
        }));
        let active_tab_cross = rt.active_tab_snapshot(&id_a).unwrap();
        assert_eq!(active_tab_cross.channel_id.as_deref(), Some("c-design"));
        assert_eq!(active_tab_cross.team_id.as_deref(), Some("t2"));
        assert!(matches!(
            fx_cross.workspace,
            Some(WorkspaceTransition::Activate {
                ref server_id,
                restore_nav: Some(ref nav),
                ..
            }) if server_id == &id_a
                && nav.active_team_id.as_deref() == Some("t2")
                && nav.selected_channel_id.as_deref() == Some("c-design")
        ));
    }

    #[test]
    fn channel_popout_enforces_dedup_cooldown_and_global_view_limit() {
        let (mut rt, _creds, id_a, id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("channel-popout-guards");
        let ch1 = PopoutTarget::Channel {
            team_id: Some("t1".into()),
            channel_id: "c1".into(),
        };
        let (p1, fx1) = rt
            .open_popout(
                &id_a,
                ch1.clone(),
                Some("General".into()),
                Some("Core".into()),
                false,
                1_000,
            )
            .unwrap();
        assert!(
            fx1.popouts
                .iter()
                .any(|p| matches!(p, PopoutEffect::Open { is_rhs: false, .. }))
        );

        // Duplicate within cooldown focuses existing popout.
        let (p1_dup, fx_dup) = rt
            .open_popout(
                &id_a,
                ch1,
                Some("General".into()),
                Some("Core".into()),
                false,
                1_100,
            )
            .unwrap();
        assert_eq!(p1_dup, p1);
        assert_eq!(
            fx_dup.popouts,
            vec![PopoutEffect::Focus {
                view_id: p1,
                server_id: id_a,
            }]
        );

        // Different channel within 1000ms cooldown is rejected.
        let ch2 = PopoutTarget::Channel {
            team_id: Some("t1".into()),
            channel_id: "c2".into(),
        };
        assert!(matches!(
            rt.open_popout(&id_b, ch2.clone(), None, None, false, 1_999),
            Err(RuntimeError::PopoutCooldownActive { remaining_ms: 1 })
        ));

        // After cooldown, global view_limit is enforced.
        rt.set_view_limit(rt.total_view_count()).unwrap();
        assert!(matches!(
            rt.open_popout(&id_b, ch2, None, None, false, 2_000),
            Err(RuntimeError::ViewLimitReached { .. })
        ));
    }

    #[test]
    fn dock_channel_popout_preserves_target_channel_on_await_restore() {
        let cfg = temp_config_path("dock-channel-await-restore");
        let creds = InMemoryCredentialStore::default();
        let (mut rt1, _) = ServerRuntime::open(
            RuntimeConfig::with_path(Some(cfg.clone())),
            Box::new(creds.clone()),
        )
        .unwrap();
        let (id_a, _) = rt1
            .add_server("Alpha".into(), "https://a.example.com".into(), None, None)
            .unwrap();
        let (id_b, _) = rt1
            .add_server("Beta".into(), "https://b.example.com".into(), None, None)
            .unwrap();
        let _ = rt1
            .sign_in(
                Some(&id_a),
                fake_session("https://a.example.com", "u1", "tok-a"),
            )
            .unwrap();
        let _ = rt1
            .sign_in(
                Some(&id_b),
                fake_session("https://b.example.com", "u2", "tok-b"),
            )
            .unwrap();
        let _ = rt1.switch_to(&id_b, None).unwrap();
        drop(rt1);

        // Reopen with stored credentials so A has no live session yet -> AwaitRestore.
        let (mut rt, _) =
            ServerRuntime::open(RuntimeConfig::with_path(Some(cfg)), Box::new(creds)).unwrap();
        let ch_target = PopoutTarget::Channel {
            team_id: Some("t2".into()),
            channel_id: "c-restored".into(),
        };
        let (popout_a, _) = rt
            .open_popout(
                &id_a,
                ch_target,
                Some("Restored".into()),
                Some("Team 2".into()),
                false,
                1_000,
            )
            .unwrap();

        let fx = rt.dock_popout_to_main_window(&popout_a, None).unwrap();
        assert!(matches!(
            fx.workspace,
            Some(WorkspaceTransition::AwaitRestore {
                restore_nav: Some(ref nav),
                ..
            }) if nav.active_team_id.as_deref() == Some("t2")
                && nav.selected_channel_id.as_deref() == Some("c-restored")
        ));
        let active_tab_a = rt.active_tab_snapshot(&id_a).unwrap();
        assert_eq!(active_tab_a.channel_id.as_deref(), Some("c-restored"));
        assert_eq!(active_tab_a.team_id.as_deref(), Some("t2"));
    }

    #[test]
    fn switch_tab_preserves_per_tab_scroll_offset_and_rhs_query() {
        let (mut rt, _creds, id_a, _id_b, _gen_a, _gen_b) =
            setup_two_connected_servers("tab-scroll-rhs-preserve");
        let tab1 = rt.active_tab_snapshot(&id_a).unwrap().id;
        let leaving_tab1 = TabContext {
            team_id: Some("t1".into()),
            team_name: Some("Core".into()),
            channel_id: Some("c1".into()),
            channel_name: Some("General".into()),
            active_thread_root_id: None,
            rhs_mode: crate::search::RhsMode::SearchResults,
            rhs_query: Some("deploy".into()),
            scroll_offset: Some(TabScrollOffset::from_px(15, 12.25)),
        };
        let (tab2, _) = rt.open_new_tab(&id_a, Some(leaving_tab1)).unwrap();
        let leaving_tab2 = TabContext {
            team_id: Some("t1".into()),
            team_name: Some("Core".into()),
            channel_id: Some("c2".into()),
            channel_name: Some("Random".into()),
            active_thread_root_id: None,
            rhs_mode: crate::search::RhsMode::SavedMessages,
            rhs_query: None,
            scroll_offset: Some(TabScrollOffset::from_px(3, 0.0)),
        };

        let fx = rt.switch_tab(&id_a, &tab1, Some(leaving_tab2)).unwrap();
        match fx.workspace {
            Some(WorkspaceTransition::ActivateTab { tab, .. }) => {
                assert_eq!(tab.id, tab1);
                assert_eq!(tab.rhs_mode, crate::search::RhsMode::SearchResults);
                assert_eq!(tab.rhs_query.as_deref(), Some("deploy"));
                assert_eq!(tab.scroll_offset, Some(TabScrollOffset::from_px(15, 12.25)));
                assert!((tab.scroll_offset.unwrap().offset_in_item_px() - 12.25).abs() < 0.02);
            }
            other => panic!("expected ActivateTab, got {other:?}"),
        }

        let fx2 = rt.switch_tab(&id_a, &tab2, None).unwrap();
        match fx2.workspace {
            Some(WorkspaceTransition::ActivateTab { tab, .. }) => {
                assert_eq!(tab.id, tab2);
                assert_eq!(tab.rhs_mode, crate::search::RhsMode::SavedMessages);
                assert_eq!(tab.rhs_query, None);
                assert_eq!(tab.scroll_offset, Some(TabScrollOffset::from_px(3, 0.0)));
            }
            other => panic!("expected ActivateTab, got {other:?}"),
        }
    }
}
