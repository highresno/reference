//! From the board to other programs: files for dragging and copying, and what goes on the clipboard.

use crate::board::{Content, Folder, Item, Media, MediaKind, union};
use crate::media::{self, Pixels};
use crate::palette::hex;
use crate::paths;
use crate::platform::{Offer, OfferImage};
use crate::share::{Bundle, Copied};
use crate::store::{Store, write_once};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Pictures that many programs can't open: they go out as PNG.
const RARE: &[&str] = &["webp", "avif", "heic", "heif", "jxl"];
/// Several items as one picture are never larger than this.
const LARGEST: f32 = 8192.0;

/// In what form a copy is made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Everything a program could want.
    All,
    Image,
    File,
    Outlines,
}

/// One item to hand out.
pub struct Pick {
    pub item: Arc<Item>,
    /// As it is seen from the canvas it was picked on, also when it lies in a folder there.
    pub seen: Item,
    pub media: Option<Arc<Media>>,
    /// Where its video stands.
    pub at: f64,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn changed(item: &Item) -> bool {
    item.cropped() || item.sx < 0.0 || item.sy < 0.0
}

/// The original as it is, not a new file made from it.
fn untouched(item: &Item, m: &Media) -> bool {
    match m.kind {
        MediaKind::Image => !changed(item) && !RARE.contains(&m.ext.as_str()),
        // a page of a PDF is not cut: that would need it drawn anew
        MediaKind::Vector => !changed(item) || !m.ext.starts_with("svg"),
        MediaKind::Video | MediaKind::Animation => !changed(item),
        MediaKind::File => true,
    }
}

/// The item as a file: the untouched original, or a new one with what you see.
fn file(store: &Store, item: &Item, m: &Media, picture: Option<&OfferImage>) -> Result<PathBuf, String> {
    if untouched(item, m) {
        return store.give(&m.hash);
    }
    let stem = Path::new(&m.name).file_stem().unwrap_or_default().to_string_lossy();
    let stem = if changed(item) { format!("{stem} crop") } else { stem.into_owned() };
    let folder = store.give_folder();
    match m.kind {
        MediaKind::Vector => write_once(&folder, &format!("{stem}.svg"), media::cut_svg(&*store.bytes(&m.hash)?, item)?.as_bytes()),
        MediaKind::Video | MediaKind::Animation => {
            let ext = if m.kind == MediaKind::Video { "mp4" } else { "gif" };
            let key = blake3::hash(format!("{}{:?}{}{}", m.hash, item.crop, item.sx < 0.0, item.sy < 0.0).as_bytes()).to_hex();
            let made = paths::sub("files").join(format!("cut-{}.{ext}", &key[..16]));
            if !made.exists() {
                media::cut_video(&store.file(&m.hash)?, item, &made)?;
            }
            write_once(&folder, &format!("{stem}.{ext}"), &std::fs::read(&made).map_err(err)?)
        }
        _ => {
            let png = match picture {
                Some(p) => p.png.clone(),
                None => png(&image(store, item, m, 0.0)?)?,
            };
            write_once(&folder, &format!("{stem}.png"), &png)
        }
    }
}

/// For dragging. Also what went wrong, so one lost file does not hold back the others.
pub fn files(store: &Store, picks: &[Pick]) -> (Vec<PathBuf>, Vec<String>) {
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    for p in picks {
        let Some(m) = &p.media else { continue };
        match file(store, &p.item, m, None) {
            Ok(f) => out.push(f),
            Err(e) => errors.push(format!("{}: {e}", p.item.name)),
        }
    }
    (out, errors)
}

/// The whole picture in full resolution. `at` is where a video stands.
fn whole(store: &Store, m: &Media, at: f64) -> Result<image::DynamicImage, String> {
    Ok(match m.kind {
        MediaKind::Image => match media::decode_image(&*store.bytes(&m.hash)?) {
            Ok(i) => i,
            Err(_) => media::still_with_ffmpeg(&store.file(&m.hash)?, None, 0.0)?,
        },
        MediaKind::Video => media::still_with_ffmpeg(&store.file(&m.hash)?, None, at)?,
        MediaKind::Animation => image::DynamicImage::ImageRgba8(media::frame_at(&store.bytes(&m.hash)?, at)?),
        _ => {
            // vector files: a picture of them, large enough to use
            let mut p = media::picture(store, m, 2048)?;
            media::unmultiply(&mut p.rgba);
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(p.width, p.height, p.rgba).ok_or("The picture is broken")?)
        }
    })
}
pub fn original(store: &Store, m: &Media, at: f64) -> Result<image::RgbaImage, String> {
    whole(store, m, at).map(image::DynamicImage::into_rgba8)
}

