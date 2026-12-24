//! The board file. One SQLite file per board, with the original media inside.
//!
//! The app always works in its own local copy and swaps the finished file into the project folder in
//! one step, because an open database in a synced folder (Dropbox, OneDrive) can be destroyed.
//! Everything that writes runs on one thread, so a save never holds up the canvas.

use crate::board::{Item, Media};
use crate::paths;
use crossbeam_channel::{Receiver, Sender, unbounded};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

pub const EXTENSION: &str = "refboard";
/// Videos above this stay outside the board file and are linked.
pub const EMBED_LIMIT: u64 = 100 * 1024 * 1024;
const BACKUPS: usize = 5;
const BACKUP_EVERY: Duration = Duration::from_secs(20 * 60);

pub type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Everything about a board except the media bytes.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BoardState {
    pub items: Vec<Item>,
    #[serde(default)]
    pub camera: Option<[f32; 3]>,
}

pub enum StoreEvent {
    Saved { path: PathBuf, took: Duration, revision: u64 },
    SaveFailed(String),
}

enum Job {
    Put(Media),
    State { json: String },
    Save { path: PathBuf, json: String, used: HashSet<String>, revision: u64 },
    Close { keep: bool, done: Sender<()> },
}

struct Shared {
    work: PathBuf,
    /// Set while the project file is still being copied: read from there meanwhile.
    source: RwLock<Option<PathBuf>>,
    media: RwLock<HashMap<String, Arc<Media>>>,
    /// Bytes that are not in the file yet.
    pending: Mutex<HashMap<String, Arc<Vec<u8>>>>,
}

#[derive(Clone)]
pub struct Store {
    shared: Arc<Shared>,
    jobs: Sender<Job>,
    pub events: Receiver<StoreEvent>,
}

pub struct Recovered {
    pub work: PathBuf,
    pub project: Option<PathBuf>,
    pub items: usize,
    pub modified: SystemTime,
}

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS media(hash TEXT PRIMARY KEY, meta TEXT NOT NULL, data BLOB);
CREATE TABLE IF NOT EXISTS board(key TEXT PRIMARY KEY, value TEXT NOT NULL);";

fn open_db(path: &Path) -> Result<Connection> {
    let db = Connection::open(path).map_err(err)?;
    db.busy_timeout(Duration::from_secs(10)).map_err(err)?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;").map_err(err)?;
    db.execute_batch(SCHEMA).map_err(err)?;
    Ok(db)
}

/// Read a file that nobody else may notice we have open.
fn open_read(path: &Path, immutable: bool) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = if immutable {
        let mut uri = String::from("file:");
        let text = path.to_string_lossy().replace('\\', "/");
        if text.as_bytes().get(1) == Some(&b':') {
            uri.push('/'); // file:/C:/...
        }
        if text.starts_with("//") {
            uri.push_str("//"); // network share
        }
        for b in text.bytes() {
            if b.is_ascii_alphanumeric() || b"/:._-".contains(&b) { uri.push(b as char) } else { uri.push_str(&format!("%{b:02X}")) }
        }
        uri.push_str("?immutable=1");
        Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI)
    } else {
        Connection::open_with_flags(path, flags)
    }
    .map_err(err)?;
    db.busy_timeout(Duration::from_secs(10)).map_err(err)?;
    Ok(db)
}

fn get(db: &Connection, key: &str) -> Option<String> {
    db.query_row("SELECT value FROM board WHERE key=?1", [key], |r| r.get(0)).optional().ok().flatten()
}
fn set(db: &Connection, key: &str, value: &str) -> Result<()> {
    db.execute("INSERT INTO board VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2", params![key, value]).map(|_| ()).map_err(err)
}

fn load(db: &Connection) -> Result<(BoardState, HashMap<String, Arc<Media>>)> {
    let state = match get(db, "state") {
        Some(json) => serde_json::from_str(&json).map_err(err)?,
        None => BoardState::default(),
    };
    let mut query = db.prepare("SELECT meta FROM media").map_err(err)?;
    let mut media = HashMap::new();
    for meta in query.query_map([], |r| r.get::<_, String>(0)).map_err(err)? {
        let m: Media = serde_json::from_str(&meta.map_err(err)?).map_err(err)?;
        media.insert(m.hash.clone(), Arc::new(m));
    }
    Ok((state, media))
}

