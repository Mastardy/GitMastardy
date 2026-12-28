#![windows_subsystem = "windows"]
mod forge;
mod git;
mod ui;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, TextStyle, Vec2};
use forge::{Check, Ci, Comment, LineAt, Loaded, Pending, Pr, PrAct, Thread, Verdict};
use git::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DANGER: Color32 = Color32::from_rgb(0xe0, 0x72, 0x5f);
const LANE_W: f32 = 26.0;
const NET_TIMEOUT: Duration = Duration::from_secs(300);
// lane colours: same lightness, spread around the wheel, toned to sit on warm graphite
const COLORS: [Color32; 8] = [Color32::from_rgb(0x4f, 0xb8, 0xc4), Color32::from_rgb(0x7a, 0x95, 0xe8), Color32::from_rgb(0xd0, 0x67, 0x9f), Color32::from_rgb(0xd9, 0x63, 0x5a),
    Color32::from_rgb(0xe0, 0x8a, 0x45), Color32::from_rgb(0xc9, 0xb0, 0x4a), Color32::from_rgb(0x7f, 0xb0, 0x69), Color32::from_rgb(0x9a, 0x7f, 0xd1)];

// ---------- settings (persisted) ----------
#[derive(Clone, PartialEq)]
struct Settings { bg: Color32, panel: Color32, accent: Color32, text: Color32, add: Color32, del: Color32, row: f32, font: f32, zoom: f32 }
impl Default for Settings {
    fn default() -> Self { Settings { bg: Color32::from_rgb(0x25, 0x23, 0x20), panel: Color32::from_rgb(0x1f, 0x1e, 0x1b), accent: Color32::from_rgb(0xd9, 0xa6, 0x2e),
        text: Color32::from_rgb(0xe6, 0xe1, 0xd6), add: Color32::from_rgb(0x8c, 0xbf, 0x6e), del: DANGER, row: 34.0, font: 13.5, zoom: 1.0 } }
}
// where settings live: %APPDATA% on Windows, ~/Library/Application Support on macOS, $XDG_CONFIG_HOME or ~/.config elsewhere
fn cfg_dir() -> PathBuf {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = || env("HOME").unwrap_or_default();
    let base = if cfg!(windows) { env("APPDATA").unwrap_or_default() } else if cfg!(target_os = "macos") { home().join("Library/Application Support") } else { env("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config")) };
    base.join("GitMastardy")
}
fn hex(c: Color32) -> String { format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()) }
fn unhex(s: &str) -> Option<Color32> { let s = s.strip_prefix('#')?; let n = u32::from_str_radix(s, 16).ok()?; Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)) }
impl Settings {
    fn load() -> Self {
        let mut s = Settings::default();
        let txt = std::fs::read_to_string(cfg_dir().join("settings.txt")).unwrap_or_default();
        if !txt.lines().any(|l| l == "v=4") { return s; } // settings from the old look would override the new default theme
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
        let _ = std::fs::write(cfg_dir().join("settings.txt"), format!("v=4\nbg={}\npanel={}\naccent={}\ntext={}\nadd={}\ndel={}\nrow={}\nfont={}\nzoom={}\n",
            hex(self.bg), hex(self.panel), hex(self.accent), hex(self.text), hex(self.add), hex(self.del), self.row, self.font, self.zoom));
    }
}
// The system's own UI fonts for text (Segoe UI and Bahnschrift on Windows, San Francisco and Avenir on macOS, DejaVu/Noto on Linux),
// and the bundled Phosphor icon font everywhere. A font that is missing falls back to egui's built-in ones.
#[cfg(windows)] const FONTS: [&[&str]; 5] = [ // text, code, titles, strong, symbols
    &["C:/Windows/Fonts/segoeui.ttf"], &["C:/Windows/Fonts/CascadiaMono.ttf", "C:/Windows/Fonts/consola.ttf"],
    &["C:/Windows/Fonts/bahnschrift.ttf", "C:/Windows/Fonts/segoeui.ttf"], &["C:/Windows/Fonts/seguisb.ttf", "C:/Windows/Fonts/segoeui.ttf"], &["C:/Windows/Fonts/seguisym.ttf"]];
#[cfg(target_os = "macos")] const FONTS: [&[&str]; 5] = [
    &["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/Helvetica.ttc"], &["/System/Library/Fonts/SFNSMono.ttf", "/System/Library/Fonts/Menlo.ttc"],
    &["/System/Library/Fonts/Avenir Next Condensed.ttc", "/System/Library/Fonts/SFNS.ttf"], &["/System/Library/Fonts/Supplemental/Arial Bold.ttf", "/System/Library/Fonts/SFNS.ttf"], &["/System/Library/Fonts/Apple Symbols.ttf"]];
