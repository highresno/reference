//! The bottom of the file window: the name, what is wrong with it, and the buttons.

use super::*;

impl Explorer {
    pub(super) fn open_foot(&mut self, ui: &mut Ui, foot: Rect, t: &Tokens) -> Option<Answer> {
        let mut answer = None;
        let ready = self.picked_entries().any(|e| e.folder() || self.takes(e));
        let mut right = inside(ui, foot.shrink2(vec2(S3, 0.0)), Layout::right_to_left(egui::Align::Center));
        right.spacing_mut().item_spacing.x = S2;
        if enabled(&mut right, ready, |ui| button(ui, t, self.ok, true)) {
            answer = self.accept();
        }
        if button(&mut right, t, label::CANCEL, false).clicked() {
            answer = Some(Answer::Cancel);
        }
        let room = right.min_rect().min.x - foot.min.x - 2.0 * S3;
        if room > 60.0 {
            cut(ui, foot.left_center() + vec2(S3, 0.0), room, &self.status(), theme::sans(theme::TEXT_SM), t.muted);
        }
        answer
    }
    fn status(&self) -> String {
        if !self.picked.is_empty() {
            let bytes: u64 = self.picked_entries().map(|e| e.size).sum();
            let size = if bytes > 0 { format!(", {}", size_text(bytes)) } else { String::new() };
            return format!("{} selected{size}", count_text(self.picked.len()));
        }
        if self.error.is_some() || self.list.is_empty() {
            return String::new();
        }
        let n = self.list.len();
        let place = if self.flat { " in all subfolders" } else { "" };
        let more = if self.done { "" } else { ", still reading" };
        format!("{} {}{place}{more}", count_text(n), if n == 1 { "item" } else { "items" })
    }

