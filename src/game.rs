//! Game model: PGN/FEN parsing on top of shakmaty.

use shakmaty::{fen::Fen, san::{San, SanPlus}, CastlingMode, Chess, Color, EnPassantMode, Move, Position, Role, Square};
use std::collections::HashMap;

#[derive(Clone)]
pub struct Ply {
    pub san: String,
    pub uci: String,
    pub mv: Move,
    pub color: Color,
    pub move_no: u32,
    pub clock: Option<String>,
}

impl Ply {
    pub fn from(&self) -> Square {
        self.mv.from().unwrap_or(self.mv.to())
    }
    pub fn to(&self) -> Square {
        // For castling shakmaty's `to` is the rook square; the king's real destination is what we show.
        king_aware_to(&self.mv)
    }
}

pub fn king_aware_to(m: &Move) -> Square {
    match m {
        Move::Castle { king, rook } => {
            let file_to = if rook.file() > king.file() { shakmaty::File::G } else { shakmaty::File::C };
            Square::from_coords(file_to, king.rank())
        }
        _ => m.to(),
    }
}

#[derive(Clone)]
pub struct Game {
    pub id: String,
    pub headers: HashMap<String, String>,
    pub positions: Vec<Chess>, // positions[0] = start; positions[i + 1] = after plies[i]
    pub plies: Vec<Ply>,
    pub book_len: usize, // number of leading plies that are opening theory
}

pub fn fen_of(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal).to_string()
}

pub fn parse_fen(s: &str) -> Result<Chess, String> {
    let fen: Fen = s.trim().parse().map_err(|e| format!("Bad FEN: {e}"))?;
    fen.into_position(CastlingMode::Standard).map_err(|e| format!("Illegal position: {e}"))
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub fn uci_of(m: &Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

pub fn san_of(pos: &Chess, m: &Move) -> String {
    SanPlus::from_move(pos.clone(), m.clone()).to_string()
}

pub fn move_from_uci(pos: &Chess, uci: &str) -> Option<Move> {
    let u: shakmaty::uci::UciMove = uci.parse().ok()?;
    u.to_move(pos).ok()
}

/// Convert a UCI line to SAN with move numbers, e.g. "11. Bxb5+ Kd8 12. O-O-O+".
pub fn uci_line_to_san(pos: &Chess, line: &[String], max: usize) -> Vec<String> {
    let mut p = pos.clone();
    let mut out = Vec::new();
    for u in line.iter().take(max) {
        let Some(m) = move_from_uci(&p, u) else { break };
        out.push(san_of(&p, &m));
        p.play_unchecked(m);
    }
    out
}

pub fn build(headers: HashMap<String, String>, start: Chess, moves: Vec<(Move, Option<String>)>) -> Game {
    let mut positions = vec![start.clone()];
    let mut plies = Vec::new();
    let mut pos = start;
    let mut ids = fen_of(&pos);
    for (m, clock) in moves {
        let color = pos.turn();
        let move_no = pos.fullmoves().get();
        let san = san_of(&pos, &m);
        let uci = uci_of(&m);
        ids.push(' ');
        ids.push_str(&uci);
        pos.play_unchecked(m.clone());
        positions.push(pos.clone());
        plies.push(Ply { san, uci, mv: m, color, move_no, clock });
    }
    let book_len = plies
        .iter()
        .enumerate()
        .take_while(|(i, _)| crate::openings::in_book(&positions[i + 1]))
        .count();
    Game { id: fnv(&ids), headers, positions, plies, book_len }
}

pub fn from_fen(s: &str) -> Result<Game, String> {
    let pos = parse_fen(s)?;
    Ok(build(HashMap::new(), pos, vec![]))
}

fn parse_clock(c: &str) -> Option<String> {
    let i = c.find("[%clk")?;
    let rest = &c[i + 5..];
    let end = rest.find(']')?;
    Some(rest[..end].trim().to_string())
}

pub fn parse_pgn(text: &str) -> Result<Game, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut headers = HashMap::new();
    let mut movetext = String::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') && !t.contains('{') {
            if !movetext.trim().is_empty() {
                break; // second game: ignore
            }
            if let Some(sp) = t.find(' ') {
                let key = t[1..sp].to_string();
                let val = t[sp..].trim().trim_end_matches(']').trim().trim_matches('"').to_string();
                headers.insert(key, val);
            }
        } else if !t.starts_with('%') {
            movetext.push_str(t);
            movetext.push(' ');
        }
    }
    let start = match (headers.get("FEN"), headers.get("SetUp")) {
        (Some(f), _) => parse_fen(f)?,
        _ => Chess::default(),
    };
    let mut pos = start.clone();
    let mut moves: Vec<(Move, Option<String>)> = Vec::new();
    let chars: Vec<char> = movetext.chars().collect();
    let (mut i, mut depth) = (0usize, 0usize);
    let mut tok = String::new();
    let mut flush = |tok: &mut String, pos: &mut Chess, moves: &mut Vec<(Move, Option<String>)>| -> Result<bool, String> {
        if tok.is_empty() {
            return Ok(false);
        }
        let mut t = std::mem::take(tok);
        if matches!(t.as_str(), "1-0" | "0-1" | "1/2-1/2" | "*") {
            return Ok(true);
        }
        if t.starts_with('$') {
            return Ok(false);
        }
        // strip move number prefix like "12." / "12..." (possibly glued to the move)
        if t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            let rest = t.trim_start_matches(|c: char| c.is_ascii_digit());
            if rest.starts_with('.') {
                t = rest.trim_start_matches('.').to_string();
            }
        }
        let t = t.trim_end_matches(['!', '?']).replace('0', "O");
        if t.is_empty() || t == "--" {
            return Ok(false);
        }
        let san = San::from_ascii(t.trim_end_matches(['+', '#']).as_bytes()).map_err(|_| format!("Unreadable move: {t}"))?;
        let m = san.to_move(pos).map_err(|_| format!("Illegal move: {t}"))?;
        pos.play_unchecked(m.clone());
        moves.push((m, None));
        Ok(false)
    };
    let mut done = false;
    while i < chars.len() && !done {
        let c = chars[i];
        match c {
            '{' => {
                let mut j = i + 1;
                while j < chars.len() && chars[j] != '}' {
                    j += 1;
                }
                if depth == 0 {
                    done = flush(&mut tok, &mut pos, &mut moves)?;
                    let comment: String = chars[i + 1..j.min(chars.len())].iter().collect();
                    if let (Some(clk), Some(last)) = (parse_clock(&comment), moves.last_mut()) {
                        last.1 = Some(clk);
                    }
                }
                i = j;
            }
            ';' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '(' => {
                if depth == 0 {
                    done = flush(&mut tok, &mut pos, &mut moves)?;
                }
                depth += 1;
            }
            ')' => depth = depth.saturating_sub(1),
            c if c.is_whitespace() => {
                if depth == 0 {
                    done = flush(&mut tok, &mut pos, &mut moves)?;
                }
            }
            c => {
                if depth == 0 {
                    tok.push(c)
                }
            }
        }
        i += 1;
    }
    if !done {
        flush(&mut tok, &mut pos, &mut moves)?;
    }
    if moves.is_empty() && !headers.contains_key("FEN") {
        return Err("No moves found in that PGN".into());
    }
    Ok(build(headers, start, moves))
}

