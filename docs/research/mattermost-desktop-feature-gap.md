# Mattermost Desktop (`mattermost/desktop`) Feature Gap & Parity Matrix

**Pinned Upstream Revision**
- **`mattermost/desktop`** (default branch `master`): `79e97729ec0c59a02f538cd9648cede76db84e5a`

**Local Repository Baseline**
- **Repository**: `RushabhJoshi/ChotaMatter` (`/home/indianic/Projects/matter_most`)
- **Cargo manifest**: `Cargo.toml#L1-L47` (`auto-launch`, `clap`, `gpui-kit`, `image`, `interprocess`, `jiff`, `keyring`, `notify-rust`, `regex`, `rodio`, `serde`, `serde_json`, `tray-icon`, `tungstenite`, `ureq`, plus platform-gated `zbus` on Linux, `objc2`/`objc2-app-kit`/`objc2-foundation` on macOS, and `raw-window-handle`/`windows`/`windows-registry` on Windows)
- **Issue tracker**: `gh issue list --repo RushabhJoshi/ChotaMatter --state all --limit 100` shows Issues `#1`–`#36` (all `CLOSED`) covering webapp-layer features (User Settings, RHS Recent Mentions / Saved Messages, WebSocket sync, Account Menu, Custom Status, Profile & Security), Issues `#37`–`#43` (all `CLOSED`) covering `mattermost/desktop` Section 3.1 (Multi-Server & Workspace Management), Issues `#44`–`#51` (all `CLOSED`, merged in `251bc29`) covering Section 3.2 (Tabs, Views, Popout Windows & Navigation), Issues `#52`–`#61` (all `CLOSED`, merged in `11180c6`) covering Section 3.3 (Window Management & App Lifecycle), minimal Desktop Settings, and content zoom, and Issues `#62`–`#69` (all `CLOSED`, merged in `1e0096e`) covering Section 3.4 (System Tray, Dock, App Badges & Application Menu Bar) and live tray-gated lifecycle wiring.

---

## 1. Architectural Boundary (`mattermost/desktop` vs `mattermost/mattermost` vs ChotaMatter)

> [!IMPORTANT]
> Official **Mattermost Desktop** (`mattermost/desktop`) is an **Electron desktop-shell wrapper** around web views (`WebContentsView` / `BrowserWindow`). All in-app messaging UI (channels, timelines, threads, user settings, search, profile, etc.) comes from **`mattermost/mattermost`** (the web application) rendered inside those Electron views.
>
> **ChotaMatter** is a **native Rust + GPUI Kit desktop client** that implements **both** layers natively without an embedded Chromium/Electron runtime. Consequently:
> 1. The **primary scorecard and parity matrix** in Sections 2–3 strictly measure **`mattermost/desktop` shell features** so progress is not conflated with webapp-layer parity.
> 2. Electron/WebView-only internals (e.g., `WebContentsView` lifecycle, Chromium DevTools, Electron preload IPC bridges) are classified as **N/A (Electron/WebView-specific)** and excluded from the applicable-feature denominator.
> 3. Major user-visible **webapp-layer (`mattermost/mattermost`)** gaps still pending in `src/*.rs` are summarized separately in **Section 4**.

---

## 2. Primary Scorecard (`mattermost/desktop` Shell Parity)

### Overall Totals

| Metric | Implemented | Partial | Pending | N/A | Total |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **All catalogued `mattermost/desktop` features** | **29** (41.4%) | **6** (8.6%) | **28** (40.0%) | **7** (10.0%) | **70** |
| **Applicable features (excluding N/A)** | **29** (46.0%) | **6** (9.5%) | **28** (44.4%) | — | **63** |

- **Strict Implemented Parity (excluding N/A)**: **29 / 63 (46.0%)**
- **Implemented + Partial Coverage (excluding N/A)**: **35 / 63 (55.6%)**
- **Pending Applicable Features**: **28 / 63 (44.4%)**

### Breakdown by Domain / Subsystem

