//! The file window: where a file is saved, and which files are opened. It knows nothing about the board,
//! only what `Host` and `Request` tell it, so that other apps can use it as it is.
//!
//! The window never waits for a disk: folders, drives and pictures are read on other threads.

mod list;
mod name;
mod thumbs;
mod view;

use list::{Ask, Found, Sort};
pub use list::{Entry, Kind};

use crate::media::Pixels;
use crate::platform::{self, Drive};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Context, Pos2};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use thumbs::Thumbs;

/// The picture of a file, about so many pixels on its longest side. Runs on another thread.
pub type MakePicture = fn(&Entry, u32) -> Result<Pixels, String>;

/// The app it is used in.
#[derive(Clone, Copy)]
pub struct Host {
    pub name: &'static str,
    /// The ending of the app's own files, and what one is called.
    pub ext: &'static str,
    pub own: &'static str,
    pub picture: MakePicture,
}

/// What it remembers between runs. Belongs to this app alone.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub pins: Vec<PathBuf>,
    /// The width of the left side.
    pub side: f32,
    /// The width of a thumbnail.
    pub tile: f32,
    /// Folders shown another way than they would be by themselves: `true` as thumbnails.
    pub views: Vec<(PathBuf, bool)>,
}
impl Default for Settings {
    fn default() -> Self {
        Self { pins: vec![], side: 200.0, tile: view::TILES[1].1, views: vec![] }
    }
}
const VIEWS: usize = 60;

pub enum Mode {
    /// `own` is the file as it was saved before: replacing that needs no question.
    Save { name: String, own: Option<PathBuf>, suggest: fn(&Path) -> String },
    /// `any`: other files than the app's own too, and more than one.
    Open { any: bool, many: bool },
}

pub struct Request {
    pub title: &'static str,
    pub ok: &'static str,
    pub mode: Mode,
    pub dir: PathBuf,
}

pub enum Answer {
    Save(PathBuf),
    Files(Vec<PathBuf>),
    Cancel,
}

/// What comes back from other threads.
enum News {
    Found(Found),
    Drive(PathBuf, Option<Drive>),
    /// Whether something with the name that is about to be saved is there already.
    Free(PathBuf, std::io::Result<bool>),
    Made(PathBuf, std::io::Result<()>),
}

/// A text being written in place of something else.
#[derive(Default)]
struct Writing {
    text: String,
    new: bool,
    bad: Option<String>,
}
impl Writing {
    fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), new: true, bad: None }
    }
}

/// Folders on their way to the pins.
struct Drag {
    dirs: Vec<PathBuf>,
    from: Pos2,
    /// The pointer has moved far enough to mean it.
    on: bool,
}

enum Popup {
    Options,
    /// On the picked files, a pin, or the folder itself.
    Files,
    Pin(PathBuf),
    Here,
}

pub struct Explorer {
    host: Host,
    title: &'static str,
    ok: &'static str,
    mode: Mode,
    ctx: Context,
    news: (Sender<News>, Receiver<News>),
    thumbs: Thumbs,
    drives: Vec<(PathBuf, Option<Drive>)>,

    dir: PathBuf,
    back: Vec<PathBuf>,
    on: Vec<PathBuf>,
    ask: Ask,
    ticket: u64,
    stop: Arc<AtomicBool>,
    all: Vec<Arc<Entry>>,
    /// `all` as it is shown: filtered and sorted.
    list: Vec<Arc<Entry>>,
    folders: usize,
    names: HashSet<String>,
    done: bool,
    error: Option<String>,
    since: f64,

    sort: Sort,
    down: bool,
    filter: Option<Kind>,
    /// Everything in the subfolders at once.
    flat: bool,
    picked: HashSet<PathBuf>,
    focus: Option<usize>,
    anchor: usize,
    /// To pick when the list is there.
    pick: Option<PathBuf>,
    show: Option<usize>,

    name_by_hand: bool,
    focus_name: bool,
    /// Enter was pressed in the name.
    entered: bool,
    checking: Option<PathBuf>,
    /// The user has seen that this one is there already.
    warned: Option<PathBuf>,
    trouble: Option<String>,

