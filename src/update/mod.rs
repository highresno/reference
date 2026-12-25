//! The update button: two channels, a build on this computer of only what changed, and the way back when
//! a new version crashes. `engine` does the work, `view` draws it, and this file holds what is going on.
//!
//! It is only there in an app that `tools/setup.ps1` installed. A build started by hand has no button.

pub mod engine;
mod view;

use crate::app::App;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use egui::Context;
use engine::{Channel, End, Event, Failure, Pending, Progress, State, short};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const EXPERIMENTAL_EVERY: Duration = Duration::from_secs(15);
const STABLE_EVERY: Duration = Duration::from_secs(6 * 3600);
/// A window that has been drawn and has lived this long is well.
const WELL_AFTER: Duration = Duration::from_secs(4);
const COUNTDOWN: Duration = Duration::from_secs(3);

/// From the threads to the window.
enum News {
    Checked {
        channel: Channel,
        asked: bool,
        found: Result<Option<Pending>, Failure>,
    },
    Progress(Progress),
    End(End),
    Event(Event),
    /// A new version is ready, and every window has to close for it.
    Restart,
}

struct Job {
    cancel: Arc<AtomicBool>,
    progress: Progress,
    commit: String,
    message: String,
}

struct Notice {
    title: String,
    text: String,
    log: String,
    log_open: bool,
    again: bool,
    /// About asking GitHub: gone when that works again.
    asking: bool,
}

#[derive(PartialEq)]
enum Kind {
    New,
    Countdown,
    Waiting,
    Info,
}
struct Card {
    kind: Kind,
    title: String,
    text: String,
    since: Instant,
}

/// Over the whole window, while there is nothing else to do.
struct Cover {
    title: &'static str,
    text: String,
    bad: bool,
    until: Instant,
}

pub struct Updates {
    home: PathBuf,
    state: State,
    ctx: Context,
    news: (Sender<News>, Receiver<News>),
    /// Asks the thread to look at a channel now.
    look: Sender<Channel>,
    drawn: Arc<AtomicBool>,
    /// Held as long as this window lives; the launcher waits for it.
    _running: Option<std::fs::File>,
    pending: HashMap<bool, Pending>,
    checking: bool,
    checked: Option<Instant>,
    job: Option<Job>,
    notice: Option<Notice>,
    dot: bool,
    card: Option<Card>,
    cover: Option<Cover>,
    history_open: bool,
    all_changes: bool,
}

/// Stable or not, as a key.
fn key(c: Channel) -> bool {
    c == Channel::Stable
}

impl Updates {
    pub fn start(ctx: &Context) -> Option<Self> {
        let home = crate::paths::home()?.to_path_buf();
        let state = State::load(&home).unwrap_or_default();
        let running = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(home.join("running.lock")).ok();
        if let Some(Err(e)) = running.as_ref().map(std::fs::File::try_lock_shared) {
            log::warn!("updates: running.lock: {e}");
        }
        let news = unbounded();
        let (look, asked) = unbounded();
        let drawn = Arc::new(AtomicBool::new(false));
        let watcher = Watcher { home: home.clone(), news: news.0.clone(), asked, drawn: drawn.clone(), ctx: ctx.clone() };
        std::thread::Builder::new().name("updates".into()).spawn(move || watcher.run()).ok()?;
        Some(Self {
            home,
            state,
            ctx: ctx.clone(),
            news,
            look,
            drawn,
            _running: running,
            pending: HashMap::new(),
            checking: true,
            checked: None,
            job: None,
            notice: None,
            dot: false,
            card: None,
            cover: None,
            history_open: false,
            all_changes: false,
        })
    }

