//! The work behind the update button: the state file shared with the launcher, asking GitHub, and
//! fetching, building and laying ready a new version. Nothing here draws.

use crossbeam_channel::RecvTimeoutError;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Where failures are reported, as issues that the AI reads.
const REPO: &str = "highresno/reference";
/// How many new changes are looked up.
const MOST_CHANGES: usize = 50;
const MOST_HISTORY: usize = 50;
const LOGS_KEPT: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    #[default]
    Experimental,
}
impl Channel {
    pub const ALL: [Self; 2] = [Self::Stable, Self::Experimental];
    pub fn branch(self) -> &'static str {
        match self {
            Self::Stable => "main",
            Self::Experimental => "experimental",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Experimental => "Experimental",
        }
    }
    /// The folder with the settings and working copies of this channel.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Stable => "Reference",
            Self::Experimental => "Reference Experimental",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Installed {
    pub channel: Channel,
    pub commit: String,
}

/// What the launcher did last. The app tells it once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Event {
    Updated { commit: String, message: String },
    Crashed { commit: String, back_to: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub commit: String,
    pub message: String,
    /// Unix seconds.
    #[serde(default)]
    pub time: i64,
}

/// One update that was installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    pub time: i64,
    pub channel: Channel,
    pub commit: String,
    pub changes: Vec<Change>,
}

/// `state.json` in the update home.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub installed: Installed,
    pub previous: Option<Installed>,
    pub selected: Channel,
    pub auto_update: bool,
    /// Commits that crashed on launch. They are never installed by themselves again.
    pub flagged: Vec<String>,
    pub event: Option<Event>,
    pub history: Vec<Past>,
    /// What a newer version keeps here.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}
impl State {
    pub fn load(home: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(home.join("state.json")).ok()?).ok()
    }
    /// Changes the file as it is now, because other windows and the launcher write to it too.
    pub fn edit(home: &Path, change: impl FnOnce(&mut Self)) -> Self {
        let mut s = Self::load(home).unwrap_or_default();
        change(&mut s);
        let part = home.join(format!("state.json.{}", std::process::id()));
        let wrote =
            serde_json::to_vec_pretty(&s).map_err(std::io::Error::other).and_then(|b| std::fs::write(&part, b)).and_then(|()| std::fs::rename(&part, home.join("state.json")));
        if let Err(e) = wrote {
            log::warn!("updates: state.json: {e}");
        }
        s
    }
    /// The launcher's news, for the first window that asks.
    pub fn take_event(home: &Path) -> Option<Event> {
        Self::load(home)?.event?;
        let mut event = None;
        Self::edit(home, |s| {
            event = s.event.take();
            if let Some(Event::Updated { commit, .. }) = &event {
                let from = s.previous.as_ref().map_or("", |p| &p.commit);
                s.history.insert(0, Past { time: now(), channel: s.installed.channel, commit: commit.clone(), changes: between(&home.join("src"), from, commit) });
                s.history.truncate(MOST_HISTORY);
            }
        });
        event
    }
}

/// What a channel has that is not installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub head: String,
    /// Newest first, at most `MOST_CHANGES`.
    pub changes: Vec<Change>,
    pub count: usize,
    /// The head is older than what is installed.
    pub older: bool,
    pub head_change: Option<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Offline,
    Other(String),
}
impl From<String> for Failure {
    fn from(e: String) -> Self {
        let low = e.to_ascii_lowercase();
        let offline = ["could not resolve host", "failed to connect", "could not connect", "timed out", "network is unreachable", "connection was reset", "connection reset"];
        if offline.iter().any(|w| low.contains(w)) { Self::Offline } else { Self::Other(e) }
    }
}

/// No console window flashes up behind the app.
pub fn quiet(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        c.creation_flags(0x0800_0000);
    }
    c.stdin(Stdio::null())
}

