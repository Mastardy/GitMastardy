use super::*;

const KW: &[&str] = &["fn","let","mut","pub","use","mod","struct","enum","impl","trait","match","if","else","for","while","loop","return","break","continue","const","static","async","await","move","where","as","in","self","Self","true","false","None","Some","Ok","Err","function","var","class","new","this","import","export","from","default","extends","try","catch","throw","switch","case","def","lambda","pass","with","yield","None","True","False","null","undefined","typeof","int","void","char","bool","string","namespace","using","public","private","protected","static","final","interface","type","package","func","go","defer","range","select"];
const BW: f32 = 300.0; // blame column
const MAP_W: f32 = 14.0; // change map strip at the right edge
const NUM_W: f32 = 58.0; // line-number gutter in File view
const SAVE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);

// a changed line (or one side of a split row) that a click picks for a line-level stage/discard, shift-click a range
// `key`: the line can be picked (None: it only gets the menu); a picked line shows a ticked box in the gutter, unpicked ones show none
fn pick_cell(ui: &egui::Ui, p: &egui::Painter, rect: Rect, i: usize, side: Option<usize>, key: Option<&(char, String)>, c: &Cur, pal: &Pal, acts: &mut Vec<Act>) -> egui::Response {
    let r = ui.interact(rect, ui.scope_id().with(("pick", i, side)), Sense::click());
    let Some(key) = key else { return r };
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if r.clicked() { acts.push(Act::Pick(i, side, ui.input(|x| x.modifiers.shift))); }
    if c.picked.contains(key) {
        let b = Rect::from_min_size(Pos2::new(rect.left() + 3.0, rect.top() + (pal.rh - 11.0) / 2.0), Vec2::splat(11.0));
        p.rect_filled(b, 2.0, pal.acc);
        p.line_segment([Pos2::new(b.left() + 2.5, b.center().y), Pos2::new(b.left() + 4.5, b.bottom() - 3.0)], Stroke::new(1.5, INK));
        p.line_segment([Pos2::new(b.left() + 4.5, b.bottom() - 3.0), Pos2::new(b.right() - 2.5, b.top() + 3.0)], Stroke::new(1.5, INK));
    }
    r
}
// right-click on a changed line or a hunk header: act on the picked lines, the hunk under the pointer, or (new file) the whole file
fn diff_menu(ui: &mut egui::Ui, c: &Cur, hunk: Option<usize>, acts: &mut Vec<Act>) {
    let (n, new) = (c.picked.len(), c.is_new()); let s = if n == 1 { "" } else { "s" };
    let verb = if c.src == Src::Staged { "Unstage" } else { "Stage" };
    if n > 0 {
        if menu_item(ui, format!("{verb} {n} selected line{s}"), true, false) { acts.push(Act::Patch { hunk: None, discard: false }); }
        if !new && menu_item(ui, format!("Discard {n} selected line{s}..."), true, true) { acts.push(Act::Patch { hunk: None, discard: true }); }
        ui.separator();
    }
    if let Some(h) = hunk.filter(|_| !c.untracked) {
        if menu_item(ui, format!("{verb} hunk"), true, false) { acts.push(Act::Patch { hunk: Some(h), discard: false }); }
        if !new && menu_item(ui, "Discard hunk...", true, true) { acts.push(Act::Patch { hunk: Some(h), discard: true }); }
    }
    if n > 0 && menu_item(ui, "Clear selection", true, false) { acts.push(Act::Unpick); }
    if new {
        ui.separator();
        if menu_item(ui, "Delete file...", true, true) {
            let body = vec![B::P(format!("Delete {} from disk{}? This can't be undone.", c.file, if c.untracked { "" } else { " and from the staged changes" }))];
            acts.push(Act::Popup(confirm("Delete file?", body, "Delete", "Delete", Op::Discard { files: vec![c.file.clone()], staged: true })));
        }
    }
}
// tiny per-line highlighter (no language server needed). shortcut: block comments spanning lines are not tracked, upgrade to syntect if that matters
fn hl_into(job: &mut egui::text::LayoutJob, line: &str, hash: bool, font: &FontId, base: Color32) {
    let mut put = |s: &str, c: Color32| if !s.is_empty() { job.append(s, 0.0, egui::TextFormat::simple(font.clone(), c)); };
    let (kw, st, cm, nm, ty, fc) = (Color32::from_rgb(0xc7, 0x92, 0xb8), Color32::from_rgb(0xa8, 0xc4, 0x7a), Color32::from_rgb(0x7d, 0x77, 0x6c), Color32::from_rgb(0xe0, 0x91, 0x5a), Color32::from_rgb(0xe3, 0xc2, 0x7a), Color32::from_rgb(0x8f, 0xb3, 0xd9));
    let (b, mut i) = (line.as_bytes(), 0);
    while i < b.len() {
        let rest = &line[i..]; let c = b[i];
        if rest.starts_with("//") || (hash && c == b'#') { put(rest, cm); break; }
        if c == b'"' || c == b'`' || (c == b'\'' && rest[1..].find('\'').map_or(false, |e| e <= 4)) {
            let mut j = i + 1; while j < b.len() && (b[j] != c || b[j - 1] == b'\\') { j += 1; }
            let j = (j + 1).min(b.len()); put(&line[i..j], st); i = j;
        } else if c.is_ascii_digit() {
            let mut j = i; while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'.' || b[j] == b'_') { j += 1; }
            put(&line[i..j], nm); i = j;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let mut j = i; while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') { j += 1; }
            let w = &line[i..j];
            put(w, if KW.contains(&w) { kw } else if c.is_ascii_uppercase() { ty } else if line[j..].starts_with('(') { fc } else { base }); i = j;
        } else { let n = rest.chars().next().map_or(1, |ch| ch.len_utf8()); put(&rest[..n], base); i += n; }
    }
}
fn hl(line: &str, hash: bool, font: &FontId, base: Color32) -> egui::text::LayoutJob { let mut j = egui::text::LayoutJob::default(); hl_into(&mut j, line, hash, font, base); j }

