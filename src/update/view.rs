//! What the update button looks like: the button, its popover, the card in the corner and the cover.

use super::engine::{Change, Channel, Step, ago, short};
use super::{Kind, Updates, key};
use crate::app::App;
use crate::chrome::{button, line, popover};
use crate::theme::{self, S1, S2, S3, S4, Tokens, icon};
use egui::{Align, Align2, Area, Color32, Frame, Id, Layout, Order, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::f32::consts::{PI, TAU};
use std::sync::atomic::Ordering;

mod label {
    pub const TITLE: &str = "Updates";
    pub const AVAILABLE: &str = "Update available";
    pub const UPDATING: &str = "Updating";
    pub const CHECKING: &str = "Checking";
    pub const CHECK: &str = "Check for updates";
    pub const UP_TO_DATE: &str = "You're up to date";
    pub const UPDATE: &str = "Update and restart";
    pub const SWITCH: &str = "Switch and restart";
    pub const NOT_NOW: &str = "Not now";
    pub const CANCEL: &str = "Cancel";
    pub const AGAIN: &str = "Try again";
    pub const SHOW_LOG: &str = "Show log";
    pub const HIDE_LOG: &str = "Hide log";
    pub const DISMISS: &str = "Dismiss";
    pub const VIEW: &str = "View";
    pub const STOP: &str = "Stop";
    pub const AUTO: &str = "Update automatically";
    pub const HISTORY: &str = "Update history";
    pub const LESS: &str = "Show less";
}

const WIDTH: f32 = 340.0;
const FEW: usize = 3;

fn text(ui: &mut Ui, s: impl Into<String>, size: f32, colour: Color32) {
    ui.add(egui::Label::new(RichText::new(s).font(theme::sans(size)).color(colour)).wrap());
}
fn strong(ui: &mut Ui, s: impl Into<String>, t: &Tokens) {
    ui.add(egui::Label::new(RichText::new(s).font(theme::medium(theme::TEXT_MD)).color(t.text)).wrap());
}
fn wide(ui: &mut Ui, t: &Tokens, s: &str, primary: bool) -> bool {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(vec2(w, theme::CONTROL), Layout::centered_and_justified(egui::Direction::TopDown), |ui| button(ui, t, s, primary).clicked()).inner
}
/// A quiet line that can be pressed.
fn link(ui: &mut Ui, t: &Tokens, s: &str) -> bool {
    let r = ui.add(egui::Label::new(RichText::new(s).font(theme::sans(theme::TEXT_SM)).color(t.muted)).sense(Sense::click()));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, s));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