/// Full resolution, as shown apart from size and rotation.
fn image(store: &Store, item: &Item, m: &Media, at: f64) -> Result<image::RgbaImage, String> {
    let mut img = whole(store, m, at)?;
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
    Ok(img.into_rgba8())
}

/// Several items as one picture, laid out as on the board. Notes are left out.
fn together(store: &Store, picks: &[(&Pick, &Arc<Media>)]) -> Result<image::RgbaImage, String> {
    use resvg::tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapPaint, Transform};
    let bounds = union(picks.iter().map(|(p, _)| p.seen.bounds())).ok_or("Nothing to copy")?;
    // as sharp as the sharpest of them
    let native = |i: &Item, m: &Media| if m.kind == MediaKind::Vector { 2048.0 / (i.w * i.sx.abs()).max(i.h * i.sy.abs()) } else { 1.0 / i.sx.abs().min(i.sy.abs()).max(1e-3) };
    let k = picks.iter().map(|(p, m)| native(&p.seen, m)).fold(0.0, f32::max).min(LARGEST / bounds.width().max(bounds.height()));
    let size = bounds.size() * k;
    let mut out = Pixmap::new((size.x.round() as u32).max(1), (size.y.round() as u32).max(1)).ok_or("Too large")?;
    for (p, m) in picks {
        let i = image(store, &p.item, m, p.at)?;
        let (w, h) = (i.width(), i.height());
        let mut pixels = Pixels { width: w, height: h, rgba: i.into_raw() };
        media::premultiply(&mut pixels.rgba);
        let half = p.seen.half() * k;
        let (w, h) = (((half.x * 2.0).round() as u32).max(1), ((half.y * 2.0).round() as u32).max(1));
        let pixels = media::resize(&pixels, w, h, fast_image_resize::FilterType::CatmullRom)?;
        let map = Pixmap::from_vec(pixels.rgba, IntSize::from_wh(w, h).ok_or("Too large")?).ok_or("The picture is broken")?;
        let c = (p.seen.centre() - bounds.min) * k;
        let t = Transform::from_translate(c.x, c.y).pre_rotate(p.seen.rot).pre_translate(-(w as f32) / 2.0, -(h as f32) / 2.0);
        out.draw_pixmap(0, 0, map.as_ref(), &PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() }, t, None);
    }
    let (w, h) = (out.width(), out.height());
    let mut rgba = out.take();
    media::unmultiply(&mut rgba);
    image::RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "The picture is broken".into())
}

fn png(rgba: &image::RgbaImage) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgba, rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
        .map_err(err)?;
    Ok(out)
}
fn for_offer(rgba: image::RgbaImage) -> Result<OfferImage, String> {
    let png = png(&rgba)?;
    Ok(OfferImage { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw(), png })
}

