// Drawing. Widgets only push `Act`s; main.rs applies them after the frame, so no git runs while drawing.
use super::*;

const ORANGE: Color32 = Color32::from_rgb(255, 170, 60);

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        let mut acts: Vec<Act> = vec![];
        self.header(ui, &mut acts);
        egui::Panel::left("left").default_size(230.0).min_size(160.0).show(ui, |ui| self.left(ui, &mut acts));
        egui::Panel::right("right").default_size(340.0).min_size(240.0).show(ui, |ui| self.right(ui, &mut acts));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(self.settings.bg)).show(ui, |ui| {
            if self.cur.is_some() { self.viewer(ui, &mut acts); } else { self.graph(ui, &mut acts); }
        });
        self.popup_ui(&ctx); self.settings_ui(&ctx); self.toasts_ui(&ctx);
        for a in acts { self.apply(a); }
        if self.busy.is_some() { ctx.request_repaint_after(Duration::from_millis(100)); }
    }
}

impl App {
    fn header(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        egui::Panel::top("top").show(ui, |ui| {
            let h = self.snap.head.clone(); let idle = self.busy.is_none();
            ui.horizontal_wrapped(|ui| {
                let r = ui.label(RichText::new(format!("on {}", h.branch)).strong());
                if let Some(u) = &h.upstream { r.on_hover_text(format!("tracking {u}")); }
                if h.ahead > 0 || h.behind > 0 { ui.label(format!("+{} -{}", h.ahead, h.behind)).on_hover_text("commits ahead / behind upstream"); }
                let b = |ui: &mut egui::Ui, label: String, tip: &str, on: bool| ui.add_enabled(on, egui::Button::new(label)).on_hover_text(tip).clicked();
                if b(ui, if h.behind > 0 { format!("Pull ({})", h.behind) } else { "Pull".into() }, "Pull from upstream", idle) { acts.push(Act::Run("Pull", Op::Pull(String::new()))); }
                if b(ui, if h.ahead > 0 { format!("Push ({})", h.ahead) } else { "Push".into() }, "Push (sets upstream if missing)", idle) { acts.push(Act::Run("Push", Op::Push { branch: None, force: false })); }
                if b(ui, "Fetch".into(), "Fetch all remotes (prune)", idle) { acts.push(Act::Run("Fetch", Op::Fetch(None))); }
                if b(ui, "Branch".into(), "Create and switch to a new branch (from the selected commit, or HEAD)", idle) { acts.push(Act::Name(NameKind::Branch(self.sel.clone()))); }
                if b(ui, "Stash".into(), "Stash all changes, including untracked", idle) { acts.push(Act::Run("Stash", Op::Stash)); }
                if b(ui, "Pop".into(), if h.stashes > 0 { "Pop the latest stash" } else { "No stashes" }, idle && h.stashes > 0) { acts.push(Act::Run("Pop", Op::Pop)); }
                if b(ui, "Clean up".into(), "Remove stashes, backup branches and unreachable commits", idle) { acts.push(Act::Cleanup); }
                if let Some(op) = h.op {
                    ui.separator();
                    ui.colored_label(ORANGE, format!("{} in progress{}", cap(op), if h.conflicts > 0 { format!(" · {} conflicted", h.conflicts) } else { " · conflicts resolved".into() }));
                    if b(ui, "Continue".into(), "", idle) { acts.push(Act::Run("Continue", Op::Continue)); }
                    if b(ui, "Abort".into(), "", idle) {
                        acts.push(Act::Popup(confirm("Abort?", vec![B::P("This throws away the operation in progress, including any conflict fixes, and puts your branch back exactly as it was before.".into())], "Abort", "Abort", Op::Abort)));
                    }
                }
                if let Some(bz) = self.busy { ui.spinner(); ui.label(format!("{bz}...")); }
            });
            ui.horizontal(|ui| {
                ui.label("Repo");
                let r = ui.add(egui::TextEdit::singleline(&mut self.repo_edit).desired_width(ui.available_width() - 210.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Open").clicked() || enter { acts.push(Act::OpenRepo); }
                if ui.add_enabled(idle, egui::Button::new("Reload")).clicked() { acts.push(Act::Reload); }
                if ui.button("Customize").clicked() { self.show_settings = !self.show_settings; }
            });
        });
    }

    // ----- left: branches, remotes, tags, stashes -----
    fn left(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let hb = self.br(); let accent = self.settings.accent;
            ui.strong("Local");
            for b in self.snap.refs.iter().filter(|b| b.full.starts_with("refs/heads/")) { self.ref_row(ui, b, 'l', &b.name, &hb, acts); }
            ui.add_space(6.0); ui.strong("Remote");
            for rm in &self.snap.remotes {
                let shut = self.shut.contains(rm);
                let r = ui.selectable_label(false, format!("{} {rm}", if shut { ">" } else { "v" })).on_hover_text(format!("remote {rm} (right-click for actions)"));
                if r.clicked() { acts.push(Act::Remote(rm.clone())); }
                r.context_menu(|ui| {
                    if menu_item(ui, format!("Fetch {rm}"), true, false) { acts.push(Act::Run("Fetch", Op::Fetch(Some(rm.clone())))); }
                    if menu_item(ui, "Copy name", true, false) { acts.push(Act::Copy(rm.clone())); }
                });
                if !shut {
                    let list: Vec<&RefInfo> = self.snap.refs.iter().filter(|b| b.remote.as_deref() == Some(rm.as_str())).collect();
                    if list.is_empty() { ui.label(RichText::new("   no branches fetched").weak()); }
                    for b in list { ui.indent(("rm", &b.name), |ui| self.ref_row(ui, b, 'r', &b.short, &hb, acts)); }
                }
            }
            ui.add_space(6.0); ui.strong("Tags");
            for b in self.snap.refs.iter().filter(|b| b.full.starts_with("refs/tags/")) { self.ref_row(ui, b, 't', &b.name, &hb, acts); }
            if !self.snap.stashes.is_empty() {
                ui.add_space(6.0); ui.strong("Stashes");
                for s in &self.snap.stashes {
                    let label = s.msg.strip_prefix("On ").and_then(|x| x.split_once(": ")).map(|x| x.1).unwrap_or(&s.msg);
                    let on = self.sel.as_deref() == Some(s.hash.as_str());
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
        });
    }
    fn ref_row(&self, ui: &mut egui::Ui, b: &RefInfo, t: char, label: &str, hb: &str, acts: &mut Vec<Act>) {
        let trk = if t == 'l' && !b.track.is_empty() { format!("  {}", if b.track == "gone" { "gone".into() } else { b.track.replace("ahead ", "+").replace("behind ", "-").replace(", ", " ") }) } else { String::new() };
        let mut rt = RichText::new(format!("{label}{trk}")); if b.head { rt = rt.strong().color(self.settings.accent); }
        let tip = format!("{}{}{}", b.name, if b.upstream.is_empty() { String::new() } else { format!(" -> {}", b.upstream) }, if b.head || t == 't' { "" } else { " (double-click to check out)" });
        let r = ui.selectable_label(false, rt).on_hover_text(tip);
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

    // ----- right: files -----
    fn right(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if let Some(h) = self.sel.clone() {
                if ui.button("< Working changes").clicked() { acts.push(Act::Select(None)); }
                ui.add_space(4.0);
                if let Some((subj, line)) = self.commit_info(&h) { ui.label(RichText::new(subj).strong()); ui.label(RichText::new(line).weak()); }
                ui.separator();
                ui.strong(format!("Files changed ({})", self.files.len()));
                self.tree(ui, &self.files, 'c', acts);
            } else {
                let u: Vec<Entry> = self.snap.status.iter().filter(|e| e.unstaged()).cloned().collect();
                let s: Vec<Entry> = self.snap.status.iter().filter(|e| e.staged()).cloned().collect();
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
                ui.add(egui::TextEdit::multiline(&mut self.msg).hint_text("Commit message").desired_rows(3).desired_width(f32::INFINITY));
                let ok = !s.is_empty() && !self.msg.trim().is_empty() && self.busy.is_none();
                if ui.add_enabled(ok, egui::Button::new(format!("Commit {} file{}", s.len(), if s.len() == 1 { "" } else { "s" }))).clicked() { acts.push(Act::Run("Commit", Op::Commit(self.msg.clone()))); }
            }
        });
    }
    fn tree(&self, ui: &mut egui::Ui, list: &[Entry], kind: char, acts: &mut Vec<Act>) { let root = build_tree(list); self.tree_node(ui, &root, "", kind, list, acts); }
    fn tree_node(&self, ui: &mut egui::Ui, node: &Node, base: &str, kind: char, list: &[Entry], acts: &mut Vec<Act>) {
        for (name, child) in &node.dirs {
            let (mut d, mut label, mut path) = (child, name.clone(), format!("{base}{name}/"));
            while d.files.is_empty() && d.dirs.len() == 1 { let (k, v) = d.dirs.iter().next().unwrap(); label = format!("{label}/{k}"); path = format!("{path}{k}/"); d = v; } // a/b/c/ shows as one row
            let key = format!("{kind}:{path}"); let shut = self.collapsed.contains(&key);
            let items: Vec<&Entry> = list.iter().filter(|e| in_dir(&e.file, &path)).collect();
            let r = ui.horizontal(|ui| {
                let r = ui.selectable_label(false, format!("{} {}  ({})", if shut { ">" } else { "v" }, label, d.n)).on_hover_text(&path);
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
        let mut files = node.files.clone(); files.sort_by(|a, b| list[*a].file.cmp(&list[*b].file));
        for i in files {
            let e = &list[i];
            let letter = match kind { 'u' => if e.untracked() { '?' } else { e.code[1] }, _ => e.code[0] };
            let color = match letter { 'A' | '?' => self.settings.add, 'D' => self.settings.del, 'U' => ORANGE, _ => Color32::from_rgb(230, 190, 100) };
            let src = match kind { 'u' => Src::Unstaged, 's' => Src::Staged, _ => Src::Commit(self.sel.clone().unwrap_or_default()) };
            let on = self.cur.as_ref().map_or(false, |c| c.file == e.file && c.src == src);
            let name = e.file.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string() + if e.file.ends_with('/') { "/" } else { "" };
            let r = ui.horizontal(|ui| {
                ui.label(RichText::new(letter.to_string()).monospace().color(color));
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

    // ----- center: graph -----
    fn graph(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let row_h = self.settings.row;
        if self.snap.commits.is_empty() && !self.snap.error.is_empty() { ui.label(RichText::new(&self.snap.error).color(DANGER)); }
        ui.spacing_mut().item_spacing.y = 0.0;
        if !self.snap.status.is_empty() {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
            let fill = if self.sel.is_none() { Some(self.settings.accent.gamma_multiply(0.25)) } else if resp.hovered() { Some(Color32::from_white_alpha(10)) } else { None };
            if let Some(f) = fill { ui.painter().rect_filled(rect, 0.0, f); }
            ui.painter().text(Pos2::new(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, format!("Working changes ({} files)", self.snap.status.len()), FontId::proportional(13.0), Color32::from_rgb(255, 200, 100));
            if resp.clicked() { acts.push(Act::Select(None)); }
        }
        let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(i) = self.scroll_to.take() { sa = sa.vertical_scroll_offset((i as f32 * row_h - 120.0).max(0.0)); }
        let n = self.snap.commits.len();
        sa.show_rows(ui, row_h, n, |ui, range| {
            for r in range {
                let resp = self.graph_row(ui, r);
                if resp.clicked() { acts.push(Act::Select(Some(self.snap.commits[r].hash.clone()))); }
                resp.context_menu(|ui| self.commit_menu(ui, r, acts));
            }
        });
    }
    fn graph_row(&self, ui: &mut egui::Ui, r: usize) -> egui::Response {
        let c = &self.snap.commits[r]; let l = &self.lanes[r]; let row_h = self.settings.row;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        let p = ui.painter_at(rect);
        if self.sel.as_deref() == Some(c.hash.as_str()) { p.rect_filled(rect, 0.0, self.settings.accent.gamma_multiply(0.25)); } else if resp.hovered() { p.rect_filled(rect, 0.0, Color32::from_white_alpha(10)); }
        let x = |i: usize| rect.left() + i as f32 * LANE_W + LANE_W / 2.0 + 2.0;
        let (y0, ym, y1) = (rect.top(), rect.center().y, rect.bottom());
        let col = |i: usize| COLORS[i % COLORS.len()]; let st = |i: usize| Stroke::new(2.0, col(i));
        for (j, h) in l.before.iter().enumerate() { if h.is_some() && !l.merged.contains(&j) { p.line_segment([Pos2::new(x(j), y0), Pos2::new(x(j), y1)], st(j)); } }
        for &j in &l.merged { if l.before.get(j).map_or(false, |h| h.is_some()) { p.line_segment([Pos2::new(x(j), y0), Pos2::new(x(l.col), ym)], st(j)); } }
        for &k in &l.outs { p.line_segment([Pos2::new(x(l.col), ym), Pos2::new(x(k), y1)], st(k)); }
        p.circle_filled(Pos2::new(x(l.col), ym), 5.0, col(l.col));
        let mut tx = rect.left() + self.gw;
        let text = ui.visuals().text_color(); let f = FontId::proportional(13.0);
        for rf in &c.refs {
            let rf = rf.replace("HEAD -> ", "");
            let (bg, fg) = if rf.starts_with("tag:") { (Color32::from_rgb(90, 70, 20), Color32::from_rgb(255, 220, 130)) }
                else if rf.contains('/') { (Color32::from_rgb(30, 60, 80), Color32::from_rgb(140, 210, 235)) } else { (Color32::from_rgb(30, 80, 50), Color32::from_rgb(150, 235, 170)) };
            let g = p.layout_no_wrap(rf, FontId::proportional(11.0), fg);
            let b = Rect::from_min_size(Pos2::new(tx, ym - g.size().y / 2.0 - 1.0), g.size() + Vec2::new(8.0, 2.0));
            p.rect_filled(b, 3.0, bg); p.galley(b.min + Vec2::new(4.0, 1.0), g, fg); tx = b.right() + 4.0;
        }
        let mg = p.layout_no_wrap(format!("{}   {}", c.author, c.date.get(..10).unwrap_or(&c.date)), f.clone(), Color32::GRAY);
        p.galley(Pos2::new(rect.right() - mg.size().x - 8.0, ym - mg.size().y / 2.0), mg.clone(), Color32::GRAY);
        let sub = p.layout(c.subject.clone(), f, text, (rect.right() - mg.size().x - 20.0 - tx).max(40.0));
        p.galley(Pos2::new(tx, ym - 8.0), sub, text);
        resp
    }
    fn commit_menu(&self, ui: &mut egui::Ui, r: usize, acts: &mut Vec<Act>) {
        let c = &self.snap.commits[r]; let h = c.hash.clone(); let short = h[..7].to_string(); let hb = self.br();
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
        let Some(c) = &self.cur else { return };
        let (add, del, accent) = (self.settings.add, self.settings.del, self.settings.accent);
        ui.horizontal(|ui| {
            if ui.button("< Graph").clicked() { acts.push(Act::CloseFile); }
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
        egui::Area::new(egui::Id::new("toasts")).anchor(Align2::RIGHT_BOTTOM, [-12.0, -12.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            for t in &self.toasts { egui::Frame::popup(ui.style()).show(ui, |ui| { ui.set_max_width(420.0); ui.label(RichText::new(&t.msg).color(if t.err { DANGER } else { text })); }); }
        });
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}