| # | Domain / Subsystem | Implemented | Partial | Pending | N/A | Applicable Total |
| :-: | :--- | :---: | :---: | :---: | :---: | :---: |
| 1 | Multi-Server & Workspace Management | 5 | 0 | 0 | 0 | 5 |
| 2 | Tabs, Views, Popout Windows & Navigation | 4 | 1 | 0 | 2 | 5 |
| 3 | Window Management & App Lifecycle | 9 | 0 | 0 | 0 | 9 |
| 4 | System Tray, Dock, Badges & Menu Bar | 4 | 0 | 0 | 0 | 4 |
| 5 | Native Desktop Settings & Local Config | 1 | 2 | 0 | 0 | 3 |
| 6 | Enterprise / MDM / Pre-configured Deployments | 0 | 0 | 3 | 1 | 3 |
| 7 | Notifications, Mentions, DND & Sounds | 3 | 1 | 2 | 0 | 6 |
| 8 | Authentication, Certificates, Proxy, SSO & Permissions | 1 | 0 | 5 | 2 | 6 |
| 9 | Downloads Manager | 0 | 0 | 3 | 0 | 3 |
| 10 | Calls Widget & Media/Screen-Share | 0 | 0 | 3 | 0 | 3 |
| 11 | Spellchecker & Context Menus | 0 | 0 | 2 | 0 | 2 |
| 12 | Deep Linking & External URLs | 1 | 1 | 1 | 0 | 3 |
| 13 | Auto-Updater & Release Channels | 0 | 0 | 2 | 0 | 2 |
| 14 | Diagnostics, Logging, Sentry, Metrics & Session Attributes | 0 | 0 | 6 | 0 | 6 |
| 15 | Developer Tools & Keyboard Shortcuts | 1 | 0 | 0 | 1 | 1 |
| 16 | Accessibility, Localization & Theming | 0 | 1 | 1 | 1 | 2 |

---

## 3. Exhaustive Feature-by-Feature Parity Matrix

### 3.1 Multi-Server & Workspace Management

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Multi-server configuration, add/edit/remove, ordering & last-active server | `src/common/servers/serverManager.ts`, `src/common/servers/MattermostServer.ts`, `src/app/serverHub.ts#L45-L66` | **Implemented** | Deep Sans-I/O `ServerRuntime` (`src/servers/runtime.rs`, `ADR-0002`), `config.json` persistence (`src/servers/config.rs`), add/edit/remove, drag-and-drop `move_server`, and `last_active_server` tracking (`#37`–`#43`). |
| Welcome Screen & Server Hub URL validation onboarding | `src/app/serverHub.ts#L45-L66`, `src/renderer/components/WelcomeScreen/WelcomeScreen.tsx`, `src/renderer/components/NewServerModal/NewServerModal.tsx` | **Implemented** | Direct *"Add a Server"* 0-server onboarding, Add/Edit/Remove Server modals (`src/servers/ui.rs`), and full `validate_server_url_against_entries` pipeline (`src/servers/validation.rs`, `UreqServerProbe` in `src/mattermost.rs`) with scheme defaulting, duplicate check, HTTPS→HTTP fallback, path backtracking, `SiteName` auto-fill, `SiteURL` reconciliation, and `401`/`403`/client-cert errors (4-slide marketing carousel intentionally omitted per `#37`). |
| Server switcher dropdown & shortcuts (`Ctrl+Shift+S`, `Ctrl+Shift+1..9` / `Cmd+Ctrl+1..9`) | `src/app/mainWindow/serverDropdownView.ts`, `src/app/menus/appMenu/window.ts#L31-L58` | **Implemented** | Left `TitleBar` **Server Switcher** button & dropdown (`src/servers/ui.rs`, `src/main.rs`) with active + aggregate other-server unread/mention & `Session Expired` badges via background `fetch_teams_unread` (`src/mattermost.rs`), vertical drag-and-drop reordering, dropdown keyboard navigation, and `parse_global_server_shortcut` (`src/servers/ui.rs`, `src/main.rs`). |
| Server remote info & version compatibility check (`IncompatibleErrorView`) | `src/main/server/serverInfo.ts`, `src/renderer/components/IncompatibleErrorView.tsx` | **Implemented** | `ServerClientConfig::to_remote_info` (`src/mattermost.rs`), `UreqServerProbe` (`src/mattermost.rs`), `is_server_version_compatible` (`>= 9.4.0`, `src/servers/validation.rs`), Add/Edit `< 9.4.0` warnings, single-hop `on_remote_info` `SiteURL` reconciliation (`src/servers/runtime.rs`), and `render_incompatible_error_view` (`src/servers/ui.rs`). |
| Per-server session isolation & clear-data/logout | `src/app/menus/appMenu/view.ts#L12`, `src/main/app/utils.ts` (`clearDataForServer`) | **Implemented** | Per-server OS keyring accounts `server:<id>` behind `CredentialStore` (`src/servers/credentials.rs`) with legacy `"default_session"` migration, per-server `sign_out` / `LogoutRemote`, `ClearServerData`, `ClearAllData` (preserving `config.json`), confirmation dialogs (`src/servers/ui.rs`), and continuous zero-reconnect per-server WebSockets/runtime/navigation state (`ADR-0002`, `ADR-0004`). |

