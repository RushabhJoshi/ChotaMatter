use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsFailureKind {
    UntrustedCertificate,
    ClientCertificateRequired,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    Tls {
        kind: TlsFailureKind,
        message: String,
    },
    Timeout(String),
    Network(String),
    BodyRead(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tls { message, .. } | Self::Timeout(message) | Self::Network(message) => {
                write!(f, "Network error: {message}")
            }
            Self::BodyRead(message) => write!(f, "Failed to read server response: {message}"),
        }
    }
}

impl std::error::Error for TransportError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MattermostError {
    /// HTTP 401/403 from the Server, or missing/empty session token.
    Unauthorized {
        status: Option<u16>,
        message: String,
    },
    /// Non-2xx HTTP response other than 401/403.
    HttpStatus { status: u16, message: String },
    /// DNS, TCP, TLS, timeout, or response-read failure from `HttpTransport`.
    Transport(TransportError),
    /// JSON decode failure or malformed/empty payload.
    Decode(String),
    /// Client-side input validation failure before issuing a network call.
    InvalidInput(String),
}

impl MattermostError {
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Unauthorized { .. })
    }

    pub fn tls_failure_kind(&self) -> Option<TlsFailureKind> {
        match self {
            Self::Transport(TransportError::Tls { kind, .. }) => Some(*kind),
            _ => None,
        }
    }

    pub(crate) fn missing_token() -> Self {
        Self::Unauthorized {
            status: None,
            message: "Missing session token.".to_string(),
        }
    }
}

impl From<TransportError> for MattermostError {
    fn from(err: TransportError) -> Self {
        Self::Transport(err)
    }
}

impl fmt::Display for MattermostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized { message, .. }
            | Self::HttpStatus { message, .. }
            | Self::Decode(message)
            | Self::InvalidInput(message) => f.write_str(message),
            Self::Transport(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for MattermostError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport(err) => Some(err),
            _ => None,
        }
    }
}
