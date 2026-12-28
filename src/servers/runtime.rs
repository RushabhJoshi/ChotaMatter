use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use crate::composer::ComposerDraft;
use crate::mattermost::{
    LoginSuccess, MattermostError, TeamUnread, TlsFailureKind, aggregate_team_unreads,
};
use crate::notifications::NotificationClickTarget;
use crate::websocket::{PostedEvent, WebSocketEvent};

use super::config::{ServerConfigEntry, generate_server_id, load_config, save_config};
use super::credentials::CredentialStore;
use super::validation::{
    ProbeError, ServerRemoteInfo, derive_server_name_from_url, find_duplicate_url,
    is_server_version_compatible, normalize_server_url, parse_server_url,
};
#[cfg(test)]
use super::validation::{ServerProbe, UrlValidationResult, validate_server_url_against_entries};

pub const DEFAULT_UNREAD_SYNC_DEBOUNCE: Duration = Duration::from_millis(300);
pub const LOADING_SCREEN_CEILING: Duration = Duration::from_secs(4);
pub const MAX_CONNECTION_RETRIES: u8 = 3;
pub const CONNECTION_RETRY_INTERVAL: Duration = Duration::from_secs(5);
pub const CONNECTION_PING_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ServerId(pub String);

impl ServerId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ServerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<String> for ServerId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for ServerId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct WsGeneration(pub u64);

