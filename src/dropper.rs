//! The dropper: press I, then click a colour or swipe across the pictures. The new palette hangs on the pointer until
//! the next click. Colours are read from the originals, never from what is on screen.

use crate::app::App;
use crate::board::{Content, FULL_CROP, Item, ItemId, Media, MediaKind, Place, Unit, rotate};
use crate::canvas::{DRAG_START, Gesture};
use crate::export;
use crate::ink::raster;
use crate::palette::{CELL, HELD_AT, Rgb, along, colour32, hex};
use crate::platform;
use crate::store::Store;
use crate::theme::{self, Tokens};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::epaint::Vertex;
use egui::{Color32, ColorImage, CursorIcon, Mesh, PointerButton, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use image::RgbaImage;
use std::collections::HashMap;
use std::sync::Arc;

/// Pixels across the loupe. As in Create: round, and the one in the middle is what you get.
const ACROSS: usize = 11;
const LOUPE: f32 = 51.0;
/// Between two samples of a swipe, on screen.
const STEP: f32 = 2.0;
/// What decoded originals may take together while picking.
const BUDGET: usize = 512 << 20;
const READERS: usize = 3;
const COPIED_FOR: f64 = 1.1;

#[derive(Clone, PartialEq)]
enum Spot {
    Colour(Rgb),
    /// In a picture that is still being read: where, 0..1.
    In(String, f32, f32),
    Nothing,
}

struct Job {
    media: Arc<Media>,
    at: f64,
}

/// Reads originals on the side while the dropper is on.
struct Reader {
    jobs: Sender<Job>,
    done: Receiver<(String, Option<Arc<RgbaImage>>)>,
    /// `None` = on its way.
    pictures: HashMap<String, Option<Arc<RgbaImage>>>,
    failed: Vec<String>,
}

impl Reader {
    fn new(store: &Store, ctx: &egui::Context) -> Self {
        let (jobs, inbox) = unbounded::<Job>();
        let (send, done) = unbounded();
        for _ in 0..READERS {
            let (inbox, send, store, ctx) = (inbox.clone(), send.clone(), store.clone(), ctx.clone());
            std::thread::spawn(move || {
                for job in inbox {
                    let read = || export::original(&store, &job.media, job.at);
                    let picture = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or_else(|_| Err("it can't be read".into()));
                    let picture = picture.inspect_err(|e| log::warn!("no colours from {}: {e}", job.media.name)).ok().map(Arc::new);
                    if send.send((job.media.hash.clone(), picture)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self { jobs, done, pictures: HashMap::new(), failed: vec![] }
    }
    fn receive(&mut self, keep: Option<&str>) {
        while let Ok((hash, picture)) = self.done.try_recv() {
            if picture.is_none() {
                self.failed.push(hash.clone());
            }
            self.pictures.insert(hash, picture);
        }
        let size = |p: &Option<Arc<RgbaImage>>| p.as_ref().map_or(0, |p| p.len());
        let mut total: usize = self.pictures.values().map(size).sum();
        if total > BUDGET {
            self.pictures.retain(|h, p| {
                let stays = total <= BUDGET || p.is_none() || keep == Some(h);
                total -= if stays { 0 } else { size(p) };
                stays
            });
        }
    }
    /// What is there now; `In` as long as nobody knows.
    fn look(&self, spot: &Spot) -> Spot {
        let Spot::In(hash, u, v) = spot else { return spot.clone() };
        if self.failed.contains(hash) {
            return Spot::Nothing;
        }
        let Some(Some(p)) = self.pictures.get(hash) else { return spot.clone() };
        let (x, y) = pixel(p, *u, *v);
        let c = p.get_pixel(x, y).0;
        if c[3] < 128 { Spot::Nothing } else { Spot::Colour([c[0], c[1], c[2]]) }
    }
}

fn pixel(p: &RgbaImage, u: f32, v: f32) -> (u32, u32) {
    (((u * p.width() as f32) as u32).min(p.width() - 1), ((v * p.height() as f32) as u32).min(p.height() - 1))
}

/// Where in the whole picture a place on the board is, 0..1.
fn in_picture(item: &Item, p: Pos2) -> (f32, f32) {
    let v = rotate(p - item.centre(), -item.rot);
    let half = item.half();
    let along = |v: f32, half: f32, scale: f32, from: f32, to: f32| {
        let part = (v / (half * 2.0).max(1e-6) + 0.5).clamp(0.0, 1.0);
        from + (to - from) * if scale < 0.0 { 1.0 - part } else { part }
    };
    let c = item.crop;
    (along(v.x, half.x, item.sx, c[0], c[2]), along(v.y, half.y, item.sy, c[1], c[3]))
}

pub struct Dropper {
    reader: Reader,
    /// Where the button went down, on screen.
    down: Option<Pos2>,
    swiping: bool,
    /// The button is up, but not every picture has been read yet.
    waiting: bool,
    /// On the board, so the view can move meanwhile.
    path: Vec<Pos2>,
    spots: Vec<Spot>,
    /// Picked with Shift held.
    kept: Vec<Rgb>,
    preview: Vec<Rgb>,
    /// What the loupe is over.
    over: Spot,
    glass: Option<TextureHandle>,
    /// Videos that play again afterwards.
    paused: Vec<String>,
}

impl Dropper {
    fn read(&mut self) {
        let keep = if let Spot::In(h, ..) = &self.over { Some(h.as_str()) } else { None };
        self.reader.receive(keep);
        for s in self.spots.iter_mut().filter(|s| matches!(s, Spot::In(..))) {
            *s = self.reader.look(s);
        }
    }
    /// What the loupe is over. None = the picture is still being read.
    pub fn found(&mut self) -> Option<Option<Rgb>> {
        self.read();
        match self.reader.look(&self.over) {
            Spot::Colour(c) => Some(Some(c)),
            Spot::Nothing => Some(None),
            Spot::In(..) => None,
        }
    }
    fn colours(&self) -> Vec<Rgb> {
        let known: Vec<Rgb> = self.spots.iter().filter_map(|s| if let Spot::Colour(c) = s { Some(*c) } else { None }).collect();
        if self.swiping { along(&known) } else { known }
    }
    /// The pixels around the one that is pointed at.
    fn grind(&mut self, ctx: &egui::Context) {
        let mut colours = vec![Color32::TRANSPARENT; ACROSS * ACROSS];
        match &self.over {
            Spot::Colour(c) => colours.fill(colour32(*c)),
            Spot::In(hash, u, v) => {
                let Some(Some(p)) = self.reader.pictures.get(hash) else { return };
                let (x, y) = pixel(p, *u, *v);
                let half = ACROSS as i64 / 2;
                for (n, c) in colours.iter_mut().enumerate() {
                    let (px, py) = (i64::from(x) + (n % ACROSS) as i64 - half, i64::from(y) + (n / ACROSS) as i64 - half);
                    if let (Ok(px), Ok(py)) = (u32::try_from(px), u32::try_from(py))
                        && px < p.width()
                        && py < p.height()
                    {
                        let q = p.get_pixel(px, py).0;
                        *c = Color32::from_rgba_unmultiplied(q[0], q[1], q[2], q[3]);
                    }
                }
            }
            Spot::Nothing => return,
        }
        let image = ColorImage::new([ACROSS, ACROSS], colours);
        match &mut self.glass {
            Some(g) => g.set(image, TextureOptions::NEAREST),
            None => self.glass = Some(ctx.load_texture("loupe", image, TextureOptions::NEAREST)),
        }
    }
}

impl App {
    pub fn start_dropper(&mut self) {
        if !self.can_pick() {
            self.say("Add a picture to pick colors from");
            return;
        }
        self.canvas.gesture = Gesture::Pick(self.new_dropper());
    }
    /// There is something on the board to pick a colour from.
    pub fn can_pick(&self) -> bool {
        self.doc.board.items().iter().any(|i| i.note().is_none() && i.list().is_none() && i.calendar().is_none() && !i.is_fence() && self.shown(i.id))
    }
    pub fn new_dropper(&self) -> Box<Dropper> {
        Box::new(Dropper {
            reader: Reader::new(&self.doc.store, &self.ctx),
            down: None,
            swiping: false,
            waiting: false,
            path: vec![],
            spots: vec![],
            kept: vec![],
            preview: vec![],
            over: Spot::Nothing,
            glass: None,
            paused: vec![],
        })
    }
    pub fn end_dropper(&mut self, d: &Dropper) {
        for hash in &d.paused {
            self.doc.players.set_playing(hash, true);
        }
    }

    /// The pen's loupe. It always finds something: where nothing lies, the colour of the board.
    pub fn loupe_over(&mut self, area: Rect, d: &mut Dropper, p: Pos2) {
        d.read();
        d.over = self.spot(area, d, p);
        if d.reader.look(&d.over) == Spot::Nothing {
            let c = self.tokens().board;
            d.over = Spot::Colour([c.r(), c.g(), c.b()]);
        }
        d.grind(&self.ctx);
    }

    fn spot(&mut self, area: Rect, d: &mut Dropper, p: Pos2) -> Spot {
        let world = self.view.to_board(area, p);
        let Some(Unit::Item(id)) = self.under(area, p) else { return Spot::Nothing };
        let Some(item) = self.doc.board.get(id) else { return Spot::Nothing };
        if let Some(colours) = item.colours() {
            return item.colour_at(world).map_or(Spot::Nothing, |n| Spot::Colour(colours[n]));
        }
        // what is drawn lies over the picture
        if let Some(k) = self.doc.board.ink(item).filter(|_| !item.ink_hidden)
            && let Some(c) = raster::colour_at(k.shown(), Place::of(item).to_own(world))
        {
            return Spot::Colour(c);
        }
        let (u, v) = in_picture(item, world);
        let Some(m) = self.doc.media(item).filter(|m| m.kind != MediaKind::File) else { return Spot::Nothing };
        if !d.reader.pictures.contains_key(&m.hash) {
            // it stands still, so what is picked is what is seen
            if self.doc.players.playing(&m.hash) {
                self.doc.players.set_playing(&m.hash, false);
                d.paused.push(m.hash.clone());
            }
            d.reader.pictures.insert(m.hash.clone(), None);
            let _ = d.reader.jobs.send(Job { at: self.doc.players.position(&m.hash), media: m.clone() });
        }
        Spot::In(m.hash.clone(), u, v)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn dropper_mouse(&mut self, area: Rect, mut d: Box<Dropper>, p: Pos2, over: bool, shift: bool, left: bool, up: bool) {
        d.read();
        d.over = if over { self.spot(area, &mut d, p) } else { Spot::Nothing };
        if left && over && !d.waiting {
            (d.down, d.swiping) = (Some(p), false);
            d.path = vec![self.view.to_board(area, p)];
            d.spots = vec![d.over.clone()];
        }
        if let Some(from) = d.down {
            d.swiping |= (p - from).length() > DRAG_START;
            if d.swiping {
                let mut way: Vec<Pos2> =
                    if left { vec![] } else { self.ctx.input(|i| i.events.iter().filter_map(|e| if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None }).collect()) };
                way.push(p);
                for to in way {
                    let last = d.path.last().map_or(to, |b| self.view.to_screen(area, *b));
                    let steps = ((to - last).length() / STEP).ceil() as usize;
                    for n in 1..=steps {
                        let s = self.spot(area, &mut d, last + (to - last) * (n as f32 / steps as f32));
                        d.spots.push(s);
                    }
                    if steps > 0 {
                        d.path.push(self.view.to_board(area, to));
                    }
                }
            }
            if up {
                d.down = None;
                d.waiting = true;
            }
        }
        d.read();
        if d.swiping {
            d.preview = d.colours();
        }
        if d.waiting && !d.spots.iter().any(|s| matches!(s, Spot::In(..))) {
            for c in d.colours() {
                if !d.kept.contains(&c) {
                    d.kept.push(c);
                }
            }
            (d.waiting, d.swiping) = (false, false);
            d.spots.clear();
            d.path.clear();
            d.preview = d.kept.clone();
        }
        if d.down.is_none() && !d.waiting && !shift && !d.kept.is_empty() {
            self.end_dropper(&d);
            self.canvas.gesture = Gesture::Carry { colours: d.kept, at: self.view.to_board(area, p) };
            self.ctx.request_repaint();
            return;
        }
        if over {
            d.grind(&self.ctx);
            let glass = !d.swiping && d.over != Spot::Nothing;
            self.ctx.set_cursor_icon(if glass { CursorIcon::None } else { CursorIcon::Crosshair });
        }
        self.canvas.gesture = Gesture::Pick(d);
    }

    // ---------- palettes on the board ----------

    /// As easy to press as any other, however far out the view is.
    fn new_palette(&self, id: ItemId, colours: Vec<Rgb>, on_card: Pos2, at: Pos2) -> Item {
        let k = 1.0 / self.view.now.zoom.max(1e-4);
        let mut item = Item {
            id,
            content: Content::Palette(vec![]),
            name: "Palette".into(),
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            sx: k,
            sy: k,
            rot: 0.0,
            crop: FULL_CROP,
            group: 0,
            tie: 0,
            fence: 0,
            ink: 0,
            ink_hidden: false,
        };
        item.set_colours(colours);
        item.hold_at(on_card, at);
        item
    }
    /// The palette that is seen there.
    fn palette_at(&self, at: Pos2) -> Option<&Item> {
        let Some(Unit::Item(id)) = self.under_point(at) else { return None };
        self.doc.board.get(id).filter(|i| i.colours().is_some())
    }
    /// Where a palette would go that is let go at `p`, when that is another canvas.
    pub fn aim_palette(&mut self, p: Pos2, at: Pos2) {
        self.canvas.drop_to = self.path_at(p).or_else(|| if self.palette_at(at).is_some() { None } else { self.doc.board.folder_at(at) });
    }
    /// On another palette the colours join that one.
    pub fn place_palette(&mut self, colours: Vec<Rgb>, on_card: Pos2, at: Pos2) {
        self.doc.board.begin();
        self.set_down(colours, on_card, at);
        self.doc.board.commit();
    }
    fn set_down(&mut self, colours: Vec<Rgb>, on_card: Pos2, at: Pos2) {
        let into = self.canvas.drop_to.take();
        if into.is_none()
            && let Some(to) = self.palette_at(at)
        {
            let (id, slot) = (to.id, to.colour_slot(at));
            self.doc.board.edit_items(&[id].into(), |i| {
                let mut all = i.colours().unwrap_or_default().to_vec();
                all.splice(slot..slot, colours.iter().copied());
                i.set_colours(all);
            });
            return;
        }
        let id = self.doc.board.new_id();
        let fence = self.fence_here(at).unwrap_or(0);
        let new = Item { group: self.doc.board.at(), fence, ..self.new_palette(id, colours, on_card, at) };
        self.doc.board.add(vec![new], vec![]);
        if let Some(to) = into {
            self.doc.board.send(&[Unit::Item(id)], to, None);
        }
        self.doc.board.selection.clear();
    }
    /// One colour is dragged to another place: in the same palette, in another one, or out to one of its own.
    pub fn move_colour(&mut self, from: ItemId, index: usize, at: Pos2) {
        let Some(mut all) = self.doc.board.get(from).and_then(Item::colours).map(<[Rgb]>::to_vec).filter(|c| index < c.len()) else { return };
        let to = if self.canvas.drop_to.is_some() { None } else { self.palette_at(at).map(|i| (i.id, i.colour_slot(at))) };
        let colour = all.remove(index);
        self.doc.board.begin();
        if let Some((_, slot)) = to.filter(|t| t.0 == from) {
            all.insert(if slot > index { slot - 1 } else { slot }, colour);
            self.doc.board.edit_items(&[from].into(), |i| i.set_colours(all.clone()));
        } else {
            self.set_down(vec![colour], HELD_AT + vec2(CELL * 0.72, 0.0), at);
            self.set_or_remove(from, all);
        }
        self.doc.board.commit();
    }
    fn set_or_remove(&mut self, id: ItemId, colours: Vec<Rgb>) {
        if colours.is_empty() {
            self.doc.board.edit(|items| items.retain(|i| i.id != id));
            self.doc.board.selection.remove(&id);
        } else {
            self.doc.board.edit_items(&[id].into(), |i| i.set_colours(colours.clone()));
        }
    }
    pub fn remove_colour(&mut self) {
        let Some((id, index)) = self.canvas.menu_colour.take() else {
            self.say("Right-click the color in a palette");
            return;
        };
        let Some(mut all) = self.doc.board.get(id).and_then(Item::colours).map(<[Rgb]>::to_vec).filter(|c| index < c.len()) else { return };
        all.remove(index);
        self.set_or_remove(id, all);
    }
    /// The colour under the pointer, when a click would copy it.
    pub fn colour_under(&self, area: Rect, p: Pos2) -> Option<(ItemId, usize)> {
        let Some(Unit::Item(id)) = self.under(area, p) else { return None };
        Some((id, self.doc.board.get(id)?.colour_at(self.view.to_board(area, p))?))
    }
    pub fn copy_colour(&mut self, (id, index): (ItemId, usize)) {
        let Some(c) = self.doc.board.get(id).and_then(Item::colours).and_then(|c| c.get(index)).copied() else { return };
        self.finish_copy();
        match platform::clipboard_write(&platform::Offer { text: Some(hex(c)), ..Default::default() }) {
            Ok(()) => {
                self.canvas.copied = Some((id, index, self.time() + COPIED_FOR));
                self.say(format!("Copied {}", hex(c)));
            }
            Err(e) => self.complain(format!("Not copied: {e}")),
        }
    }

    // ---------- drawing ----------

    pub fn draw_dropper(&self, painter: &egui::Painter, area: Rect, t: &Tokens) {
        let Some(p) = self.ctx.pointer_latest_pos() else { return };
        let target = |at: Pos2| {
            if let Some(c) = self.palette_at(at).map(|i| i.corners().map(|c| self.view.to_screen(area, c))) {
                painter.add(Shape::closed_line(c.to_vec(), Stroke::new(3.0, t.accent)));
            }
        };
        match &self.canvas.gesture {
            Gesture::Pick(d) => self.draw_pick(painter, area, d, p, t),
            Gesture::Carry { colours, at } => {
                if self.canvas.drop_to.is_none() {
                    target(*at);
                }
                self.draw_palette(painter, area, &self.new_palette(0, colours.clone(), HELD_AT, *at), t);
            }
            Gesture::Colour { from, index } => {
                let Some((item, c)) = self.doc.board.get(*from).and_then(|i| Some((i, *i.colours()?.get(*index)?))) else { return };
                if self.canvas.drop_to.is_none() {
                    target(self.view.to_board(area, p));
                }
                let side = (CELL * item.sx.abs() * self.view.now.zoom).max(16.0);
                painter.rect(Rect::from_center_size(p, Vec2::splat(side)), theme::RADIUS, colour32(c), Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
            }
            _ => {}
        }
    }

    fn draw_pick(&self, painter: &egui::Painter, area: Rect, d: &Dropper, p: Pos2, t: &Tokens) {
        if d.swiping {
            let line: Vec<Pos2> = d.path.iter().map(|b| self.view.to_screen(area, *b)).collect();
            painter.add(Shape::line(line.clone(), Stroke::new(5.0, Color32::from_black_alpha(140))));
            painter.add(Shape::line(line, Stroke::new(2.5, Color32::WHITE)));
        }
        let glass = !d.swiping && area.contains(p) && d.over != Spot::Nothing;
        if glass {
            self.draw_loupe(painter, area, d, p, t);
        }
        if !d.preview.is_empty() {
            let cell = vec2(34.0, 40.0);
            let size = vec2(cell.x * d.preview.len() as f32, cell.y);
            // above the hand while swiping, under the loupe while picking one by one
            let y = if glass { p.y + LOUPE + 42.0 } else { p.y - size.y - 22.0 };
            let y = if y < area.min.y + 4.0 { p.y + 40.0 } else { y.min(area.max.y - size.y - 4.0) };
            let x = (p.x - size.x / 2.0).clamp(area.min.x + 4.0, (area.max.x - size.x - 4.0).max(area.min.x + 4.0));
            let r = Rect::from_min_size(pos2(x, y), size);
            painter.rect_filled(r.expand(2.0), theme::RADIUS, t.menu);
            for (n, c) in d.preview.iter().enumerate() {
                painter.rect_filled(Rect::from_min_size(r.min + vec2(cell.x * n as f32, 0.0), cell), 0.0, colour32(*c));
            }
        }
    }

    pub fn draw_loupe(&self, painter: &egui::Painter, area: Rect, d: &Dropper, p: Pos2, t: &Tokens) {
        let colour = d.reader.look(&d.over);
        let ring = if let Spot::Colour(c) = colour { colour32(c) } else { t.raised };
        painter.circle_filled(p, LOUPE + 6.0, Color32::from_black_alpha(150));
        painter.circle_filled(p, LOUPE + 5.0, Color32::from_white_alpha(200));
        painter.circle_filled(p, LOUPE + 4.0, ring);
        painter.circle_filled(p, LOUPE, t.bg);
        let ready = !matches!(d.over, Spot::In(..)) || colour != d.over;
        if let Some(g) = d.glass.as_ref().filter(|_| ready) {
            painter.add(Shape::mesh(disc(g.id(), p, LOUPE)));
            let cell = LOUPE * 2.0 / ACROSS as f32;
            let r = Rect::from_center_size(p, Vec2::splat(cell));
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Outside);
            painter.rect_stroke(r.expand(1.0), 0.0, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
        }
        if let Spot::Colour(c) = colour {
            let text = painter.layout_no_wrap(hex(c), theme::code(theme::TEXT_SM), t.text);
            let mut r = Rect::from_center_size(p + vec2(0.0, LOUPE + 22.0), text.size() + vec2(14.0, 8.0));
            if r.max.y > area.max.y {
                r = r.translate(vec2(0.0, -2.0 * (LOUPE + 22.0)));
            }
            painter.rect(r, theme::RADIUS, t.menu, Stroke::new(1.0, t.border), StrokeKind::Inside);
            painter.galley(r.center() - text.size() / 2.0, text, t.text);
        }
    }

    /// The colour that a drag from here takes along.
    pub fn takes_colour(&self, area: Rect, at: Pos2) -> Option<(ItemId, usize)> {
        // one that is selected is moved as a whole, like a picture
        self.colour_under(area, at).filter(|c| !self.doc.board.is_selected(c.0))
    }
    pub fn watch_colours(&mut self, area: Rect, over: bool) {
        let now = self.time();
        self.canvas.copied = self.canvas.copied.filter(|c| c.2 > now);
        if let Some(c) = self.canvas.copied {
            self.ctx.request_repaint_after_secs((c.2 - now) as f32);
        }
        let still = over && matches!(self.canvas.gesture, Gesture::None) && !self.ctx.input(|i| i.pointer.button_down(PointerButton::Primary));
        self.canvas.pointed_colour = self.ctx.pointer_latest_pos().filter(|p| still && self.grip(area, *p).is_none()).and_then(|p| self.colour_under(area, p));
        if self.canvas.pointed_colour.is_some() {
            self.ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
    }
}

/// A round piece of a square texture.
fn disc(texture: egui::TextureId, centre: Pos2, radius: f32) -> Mesh {
    const AROUND: u32 = 72;
    let mut mesh = Mesh::with_texture(texture);
    mesh.vertices.push(Vertex { pos: centre, uv: pos2(0.5, 0.5), color: Color32::WHITE });
    for n in 0..AROUND {
        let v = Vec2::angled(std::f32::consts::TAU * n as f32 / AROUND as f32);
        mesh.vertices.push(Vertex { pos: centre + v * radius, uv: pos2(0.5, 0.5) + v * 0.5, color: Color32::WHITE });
        mesh.indices.extend([0, n + 1, (n + 1) % AROUND + 1]);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::test_item;

    #[test]
    fn the_pixel_is_the_one_that_is_seen_also_cropped_mirrored_and_turned() {
        // 100 x 50 on the board
        let mut i = test_item(1, 0.0, 0.0);
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4;
        assert!(near(in_picture(&i, pos2(-50.0, -25.0)), (0.0, 0.0)));
        assert!(near(in_picture(&i, pos2(25.0, 0.0)), (0.75, 0.5)));
        i.sx = -1.0;
        assert!(near(in_picture(&i, pos2(25.0, 0.0)), (0.25, 0.5)));
        i.crop = [0.5, 0.0, 1.0, 1.0];
        assert!(near(in_picture(&i, pos2(-25.0, 0.0)), (1.0, 0.5)));
        assert!(near(in_picture(&i, pos2(25.0, 0.0)), (0.5, 0.5)));
        i.rot = 90.0;
        assert!(near(in_picture(&i, pos2(0.0, 25.0)), (0.5, 0.5)));
    }
}
