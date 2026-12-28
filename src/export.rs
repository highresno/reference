//! From the board to other programs: files for dragging and copying, and what goes on the clipboard.

use crate::board::{Content, Folder, Item, Media, MediaKind, union};
use crate::ink::raster::{self, Plane};
use crate::ink::{Ink, InkId, Strokes};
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
    /// The picture without what is drawn on it.
    Plain,
    /// What is drawn on it, as large as the picture.
    Ink,
}

/// One item to hand out.
pub struct Pick {
    pub item: Arc<Item>,
    /// As it is seen from the canvas it was picked on, also when it lies in a folder there.
    pub seen: Item,
    pub media: Option<Arc<Media>>,
    /// What is drawn on it, as far as it shows.
    pub ink: Option<Strokes>,
    /// Where its video stands.
    pub at: f64,
}
impl Pick {
    /// Notes and palettes have none.
    fn has_file(&self) -> bool {
        self.media.is_some() || self.item.is_drawing() && self.ink.is_some()
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn changed(item: &Item) -> bool {
    item.cropped() || item.sx < 0.0 || item.sy < 0.0
}

/// The original as it is, not a new file made from it.
fn untouched(p: &Pick, m: &Media) -> bool {
    let item = &*p.item;
    match m.kind {
        MediaKind::Image => !changed(item) && p.ink.is_none() && !RARE.contains(&m.ext.as_str()),
        // a page of a PDF is not cut: that would need it drawn anew
        MediaKind::Vector => !changed(item) || !m.ext.starts_with("svg"),
        MediaKind::Video | MediaKind::Animation => !changed(item),
        MediaKind::File => true,
    }
}

/// The item as a file: the untouched original, or a new one with what you see.
fn file(store: &Store, p: &Pick, picture: Option<&OfferImage>) -> Result<PathBuf, String> {
    let item = &*p.item;
    let made = || match picture {
        Some(p) => Ok(p.png.clone()),
        None => png(&image(store, p, Show::All)?),
    };
    let Some(m) = &p.media else {
        return write_once(&store.give_folder(), &format!("{}.png", crate::paths::safe_name(&item.name)), &made()?);
    };
    if untouched(p, m) {
        return store.give(&m.hash);
    }
    let stem = Path::new(&m.name).file_stem().unwrap_or_default().to_string_lossy();
    let stem = match (changed(item), p.ink.is_some() && m.kind == MediaKind::Image) {
        (_, true) => format!("{stem} drawing"),
        (true, _) => format!("{stem} crop"),
        _ => stem.into_owned(),
    };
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
        _ => write_once(&folder, &format!("{stem}.png"), &made()?),
    }
}

/// For dragging. Also what went wrong, so one lost file does not hold back the others.
pub fn files(store: &Store, picks: &[Pick]) -> (Vec<PathBuf>, Vec<String>) {
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    for p in picks {
        if !p.has_file() {
            continue;
        }
        match file(store, p, None) {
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

/// What of a picture that is drawn on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Show {
    All,
    Plain,
    Ink,
}
/// Pixels for one unit of the board, for what has no pixels of its own.
const SHARP: f32 = 3.0;
const VECTOR: f32 = 2048.0;

/// Full resolution, as shown apart from size and rotation.
fn image(store: &Store, p: &Pick, show: Show) -> Result<image::RgbaImage, String> {
    let item = &*p.item;
    let mut img = match &p.media {
        Some(m) if show == Show::Ink => {
            let k = if m.kind == MediaKind::Vector { VECTOR / m.width.max(m.height).max(1.0) } else { 1.0 };
            let side = |v: f32| ((v * k).round() as u32).max(1);
            image::DynamicImage::new_rgba8(side(m.width), side(m.height))
        }
        Some(m) => whole(store, m, p.at)?,
        None => {
            let k = (SHARP * item.sx.abs()).min(LARGEST / 2.0 / item.w.max(item.h).max(1e-3)).max(1.0 / item.w.min(item.h).max(1e-3));
            let side = |v: f32| ((v * k).ceil() as u32).clamp(1, LARGEST as u32);
            image::DynamicImage::new_rgba8(side(item.w), side(item.h))
        }
    };
    if let Some(ink) = p.ink.as_ref().filter(|_| show != Show::Plain) {
        let plane = Plane { min: item.origin(), k: img.width() as f32 / item.w, w: img.width() as usize, h: img.height() as usize };
        let mut under = img.into_rgba8();
        lay(&mut under, &raster::picture(plane, ink));
        img = image::DynamicImage::ImageRgba8(under);
    }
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

/// A drawing, premultiplied, over a picture that is not.
fn lay(under: &mut image::RgbaImage, ink: &Pixels) {
    for (u, i) in under.pixels_mut().zip(ink.rgba.as_chunks::<4>().0) {
        if i[3] == 0 {
            continue;
        }
        let (a, b) = (f32::from(i[3]) / 255.0, f32::from(u.0[3]) / 255.0);
        let out = a + b * (1.0 - a);
        for (n, c) in u.0.iter_mut().take(3).enumerate() {
            *c = ((f32::from(i[n]) + f32::from(*c) * b * (1.0 - a)) / out).round() as u8;
        }
        u.0[3] = (out * 255.0).round() as u8;
    }
}

/// Several items as one picture, laid out as on the board. Notes are left out.
fn together(store: &Store, picks: &[&Pick], show: Show) -> Result<image::RgbaImage, String> {
    use resvg::tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapPaint, Transform};
    let bounds = union(picks.iter().map(|p| p.seen.bounds())).ok_or("Nothing to copy")?;
    // as sharp as the sharpest of them
    let native = |p: &Pick| match &p.media {
        None => SHARP,
        Some(m) if m.kind == MediaKind::Vector => VECTOR / (p.seen.w * p.seen.sx.abs()).max(p.seen.h * p.seen.sy.abs()),
        Some(_) => 1.0 / p.seen.sx.abs().min(p.seen.sy.abs()).max(1e-3),
    };
    let k = picks.iter().map(|p| native(p)).fold(0.0, f32::max).min(LARGEST / bounds.width().max(bounds.height()));
    let size = bounds.size() * k;
    let mut out = Pixmap::new((size.x.round() as u32).max(1), (size.y.round() as u32).max(1)).ok_or("Too large")?;
    for p in picks {
        let i = image(store, p, show)?;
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

pub fn copy(store: &Store, picks: &[Pick], pins: Vec<Item>, folders: Vec<Folder>, inks: Vec<(InkId, Ink)>, form: Form) -> Copied {
    let media: Vec<(&Pick, &Arc<Media>)> = picks.iter().filter_map(|p| Some((p, p.media.as_ref()?))).collect();
    if matches!(form, Form::Image | Form::Plain | Form::Ink) {
        let show = match form {
            Form::Plain => Show::Plain,
            Form::Ink => Show::Ink,
            _ => Show::All,
        };
        let there = |p: &&Pick| match &p.media {
            Some(m) => m.kind != MediaKind::File && (show != Show::Ink || p.ink.is_some()),
            None => p.item.is_drawing() && p.ink.is_some() && show != Show::Plain,
        };
        let shown: Vec<&Pick> = picks.iter().filter(there).collect();
        let picture = match shown.as_slice() {
            [] => return Err("There is no picture in it".into()),
            [p] => image(store, p, show)?,
            many => together(store, many, show)?,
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
                    let svg = if untouched(p, m) && m.ext == "svg" { String::from_utf8_lossy(&bytes).into_owned() } else { media::cut_svg(&bytes, &p.item)? };
                    out.pdf = media::svg_to_pdf(svg.as_bytes()).inspect_err(|e| log::warn!("no PDF form: {e}")).ok();
                    out.svg = Some(svg.clone().into_bytes());
                    out.text = Some(svg);
                } else {
                    out.pdf = Some(bytes.to_vec());
                }
            }
            [(p, m)] if m.kind == MediaKind::Image => out.image = Some(for_offer(image(store, p, Show::All)?)?),
            [] if picks.len() == 1 && picks[0].has_file() => out.image = Some(for_offer(image(store, &picks[0], Show::All)?)?),
            _ => {}
        }
        if out.text.is_none() {
            let words = |p: &Pick| match &p.item.content {
                Content::Note(_) | Content::Sticky(_) | Content::Text(_) | Content::Pin(_) => p.item.words().map(str::to_string),
                Content::Palette(c) => Some(c.iter().map(|c| hex(*c)).collect::<Vec<_>>().join("\n")),
                Content::Tasks(l) => Some(l.as_text(&p.item.name)),
                Content::Calendar(c) => Some(c.as_text(&p.item.name)),
                Content::Media(_) | Content::Drawing(_) | Content::Fence(_) => None,
            };
            let texts: Vec<String> = picks.iter().filter_map(words).collect();
            out.text = (!texts.is_empty()).then(|| texts.join("\n\n"));
        }
    }
    let mut from = Vec::new();
    for p in picks.iter().filter(|p| p.has_file()) {
        match file(store, p, out.image.as_ref()) {
            Ok(f) => {
                if let Some(m) = &p.media
                    && let Ok(o) = if untouched(p, m) { Ok(f.clone()) } else { store.file(&m.hash) }
                {
                    from.push(((**m).clone(), o));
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
    let bundle = (form == Form::All).then(|| Bundle { items: picks.iter().map(|p| (*p.item).clone()).chain(pins).collect(), folders, inks, media: from });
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
        let pick = |i: &Item| Pick { item: Arc::new(i.clone()), seen: i.clone(), media: store.media(i.media().unwrap()), ink: None, at: 0.0 };
        let all = |i: &Item| copy(&store, &[pick(i)], vec![], vec![], vec![], Form::All).unwrap().0;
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
        let both = copy(&store, &[pick(&item), pick(&other)], vec![], vec![], vec![], Form::Image).unwrap().0.image.unwrap();
        assert!(both.width > both.height * 2, "{} x {}", both.width, both.height);
        assert_eq!((both.rgba[3], both.rgba[both.width as usize * 2 + 3]), (255, 0), "see-through between them");
        store.close(false);
    }

    #[test]
    fn a_drawing_goes_out_with_the_picture_without_it_or_alone() {
        let store = Store::create(|| {}).unwrap();
        let mut png = Vec::new();
        image::RgbImage::from_pixel(40, 20, image::Rgb([0, 0, 200])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let m = media::identify(&png, "sea.png", None).unwrap();
        let mut item = test_item(1, 0.0, 0.0);
        (item.w, item.h, item.crop) = (40.0, 20.0, [0.5, 0.0, 1.0, 1.0]);
        item.content = Content::Media(m.hash.clone());
        store.put(m, Some(png));
        let mut line = crate::ink::Stroke::new(false, 6.0, 1.0, 1.0, 1.0, [250, 10, 0]);
        line.points = vec![[0.0, 10.0, 1.0], [30.0, 10.0, 1.0]];
        let ink: Strokes = Arc::new(vec![Arc::new(line)]);
        let pick = Pick { item: Arc::new(item.clone()), seen: item.clone(), media: store.media(item.media().unwrap()), ink: Some(ink.clone()), at: 0.0 };
        let get = |form| copy(&store, std::slice::from_ref(&pick), vec![], vec![], vec![], form).unwrap().0;
        // in the cropped half, on the line and beside it
        let at = |i: &OfferImage, x: usize| <[u8; 4]>::try_from(&i.rgba[(10 * i.width as usize + x) * 4..][..4]).unwrap();
        for (form, on, off) in [(Form::Image, [250, 10, 0, 255], [0, 0, 200, 255]), (Form::Plain, [0, 0, 200, 255], [0, 0, 200, 255]), (Form::Ink, [250, 10, 0, 255], [0, 0, 0, 0])]
        {
            let i = get(form).image.unwrap();
            assert_eq!((i.width, i.height, at(&i, 5), at(&i, 18)), (20, 20, on, off));
        }
        let all = get(Form::All);
        assert_eq!(at(&all.image.unwrap(), 5), [250, 10, 0, 255]);
        assert!(all.files[0].ends_with("sea drawing.png"), "{:?}", all.files);

        // one on the empty board
        let own = Item::drawing(2, ink[0].shape().bounds);
        let pick = Pick { item: Arc::new(own.clone()), seen: own, media: None, ink: Some(ink), at: 0.0 };
        let o = copy(&store, &[pick], vec![], vec![], vec![], Form::All).unwrap().0;
        let i = o.image.unwrap();
        assert!(i.width > i.height * 5 && at(&i, i.width as usize / 2)[3] == 255 && o.files.len() == 1);
        store.close(false);
    }
}
