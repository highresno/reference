//! From "something was dropped or pasted" to media on the board. Runs on its own thread.

use crate::board::{Folder, FolderId, Item, Media, MediaKind};
use crate::ink::{Ink, InkId};
use crate::media;
use crate::platform::Incoming;
use crate::share::Bundle;
use crate::store::{EMBED_LIMIT, EXTENSION, Store};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;
const MAX_FILES: usize = 5000;

pub struct Imported {
    pub media: Vec<Arc<Media>>,
    pub note: Option<String>,
    /// A board file was dropped: open it.
    pub board: Option<PathBuf>,
    /// Folders the files came from, for where to save.
    pub folders: Vec<PathBuf>,
    pub errors: Vec<String>,
    /// Worth knowing, but it came in.
    pub notices: Vec<String>,
    /// Items copied from another board, with their places.
    pub items: Vec<Item>,
    pub groups: Vec<Folder>,
    pub inks: Vec<(InkId, Ink)>,
    /// The canvas it goes to, and whether it was dropped on the folder that has it.
    pub into: (FolderId, bool),
    /// Where on the board, and which job this was.
    pub at: egui::Pos2,
}

struct Source {
    bytes: Option<Vec<u8>>,
    name: String,
    path: Option<PathBuf>,
    url: Option<String>,
    /// Still on the web, with the page it stands on.
    fetch: Option<(String, Option<String>)>,
}

impl Source {
    fn file(path: PathBuf) -> Self {
        Self { bytes: None, name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), path: Some(path), url: None, fetch: None }
    }
    fn bytes(name: &str, bytes: Vec<u8>) -> Self {
        Self { bytes: Some(bytes), name: name.into(), path: None, url: None, fetch: None }
    }
}

pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    /// What it found has been sent.
    pub finished: AtomicBool,
}

/// Says that it is over, whatever happened.
struct Over(Arc<Progress>);
impl Drop for Over {
    fn drop(&mut self) {
        self.0.finished.store(true, Ordering::Release);
    }
}

fn found(at: egui::Pos2) -> Imported {
    Imported { media: vec![], note: None, board: None, folders: vec![], errors: vec![], notices: vec![], items: vec![], groups: vec![], inks: vec![], into: (0, false), at }
}

pub fn start(store: &Store, incoming: Incoming, at: egui::Pos2, finished: impl FnOnce(Imported) + Send + 'static) -> Arc<Progress> {
    let store = store.clone();
    run(finished, move |p| import(&store, incoming, at, p))
}

fn run(finished: impl FnOnce(Imported) + Send + 'static, work: impl FnOnce(&Progress) -> Imported + Send + 'static) -> Arc<Progress> {
    let progress = Arc::new(Progress { done: 0.into(), total: 0.into(), finished: false.into() });
    let over = Over(progress.clone());
    let job = move || {
        let over = over;
        finished(work(&over.0));
    };
    let _ = std::thread::Builder::new().name("import".into()).spawn(job);
    progress
}

/// Items from another board: first their media, then they.
pub fn bring(store: &Store, bundle: Bundle, at: egui::Pos2, finished: impl FnOnce(Imported) + Send + 'static) -> Arc<Progress> {
    let store = store.clone();
    run(finished, move |progress| {
        let mut out = found(at);
        progress.total.store(bundle.media.len(), Ordering::Relaxed);
        for (m, file) in bundle.media {
            if store.media(&m.hash).is_none() {
                if m.linked.is_some() {
                    store.put(m, None);
                } else {
                    match std::fs::read(&file) {
                        Ok(b) => store.put(m, Some(b)),
                        Err(e) => out.errors.push(format!("{}: {e}", m.name)),
                    }
                }
            }
            progress.done.fetch_add(1, Ordering::Relaxed);
        }
        out.items = bundle.items;
        out.inks = bundle.inks;
        out.groups = bundle.folders;
        out.items.retain(|i| i.media().is_none_or(|h| store.media(h).is_some()));
        out
    })
}

