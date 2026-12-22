# Mattermost Top-Right Profile & Status Menu (`UserAccountMenu`) — Primary-Source Research

**Pinned Upstream Revisions**
- **`mattermost/mattermost`** (default branch `master`): `909513e958230e26a2f5652025b686dbfca6e036`
- **`mattermost/desktop`** (default branch `master`): `5ee33b8698c53b033afb973a1c8b570edf63848d`

---

## 1. Architecture & Repo Boundary (`mattermost/desktop` vs `mattermost/mattermost`)

The top-right global header profile/status menu (`UserAccountMenu`)—along with custom status, presence states, timed Do Not Disturb, the Profile/Security modal, and log-out—belongs **entirely to `mattermost/mattermost`** (the web app rendered inside the Electron `WebContentsView`).

### 1.1 `mattermost/mattermost`: Global Header → `UserAccountMenu`

- **Global Header Right Controls**: `mattermost/mattermost: webapp/channels/src/components/global_header/right_controls/right_controls.tsx#L46-L74` renders `<PlanUpgradeButton/>`, Channels-specific `<AtMentionsButton/>` + `<SavedPostsButton/>` + `<SettingsButton/>`, and `<UserAccountMenu/>` (`right_controls.tsx#L71`) at the far right of the global header.
- **Account Menu Container**: `mattermost/mattermost: webapp/channels/src/components/user_account_menu/user_account_menu.tsx#L35-L137` (connected to Redux in `user_account_menu/index.ts#L22-L61`) renders the avatar/status trigger button (`#userAccountMenuButton`) and dropdown menu (`#userAccountMenu`, width `264px`).

### 1.2 `mattermost/desktop`: Electron Shell Boundary

- `mattermost/desktop` renders top-level multi-server/tab chrome (`TopBar`, `TabBar`, `ServerDropdownButton`, `MainPage`) under `src/renderer/components/` and does **not** implement a user profile menu, status picker, or custom status modal.
- `mattermost/desktop` only participates at two IPC boundaries exposed via `window.desktopAPI` (`mattermost/desktop: src/app/preload/externalAPI.ts#L83-L86`; consumed in `mattermost/mattermost: webapp/channels/src/utils/desktop_api.ts#L281-L282`):
  1. **User Activity**: `onUserActivityUpdate` (`USER_ACTIVITY_UPDATE`) forwards OS idle/activity events from `UserActivityMonitor.ts` to the web app for automatic Away detection.
  2. **Logout Signal**: `onLogout` sends `TAB_LOGIN_CHANGED` (`false`) to the Electron main process when `DesktopApp.signalLogout()` is called during web-app logout.

---

## 2. `UserAccountMenu` Structure & Item Order

### 2.1 Trigger Button (`UserAccountMenuButton`)

- **File**: `mattermost/mattermost: webapp/channels/src/components/user_account_menu/user_account_menuButton.tsx#L22-L62`
- Renders inside `<Menu.Container>` (`user_account_menu.tsx#L50-L66`):
  1. `<CustomStatusEmoji showTooltip={true} onClick={openCustomStatusModal}/>` — clicking the custom status emoji directly opens `CustomStatusModal` (`event.stopPropagation()` prevents opening the dropdown).
  2. `<Avatar size='sm' url={profilePicture}/>` — fetched via `Client4.getProfilePictureUrl(userId, currentUser?.last_picture_update)` (`user_account_menu/index.ts#L38`).
  3. `<StatusBadge/>` — mapped via `getStatusBadgeProps(status || UserStatuses.OFFLINE, formatMessage, 'sm')`.
  4. Screen-reader description (`#userAccountMenuButtonDescribedBy`): announces `"Status is \"Online\"."`, `"Away"`, `"Do not disturb"`, `"Offline"`, or `"Out of office"`.

### 2.2 Menu Item Render Order (`user_account_menu.tsx#L79-L135`)

