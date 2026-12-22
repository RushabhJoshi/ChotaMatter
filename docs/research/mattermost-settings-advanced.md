# Mattermost Settings Modal & Advanced Section — Primary-Source Research

**Pinned Upstream Revisions**
- **`mattermost/mattermost`** (default branch `master`): `dee298cebdb043ac3398c7e025ff7805715684c8`
- **`mattermost/desktop`** (default branch `master`): `5ee33b8698c53b033afb973a1c8b570edf63848d`

---

## 1. Architecture & Repo Boundary (`mattermost/desktop` vs `mattermost/mattermost`)

Both repositories have an **Advanced** section, but they govern completely separate layers:

- **`mattermost/mattermost`** owns the **Advanced** tab inside `UserSettingsModal` (opened from the global header cog icon alongside Notifications, Display, and Sidebar). Every setting there is either a server-backed user preference (`advanced_settings` or `performance_debugging`) or a server account action (`Deactivate Account`). None of the `user_settings/advanced/` components call `window.desktopAPI` or Electron shell IPC.
- **`mattermost/desktop`** owns a separate native Electron `SettingsModal` whose **Advanced** category (`advanced`) configures **local desktop-shell behavior** (logging verbosity, GPU hardware acceleration, crash reporting, metrics, and device session attributes) stored in the local `config.json` file.

### 1.1 `mattermost/mattermost`: Cog Icon → `UserSettingsModal` → Advanced Tab

1. **Modal Tab Registration (`UserSettingsModal`)**:
   - `mattermost/mattermost: webapp/channels/src/components/user_settings/modal/user_settings_modal.tsx#L262-L290` (`getUserSettingsTabs()`) registers the 4 built-in tabs when `isContentProductSettings` is `true`: `notifications`, `display`, `sidebar`, and `advanced` (`user_settings_modal.tsx#L283-L288`, `icon: 'icon icon-tune'`, `defaultMessage: 'Advanced'`).
   - Selecting `advanced` sets `active_tab: 'advanced'` and renders `<UserSettings activeTab='advanced' .../>` (`user_settings_modal.tsx#L401-L416`), which mounts `<AdvancedTab/>` (`mattermost/mattermost: webapp/channels/src/components/user_settings/index.tsx#L11`, `#L103-L116`) with `activeSection`, `updateSection`, `closeModal`, `collapseModal`, `adminMode`, `user={props.user}`, and `userPreferences={props.userPreferences}`.

### 1.2 `mattermost/desktop`: Native `SettingsModal` → `advanced` Category

1. **Modal Shell & Local Persistence**:
   - `mattermost/desktop: src/renderer/components/SettingsModal/index.tsx#L26-L128` loads local configuration via `window.desktop.getLocalConfiguration()` (`SettingsModal/index.tsx#L43-L47`) and queues edits via `save(key, data)` (`SettingsModal/index.tsx#L105-L112`), debounced by `500ms` before calling `window.desktop.updateConfiguration(...)` (`SettingsModal/index.tsx#L91-L103`).
   - Main-process IPC handlers in `mattermost/desktop: src/main/app/config.ts#L33-L55` (`handleGetLocalConfiguration`, `updateConfiguration`) merge defaults and write local `config.json` via `Config.setMultiple` (`mattermost/desktop: src/common/config/index.ts#L102-L108`). Defaults live in `mattermost/desktop: src/common/config/defaultPreferences.ts#L32-L61`.
