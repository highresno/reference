//! The media panel: everything on the board in a list along the right side. Its edge is dragged to
//! make it wider or narrower, and far enough in only a faint line is left of it.

use crate::app::App;
use crate::board::{ItemId, MediaKind};
use crate::canvas::Gesture;
use crate::chrome::{elide, field, matches};
use crate::theme::{self, S1, S2, Tokens, icon};
use egui::{
    Align2, Area, Color32, CursorIcon, Id, LayerId, Mesh, Order, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, UiBuilder, ViewportCommand, pos2, vec2,
};

const HINT: &str = "Search media";
const NOTHING: &str = "Nothing found";

/// What is left of the panel when it is shut: a faint line on top of the pictures, wider when it lights up.
const LINE: f32 = 3.0;
const LINE_LIT: f32 = 5.0;
const FAINT: f32 = 0.3;
/// How far from the side of the window the line can be taken hold of.
const GRIP: f32 = 18.0;
/// The pointer moves this far before a press is a drag.
const DRAG_START: f32 = 3.0;
/// The outermost part of that still resizes the window.
const WINDOW_PART: f32 = 3.0;
const NARROWEST: f32 = 132.0;
/// Dragged in further than this it shuts.
const SHUTS: f32 = 80.0;
/// What the pictures keep of the window. With less than this the panel shuts by itself.
const FOR_PICTURES: f32 = 240.0;
/// A thumbnail is at least this wide. More room gives more columns.
const THUMBNAIL: f32 = 104.0;
/// The line lights up when the pointer is this close.
const NEAR: f32 = 56.0;
/// How far beside the edge it can still be taken hold of.
const REACH: f32 = 8.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Images,
    Video,
    Vector,
}

#[derive(Default)]
pub struct Panel {
    filter: Filter,
    find: String,
    press: Option<(ItemId, Pos2)>,
    /// Where the edge was pressed, until that is a drag or a click.
    held: Option<Pos2>,
    drag: Option<Drag>,
    /// Its width when the user opened it in a window that is too small for the width it had.
    squeezed: Option<f32>,
}

#[derive(Clone, Copy)]
struct Drag {
    /// From the pointer to the edge.
    grip: f32,
    /// The width to come back to if this shuts it.
    before: f32,
}

impl Panel {
    pub fn dragging(&self) -> bool {
        self.held.is_some() || self.drag.is_some()
    }
}

fn fits(width: f32, window: f32) -> bool {
    width + FOR_PICTURES <= window
}
fn widest(window: f32) -> f32 {
    (window - FOR_PICTURES).max(NARROWEST).min(window * 0.75)
}
/// The width after dragging the edge to `width`. None when that shuts it.
fn dragged(width: f32, window: f32) -> Option<f32> {
    let most = widest(window);
    (width >= SHUTS.min(most)).then(|| width.clamp(NARROWEST.min(most), most))
}
/// How wide a panel that should be open really is. None when only the line has room.
fn open_width(wanted: f32, squeezed: Option<f32>, window: f32) -> Option<f32> {
    let wanted = wanted.max(NARROWEST);
    if fits(wanted, window) { Some(wanted) } else { squeezed.map(|w| w.min(widest(window))) }
}
/// How many thumbnails lie beside each other, and how wide each is.
fn columns(width: f32) -> (usize, f32) {
    // a little is kept free for the scroll bar
    let room = width - 2.0 * S2 - S1;
    let n = (((room + S2) / (THUMBNAIL + S2)) as usize).max(1);
    (n, (room - S2 * (n - 1) as f32) / n as f32)
}

/// The topmost layer of the panel. What must lie above the panel follows it.
pub fn edge_layer() -> LayerId {
    LayerId::new(Order::Middle, Id::unique("panel edge"))
}