1. `<UserAccountNameMenuItem/>` — Avatar (`lg`) + full name (`first_name last_name`) and `@username` (or `@username` alone if no first/last name). Clicking opens `UserSettingsModal` with `isContentProductSettings: false` (`user_account_name_menuitem.tsx#L26-L32`).
2. `<Menu.Separator/>`
3. *(Conditional: only when `status === 'ooo'`)* `<UserAccountOutOfOfficeMenuItem/>` + `<Menu.Separator/>`
4. *(Conditional: when `isCustomStatusEnabled` (`config.EnableCustomUserStatuses === 'true'`))*
   - If no active non-expired custom status: `<UserAccountSetCustomStatusMenuItem/>` (*"Set custom status"*)
   - Else: `<UserAccountCustomStatusMenuItem/>` (emoji + text + expiry time + clear `×` button)
   - Followed by `<Menu.Separator/>`
5. `<UserAccountOnlineMenuItem/>` (*"Online"*, `role='menuitemradio'`)
6. `<UserAccountAwayMenuItem/>` (*"Away"*, `role='menuitemradio'`)
7. `<UserAccountDndMenuItem/>` (*"Do not disturb"*, `role='menuitemradio'`, `<Menu.SubMenu>` with timed presets)
8. `<UserAccountOfflineMenuItem/>` (*"Offline"*, `role='menuitemradio'`)
9. `<Menu.Separator/>`
10. `<UserAccountProfileMenuItem/>` (*"Profile"*)
11. `<Menu.Separator/>`
12. `<UserAccountLogoutMenuItem/>` (*"Log out"*)

---

## 3. Detailed Catalogue of Menu Items & Flows

### 3.1 Set Custom Status (`CustomStatusModal`)

- **Menu Items**:
  - **Not set**: `user_account_set_custom_status_menuitem.tsx#L15-L35` renders `<EmojiIcon/>` + *"Set custom status"*, opening `CustomStatusModal` (`ModalIdentifiers.CUSTOM_STATUS`).
  - **Set**: `user_account_custom_status_menuitem.tsx#L32-L159` renders `<CustomStatusEmoji/>`, `<CustomStatusText/>`, optional `<ExpiryTime/>` in brackets (when `duration !== ''` and `expires_at` is set), and a trailing clear `<button>` (`icon-close-circle`, *"Clear custom status"*) that calls `event.stopPropagation()` and dispatches `unsetCustomStatus()` (or `<PulsatingDot/>` if first-time tutorial dot is active).
- **Modal Component**: `mattermost/mattermost: webapp/channels/src/components/custom_status/custom_status_modal.tsx#L113-L426`
  - **Gating**: Shown when `config.EnableCustomUserStatuses === 'true'` (`selectors/views/custom_status.ts#L77-L80`).
  - **Emoji & Text Input** (`custom_status_modal.tsx#L188-L190`, `#L376-L403`):
    - Emoji picker button via `useEmojiPicker`. If text is entered without selecting an emoji, defaults to `'speech_balloon'` (`custom_status_modal.tsx#L188`).
    - Text input (`MaxLengthInput`) capped at `CUSTOM_STATUS_TEXT_CHARACTER_LIMIT = 100` (`custom_status_modal.tsx#L50`).
    - Confirm button (*"Set Status"*) is disabled when `!emoji && !text` or `text.length > 100` (`custom_status_modal.tsx#L323`).
    - Cancel button (*"Clear Status"*) dispatches `unsetCustomStatus()` when a custom status is currently set (`custom_status_modal.tsx#L227`, `#L358-L369`).
  - **Default Presets (`defaultCustomStatusSuggestions`)** (`custom_status_modal.tsx#L69-L110`):
    1. `:calendar:` *"In a meeting"* — `one_hour`
    2. `:hamburger:` *"Out for lunch"* — `thirty_minutes`
    3. `:sneezing_face:` *"Out sick"* — `today`
    4. `:house:` *"Working from home"* — `today`
    5. `:palm_tree:` *"On a vacation"* — `this_week`
    - Default suggestions whose `text` already appears in `recentCustomStatuses` are filtered out (`custom_status_modal.tsx#L288-L295`).
  - **Recent Statuses**:
    - Read by `getRecentCustomStatuses` (`selectors/views/custom_status.ts#L61-L75`) from user preference `category: 'custom_status'`, `name: 'recent_custom_statuses'` (JSON array, max 5 items on server, deduplicated by `text`).
    - Each recent item has a clear button that dispatches `removeRecentCustomStatus(status)` (`custom_status_modal.tsx#L237`).
  - **Clear After / Expiration (`ExpiryMenu`)**:
    - **File**: `mattermost/mattermost: webapp/channels/src/components/custom_status/expiry_menu.tsx#L38-L132`
    - Default duration for a new status: `CustomStatusDuration.TODAY` (`'today'`, `custom_status_modal.tsx#L112`).
    - Options (`CustomStatusDuration` enum & `calculateExpiryTime()` in `custom_status_modal.tsx#L205-L225`):
      - `''` (`DONT_CLEAR`, *"Don't clear"*): `expires_at` omitted.
      - `'thirty_minutes'` (*"30 minutes"*): `now + 30m` (seconds/ms zeroed).
      - `'one_hour'` (*"1 hour"*): `now + 1h` (seconds/ms zeroed).
      - `'four_hours'` (*"4 hours"*): `now + 4h` (seconds/ms zeroed).
      - `'today'` (*"Today"*): `moment().endOf('day').add(1, 'minute')` (seconds/ms zeroed).
      - `'this_week'` (*"This week"*): `moment().endOf('week')`.
      - `'custom_date_time'` → normalized to `'date_and_time'` on save (`custom_status_modal.tsx#L190`) (*"Choose date and time"*): opens `<DateTimeInput/>` for custom `customExpiryTime`.
  - **Storage**: Stored on the user object as JSON string in `user.props.customStatus` (`selectors/views/custom_status.ts#L28-L37`). Client checks expiration locally via `isCustomStatusExpired` (`selectors/views/custom_status.ts#L42-L55`).

