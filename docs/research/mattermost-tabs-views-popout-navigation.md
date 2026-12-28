# Mattermost Tabs, Views, Popout Windows & Navigation — Primary-Source Research

**Pinned Upstream Revisions**
- **`mattermost/desktop`** (default branch `master`): `79e97729ec0c59a02f538cd9648cede76db84e5a`
- **`mattermost/mattermost`** (default branch `master`): `bf1157d2e4364c7238a81069324ce47567958721`

**Local Repository Baseline**
- **Repository**: `RushabhJoshi/ChotaMatter` (`/home/indianic/Projects/matter_most`)
- **Feature Gap Source**: [mattermost-desktop-feature-gap.md](file:///home/indianic/Projects/matter_most/docs/research/mattermost-desktop-feature-gap.md#L64-L74) (Section 3.2)

---

## 1. Architectural Boundary (`mattermost/desktop` vs `mattermost/mattermost` vs ChotaMatter)

Official **Mattermost Desktop** (`mattermost/desktop`) separates **logical views**, **tab chrome**, **Electron window/view hosts**, and **web application popout routes**:

- **`mattermost/desktop`** owns:
  - Logical view registry (`ViewManager`, `MattermostView`, `ViewType`), primary-tab invariant, and `viewLimit` enforcement.
  - Per-server tab bar state, ordering, switching, keyboard shortcuts, and drag-and-drop UI (`TabManager`, `TabBar`).
  - Secondary window hosting (`PopoutManager`, `BaseWindow`, `PopoutMenu`), popout title templating, deduplication by `initialPath`, rate limiting, and parent↔popout IPC routing.
  - Navigation guards (`WebContentsEventManager`, `PluginsPopUpsManager`), deep-link routing (`NavigationManager`), and browser-history menu actions (`history.ts`).
  - Shell overlay views (`URLView` hover link preview, `LoadingScreen` fade-out overlay) and error screens (`ConnectionErrorView`, `ErrorView`, `IncompatibleErrorView`).
  - `WebContentsView` lifecycle, Chromium cache clearing, reload, and `externalAPI` preload exposure (`MattermostWebContentsView`, `WebContentsManager`, `externalAPI.ts`).
- **`mattermost/mattermost`** owns:
  - The `/_popout/*` React router hierarchy (`PopoutController`) and all popout views (`ThreadPopout`, `ChannelPopout`, `RhsPopout`, `RhsSearchPopout`, `RhsPluginPopout`, `HelpPopout`).
  - Popout title templates (`usePopoutTitle`), focus tracking (`usePopoutFocus`, `focus.ts`), parent↔popout application messages (`focus-reply-post`, `_popout_focused`, `_popout_blurred`), and the non-Desktop browser `window.open`/`postMessage` fallback (`BrowserPopouts`, `useBrowserPopout`).
  - The `DesktopApp` adapter (`utils/desktop_api.ts`) wrapping `window.desktopAPI`.

**Native Rust / GPUI Boundary (ChotaMatter)**:
- **Electron/WebView-only mechanics (N/A — do not port literally)**:
  - `WebContentsView` creation/bounds/reparenting, `contentView.addChildView`/`removeChildView`, `session.defaultSession.clearCache()`, Chromium DevTools, `webFrame.clearCache()` 6-hour interval (`externalAPI.ts#L207-L210`), `before-input-event` Alt-key handling, `externalAPI` `contextBridge` preload, `mattermost-desktop://` overlay windows (`loadingScreen.html`, `urlView.html`), and Electron `navigationHistory.canGoBack`/`canGoForward`.
  - Electron subframe/popup security guards (`will-frame-navigate`, `PluginsPopUpsManager`, `CHROME_EXTENSION` PDF viewer allowlist).
- **Native-applicable desktop behaviors**:
  - Multi-tab workspace per server (tab strip, primary view invariant, drag-and-drop reordering, close/new tab, per-tab badges, `Ctrl+Tab`/`Ctrl+Shift+Tab`/`CmdOrCtrl+1..9`, per-server active tab restoration).
  - View model abstraction & configurable open-view limit (enforced consistently with UI copy).
  - Native secondary GPUI windows (`open_window`) for popped-out Threads, Channels, RHS Search/Mentions/Saved/Pinned/Files, and Help — with native in-process event channels instead of Electron IPC, title templating, theme sync, and logout/server-removal teardown.
  - Native channel/thread/tab navigation semantics and deep-link routing (replacing Chromium browser history).
  - Native bottom-left hover URL preview overlay for external links.
  - Dedicated app-level loading transition and connection-error retry screen with backoff/retry timer, manual retry/refresh, and open-in-browser actions.
  - User-facing Refresh / Clear Local Cache & Refresh actions (`CmdOrCtrl+R` / `Shift+CmdOrCtrl+R`).

---

## 2. Multi-Tab Workspace per Server (`TabManager`, `TabBar`, Shortcuts & Badges)

### 2.1 Tab State, Ordering & Server-Switch Restoration (`TabManager`)

- **Core in-memory state** (`mattermost/desktop: src/app/tabs/tabManager.ts#L53-L58`):
  - `activeTabs: Map<string, string>` — maps `serverId -> active viewId`.
  - `tabOrder: Map<string, string[]>` — maps `serverId -> ordered viewId[]`.
  - `currentVisibleTab?: string` — currently attached `WebContentsView` ID in the main window.
  - `tabListeners: Map<string, () => void>` — teardown closures for view listeners.
- **No persistence in `ConfigV4`**: Unlike legacy `ConfigV3`, `ConfigV4` (`mattermost/desktop: src/common/config/defaultPreferences.ts#L32-L61`) has no `tabs` field. Tab order and open tabs live purely in memory in `TabManager`/`ViewManager` and reset on app restart.
- **Server-switch restoration**:
  - When switching to a tab belonging to a different server, `switchToTab` updates `this.activeTabs.set(view.serverId, view.id)` and calls `ServerManager.updateCurrentServer(view.serverId)` (`tabManager.ts#L186-L190`).
  - When `SERVER_SWITCHED` fires, `handleServerCurrentChanged` looks up `this.getCurrentTabForServer(serverId)` and restores that server's last active tab via `setActiveTab(tab.id)` and `updateMainWindowTitle()` (`tabManager.ts#L340-L348`).
- **Primary tab & logout invariant**:
  - `ViewManager.handleServerWasAdded` creates the server's initial `ViewType.TAB` view (`mattermost/desktop: src/common/views/viewManager.ts#L244-L253`), which becomes the primary view because `!this.serverPrimaryViews.has(server.id)` (`viewManager.ts#L112-L114`).
  - `getOrderedTabsForServer` marks every non-primary tab `isDisabled: true` when `!server.isLoggedIn` (`tabManager.ts#L93-L102`).
  - On logout (`SERVER_LOGGED_IN_CHANGED` with `loggedIn === false`), `TabManager.handleServerLoggedInChanged` switches back to the primary view and **removes all non-primary tabs** for that server (`tabManager.ts#L350-L368`).
  - Closing the last tab is blocked via `WINDOW_CLOSE` (`tabManager.ts#L501-L517`) and hidden in `TabBar` (`TabBar.tsx#L156`) and `PopoutMenu` (`popoutMenu.ts#L25`, `#L42`).
  - When removing the currently active tab, `switchToNextTabIfNecessary` selects `currentTabs[currentIndex - 1] || currentTabs[currentIndex + 1] || currentTabs[0]` (`tabManager.ts#L455-L468`).
- **Main window title** (`tabManager.ts#L529-L540`):
  - Formatted as `${ViewManager.getViewTitle(currentActiveTab.id)}${server.isLoggedIn ? ` - ${server.name}` : ''} - ${app.name}`.

### 2.2 View & Tab Titles (`ViewManager` & `MattermostWebContentsView`)

- **Title parsing** (`mattermost/desktop: src/app/views/MattermostWebContentsView.ts#L488-L520`):
  - On `did-navigate-in-page` and `page-title-updated`, ignores updates when `!server.isLoggedIn` (`#L491-L493`).
  - Splits `newTitle` on `' - '`; strips leading mention count `(N) ` if present (`#L505-L510`).
  - Extracts `channelName` and `teamName` (stripping `serverInfo.siteName` from the trailing segment if known) and calls `ViewManager.updateViewTitle(this.id, channelName, teamName)`.
- **Title disambiguation & formatting** (`mattermost/desktop: src/common/views/viewManager.ts#L46-L76`):
  - If `view.props?.titleTemplate` is set, replaces `{channelName}`, `{teamName}`, `{serverName}` (`#L53-L58`).
  - Otherwise, if another view shares the same `channelName` and `teamName` is present, formats as `${channelName} - ${teamName}`; else `channelName`, falling back to `teamName ?? serverName`.
  - For `ViewType.WINDOW`, prepends `${serverName} - ` (`#L71-L73`).
  - `TabBar.makeTabName` duplicates the same disambiguation logic for tab labels (`mattermost/desktop: src/renderer/components/TabBar/TabBar.tsx#L78-L88`).

### 2.3 Per-Tab Badge States (`AppState`, `MainPage`, `TabBar`)

- **`AppState` data model** (`mattermost/desktop: src/common/appState.ts#L22-L29`):
  - Per-server maps: `expired`, `pendingModals`, `mentionsPerServer`, `unreadsPerServer`.
  - Per-view maps: `mentions`, `unreads`.
  - Emits `UPDATE_APPSTATE_FOR_VIEW_ID` with `(viewId, expired(serverId), mentions(viewId), unreads(viewId))` (`appState.ts#L147-L162`).
  - **Upstream quirk**: `WebContentsManager.handleUnreadsAndMentionsChanged` (`mattermost/desktop: src/app/views/webContentsManager.ts#L251-L263`) ignores non-primary views and calls `AppState.updateUnreadsAndMentionsPerServer(view.serverId, mentionCount, isUnread)` directly rather than `AppState.updateMentions`/`updateUnreads`. Therefore, even though `TabBar` and `MainPage` wire per-view badges (`MainPage.tsx#L261-L274`, `TabBar.tsx#L96-L120`), secondary tabs do not independently populate `AppState.mentions`/`unreads` from the `UNREADS_AND_MENTIONS` IPC channel.
- **`TabBar` badge precedence** (`mattermost/desktop: src/renderer/components/TabBar/TabBar.tsx#L103-L120`):
  1. `sessionExpired` -> `icon-alert-circle-outline` (`.TabBar-expired`).
  2. `mentionCount !== 0` -> numeric pill (`.TabBar-badge`, **note: no `'99+'` cap** unlike `ServerDropdown`).
  3. `hasUnreads` -> 8×8 px blue dot (`.TabBar-dot`).

### 2.4 `TabBar` Renderer UI, Reordering & Overflow (`TabBar.tsx` & `TabBar.scss`)

- **Drag-and-drop reordering**: Uses `react-beautiful-dnd` horizontal `<Droppable direction='horizontal'>` (`TabBar.tsx#L179-L183`). `getStyle` locks drag transform to the X-axis (`${x}, 0px)`, `TabBar.tsx#L39-L47`). Dropping splices the array, calls `window.desktop.updateTabOrder`, and selects the dragged tab (`MainPage.tsx#L387-L409`). Dragging is disabled when `tabsDisabled || isMenuOpen`.
- **Sizing & overflow**: `.TabBar` has `max-height: 40px; flex-wrap: nowrap; overflow: hidden` (`mattermost/desktop: src/renderer/components/TabBar/TabBar.scss#L5-L14`) — **no horizontal scroll bar or overflow dropdown**. Each tab has `max-width: 224px` (`#L33`), `min-width: 60px` with `.TabBar-dot` (`#L112`), `min-width: 66px` with `.TabBar-badge` (`#L116`), and ellipsis truncation (`#L21-L27`, `#L101-L108`).
- **Close & New Tab buttons**:
  - Close (`×`) button renders only when `this.props.tabs.length > 1 && !this.props.tabsDisabled` (`TabBar.tsx#L156-L165`).
  - Right-click opens `PopoutMenu` (`onContextMenu={this.onOpenPopoutMenu(tab.id!)}`, `TabBar.tsx#L148`) with *Copy Link*, *Move to New Window*, and *Close Tab* (`mattermost/desktop: src/app/popoutMenu.ts#L28-L62`).
  - New Tab (`+`) button (`#newTabButton`) is hidden when `tabsDisabled || snapshot.draggingFromThisWith || isViewLimitReached` (`TabBar.tsx#L194-L209`).
- **Disabled state**: `tabsDisabled={this.state.modalOpen || !this.state.currentServer?.isLoggedIn}` (`MainPage.tsx#L462`).

### 2.5 Tab & Window Keyboard Shortcuts (`window.ts` & `file.ts`)

| Action | Shortcut | Source |
| :--- | :--- | :--- |
| New Window | `CmdOrCtrl+N` (disabled at `viewLimit`) | `mattermost/desktop: src/app/menus/appMenu/file.ts#L81-L88` |
| New Tab | `CmdOrCtrl+T` (disabled at `viewLimit`) | `mattermost/desktop: src/app/menus/appMenu/file.ts#L89-L104` |
| Close Tab (main window, `tabs.length > 1`) | `CmdOrCtrl+W` | `mattermost/desktop: src/app/menus/appMenu/file.ts#L115-L129` |
| Close Window (main window / popout) | `CmdOrCtrl+Shift+W` (main) / `CmdOrCtrl+W` (other or last tab) | `mattermost/desktop: src/app/menus/appMenu/file.ts#L108-L140` |
| Show Servers dropdown | `Cmd+Ctrl+S` (macOS) / `Ctrl+Shift+S` (Win/Linux) | `mattermost/desktop: src/app/menus/appMenu/window.ts#L30-L36` |
| Switch to Server 1–9 | `Cmd+Ctrl+{1..9}` (macOS) / `Ctrl+Shift+{1..9}` (Win/Linux) | `mattermost/desktop: src/app/menus/appMenu/window.ts#L39-L47` |
| Switch to Tab 1–9 (active server) | `CmdOrCtrl+{1..9}` | `mattermost/desktop: src/app/menus/appMenu/window.ts#L48-L58` |
| Select Next Tab (wraps around) | `Ctrl+Tab` (`goToTabOffset(1)`) | `mattermost/desktop: src/app/menus/appMenu/window.ts#L64-L69`, `tabManager.ts#L470-L483` |
| Select Previous Tab (wraps around) | `Ctrl+Shift+Tab` (`goToTabOffset(-1)`) | `mattermost/desktop: src/app/menus/appMenu/window.ts#L70-L76`, `tabManager.ts#L470-L483` |

---

## 3. View Model (`MattermostView`, `ViewManager`), View Types & `viewLimit`

### 3.1 `ViewType` Enum (Important Correction vs Feature-Gap Matrix)

> [!NOTE]
> At pinned SHA `79e97729ec0c59a02f538cd9648cede76db84e5a`, `ViewType` contains **only two variants** — **`TAB`** and **`WINDOW`**. There is **no `CALLS_WIDGET` member** in `ViewType` (contrary to the summary label in `mattermost-desktop-feature-gap.md`). `CallsWidgetWindow` (`mattermost/desktop: src/app/callsWidgetWindow.ts#L88-L96`) is a separate standalone `BrowserWindow` controller that holds a `mainView?: MattermostWebContentsView` and an optional `popOut?: BrowserWindow` outside `ViewType`.

- **`ViewType` enum** (`mattermost/desktop: src/common/views/MattermostView.ts#L14-L17`):
  - `ViewType.TAB = 'tab'`
  - `ViewType.WINDOW = 'window'`
- **`MattermostView` fields** (`MattermostView.ts#L19-L44`):
  - `id: string` (`uuid()` v4)
  - `serverId: string`
  - `type: ViewType`
  - `title: {channelName?: string; teamName?: string; serverName: string}`
  - `initialPath?: string` (resolved against `server.url` in `getLoadingURL()`, falling back to `server.url` if `!isInternalURL(url, server.url)`, `#L46-L73`)
  - `parentViewId?: string` (parent view for popouts; re-parented to server primary view if parent is removed, `viewManager.ts#L183-L187`)
  - `props?: PopoutViewProps` (`{titleTemplate?: string; isRHS?: boolean}`, validated via `popoutViewPropsSchema` in `mattermost/desktop: src/common/Validator.ts#L419-L422`)
- **Moving views between tab and window**: `ViewManager.updateViewType(viewId, type)` (`viewManager.ts#L150-L161`) promotes a new primary view if needed, emits `VIEW_TYPE_REMOVED`, mutates `view.type`, and emits `VIEW_TYPE_ADDED`. `TabManager` and `PopoutManager` reparent the existing `MattermostWebContentsView` between `MainWindow` and a `BaseWindow` without reloading it (`tabManager.ts#L291-L320`, `popoutManager.ts#L283-L308`).

### 3.2 `viewLimit` Configuration, Auto-Bump & Enforcement

- **Default value**: `viewLimit: 15` (`mattermost/desktop: src/common/config/defaultPreferences.ts#L57`; getter fallback `?? 15` in `src/common/config/index.ts#L248-L250`).
- **Schema validation**: `Joi.number().integer().min(1)` (`mattermost/desktop: src/common/Validator.ts#L204`).
- **Auto-bump on server list changes**: `Config.setServers` sets `viewLimit: this.localConfigData?.viewLimit ? Math.max(this.localConfigData.viewLimit, servers.length) : undefined` (`src/common/config/index.ts#L115-L123`).
- **Settings UI**: `NumberSetting` with `id: 'viewLimit'`, `allowUndefinedValue: true`, `min: (await window.desktop.getLocalConfiguration()).servers.length` (`mattermost/desktop: src/renderer/components/SettingsModal/definition.tsx#L252-L271`).
- **Enforcement check** (`mattermost/desktop: src/common/views/viewManager.ts#L98-L109`):
  - `isViewLimitReached()` returns `Boolean(Config.viewLimit && this.views.size >= Config.viewLimit)`.
  - **UI copy vs actual scope discrepancy**: Both `SettingsModal/definition.tsx#L264` (*"per server"*) and `NavigationManager.ts#L156` (*"for this server"*) describe `viewLimit` as **per-server**, but `ViewManager.isViewLimitReached()` actually checks **`this.views.size >= Config.viewLimit` globally across all servers** (which is also why `Config.setServers` and `SettingsModal` clamp `min` to `servers.length`).
- **User-facing enforcement surfaces**:
  - `TabBar`: hides the `+` New Tab button (`TabBar.tsx#L194`, `#L200`).
  - `File` menu: disables `New Window` and `New Tab` (`file.ts#L84`, `#L92`).
  - Context menu on links: disables `Open in New Tab` and `Open in New Window` (`MattermostWebContentsView.ts#L543`, `#L550`).
  - `PopoutManager.handleCanPopout`: returns `!ViewManager.isViewLimitReached()` (`popoutManager.ts#L334-L336`).
  - `ViewManager.createView`: logs warning and returns `undefined` (`viewManager.ts#L105-L108`).
  - `NavigationManager.openLinkInPrimaryTab` / `openLinkInNewTab`: displays error modal *"View limit reached"* (`navigationManager.ts#L123-L126`, `#L136-L139`, `#L153-L158`).
  - `MainWindow`: broadcasts `VIEW_LIMIT_UPDATED` on `VIEW_CREATED` and `VIEW_REMOVED` (`mattermost/desktop: src/app/mainWindow/mainWindow.ts#L74-L75`, `#L395-L401`); `MainPage` re-queries `GET_IS_VIEW_LIMIT_REACHED` (`MainPage.tsx#L154-L157`, `#L179`).

---

## 4. Popout Windows (`PopoutManager`, Webapp Routes & Parent↔Popout Messaging)

### 4.1 Desktop `PopoutManager` & `BaseWindow` (`mattermost/desktop`)

- **Window creation & sizing** (`mattermost/desktop: src/app/windows/popoutManager.ts#L124-L148`, `src/app/windows/baseWindow.ts#L35-L70`):
  - Wraps each popout in a `BaseWindow` (default `1280×800`, min `600×500`, `frame: useNativeTitleBar`, `titleBarStyle: 'hidden'` on custom title bar, embeds its own `LoadingScreen` and `URLView`).
  - Standard popout position: offset from `MainWindow` by `(+TAB_BAR_HEIGHT, +TAB_BAR_HEIGHT)` (`+40, +40` px).
  - RHS popout (`view.props?.isRHS === true`): right-aligned to `MainWindow` with `width = DEFAULT_RHS_WINDOW_WIDTH` (`800` px) and `height = mainWindowHeight - TAB_BAR_HEIGHT` (`src/common/utils/constants.ts#L16`, `#L24`).
  - Loads `mattermost-desktop://renderer/popout.html` (`popoutManager.ts#L158`), which renders `<BasePage>` with title and `PopoutMenu` button unless `config.useNativeTitleBar` is enabled (`mattermost/desktop: src/renderer/popout.tsx#L67-L83`).
- **Deduplication & rate limiting** (`popoutManager.ts#L338-L370`):
  - If a `ViewType.WINDOW` already exists for the same `serverId` and `initialPath`, calls `window.browserWindow.show()` and returns its existing ID (`#L353-L361`).
  - Rate-limits new popout creation globally for `POPOUT_RATE_LIMIT` (`1000` ms, `src/common/constants.ts#L42`, `popoutManager.ts#L341-L343`, `#L363-L367`).
- **Allowed popout options** (`popoutManager.ts#L372-L380`): `canUsePopoutOption` returns `true` only for `'titleTemplate'` and `'isRHS'`.
- **Title templating** (`popoutManager.ts#L254-L266`, `#L430-L445`):
  - `UPDATE_POPOUT_TITLE_TEMPLATE` calls `ViewManager.updateViewTitleTemplate(viewId, titleTemplate)`, which re-renders `{channelName}`, `{teamName}`, `{serverName}` and sends `UPDATE_POPOUT_TITLE` to the popout window plus `window.browserWindow.setTitle(title)`.
- **Theme syncing** (`popoutManager.ts#L140`, `mattermost/desktop: src/main/themeManager.ts#L50-L63`, `#L95-L102`, `#L131-L148`):
  - Registers popout `webContents` with `ThemeManager.registerPopoutView(webContents, view.id)`.
  - `WebContentsManager.handleUpdateTheme` stores popout-specific themes via `ThemeManager.updatePopoutTheme` (`webContentsManager.ts#L316-L327`).
  - `ThemeManager.updatePopoutViews` sends `UPDATE_THEME` / `RESET_THEME` (note a subtle upstream bug at `themeManager.ts#L135` and `#L159`: it passes `viewId` to `ServerManager.getServer(...)` as fallback when `popoutThemes.get(viewId)` is absent).
- **Lifecycle & cleanup**:
  - Closing the popout emits `POPOUT_CLOSED` `(view.id)` to `parentView` and calls `ViewManager.removeView(viewId)` (`popoutManager.ts#L225-L236`).
  - `handleViewRemoved` detaches listeners, calls `WebContentsManager.removeView(viewId)`, closes `browserWindow`, and removes it from `this.popoutWindows` (`popoutManager.ts#L268-L280`).
  - Logout (`SERVER_LOGGED_IN_CHANGED` with `false`) removes all popouts belonging to that `serverId` (`popoutManager.ts#L319-L332`). Server removal triggers `ViewManager.handleServerWasRemoved` (`viewManager.ts#L234-L242`), which removes all views (and therefore closes all popouts) for that server.
- **`PopoutMenu`** (`mattermost/desktop: src/app/popoutMenu.ts#L18-L110`):
  - Menu items: *Copy Link*, *Move to Main Window* / *Move to New Window* (`ViewManager.updateViewType`), *Close Window* / *Close Tab*, and (for windows) *Developer Tools*. On non-macOS with `useNativeTitleBar`, binds via Alt key (`createSetNativeTitleBar`, `#L93-L102`).

### 4.2 Desktop IPC Contract (`externalAPI.ts` & `PopoutManager`)

| `window.desktopAPI` Method | IPC Channel | Direction & Validation | Source |
| :--- | :--- | :--- | :--- |
| `canPopout()` | `CAN_POPOUT` (`invoke`) | Returns `!ViewManager.isViewLimitReached()` | `externalAPI.ts#L145`, `popoutManager.ts#L334-L336` |
| `openPopout(path, props)` | `OPEN_POPOUT` (`invoke`) | Validated `[string, popoutViewPropsSchema]`; returns `viewId \| undefined` | `externalAPI.ts#L146`, `popoutManager.ts#L69-L72`, `#L338-L370` |
| `canUsePopoutOption(optionName)` | `CAN_USE_POPOUT_OPTION` (`invoke`) | Validated `[string]`; allows `'titleTemplate'`, `'isRHS'` | `externalAPI.ts#L147`, `popoutManager.ts#L73`, `#L372-L380` |
| `sendToParent(channel, ...args)` | `SEND_TO_PARENT` (`send`) | Relays `MESSAGE_FROM_POPOUT` `(view.id, channel, ...args)` to `parentView` | `externalAPI.ts#L148`, `popoutManager.ts#L382-L398` |
| `onMessageFromParent(listener)` | `MESSAGE_FROM_PARENT` (`on`) | `(channel, ...args)` | `externalAPI.ts#L149`, `src/types/externalAPI.ts#L29` |
| `sendToPopout(id, channel, ...args)` | `SEND_TO_POPOUT` (`send`) | Guards `popout.parentViewId === senderView.id && popout.serverId === senderView.serverId` | `externalAPI.ts#L150`, `popoutManager.ts#L400-L413` |
| `onMessageFromPopout(listener)` | `MESSAGE_FROM_POPOUT` (`on`) | `(id, channel, ...args)` | `externalAPI.ts#L151`, `src/types/externalAPI.ts#L30` |
| `onPopoutClosed(listener)` | `POPOUT_CLOSED` (`on`) | `(id)` sent when popout closes | `externalAPI.ts#L152`, `popoutManager.ts#L229-L233` |
| `updatePopoutTitleTemplate(tpl)` | `UPDATE_POPOUT_TITLE_TEMPLATE` (`send`) | Only honored for `ViewType.WINDOW` | `externalAPI.ts#L153`, `popoutManager.ts#L430-L445` |

### 4.3 Webapp Popout Routes & Messaging (`mattermost/mattermost`)

`PopoutController` is mounted at `/_popout` (`mattermost/mattermost: webapp/channels/src/components/root/root.tsx#L419-L422`) and renders `<LoggedIn>`, `<ModalController/>`, `<QuoteSelectionButton/>`, and 4 route groups (`webapp/channels/src/components/popout_controller/popout_controller.tsx#L50-L75`):

| Popout Type | Route Pattern | `isRHS` | Title Template | Notes / Messaging |
| :--- | :--- | :---: | :--- | :--- |
| **Thread** | `/_popout/thread/:team/:postId` | `true` | `Thread - {channelName} - {teamName} - {serverName}` (DM: omits `{teamName}`) | `ThreadPopout` (`thread_popout.tsx#L42-L53`); marks thread read on focus (`#L130-L133`); sends `focus-reply-post` `(postId, returnTo)` to parent (`popout_windows.ts#L34-L59`). |
| **Channel** | `/_popout/channel/:team/:path(channels\|messages)/:identifier/:postid?` | `false` | `{channelName} - {teamName} - {serverName}` (DM/GM: omits `{teamName}`) | `ChannelPopout` (`channel_popout.tsx#L31-L84`); includes inline `<SidebarRight/>`. |
| **RHS Search / Mentions / Saved / Pinned / Files** | `/_popout/rhs/:team/search?q=...&type=...&mode=...&channel=...&searchTeamId=...` | `true` | Mode-specific (`rhs_search_popout/title.ts#L11-L39`): Recent Mentions, Saved Messages, Pinned Messages, Channel Files, or Search Results | `RhsPopout` -> `RhsSearchPopout` (`rhs_search_popout.tsx#L35-L120`); rebuilds recent mentions from query `mentionFilters` and `searchTeamId` (`""` = cross-team). |
| **RHS Plugin** | `/_popout/rhs/:team/plugin/:pluginId?channel=...` | `true` | `{pluginDisplayName} - {serverName}` | `RhsPopout` -> `RhsPluginPopout` (`rhs_plugin_popout.tsx#L17-L60`); invokes registered `pluginPopoutListeners`. |
| **Help** | `/_popout/help/:page?` | `true` | *(omitted — dynamic `document.title`)* | `HelpPopout` (`help_popout.tsx#L10-L16`, `popout_windows.ts#L143-L155`). |

- **Focus messaging** (`webapp/channels/src/utils/popouts/focus.ts#L6-L31`, `use_popout_focus.ts#L9-L29`): Popouts emit `_popout_focused` `(channelId, threadId?)` and `_popout_blurred` so the parent window tracks which channel/thread is actively focused.
- **Title hook** (`webapp/channels/src/utils/popouts/use_popout_title.ts#L16-L44`): On Desktop, sends literal `{serverName}`, `{channelName}`, `{teamName}` placeholders via `DesktopApp.updatePopoutTitleTemplate`; on browser, writes `document.title`.
- **Browser fallback** (`webapp/channels/src/utils/popouts/browser_popouts.ts#L6-L115`, `use_browser_popout.ts#L10-L60`): Uses `window.open(..., 'popup=true', width=800)` and origin-checked `postMessage` channels `_navigate` and `_close` (polling `popout.closed` every 200 ms up to 10 tries).
- **Calls popout** (separate from `PopoutManager`): Managed by `CallsWidgetWindow` (`mattermost/desktop: src/app/callsWidgetWindow.ts#L88-L96`), outside `ViewManager`/`PopoutManager`.

---

## 5. In-App Navigation & History (`NavigationManager`, `history.ts`)

### 5.1 Browser History Stack (Electron-Specific — N/A)

- **`History` menu** (`mattermost/desktop: src/app/menus/appMenu/history.ts#L8-L26`):
  - `Back`: `Cmd+[` (macOS) / `Alt+Left` (Win/Linux) -> `getFocusedOrActiveTabView()?.goToOffset(-1)`.
  - `Forward`: `Cmd+]` (macOS) / `Alt+Right` (Win/Linux) -> `getFocusedOrActiveTabView()?.goToOffset(1)`.
- **`MattermostWebContentsView` history bridge** (`src/app/views/MattermostWebContentsView.ts#L155-L184`): Wraps `webContents.navigationHistory.canGoToOffset`/`goToOffset`/`canGoBack`/`canGoForward`/`clear` and pushes `BROWSER_HISTORY_STATUS_UPDATED` to the webapp. When `currentURL === view.getLoadingURL()`, clears history and sets `atRoot = true`.
- **Native GPUI equivalence**: Classified **N/A** for browser-history stacks; a native client can optionally offer channel/thread Back/Forward history (`Alt+Left`/`Alt+Right` or `Cmd+[`/`Cmd+]`) over `ServerNavigationState` if desired.

### 5.2 Deep Links, Link Routing & External Interception (`NavigationManager`, `WebContentsEventManager`)

- **`NavigationManager`** (`mattermost/desktop: src/app/navigationManager.ts#L31-L234`):
  - Buffers cold-start deep links in `this.queuedDeepLink` until `init()` runs (`#L109-L119`).
  - `openLinkInPrimaryTab(url)`: if the server is found and not yet logged in, opens in the primary view; otherwise creates a **new tab** (showing *"View limit reached"* if full) (`#L121-L133`).
  - `openLinkInNewTab(url)` / `openLinkInNewWindow(url)`: creates a new `ViewType.TAB` or `ViewType.WINDOW` (`#L135-L151`).
  - For ready views on servers `>= 6.0.0`, navigates via `BROWSER_HISTORY_PUSH` IPC (except magic links `/login/one_time_link/`, which perform a full `load()`) (`#L72-L85`).
  - If the URL targets an unknown server: shows an error if `!Config.enableServerManagement`, opens `NewServerModal` prefilled if other servers exist, or opens `WelcomeScreen` prefilled if no servers exist (`#L93-L106`).
  - `handleBrowserHistoryPush` routes pushes from a popout or `CallsWidgetWindow` back to its `parentViewId` (focusing `MainWindow` or showing the parent popout window) (`#L160-L202`).
- **`WebContentsEventManager` navigation policy** (`mattermost/desktop: src/app/views/webContentEvents.ts#L93-L280`):
  - `will-navigate`: allows same-server team/admin/login/channel-export/Calls-popout URLs and `mailto:`; sends custom protocols to `allowProtocolDialog`; blocks all external URLs.
  - `setWindowOpenHandler`: routes `mattermost://` and same-server/other-server team URLs to `NavigationManager.openLinkInNewTab`; routes public file URLs, image proxy URLs, help URLs, and external URLs to `openExternalSafely` (OS default browser); allows `about:blank` plugin popups via `PluginsPopUpsManager`; opens plugin/managed-resource URLs in a constrained popup `BrowserWindow`.

---

## 6. Hover URL Preview Overlay (`UrlView`)

- **Main-process controller** (`mattermost/desktop: src/app/views/urlView.ts#L15-L103`):
  - Dedicated transparent `WebContentsView` loading `mattermost-desktop://renderer/urlView.html`, attached to `BaseWindow` (both main window and popouts).
  - Triggered by `webContents.on('update-target-url')` in `MattermostWebContentsView.ts#L93` -> `handleUpdateTarget` (`#L472-L480`):
    - **Internal same-server links are suppressed**: if `isInternalURL(parsedURL, server.url)`, emits `UPDATE_TARGET_URL` with `undefined` (hiding the overlay). Only external or non-internal URLs are displayed.
  - **Positioning & sizing** (`urlView.ts#L16`, `#L58-L74`): Fixed bottom-left corner at `{x: 0, y: boundaries.height - 20, width: width + 5, height: 20}` (`URL_VIEW_HEIGHT = 20`), dynamically resized from `urlRef.current?.scrollWidth` via `UPDATE_URL_VIEW_WIDTH` (`src/renderer/components/UrlView/UrlView.tsx#L14-L18`). No hover-away corner repositioning.
  - **Auto-hide & hide triggers**: `URL_VIEW_DURATION = 10 * SECOND` (10 s timeout, `urlView.ts#L15`, `#L78-L85`). Passing `''`/`undefined` cancels the timer and hides the view. There are no explicit blur or tab-switch hide listeners beyond `update-target-url` firing empty.
  - **Styling** (`mattermost/desktop: src/renderer/components/UrlView/UrlView.scss#L7-L29`): `position: fixed; bottom: 0; left: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; pointer-events: none; padding: 2px 16px 2px 0; border-top-right-radius: 4px; border-top/right: solid thin var(--border-default); background-color: var(--center-channel-bg); color: var(--center-channel-color); font-size: small`. Theme syncs via `ThemeManager` (`baseWindow.ts#L152`) and `setupDarkMode()` (`src/renderer/modals/urlView/urlView.tsx#L10`).

---

## 7. Loading Screen & Connection Error Retry View (`LoadingScreen`, `ConnectionErrorView`)

### 7.1 `LoadingScreen` Overlay (`loadingScreen.ts`, `LoadingScreen.tsx`)

- **Main-process state machine** (`mattermost/desktop: src/app/views/loadingScreen.ts#L11-L18`, `#L53-L139`):
  - `LoadingScreenState`: `VISIBLE = 1`, `FADING = 2`, `HIDDEN = 3`.
  - `FADE_FALLBACK_TIMEOUT_MS = 5000` ms (`#L18`) guards against missed CSS `transitionend` events so the overlay cannot get stuck on top of content.
  - Inserted at z-index `1` when a modal is displayed (`condition?.()`), else on top (`#L72-L86`).
- **Renderer transition** (`mattermost/desktop: src/renderer/components/LoadingScreen/LoadingScreen.tsx#L25-L80`, `LoadingScreen.scss#L21-L37`, `LoadingAnimation.scss#L173-L178`):
  - Waits for both `loading === false` (`loadingIsComplete`) and the compass/spinner animation completion (`loadAnimationIsComplete`), then adds `.LoadingScreen--loaded` (`opacity` transition `150ms`), and fires `LOADING_SCREEN_ANIMATION_FINISHED` on `transitionend` (`opacity`).
  - Uses `MAX_LOADING_SCREEN_SECONDS = 4 * SECOND` (4 s) as a hard ceiling in `MattermostWebContentsView.ts#L453` in case the webapp never sends `REACT_APP_INITIALIZED`.

### 7.2 View `Status` State Machine & Retry Policy

Two separate enums exist (do not conflate them):

- **Main process (`MattermostWebContentsView.ts#L45-L50`)**: `Status { LOADING = 0, READY = 1, WAITING_MM = 2, ERROR = -1 }`.
- **Renderer (`MainPage.tsx#L19-L26`)**: `Status { LOADING = 1, DONE = 2, RETRY = -1, FAILED = 0, NOSERVERS = -2, INCOMPATIBLE = -3 }`.

Retry behavior (`mattermost/desktop: src/app/views/MattermostWebContentsView.ts#L203-L221`, `#L378-L462`):
- **Constants**: `MAX_SERVER_RETRIES = 3`, `RELOAD_INTERVAL = 5 * SECOND` (`src/common/utils/constants.ts#L9`, `#L12`). **Fixed 5-second interval — no exponential backoff.**
- **`ERR_CERT*`**: Immediately emits `LOAD_FAILED`, sets `Status.ERROR`, stops retrying (`#L204-L209`).
- **`ERR_ABORTED*`**: Ignored; no retry (`#L211-L214`).
- **`ERR_BLOCKED_BY_CLIENT*`**: Retries `this.load(loadURL)` immediately (`#L215-L219`).
- **Other load errors**: Retries up to 3 times (`maxRetries-- > 0`) at 5 s intervals, emitting `LOAD_RETRY` `(viewId, nextTimestamp, err, url)`. Once exhausted, emits `LOAD_FAILED`, sets `Status.ERROR` (hiding the `WebContentsView` so `BasePage` reveals `ConnectionErrorView`), and starts `retryInBackground` polling `getServerAPI(parsedURL, false, ...)` every 5 s. On recovery, runs `updateServerInfos([server])` and calls `this.reload(loadURL)` (`#L397-L429`).
- **Version check on `loadSuccess`** (`#L447-L462`): If `serverInfo?.serverVersion` is `< 9.4.0`, emits `LOAD_INCOMPATIBLE_SERVER` + `LOAD_FAILED` and sets `Status.ERROR`.

### 7.3 `ConnectionErrorView` & `ErrorView` UI

Rendered by `BasePage` when `errorState === ErrorState.FAILED` (`mattermost/desktop: src/renderer/components/BasePage/BasePage.tsx#L39-L48`, `ConnectionErrorView.tsx#L16-L108`, `ErrorView/ErrorView.tsx#L22-L69`):
- Header: *"Couldn't connect to this server"*
- Subheader: *"We're having trouble connecting to this {appName} server. We'll keep trying to establish a connection. Please try the following steps if this issue persists:"*
- Troubleshooting bullets:
  1. *"Try to **clear the cache and reload**. This may fix the issue."* (`window.desktop.clearCacheAndReload()`)
  2. *"Ensure your computer is connected to your network."*
  3. *"Verify that the URL **{url}** is correct."* (`window.desktop.openServerExternally`)
  4. *"Try opening **{url}** in a browser window."* (shared `ErrorView`, `window.desktop.openServerExternally`)
- Footer: *"If the issue persists, please contact your admin."* + muted `errorInfo` technical error string.
- Note: There is **no manual "Retry Now" button**; recovery happens via background 5 s polling or *clear the cache and reload*.

---

## 8. `WebContentsView` Lifecycle, Reload & Clear-Cache Boundary

| Upstream Mechanism | Classification | User-Facing Behavior & Native GPUI Mapping |
| :--- | :---: | :--- |
| `WebContentsView` creation, `setBounds`, `contentView.addChildView`/`removeChildView`, `destroy()` (`MattermostWebContentsView.ts`, `webContentsManager.ts`) | **N/A** | Electron view-hosting internals. ChotaMatter renders GPUI components directly in a single retained UI tree per window. |
| `webFrame.clearCache()` every 6 hours (`externalAPI.ts#L207-L210`) | **N/A** | Chromium SPA memory workaround. |
| `Reload` (`CmdOrCtrl+R`, `src/app/menus/appMenu/view.ts#L112-L120`, `tabManager.ts#L195-L200`) | **Applicable** | Resets error/loading state, clears `expired`, and re-fetches active server/channel/workspace data. |
| `Clear Cache and Reload` (`Shift+CmdOrCtrl+R`, `view.ts#L121-L129`, `webContentsManager.ts#L137-L141`) | **Applicable** | Drops in-memory timeline/avatar/file-preview caches for the active server (and/or disk cache if added) and triggers a fresh reload. |
| `Find…` (`CmdOrCtrl+F`, `view.ts#L106-L111`) | **Applicable** | Already mapped in ChotaMatter to `open_search` (`src/main.rs#L7401-L7404`). |

---

## 9. Local ChotaMatter Baseline & Native Parity Mapping

### 9.1 Local Code Evidence

- **Single window & custom title bar**:
  - `fn main()` calls `open_window(...)` once, centered at `DEFAULT_WINDOW_WIDTH` (`1280.0`) × `DEFAULT_WINDOW_HEIGHT` (`800.0`) with `TitleBar::window_options()` (`src/main.rs#L35-L36`, `#L7645-L7663`).
  - `render_title_bar` renders `TitleBar::new().window_controls(false)` containing only `servers::render_server_switcher_button` on the left and custom minimize/maximize/close buttons on the right (`src/main.rs#L7049-L7095`). There is no tab strip, `+` button, or popout window registry.
- **No `ViewType` / multi-tab / `viewLimit` model**:
  - `AppConfig` (`src/servers/config.rs#L29-L36`) persists `version: 4`, `servers: Vec<ServerConfigEntry>`, and `last_active_server: usize` — no `view_limit` or tab config.
  - `ServerRuntime` (`src/servers/runtime.rs#L103-L117`, `#L183-L195`, `#L417-L425`) tracks one `ServerNavigationState { active_team_id, selected_channel_id, active_thread_root_id, composer_drafts }` per server (plus continuous background WebSockets per `ADR-0001` / `ADR-0002`), not multiple tabs/views per server.
- **Inline-only RHS & thread**:
  - `LoginApp` holds a single inline `active_thread: Option<chat::ActiveThreadState>` (`src/main.rs#L106`) and `search` RHS mode (`src/main.rs#L1752-L1795`, `#L7458-L7460`). No popout thread, channel, RHS search, or help windows exist.
- **Implemented vs missing shortcuts** (`src/main.rs#L7315-L7550`, `src/servers/ui.rs#L60-L68`):
  - **Implemented**: `Ctrl+Shift+S` / `Cmd+Ctrl+S` (server switcher), `Ctrl+Shift+1..9` / `Cmd+Ctrl+1..9` (switch server), `Ctrl/Cmd+K` (channel filter), `Ctrl/Cmd+F` (search), `Ctrl/Cmd+Shift+M` (recent mentions), `Ctrl+Alt+T` (formatting bar), `Escape` (dismiss modals/RHS), and single-key post actions (`r`, `f`, `u`, `s`, `p`, `k`, `c`, `e`, `m`, `1`–`3`).
  - **Missing**: `Ctrl+Tab` / `Ctrl+Shift+Tab`, `CmdOrCtrl+1..9` (tab switching), `CmdOrCtrl+T` / `CmdOrCtrl+N` / `CmdOrCtrl+W` / `CmdOrCtrl+Shift+W`, `CmdOrCtrl+R` / `Shift+CmdOrCtrl+R`, `Alt+Left` / `Alt+Right` (`Cmd+[` / `Cmd+]`).
- **Loading & error states**:
  - `LoginApp` tracks `is_loading: bool`, `is_restoring_session: bool`, and `error_message: Option<SharedString>` (`src/main.rs#L76-L78`, `#L7263-L7299`) rendered inline on the login card.
  - `render_incompatible_error_view` is implemented (`src/main.rs#L7561-L7562`, `src/servers/ui.rs#L1040-L1149`) with `Switch Server`, `Remove Server`, and `Edit Server` actions.
  - Chat and RHS have inline retry buttons (`retry-thread-btn` in `src/chat.rs#L3694`, `retry-inline-chat` in `src/chat.rs#L3826`, `retry-chat-load` in `src/chat.rs#L3882`, `retry-search-btn` in `src/search.rs#L2343`), but there is **no dedicated app-level connection-error retry screen**, no automatic 5 s retry/background ping loop, and no dedicated startup loading splash/fade transition.
- **Hover URL preview**: Not present anywhere in `src/main.rs`, `src/chat.rs`, or `src/search.rs`.

### 9.2 Capability-by-Capability Native Parity Mapping

| Section 3.2 Capability | Upstream Primary Source | ChotaMatter Status | Native Rust / GPUI Parity Target |
| :--- | :--- | :---: | :--- |
| **1. Multi-tab workspace per server** (`TabManager`, `TabBar`, `Ctrl+Tab`, `CmdOrCtrl+1..9`, `CmdOrCtrl+T/W`) | `mattermost/desktop: src/app/tabs/tabManager.ts`, `src/renderer/components/TabBar/TabBar.tsx`, `src/app/menus/appMenu/window.ts#L48-L76`, `file.ts#L89-L130` | **Pending** | Add per-server `tabs: Vec<TabState>` + `active_tab_id` in `ServerRuntime` (primary tab invariant, logout removes secondary tabs, restore active tab on server switch), horizontal tab strip inside `TitleBar` with drag reorder, close/new buttons, per-tab badges, and `Ctrl+Tab`/`Ctrl+Shift+Tab`/`CmdOrCtrl+1..9`/`T`/`W` bindings. |
| **2. View types (`TAB`, `WINDOW`) & configurable `viewLimit`** *(note: `CALLS_WIDGET` is not in `ViewType`)* | `mattermost/desktop: src/common/views/MattermostView.ts#L14-L17`, `src/common/views/viewManager.ts#L98-L161`, `src/common/config/defaultPreferences.ts#L57` | **Pending** | Introduce a `ViewKind { Tab, Window }` model with `parent_view_id`, `title_template`, `initial_target`, and configurable `view_limit` (default `15`, `min = servers.len()`). Enforce either true per-server or clearly labeled global cap consistently in UI copy and disabled controls. |
| **3. Popout windows** (`PopoutManager`, Thread/Channel/RHS/Help routes, parent↔popout messaging) | `mattermost/desktop: src/app/windows/popoutManager.ts`, `src/app/popoutMenu.ts`; `mattermost/mattermost: webapp/channels/src/components/popout_controller/popout_controller.tsx`, `utils/popouts/popout_windows.ts` | **Pending** | Spawn secondary GPUI `open_window` windows keyed by `(server_id, target)` (dedup + rate limit) for Thread, Channel, RHS Search/Mentions/Saved/Pinned/Files, and Help views; sync theme, apply title templates, route in-process parent↔popout events (`FocusReplyPost`, `PopoutFocused`/`Blurred`, `PopoutClosed`), support Move to Main/New Window, and close popouts on logout/server removal. |
| **4. In-app browser history navigation** (`Back` / `Forward`) | `mattermost/desktop: src/app/menus/appMenu/history.ts#L8-L26`, `src/app/navigationManager.ts` | **N/A** | Electron WebView browser history is N/A. Optionally add a lightweight native channel/thread Back/Forward stack bound to `Alt+Left`/`Alt+Right` (`Cmd+[`/`Cmd+]`). |
| **5. Hover URL preview overlay (`UrlView`)** | `mattermost/desktop: src/app/views/urlView.ts`, `src/renderer/components/UrlView/UrlView.tsx`, `MattermostWebContentsView.ts#L472-L480` | **Pending** | Render a non-interactive bottom-left overlay badge in `LoginApp` (and popout windows) showing external hovered link URLs with ellipsis truncation, theme colors, and auto-hide timeout (10 s) or clear on unhover/window blur/tab switch. |
| **6. Loading screen & connection error retry view** | `mattermost/desktop: src/app/views/loadingScreen.ts`, `src/renderer/components/LoadingScreen/LoadingScreen.tsx`, `src/renderer/components/ConnectionErrorView.tsx`, `MattermostWebContentsView.ts#L378-L462` | **Partial** | Add a dedicated `ConnectionErrorView` (matching `render_incompatible_error_view` layout) showing server URL, technical error detail, automatic 5 s retry + background `/api/v4/system/ping` recovery (after 3 initial retries; immediate stop on TLS cert errors), manual Retry / Clear Cache & Reload, and Open in Browser. Add an optional smooth loading transition with timeout ceiling. |
| **7. Embedded `WebContentsView` lifecycle, reload & clear-cache** | `mattermost/desktop: src/app/views/MattermostWebContentsView.ts`, `src/app/views/webContentsManager.ts`, `src/app/menus/appMenu/view.ts#L112-L129` | **N/A** | Chromium `WebContentsView` lifecycle is N/A. Map the user-facing reload actions to `CmdOrCtrl+R` (refresh active server/channel) and `Shift+CmdOrCtrl+R` (drop local caches for active server and reload). |
