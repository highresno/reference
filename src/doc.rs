//! The open board: opening, saving, leaving and getting back.

use crate::app::App;
use crate::board::{Board, Content, Item, Media};
use crate::camera::View;
use crate::canvas::{Canvas, Fitted};
use crate::gpu::{Gpu, Pictures};
use crate::ink::layers::Layers;
use crate::player::Players;
use crate::store::{self, BoardState, Store, StoreEvent};
use crossbeam_channel::unbounded;
use egui::{Context, ViewportCommand};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Quiet time after a change before the working copy on this computer has it.
const SETTLE: Duration = Duration::from_millis(500);
/// The project file is written whole, often into a synced folder: only when nothing has happened for a while.
const QUIET: Duration = Duration::from_secs(60);
/// Or after this long without a pause.
const LONGEST: Duration = Duration::from_secs(600);

/// An open board with everything that belongs to it.
pub struct Doc {
    pub store: Store,
    pub board: Board,
    pub pictures: Pictures,
    pub players: Players,
    pub drawings: Layers,
    pub path: Option<PathBuf>,
    /// Folders things came from, for where to save.
    pub folders: Vec<PathBuf>,
    pub saved: u64,
    remembered: u64,
    changed_at: Instant,
    last_seen: u64,
    last_save: Instant,
    saving: bool,
    /// The user asked for this save and is told when it is done.
    announce: bool,
}

/// What waits until everything that is on its way in has landed.
#[derive(Clone, PartialEq)]
pub enum Next {
    New,
    Open(PathBuf),
    Resume(PathBuf),
    Close,
}

impl Doc {
    pub fn new(gpu: &Arc<Gpu>, ctx: &Context, store: Store, state: BoardState, path: Option<PathBuf>) -> Self {
        let now = Instant::now();
        store.set_home(path.as_deref());
        let mut board = Board::load(state.items, state.folders);
        board.load_inks(state.inks);
        Self {
            pictures: Pictures::new(gpu.clone(), &store, ctx),
            players: Players::new(gpu.clone(), &store, ctx),
            drawings: Layers::new(gpu.clone(), ctx),
            board,
            store,
            path,
            folders: vec![],
            saved: 0,
            remembered: 0,
            changed_at: now,
            last_seen: 0,
            last_save: now,
            saving: false,
            announce: false,
        }
    }
    pub fn media(&self, item: &Item) -> Option<Arc<Media>> {
        self.store.media(item.media()?)
    }
    pub fn unsaved(&self) -> bool {
        self.board.revision != self.saved
    }
    pub fn name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_stem()).map_or_else(|| "Unsaved board".into(), |n| n.to_string_lossy().into_owned())
    }
    fn state(&self, view: &View) -> BoardState {
        // boards open on the board itself, looking at the same thing
        let c = self.board.trail().iter().rev().fold(view.target(), |c, f| c.through(self.board.lens(*f)));
        // a note nobody has written in yet is not worth keeping
        let blank = |i: &Item| match &i.content {
            Content::Note(t) => t.trim().is_empty(),
            Content::Tasks(l) => l.untouched(&i.name),
            Content::Media(_) | Content::Palette(_) | Content::Drawing(_) => false,
        };
        let items: Vec<Item> = self.board.items().iter().filter(|i| !blank(i)).map(|i| (**i).clone()).collect();
        BoardState { inks: self.board.inks_of(items.iter()), items, folders: self.board.folders().to_vec(), camera: Some([c.zoom, c.centre.x, c.centre.y]) }
    }
}

