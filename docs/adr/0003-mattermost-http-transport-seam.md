# Synchronous Mattermost HTTP Transport Seam

All Mattermost HTTP traffic (`login`, `restore_session`, `ServerProbe`, authenticated JSON, multipart uploads, and binary image fetches) crosses a single synchronous `HttpTransport` port behind `MattermostClient` and `ServerSession` (`crate::mattermost`). Production runs one shared pooled `UreqTransport` (`ureq` 3.6) on GPUI's `background_executor`; tests inject `InMemoryTransport`. `ureq` is confined strictly to `src/mattermost/transport.rs`, and `MattermostError` / `TransportError` (including structured `TlsFailureKind`) replaces both ad-hoc `String` errors and `RestoreSessionError`.

## Considered Options

- **Per-call `ureq::Agent` free functions**: Rejected because creating a fresh agent per request discards connection pooling/TLS reuse, prevents unit testing multi-step workflows without a live server, and leaves no single seam for upcoming Section 3.8 TLS/proxy/pre-auth configuration.
- **Async `reqwest` with a Tokio runtime**: Rejected because introducing a second async runtime alongside GPUI's native executor adds dependency weight and lifetime/`Send` ceremony without clear benefit over pooled synchronous `ureq` on `background_executor`.
- **Command-struct `execute(Op)` dispatch with speculative `TransportLayer` middleware**: Rejected because ~50 request structs add boilerplate and lose dot-autocomplete, and zero adapters currently need a middleware trait; `Arc<dyn HttpTransport>` already allows composing decorators when Sections 3.8 and 3.14 arrive.

## Consequences

- Upcoming Section 3.8 features (`CertificateStore`, client certificates, proxy/Basic auth, `X-Mattermost-Preauth-Secret`) and Section 3.14 features (logging, session attributes) plug into `UreqTransport` / `HttpTransport` without churning callers.
- Multi-step workflows (`login`, `restore_session`, `ServerProbe`, `fetch_initial_workspace`, `teams().sidebar()`, `me().deactivate_account()`, `me().patch_notify_props()`, `files().preview()`) are deterministically testable in-process via `InMemoryTransport`.
- `ServerSession` stores only immutable `{ transport, server_url, token, user_id }` (no mutable `MattermostUser` snapshot) so profile, timezone, and status edits never drift from UI state.
- Future Section 3.9 large streaming downloads may add a dedicated streaming method or port rather than buffering multi-hundred-MB payloads into `Vec<u8>`.
