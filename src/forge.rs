// Pull requests on GitHub, GitLab (its merge requests) and Forgejo / Gitea, through their web APIs.
// HTTP goes through the `curl` program and logins come from git's credential helper, so the app never stores a secret.
use crate::git::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;

// a remote on a web host. kind: 'g' GitHub, 'a' GitLab, 'f' Forgejo, 'c' not known yet (see `resolve`); web: "https://host[:port]"; path: "owner/repo"
#[derive(Clone, Debug, PartialEq)]
pub struct Forge { pub kind: char, pub remote: String, pub web: String, pub path: String }
#[derive(Clone, Debug)]
pub struct Pr {
    pub forge: Forge, pub num: u64, pub title: String, pub body: String, pub author: String, pub state: &'static str, pub draft: bool, // state: open, closed, merged
    pub source: String, pub target: String, pub fork: bool, pub head: String, pub base: String, pub updated: String, // head, base: commit hashes
    pub start: String, pub id: String, // what only GitLab (the target's tip when last pushed) and only GitHub (its GraphQL id) want back
}
#[derive(Clone)]
pub struct Comment { pub author: String, pub date: String, pub body: String, pub verb: &'static str, pub at: String, pub on: Option<(String, (char, String))>, pub thread: Option<Thread> } // at: "file:line" for a comment on the code; on: the file and line (as line_key) it still sits on
// a conversation on the code, as its server wants it named in a reply; old and new: the line it started on, 0 for none
#[derive(Clone, PartialEq)]
pub struct Thread { pub id: String, pub file: String, pub old: u64, pub new: u64 }
#[derive(Clone)]
pub struct Check { pub name: String, pub state: Ci, pub url: String }
#[derive(Clone, Copy, PartialEq, PartialOrd, Eq, Ord, Debug)]
pub enum Ci { Failed, Running, Passed, Skipped }
// a line of the diff against `from`: old number, new number, or both for a line that did not change
#[derive(Clone)]
pub struct LineAt { pub from: String, pub file: String, pub old: Option<u64>, pub new: Option<u64> }
impl LineAt { pub fn key(&self) -> (char, String) { match (self.new, self.old) { (Some(n), _) => ('+', n.to_string()), (_, o) => ('-', o.unwrap_or(0).to_string()) } } } // as line_key
// a line comment kept back until the review is sent; head: the version it was written on
#[derive(Clone)]
pub struct Pending { pub head: String, pub at: LineAt, pub text: String }
#[derive(Clone, Copy, PartialEq)]
pub enum Verdict { Comment, Approve, RequestChanges }
#[derive(Clone)]
pub struct Loaded { pub pr: Pr, pub files: R<(String, Vec<Entry>)>, pub comments: R<Vec<Comment>>, pub checks: R<Vec<Check>>, pub login: bool } // login: there was one; files: with the commit they are compared to
#[derive(Clone)]
pub enum PrAct { Comment(String), Review(Verdict, String, String, Vec<Pending>), Reply(Thread, String), Merge(&'static str), Close, Reopen, Ready, Line(LineAt, String) } // Review: with the commit the files are compared to, and the line comments; Merge: merge, squash or rebase

// self-hosted servers whose name does not say what they run, once asked
static KINDS: Mutex<Option<HashMap<String, char>>> = Mutex::new(None);
fn known(web: &str) -> Option<char> { KINDS.lock().ok()?.as_ref()?.get(web).copied() }

// ---------- remotes ----------
// shortcut: a server installed under a sub-path (https://host/gitlab/...) or an ssh alias for a self-hosted one is not understood; add a per-remote setting if that comes up
fn parse_url(url: &str) -> Option<(char, String, String)> {
    let (scheme, host, path) = match url.split_once("://") {
        Some((s @ ("http" | "https" | "ssh" | "git"), rest)) => { let (h, p) = rest.split_once('/')?; let h = h.rsplit('@').next()?;
            (if s == "http" { s } else { "https" }, if s.starts_with("http") { h } else { h.split(':').next()? }, p) } // an ssh port says nothing about the web one
        Some(_) => return None,
        None => { let (h, p) = url.split_once(':')?; if h.len() < 2 || h.contains(['/', '\\']) { return None; } ("https", h.rsplit('@').next()?, p) } // git@host:path, not C:\path
    };
    let (host, path) = (host.to_lowercase(), path.trim_matches('/')); let path = path.strip_suffix(".git").unwrap_or(path);
    if host.is_empty() || !path.contains('/') { return None; }
    if host.contains("github.com") { return Some(('g', "https://github.com".into(), path.into())); } // also ssh.github.com and ssh aliases like github.com-work
    let host = if host == "altssh.gitlab.com" { "gitlab.com".into() } else { host };
    let kind = if host.contains("gitlab") { 'a' } else if host.contains("forgejo") || host.contains("gitea") || host == "codeberg.org" { 'f' } else { 'c' };
    Some((kind, format!("{scheme}://{host}"), path.into()))
}
pub fn remotes(r: &str) -> Vec<Forge> {
    g(r, &["remote", "-v"]).unwrap_or_default().lines().filter_map(|l| {
        let (remote, rest) = l.split_once('\t')?; let (url, _) = rest.split_once(" (fetch)")?; let (kind, web, path) = parse_url(url)?;
        Some(Forge { kind: if kind == 'c' { known(&web).unwrap_or('c') } else { kind }, remote: remote.into(), web, path })
    }).collect()
}
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
impl Forge {
    pub fn host(&self) -> &str { self.web.split_once("://").map_or(&self.web, |x| x.1) }
    fn api(&self) -> String { // the repository's address in the API
        let path = self.path.split('/').map(enc).collect::<Vec<_>>();
        match self.kind { 'a' => format!("{}/api/v4/projects/{}", self.web, path.join("%2F")), 'f' => format!("{}/api/v1/repos/{}", self.web, path.join("/")),
            _ if self.web == "https://github.com" => format!("https://api.github.com/repos/{}", path.join("/")), _ => format!("{}/api/v3/repos/{}", self.web, path.join("/")) }
    }
    fn pulls(&self) -> String { format!("{}/{}", self.api(), if self.kind == 'a' { "merge_requests" } else { "pulls" }) }
}
impl Pr {
    // built here, not taken from the server: whatever a server sends must not reach the system's "open this" command
    pub fn url(&self) -> String { format!("{}/{}/{}/{}", self.forge.web, self.forge.path, match self.forge.kind { 'a' => "-/merge_requests", 'f' => "pulls", _ => "pull" }, self.num) }
    fn api(&self) -> String { format!("{}/{}", self.forge.pulls(), self.num) }
    fn head_ref(&self) -> String { format!("refs/{}/{}/head", if self.forge.kind == 'a' { "merge-requests" } else { "pull" }, self.num) }
}

// ---------- http ----------
fn q(s: &str) -> String { format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r")) } // a value in a curl config file
fn http(auth: &str, method: &str, url: &str, body: Option<&Value>) -> R<(u16, String)> {
    let mut c = Command::new("curl"); c.args(["-q", "-K", "-"]); // the request goes in on stdin: a command line, with the token on it, is visible to other programs
    let mut cfg = format!("silent\nshow-error\nlocation\nmax-time = 60\nproto = \"=http,https\"\nproto-redir = \"=https\"\nuser-agent = \"GitMastardy\"\nheader = \"Accept: application/json\"\nwrite-out = \"\\n%{{http_code}}\"\nrequest = {}\nurl = {}\n{auth}", q(method), q(url));
    if let Some(b) = body { cfg += &format!("header = \"Content-Type: application/json\"\ndata-raw = {}\n", q(&b.to_string())); }
    let out = run_proc(c, Some(&cfg))?.0; let (text, code) = out.rsplit_once('\n').unwrap_or(("", &out));
    Ok((code.trim().parse().unwrap_or(0), text.to_string()))
}

// ---------- login ----------
#[derive(Clone)]
struct Login { raw: String, user: String, pass: String } // raw: what git answered, to hand back on approve / reject
// ask git for the login it has saved; only with `ask` may its helper open a window (Git Credential Manager: a browser sign-in)
fn login(r: &str, f: &Forge, ask: bool) -> Option<Login> {
    let (proto, host) = f.web.split_once("://")?;
    let quiet = [("GCM_INTERACTIVE", "never"), ("GIT_ASKPASS", ""), ("SSH_ASKPASS", "")];
    let raw = exec_env(r, &["credential", "fill"], Some(&format!("protocol={proto}\nhost={host}\npath={}.git\n\n", f.path)), if ask { &[] } else { &quiet }).ok()?.0;
    let get = |k: &str| raw.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").to_string();
    let (user, pass) = (get("username="), get("password=")); (!pass.is_empty()).then_some(Login { raw, user, pass })
}
fn tell_git(r: &str, what: &str, l: &Login) { let _ = exec_env(r, &["credential", what], Some(&format!("{}\n\n", l.raw.trim_end())), &[]); }

struct Api<'a> { f: &'a Forge, login: Option<Login> }
impl Api<'_> {
    fn new<'a>(r: &str, f: &'a Forge) -> Api<'a> { let login = login(r, f, false); step(&format!("Talking to {}", f.host())); Api { f, login } }
    fn auth(&self) -> String { match &self.login {
        None => String::new(),
        Some(l) if self.f.kind == 'f' => format!("user = {}\n", q(&format!("{}:{}", l.user, l.pass))), // takes a password or a token
        Some(l) => format!("header = {}\n", q(&format!("Authorization: Bearer {}", l.pass))),
    } }
    fn send(&self, method: &str, url: &str, body: Option<Value>) -> R<Value> {
        if method != "GET" && self.login.is_none() { return Err(self.need_login(format!("Sign in to {} to do this.", self.f.host()))); }
        let (code, text) = http(&self.auth(), method, url, body.as_ref())?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if (200..300).contains(&code) { return if v.is_null() && !text.trim().is_empty() { Err(format!("{} did not answer like a {} server.", self.f.host(), kind_name(self.f.kind)).into()) } else { Ok(v) }; }
        Err(self.fail(code, &v))
    }
    fn get(&self, url: &str) -> R<Value> { self.send("GET", url, None) }
    // every item of a list, a page at a time, at most `pages` pages
    fn all(&self, url: &str, pages: usize) -> R<Vec<Value>> { self.all_in(url, "", pages) }
    fn all_in(&self, url: &str, key: &str, pages: usize) -> R<Vec<Value>> { // key: where the list is, when the answer is not just the list
        let n = if self.f.kind == 'f' { 50 } else { 100 }; let mut out: Vec<Value> = vec![];
        for p in 1..=pages {
            let v = self.get(&format!("{url}{}per_page={n}&limit={n}&page={p}", if url.contains('?') { '&' } else { '?' }))?;
            let v = if key.is_empty() { v } else { match &v[key] { Value::Null => json!([]), l => l.clone() } };
            let Value::Array(v) = v else { return Err(format!("Unexpected answer from {}.", self.f.host()).into()) };
            if p > 1 && v.first() == out.first() { break; } // a list without pages (Forgejo's comments) sends everything every time
            let last = v.len() < n; out.extend(v); if last { break; }
        }
        Ok(out)
    }
    fn need_login(&self, msg: String) -> GErr { GErr { name: self.f.remote.clone(), ..ge("login", msg) } }
    fn fail(&self, code: u16, v: &Value) -> GErr {
        let (host, path) = (self.f.host(), &self.f.path);
        let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), String::from);
        let mut msg = ["message", "error_description", "error"].iter().find_map(|k| v.get(k)).map(text).unwrap_or_default();
        for e in v["errors"].as_array().into_iter().flatten() { msg += &format!("\n{}", e.get("message").map_or_else(|| text(e), text)); } // GitHub puts the real reason here
        let scope = code == 403 && self.f.kind != 'g' && v.to_string().contains("scope");
        match code {
            401 if self.login.is_some() => self.need_login(format!("{host} did not accept the login git has saved for it.")),
            401 | 403 | 404 if self.login.is_none() => self.need_login(format!("Sign in to {host} to see this. {path} may be private.{}", if code == 403 { format!("\n{msg}") } else { String::new() })),
            _ if scope => self.need_login(format!("The login git has saved for {host} is for git only. Sign in with an access token that may use the API: {}.", token_scope(self.f.kind))),
            404 => format!("Not found. {path} on {host} may have moved, or your login has no access to it.").into(),
            _ => format!("{host} refused this ({code}). {msg}").trim().into(),
        }
    }
}
fn kind_name(k: char) -> &'static str { match k { 'g' => "GitHub", 'a' => "GitLab", _ => "Forgejo" } }
fn token_scope(k: char) -> &'static str { match k { 'g' => "the repo scope", 'a' => "the api scope", _ => "read and write for repository and issue" } }