fn fresh_work() -> PathBuf {
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    paths::sub("work").join(format!("{stamp:x}-{}.{EXTENSION}", std::process::id()))
}
fn lock_path(work: &Path) -> PathBuf {
    work.with_extension("lock")
}

impl Store {
    pub fn create(wake: impl Fn() + Send + 'static) -> Result<Self> {
        // the lock is taken before the file exists, so no other window can clean it away as empty
        Ok(Self::start(fresh_work(), None, None, HashMap::new(), wake))
    }

    pub fn open(project: &Path, wake: impl Fn() + Send + 'static) -> Result<(Self, BoardState)> {
        let db = open_read(project, true)?;
        let (state, media) = load(&db).map_err(|e| format!("This is not a board the app can read ({e})"))?;
        Ok((Self::start(fresh_work(), Some(project.into()), Some(project.into()), media, wake), state))
    }

    /// Continue in a working copy that was left behind.
    pub fn resume(found: &Recovered, wake: impl Fn() + Send + 'static) -> Result<(Self, BoardState)> {
        let (state, media) = load(&open_db(&found.work)?)?;
        Ok((Self::start(found.work.clone(), None, found.project.clone(), media, wake), state))
    }

    fn start(work: PathBuf, copy_from: Option<PathBuf>, project: Option<PathBuf>, media: HashMap<String, Arc<Media>>, wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, inbox) = unbounded();
        let (out, events) = unbounded();
        let shared = Arc::new(Shared { work, source: RwLock::new(copy_from), media: RwLock::new(media), pending: Mutex::default() });
        let me = shared.clone();
        // the lock is taken here, so no other window can mistake this board for one left behind
        let lock = fs::File::create(lock_path(&me.work)).ok();
        if let Some(l) = &lock {
            let _ = l.try_lock();
        }
        std::thread::Builder::new()
            .name("store".into())
            .spawn(move || {
                let _lock = lock;
                Writer { shared: me, out, wake: Box::new(wake), last_backup: None, known: None }.run(&inbox, project);
            })
            .expect("a thread can be started");
        Self { shared, jobs, events }
    }

    pub fn media(&self, hash: &str) -> Option<Arc<Media>> {
        self.shared.media.read().unwrap().get(hash).cloned()
    }
    pub fn all_media(&self) -> Vec<Arc<Media>> {
        self.shared.media.read().unwrap().values().cloned().collect()
    }
    pub fn put(&self, media: Media, bytes: Option<Vec<u8>>) {
        if self.media(&media.hash).is_some() {
            return;
        }
        if let Some(bytes) = bytes {
            self.shared.pending.lock().unwrap().insert(media.hash.clone(), Arc::new(bytes));
        }
        self.shared.media.write().unwrap().insert(media.hash.clone(), Arc::new(media.clone()));
        let _ = self.jobs.send(Job::Put(media));
    }

    /// The original file's bytes. Called from worker threads.
    pub fn bytes(&self, hash: &str) -> Result<Arc<Vec<u8>>> {
        if let Some(b) = self.shared.pending.lock().unwrap().get(hash) {
            return Ok(b.clone());
        }
        if let Some(path) = self.media(hash).and_then(|m| m.linked.clone()) {
            return fs::read(path).map(Arc::new).map_err(err);
        }
        let read = |db: Connection| db.query_row("SELECT data FROM media WHERE hash=?1", [hash], |r| r.get::<_, Option<Vec<u8>>>(0)).map_err(err);
        let source = self.shared.source.read().unwrap(); // held, so the copy is not swapped in under us
        let data = match &*source {
            Some(p) => read(open_read(p, true)?)?,
            None => read(open_read(&self.shared.work, false)?)?,
        };
        data.map(Arc::new).ok_or_else(|| "The media is missing from the board file".into())
    }

    /// The original as a real file, for dragging out, copying as a file and playing.
    pub fn file(&self, hash: &str) -> Result<PathBuf> {
        let media = self.media(hash).ok_or("Unknown media")?;
        if let Some(p) = &media.linked {
            let p = PathBuf::from(p);
            return if p.exists() { Ok(p) } else { Err(format!("{} was moved", p.display())) };
        }
        let mut name = paths::safe_name(&media.name);
        if !media.ext.is_empty() && !name.to_lowercase().ends_with(&format!(".{}", media.ext)) {
            name = format!("{name}.{}", media.ext);
        }
        let dir = paths::sub("files").join(&hash[..16.min(hash.len())]);
        let path = dir.join(name);
        if fs::metadata(&path).is_ok_and(|m| m.len() == media.bytes) {
            return Ok(path);
        }
        fs::create_dir_all(&dir).map_err(err)?;
        let part = dir.join(format!("{:?}.part", std::thread::current().id()));
        fs::write(&part, &*self.bytes(hash)?).map_err(err)?;
        fs::rename(&part, &path).map_err(err)?;
        Ok(path)
    }

    /// Remember the board in the working copy (cheap, happens after every change).
    pub fn remember(&self, state: &BoardState) {
        if let Ok(json) = serde_json::to_string(state) {
            let _ = self.jobs.send(Job::State { json });
        }
    }
    pub fn save(&self, path: PathBuf, state: &BoardState, revision: u64) {
        let used = state.items.iter().filter_map(|i| i.media().map(str::to_string)).collect();
        if let Ok(json) = serde_json::to_string(state) {
            let _ = self.jobs.send(Job::Save { path, json, used, revision });
        }
    }
    /// Finish all writing. `keep` leaves the working copy behind, to be offered next time.
    pub fn close(&self, keep: bool) {
        let (done, wait) = unbounded();
        if self.jobs.send(Job::Close { keep, done }).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(120));
        }
    }
}

