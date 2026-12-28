//! `--check <folder>`: drive the app by itself, measure, take pictures and quit. For tests on machines without a person.

mod small;

use crate::app::App;
use crate::board::{Item, ItemId, MediaKind};
use crate::camera::View;
use crate::keymap::Action;
use crate::notes::Kind;
use crate::platform::{self, Incoming};
use crate::tasks::{Task, Tasks};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, ViewportCommand};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const PALETTE: [crate::palette::Rgb; 3] = [[230, 57, 70], [241, 250, 238], [29, 53, 87]];
/// A key, and then what is written.
const LIST: &[(Option<Key>, &str)] = &[
    (None, " Shoe campaign"),
    (Some(Key::Enter), "Collect references"),
    (Some(Key::Enter), "Shots"),
    (Some(Key::Enter), "Close-up"),
    (Some(Key::Tab), " of the sole"),
    (Some(Key::Enter), "Hero"),
];
const WRITTEN: &str = "Shoe campaign\n- [ ] Collect references\n- [ ] Shots\n  - [ ] Close-up of the sole\n  - [ ] Hero";
/// The pin comes first, while everything is where it was: the view follows what is written.
const NOTES: [(Kind, &str); 4] =
    [(Kind::Pin, "This colour for the logo"), (Kind::Card, "Light\nLow sun from the left, long soft shadows"), (Kind::Sticky, "Ask for the sole"), (Kind::Text, "Autumn")];
fn typed((key, text): &(Option<Key>, &str)) -> Vec<Event> {
    let key = key.map(|key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() });
    key.into_iter().chain(text.chars().map(|c| Event::Text(c.into()))).collect()
}

pub struct Bench {
    out: PathBuf,
    step: usize,
    visits: usize,
    since: Instant,
    started: Instant,
    gaps: Vec<f32>,
    last: Instant,
    report: Vec<String>,
    pictures: Arc<AtomicUsize>,
    asked: usize,
    failed: bool,
    /// What a hand would do, one frame each.
    pub events: std::collections::VecDeque<Event>,
    /// Steps in each drawing before the board was saved.
    steps: Vec<usize>,
    /// How far along the calendar is, the photo that is used in it and where that lies, and what the calendar said.
    pub calendar: usize,
    pub photo: Option<(ItemId, Pos2)>,
    pub written: String,
    /// Frames so far of the check with small windows.
    small: usize,
}

impl Bench {
    pub fn new(out: PathBuf) -> Self {
        let now = Instant::now();
        let _ = std::fs::create_dir_all(&out);
        Self {
            out,
            step: 0,
            visits: 0,
            since: now,
            started: now,
            gaps: vec![],
            last: now,
            report: vec![],
            pictures: Arc::default(),
            asked: 0,
            failed: false,
            events: Default::default(),
            steps: vec![],
            calendar: 0,
            photo: None,
            written: String::new(),
            small: 0,
        }
    }
    fn next(&mut self) {
        self.step += 1;
        self.again();
    }
    /// The time of a step starts now.
    pub fn again(&mut self) {
        self.since = Instant::now();
        self.gaps.clear();
    }
    pub fn say(&mut self, text: String) {
        println!("{text}");
        self.report.push(text);
        let _ = std::fs::write(self.out.join("report.txt"), self.report.join("\n"));
    }
    pub fn expect(&mut self, ok: bool, what: &str) {
        self.failed |= !ok;
        self.say(format!("{}  {what}", if ok { "ok    " } else { "FAILED" }));
    }
    pub fn picture(&mut self, ctx: &egui::Context, name: &str) {
        let (to, done) = (self.out.join(format!("{name}.png")), self.pictures.clone());
        self.asked += 1;
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |i| {
            let _ = image::save_buffer(&to, i.as_raw(), i.resolution()[0] as u32, i.resolution()[1] as u32, image::ExtendedColorType::Rgba8);
            done.fetch_add(1, Ordering::Relaxed);
        })));
    }
    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.events.push_back(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        }
    }
    pub fn drag(&mut self, mut way: impl Iterator<Item = Pos2>, button: PointerButton, modifiers: Modifiers) {
        let Some(mut pos) = way.next() else { return };
        self.events.push_back(Event::PointerMoved(pos));
        self.events.push_back(Event::PointerButton { pos, button, pressed: true, modifiers });
        for p in way {
            pos = p;
            self.events.push_back(Event::PointerMoved(pos));
        }
        self.events.push_back(Event::PointerButton { pos, button, pressed: false, modifiers });
    }
    fn gaps(&mut self) -> String {
        self.gaps.sort_by(f32::total_cmp);
        let g = &self.gaps;
        let at = |q: f32| g.get(((g.len().max(1) - 1) as f32 * q) as usize).copied().unwrap_or(0.0);
        format!("{} frames, middle {:.1} ms, 99% under {:.1} ms, worst {:.1} ms", g.len(), at(0.5), at(0.99), at(1.0))
    }
}

