//! Reading media: what a file is, and its picture at a given size.

use crate::board::{Item, Media, MediaKind};
use crate::paths;
use crate::store::{Result, Store};
use fast_image_resize as fir;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Straight colours multiplied by alpha, as the graphics card wants them.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Sizes kept on disk, so a board opens without decoding every original.
const CACHED: [u32; 2] = [512, 2048];
/// Largest picture of a vector file.
pub const VECTOR_MAX: u32 = 8192;

pub const VIDEO: &[&str] = &["mp4", "mov", "webm", "mkv", "avi", "m4v", "wmv", "mpg", "mpeg", "mxf", "ts", "m2ts", "flv", "ogv", "3gp", "gifv"];
/// Still pictures the bundled ffmpeg reads for us.
pub const VIA_FFMPEG: &[&str] = &["avif", "heic", "heif", "jxl", "psd", "jp2", "dpx"];

// ---------- what is it ----------

fn extension_of(bytes: &[u8], name: &str) -> String {
    let given = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let head = &bytes[..bytes.len().min(1024)];
    // the content decides: files from the web often have the wrong name
    if let Ok(format) = image::guess_format(bytes)
        && let Some(e) = format.extensions_str().first()
        && !(given == "tga" || VIA_FFMPEG.contains(&given.as_str()))
    {
        return if format.extensions_str().contains(&given.as_str()) { given } else { (*e).to_string() };
    }
    if head.windows(5).any(|w| w == b"%PDF-") {
        return if given == "ai" { given } else { "pdf".into() };
    }
    if looks_like_svg(head) {
        return "svg".into();
    }
    if head.starts_with(&[0x1f, 0x8b]) && given == "svgz" {
        return given;
    }
    if head.starts_with(b"%!PS") || head.starts_with(&[0xC5, 0xD0, 0xD3, 0xC6]) {
        return if given == "ai" { given } else { "eps".into() };
    }
    if head.len() > 12 && &head[4..8] == b"ftyp" {
        return match &head[8..12] {
            b"avif" | b"avis" => "avif".into(),
            b"heic" | b"heix" | b"mif1" | b"msf1" => "heic".into(),
            b"qt  " => "mov".into(),
            _ if VIDEO.contains(&given.as_str()) => given,
            _ => "mp4".into(),
        };
    }
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return if given == "mkv" { given } else { "webm".into() };
    }
    if head.starts_with(b"8BPS") {
        return "psd".into();
    }
    given
}

pub fn looks_like_svg(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&head[..head.len().min(4096)]);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.starts_with("<svg") || ((text.starts_with("<?xml") || text.starts_with("<!--") || text.starts_with("<!DOCTYPE svg")) && text.contains("<svg"))
}

fn is_animated(bytes: &[u8], ext: &str) -> bool {
    match ext {
        "gif" => {
            // two frames are enough to know
            use image::AnimationDecoder;
            image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).is_ok_and(|d| d.into_frames().take(2).filter(|f| f.is_ok()).count() > 1)
        }
        "webp" => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).is_ok_and(|d| d.has_animation()),
        "png" | "apng" => image::codecs::png::PngDecoder::new(Cursor::new(bytes)).is_ok_and(|d| d.is_apng().unwrap_or(false)),
        _ => false,
    }
}

/// What a file is known by. An Illustrator file and a PDF can be the same bytes, but not the same file.
pub fn hash(bytes: &[u8], ext: &str) -> String {
    let mut h = blake3::Hasher::new();
    h.update(bytes);
    if ext == "ai" {
        h.update(b"ai");
    }
    h.finalize().to_hex().to_string()
}

/// How long an animation lasts and how many pictures it has.
fn length(bytes: &[u8]) -> (f64, f64) {
    let (mut time, mut n) = (0.0, 0.0);
    for f in frames(bytes).into_iter().flatten().map_while(|f| f.ok()) {
        time += delay(&f).as_secs_f64();
        n += 1.0;
    }
    if time > 0.0 { (time, n / time) } else { (0.0, 0.0) }
}

