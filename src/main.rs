#![windows_subsystem = "windows"]
mod git;
mod ui;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, TextStyle, Vec2};
use git::*;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const DANGER: Color32 = Color32::from_rgb(235, 120, 120);
const LANE_W: f32 = 16.0;
const COLORS: [Color32; 8] = [Color32::from_rgb(0x3d, 0xdc, 0x97), Color32::from_rgb(0x6c, 0x8c, 0xff), Color32::from_rgb(0xe6, 0xb4, 0x50), Color32::from_rgb(0xff, 0x6b, 0x81),
    Color32::from_rgb(0xb7, 0x8c, 0xff), Color32::from_rgb(0x4d, 0xd0, 0xe1), Color32::from_rgb(0xff, 0x9f, 0x43), Color32::from_rgb(0xa3, 0xbe, 0x8c)];

// ---------- settings (persisted) ----------
#[derive(Clone, PartialEq)]
struct Settings { bg: Color32, panel: Color32, accent: Color32, text: Color32, add: Color32, del: Color32, row: f32, font: f32 }
impl Default for Settings {
    fn default() -> Self { Settings { bg: Color32::from_rgb(0x1b, 0x1d, 0x23), panel: Color32::from_rgb(0x22, 0x25, 0x2d), accent: Color32::from_rgb(0x6c, 0x8c, 0xff),
        text: Color32::from_rgb(0xd7, 0xda, 0xe0), add: Color32::from_rgb(0x3d, 0xdc, 0x97), del: Color32::from_rgb(0xff, 0x6b, 0x81), row: 24.0, font: 13.0 } }
}
fn cfg_dir() -> PathBuf { PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("GitMastardy") }
fn hex(c: Color32) -> String { format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()) }
fn unhex(s: &str) -> Option<Color32> { let s = s.strip_prefix('#')?; let n = u32::from_str_radix(s, 16).ok()?; Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)) }
impl Settings {
    fn load() -> Self {
        let mut s = Settings::default();
        for l in std::fs::read_to_string(cfg_dir().join("settings.txt")).unwrap_or_default().lines() {
            let Some((k, v)) = l.split_once('=') else { continue };
            match k { "bg" => s.bg = unhex(v).unwrap_or(s.bg), "panel" => s.panel = unhex(v).unwrap_or(s.panel), "accent" => s.accent = unhex(v).unwrap_or(s.accent),
                "text" => s.text = unhex(v).unwrap_or(s.text), "add" => s.add = unhex(v).unwrap_or(s.add), "del" => s.del = unhex(v).unwrap_or(s.del),
                "row" => s.row = v.parse().unwrap_or(s.row), "font" => s.font = v.parse().unwrap_or(s.font), _ => {} }
        }
        s
    }
    fn save(&self) {
        let _ = std::fs::create_dir_all(cfg_dir());
        let _ = std::fs::write(cfg_dir().join("settings.txt"), format!("bg={}\npanel={}\naccent={}\ntext={}\nadd={}\ndel={}\nrow={}\nfont={}\n",
            hex(self.bg), hex(self.panel), hex(self.accent), hex(self.text), hex(self.add), hex(self.del), self.row, self.font));
    }
}
fn apply_style(ctx: &egui::Context, s: &Settings) {
    let mut st = egui::Style::default();
    let mut v = egui::Visuals::dark();
    v.panel_fill = s.panel; v.window_fill = s.panel; v.extreme_bg_color = s.bg; v.override_text_color = Some(s.text);
    v.selection.bg_fill = s.accent.gamma_multiply(0.55); v.hyperlink_color = s.accent;
    st.visuals = v;
    for (_, f) in st.text_styles.iter_mut() { f.size *= s.font / 13.0; }
    ctx.set_global_style(st);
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
                None => { let k = if n == 0 { col } else { lanes.iter().position(|l| l.is_none()).unwrap_or(lanes.len()) }; if k == lanes.len() { lanes.push(None); } lanes[k] = Some(p.clone()); k }
            };
            outs.push(k);
        }
        while matches!(lanes.last(), Some(None)) { lanes.pop(); }
        Lane { col, before, outs, merged }
    }).collect()
}

