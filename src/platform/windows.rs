//! Windows: clipboard, drag and drop in both directions, window opacity.
//! The way a drop target replaces the window library's own one follows RizRef (MIT OR Apache-2.0).
#![allow(unsafe_code)]

use super::{DropEvent, Incoming, Offer, dib_to_bmp, dib_v5};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{COLORREF, GlobalFree, HANDLE, HGLOBAL, HWND, POINT, POINTL, S_OK};
use windows::Win32::Graphics::Gdi::{BLACKNESS, GetDC, PatBlt, ReleaseDC, ScreenToClient};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED, TYMED_HGLOBAL, TYMED_ISTREAM};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropSource, IDropTarget, IDropTarget_Impl, OleGetClipboard, OleInitialize,
    RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{BHID_DataObject, DragQueryFileW, HDROP, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetClientRect, GetCursorPos, GetLayeredWindowAttributes, GetWindowLongPtrW, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW, WS_EX_LAYERED,
};
use windows::core::{HSTRING, Ref, Result as WinResult, implement};

const MAX_BYTES: usize = 1 << 30;
/// Our own clipboard format.
const OWN: &str = "Reference items";
/// Our own drag is over our own window: that is not a drop.
static DRAGGING_OUT: AtomicBool = AtomicBool::new(false);

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn format(name: &str) -> u16 {
    // SAFETY: takes a string, returns a number.
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) as u16 }
}

// ---------- reading ----------

struct Medium(STGMEDIUM);
impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: the medium came from GetData and is released once.
        unsafe { ReleaseStgMedium(&mut self.0) }
    }
}

fn ask(cf: u16, tymed: TYMED, index: i32) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed: tymed.0 as u32 }
}
fn has(data: &IDataObject, cf: u16) -> bool {
    // SAFETY: only asks.
    unsafe { data.QueryGetData(&ask(cf, TYMED_HGLOBAL, -1)) == S_OK }
}
fn medium(data: &IDataObject, cf: u16, tymed: TYMED, index: i32) -> Option<Medium> {
    // SAFETY: a plain request; the guard releases what comes back.
    let m = Medium(unsafe { data.GetData(&ask(cf, tymed, index)) }.ok()?);
    (m.0.tymed == tymed.0 as u32).then_some(m)
}
fn global_bytes(h: HGLOBAL) -> Option<Vec<u8>> {
    if h.is_invalid() {
        return None;
    }
    // SAFETY: the handle belongs to a live medium; the lock is held while the bytes are copied.
    unsafe {
        let size = GlobalSize(h);
        let p = GlobalLock(h);
        if p.is_null() || size == 0 || size > MAX_BYTES {
            return None;
        }
        let v = std::slice::from_raw_parts(p.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(h);
        Some(v)
    }
}
fn bytes(data: &IDataObject, cf: u16) -> Option<Vec<u8>> {
    if let Some(m) = medium(data, cf, TYMED_HGLOBAL, -1) {
        // SAFETY: the medium says it is an HGLOBAL.
        return global_bytes(unsafe { m.0.u.hGlobal });
    }
    stream(data, cf, -1)
}
fn stream(data: &IDataObject, cf: u16, index: i32) -> Option<Vec<u8>> {
    let m = medium(data, cf, TYMED_ISTREAM, index)?;
    // SAFETY: the medium says it is a stream, and the guard keeps it alive.
    let s = unsafe { (*m.0.u.pstm).as_ref() }?;
    // some sources hand over a stream that stands at its end
    // SAFETY: a call on a live stream.
    let _ = unsafe { s.Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None) };
    let (mut out, mut part) = (Vec::new(), vec![0u8; 1 << 20]);
    loop {
        let mut read = 0;
        // SAFETY: the buffer is as long as we say.
        let r = unsafe { s.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut read)) };
        if r.is_err() || read == 0 || out.len() > MAX_BYTES {
            break;
        }
        out.extend_from_slice(&part[..read as usize]);
    }
    (!out.is_empty()).then_some(out)
}
fn wide(b: &[u8]) -> String {
    let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u)
}
fn narrow(b: &[u8]) -> String {
    String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or_default()).into_owned()
}
fn until_nul(mut b: Vec<u8>) -> Vec<u8> {
    while b.last() == Some(&0) {
        b.pop();
    }
    b
}