2. **Desktop `advanced` Category Settings (Exact Render Order)**:
   Defined in `mattermost/desktop: src/renderer/components/SettingsModal/definition.tsx#L413-L573` (`icon: 'tune'`, title `'Advanced'`):

   | Order | Config Key (`defaultPreferences.ts`) | UI Label & Control (`definition.tsx`) | Default | Runtime Consumer / Side Effect |
   | :--- | :--- | :--- | :--- | :--- |
   | 1 | `logLevel` (`#L53`) | **Logging level** (`SelectSetting`, `#L422-L484`): `'error'`, `'warn'`, `'info'`, `'verbose'`, `'debug'`, `'silly'` | `'info'` | `handleConfigUpdate` (`src/main/app/config.ts#L64-L66`) calls `setLoggingLevel(newConfig.logLevel)` (`src/common/log.ts#L14-L22`), updating `electron-log` console & file transport levels immediately. |
   | 2 | `enableMetrics` (`#L54`) | **Send anonymous usage data to your configured servers** (`CheckSetting`, `#L485-L502`) | `true` | `PerformanceMonitor` (`src/main/performanceMonitor.ts#L52-L54`, `#L91-L93`, `#L178-L183`) starts/stops periodic CPU/memory telemetry collection on config update. |
   | 3 | `enableSentry` (`#L55`) | **Send error reports to help improve the app** (`CheckSetting`, `#L503-L527`, *"Setting takes effect after restarting the app."*) | `true` | `SentryHandler.shouldSendToSentry()` (`src/main/sentryHandler.ts#L94-L96`) gates Sentry crash/error reporting in production; initialized at startup in `src/main/app/initialize.ts#L172`. |
   | 4 | `enableSessionAttributes` (`#L56`) | **Enable session attributes** (`SessionAttributesSetting`, `#L528-L545`, `components/SessionAttributesSetting.tsx#L11-L86`) | `true` | `SessionAttributesManager.getHeaderForRequest()` (`src/main/sessionAttributes/sessionAttributesManager.ts#L46-L52`) attaches device/network headers to server requests when enabled; the settings UI also displays a live table of current attributes fetched via `window.desktop.getSessionAttributes()`. |
   | 5 | `enableHardwareAcceleration` (`#L45`) | **Use GPU hardware acceleration** (`CheckSetting`, `#L546-L571`, *"Setting takes effect after restarting the app."*) | `true` | Checked before `app.whenReady()` in `src/main/app/initialize.ts#L168-L170`: calls `app.disableHardwareAcceleration()` when `Config.enableHardwareAcceleration === false`. |

   *(Note: `downloadLocation`, `useSpellChecker`, and `autostart` live in `general` at `definition.tsx#L39-L273`, not in `advanced`.)*

---

## 2. Settings Modal & Advanced Tab Structure (`mattermost/mattermost`)

### 2.1 Container & Child Files (`user_settings/advanced/`)

All files under `mattermost/mattermost: webapp/channels/src/components/user_settings/advanced/`:
1. `index.ts` (`#L1-L70`) — Redux `connect(makeMapStateToProps, mapDispatchToProps)` wrapper for `AdvancedSettingsDisplay`.
2. `user_settings_advanced.tsx` (`#L58-L759`) — `React.PureComponent` rendering `<SettingMobileHeader/>`, `<SettingDesktopHeader/>` (`defaultMessage='Advanced Settings'`), 5 inline sections, and 2 dedicated child components in exact render order (`#L727-L753`).
3. `join_leave_section/index.ts` (`#L1-L45`) & `join_leave_section/join_leave_section.tsx` (`#L39-L162`) (plus `join_leave_section.test.tsx`).
4. `performance_debugging_section/index.ts` (`#L1-L41`) & `performance_debugging_section/performance_debugging_section.tsx` (`#L25-L202`).
5. `user_settings_advanced.test.tsx` — Unit tests for the Advanced tab.

### 2.2 Redux State Mapping, Hydration, Expand/Collapse, and Save/Cancel Flows

- **Redux Mapping (`advanced/index.ts#L29-L64`)**:
  - Supports `adminMode` (`props.adminMode && props.userPreferences ? props.userPreferences : undefined`).
  - Reads `send_on_ctrl_enter` (default `'false'`), `code_block_ctrl_enter` (default `'true'`), `formatting` (default `'true'`), `join_leave` (default `(config.EnableJoinLeaveMessageByDefault === 'true').toString()`), `sync_drafts` (default `'true'`), `unreadScrollPosition` (`getUnreadScrollPositionPreference`), `enableUserDeactivation` (`config.EnableUserDeactivation === 'true'`), and `syncedDraftsAreAllowed` (`syncedDraftsAreAllowed(state)`).
  - Binds `savePreferences`, `updateUserActive`, and `revokeAllSessionsForUser`.