/// Find out what `bytes` is. `path` is set when it lies on this computer.
pub fn identify(bytes: &[u8], name: &str, path: Option<&Path>) -> Result<Media> {
    if bytes.is_empty() {
        return Err(format!("{name} is empty"));
    }
    let ext = extension_of(bytes, name);
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut m = Media {
        hash: hash(bytes, &ext),
        name: paths::safe_name(&if ext.is_empty() { stem } else { format!("{stem}.{ext}") }),
        kind: MediaKind::File,
        width: 512.0,
        height: 512.0,
        bytes: bytes.len() as u64,
        alpha: false,
        linked: None,
        source: None,
        url: None,
        duration: 0.0,
        fps: 0.0,
        ext,
    };
    match m.ext.as_str() {
        "svg" | "svgz" => {
            let size = svg_tree(bytes)?.size();
            (m.width, m.height, m.kind, m.alpha) = (size.width(), size.height(), MediaKind::Vector, true);
        }
        "pdf" | "ai" if find(bytes, b"%PDF-").is_some_and(|at| at < 1024) => {
            let (w, h) = pdf_size(bytes)?;
            (m.width, m.height, m.kind, m.alpha) = (w, h, MediaKind::Vector, true);
        }
        e if VIDEO.contains(&e) => {
            let temp = Temp::of(bytes, &m, path)?;
            let info = probe(temp.path())?;
            (m.width, m.height, m.kind) = (info.width as f32, info.height as f32, MediaKind::Video);
            (m.duration, m.fps) = (info.duration, info.fps);
        }
        _ => {
            if let Ok((w, h, alpha)) = image_size(bytes) {
                (m.width, m.height, m.alpha) = (w as f32, h as f32, alpha);
                m.kind = MediaKind::Image;
                if is_animated(bytes, &m.ext) {
                    m.kind = MediaKind::Animation;
                    (m.duration, m.fps) = length(bytes);
                }
            } else if VIA_FFMPEG.contains(&m.ext.as_str()) {
                let img = still_with_ffmpeg(Temp::of(bytes, &m, path)?.path(), None, 0.0)?;
                (m.width, m.height, m.kind) = (img.width() as f32, img.height() as f32, MediaKind::Image);
                m.alpha = has_alpha(&img);
            }
        }
    }
    Ok(m)
}

/// Bytes as a file, because ffmpeg has to seek in it. Uses the real file when there is one.
struct Temp(PathBuf, bool);
impl Temp {
    fn of(bytes: &[u8], m: &Media, path: Option<&Path>) -> Result<Self> {
        if let Some(p) = path {
            return Ok(Self(p.into(), false));
        }
        let p = paths::sub("files").join(format!("probe-{}.{}", &m.hash[..16], m.ext));
        std::fs::write(&p, bytes).map_err(err)?;
        Ok(Self(p, true))
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if self.1 {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

// ---------- pictures ----------

fn decoder(bytes: &[u8]) -> Result<impl ImageDecoder + '_> {
    let mut r = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(err)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(2 << 30);
    r.limits(limits);
    r.into_decoder().map_err(err)
}

pub fn image_size(bytes: &[u8]) -> Result<(u32, u32, bool)> {
    let mut d = decoder(bytes)?;
    let (w, h) = d.dimensions();
    let turned = matches!(
        d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms),
        image::metadata::Orientation::Rotate90
            | image::metadata::Orientation::Rotate270
            | image::metadata::Orientation::Rotate90FlipH
            | image::metadata::Orientation::Rotate270FlipH
    );
    let alpha = d.color_type().has_alpha() || d.original_color_type() == image::ExtendedColorType::Rgba8;
    Ok(if turned { (h, w, alpha) } else { (w, h, alpha) })
}

/// The whole picture, upright and in sRGB.
pub fn decode_image(bytes: &[u8]) -> Result<DynamicImage> {
    let mut d = decoder(bytes)?;
    let orientation = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let icc = d.icc_profile().ok().flatten();
    let mut img = DynamicImage::from_decoder(d).map_err(err)?;
    img.apply_orientation(orientation);
    Ok(match icc.and_then(|p| to_srgb(&img, &p)) {
        Some(converted) => converted,
        None => img,
    })
}

fn to_srgb(img: &DynamicImage, icc: &[u8]) -> Option<DynamicImage> {
    use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
    let from = ColorProfile::new_from_slice(icc).ok()?;
    if from.color_space != DataColorSpace::Rgb {
        return None;
    }
    let srgb = ColorProfile::new_srgb();
    // most profiles in the wild are sRGB itself: nothing to do
    let near = |a: moxcms::Xyzd, b: moxcms::Xyzd| (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs() < 0.01;
    if near(from.red_colorant, srgb.red_colorant) && near(from.green_colorant, srgb.green_colorant) && near(from.blue_colorant, srgb.blue_colorant) {
        return None;
    }
    let src = img.to_rgba8();
    let t = from.create_transform_8bit(Layout::Rgba, &srgb, Layout::Rgba, TransformOptions::default()).ok()?;
    let mut out = vec![0u8; src.as_raw().len()];
    let row = src.width() as usize * 4;
    for (a, b) in src.as_raw().chunks_exact(row).zip(out.chunks_exact_mut(row)) {
        t.transform(a, b).ok()?;
    }
    RgbaImage::from_raw(src.width(), src.height(), out).map(DynamicImage::ImageRgba8)
}

fn has_alpha(img: &DynamicImage) -> bool {
    img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p[3] < 255)
}

pub fn premultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a != 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
}