impl App {
    pub fn run_bench(&mut self, area: Rect) {
        let Some(mut b) = self.bench.take() else { return };
        self.ctx.request_repaint();
        let now = Instant::now();
        b.gaps.push((now - b.last).as_secs_f32() * 1000.0);
        b.last = now;
        let t = b.since.elapsed().as_secs_f32();
        let idle = self.imports.is_empty() && self.doc.pictures.stats().waiting == 0;
        if b.started.elapsed().as_secs() > 240 {
            b.expect(false, &format!("step {} finished in time", b.step));
            std::process::exit(1);
        }
        match b.step {
            0 if t > 0.5 && self.imports.is_empty() => {
                let n = self.doc.board.items().len();
                b.say(format!("{} items on the board after {:.2} s", n, b.started.elapsed().as_secs_f32()));
                b.expect(n > 0, "files were taken in");
                b.expect(self.see.works(), "the window can be see-through");
                b.next();
            }
            1 if idle && t > 0.2 => {
                b.say(format!("every picture drawn after {:.2} s", b.started.elapsed().as_secs_f32()));
                let kinds = |k: MediaKind| self.doc.store.all_media().iter().filter(|m| m.kind == k).count();
                b.say(format!(
                    "images {}, animations {}, videos {}, vector {}, other {}",
                    kinds(MediaKind::Image),
                    kinds(MediaKind::Animation),
                    kinds(MediaKind::Video),
                    kinds(MediaKind::Vector),
                    kinds(MediaKind::File)
                ));
                b.expect(
                    self.doc.pictures.failed.is_empty(),
                    &format!("every picture could be read {:?}", self.doc.pictures.failed.values().map(|f| &f.error).collect::<Vec<_>>()),
                );
                b.picture(&self.ctx, "1-all");
                b.next();
            }
            2 if t > 1.5 => {
                b.say(format!("{} playing", self.doc.players.count()));
                b.next();
            }
            // zoom in and out and across for a while
            3 => {
                let all = self.doc.board.bounds().unwrap_or(area);
                let fit = View::fit(area, all);
                let k = (t * 1.3).sin();
                self.view.now.zoom = fit.zoom * 6.0f32.powf(0.5 - 0.5 * (t * 1.7).cos());
                self.view.now.centre = all.center() + all.size() * 0.35 * egui::vec2(k, (t * 0.9).sin());
                if t > 6.0 {
                    let g = b.gaps();
                    let s = self.doc.pictures.stats();
                    b.say(format!("zoom and pan: {g}, of which our own {:.1} ms", self.own_time()));
                    b.say(format!("pictures {} in {} MB", s.textures, s.bytes >> 20));
                    b.picture(&self.ctx, "2-close");
                    b.next();
                }
            }
            // the same with task lists all over the board, and then without them
            4 => {
                let all = self.doc.board.bounds().unwrap_or(area);
                if b.gaps.len() < 3 && self.lists().is_empty() {
                    self.view.set(View::fit(area, all));
                    let lists = (0..20).map(|n| self.full_list(all.min + all.size() * egui::vec2((n % 5) as f32 / 5.0, (n / 5) as f32 / 4.0))).collect();
                    self.doc.board.add(lists, vec![]);
                    self.doc.board.select(None, false);
                }
                let fit = View::fit(area, all);
                self.view.now.zoom = fit.zoom * 6.0f32.powf(0.5 - 0.5 * (t * 1.7).cos());
                self.view.now.centre = all.center() + all.size() * 0.35 * egui::vec2((t * 1.3).sin(), (t * 0.9).sin());
                if t > 6.0 {
                    let g = b.gaps();
                    b.say(format!("zoom and pan with 20 task lists: {g}, of which our own {:.1} ms", self.own_time()));
                    self.run(Action::Undo, area);
                    b.expect(self.lists().is_empty(), "undo takes the lists away");
                    b.next();
                }
            }
            // a list as one writes it, faster than the frames. It stays for the saved board
            5 => {
                if self.lists().is_empty() {
                    self.run(Action::FrameAll, area);
                    let beside = self.doc.board.bounds().unwrap_or(area).right_top() + egui::vec2(40.0, 200.0);
                    self.add_list(area, beside);
                    self.write_later(LIST.iter().flat_map(typed).collect());
                    return self.bench = Some(b);
                }
                // a machine without a graphics card needs a while for the frames it takes
                let text = self.lists().first().map(|(name, l)| l.as_text(name)).unwrap_or_default();
                if t > 1.0 && (text == WRITTEN || t > 20.0) {
                    b.expect(text == WRITTEN, &format!("a task list as it was written: {text:?}"));
                    b.picture(&self.ctx, "11-tasks");
                    b.next();
                }
            }
            // one note of each kind, made with the keys and the menu, beside the pictures and one in a picture
            6 if t > 0.3 => {
                let all = self.doc.board.bounds().unwrap_or(area);
                self.view.set(View::fit(area, all.expand2(all.size() * egui::vec2(0.35, 0.05))));
                let left = self.view.to_screen(area, all.left_top());
                let photo =
                    self.doc.board.items().iter().filter(|i| self.doc.media(i).is_some_and(|m| m.kind == MediaKind::Image)).max_by(|a, b| a.half().x.total_cmp(&b.half().x));
                let photo = photo.map_or(area.center(), |i| self.view.to_screen(area, i.centre()));
                let beside = |y: f32| egui::pos2((left.x - 330.0).max(24.0), left.y.max(60.0) + y);
                b.key(Key::Escape, Modifiers::NONE);
                for (n, at) in [photo, beside(0.0), beside(110.0), beside(320.0)].into_iter().enumerate() {
                    b.events.push_back(Event::PointerMoved(at));
                    let kind = NOTES[n].0;
                    if kind == Kind::Card {
                        b.key(Key::T, Modifiers::NONE);
                    } else {
                        // it is picked somewhere else and carried here
                        b.events.push_back(Event::PointerMoved(at + egui::vec2(120.0, 60.0)));
                        b.key(Key::A, Modifiers::SHIFT);
                        (0..kind as usize).for_each(|_| b.key(Key::ArrowDown, Modifiers::NONE));
                        b.key(Key::Enter, Modifiers::NONE);
                        b.drag([at].into_iter(), PointerButton::Primary, Modifiers::NONE);
                    }
                    for (k, line) in NOTES[n].1.lines().enumerate() {
                        if k > 0 {
                            b.key(Key::Enter, Modifiers::NONE);
                        }
                        b.events.extend(line.chars().map(|c| Event::Text(c.into())));
                    }
                    b.key(Key::Escape, Modifiers::NONE);
                }
                b.next();
            }
            7 if b.events.is_empty() && t > 0.5 => {
                b.expect(self.notes() == NOTES, &format!("a note of each kind as it was written: {:?}", self.notes()));
                b.expect(self.doc.board.items().iter().any(|i| i.stands_in().is_some()), "the pin stands in its picture");
                b.picture(&self.ctx, "12-notes");
                b.next();
            }
            8 if self.calendar_text().is_empty() || b.written.is_empty() => {
                if self.check_calendar(&mut b, area, t) {
                    b.again();
                }
            }
            // scale everything at once
            8 => {
                if b.gaps.len() < 3 {
                    self.run(Action::FrameAll, area);
                    self.run(Action::SelectAll, area);
                    self.doc.board.begin();
                }
                let k = 1.0 + 0.01 * (t * 5.0).sin();
                self.doc.board.edit_selected(|i| {
                    i.sx *= k;
                    i.sy *= k;
                });
                if t > 3.0 {
                    self.doc.board.cancel();
                    let g = b.gaps();
                    b.say(format!("scaling everything: {g}"));
                    b.next();
                }
            }
            // everything in one folder, in and out of it
            9 => {
                if self.doc.board.folders().is_empty() {
                    self.run(Action::SelectAll, area);
                    self.run(Action::Fold, area);
                    self.run(Action::FrameAll, area);
                }
                if b.gaps.len() > 5 && !self.view.moving() {
                    match self.doc.board.selected_folder() {
                        Some(f) if self.doc.board.at() == 0 && t < 5.0 => self.go_in(area, f),
                        None if self.doc.board.at() == 0 => self.run(Action::SelectAll, area),
                        _ if self.doc.board.at() != 0 => {
                            b.visits += 1;
                            if b.visits == 1 {
                                b.picture(&self.ctx, "6-folder");
                            }
                            self.go_out(area, 0);
                        }
                        _ => {}
                    }
                }
                if t > 5.0 && self.doc.board.at() == 0 && !self.view.moving() {
                    let g = b.gaps();
                    b.say(format!("in and out of a folder with everything, {} times: {g}", b.visits));
                    b.expect(b.visits > 0, "went into the folder");
                    self.run(Action::Undo, area);
                    b.expect(self.doc.board.folders().is_empty(), "undo takes the folder away");
                    b.next();
                }
            }
            10 => {
                self.doc.board.select(None, false);
                let before = self.doc.board.bounds();
                let far = self.doc.board.items().iter().max_by(|a, c| a.x.total_cmp(&c.x)).map(|i| i.id);
                self.doc.board.select(far, false);
                self.run(Action::Delete, area);
                self.run(Action::Undo, area);
                b.expect(self.doc.board.bounds() == before, "delete and undo");
                self.doc.board.select(None, false);
                self.clipboard_check(&mut b);
                // these stay for the saved board
                let beside = self.doc.board.bounds().unwrap_or(area).right_top() + egui::vec2(40.0, 40.0);
                self.place_palette(PALETTE.to_vec(), crate::palette::HELD_AT, beside);
                b.expect(self.palettes() == [PALETTE], "a palette on the board");
                self.doc.board.selection = self.doc.board.items().iter().take(3).map(|i| i.id).collect();
                self.run(Action::Fold, area);
                let one = self.doc.board.selected_folder();
                b.expect(
                    one.is_some_and(|f| self.doc.board.members(f).iter().filter(|i| self.doc.board.get(**i).is_some_and(|i| !i.is_pin())).count() == 3),
                    "three items in a folder",
                );
                b.next();
            }
            // drawing, with the events a hand would make
            11 if !self.view.moving() && t > 0.3 => {
                self.run(Action::FrameAll, area);
                let board = &self.doc.board;
                let one = board
                    .items_here()
                    .filter(|i| self.doc.media(i).is_some_and(|m| m.kind == MediaKind::Image))
                    .max_by(|a, b| a.half().length().total_cmp(&b.half().length()))
                    .map(|i| i.id);
                self.doc.board.selection = one.into_iter().collect();
                self.run(Action::Focus, area);
                b.expect(one.is_some(), "there is a picture to draw on");
                b.next();
            }
            12 if !self.view.moving() && t > 0.3 => {
                let r = self.doc.board.selection_bounds().map_or(area, |r| self.view.rect_to_screen(area, r)).intersect(area);
                let at = |x: f32, y: f32| r.min + r.size() * egui::vec2(x, y);
                b.key(Key::B, Modifiers::NONE);
                b.drag((0..=40).map(|n| at(0.2 + 0.015 * n as f32, 0.4 + 0.15 * (n as f32 / 6.0).sin())), PointerButton::Primary, Modifiers::NONE);
                b.drag([at(0.8, 0.7)].into_iter(), PointerButton::Primary, Modifiers::SHIFT);
                b.drag((0..=10).map(|n| at(0.3, 0.6) + egui::vec2(n as f32 * 3.0, 0.0)), PointerButton::Secondary, Modifiers::ALT);
                b.drag((0..=10).map(|n| at(0.3 + 0.03 * n as f32, 0.6)), PointerButton::Primary, Modifiers::NONE);
                b.key(Key::E, Modifiers::NONE);
                b.drag((0..=10).map(|n| at(0.5, 0.3 + 0.04 * n as f32)), PointerButton::Primary, Modifiers::NONE);
                b.key(Key::B, Modifiers::NONE);
                b.key(Key::Z, Modifiers::CTRL);
                b.next();
            }
            13 if b.events.is_empty() && t > 1.0 && self.doc.drawings.settled() => {
                let ink = self.pen.act.and_then(|a| self.doc.board.ink_of(a));
                let (steps, shown) = ink.map_or((0, 0), |k| (k.line().len(), k.shown().len()));
                b.expect((steps, shown) == (4, 3), &format!("three lines and the eraser, which is undone: {steps} steps, {shown} shown"));
                b.expect(self.prefs.pen.pen.size == 36.0, &format!("Alt and the right button make the pen larger: {}", self.prefs.pen.pen.size));
                b.expect(self.pen.panel.is_none(), "and that is no right click");
                self.prefs.pen.pen.size = 6.0;
                b.picture(&self.ctx, "9-draw");
                let r = self.doc.board.selection_bounds().map_or(area, |r| self.view.rect_to_screen(area, r)).intersect(area);
                b.drag((0..=30).map(|n| r.center() + egui::Vec2::angled(n as f32 / 5.0) * (20.0 + 2.0 * n as f32)), PointerButton::Primary, Modifiers::CTRL);
                b.drag([r.center()].into_iter(), PointerButton::Secondary, Modifiers::NONE);
                // until the settings are there to see
                b.events.extend(std::iter::repeat_n(Event::PointerMoved(r.center()), 20));
                b.next();
            }
            14 if b.events.is_empty() && t > 1.0 && self.doc.drawings.settled() => {
                b.expect(self.doc.board.selected().next().is_some_and(|i| i.is_drawing()), "Ctrl draws on the board, also over a picture");
                b.expect(self.pen.panel.is_some(), "a right click opens the settings");
                b.picture(&self.ctx, "10-pen");
                b.key(Key::Escape, Modifiers::NONE);
                b.key(Key::Escape, Modifiers::NONE);
                b.steps = self.drawn_steps();
                b.next();
            }
            15 if b.events.is_empty() && t > 0.5 => {
                b.expect(!self.pen.up() && self.doc.board.selection.len() == 1, "Esc puts the pen away, and what was drawn is selected");
                let two: Vec<_> = self.doc.board.items_here().filter(|i| i.media().is_some()).take(2).map(|i| i.id).collect();
                self.doc.board.selection = two.into_iter().collect();
                self.run(Action::Enclose, area);
                let framed = self.framed();
                b.expect(framed == [2], &format!("a frame around two pictures: {framed:?}"));
                self.prefs.panel = true;
                let dir = b.out.join("Project");
                let project = if cfg!(windows) { PathBuf::from(r"C:\Work\Nike") } else { PathBuf::from("/work/Nike") };
                self.doc.folders = vec![project.join("Refs")];
                b.expect(self.save_folders().0.first() == Some(&project), "the project folder is suggested first");
                let path = dir.join("Board.refboard");
                let _ = std::fs::remove_file(&path);
                self.save_to(path);
                b.next();
            }
            16 if !self.doc.unsaved() => {
                let path = b.out.join("Project").join("Board.refboard");
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                b.expect(size > 0, &format!("saved {} MB in {:.2} s", size >> 20, t));
                b.picture(&self.ctx, "3-panel");
                b.next();
            }
            17 if t > 0.3 => {
                let n = self.doc.board.items().len();
                b.say(format!("reopening {n} items"));
                b.asked = b.asked * 1000 + n; // carried to the next step
                b.started = Instant::now();
                self.open(&b.out.join("Project").join("Board.refboard"));
                b.next();
            }
            18 if idle && t > 0.05 => {
                let n = b.asked % 1000;
                b.asked /= 1000;
                b.expect(self.doc.board.items().len() == n, "the saved board opens with everything on it");
                b.expect(self.doc.board.folders().len() == 1, "and with its folder");
                b.expect(self.palettes() == [PALETTE], "and with its palette");
                b.expect(self.lists().iter().any(|(name, l)| l.as_text(name) == WRITTEN), "and with its task list");
                b.expect(self.framed() == [2], "and with its frame around the same two pictures");
                b.expect(self.notes() == NOTES && self.doc.board.items().iter().any(|i| i.stands_in().is_some()), "and with its notes, the pin in its picture");
                b.expect(self.calendar_text() == b.written, "and with its calendar");
                b.expect(self.drawn_steps() == b.steps && b.steps.iter().sum::<usize>() == 5, &format!("and with every step of its drawings: {:?}", self.drawn_steps()));
                b.say(format!("opened and drawn after {:.2} s", b.started.elapsed().as_secs_f32()));
                self.run(Action::Theme, area);
                self.chrome.open_menu(area.center());
                b.next();
            }
            19 if t > 0.3 => {
                b.picture(&self.ctx, "4-light");
                b.next();
            }
            20 if t > 0.3 => {
                self.run(Action::Theme, area);
                self.chrome.ask_search();
                b.next();
            }
            21 if t > 0.3 => {
                b.picture(&self.ctx, "5-search");
                b.next();
            }
            22 => {
                self.chrome.close();
                self.ask_save();
                b.next();
            }
            // the file window: saving where this board lies, then adding from where its pictures came from
            23 if t > 0.5 && self.chrome.files.window().is_some_and(|w| w.settled()) => {
                let about = self.chrome.files.window().map(|w| w.summary()).unwrap_or_default();
                b.say(format!("saving in {about}"));
                b.expect(about.contains("Project with ") && about.contains("name \"Board\""), "the board is suggested where it lies");
                b.picture(&self.ctx, "7-save");
                b.next();
            }
            24 if t > 0.3 => {
                self.chrome.files.close();
                let from = self.doc.store.all_media().iter().find_map(|m| m.source.clone()).map(PathBuf::from);
                if let Some(d) = from.as_ref().and_then(|p| p.parent()) {
                    self.prefs.explorer.pins = vec![d.into()];
                    self.chrome.files.from = Some(d.into());
                }
                self.ask_files();
                b.next();
            }
            25 if t > 0.5 && self.chrome.files.window().is_some_and(|w| w.settled()) => {
                let about = self.chrome.files.window().map(|w| w.summary()).unwrap_or_default();
                b.expect(!about.contains("with 0 entries"), &format!("adding from {about}"));
                b.picture(&self.ctx, "8-add");
                b.next();
            }
            26 if t > 0.3 => {
                if self.small_check(&mut b, area) {
                    b.next();
                }
            }
            27 if t > 1.0 && b.pictures.load(Ordering::Relaxed) >= b.asked => {
                b.say(if b.failed { "RESULT failed".into() } else { "RESULT ok".into() });
                let code = i32::from(b.failed);
                self.on_exit_now();
                std::process::exit(code);
            }
            _ => {}
        }
        self.bench = Some(b);
    }

