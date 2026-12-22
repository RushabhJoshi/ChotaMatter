# Mattermost Settings Modal & Display Section — Primary-Source Research

**Pinned Upstream Revisions**
- **`mattermost/mattermost`** (default branch `master`): `3463b82610ba822172a28026c61dc15b2f45537b`
- **`mattermost/desktop`** (default branch `master`): `25f2b979d37529f6be28243c695977ad3a8eec62`

---

## 1. Architecture & Repo Boundary (`mattermost/desktop` vs `mattermost/mattermost`)

The Settings modal opened from the global header "cog" icon belongs **entirely to `mattermost/mattermost`** (the web app rendered inside the Electron `WebContentsView`). `mattermost/desktop` has its own separate native Settings modal for Electron shell configuration and does **not** implement a Display section; instead, it bridges OS dark mode and server theme colors via IPC.

### 1.1 `mattermost/mattermost`: Cog Icon → `UserSettingsModal` → Display Tab

1. **Cog Icon (`SettingsButton`)**:
   - Connected wrapper: `mattermost/mattermost: webapp/channels/src/components/global_header/right_controls/settings_button/index.ts#L1-L20` binds `openModal` from `actions/views/modals`.
   - Component: `mattermost/mattermost: webapp/channels/src/components/global_header/right_controls/settings_button/settings_button.tsx#L24-L50` renders an `IconButton` with `<SettingsOutlineIcon/>` and `aria-label='Settings'`.
   - Clicking it dispatches (`settings_button.tsx#L42-L44`):
     ```ts
     props.actions.openModal({
         modalId: ModalIdentifiers.USER_SETTINGS,
         dialogType: UserSettingsModal,
         dialogProps: {isContentProductSettings: true, focusOriginElement: 'settings_button'},
     });
     ```
2. **Modal Shell (`UserSettingsModal`)**:
   - `mattermost/mattermost: webapp/channels/src/components/user_settings/modal/user_settings_modal.tsx#L63-L440`.
   - Because `isContentProductSettings` is `true`, `getUserSettingsTabs()` (`user_settings_modal.tsx#L262-L290`) populates the left sidebar (`SettingsSidebar`) with 4 built-in tabs (`notifications`, `display`, `sidebar`, `advanced`) plus any plugin tabs (`getPluginsSettingsTab()`, `user_settings_modal.tsx#L310-L319`). (When `isContentProductSettings` is `false`, `getProfileSettingsTab()` shows `profile` and `security` instead.)
   - Selecting `display` sets `active_tab: 'display'` and renders `<UserSettings activeTab='display' .../>`, which mounts `<DisplayTab/>` (`mattermost/mattermost: webapp/channels/src/components/user_settings/index.tsx#L74-L88`).

### 1.2 `mattermost/desktop`: Separate Shell Settings Modal & Theme Syncing

1. **Desktop Settings Modal (`SettingsModal`)**:
   - Entrypoint: `mattermost/desktop: src/renderer/modals/settings/settings.tsx#L11-L35` mounts `<SettingsModal/>` inside a dedicated Electron modal window (`setupDarkMode()`).
   - Component: `mattermost/desktop: src/renderer/components/SettingsModal/index.tsx#L26-L160` reads local configuration via `window.desktop.getLocalConfiguration()` (`SettingsModal/index.tsx#L43-L47`) and persists changes locally via `window.desktop.updateConfiguration(saveQueue)` (`SettingsModal/index.tsx#L91-L94`) — **no Mattermost server REST calls are made**.
   - Categories in `mattermost/desktop: src/renderer/components/SettingsModal/definition.tsx`:
     - `general` (`definition.tsx#L39-L273`)
     - `notifications` (`definition.tsx#L274-L327`)
     - `language` (`definition.tsx#L328-L360+`)
     - There is **no Display section**.
2. **Display-Adjacent Desktop Settings (`definition.tsx`)**:
   - `trayIconTheme` (`definition.tsx#L130-L160`): Tray icon theme (`default` / `light` / `dark`), triggers `Tray.refreshImages(newConfig.trayIconTheme)` in `mattermost/desktop: src/main/app/config.ts#L101-L103`.
   - `themeSyncing` (`definition.tsx#L161-L178`): *"Synchronize Desktop App theme with server"* checkbox. Controls whether `ThemeManager` applies the active server's theme to the desktop shell.
   - `startInFullscreen` (`definition.tsx#L205-L224`, non-Linux): *"Open app in full screen"*, read by `mattermost/desktop: src/app/mainWindow/mainWindow.ts#L184-L186`.
   - `useNativeTitleBar` (`definition.tsx#L225-L250`, Linux only): *"Use native title bar"*, applied to `BrowserWindow` `frame` / `titleBarStyle` / `titleBarOverlay` in `mattermost/desktop: src/app/windows/baseWindow.ts#L40-L51` and `baseWindow.ts#L233-L237`.
