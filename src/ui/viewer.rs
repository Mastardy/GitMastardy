use super::*;

const KW: &[&str] = &["fn","let","mut","pub","use","mod","struct","enum","impl","trait","match","if","else","for","while","loop","return","break","continue","const","static","async","await","move","where","as","in","self","Self","true","false","None","Some","Ok","Err","function","var","class","new","this","import","export","from","default","extends","try","catch","throw","switch","case","def","lambda","pass","with","yield","None","True","False","null","undefined","typeof","int","void","char","bool","string","namespace","using","public","private","protected","static","final","interface","type","package","func","go","defer","range","select"];
const BW: f32 = 300.0; // blame column
const MAP_W: f32 = 14.0; // change map strip at the right edge
const NUM_W: f32 = 58.0; // line-number gutter in File view
const SAVE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);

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

struct Pal { font: FontId, add: Color32, del: Color32, acc: Color32, gutter: Color32, text: Color32, hash: bool }
// '+' added, '-' removed, 'm' changed on both sides (split view)
fn kind_col(k: char, p: &Pal) -> Option<Color32> { match k { '+' => Some(p.add), '-' => Some(p.del), 'm' => Some(p.acc), _ => None } }
fn is_change(k: char) -> bool { matches!(k, '+' | '-' | 'm') }
// a tint and a 2px edge in the line's colour, so the change shows without relying on the tint alone
fn change_bg(p: &egui::Painter, rect: Rect, k: char, pal: &Pal) {
    let Some(c) = kind_col(k, pal) else { return };
    p.rect_filled(rect, 0.0, c.gamma_multiply(0.12)); p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())), 0.0, c);
}
fn code(p: &egui::Painter, x: f32, cy: f32, t: &str, base: Color32, pal: &Pal) {
    let g = p.layout_job(hl(t, pal.hash, &pal.font, base)); p.galley(Pos2::new(x, cy - g.size().y / 2.0), g, base);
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
    let cy = rect.center().y; let f = FontId::proportional(T_S);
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
            if icon_btn(ui, ic::BACK, "Back to the graph", true) { acts.push(Act::CloseFile); }
            let (dir, name) = match c.file.rfind('/') { Some(k) => (&c.file[..=k], &c.file[k + 1..]), None => ("", c.file.as_str()) };
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(RichText::new(dir).color(dim(text)));
            ui.label(RichText::new(name).font(strong(T_B)));
            if dirty { ui.label(RichText::new("  (unsaved)").size(T_S).color(accent)); }
            ui.spacing_mut().item_spacing.x = 8.0;
            match &c.src { Src::Commit(h) => { ui.add_space(8.0); ui.label(RichText::new(&h[..h.len().min(7)]).monospace().color(accent)); }
                Src::Staged => { ui.add_space(8.0); ui.label(RichText::new("staged").size(T_S).weak()); } _ => {} }
        });
        ui.add_space(4.0);
        let bar = ui.available_rect_before_wrap();
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            if editable {
                if ui.add_enabled(dirty, primary("Save", dirty, accent)).on_hover_text("Save the file (Ctrl+S)").on_disabled_hover_text("No unsaved changes. Type in File view to edit the working copy").clicked() { acts.push(Act::Save); }
            } else if on_disk && ui.button(RichText::new(format!("{}  Edit", ic::EDIT)).size(T_S)).on_hover_text("Open the file as it is on disk now, where you can change it").clicked() { acts.push(Act::EditWorking); }
            // File | Diff sits in the middle, but moves left before it would run under the right-hand group (its width from the last frame)
            let rw_id = ui.scope_id().with("viewer_right_w"); let rw: f32 = ui.data(|d| d.get_temp(rw_id)).unwrap_or(300.0);
            let room = (bar.center().x - 66.0).min(bar.right() - rw - 132.0 - 12.0) - ui.cursor().min.x; if room > 8.0 { ui.add_space(room); }
            match seg(ui, accent, &[(ic::LIST, "File", c.tab == Tab::File), (ic::RENAME, "Diff", c.tab == Tab::Diff)], false) { Some(0) => acts.push(Act::Tab(Tab::File)), Some(1) => acts.push(Act::Tab(Tab::Diff)), _ => {} }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { // first added is rightmost
                ui.add_space(8.0);
                let on = |m| c.tab == Tab::Diff && self.dmode == m;
                let modes = [(ic::HUNK, "Hunk: only the changed blocks", on(DMode::Hunk)), (ic::INLINE, "Inline: the whole file with the changes in place", on(DMode::Inline)), (ic::SPLIT, "Split: old and new side by side", on(DMode::Split))];
                let hit = ui.allocate_ui_with_layout(Vec2::new(90.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| seg(ui, accent, &modes, true)).inner;
                if let Some(i) = hit { acts.push(Act::DiffMode([DMode::Hunk, DMode::Inline, DMode::Split][i])); }
                ui.separator();
                let nav = c.tab == Tab::Diff && has_changes;
                if icon_btn(ui, ic::DOWN, "Next change", nav) { step = 1; }
                if icon_btn(ui, ic::UP, "Previous change", nav) { step = -1; }
                ui.separator();
                if ui.selectable_label(self.hist_on, RichText::new("History").size(T_S)).on_hover_text("Commits that changed this file").clicked() { acts.push(Act::History(!self.hist_on)); }
                let bl = self.blame_on && c.tab == Tab::File;
                if ui.selectable_label(bl, RichText::new("Blame").size(T_S)).on_hover_text("Who last changed each line").clicked() { acts.push(Act::Blame(!bl)); }
                let w = ui.min_rect().width(); ui.data_mut(|d| d.insert_temp(rw_id, w));
            });
        });
        if editable && ui.input_mut(|i| i.consume_shortcut(&SAVE)) { acts.push(Act::Save); }
        ui.add_space(6.0);
        { let r = ui.available_rect_before_wrap(); ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, LINE)); }
        if self.hist_on { self.hist_panel(ui, acts); }

        // ----- body -----
        let msz = ui.style().text_styles[&TextStyle::Monospace].size; let font = FontId::monospace(msz);
        let (rh, cw) = (msz + 7.0, msz * 0.6);
        let (dmode, blame_on) = (self.dmode, self.blame_on);
        let t = &mut self.t; let Some(c) = t.cur.as_mut() else { return };
        let pal = Pal { font: font.clone(), add: self.settings.add, del: self.settings.del, acc: accent, gutter: dim(text).gamma_multiply(0.7), text,
            hash: matches!(c.file.rsplit('.').next(), Some("py" | "sh" | "yml" | "yaml" | "toml" | "rb" | "mk" | "conf")) };
        let key = blame_key(c);
        let blame = if blame_on { t.blame.as_ref().filter(|(k, _)| *k == key).map(|(_, b)| b.as_slice()) } else { None };
        let gx = if blame_on { BW } else { 0.0 };
        ui.spacing_mut().item_spacing = Vec2::ZERO; // show_rows takes its row stride from this ui: the rows below are packed with no gap

        if c.tab == Tab::File {
            if let Some(e) = c.edit.as_mut() {
                let blame = blame.filter(|_| e.buf == e.saved); // blame describes the file on disk: hide it while there are unsaved edits
                let w = e.buf.split('\n').map(|l| l.chars().count()).max().unwrap_or(0) as f32 * cw + 40.0;
                egui::ScrollArea::both().id_salt("edit").auto_shrink([false, false]).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let x0 = ui.cursor().min.x; ui.add_space(gx + NUM_W);
                        let (f, hash, base) = (font.clone(), pal.hash, text);
                        let mut lay = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _w: f32| {
                            let mut job = egui::text::LayoutJob::default(); // no wrapping, so galley row n is line n
                            for (n, line) in buf.as_str().split('\n').enumerate() { if n > 0 { job.append("\n", 0.0, egui::TextFormat::simple(f.clone(), base)); } hl_into(&mut job, line, hash, &f, base); }
                            ui.painter().layout_job(job)
                        };
                        let min = Vec2::new(w.max(ui.available_width()), ui.available_height());
                        let out = egui::TextEdit::multiline(&mut e.buf).code_editor().font(font.clone()).frame(egui::Frame::new()).margin(egui::Margin::ZERO).desired_rows(1).min_size(min).lock_focus(true).layouter(&mut lay).show(ui);
                        let clip = ui.clip_rect();
                        for (i, row) in out.galley.rows.iter().enumerate() {
                            let r = row.rect().translate(out.galley_pos.to_vec2());
                            if r.bottom() < clip.top() || r.top() > clip.bottom() { continue; }
                            ui.painter().text(Pos2::new(x0 + gx + NUM_W - 10.0, r.center().y), Align2::RIGHT_CENTER, (i + 1).to_string(), font.clone(), pal.gutter);
                            if let Some(b) = blame { blame_cell(ui, Rect::from_min_size(Pos2::new(x0, r.top()), Vec2::new(BW, r.height())), b, i, &pal, acts); }
                        }
                    });
                });
            } else {
                let lines: Vec<&str> = c.text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
                let width = (gx + NUM_W + c.maxlen as f32 * cw + 40.0).max(ui.available_width());
                egui::ScrollArea::both().id_salt("file").auto_shrink([false, false]).show_rows(ui, rh, lines.len(), |ui, range| {
                    for i in range {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rh), Sense::hover());
                        if let Some(b) = blame { blame_cell(ui, Rect::from_min_size(rect.min, Vec2::new(BW, rh)), b, i, &pal, acts); }
                        let p = ui.painter();
                        p.text(Pos2::new(rect.left() + gx + NUM_W - 10.0, rect.center().y), Align2::RIGHT_CENTER, (i + 1).to_string(), font.clone(), pal.gutter);
                        code(p, rect.left() + gx + NUM_W, rect.center().y, lines[i], text, &pal);
                    }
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
        if step != 0 {
            let starts = (0..kinds.len()).filter(|&i| is_change(kinds[i]) && (i == 0 || !is_change(kinds[i - 1])));
            let from = c.at.unwrap_or((c.off / rh) as usize + 2);
            let hit = if step > 0 { starts.clone().find(|&s| s > from) } else { starts.filter(|&s| s < from).last() };
            if let Some(s) = hit { c.jump = Some(s.saturating_sub(2)); c.at = Some(s); }
        }
        let area = ui.available_rect_before_wrap();
        let mapped = dmode != DMode::Hunk;
        let content = if mapped { Rect::from_min_max(area.min, Pos2::new(area.right() - MAP_W, area.bottom())) } else { area };
        let jumped = c.jump.take();
        let can_hunk = matches!(c.src, Src::Unstaged | Src::Staged) && !c.untracked;
        let out = ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            let mut sa = if dmode == DMode::Split { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() }.id_salt(("diff", dmode as u8)).auto_shrink([false, false]);
            if let Some(j) = jumped { sa = sa.vertical_scroll_offset(j as f32 * rh); }
            if dmode == DMode::Split {
                sa.show_rows(ui, rh, c.pairs.len(), |ui, range| {
                    let w = ui.available_width(); let half = (w / 2.0).floor();
                    for i in range {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, rh), Sense::hover());
                        let (l, r) = c.pairs[i];
                        for (side, idx) in [(0, l), (1, r)] {
                            let sr = Rect::from_min_size(Pos2::new(rect.left() + side as f32 * half, rect.top()), Vec2::new(half, rh));
                            let p = ui.painter_at(sr);
                            let Some(VRow::Line { a, b, k, t }) = idx.map(|j| &c.full[j]) else { p.rect_filled(sr, 0.0, Color32::from_black_alpha(45)); continue };
                            change_bg(&p, sr, if l == r { ' ' } else { *k }, &pal);
                            p.text(Pos2::new(sr.left() + 44.0, sr.center().y), Align2::RIGHT_CENTER, if side == 0 { a } else { b }, font.clone(), pal.gutter);
                            code(&p, sr.left() + 54.0, sr.center().y, t, text, &pal);
                        }
                        ui.painter().line_segment([Pos2::new(rect.left() + half, rect.top()), Pos2::new(rect.left() + half, rect.bottom())], Stroke::new(1.0, Color32::from_white_alpha(14)));
                    }
                })
            } else {
                let rows = if dmode == DMode::Hunk { &c.rows } else { &c.full };
                let width = (130.0 + c.maxlen as f32 * cw).max(ui.available_width());
                sa.show_rows(ui, rh, rows.len(), |ui, range| {
                    for row in &rows[range] {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rh), Sense::hover());
                        match row {
                            VRow::Hunk(n) => {
                                ui.painter().rect_filled(rect, 0.0, WELL);
                                let mut x = rect.left() + 12.0;
                                ui.painter().text(Pos2::new(x, rect.center().y), Align2::LEFT_CENTER, &c.hunks[*n].h, font.clone(), dim(text));
                                x += c.hunks[*n].h.chars().count() as f32 * cw + 16.0;
                                if can_hunk {
                                    let label = if c.src == Src::Staged { "Unstage hunk" } else { "Stage hunk" };
                                    if ui.put(Rect::from_min_size(Pos2::new(x, rect.top() + 2.0), Vec2::new(96.0, rh - 4.0)), egui::Button::new(RichText::new(label).size(T_S)).small()).clicked() { acts.push(Act::Hunk(*n)); }
                                }
                            }
                            VRow::Line { a, b, k, t } => {
                                let p = ui.painter(); change_bg(p, rect, *k, &pal);
                                p.text(Pos2::new(rect.left() + 44.0, rect.center().y), Align2::RIGHT_CENTER, a, font.clone(), pal.gutter);
                                p.text(Pos2::new(rect.left() + 88.0, rect.center().y), Align2::RIGHT_CENTER, b, font.clone(), pal.gutter);
                                code(p, rect.left() + 98.0, rect.center().y, t, if *k == '\\' { pal.gutter } else { text }, &pal);
                            }
                        }
                    }
                })
            }
        }).inner;
        // remember where the view is; a scroll by the user forgets the last change jumped to
        let off = out.state.clamped_offset().y;
        if jumped.is_none() && (off - c.off).abs() > 0.5 { c.at = None; }
        c.off = off;
        if mapped {
            let view = (off / rh, (off + out.inner_rect.height()) / rh);
            if let Some(row) = change_map(ui, Rect::from_min_max(Pos2::new(area.right() - MAP_W, area.top()), area.max), &kinds, view, &pal) {
                c.jump = Some(row.saturating_sub((out.inner_rect.height() / rh / 2.0) as usize)); c.at = None; ui.ctx().request_repaint();
            }
        }
    }

    // commits that changed the file; picking one shows the file as it was in that commit
    fn hist_panel(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let Some(c) = &self.t.cur else { return };
        let text = ui.visuals().text_color(); let accent = self.settings.accent;
        let cur = if let Src::Commit(h) = &c.src { h.as_str() } else { "" };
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
    fn ymd() { assert_eq!(super::ymd(0), "1970-01-01"); assert_eq!(super::ymd(1_735_689_600), "2025-01-01"); assert_eq!(super::ymd(1_709_164_800), "2024-02-29"); }
}
