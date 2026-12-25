# Mattermost Multi-Server & Workspace Management — Primary-Source Research

**Pinned Upstream Revisions**
- **`mattermost/desktop`** (default branch `master`): `79e97729ec0c59a02f538cd9648cede76db84e5a`
- **`mattermost/mattermost`** (default branch `master`): `c04cbd5d33c04daac7c733f997586e9df5b7b07f`

**Local Repository Baseline**
- **Repository**: `RushabhJoshi/ChotaMatter` (`/home/indianic/Projects/matter_most`)

---

## 1. Architectural Boundary (`mattermost/desktop` vs `mattermost/mattermost` vs ChotaMatter)

Official **Mattermost Desktop** (`mattermost/desktop`) is an **Electron desktop-shell wrapper** that hosts one or more Mattermost server workspaces in embedded `WebContentsView` instances inside a `BrowserWindow`. In this architecture:

- **`mattermost/desktop`** owns:
  - Server registry, ordering, and `config.json` persistence (`ServerManager`, `Config`).
  - Onboarding and server management modals (`WelcomeScreen`, `ConfigureServer`, `NewServerModal`, `RemoveServerModal`).
  - Top-bar server switcher chrome (`ServerDropdownButton`, `ServerDropdownView`), keyboard shortcuts, and tray menu entries.
  - Pre-load server reachability, URL normalization/validation, `SiteURL` reconciliation, and minimum server version gating (`ServerInfo`, `IncompatibleErrorView`).
  - Credential/pre-auth/client-cert storage (`SecureStorage`, `PreAuthManager`), Electron session/origin data clearing (`clearDataForServer`, `clearAllData`), and tracking per-server login state via `TAB_LOGIN_CHANGED`.
- **`mattermost/mattermost`** owns:
  - The server REST API endpoints queried by `ServerInfo` (`GET /api/v4/system/ping`, `GET /api/v4/config/client?format=old`, `GET /api/v4/plugins/webapp`, `GET /api/v4/license/client?format=old`).
  - The in-tab authentication UI, session cookies (`MMAUTHTOKEN`, `MMUSERID`, `MMCSRF`), and user-initiated logout (`POST /api/v4/users/logout`), which calls `window.desktopAPI.onLogout()` (`TAB_LOGIN_CHANGED = false`) at the IPC boundary (`mattermost/desktop: src/app/preload/externalAPI.ts#L85-L86`).

**Native Rust / GPUI Boundary (ChotaMatter)**:
ChotaMatter is a native Rust + GPUI Kit desktop client without Electron or embedded Chromium views. Consequently:
- **Electron/WebView-only mechanics**—such as `WebContentsView` bounds/focus (`ServerDropdownView`), Chromium `net.request` / `session.fromPartition('server-validation')`, `session.defaultSession.clearData({origins})`, `allowNTLMCredentialsForDomains`, and `mattermost-desktop://` modal `BrowserWindow`s—do **not** transfer literally.
- **Native-applicable behavior**—server registry & persistence, active/last-active server tracking, URL validation & `SiteURL` reconciliation, version compatibility gating, top-bar server switcher & keyboard shortcuts, per-server unread/mention aggregation, and per-server OS keyring token & state isolation—must be implemented natively in Rust/GPUI.

---

## 2. Multi-Server Configuration, CRUD, Ordering & Last-Active Server

### 2.1 Server Data Model (`MattermostServer` & `types/config.ts`)

- **Runtime Model** (`mattermost/desktop: src/common/servers/MattermostServer.ts#L12-L51`):
  - `id: string` — generated via `uuid()` (`v4`) at construction (`MattermostServer.ts#L13`, `#L23`).
  - `name: string` — display name (`MattermostServer.ts#L14`, `#L25`).
  - `url: URL` — parsed `URL` object via `parseURL()` (`MattermostServer.ts#L15`, `#L34-L40`).
  - `isPredefined: boolean` — `true` for build-time or GPO/MDM policy servers (`MattermostServer.ts#L16`, `#L28`).
  - `initialLoadURL?: URL` — optional deep-link/magic-link initial target URL (`MattermostServer.ts#L17`, `#L29`).
  - `isLoggedIn: boolean` — runtime auth state initialized to `false` (`MattermostServer.ts#L18`, `#L30`).
  - `preAuthSecret?: string` — runtime pre-auth secret (`MattermostServer.ts#L19`, `#L31`).
  - `theme?: Theme` — runtime per-server theme synced from the web app (`MattermostServer.ts#L20`).
  - `toUniqueServer()` (`MattermostServer.ts#L42-L50`) serializes `{name, url: url.toString(), id, isPredefined, isLoggedIn}` as `UniqueServer` (`mattermost/desktop: src/types/config.ts#L19-L23`).
- **Config Persistence Types** (`mattermost/desktop: src/types/config.ts#L4-L17`):
  - `Server`: `{name: string; url: string}`.
  - `ConfigServer`: `Server & {order: number; isPredefined?: boolean}`.

### 2.2 `config.json` Schema, Defaults, Migrations & Policy Precedence