3. **Theme Syncing & Dark Mode IPC Pipeline**:
   - **Preload (`externalAPI.ts`)**: `mattermost/desktop: src/app/preload/externalAPI.ts#L71-L157` exposes `window.desktopAPI`:
     - `reactAppInitialized()` (`externalAPI.ts#L76-L79`) calls `getThemeValues()` (`externalAPI.ts#L230-L258`), reading CSS custom properties (`--sidebar-bg`, `--center-channel-bg`, etc.) from `document.body` and sending `UPDATE_SERVER_THEME` via `ipcRenderer.send`.
     - `updateTheme(theme)` (`externalAPI.ts#L103`) sends `UPDATE_THEME`.
     - `getDarkMode()` (`externalAPI.ts#L104`) invokes `GET_DARK_MODE`; `onDarkModeChanged(listener)` (`externalAPI.ts#L105`) subscribes to `DARK_MODE_CHANGE`.
   - **Internal Preload (`internalAPI.js`)**: `mattermost/desktop: src/app/preload/internalAPI.js#L219-L232` exposes `getTheme`, `onDarkModeChange`, `onThemeChange` (`UPDATE_THEME`), and `onResetTheme` (`RESET_THEME`) to desktop renderer modals (consumed by `mattermost/desktop: src/renderer/modals/darkMode.ts#L6-L19`).
   - **WebContents & ThemeManager**:
     - `mattermost/desktop: src/app/views/webContentsManager.ts#L70-L75` listens for `UPDATE_SERVER_THEME`, `UPDATE_THEME`, and `nativeTheme.on('updated', ...)`:
       - `handleUpdateServerTheme` / `handleUpdateTheme` (`webContentsManager.ts#L305-L327`) forward the theme to `ServerManager.updateTheme(view.serverId, theme)` (or `ThemeManager.updatePopoutTheme` for popouts).
       - `handleDarkModeChanged` (`webContentsManager.ts#L329-L331`) broadcasts `DARK_MODE_CHANGE` to all views.
     - `mattermost/desktop: src/main/themeManager.ts#L26-L184`: When `Config.themeSyncing` is `true`, `updateMainViews()` (`themeManager.ts#L104-L128`) sets Electron's `nativeTheme.themeSource` (`'system'` if `theme.isUsingSystemTheme`, otherwise `'light'` or `'dark'` via `isLightColor(theme.centerChannelBg)`) and sends `UPDATE_THEME` to all main/popout views. When `Config.themeSyncing` is `false`, `handleEmitConfiguration` (`themeManager.ts#L65-L90`) resets `nativeTheme.themeSource = 'system'` and sends `RESET_THEME`.

---

## 2. Settings Modal & Display Tab Structure

### 2.1 Modal Tab & Section State Machine (`UserSettingsModal`)

- **File**: `mattermost/mattermost: webapp/channels/src/components/user_settings/modal/user_settings_modal.tsx`
- **State** (`user_settings_modal.tsx#L53-L61`):
  - `active_tab`: defaults to `'notifications'` when `isContentProductSettings` is `true` (`user_settings_modal.tsx#L73`).
  - `active_section`: `''` (no section expanded) or a section key string.
  - `requireConfirm` / `customConfirmAction` (`user_settings_modal.tsx#L64-L66`, `#L408-L411`): prevents closing or switching tabs/sections when unsaved changes exist (used by `ThemeSetting` live preview), prompting `<ConfirmModal/>` (`user_settings_modal.tsx#L423-L436`).
- **Section Switching**: `updateSection(section, skipConfirm)` (`user_settings_modal.tsx#L254-L260`) updates `active_section`. Only one section can be expanded (`SettingItemMax`) at a time; all other sections render collapsed (`SettingItem` / `SettingItemMin`).
- **Admin Mode**: When `adminMode` is `true` and `userID` is provided (`user_settings_modal.tsx#L108-L117`), the modal fetches the target user (`getUser`) and their preferences (`getUserPreferences`) and passes `userPreferences` down to `UserSettingsDisplay`.

