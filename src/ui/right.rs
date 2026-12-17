// Right panel: working changes with the commit box, or the details of the selected commit.
use super::*;

impl App {
    pub(super) fn right(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        if self.t.sel.is_some() { self.commit_panel(ui, acts); } else { self.wip_panel(ui, acts); }
    }

    // sort + Path/Tree toggle, shared by both views
    fn view_bar(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            if ui.add(egui::Button::new(RichText::new(if self.sort_desc { "⇅ Z-A" } else { "⇅ A-Z" }).size(14.0)).frame(false)).on_hover_text("Sort order").clicked() { acts.push(Act::SortToggle); }
            ui.add_space((ui.available_width() - 160.0).max(0.0) / 2.0 - 40.0);
            match seg(ui, self.settings.accent, &[("≡ Path", self.path_mode), ("▤ Tree", !self.path_mode)]) { Some(0) => acts.push(Act::PathMode(true)), Some(1) => acts.push(Act::PathMode(false)), _ => {} }
        });
    }

    fn wip_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let accent = self.settings.accent;
        let u: Vec<Entry> = self.t.snap.status.iter().filter(|e| e.unstaged()).cloned().collect();
        let s: Vec<Entry> = self.t.snap.status.iter().filter(|e| e.staged()).cloned().collect();
        let n = self.t.snap.status.len();
        // commit box pinned to the bottom
        egui::Panel::bottom("commit_box").frame(egui::Frame::new().fill(self.settings.panel).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Commit Message").size(15.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let was = self.t.amend;
                    ui.checkbox(&mut self.t.amend, "Amend");
                    if self.t.amend && !was && self.t.msg.is_empty() { // pre-fill with the last commit's subject
                        if let Some(c) = self.t.snap.commits.iter().find(|c| c.hash == self.t.snap.head.oid) { self.t.msg = c.subject.clone(); }
                    }
                });
            });
            ui.add_space(4.0);
            ui.add(egui::TextEdit::singleline(&mut self.t.msg).hint_text("Summary").font(FontId::proportional(17.0)).margin(egui::Margin::symmetric(10, 9)).desired_width(f32::INFINITY));
            ui.add_space(4.0);
            ui.add(egui::TextEdit::multiline(&mut self.t.desc).hint_text("Description").margin(egui::Margin::symmetric(10, 9)).desired_rows(4).desired_width(f32::INFINITY));
            ui.add_space(8.0);
            let msg = self.t.msg.trim().to_string(); let amend = self.t.amend;
            let ok = !msg.is_empty() && (amend || !s.is_empty()) && self.busy.is_none();
            let label = if msg.is_empty() { "Type a message to commit".to_string() } else if amend { "Amend last commit".into() } else if s.is_empty() { "Stage files to commit".into() } else { format!("Commit changes to {} file{}", s.len(), if s.len() == 1 { "" } else { "s" }) };
            let b = egui::Button::new(RichText::new(label).size(16.0).color(if ok { Color32::WHITE } else { Color32::from_white_alpha(100) })).fill(if ok { GREEN_BG } else { GREEN_BG.gamma_multiply(0.45) }).stroke(Stroke::new(1.0, GREEN.gamma_multiply(if ok { 0.9 } else { 0.4 })));
            if ui.add_sized([ui.available_width(), 40.0], b).clicked() && ok {
                let full = if self.t.desc.trim().is_empty() { msg } else { format!("{msg}\n\n{}", self.t.desc.trim()) };
                acts.push(Act::Run("Commit", if amend { Op::Amend(full) } else { Op::Commit(full) }));
            }
        });
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                if ui.add_enabled(n > 0, egui::Button::new(RichText::new("🗑").size(16.0).color(DANGER)).fill(DANGER.gamma_multiply(0.18))).on_hover_text("Discard all changes...").clicked() {
                    let files: Vec<String> = self.t.snap.status.iter().map(|e| e.file.clone()).collect();
                    acts.push(Act::Popup(confirm("Discard all changes?", vec![B::P(format!("Discard every change (staged and unstaged) in {n} file{}, back to HEAD?", if n == 1 { "" } else { "s" })), B::P("New files will be deleted. This cannot be undone.".into())], "Discard all", "Discard", Op::Discard { files, staged: true })));
                }
                ui.label(RichText::new(format!("{n} file change{} on", if n == 1 { "" } else { "s" })).size(15.5));
                egui::Frame::new().fill(accent.gamma_multiply(0.3)).corner_radius(5.0).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| { ui.label(RichText::new(&self.t.snap.head.branch).size(15.0).color(accent)); });
            });
            ui.add_space(8.0);
            self.view_bar(ui, acts);
            ui.add_space(8.0);
            let idle = self.busy.is_none();
            let well = shade(self.settings.panel, 0.82);
            // UNSTAGED
            let shut = self.t.collapsed.contains("sec:u");
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let r = ui.add(egui::Label::new(RichText::new(format!("{} Unstaged Files ({})", if shut { "▸" } else { "▾" }, u.len())).size(16.0)).sense(Sense::click()));
                if r.clicked() { acts.push(Act::Dir("sec:u".into())); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(10.0);
                    if ui.add_enabled(!u.is_empty() && idle, egui::Button::new(RichText::new("Stage all changes").size(14.5).color(Color32::from_rgb(150, 235, 160))).fill(GREEN_BG)).clicked() { acts.push(Act::Run("Stage", Op::Stage(u.iter().map(|e| e.file.clone()).collect()))); }
                });
            });
            if !shut { egui::Frame::new().fill(well).corner_radius(5.0).inner_margin(egui::Margin::same(8)).outer_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                ui.set_min_height(70.0); ui.set_width(ui.available_width());
                if u.is_empty() { ui.label(RichText::new("Nothing to stage").weak()); } else if self.path_mode { self.entry_list(ui, &u, 'u', acts); } else { self.tree(ui, &u, 'u', acts); }
            }); }
            ui.add_space(8.0);
            // STAGED
            let shut = self.t.collapsed.contains("sec:s");
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let r = ui.add(egui::Label::new(RichText::new(format!("{} Staged Files ({})", if shut { "▸" } else { "▾" }, s.len())).size(16.0)).sense(Sense::click()));
                if r.clicked() { acts.push(Act::Dir("sec:s".into())); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(10.0);
                    if ui.add_enabled(!s.is_empty() && idle, egui::Button::new(RichText::new("Unstage all changes").size(14.5).color(Color32::from_rgb(255, 150, 150))).fill(DANGER.gamma_multiply(0.18))).clicked() { acts.push(Act::Run("Unstage", Op::Unstage(s.iter().map(|e| e.file.clone()).collect()))); }
                });
            });
            if !shut { egui::Frame::new().fill(well).corner_radius(5.0).inner_margin(egui::Margin::same(8)).outer_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                ui.set_min_height(70.0); ui.set_width(ui.available_width());
                if s.is_empty() { ui.label(RichText::new("Nothing staged").weak()); } else if self.path_mode { self.entry_list(ui, &s, 's', acts); } else { self.tree(ui, &s, 's', acts); }
            }); }
        });
    }

    fn commit_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let (bg, accent) = (self.settings.bg, self.settings.accent);
        let Some(h) = self.t.sel.clone() else { return };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if ui.small_button("←").on_hover_text("Back to working changes").clicked() { acts.push(Act::Select(None)); }
                ui.label(RichText::new(format!("commit: {}", &h[..h.len().min(7)])).strong().size(15.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { ui.add_space(8.0); if ui.small_button("Copy").on_hover_text("Copy full hash").clicked() { acts.push(Act::Copy(h.clone())); } });
            });
            ui.add_space(4.0);
            if let Some(d) = self.t.details.clone() {
                let (head, rest) = d.body.split_once('\n').map(|(a, b)| (a.to_string(), b.trim().to_string())).unwrap_or((d.body.clone(), String::new()));
                egui::Frame::new().fill(shade(bg, 0.9)).corner_radius(6.0).inner_margin(12.0).outer_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().id_salt("msg").max_height(160.0).show(ui, |ui| {
                        ui.label(RichText::new(head).size(16.0).strong());
                        if !rest.is_empty() { ui.add_space(4.0); ui.label(RichText::new(rest).weak()); }
                    });
                });
                ui.add_space(10.0);
                let person = |ui: &mut egui::Ui, name: &str, verb: &str, date: &str| {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover()); avatar(ui.painter(), rect.center(), 19.0, name, true);
                        ui.vertical(|ui| { ui.label(RichText::new(name).strong().size(15.0)); ui.label(RichText::new(format!("{verb} @ {}", pretty_date(date))).weak().size(12.5)); });
                    });
                };
                person(ui, &d.author, "authored", &d.author_date);
                if d.committer != d.author || d.committer_date != d.author_date { ui.add_space(4.0); person(ui, &d.committer, "committed", &d.committer_date); }
                if !d.parents.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new(if d.parents.len() > 1 { "parents:" } else { "parent:" }).weak());
                        for p in &d.parents { let known = self.t.snap.commits.iter().any(|c| c.hash == *p);
                            let r = ui.add_enabled(known, egui::Link::new(&p[..p.len().min(7)])).on_hover_text(if known { "Go to this commit" } else { "Not in the loaded history" });
                            if r.clicked() { if let Some(i) = self.t.snap.commits.iter().position(|c| c.hash == *p) { acts.push(Act::Select(Some(p.clone()))); self.t.scroll_to = Some(i); } } }
                    });
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(format!("{} file change{}", self.t.files.len(), if self.t.files.len() == 1 { "" } else { "s" })).size(15.5).color(accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(10.0);
                    let mut all = self.t.all_files; if ui.checkbox(&mut all, "View all files").changed() { acts.push(Act::AllFiles(all)); }
                });
            });
            ui.add_space(6.0);
            self.view_bar(ui, acts);
            ui.add_space(8.0);
            egui::Frame::new().fill(shade(self.settings.panel, 0.82)).corner_radius(5.0).inner_margin(egui::Margin::same(8)).outer_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.path_mode { self.flat_list(ui, acts); } else { self.tree(ui, &self.t.files, 'c', acts); }
            });
        });
    }

    // staged / unstaged files as a flat, sorted list: dim folder, bright file name
    fn entry_list(&self, ui: &mut egui::Ui, list: &[Entry], kind: char, acts: &mut Vec<Act>) {
        let mut idx: Vec<usize> = (0..list.len()).collect();
        idx.sort_by(|a, b| list[*a].file.to_lowercase().cmp(&list[*b].file.to_lowercase()));
        if self.sort_desc { idx.reverse(); }
        for i in idx.into_iter().take(2000) { self.file_row(ui, &list[i], kind, true, acts); }
    }
    // commit files as a sorted flat list
    fn flat_list(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let mut idx: Vec<usize> = (0..self.t.files.len()).collect();
        idx.sort_by(|a, b| self.t.files[*a].file.to_lowercase().cmp(&self.t.files[*b].file.to_lowercase()));
        if self.sort_desc { idx.reverse(); }
        for i in idx.into_iter().take(2000) { self.file_row(ui, &self.t.files[i], 'c', true, acts); }
    }
    // one file: status icon, name (folder dimmed when `full`), hover buttons to stage / unstage
    fn file_row(&self, ui: &mut egui::Ui, e: &Entry, kind: char, full: bool, acts: &mut Vec<Act>) {
        let letter = match kind { 'u' => if e.untracked() { '?' } else { e.code[1] }, _ => e.code[0] };
        let (ic, color) = status_icon(letter, self.settings.add, self.settings.del);
        let src = match kind { 'u' => Src::Unstaged, 's' => Src::Staged, _ => Src::Commit(self.t.sel.clone().unwrap_or_default()) };
        let on = self.t.cur.as_ref().map_or(false, |c| c.file == e.file && c.src == src);
        let (dir, name) = if full { match e.file.rfind('/') { Some(k) => (&e.file[..=k], &e.file[k + 1..]), None => ("", e.file.as_str()) } } else { ("", e.file.trim_end_matches('/').rsplit('/').next().unwrap_or("")) };
        let r = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(RichText::new(ic).color(color).size(15.0)); ui.add_space(8.0);
            if !dir.is_empty() { ui.label(RichText::new(dir).size(14.5).color(self.settings.text.gamma_multiply(0.55))); }
            let r = ui.selectable_label(on, RichText::new(name).size(15.0)).on_hover_text(&e.file);
            if r.clicked() { acts.push(Act::OpenFile(e.file.clone(), src.clone(), e.untracked())); }
            if kind != 'c' {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new(if kind == 'u' { "+" } else { "−" }).size(16.0).color(if kind == 'u' { self.settings.add } else { self.settings.del })).frame(false)).on_hover_text(if kind == 'u' { "Stage" } else { "Unstage" }).clicked() {
                        acts.push(if kind == 'u' { Act::Run("Stage", Op::Stage(vec![e.file.clone()])) } else { Act::Run("Unstage", Op::Unstage(vec![e.file.clone()])) });
                    }
                });
            }
            r
        }).inner;
        if kind != 'c' { r.context_menu(|ui| self.entry_menu(ui, &[e], kind, &e.file, false, acts)); }
    }

    fn tree(&self, ui: &mut egui::Ui, list: &[Entry], kind: char, acts: &mut Vec<Act>) { let root = build_tree(list); self.tree_node(ui, &root, "", kind, list, acts); }
    fn tree_node(&self, ui: &mut egui::Ui, node: &Node, base: &str, kind: char, list: &[Entry], acts: &mut Vec<Act>) {
        for (name, child) in &node.dirs {
            let (mut d, mut label, mut path) = (child, name.clone(), format!("{base}{name}/"));
            while d.files.is_empty() && d.dirs.len() == 1 { let (k, v) = d.dirs.iter().next().unwrap(); label = format!("{label}/{k}"); path = format!("{path}{k}/"); d = v; } // a/b/c/ shows as one row
            let key = format!("{kind}:{path}"); let shut = self.t.collapsed.contains(&key);
            let items: Vec<&Entry> = list.iter().filter(|e| in_dir(&e.file, &path)).collect();
            let r = ui.horizontal(|ui| {
                let r = ui.selectable_label(false, RichText::new(format!("{} {}  ({})", if shut { "▸" } else { "▾" }, label, d.n)).size(15.0).color(self.settings.text.gamma_multiply(0.7))).on_hover_text(&path);
                if r.clicked() { acts.push(Act::Dir(key.clone())); }
                if kind != 'c' {
                    let stage = kind == 'u';
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new(if stage { "+" } else { "−" }).size(16.0).color(if stage { self.settings.add } else { self.settings.del })).frame(false)).on_hover_text(if stage { "Stage folder" } else { "Unstage folder" }).clicked() {
                            let fs: Vec<String> = items.iter().filter(|e| if stage { e.unstaged() } else { e.staged() }).map(|e| e.file.clone()).collect();
                            if !fs.is_empty() { acts.push(if stage { Act::Run("Stage", Op::Stage(fs)) } else { Act::Run("Unstage", Op::Unstage(fs)) }); }
                        }
                    });
                }
                r
            }).inner;
            if kind != 'c' { r.context_menu(|ui| self.entry_menu(ui, &items, kind, &path, true, acts)); }
            if !shut { ui.indent(&key, |ui| self.tree_node(ui, d, &path, kind, list, acts)); }
        }
        let mut files = node.files.clone(); files.sort_by(|a, b| list[*a].file.cmp(&list[*b].file)); if self.sort_desc { files.reverse(); }
        for i in files { self.file_row(ui, &list[i], kind, false, acts); }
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
}
