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
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, TITLE_BAR_HEIGHT,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    label::Label,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

pub const CONFIG_VERSION: u32 = 4;
pub const MIN_SERVER_VERSION: (u64, u64, u64) = (9, 4, 0);

/// Returns `true` when `version` is missing/malformed or satisfies semver `>= 9.4.0`.
/// Missing or unparseable versions do not block access, matching `mattermost/desktop`.
pub fn is_server_version_compatible(version: Option<&str>) -> bool {
    let Some(raw) = version.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let stripped = raw
        .strip_prefix('v')
        .or_else(|| raw.strip_prefix('V'))
        .unwrap_or(raw);
    let without_build = stripped.split('+').next().unwrap_or(stripped);
    let (core, has_prerelease) = match without_build.split_once('-') {
        Some((c, pre)) if !pre.is_empty() => (c, true),
        Some((c, _)) => (c, false),
        None => (without_build, false),
    };
    let mut parts = core.split('.');
    let (Some(maj_s), Some(min_s), Some(pat_s), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return true;
    };
    let (Ok(major), Ok(minor), Ok(patch)) = (
        maj_s.parse::<u64>(),
        min_s.parse::<u64>(),
        pat_s.parse::<u64>(),
    ) else {
        return true;
    };
    match (major, minor, patch).cmp(&MIN_SERVER_VERSION) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => !has_prerelease,
    }
}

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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerRemoteInfo {
    pub server_version: String,
    pub site_name: String,
    pub site_url: String,
    pub help_link: String,
    pub report_a_problem_link: String,
}

impl ServerRemoteInfo {
    /// Returns a non-blocking warning message when the server reports a version strictly below `9.4.0`.
    pub fn version_warning(&self) -> Option<String> {
        version_warning_for_server_version(&self.server_version)
    }
}

fn version_warning_for_server_version(ver: &str) -> Option<String> {
    if is_server_version_compatible(Some(ver)) {
        return None;
    }
    Some(format!(
        "Incompatible server version ({ver}): ChotaMatter requires Mattermost Server 9.4.0 or later. You can still save this server, but it will be blocked until upgraded."
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    BasicAuthRequired,
    PreAuthRequired,
    ClientCertRequired,
    NotMattermost,
    Unreachable(String),
}

pub trait ServerProbe: Send + Sync {
    fn probe(&self, base_url: &str) -> Result<ServerRemoteInfo, ProbeError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlValidationStatus {
    Missing,
    Invalid,
    UrlExists,
    Insecure,
    NotMattermost,
    UrlNotMatched,
    UrlUpdated,
    BasicAuthRequired,
    PreAuthRequired,
    ClientCertRequired,
    Ok,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlValidationResult {
    pub status: UrlValidationStatus,
    pub validated_url: Option<String>,
    pub suggested_name: Option<String>,
    pub server_version: Option<String>,
    pub remote_info: Option<ServerRemoteInfo>,
    pub existing_server_name: Option<String>,
    pub message: String,
}

impl UrlValidationResult {
    pub fn is_connectable(&self) -> bool {
        matches!(
            self.status,
            UrlValidationStatus::Ok
                | UrlValidationStatus::Insecure
                | UrlValidationStatus::UrlUpdated
                | UrlValidationStatus::UrlNotMatched
        )
    }

    pub fn is_warning(&self) -> bool {
        matches!(
            self.status,
            UrlValidationStatus::Insecure | UrlValidationStatus::UrlNotMatched
        )
    }

    pub fn is_info(&self) -> bool {
        matches!(self.status, UrlValidationStatus::UrlUpdated)
    }

    pub fn is_error(&self) -> bool {
        !self.is_connectable() && self.status != UrlValidationStatus::Missing
    }

    /// Returns a non-blocking warning message when the server is reachable
    /// but reports a version strictly below `9.4.0`.
    pub fn version_warning(&self) -> Option<String> {
        if !self.is_connectable() {
            return None;
        }
        let ver = self.server_version.as_deref()?;
        version_warning_for_server_version(ver)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedServerUrl {
    scheme: String,
    host_port: String,
    path: String,
}

impl ParsedServerUrl {
    fn with_scheme(&self, scheme: &str) -> String {
        if self.path.is_empty() {
            format!("{scheme}://{}", self.host_port)
        } else {
            format!("{scheme}://{}{}", self.host_port, self.path)
        }
    }

    fn host_and_subpath_key(&self) -> String {
        format!("{}{}", self.host_port.to_ascii_lowercase(), self.path)
    }

    fn parent_path(&self) -> Option<Self> {
        if self.path.is_empty() {
            return None;
        }
        let next_path = match self.path.rfind('/') {
            Some(0) | None => String::new(),
            Some(idx) => self.path[..idx].to_string(),
        };
        Some(Self {
            scheme: self.scheme.clone(),
            host_port: self.host_port.clone(),
            path: next_path,
        })
    }

    fn first_host_label(&self) -> String {
        let host = self.host_port.split(':').next().unwrap_or("");
        host.split('.').next().unwrap_or("").trim().to_string()
    }
}

fn parse_server_url(raw: &str) -> Option<ParsedServerUrl> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return None;
    }
    if trimmed.contains('\0')
        || trimmed.to_ascii_lowercase().contains("%00")
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }

    let (scheme, rest) = if let Some(idx) = trimmed.find("://") {
        let raw_scheme = &trimmed[..idx];
        if raw_scheme.is_empty()
            || !raw_scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return None;
        }
        let lower_scheme = raw_scheme.to_ascii_lowercase();
        let normalized_scheme = if lower_scheme == "http" {
            "http".to_string()
        } else {
            "https".to_string()
        };
        (normalized_scheme, &trimmed[idx + 3..])
    } else {
        ("https".to_string(), trimmed)
    };

    // Strip query and fragment if present.
    let without_query = rest.split(['?', '#']).next().unwrap_or("");
    let (host_port, raw_path) = match without_query.find('/') {
        Some(idx) => (&without_query[..idx], &without_query[idx..]),
        None => (without_query, ""),
    };

    // Validate host[:port].
    if host_port.is_empty() || host_port.contains('@') {
        return None;
    }
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !host_port.starts_with('[') || host_port.ends_with(']') => (h, Some(p)),
        _ => (host_port, None),
    };
    if host.is_empty()
        || host.starts_with('.')
        || host.starts_with(',')
        || host.starts_with(';')
        || host.starts_with('*')
        || host.ends_with('.')
        || host.contains("..")
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':'))
    {
        return None;
    }
    if let Some(p) = port
        && (p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }

    // Collapse duplicate slashes and strip trailing slashes.
    let mut segments = Vec::new();
    for seg in raw_path.split('/') {
        if !seg.is_empty() {
            segments.push(seg);
        }
    }
    let path = if segments.is_empty() {
        String::new()
    } else {
        format!("/{}", segments.join("/"))
    };

    Some(ParsedServerUrl {
        scheme,
        host_port: host_port.to_string(),
        path,
    })
}

fn derive_suggested_name(site_name: &str, parsed: &ParsedServerUrl) -> String {
    let trimmed = site_name.trim();
    if !trimmed.is_empty() && trimmed != "Mattermost" {
        trimmed.to_string()
    } else {
        let label = parsed.first_host_label();
        if label.is_empty() {
            "Primary server".to_string()
        } else {
            label
        }
    }
}

fn probe_error_to_result(err: ProbeError, url: &str) -> UrlValidationResult {
    match err {
        ProbeError::BasicAuthRequired => UrlValidationResult {
            status: UrlValidationStatus::BasicAuthRequired,
            validated_url: Some(url.to_string()),
            suggested_name: None,
            server_version: None,
            remote_info: None,
            existing_server_name: None,
            message: "This server requires HTTP Basic authentication, which is not supported in ChotaMatter.".to_string(),
        },
        ProbeError::PreAuthRequired => UrlValidationResult {
            status: UrlValidationStatus::PreAuthRequired,
            validated_url: Some(url.to_string()),
            suggested_name: None,
            server_version: None,
            remote_info: None,
            existing_server_name: None,
            message: "This server requires a pre-authentication secret (pre-auth), which is not supported in ChotaMatter.".to_string(),
        },
        ProbeError::ClientCertRequired => UrlValidationResult {
            status: UrlValidationStatus::ClientCertRequired,
            validated_url: Some(url.to_string()),
            suggested_name: None,
            server_version: None,
            remote_info: None,
            existing_server_name: None,
            message: "This server requires a TLS client certificate, which is not supported in ChotaMatter.".to_string(),
        },
        ProbeError::NotMattermost | ProbeError::Unreachable(_) => UrlValidationResult {
            status: UrlValidationStatus::NotMattermost,
            validated_url: Some(url.to_string()),
            suggested_name: None,
            server_version: None,
            remote_info: None,
            existing_server_name: None,
            message: "Not a Mattermost server.".to_string(),
        },
    }
}

