use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::validation::normalize_server_url;
use crate::desktop::DesktopSettings;

pub const CONFIG_VERSION: u32 = 4;
pub const DEFAULT_VIEW_LIMIT: usize = 15;

fn default_view_limit() -> usize {
    DEFAULT_VIEW_LIMIT
}

static SERVER_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

pub(crate) fn generate_server_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = SERVER_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("srv-{nanos:x}-{seq}")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerConfigEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub order: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppConfig {
    pub version: u32,
    #[serde(default)]
    pub servers: Vec<ServerConfigEntry>,
    #[serde(default)]
    pub last_active_server: usize,
    #[serde(default = "default_view_limit")]
    pub view_limit: usize,
    #[serde(flatten)]
    pub desktop: DesktopSettings,
}

pub(crate) fn floor_view_limit(view_limit: usize, server_count: usize) -> usize {
    view_limit.max(1).max(server_count)
}

fn write_app_config(path: &Path, config: &AppConfig) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create config directory: {err}"))?;
    }
    let payload = serde_json::to_string_pretty(config)
        .map_err(|err| format!("Failed to serialize config.json: {err}"))?;
    std::fs::write(path, payload)
        .map_err(|err| format!("Failed to write {}: {err}", path.display()))
}

fn read_app_config(path: &Path) -> Result<Option<AppConfig>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
    let parsed: AppConfig = serde_json::from_str(&raw)
        .map_err(|err| format!("Failed to parse {}: {err}", path.display()))?;
    Ok(Some(parsed))
}

pub(crate) fn save_config(
    path: &Path,
    servers: &[ServerConfigEntry],
    last_active_server: usize,
    view_limit: usize,
) -> Result<(), String> {
    let desktop = read_app_config(path)?
        .map(|cfg| cfg.desktop.normalized())
        .unwrap_or_default();
    let config = AppConfig {
        version: CONFIG_VERSION,
        servers: servers.to_vec(),
        last_active_server,
        view_limit: floor_view_limit(view_limit, servers.len()),
        desktop,
    };
    write_app_config(path, &config)
}

pub(crate) fn load_config(
    path: &Path,
) -> Result<Option<(Vec<ServerConfigEntry>, usize, usize)>, String> {
    let Some(mut parsed) = read_app_config(path)? else {
        return Ok(None);
    };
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
    let view_limit = floor_view_limit(parsed.view_limit, parsed.servers.len());
    Ok(Some((parsed.servers, last_active_server, view_limit)))
}

pub(crate) fn load_desktop_settings(path: &Path) -> Result<DesktopSettings, String> {
    if !path.exists() {
        return Ok(DesktopSettings::default());
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
    let parsed: DesktopSettings = serde_json::from_str(&raw)
        .map_err(|err| format!("Failed to parse {}: {err}", path.display()))?;
    Ok(parsed.normalized())
}

pub(crate) fn save_desktop_settings(path: &Path, settings: &DesktopSettings) -> Result<(), String> {
    let mut config = read_app_config(path)?.unwrap_or_else(|| AppConfig {
        version: CONFIG_VERSION,
        servers: Vec::new(),
        last_active_server: 0,
        view_limit: DEFAULT_VIEW_LIMIT,
        desktop: DesktopSettings::default(),
    });
    config.version = CONFIG_VERSION;
    config.desktop = settings.clone().normalized();
    write_app_config(path, &config)
}

pub fn default_data_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| "HOME environment variable is not set".to_string())?;
        return Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("ChotaMatter"));
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")
            .ok_or_else(|| "APPDATA environment variable is not set".to_string())?;
        return Ok(PathBuf::from(appdata).join("ChotaMatter"));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("ChotaMatter"));
        }
        let home = std::env::var_os("HOME")
            .ok_or_else(|| "HOME environment variable is not set".to_string())?;
        Ok(PathBuf::from(home).join(".config").join("ChotaMatter"))
    }
}