### 3.2 Tabs, Views, Popout Windows & Navigation

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Multi-tab workspace per server (`TabManager`, `TabBar`, `Ctrl+Tab`, `CmdOrCtrl+1..9`) | `src/app/tabs/tabManager.ts#L53-L90`, `src/app/menus/appMenu/window.ts#L48-L77` | **Implemented** | Inline `TabBar` (`src/servers/ui.rs`), per-server `ViewTab` model (`src/servers/tabs.rs`, `src/servers/runtime.rs`), drag-and-drop reordering, tab context menu, sidebar *Open in New Tab*, and `Ctrl+Tab`/`Ctrl+Shift+Tab`/`CmdOrCtrl+1..9`/`CmdOrCtrl+T`/`CmdOrCtrl+W` shortcuts (`src/shortcuts.rs`) (`#44`, `#45`, `#48`). |
| View types (`TAB`, `WINDOW`, `CALLS_WIDGET`) & configurable `viewLimit` | `src/common/views/MattermostView.ts`, `src/common/views/viewManager.ts`, `src/common/config/defaultPreferences.ts#L57` | **Partial** | `TAB` and `WINDOW` (popout) views plus global `view_limit` persistence (`src/servers/config.rs`, `src/servers/runtime.rs`, `src/desktop_settings.rs`) are implemented (`#45`, `#50`, `#51`, `#61`); `CALLS_WIDGET` view type remains pending (Section 3.10). |
| Popout windows (`PopoutManager`, RHS popout window, parent↔popout messaging) | `src/app/windows/popoutManager.ts#L56-L148` | **Implemented** | Native GPUI popout windows for Channels/DMs, Threads, and Right-Hand Sidebar views (`src/popout.rs`, `src/servers/popouts.rs`), `CmdOrCtrl+N`, bidirectional Tab↔Window reparenting, and shared visible-server live caches (`ADR-0004`) (`#49`, `#50`, `#51`). |
| In-app browser history navigation (`Back` / `Forward`) | `src/app/menus/appMenu/history.ts#L8-L26`, `src/app/navigationManager.ts` | **N/A** | Electron WebView browser-history stack; native GPUI client manages channel/thread navigation directly. |
| Hover URL preview overlay (`UrlView`) | `src/app/views/urlView.ts`, `src/renderer/components/UrlView/UrlView.tsx` | **Implemented** | Bottom-left hover URL preview overlay (`URL_PREVIEW_HEIGHT`, `URL_PREVIEW_TIMEOUT`) and in-message Markdown link classification & routing (`src/links.rs`, `src/chat.rs`, `src/main.rs`) (`#47`). |
| Loading screen & connection error retry view | `src/app/views/loadingScreen.ts`, `src/renderer/components/ConnectionErrorView.tsx` | **Implemented** | Viewport-scoped Loading Screen and `ConnectionErrorView` with automatic backoff retry, manual retry, and server ping recovery (`src/servers/runtime.rs`, `src/servers/ui.rs`, `src/main.rs`) (`#46`). |
| Embedded `WebContentsView` lifecycle, reload & clear-cache | `src/app/views/MattermostWebContentsView.ts`, `src/app/views/webContentsManager.ts` | **N/A** | Electron `WebContentsView`-specific wrapper. |