    find: Option<Writing>,
    /// When what is written there is looked for.
    find_at: Option<f64>,
    path: Option<Writing>,
    folder: Option<Writing>,
    popup: Option<(Popup, Pos2, bool)>,
    drag: Option<Drag>,
    side_open: bool,
    was_active: bool,
}

/// The nearest folder that a path given by hand means.
fn typed(text: &str, from: &Path) -> PathBuf {
    let text = text.trim().trim_matches('"').trim();
    // "D:" alone would be the current folder of that drive
    let whole = if text.len() == 2 && text.ends_with(':') { format!("{text}\\") } else { text.to_string() };
    from.join(whole)
}

impl Explorer {
    pub fn new(ctx: &Context, host: Host, request: Request) -> Self {
        let news = unbounded();
        let drives: Vec<_> = platform::drives().into_iter().map(|d| (d, None)).collect();
        for (path, _) in &drives {
            let (path, send, ctx) = (path.clone(), news.0.clone(), ctx.clone());
            // one each: a network drive that is gone answers after half a minute
            let _ = std::thread::Builder::new().name("drive".into()).spawn(move || {
                let drive = platform::look_at_drive(&path);
                let _ = send.send(News::Drive(path, drive));
                ctx.request_repaint();
            });
        }
        let saving = matches!(request.mode, Mode::Save { .. });
        let mut e = Self {
            thumbs: Thumbs::new(ctx, host.picture),
            host,
            title: request.title,
            ok: request.ok,
            name_by_hand: matches!(&request.mode, Mode::Save { own: Some(_), .. }),
            mode: request.mode,
            ctx: ctx.clone(),
            news,
            drives,
            dir: PathBuf::new(),
            back: vec![],
            on: vec![],
            ask: Ask::default(),
            ticket: 0,
            stop: Arc::default(),
            all: vec![],
            list: vec![],
            folders: 0,
            names: HashSet::new(),
            done: false,
            error: None,
            since: 0.0,
            sort: Sort::Name,
            down: false,
            filter: None,
            flat: false,
            picked: HashSet::new(),
            focus: None,
            anchor: 0,
            pick: None,
            show: None,
            focus_name: saving,
            entered: false,
            checking: None,
            warned: None,
            trouble: None,
            find: None,
            find_at: None,
            path: None,
            folder: None,
            popup: None,
            drag: None,
            side_open: false,
            was_active: true,
        };
        e.enter(request.dir, None);
        e
    }

    // ---------- going places ----------