impl WsGeneration {
    fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SyncGeneration(pub u64);

impl SyncGeneration {
    fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LoadingGeneration(pub u64);

impl LoadingGeneration {
    fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ConnectionGeneration(pub u64);

impl ConnectionGeneration {
    fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub config_path: Option<PathBuf>,
    pub unread_sync_debounce: Duration,
}

impl RuntimeConfig {
    pub fn with_path(config_path: Option<PathBuf>) -> Self {
        Self {
            config_path,
            unread_sync_debounce: DEFAULT_UNREAD_SYNC_DEBOUNCE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    UnknownServer(ServerId),
    ConfigIo(String),
    CredentialStore(String),
    InvalidOperation(String),
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownServer(id) => write!(f, "Unknown server id: {id}"),
            Self::ConfigIo(msg) | Self::CredentialStore(msg) | Self::InvalidOperation(msg) => {
                f.write_str(msg)
            }
        }
    }
}

impl std::error::Error for RuntimeError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerConnectionStatus {
    #[default]
    Disconnected,
    Connected,
    SessionExpired,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ServerRowBadge {
    #[default]
    None,
    UnreadDot,
    Mentions(String),
    SessionExpired,
}

pub fn format_mention_badge(mentions: i64) -> String {
    if mentions > 99 {
        "99+".to_string()
    } else {
        mentions.max(0).to_string()
    }
}

fn badge_from_parts(session_expired: bool, mentions: i64, has_unreads: bool) -> ServerRowBadge {
    if session_expired {
        ServerRowBadge::SessionExpired
    } else if mentions > 0 {
        ServerRowBadge::Mentions(format_mention_badge(mentions))
    } else if has_unreads {
        ServerRowBadge::UnreadDot
    } else {
        ServerRowBadge::None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BadgeSummary {
    pub has_unreads: bool,
    pub mentions: i64,
    pub has_session_expired: bool,
}

impl BadgeSummary {
    pub fn pill(&self) -> ServerRowBadge {
        badge_from_parts(self.has_session_expired, self.mentions, self.has_unreads)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellBadgeSnapshot {
    pub active: BadgeSummary,
    pub background: BadgeSummary,
    pub total: BadgeSummary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSnapshot {
    pub id: ServerId,
    pub name: String,
    pub url: String,
    pub order: usize,
    pub is_active: bool,
    pub connection: ServerConnectionStatus,
    pub badge: ServerRowBadge,
    pub has_live_session: bool,
    pub shortcut_number: Option<usize>,
    pub remote_info: Option<ServerRemoteInfo>,
    pub is_version_compatible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitcherSnapshot {
    pub active_label: String,
    pub active_index: Option<usize>,
    pub badges: ShellBadgeSnapshot,
    pub rows: Vec<ServerSnapshot>,
}

#[derive(Debug, Clone, Default)]
pub struct ServerNavigationState {
    pub active_team_id: Option<String>,
    pub selected_channel_id: Option<String>,
    pub active_thread_root_id: Option<String>,
    pub composer_drafts: HashMap<String, ComposerDraft>,
}

#[derive(Debug, Clone, Default)]
pub struct ActiveSessionContext {
    pub crt_enabled: bool,
    pub own_status: Option<String>,
    pub navigation: ServerNavigationState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationTarget {
    pub server_id: ServerId,
    pub team_id: Option<String>,
    pub channel_id: Option<String>,
    pub root_post_id: Option<String>,
}

impl From<NotificationClickTarget> for NavigationTarget {
    fn from(target: NotificationClickTarget) -> Self {
        Self {
            server_id: ServerId(target.server_id),
            team_id: (!target.team_id.is_empty()).then_some(target.team_id),
            channel_id: (!target.channel_id.is_empty()).then_some(target.channel_id),
            root_post_id: target.root_post_id.filter(|s| !s.is_empty()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadingScreenViewState {
    pub server_id: ServerId,
    pub server_name: String,
    pub server_url: String,
    pub retry_attempt: Option<(u8, u8)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionErrorViewState {
    pub server_id: ServerId,
    pub server_name: String,
    pub server_url: String,
    pub error_detail: String,
    pub is_tls_error: bool,
    pub tls_kind: Option<TlsFailureKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionRetryBannerState {
    #[cfg_attr(not(test), allow(dead_code))]
    pub server_id: ServerId,
    pub server_url: String,
    pub attempt: u8,
    pub max_attempts: u8,
    pub error_detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncompatibleErrorViewState {
    pub server_id: ServerId,
    pub server_name: String,
    pub server_url: String,
    pub server_version: String,
    pub help_link: String,
    pub report_a_problem_link: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerConfirmAction {
    RemoveServer {
        server_id: ServerId,
        server_name: String,
    },
    ClearServerData {
        server_id: ServerId,
        server_name: String,
    },
    ClearAllData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebSocketEffect {
    Connect {
        server_id: ServerId,
        generation: WsGeneration,
        server_url: String,
        token: String,
    },
    Disconnect {
        server_id: ServerId,
    },
}

#[derive(Debug, Clone)]
pub enum NetworkTask {
    ValidateStoredSession {
        server_id: ServerId,
        auth_generation: u64,
        server_url: String,
        token: String,
    },
    FetchTeamsUnread {
        server_id: ServerId,
        generation: SyncGeneration,
        session: LoginSuccess,
    },
    FetchRemoteInfo {
        server_id: ServerId,
        server_url: String,
        is_canonical_check: bool,
    },
    PingServer {
        server_id: ServerId,
        generation: ConnectionGeneration,
        server_url: String,
    },
    LogoutRemote {
        session: LoginSuccess,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimerEffect {
    pub server_id: ServerId,
    pub generation: SyncGeneration,
    pub delay: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionTimerEffect {
    LoadingCeiling {
        server_id: ServerId,
        generation: LoadingGeneration,
        delay: Duration,
    },
    Retry {
        server_id: ServerId,
        generation: ConnectionGeneration,
        delay: Duration,
    },
    PingProbe {
        server_id: ServerId,
        generation: ConnectionGeneration,
        delay: Duration,
    },
}

#[derive(Debug)]
pub enum WorkspaceTransition {
    Activate {
        #[cfg_attr(not(test), allow(dead_code))]
        server_id: ServerId,
        server_url: String,
        session: LoginSuccess,
        own_status: Option<String>,
        restore_nav: Option<ServerNavigationState>,
    },
    AwaitRestore {
        server_url: String,
        restore_nav: Option<ServerNavigationState>,
    },
    ShowSignIn {
        server_url: String,
        notice: Option<String>,
        error: Option<String>,
    },
    ShowOnboarding,
    ReloadActive {
        #[cfg_attr(not(test), allow(dead_code))]
        server_id: ServerId,
        clear_caches: bool,
    },
    NavigateActive {
        team_id: Option<String>,
        channel_id: Option<String>,
        root_post_id: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct BackgroundNotification {
    pub server_id: ServerId,
    pub session: LoginSuccess,
    pub own_status: Option<String>,
    pub crt_enabled: bool,
    pub posted: PostedEvent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellSignal {
    ServersChanged,
    BadgesChanged(ShellBadgeSnapshot),
    ServerSessionExpired {
        server_id: ServerId,
    },
    ActiveServerUrlChanged {
        server_id: ServerId,
        server_url: String,
    },
    ActiveServerCompatibilityChanged,
    ActiveServerConnectionChanged,
}

#[derive(Debug, Default)]
pub struct RuntimeEffects {
    pub ws: Vec<WebSocketEffect>,
    pub tasks: Vec<NetworkTask>,
    pub timers: Vec<TimerEffect>,
    pub connection_timers: Vec<ConnectionTimerEffect>,
    pub workspace: Option<WorkspaceTransition>,
    pub notifications: Vec<BackgroundNotification>,
    pub active_ws_events: Vec<WebSocketEvent>,
    pub shell: Vec<ShellSignal>,
    pub warnings: Vec<String>,
}

impl RuntimeEffects {
    pub fn is_empty(&self) -> bool {
        self.ws.is_empty()
            && self.tasks.is_empty()
            && self.timers.is_empty()
            && self.connection_timers.is_empty()
            && self.workspace.is_none()
            && self.notifications.is_empty()
            && self.active_ws_events.is_empty()
            && self.shell.is_empty()
            && self.warnings.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct UnreadSyncRequest {
    pub server_id: ServerId,
    pub generation: SyncGeneration,
    pub session: LoginSuccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum ConnectionPhase {
    #[default]
    Idle,
    Retrying {
        attempt: u8,
        max_attempts: u8,
        error_detail: String,
    },
    Error {
        error_detail: String,
        is_tls_error: bool,
        tls_kind: Option<TlsFailureKind>,
    },
}

#[derive(Debug, Default)]
struct ConnectionSlot {
    session: Option<LoginSuccess>,
    crt_enabled: bool,
    own_status: Option<String>,
    restoring: bool,
    auth_generation: u64,
    ws_generation: WsGeneration,
    sync_generation: SyncGeneration,
    loading_generation: LoadingGeneration,
    loading_visible: bool,
    connection_generation: ConnectionGeneration,
    retries_attempted: u8,
    connection_phase: ConnectionPhase,
    status: ServerConnectionStatus,
    has_unreads: bool,
    mentions: i64,
    pending_canonical_origin_info: Option<ServerRemoteInfo>,
}

impl ConnectionSlot {
    fn badge(&self) -> ServerRowBadge {
        badge_from_parts(
            self.status == ServerConnectionStatus::SessionExpired,
            self.mentions,
            self.has_unreads,
        )
    }

    fn reset_live_state(&mut self, clear_badges: bool) {
        self.session = None;
        self.own_status = None;
        self.restoring = false;
        self.auth_generation = self.auth_generation.wrapping_add(1);
        self.ws_generation = self.ws_generation.next();
        self.sync_generation = self.sync_generation.next();
        self.loading_generation = self.loading_generation.next();
        self.loading_visible = false;
        self.connection_generation = self.connection_generation.next();
        self.retries_attempted = 0;
        self.connection_phase = ConnectionPhase::Idle;
        self.pending_canonical_origin_info = None;
        self.status = ServerConnectionStatus::Disconnected;
        if clear_badges {
            self.has_unreads = false;
            self.mentions = 0;
        }
    }

    fn mark_expired(&mut self) {
        self.session = None;
        self.own_status = None;
        self.restoring = false;
        self.auth_generation = self.auth_generation.wrapping_add(1);
        self.ws_generation = self.ws_generation.next();
        self.sync_generation = self.sync_generation.next();
        self.loading_generation = self.loading_generation.next();
        self.loading_visible = false;
        self.connection_generation = self.connection_generation.next();
        self.retries_attempted = 0;
        self.connection_phase = ConnectionPhase::Idle;
        self.pending_canonical_origin_info = None;
        self.status = ServerConnectionStatus::SessionExpired;
        self.has_unreads = false;
        self.mentions = 0;
    }
}

pub struct ServerRuntime {
    config: RuntimeConfig,
    cred_store: Box<dyn CredentialStore>,
    servers: Vec<ServerConfigEntry>,
    last_active_server: usize,
    slots: HashMap<ServerId, ConnectionSlot>,
    navigation_states: HashMap<ServerId, ServerNavigationState>,
    remote_infos: HashMap<ServerId, ServerRemoteInfo>,
    last_badges: ShellBadgeSnapshot,
}

impl ServerRuntime {
    /// Loads `config.json` (or migrates a legacy `default_session` via `cred_store`)
    /// and immediately emits startup effects (active **Server** first, then background **Servers**).
    pub fn open(
        config: RuntimeConfig,
        cred_store: Box<dyn CredentialStore>,
    ) -> Result<(Self, RuntimeEffects), RuntimeError> {
        let mut loaded_servers = Vec::new();
        let mut last_active = 0;

        if let Some(path) = config.config_path.as_deref()
            && let Some((servers, active_idx)) =
                load_config(path).map_err(RuntimeError::ConfigIo)?
            && !servers.is_empty()
        {
            loaded_servers = servers;
            last_active = active_idx;
        }

        let mut rt = Self {
            config,
            cred_store,
            servers: loaded_servers,
            last_active_server: last_active,
            slots: HashMap::new(),
            navigation_states: HashMap::new(),
            remote_infos: HashMap::new(),
            last_badges: ShellBadgeSnapshot::default(),
        };

        if rt.servers.is_empty()
            && let Some(legacy) = rt
                .cred_store
                .load_legacy_session()
                .map_err(RuntimeError::CredentialStore)?
        {
            let id = generate_server_id();
            let name = derive_server_name_from_url(&legacy.server_url);
            let url = normalize_server_url(&legacy.server_url);
            rt.servers.push(ServerConfigEntry {
                id: id.clone(),
                name,
                url: url.clone(),
                order: 0,
            });
            rt.last_active_server = 0;
            rt.cred_store
                .save_server_session(&id, &url, &legacy.token)
                .map_err(RuntimeError::CredentialStore)?;
            rt.cred_store
                .clear_legacy_session()
                .map_err(RuntimeError::CredentialStore)?;
            rt.persist_config()?;
        }

        let effects = rt.boot();
        Ok((rt, effects))
    }

    pub fn empty(config: RuntimeConfig, cred_store: Box<dyn CredentialStore>) -> Self {
        Self {
            config,
            cred_store,
            servers: Vec::new(),
            last_active_server: 0,
            slots: HashMap::new(),
            navigation_states: HashMap::new(),
            remote_infos: HashMap::new(),
            last_badges: ShellBadgeSnapshot::default(),
        }
    }

    fn boot(&mut self) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        if self.servers.is_empty() {
            effects.workspace = Some(WorkspaceTransition::ShowOnboarding);
            return effects;
        }

        let active_idx = self.last_active_server.min(self.servers.len() - 1);
        let active_entry = self.servers[active_idx].clone();
        let active_id = ServerId(active_entry.id.clone());

        effects.tasks.push(NetworkTask::FetchRemoteInfo {
            server_id: active_id.clone(),
            server_url: active_entry.url.clone(),
            is_canonical_check: false,
        });

        match self.cred_store.load_server_session(active_id.as_str()) {
            Ok(Some(stored)) => {
                let slot = self.slots.entry(active_id.clone()).or_default();
                slot.restoring = true;
                slot.auth_generation = slot.auth_generation.wrapping_add(1);
                let auth_generation = slot.auth_generation;
                Self::start_loading_on_slot(slot, &active_id, &mut effects);
                effects.tasks.push(NetworkTask::ValidateStoredSession {
                    server_id: active_id.clone(),
                    auth_generation,
                    server_url: stored.server_url,
                    token: stored.token,
                });
                effects.workspace = Some(WorkspaceTransition::AwaitRestore {
                    server_url: active_entry.url.clone(),
                    restore_nav: None,
                });
            }
            Ok(None) => {
                effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                    server_url: active_entry.url.clone(),
                    notice: None,
                    error: None,
                });
            }
            Err(err) => {
                effects
                    .warnings
                    .push(format!("Failed to load server session from keyring: {err}"));
                effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                    server_url: active_entry.url.clone(),
                    notice: None,
                    error: Some(err),
                });
            }
        }

        // Queue background restores for inactive Servers after the active Server.
        let bg_ids: Vec<ServerId> = self
            .servers
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != active_idx)
            .map(|(_, srv)| ServerId(srv.id.clone()))
            .collect();
        for bg_id in bg_ids {
            match self.cred_store.load_server_session(bg_id.as_str()) {
                Ok(Some(stored)) => {
                    self.enqueue_session_restore(&bg_id, stored, &mut effects);
                }
                Ok(None) => {}
                Err(err) => {
                    effects.warnings.push(format!(
                        "Failed to load background session for {bg_id} from keyring: {err}"
                    ));
                }
            }
        }

        self.last_badges = self.shell_badges();
        effects
    }

    // --- Queries / composable snapshots ---

    pub fn active_server_id(&self) -> Option<ServerId> {
        self.servers
            .get(self.last_active_server)
            .map(|s| ServerId(s.id.clone()))
    }

    pub fn active_server(&self) -> Option<&ServerConfigEntry> {
        self.servers.get(self.last_active_server)
    }

    pub fn active_server_index(&self) -> Option<usize> {
        (!self.servers.is_empty()).then(|| self.last_active_server.min(self.servers.len() - 1))
    }

    pub fn server_by_id(&self, server_id: &ServerId) -> Option<&ServerConfigEntry> {
        self.servers.iter().find(|s| s.id == server_id.0)
    }

    pub fn server_id_at_index(&self, index: usize) -> Option<ServerId> {
        self.servers.get(index).map(|s| ServerId(s.id.clone()))
    }

    pub fn server_id_at_shortcut_number(&self, number: usize) -> Option<ServerId> {
        if !(1..=9).contains(&number) {
            return None;
        }
        self.servers.get(number - 1).map(|s| ServerId(s.id.clone()))
    }

    pub fn config_snapshot(&self) -> Vec<ServerConfigEntry> {
        self.servers.clone()
    }

    pub fn remote_info(&self, server_id: &ServerId) -> Option<&ServerRemoteInfo> {
        self.remote_infos.get(server_id)
    }

    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    pub fn len(&self) -> usize {
        self.servers.len()
    }

    #[cfg(test)]
    pub fn validate_url(
        &self,
        input: &str,
        exclude_server_id: Option<&ServerId>,
        probe: &dyn ServerProbe,
    ) -> UrlValidationResult {
        validate_server_url_against_entries(
            input,
            &self.servers,
            exclude_server_id.map(ServerId::as_str),
            probe,
        )
    }

    #[cfg(test)]
    pub fn server_snapshot(&self, id: &ServerId) -> Option<ServerSnapshot> {
        let (idx, entry) = self
            .servers
            .iter()
            .enumerate()
            .find(|(_, s)| s.id == id.0)?;
        Some(self.build_snapshot(idx, entry))
    }

    pub fn switcher_snapshot(&self) -> SwitcherSnapshot {
        let active_label = self
            .active_server()
            .map(|s| {
                if s.name.is_empty() {
                    s.url.clone()
                } else {
                    s.name.clone()
                }
            })
            .unwrap_or_else(|| "No servers configured".to_string());
        let rows = self
            .servers
            .iter()
            .enumerate()
            .map(|(idx, s)| self.build_snapshot(idx, s))
            .collect();
        SwitcherSnapshot {
            active_label,
            active_index: self.active_server_index(),
            badges: self.shell_badges(),
            rows,
        }
    }

    pub fn shell_badges(&self) -> ShellBadgeSnapshot {
        let mut snap = ShellBadgeSnapshot::default();
        for (idx, srv) in self.servers.iter().enumerate() {
            let Some(slot) = self.slots.get(&ServerId(srv.id.clone())) else {
                continue;
            };
            let target = if idx == self.last_active_server {
                &mut snap.active
            } else {
                &mut snap.background
            };
            if slot.status == ServerConnectionStatus::SessionExpired {
                target.has_session_expired = true;
            } else {
                if slot.has_unreads {
                    target.has_unreads = true;
                }
                target.mentions = target.mentions.saturating_add(slot.mentions.max(0));
            }
        }
        snap.total = BadgeSummary {
            has_unreads: snap.active.has_unreads || snap.background.has_unreads,
            mentions: snap
                .active
                .mentions
                .saturating_add(snap.background.mentions),
            has_session_expired: snap.active.has_session_expired
                || snap.background.has_session_expired,
        };
        snap
    }

    pub fn loading_active_view(&self) -> Option<LoadingScreenViewState> {
        let active = self.active_server()?;
        let id = ServerId(active.id.clone());
        let slot = self.slots.get(&id)?;
        if !slot.loading_visible || matches!(slot.connection_phase, ConnectionPhase::Error { .. }) {
            return None;
        }
        let server_name = if active.name.is_empty() {
            active.url.clone()
        } else {
            active.name.clone()
        };
        let retry_attempt = match slot.connection_phase {
            ConnectionPhase::Retrying {
                attempt,
                max_attempts,
                ..
            } => Some((attempt, max_attempts)),
            _ => None,
        };
        Some(LoadingScreenViewState {
            server_id: id,
            server_name,
            server_url: active.url.clone(),
            retry_attempt,
        })
    }

    pub fn connection_error_active_view(&self) -> Option<ConnectionErrorViewState> {
        let active = self.active_server()?;
        let id = ServerId(active.id.clone());
        let slot = self.slots.get(&id)?;
        let ConnectionPhase::Error {
            error_detail,
            is_tls_error,
            tls_kind,
        } = &slot.connection_phase
        else {
            return None;
        };
        let server_name = if active.name.is_empty() {
            active.url.clone()
        } else {
            active.name.clone()
        };
        Some(ConnectionErrorViewState {
            server_id: id,
            server_name,
            server_url: active.url.clone(),
            error_detail: error_detail.clone(),
            is_tls_error: *is_tls_error,
            tls_kind: *tls_kind,
        })
    }

    pub fn connection_retry_banner(&self) -> Option<ConnectionRetryBannerState> {
        let active = self.active_server()?;
        let id = ServerId(active.id.clone());
        let slot = self.slots.get(&id)?;
        let ConnectionPhase::Retrying {
            attempt,
            max_attempts,
            error_detail,
        } = &slot.connection_phase
        else {
            return None;
        };
        Some(ConnectionRetryBannerState {
            server_id: id,
            server_url: active.url.clone(),
            attempt: *attempt,
            max_attempts: *max_attempts,
            error_detail: error_detail.clone(),
        })
    }

    pub fn incompatible_active_view(&self) -> Option<IncompatibleErrorViewState> {
        let active = self.active_server()?;
        let id = ServerId(active.id.clone());
        let info = self.remote_infos.get(&id)?;
        if is_server_version_compatible(Some(&info.server_version)) {
            return None;
        }
        let server_name = if active.name.is_empty() {
            active.url.clone()
        } else {
            active.name.clone()
        };
        Some(IncompatibleErrorViewState {
            server_id: id,
            server_name,
            server_url: active.url.clone(),
            server_version: info.server_version.clone(),
            help_link: info.help_link.clone(),
            report_a_problem_link: info.report_a_problem_link.clone(),
        })
    }

    fn build_snapshot(&self, idx: usize, entry: &ServerConfigEntry) -> ServerSnapshot {
        let id = ServerId(entry.id.clone());
        let slot = self.slots.get(&id);
        let remote_info = self.remote_infos.get(&id).cloned();
        let is_version_compatible =
            is_server_version_compatible(remote_info.as_ref().map(|i| i.server_version.as_str()));
        ServerSnapshot {
            id,
            name: entry.name.clone(),
            url: entry.url.clone(),
            order: entry.order,
            is_active: idx == self.last_active_server,
            connection: slot.map(|s| s.status).unwrap_or_default(),
            badge: slot.map(ConnectionSlot::badge).unwrap_or_default(),
            has_live_session: slot.is_some_and(|s| s.session.is_some()),
            shortcut_number: (idx < 9).then_some(idx + 1),
            remote_info,
            is_version_compatible,
        }
    }

    // --- Commands ---

    pub fn switch_to(
        &mut self,
        target_id: &ServerId,
        leaving: Option<ActiveSessionContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(target_idx) = self.servers.iter().position(|s| s.id == target_id.0) else {
            return Err(RuntimeError::UnknownServer(target_id.clone()));
        };
        if self.last_active_server == target_idx {
            return Ok(RuntimeEffects::default());
        }

        self.save_leaving_context(leaving);
        let prev_active = self.last_active_server;
        self.last_active_server = target_idx;
        if let Err(err) = self.persist_config() {
            self.last_active_server = prev_active;
            return Err(err);
        }

        let mut effects = self.activate_target_after_switch(target_id.clone(), None);
        self.push_badge_signal_if_changed(&mut effects);
        Ok(effects)
    }

    pub fn sign_in(
        &mut self,
        target_server_id: Option<&ServerId>,
        session: LoginSuccess,
    ) -> Result<(ServerId, RuntimeEffects), RuntimeError> {
        let server_url = normalize_server_url(&session.server_url);
        let mut effects = RuntimeEffects::default();

        let prev_active = self.last_active_server;
        let (server_id, created_new) = if let Some(id) = target_server_id {
            if !self.servers.iter().any(|s| s.id == id.0) {
                return Err(RuntimeError::UnknownServer(id.clone()));
            }
            (id.clone(), false)
        } else {
            let new_id = ServerId(generate_server_id());
            let name = derive_server_name_from_url(&server_url);
            let order = self.servers.len();
            self.servers.push(ServerConfigEntry {
                id: new_id.0.clone(),
                name,
                url: server_url.clone(),
                order,
            });
            self.last_active_server = order;
            (new_id, true)
        };

        if created_new && let Err(err) = self.persist_config() {
            self.servers.pop();
            self.last_active_server = prev_active;
            return Err(err);
        }

        if let Some(token) = session.token.as_deref().filter(|t| !t.trim().is_empty())
            && let Err(err) =
                self.cred_store
                    .save_server_session(server_id.as_str(), &server_url, token)
        {
            if created_new {
                self.servers.pop();
                self.last_active_server = prev_active;
                let _ = self.persist_config();
            }
            return Err(RuntimeError::CredentialStore(err));
        }

        if created_new {
            effects.shell.push(ShellSignal::ServersChanged);
        }

        let slot = self.slots.entry(server_id.clone()).or_default();
        slot.reset_live_state(false);
        slot.session = Some(session.clone());
        slot.status = ServerConnectionStatus::Connected;
        let ws_gen = slot.ws_generation;
        let sync_gen = slot.sync_generation;

        if let Some(token) = session.token.clone().filter(|t| !t.trim().is_empty()) {
            effects.ws.push(WebSocketEffect::Connect {
                server_id: server_id.clone(),
                generation: ws_gen,
                server_url: server_url.clone(),
                token,
            });
        }
        effects.tasks.push(NetworkTask::FetchRemoteInfo {
            server_id: server_id.clone(),
            server_url: server_url.clone(),
            is_canonical_check: false,
        });
        effects.tasks.push(NetworkTask::FetchTeamsUnread {
            server_id: server_id.clone(),
            generation: sync_gen,
            session: session.clone(),
        });
        effects.workspace = Some(WorkspaceTransition::Activate {
            server_id: server_id.clone(),
            server_url,
            session,
            own_status: slot.own_status.clone(),
            restore_nav: self.navigation_states.remove(&server_id),
        });
        self.push_badge_signal_if_changed(&mut effects);
        Ok((server_id, effects))
    }

    pub fn sign_out(&mut self) -> Result<RuntimeEffects, RuntimeError> {
        let mut effects = RuntimeEffects::default();
        let Some(active_entry) = self.active_server().cloned() else {
            effects.workspace = Some(WorkspaceTransition::ShowOnboarding);
            return Ok(effects);
        };
        let active_id = ServerId(active_entry.id.clone());

        self.cred_store
            .clear_server_session(active_id.as_str())
            .map_err(RuntimeError::CredentialStore)?;
        self.navigation_states.remove(&active_id);

        if let Some(slot) = self.slots.get_mut(&active_id) {
            if let Some(prev_session) = slot.session.take() {
                effects.tasks.push(NetworkTask::LogoutRemote {
                    session: prev_session,
                });
            }
            slot.reset_live_state(true);
        }

        effects.ws.push(WebSocketEffect::Disconnect {
            server_id: active_id.clone(),
        });
        effects.workspace = Some(WorkspaceTransition::ShowSignIn {
            server_url: active_entry.url,
            notice: None,
            error: None,
        });
        self.push_badge_signal_if_changed(&mut effects);
        Ok(effects)
    }

    pub fn add_server(
        &mut self,
        name: String,
        validated_url: String,
        remote_info: Option<ServerRemoteInfo>,
        leaving: Option<ActiveSessionContext>,
    ) -> Result<(ServerId, RuntimeEffects), RuntimeError> {
        self.save_leaving_context(leaving);
        let id = ServerId(generate_server_id());
        let normalized_url = normalize_server_url(&validated_url);
        let trimmed_name = name.trim().to_string();
        let final_name = if trimmed_name.is_empty() {
            derive_server_name_from_url(&normalized_url)
        } else {
            trimmed_name
        };
        let order = self.servers.len();
        self.servers.push(ServerConfigEntry {
            id: id.0.clone(),
            name: final_name,
            url: normalized_url.clone(),
            order,
        });
        let prev_active = self.last_active_server;
        self.last_active_server = order;

        if let Err(err) = self.persist_config() {
            self.servers.pop();
            self.last_active_server = prev_active;
            return Err(err);
        }

        if let Some(info) = remote_info {
            self.remote_infos.insert(id.clone(), info);
        }

        let mut effects = RuntimeEffects::default();
        effects.shell.push(ShellSignal::ServersChanged);
        effects.workspace = Some(WorkspaceTransition::ShowSignIn {
            server_url: normalized_url,
            notice: None,
            error: None,
        });
        self.push_badge_signal_if_changed(&mut effects);
        Ok((id, effects))
    }

    pub fn edit_server(
        &mut self,
        server_id: &ServerId,
        new_name: String,
        new_url: String,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(idx) = self.servers.iter().position(|s| s.id == server_id.0) else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        let normalized_url = normalize_server_url(&new_url);
        let trimmed_name = new_name.trim().to_string();
        let name = if trimmed_name.is_empty() {
            derive_server_name_from_url(&normalized_url)
        } else {
            trimmed_name
        };

        let url_changed = self.servers[idx].url != normalized_url;
        let prev_entry = self.servers[idx].clone();
        self.servers[idx].name = name;
        self.servers[idx].url = normalized_url.clone();
        if let Err(err) = self.persist_config() {
            self.servers[idx] = prev_entry;
            return Err(err);
        }
        if url_changed {
            self.cred_store
                .clear_server_session(server_id.as_str())
                .map_err(RuntimeError::CredentialStore)?;
        }

        let mut effects = RuntimeEffects::default();
        effects.shell.push(ShellSignal::ServersChanged);
        let is_active = idx == self.last_active_server;

        if url_changed {
            self.navigation_states.remove(server_id);
            self.remote_infos.remove(server_id);
            if let Some(slot) = self.slots.get_mut(server_id) {
                slot.reset_live_state(true);
            }
            effects.ws.push(WebSocketEffect::Disconnect {
                server_id: server_id.clone(),
            });
            effects.tasks.push(NetworkTask::FetchRemoteInfo {
                server_id: server_id.clone(),
                server_url: normalized_url.clone(),
                is_canonical_check: false,
            });
            if is_active {
                effects.shell.push(ShellSignal::ActiveServerUrlChanged {
                    server_id: server_id.clone(),
                    server_url: normalized_url.clone(),
                });
                effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                    server_url: normalized_url,
                    notice: Some("Server URL changed. Please sign in again.".to_string()),
                    error: None,
                });
            }
        }
        self.push_badge_signal_if_changed(&mut effects);
        Ok(effects)
    }

    pub fn move_server(
        &mut self,
        dragged_id: &ServerId,
        target_id: &ServerId,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(from_idx) = self.servers.iter().position(|s| s.id == dragged_id.0) else {
            return Err(RuntimeError::UnknownServer(dragged_id.clone()));
        };
        let Some(to_idx) = self.servers.iter().position(|s| s.id == target_id.0) else {
            return Err(RuntimeError::UnknownServer(target_id.clone()));
        };
        if from_idx == to_idx {
            return Ok(RuntimeEffects::default());
        }

        let prev_servers = self.servers.clone();
        let prev_active = self.last_active_server;
        let active_id = self
            .servers
            .get(self.last_active_server)
            .map(|s| s.id.clone());

        let moved = self.servers.remove(from_idx);
        self.servers.insert(to_idx, moved);
        for (idx, srv) in self.servers.iter_mut().enumerate() {
            srv.order = idx;
        }
        if let Some(active_id) = active_id
            && let Some(new_active_idx) = self.servers.iter().position(|s| s.id == active_id)
        {
            self.last_active_server = new_active_idx;
        }

        if let Err(err) = self.persist_config() {
            self.servers = prev_servers;
            self.last_active_server = prev_active;
            return Err(err);
        }

        let mut effects = RuntimeEffects::default();
        effects.shell.push(ShellSignal::ServersChanged);
        Ok(effects)
    }

    pub fn execute_confirm(
        &mut self,
        action: ServerConfirmAction,
    ) -> Result<RuntimeEffects, RuntimeError> {
        match action {
            ServerConfirmAction::RemoveServer { server_id, .. } => self.remove_server(&server_id),
            ServerConfirmAction::ClearServerData { server_id, .. } => {
                self.clear_server_data(&server_id)
            }
            ServerConfirmAction::ClearAllData => self.clear_all_data(),
        }
    }

    fn remove_server(&mut self, server_id: &ServerId) -> Result<RuntimeEffects, RuntimeError> {
        let Some(remove_idx) = self.servers.iter().position(|s| s.id == server_id.0) else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };

        let prev_servers = self.servers.clone();
        let prev_active = self.last_active_server;
        let active_id = self
            .servers
            .get(self.last_active_server)
            .map(|s| s.id.clone());
        let removed_was_active = active_id.as_deref() == Some(server_id.as_str());

        self.servers.remove(remove_idx);
        for (idx, srv) in self.servers.iter_mut().enumerate() {
            srv.order = idx;
        }

        if self.servers.is_empty() {
            self.last_active_server = 0;
        } else if removed_was_active {
            self.last_active_server = remove_idx.min(self.servers.len() - 1);
        } else if let Some(active_id) = active_id
            && let Some(new_active_idx) = self.servers.iter().position(|s| s.id == active_id)
        {
            self.last_active_server = new_active_idx;
        } else {
            self.last_active_server = 0;
        }

        if let Err(err) = self.persist_config() {
            self.servers = prev_servers;
            self.last_active_server = prev_active;
            return Err(err);
        }

        self.cred_store
            .clear_server_session(server_id.as_str())
            .map_err(RuntimeError::CredentialStore)?;

        self.navigation_states.remove(server_id);
        self.remote_infos.remove(server_id);
        self.slots.remove(server_id);

        let mut effects = RuntimeEffects::default();
        effects.ws.push(WebSocketEffect::Disconnect {
            server_id: server_id.clone(),
        });
        effects.shell.push(ShellSignal::ServersChanged);

        if removed_was_active {
            if let Some(next_id) = self.active_server_id() {
                let next_effects = self.activate_target_after_switch(next_id, None);
                merge_effects(&mut effects, next_effects);
            } else {
                effects.workspace = Some(WorkspaceTransition::ShowOnboarding);
            }
        }
        self.push_badge_signal_if_changed(&mut effects);
        Ok(effects)
    }

    fn clear_server_data(&mut self, server_id: &ServerId) -> Result<RuntimeEffects, RuntimeError> {
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };

        self.cred_store
            .clear_server_session(server_id.as_str())
            .map_err(RuntimeError::CredentialStore)?;
        self.navigation_states.remove(server_id);
        if let Some(slot) = self.slots.get_mut(server_id) {
            slot.reset_live_state(true);
        }

        let mut effects = RuntimeEffects::default();
        effects.ws.push(WebSocketEffect::Disconnect {
            server_id: server_id.clone(),
        });
        if self.active_server_id().as_ref() == Some(server_id) {
            effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                server_url: entry.url,
                notice: Some("Server data cleared. Please sign in again.".to_string()),
                error: None,
            });
        }
        self.push_badge_signal_if_changed(&mut effects);
        Ok(effects)
    }

    fn clear_all_data(&mut self) -> Result<RuntimeEffects, RuntimeError> {
        let mut effects = RuntimeEffects::default();
        for srv in &self.servers {
            let id = ServerId(srv.id.clone());
            self.cred_store
                .clear_server_session(id.as_str())
                .map_err(RuntimeError::CredentialStore)?;
            effects
                .ws
                .push(WebSocketEffect::Disconnect { server_id: id });
        }
        self.cred_store
            .clear_legacy_session()
            .map_err(RuntimeError::CredentialStore)?;
        self.navigation_states.clear();
        for slot in self.slots.values_mut() {
            slot.reset_live_state(true);
        }

        if let Some(active) = self.active_server().cloned() {
            effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                server_url: active.url,
                notice: Some("All server data cleared. Please sign in again.".to_string()),
                error: None,
            });
        } else {
            effects.workspace = Some(WorkspaceTransition::ShowOnboarding);
        }
        self.push_badge_signal_if_changed(&mut effects);
        Ok(effects)
    }

    pub fn update_active_session_state(&mut self, crt_enabled: bool, own_status: Option<String>) {
        let Some(active_id) = self.active_server_id() else {
            return;
        };
        let slot = self.slots.entry(active_id).or_default();
        slot.crt_enabled = crt_enabled;
        slot.own_status = own_status;
    }

    pub fn on_notification_click(
        &mut self,
        target: NotificationClickTarget,
        leaving: Option<ActiveSessionContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        self.navigate_to(target.into(), leaving)
    }

    pub fn navigate_to(
        &mut self,
        target: NavigationTarget,
        leaving: Option<ActiveSessionContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let active_id = self.active_server_id();
        let needs_switch =
            !target.server_id.0.is_empty() && active_id.as_ref() != Some(&target.server_id);

        if !needs_switch {
            let mut effects = RuntimeEffects::default();
            effects.workspace = Some(WorkspaceTransition::NavigateActive {
                team_id: target.team_id,
                channel_id: target.channel_id,
                root_post_id: target.root_post_id,
            });
            return Ok(effects);
        }

        let Some(target_idx) = self.servers.iter().position(|s| s.id == target.server_id.0) else {
            return Err(RuntimeError::UnknownServer(target.server_id));
        };

        self.save_leaving_context(leaving);
        let prev_active = self.last_active_server;
        self.last_active_server = target_idx;
        if let Err(err) = self.persist_config() {
            self.last_active_server = prev_active;
            return Err(err);
        }

        let drafts = self
            .navigation_states
            .remove(&target.server_id)
            .map(|n| n.composer_drafts)
            .unwrap_or_default();
        let override_nav = ServerNavigationState {
            active_team_id: target.team_id,
            selected_channel_id: target.channel_id,
            active_thread_root_id: target.root_post_id,
            composer_drafts: drafts,
        };
        let mut effects = self.activate_target_after_switch(target.server_id, Some(override_nav));
        self.push_badge_signal_if_changed(&mut effects);
        Ok(effects)
    }

    // --- Async completion feeds (Sans-I/O) ---

    pub fn on_session_restored(
        &mut self,
        server_id: &ServerId,
        auth_generation: u64,
        result: Result<LoginSuccess, MattermostError>,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return effects;
        };
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let Some(slot) = self.slots.get_mut(server_id) else {
            return effects;
        };
        if slot.auth_generation != auth_generation {
            return effects;
        }
        slot.restoring = false;

        match result {
            Ok(session) => {
                slot.session = Some(session.clone());
                slot.status = ServerConnectionStatus::Connected;
                slot.ws_generation = slot.ws_generation.next();
                slot.sync_generation = slot.sync_generation.next();
                slot.connection_generation = slot.connection_generation.next();
                slot.retries_attempted = 0;
                slot.connection_phase = ConnectionPhase::Idle;
                if !is_active {
                    slot.loading_visible = false;
                    slot.loading_generation = slot.loading_generation.next();
                }
                let ws_gen = slot.ws_generation;
                let sync_gen = slot.sync_generation;
                let own_status = slot.own_status.clone();

                if let Some(token) = session.token.clone().filter(|t| !t.trim().is_empty()) {
                    effects.ws.push(WebSocketEffect::Connect {
                        server_id: server_id.clone(),
                        generation: ws_gen,
                        server_url: session.server_url.clone(),
                        token,
                    });
                }
                effects.tasks.push(NetworkTask::FetchTeamsUnread {
                    server_id: server_id.clone(),
                    generation: sync_gen,
                    session: session.clone(),
                });
                if is_active {
                    let restore_nav = self.navigation_states.remove(server_id);
                    effects.workspace = Some(WorkspaceTransition::Activate {
                        server_id: server_id.clone(),
                        server_url: entry.url,
                        session,
                        own_status,
                        restore_nav,
                    });
                }
            }
            Err(err) if err.is_unauthorized() => {
                self.evict_expired_server(server_id, &mut effects);
                if is_active {
                    effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                        server_url: entry.url,
                        notice: None,
                        error: Some(
                            "Your saved session has expired. Please sign in again.".to_string(),
                        ),
                    });
                }
            }
            Err(err) => {
                // Transient or TLS error: preserve stored keyring token and run retry state machine.
                self.handle_connection_failure(server_id, &err, is_active, &mut effects);
            }
        }
        self.push_badge_signal_if_changed(&mut effects);
        effects
    }

    /// Single ingress for ALL WebSocket events (active and background).
    /// Returns `None` when the Server is removed or the generation is stale
    /// so the caller's WebSocket task exits cleanly.
    pub fn on_ws_event(
        &mut self,
        server_id: &ServerId,
        generation: WsGeneration,
        event: WebSocketEvent,
    ) -> Option<RuntimeEffects> {
        if !self.servers.iter().any(|s| s.id == server_id.0) {
            return None;
        }
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let debounce = self.config.unread_sync_debounce;
        let slot = self.slots.get_mut(server_id)?;
        if slot.ws_generation != generation {
            return None;
        }

        let mut effects = RuntimeEffects::default();
        let should_sync_unreads = matches!(
            &event,
            WebSocketEvent::Hello { .. }
                | WebSocketEvent::Posted(_)
                | WebSocketEvent::ChannelViewed
                | WebSocketEvent::MultipleChannelsViewed
                | WebSocketEvent::ChannelMemberUpdated
        );
        if should_sync_unreads {
            slot.sync_generation = slot.sync_generation.next();
            effects.timers.push(TimerEffect {
                server_id: server_id.clone(),
                generation: slot.sync_generation,
                delay: debounce,
            });
        }

        if is_active {
            if let WebSocketEvent::StatusChange { user_id, status } = &event
                && let Some(session) = slot.session.as_ref()
                && session.user.id == *user_id
            {
                slot.own_status = Some(status.clone());
            }
            effects.active_ws_events.push(event);
        } else {
            match event {
                WebSocketEvent::StatusChange { user_id, status } => {
                    if let Some(session) = slot.session.as_ref()
                        && session.user.id == user_id
                    {
                        slot.own_status = Some(status);
                    }
                }
                WebSocketEvent::Posted(posted) => {
                    if let Some(session) = slot.session.clone() {
                        effects.notifications.push(BackgroundNotification {
                            server_id: server_id.clone(),
                            session,
                            own_status: slot.own_status.clone(),
                            crt_enabled: slot.crt_enabled,
                            posted,
                        });
                    }
                }
                _ => {}
            }
        }
        Some(effects)
    }

    pub fn begin_unread_sync(
        &self,
        server_id: &ServerId,
        generation: SyncGeneration,
    ) -> Option<UnreadSyncRequest> {
        let slot = self.slots.get(server_id)?;
        if slot.sync_generation != generation {
            return None;
        }
        let session = slot.session.clone()?;
        Some(UnreadSyncRequest {
            server_id: server_id.clone(),
            generation,
            session,
        })
    }

    pub fn finish_unread_sync(
        &mut self,
        server_id: &ServerId,
        generation: SyncGeneration,
        result: Result<Vec<TeamUnread>, MattermostError>,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let Some(slot) = self.slots.get_mut(server_id) else {
            return effects;
        };
        if slot.sync_generation != generation {
            return effects;
        }

        match result {
            Ok(unreads) => {
                let summary = aggregate_team_unreads(&unreads, slot.crt_enabled);
                slot.has_unreads = summary.has_unreads;
                slot.mentions = summary.mentions.max(0);
            }
            Err(err) if err.is_unauthorized() && !is_active => {
                self.evict_expired_server(server_id, &mut effects);
            }
            Err(_) => {}
        }
        self.push_badge_signal_if_changed(&mut effects);
        effects
    }

    pub fn on_remote_info(
        &mut self,
        server_id: &ServerId,
        probed_url: &str,
        is_canonical_check: bool,
        result: Result<ServerRemoteInfo, ProbeError>,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(idx) = self.servers.iter().position(|s| s.id == server_id.0) else {
            return effects;
        };
        let is_active = idx == self.last_active_server;
        let current_url = self.servers[idx].url.clone();

        let Ok(mut info) = result else {
            if is_canonical_check && let Some(slot) = self.slots.get_mut(server_id) {
                slot.pending_canonical_origin_info = None;
            }
            return effects;
        };

        if is_canonical_check {
            let Some(orig) = self
                .slots
                .get_mut(server_id)
                .and_then(|s| s.pending_canonical_origin_info.take())
            else {
                return effects;
            };
            if info.help_link.is_empty() {
                info.help_link = orig.help_link;
            }
            if info.report_a_problem_link.is_empty() {
                info.report_a_problem_link = orig.report_a_problem_link;
            }
            let normalized = normalize_server_url(probed_url);
            let prev_compat = self.active_is_compatible();
            self.servers[idx].url = normalized.clone();
            self.remote_infos.insert(server_id.clone(), info);
            if let Err(err) = self.persist_config() {
                effects.warnings.push(format!(
                    "Failed to save reconciled server URL for {server_id}: {err}"
                ));
            }
            effects.shell.push(ShellSignal::ServersChanged);
            if is_active {
                effects.shell.push(ShellSignal::ActiveServerUrlChanged {
                    server_id: server_id.clone(),
                    server_url: normalized,
                });
                if prev_compat != self.active_is_compatible() {
                    effects
                        .shell
                        .push(ShellSignal::ActiveServerCompatibilityChanged);
                }
            }
            return effects;
        }

        if !probed_url.is_empty()
            && !normalize_server_url(probed_url).eq_ignore_ascii_case(&current_url)
        {
            return effects;
        }

        let prev_compat = self.active_is_compatible();
        self.remote_infos.insert(server_id.clone(), info.clone());
        if is_active && prev_compat != self.active_is_compatible() {
            effects
                .shell
                .push(ShellSignal::ActiveServerCompatibilityChanged);
        }

        if let Some(site_parsed) = parse_server_url(&info.site_url) {
            let site_url_norm = site_parsed.with_scheme(&site_parsed.scheme);
            if !site_url_norm.eq_ignore_ascii_case(&current_url)
                && find_duplicate_url(&self.servers, &site_parsed, Some(server_id.as_str()))
                    .is_none()
            {
                let slot = self.slots.entry(server_id.clone()).or_default();
                slot.pending_canonical_origin_info = Some(info);
                effects.tasks.push(NetworkTask::FetchRemoteInfo {
                    server_id: server_id.clone(),
                    server_url: site_url_norm,
                    is_canonical_check: true,
                });
            }
        }
        effects
    }

    pub fn on_loading_ceiling_elapsed(
        &mut self,
        server_id: &ServerId,
        generation: LoadingGeneration,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let Some(slot) = self.slots.get_mut(server_id) else {
            return effects;
        };
        if slot.loading_generation != generation || !slot.loading_visible {
            return effects;
        }
        slot.loading_visible = false;
        if is_active {
            effects
                .shell
                .push(ShellSignal::ActiveServerConnectionChanged);
        }
        effects
    }

    pub fn on_retry_timer_elapsed(
        &mut self,
        server_id: &ServerId,
        generation: ConnectionGeneration,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return effects;
        };
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let Some(slot) = self.slots.get_mut(server_id) else {
            return effects;
        };
        if slot.connection_generation != generation
            || !matches!(slot.connection_phase, ConnectionPhase::Retrying { .. })
        {
            return effects;
        }
        if slot.session.is_some() {
            if is_active {
                effects.workspace = Some(WorkspaceTransition::ReloadActive {
                    server_id: server_id.clone(),
                    clear_caches: false,
                });
            } else {
                effects.tasks.push(NetworkTask::PingServer {
                    server_id: server_id.clone(),
                    generation,
                    server_url: entry.url,
                });
            }
            return effects;
        }
        match self.cred_store.load_server_session(server_id.as_str()) {
            Ok(Some(stored)) => {
                self.enqueue_session_restore(server_id, stored, &mut effects);
            }
            Ok(None) => {
                let slot = self.slots.entry(server_id.clone()).or_default();
                slot.reset_live_state(false);
                if is_active {
                    effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                        server_url: entry.url,
                        notice: None,
                        error: None,
                    });
                }
            }
            Err(err) => {
                let slot = self.slots.entry(server_id.clone()).or_default();
                slot.reset_live_state(false);
                if is_active {
                    effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                        server_url: entry.url,
                        notice: None,
                        error: Some(err),
                    });
                }
            }
        }
        effects
    }

    pub fn on_ping_timer_elapsed(
        &mut self,
        server_id: &ServerId,
        generation: ConnectionGeneration,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return effects;
        };
        let Some(slot) = self.slots.get(server_id) else {
            return effects;
        };
        if slot.connection_generation != generation
            || !matches!(
                slot.connection_phase,
                ConnectionPhase::Error {
                    is_tls_error: false,
                    ..
                }
            )
        {
            return effects;
        }
        effects.tasks.push(NetworkTask::PingServer {
            server_id: server_id.clone(),
            generation,
            server_url: entry.url,
        });
        effects
    }

    pub fn on_ping_result(
        &mut self,
        server_id: &ServerId,
        generation: ConnectionGeneration,
        result: Result<(), MattermostError>,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return effects;
        };
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let Some(slot) = self.slots.get_mut(server_id) else {
            return effects;
        };
        if slot.connection_generation != generation {
            return effects;
        }
        let in_recoverable_error = matches!(
            slot.connection_phase,
            ConnectionPhase::Error {
                is_tls_error: false,
                ..
            }
        );
        let in_retrying_with_session = slot.session.is_some()
            && matches!(slot.connection_phase, ConnectionPhase::Retrying { .. });
        if !in_recoverable_error && !in_retrying_with_session {
            return effects;
        }

        match result {
            Ok(()) => {
                self.restart_connection_attempt(
                    server_id,
                    &entry.url,
                    false,
                    is_active,
                    &mut effects,
                );
            }
            Err(err) if in_retrying_with_session => {
                self.handle_connection_failure(server_id, &err, is_active, &mut effects);
            }
            Err(err) => {
                if let Some(kind) = err.tls_failure_kind() {
                    slot.connection_generation = slot.connection_generation.next();
                    slot.connection_phase = ConnectionPhase::Error {
                        error_detail: err.to_string(),
                        is_tls_error: true,
                        tls_kind: Some(kind),
                    };
                } else {
                    slot.connection_phase = ConnectionPhase::Error {
                        error_detail: err.to_string(),
                        is_tls_error: false,
                        tls_kind: None,
                    };
                    effects
                        .connection_timers
                        .push(ConnectionTimerEffect::PingProbe {
                            server_id: server_id.clone(),
                            generation,
                            delay: CONNECTION_PING_INTERVAL,
                        });
                }
                if is_active {
                    effects
                        .shell
                        .push(ShellSignal::ActiveServerConnectionChanged);
                }
            }
        }
        effects
    }

    pub fn retry_connection(
        &mut self,
        server_id: &ServerId,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let mut effects = RuntimeEffects::default();
        self.restart_connection_attempt(server_id, &entry.url, false, is_active, &mut effects);
        Ok(effects)
    }

    pub fn clear_cache_and_reload(
        &mut self,
        server_id: &ServerId,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let mut effects = RuntimeEffects::default();
        self.restart_connection_attempt(server_id, &entry.url, true, is_active, &mut effects);
        Ok(effects)
    }

    pub fn on_workspace_loaded(&mut self, server_id: &ServerId) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let Some(slot) = self.slots.get_mut(server_id) else {
            return effects;
        };
        let mut changed = false;
        if slot.loading_visible {
            slot.loading_visible = false;
            slot.loading_generation = slot.loading_generation.next();
            changed = true;
        }
        if slot.connection_phase != ConnectionPhase::Idle || slot.retries_attempted > 0 {
            slot.connection_phase = ConnectionPhase::Idle;
            slot.retries_attempted = 0;
            slot.connection_generation = slot.connection_generation.next();
            changed = true;
        }
        if changed && is_active {
            effects
                .shell
                .push(ShellSignal::ActiveServerConnectionChanged);
        }
        effects
    }

    pub fn on_workspace_load_failed(
        &mut self,
        server_id: &ServerId,
        err: MattermostError,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return effects;
        };
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        if err.is_unauthorized() {
            self.evict_expired_server(server_id, &mut effects);
            if is_active {
                effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                    server_url: entry.url,
                    notice: None,
                    error: Some(
                        "Your saved session has expired. Please sign in again.".to_string(),
                    ),
                });
            }
            self.push_badge_signal_if_changed(&mut effects);
            return effects;
        }
        self.handle_connection_failure(server_id, &err, is_active, &mut effects);
        effects
    }

