//! The small picture of a file that is not on the board, for the file window. Kept on disk by path, date
//! and size, so that a folder seen before is there at once and no original is read twice.

use crate::board::{Media, MediaKind};
use crate::explorer::{Entry, Kind};
use crate::media::{self, Pixels, Room, VIA_FFMPEG};
use crate::store::{self, Result};
use fast_image_resize::FilterType;
use image::DynamicImage;
use std::path::Path;

/// The size on disk. Smaller ones are made from it.
const SIDE: u32 = 512;
/// Larger originals than this are not read for a small picture.
const LARGEST: u64 = 1 << 30;
/// Pictures of a board on its thumbnail.
const ON_BOARD: usize = 4;

pub fn make(entry: &Entry, side: u32) -> Result<Pixels> {
    if entry.away {
        return Err("It is not on this computer".into());
    }
    let time = entry.time.and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let id = blake3::hash(format!("{}|{time}|{}", entry.path.display(), entry.size).as_bytes()).to_hex().to_string();
    let p = match media::read_cache(&id, SIDE) {
        Some(p) => p,
        None => {
            let p = read(entry)?;
            let alpha = p.rgba.as_chunks::<4>().0.iter().any(|c| c[3] < 255);
            media::write_cache(&p, &id, alpha, SIDE);
            p
        }
    };
    let (w, h) = media::fit(p.width as f32, p.height as f32, side.min(p.width.max(p.height)));
    media::resize(&p, w, h, FilterType::Box)
}

fn read(entry: &Entry) -> Result<Pixels> {
    let path = &entry.path;
    if entry.kind == Kind::Video {
        // a second in, because many begin black; a shorter one has its first picture
        return small(media::still_with_ffmpeg(path, None, 1.0).or_else(|_| media::still_with_ffmpeg(path, None, 0.0))?);
    }
    if entry.kind == Kind::Own {
        return board(path);
    }
    if !matches!(entry.kind, Kind::Image | Kind::Vector) || entry.size > LARGEST {
        return Err("There is no picture of it".into());
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if entry.kind == Kind::Vector {
        return media::vector_picture(&bytes, &ext, SIDE);
    }
    let _room = media::image_size(&bytes).map(|(w, h, _)| Room::take(u64::from(w) * u64::from(h) * 8));
    match media::decode_image(&bytes) {
        Ok(i) => small(i),
        Err(_) if VIA_FFMPEG.contains(&ext.as_str()) => small(media::still_with_ffmpeg(path, None, 0.0)?),
        Err(e) => Err(e),
    }
}

fn small(img: DynamicImage) -> Result<Pixels> {
    let (width, height) = (img.width(), img.height());
    let mut rgba = img.into_rgba8().into_raw();
    media::premultiply(&mut rgba);
    let (w, h) = media::fit(width as f32, height as f32, SIDE.min(width.max(height)));
    media::resize(&Pixels { width, height, rgba }, w, h, FilterType::CatmullRom)
}

/// A board looks like what is on it: four pictures, or the one there is.
fn board(path: &Path) -> Result<Pixels> {
    let still = |m: &Media| matches!(m.kind, MediaKind::Image | MediaKind::Animation) && !VIA_FFMPEG.contains(&m.ext.as_str());
    let mut pictures: Vec<DynamicImage> = store::peek(path, ON_BOARD, still)?.iter().filter_map(|b| media::decode_image(b).ok()).collect();
    if pictures.len() < ON_BOARD {
        return small(pictures.drain(..).next().ok_or("There are no pictures on it")?);
    }
    let (w, h) = (SIDE / 2, SIDE / 3);
    let mut out = image::RgbaImage::new(w * 2, h * 2);
    for (n, p) in pictures.iter().enumerate() {
        let part = p.resize_to_fill(w, h, image::imageops::FilterType::Triangle).into_rgba8();
        image::imageops::replace(&mut out, &part, i64::from(n as u32 % 2 * w), i64::from(n as u32 / 2 * h));
    }
    small(out.into())
}
