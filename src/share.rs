//! Between the board and other programs: paste, drop, copy and drag out.

use crate::app::App;
use crate::board::{Content, FULL_CROP, Folder, FolderId, Item, ItemId, Media, MediaKind, import_scale, layout_rows};
use crate::doc::Next;
use crate::export::{self, Form, Pick};
use crate::import::{self, Imported};
use crate::ink::{Ink, InkId};
use crate::platform::{self, DropEvent, Incoming, Offer};
use crossbeam_channel::{Receiver, bounded};
use egui::{Pos2, Rect, vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Most things are ready within this; then nobody sees that it happened on the side.
const AT_ONCE: Duration = Duration::from_millis(150);

/// Items on their way to another board, with where to read their media.
#[derive(Clone, Serialize, Deserialize)]
pub struct Bundle {
    #[serde(default)]
    pub folders: Vec<Folder>,
    pub items: Vec<Item>,
    #[serde(default)]
    pub inks: Vec<(InkId, Ink)>,
    pub media: Vec<(Media, PathBuf)>,
}

pub struct OwnCopy {
    stamp: u64,
    bundle: Bundle,
}

/// What a copy became: what goes on the clipboard, and what could not come along.
pub type Copied = Result<(Offer, Option<Bundle>, Vec<String>), String>;

/// A copy being made. Large pictures take a while.
pub struct Copying {
    result: Receiver<Copied>,
    what: String,
    cut: HashSet<ItemId>,
}

/// Files being made ready for another program while the button is held.
pub struct Outgoing {
    files: Receiver<(Vec<PathBuf>, Vec<String>)>,
}

impl App {
    // ---------- in ----------

    pub fn take_in(&mut self, incoming: Incoming, at: Pos2) {
        if incoming.is_empty() {
            self.say("Nothing to paste");
            return;
        }
        let (send, ctx) = (self.arrived.0.clone(), self.ctx.clone());
        let into = self.landing(at);
        let p = import::start(&self.doc.store, incoming, at, move |mut i| {
            i.into = into;
            let _ = send.send(i);
            ctx.request_repaint();
        });
        self.imports.push(p);
    }

    pub fn place(&mut self, found: Imported) {
        if let Some(b) = found.board {
            if self.doc.board.items().is_empty() {
                self.go(Next::Open(b));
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
        let mut folders = Vec::new();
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
                tie: 0,
                fence: 0,
                ink: 0,
                ink_hidden: false,
            });
        }
        if let Some(text) = found.note {
            // it gets its canvas where it lands, like the files
            let card = self.new_note(crate::notes::Kind::Card, found.at, text);
            items.push(Item { group: 0, ..card });
        }
        if !items.is_empty() {
            log::info!("added {} items", items.len());
            layout_rows(&mut items, found.at);
            // pasted twice in the same place: beside each other, not hidden
            while items.len() == 1 && self.doc.board.items_here().any(|i| (i.centre() - items[0].centre()).length() < 1.0) {
                let c = items[0].centre() + vec2(32.0, 32.0);
                items[0].set_centre(c);
            }
        }
        let copied = !found.items.is_empty();
        if copied {
            let mut came = self.at_place(found.items, found.groups, found.inks, found.at);
            if !found.into.1 {
                self.stick_alone(&mut came.0);
            }
            items.extend(came.0);
            folders = came.1;
        }
        if !items.is_empty() {
            // copied from here and pasted here they keep their size
            let fit = found.into.1 || folders.is_empty() && !copied;
            self.land((found.into.0, fit), found.at, &mut items, &mut folders);
            self.doc.board.arrive(items, folders);
            self.seen_from_here();
            if first {
                self.canvas.fitted = Some(crate::canvas::Fitted::Everything);
                self.canvas.fitted_in = None;
            }
        }
        for n in found.notices {
            self.say(n);
        }
        match found.errors.as_slice() {
            [] => {}
            [one] => self.complain(one.clone()),
            [one, rest @ ..] => self.complain(format!("{one} (and {} more)", rest.len())),
        }
    }

    /// Copied items as new ones around `at`.
    fn at_place(&mut self, mut items: Vec<Item>, folders: Vec<Folder>, inks: Vec<(InkId, Ink)>, at: Pos2) -> (Vec<Item>, Vec<Folder>) {
        self.doc.board.bring_inks(&mut items, inks);
        let (mut items, mut folders) = self.doc.board.renumber(items, folders, false);
        self.doc.board.land(0, false, Some(at), &mut items, &mut folders);
        (items, folders)
    }
    /// A pin that came without its picture belongs to the one it lands on here.
    fn stick_alone(&self, items: &mut [Item]) {
        for i in items.iter_mut().filter(|i| i.is_pin() && i.stands_in().is_none() && i.group == 0) {
            i.group = self.doc.board.at();
            self.doc.board.stick(i);
            if i.stands_in().is_none() {
                i.group = 0;
            }
        }
    }
    /// Where something that comes in at `at` belongs: the folder there, or this canvas.
    fn landing(&self, at: Pos2) -> (FolderId, bool) {
        self.doc.board.folder_at(at).map_or((self.doc.board.at(), false), |f| (f, true))
    }
    fn land(&self, (canvas, fit): (FolderId, bool), at: Pos2, items: &mut [Item], folders: &mut [Folder]) {
        // dropped in a frame it is in that, where it was dropped. A frame does not lie in another
        let fence = self.fence_here(at).filter(|_| canvas == self.doc.board.at() && !items.iter().any(Item::is_fence));
        if let Some(fence) = fence {
            for i in items.iter_mut().filter(|i| i.group == 0) {
                (i.group, i.fence) = (canvas, fence);
            }
            for f in folders.iter_mut().filter(|f| f.parent == 0) {
                (f.parent, f.fence) = (canvas, fence);
            }
            return;
        }
        // the folder can be gone by now
        let there = canvas == 0 || self.doc.board.folder(canvas).is_some();
        self.doc.board.land(if there { canvas } else { 0 }, fit, None, items, folders);
    }
    /// What came to another canvas is not selected: it would be moved or deleted unseen.
    fn seen_from_here(&mut self) {
        let board = &mut self.doc.board;
        let units = board.selected_units();
        board.selection = board.ids_of(&units);
        // in a folder new things find a place of their own, which can be anywhere
        self.canvas.show_all = !units.is_empty() && self.doc.board.at() != 0;
    }

    pub fn receive(&mut self, area: Rect) {
        while let Ok(e) = self.drops.try_recv() {
            let k = self.ctx.pixels_per_point();
            match e {
                DropEvent::Over => self.drop_over = true,
                DropEvent::Left => self.drop_over = false,
                DropEvent::Dropped(incoming, at) => {
                    self.drop_over = false;
                    let at = self.view.to_board(area, Pos2::new(at[0] / k, at[1] / k));
                    self.take_in(incoming, at);
                }
                // out of the window and in again: a move after all
                DropEvent::Returned(at) => {
                    let at = self.view.to_board(area, Pos2::new(at[0] / k, at[1] / k));
                    let from = self.taken_at.or(self.doc.board.selection_bounds().map(|b| b.center()));
                    if let Some(from) = from {
                        self.doc.board.begin();
                        self.begin_aim();
                        self.doc.board.shift_selected(at - from);
                        self.aim_fence(Some(at), false);
                        self.end_fences(true);
                        self.doc.board.commit();
                    }
                }
            }
        }
        // where the window library takes the drop (not Windows)
        let files: Vec<PathBuf> = self.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !files.is_empty() {
            let at = self.pointer_on_board(area);
            self.take_in(Incoming { files, ..Default::default() }, at);
        }
        // one that has finished has already sent what it found
        self.imports.retain(|p| !p.finished.load(Ordering::Acquire));
        while let Ok(i) = self.arrived.1.try_recv() {
            self.place(i);
        }
        if !self.imports.is_empty() {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Where a new thing goes: where the menu for it was opened, else at the pointer.
    pub fn spot_for_new(&mut self, area: Rect) -> Pos2 {
        self.canvas.add_at.take().unwrap_or_else(|| self.pointer_on_board(area))
    }
    /// The pointer when it is over the window, else the middle of the view.
    pub fn pointer_on_board(&self, area: Rect) -> Pos2 {
        let p = self.ctx.pointer_latest_pos().filter(|p| area.contains(*p)).unwrap_or(area.center());
        self.view.to_board(area, p)
    }

    // ---------- out ----------

    fn picks(&self) -> Vec<Pick> {
        let one = |i: &Arc<Item>| {
            let media = self.doc.media(i);
            let at = media.as_ref().map_or(0.0, |m| self.doc.players.position(&m.hash));
            // things in a folder are seen in its tile, for one picture of it all
            let ink = self.doc.board.ink(i).filter(|k| !i.ink_hidden && !k.blank()).map(|k| k.shown().clone());
            Pick { item: i.clone(), seen: self.doc.board.seen(i), media, ink, at }
        };
        self.doc.board.selected().map(one).collect()
    }

    pub fn copy(&mut self, form: Form, cut: bool) {
        self.finish_copy();
        let picks = self.picks();
        let what = match picks.as_slice() {
            [] => return,
            [one] => one.item.title().to_string(),
            [frame, ..] if self.doc.board.selected_fence() == Some(frame.item.id) => frame.item.title().to_string(),
            many => format!("{} items", many.len()),
        };
        // a vector stays a vector and a video a video, so the drawing cannot be part of the file
        let bare = |p: &Pick| p.ink.is_some() && p.media.as_ref().is_some_and(|m| m.kind != MediaKind::Image);
        let what = match form {
            Form::Plain => format!("{what} without the drawing"),
            Form::Ink => format!("only the drawing on {what}"),
            Form::All | Form::File if picks.iter().any(bare) => format!("{what}. Other programs get it without the drawing"),
            Form::All if picks.len() == 1 && picks[0].media.is_some() && picks[0].ink.is_some() => format!("{what} with the drawing"),
            _ => what,
        };
        let (send, result) = bounded(1);
        let (store, ctx) = (self.doc.store.clone(), self.ctx.clone());
        let folders = self.doc.board.selected_folders();
        let inks = self.doc.board.inks_of(picks.iter().map(|p| &*p.item));
        // what stands in the pictures comes along to another board, but is nothing for other programs
        let pins = self.doc.board.pins_in(&picks.iter().map(|p| p.item.id).collect());
        let ids = if cut { picks.iter().map(|p| p.item.id).collect() } else { HashSet::new() };
        std::thread::spawn(move || {
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| export::copy(&store, &picks, pins, folders, inks, form)))
                .unwrap_or_else(|_| Err("it can't be read".into()));
            let _ = send.send(made);
            ctx.request_repaint();
        });
        match result.recv_timeout(AT_ONCE) {
            Ok(r) => self.copied(r, &what, &ids),
            Err(_) => self.copying = Some(Copying { result, what, cut: ids }),
        }
    }
    pub fn watch_copy(&mut self) {
        if let Some(c) = &self.copying
            && let Ok(r) = c.result.try_recv()
            && let Some(c) = self.copying.take()
        {
            self.copied(r, &c.what, &c.cut);
        }
    }
    /// Wait for a copy that is still being made.
    pub fn finish_copy(&mut self) {
        if let Some(c) = self.copying.take()
            && let Ok(r) = c.result.recv()
        {
            self.copied(r, &c.what, &c.cut);
        }
    }
    fn copied(&mut self, result: Copied, what: &str, cut: &HashSet<ItemId>) {
        let written = result.and_then(|(offer, bundle, missing)| platform::clipboard_write(&offer).map(|()| (bundle, missing)));
        match written {
            Ok((bundle, missing)) => {
                self.own_copy = bundle.map(|bundle| OwnCopy { stamp: platform::clipboard_stamp(), bundle });
                if let Some(first) = missing.first() {
                    self.complain(format!("Copied without {first}"));
                } else {
                    self.say(format!("Copied {what}"));
                }
                // cut takes away only what really came along
                if !cut.is_empty() && missing.is_empty() {
                    self.settle_gesture(true);
                    self.doc.board.edit(|items| items.retain(|i| !cut.contains(&i.id)));
                    self.doc.board.selection.retain(|i| !cut.contains(i));
                }
            }
            Err(e) => self.complain(format!("Not copied: {e}")),
        }
    }

    pub fn paste(&mut self, area: Rect) {
        self.finish_copy();
        let at = self.pointer_on_board(area);
        let mut incoming = None;
        let bundle = match &self.own_copy {
            Some(c) if c.stamp == platform::clipboard_stamp() => Some(c.bundle.clone()),
            _ => {
                let mut i = platform::clipboard_read();
                // from another window of this app
                let own = i.own.take().and_then(|b| serde_json::from_slice(&b).ok());
                incoming = Some(i);
                own
            }
        };
        let Some(bundle) = bundle else {
            self.take_in(incoming.unwrap_or_default(), at);
            return;
        };
        if bundle.media.iter().all(|(m, _)| self.doc.store.media(&m.hash).is_some()) {
            let into = self.landing(at);
            let (mut items, mut folders) = self.at_place(bundle.items, bundle.folders, bundle.inks, at);
            if !into.1 {
                self.stick_alone(&mut items);
            }
            self.land(into, at, &mut items, &mut folders);
            self.doc.board.add(items, folders);
            self.seen_from_here();
            return;
        }
        let (send, ctx) = (self.arrived.0.clone(), self.ctx.clone());
        let into = self.landing(at);
        self.imports.push(import::bring(&self.doc.store, bundle, at, move |mut i| {
            i.into = into;
            let _ = send.send(i);
            ctx.request_repaint();
        }));
    }

    /// The pointer left the window with something in hand: other programs can take it.
    pub fn drag_out(&mut self, from: Option<Pos2>) {
        self.taken_at = from;
        let picks = self.picks();
        if picks.iter().all(|p| p.media.is_none()) {
            return;
        }
        let (send, files) = bounded(1);
        let (store, ctx) = (self.doc.store.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(export::files(&store, &picks));
            ctx.request_repaint();
        });
        match files.recv_timeout(AT_ONCE) {
            Ok(f) => self.hand_over(f),
            Err(_) => self.outgoing = Some(Outgoing { files }),
        }
    }
    pub fn watch_out(&mut self) {
        let Some(o) = &self.outgoing else { return };
        let Ok(files) = o.files.try_recv() else { return };
        self.outgoing = None;
        if self.ctx.input(|i| i.pointer.primary_down()) {
            self.hand_over(files);
        } else {
            self.say("Ready. Drag it out again");
        }
    }
    fn hand_over(&mut self, (files, errors): (Vec<PathBuf>, Vec<String>)) {
        for e in errors {
            self.complain(e);
        }
        self.release_pointer = true;
        if files.is_empty() {
            return;
        }
        log::info!("dragging out {} files", files.len());
        match self.desktop.drag_out(&files) {
            Ok(taken) => log::info!("{}", if taken { "the other program took them" } else { "nobody took them" }),
            Err(e) => self.complain(e),
        }
        self.ctx.request_repaint();
    }
}