    fn edit(&mut self, change: impl FnOnce(&mut State)) {
        self.state = State::edit(&self.home, change);
    }
    fn card(&mut self, kind: Kind, title: impl Into<String>, text: impl Into<String>) {
        self.card = Some(Card { kind, title: title.into(), text: text.into(), since: Instant::now() });
    }
    fn on(&self) -> &str {
        short(&self.state.installed.commit)
    }
    fn found(&self) -> Option<&Pending> {
        self.pending.get(&key(self.state.selected))
    }
    fn switching(&self) -> bool {
        self.state.selected != self.state.installed.channel
    }
    /// What the button would install.
    fn waiting(&self) -> Option<&Pending> {
        self.found().filter(|p| self.switching() || p.count > 0)
    }
    fn ask(&mut self) {
        self.checking = true;
        let _ = self.look.send(self.state.selected);
    }

    fn begin(&mut self) {
        if self.job.is_some() {
            return;
        }
        let found = self.waiting();
        let commit = found.map(|p| p.head.clone()).unwrap_or_default();
        let message = found.and_then(|p| p.changes.first().or(p.head_change.as_ref())).map(|c| c.message.clone()).unwrap_or_default();
        self.notice = None;
        self.card = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let (home, channel, stop, news, ctx) = (self.home.clone(), self.state.selected, cancel.clone(), self.news.0.clone(), self.ctx.clone());
        let tell = move |n| {
            let _ = news.send(n);
            ctx.request_repaint();
        };
        let work = move || {
            let end = engine::update(&home, channel, &stop, |p| tell(News::Progress(p)));
            tell(News::End(end));
        };
        match std::thread::Builder::new().name("update".into()).spawn(work) {
            Ok(_) => self.job = Some(Job { cancel, progress: Progress { step: engine::Step::Fetch, done: 0.0, detail: String::new() }, commit, message }),
            Err(e) => self.failed("The build failed", String::new(), e.to_string(), false),
        }
    }

    fn failed(&mut self, title: &str, text: String, log: String, open: bool) {
        let text = if text.is_empty() { format!("You're still on {}.", self.on()) } else { text };
        self.dot = true;
        if !open {
            self.card(Kind::New, title, text.clone());
        }
        self.notice = Some(Notice { title: title.into(), text, log, log_open: false, again: true, asking: false });
    }

    fn ended(&mut self, end: End, open: bool) {
        self.job = None;
        match end {
            End::Ready { commit } => {
                self.cover = Some(Cover { title: "Restarting", text: format!("Opening {}", short(&commit)), bad: false, until: Instant::now() + Duration::from_secs(60) });
                let mut helper = std::process::Command::new(self.home.join(engine::exe("reference-launcher")));
                // the sign comes first, so that the launcher can take it away again
                let sent = std::fs::write(self.home.join("restart"), &commit).and_then(|()| engine::quiet(helper.arg("--swap")).spawn().map(|_| ()));
                if let Err(e) = sent {
                    let _ = std::fs::remove_file(self.home.join("restart"));
                    self.cover = None;
                    self.failed("The new version could not be put in place", String::new(), e.to_string(), open);
                }
            }
            End::Cancelled => self.card(Kind::Info, "Update cancelled", ""),
            End::Busy => self.card(Kind::Info, "Another window is updating", ""),
            End::Failed(Failure::Offline) => self.offline(),
            End::Failed(Failure::Other(e)) => self.failed("The update failed", String::new(), e, open),
            End::Broken { commit, log } => {
                log::warn!("updates: {commit} does not build");
                engine::report(self.home.clone(), format!("Build failed on {}: {}", self.state.selected.label(), short(&commit)), log.clone());
                let text = format!("You're still on {}. The error was sent back to the AI, which will fix it.", self.on());
                self.failed("The build failed", text, log, open);
            }
        }
    }
    fn offline(&mut self) {
        self.notice = Some(Notice { title: "You're offline".into(), text: String::new(), log: String::new(), log_open: false, again: true, asking: true });
    }

