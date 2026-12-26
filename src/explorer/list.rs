//! What lies in a folder. Read on a thread of its own, because a drive can be slow or gone.
//! Nothing here opens a file: names, sizes and dates come from the folder itself.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// So many are shown at most when all subfolders are.
const MOST: usize = 50_000;
/// What is found is shown after this long, and then twice as long each time.
const FIRST_LOOK: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Vector,
    /// The app's own kind of file.
    Own,
    Other,
}

#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    pub time: Option<SystemTime>,
    /// It lies on the web only: reading it would download it.
    pub away: bool,
    /// The name so that plain comparison sorts it as people do.
    key: String,
}
impl Entry {
    pub fn folder(&self) -> bool {
        self.kind == Kind::Folder
    }
}

const IMAGE: &[&str] = &[
    "png", "apng", "jpg", "jpeg", "jfif", "webp", "gif", "bmp", "tif", "tiff", "tga", "ico", "hdr", "exr", "qoi", "pbm", "pgm", "ppm", "pnm", "dds", "avif", "heic", "heif", "jxl",
    "psd", "jp2", "dpx",
];
const VECTOR: &[&str] = &["svg", "svgz", "pdf", "ai", "eps"];

fn kind_of(name: &str, own: &str) -> Kind {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        e if e == own => Kind::Own,
        e if IMAGE.contains(&e) => Kind::Image,
        e if VECTOR.contains(&e) => Kind::Vector,
        e if crate::media::VIDEO.contains(&e) => Kind::Video,
        _ => Kind::Other,
    }
}

/// "Shot 9" before "shot 10": each number is led by how long it is.
fn sort_key(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut out = String::with_capacity(lower.len() + 4);
    let mut rest = lower.as_str();
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() {
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            let number = rest[..end].trim_start_matches('0');
            out.extend(std::iter::repeat_n('9', number.len() / 9));
            out.push((b'0' + (number.len() % 9) as u8) as char);
            out.push_str(number);
            rest = &rest[end..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Name,
    Date,
    Size,
    Type,
}

/// Folders first, whatever it is sorted by.
pub fn sort(list: &mut [Arc<Entry>], by: Sort, down: bool) {
    list.sort_by(|a, b| {
        let name = || a.key.cmp(&b.key).then_with(|| a.path.cmp(&b.path));
        let order = match by {
            Sort::Name => name(),
            Sort::Date => a.time.cmp(&b.time),
            Sort::Size => a.size.cmp(&b.size),
            Sort::Type => (a.kind as u8, a.path.extension()).cmp(&(b.kind as u8, b.path.extension())),
        };
        (!a.folder()).cmp(&!b.folder()).then(if down { order.reverse() } else { order }).then_with(name)
    });
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Ask {
    pub dir: PathBuf,
    /// The user typed it: it is this place or none. It may also be a file.
    pub typed: bool,
    /// Everything in the subfolders too.
    pub deep: bool,
    pub find: String,
}

/// What was found so far. Each one replaces the one before.
pub struct Found {
    pub ticket: u64,
    /// Where it was found: a folder that is gone gives the nearest one above it.
    pub dir: PathBuf,
    /// The file that was typed.
    pub pick: Option<PathBuf>,
    pub list: Vec<Arc<Entry>>,
    /// Every name in the folder in small letters, also what is not shown.
    pub names: HashSet<String>,
    pub done: bool,
    pub error: Option<String>,
}

/// Look for `ask`. `tell` gets what there is, more than once when it takes a while.
pub fn scan(ask: &Ask, ticket: u64, own: &str, stop: &AtomicBool, tell: impl Fn(Found)) {
    let mut found = Found { ticket, dir: ask.dir.clone(), pick: None, list: vec![], names: HashSet::new(), done: false, error: None };
    let mut first = std::fs::read_dir(&found.dir);
    if first.is_err() && ask.typed && found.dir.is_file() {
        found.pick = Some(found.dir.clone());
        found.dir.pop();
        first = std::fs::read_dir(&found.dir);
    }
    while !ask.typed && first.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) && found.dir.pop() {
        first = std::fs::read_dir(&found.dir);
    }
    let top = match first {
        Ok(d) => d,
        Err(e) => {
            let error = Some(match e.kind() {
                std::io::ErrorKind::PermissionDenied => "You do not have access to this folder".to_string(),
                _ => format!("{} can't be opened", ask.dir.display()),
            });
            tell(Found { dir: ask.dir.clone(), done: true, error, ..found });
            return;
        }
    };
    let words = ask.find.to_lowercase();
    let deep = ask.deep || !words.is_empty();
    let (mut began, mut wait) = (Instant::now(), FIRST_LOOK);
    let mut folders = vec![];
    let mut next = Some((top, true));
    'all: while let Some((dir, top)) = next {
        for e in dir.flatten() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if top {
                found.names.insert(name.to_lowercase());
            }
            let Some(entry) = look(&e, name, own) else { continue };
            // a link to a folder above would go round for ever
            if deep && entry.folder() && !entry.away && e.file_type().is_ok_and(|t| !t.is_symlink()) {
                folders.push(entry.path.clone());
            }
            if if words.is_empty() { !(deep && entry.folder()) } else { words.split_whitespace().all(|w| entry.name.to_lowercase().contains(w)) } {
                found.list.push(Arc::new(entry));
            }
            if began.elapsed() > wait {
                tell(Found { dir: found.dir.clone(), pick: found.pick.clone(), list: found.list.clone(), names: found.names.clone(), error: None, ..found });
                wait *= 2;
                began = Instant::now();
            }
            if found.list.len() >= MOST && deep {
                break 'all;
            }
        }
        next = loop {
            match folders.pop() {
                Some(f) => {
                    if let Ok(d) = std::fs::read_dir(f) {
                        break Some((d, false));
                    }
                }
                None => break None,
            }
        };
    }
    found.done = true;
    tell(found);
}

