use serde::{Deserialize, Serialize};
use ureq::config::Config;

#[derive(Debug, Clone, Serialize)]
struct LoginRequest<'a> {
    login_id: &'a str,
    password: &'a str,
    token: &'a str,
    #[serde(rename = "deviceId")]
    device_id: &'a str,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MattermostUser {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub first_name: String,
    #[serde(default)]
    pub last_name: String,
    #[serde(default)]
    pub nickname: String,
}

impl MattermostUser {
    pub fn display_name(&self) -> String {
        let full_name = format!("{} {}", self.first_name.trim(), self.last_name.trim())
            .trim()
            .to_string();
        if !full_name.is_empty() {
            full_name
        } else if !self.nickname.trim().is_empty() {
            self.nickname.trim().to_string()
        } else if !self.username.trim().is_empty() {
            self.username.clone()
        } else {
            self.email.clone()
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoginSuccess {
    pub user: MattermostUser,
    #[allow(dead_code)]
    pub token: Option<String>,
    pub server_url: String,
}

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    #[serde(default)]
    message: String,
}

pub fn login(server_url: &str, login_id: &str, password: &str) -> Result<LoginSuccess, String> {
    let base = server_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Server URL is required.".to_string());
    }
    if login_id.trim().is_empty() {
        return Err("Email or username is required.".to_string());
    }
    if password.is_empty() {
        return Err("Password is required.".to_string());
    }

    let url = format!("{base}/api/v4/users/login");
    let payload = LoginRequest {
        login_id: login_id.trim(),
        password,
        token: "",
        device_id: "",
    };

    let body = serde_json::to_vec(&payload)
        .map_err(|err| format!("Failed to encode login payload: {err}"))?;

    let agent = ureq::Agent::new_with_config(
        Config::builder()
            .http_status_as_error(false)
            .build(),
    );

    let mut response = agent
        .post(&url)
        .header("Accept", "*/*")
        .header("Accept-Language", "en")
        .header("Content-Type", "application/json")
        .header("Origin", base)
        .header("X-Requested-With", "XMLHttpRequest")
        .send(&body[..])
        .map_err(|err| format!("Network error: {err}"))?;

    let status = response.status().as_u16();
    let token = response
        .headers()
        .get("Token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let response_text = response
        .body_mut()
        .read_to_string()
        .map_err(|err| format!("Failed to read server response: {err}"))?;

    if (200..300).contains(&status) {
        let user: MattermostUser = serde_json::from_str(&response_text)
            .map_err(|err| format!("Unexpected server response: {err}"))?;
        Ok(LoginSuccess {
            user,
            token,
            server_url: base.to_string(),
        })
    } else {
        let message = serde_json::from_str::<ApiErrorBody>(&response_text)
            .ok()
            .map(|e| e.message)
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| format!("Login failed with HTTP {status}"));
        Err(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_name_prefers_full_name_then_nickname_then_username() {
        let mut user = MattermostUser {
            id: "u1".into(),
            username: "jdoe".into(),
            email: "jdoe@example.com".into(),
            first_name: "John".into(),
            last_name: "Doe".into(),
            nickname: "Johnny".into(),
        };
        assert_eq!(user.display_name(), "John Doe");

        user.first_name.clear();
        user.last_name.clear();
        assert_eq!(user.display_name(), "Johnny");

        user.nickname.clear();
        assert_eq!(user.display_name(), "jdoe");
    }

    #[test]
    fn login_validates_required_fields() {
        assert_eq!(
            login("", "user", "pass").unwrap_err(),
            "Server URL is required."
        );
        assert_eq!(
            login("https://mm.indianic.com", "  ", "pass").unwrap_err(),
            "Email or username is required."
        );
        assert_eq!(
            login("https://mm.indianic.com", "user", "").unwrap_err(),
            "Password is required."
        );
    }
}
