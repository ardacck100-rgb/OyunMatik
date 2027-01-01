//! Renkler, yazı tipleri ve ortak düğmeler.

use std::sync::Arc;

use eframe::egui::{
    self, Atom, Button, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Margin, Response, RichText, Stroke, TextStyle, Theme, Ui, Visuals, vec2,
};

pub const SHELF: Color32 = Color32::from_rgb(0x17, 0x28, 0x2E);
pub const SIDE: Color32 = Color32::from_rgb(0x10, 0x1E, 0x23);
pub const SURFACE: Color32 = Color32::from_rgb(0x26, 0x3E, 0x46);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x32, 0x4F, 0x59);
pub const LINE: Color32 = Color32::from_rgb(0x3B, 0x59, 0x63);
pub const TEXT: Color32 = Color32::from_rgb(0xEA, 0xF1, 0xF0);
pub const MUTED: Color32 = Color32::from_rgb(0x9F, 0xB6, 0xB9);
/// Yalnızca ekrandaki ana eylem ve seçim için kullanılır.
pub const AMBER: Color32 = Color32::from_rgb(0xF2, 0xB6, 0x32);
pub const ON_AMBER: Color32 = Color32::from_rgb(0x22, 0x1A, 0x05);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x9B, 0x85);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (family, name, bytes) in [
        (
            FontFamily::Proportional,
            "barlow",
            &include_bytes!("../../assets/fonts/Barlow-Regular.ttf")[..],
        ),
        (
            FontFamily::Name("bold".into()),
            "barlow-semibold",
            &include_bytes!("../../assets/fonts/Barlow-SemiBold.ttf")[..],
        ),
        (
            FontFamily::Name("display".into()),
            "barlow-condensed",
            &include_bytes!("../../assets/fonts/BarlowCondensed-SemiBold.ttf")[..],
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let mut chain = vec![name.to_owned()];
        chain.extend(fallback.iter().cloned());
        fonts.families.insert(family, chain);
    }
    ctx.set_fonts(fonts);

    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(13.0)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (TextStyle::Button, FontId::proportional(15.0)),
            (TextStyle::Heading, display(28.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.interact_size.y = 32.0;
        style.visuals = visuals();
    });
}

fn visuals() -> Visuals {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = SHELF;
    visuals.window_fill = SIDE;
    visuals.window_stroke = Stroke::new(1.0, LINE);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.extreme_bg_color = SIDE;
    visuals.weak_text_color = Some(MUTED);
    visuals.hyperlink_color = AMBER;
    visuals.selection.bg_fill = Color32::from_rgb(0x6B, 0x54, 0x1C);
    visuals.selection.stroke = Stroke::new(1.5, AMBER);

    let radius = CornerRadius::same(5);
    let widgets = &mut visuals.widgets;
    for (state, fill, stroke) in [
        (&mut widgets.noninteractive, SHELF, LINE),
        (&mut widgets.inactive, SURFACE, SURFACE),
        (&mut widgets.hovered, SURFACE_HOVER, MUTED),
        (&mut widgets.active, LINE, AMBER),
        (&mut widgets.open, SURFACE_HOVER, LINE),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, stroke);
        state.fg_stroke = Stroke::new(1.0, TEXT);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    visuals
}

/// Ekrandaki ana eylemin düğmesi.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool, width: f32) -> Response {
    let text = RichText::new(text).font(bold(16.0)).color(ON_AMBER);
    // Esneyen boşluklar metni düğmenin ortasında tutar.
    let button = Button::new((Atom::grow(), text, Atom::grow()))
        .fill(AMBER)
        .min_size(vec2(width, 38.0));
    ui.add_enabled(enabled, button)
}

/// Yan panellerin ortak zemini.
pub fn side_frame() -> Frame {
    Frame::new().fill(SIDE).inner_margin(Margin::same(16))
}

/// Kenar çubuğundaki satır; sağında isteğe bağlı sayı bulunur.
pub fn nav_button(ui: &mut Ui, selected: bool, label: &str, count: Option<usize>) -> Response {
    let mut button = Button::selectable(selected, label).min_size(vec2(ui.available_width(), 34.0));
    if let Some(count) = count {
        button = button.right_text(RichText::new(count.to_string()).color(MUTED));
    }
    ui.add(button)
}
