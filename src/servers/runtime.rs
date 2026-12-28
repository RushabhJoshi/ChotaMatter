use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use crate::composer::ComposerDraft;
use crate::mattermost::{
    LoginSuccess, MattermostError, TeamUnread, TlsFailureKind, aggregate_team_unreads,
};
use crate::notifications::NotificationClickTarget;
use crate::websocket::{PostedEvent, WebSocketEvent};

use super::config::{
    DEFAULT_VIEW_LIMIT, ServerConfigEntry, floor_view_limit, generate_server_id, load_config,
    save_config,
};
use super::credentials::CredentialStore;
use super::popouts::{
    POPOUT_CREATION_COOLDOWN_MS, PopoutEffect, PopoutSnapshot, PopoutTarget, PopoutWindowState,
    format_popout_title,
};
use super::tabs::{
    TabBarSnapshot, TabContext, TabSnapshot, TabState, ViewId, disambiguate_tab_title,
    format_view_limit_message, generate_view_id,
};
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
    UnknownView(ViewId),
    ViewLimitReached { limit: usize },
    PopoutCooldownActive { remaining_ms: u64 },
    ConfigIo(String),
    CredentialStore(String),
    InvalidOperation(String),
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownServer(id) => write!(f, "Unknown server id: {id}"),
            Self::UnknownView(id) => write!(f, "Unknown view id: {id}"),
            Self::ViewLimitReached { limit } => f.write_str(&format_view_limit_message(*limit)),
            Self::PopoutCooldownActive { remaining_ms } => {
                write!(
                    f,
                    "Please wait {remaining_ms}ms before opening another window."
                )
            }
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