struct Writer {
    shared: Arc<Shared>,
    out: Sender<StoreEvent>,
    wake: Box<dyn Fn() + Send>,
    last_backup: Option<Instant>,
    /// The project file as we last wrote or read it.
    known: Option<(PathBuf, SystemTime, u64)>,
}

fn stamp(path: &Path) -> Option<(PathBuf, SystemTime, u64)> {
    let m = fs::metadata(path).ok()?;
    Some((path.into(), m.modified().ok()?, m.len()))
}

impl Writer {
    fn run(mut self, inbox: &Receiver<Job>, project: Option<PathBuf>) {
        let db = match self.prepare(project.as_deref()) {
            Ok(db) => db,
            Err(e) => {
                self.tell(StoreEvent::SaveFailed(format!("The board could not be copied to this computer: {e}")));
                return;
            }
        };
        while let Ok(job) = inbox.recv() {
            let result = match job {
                Job::Put(media) => self.put(&db, &media),
                Job::State { json } => set(&db, "state", &json).and_then(|()| set(&db, "dirty", "1")),
                Job::Save { path, json, used, revision } => {
                    let start = Instant::now();
                    set(&db, "state", &json).and_then(|()| self.save(&db, &path, &used)).map(|path| {
                        let _ = set(&db, "dirty", "0");
                        let _ = set(&db, "project", &path.to_string_lossy());
                        self.tell(StoreEvent::Saved { path, took: start.elapsed(), revision });
                    })
                }
                Job::Close { keep, done } => {
                    drop(db);
                    let _ = fs::remove_file(lock_path(&self.shared.work));
                    if !keep {
                        remove_work(&self.shared.work);
                    }
                    let _ = done.send(());
                    return;
                }
            };
            if let Err(e) = result {
                self.tell(StoreEvent::SaveFailed(e));
            }
        }
    }

    fn tell(&self, e: StoreEvent) {
        let _ = self.out.send(e);
        (self.wake)();
    }