### 3.3 Window Management & App Lifecycle

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Single-instance lock & second-instance window activation | `src/main/app/app.ts#L29-L40` (`handleAppSecondInstance`) | **Implemented** | Per-Data-Directory `File::try_lock()` single-instance lock + OS-native local IPC (`interprocess`, `src/single_instance.rs`), second-instance window activation & deep-link payload forwarding, and Wayland `app_id` (`#56`). |
| Window bounds, position & maximized state persistence | `src/app/mainWindow/mainWindow.ts#L80-L108` (`savedWindowState`, `boundsInfoPath`) | **Implemented** | `bounds-info.json` persistence (`src/window_bounds.rs`) with debounced writes, synchronous quit flush, multi-monitor validation, and preservation of last windowed bounds across maximize/fullscreen (`#55`). |
| Custom vs native title bar toggle (`useNativeTitleBar` on Linux) | `src/common/config/defaultPreferences.ts#L59`, `src/renderer/components/SettingsModal/definition.tsx#L221-L246` | **Implemented** | Linux `use_native_title_bar` decoration policy (`WindowDecorations::Server` vs `Client`, `src/desktop.rs`, `src/main.rs`, `src/popout.rs`), OS-aware `TitleBar` controls (`src/icons.rs`), and Desktop Settings toggle (`src/desktop_settings.rs`) (`#57`, `#61`). |
| Start in fullscreen (`startInFullscreen`, `-f`/`--fullscreen`) | `src/common/config/defaultPreferences.ts#L52`, `src/main/ParseArgs.ts#L45-L47` | **Implemented** | `start_in_fullscreen` config setting (`src/desktop.rs`), `-f`/`--fullscreen` CLI override, startup precedence & post-open fullscreen guard (`src/window_bounds.rs`), and `F11` / `Ctrl+Cmd+F` toggle (`src/shortcuts.rs`) (`#53`, `#55`). |
| Start app on login (`autostart`, `AutoLauncher`) | `src/main/AutoLauncher.ts`, `src/common/config/defaultPreferences.ts#L46` | **Implemented** | OS-native login autostart behind `AutoLaunchPort` using `auto-launch` (`src/autostart.rs`), dev-mode guard (`--disableDevMode`), rollback on config save failure, and Desktop Settings toggle (`src/desktop_settings.rs`) (`#54`, `#61`). |
| Launch app minimized (`hideOnStart`) | `src/common/config/defaultPreferences.ts#L47`, `src/app/mainWindow/mainWindow.ts#L101-L106` | **Implemented** | `hide_on_start` persisted in `config.json` (`src/desktop.rs`) with live `tray_active`-gated headless startup deferral (`HeadlessShellCoordinator`, `ADR-0007`, `src/shell_runtime.rs`, `src/close_lifecycle.rs`, `src/main.rs`, `#58`, `#65`, `#68`). |
| Minimize / close to tray (`minimizeToTray`, close confirmation modal) | `src/common/config/defaultPreferences.ts#L37`, `src/common/communication.ts#L179-L180` | **Implemented** | Close/quit lifecycle, **Close Application** confirmation modal with *"Don't ask again"* (`always_close`), and live hide-to-tray (`cx.hide()` on macOS, `HWND` `SW_HIDE`/`SW_SHOW` on Windows, **Main Window** destroy/recreate on Linux leaving open **Popout Windows** live-synced per `ADR-0004`/`ADR-0007`, `src/close_lifecycle.rs`, `src/shell_runtime.rs`, `src/main.rs`, `#58`, `#65`, `#68`). |
| CLI arguments (`--dataDir`, `--disableDevMode`, `--version`, `--fullscreen`, `--help`) | `src/main/ParseArgs.ts#L31-L55` | **Implemented** | `clap`-based CLI parser (`src/desktop.rs`, `#53`) supporting `-d`/`--dataDir` (`--data-dir`), `-p`/`--disableDevMode` (`--disable-dev-mode`), `-f`/`--fullscreen`, `-v`/`--version`, `-h`/`--help`, and optional `mattermost://` / `mattermost-dev://` positional deep-link URL. |
| Window zoom controls (`Actual Size`, `Zoom In`, `Zoom Out`) | `src/app/menus/appMenu/view.ts#L120+` | **Implemented** | Shared `rem`-based content zoom engine (`0.5×`–`2.0×`, `ADR-0006`, `src/zoom.rs`), persisted `zoom_factor`, full UI `rems` migration across workspace/popouts/modals, and `CmdOrCtrl+=`/`-`/`0` shortcuts (`src/shortcuts.rs`) (`#59`, `#60`). |

### 3.4 System Tray, Dock, Badges & Menu Bar

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| System tray icon, status states (`normal`/`unread`/`mention`) & icon theme (`use_system`/`light`/`dark`) | `src/app/system/tray/tray.ts#L18-L171`, `src/common/config/defaultPreferences.ts#L35-L36` | **Implemented** | `DesktopShellPort` + `DesktopShellCoordinator` + `OsDesktopShellAdapter` (`src/desktop_shell.rs`, `ADR-0008`), non-GTK Linux `ksni` backend via `tray-icon 0.29`, pure-Rust ChotaMatter emblem RGBA renderer (`src/tray_icons.rs`), `Mentions > Unread > SessionExpired` precedence & tooltips, live `show_tray_icon` & `tray_icon_theme` (`use_system`/`light`/`dark`) with OS/taskbar theme sync and `observe_window_appearance` updates (`#63`, `#68`, `#69`). |
| Tray context menu (server list, Settings/Preferences, Quit) | `src/app/menus/tray.ts#L16-L55` | **Implemented** | `muda` context menu (`build_tray_menu_spec` in `src/desktop_shell.rs`, `src/main.rs`) listing up to 9 ordered Servers (50-char `...` truncation with URL fallback), `Preferences…`/`Settings…`, and `Quit`, OS-native left/right click behavior, and close-confirmation guards on both Settings and Server-switch clicks (`#68`). |
| Unread & mention taskbar/Dock/launcher badge (`showUnreadBadge`, `setupBadge`) | `src/app/system/badge.ts#L85-L143` | **Implemented** | `AppBadgePayload` projection and OS adapters behind `DesktopShellPort` (`src/desktop_shell.rs`, `src/tray_icons.rs`): macOS `objc2-app-kit` `dockTile.badgeLabel`, Windows `ITaskbarList3::SetOverlayIcon` (`99+` cap `#FF1744` RGBA overlay `HICON` + accessible descriptions), Linux `zbus` `com.canonical.Unity.LauncherEntry` (`mentions + expired_flag`), and live `show_unread_badge` toggle (`#67`, `#69`). |
| Native OS application menu bar (`File`, `Edit`, `View`, `History`, `Window`, `Help`) | `src/app/menus/index.ts`, `src/app/menus/appMenu/{file,edit,view,history,window,help}.ts` | **Implemented** | Pure-Rust **Application Menu** model (`src/app_menu.rs`, `ADR-0008`) covering native-applicable menus (macOS App Menu, `File`, `Edit`, `View`, `Window`, `Help`) with native `App::set_menus` (`NSMenu`) on macOS, left `TitleBar` three-dot popup + `Alt`-focus and Linux `use_native_title_bar` `Alt`-toggled `AppMenuBar` on Windows/Linux, and compact **Popout Window** menu (`src/main.rs`, `src/popout.rs`, `#64`, `#66`); Electron-only items (`History`, `Developer Tools`, `Paste and Match Style`, `Clear Cache and Reload`) are N/A and unbuilt cross-section entries (`Downloads`, `Updates`, `Logs`/`Diagnostics`, `Dark Mode`) remain tracked in Sections 3.9, 3.13, 3.14, 3.16. |