### 2.2 Display Tab Container (`user_settings/display/`)

- **Redux Connector**: `mattermost/mattermost: webapp/channels/src/components/user_settings/display/index.ts#L39-L118`
  - `makeMapStateToProps()` (`index.ts#L39-L105`) reads server config (`getConfig`), license (`getLicense`), user profile (`getUser`), user timezone (`getCurrentTimezoneFull` / `getTimezoneForUserProfile`), available locales (`getLanguages`), and all `display_settings` preferences via `get(state, Preferences.CATEGORY_DISPLAY_SETTINGS, ...)`.
  - `mapDispatchToProps()` (`index.ts#L107-L116`) binds `autoUpdateTimezone`, `savePreferences`, `updateMe`, and `patchUser`.
- **Main Component**: `mattermost/mattermost: webapp/channels/src/components/user_settings/display/user_settings_display.tsx#L156-L1267`
  - **State Hydration**: `getDisplayStateFromProps(props)` (`user_settings_display.tsx#L39-L55`) copies 13 display preference/profile fields into component state. `componentDidUpdate` (`user_settings_display.tsx#L193-L197`) calls `this.updateState()` if `teammateNameDisplay` changes.
  - **Auto-Timezone Side Effect**: `componentDidMount()` (`user_settings_display.tsx#L185-L191`) dispatches `actions.autoUpdateTimezone(getBrowserTimezone())` if `shouldAutoUpdateTimezone` is truthy.
  - **Generic Radio Section Builder**: `createSection(props)` (`user_settings_display.tsx#L390-L631`) renders a `<SettingItem/>` whose expanded `max` view is a `<SettingItemMax/>` with 2 or 3 `<Radio/>` inputs (and optional `<Checkbox/>` `childOption`).
    - Clicking **Save** in any standard radio section invokes `handleSubmit` (`user_settings_display.tsx#L229-L325`), which batches **all 12 `display_settings` preferences** in `this.state` into a single `savePreferences(userId, preferences)` call and collapses the section (`this.updateSection('')`).
    - Clicking **Cancel** calls `updateSection('')` (`user_settings_display.tsx#L376-L379`), which resets `this.state` from `this.props` via `updateState()`.
- **Dedicated Subcomponents** (each manages its own expanded `SettingItemMax` and save handler):
  1. `user_settings_theme/` (`user_settings_theme/index.ts`, `user_settings_theme.tsx`) — Theme & OS sync.
  2. `manage_timezones/` (`manage_timezones/manage_timezones.tsx`) — Automatic vs Manual timezone.
  3. `wysiwyg_editor_section/` (`wysiwyg_editor_section/wysiwyg_editor_section.tsx`) — Rich text vs Markdown editor.
  4. `render_emoticons_as_emoji/` (`render_emoticons_as_emoji/render_emoticons_as_emoji.tsx`) — Emoticons to emoji rendering.
  5. `manage_languages/` (`manage_languages/manage_languages.tsx`) — Interface language selector.

---

## 3. API Calls, Persistence & Real-Time Sync

### 3.1 REST API v4 Endpoints Triggered by Display Settings

