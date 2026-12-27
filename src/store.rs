//! The board file. One SQLite file per board, with the original media inside.
//!
//! The app always works in its own local copy and swaps the finished file into the project folder in
//! one step, because an open database in a synced folder (Dropbox, OneDrive) can be destroyed.
//! Everything that writes runs on one thread, so a save never holds up the canvas.

use crate::board::{Folder, Item, Media};
use crate::ink::{Ink, InkId};
use crate::paths;
use crossbeam_channel::{Receiver, Sender, unbounded};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

pub const EXTENSION: &str = "refboard";
/// Videos above this stay outside the board file and are linked.
pub const EMBED_LIMIT: u64 = 100 * 1024 * 1024;
const BACKUPS: usize = 5;
const BACKUP_EVERY: Duration = Duration::from_secs(24 * 3600);

pub type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Everything about a board except the media bytes.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BoardState {
    pub items: Vec<Item>,
    #[serde(default)]
    pub folders: Vec<Folder>,
    #[serde(default)]
    pub camera: Option<[f32; 3]>,
    #[serde(default)]
    pub inks: Vec<(InkId, Ink)>,
}

pub enum StoreEvent {
    /// `path` differs from `asked` when the file there had been changed by someone else.
    Saved {
        path: PathBuf,
        asked: PathBuf,
        revision: u64,
    },
    SaveFailed {
        error: String,
    },
    /// Something else went wrong with the working copy.
    Failed(String),
}

enum Job {
    Put(Media),
    /// Only what is known about it changed.
    Meta(Media),
    State {
        json: String,
    },
    Save {
        path: PathBuf,
        json: String,
        used: HashSet<String>,
        revision: u64,
    },
    Close {
        keep: bool,
        done: Sender<()>,
    },
}

