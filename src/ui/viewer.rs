use super::*;

const KW: &[&str] = &["fn","let","mut","pub","use","mod","struct","enum","impl","trait","match","if","else","for","while","loop","return","break","continue","const","static","async","await","move","where","as","in","self","Self","true","false","None","Some","Ok","Err","function","var","class","new","this","import","export","from","default","extends","try","catch","throw","switch","case","def","lambda","pass","with","yield","None","True","False","null","undefined","typeof","int","void","char","bool","string","namespace","using","public","private","protected","static","final","interface","type","package","func","go","defer","range","select"];
// tiny per-line highlighter (no language server needed). shortcut: block comments spanning lines are not tracked, upgrade to syntect if that matters
fn hl(line: &str, hash: bool, font: &FontId, base: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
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
    job
}

impl App {
    // ----- center: file viewer (diff / whole file) -----
    pub(super) fn viewer(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let Some(c) = &self.t.cur else { return };
        let (add, del, accent) = (self.settings.add, self.settings.del, self.settings.accent);
        let text = ui.visuals().text_color();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            if icon_btn(ui, ic::BACK, "Back to the graph", true) { acts.push(Act::CloseFile); }
            let (dir, name) = match c.file.rfind('/') { Some(k) => (&c.file[..=k], &c.file[k + 1..]), None => ("", c.file.as_str()) };
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(RichText::new(dir).color(dim(text)));
            ui.label(RichText::new(name).font(strong(T_B)));
            ui.spacing_mut().item_spacing.x = 8.0;
            match &c.src { Src::Commit(h) => { ui.add_space(8.0); ui.label(RichText::new(&h[..h.len().min(7)]).monospace().color(accent)); }
                Src::Staged => { ui.add_space(8.0); ui.label(RichText::new("staged").size(T_S).weak()); } _ => {} }
            ui.add_space((ui.available_width() - 2.0 * 66.0 - 8.0).max(8.0)); // push the toggle to the right edge, left to right so Diff stays first
            match seg(ui, accent, &[(ic::RENAME, "Diff", c.tab == Tab::Diff), (ic::LIST, "File", c.tab == Tab::File)]) { Some(0) => acts.push(Act::Tab(Tab::Diff)), Some(1) => acts.push(Act::Tab(Tab::File)), _ => {} }
        });
        ui.add_space(6.0);
        { let r = ui.available_rect_before_wrap(); ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, LINE)); }
        let msz = ui.style().text_styles[&TextStyle::Monospace].size; let font = FontId::monospace(msz);
        let (rh, cw) = (msz + 7.0, msz * 0.6);
        let gutter = dim(text).gamma_multiply(0.7);
        let width = (130.0 + c.maxlen as f32 * cw).max(ui.available_width());
        let can_hunk = matches!(c.src, Src::Unstaged | Src::Staged) && !c.untracked;
        let text = ui.visuals().text_color();
        let hash = matches!(c.file.rsplit('.').next(), Some("py" | "sh" | "yml" | "yaml" | "toml" | "rb" | "mk" | "conf"));
        if c.tab == Tab::File {
            let lines: Vec<&str> = c.text.split('\n').collect();
            egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, rh, lines.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for i in range {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rh), Sense::hover()); let p = ui.painter();
                    p.text(Pos2::new(rect.left() + 48.0, rect.center().y), Align2::RIGHT_CENTER, (i + 1).to_string(), font.clone(), gutter);
                    let g = p.layout_job(hl(lines[i], hash, &font, text)); p.galley(Pos2::new(rect.left() + 58.0, rect.center().y - g.size().y / 2.0), g, text);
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
                            let bg = match k { '+' => Some(add.gamma_multiply(0.12)), '-' => Some(del.gamma_multiply(0.12)), _ => None };
                            let p = ui.painter(); if let Some(bg) = bg { p.rect_filled(rect, 0.0, bg); }
                            // a 2px edge in the line's colour, and +/- in the gutter, so the change is visible without relying on the tint
                            if let Some(c) = match k { '+' => Some(add), '-' => Some(del), _ => None } { p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(2.0, rh)), 0.0, c); }
                            p.text(Pos2::new(rect.left() + 44.0, rect.center().y), Align2::RIGHT_CENTER, a, font.clone(), gutter);
                            p.text(Pos2::new(rect.left() + 88.0, rect.center().y), Align2::RIGHT_CENTER, b, font.clone(), gutter);
                            let g = p.layout_job(hl(t, hash, &font, if *k == '\\' { gutter } else { text })); p.galley(Pos2::new(rect.left() + 98.0, rect.center().y - g.size().y / 2.0), g, text);
                        }
                    }
                }
            });
        }
    }
}
