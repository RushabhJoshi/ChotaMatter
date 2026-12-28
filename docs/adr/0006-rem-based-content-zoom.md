# Content Zoom via GPUI rem_size with Fixed px Window Chrome

In-app window zoom (`50%`–`200%` in `10%` steps, persisted as one shared `zoom_factor` in **Desktop Settings** and synced across the **Main Window** and all **Popout Windows**) is driven by GPUI's native `Window::set_rem_size(BASE_REM * zoom_factor)`. Content typography, spacing, and view layout across `src/` use `rems(...)` so they scale proportionally on top of OS HiDPI scaling, while title-bar chrome (`gpui_component::TitleBar`, **Server Switcher**, **Tab Bar**, and OS-native window controls) intentionally stays in fixed `px(...)` so window chrome remains at OS-native size (matching `mattermost/desktop`'s `zoomLevel = 0` on shell chrome).

## Considered Options

- **Leave content in `px()` and thread a manual zoom multiplier through render methods**: Rejected because multiplying hundreds of ad-hoc `px()` calls duplicates GPUI's built-in `rem_size` engine and easily drifts across new views and `gpui-component` widgets.
- **Scale only message text while leaving layout spacing in `px()`**: Rejected because zoomed text overflows fixed-pixel avatars, row heights, and input controls.
- **Scale title-bar chrome together with content**: Rejected because OS-native window controls (macOS traffic lights, Windows `WindowControlArea` buttons, and Linux WM decorations) are fixed at OS scale and break visual alignment when surrounding bar height zooms.

## Consequences

- New content UI components in chat, sidebars, modals, and **Popout Windows** should use `rems(...)` rather than `px(...)` (except hairline borders and fixed title-bar chrome).
- Fixed `px(...)` sizing in title-bar chrome is deliberate and should not be migrated to `rems(...)`.
- Zoom composes cleanly with OS display scaling (`window.scale_factor()`) across mixed-DPI monitors.
