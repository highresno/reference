//! The bar at the bottom while the pen is up, with the history of the drawing on it, and the panel with colour and brush.

use super::colour::{Hsv, brightness, disc, read_hex, swatch, track};
use super::pen::{SIZES, Tool};
use super::raster::{self, Plane};
use super::{Ink, Stroke as Line};
use crate::app::App;
use crate::chrome::{self, icon_button, popover, row};
use crate::keymap::{Action, command};
use crate::palette::{Rgb, colour32, hex};
use crate::theme::{self, S1, S2, S3, S4, Tokens, icon};
use egui::{Align, Align2, Area, Color32, ColorImage, DragValue, Id, Key, Layout, Order, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextureOptions, Ui, pos2, vec2};
use std::sync::Arc;

pub mod label {
    pub const COLOUR: &str = "Color and pen settings  right-click";
    pub const PEN: &str = "Pen";
    pub const ERASER: &str = "Eraser";
    pub const SIZE: &str = "Size";
    pub const OPACITY: &str = "Opacity";
    pub const HARD: &str = "Hardness";
    pub const SMOOTH: &str = "Smoothing";
    pub const FLOW: &str = "Flow";
    pub const BACK: &str = "One step back";
    pub const ON: &str = "One step forward";
    pub const DELETE_HISTORY: &str = "Delete history";
    pub const AWAY: &str = "Put the pen away";
    pub const FROM_HERE: &str = "History starts from here";
    pub const NOTHING_YET: &str = "Nothing drawn here yet";
    pub const DRAW: &str = "Draw on a picture or on the board";
    pub const KEPT: &str = "The drawing you kept";
    pub const WITHOUT: &str = "Without the drawing";
    pub const BEFORE: &str = "Before the first line";
    pub const HEX: &str = "Hex code";
}

/// Under the pen's bar, and on the sides.
const AIR: f32 = 16.0;
/// Narrower than this the history gets a row of its own.
const ONE_ROW: f32 = 820.0;
const TWO_COLUMNS: f32 = 530.0;
const TRACK: egui::Vec2 = vec2(330.0, 40.0);
const TICK: egui::Vec2 = vec2(7.0, 16.0);
const DISC: f32 = 200.0;
const BRUSH: f32 = 236.0;
/// More steps than this and the ticks are narrower.
const MANY: usize = 24;
const LOWER: f32 = 4.0;
const FAINT: f32 = 0.16;

#[derive(Default)]
pub struct Track {
    scroll: f32,
    /// What it was last scrolled to.
    showed: Option<(u64, Option<usize>, usize)>,
    pulling: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    First,
    Step(usize),
    /// Another version goes on from here, starting with this step.
    Fork(usize),
}
struct Mark {
    x: f32,
    w: f32,
    what: What,
}
struct Round {
    x: f32,
    w: f32,
    label: String,
    id: usize,
}

/// Where everything on the track lies, from its left end.
fn lay_out(ink: &Ink, label_width: impl Fn(&str) -> f32, name: impl Fn(i64) -> String) -> (Vec<Mark>, Vec<Round>, f32) {
    const FIRST: f32 = 22.0;
    const BETWEEN: f32 = 10.0;
    let line = ink.line();
    let (tick, gap) = if line.len() > MANY { (4.0, 1.0) } else { (TICK.x, 2.0) };
    let mut marks = vec![Mark { x: 6.0, w: FIRST, what: What::First }];
    let mut rounds: Vec<Round> = vec![];
    let mut x = 6.0 + FIRST;
    let close = |r: &mut Round, x: f32| {
        r.w = (x - gap - r.x).max(label_width(&r.label)).max(44.0);
        r.x + r.w
    };
    for n in line {
        let round = ink.step(n).round;
        if rounds.last().is_none_or(|r| r.id != round) {
            if let Some(r) = rounds.last_mut() {
                x = close(r, x);
            }
            x += BETWEEN;
            rounds.push(Round { x, w: 0.0, label: name(ink.began(round)), id: round });
        }
        if let Some(other) = ink.others(n).last() {
            marks.push(Mark { x, w: 18.0, what: What::Fork(*other) });
            x += 18.0 + gap;
        }
        marks.push(Mark { x, w: tick, what: What::Step(n) });
        x += tick + gap;
    }
    if let Some(r) = rounds.last_mut() {
        x = close(r, x);
    }
    (marks, rounds, x + 6.0)
}

