use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::{AllAssets, IconName as AssetIconName};
use gpui_kit::component::{ActiveTheme as _, TITLE_BAR_HEIGHT};
use gpui_kit::{
    AnyElement, App, AssetSource as _, Decorations, Hsla, Image, InteractiveElement as _,
    IntoElement as _, MouseButton, ObjectFit, ParentElement as _, RenderImage, Rgba,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, SvgRenderer, Window,
    WindowButton, WindowButtonLayout, WindowControlArea, div, img, px,
};

use crate::tray_icons::render_app_icon;
use crate::zoom::rem;

const CHOTAMATTER_LOGO_JPEG: &[u8] = include_bytes!("../assets/branding/chotamatter-logo.jpg");

thread_local! {
    static ICON_CACHE: RefCell<HashMap<(AssetIconName, u32, bool), Arc<RenderImage>>> =
        RefCell::new(HashMap::new());
    static APP_EMBLEM_CACHE: RefCell<Option<Arc<RenderImage>>> = const { RefCell::new(None) };
    static APP_LOGO_CACHE: RefCell<Option<Arc<RenderImage>>> = const { RefCell::new(None) };
    static WINDOW_ICON_CACHE: RefCell<Option<Arc<image::RgbaImage>>> = const { RefCell::new(None) };
}

fn channel_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn rgba_key(color: Rgba) -> u32 {
    let r = channel_u8(color.r) as u32;
    let g = channel_u8(color.g) as u32;
    let b = channel_u8(color.b) as u32;
    let a = channel_u8(color.a) as u32;
    (r << 24) | (g << 16) | (b << 8) | a
}

