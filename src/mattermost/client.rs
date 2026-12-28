use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::channels::ChannelsScope;
use super::error::{MattermostError, TlsFailureKind, TransportError};
use super::files::FilesScope;
use super::me::MeScope;
use super::models::{
    ApiErrorBody, ClientLicense, CustomEmoji, FetchedImage, LoginRequest, LoginSuccess,
    MattermostUser, ServerClientConfig, WorkspaceLoadResult, post_permalink,
};
use super::posts::PostsScope;
use super::teams::TeamsScope;
use super::transport::{
    DEFAULT_JSON_MAX_BYTES, HttpMethod, HttpRequest, HttpResponse, HttpTransport, UreqTransport,
};
use super::users::UsersScope;

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct MattermostClient {
    transport: Arc<dyn HttpTransport>,
}

impl Default for MattermostClient {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for MattermostClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MattermostClient").finish_non_exhaustive()
    }
}

impl MattermostClient {
    /// Production client backed by one shared, pooled `UreqTransport`.
    pub fn new() -> Self {
        Self::with_transport(Arc::new(UreqTransport::new()))
    }

    /// Injects any `HttpTransport` adapter (`InMemoryTransport` in tests or future decorators).
    pub fn with_transport(transport: Arc<dyn HttpTransport>) -> Self {
        Self { transport }
    }

    pub fn login(
        &self,
        server_url: &str,
        login_id: &str,
        password: &str,
    ) -> Result<LoginSuccess, MattermostError> {
        let base = server_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return Err(MattermostError::InvalidInput(
                "Server URL is required.".to_string(),
            ));
        }
        if login_id.trim().is_empty() {
            return Err(MattermostError::InvalidInput(
                "Email or username is required.".to_string(),
            ));
        }
        if password.is_empty() {
            return Err(MattermostError::InvalidInput(
                "Password is required.".to_string(),
            ));
        }

        let payload = LoginRequest {
            login_id: login_id.trim(),
            password,
            token: "",
            device_id: "",
        };
        let body = serde_json::to_vec(&payload).map_err(|err| {
            MattermostError::Decode(format!("Failed to encode login payload: {err}"))
        })?;

        let response = self.transport.send(HttpRequest {
            method: HttpMethod::Post,
            url: format!("{base}/api/v4/users/login"),
            headers: vec![
                ("Accept".to_string(), "*/*".to_string()),
                ("Accept-Language".to_string(), "en".to_string()),
                ("Content-Type".to_string(), "application/json".to_string()),
                ("Origin".to_string(), base.to_string()),
                ("X-Requested-With".to_string(), "XMLHttpRequest".to_string()),
            ],
            body: Some(body),
            timeout: None,
            max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
        })?;

        let token = response
            .header("Token")
            .map(str::to_string)
            .or_else(|| extract_auth_token_from_cookies(&response));