// "2025-02-24" from unix seconds (the inverse of main's epoch())
fn ymd(t: i64) -> String {
    let z = t.div_euclid(86400) + 719468; let era = z.div_euclid(146097); let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153; let d = doy - (153 * mp + 2) / 5 + 1; let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

struct Pal { font: FontId, add: Color32, del: Color32, acc: Color32, gutter: Color32, text: Color32, hash: bool, rh: f32 } // rh: a one-line row
// '+' added, '-' removed, 'm' changed on both sides (split view)
fn kind_col(k: char, p: &Pal) -> Option<Color32> { match k { '+' => Some(p.add), '-' => Some(p.del), 'm' => Some(p.acc), _ => None } }
fn is_change(k: char) -> bool { matches!(k, '+' | '-' | 'm') }
// a tint and a 2px edge in the line's colour, so the change shows without relying on the tint alone
fn change_bg(p: &egui::Painter, rect: Rect, k: char, pal: &Pal) {
    let Some(c) = kind_col(k, pal) else { return };
    p.rect_filled(rect, 0.0, c.gamma_multiply(0.12)); p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())), 0.0, c);
}
// a stronger fill behind the chars [s, e) of `t` that changed, laid out as `code` lays them out (tabs 4 wide, wrapping every `cols`)
fn span_bg(p: &egui::Painter, x: f32, top: f32, t: &str, (s, e): (usize, usize), col: Color32, g: &Geo) {
    let mut c = 0;
    for (i, ch) in t.chars().enumerate() {
        let w = if ch == '\t' { 4 } else { 1 };
        if i >= s && i < e { let (row, cx) = if g.cols == usize::MAX { (0, c) } else { (c / g.cols, c % g.cols) };
            p.rect_filled(Rect::from_min_size(Pos2::new(x + cx as f32 * g.cw, top + (g.rh - g.lh) / 2.0 + row as f32 * g.lh), Vec2::new(w as f32 * g.cw, g.lh)), 0.0, col); }
        c += w;
    }
}
// one code line at the top of its row, wrapped every `cols` characters (tabs shown as 4 spaces, so the count matches `wraps`)
fn code(p: &egui::Painter, x: f32, top: f32, t: &str, base: Color32, pal: &Pal, g: &Geo) {
    let mut job = hl(&t.replace('\t', "    "), pal.hash, &pal.font, base);
    if g.cols < usize::MAX { job.wrap.max_width = (g.cols as f32 + 0.5) * g.cw; job.wrap.break_anywhere = true; }
    p.galley(Pos2::new(x, top + (g.rh - g.lh) / 2.0), p.layout_job(job), base);
}
// row geometry: `rh` one-line row, `lh` each extra wrapped line, `cw` character width, `cols` characters per line (usize::MAX: no wrapping)
#[derive(Clone, Copy)] struct Geo { rh: f32, lh: f32, cw: f32, cols: usize }
impl Geo {
    fn cols_for(&self, wrap: bool, width: f32) -> usize { if wrap { ((width / self.cw).floor() as usize).max(8) } else { usize::MAX } }
    // screen lines a code line takes. shortcut: counts chars, so wide (CJK) glyphs can under-count; fine for code
    fn lines(&self, t: &str, cols: usize) -> usize { let n: usize = t.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum(); n.max(1).div_ceil(cols.max(1)) }
    fn height(&self, lines: usize) -> f32 { self.rh + lines.saturating_sub(1) as f32 * self.lh }
}
// where each row starts, plus the total height as the last entry
fn tops(n: usize, h: impl Fn(usize) -> f32) -> Vec<f32> { let mut v = Vec::with_capacity(n + 1); let mut y = 0.0; v.push(y); for i in 0..n { y += h(i); v.push(y); } v }
fn row_at(tops: &[f32], y: f32) -> usize { tops.partition_point(|&t| t <= y).saturating_sub(1).min(tops.len().saturating_sub(2)) }
// rows of different heights in a scroll area; only the visible ones are drawn
fn show_rows_var(ui: &mut egui::Ui, sa: egui::ScrollArea, tops: &[f32], width: f32, mut row: impl FnMut(&mut egui::Ui, usize, Rect)) -> egui::scroll_area::ScrollAreaOutput<()> {
    sa.show_viewport(ui, |ui, vp| {
        let o = ui.cursor().min; let n = tops.len().saturating_sub(1);
        ui.allocate_exact_size(Vec2::new(width, tops[n]), Sense::hover());
        for i in row_at(tops, vp.min.y)..n { if tops[i] > vp.max.y { break; } row(ui, i, Rect::from_min_max(o + Vec2::new(0.0, tops[i]), o + Vec2::new(width, tops[i + 1]))); }
    })
}
// who last changed line i: a bar in the commit's colour on every line, avatar, message and date on the first line of each run; hover for the rest.
// Click opens the file as it was in that commit (and selects the commit in the graph)
fn blame_cell(ui: &egui::Ui, rect: Rect, b: &[Blame], i: usize, pal: &Pal, acts: &mut Vec<Act>) {
    let Some(x) = b.get(i) else { return };
    let unc = x.hash.bytes().all(|c| c == b'0');
    let p = ui.painter();
    if !unc {
        let r = ui.interact(rect, ui.scope_id().with(("blame", i)), Sense::click()).on_hover_cursor(HAND)
            .on_hover_text(format!("{}\n{} on {}, commit {}\nClick to see the file in this commit", x.summary, x.author, ymd(x.time), &x.hash[..x.hash.len().min(7)]));
        if r.hovered() { p.rect_filled(rect, 0.0, HOVER); }
        if r.clicked() { acts.push(Act::OpenFile(x.file.clone(), Src::Commit(x.hash.clone()), false)); }
    }
    p.rect_filled(Rect::from_min_max(Pos2::new(rect.right() - 3.0, rect.top()), rect.max), 0.0, name_color(&x.hash).gamma_multiply(0.8));
    if i > 0 && b[i - 1].hash == x.hash { return; }
    let cy = rect.top() + pal.rh / 2.0; let f = FontId::proportional(T_S); // on the first line of a wrapped row
    let (msg, date) = if unc { ("Not committed yet".to_string(), String::new()) } else { (x.summary.clone(), ymd(x.time)) };
    if !unc { avatar(p, Pos2::new(rect.left() + 16.0, cy), 8.0, &x.author, true); }
    let dg = p.layout_no_wrap(date, f.clone(), pal.gutter); let dx = rect.right() - 12.0 - dg.size().x;
    p.galley(Pos2::new(dx, cy - dg.size().y / 2.0), dg, pal.gutter);
    p.with_clip_rect(Rect::from_min_max(Pos2::new(rect.left() + 30.0, rect.top()), Pos2::new(dx - 8.0, rect.bottom())))
        .text(Pos2::new(rect.left() + 30.0, cy), Align2::LEFT_CENTER, msg, f, if unc { pal.gutter } else { pal.text });
}
// the whole diff in one strip: a tick per changed row and a box around what is on screen. Click or drag to go there; returns the row
fn change_map(ui: &egui::Ui, rect: Rect, kinds: &[char], view: (f32, f32), pal: &Pal) -> Option<usize> {
    let n = kinds.len().max(1) as f32; let p = ui.painter();
    p.rect_filled(rect, 0.0, WELL);
    let y = |i: f32| rect.top() + i / n * rect.height();
    for (i, k) in kinds.iter().enumerate() {
        if let Some(c) = kind_col(*k, pal) { let t = y(i as f32); p.rect_filled(Rect::from_min_max(Pos2::new(rect.left() + 3.0, t), Pos2::new(rect.right() - 3.0, y(i as f32 + 1.0).max(t + 2.0))), 0.0, c); }
    }
    p.rect_filled(Rect::from_x_y_ranges(rect.x_range(), y(view.0)..=y(view.1).max(y(view.0) + 4.0)), 2.0, Color32::from_white_alpha(22));
    let r = ui.interact(rect, ui.scope_id().with("changemap"), Sense::click_and_drag()).on_hover_cursor(HAND).on_hover_text("Changes in this file: click to go there");
    if r.clicked() || r.dragged() { r.interact_pointer_pos().map(|pp| (((pp.y - rect.top()) / rect.height()).clamp(0.0, 1.0) * (n - 1.0)) as usize) } else { None }
}

