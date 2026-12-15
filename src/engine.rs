//! UCI engine driver. One worker thread owns the engine process; a newer job always cancels the running one.

use crate::game::Game;
use crate::review::{terminal_of, PosEval};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum Score {
    Cp(i32),
    Mate(i32),
}

/// One principal variation. `score` is always from White's point of view.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PV {
    pub multipv: u32,
    pub depth: u32,
    pub score: Score,
    pub pv: Vec<String>,
}

pub struct SearchResult {
    pub lines: Vec<PV>,
    pub depth: u32,
}

#[derive(Clone)]
pub enum Limit {
    Depth(u32),
}

pub struct Proc {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<String>,
    pub name: String,
    opts: HashMap<String, (Option<i64>, Option<i64>)>,
    multipv: u32,
    pub dead: bool,
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.stdin.write_all(b"quit\n");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Proc {
    pub fn spawn(path: &str) -> Result<Proc, String> {
        let p = PathBuf::from(path);
        if !p.is_file() {
            return Err(format!("Engine not found: {path}"));
        }
        let mut cmd = Command::new(&p);
        if let Some(d) = p.parent() {
            if !d.as_os_str().is_empty() {
                cmd.current_dir(d);
            }
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not start engine: {e}"))?;
        let stdin = child.stdin.take().ok_or("engine has no stdin")?;
        let stdout = child.stdout.take().ok_or("engine has no stdout")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if line.contains(" currmove ") {
                    continue;
                }
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut me = Proc { child, stdin, rx, name: "Engine".into(), opts: HashMap::new(), multipv: 1, dead: false };
        me.send("uci");
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match me.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(l) => {
                    if let Some(n) = l.strip_prefix("id name ") {
                        me.name = n.trim().to_string();
                    } else if let Some(rest) = l.strip_prefix("option name ") {
                        if let Some(ti) = rest.find(" type ") {
                            let name = rest[..ti].to_lowercase();
                            let tail = &rest[ti..];
                            let grab = |key: &str| -> Option<i64> {
                                let i = tail.find(key)? + key.len();
                                tail[i..].split_whitespace().next()?.parse().ok()
                            };
                            me.opts.insert(name, (grab(" min "), grab(" max ")));
                        }
                    } else if l.trim() == "uciok" {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if Instant::now() > deadline {
                        return Err("The engine did not answer the UCI handshake".into());
                    }
                }
                Err(_) => return Err("The engine exited immediately".into()),
            }
        }
        Ok(me)
    }

    fn send(&mut self, cmd: &str) {
        if self.stdin.write_all(format!("{cmd}\n").as_bytes()).and_then(|_| self.stdin.flush()).is_err() {
            self.dead = true;
        }
    }

    fn set_option(&mut self, name: &str, value: i64) {
        if let Some((min, max)) = self.opts.get(&name.to_lowercase()).copied() {
            let mut v = value;
            if let Some(m) = max {
                v = v.min(m);
            }
            if let Some(m) = min {
                v = v.max(m);
            }
            self.send(&format!("setoption name {name} value {v}"));
        }
    }

    fn ready(&mut self) {
        self.send("isready");
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match self.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(l) if l.trim() == "readyok" => return,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.dead = true;
                    return;
                }
                _ => {}
            }
        }
    }

    pub fn configure(&mut self, threads: u32, hash: u32) {
        self.set_option("Threads", threads as i64);
        self.set_option("Hash", hash as i64);
        self.ready();
    }

    pub fn new_game(&mut self) {
        self.send("ucinewgame");
        self.ready();
    }

    pub fn search(
        &mut self,
        fen: &str,
        limit: Limit,
        multipv: u32,
        cancelled: &dyn Fn() -> bool,
        on_update: &mut dyn FnMut(&[PV]),
    ) -> Option<SearchResult> {
        if multipv != self.multipv {
            self.set_option("MultiPV", multipv as i64);
            self.multipv = multipv;
        }
        let white = fen.split(' ').nth(1) != Some("b");
        self.send(&format!("position fen {fen}"));
        match limit {
            Limit::Depth(d) => self.send(&format!("go depth {d}")),
        }
        let mut lines: BTreeMap<u32, PV> = BTreeMap::new();
        let (mut stopped, mut dirty) = (false, false);
        let mut last = Instant::now();
        loop {
            if !stopped && cancelled() {
                self.send("stop");
                stopped = true;
            }
            match self.rx.recv_timeout(Duration::from_millis(15)) {
                Ok(l) => {
                    if l.starts_with("info ") {
                        if let Some(pv) = parse_info(&l, white) {
                            lines.insert(pv.multipv, pv);
                            dirty = true;
                        }
                    } else if l.starts_with("bestmove") {
                        if stopped {
                            return None;
                        }
                        let v: Vec<PV> = lines.values().cloned().collect();
                        let depth = v.first().map(|p| p.depth).unwrap_or(0);
                        return Some(SearchResult { lines: v, depth });
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => {
                    self.dead = true;
                    return None;
                }
            }
            if dirty && last.elapsed() > Duration::from_millis(60) {
                let v: Vec<PV> = lines.values().cloned().collect();
                on_update(&v);
                dirty = false;
                last = Instant::now();
            }
        }
    }
}

fn parse_info(line: &str, white: bool) -> Option<PV> {
    let tk: Vec<&str> = line.split_whitespace().collect();
    let (mut depth, mut multipv, mut score, mut pv) = (0u32, 1u32, None, Vec::new());
    let mut i = 1;
    while i < tk.len() {
        match tk[i] {
            "depth" => {
                depth = tk.get(i + 1)?.parse().ok()?;
                i += 1;
            }
            "multipv" => {
                multipv = tk.get(i + 1)?.parse().ok()?;
                i += 1;
            }
            "score" => {
                let kind = *tk.get(i + 1)?;
                let v: i32 = tk.get(i + 2)?.parse().ok()?;
                if matches!(tk.get(i + 3), Some(&"lowerbound") | Some(&"upperbound")) {
                    return None;
                }
                score = Some(if kind == "mate" { Score::Mate(v) } else { Score::Cp(v) });
                i += 2;
            }
            "pv" => {
                pv = tk[i + 1..].iter().map(|s| s.to_string()).collect();
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let mut score = score?;
    if pv.is_empty() {
        return None;
    }
    if !white {
        score = match score {
            Score::Cp(c) => Score::Cp(-c),
            Score::Mate(m) => Score::Mate(-m),
        };
    }
    Some(PV { multipv, depth, score, pv })
}

// ---------------------------------------------------------------- worker

#[derive(Clone, PartialEq)]
pub struct EngineConfig {
    pub path: String,
    pub threads: u32,
    pub hash: u32,
}

pub enum Job {
    Configure(EngineConfig),
    Review { game: Arc<Game>, depth: u32 },
    Live { fen: String, depth: u32, lines: u32 },
    Quit,
}

struct Request {
    gen: u64,
    job: Job,
}

pub enum Event {
    Ready { name: String },
    Error(String),
    ReviewEval { gen: u64, idx: usize, eval: PosEval },
    ReviewDone { gen: u64 },
    Live { gen: u64, fen: String, lines: Vec<PV>, finished: bool },
}

#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<Request>,
    gen: Arc<AtomicU64>,
}

impl EngineHandle {
    pub fn spawn(emit: Arc<dyn Fn(Event) + Send + Sync>) -> EngineHandle {
        let (tx, rx) = mpsc::channel();
        let gen = Arc::new(AtomicU64::new(0));
        let g2 = gen.clone();
        std::thread::spawn(move || worker(rx, g2, emit));
        EngineHandle { tx, gen }
    }

    /// Submit a job; whatever was running is cancelled. Returns the job's generation number.
    pub fn submit(&self, job: Job) -> u64 {
        let g = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.tx.send(Request { gen: g, job });
        g
    }

    /// Cancel the running job without starting a new one.
    pub fn cancel(&self) -> u64 {
        self.gen.fetch_add(1, Ordering::SeqCst) + 1
    }
}

fn worker(rx: mpsc::Receiver<Request>, gen: Arc<AtomicU64>, emit: Arc<dyn Fn(Event) + Send + Sync>) {
    let mut cfg: Option<EngineConfig> = None;
    let mut proc: Option<Proc> = None;
    let mut dirty = true;
    while let Ok(first) = rx.recv() {
        let mut pending = vec![first];
        while let Ok(n) = rx.try_recv() {
            pending.push(n);
        }
        for r in &pending[..pending.len() - 1] {
            if let Job::Configure(c) = &r.job {
                cfg = Some(c.clone());
                dirty = true;
            }
        }
        let req = pending.pop().unwrap();
        match &req.job {
            Job::Quit => break,
            Job::Configure(c) => {
                cfg = Some(c.clone());
                dirty = true;
            }
            _ => {}
        }
        if matches!(req.job, Job::Configure(_)) || matches!(req.job, Job::Review { .. } | Job::Live { .. }) {
            if dirty || proc.as_ref().map_or(true, |p| p.dead) {
                proc = None;
                let Some(c) = cfg.clone() else {
                    emit(Event::Error("No engine configured".into()));
                    continue;
                };
                match Proc::spawn(&c.path) {
                    Ok(mut p) => {
                        p.configure(c.threads, c.hash);
                        emit(Event::Ready { name: p.name.clone() });
                        proc = Some(p);
                        dirty = false;
                    }
                    Err(e) => {
                        emit(Event::Error(e));
                        continue;
                    }
                }
            }
        }
        let Some(p) = proc.as_mut() else { continue };
        let cancelled = || gen.load(Ordering::SeqCst) != req.gen;
        match req.job {
            Job::Review { game, depth } => {
                p.new_game();
                let mut finished = true;
                let mut retries = 0;
                let mut idx = 0;
                while idx < game.positions.len() {
                    if cancelled() {
                        finished = false;
                        break;
                    }
                    let pos = &game.positions[idx];
                    let eval = if let Some(t) = terminal_of(pos) {
                        t
                    } else {
                        let fen = crate::game::fen_of(pos);
                        match p.search(&fen, Limit::Depth(depth), 2, &cancelled, &mut |_| {}) {
                            Some(r) => PosEval { lines: r.lines, depth: r.depth, terminal: None },
                            None => {
                                if p.dead && !cancelled() && retries < 3 {
                                    // the engine died: start a fresh one and redo this position
                                    retries += 1;
                                    if let Some(c) = cfg.clone() {
                                        if let Ok(mut np) = Proc::spawn(&c.path) {
                                            np.configure(c.threads, c.hash);
                                            np.new_game();
                                            *p = np;
                                            continue;
                                        }
                                    }
                                }
                                if p.dead {
                                    emit(Event::Error("The engine stopped unexpectedly".into()));
                                }
                                finished = false;
                                break;
                            }
                        }
                    };
                    emit(Event::ReviewEval { gen: req.gen, idx, eval });
                    idx += 1;
                }
                if finished {
                    emit(Event::ReviewDone { gen: req.gen });
                }
            }
            Job::Live { fen, depth, lines } => {
                let g = req.gen;
                let f2 = fen.clone();
                let e2 = emit.clone();
                let r = p.search(&fen, Limit::Depth(depth), lines, &cancelled, &mut |v| {
                    e2(Event::Live { gen: g, fen: f2.clone(), lines: v.to_vec(), finished: false })
                });
                if let Some(r) = r {
                    emit(Event::Live { gen: g, fen, lines: r.lines, finished: true });
                } else if p.dead && !cancelled() {
                    // restart the engine once and retry
                    let mut ok = false;
                    if let Some(c) = cfg.clone() {
                        if let Ok(mut np) = Proc::spawn(&c.path) {
                            np.configure(c.threads, c.hash);
                            *p = np;
                            let e3 = emit.clone();
                            let f3 = fen.clone();
                            if let Some(r) = p.search(&fen, Limit::Depth(depth), lines, &cancelled, &mut |v| {
                                e3(Event::Live { gen: g, fen: f3.clone(), lines: v.to_vec(), finished: false })
                            }) {
                                emit(Event::Live { gen: g, fen, lines: r.lines, finished: true });
                            }
                            ok = true;
                        }
                    }
                    if !ok {
                        emit(Event::Error("The engine stopped unexpectedly".into()));
                    }
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- discovery

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<String>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, depth - 1, out);
        } else {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
            if n.contains("stockfish") && !n.ends_with(".nnue") && is_executable(&p) {
                out.push(p.to_string_lossy().to_string());
            }
        }
    }
}

/// Stockfish on PATH, in common system folders, and in En Croissant / Pawn Appétit's data folders.
pub fn find_engines() -> Vec<String> {
    let mut found = Vec::new();
    if let Some(paths) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&paths) {
            let p = d.join("stockfish");
            if is_executable(&p) {
                found.push(p.to_string_lossy().to_string());
            }
        }
    }
    for p in ["/usr/bin/stockfish", "/usr/games/stockfish", "/usr/local/bin/stockfish"] {
        if is_executable(Path::new(p)) {
            found.push(p.to_string());
        }
    }
    if let Some(data) = dirs::data_dir() {
        for app in ["org.encroissant.app", "com.pawnappetit.app", "pawn-appetit", "en-croissant"] {
            walk(&data.join(app), 5, &mut found);
        }
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|p| seen.insert(p.clone()));
    found
}