| Action / Trigger | Redux Action | `Client4` Method | HTTP Method & Path | Request / Response | Go Server Handler (`server/channels/api4/`) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Save standard Display preferences, `wysiwyg_editor`, `render_emoticons_as_emoji` | `savePreferences(userId, prefs)` (`actions/preferences.ts#L73-L97`) | `Client4.savePreferences` (`client4.ts#L3105-L3110`) | `PUT /api/v4/users/{user_id}/preferences` | Body: `PreferenceType[]` (max 100); Resp: `StatusOK` | `InitPreference` → `updatePreferences` (`preference.go#L18`, `#L90-L150`) |
| Save Theme / OS Theme Sync (`theme`, `sync_theme_with_os`, `light_theme`, `dark_theme`) | `saveTheme` / `saveSystemThemePreferences` (`actions/preferences.ts#L99-L155`) | `Client4.savePreferences` (`client4.ts#L3105-L3110`) | `PUT /api/v4/users/{user_id}/preferences` | Body: `PreferenceType[]`; Resp: `StatusOK` | `updatePreferences` (`preference.go#L90-L150`) |
| Delete team-specific themes ("Apply new theme to all my teams") | `deleteTeamSpecificThemes(userId)` (`actions/preferences.ts#L157-L190`) | `Client4.deletePreferences` (`client4.ts#L3126-L3131`) | `POST /api/v4/users/{user_id}/preferences/delete` | Body: `PreferenceType[]` (batched by 100); Resp: `StatusOK` | `InitPreference` → `deletePreferences` (`preference.go#L19`, `#L152-L183`) |
| Save Language (`locale`), Timezone (`timezone`), or Share Last Active (`props.show_last_active`) | `updateMe(user)` / `patchUser(user)` (`actions/users.ts#L957-L977`, `#L1025-L1039`) | `Client4.patchMe` (`client4.ts#L686-L691`) / `Client4.patchUser` (`client4.ts#L693-L698`) | `PUT /api/v4/users/me/patch` or `PUT /api/v4/users/{user_id}/patch` | Body: `Partial<UserProfile>` (`locale`, `timezone`, or `props`); Resp: `UserProfile` | `patchUser` (`user.go#L49`, `#L1586-L1606`) |
| Bootstrap / Admin-mode hydration | `getMyPreferences`, `getUserPreferences`, `getMe`, `getUser`, `getClientConfig` | `Client4.getMyPreferences` (`#L3112`), `getUserPreferences` (`#L3119`), `getMe` (`#L1059`) | `GET /api/v4/users/{user_id}/preferences`, `GET /api/v4/users/me`, `GET /api/v4/config/client` | Resp: `PreferenceType[]`, `UserProfile`, `map[string]string` | `getPreferences` (`preference.go#L17`, `#L24-L44`), `getClientConfig` (`config.go#L287-L298`) |

> [!NOTE]
> `savePreferences` (`actions/preferences.ts#L73-L97`) dispatches `PreferenceTypes.RECEIVED_PREFERENCES` (or `RECEIVED_USER_PREFERENCES` in admin mode) **optimistically** before `Client4.savePreferences` resolves, rolling back with `DELETED_PREFERENCES` on error. In contrast, `saveTheme` / `saveSystemThemePreferences` (`actions/preferences.ts#L139-L155`) await `Client4.savePreferences` first before dispatching `RECEIVED_PREFERENCES`.

### 3.2 WebSocket Real-Time Sync

- **File**: `mattermost/mattermost: webapp/channels/src/actions/websocket_actions.ts`
- **`preference_changed` / `preferences_changed`** (`websocket_actions.ts#L617-L622`, `#L2035-L2050`): Parses `PreferenceType[]` and dispatches `PreferenceTypes.RECEIVED_PREFERENCES`, immediately updating Redux state across all open sessions/tabs.
- **`preferences_deleted`** (`websocket_actions.ts#L624-L626`, `#L2061-L2064`): Parses `PreferenceType[]` and dispatches `PreferenceTypes.DELETED_PREFERENCES` (e.g., when team-specific themes are deleted).
- **`user_updated`** (`websocket_actions.ts#L529-L530`, `#L1956-L1988`): If `user.id === currentUser.id` and `user.update_at > currentUser.update_at`, dispatches `UserTypes.RECEIVED_ME` with the updated `UserProfile` (updating `locale`, `timezone`, `props.show_last_active`). If `EnableAutoTranslation === 'true'` and `user.locale !== currentUser.locale`, dispatches `resetReloadPostsInTranslatedChannels()` (`websocket_actions.ts#L1978-L1981`).

### 3.3 Client-Only & Desktop-IPC Side Effects

- **Live Theme Preview & Application**:
  - `ThemeSetting` previews changes immediately on selection via `applyTheme(theme, syncEnabled)` (`user_settings_theme.tsx#L196-L201`) and restores on cancel/unmount (`restoreTheme()`, `#L187-L194`).
  - `ThemeProvider` (`mattermost/mattermost: webapp/channels/src/components/theme_provider/theme_provider.tsx#L16-L77`) listens to `window.matchMedia('(prefers-color-scheme: dark)')` (`getSystemColorSchemeQuery()`, `#L19-L32`), computes `pageTheme` and `desktopTheme`, calls `applyThemeStyles(pageTheme)` (`utils/utils.tsx#L391+` which mutates CSS rules/variables), and calls `updateDesktopTheme(desktopTheme, syncWithOS)` (`utils/utils.tsx#L363-L365` → `DesktopApp.updateTheme` in `utils/desktop_api.ts#L287` → `window.desktopAPI.updateTheme(...)` → Electron `UPDATE_THEME` IPC).
