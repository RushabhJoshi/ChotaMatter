use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const DEFAULT_WINDOW_WIDTH: u32 = 1280;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 800;
pub const MIN_WINDOW_WIDTH: u32 = 600;
pub const MIN_WINDOW_HEIGHT: u32 = 500;
pub const BOUNDS_SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

/// Persisted **Main Window** geometry and maximized state stored in `bounds-info.json`.
///
/// Fullscreen state is intentionally never persisted so restarts only enter fullscreen when
/// requested via CLI `-f`/`--fullscreen` or `start_in_fullscreen`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedWindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

impl SavedWindowBounds {
    pub fn with_maximized(mut self, maximized: bool) -> Self {
        self.maximized = maximized;
        self
    }

    pub fn matches_rect(&self, x: i32, y: i32, width: u32, height: u32) -> bool {
        self.x == x && self.y == y && self.width == width && self.height == height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupWindowMode {
    Windowed,
    Maximized,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostOpenWindowAction {
    Maximize,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedStartupWindow {
    pub bounds: SavedWindowBounds,
    pub mode: StartupWindowMode,
    pub used_fallback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowBoundsSnapshot {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub is_maximized: bool,
    pub is_fullscreen: bool,
}

/// Evaluates fullscreen startup precedence across all platforms (including Linux):
/// `CLI -f/--fullscreen` > `start_in_fullscreen`. Never auto-restores from saved bounds.
pub const fn should_start_fullscreen(cli_fullscreen: bool, start_in_fullscreen: bool) -> bool {
    cli_fullscreen || start_in_fullscreen
}

/// Decides whether a post-open `zoom_window()` or `toggle_fullscreen()` call is needed
/// for platforms that ignore initial `Maximized`/`Fullscreen` window options.
pub const fn should_apply_post_open_mode(
    mode: StartupWindowMode,
    already_maximized: bool,
    already_fullscreen: bool,
) -> Option<PostOpenWindowAction> {
    match mode {
        StartupWindowMode::Windowed => None,
        StartupWindowMode::Maximized if !already_maximized && !already_fullscreen => {
            Some(PostOpenWindowAction::Maximize)
        }
        StartupWindowMode::Fullscreen if !already_fullscreen => {
            Some(PostOpenWindowAction::Fullscreen)
        }
        _ => None,
    }
}

fn rect_inside_display(bounds: SavedWindowBounds, display: DisplayRect) -> bool {
    if display.width == 0 || display.height == 0 {
        return false;
    }
    let b_left = i64::from(bounds.x);
    let b_top = i64::from(bounds.y);
    let b_right = b_left + i64::from(bounds.width);
    let b_bottom = b_top + i64::from(bounds.height);

    let d_left = i64::from(display.x);
    let d_top = i64::from(display.y);
    let d_right = d_left + i64::from(display.width);
    let d_bottom = d_top + i64::from(display.height);

    b_left >= d_left && b_top >= d_top && b_right <= d_right && b_bottom <= d_bottom
}

/// Validates saved bounds against all connected displays (`cx.displays()`).
pub fn validate_saved_bounds(
    saved: SavedWindowBounds,
    displays: &[DisplayRect],
) -> Option<SavedWindowBounds> {
    if saved.width < MIN_WINDOW_WIDTH || saved.height < MIN_WINDOW_HEIGHT {
        return None;
    }
    if displays.is_empty() {
        return None;
    }
    displays
        .iter()
        .any(|&display| rect_inside_display(saved, display))
        .then_some(saved)
}

/// Computes centered `1280×800` fallback bounds on the first connected display,
/// clamping only when the display itself is smaller than the default size.
pub fn centered_fallback_bounds(displays: &[DisplayRect]) -> SavedWindowBounds {
    let Some(&display) = displays.first() else {
        return SavedWindowBounds {
            x: 0,
            y: 0,
            width: DEFAULT_WINDOW_WIDTH,
            height: DEFAULT_WINDOW_HEIGHT,
            maximized: false,
        };
    };

    let width = if display.width >= DEFAULT_WINDOW_WIDTH {
        DEFAULT_WINDOW_WIDTH
    } else if display.width >= MIN_WINDOW_WIDTH {
        display.width
    } else {
        display.width.max(1)
    };
    let height = if display.height >= DEFAULT_WINDOW_HEIGHT {
        DEFAULT_WINDOW_HEIGHT
    } else if display.height >= MIN_WINDOW_HEIGHT {
        display.height
    } else {
        display.height.max(1)
    };

    let x = i64::from(display.x) + (i64::from(display.width) - i64::from(width)) / 2;
    let y = i64::from(display.y) + (i64::from(display.height) - i64::from(height)) / 2;

    SavedWindowBounds {
        x: x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y: y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        width,
        height,
        maximized: false,
    }
}

pub fn resolve_startup_window(
    saved: Option<SavedWindowBounds>,
    displays: &[DisplayRect],
    cli_fullscreen: bool,
    start_in_fullscreen: bool,
) -> ResolvedStartupWindow {
    let (bounds, used_fallback) = match saved.and_then(|s| validate_saved_bounds(s, displays)) {
        Some(valid) => (valid, false),
        None => (centered_fallback_bounds(displays), true),
    };

    let mode = if should_start_fullscreen(cli_fullscreen, start_in_fullscreen) {
        StartupWindowMode::Fullscreen
    } else if bounds.maximized {
        StartupWindowMode::Maximized
    } else {
        StartupWindowMode::Windowed
    };

    ResolvedStartupWindow {
        bounds,
        mode,
        used_fallback,
    }
}

fn temp_bounds_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("bounds-info.json");
    path.with_file_name(format!(".{file_name}.tmp.{}", std::process::id()))
}

pub fn load_window_bounds(path: &Path) -> Result<Option<SavedWindowBounds>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
    let parsed: SavedWindowBounds = serde_json::from_str(&raw)
        .map_err(|err| format!("Failed to parse {}: {err}", path.display()))?;
    Ok(Some(parsed))
}

pub fn save_window_bounds(path: &Path, bounds: &SavedWindowBounds) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create bounds directory: {err}"))?;
    }
    let payload = serde_json::to_string_pretty(bounds)
        .map_err(|err| format!("Failed to serialize bounds-info.json: {err}"))?;
    let tmp_path = temp_bounds_path(path);
    if let Err(err) = std::fs::write(&tmp_path, payload) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to write {}: {err}", tmp_path.display()));
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to replace {}: {err}", path.display()));
    }
    Ok(())
}