### 3.5 Native Desktop Settings & Local Config

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Local `config.json` persistence & schema migration (`Config`, `JsonFileManager`) | `src/common/config/index.ts`, `src/common/config/defaultPreferences.ts#L32-L61`, `src/common/config/migrationPreferences.ts` | **Partial** | `config.json` persists `version`, ordered `servers`, `last_active_server`, `view_limit`, and local `DesktopSettings` (`autostart`, `hide_on_start`, `minimize_to_tray`, `always_close`, `always_minimize`, `start_in_fullscreen`, `use_native_title_bar`, `zoom_factor`, `show_tray_icon`, `tray_icon_theme`, `show_unread_badge`, `src/desktop.rs`, `src/servers/config.rs`, `#53`, `#63`, `#67`) alongside legacy `"default_session"` migration; Electron V0–V3 migration chain and remaining preference categories remain pending. |
| Native Desktop Settings modal (`General`, `Notifications`, `Language`, `Servers`, `Advanced`) | `src/renderer/components/SettingsModal/index.tsx`, `src/renderer/components/SettingsModal/definition.tsx#L38-L577` | **Partial** | **Desktop Settings** modal accessible via the Server Switcher footer, tray menu, and `CmdOrCtrl+,` (`src/desktop_settings.rs`, `#61`, `#69`) exposing lifecycle, title-bar, zoom, view-limit, **System Tray & Startup** (dynamically gated on live `tray_active`), and **Badges** sections plus ChotaMatter emblem branding; remaining sections (notifications, language, spellchecker, downloads, diagnostics) remain pending. |
| Custom user data directory (`--dataDir`) | `src/main/app/initialize.ts#L140-L143`, `src/main/ParseArgs.ts#L33-L35` | **Implemented** | `-d`/`--dataDir` (`--data-dir`) isolates `config.json`, `bounds-info.json`, single-instance lock/IPC socket, and FNV-1a-scoped OS keyring credentials (`CredentialScope`, `ADR-0005`, `src/desktop.rs`, `src/servers/credentials.rs`, `#53`). |

### 3.6 Enterprise / MDM / Pre-configured Deployments

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Build-time configuration (`buildConfig.ts`: `defaultServers`, `enableServerManagement`, `managedResources`) | `src/common/config/buildConfig.ts#L25-L53` | **Pending** | Not present. |
| Windows Registry GPO (`SOFTWARE\Policies\Mattermost`) | `src/common/config/policyConfigLoader.ts#L14-L166` | **Pending** | Not present. |
| macOS Managed Preferences (`cf-prefs`) | `src/common/config/policyConfigLoader.ts#L4-L72`, `#L133-L135` | **Pending** | Not present. |
| Trusted embedded media origins (`trustedEmbeddedMediaOrigins`) | `src/common/config/policyConfigLoader.ts#L54-L115`, `src/common/config/buildConfig.ts#L50` | **N/A** | Electron `<webview>`/iframe cross-origin media permission sharing. |

