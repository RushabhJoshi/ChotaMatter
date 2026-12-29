# App-Level Headless Shell Runtime for Cross-Platform Tray Lifecycle

Background **Server Runtime** ownership, continuous WebSockets, desktop notifications, **System Tray**, **App Badge**, and single-instance IPC live at the GPUI `App` level with `QuitMode::Explicit` enabled whenever the **System Tray** is active, rather than inside the **Main Window** root view. On Linux (where `gpui-fast-linux` ignores `WindowOptions.show = false`, `App::hide()` is a no-op, and Wayland does not let clients arbitrarily hide/unhide mapped `xdg_toplevel` surfaces), hiding to tray destroys the **Main Window** and `hide_on_start` defers creating it, recreating the **Main Window** from live state and `bounds-info.json` on restore while leaving open **Popout Windows** live-synced (`ADR-0004`). macOS uses native `App::hide()` / `WindowOptions.show = false`, and Windows uses `WindowOptions.show = false` and `HWND` `ShowWindow(SW_HIDE / SW_SHOW)`.

## Considered Options

- **Minimize to taskbar on Linux instead of hiding**: Avoids moving runtime ownership out of `LoginApp`, but leaves the **Main Window** visible in taskbars/pagers and flashes a window on `hide_on_start`.
- **Keep `Server Runtime` owned by the Main Window**: Prevents closing the **Main Window** on Linux without tearing down WebSockets, notifications, and live **Popout Windows**.
- **Patch or fork `gpui-fast-linux` for X11-only unmap/remap**: Breaks Wayland parity and introduces ongoing fork maintenance across `gpui-kit` upgrades.

## Consequences

- Restoring the **Main Window** from the **System Tray**, a desktop notification click, or a second-instance IPC signal works consistently across Linux, macOS, and Windows with zero WebSocket reconnects.
- Toggling `show_tray_icon` off on macOS or Linux switches `QuitMode` back to `Default` immediately so closing the **Main Window** cannot strand a headless process.
- Explicit `Quit` (`CmdOrCtrl+Q`, tray `Quit`, or **Application Menu** `Quit`/`Exit`) closes all **Popout Windows**, flushes **Main Window** bounds, and terminates cleanly.
