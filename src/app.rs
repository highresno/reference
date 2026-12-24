//! The app: one window, one board. What each action does. Drawing is in canvas.rs and chrome.rs.

use crate::board::{Board, Content, FULL_CROP, Item, ItemId, Media, MediaKind, import_scale, layout_rows, union};
use crate::camera::{Camera, View};
use crate::canvas::{Canvas, Gesture};
use crate::chrome::Chrome;
use crate::gpu::{Gpu, Pictures};
use crate::import::{self, Imported, Progress};
use crate::keymap::{Action, Keymap, Overrides};
use crate::platform::{self, Desktop, DropEvent, Incoming};
use crate::player::Players;
use crate::store::{self, BoardState, Recovered, Store, StoreEvent};
use crate::theme::{self, Tokens};
use crate::transform::{Kind, Transform};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Context, Pos2, Rect, ViewportCommand, WindowLevel, vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const RECENT: usize = 12;
/// Quiet time after a change before it is written.
const SETTLE: Duration = Duration::from_millis(500);
const AUTOSAVE: Duration = Duration::from_secs(5);

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub dark: bool,
    pub on_top: bool,
    pub opacity: f32,
    pub keys: Overrides,
    pub recent: Vec<PathBuf>,
    pub folders: Vec<PathBuf>,
    pub panel: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Self { dark: true, on_top: true, opacity: 1.0, keys: Overrides::default(), recent: vec![], folders: vec![], panel: false }
    }
}
impl Prefs {
    fn file() -> PathBuf {
        crate::paths::data().join("settings.json")
    }
    pub fn load() -> Self {
        std::fs::read(Self::file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        let part = Self::file().with_extension(format!("{}.part", std::process::id()));
        if let Ok(b) = serde_json::to_vec_pretty(self)
            && std::fs::write(&part, b).is_ok()
        {
            let _ = std::fs::rename(part, Self::file());
        }
    }
}

/// An open board with everything that belongs to it.
pub struct Doc {
    pub store: Store,
    pub board: Board,
    pub pictures: Pictures,
    pub players: Players,
    pub path: Option<PathBuf>,
    /// Folders things came from, for where to save.
    pub folders: Vec<PathBuf>,
    pub saved: u64,
    remembered: u64,
    changed_at: Instant,
    last_seen: u64,
    last_save: Instant,
    save_took: Duration,
    saving: bool,
}

impl Doc {
    fn new(gpu: &Arc<Gpu>, ctx: &Context, store: Store, items: Vec<Item>, path: Option<PathBuf>) -> Self {
        let now = Instant::now();
        Self {
            pictures: Pictures::new(gpu.clone(), &store, ctx),
            players: Players::new(gpu.clone(), &store, ctx),
            board: Board::new(items),
            store,
            path,
            folders: vec![],
            saved: 0,
            remembered: 0,
            changed_at: now,
            last_seen: 0,
            last_save: now,
            save_took: Duration::ZERO,
            saving: false,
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
}

pub struct Toast {
    pub text: String,
    pub until: f64,
    pub bad: bool,
}

pub struct App {
    pub ctx: Context,
    pub gpu: Arc<Gpu>,
    pub doc: Doc,
    pub view: View,
    pub canvas: Canvas,
    pub chrome: Chrome,
    pub prefs: Prefs,
    pub keymap: Keymap,
    pub desktop: Desktop,
    pub toasts: Vec<Toast>,
    pub imports: Vec<Arc<Progress>>,
    pub left_behind: Vec<Recovered>,
    pub drop_over: bool,
    pub click_through: bool,
    pub performance: bool,
    pub solo: HashSet<ItemId>,
    was_focused: bool,
    drops: Receiver<DropEvent>,
    arrived: (Sender<Imported>, Receiver<Imported>),
    closing: Vec<std::thread::JoinHandle<()>>,
    /// What we put on the clipboard ourselves, to paste it back with size and place.
    own_copy: Option<(u64, Vec<Item>)>,
    pub frames: std::collections::VecDeque<f32>,
    last_f: f64,
    pub release_pointer: bool,
    pub bench: Option<crate::bench::Bench>,
    /// Tab keys kept from egui.
    pub tabs: Vec<egui::Event>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Vec<PathBuf>, bench: Option<crate::bench::Bench>) -> Result<Self, String> {
        let ctx = cc.egui_ctx.clone();
        let gpu = Arc::new(Gpu::new(cc.wgpu_render_state.clone().ok_or("No graphics card was found")?));
        log::info!("graphics: {:?}", gpu.state.adapter.get_info());
        let prefs = Prefs::load();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, if prefs.dark { &theme::DARK } else { &theme::LIGHT });
        ctx.options_mut(|o| {
            o.zoom_with_keyboard = false;
            o.input_options.max_double_click_delay = 0.35;
        });
        let (send, drops) = unbounded();
        let wake = ctx.clone();
        let desktop = Desktop::new(cc, move |e| {
            let _ = send.send(e);
            wake.request_repaint();
        });
        desktop.set_opacity(prefs.opacity);
        let left_behind = store::left_behind();
        let wake = ctx.clone();
        let store = Store::create(move || wake.request_repaint())?;
        let mut app = Self {
            doc: Doc::new(&gpu, &ctx, store, vec![], None),
            gpu,
            view: View::default(),
            canvas: Canvas::default(),
            chrome: Chrome::default(),
            keymap: Keymap::new(&prefs.keys),
            prefs,
            desktop,
            toasts: vec![],
            imports: vec![],
            left_behind,
            drop_over: false,
            click_through: false,
            performance: false,
            solo: HashSet::new(),
            was_focused: true,
            drops,
            arrived: unbounded(),
            closing: vec![],
            own_copy: None,
            frames: Default::default(),
            last_f: -10.0,
            release_pointer: false,
            bench,
            tabs: vec![],
            ctx,
        };
        match open.as_slice() {
            [one] if one.extension().is_some_and(|e| e.eq_ignore_ascii_case(store::EXTENSION)) => app.open(one),
            [] => {}
            files => app.take_in(Incoming { files: files.to_vec(), ..Default::default() }, Pos2::ZERO),
        }
        Ok(app)
    }