fn probe_https_then_http(
    parsed: &ParsedServerUrl,
    probe: &dyn ServerProbe,
) -> Result<(String, bool, ServerRemoteInfo), (String, ProbeError)> {
    let https_url = parsed.with_scheme("https");
    match probe.probe(&https_url) {
        Ok(info) => Ok((https_url, false, info)),
        Err(
            err @ (ProbeError::BasicAuthRequired
            | ProbeError::PreAuthRequired
            | ProbeError::ClientCertRequired),
        ) => Err((https_url, err)),
        Err(_) => {
            let http_url = parsed.with_scheme("http");
            match probe.probe(&http_url) {
                Ok(info) => Ok((http_url, true, info)),
                Err(err) => Err((http_url, err)),
            }
        }
    }
}

pub fn validate_server_url(
    input: &str,
    registry: &ServerRegistry,
    exclude_server_id: Option<&str>,
    probe: &dyn ServerProbe,
) -> UrlValidationResult {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return UrlValidationResult {
            status: UrlValidationStatus::Missing,
            validated_url: None,
            suggested_name: None,
            server_version: None,
            remote_info: None,
            existing_server_name: None,
            message: "URL is required.".to_string(),
        };
    }

    let Some(parsed) = parse_server_url(trimmed) else {
        return UrlValidationResult {
            status: UrlValidationStatus::Invalid,
            validated_url: None,
            suggested_name: None,
            server_version: None,
            remote_info: None,
            existing_server_name: None,
            message: "URL is not formatted correctly.".to_string(),
        };
    };

    let mut current = parsed;
    loop {
        if let Some(existing) = registry.find_duplicate_url(&current, exclude_server_id) {
            let existing_name = if existing.name.is_empty() {
                existing.url.clone()
            } else {
                existing.name.clone()
            };
            return UrlValidationResult {
                status: UrlValidationStatus::UrlExists,
                validated_url: Some(current.with_scheme(&current.scheme)),
                suggested_name: None,
                server_version: None,
                remote_info: None,
                existing_server_name: Some(existing_name.clone()),
                message: format!("A server named \"{existing_name}\" already exists at this URL."),
            };
        }

        match probe_https_then_http(&current, probe) {
            Ok((remote_url, is_insecure, info)) => {
                let suggested_name = derive_suggested_name(&info.site_name, &current);
                let server_version =
                    (!info.server_version.is_empty()).then_some(info.server_version.clone());
                if is_insecure {
                    return UrlValidationResult {
                        status: UrlValidationStatus::Insecure,
                        validated_url: Some(remote_url),
                        suggested_name: Some(suggested_name),
                        server_version,
                        remote_info: Some(info),
                        existing_server_name: None,
                        message:
                            "Insecure connection: server was reached over HTTP instead of HTTPS."
                                .to_string(),
                    };
                }

                if let Some(site_parsed) = parse_server_url(&info.site_url) {
                    let site_url_norm = site_parsed.with_scheme(&site_parsed.scheme);
                    if site_url_norm != remote_url {
                        if let Some(existing) =
                            registry.find_duplicate_url(&site_parsed, exclude_server_id)
                        {
                            let existing_name = if existing.name.is_empty() {
                                existing.url.clone()
                            } else {
                                existing.name.clone()
                            };
                            return UrlValidationResult {
                                status: UrlValidationStatus::UrlExists,
                                validated_url: Some(site_url_norm),
                                suggested_name: None,
                                server_version: None,
                                remote_info: None,
                                existing_server_name: Some(existing_name.clone()),
                                message: format!(
                                    "A server named \"{existing_name}\" already exists at this URL."
                                ),
                            };
                        }

                        match probe_https_then_http(&site_parsed, probe) {
                            Ok((canon_url, _, canon_info)) => {
                                let canon_name =
                                    derive_suggested_name(&canon_info.site_name, &site_parsed);
                                let canon_ver = (!canon_info.server_version.is_empty())
                                    .then_some(canon_info.server_version.clone())
                                    .or(server_version);
                                return UrlValidationResult {
                                    status: UrlValidationStatus::UrlUpdated,
                                    validated_url: Some(canon_url.clone()),
                                    suggested_name: Some(canon_name),
                                    server_version: canon_ver,
                                    remote_info: Some(canon_info),
                                    existing_server_name: None,
                                    message: format!(
                                        "Server URL updated to canonical SiteURL: {canon_url}"
                                    ),
                                };
                            }
                            Err(_) => {
                                return UrlValidationResult {
                                    status: UrlValidationStatus::UrlNotMatched,
                                    validated_url: Some(remote_url.clone()),
                                    suggested_name: Some(suggested_name),
                                    server_version,
                                    remote_info: Some(info),
                                    existing_server_name: None,
                                    message: format!(
                                        "The server's configured SiteURL ({site_url_norm}) could not be reached. Using {remote_url} instead."
                                    ),
                                };
                            }
                        }
                    }
                }

                return UrlValidationResult {
                    status: UrlValidationStatus::Ok,
                    validated_url: Some(remote_url),
                    suggested_name: Some(suggested_name),
                    server_version,
                    remote_info: Some(info),
                    existing_server_name: None,
                    message: String::new(),
                };
            }
            Err((
                url,
                err @ (ProbeError::BasicAuthRequired
                | ProbeError::PreAuthRequired
                | ProbeError::ClientCertRequired),
            )) => return probe_error_to_result(err, &url),
            Err(_) => {
                if let Some(parent) = current.parent_path() {
                    current = parent;
                    continue;
                }
                return UrlValidationResult {
                    status: UrlValidationStatus::NotMattermost,
                    validated_url: Some(current.with_scheme(&current.scheme)),
                    suggested_name: None,
                    server_version: None,
                    remote_info: None,
                    existing_server_name: None,
                    message: "Not a Mattermost server.".to_string(),
                };
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AddServerFormState {
    pub is_modal_open: bool,
    pub url_text: String,
    pub name_text: String,
    pub name_manually_edited: bool,
    pub is_validating: bool,
    pub validation_generation: u64,
    pub validation: Option<UrlValidationResult>,
}

impl AddServerFormState {
    pub fn reset_fields(&mut self) {
        self.url_text.clear();
        self.name_text.clear();
        self.name_manually_edited = false;
        self.is_validating = false;
        self.validation_generation = self.validation_generation.wrapping_add(1);
        self.validation = None;
    }

    pub fn open_modal(&mut self) {
        self.reset_fields();
        self.is_modal_open = true;
    }

    pub fn close_modal(&mut self) {
        self.is_modal_open = false;
        self.reset_fields();
    }

    pub fn on_url_changed(&mut self, new_url: String) -> u64 {
        self.url_text = new_url;
        self.validation_generation = self.validation_generation.wrapping_add(1);
        if self.url_text.trim().is_empty() {
            self.is_validating = false;
            self.validation = None;
        } else {
            self.is_validating = true;
        }
        self.validation_generation
    }

    pub fn on_name_changed(&mut self, new_name: String) {
        self.name_manually_edited = !new_name.trim().is_empty();
        self.name_text = new_name;
    }

    pub fn apply_validation_result(
        &mut self,
        generation: u64,
        result: UrlValidationResult,
    ) -> bool {
        if generation != self.validation_generation {
            return false;
        }
        self.is_validating = false;
        if !self.name_manually_edited
            && let Some(suggested) = result.suggested_name.as_ref()
        {
            self.name_text = suggested.clone();
        }
        self.validation = Some(result);
        true
    }

    pub fn can_connect(&self) -> bool {
        if self.is_validating {
            return false;
        }
        self.validation
            .as_ref()
            .is_some_and(UrlValidationResult::is_connectable)
    }

    pub fn commit_add_server(
        &mut self,
        registry: &mut ServerRegistry,
        config_path: Option<&Path>,
    ) -> Result<String, String> {
        let Some(validation) = self.validation.as_ref() else {
            return Err("Validate the server URL first.".to_string());
        };
        if !validation.is_connectable() {
            return Err(validation.message.clone());
        }
        let Some(validated_url) = validation.validated_url.as_ref() else {
            return Err("Missing validated server URL.".to_string());
        };

        let name = if !self.name_text.trim().is_empty() {
            self.name_text.trim().to_string()
        } else if let Some(suggested) = validation.suggested_name.as_ref() {
            suggested.clone()
        } else {
            derive_server_name_from_url(validated_url)
        };

        let remote_info = validation.remote_info.clone();
        let new_id = registry.add_server(name, validated_url.clone());
        if let Some(info) = remote_info {
            registry.set_remote_info(&new_id, info);
        }
        let new_index = registry.len().saturating_sub(1);
        registry.set_last_active_server(new_index);
        if let Some(path) = config_path {
            registry.save_to_path(path)?;
        }
        self.close_modal();
        Ok(new_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerConfirmAction {
    RemoveServer {
        server_id: String,
        server_name: String,
    },
    ClearServerData {
        server_id: String,
        server_name: String,
    },
    ClearAllData,
}

#[derive(Debug, Clone, Default)]
pub struct EditServerFormState {
    pub is_modal_open: bool,
    pub editing_server_id: Option<String>,
    pub original_url: String,
    pub url_text: String,
    pub name_text: String,
    pub name_manually_edited: bool,
    pub is_validating: bool,
    pub validation_generation: u64,
    pub validation: Option<UrlValidationResult>,
    pub cached_version_warning: Option<String>,
}

impl EditServerFormState {
    pub fn reset_fields(&mut self) {
        self.editing_server_id = None;
        self.original_url.clear();
        self.url_text.clear();
        self.name_text.clear();
        self.name_manually_edited = false;
        self.is_validating = false;
        self.validation_generation = self.validation_generation.wrapping_add(1);
        self.validation = None;
        self.cached_version_warning = None;
    }

    pub fn open_for_server(
        &mut self,
        server: &ServerConfigEntry,
        remote_info: Option<&ServerRemoteInfo>,
    ) {
        self.reset_fields();
        self.is_modal_open = true;
        self.editing_server_id = Some(server.id.clone());
        self.original_url = server.url.clone();
        self.url_text = server.url.clone();
        self.name_text = server.name.clone();
        self.name_manually_edited = !server.name.trim().is_empty();
        self.cached_version_warning = remote_info.and_then(ServerRemoteInfo::version_warning);
    }

    pub fn active_version_warning(&self) -> Option<String> {
        if self.is_validating {
            return None;
        }
        if let Some(validation) = self.validation.as_ref() {
            return validation.version_warning();
        }
        if self.is_url_unchanged() {
            return self.cached_version_warning.clone();
        }
        None
    }

    pub fn close_modal(&mut self) {
        self.is_modal_open = false;
        self.reset_fields();
    }

    pub fn is_url_unchanged(&self) -> bool {
        normalize_server_url(&self.url_text) == normalize_server_url(&self.original_url)
    }

    pub fn on_url_changed(&mut self, new_url: String) -> Option<u64> {
        self.url_text = new_url;
        self.validation_generation = self.validation_generation.wrapping_add(1);
        if self.url_text.trim().is_empty() || self.is_url_unchanged() {
            self.is_validating = false;
            self.validation = None;
            None
        } else {
            self.is_validating = true;
            Some(self.validation_generation)
        }
    }

    pub fn on_name_changed(&mut self, new_name: String) {
        self.name_manually_edited = !new_name.trim().is_empty();
        self.name_text = new_name;
    }

    pub fn apply_validation_result(
        &mut self,
        generation: u64,
        result: UrlValidationResult,
    ) -> bool {
        if generation != self.validation_generation {
            return false;
        }
        self.is_validating = false;
        if !self.name_manually_edited
            && let Some(suggested) = result.suggested_name.as_ref()
        {
            self.name_text = suggested.clone();
        }
        self.validation = Some(result);
        true
    }

    pub fn can_save(&self) -> bool {
        if self.is_validating || self.editing_server_id.is_none() {
            return false;
        }
        if self.is_url_unchanged() {
            return !self.original_url.is_empty();
        }
        self.validation
            .as_ref()
            .is_some_and(UrlValidationResult::is_connectable)
    }

    pub fn commit_edit(
        &mut self,
        registry: &mut ServerRegistry,
        cred_store: &dyn CredentialStore,
        config_path: Option<&Path>,
    ) -> Result<(String, EditServerOutcome), String> {
        let Some(server_id) = self.editing_server_id.clone() else {
            return Err("No server selected for editing.".to_string());
        };

        let target_url = if self.is_url_unchanged() {
            self.original_url.clone()
        } else {
            let Some(validation) = self.validation.as_ref() else {
                return Err("Validate the server URL first.".to_string());
            };
            if !validation.is_connectable() {
                return Err(validation.message.clone());
            }
            let Some(validated_url) = validation.validated_url.as_ref() else {
                return Err("Missing validated server URL.".to_string());
            };
            validated_url.clone()
        };

        let name = if !self.name_text.trim().is_empty() {
            self.name_text.trim().to_string()
        } else if let Some(suggested) = self
            .validation
            .as_ref()
            .and_then(|v| v.suggested_name.as_ref())
        {
            suggested.clone()
        } else {
            derive_server_name_from_url(&target_url)
        };

        let outcome =
            registry.edit_server(&server_id, name, target_url, cred_store, config_path)?;
        self.close_modal();
        Ok((server_id, outcome))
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncompatibleErrorViewState {
    pub server_id: String,
    pub server_name: String,
    pub server_url: String,
    pub server_version: String,
    pub help_link: String,
    pub report_a_problem_link: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditServerOutcome {
    pub url_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveServerOutcome {
    pub removed_was_active: bool,
    pub next_active_server_id: Option<String>,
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
    remote_infos: HashMap<String, ServerRemoteInfo>,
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

    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    pub fn len(&self) -> usize {
        self.servers.len()
    }

    fn find_duplicate_url(
        &self,
        candidate: &ParsedServerUrl,
        exclude_server_id: Option<&str>,
    ) -> Option<&ServerConfigEntry> {
        let target_key = candidate.host_and_subpath_key();
        self.servers.iter().find(|s| {
            if exclude_server_id.is_some_and(|id| id == s.id) {
                return false;
            }
            parse_server_url(&s.url)
                .is_some_and(|parsed| parsed.host_and_subpath_key() == target_key)
        })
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

    pub fn server_by_id(&self, server_id: &str) -> Option<&ServerConfigEntry> {
        self.servers.iter().find(|s| s.id == server_id)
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

    #[cfg(test)]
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

    pub fn set_remote_info(&mut self, server_id: &str, info: ServerRemoteInfo) {
        self.remote_infos.insert(server_id.to_string(), info);
    }

    pub fn remote_info(&self, server_id: &str) -> Option<&ServerRemoteInfo> {
        self.remote_infos.get(server_id)
    }

    pub fn incompatible_view_state_for_active(&self) -> Option<IncompatibleErrorViewState> {
        let active = self.active_server()?;
        let info = self.remote_infos.get(&active.id)?;
        if is_server_version_compatible(Some(&info.server_version)) {
            return None;
        }
        let server_name = if active.name.is_empty() {
            active.url.clone()
        } else {
            active.name.clone()
        };
        Some(IncompatibleErrorViewState {
            server_id: active.id.clone(),
            server_name,
            server_url: active.url.clone(),
            server_version: info.server_version.clone(),
            help_link: info.help_link.clone(),
            report_a_problem_link: info.report_a_problem_link.clone(),
        })
    }

    pub fn reconcile_server_url(
        &mut self,
        server_id: &str,
        new_url: impl Into<String>,
        remote_info: ServerRemoteInfo,
        config_path: Option<&Path>,
    ) -> Result<(), String> {
        let url = normalize_server_url(&new_url.into());
        let Some(entry) = self.servers.iter_mut().find(|s| s.id == server_id) else {
            return Err(format!("Unknown server id: {server_id}"));
        };
        entry.url = url;
        self.remote_infos.insert(server_id.to_string(), remote_info);
        if let Some(path) = config_path {
            self.save_to_path(path)?;
        }
        Ok(())
    }

    pub fn apply_remote_info_with_reconciliation(
        &mut self,
        server_id: &str,
        info: ServerRemoteInfo,
        probe: &dyn ServerProbe,
        config_path: Option<&Path>,
    ) -> bool {
        let current_url = match self.servers.iter().find(|s| s.id == server_id) {
            Some(s) => s.url.clone(),
            None => return false,
        };
        self.remote_infos
            .insert(server_id.to_string(), info.clone());

        let Some(site_parsed) = parse_server_url(&info.site_url) else {
            return false;
        };
        let site_url_norm = site_parsed.with_scheme(&site_parsed.scheme);
        if site_url_norm == current_url {
            return false;
        }
        if self
            .find_duplicate_url(&site_parsed, Some(server_id))
            .is_some()
        {
            return false;
        }
        let Ok(mut canon_info) = probe.probe(&site_url_norm) else {
            return false;
        };
        if canon_info.help_link.is_empty() {
            canon_info.help_link = info.help_link;
        }
        if canon_info.report_a_problem_link.is_empty() {
            canon_info.report_a_problem_link = info.report_a_problem_link;
        }
        if let Some(entry) = self.servers.iter_mut().find(|s| s.id == server_id) {
            entry.url = site_url_norm;
        }
        self.remote_infos.insert(server_id.to_string(), canon_info);
        if let Some(path) = config_path
            && let Err(err) = self.save_to_path(path)
        {
            eprintln!(
                "Warning: failed to save reconciled server URL for {server_id} to {}: {err}",
                path.display()
            );
        }
        true
    }

    pub fn edit_server(
        &mut self,
        server_id: &str,
        new_name: impl Into<String>,
        new_url: impl Into<String>,
        cred_store: &dyn CredentialStore,
        config_path: Option<&Path>,
    ) -> Result<EditServerOutcome, String> {
        let Some(server) = self.servers.iter_mut().find(|s| s.id == server_id) else {
            return Err(format!("Unknown server id: {server_id}"));
        };
        let normalized_url = normalize_server_url(&new_url.into());
        let trimmed_name = new_name.into().trim().to_string();
        let name = if trimmed_name.is_empty() {
            derive_server_name_from_url(&normalized_url)
        } else {
            trimmed_name
        };

        let url_changed = server.url != normalized_url;
        server.name = name;
        server.url = normalized_url;

        if url_changed {
            cred_store.clear_server_session(server_id)?;
            self.navigation_states.remove(server_id);
            self.remote_infos.remove(server_id);
            self.runtime_states.remove(server_id);
        }

        if let Some(path) = config_path {
            self.save_to_path(path)?;
        }

        Ok(EditServerOutcome { url_changed })
    }

    pub fn remove_server(
        &mut self,
        server_id: &str,
        cred_store: &dyn CredentialStore,
        config_path: Option<&Path>,
    ) -> Result<RemoveServerOutcome, String> {
        let Some(remove_idx) = self.servers.iter().position(|s| s.id == server_id) else {
            return Err(format!("Unknown server id: {server_id}"));
        };

        let active_id = self
            .servers
            .get(self.last_active_server)
            .map(|s| s.id.clone());
        let removed_was_active = active_id.as_deref() == Some(server_id);

        cred_store.clear_server_session(server_id)?;
        self.navigation_states.remove(server_id);
        self.remote_infos.remove(server_id);
        self.runtime_states.remove(server_id);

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

        if let Some(path) = config_path {
            self.save_to_path(path)?;
        }

        let next_active_server_id = self.active_server().map(|s| s.id.clone());
        Ok(RemoveServerOutcome {
            removed_was_active,
            next_active_server_id,
        })
    }

    pub fn clear_server_data(
        &mut self,
        server_id: &str,
        cred_store: &dyn CredentialStore,
    ) -> Result<(), String> {
        if !self.servers.iter().any(|s| s.id == server_id) {
            return Err(format!("Unknown server id: {server_id}"));
        }
        cred_store.clear_server_session(server_id)?;
        self.navigation_states.remove(server_id);
        self.runtime_states.remove(server_id);
        Ok(())
    }

    pub fn clear_all_data(&mut self, cred_store: &dyn CredentialStore) -> Result<(), String> {
        for server in &self.servers {
            cred_store.clear_server_session(&server.id)?;
        }
        cred_store.clear_legacy_session()?;
        self.navigation_states.clear();
        self.runtime_states.clear();
        Ok(())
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
            remote_infos: HashMap::new(),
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
                    .w(px(320.))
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
                    .children(rows.iter().cloned().enumerate().map(|(idx, row)| {
                        let server_id = row.id.clone();
                        let edit_server_id = row.id.clone();
                        let remove_server_id = row.id.clone();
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
                            .gap_1p5()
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
                            .child(
                                Button::new(SharedString::from(format!("edit-server-{}", row.id)))
                                    .ghost()
                                    .xsmall()
                                    .label("Edit")
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.server_switcher.close();
                                        this.open_edit_server_modal(&edit_server_id, window, cx);
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!(
                                    "remove-server-{}",
                                    row.id
                                )))
                                .ghost()
                                .xsmall()
                                .label("Remove")
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.server_switcher.close();
                                        this.prompt_remove_server(&remove_server_id, cx);
                                    },
                                )),
                            )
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
                    }))
                    .child(div().h_px().w_full().my_0p5().bg(border))
                    .child(
                        div()
                            .id("server-switcher-add-server")
                            .h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .rounded(cx.theme().radius)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.server_switcher.close();
                                this.open_add_server_modal(window, cx);
                            }))
                            .child(icon(AssetIconName::Plus, 14., primary, cx))
                            .child(
                                Label::new("Add a server")
                                    .text_sm()
                                    .font_medium()
                                    .text_color(fg),
                            ),
                    )
                    .when(!rows.is_empty(), |this| {
                        let danger = cx.theme().danger;
                        this.child(
                            div()
                                .id("server-switcher-clear-all-data")
                                .h_flex()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .py_1p5()
                                .rounded(cx.theme().radius)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.server_switcher.close();
                                    this.prompt_clear_all_data(cx);
                                }))
                                .child(icon(AssetIconName::X, 14., danger, cx))
                                .child(
                                    Label::new("Clear All Data")
                                        .text_sm()
                                        .font_medium()
                                        .text_color(danger),
                                ),
                        )
                    }),
            ),
        )
}

