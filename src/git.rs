// Backend: everything the web version's server.js does, shelling out to git.
use crate::forge::{self, Forge, Pr, PrAct};
use std::collections::HashSet;
use std::cell::RefCell;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::path::{Component, Path};
use std::process::{Child, Command, Stdio};

// a child process with no console window (Windows), in its own process group (Unix), so kill_tree can take down everything it starts
pub fn hidden(c: &mut Command) -> &mut Command {
    #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
    #[cfg(unix)] { use std::os::unix::process::CommandExt; c.process_group(0); }
    c
}
// git spawns helpers (ssh, remote-https), a shell runs commands: take them all down
pub fn kill_tree(ch: &mut Child) {
    #[cfg(windows)] let _ = hidden(&mut Command::new("taskkill")).args(["/PID", &ch.id().to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    #[cfg(unix)] let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", ch.id())]).stdout(Stdio::null()).stderr(Stdio::null()).status(); // negative pid: the whole group
    let _ = ch.kill(); let _ = ch.wait();
}

// A failure. `code` is set when the UI can offer fixes for it (same codes as the web server).
#[derive(Default, Clone, Debug)]
pub struct GErr {
    pub code: &'static str, pub msg: String, pub ahead: u32, pub up: String, pub branch: String, pub cand: Option<String>,
    pub files: Vec<String>, pub op: String, pub detail: String, pub name: String, pub force: bool,
}
impl From<String> for GErr { fn from(msg: String) -> Self { GErr { msg, ..Default::default() } } }
impl From<&str> for GErr { fn from(msg: &str) -> Self { msg.to_string().into() } }
pub fn ge(code: &'static str, msg: impl Into<String>) -> GErr { GErr { code, msg: msg.into(), ..Default::default() } }
pub type R<T = String> = Result<T, GErr>;

// ---------- jobs: progress, cancel, timeout ----------
// A long operation runs on a worker thread inside `with_job`; every git process it spawns then reports progress to the Job and can be cancelled.
#[derive(Default, Clone)]
pub struct Progress { pub step: String, pub pct: Option<f32>, pub detail: String }
pub struct Job { pub cancel: AtomicBool, pub timeout: Option<Duration>, pub started: Instant, p: Mutex<Progress> }
impl Job {
    pub fn new(timeout: Option<Duration>) -> Arc<Job> { Arc::new(Job { cancel: AtomicBool::new(false), timeout, started: Instant::now(), p: Mutex::new(Progress::default()) }) }
    pub fn progress(&self) -> Progress { self.p.lock().map(|p| p.clone()).unwrap_or_default() }
    pub fn set(&self, f: impl FnOnce(&mut Progress)) { if let Ok(mut p) = self.p.lock() { f(&mut p); } }
}
thread_local! { static CUR: RefCell<Option<Arc<Job>>> = const { RefCell::new(None) }; }
pub fn with_job<T>(j: Arc<Job>, f: impl FnOnce() -> T) -> T { CUR.with(|c| *c.borrow_mut() = Some(j)); let r = f(); CUR.with(|c| *c.borrow_mut() = None); r }

fn step_for(args: &[&str]) -> Option<&'static str> { // what to tell the user while this git command runs
    Some(match *args.iter().find(|a| !a.starts_with('-'))? {
        "fetch" => "Fetching from the remote", "push" => "Pushing to the remote", "merge" => "Merging", "rebase" => "Rebasing", "cherry-pick" => "Cherry-picking",
        "revert" => "Reverting", "reset" => "Resetting", "stash" => "Stashing", "commit" => "Committing", "switch" => "Switching branch", "gc" => "Compacting the repository",
        "credential" => "Looking up your login", "reflog" => "Clearing old history", "fsck" => "Checking the repository", "clean" | "restore" | "rm" | "add" => "Updating files", "branch" | "tag" => "Updating refs", _ => return None,
    })
}
// "Receiving objects:  45% (45/100), 1.2 MiB | 2 MiB/s" -> ("Receiving objects", 0.45, "(45/100), ...")
fn parse_progress(line: &str) -> Option<(String, f32, String)> {
    let l = line.trim().trim_start_matches("remote:").trim();
    let (ci, pi) = (l.find(':')?, l.find('%')?);
    if ci > pi || !l[ci + 1..pi].trim().chars().all(|c| c.is_ascii_digit()) || l[ci + 1..pi].trim().is_empty() { return None; }
    let pct: f32 = l[ci + 1..pi].trim().parse().ok()?;
    Some((l[..ci].trim().to_string(), pct / 100.0, l[pi + 1..].trim().trim_start_matches(',').trim().to_string())).filter(|x| !x.0.is_empty())
}
fn cancelled() -> GErr { ge("cancelled", "Cancelled.") }
fn feed(line: &str, job: &Option<Arc<Job>>, acc: &mut String) { // progress lines go to the Job, everything else is kept as git's message
    match parse_progress(line) {
        Some((step, pct, detail)) => { if let Some(j) = job { j.set(|p| { p.step = step; p.pct = Some(pct); p.detail = detail; }); } }
        None => if !line.trim().is_empty() { acc.push_str(line); acc.push('\n'); },
    }
}

// ---------- SSH ----------
// The app has no terminal to answer ssh's questions: BatchMode fails at once instead of waiting for a passphrase or password,
// accept-new trusts a host's key the first time (as GitHub Desktop does) and still refuses a key that changed later.
pub const SSH: &str = "ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new";
fn talks_to_remote(args: &[&str]) -> bool { matches!(args.iter().find(|a| !a.starts_with('-')), Some(&("fetch" | "push" | "pull" | "ls-remote" | "clone" | "submodule"))) }
// someone who picked their own ssh (plink, 1Password, a per-repo key) keeps it: our variable would override theirs
fn user_set_ssh(repo: &str) -> bool {
    ["GIT_SSH_COMMAND", "GIT_SSH"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
        || hidden(&mut Command::new("git")).args(["-C", repo, "config", "--get", "core.sshCommand"]).stdin(Stdio::null()).stderr(Stdio::null()).output().is_ok_and(|o| !o.stdout.trim_ascii().is_empty())
}
pub fn ssh_dir() -> std::path::PathBuf { // where ssh itself looks: %USERPROFILE%\.ssh on Windows, ~/.ssh elsewhere
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).or_else(|| std::env::var_os("HOME")).unwrap_or_default();
    Path::new(&home).join(".ssh")
}
// the first public key ssh would try, as (file name, contents)
pub fn public_key() -> Option<(String, String)> {
    ["id_ed25519", "id_ecdsa", "id_rsa"].iter().find_map(|n| { let f = format!("{n}.pub"); std::fs::read_to_string(ssh_dir().join(&f)).ok().map(|k| (f, k.trim().to_string())) })
}
// no passphrase: the app cannot type one, and a key with one needs ssh-agent running before it works here
pub fn create_key() -> R {
    let dir = ssh_dir(); std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let key = dir.join("id_ed25519");
    if key.exists() { return Err(format!("{} already exists, so I left it alone.", key.display()).into()); }
    let o = hidden(&mut Command::new("ssh-keygen")).args(["-q", "-t", "ed25519", "-N", "", "-C", "GitMastardy", "-f"]).arg(&key).stdin(Stdio::null()).output()
        .map_err(|e| format!("Could not run ssh-keygen ({e}). Install OpenSSH, then try again."))?;
    if !o.status.success() { return Err(String::from_utf8_lossy(&o.stderr).trim().to_string().into()); }
    Ok(format!("Created {}.pub", key.display()))
}
// Ok(github's greeting) when GitHub accepts this computer's key
pub fn test_github() -> R {
    let o = hidden(&mut Command::new("ssh")).args(["-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new", "-o", "ConnectTimeout=15", "git@github.com"]).stdin(Stdio::null()).output()
        .map_err(|e| format!("Could not run ssh ({e}). Install OpenSSH, then try again."))?;
    let msg = String::from_utf8_lossy(&o.stderr).trim().to_string(); // GitHub answers on stderr and exits 1 even on success
    if msg.contains("successfully authenticated") { Ok(msg) } else { Err(msg.into()) }
}
pub fn open_in_browser(url: &str) {
    #[cfg(windows)] let mut c = { let mut c = Command::new("rundll32"); c.args(["url.dll,FileProtocolHandler", url]); c };
    #[cfg(target_os = "macos")] let mut c = { let mut c = Command::new("open"); c.arg(url); c };
    #[cfg(all(unix, not(target_os = "macos")))] let mut c = { let mut c = Command::new("xdg-open"); c.arg(url); c };
    let _ = hidden(&mut c).spawn();
}