    /// What the app itself used of a frame lately, without the graphics card.
    fn own_time(&self) -> f32 {
        self.frames.iter().sum::<f32>() / self.frames.len().max(1) as f32
    }
    fn lists(&self) -> Vec<(&str, &Tasks)> {
        self.doc.board.items().iter().filter_map(|i| Some((i.name.as_str(), i.list()?))).collect()
    }
    fn notes(&self) -> Vec<(Kind, &str)> {
        let mut notes: Vec<&Arc<Item>> = self.doc.board.items().iter().filter(|i| i.note().is_some()).collect();
        notes.sort_by_key(|i| i.id);
        notes.into_iter().filter_map(|i| Some((i.note()?, i.words()?))).collect()
    }
    fn full_list(&mut self, at: egui::Pos2) -> Item {
        let task = |n: u32| Task { id: n, text: format!("Task {n} with words enough for more than one line"), done: n.is_multiple_of(3), sub: n % 4 == 2, picture: None };
        self.new_list(at, Tasks { tasks: (1..=10).map(task).collect(), hide: false })
    }
    fn palettes(&self) -> Vec<&[crate::palette::Rgb]> {
        self.doc.board.items().iter().filter_map(|i| i.colours()).collect()
    }
    /// How much lies in each frame.
    fn framed(&self) -> Vec<usize> {
        self.doc.board.items().iter().filter(|i| i.is_fence()).map(|i| self.doc.board.inside(i.id).len()).collect()
    }
    fn drawn_steps(&self) -> Vec<usize> {
        self.doc.board.items().iter().filter_map(|i| Some(self.doc.board.ink(i)?.line().len())).collect()
    }
    fn on_exit_now(&mut self) {
        eframe::App::on_exit(self);
    }