fn render_url_validation_feedback(
    is_validating: bool,
    validation: Option<&UrlValidationResult>,
    version_warning: Option<String>,
    cx: &Context<LoginApp>,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let danger = cx.theme().danger;
    let warning = gpui_kit::hsla(38. / 360., 0.92, 0.50, 1.0);
    let info = cx.theme().primary;
    let success = gpui_kit::hsla(142. / 360., 0.71, 0.40, 1.0);

    div()
        .v_flex()
        .gap_1()
        .when(is_validating, |this| {
            this.child(
                Label::new("Checking server connection...")
                    .text_xs()
                    .text_color(muted),
            )
        })
        .when(!is_validating, |this| {
            this.when_some(validation, |this, res| {
                let status_color = if res.is_error() {
                    danger
                } else if res.is_warning() {
                    warning
                } else if res.is_info() {
                    info
                } else {
                    success
                };
                let text = if res.message.is_empty() {
                    res.validated_url
                        .as_deref()
                        .map(|u| format!("Connected to {u}"))
                        .unwrap_or_else(|| "Server is reachable.".to_string())
                } else {
                    res.message.clone()
                };
                this.child(Label::new(text).text_xs().text_color(status_color))
            })
            .when_some(version_warning, |this, warn| {
                this.child(Label::new(warn).text_xs().text_color(warning))
            })
        })
}

