//! Folders as they are seen: the frame, the name on it, and what a closed one shows of its contents.

use crate::app::App;
use crate::board::{Folder, FolderId, Frame, Item, Unit};
use crate::theme::{self, Tokens, icon};
use crate::transform::set_crop;
use egui::{Align2, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

/// The name can be read however far out the view is.
const LEAST_TITLE: f32 = 18.0;
/// Narrower than this on screen there is only the frame.
const NARROW: f32 = 28.0;

/// Where the name of a folder is on the screen, as last drawn.
pub struct Title {
    pub id: FolderId,
    strip: Rect,
    arrow: Rect,
    name: Rect,
}

impl App {
    pub fn draw_folder(&mut self, painter: &egui::Painter, area: Rect, id: FolderId, k: f32, middle: Pos2, t: &Tokens) {
        let (Some(frame), Some(folder)) = (self.doc.board.frame(id), self.doc.board.folder(id).cloned()) else { return };
        let r = self.view.rect_to_screen(area, frame.rect);
        if self.clean && !folder.closed || !r.expand(LEAST_TITLE).intersects(area) {
            return;
        }
        painter.rect(r, theme::RADIUS_POPOVER.min(r.width() * 0.1), t.raised, Stroke::new(1.0, t.border), StrokeKind::Inside);
        if folder.closed {
            self.draw_contents(painter, area, id, frame, k, middle, t);
        }
        if r.width() >= NARROW {
            self.draw_title(painter, &folder, frame.title * self.view.now.zoom, r, t);
        }
    }

    fn draw_title(&mut self, painter: &egui::Painter, folder: &Folder, high: f32, r: Rect, t: &Tokens) {
        let h = high.max(LEAST_TITLE);
        // where there is no room for it, it stands above the frame instead of on what is in it
        let strip = Rect::from_min_max(pos2(r.min.x, r.min.y + high - h), pos2(r.max.x, r.min.y + high));
        let size = (h * 0.55).clamp(theme::TEXT_SM - 1.0, 40.0).round();
        let edge = size * 0.6;
        let arrow = Rect::from_min_size(strip.min, vec2(edge + size + edge * 0.5, h));
        let name = crate::chrome::elide(painter, &folder.name, theme::medium(size), t.text, strip.max.x - arrow.max.x - edge);
        let name_at = Rect::from_min_size(pos2(arrow.max.x, strip.center().y - name.size().y / 2.0), name.size());
        if h > high {
            // almost room enough: the whole frame grows a little, without a step in its edge
            let plate = Rect::from_min_max(strip.min, pos2(if h > high * 1.6 { (name_at.max.x + edge).min(strip.max.x) } else { strip.max.x }, strip.max.y));
            painter.rect_filled(plate, theme::RADIUS, t.raised);
        }
        let glyph = if folder.closed { icon::RIGHT } else { icon::DOWN };
        painter.text(pos2(strip.min.x + edge + size / 2.0, strip.center().y), Align2::CENTER_CENTER, glyph, theme::icon_font(size), t.muted);
        painter.galley(name_at.min, name, t.text);
        let count = painter.layout_no_wrap(self.doc.board.members(folder.id).len().to_string(), theme::sans(size), t.muted);
        if name_at.max.x + count.size().x + edge * 3.0 < strip.max.x {
            painter.galley(pos2(strip.max.x - edge - count.size().x, strip.center().y - count.size().y / 2.0), count, t.muted);
        }
        self.canvas.titles.push(Title { id: folder.id, strip, arrow, name: name_at });
    }

    /// The first four things in a closed folder.
    fn draw_contents(&mut self, painter: &egui::Painter, area: Rect, id: FolderId, frame: Frame, k: f32, middle: Pos2, t: &Tokens) {
        let members = self.doc.board.members(id);
        let first: Vec<Item> = self.doc.board.reading_order(|i| members.contains(&i.id) && i.media().is_some()).into_iter().take(4).collect();
        let inside = frame.inside();
        if first.is_empty() {
            let r = self.view.rect_to_screen(area, inside);
            painter.text(r.center(), Align2::CENTER_CENTER, icon::FOLDER, theme::icon_font((r.height() * 0.4).clamp(1.0, 64.0).round()), t.muted);
        }
        let (across, down) = match first.len() {
            0 | 1 => (1, 1),
            2 => (2, 1),
            _ => (2, 2),
        };
        let gap = frame.pad * 0.6;
        let cell = (inside.size() - vec2(gap * (across - 1) as f32, gap * (down - 1) as f32)) / vec2(across as f32, down as f32);
        for (n, mut item) in first.into_iter().enumerate() {
            let Some(m) = self.doc.media(&item) else { continue };
            let at = inside.min + vec2((n % across) as f32 * (cell.x + gap), (n / across) as f32 * (cell.y + gap)) + cell / 2.0;
            fill_cell(&mut item, at, cell);
            self.draw_media(painter, area, &item, &m, k, middle, t);
        }
    }

    /// What is seen at a point on the screen: an item, or the folder around it where there is none.
    pub fn under(&self, area: Rect, p: Pos2) -> Option<Unit> {
        let world = self.view.to_board(area, p);
        let board = &self.doc.board;
        let on = |f: &FolderId| {
            let open = !self.clean || board.folder(*f).is_some_and(|f| f.closed);
            open && (board.frame(*f).is_some_and(|f| f.rect.contains(world)) || self.canvas.titles.iter().any(|t| t.id == *f && t.strip.contains(p)))
        };
        let mut inside: Vec<FolderId> = vec![];
        for i in board.items().iter().rev() {
            let around = board.around(i);
            // behind everything in a folder is the folder
            while let Some(f) = inside.last().filter(|f| !around.contains(f)) {
                if on(f) {
                    return Some(Unit::Folder(*f));
                }
                inside.pop();
            }
            if let Some(f) = board.hidden_in(i.id) {
                inside = around.into_iter().take_while(|a| *a != f).collect();
                if on(&f) {
                    return Some(Unit::Folder(f));
                }
                continue;
            }
            if self.shown(i.id) && i.contains(world) {
                return Some(Unit::Item(i.id));
            }
            inside = around;
        }
        inside.iter().rev().find(|f| on(f)).map(|f| Unit::Folder(*f))
    }

    pub fn title_arrow(&self, p: Pos2) -> Option<FolderId> {
        self.canvas.titles.iter().rev().find(|t| t.arrow.contains(p)).map(|t| t.id)
    }
    pub fn title_name(&self, p: Pos2) -> Option<FolderId> {
        self.canvas.titles.iter().rev().find(|t| t.name.contains(p)).map(|t| t.id)
    }

    pub fn is_picked(&self, unit: Unit) -> bool {
        match unit {
            Unit::Item(i) => self.doc.board.is_selected(i),
            Unit::Folder(f) => self.doc.board.members(f).iter().all(|i| self.doc.board.is_selected(*i)),
        }
    }
    pub fn pick(&mut self, unit: Option<Unit>, toggle: bool) {
        match unit {
            Some(Unit::Folder(f)) => self.doc.board.pick_folder(f, toggle),
            Some(Unit::Item(i)) => self.doc.board.select(Some(i), toggle),
            None => self.doc.board.select(None, toggle),
        }
    }

    pub fn toggle_folder(&mut self, id: FolderId) {
        let closed = self.doc.board.folder(id).is_some_and(|f| f.closed);
        self.doc.board.close_folder(id, !closed);
        self.doc.board.pick_folder(id, false);
    }
    pub fn ask_folder_name(&mut self, id: FolderId) {
        self.doc.board.pick_folder(id, false);
        self.chrome.ask_name(self.doc.board.folder(id).map(|f| f.name.clone()).unwrap_or_default());
    }

    /// Outlines of what is selected or pointed at, straight around folders.
    pub fn outline_of(&self, unit: Unit) -> Option<[Pos2; 4]> {
        if let Unit::Item(i) = unit
            && self.doc.board.hidden_in(i).is_none()
        {
            return self.doc.board.get(i).map(|i| i.corners());
        }
        self.doc.board.place_of(unit).map(|b| [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom()])
    }

    /// Something that came from outside is put where it was dropped, in a folder too.
    pub fn into_folder(&self, folder: Option<FolderId>, items: &mut [Item], folders: &mut [Folder]) {
        let Some(id) = folder.filter(|f| self.doc.board.folder(*f).is_some()) else { return };
        let shift = self.doc.board.below(Some(id), crate::board::union(items.iter().map(|i| i.bounds())));
        for i in items {
            i.set_centre(i.centre() + shift);
            if i.group == 0 {
                i.group = id;
            }
        }
        for f in folders.iter_mut().filter(|f| f.parent == 0) {
            f.parent = id;
        }
    }
}

/// Upright in the middle of the cell. Pictures fill it, the rest is shown whole.
fn fill_cell(item: &mut Item, at: Pos2, cell: Vec2) {
    item.rot = 0.0;
    let size = item.half() * 2.0;
    let (kx, ky) = (cell.x / size.x.max(1e-3), cell.y / size.y.max(1e-3));
    let k = kx.max(ky);
    item.sx *= k;
    item.sy *= k;
    let c = item.crop;
    let (w, h) = ((c[2] - c[0]) * (kx / k), (c[3] - c[1]) * (ky / k));
    let (x, y) = ((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
    set_crop(item, [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]);
    item.set_centre(at);
}

/// How many of the folders around this item were already around the one before it.
pub fn entered(now: &[FolderId], before: &[FolderId]) -> usize {
    now.iter().zip(before).take_while(|(a, b)| a == b).count()
}
