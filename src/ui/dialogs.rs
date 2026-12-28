use super::*;

// dims the app behind a dialog so the glass window reads as floating above it
fn scrim(ctx: &egui::Context) {
    ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::unique("scrim"))).rect_filled(ctx.content_rect(), 0.0, Color32::from_black_alpha(90));
}

impl App {
    // ----- progress dialog for long operations -----
    pub(super) fn progress_ui(&mut self, ctx: &egui::Context) {
        let (Some(name), Some(job)) = (self.busy, self.job.clone()) else { return };
        let elapsed = job.started.elapsed();
        if !self.busy_net && elapsed < Duration::from_millis(600) { return; } // quick operations never flash a dialog
        let (p, accent) = (job.progress(), self.settings.accent);
        let mut cancel = false; scrim(ctx);
        egui::Window::new(name).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_min_width(380.0);
            ui.label(RichText::new(if p.step.is_empty() { "Working..." } else { p.step.as_str() }).strong());
            ui.add_space(4.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
            let pt = ui.painter(); pt.rect_filled(rect, 7.0, HOVER);
            match p.pct {
                Some(f) => { let mut r = rect; r.set_right(rect.left() + rect.width() * f.clamp(0.0, 1.0)); pt.rect_filled(r, 7.0, accent); }
                None => { // no percentage from git: a sliding block shows it is alive
                    let t = ctx.input(|i| i.time) as f32; let w = rect.width() * 0.3; let l = rect.left() + (rect.width() + w) * ((t * 0.8) % 1.0) - w;
                    let r = Rect::from_min_max(Pos2::new(l.max(rect.left()), rect.top()), Pos2::new((l + w).min(rect.right()), rect.bottom()));
                    if r.width() > 0.0 { pt.rect_filled(r, 7.0, accent); }
                }
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(match p.pct { Some(f) => format!("{:.0}%  {}", f * 100.0, p.detail), None => String::new() }).weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(format!("{}s", elapsed.as_secs())).weak()));
            });
            if self.busy_net { ui.label(RichText::new(format!("Gives up after {} minutes. Nothing is lost if you cancel.", NET_TIMEOUT.as_secs() / 60)).weak()); }
            ui.add_space(6.0);
            if ui.add_enabled(!self.cancelling, egui::Button::new(if self.cancelling { "Cancelling..." } else { "Cancel" })).clicked() { cancel = true; }
        });
        if cancel { job.cancel.store(true, std::sync::atomic::Ordering::Relaxed); self.cancelling = true; }
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    // ----- popups, settings, toasts -----
    pub(super) fn popup_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.popup.take() else { return };
        let mut clicked: Option<&'static str> = None; let accent = self.settings.accent; scrim(ctx);
        egui::Window::new(if p.err { RichText::new(&p.title).color(DANGER) } else { RichText::new(&p.title) }).collapsible(false).resizable(true).default_width(520.0).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(560.0);
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (i, b) in p.body.iter().enumerate() {
                    ui.push_id(i, |ui| match b {
                        B::P(t) => { ui.label(t); }
                        B::Li(t) => { ui.label(format!("- {t}")); }
                        B::Weak(t) => { ui.label(RichText::new(t).weak()); }
                        B::Pre(t) => if !t.is_empty() { egui::ScrollArea::both().max_height(220.0).show(ui, |ui| ui.label(RichText::new(t).monospace())); },
                    });
                }
            });
            if let Some(inp) = &mut p.input {
                let r = ui.add(egui::TextEdit::singleline(inp).desired_width(f32::INFINITY)); r.request_focus();
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { clicked = p.btns.iter().find(|b| b.st == St::Pri).map(|b| b.key); }
            }
            ui.add_space(12.0);
            // buttons on the right, in reading order: the first one listed is the leftmost
            // a fixed-height row: a bare right_to_left layout would take the whole window height
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for b in p.btns.iter().rev() {
                    let bt = match b.st {
                        St::Pri => primary(b.label.clone(), true, accent),
                        St::Danger => egui::Button::new(RichText::new(&b.label).color(DANGER)).fill(DANGER.gamma_multiply(0.14)),
                        St::Norm => egui::Button::new(&b.label),
                    };
                    if ui.add(bt.min_size(Vec2::new(80.0, 28.0))).clicked() { clicked = Some(b.key); }
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { clicked = Some(""); }
        match clicked { Some(k) => { let input = p.input.clone().unwrap_or_default(); self.popup = Some(p); self.popup_click(k, input); } None => self.popup = Some(p) }
    }
    pub(super) fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.show_settings { return; }
        let (mut s, mut open, mut ssh) = (self.settings.clone(), true, false);
        egui::Window::new("Customize").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            for (label, c) in [("Background", &mut s.bg), ("Panels", &mut s.panel), ("Accent", &mut s.accent), ("Text", &mut s.text), ("Added lines", &mut s.add), ("Deleted lines", &mut s.del)] {
                ui.horizontal(|ui| { ui.color_edit_button_srgba(c); ui.label(label); });
            }
            ui.add(egui::Slider::new(&mut s.row, 20.0..=44.0).text("Row height"));
            ui.add(egui::Slider::new(&mut s.font, 10.0..=18.0).text("Font size"));
            if ui.button("Reset").clicked() { s = Settings::default(); }
            ui.separator();
            ssh = ui.button("SSH key...").on_hover_text("See or create the key this computer uses for SSH remotes like git@github.com").clicked();
        });
        self.show_settings = open;
        if ssh { self.ssh_popup(); }
        if s != self.settings { apply_style(ctx, &s); s.save(); self.settings = s; }
    }
    #[allow(deprecated)]
    pub(super) fn toasts_ui(&mut self, ctx: &egui::Context) {
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_secs(if t.err { 10 } else { 4 }));
        if self.toasts.is_empty() { return; }
        let text = self.settings.text;
        egui::Area::new(egui::Id::new("toasts")).anchor(Align2::RIGHT_BOTTOM, [-12.0, -36.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            for t in &self.toasts { egui::Frame::popup(ui.style()).show(ui, |ui| { ui.set_max_width(420.0); ui.label(RichText::new(&t.msg).color(if t.err { DANGER } else { text })); }); }
        });
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}