fn import(store: &Store, mut incoming: Incoming, at: egui::Pos2, progress: &Progress) -> Imported {
    let mut out = found(at);
    if let [one] = incoming.files.as_slice()
        && one.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
    {
        out.board = Some(one.clone());
        return out;
    }
    // Firefox lends out a file that is gone in a moment: it is a picture from the web, not one from a folder
    if let [one] = incoming.files.as_slice()
        && (incoming.html.is_some() || incoming.url.is_some())
        && one.starts_with(std::env::temp_dir())
        && let Ok(b) = std::fs::read(one)
    {
        incoming.virtual_files = vec![(one.file_name().unwrap_or_default().to_string_lossy().into_owned(), b)];
        incoming.files.clear();
    }
    let mut sources = Vec::new();
    for f in std::mem::take(&mut incoming.files) {
        let folder = if f.is_dir() { Some(f.clone()) } else { f.parent().map(Path::to_path_buf) };
        if let Some(d) = folder
            && !out.folders.contains(&d)
        {
            out.folders.push(d);
        }
        if f.is_dir() { walk(&f, 0, &mut sources) } else { sources.push(Source::file(f)) }
    }
    if sources.is_empty() {
        match from_program(&incoming) {
            Ok(s) => sources = s,
            Err(e) => out.errors.push(e),
        }
        // a link that gave nothing is still worth keeping
        if sources.is_empty() {
            out.note = incoming.text.filter(|t| !t.trim().is_empty()).map(|t| t.trim().replace("\r\n", "\n")).or(incoming.url.filter(|u| is_url(u)));
            if out.note.is_some() {
                out.errors.clear();
            }
        }
    }
    progress.total.store(sources.len(), Ordering::Relaxed);

    // several at once, delivered in the order they came
    let results: Mutex<Vec<(usize, Result<Arc<Media>, String>)>> = Mutex::default();
    let next = AtomicUsize::new(0);
    let sources: Vec<Mutex<Option<Source>>> = sources.into_iter().map(|s| Mutex::new(Some(s))).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8).min(sources.len());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(source) = sources.get(i).and_then(|s| s.lock().unwrap().take()) else { break };
                    let name = source.name.clone();
                    let one = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| add(store, source))).unwrap_or_else(|_| Err("it can't be read".into()));
                    results.lock().unwrap().push((i, one.map_err(|e| format!("{name}: {e}"))));
                    progress.done.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|r| r.0);
    for (_, r) in results {
        match r {
            Ok(m) => {
                if m.kind == MediaKind::Vector
                    && m.ext == "svg"
                    && let Ok(b) = store.bytes(&m.hash)
                    && let Some(font) = media::missing_font(&b)
                {
                    out.notices.push(format!("{} uses the font {font}, which is not on this computer", m.name));
                }
                out.media.push(m);
            }
            Err(e) => out.errors.push(e),
        }
    }
    out
}

fn add(store: &Store, mut source: Source) -> Result<Arc<Media>, String> {
    if let Some((url, page)) = source.fetch.take() {
        source = fetch(&url, page.as_deref(), 0)?;
        source.url = page.or(source.url);
    }
    let mut linked = None;
    let bytes = match (source.bytes, &source.path) {
        (Some(b), _) => b,
        (None, Some(p)) => {
            let size = std::fs::metadata(p).map_err(|e| e.to_string())?.len();
            if size > EMBED_LIMIT {
                linked = Some((p.clone(), size));
                head(p)?
            } else {
                std::fs::read(p).map_err(|e| e.to_string())?
            }
        }
        (None, None) => return Err("nothing to read".into()),
    };
    let mut m = media::identify(&bytes, &source.name, source.path.as_deref())?;
    m.url = source.url;
    // a file in a temporary folder will not be there for long
    m.source = source.path.as_ref().filter(|p| !p.starts_with(std::env::temp_dir())).map(|p| p.to_string_lossy().into_owned());
    let mut bytes = Some(bytes);
    if let Some((path, size)) = linked {
        // the hash of a linked file is where it is and how large: reading gigabytes would take minutes
        m.hash = blake3::hash(format!("{}|{size}", path.display()).as_bytes()).to_hex().to_string();
        m.bytes = size;
        if m.kind == MediaKind::Video {
            m.linked = Some(path.to_string_lossy().into_owned());
            bytes = None;
        } else {
            let whole = std::fs::read(&path).map_err(|e| e.to_string())?;
            let from = m.source;
            m = media::identify(&whole, &source.name, Some(&path))?;
            m.source = from;
            bytes = Some(whole);
        }
    }
    let hash = m.hash.clone();
    store.put(m, bytes);
    store.media(&hash).ok_or_else(|| "it could not be stored".into())
}

