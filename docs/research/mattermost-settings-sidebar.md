# Mattermost Settings Modal & Sidebar Section — Primary-Source Research

**Pinned Upstream Revisions**
- **`mattermost/mattermost`** (default branch `master`): `dee298cebdb043ac3398c7e025ff7805715684c8`
- **`mattermost/desktop`** (default branch `master`): `5ee33b8698c53b033afb973a1c8b570edf63848d`

---

## 1. Architecture & Repo Boundary (`mattermost/desktop` vs `mattermost/mattermost`)

The Settings modal opened from the global header "cog" icon—and the **Sidebar** tab inside it—belongs **entirely to `mattermost/mattermost`** (the web app rendered inside the Electron `WebContentsView`). `mattermost/desktop` has its own separate native Settings modal for Electron shell configuration and does **not** implement a channel sidebar or a Sidebar settings section.

### 1.1 `mattermost/mattermost`: Cog Icon → `UserSettingsModal` → Sidebar Tab

1. **Cog Icon (`SettingsButton`)**:
   - `mattermost/mattermost: webapp/channels/src/components/global_header/right_controls/settings_button/settings_button.tsx#L24-L50` renders an `IconButton` with `<SettingsOutlineIcon/>` and `aria-label='Settings'`.
   - Clicking it dispatches (`settings_button.tsx#L42-L44`):
     ```ts
     props.actions.openModal({modalId: ModalIdentifiers.USER_SETTINGS, dialogType: UserSettingsModal, dialogProps: {isContentProductSettings: true, focusOriginElement: 'settings_button'}});
     ```
2. **Modal Shell (`UserSettingsModal`)**:
   - `mattermost/mattermost: webapp/channels/src/components/user_settings/modal/user_settings_modal.tsx#L63-L440`.
   - When `isContentProductSettings` is `true`, `getUserSettingsTabs()` (`user_settings_modal.tsx#L262-L290`) populates the left `SettingsSidebar` with 4 built-in tabs: `notifications`, `display`, `sidebar` (`user_settings_modal.tsx#L277-L282`, `icon-dock-left`, label `'Sidebar'`), and `advanced`, plus any plugin tabs (`getPluginsSettingsTab()`, `user_settings_modal.tsx#L310-L319`).
   - Selecting `sidebar` sets `active_tab: 'sidebar'` and renders `<UserSettings activeTab='sidebar' .../>` (`user_settings_modal.tsx#L401-L416`), which mounts `<SidebarTab/>` (`mattermost/mattermost: webapp/channels/src/components/user_settings/index.tsx#L17`, `#L89-L102`) with `activeSection`, `updateSection`, `closeModal`, `collapseModal`, `adminMode`, `userId={props.user.id}`, and `userPreferences={props.userPreferences}`.

### 1.2 `mattermost/desktop`: No Sidebar Section & No Channel Sidebar

1. **Desktop Settings Modal (`SettingsModal`)**:
   - `mattermost/desktop: src/renderer/components/SettingsModal/definition.tsx#L37-L575` defines 5 categories:
     - `general` (`definition.tsx#L39-L273`)
     - `notifications` (`definition.tsx#L274-L327`)
     - `language` (`definition.tsx#L328-L397`)
     - `servers` (`definition.tsx#L398-L412`)
     - `advanced` (`definition.tsx#L413-L573`)
   - There is **no `sidebar` category** and no desktop-level preference for channel sidebar layout, unreads grouping, or DM/GM limits.
2. **Desktop Shell Navigation Components (`src/renderer/components/`)**:
   - `mattermost/desktop` only renders top-level multi-server/tab chrome (`TopBar`, `TabBar`, `ServerDropdownButton`, `MainPage`) around the embedded Mattermost web app `WebContentsView`. The left-hand channel sidebar (`Sidebar`, `SidebarList`, `SidebarCategory`, `UnreadChannels`) is implemented exclusively in `mattermost/mattermost`.