- **Current Schema (`ConfigV4`)** (`mattermost/desktop: src/types/config.ts#L34-L71`, `src/common/config/defaultPreferences.ts#L32-L61`):
  - `version: 4` (`defaultPreferences.ts#L33`).
  - `servers: ConfigServer[]` (default `[]`, `defaultPreferences.ts#L34`).
  - `lastActiveServer?: number` — **0-based index** into ordered servers (default `0`, `defaultPreferences.ts#L50`).
  - `viewLimit?: number` (default `15`, `defaultPreferences.ts#L57`; raised to `Math.max(viewLimit, servers.length)` in `Config.setServers`, `src/common/config/index.ts#L119`).
- **Schema Upgrade Chain** (`mattermost/desktop: src/common/config/upgradePreferences.ts#L13-L84`):
  - `V0 -> V1`: wraps single `url` into `teams: [{name: 'Primary server', url}]` (`#L13-L20`).
  - `V1 -> V2`: adds `order: index` to `teams` (`#L22-L32`).
  - `V2 -> V3`: adds `tabs: [{name: 'channels', order: 0, isOpen: true}]` and `lastActiveTeam: 0` (`#L34-L53`).
  - `V3 -> V4`: renames `teams` -> `servers` (`{name, url, order}`), `lastActiveTeam` -> `lastActiveServer`, sets `viewLimit: 15`, `themeSyncing: true` (`#L55-L69`).
- **Item Migrations** (`mattermost/desktop: src/common/config/migrationPreferences.ts#L10-L27`): tracks one-time flags (`updateTrayIconWin32`, `enableMetrics`) in `migrationInfoPath`.
- **Config Layering & Enterprise Policy** (`mattermost/desktop: src/common/config/index.ts#L384-L408`):
  - Precedence (later overrides earlier): `defaultPreferences` < `localConfigData` (`config.json`) < `buildConfig` < `policyConfigData` (Windows Registry GPO / macOS CFPrefs).
  - `servers` and `defaultServers` are stripped from `combinedData` so servers are accessed solely through `ServerManager` (`src/common/config/index.ts#L401-L403`).
  - **Build Config** (`mattermost/desktop: src/common/config/buildConfig.ts#L26-L51`): defines `defaultServers?: Server[]` and `enableServerManagement: boolean` (default `true`).
  - **Policy Config Loader** (`mattermost/desktop: src/common/config/policyConfigLoader.ts#L14-L163`):
    - Windows Registry (`SOFTWARE\Policies\Mattermost` across `HKLM` and `HKCU`, `#L14-L15`, `#L65-L68`, `#L129-L141`): reads `DefaultServerList`, `EnableServerManagement`, `EnableAutoUpdater`, `TrustedEmbeddedMediaOrigins`.
    - macOS CFPrefs (`#L70-L73`, `#L134-L135`, `#L155-L162`): reads the same keys.
    - `Config.onLoadRegistry` (`src/common/config/index.ts#L270-L280`) appends policy servers to `_predefinedServers` with `isPredefined: true`.

### 2.3 `ServerManager` Lifecycle: Init, CRUD, Ordering & Fallback

- **Initialization (`ServerManager.init`)** (`mattermost/desktop: src/common/servers/serverManager.ts#L307-L362`):
  1. Clears `servers`, `remoteInfo`, `serverOrder`, `currentServerId` (`#L308-L311`).
  2. Collects `unorderedPredefinedServers` from `Config.predefinedServers` not yet present in `Config.localServers` (`#L317-L319`).
  3. If `Config.enableServerManagement` is `true`, includes non-predefined `Config.localServers` (`#L323-L325`).
  4. Re-hydrates predefined entries from `Config.localServers` that still match `Config.predefinedServers` by URL, updating their `name` from `predefinedServer.name`, then sorts `restOfServers` by `a.order - b.order` (`#L326-L342`).
  5. Deduplicates by `server.url.toString()`, giving priority to `isPredefined` (`filterOutDuplicateServers`, `#L351`, `#L364-L372`).
  6. Restores `currentServerId` using `Config.lastActiveServer ?? 0` clamped to `initialServers.length - 1` (`#L355-L358`), adds each server, and persists (`#L360-L361`).
- **Add (`addServer`)** (`serverManager.ts#L88-L94`, `#L123-L139`):
  - Generates a unique UUID (`createServer`, `#L115-L121`), appends to `serverOrder`, sets `currentServerId = newServer.id`, persists to `config.json`, and emits `SERVER_ADDED` `(newServer.id, true)`.
- **Edit (`editServer`)** (`serverManager.ts#L141-L171`):
  - Refuses edits when `existingServer.isPredefined` is `true` (`#L150-L153`).
  - Compares normalized URL and name; persists changes and emits `SERVER_URL_CHANGED` and/or `SERVER_NAME_CHANGED` (`#L155-L170`).
- **Reorder (`updateServerOrder`)** (`serverManager.ts#L220-L228`):
  - Updates `this.serverOrder`, persists (`Config.setServers`), and emits `SERVER_ORDER_UPDATED`.
- **Switch (`updateCurrentServer`)** (`serverManager.ts#L231-L243`):
  - No-ops if `this.currentServerId === serverId`; otherwise updates `currentServerId`, emits `SERVER_SWITCHED`, and persists `lastActiveServer` index (`#L382`).