fn head(p: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut v = Vec::new();
    std::fs::File::open(p).and_then(|f| f.take(1 << 16).read_to_end(&mut v)).map_err(|e| e.to_string())?;
    Ok(v)
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<Source>) {
    const KNOWN: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "tga", "ico", "hdr", "exr", "qoi", "svg", "svgz", "pdf", "ai", "eps", "avif", "heic", "heif", "jxl", "psd",
        "mp4", "mov", "webm", "mkv", "avi", "m4v", "wmv", "mpg", "mpeg", "jfif", "apng",
    ];
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if out.len() >= MAX_FILES {
            return;
        }
        if p.is_dir() {
            if depth < 3 && !p.is_symlink() {
                walk(&p, depth + 1, out);
            }
        } else if p.extension().is_some_and(|e| KNOWN.contains(&e.to_string_lossy().to_lowercase().as_str())) {
            out.push(Source::file(p));
        }
    }
}

/// Another program handed over content instead of files. Take the best of what it offers.
fn from_program(i: &Incoming) -> Result<Vec<Source>, String> {
    // a dragged link comes as a .url file: that is not the thing itself
    let files: Vec<Source> =
        i.virtual_files.iter().filter(|(n, _)| !n.to_lowercase().ends_with(".url") && !n.to_lowercase().ends_with(".lnk")).map(|(n, b)| Source::bytes(n, b.clone())).collect();
    let web = i.html.is_some() || i.url.is_some();
    if files.len() > 1 || files.len() == 1 && !web {
        return Ok(files);
    }
    let lent = files.into_iter().next();
    // an attachment, not a copy of a picture on a page
    let kind = |s: &Source| s.bytes.as_deref().and_then(|b| media::identify(b, &s.name, None).ok()).map(|m| m.kind);
    if lent.as_ref().and_then(kind).is_some_and(|k| k != MediaKind::Image) {
        return Ok(lent.into_iter().map(|s| Source { url: i.url.clone(), ..s }).collect());
    }
    if let Some(svg) = i.svg.as_ref().filter(|s| media::looks_like_svg(s)) {
        return Ok(vec![Source::bytes("Pasted.svg", svg.clone())]);
    }
    if let Some(t) = i.text.as_ref().filter(|t| media::looks_like_svg(t.as_bytes())) {
        return Ok(vec![Source::bytes("Pasted.svg", t.trim().as_bytes().to_vec())]);
    }
    if let Some(pdf) = &i.pdf {
        return Ok(vec![Source::bytes("Pasted.pdf", pdf.clone())]);
    }
    let mut picture =
        lent.or_else(|| i.png.as_ref().map(|b| Source::bytes("Pasted.png", b.clone()))).or_else(|| i.bmp.as_ref().and_then(|b| as_png(b)).map(|b| Source::bytes("Pasted.png", b)));

    let referer = i.html.as_deref().and_then(|h| h.lines().find_map(|l| l.strip_prefix("SourceURL:")).map(str::trim).filter(|u| u.starts_with("http")).map(str::to_string));
    let mut links: Vec<String> = i.html.as_deref().map(|h| media_links(h, referer.as_deref())).unwrap_or_default();
    let text = i.text.as_deref().map(str::trim).filter(|t| is_url(t) && !t.contains(char::is_whitespace)).map(str::to_string);
    if links.len() > 1 && picture.is_none() {
        // a selection from a page with several pictures: all of them
        links.truncate(60);
        return Ok(links.into_iter().map(|l| Source { bytes: None, name: host(&l), path: None, url: None, fetch: Some((l, referer.clone())) }).collect());
    }
    links.truncate(1);
    // the full size first, where the address tells where it is
    let full: Vec<String> = links.iter().chain(&i.url).filter_map(|l| full_size(l)).collect();
    links.splice(0..0, full);
    if picture.is_none() || links.is_empty() {
        links.extend(i.url.clone().filter(|u| is_url(u)));
        links.extend(text);
    }
    let mut seen = std::collections::HashSet::new();
    links.retain(|l| seen.insert(l.clone()));
    let page = referer.clone().or_else(|| links.last().cloned());
    if let Some(p) = &mut picture {
        p.url = page.clone();
    }
    let mut error = None;
    for link in &links {
        // with a picture in hand, a page it links to may show something else
        match fetch(link, referer.as_deref(), u8::from(picture.is_some())) {
            Ok(mut found) => {
                found.url = referer.clone().or(found.url);
                // the original from the web is taken when it moves, or is at least as large as the copy we were given
                let Some(p) = &picture else { return Ok(vec![found]) };
                let info = |s: &Source| s.bytes.as_deref().and_then(|b| media::identify(b, &s.name, None).ok());
                if let (Some(a), Some(b)) = (info(&found), info(p))
                    && a.kind != MediaKind::File
                    && (a.kind != MediaKind::Image || a.width >= b.width * 0.95)
                {
                    return Ok(vec![found]);
                }
            }
            Err(e) => error = Some(e),
        }
    }
    match (picture, error) {
        (Some(p), _) => Ok(vec![p]),
        (None, Some(e)) => Err(e),
        (None, None) => Ok(vec![]),
    }
}