/// The time today, the date before that.
fn when(at: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(t) = Local.timestamp_opt(at, 0).single() else { return String::new() };
    let today = t.date_naive() == Local::now().date_naive();
    t.format(if today { "%H:%M" } else { "%b %-d" }).to_string()
}

fn divider(ui: &mut Ui, t: &Tokens) {
    let (r, _) = ui.allocate_exact_size(vec2(S2 + S1, theme::CONTROL), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, t.border));
}

/// Small sizes get most of the way.
fn size_at(size: f32) -> f32 {
    (size / SIZES.start()).ln() / (SIZES.end() / SIZES.start()).ln()
}
fn size_from(at: f32) -> f32 {
    let v = SIZES.start() * (SIZES.end() / SIZES.start()).powf(at);
    if at < 0.4 { (v * 2.0).round() / 2.0 } else { v.round() }
}
fn number(v: f32) -> String {
    let v = (v * 10.0).round() / 10.0;
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") }
}

impl App {
    pub fn pen_ui(&mut self, area: Rect, t: &'static Tokens) {
        let Some(tool) = self.pen.tool else { return };
        let ctx = self.ctx.clone();
        let drawing = self.pen.drawing();
        let room = area.width() - self.panel_takes(area);
        let one_row = room >= ONE_ROW;
        let shown = ctx.animate_value_with_time(Id::unique("pen bar shown"), if drawing { FAINT } else { 1.0 }, theme::FADE_TIME);
        let r = Area::new(Id::unique("pen bar"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(area.min.x + room / 2.0, area.max.y - AIR))
            .constrain_to(area)
            .interactable(!drawing)
            .show(&ctx, |ui| {
                ui.set_opacity(shown);
                popover(t).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, S1);
                    // everything in the middle of the row, which is as high as the history
                    ui.spacing_mut().interact_size.y = TRACK.y;
                    let r = ui.horizontal(|ui| {
                        self.pen_tools(ui, t, tool);
                        divider(ui, t);
                        if one_row {
                            self.pen_history(ui, t, TRACK.x);
                            divider(ui, t);
                        }
                        if icon_button(ui, t, icon::CLOSE, label::AWAY, "Esc", false).clicked() {
                            self.put_pen_away();
                        }
                    });
                    if !one_row && self.pen.up() {
                        ui.painter().hline(r.response.rect.x_range(), r.response.rect.max.y + 2.0, Stroke::new(1.0, t.border));
                        ui.horizontal(|ui| self.pen_history(ui, t, (r.response.rect.width() - 3.0 * (theme::CONTROL + 2.0)).max(80.0)));
                    }
                });
            });
        self.pen.bar = self.pen.tool.map(|_| r.response.rect);
        self.pen_panel(area, t);
        self.wipe_menu(area, t);
    }

    fn pen_tools(&mut self, ui: &mut Ui, t: &Tokens, tool: Tool) {
        for (which, glyph, name, action) in [(Tool::Pen, icon::PEN, label::PEN, Action::Draw), (Tool::Eraser, icon::ERASER, label::ERASER, Action::Erase)] {
            if icon_button(ui, t, glyph, name, &self.keymap.label(action), tool == which).clicked() && tool != which {
                self.hold(which);
            }
        }
        divider(ui, t);
        if tool == Tool::Pen {
            let open = self.pen.panel.is_some();
            let r = swatch(ui, t, 24.0, self.prefs.pen.colour, label::COLOUR);
            if open {
                ui.painter().rect_stroke(r.rect.expand(1.0), theme::RADIUS, Stroke::new(2.0, t.accent), StrokeKind::Outside);
            }
            let r = r.on_hover_text(RichText::new(label::COLOUR).font(theme::sans(theme::TEXT_SM)));
            if r.clicked() {
                if open { self.close_pen_panel(true) } else { self.open_pen_panel(r.rect.left_top() - vec2(S3, AIR), Align2::LEFT_BOTTOM) }
            }
            ui.add_space(S1);
            for c in self.prefs.pen.recent.iter().take(4).copied().collect::<Vec<_>>() {
                if swatch(ui, t, 16.0, c, &hex(c)).on_hover_text(RichText::new(hex(c)).font(theme::sans(theme::TEXT_SM))).clicked() {
                    self.close_pen_panel(true);
                    self.paint_with(c);
                }
                ui.add_space(2.0);
            }
            ui.add_space(2.0);
        }
        let b = self.prefs.pen.brush(tool);
        let (new, r) = track(ui, t, 84.0, size_at(b.size), label::SIZE);
        if let Some(at) = new {
            b.size = size_from(at);
        }
        let text = format!("{} px", number(b.size));
        let (place, _) = ui.allocate_exact_size(vec2(42.0, theme::CONTROL), Sense::hover());
        ui.painter().text(place.left_center() + vec2(S1, 0.0), Align2::LEFT_CENTER, text, theme::sans(theme::TEXT_SM), t.muted);
        if r.drag_stopped() || r.clicked() {
            self.prefs.save();
        }
    }

    // ---------- the history ----------

    fn pen_history(&mut self, ui: &mut Ui, t: &Tokens, width: f32) {
        let ink = self.pen.act.and_then(|a| self.doc.board.ink_of(a));
        let (first, last, history, kept) = ink.map_or((true, true, false, false), |k| (k.head().is_none(), k.head() == k.line().last().copied(), k.has_history(), k.has_base()));
        let back = history && !first || self.just_wiped();
        let (undo, redo) = (self.keymap.label(Action::Undo), self.keymap.label(Action::Redo));
        if ui.add_enabled_ui(back, |ui| icon_button(ui, t, icon::UNDO, label::BACK, &undo, false)).inner.clicked() {
            self.pen_step(false);
        }
        self.pen_track(ui, t, width);
        if ui.add_enabled_ui(!last, |ui| icon_button(ui, t, icon::REDO, label::ON, &redo, false)).inner.clicked() {
            self.pen_step(true);
        }
        let r = ui.add_enabled_ui(history || kept, |ui| icon_button(ui, t, icon::TRASH, label::DELETE_HISTORY, "", self.pen.wipe_menu.is_some())).inner;
        if r.clicked() {
            self.pen.wipe_menu = if self.pen.wipe_menu.is_some() { None } else { Some(r.rect.right_top() - vec2(0.0, S2)) };
        }
    }

    fn pen_track(&mut self, ui: &mut Ui, t: &Tokens, width: f32) {
        let (rect, r) = ui.allocate_exact_size(vec2(width, TRACK.y), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Drawing history"));
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let item = self.pen.act.and_then(|a| self.doc.board.get(a));
        let Some((item, ink)) = item.and_then(|i| Some((i, self.doc.board.ink(i)?))).filter(|(_, k)| k.has_history() || k.has_base()) else {
            let text = if item.is_some() { label::NOTHING_YET } else { label::DRAW };
            p.text(rect.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, text, theme::sans(theme::TEXT_SM), t.muted);
            return;
        };
        let name = if ink.has_base() {
            label::KEPT
        } else if item.is_drawing() {
            label::BEFORE
        } else {
            label::WITHOUT
        };
        let small = theme::sans(theme::TEXT_SM - 1.0);
        let wide = |s: &str| p.layout_no_wrap(s.into(), small.clone(), t.muted).size().x;
        let (marks, rounds, long) = lay_out(ink, wide, when);
        let line = ink.line();
        let at = ink.head().and_then(|h| line.iter().position(|n| *n == h));
        let head = ink.head().map_or(What::First, What::Step);

        // the step we are at is always in view
        let most = (long - rect.width()).max(0.0);
        let state = (item.ink, ink.head(), line.len());
        let bar = &mut self.pen.track;
        if bar.showed != Some(state) && !bar.pulling {
            bar.showed = Some(state);
            if let Some(m) = marks.iter().find(|m| m.what == head)
                && !(bar.scroll + 30.0..bar.scroll + rect.width() - 40.0).contains(&m.x)
            {
                bar.scroll = m.x - rect.width() * 0.6;
            }
        }
        if r.contains_pointer() {
            let by = ui.input(|i| i.smooth_scroll_delta());
            bar.scroll -= by.x + by.y;
        }
        bar.scroll = bar.scroll.clamp(0.0, most);
        let left = rect.min.x - bar.scroll;

        let high = |m: &Mark| Rect::from_min_size(pos2(left + m.x, rect.min.y + 5.0), vec2(m.w, TICK.y));
        for round in &rounds {
            let now = ink.head().is_some_and(|h| ink.step(h).round == round.id);
            p.text(pos2(left + round.x, rect.min.y + 5.0 + TICK.y + LOWER), Align2::LEFT_TOP, &round.label, small.clone(), if now { t.text } else { t.muted });
        }
        for m in &marks {
            let b = high(m);
            match m.what {
                What::First => {}
                What::Fork(_) => {
                    p.rect_filled(b, 2.0, t.accent.gamma_multiply(0.18));
                    p.text(b.center(), Align2::CENTER_CENTER, icon::FORK, theme::icon_font(12.0), t.accent);
                }
                What::Step(n) => {
                    let later = line.iter().position(|l| *l == n) > at;
                    let q = if later { crate::folderview::faded(&p, 0.28) } else { p.clone() };
                    let edge = Stroke::new(1.5, t.border_control);
                    match &ink.step(n).stroke {
                        None => {
                            q.rect_stroke(b, 2.0, edge, StrokeKind::Inside);
                            q.line_segment([b.left_bottom() + vec2(1.0, -1.0), b.right_top() + vec2(-1.0, 1.0)], Stroke::new(1.5, t.danger));
                        }
                        Some(s) if s.erase => _ = q.rect_stroke(b, 2.0, edge, StrokeKind::Inside),
                        Some(s) => _ = q.rect(b, 2.0, colour32(s.colour), Stroke::new(1.0, t.text.gamma_multiply(0.25)), StrokeKind::Inside),
                    }
                    if m.what == head {
                        p.rect_stroke(b.expand(if line.len() > MANY { 0.0 } else { 1.0 }), 3.0, Stroke::new(2.0, t.accent), StrokeKind::Outside);
                    }
                }
            }
        }
        // the way to before everything stays where it is
        let zero = Rect::from_min_size(rect.min + vec2(6.0, 5.0), vec2(22.0, TICK.y));
        if self.pen.track.scroll > 0.0 {
            p.rect_filled(Rect::from_min_max(rect.min, pos2(zero.max.x + 3.0, rect.max.y)), 0.0, t.menu);
        }
        p.text(zero.center(), Align2::CENTER_CENTER, icon::IMAGE, theme::icon_font(theme::ICON), if head == What::First { t.text } else { t.muted });
        if head == What::First {
            p.rect_stroke(zero, 3.0, Stroke::new(2.0, t.accent), StrokeKind::Outside);
        }
        if line.is_empty() {
            p.text(pos2(zero.max.x + 10.0, rect.center().y), Align2::LEFT_CENTER, label::FROM_HERE, theme::sans(theme::TEXT_SM), t.muted);
        }

        let near = |x: f32| {
            let away = |m: &Mark| {
                let b = if m.what == What::First { zero } else { high(m) };
                (b.center().x - x).abs()
            };
            marks.iter().filter(|m| !matches!(m.what, What::Fork(_))).min_by(|a, b| away(a).total_cmp(&away(b))).map(|m| m.what)
        };
        let on = |q: egui::Pos2| if zero.expand(3.0).contains(q) { Some(What::First) } else { marks.iter().find(|m| high(m).expand2(vec2(1.0, 6.0)).contains(q)).map(|m| m.what) };
        let tip = r.hover_pos().and_then(on).map(|w| match w {
            What::First => name.to_string(),
            What::Step(n) => format!("Step {} of {}", line.iter().position(|l| *l == n).map_or(0, |n| n + 1), line.len()),
            What::Fork(n) => {
                let before = ink.length(n) - 1;
                let steps = ink.length(ink.end_of(n)) - before;
                format!("Another version from here, {steps} {}", if steps == 1 { "step" } else { "steps" })
            }
        });
        let mut go = None;
        if r.is_pointer_button_down_on()
            && let Some(q) = r.interact_pointer_pos()
        {
            let pressed = ui.input(|i| i.pointer.primary_pressed());
            match on(q) {
                Some(f @ What::Fork(_)) if pressed => go = Some(f),
                _ if pressed || self.pen.track.pulling => {
                    self.pen.track.pulling = true;
                    go = near(q.x).filter(|w| *w != head);
                }
                _ => {}
            }
        } else {
            self.pen.track.pulling = false;
        }
        if let (Some(go), Some(id)) = (go, self.pen.act) {
            self.change_drawing(id, |k| match go {
                What::First => k.go_to(None),
                What::Step(n) => k.go_to(Some(n)),
                What::Fork(n) => k.enter(n),
            });
            if matches!(go, What::Fork(_)) {
                self.say("The other version");
            }
        }
        if let Some(tip) = tip {
            r.on_hover_text_at_pointer(RichText::new(tip).font(theme::sans(theme::TEXT_SM)));
        }
    }

    /// What can be deleted of the drawing on `item`, and whether there is anything to delete.
    pub fn wipes(&self, id: u64) -> (bool, bool) {
        self.doc.board.ink_of(id).map_or((false, false), |k| (k.has_history() && !k.blank(), k.has_history() || k.has_base()))
    }
    fn wipe_menu(&mut self, area: Rect, t: &Tokens) {
        let (Some(at), Some(id)) = (self.pen.wipe_menu, self.pen.act) else {
            self.pen.wipe_menu = None;
            return;
        };
        let (keep, all) = self.wipes(id);
        let mut picked = None;
        let ctx = self.ctx.clone();
        let r = Area::new(Id::unique("wipe menu")).order(Order::Foreground).pivot(Align2::RIGHT_BOTTOM).fixed_pos(at).constrain_to(area).show(&ctx, |ui| {
            popover(t).show(ui, |ui| {
                ui.set_width(240.0);
                for (action, enabled) in [(Action::WipeKeep, keep), (Action::WipeAll, all)] {
                    if row(ui, t, command(action).name, "", enabled, false).clicked() {
                        picked = Some(action);
                    }
                }
            })
        });
        if let Some(a) = picked {
            self.pen.wipe_menu = None;
            self.wipe(id, a == Action::WipeKeep);
        } else if pressed_beside(&ctx, &[r.response.rect, Rect::from_min_size(at - vec2(theme::CONTROL, 0.0), vec2(theme::CONTROL, theme::CONTROL + S2))]) {
            self.pen.wipe_menu = None;
        }
    }

    // ---------- colour and brush ----------

    fn pen_panel(&mut self, area: Rect, t: &'static Tokens) {
        let (Some(tool), Some(mut panel)) = (self.pen.tool, self.pen.panel.take()) else { return };
        let ctx = self.ctx.clone();
        let wide = area.width() >= TWO_COLUMNS || tool == Tool::Eraser;
        let r = Area::new(Id::unique(("pen panel", tool == Tool::Pen))).order(Order::Foreground).pivot(panel.corner).fixed_pos(panel.at).constrain_to(area.shrink(S2)).show(
            &ctx,
            |ui| {
                popover(t).inner_margin(S4).show(ui, |ui| {
                    ui.set_max_height(area.height() - 2.0 * (S4 + S2));
                    egui::ScrollArea::vertical().max_height(area.height() - 2.0 * (S4 + S2)).auto_shrink(true).show(ui, |ui| {
                        let layout = if wide { Layout::left_to_right(Align::Min) } else { Layout::top_down(Align::Center) };
                        ui.with_layout(layout, |ui| {
                            ui.spacing_mut().item_spacing = vec2(S4, S3);
                            if tool == Tool::Pen {
                                let r = ui.vertical(|ui| self.pick_colour(ui, t, &mut panel)).response.rect;
                                if wide {
                                    ui.painter().vline(r.max.x + S2, r.y_range(), Stroke::new(1.0, t.border));
                                }
                            }
                            ui.vertical(|ui| self.brush_rows(ui, t, tool));
                        });
                    });
                });
            },
        );
        let button =
            self.pen.bar.filter(|_| panel.corner == Align2::LEFT_BOTTOM).map_or(Rect::NOTHING, |b| Rect::from_min_size(panel.at + vec2(S3, AIR), vec2(24.0, 24.0)).intersect(b));
        let new = std::mem::take(&mut panel.new);
        self.pen.panel = Some(panel);
        // a press on the board has closed it already, before it drew
        if !new && pressed_beside(&ctx, &[r.response.rect, button]) && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| ctx.layer_id_at(p) != Some(r.response.layer_id)) {
            self.close_pen_panel(true);
        }
    }

    fn pick_colour(&mut self, ui: &mut Ui, t: &Tokens, panel: &mut super::pen::Panel) {
        ui.set_width(DISC);
        ui.spacing_mut().item_spacing.y = 14.0;
        let now = &mut self.prefs.pen.colour;
        if panel.hsv.rgb() != *now {
            panel.hsv = Hsv::of(*now, panel.hsv);
        }
        let changed = disc(ui, DISC, &mut panel.hsv) | brightness(ui, DISC, &mut panel.hsv);
        if changed {
            *now = panel.hsv.rgb();
        }
        let id = Id::unique("pen hex");
        if !ui.memory(|m| m.has_focus(id)) {
            panel.hex = hex(*now);
        }
        let edit = egui::TextEdit::singleline(&mut panel.hex).id(id).char_limit(9).desired_width(f32::INFINITY).margin(vec2(S2, 6.0)).font(theme::code(theme::TEXT_MD));
        let r = ui.add(edit).on_hover_text(RichText::new(label::HEX).font(theme::sans(theme::TEXT_SM)));
        if panel.bad {
            ui.painter().rect_stroke(r.rect, theme::RADIUS, Stroke::new(1.5, t.danger), StrokeKind::Inside);
        }
        if r.gained_focus() {
            select_all(ui, id, &panel.hex);
        }
        if r.changed() {
            panel.bad = false;
            if panel.hex.chars().filter(char::is_ascii_hexdigit).count() == 6
                && let Some(c) = read_hex(&panel.hex)
            {
                *now = c;
            }
        }
        if r.lost_focus() {
            let found = read_hex(&panel.hex);
            if let Some(c) = found {
                *now = c;
            }
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            panel.bad = enter && found.is_none();
            if enter {
                if found.is_some() {
                    panel.hex = hex(*now);
                }
                r.request_focus();
                select_all(ui, id, &panel.hex);
            }
        }
        ui.horizontal(|ui| {
            let n = self.prefs.pen.recent.len().max(1) as f32;
            ui.spacing_mut().item_spacing.x = ((DISC - 8.0 * 19.0) / (n.max(8.0) - 1.0)).floor();
            for c in self.prefs.pen.recent.clone() {
                if swatch(ui, t, 19.0, c, &hex(c)).clicked() {
                    self.prefs.pen.colour = c;
                }
            }
        });
    }

    fn brush_rows(&mut self, ui: &mut Ui, t: &Tokens, tool: Tool) {
        ui.set_width(BRUSH);
        self.demo_line(ui, t, tool);
        let b = self.prefs.pen.brush(tool);
        let mut let_go = false;
        for (name, v, least, unit) in [
            (label::SIZE, &mut b.size, 1.0, " px"),
            (label::OPACITY, &mut b.opacity, 1.0, " %"),
            (label::HARD, &mut b.hard, 0.0, " %"),
            (label::SMOOTH, &mut b.smooth, 0.0, " %"),
            (label::FLOW, &mut b.flow, 1.0, " %"),
        ] {
            let size = unit == " px";
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = S2;
                let (place, _) = ui.allocate_exact_size(vec2(66.0, theme::CONTROL), Sense::hover());
                ui.painter().text(place.left_center(), Align2::LEFT_CENTER, name, theme::sans(theme::TEXT_MD), t.text);
                let at = if size { size_at(*v) } else { (*v - least) / (100.0 - least) };
                let (new, r) = track(ui, t, BRUSH - 66.0 - 60.0 - 2.0 * S2, at, name);
                if let Some(at) = new {
                    *v = if size { size_from(at) } else { (least + at * (100.0 - least)).round() };
                }
                let range = if size { SIZES } else { least..=100.0 };
                let field = DragValue::new(v).range(range).suffix(unit).custom_formatter(|v, _| number(v as f32)).speed(0.5).update_while_editing(false);
                let f: Response = ui.add_sized(vec2(60.0, theme::CONTROL - 4.0), field);
                let_go |= r.drag_stopped() || r.clicked() || f.drag_stopped() || f.lost_focus();
            });
        }
        if let_go {
            self.prefs.save();
        }
    }

    /// How a line will look.
    fn demo_line(&mut self, ui: &mut Ui, t: &Tokens, tool: Tool) {
        let (rect, _) = ui.allocate_exact_size(vec2(BRUSH, 64.0), Sense::hover());
        ui.painter().rect_filled(rect, theme::RADIUS, t.raised);
        let b = *self.prefs.pen.brush(tool);
        let c: Rgb = if tool == Tool::Eraser { [t.border_control.r(), t.border_control.g(), t.border_control.b()] } else { self.prefs.pen.colour };
        let k = ui.ctx().pixels_per_point();
        let key = format!("{b:?}{c:?}{k}");
        if self.pen.demo.as_ref().is_none_or(|d| d.0 != key) {
            let mut s = Line::new(false, b.size.min(44.0), b.hard / 100.0, b.opacity / 100.0, b.flow / 100.0, c);
            for n in 0..=50 {
                let at = n as f32 / 50.0;
                let (wave, press) = ((at * std::f32::consts::TAU).sin(), (at * std::f32::consts::PI).sin());
                s.points.push([24.0 + (rect.width() - 48.0) * at, rect.height() * (0.5 + 0.22 * wave), 0.35 + 0.65 * press]);
            }
            let p = raster::picture(Plane::over(Rect::from_min_size(egui::Pos2::ZERO, rect.size()), k, 4096), &[Arc::new(s)]);
            let image = ColorImage::from_rgba_premultiplied([p.width as usize, p.height as usize], &p.rgba);
            self.pen.demo = Some((key, ui.ctx().load_texture("pen", image, TextureOptions::LINEAR)));
        }
        if let Some((_, texture)) = &self.pen.demo {
            ui.painter().image(texture.id(), rect, Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
    }

    /// The button on a message about something that can be undone.
    pub fn undo_button(&mut self, painter: &egui::Painter, text: &str, place: Rect, t: &Tokens) {
        let r = Area::new(Id::unique(("undo", text))).order(Order::Tooltip).fixed_pos(place.min).constrain(false).show(&self.ctx.clone(), |ui| {
            let r = ui.allocate_exact_size(place.size(), Sense::click()).1;
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, chrome::label::UNDO));
            // with the message, which lies above this
            if r.hovered() {
                painter.rect_filled(place, theme::RADIUS, t.hover);
            }
            painter.text(place.center(), Align2::CENTER_CENTER, chrome::label::UNDO, theme::medium(theme::TEXT_MD), t.accent);
            r.clicked()
        });
        if r.inner {
            self.toasts.retain(|x| x.text != text);
            if self.pen.up() { self.pen_step(false) } else { _ = self.doc.board.undo() }
        }
    }
}

