//! Moving pictures. Each one that plays has a thread that decodes, keeps time and writes straight to
//! its texture. The canvas only draws. What is off screen or tiny does not play.

use crate::board::{Media, MediaKind};
use crate::gpu::{Gpu, side_for};
use crate::media::{self, Pixels};
use crate::store::Store;
use eframe::egui_wgpu::wgpu;
use egui::TextureId;
use std::collections::HashMap;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_ANIMATIONS: usize = 48;
const MAX_VIDEOS: usize = 16;
/// Shorter than this on screen: the still picture is enough.
const MIN_PIXELS: f32 = 40.0;
/// Videos are never decoded larger than this.
const MAX_SIDE: u32 = 2048;
/// ffmpeg is let go when a video has been paused this long.
const REST: Duration = Duration::from_secs(4);
/// Small animations are kept decoded up to this size.
const KEEP: usize = 48 << 20;
/// Try a broken one again after this.
const AGAIN: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Wish {
    stop: bool,
    paused: bool,
    seek: Option<f64>,
    /// Show one frame although it is paused.
    one: bool,
}

#[derive(Default)]
struct Control {
    wish: Mutex<Wish>,
    bell: Condvar,
    position: AtomicU64,
    ready: AtomicBool,
    broken: AtomicBool,
}

#[derive(PartialEq, Clone, Copy)]
enum Turn {
    Show,
    /// Stop or seek: leave the current stream.
    Leave,
    /// Paused for a while: nothing needs to stand ready.
    Rest,
}

impl Control {
    /// Wait until it is time for the next frame.
    fn wait(&self, until: &mut Instant) -> Turn {
        let mut w = self.wish.lock().unwrap();
        let since = Instant::now();
        loop {
            if w.stop || w.seek.is_some() {
                return Turn::Leave;
            }
            if w.one {
                w.one = false;
                return Turn::Show;
            }
            if w.paused {
                if since.elapsed() >= REST {
                    return Turn::Rest;
                }
                w = self.bell.wait_timeout(w, REST).unwrap().0;
                *until = Instant::now();
                continue;
            }
            let now = Instant::now();
            if now >= *until {
                // behind: go on from here instead of racing to catch up
                if now - *until > Duration::from_millis(250) {
                    *until = now;
                }
                return Turn::Show;
            }
            w = self.bell.wait_timeout(w, *until - now).unwrap().0;
        }
    }
    /// Until something is wanted again.
    fn rest(&self) {
        let mut w = self.wish.lock().unwrap();
        while w.paused && !w.stop && !w.one && w.seek.is_none() {
            w = self.bell.wait(w).unwrap();
        }
    }
    fn stopped(&self) -> bool {
        self.wish.lock().unwrap().stop
    }
    fn set(&self, change: impl FnOnce(&mut Wish)) {
        change(&mut self.wish.lock().unwrap());
        self.bell.notify_all();
    }
    fn at(&self) -> f64 {
        f64::from_bits(self.position.load(Ordering::Relaxed))
    }
    fn show_at(&self, t: f64) {
        self.position.store(t.to_bits(), Ordering::Relaxed);
    }
}

struct Player {
    control: Arc<Control>,
    id: TextureId,
    texture: wgpu::Texture,
    side: u32,
    seen: u64,
    /// What is shown until the first picture of this one is there.
    before: Option<Shown>,
}
type Shown = (TextureId, wgpu::Texture);

/// What stays when a player is stopped and started again.
#[derive(Clone, Copy, Default)]
struct Memory {
    position: f64,
    paused: bool,
}

pub struct Players {
    gpu: Arc<Gpu>,
    store: Store,
    ctx: egui::Context,
    players: HashMap<String, Player>,
    memory: HashMap<String, Memory>,
    broken: HashMap<String, Instant>,
    still: std::collections::HashSet<String>,
    wanted: Vec<(Arc<Media>, f32)>,
    frame: u64,
    zoom: (f32, Option<Instant>),
}

impl Players {
    pub fn new(gpu: Arc<Gpu>, store: &Store, ctx: &egui::Context) -> Self {
        Self {
            gpu,
            store: store.clone(),
            ctx: ctx.clone(),
            players: HashMap::new(),
            memory: HashMap::new(),
            broken: HashMap::new(),
            still: Default::default(),
            wanted: Vec::new(),
            frame: 0,
            zoom: (0.0, None),
        }
    }

