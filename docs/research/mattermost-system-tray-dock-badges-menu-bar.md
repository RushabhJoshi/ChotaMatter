# Mattermost System Tray, Dock, Badges & Menu Bar — Primary-Source Research

**Pinned Upstream Revision**
- **`mattermost/desktop`** (default branch `master`): `79e97729ec0c59a02f538cd9648cede76db84e5a`

**Local Repository Baseline**
- **Repository**: `RushabhJoshi/ChotaMatter` (`/home/indianic/Projects/matter_most`, `HEAD` `e2c1912`)
- **Installed UI Crates**: `gpui-kit 1.0.0`, `gpui-component 1.0.0`, `gpui-fast 0.1.23`, `gpui-fast-linux 0.1.23`, `gpui-fast-macos 0.1.23`, `gpui-fast-windows 0.1.23` (`Cargo.toml#L9`)
- **Feature Gap Source**: [mattermost-desktop-feature-gap.md](file:///home/indianic/Projects/matter_most/docs/research/mattermost-desktop-feature-gap.md#L90-L97) (Section 3.4)

---

## 1. Architectural Boundary (`mattermost/desktop` vs Native Rust / GPUI)

Official **Mattermost Desktop** (`mattermost/desktop`) implements OS-shell presence — system tray icons, tray context menus, Dock/taskbar/launcher unread badges, and the application menu bar — inside the **Electron main process**, driven by a centralized `AppState` event emitter and a `MenuManager` singleton:

- **`mattermost/desktop`** owns:
  - **System Tray** (`src/app/system/tray/tray.ts`): icon theme selection (`use_system` / `light` / `dark`), `normal` / `unread` / `mention` (plus `sessionExpired` tooltip) status updates, click / right-click / balloon-click handlers, and Windows-only destroy-on-quit.
  - **Tray Context Menu** (`src/app/menus/tray.ts`): top 9 ordered servers (truncated at 50 chars), `Preferences…` / `Settings…` (guarded by `isCloseConfirmOpen()`), and `Quit`.
  - **Cross-server Status Aggregation & OS Badges** (`src/common/appState.ts`, `src/app/system/badge.ts`): aggregates expired, mention count, and unread flags across servers/views and updates Windows taskbar overlay icons (`setOverlayIcon`), macOS Dock tile badge (`app.dock.setBadge`), and Linux launcher badge count (`app.setBadgeCount`).
  - **Application Menu Bar** (`src/app/menus/index.ts`, `src/app/menus/appMenu/*.ts`): builds the macOS app menu (when `darwin`) plus `File`, `Edit`, `View`, `History`, `Window`, and `Help` menus, assigns `Menu.setApplicationMenu`, updates the tray context menu, hides the native menu bar on `BaseWindow`, and exposes a popup/Alt-focused menu on Windows/Linux.

**Native Rust / GPUI Boundary (ChotaMatter)**:
- **Electron/Chromium-only mechanics (do not port literally)**:
  - Canvas-in-`webContents.executeJavaScript` badge rasterization (`badge.ts#L31-L67`).
  - `History` menu browser Back/Forward stack (`history.ts#L8-L26`, marked **N/A** in Section 3.2).
  - `View -> Clear Cache and Reload` WebContents cache clear (`view.ts#L122-L130`), `Developer Tools` / `Developer Mode` Electron toggles (`view.ts#L20-L104`, marked **N/A** in Section 3.15), and `Edit -> Paste and Match Style` rich-HTML stripping (`edit.ts#L33-L35`).
  - Electron `role` shortcuts and `ipcMain` `OPEN_APP_MENU` / `EMIT_CONFIGURATION` / `UPDATE_SHORTCUT_MENU` plumbing.
- **Native-applicable desktop behaviors**:
  - Cross-platform system tray icon with state variants (`normal`, `unread`, `mention`, expired tooltip) and theme selection (`use_system`, `light`, `dark`).
  - Tray context menu listing up to 9 servers, Settings/Preferences (guarded when the Close Application modal is open), and Quit.
  - OS badge surfaces driven by `ShellBadgeSnapshot` (`src/servers/runtime.rs#L1780-L1811`): macOS Dock label, Windows taskbar overlay icon (`99+` cap), Linux Unity LauncherEntry D-Bus signal.
  - Native macOS application menu bar (via GPUI `App::set_menus`) and Windows/Linux in-window menu bar / popup menu (via `gpui-component` `AppMenuBar` or TitleBar menu trigger), delegating actions through ChotaMatter's existing shortcut and runtime layer.
- **Boundary with Section 3.7 (Notifications)**:
  - Attention-grabbing effects — Windows/Linux `mainWindow.flashFrame(flash)` and macOS `app.dock.bounce(bounceIconType)` — are **not** part of `badge.ts` or Section 3.4. They live in `src/main/notifications/index.ts#L147`, `#L191`, `#L233`, `#L345-L354` (controlled by `notifications.flashWindow`, `notifications.bounceIcon`, and `notifications.bounceIconType`) and are tracked under **Section 3.7**.

---

## 2. System Tray Icon, States, Themes, Assets & Lifecycle

### 2.1 Asset Inventory & Theme Resolution

Tray assets live under `src/assets/` (with Windows SVG sources under `resources/windows/`):

| Platform | Theme | `normal` | `unread` | `mention` | Source |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Windows** (`win32`) | `light` (dark-mode taskbar) | `windows/tray_light.ico` | `windows/tray_light_unread.ico` | `windows/tray_light_mention.ico` | `src/app/system/tray/tray.ts#L55-L61`, `src/assets/windows/` |
| **Windows** (`win32`) | `dark` (light-mode taskbar) | `windows/tray_dark.ico` | `windows/tray_dark_unread.ico` | `windows/tray_dark_mention.ico` | `src/app/system/tray/tray.ts#L55-L61`, `src/assets/windows/` |
| **Windows** (`win32`) | `use_system` | Maps `Config.getWindowsSystemDarkMode() ? 'light' : 'dark'` (inverted icon color vs taskbar) | Same | Same | `tray.ts#L49-L52`, `src/common/config/index.ts#L260-L262` |
| **macOS** (`darwin`) | All themes (ignored) | `osx/menuIcons/MenuIcon16Template.png` (`.setTemplateImage(true)`) | `osx/menuIcons/MenuIconUnread16Template.png` (`.setTemplateImage(true)`) | Reuses `osxUnread` (`MenuIconUnread16Template.png`) | `tray.ts#L62-L76`, `src/assets/osx/menuIcons/` (`16`/`20`/`24`/`32` + `@2x`) |
| **Linux** (`linux`) | `dark` | `linux/top_bar_dark_16.png` | `linux/top_bar_dark_unread_16.png` | `linux/top_bar_dark_mention_16.png` | `tray.ts#L77-L84`, `src/assets/linux/` (`16` + `@2x`) |
| **Linux** (`linux`) | `light` / `use_system` / any other | `linux/top_bar_light_16.png` | `linux/top_bar_light_unread_16.png` | `linux/top_bar_light_mention_16.png` | `tray.ts#L85-L93` |

- Editable vector sources for Windows tray icons exist at `resources/windows/tray.svg`, `resources/windows/tray_unread.svg`, and `resources/windows/tray_mention.svg`.
- **No separate `sessionExpired` icon asset exists** on any OS; `onAppStateUpdate` reuses `this.images['mention']` with a distinct tooltip (`tray.ts#L162-L163`).

> [!WARNING]
> **Upstream tray asset & theme quirks in `mattermost/desktop` (`79e97729`)**:
> 1. **Linux `use_system` is never resolved**: `tray.ts#L79-L92` only checks `if (trayIconTheme === 'dark')`; `use_system` falls into the `else` branch commented `//Fallback for invalid theme setting` and unconditionally loads `top_bar_light_16.png`.
> 2. **Windows `use_system` reads `AppsUseLightTheme` instead of `SystemUsesLightTheme`**: `src/common/config/policyConfigLoader.ts#L27-L41` queries `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme` (which reflects app theme rather than taskbar theme when the two differ).
> 3. **macOS theme-change listener clobbers unread/mention icon**: `tray.ts#L36-L40` subscribes to `AppleInterfaceThemeChangedNotification` and unconditionally calls `this.tray?.setImage(this.images.normal)` instead of `this.images[this.status]`.
> 4. **`darkModeChange` only fires when switching *to* dark mode**: `src/common/config/index.ts#L105-L107` writes `if (newData.darkMode && newData.darkMode !== this.darkMode)`, so switching from `true` back to `false` never emits `darkModeChange` to trigger `Tray.refreshImages(Config.trayIconTheme)` (`src/main/app/config.ts#L108-L113`).

### 2.2 Status State Machine & Precedence

`TrayIcon` subscribes to `AppState.on(UPDATE_APPSTATE_TOTALS, this.onAppStateUpdate)` in its constructor (`src/app/system/tray/tray.ts#L29`):

| Priority | Condition (`tray.ts#L157-L167`) | Icon Key | Tooltip (`defaultMessage`) |
| :-: | :--- | :--- | :--- |
| 1 | `anyMentions > 0` | `'mention'` | `'You have been mentioned'` |
| 2 | `anyUnreads` | `'unread'` | `'You have unread channels'` |
| 3 | `anyExpired` | `'mention'` | `'Session Expired: Please sign in to continue receiving notifications.'` |
| 4 | Otherwise | `'normal'` | `app.name` |

Note that `unread` takes precedence over `sessionExpired` in the tray tooltip/icon, whereas `mention` takes precedence over both.

### 2.3 Mouse & Platform Click Interactions

Registered in `TrayIcon.init` (`src/app/system/tray/tray.ts#L42-L45`):
- **Tooltip**: initialized to `app.name` (`tray.ts#L42`).
- **`click`** (`tray.ts#L131-L155`):
  - **macOS (`darwin`)**: calls `this.tray?.popUpContextMenu()` and returns immediately (`tray.ts#L135-L138`) — clicking the menu-bar icon never opens the main window directly.
  - **Windows (`win32`) & Linux (`linux`)**: calls `MainWindow.show()`, checks `if (mainWindow.isMinimized()) { mainWindow.restore(); mainWindow.show(); }`, and calls `mainWindow.focus()` (`tray.ts#L141-L154`).
  - *Linux upstream note* (`tray.ts#L128-L130`): Electron's tray `click` event only fires when the desktop supports `StatusIconLinuxDbus` (StatusNotifierItem); fallback tray hosts only expose the context menu.
- **`right-click`** (`tray.ts#L44`): calls `this.tray?.popUpContextMenu()`.
- **`balloon-click`** (`tray.ts#L45`): delegates to `this.onClick` (Windows balloon notifications).

### 2.4 Exact Boot, Config-Update & Teardown Lifecycle

1. **Before `app.whenReady()`** (`src/main/app/initialize.ts#L216`, `#L240-L242`):
   - `Tray.refreshImages(Config.trayIconTheme)` preloads platform icons (also triggered by initial `Config.once('update', ...)` via `handleConfigUpdate` at `initialize.ts#L162` → `src/main/app/config.ts#L101-L103`).
   - On `darwin` and `win32`, `nativeTheme.on('updated', handleUpdateTheme)` updates `Config.set('darkMode', nativeTheme.shouldUseDarkColors)` (`src/main/app/config.ts#L57-L61`).
2. **After `app.whenReady()`** (`src/main/app/initialize.ts#L489-L500`):
   - `shouldShowTrayIcon()` (`src/main/app/utils.ts#L59-L61`) returns `Config.showTrayIcon || process.platform === 'win32'`.
   - If `true`, calls `Tray.init(Config.trayIconTheme)` (`initialize.ts#L489-L491`).
   - Calls `setupBadge()` (`initialize.ts#L492`).
   - Calls `i18nManager.useConfiguredLanguage(Config.appLanguage)` (`initialize.ts#L498`).
   - Calls `MenuManager.refreshMenu()` (`initialize.ts#L500`), which attaches `createTrayMenu()` to `Tray.setMenu(...)` when `shouldShowTrayIcon()` is `true` (`src/app/menus/index.ts#L62-L64`).
3. **Runtime config updates** (`src/main/app/config.ts#L74`, `#L101-L105`):
   - `setUnreadBadgeSetting(newConfig && newConfig.showUnreadBadge)` updates badge setting and triggers `AppState.emitStatus()` (`badge.ts#L136-L139`).
   - If `newConfig.trayIconTheme` is truthy, calls `Tray.refreshImages(newConfig.trayIconTheme)`.
   - Emits `EMIT_CONFIGURATION`, which causes `MenuManager.refreshMenu()` to rebuild both the application menu and the tray context menu (`src/app/menus/index.ts#L34`).
   - Toggling `showTrayIcon` does **not** dynamically create or destroy the tray icon; the Settings UI explicitly states *"Setting takes effect after restarting the app."* (`SettingsModal/definition.tsx#L112-L115`).
4. **Teardown** (`src/main/app/app.ts#L88-L95`, `tray.ts#L104-L108`):
   - `before-quit` calls `sentryHandler.flush()`, `Tray.destroy()`, and sets `global.willAppQuit = true`.
   - `Tray.destroy()` only calls `this.tray?.destroy()` on **`win32`** (`tray.ts#L105-L107`), leaving tray teardown on macOS/Linux to process exit.

Unit tests in `src/app/system/tray/tray.test.js` verify `handleConfigUpdate` calling `Tray.refreshImages` (`#L88-L108`), asset paths across `darwin` (`#L110-L127`), `win32` light/dark (`#L129-L167`), `linux` light/dark (`#L169-L207`), and `win32` `use_system` inversion (`#L209-L275`).

---

## 3. Tray Context Menu

Implemented in `src/app/menus/tray.ts#L16-L55` (`createTrayMenu`):

| Order | Item / Label | Dynamic Condition & Truncation | Click Action |
| :-: | :--- | :--- | :--- |
| 1 | Up to **9** ordered servers (`servers.slice(0, 9)`) | Label truncated at **50 chars** with ASCII `...` (`server.name.length > 50 ? `${server.name.slice(0, 50)}...` : server.name`, `tray.ts#L19-L21`) | `MainWindow.show(); ServerManager.updateCurrentServer(server.id);` (`tray.ts#L22-L25`) |
| 2 | Separator | Always present (even when 0 servers are configured) | — |
| 3 | `'Preferences…'` (`darwin`) / `'Settings…'` (`win32`, `linux`) | `process.platform === 'darwin'` (`tray.ts#L30`) | Guards `if (!mainWindow || MessageModal.isCloseConfirmOpen()) return;` (`tray.ts#L33`); otherwise `mainWindow.show()` and opens `ModalConstants.SETTINGS_MODAL` via `ModalManager.addModal(...)` (`tray.ts#L37-L45`) |
| 4 | Separator | Always present | — |
| 5 | `{role: 'quit'}` | Always present (`tray.ts#L50`) | Electron built-in quit role |

- **Refresh triggers**: `Tray.setMenu(createTrayMenu())` runs only inside `MenuManager.refreshMenu()` (`src/app/menus/index.ts#L62-L64`), guarded by `shouldShowTrayIcon()` (events listed in §5.1). Note that `updateServerInfos` also calls `MenuManager.refreshMenu()` explicitly (`src/main/app/utils.ts#L202`).
- **Minor upstream asymmetry**: `MessageModal.isCloseConfirmOpen()` guards the Settings item (`tray.ts#L33`), but does **not** guard server-switch clicks (`tray.ts#L22-L25`). Also, Settings uses `ModalManager.addModal` from the tray menu versus `ModalManager.addPriorityModal` from the app menu (`src/main/app/intercom.ts#L195`).
- Verified by `src/app/menus/tray.test.js` (`#L53-L72` 9-server cap, `#L74-L99` server click shows `MainWindow`, `#L101-L123` settings click, `#L125-L137` close-confirm guard).

---

## 4. Unread / Mention / Expired Aggregation & OS Badges

### 4.1 Aggregation Pipeline (`AppState`)

`src/common/appState.ts` is the single hub driving **both** the system tray (`tray.ts#L29`) and OS badges (`badge.ts#L142`):

```mermaid
flowchart LR
    WCM["webContentsManager.ts<br/>handleUnreadsAndMentionsChanged (L259)<br/>handleSessionExpired (L280)"]
    MWV["MattermostWebContentsView.ts<br/>reload (L228) / destroy (L251)"]
    AS["AppState (src/common/appState.ts)<br/>emitStatus() (L133-L142)"]
    TRAY["TrayIcon.onAppStateUpdate<br/>(tray.ts#L157-L167)"]
    BADGE["showBadge<br/>(badge.ts#L118-L134)"]

    WCM -->|"updateUnreadsAndMentionsPerServer<br/>updateExpired"| AS
    MWV -->|"updateExpired(false) / clear(viewId)"| AS
    AS -->|"UPDATE_APPSTATE_TOTALS<br/>(anyExpired, totalMentions, anyUnreads)"| TRAY
    AS -->|"UPDATE_APPSTATE_TOTALS"| BADGE
    TRAY --> OS1["Tray image + tooltip"]
    BADGE --> OS2["Win: setOverlayIcon<br/>macOS: dock.setBadge<br/>Linux: app.setBadgeCount"]
```

- Only the **primary view** of a server updates server-wide unreads/mentions (`webContentsManager.ts#L255-L259`) and session expiry (`webContentsManager.ts#L271-L280`).
- Server removal (`appState.ts#L51-L57`) and logout (`appState.ts#L45-L49`) clear that server's entries and re-emit totals.

> [!NOTE]
> **Two subtle bugs in `src/common/appState.ts`**:
> - `emitStatus()` (`appState.ts#L139-L140`) concatenates **both** `this.mentions` and `this.mentionsPerServer` (and `this.unreads` + `this.unreadsPerServer`). This avoids double-counting today only because production callers exclusively use `updateUnreadsAndMentionsPerServer`, leaving the view-level maps empty.
> - `clear(viewId)` (`appState.ts#L115`) calls `this.expired.delete(viewId)`, even though `this.expired` is keyed by `serverId` (`appState.ts#L78`).

### 4.2 Per-OS Badge Mechanisms & Precedence

| OS | Mechanism & Source | `mentionCount > 0` | `showUnreadBadge && showUnreadBadgeSetting` | `sessionExpired` | None |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Windows** (`win32`) | `mainWindow.setOverlayIcon(overlay, description)` (`src/app/system/badge.ts#L69-L99`) | `'99+'` if `> 99` (`MAX_WIN_COUNT = 99`, `#L15`), else count string; `small = mentionCount > 99` | `'•'` (`#L91-L93`) | `'!'` (`#L94-L96`) | `overlay = null` (`#L70`, `#L81`) |
| **macOS** (`darwin`) | `app.dock?.setBadge(badge)` (`badge.ts#L101-L111`) | Exact count string (no `99+` cap) (`#L103-L104`) | `'•'` (`#L105-L106`) | `'!'` (`#L107-L108`) | `''` (`#L102`) |
| **Linux** (`linux`) | `app.setBadgeCount(mentionCount + countExpired)` (`badge.ts#L113-L116`) | `mentionCount` (plus `1` if `sessionExpired`) | **Ignored** (setting not exposed on Linux) | `+1` added to `mentionCount` | `0` |

**Windows overlay rendering details (`badge.ts#L31-L67`)**:
- Hardcodes `const scale = 2;` with a comment *"should rely display dpi"* (`#L32`).
- Canvas size is `(small ? 20 : 16) * scale` (`32×32` px normally, `40×40` px for `99+` so three characters fit cleanly).
- Draws a filled circle in `#FF1744` (Material Red A400), centered white sans-serif text at `(11 * scale)px`, exported via `canvas.toDataURL()`.
- Because Electron's main process lacks a DOM `<canvas>`, `createDataURL` executes `drawBadge` inside `mainWindow.webContents.executeJavaScript(...)` (`badge.ts#L60-L67`).
- Accessible descriptions (`badge.ts#L86-L97`): `'You have no unread messages'`, `'You have unread mentions ({mentionCount})'`, `'You have unread channels'`, `'Session Expired: Please sign in to continue receiving notifications.'`.
- All three OS branches are covered in `src/app/system/badge.test.js#L35-L135`.

---

## 5. Native OS Application Menu Bar

### 5.1 `MenuManager`, Visibility & `autoHideMenuBar`

- **`MenuManager`** (`src/app/menus/index.ts#L31-L69`) rebuilds both the application menu (`Menu.setApplicationMenu`) and the tray menu on:
  - `ipcMain`: `UPDATE_SHORTCUT_MENU`, `EMIT_CONFIGURATION` (`#L33-L34`)
  - `DeveloperMode`: `DEVELOPER_MODE_UPDATED` (`#L36`)
  - `TabManager`: `TAB_ADDED`, `TAB_REMOVED`, `TAB_ORDER_UPDATED` (`#L37-L39`)
  - `ViewManager`: `VIEW_TITLE_UPDATED` (`#L40`)
  - `MainWindow`: `MAIN_WINDOW_FOCUSED` (`#L41`)
  - Explicit call from `updateServerInfos` (`src/main/app/utils.ts#L202`) and initial boot (`initialize.ts#L500`).
- **Top-level menu order** (`src/app/menus/index.ts#L45-L57`):
  - On `darwin`: **`{appName}`**, `File`, `Edit`, `View`, `History`, `Window`, `Help` (7 menus).
  - On `win32` / `linux`: `File`, `Edit`, `View`, `History`, `Window`, `Help` (6 menus).
- **Menu bar visibility & `Alt`-key behavior**:
  - `BaseWindow` unconditionally hides the native menu bar via `this.win.setMenuBarVisibility(false)` (`src/app/windows/baseWindow.ts#L71`).
  - `MainWindow` **never** calls `setAutoHideMenuBar(true)`. On non-macOS, standalone `Alt` press/release sends `FOCUS_THREE_DOT_MENU` (`baseWindow.ts#L113-L138`), and clicking the custom title-bar menu button invokes `window.desktop.openAppMenu(buttonX)` (`src/renderer/index.tsx#L16-L20` → `src/main/app/initialize.ts#L261-L263` → `src/main/app/intercom.ts#L136-L158`), calling `windowMenu.popup({window, x: buttonX + 14, y: 18})`.
  - **Popout Windows** (`src/app/windows/popoutManager.ts#L144-L146`, `#L193-L202`): when `Config.useNativeTitleBar` is `true`, calls `window.browserWindow.setAutoHideMenuBar(true)` and wires `createSetNativeTitleBar` (`src/app/popoutMenu.ts#L93-L102`) on `Alt` (non-macOS) to attach a `Popout Menu` bar (`Copy Link`, `Move to Main Window` / `Move to New Window`, `Close Window` / `Close Tab`, `Developer Tools`). Otherwise it reuses `window.handleAltKeyPressed`.
  - **Calls Widget** (`src/app/callsWidgetWindow.ts#L378`, `#L406`): calls `setMenuBarVisibility(false)` on the widget window and sets `autoHideMenuBar: true` on the Calls popout window.

### 5.2 Complete Item-by-Item Menu Inventory

Legend: **Native** = applicable in ChotaMatter · **N/A** = Electron/WebView-specific · **Deferred** = depends on another pending Section 3.x subsystem.

#### macOS App Menu (`src/app/menus/appMenu/file.ts#L18-L46`, `darwin` only)

| Label | Accelerator / Role | Condition | Action | Classification |
| :--- | :--- | :--- | :--- | :--- |
| `About {appName}` | `role: 'about'` | `darwin` | macOS About panel | **Native** |
| `Preferences…` | `CmdOrCtrl+,` | `darwin` | `handleShowSettingsModal()` | **Native** (`src/shortcuts.rs`) |
| `Sign in to Another Server` | — | `enableServerManagement && hasServers()` | `ServerHub.showNewServerModal()` | **Native** |
| `Hide {appName}` | `role: 'hide'` | `darwin` | `cx.hide()` | **Native** (macOS GPUI impl) |
| `Hide Others` | `role: 'hideOthers'` | `darwin` | `cx.hide_other_apps()` | **Native** (macOS GPUI impl) |
| `Show All` | `role: 'unhide'` | `darwin` | `cx.unhide_other_apps()` | **Native** (macOS GPUI impl) |
| `Quit {appName}` | `role: 'quit'` | `darwin` | Quit app | **Native** (`src/shortcuts.rs`) |

#### `File` Menu (`src/app/menus/appMenu/file.ts#L48-L166`)

| Label | Accelerator / Role | Condition | Action | Classification |
| :--- | :--- | :--- | :--- | :--- |
| `New Window` | `CmdOrCtrl+N` | `currentServerId`; disabled if view limit reached | `PopoutManager.createNewWindow` | **Native** (`src/shortcuts.rs`) |
| `New Tab` | `CmdOrCtrl+T` | `currentServerId`; disabled if view limit reached | Create `TAB` view & switch | **Native** (`src/shortcuts.rs`) |
| `Close Window` | `CmdOrCtrl+Shift+W` if main content focused, else `CmdOrCtrl+W` | Always (`role: 'close'`) | Close focused window | **Native** (`src/shortcuts.rs`) |
| `Close Tab` | `CmdOrCtrl+W` | Main content focused & `tabs.length > 1` (else hidden `Close Window` item binds `CmdOrCtrl+W`) | Remove active tab (or close popout) | **Native** (`src/shortcuts.rs`) |
| `Settings…` | `CmdOrCtrl+,` | `process.platform !== 'darwin'` | `handleShowSettingsModal()` | **Native** (`src/shortcuts.rs`) |
| `Sign in to Another Server` | — | `process.platform !== 'darwin' && enableServerManagement && hasServers()` | `ServerHub.showNewServerModal()` | **Native** |
| `Exit` | `CmdOrCtrl+Q` / `role: 'quit'` | `process.platform !== 'darwin'` | Quit app | **Native** (`src/shortcuts.rs`) |

#### `Edit` Menu (`src/app/menus/appMenu/edit.ts#L8-L42`)

| Label | Accelerator / Role | Action | Classification |
| :--- | :--- | :--- | :--- |
| `Undo` | `CmdOrCtrl+Z` / `role: 'undo'` | Undo text edit | **Native** (`OsAction::Undo`) |
| `Redo` | `CmdOrCtrl+SHIFT+Z` / `role: 'redo'` | Redo text edit | **Native** (`OsAction::Redo`) |
| `Cut` | `CmdOrCtrl+X` / `role: 'cut'` | Cut selection | **Native** (`OsAction::Cut`) |
| `Copy` | `CmdOrCtrl+C` / `role: 'copy'` | Copy selection | **Native** (`OsAction::Copy`) |
| `Paste` | `CmdOrCtrl+V` / `role: 'paste'` | Paste | **Native** (`OsAction::Paste`) |
| `Paste and Match Style` | `CmdOrCtrl+SHIFT+V` / `role: 'pasteAndMatchStyle'` | Plain-text paste | **N/A** (native composer is plain text; no rich-HTML paste) |
| `Select All` | `CmdOrCtrl+A` / `role: 'selectAll'` | Select all text | **Native** (`OsAction::SelectAll`) |

#### `View` Menu (`src/app/menus/appMenu/view.ts#L19-L214`)

Uses `getFocusedOrActiveTabView()` (`src/app/menus/appMenu/menuTargetView.ts#L7-L9`) for reload targets.

| Label | Accelerator / Role | Condition | Action | Classification |
| :--- | :--- | :--- | :--- | :--- |
| `Find…` | `CmdOrCtrl+F` | Always | `WebContentsManager.getFocusedView()?.openFind()` | **Native** (`src/shortcuts.rs` `OpenSearch`) |
| `Reload` | `CmdOrCtrl+R` | Always | Reload focused/active view | **Native** (`src/shortcuts.rs`) |
| `Clear Cache and Reload` | `Shift+CmdOrCtrl+R` | Always | `clearCacheAndReloadView` | **N/A** / partial (native `HardReloadView` refetches data; no Chromium cache) |
| `Toggle Full Screen` | `Ctrl+Cmd+F` (`darwin`) / `F11` (`win32`) | `process.platform !== 'linux'` (omitted on Linux in upstream) | `role: 'togglefullscreen'` | **Native** (`src/shortcuts.rs` supports all 3 OSes) |
| `Actual Size` | `CmdOrCtrl+0` / `role: 'resetZoom'` | Always | Reset zoom | **Native** (`src/zoom.rs`) |
| `Zoom In` | `CmdOrCtrl+=` (+ hidden `CmdOrCtrl+Shift+=`, `CmdOrCtrl+Plus`) | Always | Zoom in | **Native** (`src/zoom.rs`) |
| `Zoom Out` | `CmdOrCtrl+-` (+ hidden `CmdOrCtrl+Shift+-`) | Always | Zoom out | **Native** (`src/zoom.rs`) |
| `Downloads` | — | Enabled when `downloadsManager.hasDownloads()` | Open downloads dropdown | **Deferred** (Section 3.9) |
| `Clear Data for Current Server` | — | `currentServerId` | `clearDataForServer(server)` | **Native** (implemented in `src/servers/ui.rs`) |
| `Clear All Data` | — | Always | `clearAllData()` | **Native** (implemented in `src/servers/ui.rs`) |
| `Developer Tools` submenu | `Alt+Cmd+I` / `Ctrl+Shift+I`, `F12`, Calls widget entries, 5 `DeveloperMode` checkboxes | DevTools always; Calls when open; checkboxes when `DeveloperMode.enabled()` | Electron DevTools & flags | **N/A** (Section 3.15) |
| `Toggle Dark Mode` | — | `process.platform === 'linux'` | `Config.set('darkMode', !Config.darkMode)` | **Deferred** (Section 3.16 theme syncing) |

#### `History` Menu (`src/app/menus/appMenu/history.ts#L8-L26`)

| Label | Accelerator | Action | Classification |
| :--- | :--- | :--- | :--- |
| `Back` | `Cmd+[` (`darwin`) / `Alt+Left` | `getFocusedOrActiveTabView()?.goToOffset(-1)` | **N/A** (Section 3.2: Electron WebView history stack) |
| `Forward` | `Cmd+]` (`darwin`) / `Alt+Right` | `getFocusedOrActiveTabView()?.goToOffset(1)` | **N/A** (Section 3.2) |

#### `Window` Menu (`src/app/menus/appMenu/window.ts#L14-L90`)

Sets `role: 'windowMenu'` on `darwin` (`#L87`).

| Label | Accelerator / Role | Condition | Action | Classification |
| :--- | :--- | :--- | :--- | :--- |
| `Minimize` | `''` on `win32` (removes default); OS default otherwise | Always (`role: 'minimize'`) | Minimize window | **Native** |
| `Zoom` | `role: 'zoom'` | `darwin` | macOS window zoom | **Native** |
| `Show Servers` | `Cmd+Ctrl+S` (`darwin`) / `Ctrl+Shift+S` | `ServerManager.hasServers()` | `ipcMain.emit(OPEN_SERVERS_DROPDOWN)` | **Native** (`src/shortcuts.rs`) |
| Dynamic servers (first **9**) | `Cmd+Ctrl+{1..9}` (`darwin`) / `Ctrl+Shift+{1..9}` | Ordered servers `slice(0, 9)` | `updateCurrentServer(server.id)` | **Native** (`src/shortcuts.rs`) |
| Dynamic tabs under active server (first **9**) | `CmdOrCtrl+{1..9}` | `currentServerId === server.id`, label indented 4 spaces | `TabManager.switchToTab(view.id)` | **Native** (`src/shortcuts.rs`) |
| `Select Next Tab` | `Ctrl+Tab` (all OSes) | `currentServerId` | `switchToNextTab()` | **Native** (`src/shortcuts.rs`) |
| `Select Previous Tab` | `Ctrl+Shift+Tab` (all OSes) | `currentServerId` | `switchToPreviousTab()` | **Native** (`src/shortcuts.rs`) |
| `Bring All to Front` | `role: 'front'` | `darwin` | macOS bring all forward | **Native** |

#### `Help` Menu (`src/app/menus/appMenu/help.ts#L19-L138`)

| Label | Condition | Action | Classification |
| :--- | :--- | :--- | :--- |
| `Check for Updates` | `Config.canUpgrade` | `UpdateManager.checkForUpdates(true)` | **Deferred** (Section 3.13 Auto-Updater) |
| `User Guide` | `isHttpLink(currentRemoteInfo?.helpLink ?? Config.helpLink)` | `openExternalSafely(helpLink)` | **Native** (`cx.open_url`, Section 3.12) |
| `Mattermost Academy` | `isHttpLink(Config.academyLink)` | `openExternalSafely(academyLink)` | **Native** (`cx.open_url`) |
| `Show Logs` | Always | `shell.showItemInFolder(logPath)` | **Deferred** (Section 3.14 Logging) |
| `Run Diagnostics` | Always | `Diagnostics.run()` | **Deferred** (Section 3.14 Diagnostics) |
| `Report a Problem` | `isHttpLink(remoteInfo.reportProblemLink ?? EE/TE default)` | `openExternalSafely(link)` | **Native** (`cx.open_url`) |
| `Desktop App Version {version}[ commit: {hash}]` | Always | Copy version string to clipboard | **Native** |
| `{server.name}` (disabled header) + `    Server Version {version}` / `Unavailable` | Per ordered server | Copy server version string to clipboard (enabled iff version defined) | **Native** (`ServerRemoteInfo` already fetched) |

---

## 6. Settings UI, Config Schema & Cross-Feature Interactions

| Key | Default (`defaultPreferences.ts`) | Validator (`Validator.ts` V4) | Settings UI Platform Gate (`SettingsModal/definition.tsx`) | Runtime Interaction / Restart |
| :--- | :--- | :--- | :--- | :--- |
| `showTrayIcon` | `true` (`#L35`) | `boolean().default(false)` (`#L177`) | `darwin \|\| linux` (`#L98`); macOS label `'Show icon in the menu bar'`, Linux `'Show icon in the notification area'` (`#L100-L109`) | **Restart required** (`#L112-L115`); Windows ignores `false` (`shouldShowTrayIcon()`, `utils.ts#L59-L61`). |
| `trayIconTheme` | `'use_system'` (`#L36`) | `'light' \| 'dark' \| 'use_system'`, default `'use_system'` (`#L178`) | `(linux \|\| win32) && showTrayIcon` (`#L122`); radio options `use_system`, `light`, `dark` (`#L130-L158`) | **Immediate** via `Tray.refreshImages` (`config.ts#L101-L103`). Note Linux ignores `use_system` (`tray.ts#L79-L92`). |
| `minimizeToTray` | `process.platform !== 'linux'` (`#L37`) | `boolean().default(false)` (`#L179`) | `linux \|\| win32` (`#L182`) | **Restart required** label (`#L197-L200`). Getter `Config.minimizeToTray` lacks `?? defaultPreferences.minimizeToTray` (`config/index.ts#L211-L213`). |
| `hideOnStart` | `false` (`#L47`) | `boolean().default(false)` (`#L190`) | `win32 \|\| linux` (`#L79`) | Read once on `did-finish-load` (`mainWindow.ts#L103`). Upstream does **not** gate it on `showTrayIcon` on Linux! |
| `showUnreadBadge` | `true` (`#L43`) | `boolean().default(true)` (`#L185`) | `darwin \|\| win32` (`#L286`); under *Notifications* section (`#L276-L321`) | **Immediate** via `setUnreadBadgeSetting` → `AppState.emitStatus()` (`config.ts#L74`, `badge.ts#L136-L139`). Only gates the unread dot (`•`); mentions and `sessionExpired` always display. |

> [!NOTE]
> **Schema default divergence**: `defaultPreferences.ts#L35-L37` sets `showTrayIcon: true` and `minimizeToTray: process.platform !== 'linux'`, whereas `Validator.ts#L177-L179` defaults both to `false` (matching V1–V3 schemas `#L89-L91`, `#L111-L113`, `#L142-L144`).

---

## 7. Discrepancies & Notes vs `mattermost-desktop-feature-gap.md`

Relative to [mattermost-desktop-feature-gap.md](file:///home/indianic/Projects/matter_most/docs/research/mattermost-desktop-feature-gap.md#L90-L97):

1. **Row 1 (System tray icon)**: Omits the `sessionExpired` state (which reuses the `mention` icon with a dedicated tooltip at `tray.ts#L162-L163`) and `shouldShowTrayIcon()` forcing the tray on Windows (`src/main/app/utils.ts#L59-L61`). Also notes *"Not present"* without mentioning ChotaMatter's existing tray-gated lifecycle scaffolding (`CloseLifecycleState::tray_active`, `should_hide_on_start`, `minimize_to_tray` / `always_minimize` / `hide_on_start` in `src/close_lifecycle.rs`, `src/desktop.rs`, `src/desktop_settings.rs`).
2. **Row 2 (Tray context menu)**: Accurate source range; omits the 9-server cap, 50-char `...` truncation, and `isCloseConfirmOpen()` Settings-only guard.
3. **Row 3 (Unread & mention badge)**: Range `badge.ts#L85-L143` omits Windows canvas overlay generation (`#L31-L83`), `src/common/appState.ts`, and `defaultPreferences.ts#L43` (`showUnreadBadge`). Also does not note that ChotaMatter already computes `ShellBadgeSnapshot` (`src/servers/runtime.rs#L1780-L1811`).
4. **Row 4 (App menu bar)**: Omits the macOS-only **7th** top-level menu (`createAppMenu()` in `file.ts#L18-L46`), `menuTargetView.ts`, and `src/app/popoutMenu.ts` (Alt-activated `Popout Menu` on non-macOS popouts with `useNativeTitleBar`). Also marks the entire row Pending even though `History` is `N/A` (Section 3.2), `Developer Tools` is `N/A` (Section 3.15), and keyboard accelerators are already implemented in `src/shortcuts.rs`.

---

## 8. Local ChotaMatter Baseline & Verified GPUI / GPUI Kit API Surface

### 8.1 Existing ChotaMatter Building Blocks

| File | Existing Capability | Gap / Caveat for Section 3.4 |
| :--- | :--- | :--- |
| `Cargo.toml#L1-L25` | Already transitively locks `zbus` (`5.19.0`, `6.6.0`), `windows` (`0.57.0`, `0.61.3`, `0.62.2`), `objc2-app-kit` (`0.2.2`, `0.3.2`), and `raw-window-handle` (`0.6.2`) in `Cargo.lock` | No direct tray, menu (`muda`), or badge dependencies declared yet. |
| `src/close_lifecycle.rs#L83-L162` | `should_hide_on_start`, `CloseLifecycleState::new(tray_active)`, `request_close`, `confirm_close`, `confirm_minimize_to_tray`, confirmation modals | Hardcoded to `CloseLifecycleState::new(false)` at `src/main.rs#L705`; no tray show/hide actions wired yet. |
| `src/desktop.rs#L356-L416` | `DesktopSettings` persists `autostart`, `hide_on_start`, `start_in_fullscreen`, `use_native_title_bar`, `minimize_to_tray` (`cfg!(not(target_os = "linux"))`), `always_minimize`, `always_close`, `zoom_factor` | Missing `show_tray_icon`, `tray_icon_theme`, `show_unread_badge`. |
| `src/desktop_settings.rs#L44-L223`, `#L304-L365`, `#L628-L645` | `DesktopSettingsModalState` gates `hide_on_start` and `minimize_to_tray` on `tray_active` (`TRAY_REQUIRED_NOTE = "Requires System Tray"`) | Ready to flip live once a tray backend reports `tray_active = true`. |
| `src/servers/runtime.rs#L165-L209`, `#L1780-L1811` | `ShellBadgeSnapshot` (`active`, `background`, `total`), `format_mention_badge` (`"99+"`), `badge_from_parts` | **Priority mismatch vs upstream**: ChotaMatter's `badge_from_parts` orders `SessionExpired > Mentions > UnreadDot` (`#L178-L186`) and skips `has_unreads`/`mentions` on expired server slots (`#L1792-L1798`). Upstream orders `Mentions > Unread > SessionExpired` for tray/Win/macOS badges, and `Mentions + (Expired ? 1 : 0)` on Linux. |
| `src/shortcuts.rs` | Unified Tier 1–3 dispatcher (`Quit`, `Zoom`, `ToggleFullscreen`, `OpenDesktopSettings`, `ToggleServerSwitcher`, `SwitchServer(1..9)`, `SwitchTab(1..9)`, `NewTab`, `NewWindow`, `CloseActiveTab`, `CloseMainWindow`, `NextTab`, `PreviousTab`, `ReloadView`, `HardReloadView`, `OpenSearch`) | Nearly all menu-bar accelerators already resolve here; menu items can dispatch matching actions. |
| `src/single_instance.rs#L15` | `pub const APP_ID: &str = "com.chotamatter.desktop";` (passed to `WindowOptions::app_id` in `src/main.rs#L1616`, `#L10924`) | Needed for Linux `com.canonical.Unity.LauncherEntry` `.desktop` matching (`application://com.chotamatter.desktop.desktop`). |
| `src/icons.rs`, `src/main.rs#L10395-L10446`, `src/popout.rs#L1426-L1498` | Custom `TitleBar::new().window_controls(false)` with OS-aware `render_window_controls` and Linux `use_native_title_bar` (`WindowDecorations::Server` vs `Client`) | `TitleBar` has space for an optional menu button / `AppMenuBar` on Win/Linux. |

### 8.2 Verified GPUI (`gpui-fast 0.1.23`) & `gpui-component 1.0.0` API Surface

Directly verified in installed sources under `/home/indianic/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`:

| API | `gpui-fast-macos-0.1.23` | `gpui-fast-windows-0.1.23` | `gpui-fast-linux-0.1.23` |
| :--- | :--- | :--- | :--- |
| `App::set_menus` (`gpui-fast/src/app.rs#L3180`) | **Implemented** (`NSApplication setMainMenu:`, `platform.rs#L1140-L1151`) | **In-memory only** — stores `menus`, creates **no** Win32 `HMENU` (`platform.rs#L992-L994`) | **In-memory only** — stores `common.menus`, **no** DBusMenu/GTK menu (`platform.rs#L1038-L1042`) |
| `App::get_menus` (`app.rs#L3186`) | Implemented (`platform.rs#L1153-L1155`) | Implemented (`platform.rs#L996-L998`) | Implemented (`platform.rs#L1044-L1046`) |
| `App::set_dock_menu` (`app.rs#L3191`) | **Implemented** (`state.dock_menu`, `platform.rs#L1157-L1165`) | **Implemented as Jump List** (`update_jump_list`, `platform.rs#L329-L350`, `#L1000-L1002`) | **No-op** (`// todo(linux)`, `platform.rs#L1048-L1050`) |
| `App::on_reopen` (`app.rs#L377`) | Implemented (`platform.rs#L1009-L1011`) | Stored callback (`platform.rs#L900-L902`) | Stored callback (`platform.rs#L965-L969`) |
| `App::activate` (`app.rs#L1838`) | **Implemented** (`activateIgnoringOtherApps`, `platform.rs#L632-L635`) | **No-op** (`platform.rs#L755`) | **No-op** (logs info, `platform.rs#L748-L750`) |
| `App::hide` / `hide_other_apps` / `unhide_other_apps` (`app.rs#L1843-L1853`) | **Implemented** (`NSApplication`, `platform.rs#L679-L689`) | `hide`: **No-op** (`#L757`); others: **`unimplemented!()`** (`#L760-L767`) | **No-op** (logs info, `platform.rs#L752-L762`) |
| `Window::activate` | Implemented | Implemented (`SW_RESTORE` + `SetForegroundWindow`, `window.rs#L891-L907`) | X11 `ClientMessageEvent` (`x11/window.rs#L1579`); Wayland `xdg_activation` (`wayland/window.rs#L1930`) |
| `WindowOptions::icon` (`platform.rs#L2845`) | Unused (`icon` field ignored) | Unused | X11 `_NET_WM_ICON` (`x11/window.rs#L817-L821`); **unused on Wayland** |
| `raw_window_handle::HasWindowHandle` for `Window` (`window.rs#L8834`) | **Implemented** (`MacWindow`, `window.rs#L2709`) | **Implemented** (`Win32WindowHandle` / `HWND`, `window.rs#L658-L666`) | **Implemented** (X11 `L352`, Wayland `L1749`, headless `L31`) |
| System tray / Dock badge / Taskbar overlay | **Absent** | **Absent** | **Absent** |

**`gpui-fast-0.1.23/src/platform/app_menu.rs` types**:
- `Menu`, `MenuItem` (`Separator`, `Submenu`, `SystemMenu(OsMenu)`, `Action { name, action, os_action, checked, disabled }` at `#L76-L104`), `OwnedMenu` (`#L238`), and `OsAction` (`Cut`, `Copy`, `Paste`, `SelectAll`, `Undo`, `Redo` at `#L311-L329`).

**`gpui-component-1.0.0` ready-made menu components**:
- **`menu::AppMenuBar`** (`gpui-component-1.0.0/src/menu/app_menu_bar.rs#L28-L120`): documented explicitly as *"The application menu bar, for Windows and Linux."* Reads `GlobalState::global(cx).app_menus()` (`#L53-L57`), renders horizontal dropdown menus with Left/Right/Escape keyboard navigation (`#L19-L25`).
- **`native_menu::NativeMenu`** (`gpui-component-1.0.0/src/native_menu/mod.rs#L1-L74`): OS-native popup menu (`macos.rs`, `windows.rs`) with GPUI-drawn `FallbackMenuOverlay` (`fallback.rs`) on Linux. Converts directly from `gpui::Menu` / `gpui::MenuItem`.

---

## 9. Native Rust Crate & OS Integration Analysis

### 9.1 System Tray & Tray Context Menu

| Approach | Linux Backend & Event-Loop Fit | macOS Constraint | Windows Constraint | Assessment |
| :--- | :--- | :--- | :--- | :--- |
| **`tray-icon` (`0.29`) + `muda` (`0.22`)** | Default `libappindicator` backend requires **GTK3 + a GTK main loop**, which GPUI **does not run** (`gpui-fast-linux` uses pure `wayland-client`/`calloop`/`x11rb`). Enabling the **`ksni` feature** switches `tray-icon` to StatusNotifierItem over D-Bus on its own worker thread (no GTK required). | `NSStatusItem` **must be created and mutated on the main thread** while the AppKit event loop is already running (returns `Error::NotMainThread` otherwise). | Uses Win32 `Shell_NotifyIconW`; requires an active Win32 message loop on the owning thread. | Clean single cross-platform facade when compiled with `default-features = false, features = ["ksni"]` on Linux (note `tray-icon` prefers `ksni` if both features are enabled). |
| **Direct `ksni` (`0.4`) on Linux** | Pure-Rust StatusNotifierItem + DBusMenu built on **`zbus`** (already in `Cargo.lock`). Runs on its own thread; works on Wayland & X11 hosts that implement `StatusNotifierWatcher` (KDE Plasma, GNOME with AppIndicator extension, Swaybar/Waybar). | — | — | Viable alternative if finer control over `ksni` icon pixmaps, `ToolTip`, `Activate` (left-click), or `zbus` version alignment is needed. |

> [!CAUTION]
> **Critical GPUI event-loop caveats for tray integration**:
> - **macOS**: Initialize the tray only *after* `Application::new().run(...)` starts (never before the run loop) and always mutate icon/menu on the main GPUI thread. Note also that `App::hide()` works on macOS, whereas on Windows/Linux there is no `Window::hide()` method in `gpui-fast`'s cross-platform trait (`gpui-fast-windows` calls `SW_HIDE` internally only in `window.rs#L686` — hiding/showing on Windows/Linux must be bridged via `HWND` `ShowWindowAsync` or X11/Wayland support).
> - **Linux**: Never link GTK3 just for `libappindicator` inside a pure-Wayland/X11 GPUI binary. Use `ksni` (D-Bus StatusNotifierItem) and treat missing `StatusNotifierWatcher` gracefully (`tray_active = false`), falling back to `CloseLifecycleState`'s **Close Application** dialog instead of stranding the window hidden.
> - **Cross-thread wakeups**: Tray click and menu events arriving from `ksni`'s D-Bus thread or `muda`/`tray-icon` event receivers must forward into GPUI via the existing `wake_channel` / executor channel so state mutations happen on the main UI thread.

### 9.2 OS Badges (Dock, Taskbar Overlay, Linux Launcher)

| OS | Crate & API | Integration Details & Caveats |
| :--- | :--- | :--- |
| **macOS** | `objc2-app-kit` (already in `Cargo.lock`: `0.2.2` / `0.3.2`) + `objc2-foundation` | Call `NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(Some(&NSString::from_str(label)))` (or `None` to clear) on the **main thread**. Supports `"123"`, `"•"`, `"!"`, or `None`. |
| **Windows** | `windows` (already in `Cargo.lock`: `0.61.3` / `0.62.2`) — `ITaskbarList3::SetOverlayIcon` | Extract `HWND` from `Window::window_handle()` (`raw-window-handle`, verified at `gpui-fast-windows/src/window.rs#L658-L666`). Instantiate `TaskbarList` COM object on STA thread (after `CoInitializeEx`), rasterize a `16×16` / `32×32` RGBA circle badge into an `HICON` (no Chromium canvas needed — render directly via CPU rasterizer or SVG + `SvgRenderer`), pass `Some(hicon)` + description string (or `HICON(0)` to clear), and `DestroyIcon` after replacing. |
| **Linux** | `zbus` (already in `Cargo.lock`: `5.19.0` / `6.6.0`) — `com.canonical.Unity.LauncherEntry` | Broadcast D-Bus signal `Update` on session bus interface `com.canonical.Unity.LauncherEntry` with args `("application://com.chotamatter.desktop.desktop", {"count": i64, "count-visible": bool, "urgent": bool})`. Requires a matching `.desktop` file ID (`src/single_instance.rs#L15`). Supported natively by **KDE Plasma** Task Manager and on **GNOME** via **Dash to Dock** / **Dash to Panel**; **vanilla GNOME Shell ignores it**. |

### 9.3 Application Menu Bar

- **macOS (`darwin`)**: Use GPUI's native `cx.set_menus(menus)` (`gpui-fast-macos/src/platform.rs#L1140`) directly — it installs a genuine `NSMenu` main menu bar, routes `OsAction::{Undo, Redo, Cut, Copy, Paste, SelectAll}`, and handles standard macOS app-menu roles.
- **Windows & Linux**: Because `gpui-fast`'s `set_menus` is **in-memory only** on both platforms (`gpui-fast-windows/src/platform.rs#L992`, `gpui-fast-linux/src/linux/platform.rs#L1038`), use one of two native GPUI patterns (both matching `mattermost/desktop`'s hidden-menu-bar design):
  1. **Three-dot popup menu** in ChotaMatter's custom `TitleBar` (matching `mattermost/desktop` `baseWindow.ts#L71` + `intercom.ts#L136-L158`), opened via `gpui-component`'s `NativeMenu` (OS-native on Windows, `FallbackMenuOverlay` on Linux) or `PopupMenu`, plus `Alt` key focus.
  2. **In-window `gpui-component` `AppMenuBar`** (`app_menu_bar.rs#L28`) optionally revealed on `Alt` (matching `popoutManager.ts#L144-L146` when `use_native_title_bar` is enabled on Linux).

---

## 10. Capability-by-Capability Native Parity Mapping

| Section 3.4 Capability / Sub-behavior | Upstream Source (`79e97729`) | ChotaMatter Baseline | Target Native Implementation | Status / Classification |
| :--- | :--- | :--- | :--- | :--- |
| **System tray icon** (`normal`, `unread`, `mention`, expired tooltip) | `src/app/system/tray/tray.ts#L18-L171` | `CloseLifecycleState::new(false)` (`src/main.rs#L705`) | `tray-icon` (Linux `ksni` backend) or direct `ksni` + `tray-icon` on Win/macOS; feed from `ShellBadgeSnapshot` | **Native-applicable** (Pending) |
| **Tray icon theme** (`use_system` / `light` / `dark`) & `showTrayIcon` | `tray.ts#L48-L102`, `defaultPreferences.ts#L35-L36`, `utils.ts#L59-L61` | Missing from `DesktopSettings` (`src/desktop.rs#L382-L402`) | Add `show_tray_icon`, `tray_icon_theme` to `DesktopSettings`; resolve OS dark mode cleanly (fix upstream Linux `use_system` & Windows `SystemUsesLightTheme` quirks) | **Native-applicable** (Pending) |
| **Tray click / right-click / restore** & `hideOnStart` / `minimizeToTray` wiring | `tray.ts#L42-L45`, `#L131-L155` | `should_hide_on_start` & dialogs ready (`src/close_lifecycle.rs`) | macOS click → menu; Win/Linux click → restore/focus `MainWindow` (requires hide/show bridge on Win/Linux); set `tray_active` dynamically from tray init result | **Native-applicable** (Pending; lifecycle scaffold Partial) |
| **Tray context menu** (up to 9 servers, 50-char truncation, Settings/Preferences, Quit) | `src/app/menus/tray.ts#L16-L55` | Not present | Rebuild menu via `muda` / `ksni` on server list / rename / reorder / locale changes; guard Settings (and ideally server switch) when `CloseDialogState` is open | **Native-applicable** (Pending) |
| **macOS Dock badge** (count, `•`, `!`, `showUnreadBadge`) | `src/app/system/badge.ts#L101-L111` | `ShellBadgeSnapshot` ready (`src/servers/runtime.rs#L1780`) | `objc2-app-kit` `NSApplication.dockTile.setBadgeLabel` on main thread; add `show_unread_badge` to `DesktopSettings` | **Native-applicable** (Pending) |
| **Windows taskbar overlay icon** (`99+` cap, `•`, `!`, description) | `src/app/system/badge.ts#L31-L99` | `format_mention_badge` (`"99+"`) ready | `windows` `ITaskbarList3::SetOverlayIcon` via `Window::window_handle()` `HWND`; DPI-aware CPU/SVG-rendered `HICON` | **Native-applicable** (Pending) |
| **Linux launcher badge** (count + expired `+1`) | `src/app/system/badge.ts#L113-L116` | `APP_ID = "com.chotamatter.desktop"` (`src/single_instance.rs#L15`) | `zbus` broadcast `com.canonical.Unity.LauncherEntry.Update` with `application://com.chotamatter.desktop.desktop` | **Native-applicable** (Pending; DE-dependent) |
| **Taskbar flash / Dock bounce** (`flashWindow`, `bounceIcon`) | `src/main/notifications/index.ts#L345-L354` | Not present | Out of scope for Section 3.4 — tracked under **Section 3.7** | **Section 3.7 boundary** |
| **App menu: macOS App Menu + `File` + `Edit` + `Window` + `Help` core** | `src/app/menus/appMenu/{file,edit,window,help}.ts` | Accelerators already in `src/shortcuts.rs`; `ClearServerData`/`ClearAllData` in `src/servers/ui.rs` | macOS: `App::set_menus`; Win/Linux: `TitleBar` menu button (`NativeMenu` / `PopupMenu`) + optional Alt-toggled `AppMenuBar`; wire to existing `shortcuts.rs` & runtime actions | **Native-applicable** (Pending) |
| **App menu: `History` (`Back`/`Forward`), `Paste and Match Style`, `Clear Cache and Reload`, `Developer Tools`** | `history.ts`, `edit.ts#L33`, `view.ts#L20-L104`, `#L122` | — | No embedded WebView/Chromium | **N/A** (Electron/WebView-only) |
| **App menu: `Downloads`, `Check for Updates`, `Show Logs`, `Run Diagnostics`, `Toggle Dark Mode`** | `view.ts#L165`, `#L202`, `help.ts#L22`, `#L59`, `#L67` | — | Enable once Sections 3.9, 3.13, 3.14, 3.16 land | **Deferred** (cross-section deps) |
| **Popout `Alt` menu (`useNativeTitleBar`)** | `src/app/popoutMenu.ts#L93-L102`, `popoutManager.ts#L144-L146` | Popouts already have `TitleBar` (`src/popout.rs#L1426`) | Expose `Copy Link`, `Move to Main Window`, `Close Window` in popout menu bar / `TitleBar` menu | **Native-applicable** (Pending) |
