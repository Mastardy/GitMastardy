// Top of the window: repository tabs, selectors + actions, bottom status bar, welcome screen.
use super::*;

// a dropdown that looks like a label: no fill, just the text and a small chevron
fn label_menu(ui: &mut egui::Ui, text: RichText, chevron: Color32, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let b = egui::Button::new(text).frame(false).right_text(RichText::new(ic::DOWN).font(icon(10.0)).color(chevron));
    egui::containers::menu::MenuButton::from_button(b).ui(ui, add).0.on_hover_cursor(HAND)
}

impl App {
    pub(super) fn tabs(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        egui::Panel::top("tabs").frame(egui::Frame::new().fill(BAR).inner_margin(egui::Margin { left: 6, right: 6, top: 4, bottom: 0 })).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if icon_btn(ui, ic::FOLDER, "Open repository...", true) { acts.push(Act::AskOpen); }
                ui.add_space(4.0);
                for i in 0..self.parked.len() {
                    let on = i == self.act; let title = repo_name(self.tab_repo(i));
                    let text = self.settings.text; let col = if on { text } else { dim(text) };
                    let g = ui.painter().layout_no_wrap(title.clone(), FontId::proportional(T_B), col);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new((g.size().x + 64.0).clamp(120.0, 260.0), 32.0), Sense::click()); let resp = resp.on_hover_cursor(HAND);
                    let xr = Rect::from_center_size(Pos2::new(rect.right() - 16.0, rect.center().y), Vec2::splat(20.0));
                    let xresp = ui.interact(xr, ui.make_persistent_id(("tabx", i)), Sense::click()).on_hover_cursor(HAND).on_hover_text("Close tab");
                    let p = ui.painter();
                    // the open tab joins the toolbar below it: same fill, rounded top only
                    let top_r = egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
                    if on { p.rect_filled(rect, top_r, self.settings.panel); p.rect_filled(Rect::from_min_size(rect.left_top() + Vec2::new(10.0, 0.0), Vec2::new(rect.width() - 20.0, 2.0)), 1.0, self.settings.accent); }
                    else if resp.hovered() { p.rect_filled(rect.shrink2(Vec2::new(0.0, 3.0)), 5.0, HOVER); }
                    branch_glyph(p, Pos2::new(rect.left() + 16.0, rect.center().y), 13.0, if on { self.settings.accent } else { col });
                    p.with_clip_rect(Rect::from_min_max(rect.min, Pos2::new(xr.left() - 2.0, rect.bottom()))).galley(Pos2::new(rect.left() + 30.0, rect.center().y - g.size().y / 2.0), g, col);
                    if on || resp.hovered() || xresp.hovered() {
                        if xresp.hovered() { p.rect_filled(xr, 4.0, HOVER); }
                        p.text(xr.center(), Align2::CENTER_CENTER, ic::CLOSE, icon(9.0), col);
                    }
                    resp.clone().on_hover_text(self.tab_repo(i));
                    if xresp.clicked() || resp.middle_clicked() { acts.push(Act::CloseTab(i)); } else if resp.clicked() && !on { acts.push(Act::SwitchTab(i)); }
                }
                if icon_btn(ui, ic::ADD, "New tab", true) { acts.push(Act::NewTab); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_btn(ui, ic::GEAR, "Customize colours and sizes", true) { self.show_settings = !self.show_settings; }
                });
            });
        });
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let frame = egui::Frame::new().fill(self.settings.panel).inner_margin(egui::Margin::symmetric(12, 4));
        egui::Panel::top("bar").frame(frame).show(ui, |ui| {
            let h = self.t.snap.head.clone(); let idle = self.busy.is_none() && !self.t.repo.is_empty();
            let dimc = dim(self.settings.text);
            let frame_rect = ui.max_rect();
            ui.horizontal(|ui| {
                let top = ui.cursor().top();
                // repository › branch, as a breadcrumb: small caption over a large selector
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new("Repository").size(T_S).color(dimc));
                    label_menu(ui, RichText::new(repo_name(&self.t.repo)).font(disp(T_H + 2.0)), dimc, |ui| {
                        for r in self.recent.clone() { if menu_item(ui, &r, true, false) { acts.push(Act::OpenRepo(r)); } }
                        if !self.recent.is_empty() { ui.separator(); }
                        if menu_item(ui, "Open path...", true, false) { acts.push(Act::AskOpen); }
                    });
                });
                if !self.t.repo.is_empty() {
                    ui.add_space(2.0);
                    ui.label(RichText::new(ic::RIGHT).font(icon(10.0)).color(dimc));
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new("Branch").size(T_S).color(dimc));
                        let r = label_menu(ui, RichText::new(&h.branch).font(disp(T_H + 2.0)).color(self.settings.accent), dimc, |ui| {
                            ui.set_max_height(380.0);
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                for b in self.t.snap.refs.iter().filter(|b| b.full.starts_with("refs/heads/")) {
                                    if menu_item(ui, if b.head { format!("{}  (checked out)", b.name) } else { b.name.clone() }, !b.head && idle, false) { acts.push(Act::Run("Checkout", Op::Checkout { name: b.name.clone(), remote: false })); }
                                }
                            });
                        });
                        if let Some(u) = &h.upstream { r.on_hover_text(format!("Tracking {u}. Click to switch branch.")); }
                    });
                }
                // the action buttons sit in the middle of the bar, whatever the selectors on the left take
                let group_w = 10.0 * 58.0 + 9.0 * 2.0 + 2.0 * 17.0;
                let x0 = (frame_rect.center().x - group_w / 2.0).max(ui.cursor().left() + 24.0);
                let area = Rect::from_min_size(Pos2::new(x0, top), Vec2::new(group_w + 8.0, 48.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let sep = |ui: &mut egui::Ui| { ui.add_space(7.0); let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 28.0), Sense::hover()); ui.painter().rect_filled(r, 0.0, LINE); ui.add_space(7.0); };
                    let (can_undo, can_redo) = (!self.t.undo.is_empty() && idle, !self.t.redo.is_empty() && idle);
                    if tool_btn(ui, ic::UNDO, "Undo", "Go back to where the branch was before the last commit, merge, reset, ...", can_undo) { acts.push(Act::Undo); }
                    if tool_btn(ui, ic::REDO, "Redo", "Redo what Undo took back", can_redo) { acts.push(Act::Redo); }
                    sep(ui);
                    if tool_btn(ui, ic::FETCH, "Fetch", "Fetch all remotes (prune)", idle) { acts.push(Act::Run("Fetch", Op::Fetch(None))); }
                    if tool_btn(ui, ic::PULL, &if h.behind > 0 { format!("Pull {}", h.behind) } else { "Pull".into() }, "Pull from upstream", idle) { acts.push(Act::Run("Pull", Op::Pull(String::new()))); }
                    if tool_btn(ui, ic::PUSH, &if h.ahead > 0 { format!("Push {}", h.ahead) } else { "Push".into() }, "Push (sets upstream if missing)", idle) { acts.push(Act::Run("Push", Op::Push { branch: None, force: false })); }
                    if tool_btn(ui, ic::BRANCH, "Branch", "Create and switch to a new branch (from the selected commit, or HEAD)", idle) { acts.push(Act::Name(NameKind::Branch(self.t.sel.clone()))); }
                    if tool_btn(ui, ic::STASH, "Stash", "Stash all changes, including untracked", idle) { acts.push(Act::Run("Stash", Op::Stash)); }
                    if tool_btn(ui, ic::POP, "Pop", if h.stashes > 0 { "Pop the latest stash" } else { "No stashes" }, idle && h.stashes > 0) { acts.push(Act::Run("Pop", Op::Pop)); }
                    sep(ui);
                    if tool_btn(ui, ic::TERM, "Terminal", "Show or hide the terminal in the repository folder", !self.t.repo.is_empty()) { acts.push(Act::Terminal); }
                    if tool_btn(ui, ic::CLEAN, "Clean up", "Remove stashes, backup branches and unreachable commits", idle) { acts.push(Act::Cleanup); }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_btn(ui, ic::SEARCH, "Search commits (Ctrl+F)", !self.t.repo.is_empty()) { acts.push(Act::SearchOpen); }
                    if icon_btn(ui, ic::RELOAD, "Reload", idle) { acts.push(Act::Reload); }
                    if let Some(bz) = self.busy { ui.label(RichText::new(format!("{bz}...")).color(dimc)); ui.spinner(); }
                    if let Some(op) = h.op { // right-to-left: Abort, Continue, then the message
                        if ui.add_enabled(idle, egui::Button::new(RichText::new("Abort").color(DANGER))).clicked() {
                            acts.push(Act::Popup(confirm("Abort?", vec![B::P("This throws away the operation in progress, including any conflict fixes, and puts your branch back exactly as it was before.".into())], &format!("Abort {op}"), "Abort", Op::Abort)));
                        }
                        if ui.add_enabled(idle, primary("Continue", idle, self.settings.accent)).clicked() { acts.push(Act::Run("Continue", Op::Continue)); }
                        ui.colored_label(ORANGE, format!("{} in progress: {}", cap(op), if h.conflicts > 0 { format!("{} conflicted", h.conflicts) } else { "conflicts resolved".into() }));
                    }
                });
            });
        });
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let frame = egui::Frame::new().fill(BAR).inner_margin(egui::Margin::symmetric(10, 1));
        egui::Panel::bottom("status").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                let s = &self.t.snap; let pl = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
                let (b, t) = (s.refs.iter().filter(|r| r.full.starts_with("refs/heads/")).count(), s.refs.iter().filter(|r| r.full.starts_with("refs/tags/")).count());
                ui.label(RichText::new(format!("{}, {}, {}", pl(b, "branch").replace("branchs", "branches"), pl(t, "tag"), pl(s.stashes.len(), "stash").replace("stashs", "stashes"))).size(T_S).color(dim(self.settings.text)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if icon_btn(ui, ic::ZOOM_IN, "Zoom in (Ctrl +)", true) { acts.push(Act::Zoom(0.1)); }
                    if ui.add(egui::Button::new(RichText::new(format!("{:.0}%", self.settings.zoom * 100.0)).size(T_S)).frame(false)).on_hover_text("Reset zoom to 100%").clicked() { acts.push(Act::Zoom(1.0 - self.settings.zoom)); }
                    if icon_btn(ui, ic::ZOOM_OUT, "Zoom out (Ctrl -)", true) { acts.push(Act::Zoom(-0.1)); }
                });
            });
        });
    }

    pub(super) fn welcome(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        ui.add_space(ui.available_height() * 0.22);
        ui.vertical_centered(|ui| {
            ui.set_max_width(420.0);
            ui.label(RichText::new("GitMastardy").font(disp(28.0)).color(self.settings.accent));
            ui.add_space(4.0);
            ui.label(RichText::new("Open a repository to see its history and changes.").color(dim(self.settings.text)));
            ui.add_space(16.0);
            if ui.add(primary("Open repository...", true, self.settings.accent).min_size(Vec2::new(180.0, 32.0))).clicked() { acts.push(Act::AskOpen); }
            if !self.recent.is_empty() {
                ui.add_space(24.0); ui.label(RichText::new("Recent").font(disp(T_B)).color(dim(self.settings.text))); ui.add_space(4.0);
                for r in self.recent.clone() {
                    if ui.add(egui::Button::new(RichText::new(repo_name(&r)).strong()).frame(false)).on_hover_text(&r).clicked() { acts.push(Act::OpenRepo(r)); }
                }
            }
        });
    }
}
