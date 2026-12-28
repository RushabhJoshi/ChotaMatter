use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

use crate::LoginApp;
use crate::servers::is_safe_browser_url;
use crate::zoom::rem;

pub const URL_PREVIEW_HEIGHT: f32 = 20.0;
pub const URL_PREVIEW_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SameServerRoute {
    Channel { team: String, name: String },
    Messages { team: String, identifier: String },
    Permalink { team: String, post_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkClassification {
    InternalRoute { url: String, route: SameServerRoute },
    InternalOther { url: String },
    External { url: String },
    Ignored,
}

impl LinkClassification {
    #[cfg(test)]
    pub fn should_show_url_preview(&self) -> bool {
        matches!(self, Self::External { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOpenMode {
    CurrentView,
    NewTab,
}

pub fn link_open_mode(
    is_middle_click: bool,
    control: bool,
    platform: bool,
    is_macos: bool,
) -> LinkOpenMode {
    let modifier_open = if is_macos { platform } else { control };
    if is_middle_click || modifier_open {
        LinkOpenMode::NewTab
    } else {
        LinkOpenMode::CurrentView
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedOriginAndPath {
    scheme: String,
    host: String,
    port: u16,
    path: String,
}

fn parse_origin_and_path(raw: &str) -> Option<ParsedOriginAndPath> {
    if !is_safe_browser_url(raw) {
        return None;
    }
    let trimmed = raw.trim();
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    let default_port = if scheme == "https" { 443 } else { 80 };

    let without_query = rest.split(['?', '#']).next().unwrap_or("");
    let (host_port, raw_path) = match without_query.find('/') {
        Some(idx) => (&without_query[..idx], &without_query[idx..]),
        None => (without_query, ""),
    };

    let (host, port) = if host_port.starts_with('[') {
        if let Some(end_bracket) = host_port.find(']') {
            let h = &host_port[..=end_bracket];
            let tail = &host_port[end_bracket + 1..];
            if tail.is_empty() {
                (h.to_ascii_lowercase(), default_port)
            } else if let Some(p_str) = tail.strip_prefix(':') {
                (h.to_ascii_lowercase(), p_str.parse::<u16>().ok()?)
            } else {
                return None;
            }
        } else {
            return None;
        }
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        (h.to_ascii_lowercase(), p_str.parse::<u16>().ok()?)
    } else {
        (host_port.to_ascii_lowercase(), default_port)
    };

    let normalized_path = raw_path.trim_end_matches('/').to_string();
    Some(ParsedOriginAndPath {
        scheme,
        host,
        port,
        path: normalized_path,
    })
}

fn parse_same_server_route(relative_path: &str) -> Option<SameServerRoute> {
    let trimmed = relative_path.trim_matches('/');
    let mut parts = trimmed.split('/').filter(|s| !s.is_empty());
    let team = parts.next()?;
    let section = parts.next()?;
    let target = parts.next()?;

    match section {
        "channels" => {
            if parts.next().is_some() {
                return None;
            }
            Some(SameServerRoute::Channel {
                team: team.to_string(),
                name: target.to_string(),
            })
        }
        "messages" => {
            if parts.next().is_some() {
                return None;
            }
            Some(SameServerRoute::Messages {
                team: team.to_string(),
                identifier: target.to_string(),
            })
        }
        "pl" => {
            if parts.next().is_some() {
                return None;
            }
            Some(SameServerRoute::Permalink {
                team: team.to_string(),
                post_id: target.to_string(),
            })
        }
        _ => None,
    }
}

fn has_invalid_url_chars(trimmed: &str) -> bool {
    trimmed.is_empty()
        || trimmed.len() > 2048
        || trimmed.contains('\0')
        || trimmed.to_ascii_lowercase().contains("%00")
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn classify_link(raw_url: &str, server_url: &str) -> LinkClassification {
    let trimmed = raw_url.trim();
    if has_invalid_url_chars(trimmed) {
        return LinkClassification::Ignored;
    }

    // Protocol-relative URLs (e.g. //evil.example) are ambiguous and not explicit http(s).
    if trimmed.starts_with("//") {
        return LinkClassification::Ignored;
    }

    // Resolve single-slash relative URLs against the active server.
    if trimmed.starts_with('/') {
        let Some(server) = parse_origin_and_path(server_url) else {
            return LinkClassification::Ignored;
        };
        let resolved = format!(
            "{}://{}{}{}",
            server.scheme,
            format_host_port(&server.scheme, &server.host, server.port),
            "",
            trimmed
        );
        let path_only = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
        let rel = if !server.path.is_empty() {
            if path_only == server.path {
                ""
            } else if let Some(stripped) = path_only.strip_prefix(&format!("{}/", server.path)) {
                stripped
            } else {
                path_only
            }
        } else {
            path_only
        };
        return match parse_same_server_route(rel) {
            Some(route) => LinkClassification::InternalRoute {
                url: resolved,
                route,
            },
            None => LinkClassification::InternalOther { url: resolved },
        };
    }

    if !is_safe_browser_url(trimmed) {
        return LinkClassification::Ignored;
    }

    let Some(target) = parse_origin_and_path(trimmed) else {
        return LinkClassification::Ignored;
    };

    if let Some(server) = parse_origin_and_path(server_url)
        && target.scheme == server.scheme
        && target.host == server.host
        && target.port == server.port
    {
        let rel = if server.path.is_empty() {
            Some(target.path.as_str())
        } else if target.path == server.path {
            Some("")
        } else {
            target.path.strip_prefix(&format!("{}/", server.path))
        };
        if let Some(relative_path) = rel {
            return match parse_same_server_route(relative_path) {
                Some(route) => LinkClassification::InternalRoute {
                    url: trimmed.to_string(),
                    route,
                },
                None => LinkClassification::InternalOther {
                    url: trimmed.to_string(),
                },
            };
        }
    }

    LinkClassification::External {
        url: trimmed.to_string(),
    }
}

fn format_host_port(scheme: &str, host: &str, port: u16) -> String {
    let is_default = (scheme == "https" && port == 443) || (scheme == "http" && port == 80);
    if is_default {
        host.to_string()
    } else {
        format!("{host}:{port}")
    }
}

#[derive(Debug, Default)]
pub struct UrlPreviewState {
    visible_url: Option<String>,
    timed_out_url: Option<String>,
    generation: u64,
}

impl UrlPreviewState {
    pub fn visible_url(&self) -> Option<&str> {
        self.visible_url.as_deref()
    }

    pub fn is_active(&self) -> bool {
        self.visible_url.is_some() || self.timed_out_url.is_some()
    }

    /// Processes a link hover event.
    ///
    /// Returns `Some(generation)` when a new external preview becomes visible and the caller
    /// should start a `URL_PREVIEW_TIMEOUT` timer for that generation.
    pub fn on_hover(&mut self, raw_url: &str, server_url: &str) -> Option<u64> {
        let classification = classify_link(raw_url, server_url);
        let LinkClassification::External { url } = classification else {
            // Same-server internal URLs and ignored schemes suppress the preview.
            self.clear();
            return None;
        };

        if self.timed_out_url.as_deref() == Some(url.as_str()) {
            return None;
        }
        if self.visible_url.as_deref() == Some(url.as_str()) {
            return None;
        }

        self.timed_out_url = None;
        self.visible_url = Some(url);
        self.generation = self.generation.wrapping_add(1);
        Some(self.generation)
    }

    /// Fires when the `10s` auto-hide timer elapses for `generation`.
    /// Returns `true` if the visible preview was cleared.
    pub fn on_timeout(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        let Some(url) = self.visible_url.take() else {
            return false;
        };
        self.timed_out_url = Some(url);
        true
    }

    /// Clears the preview on unhover, window blur, Tab switch, or server teardown.
    /// Returns `true` if the visible preview changed.
    pub fn clear(&mut self) -> bool {
        let was_visible = self.visible_url.take().is_some();
        self.timed_out_url = None;
        if was_visible {
            self.generation = self.generation.wrapping_add(1);
        }
        was_visible
    }
}

#[derive(Clone, Default)]
pub struct UrlHoverBridge {
    check_epoch: Arc<AtomicU64>,
    painted_epoch: Arc<AtomicU64>,
}

impl UrlHoverBridge {
    pub fn bump_check_epoch(&self) -> u64 {
        self.check_epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn current_check_epoch(&self) -> u64 {
        self.check_epoch.load(Ordering::Acquire)
    }

    pub fn mark_painted(&self) {
        let epoch = self.check_epoch.load(Ordering::Acquire);
        self.painted_epoch.store(epoch, Ordering::Release);
    }

    pub fn was_painted_for(&self, epoch: u64) -> bool {
        self.painted_epoch.load(Ordering::Acquire) >= epoch
    }
}

type HoverCallback = Arc<dyn Fn(&str, &mut Window, &mut App) + Send + Sync + 'static>;

pub fn create_link_hover_tooltip(
    url: SharedString,
    app_weak: WeakEntity<LoginApp>,
    bridge: UrlHoverBridge,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    create_link_hover_tooltip_with_handler(
        url,
        bridge,
        move |raw_url, window, cx| {
            let _ = app_weak.update(cx, |this, cx| {
                this.on_message_link_hover(raw_url, window, cx);
            });
        },
        window,
        cx,
    )
}

pub fn create_link_hover_tooltip_with_handler(
    url: SharedString,
    bridge: UrlHoverBridge,
    on_hover: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    _window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|_| LinkHoverNotifier {
        url,
        bridge,
        on_hover: Arc::new(on_hover),
    })
    .into()
}

struct LinkHoverNotifier {
    url: SharedString,
    bridge: UrlHoverBridge,
    on_hover: HoverCallback,
}

impl Render for LinkHoverNotifier {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        LinkHoverElement {
            url: self.url.clone(),
            bridge: self.bridge.clone(),
            on_hover: self.on_hover.clone(),
        }
    }
}

struct LinkHoverElement {
    url: SharedString,
    bridge: UrlHoverBridge,
    on_hover: HoverCallback,
}

impl Element for LinkHoverElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size = size(px(0.).into(), px(0.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Only runs when TextView's `check_visible_and_update` confirms the pointer is over this link.
        self.bridge.mark_painted();
        let url = self.url.clone();
        let on_hover = self.on_hover.clone();
        window.defer(cx, move |window, cx| {
            on_hover(url.as_ref(), window, cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

pub fn render_url_preview_overlay(url: &str, cx: &App) -> AnyElement {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .h(rem(URL_PREVIEW_HEIGHT))
        .max_w(relative(0.6))
        .px_2()
        .flex()
        .items_center()
        .rounded_tr(rem(4.))
        .border_t_1()
        .border_r_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .text_xs()
        .text_color(cx.theme().foreground)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(url.to_string())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        LinkClassification, LinkOpenMode, SameServerRoute, URL_PREVIEW_HEIGHT, URL_PREVIEW_TIMEOUT,
        UrlPreviewState, classify_link, link_open_mode,
    };

    const SERVER: &str = "https://mm.example.com";

    #[test]
    fn classifies_external_http_and_https_links_and_shows_preview() {
        let https = classify_link("https://example.org/docs?ref=1#top", SERVER);
        assert_eq!(
            https,
            LinkClassification::External {
                url: "https://example.org/docs?ref=1#top".to_string()
            }
        );
        assert!(https.should_show_url_preview());

        let http = classify_link("http://example.org/page", SERVER);
        assert_eq!(
            http,
            LinkClassification::External {
                url: "http://example.org/page".to_string()
            }
        );
        assert!(http.should_show_url_preview());
    }

    #[test]
    fn ignores_non_http_and_non_https_schemes_and_malformed_urls() {
        for raw in [
            "",
            "   ",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
            "mailto:user@example.com",
            "ftp://files.example.com/a",
            "mattermost://mm.example.com/team/channels/town-square",
            "//evil.example.com/path",
            "https://user:pass@example.com/path",
            "https://example.com/a\0b",
            "https://example.com/a%00b",
        ] {
            let res = classify_link(raw, SERVER);
            assert_eq!(
                res,
                LinkClassification::Ignored,
                "expected Ignored for {raw:?}"
            );
            assert!(!res.should_show_url_preview());
        }
    }

    #[test]
    fn parses_same_server_channel_messages_and_permalink_routes_and_suppresses_preview() {
        let channel = classify_link("https://mm.example.com/eng/channels/town-square/", SERVER);
        assert_eq!(
            channel,
            LinkClassification::InternalRoute {
                url: "https://mm.example.com/eng/channels/town-square/".to_string(),
                route: SameServerRoute::Channel {
                    team: "eng".to_string(),
                    name: "town-square".to_string(),
                },
            }
        );
        assert!(!channel.should_show_url_preview());

        let default_port = classify_link(
            "https://MM.EXAMPLE.COM:443/eng/channels/off-topic?x=1",
            SERVER,
        );
        assert_eq!(
            default_port,
            LinkClassification::InternalRoute {
                url: "https://MM.EXAMPLE.COM:443/eng/channels/off-topic?x=1".to_string(),
                route: SameServerRoute::Channel {
                    team: "eng".to_string(),
                    name: "off-topic".to_string(),
                },
            }
        );
        assert!(!default_port.should_show_url_preview());

        let messages = classify_link("https://mm.example.com/eng/messages/@alice", SERVER);
        assert_eq!(
            messages,
            LinkClassification::InternalRoute {
                url: "https://mm.example.com/eng/messages/@alice".to_string(),
                route: SameServerRoute::Messages {
                    team: "eng".to_string(),
                    identifier: "@alice".to_string(),
                },
            }
        );
        assert!(!messages.should_show_url_preview());

        let permalink = classify_link("https://mm.example.com/eng/pl/post12345", SERVER);
        assert_eq!(
            permalink,
            LinkClassification::InternalRoute {
                url: "https://mm.example.com/eng/pl/post12345".to_string(),
                route: SameServerRoute::Permalink {
                    team: "eng".to_string(),
                    post_id: "post12345".to_string(),
                },
            }
        );
        assert!(!permalink.should_show_url_preview());

        let relative = classify_link("/eng/pl/rel999", SERVER);
        assert_eq!(
            relative,
            LinkClassification::InternalRoute {
                url: "https://mm.example.com/eng/pl/rel999".to_string(),
                route: SameServerRoute::Permalink {
                    team: "eng".to_string(),
                    post_id: "rel999".to_string(),
                },
            }
        );
        assert!(!relative.should_show_url_preview());

        let other_internal = classify_link("https://mm.example.com/api/v4/files/file1", SERVER);
        assert_eq!(
            other_internal,
            LinkClassification::InternalOther {
                url: "https://mm.example.com/api/v4/files/file1".to_string(),
            }
        );
        assert!(!other_internal.should_show_url_preview());

        let extra_channel_segment =
            classify_link("https://mm.example.com/eng/channels/general/extra", SERVER);
        assert_eq!(
            extra_channel_segment,
            LinkClassification::InternalOther {
                url: "https://mm.example.com/eng/channels/general/extra".to_string(),
            }
        );
        assert!(!extra_channel_segment.should_show_url_preview());
    }

    #[test]
    fn handles_subpath_deployments_and_scheme_or_port_differences() {
        let subpath_server = "https://corp.example.com/mattermost";
        let inside = classify_link(
            "https://corp.example.com/mattermost/team-a/channels/general",
            subpath_server,
        );
        assert_eq!(
            inside,
            LinkClassification::InternalRoute {
                url: "https://corp.example.com/mattermost/team-a/channels/general".to_string(),
                route: SameServerRoute::Channel {
                    team: "team-a".to_string(),
                    name: "general".to_string(),
                },
            }
        );
        assert!(!inside.should_show_url_preview());

        let outside_subpath = classify_link("https://corp.example.com/other/page", subpath_server);
        assert!(matches!(
            outside_subpath,
            LinkClassification::External { .. }
        ));
        assert!(outside_subpath.should_show_url_preview());

        let scheme_mismatch = classify_link("http://mm.example.com/eng/channels/general", SERVER);
        assert!(matches!(
            scheme_mismatch,
            LinkClassification::External { .. }
        ));

        let port_mismatch =
            classify_link("https://mm.example.com:8443/eng/channels/general", SERVER);
        assert!(matches!(port_mismatch, LinkClassification::External { .. }));
    }

    #[test]
    fn computes_open_mode_for_click_modifiers_and_middle_button() {
        assert_eq!(
            link_open_mode(false, false, false, false),
            LinkOpenMode::CurrentView
        );
        assert_eq!(
            link_open_mode(true, false, false, false),
            LinkOpenMode::NewTab
        );
        assert_eq!(
            link_open_mode(false, true, false, false),
            LinkOpenMode::NewTab
        );
        assert_eq!(
            link_open_mode(false, false, true, true),
            LinkOpenMode::NewTab
        );
        assert_eq!(
            link_open_mode(false, true, false, true),
            LinkOpenMode::CurrentView
        );
        assert_eq!(
            link_open_mode(false, false, true, false),
            LinkOpenMode::CurrentView
        );
    }

    #[test]
    fn url_preview_state_suppresses_internal_clears_and_enforces_10s_timeout_generation() {
        assert_eq!(URL_PREVIEW_HEIGHT, 20.0);
        assert_eq!(URL_PREVIEW_TIMEOUT, Duration::from_secs(10));

        let mut preview = UrlPreviewState::default();
        assert_eq!(preview.visible_url(), None);

        // Hover external link -> shows and returns generation 1.
        let g1 = preview
            .on_hover("https://external.example/a", SERVER)
            .expect("external link should schedule timeout");
        assert_eq!(preview.visible_url(), Some("https://external.example/a"));

        // Re-hovering the exact same external link is a no-op.
        assert_eq!(preview.on_hover("https://external.example/a", SERVER), None);

        // Hovering a same-server internal link suppresses the overlay.
        assert_eq!(
            preview.on_hover("https://mm.example.com/eng/channels/town-square", SERVER),
            None
        );
        assert_eq!(preview.visible_url(), None);

        // Stale timeout from g1 does nothing.
        assert!(!preview.on_timeout(g1));

        // Hover external link again -> g2.
        let g2 = preview
            .on_hover("https://external.example/b", SERVER)
            .expect("new external hover should schedule timeout");
        assert_ne!(g1, g2);
        assert_eq!(preview.visible_url(), Some("https://external.example/b"));

        // Hovering a different external link -> g3; g2 timeout is ignored.
        let g3 = preview
            .on_hover("https://external.example/c", SERVER)
            .expect("switch to new external link should schedule timeout");
        assert!(!preview.on_timeout(g2));
        assert_eq!(preview.visible_url(), Some("https://external.example/c"));

        // Timeout for active g3 clears preview and prevents wiggle resurrection.
        assert!(preview.on_timeout(g3));
        assert_eq!(preview.visible_url(), None);
        assert!(preview.is_active());
        assert_eq!(preview.on_hover("https://external.example/c", SERVER), None);
        assert_eq!(preview.visible_url(), None);

        // After clear (unhover/blur/tab-switch), re-hovering shows the preview again.
        assert!(!preview.clear());
        assert!(!preview.is_active());
        let g4 = preview
            .on_hover("https://external.example/c", SERVER)
            .expect("re-hover after clear should show again");
        assert_eq!(preview.visible_url(), Some("https://external.example/c"));
        assert!(preview.clear());
        assert_eq!(preview.visible_url(), None);
        assert!(!preview.on_timeout(g4));
    }
}
