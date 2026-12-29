//! What the app tells about itself afterwards: `log.txt` for this run, `log.before.txt` for the last one, and
//! `crashes.txt`, which stays, so that a crash can still be read days later.

use crate::paths;
use eframe::egui_wgpu::{SurfaceErrorAction, WgpuConfiguration, wgpu};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const LOG: &str = "log.txt";
/// The last line of a run that ended as it should.
const GOODBYE: &str = "the app was closed";
/// How much of the last run is kept when it did not.
const TAIL: usize = 6000;

struct FileLog(Mutex<std::fs::File>);
impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata<'_>) -> bool {
        m.level() <= if m.target().starts_with("reference") { log::Level::Info } else { log::Level::Warn }
    }
    fn log(&self, r: &log::Record<'_>) {
        if self.enabled(r.metadata()) {
            let line = format!("{} {} {}: {}\n", chrono::Local::now().format("%H:%M:%S%.3f"), r.level(), r.target(), r.args());
            eprint!("{line}");
            if let Ok(mut f) = self.0.lock() {
                let _ = f.write_all(line.as_bytes());
            }
        }
    }
    fn flush(&self) {}
}

pub fn start() {
    let log = paths::data().join(LOG);
    let before = std::fs::read_to_string(&log).unwrap_or_default();
    if let Some(end) = cut_off(&before) {
        keep(&format!("The run before this one never said goodbye: it stopped, or it still runs. The end of its log:\n{end}"));
    }
    let _ = std::fs::rename(&log, log.with_file_name("log.before.txt"));
    if let Ok(f) = std::fs::File::create(log) {
        let _ = log::set_boxed_logger(Box::new(FileLog(Mutex::new(f))));
        log::set_max_level(log::LevelFilter::Info);
    }
    std::panic::set_hook(Box::new(|p| {
        let text = format!("{p}\n{}", std::backtrace::Backtrace::force_capture());
        log::error!("{text}");
        keep(&text);
    }));
}
pub fn goodbye() {
    log::info!("{GOODBYE}");
}

/// The end of the log of a run that was cut off.
fn cut_off(log: &str) -> Option<&str> {
    // a log without times is from before there was a goodbye
    if !log.starts_with(|c: char| c.is_ascii_digit()) || log.trim_end().ends_with(GOODBYE) {
        return None;
    }
    let from = (log.len().saturating_sub(TAIL)..log.len()).find(|i| log.is_char_boundary(*i)).unwrap_or(0);
    Some(&log[from..])
}

fn keep(text: &str) {
    let path = paths::data().join("crashes.txt");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let version = option_env!("REFERENCE_COMMIT").unwrap_or(env!("CARGO_PKG_VERSION"));
        let _ = writeln!(f, "{} {version}\n{text}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

/// Left to itself the graphics library ends the app at the first error, for example when the window can't get its new
/// size at once. That costs a frame here, not the board.
pub fn survive(device: &wgpu::Device) {
    let seen = AtomicUsize::new(0);
    device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
        // the same one may come in every frame
        let n = seen.fetch_add(1, Ordering::Relaxed);
        if n < 20 {
            log::error!("graphics: {e}");
        }
        if n < 3 {
            keep(&format!("The graphics card or its library refused something, and the app went on: {e}"));
        }
    }));
    device.set_device_lost_callback(|why, text| {
        // also comes when the app is closed
        if why != wgpu::DeviceLostReason::Destroyed {
            log::error!("graphics: the card was lost, {why:?}: {text}");
            keep(&format!("The graphics card was lost, {why:?}: {text}"));
        }
    });
}
/// The next frame tries again with a window that could not get its size.
pub fn try_again(options: &mut WgpuConfiguration) {
    let usual = options.on_surface_status.clone();
    options.on_surface_status = Arc::new(move |status| match status {
        wgpu::CurrentSurfaceTexture::Validation => SurfaceErrorAction::Reconfigure,
        other => usual(other),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_run_that_was_cut_off_is_kept() {
        assert_eq!(cut_off(""), None);
        assert_eq!(cut_off("INFO reference::app: graphics\n"), None);
        assert_eq!(cut_off(&format!("10:00:00.000 INFO reference: a\n10:00:01.000 INFO reference::report: {GOODBYE}\n")), None);
        assert_eq!(cut_off("10:00:00.000 INFO reference: a\n"), Some("10:00:00.000 INFO reference: a\n"));
        assert_eq!(cut_off(&format!("1{}", "ø".repeat(TAIL))).map(str::len), Some(TAIL));
    }
}