fn dropped_paths(data: &IDataObject) -> Vec<PathBuf> {
    let Some(m) = medium(data, CF_HDROP.0, TYMED_HGLOBAL, -1) else { return vec![] };
    // SAFETY: CF_HDROP is an HDROP in an HGLOBAL; lengths are asked for before each read.
    unsafe {
        let h = HDROP(m.0.u.hGlobal.0);
        (0..DragQueryFileW(h, u32::MAX, None))
            .map(|i| {
                let mut buffer = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                let n = DragQueryFileW(h, i, Some(&mut buffer)) as usize;
                PathBuf::from(String::from_utf16_lossy(&buffer[..n]))
            })
            .collect()
    }
}

fn virtual_files(data: &IDataObject) -> Vec<(String, Vec<u8>)> {
    const ENTRY: usize = 592;
    const NAME: usize = 72;
    let Some(group) = bytes(data, format("FileGroupDescriptorW")) else { return vec![] };
    let count = group.get(..4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) as usize;
    let contents = format("FileContents");
    let entries = group.get(4..).unwrap_or_default().chunks_exact(ENTRY).take(count.min(500)).enumerate();
    entries
        .filter_map(|(i, e)| {
            let name = wide(&e[NAME..NAME + 520]);
            let mut data = stream(data, contents, i as i32).or_else(|| {
                let m = medium(data, contents, TYMED_HGLOBAL, i as i32)?;
                // SAFETY: the medium says it is an HGLOBAL.
                global_bytes(unsafe { m.0.u.hGlobal })
            })?;
            let number = |at: usize| u64::from(u32::from_le_bytes([e[at], e[at + 1], e[at + 2], e[at + 3]]));
            // FD_FILESIZE: a memory block is often longer than the file
            if number(0) & 0x40 != 0 {
                let size = number(64) << 32 | number(68);
                data.truncate(usize::try_from(size).unwrap_or(usize::MAX));
            }
            (!data.is_empty()).then_some((name, data))
        })
        .collect()
}

fn read(data: &IDataObject) -> Incoming {
    let mut r = Incoming { files: dropped_paths(data), own: bytes(data, format(OWN)), ..Default::default() };
    r.html = bytes(data, format("HTML Format")).map(|b| narrow(&b));
    r.url = bytes(data, format("UniformResourceLocatorW"))
        .map(|b| wide(&b))
        .or_else(|| bytes(data, format("text/x-moz-url")).and_then(|b| wide(&b).lines().next().map(str::to_string)))
        .or_else(|| bytes(data, format("UniformResourceLocator")).map(|b| narrow(&b)));
    if !r.files.is_empty() {
        return r;
    }
    r.virtual_files = virtual_files(data);
    r.svg = bytes(data, format("image/svg+xml")).map(until_nul).map(|b| if b.get(1) == Some(&0) { wide(&b).into_bytes() } else { b });
    r.pdf = ["Portable Document Format", "application/pdf", "PDF"].iter().find_map(|f| bytes(data, format(f)));
    r.png = ["PNG", "image/png"].iter().find_map(|f| bytes(data, format(f)));
    if r.png.is_none() {
        r.bmp = bytes(data, CF_DIBV5.0).or_else(|| bytes(data, CF_DIB.0)).and_then(|d| dib_to_bmp(&d));
    }
    r.text = bytes(data, CF_UNICODETEXT.0).map(|b| wide(&b));
    r
}

fn acceptable(data: &IDataObject) -> bool {
    [CF_HDROP.0, CF_DIB.0, CF_DIBV5.0, CF_UNICODETEXT.0].iter().any(|f| has(data, *f))
        || ["FileGroupDescriptorW", "UniformResourceLocatorW", "text/x-moz-url", "HTML Format", "PNG", "image/svg+xml", "Portable Document Format", "application/pdf"]
            .iter()
            .any(|f| has(data, format(f)))
}