- **Locale & Timezone Runtime Controllers**:
  - `IntlProvider` (`mattermost/mattermost: webapp/channels/src/components/intl_provider/index.tsx#L15-L22`) reads `getCurrentLocale(state)` and dynamically loads translation bundles via `loadTranslations`.
  - `LuxonController` (`mattermost/mattermost: webapp/channels/src/components/root/luxon_controller.tsx#L12-L25`) syncs `Settings.defaultLocale` and `Settings.defaultZone` whenever `locale` or `getCurrentTimezone` changes.

---

## 4. Complete Catalogue of Display Section Options & Their Application Effects

In render order from `user_settings_display.tsx#L1246-L1262` (17 top-level sections + nested sub-options):

### 4.1 Theme (`themeSection`)
- **UI & Controls**: `ThemeSetting` (`user_settings_theme/user_settings_theme.tsx#L350-L443`).
  - Checkbox: *"Follow operating system theme"* (`syncEnabled`).
  - Theme pickers (`ThemePicker`): when `syncEnabled` is `true`, shows separate **Light** and **Dark** theme pickers; when `false`, shows a single manual `ThemePicker` (premade themes + optional custom color chooser).
  - Checkbox (when `!syncEnabled && showAllTeamsCheckbox`, i.e., user has >1 team): *"Apply new theme to all my teams"* (`applyToAllTeams`).
- **Gating**: `this.props.enableThemeSelection && !this.props.adminMode` (`config.EnableThemeSelection === 'true'`, `display/index.ts#L49`, `user_settings_display.tsx#L1117`). Custom theme editor gated by `allowCustomThemes` (`getAllowCustomThemes(state)`).
- **Storage & Defaults**:
  - Manual theme: `category: 'theme'`, `name: teamId` (or `''` for global/all teams), `value: JSON.stringify(Theme)`.
  - OS sync toggle: `category: 'display_settings'`, `name: 'sync_theme_with_os'`, `value: 'true' | 'false'`.
  - Synced light/dark themes: `category: 'light_theme'` / `'dark_theme'`, `name: ''`, `value: JSON.stringify(Theme)`.
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` via `saveTheme` or `saveSystemThemePreferences`. If `applyToAllTeams` is checked, also calls `POST /api/v4/users/{user_id}/preferences/delete` via `deleteTeamSpecificThemes` (`user_settings_theme.tsx#L243-L267`).
- **App Effects**: `ThemeProvider` (`theme_provider.tsx#L43-L63`) applies CSS variables/styles via `applyThemeStyles` (`utils.tsx#L391+`) across the entire UI and syncs the Electron window's `nativeTheme` and titlebar/popout colors via `updateDesktopTheme` → `DesktopApp.updateTheme` (`desktop_api.ts#L287`).

### 4.2 Threaded Discussions (`collapsedReplyThreads`)
- **UI & Controls**: Radio (`On` / `Off`), `user_settings_display.tsx#L947-L980`.
- **Gating**: `collapsedReplyThreadsAllowUserPreference` = `isCollapsedThreadsAllowed(state) && getConfig(state).CollapsedThreads !== CollapsedThreads.ALWAYS_ON` (`display/index.ts#L94`, `user_settings_display.tsx#L947`).
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'collapsed_reply_threads'`, `value: 'on' | 'off'` (fallback default `'off'`, `constants.tsx#L109-L114`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L280-L285`, `#L322`).
- **App Effects**: `isCollapsedThreadsEnabled(state)` (`mattermost-redux/selectors/entities/preferences.ts#L400-L405`) hides reply posts from the center channel stream (`post/index.tsx#L219`, `#L224`, `post_component.tsx#L361`), enables the global **Threads** inbox view, and tracks thread-level following/unread counts.

### 4.3 Clock Display (`clockSection`)
- **UI & Controls**: Radio (`12-hour clock (example: 4:00 PM)` / `24-hour clock (example: 16:00)`), `user_settings_display.tsx#L745-L776`.
- **Gating**: Always shown.
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'use_military_time'`, `value: 'false' | 'true'`, default `'false'` (`constants.tsx#L127-L128`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L232-L237`).
- **App Effects**: Read by `Timestamp` (`webapp/channels/src/components/timestamp/index.ts#L32-L38`, setting `hourCycle` `'h23'` vs `'h12'`), `isUseMilitaryTime` (`selectors/preferences.ts#L28-L35`), and `PostMarkdown` (`post_markdown/index.ts#L84`), changing all post, thread, tooltip, and permalink timestamps.

