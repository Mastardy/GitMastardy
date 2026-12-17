// Left sidebar: collapsible LOCAL / REMOTE / STASHES / TAGS / SUBMODULES sections.
use super::*;

const SEC_H: f32 = 36.0;
const ROW_H: f32 = 31.0;

// a plain clickable sidebar row: icon, label, hover fill
fn side_row(ui: &mut egui::Ui, indent: f32, icon: &str, label: &str, count: Option<String>, accent: Color32, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    let p = ui.painter_at(rect);
    if on { p.rect_filled(rect, 0.0, accent.gamma_multiply(0.25)); } else if resp.hovered() { p.rect_filled(rect, 0.0, Color32::from_white_alpha(10)); }
    let (cy, c) = (rect.center().y, ui.visuals().text_color());
    p.text(Pos2::new(rect.left() + 20.0 + indent, cy), Align2::CENTER_CENTER, icon, FontId::proportional(15.0), c.gamma_multiply(0.7));
    p.text(Pos2::new(rect.left() + 38.0 + indent, cy), Align2::LEFT_CENTER, label, FontId::proportional(14.5), c);
    if let Some(n) = count { p.text(Pos2::new(rect.right() - 14.0, cy), Align2::RIGHT_CENTER, n, FontId::proportional(13.0), accent); }
    resp
}