### 3.7 Notifications, Mentions, DND & Sounds

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Native OS desktop notifications | `src/main/notifications/index.ts#L52-L150`, `src/main/notifications/Mention.ts` | **Implemented** | `notify_rust::Notification::new()` (`src/notifications.rs#L428-L448`). |
| Notification click-to-focus & jump to channel/thread | `src/main/notifications/index.ts#L102-L115` | **Implemented** | `notification.action("default", "Open")` + `NotificationClickTarget` (including `server_id` for cross-server click routing and server-prefixed notification titles when >1 server is configured) (`src/notifications.rs#L397-L446`). |
| OS Do Not Disturb (DND) suppression | `src/main/notifications/index.ts#L59-L63`, `dnd-linux.ts`, `dnd-windows.ts` | **Partial** | Linux GNOME `gsettings` DND check implemented (`src/notifications.rs#L302-L327`); non-Linux platforms return `false` (`src/notifications.rs#L324-L327`). |
| Notification sounds & playback throttle | `src/renderer/notificationSounds.ts`, `src/common/communication.ts#L52` | **Implemented** | 6 built-in Mattermost MP3 sounds with 3s `SoundThrottle` (`src/sound.rs#L11-L150`). |
| Taskbar flash (`flashWindow`) & macOS Dock bounce (`bounceIcon`, `bounceIconType`) | `src/common/config/defaultPreferences.ts#L38-L42`, `src/main/notifications/index.ts#L145` | **Pending** | Not present. |
| Windows per-channel notification deduplication (`mentionsPerChannel`) | `src/main/notifications/index.ts#L130-L138` | **Pending** | Not present. |

### 3.8 Authentication, Certificates, Proxy, SSO & Permissions

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| OS keyring / secure credential storage | `src/main/secureStorage.ts`, `src/common/constants/secureStorage.ts` | **Implemented** | Per-server OS keyring storage (`server:<id>`) behind `CredentialStore` via `keyring` crate (`src/servers/credentials.rs`). |
| Certificate error dialog & `CertificateStore` (trust/untrust/details) | `src/main/app/app.ts#L94-L150`, `src/main/security/certificateStore.ts` | **Pending** | Uses `ureq` with `rustls-tls-native-roots` (`Cargo.toml`); no custom cert store or interactive trust modal. |
| Client certificate selection (`select-client-certificate`) | `src/main/security/preAuthManager.ts#L37` | **Pending** | Not present. |
| HTTP Basic / Proxy authentication modal (`login` event) | `src/main/security/preAuthManager.ts#L38`, `src/renderer/modals/login/loginModal.tsx` | **Pending** | Not present. |
| Pre-auth secret header (`X-Mattermost-Preauth-Secret`) | `src/main/security/preAuthManager.ts#L44-L74` | **Pending** | Not present. |
| Permissions manager & prompts (`media`, `geolocation`, `notifications`, `openExternal`, `display-capture`) | `src/main/security/permissionsManager.ts#L42-L80` | **Pending** | Not present. |
| Local network access permission handling | `src/main/security/localNetworkAccess.ts` | **N/A** | Chromium/Electron Private Network Access WebView permission. |
| Nonce manager (`GET_NONCE`) | `src/main/nonceManager.ts` | **N/A** | Electron CSP / preload IPC nonce. |

### 3.9 Downloads Manager

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Download interception, save dialog & `downloadLocation` config | `src/main/downloadsManager.ts#L93-L160`, `src/common/config/defaultPreferences.ts#L51` | **Pending** | No file download manager or `downloadLocation` setting in `src/`. |
| Downloads dropdown UI, progress bar, thumbnails, open/show-in-folder/cancel/clear | `src/app/mainWindow/downloadsDropdownView.ts`, `src/app/mainWindow/downloadsDropdownMenuView.ts` | **Pending** | Not present. |
| Download completion desktop notification | `src/main/notifications/Download.ts` | **Pending** | Not present. |

### 3.10 Calls Widget & Media/Screen-Share

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Floating Calls widget window & popout | `src/app/callsWidgetWindow.ts#L85-L120` | **Pending** | Not present (`calls_*` keys in `src/settings.rs` are preserved server `notify_props` only). |
| Desktop screen-share source picker (`desktopCapturer`, `GET_DESKTOP_SOURCES`) | `src/app/callsWidgetWindow.ts#L112-L115` | **Pending** | Not present. |
| Calls media access status & OS privacy settings links | `src/main/security/permissionsManager.ts#L22-L25` | **Pending** | Not present. |

### 3.11 Spellchecker & Context Menus

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Spellchecker (`useSpellChecker`, `spellCheckerLocales`, multi-language) | `src/common/config/defaultPreferences.ts#L44-L48`, `src/renderer/components/SettingsModal/definition.tsx#L361-L396` | **Pending** | Not present in `src/composer.rs` or `src/main.rs`. |
| Native right-click context menu (cut/copy/paste, spellcheck, Copy Email, Save/Copy Image, Look Up) | `src/main/contextMenu.ts#L17-L87` | **Pending** | Only in-app post overlay menu exists (`src/chat.rs#L4195-L4260`); no native text/image/link context menu. |

