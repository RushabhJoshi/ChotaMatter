use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::LoginApp;
use crate::icons::icon;
use crate::session_store::{self, StoredSession};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, TITLE_BAR_HEIGHT, label::Label};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

pub const CONFIG_VERSION: u32 = 4;

pub trait CredentialStore {
    fn load_legacy_session(&self) -> Result<Option<StoredSession>, String>;
    fn clear_legacy_session(&self) -> Result<(), String>;
    fn save_server_session(
        &self,
        server_id: &str,
        server_url: &str,
        token: &str,
    ) -> Result<(), String>;
    fn load_server_session(&self, server_id: &str) -> Result<Option<StoredSession>, String>;
    fn clear_server_session(&self, server_id: &str) -> Result<(), String>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringCredentialStore;

impl CredentialStore for KeyringCredentialStore {
    fn load_legacy_session(&self) -> Result<Option<StoredSession>, String> {
        session_store::load_session()
    }

    fn clear_legacy_session(&self) -> Result<(), String> {
        session_store::clear_session()
    }

    fn save_server_session(
        &self,
        server_id: &str,
        server_url: &str,
        token: &str,
    ) -> Result<(), String> {
        session_store::save_server_session(server_id, server_url, token)
    }

    fn load_server_session(&self, server_id: &str) -> Result<Option<StoredSession>, String> {
        session_store::load_server_session(server_id)
    }

    fn clear_server_session(&self, server_id: &str) -> Result<(), String> {
        session_store::clear_server_session(server_id)
    }
}

#[cfg(test)]
#[derive(Debug, Default)]
pub struct InMemoryCredentialStore {
    legacy: Mutex<Option<StoredSession>>,
    per_server: Mutex<HashMap<String, StoredSession>>,
}

#[cfg(test)]
impl InMemoryCredentialStore {
    pub fn set_legacy_session(&self, server_url: &str, token: &str) {
        let session = StoredSession::normalized(server_url, token).expect("valid legacy session");
        *self.legacy.lock().expect("lock legacy") = Some(session);
    }
}

#[cfg(test)]
impl CredentialStore for InMemoryCredentialStore {
    fn load_legacy_session(&self) -> Result<Option<StoredSession>, String> {
        Ok(self.legacy.lock().expect("lock legacy").clone())
    }

    fn clear_legacy_session(&self) -> Result<(), String> {
        *self.legacy.lock().expect("lock legacy") = None;
        Ok(())
    }

    fn save_server_session(
        &self,
        server_id: &str,
        server_url: &str,
        token: &str,
    ) -> Result<(), String> {
        let session = StoredSession::normalized(server_url, token)?;
        self.per_server
            .lock()
            .expect("lock per_server")
            .insert(session_store::server_keyring_account(server_id), session);
        Ok(())
    }

    fn load_server_session(&self, server_id: &str) -> Result<Option<StoredSession>, String> {
        Ok(self
            .per_server
            .lock()
            .expect("lock per_server")
            .get(&session_store::server_keyring_account(server_id))
            .cloned())
    }

    fn clear_server_session(&self, server_id: &str) -> Result<(), String> {
        self.per_server
            .lock()
            .expect("lock per_server")
            .remove(&session_store::server_keyring_account(server_id));
        Ok(())
    }
}

static SERVER_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

fn generate_server_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = SERVER_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("srv-{nanos:x}-{seq}")
}

pub fn normalize_server_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