pub(crate) fn tint_svg_xml(svg_xml: &str, color: Rgba, filled: bool) -> String {
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        channel_u8(color.r),
        channel_u8(color.g),
        channel_u8(color.b)
    );
    let mut out = svg_xml
        .replace("currentColor", &hex)
        .replace(r##"fill="#000000""##, &format!(r#"fill="{hex}""#))
        .replace(r##"fill="#000""##, &format!(r#"fill="{hex}""#))
        .replace(r##"stroke="#000000""##, &format!(r#"stroke="{hex}""#))
        .replace(r##"stroke="#000""##, &format!(r#"stroke="{hex}""#));
    if filled {
        out = out.replace("fill=\"none\"", &format!("fill=\"{hex}\""));
    }
    if color.a < 0.999 {
        let alpha = format!("{:.3}", color.a.clamp(0.0, 1.0));
        out = out.replacen("<svg", &format!("<svg opacity=\"{alpha}\""), 1);
    }
    out
}

pub(crate) fn render_icon_image(
    name: AssetIconName,
    color: Hsla,
    filled: bool,
    renderer: &SvgRenderer,
) -> Option<Arc<RenderImage>> {
    let rgb = color.to_rgb();
    let key = (name, rgba_key(rgb), filled);

    if let Some(cached) = ICON_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return Some(cached);
    }

    let raw = AllAssets.load(&name.path()).ok().flatten()?;
    let svg_str = std::str::from_utf8(&raw).ok()?;
    let tinted = tint_svg_xml(svg_str, rgb, filled);
    let image = renderer.render_single_frame(tinted.as_bytes(), 1.0).ok()?;

    ICON_CACHE.with(|cache| {
        cache.borrow_mut().insert(key, image.clone());
    });

    Some(image)
}

pub fn icon(name: AssetIconName, size_px: f32, color: impl Into<Hsla>, cx: &App) -> AnyElement {
    icon_filled(name, size_px, color, false, cx)
}

pub fn icon_filled(
    name: AssetIconName,
    size_px: f32,
    color: impl Into<Hsla>,
    filled: bool,
    cx: &App,
) -> AnyElement {
    let renderer = cx.svg_renderer();
    match render_icon_image(name, color.into(), filled, &renderer) {
        Some(image) => img(image)
            .size(rem(size_px))
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
            .into_any_element(),
        None => div().size(rem(size_px)).flex_shrink_0().into_any_element(),
    }
}

pub fn icon_px(name: AssetIconName, size_px: f32, color: impl Into<Hsla>, cx: &App) -> AnyElement {
    let renderer = cx.svg_renderer();
    match render_icon_image(name, color.into(), false, &renderer) {
        Some(image) => img(image)
            .size(px(size_px))
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
            .into_any_element(),
        None => div().size(px(size_px)).flex_shrink_0().into_any_element(),
    }
}

/// Returns the cached `64×64` straight-RGBA ChotaMatter icon for `WindowOptions::icon` (X11).
pub fn window_icon() -> Option<Arc<image::RgbaImage>> {
    WINDOW_ICON_CACHE.with(|cache| {
        if let Some(existing) = cache.borrow().clone() {
            return Some(existing);
        }
        let buf = render_app_icon(64);
        let rgba = image::RgbaImage::from_raw(buf.width, buf.height, buf.rgba)?;
        let arc = Arc::new(rgba);
        *cache.borrow_mut() = Some(arc.clone());
        Some(arc)
    })
}

fn app_emblem_image() -> Option<Arc<RenderImage>> {
    APP_EMBLEM_CACHE.with(|cache| {
        if let Some(existing) = cache.borrow().clone() {
            return Some(existing);
        }
        let buf = render_app_icon(128);
        let mut bgra = buf.rgba;
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let img = image::RgbaImage::from_raw(buf.width, buf.height, bgra)?;
        let render_img = Arc::new(RenderImage::new(vec![image::Frame::new(img)]));
        *cache.borrow_mut() = Some(render_img.clone());
        Some(render_img)
    })
}

fn app_logo_image(renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    APP_LOGO_CACHE.with(|cache| {
        if let Some(existing) = cache.borrow().clone() {
            return Some(existing);
        }
        let decoded = gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Jpeg,
            CHOTAMATTER_LOGO_JPEG.to_vec(),
        )
        .to_image_data(renderer.clone())
        .ok()?;
        *cache.borrow_mut() = Some(decoded.clone());
        Some(decoded)
    })
}

/// Renders the rounded blue ChotaMatter emblem at `size_px` (zoom-scaled via `rem`).
pub fn app_emblem(size_px: f32) -> AnyElement {
    match app_emblem_image() {
        Some(image) => img(image)
            .size(rem(size_px))
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
            .into_any_element(),
        None => div().size(rem(size_px)).flex_shrink_0().into_any_element(),
    }
}

/// Renders the embedded ChotaMatter logo banner (`assets/branding/chotamatter-logo.jpg`).
pub fn app_logo_banner(height_px: f32, cx: &App) -> AnyElement {
    let renderer = cx.svg_renderer();
    match app_logo_image(&renderer) {
        Some(image) => div()
            .w_full()
            .h(rem(height_px))
            .rounded(cx.theme().radius)
            .overflow_hidden()
            .child(img(image).size_full().object_fit(ObjectFit::Cover))
            .into_any_element(),
        None => div().h(rem(height_px)).into_any_element(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowControlSide {
    Left,
    Right,
}

fn window_control_asset(button: WindowButton, is_maximized: bool) -> AssetIconName {
    match button {
        WindowButton::Minimize => AssetIconName::WindowMinimize,
        WindowButton::Maximize if is_maximized => AssetIconName::WindowRestore,
        WindowButton::Maximize => AssetIconName::WindowMaximize,
        WindowButton::Close => AssetIconName::WindowClose,
    }
}

fn window_control_area(button: WindowButton) -> WindowControlArea {
    match button {
        WindowButton::Minimize => WindowControlArea::Min,
        WindowButton::Maximize => WindowControlArea::Max,
        WindowButton::Close => WindowControlArea::Close,
    }
}

fn visible_window_buttons(side: WindowControlSide, window: &Window, cx: &App) -> Vec<WindowButton> {
    if cfg!(target_os = "macos") || cfg!(target_family = "wasm") {
        let _ = (side, window, cx);
        return Vec::new();
    }

    #[cfg(target_os = "linux")]
    let raw_buttons = {
        if !matches!(window.window_decorations(), Decorations::Client { .. }) {
            let _ = (side, cx);
            return Vec::new();
        }
        let layout = cx
            .button_layout()
            .unwrap_or_else(WindowButtonLayout::linux_default);
        match side {
            WindowControlSide::Left => layout.left,
            WindowControlSide::Right => layout.right,
        }
    };

    #[cfg(not(target_os = "linux"))]
    let raw_buttons = {
        let _ = Decorations::Client {
            corner_radii: Default::default(),
        };
        let _ = WindowButtonLayout::linux_default;
        let _ = cx;
        match side {
            WindowControlSide::Left => return Vec::new(),
            WindowControlSide::Right => [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ],
        }
    };

    let supported = window.window_controls();
    raw_buttons
        .into_iter()
        .flatten()
        .filter(|button| match button {
            WindowButton::Minimize => supported.minimize,
            WindowButton::Maximize => supported.maximize,
            WindowButton::Close => true,
        })
        .collect()
}

/// Returns the number of visible OS window-control buttons rendered on `side`.
pub fn window_control_count(side: WindowControlSide, window: &Window, cx: &App) -> usize {
    visible_window_buttons(side, window, cx).len()
}

/// Renders rasterized OS-aware window controls for the fixed-`px` title bar.
///
/// `gpui_component::TitleBar`'s built-in `WindowControls` draws `gpui::svg()`
/// icons directly, which render as solid black boxes on `gpui-fast 0.1.23`
/// Linux and do not re-tint `window-*.svg`'s hardcoded `fill="#000000"`.
pub fn render_window_controls(
    side: WindowControlSide,
    id_prefix: &'static str,
    window: &Window,
    cx: &App,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let buttons = visible_window_buttons(side, window, cx);
    if buttons.is_empty() {
        let _ = (id_prefix, on_close);
        return div().into_any_element();
    }

    let is_windows = cfg!(target_os = "windows");
    let is_linux = cfg!(target_os = "linux");
    let is_maximized = window.is_maximized();
    let fg = cx.theme().foreground;
    let secondary_hover = cx.theme().secondary_hover;
    let secondary_active = cx.theme().secondary_active;
    let close_hover = if cx.theme().is_dark() {
        cx.theme().danger
    } else {
        cx.theme().danger.opacity(0.18)
    };
    let close_active = if cx.theme().is_dark() {
        cx.theme().danger_active
    } else {
        cx.theme().danger.opacity(0.28)
    };
    let on_close = Rc::new(on_close);

    let mut row = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .h_full()
        .items_center();
    for (ix, button) in buttons.into_iter().enumerate() {
        let asset_name = window_control_asset(button, is_maximized);
        let is_close = matches!(button, WindowButton::Close);
        let hover_bg = if is_close {
            close_hover
        } else {
            secondary_hover
        };
        let active_bg = if is_close {
            close_active
        } else {
            secondary_active
        };
        let on_close = on_close.clone();

        let mut btn = div()
            .id((id_prefix, ix))
            .flex()
            .flex_shrink_0()
            .w(TITLE_BAR_HEIGHT)
            .h_full()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(active_bg))
            .child(icon_px(asset_name, 12., fg, cx));

        if is_windows {
            btn = btn.window_control_area(window_control_area(button));
        }

        if is_linux {
            btn = btn
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    match button {
                        WindowButton::Minimize => window.minimize_window(),
                        WindowButton::Maximize => window.zoom_window(),
                        WindowButton::Close => on_close(window, cx),
                    }
                });
        }

        row = row.child(btn);
    }

    row.into_any_element()
}

pub(crate) fn render_avatar_image(image: Arc<Image>) -> AnyElement {
    div()
        .size_full()
        .rounded_full()
        .overflow_hidden()
        .child(
            img(image)
                .size_full()
                .rounded_full()
                .object_fit(ObjectFit::Cover),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::rgb;

    #[test]
    fn tint_svg_xml_replaces_current_color_opacity_and_fill() {
        let sample = r#"<svg width="24" height="24" fill="none" stroke="currentColor"><path d="M0 0"/></svg>"#;
        let tinted = tint_svg_xml(
            sample,
            Rgba {
                r: 1.0,
                g: 0.5,
                b: 0.0,
                a: 0.5,
            },
            true,
        );
        assert!(tinted.contains(r##"stroke="#ff8000""##));
        assert!(tinted.contains(r##"fill="#ff8000""##));
        assert!(tinted.contains(r#"opacity="0.500""#));
    }

    #[test]
    fn rasterized_globe_icon_has_transparent_corners_and_opaque_strokes() {
        let renderer = SvgRenderer::new(Arc::new(AllAssets));
        let image = render_icon_image(AssetIconName::Globe, rgb(0xffffff).into(), false, &renderer)
            .expect("globe icon should rasterize");

        let bytes = image.as_bytes(0).expect("frame 0 bytes");
        assert!(bytes.len() >= 4);
        // Corner pixel (0, 0) must be transparent (not a solid square).
        assert_eq!(bytes[3], 0);
        // At least some stroke pixels must be non-transparent.
        assert!(bytes.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
    }

    #[test]
    fn rasterized_popout_and_action_icons_have_transparent_corners_and_opaque_strokes() {
        let renderer = SvgRenderer::new(Arc::new(AllAssets));
        let icons = [
            AssetIconName::ExternalLink,
            AssetIconName::MessageSquare,
            AssetIconName::Search,
            AssetIconName::AtSign,
            AssetIconName::Bookmark,
            AssetIconName::RefreshCw,
            AssetIconName::SendHorizontal,
            AssetIconName::X,
            AssetIconName::CornerDownRight,
            AssetIconName::EllipsisVertical,
        ];
        for name in icons {
            let image = render_icon_image(name, rgb(0xffffff).into(), false, &renderer)
                .unwrap_or_else(|| panic!("{name:?} should rasterize"));
            let bytes = image.as_bytes(0).expect("frame 0 bytes");
            assert!(bytes.len() >= 4, "{name:?} frame 0 should be non-empty");
            assert_eq!(bytes[3], 0, "{name:?} corner pixel must be transparent");
            assert!(
                bytes.as_chunks::<4>().0.iter().any(|px| px[3] > 0),
                "{name:?} must contain opaque stroke pixels"
            );
        }
    }

    #[test]
    fn tint_svg_xml_replaces_hardcoded_black_fills() {
        let sample = r##"<svg width="24" height="24"><g fill="#000000"><path d="M0 0"/></g><g fill="#000"><path d="M1 1"/></g></svg>"##;
        let tinted = tint_svg_xml(
            sample,
            Rgba {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            },
            false,
        );
        assert!(!tinted.contains(r##"fill="#000000""##));
        assert!(!tinted.contains(r##"fill="#000""##));
        assert_eq!(tinted.matches(r##"fill="#ffffff""##).count(), 2);
    }

    #[test]
    fn rasterized_window_control_icons_have_transparent_corners_and_tinted_pixels() {
        let renderer = SvgRenderer::new(Arc::new(AllAssets));
        let icons = [
            AssetIconName::WindowMinimize,
            AssetIconName::WindowMaximize,
            AssetIconName::WindowRestore,
            AssetIconName::WindowClose,
        ];
        for name in icons {
            let image = render_icon_image(name, rgb(0xffffff).into(), false, &renderer)
                .unwrap_or_else(|| panic!("{name:?} should rasterize"));
            let bytes = image.as_bytes(0).expect("frame 0 bytes");
            assert!(bytes.len() >= 4, "{name:?} frame 0 should be non-empty");
            assert_eq!(bytes[3], 0, "{name:?} corner pixel must be transparent");
            let opaque: Vec<&[u8]> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 0)
                .map(|px| px.as_slice())
                .collect();
            assert!(!opaque.is_empty(), "{name:?} must contain opaque pixels");
            assert!(
                opaque
                    .iter()
                    .any(|px| px[0] > 200 && px[1] > 200 && px[2] > 200),
                "{name:?} opaque pixels should be tinted bright when requested white"
            );
        }
    }
}
