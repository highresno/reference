//! Pictures on the graphics card. Only the size that is on screen is loaded, by worker threads, so
//! memory follows the screen and not the number of items, and the canvas never waits for a file.

use crate::board::{Media, MediaKind};
use crate::media::{self, Pixels};
use crate::store::Store;
use eframe::egui_wgpu::{RenderState, wgpu};
use egui::TextureId;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What pictures may take together. Above it, those not on screen go first.
const BUDGET: u64 = 1 << 30;
/// What has not been on screen for this long goes anyway, above a smaller sum.
const FORGET: Duration = Duration::from_secs(60);
const KEEP: u64 = 256 << 20;
const SMALLEST: u32 = 64;
/// First picture of something large: arrives fast, the sharp one follows.
const PREVIEW: u32 = 512;

pub struct Gpu {
    pub state: RenderState,
    pub max_side: u32,
    trash: Mutex<Vec<(TextureId, Option<wgpu::Texture>, u8)>>,
    /// Frames drawn. Stands still while the window is minimised.
    pub drawn: AtomicU64,
}

impl Gpu {
    pub fn new(state: RenderState) -> Self {
        let max_side = state.device.limits().max_texture_dimension_2d;
        Self { state, max_side, trash: Mutex::default(), drawn: AtomicU64::new(0) }
    }
    pub fn texture(&self, w: u32, h: u32, mips: u32) -> wgpu::Texture {
        self.state.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("media"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }
    pub fn write(&self, texture: &wgpu::Texture, level: u32, w: u32, h: u32, rgba: &[u8]) {
        self.write_part(texture, level, [0, 0], [w, h], rgba);
    }
    pub fn write_part(&self, texture: &wgpu::Texture, level: u32, [x, y]: [u32; 2], [w, h]: [u32; 2], rgba: &[u8]) {
        self.state.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture, mip_level: level, origin: wgpu::Origin3d { x, y, z: 0 }, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }
    pub fn register(&self, texture: &wgpu::Texture) -> TextureId {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.state.renderer.write().register_native_texture_with_sampler_options(
            &self.state.device,
            &view,
            wgpu::SamplerDescriptor {
                label: Some("media"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            },
        )
    }
    /// This frame may already have asked for the picture, so it goes when the frame has been shown.
    pub fn free(&self, id: TextureId, texture: Option<wgpu::Texture>) {
        self.trash.lock().unwrap().push((id, texture, 2));
    }
    /// Once a frame, before anything is drawn.
    pub fn sweep(&self) {
        self.drawn.fetch_add(1, Ordering::Relaxed);
        self.trash.lock().unwrap().retain_mut(|(id, texture, frames)| {
            *frames -= 1;
            if *frames == 0 {
                self.state.renderer.write().free_texture(id);
                if let Some(t) = texture {
                    t.destroy();
                }
            }
            *frames > 0
        });
    }
    /// Upload with every smaller size, so it stays calm and sharp when zoomed out. Worker threads only.
    fn upload(&self, p: Pixels) -> wgpu::Texture {
        let levels = 32 - p.width.max(p.height).leading_zeros();
        let texture = self.texture(p.width, p.height, levels);
        let mut now = p;
        for level in 0..levels {
            if level > 0 {
                let (w, h) = ((now.width / 2).max(1), (now.height / 2).max(1));
                match media::resize(&now, w, h, fast_image_resize::FilterType::Box) {
                    Ok(next) => now = next,
                    Err(e) => {
                        log::error!("mip level: {e}");
                        break;
                    }
                }
            }
            self.write(&texture, level, now.width, now.height, &now.rgba);
        }
        texture
    }
}

struct Loaded {
    id: TextureId,
    texture: wgpu::Texture,
    side: u32,
    cost: u64,
    used: u64,
    last: Instant,
    tone: Option<f32>,
}

pub struct Failure {
    pub error: String,
    at: Instant,
    tries: u32,
}

struct Request {
    media: Arc<Media>,
    side: u32,
    rank: f32,
}

struct Done {
    hash: String,
    side: u32,
    result: Result<(wgpu::Texture, Option<f32>), String>,
}

struct Queue {
    waiting: Mutex<Vec<Request>>,
    bell: Condvar,
    stop: AtomicBool,
}

pub struct Pictures {
    gpu: Arc<Gpu>,
    loaded: HashMap<String, Loaded>,
    pub failed: HashMap<String, Failure>,
    running: Arc<Mutex<HashSet<String>>>,
    queue: Arc<Queue>,
    done: crossbeam_channel::Receiver<Done>,
    wanted: Vec<Request>,
    frame: u64,
}

#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub textures: usize,
    pub bytes: u64,
    pub waiting: usize,
}

/// The size to load for something `pixels` long on screen.
pub fn side_for(media: &Media, pixels: f32, max: u32) -> u32 {
    let native = if media.kind == MediaKind::Vector { media::VECTOR_MAX } else { media.width.max(media.height).max(1.0) as u32 };
    let need = (pixels.clamp(1.0, 65536.0) as u32).next_power_of_two().max(SMALLEST);
    need.min(native).min(max)
}

impl Pictures {
    pub fn new(gpu: Arc<Gpu>, store: &Store, ctx: &egui::Context) -> Self {
        let queue = Arc::new(Queue { waiting: Mutex::default(), bell: Condvar::new(), stop: AtomicBool::new(false) });
        let running = Arc::new(Mutex::new(HashSet::new()));
        let (send, done) = crossbeam_channel::unbounded();
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(1).clamp(2, 12);
        for n in 0..workers {
            let (queue, running, send, gpu, store, ctx) = (queue.clone(), running.clone(), send.clone(), gpu.clone(), store.clone(), ctx.clone());
            let work = move || {
                loop {
                    let request = {
                        let mut waiting = queue.waiting.lock().unwrap();
                        loop {
                            if queue.stop.load(Ordering::Relaxed) {
                                return;
                            }
                            // sorted with the most urgent last
                            if let Some(r) = waiting.pop() {
                                running.lock().unwrap().insert(r.media.hash.clone());
                                break r;
                            }
                            waiting = queue.bell.wait(waiting).unwrap();
                        }
                    };
                    let load = || {
                        media::picture(&store, &request.media, request.side).map(|p| {
                            let tone = if request.media.alpha { media::tone(&p) } else { None };
                            (gpu.upload(p), tone)
                        })
                    };
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(load)).unwrap_or_else(|_| Err("The picture can't be read".into()));
                    let _ = send.send(Done { hash: request.media.hash.clone(), side: request.side, result });
                    ctx.request_repaint();
                }
            };
            std::thread::Builder::new().name(format!("picture {n}")).spawn(work).expect("a thread can be started");
        }
        Self { gpu, loaded: HashMap::new(), failed: HashMap::new(), running, queue, done, wanted: Vec::new(), frame: 0 }
    }