// a pull request's file: which lines can get a comment, and the comments already on them
struct Notes<'a> { from: &'a str, file: &'a str, lines: HashSet<(char, String)>, by: HashMap<&'a (char, String), Vec<&'a Comment>> }
// a line by the number a comment on it is kept under: the new one, or the old one if it was removed
fn note_key(r: &VRow) -> Option<(char, String)> { line_key(r).or_else(|| match r { VRow::Line { k: ' ', b, .. } => Some(('+', b.clone())), _ => None }) }
fn note_cell(ui: &egui::Ui, p: &egui::Painter, rect: Rect, id: (usize, usize), row: &VRow, n: &Notes, pal: &Pal, acts: &mut Vec<Act>) {
    let (Some(key), VRow::Line { a, b, .. }) = (note_key(row), row) else { return };
    let mut there: Vec<&Comment> = n.by.get(&key).into_iter().flatten().copied().collect();
    if key.0 == '+' && !a.is_empty() { there.extend(n.by.get(&('-', a.clone())).into_iter().flatten()); } // an unchanged line can be commented on from the old side
    let can = n.lines.contains(&key); if !can && there.is_empty() { return; }
    let r = ui.interact(rect, ui.scope_id().with(("note", id)), if can { Sense::click() } else { Sense::hover() });
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can, format!("Comment on line {}", key.1)));
    if !there.is_empty() || r.hovered() || r.has_focus() { p.text(Pos2::new(rect.left() + 10.0, rect.top() + pal.rh / 2.0), Align2::CENTER_CENTER, ic::CHAT, icon(13.0), if there.is_empty() { pal.gutter } else { pal.acc }); }
    let r = if can { r.on_hover_cursor(HAND) } else { r };
    let r = if there.is_empty() { r } else { r.on_hover_text(there.iter().map(|c| format!("{}: {}", c.author, c.body.trim())).collect::<Vec<_>>().join("\n\n")) };
    if r.clicked() { acts.push(Act::LineNote(LineAt { from: n.from.into(), file: n.file.into(), old: a.parse().ok(), new: b.parse().ok() })); }
}