- **Remove & Active-Server Fallback (`removeServer`)** (`serverManager.ts#L245-L275`):
  - If removing `this.currentServerId`, computes `nextServer` from `orderedServers`: `orderedServers[currentIndex - 1]?.id || orderedServers[currentIndex + 1]?.id || orderedServers[0]?.id` (`#L254-L258`).
  - Deletes from `serverOrder`, `remoteInfo`, and `servers` (`#L260-L265`).
  - If `nextServer` exists (and is not the removed server—note when removing the last server, `nextServer` is `orderedServers[0]?.id`, which was the removed server, or `undefined` if empty; `currentServerId` is updated before/after deletion), calls `updateCurrentServer(nextServer, persist)` (`#L267-L269`), then emits `SERVER_REMOVED` `(server)` and persists (`#L271-L274`).
- **Reload (`reloadServer`)** (`serverManager.ts#L277-L305`):
  - Removes and re-adds the server in memory (`persist = false`), restores `currentServerId` if it was current, restores `originalIndex` in `serverOrder`, and persists once.

### 2.4 IPC Channels & Events (`ServerManager`, `ServerHub`, `communication.ts`)

- **Events emitted by `ServerManager`** (`mattermost/desktop: src/common/communication.ts#L206-L213`, `#L263`):
  - `SERVER_ADDED`, `SERVER_REMOVED`, `SERVER_URL_CHANGED`, `SERVER_NAME_CHANGED`, `SERVER_SWITCHED`, `SERVER_LOGGED_IN_CHANGED`, `SERVER_ORDER_UPDATED`, `SERVER_PRE_AUTH_SECRET_CHANGED`, `SERVER_THEME_CHANGED`.
- **IPC channels wired in `ServerHub`** (`mattermost/desktop: src/app/serverHub.ts#L46-L65`):
  - Modals: `SHOW_NEW_SERVER_MODAL`, `SHOW_EDIT_SERVER_MODAL`, `SHOW_REMOVE_SERVER_MODAL`.
  - CRUD / Query: `VALIDATE_SERVER_URL` (`handle`), `GET_ORDERED_SERVERS` (`handle`), `UPDATE_SERVER_ORDER` (`on`), `GET_LAST_ACTIVE` (`handle`), `GET_UNIQUE_SERVERS_WITH_PERMISSIONS` (`handle`), `ADD_SERVER` (`on`), `EDIT_SERVER` (`on`), `REMOVE_SERVER` (`on`), `GET_CURRENT_SERVER` (`handle`).
  - On `SERVER_SWITCHED`: emits `TOGGLE_SECURE_INPUT` (`false`) and `UPDATE_SHORTCUT_MENU` (`serverHub.ts#L74-L77`).
  - On `SERVER_ADDED`: closes `WELCOME_SCREEN_MODAL` and updates NTLM auth allowlist (`serverHub.ts#L67-L71`).

---

## 3. Welcome Screen, Server Hub & URL Validation Onboarding

### 3.1 Welcome Screen Carousel & Transition (`WelcomeScreen.tsx` & `welcomeScreen.tsx`)

- **Modal Wrapper** (`mattermost/desktop: src/renderer/modals/welcomeScreen/welcomeScreen.tsx#L23-L68`):
  - Fetches `{prefillURL}` via `window.desktop.modals.getModalInfo()`. If `prefillURL` is present (e.g., deep link on cold start), skips the carousel (`setGetStarted(true)`) and opens `<ConfigureServer/>` directly (`#L33-L39`).
  - Tracks responsive `mobileView` (`window.innerWidth < 1200`, `#L15`, `#L28-L30`).
- **Carousel Slides** (`mattermost/desktop: src/renderer/components/WelcomeScreen/WelcomeScreen.tsx#L36-L110`, `WelcomeScreenSlide.tsx#L16-L40`):
  - 4 slides rendered inside `<Carousel/>`:
    1. `welcome`: *"Welcome"* / *"Mattermost is a sovereign collaboration platform built for operational environments and uncompromising security."* (`main: true`).
    2. `Collaborate in real-time`: *"Collaborate in real time"* / *"Coordinate across teams with persistent mission channels, secure file sharing, and automated workflows."*
    3. `calls`: *"Start secure calls instantly"* / *"Seamlessly move from chat to audio calls and screen sharing without switching tools or losing context."*
    4. `integrate`: *"Integrate with your systems"* / *"Centralize data feeds, automate alerts, and integrate custom tooling directly into your operational hub."*
  - Clicking *"Get started"* (`#getStartedWelcomeScreen`) sets `outToLeft` transition and invokes `onGetStarted()` after `MODAL_TRANSITION_TIMEOUT` (`400ms`, `src/common/utils/constants.ts#L10`, `WelcomeScreen.tsx#L112-L118`).

### 3.2 `ConfigureServer`, `NewServerModal`, `EditServer`, and `RemoveServer` Modals

- **`ConfigureServer`** (`mattermost/desktop: src/renderer/components/ConfigureServer/ConfigureServer.tsx#L34-L250+`):
  - Used in the Welcome Screen flow (`onConnect` calls `window.desktop.modals.finishModal(data)` in `welcomeScreen.tsx#L17-L19`).
  - Auto-validates `prefillURL` on mount (`#L76-L78`) and debounces URL changes before calling `window.desktop.validateServerURL(url)`.
  - Automatically triggers `connect()` if `validationResult.status === URLValidationStatus.MagicLink` (`#L85-L90`, `#L123-L125`).
  - Auto-fills server display `name` from `validationResult.serverName` if the user hasn't typed one (`#L112-L116`).