        let user: MattermostUser = parse_json_response(response, "Login failed with HTTP")?;
        Ok(LoginSuccess {
            user,
            token,
            server_url: base.to_string(),
        })
    }

    pub fn restore_session(
        &self,
        server_url: &str,
        token: &str,
    ) -> Result<LoginSuccess, MattermostError> {
        let base = server_url.trim().trim_end_matches('/');
        let token = token.trim();
        if base.is_empty() {
            return Err(MattermostError::InvalidInput(
                "Server URL is required.".to_string(),
            ));
        }
        if token.is_empty() {
            return Err(MattermostError::missing_token());
        }

        let response = self.transport.send(HttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/api/v4/users/me"),
            headers: vec![
                ("Authorization".to_string(), format!("Bearer {token}")),
                ("Accept".to_string(), "application/json".to_string()),
                ("Origin".to_string(), base.to_string()),
                ("X-Requested-With".to_string(), "XMLHttpRequest".to_string()),
            ],
            body: None,
            timeout: None,
            max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
        })?;

        let user: MattermostUser =
            parse_json_response(response, "Session validation failed with HTTP")?;
        Ok(LoginSuccess {
            user,
            token: Some(token.to_string()),
            server_url: base.to_string(),
        })
    }

    /// Binds a `LoginSuccess` into an immutable, cheap `Clone + Send + Sync` `ServerSession`.
    ///
    /// Stores only `{ transport, server_url, token, user_id }` so UI profile/status edits never
    /// drift from a stale cached `MattermostUser`.
    pub fn session(&self, login: &LoginSuccess) -> Result<ServerSession, MattermostError> {
        let server_url = login.server_url.trim().trim_end_matches('/');
        if server_url.is_empty() {
            return Err(MattermostError::InvalidInput(
                "Server URL is required.".to_string(),
            ));
        }
        let token = login
            .token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(MattermostError::missing_token)?;
        let user_id = login.user.id.trim();
        if user_id.is_empty() {
            return Err(MattermostError::InvalidInput(
                "User ID is required.".to_string(),
            ));
        }

        Ok(ServerSession {
            inner: Arc::new(SessionInner {
                transport: Arc::clone(&self.transport),
                server_url: server_url.to_string(),
                token: token.to_string(),
                user_id: user_id.to_string(),
            }),
        })
    }

    /// Probes `GET /api/v4/system/ping`, preserving structured `TransportError` / `TlsFailureKind`.
    pub fn ping(&self, base_url: &str) -> Result<(), MattermostError> {
        let base = base_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return Err(MattermostError::InvalidInput(
                "Server URL is required.".to_string(),
            ));
        }

        let response = self.transport.send(HttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/api/v4/system/ping"),
            headers: vec![("Accept".to_string(), "application/json".to_string())],
            body: None,
            timeout: Some(PROBE_TIMEOUT),
            max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
        })?;

        let value: serde_json::Value =
            parse_json_response(response, "Server ping failed with HTTP")?;
        if !value.is_object() {
            return Err(MattermostError::Decode(
                "Unexpected server ping response.".to_string(),
            ));
        }
        Ok(())
    }

    fn probe_get(&self, url: &str) -> Result<String, crate::servers::ProbeError> {
        let response = self
            .transport
            .send(HttpRequest {
                method: HttpMethod::Get,
                url: url.to_string(),
                headers: vec![("Accept".to_string(), "application/json".to_string())],
                body: None,
                timeout: Some(PROBE_TIMEOUT),
                max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
            })
            .map_err(map_probe_transport_error)?;

        if !response.is_success() {
            return Err(classify_probe_http_failure(
                response.status,
                response.header("www-authenticate"),
                response.header("x-reject-reason"),
            ));
        }

        String::from_utf8(response.body).map_err(|_| crate::servers::ProbeError::NotMattermost)
    }
}

fn classify_probe_http_failure(
    status: u16,
    www_authenticate: Option<&str>,
    x_reject_reason: Option<&str>,
) -> crate::servers::ProbeError {
    if status == 401 && www_authenticate.is_some_and(|v| v.to_ascii_lowercase().contains("basic")) {
        return crate::servers::ProbeError::BasicAuthRequired;
    }
    if status == 403 && x_reject_reason.is_some_and(|v| v.to_ascii_lowercase().contains("pre-auth"))
    {
        return crate::servers::ProbeError::PreAuthRequired;
    }
    crate::servers::ProbeError::NotMattermost
}

fn map_probe_transport_error(err: TransportError) -> crate::servers::ProbeError {
    match err {
        TransportError::Tls {
            kind: TlsFailureKind::ClientCertificateRequired,
            ..
        } => crate::servers::ProbeError::ClientCertRequired,
        TransportError::Tls { message, .. }
        | TransportError::Timeout(message)
        | TransportError::Network(message)
        | TransportError::BodyRead(message) => crate::servers::ProbeError::Unreachable(message),
    }
}

impl crate::servers::ServerProbe for MattermostClient {
    fn probe(
        &self,
        base_url: &str,
    ) -> Result<crate::servers::ServerRemoteInfo, crate::servers::ProbeError> {
        let base = base_url.trim().trim_end_matches('/');

        let ping_body = self.probe_get(&format!("{base}/api/v4/system/ping"))?;
        let ping_json: serde_json::Value = serde_json::from_str(&ping_body)
            .map_err(|_| crate::servers::ProbeError::NotMattermost)?;
        if !ping_json.is_object() {
            return Err(crate::servers::ProbeError::NotMattermost);
        }

        let config_body = self.probe_get(&format!("{base}/api/v4/config/client?format=old"))?;
        let parsed: ServerClientConfig = serde_json::from_str(&config_body)
            .map_err(|_| crate::servers::ProbeError::NotMattermost)?;
        Ok(parsed.to_remote_info())
    }
}

struct SessionInner {
    transport: Arc<dyn HttpTransport>,
    server_url: String,
    token: String,
    user_id: String,
}

/// Cheap `Clone + Send + Sync` handle bound to a validated signed-in Server session.
#[derive(Clone)]
pub struct ServerSession {
    inner: Arc<SessionInner>,
}

impl fmt::Debug for ServerSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerSession")
            .field("server_url", &self.inner.server_url)
            .field("user_id", &self.inner.user_id)
            .field("token", &"<redacted>")
            .finish()
    }
}

