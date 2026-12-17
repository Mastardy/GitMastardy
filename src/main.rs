#![windows_subsystem = "windows"]
mod git;
mod ui;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, TextStyle, Vec2};
use git::*;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DANGER: Color32 = Color32::from_rgb(235, 120, 120);
const LANE_W: f32 = 22.0;
const NET_TIMEOUT: Duration = Duration::from_secs(300);
const COLORS: [Color32; 8] = [Color32::from_rgb(0x1f, 0xc8, 0xe8), Color32::from_rgb(0x4a, 0x7d, 0xff), Color32::from_rgb(0xe8, 0x3e, 0xa6), Color32::from_rgb(0xe8, 0x4a, 0x4a),
    Color32::from_rgb(0xff, 0x8a, 0x30), Color32::from_rgb(0xf2, 0xc8, 0x30), Color32::from_rgb(0x4c, 0xd0, 0x5a), Color32::from_rgb(0x9b, 0x6c, 0xf0)];

// ---------- settings (persisted) ----------
#[derive(Clone, PartialEq)]
struct Settings { bg: Color32, panel: Color32, accent: Color32, text: Color32, add: Color32, del: Color32, row: f32, font: f32, zoom: f32 }
impl Default for Settings {
    fn default() -> Self { Settings { bg: Color32::from_rgb(0x1e, 0x21, 0x28), panel: Color32::from_rgb(0x28, 0x2c, 0x34), accent: Color32::from_rgb(0x4e, 0xa8, 0xff),
        text: Color32::from_rgb(0xe3, 0xe6, 0xec), add: Color32::from_rgb(0x5c, 0xc9, 0x6a), del: Color32::from_rgb(0xe6, 0x6a, 0x6a), row: 32.0, font: 14.0, zoom: 1.0 } }
}
fn cfg_dir() -> PathBuf { PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("GitMastardy") }
fn hex(c: Color32) -> String { format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()) }
fn unhex(s: &str) -> Option<Color32> { let s = s.strip_prefix('#')?; let n = u32::from_str_radix(s, 16).ok()?; Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)) }
impl Settings {
    fn load() -> Self {
        let mut s = Settings::default();
        let txt = std::fs::read_to_string(cfg_dir().join("settings.txt")).unwrap_or_default();
        if !txt.lines().any(|l| l == "v=2") { return s; } // settings from the old look would override the new default theme
        for l in txt.lines() {
            let Some((k, v)) = l.split_once('=') else { continue };
            match k { "bg" => s.bg = unhex(v).unwrap_or(s.bg), "panel" => s.panel = unhex(v).unwrap_or(s.panel), "accent" => s.accent = unhex(v).unwrap_or(s.accent),
                "text" => s.text = unhex(v).unwrap_or(s.text), "add" => s.add = unhex(v).unwrap_or(s.add), "del" => s.del = unhex(v).unwrap_or(s.del),
                "row" => s.row = v.parse().unwrap_or(s.row), "font" => s.font = v.parse().unwrap_or(s.font), "zoom" => s.zoom = v.parse().unwrap_or(s.zoom), _ => {} }
        }
        s
    }
    fn save(&self) {
        let _ = std::fs::create_dir_all(cfg_dir());
        let _ = std::fs::write(cfg_dir().join("settings.txt"), format!("v=2\nbg={}\npanel={}\naccent={}\ntext={}\nadd={}\ndel={}\nrow={}\nfont={}\nzoom={}\n",
            hex(self.bg), hex(self.panel), hex(self.accent), hex(self.text), hex(self.add), hex(self.del), self.row, self.font, self.zoom));
    }
}
// Windows ships Segoe UI Symbol: borrow its arrows and shapes instead of bundling a font
fn load_fonts(ctx: &egui::Context) {
    let mut fd = egui::FontDefinitions::default();
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    if let Ok(b) = std::fs::read(format!("{win}\\Fonts\\seguisym.ttf")) {
        fd.font_data.insert("symbols".into(), Arc::new(egui::FontData::from_owned(b)));
        for f in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] { fd.families.entry(f).or_default().push("symbols".into()); }
    }
    ctx.set_fonts(fd);
}
fn apply_style(ctx: &egui::Context, s: &Settings) {
    let mut st = egui::Style::default();
    let mut v = egui::Visuals::dark();
    v.panel_fill = s.panel; v.window_fill = s.panel; v.extreme_bg_color = s.bg; v.override_text_color = Some(s.text);
    v.selection.bg_fill = s.accent.gamma_multiply(0.55); v.hyperlink_color = s.accent;
    let r = egui::CornerRadius::same(5);
    v.widgets.noninteractive.corner_radius = r; v.widgets.inactive.corner_radius = r; v.widgets.hovered.corner_radius = r; v.widgets.active.corner_radius = r; v.widgets.open.corner_radius = r;
    v.window_corner_radius = egui::CornerRadius::same(9);
    st.visuals = v;
    for (_, f) in st.text_styles.iter_mut() { f.size *= s.font / 13.0; }
    ctx.set_global_style(st);
    ctx.set_zoom_factor(s.zoom);
}