pub fn clipboard_read() -> Incoming {
    for _ in 0..8 {
        // SAFETY: OLE was started on this thread by `Desktop::new`.
        if let Ok(data) = unsafe { OleGetClipboard() } {
            return read(&data);
        }
        std::thread::sleep(std::time::Duration::from_millis(15)); // another program holds it
    }
    Incoming::default()
}

/// Changes whenever anyone puts something on the clipboard.
pub fn clipboard_stamp() -> u64 {
    // SAFETY: only reads a number.
    u64::from(unsafe { GetClipboardSequenceNumber() })
}

// ---------- writing ----------

fn hdrop(files: &[PathBuf]) -> Vec<u8> {
    // DROPFILES: offset 20, point, not client, wide
    let mut out: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    for f in files {
        use std::os::windows::ffi::OsStrExt;
        out.extend(f.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
    }
    out.extend([0, 0]);
    out
}

/// A block of memory other programs can read. Whoever gets it owns it.
fn global(bytes: &[u8]) -> Result<HGLOBAL, String> {
    // SAFETY: a fresh block of the right size is filled while it is locked.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).map_err(err)?;
        let p = GlobalLock(h);
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return Err("No memory for the copy".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast(), bytes.len());
        let _ = GlobalUnlock(h);
        Ok(h)
    }
}

fn put(cf: u16, bytes: &[u8]) -> Result<(), String> {
    let h = global(bytes)?;
    // SAFETY: the clipboard owns the block once it has taken it.
    unsafe {
        if let Err(e) = SetClipboardData(u32::from(cf), Some(HANDLE(h.0))) {
            let _ = GlobalFree(Some(h));
            return Err(err(e));
        }
    }
    Ok(())
}