/// Large sites keep the original next to the small copies, under a name that can be worked out.
fn full_size(url: &str) -> Option<String> {
    let (path, query) = url.split_once('?').map_or((url, None), |(a, b)| (a, Some(b)));
    let host = host(url);
    if host.ends_with("pinimg.com") {
        let mut parts: Vec<&str> = path.split('/').collect();
        let size = parts.get_mut(3)?;
        if size.starts_with(|c: char| c.is_ascii_digit()) {
            *size = "originals";
            return Some(parts.join("/"));
        }
        return None;
    }
    if host == "pbs.twimg.com" {
        let format = query?.split('&').find(|q| q.starts_with("format="))?;
        return Some(format!("{path}?{format}&name=orig"));
    }
    // WordPress: name-300x200.jpg
    let (stem, ext) = path.rsplit_once('.')?;
    let (name, size) = stem.rsplit_once('-')?;
    let (w, h) = size.split_once('x')?;
    let number = |t: &str| (2..=4).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
    (path.contains("/wp-content/") && number(w) && number(h)).then(|| format!("{name}.{ext}"))
}

fn as_png(bmp: &[u8]) -> Option<Vec<u8>> {
    let mut img = image::load_from_memory(bmp).ok()?;
    // many programs leave the alpha of a bitmap at zero: that means solid, not invisible
    if let image::DynamicImage::ImageRgba8(i) = &mut img
        && i.pixels().all(|p| p[3] == 0)
    {
        i.pixels_mut().for_each(|p| p[3] = 255);
    }
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

fn is_url(t: &str) -> bool {
    t.starts_with("http://") || t.starts_with("https://") || t.starts_with("data:image/") || t.starts_with("data:video/")
}

fn fetch(url: &str, referer: Option<&str>, depth: u8) -> Result<Source, String> {
    if let Some(rest) = url.strip_prefix("data:") {
        let (kind, data) = rest.split_once(',').ok_or("The link is broken")?;
        let bytes = if kind.ends_with(";base64") {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| e.to_string())?
        } else {
            percent_decode(data)
        };
        return Ok(Source::bytes("Pasted", bytes));
    }
    if !is_url(url) {
        return Err("Only web links can be fetched".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(8))).timeout_global(Some(Duration::from_secs(120))).build().into();
    let mut request = agent
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0 Safari/537.36")
        .header("Accept", "image/*,video/*,text/html;q=0.8,*/*;q=0.5");
    if let Some(r) = referer {
        request = request.header("Referer", r);
    }
    let mut response = request.call().map_err(|e| format!("{} could not be fetched ({e})", host(url)))?;
    let kind = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    let page = kind.contains("text/html");
    let limit = if page { 8 << 20 } else { MAX_DOWNLOAD };
    let bytes = response.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| format!("{} could not be fetched ({e})", host(url)))?;
    if page {
        // a page about one thing names its video or picture in its header
        let html = String::from_utf8_lossy(&bytes);
        let link = page_media(&html).filter(|_| depth == 0).ok_or_else(|| format!("No picture or video found at {}", host(url)))?;
        let mut found = fetch(&absolute(&link, url), Some(url), 1)?;
        found.url = Some(url.into());
        return Ok(found);
    }
    let last = url.split(['?', '#']).next().unwrap_or(url).rsplit('/').next().unwrap_or("");
    let name = String::from_utf8_lossy(&percent_decode(last)).into_owned();
    Ok(Source { bytes: Some(bytes), name: if name.is_empty() { host(url) } else { name }, path: None, url: Some(url.into()), fetch: None })
}

