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
    pub app_theme: String,
    pub win_w: u32,
    pub win_h: u32,
    pub accent: String,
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
            app_theme: "Midnight".into(),
            win_w: 1320,
            win_h: 860,
            accent: "Green".into(),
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

/// (name, bg, stage, stage2, panel, panel2, btn, text, text2, muted, light)
pub const APP_THEMES: [(&str, u32, u32, u32, u32, u32, u32, u32, u32, u32, bool); 8] = [
    ("Midnight", 0x1f1e1c, 0x2b2926, 0x22211f, 0x262522, 0x2f2d2a, 0x3c3a37, 0xf1efec, 0xc9c6c1, 0x8f8c87, false),
    ("Graphite", 0x16181c, 0x20242a, 0x181b20, 0x1c1f24, 0x252931, 0x323843, 0xeef0f4, 0xc3c8d1, 0x858c99, false),
    ("Ocean", 0x0d1b2a, 0x14293f, 0x0f2033, 0x11233a, 0x18304b, 0x234060, 0xeaf3fb, 0xb9cde0, 0x7c93aa, false),
    ("Aubergine", 0x1a1424, 0x261c36, 0x1d1529, 0x211a2e, 0x2b2240, 0x3a2f55, 0xf3eefb, 0xcfc4e0, 0x8d82a3, false),
    ("Mocha", 0x1d1713, 0x2a211b, 0x211a15, 0x251d18, 0x2f2520, 0x3f332b, 0xf5eee6, 0xd1c6ba, 0x948777, false),
    ("Forest", 0x121a15, 0x1b2a21, 0x15211a, 0x17231c, 0x1f2f25, 0x2b4033, 0xeaf4ee, 0xbdd1c4, 0x7f9788, false),
    ("AMOLED", 0x000000, 0x0a0a0a, 0x000000, 0x0b0b0b, 0x141414, 0x232323, 0xf2f2f2, 0xc4c4c4, 0x888888, false),
    ("Crimson", 0x1d1416, 0x2c1d20, 0x231619, 0x271a1d, 0x322124, 0x46292e, 0xf7eeef, 0xd6c3c6, 0x977f83, false),
];

pub const ACCENTS: [(&str, u32); 8] = [
    ("Green", 0x81b64c),
    ("Blue", 0x4d9de0),
    ("Violet", 0x9b7bea),
    ("Orange", 0xe8913a),
    ("Pink", 0xe86fa5),
    ("Teal", 0x2bb5a8),
    ("Red", 0xe5534b),
    ("Gold", 0xe3b341),
];
