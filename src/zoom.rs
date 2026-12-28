use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Rems, Window, px, rems,
};

use crate::desktop::{
    DEFAULT_ZOOM_FACTOR, DesktopLifecycle, clamp_zoom_factor, matches_primary_modifier,
};

pub const BASE_REM_PX: f32 = 16.0;
#[cfg(test)]
pub const ZOOM_MIN: f32 = 0.5;
#[cfg(test)]
pub const ZOOM_MAX: f32 = 2.0;
#[cfg(test)]
pub const ZOOM_STEP: f32 = 0.1;

const ZOOM_TENTH_MIN: i32 = 5;
const ZOOM_TENTH_MAX: i32 = 20;
const ZOOM_TENTH_DEFAULT: i32 = 10;

/// Converts a design-time pixel value (at `100%` zoom, `1rem = 16px`) into `rems`
/// so content scales proportionally with `Window::set_rem_size` (`ADR-0006`).
#[inline]
pub fn rem(px_at_default_zoom: f32) -> Rems {
    rems(px_at_default_zoom / BASE_REM_PX)
}

fn zoom_tenth(factor: f64) -> i32 {
    if !factor.is_finite() {
        return ZOOM_TENTH_DEFAULT;
    }
    ((factor * 10.0).round() as i32).clamp(ZOOM_TENTH_MIN, ZOOM_TENTH_MAX)
}

fn tenth_to_factor(tenth: i32) -> f64 {
    f64::from(tenth.clamp(ZOOM_TENTH_MIN, ZOOM_TENTH_MAX)) / 10.0
}

pub fn snap_zoom_factor(value: f64) -> f64 {
    tenth_to_factor(zoom_tenth(value))
}