fn host(url: &str) -> String {
    url.split('/').nth(2).unwrap_or(url).to_string()
}

fn percent_decode(t: &str) -> Vec<u8> {
    let b = t.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = |x: u8| (x as char).to_digit(16);
        if b[i] == b'%'
            && let (Some(a), Some(c)) = (b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex))
        {
            out.push((a * 16 + c) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// The tags of `html` with their attributes. Enough for finding links, not a browser.
fn tags(html: &str) -> impl Iterator<Item = (String, Vec<(String, String)>)> + '_ {
    html.split('<').skip(1).filter_map(|t| {
        let end = t.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(t.len());
        let name = t[..end].to_lowercase();
        if !matches!(name.as_str(), "img" | "video" | "source" | "meta") {
            return None;
        }
        let mut attributes = Vec::new();
        let mut rest = &t[end..];
        while let Some(eq) = rest.find('=') {
            let key = rest[..eq].rsplit(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_lowercase();
            if rest[..eq].contains('>') {
                break;
            }
            let after = rest[eq + 1..].trim_start();
            let (value, next) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let body = &after[1..];
                    let e = body.find(q).unwrap_or(body.len());
                    (&body[..e], body.get(e + 1..).unwrap_or(""))
                }
                _ => {
                    let e = after.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(after.len());
                    (&after[..e], &after[e..])
                }
            };
            attributes.push((key, unescape(value)));
            rest = next;
        }
        Some((name, attributes))
    })
}

fn unescape(t: &str) -> String {
    t.replace("&amp;", "&").replace("&#38;", "&").replace("&quot;", "\"").replace("&#39;", "'")
}

/// Videos first, then pictures, in the order they stand. The largest of several sizes.
fn media_links(html: &str, base: Option<&str>) -> Vec<String> {
    let html = html.split_once("<!--StartFragment-->").map_or(html, |h| h.1.split("<!--EndFragment-->").next().unwrap_or(h.1));
    let mut links: Vec<(bool, String)> = Vec::new();
    for (tag, attributes) in tags(html) {
        let of = |k: &str| attributes.iter().find(|a| a.0 == k).map(|a| a.1.clone()).filter(|v| !v.is_empty());
        let link = match tag.as_str() {
            "img" => of("srcset").and_then(|s| largest(&s)).or_else(|| of("src")),
            "video" => of("src"),
            "source" => of("src").filter(|_| of("type").is_none_or(|t| t.starts_with("video"))),
            _ => None,
        };
        if let Some(l) = link {
            let l = absolute(&l, base.unwrap_or(""));
            if is_url(&l) && !links.iter().any(|x| x.1 == l) {
                links.push((tag == "img", l));
            }
        }
    }
    links.sort_by_key(|l| l.0);
    links.into_iter().map(|l| l.1).collect()
}

