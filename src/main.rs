#![windows_subsystem = "windows"]
use eframe::egui::{self, Align2, Color32, FontId, Pos2, RichText, Sense, Stroke, Vec2};
use std::os::windows::process::CommandExt;
use std::process::Command;

// ---------- git ----------
const NO_WINDOW: u32 = 0x0800_0000;
fn run(repo: &str, args: &[&str]) -> Result<(String, String), String> {
    let o = Command::new("git").arg("-C").arg(repo).args(args)
        .env("GIT_EDITOR", "true").env("GIT_TERMINAL_PROMPT", "0")
        .creation_flags(NO_WINDOW).output().map_err(|e| format!("cannot run git: {e}"))?;
    let (out, err) = (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned());
    if o.status.success() { Ok((out, err)) } else { Err(format!("{out}{err}")) }
}
fn git(repo: &str, args: &[&str]) -> Result<String, String> { run(repo, args).map(|x| x.0) } // stdout only, for parsing
fn git_all(repo: &str, args: &[&str]) -> Result<String, String> { run(repo, args).map(|(o, e)| format!("{o}{e}")) } // for actions: progress is on stderr

#[derive(Clone)]
struct Commit { hash: String, parents: Vec<String>, author: String, date: String, refs: Vec<String>, subject: String }
#[derive(Clone)]
struct Entry { code: [char; 2], path: String }
impl Entry {
    fn untracked(&self) -> bool { self.code == ['?', '?'] }
    fn staged(&self) -> bool { !self.untracked() && self.code[0] != ' ' }
    fn unstaged(&self) -> bool { self.untracked() || self.code[1] != ' ' }
}

fn load_log(repo: &str) -> Result<Vec<Commit>, String> {
    let out = git(repo, &["log", "--all", "--date-order", "-n", "3000", "--format=%H\x1f%P\x1f%an\x1f%as\x1f%D\x1f%s"])?;
    Ok(out.lines().filter_map(|l| {
        let f: Vec<&str> = l.split('\x1f').collect();
        (f.len() == 6).then(|| Commit {
            hash: f[0].into(), parents: f[1].split_whitespace().map(String::from).collect(), author: f[2].into(), date: f[3].into(),
            refs: f[4].split(", ").filter(|s| !s.is_empty()).map(|s| s.replace("HEAD -> ", "")).collect(), subject: f[5].into(),
        })
    }).collect())
}
fn load_status(repo: &str) -> Vec<Entry> {
    let out = git(repo, &["status", "--porcelain=v1", "-z", "-uall"]).unwrap_or_default();
    let mut t = out.split('\0');
    let mut v = vec![];
    while let Some(e) = t.next() {
        let c: Vec<char> = e.chars().collect();
        if c.len() < 4 { continue; }
        if c[0] == 'R' || c[0] == 'C' { t.next(); } // the original name follows as its own token
        v.push(Entry { code: [c[0], c[1]], path: e[3..].to_string() });
    }
    v
}
fn commit_files(repo: &str, hash: &str) -> Vec<Entry> { // --first-parent: a merge shows what it brought in
    let out = git(repo, &["show", "--format=", "--first-parent", "--name-status", "-z", hash]).unwrap_or_default();
    let mut t = out.split('\0').filter(|s| !s.is_empty());
    let mut v = vec![];
    while let Some(s) = t.next() {
        let c = s.chars().next().unwrap_or(' ');
        let mut p = t.next().unwrap_or("");
        if c == 'R' || c == 'C' { p = t.next().unwrap_or(p); }
        v.push(Entry { code: [c, ' '], path: p.to_string() });
    }
    v
}
fn op_in_progress(repo: &str) -> Option<&'static str> {
    let gd = git(repo, &["rev-parse", "--absolute-git-dir"]).ok()?; let gd = std::path::Path::new(gd.trim());
    [("rebase-merge", "rebase"), ("rebase-apply", "rebase"), ("MERGE_HEAD", "merge"), ("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert")]
        .iter().find(|(f, _)| gd.join(f).exists()).map(|x| x.1)
}

