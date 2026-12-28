# Mattermost Window Management & App Lifecycle — Primary-Source Research

**Pinned Upstream Revision**
- **`mattermost/desktop`** (default branch `master`): `79e97729ec0c59a02f538cd9648cede76db84e5a`

**Local Repository Baseline**
- **Repository**: `RushabhJoshi/ChotaMatter` (`/home/indianic/Projects/matter_most`)
- **Installed UI Crates**: `gpui-kit 1.0.0`, `gpui-component 1.0.0`, `gpui-fast 0.1.23`, `gpui-fast-linux 0.1.23`, `gpui-fast-macos 0.1.23`, `gpui-fast-windows 0.1.23` (`Cargo.toml#L7`)
- **Feature Gap Source**: [mattermost-desktop-feature-gap.md](file:///home/indianic/Projects/matter_most/docs/research/mattermost-desktop-feature-gap.md#L76-L88) (Section 3.3)

---

## 1. Architectural Boundary (`mattermost/desktop` vs Native Rust / GPUI)

Official **Mattermost Desktop** (`mattermost/desktop`) manages process boot, Electron `app` lifecycle events, window state persistence, OS shell integration, CLI parsing, and Chromium zoom roles inside the **Electron main process**:

- **`mattermost/desktop`** owns:
  - Boot sequencing, CLI flag parsing (`--dataDir`, `--disableDevMode`, `--version`, `--fullscreen`, `--help`), single-instance lock, and `app` lifecycle hooks (`initialize.ts`, `app.ts`, `config.ts`, `intercom.ts`, `windows.ts`, `utils.ts`).
  - Main window creation, `bounds-info.json` persistence, display bounds validation, fullscreen startup precedence, `hideOnStart` gating, and close/minimize-to-tray interception (`MainWindow`, `BaseWindow`, `MessageModal`).
  - Secondary window creation and bounds derivation relative to `MainWindow` (`PopoutManager`, `BaseWindow`, `resizeScreen`).
  - Linux-only native title bar toggle (`useNativeTitleBar`), restart notices, and renderer spacer chrome (`BaseWindow`, `TopBar.tsx`, `popout.tsx`, `SettingsModal/definition.tsx`).
  - OS login-item registration (`AutoLauncher` wrapping `auto-launch 5.0.6`).
  - Application-menu zoom accelerators delegating to Electron built-in `resetZoom` / `zoomIn` / `zoomOut` roles (`view.ts`).

**Native Rust / GPUI Boundary (ChotaMatter)**:
- **Electron/Chromium-only mechanics (do not port literally)**:
  - `app.enableSandbox()`, `app.disableHardwareAcceleration()`, `protocol.registerSchemesAsPrivileged` / `mattermost-desktop://` asset loading, `session.defaultSession` header/NTLM/spellcheck hooks, `electron-devtools-installer`, `windowControlsOverlay.getTitlebarAreaRect()`, Electron `BrowserWindow.zoomLevel` / Chromium menu roles, and `webContents` `did-finish-load` / `before-input-event` timing workarounds.
  - `app.setAppUserModelId` / `process.chdir(path.dirname(process.execPath))` only apply when packaging Windows installers.
- **Native-applicable desktop behaviors**:
  - Deterministic CLI parsing (`--dataDir`, `--version`, `--fullscreen`, `--help`, positional deep-link URLs) running before config load and lock acquisition.
  - Single-instance lock + IPC forwarding (activation and deep links) to the primary instance.
  - Main window bounds, position, maximized, and fullscreen persistence (`bounds-info.json` or equivalent) with display-area validation; secondary popout bounds remain derived from the main window.
  - Optional Linux native title bar / server-side decorations toggle (`WindowDecorations::Server` vs `Client`) with restart semantics.
  - Startup modes: start in fullscreen (with CLI > config > saved precedence), launch minimized/hidden to tray, and OS login-item registration (`autostart`).
  - Close/minimize-to-tray lifecycle interception with confirmation modal (`alwaysMinimize`, `alwaysClose`) coordinated with the system tray (Section 3.4).
  - Window zoom controls (`Actual Size`, `Zoom In`, `Zoom Out`) mapped to a native UI scale factor (see Section 11 for the `px()` vs `rem_size()` constraint in ChotaMatter).

---

## 2. App Startup & Lifecycle Orchestration

### 2.1 Exact Boot Sequence (`initialize.ts`)

Entry execution begins at module load in `mattermost/desktop: src/main/app/index.ts#L6-L18`, which triggers singleton imports (`serverDropdownView`, `downloadsDropdownMenuView`, `downloadsDropdownView`) and calls `initialize()` (`mattermost/desktop: src/main/app/initialize.ts#L114-L138`):

1. **`CriticalErrorHandler.init()`** and `global.willAppQuit = false` (`initialize.ts#L115-L116`).
2. **`initializeArgs()`** (`initialize.ts#L144-L152`):
   - Parses `process.argv.slice(1)` via `parseArgs(...)`.
   - Sets `global.isDev = isDev && !global.args.disableDevMode`.
   - If `global.args.dataDir` is set, calls `app.setPath('userData', path.resolve(global.args.dataDir))` and `updatePaths(true)` so `configPath`, `boundsInfoPath`, etc. (`src/main/constants.ts#L26-L44`) resolve under the custom directory **before** config load and single-instance locking.
3. **`await initializeConfig()`** (`initialize.ts#L154-L187`):
   - Resolves once `Config` emits its first `'update'`.
   - Registers ongoing `'update'` (`handleConfigUpdate`), `'darkModeChange'` (`handleDarkModeChange`), and `'error'` listeners.
   - Calls `app.disableHardwareAcceleration()` if `Config.enableHardwareAcceleration === false || __DISABLE_GPU__` (must occur before `ready`).
   - Initializes `sentryHandler.init()`.
   - Calls `Config.init(configPath, app.name)` and wires `UPDATE_PATHS` to `Config.setConfigPath(configPath)` + `Config.reload()`.
4. **`initializeAppEventListeners()`** (`initialize.ts#L189-L198`): registers Electron `app` hooks (see §2.2).
5. **`initializeBeforeAppReady()`** (`initialize.ts#L200-L246`):
   - Exits early if `!Config.data`.
   - Enables sandbox outside tests (`app.enableSandbox()`).
   - In non-dev mode, `process.chdir(path.dirname(process.execPath))`.
   - Calls `Tray.refreshImages(Config.trayIconTheme)`.
   - Acquires single-instance lock (see §3). If not acquired, calls `app.exit()` and sets `global.willAppQuit = true`.
   - Initializes `AllowProtocolDialog.init()`, registers `mattermost-dev://` (dev) or `mattermost://` (prod) default protocol client, subscribes `nativeTheme.on('updated', handleUpdateTheme)` on macOS/Windows, and registers privileged scheme `mattermost-desktop`.
6. **`await Promise.all([app.whenReady()])`** (`initialize.ts#L125-L127`). Returns early if `global.willAppQuit` (`initialize.ts#L130-L132`).
7. **`initializeInterCommunicationEventListeners()`** (`initialize.ts#L248-L281`): registers `ipcMain` handlers including `QUIT`, `GET_CONFIGURATION`, `GET_LOCAL_CONFIGURATION`, `UPDATE_CONFIGURATION`, `GET_DARK_MODE`, `DOUBLE_CLICK_ON_WINDOW`, `TOGGLE_SECURE_INPUT`, and `GET_FULL_SCREEN_STATUS`.
8. **`await initializeAfterAppReady()`** (`initialize.ts#L283-L520`):
   - Registers `mattermost-desktop://` protocol handler with path-traversal guard, initializes `secureStorage`, updates theme on macOS/Windows, and calls **`MainWindow.show()`** (`#L319`).
   - Initializes `ServerManager` (plus `PreAuthManager` secret loading and `updateServerInfos`), sets `app.setAppUserModelId('Mattermost.Desktop')`, configures `session.defaultSession` webRequest/spellcheck/download/permission handlers.
   - Schedules update checks (5 s timeout when `Config.canUpgrade && Config.autoCheckForUpdates`), runs `AutoLauncher.upgradeAutoLaunch()` when `!global.isDev` (`#L451-L453`).
   - Initializes `NavigationManager.init()` and handles cold-start deep links on non-macOS (`#L471-L479`).
   - Initiates `getDoNotDisturb()`, `UserActivityMonitor`, `Tray.init(Config.trayIconTheme)` (when `shouldShowTrayIcon()`), `setupBadge()`, `i18nManager`, `MenuManager.refreshMenu()`.
   - Clears app cache if `wasUpdated(AppVersionManager.lastAppVersion)`, updates `lastAppVersion`, calls `handleMainWindowIsShown()` (onboarding/welcome modal), and starts `PerformanceMonitor.init()`.

### 2.2 Electron `app` Lifecycle Hooks (`app.ts`)

| Event | Handler & Source | Exact Behavior |
| :--- | :--- | :--- |
| `second-instance` | `handleAppSecondInstance` (`mattermost/desktop: src/main/app/app.ts#L29-L40`) | Extracts deep link from `argv`; calls `openDeepLink(url)` if present, else `MainWindow.show()`. |
| `window-all-closed` | `handleAppWindowAllClosed` (`app.ts#L50-L58`) | Calls `app.quit()` on non-macOS (`process.platform !== 'darwin'`). macOS stays alive for Dock/menu bar reactivation. |
| `browser-window-created` | `handleAppBrowserWindowCreated` (`app.ts#L60-L69`) | Calls `resizeScreen(newWindow)` when `app.isReady()`, else on `once('restore')` (recenters/clamps every new `BrowserWindow` relative to `MainWindow`). |
| `activate` | `handleAppActivate` (`app.ts#L42-L48`) | Calls `MainWindow.show()` immediately if ready, else `app.once('ready', () => MainWindow.show())`. |
| `will-finish-launching` | `handleAppWillFinishLaunching` (`app.ts#L71-L86`) | Registers macOS `app.on('open-url', ...)`; calls `event.preventDefault()` and routes via `openDeepLink` (deferred until `ready` if needed). |
| `before-quit` | `handleAppBeforeQuit` (`app.ts#L88-L95`) | Flushes Sentry (`sentryHandler.flush()`), calls `Tray.destroy()` (only actually destroys on `win32`, `tray.ts#L105-L109`), sets `global.willAppQuit = true`. |
| `certificate-error` | `handleAppCertificateError` (`app.ts#L97-L197`) | Checks `CertificateStore` or prompts `MessageModal` trust dialog. |
| `child-process-gone` | `handleChildProcessGone` (`app.ts#L199-L201`) | Logs crash details. |
| `will-quit` | **Not registered** | Absent across `src/main/app/`. Cleanup happens in `before-quit` instead. |

- **Double-click title bar action** (`mattermost/desktop: src/main/app/windows.ts#L16-L44`): On macOS reads `AppleActionOnDoubleClick` (`Minimize` vs `Maximize`); on Windows/Linux always toggles `maximize()`/`unmaximize()`.

---

## 3. Single-Instance Lock & Second-Instance Activation

- **Lock acquisition** (`mattermost/desktop: src/main/app/initialize.ts#L218-L229`):
  - Skipped on Mac App Store builds (`!__IS_MAC_APP_STORE__`) and when `process.env.NODE_ENV === 'test'` unless `process.env.MM_E2E_USE_SINGLE_INSTANCE_LOCK === 'true'`.
  - Calls `app.requestSingleInstanceLock()`. On `false`, calls `app.exit()` immediately and sets `global.willAppQuit = true`.
- **`--dataDir` interaction**:
  - `initializeArgs()` overrides `app.setPath('userData', path.resolve(global.args.dataDir))` (`initialize.ts#L148-L151`) **before** `app.requestSingleInstanceLock()` runs (`initialize.ts#L224`). Because Electron scopes the single-instance lock to the `userData` directory, launches with different `--dataDir` values are isolated into separate instances.
- **Second-instance forwarding & activation** (`mattermost/desktop: src/main/app/app.ts#L29-L40`):
  - `handleAppSecondInstance(event, argv)` calls `getDeeplinkingURL(argv)` (`src/main/app/utils.ts#L48-L58`), which inspects **only `args[args.length - 1]`** and checks `url.startsWith(isDev ? 'mattermost-dev' : 'mattermost') && isValidURI(url)`.
  - If a deep link is found, calls `openDeepLink(deeplinkingURL)` (`utils.ts#L29-L40`), which shows `MainWindow` (or waits for `MAIN_WINDOW_CREATED`) and calls `NavigationManager.openLinkInPrimaryTab(deeplinkingURL)`.
  - Otherwise, if `MainWindow.get()` exists, calls `MainWindow.show()`.
- **Show/focus behavior & upstream quirk** (`mattermost/desktop: src/app/mainWindow/mainWindow.ts#L146-L166`):
  - On **Windows**: if `browserWindow.isVisible()`, calls `browserWindow.focus()` (workaround for Electron issue #25359 where `show()` unsnaps snapped windows); else calls `browserWindow.show()`.
  - On **macOS / Linux**: calls `browserWindow.show()`.
  - Note: Unlike `Tray.onClick` (`src/app/system/tray/tray.ts#L145-L153`), which explicitly checks `if (mainWindow.isMinimized()) { mainWindow.restore(); mainWindow.show(); } mainWindow.focus();`, `MainWindow.show()` itself does **not** explicitly call `restore()` or `focus()` when minimized on macOS/Linux.

---

## 4. Window Bounds, Position & Maximized / Fullscreen Persistence

### 4.1 Storage Path, Schema & Constants

- **File path**: `boundsInfoPath = path.join(userDataPath, 'bounds-info.json')` (`mattermost/desktop: src/main/constants.ts#L19`, `#L34`).
- **Type**: `SavedWindowState = Electron.Rectangle & { maximized: boolean; fullscreen: boolean }` (`mattermost/desktop: src/types/mainWindow.ts#L4-L7`).
- **Schema validation** (`mattermost/desktop: src/common/Validator.ts#L21-L24`, `#L47-L54`):
  - `x`: integer, default `0`
  - `y`: integer, default `0`
  - `width`: integer, min `400`, required, default `1000`
  - `height`: integer, min `240`, required, default `700`
  - `maximized`: boolean, default `false`
  - `fullscreen`: boolean, default `false`
  - Validation uses `stripUnknown: true` (`Validator.ts#L18-L20`).

> [!NOTE]
> **Constant mismatch in `mattermost/desktop`**: `src/common/utils/constants.ts#L22-L26` sets runtime window defaults to `DEFAULT_WINDOW_WIDTH = 1280`, `DEFAULT_WINDOW_HEIGHT = 800`, `MINIMUM_WINDOW_WIDTH = 600`, `MINIMUM_WINDOW_HEIGHT = 500` (used by `BaseWindow` at `baseWindow.ts#L45-L48` and `MainWindow` fallback at `mainWindow.ts#L214-L218`). Meanwhile `Validator.ts#L21-L24` validates `bounds-info.json` with `min 400×240` and Joi defaults `1000×700`, and a comment in `mainWindow.ts#L214` still mentions *"1024x768"*.

### 4.2 Load & Multi-Monitor Validation (`MainWindow.getSavedWindowState`)

In `mattermost/desktop: src/app/mainWindow/mainWindow.ts#L190-L220`:
1. Reads and JSON-parses `boundsInfoPath`, validating with `Validator.validateBoundsInfo`.
2. Finds the nearest monitor via `screen.getDisplayMatching(savedWindowState)`.
3. Checks `isInsideRectangle(matchingScreen.bounds, savedWindowState) || savedWindowState.maximized` (`src/main/app/utils.ts#L40-L59` checks all four edges fit inside `container`). If false, throws and falls back to `{width: 1280, height: 800}` (unpositioned).
4. **Windows non-primary DPI workaround** (Electron issue #10862): on `win32`, when `matchingScreen.id !== screen.getPrimaryDisplay().id`, divides `width` and `height` by `matchingScreen.scaleFactor` (`mainWindow.ts#L206-L211`).
5. On initial `did-finish-load` (when `Config.hideOnStart === false`), shows the window and calls `maximize()` if `this.savedWindowState?.maximized` (`mainWindow.ts#L98-L109`).

### 4.3 Save Triggers & Debouncing

- **No debouncing and no `resize`/`move` persistence listener.**
- `saveWindowState(boundsInfoPath, window)` (`mattermost/desktop: src/app/mainWindow/mainWindow.ts#L222-L239`) synchronously calls `fs.writeFileSync` with `{...window.getBounds(), maximized: window.isMaximized(), fullscreen: window.isFullScreen()}`.
- Called in **only two places**:
  1. `onBlur` (`mainWindow.ts#L273-L289`) — explicitly commented as a safeguard for OS shutdown/Ctrl+C where `close` may not fire.
  2. `onClose` when `global.willAppQuit` is true (`mainWindow.ts#L298-L299`).

### 4.4 Secondary / Popout Windows

- **No persistence**: `PopoutManager.createPopoutWindow` (`mattermost/desktop: src/app/windows/popoutManager.ts#L124-L148`) never reads or writes `bounds-info.json`.
- **Derived bounds**:
  - Standard popout: `x = mainX + 40`, `y = mainY + 40`, default size `1280×800`, min `600×500` (`baseWindow.ts#L45-L48`, `constants.ts#L16`, `#L22-L26`).
  - RHS popout (`view.props?.isRHS`): `x = mainX + mainWidth - 800`, `width = 800`, `height = mainHeight - 40` (`constants.ts#L24`, `popoutManager.ts#L131-L135`).
- Note that `handleAppBrowserWindowCreated` (`app.ts#L60-L69`) runs `resizeScreen(newWindow)` (`utils.ts#L139-L153`) on every created `BrowserWindow`, which checks `getNewWindowPosition` (centered over `MainWindow`) against `display.workArea` (`isWithinDisplay`: top-left and midpoint must lie inside work area) and either moves or calls `center()`.

---

## 5. Custom vs Native Title Bar Toggle (`useNativeTitleBar`)

- **Default & schema**: `useNativeTitleBar: false` (`mattermost/desktop: src/common/config/defaultPreferences.ts#L59`; `Validator.ts#L207`; getter fallback `?? false` in `src/common/config/index.ts#L256-L258`).
- **Platform scope**:
  - **Settings UI**: shown **only on Linux** (`condition: window.process.platform === 'linux'`, `mattermost/desktop: src/renderer/components/SettingsModal/definition.tsx#L225-L249`), with explicit sublabel *"Setting takes effect after restarting the app."*
  - **`BaseWindow` options** (`mattermost/desktop: src/app/windows/baseWindow.ts#L40-L53`, `#L231-L237`):
    - Computes `const useNativeTitleBar = process.platform === 'linux' && Config.useNativeTitleBar;`.
    - When `true` (Linux native): `frame: true`, `titleBarStyle: 'default'`, `titleBarOverlay: undefined`.
    - When `false` (custom title bar): `frame: false`, `titleBarStyle: 'hidden'`, `titleBarOverlay: {color, symbolColor, height: 40}`, `trafficLightPosition: {x: 12, y: 12}` (macOS).
    - `this.win.setMenuBarVisibility(false)` is always called (`baseWindow.ts#L71`).
    - On `EMIT_CONFIGURATION`, non-macOS windows update `setTitleBarOverlay(...)` when `!useNativeTitleBar` (`baseWindow.ts#L232-L237`).
  - **Popout behavior** (`mattermost/desktop: src/app/windows/popoutManager.ts#L142-L145`, `#L193-L202`, `#L246-L251`):
    - Calls `setAutoHideMenuBar(true)` and sets child view bounds starting at `y: 0` (instead of `y: TAB_BAR_HEIGHT`) when `Config.useNativeTitleBar` is `true`.
    - Binds Alt-key menu handling via `createSetNativeTitleBar` instead of `handleAltKeyPressed`.
  - **Renderer chrome**:
    - `TopBar.tsx` (`mattermost/desktop: src/renderer/components/TopBar/TopBar.tsx#L69`, `#L80-L115`) computes `showWindowControlsSpacers = platform !== 'darwin' && !fullScreen && (platform !== 'linux' || !config?.useNativeTitleBar)` using `navigator.windowControlsOverlay?.getTitlebarAreaRect()`.
    - **Subtle upstream bug in `popout.tsx`**: `if (config.useNativeTitleBar) { return null; }` (`mattermost/desktop: src/renderer/popout.tsx#L67-L69`) omits the `window.process.platform === 'linux'` guard, so manually setting `useNativeTitleBar: true` on macOS/Windows hides the popout renderer header even though `BaseWindow` kept `frame: false`.
- **Restart requirement**: Yes — `frame` and `titleBarStyle` are constructor-time `BrowserWindow` options.

---

## 6. Start in Fullscreen (`startInFullscreen`, `-f` / `--fullscreen`)

- **Default & schema**: `startInFullscreen: false` (`mattermost/desktop: src/common/config/defaultPreferences.ts#L52`; `Validator.ts#L188`; getter in `src/common/config/index.ts#L161-L163`).
- **CLI flag**: `-f` / `--fullscreen` boolean (`mattermost/desktop: src/main/ParseArgs.ts#L45-L47`; `Validator.ts#L44`).
- **Platform scope**: **Disabled on Linux.**
  - `BaseWindow` passes `fullscreenable: process.platform !== 'linux'` (`baseWindow.ts#L42`).
  - `MainWindow.shouldStartFullScreen()` returns `false` unconditionally on Linux (`mainWindow.ts#L176-L178`).
  - `SettingsModal/definition.tsx#L205-L223` gates the checkbox on `window.process.platform !== 'linux'`.
  - `View` menu (`mattermost/desktop: src/app/menus/appMenu/view.ts#L131-L137`) adds `togglefullscreen` only when `process.platform !== 'linux'`, using `Ctrl+Cmd+F` (macOS) or `F11` (Windows).
- **Precedence order** (`mattermost/desktop: src/app/mainWindow/mainWindow.ts#L175-L188`):
  1. `process.platform === 'linux'` -> `false`.
  2. `global?.args?.fullscreen !== undefined` (`-f` / `--fullscreen`) -> CLI value wins.
  3. `Config.startInFullscreen` (if truthy) -> `true`.
  4. `this.savedWindowState?.fullscreen || false`.
  - Note: because step 3 checks `if (Config.startInFullscreen)`, setting `startInFullscreen: false` does **not** override a previously saved `fullscreen: true` in `bounds-info.json`!
- **Interaction with `hideOnStart`**:
  - `fullscreen: this.shouldStartFullScreen()` is passed into `new BaseWindow(windowOptions)` even when `Config.hideOnStart === true` (`mainWindow.ts#L85-L88`, `#L103-L108`). `hideOnStart` only suppresses calling `show()` and `maximize()` on `did-finish-load`.
- **Exit fullscreen button**: On non-macOS while fullscreen, `TopBar.tsx#L103-L110` renders a collapse button sending `EXIT_FULLSCREEN` (`mainWindow.ts#L345-L351`). `BaseWindow` emits `'enter-full-screen'` / `'leave-full-screen'` (`baseWindow.ts#L222-L229`). On macOS closing the main window while fullscreen, `onClose` waits for `once('leave-full-screen')` before hiding (`mainWindow.ts#L323-L333`).

---

## 7. Start App on Login (`autostart`, `AutoLauncher`)

- **Default & schema**: `autostart: true` (`mattermost/desktop: src/common/config/defaultPreferences.ts#L46`; `Validator.ts#L189`; getter in `src/common/config/index.ts#L170-L172`).
- **Platform scope in UI & config sync**:
  - `SettingsModal/definition.tsx#L58-L75`: shown only on `win32` and `linux` (*"Start app on login"*).
  - `handleConfigUpdate` (`mattermost/desktop: src/main/app/config.ts#L81-L88`): on every config update on `win32` or `linux`, calls `newConfig.autostart ? AutoLauncher.enable() : AutoLauncher.disable()`.
  - macOS login items are **not** managed by `AutoLauncher` in `config.ts`.
- **Implementation (`mattermost/desktop: src/main/AutoLauncher.ts#L1-L66`)**:
  - Wraps the npm package **`auto-launch 5.0.6`** (`package.json#L166`), instantiated with `{ name: app.name, isHidden: true }` (`AutoLauncher.ts#L16-L19`).
  - Both `enable()` and `disable()` short-circuit with a warning when `isDev` is true (`AutoLauncher.ts#L39-L61`).
  - `upgradeAutoLaunch()` (`AutoLauncher.ts#L22-L34`), invoked on startup when `!global.isDev` (`initialize.ts#L451-L453`), returns early on `darwin`; on Windows/Linux it checks `new AutoLaunch({ name: app.name }).isEnabled()` (without `isHidden: true`) and re-enables if set.
  - Because `auto-launch` is an external dependency, exact XDG `.desktop` / Registry / AppleScript writing happens inside `node_modules/auto-launch` (not in `mattermost/desktop` source). There is **no** custom Flatpak/Snap/AppImage autostart code in `src/main/AutoLauncher.ts`.
- **Interaction with `hideOnStart`**:
  - Although `AutoLauncher` passes `isHidden: true` to `auto-launch`, `MainWindow` never checks `app.getLoginItemSettings().wasOpenedAsHidden` or a `--hidden` CLI arg (even though `Validator.ts#L40` allows `hidden: Joi.boolean()`, `ParseArgs.ts` does **not** define `--hidden`). Visibility on launch is governed solely by `Config.hideOnStart`.

---

## 8. Launch App Minimized (`hideOnStart`)

- **Default & schema**: `hideOnStart: false` (`mattermost/desktop: src/common/config/defaultPreferences.ts#L47`; `Validator.ts#L190`; getter in `src/common/config/index.ts#L173-L175`).
- **Platform scope**: `SettingsModal/definition.tsx#L77-L94` gates *"Launch app minimized"* to `win32` and `linux` (description: *"If enabled, the app will start in the notification area and will not show the window on launch."*).
- **Exact startup flow**:
  - `BaseWindow` always creates the window with `show: false, paintWhenInitiallyHidden: true` (`baseWindow.ts#L43-L44`).
  - `MainWindow.init` (`mattermost/desktop: src/app/mainWindow/mainWindow.ts#L98-L109`) only calls `this.win.browserWindow.show()` (and `maximize()` if `savedWindowState?.maximized`) inside `webContents.once('did-finish-load')` when `Config.hideOnStart === false`.
  - When `Config.hideOnStart === true`, the window stays hidden after creation. Onboarding modals in `handleMainWindowIsShown` (`src/main/app/intercom.ts#L70-L92`) defer via `mainWindow?.once('show', ...)` until the user opens the window (e.g., from the tray).
- **macOS `wasOpenedAsHidden` / `app.dock`**: Neither `wasOpenedAsHidden` nor `app.dock.hide()` is used in `mattermost/desktop` at SHA `79e97729ec0c59a02f538cd9648cede76db84e5a` (`app.dock` is only referenced in `badge.ts` and `notifications/index.ts`).
- **Interaction with `showTrayIcon` / `minimizeToTray`**:
  - `hideOnStart` does **not** check `shouldShowTrayIcon()` or `Config.minimizeToTray`. On Linux, if a user enables `hideOnStart: true` with `showTrayIcon: false`, the app starts with no visible window and no tray icon.

---

## 9. Minimize / Close to Tray, Close Confirmation & Quit vs Close

- **Defaults & schema**:
  - `showTrayIcon: true` (`defaultPreferences.ts#L35`; `shouldShowTrayIcon()` in `utils.ts#L60-L62` returns `Config.showTrayIcon || process.platform === 'win32'`).
  - `minimizeToTray: process.platform !== 'linux'` (`defaultPreferences.ts#L37`; `Validator.ts#L179`).
  - `alwaysMinimize?: boolean`, `alwaysClose?: boolean` (`types/config.ts#L59-L60`; `Validator.ts#L197-L198`; getters in `config/index.ts#L216-L221`). Neither has a Settings UI toggle — they are written only by the modal checkboxes.
- **Settings UI**: `SettingsModal/definition.tsx#L179-L203` exposes `minimizeToTray` only on `linux` and `win32` with *"Setting takes effect after restarting the app."* (though `MainWindow.onClose` reads `Config.minimizeToTray` dynamically).
- **Exact `MainWindow.onClose` decision tree** (`mattermost/desktop: src/app/mainWindow/mainWindow.ts#L291-L337`):
  - If `global.willAppQuit` is `true` (e.g. `CmdOrCtrl+Q` or Quit from menu/tray): saves `bounds-info.json` and allows close.
  - Otherwise calls **`event.preventDefault()`**:
    - **`win32` / `linux`**:
      - `Config.minimizeToTray === true`:
        - `Config.alwaysMinimize === true` -> `blur()` + `hide()`.
        - else -> emits `MAIN_WINDOW_MINIMIZE_TO_TRAY` (`communication.ts#L179`).
      - `Config.minimizeToTray === false`:
        - `Config.alwaysClose === true` -> `app.quit()`.
        - else -> emits `MAIN_WINDOW_CLOSE_CONFIRM` (`communication.ts#L180`).
    - **`darwin`**: if fullscreen, exits fullscreen first (`once('leave-full-screen')`), then `blur()` + `hide()`.

> [!IMPORTANT]
> **Verification of Close Confirmation Modal**: Contrary to any doubt, **both** the minimize-to-tray notice modal **and** the close confirmation modal **DO exist** at SHA `79e97729ec0c59a02f538cd9648cede76db84e5a`. They live in `mattermost/desktop: src/app/mainWindow/modals/messageModal.ts#L20-L98` (singleton instantiated by the import in `src/main/app/app.ts#L8`):
> - **`handleMinimizeToTray`** (`messageModal.ts#L50-L63`): info modal *"Minimize to Notification Area"* with *"Don't show again"* checkbox (`checkboxChecked: true`), sets `Config.set('alwaysMinimize', result.checkboxChecked)`, then `blur()` + `hide()`.
> - **`handleCloseConfirm`** (`messageModal.ts#L69-L94`): priority modal *"Close Application"* (*"Are you sure you want to quit?"*) with `Yes`/`No` buttons (`defaultId: 0`, `cancelId: 1`) and *"Don't ask again"* (`checkboxChecked: true`), sets `Config.set('alwaysClose', result.checkboxChecked && result.response === 0)`, and calls `app.quit()` if `Yes`. Guarded by `isCloseConfirmOpen()` (also blocks opening Settings from `intercom.ts#L191` and `tray.ts#L33`).

- **Quit vs Close shortcuts**:
  - `File` menu (`mattermost/desktop: src/app/menus/appMenu/file.ts#L38-L59`, `#L108-L140`):
    - `CmdOrCtrl+Q` / `Quit` (`role: 'quit'`) triggers `before-quit` -> `global.willAppQuit = true`.
    - `CmdOrCtrl+W` closes active tab (when `tabs.length > 1` in main window), closes popout window, or triggers `MainWindow.close()` (entering `onClose` above) when only 1 tab remains.
    - `CmdOrCtrl+Shift+W` closes the main window (entering `onClose`).
- **Tray boundary** (`mattermost/desktop: src/app/system/tray/tray.ts#L145-L154`, `src/app/menus/tray.ts#L16-L55`):
  - Clicking tray icon (Win/Linux) restores if minimized, shows, and focuses `MainWindow`. Tray context menu lists up to 9 servers, Settings/Preferences, and `Quit` (`role: 'quit'`). `Tray.destroy()` only runs on `win32` (`tray.ts#L105-L109`).

---

## 10. CLI Arguments (`ParseArgs.ts`)

Source: `mattermost/desktop: src/main/ParseArgs.ts#L1-L60`, validated by `argsSchema` (`src/common/Validator.ts#L39-L45`).

| Flag | Alias | Type | Default | Description & Behavior |
| :--- | :---: | :---: | :---: | :--- |
| `--dataDir` | `-d` | `string` | *(unset)* | Sets `userData` path via `app.setPath('userData', path.resolve(dataDir))` and calls `updatePaths(true)` **before** config load and single-instance lock (`initialize.ts#L148-L151`). |
| `--disableDevMode` | `-p` | `boolean` | *(unset)* | Sets `global.isDev = isDev && !global.args.disableDevMode` (`initialize.ts#L146`). |
| `--version` | `-v` | `boolean` | *(unset)* | Prints `app.getVersion()` and lets `yargs` exit process (`ParseArgs.ts#L41-L43`, `#L53`). |
| `--fullscreen` | `-f` | `boolean` | *(unset)* | Overrides `startInFullscreen` and saved fullscreen state on non-Linux (`mainWindow.ts#L180-L182`). |
| `--help` | — | `boolean` | *(unset)* | Prints `yargs` help and exits (`ParseArgs.ts#L54`). |
| *(positional deep link)* | — | `string` | — | `triageArgs(args)` (`ParseArgs.ts#L16-L23`) truncates any arguments **after** the first arg containing `mattermost:` (case-insensitive). On non-macOS startup, `initializeAfterAppReady` (`initialize.ts#L471-L479`) calls `getDeeplinkingURL(process.argv.slice(1))` (inspects `args[args.length - 1]`). |

- **Schema/parser mismatch**: `Validator.ts#L40` declares `hidden: Joi.boolean()`, but `ParseArgs.ts` does **not** define `--hidden`, and no runtime code reads `global.args.hidden`.
- **Unknown/Chromium flags**: `argsSchema` runs with `stripUnknown: true` (`Validator.ts#L18-L20`), so unrecognized CLI/Chromium flags passed through `yargs` are stripped from `global.args`.

---

## 11. Window Zoom Controls (`Actual Size`, `Zoom In`, `Zoom Out`)

- **Menu definition** (`mattermost/desktop: src/app/menus/appMenu/view.ts#L140-L163`):

| Action | Electron Role | Visible Shortcut | Hidden Aliases |
| :--- | :--- | :--- | :--- |
| `Actual Size` | `resetZoom` | `CmdOrCtrl+0` | — |
| `Zoom In` | `zoomIn` | `CmdOrCtrl+=` | `CmdOrCtrl+Shift+=`, `CmdOrCtrl+Plus` |
| `Zoom Out` | `zoomOut` | `CmdOrCtrl+-` | `CmdOrCtrl+Shift+-` |

- **Actual implementation**:
  - **No custom zoom state, step size, min/max clamp, IPC channel, or `config.json` persistence** exists in `mattermost/desktop` at SHA `79e97729ec0c59a02f538cd9648cede76db84e5a`. All three actions delegate directly to Electron's built-in `MenuItem` roles (which apply Chromium's zoom to the focused `webContents`).
  - **Chrome reset**: `BaseWindow` explicitly resets its own shell renderer (`index.html` / `popout.html`) with `this.win.webContents.zoomLevel = 0` on `did-finish-load` (`mattermost/desktop: src/app/windows/baseWindow.ts#L77`).
  - **Calls widget**: `callsWidgetWindow.ts#L489-L495` reads `this.win.webContents.getZoomFactor()` solely to scale programmatic widget resize dimensions.
  - Note: macOS `Window` menu also has `{ role: 'zoom', label: 'Zoom' }` (`src/app/menus/appMenu/window.ts#L25-L26`), which is the OS window maximize/zoom action, not text/view scaling.

---

## 12. Discrepancies vs `mattermost-desktop-feature-gap.md`

> [!WARNING]
> Several entries in [mattermost-desktop-feature-gap.md](file:///home/indianic/Projects/matter_most/docs/research/mattermost-desktop-feature-gap.md#L76-L88) are stale or imprecise against pinned SHA `79e97729ec0c59a02f538cd9648cede76db84e5a` and the current ChotaMatter tree:

1. **Line numbers in `src/main.rs` are stale**: `fn main()` is now at `src/main.rs#L10393-L10412` (not `#L6591-L6609`), `DEFAULT_WINDOW_WIDTH`/`HEIGHT` are at `src/main.rs#L37-L38`, and `TitleBar::new()` is at `src/main.rs#L9747` (not `#L6120`).
2. **Popouts & `view_limit` already landed**: `src/popout.rs`, `src/servers/popouts.rs`, `src/servers/tabs.rs`, and `AppConfig.view_limit` (`src/servers/config.rs#L43`) now exist. Main window and popouts already wire `on_window_should_close`, `observe_window_activation`, `minimize_window()`, `zoom_window()`, `cx.quit()`, and `cx.activate(true)`.
3. **Close confirmation modal location**: `mattermost-desktop-feature-gap.md` only cites `src/common/communication.ts#L179-L180`; the actual modals (`handleMinimizeToTray` and `handleCloseConfirm`) live in `src/app/mainWindow/modals/messageModal.ts#L50-L94` (instantiated via `src/main/app/app.ts#L8`).
4. **Zoom menu line reference**: `Actual Size` / `Zoom In` / `Zoom Out` are at `src/app/menus/appMenu/view.ts#L140-L163` (not `#L120+`), and rely purely on Electron built-in roles with no custom persistence.
5. **Platform scope omitted in summary table**: `useNativeTitleBar` is Linux-only; `startInFullscreen` and `-f`/`--fullscreen` are disabled on Linux; `autostart`, `hideOnStart`, and `minimizeToTray` are Windows/Linux only in Settings; `minimizeToTray` defaults to `false` on Linux.
6. **Subtle upstream quirks not noted in matrix**: `BoundsInfo` validator min/default (`400×240`, `1000×700`) differs from `BaseWindow` (`600×500`, `1280×800`); `popout.tsx#L67` forgets the Linux guard on `useNativeTitleBar`; `Validator.ts#L40` lists `hidden` unused by `ParseArgs.ts`; `MainWindow.shouldStartFullScreen` lets saved `fullscreen: true` win over `Config.startInFullscreen: false`; `MainWindow.show()` lacks `restore()` when minimized on macOS/Linux.

---

## 13. Local ChotaMatter Baseline & GPUI / GPUI Kit Primary APIs

### 13.1 Current ChotaMatter Implementation

- **Entry & main window** (`src/main.rs#L37-L38`, `#L10393-L10412`):
  - `fn main()` parses **no** CLI args, acquires **no** single-instance lock, and calls `open_window` once centered at `DEFAULT_WINDOW_WIDTH` (`1280.0`) × `DEFAULT_WINDOW_HEIGHT` (`800.0`) with `WindowBounds::Windowed(bounds)` and `..TitleBar::window_options()`.
- **Title bar & window controls** (`src/main.rs#L9741-L9842`, `src/popout.rs#L1420-L1545`):
  - Both main window and popouts render `TitleBar::new().window_controls(false)` with custom minimize (`window.minimize_window()`), maximize (`window.zoom_window()`), and close (`close_all_popouts_and_quit` / `close_this_window`) buttons.
  - Because `TitleBar::window_options()` leaves `window_decorations: None`, `gpui-fast` defaults Linux windows to `WindowDecorations::Server` (`gpui-fast-0.1.23/src/window.rs#L2096`) — meaning Linux may currently show server-side decorations alongside ChotaMatter's custom buttons unless `WindowDecorations::Client` is explicitly requested or native controls are toggled.
- **Popout windows** (`src/main.rs#L1259-L1332`, `src/servers/popouts.rs#L5-L18`, `#L100-L122`):
  - Native secondary GPUI windows with derived bounds (`channel_popout_bounds` offset `+40,+40`, `rhs_popout_bounds` width `800`, min `600×500`) and cooldown `1000` ms. No bounds persistence.
- **Close & lifecycle** (`src/main.rs#L456-L490`, `#L1243-L1257`, `#L10123`, `src/popout.rs#L91-L116`):
  - Main window `on_window_should_close` and `TabShortcut::CloseWindow` immediately call `close_all_popouts_and_quit(cx)` -> `cx.quit()`. No tray hiding or close confirmation modal.
  - Notification click handler calls `cx.activate(true)` and `window.activate_window()` (`src/main.rs#L471-L473`).
- **Config** (`src/servers/config.rs#L9-L44`):
  - `AppConfig` (`version: 4`) stores only `servers`, `last_active_server`, and `view_limit` (default `15`). No window preferences (`bounds`, `autostart`, `hide_on_start`, `start_in_fullscreen`, `minimize_to_tray`, `use_native_title_bar`, `always_minimize`, `always_close`, `zoom`).
- **Styling constraint for zoom**: `src/` currently contains **`369` occurrences of `px(`** and **`0` occurrences of `rems(`** — so GPUI's `window.set_rem_size(...)` alone will **not** scale most layout dimensions unless migrated to `rems(...)` or paired with a scale helper.
- **External crates**: `Cargo.toml` contains **none** of `clap`/`argh`/`lexopt`, `tray-icon`/`ksni`, `auto-launch`, `single-instance`/`interprocess`/`zbus`.

### 13.2 Verified GPUI / GPUI Kit API Surface & Platform Caveats

| Capability | Exact Crate API & Source Citation | Platform Caveats / Native Gaps |
| :--- | :--- | :--- |
| **Window creation options** | `WindowOptions` (`gpui-fast-0.1.23/src/platform.rs#L2767-L2852`, defaults `#L2960-L2989`): `window_bounds`, `titlebar`, `focus: true`, `show: true`, `is_movable`, `is_resizable`, `is_minimizable`, `display_id`, `app_id`, `window_min_size`, `window_decorations`, `icon`, `app_owns_titlebar_drag` | **`show: false`**: honored on **macOS** (`gpui-fast-macos-0.1.23/src/window.rs#L1413-L1418`) and **Windows** (`gpui-fast-windows-0.1.23/src/window.rs#L638-L651`); **not checked** on Linux Wayland/X11 open paths (`gpui-fast-linux-0.1.23`). |
| **Window state & bounds** | `WindowBounds::{Windowed, Maximized, Fullscreen}` (`gpui-fast-0.1.23/src/platform.rs#L2926-L2936`), `Window::window_bounds()` (`window.rs#L3253-L3255`), `Window::is_maximized()` (`#L3207`), `Window::is_fullscreen()` (`#L3659`), `Window::resize()` (`#L3654`), `cx.observe_window_bounds` (`app/context.rs#L398-L410`) | **Linux X11** `window_bounds()` only returns `Maximized` or `Windowed` — **never `Fullscreen`** (`gpui-fast-linux-0.1.23/src/linux/x11/window.rs#L1448-L1455`). **Wayland** returns all 3 (`wayland/window.rs#L1785-L1793`), but ignores initial `Fullscreen`/`Maximized` enum variant on open (`wayland/window.rs#L609`). **macOS** handles `Maximized` on open (`macos/src/window.rs#L1321-L1325`), not `Fullscreen` (must call `toggle_fullscreen()` after open). **Windows** handles all 3 on open (`windows/src/window.rs#L552-L579`). |
| **Displays** | `App::displays()`, `App::primary_display()`, `App::find_display(id)` (`gpui-fast-0.1.23/src/app.rs#L1858-L1877`) | **Wayland**: `primary_display()` **always returns `None`** (explicitly documented at `app.rs#L1862-L1865`). Use `displays()` or `Window::display()`. |
| **Decorations & title bar** | `WindowDecorations::{Server, Client}` (`platform.rs#L787-L793`), `TitlebarOptions` (`platform.rs#L2993-L3003`), `Window::window_decorations()` (`window.rs#L3789`), `Window::request_decorations()` (`window.rs#L3212`), `TitleBar::window_options()` & `.window_controls(bool)` & `.on_close_window(...)` (`gpui-component-1.0.0/src/title_bar.rs#L73-L125`) | `gpui-fast` defaults `window_decorations` to `WindowDecorations::Server` (`window.rs#L2096`). Wayland falls back to `Client` if compositor lacks `xdg-decoration` (`wayland/window.rs#L2298-L2316`); X11 falls back to `Server` without a compositor (`x11/window.rs#L1990-L2000`). `TitleBar` hides custom buttons on Linux when `window_decorations()` is `Server` (`title_bar.rs#L380-L384`). |
| **Window controls & fullscreen** | `Window::minimize_window()` (`window.rs#L7903`), `Window::zoom_window()` (`window.rs#L3755`), `Window::toggle_fullscreen()` (`window.rs#L7908`), `Window::activate_window()` (`window.rs#L7893`), `Window::set_window_title()` (`window.rs#L3809`), `Window::remove_window()` (`window.rs#L3114`) | Implemented on Wayland (`wayland/window.rs#L2023-L2053`), X11 (`x11/window.rs#L1702-L1747`), macOS, and Windows. Note: `zoom_window()` toggles maximize, not view scale. |
| **App lifecycle & activation** | `Window::on_window_should_close` (`window.rs#L8138-L8146`), `App::on_app_quit` (`app.rs#L3123`), `App::on_window_closed` (`app.rs#L3148`), `App::on_reopen` (`app.rs#L377`), `App::on_open_urls` (`app.rs#L367`), `App::quit()` (`app.rs#L1480`), `App::activate()` (`#L1838`), `App::hide()` (`#L1843`) | **`App::activate` and `App::hide` are no-ops** on **Linux** (`gpui-fast-linux-0.1.23/src/linux/platform.rs#L748-L754`) and **Windows** (`gpui-fast-windows-0.1.23/src/platform.rs#L755-L757`). Only macOS implements them. |
| **UI Zoom / Scaling** | `Window::rem_size()` / `Window::set_rem_size(impl Into<Pixels>)` (`gpui-fast-0.1.23/src/window.rs#L3911-L3922`) | Scales `rem`-based values only. Because ChotaMatter uses `px()` 369 times and `rems()` 0 times, full zoom requires migrating sizing to `rems(...)` or introducing a centralized scale factor. |
| **OS-level gaps (outside GPUI)** | *(None in GPUI / GPUI Kit)* | Require Rust crates or OS code: single-instance lock + IPC forwarding, CLI argument parser, autostart login-item registration (`.desktop` / Registry / LaunchAgent), system tray icon/menu, and custom `mattermost://` protocol registration on Windows/Linux. |

---

## 14. Capability-by-Capability Native Parity Mapping

| Section 3.3 Capability | Upstream Primary Source | ChotaMatter Status | Native Rust / GPUI Parity Target |
| :--- | :--- | :---: | :--- |
| **1. Single-instance lock & second-instance activation** | `mattermost/desktop: src/main/app/initialize.ts#L218-L229`, `src/main/app/app.ts#L29-L40` | **Pending** | Add lockfile/IPC socket (keyed by resolved `data_dir`) before `application().run(...)`; secondary exits after forwarding deep-link args or activate signal to primary, which focuses/restores `MainWindow`. |
| **2. Window bounds, position & maximized/fullscreen persistence** | `mattermost/desktop: src/app/mainWindow/mainWindow.ts#L190-L239`, `src/main/constants.ts#L19`, `#L34`, `src/common/Validator.ts#L47-L54` | **Pending** | Persist `bounds-info.json` (debounced on `observe_window_bounds`, plus close/quit) with `x,y,width,height,maximized,fullscreen`; validate against `cx.displays()` (don't rely on `primary_display()` on Wayland); track fullscreen separately on X11; leave popout bounds derived from main window. |
| **3. Custom vs native title bar toggle (`useNativeTitleBar` on Linux)** | `mattermost/desktop: src/common/config/defaultPreferences.ts#L59`, `src/app/windows/baseWindow.ts#L40-L53`, `src/renderer/components/SettingsModal/definition.tsx#L225-L249` | **Partial** | Add `use_native_title_bar: bool` (default `false`, Linux-only UI, restart required); pass `WindowDecorations::Server` vs `Client` in `WindowOptions`, and hide custom title-bar buttons when `matches!(window.window_decorations(), Decorations::Server)` (fixing current Linux double-chrome risk). |
| **4. Start in fullscreen (`startInFullscreen`, `-f`/`--fullscreen`)** | `mattermost/desktop: src/common/config/defaultPreferences.ts#L52`, `src/main/ParseArgs.ts#L45-L47`, `src/app/mainWindow/mainWindow.ts#L175-L188` | **Pending** | Add `start_in_fullscreen` preference + `-f`/`--fullscreen` flag (CLI > config > saved); open windowed and call `window.toggle_fullscreen()` post-open on Wayland/macOS (or `WindowBounds::Fullscreen` on Windows). Bind `F11` / `Ctrl+Cmd+F` toggle. |
| **5. Start app on login (`autostart`, `AutoLauncher`)** | `mattermost/desktop: src/main/AutoLauncher.ts#L1-L66`, `src/common/config/defaultPreferences.ts#L46`, `src/main/app/config.ts#L81-L88` | **Pending** | Add `autostart` config field + OS registration crate/helper (XDG `~/.config/autostart/*.desktop`, Windows Registry/Startup, optional macOS Login Item), skipped in dev builds and synced on settings save. |
| **6. Launch app minimized (`hideOnStart`)** | `mattermost/desktop: src/common/config/defaultPreferences.ts#L47`, `src/app/mainWindow/mainWindow.ts#L98-L109`, `src/renderer/components/SettingsModal/definition.tsx#L77-L94` | **Pending** | Add `hide_on_start` preference (Windows/Linux, guard against hiding when no tray icon exists); use `WindowOptions.show = false` on macOS/Windows and defer/skip initial window creation on Linux (since `gpui-fast-linux` ignores `show: false`). |
| **7. Minimize / close to tray & close confirmation modal** | `mattermost/desktop: src/common/config/defaultPreferences.ts#L37`, `src/app/mainWindow/mainWindow.ts#L291-L337`, `src/app/mainWindow/modals/messageModal.ts#L50-L94` | **Pending** | Add `minimize_to_tray` (`cfg!(not(target_os = "linux"))` default), `always_minimize`, and `always_close`; intercept `on_window_should_close` (returning `false`) to show native GPUI minimize-notice / close-confirm modal or hide window (requires tray from Section 3.4; note `App::hide()` is a no-op on Linux/Windows). |
| **8. CLI arguments (`--dataDir`, `--disableDevMode`, `--version`, `--fullscreen`, `--help`)** | `mattermost/desktop: src/main/ParseArgs.ts#L1-L60`, `src/common/Validator.ts#L39-L45`, `src/main/app/initialize.ts#L144-L152` | **Pending** | Parse `std::env::args()` before config/lock init (via `clap` or minimal custom parser): `--dataDir`/`-d`, `--disableDevMode`/`-p`, `--version`/`-v`, `--fullscreen`/`-f`, `--help`, and trailing `mattermost:` deep-link URL. |
| **9. Window zoom controls (`Actual Size`, `Zoom In`, `Zoom Out`)** | `mattermost/desktop: src/app/menus/appMenu/view.ts#L140-L163`, `src/app/windows/baseWindow.ts#L77` | **Pending** | Bind `CmdOrCtrl+0`, `CmdOrCtrl+=`/`Shift+=`/`Plus`, and `CmdOrCtrl+-`/`Shift+-` with clamped UI scale (e.g. `0.5x–2.0x`), persisted in config if desired; adopt `rems(...)` or a centralized zoom multiplier (since `src/` currently uses `369` `px()` calls and `0` `rems()`). |