### 3.2 Presence Statuses: Online, Away, Offline, Out of Office

- **Files**:
  - `user_account_online_menuitem.tsx#L28-L89` (`UserStatuses.ONLINE` = `'online'`)
  - `user_account_away_menuitem.tsx#L28-L89` (`UserStatuses.AWAY` = `'away'`)
  - `user_account_offline_menuitem.tsx#L28-L89` (`UserStatuses.OFFLINE` = `'offline'`)
  - `user_account_out_of_office_menuitem.tsx#L25-L78` (`UserStatuses.OUT_OF_OFFICE` = `'ooo'`, shown only when already `'ooo'`; clicking switches to `'online'`).
- **Behavior**:
  - Dispatches `setStatus({user_id: props.userId, status: <status>})`.
  - **Out-of-Office Confirmation (`ResetStatusModal`)**: `user_account_menu.tsx#L47` computes `shouldConfirmBeforeStatusChange = props.autoResetPref === '' && props.status === UserStatuses.OUT_OF_OFFICE`. When true, clicking Online/Away/DND/Offline/OOO opens `ResetStatusModal` (`ModalIdentifiers.RESET_STATUS`, `components/reset_status_modal/reset_status_modal.tsx#L163-L257`), which confirms disabling automatic replies before calling `setStatus` (and optionally saves `Preferences.CATEGORY_AUTO_RESET_MANUAL_STATUS`).

### 3.3 Do Not Disturb (DND & Timed DND)

- **File**: `mattermost/mattermost: webapp/channels/src/components/user_account_menu/user_account_dnd_menuitem.tsx#L37-L315`
- **Primary & Secondary Label**:
  - When not DND: *"Disables all notifications"*.
  - When DND: dynamically formats `dnd_end_time` (`getDndEndTimeForUserId`, `dnd_menuitem.tsx#L134-L178`):
    - `0` or unset → *"Until indefinitely"*
    - Today → *"Until {time}"*
    - Tomorrow → *"Until tomorrow {time}"*
    - Later → *"Until {lll}"*
- **Submenu (`Clear after:`)** (`dnd_menuitem.tsx#L223-L305`):
  - *"Don't clear"* → `dnd_end_time: 0` (`moment(0).utc().unix()`)
  - *"30 mins"* → `now + 30m`
  - *"1 hour"* → `now + 1h`
  - *"2 hours"* → `now + 2h`
  - *"Tomorrow"* → next day 09:00 in user timezone (`{shortDay}, {shortTime}`)
  - *"Choose date and time"* → opens `DndCustomTimePicker` (`ModalIdentifiers.DND_CUSTOM_TIME_PICKER`, `components/dnd_custom_time_picker_modal/dnd_custom_time_picker_modal.tsx#L37-L149`) with `<DateTimeInput/>` and *"Disable Notifications"* confirm button.