impl App {
    fn panel_width(&self, area: Rect) -> Option<f32> {
        self.prefs.panel.then(|| open_width(self.prefs.panel_width, self.panel.squeezed, area.width())).flatten()
    }
    fn panel_shown(&self) -> bool {
        !self.clean && !self.doc.board.items().is_empty()
    }
    /// What the panel takes from the pictures. The line takes nothing.
    pub fn panel_takes(&self, area: Rect) -> f32 {
        self.panel_width(area).filter(|_| self.panel_shown()).unwrap_or(0.0)
    }
    pub fn toggle_panel(&mut self, area: Rect) {
        if !self.panel_shown() {
            return;
        }
        let open = self.panel_width(area).is_some();
        self.prefs.panel = !open;
        self.panel.squeezed = if open || fits(self.prefs.panel_width, area.width()) { None } else { dragged(self.prefs.panel_width, area.width()) };
        self.prefs.save();
    }
    fn drag_panel(&mut self, area: Rect, width: f32, before: f32) {
        let width = dragged(width, area.width());
        self.prefs.panel = width.is_some();
        self.panel.squeezed = width.filter(|w| !fits(*w, area.width()));
        self.prefs.panel_width = width.filter(|w| fits(*w, area.width())).unwrap_or(before);
    }

    pub fn panel_ui(&mut self, area: Rect, t: &'static Tokens) {
        if !self.panel_shown() {
            (self.panel.held, self.panel.drag) = (None, None);
            return;
        }
        if fits(self.prefs.panel_width, area.width()) {
            self.panel.squeezed = None;
        }
        if let Some(width) = self.panel_width(area) {
            self.open_panel(area, width, t);
        }
        self.panel_edge(area, t);
    }

