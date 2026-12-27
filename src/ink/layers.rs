//! Drawings on the graphics card. Each is kept as large as it is seen, made on the side, and drawn again only when a line
//! was added or it is seen at another size. Close up there is a second one of just the part in the window.
//! The line that is being drawn has a layer of its own, which stays until the others have it too.

use super::raster::{self, Mask, Part, Plane, Walker};
use super::{InkId, Stroke, Strokes};
use crate::app::App;
use crate::board::{Item, ItemId, Place};
use crate::canvas::Gesture;
use crate::folderview::Frame;
use crate::gpu::Gpu;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui_wgpu::wgpu;
use egui::{Color32, Mesh, Painter, Rect, Shape, TextureId, pos2};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SMALLEST: f32 = 64.0;
/// The longest side of a whole drawing. Closer than this only the part that is seen is made.
const WHOLE: f32 = 2048.0;
const MOST: u32 = 4096;
/// Not seen for this long: gone.
const FORGET: Duration = Duration::from_secs(20);
/// What the worker keeps to add the next line to.
const KEPT: usize = 4;
const TILE: usize = 128;

struct Layer {
    strokes: Strokes,
    plane: Plane,
    id: TextureId,
    texture: wgpu::Texture,
}
struct Pair {
    whole: Option<Layer>,
    close: Option<Layer>,
    seen: Instant,
}

struct Job {
    ink: InkId,
    close: bool,
    strokes: Strokes,
    plane: Plane,
}

pub struct Layers {
    gpu: Arc<Gpu>,
    kept: HashMap<InkId, Pair>,
    /// On its way.
    asked: HashMap<(InkId, bool), (Strokes, Plane)>,
    jobs: Sender<Job>,
    done: Receiver<(Job, wgpu::Texture)>,
    /// The line under the pen.
    pub live: Option<Live>,
    drying: Vec<Live>,
}

/// More of the same drawing is only added; everything else is made from the start.
fn make(kept: &mut Vec<(Job, Vec<u8>)>, job: Job) -> (Job, Vec<u8>) {
    let more = |old: &Job| {
        old.ink == job.ink
            && old.close == job.close
            && old.plane == job.plane
            && old.strokes.len() <= job.strokes.len()
            && old.strokes.iter().zip(job.strokes.iter()).all(|(a, b)| Arc::ptr_eq(a, b))
    };
    let (from, mut pixels) = match kept.iter().position(|(j, _)| more(j)) {
        Some(n) => {
            let (old, pixels) = kept.remove(n);
            (old.strokes.len(), pixels)
        }
        None => (0, vec![0; job.plane.w * job.plane.h * 4]),
    };
    raster::paint(&mut pixels, job.plane, &job.strokes[from..]);
    kept.retain(|(j, _)| (j.ink, j.close) != (job.ink, job.close));
    kept.truncate(KEPT - 1);
    (job, pixels)
}

