//! What the app uses the file window for: saving, opening, adding files and finding a missing one.

use crate::app::App;
use crate::board::Media;
use crate::doc::{Next, project_folders};
use crate::explorer::{Answer, Explorer, Host, Mode, Request};
use crate::platform::Incoming;
use crate::store;
use crate::theme::Tokens;
use egui::Rect;
use std::path::{Path, PathBuf};

mod label {
    pub const SAVE: &str = "Save";
    pub const OPEN: &str = "Open";
    pub const OPEN_BOARD: &str = "Open board";
    pub const ADD: &str = "Add";
    pub const ADD_FILES: &str = "Add files";
    pub const FIND: &str = "Find missing file";
    pub const USE: &str = "Use this file";
    pub const BOARD: &str = "Board";
}

const HOST: Host = Host { name: "Reference", ext: store::EXTENSION, own: label::BOARD, picture: crate::thumbnail::make };

enum For {
    Save,
    Open,
    Add,
    /// The file behind the media with this hash.
    Lost(String),
}

#[derive(Default)]
pub struct Files {
    window: Option<(For, Explorer)>,
    /// Where files were last added from, until the app closes.
    pub from: Option<PathBuf>,
}
impl Files {
    pub fn open(&self) -> bool {
        self.window.is_some()
    }
    // for the app's check of itself
    pub fn window(&self) -> Option<&Explorer> {
        self.window.as_ref().map(|w| &w.1)
    }
    pub fn close(&mut self) {
        self.window = None;
    }
}

/// What a new board is called in `folder`: after the project it lies in.
fn name_in(folder: &Path) -> String {
    let project = project_folders(folder).swap_remove(0);
    let dull = [dirs::document_dir(), dirs::home_dir(), dirs::desktop_dir(), dirs::download_dir()];
    match project.file_name() {
        // a folder right on a drive holds projects rather than being one
        Some(n) if project.parent().is_some_and(|p| p.parent().is_some()) && !dull.iter().flatten().any(|d| *d == project) => {
            let n = n.to_string_lossy();
            if n.to_lowercase().ends_with("references") { n.into_owned() } else { format!("{n} references") }
        }
        _ => "References".into(),
    }
}

impl App {
    fn ask(&mut self, what: For, request: Request) {
        self.chrome.files.window = Some((what, Explorer::new(&self.ctx, HOST, request)));
    }
    fn board_folder(&self) -> Option<PathBuf> {
        self.doc.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf)
    }
    /// Where a board belongs that is not saved yet.
    fn home_folder(&self) -> PathBuf {
        let (own, others) = self.save_folders();
        // never another customer's folder by itself: with nothing of this board's own, the one that holds them all
        let shared = || {
            let last = others.first()?;
            let dull = [dirs::document_dir(), dirs::home_dir()];
            if dull.iter().flatten().any(|d| d == last) { Some(last.clone()) } else { Some(last.parent().unwrap_or(last).to_path_buf()) }
        };
        own.first().cloned().or_else(shared).unwrap_or_default()
    }

    pub fn ask_save(&mut self) {
        let dir = self.board_folder().unwrap_or_else(|| self.home_folder());
        let name = if self.doc.path.is_some() { self.doc.name() } else { String::new() };
        let mode = Mode::Save { name, own: self.doc.path.clone(), suggest: name_in };
        self.ask(For::Save, Request { title: label::SAVE, ok: label::SAVE, mode, dir });
    }
    pub fn ask_open(&mut self) {
        let dir = self.board_folder().or_else(|| self.prefs.folders.first().cloned()).unwrap_or_else(|| self.home_folder());
        self.ask(For::Open, Request { title: label::OPEN_BOARD, ok: label::OPEN, mode: Mode::Open { any: false, many: false }, dir });
    }
    pub fn ask_files(&mut self) {
        let dir = self.chrome.files.from.clone().or_else(|| self.board_folder()).unwrap_or_else(|| self.home_folder());
        self.ask(For::Add, Request { title: label::ADD_FILES, ok: label::ADD, mode: Mode::Open { any: true, many: true }, dir });
    }
    pub fn ask_lost(&mut self, media: &Media) {
        // the window finds the nearest folder that is still there
        let was = media.linked.as_deref().and_then(|p| Path::new(p).parent()).map(Path::to_path_buf);
        let dir = was.or_else(|| self.board_folder()).unwrap_or_else(|| self.home_folder());
        self.ask(For::Lost(media.hash.clone()), Request { title: label::FIND, ok: label::USE, mode: Mode::Open { any: true, many: false }, dir });
    }

    pub fn files_ui(&mut self, area: Rect, t: &'static Tokens) {
        let Some((what, mut window)) = self.chrome.files.window.take() else { return };
        let answer = window.show(area, t, &mut self.prefs.explorer);
        if !self.ctx.input(|i| i.pointer.any_down()) {
            // does nothing when nothing changed
            self.prefs.save();
        }
        let Some(answer) = answer else {
            self.chrome.files.window = Some((what, window));
            return;
        };
        // what is still pressed must not reach the board
        self.ctx.request_repaint();
        match (what, answer) {
            (_, Answer::Cancel) => {}
            (_, Answer::Save(path)) => self.save_to(path),
            (For::Open, Answer::Files(files)) => {
                if let Some(p) = files.into_iter().next() {
                    self.go(Next::Open(p));
                }
            }
            (For::Lost(hash), Answer::Files(files)) => {
                if let Some(p) = files.first() {
                    self.relink(&hash, p);
                }
            }
            (_, Answer::Files(files)) => {
                self.chrome.files.from = files.first().and_then(|f| f.parent()).map(Path::to_path_buf);
                let at = self.view.to_board(area, area.center());
                self.take_in(Incoming { files, ..Default::default() }, at);
            }
        }
    }
    fn relink(&mut self, hash: &str, path: &Path) {
        match self.doc.store.relink(hash, path) {
            Ok(()) => {
                self.doc.pictures.failed.remove(hash);
                self.doc.players.retry(hash);
                self.doc.board.edit(|_| {});
            }
            Err(e) => self.complain(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_board_is_named_after_its_project() {
        assert_eq!(name_in(Path::new("/work/Nike")), "Nike references");
        assert_eq!(name_in(Path::new("/work/Nike/Assets/Refs")), "Nike references");
        assert_eq!(name_in(Path::new("/work/Nike references")), "Nike references");
        assert_eq!(name_in(Path::new("/work")), "References");
        assert_eq!(name_in(Path::new("/")), "References");
    }
}