- **State Hydration & Expand/Collapse**:
  - `AdvancedSettingsDisplay` (`user_settings_advanced.tsx#L65-L85`) initializes `state.settings` from props in the constructor (`getStateFromProps()`). When a section collapses (`handleUpdateSection('')`, `#L152-L158`), it resets `state` via `this.setState(this.getStateFromProps())` and sets `isSaving: false`.
  - `JoinLeaveSection` (`join_leave_section.tsx#L42-L75`) is a `React.PureComponent` that resets `joinLeaveState` to `props.joinLeave` on cancel/collapse and restores focus to `minRef` when `areAllSectionsInactive` becomes `true`.
  - `PerformanceDebuggingSection` (`performance_debugging_section.tsx#L25-L61`, `#L107-L202`) is a functional component that mounts `<PerformanceDebuggingSectionExpanded/>` only while `active` is `true` (so `useState` re-hydrates from props on every expand) and restores focus to `minRef` on collapse.
- **Save & Cancel Flows**:
  - Inline sections call `handleSubmit(settings: string[])` (`user_settings_advanced.tsx#L95-L118`), which builds a `PreferenceType[]` under `CATEGORY_ADVANCED_SETTINGS`, sets `isSaving: true`, awaits `actions.savePreferences(userId, preferences)`, and calls `this.handleUpdateSection('')`.
  - `JoinLeaveSection.handleSubmit` (`join_leave_section.tsx#L77-L83`) dispatches `savePreferences` (without `await`) and immediately calls `onUpdateSection()`.
  - `PerformanceDebuggingSectionExpanded.handleSubmit` (`performance_debugging_section.tsx#L111-L140`) only pushes modified preferences (`disableClientPlugins`, `disableTypingMessages`) under `CATEGORY_PERFORMANCE_DEBUGGING` and skips `savePreferences` if neither changed.

---

## 3. API Calls, Persistence & Real-Time Sync

### 3.1 REST API v4 Endpoints Triggered by Advanced Settings

| Action / Trigger | Redux Action | `Client4` Method | HTTP Method & Path | Request / Response | Go Server Handler (`server/channels/api4/`) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Save any `advanced_settings` or `performance_debugging` preference | `savePreferences(userId, prefs)` (`mattermost-redux/actions/preferences.ts#L73-L97`) | `Client4.savePreferences` (`platform/client/src/client4.ts#L3154-L3159`) | `PUT /api/v4/users/{user_id}/preferences` | Body: `PreferenceType[]` (max 100); Resp: `StatusOK` | `InitPreference` → `updatePreferences` (`preference.go#L18`, `#L90-L150`) |
| Deactivate account (step 1) | `updateUserActive(userId, false)` (`mattermost-redux/actions/users.ts#L1131-L1148`) | `Client4.updateUserActive` (`client4.ts#L786-L791`) | `PUT /api/v4/users/{user_id}/active` | Body: `{"active": false}`; Resp: `StatusOK` | `updateUserActive` (`user.go#L58`, `#L1800-L1860+`) |
| Deactivate account (step 2) | `revokeAllSessionsForUser(userId)` (`mattermost-redux/actions/users.ts#L779-L798`) | `Client4.revokeAllSessionsForUser` (`client4.ts#L1136-L1141`) | `POST /api/v4/users/{user_id}/sessions/revoke/all` | Empty body; Resp: `StatusOK` | `revokeAllSessionsForUser` (`user.go#L91`, `#L2696-L2720`) |
| Bootstrap / Admin-mode hydration | `getMyPreferences`, `getUserPreferences`, `getClientConfig` | `Client4.getMyPreferences` (`#L3161`), `getUserPreferences` (`#L3168`) | `GET /api/v4/users/me/preferences`, `GET /api/v4/users/{user_id}/preferences`, `GET /api/v4/config/client` | Resp: `PreferenceType[]`, `map[string]string` (`EnableJoinLeaveMessageByDefault`, `EnableClientPerformanceDebugging`, `AllowSyncedDrafts`, `EnableUserDeactivation`) | `getPreferences` (`preference.go#L17`, `#L24-L44`) |