    /// The moving picture, if it plays. Also says that it is on screen.
    pub fn get(&mut self, media: &Arc<Media>, pixels: f32) -> Option<TextureId> {
        if pixels >= MIN_PIXELS && self.broken.get(&media.hash).is_none_or(|t| t.elapsed() > AGAIN) {
            self.wanted.push((media.clone(), pixels));
        }
        let p = self.players.get_mut(&media.hash)?;
        if p.control.ready.load(Ordering::Relaxed) {
            if let Some((id, _)) = p.before.take() {
                self.gpu.free(id, None);
            }
            return Some(p.id);
        }
        p.before.as_ref().map(|b| b.0)
    }

    pub fn end(&mut self, zoom: f32) {
        self.frame += 1;
        if self.zoom.0 != zoom {
            self.zoom = (zoom, Some(Instant::now()));
        }
        let calm = self.zoom.1.is_none_or(|t| t.elapsed() > SETTLE);
        let mut wanted = std::mem::take(&mut self.wanted);
        wanted.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (mut animations, mut videos) = (0, 0);
        self.still.clear();
        for (media, pixels) in wanted {
            let (count, limit) = if media.kind == MediaKind::Video { (&mut videos, MAX_VIDEOS) } else { (&mut animations, MAX_ANIMATIONS) };
            if *count >= limit {
                self.still.insert(media.hash.clone());
                continue;
            }
            let side = side_for(&media, pixels, MAX_SIDE);
            match self.players.get_mut(&media.hash) {
                Some(p) if p.seen == self.frame => continue,
                // the same size, or not worth a restart
                Some(p) if p.side >= side && p.side <= side * 4 || !calm => p.seen = self.frame,
                _ if !calm => self.ctx.request_repaint_after(SETTLE),
                _ => {
                    // the new size starts where the old one was
                    let before = self.stop(&media.hash);
                    self.start(&media, side, before);
                }
            }
            *count += 1;
        }
        if !calm {
            self.ctx.request_repaint_after(SETTLE);
        }
        let gone: Vec<String> = self.players.iter().filter(|(_, p)| p.seen != self.frame).map(|(h, _)| h.clone()).collect();
        for hash in gone {
            if let Some((id, _)) = self.stop(&hash) {
                self.gpu.free(id, None);
            }
        }
        for (hash, p) in &self.players {
            if p.control.broken.load(Ordering::Relaxed) {
                self.broken.insert(hash.clone(), Instant::now());
            }
        }
        // so it can start afresh
        let broken = &self.broken;
        let over: Vec<String> = self.players.keys().filter(|h| broken.get(*h).is_some_and(|t| t.elapsed() < AGAIN)).cloned().collect();
        for hash in over {
            if let Some((id, _)) = self.stop(&hash) {
                self.gpu.free(id, None);
            }
        }
    }
    /// The file is there again.
    pub fn retry(&mut self, hash: &str) {
        self.broken.remove(hash);
    }
    /// On screen but standing still: paused, or too many play already.
    pub fn stands(&self, hash: &str) -> bool {
        self.still.contains(hash) || !self.playing(hash)
    }