- **`NewServerModal`** (`mattermost/desktop: src/renderer/components/NewServerModal/NewServerModal.tsx#L46-L450+`):
  - Shared by `newServer.tsx` (`editMode={false}`, `unremoveable={!ServerManager.hasServers()}`, `serverHub.ts#L103-L110`) and `editServer.tsx` (`editMode={true}`, passing `server` and `permissions`, `serverHub.ts#L149-L157`).
  - Debounces `validateServerURL` by `1000ms` (`NewServerModal.tsx#L134-L155`).
  - Auto-saves if `URLValidationStatus.MagicLink` is returned in add mode (`#L150-L152`).
  - When `editMode && server.isPredefined`, hides the URL and Name inputs (`#L402-L444`) and only allows editing per-server permissions (`#L307-L312`, `#L445+`).
- **`RemoveServerModal`** (`mattermost/desktop: src/renderer/components/RemoveServerModal.tsx#L17-L44`, `src/renderer/modals/removeServer/removeServer.tsx#L22-L39`):
  - Confirmation dialog: *"This will remove the server from your Desktop App but will not delete any of its data. You can add the server back at any time."* Returns `true`/`false` to `ServerHub.showRemoveServerModal`, which calls `ServerManager.removeServer(server.id)` (`serverHub.ts#L198-L201`).

### 3.3 URL Validation Pipeline (`ServerHub.handleServerURLValidation`)

Implemented in `mattermost/desktop: src/app/serverHub.ts#L214-L485` using helpers in `src/common/utils/url.ts#L10-L62`:

1. **Missing check** (`serverHub.ts#L224-L227`): Empty `url` -> `{status: URLValidationStatus.Missing}` (`"URL is required."`).
2. **Protocol & format normalization** (`serverHub.ts#L229-L253`):
   - `isValidURL` requires `http:` or `https:`, `parseURL` (rejects `> MAX_URL_LENGTH` and null bytes `\0` / `%00`, collapses duplicate slashes, `url.ts#L11-L27`), and `isServerHostname` (disallows leading `.`, `,`, `;`, `*`, whitespace, `url.ts#L42-L48`).
   - Non-HTTP(S) URIs (`isValidURI(url) && !url.toLowerCase().startsWith('http')`) are rewritten to `https://` (`#L238-L240`).
   - Bare hostnames (not starting with `http://` or `https://`) have `https://` prepended (`#L241-L245`).
   - If `parseURL(httpUrl)` still fails -> `{status: URLValidationStatus.Invalid}` (`"URL is not formatted correctly."`).
3. **HTTPS upgrade & duplicate check** (`serverHub.ts#L259-L275`):
   - Upgrades `http:` to `https:` as `secureURL` (`#L260-L264`).
   - Checks `ServerManager.lookupServerByURL(secureURL, true)` (`ignoreScheme = true`, `#L267-L275`). If a different server (`existingServer.id !== currentId`) matches host and subpath, returns `{status: URLValidationStatus.URLExists, existingServerName, validatedURL}`.
4. **Remote reachability & auth probing (`testRemoteServer`)** (`serverHub.ts#L278-L374`, `#L472-L485`):
   - Uses an isolated Electron partition `session.fromPartition('server-validation')`.
   - Calls `serverInfo.pingServer(...)` (`GET /api/v4/system/ping`) first, then `serverInfo.fetchConfigData(...)` (`GET /api/v4/config/client?format=old`).
   - Tries `secureURL` (HTTPS) first; if it fails, falls back to `insecureURL` (HTTP) (`#L285-L304`).
   - Inspects `ErrorReason` (`src/main/server/serverAPI.ts#L68-L85`):
     - `403` with `x-reject-reason` containing `pre-auth` -> `URLValidationStatus.PreAuthRequired` (`#L353-L358`).
     - `401` with `www-authenticate` containing `Basic` -> `URLValidationStatus.BasicAuthRequired` (`#L360-L366`).
     - `ERR_SSL_CLIENT_AUTH_CERT_NEEDED` -> `URLValidationStatus.ClientCertRequired` (`#L369-L374`).
5. **Path backtracking & `NotMattermost` fallback** (`serverHub.ts#L379-L399`):
   - If `remoteInfo` is still missing and `parsedURL.pathname !== '/'`, recursively strips the last path segment (`substring(0, lastIndexOf('/'))`) and re-validates while preserving `originalURL` (`#L384-L392`).
   - At root `/`, returns `{status: URLValidationStatus.NotMattermost, validatedURL}` with trailing slash stripped (`#L395-L398`).
6. **Site Name derivation & HTTP warning** (`serverHub.ts#L401-L412`):
   - `remoteServerName = remoteInfo.siteName === 'Mattermost' ? remoteURL.host.split('.')[0] : remoteInfo.siteName` (`#L401`).
   - If only HTTP succeeded (`remoteURL.protocol === 'http:'`) -> `{status: URLValidationStatus.Insecure, serverVersion, serverName, validatedURL}` (`#L404-L412`).