/// PGN or FEN, whichever it looks like.
pub fn parse_input(text: &str) -> Result<Game, String> {
    let t = text.trim();
    let looks_fen = t.lines().count() == 1 && t.split('/').count() == 8 && t.contains(' ');
    if looks_fen {
        from_fen(t)
    } else {
        parse_pgn(t)
    }
}

pub fn role_letter(r: Role) -> char {
    match r {
        Role::Pawn => 'P',
        Role::Knight => 'N',
        Role::Bishop => 'B',
        Role::Rook => 'R',
        Role::Queen => 'Q',
        Role::King => 'K',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(t: &str) -> Game {
        parse_input(t).unwrap_or_else(|e| panic!("should parse: {e}\n{t}"))
    }

    #[test]
    fn basic_and_noise() {
        assert_eq!(ok("1. e4 e5 2. Nf3 Nc6 *").plies.len(), 4);
        assert_eq!(ok("\u{feff}[Event \"x\"]\r\n\r\n1. e4 {[%clk 0:03:00]} e5 $1 2. Nf3 (2. f4 exf4) Nc6 1-0\r\n").plies.len(), 4);
        assert_eq!(ok("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. O-O Nf6").plies.len(), 8);
        assert_eq!(ok("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. 0-0 Nf6").plies.len(), 8);
        assert_eq!(ok("[Event \"a\"]\n\n1. e4 e5 1-0\n\n[Event \"b\"]\n\n1. d4 d5 0-1").plies.len(), 2);
    }

    #[test]
    fn promotion_ep_and_checkmate() {
        let g = ok("[FEN \"8/P6k/8/8/8/8/8/K7 w - - 0 1\"]\n[SetUp \"1\"]\n\n1. a8=Q+ Kg6 *");
        assert_eq!(g.plies.len(), 2);
        let g = ok("1. e4 a6 2. e5 d5 3. exd6 *");
        assert_eq!(g.plies.len(), 5);
        let g = ok("1. f3 e5 2. g4 Qh4# 0-1");
        assert_eq!(g.plies.len(), 4);
    }

    #[test]
    fn garbage_does_not_panic() {
        for t in ["", "   ", "hello", "1. e4 e4", "1. Zz9", "[Event", "1. e4 {unterminated", "(((", "1. e4 e5 2. Qh5 Nc6 3. Qxf7# 1-0 1. d4", "\u{0}\u{1}\u{2}", "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1", "8/8/8/8/8/8/8/8 w - - 0 1", "not a fen / at all"] {
            let _ = parse_input(t);
        }
    }

    #[test]
    fn fen_free_board() {
        let g = ok("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        assert_eq!(g.plies.len(), 0);
    }
}