### 4.4 Teammate Name Display (`teammateNameDisplaySection`)
- **UI & Controls**: 3-way Radio (`Show username` / `Show nickname if one exists, otherwise show first and last name` / `Show first and last name`), `user_settings_display.tsx#L778-L819`.
- **Gating**: Always shown; **disabled/locked** when `lockTeammateNameDisplay` is `true` (`getLicense(state).LockTeammateNameDisplay === 'true' && config.LockTeammateNameDisplay === 'true'`, `display/index.ts#L50`, `user_settings_display.tsx#L584-L595`, `#L818`).
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'name_format'`, `value: 'username' | 'nickname_full_name' | 'full_name'`, default `config.TeammateNameDisplay` (server fallback `'username'`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L244-L249`).
- **App Effects**: `getTeammateNameDisplaySetting(state)` (`mattermost-redux/selectors/entities/preferences.ts#L98-L112`) controls how user names render in post headers, DM/GM sidebar entries, mentions, member lists, and search results.

### 4.5 Show Online Availability on Profile Images (`availabilityStatusOnPostsSection`)
- **UI & Controls**: Radio (`On` / `Off`), `user_settings_display.tsx#L821-L852`.
- **Gating**: Always shown.
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'availability_status_on_posts'`, `value: 'true' | 'false'`, default `'true'` (`constants.tsx#L125-L126`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L238-L243`).
- **App Effects**: `PostProfilePicture` (`post_profile_picture/index.ts#L29`, `post_profile_picture.tsx#L107`) passes `status={availabilityStatusOnPosts === 'true' ? status : ''}`, hiding or showing the online/away/DND/offline status badge on post avatars.

### 4.6 Share Last Active Time (`lastActiveSection`)
- **UI & Controls**: Radio (`On` / `Off`), `user_settings_display.tsx#L707-L743`.
- **Gating**: `this.props.lastActiveTimeEnabled` (`config.EnableLastActiveTime === 'true'`, `display/index.ts#L53`, `user_settings_display.tsx#L709`).
- **Storage & Defaults**: Stored on `UserProfile.props.show_last_active` (`'true' | 'false'`), default `true` (`display/index.ts#L56-L60`).
- **API on Save**: `PUT /api/v4/users/me/patch` (or `/{user_id}/patch` in admin mode) via `submitLastActive` (`user_settings_display.tsx#L199-L227`).
- **App Effects**: Controls whether other users can see this user's last active timestamp in user profile popovers/status indicators.

### 4.7 Timezone (`timezoneSelection`)
- **UI & Controls**: `ManageTimezones` (`manage_timezones/manage_timezones.tsx#L51-L220+`) with *"Set automatically"* `<Checkbox/>` (`automaticTimezoneInput`) and a `ReactSelect` timezone dropdown.
- **Gating**: Shown when `!this.props.shouldAutoUpdateTimezone` (`user_settings_display.tsx#L855`). (When `shouldAutoUpdateTimezone` is `true`, `componentDidMount` auto-sets it silently.)
- **Storage & Defaults**: Stored on `UserProfile.timezone`: `{useAutomaticTimezone: 'true'|'false', automaticTimezone: string, manualTimezone: string}` (`manage_timezones.tsx#L106-L115`).
- **API on Save**: `PUT /api/v4/users/me/patch` (or `/{user_id}/patch`) via `updateMe` / `patchUser` (`manage_timezones.tsx#L117-L118`).
- **App Effects**: `getCurrentTimezone(state)` / `getCurrentTimezoneFull(state)` updates `LuxonController` (`Settings.defaultZone`, `luxon_controller.tsx#L19-L22`), `Timestamp` (`timestamp/index.ts#L28`), and `PostMarkdown` (`post_markdown/index.ts#L85`).

### 4.8 Website Link Previews (`linkPreviewSection`)
- **UI & Controls**: Radio (`On` / `Off`), `user_settings_display.tsx#L667-L705`.
- **Gating**: `this.props.enableLinkPreviews` (`config.EnableLinkPreviews === 'true'`, `display/index.ts#L48`, `user_settings_display.tsx#L669`).
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'link_previews'`, `value: 'true' | 'false'`, default `'true'` (`constants.tsx#L119-L120`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L286-L291`).
- **App Effects**: `PostAttachmentOpenGraph` (`post_attachment_opengraph/index.ts#L37-L42`) and `Post` (`post/index.tsx#L229`) toggle rendering of OpenGraph website preview cards below messages.