- **Timestamp Unit**: `dnd_end_time` is **Unix seconds** (`int64`), unlike millisecond timestamps elsewhere in Mattermost (`server/public/model/status.go#L32-L34`).
- **Server Expiry**: `UpdateDNDStatusOfUsers` (`server/channels/app/status.go#L67-L82`) runs every `DNDExpiryInterval = 1 * time.Minute` (`model/status.go#L22`) to revert expired timed DND statuses and broadcast updates.

### 3.4 Profile (`UserSettingsModal` in Profile Mode)

- **Menu Item**: `user_account_profile_menuitem.tsx#L28-L82` (*"Profile"*, `<AccountOutlineIcon/>`).
  - Dispatches `openModal({modalId: ModalIdentifiers.USER_SETTINGS, dialogType: UserSettingsModal, dialogProps: {isContentProductSettings: false, focusOriginElement: 'userAccountMenuButton'}})` (`#L47-L54`).
  - If the *"Complete Your Profile"* onboarding task is `STARTED`, marks it `FINISHED` via `savePreferences` (`#L34-L44`, `#L56-L58`).
- **Modal Structure** (`user_settings/modal/user_settings_modal.tsx#L292-L308`, `#L332-L334`; `user_settings/index.tsx#L34-L59`):
  - Title: *"Profile"* (`user.settings.modal.title`).
  - Tabs (`getProfileSettingsTab()`):
    1. **`profile` (*"Profile Settings"*)** → `<GeneralTab/>` (`user_settings/general/user_settings_general.tsx#L1855-L1862`): Name, Nickname, Username, Position, Email, Custom Attributes, Profile Picture.
    2. **`security` (*"Security"*)** → `<SecurityTab/>` (`user_settings/security/`): Password, MFA, Sign-in Method, Active Sessions, Access History / Personal Access Tokens.

### 3.5 Log Out

- **Menu Item**: `user_account_logout_menuitem.tsx#L13-L35` (*"Log out"*, `<ExitToAppIcon/>`) calls `emitUserLoggedOutEvent()` (`actions/global_actions.tsx#L271-L294`).
- **Logout Sequence** (`global_actions.tsx#L271-L294` & `mattermost-redux/actions/users.ts#L99-L113`):
  1. Sets `LocalStorageStore.setWasLoggedIn(false)` (when `userAction` is `true`) so the login page does not show a session-expired banner.
  2. Dispatches `logout()`:
     - Dispatches `UserTypes.LOGOUT_REQUEST`.
     - Calls `await Client4.logout()` (`POST /api/v4/users/logout`), clearing `Client4.token` and `Client4.serverVersion` (`client4.ts#L924-L937`). Swallows network errors so local logout always proceeds.
     - Dispatches `UserTypes.LOGOUT_SUCCESS`.
  3. Signals other tabs/desktop: `BrowserStore.signalLogout()` and `DesktopApp.signalLogout()`.
  4. Clears notification banner state (`BrowserStore.clearHideNotificationPermissionRequestBanner()`), closes WebSocket (`WebsocketActions.close()`), clears user cookie (`clearUserCookie()`), and navigates to `redirectTo` (`'/'`).

---

## 4. REST API v4 Endpoints, Payloads, & Server Handlers