### 3.12 Deep Linking & External URLs

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Custom protocol handler (`mattermost://` registration, `open-url`, second-instance routing) | `src/main/app/app.ts#L31-L78`, `src/main/app/initialize.ts#L41` | **Partial** | CLI parsing (`is_supported_deep_link_url` in `src/desktop.rs`) and second-instance IPC forwarding (`InstanceMessage::OpenDeepLink` in `src/single_instance.rs`, `#53`, `#56`) are implemented; OS protocol registration and `handle_deep_link` route dispatch (`src/main.rs`) remain pending. |
| External protocol confirmation dialog (`allowProtocolDialog.ts`) | `src/main/security/allowProtocolDialog.ts`, `src/common/config/buildConfig.ts#L44-L49` | **Pending** | Not present. |
| Safe external URL opening (`openExternalSafely` / OS browser launch) | `src/main/utils.ts`, `src/app/menus/appMenu/help.ts#L37` | **Implemented** | External and non-routable links validated via `is_safe_browser_url` (`http://`/`https://` only, `src/links.rs`) and launched in the OS browser via `cx.open_url(&url)` (`src/main.rs`, `#47`). |

### 3.13 Auto-Updater & Release Channels

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Automatic update check (`latest.txt` / channel manifests, `SKIP_VERSION`) | `src/main/updateNotifier.ts#L41-L150` | **Pending** | Not present. |
| Update notification, Downloads update item & store/manual release links | `src/main/notifications/Upgrade.ts`, `src/main/updateNotifier.ts#L47-L54` | **Pending** | Not present. |

### 3.14 Diagnostics, Logging, Sentry, Metrics & Session Attributes

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Structured file & console logging with `logLevel` & `Show Logs` | `src/common/log.ts`, `src/app/menus/appMenu/help.ts#L59-L65` | **Pending** | Not present. |
| 12-step Diagnostics runner (`DiagnosticsModule`) | `src/main/diagnostics/index.ts#L25-L150` | **Pending** | Not present. |
| Sentry crash/error reporting (`SentryHandler`, `enableSentry`) | `src/main/sentryHandler.ts`, `src/common/config/defaultPreferences.ts#L55` | **Pending** | Not present. |
| Performance monitor & anonymous usage metrics (`PerformanceMonitor`, `enableMetrics`) | `src/main/performanceMonitor.ts`, `src/common/config/defaultPreferences.ts#L54` | **Pending** | Not present. |
| Session attributes collector & header injection (`SessionAttributesManager`) | `src/main/sessionAttributes/sessionAttributesManager.ts`, `src/common/config/defaultPreferences.ts#L56` | **Pending** | Not present. |
| User activity monitor (OS idle-time polling, `USER_ACTIVITY_UPDATE`) | `src/main/UserActivityMonitor.ts` | **Pending** | Presence status is manual only (`src/account.rs`, `src/main.rs#L6612`). |

### 3.15 Developer Tools & Keyboard Shortcuts

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Electron DevTools & Developer Mode toggles (`browserOnly`, `disableNotificationStorage`, etc.) | `src/app/menus/appMenu/view.ts#L21-L108`, `src/main/developerMode.ts` | **N/A** | Electron/Chromium DevTools specific. |
| Desktop shell global/app-menu shortcuts (`Ctrl+Shift+S`, `Ctrl+Tab`, `CmdOrCtrl+1..9`, `CmdOrCtrl+Q`, `CmdOrCtrl+R`, `Alt+Left/Right`) | `src/app/menus/appMenu/{file,view,history,window}.ts` | **Implemented** | Consolidated pure dispatcher (`src/shortcuts.rs`) wired across main and popout windows (`src/main.rs`, `src/popout.rs`) covering app-wide (`CmdOrCtrl+Q`, zoom, `F11`/`Ctrl+Cmd+F`, `CmdOrCtrl+,`), server (`Ctrl+Shift+S`, `Ctrl+Shift+1..9` / `Cmd+Ctrl+1..9`), tab/popout (`Ctrl+Tab`, `Ctrl+Shift+Tab`, `CmdOrCtrl+1..9`, `CmdOrCtrl+T`, `CmdOrCtrl+W`, `CmdOrCtrl+N`, `CmdOrCtrl+R`), and in-app shortcuts (`CmdOrCtrl+K`, `CmdOrCtrl+F`, `CmdOrCtrl+Shift+M`, `Ctrl+Alt+T`, `Escape`, post shortcuts); `Alt+Left/Right` browser history is N/A (Section 3.2) and native OS app-menu actions are implemented in `src/app_menu.rs` (`#64`, `#66`). |