// ---------- graph layout (same lane algorithm as the web version) ----------
struct Lane { col: usize, before: Vec<Option<String>>, outs: Vec<usize>, merged: Vec<usize> }
fn layout(cs: &[Commit]) -> Vec<Lane> {
    let mut lanes: Vec<Option<String>> = vec![];
    cs.iter().map(|c| {
        let before = lanes.clone();
        let col = match lanes.iter().position(|l| l.as_deref() == Some(&c.hash)) {
            Some(i) => i,
            None => { let i = lanes.iter().position(|l| l.is_none()).unwrap_or(lanes.len()); if i == lanes.len() { lanes.push(None); } lanes[i] = Some(c.hash.clone()); i }
        };
        let merged: Vec<usize> = lanes.iter().enumerate().filter(|(_, h)| h.as_deref() == Some(&c.hash)).map(|(i, _)| i).collect();
        for &i in &merged { lanes[i] = None; }
        let mut outs = vec![];
        for (n, p) in c.parents.iter().enumerate() {
            let k = match lanes.iter().position(|l| l.as_deref() == Some(p.as_str())) {
                Some(k) => k,
                None => {
                    let k = if n == 0 { col } else { lanes.iter().position(|l| l.is_none()).unwrap_or(lanes.len()) };
                    if k == lanes.len() { lanes.push(None); } lanes[k] = Some(p.clone()); k
                }
            };
            outs.push(k);
        }
        while matches!(lanes.last(), Some(None)) { lanes.pop(); }
        Lane { col, before, outs, merged }
    }).collect()
}