struct Shared {
    work: PathBuf,
    /// Set while the project file is still being copied: read from there meanwhile.
    source: RwLock<Option<PathBuf>>,
    media: RwLock<HashMap<String, Arc<Media>>>,
    /// Bytes that are not in the file yet.
    pending: Mutex<HashMap<String, Arc<Vec<u8>>>>,
    /// The folder the board lies in.
    home: RwLock<Option<PathBuf>>,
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

/// Media that lie outside the board, or came from a file: where that file is now. The job folder may have
/// moved or have another drive letter, so the same path is also tried around the board.
fn find_file(path: &str, home: Option<&Path>, fits: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let path = Path::new(path);
    if fits(path) {
        return Some(path.into());
    }
    let parts: Vec<_> = path.components().filter(|c| matches!(c, std::path::Component::Normal(_))).collect();
    home?.ancestors().take(4).find_map(|dir| (0..parts.len()).rev().take(6).map(|n| dir.join(parts[n..].iter().collect::<PathBuf>())).find(|p| fits(p)))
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

/// The files behind the first pictures on a board that is not open, without disturbing it.
pub fn peek(board: &Path, most: usize, wanted: impl Fn(&Media) -> bool) -> Result<Vec<Vec<u8>>> {
    const LARGEST: u64 = 60 << 20;
    let db = open_read(board, true)?;
    let (state, media) = load(&db)?;
    let mut seen = HashSet::new();
    let hashes = state.items.iter().filter_map(|i| i.media()).filter(|h| media.get(*h).is_some_and(|m| m.linked.is_none() && m.bytes < LARGEST && wanted(m)));
    Ok(hashes.filter(|h| seen.insert(*h)).take(most).filter_map(|h| db.query_row("SELECT data FROM media WHERE hash=?1", [h], |r| r.get::<_, Vec<u8>>(0)).ok()).collect())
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
        let shared = Arc::new(Shared { work, source: RwLock::new(copy_from), media: RwLock::new(media), pending: Mutex::default(), home: RwLock::default() });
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
                Writer { shared: me, out, wake: Box::new(wake), known: None }.run(&inbox, project);
            })
            .expect("a thread can be started");
        Self { shared, jobs, events }
    }

    pub fn work(&self) -> PathBuf {
        self.shared.work.clone()
    }
    pub fn set_home(&self, board: Option<&Path>) {
        *self.shared.home.write().unwrap() = board.and_then(Path::parent).map(Path::to_path_buf);
    }
    fn home(&self) -> Option<PathBuf> {
        self.shared.home.read().unwrap().clone()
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
        if let Some(m) = self.media(hash).filter(|m| m.linked.is_some()) {
            return fs::read(self.linked(&m)?).map(Arc::new).map_err(err);
        }
        let read = |db: Connection| db.query_row("SELECT data FROM media WHERE hash=?1", [hash], |r| r.get::<_, Option<Vec<u8>>>(0)).map_err(err);
        let source = self.shared.source.read().unwrap(); // held, so the copy is not swapped in under us
        let data = match &*source {
            Some(p) => read(open_read(p, true)?)?,
            None => read(open_read(&self.shared.work, false)?)?,
        };
        data.map(Arc::new).ok_or_else(|| "The media is missing from the board file".into())
    }

    /// A file that lies outside the board because it is large.
    fn linked(&self, media: &Media) -> Result<PathBuf> {
        let path = media.linked.as_deref().unwrap_or_default();
        find_file(path, self.home().as_deref(), |p| fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == media.bytes)).ok_or_else(|| format!("{path} was moved"))
    }
    pub fn missing(&self, media: &Media) -> bool {
        media.linked.is_some() && self.linked(media).is_err()
    }
    /// The user showed where a moved file is now.
    pub fn relink(&self, hash: &str, path: &Path) -> Result<()> {
        let mut m = (*self.media(hash).ok_or("Unknown media")?).clone();
        if fs::metadata(path).map_err(err)?.len() != m.bytes {
            return Err(format!("{} is not the same file", path.file_name().unwrap_or_default().to_string_lossy()));
        }
        m.linked = Some(path.to_string_lossy().into_owned());
        self.shared.media.write().unwrap().insert(hash.into(), Arc::new(m.clone()));
        self.jobs.send(Job::Meta(m)).map_err(err)
    }
    /// The file it was added from, if that is still there and still the same.
    fn source(&self, media: &Media) -> Option<PathBuf> {
        let path = media.source.as_deref()?;
        find_file(path, self.home().as_deref(), |p| {
            fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == media.bytes) && fs::read(p).is_ok_and(|b| crate::media::hash(&b, &media.ext) == media.hash)
        })
    }

    /// The original as a file for programs that remember where it was (After Effects, Illustrator links):
    /// where it came from, or else in the project beside the board.
    pub fn give(&self, hash: &str) -> Result<PathBuf> {
        let media = self.media(hash).ok_or("Unknown media")?;
        if media.linked.is_some() {
            return self.linked(&media);
        }
        if let Some(p) = self.source(&media) {
            return Ok(p);
        }
        write_once(&self.give_folder(), &full_name(&media), &*self.bytes(hash)?)
    }
    /// Files that other programs may link to go here, and are never cleaned away.
    pub fn give_folder(&self) -> PathBuf {
        match self.home() {
            Some(d) if d.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("ref")) => d,
            Some(d) => d.join("Refs"),
            None => paths::sub("given"),
        }
    }

    /// The original as a real file, for playing and reading. It may be cleaned away later.
    pub fn file(&self, hash: &str) -> Result<PathBuf> {
        let media = self.media(hash).ok_or("Unknown media")?;
        if media.linked.is_some() {
            return self.linked(&media);
        }
        let dir = paths::sub("files").join(&hash[..16.min(hash.len())]);
        let path = dir.join(full_name(&media));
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

fn full_name(media: &Media) -> String {
    let name = paths::safe_name(&media.name);
    if media.ext.is_empty() || name.to_lowercase().ends_with(&format!(".{}", media.ext)) { name } else { format!("{name}.{}", media.ext) }
}

/// Write a file that others may already use: one with the same name is left alone, and taken if it is the same.
pub fn write_once(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    fs::create_dir_all(dir).map_err(err)?;
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(a, b)| (a, format!(".{b}")));
    for n in 1.. {
        let path = dir.join(if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        match fs::metadata(&path) {
            Ok(m) if m.len() == bytes.len() as u64 && fs::read(&path).is_ok_and(|b| b == bytes) => return Ok(path),
            Ok(_) => {}
            Err(_) => {
                let part = dir.join(format!(".{}-{:?}.part", std::process::id(), std::thread::current().id()));
                fs::write(&part, bytes).and_then(|()| fs::rename(&part, &path)).inspect_err(|_| _ = fs::remove_file(&part)).map_err(err)?;
                return Ok(path);
            }
        }
    }
    unreachable!("a free name is found")
}

struct Writer {
    shared: Arc<Shared>,
    out: Sender<StoreEvent>,
    wake: Box<dyn Fn() + Send>,
    /// The project file as we last wrote or read it.
    known: Option<(PathBuf, SystemTime, u64)>,
}

fn mark_of((_, time, size): &(PathBuf, SystemTime, u64)) -> String {
    format!("{}-{size}", time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos()))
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
                self.tell(StoreEvent::Failed(format!("The board could not be copied to this computer: {e}")));
                return;
            }
        };
        while let Ok(job) = inbox.recv() {
            let result = match job {
                Job::Put(media) => self.put(&db, &media),
                Job::Meta(media) => serde_json::to_string(&media)
                    .map_err(err)
                    .and_then(|meta| db.execute("UPDATE media SET meta=?2 WHERE hash=?1", params![media.hash, meta]).map(|_| ()).map_err(err)),
                Job::State { json } => set(&db, "state", &json).and_then(|()| set(&db, "dirty", "1")),
                Job::Save { path, json, used, revision } => {
                    let asked = path.clone();
                    match set(&db, "state", &json).and_then(|()| set(&db, "dirty", "1")).and_then(|()| self.save(&db, &path, &used)) {
                        Ok(path) => {
                            let _ = set(&db, "dirty", "0");
                            self.note_known(&db, &path);
                            self.tell(StoreEvent::Saved { path, asked, revision });
                        }
                        Err(error) => self.tell(StoreEvent::SaveFailed { error }),
                    }
                    Ok(())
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
                self.tell(StoreEvent::Failed(e));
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
            if self.known.is_some() {
                self.note_known(&db, p);
            } else {
                // picked up again: the project file may have been changed since, by someone else or by us
                let mark = get(&db, "mark").unwrap_or_default();
                let known = stamp(p).filter(|s| mark_of(s) == mark);
                self.known = Some(known.unwrap_or((p.into(), SystemTime::UNIX_EPOCH, 0)));
            }
        }
        *self.shared.source.write().unwrap() = None;
        Ok(db)
    }

    /// Which project file this is a copy of, for when the app goes down.
    fn note_known(&self, db: &Connection, path: &Path) {
        let _ = set(db, "project", &path.to_string_lossy());
        if let Some(k) = &self.known {
            let _ = set(db, "mark", &mark_of(k));
        }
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
        // what could not be stored when it came is tried again: a board without its pictures is not saved
        let waiting: Vec<String> = self.shared.pending.lock().unwrap().keys().filter(|h| used.contains(*h)).cloned().collect();
        for hash in waiting {
            if let Some(m) = self.shared.media.read().unwrap().get(&hash).cloned() {
                self.put(db, &m)?;
            }
        }
        let part = path.with_extension(format!("{EXTENSION}-part"));
        let _ = fs::remove_file(&part);
        let done = self.write_new(db, &path, &part, used);
        if done.is_err() {
            let _ = fs::remove_file(&part);
        }
        done?;
        self.known = stamp(&path);
        Ok(path)
    }

    fn write_new(&self, db: &Connection, path: &Path, part: &Path, used: &HashSet<String>) -> Result<()> {
        {
            // journal off is safe: a half-written part file is never used
            let new = Connection::open(part).map_err(err)?;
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
        fs::OpenOptions::new().write(true).open(part).and_then(|f| f.sync_all()).map_err(err)?;
        // emptied, by a cut to another board perhaps: what was in it is kept in any case
        back_up(path, used.is_empty());
        // a sync client can hold the file for a moment
        let mut tries = 0;
        while let Err(e) = fs::rename(part, path) {
            tries += 1;
            if tries > 20 {
                return Err(format!("{} is in use by another program ({e})", path.display()));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        Ok(())
    }
}

/// Keep the last few days, in the app's own folder. They are whole boards, so not more often.
fn back_up(path: &Path, always: bool) {
    if !path.exists() {
        return;
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let id = &blake3::hash(path.to_string_lossy().as_bytes()).to_hex()[..8];
    let dir = paths::sub("backups").join(format!("{name}-{id}"));
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let list = || fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path());
    let last = list().filter_map(|p| p.file_stem()?.to_str()?.parse::<u64>().ok()).max().unwrap_or(0);
    if !always && time.saturating_sub(last) < BACKUP_EVERY.as_secs() {
        return;
    }
    if fs::create_dir_all(&dir).is_err() || fs::copy(path, dir.join(format!("{time}.{EXTENSION}"))).is_err() {
        log::warn!("no backup of {}", path.display());
    }
    let mut old: Vec<PathBuf> = list().collect();
    old.sort();
    for p in old.iter().rev().skip(BACKUPS) {
        let _ = fs::remove_file(p);
    }
}

/// The working copy itself when it lies where this app keeps them, else a copy that does.
pub fn adopt(work: &Path) -> Result<PathBuf> {
    if work.parent() == Some(&paths::sub("work")) {
        return Ok(work.into());
    }
    let own = fresh_work();
    fs::copy(work, &own).map_err(err)?;
    Ok(own)
}

pub fn remove_work(work: &Path) {
    for ending in ["", "-wal", "-shm"] {
        let mut p = work.as_os_str().to_owned();
        p.push(ending);
        let _ = fs::remove_file(p);
    }
    let _ = fs::remove_file(lock_path(work));
}

/// Files that can be made again must not fill the disk: the oldest go. Runs on the side when the app starts.
pub fn tidy() {
    std::thread::spawn(|| {
        for (folder, limit) in [("cache", 2u64 << 30), ("files", 2 << 30)] {
            trim(&paths::sub(folder), limit);
        }
    });
}
fn trim(dir: &Path, limit: u64) {
    // a folder with one file in it counts as that file
    let inside = |p: PathBuf| if p.is_dir() { fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).collect() } else { vec![p] };
    let mut all: Vec<(SystemTime, u64, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|e| inside(e.path()))
        .filter_map(|p| fs::metadata(&p).ok().filter(|m| m.is_file()).map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), p)))
        .collect();
    let mut total: u64 = all.iter().map(|f| f.1).sum();
    all.sort();
    for (_, size, p) in all {
        if total <= limit {
            break;
        }
        // one that is playing in another window can't be removed, and that is fine
        if fs::remove_file(&p).is_ok() {
            total -= size;
            if let Some(d) = p.parent().filter(|d| *d != dir) {
                let _ = fs::remove_dir(d);
            }
        }
    }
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
            source: None,
            url: None,
            duration: 0.0,
            fps: 0.0,
        }
    }
    fn wait(store: &Store) -> std::result::Result<PathBuf, String> {
        match store.events.recv_timeout(Duration::from_secs(20)).unwrap() {
            StoreEvent::Saved { path, .. } => Ok(path),
            StoreEvent::SaveFailed { error } | StoreEvent::Failed(error) => Err(error),
        }
    }

    #[test]
    fn the_oldest_files_make_room() {
        let dir = std::env::temp_dir().join(format!("reference-trim-{}", std::process::id()));
        for n in 0..3 {
            fs::create_dir_all(dir.join(n.to_string())).unwrap();
            fs::write(dir.join(n.to_string()).join("f"), [0; 10]).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        trim(&dir, 20);
        assert!(!dir.join("0").exists() && dir.join("1/f").exists() && dir.join("2/f").exists());
        fs::remove_dir_all(dir).unwrap();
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
        let mut item = item;
        item.group = 9;
        let folder = Folder { id: 9, name: "Logos".into(), w: 250.0, h: 220.0, ..Default::default() };
        let state = BoardState { items: vec![item], folders: vec![folder], camera: None, inks: vec![] };
        store.save(file.clone(), &state, 1);
        assert_eq!(wait(&store).unwrap(), file);

        let (again, read) = Store::open(&file, || {}).unwrap();
        assert_eq!((&read.items, &read.folders), (&state.items, &state.folders));
        // from before there were folders
        let old: BoardState = serde_json::from_str(r#"{"items":[]}"#).unwrap();
        assert!(old.folders.is_empty());
        assert_eq!(**again.bytes("aaaaaaaaaaaaaaaaaaaa").unwrap(), *b"one");
        assert!(again.media("bbbbbbbbbbbbbbbbbbbb").is_none(), "deleted media do not stay in the file");
        assert_eq!(fs::read(again.file("aaaaaaaaaaaaaaaaaaaa").unwrap()).unwrap(), b"one");

        // both windows save the same file: the second must not overwrite the first
        std::thread::sleep(Duration::from_millis(300));
        store.save(file.clone(), &BoardState::default(), 2);
        assert_eq!(wait(&store).unwrap(), file);
        again.save(file.clone(), &state, 1);
        assert_eq!(wait(&again).unwrap().file_name().unwrap(), "board (2).refboard");

        // changed here and then the app went down, while another window saved the project: both are kept
        let (down, _) = Store::open(&file, || {}).unwrap();
        down.remember(&state);
        down.close(true);
        std::thread::sleep(Duration::from_millis(20));
        store.save(file.clone(), &BoardState::default(), 3);
        assert_eq!(wait(&store).unwrap(), file);
        let left = left_behind();
        assert_eq!(left.len(), 1);
        let (back, _) = Store::resume(&left[0], || {}).unwrap();
        back.save(file.clone(), &state, 1);
        assert_eq!(wait(&back).unwrap().file_name().unwrap(), "board (3).refboard");
        back.close(false);

        // the file in the folder is given out by its own name, and never written over
        let m = media("cccccccccccccccccccc", b"three");
        store.put(m, Some(b"three".to_vec()));
        store.set_home(Some(&file));
        let refs = file.with_file_name("Refs");
        fs::create_dir_all(&refs).unwrap();
        fs::write(refs.join("a.png"), b"mine").unwrap();
        assert_eq!(store.give("cccccccccccccccccccc").unwrap(), refs.join("a (2).png"));
        assert_eq!(store.give("cccccccccccccccccccc").unwrap(), refs.join("a (2).png"));

        // a job folder that moved is still found around the board
        let found = find_file("/old drive/Nike/Refs/a.png", Some(file.parent().unwrap()), |p| p.exists());
        assert_eq!(found.unwrap(), refs.join("a.png"));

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