pub fn derive_server_name_from_url(url: &str) -> String {
    let normalized = normalize_server_url(url);
    let without_scheme = normalized
        .strip_prefix("https://")
        .or_else(|| normalized.strip_prefix("http://"))
        .unwrap_or(&normalized);
    let host_port = without_scheme.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    let first_label = host.split('.').next().unwrap_or("").trim();
    if first_label.is_empty() {
        "Primary server".to_string()
    } else {
        first_label.to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerConfigEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub order: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    pub version: u32,
    #[serde(default)]
    pub servers: Vec<ServerConfigEntry>,
    #[serde(default)]
    pub last_active_server: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalServerShortcut {
    ToggleSwitcher,
    SwitchToNumber(usize),
}

pub fn parse_shortcut_digit(key: &str) -> Option<usize> {
    match key {
        "1" | "!" => Some(1),
        "2" | "@" => Some(2),
        "3" | "#" => Some(3),
        "4" | "$" => Some(4),
        "5" | "%" => Some(5),
        "6" | "^" => Some(6),
        "7" | "&" => Some(7),
        "8" | "*" => Some(8),
        "9" | "(" => Some(9),
        _ => None,
    }
}

pub fn parse_global_server_shortcut(
    key: &str,
    control: bool,
    shift: bool,
    alt: bool,
    platform: bool,
    is_macos: bool,
) -> Option<GlobalServerShortcut> {
    let modifiers_match = if is_macos {
        platform && control && !alt && !shift
    } else {
        control && shift && !alt && !platform
    };
    if !modifiers_match {
        return None;
    }
    if key.eq_ignore_ascii_case("s") {
        return Some(GlobalServerShortcut::ToggleSwitcher);
    }
    parse_shortcut_digit(key).map(GlobalServerShortcut::SwitchToNumber)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerSwitcherKeyAction {
    Ignored,
    Handled,
    SwitchToServer(String),
}

#[derive(Debug, Clone, Default)]
pub struct ServerSwitcherState {
    pub is_open: bool,
    pub selected_index: Option<usize>,
}

impl ServerSwitcherState {
    #[cfg(test)]
    pub fn toggle(&mut self) {
        if self.is_open {
            self.close();
        } else {
            self.is_open = true;
        }
    }

    pub fn toggle_with_active(&mut self, active_index: Option<usize>, server_count: usize) {
        if self.is_open {
            self.close();
        } else {
            self.is_open = true;
            self.selected_index = if server_count == 0 {
                None
            } else {
                Some(active_index.unwrap_or(0).min(server_count - 1))
            };
        }
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.selected_index = None;
    }

    pub fn handle_key_down(
        &mut self,
        key: &str,
        has_modifiers: bool,
        registry: &ServerRegistry,
    ) -> ServerSwitcherKeyAction {
        if !self.is_open {
            return ServerSwitcherKeyAction::Ignored;
        }
        if key == "escape" {
            self.close();
            return ServerSwitcherKeyAction::Handled;
        }
        if has_modifiers {
            return ServerSwitcherKeyAction::Ignored;
        }
        let count = registry.server_count();
        match key {
            "down" => {
                if count > 0 {
                    let next = match self.selected_index {
                        Some(idx) => (idx + 1).min(count - 1),
                        None => 0,
                    };
                    self.selected_index = Some(next);
                }
                ServerSwitcherKeyAction::Handled
            }
            "up" => {
                if count > 0 {
                    let next = match self.selected_index {
                        Some(idx) => idx.saturating_sub(1),
                        None => count - 1,
                    };
                    self.selected_index = Some(next);
                }
                ServerSwitcherKeyAction::Handled
            }
            "enter" => {
                let target = self
                    .selected_index
                    .and_then(|idx| registry.server_id_at_index(idx.min(count.saturating_sub(1))))
                    .map(str::to_string);
                self.close();
                match target {
                    Some(id) => ServerSwitcherKeyAction::SwitchToServer(id),
                    None => ServerSwitcherKeyAction::Handled,
                }
            }
            other => {
                if let Some(num) = parse_shortcut_digit(other)
                    && matches!(other, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
                {
                    if let Some(id) = registry.server_id_at_shortcut_number(num) {
                        let id = id.to_string();
                        self.close();
                        return ServerSwitcherKeyAction::SwitchToServer(id);
                    }
                    return ServerSwitcherKeyAction::Handled;
                }
                ServerSwitcherKeyAction::Ignored
            }
        }
    }

    pub fn active_label<'a>(&self, registry: &'a ServerRegistry) -> &'a str {
        registry
            .active_server()
            .map(|s| {
                if s.name.is_empty() {
                    s.url.as_str()
                } else {
                    s.name.as_str()
                }
            })
            .unwrap_or("No servers configured")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ServerRowBadge {
    #[default]
    None,
    UnreadDot,
    Mentions(String),
    SessionExpired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerConnectionStatus {
    #[default]
    Disconnected,
    Connected,
    SessionExpired,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerRuntimeState {
    pub status: ServerConnectionStatus,
    pub has_unreads: bool,
    pub mentions: i64,
}

impl ServerRuntimeState {
    pub fn row_badge(&self) -> ServerRowBadge {
        badge_from_parts(
            self.status == ServerConnectionStatus::SessionExpired,
            self.mentions,
            self.has_unreads,
        )
    }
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
pub struct ServerSwitcherAggregateBadges {
    pub active_badge: ServerRowBadge,
    pub other_has_session_expired: bool,
    pub other_mentions: i64,
    pub other_has_unreads: bool,
}

impl ServerSwitcherAggregateBadges {
    pub fn other_badge(&self) -> ServerRowBadge {
        badge_from_parts(
            self.other_has_session_expired,
            self.other_mentions,
            self.other_has_unreads,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSwitcherRow {
    pub id: String,
    pub name: String,
    pub url: String,
    pub is_active: bool,
    pub badge: ServerRowBadge,
    pub shortcut_number: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct ServerNavigationState {
    pub active_team_id: Option<String>,
    pub selected_channel_id: Option<String>,
    pub active_thread_root_id: Option<String>,
    pub composer_drafts: HashMap<String, crate::composer::ComposerDraft>,
}

#[derive(Debug, Clone, Default)]
pub struct UnreadSyncDebouncer {
    generations: HashMap<String, u64>,
}

impl UnreadSyncDebouncer {
    pub fn request_sync(&mut self, server_id: &str) -> u64 {
        let next = self
            .generations
            .get(server_id)
            .copied()
            .unwrap_or(0)
            .wrapping_add(1);
        self.generations.insert(server_id.to_string(), next);
        next
    }

    pub fn should_run(&self, server_id: &str, generation: u64) -> bool {
        self.generations.get(server_id).copied() == Some(generation)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationNavigationPlan {
    SwitchServer { server_id: String },
    NavigateCurrentServer,
}

pub fn plan_notification_navigation(
    active_server_id: Option<&str>,
    target: &crate::notifications::NotificationClickTarget,
) -> NotificationNavigationPlan {
    let target_id = target.server_id.trim();
    if !target_id.is_empty() && active_server_id != Some(target_id) {
        NotificationNavigationPlan::SwitchServer {
            server_id: target_id.to_string(),
        }
    } else {
        NotificationNavigationPlan::NavigateCurrentServer
    }
}

#[derive(Debug, Clone, Default)]
pub struct ServerRegistry {
    servers: Vec<ServerConfigEntry>,
    last_active_server: usize,
    navigation_states: HashMap<String, ServerNavigationState>,
    runtime_states: HashMap<String, ServerRuntimeState>,
}

impl ServerRegistry {
    pub fn add_server(&mut self, name: impl Into<String>, url: impl Into<String>) -> String {
        let id = generate_server_id();
        let name = name.into().trim().to_string();
        let url = normalize_server_url(&url.into());
        let order = self.servers.len();
        self.servers.push(ServerConfigEntry {
            id: id.clone(),
            name,
            url,
            order,
        });
        id
    }

    pub fn set_last_active_server(&mut self, index: usize) {
        if self.servers.is_empty() {
            self.last_active_server = 0;
        } else {
            self.last_active_server = index.min(self.servers.len() - 1);
        }
    }

    #[cfg(test)]
    pub fn servers(&self) -> &[ServerConfigEntry] {
        &self.servers
    }

    #[cfg(test)]
    pub fn last_active_server(&self) -> usize {
        self.last_active_server
    }

    pub fn active_server(&self) -> Option<&ServerConfigEntry> {
        self.servers.get(self.last_active_server)
    }

    pub fn server_count(&self) -> usize {
        self.servers.len()
    }

    pub fn server_by_id(&self, server_id: &str) -> Option<&ServerConfigEntry> {
        self.servers.iter().find(|s| s.id == server_id)
    }

    pub fn other_servers(&self) -> Vec<ServerConfigEntry> {
        self.servers
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != self.last_active_server)
            .map(|(_, s)| s.clone())
            .collect()
    }

    pub fn switch_server(&mut self, server_id: &str, config_path: &Path) -> Result<bool, String> {
        let Some(target_idx) = self.servers.iter().position(|s| s.id == server_id) else {
            return Err(format!("Unknown server id: {server_id}"));
        };
        if self.last_active_server == target_idx {
            return Ok(false);
        }
        self.last_active_server = target_idx;
        self.save_to_path(config_path)?;
        Ok(true)
    }

    pub fn reorder_server(
        &mut self,
        from_index: usize,
        to_index: usize,
        config_path: &Path,
    ) -> Result<bool, String> {
        if from_index >= self.servers.len() {
            return Err(format!(
                "Server index {from_index} out of bounds (len {})",
                self.servers.len()
            ));
        }
        let clamped_to = to_index.min(self.servers.len() - 1);
        if from_index == clamped_to {
            return Ok(false);
        }

        let active_id = self
            .servers
            .get(self.last_active_server)
            .map(|s| s.id.clone());

        let moved = self.servers.remove(from_index);
        self.servers.insert(clamped_to, moved);

        for (idx, srv) in self.servers.iter_mut().enumerate() {
            srv.order = idx;
        }

        if let Some(active_id) = active_id
            && let Some(new_active_idx) = self.servers.iter().position(|s| s.id == active_id)
        {
            self.last_active_server = new_active_idx;
        }

        self.save_to_path(config_path)?;
        Ok(true)
    }

    pub fn move_server(
        &mut self,
        dragged_id: &str,
        target_id: &str,
        config_path: &Path,
    ) -> Result<bool, String> {
        let Some(from_idx) = self.servers.iter().position(|s| s.id == dragged_id) else {
            return Err(format!("Unknown dragged server id: {dragged_id}"));
        };
        let Some(to_idx) = self.servers.iter().position(|s| s.id == target_id) else {
            return Err(format!("Unknown target server id: {target_id}"));
        };
        self.reorder_server(from_idx, to_idx, config_path)
    }

    pub fn server_id_at_shortcut_number(&self, number: usize) -> Option<&str> {
        if !(1..=9).contains(&number) {
            return None;
        }
        self.servers.get(number - 1).map(|s| s.id.as_str())
    }

    pub fn server_count(&self) -> usize {
        self.servers.len()
    }

    pub fn active_server_index(&self) -> Option<usize> {
        (!self.servers.is_empty()).then_some(self.last_active_server.min(self.servers.len() - 1))
    }

    pub fn server_id_at_index(&self, index: usize) -> Option<&str> {
        self.servers.get(index).map(|s| s.id.as_str())
    }

    pub fn switcher_rows(&self) -> Vec<ServerSwitcherRow> {
        self.servers
            .iter()
            .enumerate()
            .map(|(idx, s)| {
                let badge = self
                    .runtime_states
                    .get(&s.id)
                    .map(ServerRuntimeState::row_badge)
                    .unwrap_or_default();
                ServerSwitcherRow {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    url: s.url.clone(),
                    is_active: idx == self.last_active_server,
                    badge,
                    shortcut_number: (idx < 9).then_some(idx + 1),
                }
            })
            .collect()
    }

    pub fn set_server_unreads(&mut self, server_id: &str, has_unreads: bool, mentions: i64) {
        let state = self
            .runtime_states
            .entry(server_id.to_string())
            .or_default();
        state.has_unreads = has_unreads;
        state.mentions = mentions.max(0);
    }

    pub fn set_server_connected(&mut self, server_id: &str) {
        let state = self
            .runtime_states
            .entry(server_id.to_string())
            .or_default();
        state.status = ServerConnectionStatus::Connected;
    }

    pub fn mark_server_session_expired(&mut self, server_id: &str) {
        let state = self
            .runtime_states
            .entry(server_id.to_string())
            .or_default();
        state.status = ServerConnectionStatus::SessionExpired;
        state.has_unreads = false;
        state.mentions = 0;
    }

    pub fn runtime_state(&self, server_id: &str) -> Option<&ServerRuntimeState> {
        self.runtime_states.get(server_id)
    }

    pub fn handle_background_auth_error(
        &mut self,
        server_id: &str,
        error: &crate::mattermost::RestoreSessionError,
        cred_store: &dyn CredentialStore,
    ) -> bool {
        if self
            .active_server()
            .is_some_and(|active| active.id == server_id)
        {
            return false;
        }
        if matches!(
            error,
            crate::mattermost::RestoreSessionError::Unauthorized(_)
        ) {
            let _ = cred_store.clear_server_session(server_id);
            self.mark_server_session_expired(server_id);
            true
        } else {
            false
        }
    }

    pub fn switcher_aggregate_badges(&self) -> ServerSwitcherAggregateBadges {
        let mut agg = ServerSwitcherAggregateBadges::default();
        for (idx, srv) in self.servers.iter().enumerate() {
            let state = self.runtime_states.get(&srv.id);
            if idx == self.last_active_server {
                agg.active_badge = state.map(ServerRuntimeState::row_badge).unwrap_or_default();
            } else if let Some(st) = state {
                if st.status == ServerConnectionStatus::SessionExpired {
                    agg.other_has_session_expired = true;
                } else {
                    if st.has_unreads {
                        agg.other_has_unreads = true;
                    }
                    agg.other_mentions = agg.other_mentions.saturating_add(st.mentions.max(0));
                }
            }
        }
        agg
    }

    pub fn save_navigation_state(&mut self, server_id: &str, state: ServerNavigationState) {
        self.navigation_states.insert(server_id.to_string(), state);
    }

    pub fn take_navigation_state(&mut self, server_id: &str) -> Option<ServerNavigationState> {
        self.navigation_states.remove(server_id)
    }

    pub fn clear_navigation_state(&mut self, server_id: &str) {
        self.navigation_states.remove(server_id);
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("Failed to create config directory: {err}"))?;
        }
        let config = AppConfig {
            version: CONFIG_VERSION,
            servers: self.servers.clone(),
            last_active_server: self.last_active_server,
        };
        let payload = serde_json::to_string_pretty(&config)
            .map_err(|err| format!("Failed to serialize config.json: {err}"))?;
        std::fs::write(path, payload)
            .map_err(|err| format!("Failed to write {}: {err}", path.display()))
    }

    pub fn load_from_path(path: &Path) -> Result<Option<Self>, String> {
        if !path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(path)
            .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
        let mut parsed: AppConfig = serde_json::from_str(&raw)
            .map_err(|err| format!("Failed to parse {}: {err}", path.display()))?;
        parsed.servers.sort_by_key(|s| s.order);
        for (idx, srv) in parsed.servers.iter_mut().enumerate() {
            srv.order = idx;
            srv.url = normalize_server_url(&srv.url);
        }
        let last_active_server = if parsed.servers.is_empty() {
            0
        } else {
            parsed.last_active_server.min(parsed.servers.len() - 1)
        };
        Ok(Some(Self {
            servers: parsed.servers,
            last_active_server,
            navigation_states: HashMap::new(),
            runtime_states: HashMap::new(),
        }))
    }

    pub fn load_or_migrate(path: &Path, cred_store: &dyn CredentialStore) -> Result<Self, String> {
        if let Some(existing) = Self::load_from_path(path)?
            && !existing.servers.is_empty()
        {
            return Ok(existing);
        }

        let mut registry = Self::default();
        if let Some(legacy) = cred_store.load_legacy_session()? {
            let name = derive_server_name_from_url(&legacy.server_url);
            let id = registry.add_server(name, &legacy.server_url);
            registry.set_last_active_server(0);
            cred_store.save_server_session(&id, &legacy.server_url, &legacy.token)?;
            cred_store.clear_legacy_session()?;
            registry.save_to_path(path)?;
        }
        Ok(registry)
    }
}

pub fn default_config_path() -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| "HOME environment variable is not set".to_string())?;
        return Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("ChotaMatter")
            .join("config.json"));
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")
            .ok_or_else(|| "APPDATA environment variable is not set".to_string())?;
        return Ok(PathBuf::from(appdata)
            .join("ChotaMatter")
            .join("config.json"));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("ChotaMatter").join("config.json"));
        }
        let home = std::env::var_os("HOME")
            .ok_or_else(|| "HOME environment variable is not set".to_string())?;
        Ok(PathBuf::from(home)
            .join(".config")
            .join("ChotaMatter")
            .join("config.json"))
    }
}

fn render_badge_pill(
    badge: &ServerRowBadge,
    primary: gpui_kit::Hsla,
    danger: gpui_kit::Hsla,
    fg_on_accent: gpui_kit::Hsla,
) -> Option<gpui_kit::AnyElement> {
    match badge {
        ServerRowBadge::None => None,
        ServerRowBadge::UnreadDot => Some(
            div()
                .w(px(7.))
                .h(px(7.))
                .rounded_full()
                .bg(primary)
                .into_any_element(),
        ),
        ServerRowBadge::Mentions(count) => Some(
            div()
                .px_1p5()
                .py(px(1.))
                .rounded_full()
                .bg(danger)
                .child(
                    Label::new(count.clone())
                        .text_xs()
                        .font_semibold()
                        .text_color(fg_on_accent),
                )
                .into_any_element(),
        ),
        ServerRowBadge::SessionExpired => Some(
            div()
                .px_1p5()
                .py(px(1.))
                .rounded_full()
                .bg(danger)
                .child(
                    Label::new("Session Expired")
                        .text_xs()
                        .font_semibold()
                        .text_color(fg_on_accent),
                )
                .into_any_element(),
        ),
    }
}

pub(crate) fn render_server_switcher_button(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let label = app
        .server_switcher
        .active_label(&app.server_registry)
        .to_string();
    let agg = app.server_registry.switcher_aggregate_badges();
    let is_open = app.server_switcher.is_open;
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let hover_bg = cx.theme().secondary_hover;
    let active_bg = cx.theme().secondary;
    let primary = cx.theme().primary;
    let danger = cx.theme().danger;
    let fg_on_accent = cx.theme().primary_foreground;

    let active_indicator = render_badge_pill(&agg.active_badge, primary, danger, fg_on_accent);
    let other_indicator = render_badge_pill(&agg.other_badge(), primary, danger, fg_on_accent);

    div()
        .id("server-switcher-button")
        .h_flex()
        .items_center()
        .gap_1p5()
        .px_2()
        .py_1()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .when(is_open, |s| s.bg(active_bg))
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.server_switcher.toggle_with_active(
                this.server_registry.active_server_index(),
                this.server_registry.server_count(),
            );
            cx.notify();
        }))
        .child(icon(AssetIconName::Globe, 13., muted, cx))
        .child(Label::new(label).text_xs().font_medium().text_color(fg))
        .children(active_indicator)
        .when_some(other_indicator, |this, indicator| {
            this.child(
                div()
                    .h_flex()
                    .items_center()
                    .pl_1()
                    .border_l_1()
                    .border_color(cx.theme().border)
                    .child(indicator),
            )
        })
        .child(icon(AssetIconName::ChevronDown, 12., muted, cx))
}

#[derive(Clone)]
struct DraggedServerRow {
    server_id: String,
    label: String,
}

struct DraggedServerPreview {
    label: String,
}

impl Render for DraggedServerPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2p5()
            .py_1p5()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().primary)
            .bg(cx.theme().background)
            .shadow_md()
            .child(
                Label::new(self.label.clone())
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().foreground),
            )
    }
}

