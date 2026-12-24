//! From the board to other programs: files for dragging and copying, and what goes on the clipboard.

use crate::board::{Item, Media, MediaKind};
use crate::media;
use crate::paths;
use crate::platform::{Offer, OfferImage};
use crate::store::Store;
use std::path::PathBuf;
use std::sync::Arc;

/// The item as a file: the untouched original, or for a cropped or mirrored picture what you see.
pub fn file(store: &Store, item: &Item, media: &Media) -> Result<PathBuf, String> {
    if media.kind != MediaKind::Image || !changed(item) {
        return store.file(&media.hash);
    }
    let key = blake3::hash(format!("{}{:?}{}{}", media.hash, item.crop, item.sx < 0.0, item.sy < 0.0).as_bytes()).to_hex();
    let dir = paths::sub("files").join(&key[..16]);
    let stem = std::path::Path::new(&media.name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let path = dir.join(format!("{stem} crop.png"));
    if !path.exists() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, image(store, item, media)?.png).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

fn changed(item: &Item) -> bool {
    item.cropped() || item.sx < 0.0 || item.sy < 0.0
}

/// Full resolution, as shown apart from size and rotation.
pub fn image(store: &Store, item: &Item, media: &Media) -> Result<OfferImage, String> {
    let mut img = match media.kind {
        MediaKind::Image => match media::decode_image(&*store.bytes(&media.hash)?) {
            Ok(i) => i,
            Err(_) => media::still_with_ffmpeg(&store.file(&media.hash)?, None, 0.0)?,
        },
        MediaKind::Video => media::still_with_ffmpeg(&store.file(&media.hash)?, None, 0.0)?,
        _ => {
            // vector files and animations: a picture of them, large enough to use
            let p = media::picture(store, media, if media.kind == MediaKind::Vector { 2048 } else { 16384 })?;
            let mut rgba = p.rgba;
            for c in rgba.as_chunks_mut::<4>().0 {
                let a = u32::from(c[3]);
                if a > 0 && a < 255 {
                    for v in &mut c[..3] {
                        *v = ((u32::from(*v) * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(p.width, p.height, rgba).ok_or("The picture is broken")?)
        }
    };
    let (w, h) = (img.width() as f32, img.height() as f32);
    if item.cropped() {
        let c = item.crop;
        img = img.crop_imm((c[0] * w).round() as u32, (c[1] * h).round() as u32, (((c[2] - c[0]) * w).round() as u32).max(1), (((c[3] - c[1]) * h).round() as u32).max(1));
    }
    if item.sx < 0.0 {
        img = img.fliph();
    }
    if item.sy < 0.0 {
        img = img.flipv();
    }
    let rgba = img.into_rgba8();
    let mut png = Vec::new();
    {
        use image::ImageEncoder;
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
            .write_image(&rgba, rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
    }
    Ok(OfferImage { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw(), png })
}

/// Everything a program could want from these items.
pub fn offer(store: &Store, items: &[Arc<Item>], as_image: bool) -> Result<Offer, String> {
    let with_media: Vec<(&Item, Arc<Media>)> = items.iter().filter_map(|i| Some((&**i, store.media(i.media()?)?))).collect();
    if with_media.is_empty() {
        let text: Vec<&str> = items.iter().filter_map(|i| if let crate::board::Content::Note(t) = &i.content { Some(t.as_str()) } else { None }).collect();
        return Ok(Offer { text: Some(text.join("\n\n")), ..Default::default() });
    }
    if let ([(item, m)], true) = (with_media.as_slice(), as_image) {
        return Ok(Offer { image: Some(image(store, item, m)?), ..Default::default() });
    }
    let mut out = Offer::default();
    for (item, m) in &with_media {
        out.files.push(file(store, item, m)?);
    }
    if let [(item, m)] = with_media.as_slice() {
        match m.kind {
            MediaKind::Vector => {
                // never a picture here: a program that got both could take the pixels
                let bytes = store.bytes(&m.hash)?;
                if m.ext == "svg" {
                    out.pdf = media::svg_to_pdf(&bytes).inspect_err(|e| log::warn!("no PDF form: {e}")).ok();
                    out.text = Some(String::from_utf8_lossy(&bytes).into_owned());
                    out.svg = Some(bytes.to_vec());
                } else if m.ext != "svgz" {
                    out.pdf = Some(bytes.to_vec());
                }
            }
            MediaKind::Image => out.image = Some(image(store, item, m)?),
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Content, test_item};

    #[test]
    fn a_vector_goes_out_as_vector_and_a_crop_as_what_you_see() {
        let store = Store::create(|| {}).unwrap();
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><path d="M0 0h10v10z" fill="#0f0"/></svg>"##;
        let m = media::identify(svg, "leaf.svg", None).unwrap();
        let mut item = test_item(1, 0.0, 0.0);
        item.content = Content::Media(m.hash.clone());
        store.put(m, Some(svg.to_vec()));
        let o = offer(&store, &[Arc::new(item.clone())], false).unwrap();
        assert_eq!(o.svg.as_deref(), Some(&svg[..]));
        assert!(o.pdf.unwrap().starts_with(b"%PDF"));
        assert!(o.image.is_none());
        assert!(o.files[0].ends_with("leaf.svg"));

        let mut png = Vec::new();
        image::RgbImage::from_fn(4, 2, |x, _| image::Rgb([x as u8 * 10, 0, 0])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let m = media::identify(&png, "p.png", None).unwrap();
        item.content = Content::Media(m.hash.clone());
        item.crop = [0.5, 0.0, 1.0, 1.0];
        item.sx = -1.0;
        store.put(m, Some(png));
        let i = offer(&store, &[Arc::new(item)], false).unwrap().image.unwrap();
        assert_eq!((i.width, i.height, i.rgba[0], i.rgba[4]), (2, 2, 30, 20));
        store.close(false);
    }
}