    /// One of each kind goes to the clipboard and is read back the way another program would.
    fn clipboard_check(&mut self, b: &mut Bench) {
        for kind in [MediaKind::Image, MediaKind::Video, MediaKind::Vector] {
            let Some(item) = self.doc.board.items().iter().find(|i| self.doc.media(i).is_some_and(|m| m.kind == kind && (kind != MediaKind::Vector || m.ext == "svg"))).cloned()
            else {
                continue;
            };
            let pick = crate::export::Pick { media: self.doc.media(&item), seen: (*item).clone(), item, ink: None, at: 0.0 };
            let offer = crate::export::copy(&self.doc.store, &[pick], vec![], vec![], vec![], crate::export::Form::All).map(|c| c.0);
            let written = offer.and_then(|o| platform::clipboard_write(&o).map(|()| o));
            let Ok(o) = written else {
                b.expect(false, &format!("{kind:?} on the clipboard: {:?}", written.err()));
                continue;
            };
            let Incoming { files, text, .. } = platform::clipboard_read();
            if cfg!(windows) {
                b.expect(files == o.files && !files.is_empty(), &format!("{kind:?} comes back from the clipboard as a file"));
            }
            if kind == MediaKind::Vector {
                // on Windows the script outside looks at every format
                b.expect(cfg!(windows) || text.is_some_and(|t| t.contains("<svg")), "SVG code is on the clipboard");
                b.expect(o.pdf.is_some(), "the vector also goes out as PDF");
            }
        }
    }
}