> [!NOTE]
> `savePreferences` dispatches `PreferenceTypes.RECEIVED_PREFERENCES` (or `RECEIVED_USER_PREFERENCES` in admin mode) **optimistically** and rolls back with `DELETED_PREFERENCES` on error (`actions/preferences.ts#L80-L92`).

### 3.2 WebSocket Real-Time Sync

- **File**: `mattermost/mattermost: webapp/channels/src/actions/websocket_actions.ts`
- **`preference_changed`** (`#L616-L618`, `#L2056-L2067`) & **`preferences_changed`** (`#L620-L622`, `#L2069-L2079`): Parse `PreferenceType` / `PreferenceType[]` and dispatch `PreferenceTypes.RECEIVED_PREFERENCES`, syncing `advanced_settings` and `performance_debugging` preferences across all open sessions.
- **`preferences_deleted`** (`#L624-L626`, `#L2082-L2085`): Dispatches `PreferenceTypes.DELETED_PREFERENCES`.

---

## 4. Complete Catalogue of Advanced Tab Sections & Their Application Effects

In exact render order from `user_settings_advanced.tsx#L727-L753` (7 sections):

### 4.1 Send Messages on CTRL+ENTER / ⌘+ENTER (`advancedCtrlSend`)

- **UI & Controls**: `renderCtrlSendSection()` (`user_settings_advanced.tsx#L491-L587`, `#L161-L192`, `#L230-L254`).
  - Title: *"Send Messages on CTRL+ENTER"* (`user.settings.advance.sendTitle`) or *"Send Messages on ⌘+ENTER"* on macOS (`user.settings.advance.sendTitle.mac` via `isMac()`).
  - Expanded (`SettingItemMax`): 3 `<Radio/>` options (`ctrlSendOn`, `ctrlSendOnForCode`, `ctrlSendOff`):
    1. *"On for all messages"* → sets `send_on_ctrl_enter = 'true'`, `code_block_ctrl_enter = 'true'`.
    2. *"On only for code blocks starting with ```"* → sets `send_on_ctrl_enter = 'false'`, `code_block_ctrl_enter = 'true'`.
    3. *"Off"* → sets `send_on_ctrl_enter = 'false'`, `code_block_ctrl_enter = 'false'`.
  - Help text: *"When enabled, CTRL + ENTER will send the message and ENTER inserts a new line."* (or `⌘ + ENTER` on macOS).