pub(crate) fn badge_from_parts(
    session_expired: bool,
    mentions: i64,
    has_unreads: bool,
) -> ServerRowBadge {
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
    ActivateTab {
        #[cfg_attr(not(test), allow(dead_code))]
        server_id: ServerId,
        tab: TabSnapshot,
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

#[derive(Debug, Clone)]
pub struct VisibleWsEvent {
    pub server_id: ServerId,
    pub event: WebSocketEvent,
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
    TabsChanged,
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
    pub visible_ws_events: Vec<VisibleWsEvent>,
    pub evict_caches: Vec<ServerId>,
    pub popouts: Vec<PopoutEffect>,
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
            && self.visible_ws_events.is_empty()
            && self.evict_caches.is_empty()
            && self.popouts.is_empty()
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
    /// Number of open **Popout Windows** (or visibility holders) keeping this **Server**'s
    /// live workspace caches resident even when inactive in the main window (`ADR-0004`).
    popout_visibility_refs: usize,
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
    view_limit: usize,
    views: HashMap<ViewId, TabState>,
    popouts: HashMap<ViewId, PopoutWindowState>,
    last_popout_created_ms: Option<u64>,
    tab_order: HashMap<ServerId, Vec<ViewId>>,
    active_tabs: HashMap<ServerId, ViewId>,
    composer_drafts: HashMap<(ServerId, String), ComposerDraft>,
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
        let mut view_limit = DEFAULT_VIEW_LIMIT;

        if let Some(path) = config.config_path.as_deref()
            && let Some((servers, active_idx, loaded_limit)) =
                load_config(path).map_err(RuntimeError::ConfigIo)?
            && !servers.is_empty()
        {
            loaded_servers = servers;
            last_active = active_idx;
            view_limit = loaded_limit;
        }

        let mut rt = Self {
            config,
            cred_store,
            servers: loaded_servers,
            last_active_server: last_active,
            view_limit,
            views: HashMap::new(),
            popouts: HashMap::new(),
            last_popout_created_ms: None,
            tab_order: HashMap::new(),
            active_tabs: HashMap::new(),
            composer_drafts: HashMap::new(),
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
            rt.view_limit = floor_view_limit(rt.view_limit, rt.servers.len());
            rt.cred_store
                .save_server_session(&id, &url, &legacy.token)
                .map_err(RuntimeError::CredentialStore)?;
            rt.cred_store
                .clear_legacy_session()
                .map_err(RuntimeError::CredentialStore)?;
            rt.persist_config()?;
        }

        // Ephemeral tabs: always initialize exactly one Primary Tab per configured Server.
        let server_ids: Vec<ServerId> = rt.servers.iter().map(|s| ServerId(s.id.clone())).collect();
        for server_id in server_ids {
            rt.ensure_primary_tab(&server_id);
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
            view_limit: DEFAULT_VIEW_LIMIT,
            views: HashMap::new(),
            popouts: HashMap::new(),
            last_popout_created_ms: None,
            tab_order: HashMap::new(),
            active_tabs: HashMap::new(),
            composer_drafts: HashMap::new(),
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

    pub fn session_for_server(&self, server_id: &ServerId) -> Option<&LoginSuccess> {
        self.slots.get(server_id).and_then(|s| s.session.as_ref())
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

    // --- Visible-Server cache residency (`ADR-0004`) ---

    pub fn is_server_visible(&self, server_id: &ServerId) -> bool {
        if self.active_server_id().as_ref() == Some(server_id) {
            return true;
        }
        self.slots
            .get(server_id)
            .is_some_and(|slot| slot.popout_visibility_refs > 0)
    }

    #[cfg(test)]
    pub fn visibility_ref_count(&self, server_id: &ServerId) -> usize {
        self.slots
            .get(server_id)
            .map(|slot| slot.popout_visibility_refs)
            .unwrap_or(0)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn retain_server_visibility(
        &mut self,
        server_id: &ServerId,
    ) -> Result<RuntimeEffects, RuntimeError> {
        if !self.servers.iter().any(|s| s.id == server_id.0) {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        }
        let slot = self.slots.entry(server_id.clone()).or_default();
        slot.popout_visibility_refs = slot.popout_visibility_refs.saturating_add(1);
        Ok(RuntimeEffects::default())
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn release_server_visibility(&mut self, server_id: &ServerId) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let is_active = self.active_server_id().as_ref() == Some(server_id);
        let Some(slot) = self.slots.get_mut(server_id) else {
            return effects;
        };
        if slot.popout_visibility_refs == 0 {
            return effects;
        }
        slot.popout_visibility_refs -= 1;
        if slot.popout_visibility_refs == 0 && !is_active {
            effects.evict_caches.push(server_id.clone());
        }
        effects
    }

    // --- View limit, Tabs & Shared Drafts ---

    pub fn view_limit(&self) -> usize {
        floor_view_limit(self.view_limit, self.servers.len())
    }

    pub fn total_view_count(&self) -> usize {
        self.views.len() + self.popouts.len()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn open_popout_count(&self) -> usize {
        self.popouts.len()
    }

    pub fn popout_snapshot(&self, view_id: &ViewId) -> Option<PopoutSnapshot> {
        self.popouts.get(view_id).map(PopoutSnapshot::from)
    }

    #[cfg(test)]
    pub fn popouts_for_server(&self, server_id: &ServerId) -> Vec<PopoutSnapshot> {
        self.popouts
            .values()
            .filter(|p| &p.server_id == server_id)
            .map(PopoutSnapshot::from)
            .collect()
    }

    pub fn open_popout(
        &mut self,
        server_id: &ServerId,
        target: PopoutTarget,
        channel_name: Option<String>,
        team_name: Option<String>,
        is_dm_or_gm: bool,
        now_ms: u64,
    ) -> Result<(ViewId, RuntimeEffects), RuntimeError> {
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };

        // Deduplicate by (server_id, target) before cooldown and view_limit checks.
        if let Some(existing) = self
            .popouts
            .values()
            .find(|p| &p.server_id == server_id && p.target == target)
        {
            let mut effects = RuntimeEffects::default();
            effects.popouts.push(PopoutEffect::Focus {
                view_id: existing.view_id.clone(),
                server_id: server_id.clone(),
            });
            return Ok((existing.view_id.clone(), effects));
        }

        // Enforce 1000ms global creation cooldown.
        if let Some(prev_ms) = self.last_popout_created_ms {
            let elapsed = now_ms.saturating_sub(prev_ms);
            if elapsed < POPOUT_CREATION_COOLDOWN_MS {
                return Err(RuntimeError::PopoutCooldownActive {
                    remaining_ms: POPOUT_CREATION_COOLDOWN_MS - elapsed,
                });
            }
        }

        // Enforce global view_limit shared across Tabs and Popout Windows.
        let limit = self.view_limit();
        if self.total_view_count() >= limit {
            return Err(RuntimeError::ViewLimitReached { limit });
        }

        let server_name = if entry.name.trim().is_empty() {
            entry.url.as_str()
        } else {
            entry.name.as_str()
        };
        let title = format_popout_title(
            &target,
            channel_name.as_deref(),
            team_name.as_deref(),
            server_name,
            is_dm_or_gm,
        );
        let is_rhs = target.is_rhs();
        let view_id = generate_view_id();
        let parent_view_id = self.active_tabs.get(server_id).cloned();

        self.popouts.insert(
            view_id.clone(),
            PopoutWindowState {
                view_id: view_id.clone(),
                server_id: server_id.clone(),
                parent_view_id,
                target: target.clone(),
                title: title.clone(),
                channel_name,
                team_name,
                is_dm_or_gm,
                is_rhs,
            },
        );
        self.last_popout_created_ms = Some(now_ms);

        let mut effects = self.retain_server_visibility(server_id)?;
        effects.popouts.push(PopoutEffect::Open {
            view_id: view_id.clone(),
            server_id: server_id.clone(),
            target,
            title,
            is_rhs,
        });
        effects.shell.push(ShellSignal::TabsChanged);
        Ok((view_id, effects))
    }

    pub fn close_popout(&mut self, view_id: &ViewId) -> RuntimeEffects {
        let Some(removed) = self.popouts.remove(view_id) else {
            return RuntimeEffects::default();
        };
        let mut effects = self.release_server_visibility(&removed.server_id);
        effects.popouts.push(PopoutEffect::Close {
            view_id: removed.view_id,
            server_id: removed.server_id,
        });
        effects.shell.push(ShellSignal::TabsChanged);
        effects
    }

    pub fn close_all_popouts(&mut self) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let ids: Vec<ViewId> = self.popouts.keys().cloned().collect();
        if ids.is_empty() {
            return effects;
        }
        for id in ids {
            let fx = self.close_popout(&id);
            merge_effects(&mut effects, fx);
        }
        effects
    }

    pub fn on_popout_focused(&self, view_id: &ViewId) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(popout) = self.popouts.get(view_id) else {
            return effects;
        };
        match &popout.target {
            PopoutTarget::Thread {
                channel_id,
                root_post_id,
                ..
            } => {
                effects.popouts.push(PopoutEffect::MarkRead {
                    server_id: popout.server_id.clone(),
                    channel_id: channel_id.clone(),
                    thread_root_id: Some(root_post_id.clone()),
                });
            }
            PopoutTarget::Channel { channel_id, .. } => {
                effects.popouts.push(PopoutEffect::MarkRead {
                    server_id: popout.server_id.clone(),
                    channel_id: channel_id.clone(),
                    thread_root_id: None,
                });
            }
            _ => {}
        }
        effects
    }

    pub fn focus_reply_post_from_popout(
        &self,
        view_id: &ViewId,
        post_id: String,
        channel_id: Option<String>,
        root_post_id: Option<String>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(popout) = self.popouts.get(view_id) else {
            return Err(RuntimeError::UnknownView(view_id.clone()));
        };
        let mut effects = RuntimeEffects::default();
        effects.popouts.push(PopoutEffect::FocusReplyPost {
            server_id: popout.server_id.clone(),
            team_id: popout.target.team_id().map(str::to_string),
            channel_id: channel_id.or_else(|| popout.target.channel_id().map(str::to_string)),
            post_id,
            root_post_id: root_post_id
                .or_else(|| popout.target.thread_root_id().map(str::to_string)),
        });
        Ok(effects)
    }

    pub fn move_tab_to_new_window(
        &mut self,
        server_id: &ServerId,
        view_id: &ViewId,
        leaving: Option<TabContext>,
        channel_name: Option<String>,
        team_name: Option<String>,
        is_dm_or_gm: bool,
        now_ms: u64,
    ) -> Result<(ViewId, RuntimeEffects), RuntimeError> {
        let Some(entry) = self.server_by_id(server_id).cloned() else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        let Some(order) = self.tab_order.get(server_id) else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        let Some(idx) = order.iter().position(|id| id == view_id) else {
            return Err(RuntimeError::UnknownView(view_id.clone()));
        };
        if !self.views.contains_key(view_id) {
            return Err(RuntimeError::UnknownView(view_id.clone()));
        }
        // Preserve Primary Tab invariant: never move the final Tab out of a Server.
        if order.len() <= 1 {
            return Err(RuntimeError::InvalidOperation(
                "Cannot move the last tab to a new window.".to_string(),
            ));
        }
        let neighbor_id = if idx > 0 {
            order[idx - 1].clone()
        } else {
            order[idx + 1].clone()
        };

        let was_active = self.active_tabs.get(server_id) == Some(view_id);
        if was_active && let Some(ctx) = leaving {
            self.sync_active_tab_context(server_id, ctx);
        }

        let tab = self
            .views
            .get(view_id)
            .expect("tab existence checked above");
        let Some(channel_id) = tab.channel_id.clone() else {
            return Err(RuntimeError::InvalidOperation(
                "No channel is open in this tab.".to_string(),
            ));
        };
        let team_id = tab.team_id.clone();
        let target = PopoutTarget::Channel {
            team_id,
            channel_id,
        };

        // Deduplicate by (server_id, target) without destroying the Tab.
        if let Some(existing) = self
            .popouts
            .values()
            .find(|p| &p.server_id == server_id && p.target == target)
        {
            let mut effects = RuntimeEffects::default();
            effects.popouts.push(PopoutEffect::Focus {
                view_id: existing.view_id.clone(),
                server_id: server_id.clone(),
            });
            return Ok((existing.view_id.clone(), effects));
        }

        // Convert the Tab into a Channel Popout Window (net view delta = 0; bypasses view_limit).
        self.remove_tab_internal(server_id, view_id, idx, neighbor_id, was_active);

        let server_name = if entry.name.trim().is_empty() {
            entry.url.as_str()
        } else {
            entry.name.as_str()
        };
        let title = format_popout_title(
            &target,
            channel_name.as_deref(),
            team_name.as_deref(),
            server_name,
            is_dm_or_gm,
        );
        let new_view_id = generate_view_id();
        let parent_view_id = self.active_tabs.get(server_id).cloned();
        self.popouts.insert(
            new_view_id.clone(),
            PopoutWindowState {
                view_id: new_view_id.clone(),
                server_id: server_id.clone(),
                parent_view_id,
                target: target.clone(),
                title: title.clone(),
                channel_name,
                team_name,
                is_dm_or_gm,
                is_rhs: false,
            },
        );
        self.last_popout_created_ms = Some(now_ms);

        let mut effects = self.retain_server_visibility(server_id)?;
        if was_active
            && self.active_server_id().as_ref() == Some(server_id)
            && let Some(tab_snap) = self.active_tab_snapshot(server_id)
        {
            effects.workspace = Some(WorkspaceTransition::ActivateTab {
                server_id: server_id.clone(),
                tab: tab_snap,
            });
        }
        effects.popouts.push(PopoutEffect::Open {
            view_id: new_view_id.clone(),
            server_id: server_id.clone(),
            target,
            title,
            is_rhs: false,
        });
        effects.shell.push(ShellSignal::TabsChanged);
        Ok((new_view_id, effects))
    }

    pub fn dock_popout_to_main_window(
        &mut self,
        view_id: &ViewId,
        leaving: Option<ActiveSessionContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(popout) = self.popouts.remove(view_id) else {
            return Err(RuntimeError::UnknownView(view_id.clone()));
        };
        let mut effects = RuntimeEffects::default();
        let switched_server = self.active_server_id().as_ref() != Some(&popout.server_id);

        // Switch active Server BEFORE releasing visibility ref so caches are retained on dock.
        if switched_server {
            let sw = self.switch_to(&popout.server_id, leaving)?;
            merge_effects(&mut effects, sw);
        }

        let rel = self.release_server_visibility(&popout.server_id);
        merge_effects(&mut effects, rel);

        match popout.target {
            PopoutTarget::Channel {
                team_id,
                channel_id,
            } => {
                // Reparent Channel Popout back into a Tab (net view delta = 0; bypasses view_limit).
                self.ensure_primary_tab(&popout.server_id);
                let new_tab_id = generate_view_id();
                let new_tab = TabState {
                    id: new_tab_id.clone(),
                    server_id: popout.server_id.clone(),
                    kind: super::tabs::ViewKind::Tab,
                    is_primary: false,
                    team_id: team_id.clone(),
                    team_name: popout.team_name,
                    channel_id: Some(channel_id.clone()),
                    channel_name: popout.channel_name,
                    active_thread_root_id: None,
                    rhs_mode: crate::search::RhsMode::Closed,
                    rhs_query: None,
                    scroll_offset: None,
                    has_unreads: false,
                    mentions: 0,
                };
                self.views.insert(new_tab_id.clone(), new_tab);
                self.tab_order
                    .entry(popout.server_id.clone())
                    .or_default()
                    .push(new_tab_id.clone());
                self.active_tabs
                    .insert(popout.server_id.clone(), new_tab_id);

                if switched_server {
                    match effects.workspace.as_mut() {
                        Some(WorkspaceTransition::Activate { restore_nav, .. })
                        | Some(WorkspaceTransition::AwaitRestore { restore_nav, .. }) => {
                            let mut nav = restore_nav.take().unwrap_or_default();
                            nav.active_team_id = team_id;
                            nav.selected_channel_id = Some(channel_id);
                            nav.active_thread_root_id = None;
                            self.navigation_states
                                .insert(popout.server_id.clone(), nav.clone());
                            *restore_nav = Some(nav);
                        }
                        _ => {}
                    }
                } else if let Some(tab_snap) = self.active_tab_snapshot(&popout.server_id) {
                    effects.workspace = Some(WorkspaceTransition::ActivateTab {
                        server_id: popout.server_id.clone(),
                        tab: tab_snap,
                    });
                }
            }
            other_target => {
                effects.popouts.push(PopoutEffect::DockToMainWindow {
                    server_id: popout.server_id.clone(),
                    target: other_target,
                });
            }
        }

        effects.popouts.push(PopoutEffect::Close {
            view_id: popout.view_id,
            server_id: popout.server_id,
        });
        effects.shell.push(ShellSignal::TabsChanged);
        Ok(effects)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn update_popout_title(
        &mut self,
        view_id: &ViewId,
        channel_name: Option<String>,
        team_name: Option<String>,
        is_dm_or_gm: bool,
    ) -> RuntimeEffects {
        let mut effects = RuntimeEffects::default();
        let Some(server_id) = self.popouts.get(view_id).map(|p| p.server_id.clone()) else {
            return effects;
        };
        let Some(entry) = self.server_by_id(&server_id) else {
            return effects;
        };
        let server_name = if entry.name.trim().is_empty() {
            entry.url.clone()
        } else {
            entry.name.clone()
        };
        let Some(popout) = self.popouts.get_mut(view_id) else {
            return effects;
        };
        let next_title = format_popout_title(
            &popout.target,
            channel_name.as_deref(),
            team_name.as_deref(),
            &server_name,
            is_dm_or_gm,
        );
        popout.channel_name = channel_name;
        popout.team_name = team_name;
        popout.is_dm_or_gm = is_dm_or_gm;
        if popout.title != next_title {
            popout.title = next_title.clone();
            effects.popouts.push(PopoutEffect::UpdateTitle {
                view_id: view_id.clone(),
                title: next_title,
            });
        }
        effects
    }

    fn close_popouts_for_server(&mut self, server_id: &ServerId, effects: &mut RuntimeEffects) {
        let ids: Vec<ViewId> = self
            .popouts
            .values()
            .filter(|p| &p.server_id == server_id)
            .map(|p| p.view_id.clone())
            .collect();
        for id in ids {
            if let Some(removed) = self.popouts.remove(&id) {
                if let Some(slot) = self.slots.get_mut(server_id) {
                    slot.popout_visibility_refs = slot.popout_visibility_refs.saturating_sub(1);
                }
                effects.popouts.push(PopoutEffect::Close {
                    view_id: removed.view_id,
                    server_id: removed.server_id,
                });
            }
        }
    }

    pub fn is_view_limit_reached(&self) -> bool {
        self.total_view_count() >= self.view_limit()
    }

    #[cfg(test)]
    pub fn set_view_limit(&mut self, limit: usize) -> Result<RuntimeEffects, RuntimeError> {
        let prev = self.view_limit;
        self.view_limit = floor_view_limit(limit, self.servers.len());
        if let Err(err) = self.persist_config() {
            self.view_limit = prev;
            return Err(err);
        }
        let mut effects = RuntimeEffects::default();
        effects.shell.push(ShellSignal::TabsChanged);
        Ok(effects)
    }

    pub fn tab_bar_snapshot(&self, server_id: &ServerId) -> Option<TabBarSnapshot> {
        let entry = self.server_by_id(server_id)?;
        let fallback_name = if entry.name.trim().is_empty() {
            entry.url.as_str()
        } else {
            entry.name.as_str()
        };
        let order = self.tab_order.get(server_id)?;
        let server_tabs: Vec<&TabState> =
            order.iter().filter_map(|id| self.views.get(id)).collect();
        let active_tab_id = self.active_tabs.get(server_id).cloned();
        let session_expired = self
            .slots
            .get(server_id)
            .is_some_and(|s| s.status == ServerConnectionStatus::SessionExpired);
        let can_close = server_tabs.len() > 1;
        let tabs = server_tabs
            .iter()
            .map(|tab| TabSnapshot {
                id: tab.id.clone(),
                title: disambiguate_tab_title(tab, &server_tabs, fallback_name),
                is_active: active_tab_id.as_ref() == Some(&tab.id),
                is_primary: tab.is_primary,
                kind: tab.kind,
                badge: tab.badge(session_expired),
                can_close,
                team_id: tab.team_id.clone(),
                channel_id: tab.channel_id.clone(),
                active_thread_root_id: tab.active_thread_root_id.clone(),
                rhs_mode: tab.rhs_mode,
                rhs_query: tab.rhs_query.clone(),
                scroll_offset: tab.scroll_offset,
            })
            .collect();
        let total_views = self.total_view_count();
        let view_limit = self.view_limit();
        Some(TabBarSnapshot {
            server_id: server_id.clone(),
            tabs,
            active_tab_id,
            total_views,
            view_limit,
            is_view_limit_reached: total_views >= view_limit,
            view_limit_message: format_view_limit_message(view_limit),
        })
    }

    pub fn active_tab_snapshot(&self, server_id: &ServerId) -> Option<TabSnapshot> {
        let snap = self.tab_bar_snapshot(server_id)?;
        snap.tabs.into_iter().find(|t| t.is_active)
    }

    pub fn sync_active_tab_context(&mut self, server_id: &ServerId, ctx: TabContext) {
        let Some(tab_id) = self.active_tabs.get(server_id).cloned() else {
            return;
        };
        if let Some(tab) = self.views.get_mut(&tab_id) {
            tab.apply_context(ctx);
        }
    }

    pub fn open_new_tab(
        &mut self,
        server_id: &ServerId,
        leaving: Option<TabContext>,
    ) -> Result<(ViewId, RuntimeEffects), RuntimeError> {
        self.create_secondary_tab(server_id, None, leaving)
    }

    pub fn open_channel_in_new_tab(
        &mut self,
        server_id: &ServerId,
        target: TabContext,
        leaving: Option<TabContext>,
    ) -> Result<(ViewId, RuntimeEffects), RuntimeError> {
        self.create_secondary_tab(server_id, Some(target), leaving)
    }

    fn create_secondary_tab(
        &mut self,
        server_id: &ServerId,
        target: Option<TabContext>,
        leaving: Option<TabContext>,
    ) -> Result<(ViewId, RuntimeEffects), RuntimeError> {
        if !self.servers.iter().any(|s| s.id == server_id.0) {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        }
        let limit = self.view_limit();
        if self.total_view_count() >= limit {
            return Err(RuntimeError::ViewLimitReached { limit });
        }

        self.ensure_primary_tab(server_id);
        if let Some(ctx) = leaving {
            self.sync_active_tab_context(server_id, ctx);
        }
        let active_id = self
            .active_tabs
            .get(server_id)
            .cloned()
            .expect("ensure_primary_tab guarantees an active tab");
        let source = self
            .views
            .get(&active_id)
            .expect("active tab exists in views");
        let mut new_tab = TabState::clone_secondary_from(source);
        if let Some(ctx) = target {
            new_tab.apply_context(ctx);
        }
        let new_id = new_tab.id.clone();

        self.views.insert(new_id.clone(), new_tab);
        self.tab_order
            .entry(server_id.clone())
            .or_default()
            .push(new_id.clone());
        self.active_tabs.insert(server_id.clone(), new_id.clone());

        let mut effects = RuntimeEffects::default();
        if self.active_server_id().as_ref() == Some(server_id)
            && let Some(tab_snap) = self.active_tab_snapshot(server_id)
        {
            effects.workspace = Some(WorkspaceTransition::ActivateTab {
                server_id: server_id.clone(),
                tab: tab_snap,
            });
        }
        effects.shell.push(ShellSignal::TabsChanged);
        Ok((new_id, effects))
    }

    pub fn switch_tab(
        &mut self,
        server_id: &ServerId,
        target_view_id: &ViewId,
        leaving: Option<TabContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(order) = self.tab_order.get(server_id) else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        if !order.contains(target_view_id) || !self.views.contains_key(target_view_id) {
            return Err(RuntimeError::UnknownView(target_view_id.clone()));
        }
        if let Some(ctx) = leaving {
            self.sync_active_tab_context(server_id, ctx);
        }
        if self.active_tabs.get(server_id) == Some(target_view_id) {
            return Ok(RuntimeEffects::default());
        }
        self.active_tabs
            .insert(server_id.clone(), target_view_id.clone());
        let mut effects = RuntimeEffects::default();
        if self.active_server_id().as_ref() == Some(server_id)
            && let Some(tab_snap) = self.active_tab_snapshot(server_id)
        {
            effects.workspace = Some(WorkspaceTransition::ActivateTab {
                server_id: server_id.clone(),
                tab: tab_snap,
            });
        }
        effects.shell.push(ShellSignal::TabsChanged);
        Ok(effects)
    }

    pub fn move_tab(
        &mut self,
        server_id: &ServerId,
        dragged_id: &ViewId,
        target_id: &ViewId,
        leaving: Option<TabContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(order) = self.tab_order.get(server_id) else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        let Some(from_idx) = order.iter().position(|id| id == dragged_id) else {
            return Err(RuntimeError::UnknownView(dragged_id.clone()));
        };
        let Some(to_idx) = order.iter().position(|id| id == target_id) else {
            return Err(RuntimeError::UnknownView(target_id.clone()));
        };
        if !self.views.contains_key(dragged_id) {
            return Err(RuntimeError::UnknownView(dragged_id.clone()));
        }
        if !self.views.contains_key(target_id) {
            return Err(RuntimeError::UnknownView(target_id.clone()));
        }
        if let Some(ctx) = leaving {
            self.sync_active_tab_context(server_id, ctx);
        }

        let active_changed = self.active_tabs.get(server_id) != Some(dragged_id);
        let order_changed = from_idx != to_idx;
        if !order_changed && !active_changed {
            return Ok(RuntimeEffects::default());
        }

        if order_changed && let Some(order) = self.tab_order.get_mut(server_id) {
            let moved = order.remove(from_idx);
            order.insert(to_idx, moved);
        }
        self.active_tabs
            .insert(server_id.clone(), dragged_id.clone());

        let mut effects = RuntimeEffects::default();
        if active_changed
            && self.active_server_id().as_ref() == Some(server_id)
            && let Some(tab_snap) = self.active_tab_snapshot(server_id)
        {
            effects.workspace = Some(WorkspaceTransition::ActivateTab {
                server_id: server_id.clone(),
                tab: tab_snap,
            });
        }
        effects.shell.push(ShellSignal::TabsChanged);
        Ok(effects)
    }

    pub fn cycle_tab(
        &mut self,
        server_id: &ServerId,
        offset: isize,
        leaving: Option<TabContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(order) = self.tab_order.get(server_id) else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        if order.len() <= 1 {
            return Ok(RuntimeEffects::default());
        }
        let active_idx = self
            .active_tabs
            .get(server_id)
            .and_then(|id| order.iter().position(|t| t == id))
            .unwrap_or(0);
        let len = order.len() as isize;
        let next_idx = ((active_idx as isize + offset).rem_euclid(len)) as usize;
        let next_id = order[next_idx].clone();
        self.switch_tab(server_id, &next_id, leaving)
    }

    pub fn switch_tab_by_number(
        &mut self,
        server_id: &ServerId,
        number: usize,
        leaving: Option<TabContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        if !(1..=9).contains(&number) {
            return Ok(RuntimeEffects::default());
        }
        let Some(order) = self.tab_order.get(server_id) else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        let Some(target_id) = order.get(number - 1).cloned() else {
            return Ok(RuntimeEffects::default());
        };
        self.switch_tab(server_id, &target_id, leaving)
    }

    fn remove_tab_internal(
        &mut self,
        server_id: &ServerId,
        view_id: &ViewId,
        idx: usize,
        neighbor_id: ViewId,
        was_active: bool,
    ) {
        let was_primary = self.views.get(view_id).is_some_and(|t| t.is_primary);
        self.views.remove(view_id);
        if let Some(order) = self.tab_order.get_mut(server_id) {
            order.remove(idx);
        }
        if was_primary && let Some(neighbor) = self.views.get_mut(&neighbor_id) {
            neighbor.is_primary = true;
        }
        if was_active {
            self.active_tabs.insert(server_id.clone(), neighbor_id);
        }
    }

    pub fn close_tab(
        &mut self,
        server_id: &ServerId,
        view_id: &ViewId,
        leaving: Option<TabContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(order) = self.tab_order.get(server_id) else {
            return Err(RuntimeError::UnknownServer(server_id.clone()));
        };
        let Some(idx) = order.iter().position(|id| id == view_id) else {
            return Err(RuntimeError::UnknownView(view_id.clone()));
        };
        // Last tab invariant: never close the final Tab on a Server.
        if order.len() <= 1 {
            return Ok(RuntimeEffects::default());
        }

        let neighbor_id = if idx > 0 {
            order[idx - 1].clone()
        } else {
            order[idx + 1].clone()
        };
        if let Some(ctx) = leaving {
            self.sync_active_tab_context(server_id, ctx);
        }
        let was_active = self.active_tabs.get(server_id) == Some(view_id);
        self.remove_tab_internal(server_id, view_id, idx, neighbor_id, was_active);

        let mut effects = RuntimeEffects::default();
        if was_active
            && self.active_server_id().as_ref() == Some(server_id)
            && let Some(tab_snap) = self.active_tab_snapshot(server_id)
        {
            effects.workspace = Some(WorkspaceTransition::ActivateTab {
                server_id: server_id.clone(),
                tab: tab_snap,
            });
        }
        effects.shell.push(ShellSignal::TabsChanged);
        Ok(effects)
    }

    pub fn close_active_tab(
        &mut self,
        server_id: &ServerId,
        leaving: Option<TabContext>,
    ) -> Result<RuntimeEffects, RuntimeError> {
        let Some(active_id) = self.active_tabs.get(server_id).cloned() else {
            return Ok(RuntimeEffects::default());
        };
        self.close_tab(server_id, &active_id, leaving)
    }

    pub fn update_channel_unreads_for_tabs(
        &mut self,
        server_id: &ServerId,
        channel_id: &str,
        has_unreads: bool,
        mentions: i64,
    ) -> bool {
        let Some(order) = self.tab_order.get(server_id) else {
            return false;
        };
        let mut changed = false;
        let clamped_mentions = mentions.max(0);
        for view_id in order {
            if let Some(tab) = self.views.get_mut(view_id)
                && tab.channel_id.as_deref() == Some(channel_id)
                && (tab.has_unreads != has_unreads || tab.mentions != clamped_mentions)
            {
                tab.has_unreads = has_unreads;
                tab.mentions = clamped_mentions;
                changed = true;
            }
        }
        changed
    }

    pub fn save_draft(&mut self, server_id: &ServerId, key: String, draft: ComposerDraft) {
        self.composer_drafts.insert((server_id.clone(), key), draft);
    }

    pub fn remove_draft(&mut self, server_id: &ServerId, key: &str) {
        self.composer_drafts
            .remove(&(server_id.clone(), key.to_string()));
    }

    pub fn draft(&self, server_id: &ServerId, key: &str) -> Option<&ComposerDraft> {
        self.composer_drafts
            .get(&(server_id.clone(), key.to_string()))
    }

    pub fn server_drafts(&self, server_id: &ServerId) -> HashMap<String, ComposerDraft> {
        self.composer_drafts
            .iter()
            .filter(|((sid, _), _)| sid == server_id)
            .map(|((_, key), draft)| (key.clone(), draft.clone()))
            .collect()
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
        let prev_active_id = self.active_server_id();
        self.last_active_server = target_idx;
        if let Err(err) = self.persist_config() {
            self.last_active_server = prev_active;
            return Err(err);
        }

        let mut effects = self.activate_target_after_switch(target_id.clone(), None);
        if let Some(prev_id) = prev_active_id {
            self.maybe_evict_inactive(&prev_id, &mut effects);
        }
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
        let prev_active_id = self.active_server_id();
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
            self.view_limit = floor_view_limit(self.view_limit, self.servers.len());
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

        self.ensure_primary_tab(&server_id);
        if created_new {
            if let Some(prev_id) = prev_active_id {
                self.maybe_evict_inactive(&prev_id, &mut effects);
            }
            effects.shell.push(ShellSignal::ServersChanged);
            effects.shell.push(ShellSignal::TabsChanged);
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
            restore_nav: self.take_restore_nav(&server_id, None),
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
        self.collapse_to_primary_tab(&active_id);
        self.clear_server_drafts(&active_id);

        if let Some(slot) = self.slots.get_mut(&active_id) {
            if let Some(prev_session) = slot.session.take() {
                effects.tasks.push(NetworkTask::LogoutRemote {
                    session: prev_session,
                });
            }
            slot.reset_live_state(true);
        }
        self.close_popouts_for_server(&active_id, &mut effects);
        self.force_evict_server(&active_id, &mut effects);

        effects.ws.push(WebSocketEffect::Disconnect {
            server_id: active_id.clone(),
        });
        effects.shell.push(ShellSignal::TabsChanged);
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
        let prev_active_id = self.active_server_id();
        let prev_limit = self.view_limit;
        self.last_active_server = order;
        self.view_limit = floor_view_limit(self.view_limit, self.servers.len());

        if let Err(err) = self.persist_config() {
            self.servers.pop();
            self.last_active_server = prev_active;
            self.view_limit = prev_limit;
            return Err(err);
        }

        self.ensure_primary_tab(&id);

        if let Some(info) = remote_info {
            self.remote_infos.insert(id.clone(), info);
        }

        let mut effects = RuntimeEffects::default();
        if let Some(prev_id) = prev_active_id {
            self.maybe_evict_inactive(&prev_id, &mut effects);
        }
        effects.shell.push(ShellSignal::ServersChanged);
        effects.shell.push(ShellSignal::TabsChanged);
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
            self.collapse_to_primary_tab(server_id);
            self.clear_server_drafts(server_id);
            self.remote_infos.remove(server_id);
            if let Some(slot) = self.slots.get_mut(server_id) {
                slot.reset_live_state(true);
            }
            self.close_popouts_for_server(server_id, &mut effects);
            self.force_evict_server(server_id, &mut effects);
            effects.ws.push(WebSocketEffect::Disconnect {
                server_id: server_id.clone(),
            });
            effects.shell.push(ShellSignal::TabsChanged);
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
        self.remove_all_tabs_for_server(server_id);
        self.clear_server_drafts(server_id);
        self.remote_infos.remove(server_id);
        self.slots.remove(server_id);

        let mut effects = RuntimeEffects::default();
        self.close_popouts_for_server(server_id, &mut effects);
        effects.evict_caches.push(server_id.clone());
        effects.ws.push(WebSocketEffect::Disconnect {
            server_id: server_id.clone(),
        });
        effects.shell.push(ShellSignal::ServersChanged);
        effects.shell.push(ShellSignal::TabsChanged);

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
        self.collapse_to_primary_tab(server_id);
        self.clear_server_drafts(server_id);
        if let Some(slot) = self.slots.get_mut(server_id) {
            slot.reset_live_state(true);
        }

        let mut effects = RuntimeEffects::default();
        self.close_popouts_for_server(server_id, &mut effects);
        self.force_evict_server(server_id, &mut effects);
        effects.ws.push(WebSocketEffect::Disconnect {
            server_id: server_id.clone(),
        });
        effects.shell.push(ShellSignal::TabsChanged);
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
        let server_ids: Vec<ServerId> = self
            .servers
            .iter()
            .map(|s| ServerId(s.id.clone()))
            .collect();
        for sid in server_ids {
            self.collapse_to_primary_tab(&sid);
            self.close_popouts_for_server(&sid, &mut effects);
            self.force_evict_server(&sid, &mut effects);
        }
        self.composer_drafts.clear();
        for slot in self.slots.values_mut() {
            slot.reset_live_state(true);
        }
        effects.shell.push(ShellSignal::TabsChanged);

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
        let prev_active_id = self.active_server_id();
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
        if let Some(prev_id) = prev_active_id {
            self.maybe_evict_inactive(&prev_id, &mut effects);
        }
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
                    let restore_nav = self.take_restore_nav(server_id, None);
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
        let is_visible = self.is_server_visible(server_id);
        let debounce = self.config.unread_sync_debounce;
        let mut effects = RuntimeEffects::default();
        let (posted_info, bg_notif) = {
            let slot = self.slots.get_mut(server_id)?;
            if slot.ws_generation != generation {
                return None;
            }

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
                let posted_info = match &event {
                    WebSocketEvent::Posted(posted) => slot
                        .session
                        .as_ref()
                        .map(|s| (s.user.id.clone(), slot.crt_enabled, posted.clone())),
                    _ => None,
                };
                (posted_info, None)
            } else {
                let bg_notif = match &event {
                    WebSocketEvent::StatusChange { user_id, status } => {
                        if let Some(session) = slot.session.as_ref()
                            && session.user.id == *user_id
                        {
                            slot.own_status = Some(status.clone());
                        }
                        None
                    }
                    WebSocketEvent::Posted(posted) => {
                        slot.session.clone().map(|session| BackgroundNotification {
                            server_id: server_id.clone(),
                            session,
                            own_status: slot.own_status.clone(),
                            crt_enabled: slot.crt_enabled,
                            posted: posted.clone(),
                        })
                    }
                    _ => None,
                };
                (None, bg_notif)
            }
        };

        if is_active {
            if let Some((own_id, crt_enabled, posted)) = posted_info
                && self.apply_posted_to_non_active_tabs(
                    server_id,
                    &own_id,
                    &posted,
                    crt_enabled,
                    true,
                )
            {
                effects.shell.push(ShellSignal::TabsChanged);
            }
            effects.visible_ws_events.push(VisibleWsEvent {
                server_id: server_id.clone(),
                event,
            });
        } else {
            if let Some(notif) = bg_notif {
                if self.apply_posted_to_non_active_tabs(
                    server_id,
                    &notif.session.user.id,
                    &notif.posted,
                    notif.crt_enabled,
                    false,
                ) {
                    effects.shell.push(ShellSignal::TabsChanged);
                }
                effects.notifications.push(notif);
            }
            if is_visible {
                effects.visible_ws_events.push(VisibleWsEvent {
                    server_id: server_id.clone(),
                    event,
                });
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
        self.collapse_to_primary_tab(server_id);
        self.clear_server_drafts(server_id);
        if let Some(slot) = self.slots.get_mut(server_id) {
            slot.mark_expired();
        }
        self.close_popouts_for_server(server_id, effects);
        self.force_evict_server(server_id, effects);
        effects.ws.push(WebSocketEffect::Disconnect {
            server_id: server_id.clone(),
        });
        effects.shell.push(ShellSignal::ServerSessionExpired {
            server_id: server_id.clone(),
        });
        effects.shell.push(ShellSignal::TabsChanged);
    }

    fn maybe_evict_inactive(&self, server_id: &ServerId, effects: &mut RuntimeEffects) {
        if !self.is_server_visible(server_id) && !effects.evict_caches.contains(server_id) {
            effects.evict_caches.push(server_id.clone());
        }
    }

    fn force_evict_server(&mut self, server_id: &ServerId, effects: &mut RuntimeEffects) {
        if let Some(slot) = self.slots.get_mut(server_id) {
            slot.popout_visibility_refs = 0;
        }
        if !effects.evict_caches.contains(server_id) {
            effects.evict_caches.push(server_id.clone());
        }
    }

    fn ensure_primary_tab(&mut self, server_id: &ServerId) -> ViewId {
        if let Some(order) = self.tab_order.get(server_id)
            && !order.is_empty()
        {
            let has_primary = order
                .iter()
                .any(|id| self.views.get(id).is_some_and(|t| t.is_primary));
            if !has_primary
                && let Some(first_id) = order.first().cloned()
                && let Some(tab) = self.views.get_mut(&first_id)
            {
                tab.is_primary = true;
            }
            if let Some(active) = self.active_tabs.get(server_id)
                && order.contains(active)
            {
                return active.clone();
            }
            let first = order[0].clone();
            self.active_tabs.insert(server_id.clone(), first.clone());
            return first;
        }
        let primary = TabState::new_primary(server_id.clone());
        let id = primary.id.clone();
        self.views.insert(id.clone(), primary);
        self.tab_order.insert(server_id.clone(), vec![id.clone()]);
        self.active_tabs.insert(server_id.clone(), id.clone());
        id
    }

    fn collapse_to_primary_tab(&mut self, server_id: &ServerId) {
        let Some(order) = self.tab_order.get(server_id).cloned() else {
            self.ensure_primary_tab(server_id);
            return;
        };
        let keep_id = order
            .iter()
            .find(|id| self.views.get(*id).is_some_and(|t| t.is_primary))
            .or_else(|| order.first())
            .cloned();
        for id in order {
            if Some(&id) != keep_id.as_ref() {
                self.views.remove(&id);
            }
        }
        if let Some(id) = keep_id {
            if let Some(tab) = self.views.get_mut(&id) {
                tab.reset_for_session_teardown();
            }
            self.tab_order.insert(server_id.clone(), vec![id.clone()]);
            self.active_tabs.insert(server_id.clone(), id);
        } else {
            self.ensure_primary_tab(server_id);
        }
    }

    fn remove_all_tabs_for_server(&mut self, server_id: &ServerId) {
        if let Some(order) = self.tab_order.remove(server_id) {
            for id in order {
                self.views.remove(&id);
            }
        }
        self.active_tabs.remove(server_id);
    }

    fn clear_server_drafts(&mut self, server_id: &ServerId) {
        self.composer_drafts.retain(|(sid, _), _| sid != server_id);
    }

    fn apply_posted_to_non_active_tabs(
        &mut self,
        server_id: &ServerId,
        own_user_id: &str,
        posted: &PostedEvent,
        crt_enabled: bool,
        server_is_active: bool,
    ) -> bool {
        if posted.post.user_id == own_user_id {
            return false;
        }
        let is_root = posted.post.root_id.is_empty();
        if crt_enabled && !is_root {
            return false;
        }
        let Some(order) = self.tab_order.get(server_id) else {
            return false;
        };
        let active_tab_id = self.active_tabs.get(server_id);
        let is_mention = posted.mentions.iter().any(|id| id == own_user_id);
        let mut changed = false;
        for view_id in order {
            if server_is_active && active_tab_id == Some(view_id) {
                continue;
            }
            if let Some(tab) = self.views.get_mut(view_id)
                && tab.channel_id.as_deref() == Some(posted.post.channel_id.as_str())
            {
                tab.has_unreads = true;
                if is_mention {
                    tab.mentions = tab.mentions.saturating_add(1);
                }
                changed = true;
            }
        }
        changed
    }

    fn take_restore_nav(
        &mut self,
        server_id: &ServerId,
        override_nav: Option<ServerNavigationState>,
    ) -> Option<ServerNavigationState> {
        let server_drafts = self.server_drafts(server_id);
        if let Some(mut nav) = override_nav {
            if let Some(active_id) = self.active_tabs.get(server_id).cloned()
                && let Some(tab) = self.views.get_mut(&active_id)
            {
                if nav.active_team_id.is_some() {
                    tab.team_id = nav.active_team_id.clone();
                }
                if nav.selected_channel_id.is_some() {
                    tab.channel_id = nav.selected_channel_id.clone();
                }
                tab.active_thread_root_id = nav.active_thread_root_id.clone();
            }
            for (k, v) in server_drafts {
                nav.composer_drafts.entry(k).or_insert(v);
            }
            return Some(nav);
        }

        let saved = self.navigation_states.remove(server_id);
        let tab = self
            .active_tabs
            .get(server_id)
            .and_then(|id| self.views.get(id));

        if saved.is_none() && tab.is_none() && server_drafts.is_empty() {
            return None;
        }

        let mut merged_drafts = server_drafts;
        if let Some(ref s) = saved {
            for (k, v) in &s.composer_drafts {
                merged_drafts.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        Some(ServerNavigationState {
            active_team_id: tab
                .and_then(|t| t.team_id.clone())
                .or_else(|| saved.as_ref().and_then(|s| s.active_team_id.clone())),
            selected_channel_id: tab
                .and_then(|t| t.channel_id.clone())
                .or_else(|| saved.as_ref().and_then(|s| s.selected_channel_id.clone())),
            active_thread_root_id: tab
                .and_then(|t| t.active_thread_root_id.clone())
                .or_else(|| saved.as_ref().and_then(|s| s.active_thread_root_id.clone())),
            composer_drafts: merged_drafts,
        })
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
        for (key, draft) in &ctx.navigation.composer_drafts {
            self.composer_drafts
                .insert((active_id.clone(), key.clone()), draft.clone());
        }
        if let Some(tab_id) = self.active_tabs.get(&active_id).cloned()
            && let Some(tab) = self.views.get_mut(&tab_id)
        {
            if ctx.navigation.active_team_id.is_some() {
                tab.team_id = ctx.navigation.active_team_id.clone();
            }
            if ctx.navigation.selected_channel_id.is_some() {
                tab.channel_id = ctx.navigation.selected_channel_id.clone();
            }
            tab.active_thread_root_id = ctx.navigation.active_thread_root_id.clone();
        }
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

        let restore_nav = self.take_restore_nav(&target_id, override_nav);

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
            save_config(
                path,
                &self.servers,
                self.last_active_server,
                self.view_limit(),
            )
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
    dst.visible_ws_events.extend(src.visible_ws_events);
    for id in src.evict_caches {
        if !dst.evict_caches.contains(&id) {
            dst.evict_caches.push(id);
        }
    }
    dst.popouts.extend(src.popouts);
    dst.shell.extend(src.shell);
    dst.warnings.extend(src.warnings);
}