#[cfg(not(any(windows, target_os = "macos")))] const FONTS: [&[&str]; 5] = [
    &["/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf"],
    &["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", "/usr/share/fonts/TTF/DejaVuSansMono.ttf"],
    &["/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"],
    &["/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf"],
    &["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]];
fn load_fonts(ctx: &egui::Context) {
    use egui::FontFamily as F;
    let mut fd = egui::FontDefinitions::default();
    let put = |fd: &mut egui::FontDefinitions, key: &str, b: Vec<u8>, fam: F, first: bool| {
        fd.font_data.insert(key.into(), Arc::new(egui::FontData::from_owned(b)));
        let list = fd.families.entry(fam).or_default(); if first { list.insert(0, key.into()); } else { list.push(key.into()); }
    };
    let [text, mono, display, strong, symbols] = FONTS;
    for (key, files, fam, first) in [("text", text, F::Proportional, true), ("mono", mono, F::Monospace, true), ("symbols", symbols, F::Proportional, false),
        ("display", display, F::Name("display".into()), true), ("strong", strong, F::Name("strong".into()), true)] {
        if let Some(b) = files.iter().find_map(|f| std::fs::read(f).ok()) { put(&mut fd, key, b, fam, first); }
    }
    put(&mut fd, "icons", include_bytes!("../assets/phosphor.ttf").to_vec(), F::Name("icons".into()), true); // Phosphor Icons, MIT (assets/phosphor-LICENSE.txt)
    // icon glyphs may sit inside ordinary text (a chevron in a heading), so the icon font is everyone's fallback.
    // Second, right after the text font: Segoe UI Symbol has its own glyphs at the same private-use code points.
    // Not first: Phosphor also maps ASCII letters (ligatures), which must stay in the text font.
    // named families need a fallback chain too, or a missing glyph panics the text layout
    let prop = fd.families.entry(F::Proportional).or_default(); prop.insert(1.min(prop.len()), "icons".into());
    let base = fd.families[&F::Proportional].clone();
    for n in ["display", "strong", "icons"] { fd.families.entry(F::Name(n.into())).or_default().extend(base.iter().cloned()); }
    ctx.set_fonts(fd);
}
fn apply_style(ctx: &egui::Context, s: &Settings) {
    let mut st = egui::Style::default();
    let mut v = egui::Visuals::dark();
    v.panel_fill = s.panel; v.window_fill = s.panel; v.extreme_bg_color = ui::WELL; v.faint_bg_color = s.bg; v.override_text_color = Some(s.text);
    v.selection.bg_fill = s.accent.gamma_multiply(0.38); v.selection.stroke = Stroke::new(1.0, s.text); v.hyperlink_color = s.accent;
    v.text_cursor.stroke = Stroke::new(2.0, s.accent); v.warn_fg_color = s.accent; v.error_fg_color = s.del;
    let r = egui::CornerRadius::same(5);
    v.widgets.noninteractive.corner_radius = r; v.widgets.inactive.corner_radius = r; v.widgets.hovered.corner_radius = r; v.widgets.active.corner_radius = r; v.widgets.open.corner_radius = r;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, ui::LINE);
    let sh = egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(120) };
    v.window_fill = s.panel; v.window_stroke = Stroke::new(1.0, Color32::from_white_alpha(22));
    v.window_shadow = sh; v.popup_shadow = sh;
    v.window_corner_radius = egui::CornerRadius::same(10); v.menu_corner_radius = egui::CornerRadius::same(8);
    let (w, h) = (Color32::from_rgb(0x33, 0x30, 0x2b), Color32::from_rgb(0x40, 0x3c, 0x36));
    v.widgets.inactive.weak_bg_fill = w; v.widgets.inactive.bg_fill = w; v.widgets.hovered.weak_bg_fill = h; v.widgets.hovered.bg_fill = h;
    v.widgets.active.weak_bg_fill = s.accent.gamma_multiply(0.45); v.widgets.open.weak_bg_fill = h;
    v.widgets.inactive.bg_stroke = Stroke::NONE; v.widgets.hovered.bg_stroke = Stroke::NONE; v.widgets.active.bg_stroke = Stroke::NONE;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand); // hand over everything clickable
    st.visuals = v;
    // three sizes: small 12, body 13.5, heading 16 (ratio ~1.125), scaled together by the font setting
    let k = s.font / 13.5; let p = |z: f32| FontId::proportional(z * k);
    st.text_styles = [(TextStyle::Small, p(12.0)), (TextStyle::Body, p(13.5)), (TextStyle::Button, p(13.5)),
        (TextStyle::Heading, FontId::new(16.0 * k, egui::FontFamily::Name("display".into()))), (TextStyle::Monospace, FontId::monospace(12.5 * k))].into();
    st.spacing.button_padding = Vec2::new(10.0, 4.0); st.spacing.item_spacing = Vec2::new(8.0, 6.0); st.spacing.interact_size.y = 26.0;
    st.animation_time = 0.12;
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
// Lane assignment. The first-parent chain from HEAD (the branch you are working on) always lives in lane 0, the far left; everything else is packed to its right.
fn layout(cs: &[Commit], head: &str, wip: bool) -> Vec<Lane> {
    let by: HashMap<&str, &Commit> = cs.iter().map(|c| (c.hash.as_str(), c)).collect();
    let mut main: HashSet<&str> = HashSet::new();
    let mut h = head; while let Some(c) = by.get(h) { if !main.insert(h) { break; } match c.parents.first() { Some(p) => h = p.as_str(), None => break } }
    let lo = if main.is_empty() { 0 } else { 1 }; // first lane other branches may use
    let alloc = |lanes: &mut Vec<Option<String>>| { let i = lanes.iter().skip(lo).position(|l| l.is_none()).map_or(lanes.len().max(lo), |i| i + lo); if i >= lanes.len() { lanes.resize(i + 1, None); } i };
    // with uncommitted work the WIP node hangs off HEAD, so lane 0 is already open at the top and its line runs down to the HEAD commit, past any newer commits
    let mut lanes: Vec<Option<String>> = if wip && main.contains(head) { vec![Some(head.to_string())] } else { vec![] };
    cs.iter().map(|c| {
        let before = lanes.clone();
        let col = match lanes.iter().position(|l| l.as_deref() == Some(&c.hash)) {
            Some(i) => i,
            None => { let i = if main.contains(c.hash.as_str()) { if lanes.is_empty() { lanes.push(None); } 0 } else { alloc(&mut lanes) }; lanes[i] = Some(c.hash.clone()); i }
        };
        let merged: Vec<usize> = lanes.iter().enumerate().filter(|(_, h)| h.as_deref() == Some(&c.hash)).map(|(i, _)| i).collect();
        for &i in &merged { lanes[i] = None; }
        let mut outs = vec![];
        for (n, p) in c.parents.iter().enumerate() {
            let k = match lanes.iter().position(|l| l.as_deref() == Some(p.as_str())) {
                _ if n == 0 && main.contains(c.hash.as_str()) => { if lanes.is_empty() { lanes.push(None); } lanes[0] = Some(p.clone()); 0 } // the working branch keeps going down lane 0
                Some(k) => k,
                None => { let k = if n == 0 { col } else { alloc(&mut lanes) }; if k >= lanes.len() { lanes.resize(k + 1, None); } lanes[k] = Some(p.clone()); k }
            };
            outs.push(k);
        }
        while matches!(lanes.last(), Some(None)) { lanes.pop(); }
        Lane { col, before, outs, merged }
    }).collect()
}
#[cfg(test)]
mod layout_tests {
    use super::*;
    fn c(h: &str, p: &[&str]) -> Commit { Commit { hash: h.into(), parents: p.iter().map(|x| x.to_string()).collect(), author: "a".into(), date: String::new(), refs: vec![], subject: String::new() } }
    #[test] fn head_branch_is_leftmost() {
        // newest first: feature tip F (off M1), then HEAD tip H (off M1), then M1, M0
        let l = layout(&[c("F", &["M1"]), c("H", &["M1"]), c("M1", &["M0"]), c("M0", &[])], "H", false);
        assert_eq!((l[1].col, l[2].col, l[3].col), (0, 0, 0)); assert!(l[0].col > 0);
        // with WIP, lane 0 is drawn from the top down to HEAD even though F is newer
        let l = layout(&[c("F", &["M1"]), c("H", &["M1"]), c("M1", &[])], "H", true);
        assert!(l[0].before[0].is_some() && l[0].col > 0);
    }
    #[test] fn typed_paths() {
        let h = Some("/Users/me");
        assert_eq!(typed_path("  \"/a/b\" ", h), "/a/b");
        assert_eq!(typed_path("~/code/x", h), "/Users/me/code/x"); assert_eq!(typed_path("~", h), "/Users/me");
        assert_eq!(typed_path("~other/x", h), "~other/x"); assert_eq!(typed_path("~/x", None), "~/x");
        if !cfg!(windows) { assert_eq!(typed_path("/Users/me/My\\ Repo", h), "/Users/me/My Repo"); }
    }
    #[test] fn split_pairs() {
        // context, 2 removed then 1 added, context, 1 added alone
        let (_, h) = parse_diff("@@ -1,4 +1,4 @@\n a\n-b\n-c\n+B\n d\n+e\n");
        let rows = to_rows(&h, false).0;
        assert_eq!(to_pairs(&rows), vec![(Some(0), Some(0)), (Some(1), Some(3)), (Some(2), None), (Some(4), Some(4)), (None, Some(5))]);
    }
    #[test] fn line_patches() {
        let r = std::env::temp_dir().join(format!("gm-lines-{}", std::process::id())); let _ = std::fs::remove_dir_all(&r); std::fs::create_dir_all(&r).unwrap();
        let r = r.to_string_lossy().into_owned();
        for a in [&["init", "-q"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"], &["config", "core.autocrlf", "false"]] { ga(&r, a).unwrap(); }
        let f = std::path::Path::new(&r).join("f"); let read = || std::fs::read_to_string(&f).unwrap();
        std::fs::write(&f, "a\nb\nc\n").unwrap(); ga(&r, &["add", "f"]).unwrap(); ga(&r, &["commit", "-qm", "1"]).unwrap();
        std::fs::write(&f, "a\nB\nc\nd\n").unwrap();
        // pick the rows whose text is in `want` from a fresh diff and apply them
        let apply = |staged: bool, want: &[&str], discard: bool| {
            let (head, hunks) = parse_diff(&diff_text(&r, "f", None, staged, false, 3)); let rows = to_rows(&hunks, true).0;
            let pick = |_: usize, r: &VRow| matches!(r, VRow::Line { t, .. } if want.contains(&t.as_str()));
            let rev = discard || staged;
            Op::ApplyHunk { patch: sub_patch(&head, &hunks, &rows, pick, rev).unwrap(), reverse: rev, index: staged || !discard, worktree: discard }.exec(&r).unwrap();
        };
        let index = || g(&r, &["show", ":f"]).unwrap();
        apply(false, &["+d"], false); assert_eq!(index(), "a\nb\nc\nd\n");      // stage one added line, leave the b -> B change
        apply(false, &["-b"], false); assert_eq!(index(), "a\nc\nd\n");          // stage only the removal of b, not the B that replaces it
        apply(true, &["-b"], false); assert_eq!(index(), "a\nb\nc\nd\n");       // unstage it again
        apply(false, &["-b", "+B"], true); assert_eq!(read(), "a\nb\nc\nd\n");  // discard b -> B from the working copy, keep d
        apply(true, &["+d"], true); assert_eq!((index(), read()), ("a\nb\nc\n".into(), "a\nb\nc\n".into())); // discard staged d: gone from both
        // a staged new file can still have single lines unstaged
        std::fs::write(std::path::Path::new(&r).join("n"), "x\ny\n").unwrap(); ga(&r, &["add", "n"]).unwrap();
        let (head, hunks) = parse_diff(&diff_text(&r, "n", None, true, false, 3)); let rows = to_rows(&hunks, true).0;
        let pick = |_: usize, r: &VRow| matches!(r, VRow::Line { t, .. } if t == "+y");
        Op::ApplyHunk { patch: sub_patch(&head, &hunks, &rows, pick, true).unwrap(), reverse: true, index: true, worktree: false }.exec(&r).unwrap();
        assert_eq!(g(&r, &["show", ":n"]).unwrap(), "x\n");
        // and a deleted file can have single removals staged
        ga(&r, &["add", "n"]).unwrap(); ga(&r, &["commit", "-qm", "2"]).unwrap(); std::fs::remove_file(std::path::Path::new(&r).join("n")).unwrap();
        let (head, hunks) = parse_diff(&diff_text(&r, "n", None, false, false, 3)); let rows = to_rows(&hunks, true).0;
        let pick = |_: usize, r: &VRow| matches!(r, VRow::Line { t, .. } if t == "-x");
        Op::ApplyHunk { patch: sub_patch(&head, &hunks, &rows, pick, false).unwrap(), reverse: false, index: true, worktree: false }.exec(&r).unwrap();
        assert_eq!(g(&r, &["show", ":n"]).unwrap(), "y\n");
        assert!(sub_patch("", &[], &[], |_, _| true, false).is_none());
    }
    #[test] fn changed_spans() {
        let full = to_rows(&parse_diff("@@ -1,2 +1,2 @@\n-s = \"hello\";\n-abc\n+s = \"goodbye\";\n+xyz\n").1, false).0;
        let sp = spans(&full, &to_pairs(&full));
        assert_eq!(sp[&('-', "1".into())], (6, 11)); assert_eq!(sp[&('+', "1".into())], (6, 13)); // just hello / goodbye
        assert!(!sp.contains_key(&('-', "2".into()))); // abc -> xyz has nothing in common
    }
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
#[derive(Clone, PartialEq)] enum Src { Unstaged, Staged, Commit(String), Pr(String, String) } // Pr: from, to
impl Src { fn rev(&self) -> Option<&str> { match self { Src::Commit(h) | Src::Pr(_, h) => Some(h), _ => None } } }
#[derive(Clone, Copy, PartialEq)] enum Tab { Diff, File }
#[derive(Clone, Copy, PartialEq)] enum DMode { Hunk, Inline, Split }
// the working copy being edited in File view; `saved` is what is on disk
struct Edit { buf: String, saved: String, crlf: bool }
struct Cur {
    file: String, src: Src, untracked: bool, tab: Tab, diff: String, text: String, head: String, hunks: Vec<Hunk>, rows: Vec<VRow>, maxlen: usize,
    full: Vec<VRow>, pairs: Vec<(Option<usize>, Option<usize>)>, // whole file with changes inline; and side by side as (old, new) indexes into `full`
    edit: Option<Edit>, jump: Option<usize>, at: Option<usize>, off: f32, // row to scroll to; the change last jumped to; scroll offset last frame
    spans: HashMap<(char, String), (usize, usize)>, // per modified line (by line_key), the chars of `t` that actually changed
    picked: BTreeSet<(char, String)>, anchor: Option<usize>, // lines picked for a line-level stage/unstage/discard (see line_key); the view row a shift-click range starts at
}
impl Cur {
    // a modified line is a removal and an addition facing each other in the split view: they are picked together, never half
    fn with_partners(&self, mut keys: Vec<(char, String)>) -> Vec<(char, String)> {
        for &(l, r) in &self.pairs { if let (Some(l), Some(r)) = (l, r) && l != r && let (Some(a), Some(b)) = (line_key(&self.full[l]), line_key(&self.full[r])) {
            if keys.contains(&a) != keys.contains(&b) { keys.push(if keys.contains(&a) { b } else { a }); }
        } }
        keys
    }
    fn hunk_of(&self, key: &(char, String)) -> Option<usize> { // the hunk a changed line belongs to
        let mut h = None;
        for r in &self.rows { match r { VRow::Hunk(n) => h = Some(*n), _ if line_key(r).as_ref() == Some(key) => return h, _ => {} } }
        None
    }
    fn is_new(&self) -> bool { self.untracked || self.head.contains("\nnew file mode") } // its lines can't be discarded, only the whole file deleted
    // the pickable lines on view row j of mode m; in Split, side 0 or 1 alone, or both
    fn keys_at(&self, m: DMode, j: usize, side: Option<usize>) -> Vec<(char, String)> {
        let at = |i: Option<usize>, v: &[VRow]| i.and_then(|i| v.get(i)).and_then(line_key);
        match m {
            DMode::Hunk => at(Some(j), &self.rows).into_iter().collect(),
            DMode::Inline => at(Some(j), &self.full).into_iter().collect(),
            DMode::Split => self.pairs.get(j).map_or(vec![], |&(l, r)| [l, r].into_iter().enumerate().filter(|(s, _)| side.is_none_or(|x| x == *s)).filter_map(|(_, i)| at(i, &self.full)).collect()),
        }
    }
}
// a changed line by its number on its own side, the same in every view: ('-', old number) or ('+', new number)
fn line_key(r: &VRow) -> Option<(char, String)> { match r { VRow::Line { k: '-', a, .. } => Some(('-', a.clone())), VRow::Line { k: '+', b, .. } => Some(('+', b.clone())), _ => None } }
fn blame_key(c: &Cur) -> String { format!("{}\0{}", c.file, c.src.rev().unwrap_or("")) }
fn to_rows(hunks: &[Hunk], heads: bool) -> (Vec<VRow>, usize) {
    let (mut rows, mut maxlen) = (vec![], 0);
    for (n, h) in hunks.iter().enumerate() {
        if heads { rows.push(VRow::Hunk(n)); } let (mut o, mut w) = start_nums(&h.h);
        for l in &h.lines {
            maxlen = maxlen.max(l.chars().count()); let k = l.chars().next().unwrap_or(' ');
            let (a, b) = match k { '+' => { w += 1; (String::new(), (w - 1).to_string()) } '-' => { o += 1; ((o - 1).to_string(), String::new()) } '\\' => (String::new(), String::new()), _ => { o += 1; w += 1; ((o - 1).to_string(), (w - 1).to_string()) } };
            rows.push(VRow::Line { a, b, k, t: l.clone() });
        }
    }
    (rows, maxlen)
}
// a modified line (a removal facing an addition) has only its middle changed: between the longest common start and end of the two.
// shortcut: one changed range per line, not a word-by-word diff; two separate edits on one line mark everything between them
fn spans(full: &[VRow], pairs: &[(Option<usize>, Option<usize>)]) -> HashMap<(char, String), (usize, usize)> {
    let mut out = HashMap::new();
    for &(l, r) in pairs { if let (Some(l), Some(r)) = (l, r) && l != r && let (VRow::Line { t: a, .. }, VRow::Line { t: b, .. }) = (&full[l], &full[r]) {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().skip(1).collect(), b.chars().skip(1).collect()); // skip the +/- column
        let p = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let s = a[p..].iter().rev().zip(b[p..].iter().rev()).take_while(|(x, y)| x == y).count();
        if p + s == 0 { continue; } // nothing in common: the whole line changed, its colour already says so
        if let (Some(ka), Some(kb)) = (line_key(&full[l]), line_key(&full[r])) { out.insert(ka, (p + 1, a.len() - s + 1)); out.insert(kb, (p + 1, b.len() - s + 1)); }
    } }
    out
}
// a patch of only the picked +/- lines (picked(hunk, row)); an unpicked one becomes context when the side the patch applies to has it, else drops out.
// forward patches apply to the old side (it has the '-' lines), reversed ones to the new side (it has the '+' lines)
fn sub_patch(head: &str, hunks: &[Hunk], rows: &[VRow], picked: impl Fn(usize, &VRow) -> bool, reverse: bool) -> Option<String> {
    let (mut parts, mut kept, mut partial): (Vec<(usize, Vec<String>, bool)>, bool, bool) = (vec![], true, false);
    for r in rows { match r {
        VRow::Hunk(n) => parts.push((*n, vec![], false)),
        VRow::Line { k, t, .. } => { let Some(p) = parts.last_mut() else { continue };
            let pick = matches!(k, '+' | '-') && picked(p.0, r); partial |= matches!(k, '+' | '-') && !pick;
            let l = match k {
                '+' | '-' if pick => { p.2 = true; Some(t.clone()) }
                '+' if !reverse => None, '-' if reverse => None,
                '+' | '-' => Some(format!(" {}", &t[1..])),
                '\\' => kept.then(|| t.clone()), // "no newline at end of file" belongs to the line before it
                _ => Some(t.clone()),
            };
            kept = l.is_some(); p.1.extend(l);
        }
    } }
    let body: String = parts.iter().filter(|p| p.2).map(|(n, l, _)| format!("{}\n{}\n", hunks[*n].h, l.join("\n"))).collect();
    (!body.is_empty()).then(|| format!("{}{body}", if partial { as_change(head) } else { head.to_string() }))
}
// part of a new or deleted file's patch is a plain change: git refuses a "new file" that keeps old lines, or a "deleted file" that keeps some
fn as_change(head: &str) -> String {
    let other = |p: &str, from: &str, to: &str| head.lines().find_map(|l| l.strip_prefix(p)).map_or(String::new(), |s| s.replacen(from, to, 1));
    head.lines().filter(|l| !l.starts_with("new file mode") && !l.starts_with("deleted file mode")).map(|l| match l {
        "--- /dev/null" => format!("--- {}\n", other("+++ ", "b/", "a/")), "+++ /dev/null" => format!("+++ {}\n", other("--- ", "a/", "b/")), _ => format!("{l}\n") }).collect()
}
// side by side: context lines face themselves, a run of removals faces the additions right after it
fn to_pairs(rows: &[VRow]) -> Vec<(Option<usize>, Option<usize>)> {
    let kind = |i: usize| match &rows[i] { VRow::Line { k, .. } => *k, _ => '\\' };
    let (mut out, mut i) = (vec![], 0);
    while i < rows.len() {
        match kind(i) {
            '-' | '+' => {
                let mut dels = vec![]; while i < rows.len() && kind(i) == '-' { dels.push(i); i += 1; }
                let mut adds = vec![]; while i < rows.len() && kind(i) == '+' { adds.push(i); i += 1; }
                for j in 0..dels.len().max(adds.len()) { out.push((dels.get(j).copied(), adds.get(j).copied())); }
            }
            '\\' => i += 1,
            _ => { out.push((Some(i), Some(i))); i += 1; }
        }
    }
    out
}