fn render_add_server_card(
    app: &LoginApp,
    is_modal: bool,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let form = &app.add_server_form;
    let can_connect = form.can_connect();
    let is_validating = form.is_validating;
    let validation = form.validation.as_ref();
    let version_warning = if is_validating {
        None
    } else {
        validation.and_then(UrlValidationResult::version_warning)
    };
    let show_feedback = is_validating || validation.is_some() || version_warning.is_some();

    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;

    div()
        .id(if is_modal {
            "add-server-modal-card"
        } else {
            "add-server-onboarding-card"
        })
        .v_flex()
        .w(px(440.))
        .p_6()
        .gap_4()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(border)
        .bg(bg)
        .shadow_lg()
        .when(is_modal, |this| {
            this.on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
        })
        .child(
            h_flex()
                .items_start()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(Label::new("Add a Server").text_xl().font_semibold())
                        .child(
                            Label::new("Enter your Mattermost server URL to get started.")
                                .text_sm()
                                .text_color(muted),
                        ),
                )
                .when(is_modal, |this| {
                    this.child(
                        Button::new("close-add-server-modal")
                            .ghost()
                            .xsmall()
                            .label("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_add_server_modal(cx);
                            })),
                    )
                }),
        )
        .child(
            div()
                .v_flex()
                .gap_1p5()
                .child(Label::new("Server URL").text_sm().font_medium())
                .child(Input::new(&app.add_server_url_input))
                .when(show_feedback, |this| {
                    this.child(render_url_validation_feedback(
                        is_validating,
                        validation,
                        version_warning,
                        cx,
                    ))
                }),
        )
        .child(
            div()
                .v_flex()
                .gap_1p5()
                .child(Label::new("Server Display Name").text_sm().font_medium())
                .child(Input::new(&app.add_server_name_input))
                .child(
                    Label::new(
                        "Shown in the Server Switcher. Auto-filled from the server if left blank.",
                    )
                    .text_xs()
                    .text_color(muted),
                ),
        )
        .child(
            h_flex()
                .justify_end()
                .gap_2()
                .when(is_modal, |this| {
                    this.child(
                        Button::new("cancel-add-server")
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_add_server_modal(cx);
                            })),
                    )
                })
                .child(
                    Button::new("connect-add-server")
                        .primary()
                        .label("Connect")
                        .disabled(!can_connect)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.commit_add_server_form(window, cx);
                        })),
                ),
        )
}

pub(crate) fn render_add_server_onboarding(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    render_add_server_card(app, false, cx)
}

pub(crate) fn render_add_server_modal(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    div()
        .id("add-server-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_add_server_modal(cx);
            }),
        )
        .child(render_add_server_card(app, true, cx))
}

pub(crate) fn render_incompatible_error_view(
    _app: &LoginApp,
    state: &IncompatibleErrorViewState,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;
    let warning = gpui_kit::hsla(38. / 360., 0.92, 0.50, 1.0);
    let server_id_edit = state.server_id.clone();
    let server_id_remove = state.server_id.clone();
    let help_link = state.help_link.clone();
    let report_link = state.report_a_problem_link.clone();

    div()
        .id("incompatible-error-view")
        .v_flex()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .v_flex()
                .w(px(480.))
                .p_6()
                .gap_4()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_lg()
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(icon(AssetIconName::TriangleAlert, 24., warning, cx))
                        .child(
                            Label::new("Incompatible server version")
                                .text_xl()
                                .font_semibold(),
                        ),
                )
                .child(
                    Label::new(format!(
                        "The Mattermost Server \"{}\" ({}) is running version {}, which is incompatible with this version of ChotaMatter. Mattermost Server 9.4.0 or later is required.",
                        state.server_name, state.server_url, state.server_version
                    ))
                    .text_sm()
                    .text_color(muted),
                )
                .child(
                    Label::new(
                        "Contact your system administrator to upgrade the server, or choose a different server.",
                    )
                    .text_xs()
                    .text_color(muted),
                )
                .when(!help_link.is_empty(), |this| {
                    this.child(
                        Label::new(format!("Help: {help_link}"))
                            .text_xs()
                            .text_color(muted),
                    )
                })
                .when(!report_link.is_empty(), |this| {
                    this.child(
                        Label::new(format!("Report a problem: {report_link}"))
                            .text_xs()
                            .text_color(muted),
                    )
                })
                .child(
                    h_flex()
                        .flex_wrap()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("incompatible-switch-server")
                                .ghost()
                                .label("Switch Server")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.server_switcher.toggle_with_active(
                                        this.server_registry.active_server_index(),
                                        this.server_registry.server_count(),
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("incompatible-remove-server")
                                .danger()
                                .label("Remove Server")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prompt_remove_server(&server_id_remove, cx);
                                })),
                        )
                        .child(
                            Button::new("incompatible-edit-server")
                                .primary()
                                .label("Edit Server")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_edit_server_modal(&server_id_edit, window, cx);
                                })),
                        ),
                ),
        )
}