pub fn unmultiply(rgba: &mut [u8]) {
    for c in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(c[3]);
        if a > 0 && a < 255 {
            for v in &mut c[..3] {
                *v = ((u32::from(*v) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// How light it is on average where it can be seen, 0..1. None when it covers everything behind it.
pub fn tone(p: &Pixels) -> Option<f32> {
    let step = (p.rgba.len() / 4 / 4096).max(1);
    let (mut light, mut seen, mut n) = (0u64, 0u64, 0u64);
    for c in p.rgba.as_chunks::<4>().0.iter().step_by(step) {
        light += u64::from(c[0]) * 2 + u64::from(c[1]) * 7 + u64::from(c[2]);
        seen += u64::from(c[3]);
        n += 1;
    }
    (seen > 0 && seen < n * 255 * 9 / 10).then(|| light as f32 / 10.0 / seen as f32)
}

pub fn resize(p: &Pixels, w: u32, h: u32, filter: fir::FilterType) -> Result<Pixels> {
    if (p.width, p.height) == (w, h) {
        return Ok(Pixels { width: w, height: h, rgba: p.rgba.clone() });
    }
    let src = fir::images::ImageRef::new(p.width, p.height, &p.rgba, fir::PixelType::U8x4).map_err(err)?;
    let mut dst = fir::images::Image::new(w, h, fir::PixelType::U8x4);
    let opt = fir::ResizeOptions::new().resize_alg(fir::ResizeAlg::Convolution(filter)).use_alpha(false);
    fir::Resizer::new().resize(&src, &mut dst, Some(&opt)).map_err(err)?;
    Ok(Pixels { width: w, height: h, rgba: dst.into_vec() })
}

pub fn fit(w: f32, h: f32, side: u32) -> (u32, u32) {
    let k = side as f32 / w.max(h).max(1.0);
    (((w * k).round() as u32).max(1), ((h * k).round() as u32).max(1))
}

fn cache_file(hash: &str, side: u32, alpha: bool) -> PathBuf {
    paths::sub("cache").join(format!("{}-{side}.{}", &hash[..32.min(hash.len())], if alpha { "png" } else { "jpg" }))
}

pub fn read_cache(hash: &str, side: u32) -> Option<Pixels> {
    let bytes = [false, true].into_iter().find_map(|alpha| std::fs::read(cache_file(hash, side, alpha)).ok())?;
    let img = image::load_from_memory(&bytes).ok()?;
    Some(Pixels { width: img.width(), height: img.height(), rgba: img.into_rgba8().into_raw() })
}

pub fn write_cache(p: &Pixels, hash: &str, alpha: bool, side: u32) {
    let to = cache_file(hash, side, alpha);
    let part = to.with_extension(format!("{:?}", std::thread::current().id()));
    let mut out = Vec::new();
    let done = if alpha {
        // stored multiplied, read back the same way
        use image::ImageEncoder;
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub).write_image(&p.rgba, p.width, p.height, image::ExtendedColorType::Rgba8)
    } else {
        let rgb: Vec<u8> = p.rgba.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode(&rgb, p.width, p.height, image::ExtendedColorType::Rgb8)
    };
    if done.is_ok() && std::fs::write(&part, &out).is_ok() {
        let _ = std::fs::rename(&part, &to);
    }
}

/// Decoding many huge originals at once would fill the memory: they wait for each other.
pub struct Room(u64);
static IN_USE: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
const ROOM: u64 = 1200 << 20;
impl Room {
    pub fn take(bytes: u64) -> Self {
        let mut used = IN_USE.0.lock().unwrap_or_else(|e| e.into_inner());
        while *used > 0 && *used + bytes > ROOM {
            used = IN_USE.1.wait(used).unwrap_or_else(|e| e.into_inner());
        }
        *used += bytes;
        Self(bytes)
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        *IN_USE.0.lock().unwrap_or_else(|e| e.into_inner()) -= self.0;
        IN_USE.1.notify_all();
    }
}

/// The picture of `media`, about `side` pixels on its longest side (never larger than the original,
/// except for vector files, which are drawn at that size).
pub fn picture(store: &Store, media: &Media, side: u32) -> Result<Pixels> {
    if media.kind == MediaKind::Vector {
        let bytes = store.bytes(&media.hash)?;
        let (w, h) = fit(media.width, media.height, side.min(VECTOR_MAX));
        return if media.ext.starts_with("svg") { render_svg(&bytes, w, h) } else { render_pdf(&bytes, w, h) };
    }
    let native = media.width.max(media.height) as u32;
    let side = side.min(native);
    if let Some(tier) = CACHED.into_iter().find(|t| side <= *t && *t < native)
        && let Ok(bytes) = std::fs::read(cache_file(&media.hash, tier, media.alpha))
        && let Ok(img) = image::load_from_memory(&bytes)
    {
        let p = Pixels { width: img.width(), height: img.height(), rgba: img.into_rgba8().into_raw() };
        let (w, h) = fit(media.width, media.height, side);
        return if side == tier { Ok(p) } else { resize(&p, w, h, fir::FilterType::Box) };
    }
    // the picture and one copy of it while it is made smaller
    let _room = Room::take(media.width as u64 * media.height as u64 * 8);
    let img = match media.kind {
        MediaKind::Video => still_with_ffmpeg(&store.file(&media.hash)?, None, (media.duration * 0.1).min(1.0))?,
        MediaKind::Animation => first_frame(&store.bytes(&media.hash)?)?,
        _ => {
            let bytes = store.bytes(&media.hash)?;
            match decode_image(&bytes) {
                Ok(i) => i,
                Err(e) if VIA_FFMPEG.contains(&media.ext.as_str()) => still_with_ffmpeg(&store.file(&media.hash)?, None, 0.0).map_err(|_| e)?,
                Err(e) => return Err(e),
            }
        }
    };
    let (width, height) = (img.width(), img.height());
    let mut rgba = img.into_rgba8().into_raw();
    if media.alpha {
        premultiply(&mut rgba);
    }
    let mut p = Pixels { width, height, rgba };
    let mut best: Option<Pixels> = None;
    let (w, h) = fit(media.width, media.height, side);
    // largest first, each made from the one before
    for tier in CACHED.into_iter().rev().filter(|t| *t < native) {
        if side > tier && best.is_none() {
            best = Some(resize(&p, w, h, fir::FilterType::CatmullRom)?);
        }
        let (tw, th) = fit(media.width, media.height, tier);
        p = resize(&p, tw, th, fir::FilterType::CatmullRom)?;
        write_cache(&p, &media.hash, media.alpha, tier);
        if side == tier {
            best = Some(Pixels { width: p.width, height: p.height, rgba: p.rgba.clone() });
        }
    }
    match best {
        Some(b) => Ok(b),
        None => resize(&p, w, h, fir::FilterType::CatmullRom),
    }
}

fn first_frame(bytes: &[u8]) -> Result<DynamicImage> {
    frames(bytes)?.next().ok_or("The animation has no pictures")?.map(|f| DynamicImage::ImageRgba8(f.into_buffer())).map_err(err)
}

/// The picture an animation shows at `at` seconds.
pub fn frame_at(bytes: &[u8], at: f64) -> Result<RgbaImage> {
    let (mut time, mut last) = (0.0, None);
    for f in frames(bytes)?.map_while(|f| f.ok()) {
        time += delay(&f).as_secs_f64();
        last = Some(f);
        if time > at + 1e-6 {
            break;
        }
    }
    last.map(|f| f.into_buffer()).ok_or_else(|| "The animation has no pictures".into())
}

/// Frames one at a time: an animation is never held in memory as a whole.
pub fn frames(bytes: &[u8]) -> Result<image::Frames<'_>> {
    use image::AnimationDecoder;
    let r = Cursor::new(bytes);
    Ok(match image::guess_format(bytes).map_err(err)? {
        image::ImageFormat::Gif => image::codecs::gif::GifDecoder::new(r).map_err(err)?.into_frames(),
        image::ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(r).map_err(err)?.into_frames(),
        image::ImageFormat::Png => image::codecs::png::PngDecoder::new(r).map_err(err)?.apng().map_err(err)?.into_frames(),
        _ => return Err("Not an animation".into()),
    })
}

// ---------- vector ----------

static FONTS: LazyLock<Arc<resvg::usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_system_fonts();
    Arc::new(db)
});

fn svg_tree(bytes: &[u8]) -> Result<resvg::usvg::Tree> {
    let mut opt = resvg::usvg::Options::default();
    // an SVG from the web must not read files on this computer
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    if find(bytes, b"<text").is_some() || bytes.starts_with(&[0x1f, 0x8b]) {
        opt.fontdb = FONTS.clone();
    }
    resvg::usvg::Tree::from_data(bytes, &opt).map_err(|e| format!("The SVG can't be read: {e}"))
}

/// The first font an SVG asks for that this computer does not have.
pub fn missing_font(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    if !text.contains("<text") {
        return None;
    }
    let general = |name: &str| ["serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "inherit"].contains(&name);
    let known = |name: &str| FONTS.faces().any(|f| f.families.iter().any(|x| x.0.eq_ignore_ascii_case(name)) || f.post_script_name.eq_ignore_ascii_case(name));
    text.split("font-family").skip(1).find_map(|t| {
        let t = t.trim_start().strip_prefix([':', '='])?.trim_start();
        // an attribute, or a rule in a style
        let list = match t.chars().next()? {
            q @ ('"' | '\'') if t[1..].contains(q) => t[1..].split(q).next()?,
            _ => t.split([';', '}', '"', '<']).next()?,
        };
        let names: Vec<&str> = list.split(',').map(|n| n.trim().trim_matches(['"', '\''])).filter(|n| !n.is_empty()).collect();
        // Illustrator writes the exact face first and the family after it
        // a general name after it is a stand-in, not the font
        (!general(names.first()?) && !names.iter().any(|n| !general(n) && known(n))).then(|| names[0].to_string())
    })
}

/// The SVG with its text turned into shapes, so it looks the same without the font.
pub fn outline_svg(bytes: &[u8]) -> Result<String> {
    Ok(svg_tree(bytes)?.to_string(&resvg::usvg::WriteOptions::default()))
}

/// The part of an SVG an item shows, mirrored as it is. Still a vector.
pub fn cut_svg(bytes: &[u8], item: &Item) -> Result<String> {
    let tree = svg_tree(bytes)?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let c = item.crop;
    let (x, y, cw, ch) = (c[0] * w, c[1] * h, (c[2] - c[0]) * w, (c[3] - c[1]) * h);
    let (fx, fy) = (if item.sx < 0.0 { -1 } else { 1 }, if item.sy < 0.0 { -1 } else { 1 });
    // mirrored around the middle of what is seen
    let (dx, dy) = (if fx < 0 { 2.0 * x + cw } else { 0.0 }, if fy < 0 { 2.0 * y + ch } else { 0.0 });
    let inner = tree.to_string(&resvg::usvg::WriteOptions { preserve_text: true, ..Default::default() });
    let inner = inner.find("<svg").map_or(&inner[..], |at| &inner[at..]);
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{cw}\" height=\"{ch}\" viewBox=\"{x} {y} {cw} {ch}\"><g transform=\"matrix({fx} 0 0 {fy} {dx} {dy})\">{inner}</g></svg>"
    ))
}