impl App {
    fn sec_head(&self, ui: &mut egui::Ui, key: &str, icon: &str, count: String, acts: &mut Vec<Act>) -> bool {
        let open = self.open_secs.contains(key);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), SEC_H), Sense::click());
        let p = ui.painter(); p.rect_filled(rect, 0.0, Color32::from_white_alpha(if resp.hovered() { 18 } else { 10 }));
        let (c, cy) = (ui.visuals().text_color(), rect.center().y);
        p.text(Pos2::new(rect.left() + 20.0, cy), Align2::CENTER_CENTER, icon, FontId::proportional(17.0), c.gamma_multiply(0.75));
        p.text(Pos2::new(rect.left() + 42.0, cy), Align2::LEFT_CENTER, key, FontId::proportional(14.5), c);
        p.text(Pos2::new(rect.right() - 28.0, cy), Align2::RIGHT_CENTER, count, FontId::proportional(14.0), self.settings.accent);
        p.text(Pos2::new(rect.right() - 12.0, cy), Align2::CENTER_CENTER, if open { "▾" } else { "▸" }, FontId::proportional(11.0), c.gamma_multiply(0.55));
        if resp.clicked() { acts.push(Act::Sec(key.to_string())); }
        open
    }

    pub(super) fn left(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let accent = self.settings.accent;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new("Viewing").size(15.5));
            ui.label(RichText::new(format!("{}/{}", self.t.snap.commits.len(), self.t.snap.total)).size(15.5).color(accent));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(10.0);
                let any = !self.t.hidden.is_empty();
                if ui.add_enabled(any, egui::Label::new(RichText::new("Show All").size(14.5)).sense(Sense::click())).clicked() { acts.push(Act::ShowAll); }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let r = ui.add(egui::TextEdit::singleline(&mut self.t.filter).hint_text("Filter").margin(egui::Margin::symmetric(8, 6)).desired_width(ui.available_width() - 8.0));
            ui.painter().text(Pos2::new(r.rect.right() - 16.0, r.rect.center().y), Align2::CENTER_CENTER, "🔍", FontId::proportional(15.0), Color32::from_white_alpha(120));
        });
        ui.add_space(8.0);
        let f = self.t.filter.to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let hb = self.br();
            let hit = |name: &str| f.is_empty() || name.to_lowercase().contains(&f);
            let shown = |v: &[&RefInfo]| format!("{}/{}", v.iter().filter(|b| !self.t.hidden.contains(&b.full)).count(), v.len());
            // LOCAL
            let local: Vec<&RefInfo> = self.t.snap.refs.iter().filter(|b| b.full.starts_with("refs/heads/")).collect();
            if self.sec_head(ui, "LOCAL", "▭", shown(&local), acts) {
                for b in local.iter().filter(|b| hit(&b.name)) { self.ref_row(ui, b, 'l', &b.name, &hb, 0.0, acts); }
            }
            // REMOTE: each remote expands on its own
            let remote_refs: Vec<&RefInfo> = self.t.snap.refs.iter().filter(|b| b.remote.is_some()).collect();
            if self.sec_head(ui, "REMOTE", "☁", shown(&remote_refs), acts) {
                for rm in self.t.snap.remotes.clone() {
                    let key = format!("R:{rm}"); let open = self.open_secs.contains(&key) || !f.is_empty();
                    let list: Vec<&RefInfo> = remote_refs.iter().copied().filter(|b| b.remote.as_deref() == Some(rm.as_str())).collect();
                    let r = side_row(ui, 0.0, if open { "▾" } else { "▸" }, &rm, Some(list.len().to_string()), accent, false).on_hover_text(format!("remote {rm} (right-click for actions)"));
                    if r.clicked() { acts.push(Act::Sec(key.clone())); }
                    r.context_menu(|ui| {
                        if menu_item(ui, format!("Fetch {rm}"), true, false) { acts.push(Act::Run("Fetch", Op::Fetch(Some(rm.clone())))); }
                        if menu_item(ui, "Copy name", true, false) { acts.push(Act::Copy(rm.clone())); }
                    });
                    if open {
                        if list.is_empty() { ui.label(RichText::new("      no branches fetched").weak()); }
                        for b in list.iter().filter(|b| hit(&b.name)) { self.ref_row(ui, b, 'r', &b.short, &hb, 14.0, acts); }
                    }
                }
            }
            // STASHES
            if !self.t.snap.stashes.is_empty() && self.sec_head(ui, "STASHES", "▣", self.t.snap.stashes.len().to_string(), acts) {
                for s in &self.t.snap.stashes {
                    let label = s.msg.strip_prefix("On ").and_then(|x| x.split_once(": ")).map(|x| x.1).unwrap_or(&s.msg);
                    let on = self.t.sel.as_deref() == Some(s.hash.as_str());
                    let r = side_row(ui, 0.0, "▣", label, None, accent, on).on_hover_text(format!("{}: {} (click to see files, right-click for actions)", s.rf, s.msg));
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
                for b in shown.iter().take(300) { self.ref_row(ui, b, 't', &b.name, &hb, 0.0, acts); }
                if shown.len() > 300 { ui.label(RichText::new(format!("... and {} more, use the filter", shown.len() - 300)).weak()); }
            }
            // SUBMODULES
            if !self.t.snap.subs.is_empty() && self.sec_head(ui, "SUBMODULES", "▦", self.t.snap.subs.len().to_string(), acts) {
                for s in &self.t.snap.subs {
                    let note = match s.state { '-' => "  not initialised", '+' => "  out of date", 'U' => "  conflict", _ => "" };
                    side_row(ui, 0.0, "▦", &format!("{}  {}{}", s.path, s.sha, note), None, accent, false).on_hover_text(&s.path);
                }
                ui.horizontal(|ui| { ui.add_space(10.0); if ui.add_enabled(self.busy.is_none(), egui::Button::new("Update submodules").small()).clicked() { acts.push(Act::Run("Submodules", Op::SubmoduleUpdate)); } });
            }
        });
    }

    // one branch / tag row: HEAD gets a green bar and a tick box, the eye on the right hides it from the graph
    fn ref_row(&self, ui: &mut egui::Ui, b: &RefInfo, t: char, label: &str, hb: &str, indent: f32, acts: &mut Vec<Act>) {
        let hidden = self.t.hidden.contains(&b.full);
        let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
        let eye = Rect::from_center_size(Pos2::new(rect.right() - 18.0, rect.center().y), Vec2::new(26.0, 26.0));
        let eresp = ui.interact(eye, ui.make_persistent_id(("eye", &b.full)), Sense::click());
        let p = ui.painter_at(rect);
        let current = b.head && t == 'l';
        if current { p.rect_filled(rect, 0.0, GREEN_BG); } else if r.hovered() { p.rect_filled(rect, 0.0, Color32::from_white_alpha(10)); }
        let (cy, mut x) = (rect.center().y, rect.left() + 12.0 + indent);
        if current {
            p.rect_filled(Rect::from_center_size(Pos2::new(x + 9.0, cy), Vec2::splat(18.0)), 3.0, GREEN);
            p.text(Pos2::new(x + 9.0, cy), Align2::CENTER_CENTER, "✔", FontId::proportional(13.0), INK);
        }
        x += 28.0;
        let dim = Color32::from_white_alpha(if hidden { 60 } else { 150 });
        p.text(Pos2::new(x + 7.0, cy), Align2::CENTER_CENTER, if t == 't' { "◆" } else { "⑂" }, FontId::proportional(15.0), dim);
        let tc = if hidden { Color32::from_white_alpha(90) } else if current { Color32::WHITE } else { self.settings.text };
        let trk = if t == 'l' && !b.track.is_empty() { if b.track == "gone" { "gone".to_string() } else { b.track.replace("ahead ", "↑").replace("behind ", "↓").replace(", ", " ") } } else { String::new() };
        let text_clip = Rect::from_min_max(rect.min, Pos2::new(rect.right() - if trk.is_empty() { 36.0 } else { 90.0 }, rect.bottom()));
        p.with_clip_rect(text_clip).text(Pos2::new(x + 24.0, cy), Align2::LEFT_CENTER, label, FontId::proportional(14.5), tc);
        if !trk.is_empty() { p.text(Pos2::new(rect.right() - 38.0, cy), Align2::RIGHT_CENTER, trk, FontId::proportional(12.5), self.settings.accent); }
        if r.hovered() || eresp.hovered() || hidden {
            p.text(eye.center(), Align2::CENTER_CENTER, if hidden { "○" } else { "●" }, FontId::proportional(12.0), if hidden { Color32::from_white_alpha(90) } else { self.settings.add });
        }
        let tip = format!("{}{}{}", b.name, if b.upstream.is_empty() { String::new() } else { format!(" -> {}", b.upstream) }, if b.head || t == 't' { "" } else { " (double-click to check out)" });
        let r = r.on_hover_text(tip);
        if eresp.clicked() { acts.push(Act::ToggleHide(b.full.clone())); }
        else if r.clicked() { acts.push(Act::Reveal(b.name.clone())); }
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
}