    /// `open`: the popover is showing. `unsaved`: the board has something its file does not.
    fn checked(&mut self, channel: Channel, asked: bool, found: Result<Option<Pending>, Failure>, open: bool, unsaved: bool) {
        self.checking = false;
        // another window may have changed something
        self.state = State::load(&self.home).unwrap_or_else(|| self.state.clone());
        let asking = self.notice.as_ref().is_some_and(|n| n.asking);
        match found {
            Err(Failure::Offline) if asked => self.offline(),
            Err(Failure::Offline) => {}
            Err(Failure::Other(e)) => {
                log::warn!("updates: {e}");
                if asked {
                    self.notice = Some(Notice {
                        title: "Updates could not be checked".into(),
                        // git says what is wrong first, and general advice after it
                        text: e.lines().find(|l| l.starts_with("fatal:")).or(e.lines().next_back()).unwrap_or_default().into(),
                        log: String::new(),
                        log_open: false,
                        again: true,
                        asking: true,
                    });
                }
            }
            Ok(new) => {
                self.checked = Some(Instant::now());
                if asking {
                    self.notice = None;
                    self.card(Kind::Info, "Back online", "");
                }
                let Some(p) = new else { return };
                let first = p.changes.first().map(|c| c.message.clone()).unwrap_or_default();
                let flagged = self.state.flagged.contains(&p.head);
                let fresh = channel == self.state.installed.channel && p.count > 0;
                self.pending.insert(key(channel), p);
                if !fresh {
                    return;
                }
                self.dot = !open;
                // one that crashed is still offered, but never put in by itself
                if self.job.is_some() || flagged || channel == Channel::Stable {
                } else if !(self.state.auto_update && self.state.selected == channel) {
                    if !open {
                        self.card(Kind::New, "New change on Experimental", first);
                    }
                } else if unsaved {
                    self.card(Kind::Waiting, "A change is waiting", first);
                } else {
                    self.card(Kind::Countdown, "Updating in 3 seconds", first);
                }
            }
        }
    }

    fn happened(&mut self, event: Event) {
        self.state = State::load(&self.home).unwrap_or_default();
        match event {
            Event::Updated { commit, message } => self.card(Kind::Info, format!("Updated to {}", short(&commit)), message),
            Event::Crashed { commit, back_to } => {
                self.cover =
                    Some(Cover { title: "Crashed on launch", text: "Going back to the previous version".into(), bad: true, until: Instant::now() + Duration::from_millis(1800) });
                let text = format!("The app went back to {} automatically. Change {} is flagged and the AI has been told.", short(&back_to), short(&commit));
                self.notice = Some(Notice { title: "The new version crashed on launch".into(), text, log: String::new(), log_open: false, again: false, asking: false });
                self.dot = true;
                engine::report(self.home.clone(), format!("Crashed on launch: {}", short(&commit)), engine::crash_log());
            }
        }
    }
}

/// Looks out for what the window can't wait for: it sleeps when nothing happens in it.
struct Watcher {
    home: PathBuf,
    news: Sender<News>,
    asked: Receiver<Channel>,
    drawn: Arc<AtomicBool>,
    ctx: Context,
}
impl Watcher {
    fn tell(&self, n: News) {
        let _ = self.news.send(n);
        self.ctx.request_repaint();
    }
    fn run(self) {
        let began = Instant::now();
        let mut well = false;
        let mut due: HashMap<bool, Instant> = HashMap::new();
        let mut heads: HashMap<(bool, String), String> = HashMap::new();
        loop {
            let asked = match self.asked.recv_timeout(Duration::from_millis(500)) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // written before this window began, it was meant for the ones before it
            let sign = std::fs::metadata(self.home.join("restart")).and_then(|m| m.modified()).ok();
            if sign.is_some_and(|t| t.elapsed().is_ok_and(|e| e < began.elapsed())) {
                self.tell(News::Restart);
                return;
            }
            if !well && began.elapsed() > WELL_AFTER && self.drawn.load(Ordering::Relaxed) {
                well = true;
                self.well();
            }
            // the launcher tells how it went a moment after it saw that this window is well
            if began.elapsed() < WELL_AFTER * 5
                && let Some(e) = State::take_event(&self.home)
            {
                self.tell(News::Event(e));
            }
            let state = State::load(&self.home).unwrap_or_default();
            let channel = asked.unwrap_or(state.installed.channel);
            let every = if channel == Channel::Stable { STABLE_EVERY } else { EXPERIMENTAL_EVERY };
            if asked.is_none() && due.get(&key(channel)).is_some_and(|d| Instant::now() < *d) {
                continue;
            }
            // asked by hand, or for the first time since something was installed: everything is looked up
            let at = (key(channel), state.installed.commit.clone());
            let known = if asked.is_some() { None } else { heads.get(&at).map(String::as_str) };
            let found = engine::check(&self.home.join("src"), channel, &state.installed.commit, known);
            if let Ok(Some(p)) = &found {
                heads.insert(at, p.head.clone());
            }
            due.insert(key(channel), Instant::now() + every);
            self.tell(News::Checked { channel, asked: asked.is_some(), found });
        }
    }
    fn well(&self) {
        let dir = self.home.join("health");
        let commit = option_env!("REFERENCE_COMMIT").unwrap_or("unknown");
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(commit), "")) {
            log::warn!("updates: the sign of life could not be written: {e}");
        }
        engine::prune(&dir, "", 20);
        match engine::refresh_launcher(&self.home) {
            Ok(true) => log::info!("updates: the launcher is new too"),
            Ok(false) => {}
            Err(e) => log::warn!("updates: the launcher could not be replaced: {e}"),
        }
    }
}

