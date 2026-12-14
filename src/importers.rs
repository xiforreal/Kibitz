//! Fetch recent games from chess.com and Lichess.

use serde_json::Value;

pub struct Imported {
    pub white: String,
    pub black: String,
    pub wr: String,
    pub br: String,
    pub outcome: i32, // 0 draw, 1 win, 2 loss (for the searched user)
    pub res: String,
    pub speed: String,
    pub ago: String,
    pub pgn: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent("kibitz/0.2 (github.com/xiforreal/kibitz)")
        .timeout_global(Some(std::time::Duration::from_secs(25)))
        .build()
        .into()
}

fn get(url: &str, accept: &str) -> Result<String, String> {
    let mut resp = agent()
        .get(url)
        .header("Accept", accept)
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => "User not found".to_string(),
            ureq::Error::StatusCode(429) => "Rate limited — wait a minute and retry".to_string(),
            e => format!("Network error: {e}"),
        })?;
    resp.body_mut().with_config().limit(64 * 1024 * 1024).read_to_string().map_err(|e| format!("Read error: {e}"))
}

fn ago(secs_now: i64, then: i64) -> String {
    let d = (secs_now - then).max(0);
    match d {
        0..=3599 => format!("{}m ago", (d / 60).max(1)),
        3600..=86399 => format!("{}h ago", d / 3600),
        _ => format!("{}d ago", d / 86400),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn result_of(pgn: &str) -> String {
    pgn.lines()
        .find_map(|l| l.strip_prefix("[Result \"").and_then(|r| r.split('"').next()))
        .unwrap_or("*")
        .to_string()
}

fn outcome(res: &str, user_white: bool) -> i32 {
    match (res, user_white) {
        ("1-0", true) | ("0-1", false) => 1,
        ("1-0", false) | ("0-1", true) => 2,
        _ => 0,
    }
}

pub fn chesscom(user: &str) -> Result<Vec<Imported>, String> {
    let u = user.trim().to_lowercase();
    if u.is_empty() {
        return Err("Enter a username".into());
    }
    let idx: Value = serde_json::from_str(&get(&format!("https://api.chess.com/pub/player/{u}/games/archives"), "application/json")?)
        .map_err(|e| e.to_string())?;
    let archives: Vec<String> = idx["archives"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    if archives.is_empty() {
        return Err("No games found".into());
    }
    let mut out = vec![];
    for url in archives.iter().rev().take(2) {
        let v: Value = serde_json::from_str(&get(url, "application/json")?).map_err(|e| e.to_string())?;
        for g in v["games"].as_array().cloned().unwrap_or_default().iter().rev() {
            let Some(pgn) = g["pgn"].as_str() else { continue };
            let wn = g["white"]["username"].as_str().unwrap_or("?").to_string();
            let res = result_of(pgn);
            let user_white = wn.to_lowercase() == u;
            out.push(Imported {
                white: wn,
                black: g["black"]["username"].as_str().unwrap_or("?").to_string(),
                wr: g["white"]["rating"].as_i64().map(|r| r.to_string()).unwrap_or_default(),
                br: g["black"]["rating"].as_i64().map(|r| r.to_string()).unwrap_or_default(),
                outcome: outcome(&res, user_white),
                res,
                speed: g["time_class"].as_str().unwrap_or("").to_string(),
                ago: ago(now(), g["end_time"].as_i64().unwrap_or(0)),
                pgn: pgn.to_string(),
            });
            if out.len() >= 50 {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn lichess(user: &str) -> Result<Vec<Imported>, String> {
    let u = user.trim();
    if u.is_empty() {
        return Err("Enter a username".into());
    }
    let body = get(
        &format!("https://lichess.org/api/games/user/{u}?max=40&pgnInJson=true&clocks=true&opening=true"),
        "application/x-ndjson",
    )?;
    let mut out = vec![];
    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(g) = serde_json::from_str::<Value>(line) else { continue };
        let Some(pgn) = g["pgn"].as_str() else { continue };
        let name = |c: &str| g["players"][c]["user"]["name"].as_str().unwrap_or("Anonymous").to_string();
        let rating = |c: &str| g["players"][c]["rating"].as_i64().map(|r| r.to_string()).unwrap_or_default();
        let res = match g["winner"].as_str() {
            Some("white") => "1-0",
            Some("black") => "0-1",
            _ => "½-½",
        }
        .to_string();
        let user_white = name("white").to_lowercase() == u.to_lowercase();
        out.push(Imported {
            white: name("white"),
            black: name("black"),
            wr: rating("white"),
            br: rating("black"),
            outcome: outcome(&res, user_white),
            res,
            speed: g["speed"].as_str().unwrap_or("").to_string(),
            ago: ago(now(), g["createdAt"].as_i64().unwrap_or(0) / 1000),
            pgn: pgn.to_string(),
        });
    }
    if out.is_empty() {
        return Err("No games found".into());
    }
    Ok(out)
}
