//! Move classification in the style of chess.com's Game Review.
//! Evaluations become win chances (Lichess's model); each move is judged by the win chance it gave away.

use crate::engine::{Score, PV};
use crate::game::{move_from_uci, san_of, Game, Ply};
use crate::openings;
use serde::{Deserialize, Serialize};
use shakmaty::{Chess, Color, Position, Role, Square};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Terminal {
    Checkmate,
    Draw,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PosEval {
    pub lines: Vec<PV>,
    pub depth: u32,
    pub terminal: Option<Terminal>,
}

pub fn terminal_of(pos: &Chess) -> Option<PosEval> {
    let t = if pos.is_checkmate() {
        Terminal::Checkmate
    } else if pos.is_stalemate() || pos.is_insufficient_material() || pos.halfmoves() >= 100 {
        Terminal::Draw
    } else {
        return None;
    };
    Some(PosEval { lines: vec![], depth: 0, terminal: Some(t) })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Cls {
    Brilliant,
    Great,
    Best,
    Excellent,
    Good,
    Book,
    Forced,
    Inaccuracy,
    Mistake,
    Miss,
    Blunder,
}

impl Cls {
    pub const ALL: [Cls; 11] = [
        Cls::Brilliant,
        Cls::Great,
        Cls::Best,
        Cls::Excellent,
        Cls::Good,
        Cls::Book,
        Cls::Forced,
        Cls::Inaccuracy,
        Cls::Mistake,
        Cls::Miss,
        Cls::Blunder,
    ];
    /// Rows shown in the summary table.
    pub const SUMMARY: [Cls; 10] = [
        Cls::Brilliant,
        Cls::Great,
        Cls::Best,
        Cls::Excellent,
        Cls::Good,
        Cls::Book,
        Cls::Inaccuracy,
        Cls::Mistake,
        Cls::Miss,
        Cls::Blunder,
    ];
    pub fn index(self) -> i32 {
        Cls::ALL.iter().position(|c| *c == self).unwrap() as i32
    }
    pub fn label(self) -> &'static str {
        match self {
            Cls::Brilliant => "Brilliant",
            Cls::Great => "Great",
            Cls::Best => "Best",
            Cls::Excellent => "Excellent",
            Cls::Good => "Good",
            Cls::Book => "Book",
            Cls::Forced => "Forced",
            Cls::Inaccuracy => "Inaccuracy",
            Cls::Mistake => "Mistake",
            Cls::Miss => "Miss",
            Cls::Blunder => "Blunder",
        }
    }
    pub fn rgb(self) -> u32 {
        match self {
            Cls::Brilliant => 0x1bada6,
            Cls::Great => 0x5b8bb0,
            Cls::Best | Cls::Excellent => 0x81b64c,
            Cls::Good => 0x77915f,
            Cls::Book => 0xa88865,
            Cls::Forced => 0x8d8b88,
            Cls::Inaccuracy => 0xf0c15c,
            Cls::Mistake => 0xe6912c,
            Cls::Miss => 0xee6b55,
            Cls::Blunder => 0xca3431,
        }
    }
    pub fn is_bad(self) -> bool {
        matches!(self, Cls::Inaccuracy | Cls::Mistake | Cls::Miss | Cls::Blunder)
    }
    pub fn is_key(self) -> bool {
        matches!(self, Cls::Brilliant | Cls::Great | Cls::Miss | Cls::Mistake | Cls::Blunder)
    }
    fn phrase(self) -> &'static str {
        match self {
            Cls::Brilliant => "is brilliant",
            Cls::Great => "is a great move",
            Cls::Best => "is best",
            Cls::Excellent => "is excellent",
            Cls::Good => "is good",
            Cls::Book => "is a book move",
            Cls::Forced => "is forced",
            Cls::Inaccuracy => "is an inaccuracy",
            Cls::Mistake => "is a mistake",
            Cls::Miss => "is a miss",
            Cls::Blunder => "is a blunder",
        }
    }
}

#[derive(Clone, Debug)]
pub struct MoveReview {
    pub cls: Cls,
    pub loss: f64,
    pub acc: f64,
    pub best_uci: Option<String>,
    pub best_san: Option<String>,
    pub headline: String,
    pub detail: String,
}

fn value(r: Role) -> i32 {
    match r {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 100,
    }
}