7. **Canonical `SiteURL` reconciliation & Magic Link detection** (`serverHub.ts#L415-L463`):
   - If `remoteInfo.siteURL` is valid and differs from `remoteURL`:
     - Checks `ServerManager.lookupServerByURL(parsedSiteURL, true)` for duplicates -> `URLValidationStatus.URLExists` (`#L420-L428`).
     - Probes `parsedSiteURL` via `testRemoteServer(parsedSiteURL)`:
       - Unreachable -> `URLValidationStatus.URLNotMatched` (`#L431-L440`).
       - Reachable -> `URLValidationStatus.URLUpdated` with `validatedURL: parsedSiteURL.toString()` (`#L443-L449`).
   - If `isMagicLinkUrl(remoteURL, parsedURL)` (`/login/one_time_link/`, `url.ts#L121`) -> `URLValidationStatus.MagicLink` (`#L454-L457`); otherwise `URLValidationStatus.OK` (`#L453-L463`).

---

## 4. Server Switcher Dropdown, Top Bar & Keyboard Shortcuts

### 4.1 Top-Bar Button (`ServerDropdownButton.tsx` & `MainPage.tsx`)

- **Component** (`mattermost/desktop: src/renderer/components/ServerDropdownButton/ServerDropdownButton.tsx#L21-L99`):
  - Rendered in `MainPage.tsx#L521-L534` when `activeServer` is present.
  - Displays server icon, `activeServerName` (or *"No servers configured"*), and chevron.
  - **Badge aggregation** (`MainPage.tsx#L483-L496`, `ServerDropdownButton.tsx#L41-L67`):
    - **Other-server indicator** (`badgeDiv` over the server icon): priority `hasPendingModals` (excluding active server) > `totalMentionCount > 0` (sum of `mentionsPerServer` excluding active server) > `hasUnreads` (any `unreadsPerServer` excluding active server).
    - **Active-server indicator** (`currentServerBadgeDiv`): shows numeric `currentMentions` badge or `unreads` dot.
  - Clicking toggles `window.desktop.openServersDropdown(buttonLeftX)` / `closeServersDropdown()` (`ServerDropdownButton.tsx#L31-L39`).

### 4.2 Dropdown Overlay (`ServerDropdownView` & `dropdown.tsx`)

- **Main-Process Overlay Controller** (`mattermost/desktop: src/app/mainWindow/serverDropdownView.ts#L43-L194`):
  - Hosts a dedicated `WebContentsView` loading `mattermost-desktop://renderer/dropdown.html` (`#L86-L98`).
  - Pushes `UPDATE_SERVERS_DROPDOWN` with `(servers, windowBounds, currentServerId, Config.enableServerManagement, AppState.getExpired(), AppState.getMentionsPerServer(), AppState.getUnreadsPerServer(), ModalManager.isModalDisplayed(), AppState.getPendingModals())` (`#L100-L119`).
  - Sizes itself dynamically via `RECEIVE_DROPDOWN_MENU_SIZE` anchored at `(buttonX ?? THREE_DOT_MENU_WIDTH) - MENU_SHADOW_WIDTH, TAB_BAR_HEIGHT - MENU_SHADOW_WIDTH` (`#L165-L189`).
- **Renderer Dropdown (`ServerDropdown`)** (`mattermost/desktop: src/renderer/dropdown.tsx#L48-L394`):
  - **Header**: `"Servers"` + shortcut hint (`⌃⌘S` on macOS, `Ctrl + Shift + S` on Windows/Linux, `#L253-L263`).
  - **Per-Server Row** (`#L280-L366`):
    - Active server shows `icon-check` and `.active` class; inactive shows `icon-server-variant` (`#L321-L340`).
    - **Per-server badge priority** (`#L287-L310`): `hasPendingModal` (`icon-alert-outline`) > `sessionExpired` (`icon-alert-circle-outline`) > `mentionCount > 0` (capped at `'99+'`) > `hasUnreads` (dot).
    - **Drag-and-drop reordering**: `react-beautiful-dnd` (`<DragDropContext>`, `<Droppable isDropDisabled={!enableServerManagement}>`, `<Draggable>`), locking drag transform to Y-axis (`getStyle`, `#L38-L47`) and persisting via `window.desktop.updateServerOrder(...)` (`#L124-L142`).
    - **Inline Edit & Remove actions** (`#L343-L358`):
      - Edit button (`icon-pencil-outline`): shown when `!isModalOpen`, calls `showEditServerModal(server.id)`.
      - Remove button (`icon-trash-can-outline`): shown when `!server.isPredefined && !isModalOpen`, calls `showRemoveServerModal(server.id)`.
  - **"Add a server" button** (`#L374-L389`): shown only when `enableServerManagement` is `true`; disabled when `isModalOpen`.
  - **Dropdown keyboard navigation** (`#L182-L207`): `ArrowDown`, `ArrowUp`, `Escape` (closes menu), and digit keys `1`–`9` (focuses server item by index).

### 4.3 Application Menu & System Tray Shortcuts (`window.ts` & `tray.ts`)

- **Window Menu** (`mattermost/desktop: src/app/menus/appMenu/window.ts#L29-L61`):
  - **Show Servers**: `Cmd+Ctrl+S` (macOS) / `Ctrl+Shift+S` (Windows/Linux) -> emits `OPEN_SERVERS_DROPDOWN` (`#L30-L36`).
  - **Switch to Server 1–9**: `ServerManager.getOrderedServers().slice(0, 9)` mapped to `Cmd+Ctrl+{1..9}` (macOS) / `Ctrl+Shift+{1..9}` (Windows/Linux) -> calls `ServerManager.updateCurrentServer(server.id)` (`#L39-L47`).
  - *(Note: Tabs under the active server use `CmdOrCtrl+{1..9}` and `Ctrl+Tab` / `Ctrl+Shift+Tab`, `#L48-L58`, `#L63-L77`.)*