/// None = it is hidden.
#[cfg(windows)]
fn look(e: &std::fs::DirEntry, name: String, own: &str) -> Option<Entry> {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2 | 0x4;
    const FOLDER: u32 = 0x10;
    /// Offline, recall on open, recall on data access.
    const AWAY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
    // this comes with the listing and asks the disk for nothing
    let m = e.metadata().ok()?;
    let a = m.file_attributes();
    (a & HIDDEN == 0 && !name.starts_with('.')).then(|| entry(e.path(), name, own, a & FOLDER != 0, m.file_size(), m.modified().ok(), a & AWAY != 0))
}
#[cfg(not(windows))]
fn look(e: &std::fs::DirEntry, name: String, own: &str) -> Option<Entry> {
    if name.starts_with('.') {
        return None;
    }
    let path = e.path();
    let m = std::fs::metadata(&path).ok()?;
    Some(entry(path, name, own, m.is_dir(), m.len(), m.modified().ok(), false))
}
fn entry(path: PathBuf, name: String, own: &str, folder: bool, size: u64, time: Option<SystemTime>, away: bool) -> Entry {
    let kind = if folder { Kind::Folder } else { kind_of(&name, own) };
    Entry { key: sort_key(&name), kind, size: if folder { 0 } else { size }, time, away, name, path }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str, files: &[&str]) -> Self {
            let d = std::env::temp_dir().join(format!("reference-list-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            for f in files {
                let p = d.join(f);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, f).unwrap();
            }
            Self(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn all(ask: Ask) -> Found {
        let last = std::cell::RefCell::new(None);
        scan(&ask, 1, "refboard", &AtomicBool::new(false), |f| _ = last.replace(Some(f)));
        let mut f = last.into_inner().unwrap();
        assert!(f.done);
        sort(&mut f.list, Sort::Name, false);
        f
    }
    fn names(f: &Found) -> Vec<&str> {
        f.list.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn numbers_sort_as_people_count() {
        let mut list = ["Shot 10", "shot 9", "Shot 100", "shot 007b", "Shot 12345678901", "Shot 999999999", "Shot 99999999", "Alpha"];
        list.sort_by_key(|n| sort_key(n));
        assert_eq!(list, ["Alpha", "shot 007b", "shot 9", "Shot 10", "Shot 100", "Shot 99999999", "Shot 999999999", "Shot 12345678901"]);
    }

    #[test]
    fn folders_come_first_and_all_names_are_known() {
        let d = Dir::new("plain", &["b.png", "a.refboard", "Zoo/x.svg", ".hidden"]);
        let mut f = all(Ask { dir: d.0.clone(), ..Default::default() });
        assert_eq!(names(&f), ["Zoo", "a.refboard", "b.png"]);
        assert_eq!(f.list.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::Folder, Kind::Own, Kind::Image]);
        assert!(f.names.contains(".hidden") && f.names.contains("a.refboard"));
        sort(&mut f.list, Sort::Name, true);
        assert_eq!(names(&f), ["Zoo", "b.png", "a.refboard"]);
    }

    #[test]
    fn search_and_subfolders() {
        let d = Dir::new("deep", &["one.png", "Refs/two.png", "Refs/Light/three.mp4"]);
        let ask = Ask { dir: d.0.clone(), deep: true, ..Default::default() };
        assert_eq!(names(&all(ask.clone())), ["one.png", "three.mp4", "two.png"]);
        assert_eq!(names(&all(Ask { deep: false, find: "LIGHT".into(), ..ask.clone() })), ["Light"]);
        assert_eq!(names(&all(Ask { deep: false, find: "t p".into(), ..ask })), ["three.mp4", "two.png"]);
    }

    #[test]
    fn a_folder_that_is_gone_gives_the_one_above_but_not_when_typed() {
        let d = Dir::new("gone", &["here.png"]);
        let ask = Ask { dir: d.0.join("no/such"), ..Default::default() };
        assert_eq!(all(ask.clone()).dir, d.0);
        assert!(all(Ask { typed: true, ..ask }).error.is_some());
        let f = all(Ask { dir: d.0.join("here.png"), typed: true, ..Default::default() });
        assert_eq!((f.dir, f.pick), (d.0.clone(), Some(d.0.join("here.png"))));
    }
}