pub fn step(s: &str) { if let Some(j) = CUR.with(|c| c.borrow().clone()) { j.set(|p| { p.step = s.into(); p.pct = None; p.detail.clear(); }); } }
fn exec(repo: &str, args: &[&str], input: Option<&str>) -> R<(String, String)> { exec_env(repo, args, input, &[]) }
pub fn exec_env(repo: &str, args: &[&str], input: Option<&str>, env: &[(&str, &str)]) -> R<(String, String)> {
    if let Some(s) = step_for(args) { step(s); }
    let mut c = Command::new("git");
    if talks_to_remote(args) && !user_set_ssh(repo) { c.env("GIT_SSH_COMMAND", SSH); }
    c.arg("-C").arg(repo).args(args).env("GIT_EDITOR", "true").env("GIT_TERMINAL_PROMPT", "0").envs(env.iter().copied());
    run_proc(c, input)
}
// run a program to its end as (stdout, stderr), reporting to and stoppable through the current Job
pub fn run_proc(mut c: Command, input: Option<&str>) -> R<(String, String)> {
    let job = CUR.with(|c| c.borrow().clone());
    if job.as_ref().is_some_and(|j| j.cancel.load(Ordering::Relaxed)) { return Err(cancelled()); }
    let name = c.get_program().to_string_lossy().into_owned();
    hidden(&mut c).stdout(Stdio::piped()).stderr(Stdio::piped())
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }); // null stdin: a credential prompt fails instead of hanging
    let mut ch = c.spawn().map_err(|e| format!("cannot run {name}: {e}"))?;
    if let (Some(i), Some(mut si)) = (input, ch.stdin.take()) { let _ = si.write_all(i.as_bytes()); }
    let (mut so, mut se) = (ch.stdout.take().unwrap(), ch.stderr.take().unwrap());
    let out_t = std::thread::spawn(move || { let mut b = Vec::new(); let _ = so.read_to_end(&mut b); b });
    let jp = job.clone();
    let err_t = std::thread::spawn(move || { // progress rewrites its own line with \r, so split on both
        let (mut acc, mut cur, mut buf) = (String::new(), Vec::<u8>::new(), [0u8; 4096]);
        loop {
            match se.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => for &b in &buf[..n] { if b == b'\r' || b == b'\n' { if !cur.is_empty() { feed(&String::from_utf8_lossy(&cur), &jp, &mut acc); cur.clear(); } } else { cur.push(b); } },
            }
        }
        if !cur.is_empty() { feed(&String::from_utf8_lossy(&cur), &jp, &mut acc); }
        acc
    });
    let status = match &job {
        None => ch.wait().map_err(|e| e.to_string())?,
        Some(j) => loop {
            if let Some(s) = ch.try_wait().map_err(|e| e.to_string())? { break s; }
            let stop = if j.cancel.load(Ordering::Relaxed) { Some(cancelled()) }
                else if j.timeout.map_or(false, |t| j.started.elapsed() > t) {
                    Some(ge("timeout", format!("Timed out after {} seconds, so I stopped it. The remote may be unreachable, or waiting for a login (run the same command once in a terminal to see).", j.timeout.map_or(0, |t| t.as_secs()))))
                } else { None };
            if let Some(e) = stop { kill_tree(&mut ch); let _ = out_t.join(); let _ = err_t.join(); return Err(e); }
            std::thread::sleep(Duration::from_millis(20));
        },
    };
    let out = String::from_utf8_lossy(&out_t.join().unwrap_or_default()).into_owned(); let err = err_t.join().unwrap_or_default();
    if status.success() { return Ok((out, err)); }
    let m = if !err.trim().is_empty() { err.trim() } else if !out.trim().is_empty() { out.trim() } else { return Err(format!("{name} failed").into()) };
    Err(m.into())
}
pub fn g(r: &str, a: &[&str]) -> R { exec(r, a, None).map(|x| x.0) } // stdout, for parsing
pub fn ga(r: &str, a: &[&str]) -> R { exec(r, a, None).map(|(o, e)| format!("{o}{e}").trim().to_string()) } // for actions: progress is on stderr
fn gi(r: &str, a: &[&str], input: &str) -> R { exec(r, a, Some(input)).map(|x| x.0) }
pub fn ok(r: &str, a: &[&str]) -> bool { exec(r, a, None).is_ok() }