pub fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn render_svg(bytes: &[u8], w: u32, h: u32) -> Result<Pixels> {
    let tree = svg_tree(bytes)?;
    let mut map = resvg::tiny_skia::Pixmap::new(w, h).ok_or("Too large")?;
    let t = resvg::tiny_skia::Transform::from_scale(w as f32 / tree.size().width(), h as f32 / tree.size().height());
    resvg::render(&tree, t, &mut map.as_mut());
    Ok(Pixels { width: w, height: h, rgba: map.take() })
}

/// Hostile files can make a PDF reader panic; that must cost one picture, not the app.
fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("The PDF can't be read".into()))
}

fn pdf(bytes: &[u8]) -> Result<hayro::hayro_syntax::Pdf> {
    let at = find(&bytes[..bytes.len().min(1024)], b"%PDF-").unwrap_or(0);
    hayro::hayro_syntax::Pdf::new(Arc::new(bytes[at..].to_vec())).map_err(|e| format!("The PDF can't be read: {e:?}"))
}
fn pdf_size(bytes: &[u8]) -> Result<(f32, f32)> {
    guarded(|| {
        let pdf = pdf(bytes)?;
        let page = pdf.pages().first().ok_or("The PDF has no pages")?;
        Ok(page.render_dimensions())
    })
}
fn render_pdf(bytes: &[u8], w: u32, h: u32) -> Result<Pixels> {
    guarded(|| {
        let pdf = pdf(bytes)?;
        let page = pdf.pages().first().ok_or("The PDF has no pages")?;
        let (pw, ph) = page.render_dimensions();
        let settings = hayro::RenderSettings {
            x_scale: w as f32 / pw,
            y_scale: h as f32 / ph,
            width: Some(w as u16),
            height: Some(h as u16),
            bg_color: hayro::vello_cpu::color::palette::css::TRANSPARENT,
        };
        let map = hayro::render(page, &hayro::hayro_interpret::InterpreterSettings::default(), &settings);
        Ok(Pixels { width: w, height: h, rgba: map.data_as_u8_slice().to_vec() })
    })
}

