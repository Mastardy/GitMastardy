// Top of the window: repository tabs, selectors + actions, bottom status bar, welcome screen.
use super::*;

impl App {
    pub(super) fn tabs(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let bar = shade(self.settings.bg, 0.8);
        egui::Panel::top("tabs").frame(egui::Frame::new().fill(bar)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if ui.add_sized([44.0, 36.0], egui::Button::new(RichText::new("▭").size(18.0)).frame(false)).on_hover_text("Open repository...").clicked() { acts.push(Act::AskOpen); }
                for i in 0..self.parked.len() {
                    let on = i == self.act; let title = repo_name(self.tab_repo(i));
                    let col = if on { Color32::WHITE } else { self.settings.text.gamma_multiply(0.6) };
                    let g = ui.painter().layout_no_wrap(title.clone(), FontId::proportional(15.0), col);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new((g.size().x + 78.0).max(150.0), 36.0), Sense::click());
                    let xr = Rect::from_center_size(Pos2::new(rect.right() - 18.0, rect.center().y), Vec2::splat(22.0));
                    let xresp = ui.interact(xr, ui.make_persistent_id(("tabx", i)), Sense::click());
                    let p = ui.painter();
                    if on { p.rect_filled(rect, 0.0, self.settings.panel); }
                    else if resp.hovered() { p.rect_filled(rect, 0.0, Color32::from_white_alpha(8)); }
                    p.line_segment([rect.right_top(), rect.right_bottom()], Stroke::new(1.0, Color32::from_white_alpha(14)));
                    p.text(Pos2::new(rect.left() + 14.0, rect.center().y), Align2::LEFT_CENTER, "⑂", FontId::proportional(15.0), col);
                    p.text(Pos2::new(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, &title, FontId::proportional(15.0), col);
                    if on || resp.hovered() {
                        if xresp.hovered() { p.circle_filled(xr.center(), 10.0, Color32::from_white_alpha(24)); }
                        p.text(xr.center(), Align2::CENTER_CENTER, "✕", FontId::proportional(11.0), col);
                    }
                    resp.clone().on_hover_text(self.tab_repo(i));
                    if xresp.clicked() || resp.middle_clicked() { acts.push(Act::CloseTab(i)); } else if resp.clicked() && !on { acts.push(Act::SwitchTab(i)); }
                }
                if ui.add_sized([40.0, 36.0], egui::Button::new(RichText::new("+").size(20.0)).frame(false)).on_hover_text("New tab").clicked() { acts.push(Act::NewTab); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_sized([44.0, 36.0], egui::Button::new(RichText::new("⚙").size(19.0)).frame(false)).on_hover_text("Customize").clicked() { self.show_settings = !self.show_settings; }
                });
            });
        });
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let frame = egui::Frame::new().fill(self.settings.panel).inner_margin(egui::Margin::symmetric(12, 6));
        egui::Panel::top("bar").frame(frame).show(ui, |ui| {
            let h = self.t.snap.head.clone(); let idle = self.busy.is_none() && !self.t.repo.is_empty();
            let dim = self.settings.text.gamma_multiply(0.6);
            let frame_rect = ui.max_rect();
            ui.horizontal(|ui| {
                let top = ui.cursor().top();
                ui.vertical(|ui| {
                    ui.label(RichText::new("repository").color(dim).size(12.0));
                    ui.menu_button(RichText::new(format!("{}  ▾", repo_name(&self.t.repo))).strong().size(19.0), |ui| {
                        for r in self.recent.clone() { if menu_item(ui, &r, true, false) { acts.push(Act::OpenRepo(r)); } }
                        if !self.recent.is_empty() { ui.separator(); }
                        if menu_item(ui, "Open path...", true, false) { acts.push(Act::AskOpen); }
                    });
                });
                if !self.t.repo.is_empty() {
                    ui.label(RichText::new("›").size(22.0).color(dim));
                    ui.vertical(|ui| {
                        ui.label(RichText::new("branch").color(dim).size(12.0));
                        let r = ui.menu_button(RichText::new(format!("{}  ▾", h.branch)).size(19.0), |ui| {
                            ui.set_max_height(380.0);
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                for b in self.t.snap.refs.iter().filter(|b| b.full.starts_with("refs/heads/")) {
                                    if menu_item(ui, if b.head { format!("✔ {}", b.name) } else { format!("   {}", b.name) }, !b.head && idle, false) { acts.push(Act::Run("Checkout", Op::Checkout { name: b.name.clone(), remote: false })); }
                                }
                            });
                        });
                        if let Some(u) = &h.upstream { r.response.on_hover_text(format!("tracking {u}")); }
                    });
                }
                // the action buttons sit in the middle of the bar, whatever the selectors on the left take
                let group_w = 10.0 * 62.0 + 11.0 * 4.0 + 28.0;
                let x0 = (frame_rect.center().x - group_w / 2.0).max(ui.cursor().left() + 24.0);
                let area = Rect::from_min_size(Pos2::new(x0, top), Vec2::new(group_w + 8.0, 56.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Min)), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (can_undo, can_redo) = (!self.t.undo.is_empty() && idle, !self.t.redo.is_empty() && idle);
                if tool_btn(ui, "↶", "Undo", "Go back to where the branch was before the last commit, merge, reset, ...", can_undo) { acts.push(Act::Undo); }
                if tool_btn(ui, "↷", "Redo", "Redo what Undo took back", can_redo) { acts.push(Act::Redo); }
                ui.add_space(14.0);
                if tool_btn(ui, "⟳", "Fetch", "Fetch all remotes (prune)", idle) { acts.push(Act::Run("Fetch", Op::Fetch(None))); }
                if tool_btn(ui, "⇣", &if h.behind > 0 { format!("Pull {}", h.behind) } else { "Pull".into() }, "Pull from upstream", idle) { acts.push(Act::Run("Pull", Op::Pull(String::new()))); }
                if tool_btn(ui, "⇡", &if h.ahead > 0 { format!("Push {}", h.ahead) } else { "Push".into() }, "Push (sets upstream if missing)", idle) { acts.push(Act::Run("Push", Op::Push { branch: None, force: false })); }
                if tool_btn(ui, "⑂", "Branch", "Create and switch to a new branch (from the selected commit, or HEAD)", idle) { acts.push(Act::Name(NameKind::Branch(self.t.sel.clone()))); }
                if tool_btn(ui, "▣", "Stash", "Stash all changes, including untracked", idle) { acts.push(Act::Run("Stash", Op::Stash)); }
                if tool_btn(ui, "▢", "Pop", if h.stashes > 0 { "Pop the latest stash" } else { "No stashes" }, idle && h.stashes > 0) { acts.push(Act::Run("Pop", Op::Pop)); }
                ui.add_space(14.0);
                if tool_btn(ui, ">_", "Terminal", "Open a terminal in the repository folder", !self.t.repo.is_empty()) { acts.push(Act::Terminal); }
                if tool_btn(ui, "♻", "Clean up", "Remove stashes, backup branches and unreachable commits", idle) { acts.push(Act::Cleanup); }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(!self.t.repo.is_empty(), egui::Button::new(RichText::new("🔍").size(20.0)).frame(false)).on_hover_text("Search commits (Ctrl+F)").clicked() { acts.push(Act::SearchOpen); }
                    if ui.add_enabled(idle, egui::Button::new(RichText::new("⟲").size(21.0)).frame(false)).on_hover_text("Reload").clicked() { acts.push(Act::Reload); }
                    if let Some(bz) = self.busy { ui.label(format!("{bz}...")); ui.spinner(); }
                    if let Some(op) = h.op { // right-to-left: Abort, Continue, then the message
                        if ui.add_enabled(idle, egui::Button::new("Abort")).clicked() {
                            acts.push(Act::Popup(confirm("Abort?", vec![B::P("This throws away the operation in progress, including any conflict fixes, and puts your branch back exactly as it was before.".into())], "Abort", "Abort", Op::Abort)));
                        }
                        if ui.add_enabled(idle, egui::Button::new("Continue")).clicked() { acts.push(Act::Run("Continue", Op::Continue)); }
                        ui.colored_label(ORANGE, format!("{} in progress{}", cap(op), if h.conflicts > 0 { format!(" · {} conflicted", h.conflicts) } else { " · conflicts resolved".into() }));
                    }
                });
            });
        });
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let frame = egui::Frame::new().fill(shade(self.settings.bg, 0.8)).inner_margin(egui::Margin::symmetric(10, 4));
        egui::Panel::bottom("status").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                let s = &self.t.snap;
                ui.label(RichText::new(format!("{} branches · {} tags · {} stashes", s.refs.iter().filter(|r| r.full.starts_with("refs/heads/")).count(), s.refs.iter().filter(|r| r.full.starts_with("refs/tags/")).count(), s.stashes.len())).weak().size(12.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new("+").frame(false)).on_hover_text("Zoom in (Ctrl +)").clicked() { acts.push(Act::Zoom(0.1)); }
                    if ui.add(egui::Button::new(format!("🔍 {:.0}%", self.settings.zoom * 100.0)).frame(false)).on_hover_text("Reset zoom").clicked() { acts.push(Act::Zoom(1.0 - self.settings.zoom)); }
                    if ui.add(egui::Button::new("−").frame(false)).on_hover_text("Zoom out (Ctrl -)").clicked() { acts.push(Act::Zoom(-0.1)); }
                });
            });
        });
    }

    pub(super) fn welcome(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("GitMastardy").size(28.0).strong());
            ui.label(RichText::new("Open a repository to get started").weak());
            ui.add_space(14.0);
            if ui.button("Open repository...").clicked() { acts.push(Act::AskOpen); }
            if !self.recent.is_empty() {
                ui.add_space(18.0); ui.label(RichText::new("Recent").weak());
                for r in self.recent.clone() { if ui.link(&r).clicked() { acts.push(Act::OpenRepo(r)); } }
            }
        });
    }
}