// ---------- data ----------
#[derive(Clone, Default)]
pub struct Commit { pub hash: String, pub parents: Vec<String>, pub author: String, pub date: String, pub refs: Vec<String>, pub subject: String }
#[derive(Clone)]
pub struct RefInfo { pub full: String, pub name: String, pub head: bool, pub upstream: String, pub track: String, pub remote: Option<String>, pub short: String }
#[derive(Clone)]
pub struct Stash { pub i: usize, pub rf: String, pub hash: String, pub date: String, pub msg: String }
#[derive(Clone)]
pub struct Entry { pub code: [char; 2], pub file: String }
impl Entry {
    pub fn untracked(&self) -> bool { self.code == ['?', '?'] }
    pub fn staged(&self) -> bool { !self.untracked() && self.code[0] != ' ' }
    pub fn unstaged(&self) -> bool { self.untracked() || self.code[1] != ' ' }
    pub fn conflict(&self) -> bool { self.code[0] == 'U' || self.code[1] == 'U' || self.code == ['A', 'A'] || self.code == ['D', 'D'] }
}
#[derive(Clone, Default)]
pub struct Head { pub oid: String, pub branch: String, pub upstream: Option<String>, pub ahead: u32, pub behind: u32, pub stashes: usize, pub op: Option<&'static str>, pub conflicts: usize }
#[derive(Default)]
#[derive(Clone)]
pub struct Sub { pub path: String, pub sha: String, pub state: char }
#[derive(Clone, Default)]
pub struct Details { pub parents: Vec<String>, pub author: String, pub author_date: String, pub committer: String, pub committer_date: String, pub body: String }
#[derive(Default)]
pub struct Snap { pub total: usize, pub subs: Vec<Sub>, pub commits: Vec<Commit>, pub refs: Vec<RefInfo>, pub remotes: Vec<String>, pub forges: Vec<Forge>, pub stashes: Vec<Stash>, pub status: Vec<Entry>, pub head: Head, pub error: String }
#[derive(Clone)]
pub struct CleanupInfo { pub stashes: Vec<Stash>, pub backups: Vec<String>, pub unreachable: usize, pub size_kib: u64 }

impl Snap {
    pub fn load(repo: &str, hidden: &[String]) -> Snap {
        let (mut commits, mut refs, mut stashes, mut status, mut head) = (Ok(vec![]), (vec![], vec![]), vec![], vec![], Head::default());
        std::thread::scope(|s| {
            let a = s.spawn(|| log(repo, hidden)); let b = s.spawn(|| branches(repo)); let c = s.spawn(|| stash_list(repo));
            let d = s.spawn(|| status_of(repo)); let e = s.spawn(|| head_of(repo));
            commits = a.join().unwrap(); refs = b.join().unwrap(); stashes = c.join().unwrap(); status = d.join().unwrap(); head = e.join().unwrap();
        });
        let remotes = std::mem::take(&mut refs.1);
        let total = count_all(repo); let subs = submodules(repo);
        head.stashes = stashes.len(); head.conflicts = status.iter().filter(|e| e.conflict()).count(); head.op = op_state(repo);
        let (mut commits, error) = match commits { Ok(c) => (c, String::new()), Err(e) => (vec![], e.msg) };
        // stashes show up in the history as a node sitting just above the commit they were made on
        for s in &stashes {
            let out = g(repo, &["rev-list", "--parents", "-n1", &s.hash]).unwrap_or_default();
            let Some(base) = out.split_whitespace().nth(1).map(String::from) else { continue };
            if let Some(pos) = commits.iter().position(|c| c.hash == base) {
                commits.insert(pos, Commit { hash: s.hash.clone(), parents: vec![base], author: "stash".into(), date: s.date.clone(), refs: vec![s.rf.clone()], subject: s.msg.clone() });
            }
        }
        Snap { total, subs, commits, refs: refs.0, remotes, forges: crate::forge::remotes(repo), stashes, status, head, error }
    }
}

fn remotes_of(r: &str) -> R<Vec<String>> { Ok(g(r, &["remote"])?.lines().filter(|l| !l.is_empty()).map(String::from).collect()) }
fn log(r: &str, hidden: &[String]) -> R<Vec<Commit>> {
    // branches/remotes/tags (+ HEAD), not --all: --all also draws stash internals. --exclude hides refs the user turned off; it applies to the next selector only
    let mut a: Vec<String> = vec!["log".into()];
    for (opt, prefix) in [("--branches", "refs/heads/"), ("--remotes", "refs/remotes/"), ("--tags", "refs/tags/")] {
        for h in hidden { if let Some(n) = h.strip_prefix(prefix) { a.push(format!("--exclude={n}")); } }
        a.push(opt.into());
    }
    let head_ref = g(r, &["symbolic-ref", "-q", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_default();
    if ok(r, &["rev-parse", "--verify", "--quiet", "HEAD"]) && !hidden.contains(&head_ref) { a.push("HEAD".into()); }
    a.extend(["--date-order".to_string(), "--format=%H%x1f%P%x1f%an%x1f%aI%x1f%D%x1f%s".to_string()]);
    Ok(g(r, &sv(&a))?.lines().filter_map(|l| {
        let f: Vec<&str> = l.split('\x1f').collect();
        (f.len() == 6).then(|| Commit { hash: f[0].into(), parents: f[1].split_whitespace().map(String::from).collect(), author: f[2].into(), date: f[3].into(),
            refs: f[4].split(", ").filter(|s| !s.is_empty()).map(String::from).collect(), subject: f[5].into() })
    }).collect())
}
fn count_all(r: &str) -> usize { g(r, &["rev-list", "--count", "--branches", "--remotes", "--tags"]).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0) }
fn submodules(r: &str) -> Vec<Sub> { // " 1a2b3c path (describe)": first char is the state (' ' ok, '-' not initialised, '+' out of date, 'U' conflict)
    g(r, &["submodule", "status"]).unwrap_or_default().lines().filter(|l| l.len() > 2).map(|l| {
        let state = l.chars().next().unwrap_or(' '); let mut p = l[1..].split_whitespace();
        Sub { sha: p.next().unwrap_or("").chars().take(7).collect(), path: p.next().unwrap_or("").to_string(), state }
    }).collect()
}
pub fn commit_details(r: &str, hash: &str) -> Option<Details> {
    let o = g(r, &["show", "-s", "--format=%H%x1f%P%x1f%an%x1f%aI%x1f%cn%x1f%cI%x1f%B", hash]).ok()?;
    let f: Vec<&str> = o.splitn(7, '\x1f').collect();
    (f.len() == 7).then(|| Details { parents: f[1].split_whitespace().map(String::from).collect(), author: f[2].into(), author_date: f[3].into(), committer: f[4].into(), committer_date: f[5].into(), body: f[6].trim().to_string() })
}
pub fn tree_files(r: &str, hash: &str) -> Vec<Entry> { // every file in the commit's snapshot ("View all files")
    g(r, &["ls-tree", "-r", "--name-only", "-z", hash]).unwrap_or_default().split('\0').filter(|s| !s.is_empty()).take(20000).map(|f| Entry { code: [' ', ' '], file: f.to_string() }).collect()
}
fn branches(r: &str) -> (Vec<RefInfo>, Vec<String>) {
    let remotes = remotes_of(r).unwrap_or_default();
    let out = g(r, &["for-each-ref", "--format=%(refname)%00%(refname:short)%00%(HEAD)%00%(symref)%00%(upstream:short)%00%(upstream:track,nobracket)", "refs/heads", "refs/remotes", "refs/tags"]).unwrap_or_default();
    let refs = out.lines().filter(|l| !l.is_empty()).filter_map(|l| {
        let f: Vec<&str> = l.split('\0').collect();
        if f.len() < 6 || !f[3].is_empty() { return None; } // symref: origin/HEAD is only a pointer
        let mut b = RefInfo { full: f[0].into(), name: f[1].into(), head: f[2] == "*", upstream: f[4].into(), track: f[5].into(), remote: None, short: f[1].into() };
        if let Some(rest) = f[0].strip_prefix("refs/remotes/") { // remote names may contain '/': take the longest match
            let rm = remotes.iter().filter(|x| rest.starts_with(&format!("{x}/"))).max_by_key(|x| x.len()).cloned().unwrap_or_else(|| rest.split('/').next().unwrap_or("").to_string());
            b.short = rest[rm.len() + 1..].to_string(); b.name = format!("{rm}/{}", b.short); b.remote = Some(rm);
        }
        Some(b)
    }).collect();
    (refs, remotes)
}
fn stash_list(r: &str) -> Vec<Stash> {
    g(r, &["stash", "list", "--format=%gd%x1f%H%x1f%cI%x1f%gs"]).unwrap_or_default().lines().filter(|l| !l.is_empty()).enumerate().map(|(i, l)| {
        let f: Vec<&str> = l.split('\x1f').collect();
        Stash { i, rf: f[0].into(), hash: f.get(1).unwrap_or(&"").to_string(), date: f.get(2).unwrap_or(&"").to_string(), msg: f.get(3).unwrap_or(&"").to_string() }
    }).collect()
}
pub fn status_of(r: &str) -> Vec<Entry> {
    let out = g(r, &["status", "--porcelain=v1", "-z"]).unwrap_or_default();
    let mut t = out.split('\0'); let mut v = vec![];
    while let Some(e) = t.next() {
        let c: Vec<char> = e.chars().collect();
        if c.len() < 4 { continue; }
        if c[0] == 'R' || c[0] == 'C' { t.next(); } // old path follows as its own token
        v.push(Entry { code: [c[0], c[1]], file: e[3..].to_string() });
    }
    v
}
fn head_of(r: &str) -> Head {
    let out = g(r, &["status", "--porcelain=v2", "--branch", "-uno"]);
    let Ok(out) = out else { return Head { branch: "(not a repo)".into(), ..Default::default() } };
    let mut h = Head::default();
    for l in out.lines() {
        if let Some(x) = l.strip_prefix("# branch.oid ") { h.oid = x.into(); }
        else if let Some(x) = l.strip_prefix("# branch.head ") { h.branch = x.into(); }
        else if let Some(x) = l.strip_prefix("# branch.upstream ") { h.upstream = Some(x.into()); }
        else if let Some(x) = l.strip_prefix("# branch.ab ") { let mut p = x.split(' '); h.ahead = p.next().and_then(|s| s.trim_start_matches('+').parse().ok()).unwrap_or(0); h.behind = p.next().and_then(|s| s.trim_start_matches('-').parse().ok()).unwrap_or(0); }
    }
    h
}
pub fn commit_files(r: &str, hash: &str) -> Vec<Entry> { // --first-parent: a merge shows what it brought in
    name_status(&g(r, &["show", "--format=", "--first-parent", "--name-status", "-z", hash]).unwrap_or_default())
}
pub fn name_status(out: &str) -> Vec<Entry> { // git's --name-status -z
    let mut t = out.split('\0').filter(|s| !s.is_empty()); let mut v = vec![];
    while let Some(s) = t.next() {
        let c = s.chars().next().unwrap_or(' '); let mut p = t.next().unwrap_or("");
        if c == 'R' || c == 'C' { p = t.next().unwrap_or(p); }
        v.push(Entry { code: [c, ' '], file: p.to_string() });
    }
    v
}
pub fn file_text(r: &str, file: &str, hash: Option<&str>) -> String {
    let t = match hash {
        Some(h) => g(r, &["show", &format!("{h}:{file}")]).unwrap_or_else(|e| format!("[not available: {}]", e.msg)),
        None => { let p = Path::new(r).join(file.trim_end_matches('/'));
            match std::fs::metadata(&p) { Ok(m) if m.is_file() && m.len() > 2 * 1024 * 1024 => return format!("[file too large: {} bytes]", m.len()),
                Ok(m) if m.is_file() => String::from_utf8_lossy(&std::fs::read(&p).unwrap_or_default()).into_owned(),
                Ok(_) => "[not a file]".into(), Err(e) => format!("[not available: {e}]") } }
    };
    if t.contains('\0') { "[binary file]".into() } else { t }
}
// `u` lines of context around each change: 3 for hunks, a huge number for the whole file
// the name a file had at the start of a "from..to" range, when it was renamed in it
pub fn renamed_from(r: &str, range: &str, file: &str) -> Option<String> {
    let out = g(r, &["diff", "-M", "--diff-filter=R", "--name-status", "-z", range]).ok()?; let t: Vec<&str> = out.split('\0').collect();
    t.chunks_exact(3).find(|x| x[2] == file).map(|x| x[1].to_string()) // status, old, new
}
// `hash`: a commit's own changes, or a "from..to" range
pub fn diff_text(r: &str, file: &str, hash: Option<&str>, staged: bool, untracked: bool, u: u32) -> String {
    let u = format!("-U{u}");
    if let Some(h) = hash.filter(|h| h.contains("..")) {
        let old = renamed_from(r, h, file); let mut a = vec!["diff", "-M", &u, h, "--", file]; a.extend(old.as_deref()); // both names, or a renamed file looks all new
        return g(r, &a).unwrap_or_else(|e| e.msg);
    }
    if let Some(h) = hash { return g(r, &["show", "--format=", "--first-parent", &u, h, "--", file]).unwrap_or_else(|e| e.msg); }
    if untracked { // git diff shows nothing for untracked files: fake an all-added diff
        let t = file_text(r, file, None);
        if t.starts_with("[binary") || t.starts_with("[file too") || t.starts_with("[not") { return t; }
        let lines: Vec<&str> = t.lines().collect();
        return format!("diff --git a/{file} b/{file}\nnew file mode 100644\n--- /dev/null\n+++ b/{file}\n@@ -0,0 +1,{} @@\n", lines.len()) + &lines.iter().map(|l| format!("+{l}\n")).collect::<String>();
    }
    let mut a = vec!["diff"]; if staged { a.push("--cached"); } a.extend([u.as_str(), "--", file]);
    g(r, &a).unwrap_or_else(|e| e.msg)
}
// who last touched each line; uncommitted lines come back with an all-zero hash
#[derive(Clone, Default)]
pub struct Blame { pub hash: String, pub author: String, pub time: i64, pub summary: String, pub file: String } // file: the line's path in that commit
pub fn blame(r: &str, file: &str, hash: Option<&str>) -> Vec<Blame> {
    let mut a = vec!["blame", "--line-porcelain"]; if let Some(h) = hash { a.push(h); } a.extend(["--", file]);
    let (mut v, mut cur) = (vec![], Blame::default());
    for l in g(r, &a).unwrap_or_default().lines() {
        if l.starts_with('\t') { v.push(std::mem::take(&mut cur)); } // the line's content ends its record
        else if cur.hash.is_empty() { cur.hash = l.split(' ').next().unwrap_or("").into(); }
        else if let Some(x) = l.strip_prefix("author ") { cur.author = x.into(); }
        else if let Some(x) = l.strip_prefix("author-time ") { cur.time = x.parse().unwrap_or(0); }
        else if let Some(x) = l.strip_prefix("summary ") { cur.summary = x.into(); }
        else if let Some(x) = l.strip_prefix("filename ") { cur.file = x.into(); }
    }
    v
}
// commits that changed a file, newest first, following renames; each with the path the file had then
pub fn file_history(r: &str, file: &str) -> Vec<(Commit, String)> {
    let out = g(r, &["log", "--follow", "--name-only", "--format=%x1e%H%x1f%an%x1f%aI%x1f%s", "--", file]).unwrap_or_default();
    out.split('\x1e').filter_map(|rec| {
        let mut ls = rec.lines(); let f: Vec<&str> = ls.next()?.split('\x1f').collect();
        let path = ls.filter(|l| !l.is_empty()).last().unwrap_or(file).to_string();
        (f.len() == 4).then(|| (Commit { hash: f[0].into(), author: f[1].into(), date: f[2].into(), subject: f[3].into(), ..Default::default() }, path))
    }).collect()
}
pub fn op_state(r: &str) -> Option<&'static str> {
    let gd = g(r, &["rev-parse", "--absolute-git-dir"]).ok()?; let gd = Path::new(gd.trim());
    [("rebase-merge", "rebase"), ("rebase-apply", "rebase"), ("MERGE_HEAD", "merge"), ("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert")]
        .iter().find(|(f, _)| gd.join(f).exists()).map(|x| x.1)
}
pub fn cleanup_info(r: &str) -> CleanupInfo {
    let backups = branches(r).0.iter().filter(|b| is_backup(&b.full)).map(|b| b.name.clone()).collect();
    let fsck = g(r, &["fsck", "--unreachable", "--no-reflogs", "--no-progress"]).unwrap_or_default();
    let unreachable = fsck.lines().filter(|l| l.starts_with("unreachable commit ")).count();
    let co = g(r, &["count-objects", "-v"]).unwrap_or_default();
    let n = |k: &str| co.lines().find_map(|l| l.strip_prefix(k).and_then(|x| x.trim().parse::<u64>().ok())).unwrap_or(0);
    CleanupInfo { stashes: stash_list(r), backups, unreachable, size_kib: n("size:") + n("size-pack:") + n("size-garbage:") }
}

// ---------- helpers ----------
fn is_backup(full: &str) -> bool { // branches made by "Use remote version"
    full.strip_prefix("refs/heads/backup/").map_or(false, |s| s.len() > 15 && s.as_bytes()[s.len() - 15] == b'-' && s[s.len() - 14..].bytes().all(|b| b.is_ascii_digit()))
}
pub fn ref_exists(r: &str, full: &str) -> bool { ok(r, &["show-ref", "--verify", "--quiet", full]) }
pub fn ref_name(r: &str, n: &str) -> R {
    if n.is_empty() || n.starts_with('-') { return Err("bad branch name".into()); }
    if !ok(r, &["check-ref-format", "--branch", n]) { return Err(format!("invalid branch name: {n}").into()); }
    Ok(n.to_string())
}
fn resolve_ref(r: &str, rf: &str) -> R { // any branch/tag/commit, never something git could read as an option
    if rf.is_empty() || rf.starts_with('-') { return Err("bad ref".into()); }
    g(r, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{rf}^{{commit}}")]).map(|s| s.trim().to_string()).map_err(|_| format!("unknown ref {rf}").into())
}
pub fn upstream(r: &str) -> Option<String> { g(r, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).ok().map(|s| s.trim().to_string()) }
pub fn split_remote(r: &str, name: &str) -> R<(String, String)> { // "origin/feat/x" -> ("origin", "feat/x")
    let rm = remotes_of(r)?.into_iter().filter(|x| name.starts_with(&format!("{x}/"))).max_by_key(|x| x.len());
    match rm { Some(rm) if ref_exists(r, &format!("refs/remotes/{name}")) => { let b = name[rm.len() + 1..].to_string(); Ok((rm, b)) } _ => Err(format!("unknown remote branch {name}").into()) }
}
fn with_conflicts(r: &str, args: &[&str]) -> R { // run a merge/rebase/...; turn a conflict stop into a structured error
    ga(r, args).map_err(|e| {
        let files: Vec<String> = status_of(r).into_iter().filter(|s| s.conflict()).map(|s| s.file).collect();
        if files.is_empty() { return e; }
        GErr { files: files.clone(), op: op_state(r).unwrap_or(args[0]).to_string(), detail: e.msg, ..ge("conflict", format!("The {} stopped because of conflicts in {} file(s).", args[0], files.len())) }
    })
}
fn in_progress(r: &str) -> R<()> {
    match op_state(r) { Some(op) => Err(GErr { op: op.into(), ..ge("inprogress", format!("A {op} is already in progress. Finish it (Continue) or Abort it first.")) }), None => Ok(()) }
}
fn commit_op(r: &str, cmd: &str, extra: &[&str], hash: &str) -> R {
    let h = resolve_ref(r, hash)?; in_progress(r)?;
    let merge = g(r, &["rev-list", "--parents", "-n1", &h])?.trim().split(' ').count() > 2; // merge commits replay relative to the first parent
    let mut a = vec![cmd]; a.extend(extra); if merge { a.extend(["-m", "1"]); } a.push(&h);
    with_conflicts(r, &a)
}
fn stamp() -> String { // UTC yyyymmddhhmmss without a date crate
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (s.div_euclid(86400), s.rem_euclid(86400));
    let z = days + 719468; let era = z.div_euclid(146097); let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153; let d = doy - (153 * mp + 2) / 5 + 1; let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}{m:02}{d:02}{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}
fn sv(v: &[String]) -> Vec<&str> { v.iter().map(|s| s.as_str()).collect() }
fn need(v: &[String]) -> R<()> { if v.is_empty() { Err("files required".into()) } else { Ok(()) } }

// ---------- writes ----------
#[derive(Clone)]
pub enum Op {
    Stage(Vec<String>), Unstage(Vec<String>), Commit(String), ApplyHunk { patch: String, reverse: bool, index: bool, worktree: bool }, // which of the index and the working copy the patch goes to
    Discard { files: Vec<String>, staged: bool }, Delete(Vec<String>),
    Branch { name: String, from: Option<String> }, Checkout { name: String, remote: bool }, CheckoutCommit(String),
    Push { branch: Option<String>, force: bool }, Pull(String), Abort, Continue, Fetch(Option<String>),
    Merge { rf: String, unrelated: bool }, Rebase(String), RenameBranch { from: String, to: String }, DeleteBranch { name: String, force: bool },
    DeleteRemoteBranch(String), DeleteTag(String), PushTag(String), Stash, Pop, StashApply { i: usize, pop: bool }, StashDrop(usize),
    Ignore { patterns: Vec<String>, untrack: bool }, Cleanup(String), CherryPick(String), Revert(String), Reset { hash: String, mode: String }, Tag { name: String, hash: String },
    Restore { branch: Option<String>, hash: String }, SubmoduleUpdate, Amend(String),
    PrCheckout(Pr), PrAct(Pr, PrAct), PrCreate { forge: Forge, target: String, title: String, body: String, draft: bool },
}

impl Op {
    pub fn is_net(&self) -> bool { matches!(self, Op::Pull(_) | Op::Push { .. } | Op::Fetch(_) | Op::DeleteRemoteBranch(_) | Op::PushTag(_) | Op::SubmoduleUpdate | Op::PrCheckout(_) | Op::PrAct(..) | Op::PrCreate { .. }) }
    pub fn exec(&self, r: &str) -> R {
        match self {
            Op::Stage(f) => { need(f)?; let mut a = vec!["add", "--"]; a.extend(sv(f)); ga(r, &a) }
            Op::Unstage(f) => { need(f)?; let mut a = vec!["restore", "--staged", "--"]; a.extend(sv(f)); ga(r, &a) } // fails in a repo with zero commits
            Op::Commit(m) => { if m.trim().is_empty() { return Err("empty commit message".into()); } ga(r, &["commit", "-m", m]) }
            Op::Amend(m) => { if m.trim().is_empty() { return Err("empty commit message".into()); } ga(r, &["commit", "--amend", "-m", m]) }
            Op::ApplyHunk { patch, reverse, index, worktree } => {
                let run = |cached: bool, check: bool| { let mut a = vec!["apply", "--recount"]; if cached { a.push("--cached"); } if check { a.push("--check"); } if *reverse { a.push("-R"); } a.push("-"); gi(r, &a, patch) };
                if *index && *worktree { run(true, true)?; } // both: make sure the index will take it before the working copy changes
                let mut out = String::new(); if *worktree { out = run(false, false)?; } if *index { out = run(true, false)?; } Ok(out)
            }
            Op::Discard { files, staged } => {
                need(files)?; let want: HashSet<&String> = files.iter().collect();
                let (mut clean, mut wt, mut rm, mut head) = (vec![], vec![], vec![], vec![]);
                for s in status_of(r) {
                    if !want.contains(&s.file) { continue; }
                    if s.untracked() { clean.push(s.file); }                       // untracked: remove it
                    else if !staged { wt.push(s.file); }                            // restore working tree from index
                    else if s.code[0] == 'A' || s.code[0] == 'C' { rm.push(s.file); } // new in index: remove entirely
                    else { head.push(s.file); }
                }
                let n = clean.len() + wt.len() + rm.len() + head.len();
                let run = |pre: &[&str], f: &Vec<String>| -> R<()> { if f.is_empty() { return Ok(()); } let mut a = pre.to_vec(); a.extend(sv(f)); ga(r, &a).map(|_| ()) };
                run(&["clean", "-fdq", "--"], &clean)?; run(&["restore", "--worktree", "--"], &wt)?; run(&["rm", "-fq", "--"], &rm)?;
                run(&["restore", "--source=HEAD", "--staged", "--worktree", "--"], &head)?;
                Ok(format!("discarded {n} path(s)"))
            }
            Op::Delete(files) => { // remove from disk (git sees a deletion)
                need(files)?; let root = Path::new(r);
                for f in files { // refuse anything that leaves the repo or touches .git
                    let rel = Path::new(f.trim_end_matches('/'));
                    let bad = rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
                        || matches!(rel.components().next(), Some(Component::Normal(n)) if n.to_string_lossy().eq_ignore_ascii_case(".git"));
                    if bad || rel.as_os_str().is_empty() { return Err(format!("refusing to delete {f}").into()); }
                }
                for f in files { let p = root.join(f.trim_end_matches('/')); if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) }.map_err(|e| e.to_string())?; }
                Ok(format!("deleted {} path(s)", files.len()))
            }
            Op::Branch { name, from } => {
                let n = ref_name(r, name)?; let mut a = vec!["switch", "--no-track", "-c", &n]; // no-track: pushing publishes its own branch, never the start point's
                if let Some(f) = from { resolve_ref(r, f)?; a.push(f); }
                ga(r, &a)
            }
            Op::Checkout { name, remote } => {
                if *remote {
                    let (rm, b) = split_remote(r, name)?; let local = ref_name(r, &b)?;
                    if ref_exists(r, &format!("refs/heads/{local}")) { return ga(r, &["switch", &local]); }
                    return ga(r, &["switch", "--track", "-c", &local, &format!("{rm}/{b}")]);
                }
                let n = ref_name(r, name)?;
                if !ref_exists(r, &format!("refs/heads/{n}")) { return Err(format!("no local branch {n}").into()); }
                ga(r, &["switch", &n])
            }
            Op::CheckoutCommit(h) => ga(r, &["switch", "--detach", &resolve_ref(r, h)?]),
            Op::Push { branch, force } => push(r, branch.as_deref(), *force),
            Op::Pull(mode) => pull(r, mode),
            Op::Abort => { let op = op_state(r).ok_or("Nothing to abort: no merge, rebase, cherry-pick or revert in progress.")?; ga(r, &[op, "--abort"])?; Ok(format!("{op} aborted: back to where you were before.")) }
            Op::Continue => {
                let op = op_state(r).ok_or("Nothing to continue: no operation in progress.")?;
                let left: Vec<String> = status_of(r).into_iter().filter(|s| s.conflict()).map(|s| s.file).collect();
                if !left.is_empty() { return Err(GErr { files: left.clone(), op: op.into(), ..ge("conflict", format!("{} file(s) still have unresolved conflicts. Edit them to remove the <<<<<<< / >>>>>>> markers, stage them, then Continue.", left.len())) }); }
                if op == "merge" { ga(r, &["commit", "--no-edit"]) } else { with_conflicts(r, &[op, "--continue"]) }
            }
            Op::Fetch(rm) => match rm {
                None => ga(r, &["fetch", "--all", "--prune", "--progress"]),
                Some(x) => { if !remotes_of(r)?.contains(x) { return Err(format!("unknown remote {x}").into()); } ga(r, &["fetch", "--prune", "--progress", x]) }
            },
            Op::Merge { rf, unrelated } => { // merge any branch/tag/commit into the current branch
                resolve_ref(r, rf)?; in_progress(r)?;
                let base = g(r, &["merge-base", "HEAD", rf]).map(|s| s.trim().to_string()).unwrap_or_default();
                if base.is_empty() && !unrelated { return Err(GErr { name: rf.clone(), ..ge("unrelatedmerge", format!("{rf} and your current branch have unrelated histories: they share no common commit.")) }); }
                let mut a = vec!["merge", "--no-edit", "--autostash"]; if base.is_empty() { a.push("--allow-unrelated-histories"); } a.push(rf);
                with_conflicts(r, &a)
            }
            Op::Rebase(rf) => { resolve_ref(r, rf)?; in_progress(r)?; with_conflicts(r, &["rebase", "--autostash", rf]) }
            Op::RenameBranch { from, to } => { let (f, t) = (ref_name(r, from)?, ref_name(r, to)?); ga(r, &["branch", "-m", &f, &t]).map(|o| if o.is_empty() { format!("renamed {f} to {t}") } else { o }) }
            Op::DeleteBranch { name, force } => {
                let n = ref_name(r, name)?;
                ga(r, &["branch", if *force { "-D" } else { "-d" }, &n]).map_err(|e| if e.msg.to_lowercase().contains("not fully merged") { GErr { name: n.clone(), ..ge("unmerged", format!("{n} has commits that are not merged anywhere else. Deleting it may lose them.")) } } else { e })
            }
            Op::DeleteRemoteBranch(name) => { let (rm, b) = split_remote(r, name)?; ga(r, &["push", &rm, "--delete", &b]) }
            Op::DeleteTag(name) => { let n = ref_name(r, name)?; if !ref_exists(r, &format!("refs/tags/{n}")) { return Err(format!("no tag {n}").into()); } ga(r, &["tag", "-d", &n]) }
            Op::PushTag(name) => {
                let n = ref_name(r, name)?; let remotes = remotes_of(r)?;
                if remotes.is_empty() { return Err(ge("noremote", "This repository has no remote configured, so there is nowhere to push to.")); }
                let rm = if remotes.iter().any(|x| x == "origin") { "origin".to_string() } else { remotes[0].clone() };
                ga(r, &["push", "--progress", &rm, &format!("refs/tags/{n}")])
            }
            Op::Stash => ga(r, &["stash", "push", "--include-untracked"]),
            Op::Pop => ga(r, &["stash", "pop"]),
            Op::StashApply { i, pop } => ga(r, &["stash", if *pop { "pop" } else { "apply" }, &format!("stash@{{{i}}}")]),
            Op::StashDrop(i) => ga(r, &["stash", "drop", &format!("stash@{{{i}}}")]),
            Op::Ignore { patterns, untrack } => ignore(r, patterns, *untrack),
            Op::Cleanup(what) => match what.as_str() {
                "stashes" => { ga(r, &["stash", "clear"])?; Ok("All stashes dropped.".into()) }
                "backups" => {
                    let names: Vec<String> = branches(r).0.into_iter().filter(|b| is_backup(&b.full)).map(|b| b.name).collect();
                    if !names.is_empty() { let mut a = vec!["branch", "-D"]; a.extend(sv(&names)); ga(r, &a)?; }
                    Ok(format!("Deleted {} backup branch(es).", names.len()))
                }
                "gc" => { // forget reflog history of dead commits, then actually delete them and repack
                    let before = cleanup_info(r).size_kib;
                    ga(r, &["reflog", "expire", "--expire=now", "--expire-unreachable=now", "--all"])?; ga(r, &["gc", "--prune=now", "--quiet"])?;
                    Ok(format!("Purged unreachable commits and compacted the repository: {before} KiB -> {} KiB.", cleanup_info(r).size_kib))
                }
                _ => Err("bad cleanup target".into()),
            },
            Op::CherryPick(h) => commit_op(r, "cherry-pick", &[], h),
            Op::Revert(h) => commit_op(r, "revert", &["--no-edit"], h),
            Op::Reset { hash, mode } => {
                if !["soft", "mixed", "hard"].contains(&mode.as_str()) { return Err("bad reset mode".into()); }
                ga(r, &["reset", &format!("--{mode}"), &resolve_ref(r, hash)?]).map(|o| if o.is_empty() { format!("reset --{mode} done") } else { o })
            }
            Op::Restore { branch, hash } => { // undo / redo: go back to where the branch (and HEAD) was, keeping uncommitted work (reset --keep refuses if it would lose any)
                let cur = g(r, &["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default().trim().to_string();
                match branch {
                    Some(b) => if *b != cur { ga(r, &["switch", &ref_name(r, b)?])?; },
                    None => if !cur.is_empty() { ga(r, &["switch", "--detach", &resolve_ref(r, hash)?])?; },
                }
                if g(r, &["rev-parse", "HEAD"])?.trim() != hash { ga(r, &["reset", "--keep", &resolve_ref(r, hash)?])?; }
                Ok("Restored".into())
            }
            Op::PrCheckout(pr) => forge::checkout(r, pr),
            Op::PrAct(pr, a) => forge::act(r, pr, a),
            Op::PrCreate { forge: f, target, title, body, draft } => forge::create(r, f, target, title, body, *draft),
            Op::SubmoduleUpdate => ga(r, &["submodule", "update", "--init", "--recursive", "--progress"]),
            Op::Tag { name, hash } => { let n = ref_name(r, name)?; ga(r, &["tag", &n, &resolve_ref(r, hash)?]).map(|o| if o.is_empty() { format!("tag {n} created") } else { o }) }
        }
    }
}

pub fn push(r: &str, branch: Option<&str>, force: bool) -> R {
    let fl: Vec<&str> = if force { vec!["--force-with-lease"] } else { vec![] };
    let cur = g(r, &["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default().trim().to_string();
    let other = match branch { Some(b) if b != cur => Some(ref_name(r, b)?), _ => None };
    let noremote = || ge("noremote", "This repository has no remote configured, so there is nowhere to push to.");
    let mut args: Vec<String> = vec!["push".into(), "--progress".into()]; args.extend(fl.iter().map(|s| s.to_string()));
    if let Some(o) = &other { // a branch that isn't checked out: push it to its configured remote branch (or same name)
        if !ref_exists(r, &format!("refs/heads/{o}")) { return Err(format!("no local branch {o}").into()); }
        let cfg = |k: &str| g(r, &["config", "--get", &format!("branch.{o}.{k}")]).map(|x| x.trim().to_string()).unwrap_or_default();
        let remotes = remotes_of(r)?; let (rm, merge) = (cfg("remote"), cfg("merge"));
        let remote = if remotes.contains(&rm) { rm } else if remotes.iter().any(|x| x == "origin") { "origin".into() } else { remotes.first().cloned().ok_or_else(noremote)? };
        args.extend(["-u".into(), remote, format!("refs/heads/{o}:{}", if merge.is_empty() { format!("refs/heads/{o}") } else { merge })]);
    } else if upstream(r).is_none() {
        let remotes = remotes_of(r)?; if remotes.is_empty() { return Err(noremote()); }
        args.extend(["-u".into(), if remotes.iter().any(|x| x == "origin") { "origin".into() } else { remotes[0].clone() }, "HEAD".into()]);
    }
    ga(r, &sv(&args)).map_err(|e| {
        let m = e.msg.to_lowercase();
        if m.contains("[rejected]") || m.contains("non-fast-forward") || m.contains("fetch first") || m.contains("stale info") || (m.contains("[remote rejected]") && (m.contains("non-fast") || m.contains("stale"))) {
            GErr { force, detail: e.msg, ..ge("rejected", if force { "Force push refused: the remote changed since your last fetch. Fetch, check the remote commits, then try again." } else { "Push rejected: the remote branch has commits that your branch does not have." }) }
        } else { e }
    })
}

fn pull(r: &str, mode: &str) -> R {
    let mut mode = mode.to_string();
    let branch = g(r, &["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default().trim().to_string();
    in_progress(r)?;
    if branch.is_empty() { return Err(ge("detached", "HEAD is detached (not on a branch). Check out a branch before pulling.")); }
    let up = match upstream(r) {
        Some(u) => { ga(r, &["fetch", "--prune", "--progress"])?; u }
        None => {
            ga(r, &["fetch", "--all", "--prune", "--progress"])?;
            let remotes = remotes_of(r)?;
            let cands: Vec<String> = remotes.iter().filter(|x| ref_exists(r, &format!("refs/remotes/{x}/{branch}"))).map(|x| format!("{x}/{branch}")).collect();
            let cand = if cands.contains(&format!("origin/{branch}")) { Some(format!("origin/{branch}")) } else { cands.first().cloned() };
            let (Some(c), "track") = (&cand, mode.as_str()) else {
                return Err(GErr { branch: branch.clone(), cand: cand.clone(), ..ge("noupstream", format!("Branch {branch} is not tracking a remote branch.{}", match &cand { Some(c) => format!(" {c} exists."), None if !remotes.is_empty() => format!(" No remote has a {branch} branch yet: push to create it."), None => " No remote is configured.".into() })) });
            };
            ga(r, &["branch", &format!("--set-upstream-to={c}")])?; mode.clear(); c.clone()
        }
    };
    if mode == "track" { mode.clear(); }
    let base = g(r, &["merge-base", "HEAD", &up]).map(|s| s.trim().to_string()).unwrap_or_default();
    let counts = g(r, &["rev-list", "--left-right", "--count", &format!("HEAD...{up}")])?;
    let mut it = counts.split_whitespace().map(|x| x.parse::<u32>().unwrap_or(0)); let (ahead, behind) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
    let info = |code: &'static str, msg: String| GErr { ahead, up: up.clone(), branch: branch.clone(), ..ge(code, msg) };
    match mode.as_str() {
        "" => {
            if behind == 0 { return Ok(format!("Already up to date with {up}") + &if ahead > 0 { format!(" (you are {ahead} commit(s) ahead: push to publish them).") } else { ".".into() }); }
            if base.is_empty() { return Err(info("unrelated", format!("Your {branch} and {up} have completely unrelated histories: they share no common commit. You have {ahead} commit(s), the remote has {behind}."))); }
            if ahead > 0 { return Err(info("diverged", format!("Your {branch} and {up} have diverged: {ahead} local commit(s) are not on the remote, and {behind} remote commit(s) are not here."))); }
            ga(r, &["merge", "--ff-only", "--autostash", &up])
        }
        "merge" => { let mut a = vec!["merge", "--no-edit", "--autostash"]; if base.is_empty() { a.push("--allow-unrelated-histories"); } a.push(&up); with_conflicts(r, &a) }
        "rebase" => with_conflicts(r, &["rebase", "--autostash", &up]),
        "reset" => { // keep everything recoverable: old tip on a backup branch, dirty files in a stash
            let backup = format!("backup/{branch}-{}", stamp()); ga(r, &["branch", &backup])?;
            let mut note = String::new();
            if !g(r, &["status", "--porcelain"])?.trim().is_empty() { ga(r, &["stash", "push", "-u", "-m", &format!("GitMastardy: before reset to {up}")])?; note = "\nUncommitted changes were stashed (use Pop to get them back).".into(); }
            ga(r, &["reset", "--hard", &up])?;
            Ok(format!("{branch} now matches {up}.\nYour previous commits are kept on branch {backup}.{note}"))
        }
        _ => Err("bad mode".into()),
    }
}

// append patterns to the root .gitignore; tracked files matching them need `untrack` to stop being tracked
fn ignore(r: &str, pats: &[String], untrack: bool) -> R {
    let pats: Vec<String> = pats.iter().map(|x| x.trim().to_string()).collect();
    if pats.is_empty() || pats.iter().any(|x| x.is_empty() || x.contains('\n') || x.contains('\r') || x.len() > 1000) { return Err("bad pattern".into()); }
    let gi_path = Path::new(r).join(".gitignore"); let cur = std::fs::read_to_string(&gi_path).unwrap_or_default();
    let nl = if cur.contains("\r\n") { "\r\n" } else { "\n" };
    let have: HashSet<&str> = cur.lines().map(|l| l.trim()).collect();
    let add: Vec<&String> = pats.iter().filter(|x| !have.contains(x.as_str())).collect();
    if !add.is_empty() {
        let mut s = cur.clone(); if !s.is_empty() && !s.ends_with('\n') { s += nl; }
        for p in &add { s += p; s += nl; }
        std::fs::write(&gi_path, s).map_err(|e| e.to_string())?;
    }
    // tracked/staged files now matched by one of OUR patterns (check-ignore understands folder patterns)
    let all = g(r, &["ls-files", "-z", "-c"])?; let files: Vec<&str> = all.split('\0').filter(|s| !s.is_empty()).collect();
    let want: HashSet<&str> = pats.iter().map(|s| s.as_str()).collect(); let mut tracked: Vec<String> = vec![];
    if !files.is_empty() {
        let hits = gi(r, &["check-ignore", "--no-index", "-v", "-z", "--stdin"], &(files.join("\0") + "\0")).unwrap_or_default();
        let h: Vec<&str> = hits.split('\0').collect();
        let mut i = 0; while i + 3 < h.len() { if want.contains(h[i + 2]) { tracked.push(h[i + 3].to_string()); } i += 4; } // source, line, pattern, path
    }
    if !tracked.is_empty() && !untrack { return Err(GErr { files: tracked, ..ge("trackedignored", "files already tracked") }); }
    if !tracked.is_empty() { let mut a = vec!["rm", "-r", "--cached", "-q", "--"]; a.extend(sv(&tracked)); ga(r, &a)?; }
    Ok(format!("Ignoring {}", pats.join(", ")) + &if tracked.is_empty() { String::new() } else { format!(" · stopped tracking {} file(s)", tracked.len()) })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    pub fn tmp(name: &str) -> String { let p = std::env::temp_dir().join(format!("gm-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&p); std::fs::create_dir_all(&p).unwrap(); p.to_string_lossy().into_owned() }
    pub fn init(dir: &str) { ga(dir, &["init", "-q", "-b", "main"]).unwrap(); cfg(dir); }
    pub fn cfg(dir: &str) { for (k, v) in [("user.email", "t@t"), ("user.name", "t"), ("core.autocrlf", "false")] { ga(dir, &["config", k, v]).unwrap(); } }
    fn w(r: &str, f: &str, c: &str) { std::fs::write(Path::new(r).join(f), c).unwrap(); }
    pub fn commit(r: &str, f: &str, c: &str, m: &str) { w(r, f, c); Op::Stage(vec![f.into()]).exec(r).unwrap(); Op::Commit(m.into()).exec(r).unwrap(); }
    fn code(e: R) -> &'static str { match e { Err(e) => e.code, Ok(o) => panic!("expected an error, got: {o}") } }
    pub fn head(r: &str) -> String { g(r, &["rev-parse", "HEAD"]).unwrap().trim().to_string() }
    fn read(r: &str, f: &str) -> String { std::fs::read_to_string(Path::new(r).join(f)).unwrap().replace("\r\n", "\n") }

    #[test]
    fn details_hidden_undo() {
        let d = tmp("det"); let r = d.as_str(); init(r);
        commit(r, "a.txt", "1\n", "first\n\nbody line"); let one = head(r);
        Op::Branch { name: "feat".into(), from: None }.exec(r).unwrap(); commit(r, "f.txt", "f\n", "feat work");
        Op::Checkout { name: "main".into(), remote: false }.exec(r).unwrap(); commit(r, "b.txt", "b\n", "second"); let two = head(r);
        let dt = commit_details(r, &one).unwrap(); assert_eq!((dt.author.as_str(), dt.body.as_str()), ("t", "first\n\nbody line")); assert!(dt.parents.is_empty());
        assert_eq!(commit_details(r, &two).unwrap().parents, vec![one.clone()]);
        assert_eq!(tree_files(r, &two).len(), 2); assert_eq!(Snap::load(r, &[]).head.oid, two);
        // hiding a branch removes its commits from the graph, and the total stays honest
        let all = Snap::load(r, &[]); assert_eq!(all.commits.len(), 3); assert_eq!(all.total, 3);
        let s = Snap::load(r, &["refs/heads/feat".to_string()]); assert_eq!(s.commits.len(), 2); assert_eq!(s.total, 3);
        let s = Snap::load(r, &["refs/heads/main".to_string()]); assert_eq!(s.commits.len(), 2, "hiding the checked-out branch must not bring it back through HEAD");
        // undo / redo: step back to the first commit and forward again, keeping a dirty file
        w(r, "dirty.txt", "x");
        Op::Restore { branch: Some("main".into()), hash: one.clone() }.exec(r).unwrap(); assert_eq!(head(r), one); assert!(Path::new(r).join("dirty.txt").exists());
        Op::Restore { branch: Some("main".into()), hash: two.clone() }.exec(r).unwrap(); assert_eq!(head(r), two);
        // undoing a branch switch
        Op::Checkout { name: "feat".into(), remote: false }.exec(r).unwrap();
        Op::Restore { branch: Some("main".into()), hash: two.clone() }.exec(r).unwrap(); assert_eq!(Snap::load(r, &[]).head.branch, "main");
        Op::Restore { branch: None, hash: one.clone() }.exec(r).unwrap(); assert_eq!(Snap::load(r, &[]).head.branch, "(detached)"); assert_eq!(head(r), one);
        assert!(Snap::load(r, &[]).subs.is_empty());
    }

    #[test]
    fn ssh_command_only_when_ours() {
        assert!(talks_to_remote(&["fetch", "--all"]) && talks_to_remote(&["push", "--progress", "origin"]) && talks_to_remote(&["submodule", "update"]));
        assert!(!talks_to_remote(&["status"]) && !talks_to_remote(&["-c", "alias.slow=!sleep 20", "slow"]));
        let d = tmp("ssh"); let r = d.as_str(); init(r);
        if std::env::var_os("GIT_SSH_COMMAND").is_none() && std::env::var_os("GIT_SSH").is_none() { assert!(!user_set_ssh(r) || ok(r, &["config", "--get", "core.sshCommand"])); }
        ga(r, &["config", "core.sshCommand", "ssh -i mykey"]).unwrap(); assert!(user_set_ssh(r), "a repo's own sshCommand must win");
    }
    #[test]
    fn progress_lines() {
        assert_eq!(parse_progress("Receiving objects:  45% (45/100), 1.2 MiB | 2.0 MiB/s"), Some(("Receiving objects".into(), 0.45, "(45/100), 1.2 MiB | 2.0 MiB/s".into())));
        assert_eq!(parse_progress("remote: Compressing objects: 100% (3/3), done.").map(|x| (x.0, x.1)), Some(("Compressing objects".into(), 1.0)));
        assert!(parse_progress("fatal: unable to access 'x': 50% of nothing").is_none()); // real errors are not swallowed as progress
        assert!(parse_progress("To origin\n   abc..def  main -> main").is_none());
    }
    #[test]
    fn cancel_and_timeout() {
        let d = tmp("job"); let r = d.as_str(); init(r);
        let slow = ["-c", "alias.slow=!sleep 20", "slow"]; // a git command that takes 20s
        // cancel: stops within a second and takes the process tree with it
        let j = Job::new(None); let j2 = j.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); j2.cancel.store(true, Ordering::Relaxed); });
        let t = Instant::now(); let e = with_job(j, || ga(r, &slow)).unwrap_err();
        assert_eq!(e.code, "cancelled"); assert!(t.elapsed() < Duration::from_secs(5), "cancel took {:?}", t.elapsed());
        // an already-cancelled job refuses to start another step (multi-step ops stop cleanly)
        let j = Job::new(None); j.cancel.store(true, Ordering::Relaxed);
        assert_eq!(with_job(j, || ga(r, &["status"])).unwrap_err().code, "cancelled");
        // timeout
        let t = Instant::now(); let e = with_job(Job::new(Some(Duration::from_millis(500))), || ga(r, &slow)).unwrap_err();
        assert_eq!(e.code, "timeout"); assert!(t.elapsed() < Duration::from_secs(5));
        // normal commands are unaffected, and later calls outside a job still work
        assert!(with_job(Job::new(Some(Duration::from_secs(30))), || ga(r, &["status"])).is_ok()); assert!(ga(r, &["status"]).is_ok());
    }

    #[test]
    fn basic_ops() {
        let d = tmp("basic"); let r = d.as_str(); init(r);
        commit(r, "a.txt", "1\n", "one"); commit(r, "b.txt", "b\n", "two");
        let two = head(r);
        assert_eq!(Snap::load(r, &[]).commits.len(), 2);
        // branch / checkout / unmerged delete / rename
        Op::Branch { name: "feat".into(), from: None }.exec(r).unwrap(); commit(r, "f.txt", "f\n", "feat work");
        Op::Checkout { name: "main".into(), remote: false }.exec(r).unwrap();
        assert_eq!(code(Op::DeleteBranch { name: "feat".into(), force: false }.exec(r)), "unmerged");
        Op::RenameBranch { from: "feat".into(), to: "feat2".into() }.exec(r).unwrap();
        Op::DeleteBranch { name: "feat2".into(), force: true }.exec(r).unwrap();
        assert!(Op::Branch { name: "--x".into(), from: None }.exec(r).is_err());
        // tags
        Op::Tag { name: "v1".into(), hash: two.clone() }.exec(r).unwrap(); assert!(Snap::load(r, &[]).refs.iter().any(|b| b.name == "v1"));
        Op::DeleteTag("v1".into()).exec(r).unwrap(); assert!(!Snap::load(r, &[]).refs.iter().any(|b| b.name == "v1"));
        // stash / apply / drop / pop
        w(r, "a.txt", "dirty\n"); w(r, "new.txt", "n\n");
        Op::Stash.exec(r).unwrap(); assert!(Snap::load(r, &[]).status.is_empty()); assert_eq!(Snap::load(r, &[]).stashes.len(), 1);
        Op::StashApply { i: 0, pop: false }.exec(r).unwrap(); assert_eq!(Snap::load(r, &[]).status.len(), 2);
        Op::Discard { files: vec!["a.txt".into(), "new.txt".into()], staged: false }.exec(r).unwrap(); assert!(Snap::load(r, &[]).status.is_empty());
        assert!(!Path::new(r).join("new.txt").exists());
        Op::StashApply { i: 0, pop: true }.exec(r).unwrap(); assert_eq!(Snap::load(r, &[]).stashes.len(), 0);
        Op::Discard { files: vec!["a.txt".into(), "new.txt".into()], staged: false }.exec(r).unwrap();
        // staged discard back to HEAD
        w(r, "a.txt", "staged\n"); Op::Stage(vec!["a.txt".into()]).exec(r).unwrap();
        Op::Discard { files: vec!["a.txt".into()], staged: true }.exec(r).unwrap(); assert_eq!(read(r, "a.txt"), "1\n"); assert!(Snap::load(r, &[]).status.is_empty());
        // hunk staging round trip
        w(r, "a.txt", "1\nmore\n");
        let diff = diff_text(r, "a.txt", None, false, false, 3); assert!(diff.contains("@@"));
        // blame: the committed line is "one", the new one is not committed yet; history lists the one commit
        let b = blame(r, "a.txt", None); assert_eq!(b.len(), 2); assert_eq!(b[0].summary, "one"); assert_eq!(b[0].file, "a.txt"); assert!(b[1].hash.bytes().all(|c| c == b'0'));
        let h = file_history(r, "a.txt"); assert_eq!(h.len(), 1); assert_eq!(h[0].0.subject, "one"); assert_eq!(h[0].1, "a.txt");
        Op::ApplyHunk { patch: diff, reverse: false, index: true, worktree: false }.exec(r).unwrap(); assert!(Snap::load(r, &[]).status.iter().any(|e| e.file == "a.txt" && e.staged()));
        let sd = diff_text(r, "a.txt", None, true, false, 3);
        Op::ApplyHunk { patch: sd, reverse: true, index: true, worktree: false }.exec(r).unwrap(); assert!(Snap::load(r, &[]).status.iter().all(|e| !e.staged()));
        Op::Discard { files: vec!["a.txt".into()], staged: false }.exec(r).unwrap();
        // revert / reset
        Op::Revert(two.clone()).exec(r).unwrap(); assert!(!Path::new(r).join("b.txt").exists());
        Op::Reset { hash: two.clone(), mode: "hard".into() }.exec(r).unwrap(); assert!(Path::new(r).join("b.txt").exists());
        Op::Reset { hash: two.clone(), mode: "soft".into() }.exec(r).unwrap();
        assert!(Op::Reset { hash: two.clone(), mode: "bogus".into() }.exec(r).is_err());
        // detached checkout, commit viewer helpers
        Op::CheckoutCommit(two.clone()).exec(r).unwrap(); assert_eq!(Snap::load(r, &[]).head.branch, "(detached)");
        assert_eq!(code(Op::Pull(String::new()).exec(r)), "detached");
        Op::Checkout { name: "main".into(), remote: false }.exec(r).unwrap();
        let files = commit_files(r, &two); assert_eq!(files.len(), 1); assert_eq!(files[0].file, "b.txt");
        assert!(file_text(r, "b.txt", Some(&two)).starts_with('b'));
        // ignore: tracked files need confirmation, then are untracked
        commit(r, "x.log", "l\n", "log");
        assert_eq!(code(Op::Ignore { patterns: vec!["*.log".into()], untrack: false }.exec(r)), "trackedignored");
        Op::Ignore { patterns: vec!["*.log".into()], untrack: true }.exec(r).unwrap();
        assert!(Snap::load(r, &[]).status.iter().any(|e| e.file == "x.log" && e.code[0] == 'D'));
        // delete guards
        w(r, "gone.txt", "x"); Op::Delete(vec!["gone.txt".into()]).exec(r).unwrap(); assert!(!Path::new(r).join("gone.txt").exists());
        assert!(Op::Delete(vec!["../evil".into()]).exec(r).is_err()); assert!(Op::Delete(vec![".git".into()]).exec(r).is_err()); assert!(Op::Delete(vec![".GIT/config".into()]).exec(r).is_err());
        // cleanup dialog data + actions
        let c = cleanup_info(r); assert!(c.size_kib > 0);
        Op::Cleanup("gc".into()).exec(r).unwrap(); assert!(Op::Cleanup("nope".into()).exec(r).is_err());
        assert_eq!(code(Op::Push { branch: None, force: false }.exec(r)), "noremote");
    }

    #[test]
    fn conflicts() {
        let d = tmp("conf"); let r = d.as_str(); init(r);
        commit(r, "a.txt", "base\n", "base"); let base = head(r);
        Op::Branch { name: "other".into(), from: None }.exec(r).unwrap(); commit(r, "a.txt", "other\n", "other");
        Op::Checkout { name: "main".into(), remote: false }.exec(r).unwrap(); commit(r, "a.txt", "main\n", "main");
        let e = Op::Merge { rf: "other".into(), unrelated: false }.exec(r).unwrap_err();
        assert_eq!(e.code, "conflict"); assert_eq!(e.files, vec!["a.txt".to_string()]); assert_eq!(op_state(r), Some("merge"));
        assert_eq!(Snap::load(r, &[]).head.conflicts, 1);
        assert_eq!(code(Op::Merge { rf: "other".into(), unrelated: false }.exec(r)), "inprogress");
        assert_eq!(code(Op::Continue.exec(r)), "conflict"); // still unresolved
        w(r, "a.txt", "fixed\n"); Op::Stage(vec!["a.txt".into()]).exec(r).unwrap(); Op::Continue.exec(r).unwrap();
        assert_eq!(op_state(r), None);
        // revert of an old commit conflicts, then aborts cleanly
        let e = Op::Revert(base.clone()).exec(r).unwrap_err(); assert_eq!(e.code, "conflict"); assert_eq!(op_state(r), Some("revert"));
        Op::Abort.exec(r).unwrap(); assert_eq!(op_state(r), None); assert_eq!(read(r, "a.txt"), "fixed\n");
        // cherry-pick conflict then abort; merge commits get -m 1
        let other = g(r, &["rev-parse", "other"]).unwrap().trim().to_string();
        assert_eq!(code(Op::CherryPick(other).exec(r)), "conflict"); Op::Abort.exec(r).unwrap();
        let merge = head(r); let p1 = g(r, &["rev-parse", "HEAD^1"]).unwrap().trim().to_string();
        Op::Branch { name: "pick".into(), from: Some(p1) }.exec(r).unwrap(); commit(r, "x.txt", "x\n", "side");
        Op::CherryPick(merge).exec(r).unwrap(); assert_eq!(read(r, "a.txt"), "fixed\n"); // a merge commit replays relative to its first parent (-m 1)
        // rebase conflict, abort
        Op::Checkout { name: "main".into(), remote: false }.exec(r).unwrap();
        assert!(Op::Abort.exec(r).is_err()); // nothing in progress
        // unrelated histories
        let u = tmp("unrel"); init(&u); commit(&u, "z.txt", "z\n", "z");
        ga(r, &["fetch", &u, "main:unrel"]).unwrap();
        assert_eq!(code(Op::Merge { rf: "unrel".into(), unrelated: false }.exec(r)), "unrelatedmerge");
        Op::Merge { rf: "unrel".into(), unrelated: true }.exec(r).unwrap();
    }

    #[test]
    fn remote_flows() {
        let bare = tmp("bare"); ga(&bare, &["init", "-q", "--bare", "-b", "main"]).unwrap();
        let ad = tmp("a"); let a = ad.as_str(); init(a); ga(a, &["remote", "add", "origin", &bare]).unwrap();
        commit(a, "f.txt", "1\n", "one");
        Op::Push { branch: None, force: false }.exec(a).unwrap(); // no upstream yet: sets it
        let h = Snap::load(a, &[]).head; assert_eq!(h.upstream.as_deref(), Some("origin/main")); assert_eq!((h.ahead, h.behind), (0, 0));
        let bd = tmp("b"); let b = bd.as_str(); ga(".", &["clone", "-q", &bare, b]).unwrap(); cfg(b);
        commit(b, "f.txt", "2\n", "two"); Op::Push { branch: None, force: false }.exec(b).unwrap();
        Op::Fetch(None).exec(a).unwrap(); assert_eq!(Snap::load(a, &[]).head.behind, 1);
        Op::Pull(String::new()).exec(a).unwrap(); assert_eq!(read(a, "f.txt"), "2\n");
        assert!(Op::Pull(String::new()).exec(a).unwrap().starts_with("Already up to date"));
        // diverge
        commit(a, "g.txt", "a\n", "a-local"); commit(b, "h.txt", "b\n", "b-remote"); Op::Push { branch: None, force: false }.exec(b).unwrap();
        assert_eq!(code(Op::Push { branch: None, force: false }.exec(a)), "rejected");
        let e = Op::Pull(String::new()).exec(a).unwrap_err(); assert_eq!(e.code, "diverged"); assert_eq!((e.ahead, e.up.as_str()), (1, "origin/main"));
        Op::Pull("merge".into()).exec(a).unwrap(); Op::Push { branch: None, force: false }.exec(a).unwrap();
        // diverge again and take the remote version: old tip kept on a backup branch, dirty files stashed
        Op::Pull(String::new()).exec(b).unwrap(); commit(b, "i.txt", "i\n", "b2"); Op::Push { branch: None, force: false }.exec(b).unwrap();
        commit(a, "j.txt", "j\n", "a2"); w(a, "dirty.txt", "d");
        assert_eq!(code(Op::Pull(String::new()).exec(a)), "diverged");
        Op::Pull("reset".into()).exec(a).unwrap();
        let s = Snap::load(a, &[]); assert!(s.refs.iter().any(|b| is_backup(&b.full))); assert_eq!(s.stashes.len(), 1); assert!(!Path::new(a).join("j.txt").exists());
        assert_eq!(cleanup_info(a).backups.len(), 1);
        Op::Cleanup("backups".into()).exec(a).unwrap(); Op::Cleanup("stashes".into()).exec(a).unwrap();
        let c = cleanup_info(a); assert_eq!((c.backups.len(), c.stashes.len()), (0, 0));
        // force push (with lease) after fetching
        commit(a, "k.txt", "k\n", "a3"); Op::Reset { hash: "HEAD~1".into(), mode: "hard".into() }.exec(a).unwrap(); commit(a, "k.txt", "k2\n", "a3b");
        Op::Fetch(None).exec(a).unwrap(); Op::Push { branch: None, force: true }.exec(a).unwrap_or_else(|e| { assert_eq!(e.code, "rejected"); String::new() });
        // remote branches: publish, checkout as local, delete from remote
        Op::Pull("reset".into()).exec(a).ok();
        Op::Branch { name: "topic".into(), from: None }.exec(b).unwrap(); commit(b, "t.txt", "t\n", "topic");
        Op::Push { branch: Some("topic".into()), force: false }.exec(b).unwrap();
        Op::Fetch(Some("origin".into())).exec(a).unwrap();
        let s = Snap::load(a, &[]); let rb = s.refs.iter().find(|r| r.name == "origin/topic").unwrap(); assert_eq!((rb.remote.as_deref(), rb.short.as_str()), (Some("origin"), "topic"));
        Op::Checkout { name: "origin/topic".into(), remote: true }.exec(a).unwrap(); assert_eq!(Snap::load(a, &[]).head.branch, "topic");
        assert_eq!(Snap::load(a, &[]).head.upstream.as_deref(), Some("origin/topic"));
        Op::Checkout { name: "main".into(), remote: false }.exec(a).unwrap();
        Op::DeleteRemoteBranch("origin/topic".into()).exec(a).unwrap();
        assert!(Op::Fetch(Some("nope".into())).exec(a).is_err());
        // branch without an upstream: pull explains, "track" fixes it
        Op::Branch { name: "lonely".into(), from: None }.exec(a).unwrap();
        let e = Op::Pull(String::new()).exec(a).unwrap_err(); assert_eq!((e.code, e.cand.clone()), ("noupstream", None));
        Op::Push { branch: None, force: false }.exec(a).unwrap(); // publishes it with -u
        Op::Checkout { name: "main".into(), remote: false }.exec(a).unwrap();
        // tags
        Op::Tag { name: "rel".into(), hash: head(a) }.exec(a).unwrap(); Op::PushTag("rel".into()).exec(a).unwrap();
        // a branch tracking nothing but with a same-named remote branch offers to track it
        ga(a, &["branch", "--unset-upstream", "lonely"]).unwrap(); Op::Checkout { name: "lonely".into(), remote: false }.exec(a).unwrap();
        let e = Op::Pull(String::new()).exec(a).unwrap_err(); assert_eq!((e.code, e.cand.as_deref()), ("noupstream", Some("origin/lonely")));
        Op::Pull("track".into()).exec(a).unwrap(); assert_eq!(Snap::load(a, &[]).head.upstream.as_deref(), Some("origin/lonely"));
    }
}
