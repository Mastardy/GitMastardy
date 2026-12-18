// Embedded terminal: a hidden shell in the repo folder (cmd on Windows, $SHELL elsewhere), talking over pipes.
// shortcut: pipes, not a pseudo-terminal, so plain commands and git work but full-screen/interactive programs (vim, ssh password prompts) do not; upgrade to ConPTY/openpty + a VT parser if needed.
use super::*;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

const MAX_LINES: usize = 5000;
const NL: &str = if cfg!(windows) { "\r\n" } else { "\n" }; // a \r reaching sh would become part of the command

// cur: the line the shell is still writing (its prompt, while waiting); input + caret (in chars): what is being typed after it
pub(crate) struct Term { child: Child, stdin: ChildStdin, rx: Receiver<String>, pub repo: String, lines: Vec<String>, cur: String, cr: bool, input: String, caret: usize, hist: Vec<String>, hidx: usize, focus: bool }

impl Term {
    pub fn start(repo: &str, ctx: &egui::Context) -> Option<Term> {
        // Windows: chcp 65001 first so accents in file names and commit messages come through; empty PROMPT so the output is just output.
        // Elsewhere a shell reading from a pipe is non-interactive and prints no prompt anyway
        #[cfg(windows)] let mut cmd = { use std::os::windows::process::CommandExt; let mut c = Command::new("cmd"); c.raw_arg("/Q /D /K chcp 65001>nul").env("PROMPT", ""); c };
        #[cfg(not(windows))] let mut cmd = Command::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()));
        let mut ch = crate::git::hidden(&mut cmd).current_dir(repo).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
        let (tx, rx) = channel();
        let readers: [Box<dyn Read + Send>; 2] = [Box::new(ch.stdout.take()?), Box::new(ch.stderr.take()?)];
        for mut r in readers {
            let (tx, ctx) = (tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut b = [0u8; 4096];
                while let Ok(n) = r.read(&mut b) { if n == 0 || tx.send(String::from_utf8_lossy(&b[..n]).into_owned()).is_err() { break; } ctx.request_repaint(); }
            });
        }
        let stdin = ch.stdin.take()?;
        Some(Term { child: ch, stdin, rx, repo: repo.to_string(), lines: vec![], cur: String::new(), cr: false, input: String::new(), caret: 0, hist: vec![], hidx: 0, focus: true })
    }

    fn pump(&mut self) {
        while let Ok(s) = self.rx.try_recv() {
            let mut it = s.chars().peekable();
            while let Some(c) = it.next() {
                match c {
                    '\x1b' => if it.peek() == Some(&'[') { it.next(); while let Some(d) = it.next() { if d.is_ascii_alphabetic() { break; } } }, // colour codes etc.
                    '\r' => self.cr = true,
                    '\n' => { self.cr = false; self.lines.push(std::mem::take(&mut self.cur)); }
                    c => { if self.cr { self.cur.clear(); self.cr = false; } self.cur.push(c); } // lone \r: progress output rewrites the line
                }
            }
        }
        if self.lines.len() > MAX_LINES { self.lines.drain(..MAX_LINES / 5); }
    }
}

impl Drop for Term {
    fn drop(&mut self) { crate::git::kill_tree(&mut self.child); } // the shell and whatever it started
}

impl App {
    // bottom panel under the history; added before the central panel so it sits between the side panels
    pub(super) fn term_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let Some(t) = self.term.as_mut() else { return };
        t.pump();
        let text = self.settings.text;
        let frame = egui::Frame::new().fill(WELL).stroke(Stroke::new(1.0, LINE));
        egui::Panel::bottom("term").frame(frame).resizable(true).default_size(210.0).min_size(90.0).show(ui, |ui| {
            // title bar: its own strip with a hairline under it, the close icon on the right
            egui::Frame::new().fill(BAR).inner_margin(egui::Margin { left: 10, right: 4, top: 2, bottom: 2 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(ic::TERM).font(icon(12.0)).color(dim(text)));
                    ui.label(RichText::new("Terminal").font(disp(T_B)));
                    ui.label(RichText::new(&t.repo).size(T_S).color(dim(text)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(ui, ic::CLOSE, "Close the terminal (ends the shell)", true) { acts.push(Act::Terminal); }
                    });
                });
            });
            { let r = ui.min_rect(); ui.painter().line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, LINE)); }
            // typing happens on the last line, after the shell's prompt, with a block cursor; a click anywhere in the output gives it the keyboard
            let accent = self.settings.accent;
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                let area = ui.max_rect();
                let id = ui.make_persistent_id("term-keys");
                // registered every frame (focus only, no clicks, so output text stays selectable), or egui drops focus on an unknown id
                ui.interact(area, id, Sense::focusable_noninteractive()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Terminal, true, "Terminal"));
                let clicked_in = ui.input(|i| i.pointer.primary_clicked() && i.pointer.interact_pos().is_some_and(|p| area.contains(p)));
                if t.focus || clicked_in { ui.memory_mut(|m| m.request_focus(id)); t.focus = false; }
                let focused = ui.memory(|m| m.has_focus(id));
                if focused {
                    // keep arrows, Tab and Esc for the terminal instead of moving focus between widgets
                    ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
                    for ev in ui.input(|i| i.events.clone()) { t.key(ev); }
                }
                let font = FontId::monospace(ui.text_style_height(&TextStyle::Monospace) - 3.0);
                let rh = ui.fonts_mut(|f| f.row_height(&font)) + 2.0;
                let n = t.lines.len() + 1; // the last row is the prompt being typed on
                egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show_rows(ui, rh, n, |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for i in range {
                        if let Some(s) = t.lines.get(i) {
                            let mut job = egui::text::LayoutJob::default();
                            match s.strip_prefix(TYPED).and_then(|s| s.split_once(TYPED)) { // prompt in text colour, the command in accent, as while typing
                                Some((prompt, cmd)) => { job.append(prompt, 0.0, egui::TextFormat::simple(font.clone(), text)); job.append(cmd, 0.0, egui::TextFormat::simple(font.clone(), accent)); }
                                None => job.append(s, 0.0, egui::TextFormat::simple(font.clone(), text)),
                            }
                            ui.add(egui::Label::new(job).extend());
                            continue;
                        }
                        // prompt + what is being typed, then the block cursor over the character at the caret
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), rh), Sense::hover());
                        let p = ui.painter();
                        let mut job = egui::text::LayoutJob::default();
                        job.append(&t.cur, 0.0, egui::TextFormat::simple(font.clone(), text));
                        job.append(&t.input, 0.0, egui::TextFormat::simple(font.clone(), accent));
                        let g = p.layout_job(job);
                        let before: String = t.cur.chars().chain(t.input.chars().take(t.caret)).collect();
                        let cx = rect.left() + p.layout_no_wrap(before, font.clone(), text).size().x;
                        let under = t.input.chars().nth(t.caret).unwrap_or(' ');
                        let cw = p.layout_no_wrap(under.to_string(), font.clone(), text).size().x.max(4.0);
                        p.galley(rect.left_top(), g, text);
                        let cell = Rect::from_min_size(Pos2::new(cx, rect.top()), Vec2::new(cw, rh));
                        let on = (ui.input(|i| i.time) * 1.8) as i64 % 2 == 0;
                        if focused && on { p.rect_filled(cell, 0.0, accent); p.text(cell.left_top(), Align2::LEFT_TOP, under, font.clone(), INK); }
                        else if !focused { p.rect_stroke(cell, 0.0, Stroke::new(1.0, dim(accent)), egui::StrokeKind::Inside); } // hollow block: click to type
                        if focused { ui.ctx().request_repaint_after(Duration::from_millis(280)); }
                    }
                });
            });
        });
    }
}