fn piece_name(r: Role) -> &'static str {
    match r {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

pub fn win_pct(s: Score) -> f64 {
    match s {
        Score::Mate(m) => {
            if m > 0 {
                100.0
            } else if m < 0 {
                0.0
            } else {
                50.0
            }
        }
        Score::Cp(cp) => 50.0 + 50.0 * (2.0 / (1.0 + (-0.00368208 * cp as f64).exp()) - 1.0),
    }
}

/// White's win% for a position.
pub fn white_win(e: &PosEval, pos: &Chess) -> f64 {
    match e.terminal {
        Some(Terminal::Checkmate) => {
            if pos.turn() == Color::White {
                0.0
            } else {
                100.0
            }
        }
        Some(Terminal::Draw) => 50.0,
        None => e.lines.first().map(|l| win_pct(l.score)).unwrap_or(50.0),
    }
}

fn mover_win(white: f64, c: Color) -> f64 {
    if c == Color::White {
        white
    } else {
        100.0 - white
    }
}

pub fn move_accuracy(loss: f64) -> f64 {
    (103.1668 * (-0.04354 * loss).exp() - 3.1669).clamp(0.0, 100.0)
}

pub fn score_text(s: Score) -> String {
    match s {
        Score::Mate(m) => format!("{}M{}", if m > 0 { "" } else { "-" }, m.abs()),
        Score::Cp(c) => {
            let v = c as f64 / 100.0;
            format!("{}{:.2}", if v > 0.0 { "+" } else { "" }, v)
        }
    }
}

pub fn result_text(t: Terminal, pos: &Chess) -> &'static str {
    match t {
        Terminal::Draw => "½-½",
        Terminal::Checkmate => {
            if pos.turn() == Color::White {
                "0-1"
            } else {
                "1-0"
            }
        }
    }
}

/// Pieces of `color` (not pawns or the king) that can be won: undefended, or attacked by something cheaper.
fn hanging(pos: &Chess, color: Color) -> Vec<(Square, Role)> {
    let board = pos.board();
    let occ = board.occupied();
    let mut out = vec![];
    for sq in board.by_color(color) {
        let Some(role) = board.role_at(sq) else { continue };
        if matches!(role, Role::Pawn | Role::King) {
            continue;
        }
        let att = board.attacks_to(sq, !color, occ);
        let Some(cheapest) = att.into_iter().filter_map(|s| board.role_at(s)).map(value).min() else { continue };
        let defended = !board.attacks_to(sq, color, occ).is_empty();
        if !defended || cheapest < value(role) {
            out.push((sq, role));
        }
    }
    out.sort_by_key(|(_, r)| -value(*r));
    out
}

/// Did the move leave material en prise on purpose? Returns the piece and the net material given up.
fn sacrifice(ply: &Ply, before: &Chess, after: &Chess) -> Option<(Role, i32)> {
    let was: HashSet<Square> = hanging(before, ply.color).into_iter().map(|h| h.0).collect();
    let gained = ply.mv.capture().map(value).unwrap_or(0);
    for (sq, role) in hanging(after, ply.color) {
        if sq != ply.to() && was.contains(&sq) {
            continue;
        }
        let net = value(role) - gained;
        if net >= 3 {
            return Some((role, net));
        }
    }
    None
}

fn side(c: Color) -> &'static str {
    if c == Color::White {
        "White"
    } else {
        "Black"
    }
}