// ask a server we don't know what it runs. No login is sent
pub fn resolve(f: &Forge) -> R<Forge> {
    if f.kind != 'c' { return Ok(f.clone()); }
    let ask = |api: &str| http("", "GET", &format!("{}/api/{api}/version", f.web), None).map(|(c, t)| (c, serde_json::from_str::<Value>(&t).unwrap_or_default()));
    let kind = known(&f.web).map_or_else(|| {
        let says = |v: &Value| v["version"].is_string() || v["message"].is_string();
        if matches!(ask("v1")?, (200 | 401 | 403, v) if says(&v)) { Ok('f') } else if matches!(ask("v4")?, (200 | 401, v) if says(&v)) { Ok('a') }
        else { Err(GErr::from(format!("{} does not look like a GitHub, GitLab or Forgejo server.", f.host()))) }
    }, Ok)?;
    if let Ok(mut k) = KINDS.lock() { k.get_or_insert_default().insert(f.web.clone(), kind); }
    Ok(Forge { kind, ..f.clone() })
}
// a login the server refuses is forgotten first, as git itself does, or the helper would only hand it out again
pub fn sign_in(r: &str, f: &Forge) -> R<()> {
    let check = |l: &Login| Api { f, login: Some(l.clone()) }.get(&format!("{}?per_page=1&limit=1", f.pulls())).map(|_| ());
    if let Some(old) = login(r, f, false) { match check(&old) { Err(e) if e.code == "login" => tell_git(r, "reject", &old), done => return done } }
    let Some(new) = login(r, f, true) else { return Err(format!("Git has no login for {}, and nothing here could ask you for one. Install Git Credential Manager, or save an access token ({}) with your credential helper, then try again.", f.host(), token_scope(f.kind)).into()) };
    let res = check(&new);
    match &res { Err(e) if e.code == "login" => tell_git(r, "reject", &new), Ok(()) => tell_git(r, "approve", &new), _ => {} }
    res
}

