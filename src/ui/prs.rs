// Pull requests: the sidebar section, one pull request's page, and the form for a new one.
use super::*;

const PAGE_W: f32 = 760.0; // text wider than this is hard to read

fn state_icon(pr: &Pr) -> char { match pr.state { "merged" => ic::MERGE, "closed" => ic::CLOSE, _ => ic::PR } }
fn title_of(pr: &Pr) -> String { // GitLab and Forgejo mark a draft in the title itself
    let t = pr.title.to_lowercase(); let marked = ["draft", "[draft", "wip", "[wip"].iter().any(|p| t.starts_with(p));
    if pr.draft && !marked { format!("Draft: {}", pr.title) } else { pr.title.clone() }
}
// a tinted strip: an icon and what the user should know, with anything that helps below it
fn notice(ui: &mut egui::Ui, g: char, col: Color32, msg: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(col.gamma_multiply(0.12)).corner_radius(5.0).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| { ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| { ui.label(RichText::new(g).font(icon(15.0)).color(col)); ui.vertical(|ui| { ui.label(msg); add(ui); }); }); });
}
// what went wrong, and the button that helps
fn problem(ui: &mut egui::Ui, e: &GErr, remote: &str, retry: Act, acts: &mut Vec<Act>) {
    let login = e.code == "login"; // not a failure, only a step that is still missing
    notice(ui, if login { ic::CLOUD } else { ic::WARN }, if login { ui.visuals().hyperlink_color } else { DANGER }, &e.msg, |ui| {
        if login { if ui.button("Sign in").on_hover_text("Git's credential helper asks for the login and keeps it").clicked() { acts.push(Act::PrLoad(remote.into(), true)); } }
        else if ui.button("Try again").clicked() { acts.push(retry); }
    });
}
fn check_look(c: Ci, s: &Settings) -> (char, Color32, &'static str) {
    match c { Ci::Failed => (ic::CLOSE, DANGER, "failed"), Ci::Running => (ic::CLOCK, s.accent, "running"), Ci::Passed => (ic::CHECK, s.add, "passed"), Ci::Skipped => (ic::REMOVE, dim(s.text), "skipped or optional") }
}
// "2 failed, 5 passed"
fn check_sum(v: &[Check], s: &Settings) -> String {
    [Ci::Failed, Ci::Running, Ci::Passed, Ci::Skipped].iter().filter_map(|k| { let n = v.iter().filter(|c| c.state == *k).count(); (n > 0).then(|| format!("{n} {}", check_look(*k, s).2)) }).collect::<Vec<_>>().join(", ")
}
// "2 checks failed", and the rest in short; v is sorted worst first
fn check_head(v: &[Check], s: &Settings) -> (String, String) {
    let worst = v[0].state; let n = v.iter().filter(|c| c.state == worst).count(); let pl = if n == 1 { "" } else { "s" };
    let rest: Vec<Check> = v.iter().filter(|c| c.state != worst).cloned().collect();
    (match worst { Ci::Failed => format!("{n} check{pl} failed"), Ci::Running => format!("{n} check{pl} running"), Ci::Passed => "Checks passed".into(), Ci::Skipped => "Checks were skipped".into() }, check_sum(&rest, s))
}
// a raised box around one task: deciding about the pull request, or writing a review
fn card(ui: &mut egui::Ui, fill: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(fill).stroke(Stroke::new(1.0, Color32::from_white_alpha(22))).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| { ui.set_width(ui.available_width()); add(ui) });
}
// a state or a branch as a chip; a long name is shortened and shown whole on hover
fn chip(ui: &mut egui::Ui, g: char, text: &str, bg: Color32, fg: Color32) {
    let f = FontId::proportional(T_B); let short = fit_mid(ui.painter(), text, 260.0, &f); let whole = short == text;
    let t = ui.painter().layout_no_wrap(short, f, fg);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(t.size().x + 34.0, 26.0), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect_filled(rect, 5.0, bg); draw_icon(ui.painter(), Pos2::new(rect.left() + 15.0, rect.center().y), g, 13.0, fg);
    ui.painter().galley(Pos2::new(rect.left() + 26.0, rect.center().y - t.size().y / 2.0), t, fg);
    if !whole { r.on_hover_text(text); }
}
// one entry of a conversation: who, what they did and when, then the text beside the avatar
fn message(ui: &mut egui::Ui, c: &Comment, s: &Settings) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover()); avatar(ui.painter(), rect.center(), 13.0, &c.author, true);
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&c.author).font(strong(T_B)));
                match c.verb { "approved" => ui.label(RichText::new(format!("{}  approved", ic::CHECK)).color(s.add)), "requested changes" => ui.label(RichText::new(format!("{}  requested changes", ic::WARN)).color(DANGER)), v => ui.label(RichText::new(v).weak()) };
                ui.label(RichText::new(ago(&c.date)).weak());
            });
            if !c.body.trim().is_empty() { ui.label(c.body.trim()); }
        });
    });
}
fn well(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) { egui::Frame::new().fill(WELL).corner_radius(5.0).inner_margin(4.0).show(ui, |ui| { ui.set_width(ui.available_width()); add(ui) }); }

