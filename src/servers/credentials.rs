use keyring::{Entry, Error as KeyringError};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::collections::HashMap;
#[cfg(test)]
use std::sync::{Arc, Mutex};

use super::validation::normalize_server_url;

const KEYRING_SERVICE: &str = "matter_most";
const LEGACY_KEYRING_ACCOUNT: &str = "default_session";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredSession {
    pub server_url: String,
    pub token: String,
}

impl StoredSession {
    pub fn normalized(server_url: &str, token: &str) -> Result<Self, String> {
        let server_url = normalize_server_url(server_url);
        let token = token.trim().to_string();
        if server_url.is_empty() {
            return Err("Server URL is required to store a session.".to_string());
        }
        if token.is_empty() {
            return Err("Session token is required to store a session.".to_string());
        }
        Ok(Self { server_url, token })
    }

    fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self)
            .map_err(|err| format!("Failed to serialize stored session: {err}"))
    }

    fn from_json(raw: &str) -> Result<Option<Self>, String> {
        let parsed: Self = serde_json::from_str(raw)
            .map_err(|err| format!("Failed to parse stored session: {err}"))?;
        let server_url = normalize_server_url(&parsed.server_url);
        let token = parsed.token.trim().to_string();
        if server_url.is_empty() || token.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self { server_url, token }))
    }
}

/// Scopes OS keyring accounts to either the default **Data Directory** or an isolated
/// custom `--dataDir` profile (`ADR-0005`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum CredentialScope {
    /// Default **Data Directory**: preserves `server:<id>` accounts and legacy
    /// `"default_session"` migration.
    #[default]
    Default,
    /// Custom `--dataDir` profile: namespaces accounts as `profile:<hash>:server:<id>`
    /// and skips legacy `"default_session"` migration.
    Profile(String),
}

impl CredentialScope {
    pub fn server_account(&self, server_id: &str) -> String {
        let trimmed = server_id.trim();
        match self {
            Self::Default => format!("server:{trimmed}"),
            Self::Profile(hash) => format!("profile:{hash}:server:{trimmed}"),
        }
    }

    pub fn uses_legacy_session(&self) -> bool {
        matches!(self, Self::Default)
    }
}

fn keyring_entry_for_account(account: &str) -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, account)
        .map_err(|err| format!("Failed to access OS keyring: {err}"))
}

fn save_session_for_account(account: &str, server_url: &str, token: &str) -> Result<(), String> {
    let session = StoredSession::normalized(server_url, token)?;
    let payload = session.to_json()?;
    keyring_entry_for_account(account)?
        .set_password(&payload)
        .map_err(|err| format!("Failed to save session in OS keyring: {err}"))
}

fn load_session_for_account(account: &str) -> Result<Option<StoredSession>, String> {
    match keyring_entry_for_account(account)?.get_password() {
        Ok(raw) => StoredSession::from_json(&raw),
        Err(KeyringError::NoEntry) => Ok(None),
        Err(err) => Err(format!("Failed to load session from OS keyring: {err}")),
    }
}

fn clear_session_for_account(account: &str) -> Result<(), String> {
    match keyring_entry_for_account(account)?.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(err) => Err(format!("Failed to clear session from OS keyring: {err}")),
    }
}

pub trait CredentialStore: Send + Sync {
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

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KeyringCredentialStore {
    scope: CredentialScope,
}

impl KeyringCredentialStore {
    pub fn new(scope: CredentialScope) -> Self {
        Self { scope }
    }
}

impl CredentialStore for KeyringCredentialStore {
    fn load_legacy_session(&self) -> Result<Option<StoredSession>, String> {
        if !self.scope.uses_legacy_session() {
            return Ok(None);
        }
        load_session_for_account(LEGACY_KEYRING_ACCOUNT)
    }

    fn clear_legacy_session(&self) -> Result<(), String> {
        if !self.scope.uses_legacy_session() {
            return Ok(());
        }
        clear_session_for_account(LEGACY_KEYRING_ACCOUNT)
    }

    fn save_server_session(
        &self,
        server_id: &str,
        server_url: &str,
        token: &str,
    ) -> Result<(), String> {
        save_session_for_account(&self.scope.server_account(server_id), server_url, token)
    }

    fn load_server_session(&self, server_id: &str) -> Result<Option<StoredSession>, String> {
        load_session_for_account(&self.scope.server_account(server_id))
    }