// ---------- popups ----------
enum B { P(String), Li(String), Pre(String), Weak(String) }
#[derive(Clone, Copy, PartialEq)] enum St { Norm, Pri, Danger }
struct Btn { key: &'static str, label: String, st: St }
#[derive(Clone)] enum NameKind { Branch(Option<String>), Tag(String), Rename(String) }
enum PK { Info, Confirm(&'static str, Op), Name(NameKind), Diverged, NoUpstream, Rejected(bool), ReallyForce, Conflict, UnrelatedMerge(String), Unmerged(String), InProgress, Tracked(Vec<String>), Cleanup, CleanupSure(String), OpenPath, Unsaved(Box<Act>), Ssh, Login(String) }
struct Popup { title: String, err: bool, body: Vec<B>, input: Option<String>, btns: Vec<Btn>, kind: PK }
fn btn(key: &'static str, label: impl Into<String>, st: St) -> Btn { Btn { key, label: label.into(), st } }
fn confirm(title: &str, body: Vec<B>, label: &str, name: &'static str, op: Op) -> Popup {
    Popup { title: title.into(), err: false, body, input: None, btns: vec![btn("go", label, St::Danger), btn("", "Cancel", St::Norm)], kind: PK::Confirm(name, op) }
}
fn info(title: &str, body: Vec<B>, err: bool) -> Popup { Popup { title: title.into(), err, body, input: None, btns: vec![btn("", "OK", St::Pri)], kind: PK::Info } }

enum Act {
    Select(Option<String>), OpenFile(String, Src, bool), Run(&'static str, Op), Popup(Popup), Name(NameKind), Copy(String),
    Dir(String), Sec(String), Reveal(String), Cleanup, CloseFile, Tab(Tab), Reload,
    Patch { hunk: Option<usize>, discard: bool }, Pick(usize, Option<usize>, bool), Unpick, // hunk None: the picked lines; Pick(view row, split side, shift held)
    OpenRepo(String), NewTab, SwitchTab(usize), CloseTab(usize), ToggleHide(String), ShowAll, Undo, Redo,
    SearchOpen, SearchStep(i32), SearchClose, Zoom(f32), PathMode(bool), SortToggle, AllFiles(bool), AskOpen, AskPath, Terminal,
    DiffMode(DMode), Blame(bool), History(bool), Wrap(bool), EditWorking, Save,
    PrLoad(String, bool), PrClosed(String, bool), PrOpen(Box<Pr>), PrNew(String), PrClose, LineNote(LineAt), Reply(Thread), Unreview(String, usize), Browse(String), // PrLoad(remote, sign in first)
}
enum Msg { Snap(String, Snap), Done(String, &'static str, R, Snap), Cleanup(String, CleanupInfo), Blame(String, String, Vec<Blame>), Hist(String, String, Vec<(Commit, String)>), SshTest(R),
    Prs { repo: String, remote: String, closed: bool, signed_in: bool, res: R<Vec<Pr>> }, Pr(String, Box<Pr>, R<Loaded>), Checks(String, Box<Pr>, R<Vec<Check>>) }
struct Toast { msg: String, err: bool, at: Instant }

// ---------- per-repository state (one per tab) ----------
#[derive(Clone, PartialEq)] struct Pos { branch: Option<String>, hash: String }
#[derive(Default)] struct Search { open: bool, text: String, matches: Vec<usize>, idx: usize }
// what the main panel shows when no file is open
#[derive(Default)] enum Page { #[default] Graph, Pr(Box<PrPage>), NewPr }
#[derive(Clone)] struct PrPage { pr: Pr, loading: bool, err: Option<GErr>, files: Option<R<(String, Vec<Entry>)>>, comments: Option<R<Vec<Comment>>>, checks: Option<R<Vec<Check>>>, login: bool, checked: Instant, asking: bool } // checked, asking: about the checks
struct LineNote { pr: Pr, at: Option<LineAt>, to: Option<Thread>, text: String } // being written: a comment on a line of the diff, or a reply to a conversation
#[derive(Default)] struct PrList { res: Option<R<Vec<Pr>>>, loading: bool, closed: bool }
#[derive(Default)] struct PrForm { remote: String, branch: String, target: String, title: String, body: String, draft: bool }
struct RepoState {
    repo: String, snap: Snap, lanes: Vec<Lane>, gw: f32, sel: Option<String>, files: Vec<Entry>, details: Option<Details>, cur: Option<Cur>, msg: String, desc: String, amend: bool,
    scroll_to: Option<usize>, collapsed: HashSet<String>, hidden: HashSet<String>, undo: Vec<Pos>, redo: Vec<Pos>, pending: Option<Pos>, skip_record: bool,
    search: Search, all_files: bool, filter: String,
    blame: Option<(String, Vec<Blame>)>, hist: Option<(String, Vec<(Commit, String)>)>, // keyed by blame_key / the file the history was opened on
    page: Page, prs: HashMap<String, PrList>, form: PrForm, drafts: HashMap<(String, u64), String>, sent: Option<Pr>, note: Option<LineNote>, // per remote; unsent comments per pull request, and the one being sent
}
impl RepoState {
    fn new(repo: String) -> Self {
        RepoState { repo, snap: Snap::default(), lanes: vec![], gw: 40.0, sel: None, files: vec![], details: None, cur: None, msg: String::new(), desc: String::new(), amend: false, scroll_to: None,
            collapsed: HashSet::new(), hidden: HashSet::new(), undo: vec![], redo: vec![], pending: None, skip_record: false, search: Search::default(), all_files: false, filter: String::new(), blame: None, hist: None,
            page: Page::Graph, prs: HashMap::new(), form: PrForm::default(), drafts: HashMap::new(), sent: None, note: None }
    }
    fn pos(&self) -> Pos { let h = &self.snap.head; Pos { branch: if h.branch.starts_with('(') { None } else { Some(h.branch.clone()) }, hash: h.oid.clone() } }
}

struct App {
    t: RepoState, parked: Vec<Option<RepoState>>, act: usize, recent: Vec<String>,
    popup: Option<Popup>, toasts: Vec<Toast>, busy: Option<&'static str>, tx: Sender<Msg>, rx: Receiver<Msg>,
    settings: Settings, show_settings: bool, open_secs: HashSet<String>, ctx: egui::Context, last_ignore: Vec<String>,
    job: Option<Arc<Job>>, busy_net: bool, cancelling: bool, path_mode: bool, sort_desc: bool, split: f32, gw_user: f32, term: Option<ui::term::Term>,
    dmode: DMode, blame_on: bool, hist_on: bool, wrap: bool, // wrap: long lines in the file and diff views wrap instead of scrolling sideways
    reviews: HashMap<String, Vec<Pending>>, // line comments waiting for their review to be sent, by pull request address
    focused: bool, // the window had focus last frame: coming back to it reloads, files may have changed meanwhile
}

fn menu_item(ui: &mut egui::Ui, label: impl Into<String>, on: bool, danger: bool) -> bool {
    let mut t = RichText::new(label.into()); if danger { t = t.color(DANGER); }
    if ui.add_enabled(on, egui::Button::new(t).frame(false)).clicked() { ui.close(); true } else { false }
}
fn plain_hint(m: &str) -> &'static str {
    if m.contains("would be overwritten") || m.contains("commit your changes or stash") { "You have uncommitted changes that would be overwritten. Commit or Stash them, then try again." }
    else if m.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") { "The remote's SSH host key changed since you last connected, so git refused to connect. If you trust the change, remove the old entry with: ssh-keygen -R <host>" }
    else if ssh_trouble(m) { "The remote did not accept an SSH key from this computer. Set up an SSH key and add it to your account. If your key has a passphrase, add it to ssh-agent first (ssh-add)." }
    else if m.contains("Authentication failed") || m.contains("could not read Username") { "Git could not authenticate with the remote. Check your credentials (run the same command once in a terminal to log in)." }
    else if m.contains("Could not resolve host") || m.contains("unable to access") { "The remote could not be reached. Check your network connection and the remote URL." } else { "" }
}
fn ssh_trouble(m: &str) -> bool { !m.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") && (m.contains("Permission denied (publickey") || m.contains("Host key verification failed")) }
fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }
// a path as people type or paste it: quotes, "~/" for home, and "\ " from dragging a folder into a macOS/Linux terminal
fn typed_path(p: &str, home: Option<&str>) -> String {
    let p = p.trim().trim_matches(['"', '\'']);
    let p = if cfg!(windows) { p.to_string() } else { p.replace("\\ ", " ") };
    match (p.strip_prefix('~'), home) { (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => format!("{h}{rest}"), _ => p }
}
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
            open_secs: ["LOCAL", "REMOTE", "STASHES", "SUBMODULES"].iter().map(|s| s.to_string()).collect(), ctx: ctx.clone(), last_ignore: vec![], job: None, busy_net: false, cancelling: false, path_mode: true, sort_desc: false, split: 0.5, gw_user: 0.0, term: None, dmode: DMode::Hunk, blame_on: false, hist_on: false, wrap: true, focused: true,
            reviews: forge::reviews_from(&std::fs::read_to_string(cfg_dir().join("reviews.json")).unwrap_or_default()) };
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
        let path = typed_path(&path, std::env::var("HOME").ok().as_deref()); if path.is_empty() { return; }
        if !std::path::Path::new(&path).exists() { self.popup = Some(info("Cannot open", vec![B::P(format!("{path} does not exist. Check the path, or choose the folder with Open repository."))], true)); return; }
        // a folder inside a repo opens the whole repo: git reports file paths from its top folder, so everything else expects that as the working dir
        let canon = |p: &str| std::fs::canonicalize(p).ok();
        let path = match g(&path, &["rev-parse", "--show-toplevel"]) { Ok(top) if canon(top.trim()) != canon(&path) => top.trim().to_string(), _ => path };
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
        self.t.pending = if matches!(op, Op::Commit(_) | Op::Amend(_) | Op::Merge { .. } | Op::Rebase(_) | Op::CherryPick(_) | Op::Revert(_) | Op::Reset { .. } | Op::Pull(_) | Op::Checkout { .. } | Op::CheckoutCommit(_) | Op::Branch { .. } | Op::PrCheckout(_)) { Some(self.t.pos()) } else { None };
        let job = Job::new(if op.is_net() { Some(NET_TIMEOUT) } else { None }); self.job = Some(job.clone());
        let (tx, repo, hidden, ctx) = (self.tx.clone(), self.t.repo.clone(), self.t.hidden.iter().cloned().collect::<Vec<_>>(), self.ctx.clone());
        std::thread::spawn(move || { let res = with_job(job, || op.exec(&repo)); let snap = Snap::load(&repo, &hidden); let _ = tx.send(Msg::Done(repo, name, res, snap)); ctx.request_repaint(); });
    }
    // blame and file history can take a while on big repos: load them off the UI thread, keep showing the old data meanwhile
    fn spawn_blame(&self) {
        let Some(c) = &self.t.cur else { return }; let hash = c.src.rev().map(String::from);
        let (tx, repo, ctx, file, key) = (self.tx.clone(), self.t.repo.clone(), self.ctx.clone(), c.file.clone(), blame_key(c));
        std::thread::spawn(move || { let b = blame(&repo, &file, hash.as_deref()); let _ = tx.send(Msg::Blame(repo, key, b)); ctx.request_repaint(); });
    }
    fn spawn_hist(&self, file: String) {
        let (tx, repo, ctx) = (self.tx.clone(), self.t.repo.clone(), self.ctx.clone());
        std::thread::spawn(move || { let h = file_history(&repo, &file); let _ = tx.send(Msg::Hist(repo, file, h)); ctx.request_repaint(); });
    }
    // pull requests. These run beside other work, never open a login window unless asked to, and give up like any network operation
    fn spawn_prs(&mut self, remote: String, sign_in: bool) {
        let Some(f) = self.t.snap.forges.iter().find(|f| f.remote == remote).cloned() else { return };
        let list = self.t.prs.entry(remote.clone()).or_default(); list.loading = true; let closed = list.closed;
        let (tx, repo, ctx) = (self.tx.clone(), self.t.repo.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let res = with_job(Job::new(Some(NET_TIMEOUT)), || { let f = forge::resolve(&f)?; if sign_in { forge::sign_in(&repo, &f)?; } forge::list(&repo, &f, closed) });
            let _ = tx.send(Msg::Prs { repo, remote, closed, signed_in: sign_in, res }); ctx.request_repaint();
        });
    }
    fn spawn_pr(&mut self) {
        let Page::Pr(p) = &mut self.t.page else { return }; p.loading = true;
        let (tx, repo, ctx, pr) = (self.tx.clone(), self.t.repo.clone(), self.ctx.clone(), p.pr.clone());
        std::thread::spawn(move || { let r = with_job(Job::new(Some(NET_TIMEOUT)), || forge::load(&repo, &pr)); let _ = tx.send(Msg::Pr(repo, Box::new(pr), r)); ctx.request_repaint(); });
    }
    // while checks run (or may be about to start), ask again now and then. Rarely without a login: GitHub then allows 60 requests an hour
    fn watch_checks(&mut self) {
        let Page::Pr(p) = &mut self.t.page else { return }; let Some(Ok(v)) = &p.checks else { return };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let wait = v.iter().any(|c| c.state == Ci::Running) || v.is_empty() && epoch(&p.pr.updated).is_some_and(|t| now - t < 600);
        if !wait || p.loading || p.asking || p.pr.state != "open" { return; }
        let left = Duration::from_secs(if p.login { 30 } else { 300 }).saturating_sub(p.checked.elapsed());
        if !left.is_zero() { self.ctx.request_repaint_after(left); return; }
        p.asking = true; let (tx, repo, ctx, pr) = (self.tx.clone(), self.t.repo.clone(), self.ctx.clone(), p.pr.clone());
        std::thread::spawn(move || { let r = with_job(Job::new(Some(NET_TIMEOUT)), || forge::recheck(&repo, &pr)); let _ = tx.send(Msg::Checks(repo, Box::new(pr), r)); ctx.request_repaint(); });
    }
    fn save_reviews(&mut self) {
        let _ = std::fs::create_dir_all(cfg_dir());
        if let Err(e) = std::fs::write(cfg_dir().join("reviews.json"), forge::reviews_text(&self.reviews)) { self.toast(format!("Your unsent review could not be saved to disk: {e}"), true); }
    }
    // the comments that sit on a line of the open pull request's current version, with the unsent ones of the review being written
    fn line_comments(&self) -> Vec<Comment> {
        let Page::Pr(p) = &self.t.page else { return vec![] };
        let mut v: Vec<Comment> = p.comments.iter().flatten().flatten().filter(|c| c.on.is_some()).cloned().collect();
        for q in self.reviews.get(&p.pr.url()).into_iter().flatten().filter(|q| q.head == p.pr.head) {
            v.push(Comment { author: "You (not sent yet)".into(), date: String::new(), body: q.text.clone(), verb: "", at: String::new(), on: Some((q.at.file.clone(), q.at.key())), thread: None });
        }
        v
    }
    fn on_line(&self, at: &LineAt) -> Vec<Comment> { // an unchanged line can have comments made on the old side too
        self.line_comments().into_iter().filter(|c| c.on.as_ref().is_some_and(|(f, l)| *f == at.file && (*l == at.key() || l.0 == '-' && at.old.is_some_and(|o| o.to_string() == l.1)))).collect()
    }
    // every tab showing this repository, so an answer that arrives after switching tabs is not lost
    fn states(&mut self, repo: &str) -> impl Iterator<Item = &mut RepoState> { std::iter::once(&mut self.t).chain(self.parked.iter_mut().flatten()).filter(move |s| s.repo == repo) }
    fn dirty(&self) -> bool { self.t.cur.as_ref().and_then(|c| c.edit.as_ref()).map_or(false, |e| e.buf != e.saved) }
    // write the edit buffer to disk; false (and an error shown) if that failed, so nothing is closed on top of it
    fn save_file(&mut self) -> bool {
        let Some(c) = &mut self.t.cur else { return false }; let Some(e) = &mut c.edit else { return false };
        let out = if e.crlf { e.buf.replace('\n', "\r\n") } else { e.buf.clone() };
        match std::fs::write(std::path::Path::new(&self.t.repo).join(&c.file), out) {
            Ok(()) => { e.saved = e.buf.clone(); let f = c.file.clone(); self.toast(format!("Saved {f}"), false); self.spawn_load(); true }
            Err(err) => { let f = c.file.clone(); self.popup = Some(info("Could not save", vec![B::P(format!("Could not write {f}: {err}. Check that the file is not read-only or open elsewhere, then save again."))], true)); false }
        }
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
                    if here && self.busy_net { // it may have changed the pull requests already on screen
                        for rm in self.t.prs.keys().cloned().collect::<Vec<_>>() { self.spawn_prs(rm, false); }
                        self.spawn_pr();
                    }
                    match res {
                        Ok(o) => {
                            if here {
                                if name == "Commit" { self.t.msg.clear(); self.t.desc.clear(); self.t.amend = false; }
                                if name == "Create pull request" { self.t.form = PrForm::default(); self.t.page = Page::Graph; }
                                if name == "Comment on line" { self.t.note = None; }
                                if let Some(pr) = self.t.sent.take() { self.t.drafts.remove(&(pr.forge.remote.clone(), pr.num)); if self.reviews.remove(&pr.url()).is_some() { self.save_reviews(); } }
                                let before = self.t.pending.take();
                                if self.t.skip_record { self.t.skip_record = false; }
                                else if let Some(b) = before { if b != self.t.pos() { self.t.undo.push(b); self.t.redo.clear(); } }
                            }
                            self.toast(if o.is_empty() { format!("{name}: done") } else { o.chars().take(300).collect() }, false);
                            if name == "Cleanup" { self.spawn_cleanup(); }
                        }
                        Err(e) => { self.t.pending = None; self.t.sent = None; self.t.skip_record = false;
                            if e.code == "cancelled" { self.toast(format!("Cancelled: {name}"), false); } else { self.show_err(e); } }
                    }
                }
                Msg::Cleanup(repo, c) => if repo == self.t.repo { self.cleanup_popup(c); },
                Msg::Blame(repo, key, b) => if repo == self.t.repo { self.t.blame = Some((key, b)); },
                Msg::Hist(repo, file, h) => if repo == self.t.repo { self.t.hist = Some((file, h)); },
                Msg::Prs { repo, remote, closed, signed_in, res } => {
                    for t in self.states(&repo) { if let Some(l) = t.prs.get_mut(&remote).filter(|l| l.closed == closed) { l.loading = false; l.res = Some(res.clone()); } }
                    if signed_in && repo == self.t.repo { match res { // asked for by a click, maybe far from the sidebar: say how it went, and load what was waiting for it
                        Ok(_) => { self.toast("Signed in".into(), false); self.spawn_pr(); }
                        Err(e) => self.popup = Some(info("Could not sign in", vec![B::P(e.msg)], true)),
                    } }
                }
                Msg::Pr(repo, pr, res) => for t in self.states(&repo) {
                    let Page::Pr(p) = &mut t.page else { continue }; if (p.pr.num, &p.pr.forge) != (pr.num, &pr.forge) { continue; }
                    p.loading = false;
                    match res.clone() { Ok(l) => { p.err = None; p.pr = l.pr; p.files = Some(l.files); p.comments = Some(l.comments); p.checks = Some(l.checks); p.login = l.login; p.checked = Instant::now(); } Err(e) => p.err = Some(e) }
                },
                Msg::Checks(repo, pr, res) => for t in self.states(&repo) {
                    let Page::Pr(p) = &mut t.page else { continue }; if (p.pr.num, &p.pr.forge) != (pr.num, &pr.forge) { continue; }
                    p.asking = false; p.checked = Instant::now(); if p.pr.head == pr.head && let Ok(v) = &res { p.checks = Some(Ok(v.clone())); } // a failed try keeps what is shown and goes again later
                },
                Msg::SshTest(r) => self.popup = Some(match r {
                    Ok(m) => info("Connected to GitHub", vec![B::P("GitHub accepts this computer's SSH key.".into()), B::Weak(m)], false),
                    Err(e) => Popup { btns: vec![btn("ssh", "Back to SSH key", St::Pri), btn("", "Close", St::Norm)], ..info("GitHub did not accept the key", vec![
                        B::P("Add your public key to GitHub (Settings > SSH and GPG keys), then test again. If the key has a passphrase, add it to ssh-agent first (ssh-add).".into()), B::Pre(e.msg)], true) },
                }),
            }
        }
    }
    fn apply_snap(&mut self, s: Snap) {
        let t = &mut self.t;
        t.snap = s; t.lanes = layout(&t.snap.commits, &t.snap.head.oid, !t.snap.status.is_empty());
        let maxl = t.lanes.iter().map(|l| l.before.len().max(l.col + 1).max(l.outs.iter().map(|o| o + 1).max().unwrap_or(0))).max().unwrap_or(1).max(1);
        t.gw = maxl as f32 * LANE_W + 14.0;
        let known: HashSet<&str> = t.snap.refs.iter().map(|r| r.full.as_str()).collect();
        t.hidden.retain(|h| known.contains(h.as_str())); // a deleted branch no longer needs hiding
        if let Some(h) = self.t.sel.clone() { if self.commit_info(&h).is_none() { self.t.sel = None; } }
        self.reload_files();
        self.refresh_search();
        if let Some(c) = &self.t.cur { // keep the viewer open if the file is still where it was
            let st = &self.t.snap.status;
            // a file being edited stays open even with no changes left; a commit's file stays until the selection changes (select() closes it)
            let alive = match &c.src { Src::Unstaged => c.edit.is_some() || st.iter().any(|e| e.file == c.file && e.unstaged()), Src::Staged => st.iter().any(|e| e.file == c.file && e.staged()), Src::Commit(_) | Src::Pr(..) => true };
            if alive {
                let (f, s, u, tb) = (c.file.clone(), c.src.clone(), c.untracked, c.tab); let keep = if self.dirty() { self.t.cur.take().and_then(|c| c.edit) } else { None };
                let picks = self.t.cur.as_mut().map(|c| (std::mem::take(&mut c.diff), std::mem::take(&mut c.picked), c.anchor));
                self.open_file(f, s, u, Some(tb));
                if let (Some(k), Some(c)) = (keep, &mut self.t.cur) { c.edit = Some(k); } // never drop unsaved typing on a refresh
                if let (Some((d, p, a)), Some(c)) = (picks, &mut self.t.cur) { if c.diff == d { c.picked = p; c.anchor = a; } } // picked lines survive a refresh that changed nothing here
            } else { self.t.cur = None; }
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
    fn select(&mut self, h: Option<String>) { self.t.page = Page::Graph; self.t.sel = h; self.t.cur = None; self.reload_files(); }
    fn open_file(&mut self, file: String, src: Src, untracked: bool, tab: Option<Tab>) {
        let repo = &self.t.repo; let range = if let Src::Pr(a, b) = &src { Some(format!("{a}..{b}")) } else { None }; let hash = src.rev(); let of = range.as_deref().or(hash);
        let diff = diff_text(repo, &file, of, src == Src::Staged, untracked, 3); let text = file_text(repo, &file, hash);
        let (head, hunks) = parse_diff(&diff); let (rows, mut maxlen) = to_rows(&hunks, true);
        let full = to_rows(&parse_diff(&diff_text(repo, &file, of, src == Src::Staged, untracked, 1_000_000)).1, false).0; let pairs = to_pairs(&full);
        maxlen = maxlen.max(text.lines().map(|l| l.chars().count()).max().unwrap_or(0));
        // only the working copy is editable, and only real UTF-8 text: saving a lossy decode would corrupt the file
        let path = std::path::Path::new(repo).join(&file);
        let edit = (src == Src::Unstaged).then(|| std::fs::read(&path).ok()).flatten().filter(|b| b.len() <= 2 * 1024 * 1024 && !b.contains(&0))
            .and_then(|b| String::from_utf8(b).ok()).map(|t| { let crlf = t.contains("\r\n") && t.matches("\r\n").count() == t.matches('\n').count(); /* mixed endings stay as they are */ let t = if crlf { t.replace("\r\n", "\n") } else { t }; Edit { buf: t.clone(), saved: t, crlf } });
        self.t.cur = Some(Cur { file, src, untracked, tab: tab.unwrap_or(Tab::Diff), diff, text, head, hunks, rows, maxlen, full, pairs, edit, jump: None, at: None, off: 0.0, spans: HashMap::new(), picked: BTreeSet::new(), anchor: None });
        if let Some(c) = &mut self.t.cur { c.spans = spans(&c.full, &c.pairs); }
        if self.blame_on { self.spawn_blame(); }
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
            "login" => Popup { title: "Sign in needed".into(), err: false, input: None, kind: PK::Login(e.name.clone()),
                body: vec![B::P(e.msg.clone()), B::Weak("Git's credential helper asks for the login and keeps it. Then do this again.".into())], btns: vec![btn("go", "Sign in", St::Pri), btn("", "Cancel", St::Norm)] },
            "trackedignored" => Popup { title: "Already tracked".into(), err: false, input: None, kind: PK::Tracked(self.last_ignore.clone()),
                body: vec![B::P(format!("Added to .gitignore, but {} file(s) matching it are already committed, and git keeps tracking those:", e.files.len())),
                    B::Pre(e.files.iter().take(50).cloned().collect::<Vec<_>>().join("\n") + &if e.files.len() > 50 { format!("\n... and {} more", e.files.len() - 50) } else { String::new() }),
                    B::P("Stop tracking removes them from git (the files stay on your disk). Commit afterwards to remove them from the repository.".into())],
                btns: vec![btn("go", "Stop tracking", St::Pri), btn("", "Leave them tracked", St::Norm)] },
            _ => {
                let h = plain_hint(&e.msg); let mut body = vec![]; if !h.is_empty() { body.push(B::P(h.into())); } body.push(B::Pre(e.msg.clone()));
                let mut p = info("Git error", body, true);
                if ssh_trouble(&e.msg) { p.btns = vec![btn("ssh", "Set up SSH key", St::Pri), btn("", "Close", St::Norm)]; }
                p
            }
        };
        self.popup = Some(p);
    }
    // SSH key: show this computer's public key to add to GitHub, or create one
    fn ssh_popup(&mut self) {
        let (body, btns) = match public_key() {
            Some((file, key)) => (vec![B::P(format!("Your public key ({file} in {}):", ssh_dir().display())), B::Pre(key),
                B::P("Add it to GitHub under Settings > SSH and GPG keys, then test the connection. Remotes must use an SSH address, like git@github.com:owner/repo.git.".into())],
                vec![btn("copy", "Copy key", St::Pri), btn("github", "Open GitHub settings", St::Norm), btn("test", "Test connection", St::Norm), btn("", "Close", St::Norm)]),
            None => (vec![B::P(format!("No SSH key found in {}.", ssh_dir().display())),
                B::P("Create one, then add it to your GitHub account. The key has no passphrase, so anyone who can read your user folder can use it.".into())],
                vec![btn("create", "Create SSH key", St::Pri), btn("", "Close", St::Norm)]),
        };
        self.popup = Some(Popup { title: "SSH key".into(), err: false, body, input: None, btns, kind: PK::Ssh });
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
            (PK::Login(remote), "go") => self.spawn_prs(remote, true),
            (PK::Info, "ssh") => self.ssh_popup(),
            (PK::Ssh, "copy") => { if let Some((_, k)) = public_key() { self.ctx.copy_text(k); self.toast("Copied your public key".into(), false); } self.ssh_popup(); }
            (PK::Ssh, "github") => { open_in_browser("https://github.com/settings/ssh/new"); self.ssh_popup(); }
            (PK::Ssh, "create") => match create_key() { Ok(m) => { self.toast(m, false); self.ssh_popup(); } Err(e) => self.popup = Some(info("Could not create SSH key", vec![B::P(e.msg)], true)) },
            (PK::Ssh, "test") => {
                self.toast("Testing the connection to GitHub...".into(), false);
                let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                std::thread::spawn(move || { let _ = tx.send(Msg::SshTest(test_github())); ctx.request_repaint(); });
            }
            (PK::Unsaved(a), "save") => if self.save_file() { self.apply(*a) },
            (PK::Unsaved(a), "discard") => { if let Some(e) = self.t.cur.as_mut().and_then(|c| c.edit.as_mut()) { e.buf = e.saved.clone(); } self.apply(*a) }
            _ => {}
        }
    }