fn largest(srcset: &str) -> Option<String> {
    srcset
        .split(", ")
        .filter_map(|p| {
            let mut w = p.split_whitespace();
            let url = w.next()?.trim_end_matches(',').to_string();
            let size = w.next().and_then(|s| s.trim_end_matches([',', 'w', 'x']).parse::<f32>().ok()).unwrap_or(1.0);
            Some((size, url))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}

fn page_media(html: &str) -> Option<String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for (tag, attributes) in tags(html) {
        let of = |k: &str| attributes.iter().find(|a| a.0 == k).map(|a| a.1.as_str());
        if tag != "meta" {
            continue;
        }
        let (Some(key), Some(value)) = (of("property").or_else(|| of("name")), of("content")) else { continue };
        let rank = match key {
            // a player page is not a video file
            "og:video:secure_url" | "og:video:url" | "og:video" if value.split('?').next().is_some_and(|v| v.ends_with(".mp4") || v.ends_with(".webm")) => 0,
            "og:image:secure_url" | "og:image" | "og:image:url" => 1,
            "twitter:image" | "twitter:image:src" => 2,
            _ => continue,
        };
        if !value.is_empty() {
            found.push((rank, value.to_string()));
        }
    }
    found.into_iter().min_by_key(|f| f.0).map(|f| f.1)
}

fn absolute(link: &str, base: &str) -> String {
    if link.contains("://") || link.starts_with("data:") {
        return link.into();
    }
    let scheme = base.split("://").next().unwrap_or("https");
    if let Some(rest) = link.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if link.starts_with('/') {
        return format!("{scheme}://{}{link}", host(base));
    }
    let path = base.split(['?', '#']).next().unwrap_or("");
    let folder = if path.matches('/').count() > 2 { path.rsplit_once('/').map_or(path, |p| p.0) } else { path };
    format!("{folder}/{link}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_in_copied_html() {
        let html = r#"Version:0.9
SourceURL:https://a.no/blog/post
<html><img src="/outside.png"><!--StartFragment--><img alt="x>y" src="small.jpg" srcset="https://c.no/s.jpg 100w, https://c.no/l.jpg?a=1&amp;b=2 900w"><video><source src='//v.no/clip.mp4' type="video/mp4"></video><!--EndFragment--></html>"#;
        assert_eq!(media_links(html, Some("https://a.no/blog/post")), ["https://v.no/clip.mp4", "https://c.no/l.jpg?a=1&b=2"]);
        assert_eq!(absolute("b.png", "https://a.no/blog/post?x=/"), "https://a.no/blog/b.png");
        assert_eq!(absolute("b.png", "https://a.no"), "https://a.no/b.png");
    }

    #[test]
    fn the_original_is_found_from_the_address_of_a_small_copy() {
        assert_eq!(full_size("https://i.pinimg.com/236x/aa/bb/cc.jpg").unwrap(), "https://i.pinimg.com/originals/aa/bb/cc.jpg");
        assert_eq!(full_size("https://i.pinimg.com/originals/aa/bb/cc.jpg"), None);
        assert_eq!(full_size("https://pbs.twimg.com/media/X?format=jpg&name=small").unwrap(), "https://pbs.twimg.com/media/X?format=jpg&name=orig");
        assert_eq!(full_size("https://a.no/wp-content/uploads/leaf-300x200.jpg").unwrap(), "https://a.no/wp-content/uploads/leaf.jpg");
        assert_eq!(full_size("https://a.no/leaf-300x200.jpg"), None);
    }

    #[test]
    fn a_lent_picture_keeps_its_page_when_the_web_does_not_answer() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(2, 2).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let i = Incoming {
            virtual_files: vec![("a.png".into(), png)],
            html: Some("SourceURL:https://127.0.0.1:1/page\n<img src=\"https://127.0.0.1:1/a.png\">".into()),
            ..Default::default()
        };
        let s = from_program(&i).unwrap();
        assert_eq!((s.len(), s[0].name.as_str(), s[0].url.as_deref()), (1, "a.png", Some("https://127.0.0.1:1/page")));
    }

    #[test]
    fn a_page_gives_its_video_before_its_picture() {
        let html = r#"<meta property="og:image" content="https://x.no/a.jpg"><meta property="og:video" content="https://x.no/player?id=1"><meta property="og:video:secure_url" content="https://x.no/a.mp4?t=1">"#;
        assert_eq!(page_media(html).unwrap(), "https://x.no/a.mp4?t=1");
        assert_eq!(page_media(r#"<meta name=twitter:image content=https://x.no/b.jpg>"#).unwrap(), "https://x.no/b.jpg");
    }

    #[test]
    fn a_picture_link_in_text_is_a_link_and_other_text_is_a_note() {
        assert!(from_program(&Incoming { text: Some("just words".into()), ..Default::default() }).unwrap().is_empty());
        let s = from_program(&Incoming { text: Some("data:image/svg+xml,%3Csvg%3E".into()), ..Default::default() }).unwrap();
        assert_eq!(s[0].bytes.as_deref().unwrap(), b"<svg>");
    }
}
