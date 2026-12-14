//! Settings live in ~/.config/kibitz/settings.json, outside the repo, so updates never reset them.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const HASH_OPTS: [u32; 7] = [64, 128, 256, 512, 1024, 2048, 4096];
pub const DEPTH_OPTS: [u32; 4] = [12, 16, 20, 24];
pub const ANIM_OPTS: [i32; 4] = [0, 120, 200, 360];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub engine_path: String,
    pub threads: u32,
    pub hash: u32,
    pub review_depth: u32,
    pub live_lines: u32,
    pub live_depth: u32,
    pub board_theme: String,
    pub piece_set: String,
    pub coordinates: bool,
    pub animation_idx: usize,
    pub show_best_arrow: bool,
    pub show_badges: bool,
    pub tint_last_move: bool,
    pub figurines: bool,
    pub sounds: bool,
    pub volume: f32,
    pub chesscom_user: String,
    pub lichess_user: String,
}

impl Default for Settings {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(4);
        Settings {
            engine_path: String::new(),
            threads: cores.saturating_sub(2).max(1),
            hash: 1024,
            review_depth: 16,
            live_lines: 3,
            live_depth: 20,
            board_theme: "Green".into(),
            piece_set: "cburnett".into(),
            coordinates: true,
            animation_idx: 2,
            show_best_arrow: true,
            show_badges: true,
            tint_last_move: true,
            figurines: true,
            sounds: true,
            volume: 0.7,
            chesscom_user: String::new(),
            lichess_user: String::new(),
        }
    }
}

fn path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("kibitz").join("settings.json")
}

impl Settings {
    pub fn load() -> Settings {
        std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }
}

pub const THEMES: [(&str, u32, u32); 8] = [
    ("Green", 0xebecd0, 0x739552),
    ("Brown", 0xf0d9b5, 0xb58863),
    ("Blue", 0xdee3e6, 0x8ca2ad),
    ("Purple", 0xf0f1f0, 0x8476ba),
    ("Walnut", 0xe9d3ad, 0xa0714f),
    ("Slate", 0xdcdcdc, 0x7d8796),
    ("Ice", 0xe8eef2, 0x7a9bb5),
    ("Rose", 0xf3e3dc, 0xc08a8a),
];

pub const SETS: [&str; 6] = ["cburnett", "merida", "maestro", "staunty", "california", "alpha"];