    fn start(&mut self, media: &Arc<Media>, side: u32, before: Option<Shown>) {
        let (w, h) = media::fit(media.width, media.height, side);
        let texture = self.gpu.texture(w, h, 1);
        let id = self.gpu.register(&texture);
        let memory = self.memory.get(&media.hash).copied().unwrap_or_default();
        let control = Arc::new(Control::default());
        control.show_at(memory.position);
        control.set(|c| {
            c.paused = memory.paused;
            c.one = true;
        });
        let job = Job {
            gpu: self.gpu.clone(),
            store: self.store.clone(),
            ctx: self.ctx.clone(),
            media: media.clone(),
            control: control.clone(),
            texture: texture.clone(),
            w,
            h,
            written: self.gpu.drawn.load(Ordering::Relaxed).into(),
        };
        let run = move || {
            let control = job.control.clone();
            let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run())).unwrap_or_else(|_| Err("panic".into()));
            if let Err(e) = played {
                log::warn!("playback: {e}");
                control.broken.store(true, Ordering::Relaxed);
            }
        };
        if std::thread::Builder::new().name("player".into()).spawn(run).is_ok() {
            self.players.insert(media.hash.clone(), Player { control, id, texture, side, seen: self.frame, before });
        }
    }

    /// Gives back the last picture it showed.
    fn stop(&mut self, hash: &str) -> Option<Shown> {
        let mut p = self.players.remove(hash)?;
        let paused = p.control.wish.lock().unwrap().paused;
        self.memory.insert(hash.into(), Memory { position: p.control.at(), paused });
        p.control.set(|c| c.stop = true);
        // the thread may be writing: the texture goes when both let go
        let now = (p.id, p.texture);
        let before = p.before.take();
        let (keep, free) = if p.control.ready.load(Ordering::Relaxed) { (Some(now), before) } else { (before, Some(now)) };
        if let Some((id, _)) = free {
            self.gpu.free(id, None);
        }
        keep
    }

    pub fn playing(&self, hash: &str) -> bool {
        match self.players.get(hash) {
            Some(p) => !p.control.wish.lock().unwrap().paused,
            None => !self.memory.get(hash).is_some_and(|m| m.paused),
        }
    }
    pub fn set_playing(&mut self, hash: &str, on: bool) {
        self.memory.entry(hash.into()).or_default().paused = !on;
        if let Some(p) = self.players.get(hash) {
            p.control.set(|c| c.paused = !on);
        }
    }
    pub fn position(&self, hash: &str) -> f64 {
        self.players.get(hash).map_or_else(|| self.memory.get(hash).map_or(0.0, |m| m.position), |p| p.control.at())
    }
    pub fn seek(&mut self, hash: &str, to: f64) {
        self.memory.entry(hash.into()).or_default().position = to.max(0.0);
        if let Some(p) = self.players.get(hash) {
            p.control.show_at(to.max(0.0));
            p.control.set(|c| {
                c.seek = Some(to.max(0.0));
                c.one = true;
            });
        }
    }
    /// One frame on or back; it pauses.
    pub fn step(&mut self, media: &Media, by: f64) {
        self.set_playing(&media.hash, false);
        if by > 0.0 && by * media.fps < 1.5 {
            if let Some(p) = self.players.get(&media.hash) {
                p.control.set(|c| c.one = true);
            }
        } else {
            self.seek(&media.hash, (self.position(&media.hash) + by).clamp(0.0, (media.duration - 0.05).max(0.0)));
        }
    }
    pub fn count(&self) -> usize {
        self.players.len()
    }
}

impl Drop for Players {
    fn drop(&mut self) {
        let all: Vec<String> = self.players.keys().cloned().collect();
        for hash in all {
            if let Some((id, _)) = self.stop(&hash) {
                self.gpu.free(id, None);
            }
        }
    }
}

struct Job {
    gpu: Arc<Gpu>,
    store: Store,
    ctx: egui::Context,
    media: Arc<Media>,
    control: Arc<Control>,
    texture: wgpu::Texture,
    w: u32,
    h: u32,
    /// Runs ahead of the frames drawn when pictures are written that nobody draws.
    written: std::cell::Cell<u64>,
}

const AHEAD: u64 = 4;

impl Job {
    fn run(&self) -> Result<(), String> {
        if self.media.kind == MediaKind::Video { self.video() } else { self.animation() }
    }
    fn show(&self, rgba: &[u8], at: f64) {
        // what is written waits in memory until a frame is drawn, and none is while the window is minimised
        while self.gpu.drawn.load(Ordering::Relaxed) + AHEAD < self.written.get() && !self.control.stopped() {
            self.ctx.request_repaint();
            std::thread::sleep(Duration::from_millis(100));
        }
        self.written.set(self.gpu.drawn.load(Ordering::Relaxed).max(self.written.get()) + 1);
        self.gpu.write(&self.texture, 0, self.w, self.h, rgba);
        self.control.show_at(at);
        self.control.ready.store(true, Ordering::Relaxed);
        self.ctx.request_repaint();
    }
    /// Where to go on after `wait` said no. None = the end.
    fn next(&self) -> Option<f64> {
        let mut w = self.control.wish.lock().unwrap();
        if w.stop { None } else { Some(w.seek.take().unwrap_or(0.0)) }
    }

