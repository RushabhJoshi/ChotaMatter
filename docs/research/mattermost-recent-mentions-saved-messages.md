# Mattermost Recent Mentions & Saved Messages — Primary-Source Research

**Pinned Upstream Revisions**
- **`mattermost/mattermost`** (default branch `master`): `419764cf73d4fa5971f57d247bc6e51bc1dfe27a`
- **`mattermost/desktop`** (default branch `master`): `5ee33b8698c53b033afb973a1c8b570edf63848d`

---

## 1. Architecture & Repo Boundary (`mattermost/desktop` vs `mattermost/mattermost`)

The top-navbar **Recent mentions** (`@`) and **Saved messages** (bookmark) buttons, their tooltips, the `Ctrl+Shift+M` / `⌘+Shift+M` keyboard shortcut, and the right-hand sidebar (RHS) results panel belong **entirely to `mattermost/mattermost`** (the web app rendered inside Electron's `WebContentsView`). `mattermost/desktop` does **not** render these controls, does **not** define any native menu accelerator for `CmdOrCtrl+Shift+M`, and does **not** intercept or forward mention/saved-message panel actions.

### 1.1 `mattermost/desktop`: No Native Controls, No `CmdOrCtrl+Shift+M` Accelerator

1. **Top-Level Shell Chrome (`src/renderer/components/`)**:
   - `mattermost/desktop` only renders outer multi-server/tab shell components (`MainPage.tsx`, `TopBar`, `TabBar`, `ServerDropdownButton`, `DownloadsDropdown`, `SettingsModal`) around the embedded web app. There are no Recent Mentions or Saved Messages buttons in `src/renderer/components/`.
2. **Application Menu Accelerators (`src/app/menus/`)**:
   - `mattermost/desktop: src/app/menus/index.ts#L44-L65` builds the native Electron menu from `createAppMenu()`, `createFileMenu()`, `createEditMenu()`, `createViewMenu()`, `createHistoryMenu()`, `createWindowMenu()`, and `createHelpMenu()`.
   - Inspecting all six menu builders (`edit.ts`, `file.ts`, `help.ts`, `history.ts`, `view.ts`, `window.ts`) confirms **no `CmdOrCtrl+Shift+M` accelerator** and **no menu items** for Recent Mentions or Saved Messages. Consequently, `Ctrl+Shift+M` / `⌘+Shift+M` passes straight through Electron to the `WebContentsView` (`mattermost/mattermost`).
3. **IPC Channel Constants (`src/common/communication.ts`)**:
   - `mattermost/desktop: src/common/communication.ts#L46`, `#L56-L58` defines `NOTIFY_MENTION`, `UPDATE_MENTIONS`, `UPDATE_MENTIONS_FOR_SERVER`, and `UNREADS_AND_MENTIONS`. These are used strictly for unread/mention badge counts on server tabs, tray, and dock—not for opening or syncing the Recent Mentions or Saved Messages RHS panels.

---

## 2. Global Header Right Controls (Layout, Ordering, Icons, Tooltips, Active States)

### 2.1 Header Visibility & Container

- **`GlobalHeader`** (`mattermost/mattermost: webapp/channels/src/components/global_header/index.tsx#L19-L43`):
  - Returns `null` when `!isLoggedIn` (`#L25-L27`) or `isMobileView` (`#L29-L31`).
  - On desktop, renders `<LeftControls/>`, `<CenterControls/>`, and `<RightControls/>` (`#L34-L41`).
- **`RightControls`** (`mattermost/mattermost: webapp/channels/src/components/global_header/right_controls/right_controls.tsx#L37-L75`):
  - Flex container `.globalHeader-rightControls` (`right_control.scss#L1-L16`, `height: 40px`, `justify-content: flex-end`, `gap: 8px`).
  - Exact render order when `isChannels(productId)` is `true` (`right_controls.tsx#L47-L73`):
    1. `<PlanUpgradeButton/>` (`#L48`)
    2. `<AtMentionsButton/>` (`#L51`)
    3. `<SavedPostsButton/>` (`#L52`)
    4. `<div id='CustomizeYourExperienceTour'>` (`#L61-L72`) containing:
       - `<SettingsButton/>` (`#L67`) + optional `<CustomizeYourExperienceTour/>` (`#L68`)
       - `<UserAccountMenu/>` (`#L71`)
  - When `!isChannels(productId)` (e.g., another product), `<AtMentionsButton/>`, `<SavedPostsButton/>`, and `<SettingsButton/>` are **not** rendered; `<Pluggable pluggableName='Product' subComponentName='headerRightComponent'/>` is rendered instead (`#L55-L59`, `#L65`).
  - **Guest accounts**: `isGuestUser` (`#L39-L42`) only selects the onboarding tour step (`OnboardingTourStepsForGuestUsers.CUSTOMIZE_EXPERIENCE` vs `OnboardingTourSteps.CUSTOMIZE_EXPERIENCE`). Both `<AtMentionsButton/>` and `<SavedPostsButton/>` remain visible to guest users.

### 2.2 Button Specifications

| Control | File | Icon | `aria-label` | Tooltip Content | Active / Toggled State |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Recent mentions** | `at_mentions_button/at_mentions_button.tsx#L44-L73` | `<AtIcon/>` (`@mattermost/compass-icons/components`, `#L8`, `#L65`) | `'Recent mentions'` (`channel_header.recentMentions`, `#L70`) | `'Recent mentions'` + `<KeyboardShortcutSequence shortcut={KEYBOARD_SHORTCUTS.navMentions} hideDescription={true} isInsideTooltip={true}/>` (`#L46-L58`), `forcedPlacement='bottom'` (`#L59`) | `toggled={rhsState === RHSStates.MENTION}`, `aria-expanded={rhsState === RHSStates.MENTION}`, `aria-controls='searchContainer'` (`#L66-L69`) |
| **Saved messages** | `saved_posts_button/saved_posts_button.tsx#L34-L56` | `<BookmarkOutlineIcon/>` (`@mattermost/compass-icons/components`, `#L8`, `#L48`) | `'Saved messages'` (`channel_header.flagged`, `#L53`) | `'Saved messages'` (`#L37-L40`), no shortcut sequence, `forcedPlacement='bottom'` (`#L42`) | `toggled={rhsState === RHSStates.FLAG}`, `aria-expanded={rhsState === RHSStates.FLAG}`, `aria-controls='searchContainer'` (`#L49-L52`) |
| **Settings** (reference anchor) | `settings_button/settings_button.tsx#L27-L49` | `<SettingsOutlineIcon/>` (`#L7`, `#L41`) | `'Settings'` (`global_header.productSettings`, `#L46`) | `'Settings'` (`#L30-L33`), `forcedPlacement='bottom'` (`#L35`) | `aria-haspopup='dialog'` (`#L45`), opens `UserSettingsModal` (`#L43`) |

All three buttons use `<IconButton style='inverted' size='small' padding='compact'/>` from `@mattermost/compass-ui/components/icon-button`.

---

## 3. Keyboard Shortcuts & Focus Behavior

### 3.1 `Ctrl+Shift+M` / `⌘+Shift+M` (Recent Mentions)

- **Listener Registration** (`mattermost/mattermost: webapp/channels/src/components/global_header/center_controls/global_search_nav/global_search_nav.tsx#L34-L52`):
  - Mounted whenever `isChannels(productId)` is `true` (`center_controls.tsx#L23-L27`) and `!isMobileView` (`global_header/index.tsx#L29-L31`).
  - Attaches `document.addEventListener('keydown', handleShortcut)` in `useEffect`.
- **Exact Modifier & Key Checks** (`global_search_nav.tsx#L36-L38`):
  ```ts
  if (Keyboard.cmdOrCtrlPressed(e) && e.shiftKey) {
      if (Keyboard.isKeyPressed(e, Constants.KeyCodes.M)) {
          e.preventDefault();
          if (isShowingAllMentions) {
              dispatch(closeRightHandSide());
          } else {
              dispatch(showMentions());
          }
      }
  }
  ```
  - `Keyboard.cmdOrCtrlPressed(e)` (`webapp/channels/src/utils/keyboard.ts#L8-L15`): `(isMac && e.metaKey) || (!isMac && e.ctrlKey && !e.altKey)`.
  - `Keyboard.isKeyPressed(e, Constants.KeyCodes.M)` (`utils/keyboard.ts#L17-L36`): matches `event.key` (`'m'` / `'M'`) or `event.keyCode`, ignoring IME composition (`KeyCodes.COMPOSING[1]`).
- **Behavior Inside Text Inputs**:
  - `handleShortcut` does **not** check `document.activeElement` or exclude `<input>` / `<textarea>` elements, so `Ctrl+Shift+M` / `⌘+Shift+M` works globally, including while typing in the message composer or search box.
- **Toggle Semantics**:
  - `isShowingAllMentions` (`global_search_nav.tsx#L32`) is `rhsState === RHSStates.MENTION && countMentionFilters(mentionFilters, explicitSearchTeam) === 0`.
  - Pressing the shortcut when unfiltered Recent Mentions is open **closes** the RHS (`closeRightHandSide()`).
  - Pressing the shortcut when Recent Mentions is closed, when another RHS mode is open, or when Recent Mentions has active filters **opens/widens** to unfiltered all-teams Recent Mentions (`showMentions()`).
- **Keyboard Shortcuts Modal Documentation**:
  - `mattermost/mattermost: webapp/channels/src/components/keyboard_shortcuts/keyboard_shortcuts_sequence/keyboard_shortcuts.ts#L196-L205` defines `KEYBOARD_SHORTCUTS.navMentions`:
    - `default`: `'Recent mentions:\tCtrl|Shift|M'` (`shortcuts.nav.recent_mentions`)
    - `mac`: `'Recent mentions:\t⌘|Shift|M'` (`shortcuts.nav.recent_mentions.mac`)
  - Rendered in `webapp/channels/src/components/keyboard_shortcuts/keyboard_shortcuts_modal/keyboard_shortcuts_modal.tsx#L155`.

### 3.2 Saved Messages Shortcut Verification

- **Saved Messages has NO keyboard shortcut** in either repository:
  - `mattermost/mattermost`: `saved_posts_button.tsx#L35-L42` renders no `<KeyboardShortcutSequence/>`, and `keyboard_shortcuts.ts` contains no shortcut definition for saved/flagged/bookmarked posts.
  - `mattermost/desktop`: `src/app/menus/appMenu/{edit,file,help,history,view,window}.ts` define no accelerator for Saved Messages.

---

## 4. RHS State Machine, Toggle Semantics & Search Bar Interaction

### 4.1 Core Actions & Reducers

- **Actions** (`mattermost/mattermost: webapp/channels/src/actions/views/rhs.ts`):
  - `showMentions()` (`#L576-L578`) → `runMentionSearch(defaultMentionFilters, null)` (`#L534-L573`).
  - `updateMentionFilters(filters, teamId)` (`#L584-L586`) → `runMentionSearch(filters, teamId)`.
  - `showFlaggedPosts()` (`#L384-L417`) → dispatches `UPDATE_RHS_STATE` (`state: RHSStates.FLAG`), awaits `getFlaggedPosts()`, then dispatches `SearchTypes.RECEIVED_SEARCH_POSTS` and `SearchTypes.RECEIVED_SEARCH_TERM` (`{teamId, terms: null, isOrSearch: false}`).
  - `closeRightHandSide()` (`#L632-L650`) → batches `UPDATE_RHS_STATE` (`state: null`) and `SELECT_POST` (`postId: ''`).
- **Reducers** (`mattermost/mattermost: webapp/channels/src/reducers/views/rhs.ts`):
  - `rhsState` (`#L228-L244`), `isSidebarOpen` (`#L397-L419`), `selectedPostId` (`#L21-L41`), `selectedChannelId` (`#L107-L130`), `previousRhsStates` (`#L132-L174`), `searchTerms` (`#L255-L269`), `searchTeam` (`#L271-L288`), `mentionFilters` (`#L293-L307`), `isSearchingFlaggedPost` (`#L367-L380`).

### 4.2 Toggle & Transition Matrix

| Initial RHS State | Trigger | Resulting `rhsState` | `isSidebarOpen` | `selectedPostId` / `previousRhsStates` |
| :--- | :--- | :--- | :--- | :--- |
| Closed (`null`) | Click `@` or `Ctrl+Shift+M` | `RHSStates.MENTION` | `true` | `''` / `[]` |
| Closed (`null`) | Click Bookmark | `RHSStates.FLAG` | `true` | `''` / `[]` |
| `RHSStates.MENTION` (unfiltered) | Click `@` or `Ctrl+Shift+M` | `null` (closed) | `false` | `''` / `[]` |
| `RHSStates.MENTION` (filtered) | Click `@` or `Ctrl+Shift+M` | `RHSStates.MENTION` (unfiltered, all teams) | `true` | `''` / `[]` |
| `RHSStates.FLAG` | Click Bookmark | `null` (closed) | `false` | `''` / `[]` |
| `RHSStates.MENTION` ↔ `RHSStates.FLAG` | Click the other button | Switches directly to target state | `true` | `''` / `[]` |
| Search / Thread / Pinned / Channel Info | Click `@` or Bookmark | Switches directly to `MENTION` / `FLAG` | `true` | `selectedPostId` cleared to `''`; `previousRhsStates` cleared to `[]` (`showMentions` and `showFlaggedPosts` do not pass `previousRhsState`) |

### 4.3 Search Bar (`searchTerms`), Channel Switch & Team Switch Interaction

- **Search Bar (`searchTerms`)**:
  - `runMentionSearch` (`actions/views/rhs.ts#L552-L569`) batches `UPDATE_RHS_SEARCH_TERMS` (with `mentionKeys.join(' ').trim() + ' '`) *followed by* `UPDATE_RHS_STATE` (`state: RHSStates.MENTION`).
  - However, the `searchTerms` reducer (`reducers/views/rhs.ts#L259-L263`) resets `searchTerms` to `''` on any `UPDATE_RHS_STATE` where `action.state !== RHSStates.SEARCH`. Because `redux-batched-actions` applies the batched actions in order, `state.views.rhs.searchTerms` ends up **`''`** (leaving the top `<NewSearch/>` bar blank, showing the `'Search'` placeholder at `new_search.tsx#L337-L342`).
  - `showFlaggedPosts` dispatches `UPDATE_RHS_STATE` (`state: RHSStates.FLAG`), which likewise clears `searchTerms` to `''`.
  - Submitting a new query in `<Search/>` while `isMentionSearch` is `true` (`components/search/search.tsx#L298-L302`) clears `searchTeam` to `null` and switches `rhsState` to `RHSStates.SEARCH` (which in turn resets `mentionFilters` to `defaultMentionFilters` at `reducers/views/rhs.ts#L297-L301`).
- **Channel & Team Switches**:
  - `TeamTypes.SELECT_TEAM` in `reducers/views/rhs.ts#L443-L444`, `#L465-L466` only resets `isSidebarExpanded` and `isMenuOpen` to `false`. Neither channel switching nor team switching closes `rhsState` or `isSidebarOpen`—Recent Mentions and Saved Messages stay open across channel and team switches.

---

## 5. Data Fetching, Mention-Key Filtering, Persistence, REST API v4 & Go Server Handlers

### 5.1 Complete REST API v4 Table

| Action / Trigger | Redux Action | `Client4` Method | HTTP Method & Path | Request / Response | Go Server Handler (`server/channels/api4/`) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Open Recent Mentions (all teams) or filter by team/channel/date | `showMentions` / `updateMentionFilters` → `performSearch` (`actions/views/rhs.ts#L279-L296`) → `searchPostsWithParams` (`mattermost-redux/actions/search.ts#L83-L151`) | `Client4.searchPostsWithParams` (`client4.ts#L3033-L3043`) | `POST /api/v4/posts/search` (when `teamId === ''`) or `POST /api/v4/teams/{team_id}/posts/search` (when `teamId` is set) | Body: `{terms, is_or_search: true, include_deleted_channels: true, time_zone_offset, page: 0, per_page: 20}`; Resp: `PostSearchResults` (`order`, `posts`, `matches`, `next_post_id`, `prev_post_id`, `first_inaccessible_post_time`) | `searchPostsInAllTeams` / `searchPostsInTeam` → `searchPosts` (`post.go#L41-L42`, `#L1056-L1140`) |
| Load more Recent Mentions (infinite scroll / page 1 prefetch) | `getMorePostsForSearch` (`mattermost-redux/actions/search.ts#L157-L167`) | `Client4.searchPostsWithParams` (`client4.ts#L3033-L3043`) | Same as above | Same body with `page: params.page + 1` | `searchPostsInAllTeams` / `searchPostsInTeam` (`post.go#L41-L42`) |
| Open Saved Messages | `showFlaggedPosts` (`actions/views/rhs.ts#L384-L417`) → `getFlaggedPosts` (`mattermost-redux/actions/search.ts#L244-L276`) | `Client4.getFlaggedPosts` (`client4.ts#L2949-L2954`) | `GET /api/v4/users/{user_id}/posts/flagged?channel_id=&team_id=&page=0&per_page=60` | Query: `channel_id`, `team_id`, `page`, `per_page` (`PER_PAGE_DEFAULT = 60`); Resp: `PostList` | `getFlaggedPostsForUser` (`post.go#L37`, `#L520-L560`) |
| Save (flag) a message | `flagPost(postId)` (`mattermost-redux/actions/posts.ts#L597-L609`) → `savePreferences` | `Client4.savePreferences` (`client4.ts#L3154-L3159`) | `PUT /api/v4/users/{user_id}/preferences` | Body: `[{user_id, category: 'flagged_post', name: postId, value: 'true'}]`; Resp: `StatusOK` | `InitPreference` → `updatePreferences` (`preference.go#L18`, `#L90-L150`) |
| Unsave (unflag) a message | `unflagPost(postId)` (`mattermost-redux/actions/posts.ts#L1199-L1211`) → `deletePreferences` | `Client4.deletePreferences` (`client4.ts#L3175-L3180`) | `POST /api/v4/users/{user_id}/preferences/delete` | Body: `[{user_id, category: 'flagged_post', name: postId, value: 'true'}]`; Resp: `StatusOK` | `InitPreference` → `deletePreferences` (`preference.go#L19`, `#L152`) |

### 5.2 Recent Mentions: Mention-Key Construction & Query Assembly

1. **User Mention Keys** (`getCurrentUserMentionKeys`, `mattermost-redux/selectors/entities/users.ts#L203-L236`):
   - `user.notify_props.mention_keys` (comma-separated custom keywords).
   - `user.first_name` (when `user.notify_props.first_name === 'true'`, marked `caseSensitive: true`).
   - `'@channel'`, `'@all'`, `'@here'` (when `user.notify_props.channel === 'true'`).
   - `'@' + user.username` (always added if not already in `mention_keys`).
2. **Group Mention Keys** (`getMyGroupMentionKeys(state, false)`, `mattermost-redux/selectors/entities/groups.ts#L315-L323`):
   - `@${group.name}` for all non-archived `allow_reference` groups the user belongs to.
3. **Channel-Wide Exclusion & Type Filtering** (`mentionKeysForTypes`, `utils/mention_search.ts#L41-L76`):
   - **Explicitly excludes `['@channel', '@all', '@here']`** (`#L51-L55`) so channel-wide broadcasts do not flood Recent Mentions.
   - Groups remaining keys into `'direct'` (`@${username}`), `'group'` (`getMyGroupMentionKeys`), and `'keyword'` (all other `ownKeys`), deduplicates, and drops blank strings (`#L57-L75`).
   - If `mentionKeys.length === 0`, `runMentionSearch` dispatches `clearSearch()` instead of running an empty-key search (`actions/views/rhs.ts#L545-L546`).
4. **Query String & Search Request** (`buildMentionSearchQuery`, `utils/mention_search.ts#L98-L113`):
   - Wraps every key in double quotes (`"${key}"`), appends `in:${channelId}` for each `filters.channelIds`, and appends `on:YYYY-MM-DD` (`'today'`) or `after:YYYY-MM-DD` (`'last_7_days'`, `now.subtract(7, 'days')`).
   - `performSearch` (`actions/views/rhs.ts#L290-L294`) computes `time_zone_offset` in seconds and calls `searchPostsWithParams(teamId ?? '', {terms, is_or_search: true, include_deleted_channels: true, time_zone_offset, page: 0, per_page: 20})`.
   - Note: `performSearch` also dispatches `searchFilesWithParams` in parallel (`#L293`) if `canSearchFiles(config)` is true, though Recent Mentions only renders post results.

### 5.3 Saved Messages: Server Query Ordering & Filtering

- `getFlaggedPostsForUser` (`server/channels/api4/post.go#L520-L543`) dispatches to `GetFlaggedPostsForChannel` if `channel_id != ""`, `GetFlaggedPostsForTeam` if `team_id != ""`, or `GetFlaggedPosts` otherwise (`actions/search.ts#L253` calls `Client4.getFlaggedPosts(userId)` with no filters, returning cross-team saved posts).
- `SqlPostStore.getFlaggedPosts` (`server/channels/store/sqlstore/post_store.go#L566-L633`):
  - Selects `Posts` whose `Id` is in `Preferences` (`UserId = ? AND Category = 'flagged_post'`) and `Posts.DeleteAt = 0`.
  - Inner-joins `Channels` and filters to `ChannelId IN (SELECT ChannelId FROM ChannelMembers WHERE UserId = ?)`.
  - Orders by `ORDER BY CreateAt DESC` with `LIMIT ? OFFSET ?` (`#L607-L608`).

---

## 6. RHS Panel UI, Result Items, Pagination, Empty States & Real-Time WebSocket Sync

### 6.1 Panel Chrome, Header, Loading & Empty States

- **Container & Header** (`search_results.tsx#L410-L423`, `search_results_header.tsx#L64-L118`):
  - Root `#searchContainer.SearchResults.sidebar-right__body`.
  - `<SearchResultsHeader newWindowHandler={newWindowHandler}>`:
    - Title `<h2 id='rhsPanelTitle'>`: `'Recent Mentions'` (`search_header.title2`, `#L205-L208`) or `'Saved messages'` (`search_header.title3`, `#L216-L219`).
    - When `isMentionSearch`: renders `<MentionFiltersButton/>` in the header (`#L420`) and `<MentionFilterChips/>` below it (`#L423`).
    - Right-side controls (`search_results_header.tsx#L82-L116`): Back button (when `canGoBack`), Expand/Collapse (`<ArrowExpandIcon/>` / `<ArrowCollapseIcon/>`, hidden if `previousRhsState === RHSStates.CHANNEL_INFO` or in popout), Popout button (`<PopoutButton/>`), and Close (`<CloseIcon/>`, `#searchResultsCloseButton`).
- **Loading State** (`search_results.tsx#L187`, `#L311-L316`):
  - `isLoading = isSearchingTerm || isSearchingFlaggedPost || isSearchingPinnedPost || !isOpened`.
  - Renders `<LoadingWrapper text='Searching...'/>`.
- **Empty States** (`search_results.tsx#L202-L220`, `#L328-L342`; `no_results_indicator.tsx#L42-L53`, `#L93-L104`):
  - Recent Mentions (unfiltered): `NoResultsVariant.Mentions` — title `'No mentions yet'`, subtitle `'Messages where someone mentions you or includes your trigger words are saved here.'`
  - Recent Mentions (filtered): `NoResultsVariant.MentionsFiltered` — title `'No mentions match your filters'`, subtitle `'Try removing or changing a filter to see more of your mentions.'`
  - Saved Messages: `NoResultsVariant.FlaggedPosts` — title `'No saved messages yet'`, subtitle `'To save something for later, open the context menu on a message and choose Save Message. Saved messages are only visible to you'`.

### 6.2 Result Items, Highlighting, Hover Actions & Pagination

- **Date Separators & Items** (`search_results/index.tsx#L37`, `#L72`; `search_results.tsx#L363-L387`):
  - `makeAddDateSeparatorsForSearchResults` injects date-line strings rendered as `<DateSeparator/>`.
  - Each post renders `<PostSearchResultsItem/>` (`post_search_results_item.tsx#L27-L45`), which renders `<PostComponent location={Locations.SEARCH} matches={props.matches} term={(!props.isFlaggedPosts && !props.isPinnedPosts && !props.isMentionSearch) ? props.searchTerm : ''} isMentionSearch={props.isMentionSearch}/>`.
  - Because `term` is `''` for both modes, **Recent Mentions** highlights via `matches` (server-returned Elasticsearch matches) and `mentionHighlight: props.isMentionSearch` (`post_component.tsx#L647-L649`), while **Saved Messages** has no search-term highlight.
  - Channel/team header above each item (`post_component.tsx#L795-L817`): displays `.search-channel__name`, optional `<ArchivedChannelIcon/>`, and `.search-team__name`.
  - Reactions below post (`post_component.tsx#L680-L681`): shown for Saved Messages (`props.isFlaggedPosts`), hidden for Recent Mentions (`Locations.SEARCH`).
- **Hover / Item Actions** (`post_options.tsx#L273-L307`, `Locations.SEARCH` branch):
  1. `<DotMenu/>` (`...` context menu)
  2. `<PostFlagIcon/>` (Save / Unsave bookmark toggle)
  3. `<CommentIcon/>` (Reply / Open Thread, when `props.canReply && !hasCRTFooter`)
  4. `<a className='search-item__jump'>Jump</a>` (navigates to `/${props.teamName}/pl/${post.id}` via `handleJumpClick`, `post_component.tsx#L457`)
- **Pagination**:
  - **Recent Mentions**: Auto-prefetches page 1 (`100ms` after `searchPage === 0`, `search_results.tsx#L107-L117`) and paginates on scroll (`handleScroll` with `GET_MORE_BUFFER = 30`, `#L119-L132`), showing `<LoadingSpinner/>` while `showLoadMore` is true (`#L189`, `#L400-L406`).
  - **Saved Messages**: Does **not** paginate on scroll (`!props.isFlaggedPosts` at `#L120` and `#L189`); loads a single page (`per_page = 60`).

### 6.3 Real-Time WebSocket Sync

- **Saved Messages (`state.entities.search.flagged`)**:
  - `actions/websocket_actions.ts#L616-L626`, `#L2065-L2094` handles `preference_changed`, `preferences_changed`, and `preferences_deleted`, dispatching `PreferenceTypes.RECEIVED_PREFERENCES` and `PreferenceTypes.DELETED_PREFERENCES`.
  - `mattermost-redux/reducers/entities/search.ts#L97-L130`:
    - `RECEIVED_PREFERENCES` with `category === 'flagged_post'` immediately prepends (`unshift`) newly saved `pref.name` (post ID) to `flagged` if not already present.
    - `DELETED_PREFERENCES` with `category === 'flagged_post'` immediately splices `pref.name` out of `flagged`.
  - `PostTypes.POST_REMOVED` (`#L87-L96`) removes deleted posts from `flagged` (and from `results` at `#L21-L29`).
- **Post Edits & Deletions**:
  - `WebSocketEvents.PostEdited` (`handlePostEditEvent`, `websocket_actions.ts#L1222-L1235`) dispatches `receivedPost(post, crtEnabled)`, updating the post content in `entities.posts.posts` (reflected immediately in both Recent Mentions and Saved Messages).
  - `WebSocketEvents.PostDeleted` (`handlePostDeleteEvent`, `websocket_actions.ts#L1270-L1285`) dispatches `postDeleted(post)`.
  - `WebSocketEvents.Posted` (`handleNewPostEvent`, `#L471-L474`) does **not** automatically insert new mentions into `state.entities.search.results`.

---

## 7. Cross-Reference with Current Repo (`ChotaMatter`)

Read-only inspection of `src/main.rs`, `src/search.rs`, `src/mattermost.rs`, `src/keywords.rs`, and `src/chat.rs`:

- **Already Implemented**:
  1. **Top Header & Settings Cog Anchor** (`src/search.rs#L1439-L1497`): `render_top_search_bar` renders the right-side `.h_flex()` cluster containing the search results toggle button (`topnav-toggle-results-btn`), the Settings cog button (`topnav-user-settings-btn`, `AssetIconName::Settings`), and the `@username` label.
  2. **Search Infrastructure & RHS Panel** (`src/search.rs#L30-L82`, `#L1639`, `src/main.rs#L810-L882`, `src/mattermost.rs#L770-L784`, `#L1490-L1531`): `SearchState`, `PostSearchRequest` (including `is_or_search`, `include_deleted_channels`, `time_zone_offset`, `page`, `per_page`), `mattermost::search_posts` (supporting both team-scoped `/api/v4/teams/{tid}/posts/search` and cross-team `/api/v4/posts/search`), `render_search_panel`, pagination, and `DateSeparator` grouping (`format_date_separator`) are already built.
  3. **Mention-Key Construction** (`src/keywords.rs#L33-L78`): `build_mention_keys` and `build_mention_keys_for_channel(user, ignore_channel_mentions)` already mirror `getCurrentUserMentionKeys` and support excluding `@channel`, `@all`, `@here` via `ignore_channel_mentions: true`.
  4. **Save / Unsave Post Preferences** (`src/mattermost.rs#L1694-L1721`, `src/main.rs#L3104-L3130`, `src/chat.rs#L2662`, `#L4042`): `is_post_saved`, `save_post` (`PUT /api/v4/users/me/preferences`), `unsave_post` (`POST /api/v4/users/me/preferences/delete`), and `LoginApp::toggle_save_post` (wired to post action buttons, context menu, and `s` shortcut) are already implemented.

- **Not Yet Implemented (or Divergent)**:
  1. **Top-Navbar Buttons**: No Recent Mentions (`@`) or Saved Messages (bookmark) icon buttons exist to the left of `topnav-user-settings-btn` in `src/search.rs`.
  2. **Keyboard Shortcut Conflict (`Ctrl+Shift+M`)**: `src/main.rs#L4527-L4532` currently binds `Ctrl+Shift+M` (`ks.modifiers.control && ks.modifiers.shift && ks.key == "m"`) to focus `this.channel_composer.input` instead of toggling Recent Mentions (and does not check `modifiers.secondary` for `⌘+Shift+M` on macOS).
  3. **RHS Filter Modes**: `SearchState` (`src/search.rs#L30-L46`) has no mode enum (`Search` vs `RecentMentions` vs `SavedMessages`), no `MentionFilters` state, and no dedicated headers/empty states (`No mentions yet`, `No saved messages yet`).
  4. **Flagged Posts API Client**: `src/mattermost.rs` has no `get_flagged_posts` (`GET /api/v4/users/{user_id}/posts/flagged`) helper yet.
  5. **Group Mention Keys**: `src/keywords.rs` does not yet include `getMyGroupMentionKeys` (`@group.name`) for mention-search query construction.
  6. **WebSocket Live Sync for Saved List**: `ChotaMatter` does not yet maintain a dedicated flagged-post ID list updated on `preference_changed` / `preferences_changed` / `preferences_deleted` events.
