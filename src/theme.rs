//! Design tokens. The only place with raw colours, sizes and times.
//! Dark follows Create; light is the same layout in matte material.

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, vec2};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Tokens {
    pub dark: bool,
    /// Outside the board.
    pub bg: Color32,
    /// The board: exactly around what lies on it.
    pub board: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub menu: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub border_control: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub halo: Color32,
    pub dim: Color32,
    pub note: Color32,
    /// Behind see-through pictures that would not stand out from the board.
    pub plate: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const DARK: Tokens = Tokens {
    dark: true,
    bg: hex(0x111113),
    board: hex(0x1C1C20),
    surface: hex(0x1C1C20),
    raised: hex(0x26262C),
    menu: hex(0x2E2E35),
    hover: hex(0x4A4A52),
    border: hex(0x34343B),
    border_control: hex(0x78787E),
    text: hex(0xEEEEF2),
    muted: hex(0xA0A0AB),
    accent: hex(0xB9A5F6),
    on_accent: hex(0x14121C),
    danger: hex(0xFF8F66),
    halo: Color32::from_rgba_premultiplied(0, 0, 0, 140),
    dim: Color32::from_rgba_premultiplied(0, 0, 0, 150),
    note: hex(0x2B2B30),
    plate: hex(0xD9D9DF),
};
pub const LIGHT: Tokens = Tokens {
    dark: false,
    bg: hex(0xE4E4E9),
    board: hex(0xF4F4F7),
    surface: hex(0xF9F9FB),
    raised: hex(0xEBEBF0),
    menu: hex(0xFFFFFF),
    hover: hex(0xE2E0EE),
    border: hex(0xD3D3DB),
    border_control: hex(0x83838E),
    text: hex(0x1B1B20),
    muted: hex(0x5E5E69),
    accent: hex(0x6B4FD0),
    on_accent: hex(0xFFFFFF),
    danger: hex(0xB8431A),
    halo: Color32::from_rgba_premultiplied(200, 200, 200, 200),
    dim: Color32::from_rgba_premultiplied(0, 0, 0, 110),
    note: hex(0xFFFFFF),
    plate: hex(0x3A3A42),
};

pub const TEXT_SM: f32 = 12.0;
pub const TEXT_MD: f32 = 13.0;
pub const TEXT_LG: f32 = 15.0;
pub const ICON: f32 = 16.0;
pub const CONTROL: f32 = 28.0;
pub const BAR: f32 = 36.0;
pub const PANEL: f32 = 248.0;
pub const RADIUS: f32 = 3.0;
/// The round button.
pub const ROUND: f32 = 26.0;
pub const RADIUS_POPOVER: f32 = 6.0;
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
/// Seconds.
pub const WHEEL_TIME: f64 = 0.14;
pub const FRAME_TIME: f64 = 0.26;
pub const FADE_TIME: f32 = 0.12;

pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Hugeicons. `tools/icons.py` makes the font, in this order.
pub mod icon {
    pub const PIN: char = '\u{e000}';
    pub const CLOSE: char = '\u{e001}';
    pub const MINIMIZE: char = '\u{e002}';
    pub const MAXIMIZE: char = '\u{e003}';
    pub const PANEL: char = '\u{e004}';
    pub const SEARCH: char = '\u{e005}';
    pub const IMAGE: char = '\u{e006}';
    pub const FILM: char = '\u{e007}';
    pub const VECTOR: char = '\u{e008}';
    pub const SUN: char = '\u{e009}';
    pub const MOON: char = '\u{e00a}';
    pub const FILE: char = '\u{e00b}';
    pub const OPACITY: char = '\u{e00c}';
    pub const SOLO: char = '\u{e00d}';
    pub const FOLDER: char = '\u{e00e}';
    pub const DOWN: char = '\u{e00f}';
    pub const RIGHT: char = '\u{e010}';
    pub const PLAY: char = '\u{e011}';
    pub const UPDATE: char = '\u{e012}';
    pub const CHECK: char = '\u{e013}';
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut f = FontDefinitions::empty();
    let mut add = |name: &str, bytes: &'static [u8], families: &[FontFamily]| {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
        for family in families {
            f.families.entry(family.clone()).or_default().push(name.into());
        }
    };
    let medium = FontFamily::Name("medium".into());
    add("geist", include_bytes!("../assets/fonts/Geist-Regular.ttf"), &[FontFamily::Proportional]);
    add("geist-medium", include_bytes!("../assets/fonts/Geist-Medium.ttf"), &[medium.clone()]);
    add("geist-mono", include_bytes!("../assets/fonts/GeistMono-Regular.ttf"), &[FontFamily::Monospace]);
    add("hugeicons", include_bytes!("../assets/fonts/hugeicons.ttf"), &[FontFamily::Name("icons".into())]);
    // anything Geist lacks
    for family in [medium.clone(), FontFamily::Monospace] {
        f.families.entry(family).or_default().push("geist".into());
    }
    f.font_data.insert("emoji".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/NotoEmoji-Regular.ttf"))));
    for family in [FontFamily::Proportional, medium, FontFamily::Monospace] {
        f.families.entry(family).or_default().push("emoji".into());
    }
    ctx.set_fonts(f);
}

pub fn apply(ctx: &egui::Context, t: &Tokens) {
    ctx.set_theme(if t.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.35;
        s.spacing.item_spacing = vec2(S1, S1);
        s.spacing.button_padding = vec2(S3, S1);
        s.spacing.interact_size.y = CONTROL;
        s.text_styles = [
            (egui::TextStyle::Body, sans(TEXT_MD)),
            (egui::TextStyle::Button, sans(TEXT_MD)),
            (egui::TextStyle::Small, sans(TEXT_SM)),
            (egui::TextStyle::Heading, medium(TEXT_LG)),
            (egui::TextStyle::Monospace, mono(TEXT_SM)),
        ]
        .into();
        let v = &mut s.visuals;
        v.dark_mode = t.dark;
        v.override_text_color = Some(t.text);
        v.panel_fill = t.surface;
        v.window_fill = t.menu;
        v.window_stroke = Stroke::new(1.0, t.border);
        v.window_corner_radius = (RADIUS_POPOVER as u8).into();
        v.menu_corner_radius = (RADIUS as u8).into();
        v.popup_shadow = egui::Shadow::NONE;
        v.window_shadow = egui::Shadow::NONE;
        v.extreme_bg_color = t.raised;
        v.selection.bg_fill = t.accent.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.5, t.accent);
        for (w, fill) in [
            (&mut v.widgets.noninteractive, t.surface),
            (&mut v.widgets.inactive, t.raised),
            (&mut v.widgets.hovered, t.hover),
            (&mut v.widgets.active, t.hover),
            (&mut v.widgets.open, t.raised),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, t.border);
            w.fg_stroke = Stroke::new(1.0, t.text);
            w.corner_radius = (RADIUS as u8).into();
            w.expansion = 0.0;
        }
    });
}