    // --- Internal helpers ---

    fn start_loading_on_slot(
        slot: &mut ConnectionSlot,
        server_id: &ServerId,
        effects: &mut RuntimeEffects,
    ) {
        slot.loading_visible = true;
        slot.loading_generation = slot.loading_generation.next();
        effects
            .connection_timers
            .push(ConnectionTimerEffect::LoadingCeiling {
                server_id: server_id.clone(),
                generation: slot.loading_generation,
                delay: LOADING_SCREEN_CEILING,
            });
    }

    fn restart_connection_attempt(
        &mut self,
        server_id: &ServerId,
        server_url: &str,
        clear_caches: bool,
        is_active: bool,
        effects: &mut RuntimeEffects,
    ) {
        let live_session = {
            let slot = self.slots.entry(server_id.clone()).or_default();
            slot.connection_generation = slot.connection_generation.next();
            slot.retries_attempted = 0;
            slot.connection_phase = ConnectionPhase::Idle;
            slot.session.clone()
        };

        if let Some(session) = live_session {
            if is_active {
                let slot = self.slots.entry(server_id.clone()).or_default();
                Self::start_loading_on_slot(slot, server_id, effects);
                effects.workspace = Some(WorkspaceTransition::ReloadActive {
                    server_id: server_id.clone(),
                    clear_caches,
                });
            }
            let sync_gen = {
                let slot = self.slots.entry(server_id.clone()).or_default();
                slot.sync_generation = slot.sync_generation.next();
                slot.sync_generation
            };
            effects.tasks.push(NetworkTask::FetchRemoteInfo {
                server_id: server_id.clone(),
                server_url: server_url.to_string(),
                is_canonical_check: false,
            });
            effects.tasks.push(NetworkTask::FetchTeamsUnread {
                server_id: server_id.clone(),
                generation: sync_gen,
                session,
            });
            if is_active {
                effects
                    .shell
                    .push(ShellSignal::ActiveServerConnectionChanged);
            }
            return;
        }

        match self.cred_store.load_server_session(server_id.as_str()) {
            Ok(Some(stored)) => {
                if is_active {
                    let slot = self.slots.entry(server_id.clone()).or_default();
                    Self::start_loading_on_slot(slot, server_id, effects);
                    let restore_nav = self.navigation_states.get(server_id).cloned();
                    effects.workspace = Some(WorkspaceTransition::AwaitRestore {
                        server_url: server_url.to_string(),
                        restore_nav,
                    });
                }
                self.enqueue_session_restore(server_id, stored, effects);
                effects.tasks.push(NetworkTask::FetchRemoteInfo {
                    server_id: server_id.clone(),
                    server_url: server_url.to_string(),
                    is_canonical_check: false,
                });
            }
            Ok(None) => {
                let slot = self.slots.entry(server_id.clone()).or_default();
                slot.loading_visible = false;
                slot.loading_generation = slot.loading_generation.next();
                if is_active {
                    effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                        server_url: server_url.to_string(),
                        notice: None,
                        error: None,
                    });
                }
            }
            Err(err) => {
                let slot = self.slots.entry(server_id.clone()).or_default();
                slot.loading_visible = false;
                slot.loading_generation = slot.loading_generation.next();
                if is_active {
                    effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                        server_url: server_url.to_string(),
                        notice: None,
                        error: Some(err),
                    });
                }
            }
        }
        if is_active {
            effects
                .shell
                .push(ShellSignal::ActiveServerConnectionChanged);
        }
    }

    fn handle_connection_failure(
        &mut self,
        server_id: &ServerId,
        err: &MattermostError,
        is_active: bool,
        effects: &mut RuntimeEffects,
    ) {
        let Some(slot) = self.slots.get_mut(server_id) else {
            return;
        };
        slot.status = ServerConnectionStatus::Disconnected;
        slot.connection_generation = slot.connection_generation.next();
        let conn_gen = slot.connection_generation;

        if let Some(kind) = err.tls_failure_kind() {
            slot.loading_visible = false;
            slot.loading_generation = slot.loading_generation.next();
            slot.connection_phase = ConnectionPhase::Error {
                error_detail: err.to_string(),
                is_tls_error: true,
                tls_kind: Some(kind),
            };
        } else if slot.retries_attempted < MAX_CONNECTION_RETRIES {
            slot.retries_attempted += 1;
            slot.connection_phase = ConnectionPhase::Retrying {
                attempt: slot.retries_attempted,
                max_attempts: MAX_CONNECTION_RETRIES,
                error_detail: err.to_string(),
            };
            effects
                .connection_timers
                .push(ConnectionTimerEffect::Retry {
                    server_id: server_id.clone(),
                    generation: conn_gen,
                    delay: CONNECTION_RETRY_INTERVAL,
                });
        } else {
            slot.loading_visible = false;
            slot.loading_generation = slot.loading_generation.next();
            slot.connection_phase = ConnectionPhase::Error {
                error_detail: err.to_string(),
                is_tls_error: false,
                tls_kind: None,
            };
            effects
                .connection_timers
                .push(ConnectionTimerEffect::PingProbe {
                    server_id: server_id.clone(),
                    generation: conn_gen,
                    delay: CONNECTION_PING_INTERVAL,
                });
        }

        if is_active {
            effects
                .shell
                .push(ShellSignal::ActiveServerConnectionChanged);
        }
    }

    fn enqueue_session_restore(
        &mut self,
        server_id: &ServerId,
        stored: super::credentials::StoredSession,
        effects: &mut RuntimeEffects,
    ) {
        let slot = self.slots.entry(server_id.clone()).or_default();
        slot.restoring = true;
        slot.auth_generation = slot.auth_generation.wrapping_add(1);
        let auth_generation = slot.auth_generation;
        effects.tasks.push(NetworkTask::ValidateStoredSession {
            server_id: server_id.clone(),
            auth_generation,
            server_url: stored.server_url,
            token: stored.token,
        });
    }

    fn evict_expired_server(&mut self, server_id: &ServerId, effects: &mut RuntimeEffects) {
        if let Err(err) = self.cred_store.clear_server_session(server_id.as_str()) {
            effects.warnings.push(format!(
                "Failed to clear expired session for {server_id}: {err}"
            ));
        }
        if let Some(slot) = self.slots.get_mut(server_id) {
            slot.mark_expired();
        }
        effects.ws.push(WebSocketEffect::Disconnect {
            server_id: server_id.clone(),
        });
        effects.shell.push(ShellSignal::ServerSessionExpired {
            server_id: server_id.clone(),
        });
    }

    fn active_is_compatible(&self) -> bool {
        let Some(active_id) = self.active_server_id() else {
            return true;
        };
        let ver = self
            .remote_infos
            .get(&active_id)
            .map(|i| i.server_version.as_str());
        is_server_version_compatible(ver)
    }

    fn save_leaving_context(&mut self, leaving: Option<ActiveSessionContext>) {
        let (Some(active_id), Some(ctx)) = (self.active_server_id(), leaving) else {
            return;
        };
        self.navigation_states
            .insert(active_id.clone(), ctx.navigation);
        let slot = self.slots.entry(active_id).or_default();
        slot.crt_enabled = ctx.crt_enabled;
        slot.own_status = ctx.own_status;
    }

    fn activate_target_after_switch(
        &mut self,
        target_id: ServerId,
        override_nav: Option<ServerNavigationState>,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(entry) = self.server_by_id(&target_id).cloned() else {
            effects.workspace = Some(WorkspaceTransition::ShowOnboarding);
            return effects;
        };

        effects.tasks.push(NetworkTask::FetchRemoteInfo {
            server_id: target_id.clone(),
            server_url: entry.url.clone(),
            is_canonical_check: false,
        });

        let restore_nav = override_nav.or_else(|| self.navigation_states.remove(&target_id));

        // Zero-reconnect instant promotion if target already has a live background session.
        if let Some(slot) = self.slots.get_mut(&target_id)
            && let Some(session) = slot.session.clone()
        {
            let own_status = slot.own_status.clone();
            Self::start_loading_on_slot(slot, &target_id, &mut effects);
            effects.workspace = Some(WorkspaceTransition::Activate {
                server_id: target_id,
                server_url: entry.url,
                session,
                own_status,
                restore_nav,
            });
            return effects;
        }

        // If a restore is already in flight for this Server, wait for it instead of duplicating.
        if let Some(slot) = self.slots.get_mut(&target_id)
            && slot.restoring
        {
            if !matches!(slot.connection_phase, ConnectionPhase::Error { .. }) {
                Self::start_loading_on_slot(slot, &target_id, &mut effects);
            }
            effects.workspace = Some(WorkspaceTransition::AwaitRestore {
                server_url: entry.url,
                restore_nav,
            });
            return effects;
        }

        // If this Server is already showing ConnectionErrorView or retrying, preserve that state
        // while clearing the previous Server's active session from the viewport.
        if let Some(slot) = self.slots.get(&target_id)
            && matches!(
                slot.connection_phase,
                ConnectionPhase::Error { .. } | ConnectionPhase::Retrying { .. }
            )
        {
            effects.workspace = Some(WorkspaceTransition::AwaitRestore {
                server_url: entry.url,
                restore_nav,
            });
            effects
                .shell
                .push(ShellSignal::ActiveServerConnectionChanged);
            return effects;
        }

        match self.cred_store.load_server_session(target_id.as_str()) {
            Ok(Some(stored)) => {
                let slot = self.slots.entry(target_id.clone()).or_default();
                slot.restoring = true;
                slot.auth_generation = slot.auth_generation.wrapping_add(1);
                let auth_generation = slot.auth_generation;
                Self::start_loading_on_slot(slot, &target_id, &mut effects);
                effects.tasks.push(NetworkTask::ValidateStoredSession {
                    server_id: target_id.clone(),
                    auth_generation,
                    server_url: stored.server_url,
                    token: stored.token,
                });
                effects.workspace = Some(WorkspaceTransition::AwaitRestore {
                    server_url: entry.url,
                    restore_nav,
                });
            }
            Ok(None) => {
                if let Some(nav) = restore_nav {
                    self.navigation_states.insert(target_id.clone(), nav);
                }
                effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                    server_url: entry.url,
                    notice: None,
                    error: None,
                });
            }
            Err(err) => {
                if let Some(nav) = restore_nav {
                    self.navigation_states.insert(target_id.clone(), nav);
                }
                effects
                    .warnings
                    .push(format!("Failed to load server session from keyring: {err}"));
                effects.workspace = Some(WorkspaceTransition::ShowSignIn {
                    server_url: entry.url,
                    notice: None,
                    error: Some(err),
                });
            }
        }
        effects
    }

    fn persist_config(&self) -> Result<(), RuntimeError> {
        if let Some(path) = self.config.config_path.as_deref() {
            save_config(path, &self.servers, self.last_active_server)
                .map_err(RuntimeError::ConfigIo)?;
        }
        Ok(())
    }

    fn push_badge_signal_if_changed(&mut self, effects: &mut RuntimeEffects) {
        let next = self.shell_badges();
        if next != self.last_badges {
            self.last_badges = next.clone();
            effects.shell.push(ShellSignal::BadgesChanged(next));
        }
    }
}

fn merge_effects(dst: &mut RuntimeEffects, src: RuntimeEffects) {
    dst.ws.extend(src.ws);
    dst.tasks.extend(src.tasks);
    dst.timers.extend(src.timers);
    dst.connection_timers.extend(src.connection_timers);
    if src.workspace.is_some() {
        dst.workspace = src.workspace;
    }
    dst.notifications.extend(src.notifications);
    dst.active_ws_events.extend(src.active_ws_events);
    dst.shell.extend(src.shell);
    dst.warnings.extend(src.warnings);
}
