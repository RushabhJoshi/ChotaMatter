use keyring::{Entry, Error as KeyringError};
use serde::{Deserialize, Serialize};

const KEYRING_SERVICE: &str = "matter_most";
const KEYRING_ACCOUNT: &str = "default_session";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredSession {
    pub server_url: String,
    pub token: String,
}

impl StoredSession {
    fn normalized(server_url: &str, token: &str) -> Result<Self, String> {
        let server_url = server_url.trim().trim_end_matches('/').to_string();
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
        let server_url = parsed.server_url.trim().trim_end_matches('/').to_string();
        let token = parsed.token.trim().to_string();
        if server_url.is_empty() || token.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self { server_url, token }))
    }
}

fn keyring_entry() -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|err| format!("Failed to access OS keyring: {err}"))
}

pub fn save_session(server_url: &str, token: &str) -> Result<(), String> {
    let session = StoredSession::normalized(server_url, token)?;
    let payload = session.to_json()?;
    keyring_entry()?
        .set_password(&payload)
        .map_err(|err| format!("Failed to save session in OS keyring: {err}"))
}

pub fn load_session() -> Result<Option<StoredSession>, String> {
    match keyring_entry()?.get_password() {
        Ok(raw) => StoredSession::from_json(&raw),
        Err(KeyringError::NoEntry) => Ok(None),
        Err(err) => Err(format!("Failed to load session from OS keyring: {err}")),
    }
}

pub fn clear_session() -> Result<(), String> {
    match keyring_entry()?.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(err) => Err(format!("Failed to clear session from OS keyring: {err}")),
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
