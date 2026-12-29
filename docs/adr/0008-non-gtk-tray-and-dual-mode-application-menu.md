# Non-GTK System Tray (`ksni`) and Dual-Mode Application Menu

ChotaMatter implements the **System Tray** behind a platform-isolated Sans-I/O port backed by `tray-icon` (compiled on Linux with `default-features = false, features = ["ksni"]`) and `muda`, using pure-Rust D-Bus StatusNotifierItem on Linux without linking GTK3 or running a GTK event loop alongside `gpui-fast-linux`'s `wayland-client`/`calloop`/`x11rb` loop. For the **Application Menu**, macOS uses GPUI's native `App::set_menus` (`NSMenu`), while Windows and Linux (where `gpui-fast` keeps `App::set_menus` in-memory only) expose a `mattermost/desktop`-style three-dot title-bar popup menu (`gpui-component` `NativeMenu` / `PopupMenu`, focusable via `Alt`) when using the custom title bar and an `Alt`-toggled `gpui-component` `AppMenuBar` when Linux `use_native_title_bar` is enabled on the **Main Window**. On Linux **Popout Windows** with `use_native_title_bar`, the compact **Popout Window** menu (`Copy Link`, `Move to Main Window`, `Close Window`) is exposed via an `Alt`-toggled menu strip/button rather than the full **Main Window** `AppMenuBar`.

## Considered Options

- **Default `tray-icon` (`libappindicator` + GTK3) on Linux**: Rejected because `gpui-fast-linux` does not run a GTK main loop and pulling GTK3/libappindicator runtime dependencies conflicts with a pure Wayland/X11 native GPUI binary.
- **Direct Win32 `HMENU` / Linux DBusMenu bindings for the Application Menu**: Rejected because `mattermost/desktop` hides the native menu bar on Windows and Linux by default (`setMenuBarVisibility(false)`), and GPUI already provides `NativeMenu` and `AppMenuBar` inside `gpui-component`.
- **Permanent horizontal `AppMenuBar` strip on Windows and Linux**: Rejected because it consumes permanent vertical chrome and diverges from `mattermost/desktop`'s compact title bar.

## Consequences

- Linux environments without a `StatusNotifierWatcher` D-Bus host degrade gracefully to `tray_active = false`, keeping `hide_on_start` and `minimize_to_tray` safely gated in **Desktop Settings** and falling back to the close-confirmation dialog.
- macOS gets genuine system menu-bar integration and `OsAction` routing (`Undo`/`Redo`/`Cut`/`Copy`/`Paste`/`SelectAll`), while Windows and Linux share one menu model driving both `TitleBar` popup menus and `AppMenuBar`.
- Both the **System Tray** menu and the **Application Menu** dispatch into existing runtime and shortcut commands rather than duplicating business logic.
