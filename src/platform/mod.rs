//! Everything that talks to the operating system. Windows is the real one; the other is for development.

use std::path::PathBuf;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
pub use other::*;

mod drives;
pub use drives::{Drive, drives, look_at_drive};

/// What another program hands us, by paste or by drop. Several forms of the same thing at once.
#[derive(Default, Debug)]
pub struct Incoming {
    pub files: Vec<PathBuf>,
    /// Files without a path: a picture dragged from a browser, a mail attachment.
    pub virtual_files: Vec<(String, Vec<u8>)>,
    pub svg: Option<Vec<u8>>,
    pub pdf: Option<Vec<u8>>,
    pub png: Option<Vec<u8>>,
    /// A whole BMP file.
    pub bmp: Option<Vec<u8>>,
    pub html: Option<String>,
    pub url: Option<String>,
    pub text: Option<String>,
    /// Items from another window of this app.
    pub own: Option<Vec<u8>>,
}

impl Incoming {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
            && self.virtual_files.is_empty()
            && self.svg.is_none()
            && self.pdf.is_none()
            && self.png.is_none()
            && self.bmp.is_none()
            && self.html.is_none()
            && self.url.is_none()
            && self.text.is_none()
            && self.own.is_none()
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub enum DropEvent {
    Over,
    Left,
    /// Position in physical pixels inside the window.
    Dropped(Incoming, [f32; 2]),
    /// What was dragged out of this window came back into it.
    Returned([f32; 2]),
}

/// What we hand to other programs. The receiver takes the best form it knows.
#[derive(Default, Clone)]
pub struct Offer {
    pub files: Vec<PathBuf>,
    pub svg: Option<Vec<u8>>,
    pub pdf: Option<Vec<u8>>,
    pub image: Option<OfferImage>,
    pub text: Option<String>,
    /// For another window of this app.
    pub own: Option<Vec<u8>>,
}

#[derive(Clone)]
pub struct OfferImage {
    pub width: u32,
    pub height: u32,
    /// Straight alpha.
    pub rgba: Vec<u8>,
    pub png: Vec<u8>,
}

/// A device independent bitmap without its file header, turned into a BMP file.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |i: usize| dib.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let header = u32_at(0)?;
    let bits = u32::from(u16::from_le_bytes([*dib.get(14)?, *dib.get(15)?]));
    let compression = u32_at(16)?;
    let used = u32_at(32)?;
    let palette = if bits <= 8 { 4 * if used == 0 { 1 << bits } else { used.min(256) } } else { 0 };
    let masks = if header == 40 && compression == 3 { 12 } else { 0 };
    let offset = 14u32.checked_add(header)?.checked_add(palette + masks)?;
    if offset as usize > dib.len() + 14 {
        return None;
    }
    let mut out = Vec::with_capacity(dib.len() + 14);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(dib.len() as u32 + 14).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// `CF_DIBV5`: BGRA from the bottom up, with straight alpha.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn dib_v5(image: &OfferImage) -> Vec<u8> {
    let mut out = Vec::with_capacity(124 + image.rgba.len());
    let mut put = |v: u32| out.extend_from_slice(&v.to_le_bytes());
    put(124);
    put(image.width);
    put(image.height);
    put(1 | 32 << 16); // planes, bits
    put(3); // BI_BITFIELDS
    put(image.rgba.len() as u32);
    for _ in 0..4 {
        put(0);
    }
    for mask in [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000] {
        put(mask);
    }
    put(0x7352_4742); // sRGB
    for _ in 0..12 {
        put(0); // endpoints, gamma
    }
    put(4); // LCS_GM_IMAGES
    for _ in 0..3 {
        put(0);
    }
    for row in image.rgba.chunks_exact(image.width as usize * 4).rev() {
        out.extend(row.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_bitmap_can_be_read_back() {
        let rgba = vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 9, 8, 7, 0];
        let dib = dib_v5(&OfferImage { width: 2, height: 2, rgba: rgba.clone(), png: vec![] });
        assert_eq!(dib.len(), 124 + 16);
        let img = image::load_from_memory(&dib_to_bmp(&dib).unwrap()).unwrap().to_rgba8();
        assert_eq!(img.into_raw(), rgba);
        assert!(dib_to_bmp(&[1, 2, 3]).is_none());
    }
}