    fn apply(&mut self, a: Act) {
        // anything that would replace or close the file being edited asks first
        if self.dirty() && matches!(a, Act::CloseFile | Act::OpenFile(..) | Act::Select(_) | Act::Reveal(_) | Act::SearchStep(_) | Act::EditWorking | Act::PrOpen(_) | Act::PrNew(_)) {
            let f = self.t.cur.as_ref().map_or(String::new(), |c| c.file.clone());
            self.popup = Some(Popup { title: "Unsaved changes".into(), err: false, input: None, body: vec![B::P(format!("Save your changes to {f} before leaving it?"))],
                btns: vec![btn("save", "Save", St::Pri), btn("discard", "Discard changes", St::Danger), btn("", "Cancel", St::Norm)], kind: PK::Unsaved(Box::new(a)) });
            return;
        }
        match a {
            Act::DiffMode(m) => { self.dmode = m; if let Some(c) = &mut self.t.cur { c.tab = Tab::Diff; c.jump = Some(0); c.anchor = None; } } // anchor is a row of the old mode
            Act::Blame(on) => { self.blame_on = on; if on { if let Some(c) = &mut self.t.cur { c.tab = Tab::File; } self.spawn_blame(); } }
            Act::Wrap(on) => self.wrap = on,
            Act::History(on) => { self.hist_on = on; self.t.hist = None; if on { if let Some(c) = &self.t.cur { self.spawn_hist(c.file.clone()); } } }
            Act::EditWorking => if let Some(c) = &self.t.cur {
                let (f, u) = (c.file.clone(), self.t.snap.status.iter().any(|e| e.file == c.file && e.untracked()));
                self.open_file(f, Src::Unstaged, u, Some(Tab::File));
            },
            Act::Save => { self.save_file(); }
            Act::PrLoad(rm, sign_in) => self.spawn_prs(rm, sign_in),
            Act::PrClosed(rm, on) => { self.t.prs.insert(rm.clone(), PrList { closed: on, ..Default::default() }); self.spawn_prs(rm, false); }
            Act::PrOpen(pr) => {
                self.t.cur = None;
                if !matches!(&self.t.page, Page::Pr(p) if p.pr.num == pr.num && p.pr.forge == pr.forge) { self.t.page = Page::Pr(Box::new(PrPage { pr: *pr, loading: true, err: None, files: None, comments: None, checks: None, login: false, checked: Instant::now(), asking: false })); }
                self.spawn_pr();
            }
            Act::PrNew(remote) => {
                let branch = self.br(); self.t.cur = None; self.t.page = Page::NewPr;
                if self.t.form.remote == remote && self.t.form.branch == branch { return; } // back to a form already started
                let has = |b: &str| self.t.snap.refs.iter().any(|x| x.remote.as_deref() == Some(remote.as_str()) && x.short == b);
                let main = g(&self.t.repo, &["symbolic-ref", "--short", &format!("refs/remotes/{remote}/HEAD")]).ok().and_then(|s| s.trim().strip_prefix(&format!("{remote}/")).map(String::from));
                let target = main.or_else(|| ["main", "master"].into_iter().find(|b| has(b)).map(String::from)).unwrap_or_default();
                let title = self.commit_info(&self.t.snap.head.oid).map_or(String::new(), |c| c.0);
                self.t.form = PrForm { remote, branch, target, title, ..Default::default() };
            }
            Act::PrClose => self.t.page = Page::Graph,
            Act::LineNote(at) => if let Page::Pr(p) = &self.t.page { let to = self.on_line(&at).into_iter().filter_map(|c| c.thread).last(); self.t.note = Some(LineNote { pr: p.pr.clone(), at: Some(at), to, text: String::new() }); },
            Act::Reply(to) => if let Page::Pr(p) = &self.t.page { self.t.note = Some(LineNote { pr: p.pr.clone(), at: None, to: Some(to), text: String::new() }); },
            Act::Unreview(url, i) => { if let Some(v) = self.reviews.get_mut(&url) { v.remove(i); if v.is_empty() { self.reviews.remove(&url); } } self.save_reviews(); }
            Act::Browse(url) => open_in_browser(&url),
            Act::Select(h) => self.select(h),
            Act::OpenFile(f, s, u) => {
                // a file outside the history being shown (not one of its older paths) gets its own history
                if self.hist_on && !self.t.hist.as_ref().map_or(false, |(root, h)| *root == f || h.iter().any(|x| x.1 == f)) { self.t.hist = None; self.spawn_hist(f.clone()); }
                // a file from another commit (history, blame) also selects that commit in the graph, with its details on the right
                if let Src::Commit(h) = &s { if self.t.sel.as_deref() != Some(h.as_str()) {
                    self.t.scroll_to = self.t.snap.commits.iter().position(|c| c.hash == *h); self.t.sel = Some(h.clone()); self.reload_files();
                } }
                let t = self.t.cur.as_ref().map(|c| c.tab); self.open_file(f, s, u, t)
            }
            Act::Run(n, op) => { if let (Op::PrAct(pr, PrAct::Comment(_) | PrAct::Review(..)), None) = (&op, self.busy) { self.t.sent = Some(pr.clone()); }
                if let Op::Ignore { patterns, .. } = &op { self.last_ignore = patterns.clone(); } self.run(n, op) }
            Act::Popup(p) => self.popup = Some(p),
            Act::Name(k) => {
                let (title, text, val, go) = match &k {
                    NameKind::Branch(f) => ("New branch", format!("Create a branch from {} and switch to it.", f.as_ref().map(|f| if f.len() == 40 && f.chars().all(|c| c.is_ascii_hexdigit()) { f[..7].to_string() } else { f.clone() }).unwrap_or("HEAD".into())), String::new(), "Create branch"),
                    NameKind::Tag(h) => ("New tag", format!("Tag {} as:", &h[..h.len().min(7)]), String::new(), "Create tag"),
                    NameKind::Rename(o) => ("Rename branch", format!("New name for {o}:"), o.clone(), "Rename"),
                };
                self.popup = Some(Popup { title: title.into(), err: false, body: vec![B::P(text)], input: Some(val), btns: vec![btn("ok", go, St::Pri), btn("", "Cancel", St::Norm)], kind: PK::Name(k) });
            }
            // the system folder picker; it is modal, so blocking this frame until it closes is what the user expects
            Act::AskOpen => if let Some(d) = rfd::FileDialog::new().set_title("Open repository").pick_folder() { self.open_repo(d.to_string_lossy().into_owned()); },
            Act::AskPath => self.popup = Some(Popup { title: "Open repository".into(), err: false, body: vec![B::P("Path to a git repository:".into())], input: Some(String::new()), btns: vec![btn("ok", "Open", St::Pri), btn("", "Cancel", St::Norm)], kind: PK::OpenPath }),
            Act::Copy(t) => { self.ctx.copy_text(t.clone()); self.toast(format!("Copied: {t}"), false); }
            Act::Dir(k) => { if !self.t.collapsed.remove(&k) { self.t.collapsed.insert(k); } }
            Act::Sec(k) => { if !self.open_secs.remove(&k) { self.open_secs.insert(k); } }
            Act::Reveal(name) => {
                let hit = self.t.snap.commits.iter().position(|c| c.refs.iter().any(|r| r.replace("HEAD -> ", "").replace("tag: ", "") == name));
                match hit { Some(i) => { let h = self.t.snap.commits[i].hash.clone(); self.select(Some(h)); self.t.scroll_to = Some(i); }
                    None => self.popup = Some(info("Not loaded", vec![B::P("That branch tip is not among the commits shown (it may be hidden).".into())], false)) }
            }
            Act::Cleanup => self.spawn_cleanup(),
            Act::CloseFile => self.t.cur = None,
            Act::Tab(t) => { if let Some(c) = &mut self.t.cur { c.tab = t; } }
            Act::Patch { hunk, discard } => if let Some(c) = &self.t.cur {
                if discard && c.is_new() { return; } // a new file is deleted whole, never line by line
                let staged = c.src == Src::Staged;
                let rev = discard || staged; // discard takes the change back out; from the staged diff that means the index and the working copy
                let pick = |h: usize, r: &VRow| hunk.map_or_else(|| line_key(r).is_some_and(|k| c.picked.contains(&k)), |n| n == h);
                let Some(patch) = sub_patch(&c.head, &c.hunks, &c.rows, pick, rev) else { return };
                let op = Op::ApplyHunk { patch, reverse: rev, index: staged || !discard, worktree: discard };
                if discard {
                    let what = if hunk.is_some() { "this hunk".to_string() } else { format!("{} selected line(s)", c.picked.len()) };
                    let both = if staged { " They go from both the staged version and the working copy." } else { "" };
                    self.popup = Some(confirm("Discard changes?", vec![B::P(format!("Throw away {what} in {}?{both} This can't be undone.", c.file))], "Discard", "Discard", op));
                } else { self.run(if rev { "Unstage" } else { "Stage" }, op); }
            },
            Act::Unpick => if let Some(c) = &mut self.t.cur { c.picked.clear(); c.anchor = None; },
            Act::Pick(i, side, shift) => { let m = self.dmode; if let Some(c) = &mut self.t.cur {
                let hit = c.with_partners(c.keys_at(m, i, side)); if hit.is_empty() { return; }
                let on = !hit.iter().all(|k| c.picked.contains(k));
                let keys = match c.anchor { Some(a) if shift => c.with_partners((a.min(i)..=a.max(i)).flat_map(|j| c.keys_at(m, j, None)).collect()), _ => hit };
                for k in keys { if on { c.picked.insert(k); } else { c.picked.remove(&k); } }
                c.anchor = Some(i);
            } },
            Act::Reload => self.spawn_load(),
            Act::Terminal => { // embedded shell under the history; a second click (or the panel's ✕) closes it
                if self.term.is_some() { self.term = None; } else { self.term = ui::term::Term::start(&self.t.repo, &self.ctx); if self.term.is_none() { self.toast("Could not start the shell.".into(), true); } }
            }
            Act::OpenRepo(p) => self.open_repo(p),
            Act::NewTab => if self.busy.is_none() { self.new_tab() },
            Act::SwitchTab(i) => if self.busy.is_none() { self.switch_to(i); self.save_tabs(); self.spawn_load(); },
            Act::CloseTab(i) => if self.busy.is_none() { self.close_tab(i) },
            Act::ToggleHide(full) => { if !self.t.hidden.remove(&full) { self.t.hidden.insert(full); } self.spawn_load(); }
            Act::ShowAll => { self.t.hidden.clear(); self.spawn_load(); }
            Act::Undo => if self.busy.is_none() { if let Some(p) = self.t.undo.pop() { let now = self.t.pos(); self.t.redo.push(now); self.t.skip_record = true; self.run("Undo", Op::Restore { branch: p.branch, hash: p.hash }); } },
            Act::Redo => if self.busy.is_none() { if let Some(p) = self.t.redo.pop() { let now = self.t.pos(); self.t.undo.push(now); self.t.skip_record = true; self.run("Redo", Op::Restore { branch: p.branch, hash: p.hash }); } },
            Act::SearchOpen => { self.t.search.open = true; self.t.page = Page::Graph; }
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
            Act::AllFiles(b) => { self.t.all_files = b; self.reload_files(); }        }
    }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1400.0, 860.0]).with_title("GitMastardy"), ..Default::default() };
    eframe::run_native("GitMastardy", opts, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}