pub fn rem_size_px_for(zoom_factor: f64) -> f32 {
    let clamped = clamp_zoom_factor(zoom_factor) as f32;
    BASE_REM_PX * clamped
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomShortcut {
    ZoomIn,
    ZoomOut,
    Reset,
}

/// Parses app-wide content zoom shortcuts (`CmdOrCtrl+0`, `CmdOrCtrl+=/Shift+=/Plus`,
/// `CmdOrCtrl+-/Shift+-/_`).
///
/// Requires the platform primary modifier (`Cmd` on macOS, `Ctrl` elsewhere) and rejects `Alt`
/// so ordinary typing and non-zoom chords are never swallowed.
pub fn parse_zoom_shortcut(
    key: &str,
    control: bool,
    shift: bool,
    alt: bool,
    platform: bool,
    is_macos: bool,
) -> Option<ZoomShortcut> {
    if alt || !matches_primary_modifier(control, platform, is_macos) {
        return None;
    }

    match key {
        "0" if !shift => Some(ZoomShortcut::Reset),
        "=" | "+" => Some(ZoomShortcut::ZoomIn),
        k if k.eq_ignore_ascii_case("plus") => Some(ZoomShortcut::ZoomIn),
        "-" | "_" => Some(ZoomShortcut::ZoomOut),
        _ => None,
    }
}

impl DesktopLifecycle {
    pub fn zoom_factor(&self) -> f64 {
        clamp_zoom_factor(self.settings().zoom_factor)
    }

    pub fn zoom_percent(&self) -> i32 {
        zoom_tenth(self.zoom_factor()) * 10
    }

    pub fn can_zoom_in(&self) -> bool {
        zoom_tenth(self.zoom_factor()) < ZOOM_TENTH_MAX
    }

    pub fn can_zoom_out(&self) -> bool {
        zoom_tenth(self.zoom_factor()) > ZOOM_TENTH_MIN
    }

    pub fn rem_size_px(&self) -> f32 {
        rem_size_px_for(self.zoom_factor())
    }

    pub fn set_zoom_factor(&mut self, factor: f64) -> bool {
        let next_factor = snap_zoom_factor(factor);
        let prev = self.settings().zoom_factor;
        if (next_factor - prev).abs() < f64::EPSILON {
            return false;
        }
        let mut next = self.settings().clone();
        next.zoom_factor = next_factor;
        self.update_settings(next);
        true
    }

    pub fn zoom_in(&mut self) -> bool {
        let current = zoom_tenth(self.zoom_factor());
        let next = (current + 1).min(ZOOM_TENTH_MAX);
        self.set_zoom_factor(tenth_to_factor(next))
    }

    pub fn zoom_out(&mut self) -> bool {
        let current = zoom_tenth(self.zoom_factor());
        let next = (current - 1).max(ZOOM_TENTH_MIN);
        self.set_zoom_factor(tenth_to_factor(next))
    }

    pub fn reset_zoom(&mut self) -> bool {
        self.set_zoom_factor(DEFAULT_ZOOM_FACTOR)
    }

    pub fn apply_zoom_shortcut(&mut self, shortcut: ZoomShortcut) -> bool {
        match shortcut {
            ZoomShortcut::ZoomIn => self.zoom_in(),
            ZoomShortcut::ZoomOut => self.zoom_out(),
            ZoomShortcut::Reset => self.reset_zoom(),
        }
    }
}

/// Renders a subtree (title-bar chrome) with a fixed `16px` rem size regardless of the window's
/// zoomed `rem_size`, keeping OS-native window chrome proportional (`ADR-0006`).
pub fn fixed_rem_size(child: impl IntoElement) -> impl IntoElement {
    FixedRemSizeElement {
        rem_size: px(BASE_REM_PX),
        child: child.into_any_element(),
    }
}

struct FixedRemSizeElement {
    rem_size: Pixels,
    child: AnyElement,
}

impl Element for FixedRemSizeElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = window.with_rem_size(Some(self.rem_size), |window| {
            self.child.request_layout(window, cx)
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        window.with_rem_size(Some(self.rem_size), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem_size), |window| {
            self.child.paint(window, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::desktop::{CliArgs, DataDir};

    use super::*;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chotamatter-zoom-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn constants_and_rem_helper_match_adr_0006() {
        assert_eq!(BASE_REM_PX, 16.0);
        assert_eq!(ZOOM_MIN, 0.5);
        assert_eq!(ZOOM_MAX, 2.0);
        assert_eq!(ZOOM_STEP, 0.1);
        assert_eq!(rem(16.0), rems(1.0));
        assert_eq!(rem(24.0), rems(1.5));
        assert_eq!(rem(360.0), rems(22.5));
    }

    #[test]
    fn zoom_stepping_has_no_float_drift_and_clamps_to_bounds() {
        let mut lifecycle = DesktopLifecycle::empty(None);
        assert_eq!(lifecycle.zoom_factor(), 1.0);
        assert_eq!(lifecycle.zoom_percent(), 100);
        assert_eq!(lifecycle.rem_size_px(), 16.0);

        let expected_up = [1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 1.9, 2.0];
        for expected in expected_up {
            assert!(lifecycle.zoom_in());
            assert_eq!(lifecycle.zoom_factor(), expected);
        }
        // Clamped at 200%.
        assert!(!lifecycle.zoom_in());
        assert_eq!(lifecycle.zoom_factor(), 2.0);
        assert_eq!(lifecycle.zoom_percent(), 200);
        assert_eq!(lifecycle.rem_size_px(), 32.0);

        let expected_down = [
            1.9, 1.8, 1.7, 1.6, 1.5, 1.4, 1.3, 1.2, 1.1, 1.0, 0.9, 0.8, 0.7, 0.6, 0.5,
        ];
        for expected in expected_down {
            assert!(lifecycle.zoom_out());
            assert_eq!(lifecycle.zoom_factor(), expected);
        }
        // Clamped at 50%.
        assert!(!lifecycle.zoom_out());
        assert_eq!(lifecycle.zoom_factor(), 0.5);
        assert_eq!(lifecycle.zoom_percent(), 50);
        assert_eq!(lifecycle.rem_size_px(), 8.0);

        // Reset returns to 100%; calling again is a no-op.
        assert!(lifecycle.reset_zoom());
        assert_eq!(lifecycle.zoom_factor(), 1.0);
        assert!(!lifecycle.reset_zoom());
    }

    #[test]
    fn set_zoom_factor_snaps_clamps_and_rejects_non_finite() {
        let mut lifecycle = DesktopLifecycle::empty(None);
        assert!(lifecycle.set_zoom_factor(1.24));
        assert_eq!(lifecycle.zoom_factor(), 1.2);
        assert_eq!(lifecycle.rem_size_px(), 19.2);

        assert!(lifecycle.set_zoom_factor(1.26));
        assert_eq!(lifecycle.zoom_factor(), 1.3);

        assert!(lifecycle.set_zoom_factor(0.1));
        assert_eq!(lifecycle.zoom_factor(), 0.5);

        assert!(lifecycle.set_zoom_factor(9.9));
        assert_eq!(lifecycle.zoom_factor(), 2.0);

        assert!(lifecycle.set_zoom_factor(f64::NAN));
        assert_eq!(lifecycle.zoom_factor(), 1.0);

        assert!(!lifecycle.set_zoom_factor(f64::INFINITY));
        assert_eq!(lifecycle.zoom_factor(), 1.0);
    }

    #[test]
    fn zoom_persists_to_config_json_and_restores_on_reload() {
        let root = temp_dir("persist");
        let data_dir = DataDir::from_custom(&root);

        let mut lifecycle =
            DesktopLifecycle::load(Some(data_dir.clone()), &CliArgs::default()).expect("load");
        assert_eq!(lifecycle.zoom_factor(), 1.0);

        assert!(lifecycle.apply_zoom_shortcut(ZoomShortcut::ZoomIn));
        assert!(lifecycle.apply_zoom_shortcut(ZoomShortcut::ZoomIn));
        assert!(lifecycle.apply_zoom_shortcut(ZoomShortcut::ZoomIn));
        assert_eq!(lifecycle.zoom_factor(), 1.3);
        lifecycle.save_settings().expect("save zoomed settings");

        let mut reloaded =
            DesktopLifecycle::load(Some(data_dir.clone()), &CliArgs::default()).expect("reload");
        assert_eq!(reloaded.zoom_factor(), 1.3);
        assert_eq!(reloaded.zoom_percent(), 130);
        assert_eq!(reloaded.rem_size_px(), 20.8);

        assert!(reloaded.apply_zoom_shortcut(ZoomShortcut::Reset));
        reloaded.save_settings().expect("save reset settings");

        let after_reset =
            DesktopLifecycle::load(Some(data_dir), &CliArgs::default()).expect("reload reset");
        assert_eq!(after_reset.zoom_factor(), 1.0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_zoom_shortcut_handles_macos_windows_linux_and_ignores_plain_typing() {
        // Non-macOS (Ctrl)
        assert_eq!(
            parse_zoom_shortcut("0", true, false, false, false, false),
            Some(ZoomShortcut::Reset)
        );
        assert_eq!(
            parse_zoom_shortcut("=", true, false, false, false, false),
            Some(ZoomShortcut::ZoomIn)
        );
        assert_eq!(
            parse_zoom_shortcut("=", true, true, false, false, false),
            Some(ZoomShortcut::ZoomIn)
        );
        assert_eq!(
            parse_zoom_shortcut("+", true, false, false, false, false),
            Some(ZoomShortcut::ZoomIn)
        );
        assert_eq!(
            parse_zoom_shortcut("+", true, true, false, false, false),
            Some(ZoomShortcut::ZoomIn)
        );
        assert_eq!(
            parse_zoom_shortcut("Plus", true, false, false, false, false),
            Some(ZoomShortcut::ZoomIn)
        );
        assert_eq!(
            parse_zoom_shortcut("-", true, false, false, false, false),
            Some(ZoomShortcut::ZoomOut)
        );
        assert_eq!(
            parse_zoom_shortcut("-", true, true, false, false, false),
            Some(ZoomShortcut::ZoomOut)
        );
        assert_eq!(
            parse_zoom_shortcut("_", true, true, false, false, false),
            Some(ZoomShortcut::ZoomOut)
        );

        // macOS (Cmd / platform)
        assert_eq!(
            parse_zoom_shortcut("0", false, false, false, true, true),
            Some(ZoomShortcut::Reset)
        );
        assert_eq!(
            parse_zoom_shortcut("=", false, true, false, true, true),
            Some(ZoomShortcut::ZoomIn)
        );
        assert_eq!(
            parse_zoom_shortcut("plus", false, false, false, true, true),
            Some(ZoomShortcut::ZoomIn)
        );
        assert_eq!(
            parse_zoom_shortcut("-", false, false, false, true, true),
            Some(ZoomShortcut::ZoomOut)
        );
        assert_eq!(
            parse_zoom_shortcut("-", false, true, false, true, true),
            Some(ZoomShortcut::ZoomOut)
        );

        // Wrong primary modifier for platform
        assert_eq!(
            parse_zoom_shortcut("=", true, false, false, false, true),
            None
        );
        assert_eq!(
            parse_zoom_shortcut("=", false, false, false, true, false),
            None
        );

        // Plain typing (no primary modifier) must never be swallowed
        for key in ["0", "=", "+", "plus", "-", "_"] {
            assert_eq!(
                parse_zoom_shortcut(key, false, false, false, false, false),
                None
            );
            assert_eq!(
                parse_zoom_shortcut(key, false, true, false, false, true),
                None
            );
        }

        // Alt, Ctrl+Shift+0, both Ctrl+Cmd, and unrelated keys rejected
        assert_eq!(
            parse_zoom_shortcut("=", true, false, true, false, false),
            None
        );
        assert_eq!(
            parse_zoom_shortcut("0", true, true, false, false, false),
            None
        );
        assert_eq!(
            parse_zoom_shortcut("=", true, false, false, true, false),
            None
        );
        assert_eq!(
            parse_zoom_shortcut("k", true, false, false, false, false),
            None
        );
    }
}
