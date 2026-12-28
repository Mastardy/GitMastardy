// Drawing, split by screen area. Widgets only push `Act`s; main.rs applies them after the frame, so no git runs while drawing.
use super::*;
mod dialogs;
mod graph;
mod left;
mod prs;
mod right;
pub(crate) mod term;
mod top;
mod viewer;

// Palette: warm graphite surfaces, darkest at the window edges (chrome), lightest where the work is (graph, diff). Mustard accent from settings.
const ORANGE: Color32 = Color32::from_rgb(0xe0, 0x8a, 0x45); // work in progress: WIP node, stashes, conflicts
const INK: Color32 = Color32::from_rgb(0x1b, 0x1a, 0x18); // text on accent or lane-coloured fills
const HAND: egui::CursorIcon = egui::CursorIcon::PointingHand; // the click pointer, for every hand-painted widget
pub(crate) const WELL: Color32 = Color32::from_rgb(0x17, 0x16, 0x14); // inset boxes: inputs, file lists, message
pub(crate) const LINE: Color32 = Color32::from_rgba_premultiplied(13, 13, 13, 13); // hairlines between areas
const HOVER: Color32 = Color32::from_rgba_premultiplied(10, 10, 10, 10); // one hover tint everywhere
const ICON_W: f32 = 18.0; // width one place icon takes in a branch chip
const BAR: Color32 = Color32::from_rgb(0x1a, 0x19, 0x17); // chrome: tabs, toolbar, status bar, column header
// three text sizes
const T_S: f32 = 12.0;
const T_B: f32 = 13.5;
const T_H: f32 = 16.0;
fn icon(sz: f32) -> FontId { FontId::new(sz, egui::FontFamily::Name("icons".into())) }
fn disp(sz: f32) -> FontId { FontId::new(sz, egui::FontFamily::Name("display".into())) }
fn strong(sz: f32) -> FontId { FontId::new(sz, egui::FontFamily::Name("strong".into())) }
fn dim(c: Color32) -> Color32 { c.gamma_multiply(0.6) }
// Phosphor icon code points (assets/phosphor.ttf, bundled so icons look the same on every OS)
mod ic {
    pub const UNDO: char = '\u{E038}'; pub const REDO: char = '\u{E036}'; pub const FETCH: char = '\u{E1AC}'; pub const PULL: char = '\u{E20C}'; pub const PUSH: char = '\u{E4C0}';
    pub const STASH: char = '\u{E390}'; pub const POP: char = '\u{EE54}'; pub const TERM: char = '\u{EAE8}'; pub const CLEAN: char = '\u{EC54}'; pub const SEARCH: char = '\u{E30C}';
    pub const RELOAD: char = '\u{E094}'; pub const GEAR: char = '\u{E272}'; pub const FOLDER: char = '\u{E256}'; pub const ADD: char = '\u{E3D4}'; pub const REMOVE: char = '\u{E32A}';
    pub const CLOSE: char = '\u{E4F6}'; pub const CLOUD: char = '\u{E1AA}'; pub const TAG: char = '\u{E478}'; pub const PC: char = '\u{E560}'; pub const EYE: char = '\u{E220}';
    pub const HIDDEN: char = '\u{E224}'; pub const SORT: char = '\u{E444}'; pub const LIST: char = '\u{E2F0}'; pub const TREE: char = '\u{E67C}'; pub const TRASH: char = '\u{E4A6}';
    pub const CHECK: char = '\u{E182}'; pub const COPY: char = '\u{E1CA}'; pub const BACK: char = '\u{E058}'; pub const DOWN: char = '\u{E136}'; pub const RIGHT: char = '\u{E13A}';
    pub const EDIT: char = '\u{E3B4}'; pub const WARN: char = '\u{E4E0}'; pub const RENAME: char = '\u{E0A0}'; pub const ZOOM_IN: char = '\u{E310}'; pub const ZOOM_OUT: char = '\u{E30E}';
    pub const UP: char = '\u{E13C}'; pub const SPLIT: char = '\u{E870}'; pub const INLINE: char = '\u{E484}'; pub const HUNK: char = '\u{E3D8}'; pub const WRAP: char = '\u{E07E}';
    pub const PR: char = '\u{E282}'; pub const MERGE: char = '\u{E280}'; pub const CHAT: char = '\u{E17A}'; pub const CLOCK: char = '\u{E19A}';
    pub const BRANCH: char = '\0'; // not in the font: drawn by branch_glyph
}
// a git branch mark: trunk, a side branch curving off it, three nodes. Fluent icons have none
fn branch_glyph(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let (k, st) = (s / 16.0, Stroke::new((1.3 * s / 16.0).max(1.0), col));
    let (a, b, d) = (c + Vec2::new(-3.5, -5.5) * k, c + Vec2::new(-3.5, 5.5) * k, c + Vec2::new(4.0, -3.5) * k);
    p.line_segment([a, b], st);
    p.add(egui::Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke([d + Vec2::new(0.0, 2.0 * k), d + Vec2::new(0.0, 6.0 * k), a + Vec2::new(0.0, 6.0 * k), a + Vec2::new(0.0, 9.0 * k)], false, Color32::TRANSPARENT, st)));
    for q in [a, b, d] { p.circle(q, 1.9 * k, Color32::TRANSPARENT, st); }
}
// an icon glyph, or the drawn branch mark
fn draw_icon(p: &egui::Painter, c: Pos2, g: char, sz: f32, col: Color32) {
    if g == ic::BRANCH { branch_glyph(p, c, sz, col); } else { p.text(c, Align2::CENTER_CENTER, g, icon(sz), col); }
}
// frameless icon button with a hover tint and a tooltip (which is also its accessible name)
fn icon_btn(ui: &mut egui::Ui, g: char, tip: &str, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), if on { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, tip));
    if on && resp.hovered() { ui.painter().rect_filled(rect, 5.0, HOVER); }
    let col = if on { ui.visuals().text_color() } else { Color32::from_white_alpha(50) };
    draw_icon(ui.painter(), rect.center(), g, 15.0, if on && resp.hovered() { col } else { dim(col) });
    let resp = if on { resp.on_hover_cursor(HAND) } else { resp };
    resp.on_hover_text(tip).clicked() && on
}
// the one primary action in a group: accent fill, ink text
fn primary(text: impl Into<String>, on: bool, accent: Color32) -> egui::Button<'static> {
    let t = RichText::new(text.into()).font(strong(T_B));
    if on { egui::Button::new(t.color(INK)).fill(accent) } else { egui::Button::new(t.color(Color32::from_white_alpha(70))).fill(Color32::from_white_alpha(8)) }
}