---

## 2. Settings Modal & Sidebar Tab Structure

### 2.1 Modal Tab & Section State Machine (`UserSettingsModal`)

- **File**: `mattermost/mattermost: webapp/channels/src/components/user_settings/modal/user_settings_modal.tsx`
- **State** (`user_settings_modal.tsx#L53-L80`):
  - `active_tab`: defaults to `'notifications'` when `isContentProductSettings` is `true` (`user_settings_modal.tsx#L73`).
  - `active_section`: `''` (all sections collapsed) or a section key string (`'showUnreadsCategory'` or `'limitVisibleGMsDMs'`).
- **Section Switching**: `updateSection(section, skipConfirm)` (`user_settings_modal.tsx#L254-L260`) updates `active_section`. Only one section can be expanded (`SettingItemMax`) at a time; all others render collapsed (`SettingItemMin`).
- **Admin Mode**: When `adminMode` is `true` and `userID` is provided (`user_settings_modal.tsx#L108-L117`), `UserSettingsModal` fetches the target user (`getUser`) and their preferences (`getUserPreferences`), shows a `SmartLoader` until both are loaded (`user_settings_modal.tsx#L378-L386`), and passes `adminMode` + `userPreferences` down through `UserSettings` (`user_settings/index.tsx#L97-L99`) to `UserSettingsSidebar`.

### 2.2 Sidebar Tab Container & Child Sections (`user_settings/sidebar/`)

All files under `mattermost/mattermost: webapp/channels/src/components/user_settings/sidebar/`:
1. `index.ts` (`#L1-L6`) — Re-exports `UserSettingsSidebar` directly (no Redux `connect()` at the tab container level; each child section connects independently).
2. `user_settings_sidebar.tsx` (`#L15-L77`) — Functional component rendering `<SettingMobileHeader/>`, `<SettingDesktopHeader/>` (`defaultMessage='Sidebar Settings'`), and the two child sections in order:
   - `<ShowUnreadsCategory/>` (`user_settings_sidebar.tsx#L56-L63`, `active={props.activeSection === 'showUnreadsCategory'}`)
   - `<LimitVisibleGMsDMs/>` (`user_settings_sidebar.tsx#L65-L72`, `active={props.activeSection === 'limitVisibleGMsDMs'}`)
3. `show_unreads_category/index.ts` (`#L18-L36`) & `show_unreads_category/show_unreads_category.tsx` (`#L36-L189`)
4. `limit_visible_gms_dms/index.ts` (`#L16-L34`) & `limit_visible_gms_dms/limit_visible_gms_dms.tsx` (`#L47-L189`) (plus unit tests in `limit_visible_gms_dms.test.tsx`)

#### Redux State Mapping, Hydration, Expand/Collapse, and Save/Cancel Flows

- **Redux Mapping (`mapStateToProps` & `mapDispatchToProps`)**:
  - `show_unreads_category/index.ts#L24-L34`:
    - `userId`: `props.adminMode ? props.userId : getCurrentUserId(state)`
    - `showUnreadsCategory`: `shouldShowUnreadsCategory(state, userPreferences)` (passes `props.userPreferences` when `props.adminMode && props.userPreferences`, otherwise `undefined` to read `getMyPreferences(state)`).
    - Binds `savePreferences`.
  - `limit_visible_gms_dms/index.ts#L22-L32`:
    - `userId`: `ownProps.adminMode ? ownProps.userId : getCurrentUserId(state)`
    - `dmGmLimit`: `getVisibleDmGmLimit(state, userPreferences)`
    - Binds `savePreferences`.
