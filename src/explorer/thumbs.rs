//! Small pictures of files, made on threads of their own. What is on screen comes first, and what was
//! scrolled past before its turn is never made.

use super::{Entry, MakePicture};
use crate::media::Pixels;
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Context, TextureHandle, Vec2, vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

const WORKERS: usize = 3;
/// Longest side in pixels.
const SIDES: [u32; 4] = [64, 128, 256, 512];
const KEEP: usize = 600;

type Key = (PathBuf, u32);
type Made = (Key, Stamp, Option<Pixels>);
/// The file is another one when these change.
type Stamp = (u64, Option<SystemTime>);

#[derive(Default)]
struct Line {
    waiting: Vec<(Key, Arc<Entry>)>,
    busy: HashSet<Key>,
}
#[derive(Default)]
struct Shared {
    line: Mutex<Line>,
    more: Condvar,
    stop: AtomicBool,
}

pub struct Thumb {
    /// None when there is no picture of it.
    pub picture: Option<(TextureHandle, Vec2)>,
    /// How light it is when it is see-through.
    pub tone: Option<f32>,
    stamp: Stamp,
    used: u64,
}

pub struct Thumbs {
    shared: Arc<Shared>,
    made: Receiver<Made>,
    have: HashMap<Key, Thumb>,
    wanted: Vec<(Key, Arc<Entry>)>,
    frame: u64,
}

fn stamp(e: &Entry) -> Stamp {
    (e.size, e.time)
}

impl Thumbs {
    pub fn new(ctx: &Context, make: MakePicture) -> Self {
        let shared = Arc::new(Shared::default());
        let (send, made) = unbounded();
        for _ in 0..WORKERS {
            let (shared, send, ctx) = (shared.clone(), send.clone(), ctx.clone());
            let _ = std::thread::Builder::new().name("thumbnails".into()).spawn(move || work(&shared, &send, &ctx, make));
        }
        Self { shared, made, have: HashMap::new(), wanted: vec![], frame: 0 }
    }

    pub fn begin(&mut self, ctx: &Context) {
        self.frame += 1;
        self.wanted.clear();
        while let Ok((key, stamp, pixels)) = self.made.try_recv() {
            let tone = pixels.as_ref().and_then(crate::media::tone);
            let picture = pixels.map(|p| {
                let image = egui::ColorImage::from_rgba_premultiplied([p.width as usize, p.height as usize], &p.rgba);
                (ctx.load_texture("thumbnail", image, egui::TextureOptions::LINEAR), vec2(p.width as f32, p.height as f32))
            });
            self.have.insert(key, Thumb { picture, tone, stamp, used: self.frame });
        }
        if self.have.len() > KEEP {
            let mut ages: Vec<u64> = self.have.values().map(|t| t.used).collect();
            ages.sort_unstable();
            let old = ages[ages.len() - KEEP * 3 / 4];
            self.have.retain(|_, t| t.used >= old);
        }
    }

    /// The picture of a file, and an order for it when it is not made yet.
    pub fn get(&mut self, e: &Arc<Entry>, pixels: f32) -> Option<&Thumb> {
        let side = SIDES.into_iter().find(|s| *s as f32 >= pixels).unwrap_or(SIDES[3]);
        let (now, frame) = (stamp(e), self.frame);
        let mut key = (e.path.clone(), side);
        if self.have.get(&key).is_none_or(|t| t.stamp != now) {
            self.wanted.push((key.clone(), e.clone()));
            // one of another size is better than none
            key.1 = SIDES.into_iter().rev().find(|s| self.have.get(&(key.0.clone(), *s)).is_some_and(|t| t.stamp == now))?;
        }
        let t = self.have.get_mut(&key)?;
        t.used = frame;
        Some(t)
    }

    /// After everything that is on screen has been asked for.
    pub fn end(&mut self) {
        let mut line = self.shared.line.lock().unwrap_or_else(|e| e.into_inner());
        let wanted = std::mem::take(&mut self.wanted);
        // the first one is taken from the end
        line.waiting = wanted.into_iter().rev().filter(|w| !line.busy.contains(&w.0)).collect();
        if !line.waiting.is_empty() {
            self.shared.more.notify_all();
        }
    }

    /// Everything that was asked for has been made.
    pub fn idle(&self) -> bool {
        let line = self.shared.line.lock().unwrap_or_else(|e| e.into_inner());
        line.waiting.is_empty() && line.busy.is_empty() && self.made.is_empty()
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        // under the lock, or a worker about to wait would miss it
        let _line = self.shared.line.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.more.notify_all();
    }
}

fn work(shared: &Shared, send: &Sender<Made>, ctx: &Context, make: MakePicture) {
    loop {
        let (key, entry) = {
            let mut line = shared.line.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if shared.stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(job) = line.waiting.pop() {
                    line.busy.insert(job.0.clone());
                    break job;
                }
                line = shared.more.wait(line).unwrap_or_else(|e| e.into_inner());
            }
        };
        // a broken file costs its own picture, not the thread
        let made = std::panic::catch_unwind(|| make(&entry, key.1)).unwrap_or_else(|_| Err("The file can't be read".into()));
        let made = made.inspect_err(|e| log::info!("no thumbnail of {}: {e}", entry.name)).ok();
        let _ = send.send((key.clone(), stamp(&entry), made));
        shared.line.lock().unwrap_or_else(|e| e.into_inner()).busy.remove(&key);
        ctx.request_repaint();
    }
}