    pub(super) fn save_foot(&mut self, ui: &mut Ui, foot: Rect, t: &'static Tokens) -> Option<Answer> {
        let two = foot.height() > 70.0;
        if !two {
            ui.painter().hline(foot.x_range().shrink(1.0), foot.min.y, Stroke::new(1.0, t.border));
        }
        let first = if two { foot.with_max_y(foot.min.y + 44.0) } else { foot };
        let second = if two { foot.with_min_y(foot.max.y - 44.0) } else { foot };
        let (first, second) = (first.shrink2(vec2(S3, 0.0)), second.shrink2(vec2(S3, 0.0)));
        let target = self.target();
        let taken = target.as_ref().is_some_and(|p| self.taken(p));
        let stem = if let Mode::Save { name, .. } = &self.mode { name::stem(name, self.host.ext).to_string() } else { String::new() };
        let note: Option<(String, bool)> = match (name::trouble(&stem), &self.trouble) {
            (Some(why), _) => Some((why.into(), true)),
            (_, Some(why)) => Some((why.clone(), true)),
            _ if taken && !two && self.warned.is_some() && ui.memory(|m| m.has_focus(Id::unique(NAME_ID))) => Some((label::EXISTS_AGAIN.into(), false)),
            _ if taken => Some((label::EXISTS.into(), false)),
            _ => None,
        };

        let mut sure = None;
        let mut answer = None;
        let mut right = inside(ui, second, Layout::right_to_left(egui::Align::Center));
        right.spacing_mut().item_spacing.x = S2;
        let ok = if taken { label::REPLACE } else { self.ok };
        if enabled(&mut right, target.is_some(), |ui| button(ui, t, ok, true)) {
            sure = Some(taken);
        }
        if button(&mut right, t, label::CANCEL, false).clicked() {
            answer = Some(Answer::Cancel);
        }
        let buttons = right.min_rect().min.x;

        let mut left = inside(ui, first.with_max_x(if two { first.max.x } else { buttons - S3 }), Layout::left_to_right(egui::Align::Center));
        left.spacing_mut().item_spacing.x = S1;
        if !two {
            left.label(RichText::new(label::NAME).font(theme::medium(theme::TEXT_MD)));
            left.add_space(S1);
        }
        let note_width = |text: &str, ui: &Ui| ui.painter().layout_no_wrap(text.into(), theme::sans(theme::TEXT_SM), t.text).size().x + 22.0;
        let width = left.available_width() - 2.0 * (theme::CONTROL + S1);
        // in the box, so that nothing moves away from under the pointer when it comes
        let within = note.as_ref().map(|n| note_width(&n.0, &left)).filter(|w| !two && width - w > 280.0);
        let field = self.name_field(&mut left, width, within.map_or(0.0, |w| w + S3), t);
        let can = |up| name::version(&stem, up).is_some();
        if enabled(&mut left, can(false), |ui| icon_button(ui, t, icon::MINIMIZE, label::LOWER, "", false)) {
            self.version(false);
        }
        if enabled(&mut left, can(true), |ui| icon_button(ui, t, icon::PLUS, label::HIGHER, "", false)) {
            self.version(true);
        }
        if let Some((text, bad)) = &note {
            let colour = if *bad { t.danger } else { t.text };
            let (at, room) = match within {
                Some(w) => (pos2(field - w, first.center().y), w),
                None if two => (second.left_center(), buttons - second.min.x - S2),
                // no room in the row: over it, on the edge of the list
                None => {
                    let w = note_width(text, ui) + 2.0 * S2;
                    let r = Rect::from_min_size(pos2(first.min.x + 44.0, foot.min.y - 30.0), vec2(w, 26.0));
                    ui.painter().rect(r, theme::RADIUS, t.menu, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    (r.left_center() + vec2(S2, 0.0), w - S2)
                }
            };
            ui.painter().text(at + vec2(7.0, 0.0), Align2::CENTER_CENTER, icon::WARNING, theme::icon_font(14.0), t.danger);
            cut(ui, at + vec2(20.0, 0.0), room - 20.0, text, theme::sans(theme::TEXT_SM), colour);
        }
        let enter = self.entered;
        self.entered = false;
        if enter && sure.is_none() {
            sure = Some(false);
        }
        sure.and_then(|s| self.save(s)).or(answer)
    }

    /// `keep` is left free after the name. Returns where the ending begins.
    fn name_field(&mut self, ui: &mut Ui, width: f32, keep: f32, t: &Tokens) -> f32 {
        let Mode::Save { name, .. } = &mut self.mode else { return 0.0 };
        let ending = format!(".{}", self.host.ext);
        let g = ui.painter().layout_no_wrap(ending, theme::sans(theme::TEXT_MD), t.muted);
        let (r, around) = ui.allocate_exact_size(vec2(width.max(60.0), NAME), Sense::click());
        let id = Id::unique(NAME_ID);
        let on = ui.memory(|m| m.has_focus(id));
        ui.painter().rect(r, theme::RADIUS, t.raised, Stroke::new(1.0, if on { t.accent } else { t.border_control }), StrokeKind::Inside);
        let side = if r.width() > 180.0 { g.size().x + S2 } else { 0.0 };
        if side > 0.0 {
            ui.painter().galley(pos2(r.max.x - S2 - g.size().x, r.center().y - g.size().y / 2.0), g, t.muted);
        }
        let text = Rect::from_min_max(r.min + vec2(10.0, 6.0), r.max - vec2(side + S2 + keep, 6.0));
        let edit = TextEdit::singleline(name).id(id).frame(egui::Frame::NONE).margin(Vec2::ZERO).desired_width(text.width()).font(theme::medium(theme::TEXT_LG));
        // a child of its own, so that what follows stands after the box and not after the text
        let response = inside(ui, text, Layout::left_to_right(egui::Align::Center)).add(edit);
        let all = name.chars().count();
        let changed = response.changed();
        if around.clicked() {
            response.request_focus();
        }
        if std::mem::take(&mut self.focus_name) {
            response.request_focus();
            select(ui, id, all);
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.entered = true;
            // it stays there: a second Enter answers what the first one asked
            response.request_focus();
        }
        if changed {
            self.name_by_hand = true;
            self.changed_name();
        }
        r.max.x - side - S2
    }
}