// ---------- file tree ----------
#[derive(Default)]
struct Node { dirs: BTreeMap<String, Node>, files: Vec<usize>, n: usize } // files: indexes into the list
fn build_tree(list: &[Entry]) -> Node {
    let mut root = Node::default();
    for (i, e) in list.iter().enumerate() {
        let mut parts: Vec<&str> = e.file.trim_end_matches('/').split('/').collect(); parts.pop(); // last part is the file (or an untracked folder "x/")
        let mut node = &mut root; node.n += 1;
        for p in parts { node = node.dirs.entry(p.to_string()).or_default(); node.n += 1; }
        node.files.push(i);
    }
    root
}
fn dir_of(f: &str) -> String { match f.rfind('/') { Some(i) => f[..=i].to_string(), None => "./".into() } }
fn in_dir(f: &str, d: &str) -> bool { d == "./" || f.starts_with(d) }
fn ancestors(d: &str) -> Vec<String> { // "a/b/" -> ["a/b/", "a/"]
    let (mut out, mut p) = (vec![], d.to_string());
    while !p.is_empty() && p != "./" { out.push(p.clone()); let t = p.trim_end_matches('/'); p = t.rfind('/').map(|i| t[..=i].to_string()).unwrap_or_default(); }
    out
}
fn gpat(p: &str) -> String { format!("/{}", p.chars().flat_map(|c| if "\\*?[".contains(c) { vec!['\\', c] } else { vec![c] }).collect::<String>()) }

// ---------- diff parsing ----------
struct Hunk { h: String, lines: Vec<String> }
enum VRow { Hunk(usize), Line { a: String, b: String, k: char, t: String } }
fn parse_diff(t: &str) -> (String, Vec<Hunk>) { // header + hunks (git already adds 3 lines of context via -U3)
    let lines: Vec<&str> = t.split('\n').collect();
    let Some(first) = lines.iter().position(|l| l.starts_with("@@")) else { return (String::new(), vec![]) };
    let mut hunks: Vec<Hunk> = vec![];
    for l in &lines[first..] { if l.starts_with("@@") { hunks.push(Hunk { h: l.to_string(), lines: vec![] }); } else if let Some(h) = hunks.last_mut() { h.lines.push(l.to_string()); } }
    for h in &mut hunks { if h.lines.last().map_or(false, |l| l.is_empty()) { h.lines.pop(); } }
    (lines[..first].join("\n") + "\n", hunks)
}
fn start_nums(h: &str) -> (i64, i64) { // "@@ -12,3 +14,4 @@" -> (12, 14)
    let num = |s: &str| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(1);
    let o = h.split(" -").nth(1).map(num).unwrap_or(1); let w = h.split(" +").nth(1).map(num).unwrap_or(1); (o, w)
}
#[derive(Clone, PartialEq)] enum Src { Unstaged, Staged, Commit(String) }
#[derive(Clone, Copy, PartialEq)] enum Tab { Diff, File }
struct Cur { file: String, src: Src, untracked: bool, tab: Tab, diff: String, text: String, head: String, hunks: Vec<Hunk>, rows: Vec<VRow>, maxlen: usize }