pub fn classify(game: &Game, i: usize, eb: &PosEval, ea: &PosEval, prev: Option<&MoveReview>) -> MoveReview {
    let ply = &game.plies[i];
    let (bp, ap) = (&game.positions[i], &game.positions[i + 1]);
    let color = ply.color;
    let before = mover_win(white_win(eb, bp), color);
    let after = mover_win(white_win(ea, ap), color);
    let best_uci = eb.lines.first().and_then(|l| l.pv.first().cloned());
    let is_best = best_uci.as_deref() == Some(ply.uci.as_str());
    let loss = if is_best { 0.0 } else { (before - after).max(0.0) };
    let best_san = best_uci.as_deref().and_then(|u| move_from_uci(bp, u)).map(|m| san_of(bp, &m));
    let legal = bp.legal_moves().len();

    let mut cls = if i < game.book_len {
        Cls::Book
    } else if legal == 1 {
        Cls::Forced
    } else if is_best {
        Cls::Best
    } else if loss < 2.0 {
        Cls::Excellent
    } else if loss < 5.0 {
        Cls::Good
    } else if loss < 10.0 {
        Cls::Inaccuracy
    } else if loss < 20.0 {
        Cls::Mistake
    } else {
        Cls::Blunder
    };

    let mate_for_mover = |s: Option<Score>| match s {
        Some(Score::Mate(m)) => (color == Color::White && m > 0) || (color == Color::Black && m < 0),
        _ => false,
    };
    let mate_for_opp = |s: Option<Score>| match s {
        Some(Score::Mate(m)) => (color == Color::White && m < 0) || (color == Color::Black && m > 0),
        _ => false,
    };
    let best_score = eb.lines.first().map(|l| l.score);
    let after_score = ea.lines.first().map(|l| l.score);
    let had_mate = mate_for_mover(best_score);
    let allows_mate = ea.terminal.is_none() && mate_for_opp(after_score);
    let still_mate = ea.terminal == Some(Terminal::Checkmate) || mate_for_mover(after_score);

    let mut sac = None;
    if matches!(cls, Cls::Best | Cls::Excellent) {
        sac = sacrifice(ply, bp, ap);
        // Brilliant: a sound sacrifice. Already totally winning doesn't count, unless the sacrifice itself forces mate.
        if sac.is_some() && after >= 50.0 && (before < 98.0 || had_mate) && loss < 2.0 {
            cls = Cls::Brilliant;
        } else {
            sac = None;
            // Great: the only move that keeps the result, and not a plain recapture.
            if is_best && ea.terminal != Some(Terminal::Checkmate) {
                if let Some(second) = eb.lines.get(1) {
                    let prev_ply = i.checked_sub(1).and_then(|j| game.plies.get(j));
                    let recapture = prev_ply.is_some_and(|p| p.mv.is_capture() && p.to() == ply.to());
                    if !recapture {
                        let s2 = mover_win(win_pct(second.score), color);
                        if before - s2 >= 15.0 && s2 < 62.0 {
                            cls = Cls::Great;
                        }
                    }
                }
            }
        }
    }

    // Miss: failed to punish the opponent's error, or let a forced mate slip without collapsing.
    if matches!(cls, Cls::Inaccuracy | Cls::Mistake | Cls::Blunder) {
        let opp_erred = prev.is_some_and(|p| matches!(p.cls, Cls::Mistake | Cls::Blunder));
        if (opp_erred || (had_mate && !still_mate)) && after >= 40.0 {
            cls = Cls::Miss;
        }
    }

    let acc = if matches!(cls, Cls::Book | Cls::Forced) { 100.0 } else { move_accuracy(loss) };

    let detail = match cls {
        Cls::Book => openings::opening_name(ap).map(|(_, n)| n).unwrap_or_else(|| "Known opening theory.".into()),
        Cls::Brilliant => match (sac, ply.mv.capture()) {
            (Some((r, _)), Some(c)) => format!("{} gives up a {} for a {}, and it works.", side(color), piece_name(r), piece_name(c)),
            (Some((r, _)), None) => format!("{} gives up the {}, and it works.", side(color), piece_name(r)),
            _ => String::new(),
        },
        Cls::Great => "The only move that holds the advantage.".into(),
        Cls::Forced => "The only legal move.".into(),
        _ if ea.terminal == Some(Terminal::Checkmate) => "Checkmate.".into(),
        _ if is_best => match (still_mate, ea.lines.first().map(|l| l.score)) {
            (true, Some(Score::Mate(m))) => format!("Mate in {} is coming.", m.abs()),
            _ => String::new(),
        },
        _ => {
            let mut parts: Vec<String> = vec![];
            if allows_mate {
                if let Some(Score::Mate(m)) = after_score {
                    parts.push(format!("This allows mate in {}.", m.abs()));
                }
            } else if had_mate && !still_mate {
                if let Some(Score::Mate(m)) = best_score {
                    parts.push(format!("There was mate in {}.", m.abs()));
                }
            } else if matches!(cls, Cls::Inaccuracy | Cls::Mistake | Cls::Blunder) {
                if let Some((sq, r)) = hanging(ap, color).first() {
                    if value(*r) >= 3 {
                        parts.push(format!("The {} on {} can be taken.", piece_name(*r), sq));
                    }
                }
            }
            if cls == Cls::Miss && parts.is_empty() {
                parts.push("A chance to punish the last move was missed.".into());
            }
            if let Some(b) = &best_san {
                parts.push(format!("{b} was best."));
            }
            parts.join(" ")
        }
    };

    MoveReview { cls, loss, acc, best_uci, best_san, headline: format!("{} {}", ply.san, cls.phrase()), detail }
}

/// Game accuracy for one side: blend of mean and harmonic mean (punishes big mistakes).
pub fn game_accuracy(reviews: &[Option<MoveReview>], plies: &[Ply], color: Color) -> Option<f64> {
    let accs: Vec<f64> = reviews
        .iter()
        .enumerate()
        .filter_map(|(i, r)| r.as_ref().filter(|_| plies[i].color == color).map(|r| r.acc))
        .collect();
    if accs.is_empty() {
        return None;
    }
    let n = accs.len() as f64;
    let mean = accs.iter().sum::<f64>() / n;
    let harm = n / accs.iter().map(|a| 1.0 / a.max(5.0)).sum::<f64>();
    Some((mean + harm) / 2.0)
}