- **State Hydration & Expand/Collapse**:
  - Both child components are `React.PureComponent` classes with `minRef = React.createRef<SettingItemMinComponent>()` (`show_unreads_category.tsx#L37`, `#L48`; `limit_visible_gms_dms.tsx#L48`, `#L59`).
  - When `active` is `false`, each renders `<SettingItemMin/>` (`setting_item_min.tsx#L45-L64`), whose Edit button calls `updateSection(section)`.
  - When `active` transitions from `false` to `true`, `getDerivedStateFromProps` hydrates local component state from props:
    - `ShowUnreadsCategory` (`show_unreads_category.tsx#L51-L66`) copies `props.showUnreadsCategory` into `state.checked`.
    - `LimitVisibleGMsDMs` (`limit_visible_gms_dms.tsx#L62-L81`) copies `limits.find((l) => l.value === props.dmGmLimit)` into `state.limit` (and also syncs `state.limit` whenever `!props.active` so the collapsed summary stays current if changed from the sidebar menu).
  - When `active` is `true`, each renders `<SettingItemMax/>` (`setting_item_max.tsx#L56-L78`).
  - On collapse back to `active === false` when `areAllSectionsInactive` is `true`, `componentDidUpdate` restores keyboard focus to the Edit button via `this.focusEditButton()` (`show_unreads_category.tsx#L117-L121`; `limit_visible_gms_dms.tsx#L87-L91`).
- **Save & Cancel Flows**:
  - **Save**: Each section's `handleSubmit` (`show_unreads_category.tsx#L79-L97`; `limit_visible_gms_dms.tsx#L99-L116`) sets `isSaving: true`, awaits `this.props.savePreferences(this.props.userId, [singlePreference])` (each section saves only its own preference, not a combined batch), sets `isSaving: false`, and calls `this.props.updateSection('')` to collapse.
  - **Cancel**: Clicking Cancel in `SettingItemMax` calls `updateSection('')`, collapsing the section without saving; re-opening re-hydrates from Redux props via `getDerivedStateFromProps`.

---

## 3. API Calls, Persistence & Real-Time Sync

### 3.1 REST API v4 Endpoints Triggered by Sidebar Settings

| Action / Trigger | Redux Action | `Client4` Method | HTTP Method & Path | Request / Response | Go Server Handler (`server/channels/api4/`) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Save `show_unread_section` or `limit_visible_dms_gms` (from Settings modal or DM sidebar menu) | `savePreferences(userId, prefs)` (`mattermost-redux/actions/preferences.ts#L73-L97`) | `Client4.savePreferences` (`platform/client/src/client4.ts#L3154-L3159`) | `PUT /api/v4/users/{user_id}/preferences` | Body: `PreferenceType[]` (1 item, max 100); Resp: `StatusOK` | `InitPreference` → `updatePreferences` (`preference.go#L18`, `#L90-L150`) |
| Bootstrap / Admin-mode hydration | `getMyPreferences`, `getUserPreferences`, `getClientConfig` | `Client4.getMyPreferences` (`client4.ts#L3161-L3166`), `Client4.getUserPreferences` (`client4.ts#L3168-L3173`) | `GET /api/v4/users/me/preferences`, `GET /api/v4/users/{user_id}/preferences`, `GET /api/v4/config/client` | Resp: `PreferenceType[]`, `map[string]string` (`ExperimentalGroupUnreadChannels`) | `getPreferences` (`preference.go#L17`, `#L24-L44`) |

> [!NOTE]
> `savePreferences` (`actions/preferences.ts#L73-L97`) dispatches `PreferenceTypes.RECEIVED_PREFERENCES` (or `PreferenceTypes.RECEIVED_USER_PREFERENCES` when `userId !== currentUserId` in admin mode) **optimistically** before `Client4.savePreferences` resolves, and rolls back with `PreferenceTypes.DELETED_PREFERENCES` if the request throws (`actions/preferences.ts#L80-L92`).