pub fn copy(store: &Store, picks: &[Pick], folders: Vec<Folder>, form: Form) -> Copied {
    let media: Vec<(&Pick, &Arc<Media>)> = picks.iter().filter_map(|p| Some((p, p.media.as_ref()?))).collect();
    if form == Form::Image {
        let shown: Vec<_> = media.iter().filter(|(_, m)| m.kind != MediaKind::File).copied().collect();
        let picture = match shown.as_slice() {
            [] => return Err("There is no picture in it".into()),
            [(p, m)] => image(store, &p.item, m, p.at)?,
            many => together(store, many)?,
        };
        return Ok((Offer { image: Some(for_offer(picture)?), ..Default::default() }, None, vec![]));
    }
    if form == Form::Outlines {
        let [(p, m)] = media.as_slice() else { return Err("Select one SVG".into()) };
        if !m.ext.starts_with("svg") {
            return Err("Only SVG has text to outline".into());
        }
        let svg = media::outline_svg(&store.bytes(&m.hash)?)?;
        let stem = Path::new(&m.name).file_stem().unwrap_or_default().to_string_lossy();
        let files = vec![write_once(&store.give_folder(), &format!("{stem} outlines.svg"), svg.as_bytes())?];
        let _ = p;
        return Ok((Offer { files, pdf: media::svg_to_pdf(svg.as_bytes()).ok(), text: Some(svg.clone()), svg: Some(svg.into_bytes()), ..Default::default() }, None, vec![]));
    }

    let mut out = Offer::default();
    let mut missing = Vec::new();
    if form == Form::All {
        match media.as_slice() {
            [(p, m)] if m.kind == MediaKind::Vector => {
                // never a picture here: a program that got both could take the pixels
                let bytes = store.bytes(&m.hash)?;
                if m.ext.starts_with("svg") {
                    let svg = if untouched(&p.item, m) && m.ext == "svg" { String::from_utf8_lossy(&bytes).into_owned() } else { media::cut_svg(&bytes, &p.item)? };
                    out.pdf = media::svg_to_pdf(svg.as_bytes()).inspect_err(|e| log::warn!("no PDF form: {e}")).ok();
                    out.svg = Some(svg.clone().into_bytes());
                    out.text = Some(svg);
                } else {
                    out.pdf = Some(bytes.to_vec());
                }
            }
            [(p, m)] if m.kind == MediaKind::Image => out.image = Some(for_offer(image(store, &p.item, m, 0.0)?)?),
            _ => {}
        }
        if out.text.is_none() {
            let words = |p: &Pick| match &p.item.content {
                Content::Note(t) => Some(t.clone()),
                Content::Palette(c) => Some(c.iter().map(|c| hex(*c)).collect::<Vec<_>>().join("\n")),
                Content::Media(_) => None,
            };
            let texts: Vec<String> = picks.iter().filter_map(words).collect();
            out.text = (!texts.is_empty()).then(|| texts.join("\n\n"));
        }
    }
    let mut from = Vec::new();
    for (p, m) in &media {
        match file(store, &p.item, m, out.image.as_ref()) {
            Ok(f) => {
                let original = if untouched(&p.item, m) { Ok(f.clone()) } else { store.file(&m.hash) };
                if let Ok(o) = original {
                    from.push(((***m).clone(), o));
                }
                out.files.push(f);
            }
            Err(e) => missing.push(format!("{}: {e}", p.item.name)),
        }
    }
    if out.files.is_empty()
        && let Some(e) = missing.first()
    {
        return Err(e.clone());
    }
    let bundle = (form == Form::All).then(|| Bundle { items: picks.iter().map(|p| (*p.item).clone()).collect(), folders, media: from });
    out.own = bundle.as_ref().and_then(|b| serde_json::to_vec(b).ok());
    Ok((out, bundle, missing))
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
        let pick = |i: &Item| Pick { item: Arc::new(i.clone()), seen: i.clone(), media: store.media(i.media().unwrap()), at: 0.0 };
        let all = |i: &Item| copy(&store, &[pick(i)], vec![], Form::All).unwrap().0;
        let o = all(&item);
        assert_eq!(o.svg.as_deref(), Some(&svg[..]));
        assert!(o.pdf.unwrap().starts_with(b"%PDF"));
        assert!(o.image.is_none());
        assert!(o.files[0].ends_with("leaf.svg"));

        // half of it, mirrored: still a vector, and the file is a new one
        item.crop = [0.0, 0.0, 0.5, 1.0];
        item.sx = -1.0;
        let o = all(&item);
        let cut = media::identify(&o.svg.unwrap(), "x.svg", None).unwrap();
        assert_eq!((cut.width, cut.height), (5.0, 10.0));
        assert!(o.files[0].ends_with("leaf crop.svg"));
        item.crop = crate::board::FULL_CROP;
        item.sx = 1.0;

        let mut png = Vec::new();
        image::RgbImage::from_fn(4, 2, |x, _| image::Rgb([x as u8 * 10, 0, 0])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let m = media::identify(&png, "p.png", None).unwrap();
        item.content = Content::Media(m.hash.clone());
        item.crop = [0.5, 0.0, 1.0, 1.0];
        item.sx = -1.0;
        store.put(m, Some(png));
        let i = all(&item).image.unwrap();
        assert_eq!((i.width, i.height, i.rgba[0], i.rgba[4]), (2, 2, 30, 20));

        // two side by side become one picture, as large as both
        let mut other = item.clone();
        other.id = 2;
        other.x = item.bounds().width() * 2.0;
        let both = copy(&store, &[pick(&item), pick(&other)], vec![], Form::Image).unwrap().0.image.unwrap();
        assert!(both.width > both.height * 2, "{} x {}", both.width, both.height);
        assert_eq!((both.rgba[3], both.rgba[both.width as usize * 2 + 3]), (255, 0), "see-through between them");
        store.close(false);
    }
}
