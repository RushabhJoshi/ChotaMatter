use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::assets::{AllAssets, IconName as AssetIconName};
use gpui_kit::{
    AnyElement, App, AssetSource as _, Hsla, Image, IntoElement as _, ObjectFit,
    ParentElement as _, RenderImage, Rgba, Styled as _, StyledImage as _, SvgRenderer, div, img,
};

use crate::zoom::rem;

thread_local! {
    static ICON_CACHE: RefCell<HashMap<(AssetIconName, u32, bool), Arc<RenderImage>>> =
        RefCell::new(HashMap::new());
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
    let mut out = svg_xml.replace("currentColor", &hex);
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
}