pub(crate) fn render_server_switcher_dropdown(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let rows = app.server_registry.switcher_rows();
    let selected_index = app.server_switcher.selected_index;
    let bg = cx.theme().background;
    let border = cx.theme().border;
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let primary = cx.theme().primary;
    let danger = cx.theme().danger;
    let fg_on_accent = cx.theme().primary_foreground;
    let hover_bg = cx.theme().secondary_hover;
    let active_row_bg = cx.theme().secondary;
    let shortcut_hint = if cfg!(target_os = "macos") {
        "⌘⌃1–9"
    } else {
        "Ctrl+Shift+1–9"
    };

    div()
        .id("server-switcher-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.server_switcher.close();
                cx.notify();
            }),
        )
        .child(
            div().flex().pt(TITLE_BAR_HEIGHT + px(4.)).pl_3().child(
                div()
                    .id("server-switcher-menu")
                    .v_flex()
                    .w(px(280.))
                    .p_1p5()
                    .gap_1()
                    .rounded(cx.theme().radius_lg)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .px_2()
                            .py_1()
                            .child(
                                Label::new("Servers")
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted),
                            )
                            .child(Label::new(shortcut_hint).text_xs().text_color(muted)),
                    )
                    .when(rows.is_empty(), |this| {
                        this.child(
                            div().px_2().py_2().child(
                                Label::new("No servers configured")
                                    .text_xs()
                                    .text_color(muted),
                            ),
                        )
                    })
                    .children(rows.into_iter().enumerate().map(|(idx, row)| {
                        let server_id = row.id.clone();
                        let drag_server_id = row.id.clone();
                        let drag_over_server_id = row.id.clone();
                        let drop_target_id = row.id.clone();
                        let display_name = if row.name.is_empty() {
                            row.url.clone()
                        } else {
                            row.name.clone()
                        };
                        let drag_label = display_name.clone();
                        let is_active = row.is_active;
                        let badge_el = render_badge_pill(&row.badge, primary, danger, fg_on_accent);
                        let is_selected = selected_index == Some(idx);
                        div()
                            .id(SharedString::from(format!("server-row-{}", row.id)))
                            .h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(gpui_kit::transparent_black())
                            .cursor_pointer()
                            .when(is_active, |s| s.bg(active_row_bg))
                            .when(is_selected, |s| s.bg(hover_bg).border_color(primary))
                            .hover(move |s| s.bg(hover_bg))
                            .on_drag(
                                DraggedServerRow {
                                    server_id: drag_server_id,
                                    label: drag_label,
                                },
                                |dragged, _, _, cx| {
                                    let label = dragged.label.clone();
                                    cx.new(|_| DraggedServerPreview { label })
                                },
                            )
                            .drag_over::<DraggedServerRow>(move |style, dragged, _, _cx| {
                                if dragged.server_id == drag_over_server_id {
                                    style
                                } else {
                                    style.border_t_2().border_color(primary)
                                }
                            })
                            .on_drop(cx.listener(
                                move |this, dragged: &DraggedServerRow, _window, cx| {
                                    this.reorder_server_by_id(
                                        &dragged.server_id,
                                        &drop_target_id,
                                        cx,
                                    );
                                },
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.server_switcher.close();
                                this.switch_to_server(server_id.clone(), window, cx);
                            }))
                            .child(if is_active {
                                icon(AssetIconName::Check, 14., primary, cx)
                            } else {
                                icon(AssetIconName::Globe, 14., muted, cx)
                            })
                            .child(
                                div()
                                    .v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Label::new(display_name)
                                            .text_sm()
                                            .font_medium()
                                            .text_color(fg),
                                    )
                                    .child(Label::new(row.url).text_xs().text_color(muted)),
                            )
                            .children(badge_el)
                            .when_some(row.shortcut_number, |this, num| {
                                this.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(cx.theme().radius)
                                        .bg(active_row_bg)
                                        .child(
                                            Label::new(format!("{num}"))
                                                .text_xs()
                                                .text_color(muted),
                                        ),
                                )
                            })
                    })),
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        std::env::temp_dir().join(format!("chotamatter_test_{name}_{nanos}.json"))
    }

    #[test]
    fn config_json_persists_ordered_servers_and_last_active_server_without_secrets() {
        let path = temp_config_path("slice1");
        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Primary", "https://mm1.example.com/");
        let id2 = registry.add_server("Secondary", "https://mm2.example.com");
        registry.set_last_active_server(1);

        registry.save_to_path(&path).expect("save config.json");

        let raw = std::fs::read_to_string(&path).expect("read config.json");
        assert!(!raw.contains("token"));
        assert!(!raw.contains("password"));

        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(parsed["version"], CONFIG_VERSION);
        assert_eq!(parsed["last_active_server"], 1);
        assert_eq!(parsed["servers"][0]["id"], id1);
        assert_eq!(parsed["servers"][0]["name"], "Primary");
        assert_eq!(parsed["servers"][0]["url"], "https://mm1.example.com");
        assert_eq!(parsed["servers"][0]["order"], 0);
        assert_eq!(parsed["servers"][1]["id"], id2);
        assert_eq!(parsed["servers"][1]["order"], 1);

        let loaded = ServerRegistry::load_from_path(&path)
            .expect("load config.json")
            .expect("config exists");
        assert_eq!(loaded.servers(), registry.servers());
        assert_eq!(loaded.last_active_server(), 1);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn per_server_credentials_are_isolated_by_server_id() {
        let store = InMemoryCredentialStore::default();
        store
            .save_server_session("srv-1", "https://mm1.example.com/", "tok-1")
            .expect("save srv-1");
        store
            .save_server_session("srv-2", "https://mm2.example.com", "tok-2")
            .expect("save srv-2");

        let s1 = store
            .load_server_session("srv-1")
            .expect("load srv-1")
            .expect("present");
        assert_eq!(s1.server_url, "https://mm1.example.com");
        assert_eq!(s1.token, "tok-1");

        let s2 = store
            .load_server_session("srv-2")
            .expect("load srv-2")
            .expect("present");
        assert_eq!(s2.server_url, "https://mm2.example.com");
        assert_eq!(s2.token, "tok-2");

        store.clear_server_session("srv-1").expect("clear srv-1");
        assert_eq!(store.load_server_session("srv-1").unwrap(), None);
        assert_eq!(store.load_server_session("srv-2").unwrap(), Some(s2));
    }

    #[test]
    fn startup_migrates_legacy_default_session_into_server_one_and_clears_legacy_key() {
        let path = temp_config_path("slice3_migrate");
        let store = InMemoryCredentialStore::default();
        store.set_legacy_session("https://mm.example.com/", "tok-legacy");

        let registry = ServerRegistry::load_or_migrate(&path, &store).expect("load or migrate");

        assert_eq!(registry.servers().len(), 1);
        let server1 = &registry.servers()[0];
        assert_eq!(server1.url, "https://mm.example.com");
        assert_eq!(server1.name, "mm");
        assert_eq!(server1.order, 0);
        assert_eq!(registry.last_active_server(), 0);
        assert!(path.exists(), "config.json should be written on migration");

        let migrated = store
            .load_server_session(&server1.id)
            .expect("load per-server")
            .expect("migrated token present");
        assert_eq!(migrated.server_url, "https://mm.example.com");
        assert_eq!(migrated.token, "tok-legacy");
        assert_eq!(
            store.load_legacy_session().expect("legacy check"),
            None,
            "legacy default_session should be cleared"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn load_or_migrate_preserves_existing_servers() {
        let path = temp_config_path("slice3_existing");
        let mut initial = ServerRegistry::default();
        let id1 = initial.add_server("Work", "https://work.example.com");
        initial.save_to_path(&path).expect("save initial");

        let store = InMemoryCredentialStore::default();
        store.set_legacy_session("https://legacy.example.com", "tok-legacy");

        let loaded = ServerRegistry::load_or_migrate(&path, &store).expect("load existing");
        assert_eq!(loaded.servers().len(), 1);
        assert_eq!(loaded.servers()[0].id, id1);
        assert_eq!(loaded.servers()[0].name, "Work");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn switching_server_updates_last_active_server_and_switcher_state() {
        let path = temp_config_path("slice4_switch");
        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Alpha", "https://alpha.example.com");
        let id2 = registry.add_server("Beta", "https://beta.example.com");
        registry.save_to_path(&path).expect("save");

        assert_eq!(
            registry.active_server().map(|s| s.id.as_str()),
            Some(id1.as_str())
        );

        let mut switcher = ServerSwitcherState::default();
        assert!(!switcher.is_open);
        assert_eq!(switcher.active_label(&registry), "Alpha");
        switcher.toggle();
        assert!(switcher.is_open);

        assert!(registry.switch_server(&id2, &path).expect("switch"));
        assert!(!registry.switch_server(&id2, &path).expect("no-op switch"));
        assert_eq!(registry.last_active_server(), 1);
        assert_eq!(switcher.active_label(&registry), "Beta");

        let rows = registry.switcher_rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Alpha");
        assert!(!rows[0].is_active);
        assert_eq!(rows[1].name, "Beta");
        assert!(rows[1].is_active);

        switcher.close();
        assert!(!switcher.is_open);

        let reloaded = ServerRegistry::load_from_path(&path)
            .expect("reload")
            .expect("exists");
        assert_eq!(reloaded.last_active_server(), 1);

        let empty = ServerRegistry::default();
        assert_eq!(switcher.active_label(&empty), "No servers configured");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn switching_servers_preserves_navigation_and_composer_drafts_per_server() {
        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Alpha", "https://alpha.example.com");
        let id2 = registry.add_server("Beta", "https://beta.example.com");

        let mut drafts1 = HashMap::new();
        drafts1.insert(
            "channel:c1".to_string(),
            crate::composer::ComposerDraft {
                text: "draft on server 1".to_string(),
                priority: Default::default(),
                attachments: Vec::new(),
                show_formatting: false,
            },
        );
        registry.save_navigation_state(
            &id1,
            ServerNavigationState {
                active_team_id: Some("t1".to_string()),
                selected_channel_id: Some("c1".to_string()),
                active_thread_root_id: Some("p1".to_string()),
                composer_drafts: drafts1,
            },
        );

        let mut drafts2 = HashMap::new();
        drafts2.insert(
            "channel:c2".to_string(),
            crate::composer::ComposerDraft {
                text: "draft on server 2".to_string(),
                priority: Default::default(),
                attachments: Vec::new(),
                show_formatting: true,
            },
        );
        registry.save_navigation_state(
            &id2,
            ServerNavigationState {
                active_team_id: Some("t2".to_string()),
                selected_channel_id: Some("c2".to_string()),
                active_thread_root_id: None,
                composer_drafts: drafts2,
            },
        );

        let nav1 = registry.take_navigation_state(&id1).expect("nav1");
        assert_eq!(nav1.active_team_id.as_deref(), Some("t1"));
        assert_eq!(nav1.selected_channel_id.as_deref(), Some("c1"));
        assert_eq!(nav1.active_thread_root_id.as_deref(), Some("p1"));
        assert_eq!(
            nav1.composer_drafts
                .get("channel:c1")
                .map(|d| d.text.as_str()),
            Some("draft on server 1")
        );

        let nav2 = registry.take_navigation_state(&id2).expect("nav2");
        assert_eq!(nav2.active_team_id.as_deref(), Some("t2"));
        assert_eq!(nav2.selected_channel_id.as_deref(), Some("c2"));
        assert_eq!(nav2.active_thread_root_id, None);
        assert_eq!(
            nav2.composer_drafts
                .get("channel:c2")
                .map(|d| d.text.as_str()),
            Some("draft on server 2")
        );

        registry.save_navigation_state(&id1, nav1);
        registry.clear_navigation_state(&id1);
        assert!(registry.take_navigation_state(&id1).is_none());
    }

    #[test]
    fn badge_priority_and_aggregate_switcher_badges_follow_spec() {
        assert_eq!(format_mention_badge(1), "1");
        assert_eq!(format_mention_badge(99), "99");
        assert_eq!(format_mention_badge(100), "99+");
        assert_eq!(format_mention_badge(250), "99+");

        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Alpha", "https://alpha.example.com");
        let id2 = registry.add_server("Beta", "https://beta.example.com");
        let id3 = registry.add_server("Gamma", "https://gamma.example.com");
        registry.set_last_active_server(0); // Alpha is active

        // Alpha has unread dot, Beta has 105 mentions, Gamma has SessionExpired + stale mentions
        registry.set_server_unreads(&id1, true, 0);
        registry.set_server_unreads(&id2, true, 105);
        registry.set_server_unreads(&id3, true, 4);
        registry.mark_server_session_expired(&id3);

        let rows = registry.switcher_rows();
        assert_eq!(rows[0].badge, ServerRowBadge::UnreadDot);
        assert_eq!(rows[1].badge, ServerRowBadge::Mentions("99+".to_string()));
        assert_eq!(rows[2].badge, ServerRowBadge::SessionExpired);

        // Priority order on a single server: SessionExpired > Mentions > UnreadDot > None
        let agg = registry.switcher_aggregate_badges();
        assert_eq!(agg.active_badge, ServerRowBadge::UnreadDot);
        assert!(agg.other_has_session_expired);
        assert_eq!(agg.other_mentions, 105);
        assert!(agg.other_has_unreads);
        assert_eq!(agg.other_badge(), ServerRowBadge::SessionExpired);

        // When Gamma is connected with 0 unreads, Beta's 105 mentions win over unread dot
        registry.set_server_connected(&id3);
        registry.set_server_unreads(&id3, false, 0);
        let agg2 = registry.switcher_aggregate_badges();
        assert!(!agg2.other_has_session_expired);
        assert_eq!(
            agg2.other_badge(),
            ServerRowBadge::Mentions("99+".to_string())
        );

        // When Beta only has unread dot (0 mentions), other_badge is UnreadDot
        registry.set_server_unreads(&id2, true, 0);
        let agg3 = registry.switcher_aggregate_badges();
        assert_eq!(agg3.other_badge(), ServerRowBadge::UnreadDot);
    }

    #[test]
    fn inactive_unauthorized_clears_only_that_token_and_marks_session_expired() {
        let store = InMemoryCredentialStore::default();
        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Alpha", "https://alpha.example.com");
        let id2 = registry.add_server("Beta", "https://beta.example.com");
        registry.set_last_active_server(0); // Alpha is active
        registry.set_server_connected(&id1);
        registry.set_server_connected(&id2);
        registry.set_server_unreads(&id2, true, 3);

        store
            .save_server_session(&id1, "https://alpha.example.com", "tok-1")
            .unwrap();
        store
            .save_server_session(&id2, "https://beta.example.com", "tok-2")
            .unwrap();

        // Transient network error on inactive Beta must NOT clear token or mark SessionExpired
        let should_stop_ws_transient = registry.handle_background_auth_error(
            &id2,
            &crate::mattermost::RestoreSessionError::Other("timeout".to_string()),
            &store,
        );
        assert!(!should_stop_ws_transient);
        assert!(store.load_server_session(&id2).unwrap().is_some());
        assert_eq!(
            registry.runtime_state(&id2).map(|s| s.status),
            Some(ServerConnectionStatus::Connected)
        );

        // 401 Unauthorized on inactive Beta clears ONLY Beta's token, stops WS, marks SessionExpired
        let should_stop_ws_unauth = registry.handle_background_auth_error(
            &id2,
            &crate::mattermost::RestoreSessionError::Unauthorized("invalid token".to_string()),
            &store,
        );
        assert!(should_stop_ws_unauth);
        assert_eq!(store.load_server_session(&id2).unwrap(), None);
        assert!(store.load_server_session(&id1).unwrap().is_some());
        assert_eq!(
            registry.runtime_state(&id2).map(|s| s.status),
            Some(ServerConnectionStatus::SessionExpired)
        );
        assert_eq!(
            registry.runtime_state(&id1).map(|s| s.status),
            Some(ServerConnectionStatus::Connected)
        );
        assert_eq!(
            registry.switcher_rows()[1].badge,
            ServerRowBadge::SessionExpired
        );
    }

    #[test]
    fn unread_sync_debouncer_coalesces_rapid_events_and_routes_cross_server_notifications() {
        let mut debouncer = UnreadSyncDebouncer::default();
        let gen1 = debouncer.request_sync("srv-2");
        let gen2 = debouncer.request_sync("srv-2");
        assert!(!debouncer.should_run("srv-2", gen1));
        assert!(debouncer.should_run("srv-2", gen2));

        let target_other = crate::notifications::NotificationClickTarget {
            server_id: "srv-2".to_string(),
            team_id: "t2".to_string(),
            channel_id: "c2".to_string(),
            root_post_id: Some("p2".to_string()),
        };
        assert_eq!(
            plan_notification_navigation(Some("srv-1"), &target_other),
            NotificationNavigationPlan::SwitchServer {
                server_id: "srv-2".to_string(),
            }
        );
        assert_eq!(
            plan_notification_navigation(Some("srv-2"), &target_other),
            NotificationNavigationPlan::NavigateCurrentServer
        );
    }

    #[test]
    fn reordering_servers_updates_order_tracks_active_server_clamps_and_persists() {
        let path = temp_config_path("slice5_reorder");
        let mut registry = ServerRegistry::default();
        let id_a = registry.add_server("Alpha", "https://alpha.example.com");
        let id_b = registry.add_server("Beta", "https://beta.example.com");
        let id_c = registry.add_server("Gamma", "https://gamma.example.com");
        registry.set_last_active_server(1); // Beta is active
        registry.save_to_path(&path).expect("save initial");

        // No-op move returns Ok(false)
        assert!(!registry.reorder_server(1, 1, &path).expect("no-op"));

        // Move Gamma (2) to index 0 -> [Gamma, Alpha, Beta]; Beta moves from 1 -> 2
        assert!(registry.reorder_server(2, 0, &path).expect("move 2->0"));
        assert_eq!(
            registry
                .servers()
                .iter()
                .map(|s| (s.id.as_str(), s.order))
                .collect::<Vec<_>>(),
            vec![(id_c.as_str(), 0), (id_a.as_str(), 1), (id_b.as_str(), 2),]
        );
        assert_eq!(registry.last_active_server(), 2);
        assert_eq!(
            registry.active_server().map(|s| s.id.as_str()),
            Some(id_b.as_str())
        );

        // Move active server Beta (2) to clamped out-of-bounds target 99 -> stays at 2 (no-op)
        assert!(
            !registry
                .reorder_server(2, 99, &path)
                .expect("clamped no-op")
        );

        // Move Alpha (1) to clamped out-of-bounds target 99 -> moves to 2 -> [Gamma, Beta, Alpha]
        assert!(registry.reorder_server(1, 99, &path).expect("clamped move"));
        assert_eq!(
            registry
                .servers()
                .iter()
                .map(|s| (s.id.as_str(), s.order))
                .collect::<Vec<_>>(),
            vec![(id_c.as_str(), 0), (id_b.as_str(), 1), (id_a.as_str(), 2),]
        );
        assert_eq!(registry.last_active_server(), 1); // Beta is now at index 1

        // Out-of-bounds from_index returns Err
        assert!(registry.reorder_server(99, 0, &path).is_err());

        // Persisted to config.json
        let reloaded = ServerRegistry::load_from_path(&path)
            .expect("reload")
            .expect("exists");
        assert_eq!(reloaded.servers(), registry.servers());
        assert_eq!(reloaded.last_active_server(), 1);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn move_server_by_id_updates_shortcut_numbers_and_lookup() {
        let path = temp_config_path("slice6_shortcut_numbers");
        let mut registry = ServerRegistry::default();
        let mut ids = Vec::new();
        for i in 1..=10 {
            ids.push(registry.add_server(format!("Srv{i}"), format!("https://s{i}.example.com")));
        }
        registry.save_to_path(&path).expect("save");

        assert_eq!(registry.server_id_at_shortcut_number(0), None);
        assert_eq!(
            registry.server_id_at_shortcut_number(1),
            Some(ids[0].as_str())
        );
        assert_eq!(
            registry.server_id_at_shortcut_number(9),
            Some(ids[8].as_str())
        );
        assert_eq!(registry.server_id_at_shortcut_number(10), None);

        // Move Srv10 (index 9) onto Srv1 (index 0)
        assert!(
            registry
                .move_server(&ids[9], &ids[0], &path)
                .expect("move by id")
        );
        assert_eq!(
            registry.server_id_at_shortcut_number(1),
            Some(ids[9].as_str())
        );
        assert_eq!(
            registry.server_id_at_shortcut_number(2),
            Some(ids[0].as_str())
        );

        let rows = registry.switcher_rows();
        assert_eq!(rows[0].shortcut_number, Some(1));
        assert_eq!(rows[8].shortcut_number, Some(9));
        assert_eq!(rows[9].shortcut_number, None);

        // Unknown id returns Err
        assert!(registry.move_server("missing", &ids[0], &path).is_err());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn global_server_shortcut_matches_platform_modifiers_and_digits() {
        // Linux/Windows: Ctrl+Shift+S and Ctrl+Shift+1..9
        assert_eq!(
            parse_global_server_shortcut("s", true, true, false, false, false),
            Some(GlobalServerShortcut::ToggleSwitcher)
        );
        assert_eq!(
            parse_global_server_shortcut("S", true, true, false, false, false),
            Some(GlobalServerShortcut::ToggleSwitcher)
        );
        assert_eq!(
            parse_global_server_shortcut("1", true, true, false, false, false),
            Some(GlobalServerShortcut::SwitchToNumber(1))
        );
        assert_eq!(
            parse_global_server_shortcut("!", true, true, false, false, false),
            Some(GlobalServerShortcut::SwitchToNumber(1))
        );
        assert_eq!(
            parse_global_server_shortcut("9", true, true, false, false, false),
            Some(GlobalServerShortcut::SwitchToNumber(9))
        );
        assert_eq!(
            parse_global_server_shortcut("0", true, true, false, false, false),
            None
        );
        // Missing Shift on Linux/Windows
        assert_eq!(
            parse_global_server_shortcut("s", true, false, false, false, false),
            None
        );
        // Extra Alt on Linux/Windows
        assert_eq!(
            parse_global_server_shortcut("s", true, true, true, false, false),
            None
        );

        // macOS: Cmd+Ctrl+S and Cmd+Ctrl+1..9 (platform=true, control=true, shift=false)
        assert_eq!(
            parse_global_server_shortcut("s", true, false, false, true, true),
            Some(GlobalServerShortcut::ToggleSwitcher)
        );
        assert_eq!(
            parse_global_server_shortcut("3", true, false, false, true, true),
            Some(GlobalServerShortcut::SwitchToNumber(3))
        );
        // Cmd+S without Ctrl on macOS should not match
        assert_eq!(
            parse_global_server_shortcut("s", false, false, false, true, true),
            None
        );
    }

    #[test]
    fn dropdown_keyboard_navigation_handles_arrows_enter_escape_digits_and_clamping() {
        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Alpha", "https://alpha.example.com");
        let id2 = registry.add_server("Beta", "https://beta.example.com");
        let id3 = registry.add_server("Gamma", "https://gamma.example.com");
        registry.set_last_active_server(1); // Beta

        let mut switcher = ServerSwitcherState::default();
        assert_eq!(
            switcher.handle_key_down("down", false, &registry),
            ServerSwitcherKeyAction::Ignored
        );

        switcher.toggle_with_active(Some(1), 3);
        assert!(switcher.is_open);
        assert_eq!(switcher.selected_index, Some(1));

        // ArrowDown moves to 2, then clamps at 2
        assert_eq!(
            switcher.handle_key_down("down", false, &registry),
            ServerSwitcherKeyAction::Handled
        );
        assert_eq!(switcher.selected_index, Some(2));
        assert_eq!(
            switcher.handle_key_down("down", false, &registry),
            ServerSwitcherKeyAction::Handled
        );
        assert_eq!(switcher.selected_index, Some(2));

        // ArrowUp moves to 1, then 0, then clamps at 0
        assert_eq!(
            switcher.handle_key_down("up", false, &registry),
            ServerSwitcherKeyAction::Handled
        );
        assert_eq!(switcher.selected_index, Some(1));
        assert_eq!(
            switcher.handle_key_down("up", false, &registry),
            ServerSwitcherKeyAction::Handled
        );
        assert_eq!(switcher.selected_index, Some(0));
        assert_eq!(
            switcher.handle_key_down("up", false, &registry),
            ServerSwitcherKeyAction::Handled
        );
        assert_eq!(switcher.selected_index, Some(0));

        // Enter selects the highlighted server (Alpha) and closes
        assert_eq!(
            switcher.handle_key_down("enter", false, &registry),
            ServerSwitcherKeyAction::SwitchToServer(id1.clone())
        );
        assert!(!switcher.is_open);
        assert_eq!(switcher.selected_index, None);

        // Digit key 3 switches to Gamma and closes
        switcher.toggle_with_active(Some(0), 3);
        assert_eq!(
            switcher.handle_key_down("3", false, &registry),
            ServerSwitcherKeyAction::SwitchToServer(id3.clone())
        );
        assert!(!switcher.is_open);

        // Digit key 9 (no 9th server) is swallowed while open
        switcher.toggle_with_active(Some(0), 3);
        assert_eq!(
            switcher.handle_key_down("9", false, &registry),
            ServerSwitcherKeyAction::Handled
        );
        assert!(switcher.is_open);

        // Escape closes without switching
        assert_eq!(
            switcher.handle_key_down("escape", false, &registry),
            ServerSwitcherKeyAction::Handled
        );
        assert!(!switcher.is_open);
        assert_eq!(switcher.selected_index, None);

        let _ = id2;
    }
}
