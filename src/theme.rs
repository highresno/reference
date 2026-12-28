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
    /// The five papers of a sticky, in the order of `notes::Paper`.
    pub papers: [Color32; 5],
    /// Behind see-through pictures that would not stand out from the board.
    pub plate: Color32,
    /// An event in a calendar.
    pub event: Color32,
    pub on_event: Color32,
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
    papers: [hex(0xE6D389), hex(0xE5ABA2), hex(0xA5CAA2), hex(0x9FC0E4), hex(0xBFB0F0)],
    plate: hex(0xD9D9DF),
    event: hex(0x5C5380),
    on_event: hex(0xF2EFFC),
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
    papers: [hex(0xF8E8A4), hex(0xF7CAC2), hex(0xC6E4C2), hex(0xC2DAF5), hex(0xD9CFF8)],
    plate: hex(0x3A3A42),
    event: hex(0xDCD6F3),
    on_event: hex(0x2A2146),
};

pub const TEXT_SM: f32 = 12.0;
pub const TEXT_MD: f32 = 13.0;
pub const TEXT_LG: f32 = 15.0;
pub const ICON: f32 = 16.0;
pub const CONTROL: f32 = 28.0;
pub const BAR: f32 = 36.0;
/// The media panel, until the user drags it.
pub const PANEL: f32 = 248.0;
/// Behind figures on a photo, and the figures.
pub const PHOTO_PLATE: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);
pub const ON_PHOTO: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF7);
/// What is written on a sticky, whatever its paper.
pub const ON_PAPER: Color32 = Color32::from_rgb(0x1B, 0x1B, 0x20);
pub const RADIUS: f32 = 3.0;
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
/// Keys, codes and numbers: figures of one width, and I, l and 0 that cannot be mixed up.
pub fn code(size: f32) -> FontId {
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
    pub const IMAGE: char = '\u{e005}';
    pub const FILM: char = '\u{e006}';
    pub const VECTOR: char = '\u{e007}';
    pub const FILE: char = '\u{e008}';
    pub const OPACITY: char = '\u{e009}';
    pub const SOLO: char = '\u{e00a}';
    pub const FOLDER: char = '\u{e00b}';
    pub const DOWN: char = '\u{e00c}';
    pub const RIGHT: char = '\u{e00d}';
    pub const PLAY: char = '\u{e00e}';
    pub const CHECK: char = '\u{e00f}';
    pub const BACK: char = '\u{e010}';
    pub const UP: char = '\u{e011}';
    pub const SEARCH: char = '\u{e012}';
    pub const GRID: char = '\u{e013}';
    pub const LIST: char = '\u{e014}';
    pub const OPTIONS: char = '\u{e015}';
    pub const NEW_FOLDER: char = '\u{e016}';
    pub const DRIVE: char = '\u{e017}';
    pub const OFFLINE: char = '\u{e018}';
    pub const UNPIN: char = '\u{e019}';
    pub const PLUS: char = '\u{e01a}';
    pub const WARNING: char = '\u{e01b}';
    pub const PLACES: char = '\u{e01c}';
    pub const PEN: char = '\u{e01d}';
    pub const ERASER: char = '\u{e01e}';
    pub const UNDO: char = '\u{e01f}';
    pub const REDO: char = '\u{e020}';
    pub const FORK: char = '\u{e021}';
    pub const TRASH: char = '\u{e022}';
    pub const CARD: char = '\u{e023}';
    pub const STICKY: char = '\u{e024}';
    pub const TEXT: char = '\u{e025}';
    pub const SPOT: char = '\u{e026}';
    pub const TASKS: char = '\u{e027}';
    pub const PALETTE: char = '\u{e028}';
    pub const CALENDAR: char = '\u{e029}';
    pub const FRAME: char = '\u{e02a}';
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
    add("magnus", include_bytes!("../assets/fonts/MagnusSans-Regular.ttf"), &[FontFamily::Proportional]);
    add("magnus-medium", include_bytes!("../assets/fonts/MagnusSans-Medium.ttf"), &[medium.clone()]);
    add("magnus-code", include_bytes!("../assets/fonts/MagnusSans-Code.ttf"), &[FontFamily::Monospace]);
    add("hugeicons", include_bytes!("../assets/fonts/hugeicons.ttf"), &[FontFamily::Name("icons".into())]);
    // what Magnus Sans lacks, for the names of files: Greek and Cyrillic, then emoji
    let fallbacks: [(&str, &'static [u8]); 2] =
        [("geist", include_bytes!("../assets/fonts/Geist-Regular.ttf")), ("emoji", include_bytes!("../assets/fonts/NotoEmoji-Regular.ttf"))];
    for (name, bytes) in fallbacks {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
        for family in [FontFamily::Proportional, medium.clone(), FontFamily::Monospace] {
            f.families.entry(family).or_default().push(name.into());
        }
    }
    ctx.set_fonts(f);
}

pub fn apply(ctx: &egui::Context, t: &Tokens) {
    ctx.set_theme(if t.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        s.interaction.selectable_labels = false;
        // what is pressed is what lies under the pointer, not something near it: the canvas would take the same press
        s.interaction.interact_radius = 0.0;
        s.interaction.tooltip_delay = 0.35;
        s.spacing.item_spacing = vec2(S1, S1);
        s.spacing.button_padding = vec2(S3, S1);
        s.spacing.interact_size.y = CONTROL;
        s.text_styles = [
            (egui::TextStyle::Body, sans(TEXT_MD)),
            (egui::TextStyle::Button, sans(TEXT_MD)),
            (egui::TextStyle::Small, sans(TEXT_SM)),
            (egui::TextStyle::Heading, medium(TEXT_LG)),
            (egui::TextStyle::Monospace, code(TEXT_SM)),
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