impl App {
    // ----- center: file viewer (diff / whole file, blame, history, editing) -----
    pub(super) fn viewer(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let Some(c) = &self.t.cur else { return };
        let (accent, text) = (self.settings.accent, ui.visuals().text_color());
        let dirty = self.dirty(); let editable = c.edit.is_some();
        let on_disk = c.src != Src::Unstaged && std::path::Path::new(&self.t.repo).join(&c.file).is_file();
        let has_changes = !c.full.is_empty() || !c.rows.is_empty();
        let mut step = 0i32;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            if icon_btn(ui, ic::BACK, "Back", true) { acts.push(Act::CloseFile); }
            let (dir, name) = match c.file.rfind('/') { Some(k) => (&c.file[..=k], &c.file[k + 1..]), None => ("", c.file.as_str()) };
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(RichText::new(dir).color(dim(text)));
            ui.label(RichText::new(name).font(strong(T_B)));
            if dirty { ui.label(RichText::new("  (unsaved)").size(T_S).color(accent)); }
            ui.spacing_mut().item_spacing.x = 8.0;
            match &c.src { Src::Commit(h) | Src::Pr(_, h) => { ui.add_space(8.0); ui.label(RichText::new(&h[..h.len().min(7)]).monospace().color(accent)); }
                Src::Staged => { ui.add_space(8.0); ui.label(RichText::new("staged").size(T_S).weak()); } _ => {} }
        });
        ui.add_space(4.0);
        let bar = ui.available_rect_before_wrap();
        // the right-hand group (view modes, navigation, history, blame); its width is remembered from the last frame
        let rw_id = ui.scope_id().with("viewer_right_w"); let rw: f32 = ui.data(|d| d.get_temp(rw_id)).unwrap_or(300.0);
        let (dmode, hist_on, blame_on, wrap) = (self.dmode, self.hist_on, self.blame_on, self.wrap);
        let right = |ui: &mut egui::Ui, acts: &mut Vec<Act>, step: &mut i32| { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { // first added is rightmost
            ui.add_space(8.0);
            let on = |m| c.tab == Tab::Diff && dmode == m;
            let modes = [(ic::HUNK, "Hunk: only the changed blocks", on(DMode::Hunk)), (ic::INLINE, "Inline: the whole file with the changes in place", on(DMode::Inline)), (ic::SPLIT, "Split: old and new side by side", on(DMode::Split))];
            let hit = ui.allocate_ui_with_layout(Vec2::new(90.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| seg(ui, accent, &modes, true)).inner;
            if let Some(i) = hit { acts.push(Act::DiffMode([DMode::Hunk, DMode::Inline, DMode::Split][i])); }
            ui.add_space(6.0);
            if ui.allocate_ui_with_layout(Vec2::new(30.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| seg(ui, accent, &[(ic::WRAP, "Wrap long lines", wrap)], true)).inner.is_some() { acts.push(Act::Wrap(!wrap)); }
            ui.separator();
            let nav = c.tab == Tab::Diff && has_changes;
            if icon_btn(ui, ic::DOWN, "Next change", nav) { *step = 1; }
            if icon_btn(ui, ic::UP, "Previous change", nav) { *step = -1; }
            ui.separator();
            if ui.selectable_label(hist_on, RichText::new("History").size(T_S)).on_hover_text("Commits that changed this file").clicked() { acts.push(Act::History(!hist_on)); }
            let bl = blame_on && c.tab == Tab::File;
            if ui.selectable_label(bl, RichText::new("Blame").size(T_S)).on_hover_text("Who last changed each line").clicked() { acts.push(Act::Blame(!bl)); }
            let w = ui.min_rect().width(); ui.data_mut(|d| d.insert_temp(rw_id, w));
        }); };
        let fits = ui.horizontal(|ui| {
            ui.add_space(8.0);
            if editable {
                if ui.add_enabled(dirty, primary("Save", dirty, accent)).on_hover_text("Save the file (Ctrl+S)").on_disabled_hover_text("No unsaved changes. Type in File view to edit the working copy").clicked() { acts.push(Act::Save); }
            } else if on_disk && ui.button(RichText::new(format!("{}  Edit", ic::EDIT)).size(T_S)).on_hover_text("Open the file as it is on disk now, where you can change it").clicked() { acts.push(Act::EditWorking); }
            // File | Diff sits in the middle, but moves left before it would run under the right-hand group;
            // when even that is not enough room, the group drops to a row of its own below
            let room = (bar.center().x - 66.0).min(bar.right() - rw - 132.0 - 12.0) - ui.cursor().min.x; if room > 8.0 { ui.add_space(room); }
            match seg(ui, accent, &[(ic::LIST, "File", c.tab == Tab::File), (ic::RENAME, "Diff", c.tab == Tab::Diff)], false) { Some(0) => acts.push(Act::Tab(Tab::File)), Some(1) => acts.push(Act::Tab(Tab::Diff)), _ => {} }
            let fits = bar.right() - ui.cursor().min.x >= rw + 12.0;
            if fits { right(ui, acts, &mut step); }
            fits
        }).inner;
        if !fits { ui.add_space(4.0); ui.horizontal(|ui| right(ui, acts, &mut step)); }
        if editable && ui.input_mut(|i| i.consume_shortcut(&SAVE)) { acts.push(Act::Save); }
        ui.add_space(6.0);
        { let r = ui.available_rect_before_wrap(); ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, LINE)); }
        if self.hist_on { self.hist_panel(ui, acts); }

        // ----- body -----
        let msz = ui.style().text_styles[&TextStyle::Monospace].size; let font = FontId::monospace(msz);
        let (lh, cw) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, 'M')));
        let geo = Geo { rh: lh + 7.0, lh, cw, cols: usize::MAX };
        let rh = geo.rh;
        let (dmode, blame_on, wrap) = (self.dmode, self.blame_on, self.wrap);
        let on_lines = if matches!(c.src, Src::Pr(..)) { self.line_comments() } else { vec![] };
        let t = &mut self.t; let Some(c) = t.cur.as_mut() else { return };
        let pal = Pal { font: font.clone(), add: self.settings.add, del: self.settings.del, acc: accent, gutter: dim(text).gamma_multiply(0.7), text, rh,
            hash: matches!(c.file.rsplit('.').next(), Some("py" | "sh" | "yml" | "yaml" | "toml" | "rb" | "mk" | "conf")) };
        let key = blame_key(c);
        let blame = if blame_on { t.blame.as_ref().filter(|(k, _)| *k == key).map(|(_, b)| b.as_slice()) } else { None };
        let gx = if blame_on { BW } else { 0.0 };
        ui.spacing_mut().item_spacing = Vec2::ZERO; // rows are packed with no gap
        let scroll = |salt: &str| if wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() }.id_salt(salt.to_string()).auto_shrink([false, false]);

        if c.tab == Tab::File {
            if let Some(e) = c.edit.as_mut() {
                let blame = blame.filter(|_| e.buf == e.saved); // blame describes the file on disk: hide it while there are unsaved edits
                let w = e.buf.split('\n').map(|l| l.chars().count()).max().unwrap_or(0) as f32 * cw + 40.0;
                scroll("edit").show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let x0 = ui.cursor().min.x; ui.add_space(gx + NUM_W);
                        let (f, hash, base) = (font.clone(), pal.hash, text);
                        let mut lay = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_w: f32| {
                            let mut job = egui::text::LayoutJob::default();
                            for (n, line) in buf.as_str().split('\n').enumerate() { if n > 0 { job.append("\n", 0.0, egui::TextFormat::simple(f.clone(), base)); } hl_into(&mut job, line, hash, &f, base); }
                            if wrap { job.wrap.max_width = wrap_w; job.wrap.break_anywhere = true; }
                            ui.painter().layout_job(job)
                        };
                        let min = Vec2::new(if wrap { ui.available_width() } else { w.max(ui.available_width()) }, ui.available_height());
                        let out = egui::TextEdit::multiline(&mut e.buf).code_editor().font(font.clone()).frame(egui::Frame::new()).margin(egui::Margin::ZERO).desired_rows(1).min_size(min).lock_focus(true).layouter(&mut lay).show(ui);
                        // a wrapped line takes several galley rows: number it on its first row, and give its blame cell all of them
                        let clip = ui.clip_rect(); let (mut ln, mut top) = (0usize, None::<f32>);
                        let n_rows = out.galley.rows.len();
                        for (k, row) in out.galley.rows.iter().enumerate() {
                            let r = row.rect().translate(out.galley_pos.to_vec2());
                            let first = top.is_none(); let top_y = *top.get_or_insert(r.top());
                            if first && r.bottom() >= clip.top() && r.top() <= clip.bottom() {
                                ui.painter().text(Pos2::new(x0 + gx + NUM_W - 10.0, r.center().y), Align2::RIGHT_CENTER, (ln + 1).to_string(), font.clone(), pal.gutter);
                            }
                            if row.ends_with_newline || k + 1 == n_rows {
                                if let Some(b) = blame { if r.bottom() >= clip.top() && top_y <= clip.bottom() {
                                    blame_cell(ui, Rect::from_min_max(Pos2::new(x0, top_y), Pos2::new(x0 + BW, r.bottom())), b, ln, &pal, acts);
                                } }
                                ln += 1; top = None;
                            }
                        }
                    });
                });
            } else {
                let lines: Vec<&str> = c.text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
                let avail = ui.available_width();
                let g = Geo { cols: geo.cols_for(wrap, avail - gx - NUM_W - 16.0), ..geo };
                let tp = tops(lines.len(), |i| g.height(g.lines(lines[i], g.cols)));
                let width = if wrap { avail } else { (gx + NUM_W + c.maxlen as f32 * cw + 40.0).max(avail) };
                show_rows_var(ui, scroll("file"), &tp, width, |ui, i, rect| {
                    if let Some(b) = blame { blame_cell(ui, Rect::from_min_size(rect.min, Vec2::new(BW, rect.height())), b, i, &pal, acts); }
                    let p = ui.painter();
                    p.text(Pos2::new(rect.left() + gx + NUM_W - 10.0, rect.top() + rh / 2.0), Align2::RIGHT_CENTER, (i + 1).to_string(), font.clone(), pal.gutter);
                    code(p, rect.left() + gx + NUM_W, rect.top(), lines[i], text, &pal, &g);
                });
            }
            return;
        }
        if c.hunks.is_empty() {
            ui.add_space(12.0);
            ui.horizontal(|ui| { ui.add_space(12.0); ui.label(RichText::new(if c.diff.trim().is_empty() { "No changes in this file" } else { c.diff.trim() }).weak()); });
            return;
        }
        // what each row of the current mode is, for the change map and the previous/next buttons
        let kinds: Vec<char> = match dmode {
            DMode::Split => c.pairs.iter().map(|(l, r)| match (l, r) { (Some(a), Some(b)) if a == b => ' ', (Some(_), Some(_)) => 'm', (None, _) => '+', _ => '-' }).collect(),
            _ => (if dmode == DMode::Hunk { &c.rows } else { &c.full }).iter().map(|r| match r { VRow::Line { k, .. } => *k, _ => ' ' }).collect(),
        };
        let area = ui.available_rect_before_wrap();
        let mapped = dmode != DMode::Hunk;
        let content = if mapped { Rect::from_min_max(area.min, Pos2::new(area.right() - MAP_W, area.bottom())) } else { area };
        // where every row starts, now that wrapped rows are taller: jumps, the change map and the scroll position all go through this
        // where the split view's divider sits, as a share of the width; dragged below
        let ratio_id = egui::Id::unique("diff_split_ratio");
        let ratio: f32 = ui.data(|d| d.get_temp(ratio_id)).unwrap_or(0.5);
        let gr = Geo { cols: geo.cols_for(wrap, ((content.width() - 12.0) * (1.0 - ratio)).floor() - 54.0 - 8.0), ..geo };
        let (g, tp) = if dmode == DMode::Split {
            let cols = geo.cols_for(wrap, ((content.width() - 12.0) * ratio).floor() - 54.0 - 8.0);
            let side = |j: Option<usize>, cols| match j.map(|j| &c.full[j]) { Some(VRow::Line { t, .. }) => geo.lines(t, cols), _ => 1 };
            (Geo { cols, ..geo }, tops(c.pairs.len(), |i| geo.height(side(c.pairs[i].0, cols).max(side(c.pairs[i].1, gr.cols)))))
        } else {
            let rows = if dmode == DMode::Hunk { &c.rows } else { &c.full };
            let cols = geo.cols_for(wrap, content.width() - 98.0 - 16.0);
            (Geo { cols, ..geo }, tops(rows.len(), |i| match &rows[i] { VRow::Line { t, .. } => geo.height(geo.lines(t, cols)), _ => rh }))
        };
        if step != 0 {
            let starts = (0..kinds.len()).filter(|&i| is_change(kinds[i]) && (i == 0 || !is_change(kinds[i - 1])));
            let from = c.at.unwrap_or(row_at(&tp, c.off) + 2);
            let hit = if step > 0 { starts.clone().find(|&s| s > from) } else { starts.filter(|&s| s < from).last() };
            if let Some(s) = hit { c.jump = Some(s.saturating_sub(2)); c.at = Some(s); }
        }
        let jumped = c.jump.take();
        let menu = matches!(c.src, Src::Unstaged | Src::Staged); let can_hunk = menu && !c.untracked; // untracked: no line picking, the menu only deletes
        // the servers only take comments on lines shown in the diff, and only on the version the page is at
        let notes = match (&c.src, &t.page) { (Src::Pr(from, head), Page::Pr(p)) if p.pr.head == *head => {
            let mut by: HashMap<&(char, String), Vec<&Comment>> = HashMap::new();
            for cm in &on_lines { if let Some((f, l)) = &cm.on && *f == c.file { by.entry(l).or_default().push(cm); } }
            Some(Notes { from, file: &c.file, lines: c.rows.iter().filter_map(note_key).collect(), by })
        } _ => None };
        let out = ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            let mut sa = if dmode == DMode::Split || wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() }.id_salt(("diff", dmode as u8)).auto_shrink([false, false]);
            if let Some(j) = jumped { sa = sa.vertical_scroll_offset(tp[j.min(tp.len() - 1)]); }
            if dmode == DMode::Split {
                show_rows_var(ui, sa, &tp, content.width(), |ui, i, rect| {
                    let half = (rect.width() * ratio).floor();
                    let (l, r) = c.pairs[i];
                    for (side, idx) in [(0, l), (1, r)] {
                        let sr = if side == 0 { Rect::from_min_size(rect.min, Vec2::new(half, rect.height())) } else { Rect::from_min_max(Pos2::new(rect.left() + half, rect.top()), rect.max) };
                        let p = ui.painter_at(sr);
                        let Some(VRow::Line { a, b, k, t }) = idx.map(|j| &c.full[j]) else { p.rect_filled(sr, 0.0, Color32::from_black_alpha(45)); continue };
                        change_bg(&p, sr, if l == r { ' ' } else { *k }, &pal);
                        if menu && l != r { let key = line_key(&c.full[idx.unwrap_or(0)]);
                            pick_cell(ui, &p, sr, i, Some(side), key.as_ref().filter(|_| can_hunk), c, &pal, acts).context_menu(|ui| diff_menu(ui, c, key.as_ref().and_then(|k| c.hunk_of(k)), acts)); }
                        if let Some(n) = notes.as_ref().filter(|_| side == 1 || l != r) { note_cell(ui, &p, sr, (i, side), &c.full[idx.unwrap_or(0)], n, &pal, acts); }
                        p.text(Pos2::new(sr.left() + 44.0, sr.top() + rh / 2.0), Align2::RIGHT_CENTER, if side == 0 { a } else { b }, font.clone(), pal.gutter);
                        let gs = if side == 0 { &g } else { &gr };
                        if let (Some(sp), Some(col)) = (line_key(&c.full[idx.unwrap_or(0)]).and_then(|k| c.spans.get(&k)), kind_col(*k, &pal)) { span_bg(&p, sr.left() + 54.0, sr.top(), t, *sp, col.gamma_multiply(0.35), gs); }
                        code(&p, sr.left() + 54.0, sr.top(), t, text, &pal, gs);
                    }
                })
            } else {
                let rows = if dmode == DMode::Hunk { &c.rows } else { &c.full };
                let width = if wrap { content.width() } else { (130.0 + c.maxlen as f32 * cw).max(content.width()) };
                show_rows_var(ui, sa, &tp, width, |ui, i, rect| match &rows[i] {
                    VRow::Hunk(n) => {
                        ui.painter().rect_filled(rect, 0.0, WELL);
                        let x = rect.left() + 12.0;
                        ui.painter().text(Pos2::new(x, rect.center().y), Align2::LEFT_CENTER, &c.hunks[*n].h, font.clone(), dim(text));
                        if menu { ui.interact(rect, ui.scope_id().with(("hunk", *n)), Sense::click()).context_menu(|ui| diff_menu(ui, c, Some(*n), acts)); }
                    }
                    VRow::Line { a, b, k, t } => {
                        let p = ui.painter(); change_bg(p, rect, *k, &pal);
                        if menu && let Some(key) = line_key(&rows[i]) {
                            pick_cell(ui, p, rect, i, None, Some(&key).filter(|_| can_hunk), c, &pal, acts).context_menu(|ui| diff_menu(ui, c, c.hunk_of(&key), acts));
                        }
                        if let Some(n) = &notes { note_cell(ui, p, rect, (i, 0), &rows[i], n, &pal, acts); }
                        let ny = rect.top() + rh / 2.0;
                        p.text(Pos2::new(rect.left() + 44.0, ny), Align2::RIGHT_CENTER, a, font.clone(), pal.gutter);
                        p.text(Pos2::new(rect.left() + 88.0, ny), Align2::RIGHT_CENTER, b, font.clone(), pal.gutter);
                        if let (Some(sp), Some(col)) = (line_key(&rows[i]).and_then(|k| c.spans.get(&k)), kind_col(*k, &pal)) { span_bg(p, rect.left() + 98.0, rect.top(), t, *sp, col.gamma_multiply(0.35), &g); }
                        code(p, rect.left() + 98.0, rect.top(), t, if *k == '\\' { pal.gutter } else { text }, &pal, &g);
                    }
                })
            }
        }).inner;
        if dmode == DMode::Split { // one divider over the whole view, drawn after the rows so it sits on top and takes the drag
            let x = out.inner_rect.left() + (content.width() * ratio).floor();
            let hr = ui.interact(Rect::from_min_max(Pos2::new(x - 4.0, content.top()), Pos2::new(x + 4.0, out.inner_rect.bottom())), ratio_id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            let mut nr = ratio;
            let lim = (200.0 / content.width()).min(0.5); // each side keeps 200 px, or wrapped code turns into a thin column
            if hr.dragged() { nr = (ratio + hr.drag_delta().x / content.width()).clamp(lim, 1.0 - lim); }
            if hr.double_clicked() { nr = 0.5; }
            if nr != ratio { ui.data_mut(|d| d.insert_temp(ratio_id, nr)); }
            let hot = hr.hovered() || hr.dragged();
            let col = if hot { self.settings.accent } else { Color32::from_white_alpha(14) };
            ui.painter().line_segment([Pos2::new(x, content.top()), Pos2::new(x, out.inner_rect.bottom())], Stroke::new(if hot { 2.0 } else { 1.0 }, col));
        }
        // remember where the view is; a scroll by the user forgets the last change jumped to
        let off = out.state.clamped_offset().y;
        if jumped.is_none() && (off - c.off).abs() > 0.5 { c.at = None; }
        c.off = off;
        if mapped {
            let h = out.inner_rect.height();
            let view = (row_at(&tp, off) as f32, row_at(&tp, off + h) as f32 + 1.0);
            if let Some(row) = change_map(ui, Rect::from_min_max(Pos2::new(area.right() - MAP_W, area.top()), area.max), &kinds, view, &pal) {
                c.jump = Some(row_at(&tp, (tp[row] - h / 2.0).max(0.0))); c.at = None; ui.ctx().request_repaint();
            }
        }
    }

    // commits that changed the file; picking one shows the file as it was in that commit
    fn hist_panel(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let Some(c) = &self.t.cur else { return };
        let text = ui.visuals().text_color(); let accent = self.settings.accent;
        let cur = c.src.rev().unwrap_or("");
        egui::Panel::left("file_history").frame(egui::Frame::new().fill(self.settings.panel)).resizable(true).default_size(300.0).min_size(220.0).max_size(520.0).show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| { ui.add_space(10.0); ui.label(RichText::new("File history").font(disp(T_B))); });
            ui.add_space(6.0);
            match &self.t.hist {
                None => { ui.horizontal(|ui| { ui.add_space(10.0); ui.spinner(); ui.label(RichText::new("Loading history").size(T_S).weak()); }); }
                Some((_, h)) if h.is_empty() => { ui.horizontal(|ui| { ui.add_space(10.0); ui.label(RichText::new("No commit has changed this file yet. Commit it to start its history.").size(T_S).weak()); }); }
                Some((_, h)) => {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 48.0, h.len(), |ui, range| {
                        for (cm, path) in &h[range] {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), Sense::click()); let resp = resp.on_hover_cursor(HAND);
                            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, cm.hash == cur, &cm.subject));
                            let p = ui.painter_at(rect);
                            if cm.hash == cur { p.rect_filled(rect, 0.0, accent.gamma_multiply(0.18)); p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), 0.0, accent); }
                            else if resp.hovered() { p.rect_filled(rect, 0.0, HOVER); }
                            avatar(&p, Pos2::new(rect.left() + 24.0, rect.center().y), 12.0, &cm.author, true);
                            let hx = rect.right() - 10.0;
                            p.text(Pos2::new(hx, rect.top() + 15.0), Align2::RIGHT_CENTER, &cm.hash[..cm.hash.len().min(7)], FontId::monospace(T_S), dim(text));
                            let tx = rect.left() + 46.0;
                            p.with_clip_rect(Rect::from_min_max(Pos2::new(tx, rect.top()), Pos2::new(hx - 60.0, rect.bottom()))).text(Pos2::new(tx, rect.top() + 15.0), Align2::LEFT_CENTER, &cm.subject, FontId::proportional(T_B), text);
                            p.text(Pos2::new(tx, rect.top() + 33.0), Align2::LEFT_CENTER, format!("{} by {}", ago(&cm.date), cm.author), FontId::proportional(T_S), dim(text));
                            if resp.clicked() { acts.push(Act::OpenFile(path.clone(), Src::Commit(cm.hash.clone()), false)); }
                        }
                    });
                }
            }
        });
    }
}

#[cfg(test)]
mod date_tests {
    #[test]
    fn wrapped_rows() {
        let g = super::Geo { rh: 20.0, lh: 14.0, cw: 7.0, cols: 10 };
        assert_eq!((g.lines("", 10), g.lines("0123456789", 10), g.lines("0123456789a", 10), g.lines("\tab", 4)), (1, 1, 2, 2));
        assert_eq!(g.lines(&"x".repeat(500), usize::MAX), 1); // not wrapping
        let tp = super::tops(3, |i| g.height(i + 1)); // 1, 2 and 3 screen lines
        assert_eq!(tp, vec![0.0, 20.0, 54.0, 102.0]);
        assert_eq!((super::row_at(&tp, 0.0), super::row_at(&tp, 19.9), super::row_at(&tp, 20.0), super::row_at(&tp, 101.0), super::row_at(&tp, 500.0)), (0, 0, 1, 2, 2));
    }
    #[test]
    fn ymd() { assert_eq!(super::ymd(0), "1970-01-01"); assert_eq!(super::ymd(1_735_689_600), "2025-01-01"); assert_eq!(super::ymd(1_709_164_800), "2024-02-29"); }
}