// a typed line is stored as TYPED prompt TYPED command, so the command can be drawn in the accent colour; never appears in shell output
const TYPED: &str = "\u{1}";

impl Term {
    // one keyboard event while the terminal has the keyboard: edit the line, run it on Enter, walk the history with Up/Down
    fn key(&mut self, ev: egui::Event) {
        use egui::{Event, Key};
        let len = self.input.chars().count();
        let at = |s: &str, c: usize| s.char_indices().nth(c).map_or(s.len(), |x| x.0); // char index -> byte index
        match ev {
            Event::Text(s) | Event::Paste(s) => {
                let s: String = s.chars().filter(|c| !c.is_control()).collect();
                let b = at(&self.input, self.caret); self.input.insert_str(b, &s); self.caret += s.chars().count();
            }
            Event::Key { key, pressed: true, modifiers, .. } => match key {
                Key::Enter => {
                    let line = std::mem::take(&mut self.input); self.caret = 0;
                    // the prompt and the command become one finished line, as in a real console
                    self.lines.push(format!("{TYPED}{}{TYPED}{line}", std::mem::take(&mut self.cur)));
                    if !line.trim().is_empty() && self.hist.last() != Some(&line) { self.hist.push(line.clone()); }
                    self.hidx = self.hist.len();
                    let _ = write!(self.stdin, "{line}{NL}"); let _ = self.stdin.flush();
                }
                Key::Backspace if self.caret > 0 => { let b = at(&self.input, self.caret - 1); self.input.remove(b); self.caret -= 1; }
                Key::Delete if self.caret < len => { let b = at(&self.input, self.caret); self.input.remove(b); }
                Key::ArrowLeft => self.caret = self.caret.saturating_sub(1),
                Key::ArrowRight => self.caret = (self.caret + 1).min(len),
                Key::Home => self.caret = 0,
                Key::End => self.caret = len,
                Key::Escape => { self.input.clear(); self.caret = 0; }
                Key::ArrowUp if self.hidx > 0 => { self.hidx -= 1; self.input = self.hist[self.hidx].clone(); self.caret = self.input.chars().count(); }
                Key::ArrowDown if self.hidx < self.hist.len() => {
                    self.hidx += 1; self.input = self.hist.get(self.hidx).cloned().unwrap_or_default(); self.caret = self.input.chars().count();
                }
                Key::L if modifiers.ctrl => self.lines.clear(), // clear the screen, like cls
                _ => {}
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;
    fn press(t: &mut Term, k: egui::Key) { t.key(egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }); }
    #[test] fn editing_and_history() {
        let ctx = egui::Context::default();
        let Some(mut t) = Term::start(".", &ctx) else { return }; // no shell: nothing to test
        t.key(egui::Event::Text("gt status".into()));
        for _ in 0..8 { press(&mut t, egui::Key::ArrowLeft); }
        t.key(egui::Event::Text("i".into()));
        assert_eq!((t.input.as_str(), t.caret), ("git status", 2));
        press(&mut t, egui::Key::End); press(&mut t, egui::Key::Backspace);
        assert_eq!(t.input, "git statu");
        t.input = "git status".into(); press(&mut t, egui::Key::Enter);
        assert!(t.input.is_empty() && t.lines.last().unwrap().ends_with("git status"));
        press(&mut t, egui::Key::ArrowUp);
        assert_eq!((t.input.as_str(), t.caret), ("git status", 10));
        t.key(egui::Event::Text("é".into())); press(&mut t, egui::Key::Backspace); // multi-byte characters
        assert_eq!(t.input, "git status");
    }
}