pub fn clipboard_write(offer: &Offer) -> Result<(), String> {
    // SAFETY: opened and closed on this thread; `put` hands over whole blocks.
    unsafe {
        let mut tries = 0;
        while let Err(e) = OpenClipboard(None) {
            tries += 1;
            if tries > 20 {
                return Err(format!("The clipboard is in use by another program ({e})"));
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let result = (|| {
            EmptyClipboard().map_err(err)?;
            if let Some(own) = &offer.own {
                put(format(OWN), own)?;
            }
            // the best form first: programs that go through the list in order take it
            if let Some(svg) = &offer.svg {
                put(format("image/svg+xml"), svg)?;
            }
            if let Some(pdf) = &offer.pdf {
                put(format("Portable Document Format"), pdf)?;
            }
            if let Some(image) = &offer.image {
                put(format("PNG"), &image.png)?;
                put(CF_DIBV5.0, &dib_v5(image))?;
            }
            if !offer.files.is_empty() {
                put(CF_HDROP.0, &hdrop(&offer.files))?;
                put(format("Preferred DropEffect"), &1u32.to_le_bytes())?;
            }
            if let Some(text) = &offer.text {
                let w: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
                put(CF_UNICODETEXT.0, &w)?;
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

// ---------- the window ----------

#[implement(IDropTarget)]
struct Target {
    hwnd: isize,
    ok: AtomicBool,
    send: Box<dyn Fn(DropEvent)>,
}

impl Target_Impl {
    fn effect(&self) -> DROPEFFECT {
        if self.ok.load(Ordering::Relaxed) { DROPEFFECT_COPY } else { DROPEFFECT_NONE }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<'_, IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let own = DRAGGING_OUT.load(Ordering::Relaxed);
        let ok = own || data.as_ref().is_some_and(acceptable);
        self.ok.store(ok, Ordering::Relaxed);
        if ok && !own {
            (self.send)(DropEvent::Over);
        }
        // SAFETY: OLE gives a valid place for the answer.
        unsafe { *effect = self.effect() };
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        // SAFETY: as above.
        unsafe { *effect = self.effect() };
        Ok(())
    }
    fn DragLeave(&self) -> WinResult<()> {
        (self.send)(DropEvent::Left);
        Ok(())
    }
    fn Drop(&self, data: Ref<'_, IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        // SAFETY: as above.
        unsafe { *effect = self.effect() };
        if let (true, Some(data)) = (self.ok.load(Ordering::Relaxed), data.as_ref()) {
            let mut p = POINT { x: at.x, y: at.y };
            // SAFETY: our own window, a local point.
            let _ = unsafe { ScreenToClient(HWND(self.hwnd as *mut c_void), &mut p) };
            let at = [p.x as f32, p.y as f32];
            (self.send)(if DRAGGING_OUT.load(Ordering::Relaxed) { DropEvent::Returned(at) } else { DropEvent::Dropped(read(data), at) });
        }
        Ok(())
    }
}

pub struct Desktop {
    hwnd: Option<HWND>,
    /// The size of the window that `clear_behind` has seen, and for how many frames.
    cleared: std::cell::Cell<((i32, i32), u8)>,
}

impl Desktop {
    /// Take over drops on the window. Must run on the window's thread.
    pub fn new(window: &impl raw_window_handle::HasWindowHandle, send: impl Fn(DropEvent) + 'static) -> Self {
        let hwnd = match window.window_handle().map(|h| h.as_raw()) {
            Ok(raw_window_handle::RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as *mut c_void),
            _ => return Self { hwnd: None, cleared: Default::default() },
        };
        let target: IDropTarget = Target { hwnd: hwnd.0 as isize, ok: AtomicBool::new(false), send: Box::new(send) }.into();
        // SAFETY: the window belongs to this thread. OLE stays on for as long as the thread lives.
        unsafe {
            if let Err(e) = OleInitialize(None) {
                log::error!("OLE: {e}");
            }
            let _ = RevokeDragDrop(hwnd);
            if let Err(e) = RegisterDragDrop(hwnd, &target) {
                log::error!("drop target: {e}");
            }
        }
        Self { hwnd: Some(hwnd), cleared: Default::default() }
    }

    /// 1 = solid.
    pub fn set_opacity(&self, opacity: f32) {
        let Some(hwnd) = self.hwnd else { return };
        // SAFETY: our own window.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let layered = WS_EX_LAYERED.0 as isize;
            if opacity < 0.999 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | layered);
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (opacity.clamp(0.1, 1.0) * 255.0) as u8, LWA_ALPHA);
            } else if style & layered != 0 {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !layered);
            }
        }
    }

    /// Every window has a surface of its own behind what the graphics card draws. Windows makes it white where the
    /// window grows, and that would be seen through ours. Black without alpha is nothing at all.
    pub fn clear_behind(&self) {
        let Some(hwnd) = self.hwnd else { return };
        // SAFETY: our own window; the device context is given back at once.
        unsafe {
            let mut r = Default::default();
            if GetClientRect(hwnd, &mut r).is_err() {
                return;
            }
            let (size, times) = self.cleared.get();
            let times = if size == (r.right, r.bottom) { times } else { 0 };
            // the white can come a few frames after the size
            if times < 10 {
                let dc = GetDC(Some(hwnd));
                let _ = PatBlt(dc, 0, 0, r.right, r.bottom, BLACKNESS);
                ReleaseDC(Some(hwnd), dc);
                self.cleared.set(((r.right, r.bottom), times + 1));
            }
        }
    }

    /// The window library forgets the opacity when it changes the window's style.
    pub fn keep_opacity(&self, opacity: f32) {
        let Some(hwnd) = self.hwnd else { return };
        // SAFETY: only reads the style of our own window.
        let layered = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } & WS_EX_LAYERED.0 as isize != 0;
        if opacity < 0.999 && !layered {
            self.set_opacity(opacity);
        }
        // click-through makes the window layered, and Windows shows no such window before it has a value
        // SAFETY: our own window; nothing is written when it already has one.
        if layered && unsafe { GetLayeredWindowAttributes(hwnd, None, None, None) }.is_err() {
            let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), (opacity.clamp(0.1, 1.0) * 255.0) as u8, LWA_ALPHA) };
        }
    }

    /// Hand files to the program under the pointer. Comes back when the button is let go. True = taken.
    pub fn drag_out(&self, files: &[PathBuf]) -> Result<bool, String> {
        let data = files_as_data(files)?;
        DRAGGING_OUT.store(true, Ordering::Relaxed);
        // the shell's own drag, with its picture under the pointer.
        // copy only: the program must never move our file away
        // SAFETY: plain call; the data lives until it comes back.
        let r = unsafe { SHDoDragDrop(self.hwnd, &data, None::<&IDropSource>, DROPEFFECT_COPY) };
        DRAGGING_OUT.store(false, Ordering::Relaxed);
        Ok(r.map_err(err)? != DROPEFFECT_NONE)
    }
}

