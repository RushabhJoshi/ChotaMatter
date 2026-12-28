# Sans-I/O Server Runtime with Continuous WebSockets

**Server Runtime** (`crate::servers`) is a single deep Sans-I/O state machine returning structured `RuntimeEffects` (`ws`, `tasks`, `timers`, `connection_timers`, `workspace`, `notifications`, `visible_ws_events`, `evict_caches`, `popouts`, `shell`, `warnings`) while owning `config.json` and an injected synchronous `CredentialStore` (`KeyringCredentialStore` in production, `InMemoryCredentialStore` in tests). `LoginApp` maintains one WebSocket handle map keyed by `ServerId` so switching between signed-in **Servers** promotes live background sessions immediately with zero WebSocket reconnects and routes all WebSocket events through **Server Runtime**.

## Considered Options

- **Async trait adapters inside Server Runtime**: Rejected because bridging GPUI's non-Tokio executor into async trait objects adds lifetime/`Send` ceremony and timer/network test fragility.
- **Direct GPUI `cx.spawn` orchestration in `LoginApp`**: Rejected because splitting `ServerRegistry` and `BackgroundServerRuntime` caused state mirroring, untestable race conditions, and redundant reconnects on switch.
- **Effect-returned disk and keyring persistence**: Rejected because making `config.json` and keyring updates asynchronous breaks atomic consistency between state, disk, and credentials on mutations and `401` eviction.

## Consequences

- Every `ADR-0004` invariant (startup restore ordering, zero-reconnect switch, instant promotion, stale generation fencing, inactive `401` eviction, cross-server notification navigation, visible-server visibility refcounting, live cache retention/WebSocket routing, and eviction) is deterministically testable in-process.
- Explicit mutations (`add`, `edit`, `remove`, `switch`, `sign_in`, `sign_out`, `401` eviction) perform small synchronous local disk/keyring writes.