/// Tracks **Main Window** windowed bounds across maximize/fullscreen transitions and
/// coordinates debounced vs synchronous flushes to `bounds-info.json`.
#[derive(Debug, Clone)]
pub struct MainWindowBoundsTracker {
    last_windowed_bounds: SavedWindowBounds,
    is_maximized: bool,
    is_fullscreen: bool,
    awaiting_initial_mode: bool,
    last_persisted: Option<SavedWindowBounds>,
    debounce_token: u64,
}

impl MainWindowBoundsTracker {
    pub fn new(
        initial_windowed: SavedWindowBounds,
        initial_mode: StartupWindowMode,
        initial_saved_on_disk: Option<SavedWindowBounds>,
    ) -> Self {
        let (is_maximized, is_fullscreen, awaiting_initial_mode) = match initial_mode {
            StartupWindowMode::Windowed => (false, false, false),
            StartupWindowMode::Maximized => (true, false, true),
            StartupWindowMode::Fullscreen => (false, true, true),
        };
        Self {
            last_windowed_bounds: initial_windowed.with_maximized(false),
            is_maximized,
            is_fullscreen,
            awaiting_initial_mode,
            last_persisted: initial_saved_on_disk,
            debounce_token: 0,
        }
    }

    #[cfg(test)]
    pub fn last_windowed_bounds(&self) -> SavedWindowBounds {
        self.last_windowed_bounds
    }

