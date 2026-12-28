// Centre: history graph (ref pills | lanes | message), tinted per branch colour.
use super::*;

const HEAD_H: f32 = 26.0;

// row highlight: the whole row, so the selection reads across labels, graph and message
fn row_bar(p: &egui::Painter, rect: Rect, _node_x: f32, c: Color32) { p.rect_filled(rect, 0.0, c); }

// the resting tint: the lane colour washed from the node to the bar in front of the message, which is a solid strip of the same colour.
// It squeezes as the bar closes in on the node and vanishes once the node is hidden behind it
fn lane_wash(p: &egui::Painter, rect: Rect, node_x: f32, tx: f32, c: Color32) {
    let tint = Rect::from_min_max(Pos2::new(node_x - 14.0, rect.top() + 3.0), Pos2::new(tx - 8.0, rect.bottom() - 3.0));
    if tint.width() > 1.0 { let rad = (tint.height() / 2.0).min(tint.width() / 2.0) as u8; p.rect_filled(tint, egui::CornerRadius { nw: rad, sw: rad, ne: 0, se: 0 }, c.gamma_multiply(0.16)); }
    p.rect_filled(Rect::from_min_size(Pos2::new(tx - 9.0, rect.top() + 3.0), Vec2::new(3.0, rect.height() - 6.0)), 1.0, c);
}

// a lane line with one rounded corner: a → corner → b, where the corner is a right angle smoothed with radius r
fn elbow(a: Pos2, corner: Pos2, b: Pos2, r: f32) -> Vec<Pos2> {
    let (da, db) = ((a - corner).normalized(), (b - corner).normalized());
    let r = r.min((a - corner).length()).min((b - corner).length());
    let (p0, p2) = (corner + da * r, corner + db * r);
    let mut pts = vec![a, p0];
    for i in 1..=6 { let t = i as f32 / 6.0; let u = 1.0 - t; pts.push(Pos2::new(u * u * p0.x + 2.0 * u * t * corner.x + t * t * p2.x, u * u * p0.y + 2.0 * u * t * corner.y + t * t * p2.y)); }
    pts.push(b); pts
}
#[cfg(test)]
mod elbow_tests {
    use super::*;
    #[test] fn elbow_keeps_ends_and_rounds_the_corner() {
        let pts = elbow(Pos2::new(0.0, 0.0), Pos2::new(20.0, 0.0), Pos2::new(20.0, 30.0), 8.0);
        assert_eq!((pts[0], *pts.last().unwrap()), (Pos2::new(0.0, 0.0), Pos2::new(20.0, 30.0)));
        assert!(pts.iter().all(|p| (*p - Pos2::new(20.0, 0.0)).length() > 2.0)); // never touches the sharp corner
        assert_eq!(elbow(Pos2::new(0.0, 0.0), Pos2::new(3.0, 0.0), Pos2::new(3.0, 30.0), 8.0)[1], Pos2::new(0.0, 0.0)); // radius shrinks to fit a short leg
    }
}

// dotted circle: the "working changes" node
fn dotted_circle(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let n = 16;
    for i in (0..n).step_by(2) {
        let (a, b) = (i as f32 / n as f32 * std::f32::consts::TAU, (i + 1) as f32 / n as f32 * std::f32::consts::TAU);
        p.line_segment([c + Vec2::angled(a) * r, c + Vec2::angled(b) * r], Stroke::new(2.0, col));
    }
}

impl App {
    // branch/tag column: fixed share of the window, so the commit dots never move
    fn ref_width(&self, w: f32) -> f32 { (w * 0.17).clamp(140.0, 230.0) }
    // how much of the lane area is visible: the draggable bar moves this, lanes past it are hidden
    // by default at most 10 lanes show, so a repo with many branches still leaves room for the commit messages
    fn gwv(&self) -> f32 { if self.gw_user > 0.0 { self.gw_user.clamp(LANE_W, self.t.gw.max(LANE_W)) } else { self.t.gw.min(LANE_W * 10.0 + 14.0) } }