- **Tray Context Menu** (`mattermost/desktop: src/app/menus/tray.ts#L17-L27`):
  - Lists up to the first 9 ordered servers (name truncated to 50 chars + `...`); clicking calls `MainWindow.show()` and `ServerManager.updateCurrentServer(server.id)`.

---

## 5. Server Remote Info & Version Compatibility Check (`IncompatibleErrorView`)

### 5.1 `ServerInfo` & `serverAPI` Client (`serverInfo.ts` & `serverAPI.ts`)

- **HTTP Transport (`getServerAPI`)** (`mattermost/desktop: src/main/server/serverAPI.ts#L14-L88`):
  - Uses Electron `net.request({url, session: requestSession, useSessionCookies: true})` (`#L43-L47`). No explicit custom timeout is configured in `getServerAPI`.
  - For unauthenticated calls (`isAuthenticated = false`), skips cookie checks (`#L22`).
  - `200` -> accumulates body and parses JSON (`#L52-L66`).
  - Non-`200` -> rejects with `ErrorReason` (`needsBasicAuth` on `401` + `www-authenticate: Basic`; `needsPreAuth` on `403` + `x-reject-reason: pre-auth`, `#L68-L75`).
  - Request `error` -> checks `ERR_SSL_CLIENT_AUTH_CERT_NEEDED` for `needsClientCert` (`#L82-L86`).
- **Fetched Endpoints (`ServerInfo`)** (`mattermost/desktop: src/main/server/serverInfo.ts#L28-L122`):
  1. `pingServer`: `GET /api/v4/system/ping` (`#L28-L34`).
  2. `fetchConfigData`: `GET /api/v4/config/client?format=old` (`#L36-L44`) -> extracts `Version` (`serverVersion`), `SiteURL` (`siteURL`), `SiteName` (`siteName`), `BuildBoards === 'true'` (`hasFocalboard`), `HelpLink` (`helpLink`), `ReportAProblemLink` (`reportProblemLink`), `FeatureFlagSessionAttributes === 'true'` (`sessionAttributesEnabled`) (`#L98-L106`).
  3. `fetchRemoteInfo` (`#L46-L64`): calls `fetchConfigData()`, then:
     - `GET /api/v4/plugins/webapp` -> sets `hasFocalboard` (`id === 'focalboard'`), `hasPlaybooks` (`id === 'playbooks'`), `hasUserSurvey` (`id === 'com.mattermost.nps'`) (`#L114-L118`).
     - `GET /api/v4/license/client?format=old` -> sets `licenseSku` (`SkuShortName`) and gates `sessionAttributesEnabled` on `SESSION_ATTRIBUTES_LICENSE_SKUS = Set(['advanced', 'entry'])` (`#L17`, `#L108-L112`).
     - If `sessionAttributesEnabled`: `GET /api/v4/users/sessions/attributes/manifest` (`#L56-L61`, `#L120-L122`).
- **Background Reconciliation (`updateServerInfos`)** (`mattermost/desktop: src/main/app/utils.ts#L162-L203`, wired in `src/main/app/initialize.ts#L321-L328`):
  - Runs on `SERVER_ADDED`, `SERVER_URL_CHANGED`, and `SERVER_PRE_AUTH_SECRET_CHANGED`.
  - If `data.siteURL` is valid, probes `siteURL` with a temporary `ServerInfo.fetchConfigData()` and verifies `tempRemoteInfo.siteURL === data.siteURL`; if confirmed, calls `ServerManager.updateRemoteInfo(srv.id, data, true)` which updates `server.url` to `siteURL`, emits `SERVER_URL_CHANGED`, and persists (`serverManager.ts#L183-L189`).

### 5.2 Server REST Endpoints Cross-Verification (`mattermost/mattermost`)

- `GET /api/v4/config/client?format=old` (`mattermost/mattermost: server/channels/api4/config.go#L291-L302`):
  - Unauthenticated requests receive `LimitedClientConfigWithComputed()`; authenticated requests receive `ClientConfigWithComputed()`. Both return `map[string]string` including `Version`, `SiteURL`, `SiteName`, etc.
- `GET /api/v4/system/ping` (`mattermost/mattermost: server/channels/api4/system.go#L41`, `#L142-L226`):
  - Unauthenticated handler (`APIHandler`); returns JSON with `status: "OK"` (or `"unhealthy"` with HTTP `500` unless `use_rest_semantics=true`), mobile version bounds, and optional DB/filestore health checks.
- `GET /api/v4/plugins/webapp` (`mattermost/mattermost: server/channels/api4/plugin.go#L38`, `#L255-L280+`):
  - Returns `501` if `PluginSettings.Enable` is false; otherwise returns active webapp plugin manifests (filtered by `m.Webapp.PreAuth` when unauthenticated and `RestrictUnauthenticatedWebappPlugins` is enabled).
- `GET /api/v4/license/client?format=old` (`mattermost/mattermost: server/channels/api4/license.go#L25`, `#L30-L42`):
  - Unauthenticated/non-admin callers receive `GetSanitizedClientLicense()` (which includes `SkuShortName`).

### 5.3 Minimum Version Check & `IncompatibleErrorView`

