//! The app: one window, one board. What each action does. Drawing is in draw.rs and chrome.rs.

use crate::board::{FULL_CROP, FolderId, Item, ItemId, Media, MediaKind, import_scale, union};
use crate::camera::{Camera, View};
use crate::canvas::{Canvas, Fitted, Gesture};
use crate::chrome::Chrome;
use crate::doc::{Doc, Next};
use crate::export::Form;
use crate::folderview::Inside;
use crate::gpu::Gpu;
use crate::import::{Imported, Progress};
use crate::ink::pen::{Pen, Tool};
use crate::keymap::{Action, Keymap};
use crate::palette::HELD_AT;
use crate::panel::Panel;
use crate::platform::{self, Desktop, DropEvent, Incoming};
use crate::prefs::Prefs;
use crate::seethrough::SeeThrough;
use crate::share::{Copying, Outgoing, OwnCopy};
use crate::store::{self, Recovered, Store};
use crate::theme::{self, Tokens};
use crate::transform::{Kind, Transform};
use crate::update::Updates;
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Context, Pos2, Rect, ViewportCommand, WindowLevel, vec2};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// Only some of the board is shown.
pub struct Solo {
    pub items: HashSet<ItemId>,
    /// What came after it began belongs to it too.
    from: ItemId,
    /// The view to go back to.
    view: Camera,
    fitted: Option<Fitted>,
    /// The canvas it began on.
    pub at: FolderId,
}

pub struct Toast {
    pub text: String,
    pub until: f64,
    pub bad: bool,
    /// With a button to undo it, as long as this is the last thing that was done on the board.
    pub undo: Option<u64>,
}