    /// Updates state from a window bounds snapshot.
    /// Returns `true` when the persisted `SavedWindowBounds` value differs from what was
    /// last written to disk (caller should schedule a debounced save).
    pub fn observe(&mut self, snapshot: WindowBoundsSnapshot) -> bool {
        if snapshot.is_maximized || snapshot.is_fullscreen {
            self.awaiting_initial_mode = false;
            self.is_maximized = snapshot.is_maximized;
            self.is_fullscreen = snapshot.is_fullscreen;
        } else {
            // Avoid clearing the startup maximized/fullscreen intent on the initial pre-configure
            // windowed frame reported before post-open zoom_window()/toggle_fullscreen() settles.
            if self.awaiting_initial_mode
                && self.last_windowed_bounds.matches_rect(
                    snapshot.x,
                    snapshot.y,
                    snapshot.width,
                    snapshot.height,
                )
            {
                return false;
            }
            self.awaiting_initial_mode = false;
            self.is_maximized = false;
            self.is_fullscreen = false;
            if snapshot.width >= MIN_WINDOW_WIDTH && snapshot.height >= MIN_WINDOW_HEIGHT {
                self.last_windowed_bounds = SavedWindowBounds {
                    x: snapshot.x,
                    y: snapshot.y,
                    width: snapshot.width,
                    height: snapshot.height,
                    maximized: false,
                };
            }
        }
        self.is_dirty()
    }

    pub fn to_saved_bounds(&self) -> SavedWindowBounds {
        self.last_windowed_bounds
            .with_maximized(self.is_maximized || self.is_fullscreen)
    }