// ---------- popups ----------
enum B { P(String), Li(String), Pre(String), Weak(String) }
#[derive(Clone, Copy, PartialEq)] enum St { Norm, Pri, Danger }
struct Btn { key: &'static str, label: String, st: St }
#[derive(Clone)] enum NameKind { Branch(Option<String>), Tag(String), Rename(String) }
enum PK { Info, Confirm(&'static str, Op), Name(NameKind), Diverged, NoUpstream, Rejected(bool), ReallyForce, Conflict, UnrelatedMerge(String), Unmerged(String), InProgress, Tracked(Vec<String>), Cleanup, CleanupSure(String) }
struct Popup { title: String, err: bool, body: Vec<B>, input: Option<String>, btns: Vec<Btn>, kind: PK }
fn btn(key: &'static str, label: impl Into<String>, st: St) -> Btn { Btn { key, label: label.into(), st } }
fn confirm(title: &str, body: Vec<B>, label: &str, name: &'static str, op: Op) -> Popup {
    Popup { title: title.into(), err: false, body, input: None, btns: vec![btn("go", label, St::Danger), btn("", "Cancel", St::Norm)], kind: PK::Confirm(name, op) }
}
fn info(title: &str, body: Vec<B>, err: bool) -> Popup { Popup { title: title.into(), err, body, input: None, btns: vec![btn("", "OK", St::Pri)], kind: PK::Info } }

enum Act {
    Select(Option<String>), OpenFile(String, Src, bool), Run(&'static str, Op), Popup(Popup), Name(NameKind), Copy(String),
    Dir(String), Remote(String), Reveal(String), Cleanup, CloseFile, Tab(Tab), Hunk(usize), Reload, OpenRepo,
}
enum Msg { Snap(Snap), Done(&'static str, R, Snap), Cleanup(CleanupInfo) }
struct Toast { msg: String, err: bool, at: Instant }

struct App {
    repo: String, repo_edit: String, snap: Snap, lanes: Vec<Lane>, gw: f32, sel: Option<String>, files: Vec<Entry>, cur: Option<Cur>,
    msg: String, popup: Option<Popup>, toasts: Vec<Toast>, busy: Option<&'static str>, tx: Sender<Msg>, rx: Receiver<Msg>,
    settings: Settings, show_settings: bool, collapsed: HashSet<String>, shut: HashSet<String>, scroll_to: Option<usize>, ctx: egui::Context, last_ignore: Vec<String>,
}

fn menu_item(ui: &mut egui::Ui, label: impl Into<String>, on: bool, danger: bool) -> bool {
    let mut t = RichText::new(label.into()); if danger { t = t.color(DANGER); }
    if ui.add_enabled(on, egui::Button::new(t).frame(false)).clicked() { ui.close(); true } else { false }
}
fn plain_hint(m: &str) -> &'static str {
    if m.contains("would be overwritten") || m.contains("commit your changes or stash") { "You have uncommitted changes that would be overwritten. Commit or Stash them, then try again." }
    else if m.contains("Authentication failed") || m.contains("could not read Username") || m.contains("Permission denied (publickey)") { "Git could not authenticate with the remote. Check your credentials (run the same command once in a terminal to log in)." }
    else if m.contains("Could not resolve host") || m.contains("unable to access") { "The remote could not be reached. Check your network connection and the remote URL." } else { "" }
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let repo = std::env::args().nth(1).or_else(|| std::fs::read_to_string(cfg_dir().join("repo.txt")).ok().map(|s| s.trim().to_string()))
            .unwrap_or_else(|| std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default());
        let settings = Settings::load(); apply_style(ctx, &settings);
        let (tx, rx) = channel();
        let a = App { repo_edit: repo.clone(), repo, snap: Snap::default(), lanes: vec![], gw: 40.0, sel: None, files: vec![], cur: None, msg: String::new(), popup: None, toasts: vec![],
            busy: None, tx, rx, settings, show_settings: false, collapsed: HashSet::new(), shut: HashSet::new(), scroll_to: None, ctx: ctx.clone(), last_ignore: vec![] };
        a.spawn_load(); a
    }
    // ----- background work: git never runs on the UI thread -----
    fn spawn_load(&self) {
        let (tx, repo, ctx) = (self.tx.clone(), self.repo.clone(), self.ctx.clone());
        std::thread::spawn(move || { let _ = tx.send(Msg::Snap(Snap::load(&repo))); ctx.request_repaint(); });
    }
    fn run(&mut self, name: &'static str, op: Op) {
        if self.busy.is_some() { return; }
        self.busy = Some(name);
        let (tx, repo, ctx) = (self.tx.clone(), self.repo.clone(), self.ctx.clone());
        std::thread::spawn(move || { let res = op.exec(&repo); let snap = Snap::load(&repo); let _ = tx.send(Msg::Done(name, res, snap)); ctx.request_repaint(); });
    }
    fn spawn_cleanup(&self) {
        let (tx, repo, ctx) = (self.tx.clone(), self.repo.clone(), self.ctx.clone());
        std::thread::spawn(move || { let _ = tx.send(Msg::Cleanup(cleanup_info(&repo))); ctx.request_repaint(); });
    }
    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Snap(s) => self.apply_snap(s),
                Msg::Done(name, res, s) => {
                    self.busy = None; self.apply_snap(s);
                    match res {
                        Ok(o) => {
                            if name == "Commit" { self.msg.clear(); }
                            self.toast(if o.is_empty() { format!("{name}: done") } else { o.chars().take(300).collect() }, false);
                            if name == "Cleanup" { self.spawn_cleanup(); }
                        }
                        Err(e) => self.show_err(e),
                    }
                }
                Msg::Cleanup(c) => self.cleanup_popup(c),
            }
        }
    }
    fn apply_snap(&mut self, s: Snap) {
        self.snap = s; self.lanes = layout(&self.snap.commits);
        let maxl = self.lanes.iter().map(|l| l.before.len().max(l.col + 1).max(l.outs.iter().map(|o| o + 1).max().unwrap_or(0))).max().unwrap_or(1).max(1);
        self.gw = maxl as f32 * LANE_W + 10.0;
        if let Some(h) = self.sel.clone() { if self.commit_info(&h).is_none() { self.sel = None; } }
        self.files = self.sel.as_ref().map(|h| commit_files(&self.repo, h)).unwrap_or_default();
        if let Some(c) = &self.cur { // keep the viewer open if the file is still where it was
            let alive = match &c.src { Src::Unstaged => self.snap.status.iter().any(|e| e.file == c.file && e.unstaged()), Src::Staged => self.snap.status.iter().any(|e| e.file == c.file && e.staged()), Src::Commit(_) => self.sel.is_some() };
            if alive { let (f, s, u, t) = (c.file.clone(), c.src.clone(), c.untracked, c.tab); self.open_file(f, s, u, Some(t)); } else { self.cur = None; }
        }
    }
    fn commit_info(&self, h: &str) -> Option<(String, String)> {
        if let Some(c) = self.snap.commits.iter().find(|c| c.hash == h) { return Some((c.subject.clone(), format!("{} · {} · {}", &c.hash[..10], c.author, c.date.get(..16).unwrap_or(&c.date).replace('T', " ")))); }
        self.snap.stashes.iter().find(|s| s.hash == h).map(|s| (s.msg.clone(), format!("{} · {}", s.rf, s.date.get(..16).unwrap_or(&s.date).replace('T', " "))))
    }
    fn select(&mut self, h: Option<String>) { self.files = h.as_ref().map(|h| commit_files(&self.repo, h)).unwrap_or_default(); self.sel = h; self.cur = None; }
    fn open_file(&mut self, file: String, src: Src, untracked: bool, tab: Option<Tab>) {
        let hash = if let Src::Commit(h) = &src { Some(h.as_str()) } else { None };
        let diff = diff_text(&self.repo, &file, hash, src == Src::Staged, untracked); let text = file_text(&self.repo, &file, hash);
        let (head, hunks) = parse_diff(&diff); let mut rows = vec![]; let mut maxlen = 0;
        for (n, h) in hunks.iter().enumerate() {
            rows.push(VRow::Hunk(n)); let (mut o, mut w) = start_nums(&h.h);
            for l in &h.lines {
                maxlen = maxlen.max(l.chars().count()); let k = l.chars().next().unwrap_or(' ');
                let (a, b) = match k { '+' => { w += 1; (String::new(), (w - 1).to_string()) } '-' => { o += 1; ((o - 1).to_string(), String::new()) } '\\' => (String::new(), String::new()), _ => { o += 1; w += 1; ((o - 1).to_string(), (w - 1).to_string()) } };
                rows.push(VRow::Line { a, b, k, t: l.clone() });
            }
        }
        maxlen = maxlen.max(text.lines().map(|l| l.chars().count()).max().unwrap_or(0));
        self.cur = Some(Cur { file, src, untracked, tab: tab.unwrap_or(Tab::Diff), diff, text, head, hunks, rows, maxlen });
    }
    fn toast(&mut self, msg: String, err: bool) { self.toasts.push(Toast { msg, err, at: Instant::now() }); }
    fn br(&self) -> String { let b = &self.snap.head.branch; if b.is_empty() || b == "HEAD" || b.starts_with('(') { "HEAD".into() } else { b.clone() } }

    // ----- errors: explain and offer fixes -----
    fn show_err(&mut self, e: GErr) {
        let p = match e.code {
            "diverged" | "unrelated" => {
                let un = e.code == "unrelated";
                Popup { title: if un { "Unrelated histories" } else { "Branches have diverged" }.into(), err: true, input: None, kind: PK::Diverged,
                    body: vec![B::P(e.msg.clone()), B::P("How do you want to bring them together?".into()),
                        B::Li(format!("Merge: keep both histories and join them with a merge commit{}. Nothing is rewritten. Safest.", if un { " (allowing unrelated histories)" } else { "" })),
                        B::Li(format!("Rebase: replay your {} local commit(s) on top of {}, for a straight line history.", e.ahead, e.up)),
                        B::Li(format!("Use remote version: make {} exactly match {}. Your current commits stay on a backup/... branch and uncommitted changes are stashed, so nothing is lost.", e.branch, e.up)),
                        B::Weak("Uncommitted changes are stashed and re-applied automatically for merge and rebase. If the same lines changed on both sides you'll be asked to resolve conflicts.".into())],
                    btns: vec![btn("merge", "Merge", St::Pri), btn("rebase", "Rebase", St::Norm), btn("reset", "Use remote version", St::Danger), btn("", "Cancel", St::Norm)] }
            }
            "noupstream" => match &e.cand {
                None => info("No upstream branch", vec![B::P(e.msg.clone())], true),
                Some(c) => Popup { title: "No upstream branch".into(), err: true, input: None, kind: PK::NoUpstream, body: vec![B::P(e.msg.clone()), B::P(format!("Track {c} and pull from it?"))],
                    btns: vec![btn("track", format!("Track {c} & pull"), St::Pri), btn("", "Cancel", St::Norm)] },
            },
            "rejected" if e.force => Popup { kind: PK::Rejected(true), ..info("Force push refused", vec![B::P(e.msg.clone()), B::Pre(e.detail.clone())], true) },
            "rejected" => Popup { title: "Push rejected".into(), err: true, input: None, kind: PK::Rejected(false),
                body: vec![B::P(e.msg.clone()), B::Li("Pull first: bring the remote commits in (you'll choose merge or rebase if needed), then push again.".into()),
                    B::Li("Force push: overwrite the remote branch with yours. The remote commits you don't have are removed from the remote. Only do this if you're sure, e.g. on your own branch after a rebase.".into()), B::Pre(e.detail.clone())],
                btns: vec![btn("pull", "Pull first", St::Pri), btn("force", "Force push", St::Danger), btn("", "Cancel", St::Norm)] },
            "conflict" => Popup { title: "Conflicts to resolve".into(), err: true, input: None, kind: PK::Conflict,
                body: vec![B::P(e.msg.clone()), B::Pre(e.files.join("\n")),
                    B::P("To finish: open each file, keep the parts you want and delete the <<<<<<< ======= >>>>>>> markers, then stage it. When all are staged, press Continue in the top bar.".into()),
                    B::P("Or abort to go back to how things were before.".into()), B::Pre(e.detail.clone())],
                btns: vec![btn("abort", format!("Abort {}", e.op), St::Danger), btn("", "I'll resolve them", St::Pri)] },
            "unrelatedmerge" => Popup { title: "Unrelated histories".into(), err: false, input: None, kind: PK::UnrelatedMerge(e.name.clone()),
                body: vec![B::P(e.msg.clone()), B::P("Merge anyway? Both histories are kept and joined with a merge commit. Files that exist on both sides will probably conflict.".into())],
                btns: vec![btn("go", "Merge anyway", St::Danger), btn("", "Cancel", St::Norm)] },
            "unmerged" => Popup { title: "Branch not merged".into(), err: false, input: None, kind: PK::Unmerged(e.name.clone()),
                body: vec![B::P(e.msg.clone()), B::P("Delete it anyway?".into())], btns: vec![btn("go", "Force delete", St::Danger), btn("", "Cancel", St::Norm)] },
            "inprogress" => Popup { title: format!("{} in progress", cap(&e.op)), err: true, input: None, kind: PK::InProgress, body: vec![B::P(e.msg.clone())],
                btns: vec![btn("continue", "Continue", St::Pri), btn("abort", "Abort", St::Danger), btn("", "Close", St::Norm)] },
            "trackedignored" => Popup { title: "Already tracked".into(), err: false, input: None, kind: PK::Tracked(self.last_ignore.clone()),
                body: vec![B::P(format!("Added to .gitignore, but {} file(s) matching it are already committed, and git keeps tracking those:", e.files.len())),
                    B::Pre(e.files.iter().take(50).cloned().collect::<Vec<_>>().join("\n") + &if e.files.len() > 50 { format!("\n... and {} more", e.files.len() - 50) } else { String::new() }),
                    B::P("Stop tracking removes them from git (the files stay on your disk). Commit afterwards to remove them from the repository.".into())],
                btns: vec![btn("go", "Stop tracking", St::Pri), btn("", "Leave them tracked", St::Norm)] },
            _ => { let h = plain_hint(&e.msg); let mut body = vec![]; if !h.is_empty() { body.push(B::P(h.into())); } body.push(B::Pre(e.msg.clone())); info("Git error", body, true) }
        };
        self.popup = Some(p);
    }
    fn cleanup_popup(&mut self, c: CleanupInfo) {
        let list = |v: Vec<String>| if v.is_empty() { B::Weak("none".into()) } else { B::Pre(v.join("\n")) };
        let mut btns = vec![];
        if !c.stashes.is_empty() { btns.push(btn("stashes", format!("Drop {} stash{}", c.stashes.len(), if c.stashes.len() == 1 { "" } else { "es" }), St::Danger)); }
        if !c.backups.is_empty() { btns.push(btn("backups", format!("Delete {} backup{}", c.backups.len(), if c.backups.len() == 1 { "" } else { "s" }), St::Danger)); }
        btns.push(btn("gc", "Purge unreachable & compact", St::Danger)); btns.push(btn("", "Close", St::Pri));
        let body = vec![B::P(format!("Stashes ({})", c.stashes.len())), list(c.stashes.iter().map(|s| format!("{}  {}", s.rf, s.msg)).collect()),
            B::P(format!("Backup branches ({})", c.backups.len())), B::Weak("Made by \"Use remote version\" so old commits could be recovered.".into()), list(c.backups.clone()),
            B::P(format!("Unreachable commits ({})", c.unreachable)),
            B::Weak(format!("Commits no branch, tag or stash points to any more (e.g. after a reset or a dropped stash). Git keeps them around for a while in case you want them back. Repository size: {} KiB.", c.size_kib)),
            B::Weak("For the cleanest result: drop stashes and backups first, then purge.".into())];
        self.popup = Some(Popup { title: "Clean up repository".into(), err: false, body, input: None, btns, kind: PK::Cleanup });
    }
    fn popup_click(&mut self, key: &'static str, input: String) {
        let Some(p) = self.popup.take() else { return };
        if key.is_empty() { return; }
        let repo_op = |s: &mut Self, n: &'static str, op: Op| s.run(n, op);
        match (p.kind, key) {
            (PK::Confirm(n, op), "go") => repo_op(self, n, op),
            (PK::Name(k), "ok") if !input.trim().is_empty() => { let name = input.trim().to_string(); match k {
                NameKind::Branch(from) => repo_op(self, "Branch", Op::Branch { name, from }), NameKind::Tag(hash) => repo_op(self, "Tag", Op::Tag { name, hash }),
                NameKind::Rename(old) => if name != old { repo_op(self, "Rename", Op::RenameBranch { from: old, to: name }) } } }
            (PK::Diverged, m @ ("merge" | "rebase" | "reset")) => repo_op(self, "Pull", Op::Pull(m.into())),
            (PK::NoUpstream, "track") => repo_op(self, "Pull", Op::Pull("track".into())),
            (PK::Rejected(false), "pull") => repo_op(self, "Pull", Op::Pull(String::new())),
            (PK::Rejected(false), "force") => self.popup = Some(Popup { title: "Really force push?".into(), err: false, input: None, kind: PK::ReallyForce,
                body: vec![B::P("Commits on the remote that you don't have locally will be gone from the remote branch. Anyone else using that branch will be affected.".into())],
                btns: vec![btn("go", "Force push", St::Danger), btn("", "Cancel", St::Norm)] }),
            (PK::ReallyForce, "go") => repo_op(self, "Push", Op::Push { branch: None, force: true }),
            (PK::Conflict, "abort") | (PK::InProgress, "abort") => repo_op(self, "Abort", Op::Abort),
            (PK::InProgress, "continue") => repo_op(self, "Continue", Op::Continue),
            (PK::UnrelatedMerge(rf), "go") => repo_op(self, "Merge", Op::Merge { rf, unrelated: true }),
            (PK::Unmerged(name), "go") => repo_op(self, "Delete branch", Op::DeleteBranch { name, force: true }),
            (PK::Tracked(pats), "go") => repo_op(self, "Ignore", Op::Ignore { patterns: pats, untrack: true }),
            (PK::Cleanup, k @ ("stashes" | "backups" | "gc")) => {
                let warn = match k { "stashes" => "Drop all stashes? Their changes are gone for good once purged.", "backups" => "Delete all backup branches? Their commits become unreachable and can be purged.",
                    _ => "Permanently delete every unreachable commit and clear the reflog (git's undo history), then compact the repository. After this, commits you reset away or dropped can't be recovered." };
                self.popup = Some(Popup { title: "Are you sure?".into(), err: false, input: None, kind: PK::CleanupSure(k.into()), body: vec![B::P(warn.into())], btns: vec![btn("go", "Yes, clean up", St::Danger), btn("", "Cancel", St::Norm)] });
            }
            (PK::CleanupSure(k), "go") => repo_op(self, "Cleanup", Op::Cleanup(k)),
            _ => {}
        }
    }

    fn apply(&mut self, a: Act) {
        match a {
            Act::Select(h) => self.select(h),
            Act::OpenFile(f, s, u) => { let t = self.cur.as_ref().map(|c| c.tab); self.open_file(f, s, u, t) }
            Act::Run(n, op) => { if let Op::Ignore { patterns, .. } = &op { self.last_ignore = patterns.clone(); } self.run(n, op) }
            Act::Popup(p) => self.popup = Some(p),
            Act::Name(k) => {
                let (title, text, val) = match &k {
                    NameKind::Branch(f) => ("New branch", format!("Create a branch from {} and switch to it.", f.as_ref().map(|f| f.chars().take(12).collect::<String>()).unwrap_or("HEAD".into())), String::new()),
                    NameKind::Tag(h) => ("New tag", format!("Tag {} as:", &h[..h.len().min(7)]), String::new()),
                    NameKind::Rename(o) => ("Rename branch", format!("New name for {o}:"), o.clone()),
                };
                self.popup = Some(Popup { title: title.into(), err: false, body: vec![B::P(text)], input: Some(val), btns: vec![btn("ok", "OK", St::Pri), btn("", "Cancel", St::Norm)], kind: PK::Name(k) });
            }
            Act::Copy(t) => { self.ctx.copy_text(t.clone()); self.toast(format!("Copied: {t}"), false); }
            Act::Dir(k) => { if !self.collapsed.remove(&k) { self.collapsed.insert(k); } }
            Act::Remote(n) => { if !self.shut.remove(&n) { self.shut.insert(n); } }
            Act::Reveal(name) => {
                let hit = self.snap.commits.iter().position(|c| c.refs.iter().any(|r| r.replace("HEAD -> ", "").replace("tag: ", "") == name));
                match hit { Some(i) => { let h = self.snap.commits[i].hash.clone(); self.select(Some(h)); self.scroll_to = Some(i); }
                    None => self.popup = Some(info("Not loaded", vec![B::P("That branch tip is not among the latest 1000 commits shown.".into())], false)) }
            }
            Act::Cleanup => self.spawn_cleanup(),
            Act::CloseFile => self.cur = None,
            Act::Tab(t) => { if let Some(c) = &mut self.cur { c.tab = t; } }
            Act::Hunk(n) => if let Some(c) = &self.cur {
                let h = &c.hunks[n]; let patch = format!("{}{}\n{}\n", c.head, h.h, h.lines.join("\n"));
                self.run("Hunk", Op::ApplyHunk { patch, reverse: c.src == Src::Staged });
            },
            Act::Reload => self.spawn_load(),
            Act::OpenRepo => {
                self.repo = self.repo_edit.trim().to_string(); self.sel = None; self.cur = None;
                let _ = std::fs::create_dir_all(cfg_dir()); let _ = std::fs::write(cfg_dir().join("repo.txt"), &self.repo); self.spawn_load();
            }
        }
    }
}
fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1300.0, 820.0]).with_title("GitMastardy"), ..Default::default() };
    eframe::run_native("GitMastardy", opts, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}