pub struct App {
    pub ctx: Context,
    pub gpu: Arc<Gpu>,
    pub doc: Doc,
    pub view: View,
    pub canvas: Canvas,
    pub pen: Pen,
    pub inside: Inside,
    pub chrome: Chrome,
    pub panel: Panel,
    pub prefs: Prefs,
    pub keymap: Keymap,
    pub desktop: Desktop,
    pub toasts: Vec<Toast>,
    pub imports: Vec<Arc<Progress>>,
    pub left_behind: Vec<Recovered>,
    pub drop_over: bool,
    pub click_through: bool,
    pub performance: bool,
    pub clean: bool,
    pub solo: Option<Solo>,
    was_focused: bool,
    pub drops: Receiver<DropEvent>,
    pub arrived: (Sender<Imported>, Receiver<Imported>),
    /// Boards being written after they were left, with where they go.
    pub closing: Vec<(Option<PathBuf>, std::thread::JoinHandle<()>)>,
    pub next: Option<Next>,
    pub leaving: bool,
    /// What we put on the clipboard ourselves, to paste it back with size and place.
    pub own_copy: Option<OwnCopy>,
    pub copying: Option<Copying>,
    pub outgoing: Option<Outgoing>,
    /// Where on the board the dragged items were taken hold of.
    pub taken_at: Option<Pos2>,
    pub frames: std::collections::VecDeque<f32>,
    last_f: f64,
    /// The canvas we were on then.
    last_f_at: FolderId,
    pub release_pointer: bool,
    pub bench: Option<crate::bench::Bench>,
    /// Tab keys kept from egui.
    pub tabs: Vec<egui::Event>,
    pub see: SeeThrough,
    /// Only in an app that updates itself.
    pub updates: Option<Updates>,
    pub leaving_for_update: bool,
    /// The size of the window in the log, and when it was written there.
    noted_size: (egui::Vec2, f64),
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Vec<PathBuf>, resume: Option<PathBuf>, bench: Option<crate::bench::Bench>) -> Result<Self, String> {
        let ctx = cc.egui_ctx.clone();
        let gpu = Arc::new(Gpu::new(cc.wgpu_render_state.clone().ok_or("No graphics card was found")?));
        crate::report::survive(&gpu.state.device);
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
        let see = SeeThrough::new(&gpu.state);
        let left_behind = store::left_behind();
        store::tidy();
        let wake = ctx.clone();
        let store = Store::create(move || wake.request_repaint())?;
        let mut app = Self {
            doc: Doc::new(&gpu, &ctx, store, Default::default(), None),
            gpu,
            view: View::default(),
            canvas: Canvas::default(),
            pen: Pen::default(),
            inside: Inside::default(),
            chrome: Chrome::default(),
            panel: Panel::default(),
            keymap: Keymap::new(&prefs.keys),
            prefs,
            desktop,
            see,
            toasts: vec![],
            imports: vec![],
            left_behind,
            drop_over: false,
            click_through: false,
            performance: false,
            clean: false,
            solo: None,
            was_focused: true,
            drops,
            arrived: unbounded(),
            closing: vec![],
            next: None,
            leaving: false,
            own_copy: None,
            copying: None,
            outgoing: None,
            taken_at: None,
            frames: Default::default(),
            last_f: -10.0,
            last_f_at: 0,
            release_pointer: false,
            updates: if bench.is_none() { Updates::start(&ctx) } else { None },
            leaving_for_update: false,
            noted_size: (egui::Vec2::ZERO, f64::MIN),
            bench,
            tabs: vec![],
            ctx,
        };
        app.desktop.set_opacity(app.window_opacity());
        if let Some(work) = resume {
            app.resume_from(&work);
        }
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
    /// What was just done on the board, with a button to undo it.
    pub fn say_with_undo(&mut self, text: &str) {
        self.say(text);
        let (until, moment) = (self.time() + 8.0, self.doc.board.moment());
        if let Some(t) = self.toasts.last_mut() {
            (t.until, t.undo) = (until, Some(moment));
        }
    }
    fn toast(&mut self, text: String, bad: bool) {
        let until = self.time() + if bad { 7.0 } else { 1.8 + text.chars().count() as f64 * 0.05 };
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast { text, until, bad, undo: None });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        self.ctx.request_repaint();
    }

    // ---------- actions ----------

    pub fn start(&mut self, kind: Kind, area: Rect) {
        let items = self.doc.board.in_hand();
        self.doc.board.begin();
        match self.following(kind, items, area) {
            Some(t) => self.canvas.gesture = Gesture::Transform(t),
            None => self.doc.board.cancel(),
        }
    }
    /// A transform that follows the pointer without a button.
    pub fn following(&self, kind: Kind, items: Vec<Arc<Item>>, area: Rect) -> Option<Transform> {
        let mut t = Transform::new(kind, true, items, self.doc.board.selection_bounds(), self.pointer_on_board(area), None)?;
        t.waiting = self.ctx.pointer_latest_pos().is_none_or(|p| !area.contains(p));
        Some(t)
    }
    pub fn settle_gesture(&mut self, keep: bool) {
        let writing = self.written_in();
        // a new list or task that is still empty is no step, and moving it neither ends nor removes it
        let open = writing.is_some_and(|l| self.nothing_yet(l));
        match std::mem::take(&mut self.canvas.gesture) {
            Gesture::Pick(d) => self.end_dropper(&d),
            Gesture::Carry { colours, at } if keep => self.place_palette(colours, HELD_AT, at),
            Gesture::Transform(t) if keep => {
                self.lists_changed_width(&t);
                if t.kind == Kind::Move {
                    self.doc.board.raise_notes();
                }
            }
            Gesture::Transform(t) if open => self.doc.board.put(&t.start.iter().map(|(id, i)| (*id, (**i).clone())).collect()),
            _ => {}
        }
        self.canvas.tasks.let_go();
        let day = self.canvas.calendars.let_go();
        self.end_fences(keep);
        let to = self.canvas.drop_to.take();
        if keep {
            if let Some(day) = day {
                self.drop_on_day(day);
            }
            if let Some(to) = to {
                let units = self.doc.board.selected_units();
                self.doc.board.send(&units, to, None);
                if to != self.doc.board.at() {
                    self.doc.board.selection.clear();
                }
            }
        }
        match (keep, open) {
            (_, true) => {}
            (true, _) => self.doc.board.commit(),
            (false, _) => self.doc.board.cancel(),
        }
        if writing.is_some() {
            self.doc.board.begin();
        }
        self.doc.board.let_go();
        self.canvas.gesture = Gesture::None;
        self.canvas.guides.clear();
        self.canvas.label = None;
    }

    pub fn focus(&mut self, area: Rect, everything: bool) {
        if !everything && let Some(f) = self.doc.board.selected_folder() {
            return self.go_in(area, f);
        }
        let one = if everything { None } else { self.doc.board.selection_bounds() };
        let one = self.chosen_note().and_then(|n| self.doc.board.get(n)).filter(|i| one.is_some() && i.is_pin()).map(|i| self.around_pin(i)).or(one);
        self.fit_to(area, one.map_or(Fitted::Everything, Fitted::Part));
        self.canvas.before_focus = None;
    }
    /// One folder out from the canvas `from`, and all of what is there in view. The first F of the two can have
    /// brought us into the folder that is selected.
    fn step_out(&mut self, area: Rect, from: FolderId) {
        let to = self.doc.board.folder(from).map_or(0, |f| f.parent);
        if self.doc.board.at() != to {
            self.go_out(area, to);
        }
        // or the next F would go straight in again
        self.doc.board.select(None, false);
        self.focus(area, true);
    }
    /// Go there, and stay fitted when the window changes size, until the user pans or zooms.
    pub fn fit_to(&mut self, area: Rect, what: Fitted) {
        if let Some(to) = self.camera_for(area, what) {
            let now = self.time();
            self.view.go(to, now);
            self.view.by_hand = false;
            self.canvas.fitted = Some(what);
            self.canvas.fitted_in = Some((area, self.panel_takes(area)));
        }
    }
    pub fn camera_for(&self, area: Rect, what: Fitted) -> Option<Camera> {
        match what {
            Fitted::Everything => Some(self.fit(area, self.shown_bounds()?)),
            Fitted::Part(b) => Some(self.fit(area, b)),
            Fitted::Filling(b) => {
                let free = self.free(area);
                let mut to = View::fill(free, b);
                to.centre -= (free.center() - area.center()) / to.zoom;
                Some(to)
            }
        }
    }
    pub fn shown_bounds(&self) -> Option<Rect> {
        if self.solo.is_none() {
            return self.doc.board.bounds();
        }
        let board = &self.doc.board;
        union(board.on(board.at()).iter().filter(|u| self.unit_shown(**u)).filter_map(|u| board.place_of(*u)))
    }
    /// What the media panel leaves for the pictures.
    pub fn free(&self, area: Rect) -> Rect {
        self.free_in(area, self.doc.board.at() != 0)
    }
    /// The same, on the canvas in a folder: there the path is at the top.
    fn free_in(&self, area: Rect, folder: bool) -> Rect {
        let top = if folder && !self.clean { theme::CONTROL + theme::S1 } else { 0.0 };
        // the pen's bar lies over the pictures; what is fitted stays above it
        let low = self.pen.bar.map_or(0.0, |b| area.max.y - b.min.y).min(area.height() * 0.3);
        Rect::from_min_max(area.min + vec2(0.0, top.min(area.height() * 0.2)), egui::pos2(area.max.x - self.panel_takes(area), area.max.y - low))
    }
    /// `b` as large as it can be in what the media panel leaves free.
    pub fn fit(&self, area: Rect, b: Rect) -> Camera {
        self.fit_on(self.doc.board.at(), area, b)
    }
    /// The same on another canvas.
    pub fn fit_on(&self, canvas: FolderId, area: Rect, b: Rect) -> Camera {
        let free = self.free_in(area, canvas != 0);
        let mut to = View::fit(free, b);
        to.zoom = to.zoom.min(self.as_piles(canvas, area, b));
        to.centre -= (free.center() - area.center()) / to.zoom;
        to
    }

    pub fn why_not(&self, a: Action) -> bool {
        match a {
            Action::AddTask if self.chosen_note().is_some() => true,
            Action::AddTask if self.doc.board.selected_fence().is_some() => true,
            Action::WriteNote => self.chosen_note().is_some(),
            Action::AddTask => self.chosen_list().or(self.chosen_calendar()).is_some(),
            Action::HideDone | Action::ClearDone => self.chosen_list().is_some(),
            Action::Today => self.chosen_calendar().is_some(),
            Action::TakeOut => self.doc.board.can_take_out(),
            Action::SelectInside | Action::DeleteInside => self.doc.board.selected_fence().is_some(),
            _ => !crate::keymap::command(a).selection || !self.doc.board.selection.is_empty(),
        }
    }

    pub fn run(&mut self, a: Action, area: Rect) {
        use Action::*;
        if !self.why_not(a) {
            if a == AddTask {
                return; // Enter is pressed for all sorts of reasons
            }
            self.say("Select something first");
            return;
        }
        self.finish_fence();
        // saving does not interrupt writing
        if !matches!(a, Save | WriteNote) {
            self.finish_note();
        }
        if !matches!(a, Save | AddTask | TaskAbout | Rename) {
            self.finish_tasks();
        }
        if a != Save {
            self.finish_event();
        }
        if self.pen_runs(a) {
            return;
        }
        // the same key again puts the dropper away
        if a == PickColors && matches!(self.canvas.gesture, Gesture::Pick(_)) {
            self.settle_gesture(false);
            return;
        }
        if !matches!(self.canvas.gesture, Gesture::None) && !(a == Crop && matches!(self.canvas.gesture, Gesture::Crop { .. })) {
            self.settle_gesture(true);
        }
        let now = self.time();
        match a {
            New => self.go(Next::New),
            Open => self.ask_open(),
            Save => {
                if !self.save() {
                    self.ask_save();
                }
            }
            SaveAs => self.ask_save(),
            Import => self.ask_files(),
            Undo => {
                if !self.doc.board.undo() {
                    let drawn = self.undo_hint();
                    self.say(if drawn { "Nothing to undo on the board. B, then Ctrl+Z, goes back in the drawing." } else { "Nothing to undo" });
                }
            }
            Redo => {
                if !self.doc.board.redo() {
                    self.say("Nothing to redo");
                }
            }
            Cut => self.copy(Form::All, true),
            Copy => self.copy(Form::All, false),
            CopyImage => self.copy(Form::Image, false),
            CopyPlain => self.copy(Form::Plain, false),
            CopyInk => self.copy(Form::Ink, false),
            CopyFile => self.copy(Form::File, false),
            CopyOutlines => self.copy(Form::Outlines, false),
            Paste => self.paste(area),
            SelectAll => {
                let board = &self.doc.board;
                let all: Vec<_> = board.on(board.at()).iter().copied().filter(|u| self.unit_shown(*u)).collect();
                self.doc.board.selection = board.ids_of(&all);
            }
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
                // also those in folders, which can't be seen from here
                let away = ids.iter().filter(|i| self.doc.board.canvas_of(**i) != self.doc.board.at()).count();
                if away > 0 {
                    self.say(format!("{} vector files selected, {away} of them in other folders", ids.len()));
                }
                self.doc.board.selection = ids;
            }
            Delete => self.doc.board.delete_selected(),
            DeleteInside => self.doc.board.delete_inside(),
            SelectInside => self.doc.board.select_inside(),
            TakeOut => _ = self.doc.board.take_out(),
            Enclose => {
                if !self.doc.board.enclose() {
                    self.say("Select something that is not a frame already");
                }
            }
            AddFence => {
                let zoom = self.view.target().zoom;
                match self.canvas.add_at.take() {
                    // put down by hand: there it lies
                    Some(at) => self.doc.board.add_fence_in(crate::fence::new_at(at, zoom)),
                    None => self.doc.board.add_fence(self.pointer_on_board(area), crate::fence::new_at(Pos2::ZERO, zoom).size()),
                };
            }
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
            Group | Fold | Ungroup => {
                let board = &mut self.doc.board;
                let done = match a {
                    Group => board.tie(),
                    Fold => board.fold(),
                    _ => board.untie() || board.unfold_selected(),
                };
                if a == Fold
                    && done
                    && let Some(tile) = self.doc.board.selection_bounds()
                    && self.as_piles(self.doc.board.at(), area, tile) < self.view.target().zoom
                {
                    self.fit_to(area, Fitted::Part(tile));
                }
                if !done {
                    self.say(match a {
                        Group => "Select two or more things that are not a group already",
                        Fold => "That is a folder already",
                        _ => "Select a group or a folder first",
                    });
                }
            }
            OpenFolder => match self.doc.board.selected_folder() {
                Some(f) => self.go_in(area, f),
                None => self.say("Select one folder first"),
            },
            // the view stays: Focus is for who wants to see it all
            MoveOut => self.move_out(),
            Arrange => self.doc.board.arrange(),
            SameHeight => self.doc.board.same_height(),
            Front => self.doc.board.reorder_selected(true),
            Back => self.doc.board.reorder_selected(false),
            Note | AddSticky | AddText | AddPin => {
                let at = self.spot_for_new(area);
                if let Some(kind) = crate::notes::kind_of(a) {
                    self.add_note(area, kind, at);
                }
            }
            AddMenu => self.chrome.ask_add(self.ctx.pointer_latest_pos().filter(|p| area.contains(*p)).unwrap_or(area.center())),
            // Enter goes on with whatever is selected
            WriteNote | AddTask if self.chosen_note().is_some() => {
                if let Some(id) = self.chosen_note() {
                    self.write_note(area, id, crate::tasks::Caret::End);
                }
            }
            WriteNote => {}
            AddTask if let Some(f) = self.doc.board.selected_fence() => self.write_fence(f),
            Draw => self.hold(Tool::Pen),
            Erase => self.hold(Tool::Eraser),
            HideInk => {
                let ids: HashSet<ItemId> = self.drawn_selected().into_iter().filter(|i| self.doc.board.get(*i).is_some_and(|i| !i.is_drawing())).collect();
                if ids.is_empty() {
                    self.say("Nothing is drawn on it");
                }
                let hide = self.doc.board.selected().any(|i| ids.contains(&i.id) && !i.ink_hidden);
                self.doc.board.edit_items(&ids, |i| i.ink_hidden = hide);
            }
            ClearInk => {
                let ids = self.drawn_selected();
                if ids.is_empty() {
                    self.say("Nothing is drawn on it");
                }
                for id in ids {
                    self.clear_drawing(id);
                }
            }
            WipeKeep | WipeAll => match self.doc.board.selected().filter(|i| i.ink != 0).map(|i| i.id).collect::<Vec<_>>()[..] {
                [one] => self.wipe(one, a == WipeKeep),
                [] => self.say("Nothing is drawn on it"),
                _ => self.say("Select one drawing"),
            },
            AddCalendar | EventAbout | WriteEvent | RemoveEvent | Today => self.run_calendar(a, area),
            AddTask | GoToPicture | UnlinkPicture if self.chosen_calendar().is_some() => self.run_calendar(a, area),
            AddTaskList | AddTask | TaskAbout | TickTask | GoToPicture | UnlinkPicture | RemoveTask | HideDone | ClearDone => self.run_task(a, area),
            PickColors => self.start_dropper(),
            RemoveColor => self.remove_colour(),
            Rename => {
                // of the list that is written in: go on with its name
                if self.chosen_list().is_none() {
                    self.finish_tasks();
                }
                if let Some(f) = self.doc.board.selected_folder() {
                    self.ask_folder_name(f);
                } else if let Some(fence) = self.doc.board.selected_fence() {
                    self.write_fence(fence);
                } else if let Some(list) = self.chosen_list() {
                    self.write_task(area, list, crate::tasks::NAME, crate::tasks::Caret::End);
                } else if let Some(note) = self.chosen_note() {
                    self.write_note(area, note, crate::tasks::Caret::End);
                } else if let Some(calendar) = self.chosen_calendar() {
                    self.write_event(area, calendar, crate::calendar::NAME, crate::tasks::Caret::End);
                } else {
                    let one = self.doc.board.selected().next().map(|i| i.name.clone()).unwrap_or_default();
                    self.chrome.ask_name(one);
                }
            }
            Focus => {
                if now - self.last_f < 0.35 {
                    self.last_f = -10.0;
                    self.step_out(area, self.last_f_at);
                } else {
                    (self.last_f, self.last_f_at) = (now, self.doc.board.at());
                    self.focus(area, false);
                }
            }
            FrameAll => self.step_out(area, self.doc.board.at()),
            Zoom1 | Zoom2 | Zoom4 | Zoom8 => {
                let n = match a {
                    Zoom1 => 1.0,
                    Zoom2 => 2.0,
                    Zoom4 => 4.0,
                    _ => 8.0,
                };
                // 100% = one pixel of the picture on one pixel of the screen
                let of = self.doc.board.selected().find(|i| !i.is_fence()).map(|i| i.sx.abs()).filter(|s| *s > 0.0).unwrap_or(1.0);
                let at = match self.doc.board.selection_bounds() {
                    Some(b) => self.view.to_screen(area, b.center()),
                    None => self.ctx.pointer_latest_pos().filter(|p| area.contains(*p)).unwrap_or(area.center()),
                };
                self.view.zoom_to(area, at, n / of / self.ctx.pixels_per_point(), Some((now, theme::FRAME_TIME)));
            }
            Solo => {
                // a pin is nothing to look at without its picture
                let picked: HashSet<ItemId> = self.doc.board.selected().filter_map(|i| if i.is_pin() { i.stands_in() } else { Some(i.id) }).collect();
                match &mut self.solo {
                    // something else than all of it: only that
                    Some(s) if !picked.is_empty() && picked != s.items => {
                        s.items = picked;
                        s.from = self.doc.board.next();
                        self.focus(area, true);
                    }
                    Some(_) => self.end_solo(),
                    None if picked.is_empty() => self.say("Select something first"),
                    None => {
                        self.solo = Some(self::Solo { items: picked, from: self.doc.board.next(), view: self.view.target(), fitted: self.canvas.fitted, at: self.doc.board.at() });
                        self.focus(area, true);
                    }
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
                let videos: Vec<Arc<Media>> = self.doc.board.selected().filter_map(|i| self.doc.media(i)).filter(|m| m.fps > 0.0).collect();
                if videos.is_empty() {
                    self.next_item(area, a == FrameOn);
                }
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
                self.doc.board.shift_selected(d);
            }
            Search => self.chrome.ask_search(),
            Opacity => self.chrome.ask_opacity(area.right_top()),
            CleanView => self.clean = !self.clean,
            FitWindow => {
                if let Some(b) = self.doc.board.selection_bounds() {
                    // as large as it looks now, and no larger than fits on the screen
                    let screen = self.ctx.input(|i| i.viewport().monitor_size).unwrap_or(vec2(1920.0, 1080.0)) * 0.9;
                    let want = b.size() * self.view.target().zoom;
                    let k = (screen.x / want.x).min(screen.y / want.y).min(1.0).max(160.0 / want.x).max(120.0 / want.y);
                    // the media panel goes beside the picture
                    let beside = self.panel_takes(Rect::from_min_size(area.min, want * k));
                    self.ctx.send_viewport_cmd(ViewportCommand::InnerSize(want * k + vec2(beside, 0.0)));
                    self.fit_to(area, Fitted::Filling(b));
                }
            }
            Relink => {
                let lost = self.doc.board.selected().filter_map(|i| self.doc.media(i)).find(|m| self.doc.store.missing(m));
                match lost {
                    Some(m) => self.ask_lost(&m),
                    None => self.say("Nothing is missing"),
                }
            }
            Panel => self.toggle_panel(area),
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
                    match self.doc.store.give(&m.hash) {
                        Ok(p) => platform::reveal(&p),
                        Err(e) => self.complain(e),
                    }
                }
            }
            OpenLink => {
                let link = self.doc.board.selected().find_map(|i| self.link_of(i));
                match link {
                    Some(l) => self.ctx.open_url(egui::OpenUrl::new_tab(l)),
                    None => self.say("This did not come from a link"),
                }
            }
            Updates => {
                if self.updates.is_some() {
                    self.show_updates();
                    self.chrome.ask_updates(area.right_top() + vec2(-crate::theme::S2, crate::theme::S2));
                } else {
                    self.say("This copy does not update itself");
                }
            }
            Performance => self.performance = !self.performance,
        }
        self.ctx.request_repaint();
    }

    /// Where on the web it came from.
    pub fn link_of(&self, item: &Item) -> Option<String> {
        let link = match &item.content {
            crate::board::Content::Media(_) => self.doc.media(item)?.url.clone(),
            _ => item.words()?.split_whitespace().find(|w| w.starts_with("http")).map(str::to_string),
        };
        link.filter(|l| l.starts_with("https://") || l.starts_with("http://"))
    }

    /// The selected things that something shows on now.
    pub fn drawn_selected(&self) -> Vec<ItemId> {
        let board = &self.doc.board;
        board.selected().filter(|i| board.ink(i).is_some_and(|k| !k.blank())).map(|i| i.id).collect()
    }
    pub fn shown(&self, id: ItemId) -> bool {
        let seen = |id: ItemId| self.solo.as_ref().is_none_or(|s| s.items.contains(&id) || id >= s.from);
        // a pin is seen with its picture, and also when it was made now
        seen(id) || self.doc.board.get(id).and_then(Item::stands_in).is_some_and(seen)
    }
    pub fn end_solo(&mut self) {
        if let Some(s) = self.solo.take() {
            if s.at != self.doc.board.at() {
                return;
            }
            let now = self.time();
            // the window may have changed size since
            let fit = s.fitted.zip(self.canvas.fitted_in).and_then(|(what, (area, _))| self.camera_for(area, what));
            self.view.go(fit.unwrap_or(s.view), now);
            self.canvas.fitted = s.fitted;
        }
    }
    /// Solo with nothing left in it would look like a lost board.
    fn watch_solo(&mut self) {
        if self.solo.is_some() && !self.doc.board.items().iter().any(|i| self.shown(i.id)) || self.solo.as_ref().is_some_and(|s| s.at != 0 && self.doc.board.folder(s.at).is_none())
        {
            self.end_solo();
        }
    }
    /// One picture after the other, in reading order.
    fn next_item(&mut self, area: Rect, on: bool) {
        // with one item alone on screen the next one takes its place
        let alone = self.solo.as_ref().is_some_and(|s| s.items.len() == 1);
        let order = self.doc.board.reading_order(|i| !i.is_pin() && !i.is_fence() && (alone || self.shown(i.id)) && i.group == self.doc.board.at());
        if order.is_empty() {
            return;
        }
        let at = order.iter().position(|i| self.doc.board.is_selected(i.id));
        let to = match (at, on) {
            (Some(n), true) => (n + 1) % order.len(),
            (Some(n), false) => (n + order.len() - 1) % order.len(),
            (None, true) => 0,
            (None, false) => order.len() - 1,
        };
        let id = order[to].id;
        self.doc.board.selection = [id].into();
        if alone && let Some(s) = &mut self.solo {
            s.items = [id].into();
            s.from = ItemId::MAX;
        }
        self.focus(area, false);
    }

    pub fn apply_on_top(&self) {
        self.ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.prefs.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }));
    }

    /// So that the log tells how large the window was when something went wrong.
    fn note_size(&mut self, area: Rect) {
        let (now, scale) = (self.time(), self.ctx.pixels_per_point());
        if area.size() != self.noted_size.0 && now - self.noted_size.1 > 0.25 {
            self.noted_size = (area.size(), now);
            log::info!("window {:.0} x {:.0} at {scale}", area.width() * scale, area.height() * scale);
        }
    }

    fn watch_focus(&mut self) {
        let focused = self.ctx.input(|i| i.viewport().focused.unwrap_or(true));
        // as in Create: what follows the pointer is let go when another program takes over
        if self.was_focused && !focused && self.bench.is_none() {
            self.pen_let_go();
            match &self.canvas.gesture {
                Gesture::Transform(t) => {
                    let modal = t.modal;
                    self.settle_gesture(!modal);
                }
                Gesture::Pick(_) | Gesture::Event => self.settle_gesture(false),
                // a new palette waits on the pointer
                Gesture::None | Gesture::Crop { .. } | Gesture::Carry { .. } | Gesture::Place(_) => {}
                _ => {
                    self.canvas.gesture = Gesture::None;
                    self.canvas.tasks.let_go();
                }
            }
        }
        if self.click_through && focused && !self.was_focused {
            self.click_through = false;
            self.ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(false));
            self.apply_on_top();
            self.desktop.set_opacity(self.window_opacity());
        }
        if focused && !self.was_focused {
            self.say_hello();
        }
        self.was_focused = focused;
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        raw.events.extend(self.bench.as_mut().and_then(|b| b.events.pop_front()));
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

    /// Also runs while the window is minimised.
    fn logic(&mut self, _: &Context, _: &mut eframe::Frame) {
        self.keep_saved();
        self.watch_closing();
        self.watch_leaving();
        self.watch_updates();
        self.desktop.keep_opacity(self.window_opacity());
        if self.see.works() {
            self.desktop.clear_behind();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let began = Instant::now();
        let area = ui.max_rect();
        self.note_size(area);
        self.watch_focus();
        self.receive(area);
        self.watch_copy();
        self.watch_out();
        self.watch_solo();
        self.doc.pictures.begin();
        self.doc.drawings.begin();
        // stays until it is taken away, unlike the icon
        self.ctx.set_cursor_image(None);
        self.canvas_ui(ui, area);
        self.chrome_ui(ui, area);
        self.fade_all(area);
        self.doc.pictures.end();
        let zoom = self.view.target().zoom;
        self.doc.players.end(zoom);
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
        // what is faded must not get a solid edge from a pixel the board does not reach
        if self.prefs.opacity < 0.999 { [0.0; 4] } else { self.tokens().bg.to_normalized_gamma_f32() }
    }

    fn on_exit(&mut self) {
        self.leave_for_update();
        self.shut_for_good();
        crate::report::goodbye();
    }
}
