//! Opening names from lichess-org/chess-openings (CC0), keyed by position (EPD).

use shakmaty::{fen::Fen, san::San, Chess, EnPassantMode, Position};
use std::collections::HashMap;
use std::sync::OnceLock;

static TSV: &str = include_str!("../data/openings.tsv");
static BOOK: OnceLock<HashMap<String, Option<(String, String)>>> = OnceLock::new();

pub fn epd(pos: &Chess) -> String {
    let fen = Fen::from_position(pos, EnPassantMode::Legal).to_string();
    fen.split(' ').take(4).collect::<Vec<_>>().join(" ")
}

fn book() -> &'static HashMap<String, Option<(String, String)>> {
    BOOK.get_or_init(|| {
        let mut map: HashMap<String, Option<(String, String)>> = HashMap::new();
        for line in TSV.lines() {
            let mut it = line.split('\t');
            let (Some(eco), Some(name), Some(pgn)) = (it.next(), it.next(), it.next()) else { continue };
            let mut pos = Chess::default();
            let mut ok = true;
            for tok in pgn.split_whitespace() {
                if tok.ends_with('.') || tok.contains('.') && tok.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    continue;
                }
                match San::from_ascii(tok.as_bytes()).ok().and_then(|s| s.to_move(&pos).ok()) {
                    Some(m) => {
                        pos.play_unchecked(m);
                        map.entry(epd(&pos)).or_insert(None);
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                map.insert(epd(&pos), Some((eco.to_string(), name.to_string())));
            }
        }
        map
    })
}

pub fn in_book(pos: &Chess) -> bool {
    book().contains_key(&epd(pos))
}

pub fn opening_name(pos: &Chess) -> Option<(String, String)> {
    book().get(&epd(pos)).cloned().flatten()
}