    pub fn tokens(&self) -> &'static Tokens {
        if self.prefs.dark { &theme::DARK } else { &theme::LIGHT }
    }
    pub fn time(&self) -> f64 {
        self.ctx.input(|i| i.time)
    }
    pub fn say(&mut self, text: impl Into<String>) {
        self.toast(text.into(), false);
    }
    pub fn complain(&mut self, text: impl Into<String>) {
        let text = text.into();
        log::warn!("{text}");
        self.toast(text, true);
    }
    fn toast(&mut self, text: String, bad: bool) {
        let until = self.time() + if bad { 7.0 } else { 2.2 };
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast { text, until, bad });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        self.ctx.request_repaint();
    }

    // ---------- boards ----------

    fn state(&self) -> BoardState {
        let c = self.view.target();
        BoardState { items: self.doc.board.items().iter().map(|i| (**i).clone()).collect(), camera: Some([c.zoom, c.centre.x, c.centre.y]) }
    }

    fn replace(&mut self, doc: Doc, view: Option<View>) {
        self.settle_gesture(false);
        let old = std::mem::replace(&mut self.doc, doc);
        self.shut(old);
        self.solo.clear();
        self.own_copy = None;
        self.canvas = Canvas::default();
        self.imports.clear();
        self.arrived = unbounded();
        self.view = view.unwrap_or_default();
        let title = format!("{} - Reference", self.doc.name());
        self.ctx.send_viewport_cmd(ViewportCommand::Title(title));
    }

    /// Write what is left and let go of a board, without holding up the window.
    fn shut(&mut self, doc: Doc) {
        let state = BoardState { items: doc.board.items().iter().map(|i| (**i).clone()).collect(), camera: None };
        let Doc { store, board, pictures, players, path, saved, .. } = doc;
        drop((pictures, players));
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
                            StoreEvent::Saved { .. } => {}
                            StoreEvent::SaveFailed(_) => break,
                        }
                    }
                }
            }
            // not saved anywhere: it is offered on the start screen
            store.close(keep && !state.items.is_empty());
        };
        if let Ok(h) = std::thread::Builder::new().name("closing".into()).spawn(work) {
            self.closing.push(h);
        }
    }

    pub fn open(&mut self, path: &Path) {
        // a board that was closed a moment ago may still be on its way to disk
        for h in self.closing.drain(..) {
            let _ = h.join();
        }
        let wake = self.ctx.clone();
        match Store::open(path, move || wake.request_repaint()) {
            Ok((store, state)) => {
                let doc = Doc::new(&self.gpu, &self.ctx, store, state.items, Some(path.into()));
                self.replace(doc, state.camera.map(View::load));
                self.used(path);
                if state.camera.is_none() {
                    self.canvas.frame_when_shown = true;
                }
            }
            Err(e) => {
                self.prefs.recent.retain(|p| p != path);
                self.complain(format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
    }
    pub fn resume(&mut self, n: usize) {
        if n >= self.left_behind.len() {
            return;
        }
        let found = self.left_behind.remove(n);
        let wake = self.ctx.clone();
        match Store::resume(&found, move || wake.request_repaint()) {
            Ok((store, state)) => {
                let mut doc = Doc::new(&self.gpu, &self.ctx, store, state.items, found.project.clone());
                doc.board.revision = 1; // it differs from the project file
                doc.remembered = 1;
                self.replace(doc, None);
                self.canvas.frame_when_shown = true;
            }
            Err(e) => self.complain(e),
        }
    }
    fn new_board(&mut self) {
        let wake = self.ctx.clone();
        match Store::create(move || wake.request_repaint()) {
            Ok(store) => {
                let doc = Doc::new(&self.gpu, &self.ctx, store, vec![], None);
                self.replace(doc, None);
            }
            Err(e) => self.complain(e),
        }
    }
    fn used(&mut self, path: &Path) {
        self.prefs.recent.retain(|p| p != path);
        self.prefs.recent.insert(0, path.into());
        self.prefs.recent.truncate(RECENT);
        if let Some(d) = path.parent() {
            self.prefs.folders.retain(|p| p != d);
            self.prefs.folders.insert(0, d.into());
            self.prefs.folders.truncate(6);
        }
        self.prefs.save();
    }

    pub fn save_to(&mut self, path: PathBuf) {
        let mut path = path;
        if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case(store::EXTENSION)) {
            let mut s = path.into_os_string();
            s.push(format!(".{}", store::EXTENSION));
            path = s.into();
        }
        self.used(&path);
        self.doc.path = Some(path.clone());
        self.ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} - Reference", self.doc.name())));
        self.write(path);
    }
    fn write(&mut self, path: PathBuf) {
        self.doc.saving = true;
        self.doc.last_save = Instant::now();
        self.doc.remembered = self.doc.board.revision;
        self.doc.store.save(path, &self.state(), self.doc.board.revision);
    }

    /// Folders worth saving in, best first: where the media came from, then where boards were saved before.
    pub fn save_folders(&self) -> Vec<PathBuf> {
        let dull = [dirs::download_dir(), dirs::desktop_dir(), Some(std::env::temp_dir()), Some(crate::paths::data())];
        let mut out: Vec<PathBuf> = Vec::new();
        for f in &self.doc.folders {
            if dull.iter().flatten().any(|d| f.starts_with(d)) {
                continue;
            }
            for p in project_folders(f) {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        for p in &self.prefs.folders {
            if !out.contains(p) && p.exists() {
                out.push(p.clone());
            }
        }
        if out.is_empty() {
            out.extend(dirs::document_dir().or_else(dirs::home_dir));
        }
        out.truncate(6);
        out
    }

    /// Writing in the background: the working copy soon after every change, the project file a little later.
    fn keep_saved(&mut self) {
        while let Ok(e) = self.doc.store.events.try_recv() {
            match e {
                StoreEvent::Saved { path, took, revision } => {
                    self.doc.saving = false;
                    self.doc.saved = revision;
                    self.doc.save_took = took;
                    if self.doc.path.as_ref() != Some(&path) {
                        self.complain(format!("The file was changed by someone else. Saved beside it as {}", path.file_name().unwrap_or_default().to_string_lossy()));
                        self.used(&path);
                        self.doc.path = Some(path);
                    }
                }
                StoreEvent::SaveFailed(e) => {
                    self.doc.saving = false;
                    self.complain(format!("Not saved: {e}"));
                }
            }
        }
        let d = &mut self.doc;
        if d.board.revision != d.last_seen {
            d.last_seen = d.board.revision;
            d.changed_at = Instant::now();
        }
        if self.canvas.busy() || !(d.remembered != d.board.revision || d.unsaved() && d.path.is_some()) {
            return;
        }
        let quiet = d.changed_at.elapsed();
        if quiet < SETTLE {
            self.ctx.request_repaint_after(SETTLE - quiet);
            return;
        }
        if d.remembered != d.board.revision {
            d.remembered = d.board.revision;
            let state = self.state();
            self.doc.store.remember(&state);
        }
        let d = &self.doc;
        if let Some(path) = d.path.clone().filter(|_| d.unsaved() && !d.saving) {
            // a board that takes long to write is written less often
            let pause = AUTOSAVE.max(d.save_took * 10);
            match pause.checked_sub(d.last_save.elapsed()) {
                None | Some(Duration::ZERO) => self.write(path),
                Some(left) => self.ctx.request_repaint_after(left),
            }
        }
    }

    // ---------- in ----------

    pub fn take_in(&mut self, incoming: Incoming, at: Pos2) {
        if incoming.is_empty() {
            self.say("Nothing to paste");
            return;
        }
        let (send, ctx) = (self.arrived.0.clone(), self.ctx.clone());
        let p = import::start(&self.doc.store, incoming, at, move |i| {
            let _ = send.send(i);
            ctx.request_repaint();
        });
        self.imports.push(p);
    }

    fn place(&mut self, found: Imported) {
        if let Some(b) = found.board {
            if self.doc.board.items().is_empty() {
                self.open(&b);
            } else if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).arg(b).spawn();
            }
            return;
        }
        for f in found.folders {
            if !self.doc.folders.contains(&f) {
                self.doc.folders.push(f);
            }
        }
        let first = self.doc.board.items().is_empty();
        let mut items: Vec<Item> = Vec::new();
        for m in &found.media {
            let k = import_scale(m.width, m.height);
            let name = Path::new(&m.name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
            items.push(Item {
                id: self.doc.board.new_id(),
                content: Content::Media(m.hash.clone()),
                name,
                x: 0.0,
                y: 0.0,
                w: m.width,
                h: m.height,
                sx: k,
                sy: k,
                rot: 0.0,
                crop: FULL_CROP,
                group: 0,
            });
        }
        if let Some(text) = found.note {
            items.push(self.note(text));
        }
        if !items.is_empty() {
            log::info!("added {} items", items.len());
            layout_rows(&mut items, found.at);
            // pasted twice in the same place: beside each other, not hidden
            while items.len() == 1 && self.doc.board.items().iter().any(|i| (i.centre() - items[0].centre()).length() < 1.0) {
                let c = items[0].centre() + vec2(32.0, 32.0);
                items[0].set_centre(c);
            }
            self.doc.board.add(items);
            if first {
                self.canvas.frame_when_shown = true;
            }
        }
        match found.errors.as_slice() {
            [] => {}
            [one] => self.complain(one.clone()),
            [one, rest @ ..] => self.complain(format!("{one} (and {} more)", rest.len())),
        }
    }

    pub fn note(&mut self, text: String) -> Item {
        Item {
            id: self.doc.board.new_id(),
            content: Content::Note(text),
            name: "Note".into(),
            x: 0.0,
            y: 0.0,
            w: 320.0,
            h: 64.0,
            sx: 1.0,
            sy: 1.0,
            rot: 0.0,
            crop: FULL_CROP,
            group: 0,
        }
    }

    fn receive(&mut self, area: Rect) {
        while let Ok(e) = self.drops.try_recv() {
            match e {
                DropEvent::Over => self.drop_over = true,
                DropEvent::Left => self.drop_over = false,
                DropEvent::Dropped(incoming, at) => {
                    self.drop_over = false;
                    let k = self.ctx.pixels_per_point();
                    let at = self.view.to_board(area, Pos2::new(at[0] / k, at[1] / k));
                    self.take_in(incoming, at);
                }
            }
        }
        // where the window library takes the drop (not Windows)
        let files: Vec<PathBuf> = self.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !files.is_empty() {
            let at = self.pointer_on_board(area);
            self.take_in(Incoming { files, ..Default::default() }, at);
        }
        while let Ok(i) = self.arrived.1.try_recv() {
            self.place(i);
        }
        self.imports.retain(|p| p.total.load(Ordering::Relaxed) == 0 || p.done.load(Ordering::Relaxed) < p.total.load(Ordering::Relaxed));
        if self.arrived.1.is_empty() && !self.imports.is_empty() {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The pointer when it is over the window, else the middle of the view.
    pub fn pointer_on_board(&self, area: Rect) -> Pos2 {
        let p = self.ctx.pointer_latest_pos().filter(|p| area.contains(*p)).unwrap_or(area.center());
        self.view.to_board(area, p)
    }

    // ---------- out ----------

    fn copy(&mut self, as_image: bool, file_only: bool) -> bool {
        let items: Vec<Arc<Item>> = self.doc.board.selected().cloned().collect();
        if items.is_empty() {
            return false;
        }
        let result = crate::export::offer(&self.doc.store, &items, as_image).and_then(|mut o| {
            if file_only {
                o = platform::Offer { files: o.files, ..Default::default() };
            }
            platform::clipboard_write(&o)
        });
        match result {
            Ok(()) => {
                self.own_copy = (!as_image && !file_only).then(|| (platform::clipboard_stamp(), items.iter().map(|i| (**i).clone()).collect()));
                let what = match items.as_slice() {
                    [one] => one.name.clone(),
                    many => format!("{} items", many.len()),
                };
                self.say(format!("Copied {what}"));
                true
            }
            Err(e) => {
                self.complain(format!("Not copied: {e}"));
                false
            }
        }
    }

    fn paste(&mut self, area: Rect) {
        let at = self.pointer_on_board(area);
        if let Some((stamp, items)) = &self.own_copy
            && *stamp == platform::clipboard_stamp()
        {
            let mut items = self.doc.board.with_new_ids(items.clone());
            if let Some(b) = union(items.iter().map(|i| i.bounds())) {
                for i in &mut items {
                    i.set_centre(i.centre() + (at - b.center()));
                }
            }
            self.doc.board.add(items);
            return;
        }
        self.take_in(platform::clipboard_read(), at);
    }

    /// The pointer left the window with something in hand: other programs can take it.
    pub fn drag_out(&mut self) {
        let items: Vec<Arc<Item>> = self.doc.board.selected().cloned().collect();
        let mut files = Vec::new();
        for i in &items {
            if let Some(m) = self.doc.media(i) {
                match crate::export::file(&self.doc.store, i, &m) {
                    Ok(f) => files.push(f),
                    Err(e) => self.complain(format!("{}: {e}", i.name)),
                }
            }
        }
        self.release_pointer = true;
        if files.is_empty() {
            return;
        }
        if let Err(e) = self.desktop.drag_out(&files) {
            self.complain(e);
        }
        self.ctx.request_repaint();
    }

    // ---------- actions ----------

    pub fn start(&mut self, kind: Kind, area: Rect) {
        let from = self.pointer_on_board(area);
        let items = self.doc.board.selected().cloned().collect();
        self.doc.board.begin();
        match Transform::new(kind, true, items, from, None) {
            Some(t) => self.canvas.gesture = Gesture::Transform(t),
            None => self.doc.board.cancel(),
        }
    }
    pub fn settle_gesture(&mut self, keep: bool) {
        if keep {
            self.doc.board.commit()
        } else {
            self.doc.board.cancel()
        }
        self.canvas.gesture = Gesture::None;
        self.canvas.guides.clear();
        self.canvas.label = None;
    }

    pub fn focus(&mut self, area: Rect, everything: bool) {
        let b = &self.doc.board;
        let all = || if self.solo.is_empty() { b.bounds() } else { union(b.items().iter().filter(|i| self.solo.contains(&i.id)).map(|i| i.bounds())) };
        let target = if everything { all() } else { b.selection_bounds().or_else(all) };
        if let Some(t) = target {
            let now = self.time();
            self.view.go(self.fit(area, t), now);
            self.canvas.before_focus = None;
        }
    }
    /// `b` as large as it can be in what the bar and the media panel leave free.
    pub fn fit(&self, area: Rect, b: Rect) -> Camera {
        let mut free = area;
        if area.height() > 240.0 {
            free.min.y += theme::BAR;
        }
        if self.prefs.panel {
            free.max.x -= crate::chrome::panel_width(area);
        }
        let mut to = View::fit(free, b);
        to.centre -= (free.center() - area.center()) / to.zoom;
        to
    }

    pub fn why_not(&self, a: Action) -> bool {
        !crate::keymap::command(a).selection || !self.doc.board.selection.is_empty()
    }

    pub fn run(&mut self, a: Action, area: Rect) {
        use Action::*;
        if !self.why_not(a) {
            self.say("Select something first");
            return;
        }
        if !matches!(self.canvas.gesture, Gesture::None | Gesture::Crop { .. }) {
            self.settle_gesture(true);
        }
        if matches!(self.canvas.gesture, Gesture::Crop { .. }) && a != Crop {
            self.settle_gesture(true);
        }
        let now = self.time();
        match a {
            New => self.new_board(),
            Open => {
                let dir = self.prefs.folders.first().cloned();
                let mut d = rfd::FileDialog::new().add_filter("Reference board", &[store::EXTENSION]);
                if let Some(dir) = dir {
                    d = d.set_directory(dir);
                }
                if let Some(p) = d.pick_file() {
                    self.open(&p);
                }
            }
            Save => match self.doc.path.clone() {
                Some(p) => {
                    self.write(p);
                    self.say("Saved");
                }
                None => self.chrome.ask_save(&self.doc, self.save_folders()),
            },
            SaveAs => self.chrome.ask_save(&self.doc, self.save_folders()),
            Import => {
                if let Some(files) = rfd::FileDialog::new().pick_files() {
                    let at = self.view.to_board(area, area.center());
                    self.take_in(Incoming { files, ..Default::default() }, at);
                }
            }
            Undo => {
                if !self.doc.board.undo() {
                    self.say("Nothing to undo");
                }
            }
            Redo => {
                if !self.doc.board.redo() {
                    self.say("Nothing to redo");
                }
            }
            Cut => {
                if self.copy(false, false) {
                    self.doc.board.delete_selected();
                }
            }
            Copy => {
                self.copy(false, false);
            }
            CopyImage => {
                self.copy(true, false);
            }
            CopyFile => {
                self.copy(false, true);
            }
            Paste => self.paste(area),
            SelectAll => self.doc.board.selection = self.doc.board.items().iter().filter(|i| self.shown(i.id)).map(|i| i.id).collect(),
            SelectVectors => {
                let ids: HashSet<ItemId> = self
                    .doc
                    .board
                    .items()
                    .iter()
                    .filter(|i| self.doc.media(i).is_some_and(|m| m.kind == MediaKind::Vector || m.ext == "eps" || m.ext == "ai"))
                    .map(|i| i.id)
                    .collect();
                if ids.is_empty() {
                    self.say("No vector files on this board");
                }
                self.doc.board.selection = ids;
            }
            Delete => self.doc.board.delete_selected(),
            Duplicate => {
                self.doc.board.begin();
                self.doc.board.duplicate_selected();
                self.start(Kind::Move, area);
            }
            Move => self.start(Kind::Move, area),
            Scale => self.start(Kind::Scale, area),
            Rotate => self.start(Kind::Rotate, area),
            ResetScale => {
                let doc = &mut self.doc;
                let sizes: std::collections::HashMap<ItemId, f32> = doc.board.selected().map(|i| (i.id, if i.media().is_some() { import_scale(i.w, i.h) } else { 1.0 })).collect();
                doc.board.edit_selected(|i| {
                    let k = sizes[&i.id];
                    i.sx = k * i.sx.signum();
                    i.sy = k * i.sy.signum();
                });
            }
            ResetRotation => self.doc.board.edit_selected(|i| i.rot = 0.0),
            MirrorX => self.doc.board.edit_selected(|i| i.sx = -i.sx),
            MirrorY => self.doc.board.edit_selected(|i| i.sy = -i.sy),
            Crop => {
                if matches!(self.canvas.gesture, Gesture::Crop { .. }) {
                    self.settle_gesture(true);
                } else {
                    let one: Vec<ItemId> = self.doc.board.selected().filter(|i| i.media().is_some()).map(|i| i.id).collect();
                    if let [id] = one[..] {
                        self.doc.board.begin();
                        self.canvas.gesture = Gesture::Crop { id, grab: None };
                    } else {
                        self.say("Select one picture to crop");
                    }
                }
            }
            ResetCrop => self.doc.board.edit_selected(|i| crate::transform::set_crop(i, FULL_CROP)),
            Group => self.doc.board.group_selected(true),
            Ungroup => self.doc.board.group_selected(false),
            Arrange => {
                self.doc.board.arrange();
                self.focus(area, self.doc.board.selection.len() < 2);
            }
            Front => self.doc.board.reorder_selected(true),
            Back => self.doc.board.reorder_selected(false),
            Note => {
                let at = self.pointer_on_board(area);
                let mut n = self.note(String::new());
                // readable where you are, however far out that is
                let k = 1.0 / self.view.now.zoom.max(1e-4);
                (n.sx, n.sy) = (k, k);
                n.set_centre(at);
                let id = n.id;
                self.doc.board.begin();
                self.doc.board.add(vec![n]);
                self.canvas.edit_note(id, String::new());
            }
            Rename => {
                let one = self.doc.board.selected().next().map(|i| i.name.clone()).unwrap_or_default();
                self.chrome.ask_name(one);
            }
            Focus => {
                let twice = now - self.last_f < 0.35;
                self.last_f = if twice { -10.0 } else { now };
                self.focus(area, twice);
            }
            FrameAll => self.focus(area, true),
            Zoom1 | Zoom2 | Zoom4 | Zoom8 => {
                let n = match a {
                    Zoom1 => 1.0,
                    Zoom2 => 2.0,
                    Zoom4 => 4.0,
                    _ => 8.0,
                };
                // 100% = one pixel of the picture on one pixel of the screen
                let of = self.doc.board.selected().next().map(|i| i.sx.abs()).filter(|s| *s > 0.0).unwrap_or(1.0);
                let at = match self.doc.board.selection_bounds() {
                    Some(b) => self.view.to_screen(area, b.center()),
                    None => self.ctx.pointer_latest_pos().filter(|p| area.contains(*p)).unwrap_or(area.center()),
                };
                self.view.zoom_to(area, at, n / of / self.ctx.pixels_per_point(), Some((now, theme::FRAME_TIME)));
            }
            Solo => {
                if self.solo.is_empty() || self.solo != self.doc.board.selection && !self.doc.board.selection.is_empty() {
                    if self.doc.board.selection.is_empty() {
                        self.say("Select something first");
                    } else {
                        self.solo = self.doc.board.selection.clone();
                        self.focus(area, true);
                    }
                } else {
                    self.solo.clear();
                }
            }
            Play => {
                let of = |i: &Item| self.doc.media(i).filter(|m| matches!(m.kind, MediaKind::Video | MediaKind::Animation)).map(|m| m.hash.clone());
                let mut all: HashSet<String> = self.doc.board.selected().filter_map(|i| of(i)).collect();
                if all.is_empty() {
                    all = self.doc.board.items().iter().filter_map(|i| of(i)).collect();
                }
                let on = !all.iter().any(|h| self.doc.players.playing(h));
                for h in all {
                    self.doc.players.set_playing(&h, on);
                }
            }
            FrameBack | FrameOn => {
                let videos: Vec<Arc<Media>> = self.doc.board.selected().filter_map(|i| self.doc.media(i)).filter(|m| m.kind == MediaKind::Video).collect();
                for m in videos {
                    let step = 1.0 / m.fps.max(1.0);
                    self.doc.players.step(&m, if a == FrameOn { step } else { -step });
                }
            }
            NudgeLeft | NudgeRight | NudgeUp | NudgeDown | NudgeLeft10 | NudgeRight10 | NudgeUp10 | NudgeDown10 => {
                let d = match a {
                    NudgeLeft => vec2(-1.0, 0.0),
                    NudgeRight => vec2(1.0, 0.0),
                    NudgeUp => vec2(0.0, -1.0),
                    NudgeDown => vec2(0.0, 1.0),
                    NudgeLeft10 => vec2(-10.0, 0.0),
                    NudgeRight10 => vec2(10.0, 0.0),
                    NudgeUp10 => vec2(0.0, -10.0),
                    _ => vec2(0.0, 10.0),
                };
                // as far as it looks, whatever the zoom
                let d = d / self.view.now.zoom.min(1.0);
                self.doc.board.edit_selected(|i| i.set_centre(i.centre() + d));
            }
            Search => self.chrome.ask_search(),
            Panel => {
                self.prefs.panel = !self.prefs.panel;
                self.prefs.save();
            }
            Maximize => {
                let on = self.ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                self.ctx.send_viewport_cmd(ViewportCommand::Maximized(!on));
            }
            OnTop => {
                self.prefs.on_top = !self.prefs.on_top;
                self.prefs.save();
                self.apply_on_top();
            }
            ClickThrough => {
                self.click_through = true;
                self.was_focused = true;
                self.ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(true));
                self.ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
                self.say("Clicks go through. Pick Reference in the taskbar to get it back");
            }
            Theme => {
                self.prefs.dark = !self.prefs.dark;
                self.prefs.save();
                theme::apply(&self.ctx, self.tokens());
            }
            Keys => self.chrome.ask_keys(),
            Reveal => {
                let first = self.doc.board.selected().next().cloned();
                if let Some(m) = first.and_then(|i| self.doc.media(&i)) {
                    match self.doc.store.file(&m.hash) {
                        Ok(p) => platform::reveal(&p),
                        Err(e) => self.complain(e),
                    }
                }
            }
            OpenLink => {
                let link = self.doc.board.selected().find_map(|i| self.doc.media(i)?.url.clone());
                match link.filter(|l| l.starts_with("http")) {
                    Some(l) => self.ctx.open_url(egui::OpenUrl::new_tab(l)),
                    None => self.say("This did not come from a link"),
                }
            }
            Performance => self.performance = !self.performance,
        }
        self.ctx.request_repaint();
    }

    pub fn shown(&self, id: ItemId) -> bool {
        self.solo.is_empty() || self.solo.contains(&id)
    }

    pub fn apply_on_top(&self) {
        self.ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.prefs.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }));
    }

    fn watch_focus(&mut self) {
        let focused = self.ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if self.click_through && focused && !self.was_focused {
            self.click_through = false;
            self.ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(false));
            self.apply_on_top();
            self.desktop.set_opacity(self.prefs.opacity);
        }
        self.was_focused = focused;
    }
}