fn output(c: &mut Command) -> Result<String, String> {
    let out = quiet(c).output().map_err(|e| format!("{} could not be run: {e}", c.get_program().to_string_lossy()))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).trim().into()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().into()) }
}
fn git(src: &Path, args: &[&str]) -> Result<String, String> {
    output(Command::new("git").arg("-C").arg(src).args(args).env("GIT_TERMINAL_PROMPT", "0"))
}

/// The first line of a commit as the owner reads it: no tags for machines and no name of a code area.
pub fn readable(subject: &str) -> String {
    let mut s = subject.trim();
    while let Some(open) = s.rfind('[').filter(|_| s.ends_with(']')) {
        s = s[..open].trim_end();
    }
    if let Some((area, rest)) = s.split_once(": ")
        && !rest.trim().is_empty()
        && !area.is_empty()
        && area.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-./()".contains(c))
    {
        s = rest.trim();
    }
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

const FORMAT: &str = "--format=%H%x1f%s%x1f%ct";
fn parse(log: &str) -> Vec<Change> {
    let one = |l: &str| {
        let mut p = l.split('\u{1f}');
        let (commit, subject, time) = (p.next()?, p.next()?, p.next()?);
        (!commit.is_empty()).then_some(Change { commit: commit.into(), message: readable(subject), time: time.trim().parse().ok()? })
    };
    log.lines().filter_map(one).collect()
}
fn commits(src: &Path, range: &str, most: usize) -> Vec<Change> {
    git(src, &["log", "--no-merges", "-n", &most.to_string(), FORMAT, range]).map(|t| parse(&t)).unwrap_or_default()
}
/// What `to` brought since `from`. Only `to` itself when it is an older one.
fn between(src: &Path, from: &str, to: &str) -> Vec<Change> {
    let all = if from.is_empty() { vec![] } else { commits(src, &format!("{from}..{to}"), MOST_CHANGES) };
    if all.is_empty() { commits(src, to, 1) } else { all }
}

/// Asks for the head of `channel`, which costs next to nothing, and looks closer only when it moved.
/// `None`: it is still `known`.
pub fn check(src: &Path, channel: Channel, installed: &str, known: Option<&str>) -> Result<Option<Pending>, Failure> {
    let branch = channel.branch();
    let answer = git(src, &["ls-remote", "origin", &format!("refs/heads/{branch}")])?;
    let head = answer.split_whitespace().next().ok_or_else(|| format!("There is no {} version yet", channel.label()))?.to_string();
    if known == Some(&head) {
        return Ok(None);
    }
    git(src, &["fetch", "--quiet", "origin", branch])?;
    let range = format!("{installed}..{head}");
    let count = git(src, &["rev-list", "--count", "--no-merges", &range]).ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let head_change = commits(src, &head, 1).pop();
    Ok(Some(Pending { changes: commits(src, &range, MOST_CHANGES), count, older: count == 0 && head != installed, head_change, head }))
}

/// The steps of an update, as they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Fetch,
    Build,
    Test,
    Restart,
}
impl Step {
    pub const COUNT: usize = 4;
    pub fn label(self) -> &'static str {
        match self {
            Self::Fetch => "Fetching changes",
            Self::Build => "Building what changed",
            Self::Test => "Running quick tests",
            Self::Restart => "Restarting",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub step: Step,
    /// 0 to 1, of all of it.
    pub done: f32,
    pub detail: String,
}

/// How an update ended.
#[derive(Debug)]
pub enum End {
    /// The new version lies in `app/staged`.
    Ready {
        commit: String,
    },
    Cancelled,
    /// Another window is at it.
    Busy,
    Failed(Failure),
    /// It does not build, or does not start.
    Broken {
        commit: String,
        log: String,
    },
}
impl From<String> for End {
    fn from(e: String) -> Self {
        Self::Failed(e.into())
    }
}

pub fn exe(stem: &str) -> String {
    format!("{stem}{}", std::env::consts::EXE_SUFFIX)
}

/// Fetches the head of `channel`, builds what changed, tries it, and lays it ready.
pub fn update(home: &Path, channel: Channel, cancel: &AtomicBool, tell: impl Fn(Progress)) -> End {
    let alone = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(home.join("update.lock"));
    match alone {
        Ok(f) if f.try_lock().is_ok() => build(home, channel, cancel, tell).unwrap_or_else(|end| end),
        Ok(_) => End::Busy,
        Err(e) => End::Failed(Failure::Other(e.to_string())),
    }
}

fn build(home: &Path, channel: Channel, cancel: &AtomicBool, tell: impl Fn(Progress)) -> Result<End, End> {
    let src = home.join("src");
    let stopped = || if cancel.load(Ordering::Relaxed) { Err(End::Cancelled) } else { Ok(()) };
    tell(Progress { step: Step::Fetch, done: 0.02, detail: String::new() });
    git(&src, &["fetch", "--quiet", "origin", channel.branch()])?;
    let commit = git(&src, &["rev-parse", "FETCH_HEAD"])?;
    git(&src, &["checkout", "--quiet", "--force", "--detach", &commit])?;
    let message = commits(&src, &commit, 1).pop().map(|c| c.message).unwrap_or_default();
    stopped()?;

    tell(Progress { step: Step::Build, done: 0.08, detail: String::new() });
    let logs = home.join("logs");
    let _ = std::fs::create_dir_all(&logs);
    prune(&logs, "build-", LOGS_KEPT);
    let log_file = logs.join(format!("build-{}.log", short(&commit)));
    let target = home.join("target");
    let mut cargo = Command::new("cargo");
    cargo.current_dir(&src).args(["build", "--profile", "local", "--locked", "-p", "reference", "-p", "reference-launcher", "--message-format=json-render-diagnostics"]);
    cargo.env("CARGO_TARGET_DIR", &target).env("REFERENCE_COMMIT", &commit).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = quiet(&mut cargo).spawn().map_err(|e| format!("cargo could not be run: {e}"))?;
    let said = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut file = std::fs::File::create(log_file).ok();
            let mut lines = Vec::new();
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some(f) = &mut file {
                    let _ = writeln!(f, "{line}");
                }
                lines.push(line);
            }
            lines
        })
    });
    // read on the side: one big part takes a while, and Cancel must work meanwhile
    let (send, lines) = crossbeam_channel::unbounded();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).try_for_each(|l| send.send(l)));
    }
    // cargo names every part, also those it has from before
    let counted = home.join("build_total");
    let total: usize = std::fs::read_to_string(&counted).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(600);
    let (mut parts, mut changed, began) = (0usize, 0usize, Instant::now());
    loop {
        match lines.recv_timeout(Duration::from_millis(250)) {
            Ok(line) => {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                if v["reason"] == "compiler-artifact" {
                    parts += 1;
                    changed += usize::from(v["fresh"] == false);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if cancel.load(Ordering::Relaxed) {
            stop_all(&mut child);
            break;
        }
        let detail = match changed {
            0 => String::new(),
            1 => "1 changed part".into(),
            n => format!("{n} changed parts"),
        };
        // the app itself comes last and takes the longest, so the count alone would stand still near the end
        let counted = parts as f32 / total.max(parts) as f32;
        let waited = 1.0 - (-began.elapsed().as_secs_f32() / 30.0).exp();
        tell(Progress { step: Step::Build, done: 0.08 + 0.82 * counted * (0.3 + 0.7 * waited), detail });
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let said = said.and_then(|t| t.join().ok()).unwrap_or_default();
    stopped()?;
    if !status.success() {
        return Err(End::Broken { commit, log: said[said.len().saturating_sub(400)..].join("\n") });
    }
    let _ = std::fs::write(counted, parts.to_string());

    tell(Progress { step: Step::Test, done: 0.92, detail: String::new() });
    let built = target.join("local");
    let app = built.join(exe("reference"));
    if let Err(e) = output(Command::new(&app).arg("--version")) {
        return Err(End::Broken { commit, log: format!("The new version does not start.\n{e}") });
    }
    let staged = home.join("app").join("staged");
    let _ = std::fs::remove_dir_all(&staged);
    let lay = || -> std::io::Result<()> {
        std::fs::create_dir_all(&staged)?;
        std::fs::copy(&app, staged.join(exe("reference")))?;
        std::fs::copy(built.join(exe("reference-launcher")), staged.join(exe("reference-launcher")))?;
        // last, because the launcher takes what has this file
        std::fs::write(staged.join("stage.json"), serde_json::json!({ "channel": channel, "commit": commit, "message": message }).to_string())
    };
    lay().map_err(|e| format!("The new version could not be laid ready: {e}"))?;
    stopped()?;
    tell(Progress { step: Step::Restart, done: 1.0, detail: String::new() });
    Ok(End::Ready { commit })
}

/// Ends cargo and the compilers it started.
fn stop_all(cargo: &mut std::process::Child) {
    if cfg!(windows) {
        let _ = output(Command::new("taskkill").args(["/T", "/F", "/PID", &cargo.id().to_string()]));
    }
    let _ = cargo.kill();
}

/// Puts the launcher that came with this version in place, so it is updated by the same button. A program
/// that runs can be renamed on Windows, but not written over.
pub fn refresh_launcher(home: &Path) -> std::io::Result<bool> {
    let name = exe("reference-launcher");
    let (live, old, part) = (home.join(&name), home.join(format!("{name}.old")), home.join(format!("{name}.new")));
    let new = std::fs::read(home.join("app").join("current").join(&name))?;
    let _ = std::fs::remove_file(&old);
    if std::fs::read(&live).is_ok_and(|l| l == new) {
        return Ok(false);
    }
    std::fs::copy(home.join("app").join("current").join(&name), &part)?;
    if live.exists() {
        std::fs::rename(&live, &old)?;
    }
    std::fs::rename(&part, &live).inspect_err(|_| _ = std::fs::rename(&old, &live))?;
    Ok(true)
}

/// Keeps the newest files whose names begin with `with`.
pub fn prune(dir: &Path, with: &str, keep: usize) {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(with))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    for (_, p) in files.iter().rev().skip(keep) {
        let _ = std::fs::remove_file(p);
    }
}

/// Tells the AI, as an issue on GitHub that anyone can read: nothing in it may say whose machine this is.
pub fn report(home: PathBuf, title: String, log: String) {
    std::thread::spawn(move || {
        // a copy that follows another repository, as the tests do, reports nothing
        if !git(&home.join("src"), &["remote", "get-url", "origin"]).is_ok_and(|u| u.contains(&format!("github.com/{REPO}"))) {
            return;
        }
        let open = output(Command::new("gh").args(["issue", "list", "--repo", REPO, "--state", "open", "--limit", "100", "--json", "title", "--jq", ".[].title"]));
        match open {
            Ok(titles) if titles.lines().any(|t| t == title) => return,
            Ok(_) => {}
            Err(e) => return log::warn!("updates: could not report: {e}"),
        }
        // GitHub takes 65536 characters; the end says most
        let log = without_names(&log);
        let from = log.char_indices().rev().nth(50_000).map_or(0, |(i, _)| i);
        if let Err(e) = output(Command::new("gh").args(["issue", "create", "--repo", REPO, "--title", &title, "--body", &format!("```\n{}\n```", &log[from..])])) {
            log::warn!("updates: could not report: {e}");
        }
    });
}
fn without_names(log: &str) -> String {
    let mut out = log.to_string();
    if let Some(h) = dirs::home_dir() {
        let h = h.to_string_lossy();
        for form in [h.to_string(), h.replace('\\', "/"), h.replace('\\', "\\\\")] {
            out = out.replace(&form, "~");
        }
        if let Some(name) = h.rsplit(['/', '\\']).next().filter(|n| n.len() > 2) {
            out = out.replace(name, "user");
        }
    }
    out
}

/// What the app wrote about its own crash. Only that: the rest of its log has names of the user's files.
pub fn crash_log() -> String {
    let all = std::fs::read_to_string(crate::paths::data().join("log.before.txt")).unwrap_or_default();
    let lines: Vec<&str> = all.lines().skip_while(|l| !l.starts_with("ERROR ")).take_while(|l| !l.starts_with("WARN ") && !l.starts_with("INFO ")).take(200).collect();
    lines.join("\n")
}

pub fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
pub fn ago(time: i64) -> String {
    match (now() - time).max(0) {
        0..45 => "just now".into(),
        s @ 45..3600 => format!("{} min ago", (s / 60).max(1)),
        s @ 3600..86_400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_reads_as_a_sentence() {
        assert_eq!(readable("update: a failed build shows a message [skip ci]"), "A failed build shows a message");
        assert_eq!(readable("Folders: drag out"), "Folders: drag out");
        assert_eq!(readable("Ctrl+G puts what you selected in a folder"), "Ctrl+G puts what you selected in a folder");
        assert_eq!(readable(""), "");
    }

    #[test]
    fn no_net_is_not_a_broken_build() {
        assert_eq!(Failure::from("fatal: unable to access 'x': Could not resolve host: github.com".to_string()), Failure::Offline);
        assert!(matches!(Failure::from("fatal: couldn't find remote ref main".to_string()), Failure::Other(_)));
    }

    #[test]
    fn the_state_keeps_what_it_does_not_know() {
        let dir = std::env::temp_dir().join(format!("reference-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("state.json"), r#"{"installed":{"channel":"stable","commit":"abc"},"previous":null,"later":42}"#).unwrap();
        let s = State::edit(&dir, |s| s.auto_update = true);
        assert_eq!((s.installed.channel, s.auto_update), (Channel::Stable, true));
        assert!(std::fs::read_to_string(dir.join("state.json")).unwrap().contains("\"later\": 42"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_changes_are_found_in_a_real_repository() {
        let dir = std::env::temp_dir().join(format!("reference-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (origin, src) = (dir.join("origin"), dir.join("src"));
        std::fs::create_dir_all(&origin).unwrap();
        let run = |at: &Path, args: &[&str]| git(at, args).unwrap();
        run(&origin, &["init", "-q", "-b", "experimental"]);
        let commit = |text: &str| {
            run(&origin, &["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-q", "--allow-empty", "-m", text]);
            run(&origin, &["rev-parse", "HEAD"])
        };
        let first = commit("One");
        run(&dir, &["clone", "-q", &origin.to_string_lossy(), &src.to_string_lossy()]);
        let p = check(&src, Channel::Experimental, &first, None).unwrap().unwrap();
        assert_eq!((p.count, p.older, p.head_change.unwrap().message.as_str()), (0, false, "One"));
        assert_eq!(check(&src, Channel::Experimental, &first, Some(&first)), Ok(None));
        commit("app: two");
        let third = commit("Three");
        let p = check(&src, Channel::Experimental, &first, Some(&first)).unwrap().unwrap();
        assert_eq!(p.changes.iter().map(|c| c.message.as_str()).collect::<Vec<_>>(), ["Three", "Two"]);
        assert_eq!((p.count, p.head.as_str()), (2, third.as_str()));
        assert!(matches!(check(&src, Channel::Stable, &first, None), Err(Failure::Other(_))));
        // Stable that is older than what is installed
        run(&origin, &["branch", "main", &first]);
        let p = check(&src, Channel::Stable, &third, None).unwrap().unwrap();
        assert!(p.older && p.head_change.is_some_and(|c| c.message == "One"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