    fn prepare(&mut self, project: Option<&Path>) -> Result<Connection> {
        let source = self.shared.source.read().unwrap().clone();
        if let Some(source) = source {
            self.known = stamp(&source);
            fs::copy(&source, &self.shared.work).map_err(err)?;
        }
        let db = open_db(&self.shared.work)?;
        if let Some(p) = project {
            set(&db, "project", &p.to_string_lossy())?;
            if self.known.is_none() {
                self.known = stamp(p);
            }
        }
        *self.shared.source.write().unwrap() = None;
        Ok(db)
    }

    fn put(&self, db: &Connection, media: &Media) -> Result<()> {
        let bytes = self.shared.pending.lock().unwrap().get(&media.hash).cloned();
        let meta = serde_json::to_string(media).map_err(err)?;
        db.execute("INSERT OR REPLACE INTO media VALUES(?1,?2,?3)", params![media.hash, meta, bytes.as_ref().map(|b| b.as_slice())]).map_err(err)?;
        self.shared.pending.lock().unwrap().remove(&media.hash);
        Ok(())
    }

    /// Write a complete new file beside the old one, then swap. The old file is whole until the last moment.
    fn save(&mut self, db: &Connection, path: &Path, used: &HashSet<String>) -> Result<PathBuf> {
        let mut path = path.to_path_buf();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(err)?;
        }
        // someone else wrote this file since we read it: keep both
        if let (Some(known), Some(now)) = (&self.known, stamp(&path))
            && known.0 == path
            && *known != now
        {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            path = (2..).map(|n| path.with_file_name(format!("{stem} ({n}).{EXTENSION}"))).find(|p| !p.exists()).unwrap_or(path);
        }
        let part = path.with_extension(format!("{EXTENSION}-part"));
        let _ = fs::remove_file(&part);
        {
            // journal off is safe: a half-written part file is never used
            let new = Connection::open(&part).map_err(err)?;
            new.execute_batch("PRAGMA page_size=16384; PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;").map_err(err)?;
            new.execute_batch(SCHEMA).map_err(err)?;
        }
        db.execute("ATTACH ?1 AS new", [part.to_string_lossy()]).map_err(err)?;
        let copied = (|| {
            db.execute_batch("PRAGMA new.journal_mode=OFF; PRAGMA new.synchronous=OFF; BEGIN;")?;
            for hash in used {
                db.execute("INSERT INTO new.media SELECT * FROM main.media WHERE hash=?1", [hash])?;
            }
            db.execute_batch("INSERT INTO new.board SELECT * FROM main.board WHERE key='state'; COMMIT;")
        })();
        if copied.is_err() {
            let _ = db.execute_batch("ROLLBACK;");
        }
        db.execute_batch("DETACH new;").map_err(err)?;
        copied.map_err(err)?;
        fs::OpenOptions::new().write(true).open(&part).and_then(|f| f.sync_all()).map_err(err)?;
        self.back_up(&path);
        // a sync client can hold the file for a moment
        let mut tries = 0;
        while let Err(e) = fs::rename(&part, &path) {
            tries += 1;
            if tries > 20 {
                return Err(format!("{} is in use by another program ({e})", path.display()));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        self.known = stamp(&path);
        Ok(path)
    }

    /// Keep the last few versions, a while apart, in the app's own folder.
    fn back_up(&mut self, path: &Path) {
        if self.last_backup.is_some_and(|t| t.elapsed() < BACKUP_EVERY) || !path.exists() {
            return;
        }
        self.last_backup = Some(Instant::now());
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let id = &blake3::hash(path.to_string_lossy().as_bytes()).to_hex()[..8];
        let dir = paths::sub("backups").join(format!("{name}-{id}"));
        let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if fs::create_dir_all(&dir).is_err() || fs::copy(path, dir.join(format!("{time}.{EXTENSION}"))).is_err() {
            log::warn!("no backup of {}", path.display());
        }
        let mut old: Vec<PathBuf> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        old.sort();
        for p in old.iter().rev().skip(BACKUPS) {
            let _ = fs::remove_file(p);
        }
    }
}

pub fn remove_work(work: &Path) {
    for ending in ["", "-wal", "-shm"] {
        let mut p = work.as_os_str().to_owned();
        p.push(ending);
        let _ = fs::remove_file(p);
    }
    let _ = fs::remove_file(lock_path(work));
}

/// Boards that were never saved, or were open when the app went down.
pub fn left_behind() -> Vec<Recovered> {
    let mut found = Vec::new();
    for entry in fs::read_dir(paths::sub("work")).into_iter().flatten().flatten() {
        let work = entry.path();
        if work.extension().is_none_or(|e| e != EXTENSION) {
            continue;
        }
        // a lock that can be taken belongs to nobody
        if let Ok(f) = fs::File::open(lock_path(&work))
            && f.try_lock().is_err()
        {
            continue;
        }
        let Ok(db) = open_db(&work) else { continue };
        let items = load(&db).map_or(0, |(s, _)| s.items.len());
        let dirty = get(&db, "dirty").as_deref() == Some("1");
        let project = get(&db, "project").map(PathBuf::from);
        drop(db);
        if items == 0 || !dirty {
            // nothing in it that isn't saved elsewhere
            remove_work(&work);
            continue;
        }
        let modified = entry.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        found.push(Recovered { work, project, items, modified });
    }
    found.sort_by_key(|r| std::cmp::Reverse(r.modified));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Content, MediaKind, test_item};