impl App {
    // ----- sidebar -----
    pub(super) fn pr_section(&self, ui: &mut egui::Ui, f: &str, acts: &mut Vec<Act>) {
        let forges = &self.t.snap.forges; if forges.is_empty() { return; }
        let n: usize = self.t.prs.values().filter(|l| !l.closed).filter_map(|l| l.res.as_ref()?.as_ref().ok()).map(|v| v.len()).sum();
        if !self.sec_head(ui, "PULL REQUESTS", if n > 0 { n.to_string() } else { String::new() }, acts) { return; }
        let indent = if forges.len() > 1 { 24.0 } else { 8.0 }; // one step in when each remote has its own row
        for fg in forges {
            let rm = &fg.remote; let list = self.t.prs.get(rm);
            if forges.len() > 1 { // several remotes: each opens on its own, so only the ones looked at are asked
                let key = format!("PR:{rm}"); let open = self.open_secs.contains(&key);
                if left::side_row(ui, 8.0, if open { ic::DOWN } else { ic::RIGHT }, rm, None, self.settings.accent, false).on_hover_text(format!("{} on {}", fg.path, fg.host())).clicked() { acts.push(Act::Sec(key)); }
                if !open { continue; }
            }
            let Some(list) = list else { acts.push(Act::PrLoad(rm.clone(), false)); continue };
            ui.push_id(("prs", rm), |ui| {
                let new = ui.add_enabled_ui(self.busy.is_none(), |ui| left::side_row(ui, indent, ic::ADD, "New pull request", None, self.settings.accent, false)).inner;
                if new.on_hover_text(format!("Open a pull request from {}", self.br())).clicked() { acts.push(Act::PrNew(rm.clone())); }
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0; ui.add_space((16.0 + indent).min(ui.available_width() - 165.0)); // in line with the row icons, unless the toggle and the reload button need the room
                    let hit = seg(ui, self.settings.accent, &[(ic::PR, "Open", !list.closed), (ic::CHECK, "Closed", list.closed)], false);
                    if let Some(i) = hit && (i == 1) != list.closed { acts.push(Act::PrClosed(rm.clone(), i == 1)); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { ui.add_space(3.0);
                        if list.loading { ui.add_sized(Vec2::splat(30.0), egui::Spinner::new().size(14.0)); } else if icon_btn(ui, ic::RELOAD, "Reload pull requests", true) { acts.push(Act::PrLoad(rm.clone(), false)); } });
                });
                let note = |ui: &mut egui::Ui, t: &str| { ui.horizontal(|ui| { ui.add_space(36.0 + indent); ui.label(RichText::new(t).size(T_S).weak()); }); };
                match &list.res {
                    None => {}
                    Some(Err(e)) => { egui::Frame::new().inner_margin(egui::Margin { left: 16 + indent as i8, right: 10, top: 2, bottom: 6 }).show(ui, |ui| problem(ui, e, rm, Act::PrLoad(rm.clone(), false), acts)); }
                    Some(Ok(v)) if v.is_empty() => note(ui, if list.closed { "No closed pull requests" } else { "No open pull requests" }),
                    Some(Ok(v)) => {
                        let shown: Vec<&Pr> = v.iter().filter(|p| f.is_empty() || format!("#{} {} {} {}", p.num, p.title, p.author, p.source).to_lowercase().contains(f)).collect();
                        if shown.is_empty() { note(ui, "None match the filter"); }
                        for pr in shown { self.pr_row(ui, pr, indent, acts); }
                    }
                }
            });
        }
    }
    fn pr_row(&self, ui: &mut egui::Ui, pr: &Pr, indent: f32, acts: &mut Vec<Act>) {
        let on = matches!(&self.t.page, Page::Pr(p) if p.pr.num == pr.num && p.pr.forge.remote == pr.forge.remote);
        let r = left::side_row(ui, indent, state_icon(pr), &format!("#{} {}", pr.num, title_of(pr)), None, self.settings.accent, on)
            .on_hover_text(format!("{}\n{}, by {}, updated {}\n{} into {}", title_of(pr), cap(pr.state), pr.author, ago(&pr.updated), pr.source, pr.target));
        if r.clicked() { acts.push(Act::PrOpen(Box::new(pr.clone()))); }
        r.context_menu(|ui| {
            if menu_item(ui, "Check out", self.busy.is_none(), false) { acts.push(Act::Run("Checkout", Op::PrCheckout(pr.clone()))); }
            if menu_item(ui, "Open in browser", true, false) { acts.push(Act::Browse(pr.url())); }
            if menu_item(ui, "Copy link", true, false) { acts.push(Act::Copy(pr.url())); }
        });
    }

    // ----- one pull request -----
    pub(super) fn pr_page(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let Page::Pr(page) = &self.t.page else { return };
        let (pr, page) = (page.pr.clone(), page.clone()); let key = (pr.forge.remote.clone(), pr.num);
        let (accent, text, idle, raised) = (self.settings.accent, self.settings.text, self.busy.is_none(), self.settings.panel);
        let mut draft = self.t.drafts.get(&key).cloned().unwrap_or_default();
        let head = |ui: &mut egui::Ui, t: &str, n: Option<usize>| { ui.add_space(22.0); ui.horizontal(|ui| { ui.label(RichText::new(t).font(disp(T_H))); if let Some(n) = n { ui.label(RichText::new(n.to_string()).weak()); } }); ui.add_space(4.0); };
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            if icon_btn(ui, ic::BACK, "Back to the graph", true) { acts.push(Act::PrClose); }
            ui.label(RichText::new(format!("Pull request #{}", pr.num)).font(disp(T_B)).color(accent));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if page.loading { ui.add_sized(Vec2::splat(30.0), egui::Spinner::new().size(14.0)); } else if icon_btn(ui, ic::RELOAD, "Reload this pull request", true) { acts.push(Act::PrOpen(Box::new(pr.clone()))); }
                if ui.button("Open in browser").clicked() { acts.push(Act::Browse(pr.url())); }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(RichText::new(format!("{} on {}", pr.forge.path, pr.forge.host())).size(T_S).weak()).truncate())); // gets the room that is left
            });
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_salt(("pr", &key)).auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 4, bottom: 24 }).show(ui, |ui| {
                ui.set_width(ui.available_width().min(PAGE_W));
                ui.label(RichText::new(&pr.title).font(disp(20.0))); ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let (label, col) = match pr.state { "open" if pr.draft => ("Draft".into(), dim(text)), "open" => (cap(pr.state), self.settings.add), "merged" => (cap(pr.state), accent), _ => (cap(pr.state), DANGER) };
                    chip(ui, state_icon(&pr), &label, col.gamma_multiply(0.18), col);
                    chip(ui, ic::BRANCH, &pr.source, Color32::from_white_alpha(12), text);
                    ui.label(RichText::new(if pr.fork { "from a fork, into" } else { "into" }).weak());
                    chip(ui, ic::BRANCH, &pr.target, Color32::from_white_alpha(12), text);
                    ui.label(RichText::new(format!("by {}, updated {}", pr.author, ago(&pr.updated))).weak());
                });
                ui.add_space(10.0);
                // what was loaded is what gets merged or reviewed, so those wait until the page is up to date
                let ready = idle && !page.loading && page.err.is_none() && page.files.is_some();
                let send = |acts: &mut Vec<Act>, name: &'static str, a: PrAct| acts.push(Act::Run(name, Op::PrAct(pr.clone(), a)));
                let reload = || Act::PrOpen(Box::new(pr.clone()));
                if let Some(e) = &page.err { problem(ui, e, &key.0, reload(), acts); ui.add_space(6.0); }
                card(ui, raised, |ui| {
                match &page.checks {
                    None => if page.loading { ui.horizontal(|ui| { ui.add(egui::Spinner::new().size(14.0)); ui.label(RichText::new("Loading checks").weak()); }); ui.add_space(6.0); },
                    Some(Err(e)) => { ui.label(RichText::new("The checks could not be read").font(strong(T_B))); problem(ui, e, &key.0, reload(), acts); ui.add_space(6.0); }
                    Some(Ok(v)) if v.is_empty() => { ui.label(RichText::new("No checks ran on the last commit").weak()); ui.add_space(6.0); }
                    Some(Ok(v)) => {
                        let mut st = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.make_persistent_id(("checks", &key)), v[0].state == Ci::Failed);
                        let ((g, col, _), (title, rest)) = (check_look(v[0].state, &self.settings), check_head(v, &self.settings));
                        let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click()); let r = r.on_hover_cursor(HAND);
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{title}, {rest}")));
                        let (p, cy) = (ui.painter_at(rect), rect.center().y); if r.hovered() || r.has_focus() { p.rect_filled(rect, 5.0, HOVER); }
                        draw_icon(&p, Pos2::new(rect.left() + 9.0, cy), g, 16.0, col);
                        let t = p.text(Pos2::new(rect.left() + 26.0, cy), Align2::LEFT_CENTER, title, strong(T_B), text);
                        p.with_clip_rect(rect.with_max_x(rect.right() - 24.0)).text(Pos2::new(t.right() + 10.0, cy), Align2::LEFT_CENTER, rest, FontId::proportional(T_B), dim(text));
                        draw_icon(&p, Pos2::new(rect.right() - 11.0, cy), if st.is_open() { ic::DOWN } else { ic::RIGHT }, 11.0, dim(text));
                        if r.clicked() { st.toggle(ui); }
                        st.show_body_unindented(ui, |ui| { ui.spacing_mut().item_spacing.y = 0.0; for c in v {
                            let (g, col, what) = check_look(c.state, &self.settings);
                            ui.horizontal(|ui| {
                                ui.add_space(26.0); ui.label(RichText::new(g).font(icon(12.0)).color(col));
                                if c.url.is_empty() { ui.label(&c.name); } else if ui.link(RichText::new(&c.name).color(text)).on_hover_text("Open its log in the browser").clicked() { acts.push(Act::Browse(c.url.clone())); }
                                ui.label(RichText::new(what).size(T_S).weak());
                            });
                        } });
                        ui.add_space(6.0);
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if pr.state == "open" {
                        let on = ready && !pr.draft;
                        ui.add_enabled_ui(on, |ui| {
                            let r = egui::containers::menu::MenuButton::from_button(primary(format!("Merge  {}", ic::DOWN), on, accent)).ui(ui, |ui| {
                                for (how, label, what) in [("merge", "Merge", "joined with a merge commit"), ("squash", "Squash and merge", "added as one single commit"), ("rebase", "Rebase and merge", "replayed one by one, without a merge commit")] {
                                    if how == "rebase" && pr.forge.kind == 'a' { continue; } // GitLab decides that per project
                                    if menu_item(ui, format!("{label}..."), true, false) {
                                        let what = if pr.forge.kind == 'a' && how == "merge" { "merged the way the project is set up" } else { what };
                                        let mut body = vec![B::P(format!("Merge #{} into {} on {}? Its commits are {what}.", pr.num, pr.target, pr.forge.host())), B::Weak("This changes the branch on the server, for everyone.".into())];
                                        match &page.checks { Some(Ok(v)) if v.iter().any(|c| c.state <= Ci::Running) => body.insert(0, B::P(format!("Not all checks have passed: {}.", check_sum(v, &self.settings)))),
                                            Some(Err(_)) => body.insert(0, B::P("The checks could not be read, so they may be failing.".into())), _ => {} }
                                        acts.push(Act::Popup(confirm("Merge pull request?", body, label, "Merge pull request", Op::PrAct(pr.clone(), PrAct::Merge(how)))));
                                    }
                                }
                            }).0;
                            r.on_disabled_hover_text(if pr.draft { "This is a draft: mark it as ready first" } else { "Wait until the pull request is loaded" });
                        });
                    }
                    if pr.state == "open" && pr.draft && ui.add_enabled(ready, primary("Mark as ready", ready, accent)).on_hover_text("No longer a draft: it can be reviewed and merged").clicked() { send(acts, "Mark as ready", PrAct::Ready); }
                    if ui.add_enabled(idle, egui::Button::new("Check out")).on_hover_text("Switch to this pull request's branch to try it here").clicked() { acts.push(Act::Run("Checkout", Op::PrCheckout(pr.clone()))); }
                    if pr.state == "open" && ui.add_enabled(ready, egui::Button::new(RichText::new("Close...").color(DANGER)).frame(false)).clicked() {
                        acts.push(Act::Popup(confirm("Close pull request?", vec![B::P(format!("Close #{} without merging it? You can reopen it later.", pr.num))], "Close pull request", "Close pull request", Op::PrAct(pr.clone(), PrAct::Close))));
                    }
                    if pr.state == "closed" && ui.add_enabled(ready, egui::Button::new("Reopen")).clicked() { send(acts, "Reopen pull request", PrAct::Reopen); }
                });
                });
                ui.add_space(16.0);
                if pr.body.trim().is_empty() { ui.label(RichText::new("No description").weak()); } else { ui.label(pr.body.trim()); }
                match &page.files {
                    None => if page.loading { head(ui, "Changed files", None); ui.horizontal(|ui| { ui.add(egui::Spinner::new().size(14.0)); ui.label(RichText::new("Loading files and comments").weak()); }); },
                    Some(Err(e)) => { head(ui, "Changed files", None); problem(ui, e, &key.0, reload(), acts); }
                    Some(Ok((base, v))) => {
                        head(ui, "Changed files", Some(v.len()));
                        if v.is_empty() { ui.label(RichText::new("No files changed").weak()); }
                        else { well(ui, |ui| { ui.spacing_mut().item_spacing.y = 0.0; self.entry_list(ui, v, 'p', &Src::Pr(base.clone(), pr.head.clone()), acts); }); }
                    }
                }
                match &page.comments {
                    None => {}
                    Some(Err(e)) => { head(ui, "Conversation", None); problem(ui, e, &key.0, reload(), acts); }
                    Some(Ok(v)) => {
                        head(ui, "Conversation", (!v.is_empty()).then_some(v.len()));
                        if v.is_empty() { ui.label(RichText::new("No comments yet").weak()); }
                        for (i, c) in v.iter().enumerate() {
                            let Some(t) = &c.thread else { message(ui, c, &self.settings); ui.add_space(12.0); continue };
                            if v[..i].iter().any(|x| x.thread.as_ref() == Some(t)) { continue; } // already shown with the comment that started it
                            card(ui, WELL, |ui| {
                                ui.horizontal(|ui| { ui.label(RichText::new(ic::CHAT).font(icon(14.0)).color(dim(text))); ui.add(egui::Label::new(RichText::new(&c.at).monospace().color(dim(text))).truncate()); });
                                ui.add_space(4.0);
                                for x in v.iter().filter(|x| x.thread.as_ref() == Some(t)) { message(ui, x, &self.settings); ui.add_space(6.0); }
                                ui.horizontal(|ui| { ui.add_space(34.0); if ui.add_enabled(ready, egui::Button::new("Reply...")).clicked() { acts.push(Act::Reply(t.clone())); } });
                            });
                            ui.add_space(12.0);
                        }
                    }
                }
                head(ui, "Your review", None);
                card(ui, raised, |ui| {
                let url = pr.url(); let lines = self.reviews.get(&url).cloned().unwrap_or_default();
                for (i, q) in lines.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(ic::CHAT).font(icon(14.0)).color(accent));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_btn(ui, ic::TRASH, "Remove this comment from your review", idle) { acts.push(Act::Unreview(url.clone(), i)); }
                            if q.head != pr.head { ui.label(RichText::new("written before the last push").size(T_S).weak()); }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(RichText::new(format!("{}:{}", q.at.file, q.at.key().1)).monospace().color(dim(text))).truncate()));
                        });
                    });
                    ui.horizontal_top(|ui| { ui.add_space(22.0); ui.vertical(|ui| ui.label(&q.text)); }); ui.add_space(10.0);
                }
                ui.add(egui::TextEdit::multiline(&mut draft).hint_text("Write a comment").margin(egui::Margin::symmetric(8, 7)).desired_rows(4).desired_width(f32::INFINITY));
                ui.add_space(6.0);
                let msg = draft.trim().to_string(); let (some, open, n) = (ready && !msg.is_empty(), pr.state == "open", lines.len());
                let base = match &page.files { Some(Ok((b, _))) => b.clone(), _ => String::new() };
                let review = |v| PrAct::Review(v, msg.clone(), base.clone(), lines.clone());
                let with = if n == 0 { String::new() } else { format!(". Sends your {n} line comment{} with it", if n == 1 { "" } else { "s" }) };
                ui.horizontal_wrapped(|ui| {
                    let on = some || ready && n > 0;
                    if ui.add_enabled(on, primary(if n > 0 { "Send review" } else { "Comment" }, on, accent)).on_hover_text(format!("Without approving or asking for changes{with}")).on_disabled_hover_text("Write a comment first").clicked() {
                        if n > 0 { send(acts, "Send review", review(Verdict::Comment)); } else { send(acts, "Comment", PrAct::Comment(msg.clone())); }
                    }
                    if open && ui.add_enabled(ready, egui::Button::new(RichText::new(format!("{}  Approve", ic::CHECK)).color(if ready { self.settings.add } else { text }))).on_hover_text(format!("Approve these changes. The comment is optional{with}")).clicked() { send(acts, "Approve", review(Verdict::Approve)); }
                    if open && ui.add_enabled(some, egui::Button::new("Request changes")).on_hover_text(format!("Ask for changes before this is merged{with}")).on_disabled_hover_text("Write what should change first").clicked() { send(acts, "Request changes", review(Verdict::RequestChanges)); }
                });
                });
            });
        });
        if draft.is_empty() { self.t.drafts.remove(&key); } else { self.t.drafts.insert(key, draft); }
    }

    // ----- a comment on a line of the diff -----
    pub(super) fn line_note_ui(&mut self, ctx: &egui::Context) {
        if self.popup.is_some() || self.busy.is_some() { return; } // it blocks what is behind it, so it steps aside; the text stays
        let Some(mut n) = self.t.note.take() else { return }; let accent = self.settings.accent;
        let there = match (&n.at, &self.t.page) { (Some(at), _) => self.on_line(at), (_, Page::Pr(p)) => p.comments.iter().flatten().flatten().filter(|c| c.thread == n.to).cloned().collect(), _ => vec![] };
        let mut threads: Vec<(Thread, String)> = vec![]; for c in &there { if let Some(t) = &c.thread && !threads.iter().any(|x| x.0 == *t) { threads.push((t.clone(), c.author.clone())); } }
        let (mut send, mut keep, mut cancel) = (false, false, false);
        let m = egui::Modal::new(egui::Id::unique("line_note")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20.0)).show(ctx, |ui| {
            ui.set_width(520.0);
            let (title, file) = match &n.at { Some(at) => { let (side, line) = at.key(); (format!("Comment on line {line}{}", if side == '-' { " (removed)" } else { "" }), &at.file) } None => ("Reply".into(), &n.to.as_ref().unwrap().file) }; // without a line there is always a conversation
            ui.label(RichText::new(title).font(disp(T_H))); ui.add(egui::Label::new(RichText::new(file).monospace().color(dim(self.settings.text))).truncate()); ui.add_space(10.0);
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| for c in &there {
                message(ui, c, &self.settings); ui.add_space(8.0);
            });
            if n.at.is_some() && !threads.is_empty() { ui.horizontal_wrapped(|ui| {
                for (t, who) in &threads { ui.radio_value(&mut n.to, Some(t.clone()), format!("Reply to {who}")); }
                ui.radio_value(&mut n.to, None, "New conversation");
            }); ui.add_space(4.0); }
            let r = ui.add(egui::TextEdit::multiline(&mut n.text).hint_text("Write a comment").margin(egui::Margin::symmetric(8, 7)).desired_rows(5).desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) { r.request_focus(); }
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (on, reply) = (!n.text.trim().is_empty(), n.to.is_some());
                cancel = ui.button("Cancel").clicked();
                keep = ui.add_enabled(on && !reply, egui::Button::new("Add to review")).on_hover_text("Keep it until you send your review, at the bottom of the pull request").on_disabled_hover_text(if reply { "Replies are sent right away" } else { "Write a comment first" }).clicked();
                send = ui.add_enabled(on, primary(if reply { "Reply" } else { "Comment now" }, on, accent)).clicked();
            });
        });
        if cancel || m.should_close() && n.text.trim().is_empty() { return; } // Escape or a click outside never drops written text
        let text = n.text.trim().to_string();
        if let (true, Some(at)) = (keep, &n.at) { self.reviews.entry(n.pr.url()).or_default().push(Pending { head: n.pr.head.clone(), at: at.clone(), text }); self.save_reviews(); return; }
        let act = match (&n.to, &n.at) { (Some(t), _) => PrAct::Reply(t.clone(), text), (_, Some(at)) => PrAct::Line(at.clone(), text), _ => return };
        let op = send.then(|| Op::PrAct(n.pr.clone(), act)); self.t.note = Some(n);
        if let Some(op) = op { self.run("Comment on line", op); }
    }

    // ----- a new one -----
    pub(super) fn pr_form(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let (branch, idle, accent) = (self.br(), self.busy.is_none(), self.settings.accent);
        let Some(forge) = self.t.snap.forges.iter().find(|f| f.remote == self.t.form.remote).cloned() else { acts.push(Act::PrClose); return };
        let targets: Vec<String> = self.t.snap.refs.iter().filter(|b| b.remote.as_deref() == Some(forge.remote.as_str())).map(|b| b.short.clone()).collect();
        let up = self.t.snap.head.upstream.clone(); let form = &mut self.t.form;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            if icon_btn(ui, ic::BACK, "Back to the graph (what you typed is kept)", true) { acts.push(Act::PrClose); }
            ui.label(RichText::new("New pull request").font(disp(T_B)).color(accent));
            ui.add(egui::Label::new(RichText::new(format!("{} on {}", forge.path, forge.host())).size(T_S).weak()).truncate());
        });
        egui::ScrollArea::vertical().id_salt("pr_form").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width().min(PAGE_W));
                let label = |ui: &mut egui::Ui, t: &str| ui.label(RichText::new(t).font(disp(T_B))).id;
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Merge").weak()); chip(ui, ic::BRANCH, &branch, Color32::from_white_alpha(12), self.settings.text); ui.label(RichText::new("into").weak());
                    egui::ComboBox::from_id_salt("pr_target").width(220.0).selected_text(if form.target.is_empty() { "Choose a branch" } else { form.target.as_str() })
                        .icon(|ui, rect, v, _| { ui.painter().text(rect.center(), Align2::CENTER_CENTER, ic::DOWN, icon(11.0), v.text_color()); })
                        .show_ui(ui, |ui| for t in &targets { ui.selectable_value(&mut form.target, t.clone(), t); });
                });
                if targets.is_empty() { notice(ui, ic::WARN, DANGER, &format!("No branches of {} are known yet. Fetch first.", forge.remote), |_| {}); }
                let same = up.map_or(branch == form.target, |u| u == format!("{}/{}", forge.remote, form.target)); // also a branch that tracks the target
                if same { notice(ui, ic::WARN, DANGER, &format!("{branch} is linked to {}, the branch you are merging into. Create a new branch for your commits first.", form.target), |_| {}); }
                ui.add_space(14.0); let id = label(ui, "Title");
                ui.add(egui::TextEdit::singleline(&mut form.title).hint_text("What this changes").margin(egui::Margin::symmetric(8, 7)).desired_width(f32::INFINITY)).labelled_by(id);
                ui.add_space(10.0); let id = label(ui, "Description");
                ui.add(egui::TextEdit::multiline(&mut form.body).hint_text("Why, and how to test it (optional)").margin(egui::Margin::symmetric(8, 7)).desired_rows(10).desired_width(f32::INFINITY)).labelled_by(id);
                ui.add_space(8.0);
                ui.checkbox(&mut form.draft, "Draft: not ready to be merged yet");
                ui.add_space(12.0);
                let on = idle && !same && !form.title.trim().is_empty() && !form.target.is_empty();
                if ui.add_enabled(on, primary("Create pull request", on, accent)).on_disabled_hover_text("Needs a title and a different target branch").clicked() {
                    acts.push(Act::Run("Create pull request", Op::PrCreate { forge: forge.clone(), target: form.target.clone(), title: form.title.trim().into(), body: form.body.trim().into(), draft: form.draft }));
                }
                ui.label(RichText::new(format!("{branch} is pushed first if the remote does not have all its commits.")).size(T_S).weak());
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn check_heads() {
        let s = Settings::default(); let c = |st| Check { name: String::new(), state: st, url: String::new() };
        let h = |v: &[Ci]| { let (a, b) = check_head(&v.iter().map(|x| c(*x)).collect::<Vec<_>>(), &s); format!("{a}|{b}") };
        assert_eq!(h(&[Ci::Failed, Ci::Failed, Ci::Running, Ci::Passed]), "2 checks failed|1 running, 1 passed");
        assert_eq!(h(&[Ci::Running]), "1 check running|"); assert_eq!(h(&[Ci::Passed, Ci::Skipped]), "Checks passed|1 skipped or optional");
    }
}
