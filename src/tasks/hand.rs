//! What the mouse and the menu do with task lists.
//!
//! A list that is not selected on its own can only be ticked. Everything else needs it to be selected first, so a list
//! is moved around like anything else on the board without changing what is in it.

use super::card::{Card, LEAST_WIDE, MOST_WIDE, WIDE};
use super::write::{Caret, Writing};
use super::{Link, NAME, Spot, Task, TaskId, Tasks};
use crate::app::App;
use crate::board::{Content, FULL_CROP, GAP, Item, ItemId, Unit};
use crate::canvas::Gesture;
use crate::keymap::Action;
use crate::notes::Kind;
use crate::theme::{self, Tokens};
use egui::{CursorIcon, Painter, PointerButton, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use std::collections::HashMap;
use std::sync::Arc;

/// One that was just ticked is seen a moment before it hides, in seconds.
const LINGER: f64 = 0.7;

/// What is going on with the lists.
#[derive(Default)]
pub struct Hand {
    pub writing: Option<Writing>,
    /// The list used last.
    lately: Option<ItemId>,
    /// The task the menu was opened on.
    menu: Option<(ItemId, TaskId)>,
    pointed: Option<(ItemId, Spot)>,
    /// The task that is being dragged.
    lifted: Option<(ItemId, TaskId)>,
    /// Where it goes: this list, above this task or at the end.
    slot: Option<(ItemId, Option<TaskId>)>,
    /// The picture that is aimed at or pointed out.
    aim: Option<ItemId>,
    /// Ticked and not hidden yet, and until when.
    linger: HashMap<(ItemId, TaskId), f64>,
    /// The lists as they were when their height was last worked out, and how many things there were then.
    measured: (HashMap<ItemId, Arc<Item>>, usize),
}

impl Hand {
    pub fn writes(&self, list: ItemId) -> bool {
        self.writing.as_ref().is_some_and(|w| w.list == list)
    }
    pub fn written(&self, list: ItemId) -> Option<TaskId> {
        self.writing.as_ref().filter(|w| w.list == list).map(|w| w.task)
    }
    pub fn lines_of(&self, list: ItemId, task: TaskId) -> usize {
        self.writing.as_ref().filter(|w| w.list == list && w.task == task).map_or(1, |w| w.lines)
    }
    /// It is seen also when those that are done are not.
    pub fn keeps(&self, list: ItemId, task: TaskId) -> bool {
        self.written(list) == Some(task) || self.linger.contains_key(&(list, task))
    }
    pub fn pointed(&self, list: ItemId) -> Option<Spot> {
        self.pointed.filter(|p| p.0 == list).map(|p| p.1)
    }
    /// The pointer is on something in a list that is pressed.
    pub fn on_control(&self) -> bool {
        self.pointed.is_some_and(|p| p.1.control())
    }
    pub fn lifted(&self, list: ItemId, tasks: &Tasks) -> Vec<TaskId> {
        let Some(n) = self.lifted.filter(|l| l.0 == list).and_then(|l| tasks.at(l.1)) else { return vec![] };
        tasks.tasks[n..tasks.subs(n).end].iter().map(|t| t.id).collect()
    }
    pub fn slot(&self, list: ItemId) -> Option<Option<TaskId>> {
        self.slot.filter(|s| s.0 == list).map(|s| s.1)
    }
    pub fn used(&mut self, list: ItemId) {
        self.lately = Some(list);
    }
    /// Work out the heights again, also of what did not change.
    pub fn remeasure(&mut self) {
        self.measured.0.clear();
    }
    pub fn let_go(&mut self) {
        (self.lifted, self.slot, self.aim) = (None, None, None);
    }
}

impl App {
    /// Selected on its own, or with nothing but what it is grouped with: only then what is in it can be changed.
    pub fn chosen(&self, id: ItemId) -> bool {
        let board = &self.doc.board;
        // one that is seen in its folder from outside is selected with the folder
        let here = board.get(id).is_some_and(|i| i.group == board.at());
        here && board.is_selected(id) && (board.selection.len() == 1 || board.with_group([id].into()) == board.selection)
    }
    pub fn chosen_list(&self) -> Option<ItemId> {
        self.chosen_card(|i| i.list().is_some())
    }
    /// The only one of its kind that is selected.
    pub fn chosen_card(&self, kind: impl Fn(&Item) -> bool) -> Option<ItemId> {
        let mut cards = self.doc.board.selected().filter(|i| kind(i));
        let one = cards.next()?.id;
        (cards.next().is_none() && self.chosen(one)).then_some(one)
    }
    /// What lies there on a list, and the list. Far away a list is only a thing on the board.
    fn list_at(&self, area: Rect, p: Pos2) -> Option<(&Item, Card, Pos2)> {
        let Some(Unit::Item(id)) = self.under(area, p) else { return None };
        let item = self.doc.board.get(id)?;
        let list = item.list()?;
        let face = self.face(area, item);
        (!face.far()).then(|| (item, self.card(item, list), face.on_card(p)))
    }
    /// What a press there would do something with.
    pub fn task_spot(&self, area: Rect, p: Pos2) -> Option<(ItemId, Spot)> {
        let (item, card, at) = self.list_at(area, p)?;
        let spot = card.spot(at);
        let usable = matches!(spot, Spot::Tick(_)) || self.chosen(item.id);
        Some((item.id, if usable { spot } else { Spot::Card }))
    }
    /// The card that is written in lies upright, whatever its frame is.
    pub fn writes_at(&self, area: Rect, p: Pos2) -> Option<ItemId> {
        let item = self.doc.board.get(self.written_in()?)?;
        let at = self.face(area, item).on_card(p);
        Rect::from_min_size(Pos2::ZERO, vec2(item.w, item.h)).contains(at).then_some(item.id)
    }

    /// Each frame, before anything is drawn.
    pub fn watch_tasks(&mut self, area: Rect, over: bool) {
        let now = self.time();
        let before = self.canvas.tasks.linger.len();
        self.canvas.tasks.linger.retain(|_, until| *until > now);
        if self.canvas.tasks.linger.len() < before {
            self.canvas.tasks.remeasure();
        }
        if let Some(next) = self.canvas.tasks.linger.values().copied().reduce(f64::min) {
            self.ctx.request_repaint_after_secs((next - now) as f32);
        }
        self.fit_lists();
        if self.canvas.tasks.lifted.is_some() {
            self.canvas.tasks.pointed = None;
            return;
        }
        let still = over && matches!(self.canvas.gesture, Gesture::None) && !self.ctx.input(|i| i.pointer.button_down(PointerButton::Primary));
        let at = self.ctx.pointer_latest_pos().filter(|_| still).and_then(|p| self.task_spot(area, p));
        self.canvas.tasks.pointed = at;
        self.canvas.tasks.aim = None;
        let Some((id, spot)) = at else { return };
        match spot {
            Spot::Dots(_) => self.ctx.set_cursor_icon(CursorIcon::Grab),
            Spot::Text(_) | Spot::Name if self.ctx.pointer_latest_pos().is_some_and(|p| self.grip(area, p).is_none()) => self.ctx.set_cursor_icon(CursorIcon::Text),
            Spot::Picture(t) => self.canvas.tasks.aim = self.link(id, t).map(|p| p.0),
            _ => {}
        }
    }
    /// Lists and notes are as large as what is in them.
    pub fn fit_lists(&mut self) {
        let things = self.doc.board.items().len();
        if self.canvas.tasks.measured.1 != things {
            // a picture that is gone or came back changes the room for the text
            self.canvas.tasks.remeasure();
            self.canvas.tasks.measured.1 = things;
        }
        let fits = |i: &&Arc<Item>| i.grows() || matches!(i.note(), Some(Kind::Text | Kind::Sticky));
        let lists: Vec<Arc<Item>> = self.doc.board.items().iter().filter(fits).cloned().collect();
        self.canvas.tasks.measured.0.retain(|id, _| lists.iter().any(|l| l.id == *id));
        let (follow, saved) = (!self.canvas.moving(), !self.doc.unsaved());
        for item in lists {
            if self.canvas.tasks.measured.0.get(&item.id).is_some_and(|m| Arc::ptr_eq(m, &item)) {
                continue;
            }
            let Some(size) = self.card_size(&item) else { continue };
            let follow = follow && (item.calendar().is_none() || self.canvas.calendars.same_page(item.id));
            if (size - vec2(item.w, item.h)).abs().max_elem() > 0.5 {
                self.doc.board.fit_size(item.id, size, follow, self.writes_in(item.id));
            }
            if let Some(now) = self.doc.board.items().iter().find(|i| i.id == item.id) {
                self.canvas.tasks.measured.0.insert(item.id, now.clone());
            }
        }
        // a board that was made by an older version is not changed because the letters are others now, and looking at
        // another month is nothing to save
        if saved {
            self.doc.saved = self.doc.board.revision;
        }
    }

    /// How large a card is, from what is in it. None = that is up to the owner.
    pub fn card_size(&self, item: &Item) -> Option<egui::Vec2> {
        match &item.content {
            Content::Tasks(l) => Some(self.card(item, l).size),
            Content::Calendar(c) => Some(self.month_card(item, c).size),
            _ => self.look(item).map(|l| l.size),
        }
    }
    /// While one is made wider nothing makes room for it. That happens when it is let go.
    pub fn lists_changed_width(&mut self, t: &crate::transform::Transform) {
        for i in t.start.values().filter(|i| i.grows()) {
            if self.doc.board.get(i.id).is_some_and(|n| n.w != i.w) {
                self.doc.board.fit_height(i.id, i.h, false, false);
            }
        }
        self.fit_lists();
    }

    // ---------- the mouse ----------

    /// A click on a list. False = it was for the list as a thing on the board.
    pub fn click_task(&mut self, area: Rect, (id, spot): (ItemId, Spot), p: Pos2) -> bool {
        match spot {
            Spot::Tick(t) => self.tick(id, t),
            Spot::Text(t) => self.write_task(area, id, t, Caret::Point(p)),
            Spot::Name => self.write_task(area, id, NAME, Caret::Point(p)),
            Spot::Add => self.add_task(area, id, None),
            Spot::Hidden => self.hide_done(id),
            Spot::Picture(t) => self.go_to_picture_of(area, id, t),
            Spot::Dots(_) => {}
            Spot::Card => return false,
        }
        true
    }
    /// A drag that starts there takes the task and not the list.
    pub fn lift_task(&mut self, (id, spot): (ItemId, Spot)) -> bool {
        let Spot::Dots(task) = spot else { return false };
        self.finish_tasks();
        if self.doc.board.get(id).and_then(Item::list).is_none_or(|l| l.get(task).is_none()) {
            return true; // there was nothing in it, and it is gone
        }
        self.canvas.tasks.lifted = Some((id, task));
        self.canvas.gesture = Gesture::Task;
        true
    }
    /// The task follows the pointer: into a list, or onto the picture it is about.
    pub fn aim_task(&mut self, area: Rect, p: Pos2) {
        self.ctx.set_cursor_icon(CursorIcon::Grabbing);
        let slot = self.list_at(area, p).map(|(item, card, at)| (item.id, card.slot(at.y)));
        let picture = self.under(area, p).and_then(|u| self.doc.board.get(u.id())).filter(|i| i.media().is_some()).map(|i| i.id);
        (self.canvas.tasks.slot, self.canvas.tasks.aim) = (slot, picture);
    }
    pub fn drop_task(&mut self) {
        let hand = &mut self.canvas.tasks;
        let (lifted, slot, aim) = (hand.lifted, hand.slot, hand.aim);
        hand.let_go();
        let Some((from, task)) = lifted else { return };
        if let Some(link) = aim.and_then(|id| self.link_to(id)) {
            self.doc.board.edit_list(from, |l| {
                if let Some(t) = l.get_mut(task) {
                    t.picture = Some(link);
                }
            });
            self.canvas.tasks.used(from);
            self.say("Linked to the photo");
        } else if let Some((to, before)) = slot {
            let Some(list) = self.doc.board.get(from).and_then(Item::list) else { return };
            let own = list.at(task).map(|n| n..list.subs(n).end).unwrap_or_default();
            if from == to && before.and_then(|b| list.at(b)).is_some_and(|n| own.contains(&n)) {
                return;
            }
            self.doc.board.begin();
            let block = self.doc.board.edit_list(from, |l| l.take(task)).unwrap_or_default();
            self.doc.board.edit_list(to, |l| l.put(block, before));
            self.doc.board.commit();
            self.canvas.tasks.used(to);
        }
    }
    /// What is dragged, at the pointer, and the picture it is about to be linked to.
    pub fn draw_lifted(&self, painter: &Painter, area: Rect, t: &Tokens) {
        let hand = &self.canvas.tasks;
        if let Some(i) = hand.aim {
            self.draw_aim(painter, area, t, i);
        }
        let Some(task) = hand.lifted.and_then(|(list, task)| self.doc.board.get(list)?.list()?.get(task)) else { return };
        let Some(p) = self.canvas.pointer() else { return };
        let g = crate::chrome::elide(painter, &task.text, theme::sans(theme::TEXT_MD), t.text, 260.0);
        let r = Rect::from_min_size(p + vec2(14.0, -14.0), g.size() + vec2(20.0, 10.0));
        painter.rect(r, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, t.border), StrokeKind::Inside);
        painter.galley(r.min + vec2(10.0, 5.0), g, t.text);
    }
    /// A picture that something is linked to, or is about to be.
    pub fn draw_aim(&self, painter: &Painter, area: Rect, t: &Tokens, picture: ItemId) {
        if let Some(i) = Some(picture).filter(|i| self.doc.board.canvas_of(*i) == self.doc.board.at()).and_then(|i| self.doc.board.get(i)) {
            let c = i.corners().map(|c| self.view.to_screen(area, c));
            painter.add(egui::Shape::closed_line(c.to_vec(), Stroke::new(4.0, t.halo)));
            painter.add(egui::Shape::closed_line(c.to_vec(), Stroke::new(2.0, t.accent)));
        }
    }

    // ---------- what can be done ----------

    fn link(&self, list: ItemId, task: TaskId) -> Option<(ItemId, String)> {
        let link = self.doc.board.get(list)?.list()?.get(task)?.picture.as_ref();
        self.picture_of(link).map(|i| (i.id, i.name.clone()))
    }
    pub fn link_to(&self, picture: ItemId) -> Option<Link> {
        Some(Link { item: picture, hash: self.doc.board.get(picture)?.media()?.into() })
    }
    pub fn tick(&mut self, list: ItemId, task: TaskId) {
        self.next_step(list);
        let changed = self.doc.board.edit_list(list, |l| {
            let ids = l.toggle(task);
            ids.into_iter().filter(|i| l.hide && l.get(*i).is_some_and(|t| t.done)).collect::<Vec<_>>()
        });
        let until = self.time() + LINGER;
        self.canvas.tasks.linger.extend(changed.into_iter().flatten().map(|t| ((list, t), until)));
        self.canvas.tasks.used(list);
    }
    /// A list with its corner there.
    pub fn new_list(&mut self, at: Pos2, tasks: Tasks) -> Item {
        self.new_card(at, Content::Tasks(tasks), WIDE)
    }
    /// As large on the screen as any other.
    pub fn new_card(&mut self, at: Pos2, content: Content, wide: f32) -> Item {
        let k = 1.0 / self.view.target().zoom.max(1e-4);
        let (group, fence) = (self.doc.board.at(), self.fence_here(at).unwrap_or(0));
        let id = self.doc.board.new_id();
        let mut item =
            Item { id, content, name: String::new(), x: 0.0, y: 0.0, w: wide, h: 1.0, sx: k, sy: k, rot: 0.0, crop: FULL_CROP, group, tie: 0, fence, ink: 0, ink_hidden: false };
        item.h = self.card_size(&item).map_or(item.h, |s| s.y);
        item.set_centre(at + item.half());
        item
    }
    /// A new list. One writes its name first.
    pub fn add_list(&mut self, area: Rect, at: Pos2) -> ItemId {
        self.finish_tasks();
        let item = self.new_list(at, Tasks::default());
        let id = item.id;
        self.doc.board.begin();
        self.doc.board.add(vec![item], vec![]);
        self.write_task(area, id, NAME, Caret::End);
        id
    }
    /// A new task at the end. One that nobody has written in yet is used first.
    pub fn add_task(&mut self, area: Rect, list: ItemId, picture: Option<Link>) {
        if !self.canvas.tasks.writes(list) {
            self.finish_tasks();
        }
        let blank = self.canvas.tasks.written(list).filter(|t| self.doc.board.get(list).and_then(Item::list).and_then(|l| l.get(*t)).is_some_and(Task::blank));
        if blank.is_none() {
            self.next_step(list);
        }
        self.doc.board.begin();
        let task = self.doc.board.edit_list(list, |l| {
            let id = blank.unwrap_or_else(|| {
                let new = l.fresh(String::new());
                l.tasks.push(new);
                l.tasks.last().map_or(NAME, |t| t.id)
            });
            if let Some(t) = l.get_mut(id).filter(|_| picture.is_some()) {
                t.picture = picture;
            }
            id
        });
        if let Some(task) = task {
            self.write_task(area, list, task, Caret::End);
        }
    }
    /// A task about a picture: in the list that was used last, else the nearest one, else a new one beside it.
    fn task_about(&mut self, area: Rect) {
        let Some(picture) = self.doc.board.selected().find(|i| i.media().is_some()).cloned() else { return };
        let link = self.link_to(picture.id);
        let list = self.nearest(&picture, self.canvas.tasks.lately, |i| i.list().is_some()).unwrap_or_else(|| {
            let b = picture.bounds();
            self.add_list(area, pos2(b.max.x + GAP, b.min.y))
        });
        self.add_task(area, list, link);
    }
    /// The one that was used last, or else the one of this kind that is nearest to the picture.
    pub fn nearest(&self, picture: &Item, last: Option<ItemId>, kind: impl Fn(&Item) -> bool) -> Option<ItemId> {
        let here: Vec<&Arc<Item>> = self.doc.board.items_here().filter(|i| kind(i) && self.shown(i.id)).collect();
        let far = |i: &Item| (i.centre() - picture.centre()).length();
        let nearest = here.iter().min_by(|a, b| far(a).total_cmp(&far(b))).map(|i| i.id);
        last.filter(|l| here.iter().any(|i| i.id == *l)).or(nearest)
    }
    fn go_to_picture_of(&mut self, area: Rect, list: ItemId, task: TaskId) {
        if let Some((id, _)) = self.link(list, task) {
            self.go_to_picture(area, id);
        }
    }
    pub fn go_to_picture(&mut self, area: Rect, id: ItemId) {
        self.finish_writing();
        self.go_to(area, id);
        self.doc.board.select(Some(id), false);
        self.focus(area, false);
        self.say(format!("{} shows everything again", self.keymap.label(Action::FrameAll)));
    }
    fn hide_done(&mut self, list: ItemId) {
        self.finish_tasks();
        self.doc.board.edit_list(list, |l| l.hide = !l.hide);
    }

    /// Remember which task the menu is opened on.
    pub fn menu_on_task(&mut self, area: Rect, p: Pos2) {
        self.canvas.tasks.menu = self.task_spot(area, p).and_then(|(id, s)| Some((id, s.task()?)));
    }
    /// The task the menu is about, as it is now.
    pub fn menu_task(&self) -> Option<(ItemId, &Task)> {
        let (list, task) = self.canvas.tasks.menu.filter(|m| self.chosen(m.0))?;
        Some((list, self.doc.board.get(list)?.list()?.get(task).filter(|t| !t.blank())?))
    }
    pub fn menu_task_has_picture(&self) -> bool {
        self.menu_task().is_some_and(|(_, t)| self.picture_of(t.picture.as_ref()).is_some())
    }
    pub fn run_task(&mut self, a: Action, area: Rect) {
        match a {
            Action::AddTaskList => {
                let at = self.spot_for_new(area);
                self.add_list(area, at);
                return;
            }
            Action::TaskAbout => return self.task_about(area),
            _ => {}
        }
        let Some(list) = self.chosen_list() else { return };
        match a {
            Action::AddTask => return self.add_task(area, list, None),
            Action::HideDone => return self.hide_done(list),
            Action::ClearDone => {
                self.doc.board.edit_list(list, Tasks::clear_done);
                return;
            }
            _ => {}
        }
        let Some(task) = self.menu_task().map(|t| t.1.id) else {
            self.say("Right-click a task in the list");
            return;
        };
        match a {
            Action::TickTask => self.tick(list, task),
            Action::GoToPicture => self.go_to_picture_of(area, list, task),
            Action::UnlinkPicture => {
                self.doc.board.edit_list(list, |l| {
                    if let Some(t) = l.get_mut(task) {
                        t.picture = None;
                    }
                });
            }
            Action::RemoveTask => {
                self.doc.board.edit_list(list, |l| l.take(task));
            }
            _ => {}
        }
        self.canvas.tasks.remeasure();
    }
}

/// How much wider a list can become, or narrower.
pub fn widening(w: f32) -> std::ops::RangeInclusive<f32> {
    LEAST_WIDE.min(w) / w..=MOST_WIDE.max(w) / w
}