impl App {
    fn replace(&mut self, doc: Doc, view: Option<View>) {
        self.settle_everything();
        // what was copied here can still be pasted on the next board
        self.finish_copy();
        self.outgoing = None;
        let old_view = std::mem::replace(&mut self.view, view.unwrap_or_default());
        let old = std::mem::replace(&mut self.doc, doc);
        self.shut(old, &old_view);
        self.solo = None;
        self.canvas = Canvas::default();
        self.pen = Default::default();
        self.inside = Default::default();
        self.imports.clear();
        self.arrived = unbounded();
        self.title();
    }
    fn title(&self) {
        self.ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} - Reference", self.doc.name())));
    }

    /// Nothing half done: the note is written, what is being moved lies where it is, what has arrived is on the board.
    pub fn settle_everything(&mut self) {
        self.finish_note();
        self.put_pen_away();
        self.finish_tasks();
        self.settle_gesture(true);
        self.imports.retain(|p| !p.finished.load(std::sync::atomic::Ordering::Acquire));
        while let Ok(i) = self.arrived.1.try_recv() {
            self.place(i);
        }
    }

    /// Write what is left and let go of a board, without holding up the window.
    fn shut(&mut self, doc: Doc, view: &View) {
        let state = doc.state(view);
        let Doc { store, board, pictures, players, drawings, path, saved, .. } = doc;
        drop((pictures, players, drawings));
        let goes_to = path.clone();
        let work = move || {
            let mut keep = false;
            if board.revision != saved {
                store.remember(&state);
                keep = true;
                if let Some(p) = path {
                    store.save(p, &state, board.revision);
                    while let Ok(e) = store.events.recv_timeout(Duration::from_secs(120)) {
                        match e {
                            StoreEvent::Saved { revision, .. } if revision == board.revision => {
                                keep = false;
                                break;
                            }
                            StoreEvent::Saved { .. } | StoreEvent::Failed(_) => {}
                            StoreEvent::SaveFailed { .. } => break,
                        }
                    }
                }
            }
            // not saved anywhere: it is offered on the start screen
            store.close(keep && !state.items.is_empty());
        };
        if let Ok(h) = std::thread::Builder::new().name("closing".into()).spawn(work) {
            self.closing.push((goes_to, h));
        }
    }
    /// Boards that finished closing without a home show up on the start screen.
    pub fn watch_closing(&mut self) {
        let before = self.closing.len();
        self.closing.retain(|h| !h.1.is_finished());
        if self.closing.len() < before {
            self.left_behind = store::left_behind();
        }
        if !self.closing.is_empty() {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
    /// The last board is written before the window's process ends.
    pub fn shut_for_good(&mut self) {
        self.settle_everything();
        self.finish_copy();
        self.prefs.save();
        let wake = self.ctx.clone();
        if let Ok(empty) = Store::create(move || wake.request_repaint()) {
            let doc = Doc::new(&self.gpu, &self.ctx, empty, BoardState::default(), None);
            let old = std::mem::replace(&mut self.doc, doc);
            let view = std::mem::take(&mut self.view);
            self.shut(old, &view);
            self.doc.store.close(false);
        }
        for h in self.closing.drain(..) {
            let _ = h.1.join();
        }
    }

    /// Leave this board, but not while something is still on its way to it. Asking twice does it anyway.
    pub fn go(&mut self, next: Next) {
        if !self.imports.is_empty() && self.next.as_ref() != Some(&next) {
            self.say("Finishing what is being added");
            self.next = Some(next);
            return;
        }
        self.next = None;
        match next {
            Next::New => self.new_board(),
            Next::Open(p) => self.open(&p),
            Next::Resume(work) => self.resume(&work),
            Next::Close => {
                self.leaving = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
    /// Each frame: hold back a close that would lose a download, and do what waited for one.
    pub fn watch_leaving(&mut self) {
        if self.ctx.input(|i| i.viewport().close_requested()) && !self.leaving && !self.imports.is_empty() {
            if self.next == Some(Next::Close) {
                self.leaving = true;
            } else {
                self.ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.go(Next::Close);
            }
        }
        if self.imports.is_empty()
            && let Some(next) = self.next.take()
        {
            self.go(next);
        }
    }

    pub fn open(&mut self, path: &Path) {
        // the same board, closed a moment ago, may still be on its way to disk
        for (_, h) in self.closing.extract_if(.., |c| c.0.as_deref() == Some(path)) {
            let _ = h.join();
        }
        if self.doc.path.as_deref() == Some(path) && self.doc.unsaved() {
            self.write(path.into()); // opened again: nothing to read back that isn't here
            return;
        }
        let wake = self.ctx.clone();
        match Store::open(path, move || wake.request_repaint()) {
            Ok((store, state)) => {
                let camera = state.camera;
                let doc = Doc::new(&self.gpu, &self.ctx, store, state, Some(path.into()));
                self.replace(doc, camera.map(View::load));
                self.prefs.used(path);
                if camera.is_none() {
                    self.canvas.fitted = Some(Fitted::Everything);
                }
            }
            Err(e) => {
                self.prefs.recent.retain(|p| p != path);
                self.complain(format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
    }
    fn resume(&mut self, work: &Path) {
        let Some(n) = self.left_behind.iter().position(|r| r.work == work) else { return };
        let found = self.left_behind.remove(n);
        let wake = self.ctx.clone();
        match Store::resume(&found, move || wake.request_repaint()) {
            Ok((store, state)) => {
                let mut doc = Doc::new(&self.gpu, &self.ctx, store, state, found.project.clone());
                doc.board.revision = 1; // it differs from the project file
                doc.remembered = 1;
                self.replace(doc, None);
                self.canvas.fitted = Some(Fitted::Everything);
            }
            Err(e) => self.complain(e),
        }
    }
    /// A working copy from before the app was updated. It may lie with the other channel, and is then left there as it is.
    pub fn resume_from(&mut self, work: &Path) {
        match store::adopt(work) {
            Ok(work) => {
                self.left_behind = store::left_behind();
                self.resume(&work);
            }
            Err(e) => log::warn!("{}: {e}", work.display()),
        }
    }
    fn new_board(&mut self) {
        let wake = self.ctx.clone();
        match Store::create(move || wake.request_repaint()) {
            Ok(store) => {
                let doc = Doc::new(&self.gpu, &self.ctx, store, BoardState::default(), None);
                self.replace(doc, None);
            }
            Err(e) => self.complain(e),
        }
    }

    /// Ctrl+S: `true` if there was a file to write to.
    pub fn save(&mut self) -> bool {
        let Some(p) = self.doc.path.clone() else { return false };
        self.doc.announce = true;
        self.write(p);
        true
    }
    pub fn save_to(&mut self, path: PathBuf) {
        let mut path = path;
        if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case(store::EXTENSION)) {
            let mut s = path.into_os_string();
            s.push(format!(".{}", store::EXTENSION));
            path = s.into();
        }
        self.doc.announce = true;
        self.write(path);
    }
    fn write(&mut self, path: PathBuf) {
        self.doc.saving = true;
        self.doc.last_save = Instant::now();
        self.doc.remembered = self.doc.board.revision;
        self.doc.store.save(path, &self.doc.state(&self.view), self.doc.board.revision);
    }

    /// Folders worth saving in. First those this board's own media came from, then where boards were saved before.
    pub fn save_folders(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let dull = [dirs::download_dir(), dirs::desktop_dir(), Some(std::env::temp_dir()), Some(crate::paths::data())];
        let mut own: Vec<PathBuf> = Vec::new();
        for f in &self.doc.folders {
            if dull.iter().flatten().any(|d| f.starts_with(d)) {
                continue;
            }
            for p in project_folders(f) {
                if !own.contains(&p) {
                    own.push(p);
                }
            }
        }
        own.truncate(6);
        let mut others: Vec<PathBuf> = self.prefs.folders.iter().filter(|p| !own.contains(p) && p.exists()).cloned().collect();
        if own.is_empty() && others.is_empty() {
            others.extend(dirs::document_dir().or_else(dirs::home_dir));
        }
        others.truncate(6 - own.len());
        (own, others)
    }

    /// Writing in the background: the working copy soon after every change, the project file when things are quiet.
    pub fn keep_saved(&mut self) {
        while let Ok(e) = self.doc.store.events.try_recv() {
            match e {
                StoreEvent::Saved { path, asked, revision } => {
                    self.doc.saving = false;
                    self.doc.saved = revision;
                    let told = std::mem::take(&mut self.doc.announce);
                    if path != asked {
                        self.complain(format!("The project file is newer than this board. Saved beside it as {}", path.file_name().unwrap_or_default().to_string_lossy()));
                    } else if told {
                        self.say("Saved");
                    }
                    if self.doc.path.as_ref() != Some(&path) {
                        self.doc.store.set_home(Some(&path));
                        self.prefs.used(&path);
                        self.doc.path = Some(path);
                        self.title();
                    }
                }
                StoreEvent::SaveFailed { error } => {
                    self.doc.saving = false;
                    self.doc.announce = false;
                    // not again at once, and not every frame
                    self.doc.last_save = Instant::now();
                    self.doc.changed_at = Instant::now();
                    self.complain(format!("Not saved: {error}"));
                }
                StoreEvent::Failed(e) => self.complain(e),
            }
        }
        let d = &mut self.doc;
        if d.board.revision != d.last_seen {
            d.last_seen = d.board.revision;
            d.changed_at = Instant::now();
        }
        let behind = d.remembered != d.board.revision;
        if self.canvas.moving() || !(behind || d.unsaved() && d.path.is_some()) {
            return;
        }
        let quiet = d.changed_at.elapsed();
        if behind {
            if quiet < SETTLE {
                self.ctx.request_repaint_after(SETTLE - quiet);
                return;
            }
            d.remembered = d.board.revision;
            self.doc.store.remember(&self.doc.state(&self.view));
        }
        let d = &self.doc;
        if let Some(path) = d.path.clone().filter(|_| d.unsaved() && !d.saving) {
            let left = QUIET.saturating_sub(quiet).min(LONGEST.saturating_sub(d.last_save.elapsed()));
            if left.is_zero() { self.write(path) } else { self.ctx.request_repaint_after(left) }
        }
    }
}

/// `X:\Job\Assets\Refs` says `X:\Job\Assets\Refs`, then the project above it.
pub fn project_folders(from: &Path) -> Vec<PathBuf> {
    const INSIDE: &[&str] = &[
        "ref",
        "refs",
        "reference",
        "references",
        "referanser",
        "image",
        "images",
        "bilder",
        "assets",
        "media",
        "footage",
        "video",
        "videos",
        "vector",
        "vectors",
        "vektor",
        "svg",
        "inspiration",
        "inspirasjon",
        "moodboard",
        "png",
        "jpg",
        "gif",
    ];
    let mut out = vec![];
    let mut p = from;
    while let (Some(name), Some(up)) = (p.file_name(), p.parent()) {
        if !INSIDE.contains(&name.to_string_lossy().to_lowercase().as_str()) || up.parent().is_none() {
            break;
        }
        p = up;
    }
    if p != from {
        out.push(p.to_path_buf());
    }
    out.push(from.to_path_buf());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_folder_comes_before_its_reference_folder() {
        let p = project_folders(Path::new("/work/Nike/Assets/Refs"));
        assert_eq!(p, [PathBuf::from("/work/Nike"), PathBuf::from("/work/Nike/Assets/Refs")]);
        assert_eq!(project_folders(Path::new("/work/Nike")), [PathBuf::from("/work/Nike")]);
    }
}
