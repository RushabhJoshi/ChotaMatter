use std::fmt;
use std::time::Duration;

use ureq::config::Config;

use super::error::{TlsFailureKind, TransportError};

pub const DEFAULT_JSON_MAX_BYTES: usize = 50 * 1024 * 1024;
pub const DEFAULT_BINARY_MAX_BYTES: usize = 100 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub timeout: Option<Duration>,
    pub max_response_bytes: Option<usize>,
}

impl HttpRequest {
    #[cfg(test)]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn is_sensitive_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("cookie")
        || name.eq_ignore_ascii_case("proxy-authorization")
        || name.eq_ignore_ascii_case("x-mattermost-preauth-secret")
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted_headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(k, v)| {
                let display_val = if is_sensitive_header(k) {
                    "<redacted>"
                } else {
                    v.as_str()
                };
                (k.as_str(), display_val)
            })
            .collect();
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &redacted_headers)
            .field("body_len", &self.body.as_ref().map(|b| b.len()))
            .field("timeout", &self.timeout)
            .field("max_response_bytes", &self.max_response_bytes)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// Preserves duplicate header names (required for multi-value `Set-Cookie`).
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn content_type_mime(&self) -> Option<String> {
        self.header("content-type")
            .map(|s| s.split(';').next().unwrap_or(s).trim().to_ascii_lowercase())
    }
}

/// Single HTTP transport port at the module seam.
///
/// Contract: Non-2xx HTTP status codes MUST be returned as `Ok(HttpResponse { status, .. })`,
/// never `Err(TransportError)`. `Err` is reserved for wire, DNS, timeout, TLS, and body-read
/// failures.
pub trait HttpTransport: Send + Sync {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError>;
}

/// Production HTTP transport backed by one shared, pooled `ureq::Agent`.
#[derive(Clone)]
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqTransport {
    pub fn new() -> Self {
        let agent =
            ureq::Agent::new_with_config(Config::builder().http_status_as_error(false).build());
        Self { agent }
    }
}

fn classify_tls_failure(err_msg: &str) -> TlsFailureKind {
    let lower = err_msg.to_ascii_lowercase();
    if lower.contains("certificaterequired")
        || lower.contains("certificate required")
        || lower.contains("client cert")
        || lower.contains("client_cert")
        || lower.contains("err_ssl_client_auth_cert_needed")
    {
        return TlsFailureKind::ClientCertificateRequired;
    }
    if lower.contains("unknownissuer")
        || lower.contains("unknown issuer")
        || lower.contains("invalidcertificate")
        || lower.contains("invalid certificate")
        || lower.contains("expired")
        || lower.contains("notvalidyet")
        || lower.contains("self signed")
        || lower.contains("self-signed")
        || lower.contains("untrusted")
    {
        return TlsFailureKind::UntrustedCertificate;
    }
    TlsFailureKind::Other
}

fn map_ureq_error(err: ureq::Error) -> TransportError {
    let msg = err.to_string();
    match err {
        ureq::Error::Timeout(_) => TransportError::Timeout(msg),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) | ureq::Error::Pem(_) => TransportError::Tls {
            kind: classify_tls_failure(&msg),
            message: msg,
        },
        ureq::Error::BodyExceedsLimit(_) => TransportError::BodyRead(msg),
        _ => TransportError::Network(msg),
    }
}

fn map_body_read_error(err: ureq::Error) -> TransportError {
    let msg = err.to_string();
    match err {
        ureq::Error::Timeout(_) => TransportError::Timeout(msg),
        ureq::Error::BodyExceedsLimit(_) => TransportError::BodyRead(msg),
        _ => TransportError::BodyRead(msg),
    }
}