### 4.9 Default Appearance of Image Previews (`collapseSection`)
- **UI & Controls**: Radio (`Expanded` (`'false'`) / `Collapsed` (`'true'`)), `user_settings_display.tsx#L634-L665`.
- **Gating**: Always shown.
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'collapse_previews'`, `value: 'false' | 'true'`, default `'false'` (`constants.tsx#L121-L122`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L268-L273`).
- **App Effects**: `arePreviewsCollapsed(state)` (`selectors/preferences.ts#L10-L17`), `Post` (`post/index.tsx#L228`), and `PostAttachmentOpenGraph` (`post_attachment_opengraph/index.ts#L27`, `#L43`) control whether image/link attachment previews start expanded or collapsed.

### 4.10 Message Display & Colorize Usernames (`messageDisplaySection`)
- **UI & Controls**: Radio (`Standard` (`'clean'`) / `Compact` (`'compact'`)) with nested `<Checkbox/>` **Colorize usernames** shown when `Compact` is selected (`user_settings_display.tsx#L892-L943`, `#L517-L546`).
- **Gating**: Always shown (child checkbox visible when `messageDisplay === 'compact'`).
- **Storage & Defaults**:
  - `category: 'display_settings'`, `name: 'message_display'`, `value: 'clean' | 'compact'`, default `'clean'` (`constants.tsx#L103-L106`).
  - `category: 'display_settings'`, `name: 'colorize_usernames'`, `value: 'true' | 'false'`, default `'true'` (`constants.tsx#L107-L108`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L256-L267`).
- **App Effects**: `isCompactMode(state)` (`selectors/preferences.ts#L37-L44`) and `Post` (`post/index.tsx#L212-L213`, `post_component.tsx#L362`, `#L364`, `#L578`, `#L591`) switch posts to `.post--compact` inline layout, inherit-sized avatars, and colorized author usernames.

### 4.11 Rich Text Editing / WYSIWYG Editor (`wysiwygEditorSection`)
- **UI & Controls**: `WysiwygEditorSection` (`wysiwyg_editor_section/wysiwyg_editor_section.tsx#L34-L161`), Radio (`Markdown editing` (`'false'`) / `Rich text editing (formatting appears as you type)` (`'true'`)).
- **Gating**: Always shown (`user_settings_display.tsx#L1206-L1217`).
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'wysiwyg_editor'`, `value: 'false' | 'true'`, default `'false'` (`constants.tsx#L117-L118`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`submitPreference`, `wysiwyg_editor_section.tsx#L49-L60`).
- **App Effects**: Switches `AdvancedTextEditor` (`advanced_text_editor.tsx`) between the plain Markdown textbox and the TipTap-based `WysiwygEditor` (`wysiwyg_editor/wysiwyg_editor.tsx`).

### 4.12 Click to Open Threads (`clickToReply`)
- **UI & Controls**: Radio (`On` / `Off`), `user_settings_display.tsx#L982-L1013`.
- **Gating**: Always shown.
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'click_to_reply'`, `value: 'true' | 'false'`, default `'true'` (`constants.tsx#L112-L113`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L298-L303`).
- **App Effects**: `Post` (`post/index.tsx#L238`, `post_component.tsx#L420`) enables/disables clicking anywhere on a center-channel post body to open its reply thread in the RHS.

### 4.13 Channel Display (`channelDisplayModeSection`)
- **UI & Controls**: Radio (`Full width` (`'full'`) / `Fixed width, centered` (`'centered'`)), `user_settings_display.tsx#L1015-L1046`.
- **Gating**: Always shown.
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'channel_display_mode'`, `value: 'full' | 'centered'`, default `'full'` (`constants.tsx#L99-L102`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L250-L255`).
- **App Effects**: `Post` (`post/index.tsx#L223`) and `AdvancedTextEditor` (`advanced_text_editor.tsx#L253`) constrain post stream and composer width when set to `'centered'`.

### 4.14 Collapse Category with Unread Channels (`collapseCategoryWithUnreadsSection`)
- **UI & Controls**: Radio (`On` / `Off`), `user_settings_display.tsx#L1048-L1079`.
- **Gating**: Always shown.
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'collapse_category_with_unreads'`, `value: 'true' | 'false'`, default `'false'` (`constants.tsx#L123-L124`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L274-L279`).
- **App Effects**: `shouldCollapseCategoryWithUnreads(state)` (`selectors/views/channel_sidebar.ts#L38-L45`) hides unread/mentioned channels inside collapsed LHS sidebar categories (keeping only the currently viewed channel visible).

### 4.15 Quick Reactions on Messages (`oneClickReactionsOnPostsSection`)
- **UI & Controls**: Radio (`On` / `Off`), `user_settings_display.tsx#L1132-L1166`.
- **Gating**: `this.props.emojiPickerEnabled` (`config.EnableEmojiPicker === 'true'`, `display/index.ts#L52`, `user_settings_display.tsx#L1133`).
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'one_click_reactions_enabled'`, `value: 'true' | 'false'`, default `'true'`.
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`handleSubmit`, `user_settings_display.tsx#L292-L297`).
- **App Effects**: `Post` (`post/index.tsx#L221`) shows/hides recent-emoji quick-reaction buttons on post hover.

### 4.16 Render Emoticons as Emojis (`renderEmoticonsAsEmojiSection`)
- **UI & Controls**: `RenderEmoticonsAsEmoji` (`render_emoticons_as_emoji/render_emoticons_as_emoji.tsx#L29-L125`), Radio (`On` / `Off`).
- **Gating**: Always shown (`user_settings_display.tsx#L1168-L1204`).
- **Storage & Defaults**: `category: 'display_settings'`, `name: 'render_emoticons_as_emoji'`, `value: 'true' | 'false'`, default `'true'` (`constants.tsx#L115-L116`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`submitPreference`, `render_emoticons_as_emoji.tsx#L37-L48`).
- **App Effects**: `PostMarkdown` (`post_markdown/index.ts#L89`) controls whether ASCII emoticons (e.g. `:D`) are converted to emojis during Markdown rendering.

### 4.17 Language (`languagesSection`)
- **UI & Controls**: `ManageLanguage` (`manage_languages/manage_languages.tsx#L49-L275`) with `ReactSelect` dropdown sorted by `order`.
- **Gating**: Hidden if `Object.keys(this.props.locales).length === 1` (`user_settings_display.tsx#L1112-L1114`).
- **Storage & Defaults**: Stored on `UserProfile.locale`, falling back to `config.DefaultClientLocale` or `General.DEFAULT_LOCALE` (`'en'`) (`display/index.ts#L66-L72`).
- **API on Save**: `PUT /api/v4/users/me/patch` (or `/{user_id}/patch` in admin mode) via `updateMe` / `patchUser` (`manage_languages.tsx#L129-L147`).
- **App Effects**: `IntlProvider` (`intl_provider/index.tsx#L16-L20`) loads new translation strings and `LuxonController` (`luxon_controller.tsx#L13-L17`) updates `Settings.defaultLocale` for date/time formatting.

---

## 5. Quick Cross-Reference with Current Repo (`ChotaMatter`)

Read-only inspection of `src/mattermost.rs` and `src/chat.rs`:

- **Already Implemented (Read-Only from `/api/v4/users/me/preferences` at `src/mattermost.rs#L860-L862`)**:
  1. `display_settings / collapsed_reply_threads`: `is_crt_enabled()` (`src/mattermost.rs#L1472-L1476`), used in unread calculation (`src/mattermost.rs#L1704`) and timeline filtering (`src/chat.rs#L607`, `#L2700`, `#L3937-L3954`).
  2. `display_settings / name_format`: `teammate_name_display()` (`src/mattermost.rs#L1478-L1480`) + `MattermostUser::formatted_name()` (`src/mattermost.rs#L74-L105`), used for post authors and DM/GM channel names (`src/mattermost.rs#L1705`, `#L1875`, `src/chat.rs#L409-L423`, `#L608`).
  3. `display_settings / use_military_time`: `use_military_time()` (`src/mattermost.rs#L1482-L1486`), used for post timestamp formatting (`src/chat.rs#L609`).
- **Not Yet Implemented**:
  - No Settings modal UI or `PUT /api/v4/users/{user_id}/preferences` / `PUT /api/v4/users/me/patch` write path exists for Display settings (only saved-post preferences write to `/api/v4/users/me/preferences` at `src/mattermost.rs#L1306`, `#L1318`).
  - Remaining Display preferences (`theme`, `sync_theme_with_os`, `availability_status_on_posts`, `show_last_active`, `timezone` UI, `link_previews`, `collapse_previews`, `message_display`, `colorize_usernames`, `wysiwyg_editor`, `click_to_reply`, `channel_display_mode`, `collapse_category_with_unreads`, `one_click_reactions_enabled`, `render_emoticons_as_emoji`, `locale` UI) are not yet implemented.