    pub(super) fn graph(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let row_h = self.settings.row;
        if self.t.search.open {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(ic::SEARCH).font(icon(12.0)).weak());
                let r = ui.add(egui::TextEdit::singleline(&mut self.t.search.text).hint_text("Search message, author, hash, branch").desired_width(340.0));
                r.request_focus();
                if r.changed() { self.t.search.idx = 0; acts.push(Act::SearchStep(0)); }
                let (shift, esc) = ui.input(|i| (i.modifiers.shift, i.key_pressed(egui::Key::Escape)));
                if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { acts.push(Act::SearchStep(if shift { -1 } else { 1 })); }
                let n = self.t.search.matches.len();
                ui.label(RichText::new(if self.t.search.text.is_empty() { String::new() } else if n == 0 { "no matches".into() } else { format!("{}/{}", self.t.search.idx + 1, n) }).weak());
                if icon_btn(ui, ic::UP, "Previous match (Shift+Enter)", true) { acts.push(Act::SearchStep(-1)); }
                if icon_btn(ui, ic::DOWN, "Next match (Enter)", true) { acts.push(Act::SearchStep(1)); }
                if icon_btn(ui, ic::CLOSE, "Close search (Esc)", true) || esc { acts.push(Act::SearchClose); }
            });
            ui.add_space(4.0);
        }
        if self.t.snap.commits.is_empty() && !self.t.snap.error.is_empty() { ui.label(RichText::new(&self.t.snap.error).color(DANGER)); }
        ui.spacing_mut().item_spacing.y = 0.0;
        // column headers
        let w = ui.available_width(); let refw = self.ref_width(w);
        let (hr, _) = ui.allocate_exact_size(Vec2::new(w, HEAD_H), Sense::hover());
        let ph = ui.painter_at(hr); ph.line_segment([hr.left_bottom(), hr.right_bottom()], Stroke::new(1.0, LINE));
        for cx in [hr.left() + refw, hr.left() + refw + self.gwv() + 4.0] { ph.line_segment([Pos2::new(cx, hr.top() + 6.0), Pos2::new(cx, hr.bottom() - 6.0)], Stroke::new(1.0, LINE)); } // column dividers
        let hc = dim(self.settings.text).gamma_multiply(0.8); let hf = FontId::proportional(T_S);
        ph.text(Pos2::new(hr.left() + 12.0, hr.center().y), Align2::LEFT_CENTER, "Branch or tag", hf.clone(), hc);
        ph.text(Pos2::new(hr.left() + refw + 8.0, hr.center().y), Align2::LEFT_CENTER, "Graph", hf.clone(), hc);
        ph.text(Pos2::new(hr.left() + refw + self.gwv() + 12.0, hr.center().y), Align2::LEFT_CENTER, "Commit message", hf, hc);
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
        // the coloured bars between graph and message double as the drag handle: pull it right to reveal more branch lanes, left to hide them (the dots never move)
        let sx = hr.left() + refw + self.gwv() + 4.0;
        let handle = Rect::from_min_max(Pos2::new(sx - 5.0, hr.top()), Pos2::new(sx + 5.0, ui.max_rect().bottom()));
        let sr = ui.interact(handle, ui.scope_id().with("refsplit"), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if sr.dragged() { self.gw_user = (self.gwv() + sr.drag_delta().x).clamp(LANE_W, self.t.gw.max(LANE_W)); }
        let hot = sr.hovered() || sr.dragged();
        // lanes are hidden past the bar: darken the graph towards it so the cut reads as content going under
        let cut = ui.ctx().animate_bool_responsive(ui.scope_id().with("refsplit_cut"), self.gwv() + 0.5 < self.t.gw);
        if cut > 0.0 {
            let (r, c) = (Rect::from_min_max(Pos2::new(sx - 18.0, hr.bottom()), Pos2::new(sx, handle.bottom())), Color32::from_black_alpha((150.0 * cut) as u8));
            let mut m = egui::Mesh::default();
            for (p, col) in [(r.left_top(), Color32::TRANSPARENT), (r.right_top(), c), (r.right_bottom(), c), (r.left_bottom(), Color32::TRANSPARENT)] { m.colored_vertex(p, col); }
            m.add_triangle(0, 1, 2); m.add_triangle(0, 2, 3);
            ui.painter().add(m);
        }
        // a hairline marks the column edge; it brightens while it can be dragged
        let line = Rect::from_min_max(Pos2::new(sx - if hot { 1.0 } else { 0.5 }, hr.top()), Pos2::new(sx + if hot { 1.0 } else { 0.5 }, handle.bottom()));
        ui.painter().rect_filled(line, 0.0, if hot { self.settings.accent } else { LINE });
    }

    fn lane_x(&self, rect: Rect, i: usize) -> f32 { rect.left() + self.ref_width(rect.width()) + i as f32 * LANE_W + LANE_W / 2.0 + 6.0 }

    // top row: uncommitted work, hung off HEAD with a dotted node
    fn wip_row(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let row_h = self.settings.row + 6.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click()); let resp = resp.on_hover_cursor(HAND);
        let p = ui.painter_at(rect);
        let sel = self.t.sel.is_none();
        let refw = self.ref_width(rect.width()); let tx = rect.left() + refw + self.gwv() + 12.0;
        let head_lane = self.t.snap.commits.iter().position(|c| c.hash == self.t.snap.head.oid).map_or(0, |i| self.t.lanes[i].col);
        let (x, ym) = (self.lane_x(rect, head_lane), rect.center().y);
        if sel || resp.hovered() { row_bar(&p, rect, x, if sel { self.settings.accent.gamma_multiply(0.15) } else { HOVER }); }
        let col = COLORS[head_lane % COLORS.len()];
        lane_wash(&p, rect, x, tx, col);
        p.line_segment([Pos2::new(x, ym + 9.0), Pos2::new(x, rect.bottom())], Stroke::new(2.0, col)); // same stroke as the lane lines below
        dotted_circle(&p, Pos2::new(x, ym), 9.0, ORANGE);
        pill(&p, rect.left() + 12.0, ym, "WIP", ORANGE.gamma_multiply(0.25), ORANGE, rect.left() + refw - 6.0);
        let (mut m, mut a, mut d) = (0, 0, 0);
        for e in &self.t.snap.status { if e.untracked() || e.code[0] == 'A' { a += 1 } else if e.code[0] == 'D' || e.code[1] == 'D' { d += 1 } else { m += 1 } }
        let f = FontId::proportional(T_B); let mut cx = tx;
        p.text(Pos2::new(cx, ym), Align2::LEFT_CENTER, "Uncommitted changes", f.clone(), self.settings.text); cx += 150.0;
        for (g, n, c) in [(ic::EDIT, m, self.settings.accent), (ic::ADD, a, self.settings.add), (ic::REMOVE, d, self.settings.del)] {
            if n == 0 { continue; }
            p.text(Pos2::new(cx + 6.0, ym), Align2::CENTER_CENTER, g, icon(11.0), c);
            let galley = p.layout_no_wrap(n.to_string(), f.clone(), c); let wd = galley.size().x;
            p.galley(Pos2::new(cx + 16.0, ym - galley.size().y / 2.0), galley, c); cx += wd + 32.0;
        }
        if resp.clicked() { acts.push(Act::Select(None)); }
    }

    fn graph_row(&self, ui: &mut egui::Ui, r: usize) -> egui::Response {
        let c = &self.t.snap.commits[r]; let l = &self.t.lanes[r]; let row_h = self.settings.row;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click()); let resp = resp.on_hover_cursor(HAND);
        let p = ui.painter_at(rect);
        let col = |i: usize| COLORS[i % COLORS.len()]; let lc = col(l.col);
        let refw = self.ref_width(rect.width()); let gx0 = rect.left() + refw;
        let tx = gx0 + self.gwv() + 12.0;
        let sel = self.t.sel.as_deref() == Some(c.hash.as_str());
        let x = |i: usize| self.lane_x(rect, i);
        let pg = p.with_clip_rect(Rect::from_min_max(Pos2::new(gx0, rect.top()), Pos2::new(tx - 8.0, rect.bottom()))); // lanes past the bar are hidden
        let nx = x(l.col).min(tx - 24.0);
        // highlight only on hover / selection / search hit: a bar from the author's circle out to the right edge
        let hl = if sel { Some(self.settings.accent.gamma_multiply(0.15)) } else if self.t.search.open && self.t.search.matches.binary_search(&r).is_ok() { Some(self.settings.accent.gamma_multiply(0.1)) } else if resp.hovered() { Some(HOVER) } else { None };
        if let Some(c) = hl { row_bar(&p, rect, nx, c); }
        if sel { p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), 0.0, self.settings.accent); }
        lane_wash(&p, rect, x(l.col), tx, lc);
        let (y0, ym, y1) = (rect.top(), rect.center().y, rect.bottom());
        let st = |i: usize| Stroke::new(2.0, col(i));
        // labels column, with a thin connector to the node
        let is_head = self.t.snap.head.oid == c.hash;
        let mut lx = rect.left() + 12.0; let mut hidden_n = 0;
        let mut refs: Vec<&String> = c.refs.iter().collect(); refs.sort_by_key(|r| !r.starts_with("HEAD"));
        // one chip per branch name: main + origin/main + github/main become a single "main" with an icon per place
        let mut groups: Vec<(String, bool, bool, Vec<char>)> = vec![]; let mut tags: Vec<String> = vec![]; let mut stash = false;
        for rf in refs {
            let head = rf.starts_with("HEAD ->"); let name = rf.replace("HEAD -> ", "");
            if name == "HEAD" { continue; }
            if name.starts_with("stash@{") { stash = true; continue; }
            if let Some(t) = name.strip_prefix("tag: ") { tags.push(t.to_string()); continue; }
            let rm = self.t.snap.remotes.iter().filter(|rm| name.starts_with(&format!("{rm}/"))).max_by_key(|rm| rm.len());
            let (short, kind) = match rm { Some(rm) => (name[rm.len() + 1..].to_string(), Some(self.t.snap.forges.iter().find(|f| f.remote == *rm).map_or('c', |f| f.kind))), None => (name.clone(), None) };
            if short == "HEAD" { continue; } // origin/HEAD pointer
            let i = groups.iter().position(|g| g.0 == short).unwrap_or_else(|| { groups.push((short.clone(), false, false, vec![])); groups.len() - 1 });
            match kind { None => { groups[i].1 = true; groups[i].2 |= head; } Some(k) => if !groups[i].3.contains(&k) { groups[i].3.push(k); } }
        }
        // chips: short ones keep their natural size, only the long ones are squeezed (and shortened in the middle) until everything fits
        let mut chips: Vec<(String, Vec<char>, Color32, Color32)> = vec![];
        let mut names: Vec<String> = vec![]; // the same labels in plain text (the chips use icon glyphs), for the "+N" tooltip
        for (name, local, head, remote_kinds) in groups {
            let mut icons: Vec<char> = if local { vec!['l'] } else { vec![] }; icons.extend(remote_kinds);
            // every chip wears its lane colour: deeper for local branches, fainter for remote-only ones; the checked-out one is mustard with a tick
            let (bg, fg) = if head { (self.settings.accent, INK) } else if local { (lc.gamma_multiply(0.5), self.settings.text) } else { (lc.gamma_multiply(0.25), lc) };
            names.push(if head { format!("{name} (checked out)") } else if local { name.clone() } else { format!("{name} (remote only)") });
            chips.push((if head { format!("{} {name}", ic::CHECK) } else { name }, icons, bg, fg));
        }
        if stash { names.push("stash".into()); chips.push((format!("{} stash", ic::STASH), vec![], ORANGE.gamma_multiply(0.25), ORANGE)); }
        for t in tags { names.push(format!("tag {t}")); chips.push((format!("{} {t}", ic::TAG), vec![], lc.gamma_multiply(0.25), self.settings.text)); }
        let end = rect.left() + refw - 16.0;
        let nat: Vec<f32> = chips.iter().map(|c| p.layout_no_wrap(c.0.clone(), FontId::proportional(T_S), c.3).size().x + 12.0 + c.1.len() as f32 * ICON_W).collect();
        let (mut room, mut cap) = (end - lx - 5.0 * chips.len().saturating_sub(1) as f32, f32::MAX);
        let mut sorted = nat.clone(); sorted.sort_by(|a, b| a.total_cmp(b));
        for (i, w) in sorted.iter().enumerate() { let share = room / (sorted.len() - i) as f32; if *w <= share { room -= w; } else { cap = share; break; } }
        // a chip is never squeezed below 100pt: with too many, the first ones show and the rest fold into "+N" (which keeps 30pt for itself)
        let (cap, n) = (cap.max(100.0), chips.len());
        for (i, ((text, icons, bg, fg), w)) in chips.into_iter().zip(nat).enumerate() {
            let limit = (lx + w.min(cap)).min(if i + 1 < n { end - 30.0 } else { end });
            if hidden_n > 0 { hidden_n += 1; continue; } // once one is folded, fold the rest too, so the order stays readable
            match branch_pill(&p, lx, ym, &text, &icons, bg, fg, limit) { Some(w) => lx += w + 5.0, None => hidden_n += 1 }
        }
        if hidden_n > 0 {
            let r = p.text(Pos2::new(lx + 2.0, ym), Align2::LEFT_CENTER, format!("+{hidden_n}"), FontId::proportional(T_S), dim(self.settings.text));
            // hover-only, so a click still falls through to the row underneath and selects the commit
            ui.interact(r.expand2(Vec2::new(4.0, 6.0)), ui.scope_id().with(("more_refs", c.hash.as_str())), Sense::hover()).on_hover_text(names.join("\n"));
            lx += 28.0;
        }
        if lx > rect.left() + 13.0 { p.line_segment([Pos2::new(lx, ym), Pos2::new((x(l.col) - 12.0).min(tx - 10.0), ym)], Stroke::new(1.5, lc.gamma_multiply(0.6))); }
        // lane lines go on top of the horizontal connector, and the further right a lane is the higher it sits.
        // A line changing lanes runs along the node's row and turns the corner with a radius, instead of cutting diagonally
        let rr = (row_h / 2.0 - 3.0).min(9.0);
        let mut segs: Vec<(usize, Vec<Pos2>)> = vec![];
        for (j, h) in l.before.iter().enumerate() { if h.is_some() && !l.merged.contains(&j) { segs.push((j, vec![Pos2::new(x(j), y0), Pos2::new(x(j), y1)])); } }
        let np = Pos2::new(x(l.col), ym);
        for &j in &l.merged { if l.before.get(j).map_or(false, |h| h.is_some()) {
            segs.push((j, if j == l.col { vec![Pos2::new(x(j), y0), np] } else { elbow(Pos2::new(x(j), y0), Pos2::new(x(j), ym), np, rr) }));
        } }
        for &k in &l.outs { segs.push((k, if k == l.col { vec![np, Pos2::new(x(k), y1)] } else { elbow(np, Pos2::new(x(k), ym), Pos2::new(x(k), y1), rr) })); }
        segs.sort_by_key(|s| s.0);
        for (i, pts) in segs { pg.add(egui::Shape::line(pts, st(i))); }
        // node: the author's initials on their own colour, inside a ring of the lane colour; merges are a small solid dot
        if stash { pg.circle_filled(np, 10.0, self.settings.bg); dotted_circle(&pg, np, 10.0, ORANGE); pg.text(np, Align2::CENTER_CENTER, ic::STASH, icon(9.0), ORANGE); }
        else if c.parents.len() > 1 { pg.circle_filled(np, 5.0, lc); }
        else {
            pg.circle_filled(np, 12.0, lc); pg.circle_filled(np, 9.5, self.settings.bg); pg.circle_filled(np, 8.5, name_color(&c.author));
            pg.text(np, Align2::CENTER_CENTER, initials(&c.author), strong(8.0), INK);
        }
        // message, with the date bucket right-aligned on the row where it changes
        let text = ui.visuals().text_color();
        let when = ago(&c.date);
        let first = r == 0 || ago(&self.t.snap.commits[r - 1].date) != when;
        let wg = first.then(|| p.layout_no_wrap(when, FontId::proportional(T_S), dim(text)));
        let mut sub = c.subject.clone(); let room = (rect.right() - 16.0 - tx - wg.as_ref().map_or(0.0, |g| g.size().x + 16.0)).max(40.0);
        let msg_font = if is_head { strong(T_B) } else { FontId::proportional(T_B) };
        let probe = p.layout_no_wrap(sub.clone(), msg_font.clone(), text);
        if probe.size().x > room { let keep = ((room / probe.size().x) * sub.chars().count() as f32) as usize; sub = sub.chars().take(keep.saturating_sub(1)).collect::<String>() + "…"; }
        let g = p.layout_no_wrap(sub, msg_font, text);
        p.galley(Pos2::new(tx, ym - g.size().y / 2.0), g, text);
        // date: a chip sitting on the divider where the bucket changes (the first row has no room above, so it sits inside)
        if let Some(wg) = wg {
            let pt = ui.painter();
            if r > 0 { pt.line_segment([Pos2::new(tx, rect.top() + 0.5), Pos2::new(rect.right(), rect.top() + 0.5)], Stroke::new(1.0, LINE)); }
            let cy = if r == 0 { rect.top() + 10.0 } else { rect.top() };
            let chip = Rect::from_center_size(Pos2::new(rect.right() - 12.0 - wg.size().x / 2.0 - 6.0, cy), wg.size() + Vec2::new(12.0, 3.0));
            pt.rect_filled(chip, 4.0, BAR); pt.rect_stroke(chip, 4.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            pt.galley(chip.min + Vec2::new(6.0, 1.5), wg, text);
        }
        resp
    }
    fn commit_menu(&self, ui: &mut egui::Ui, r: usize, acts: &mut Vec<Act>) {
        if let Some(st) = self.t.snap.stashes.iter().find(|s| s.hash == self.t.snap.commits[r].hash) {
            if menu_item(ui, "Apply (keep stash)", true, false) { acts.push(Act::Run("Stash apply", Op::StashApply { i: st.i, pop: false })); }
            if menu_item(ui, "Pop (apply and drop)", true, false) { acts.push(Act::Run("Stash pop", Op::StashApply { i: st.i, pop: true })); }
            ui.separator();
            if menu_item(ui, "Drop...", true, true) { acts.push(Act::Popup(confirm("Drop stash?", vec![B::P(format!("Permanently drop {}: {}?", st.rf, st.msg))], "Drop", "Stash drop", Op::StashDrop(st.i)))); }
            return;
        }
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