pub(crate) fn render_edit_server_modal(
    app: &LoginApp,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let form = &app.edit_server_form;
    let can_save = form.can_save();
    let is_validating = form.is_validating;
    let validation = form.validation.as_ref();
    let version_warning = form.active_version_warning();
    let show_feedback = is_validating || validation.is_some() || version_warning.is_some();

    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;
    let warning = gpui_kit::hsla(38. / 360., 0.92, 0.50, 1.0);

    div()
        .id("edit-server-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_edit_server_modal(cx);
            }),
        )
        .child(
            div()
                .id("edit-server-modal-card")
                .v_flex()
                .w(px(440.))
                .p_6()
                .gap_4()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    h_flex()
                        .items_start()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(Label::new("Edit Server").text_xl().font_semibold())
                                .child(
                                    Label::new("Update the server display name or URL.")
                                        .text_sm()
                                        .text_color(muted),
                                ),
                        )
                        .child(
                            Button::new("close-edit-server-modal")
                                .ghost()
                                .xsmall()
                                .label("Close")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_edit_server_modal(cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .v_flex()
                        .gap_1p5()
                        .child(Label::new("Server URL").text_sm().font_medium())
                        .child(Input::new(&app.edit_server_url_input))
                        .when(show_feedback, |this| {
                            this.child(render_url_validation_feedback(
                                is_validating,
                                validation,
                                version_warning,
                                cx,
                            ))
                        })
                        .when(!form.is_url_unchanged(), |this| {
                            this.child(
                                Label::new(
                                    "Changing the URL will sign you out and clear cached data for this server.",
                                )
                                .text_xs()
                                .text_color(warning),
                            )
                        }),
                )
                .child(
                    div()
                        .v_flex()
                        .gap_1p5()
                        .child(Label::new("Server Display Name").text_sm().font_medium())
                        .child(Input::new(&app.edit_server_name_input)),
                )
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            Button::new("edit-server-clear-data")
                                .danger()
                                .label("Clear Data")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.prompt_clear_server_data(cx);
                                })),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("cancel-edit-server")
                                        .ghost()
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_edit_server_modal(cx);
                                        })),
                                )
                                .child(
                                    Button::new("save-edit-server")
                                        .primary()
                                        .label("Save")
                                        .disabled(!can_save)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.commit_edit_server_form(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
}

pub(crate) fn render_server_confirm_modal(
    _app: &LoginApp,
    action: &ServerConfirmAction,
    cx: &mut Context<LoginApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let bg = cx.theme().background;
    let muted = cx.theme().muted_foreground;

    let (title, body, confirm_label) = match action {
        ServerConfirmAction::RemoveServer { server_name, .. } => (
            "Remove Server".to_string(),
            format!(
                "Remove \"{server_name}\"? This will sign you out of this server and remove it from your server list."
            ),
            "Remove",
        ),
        ServerConfirmAction::ClearServerData { server_name, .. } => (
            "Clear Server Data".to_string(),
            format!(
                "Clear data for \"{server_name}\"? This will sign you out and clear cached data for this server."
            ),
            "Clear Data",
        ),
        ServerConfirmAction::ClearAllData => (
            "Clear All Data".to_string(),
            "Clear all data? This will sign you out of all servers and clear all cached data while keeping your server list."
                .to_string(),
            "Clear All Data",
        ),
    };

    div()
        .id("server-confirm-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0., 0.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_server_confirm_modal(cx);
            }),
        )
        .child(
            div()
                .id("server-confirm-modal-card")
                .v_flex()
                .w(px(400.))
                .p_6()
                .gap_4()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(Label::new(title).text_lg().font_semibold())
                .child(Label::new(body).text_sm().text_color(muted))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("cancel-server-confirm")
                                .ghost()
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_server_confirm_modal(cx);
                                })),
                        )
                        .child(
                            Button::new("execute-server-confirm")
                                .danger()
                                .label(confirm_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.execute_server_confirm_action(window, cx);
                                })),
                        ),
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

    #[derive(Default)]
    struct FakeServerProbe {
        responses: HashMap<String, Result<ServerRemoteInfo, ProbeError>>,
    }

    impl FakeServerProbe {
        fn with_ok(mut self, url: &str, site_name: &str, site_url: &str, version: &str) -> Self {
            self.responses.insert(
                normalize_server_url(url),
                Ok(ServerRemoteInfo {
                    server_version: version.to_string(),
                    site_name: site_name.to_string(),
                    site_url: site_url.to_string(),
                    ..Default::default()
                }),
            );
            self
        }

        fn with_err(mut self, url: &str, err: ProbeError) -> Self {
            self.responses.insert(normalize_server_url(url), Err(err));
            self
        }
    }

    impl ServerProbe for FakeServerProbe {
        fn probe(&self, base_url: &str) -> Result<ServerRemoteInfo, ProbeError> {
            self.responses
                .get(&normalize_server_url(base_url))
                .cloned()
                .unwrap_or(Err(ProbeError::NotMattermost))
        }
    }

    #[test]
    fn validate_server_url_handles_missing_invalid_bare_host_and_duplicates() {
        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Primary", "https://mm1.example.com/sub");
        let probe = FakeServerProbe::default().with_ok(
            "https://chat.example.com",
            "Engineering",
            "https://chat.example.com",
            "10.5.0",
        );

        let missing = validate_server_url("   ", &registry, None, &probe);
        assert_eq!(missing.status, UrlValidationStatus::Missing);
        assert!(!missing.is_connectable());

        for bad in [
            "not a valid url",
            ".leadingdot.com",
            "https://bad\0host.com",
        ] {
            let res = validate_server_url(bad, &registry, None, &probe);
            assert_eq!(res.status, UrlValidationStatus::Invalid, "for {bad}");
            assert!(!res.is_connectable());
        }

        let bare = validate_server_url("chat.example.com///", &registry, None, &probe);
        assert_eq!(bare.status, UrlValidationStatus::Ok);
        assert_eq!(
            bare.validated_url.as_deref(),
            Some("https://chat.example.com")
        );
        assert_eq!(bare.suggested_name.as_deref(), Some("Engineering"));
        assert!(bare.is_connectable());

        let dup = validate_server_url("http://mm1.example.com/sub/", &registry, None, &probe);
        assert_eq!(dup.status, UrlValidationStatus::UrlExists);
        assert_eq!(dup.existing_server_name.as_deref(), Some("Primary"));
        assert!(dup.message.contains("Primary"));
        assert!(!dup.is_connectable());

        // Excluding the server's own ID does not flag as duplicate.
        let probe_mm1 = FakeServerProbe::default().with_ok(
            "https://mm1.example.com/sub",
            "Primary",
            "https://mm1.example.com/sub",
            "10.5.0",
        );
        let self_edit = validate_server_url(
            "http://mm1.example.com/sub/",
            &registry,
            Some(&id1),
            &probe_mm1,
        );
        assert_eq!(self_edit.status, UrlValidationStatus::Ok);
    }

    #[test]
    fn validate_server_url_handles_http_fallback_backtracking_not_mattermost_and_auth_errors() {
        let registry = ServerRegistry::default();
        let probe = FakeServerProbe::default()
            .with_err(
                "https://legacy.example.com",
                ProbeError::Unreachable("tls".into()),
            )
            .with_ok(
                "http://legacy.example.com",
                "Legacy",
                "http://legacy.example.com",
                "9.8.0",
            )
            .with_ok(
                "https://mm.example.com/subpath",
                "Mattermost",
                "https://mm.example.com/subpath",
                "10.1.0",
            )
            .with_err("https://basic.example.com", ProbeError::BasicAuthRequired)
            .with_err("https://preauth.example.com", ProbeError::PreAuthRequired)
            .with_err("https://cert.example.com", ProbeError::ClientCertRequired);

        let insecure = validate_server_url("legacy.example.com", &registry, None, &probe);
        assert_eq!(insecure.status, UrlValidationStatus::Insecure);
        assert_eq!(
            insecure.validated_url.as_deref(),
            Some("http://legacy.example.com")
        );
        assert_eq!(insecure.suggested_name.as_deref(), Some("Legacy"));
        assert!(insecure.is_connectable());
        assert!(insecure.is_warning());
        assert!(insecure.message.contains("Insecure connection"));

        // Path backtracking + SiteName == "Mattermost" -> first hostname label "mm".
        let deep = validate_server_url(
            "https://mm.example.com/subpath/team/channels/town-square",
            &registry,
            None,
            &probe,
        );
        assert_eq!(deep.status, UrlValidationStatus::Ok);
        assert_eq!(
            deep.validated_url.as_deref(),
            Some("https://mm.example.com/subpath")
        );
        assert_eq!(deep.suggested_name.as_deref(), Some("mm"));

        let not_mm = validate_server_url("https://nope.example.com/a/b", &registry, None, &probe);
        assert_eq!(not_mm.status, UrlValidationStatus::NotMattermost);
        assert!(!not_mm.is_connectable());
        assert!(not_mm.message.contains("Not a Mattermost server"));

        let basic = validate_server_url("https://basic.example.com", &registry, None, &probe);
        assert_eq!(basic.status, UrlValidationStatus::BasicAuthRequired);
        assert!(!basic.is_connectable());
        assert!(basic.is_error());
        assert!(basic.message.to_lowercase().contains("basic"));

        let preauth = validate_server_url("https://preauth.example.com", &registry, None, &probe);
        assert_eq!(preauth.status, UrlValidationStatus::PreAuthRequired);
        assert!(!preauth.is_connectable());
        assert!(preauth.message.to_lowercase().contains("pre-auth"));

        let cert = validate_server_url("https://cert.example.com", &registry, None, &probe);
        assert_eq!(cert.status, UrlValidationStatus::ClientCertRequired);
        assert!(!cert.is_connectable());
        assert!(cert.message.to_lowercase().contains("certificate"));
    }

    #[test]
    fn validate_server_url_reconciles_canonical_site_url() {
        let mut registry = ServerRegistry::default();
        registry.add_server("Existing Canonical", "https://existing-canon.example.com");

        let probe = FakeServerProbe::default()
            // Alias -> canonical reachable
            .with_ok(
                "https://alias.example.com",
                "Mattermost",
                "https://canonical.example.com/mm",
                "10.5.0",
            )
            .with_ok(
                "https://canonical.example.com/mm",
                "Corp Chat",
                "https://canonical.example.com/mm",
                "10.5.0",
            )
            // Alias -> canonical unreachable
            .with_ok(
                "https://internal.example.com",
                "Internal",
                "https://unreachable-canon.example.com",
                "10.5.0",
            )
            // Alias -> canonical duplicates an existing server
            .with_ok(
                "https://dup-alias.example.com",
                "Dup",
                "https://existing-canon.example.com",
                "10.5.0",
            )
            // Empty SiteURL -> stays Ok
            .with_ok("https://nositeurl.example.com", "NoSite", "", "10.5.0");

        let updated = validate_server_url("https://alias.example.com", &registry, None, &probe);
        assert_eq!(updated.status, UrlValidationStatus::UrlUpdated);
        assert_eq!(
            updated.validated_url.as_deref(),
            Some("https://canonical.example.com/mm")
        );
        assert_eq!(updated.suggested_name.as_deref(), Some("Corp Chat"));
        assert!(updated.is_connectable());
        assert!(updated.is_info());
        assert!(updated.message.contains("https://canonical.example.com/mm"));

        let not_matched =
            validate_server_url("https://internal.example.com", &registry, None, &probe);
        assert_eq!(not_matched.status, UrlValidationStatus::UrlNotMatched);
        assert_eq!(
            not_matched.validated_url.as_deref(),
            Some("https://internal.example.com")
        );
        assert!(not_matched.is_connectable());
        assert!(not_matched.is_warning());
        assert!(
            not_matched
                .message
                .contains("https://unreachable-canon.example.com")
        );

        let dup = validate_server_url("https://dup-alias.example.com", &registry, None, &probe);
        assert_eq!(dup.status, UrlValidationStatus::UrlExists);
        assert_eq!(
            dup.existing_server_name.as_deref(),
            Some("Existing Canonical")
        );
        assert!(!dup.is_connectable());

        let no_site_url =
            validate_server_url("https://nositeurl.example.com", &registry, None, &probe);
        assert_eq!(no_site_url.status, UrlValidationStatus::Ok);
        assert_eq!(
            no_site_url.validated_url.as_deref(),
            Some("https://nositeurl.example.com")
        );
    }

    #[test]
    fn add_server_form_state_manages_autofill_stale_generations_and_commit() {
        let path = temp_config_path("add_server_form");
        let mut registry = ServerRegistry::default();
        let probe = FakeServerProbe::default().with_ok(
            "https://chat.example.com",
            "Engineering",
            "https://chat.example.com",
            "10.5.0",
        );

        let mut form = AddServerFormState::default();
        assert!(!form.can_connect());

        let gen1 = form.on_url_changed("old.example.com".to_string());
        let gen2 = form.on_url_changed("chat.example.com".to_string());
        assert!(form.is_validating);

        // Stale result for gen1 must be ignored.
        let stale_res = validate_server_url("old.example.com", &registry, None, &probe);
        assert!(!form.apply_validation_result(gen1, stale_res));
        assert!(form.is_validating);
        assert!(!form.can_connect());

        // Current result for gen2 is applied and auto-fills name_text.
        let valid_res = validate_server_url("chat.example.com", &registry, None, &probe);
        assert!(form.apply_validation_result(gen2, valid_res));
        assert!(!form.is_validating);
        assert!(form.can_connect());
        assert_eq!(form.name_text, "Engineering");

        // Manual name edit is preserved across subsequent validations.
        form.on_name_changed("My Custom Server".to_string());
        let gen3 = form.on_url_changed("chat.example.com".to_string());
        let valid_res2 = validate_server_url("chat.example.com", &registry, None, &probe);
        assert!(form.apply_validation_result(gen3, valid_res2));
        assert_eq!(form.name_text, "My Custom Server");

        let new_id = form
            .commit_add_server(&mut registry, Some(&path))
            .expect("commit server");
        assert_eq!(registry.servers().len(), 1);
        assert_eq!(registry.servers()[0].id, new_id);
        assert_eq!(registry.servers()[0].name, "My Custom Server");
        assert_eq!(registry.servers()[0].url, "https://chat.example.com");
        assert_eq!(registry.last_active_server(), 0);

        let _ = std::fs::remove_file(&path);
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

    #[test]
    fn semver_compatibility_check_enforces_9_4_0_and_allows_missing_or_malformed() {
        assert!(!is_server_version_compatible(Some("9.3.9")));
        assert!(!is_server_version_compatible(Some("9.0.0")));
        assert!(!is_server_version_compatible(Some("8.1.5")));
        assert!(!is_server_version_compatible(Some("9.4.0-rc1")));
        assert!(!is_server_version_compatible(Some("v9.3.9")));

        assert!(is_server_version_compatible(Some("9.4.0")));
        assert!(is_server_version_compatible(Some("9.4.0+build123")));
        assert!(is_server_version_compatible(Some("v9.4.0")));
        assert!(is_server_version_compatible(Some("9.4.1-rc1")));
        assert!(is_server_version_compatible(Some("9.5.0")));
        assert!(is_server_version_compatible(Some("10.0.0")));
        assert!(is_server_version_compatible(Some("10.0.0-rc1")));

        // Missing or malformed versions do NOT block access.
        assert!(is_server_version_compatible(None));
        assert!(is_server_version_compatible(Some("")));
        assert!(is_server_version_compatible(Some("   ")));
        assert!(is_server_version_compatible(Some("malformed")));
        assert!(is_server_version_compatible(Some("9.4")));
    }

    #[test]
    fn remote_info_caching_version_warning_reconciliation_and_incompatible_view_transitions() {
        let path = temp_config_path("incompatible_transitions");
        let mut registry = ServerRegistry::default();

        // 1. Add a < 9.4.0 server: validation is connectable with a non-blocking warning.
        let probe_old = FakeServerProbe::default().with_ok(
            "https://legacy.example.com",
            "LegacyMM",
            "https://legacy.example.com",
            "9.3.9",
        );
        let res_old =
            validate_server_url("https://legacy.example.com", &registry, None, &probe_old);
        assert!(res_old.is_connectable());
        assert!(res_old.version_warning().is_some());

        let mut form = AddServerFormState::default();
        form.open_modal();
        let gen1 = form.on_url_changed("https://legacy.example.com".to_string());
        assert!(form.apply_validation_result(gen1, res_old));
        let legacy_id = form
            .commit_add_server(&mut registry, Some(&path))
            .expect("commit legacy server");

        let incompat = registry
            .incompatible_view_state_for_active()
            .expect("active < 9.4.0 server should trigger IncompatibleErrorView");
        assert_eq!(incompat.server_id, legacy_id);
        assert_eq!(incompat.server_version, "9.3.9");

        // 2. Add a >= 9.4.0 server: switches active server and clears IncompatibleErrorView.
        let probe_new = FakeServerProbe::default().with_ok(
            "https://modern.example.com",
            "ModernMM",
            "https://modern.example.com",
            "9.4.0",
        );
        let res_new =
            validate_server_url("https://modern.example.com", &registry, None, &probe_new);
        assert!(res_new.is_connectable());
        assert!(res_new.version_warning().is_none());
        form.open_modal();
        let gen2 = form.on_url_changed("https://modern.example.com".to_string());
        assert!(form.apply_validation_result(gen2, res_new));
        let modern_id = form
            .commit_add_server(&mut registry, Some(&path))
            .expect("commit modern server");
        assert!(registry.incompatible_view_state_for_active().is_none());

        // Switching back to legacy brings back IncompatibleErrorView.
        assert!(registry.switch_server(&legacy_id, &path).unwrap());
        assert!(registry.incompatible_view_state_for_active().is_some());

        // 3. Edit legacy server URL to an upgraded 10.0.0 endpoint clears IncompatibleErrorView.
        let probe_upgraded = FakeServerProbe::default().with_ok(
            "https://upgraded.example.com",
            "LegacyMM",
            "https://upgraded.example.com",
            "10.0.0",
        );
        let res_up = validate_server_url(
            "https://upgraded.example.com",
            &registry,
            Some(&legacy_id),
            &probe_upgraded,
        );
        let mut edit_form = EditServerFormState::default();
        let legacy_entry = registry
            .server_by_id(&legacy_id)
            .expect("legacy server entry")
            .clone();
        edit_form.open_for_server(&legacy_entry, registry.remote_info(&legacy_id));
        assert!(
            edit_form.active_version_warning().is_some(),
            "opening edit modal on < 9.4.0 server should surface cached version warning"
        );
        let gen3 = edit_form
            .on_url_changed("https://upgraded.example.com".to_string())
            .expect("url change should trigger validation");
        assert!(edit_form.apply_validation_result(gen3, res_up));
        assert!(
            edit_form.active_version_warning().is_none(),
            "upgraded >= 9.4.0 server should clear version warning"
        );
        let store = InMemoryCredentialStore::default();
        edit_form
            .commit_edit(&mut registry, &store, Some(&path))
            .expect("commit edit");
        assert!(registry.incompatible_view_state_for_active().is_none());

        // 4. Background SiteURL reconciliation updates URL when reachable, ignores when unreachable.
        let recon_probe = FakeServerProbe::default().with_ok(
            "https://canon.example.com",
            "LegacyMM",
            "https://canon.example.com",
            "10.0.0",
        );
        let reconciled = registry.apply_remote_info_with_reconciliation(
            &legacy_id,
            ServerRemoteInfo {
                server_version: "10.0.0".to_string(),
                site_name: "LegacyMM".to_string(),
                site_url: "https://canon.example.com".to_string(),
                help_link: "https://help.example.com".to_string(),
                report_a_problem_link: "https://report.example.com".to_string(),
            },
            &recon_probe,
            Some(&path),
        );
        assert!(reconciled);
        assert_eq!(
            registry.active_server().unwrap().url,
            "https://canon.example.com"
        );
        assert_eq!(
            registry.remote_info(&legacy_id).unwrap().help_link,
            "https://help.example.com"
        );

        // 5. Removing a server removes it from registry and falls back cleanly.
        registry
            .remove_server(&legacy_id, &store, Some(&path))
            .unwrap();
        assert_eq!(registry.server_count(), 1);
        assert_eq!(registry.active_server().unwrap().id, modern_id);
        assert!(registry.remote_info(&legacy_id).is_none());

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn edit_server_rename_preserves_session_and_url_change_clears_it() {
        let path = temp_config_path("edit_server");
        let store = InMemoryCredentialStore::default();

        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Alpha", "https://alpha.example.com");
        registry.save_to_path(&path).expect("save initial config");
        store
            .save_server_session(&id1, "https://alpha.example.com", "tok-alpha")
            .expect("save token");
        registry.save_navigation_state(
            &id1,
            ServerNavigationState {
                active_team_id: Some("team-1".to_string()),
                selected_channel_id: Some("chan-1".to_string()),
                ..Default::default()
            },
        );

        // 1. Rename only: URL unchanged (even with trailing slash difference) -> preserves token & nav state
        let rename_outcome = registry
            .edit_server(
                &id1,
                "Alpha Renamed",
                "https://alpha.example.com/",
                &store,
                Some(&path),
            )
            .expect("rename server");
        assert!(!rename_outcome.url_changed);
        assert_eq!(registry.servers()[0].name, "Alpha Renamed");
        assert_eq!(registry.servers()[0].url, "https://alpha.example.com");
        assert_eq!(
            store
                .load_server_session(&id1)
                .expect("load")
                .expect("token preserved")
                .token,
            "tok-alpha"
        );
        assert!(registry.take_navigation_state(&id1).is_some());

        // Re-seed nav state before URL change test
        registry.save_navigation_state(
            &id1,
            ServerNavigationState {
                active_team_id: Some("team-1".to_string()),
                ..Default::default()
            },
        );

        // 2. URL change -> clears token & nav state, updates config.json
        let url_outcome = registry
            .edit_server(
                &id1,
                "Alpha Moved",
                "https://alpha-new.example.com/",
                &store,
                Some(&path),
            )
            .expect("change server url");
        assert!(url_outcome.url_changed);
        assert_eq!(registry.servers()[0].name, "Alpha Moved");
        assert_eq!(registry.servers()[0].url, "https://alpha-new.example.com");
        assert_eq!(store.load_server_session(&id1).expect("load"), None);
        assert!(registry.take_navigation_state(&id1).is_none());

        let reloaded = ServerRegistry::load_from_path(&path)
            .expect("reload")
            .expect("exists");
        assert_eq!(reloaded.servers()[0].name, "Alpha Moved");
        assert_eq!(reloaded.servers()[0].url, "https://alpha-new.example.com");

        // 3. Unknown server id returns Err
        assert!(
            registry
                .edit_server("missing", "X", "https://x.example.com", &store, Some(&path))
                .is_err()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn remove_server_clears_session_and_falls_back_for_middle_first_last_and_empty() {
        let path = temp_config_path("remove_server");
        let store = InMemoryCredentialStore::default();

        let mut registry = ServerRegistry::default();
        let id_a = registry.add_server("Alpha", "https://a.example.com");
        let id_b = registry.add_server("Beta", "https://b.example.com");
        let id_c = registry.add_server("Gamma", "https://c.example.com");
        for (id, url) in [
            (&id_a, "https://a.example.com"),
            (&id_b, "https://b.example.com"),
            (&id_c, "https://c.example.com"),
        ] {
            store
                .save_server_session(id, url, &format!("tok-{id}"))
                .expect("save token");
            registry.save_navigation_state(
                id,
                ServerNavigationState {
                    active_team_id: Some(format!("team-{id}")),
                    ..Default::default()
                },
            );
        }

        // 1. Remove middle active server (Beta at index 1) -> falls back to Gamma (now index 1)
        registry.set_last_active_server(1);
        let res_mid = registry
            .remove_server(&id_b, &store, Some(&path))
            .expect("remove middle");
        assert!(res_mid.removed_was_active);
        assert_eq!(
            res_mid.next_active_server_id.as_deref(),
            Some(id_c.as_str())
        );
        assert_eq!(registry.last_active_server(), 1);
        assert_eq!(
            registry.active_server().map(|s| s.id.as_str()),
            Some(id_c.as_str())
        );
        assert_eq!(store.load_server_session(&id_b).expect("load"), None);
        assert!(registry.take_navigation_state(&id_b).is_none());
        assert_eq!(
            registry
                .servers()
                .iter()
                .map(|s| s.order)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );

        // 2. Remove inactive server (Alpha at index 0 while Gamma at 1 is active) -> Gamma stays active at index 0
        let res_inactive = registry
            .remove_server(&id_a, &store, Some(&path))
            .expect("remove inactive");
        assert!(!res_inactive.removed_was_active);
        assert_eq!(
            res_inactive.next_active_server_id.as_deref(),
            Some(id_c.as_str())
        );
        assert_eq!(registry.last_active_server(), 0);
        assert_eq!(
            registry.active_server().map(|s| s.id.as_str()),
            Some(id_c.as_str())
        );

        // Add Delta so we have [Gamma, Delta]
        let id_d = registry.add_server("Delta", "https://d.example.com");

        // 3. Remove first active server (Gamma at index 0) -> falls back to Delta
        registry.set_last_active_server(0);
        let res_first = registry
            .remove_server(&id_c, &store, Some(&path))
            .expect("remove first");
        assert!(res_first.removed_was_active);
        assert_eq!(
            res_first.next_active_server_id.as_deref(),
            Some(id_d.as_str())
        );
        assert_eq!(registry.last_active_server(), 0);

        // Add Echo so we have [Delta, Echo], make Echo (last, index 1) active and remove it -> falls back to Delta (0)
        let id_e = registry.add_server("Echo", "https://e.example.com");
        registry.set_last_active_server(1);
        let res_last = registry
            .remove_server(&id_e, &store, Some(&path))
            .expect("remove last");
        assert!(res_last.removed_was_active);
        assert_eq!(
            res_last.next_active_server_id.as_deref(),
            Some(id_d.as_str())
        );
        assert_eq!(registry.last_active_server(), 0);

        // 4. Remove the final remaining server (Delta) -> None remaining
        let res_final = registry
            .remove_server(&id_d, &store, Some(&path))
            .expect("remove final");
        assert!(res_final.removed_was_active);
        assert_eq!(res_final.next_active_server_id, None);
        assert!(registry.is_empty());
        assert_eq!(registry.last_active_server(), 0);

        let reloaded = ServerRegistry::load_from_path(&path)
            .expect("reload")
            .expect("exists");
        assert!(reloaded.is_empty());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn clear_server_data_and_clear_all_data_wipe_tokens_and_cache_preserving_config() {
        let path = temp_config_path("clear_data");
        let store = InMemoryCredentialStore::default();
        store.set_legacy_session("https://legacy.example.com", "tok-legacy");

        let mut registry = ServerRegistry::default();
        let id_a = registry.add_server("Alpha", "https://a.example.com");
        let id_b = registry.add_server("Beta", "https://b.example.com");
        registry.set_last_active_server(1);
        registry.save_to_path(&path).expect("save config");

        store
            .save_server_session(&id_a, "https://a.example.com", "tok-a")
            .expect("save a");
        store
            .save_server_session(&id_b, "https://b.example.com", "tok-b")
            .expect("save b");
        registry.save_navigation_state(
            &id_a,
            ServerNavigationState {
                active_team_id: Some("team-a".to_string()),
                ..Default::default()
            },
        );
        registry.save_navigation_state(
            &id_b,
            ServerNavigationState {
                active_team_id: Some("team-b".to_string()),
                ..Default::default()
            },
        );
        registry.set_server_unreads(&id_a, true, 3);
        registry.mark_server_session_expired(&id_b);
        assert_eq!(
            registry.switcher_rows()[0].badge,
            ServerRowBadge::Mentions("3".to_string())
        );
        assert_eq!(
            registry.switcher_rows()[1].badge,
            ServerRowBadge::SessionExpired
        );

        // 1. Clear Data for Alpha only
        registry
            .clear_server_data(&id_a, &store)
            .expect("clear Alpha data");
        assert_eq!(store.load_server_session(&id_a).expect("load a"), None);
        assert!(registry.take_navigation_state(&id_a).is_none());
        assert!(registry.runtime_state(&id_a).is_none());
        assert_eq!(registry.switcher_rows()[0].badge, ServerRowBadge::None);
        assert_eq!(
            registry.switcher_rows()[1].badge,
            ServerRowBadge::SessionExpired
        );
        assert_eq!(
            store
                .load_server_session(&id_b)
                .expect("load b")
                .expect("b preserved")
                .token,
            "tok-b"
        );
        assert!(registry.take_navigation_state(&id_b).is_some());

        // Re-seed Alpha & Beta before Clear All Data
        store
            .save_server_session(&id_a, "https://a.example.com", "tok-a")
            .expect("re-save a");
        registry.save_navigation_state(
            &id_b,
            ServerNavigationState {
                active_team_id: Some("team-b".to_string()),
                ..Default::default()
            },
        );
        registry.set_server_unreads(&id_a, true, 2);

        // 2. Clear All Data
        registry.clear_all_data(&store).expect("clear all data");
        assert_eq!(store.load_server_session(&id_a).expect("load a"), None);
        assert_eq!(store.load_server_session(&id_b).expect("load b"), None);
        assert_eq!(store.load_legacy_session().expect("load legacy"), None);
        assert!(registry.take_navigation_state(&id_b).is_none());
        assert!(registry.runtime_state(&id_a).is_none());
        assert!(registry.runtime_state(&id_b).is_none());
        assert_eq!(registry.switcher_rows()[0].badge, ServerRowBadge::None);
        assert_eq!(registry.switcher_rows()[1].badge, ServerRowBadge::None);

        // config.json server list and active index are preserved
        let reloaded = ServerRegistry::load_from_path(&path)
            .expect("reload")
            .expect("exists");
        assert_eq!(reloaded.servers().len(), 2);
        assert_eq!(reloaded.servers()[0].id, id_a);
        assert_eq!(reloaded.servers()[1].id, id_b);
        assert_eq!(reloaded.last_active_server(), 1);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn edit_server_form_supports_rename_without_probe_and_validates_url_change() {
        let path = temp_config_path("edit_form");
        let store = InMemoryCredentialStore::default();

        let mut registry = ServerRegistry::default();
        let id1 = registry.add_server("Alpha", "https://alpha.example.com");
        let _id2 = registry.add_server("Beta", "https://beta.example.com");
        registry.save_to_path(&path).expect("save");
        store
            .save_server_session(&id1, "https://alpha.example.com", "tok-alpha")
            .expect("save token");

        let mut form = EditServerFormState::default();
        form.open_for_server(&registry.servers()[0], None);
        assert!(form.is_modal_open);
        assert!(form.can_save());

        // 1. Rename only -> no probe needed, preserves token
        form.on_name_changed("Alpha Team".to_string());
        assert_eq!(
            form.on_url_changed("https://alpha.example.com/".to_string()),
            None
        );
        assert!(form.can_save());
        let (edited_id, rename_outcome) = form
            .commit_edit(&mut registry, &store, Some(&path))
            .expect("commit rename");
        assert_eq!(edited_id, id1);
        assert!(!rename_outcome.url_changed);
        assert!(!form.is_modal_open);
        assert_eq!(registry.servers()[0].name, "Alpha Team");
        assert!(store.load_server_session(&id1).expect("load").is_some());

        // 2. Change URL -> requires validation, excludes self from duplicate check, rejects Beta's URL
        form.open_for_server(&registry.servers()[0], None);
        let gen1 = form
            .on_url_changed("https://beta.example.com".to_string())
            .expect("should trigger validation");
        assert!(!form.can_save());
        let probe = FakeServerProbe::default()
            .with_ok(
                "https://beta.example.com",
                "Beta",
                "https://beta.example.com",
                "10.1.0",
            )
            .with_ok(
                "https://alpha-v2.example.com",
                "Alpha V2",
                "https://alpha-v2.example.com",
                "10.2.0",
            );
        let dup_res = validate_server_url(
            "https://beta.example.com",
            &registry,
            form.editing_server_id.as_deref(),
            &probe,
        );
        assert_eq!(dup_res.status, UrlValidationStatus::UrlExists);
        assert!(form.apply_validation_result(gen1, dup_res));
        assert!(!form.can_save());

        // 3. Valid new URL -> connectable, clears token on commit
        let gen2 = form
            .on_url_changed("https://alpha-v2.example.com".to_string())
            .expect("should trigger validation");
        let ok_res = validate_server_url(
            "https://alpha-v2.example.com",
            &registry,
            form.editing_server_id.as_deref(),
            &probe,
        );
        assert_eq!(ok_res.status, UrlValidationStatus::Ok);
        assert!(form.apply_validation_result(gen2, ok_res));
        assert!(form.can_save());
        let (_edited_id, url_outcome) = form
            .commit_edit(&mut registry, &store, Some(&path))
            .expect("commit url change");
        assert!(url_outcome.url_changed);
        assert_eq!(registry.servers()[0].url, "https://alpha-v2.example.com");
        assert_eq!(store.load_server_session(&id1).expect("load"), None);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn edit_server_form_surfaces_version_warning_from_cached_and_live_validation() {
        let mut registry = ServerRegistry::default();
        let legacy_id = registry.add_server("Legacy", "https://legacy.example.com");
        registry.set_remote_info(
            &legacy_id,
            ServerRemoteInfo {
                server_version: "9.3.0".to_string(),
                site_name: "Legacy".to_string(),
                site_url: "https://legacy.example.com".to_string(),
                help_link: String::new(),
                report_a_problem_link: String::new(),
            },
        );

        let mut form = EditServerFormState::default();
        form.open_for_server(&registry.servers()[0], registry.remote_info(&legacy_id));
        let cached_warn = form
            .active_version_warning()
            .expect("cached < 9.4.0 warning should be shown on open");
        assert!(cached_warn.contains("9.3.0"));

        // Renaming without changing URL preserves the cached warning.
        form.on_name_changed("Legacy Renamed".to_string());
        assert_eq!(
            form.on_url_changed("https://legacy.example.com/".to_string()),
            None
        );
        assert_eq!(
            form.active_version_warning().as_deref(),
            Some(cached_warn.as_str())
        );

        // Changing URL to another < 9.4.0 server surfaces live validation warning.
        let gen1 = form
            .on_url_changed("https://also-old.example.com".to_string())
            .expect("url change triggers validation");
        assert!(form.active_version_warning().is_none());
        let probe = FakeServerProbe::default()
            .with_ok(
                "https://also-old.example.com",
                "Also Old",
                "https://also-old.example.com",
                "9.2.1",
            )
            .with_ok(
                "https://modern.example.com",
                "Modern",
                "https://modern.example.com",
                "9.4.0",
            );
        let old_res = validate_server_url(
            "https://also-old.example.com",
            &registry,
            Some(&legacy_id),
            &probe,
        );
        assert!(form.apply_validation_result(gen1, old_res));
        let live_warn = form
            .active_version_warning()
            .expect("live < 9.4.0 warning should be shown");
        assert!(live_warn.contains("9.2.1"));

        // Changing URL to a >= 9.4.0 server clears the warning.
        let gen2 = form
            .on_url_changed("https://modern.example.com".to_string())
            .expect("url change triggers validation");
        let ok_res = validate_server_url(
            "https://modern.example.com",
            &registry,
            Some(&legacy_id),
            &probe,
        );
        assert!(form.apply_validation_result(gen2, ok_res));
        assert!(form.active_version_warning().is_none());

        // Reverting URL back to the original < 9.4.0 URL restores the cached warning.
        assert_eq!(
            form.on_url_changed("https://legacy.example.com".to_string()),
            None
        );
        assert_eq!(
            form.active_version_warning().as_deref(),
            Some(cached_warn.as_str())
        );
    }
}