/// The picture of a vector file that is not on a board, `side` pixels on its longest side.
pub fn vector_picture(bytes: &[u8], ext: &str, side: u32) -> Result<Pixels> {
    if ext.starts_with("svg") {
        let size = svg_tree(bytes)?.size();
        let (w, h) = fit(size.width(), size.height(), side);
        return render_svg(bytes, w, h);
    }
    let (w, h) = pdf_size(bytes)?;
    let (w, h) = fit(w, h, side);
    render_pdf(bytes, w, h)
}

/// SVG as PDF, for programs that only take that from the clipboard.
pub fn svg_to_pdf(bytes: &[u8]) -> Result<Vec<u8>> {
    use svg2pdf::usvg;
    let mut opt = usvg::Options::default();
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    if find(bytes, b"<text").is_some() {
        opt.fontdb_mut().load_system_fonts();
    }
    let tree = usvg::Tree::from_data(bytes, &opt).map_err(err)?;
    svg2pdf::to_pdf(&tree, svg2pdf::ConversionOptions::default(), svg2pdf::PageOptions::default()).map_err(err)
}

// ---------- ffmpeg ----------

pub fn ffmpeg() -> Command {
    let mut c = Command::new(paths::ffmpeg());
    c.args(["-hide_banner", "-nostdin"]).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c
}