- **Gating**: Always shown (works in `adminMode`).
- **Storage & Defaults**:
  - `category`: `'advanced_settings'` (`Preferences.CATEGORY_ADVANCED_SETTINGS`, `preferences.ts#L52`)
  - `name` 1: `'send_on_ctrl_enter'` (`Preferences.ADVANCED_SEND_ON_CTRL_ENTER`, `preferences.ts#L56`), default `'false'` (`advanced/index.ts#L43`).
  - `name` 2: `'code_block_ctrl_enter'` (`Preferences.ADVANCED_CODE_BLOCK_ON_CTRL_ENTER`, `preferences.ts#L55`), default `'true'` (`advanced/index.ts#L44`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` with **both** preferences (`['send_on_ctrl_enter', 'code_block_ctrl_enter']`, `user_settings_advanced.tsx#L567`).
- **App Effects**:
  - `useKeyHandler` (`webapp/channels/src/components/advanced_text_editor/use_key_handler.tsx#L57-L58`, `#L113-L143`, `#L147-L149`): Passes `ctrlSend` and `codeBlockOnCtrlEnter` into `postMessageOnKeyPress(...)` to decide whether `Enter` vs `Ctrl/Cmd+Enter` submits the post or inserts a newline (including auto-closing unclosed triple-backtick code blocks on `Ctrl/Cmd+Enter`).

### 4.2 Enable Post Formatting (`formatting`)

- **UI & Controls**: `renderFormattingSection()` (`user_settings_advanced.tsx#L256-L332`).
  - Title: *"Enable Post Formatting"* (`user.settings.advance.formattingTitle`).
  - Expanded: 2-way `<Radio/>` (`postFormattingOn` / `postFormattingOff` → `'true'` / `'false'`).
  - Help text: *"If enabled, posts will be formatted to create links, show emoji, style the text, and add line breaks. By default, this setting is enabled."*
- **Gating**: Always shown (works in `adminMode`).
- **Storage & Defaults**:
  - `category`: `'advanced_settings'` (`preferences.ts#L52`), `name`: `'formatting'`, value `'true' | 'false'`, default `'true'` (`advanced/index.ts#L45`).
- **App Effects**:
  - `PostMessageView` (`components/post_view/post_message_view/index.ts#L55`) and `Markdown` (`components/markdown/index.ts#L16`) read `getBool(state, Preferences.CATEGORY_ADVANCED_SETTINGS, 'formatting', true)` as `enableFormatting`. When `false`, post bodies render as plain unformatted text without Markdown/emoji/autolink styling.

### 4.3 Enable Join/Leave Messages (`joinLeave`)

- **UI & Controls**: `<JoinLeaveSection/>` (`join_leave_section/join_leave_section.tsx#L85-L161`).
  - Title: *"Enable Join/Leave Messages"* (`user.settings.advance.joinLeaveTitle`).
  - Expanded: 2-way `<Radio/>` (`joinLeaveOn` / `joinLeaveOff` → `'true'` / `'false'`).
  - Help text explains that when `"Off"`, join/leave system messages are hidden, except messages when the current user is added to a channel.
- **Gating**: Always shown (works in `adminMode`).
- **Storage & Defaults**:
  - `category`: `'advanced_settings'` (`preferences.ts#L52`), `name`: `'join_leave'` (`Preferences.ADVANCED_FILTER_JOIN_LEAVE`, `preferences.ts#L53`), value `'true' | 'false'`.
  - Default falls back to `config.EnableJoinLeaveMessageByDefault === 'true'` (`join_leave_section/index.ts#L28-L33`, `shouldShowJoinLeaveMessages` in `preferences.ts#L360-L366`).
- **App Effects**:
  - `makeFilterPostsAndAddSeparators` (`mattermost-redux/utils/post_list.ts#L15`, `#L56-L57`) reads `shouldShowJoinLeaveMessages(state)` and filters join/leave system posts via `shouldFilterJoinLeavePost(...)` when `false`.

### 4.4 Performance Debugging (`performanceDebugging`)

- **UI & Controls**: `<PerformanceDebuggingSection/>` (`performance_debugging_section/performance_debugging_section.tsx#L25-L202`).
  - Title: *"Performance Debugging"* (`user.settings.advance.performance.title`).
  - Collapsed summary: *"No settings enabled"* or `"{count} setting(s) enabled"`.
  - Expanded: 2 `<Checkbox/>` controls:
    1. *"Disable Client-side Plugins"*
    2. *"Disable \"User is typing...\" messages"*
  - Help text warns these are temporary debugging flags and may require a page refresh.
- **Gating**: Rendered **only** when `isPerformanceDebuggingEnabled(state)` is `true` (`config.EnableClientPerformanceDebugging === 'true'`, `mattermost-redux/selectors/entities/general.ts#L239-L241`; `performance_debugging_section.tsx#L39-L41`).
- **Storage & Defaults**:
  - `category`: `'performance_debugging'` (`Preferences.CATEGORY_PERFORMANCE_DEBUGGING`, `preferences.ts#L67`)
  - `name` 1: `'disable_client_plugins'` (`Preferences.NAME_DISABLE_CLIENT_PLUGINS`, `preferences.ts#L68`), default `false`.
  - `name` 2: `'disable_typing_messages'` (`Preferences.NAME_DISABLE_TYPING_MESSAGES`, `preferences.ts#L69`), default `false`.
- **App Effects**:
  - `disable_client_plugins`: Checked in `plugins/index.ts#L99-L104` to skip loading client-side plugins when `isPerformanceDebuggingEnabled(state)` is `true`.
  - `disable_typing_messages`: Checked in `components/msg_typing/actions.ts#L26-L31` (suppresses incoming typing indicator state) and `actions/global_actions.tsx#L245-L250` (suppresses outgoing typing WebSocket events).

### 4.5 Scroll position when viewing an unread channel (`unread_scroll_position`)

- **UI & Controls**: `renderUnreadScrollPositionSection()` (`user_settings_advanced.tsx#L334-L410`, `#L212-L228`).
  - Title: *"Scroll position when viewing an unread channel"* (`user.settings.advance.unreadScrollPositionTitle`).
  - Expanded: 2-way `<Radio/>`:
    1. *"Start me where I left off"* (`'start_from_left_off'`)
    2. *"Start me at the newest message"* (`'start_from_newest'`)
- **Gating**: Always shown (works in `adminMode`).
- **Storage & Defaults**:
  - `category`: `'advanced_settings'` (`preferences.ts#L52`), `name`: `'unread_scroll_position'` (`Preferences.UNREAD_SCROLL_POSITION`, `preferences.ts#L71`).
  - Default: `'start_from_left_off'` (`Preferences.UNREAD_SCROLL_POSITION_START_FROM_LEFT`, `preferences.ts#L72`) via `getUnreadScrollPositionPreference` (`preferences.ts#L389-L391`).
- **App Effects**:
  - `components/post_view/index.ts#L13`, `#L73-L75` and `components/toast_wrapper/index.ts#L13`, `#L93` use `getUnreadScrollPositionPreference(state)` to determine initial channel scroll target (New Messages line vs. bottom) and unread toast behavior.

### 4.6 Allow message drafts to sync with the server (`syncDrafts`)

- **UI & Controls**: `renderSyncDraftsSection()` (`user_settings_advanced.tsx#L412-L489`).
  - Title: *"Allow message drafts to sync with the server"* (`user.settings.advance.syncDrafts.Title`).
  - Expanded: 2-way `<Radio/>` (`syncDraftsOn` / `syncDraftsOff` → `'true'` / `'false'`).
- **Gating**: Rendered **only** when `syncedDraftsAreAllowed(state)` is `true` (`config.AllowSyncedDrafts === 'true'`, `preferences.ts#L459-L461`; `user_settings_advanced.tsx#L694-L699`).
- **Storage & Defaults**:
  - `category`: `'advanced_settings'` (`preferences.ts#L52`), `name`: `'sync_drafts'` (`Preferences.ADVANCED_SYNC_DRAFTS`, `preferences.ts#L57`), default `'true'` (`advanced/index.ts#L47`).
- **App Effects**:
  - `syncedDraftsAreAllowedAndEnabled(state)` (`preferences.ts#L463-L468`) gates `Client4.deleteDraft` and `upsertDraft` in `actions/views/drafts.ts#L76-L79`, `#L107-L111` (and Global Drafts sidebar link visibility).

### 4.7 Deactivate Account (`deactivateAccount`)

- **UI & Controls**: Inline in `render()` (`user_settings_advanced.tsx#L601-L684`).
  - Title: *"Deactivate Account"* (`user.settings.advance.deactivateAccountTitle`).
  - Collapsed summary: *"Click 'Edit' to deactivate your account"*.
  - Expanded: Destructive button `'Deactivate'` (`saveButtonVariant='destructive'`) opening `<ConfirmModal/>` (*"Confirm Deactivation"* → *"Yes, deactivate my account"*).
- **Gating**: Shown **only** when `this.props.user.auth_service === '' && this.props.enableUserDeactivation && !this.props.adminMode` (`user_settings_advanced.tsx#L601`).
- **Storage**: No preference stored; mutates user `delete_at` and revokes sessions.
- **App Effects**:
  - `handleDeactivateAccountSubmit()` (`user_settings_advanced.tsx#L120-L138`) calls `updateUserActive(userId, false)` (`PUT /api/v4/users/{user_id}/active`), then `revokeAllSessionsForUser(userId)` (`POST /api/v4/users/{user_id}/sessions/revoke/all`), and finally `emitUserLoggedOutEvent()`.

---

## 5. Cross-Reference with Current Repo (`ChotaMatter`)

Read-only inspection of `src/settings.rs`, `src/composer.rs`, `src/chat.rs`, `src/mattermost.rs`, `src/session_store.rs`, and `src/main.rs`:

- **Settings Modal & Tab Plumbing (`src/settings.rs`, `src/main.rs`)**:
  - `UserSettingsTab` (`src/settings.rs#L45-L48`) currently has `Display` and `Sidebar`. The modal navigation rail (`src/settings.rs#L2068-L2083`) and content switcher (`src/settings.rs#L2098-L2151`) do **not** yet have `UserSettingsTab::Advanced`.
  - `PendingSettingsSave::Preferences` (`src/settings.rs#L763-L775`, `#L970-L993`) and `mattermost::save_preferences` (`src/mattermost.rs#L1019-L1027`, called in `src/main.rs#L3281-L3283`) already implement optimistic preference updates, `PUT /api/v4/users/{user_id}/preferences`, and rollback on error, making `advanced_settings` preferences straightforward to add.
- **Already Implemented Behaviors vs. Hardcoded Defaults**:
  1. **Composer Enter vs. Ctrl/Cmd+Enter (`send_on_ctrl_enter`, `code_block_ctrl_enter`)**:
     - `ComposerState::new` (`src/composer.rs#L211-L216`) hardcodes `.submit_on_enter(true)` on `TextareaState` and does not read `advanced_settings / send_on_ctrl_enter` or `code_block_ctrl_enter`.
  2. **Post Formatting (`formatting`)**:
     - `src/chat.rs` renders post bodies and attachments unconditionally via `TextView::markdown(...)` (`src/chat.rs#L1584-L1589`, `#L1970`); `advanced_settings / formatting` is not read or used to bypass Markdown rendering.
     - *(Note: `ComposerState::show_formatting` at `src/composer.rs#L140`, `#L1640` toggles the composer's Markdown formatting toolbar via `Ctrl+Alt+T`, which is distinct from `advanced_settings / formatting`.)*
  3. **Join/Leave System Messages (`join_leave`)**:
     - `Post::is_system()` (`src/mattermost.rs#L646-L648`) detects `system_*` posts, and `src/chat.rs#L789-L798` renders all system posts as `TimelineRow::SystemMessage`. There is no `advanced_settings / join_leave` filter or `EnableJoinLeaveMessageByDefault` config fallback yet.
  4. **Unread Scroll Position (`unread_scroll_position`)**:
     - `src/chat.rs#L780-L785` inserts `TimelineRow::NewMessagesSeparator`, but `advanced_settings / unread_scroll_position` is not read to choose between scrolling to `NewMessagesSeparator` (`start_from_left_off`) vs. the newest message (`start_from_newest`).
  5. **Server-Synced Drafts (`sync_drafts`) & Deactivate Account**:
     - Neither server-synced drafts (`AllowSyncedDrafts` / `sync_drafts`) nor self-deactivation (`PUT /api/v4/users/{id}/active` + `POST /api/v4/users/{id}/sessions/revoke/all`) is implemented yet.
  6. **Local Desktop Shell Settings (`mattermost/desktop` `advanced`)**:
     - `src/session_store.rs#L1-L60` only persists `{server_url, token}` in the OS keyring (`keyring` crate). There is no local `config.json` for `logLevel`, `enableMetrics`, `enableSentry`, `enableSessionAttributes`, or `enableHardwareAcceleration`.
- **Scoping Notes for `ChotaMatter` (GPUI Native Desktop Client)**:
  - **Direct fit for `UserSettingsTab::Advanced`**: `send_on_ctrl_enter` + `code_block_ctrl_enter`, `formatting`, `join_leave`, `unread_scroll_position`, `sync_drafts` (when `AllowSyncedDrafts === "true"`), and `Deactivate Account` (when `auth_service.is_empty()` and `EnableUserDeactivation === "true"`).
  - **Web/Electron-only items to omit or defer**: `Performance Debugging -> Disable Client-side Plugins` (ChotaMatter does not run Mattermost web plugins), and `mattermost/desktop`'s Electron-specific `enableHardwareAcceleration` / `enableSentry` / `enableMetrics` (which belong to Electron's Chromium/Node shell rather than GPUI).