    /// Start of a frame: take in what the workers finished.
    pub fn begin(&mut self) {
        self.frame += 1;
        self.gpu.sweep();
        while let Ok(d) = self.done.try_recv() {
            self.running.lock().unwrap().remove(&d.hash);
            match d.result {
                Ok((texture, tone)) => {
                    self.failed.remove(&d.hash);
                    let id = self.gpu.register(&texture);
                    let cost = u64::from(texture.width()) * u64::from(texture.height()) * 16 / 3;
                    if let Some(old) = self.loaded.insert(d.hash, Loaded { id, texture, side: d.side, cost, used: self.frame, last: Instant::now(), tone }) {
                        self.gpu.free(old.id, Some(old.texture));
                    }
                }
                Err(e) => {
                    log::warn!("{}: {e}", d.hash);
                    let tries = self.failed.get(&d.hash).map_or(1, |f| f.tries + 1);
                    self.failed.insert(d.hash, Failure { error: e, at: Instant::now(), tries });
                }
            }
        }
    }

    /// The best picture there is right now, while the right one is being fetched.
    pub fn get(&mut self, media: &Arc<Media>, pixels: f32, rank: f32) -> Option<TextureId> {
        // a file on a sleeping disk or in a synced folder may be there next time
        let wait = self.failed.get(&media.hash).is_some_and(|f| f.at.elapsed() < Duration::from_secs(3u64.saturating_pow(f.tries).min(300)));
        let side = side_for(media, pixels, self.gpu.max_side);
        let have = self.loaded.get_mut(&media.hash).map(|l| {
            l.used = self.frame;
            l.last = Instant::now();
            (l.id, l.side)
        });
        match have {
            _ if wait => {}
            None => self.wanted.push(Request { media: media.clone(), side: if side > PREVIEW * 2 { PREVIEW } else { side }, rank: rank + 1e6 }),
            Some((_, s)) if s < side => self.wanted.push(Request { media: media.clone(), side, rank }),
            Some(_) => {}
        }
        have.map(|h| h.0)
    }

    /// How light it is, when something can be seen through it.
    pub fn tone(&self, hash: &str) -> Option<f32> {
        self.loaded.get(hash)?.tone
    }

    /// End of a frame: only what this frame asked for is worth loading.
    pub fn end(&mut self) {
        let mut wanted = std::mem::take(&mut self.wanted);
        {
            let running = self.running.lock().unwrap();
            wanted.retain(|r| !running.contains(&r.media.hash));
        }
        wanted.sort_by(|a, b| a.rank.total_cmp(&b.rank).then(a.side.cmp(&b.side)));
        wanted.dedup_by(|a, b| a.media.hash == b.media.hash);
        let any = !wanted.is_empty();
        *self.queue.waiting.lock().unwrap() = wanted;
        if any {
            self.queue.bell.notify_all();
        }
        self.trim();
    }

    fn trim(&mut self) {
        let mut total: u64 = self.loaded.values().map(|l| l.cost).sum();
        if total <= KEEP {
            return;
        }
        let mut idle: Vec<(u64, bool, String)> = self.loaded.iter().filter(|(_, l)| l.used < self.frame).map(|(h, l)| (l.used, l.last.elapsed() > FORGET, h.clone())).collect();
        idle.sort();
        for (_, old, hash) in idle {
            if total <= if old { KEEP } else { BUDGET } {
                break;
            }
            if let Some(l) = self.loaded.remove(&hash) {
                total -= l.cost;
                self.gpu.free(l.id, Some(l.texture));
            }
        }
    }

    pub fn stats(&self) -> Stats {
        Stats {
            textures: self.loaded.len(),
            bytes: self.loaded.values().map(|l| l.cost).sum(),
            waiting: self.queue.waiting.lock().unwrap().len() + self.running.lock().unwrap().len(),
        }
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.queue.stop.store(true, Ordering::Relaxed);
        self.queue.bell.notify_all();
        for l in self.loaded.values() {
            self.gpu.free(l.id, Some(l.texture.clone()));
        }
    }
}