- **Version Gate** (`mattermost/desktop: src/app/views/MattermostWebContentsView.ts#L447-L462`):
  - In `loadSuccess`, checks `if (!serverInfo?.serverVersion || semver.gte(serverInfo.serverVersion, '9.4.0'))`.
  - If `serverInfo?.serverVersion` is present and **strictly `< 9.4.0`**:
    - Emits `LOAD_INCOMPATIBLE_SERVER` to the main window (`#L459`).
    - Emits `LOAD_FAILED` (`'Incompatible server version'`, `#L460`) and sets `this.status = Status.ERROR` (`#L461`).
  - If `serverInfo?.serverVersion` is `undefined` (e.g., offline or `fetchRemoteInfo` failed), it does **not** trigger incompatibility (`!serverInfo?.serverVersion` passes).
- **Renderer Handling & UI** (`mattermost/desktop: src/renderer/components/MainPage.tsx#L241-L250`, `#L508-L519`; `src/renderer/components/IncompatibleErrorView.tsx#L9-L81`):
  - `MainPage` sets tab status to `Status.INCOMPATIBLE` (`-3`), mapping to `ErrorState.INCOMPATIBLE`.
  - `IncompatibleErrorView` displays:
    - Header: *"Incompatible server version"* (`#L20-L23`).
    - Subheader: *"The {appName} Server you are accessing is incompatible with this version of the {appName} Desktop App."* (`#L28-L34`).
    - Actionable link (`handleUpgradeLink`): *"Downgrade your {appName} Desktop App to version 5.10 or earlier."* (`LAST_COMPATIBLE_DESKTOP_VERSION = '5.10'`, `#L9`, `#L41-L57`).
    - Admin prompt & clickable `url` link (`handleLink`, `#L61-L79`).

---

## 6. Per-Server Session Isolation, Credentials, Clear Data & Logout

### 6.1 Electron Session & Storage Scoping

- **Cookies & Origin Data**:
  - Live server views share `session.defaultSession` (isolating storage by **origin**, `server.url.origin`), whereas URL validation probes run in `session.fromPartition('server-validation')` (`serverHub.ts#L477`, `#L480`).
  - **Server Removal Cleanup** (`serverHub.ts#L533-L540`): on `SERVER_REMOVED`, calls `session.defaultSession.clearData({origins: [server.url.origin]})` and updates the NTLM/Kerberos domain allowlist (`allowNTLMCredentialsForDomains`, `#L542-L547`).
  - **Clear Data for Current Server** (`src/app/menus/appMenu/view.ts#L173-L186`, `src/main/app/utils.ts#L205-L231`): prompts with a confirmation modal, then clears `session.defaultSession.clearData({origins: [server.url.origin]})`, clears remembered client certs (`PreAuthManager.clearClientCertForServer(server)`), and calls `ServerManager.reloadServer(server.id)`.
  - **Clear All Data** (`src/app/menus/appMenu/view.ts#L188-L194`, `src/main/app/utils.ts#L233-L266`): prompts for confirmation, clears auth cache, code caches, host resolver cache, all `defaultSession` data, and all client certs (`PreAuthManager.clearAllClientCerts()`), then relaunches (`app.relaunch(); app.exit()`).
- **Encrypted Credential Storage (`SecureStorage`)** (`mattermost/desktop: src/main/secureStorage.ts#L18-L209`, `src/common/constants/secureStorage.ts#L8-L22`):
  - Uses Electron `safeStorage.encryptString` / `decryptString` persisted to `secure/secrets.encrypted` (or `secrets.plaintext` with `0o600` warning if OS keyring is unavailable, `secureStorage.ts#L18-L21`, `#L120-L138`).
  - Keys are scoped per normalized server URL (`normalizeServerURL(url)` -> `${origin.toLowerCase()}${pathnameWithTrailingSlash}:${keySuffix}`, `src/common/utils/url.ts#L29-L36`, `secureStorage.ts#L162-L163`):
    - `PREAUTH` (`'preauth'`): `X-Mattermost-Preauth-Secret` header value (`preAuthManager.ts#L61-L62`, `#L76-L86`, `#L95`).
    - `CLIENT_CERT` (`'client-cert'`): remembered client certificate identifier (`preAuthManager.ts#L112`, `#L122-L146`).
- **PreAuth & Client Cert Scoping** (`mattermost/desktop: src/main/security/preAuthManager.ts#L30-L190`):
  - Listens to `SERVER_REMOVED` and `SERVER_URL_CHANGED` (`#L41-L42`) to clean up or migrate tracked URLs and client certs.

### 6.2 Logout Flow (`TAB_LOGIN_CHANGED`)

- **Web App -> Desktop Shell** (`src/app/preload/externalAPI.ts#L85-L86`, `src/app/views/webContentsManager.ts#L180-L212`):
  - Web app calls `window.desktopAPI.onLogin()` / `onLogout()`, sending `TAB_LOGIN_CHANGED` (`true` / `false`).
  - `WebContentsManager.handleTabLoginChanged` ignores `loggedIn === false` from non-primary views so secondary tabs don't log out the whole server (`#L187-L194`).
  - Calls `ServerManager.setLoggedIn(view.serverId, loggedIn)` (`serverManager.ts#L96-L113`), which clears `server.theme` on logout, emits `SERVER_LOGGED_IN_CHANGED` (causing `AppState.handleServerLoggedInChanged` to clear `mentionsPerServer`, `unreadsPerServer`, and view badges for that server, `src/common/appState.ts#L45-L49`, `#L122-L131`), resets primary view title, and flushes cookies (`flushCookiesStore()`).

