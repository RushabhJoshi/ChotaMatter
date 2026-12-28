# Visible-Server Live Caches for Multi-Window Popouts

Supersedes `ADR-0001`'s active-only cache boundary once **Popout Windows** are active. Any **Server** that is currently visible — either active in the main window or backing at least one open **Popout Window** — retains live channel, timeline, thread, avatar, and file-preview caches and receives live WebSocket post updates. Signed-in **Servers** with no visible window continue to run only the lightweight background WebSocket, aggregate unread/mention sync, and minimal notification/navigation state introduced by `ADR-0001`.

## Considered Options

- **Active-server-only caches (`ADR-0001` unchanged)**: Keep heavy caches only for the main window's active **Server** and drop them on switch. Rejected because a **Popout Window** for **Server A** would freeze or go blank as soon as the user switches the main window to **Server B**.
- **Auto-close Popout Windows on Server switch**: Close **Server A**'s **Popout Windows** whenever switching the main window to **Server B**. Rejected because `mattermost/desktop` allows keeping **Popout Windows** open across **Server** switches, and silently destroying open windows breaks multi-server monitoring workflows.
- **Full in-memory caches for all signed-in Servers**: Rejected for the same reason as `ADR-0001` — memory usage would grow unboundedly with inactive **Servers**.

## Consequences

- Switching away from a **Server** that has no open **Popout Windows** still evicts its heavy timeline/avatar/file caches.
- Closing the last **Popout Window** for an inactive **Server** transitions that **Server** back to lightweight background-only state and evicts its heavy caches.
- Closing all **Popout Windows** on sign-out, clear-data, **Server** removal, or `401 Unauthorized` immediately frees their backing caches.
- Once Section 3.2 implements visible-server cache retention, `docs/adr/0001-multi-server-background-connections.md` can be deleted and `ADR-0002`'s reference updated to `ADR-0004`.