fn select_all(ui: &Ui, id: Id, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    if let Some(mut s) = egui::TextEdit::load_state(ui.ctx(), id) {
        s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
        s.store(ui.ctx(), id);
    }
}

fn pressed_beside(ctx: &egui::Context, places: &[Rect]) -> bool {
    ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !places.iter().any(|r| r.contains(p))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step() -> Option<Arc<Line>> {
        Some(Arc::new(Line::new(false, 4.0, 1.0, 1.0, 1.0, [0; 3])))
    }

    #[test]
    fn every_step_has_its_place_on_the_track() {
        let mut ink = Ink::default();
        for time in [10, 20] {
            let r = ink.start_round(time);
            for _ in 0..3 {
                ink.add(step(), r);
            }
        }
        ink.go(false);
        ink.add(step(), 1);
        let (marks, rounds, long) = lay_out(&ink, |s| s.len() as f32 * 6.0, |t| format!("time {t}"));
        assert!(marks.windows(2).all(|w| w[0].x + w[0].w < w[1].x) && marks.last().unwrap().x < long);
        let what: Vec<What> = marks.iter().map(|m| m.what).collect();
        assert_eq!(what, [What::First, What::Step(0), What::Step(1), What::Step(2), What::Step(3), What::Step(4), What::Fork(5), What::Step(6)]);
        assert_eq!(rounds.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["time 10", "time 20"]);
        assert!(rounds[0].x + rounds[0].w < rounds[1].x);
    }

    #[test]
    fn sizes_go_both_ways_on_the_slider() {
        for s in [1.0, 6.0, 36.0, 400.0] {
            assert!((size_from(size_at(s)) - s).abs() < 0.51, "{s}");
        }
    }
}