/// `X:\Job\Assets\Refs` says `X:\Job\Assets\Refs`, then the project above it.
fn project_folders(from: &Path) -> Vec<PathBuf> {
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

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        // the button went up inside another program
        if std::mem::take(&mut self.release_pointer) {
            let pos = ctx.pointer_latest_pos().unwrap_or_default();
            raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
            raw.events.push(egui::Event::PointerGone);
        }
        // egui would walk through the buttons with Tab, and Space would then press one
        if !ctx.egui_wants_keyboard_input() && !self.chrome.takes_keys() {
            let tab = |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::Tab, .. });
            self.tabs.extend(raw.events.iter().filter(|e| tab(e)).cloned());
            raw.events.retain(|e| !tab(e));
        }
        // copy and paste arrive as keys, because the board takes more than text; text fields get theirs back
        if ctx.egui_wants_keyboard_input() {
            let mut extra = vec![];
            raw.events.retain(|e| {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { return true };
                if !modifiers.command || modifiers.alt || modifiers.shift {
                    return true;
                }
                extra.push(match key {
                    egui::Key::C => egui::Event::Copy,
                    egui::Key::X => egui::Event::Cut,
                    egui::Key::V => egui::Event::Paste(platform::clipboard_read().text.unwrap_or_default()),
                    _ => return true,
                });
                false
            });
            raw.events.extend(extra);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let began = Instant::now();
        let area = ui.max_rect();
        self.watch_focus();
        self.receive(area);
        self.doc.pictures.begin();
        self.canvas_ui(ui, area);
        self.chrome_ui(ui, area);
        self.doc.pictures.end();
        let zoom = self.view.target().zoom;
        self.doc.players.end(zoom);
        self.keep_saved();
        self.closing.retain(|h| !h.is_finished());
        // text that a field copied goes out through the same door as everything else
        let copied = self.ctx.output_mut(|o| {
            let mut text = None;
            o.commands.retain(|c| {
                if let egui::OutputCommand::CopyText(t) = c {
                    text = Some(t.clone());
                    false
                } else {
                    true
                }
            });
            text
        });
        if let Some(text) = copied {
            let _ = platform::clipboard_write(&platform::Offer { text: Some(text), ..Default::default() });
        }
        self.frames.push_back(began.elapsed().as_secs_f32() * 1000.0);
        if self.frames.len() > 240 {
            self.frames.pop_front();
        }
        self.run_bench(area);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        self.tokens().bg.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self) {
        self.prefs.save();
        let wake = self.ctx.clone();
        // the last board is written before the window's process ends
        if let Ok(empty) = Store::create(move || wake.request_repaint()) {
            let doc = Doc::new(&self.gpu, &self.ctx, empty, vec![], None);
            let old = std::mem::replace(&mut self.doc, doc);
            self.shut(old);
            self.doc.store.close(false);
        }
        for h in self.closing.drain(..) {
            let _ = h.join();
        }
    }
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