/// Leaves word of what this window showed, so the launcher opens the same again.
fn leave_word(home: &Path, args: &[String]) {
    let dir = home.join("reopen");
    let wrote = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(format!("{:012}-{}", engine::now(), std::process::id())), serde_json::to_vec(args).unwrap_or_default()));
    if let Err(e) = wrote {
        log::warn!("updates: {e}");
    }
}

impl App {
    /// Each frame, also while the window is minimised.
    pub fn watch_updates(&mut self) {
        let open = self.chrome.updates_open();
        let unsaved = self.doc.unsaved() && !self.doc.board.items().is_empty();
        let mut restart = false;
        let Some(u) = &mut self.updates else { return };
        u.drawn.store(true, Ordering::Relaxed);
        while let Ok(n) = u.news.1.try_recv() {
            match n {
                News::Checked { channel, asked, found } => u.checked(channel, asked, found, open, unsaved),
                News::Progress(p) => {
                    if let Some(j) = &mut u.job {
                        j.progress = p;
                    }
                }
                News::End(end) => u.ended(end, open),
                News::Event(e) => u.happened(e),
                News::Restart => restart = true,
            }
        }
        if open {
            u.dot = false;
        }
        let since = u.card.as_ref().map(|c| (c.since.elapsed(), c.kind == Kind::Countdown, matches!(c.kind, Kind::New | Kind::Info)));
        match since {
            Some((e, true, _)) if e >= COUNTDOWN => {
                u.card = None;
                if unsaved { u.card(Kind::Waiting, "A change is waiting", "") } else { u.begin() }
            }
            Some((e, _, true)) if e >= Duration::from_secs(8) => u.card = None,
            Some(_) => u.ctx.request_repaint_after(Duration::from_millis(250)),
            None => {}
        }
        if let Some(c) = &u.cover {
            let left = c.until.saturating_duration_since(Instant::now());
            if left.is_zero() { u.cover = None } else { u.ctx.request_repaint_after(left.min(Duration::from_millis(100))) }
        }
        if restart {
            self.leaving_for_update = true;
            self.go(crate::doc::Next::Close);
        }
    }
    /// The last thing before the window closes, when it closes for a new version.
    pub fn leave_for_update(&self) {
        if let Some(u) = self.updates.as_ref().filter(|_| self.leaving_for_update) {
            let of = |p: &Path| p.to_string_lossy().into_owned();
            let args = match &self.doc.path {
                Some(p) => vec![of(p)],
                None if self.doc.board.items().is_empty() => vec![],
                // a board without a file of its own is picked up from its working copy
                None => vec!["--resume".into(), of(&self.doc.store.work())],
            };
            leave_word(&u.home, &args);
        }
    }
    pub fn show_updates(&mut self) {
        if let Some(u) = &mut self.updates {
            u.dot = false;
            u.card = None;
            u.all_changes = false;
            u.ask();
        }
    }
}
