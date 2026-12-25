//! Drawing the board.

use crate::app::App;
use crate::board::{Content, FolderId, Item, ItemId, Media, MediaKind, Unit, rotate};
use crate::canvas::{Gesture, TINY};
use crate::folderview::entered;
use crate::theme::{self, Tokens, icon};
use crate::transform::{Axis, Kind, set_crop};
use egui::{Align2, Color32, Mesh, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use std::sync::Arc;

/// Air between the outermost item and the edge of the board.
const BOARD_PAD: f32 = 32.0;

impl App {
    pub fn draw(&mut self, ui: &egui::Ui, area: Rect, over: bool) {
        let t = self.tokens();
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, t.bg);
        self.draw_board(&painter, area, t);
        self.fade(&painter, area, self.fades().ground);

        let seen = Rect::from_min_max(self.view.to_board(area, area.min), self.view.to_board(area, area.max));
        let middle = seen.center();
        let k = self.view.now.zoom * self.ctx.pixels_per_point();
        let items = self.doc.board.snapshot();
        let mut drawn = 0;
        let cropping = if let Gesture::Crop { id, .. } = self.canvas.gesture { Some(id) } else { None };
        self.canvas.titles.clear();
        // on its way to another folder it is seen above everything, also where it would lie below
        let lifted = self.canvas.drop_to.is_some();
        let below = items.iter().filter(|i| !lifted || !self.doc.board.held(i.id));
        let above = items.iter().filter(|i| lifted && self.doc.board.held(i.id));
        let order: Vec<_> = below.map(|i| (i, false)).chain(above.map(|i| (i, true))).collect();
        let mut inside: Vec<FolderId> = vec![];
        for (item, up) in order {
            if !self.shown(item.id) {
                continue;
            }
            let hidden = self.doc.board.hidden_in(item.id);
            let mut around = self.doc.board.around(item);
            if up {
                around.retain(|f| self.doc.board.on_the_move(*f));
            }
            // nothing is seen of folders in a closed one
            if let Some(n) = around.iter().position(|f| hidden == Some(*f)) {
                around.truncate(n + 1);
            }
            for f in &around[entered(&around, &inside)..] {
                self.draw_folder(&painter, area, *f, k, middle, t);
            }
            inside = around;
            if hidden.is_some() || !item.bounds().intersects(seen) {
                continue;
            }
            drawn += 1;
            match &item.content {
                Content::Note(text) => {
                    // the one being written is drawn by its editor
                    if self.canvas.note.as_ref().is_none_or(|n| n.0 != item.id) {
                        self.draw_note(&painter, area, item, text, t);
                    }
                }
                Content::Media(hash) => {
                    let Some(m) = self.doc.store.media(hash) else { continue };
                    if cropping == Some(item.id) {
                        let mut full = (**item).clone();
                        set_crop(&mut full, crate::board::FULL_CROP);
                        self.draw_media(&painter, area, &full, &m, k, middle, t);
                        let quad = full.corners().map(|c| self.view.to_screen(area, c));
                        painter.add(Shape::convex_polygon(quad.to_vec(), t.dim, Stroke::NONE));
                    }
                    self.draw_media(&painter, area, item, &m, k, middle, t);
                }
            }
        }
        self.canvas.drawn = drawn;
        self.draw_overlay(&painter, area, over, cropping, t);
    }

    /// The board is exactly as large as what lies on it, and shrinks when something is removed.
    fn draw_board(&mut self, painter: &egui::Painter, area: Rect, t: &Tokens) {
        if self.clean {
            return;
        }
        let Some(b) = self.shown_bounds().map(|b| b.expand(BOARD_PAD)) else {
            self.canvas.edge = None;
            return;
        };
        let now = self.canvas.edge.unwrap_or(b);
        let e = 1.0 - (-self.ctx.input(|i| i.stable_dt).min(0.05) / 0.045).exp();
        let mix = |a: Pos2, b: Pos2| a + (b - a) * e;
        let mut next = Rect::from_min_max(mix(now.min, b.min), mix(now.max, b.max));
        let off = (next.min - b.min).length() + (next.max - b.max).length();
        if off * self.view.now.zoom < 0.5 {
            next = b;
        } else {
            self.ctx.request_repaint();
        }
        self.canvas.edge = Some(next);
        painter.rect(self.view.rect_to_screen(area, next), theme::RADIUS_POPOVER, t.board, Stroke::new(1.0, t.border), StrokeKind::Inside);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_media(&mut self, painter: &egui::Painter, area: Rect, item: &Item, m: &Arc<Media>, k: f32, middle: Pos2, t: &Tokens) {
        let quad = item.corners().map(|c| self.view.to_screen(area, c));
        // how many pixels the whole picture would take
        let pixels = (item.w * item.sx.abs()).max(item.h * item.sy.abs()) * k;
        let rank = item.half().length() - (item.centre() - middle).length();
        let still = if m.kind == MediaKind::File { None } else { self.doc.pictures.get(m, pixels, rank) };
        let moving = if matches!(m.kind, MediaKind::Video | MediaKind::Animation) { self.doc.players.get(m, pixels) } else { None };
        let Some(id) = moving.or(still) else {
            painter.add(Shape::convex_polygon(quad.to_vec(), t.raised, Stroke::NONE));
            let r = self.view.rect_to_screen(area, item.bounds());
            if r.width() > 60.0 && (m.kind == MediaKind::File || self.doc.pictures.failed.contains_key(&m.hash)) {
                let missing = self.doc.store.missing(m);
                let p = painter.with_clip_rect(r.intersect(area));
                p.text(r.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, icon::FILE, theme::icon_font(28.0), t.muted);
                p.text(r.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, &m.name, theme::sans(theme::TEXT_SM), t.muted);
                if missing {
                    p.text(r.center() + vec2(0.0, 36.0), Align2::CENTER_CENTER, "The file was moved", theme::sans(theme::TEXT_SM), t.danger);
                }
            }
            return;
        };
        // black lines on a dark board, or white ones on a light, would not be seen
        if let Some(tone) = self.doc.pictures.tone(&m.hash)
            && if t.dark { tone < 0.22 } else { tone > 0.85 }
        {
            painter.add(Shape::convex_polygon(quad.to_vec(), t.plate, Stroke::NONE));
        }
        let c = item.crop;
        let (u0, u1) = if item.sx < 0.0 { (c[2], c[0]) } else { (c[0], c[2]) };
        let (v0, v1) = if item.sy < 0.0 { (c[3], c[1]) } else { (c[1], c[3]) };
        let mut mesh = Mesh::with_texture(id);
        for (p, uv) in quad.into_iter().zip([pos2(u0, v0), pos2(u1, v0), pos2(u1, v1), pos2(u0, v1)]) {
            mesh.vertices.push(egui::epaint::Vertex { pos: p, uv, color: Color32::WHITE });
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);
        painter.add(Shape::mesh(mesh));
        let r = Rect::from_points(&quad);
        if matches!(m.kind, MediaKind::Video | MediaKind::Animation) && !self.clean && r.width().min(r.height()) > 72.0 && self.doc.players.stands(&m.hash) {
            let at = quad[0] + rotate(vec2(18.0, 18.0), item.rot);
            painter.circle_filled(at, 11.0, Color32::from_black_alpha(150));
            painter.text(at, Align2::CENTER_CENTER, icon::PLAY, theme::icon_font(11.0), Color32::WHITE);
        }
    }

    fn draw_overlay(&mut self, painter: &egui::Painter, area: Rect, over: bool, cropping: Option<ItemId>, t: &Tokens) {
        let screen = |c: [Pos2; 4]| c.map(|c| self.view.to_screen(area, c));
        let outline = |c: [Pos2; 4], width: f32, colour: Color32| {
            painter.add(Shape::closed_line(c.to_vec(), Stroke::new(width + 2.0, t.halo)));
            painter.add(Shape::closed_line(c.to_vec(), Stroke::new(width, colour)));
        };
        if let Some(i) = cropping.and_then(|id| self.doc.board.get(id)) {
            let c = screen(i.corners());
            outline(c, 1.5, t.accent);
            for n in 0..4 {
                for p in [c[n], c[n] + (c[(n + 1) % 4] - c[n]) / 2.0] {
                    painter.rect(Rect::from_center_size(p, Vec2::splat(8.0)), 1.0, t.accent, Stroke::new(1.0, t.on_accent), StrokeKind::Outside);
                }
            }
            return;
        }
        let still = matches!(self.canvas.gesture, Gesture::None | Gesture::Press { .. });
        // only the pictures while the pointer is somewhere else
        let here = self.ctx.input(|i| i.pointer.latest_pos()).is_some_and(|p| area.contains(p));
        if self.clean || still && !here && self.bench.is_none() {
            return;
        }
        if still
            && over
            && let Some(c) = self.canvas.hover.filter(|h| !self.is_picked(*h)).and_then(|h| self.outline_of(h))
        {
            outline(screen(c), 1.0, t.accent.gamma_multiply(0.7));
        }
        if let Some(c) = self.canvas.drop_to.flatten().and_then(|f| self.outline_of(Unit::Folder(f))) {
            outline(screen(c), 2.0, t.accent);
        }
        let units = self.doc.board.selected_units();
        let many = units.len() > 1;
        for u in units {
            if let Unit::Item(i) = u
                && !self.shown(i)
            {
                continue;
            }
            if let Some(c) = self.outline_of(u) {
                outline(screen(c), if many { 1.0 } else { 1.5 }, t.accent);
            }
        }
        if still || matches!(self.canvas.gesture, Gesture::Scrub { .. }) {
            if let Some(c) = self.selection_corners().map(screen)
                && (c[0] - c[1]).length().min((c[1] - c[2]).length()) >= TINY
            {
                if many {
                    painter.add(Shape::closed_line(c.to_vec(), Stroke::new(1.0, t.accent)));
                }
                for p in c {
                    painter.rect(Rect::from_center_size(p, Vec2::splat(8.0)), 1.0, t.accent, Stroke::new(1.0, t.on_accent), StrokeKind::Outside);
                }
            }
            if let Some((hash, r)) = self.scrub_bar(area)
                && let Some(m) = self.doc.store.media(&hash)
            {
                self.draw_scrub(painter, &hash, r, m.duration);
            }
        }
        match &self.canvas.gesture {
            Gesture::Box { from, .. } => {
                if let Some(p) = self.ctx.pointer_latest_pos() {
                    let r = Rect::from_two_pos(self.view.to_screen(area, *from), p);
                    painter.rect(r, 0.0, t.accent.gamma_multiply(0.14), Stroke::new(1.0, t.accent), StrokeKind::Inside);
                }
            }
            Gesture::Transform(tr) => {
                for (axis, at) in &self.canvas.guides {
                    let p = self.view.to_screen(area, pos2(*at, *at));
                    let line = if *axis == Axis::X { [pos2(p.x, area.min.y), pos2(p.x, area.max.y)] } else { [pos2(area.min.x, p.y), pos2(area.max.x, p.y)] };
                    painter.line_segment(line, Stroke::new(1.0, t.accent));
                }
                if let Some(a) = tr.axis {
                    let p = self.view.to_screen(area, tr.pivot);
                    // scaling follows the item's own sides when it is alone
                    let turned = if tr.kind == Kind::Scale && tr.start.len() == 1 { tr.start.values().next().map_or(0.0, |i| i.rot) } else { 0.0 };
                    let far = area.width() + area.height();
                    let along = rotate(if a == Axis::X { vec2(far, 0.0) } else { vec2(0.0, far) }, turned);
                    painter.line_segment([p - along, p + along], Stroke::new(1.0, t.accent.gamma_multiply(0.5)));
                }
                if let (Some(label), Some(p)) = (&self.canvas.label, self.ctx.pointer_latest_pos()) {
                    let g = painter.layout_no_wrap(label.clone(), theme::code(theme::TEXT_SM), t.text);
                    let r = Rect::from_min_size(p + vec2(18.0, 18.0), g.size() + vec2(16.0, 10.0));
                    let r = r.translate(vec2((area.max.x - r.max.x).min(0.0), (area.max.y - r.max.y).min(0.0)));
                    painter.rect(r, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    painter.galley(r.min + vec2(8.0, 5.0), g, t.text);
                }
            }
            _ => {}
        }
    }

    fn draw_scrub(&self, painter: &egui::Painter, hash: &str, r: Rect, duration: f64) {
        painter.rect_filled(r.expand2(vec2(6.0, 2.0)), theme::RADIUS_POPOVER, Color32::from_black_alpha(150));
        let at = (self.doc.players.position(hash) / duration).clamp(0.0, 1.0) as f32;
        let y = r.center().y;
        let line = |a: f32, b: f32, c: Color32| painter.line_segment([pos2(a, y), pos2(b, y)], Stroke::new(3.0, c));
        line(r.min.x, r.max.x, Color32::from_white_alpha(70));
        let x = r.min.x + r.width() * at;
        // on a dark plate in both themes
        let accent = theme::DARK.accent;
        line(r.min.x, x, accent);
        painter.circle_filled(pos2(x, y), 5.0, accent);
    }
}
