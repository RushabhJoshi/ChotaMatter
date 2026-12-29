//! Pure-Rust RGBA renderer for the ChotaMatter **System Tray** emblem.
//!
//! Renders the ChotaMatter chat-bubble "C" with its 4-point spark (matching
//! `assets/branding/chotamatter-icon.jpg`) directly into straight-alpha RGBA8
//! buffers without requiring any PNG or ICO decoder crates.

// Public surface consumed by #67 and #68 once the headless shell wires tray/badges in.
#![allow(dead_code)]

use std::f32::consts::PI;

/// Visual status dot variant drawn on the **System Tray** icon.
///
/// Upstream `mattermost/desktop` reuses `Mention` for `sessionExpired` with a
/// distinct tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrayVisualState {
    Normal,
    Unread,
    Mention,
}

/// Color rendering variant for the **System Tray** emblem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrayIconVariant {
    /// Light (white) emblem intended for dark panels / taskbars.
    Light,
    /// Dark charcoal emblem intended for light panels / taskbars.
    Dark,
    /// Pure-black alpha mask for macOS menu-bar template rendering.
    Template,
}

/// Straight-alpha RGBA8 pixel buffer suitable for `tray_icon::Icon::from_rgba`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImageBuffer {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RgbaImageBuffer {
    pub fn to_tray_icon(&self) -> Result<tray_icon::Icon, tray_icon::BadIcon> {
        tray_icon::Icon::from_rgba(self.rgba.clone(), self.width, self.height)
    }
}

/// Material Red A400 (`#FF1744`), matching upstream mention badge overlays.
pub const MENTION_BADGE_RGBA: [u8; 4] = [0xFF, 0x17, 0x44, 0xFF];
/// Accent dot for unread state on dark taskbars (`Light` icon variant).
pub const UNREAD_BADGE_LIGHT_RGBA: [u8; 4] = [0x38, 0xBD, 0xF8, 0xFF];
/// Accent dot for unread state on light taskbars (`Dark` icon variant).
pub const UNREAD_BADGE_DARK_RGBA: [u8; 4] = [0x1D, 0x4E, 0xD8, 0xFF];

const EMBLEM_LIGHT_RGB: [u8; 3] = [0xFF, 0xFF, 0xFF];
const EMBLEM_DARK_RGB: [u8; 3] = [0x1C, 0x21, 0x28];
const EMBLEM_TEMPLATE_RGB: [u8; 3] = [0x00, 0x00, 0x00];

// ChotaMatter emblem geometry in normalized [0, 1] square coordinates (y-down).
const RING_CX: f32 = 0.455;
const RING_CY: f32 = 0.52;
const RING_OUTER_R: f32 = 0.375;
const RING_INNER_R: f32 = 0.215;

// Chat-bubble tail protruding down-left (~135°).
const TAIL_P0: (f32, f32) = (0.31, 0.78);
const TAIL_P1: (f32, f32) = (0.145, 0.595);
const TAIL_TIP: (f32, f32) = (0.095, 0.855);

// 4-point spark centered in the upper-right opening of the "C".
const SPARK_CX: f32 = 0.76;
const SPARK_CY: f32 = 0.25;
const SPARK_R: f32 = 0.18;
const SPARK_EXPONENT: f32 = 0.50;

// Upper-right wedge opening of the "C": from -66° (top-right diagonal cut) to 0° (flat horizontal).
const GAP_START_RAD: f32 = -66.0 * PI / 180.0;
const GAP_END_RAD: f32 = 0.0;

// Status indicator dot anchored bottom-right.
const BADGE_CX: f32 = 0.765;
const BADGE_CY: f32 = 0.765;

const SUPERSAMPLE_GRID: u32 = 4;

fn cross_2d(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    ax * by - ay * bx
}