> [!NOTE]
> Sidebar category mutations (reordering, collapsing, muting, renaming, sorting a category) use the separate channel-categories endpoints (`setCategorySorting` / `setCategoryCollapsed` in `mattermost-redux/actions/channel_categories.ts`) rather than `/preferences`. However, changing the DM/GM visible count from the Direct Messages sidebar `...` menu (`SidebarCategorySortingMenu` in `sidebar_category_sorting_menu.tsx#L115-L122`) dispatches the exact same `savePreferences` action to `PUT /api/v4/users/{user_id}/preferences`.

### 3.2 WebSocket Real-Time Sync

- **File**: `mattermost/mattermost: webapp/channels/src/actions/websocket_actions.ts`
- **`preference_changed`** (`websocket_actions.ts#L616-L618`, `#L2056-L2067`): Parses `PreferenceType` and dispatches `PreferenceTypes.RECEIVED_PREFERENCES`.
- **`preferences_changed`** (`websocket_actions.ts#L620-L622`, `#L2069-L2079`): Parses `PreferenceType[]` and dispatches `PreferenceTypes.RECEIVED_PREFERENCES`, syncing `show_unread_section` and `limit_visible_dms_gms` immediately across all open client sessions.
- **`preferences_deleted`** (`websocket_actions.ts#L624-L626`, `#L2082-L2085`): Parses `PreferenceType[]` and dispatches `PreferenceTypes.DELETED_PREFERENCES`.

---

## 4. Complete Catalogue of Sidebar Section Options & Their Application Effects

In exact render order from `user_settings_sidebar.tsx#L56-L72` (2 top-level sections):

### 4.1 Group unread channels separately (`showUnreadsCategory`)

- **UI & Controls**: `ShowUnreadsCategory` (`show_unreads_category/show_unreads_category.tsx#L123-L188`).
  - Title: *"Group unread channels separately"* (`user.settings.sidebar.showUnreadsCategoryTitle`).
  - Collapsed summary (`SettingItemMin`): *"On"* (`user.settings.sidebar.on`) or *"Off"* (`user.settings.sidebar.off`).
  - Expanded (`SettingItemMax`): 2-way `<Radio/>` (`On` / `Off`, `data-testid='showUnreadsCategoryOn'` / `'showUnreadsCategoryOff'`).
  - Help text: *"When enabled, all unread channels and direct messages will be grouped together in the sidebar."* (`user.settings.sidebar.showUnreadsCategoryDesc`).
- **Gating**: Always shown (no config or license gating; works in `adminMode`).
- **Storage & Defaults**:
  - `category`: `'sidebar_settings'` (`Preferences.CATEGORY_SIDEBAR_SETTINGS`, `preferences.ts#L48`)
  - `name`: `'show_unread_section'` (`Preferences.SHOW_UNREAD_SECTION`, `preferences.ts#L51`)
  - `value`: `'true' | 'false'`
  - **Resolution & Fallback Chain** in `shouldShowUnreadsCategory` (`mattermost-redux/selectors/entities/preferences.ts#L369-L387`):
    1. If `sidebar_settings / show_unread_section` is non-empty: returns `value === 'true'`.
    2. Else if legacy `sidebar_settings / ''` preference exists: returns `JSON.parse(oldUserPreference).unreads_at_top === 'true'`.
    3. Else falls back to server config `config.ExperimentalGroupUnreadChannels === General.DEFAULT_ON` (`'default_on'`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`show_unreads_category.tsx#L87-L92`).