/// A file from the web may be a playlist that points at other files; ffmpeg gets this one and nothing else.
pub fn input(c: &mut Command, path: &Path) {
    c.args(["-protocol_whitelist", "file,pipe", "-i"]).arg(path);
}

pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
}

fn probe(path: &Path) -> Result<VideoInfo> {
    let mut c = ffmpeg();
    input(&mut c, path);
    let out = c.output().map_err(|e| format!("ffmpeg is missing ({e})"))?;
    parse_probe(&String::from_utf8_lossy(&out.stderr)).ok_or_else(|| format!("{} is not a video the app can play", path.file_name().unwrap_or_default().to_string_lossy()))
}

fn parse_probe(text: &str) -> Option<VideoInfo> {
    let duration = text
        .split("Duration: ")
        .nth(1)
        .and_then(|t| t.split(',').next())
        .and_then(|t| {
            let p: Vec<f64> = t.trim().split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
            (p.len() == 3).then(|| p[0] * 3600.0 + p[1] * 60.0 + p[2])
        })
        .unwrap_or(0.0);
    let at = text.lines().position(|l| l.contains("Video:") && !l.contains("attached pic"))?;
    let line = text.lines().nth(at)?;
    let (mut width, mut height) =
        line.split([' ', ',']).filter_map(|w| w.split_once('x')).filter(|(a, _)| !a.starts_with('0')).find_map(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))?;
    if let Some((a, b)) = line.split("SAR ").nth(1).and_then(|t| t.split(' ').next()).and_then(|s| s.split_once(':'))
        && let (Ok(a), Ok(b)) = (a.parse::<f64>(), b.parse::<f64>())
        && a > 0.0
        && b > 0.0
    {
        width = (f64::from(width) * a / b).round() as u32;
    }
    // the rotation belongs to this stream: look no further than the next one
    let rotation = text.lines().skip(at + 1).take_while(|l| !l.contains("Stream #")).find_map(|l| l.split("rotation of ").nth(1)?.split(' ').next()?.parse::<f64>().ok());
    if rotation.is_some_and(|r| (r.abs() - 90.0).abs() < 1.0 || (r.abs() - 270.0).abs() < 1.0) {
        std::mem::swap(&mut width, &mut height);
    }
    let fps = line.split(',').find_map(|p| p.trim().strip_suffix(" fps")?.parse().ok()).unwrap_or(25.0);
    (width > 0 && height > 0).then_some(VideoInfo { width, height, duration, fps })
}