    /// Decided together with the canvas, so that a press never goes to both, or to neither.
    pub fn take_edge(&mut self) {
        let primary = self.ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary));
        if primary && matches!(self.canvas.gesture, Gesture::None) && !self.chrome.modal() {
            self.panel.held = self.pressed_at().filter(|p| self.ctx.layer_id_at(*p) == Some(edge_layer()));
        }
    }

    /// The edge of the open panel, or the line: what is dragged, and what a click opens.
    fn panel_edge(&mut self, area: Rect, t: &'static Tokens) {
        let open = self.panel_width(area);
        let x = area.max.x - open.unwrap_or(0.0);
        let reach = Rect::from_x_y_ranges(if open.is_some() { x - REACH..=x + REACH } else { x - GRIP..=x }, area.y_range());
        let id = edge_layer().id;
        // above the panel, also after a click in that
        self.ctx.move_to_top(LayerId::new(Order::Middle, id));
        let calm = matches!(self.canvas.gesture, Gesture::None) && !self.chrome.modal();
        let pointer = self.ctx.input(|i| i.pointer.latest_pos());
        Area::new(id).order(Order::Middle).fixed_pos(reach.min).constrain(false).show(&self.ctx.clone(), |ui| {
            ui.set_min_size(reach.size());
            let r = ui.interact(reach, id.with("drag"), Sense::click_and_drag());
            let near = calm && if open.is_some() { r.hovered() } else { pointer.is_some_and(|p| area.contains(p) && p.x > area.max.x - NEAR) };
            let lit = self.ctx.animate_bool_with_time(id.with("lit"), near || self.panel.dragging(), theme::FADE_TIME);
            if open.is_some() {
                ui.painter().vline(x, area.y_range(), Stroke::new(1.0, t.border));
                ui.painter().vline(x, area.y_range(), Stroke::new(3.0, t.accent.gamma_multiply(lit)));
            } else {
                let line = Rect::from_min_max(pos2(x - egui::lerp(LINE..=LINE_LIT, lit), area.min.y), area.max);
                ui.painter().rect_filled(line, 0.0, t.muted.gamma_multiply(FAINT).lerp_to_gamma(t.accent, lit));
            }

            // the window can still be made larger from its own edge and corners
            let from = self.panel.held.or(pointer);
            let window = from.and_then(|p| self.window_edge(area, p)).filter(|d| match d {
                egui::ResizeDirection::East => open.is_none() && from.is_some_and(|p| p.x > area.max.x - WINDOW_PART),
                _ => true,
            });
            if r.hovered() || self.panel.dragging() {
                self.ctx.set_cursor_icon(match window {
                    Some(d) if !self.panel.dragging() => crate::canvas::resize_icon(d),
                    _ => CursorIcon::ResizeHorizontal,
                });
            }
            let down = self.ctx.input(|i| i.pointer.primary_down());
            if let (Some(from), Some(p)) = (self.panel.held, pointer) {
                if (p - from).length() > DRAG_START {
                    self.panel.held = None;
                    if let Some(d) = window {
                        self.ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
                    } else {
                        self.panel.drag = Some(Drag { grip: x - from.x, before: self.prefs.panel_width });
                    }
                } else if !down {
                    self.panel.held = None;
                    if open.is_none() {
                        self.toggle_panel(area);
                        self.ctx.request_repaint();
                    }
                }
            }
            if let (Some(drag), Some(p)) = (self.panel.drag, pointer) {
                self.drag_panel(area, area.max.x - (p.x + drag.grip), drag.before);
                if self.panel_width(area) != open {
                    // the pictures move along in the next frame
                    self.ctx.request_repaint();
                }
                if !down {
                    self.panel.drag = None;
                    self.prefs.save();
                }
            }
        });
    }

    fn open_panel(&mut self, area: Rect, width: f32, t: &'static Tokens) {
        let rect = Rect::from_min_max(pos2(area.max.x - width, area.min.y), area.max);
        let mut out = false;
        Area::new(Id::unique("panel")).order(Order::Middle).fixed_pos(rect.min).constrain(false).show(&self.ctx.clone(), |ui| {
            ui.set_min_size(rect.size());
            ui.set_max_size(rect.size());
            ui.interact(rect, Id::unique("panel back"), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 0.0, t.surface.gamma_multiply(self.fades().surface));
            let mut ui = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(rect.min + vec2(0.0, theme::BAR), rect.max).shrink(S2)));
            let ui = &mut ui;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                for (f, name) in [(Filter::All, "All"), (Filter::Images, "Images"), (Filter::Video, "Video"), (Filter::Vector, "Vector")] {
                    let on = self.panel.filter == f;
                    let text = RichText::new(name).font(theme::sans(theme::TEXT_SM)).color(if on { t.accent } else { t.muted });
                    if ui
                        .add(egui::Button::new(text).fill(if on { t.accent.gamma_multiply(0.18) } else { Color32::TRANSPARENT }).stroke(Stroke::NONE).min_size(vec2(0.0, 24.0)))
                        .clicked()
                    {
                        self.panel.filter = f;
                    }
                }
            });
            let mut find = std::mem::take(&mut self.panel.find);
            field(ui, &mut find, HINT, f32::INFINITY);
            self.panel.find = find;
            ui.add_space(S1);
            let list: Vec<_> = self
                .doc
                .board
                .items()
                .iter()
                .rev()
                .filter_map(|i| {
                    let m = self.doc.media(i)?;
                    let fits = match self.panel.filter {
                        Filter::All => true,
                        Filter::Images => m.kind == MediaKind::Image,
                        Filter::Video => matches!(m.kind, MediaKind::Video | MediaKind::Animation),
                        Filter::Vector => m.kind == MediaKind::Vector || m.kind == MediaKind::File,
                    };
                    (fits && matches(&format!("{} {} {}", i.name, m.ext, m.name), &self.panel.find)).then(|| (i.clone(), m))
                })
                .collect();
            if list.is_empty() {
                ui.label(RichText::new(NOTHING).font(theme::sans(theme::TEXT_SM)).color(t.muted));
            }
            let (columns, cell) = columns(width);
            let high = cell * 0.8 + 20.0;
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, high, list.len().div_ceil(columns), |ui, rows| {
                for n in rows {
                    ui.horizontal(|ui| {
                        for (item, m) in list.iter().skip(n * columns).take(columns) {
                            let (r, response) = ui.allocate_exact_size(vec2(cell, high), Sense::click_and_drag());
                            let tile = Rect::from_min_size(r.min, vec2(cell, high - 20.0));
                            let on = self.doc.board.is_selected(item.id);
                            ui.painter().rect_filled(tile, theme::RADIUS, t.raised);
                            let k = self.ctx.pixels_per_point();
                            if let Some(id) = self.doc.pictures.get(m, cell * k, 1e7).filter(|_| m.kind != MediaKind::File) {
                                let s = vec2(m.width, m.height);
                                let s = s * ((tile.width() - 8.0) / s.x).min((tile.height() - 8.0) / s.y);
                                if let Some(tone) = self.doc.pictures.tone(&m.hash)
                                    && if t.dark { tone < 0.22 } else { tone > 0.85 }
                                {
                                    ui.painter().rect_filled(tile, theme::RADIUS, t.plate);
                                }
                                let mut mesh = Mesh::with_texture(id);
                                mesh.add_rect_with_uv(Rect::from_center_size(tile.center(), s), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                                ui.painter().add(Shape::mesh(mesh));
                            } else {
                                ui.painter().text(tile.center(), Align2::CENTER_CENTER, icon::FILE, theme::icon_font(20.0), t.muted);
                            }
                            let stroke = if on {
                                Stroke::new(1.5, t.accent)
                            } else if response.hovered() {
                                Stroke::new(1.0, t.border_control)
                            } else {
                                Stroke::NONE
                            };
                            ui.painter().rect_stroke(tile, theme::RADIUS, stroke, StrokeKind::Inside);
                            let kind = match m.kind {
                                MediaKind::Image => icon::IMAGE,
                                MediaKind::Video | MediaKind::Animation => icon::FILM,
                                _ => icon::VECTOR,
                            };
                            ui.painter().text(pos2(r.min.x + 7.0, r.max.y - 9.0), Align2::CENTER_CENTER, kind, theme::icon_font(11.0), t.muted);
                            let g = elide(ui.painter(), &item.name, theme::sans(theme::TEXT_SM - 1.0), t.muted, cell - 18.0);
                            ui.painter().galley(pos2(r.min.x + 16.0, r.max.y - 9.0 - g.size().y / 2.0), g, t.muted);

                            let held = self.ctx.input(|i| i.modifiers);
                            if response.clicked() {
                                if !held.command {
                                    self.go_to(area, item.id);
                                }
                                self.doc.board.select(Some(item.id), held.command);
                                if !held.command {
                                    self.focus(area, false);
                                }
                            }
                            if response.secondary_clicked()
                                && let Some(p) = response.interact_pointer_pos()
                            {
                                if !on {
                                    self.doc.board.select(Some(item.id), false);
                                }
                                self.chrome.open_menu(p);
                            }
                            if response.drag_started()
                                && let Some(p) = response.interact_pointer_pos()
                            {
                                self.panel.press = Some((item.id, p));
                            }
                        }
                    });
                }
            });
            // from the panel straight into another program
            if let Some((id, from)) = self.panel.press {
                let (p, down) = self.ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
                if !down {
                    self.panel.press = None;
                } else if p.is_some_and(|p| (p - from).length() > 8.0) {
                    if !self.doc.board.is_selected(id) {
                        self.doc.board.selection = [id].into();
                    }
                    self.panel.press = None;
                    out = true;
                }
            }
        });
        if out {
            self.drag_out(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragged_far_in_it_shuts() {
        assert_eq!(dragged(300.0, 1000.0), Some(300.0));
        assert_eq!(dragged(100.0, 1000.0), Some(NARROWEST));
        assert_eq!(dragged(70.0, 1000.0), None);
        assert_eq!(dragged(990.0, 1000.0), Some(750.0));
    }

    #[test]
    fn in_a_small_window_only_the_line_is_left() {
        assert_eq!(open_width(248.0, None, 960.0), Some(248.0));
        assert_eq!(open_width(248.0, None, 400.0), None);
        // unless the user opens it there
        let by_hand = dragged(248.0, 400.0);
        assert_eq!(open_width(248.0, by_hand, 400.0), Some(160.0));
        // and the width it had comes back with the room for it
        assert_eq!(open_width(248.0, by_hand, 960.0), Some(248.0));
    }

    #[test]
    fn it_never_covers_the_smallest_window() {
        for window in [160.0, 200.0, 372.0, 500.0] {
            assert!(dragged(2000.0, window).is_some_and(|w| w <= window * 0.75));
        }
    }

    #[test]
    fn more_room_gives_more_columns() {
        assert_eq!([NARROWEST, theme::PANEL, 400.0, 720.0].map(|w| columns(w).0), [1, 2, 3, 6]);
        for w in 120..900 {
            let (n, cell) = columns(w as f32);
            assert!(cell >= THUMBNAIL - 5.0 || n == 1, "{w}: {n} of {cell}");
        }
    }
}