    pub fn go(&mut self, dir: PathBuf) {
        self.go_and_pick(dir, None);
    }
    fn go_and_pick(&mut self, dir: PathBuf, pick: Option<PathBuf>) {
        if dir != self.dir {
            self.back.push(std::mem::take(&mut self.dir));
            self.on.clear();
        }
        self.enter(dir, pick);
    }
    fn step(&mut self, back: bool) {
        let from = if back { &mut self.back } else { &mut self.on };
        if let Some(to) = from.pop() {
            let here = std::mem::take(&mut self.dir);
            if back { &mut self.on } else { &mut self.back }.push(here.clone());
            let inside = here.starts_with(&to).then_some(here);
            self.enter(to, inside);
        }
    }
    fn up(&mut self) {
        if let Some(up) = self.dir.parent() {
            self.go_and_pick(up.into(), Some(self.dir.clone()));
        }
    }
    fn enter(&mut self, dir: PathBuf, pick: Option<PathBuf>) {
        self.clear(dir, pick);
        self.scan();
        self.suggest();
    }
    fn clear(&mut self, dir: PathBuf, pick: Option<PathBuf>) {
        self.dir = dir;
        self.pick = pick;
        self.all.clear();
        self.list.clear();
        self.folders = 0;
        self.names.clear();
        self.picked.clear();
        self.focus = None;
        self.anchor = 0;
        self.find = None;
        self.find_at = None;
        self.path = None;
        self.folder = None;
        self.flat = false;
        self.side_open = false;
        self.trouble = None;
    }
    /// The board is named after the project it is put in, until the user has named it.
    fn suggest(&mut self) {
        if let Mode::Save { name, suggest, .. } = &mut self.mode
            && !self.name_by_hand
        {
            *name = suggest(&self.dir);
            // what was marked before is written anew
            self.focus_name = true;
        }
    }
    /// A name that is only suggested never lands on another file.
    fn free_name(&mut self) {
        while !self.name_by_hand
            && self.target().is_some_and(|t| self.taken(&t))
            && let Mode::Save { name, .. } = &mut self.mode
            && let Some(next) = name::version(name, true)
        {
            *name = next;
            self.focus_name = true;
        }
    }
    /// Read this folder again. What is shown stays until the answer is there.
    fn scan(&mut self) {
        let find = self.find.as_ref().map(|f| f.text.trim().to_string()).unwrap_or_default();
        self.start(Ask { dir: self.dir.clone(), typed: false, deep: self.flat, find });
    }
    fn start(&mut self, ask: Ask) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::default();
        self.ticket += 1;
        self.done = false;
        self.since = self.ctx.input(|i| i.time);
        self.ask = ask.clone();
        let (stop, ticket, own) = (self.stop.clone(), self.ticket, self.host.ext);
        self.send(move |tell| list::scan(&ask, ticket, own, &stop, |f| tell(News::Found(f))));
    }
    /// Do something that may take time.
    fn send(&self, work: impl FnOnce(&dyn Fn(News)) + Send + 'static) {
        let (send, ctx) = (self.news.0.clone(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("explorer".into()).spawn(move || {
            work(&|news| {
                let _ = send.send(news);
                ctx.request_repaint();
            });
        });
    }

    /// What other threads found. Some = the user's answer is ready.
    fn receive(&mut self) -> Option<Answer> {
        let mut answer = None;
        while let Ok(news) = self.news.1.try_recv() {
            match news {
                News::Found(f) => self.found(f),
                News::Drive(path, None) => self.drives.retain(|d| d.0 != path),
                News::Drive(path, drive) => {
                    if let Some(d) = self.drives.iter_mut().find(|d| d.0 == path) {
                        d.1 = drive;
                    }
                }
                News::Free(path, there) => {
                    // the name may have been changed while the disk answered
                    if self.checking.take_if(|c| *c == path).is_none() {
                        continue;
                    }
                    match there {
                        Ok(false) => answer = Some(Answer::Save(path)),
                        Ok(true) => self.warned = Some(path),
                        Err(e) => self.trouble = Some(format!("The folder can't be used: {e}")),
                    }
                }
                News::Made(path, Ok(())) => {
                    self.go(path);
                }
                News::Made(_, Err(e)) => {
                    if let Some(f) = &mut self.folder {
                        f.bad = Some(if e.kind() == std::io::ErrorKind::AlreadyExists { "Already exists".into() } else { e.to_string() });
                    }
                }
            }
        }
        answer
    }
    fn found(&mut self, f: Found) {
        if f.ticket != self.ticket {
            return;
        }
        if self.ask.typed {
            if f.error.is_some() {
                if let Some(p) = &mut self.path {
                    p.bad = f.error;
                }
                self.scan();
                return;
            }
            if f.dir != self.dir {
                self.back.push(std::mem::take(&mut self.dir));
                self.on.clear();
            }
            self.clear(f.dir.clone(), f.pick.clone());
            self.suggest();
            self.ask = Ask { dir: f.dir.clone(), ..Default::default() };
        }
        let moved = f.dir != self.dir;
        self.dir = f.dir;
        self.done = f.done;
        self.error = f.error;
        self.all = f.list;
        self.names = f.names;
        self.arrange();
        if moved {
            self.suggest();
        }
        self.free_name();
        if let Some(at) = self.pick.as_ref().and_then(|p| self.list.iter().position(|e| e.path == *p)) {
            self.pick = None;
            self.pick_one(at);
        }
    }
    /// Filter and sort what there is.
    fn arrange(&mut self) {
        let kept = |e: &&Arc<Entry>| e.folder() || self.filter.is_none_or(|k| e.kind == k);
        self.list = self.all.iter().filter(kept).cloned().collect();
        list::sort(&mut self.list, self.sort, self.down);
        self.folders = self.list.iter().position(|e| !e.folder()).unwrap_or(self.list.len());
        if !self.picked.is_empty() {
            let there: HashSet<&PathBuf> = self.list.iter().map(|e| &e.path).collect();
            self.picked.retain(|p| there.contains(p));
        }
        self.focus = self.focus.filter(|_| self.picked.len() == 1).and_then(|_| self.list.iter().position(|e| self.picked.contains(&e.path)));
    }

    // ---------- what is picked ----------

    fn pick_one(&mut self, at: usize) {
        self.pick_at(at, false, false);
    }
    fn pick_at(&mut self, at: usize, add: bool, range: bool) {
        let Some(e) = self.list.get(at).cloned() else { return };
        let many = matches!(self.mode, Mode::Open { many: true, .. });
        if range && many {
            if !add {
                self.picked.clear();
            }
            let anchor = self.anchor.min(self.list.len() - 1);
            self.picked.extend(self.list[anchor.min(at)..=anchor.max(at)].iter().map(|e| e.path.clone()));
        } else if add && many {
            if !self.picked.remove(&e.path) {
                self.picked.insert(e.path.clone());
            }
            self.anchor = at;
        } else {
            self.picked = [e.path.clone()].into();
            self.anchor = at;
        }
        self.focus = Some(at);
        self.show = Some(at);
        // an existing file gives its name
        if let Mode::Save { name, .. } = &mut self.mode
            && e.kind == Kind::Own
        {
            *name = name::stem(&e.name, self.host.ext).to_string();
            self.name_by_hand = true;
            self.changed_name();
        }
    }
    fn pick_all(&mut self) {
        if matches!(self.mode, Mode::Open { many: true, .. }) {
            self.picked = self.list.iter().filter(|e| !e.folder()).map(|e| e.path.clone()).collect();
        }
    }
    fn picked_entries(&self) -> impl Iterator<Item = &Arc<Entry>> {
        self.list.iter().filter(|e| self.picked.contains(&e.path))
    }
    fn takes(&self, e: &Entry) -> bool {
        match self.mode {
            Mode::Save { .. } => true,
            Mode::Open { any, .. } => any || e.kind == Kind::Own,
        }
    }

    // ---------- the answer ----------

    /// Double-click or Enter on one of them.
    fn open(&mut self, e: &Arc<Entry>) -> Option<Answer> {
        if e.folder() {
            self.go(e.path.clone());
            return None;
        }
        match self.mode {
            Mode::Save { .. } => {
                if e.kind == Kind::Own {
                    self.save(false)
                } else {
                    None
                }
            }
            Mode::Open { .. } => self.takes(e).then(|| Answer::Files(vec![e.path.clone()])),
        }
    }
    /// The button at the bottom.
    fn accept(&mut self) -> Option<Answer> {
        let picked: Vec<_> = self.picked_entries().cloned().collect();
        if let [one] = picked.as_slice()
            && one.folder()
        {
            self.go(one.path.clone());
            return None;
        }
        let files: Vec<_> = picked.iter().filter(|e| !e.folder() && self.takes(e)).map(|e| e.path.clone()).collect();
        (!files.is_empty()).then_some(Answer::Files(files))
    }

    fn changed_name(&mut self) {
        self.checking = None;
        self.warned = None;
        self.trouble = None;
    }
    /// Where it would be saved now. None = not with this name.
    fn target(&self) -> Option<PathBuf> {
        let Mode::Save { name, .. } = &self.mode else { return None };
        let stem = name::stem(name, self.host.ext);
        (!stem.is_empty() && name::trouble(stem).is_none() && self.error.is_none()).then(|| self.dir.join(format!("{stem}.{}", self.host.ext)))
    }
    /// There is another file with this name.
    fn taken(&self, target: &Path) -> bool {
        let Mode::Save { own, .. } = &self.mode else { return false };
        if own.as_deref() == Some(target) {
            return false;
        }
        self.warned.as_deref() == Some(target) || target.file_name().is_some_and(|n| self.names.contains(&n.to_string_lossy().to_lowercase()))
    }
    /// `sure`: the user pressed a button that said Replace. Otherwise the first time only warns.
    fn save(&mut self, sure: bool) -> Option<Answer> {
        let target = self.target()?;
        let Mode::Save { own, .. } = &self.mode else { return None };
        if own.as_ref() == Some(&target) || self.warned.as_ref() == Some(&target) || sure && self.taken(&target) {
            return Some(Answer::Save(target));
        }
        if self.taken(&target) {
            self.warned = Some(target);
            return None;
        }
        // the folder may have changed since it was read, or not be read to the end yet
        self.checking = Some(target.clone());
        self.send(move |tell| {
            let there = match std::fs::symlink_metadata(&target) {
                Ok(_) => Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            };
            tell(News::Free(target, there));
        });
        None
    }
    fn version(&mut self, up: bool) {
        if let Mode::Save { name, .. } = &mut self.mode
            && let Some(next) = name::version(name::stem(name, self.host.ext), up)
        {
            *name = next;
            self.name_by_hand = true;
            self.changed_name();
        }
    }
    fn make_folder(&mut self) {
        let Some(f) = &mut self.folder else { return };
        let name = f.text.trim().to_string();
        f.bad = name::trouble(&name).map(str::to_string);
        if !name.is_empty() && f.bad.is_none() {
            let path = self.dir.join(name);
            self.send(move |tell| {
                let made = std::fs::create_dir(&path);
                tell(News::Made(path, made));
            });
        }
    }

    // ---------- how it is shown ----------

    /// As thumbnails when most of it is pictures, unless the user chose.
    fn as_grid(&self, settings: &Settings) -> bool {
        if let Some((_, grid)) = settings.views.iter().find(|v| v.0 == self.dir) {
            return *grid;
        }
        let files = &self.list[self.folders..];
        let seen = files.iter().take(500).filter(|e| matches!(e.kind, Kind::Image | Kind::Video | Kind::Vector)).count();
        seen > 0 && seen * 2 >= files.len().min(500)
    }
    fn set_grid(&self, settings: &mut Settings, grid: bool) {
        settings.views.retain(|v| v.0 != self.dir);
        settings.views.insert(0, (self.dir.clone(), grid));
        settings.views.truncate(VIEWS);
    }

    /// For the app's check of itself: everything that is on its way has arrived.
    pub fn settled(&self) -> bool {
        self.done && self.checking.is_none() && self.drives.iter().all(|d| d.1.is_some()) && self.thumbs.idle() && self.news.1.is_empty()
    }
    /// For the app's check of itself.
    pub fn summary(&self) -> String {
        let drives: Vec<_> = self.drives.iter().filter_map(|d| d.1.as_ref()).map(|d| format!("{}{}", d.name, if d.free.is_some() { "" } else { " ?" })).collect();
        let name = if let Mode::Save { name, .. } = &self.mode { name.as_str() } else { "" };
        format!("{} with {} entries, name \"{name}\", drives {}", self.dir.display(), self.list.len(), drives.join(", "))
    }
}

impl Drop for Explorer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn toggle_pins(pins: &mut Vec<PathBuf>, dirs: &[PathBuf]) {
    if dirs.iter().all(|d| pins.contains(d)) { pins.retain(|p| !dirs.contains(p)) } else { add_pins(pins, dirs) }
}
fn add_pins(pins: &mut Vec<PathBuf>, dirs: &[PathBuf]) {
    for d in dirs {
        if !pins.contains(d) {
            pins.push(d.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn explorer(dir: &Path, mode: Mode) -> Explorer {
        let host = Host { name: "Test", ext: "refboard", own: "Board", picture: |_, _| Err(String::new()) };
        let mut e = Explorer::new(&Context::default(), host, Request { title: "", ok: "", mode, dir: dir.into() });
        wait(&mut e, |e| e.done);
        e
    }
    fn wait(e: &mut Explorer, until: impl Fn(&Explorer) -> bool) -> Option<Answer> {
        for _ in 0..500 {
            let answer = e.receive();
            if answer.is_some() || until(e) {
                return answer;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("it never came");
    }
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("reference-explorer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Nike")).unwrap();
        d
    }
    fn saving(own: Option<PathBuf>) -> Mode {
        Mode::Save { name: String::new(), own, suggest: |d| format!("{} references", d.file_name().unwrap().to_string_lossy()) }
    }
    fn write(e: &mut Explorer, text: &str) {
        let Mode::Save { name, .. } = &mut e.mode else { panic!() };
        *name = text.into();
        e.name_by_hand = true;
        e.changed_name();
    }

    #[test]
    fn a_file_is_only_replaced_when_the_user_has_seen_that_it_is_there() {
        let d = folder("save");
        std::fs::write(d.join("Old.refboard"), "x").unwrap();
        let mut e = explorer(&d, saving(None));
        write(&mut e, "New");
        assert!(e.save(false).is_none());
        assert!(matches!(wait(&mut e, |_| false), Some(Answer::Save(p)) if p == d.join("New.refboard")));
        write(&mut e, "old");
        // Windows does not tell the two apart, so the list warns everywhere
        assert!(e.save(false).is_none());
        assert!(matches!(e.save(false), Some(Answer::Save(_))));
        // one that came after the folder was read
        std::fs::write(d.join("Late.refboard"), "x").unwrap();
        write(&mut e, "Late.refboard");
        assert!(e.save(false).is_none());
        assert!(wait(&mut e, |e| e.warned.is_some()).is_none());
        // its own file asks nothing
        let mut e = explorer(&d, saving(Some(d.join("Old.refboard"))));
        write(&mut e, "Old");
        assert!(matches!(e.save(false), Some(Answer::Save(_))));
        write(&mut e, "a/b");
        assert!(e.save(true).is_none() && e.checking.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_name_follows_the_folder_until_it_is_written() {
        let d = folder("name");
        let mut e = explorer(&d, saving(None));
        let name = |e: &Explorer| if let Mode::Save { name, .. } = &e.mode { name.clone() } else { String::new() };
        e.go(d.join("Nike"));
        assert_eq!(name(&e), "Nike references");
        e.version(true);
        assert_eq!(name(&e), "Nike references v02");
        e.up();
        assert_eq!(name(&e), "Nike references v02");
        wait(&mut e, |e| e.done);
        assert_eq!(e.picked, [d.join("Nike")].into(), "the folder it came from is picked");

        for n in ["Nike references.refboard", "Nike references v02.refboard"] {
            std::fs::write(d.join("Nike").join(n), "x").unwrap();
        }
        let mut e = explorer(&d.join("Nike"), saving(None));
        wait(&mut e, |e| e.done);
        assert_eq!(name(&e), "Nike references v03", "never one that is there");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_new_folder_is_opened_and_a_typed_path_too() {
        let d = folder("typed");
        let mut e = explorer(&d, Mode::Open { any: true, many: true });
        e.folder = Some(Writing::new("Puma"));
        e.make_folder();
        wait(&mut e, |e| e.dir.ends_with("Puma") && e.done);
        e.path = Some(Writing::new(""));
        e.start(Ask { dir: typed(&format!("\"{}\"", d.join("Nike").display()), &e.dir), typed: true, ..Default::default() });
        wait(&mut e, |e| e.dir.ends_with("Nike") && e.done && e.path.is_none());
        e.path = Some(Writing::new(""));
        e.start(Ask { dir: typed("nowhere", &e.dir), typed: true, ..Default::default() });
        wait(&mut e, |e| e.path.as_ref().unwrap().bad.is_some());
        assert!(e.dir.ends_with("Nike"));
        e.step(true);
        assert!(e.dir.ends_with("Puma"));
        e.step(false);
        assert!(e.dir.ends_with("Nike"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pins_go_on_and_off() {
        let (a, b) = (PathBuf::from("a"), PathBuf::from("b"));
        let mut pins = vec![a.clone()];
        toggle_pins(&mut pins, &[a.clone(), b.clone()]);
        assert_eq!(pins, [a.clone(), b.clone()]);
        toggle_pins(&mut pins, &[a, b]);
        assert!(pins.is_empty());
    }
}