    fn animation(&self) -> Result<(), String> {
        let bytes = self.store.bytes(&self.media.hash)?;
        let mut until = Instant::now();
        let mut from = self.control.at();
        // all of it from the start, as long as it is small
        let mut kept: Vec<(Vec<u8>, f64, Duration)> = Vec::new();
        let most = KEEP / (self.w as usize * self.h as usize * 4).max(1);
        loop {
            let (mut at, mut shown) = (0.0, 0);
            let mut left = false;
            let whole = from == 0.0;
            kept.clear();
            for frame in media::frames(&bytes)? {
                let Ok(frame) = frame else { break };
                let delay = media::delay(&frame);
                if at + 1e-6 >= from {
                    if self.turn(&mut until) == Turn::Leave {
                        left = true;
                        break;
                    }
                    until += delay;
                    let image = frame.into_buffer();
                    let mut p = Pixels { width: image.width(), height: image.height(), rgba: image.into_raw() };
                    media::premultiply(&mut p.rgba);
                    let p = media::resize(&p, self.w, self.h, fast_image_resize::FilterType::Bilinear)?;
                    self.show(&p.rgba, at);
                    shown += 1;
                    if whole && shown <= most {
                        kept.push((p.rgba, at, delay));
                    }
                }
                at += delay.as_secs_f64();
            }
            if left {
                match self.next() {
                    Some(t) => from = t,
                    None => return Ok(()),
                }
            } else {
                if shown == 0 && from == 0.0 {
                    return Err("no frames".into());
                }
                from = 0.0;
                if whole && kept.len() == shown {
                    return self.repeat(&kept, until);
                }
            }
        }
    }

    /// From memory, round and round.
    fn repeat(&self, frames: &[(Vec<u8>, f64, Duration)], mut until: Instant) -> Result<(), String> {
        let mut n = 0;
        loop {
            let (rgba, at, delay) = &frames[n];
            if self.turn(&mut until) == Turn::Leave {
                let Some(t) = self.next() else { return Ok(()) };
                n = frames.iter().rposition(|f| f.1 <= t + 1e-6).unwrap_or(0);
                continue;
            }
            self.show(rgba, *at);
            until += *delay;
            n = (n + 1) % frames.len();
        }
    }
    /// For what costs nothing to keep standing.
    fn turn(&self, until: &mut Instant) -> Turn {
        loop {
            match self.control.wait(until) {
                Turn::Rest => {
                    self.control.rest();
                    *until = Instant::now();
                }
                t => return t,
            }
        }
    }

    fn video(&self) -> Result<(), String> {
        let path = self.store.file(&self.media.hash)?;
        let mut buffer = vec![0u8; self.w as usize * self.h as usize * 4];
        let step = 1.0 / self.media.fps.clamp(1.0, 240.0);
        let mut until = Instant::now();
        let mut from = self.control.at();
        if self.media.duration > 0.0 && from > self.media.duration - 0.05 {
            from = 0.0;
        }
        loop {
            let large = self.media.width * self.media.height > 2.5e6;
            let mut child = Running(media::video_stream(&path, self.w, self.h, from, self.media.fps, large)?);
            let mut n = 0u32;
            let mut left = false;
            let mut rested = false;
            while media::read_frame(&mut child.0, &mut buffer) {
                let turn = self.control.wait(&mut until);
                if turn != Turn::Show {
                    left = turn == Turn::Leave;
                    rested = turn == Turn::Rest;
                    break;
                }
                until += Duration::from_secs_f64(step);
                self.show(&buffer, from + f64::from(n) * step);
                n += 1;
            }
            drop(child);
            if rested {
                self.control.rest();
                until = Instant::now();
                from += f64::from(n) * step; // the one that was next
            } else if left {
                match self.next() {
                    Some(t) => from = t,
                    None => return Ok(()),
                }
            } else {
                if n == 0 && from == 0.0 {
                    return Err("no frames".into());
                }
                from = 0.0;
            }
        }
    }
}

/// ffmpeg must never outlive its player.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
