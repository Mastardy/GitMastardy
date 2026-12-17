// Drawing. Widgets only push `Act`s; main.rs applies them after the frame, so no git runs while drawing.
use super::*;

const ORANGE: Color32 = Color32::from_rgb(255, 170, 60);
const INK: Color32 = Color32::from_rgb(18, 20, 26);

fn avatar(p: &egui::Painter, c: Pos2, r: f32, name: &str, round: bool) {
    let col = name_color(name);
    if round { p.circle_filled(c, r, col); } else { p.rect_filled(Rect::from_center_size(c, Vec2::splat(r * 2.0)), r * 0.3, col); }
    p.text(c, Align2::CENTER_CENTER, initials(name), FontId::proportional(r * 0.95), INK);
}
// a label chip; None when it would not fit before `limit`
fn pill(p: &egui::Painter, x: f32, ym: f32, text: &str, bg: Color32, fg: Color32, limit: f32) -> Option<f32> {
    let g = p.layout_no_wrap(text.to_string(), FontId::proportional(11.5), fg);
    let b = Rect::from_min_size(Pos2::new(x, ym - g.size().y / 2.0 - 2.0), g.size() + Vec2::new(10.0, 4.0));
    if b.right() > limit { return None; }
    p.rect_filled(b, 4.0, bg); p.galley(b.min + Vec2::new(5.0, 2.0), g, fg); Some(b.width())
}
fn tool_btn(ui: &mut egui::Ui, icon: &str, label: &str, tip: &str, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(54.0, 46.0), if on { Sense::click() } else { Sense::hover() });
    let p = ui.painter(); if on && resp.hovered() { p.rect_filled(rect, 5.0, Color32::from_white_alpha(16)); }
    let col = if on { ui.visuals().text_color() } else { Color32::from_white_alpha(70) };
    p.text(Pos2::new(rect.center().x, rect.top() + 16.0), Align2::CENTER_CENTER, icon, FontId::proportional(19.0), col);
    p.text(Pos2::new(rect.center().x, rect.bottom() - 9.0), Align2::CENTER_CENTER, label, FontId::proportional(11.0), col.gamma_multiply(0.85));
    resp.on_hover_text(tip).clicked() && on
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        let mut acts: Vec<Act> = vec![];
        let z = ctx.zoom_factor(); if (z - self.settings.zoom).abs() > 0.001 { self.settings.zoom = z; self.settings.save(); } // keyboard zoom
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) { acts.push(Act::SearchOpen); }
self.tabs(ui, &mut acts);
        self.toolbar(ui, &mut acts);
        self.status_bar(ui, &mut acts);
        let has_repo = !self.t.repo.is_empty();
        if has_repo {
            egui::Panel::left("left").default_size(250.0).min_size(180.0).show(ui, |ui| self.left(ui, &mut acts));
            egui::Panel::right("right").default_size(360.0).min_size(260.0).show(ui, |ui| self.right(ui, &mut acts));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(self.settings.bg)).show(ui, |ui| {
            if !has_repo { self.welcome(ui, &mut acts); } else if self.t.cur.is_some() { self.viewer(ui, &mut acts); } else { self.graph(ui, &mut acts); }
        });
        self.progress_ui(&ctx); self.popup_ui(&ctx); self.settings_ui(&ctx); self.toasts_ui(&ctx);
        for a in acts { self.apply(a); }
        if self.busy.is_some() { ctx.request_repaint_after(Duration::from_millis(100)); }
    }
}