/// One picture at `at` seconds.
pub fn still_with_ffmpeg(path: &Path, size: Option<(u32, u32)>, at: f64) -> Result<DynamicImage> {
    let mut c = ffmpeg();
    c.args(["-loglevel", "error"]);
    if at > 0.0 {
        c.args(["-ss", &format!("{at:.3}")]);
    }
    input(&mut c, path);
    let filter = match size {
        Some((w, h)) => format!("scale={w}:{h}"),
        None => "scale=iw*sar:ih,setsar=1".into(),
    };
    c.args(["-frames:v", "1", "-an", "-vf", &filter, "-f", "image2pipe", "-c:v", "png", "-"]);
    let out = c.output().map_err(|e| format!("ffmpeg is missing ({e})"))?;
    if out.stdout.is_empty() {
        return Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("No picture").to_string());
    }
    image::load_from_memory(&out.stdout).map_err(err)
}

/// The part of a video or GIF an item shows, mirrored as it is, as a new file.
pub fn cut_video(path: &Path, item: &Item, to: &Path) -> Result<()> {
    let c = item.crop;
    let gif = to.extension().is_some_and(|e| e == "gif");
    // video is stored in steps of two pixels
    let step = if gif { 1 } else { 2 };
    let mut filter = format!("scale=iw*sar:ih,setsar=1,crop=trunc(iw*{}/{step})*{step}:trunc(ih*{}/{step})*{step}:iw*{}:ih*{}", c[2] - c[0], c[3] - c[1], c[0], c[1]);
    if item.sx < 0.0 {
        filter += ",hflip";
    }
    if item.sy < 0.0 {
        filter += ",vflip";
    }
    if gif {
        filter += ",split[a][b];[a]palettegen=reserve_transparent=1[p];[b][p]paletteuse";
    }
    let part = to.with_extension(format!("{:?}.{}", std::thread::current().id(), if gif { "gif" } else { "mp4" }));
    // what the ffmpeg beside the app has: Windows' own encoder there, x264 on Linux
    let ways: &[&[&str]] =
        if gif { &[&[]] } else { &[&["-c:v", "libx264", "-crf", "14", "-pix_fmt", "yuv420p"], &["-c:v", "h264_mf", "-b:v", "40M"], &["-c:v", "mpeg4", "-q:v", "2"]] };
    let mut last = String::new();
    for way in ways {
        let mut cmd = ffmpeg();
        cmd.args(["-y", "-loglevel", "error"]);
        input(&mut cmd, path);
        cmd.args(["-vf", &filter]).args(*way);
        if !gif {
            cmd.args(["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"]);
        }
        let out = cmd.arg(&part).output().map_err(|e| format!("ffmpeg is missing ({e})"))?;
        if out.status.success() {
            return std::fs::rename(&part, to).map_err(err);
        }
        last = String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("The video could not be cut").to_string();
        let _ = std::fs::remove_file(&part);
    }
    Err(last)
}

/// Raw RGBA frames from `at` seconds on, paced by whoever reads them.
pub fn video_stream(path: &Path, w: u32, h: u32, at: f64, fps: f64, large: bool) -> Result<Child> {
    let mut c = ffmpeg();
    c.args(["-loglevel", "error", "-threads", "2"]);
    if large {
        // worth waking the graphics card for; ffmpeg goes on without it where it can't
        c.args(["-hwaccel", "auto"]);
    }
    if at > 0.0 {
        c.args(["-ss", &format!("{at:.3}")]);
    }
    input(&mut c, path);
    c.args(["-an", "-sn", "-vf", &format!("scale={w}:{h}:flags=bilinear"), "-pix_fmt", "rgba", "-fps_mode", "cfr", "-r", &format!("{fps}"), "-f", "rawvideo", "-"]);
    c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("ffmpeg is missing ({e})"))
}

pub fn read_frame(child: &mut Child, buffer: &mut [u8]) -> bool {
    child.stdout.as_mut().is_some_and(|s| s.read_exact(buffer).is_ok())
}

