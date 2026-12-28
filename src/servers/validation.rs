use super::config::ServerConfigEntry;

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
pub(crate) struct ParsedServerUrl {
    pub(crate) scheme: String,
    host_port: String,
    path: String,
}

impl ParsedServerUrl {
    pub(crate) fn with_scheme(&self, scheme: &str) -> String {
        if self.path.is_empty() {
            format!("{scheme}://{}", self.host_port)
        } else {
            format!("{scheme}://{}{}", self.host_port, self.path)
        }
    }

    pub(crate) fn host_and_subpath_key(&self) -> String {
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

pub fn is_safe_browser_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    parse_server_url(trimmed).is_some()
}

pub(crate) fn parse_server_url(raw: &str) -> Option<ParsedServerUrl> {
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

    let without_query = rest.split(['?', '#']).next().unwrap_or("");
    let (host_port, raw_path) = match without_query.find('/') {
        Some(idx) => (&without_query[..idx], &without_query[idx..]),
        None => (without_query, ""),
    };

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

pub(crate) fn find_duplicate_url<'a>(
    entries: &'a [ServerConfigEntry],
    candidate: &ParsedServerUrl,
    exclude_server_id: Option<&str>,
) -> Option<&'a ServerConfigEntry> {
    let target_key = candidate.host_and_subpath_key();
    entries.iter().find(|s| {
        if exclude_server_id.is_some_and(|id| id == s.id) {
            return false;
        }
        parse_server_url(&s.url).is_some_and(|parsed| parsed.host_and_subpath_key() == target_key)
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

pub fn validate_server_url_against_entries(
    input: &str,
    entries: &[ServerConfigEntry],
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
        if let Some(existing) = find_duplicate_url(entries, &current, exclude_server_id) {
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
                            find_duplicate_url(entries, &site_parsed, exclude_server_id)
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