// ---------- reading ----------
fn s(v: &Value, p: &str) -> String { v.pointer(p).and_then(Value::as_str).unwrap_or("").to_string() }
fn sha(x: String) -> String { if x.len() >= 40 && x.bytes().all(|b| b.is_ascii_hexdigit()) { x } else { String::new() } } // goes on git command lines: nothing but a hash may
fn date(d: String) -> String { match d.find('.') { Some(i) => { let z = d[i + 1..].find(|c: char| !c.is_ascii_digit()).map_or(d.len(), |j| i + 1 + j); format!("{}{}", &d[..i], &d[z..]) } None => d } } // GitLab adds milliseconds
fn parse_pr(f: &Forge, v: &Value) -> Option<Pr> {
    let gl = f.kind == 'a'; let any = |ps: &[&str]| ps.iter().map(|p| s(v, p)).find(|x| !x.is_empty()).unwrap_or_default();
    let merged = v["merged"] == true || s(v, "/state") == "merged" || v["merged_at"].is_string();
    let source = if gl { s(v, "/source_branch") } else { Some(s(v, "/head/ref")).filter(|x| !x.starts_with("refs/")).unwrap_or_else(|| s(v, "/head/label")) }; // Forgejo: refs/pull/N/head once the branch is gone
    Some(Pr {
        forge: f.clone(), num: v[if gl { "iid" } else { "number" }].as_u64()?, title: s(v, "/title"), body: any(&["/body", "/description"]).replace('\r', ""), author: any(&["/user/login", "/author/username"]),
        state: if merged { "merged" } else if s(v, "/state") == "closed" { "closed" } else { "open" }, draft: v["draft"] == true, source, target: any(&["/base/ref", "/target_branch"]),
        fork: if gl { v["source_project_id"] != v["target_project_id"] } else { v.pointer("/head/repo/full_name") != v.pointer("/base/repo/full_name") },
        head: sha(any(&["/head/sha", "/sha"])), base: sha(any(&["/merge_base", "/diff_refs/base_sha", "/base/sha"])), updated: date(s(v, "/updated_at")),
        start: sha(s(v, "/diff_refs/start_sha")), id: s(v, "/node_id"),
    })
}
// open ones (up to 500), or the latest closed and merged ones
pub fn list(r: &str, f: &Forge, closed: bool) -> R<Vec<Pr>> {
    let api = Api::new(r, f); let mut v = vec![];
    let (states, pages): (&[&str], usize) = match (f.kind, closed) { ('a', false) => (&["state=opened"], 5), ('a', true) => (&["state=closed&order_by=updated_at", "state=merged&order_by=updated_at"], 1),
        (_, false) => (&["state=open"], 5), ('f', true) => (&["state=closed&sort=recentupdate"], 1), (_, true) => (&["state=closed&sort=updated&direction=desc"], 1) };
    for st in states { v.extend(api.all(&format!("{}?{st}", f.pulls()), pages)?); }
    let mut v: Vec<Pr> = v.iter().filter_map(|x| parse_pr(f, x)).collect();
    if closed { v.sort_by(|a, b| b.updated.cmp(&a.updated)); }
    Ok(v)
}
pub fn load(r: &str, pr: &Pr) -> R<Loaded> {
    let api = Api::new(r, &pr.forge);
    let raw = api.get(&pr.api())?; let pr = parse_pr(&pr.forge, &raw).ok_or("Unexpected answer from the server.")?;
    let files = files(r, &pr); // first: it fetches the commits the comments are placed on
    Ok(Loaded { checks: checks(&api, &pr, &raw), comments: comments(r, &api, &pr, files.as_ref().map_or("", |f| &f.0)), files, login: api.login.is_some(), pr })
}
pub fn recheck(r: &str, pr: &Pr) -> R<Vec<Check>> { let api = Api::new(r, &pr.forge); let raw = if pr.forge.kind == 'a' { api.get(&pr.api())? } else { Value::Null }; checks(&api, pr, &raw) }
// how a file's lines moved between two commits, as (start, count) before and after for every change
type Moves = Vec<[u64; 4]>;
fn moves(r: &str, from: &str, to: &str, file: &str) -> Option<Moves> {
    if from == to { return Some(vec![]); } if from.is_empty() || to.is_empty() { return None; }
    moves_in(&g(r, &["diff", "-U0", from, to, "--", file]).ok()?)
}
fn moves_in(out: &str) -> Option<Moves> {
    let pair = |x: &str| { let (a, n) = x[1..].split_once(',').unwrap_or((&x[1..], "1")); Some((a.parse().ok()?, n.parse().ok()?)) };
    out.lines().filter(|l| l.starts_with("@@ ")).map(|l| { let mut w = l.split(' ').skip(1); let ((a, n), (b, m)) = (pair(w.next()?)?, pair(w.next()?)?); Some([a, n, b, m]) }).collect()
}
type Seen = HashMap<[String; 3], Option<String>>; // git answers, as comments share files and commits
// where a Forgejo comment sits now, as (removed line, line). Its line number belongs to the commit that wrote the line, and before version 13 to the one reviewed;
// the commented text, last in the diff it sends, tells which. No match: not placed, rather than on the wrong line
fn forgejo_line(r: &str, v: &Value, reviewed: &str, head: &str, base: &str, seen: &mut Seen) -> (Option<u64>, Option<u64>) {
    let (file, hunk, was) = (s(v, "/path"), s(v, "/diff_hunk"), sha(s(v, "/commit_id"))); let num = |p: &str| v[p].as_u64().filter(|n| *n > 0);
    let (line, removed) = match (num("position"), num("original_position")) { (Some(n), _) => (n, false), (_, Some(n)) => (n, true), _ => return (None, None) };
    let line = line + v["extra_lines_count"].as_u64().unwrap_or(0); // a comment on several lines shows under the last
    let Some(text) = hunk.lines().last().and_then(|l| l.get(1..)).filter(|_| !hunk.is_empty()) else { return (None, None) };
    let mut git = |a: &str, b: &str, args: &[&str]| seen.entry([a.into(), b.into(), file.clone()]).or_insert_with(|| g(r, args).ok()).clone();
    let to = if removed { base } else { head };
    let now = [was.as_str(), reviewed, base].into_iter().filter(|c| !c.is_empty()).find(|c| git(c, "", &["show", &format!("{c}:{file}")]).is_some_and(|f| f.lines().nth(line as usize - 1) == Some(text)))
        .and_then(|c| if c == to { Some(line) } else if to.is_empty() { None } else { moved(&moves_in(&git(c, to, &["diff", "-U0", c, to, "--", &file])?)?, line) });
    if removed { (now, None) } else { (None, now) }
}
fn moved(m: &Moves, line: u64) -> Option<u64> { // None: that line itself was changed or removed
    let mut by = 0i64;
    for [a, n, _, k] in m { if line < *a || *n == 0 && line == *a { break; } if line < a + n { return None; } by += *k as i64 - *n as i64; } // n = 0: lines added after line a
    u64::try_from(line as i64 + by).ok()
}
fn ci(word: &str) -> Ci {
    match word { "success" => Ci::Passed, "failure" | "failed" | "error" | "timed_out" | "action_required" | "startup_failure" | "cancelled" | "canceled" => Ci::Failed,
        "skipped" | "neutral" | "stale" | "manual" | "warning" => Ci::Skipped, _ => Ci::Running } // queued, pending, in_progress, ...
}
// what CI says about the last commit, worst first
fn checks(api: &Api, pr: &Pr, raw: &Value) -> R<Vec<Check>> {
    if pr.head.is_empty() { return Ok(vec![]); }
    let (f, mut out) = (&pr.forge, vec![]);
    let mut add = |v: &Value, name: &str, state: Ci, url: &str| {
        let url = s(v, url); let url = if url.starts_with('/') { format!("{}{url}", f.web) } else { url }; // Forgejo sends its own without the host
        let web = (url.starts_with("https://") || url.starts_with("http://")) && !url.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"');
        out.push(Check { name: if name.starts_with('/') { s(v, name) } else { name.into() }, state, url: if web { url } else { String::new() } }); // anything but a web link is not opened
    };
    if f.kind == 'a' {
        let p = &raw["head_pipeline"]; let sha = Some(sha(s(p, "/sha"))).filter(|x| !x.is_empty()).unwrap_or_else(|| pr.head.clone()); // a fork's pipeline runs in the fork, sometimes on a trial merge
        let proj = p["project_id"].as_u64().map_or_else(|| f.api(), |id| format!("{}/api/v4/projects/{id}", f.web));
        match api.all(&format!("{proj}/repository/commits/{sha}/statuses"), 5) {
            Ok(v) => for c in &v { let st = ci(&s(c, "/status")); add(c, "/name", if st == Ci::Failed && c["allow_failure"] == true { Ci::Skipped } else { st }, "/target_url"); },
            Err(_) if p.is_object() => add(p, "Pipeline", ci(&s(p, "/status")), "/web_url"), // the jobs need a login, their overall result does not
            Err(e) => return Err(e),
        }
    } else {
        let at = format!("{}/commits/{}", f.api(), pr.head);
        if f.kind == 'g' { for c in api.all_in(&format!("{at}/check-runs"), "check_runs", 5)? { add(&c, "/name", ci(&s(&c, if c["status"] == "completed" { "/conclusion" } else { "/status" })), "/html_url"); } }
        for c in api.all_in(&format!("{at}/status"), "statuses", 5)? { add(&c, "/context", ci(&s(&c, if f.kind == 'f' { "/status" } else { "/state" })), "/target_url"); }
    }
    out.sort_by(|a, b| (a.state, &a.name).cmp(&(b.state, &b.name))); Ok(out)
}
fn comments(r: &str, api: &Api, pr: &Pr, base: &str) -> R<Vec<Comment>> {
    let (mut out, k) = (vec![], pr.forge.kind);
    let mut seen = Seen::new();
    // thread: the id to reply to; at: the commit a Forgejo review was made on
    let mut add = |v: &Value, verb: &'static str, thread: Option<String>, at: &str| {
        let any = |ps: &[&str]| ps.iter().map(|p| s(v, p)).find(|x| !x.is_empty()).unwrap_or_default();
        let line = ["/line", "/original_line", "/position/new_line", "/position/old_line", "/position", "/original_position"].iter().find_map(|p| v.pointer(p).and_then(Value::as_u64)).filter(|n| *n > 0);
        let file = any(&["/path", "/position/new_path"]);
        // the line it is on in the current version, if it still is on one
        let num = |p: &str| v.pointer(p).and_then(Value::as_u64).filter(|n| *n > 0);
        let (old, new) = match k { 'a' if s(v, "/position/head_sha") != pr.head => (None, None), 'a' => (num("/position/old_line"), num("/position/new_line")), 'f' => forgejo_line(r, v, at, &pr.head, base, &mut seen),
            _ if s(v, "/side") == "LEFT" => (num("/line"), None), _ => (None, num("/line")) };
        let on = new.map(|n| ('+', n.to_string())).or(old.map(|n| ('-', n.to_string()))).filter(|_| !file.is_empty()).map(|l| (file.clone(), l));
        let was = |a: &str, b: &str| num(a).or(num(b)).unwrap_or(0);
        let thread = thread.filter(|_| !file.is_empty()).map(|id| if k == 'f' { Thread { id, file: file.clone(), old: was("/original_position", ""), new: was("/position", "") } } else { Thread { id, file: file.clone(), old: 0, new: 0 } });
        out.push(Comment { author: any(&["/user/login", "/author/username"]), date: date(any(&["/submitted_at", "/created_at"])), body: any(&["/body"]).replace('\r', ""), verb,
            at: if file.is_empty() { file } else { line.map_or(file.clone(), |n| format!("{file}:{n}")) }, on, thread });
    };
    if k == 'a' {
        for d in api.all(&format!("{}/discussions", pr.api()), 10)? { for n in d["notes"].as_array().into_iter().flatten() {
            let b = s(n, "/body"); let id = n["position"].is_object().then(|| s(&d, "/id")); // approvals only show up as system notes; the other system notes are noise
            if n["system"] != true { add(n, "commented", id, ""); } else if b.starts_with("approved") || b.starts_with("unapproved") || b.starts_with("requested changes") { add(n, "reviewed", None, ""); }
        } }
    } else {
        for c in api.all(&format!("{}/issues/{}/comments", pr.forge.api(), pr.num), 10)? { add(&c, "commented", None, ""); }
        for rv in api.all(&format!("{}/reviews", pr.api()), 10)? {
            let verb = match s(&rv, "/state").as_str() { "APPROVED" => "approved", "CHANGES_REQUESTED" | "REQUEST_CHANGES" => "requested changes", "DISMISSED" => "had a review dismissed", "COMMENTED" | "COMMENT" => "reviewed", _ => continue }; // pending, or only asked for
            if verb != "reviewed" || !s(&rv, "/body").is_empty() { add(&rv, verb, None, ""); }
            if k == 'f' && rv["comments_count"].as_u64() > Some(0) { for c in api.all(&format!("{}/reviews/{}/comments", pr.api(), rv["id"]), 1)? { add(&c, "commented", Some(rv["id"].to_string()), &s(&rv, "/commit_id")); } }
        }
        if k == 'g' { for c in api.all(&format!("{}/comments", pr.api()), 10)? { add(&c, "commented", Some(c["in_reply_to_id"].as_u64().or(c["id"].as_u64()).unwrap_or(0).to_string()), ""); } }
    }
    out.sort_by_key(|c| crate::epoch(&c.date)); Ok(out)
}
// the changed files, from git itself: every host publishes a pull request's commits as a ref, and the diff viewer then works on them as on any commit
fn files(r: &str, pr: &Pr) -> R<(String, Vec<Entry>)> {
    if pr.head.is_empty() { return Err("The server did not say which commit this pull request is at.".into()); }
    let (rm, target) = (pr.forge.remote.as_str(), ref_name(r, &pr.target)?);
    let get = |refs: &[&str]| { let mut a = vec!["fetch", "--no-write-fetch-head", "--no-tags", rm]; a.extend(refs); ga(r, &a) };
    let head = pr.head_ref();
    if get(&[&head, &format!("refs/heads/{target}")]).is_err() { get(&[&head])?; } // the target branch can be gone by now
    let tip = format!("refs/remotes/{rm}/{target}"); // once merged, the target contains the changes: compare with where they started instead
    let tip = if pr.state == "open" && ref_exists(r, &tip) || pr.base.is_empty() { tip } else { pr.base.clone() };
    let base = g(r, &["merge-base", &tip, &pr.head])?.trim().to_string();
    let v = name_status(&g(r, &["diff", "-M", "--name-status", "-z", &base, &pr.head])?); Ok((base, v))
}

