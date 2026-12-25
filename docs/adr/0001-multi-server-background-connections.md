# Lightweight Background Connections for Inactive Servers

ChotaMatter supports multiple configured **Servers** simultaneously, and users expect live unread/mention badges in the **Server Switcher** plus desktop notifications from inactive **Servers**. We maintain a lightweight background WebSocket, aggregate unread/mention counters (synced via `GET /api/v4/users/me/teams/unread` and debounced on WebSocket events), minimal notification metadata, and lightweight navigation/draft state for every signed-in **Server**, while keeping heavy timeline, avatar, and file-preview caches scoped to the active **Server**.

## Considered Options

- **Active-only runtime**: Only the visible **Server** keeps an open WebSocket and state; switching tears down the old connection and loads the target **Server**. Rejected because inactive **Servers** cannot show live unread/mention badges in the **Server Switcher** or deliver desktop notifications.
- **Full in-memory state per Server**: Every signed-in **Server** keeps its full channel lists, message timelines, avatars, and media previews in memory. Rejected because memory usage scales unboundedly with the number of configured **Servers** and active channels.

## Consequences

- Startup restores `last_active_server` immediately for the UI and restores other signed-in **Servers** in the background without blocking launch.
- If an inactive **Server** returns `401 Unauthorized`, its invalid keyring token is cleared and its **Server Switcher** row shows a Session Expired indicator without interrupting the active **Server**.
- Desktop notifications include a `server_id` click target so activating a notification from an inactive **Server** switches the active **Server**, **Team**, channel, and optional thread.