impl App {
    // ----- top: repository tabs -----
    fn tabs(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for i in 0..self.parked.len() {
                    let on = i == self.act; let title = repo_name(self.tab_repo(i));
                    let col = if on { ui.visuals().text_color() } else { ui.visuals().text_color().gamma_multiply(0.65) };
                    let g = ui.painter().layout_no_wrap(title.clone(), FontId::proportional(13.0), col);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new((g.size().x + 54.0).max(120.0), 30.0), Sense::click());
                    let xr = Rect::from_center_size(Pos2::new(rect.right() - 15.0, rect.center().y), Vec2::splat(20.0));
                    let xresp = ui.interact(xr, ui.make_persistent_id(("tabx", i)), Sense::click());
                    let p = ui.painter();
                    if on { p.rect_filled(rect, egui::CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, self.settings.bg); p.rect_filled(Rect::from_min_size(rect.left_top(), Vec2::new(rect.width(), 2.0)), 0.0, self.settings.accent); }
                    else if resp.hovered() { p.rect_filled(rect, 6.0, Color32::from_white_alpha(10)); }
                    p.text(Pos2::new(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, "⑂", FontId::proportional(13.0), col);
                    p.text(Pos2::new(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, &title, FontId::proportional(13.0), col);
                    if xresp.hovered() { p.circle_filled(xr.center(), 9.0, Color32::from_white_alpha(22)); }
                    p.text(xr.center(), Align2::CENTER_CENTER, "✕", FontId::proportional(10.0), col);
                    resp.clone().on_hover_text(self.tab_repo(i));
                    if xresp.clicked() || resp.middle_clicked() { acts.push(Act::CloseTab(i)); } else if resp.clicked() && !on { acts.push(Act::SwitchTab(i)); }
                }
                if ui.add(egui::Button::new(RichText::new("+").size(16.0)).frame(false)).on_hover_text("New tab").clicked() { acts.push(Act::NewTab); }
            });
        });
    }

    // ----- top: repository / branch selectors and actions -----
    fn toolbar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        egui::Panel::top("bar").show(ui, |ui| {
            let h = self.t.snap.head.clone(); let idle = self.busy.is_none() && !self.t.repo.is_empty();
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("repository").weak().size(10.5));
                    ui.menu_button(RichText::new(format!("{}  ▾", repo_name(&self.t.repo))).strong().size(16.0), |ui| {
                        for r in self.recent.clone() { if menu_item(ui, &r, true, false) { acts.push(Act::OpenRepo(r)); } }
                        if !self.recent.is_empty() { ui.separator(); }
                        if menu_item(ui, "Open path...", true, false) { acts.push(Act::AskOpen); }
                    });
                });
                if !self.t.repo.is_empty() {
                    ui.label(RichText::new("›").size(18.0).weak());
                    ui.vertical(|ui| {
                        ui.label(RichText::new("branch").weak().size(10.5));
                        let r = ui.menu_button(RichText::new(format!("{}  ▾", h.branch)).strong().size(16.0), |ui| {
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
                ui.add_space(14.0);
                let (can_undo, can_redo) = (!self.t.undo.is_empty() && idle, !self.t.redo.is_empty() && idle);
                if tool_btn(ui, "↶", "Undo", "Go back to where the branch was before the last commit, merge, reset, ...", can_undo) { acts.push(Act::Undo); }
                if tool_btn(ui, "↷", "Redo", "Redo what Undo took back", can_redo) { acts.push(Act::Redo); }
                ui.add_space(10.0);
                if tool_btn(ui, "⟳", "Fetch", "Fetch all remotes (prune)", idle) { acts.push(Act::Run("Fetch", Op::Fetch(None))); }
                if tool_btn(ui, "⇣", &if h.behind > 0 { format!("Pull {}", h.behind) } else { "Pull".into() }, "Pull from upstream", idle) { acts.push(Act::Run("Pull", Op::Pull(String::new()))); }
                if tool_btn(ui, "⇡", &if h.ahead > 0 { format!("Push {}", h.ahead) } else { "Push".into() }, "Push (sets upstream if missing)", idle) { acts.push(Act::Run("Push", Op::Push { branch: None, force: false })); }
                if tool_btn(ui, "⑂", "Branch", "Create and switch to a new branch (from the selected commit, or HEAD)", idle) { acts.push(Act::Name(NameKind::Branch(self.t.sel.clone()))); }
                if tool_btn(ui, "▣", "Stash", "Stash all changes, including untracked", idle) { acts.push(Act::Run("Stash", Op::Stash)); }
                if tool_btn(ui, "▢", "Pop", if h.stashes > 0 { "Pop the latest stash" } else { "No stashes" }, idle && h.stashes > 0) { acts.push(Act::Run("Pop", Op::Pop)); }
                if tool_btn(ui, "♻", "Clean up", "Remove stashes, backup branches and unreachable commits", idle) { acts.push(Act::Cleanup); }
                if let Some(op) = h.op {
                    ui.separator();
                    ui.colored_label(ORANGE, format!("{} in progress{}", cap(op), if h.conflicts > 0 { format!(" · {} conflicted", h.conflicts) } else { " · conflicts resolved".into() }));
                    if ui.add_enabled(idle, egui::Button::new("Continue")).clicked() { acts.push(Act::Run("Continue", Op::Continue)); }
                    if ui.add_enabled(idle, egui::Button::new("Abort")).clicked() {
                        acts.push(Act::Popup(confirm("Abort?", vec![B::P("This throws away the operation in progress, including any conflict fixes, and puts your branch back exactly as it was before.".into())], "Abort", "Abort", Op::Abort)));
                    }
                }
                if let Some(bz) = self.busy { ui.spinner(); ui.label(format!("{bz}...")); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("☰").size(18.0)).frame(false)).on_hover_text("Customize").clicked() { self.show_settings = !self.show_settings; }
                    if ui.add_enabled(idle, egui::Button::new(RichText::new("⟲").size(18.0)).frame(false)).on_hover_text("Reload").clicked() { acts.push(Act::Reload); }
                    if ui.add_enabled(!self.t.repo.is_empty(), egui::Button::new(RichText::new("🔍").size(16.0)).frame(false)).on_hover_text("Search commits (Ctrl+F)").clicked() { acts.push(Act::SearchOpen); }
                });
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                let s = &self.t.snap;
                ui.label(RichText::new(format!("{} branches · {} tags · {} stashes", s.refs.iter().filter(|r| r.full.starts_with("refs/heads/")).count(), s.refs.iter().filter(|r| r.full.starts_with("refs/tags/")).count(), s.stashes.len())).weak().size(11.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new("+").frame(false)).on_hover_text("Zoom in (Ctrl +)").clicked() { acts.push(Act::Zoom(0.1)); }
                    if ui.add(egui::Button::new(format!("{:.0}%", self.settings.zoom * 100.0)).frame(false)).on_hover_text("Reset zoom").clicked() { acts.push(Act::Zoom(1.0 - self.settings.zoom)); }
                    if ui.add(egui::Button::new("−").frame(false)).on_hover_text("Zoom out (Ctrl -)").clicked() { acts.push(Act::Zoom(-0.1)); }
                });
            });
        });
    }

    fn welcome(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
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

    // ----- left: collapsible branches, remotes, stashes, tags, submodules -----
    fn sec_head(&self, ui: &mut egui::Ui, key: &str, icon: &str, count: String, acts: &mut Vec<Act>) -> bool {
        let open = self.open_secs.contains(key);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
        let p = ui.painter(); if resp.hovered() { p.rect_filled(rect, 4.0, Color32::from_white_alpha(10)); }
        let c = ui.visuals().text_color(); let cy = rect.center().y;
        p.text(Pos2::new(rect.left() + 8.0, cy), Align2::LEFT_CENTER, if open { "▾" } else { "▸" }, FontId::proportional(12.0), c.gamma_multiply(0.7));
        p.text(Pos2::new(rect.left() + 26.0, cy), Align2::LEFT_CENTER, icon, FontId::proportional(14.0), c.gamma_multiply(0.8));
        p.text(Pos2::new(rect.left() + 48.0, cy), Align2::LEFT_CENTER, key, FontId::proportional(12.5), c);
        p.text(Pos2::new(rect.right() - 8.0, cy), Align2::RIGHT_CENTER, count, FontId::proportional(12.0), c.gamma_multiply(0.6));
        if resp.clicked() { acts.push(Act::Sec(key.to_string())); }
        open
    }
    fn left(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Viewing {}/{}", self.t.snap.commits.len(), self.t.snap.total)).weak());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { if !self.t.hidden.is_empty() && ui.link("Show All").clicked() { acts.push(Act::ShowAll); } });
        });
        ui.add(egui::TextEdit::singleline(&mut self.t.filter).hint_text("🔍 Filter").desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let f = self.t.filter.to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let hb = self.br(); let accent = self.settings.accent;
            let hit = |name: &str| f.is_empty() || name.to_lowercase().contains(&f);
            let shown = |v: &[&RefInfo]| format!("{}/{}", v.iter().filter(|b| !self.t.hidden.contains(&b.full)).count(), v.len());
            // LOCAL
            let local: Vec<&RefInfo> = self.t.snap.refs.iter().filter(|b| b.full.starts_with("refs/heads/")).collect();
            if self.sec_head(ui, "LOCAL", "▭", shown(&local), acts) {
                for b in local.iter().filter(|b| hit(&b.name)) { self.ref_row(ui, b, 'l', &b.name, &hb, acts); }
            }
            // REMOTE: each remote expands on its own
            let remote_refs: Vec<&RefInfo> = self.t.snap.refs.iter().filter(|b| b.remote.is_some()).collect();
            if self.sec_head(ui, "REMOTE", "☁", shown(&remote_refs), acts) {
                for rm in self.t.snap.remotes.clone() {
                    let key = format!("R:{rm}"); let open = self.open_secs.contains(&key) || !f.is_empty();
                    let list: Vec<&RefInfo> = remote_refs.iter().copied().filter(|b| b.remote.as_deref() == Some(rm.as_str())).collect();
                    ui.indent(("rm", &rm), |ui| {
                        let r = ui.selectable_label(false, RichText::new(format!("{} {rm}  ({})", if open { "▾" } else { "▸" }, list.len())).strong()).on_hover_text(format!("remote {rm} (right-click for actions)"));
                        if r.clicked() { acts.push(Act::Sec(key.clone())); }
                        r.context_menu(|ui| {
                            if menu_item(ui, format!("Fetch {rm}"), true, false) { acts.push(Act::Run("Fetch", Op::Fetch(Some(rm.clone())))); }
                            if menu_item(ui, "Copy name", true, false) { acts.push(Act::Copy(rm.clone())); }
                        });
                        if open {
                            if list.is_empty() { ui.label(RichText::new("   no branches fetched").weak()); }
                            for b in list.iter().filter(|b| hit(&b.name)) { ui.indent(("rb", &b.name), |ui| self.ref_row(ui, b, 'r', &b.short, &hb, acts)); }
                        }
                    });
                }
            }
            // STASHES
            if !self.t.snap.stashes.is_empty() && self.sec_head(ui, "STASHES", "▣", self.t.snap.stashes.len().to_string(), acts) {
                for s in &self.t.snap.stashes {
                    let label = s.msg.strip_prefix("On ").and_then(|x| x.split_once(": ")).map(|x| x.1).unwrap_or(&s.msg);
                    let on = self.t.sel.as_deref() == Some(s.hash.as_str());
                    let r = ui.selectable_label(on, RichText::new(label).color(if on { accent } else { self.settings.text })).on_hover_text(format!("{}: {} (click to see files, right-click for actions)", s.rf, s.msg));
                    if r.clicked() { acts.push(Act::Select(Some(s.hash.clone()))); }
                    r.context_menu(|ui| {
                        if menu_item(ui, "Apply (keep stash)", true, false) { acts.push(Act::Run("Stash apply", Op::StashApply { i: s.i, pop: false })); }
                        if menu_item(ui, "Pop (apply and drop)", true, false) { acts.push(Act::Run("Stash pop", Op::StashApply { i: s.i, pop: true })); }
                        ui.separator();
                        if menu_item(ui, "Drop...", true, true) { acts.push(Act::Popup(confirm("Drop stash?", vec![B::P(format!("Permanently drop {}: {}?", s.rf, s.msg))], "Drop", "Stash drop", Op::StashDrop(s.i)))); }
                    });
                }
            }
            // TAGS
            let tags: Vec<&RefInfo> = self.t.snap.refs.iter().filter(|b| b.full.starts_with("refs/tags/")).collect();
            if self.sec_head(ui, "TAGS", "◆", shown(&tags), acts) {
                let shown: Vec<&&RefInfo> = tags.iter().filter(|b| hit(&b.name)).collect();
                for b in shown.iter().take(300) { self.ref_row(ui, b, 't', &b.name, &hb, acts); }
                if shown.len() > 300 { ui.label(RichText::new(format!("... and {} more, use the filter", shown.len() - 300)).weak()); }
            }
            // SUBMODULES
            if !self.t.snap.subs.is_empty() && self.sec_head(ui, "SUBMODULES", "▦", self.t.snap.subs.len().to_string(), acts) {
                for s in &self.t.snap.subs {
                    let note = match s.state { '-' => "  not initialised", '+' => "  out of date", 'U' => "  conflict", _ => "" };
                    ui.label(RichText::new(format!("{}  {}{}", s.path, s.sha, note)).color(if s.state == ' ' { self.settings.text } else { ORANGE })).on_hover_text(&s.path);
                }
                if ui.add_enabled(self.busy.is_none(), egui::Button::new("Update submodules").small()).clicked() { acts.push(Act::Run("Submodules", Op::SubmoduleUpdate)); }
            }
        });
    }
    fn ref_row(&self, ui: &mut egui::Ui, b: &RefInfo, t: char, label: &str, hb: &str, acts: &mut Vec<Act>) {
        let hidden = self.t.hidden.contains(&b.full);
        let trk = if t == 'l' && !b.track.is_empty() { format!("  {}", if b.track == "gone" { "gone".into() } else { b.track.replace("ahead ", "↑").replace("behind ", "↓").replace(", ", " ") }) } else { String::new() };
        let mut rt = RichText::new(format!("{label}{trk}")); if b.head { rt = rt.strong().color(self.settings.accent); } if hidden { rt = rt.weak(); }
        let tip = format!("{}{}{}", b.name, if b.upstream.is_empty() { String::new() } else { format!(" -> {}", b.upstream) }, if b.head || t == 't' { "" } else { " (double-click to check out)" });
        let r = ui.horizontal(|ui| {
            let eye = ui.add(egui::Label::new(RichText::new(if hidden { "○" } else { "●" }).color(if hidden { Color32::from_white_alpha(70) } else { self.settings.add }).size(11.0)).sense(Sense::click()))
                .on_hover_text(if hidden { "Hidden from the graph: click to show" } else { "Shown in the graph: click to hide" });
            if eye.clicked() { acts.push(Act::ToggleHide(b.full.clone())); }
            ui.selectable_label(false, rt).on_hover_text(tip)
        }).inner;
        if r.clicked() { acts.push(Act::Reveal(b.name.clone())); }
        if r.double_clicked() && !b.head && t != 't' { acts.push(Act::Run("Checkout", Op::Checkout { name: b.name.clone(), remote: t == 'r' })); }
        let n = b.name.clone();
        r.context_menu(|ui| {
            let merge = |ui: &mut egui::Ui, acts: &mut Vec<Act>, off: bool| {
                if menu_item(ui, format!("Merge {n} into {hb}"), !off, false) { acts.push(Act::Run("Merge", Op::Merge { rf: n.clone(), unrelated: false })); }
                if t != 't' && menu_item(ui, format!("Rebase {hb} onto {n}"), !off, false) { acts.push(Act::Run("Rebase", Op::Rebase(n.clone()))); }
            };
            let newb = |ui: &mut egui::Ui, acts: &mut Vec<Act>| { if menu_item(ui, format!("New branch from {n}..."), true, false) { acts.push(Act::Name(NameKind::Branch(Some(n.clone())))); } };
            match t {
                'l' => {
                    if menu_item(ui, if b.head { "Checked out" } else { "Checkout" }, !b.head, false) { acts.push(Act::Run("Checkout", Op::Checkout { name: n.clone(), remote: false })); }
                    ui.separator(); merge(ui, acts, b.head); ui.separator();
                    if menu_item(ui, if b.upstream.is_empty() { "Push (publish)".to_string() } else { format!("Push to {}", b.upstream) }, true, false) { acts.push(Act::Run("Push", Op::Push { branch: Some(n.clone()), force: false })); }
                    newb(ui, acts);
                    if menu_item(ui, "Rename...", true, false) { acts.push(Act::Name(NameKind::Rename(n.clone()))); }
                    ui.separator();
                    if menu_item(ui, "Delete...", !b.head, true) { acts.push(Act::Popup(confirm("Delete branch?", vec![B::P(format!("Delete local branch {n}?")), B::Weak("The remote branch, if any, is not touched.".into())], "Delete", "Delete branch", Op::DeleteBranch { name: n.clone(), force: false }))); }
                }
                'r' => {
                    if menu_item(ui, "Checkout as local branch", true, false) { acts.push(Act::Run("Checkout", Op::Checkout { name: n.clone(), remote: true })); }
                    ui.separator(); merge(ui, acts, false); ui.separator(); newb(ui, acts); ui.separator();
                    if menu_item(ui, format!("Delete from {}...", b.remote.clone().unwrap_or_default()), true, true) {
                        acts.push(Act::Popup(confirm("Delete remote branch?", vec![B::P(format!("Delete {} on the remote {}?", b.short, b.remote.clone().unwrap_or_default())), B::P("This removes it from the server for everyone. Your local branches are not touched.".into())], "Delete from remote", "Delete remote branch", Op::DeleteRemoteBranch(n.clone()))));
                    }
                }
                _ => {
                    newb(ui, acts); merge(ui, acts, false); ui.separator();
                    if menu_item(ui, "Push tag", true, false) { acts.push(Act::Run("Push tag", Op::PushTag(n.clone()))); }
                    if menu_item(ui, "Delete tag...", true, true) { acts.push(Act::Popup(confirm("Delete tag?", vec![B::P(format!("Delete local tag {n}?"))], "Delete", "Delete tag", Op::DeleteTag(n.clone())))); }
                }
            }
            ui.separator();
            if menu_item(ui, "Copy name", true, false) { acts.push(Act::Copy(n.clone())); }
        });
    }

    // ----- right: commit details, or working changes -----
    fn right(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let bg = self.settings.bg;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if let Some(h) = self.t.sel.clone() {
                ui.horizontal(|ui| {
                    if ui.small_button("←").on_hover_text("Back to working changes").clicked() { acts.push(Act::Select(None)); }
                    ui.label(RichText::new(format!("commit: {}", &h[..h.len().min(7)])).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { if ui.small_button("Copy").on_hover_text("Copy full hash").clicked() { acts.push(Act::Copy(h.clone())); } });
                });
                ui.add_space(4.0);
                if let Some(d) = self.t.details.clone() {
                    let (head, rest) = d.body.split_once('\n').map(|(a, b)| (a.to_string(), b.trim().to_string())).unwrap_or((d.body.clone(), String::new()));
                    egui::Frame::new().fill(bg).corner_radius(6.0).inner_margin(10.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical().id_salt("msg").max_height(150.0).show(ui, |ui| {
                            ui.label(RichText::new(head).size(15.0).strong());
                            if !rest.is_empty() { ui.add_space(4.0); ui.label(RichText::new(rest).weak()); }
                        });
                    });
                    ui.add_space(8.0);
                    let person = |ui: &mut egui::Ui, name: &str, verb: &str, date: &str| {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover()); avatar(ui.painter(), rect.center(), 18.0, name, false);
                            ui.vertical(|ui| { ui.label(RichText::new(name).strong()); ui.label(RichText::new(format!("{verb} @ {}", pretty_date(date))).weak().size(12.0)); });
                        });
                    };
                    person(ui, &d.author, "authored", &d.author_date);
                    if d.committer != d.author || d.committer_date != d.author_date { ui.add_space(4.0); person(ui, &d.committer, "committed", &d.committer_date); }
                    if !d.parents.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(if d.parents.len() > 1 { "parents:" } else { "parent:" }).weak());
                            for p in &d.parents { let known = self.t.snap.commits.iter().any(|c| c.hash == *p);
                                let r = ui.add_enabled(known, egui::Link::new(&p[..p.len().min(7)])).on_hover_text(if known { "Go to this commit" } else { "Not in the loaded history" });
                                if r.clicked() { if let Some(i) = self.t.snap.commits.iter().position(|c| c.hash == *p) { acts.push(Act::Select(Some(p.clone()))); self.t.scroll_to = Some(i); } } }
                        });
                    }
                }
                ui.add_space(6.0); ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("✎ {} {}", self.t.files.len(), if self.t.all_files { "files" } else { "modified" })).color(ORANGE));
                });
                ui.horizontal(|ui| {
                    if ui.small_button(if self.sort_desc { "⇅ Z-A" } else { "⇅ A-Z" }).on_hover_text("Sort order").clicked() { acts.push(Act::SortToggle); }
                    if ui.selectable_label(self.path_mode, "≡ Path").clicked() { acts.push(Act::PathMode(true)); }
                    if ui.selectable_label(!self.path_mode, "▤ Tree").clicked() { acts.push(Act::PathMode(false)); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut all = self.t.all_files; if ui.checkbox(&mut all, "View all files").changed() { acts.push(Act::AllFiles(all)); }
                    });
                });
                ui.add_space(4.0);
                if self.path_mode { self.flat_list(ui, acts); } else { self.tree(ui, &self.t.files, 'c', acts); }
            } else {
                let u: Vec<Entry> = self.t.snap.status.iter().filter(|e| e.unstaged()).cloned().collect();
                let s: Vec<Entry> = self.t.snap.status.iter().filter(|e| e.staged()).cloned().collect();
                ui.horizontal(|ui| {
                    ui.strong(format!("Unstaged ({})", u.len()));
                    if !u.is_empty() && ui.small_button("Stage all").clicked() { acts.push(Act::Run("Stage", Op::Stage(u.iter().map(|e| e.file.clone()).collect()))); }
                });
                self.tree(ui, &u, 'u', acts);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.strong(format!("Staged ({})", s.len()));
                    if !s.is_empty() && ui.small_button("Unstage all").clicked() { acts.push(Act::Run("Unstage", Op::Unstage(s.iter().map(|e| e.file.clone()).collect()))); }
                });
                self.tree(ui, &s, 's', acts);
                ui.add_space(8.0);
                ui.add(egui::TextEdit::multiline(&mut self.t.msg).hint_text("Commit message").desired_rows(3).desired_width(f32::INFINITY));
                let ok = !s.is_empty() && !self.t.msg.trim().is_empty() && self.busy.is_none();
                if ui.add_enabled(ok, egui::Button::new(format!("Commit {} file{}", s.len(), if s.len() == 1 { "" } else { "s" }))).clicked() { acts.push(Act::Run("Commit", Op::Commit(self.t.msg.clone()))); }
            }
        });
    }
    // commit files as a sorted flat list: dim folder, bright file name
    fn flat_list(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let hash = self.t.sel.clone().unwrap_or_default();
        let mut idx: Vec<usize> = (0..self.t.files.len()).collect();
        idx.sort_by(|a, b| self.t.files[*a].file.to_lowercase().cmp(&self.t.files[*b].file.to_lowercase()));
        if self.sort_desc { idx.reverse(); }
        for i in idx.into_iter().take(2000) {
            let e = &self.t.files[i]; let letter = e.code[0];
            let color = match letter { 'A' | '?' => self.settings.add, 'D' => self.settings.del, 'U' => ORANGE, ' ' => Color32::GRAY, _ => Color32::from_rgb(230, 190, 100) };
            let (dir, name) = match e.file.rfind('/') { Some(k) => (&e.file[..=k], &e.file[k + 1..]), None => ("", e.file.as_str()) };
            let src = Src::Commit(hash.clone()); let on = self.t.cur.as_ref().map_or(false, |c| c.file == e.file && c.src == src);
            let r = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new(if letter == ' ' { "·".to_string() } else { letter.to_string() }).monospace().color(color)); ui.add_space(8.0);
                let g = ui.painter().layout_no_wrap(dir.to_string(), FontId::proportional(13.0), Color32::GRAY);
                if !dir.is_empty() { ui.label(RichText::new(dir).weak()); }
                let _ = g;
                ui.selectable_label(on, name)
            }).inner.on_hover_text(&e.file);
            if r.clicked() { acts.push(Act::OpenFile(e.file.clone(), src, false)); }
        }
    }
    fn tree(&self, ui: &mut egui::Ui, list: &[Entry], kind: char, acts: &mut Vec<Act>) { let root = build_tree(list); self.tree_node(ui, &root, "", kind, list, acts); }
    fn tree_node(&self, ui: &mut egui::Ui, node: &Node, base: &str, kind: char, list: &[Entry], acts: &mut Vec<Act>) {
        for (name, child) in &node.dirs {
            let (mut d, mut label, mut path) = (child, name.clone(), format!("{base}{name}/"));
            while d.files.is_empty() && d.dirs.len() == 1 { let (k, v) = d.dirs.iter().next().unwrap(); label = format!("{label}/{k}"); path = format!("{path}{k}/"); d = v; } // a/b/c/ shows as one row
            let key = format!("{kind}:{path}"); let shut = self.t.collapsed.contains(&key);
            let items: Vec<&Entry> = list.iter().filter(|e| in_dir(&e.file, &path)).collect();
            let r = ui.horizontal(|ui| {
                let r = ui.selectable_label(false, format!("{} {}  ({})", if shut { "▸" } else { "▾" }, label, d.n)).on_hover_text(&path);
                if r.clicked() { acts.push(Act::Dir(key.clone())); }
                if kind != 'c' {
                    let stage = kind == 'u';
                    if ui.small_button(if stage { "+" } else { "-" }).on_hover_text(if stage { "Stage folder" } else { "Unstage folder" }).clicked() {
                        let fs: Vec<String> = items.iter().filter(|e| if stage { e.unstaged() } else { e.staged() }).map(|e| e.file.clone()).collect();
                        if !fs.is_empty() { acts.push(if stage { Act::Run("Stage", Op::Stage(fs)) } else { Act::Run("Unstage", Op::Unstage(fs)) }); }
                    }
                }
                r
            }).inner;
            if kind != 'c' { r.context_menu(|ui| self.entry_menu(ui, &items, kind, &path, true, acts)); }
            if !shut { ui.indent(&key, |ui| self.tree_node(ui, d, &path, kind, list, acts)); }
        }
        let mut files = node.files.clone(); files.sort_by(|a, b| list[*a].file.cmp(&list[*b].file)); if self.sort_desc { files.reverse(); }
        for i in files {
            let e = &list[i];
            let letter = match kind { 'u' => if e.untracked() { '?' } else { e.code[1] }, _ => e.code[0] };
            let color = match letter { 'A' | '?' => self.settings.add, 'D' => self.settings.del, 'U' => ORANGE, ' ' => Color32::GRAY, _ => Color32::from_rgb(230, 190, 100) };
            let src = match kind { 'u' => Src::Unstaged, 's' => Src::Staged, _ => Src::Commit(self.t.sel.clone().unwrap_or_default()) };
            let on = self.t.cur.as_ref().map_or(false, |c| c.file == e.file && c.src == src);
            let name = e.file.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string() + if e.file.ends_with('/') { "/" } else { "" };
            let r = ui.horizontal(|ui| {
                ui.label(RichText::new(if letter == ' ' { "·".to_string() } else { letter.to_string() }).monospace().color(color));
                let r = ui.selectable_label(on, name).on_hover_text(&e.file);
                if r.clicked() { acts.push(Act::OpenFile(e.file.clone(), src.clone(), e.untracked())); }
                if kind != 'c' && ui.small_button(if kind == 'u' { "+" } else { "-" }).clicked() {
                    acts.push(if kind == 'u' { Act::Run("Stage", Op::Stage(vec![e.file.clone()])) } else { Act::Run("Unstage", Op::Unstage(vec![e.file.clone()])) });
                }
                r
            }).inner;
            if kind != 'c' { r.context_menu(|ui| self.entry_menu(ui, &[e], kind, &e.file, false, acts)); }
        }
    }
    // stage / unstage / ignore / discard / delete, for a file or a whole folder
    fn entry_menu(&self, ui: &mut egui::Ui, items: &[&Entry], kind: char, target: &str, is_dir: bool, acts: &mut Vec<Act>) {
        let has_work = |e: &&Entry| e.untracked() || e.code[1] != ' ';
        let has_index = |e: &&Entry| !e.untracked() && e.code[0] != ' ';
        let on_disk = |e: &&Entry| e.code[1] != 'D' && e.code != ['D', ' '];
        let names: Vec<String> = items.iter().map(|e| e.file.clone()).collect();
        let what = if names.len() == 1 { names[0].clone() } else { format!("{} files", names.len()) };
        let stage: Vec<String> = items.iter().copied().filter(has_work).map(|e| e.file.clone()).collect();
        let unstage: Vec<String> = items.iter().copied().filter(has_index).map(|e| e.file.clone()).collect();
        let (ls, lu) = if is_dir { (format!("Stage folder ({})", stage.len()), format!("Unstage folder ({})", unstage.len())) } else { ("Stage".into(), "Unstage".into()) };
        if menu_item(ui, ls, !stage.is_empty(), false) { acts.push(Act::Run("Stage", Op::Stage(stage))); }
        if menu_item(ui, lu, !unstage.is_empty(), false) { acts.push(Act::Run("Unstage", Op::Unstage(unstage))); }
        // .gitignore options: the file itself, its extension, and every folder level above it
        let is_folder = is_dir || target.ends_with('/');
        let ext = if !is_folder { target.rsplit('/').next().and_then(|f| f.rfind('.').filter(|i| *i > 0).map(|i| f[i + 1..].to_string())).filter(|e| !e.is_empty()) } else { None };
        let mut opts: Vec<(String, String)> = vec![];
        if !is_folder { opts.push((format!("Ignore {target}"), gpat(target))); }
        if let Some(e) = ext { opts.push((format!("Ignore all *.{e} files"), format!("*.{e}"))); }
        for d in ancestors(&if is_folder { target.to_string() } else { dir_of(target) }) { opts.push((format!("Ignore folder {d}"), gpat(&d))); }
        if !opts.is_empty() { ui.separator(); for (l, p) in opts { if menu_item(ui, l, true, false) { acts.push(Act::Run("Ignore", Op::Ignore { patterns: vec![p], untrack: false })); } } }
        ui.separator();
        let staged = kind == 's';
        if menu_item(ui, if staged { "Discard all changes..." } else { "Discard changes..." }, true, true) {
            let new_files = items.iter().any(|e| e.untracked()) || (staged && items.iter().any(|e| e.code[0] == 'A'));
            let mut body = vec![B::P(if staged { format!("Discard all changes (staged and unstaged) to {what}, back to HEAD?") } else { format!("Discard unstaged changes to {what}?") })];
            if new_files { body.push(B::P("New files will be deleted.".into())); }
            body.push(B::P("This cannot be undone.".into()));
            acts.push(Act::Popup(confirm("Discard changes?", body, "Discard", "Discard", Op::Discard { files: names.clone(), staged })));
        }
        let del: Vec<String> = items.iter().copied().filter(on_disk).map(|e| e.file.clone()).collect();
        if menu_item(ui, if is_dir { "Delete files..." } else { "Delete file..." }, !del.is_empty(), true) {
            let w = if del.len() == 1 { del[0].clone() } else { format!("{} files", del.len()) };
            acts.push(Act::Popup(confirm("Delete from disk?", vec![B::P(format!("Delete {w} from disk?")), B::P("Untracked files can't be recovered.".into())], "Delete", "Delete", Op::Delete(del))));
        }
    }

    // ----- center: graph (refs | lanes | message | time) -----
    fn graph(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let row_h = self.settings.row;
        if self.t.search.open {
            ui.horizontal(|ui| {
                ui.label("🔍");
                let r = ui.add(egui::TextEdit::singleline(&mut self.t.search.text).hint_text("Search message, author, hash, branch").desired_width(320.0));
                r.request_focus();
                if r.changed() { self.t.search.idx = 0; acts.push(Act::SearchStep(0)); }
                let (shift, esc) = ui.input(|i| (i.modifiers.shift, i.key_pressed(egui::Key::Escape)));
                if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { acts.push(Act::SearchStep(if shift { -1 } else { 1 })); }
                let n = self.t.search.matches.len();
                ui.label(RichText::new(if self.t.search.text.is_empty() { String::new() } else if n == 0 { "no matches".into() } else { format!("{}/{}", self.t.search.idx + 1, n) }).weak());
                if ui.small_button("↑").on_hover_text("Previous (Shift+Enter)").clicked() { acts.push(Act::SearchStep(-1)); }
                if ui.small_button("↓").on_hover_text("Next (Enter)").clicked() { acts.push(Act::SearchStep(1)); }
                if ui.small_button("✕").clicked() || esc { acts.push(Act::SearchClose); }
            });
            ui.add_space(2.0);
        }
        if self.t.snap.commits.is_empty() && !self.t.snap.error.is_empty() { ui.label(RichText::new(&self.t.snap.error).color(DANGER)); }
        ui.spacing_mut().item_spacing.y = 0.0;
        if !self.t.snap.status.is_empty() {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
            let fill = if self.t.sel.is_none() { Some(self.settings.accent.gamma_multiply(0.25)) } else if resp.hovered() { Some(Color32::from_white_alpha(10)) } else { None };
            let p = ui.painter_at(rect); if let Some(f) = fill { p.rect_filled(rect, 0.0, f); }
            let refw = (rect.width() * 0.26).clamp(150.0, 320.0);
            pill(&p, rect.left() + 8.0, rect.center().y, "// WIP", ORANGE.gamma_multiply(0.35), Color32::from_rgb(255, 215, 150), rect.left() + refw);
            p.text(Pos2::new(rect.left() + refw + self.t.gw + 6.0, rect.center().y), Align2::LEFT_CENTER, format!("Working changes ({} files)", self.t.snap.status.len()), FontId::proportional(13.0), Color32::from_rgb(255, 200, 100));
            if resp.clicked() { acts.push(Act::Select(None)); }
        }
        let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(i) = self.t.scroll_to.take() { sa = sa.vertical_scroll_offset((i as f32 * row_h - 120.0).max(0.0)); }
        let n = self.t.snap.commits.len();
        sa.show_rows(ui, row_h, n, |ui, range| {
            for r in range {
                let resp = self.graph_row(ui, r);
                if resp.clicked() { acts.push(Act::Select(Some(self.t.snap.commits[r].hash.clone()))); }
                resp.context_menu(|ui| self.commit_menu(ui, r, acts));
            }
        });
    }
    fn graph_row(&self, ui: &mut egui::Ui, r: usize) -> egui::Response {
        let c = &self.t.snap.commits[r]; let l = &self.t.lanes[r]; let row_h = self.settings.row;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        let p = ui.painter_at(rect);
        let sel = self.t.sel.as_deref() == Some(c.hash.as_str());
        if sel { p.rect_filled(rect, 0.0, self.settings.accent.gamma_multiply(0.28)); }
        else if self.t.search.open && self.t.search.matches.binary_search(&r).is_ok() { p.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(255, 220, 80, 38)); }
        else if resp.hovered() { p.rect_filled(rect, 0.0, Color32::from_white_alpha(12)); }
        else if r % 2 == 1 { p.rect_filled(rect, 0.0, Color32::from_white_alpha(4)); }
        let refw = (rect.width() * 0.26).clamp(150.0, 320.0); let gx0 = rect.left() + refw;
        let x = |i: usize| gx0 + i as f32 * LANE_W + LANE_W / 2.0 + 4.0;
        let (y0, ym, y1) = (rect.top(), rect.center().y, rect.bottom());
        let col = |i: usize| COLORS[i % COLORS.len()]; let st = |i: usize| Stroke::new(2.0, col(i));
        for (j, h) in l.before.iter().enumerate() { if h.is_some() && !l.merged.contains(&j) { p.line_segment([Pos2::new(x(j), y0), Pos2::new(x(j), y1)], st(j)); } }
        for &j in &l.merged { if l.before.get(j).map_or(false, |h| h.is_some()) { p.line_segment([Pos2::new(x(j), y0), Pos2::new(x(l.col), ym)], st(j)); } }
        for &k in &l.outs { p.line_segment([Pos2::new(x(l.col), ym), Pos2::new(x(k), y1)], st(k)); }
        // labels column, with a thin connector to the node
        let is_head = self.t.snap.head.oid == c.hash;
        let mut lx = rect.left() + 8.0; let mut hidden_n = 0;
        let mut refs: Vec<&String> = c.refs.iter().collect(); refs.sort_by_key(|r| !r.starts_with("HEAD"));
        for rf in refs {
            let head = rf.starts_with("HEAD ->"); let name = rf.replace("HEAD -> ", "");
            let (bg, fg, text) = if let Some(t) = name.strip_prefix("tag: ") { (Color32::from_rgb(92, 72, 24), Color32::from_rgb(255, 222, 140), format!("◆ {t}")) }
                else if name == "HEAD" { continue }
                else if name.contains('/') && self.t.snap.remotes.iter().any(|rm| name.starts_with(&format!("{rm}/"))) { (col(l.col).gamma_multiply(0.22), col(l.col), format!("☁ {name}")) }
                else { (col(l.col).gamma_multiply(0.55), Color32::WHITE, format!("{}{name}", if head { "✔ " } else { "⑂ " })) };
            match pill(&p, lx, ym, &text, bg, fg, rect.left() + refw - 14.0) { Some(w) => lx += w + 4.0, None => hidden_n += 1 }
        }
        if hidden_n > 0 { p.text(Pos2::new(lx + 2.0, ym), Align2::LEFT_CENTER, format!("+{hidden_n}"), FontId::proportional(11.0), Color32::GRAY); lx += 26.0; }
        if lx > rect.left() + 9.0 { p.line_segment([Pos2::new(lx, ym), Pos2::new(x(l.col) - 10.0, ym)], Stroke::new(1.0, col(l.col).gamma_multiply(0.6))); }
        // node: avatar for normal commits, small dot for merges
        let np = Pos2::new(x(l.col), ym);
        if c.parents.len() > 1 { p.circle(np, 5.0, col(l.col), Stroke::new(2.0, self.settings.bg)); }
        else { p.circle_filled(np, 11.0, self.settings.bg); avatar(&p, np, 9.5, &c.author, true); }
        if is_head { p.circle_stroke(np, if c.parents.len() > 1 { 8.0 } else { 12.0 }, Stroke::new(2.0, Color32::WHITE)); }
        // message and time
        let text = ui.visuals().text_color(); let tx = gx0 + self.t.gw + 6.0;
        let when = p.layout_no_wrap(ago(&c.date), FontId::proportional(12.0), Color32::GRAY);
        p.galley(Pos2::new(rect.right() - when.size().x - 10.0, ym - when.size().y / 2.0), when.clone(), Color32::GRAY);
        let mut sub = c.subject.clone(); let room = (rect.right() - when.size().x - 24.0 - tx).max(40.0);
        let probe = p.layout_no_wrap(sub.clone(), FontId::proportional(13.0), text);
        if probe.size().x > room { let keep = ((room / probe.size().x) * sub.chars().count() as f32) as usize; sub = sub.chars().take(keep.saturating_sub(1)).collect::<String>() + "…"; }
        let g = p.layout_no_wrap(sub, FontId::proportional(13.0), text);
        p.galley(Pos2::new(tx, ym - g.size().y / 2.0), g, if is_head { Color32::WHITE } else { text });
        resp
    }
    fn commit_menu(&self, ui: &mut egui::Ui, r: usize, acts: &mut Vec<Act>) {
        let c = &self.t.snap.commits[r]; let h = c.hash.clone(); let short = h[..7].to_string(); let hb = self.br();
        if menu_item(ui, "Checkout commit (detached)", true, false) { acts.push(Act::Run("Checkout", Op::CheckoutCommit(h.clone()))); }
        if menu_item(ui, "New branch here...", true, false) { acts.push(Act::Name(NameKind::Branch(Some(h.clone())))); }
        if menu_item(ui, "New tag here...", true, false) { acts.push(Act::Name(NameKind::Tag(h.clone()))); }
        ui.separator();
        if menu_item(ui, format!("Cherry-pick onto {hb}"), true, false) { acts.push(Act::Run("Cherry-pick", Op::CherryPick(h.clone()))); }
        if menu_item(ui, "Revert (undo in a new commit)", true, false) { acts.push(Act::Run("Revert", Op::Revert(h.clone()))); }
        if menu_item(ui, format!("Merge into {hb}"), true, false) { acts.push(Act::Run("Merge", Op::Merge { rf: h.clone(), unrelated: false })); }
        if menu_item(ui, format!("Rebase {hb} onto here"), true, false) { acts.push(Act::Run("Rebase", Op::Rebase(h.clone()))); }
        ui.separator();
        for (mode, what) in [("soft", "Your changes stay staged."), ("mixed", "Your changes stay in the working tree, unstaged."), ("hard", "Uncommitted changes are thrown away. This cannot be undone for them.")] {
            if menu_item(ui, format!("Reset {hb} to here ({mode})..."), true, mode == "hard") {
                acts.push(Act::Popup(confirm(&format!("Reset ({mode})?"), vec![B::P(format!("Move {hb} to {short}. {what}")), B::Weak("The commits it leaves behind stay in the reflog for a while.".into())], "Reset", "Reset", Op::Reset { hash: h.clone(), mode: mode.into() })));
            }
        }
        ui.separator();
        if menu_item(ui, "Copy hash", true, false) { acts.push(Act::Copy(h.clone())); }
    }

    // ----- center: file viewer (diff / whole file) -----
    fn viewer(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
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

    // ----- progress dialog for long operations -----
    fn progress_ui(&mut self, ctx: &egui::Context) {
        let (Some(name), Some(job)) = (self.busy, self.job.clone()) else { return };
        let elapsed = job.started.elapsed();
        if !self.busy_net && elapsed < Duration::from_millis(600) { return; } // quick operations never flash a dialog
        let (p, accent) = (job.progress(), self.settings.accent);
        let mut cancel = false;
        egui::Window::new(name).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_min_width(380.0);
            ui.label(RichText::new(if p.step.is_empty() { "Working..." } else { p.step.as_str() }).strong());
            ui.add_space(4.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
            let pt = ui.painter(); pt.rect_filled(rect, 7.0, Color32::from_white_alpha(18));
            match p.pct {
                Some(f) => { let mut r = rect; r.set_right(rect.left() + rect.width() * f.clamp(0.0, 1.0)); pt.rect_filled(r, 7.0, accent); }
                None => { // no percentage from git: a sliding block shows it is alive
                    let t = ctx.input(|i| i.time) as f32; let w = rect.width() * 0.3; let l = rect.left() + (rect.width() + w) * ((t * 0.8) % 1.0) - w;
                    let r = Rect::from_min_max(Pos2::new(l.max(rect.left()), rect.top()), Pos2::new((l + w).min(rect.right()), rect.bottom()));
                    if r.width() > 0.0 { pt.rect_filled(r, 7.0, accent); }
                }
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(match p.pct { Some(f) => format!("{:.0}%  {}", f * 100.0, p.detail), None => String::new() }).weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(format!("{}s", elapsed.as_secs())).weak()));
            });
            if self.busy_net { ui.label(RichText::new(format!("Gives up after {} minutes. Nothing is lost if you cancel.", NET_TIMEOUT.as_secs() / 60)).weak()); }
            ui.add_space(6.0);
            if ui.add_enabled(!self.cancelling, egui::Button::new(if self.cancelling { "Cancelling..." } else { "Cancel" })).clicked() { cancel = true; }
        });
        if cancel { job.cancel.store(true, std::sync::atomic::Ordering::Relaxed); self.cancelling = true; }
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    // ----- popups, settings, toasts -----
    fn popup_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.popup.take() else { return };
        let mut clicked: Option<&'static str> = None; let accent = self.settings.accent;
        egui::Window::new(p.title.clone()).collapsible(false).resizable(true).default_width(520.0).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            if p.err { ui.colored_label(DANGER, "Something went wrong"); }
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (i, b) in p.body.iter().enumerate() {
                    ui.push_id(i, |ui| match b {
                        B::P(t) => { ui.label(t); }
                        B::Li(t) => { ui.label(format!("- {t}")); }
                        B::Weak(t) => { ui.label(RichText::new(t).weak()); }
                        B::Pre(t) => if !t.is_empty() { egui::ScrollArea::both().max_height(220.0).show(ui, |ui| ui.label(RichText::new(t).monospace())); },
                    });
                }
            });
            if let Some(inp) = &mut p.input {
                let r = ui.add(egui::TextEdit::singleline(inp).desired_width(f32::INFINITY)); r.request_focus();
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { clicked = p.btns.iter().find(|b| b.st == St::Pri).map(|b| b.key); }
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                for b in &p.btns {
                    let mut t = RichText::new(&b.label); if b.st == St::Danger { t = t.color(DANGER); }
                    let mut bt = egui::Button::new(t); if b.st == St::Pri { bt = bt.fill(accent.gamma_multiply(0.6)); }
                    if ui.add(bt).clicked() { clicked = Some(b.key); }
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { clicked = Some(""); }
        match clicked { Some(k) => { let input = p.input.clone().unwrap_or_default(); self.popup = Some(p); self.popup_click(k, input); } None => self.popup = Some(p) }
    }
    fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.show_settings { return; }
        let mut s = self.settings.clone(); let mut open = true;
        egui::Window::new("Customize").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            for (label, c) in [("Background", &mut s.bg), ("Panels", &mut s.panel), ("Accent", &mut s.accent), ("Text", &mut s.text), ("Added lines", &mut s.add), ("Deleted lines", &mut s.del)] {
                ui.horizontal(|ui| { ui.color_edit_button_srgba(c); ui.label(label); });
            }
            ui.add(egui::Slider::new(&mut s.row, 20.0..=44.0).text("Row height"));
            ui.add(egui::Slider::new(&mut s.font, 10.0..=18.0).text("Font size"));
            if ui.button("Reset").clicked() { s = Settings::default(); }
        });
        self.show_settings = open;
        if s != self.settings { apply_style(ctx, &s); s.save(); self.settings = s; }
    }
    #[allow(deprecated)]
    fn toasts_ui(&mut self, ctx: &egui::Context) {
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_secs(if t.err { 10 } else { 4 }));
        if self.toasts.is_empty() { return; }
        let text = self.settings.text;
        egui::Area::new(egui::Id::new("toasts")).anchor(Align2::RIGHT_BOTTOM, [-12.0, -36.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            for t in &self.toasts { egui::Frame::popup(ui.style()).show(ui, |ui| { ui.set_max_width(420.0); ui.label(RichText::new(&t.msg).color(if t.err { DANGER } else { text })); }); }
        });
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}