impl ServerSession {
    pub fn server_url(&self) -> &str {
        &self.inner.server_url
    }

    pub fn user_id(&self) -> &str {
        &self.inner.user_id
    }

    pub fn post_permalink(&self, team_name: &str, post_id: &str) -> String {
        post_permalink(self.server_url(), team_name, post_id)
    }

    pub fn me(&self) -> MeScope<'_> {
        MeScope(self)
    }

    pub fn teams(&self) -> TeamsScope<'_> {
        TeamsScope(self)
    }

    pub fn channels(&self) -> ChannelsScope<'_> {
        ChannelsScope(self)
    }

    pub fn posts(&self) -> PostsScope<'_> {
        PostsScope(self)
    }

    pub fn users(&self) -> UsersScope<'_> {
        UsersScope(self)
    }

    pub fn files(&self) -> FilesScope<'_> {
        FilesScope(self)
    }

    pub fn client_config(&self) -> Result<ServerClientConfig, MattermostError> {
        self.get_json("/api/v4/config/client?format=old")
    }

    pub fn client_license(&self) -> Result<ClientLicense, MattermostError> {
        self.get_json("/api/v4/license/client?format=old")
    }

    pub fn custom_emojis(&self) -> Result<Vec<CustomEmoji>, MattermostError> {
        self.get_json("/api/v4/emoji?page=0&per_page=100")
    }

    pub fn fetch_initial_workspace(
        &self,
        current_user: Option<&MattermostUser>,
    ) -> Result<WorkspaceLoadResult, MattermostError> {
        let teams = self.teams().list()?;
        let preferences = self.me().preferences().unwrap_or_default();
        let server_client_config = self.client_config().unwrap_or_default();
        let client_license = self.client_license().unwrap_or_default();
        let active_team_id = teams.first().map(|t| t.id.clone());

        let sidebar = match active_team_id.as_deref() {
            Some(team_id) => Some(self.teams().sidebar(team_id, &preferences, current_user)?),
            None => None,
        };

        let user_id = self.user_id();
        let mut own_status = sidebar
            .as_ref()
            .and_then(|s| s.statuses_by_user_id.get(user_id).cloned());
        let mut own_dnd_end_time = None;
        if (own_status.is_none() || own_status.as_deref() == Some("dnd"))
            && let Ok(statuses) = self.users().statuses(&[user_id.to_string()])
            && let Some(st) = statuses.into_iter().find(|st| st.user_id == user_id)
        {
            if st.status == "dnd" {
                own_dnd_end_time = Some(st.dnd_end_time);
            }
            own_status = Some(st.status);
        }

        Ok(WorkspaceLoadResult {
            teams,
            active_team_id,
            preferences,
            server_client_config,
            client_license,
            sidebar,
            own_status,
            own_dnd_end_time,
        })
    }

    fn base_auth_headers(&self) -> Vec<(String, String)> {
        vec![
            (
                "Authorization".to_string(),
                format!("Bearer {}", self.inner.token),
            ),
            ("Origin".to_string(), self.inner.server_url.clone()),
            ("X-Requested-With".to_string(), "XMLHttpRequest".to_string()),
        ]
    }

    pub(crate) fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, MattermostError> {
        let mut headers = self.base_auth_headers();
        headers.push(("Accept".to_string(), "application/json".to_string()));
        let response = self.inner.transport.send(HttpRequest {
            method: HttpMethod::Get,
            url: format!("{}{}", self.inner.server_url, path),
            headers,
            body: None,
            timeout: None,
            max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
        })?;
        parse_json_response(response, "Request failed with HTTP")
    }

    pub(crate) fn post_json<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, MattermostError> {
        let encoded = serde_json::to_vec(body).map_err(|err| {
            MattermostError::Decode(format!("Failed to encode request body: {err}"))
        })?;
        let mut headers = self.base_auth_headers();
        headers.push(("Accept".to_string(), "application/json".to_string()));
        headers.push(("Content-Type".to_string(), "application/json".to_string()));
        let response = self.inner.transport.send(HttpRequest {
            method: HttpMethod::Post,
            url: format!("{}{}", self.inner.server_url, path),
            headers,
            body: Some(encoded),
            timeout: None,
            max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
        })?;
        parse_json_response(response, "Request failed with HTTP")
    }

    pub(crate) fn put_json<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, MattermostError> {
        let encoded = serde_json::to_vec(body).map_err(|err| {
            MattermostError::Decode(format!("Failed to encode request body: {err}"))
        })?;
        let mut headers = self.base_auth_headers();
        headers.push(("Accept".to_string(), "application/json".to_string()));
        headers.push(("Content-Type".to_string(), "application/json".to_string()));
        let response = self.inner.transport.send(HttpRequest {
            method: HttpMethod::Put,
            url: format!("{}{}", self.inner.server_url, path),
            headers,
            body: Some(encoded),
            timeout: None,
            max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
        })?;
        parse_json_response(response, "Request failed with HTTP")
    }

    pub(crate) fn delete_json<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<T, MattermostError> {
        let mut headers = self.base_auth_headers();
        headers.push(("Accept".to_string(), "application/json".to_string()));
        let response = self.inner.transport.send(HttpRequest {
            method: HttpMethod::Delete,
            url: format!("{}{}", self.inner.server_url, path),
            headers,
            body: None,
            timeout: None,
            max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
        })?;
        parse_json_response(response, "Request failed with HTTP")
    }

    pub(crate) fn post_multipart_json<T: DeserializeOwned>(
        &self,
        path: &str,
        boundary: &str,
        body: Vec<u8>,
    ) -> Result<T, MattermostError> {
        let mut headers = self.base_auth_headers();
        headers.push(("Accept".to_string(), "application/json".to_string()));
        headers.push((
            "Content-Type".to_string(),
            format!("multipart/form-data; boundary={boundary}"),
        ));
        let response = self.inner.transport.send(HttpRequest {
            method: HttpMethod::Post,
            url: format!("{}{}", self.inner.server_url, path),
            headers,
            body: Some(body),
            timeout: None,
            max_response_bytes: Some(DEFAULT_JSON_MAX_BYTES),
        })?;
        parse_json_response(response, "Request failed with HTTP")
    }

    pub(crate) fn get_image(
        &self,
        path: &str,
        label: &str,
    ) -> Result<FetchedImage, MattermostError> {
        let response = self.inner.transport.send(HttpRequest {
            method: HttpMethod::Get,
            url: format!("{}{}", self.inner.server_url, path),
            headers: self.base_auth_headers(),
            body: None,
            timeout: None,
            max_response_bytes: None,
        })?;

        if !response.is_success() {
            let status = response.status;
            let message = format!("Failed to load {label} (HTTP {status})");
            return if status == 401 || status == 403 {
                Err(MattermostError::Unauthorized {
                    status: Some(status),
                    message,
                })
            } else {
                Err(MattermostError::HttpStatus { status, message })
            };
        }

        let content_type = response.content_type_mime();
        if response.body.is_empty() {
            return Err(MattermostError::Decode(format!("Empty {label} response")));
        }

        Ok(FetchedImage {
            bytes: response.body,
            content_type,
        })
    }
}

