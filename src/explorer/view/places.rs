//! The left side of the file window: this app's pins, and the drives. Folders are dragged here to be pinned.

use super::*;

impl Explorer {
    pub(super) fn places(&mut self, ui: &mut Ui, rect: Rect, t: &'static Tokens, settings: &mut Settings) {
        let rect = Rect::from_min_max(rect.min + vec2(S2, 0.0), rect.max - vec2(S1, S1));
        let mut ui = inside(ui, rect, Layout::top_down(egui::Align::Min));
        ui.set_clip_rect(rect);
        let dragging = self.drag.as_ref().is_some_and(|d| d.on);
        ScrollArea::vertical().id_salt("places").auto_shrink(false).show(&mut ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let caption = |ui: &mut Ui, text: &str| {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                words(ui, r.left_center() + vec2(S2, 0.0), Align2::LEFT_CENTER, text, theme::TEXT_SM, t.muted);
            };
            let pins = settings.pins.clone();
            let lit = pins.iter().find(|p| **p == self.dir).cloned();
            if !pins.is_empty() || dragging {
                caption(ui, self.host.name);
            }
            for p in &pins {
                let name = name_of(p);
                // two with the same name are told apart by the folder they lie in
                let twin = pins.iter().any(|o| o != p && name_of(o) == name);
                let detail = p.parent().filter(|_| twin).map(name_of).unwrap_or_default();
                let on = lit.as_ref() == Some(p);
                let r = place(ui, t, icon::FOLDER, &name, &detail, on, on);
                let off = Rect::from_center_size(pos2(r.rect.max.x - 14.0, r.rect.center().y), Vec2::splat(20.0));
                let hot = r.contains_pointer() && !dragging;
                let unpin = ui.interact(off, Id::unique(("unpin", p)), if hot { Sense::click() } else { Sense::hover() });
                if hot {
                    ui.painter().rect_filled(off, theme::RADIUS, t.hover);
                    ui.painter().text(off.center(), Align2::CENTER_CENTER, icon::UNPIN, theme::icon_font(14.0), if unpin.hovered() { t.text } else { t.muted });
                }
                if unpin.clicked() {
                    settings.pins.retain(|x| x != p);
                } else if r.clicked() {
                    self.go(p.clone());
                } else if r.secondary_clicked() {
                    self.popup = Some((Popup::Pin(p.clone()), r.interact_pointer_pos().unwrap_or(r.rect.center()), true));
                }
                if unpin.hovered() {
                    unpin.on_hover_text(label::UNPIN);
                } else {
                    r.on_hover_text(p.display().to_string());
                }
            }
            if dragging {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), theme::CONTROL), Sense::hover());
                // all of this side takes it, not only the row that shows it
                let over = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| rect.expand(S2).contains(p));
                let (fill, edge, text) = if over { (t.accent.gamma_multiply(0.18), t.accent, t.text) } else { (Color32::TRANSPARENT, t.border_control, t.muted) };
                ui.painter().rect(r, theme::RADIUS, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
                ui.painter().text(r.left_center() + vec2(S2 + 8.0, 0.0), Align2::CENTER_CENTER, icon::PIN, theme::icon_font(14.0), text);
                words(ui, r.left_center() + vec2(S2 + theme::ICON + S2, 0.0), Align2::LEFT_CENTER, label::PIN_HERE, theme::TEXT_MD, text);
                if over
                    && ui.input(|i| i.pointer.any_released())
                    && let Some(d) = self.drag.take()
                {
                    add_pins(&mut settings.pins, &d.dirs);
                }
            }
            if !pins.is_empty() || dragging {
                ui.add_space(S2);
            }
            caption(ui, label::DRIVES);
            // the longest one that holds this folder: a drive can be mounted inside another
            let here = self.drives.iter().map(|d| &d.0).filter(|d| self.dir.starts_with(d)).max_by_key(|d| d.as_os_str().len()).cloned();
            for (path, drive) in self.drives.clone() {
                let on = lit.is_none() && here.as_ref() == Some(&path);
                let name = drive.as_ref().map_or_else(|| name_of(&path), |d| d.name.clone());
                let offline = drive.as_ref().is_some_and(|d| d.offline);
                let detail = if offline { label::OFFLINE.to_string() } else { drive.and_then(|d| d.free).map(size_text).unwrap_or_default() };
                let r = place(ui, t, if offline { icon::OFFLINE } else { icon::DRIVE }, &name, &detail, on, self.dir == path);
                if r.clicked() {
                    self.go(path);
                }
                if !detail.is_empty() && !offline {
                    r.on_hover_text(format!("{detail} free"));
                }
            }
        });
    }

    /// The folder in the hand.
    pub(super) fn drag_ui(&mut self, t: &Tokens) {
        let Some(d) = &mut self.drag else { return };
        let (p, down) = self.ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let Some(p) = p.filter(|_| down) else {
            self.drag = None;
            return;
        };
        if !d.on && p.distance(d.from) > DRAGS {
            d.on = true;
            self.ctx.request_repaint();
        }
        if !d.on {
            return;
        }
        let text = if let [one] = d.dirs.as_slice() { name_of(one) } else { format!("{} folders", d.dirs.len()) };
        let painter = self.ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("explorer drag")));
        let g = elide(&painter, &text, theme::sans(theme::TEXT_MD), t.text, 220.0);
        let r = Rect::from_min_size(p + vec2(14.0, 10.0), vec2(g.size().x + S2 + theme::ICON + S2 + S3, 32.0));
        painter.rect(r, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, t.border_control), StrokeKind::Inside);
        painter.text(pos2(r.min.x + S2 + 8.0, r.center().y), Align2::CENTER_CENTER, icon::FOLDER, theme::icon_font(theme::ICON), t.muted);
        painter.galley(pos2(r.min.x + 2.0 * S2 + theme::ICON, r.center().y - g.size().y / 2.0), g, t.text);
        self.ctx.set_cursor_icon(CursorIcon::Grabbing);
    }
}

/// A pin or a drive. `lit`: this folder lies in it. `on`: it is this folder.
fn place(ui: &mut Ui, t: &Tokens, glyph: char, name: &str, detail: &str, lit: bool, on: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::CONTROL), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let fill = if on {
        t.accent.gamma_multiply(0.18)
    } else if response.hovered() {
        t.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(r, theme::RADIUS, fill);
    ui.painter().text(pos2(r.min.x + S2 + 8.0, r.center().y), Align2::CENTER_CENTER, glyph, theme::icon_font(theme::ICON), if lit { t.accent } else { t.muted });
    let g = elide(ui.painter(), detail, theme::sans(theme::TEXT_SM - 1.0), t.muted, r.width() * 0.45);
    let left = r.min.x + S2 + theme::ICON + S2;
    let right = r.max.x - S2 - if detail.is_empty() { 0.0 } else { g.size().x };
    cut(ui, pos2(left, r.center().y), right - left - S1, name, theme::sans(theme::TEXT_MD), if on { t.accent } else { t.text });
    if !detail.is_empty() {
        ui.painter().galley(pos2(right, r.center().y - g.size().y / 2.0), g, t.muted);
    }
    response
}