- **App Effects**:
  - `SidebarList` (`sidebar/sidebar_list/index.ts#L67`, `sidebar_list.tsx#L512-L519`): When `showUnreadsCategory` is `true` (and `isUnreadFilterEnabled` is `false`), renders `<UnreadChannels/>` (`sidebar/unread_channels.tsx#L24-L82`), which displays all unread channels/DMs/GMs sorted by recency with mentions first (`getUnreadChannels` in `selectors/views/channel_sidebar.ts#L139-L202`) under an `UNREADS` static category header.
  - `makeGetFilteredChannelIdsForCategory` (`selectors/views/channel_sidebar.ts#L233-L255`): When `shouldShowUnreadsCategory` is `true`, filters unread channel IDs out of their normal categories so channels are not duplicated.
  - `makeGetUnreadIdsForCategory` (`selectors/views/channel_sidebar.ts#L259-L286`) & `SidebarCategoryMenu` (`sidebar_category_menu/index.tsx#L49`, `#L226-L232`): Hides the per-category *"Mark as Read"* menu item when `showUnreadsCategory` is `true` (since unreads are grouped under `UNREADS`, which has its own *"Mark as Read"* item in `unread_channels.tsx#L50-L54`).
  - `getChannelsInCategoryOrder` & `getDisplayedChannels` (`selectors/views/channel_sidebar.ts#L101`, `#L116-L121`, `#L216`, `#L223-L225`): Moves unread channels to the top of keyboard/next-unread navigation order.
  - `isUnreadFilterEnabled` (`selectors/views/channel_sidebar.ts#L33-L35`): Forces the sidebar unread-only filter off (`!shouldShowUnreadsCategory(state)`) when the `UNREADS` category is active.

### 4.2 Number of direct messages to show (`limitVisibleGMsDMs`)

- **UI & Controls**: `LimitVisibleGMsDMs` (`limit_visible_gms_dms/limit_visible_gms_dms.tsx#L124-L181`).
  - Title: *"Number of direct messages to show"* (`user.settings.sidebar.limitVisibleGMsDMsTitle`).
  - Collapsed summary (`SettingItemMin`): Current numeric limit label (`10`, `15`, `20`, `40`, etc.).
  - Expanded (`SettingItemMax`): `<ReactSelect/>` (`isSearchable={false}`, `isClearable={false}`) with options `[{value: 10, label: '10'}, {value: 15, label: '15'}, {value: 20, label: '20'}, {value: 40, label: '40'}]` (`limit_visible_gms_dms.tsx#L40-L45`).
  - Help text: *"You can also change these settings in the direct messages sidebar menu."* (`user.settings.sidebar.limitVisibleGMsDMsDesc`).
- **Gating**: Always shown (works in `adminMode`).
- **Storage & Defaults**:
  - `category`: `'sidebar_settings'` (`Preferences.CATEGORY_SIDEBAR_SETTINGS`, `preferences.ts#L48`)
  - `name`: `'limit_visible_dms_gms'` (`Preferences.LIMIT_VISIBLE_DMS_GMS`, `preferences.ts#L50`)
  - `value`: Stringified integer (`'10' | '15' | '20' | '40'`; `SidebarCategorySortingMenu` uses `Constants.DM_AND_GM_SHOW_COUNTS = [10, 15, 20, 40]` in `constants.tsx#L1661`, and `SidebarCategorySortingMenu` also handles `10000` / `Constants.HIGHEST_DM_SHOW_COUNT` displayed as `'All'` at `sidebar_category_sorting_menu.tsx#L125-L132`).
  - Default: `40` in `getVisibleDmGmLimit` (`mattermost-redux/selectors/entities/preferences.ts#L470-L473`).
- **API on Save**: `PUT /api/v4/users/{user_id}/preferences` (`limit_visible_gms_dms.tsx#L106-L111`).
- **App Effects**:
  - `makeFilterAutoclosedDMs` (`mattermost-redux/selectors/entities/channel_categories.ts#L96-L196`), invoked by `makeFilterAndSortChannelsForCategory` (`channel_categories.ts#L394-L408`):
    - Applies **only** to `CategoryTypes.DIRECT_MESSAGES` (`channel_categories.ts#L110-L113`); DMs/GMs moved into custom categories or Favorites are unaffected.
    - Always keeps unread DMs/GMs and the `currentChannelId` (`channel_categories.ts#L131-L140`), and filters out DMs with deactivated users unless currently viewed or opened after deactivation (`#L144-L153`).
    - Sorts remaining candidates by: (1) `currentChannelId`, (2) unread channels, (3) `last_viewed_at` descending (`Math.max(member.last_viewed_at, channel_approximate_view_time, channel_open_time)`, `#L119-L127`, `#L158-L184`).
    - Truncates to `Math.max(limitPref, unreadCount)` (`#L187-L188`), ensuring unread DMs/GMs are never hidden even if their count exceeds `limitPref`.
  - `SidebarCategorySortingMenu` (`sidebar/sidebar_category/sidebar_category_sorting_menu.tsx#L47`, `#L115-L163`): Mirrors `getVisibleDmGmLimit` under the Direct Messages category `...` → **Show** submenu.

