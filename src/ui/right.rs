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
            match seg(ui, self.settings.accent, &[(ic::LIST, "Path", self.path_mode), (ic::TREE, "Tree", !self.path_mode)], false) { Some(0) => acts.push(Act::PathMode(true)), Some(1) => acts.push(Act::PathMode(false)), _ => {} }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if ui.add(egui::Button::new(RichText::new(if self.sort_desc { "Z to A" } else { "A to Z" }).size(T_S)).frame(false)).on_hover_text("Change sort order").clicked() { acts.push(Act::SortToggle); }
                ui.label(RichText::new(ic::SORT).font(icon(11.0)).weak());
            });
        });
    }
    // a list heading: chevron + title + count, an action on the right
    fn list_head(&self, ui: &mut egui::Ui, key: &str, title: &str, n: usize, action: &str, col: Color32, on: bool, acts: &mut Vec<Act>) -> bool {
        let shut = self.t.collapsed.contains(key); let mut hit = false;
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            let r = ui.add(egui::Button::new(RichText::new(format!("{}  {title}", if shut { ic::RIGHT } else { ic::DOWN })).font(disp(T_B))).frame(false)).on_hover_cursor(HAND);
            ui.label(RichText::new(n.to_string()).size(T_S).weak());
            if r.clicked() { acts.push(Act::Dir(key.into())); }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(10.0);
                hit = ui.add_enabled(on, egui::Button::new(RichText::new(action).size(T_S).color(col)).fill(col.gamma_multiply(0.14))).clicked();
            });
        });
        hit
    }

    fn wip_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let accent = self.settings.accent;
        let u: Vec<Entry> = self.t.snap.status.iter().filter(|e| e.unstaged()).cloned().collect();
        let s: Vec<Entry> = self.t.snap.status.iter().filter(|e| e.staged()).cloned().collect();
        let n = self.t.snap.status.len();
        // commit box pinned to the bottom
        egui::Panel::bottom("commit_box").frame(egui::Frame::new().fill(self.settings.panel).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Commit message").font(disp(T_B)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let was = self.t.amend;
                    ui.checkbox(&mut self.t.amend, "Amend").on_hover_cursor(HAND);
                    if self.t.amend && !was && self.t.msg.is_empty() { // pre-fill with the last commit's subject
                        if let Some(c) = self.t.snap.commits.iter().find(|c| c.hash == self.t.snap.head.oid) { self.t.msg = c.subject.clone(); }
                    }
                });
            });
            ui.add_space(4.0);
            ui.add(egui::TextEdit::singleline(&mut self.t.msg).hint_text("Summary").font(FontId::proportional(T_B)).margin(egui::Margin::symmetric(8, 7)).desired_width(f32::INFINITY));
            ui.add_space(4.0);
            ui.add(egui::TextEdit::multiline(&mut self.t.desc).hint_text("Description (optional)").margin(egui::Margin::symmetric(8, 7)).desired_rows(3).desired_width(f32::INFINITY));
            ui.add_space(8.0);
            let msg = self.t.msg.trim().to_string(); let amend = self.t.amend;
            let ok = !msg.is_empty() && (amend || !s.is_empty()) && self.busy.is_none();
            let label = if msg.is_empty() { "Type a message to commit".to_string() } else if amend { "Amend last commit".into() } else if s.is_empty() { "Stage files to commit".into() } else { format!("Commit {} file{}", s.len(), if s.len() == 1 { "" } else { "s" }) };
            if ui.add_sized([ui.available_width(), 34.0], primary(label, ok, accent)).clicked() && ok {
                let full = if self.t.desc.trim().is_empty() { msg } else { format!("{msg}\n\n{}", self.t.desc.trim()) };
                acts.push(Act::Run("Commit", if amend { Op::Amend(full) } else { Op::Commit(full) }));
            }
        });
        ui.scope(|ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new(format!("{n} changed file{} on", if n == 1 { "" } else { "s" })).font(disp(T_B)));
                ui.label(RichText::new(&self.t.snap.head.branch).font(disp(T_B)).color(accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(6.0);
                    let r = ui.add_enabled(n > 0, egui::Button::new(RichText::new(ic::TRASH).font(icon(13.0)).color(DANGER)).frame(false)).on_hover_text("Discard all changes...").on_disabled_hover_text("Nothing to discard");
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, n > 0, "Discard all changes"));
                    if r.clicked() {
                        let files: Vec<String> = self.t.snap.status.iter().map(|e| e.file.clone()).collect();
                        acts.push(Act::Popup(confirm("Discard all changes?", vec![B::P(format!("Discard every change (staged and unstaged) in {n} file{}, back to HEAD?", if n == 1 { "" } else { "s" })), B::P("New files will be deleted. This cannot be undone.".into())], &format!("Discard {n} file{}", if n == 1 { "" } else { "s" }), "Discard", Op::Discard { files, staged: true })));
                    }
                });
            });
            ui.add_space(6.0);
            self.view_bar(ui, acts);
            ui.add_space(8.0);
            let idle = self.busy.is_none();
            let list_frame = egui::Frame::new().fill(WELL).corner_radius(5.0).inner_margin(egui::Margin::same(4)).outer_margin(egui::Margin::symmetric(10, 4));
            let total = (ui.available_height() - 2.0 * 34.0 - 14.0 - 20.0).max(120.0); // room for the two lists
            // unstaged
            let shut = self.t.collapsed.contains("sec:u");
            if self.list_head(ui, "sec:u", "Unstaged", u.len(), "Stage all", self.settings.add, !u.is_empty() && idle, acts) { acts.push(Act::Run("Stage", Op::Stage(u.iter().map(|e| e.file.clone()).collect()))); }
            if !shut { let fh = (total * self.split - 24.0).max(60.0); list_frame.show(ui, |ui| {
                ui.set_width(ui.available_width()); ui.set_height(fh); egui::ScrollArea::vertical().id_salt("us").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if u.is_empty() { ui.add_space(6.0); ui.label(RichText::new("  No unstaged changes").weak()); } else if self.path_mode { self.entry_list(ui, &u, 'u', acts); } else { self.tree(ui, &u, 'u', acts); }
            }); }); }
            // draggable divider: how much room unstaged vs staged get
            let (dr, dresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 12.0), Sense::drag());
            let dresp = dresp.on_hover_cursor(egui::CursorIcon::ResizeVertical);
            if dresp.dragged() { self.split = (self.split + dresp.drag_delta().y / total).clamp(0.1, 0.9); }
            ui.painter().rect_filled(Rect::from_center_size(dr.center(), Vec2::new(36.0, 3.0)), 2.0, Color32::from_white_alpha(if dresp.hovered() || dresp.dragged() { 110 } else { 35 }));
            // staged
            let shut = self.t.collapsed.contains("sec:s");
            if self.list_head(ui, "sec:s", "Staged", s.len(), "Unstage all", self.settings.text, !s.is_empty() && idle, acts) { acts.push(Act::Run("Unstage", Op::Unstage(s.iter().map(|e| e.file.clone()).collect()))); }
            if !shut { let fh = (ui.available_height() - 12.0).max(60.0); list_frame.show(ui, |ui| {
                ui.set_width(ui.available_width()); ui.set_height(fh); egui::ScrollArea::vertical().id_salt("ss").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if s.is_empty() { ui.add_space(6.0); ui.label(RichText::new("  Stage files to include them in the next commit").weak()); } else if self.path_mode { self.entry_list(ui, &s, 's', acts); } else { self.tree(ui, &s, 's', acts); }
            }); }); }
        });
    }

    fn commit_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let accent = self.settings.accent;
        let Some(h) = self.t.sel.clone() else { return };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                if icon_btn(ui, ic::BACK, "Back to working changes", true) { acts.push(Act::Select(None)); }
                ui.label(RichText::new("Commit").font(disp(T_B)));
                ui.label(RichText::new(&h[..h.len().min(7)]).monospace().color(accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { ui.add_space(4.0); if icon_btn(ui, ic::COPY, "Copy full hash", true) { acts.push(Act::Copy(h.clone())); } });
            });
            ui.add_space(4.0);
            if let Some(d) = self.t.details.clone() {
                let (head, rest) = d.body.split_once('\n').map(|(a, b)| (a.to_string(), b.trim().to_string())).unwrap_or((d.body.clone(), String::new()));
                egui::Frame::new().fill(WELL).corner_radius(5.0).inner_margin(12.0).outer_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().id_salt("msg").max_height(180.0).show(ui, |ui| {
                        ui.label(RichText::new(head).font(strong(T_H - 1.0)));
                        if !rest.is_empty() { ui.add_space(6.0); ui.label(RichText::new(rest).color(dim(self.settings.text))); }
                    });
                });
                ui.add_space(10.0);
                let person = |ui: &mut egui::Ui, name: &str, verb: &str, date: &str| {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover()); avatar(ui.painter(), rect.center(), 16.0, name, true);
                        ui.vertical(|ui| { ui.spacing_mut().item_spacing.y = 1.0; ui.label(RichText::new(name).font(strong(T_B))); ui.label(RichText::new(format!("{verb} {}", pretty_date(date).replace(" @ ", " at "))).weak().size(T_S)); });
                    });
                };
                person(ui, &d.author, "authored", &d.author_date);
                if d.committer != d.author || d.committer_date != d.author_date { ui.add_space(4.0); person(ui, &d.committer, "committed", &d.committer_date); }
                if !d.parents.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new(if d.parents.len() > 1 { "Parents" } else { "Parent" }).weak());
                        for p in &d.parents { let known = self.t.snap.commits.iter().any(|c| c.hash == *p);
                            let r = ui.add_enabled(known, egui::Link::new(RichText::new(&p[..p.len().min(7)]).monospace())).on_hover_text("Go to this commit").on_disabled_hover_text("Not in the loaded history");
                            if r.clicked() { if let Some(i) = self.t.snap.commits.iter().position(|c| c.hash == *p) { acts.push(Act::Select(Some(p.clone()))); self.t.scroll_to = Some(i); } } }
                    });
                }
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let n = self.t.files.len();
                ui.label(RichText::new(if self.t.all_files { format!("{n} file{}", if n == 1 { "" } else { "s" }) } else { format!("{n} changed file{}", if n == 1 { "" } else { "s" }) }).font(disp(T_B)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(10.0);
                    let mut all = self.t.all_files; if ui.checkbox(&mut all, RichText::new("Show all files").size(T_S)).on_hover_cursor(HAND).changed() { acts.push(Act::AllFiles(all)); }
                });
            });
            ui.add_space(6.0);
            self.view_bar(ui, acts);
            ui.add_space(8.0);
            egui::Frame::new().fill(WELL).corner_radius(5.0).inner_margin(egui::Margin::same(4)).outer_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
                ui.set_width(ui.available_width()); ui.spacing_mut().item_spacing.y = 0.0;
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
        let (glyph, color) = status_icon(letter, self.settings.add, self.settings.del);
        let src = match kind { 'u' => Src::Unstaged, 's' => Src::Staged, _ => Src::Commit(self.t.sel.clone().unwrap_or_default()) };
        let on = self.t.cur.as_ref().map_or(false, |c| c.file == e.file && c.src == src);
        let (dir, name) = if full { match e.file.rfind('/') { Some(k) => (&e.file[..=k], &e.file[k + 1..]), None => ("", e.file.as_str()) } } else { ("", e.file.trim_end_matches('/').rsplit('/').next().unwrap_or("")) };
        // a row: status icon, name (the folder dimmed, the file name bright), stage / unstage on the right
        let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click()); let r = r.on_hover_cursor(HAND);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &e.file));
        let btn = Rect::from_center_size(Pos2::new(rect.right() - 15.0, rect.center().y), Vec2::new(24.0, 22.0));
        let bresp = (kind != 'c').then(|| ui.interact(btn, ui.make_persistent_id(("fbtn", &e.file, kind)), Sense::click()).on_hover_cursor(HAND));
        let p = ui.painter_at(rect);
        if on { p.rect_filled(rect, 4.0, self.settings.accent.gamma_multiply(0.22)); } else if r.hovered() { p.rect_filled(rect, 4.0, HOVER); }
        p.text(Pos2::new(rect.left() + 14.0, rect.center().y), Align2::CENTER_CENTER, glyph, icon(11.0), color);
        // a long path keeps its file name: the folder part is clipped first
        let end = if kind != 'c' { btn.left() - 4.0 } else { rect.right() - 8.0 };
        let fnt = FontId::proportional(T_B); let room = end - rect.left() - 28.0;
        let name_w = p.layout_no_wrap(name.to_string(), fnt.clone(), self.settings.text).size().x;
        let dir = if dir.is_empty() { String::new() } else { fit_mid(&p, dir, (room - name_w).max(24.0), &fnt) };
        let mut job = egui::text::LayoutJob::default();
        if !dir.is_empty() { job.append(&dir, 0.0, egui::TextFormat::simple(fnt.clone(), dim(self.settings.text))); }
        job.append(name, 0.0, egui::TextFormat::simple(fnt, self.settings.text));
        let g = p.layout_job(job);
        p.with_clip_rect(Rect::from_min_max(rect.min, Pos2::new(end, rect.bottom()))).galley(Pos2::new(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, self.settings.text);
        let mut staged_click = false;
        if let Some(b) = &bresp {
            let stage = kind == 'u'; let c = if stage { self.settings.add } else { self.settings.text };
            b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if stage { "Stage" } else { "Unstage" }));
            if b.hovered() { p.rect_filled(btn, 4.0, c.gamma_multiply(0.2)); }
            p.text(btn.center(), Align2::CENTER_CENTER, if stage { ic::ADD } else { ic::REMOVE }, icon(11.0), if b.hovered() || r.hovered() { c } else { dim(c).gamma_multiply(0.7) });
            staged_click = b.clone().on_hover_text(if stage { "Stage" } else { "Unstage" }).clicked();
        }
        let r = r.on_hover_text(&e.file);
        if staged_click { acts.push(if kind == 'u' { Act::Run("Stage", Op::Stage(vec![e.file.clone()])) } else { Act::Run("Unstage", Op::Unstage(vec![e.file.clone()])) }); }
        else if r.clicked() { acts.push(Act::OpenFile(e.file.clone(), src.clone(), e.untracked())); }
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
                let r = ui.add(egui::Button::new(RichText::new(format!("{}  {}  ", if shut { ic::RIGHT } else { ic::DOWN }, label)).color(dim(self.settings.text))).frame(false)).on_hover_text(&path);
                ui.label(RichText::new(d.n.to_string()).size(T_S).weak());
                if r.clicked() { acts.push(Act::Dir(key.clone())); }
                if kind != 'c' {
                    let stage = kind == 'u';
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(ui, if stage { ic::ADD } else { ic::REMOVE }, if stage { "Stage folder" } else { "Unstage folder" }, true) {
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