| Action | Client4 / Redux | HTTP Method & Path | Request / Response Schema | Server Handler (`server/channels/api4/`) |
| :--- | :--- | :--- | :--- | :--- |
| Set Online / Away / Offline / DND | `setStatus` → `Client4.updateStatus` (`client4.ts#L1227-L1232`) | `PUT /api/v4/users/{user_id}/status` | Req: `{"user_id": string, "status": "online"\|"away"\|"dnd"\|"offline", "dnd_end_time"?: int64, "manual"?: bool, "last_activity_at"?: int64}`<br>Resp: `model.Status` JSON | `InitStatus` → `updateUserStatus` (`status.go#L92-L140`) |
| Set Custom Status | `setCustomStatus` → `Client4.updateCustomStatus` (`client4.ts#L1234-L1239`) | `PUT /api/v4/users/{user_id}/status/custom` (`'me'` in Client4) | Req: `{"emoji": string, "text": string, "duration"?: ""\|"thirty_minutes"\|"one_hour"\|"four_hours"\|"today"\|"this_week"\|"date_and_time", "expires_at"?: RFC3339}`<br>Resp: `{"status": "OK"}` | `InitStatus` → `updateUserCustomStatus` (`status.go#L142-L173`) |
| Clear Custom Status | `unsetCustomStatus` → `Client4.unsetCustomStatus` (`client4.ts#L1241-L1246`) | `DELETE /api/v4/users/{user_id}/status/custom` (`'me'` in Client4) | Req: empty<br>Resp: `{"status": "OK"}` | `InitStatus` → `removeUserCustomStatus` (`status.go#L175-L197`) |
| Remove Recent Custom Status | `removeRecentCustomStatus` → `Client4.removeRecentCustomStatus` (`client4.ts#L1248-L1253`) | `POST /api/v4/users/{user_id}/status/custom/recent/delete` (also `DELETE .../recent`) | Req: `CustomStatus` JSON<br>Resp: `{"status": "OK"}` | `InitStatus` → `removeUserRecentCustomStatus` (`status.go#L199-L227`) |
| Log Out | `logout` → `Client4.logout` (`client4.ts#L924-L937`) | `POST /api/v4/users/logout` | Req: empty<br>Resp: `{"status": "OK"}` + clears session cookie & revokes server session | `logout` / `Logout` (`user.go#L2581-L2630`) |

**Server-Side Notes**:
- `updateUserStatus` (`status.go#L105-L123`): Validates `status.UserId == c.Params.UserId` and `SessionHasPermissionToUser`. If current status is `ooo` and new status is not `ooo`, disables the auto-responder (`DisableAutoResponder`).
- `updateUserCustomStatus` (`status.go#L148-L173`): Returns `501 Not Implemented` (`api.custom_status.disabled`) if `TeamSettings.EnableCustomUserStatuses` is false; validates non-empty emoji or text, valid duration/expiration (`AreDurationAndExpirationTimeValid()`), and that the emoji exists (`confirmEmojiExists`).

---

## 5. WebSocket Events & Real-Time Sync

- **`status_change`** (`WebSocketEvents.StatusChange`, `websocket_actions.ts#L637-L639`, `#L2113-L2118`):
  - Payload: `{user_id: string, status: string, ...}`.
  - Dispatches `UserTypes.RECEIVED_STATUSES` with `{[msg.data.user_id]: msg.data.status}`.
- **`user_updated`** (`WebSocketEvents.UserUpdated`, `websocket_actions.ts#L537-L539`, `#L1995-L2027`):
  - Fired when `SetCustomStatus`, `RemoveCustomStatus`, or profile edits call `a.UpdateUser(rctx, user, true)` (`server/channels/app/status.go#L104`, `#L123`).
  - Note that `setCustomStatus` and `unsetCustomStatus` in `mattermost-redux` (`actions/users.ts#L725-L738`) do **not** update Redux on HTTP response—they rely on `user_updated` (for `user.props.customStatus`) and `preferences_changed` (for `recent_custom_statuses`) over WebSocket to update the UI across all sessions.

---

## 6. Current Local Repo State (`ChotaMatter`)

- **Presence Status Reading & Rendering**: `src/mattermost.rs` defines `UserStatus` (`#L480`) and `fetch_user_statuses` (`POST /api/v4/users/status/ids`, `#L1383`), `src/websocket.rs` handles `status_change` (`#L198`, `#L350`) and `user_updated`, and `src/sidebar.rs` renders the status dot (`status_color`, `#L40`) and a Sign Out button (`#L260` → `MainView::sign_out` in `src/main.rs#L3229`).
- **Missing vs Upstream `UserAccountMenu`**: There is currently no top-right `UserAccountMenu` dropdown, no `PUT /api/v4/users/{user_id}/status` (Online/Away/DND/Offline or timed DND), no custom status (`PUT/DELETE /api/v4/users/{user_id}/status/custom`), and no Profile/Security settings modal.
