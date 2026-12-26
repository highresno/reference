//! Linux and Mac, enough to develop and test on. Drops arrive through the window library.

use super::{DropEvent, Incoming, Offer};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

thread_local!(static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = RefCell::new(arboard::Clipboard::new().ok()));
static STAMP: AtomicU64 = AtomicU64::new(0);

pub fn clipboard_read() -> Incoming {
    CLIPBOARD.with_borrow_mut(|c| {
        let Some(c) = c else { return Incoming::default() };
        let text = c.get_text().ok();
        let png = c.get_image().ok().and_then(|i| {
            let mut out = Vec::new();
            let img = image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.bytes.into_owned())?;
            img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
            Some(out)
        });
        Incoming { files: c.get().file_list().unwrap_or_default(), text, png, html: c.get().html().ok(), ..Default::default() }
    })
}

pub fn clipboard_stamp() -> u64 {
    // there is no change counter here, so what lies there has to tell
    let text = CLIPBOARD.with_borrow_mut(|c| c.as_mut().and_then(|c| c.get_text().ok()));
    let mut h = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&text, &mut h);
    std::hash::Hasher::finish(&h) ^ STAMP.load(Ordering::Relaxed)
}

pub fn clipboard_write(offer: &Offer) -> Result<(), String> {
    STAMP.fetch_add(1, Ordering::Relaxed);
    CLIPBOARD.with_borrow_mut(|c| {
        let c = c.as_mut().ok_or("No clipboard")?;
        if let Some(t) = &offer.text {
            c.set_text(t.clone())
        } else if let Some(i) = &offer.image {
            c.set_image(arboard::ImageData { width: i.width as usize, height: i.height as usize, bytes: (&i.rgba).into() })
        } else {
            c.set().file_list(&offer.files)
        }
        .map_err(|e| e.to_string())
    })
}

pub struct Desktop;
impl Desktop {
    pub fn new(_window: &impl raw_window_handle::HasWindowHandle, _send: impl Fn(DropEvent) + 'static) -> Self {
        Self
    }
    pub fn set_opacity(&self, _opacity: f32) {}
    pub fn clear_behind(&self) {}
    pub fn keep_opacity(&self, _opacity: f32) {}
    pub fn drag_out(&self, files: &[PathBuf]) -> Result<bool, String> {
        log::info!("drag out: {files:?}");
        Err("Dragging out works on Windows only for now".into())
    }
}

/// Whether a digit came from the number pad. Not known here.
pub fn number_pad() -> bool {
    true
}
pub fn pointer() -> Option<[i32; 2]> {
    None
}
pub fn reveal(path: &Path) {
    let _ = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
}
pub fn associate() -> Result<(), String> {
    Ok(())
}