// ---------- writing ----------
fn undraft(title: &str) -> String {
    let mut t = title.trim_start();
    while let Some(p) = ["draft:", "[draft]", "(draft)", "wip:", "[wip]"].iter().find(|p| t.get(..p.len()).is_some_and(|x| x.eq_ignore_ascii_case(p))) { t = t[p.len()..].trim_start(); }
    if t.is_empty() { title.into() } else { t.into() }
}
fn gl_position(r: &str, pr: &Pr, l: &LineAt) -> Value {
    let old = renamed_from(r, &format!("{}..{}", l.from, pr.head), &l.file).unwrap_or_else(|| l.file.clone());
    let mut at = json!({ "position_type": "text", "base_sha": pr.base, "start_sha": pr.start, "head_sha": pr.head, "old_path": old, "new_path": l.file });
    if let Some(x) = l.old { at["old_line"] = x.into(); } if let Some(x) = l.new { at["new_line"] = x.into(); } // an unchanged line needs both
    at
}
fn on_line(k: char, l: &LineAt, b: &str) -> Value { // GitHub's and Forgejo's
    if k == 'f' { json!({ "path": l.file, "body": b, "new_position": l.new.unwrap_or(0), "old_position": if l.new.is_some() { 0 } else { l.old.unwrap_or(0) } }) }
    else { json!({ "path": l.file, "body": b, "line": l.new.or(l.old), "side": if l.new.is_some() { "RIGHT" } else { "LEFT" } }) }
}
// line comments written before the last push move along with their lines; nothing is sent if one of those lines is gone
fn place(r: &str, pr: &Pr, base: &str, v: &[Pending]) -> R<Vec<(LineAt, String)>> {
    if base.is_empty() && !v.is_empty() { return Err("Nothing was sent: the changed files are not loaded, so your line comments cannot be placed. Reload the pull request and try again.".into()); }
    v.iter().map(|p| {
        let go = |n: Option<u64>, from: &str, to: &str| match n { None => Some(None), Some(_) if from == to => Some(n), Some(n) => moved(&moves(r, from, to, &p.at.file)?, n).map(Some) };
        let (Some(old), Some(new)) = (go(p.at.old, &p.at.from, base), go(p.at.new, &p.head, &pr.head)) else {
            return Err(format!("Nothing was sent: line {} of {} changed after you commented on it. Remove that comment from your review, or write it again on the new version.", p.at.key().1, p.at.file).into()) };
        Ok((LineAt { from: base.into(), file: p.at.file.clone(), old, new }, p.text.clone()))
    }).collect()
}
// unsent reviews, kept in a file so closing the app does not lose them; by pull request address
pub fn reviews_text(m: &HashMap<String, Vec<Pending>>) -> String {
    Value::Object(m.iter().map(|(k, v)| (k.clone(), v.iter().map(|p| json!({ "head": p.head, "from": p.at.from, "file": p.at.file, "old": p.at.old, "new": p.at.new, "text": p.text })).collect::<Value>())).collect()).to_string()
}
pub fn reviews_from(t: &str) -> HashMap<String, Vec<Pending>> {
    let Ok(Value::Object(m)) = serde_json::from_str(t) else { return HashMap::new() };
    m.into_iter().map(|(k, v)| (k, v.as_array().into_iter().flatten().map(|p| Pending { head: sha(s(p, "/head")), text: s(p, "/text"), at: LineAt { from: sha(s(p, "/from")), file: s(p, "/file"), old: p["old"].as_u64(), new: p["new"].as_u64() } }).collect())).collect()
}
pub fn act(r: &str, pr: &Pr, a: &PrAct) -> R {
    let (api, k, u, n) = (Api::new(r, &pr.forge), pr.forge.kind, pr.api(), pr.num);
    let note = |b: &str| api.send("POST", &if k == 'a' { format!("{u}/notes") } else { format!("{}/issues/{n}/comments", pr.forge.api()) }, Some(json!({ "body": b })));
    let state = |gl: &str, other: &str| if k == 'a' { api.send("PUT", &u, Some(json!({ "state_event": gl }))) } else { api.send("PATCH", &u, Some(json!({ "state": other }))) };
    Ok(match a {
        PrAct::Comment(b) => { note(b)?; format!("Commented on #{n}") }
        PrAct::Review(v, b, base, lines) => {
            let lines = place(r, pr, base, lines)?; let c = if lines.is_empty() { String::new() } else { format!(" with {} line comment{}", lines.len(), if lines.len() == 1 { "" } else { "s" }) };
            let mut done = format!("{} #{n}{c}", match v { Verdict::Comment => "Reviewed", Verdict::Approve => "Approved", Verdict::RequestChanges => "Requested changes on" });
            if k == 'a' { // line comments wait there as drafts until everything else went through; what fails before that takes them back, so trying again does not post them twice
                let drafts = format!("{u}/draft_notes"); let mut made = vec![];
                let res = (|| {
                    for (l, t) in &lines { made.push(api.send("POST", &drafts, Some(json!({ "note": t, "position": gl_position(r, pr, l) })))?["id"].to_string()); }
                    match v {
                        Verdict::RequestChanges => { note(&format!("{b}\n\n/submit_review requested_changes"))?; } // GitLab has no API call for it, only this command in a comment
                        Verdict::Approve => { api.send("POST", &format!("{u}/approve"), Some(json!({ "sha": pr.head })))?; if !b.is_empty() { note(b)?; } }
                        Verdict::Comment => if !b.is_empty() { note(b)?; },
                    }
                    Ok(())
                })();
                if let Err(e) = res { for id in made { let _ = api.send("DELETE", &format!("{drafts}/{id}"), None); } return Err(e); }
                if !lines.is_empty() && let Err(e) = api.send("POST", &format!("{drafts}/bulk_publish"), None) { done += &format!(". The line comments are still drafts, publish them on {}: {}", pr.forge.host(), e.msg); }
            } else {
                let event = match (v, k) { (Verdict::Comment, _) => "COMMENT", (Verdict::Approve, 'f') => "APPROVED", (Verdict::Approve, _) => "APPROVE", _ => "REQUEST_CHANGES" };
                api.send("POST", &format!("{u}/reviews"), Some(json!({ "event": event, "body": b, "commit_id": pr.head, "comments": lines.iter().map(|(l, t)| on_line(k, l, t)).collect::<Vec<_>>() })))?;
            }
            done
        }
        PrAct::Reply(t, b) => {
            match k { 'a' => api.send("POST", &format!("{u}/discussions/{}/notes", enc(&t.id)), Some(json!({ "body": b })))?, 'g' => api.send("POST", &format!("{u}/comments/{}/replies", enc(&t.id)), Some(json!({ "body": b })))?,
                _ => api.send("POST", &format!("{u}/reviews/{}/comments", enc(&t.id)), Some(json!({ "body": b, "path": t.file, "new_position": t.new, "old_position": if t.new > 0 { 0 } else { t.old } })))? }; // same review, same line: the same conversation
            format!("Replied on {}", t.file)
        }
        PrAct::Merge(how) => { // the hash makes the server refuse if someone pushed since the page was loaded
            match k { 'a' => api.send("PUT", &format!("{u}/merge"), Some(json!({ "sha": pr.head, "squash": *how == "squash" })))?, 'f' => api.send("POST", &format!("{u}/merge"), Some(json!({ "Do": how, "head_commit_id": pr.head })))?,
                _ => api.send("PUT", &format!("{u}/merge"), Some(json!({ "merge_method": how, "sha": pr.head })))? };
            let _ = ga(r, &["fetch", "--prune", "--progress", &pr.forge.remote]); // show the result in the graph; the merge itself is done either way
            format!("Merged #{n} into {}", pr.target)
        }
        PrAct::Ready => {
            if k == 'g' { // the one thing its REST API cannot do
                let url = if pr.forge.web == "https://github.com" { "https://api.github.com/graphql".into() } else { format!("{}/api/graphql", pr.forge.web) };
                let v = api.send("POST", &url, Some(json!({ "query": "mutation($id: ID!) { markPullRequestReadyForReview(input: { pullRequestId: $id }) { clientMutationId } }", "variables": { "id": pr.id } })))?;
                if let Some(e) = v["errors"].get(0) { return Err(format!("{} refused this. {}", pr.forge.host(), s(e, "/message")).into()); }
            } else { // these two mark a draft in its title
                let t = undraft(&pr.title); if t == pr.title { return Err("The title does not show how this server marks drafts. Change it in the browser.".into()); }
                if k == 'a' { api.send("PUT", &u, Some(json!({ "title": t })))?; } else { api.send("PATCH", &u, Some(json!({ "title": t })))?; }
            }
            format!("#{n} is ready for review")
        }
        PrAct::Line(l, b) => {
            match k {
                'a' => api.send("POST", &format!("{u}/discussions"), Some(json!({ "body": b, "position": gl_position(r, pr, l) })))?,
                'f' => api.send("POST", &format!("{u}/reviews"), Some(json!({ "event": "COMMENT", "body": "", "commit_id": pr.head, "comments": [on_line(k, l, b)] })))?,
                _ => { let mut c = on_line(k, l, b); c["commit_id"] = json!(pr.head); api.send("POST", &format!("{u}/comments"), Some(c))? }
            };
            format!("Commented on {}:{}", l.file, l.new.or(l.old).unwrap_or(0))
        }
        PrAct::Close => { state("close", "closed")?; format!("Closed #{n}") }
        PrAct::Reopen => { state("reopen", "open")?; format!("Reopened #{n}") }
    })
}
// open a pull request for the checked-out branch, pushing it first when the remote does not have all of it
pub fn create(r: &str, f: &Forge, target: &str, title: &str, body: &str, draft: bool) -> R {
    let f = &resolve(f)?; let branch = g(r, &["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default().trim().to_string();
    if branch.is_empty() { return Err("HEAD is detached (not on a branch). Create a branch for your commits first.".into()); }
    let up = upstream(r); let onto = format!("{}/{target}", f.remote);
    if up.as_ref().map_or(branch == target, |u| *u == onto) { return Err(format!("{branch} is linked to {target}, the branch you want to merge into. Create a new branch for your commits first.").into()); }
    if Api::new(r, f).login.is_none() { return Err(Api { f, login: None }.need_login(format!("Sign in to {} to do this.", f.host()))); } // before anything is pushed
    if up.is_none() || g(r, &["rev-list", "--count", "@{u}..HEAD"])?.trim() != "0" { push(r, None, false)?; }
    let (rm, source) = split_remote(r, &upstream(r).ok_or("The branch was pushed, but it is not linked to its remote branch. Push it once more.")?)?;
    let from = remotes(r).into_iter().find(|x| x.remote == rm).filter(|x| x.web == f.web).ok_or_else(|| format!("{branch} is on {rm}, which is not on {}.", f.host()))?;
    let (api, fork) = (Api::new(r, f), from.path != f.path);
    let title = match f.kind { 'a' if draft => format!("Draft: {title}"), 'f' if draft => format!("WIP: {title}"), _ => title.to_string() }; // these two mark drafts by title
    let v = if f.kind == 'a' {
        let mut b = json!({ "source_branch": source, "target_branch": target, "title": title, "description": body });
        if fork { b["target_project_id"] = api.get(&f.api())?["id"].clone(); }
        api.send("POST", &Forge { kind: 'a', ..from }.pulls(), Some(b))?
    } else {
        let mut b = json!({ "head": if fork { format!("{}:{source}", from.path.split('/').next().unwrap_or("")) } else { source }, "base": target, "title": title, "body": body });
        if f.kind == 'g' { b["draft"] = draft.into(); }
        api.send("POST", &f.pulls(), Some(b))?
    };
    Ok(format!("Created pull request #{}", v[if f.kind == 'a' { "iid" } else { "number" }]))
}
// the pull request's own branch when it lives in this repository, else (a fork, a deleted branch) a local branch pr/N
pub fn checkout(r: &str, pr: &Pr) -> R {
    if pr.head.is_empty() { return Err("The server did not say which commit this pull request is at.".into()); }
    let rm = pr.forge.remote.as_str(); let get = |rf: &str| ga(r, &["fetch", "--no-write-fetch-head", "--no-tags", "--progress", rm, rf]);
    get(&pr.head_ref())?;
    let own = !pr.fork && ref_name(r, &pr.source).is_ok() && get(&format!("refs/heads/{}", pr.source)).is_ok() && ref_exists(r, &format!("refs/remotes/{rm}/{}", pr.source));
    let (out, tip) = if own { let name = format!("{rm}/{}", pr.source); (Op::Checkout { name: name.clone(), remote: true }.exec(r)?, format!("refs/remotes/{name}")) } else {
        let b = format!("pr/{}", pr.num);
        (if ref_exists(r, &format!("refs/heads/{b}")) { ga(r, &["switch", &b])? } else { ga(r, &["switch", "--no-track", "-c", &b, &pr.head])? }, pr.head.clone())
    };
    // a branch from an earlier checkout catches up, unless it has commits of its own
    if ok(r, &["merge-base", "--is-ancestor", "HEAD", &tip]) { ga(r, &["merge", "--ff-only", "--autostash", &tip])?; }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{cfg, commit, head, init, tmp};
    use std::io::{Read, Write};
    use std::sync::Arc;

    #[test]
    fn remote_urls() {
        let p = |u: &str| parse_url(u).map(|(k, w, p)| format!("{k} {w} {p}")).unwrap_or_default();
        assert_eq!(p("git@github.com:Me/App.git"), "g https://github.com Me/App"); assert_eq!(p("ssh://git@ssh.github.com:443/me/app.git"), "g https://github.com me/app"); assert_eq!(p("git@github.com-work:me/app"), "g https://github.com me/app");
        assert_eq!(p("https://user:tok@gitlab.com/a/b/c.git"), "a https://gitlab.com a/b/c"); assert_eq!(p("https://codeberg.org/a/b/"), "f https://codeberg.org a/b");
        assert_eq!(p("ssh://git@git.corp.com:2222/a/b.git"), "c https://git.corp.com a/b"); assert_eq!(p("http://localhost:3000/a/b"), "c http://localhost:3000 a/b");
        for no in ["C:\\src\\app", "C:/src/app", "/srv/git/app.git", "../app", "file:///srv/a/b.git", "https://github.com/"] { assert_eq!(p(no), "", "{no}"); }
    }
    #[test]
    fn hostile_values() {
        let f = Forge { kind: 'g', remote: "origin".into(), web: "https://github.com".into(), path: "a/b".into() };
        let pr = parse_pr(&f, &json!({ "number": 1, "head": { "sha": "--output=/tmp/x", "ref": "x" }, "base": { "sha": "HEAD" }, "html_url": "file:///evil" })).unwrap();
        assert_eq!((pr.head.as_str(), pr.base.as_str(), pr.url().as_str()), ("", "", "https://github.com/a/b/pull/1")); // nothing a server says becomes an option or a link to open
        assert_eq!(q("a\"\nurl = \"x\\"), r#""a\"\nurl = \"x\\""#);
        assert_eq!(date("2026-12-28T12:07:34.035+02:00".into()), "2026-12-28T12:07:34+02:00"); assert_eq!(date("2026-12-28T12:07:34.035Z".into()), "2026-12-28T12:07:34Z");
    }

    type Log = Arc<Mutex<Vec<(String, String, Value)>>>; // "METHOD /path?query", the login sent, the body
    fn serve(answer: impl Fn(&str) -> (u16, Value) + Send + 'static) -> (String, Log) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let web = format!("http://{}", l.local_addr().unwrap()); let log = Log::default(); let lg = log.clone();
        std::thread::spawn(move || for c in l.incoming() {
            let (mut c, mut b) = (c.unwrap(), vec![]); let mut buf = [0u8; 4096];
            let (h, n) = loop { // headers, then as much body as they announce
                let k = c.read(&mut buf).unwrap_or(0); if k == 0 { break (String::new(), 0); } b.extend_from_slice(&buf[..k]);
                if let Some(i) = b.windows(4).position(|w| w == b"\r\n\r\n") { let h = String::from_utf8_lossy(&b[..i]).into_owned();
                    let n = h.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").and_then(|x| x.parse::<usize>().ok())).unwrap_or(0); if b.len() >= i + 4 + n { break (h, i + 4); } }
            };
            let line = h.lines().next().unwrap_or("").trim_end_matches(" HTTP/1.1").to_string(); let auth = h.lines().find_map(|l| l.strip_prefix("Authorization: ")).unwrap_or("").to_string();
            lg.lock().unwrap().push((line.clone(), auth, serde_json::from_slice(&b[n..]).unwrap_or_default()));
            let (code, v) = answer(&line); let v = v.to_string();
            let _ = write!(c, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{v}", v.len());
        });
        (web, log)
    }
    fn helper(r: &str, on: bool) { // only this repository's credential helper, never the one of whoever runs the tests
        ga(r, &["config", "--replace-all", "credential.helper", ""]).unwrap();
        if on { ga(r, &["config", "--add", "credential.helper", "!f() { echo $1 >> .git/asked; echo username=me; echo password=s3cret; }; f"]).unwrap(); }
    }

    // list, load, review, merge, check out and create, against a stand-in for each server and a real git remote
    #[test]
    fn whole_flow() { std::thread::scope(|sc| for k in ['g', 'a', 'f'] { sc.spawn(move || flow(k)); }); }
    fn flow(k: char) {
        let bare = tmp(&format!("pr-bare-{k}")); ga(&bare, &["init", "-q", "--bare", "-b", "main"]).unwrap();
        let d = tmp(&format!("pr-{k}")); let r = d.as_str(); init(r); helper(r, true); ga(r, &["remote", "add", "origin", &bare]).unwrap();
        commit(r, "a.txt", "1\n", "one"); let one = head(r); Op::Push { branch: None, force: false }.exec(r).unwrap();
        Op::Branch { name: "feat".into(), from: None }.exec(r).unwrap(); commit(r, "f.txt", "f\n", "feat"); let tip = head(r);
        let refs = if k == 'a' { "merge-requests" } else { "pull" };
        ga(r, &["push", "-q", "origin", &format!("HEAD:refs/{refs}/7/head")]).unwrap();
        Op::Checkout { name: "main".into(), remote: false }.exec(r).unwrap(); ga(r, &["branch", "-D", "feat"]).unwrap();
        commit(r, "b.txt", "b\n", "two"); Op::Push { branch: None, force: false }.exec(r).unwrap(); // the target moves on: its changes are not the pull request's
        let one_pr = if k == 'a' { json!({ "iid": 7, "title": "Draft: T", "description": "D", "author": { "username": "ann" }, "state": "opened", "source_branch": "feat", "target_branch": "main", "source_project_id": 2, "target_project_id": 1, "sha": tip, "diff_refs": { "base_sha": one, "start_sha": one } }) }
            else { json!({ "number": 7, "node_id": "PR_x", "title": "WIP: T", "body": "D", "user": { "login": "ann" }, "state": "open", "head": { "ref": "feat", "sha": tip, "repo": { "full_name": "ann/r" } }, "base": { "ref": "main", "sha": one, "repo": { "full_name": "o/r" } } }) };
        let tip2 = tip.clone();
        let down = Arc::new(std::sync::atomic::AtomicBool::new(false)); let down2 = down.clone(); // approving fails
        let (web, log) = serve(move |l| (if l.contains("/approve") && down2.load(std::sync::atomic::Ordering::SeqCst) { 500 } else { 200 }, match l {
            _ if l.contains("/reviews/5/comments") => json!([{ "id": 5, "user": { "login": "bob" }, "body": "here", "path": "f.txt", "commit_id": tip2, "diff_hunk": "@@ -0,0 +1 @@\n+f", "line": 1, "position": 1, "side": "RIGHT", "created_at": "2026-01-03T00:00:00Z" }]),
            _ if l.contains("/reviews") => json!([{ "id": 5, "commit_id": tip2, "comments_count": 1, "user": { "login": "bob" }, "body": "", "state": "APPROVED", "submitted_at": "2026-01-02T00:00:00Z" }]),
            _ if l.contains("/draft_notes") => json!({ "id": 9 }),
            _ if l.contains("/discussions") => json!([{ "id": "d1", "notes": [{ "author": { "username": "x" }, "body": "added 1 commit", "system": true, "created_at": "2026-01-01T00:00:00.000Z" }, { "author": { "username": "bob" }, "body": "approved this merge request", "system": true, "created_at": "2026-01-02T00:00:00.000Z" },
                { "author": { "username": "bob" }, "body": "here", "system": false, "position": { "new_path": "f.txt", "new_line": 1, "head_sha": tip2 }, "created_at": "2026-01-03T00:00:00.000Z" }] }]),
            _ if l.contains("/issues/7/comments") => json!([]),
            _ if l.contains("/pulls/7/comments") => json!([{ "id": 5, "user": { "login": "bob" }, "body": "here", "path": "f.txt", "commit_id": tip2, "diff_hunk": "@@ -0,0 +1 @@\n+f", "line": 1, "position": 1, "side": "RIGHT", "created_at": "2026-01-03T00:00:00Z" }]),
            _ if l.contains("/check-runs") => json!({ "check_runs": [{ "name": "build", "status": "completed", "conclusion": "success", "html_url": "https://ci/1" }, { "name": "slow", "status": "in_progress", "conclusion": null, "html_url": "file:///evil" }] }),
            _ if l.contains("/statuses") => json!([{ "name": "build", "status": "success", "target_url": "https://ci/1" }, { "name": "flaky", "status": "failed", "allow_failure": true }, { "name": "lint", "status": "failed" }, { "name": "slow", "status": "pending", "target_url": "file:///evil" }]),
            _ if l.contains("/status") => if k == 'f' { json!({ "statuses": [{ "context": "lint", "status": "failure", "target_url": "/o/r/jobs/1" }, { "context": "build", "status": "success" }, { "context": "slow", "status": "pending", "target_url": "file:///evil" }] }) } else { json!({ "statuses": [{ "context": "lint", "state": "failure" }] }) },
            _ if l.contains("/graphql") => json!({ "data": {} }),
            _ if l.contains("/7") => one_pr.clone(), _ if l.starts_with("POST") => json!({ "iid": 8, "number": 8 }), _ => json!([one_pr]),
        }));
        let f = Forge { kind: k, remote: "origin".into(), web, path: "o/r".into() };
        let prs = list(r, &f, false).unwrap(); assert_eq!(prs.len(), 1); let pr = &prs[0]; assert!(pr.fork); assert_eq!((pr.num, pr.author.as_str(), pr.state, pr.body.as_str()), (7, "ann", "open", "D"));
        let l = load(r, pr).unwrap(); let (base, fs) = l.files.unwrap(); assert_eq!(base, one); assert_eq!(fs.iter().map(|e| e.file.as_str()).collect::<Vec<_>>(), ["f.txt"]);
        assert!(diff_text(r, "f.txt", Some(&format!("{base}..{tip}")), false, false, 3).contains("+f"));
        let c = l.comments.unwrap(); assert_eq!(c.len(), 2, "{k}"); assert_eq!((c[0].verb, c[1].at.as_str()), (if k == 'a' { "reviewed" } else { "approved" }, "f.txt:1"));
        assert_eq!(log.lock().unwrap()[0].1, if k == 'f' { "Basic bWU6czNjcmV0" } else { "Bearer s3cret" });
        let last = || log.lock().unwrap().last().cloned().unwrap();
        act(r, pr, &PrAct::Comment("é \"q\"\nline".into())).unwrap(); assert_eq!(last().2["body"], "é \"q\"\nline"); // quotes, newlines and accents survive the trip through curl
        assert_eq!(c[1].on, Some(("f.txt".into(), ('+', "1".into())))); assert_eq!(c[0].on, None);
        let ch = l.checks.unwrap(); assert_eq!(ch.iter().map(|c| c.name.as_str()).take(3).collect::<Vec<_>>(), ["lint", "slow", "build"]); assert_eq!((ch[0].state, ch[1].state, ch[2].state), (Ci::Failed, Ci::Running, Ci::Passed));
        assert_eq!(ch[1].url, "", "only web links"); if k == 'f' { assert_eq!(ch[0].url, format!("{}/o/r/jobs/1", f.web)); } if k == 'a' { assert_eq!(ch[3].state, Ci::Skipped); }
        // a comment on an unchanged line, and on a removed one
        let line = |old, new| { act(r, &l.pr, &PrAct::Line(LineAt { from: one.clone(), file: "f.txt".into(), old, new }, "hm".into())).unwrap(); last().2 };
        let (m, d) = (line(Some(3), Some(4)), line(Some(3), None));
        match k { 'a' => { assert_eq!((&m["position"]["old_line"], &m["position"]["new_line"], &m["position"]["head_sha"]), (&json!(3), &json!(4), &json!(tip))); assert!(d["position"].get("new_line").is_none()); }
            'f' => { assert_eq!((&m["comments"][0]["new_position"], &m["comments"][0]["old_position"]), (&json!(4), &json!(0))); assert_eq!(d["comments"][0]["old_position"], 3); }
            _ => { assert_eq!((&m["line"], &m["side"]), (&json!(4), &json!("RIGHT"))); assert_eq!((&d["line"], &d["side"]), (&json!(3), &json!("LEFT"))); } }
        act(r, pr, &PrAct::Ready).unwrap(); let m = last(); if k == 'g' { assert!(m.0.ends_with("/graphql")); assert_eq!(m.2["variables"]["id"], "PR_x"); } else { assert_eq!(m.2["title"], "T"); }
        let review = |v, b: &str, p: &[Pending]| act(r, &l.pr, &PrAct::Review(v, b.into(), one.clone(), p.to_vec()));
        review(Verdict::RequestChanges, "fix", &[]).unwrap(); if k == 'a' { assert_eq!(last().2["body"], "fix\n\n/submit_review requested_changes"); } else { assert_eq!(last().2["event"], "REQUEST_CHANGES"); }
        // a review with a line comment goes out in one piece; a reply goes to its conversation
        let p = Pending { head: tip.clone(), at: LineAt { from: one.clone(), file: "f.txt".into(), old: None, new: Some(1) }, text: "nit".into() }; let n = log.lock().unwrap().len();
        review(Verdict::Approve, "", &[p.clone()]).unwrap(); let sent = log.lock().unwrap()[n..].to_vec();
        if k == 'a' { // refused halfway: its drafts are taken back
            down.store(true, std::sync::atomic::Ordering::SeqCst); assert!(review(Verdict::Approve, "", &[p.clone()]).is_err()); down.store(false, std::sync::atomic::Ordering::SeqCst);
            let m = last().0; assert!(m.starts_with("DELETE ") && m.ends_with("/draft_notes/9"), "{m}");
        }
        if k == 'a' { assert_eq!(sent.iter().map(|x| x.0.rsplit('/').next().unwrap()).collect::<Vec<_>>(), ["draft_notes", "approve", "bulk_publish"]); assert_eq!(sent[0].2["position"]["new_line"], 1); }
        else { assert_eq!(sent.len(), 1); assert_eq!((&sent[0].2["comments"][0]["body"], &sent[0].2["comments"][0][if k == 'f' { "new_position" } else { "line" }]), (&json!("nit"), &json!(1))); }
        let n = log.lock().unwrap().len(); assert!(review(Verdict::Comment, "", &[Pending { head: one.clone(), at: LineAt { file: "a.txt".into(), old: None, new: Some(1), from: one.clone() }, ..p.clone() }]).is_ok());
        assert!(log.lock().unwrap().len() > n); let n = log.lock().unwrap().len();
        assert!(review(Verdict::Comment, "", &[Pending { head: "0".repeat(40), ..p }]).unwrap_err().msg.starts_with("Nothing was sent")); assert_eq!(log.lock().unwrap().len(), n);
        act(r, pr, &PrAct::Reply(c[1].thread.clone().unwrap(), "yes".into())).unwrap(); let m = last(); assert_eq!(m.2["body"], "yes");
        assert!(m.0.ends_with(match k { 'a' => "/discussions/d1/notes", 'g' => "/comments/5/replies", _ => "/reviews/5/comments" }), "{}", m.0); if k == 'f' { assert_eq!(m.2["new_position"], 1); }
        assert_eq!(recheck(r, pr).unwrap().len(), ch.len());
        act(r, pr, &PrAct::Merge("squash")).unwrap(); let m = last(); assert!(m.0.ends_with("/7/merge")); assert_eq!(m.2[match k { 'f' => "head_commit_id", _ => "sha" }], tip.as_str()); // only what was on screen gets merged
        act(r, pr, &PrAct::Close).unwrap(); let m = last(); assert_eq!(if k == 'a' { &m.2["state_event"] } else { &m.2["state"] }, if k == 'a' { "close" } else { "closed" });
        checkout(r, pr).unwrap(); assert_eq!((head(r), g(r, &["branch", "--show-current"]).unwrap().trim()), (tip.clone(), "pr/7")); // from a fork: a branch of its own
        Op::Checkout { name: "main".into(), remote: false }.exec(r).unwrap(); checkout(r, pr).unwrap(); // and again
        // a renamed file is compared with what it was, not shown as all new
        ga(r, &["mv", "a.txt", "z.txt"]).unwrap(); ga(r, &["commit", "-qm", "mv"]).unwrap(); let range = format!("{tip}..{}", head(r));
        assert_eq!(renamed_from(r, &range, "z.txt").as_deref(), Some("a.txt")); assert!(!diff_text(r, "z.txt", Some(&range), false, false, 3).contains("+1"));
        // create: refuses the target itself, pushes a new branch first
        ga(r, &["config", "remote.origin.pushurl", &bare]).unwrap(); ga(r, &["config", "remote.origin.url", &format!("{}/o/r.git", f.web)]).unwrap();
        Op::Checkout { name: "main".into(), remote: false }.exec(r).unwrap(); assert!(create(r, &f, "main", "t", "", false).is_err());
        Op::Branch { name: "new".into(), from: None }.exec(r).unwrap(); commit(r, "n.txt", "n\n", "new");
        assert_eq!(create(r, &f, "main", "t", "b", true).unwrap(), "Created pull request #8"); let m = last().2;
        assert_eq!(m[if k == 'a' { "source_branch" } else { "head" }], "new"); assert_eq!(m["title"], match k { 'a' => "Draft: t", 'f' => "WIP: t", _ => "t" });
        assert_eq!(g(&bare, &["rev-parse", "new"]).unwrap().trim(), head(r));
        // without a login nothing is sent or pushed
        helper(r, false); let n = log.lock().unwrap().len(); assert_eq!(act(r, pr, &PrAct::Close).unwrap_err().code, "login"); assert_eq!(log.lock().unwrap().len(), n);
    }
    #[test]
    fn lines_that_move() {
        let d = tmp("pr-moves"); let r = d.as_str(); init(r); commit(r, "a", "1\n2\n3\n4\n5\n6\n", "x"); let a = head(r);
        commit(r, "a", "0\n1\n2\nthree\n4\n6\n7\n", "y"); let m = moves(r, &a, &head(r), "a").unwrap(); // one line added on top, 3 changed, 5 removed, one added at the end
        assert_eq!((1..=6).map(|n| moved(&m, n)).collect::<Vec<_>>(), [Some(2), Some(3), None, Some(5), None, Some(6)]);
        assert_eq!(moved(&moves(r, &a, &a, "a").unwrap(), 4), Some(4)); assert!(moves(r, &"0".repeat(40), &a, "a").is_none()); // a commit that is gone after a force push
        // Forgejo: "4" went from 4 to 5; "5" is gone; older servers count from the reviewed commit
        let b = head(r); let at = |v: Value, reviewed: &str| forgejo_line(r, &v, reviewed, &b, &a, &mut Seen::new());
        let c = |k: &str, n: u64, text: &str, commit: &str| json!({ "path": "a", k: n, "commit_id": commit, "diff_hunk": format!("@@ -1 +1 @@\n+{text}") });
        assert_eq!(at(c("position", 4, "4", &a), &b), (None, Some(5))); assert_eq!(at(c("position", 5, "4", &a), &b), (None, Some(5))); assert_eq!(at(c("position", 5, "5", &a), &b), (None, None));
        assert_eq!(at(c("original_position", 5, "5", &a), &b), (Some(5), None)); assert_eq!(at(c("position", 4, "nothing like it", &a), &b), (None, None));
        let p = Pending { head: a.clone(), at: LineAt { from: a.clone(), file: "a b".into(), old: None, new: Some(3) }, text: "é\n\"q\"".into() };
        let back = reviews_from(&reviews_text(&HashMap::from([("u".to_string(), vec![p])]))); let b = &back["u"][0]; assert_eq!((b.head.as_str(), b.at.file.as_str(), b.at.old, b.at.new, b.text.as_str()), (a.as_str(), "a b", None, Some(3), "é\n\"q\""));
        assert!(reviews_from("broken").is_empty());
    }
    #[test]
    fn logins_and_unknown_servers() {
        let d = tmp("pr-login"); let r = d.as_str(); ga(r, &["init", "-q"]).unwrap(); cfg(r); helper(r, true);
        let f = |web: &str| Forge { kind: 'c', remote: "o".into(), web: web.into(), path: "o/r".into() };
        let asked = || std::fs::read_to_string(std::path::Path::new(r).join(".git/asked")).unwrap_or_default().split_whitespace().map(String::from).collect::<Vec<_>>();
        let (forgejo, log) = serve(|l| if l.contains("/api/v1/version") { (200, json!({ "version": "17" })) } else { (401, json!({ "message": "bad token" })) });
        let fj = resolve(&f(&forgejo)).unwrap(); assert_eq!(fj.kind, 'f'); assert_eq!(log.lock().unwrap()[0].1, "", "no login while asking what a server is");
        assert_eq!(sign_in(r, &fj).unwrap_err().code, "login"); assert_eq!(asked(), ["get", "erase", "get", "erase"]); // refused: forgotten, asked again, forgotten again
        let (gitlab, _) = serve(|l| if l.contains("/api/v4/version") { (401, json!({ "message": "401 Unauthorized" })) } else if l.contains("/merge_requests") { (403, json!({ "error": "insufficient_scope", "error_description": "needs higher privileges" })) } else { (404, json!({ "error": "404" })) });
        let gl = resolve(&f(&gitlab)).unwrap(); assert_eq!(gl.kind, 'a'); let e = list(r, &gl, false).unwrap_err(); assert_eq!(e.code, "login"); assert!(e.msg.contains("api scope"));
        let (other, _) = serve(|_| (404, Value::Null)); assert!(resolve(&f(&other)).is_err());
        let (good, _) = serve(|_| (200, json!([]))); let g = Forge { kind: 'a', ..f(&good) }; helper(r, false); assert!(sign_in(r, &g).unwrap_err().msg.contains("Install Git Credential Manager"));
    }
}