// ---------- small helpers ----------
fn epoch(iso: &str) -> Option<i64> { // "2026-12-17T10:34:33+02:00" -> unix seconds
    let n = |a: usize, l: usize| -> Option<i64> { iso.get(a..a + l)?.parse().ok() };
    let (y, mo, d, h, mi, s) = (n(0, 4)?, n(5, 2)?, n(8, 2)?, n(11, 2)?, n(14, 2)?, n(17, 2)?);
    let off = if iso.len() >= 25 { (n(20, 2)? * 3600 + n(23, 2)? * 60) * if &iso[19..20] == "-" { -1 } else { 1 } } else { 0 };
    let y2 = if mo <= 2 { y - 1 } else { y }; let era = y2.div_euclid(400); let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1; let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146097 + doe - 719468) * 86400 + h * 3600 + mi * 60 + s - off)
}
fn ago(iso: &str) -> String {
    let Some(t) = epoch(iso) else { return iso.chars().take(10).collect() };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let d = (now - t).max(0); let pl = |n: i64, u: &str| format!("{n} {u}{} ago", if n == 1 { "" } else { "s" });
    if d < 60 { "just now".into() } else if d < 3600 { pl(d / 60, "minute") } else if d < 86400 { pl(d / 3600, "hour") } else if d < 14 * 86400 { pl(d / 86400, "day") } else { iso.chars().take(10).collect() }
}
fn pretty_date(iso: &str) -> String { match (iso.get(..10), iso.get(11..16)) { (Some(d), Some(t)) => format!("{d} @ {t}"), _ => iso.into() } }
fn initials(name: &str) -> String {
    let mut w = name.split_whitespace().filter(|w| w.chars().next().map_or(false, |c| c.is_alphanumeric()));
    match (w.next(), w.next()) {
        (Some(a), Some(b)) => format!("{}{}", a.chars().next().unwrap(), b.chars().next().unwrap()).to_uppercase(),
        (Some(a), None) => a.chars().take(2).collect::<String>().to_uppercase(), _ => "?".into(),
    }
}
fn name_color(name: &str) -> Color32 { COLORS[name.bytes().fold(5381u32, |a, b| a.wrapping_mul(33) ^ b as u32) as usize % COLORS.len()] }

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
enum PK { Info, Confirm(&'static str, Op), Name(NameKind), Diverged, NoUpstream, Rejected(bool), ReallyForce, Conflict, UnrelatedMerge(String), Unmerged(String), InProgress, Tracked(Vec<String>), Cleanup, CleanupSure(String), OpenPath }
struct Popup { title: String, err: bool, body: Vec<B>, input: Option<String>, btns: Vec<Btn>, kind: PK }
fn btn(key: &'static str, label: impl Into<String>, st: St) -> Btn { Btn { key, label: label.into(), st } }
fn confirm(title: &str, body: Vec<B>, label: &str, name: &'static str, op: Op) -> Popup {
    Popup { title: title.into(), err: false, body, input: None, btns: vec![btn("go", label, St::Danger), btn("", "Cancel", St::Norm)], kind: PK::Confirm(name, op) }
}
fn info(title: &str, body: Vec<B>, err: bool) -> Popup { Popup { title: title.into(), err, body, input: None, btns: vec![btn("", "OK", St::Pri)], kind: PK::Info } }

enum Act {
    Select(Option<String>), OpenFile(String, Src, bool), Run(&'static str, Op), Popup(Popup), Name(NameKind), Copy(String),
    Dir(String), Sec(String), Reveal(String), Cleanup, CloseFile, Tab(Tab), Hunk(usize), Reload,
    OpenRepo(String), NewTab, SwitchTab(usize), CloseTab(usize), ToggleHide(String), ShowAll, Undo, Redo,
    SearchOpen, SearchStep(i32), SearchClose, Zoom(f32), PathMode(bool), SortToggle, AllFiles(bool), AskOpen, Terminal,
}
enum Msg { Snap(String, Snap), Done(String, &'static str, R, Snap), Cleanup(String, CleanupInfo) }
struct Toast { msg: String, err: bool, at: Instant }

// ---------- per-repository state (one per tab) ----------
#[derive(Clone, PartialEq)] struct Pos { branch: Option<String>, hash: String }
#[derive(Default)] struct Search { open: bool, text: String, matches: Vec<usize>, idx: usize }
struct RepoState {
    repo: String, snap: Snap, lanes: Vec<Lane>, gw: f32, sel: Option<String>, files: Vec<Entry>, details: Option<Details>, cur: Option<Cur>, msg: String, desc: String, amend: bool,
    scroll_to: Option<usize>, collapsed: HashSet<String>, hidden: HashSet<String>, undo: Vec<Pos>, redo: Vec<Pos>, pending: Option<Pos>, skip_record: bool,
    search: Search, all_files: bool, filter: String,
}
impl RepoState {
    fn new(repo: String) -> Self {
        RepoState { repo, snap: Snap::default(), lanes: vec![], gw: 40.0, sel: None, files: vec![], details: None, cur: None, msg: String::new(), desc: String::new(), amend: false, scroll_to: None,
            collapsed: HashSet::new(), hidden: HashSet::new(), undo: vec![], redo: vec![], pending: None, skip_record: false, search: Search::default(), all_files: false, filter: String::new() }
    }
    fn pos(&self) -> Pos { let h = &self.snap.head; Pos { branch: if h.branch.starts_with('(') { None } else { Some(h.branch.clone()) }, hash: h.oid.clone() } }
}

struct App {
    t: RepoState, parked: Vec<Option<RepoState>>, act: usize, recent: Vec<String>,
    popup: Option<Popup>, toasts: Vec<Toast>, busy: Option<&'static str>, tx: Sender<Msg>, rx: Receiver<Msg>,
    settings: Settings, show_settings: bool, open_secs: HashSet<String>, ctx: egui::Context, last_ignore: Vec<String>,
    job: Option<Arc<Job>>, busy_net: bool, cancelling: bool, path_mode: bool, sort_desc: bool,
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
fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }
fn repo_name(p: &str) -> String { if p.is_empty() { "New tab".into() } else { p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(p).to_string() } }

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let settings = Settings::load(); load_fonts(ctx); apply_style(ctx, &settings);
        let saved = std::fs::read_to_string(cfg_dir().join("tabs.txt")).unwrap_or_default();
        let mut lines = saved.lines(); let mut act: usize = lines.next().and_then(|l| l.parse().ok()).unwrap_or(0);
        let mut repos: Vec<String> = lines.map(String::from).collect();
        if repos.is_empty() { let old = std::fs::read_to_string(cfg_dir().join("repo.txt")).unwrap_or_default().trim().to_string(); if !old.is_empty() { repos.push(old); } } // migrate from the single-repo file
        if repos.is_empty() || (std::env::args().nth(1).is_some() && repos.iter().all(|r| r.is_empty())) { repos.clear(); }
        if let Some(arg) = std::env::args().nth(1) { match repos.iter().position(|r| *r == arg) { Some(i) => act = i, None => { repos.push(arg); act = repos.len() - 1; } } }
        if repos.is_empty() { repos.push(String::new()); }
        act = act.min(repos.len() - 1);
        let recent: Vec<String> = std::fs::read_to_string(cfg_dir().join("recent.txt")).unwrap_or_default().lines().map(String::from).collect();
        let mut states: Vec<Option<RepoState>> = repos.into_iter().map(|r| Some(RepoState::new(r))).collect();
        let t = states[act].take().unwrap();
        let (tx, rx) = channel();
        let a = App { t, parked: states, act, recent, popup: None, toasts: vec![], busy: None, tx, rx, settings, show_settings: false,
            open_secs: ["LOCAL", "REMOTE", "STASHES", "SUBMODULES"].iter().map(|s| s.to_string()).collect(), ctx: ctx.clone(), last_ignore: vec![], job: None, busy_net: false, cancelling: false, path_mode: true, sort_desc: false };
        a.spawn_load(); a
    }
    // ----- tabs -----
    fn tab_repo(&self, i: usize) -> &str { if i == self.act { &self.t.repo } else { self.parked[i].as_ref().map_or("", |s| s.repo.as_str()) } }
    fn save_tabs(&self) {
        let mut s = format!("{}\n", self.act);
        for i in 0..self.parked.len() { s += self.tab_repo(i); s += "\n"; }
        let _ = std::fs::create_dir_all(cfg_dir()); let _ = std::fs::write(cfg_dir().join("tabs.txt"), s);
    }
    fn switch_to(&mut self, i: usize) {
        if i == self.act || i >= self.parked.len() { return; }
        let new = self.parked[i].take().unwrap(); let old = std::mem::replace(&mut self.t, new); self.parked[self.act] = Some(old); self.act = i;
    }
    fn new_tab(&mut self) { self.parked.push(Some(RepoState::new(String::new()))); let i = self.parked.len() - 1; self.switch_to(i); self.save_tabs(); }
    fn close_tab(&mut self, i: usize) {
        if self.parked.len() == 1 { self.t = RepoState::new(String::new()); self.save_tabs(); return; }
        if i == self.act { let j = if i > 0 { i - 1 } else { 1 }; self.switch_to(j); }
        self.parked.remove(i); if i < self.act { self.act -= 1; }
        self.save_tabs(); self.spawn_load();
    }
    fn open_repo(&mut self, path: String) {
        let path = path.trim().trim_matches('"').to_string(); if path.is_empty() { return; }
        if !std::path::Path::new(&path).exists() { self.popup = Some(info("Cannot open", vec![B::P(format!("{path} does not exist."))], true)); return; }
        self.t = RepoState::new(path.clone());
        self.recent.retain(|r| *r != path); self.recent.insert(0, path); self.recent.truncate(15);
        let _ = std::fs::create_dir_all(cfg_dir()); let _ = std::fs::write(cfg_dir().join("recent.txt"), self.recent.join("\n"));
        self.save_tabs(); self.spawn_load();
    }
    // ----- background work: git never runs on the UI thread -----
    fn spawn_load(&self) {
        if self.t.repo.is_empty() { return; }
        let (tx, repo, hidden, ctx) = (self.tx.clone(), self.t.repo.clone(), self.t.hidden.iter().cloned().collect::<Vec<_>>(), self.ctx.clone());
        std::thread::spawn(move || { let s = Snap::load(&repo, &hidden); let _ = tx.send(Msg::Snap(repo, s)); ctx.request_repaint(); });
    }
    fn run(&mut self, name: &'static str, op: Op) {
        if self.busy.is_some() || self.t.repo.is_empty() { return; }
        self.busy = Some(name); self.busy_net = op.is_net(); self.cancelling = false;
        self.t.pending = if matches!(op, Op::Commit(_) | Op::Amend(_) | Op::Merge { .. } | Op::Rebase(_) | Op::CherryPick(_) | Op::Revert(_) | Op::Reset { .. } | Op::Pull(_) | Op::Checkout { .. } | Op::CheckoutCommit(_) | Op::Branch { .. }) { Some(self.t.pos()) } else { None };
        let job = Job::new(if op.is_net() { Some(NET_TIMEOUT) } else { None }); self.job = Some(job.clone());
        let (tx, repo, hidden, ctx) = (self.tx.clone(), self.t.repo.clone(), self.t.hidden.iter().cloned().collect::<Vec<_>>(), self.ctx.clone());
        std::thread::spawn(move || { let res = with_job(job, || op.exec(&repo)); let snap = Snap::load(&repo, &hidden); let _ = tx.send(Msg::Done(repo, name, res, snap)); ctx.request_repaint(); });
    }
    fn spawn_cleanup(&self) {
        let (tx, repo, ctx) = (self.tx.clone(), self.t.repo.clone(), self.ctx.clone());
        std::thread::spawn(move || { let c = cleanup_info(&repo); let _ = tx.send(Msg::Cleanup(repo, c)); ctx.request_repaint(); });
    }
    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Snap(repo, s) => if repo == self.t.repo { self.apply_snap(s); },
                Msg::Done(repo, name, res, s) => {
                    self.busy = None; self.job = None; self.cancelling = false;
                    let here = repo == self.t.repo; if here { self.apply_snap(s); }
                    match res {
                        Ok(o) => {
                            if here {
                                if name == "Commit" { self.t.msg.clear(); self.t.desc.clear(); self.t.amend = false; }
                                let before = self.t.pending.take();
                                if self.t.skip_record { self.t.skip_record = false; }
                                else if let Some(b) = before { if b != self.t.pos() { self.t.undo.push(b); self.t.redo.clear(); } }
                            }
                            self.toast(if o.is_empty() { format!("{name}: done") } else { o.chars().take(300).collect() }, false);
                            if name == "Cleanup" { self.spawn_cleanup(); }
                        }
                        Err(e) => { self.t.pending = None; self.t.skip_record = false;
                            if e.code == "cancelled" { self.toast(format!("Cancelled: {name}"), false); } else { self.show_err(e); } }
                    }
                }
                Msg::Cleanup(repo, c) => if repo == self.t.repo { self.cleanup_popup(c); },
            }
        }
    }
    fn apply_snap(&mut self, s: Snap) {
        let t = &mut self.t;
        t.snap = s; t.lanes = layout(&t.snap.commits);
        let maxl = t.lanes.iter().map(|l| l.before.len().max(l.col + 1).max(l.outs.iter().map(|o| o + 1).max().unwrap_or(0))).max().unwrap_or(1).max(1);
        t.gw = maxl as f32 * LANE_W + 14.0;
        let known: HashSet<&str> = t.snap.refs.iter().map(|r| r.full.as_str()).collect();
        t.hidden.retain(|h| known.contains(h.as_str())); // a deleted branch no longer needs hiding
        if let Some(h) = self.t.sel.clone() { if self.commit_info(&h).is_none() { self.t.sel = None; } }
        self.reload_files();
        self.refresh_search();
        if let Some(c) = &self.t.cur { // keep the viewer open if the file is still where it was
            let st = &self.t.snap.status;
            let alive = match &c.src { Src::Unstaged => st.iter().any(|e| e.file == c.file && e.unstaged()), Src::Staged => st.iter().any(|e| e.file == c.file && e.staged()), Src::Commit(_) => self.t.sel.is_some() };
            if alive { let (f, s, u, tb) = (c.file.clone(), c.src.clone(), c.untracked, c.tab); self.open_file(f, s, u, Some(tb)); } else { self.t.cur = None; }
        }
    }
    fn reload_files(&mut self) {
        let t = &mut self.t;
        match &t.sel {
            Some(h) => { t.files = if t.all_files { tree_files(&t.repo, h) } else { commit_files(&t.repo, h) }; t.details = commit_details(&t.repo, h); }
            None => { t.files.clear(); t.details = None; }
        }
    }
    fn commit_info(&self, h: &str) -> Option<(String, String)> {
        if let Some(c) = self.t.snap.commits.iter().find(|c| c.hash == h) { return Some((c.subject.clone(), c.author.clone())); }
        self.t.snap.stashes.iter().find(|s| s.hash == h).map(|s| (s.msg.clone(), s.rf.clone()))
    }
    fn select(&mut self, h: Option<String>) { self.t.sel = h; self.t.cur = None; self.reload_files(); }
    fn open_file(&mut self, file: String, src: Src, untracked: bool, tab: Option<Tab>) {
        let repo = &self.t.repo; let hash = if let Src::Commit(h) = &src { Some(h.as_str()) } else { None };
        let diff = diff_text(repo, &file, hash, src == Src::Staged, untracked); let text = file_text(repo, &file, hash);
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
        self.t.cur = Some(Cur { file, src, untracked, tab: tab.unwrap_or(Tab::Diff), diff, text, head, hunks, rows, maxlen });
    }
    fn refresh_search(&mut self) {
        let q = self.t.search.text.to_lowercase();
        let m: Vec<usize> = if q.is_empty() { vec![] } else { self.t.snap.commits.iter().enumerate().filter(|(_, c)| c.subject.to_lowercase().contains(&q) || c.author.to_lowercase().contains(&q) || c.hash.starts_with(&q) || c.refs.iter().any(|r| r.to_lowercase().contains(&q))).map(|(i, _)| i).collect() };
        let s = &mut self.t.search; s.matches = m; if s.idx >= s.matches.len() { s.idx = 0; }
    }
    fn toast(&mut self, msg: String, err: bool) { self.toasts.push(Toast { msg, err, at: Instant::now() }); }
    fn br(&self) -> String { let b = &self.t.snap.head.branch; if b.is_empty() || b == "HEAD" || b.starts_with('(') { "HEAD".into() } else { b.clone() } }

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
            (PK::OpenPath, "ok") => self.open_repo(input),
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
            Act::OpenFile(f, s, u) => { let t = self.t.cur.as_ref().map(|c| c.tab); self.open_file(f, s, u, t) }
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
            Act::AskOpen => self.popup = Some(Popup { title: "Open repository".into(), err: false, body: vec![B::P("Path to a git repository:".into())], input: Some(String::new()), btns: vec![btn("ok", "Open", St::Pri), btn("", "Cancel", St::Norm)], kind: PK::OpenPath }),
            Act::Copy(t) => { self.ctx.copy_text(t.clone()); self.toast(format!("Copied: {t}"), false); }
            Act::Dir(k) => { if !self.t.collapsed.remove(&k) { self.t.collapsed.insert(k); } }
            Act::Sec(k) => { if !self.open_secs.remove(&k) { self.open_secs.insert(k); } }
            Act::Reveal(name) => {
                let hit = self.t.snap.commits.iter().position(|c| c.refs.iter().any(|r| r.replace("HEAD -> ", "").replace("tag: ", "") == name));
                match hit { Some(i) => { let h = self.t.snap.commits[i].hash.clone(); self.select(Some(h)); self.t.scroll_to = Some(i); }
                    None => self.popup = Some(info("Not loaded", vec![B::P("That branch tip is not among the commits shown (it may be hidden, or older than the latest 1000).".into())], false)) }
            }
            Act::Cleanup => self.spawn_cleanup(),
            Act::CloseFile => self.t.cur = None,
            Act::Tab(t) => { if let Some(c) = &mut self.t.cur { c.tab = t; } }
            Act::Hunk(n) => if let Some(c) = &self.t.cur {
                let h = &c.hunks[n]; let patch = format!("{}{}\n{}\n", c.head, h.h, h.lines.join("\n"));
                let rev = c.src == Src::Staged; self.run("Hunk", Op::ApplyHunk { patch, reverse: rev });
            },
            Act::Reload => self.spawn_load(),
            Act::Terminal => { // a console in the repo folder; the launcher itself stays hidden
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new("cmd").args(["/c", "start", "", "/D", &self.t.repo, "cmd"]).creation_flags(0x0800_0000).spawn();
            }
            Act::OpenRepo(p) => self.open_repo(p),
            Act::NewTab => if self.busy.is_none() { self.new_tab() },
            Act::SwitchTab(i) => if self.busy.is_none() { self.switch_to(i); self.save_tabs(); self.spawn_load(); },
            Act::CloseTab(i) => if self.busy.is_none() { self.close_tab(i) },
            Act::ToggleHide(full) => { if !self.t.hidden.remove(&full) { self.t.hidden.insert(full); } self.spawn_load(); }
            Act::ShowAll => { self.t.hidden.clear(); self.spawn_load(); }
            Act::Undo => if self.busy.is_none() { if let Some(p) = self.t.undo.pop() { let now = self.t.pos(); self.t.redo.push(now); self.t.skip_record = true; self.run("Undo", Op::Restore { branch: p.branch, hash: p.hash }); } },
            Act::Redo => if self.busy.is_none() { if let Some(p) = self.t.redo.pop() { let now = self.t.pos(); self.t.undo.push(now); self.t.skip_record = true; self.run("Redo", Op::Restore { branch: p.branch, hash: p.hash }); } },
            Act::SearchOpen => { self.t.search.open = true; }
            Act::SearchClose => { self.t.search.open = false; }
            Act::SearchStep(d) => {
                self.refresh_search();
                let n = self.t.search.matches.len() as i32; if n == 0 { return; }
                self.t.search.idx = (self.t.search.idx as i32 + d).rem_euclid(n) as usize;
                let i = self.t.search.matches[self.t.search.idx]; let h = self.t.snap.commits[i].hash.clone(); self.select(Some(h)); self.t.scroll_to = Some(i);
            }
            Act::Zoom(z) => { self.settings.zoom = ((self.settings.zoom + z).clamp(0.6, 2.0) * 20.0).round() / 20.0; apply_style(&self.ctx, &self.settings); self.settings.save(); }
            Act::PathMode(b) => self.path_mode = b,
            Act::SortToggle => self.sort_desc = !self.sort_desc,
            Act::AllFiles(b) => { self.t.all_files = b; self.reload_files(); }
        }
    }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1400.0, 860.0]).with_title("GitMastardy"), ..Default::default() };
    eframe::run_native("GitMastardy", opts, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}