fn extract_auth_token_from_cookies(response: &HttpResponse) -> Option<String> {
    for raw in response.header_values("Set-Cookie") {
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some(token) = trimmed.strip_prefix("MMAUTHTOKEN=") {
                let token = token.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn parse_json_response<T: DeserializeOwned>(
    response: HttpResponse,
    status_prefix: &str,
) -> Result<T, MattermostError> {
    let status = response.status;
    let response_text = String::from_utf8(response.body)
        .map_err(|err| MattermostError::Decode(format!("Failed to read server response: {err}")))?;

    if (200..300).contains(&status) {
        serde_json::from_str::<T>(&response_text)
            .map_err(|err| MattermostError::Decode(format!("Unexpected server response: {err}")))
    } else {
        let message = serde_json::from_str::<ApiErrorBody>(&response_text)
            .ok()
            .map(|e| e.message)
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| format!("{status_prefix} {status}"));
        if status == 401 || status == 403 {
            Err(MattermostError::Unauthorized {
                status: Some(status),
                message,
            })
        } else {
            Err(MattermostError::HttpStatus { status, message })
        }
    }
}

pub(crate) fn validate_path_segment(label: &str, segment: &str) -> Result<(), MattermostError> {
    if segment.is_empty()
        || segment == "."
        || segment == ".."
        || segment
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '?' | '#') || c.is_whitespace() || c.is_control())
    {
        return Err(MattermostError::InvalidInput(format!(
            "Invalid {label} path segment."
        )));
    }
    Ok(())
}

pub(crate) fn percent_encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn multipart_boundary(prefix: &str) -> String {
    format!(
        "{prefix}{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    )
}

pub(crate) fn build_multipart_file_body(
    boundary: &str,
    channel_id: &str,
    filename: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let safe_name = filename.replace(['"', '\r', '\n'], "_");
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"channel_id\"\r\n\r\n{channel_id}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"{safe_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

pub(crate) fn build_profile_image_multipart_body(
    boundary: &str,
    filename: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let safe_name = filename.replace(['"', '\r', '\n'], "_");
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"{safe_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}