    fn media(hash: &str, bytes: &[u8]) -> Media {
        Media {
            hash: hash.into(),
            name: "a.png".into(),
            ext: "png".into(),
            kind: MediaKind::Image,
            width: 1.0,
            height: 1.0,
            bytes: bytes.len() as u64,
            alpha: false,
            linked: None,
            url: None,
            duration: 0.0,
            fps: 0.0,
        }
    }
    fn wait(store: &Store) -> std::result::Result<PathBuf, String> {
        match store.events.recv_timeout(Duration::from_secs(20)).unwrap() {
            StoreEvent::Saved { path, .. } => Ok(path),
            StoreEvent::SaveFailed(e) => Err(e),
        }
    }

    #[test]
    fn save_open_and_conflict() {
        let dir = std::env::temp_dir().join(format!("reference-test-{}", std::process::id()));
        // SAFETY: the only test that touches the environment, and it does so before any thread reads it
        unsafe { std::env::set_var("REFERENCE_DATA", dir.join("data")) };
        let file = dir.join("Æ project #1%").join("board.refboard");
        let store = Store::create(|| {}).unwrap();
        store.put(media("aaaaaaaaaaaaaaaaaaaa", b"one"), Some(b"one".to_vec()));
        store.put(media("bbbbbbbbbbbbbbbbbbbb", b"gone"), Some(b"gone".to_vec()));
        let mut item = test_item(1, 0.0, 0.0);
        item.content = Content::Media("aaaaaaaaaaaaaaaaaaaa".into());
        let state = BoardState { items: vec![item], camera: None };
        store.save(file.clone(), &state, 1);
        assert_eq!(wait(&store).unwrap(), file);

        let (again, read) = Store::open(&file, || {}).unwrap();
        assert_eq!(read.items, state.items);
        assert_eq!(**again.bytes("aaaaaaaaaaaaaaaaaaaa").unwrap(), *b"one");
        assert!(again.media("bbbbbbbbbbbbbbbbbbbb").is_none(), "deleted media do not stay in the file");
        assert_eq!(fs::read(again.file("aaaaaaaaaaaaaaaaaaaa").unwrap()).unwrap(), b"one");

        // both windows save the same file: the second must not overwrite the first
        std::thread::sleep(Duration::from_millis(300));
        store.save(file.clone(), &BoardState::default(), 2);
        assert_eq!(wait(&store).unwrap(), file);
        again.save(file.clone(), &state, 1);
        assert_eq!(wait(&again).unwrap().file_name().unwrap(), "board (2).refboard");

        // an unsaved board is offered next time, a saved one is not
        again.close(false);
        store.remember(&state);
        store.close(true);
        let left = left_behind();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].items, 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