    fn clear_server_session(&self, server_id: &str) -> Result<(), String> {
        clear_session_for_account(&self.scope.server_account(server_id))
    }
}

#[cfg(test)]
#[derive(Debug, Default, Clone)]
pub struct InMemoryCredentialStore {
    scope: CredentialScope,
    legacy: Arc<Mutex<Option<StoredSession>>>,
    per_server: Arc<Mutex<HashMap<String, StoredSession>>>,
}

#[cfg(test)]
impl InMemoryCredentialStore {
    pub fn with_scope(scope: CredentialScope) -> Self {
        Self {
            scope,
            legacy: Arc::new(Mutex::new(None)),
            per_server: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Creates another view over the same backing keyring map using `scope`,
    /// simulating separate client instances sharing the host OS keyring.
    pub fn share_with_scope(&self, scope: CredentialScope) -> Self {
        Self {
            scope,
            legacy: Arc::clone(&self.legacy),
            per_server: Arc::clone(&self.per_server),
        }
    }

    pub fn set_legacy_session(&self, server_url: &str, token: &str) {
        let session = StoredSession::normalized(server_url, token).expect("valid legacy session");
        *self.legacy.lock().expect("lock legacy") = Some(session);
    }

    pub fn seed_server_session(&self, server_id: &str, server_url: &str, token: &str) {
        self.save_server_session(server_id, server_url, token)
            .expect("seed server session");
    }

    pub fn stored_account_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .per_server
            .lock()
            .expect("lock per_server")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    }
}

#[cfg(test)]
impl CredentialStore for InMemoryCredentialStore {
    fn load_legacy_session(&self) -> Result<Option<StoredSession>, String> {
        if !self.scope.uses_legacy_session() {
            return Ok(None);
        }
        Ok(self.legacy.lock().expect("lock legacy").clone())
    }

    fn clear_legacy_session(&self) -> Result<(), String> {
        if !self.scope.uses_legacy_session() {
            return Ok(());
        }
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
            .insert(self.scope.server_account(server_id), session);
        Ok(())
    }

    fn load_server_session(&self, server_id: &str) -> Result<Option<StoredSession>, String> {
        Ok(self
            .per_server
            .lock()
            .expect("lock per_server")
            .get(&self.scope.server_account(server_id))
            .cloned())
    }

    fn clear_server_session(&self, server_id: &str) -> Result<(), String> {
        self.per_server
            .lock()
            .expect("lock per_server")
            .remove(&self.scope.server_account(server_id));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CredentialScope, CredentialStore, InMemoryCredentialStore, StoredSession};

    #[test]
    fn stored_session_normalizes_and_roundtrips_json() {
        let session = StoredSession::normalized("  https://mm.example.com/  ", " tok-123 ")
            .expect("valid session");
        assert_eq!(session.server_url, "https://mm.example.com");
        assert_eq!(session.token, "tok-123");

        let json = session.to_json().expect("serialize");
        let parsed = StoredSession::from_json(&json)
            .expect("deserialize")
            .expect("non-empty");
        assert_eq!(parsed, session);
    }

    #[test]
    fn stored_session_rejects_empty_fields() {
        assert!(StoredSession::normalized("   ", "tok").is_err());
        assert!(StoredSession::normalized("https://mm.example.com", "  ").is_err());
        assert_eq!(
            StoredSession::from_json(r#"{"server_url":"","token":"abc"}"#).unwrap(),
            None
        );
        assert_eq!(
            StoredSession::from_json(r#"{"server_url":"https://mm.example.com","token":""}"#)
                .unwrap(),
            None
        );
    }

    #[test]
    fn credential_scope_isolates_profile_accounts_and_skips_legacy() {
        let default_store = InMemoryCredentialStore::with_scope(CredentialScope::Default);
        let profile_a =
            default_store.share_with_scope(CredentialScope::Profile("0123456789abcdef".into()));
        let profile_b =
            default_store.share_with_scope(CredentialScope::Profile("fedcba9876543210".into()));

        default_store.set_legacy_session("https://legacy.example.com", "legacy-tok");
        default_store
            .save_server_session("srv-1", "https://default.example.com", "tok-default")
            .expect("save default");
        profile_a
            .save_server_session("srv-1", "https://a.example.com", "tok-a")
            .expect("save profile a");
        profile_b
            .save_server_session("srv-1", "https://b.example.com", "tok-b")
            .expect("save profile b");

        assert_eq!(
            default_store.load_legacy_session().unwrap().unwrap().token,
            "legacy-tok"
        );
        assert_eq!(profile_a.load_legacy_session().unwrap(), None);
        profile_a.clear_legacy_session().unwrap();
        assert_eq!(
            default_store.load_legacy_session().unwrap().unwrap().token,
            "legacy-tok"
        );

        assert_eq!(
            default_store
                .load_server_session("srv-1")
                .unwrap()
                .unwrap()
                .token,
            "tok-default"
        );
        assert_eq!(
            profile_a
                .load_server_session("srv-1")
                .unwrap()
                .unwrap()
                .token,
            "tok-a"
        );
        assert_eq!(
            profile_b
                .load_server_session("srv-1")
                .unwrap()
                .unwrap()
                .token,
            "tok-b"
        );
        assert_eq!(
            default_store.stored_account_keys(),
            vec![
                "profile:0123456789abcdef:server:srv-1",
                "profile:fedcba9876543210:server:srv-1",
                "server:srv-1",
            ]
        );

        profile_a.clear_server_session("srv-1").unwrap();
        assert_eq!(profile_a.load_server_session("srv-1").unwrap(), None);
        assert_eq!(
            default_store
                .load_server_session("srv-1")
                .unwrap()
                .unwrap()
                .token,
            "tok-default"
        );
        assert_eq!(
            profile_b
                .load_server_session("srv-1")
                .unwrap()
                .unwrap()
                .token,
            "tok-b"
        );
    }
}