    /// Returns the window mode to restore when recreating a detached **Main Window**
    /// within the same running session (preserving fullscreen, maximized, or windowed mode).
    pub const fn restore_mode(&self) -> StartupWindowMode {
        if self.is_fullscreen {
            StartupWindowMode::Fullscreen
        } else if self.is_maximized {
            StartupWindowMode::Maximized
        } else {
            StartupWindowMode::Windowed
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.last_persisted != Some(self.to_saved_bounds())
    }

    pub fn schedule_debounce(&mut self) -> u64 {
        self.debounce_token = self.debounce_token.wrapping_add(1);
        self.debounce_token
    }

    pub fn flush_token_to_path(&mut self, path: &Path, token: u64) -> Result<bool, String> {
        if token != self.debounce_token {
            return Ok(false);
        }
        self.write_if_dirty(path)
    }

    pub fn flush_to_path(&mut self, path: &Path) -> Result<bool, String> {
        // Invalidate any in-flight debounce timer since we are flushing synchronously now.
        self.debounce_token = self.debounce_token.wrapping_add(1);
        self.write_if_dirty(path)
    }

    fn write_if_dirty(&mut self, path: &Path) -> Result<bool, String> {
        let candidate = self.to_saved_bounds();
        if self.last_persisted == Some(candidate) {
            return Ok(false);
        }
        save_window_bounds(path, &candidate)?;
        self.last_persisted = Some(candidate);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chotamatter-bounds-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn bounds_info_roundtrips_without_fullscreen_or_touching_config_json() {
        let dir = temp_dir("roundtrip");
        let cfg_path = dir.join("config.json");
        let bounds_path = dir.join("bounds-info.json");
        let config_sentinel = r#"{"version":4,"servers":[]}"#;
        std::fs::write(&cfg_path, config_sentinel).expect("write config sentinel");

        assert_eq!(
            load_window_bounds(&bounds_path).expect("load missing"),
            None
        );

        let saved = SavedWindowBounds {
            x: 120,
            y: 80,
            width: 1400,
            height: 900,
            maximized: true,
        };
        save_window_bounds(&bounds_path, &saved).expect("save bounds");

        let raw = std::fs::read_to_string(&bounds_path).expect("read raw bounds");
        assert!(
            !raw.contains("fullscreen"),
            "bounds-info.json must not persist fullscreen: {raw}"
        );
        assert_eq!(
            load_window_bounds(&bounds_path).expect("load saved"),
            Some(saved)
        );
        assert_eq!(
            std::fs::read_to_string(&cfg_path).expect("read config sentinel"),
            config_sentinel,
            "bounds persistence must never touch config.json"
        );

        let legacy =
            r#"{"x":50,"y":60,"width":1024,"height":768,"maximized":false,"fullscreen":true}"#;
        std::fs::write(&bounds_path, legacy).expect("write legacy bounds");
        assert_eq!(
            load_window_bounds(&bounds_path).expect("load legacy"),
            Some(SavedWindowBounds {
                x: 50,
                y: 60,
                width: 1024,
                height: 768,
                maximized: false,
            })
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_monitor_validation_accepts_secondary_and_rejects_offscreen_or_undersized() {
        let primary = DisplayRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let left_secondary = DisplayRect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let displays = [primary, left_secondary];

        // Valid window on negative-coordinate secondary display.
        let on_left = SavedWindowBounds {
            x: -1600,
            y: 120,
            width: 1280,
            height: 800,
            maximized: false,
        };
        assert_eq!(validate_saved_bounds(on_left, &displays), Some(on_left));

        // Disconnected monitor: falls back to centered 1280x800 on displays[0].
        let offscreen = SavedWindowBounds {
            x: 2400,
            y: 100,
            width: 1280,
            height: 800,
            maximized: true,
        };
        let resolved_offscreen = resolve_startup_window(Some(offscreen), &displays, false, false);
        assert_eq!(
            resolved_offscreen,
            ResolvedStartupWindow {
                bounds: SavedWindowBounds {
                    x: 320,
                    y: 140,
                    width: 1280,
                    height: 800,
                    maximized: false,
                },
                mode: StartupWindowMode::Windowed,
                used_fallback: true,
            }
        );

        // Partially off-screen window is rejected.
        let partial = SavedWindowBounds {
            x: 1500,
            y: 100,
            width: 1280,
            height: 800,
            maximized: false,
        };
        assert_eq!(validate_saved_bounds(partial, &displays), None);

        // Undersized window (< 600x500) is rejected.
        let too_small = SavedWindowBounds {
            x: 100,
            y: 100,
            width: 599,
            height: 500,
            maximized: false,
        };
        assert_eq!(validate_saved_bounds(too_small, &displays), None);
        let too_short = SavedWindowBounds {
            x: 100,
            y: 100,
            width: 600,
            height: 499,
            maximized: false,
        };
        assert_eq!(validate_saved_bounds(too_short, &displays), None);

        // Exact min size is accepted.
        let exact_min = SavedWindowBounds {
            x: 100,
            y: 100,
            width: 600,
            height: 500,
            maximized: false,
        };
        assert_eq!(validate_saved_bounds(exact_min, &displays), Some(exact_min));

        // Overflowing coordinates are safely rejected.
        let huge = SavedWindowBounds {
            x: i32::MAX,
            y: 0,
            width: 1280,
            height: 800,
            maximized: false,
        };
        assert_eq!(validate_saved_bounds(huge, &displays), None);
    }

    #[test]
    fn tracker_preserves_last_windowed_bounds_across_maximize_and_fullscreen() {
        let initial = SavedWindowBounds {
            x: 100,
            y: 90,
            width: 1280,
            height: 800,
            maximized: false,
        };
        let mut tracker =
            MainWindowBoundsTracker::new(initial, StartupWindowMode::Windowed, Some(initial));

        // Resize while windowed updates last_windowed_bounds.
        assert!(tracker.observe(WindowBoundsSnapshot {
            x: 200,
            y: 150,
            width: 1100,
            height: 700,
            is_maximized: false,
            is_fullscreen: false,
        }));
        let windowed = SavedWindowBounds {
            x: 200,
            y: 150,
            width: 1100,
            height: 700,
            maximized: false,
        };
        assert_eq!(tracker.to_saved_bounds(), windowed);

        // Transient undersized frame must not corrupt last_windowed_bounds.
        tracker.observe(WindowBoundsSnapshot {
            x: 200,
            y: 150,
            width: 100,
            height: 100,
            is_maximized: false,
            is_fullscreen: false,
        });
        assert_eq!(tracker.last_windowed_bounds(), windowed);

        // Maximizing preserves last_windowed_bounds with maximized: true.
        assert!(tracker.observe(WindowBoundsSnapshot {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            is_maximized: true,
            is_fullscreen: false,
        }));
        assert_eq!(tracker.to_saved_bounds(), windowed.with_maximized(true));

        // Entering fullscreen while unmaximized also preserves last_windowed_bounds with maximized: true.
        tracker.observe(WindowBoundsSnapshot {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            is_maximized: false,
            is_fullscreen: true,
        });
        assert_eq!(tracker.to_saved_bounds(), windowed.with_maximized(true));

        // Restoring to windowed clears maximized flag.
        tracker.observe(WindowBoundsSnapshot {
            x: 220,
            y: 160,
            width: 1120,
            height: 720,
            is_maximized: false,
            is_fullscreen: false,
        });
        assert_eq!(
            tracker.to_saved_bounds(),
            SavedWindowBounds {
                x: 220,
                y: 160,
                width: 1120,
                height: 720,
                maximized: false,
            }
        );
    }

    #[test]
    fn tracker_keeps_startup_mode_until_compositor_applies_or_user_resizes() {
        let initial = SavedWindowBounds {
            x: 200,
            y: 120,
            width: 1280,
            height: 800,
            maximized: true,
        };
        let mut tracker =
            MainWindowBoundsTracker::new(initial, StartupWindowMode::Maximized, Some(initial));

        // Pre-configure windowed frame matching startup rect is ignored.
        assert!(!tracker.observe(WindowBoundsSnapshot {
            x: 200,
            y: 120,
            width: 1280,
            height: 800,
            is_maximized: false,
            is_fullscreen: false,
        }));
        assert_eq!(tracker.to_saved_bounds(), initial);

        // User resizing away clears awaiting_initial_mode (e.g. tiling WM refused maximize).
        assert!(tracker.observe(WindowBoundsSnapshot {
            x: 0,
            y: 0,
            width: 960,
            height: 1080,
            is_maximized: false,
            is_fullscreen: false,
        }));
        assert_eq!(
            tracker.to_saved_bounds(),
            SavedWindowBounds {
                x: 0,
                y: 0,
                width: 960,
                height: 1080,
                maximized: false,
            }
        );
    }

    #[test]
    fn tracker_debounce_skips_stale_tokens_and_sync_flush_cancels_pending_timer() {
        let dir = temp_dir("debounce");
        let path = dir.join("bounds-info.json");
        let initial = SavedWindowBounds {
            x: 100,
            y: 100,
            width: 1280,
            height: 800,
            maximized: false,
        };
        let mut tracker = MainWindowBoundsTracker::new(initial, StartupWindowMode::Windowed, None);

        assert!(tracker.observe(WindowBoundsSnapshot {
            x: 140,
            y: 120,
            width: 1280,
            height: 800,
            is_maximized: false,
            is_fullscreen: false,
        }));
        let stale_token = tracker.schedule_debounce();

        assert!(tracker.observe(WindowBoundsSnapshot {
            x: 180,
            y: 160,
            width: 1300,
            height: 820,
            is_maximized: false,
            is_fullscreen: false,
        }));
        let latest_token = tracker.schedule_debounce();

        // Stale debounce timer does nothing.
        assert!(
            !tracker
                .flush_token_to_path(&path, stale_token)
                .expect("stale")
        );
        assert!(!path.exists());

        // Latest debounce timer persists latest bounds.
        assert!(
            tracker
                .flush_token_to_path(&path, latest_token)
                .expect("latest")
        );
        let expected_first = SavedWindowBounds {
            x: 180,
            y: 160,
            width: 1300,
            height: 820,
            maximized: false,
        };
        assert_eq!(
            load_window_bounds(&path).expect("load"),
            Some(expected_first)
        );

        // Second flush without changes is a no-op.
        assert!(!tracker.flush_to_path(&path).expect("noop flush"));

        // Sync flush writes immediately and invalidates any pending token.
        assert!(tracker.observe(WindowBoundsSnapshot {
            x: 200,
            y: 180,
            width: 1320,
            height: 840,
            is_maximized: false,
            is_fullscreen: false,
        }));
        let pending_token = tracker.schedule_debounce();
        assert!(tracker.flush_to_path(&path).expect("sync flush"));
        assert!(
            !tracker
                .flush_token_to_path(&path, pending_token)
                .expect("canceled")
        );
        assert_eq!(
            load_window_bounds(&path).expect("load after sync"),
            Some(SavedWindowBounds {
                x: 200,
                y: 180,
                width: 1320,
                height: 840,
                maximized: false,
            })
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fullscreen_startup_precedence_post_open_guard_and_shortcut_rules() {
        let displays = [DisplayRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }];
        let saved_windowed = SavedWindowBounds {
            x: 100,
            y: 100,
            width: 1280,
            height: 800,
            maximized: false,
        };
        let saved_maximized = saved_windowed.with_maximized(true);

        // CLI -f/--fullscreen beats start_in_fullscreen = false.
        assert_eq!(
            resolve_startup_window(Some(saved_windowed), &displays, true, false).mode,
            StartupWindowMode::Fullscreen
        );
        // start_in_fullscreen = true enters fullscreen even without CLI flag.
        assert_eq!(
            resolve_startup_window(Some(saved_windowed), &displays, false, true).mode,
            StartupWindowMode::Fullscreen
        );
        // Neither flag set restores maximized or windowed, never fullscreen.
        assert_eq!(
            resolve_startup_window(Some(saved_maximized), &displays, false, false).mode,
            StartupWindowMode::Maximized
        );
        assert_eq!(
            resolve_startup_window(Some(saved_windowed), &displays, false, false).mode,
            StartupWindowMode::Windowed
        );

        // Post-open guards only trigger when not already in the target state.
        assert_eq!(
            should_apply_post_open_mode(StartupWindowMode::Windowed, false, false),
            None
        );
        assert_eq!(
            should_apply_post_open_mode(StartupWindowMode::Maximized, false, false),
            Some(PostOpenWindowAction::Maximize)
        );
        assert_eq!(
            should_apply_post_open_mode(StartupWindowMode::Maximized, true, false),
            None
        );
        assert_eq!(
            should_apply_post_open_mode(StartupWindowMode::Fullscreen, false, false),
            Some(PostOpenWindowAction::Fullscreen)
        );
        assert_eq!(
            should_apply_post_open_mode(StartupWindowMode::Fullscreen, false, true),
            None
        );
    }

    #[test]
    fn restore_mode_preserves_windowed_maximized_and_fullscreen_within_session() {
        let initial = SavedWindowBounds {
            x: 100,
            y: 120,
            width: 1280,
            height: 800,
            maximized: false,
        };
        let mut tracker =
            MainWindowBoundsTracker::new(initial, StartupWindowMode::Windowed, Some(initial));
        assert_eq!(tracker.restore_mode(), StartupWindowMode::Windowed);

        tracker.observe(WindowBoundsSnapshot {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            is_maximized: true,
            is_fullscreen: false,
        });
        assert_eq!(tracker.restore_mode(), StartupWindowMode::Maximized);

        tracker.observe(WindowBoundsSnapshot {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            is_maximized: false,
            is_fullscreen: true,
        });
        assert_eq!(tracker.restore_mode(), StartupWindowMode::Fullscreen);

        tracker.observe(WindowBoundsSnapshot {
            x: 140,
            y: 160,
            width: 1100,
            height: 700,
            is_maximized: false,
            is_fullscreen: false,
        });
        assert_eq!(tracker.restore_mode(), StartupWindowMode::Windowed);
    }
}