fn change(ui: &mut Ui, t: &Tokens, c: &Change, more: &str) {
    ui.spacing_mut().item_spacing.y = 2.0;
    text(ui, &c.message, theme::TEXT_MD, t.text);
    text(ui, format!("{} · {}{more}", short(&c.commit), ago(c.time)), theme::TEXT_SM, t.muted);
    ui.add_space(S1);
}
fn toggle(ui: &mut Ui, t: &Tokens, on: bool, name: &str) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(34.0, 18.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    let (fill, edge, knob) = if on { (t.accent, t.accent, t.on_accent) } else { (t.raised, t.border_control, t.border_control) };
    ui.painter().rect(r, r.height() / 2.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    ui.painter().circle_filled(pos2(if on { r.max.x - 9.0 } else { r.min.x + 9.0 }, r.center().y), 5.5, knob);
    response.clicked()
}
fn arc(at: egui::Pos2, radius: f32, part: f32, stroke: Stroke) -> Shape {
    let points = (0..=48).map(|i| at + Vec2::angled(-PI / 2.0 + TAU * part * i as f32 / 48.0) * radius).collect();
    Shape::line(points, stroke)
}

impl Updates {
    /// The round button. `true` when it was pressed.
    pub fn button(&self, ui: &mut Ui, t: &Tokens, open: bool) -> bool {
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(theme::CONTROL), Sense::click());
        let name = if self.job.is_some() {
            label::UPDATING
        } else if self.dot {
            label::AVAILABLE
        } else {
            label::TITLE
        };
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        let (at, radius, p) = (rect.center(), theme::ROUND / 2.0 - 0.5, ui.painter());
        let lit = open || self.job.is_some();
        p.circle(at, radius, if r.hovered() { t.hover } else { t.raised }, Stroke::new(1.0, if open || r.has_focus() { t.accent } else { t.border_control }));
        p.text(at, Align2::CENTER_CENTER, icon::UPDATE, theme::icon_font(14.0), if lit { t.accent } else { t.text });
        if let Some(j) = &self.job {
            p.add(arc(at, radius, j.progress.done.clamp(0.03, 1.0), Stroke::new(2.0, t.accent)));
        } else if self.dot {
            let d = at + vec2(1.0, -1.0) * radius * 0.7;
            p.circle_filled(d, 4.5, t.surface);
            p.circle_filled(d, 3.5, t.accent);
        }
        r.on_hover_text(RichText::new(name).font(theme::sans(theme::TEXT_SM))).clicked()
    }

    /// Where it is, and whether it stays.
    pub fn popover(&mut self, ctx: &egui::Context, area: Rect, t: &Tokens) -> (Rect, bool) {
        let width = (area.width() - 2.0 * S2).min(WIDTH);
        let at = pos2(area.max.x - S2, area.min.y + theme::BAR + S1);
        let mut stay = true;
        // the time since the last check goes on
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        let shown = Area::new(Id::unique("updates")).order(Order::Foreground).pivot(Align2::RIGHT_TOP).fixed_pos(at).constrain_to(area).show(ctx, |ui| {
            popover(t).inner_margin(S4).show(ui, |ui| {
                ui.set_width(width - 2.0 * S4);
                let high = (area.max.y - at.y - 2.0 * S4 - S2).max(60.0);
                ui.set_max_height(high);
                ScrollArea::vertical().max_height(high).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = S2;
                    self.head(ui, t);
                    self.channels(ui, t);
                    self.notice(ui, t);
                    stay = self.body(ui, t);
                    self.foot(ui, t);
                });
            })
        });
        (shown.response.rect, stay)
    }

    fn head(&self, ui: &mut Ui, t: &Tokens) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label::TITLE).font(theme::medium(theme::TEXT_LG)).color(t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let when = match self.checked.map(|c| c.elapsed().as_secs()) {
                    _ if self.checking => label::CHECKING.into(),
                    None => String::new(),
                    Some(0..5) => "Checked just now".into(),
                    Some(s @ 5..60) => format!("Checked {s} s ago"),
                    Some(s @ 60..3600) => format!("Checked {} min ago", s / 60),
                    Some(s) => format!("Checked {} h ago", s / 3600),
                };
                ui.label(RichText::new(when).font(theme::sans(theme::TEXT_SM)).color(t.muted));
            });
        });
    }

    fn channels(&mut self, ui: &mut Ui, t: &Tokens) {
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), theme::CONTROL + S1), Sense::hover());
        ui.painter().rect(all, theme::RADIUS, t.raised, Stroke::new(1.0, t.border), StrokeKind::Inside);
        let busy = self.job.is_some();
        for (n, c) in Channel::ALL.into_iter().enumerate() {
            let half = all.width() / 2.0;
            let r = Rect::from_min_size(all.min + vec2(half * n as f32, 0.0), vec2(half, all.height())).shrink(2.0);
            let on = self.state.selected == c;
            let response = ui.interact(r, ui.scope_id().with(c.label()), if busy { Sense::hover() } else { Sense::click() });
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, !busy, on, c.label()));
            if on {
                ui.painter().rect(r, theme::RADIUS, t.menu, Stroke::new(1.0, t.accent), StrokeKind::Inside);
            }
            let colour = if on || response.hovered() { t.text } else { t.muted };
            ui.painter().text(r.center(), Align2::CENTER_CENTER, c.label(), theme::medium(theme::TEXT_MD), if busy && !on { colour.gamma_multiply(0.5) } else { colour });
            if response.clicked() && !on {
                self.edit(|s| s.selected = c);
                self.notice = None;
                self.all_changes = false;
                self.ask();
            }
        }
    }

    fn notice(&mut self, ui: &mut Ui, t: &Tokens) {
        let Some(n) = &mut self.notice else { return };
        let (mut again, mut gone) = (false, false);
        let r = Frame::new()
            .fill(t.raised)
            .inner_margin(egui::Margin { left: 12, right: 8, top: 8, bottom: 8 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                strong(ui, &n.title, t);
                if !n.text.is_empty() {
                    text(ui, &n.text, theme::TEXT_SM, t.muted);
                }
                if n.log_open {
                    ScrollArea::both().max_height(160.0).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(&n.log).font(theme::mono(theme::TEXT_SM - 1.0)).color(t.muted)).selectable(true).extend());
                    });
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = S3;
                    again = n.again && link(ui, t, label::AGAIN);
                    if !n.log.is_empty() && link(ui, t, if n.log_open { label::HIDE_LOG } else { label::SHOW_LOG }) {
                        n.log_open = !n.log_open;
                    }
                    gone = link(ui, t, label::DISMISS);
                });
            })
            .response
            .rect;
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, t.danger);
        if again || gone {
            self.notice = None;
        }
        if again {
            if self.waiting().is_some() { self.begin() } else { self.ask() }
        }
    }

    /// `false`: not now.
    fn body(&mut self, ui: &mut Ui, t: &Tokens) -> bool {
        if let Some(j) = &self.job {
            let p = &j.progress;
            strong(ui, if j.commit.is_empty() { label::UPDATING.into() } else { format!("Updating to {}", short(&j.commit)) }, t);
            if !j.message.is_empty() {
                text(ui, &j.message, theme::TEXT_MD, t.muted);
            }
            ui.horizontal(|ui| {
                text(ui, p.step.label(), theme::TEXT_MD, t.text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("{:.0}%", p.done * 100.0)).font(theme::mono(theme::TEXT_SM)).color(t.muted))
                });
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
            ui.painter().rect_filled(r, 2.0, t.raised);
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * p.done.clamp(0.0, 1.0), r.height())), 2.0, t.accent);
            ui.horizontal(|ui| {
                text(ui, &p.detail, theme::TEXT_SM, t.muted);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("Step {} of {}", p.step as usize + 1, Step::COUNT)).font(theme::sans(theme::TEXT_SM)).color(t.muted));
                });
            });
            let may = p.step != Step::Restart && !j.cancel.load(Ordering::Relaxed);
            if ui.add_enabled_ui(may, |ui| wide(ui, t, label::CANCEL, false)).inner {
                j.cancel.store(true, Ordering::Relaxed);
            }
            return true;
        }
        if let Some(p) = self.waiting().cloned() {
            let switch = self.switching();
            if !switch {
                strong(ui, if p.count == 1 { "1 new change".into() } else { format!("{} new changes", p.count) }, t);
            }
            let list: Vec<&Change> = if p.changes.is_empty() { p.head_change.iter().collect() } else { p.changes.iter().collect() };
            let most = if self.all_changes { usize::MAX } else { FEW };
            for c in list.iter().take(most) {
                let mut more = String::new();
                if p.older {
                    more += " · older than current";
                }
                if self.state.flagged.contains(&c.commit) {
                    more += " · crashed last time";
                }
                change(ui, t, c, &more);
            }
            if list.len() > FEW {
                let name = if self.all_changes { label::LESS.into() } else { format!("and {} older", p.count.max(list.len()) - FEW) };
                if link(ui, t, &name) {
                    self.all_changes = !self.all_changes;
                }
            }
            if wide(ui, t, if switch { label::SWITCH } else { label::UPDATE }, true) {
                self.begin();
            }
            return !wide(ui, t, label::NOT_NOW, false);
        }
        if self.checking && self.found().is_none() || self.switching() && self.notice.is_none() {
            text(ui, label::CHECKING, theme::TEXT_MD, t.muted);
            return true;
        }
        if !self.switching() {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = S3;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(1.5, t.accent));
                ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::CHECK, theme::icon_font(theme::ICON), t.accent);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    strong(ui, label::UP_TO_DATE, t);
                    if let Some(c) = self.found().and_then(|p| p.head_change.as_ref()) {
                        change(ui, t, c, "");
                    }
                });
            });
        }
        if wide(ui, t, label::CHECK, false) {
            self.pending.remove(&key(self.state.selected));
            self.notice = None;
            self.ask();
        }
        true
    }

    fn foot(&mut self, ui: &mut Ui, t: &Tokens) {
        if self.state.selected == Channel::Experimental {
            line(ui, t);
            ui.horizontal(|ui| {
                text(ui, label::AUTO, theme::TEXT_MD, t.text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle(ui, t, self.state.auto_update, label::AUTO) {
                        self.edit(|s| s.auto_update = !s.auto_update);
                    }
                });
            });
        }
        if self.state.history.is_empty() {
            return;
        }
        line(ui, t);
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, self.history_open, label::HISTORY));
        let colour = if response.hovered() || self.history_open { t.text } else { t.muted };
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label::HISTORY, theme::sans(theme::TEXT_MD), colour);
        let glyph = if self.history_open { icon::DOWN } else { icon::RIGHT };
        ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::CENTER_CENTER, glyph, theme::icon_font(theme::ICON), colour);
        if response.clicked() {
            self.history_open = !self.history_open;
        }
        if self.history_open {
            for h in &self.state.history {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(S1);
                text(ui, format!("{} · {} · {}", ago(h.time), h.channel.label(), short(&h.commit)), theme::TEXT_SM, t.muted);
                for c in &h.changes {
                    text(ui, &c.message, theme::TEXT_MD, t.text);
                }
            }
        }
    }
}