### 4.3 Cross-Tab Nuance: `collapse_category_with_unreads`

- Although its runtime effect is entirely in the LHS channel sidebar (`shouldCollapseCategoryWithUnreads` in `webapp/channels/src/selectors/views/channel_sidebar.ts#L38-L45`), **"Collapse Category with Unread Channels"** (`display_settings / collapse_category_with_unreads`) is rendered in the **Display** tab (`user_settings_display.tsx#L1048-L1079`, `#L1259`), **not** in the **Sidebar** tab.

---

## 5. Cross-Reference with Current Repo (`ChotaMatter`)

Read-only inspection of `src/settings.rs`, `src/sidebar.rs`, `src/mattermost.rs`, and `src/chat.rs`:

- **Settings Modal & Tab Plumbing (`src/settings.rs`)**:
  - `UserSettingsTab` (`src/settings.rs#L37-L40`) currently has only `UserSettingsTab::Display`, and the modal navigation rail (`src/settings.rs#L1786-L1841`) renders only the Display tab (`user-settings-tab-display`). There is **no `Sidebar` tab** yet.
  - `PendingSettingsSave::Preferences` (`src/settings.rs#L668-L860`) already provides surgical single-preference saving with optimistic update and rollback on error, reusable for `sidebar_settings` preferences.
  - `collapse_category_with_unreads` is already implemented in Display (`DisplaySection::CollapseCategoryWithUnreads` at `src/settings.rs#L48`, `#L1610-L1614`) and projected in `src/sidebar.rs#L464-L515`, `#L782-L914`.
- **Already Implemented (Read-Only Backend Logic in `src/mattermost.rs`)**:
  1. `sidebar_settings / limit_visible_dms_gms`: `visible_dm_limit()` (`src/mattermost.rs#L1665-L1670`) reads `limit_visible_dms_gms` from `/api/v4/users/me/preferences` and applies Mattermost's autoclose DM/GM truncation in `build_sidebar_sections_with_display()` (`src/mattermost.rs#L1904`, `#L2088-L2113`, invoked from `src/chat.rs#L4140-L4150`).
     - *Note*: `visible_dm_limit()` (`src/mattermost.rs#L1669`) currently falls back to `20` when unset, whereas upstream `getVisibleDmGmLimit` (`preferences.ts#L471`) defaults to `40`.
  2. `save_preferences` (`src/mattermost.rs#L1013-L1021`): `PUT /api/v4/users/me/preferences` client helper already exists.
- **Not Yet Implemented**:
  - **Settings Modal `Sidebar` tab UI**: No `UserSettingsTab::Sidebar` or UI controls for `show_unread_section` or `limit_visible_dms_gms`.
  - **`sidebar_settings / show_unread_section`**: Not read from preferences, no `ExperimentalGroupUnreadChannels` config fallback, and no `UNREADS` virtual sidebar category in `build_sidebar_sections_with_display` (`src/mattermost.rs`) or `src/sidebar.rs` (only a client-local `unread_only` filter toggle exists at `src/sidebar.rs#L267`, `#L315-L343`).
  - **DM Sidebar Category `Show` Limit Menu**: `src/sidebar.rs` does not yet expose a DM count submenu on the Direct Messages category header.