fn point_in_triangle(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let d1 = cross_2d(px - b.0, py - b.1, a.0 - b.0, a.1 - b.1);
    let d2 = cross_2d(px - c.0, py - c.1, b.0 - c.0, b.1 - c.1);
    let d3 = cross_2d(px - a.0, py - a.1, c.0 - a.0, c.1 - a.1);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

fn hit_emblem(x: f32, y: f32) -> bool {
    let dx = x - RING_CX;
    let dy = y - RING_CY;
    let r = (dx * dx + dy * dy).sqrt();
    if (RING_INNER_R..=RING_OUTER_R).contains(&r) {
        let angle = dy.atan2(dx);
        let in_gap = angle > GAP_START_RAD && angle < GAP_END_RAD;
        if !in_gap {
            return true;
        }
    }

    if point_in_triangle(x, y, TAIL_P0, TAIL_P1, TAIL_TIP) {
        return true;
    }

    // Concave 4-point spark star using a superellipse astroid.
    let sdx = ((x - SPARK_CX).abs() / SPARK_R).min(2.0);
    let sdy = ((y - SPARK_CY).abs() / SPARK_R).min(2.0);
    if sdx <= 1.0 && sdy <= 1.0 && (sdx.powf(SPARK_EXPONENT) + sdy.powf(SPARK_EXPONENT)) <= 1.0 {
        return true;
    }

    false
}

struct BadgeGeometry {
    dot_r: f32,
    halo_r: f32,
    rgba: [u8; 4],
}

fn badge_geometry(variant: TrayIconVariant, state: TrayVisualState) -> Option<BadgeGeometry> {
    match state {
        TrayVisualState::Normal => None,
        TrayVisualState::Unread => Some(match variant {
            TrayIconVariant::Light => BadgeGeometry {
                dot_r: 0.155,
                halo_r: 0.215,
                rgba: UNREAD_BADGE_LIGHT_RGBA,
            },
            TrayIconVariant::Dark => BadgeGeometry {
                dot_r: 0.155,
                halo_r: 0.215,
                rgba: UNREAD_BADGE_DARK_RGBA,
            },
            TrayIconVariant::Template => BadgeGeometry {
                dot_r: 0.14,
                halo_r: 0.20,
                rgba: [0x00, 0x00, 0x00, 0xFF],
            },
        }),
        TrayVisualState::Mention => Some(match variant {
            TrayIconVariant::Light | TrayIconVariant::Dark => BadgeGeometry {
                dot_r: 0.205,
                halo_r: 0.265,
                rgba: MENTION_BADGE_RGBA,
            },
            TrayIconVariant::Template => BadgeGeometry {
                dot_r: 0.215,
                halo_r: 0.275,
                rgba: [0x00, 0x00, 0x00, 0xFF],
            },
        }),
    }
}

fn emblem_rgb(variant: TrayIconVariant) -> [u8; 3] {
    match variant {
        TrayIconVariant::Light => EMBLEM_LIGHT_RGB,
        TrayIconVariant::Dark => EMBLEM_DARK_RGB,
        TrayIconVariant::Template => EMBLEM_TEMPLATE_RGB,
    }
}

/// Renders a square `size × size` straight-alpha RGBA icon for the given variant and state.
///
/// Uses a `4×4` supersampling grid per pixel for crisp anti-aliased silhouettes at `16×16`
/// and `32×32`. In `Template` mode, RGB channels are always `(0, 0, 0)` and only alpha
/// carries the shape, matching AppKit template image expectations.
pub fn render_tray_icon(
    size: u32,
    variant: TrayIconVariant,
    state: TrayVisualState,
) -> RgbaImageBuffer {
    let dim = size.max(1);
    let mut rgba = vec![0u8; (dim as usize) * (dim as usize) * 4];
    let fg = emblem_rgb(variant);
    let badge = badge_geometry(variant, state);
    let inv_size = 1.0 / (dim as f32);
    let inv_grid = 1.0 / (SUPERSAMPLE_GRID as f32);
    let total_samples = (SUPERSAMPLE_GRID * SUPERSAMPLE_GRID) as f32;

    for py in 0..dim {
        for px in 0..dim {
            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_a = 0.0f32;

            for sy in 0..SUPERSAMPLE_GRID {
                let fy = (py as f32 + (sy as f32 + 0.5) * inv_grid) * inv_size;
                for sx in 0..SUPERSAMPLE_GRID {
                    let fx = (px as f32 + (sx as f32 + 0.5) * inv_grid) * inv_size;

                    let sample = if let Some(ref b) = badge {
                        let bdx = fx - BADGE_CX;
                        let bdy = fy - BADGE_CY;
                        let dist = (bdx * bdx + bdy * bdy).sqrt();
                        if dist <= b.dot_r {
                            Some([b.rgba[0], b.rgba[1], b.rgba[2]])
                        } else if dist <= b.halo_r {
                            None // Transparent knockout ring separates badge dot from emblem.
                        } else if hit_emblem(fx, fy) {
                            Some(fg)
                        } else {
                            None
                        }
                    } else if hit_emblem(fx, fy) {
                        Some(fg)
                    } else {
                        None
                    };

                    if let Some([r, g, b]) = sample {
                        sum_r += r as f32;
                        sum_g += g as f32;
                        sum_b += b as f32;
                        sum_a += 1.0;
                    }
                }
            }

            let idx = ((py * dim + px) as usize) * 4;
            if sum_a > 0.0 {
                // Convert back to straight (unpremultiplied) RGBA8.
                let alpha = ((sum_a / total_samples) * 255.0).round().clamp(0.0, 255.0) as u8;
                rgba[idx] = (sum_r / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (sum_g / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (sum_b / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = alpha;
            }
        }
    }

    RgbaImageBuffer {
        width: dim,
        height: dim,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [u32; 2] = [16, 32];
    const VARIANTS: [TrayIconVariant; 3] = [
        TrayIconVariant::Light,
        TrayIconVariant::Dark,
        TrayIconVariant::Template,
    ];
    const STATES: [TrayVisualState; 3] = [
        TrayVisualState::Normal,
        TrayVisualState::Unread,
        TrayVisualState::Mention,
    ];

    fn pixel(buf: &RgbaImageBuffer, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * buf.width + x) as usize) * 4;
        [
            buf.rgba[i],
            buf.rgba[i + 1],
            buf.rgba[i + 2],
            buf.rgba[i + 3],
        ]
    }

    #[test]
    fn renders_exact_dimensions_transparent_corners_and_deterministic_bytes() {
        for size in SIZES {
            for variant in VARIANTS {
                for state in STATES {
                    let first = render_tray_icon(size, variant, state);
                    let second = render_tray_icon(size, variant, state);
                    assert_eq!(first, second, "render must be deterministic");
                    assert_eq!(first.width, size);
                    assert_eq!(first.height, size);
                    assert_eq!(first.rgba.len(), (size * size * 4) as usize);

                    // Top-left and top-right corners outside the emblem must stay transparent.
                    assert_eq!(pixel(&first, 0, 0)[3], 0);
                    assert_eq!(pixel(&first, size - 1, 0)[3], 0);

                    // Must contain substantial opaque emblem pixels (C ring + spark).
                    let opaque_count = first.rgba.chunks_exact(4).filter(|p| p[3] == 255).count();
                    assert!(
                        opaque_count >= (size as usize),
                        "expected visible emblem pixels for {size}px {variant:?} {state:?}"
                    );

                    // Must convert cleanly into tray_icon::Icon.
                    first
                        .to_tray_icon()
                        .expect("RGBA buffer converts to tray_icon::Icon");
                }
            }
        }
    }

    #[test]
    fn spark_and_chat_bubble_tail_are_rendered_in_expected_quadrants() {
        let buf = render_tray_icon(32, TrayIconVariant::Light, TrayVisualState::Normal);

        // Upper-right spark center (0.76, 0.25) -> pixel (24, 8) must be opaque white.
        assert_eq!(pixel(&buf, 24, 8), [255, 255, 255, 255]);

        // Inside the C hole (0.455, 0.52) -> pixel (14, 16) must be transparent.
        assert_eq!(pixel(&buf, 14, 16)[3], 0);

        // Bottom-left tail tip region around (0.125, 0.80) -> pixel (4, 25) must be visible.
        assert!(
            pixel(&buf, 4, 25)[3] > 128,
            "chat-bubble tail must be visible"
        );

        // Bottom-right corner has no badge in Normal state.
        assert_eq!(pixel(&buf, 24, 24)[3], 0);
    }

    #[test]
    fn light_dark_and_template_variants_are_distinct_and_template_is_pure_alpha() {
        for size in SIZES {
            for state in STATES {
                let light = render_tray_icon(size, TrayIconVariant::Light, state);
                let dark = render_tray_icon(size, TrayIconVariant::Dark, state);
                let template = render_tray_icon(size, TrayIconVariant::Template, state);

                assert_ne!(light.rgba, dark.rgba);
                assert_ne!(light.rgba, template.rgba);
                assert_ne!(dark.rgba, template.rgba);

                for px in template.rgba.chunks_exact(4) {
                    assert_eq!(
                        &px[..3],
                        &[0, 0, 0],
                        "template icons must carry shape strictly in alpha channel"
                    );
                }
            }
        }
    }

    #[test]
    fn normal_unread_and_mention_states_are_distinct_with_red_mention_dot() {
        for size in SIZES {
            for variant in VARIANTS {
                let normal = render_tray_icon(size, variant, TrayVisualState::Normal);
                let unread = render_tray_icon(size, variant, TrayVisualState::Unread);
                let mention = render_tray_icon(size, variant, TrayVisualState::Mention);

                assert_ne!(normal.rgba, unread.rgba);
                assert_ne!(unread.rgba, mention.rgba);
                assert_ne!(normal.rgba, mention.rgba);

                let has_mention_red = mention
                    .rgba
                    .chunks_exact(4)
                    .any(|p| p == MENTION_BADGE_RGBA);
                let unread_has_red = unread.rgba.chunks_exact(4).any(|p| p == MENTION_BADGE_RGBA);

                match variant {
                    TrayIconVariant::Light | TrayIconVariant::Dark => {
                        assert!(
                            has_mention_red,
                            "mention icon must include #FF1744 pixels for {size}px {variant:?}"
                        );
                        assert!(!unread_has_red, "unread icon must not use #FF1744");
                    }
                    TrayIconVariant::Template => {
                        // Template mode distinguishes Mention via a larger alpha dot than Unread.
                        let unread_alpha_sum: u32 =
                            unread.rgba.chunks_exact(4).map(|p| p[3] as u32).sum();
                        let mention_alpha_sum: u32 =
                            mention.rgba.chunks_exact(4).map(|p| p[3] as u32).sum();
                        assert!(mention_alpha_sum > unread_alpha_sum);
                    }
                }
            }
        }
    }
}