**Native Rust / GPUI Equivalence**:
In ChotaMatter, there is no Chromium cookie jar or `origin`-scoped browser cache. Per-server isolation requires:
1. Keying OS keyring entries by server ID or normalized server URL (instead of a single `"default_session"`).
2. Scoping in-memory HTTP clients, WebSocket workers, team/channel/post/user caches, avatar/file-preview caches, and unread/mention counters per `server_id` (or active server context).
3. Implementing `clear_data_for_server(server_id)` to wipe that server's keyring entry, local cache/state, and pre-auth secret, and `clear_all_data()` to wipe all servers' entries and reset app state.

---

## 7. Local ChotaMatter Baseline & Native Parity Mapping

### 7.1 Local Code Evidence

- **Single-Account Keyring Store** (`src/session_store.rs#L4-L73`):
  - Hardcodes `KEYRING_SERVICE = "matter_most"` and `KEYRING_ACCOUNT = "default_session"` (`#L4-L5`).
  - Stores a single `StoredSession { server_url, token }` (`#L8-L11`) via `save_session`, `load_session`, and `clear_session` (`#L47-L73`).
- **Single-Server App State & Login UI** (`src/main.rs`):
  - `LoginApp` holds a single `server_input: Entity<InputState>` (`#L72`, `#L161`, `#L6236`) and a single `session: Option<LoginSuccess>` (`#L80`).
  - Startup session restore (`#L830-L890`) loads `"default_session"` via `session_store::load_session()`, calls `mattermost::restore_session(&stored.server_url, &stored.token)`, and on `Unauthorized` calls `session_store::clear_session()`.
  - Login (`#L1472-L1520`) passes `server_input` directly to `mattermost::login(&server_url, &login_id, &password)` and saves the single session to `"default_session"`.
  - Sign-out (`sign_out`, `#L3993-L4030`) calls `mattermost::logout_user(&session)`, `session_store::clear_session()`, `self.stop_websocket()`, and clears all in-memory workspace state (`teams`, `preferences`, `server_client_config`, `client_license`, `sidebar_data`, `chat_caches`, `channels_by_id`, `users_by_id`, `avatars`, `file_previews`).
- **Mattermost Client & Config Parsing** (`src/mattermost.rs`):
  - `login` (`#L1154-L1221`) and `restore_session` (`#L1228-L1275`) only trim whitespace and trailing `/` from `server_url`—no `https://` scheme defaulting, HTTP->HTTPS upgrade, `SiteURL` reconciliation, `ping`, or `plugins/webapp` checks.
  - `ServerClientConfig` (`#L387-L445+`) does not parse `Version`, `SiteURL`, `SiteName`, `BuildBoards`, `HelpLink`, or `ReportAProblemLink`; no minimum server version check exists.
  - `logout_user` (`#L1989`) posts to `/api/v4/users/logout`.
- **Single-Session WebSocket & Notifications** (`src/websocket.rs`, `src/notifications.rs`):
  - `start_websocket_client(server_url, token)` (`src/websocket.rs#L37-L46`) runs a single WebSocket loop for the active session.
  - `NotificationClickTarget` (`src/notifications.rs#L397-L401`) carries `{team_id, channel_id, root_post_id}` without a `server_id` field.

### 7.2 Capability-by-Capability Native Parity Mapping

| Section 3.1 Capability | Current ChotaMatter Status | Native Rust / GPUI Parity Target |
| :--- | :--- | :--- |
| **1. Multi-server config, CRUD, ordering & last-active** | **Pending** (`default_session` keyring only) | Add `servers.json` / `config.json` store (`ServerConfig { id, name, url, order, is_predefined }`, `last_active_server`), `ServerManager` CRUD + reorder + active-server fallback on removal. |
| **2. Welcome Screen & URL validation onboarding** | **Partial** (basic `server_input` form) | Add optional onboarding carousel + `Add/Edit/Remove Server` modals; implement `validate_server_url` (scheme normalization, duplicate check, `system/ping` + `config/client?format=old`, HTTP fallback, `SiteURL` reconciliation, error/warning states). |
| **3. Server switcher dropdown & shortcuts** | **Pending** | Add top-bar server switcher button with aggregate unread/mention badges, dropdown list with active check, drag/reorder, inline edit/remove, `"Add a server"`, and `Ctrl+Shift+S` / `Ctrl+Shift+1..9` (`Cmd+Ctrl+...` on macOS) bindings. |
| **4. Server remote info & version compatibility** | **Pending** | Extend `ServerClientConfig` to parse `Version`, `SiteURL`, `SiteName`, etc.; query `/api/v4/system/ping`, `/api/v4/config/client?format=old`, `/api/v4/plugins/webapp`, `/api/v4/license/client?format=old`; enforce `>= 9.4.0` semver check with an `IncompatibleErrorView` state. |
| **5. Per-server session isolation & clear-data/logout** | **Partial** (single-session logout/clear) | Key `session_store.rs` entries per `server_id` (or normalized URL), isolate per-server workspace/WebSocket/unread state (or cleanly switch active context), include `server_id` in `NotificationClickTarget`, and add `clear_data_for_server` / `clear_all_data`. |