fn avatar(p: &egui::Painter, c: Pos2, r: f32, name: &str, round: bool) {
    let col = name_color(name);
    if round { p.circle_filled(c, r, col); } else { p.rect_filled(Rect::from_center_size(c, Vec2::splat(r * 2.0)), r * 0.3, col); }
    p.text(c, Align2::CENTER_CENTER, initials(name), strong(r * 0.8), INK);
}
// shorten in the middle with an ellipsis so the start and the end of a long branch name both stay readable
fn fit_mid(p: &egui::Painter, s: &str, max_w: f32, f: &FontId) -> String {
    let width = |t: &str| p.layout_no_wrap(t.to_string(), f.clone(), Color32::WHITE).size().x;
    let (full, n) = (width(s), s.chars().count());
    if full <= max_w || n < 5 { return s.to_string(); }
    let cut = |keep: usize| { let (a, b) = (keep - keep / 2, keep / 2); format!("{}…{}", s.chars().take(a).collect::<String>(), s.chars().skip(n - b).collect::<String>()) };
    // the estimate from the width ratio is only close, so walk down until it really fits
    let mut keep = (((max_w / full) * n as f32) as usize).clamp(3, n - 1);
    while keep > 3 && width(&cut(keep)) > max_w { keep -= 1; }
    cut(keep)
}
// a label chip; None when it would not fit before `limit`
fn pill(p: &egui::Painter, x: f32, ym: f32, text: &str, bg: Color32, fg: Color32, limit: f32) -> Option<f32> {
    let f = FontId::proportional(T_S); let text = fit_mid(p, text, limit - x - 12.0, &f);
    let g = p.layout_no_wrap(text, f, fg);
    let b = Rect::from_min_size(Pos2::new(x, ym - g.size().y / 2.0 - 2.0), g.size() + Vec2::new(12.0, 4.0));
    if b.right() > limit { return None; }
    p.rect_filled(b, 4.0, bg); p.galley(b.min + Vec2::new(6.0, 2.0), g, fg); Some(b.width())
}
// where a branch lives: 'l' this PC, 'g' GitHub, 'a' GitLab, 'f' Forgejo, anything else a cloud
fn place_icon(p: &egui::Painter, c: Pos2, kind: char, fg: Color32) {
    match kind {
        'l' => { p.text(c, Align2::CENTER_CENTER, ic::PC, icon(12.0), fg); }
        'g' | 'a' | 'f' => { // official logos, 64px RGBA baked from assets/*.svg, uploaded once
            let (key, raw): (&str, &[u8]) = match kind { 'g' => ("logo-github", include_bytes!("../../assets/github.rgba")), 'a' => ("logo-gitlab", include_bytes!("../../assets/gitlab.rgba")), _ => ("logo-forgejo", include_bytes!("../../assets/forgejo.rgba")) };
            let ctx = p.ctx(); let id = egui::Id::unique(key);
            let tex = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
                let t = ctx.load_texture(key, egui::ColorImage::from_rgba_unmultiplied([64, 64], raw), egui::TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(id, t.clone())); t });
            p.image(tex.id(), Rect::from_center_size(c, Vec2::splat(14.0)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE); }
        _ => { p.text(c, Align2::CENTER_CENTER, ic::CLOUD, icon(12.0), fg); }
    }
}
// a branch label chip: name, then one icon per place it exists (this PC, each remote). None when it would not fit before `limit`
fn branch_pill(p: &egui::Painter, x: f32, ym: f32, full: &str, icons: &[char], bg: Color32, fg: Color32, limit: f32) -> Option<f32> {
    let f = FontId::proportional(T_S); let extra = 12.0 + icons.len() as f32 * ICON_W; let text = fit_mid(p, full, limit - x - extra, &f);
    let g = p.layout_no_wrap(text, f, fg);
    let b = Rect::from_min_size(Pos2::new(x, ym - g.size().y / 2.0 - 2.0), g.size() + Vec2::new(extra, 4.0));
    if b.right() > limit { return if icons.is_empty() { None } else { branch_pill(p, x, ym, full, &[], bg, fg, limit) }; } // too tight for the icons: keep the name, drop them
    p.rect_filled(b, 4.0, bg);
    let tw = g.size().x; p.galley(b.min + Vec2::new(6.0, 2.0), g, fg);
    for (i, k) in icons.iter().enumerate() { place_icon(p, Pos2::new(b.left() + 6.0 + tw + 10.0 + i as f32 * ICON_W, ym), *k, fg); }
    Some(b.width())
}
// toolbar button: icon on top, caption below
fn tool_btn(ui: &mut egui::Ui, g: char, label: &str, tip: &str, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(58.0, 48.0), if on { Sense::click() } else { Sense::hover() }); let resp = if on { resp.on_hover_cursor(HAND) } else { resp };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label));
    let p = ui.painter(); if on && resp.hovered() { p.rect_filled(rect, 5.0, HOVER); }
    let col = if on { ui.visuals().text_color() } else { Color32::from_white_alpha(55) };
    draw_icon(p, Pos2::new(rect.center().x, rect.top() + 17.0), g, 17.0, col);
    p.text(Pos2::new(rect.center().x, rect.bottom() - 10.0), Align2::CENTER_CENTER, label, FontId::proportional(T_S), if on { dim(col) } else { col });
    resp.on_hover_text(tip).clicked() && on
}
// segmented toggle (Path | Tree); returns the clicked index. With `icons_only` the label becomes the tooltip and accessible name
fn seg(ui: &mut egui::Ui, accent: Color32, items: &[(char, &str, bool)], icons_only: bool) -> Option<usize> {
    let mut hit = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, (g, label, on)) in items.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(if icons_only { 30.0 } else { 66.0 }, 24.0), Sense::click()); let resp = resp.on_hover_cursor(HAND);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, *on, *label));
            let resp = if icons_only { resp.on_hover_text(*label) } else { resp };
            let r = egui::CornerRadius { nw: if i == 0 { 5 } else { 0 }, sw: if i == 0 { 5 } else { 0 }, ne: if i + 1 == items.len() { 5 } else { 0 }, se: if i + 1 == items.len() { 5 } else { 0 } };
            let p = ui.painter(); let text = ui.visuals().text_color();
            p.rect_filled(rect, r, if *on { accent.gamma_multiply(0.3) } else if resp.hovered() { HOVER } else { WELL });
            let col = if *on { text } else { dim(text) };
            if icons_only { p.text(rect.center(), Align2::CENTER_CENTER, *g, icon(14.0), col); } else {
                p.text(Pos2::new(rect.left() + 14.0, rect.center().y), Align2::CENTER_CENTER, *g, icon(12.0), col);
                p.text(Pos2::new(rect.left() + 24.0, rect.center().y), Align2::LEFT_CENTER, *label, FontId::proportional(T_S), col);
            }
            if resp.clicked() { hit = Some(i); }
        }
    });
    hit
}
// one-glyph status marker for a file row
fn status_icon(letter: char, add: Color32, del: Color32) -> (char, Color32) {
    match letter { 'A' | '?' => (ic::ADD, add), 'D' => (ic::REMOVE, del), 'U' => (ic::WARN, ORANGE), 'R' | 'C' => (ic::RENAME, Color32::from_rgb(0x7a, 0x95, 0xe8)), ' ' => ('·', Color32::GRAY), _ => (ic::EDIT, Color32::from_rgb(0xd9, 0xa6, 0x2e)) }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(); self.watch_checks();
        let mut acts: Vec<Act> = vec![];
        let focused = ctx.input(|i| i.focused); if focused && !self.focused && self.busy.is_none() { acts.push(Act::Reload); } self.focused = focused;
        let z = ctx.zoom_factor(); if (z - self.settings.zoom).abs() > 0.001 { self.settings.zoom = z; self.settings.save(); } // keyboard zoom
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) { acts.push(Act::SearchOpen); }
        self.tabs(ui, &mut acts);
        self.toolbar(ui, &mut acts);
        self.status_bar(ui, &mut acts);
        let has_repo = !self.t.repo.is_empty();
        if has_repo {
            let side = egui::Frame::new().fill(self.settings.panel);
            egui::Panel::left("left").frame(side).default_size(270.0).min_size(190.0).show(ui, |ui| self.left(ui, &mut acts));
            egui::Panel::right("right").frame(side).default_size(380.0).min_size(280.0).show(ui, |ui| self.right(ui, &mut acts));
        }
        self.term_panel(ui, &mut acts);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(self.settings.bg)).show(ui, |ui| {
            if !has_repo { self.welcome(ui, &mut acts); } else if self.t.cur.is_some() { self.viewer(ui, &mut acts); } else { match self.t.page { Page::Graph => self.graph(ui, &mut acts), Page::Pr(_) => self.pr_page(ui, &mut acts), Page::NewPr => self.pr_form(ui, &mut acts) } }
        });
        self.progress_ui(&ctx); self.line_note_ui(&ctx); self.popup_ui(&ctx); self.settings_ui(&ctx); self.toasts_ui(&ctx);
        for a in acts { self.apply(a); }
        if self.busy.is_some() { ctx.request_repaint_after(Duration::from_millis(100)); }
    }
}