pub fn delay(frame: &image::Frame) -> Duration {
    let d: Duration = frame.delay().into();
    // browsers show "no delay" GIFs at 100 ms
    if d < Duration::from_millis(11) { Duration::from_millis(100) } else { d }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><rect width="20" height="20" fill="#f00"/></svg>"##;

    #[test]
    fn svg_is_a_vector_and_survives_the_trip_to_pdf() {
        let m = identify(SVG, "logo.txt", None).unwrap();
        assert_eq!((m.kind, m.ext.as_str(), m.width, m.height), (MediaKind::Vector, "svg", 40.0, 20.0));
        let p = render_svg(SVG, 400, 200).unwrap();
        assert_eq!(p.rgba[..4], [255, 0, 0, 255]);
        assert_eq!(p.rgba[p.rgba.len() - 4..], [0, 0, 0, 0]);
        let pdf = svg_to_pdf(SVG).unwrap();
        let m = identify(&pdf, "logo.ai", None).unwrap();
        assert_eq!((m.kind, m.ext.as_str()), (MediaKind::Vector, "ai"));
        let p = render_pdf(&pdf, 400, 200).unwrap();
        assert!(p.rgba[0] > 250 && p.rgba[1] < 5 && p.rgba[3] == 255, "{:?}", &p.rgba[..4]);
        assert_eq!(p.rgba[p.rgba.len() - 1], 0, "the page is see-through");
    }

    #[test]
    fn the_content_decides_not_the_name() {
        let mut png = Vec::new();
        DynamicImage::new_rgba8(3, 2).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let m = identify(&png, "picture.jpg", None).unwrap();
        assert_eq!((m.name.as_str(), m.width, m.height, m.alpha), ("picture.png", 3.0, 2.0, true));
        let eps = identify(b"%!PS-Adobe-3.0 EPSF-3.0\n", "logo.eps", None).unwrap();
        assert_eq!(eps.kind, MediaKind::File);
        assert!(identify(b"", "x.png", None).is_err());
    }

    #[test]
    fn the_same_bytes_as_ai_and_pdf_are_two_files() {
        let pdf = svg_to_pdf(SVG).unwrap();
        assert_ne!(identify(&pdf, "a.ai", None).unwrap().hash, identify(&pdf, "a.pdf", None).unwrap().hash);
    }

    #[test]
    fn a_missing_font_is_named() {
        let svg = |f: &str| format!("<svg xmlns='http://www.w3.org/2000/svg'><text {f}>a</text></svg>");
        assert_eq!(missing_font(svg("font-family=\"No Such Font\"").as_bytes()).as_deref(), Some("No Such Font"));
        assert_eq!(missing_font(svg("style=\"font-family:'No Such-Bold', No Such;font-size:9px\"").as_bytes()).as_deref(), Some("No Such-Bold"));
        assert_eq!(missing_font(svg("font-family='sans-serif'").as_bytes()), None);
        assert_eq!(missing_font(SVG), None);
        // and text becomes shapes when asked
        let text = r#"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="30"><text y="20" font-size="20" font-family="DejaVu Sans">ab</text></svg>"#;
        assert!(!outline_svg(text.as_bytes()).unwrap().contains("<text"));
    }

    #[test]
    fn tone_tells_black_lines_from_white_ones() {
        let line = |v: u8| Pixels { width: 4, height: 1, rgba: vec![v, v, v, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] };
        assert_eq!(tone(&line(0)), Some(0.0));
        assert_eq!(tone(&line(255)), Some(1.0));
        assert_eq!(tone(&Pixels { width: 1, height: 1, rgba: vec![0, 0, 0, 255] }), None);
    }

    #[test]
    fn an_animation_knows_its_length_and_can_stop_anywhere() {
        let mut gif = Vec::new();
        {
            let mut e = image::codecs::gif::GifEncoder::new(&mut gif);
            for v in [0u8, 120, 250] {
                let f = image::Frame::from_parts(RgbaImage::from_pixel(8, 8, image::Rgba([v, v, v, 255])), 0, 0, image::Delay::from_numer_denom_ms(200, 1));
                e.encode_frame(f).unwrap();
            }
        }
        let m = identify(&gif, "a.gif", None).unwrap();
        assert!((m.duration - 0.6).abs() < 0.01 && (m.fps - 5.0).abs() < 0.1);
        assert!(frame_at(&gif, 0.45).unwrap()[(0, 0)][0] > 200);
        assert!(frame_at(&gif, 0.0).unwrap()[(0, 0)][0] < 20);
    }

    #[test]
    fn video_facts_are_read_from_ffmpeg() {
        let text = "  Duration: 00:01:02.50, start: 0.000000, bitrate: 1 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709), 1920x1080 [SAR 1:1 DAR 16:9], 4000 kb/s, 29.97 fps, 29.97 tbr
      Side data:
        displaymatrix: rotation of -90.00 degrees
  Stream #0:1: Audio: aac";
        let v = parse_probe(text).unwrap();
        assert_eq!((v.width, v.height, v.duration, v.fps), (1080, 1920, 62.5, 29.97));
        assert!(parse_probe("nothing here").is_none());
    }
}
