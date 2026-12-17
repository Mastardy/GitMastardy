// Centre: history graph (ref pills | lanes | message), tinted per branch colour.
use super::*;

const HEAD_H: f32 = 28.0;

// dotted circle: the "working changes" node
fn dotted_circle(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let n = 16;
    for i in (0..n).step_by(2) {
        let (a, b) = (i as f32 / n as f32 * std::f32::consts::TAU, (i + 1) as f32 / n as f32 * std::f32::consts::TAU);
        p.line_segment([c + Vec2::angled(a) * r, c + Vec2::angled(b) * r], Stroke::new(2.0, col));
    }
}

impl App {
    fn ref_width(w: f32) -> f32 { (w * 0.26).clamp(170.0, 340.0) }

    pub(super) fn graph(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let row_h = self.settings.row;
        if self.t.search.open {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label("🔍");
                let r = ui.add(egui::TextEdit::singleline(&mut self.t.search.text).hint_text("Search message, author, hash, branch").desired_width(340.0));
                r.request_focus();
                if r.changed() { self.t.search.idx = 0; acts.push(Act::SearchStep(0)); }
                let (shift, esc) = ui.input(|i| (i.modifiers.shift, i.key_pressed(egui::Key::Escape)));
                if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { acts.push(Act::SearchStep(if shift { -1 } else { 1 })); }
                let n = self.t.search.matches.len();
                ui.label(RichText::new(if self.t.search.text.is_empty() { String::new() } else if n == 0 { "no matches".into() } else { format!("{}/{}", self.t.search.idx + 1, n) }).weak());
                if ui.small_button("↑").on_hover_text("Previous (Shift+Enter)").clicked() { acts.push(Act::SearchStep(-1)); }
                if ui.small_button("↓").on_hover_text("Next (Enter)").clicked() { acts.push(Act::SearchStep(1)); }
                if ui.small_button("✕").clicked() || esc { acts.push(Act::SearchClose); }
            });
            ui.add_space(2.0);
        }
        if self.t.snap.commits.is_empty() && !self.t.snap.error.is_empty() { ui.label(RichText::new(&self.t.snap.error).color(DANGER)); }
        ui.spacing_mut().item_spacing.y = 0.0;
        // column headers
        let w = ui.available_width(); let refw = Self::ref_width(w);
        let (hr, _) = ui.allocate_exact_size(Vec2::new(w, HEAD_H), Sense::hover());
        let ph = ui.painter_at(hr); ph.rect_filled(hr, 0.0, shade(self.settings.bg, 0.86));
        let hc = Color32::from_white_alpha(110); let hf = FontId::proportional(12.0);
        ph.text(Pos2::new(hr.left() + 14.0, hr.center().y), Align2::LEFT_CENTER, "BRANCH / TAG", hf.clone(), hc);
        ph.text(Pos2::new(hr.left() + refw + 8.0, hr.center().y), Align2::LEFT_CENTER, "GRAPH", hf.clone(), hc);
        ph.text(Pos2::new(hr.left() + refw + self.t.gw + 14.0, hr.center().y), Align2::LEFT_CENTER, "COMMIT MESSAGE", hf, hc);
        if !self.t.snap.status.is_empty() { self.wip_row(ui, acts); }
        let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(i) = self.t.scroll_to.take() { sa = sa.vertical_scroll_offset((i as f32 * row_h - 120.0).max(0.0)); }
        let n = self.t.snap.commits.len();
        sa.show_rows(ui, row_h, n, |ui, range| {
            for r in range {
                let resp = self.graph_row(ui, r);
                if resp.clicked() { acts.push(Act::Select(Some(self.t.snap.commits[r].hash.clone()))); }
                resp.context_menu(|ui| self.commit_menu(ui, r, acts));
            }
        });
    }

    fn lane_x(&self, rect: Rect, i: usize) -> f32 { rect.left() + Self::ref_width(rect.width()) + i as f32 * LANE_W + LANE_W / 2.0 + 6.0 }

    // top row: uncommitted work, hung off HEAD with a dotted node
    fn wip_row(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let row_h = self.settings.row + 6.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        let p = ui.painter_at(rect);
        let sel = self.t.sel.is_none();
        p.rect_filled(rect, 0.0, if sel { self.settings.accent.gamma_multiply(0.32) } else if resp.hovered() { Color32::from_white_alpha(14) } else { self.settings.accent.gamma_multiply(0.14) });
        let refw = Self::ref_width(rect.width()); let tx = rect.left() + refw + self.t.gw + 12.0;
        let head_lane = self.t.snap.commits.iter().position(|c| c.hash == self.t.snap.head.oid).map_or(0, |i| self.t.lanes[i].col);
        let (x, ym) = (self.lane_x(rect, head_lane), rect.center().y);
        let col = COLORS[head_lane % COLORS.len()];
        p.line_segment([Pos2::new(x, ym + 8.0), Pos2::new(x, rect.bottom())], Stroke::new(2.0, col.gamma_multiply(0.7)));
        dotted_circle(&p, Pos2::new(x, ym), 11.0, col);
        pill(&p, rect.left() + 12.0, ym, "// WIP", ORANGE.gamma_multiply(0.3), Color32::from_rgb(255, 215, 150), rect.left() + refw - 6.0);
        let (mut m, mut a, mut d) = (0, 0, 0);
        for e in &self.t.snap.status { if e.untracked() || e.code[0] == 'A' { a += 1 } else if e.code[0] == 'D' || e.code[1] == 'D' { d += 1 } else { m += 1 } }
        let f = FontId::proportional(14.0); let mut cx = tx;
        for (g, n, c) in [("✎", m, Color32::from_rgb(235, 180, 60)), ("+", a, self.settings.add), ("−", d, self.settings.del)] {
            if n == 0 { continue; }
            let galley = p.layout_no_wrap(format!("{g} {n}"), f.clone(), c); let wd = galley.size().x;
            p.galley(Pos2::new(cx, ym - galley.size().y / 2.0), galley, c); cx += wd + 14.0;
        }
        if resp.clicked() { acts.push(Act::Select(None)); }
    }

    fn graph_row(&self, ui: &mut egui::Ui, r: usize) -> egui::Response {
        let c = &self.t.snap.commits[r]; let l = &self.t.lanes[r]; let row_h = self.settings.row;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        let p = ui.painter_at(rect);
        let col = |i: usize| COLORS[i % COLORS.len()]; let lc = col(l.col);
        let refw = Self::ref_width(rect.width()); let gx0 = rect.left() + refw;
        let tx = gx0 + self.t.gw + 12.0;
        // branch-coloured band behind the labels and the message
        p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(tx - 8.0, rect.bottom())), 0.0, lc.gamma_multiply(0.10));
        p.rect_filled(Rect::from_min_max(Pos2::new(tx - 8.0, rect.top()), rect.max), 0.0, lc.gamma_multiply(0.05));
        p.rect_filled(Rect::from_min_size(Pos2::new(tx - 8.0, rect.top()), Vec2::new(3.0, rect.height())), 0.0, lc);
        let sel = self.t.sel.as_deref() == Some(c.hash.as_str());
        if sel { p.rect_filled(rect, 0.0, self.settings.accent.gamma_multiply(0.28)); }
        else if self.t.search.open && self.t.search.matches.binary_search(&r).is_ok() { p.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(255, 220, 80, 44)); }
        else if resp.hovered() { p.rect_filled(rect, 0.0, Color32::from_white_alpha(14)); }
        let x = |i: usize| self.lane_x(rect, i);
        let (y0, ym, y1) = (rect.top(), rect.center().y, rect.bottom());
        let st = |i: usize| Stroke::new(2.5, col(i));
        for (j, h) in l.before.iter().enumerate() { if h.is_some() && !l.merged.contains(&j) { p.line_segment([Pos2::new(x(j), y0), Pos2::new(x(j), y1)], st(j)); } }
        for &j in &l.merged { if l.before.get(j).map_or(false, |h| h.is_some()) { p.line_segment([Pos2::new(x(j), y0), Pos2::new(x(l.col), ym)], st(j)); } }
        for &k in &l.outs { p.line_segment([Pos2::new(x(l.col), ym), Pos2::new(x(k), y1)], st(k)); }
        // labels column, with a thin connector to the node
        let is_head = self.t.snap.head.oid == c.hash;
        let mut lx = rect.left() + 12.0; let mut hidden_n = 0;
        let mut refs: Vec<&String> = c.refs.iter().collect(); refs.sort_by_key(|r| !r.starts_with("HEAD"));
        for rf in refs {
            let head = rf.starts_with("HEAD ->"); let name = rf.replace("HEAD -> ", "");
            let (bg, fg, text) = if let Some(t) = name.strip_prefix("tag: ") { (Color32::from_rgb(40, 84, 150), Color32::from_rgb(200, 225, 255), format!("◆ {t}")) }
                else if name == "HEAD" { continue }
                else if name.contains('/') && self.t.snap.remotes.iter().any(|rm| name.starts_with(&format!("{rm}/"))) { (lc.gamma_multiply(0.30), lc, format!("☁ {name}")) }
                else { (lc.gamma_multiply(0.6), Color32::WHITE, format!("{}{name}", if head { "✔ " } else { "⑂ " })) };
            match pill(&p, lx, ym, &text, bg, fg, rect.left() + refw - 16.0) { Some(w) => lx += w + 5.0, None => hidden_n += 1 }
        }
        if hidden_n > 0 { p.text(Pos2::new(lx + 2.0, ym), Align2::LEFT_CENTER, format!("+{hidden_n}"), FontId::proportional(12.0), Color32::GRAY); lx += 28.0; }
        if lx > rect.left() + 13.0 { p.line_segment([Pos2::new(lx, ym), Pos2::new(x(l.col) - 14.0, ym)], Stroke::new(1.0, lc.gamma_multiply(0.6))); }
        // node: avatar in a branch-coloured ring for normal commits, small dot for merges
        let np = Pos2::new(x(l.col), ym);
        if c.parents.len() > 1 { p.circle(np, 6.0, lc, Stroke::new(2.0, self.settings.bg)); }
        else { p.circle_filled(np, 13.0, lc); avatar(&p, np, 10.5, &c.author, true); }
        if is_head { p.circle_stroke(np, if c.parents.len() > 1 { 9.0 } else { 15.0 }, Stroke::new(2.0, Color32::WHITE)); }
        // message
        let text = ui.visuals().text_color();
        let mut sub = c.subject.clone(); let room = (rect.right() - 16.0 - tx).max(40.0);
        let probe = p.layout_no_wrap(sub.clone(), FontId::proportional(14.5), text);
        if probe.size().x > room { let keep = ((room / probe.size().x) * sub.chars().count() as f32) as usize; sub = sub.chars().take(keep.saturating_sub(1)).collect::<String>() + "…"; }
        let g = p.layout_no_wrap(sub, FontId::proportional(14.5), text);
        p.galley(Pos2::new(tx, ym - g.size().y / 2.0), g, if is_head { Color32::WHITE } else { text });
        // time separator when the bucket changes
        let when = ago(&c.date);
        if r == 0 || ago(&self.t.snap.commits[r - 1].date) != when {
            let pt = ui.painter();
            if r > 0 { pt.line_segment([Pos2::new(tx, rect.top()), Pos2::new(rect.right(), rect.top())], Stroke::new(1.0, Color32::from_white_alpha(26))); }
            let g = pt.layout_no_wrap(when, FontId::proportional(12.5), Color32::from_white_alpha(170));
            let cy = if r == 0 { rect.top() + 11.0 } else { rect.top() }; // the first row has no room above it
            let chip = Rect::from_center_size(Pos2::new(rect.right() - 12.0 - g.size().x / 2.0 - 8.0, cy), g.size() + Vec2::new(16.0, 6.0));
            pt.rect_filled(chip, 6.0, shade(self.settings.bg, 0.78)); pt.galley(chip.min + Vec2::new(8.0, 3.0), g, Color32::from_white_alpha(170));
        }
        resp
    }
    fn commit_menu(&self, ui: &mut egui::Ui, r: usize, acts: &mut Vec<Act>) {
        let c = &self.t.snap.commits[r]; let h = c.hash.clone(); let short = h[..7].to_string(); let hb = self.br();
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
}
