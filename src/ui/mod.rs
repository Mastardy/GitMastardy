// Drawing, split by screen area. Widgets only push `Act`s; main.rs applies them after the frame, so no git runs while drawing.
use super::*;
mod dialogs;
mod graph;
mod left;
mod right;
mod top;
mod viewer;

const ORANGE: Color32 = Color32::from_rgb(255, 170, 60);
const INK: Color32 = Color32::from_rgb(18, 20, 26);
const GREEN: Color32 = Color32::from_rgb(78, 190, 92);
const GREEN_BG: Color32 = Color32::from_rgb(40, 92, 46);

fn shade(c: Color32, f: f32) -> Color32 { Color32::from_rgb((c.r() as f32 * f) as u8, (c.g() as f32 * f) as u8, (c.b() as f32 * f) as u8) }

fn avatar(p: &egui::Painter, c: Pos2, r: f32, name: &str, round: bool) {
    let col = name_color(name);
    if round { p.circle_filled(c, r, col); } else { p.rect_filled(Rect::from_center_size(c, Vec2::splat(r * 2.0)), r * 0.3, col); }
    p.text(c, Align2::CENTER_CENTER, initials(name), FontId::proportional(r * 0.95), INK);
}
// a label chip; None when it would not fit before `limit`
fn pill(p: &egui::Painter, x: f32, ym: f32, text: &str, bg: Color32, fg: Color32, limit: f32) -> Option<f32> {
    let g = p.layout_no_wrap(text.to_string(), FontId::proportional(12.5), fg);
    let b = Rect::from_min_size(Pos2::new(x, ym - g.size().y / 2.0 - 3.0), g.size() + Vec2::new(12.0, 6.0));
    if b.right() > limit { return None; }
    p.rect_filled(b, 5.0, bg); p.galley(b.min + Vec2::new(6.0, 3.0), g, fg); Some(b.width())
}
// toolbar button: caption on top, icon below
fn tool_btn(ui: &mut egui::Ui, icon: &str, label: &str, tip: &str, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(62.0, 56.0), if on { Sense::click() } else { Sense::hover() });
    let p = ui.painter(); if on && resp.hovered() { p.rect_filled(rect, 6.0, Color32::from_white_alpha(16)); }
    let col = if on { ui.visuals().text_color() } else { Color32::from_white_alpha(70) };
    p.text(Pos2::new(rect.center().x, rect.top() + 11.0), Align2::CENTER_CENTER, label, FontId::proportional(13.0), col);
    p.text(Pos2::new(rect.center().x, rect.bottom() - 16.0), Align2::CENTER_CENTER, icon, FontId::proportional(23.0), col);
    resp.on_hover_text(tip).clicked() && on
}
// segmented toggle (Path | Tree); returns the clicked index
fn seg(ui: &mut egui::Ui, accent: Color32, items: &[(&str, bool)]) -> Option<usize> {
    let mut hit = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, (label, on)) in items.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(74.0, 28.0), Sense::click());
            let r = egui::CornerRadius { nw: if i == 0 { 6 } else { 0 }, sw: if i == 0 { 6 } else { 0 }, ne: if i + 1 == items.len() { 6 } else { 0 }, se: if i + 1 == items.len() { 6 } else { 0 } };
            ui.painter().rect_filled(rect, r, if *on { accent.gamma_multiply(0.35) } else if resp.hovered() { Color32::from_white_alpha(14) } else { Color32::from_white_alpha(7) });
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, *label, FontId::proportional(14.0), if *on { Color32::WHITE } else { Color32::from_white_alpha(170) });
            if resp.clicked() { hit = Some(i); }
        }
    });
    hit
}
// one-glyph status marker for a file row
fn status_icon(letter: char, add: Color32, del: Color32) -> (&'static str, Color32) {
    match letter { 'A' | '?' => ("+", add), 'D' => ("−", del), 'U' => ("!", ORANGE), 'R' | 'C' => ("»", Color32::from_rgb(120, 180, 255)), ' ' => ("·", Color32::GRAY), _ => ("✎", Color32::from_rgb(235, 180, 60)) }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        let mut acts: Vec<Act> = vec![];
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
        egui::CentralPanel::default().frame(egui::Frame::new().fill(self.settings.bg)).show(ui, |ui| {
            if !has_repo { self.welcome(ui, &mut acts); } else if self.t.cur.is_some() { self.viewer(ui, &mut acts); } else { self.graph(ui, &mut acts); }
        });
        self.progress_ui(&ctx); self.popup_ui(&ctx); self.settings_ui(&ctx); self.toasts_ui(&ctx);
        for a in acts { self.apply(a); }
        if self.busy.is_some() { ctx.request_repaint_after(Duration::from_millis(100)); }
    }
}
