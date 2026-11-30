//! Visual tokens taken from the owner's mockups (Home.svg, In Game.svg):
//! black window, a #0A0A0A surface with a 12 px radius and a 14 % white
//! border, #EDEDED / #A1A1A1 text, Geist type.

use std::sync::Arc;

use eframe::egui::{
    self, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};

pub mod color {
    use eframe::egui::Color32;

    /// Window background and top bar.
    pub const BG: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
    /// Main panel.
    pub const SURFACE: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x0A);
    /// Floating panels over the canvas: SURFACE at 73 % opacity.
    pub const SURFACE_FLOAT: Color32 = Color32::from_rgba_premultiplied(7, 7, 7, 186);
    /// Cards: white at 6 % over SURFACE.
    pub const CARD: Color32 = Color32::from_rgba_premultiplied(15, 15, 15, 15);
    /// Hovered card or button background: white at 10 %.
    pub const HOVER: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 26);
    /// Hairline borders: white at 14 %.
    pub const BORDER: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);
    /// Hovered border: white at 28 %.
    pub const BORDER_STRONG: Color32 = Color32::from_rgba_premultiplied(71, 71, 71, 71);
    /// Primary text and the primary button fill.
    pub const TEXT: Color32 = Color32::from_rgb(0xED, 0xED, 0xED);
    /// Secondary text.
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xA1, 0xA1, 0xA1);
    /// Primary button fill when hovered.
    pub const TEXT_PRESSED: Color32 = Color32::from_rgb(0xCC, 0xCC, 0xCC);
    /// Text on the primary button.
    pub const ON_PRIMARY: Color32 = SURFACE;
    /// Empty cover image.
    pub const PLACEHOLDER: Color32 = Color32::from_rgb(0xD9, 0xD9, 0xD9);
    /// Error text.
    pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x6B);
    /// Online dot, success states.
    pub const SUCCESS: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
    /// Canvas grid lines: white at 7 %.
    pub const GRID: Color32 = Color32::from_rgba_premultiplied(18, 18, 18, 18);
}

pub mod size {
    /// Height of the top bar.
    pub const TOP_BAR: f32 = 44.0;
    /// Gap between the window edge and the main panel, and inside it.
    pub const GUTTER: f32 = 10.0;
    pub const PANEL_RADIUS: u8 = 12;
    pub const CARD: f32 = 200.0;
    pub const CARD_RADIUS: u8 = 6;
    pub const PILL_HEIGHT: f32 = 48.0;
    pub const TOOLBAR_HEIGHT: f32 = 39.0;
    pub const TOOLBAR_MIN_WIDTH: f32 = 408.0;
}

/// Font families beyond egui's built-in two.
pub mod family {
    pub const MEDIUM: &str = "geist-medium";
    pub const SEMIBOLD: &str = "geist-semibold";
}

/// Text style for the product name in the top bar.
pub fn logo_font() -> FontId {
    FontId::new(24.0, FontFamily::Proportional)
}

/// Text style for primary buttons.
pub fn button_font() -> FontId {
    FontId::new(16.0, FontFamily::Name(family::MEDIUM.into()))
}

/// Applies fonts and visuals to the context.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    // Ctrl+= and Ctrl+- zoom the map, not the whole window.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (
                TextStyle::Small,
                FontId::new(12.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(14.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Heading,
                FontId::new(20.0, FontFamily::Name(family::SEMIBOLD.into())),
            ),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);

        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = color::BG;
        v.window_fill = color::SURFACE;
        v.window_stroke = Stroke::new(1.0, color::BORDER);
        v.window_corner_radius = CornerRadius::same(size::PANEL_RADIUS);
        v.extreme_bg_color = color::BG;
        v.faint_bg_color = color::CARD;
        v.override_text_color = None;
        v.hyperlink_color = color::TEXT;
        v.selection.bg_fill = color::BORDER_STRONG;
        v.selection.stroke = Stroke::new(1.0, color::TEXT);

        let radius = CornerRadius::same(8);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = radius;
            w.bg_stroke = Stroke::new(1.0, color::BORDER);
            w.fg_stroke = Stroke::new(1.0, color::TEXT_MUTED);
            w.bg_fill = color::CARD;
            w.weak_bg_fill = color::CARD;
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_fill = color::SURFACE;
        v.widgets.noninteractive.weak_bg_fill = color::SURFACE;
        v.widgets.hovered.bg_fill = color::HOVER;
        v.widgets.hovered.weak_bg_fill = color::HOVER;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, color::BORDER_STRONG);
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, color::TEXT);
        v.widgets.active.bg_fill = color::HOVER;
        v.widgets.active.weak_bg_fill = color::HOVER;
        v.widgets.active.fg_stroke = Stroke::new(1.0, color::TEXT);
        v.widgets.open.fg_stroke = Stroke::new(1.0, color::TEXT);
    });
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("geist", include_bytes!("../assets/fonts/Geist-Regular.ttf"));
    add(
        family::MEDIUM,
        include_bytes!("../assets/fonts/Geist-Medium.ttf"),
    );
    add(
        family::SEMIBOLD,
        include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
    );
    add(
        "geist-mono",
        include_bytes!("../assets/fonts/GeistMono-Regular.ttf"),
    );

    // egui's bundled fonts stay as fallbacks for symbols Geist lacks.
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let with = |first: &str| {
        let mut list = vec![first.to_owned()];
        list.extend(fallbacks.iter().cloned());
        list
    };
    fonts
        .families
        .insert(FontFamily::Proportional, with("geist"));
    fonts.families.insert(
        FontFamily::Name(family::MEDIUM.into()),
        with(family::MEDIUM),
    );
    fonts.families.insert(
        FontFamily::Name(family::SEMIBOLD.into()),
        with(family::SEMIBOLD),
    );
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        mono.insert(0, "geist-mono".to_owned());
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Color32;

    #[test]
    fn every_family_starts_with_geist() {
        let fonts = fonts();
        let first = |f: FontFamily| fonts.families[&f][0].clone();
        assert_eq!(first(FontFamily::Proportional), "geist");
        assert_eq!(first(FontFamily::Monospace), "geist-mono");
        assert_eq!(
            first(FontFamily::Name(family::MEDIUM.into())),
            family::MEDIUM
        );
        assert_eq!(
            first(FontFamily::Name(family::SEMIBOLD.into())),
            family::SEMIBOLD
        );
    }

    #[test]
    fn translucent_tokens_are_premultiplied_white() {
        for c in [
            color::CARD,
            color::HOVER,
            color::BORDER,
            color::BORDER_STRONG,
            color::GRID,
        ] {
            assert_eq!(c.r(), c.a());
            assert_eq!(c, Color32::from_white_alpha(c.a()));
        }
    }
}