// ---------- app ----------
#[derive(Clone, PartialEq)]
enum Src { Unstaged, Staged, Commit(String) }
enum Dialog { Error(String), Reset(String, &'static str), Name { tag: bool, hash: String, input: String } }
enum Act { Select(Option<usize>), Git(Vec<String>), Reset(String, &'static str), Name(bool, String), Copy(String) }

struct App {
    repo: String, repo_edit: String, commits: Vec<Commit>, lanes: Vec<Lane>, gw: f32, status: Vec<Entry>,
    branch: String, op: Option<&'static str>, sel: Option<usize>, files: Vec<Entry>,
    file: Option<(String, Src)>, diff: String, msg: String, dialog: Option<Dialog>, note: String,
}
const W: f32 = 14.0; const ROW: f32 = 22.0;
const COLORS: [Color32; 8] = [Color32::from_rgb(0x4e, 0xa1, 0xff), Color32::from_rgb(0xe0, 0x6c, 0x75), Color32::from_rgb(0x98, 0xc3, 0x79), Color32::from_rgb(0xe5, 0xc0, 0x7b),
    Color32::from_rgb(0xc6, 0x78, 0xdd), Color32::from_rgb(0x56, 0xb6, 0xc2), Color32::from_rgb(0xd1, 0x9a, 0x66), Color32::from_rgb(0xab, 0xb2, 0xbf)];
fn cfg_path() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("GitMastardy").join("repo.txt") }

impl App {
    fn new() -> Self {
        let repo = std::env::args().nth(1).or_else(|| std::fs::read_to_string(cfg_path()).ok().map(|s| s.trim().to_string()))
            .unwrap_or_else(|| std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default());
        let mut a = App { repo_edit: repo.clone(), repo, commits: vec![], lanes: vec![], gw: 40.0, status: vec![], branch: String::new(), op: None, sel: None,
            files: vec![], file: None, diff: String::new(), msg: String::new(), dialog: None, note: String::new() };
        a.reload(); a
    }
    fn reload(&mut self) {
        self.status = load_status(&self.repo);
        self.op = op_in_progress(&self.repo);
        self.branch = git(&self.repo, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_else(|_| "(not a repo)".into());
        match load_log(&self.repo) {
            Ok(c) => { self.commits = c; }
            Err(e) => { self.commits.clear(); self.note = e.lines().next().unwrap_or("").to_string(); }
        }
        self.lanes = layout(&self.commits);
        let maxl = self.lanes.iter().map(|l| l.before.len().max(l.col + 1).max(l.outs.iter().map(|o| o + 1).max().unwrap_or(0))).max().unwrap_or(1).max(1);
        self.gw = maxl as f32 * W + 10.0;
        if self.sel.map_or(false, |i| i >= self.commits.len()) { self.sel = None; }
        self.files = self.sel.map(|i| commit_files(&self.repo, &self.commits[i].hash)).unwrap_or_default();
        self.load_diff();
    }
    fn load_diff(&mut self) {
        let Some((f, src)) = self.file.clone() else { return; };
        let r = &self.repo;
        self.diff = match &src {
            Src::Unstaged if self.status.iter().any(|e| e.path == f && e.untracked()) => match std::fs::read(std::path::Path::new(r).join(&f)) {
                Ok(b) if b.contains(&0) => "[binary file]".into(),
                Ok(b) => String::from_utf8_lossy(&b).lines().map(|l| format!("+{l}\n")).collect::<String>(),
                Err(e) => e.to_string() },
            Src::Unstaged => git(r, &["diff", "-U3", "--", &f]).unwrap_or_else(|e| e),
            Src::Staged => git(r, &["diff", "--cached", "-U3", "--", &f]).unwrap_or_else(|e| e),
            Src::Commit(h) => git(r, &["show", "--format=", "--first-parent", "-U3", h, "--", &f]).unwrap_or_else(|e| e),
        };
    }
    fn act(&mut self, args: &[&str]) {
        match git_all(&self.repo, args) {
            Ok(o) => self.note = o.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("done").to_string(),
            Err(e) => self.dialog = Some(Dialog::Error(e)),
        }
        self.reload();
    }
    fn set_repo(&mut self) {
        self.repo = self.repo_edit.trim().to_string(); self.sel = None; self.file = None;
        if let Some(d) = cfg_path().parent() { let _ = std::fs::create_dir_all(d); let _ = std::fs::write(cfg_path(), &self.repo); }
        self.reload();
    }
    fn pick(&mut self, path: &str, src: Src) { self.file = Some((path.to_string(), src)); self.load_diff(); }
    fn apply(&mut self, a: Act) {
        match a {
            Act::Select(i) => { self.sel = i; self.file = None; self.files = i.map(|i| commit_files(&self.repo, &self.commits[i].hash)).unwrap_or_default(); }
            Act::Git(v) => { let r: Vec<&str> = v.iter().map(|s| s.as_str()).collect(); self.act(&r); }
            Act::Reset(h, m) => self.dialog = Some(Dialog::Reset(h, m)),
            Act::Name(tag, h) => self.dialog = Some(Dialog::Name { tag, hash: h, input: String::new() }),
            Act::Copy(h) => { self.note = format!("copied {}", &h[..7]); }
        }
    }
    fn graph_row(&self, ui: &mut egui::Ui, r: usize) -> egui::Response {
        let c = &self.commits[r]; let l = &self.lanes[r];
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
        let p = ui.painter_at(rect);
        if self.sel == Some(r) { p.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(80, 130, 255, 50)); } else if resp.hovered() { p.rect_filled(rect, 0.0, Color32::from_white_alpha(10)); }
        let x = |i: usize| rect.left() + i as f32 * W + W / 2.0 + 2.0;
        let (y0, ym, y1) = (rect.top(), rect.center().y, rect.bottom());
        let col = |i: usize| COLORS[i % COLORS.len()];
        let st = |i: usize| Stroke::new(2.0, col(i));
        for (j, h) in l.before.iter().enumerate() { if h.is_some() && !l.merged.contains(&j) { p.line_segment([Pos2::new(x(j), y0), Pos2::new(x(j), y1)], st(j)); } }
        for &j in &l.merged { if l.before.get(j).map_or(false, |h| h.is_some()) { p.line_segment([Pos2::new(x(j), y0), Pos2::new(x(l.col), ym)], st(j)); } }
        for &k in &l.outs { p.line_segment([Pos2::new(x(l.col), ym), Pos2::new(x(k), y1)], st(k)); }
        p.circle_filled(Pos2::new(x(l.col), ym), 5.0, col(l.col));
        let mut tx = rect.left() + self.gw;
        let f = FontId::proportional(13.0);
        for rf in &c.refs {
            let (bg, fg) = if rf.starts_with("tag:") { (Color32::from_rgb(90, 70, 20), Color32::from_rgb(255, 220, 130)) }
                else if rf.contains('/') { (Color32::from_rgb(30, 60, 80), Color32::from_rgb(140, 210, 235)) } else { (Color32::from_rgb(30, 80, 50), Color32::from_rgb(150, 235, 170)) };
            let g = p.layout_no_wrap(rf.clone(), FontId::proportional(11.0), fg);
            let b = egui::Rect::from_min_size(Pos2::new(tx, ym - g.size().y / 2.0 - 1.0), g.size() + Vec2::new(8.0, 2.0));
            p.rect_filled(b, 3.0, bg); p.galley(b.min + Vec2::new(4.0, 1.0), g, fg); tx = b.right() + 4.0;
        }
        let meta = format!("{}   {}", c.author, c.date);
        let mg = p.layout_no_wrap(meta, f.clone(), Color32::GRAY);
        p.galley(Pos2::new(rect.right() - mg.size().x - 8.0, ym - mg.size().y / 2.0), mg.clone(), Color32::GRAY);
        let sub = p.layout(c.subject.clone(), f, ui.visuals().text_color(), (rect.right() - mg.size().x - 20.0 - tx).max(40.0));
        p.galley(Pos2::new(tx, ym - 8.0), sub, ui.visuals().text_color());
        resp
    }
    fn file_list(&self, ui: &mut egui::Ui, title: &str, kind: Src, list: &[Entry], pick: &mut Option<(String, Src)>, mv: &mut Option<(Vec<String>, bool)>) {
        let btn = match kind { Src::Unstaged => Some(("Stage all", true)), Src::Staged => Some(("Unstage all", false)), _ => None };
        ui.horizontal(|ui| {
            ui.strong(format!("{title} ({})", list.len()));
            if let Some((lbl, stage)) = btn { if !list.is_empty() && ui.small_button(lbl).clicked() { *mv = Some((list.iter().map(|e| e.path.clone()).collect(), stage)); } }
        });
        for e in list {
            ui.horizontal(|ui| {
                let letter = match kind { Src::Unstaged => if e.untracked() { '?' } else { e.code[1] }, Src::Staged => e.code[0], _ => e.code[0] };
                let color = match letter { 'A' | '?' => Color32::from_rgb(120, 200, 120), 'D' => Color32::from_rgb(230, 110, 110), 'U' => Color32::from_rgb(255, 160, 60), _ => Color32::from_rgb(230, 190, 100) };
                ui.label(RichText::new(letter.to_string()).monospace().color(color));
                let on = self.file.as_ref().map_or(false, |(p, s)| *p == e.path && *s == kind);
                if ui.selectable_label(on, &e.path).clicked() { *pick = Some((e.path.clone(), kind.clone())); }
                match kind {
                    Src::Unstaged => { if ui.small_button("+").clicked() { *mv = Some((vec![e.path.clone()], true)); } }
                    Src::Staged => { if ui.small_button("-").clicked() { *mv = Some((vec![e.path.clone()], false)); } }
                    _ => {}
                }
            });
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        let mut action: Option<Act> = None;
        let mut pick: Option<(String, Src)> = None;
        let mut mv: Option<(Vec<String>, bool)> = None;
        let mut do_commit = false;
        let mut do_back = false;
        let mut op_cmd: Option<bool> = None; // Some(true) continue, Some(false) abort

        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Repo");
                let r = ui.add(egui::TextEdit::singleline(&mut self.repo_edit).desired_width(ui.available_width() - 260.0));
                if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ui.button("Open").clicked() { self.set_repo(); }
                if ui.button("Reload").clicked() { self.reload(); }
                ui.label(RichText::new(format!("on {}", self.branch)).strong());
            });
            if let Some(op) = self.op {
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::from_rgb(255, 170, 60), format!("{op} in progress"));
                    if ui.button("Continue").clicked() { op_cmd = Some(true); }
                    if ui.button("Abort").clicked() { op_cmd = Some(false); }
                });
            }
        });
        egui::Panel::bottom("note").show(ui, |ui| { ui.label(RichText::new(&self.note).weak()); });

        egui::Panel::right("right").default_size(340.0).min_size(240.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(i) = self.sel {
                    let c = &self.commits[i];
                    if ui.button("< Working changes").clicked() { do_back = true; }
                    ui.add_space(4.0);
                    ui.label(RichText::new(&c.subject).strong());
                    ui.label(RichText::new(format!("{} \u{b7} {} \u{b7} {}", &c.hash[..10], c.author, c.date)).weak());
                    ui.separator();
                    let files = self.files.clone();
                    self.file_list(ui, "Files changed", Src::Commit(c.hash.clone()), &files, &mut pick, &mut mv);
                } else {
                    let (u, s): (Vec<Entry>, Vec<Entry>) = (self.status.iter().filter(|e| e.unstaged()).cloned().collect(), self.status.iter().filter(|e| e.staged()).cloned().collect());
                    self.file_list(ui, "Unstaged", Src::Unstaged, &u, &mut pick, &mut mv);
                    ui.add_space(8.0);
                    self.file_list(ui, "Staged", Src::Staged, &s, &mut pick, &mut mv);
                    ui.add_space(8.0);
                    ui.add(egui::TextEdit::multiline(&mut self.msg).hint_text("Commit message").desired_rows(3).desired_width(f32::INFINITY));
                    let ok = !s.is_empty() && !self.msg.trim().is_empty();
                    if ui.add_enabled(ok, egui::Button::new(format!("Commit {} file{}", s.len(), if s.len() == 1 { "" } else { "s" }))).clicked() { do_commit = true; }
                }
            });
        });

        if self.file.is_some() {
            egui::Panel::bottom("diff").resizable(true).default_size(280.0).show(ui, |ui| {
                let name = self.file.as_ref().map(|f| f.0.clone()).unwrap_or_default();
                ui.horizontal(|ui| { ui.strong(name); if ui.small_button("close").clicked() { self.file = None; } });
                ui.separator();
                let lines: Vec<&str> = self.diff.lines().take(20000).collect();
                let h = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, h, lines.len(), |ui, range| {
                    for l in &lines[range] {
                        let c = if l.starts_with("@@") { Color32::from_rgb(110, 190, 220) } else if l.starts_with('+') && !l.starts_with("+++") { Color32::from_rgb(130, 210, 130) }
                            else if l.starts_with('-') && !l.starts_with("---") { Color32::from_rgb(235, 120, 120) } else { ui.visuals().text_color() };
                        ui.label(RichText::new(*l).monospace().color(c));
                    }
                });
            });
        }

        egui::CentralPanel::default().show(ui, |ui| {
            if !self.status.is_empty() {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
                let on = self.sel.is_none();
                if on { ui.painter().rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(80, 130, 255, 50)); } else if resp.hovered() { ui.painter().rect_filled(rect, 0.0, Color32::from_white_alpha(10)); }
                ui.painter().text(Pos2::new(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, format!("Working changes ({} files)", self.status.len()), FontId::proportional(13.0), Color32::from_rgb(255, 200, 100));
                if resp.clicked() { action = Some(Act::Select(None)); }
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW, self.commits.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for r in range {
                    let resp = self.graph_row(ui, r);
                    if resp.clicked() { action = Some(Act::Select(Some(r))); }
                    let c = &self.commits[r]; let h = c.hash.clone(); let merge = c.parents.len() > 1;
                    let br = self.branch.clone();
                    resp.context_menu(|ui| {
                        let mut chosen: Option<Act> = None;
                        let mut go = |a: Act| { chosen = Some(a); };
                        if ui.button("Checkout commit (detached)").clicked() { go(Act::Git(vec!["switch".into(), "--detach".into(), h.clone()])); }
                        else if ui.button("New branch here\u{2026}").clicked() { go(Act::Name(false, h.clone())); }
                        else if ui.button("New tag here\u{2026}").clicked() { go(Act::Name(true, h.clone())); }
                        else if ui.button(format!("Cherry-pick onto {br}")).clicked() { go(Act::Git([vec!["cherry-pick".into()], if merge { vec!["-m".into(), "1".into()] } else { vec![] }, vec![h.clone()]].concat())); }
                        else if ui.button("Revert (undo in a new commit)").clicked() { go(Act::Git([vec!["revert".into(), "--no-edit".into()], if merge { vec!["-m".into(), "1".into()] } else { vec![] }, vec![h.clone()]].concat())); }
                        else if ui.button(format!("Merge into {br}")).clicked() { go(Act::Git(vec!["merge".into(), "--no-edit".into(), h.clone()])); }
                        else if ui.button(format!("Rebase {br} onto here")).clicked() { go(Act::Git(vec!["rebase".into(), "--autostash".into(), h.clone()])); }
                        else if ui.button(format!("Reset {br} to here (soft)\u{2026}")).clicked() { go(Act::Reset(h.clone(), "soft")); }
                        else if ui.button(format!("Reset {br} to here (mixed)\u{2026}")).clicked() { go(Act::Reset(h.clone(), "mixed")); }
                        else if ui.button(RichText::new(format!("Reset {br} to here (hard)\u{2026}")).color(Color32::from_rgb(235, 120, 120))).clicked() { go(Act::Reset(h.clone(), "hard")); }
                        else if ui.button("Copy hash").clicked() { ui.ctx().copy_text(h.clone()); go(Act::Copy(h.clone())); }
                        if let Some(a) = chosen { action = Some(a); ui.close(); }
                    });
                }
            });
        });

        // dialogs
        let mut close = false; let mut then: Option<Vec<String>> = None;
        if let Some(d) = &mut self.dialog {
            let title = match d { Dialog::Error(_) => "Git error".to_string(), Dialog::Reset(_, m) => format!("Reset ({m})?"), Dialog::Name { tag, .. } => if *tag { "New tag".into() } else { "New branch".into() } };
            egui::Window::new(title).collapsible(false).resizable(true).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ui.ctx(), |ui| match d {
                Dialog::Error(e) => {
                    let hint = if e.contains("would be overwritten") || e.contains("commit your changes or stash") { "You have uncommitted changes in the way. Commit or stash them, then try again." } else { "" };
                    if !hint.is_empty() { ui.label(hint); }
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| ui.label(RichText::new(e.as_str()).monospace()));
                    if ui.button("Close").clicked() { close = true; }
                }
                Dialog::Reset(h, m) => {
                    ui.label(format!("Move {} to {}.", self.branch, &h[..7]));
                    ui.label(match *m { "soft" => "Your changes stay staged.", "mixed" => "Your changes stay in the working tree, unstaged.", _ => "Uncommitted changes are thrown away and cannot be recovered." });
                    ui.label(RichText::new("The commits it leaves behind stay in the reflog for a while.").weak());
                    ui.horizontal(|ui| {
                        if ui.button("Reset").clicked() { then = Some(vec!["reset".into(), format!("--{m}"), h.clone()]); close = true; }
                        if ui.button("Cancel").clicked() { close = true; }
                    });
                }
                Dialog::Name { tag, hash, input } => {
                    ui.label(format!("At commit {}:", &hash[..7]));
                    let r = ui.text_edit_singleline(input); r.request_focus();
                    let go = input.trim().len() > 0 && (ui.button("Create").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))));
                    if go { then = Some(if *tag { vec!["tag".into(), input.trim().into(), hash.clone()] } else { vec!["switch".into(), "--no-track".into(), "-c".into(), input.trim().into(), hash.clone()] }); close = true; }
                    if ui.button("Cancel").clicked() { close = true; }
                }
            });
        }
        if close { self.dialog = None; }
        if let Some(v) = then { let r: Vec<&str> = v.iter().map(|s| s.as_str()).collect(); self.act(&r); }

        // apply what the UI asked for
        if let Some(a) = action { self.apply(a); }
        if do_back { self.apply(Act::Select(None)); }
        if let Some((s, src)) = pick { self.pick(&s, src); }
        if let Some((paths, stage)) = mv {
            let mut a: Vec<&str> = if stage { vec!["add", "--"] } else { vec!["restore", "--staged", "--"] };
            a.extend(paths.iter().map(|s| s.as_str())); self.act(&a);
        }
        if do_commit { let m = self.msg.clone(); self.act(&["commit", "-m", &m]); if self.dialog.is_none() { self.msg.clear(); } }
        if let Some(cont) = op_cmd {
            let op = self.op.unwrap_or("merge");
            if cont { if op == "merge" { self.act(&["commit", "--no-edit"]) } else { self.act(&[op, "--continue"]) } } else { self.act(&[op, "--abort"]) }
        }
    }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1200.0, 780.0]).with_title("GitMastardy"), ..Default::default() };
    eframe::run_native("GitMastardy", opts, Box::new(|_| Ok(Box::new(App::new()))))
}
