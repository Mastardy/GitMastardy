use super::*;

impl App {
    // ----- center: file viewer (diff / whole file) -----
    pub(super) fn viewer(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let Some(c) = &self.t.cur else { return };
        let (add, del, accent) = (self.settings.add, self.settings.del, self.settings.accent);
        ui.horizontal(|ui| {
            if ui.button("← Graph").clicked() { acts.push(Act::CloseFile); }
            ui.strong(format!("{}{}", c.file, match &c.src { Src::Commit(h) => format!(" @ {}", &h[..h.len().min(7)]), Src::Staged => " (staged)".into(), _ => String::new() }));
            if ui.selectable_label(c.tab == Tab::Diff, "Diff").clicked() { acts.push(Act::Tab(Tab::Diff)); }
            if ui.selectable_label(c.tab == Tab::File, "File").clicked() { acts.push(Act::Tab(Tab::File)); }
        });
        ui.separator();
        let msz = ui.style().text_styles[&TextStyle::Monospace].size; let font = FontId::monospace(msz);
        let (rh, cw) = (msz + 6.0, msz * 0.62);
        let width = (130.0 + c.maxlen as f32 * cw).max(ui.available_width());
        let can_hunk = matches!(c.src, Src::Unstaged | Src::Staged) && !c.untracked;
        let text = ui.visuals().text_color();
        if c.tab == Tab::File {
            let lines: Vec<&str> = c.text.split('\n').collect();
            egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, rh, lines.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for i in range {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rh), Sense::hover()); let p = ui.painter();
                    p.text(Pos2::new(rect.left() + 48.0, rect.center().y), Align2::RIGHT_CENTER, (i + 1).to_string(), font.clone(), Color32::GRAY);
                    p.text(Pos2::new(rect.left() + 58.0, rect.center().y), Align2::LEFT_CENTER, lines[i], font.clone(), text);
                }
            });
        } else if c.hunks.is_empty() {
            ui.label(RichText::new(if c.diff.trim().is_empty() { "No changes" } else { c.diff.trim() }).weak());
        } else {
            egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, rh, c.rows.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for row in &c.rows[range] {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rh), Sense::hover());
                    match row {
                        VRow::Hunk(n) => {
                            ui.painter().rect_filled(rect, 0.0, accent.gamma_multiply(0.2));
                            let mut x = rect.left() + 6.0;
                            if can_hunk {
                                let label = if c.src == Src::Staged { "Unstage hunk" } else { "Stage hunk" };
                                if ui.put(Rect::from_min_size(Pos2::new(x, rect.top() + 1.0), Vec2::new(110.0, rh - 2.0)), egui::Button::new(label).small()).clicked() { acts.push(Act::Hunk(*n)); }
                                x += 118.0;
                            }
                            ui.painter().text(Pos2::new(x, rect.center().y), Align2::LEFT_CENTER, &c.hunks[*n].h, font.clone(), Color32::from_rgb(110, 190, 220));
                        }
                        VRow::Line { a, b, k, t } => {
                            let bg = match k { '+' => Some(add.gamma_multiply(0.16)), '-' => Some(del.gamma_multiply(0.16)), _ => None };
                            let p = ui.painter(); if let Some(bg) = bg { p.rect_filled(rect, 0.0, bg); }
                            p.text(Pos2::new(rect.left() + 44.0, rect.center().y), Align2::RIGHT_CENTER, a, font.clone(), Color32::GRAY);
                            p.text(Pos2::new(rect.left() + 88.0, rect.center().y), Align2::RIGHT_CENTER, b, font.clone(), Color32::GRAY);
                            p.text(Pos2::new(rect.left() + 98.0, rect.center().y), Align2::LEFT_CENTER, t, font.clone(), match k { '+' => add, '-' => del, '\\' => Color32::GRAY, _ => text });
                        }
                    }
                }
            });
        }
    }
}