impl App {
    /// The card in the corner, and the cover while the app restarts.
    pub fn update_card(&mut self, area: Rect, t: &Tokens) {
        let open = self.chrome.updates_open();
        let (clean, ctx) = (self.clean, self.ctx.clone());
        let Some(u) = &mut self.updates else { return };
        let mut view = false;
        if let Some(c) = u.card.as_ref().filter(|_| !open && !clean) {
            let (mut gone, mut begin) = (false, false);
            Area::new(Id::unique("update card")).order(Order::Foreground).pivot(Align2::RIGHT_BOTTOM).fixed_pos(area.max - Vec2::splat(S4)).constrain_to(area).show(&ctx, |ui| {
                popover(t).inner_margin(S3).show(ui, |ui| {
                    ui.set_width((area.width() - 2.0 * S4 - 2.0 * S3).clamp(80.0, 260.0));
                    strong(ui, &c.title, t);
                    if !c.text.is_empty() {
                        text(ui, &c.text, theme::TEXT_SM, t.muted);
                    }
                    if c.kind == Kind::Info {
                        return;
                    }
                    ui.add_space(S1);
                    ui.horizontal_wrapped(|ui| match c.kind {
                        Kind::New => {
                            view = button(ui, t, label::VIEW, false).clicked();
                            gone = button(ui, t, label::NOT_NOW, false).clicked();
                        }
                        Kind::Countdown => gone = button(ui, t, label::STOP, false).clicked(),
                        Kind::Waiting => {
                            begin = button(ui, t, label::UPDATE, false).clicked();
                            gone = button(ui, t, label::NOT_NOW, false).clicked();
                        }
                        Kind::Info => {}
                    });
                });
            });
            if begin {
                u.begin();
            }
            if gone || view {
                u.card = None;
            }
        }
        if let Some(c) = &u.cover {
            Area::new(Id::unique("update cover")).order(Order::Tooltip).fixed_pos(area.min).constrain(false).show(&ctx, |ui| {
                ui.interact(area, Id::unique("update cover back"), Sense::click_and_drag());
                let p = ui.painter();
                p.rect_filled(area, 0.0, t.bg);
                let at = area.center();
                let ring = Stroke::new(2.5, if c.bad { t.danger } else { t.accent });
                if c.bad {
                    p.circle_stroke(at - vec2(0.0, 40.0), 14.0, ring);
                } else {
                    p.circle_stroke(at - vec2(0.0, 40.0), 14.0, Stroke::new(2.5, t.raised));
                    let turn = ui.input(|i| i.time) as f32 * 4.0;
                    let points = (0..=16).map(|i| at - vec2(0.0, 40.0) + Vec2::angled(turn + i as f32 * 0.09) * 14.0).collect();
                    p.add(Shape::line(points, ring));
                    ui.ctx().request_repaint();
                }
                p.text(at, Align2::CENTER_CENTER, c.title, theme::medium(theme::TEXT_LG), t.text);
                p.text(at + vec2(0.0, 22.0), Align2::CENTER_CENTER, &c.text, theme::sans(theme::TEXT_MD), t.muted);
            });
        }
        if view {
            self.run(crate::keymap::Action::Updates, area);
        }
    }
}