impl Layers {
    pub fn new(gpu: Arc<Gpu>, ctx: &egui::Context) -> Self {
        let (jobs, inbox) = unbounded::<Job>();
        let (send, done) = unbounded();
        let (card, ctx) = (gpu.clone(), ctx.clone());
        let work = move || {
            let mut kept = vec![];
            while let Ok(first) = inbox.recv() {
                // only the newest of each is still wanted
                let mut waiting = vec![first];
                for next in inbox.try_iter() {
                    waiting.retain(|j: &Job| (j.ink, j.close) != (next.ink, next.close));
                    waiting.push(next);
                }
                for job in waiting {
                    let (job, pixels) = make(&mut kept, job);
                    let (w, h) = (job.plane.w as u32, job.plane.h as u32);
                    let texture = card.texture(w, h, 1);
                    card.write(&texture, 0, w, h, &pixels);
                    let copy = Job { strokes: job.strokes.clone(), ..job };
                    kept.insert(0, (copy, pixels));
                    if send.send((job, texture)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        };
        std::thread::Builder::new().name("drawings".into()).spawn(work).expect("a thread can be started");
        Self { gpu, kept: HashMap::new(), asked: HashMap::new(), jobs, done, live: None, drying: vec![] }
    }

    /// Start of a frame.
    pub fn begin(&mut self) {
        while let Ok((job, texture)) = self.done.try_recv() {
            let key = (job.ink, job.close);
            if self.asked.get(&key).is_some_and(|(s, p)| Arc::ptr_eq(s, &job.strokes) && *p == job.plane) {
                self.asked.remove(&key);
            }
            let id = self.gpu.register(&texture);
            let pair = self.kept.entry(job.ink).or_insert(Pair { whole: None, close: None, seen: Instant::now() });
            let place = if job.close { &mut pair.close } else { &mut pair.whole };
            if let Some(old) = place.replace(Layer { strokes: job.strokes, plane: job.plane, id, texture }) {
                self.gpu.free(old.id, Some(old.texture));
            }
        }
        let gpu = &self.gpu;
        self.kept.retain(|_, p| {
            let stays = p.seen.elapsed() < FORGET;
            if !stays {
                for l in [p.whole.take(), p.close.take()].into_iter().flatten() {
                    gpu.free(l.id, Some(l.texture));
                }
            }
            stays
        });
    }
    /// Everything that is seen is as it should be.
    pub fn settled(&self) -> bool {
        self.asked.is_empty() && self.live.is_none() && self.drying.is_empty()
    }
    fn ask(&mut self, job: Job) {
        let key = (job.ink, job.close);
        if self.asked.get(&key).is_some_and(|(s, p)| Arc::ptr_eq(s, &job.strokes) && *p == job.plane) {
            return;
        }
        self.asked.insert(key, (job.strokes.clone(), job.plane));
        let _ = self.jobs.send(job);
    }

    /// The best there is of a drawing right now, while the right one is made. `all` is around it in its own units,
    /// `seen` the part in the window, and `need` the pixels for one unit. `rest` = the view stands still.
    fn get(&mut self, ink: InkId, strokes: &Strokes, all: Rect, seen: Rect, need: f32, rest: bool) -> Option<(TextureId, Plane)> {
        let long = all.width().max(all.height()).max(1e-6);
        let side = (long * need).max(1.0).log2().ceil().exp2().clamp(SMALLEST, WHOLE);
        let whole = Plane::over(all, side / long, MOST);
        let pair = self.kept.entry(ink).or_insert(Pair { whole: None, close: None, seen: Instant::now() });
        pair.seen = Instant::now();
        let current = |l: &Layer| Arc::ptr_eq(&l.strokes, strokes);
        let fits = |l: &Layer| l.plane.min == whole.min && l.plane.rect().expand(1.5 / l.plane.k).contains_rect(all) && (whole.k * 0.99..whole.k * 4.1).contains(&l.plane.k);
        let mut jobs = vec![];
        if pair.whole.as_ref().is_none_or(|l| !current(l) || rest && !fits(l)) {
            jobs.push(Job { ink, close: false, strokes: strokes.clone(), plane: whole });
        }
        let near = |l: &Layer| l.plane.rect().expand(1.5 / l.plane.k).contains_rect(seen) && (need * 0.7..need * 3.0).contains(&l.plane.k);
        let wants_close = long * need > WHOLE * 1.05 && seen.is_positive();
        if wants_close && rest && pair.close.as_ref().is_none_or(|l| !current(l) || !near(l)) {
            let part = seen.expand2(seen.size() * 0.2).intersect(all);
            jobs.push(Job { ink, close: true, strokes: strokes.clone(), plane: Plane::over(part, need, MOST) });
        }
        // a line that is not in it yet still has its own layer
        let gap = self.drying.iter().any(|l| l.ink == ink);
        let close = pair.close.as_ref().filter(|l| wants_close && near(l) && (gap || current(l) || !pair.whole.as_ref().is_some_and(&current)));
        let best = close.or(pair.whole.as_ref()).map(|l| (l.id, l.plane, current(l)));
        // the part that is seen first
        for j in jobs.into_iter().rev() {
            self.ask(j);
        }
        if best.is_some_and(|b| b.2) && !self.asked.keys().any(|k| k.0 == ink) {
            self.dry(ink);
        }
        best.map(|b| (b.0, b.1))
    }
    fn dry(&mut self, ink: InkId) {
        for l in self.drying.extract_if(.., |l| l.ink == ink) {
            l.free(&self.gpu);
        }
    }

    // ---------- the line under the pen ----------

    pub fn start(&mut self, on: Option<(ItemId, InkId)>, plane: Plane, stroke: Stroke, under: Option<&Strokes>) {
        self.drop_live();
        self.live = Some(Live::new(&self.gpu, on, plane, stroke, under));
    }
    pub fn flush(&mut self) {
        if let Some(l) = &mut self.live {
            l.flush(&self.gpu);
        }
    }
    pub fn drop_live(&mut self) {
        if let Some(l) = self.live.take() {
            l.free(&self.gpu);
        }
    }
    /// It is done and lies on this item now.
    pub fn keep_live(&mut self, item: ItemId, ink: InkId) {
        self.flush();
        if let Some(mut l) = self.live.take() {
            if l.under.is_some() {
                self.dry(ink); // they are in it already
            }
            (l.item, l.ink) = (Some(item), ink);
            self.drying.push(l);
        }
    }
    /// Another version is shown: what was just drawn may not be in it.
    pub fn forget_lines(&mut self, ink: InkId) {
        self.dry(ink);
    }
}

impl Drop for Layers {
    fn drop(&mut self) {
        self.drop_live();
        for l in self.drying.drain(..) {
            l.free(&self.gpu);
        }
        for l in self.kept.drain().flat_map(|(_, p)| [p.whole, p.close]).flatten() {
            self.gpu.free(l.id, Some(l.texture));
        }
    }
}

pub struct Live {
    /// None = the empty board, in its units.
    item: Option<ItemId>,
    ink: InkId,
    pub stroke: Stroke,
    walker: Walker,
    laid: usize,
    mask: Mask,
    /// The eraser takes from this; what it leaves is shown instead of the drawing.
    under: Option<Vec<u8>>,
    /// Waits to be shown.
    changed: Part,
    touched: Part,
    /// Tiles that are not empty on the card.
    filled: Vec<bool>,
    id: TextureId,
    texture: wgpu::Texture,
}

impl Live {
    fn new(gpu: &Gpu, on: Option<(ItemId, InkId)>, plane: Plane, stroke: Stroke, under: Option<&Strokes>) -> Self {
        let texture = gpu.texture(plane.w as u32, plane.h as u32, 1);
        let under = under.map(|s| raster::picture(plane, s).rgba);
        let empty = under.is_none();
        if let Some(u) = &under {
            gpu.write(&texture, 0, plane.w as u32, plane.h as u32, u);
        }
        Self {
            item: on.map(|o| o.0),
            ink: on.map_or(0, |o| o.1),
            walker: Walker::new(&stroke),
            stroke,
            laid: 0,
            mask: Mask::new(plane),
            under,
            changed: raster::NO_PART,
            touched: raster::NO_PART,
            filled: vec![!empty; plane.w.div_ceil(TILE) * plane.h.div_ceil(TILE)],
            id: gpu.register(&texture),
            texture,
        }
    }
    pub fn to(&mut self, p: [f32; 3]) {
        self.stroke.points.push(p);
        self.walker.to(p);
    }
    /// Only a straight line between these, whatever was there.
    pub fn straight(&mut self, from: [f32; 3], to: [f32; 3]) {
        if !raster::is_empty(self.touched) {
            self.mask.clear(self.touched);
            self.changed = raster::both(self.changed, self.touched);
            self.touched = raster::NO_PART;
        }
        (self.walker, self.laid) = (Walker::new(&self.stroke), 0);
        self.stroke.points.clear();
        self.to(from);
        self.to(to);
        self.walker.end();
    }
    pub fn end(&mut self) {
        self.walker.end();
    }
    fn flush(&mut self, gpu: &Gpu) {
        let part = self.mask.lay(&self.stroke, &self.walker.dabs, self.laid);
        self.laid = self.walker.dabs.len();
        self.touched = raster::both(self.touched, part);
        let all = raster::both(self.changed, part);
        self.changed = raster::NO_PART;
        if raster::is_empty(all) {
            return;
        }
        let plane = self.mask.plane;
        let across = plane.w.div_ceil(TILE);
        for ty in all[1] / TILE..all[3].div_ceil(TILE) {
            for tx in all[0] / TILE..all[2].div_ceil(TILE) {
                let p = [all[0].max(tx * TILE), all[1].max(ty * TILE), all[2].min((tx + 1) * TILE), all[3].min((ty + 1) * TILE)];
                let empty = (p[1]..p[3]).all(|y| self.mask.cover[y * plane.w + p[0]..y * plane.w + p[2]].iter().all(|c| *c <= 0.0));
                let filled = &mut self.filled[ty * across + tx];
                if empty && !*filled {
                    continue;
                }
                *filled |= !empty;
                let pixels = raster::compose(&self.mask, self.under.as_deref(), &self.stroke, p);
                gpu.write_part(&self.texture, 0, [p[0] as u32, p[1] as u32], [(p[2] - p[0]) as u32, (p[3] - p[1]) as u32], &pixels);
            }
        }
    }
    fn free(self, gpu: &Gpu) {
        gpu.free(self.id, Some(self.texture));
    }
}

impl App {
    /// What is drawn on something, over it. `item` can be seen through a lens.
    pub fn draw_ink(&mut self, painter: &Painter, f: Frame<'_>, item: &Item) {
        let layers = &self.doc.drawings;
        let lines = layers.live.iter().chain(&layers.drying).any(|l| l.item == Some(item.id));
        if item.ink_hidden || item.ink == 0 && !lines {
            return;
        }
        let place = Place::of(item);
        let clip = if item.is_drawing() { Rect::EVERYTHING } else { item.seen_box() };
        let board = Rect::from_min_max(self.view.to_board(f.area, f.area.min), self.view.to_board(f.area, f.area.max));
        let strokes = self.doc.board.ink(item).map(|i| i.shown().clone()).filter(|s| !s.is_empty());
        let mut shown: Vec<(TextureId, Plane)> = vec![];
        if let Some(s) = strokes {
            let need = f.k * place.most();
            let all = if item.is_drawing() { item.own_box().expand(2.0 / need) } else { item.own_box() };
            let seen = place.around(board).intersect(all).intersect(clip);
            let rest = !self.view.moving() && matches!(self.canvas.gesture, Gesture::None);
            shown.extend(self.doc.drawings.get(item.ink, &s, all, seen, need, rest));
        } else if self.doc.drawings.live.is_none() {
            self.doc.drawings.forget_lines(item.ink);
        }
        let layers = &self.doc.drawings;
        for l in layers.drying.iter().chain(&layers.live).filter(|l| l.item == Some(item.id)) {
            if l.under.is_some() {
                shown.clear();
            }
            shown.push((l.id, l.mask.plane));
        }
        for (id, plane) in shown {
            self.draw_layer(painter, f, place, clip, id, plane);
        }
    }
    /// The first line of a new drawing.
    pub fn draw_new_line(&self, painter: &Painter, f: Frame<'_>) {
        if let Some(l) = self.doc.drawings.live.as_ref().filter(|l| l.item.is_none()) {
            self.draw_layer(painter, f, Place::BOARD, Rect::EVERYTHING, l.id, l.mask.plane);
        }
    }
    fn draw_layer(&self, painter: &Painter, f: Frame<'_>, place: Place, clip: Rect, id: TextureId, plane: Plane) {
        let all = plane.rect();
        let r = all.intersect(clip);
        if !r.is_positive() {
            return;
        }
        let mut mesh = Mesh::with_texture(id);
        for p in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
            let uv = (p - all.min) / all.size();
            mesh.vertices.push(egui::epaint::Vertex { pos: self.view.to_screen(f.area, place.to_board(p)), uv: pos2(uv.x, uv.y), color: Color32::WHITE });
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);
        painter.add(Shape::mesh(mesh));
    }
}
