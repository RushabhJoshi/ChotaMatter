use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use gpui_kit::Result;
use gpui_kit::http_client::{AsyncBody, HttpClient, Method, Request, Response, Url, http};
use gpui_kit::private::anyhow::anyhow;
use ureq::config::Config;

const REMOTE_IMAGE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REMOTE_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;

struct OneshotState<T> {
    result: Option<T>,
    waker: Option<Waker>,
}

struct OneshotFuture<T>(Arc<Mutex<OneshotState<T>>>);

impl<T> Future for OneshotFuture<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.0.lock().expect("oneshot mutex poisoned");
        if let Some(value) = state.result.take() {
            Poll::Ready(value)
        } else {
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

fn ready_future<T: Send + 'static>(value: T) -> Pin<Box<dyn Future<Output = T> + Send + 'static>> {
    Box::pin(std::future::ready(value))
}

fn validate_remote_request(uri: &str, method: &Method) -> Result<()> {
    if *method != Method::GET && *method != Method::HEAD {
        return Err(anyhow!(
            "Unsupported HTTP method for remote asset: {method}"
        ));
    }
    let parsed = Url::parse(uri).map_err(|err| anyhow!("Invalid remote asset URL: {err}"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(()),
        scheme => Err(anyhow!(
            "Rejected non-HTTP(S) remote asset scheme: {scheme}"
        )),
    }
}

/// Bridges GPUI's `HttpClient` trait to a pooled `ureq::Agent` for rendering
/// unauthenticated remote images (e.g. Markdown inline images and attachment
/// previews). Never attaches Mattermost session credentials.
pub struct UreqGpuiHttpClient {
    agent: ureq::Agent,
}

impl Default for UreqGpuiHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqGpuiHttpClient {
    pub fn new() -> Self {
        let agent = ureq::Agent::new_with_config(
            Config::builder()
                .http_status_as_error(false)
                .timeout_global(Some(REMOTE_IMAGE_TIMEOUT))
                .build(),
        );
        Self { agent }
    }
}

impl HttpClient for UreqGpuiHttpClient {
    fn user_agent(&self) -> Option<&http::HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        req: Request<AsyncBody>,
    ) -> Pin<Box<dyn Future<Output = Result<Response<AsyncBody>>> + Send + 'static>> {
        let method = req.method().clone();
        let uri = req.uri().to_string();
        if let Err(err) = validate_remote_request(&uri, &method) {
            return ready_future(Err(err));
        }

        let agent = self.agent.clone();
        let state = Arc::new(Mutex::new(OneshotState {
            result: None,
            waker: None,
        }));
        let tx = Arc::clone(&state);

        std::thread::spawn(move || {
            let outcome = fetch_remote(&agent, &method, &uri);
            let waker = {
                let mut guard = tx.lock().expect("oneshot mutex poisoned");
                guard.result = Some(outcome);
                guard.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        });

        Box::pin(OneshotFuture(state))
    }
}

fn fetch_remote(agent: &ureq::Agent, method: &Method, uri: &str) -> Result<Response<AsyncBody>> {
    let mut ureq_response = match *method {
        Method::GET => agent.get(uri).call(),
        Method::HEAD => agent.head(uri).call(),
        _ => return Err(anyhow!("Unsupported HTTP method: {method}")),
    }
    .map_err(|err| anyhow!("Remote image request failed: {err}"))?;

    let status = ureq_response.status().as_u16();
    let mut builder = Response::builder().status(status);
    for (name, value) in ureq_response.headers().iter() {
        if let Ok(val) = value.to_str() {
            builder = builder.header(name.as_str(), val);
        }
    }

    let body = if *method == Method::HEAD {
        AsyncBody::empty()
    } else {
        let bytes = ureq_response
            .body_mut()
            .with_config()
            .limit(MAX_REMOTE_RESPONSE_BYTES)
            .read_to_vec()
            .map_err(|err| anyhow!("Failed to read remote image body: {err}"))?;
        AsyncBody::from(bytes)
    };

    builder
        .body(body)
        .map_err(|err| anyhow!("Failed to build HTTP response: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_http_schemes_and_unsafe_methods() {
        assert!(validate_remote_request("https://example.com/img.png", &Method::GET).is_ok());
        assert!(validate_remote_request("http://example.com/img.png", &Method::HEAD).is_ok());
        assert!(validate_remote_request("file:///etc/passwd", &Method::GET).is_err());
        assert!(validate_remote_request("ftp://example.com/img.png", &Method::GET).is_err());
        assert!(validate_remote_request("data:image/png;base64,abc", &Method::GET).is_err());
        assert!(validate_remote_request("https://example.com/img.png", &Method::POST).is_err());
        assert!(validate_remote_request("https://example.com/img.png", &Method::DELETE).is_err());
    }
}