/// The files the way Explorer offers them.
fn files_as_data(files: &[PathBuf]) -> Result<IDataObject, String> {
    let ids: Vec<_> = files.iter().map(|f| pidl(f)).collect();
    let given: Vec<_> = ids.iter().filter(|p| !p.is_null()).map(|p| *p as *const _).collect();
    let data = if given.is_empty() {
        Err("The files could not be found".to_string())
    } else {
        // SAFETY: the id lists live until after the call.
        unsafe { SHCreateShellItemArrayFromIDLists(&given).and_then(|all| all.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)) }.map_err(err)
    };
    for p in ids {
        // SAFETY: from ILCreateFromPathW, freed once; null is allowed.
        unsafe { ILFree(Some(p)) };
    }
    let data = data?;
    // files from several folders may come without the list of paths, and that is all most programs read
    if dropped_paths(&data).len() != files.len() {
        let h = global(&hdrop(files))?;
        let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, pUnkForRelease: std::mem::ManuallyDrop::new(None) };
        // SAFETY: the data object owns the block once it has taken it.
        if let Err(e) = unsafe { data.SetData(&ask(CF_HDROP.0, TYMED_HGLOBAL, -1), &medium, true) } {
            // SAFETY: it was not taken, so it is still ours.
            let _ = unsafe { GlobalFree(Some(h)) };
            return Err(err(e));
        }
    }
    Ok(data)
}

fn pidl(p: &Path) -> *mut windows::Win32::UI::Shell::Common::ITEMIDLIST {
    // SAFETY: takes a string; null when the file is gone.
    unsafe { ILCreateFromPathW(&HSTRING::from(p.as_os_str())) }
}

/// Whether a key on the number pad is down right now: the window library does not tell them apart.
pub fn number_pad() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_DIVIDE, VK_NUMPAD0, VK_NUMPAD9};
    // SAFETY: only reads the keyboard. The low bit is set when it was pressed since we last asked, for quick taps.
    (VK_NUMPAD0.0..=VK_NUMPAD9.0).chain([VK_DIVIDE.0]).fold(false, |any, k| any | (unsafe { GetAsyncKeyState(i32::from(k)) } != 0))
}

/// Pointer on the whole desktop, in physical pixels.
pub fn pointer() -> Option<[i32; 2]> {
    let mut p = POINT::default();
    // SAFETY: writes to a local.
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some([p.x, p.y])
}

/// Show the file in Explorer, selected.
pub fn reveal(path: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

/// Board files open with this app. Only for this user, no administrator needed.
pub fn associate() -> Result<(), String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let exe = std::env::current_exe().map_err(err)?;
    let set = |key: &str, value: &str| {
        let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
        // SAFETY: a string with its length in bytes.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(format!("Software\\Classes\\{key}")), None, REG_SZ.0, Some(v.as_ptr().cast()), (v.len() * 2) as u32) }
            .ok()
            .map_err(err)
    };
    let id = "Reference.Board";
    set(&format!(".{}", crate::store::EXTENSION), id)?;
    set(id, "Reference board")?;
    set(&format!("{id}\\DefaultIcon"), &format!("\"{}\",0", exe.display()))?;
    set(&format!("{id}\\shell\\open\\command"), &format!("\"{}\" \"%1\"", exe.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_dragged_out_carry_their_paths() {
        // SAFETY: once for this test's thread.
        unsafe { OleInitialize(None) }.unwrap();
        let folder = std::env::temp_dir().join("reference-drag-test");
        let files = [folder.join("a").join("one.svg"), folder.join("b").join("two.png")];
        for f in &files {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        }
        // from one folder, and from two
        for some in [&files[..1], &files[..]] {
            let got = dropped_paths(&files_as_data(some).unwrap());
            assert_eq!(got.iter().map(|p| p.file_name()).collect::<Vec<_>>(), some.iter().map(|p| p.file_name()).collect::<Vec<_>>());
        }
    }
}