impl HttpTransport for UreqTransport {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut response = match request.method {
            HttpMethod::Get | HttpMethod::Delete => {
                let mut builder = match request.method {
                    HttpMethod::Get => self.agent.get(&request.url),
                    HttpMethod::Delete => self.agent.delete(&request.url),
                    _ => unreachable!(),
                };
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                if let Some(timeout) = request.timeout {
                    builder = builder.config().timeout_global(Some(timeout)).build();
                }
                builder.call().map_err(map_ureq_error)?
            }
            HttpMethod::Post | HttpMethod::Put => {
                let mut builder = match request.method {
                    HttpMethod::Post => self.agent.post(&request.url),
                    HttpMethod::Put => self.agent.put(&request.url),
                    _ => unreachable!(),
                };
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                if let Some(timeout) = request.timeout {
                    builder = builder.config().timeout_global(Some(timeout)).build();
                }
                match request.body {
                    Some(bytes) => builder.send(&bytes[..]).map_err(map_ureq_error)?,
                    None => builder.send_empty().map_err(map_ureq_error)?,
                }
            }
        };

        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| {
                v.to_str()
                    .ok()
                    .map(|val| (k.as_str().to_string(), val.to_string()))
            })
            .collect();
        let limit = request
            .max_response_bytes
            .unwrap_or(DEFAULT_BINARY_MAX_BYTES) as u64;
        let body = response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(map_body_read_error)?;

        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use serde::Serialize;

    use super::{HttpMethod, HttpRequest, HttpResponse, HttpTransport};
    use crate::mattermost::error::TransportError;

    type StubResult = Result<HttpResponse, TransportError>;
    type FallbackFn = Box<dyn Fn(&HttpRequest) -> StubResult + Send + Sync>;

    struct InMemoryState {
        routes: Vec<(HttpMethod, String, VecDeque<StubResult>)>,
        recorded: Vec<HttpRequest>,
        fallback: Option<FallbackFn>,
    }

    pub(crate) struct InMemoryTransport {
        state: Mutex<InMemoryState>,
    }

    impl Default for InMemoryTransport {
        fn default() -> Self {
            Self::new()
        }
    }

    impl InMemoryTransport {
        pub(crate) fn new() -> Self {
            Self {
                state: Mutex::new(InMemoryState {
                    routes: Vec::new(),
                    recorded: Vec::new(),
                    fallback: None,
                }),
            }
        }

        pub(crate) fn on_response(
            self,
            method: HttpMethod,
            path_or_url: impl Into<String>,
            response: HttpResponse,
        ) -> Self {
            self.on_sequence(method, path_or_url, vec![Ok(response)])
        }

        pub(crate) fn on_json<T: Serialize>(
            self,
            method: HttpMethod,
            path_or_url: impl Into<String>,
            status: u16,
            body: &T,
        ) -> Self {
            let bytes = serde_json::to_vec(body).expect("serialize test JSON");
            self.on_response(
                method,
                path_or_url,
                HttpResponse {
                    status,
                    headers: vec![("Content-Type".to_string(), "application/json".to_string())],
                    body: bytes,
                },
            )
        }

        pub(crate) fn on_error(
            self,
            method: HttpMethod,
            path_or_url: impl Into<String>,
            err: TransportError,
        ) -> Self {
            self.on_sequence(method, path_or_url, vec![Err(err)])
        }

        pub(crate) fn on_sequence(
            self,
            method: HttpMethod,
            path_or_url: impl Into<String>,
            results: Vec<StubResult>,
        ) -> Self {
            let key = path_or_url.into();
            let mut state = self.state.lock().expect("lock InMemoryTransport");
            if let Some((_, _, queue)) = state
                .routes
                .iter_mut()
                .find(|(m, p, _)| *m == method && *p == key)
            {
                queue.extend(results);
            } else {
                state.routes.push((method, key, VecDeque::from(results)));
            }
            drop(state);
            self
        }

        pub(crate) fn with_fallback(
            self,
            f: impl Fn(&HttpRequest) -> StubResult + Send + Sync + 'static,
        ) -> Self {
            self.state.lock().expect("lock InMemoryTransport").fallback = Some(Box::new(f));
            self
        }

        pub(crate) fn requests(&self) -> Vec<HttpRequest> {
            self.state
                .lock()
                .expect("lock InMemoryTransport")
                .recorded
                .clone()
        }

        #[allow(dead_code)]
        pub(crate) fn take_requests(&self) -> Vec<HttpRequest> {
            std::mem::take(&mut self.state.lock().expect("lock InMemoryTransport").recorded)
        }
    }

    fn matches_route(url: &str, pattern: &str) -> bool {
        if url == pattern {
            return true;
        }
        if let Some((_, rest)) = url.split_once("://")
            && let Some(idx) = rest.find('/')
        {
            return &rest[idx..] == pattern;
        }
        false
    }

    impl HttpTransport for InMemoryTransport {
        fn send(&self, request: HttpRequest) -> StubResult {
            let mut state = self.state.lock().expect("lock InMemoryTransport");
            state.recorded.push(request.clone());
            if let Some((_, _, queue)) = state.routes.iter_mut().find(|(m, p, q)| {
                *m == request.method && matches_route(&request.url, p) && !q.is_empty()
            }) {
                if queue.len() > 1 {
                    return queue.pop_front().expect("checked non-empty");
                }
                return queue.front().cloned().expect("checked non-empty");
            }
            if let Some(fallback) = state.fallback.as_ref() {
                return fallback(&request);
            }
            panic!(
                "InMemoryTransport received unstubbed request: {:?} {}",
                request.method, request.url
            );
        }
    }

    impl HttpResponse {
        pub(crate) fn status(status: u16) -> Self {
            Self {
                status,
                headers: Vec::new(),
                body: Vec::new(),
            }
        }

        pub(crate) fn with_header(
            mut self,
            name: impl Into<String>,
            value: impl Into<String>,
        ) -> Self {
            self.headers.push((name.into(), value.into()));
            self
        }

        pub(crate) fn with_body(mut self, body: impl Into<Vec<u8>>) -> Self {
            self.body = body.into();
            self
        }
    }
}
