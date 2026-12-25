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

pub(crate) fn server_keyring_account(server_id: &str) -> String {
    format!("server:{}", server_id.trim())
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

#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringCredentialStore;

impl CredentialStore for KeyringCredentialStore {
    fn load_legacy_session(&self) -> Result<Option<StoredSession>, String> {
        load_session_for_account(LEGACY_KEYRING_ACCOUNT)
    }

    fn clear_legacy_session(&self) -> Result<(), String> {
        clear_session_for_account(LEGACY_KEYRING_ACCOUNT)
    }

    fn save_server_session(
        &self,
        server_id: &str,
        server_url: &str,
        token: &str,
    ) -> Result<(), String> {
        save_session_for_account(&server_keyring_account(server_id), server_url, token)
    }

    fn load_server_session(&self, server_id: &str) -> Result<Option<StoredSession>, String> {
        load_session_for_account(&server_keyring_account(server_id))
    }

    fn clear_server_session(&self, server_id: &str) -> Result<(), String> {
        clear_session_for_account(&server_keyring_account(server_id))
    }
}

#[cfg(test)]
#[derive(Debug, Default, Clone)]
pub struct InMemoryCredentialStore {
    legacy: Arc<Mutex<Option<StoredSession>>>,
    per_server: Arc<Mutex<HashMap<String, StoredSession>>>,
}

#[cfg(test)]
impl InMemoryCredentialStore {
    pub fn set_legacy_session(&self, server_url: &str, token: &str) {
        let session = StoredSession::normalized(server_url, token).expect("valid legacy session");
        *self.legacy.lock().expect("lock legacy") = Some(session);
    }

    pub fn seed_server_session(&self, server_id: &str, server_url: &str, token: &str) {
        self.save_server_session(server_id, server_url, token)
            .expect("seed server session");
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
            .insert(server_keyring_account(server_id), session);
        Ok(())
    }

    fn load_server_session(&self, server_id: &str) -> Result<Option<StoredSession>, String> {
        Ok(self
            .per_server
            .lock()
            .expect("lock per_server")
            .get(&server_keyring_account(server_id))
            .cloned())
    }

    fn clear_server_session(&self, server_id: &str) -> Result<(), String> {
        self.per_server
            .lock()
            .expect("lock per_server")
            .remove(&server_keyring_account(server_id));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::StoredSession;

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
}