### 3.16 Accessibility, Localization & Theming

| Feature | `mattermost/desktop` Primary Source | ChotaMatter Status | Local Evidence / Notes |
| :--- | :--- | :--- | :--- |
| Desktop shell i18n (`I18nManager`, `appLanguage` selector, localized menus/modals) | `src/main/i18nManager.ts#L22-L80`, `src/renderer/components/SettingsModal/definition.tsx#L334-L360` | **Pending** | Hardcoded English UI strings across `src/*.rs`. |
| Desktop theme syncing (`ThemeManager`, `themeSyncing`, `darkMode` synced with server/OS) | `src/main/themeManager.ts#L24-L80`, `src/common/config/defaultPreferences.ts#L49-L58` | **Partial** | Uses GPUI Kit `cx.theme()` (`src/main.rs#L6342`); no server-theme-to-desktop-chrome syncing or local `darkMode` toggle. |
| Preload `externalAPI` / `internalAPI` bridge (`@mattermost/desktop-api`) | `src/app/preload/externalAPI.ts`, `src/app/preload/internalAPI.js` | **N/A** | Electron renderer preload IPC bridge; unnecessary in native Rust/GPUI. |

---

## 4. Secondary Summary: Pending Webapp-Layer Features (`mattermost/mattermost`)

Because ChotaMatter implements both the desktop shell and the Mattermost messaging UI natively, the following **webapp-layer** (`mattermost/mattermost`) features are **also pending** in `src/*.rs` (kept separate from the `mattermost/desktop` scorecard above).

**Already implemented in ChotaMatter's webapp layer** (verified in `src/*.rs`):
- Channel timeline, threads/CRT, message composer with Markdown formatting toolbar, `Ctrl/Cmd+Enter` send modes, emoji/GIF picker, message priority badges, drafts (`src/chat.rs`, `src/composer.rs`)
- File uploads (`pick_and_upload_files` in `src/main.rs#L3252`, `upload_file` in `src/mattermost.rs#L2466`), inline Markdown & attachment image previews (`src/http_bridge.rs`, `src/chat.rs`), and clickable Markdown links (`src/links.rs`)
- Post actions: Reply, Emoji Reactions, Forward, Save/Bookmark, Pin/Unpin (`toggle_pin_post` in `src/main.rs#L4410`), Mark Unread, Set Reminder, Copy Link/Text (`src/chat.rs#L4195-L4260`, `src/mattermost.rs#L2384-L2432`)
- Search, Recent Mentions (`Ctrl+Shift+M`), and Saved Messages in the Right-Hand Sidebar (`src/search.rs`)
- User Settings (Display, Sidebar, Advanced, Notifications), Account Menu, Presence Status, Timed DND, Custom Status, and Profile modal (Profile & Security tabs) (`src/settings.rs`, `src/account.rs`, `src/custom_status.rs`, `src/profile.rs`)
- Real-time WebSocket sync for posts, statuses, and preferences (`src/websocket.rs`)

**Major webapp-layer (`mattermost/mattermost`) features still pending in `src/*.rs`**:
1. **Post Editing & Deletion UI**: `apply_post_edited_to_cache` and `apply_post_deleted_to_cache` handle incoming WebSocket events (`src/chat.rs#L319-L343`), but there are no user-facing Edit/Delete post actions or `PATCH`/`DELETE /api/v4/posts/{id}` client methods.
2. **Channel & DM/GM Management**: Creating public/private channels, starting new DMs/GMs, editing channel header/purpose, viewing/managing channel members, joining/browsing channels, and leaving/archiving channels.
3. **Slash Commands & Composer Autocomplete**: `/` slash command execution and inline `@user`, `#channel`, `:emoji:` autocomplete popups in `src/composer.rs`.
4. **Full Markdown / GFM Rendering**: Rich block-level Markdown rendering (tables, syntax-highlighted code blocks, nested lists) in `src/chat.rs`.
5. **SSO / OAuth / SAML / MFA Login Flows**: `render_login` (`src/main.rs#L6209+`) only supports `login_id` + `password` authentication; no MFA token prompt or OAuth/SAML browser sign-in flow.
6. **Calls Plugin UI**: Joining/leaving audio/video calls, participant list, mute/unmute, and screen-share viewing.
7. **Per-Channel Notification Preferences UI**: `src/notifications.rs` evaluates channel `notify_props`, but there is no UI modal to edit per-channel mute or notification overrides.
8. **Custom Sidebar Categories Management**: `update_sidebar_category` exists (`src/mattermost.rs#L2299`), but there is no UI to create, rename, delete, or reorder custom sidebar categories.
