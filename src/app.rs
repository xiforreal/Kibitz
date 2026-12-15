//! Application logic: board state, review progression, engine events and all the UI wiring.

use crate::engine::{self, EngineConfig, EngineHandle, Event, Job, Score, PV};
use crate::game::{self, king_aware_to, Game};
use crate::importers::{self, Imported};
use crate::review::{self, Cls, MoveReview, PosEval};
use crate::settings::{Settings, ACCENTS, ANIM_OPTS, APP_THEMES, DEPTH_OPTS, HASH_OPTS, SETS, THEMES};
use crate::sound::{Kind, Sound};
use crate::{openings, update};
use crate::{App, Theme, ArrowItem, ChipItem, DotItem, GameItem, HlItem, KeyDot, LineItem, MoveRow, PieceItem, SetItem, SumRow, ThemeItem};
use shakmaty::{Chess, Color, Move, Position, Role, Square};
use slint::winit_030::{winit, WinitWindowAccessor};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::Duration;

enum Msg {
    Engine(Event),
    Games(Result<Vec<Imported>, String>),
    FileText(String),
    EnginePath(String),
    UpdateChecked(Result<u32, String>),
    UpdateAuto(Result<u32, String>),
    UpdateDone(Result<std::path::PathBuf, String>),
}

struct Slot {
    role: Role,
    color: Color,
    sq: Option<Square>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ann {
    Sq(Square, u8),
    Arrow(Square, Square, u8),
}

struct VarMove {
    pos: Chess,
    mv: Move,
    san: String,
}

struct State {
    s: Settings,
    eng: EngineHandle,
    tx: mpsc::Sender<Msg>,
    sound: Sound,
    game: Arc<Game>,
    free: bool,
    free_start: Chess,
    free_moves: Vec<Move>,
    cur: usize,
    var: Vec<VarMove>,
    evals: Vec<Option<PosEval>>,
    reviews: Vec<Option<MoveReview>>,
    reviewing: bool,
    review_gen: u64,
    live_gen: u64,
    live: Option<(String, Vec<PV>)>,
    live_depth: u32,
    engine_on: bool,
    flipped: bool,
    selected: Option<Square>,
    drag: Option<(usize, Square)>,
    slots: Vec<Slot>,
    pieces: Rc<VecModel<PieceItem>>,
    rows: Rc<VecModel<MoveRow>>,
    rows_dirty: bool,
    retry: Option<(usize, u8)>, // (ply index being retried, 0 waiting / 1 right / 2 wrong)
    imported: Vec<Imported>,
    engines: Vec<String>,
    engine_name: String,
    engine_err: String,
    last_cfg: Option<EngineConfig>,
    imgs: HashMap<(usize, usize, usize), slint::Image>,
    update_available: bool,
    toast_n: u64,
    ann: Vec<Ann>,
    ann_drag: Option<(Square, u8)>,
    ann_hover: Option<Square>,
    ann_fen: String,
    base_arrows: Vec<ArrowItem>,
    base_hl: Vec<HlItem>,
}

// ------------------------------------------------------------------ assets

macro_rules! set {
    ($n:literal) => {
        [
            include_bytes!(concat!("../assets/pieces/", $n, "/wK.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/wQ.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/wR.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/wB.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/wN.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/wP.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/bK.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/bQ.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/bR.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/bB.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/bN.svg")).as_slice(),
            include_bytes!(concat!("../assets/pieces/", $n, "/bP.svg")).as_slice(),
        ]
    };
}

fn svg(set: usize, idx: usize) -> &'static [u8] {
    static ALL: [[&[u8]; 12]; 6] = [set!("cburnett"), set!("merida"), set!("maestro"), set!("staunty"), set!("california"), set!("alpha")];
    ALL[set][idx]
}

fn role_idx(r: Role) -> usize {
    match r {
        Role::King => 0,
        Role::Queen => 1,
        Role::Rook => 2,
        Role::Bishop => 3,
        Role::Knight => 4,
        Role::Pawn => 5,
    }
}

fn rgb(c: u32, a: u8) -> slint::Color {
    slint::Color::from_argb_u8(a, (c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl State {
    fn set_idx(&self) -> usize {
        SETS.iter().position(|n| *n == self.s.piece_set).unwrap_or(0)
    }
    fn img(&mut self, set: usize, color: Color, role: Role) -> slint::Image {
        let idx = role_idx(role) + if color == Color::Black { 6 } else { 0 };
        self.imgs
            .entry((set, idx, 0))
            .or_insert_with(|| slint::Image::load_from_svg_data(svg(set, idx)).unwrap_or_default())
            .clone()
    }
    fn theme(&self) -> (u32, u32) {
        THEMES.iter().find(|t| t.0 == self.s.board_theme).map(|t| (t.1, t.2)).unwrap_or((THEMES[0].1, THEMES[0].2))
    }
    fn anim_ms(&self) -> i32 {
        ANIM_OPTS[self.s.animation_idx.min(3)]
    }
    fn base_pos(&self) -> &Chess {
        &self.game.positions[self.cur.min(self.game.positions.len() - 1)]
    }
    fn pos(&self) -> &Chess {
        self.var.last().map(|v| &v.pos).unwrap_or_else(|| self.base_pos())
    }
    fn n(&self) -> usize {
        self.game.plies.len()
    }
    fn review_at(&self, cur: usize) -> Option<&MoveReview> {
        if cur == 0 { None } else { self.reviews.get(cur - 1).and_then(|r| r.as_ref()) }
    }
    fn engine_path(&self) -> String {
        if !self.s.engine_path.is_empty() {
            self.s.engine_path.clone()
        } else {
            self.engines.first().cloned().unwrap_or_default()
        }
    }
    fn retry_waiting(&self) -> bool {
        matches!(self.retry, Some((_, 0)) | Some((_, 2)))
    }
}

fn disp(sq: Square, flipped: bool) -> (f32, f32) {
    let f = u32::from(sq.file()) as f32;
    let r = u32::from(sq.rank()) as f32;
    if flipped { (7.0 - f, r) } else { (f, 7.0 - r) }
}

fn square_at(x: f32, y: f32, board: f32, flipped: bool) -> Option<Square> {
    let sq = board / 8.0;
    if x < 0.0 || y < 0.0 || x >= board || y >= board {
        return None;
    }
    let c = (x / sq) as u32;
    let r = (y / sq) as u32;
    let (file, rank) = if flipped { (7 - c, r) } else { (c, 7 - r) };
    Some(Square::new(rank * 8 + file))
}

fn arrow_path(from: Square, to: Square, flipped: bool, w: f32) -> String {
    let (fc, fr) = disp(from, flipped);
    let (tc, tr) = disp(to, flipped);
    let sp = ((fc + 0.5) * 100.0, (fr + 0.5) * 100.0);
    let tp = ((tc + 0.5) * 100.0, (tr + 0.5) * 100.0);
    let (dc, dr) = ((tc - fc).abs(), (tr - fr).abs());
    let knight = (dc == 1.0 && dr == 2.0) || (dc == 2.0 && dr == 1.0);
    let pts: Vec<(f32, f32)> = if knight {
        let e = if dr > dc { (sp.0, tp.1) } else { (tp.0, sp.1) };
        vec![sp, e, tp]
    } else {
        vec![sp, tp]
    };
    let (sw, hw, head) = (11.0 * w, 30.0 * w, 36.0 * w.max(0.7));
    let unit = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(1.0);
        (dx / l, dy / l)
    };
    let p = |x: f32, y: f32| format!("{:.1} {:.1}", x, y);
    let n = pts.len();
    let (ux, uy) = unit(pts[n - 2], pts[n - 1]);
    let base = (pts[n - 1].0 - ux * head, pts[n - 1].1 - uy * head);
    let mut out = String::new();
    for i in 0..n - 1 {
        let (ux, uy) = unit(pts[i], pts[i + 1]);
        let (px, py) = (-uy, ux);
        let p0 = if i > 0 { (pts[i].0 - ux * sw, pts[i].1 - uy * sw) } else { pts[i] };
        let p1 = if i == n - 2 { base } else { (pts[i + 1].0 + ux * sw, pts[i + 1].1 + uy * sw) };
        out += &format!(
            "M {} L {} L {} L {} Z ",
            p(p0.0 + px * sw, p0.1 + py * sw),
            p(p1.0 + px * sw, p1.1 + py * sw),
            p(p1.0 - px * sw, p1.1 - py * sw),
            p(p0.0 - px * sw, p0.1 - py * sw)
        );
    }
    let (px, py) = (-uy, ux);
    out += &format!("M {} L {} L {} Z", p(base.0 + px * hw, base.1 + py * hw), p(pts[n - 1].0, pts[n - 1].1), p(base.0 - px * hw, base.1 - py * hw));
    out
}

fn ann_arrow_color(m: u8) -> slint::Color {
    match m {
        1 => rgb(0x5fb338, 225),
        2 => rgb(0xe5534b, 225),
        3 => rgb(0x3d8fd9, 225),
        _ => rgb(0xffaa00, 225),
    }
}

fn ann_sq_color(m: u8) -> slint::Color {
    match m {
        1 => rgb(0x73bf46, 190),
        2 => rgb(0xeb6150, 205),
        3 => rgb(0x3d8fd9, 190),
        _ => rgb(0xeb6150, 205),
    }
}

fn push_overlay(ui: &App, st: &State) {
    let mut hl = st.base_hl.clone();
    let mut ar = st.base_arrows.clone();
    for a in &st.ann {
        match *a {
            Ann::Sq(sq, m) => {
                let (c, r) = disp(sq, st.flipped);
                hl.push(HlItem { col: c as i32, row: r as i32, color: ann_sq_color(m) });
            }
            Ann::Arrow(f, t, m) => ar.push(ArrowItem { path: arrow_path(f, t, st.flipped, 0.85).into(), color: ann_arrow_color(m) }),
        }
    }
    if let (Some((from, m)), Some(h)) = (st.ann_drag, st.ann_hover) {
        if h != from {
            let mut c = ann_arrow_color(m);
            c = slint::Color::from_argb_u8(150, c.red(), c.green(), c.blue());
            ar.push(ArrowItem { path: arrow_path(from, h, st.flipped, 0.85).into(), color: c });
        }
    }
    ui.set_highlights(ModelRc::new(VecModel::from(hl)));
    ui.set_arrows(ModelRc::new(VecModel::from(ar)));
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 255) as f32, ((b >> s) & 255) as f32);
        ((x + (y - x) * t).round() as u32).min(255)
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

fn apply_theme(ui: &App, s: &Settings) {
    let t = APP_THEMES.iter().find(|t| t.0 == s.app_theme).unwrap_or(&APP_THEMES[0]);
    let acc = ACCENTS.iter().find(|a| a.0 == s.accent).map(|a| a.1).unwrap_or(ACCENTS[0].1);
    let g = ui.global::<Theme>();
    g.set_bg(rgb(t.1, 255));
    g.set_stage(rgb(t.2, 255));
    g.set_stage2(rgb(t.3, 255));
    g.set_panel(rgb(t.4, 255));
    g.set_panel2(rgb(t.5, 255));
    g.set_btn(rgb(t.6, 255));
    g.set_btn_hi(rgb(mix(t.6, t.7, 0.09), 255));
    g.set_btn_lo(rgb(mix(t.6, if t.10 { 0x000000 } else { 0x000000 }, 0.16), 255));
    g.set_text(rgb(t.7, 255));
    g.set_text2(rgb(t.8, 255));
    g.set_muted(rgb(t.9, 255));
    if t.10 {
        g.set_line(rgb(0x000000, 22));
        g.set_hover(rgb(0x000000, 18));
        g.set_faint(rgb(0x000000, 10));
        g.set_active(rgb(0x000000, 30));
    } else {
        g.set_line(rgb(0xffffff, 18));
        g.set_hover(rgb(0xffffff, 20));
        g.set_faint(rgb(0xffffff, 8));
        g.set_active(rgb(0xffffff, 41));
    }
    g.set_accent(rgb(acc, 255));
    g.set_accent_hi(rgb(mix(acc, 0xffffff, 0.14), 255));
    g.set_accent_lo(rgb(mix(acc, 0x000000, 0.14), 255));
    g.set_accent_edge(rgb(mix(acc, 0x000000, 0.38), 255));
    g.set_accent_dim(rgb(mix(acc, t.4, 0.55), 255));
}

fn arrow_for(pos: &Chess, uci: &str, flipped: bool, w: f32, color: slint::Color) -> Option<ArrowItem> {
    let m = game::move_from_uci(pos, uci)?;
    let from = m.from()?;
    Some(ArrowItem { path: arrow_path(from, king_aware_to(&m), flipped, w).into(), color })
}

fn fmt_line(pos: &Chess, sans: &[String]) -> String {
    let mut n = pos.fullmoves().get();
    let mut white = pos.turn() == Color::White;
    let mut out = String::new();
    for (i, s) in sans.iter().enumerate() {
        if white {
            out += &format!("{}.{} ", n, s);
        } else if i == 0 {
            out += &format!("{}…{} ", n, s);
        } else {
            out += &format!("{} ", s);
        }
        if !white {
            n += 1;
        }
        white = !white;
    }
    out.trim_end().to_string()
}

fn score_label(s: Score) -> String {
    review::score_text(s).trim_start_matches('+').to_string()
}

fn sound_kind(san: &str) -> Kind {
    if san.ends_with('#') {
        Kind::End
    } else if san.ends_with('+') {
        Kind::Check
    } else if san.starts_with("O-O") {
        Kind::Castle
    } else if san.contains('x') {
        Kind::Capture
    } else {
        Kind::Move
    }
}

fn cache_path(id: &str, depth: u32) -> Option<std::path::PathBuf> {
    Some(dirs::cache_dir()?.join("kibitz").join("reviews").join(format!("{id}-{depth}.json")))
}

// ------------------------------------------------------------------ refresh

fn sync_pieces(st: &mut State, instant_set: usize) {
    let pos = st.pos().clone();
    let flipped = st.flipped;
    let targets: Vec<(Role, Color, Square)> = pos.board().iter().map(|(sq, p)| (p.role, p.color, sq)).collect();
    let mut used = vec![false; st.slots.len()];
    let mut done = vec![false; targets.len()];
    let dist = |a: Square, b: Square| {
        let (dx, dy) = (u32::from(a.file()) as i32 - u32::from(b.file()) as i32, u32::from(a.rank()) as i32 - u32::from(b.rank()) as i32);
        dx * dx + dy * dy
    };
    let mut assign: Vec<Option<usize>> = vec![None; targets.len()];
    for (ti, (r, c, sq)) in targets.iter().enumerate() {
        if let Some(si) = (0..st.slots.len()).find(|&i| !used[i] && st.slots[i].sq == Some(*sq) && st.slots[i].role == *r && st.slots[i].color == *c) {
            used[si] = true;
            done[ti] = true;
            assign[ti] = Some(si);
        }
    }
    for ti in 0..targets.len() {
        if done[ti] {
            continue;
        }
        let (r, c, sq) = targets[ti];
        let best = (0..st.slots.len())
            .filter(|&i| !used[i] && st.slots[i].sq.is_some() && st.slots[i].role == r && st.slots[i].color == c)
            .min_by_key(|&i| dist(st.slots[i].sq.unwrap(), sq));
        if let Some(si) = best {
            used[si] = true;
            done[ti] = true;
            assign[ti] = Some(si);
        }
    }
    for ti in 0..targets.len() {
        if done[ti] {
            continue;
        }
        let (r, c, sq) = targets[ti];
        if r == Role::Pawn {
            continue;
        }
        let best = (0..st.slots.len())
            .filter(|&i| !used[i] && st.slots[i].sq.is_some() && st.slots[i].color == c && st.slots[i].role == Role::Pawn)
            .min_by_key(|&i| dist(st.slots[i].sq.unwrap(), sq));
        if let Some(si) = best {
            used[si] = true;
            done[ti] = true;
            assign[ti] = Some(si);
        }
    }
    for ti in 0..targets.len() {
        if done[ti] {
            continue;
        }
        let (r, c, _) = targets[ti];
        let si = (0..st.slots.len())
            .find(|&i| !used[i] && st.slots[i].sq.is_none() && st.slots[i].role == r && st.slots[i].color == c)
            .or_else(|| (0..st.slots.len()).find(|&i| !used[i] && st.slots[i].sq.is_none()))
            .unwrap_or_else(|| {
                st.slots.push(Slot { role: r, color: c, sq: None });
                used.push(false);
                st.pieces.push(PieceItem { img: Default::default(), col: 0.0, row: 0.0, alpha: 0.0 });
                st.slots.len() - 1
            });
        used[si] = true;
        done[ti] = true;
        assign[ti] = Some(si);
    }
    for i in 0..st.slots.len() {
        if !used[i] {
            st.slots[i].sq = None;
        }
    }
    for (ti, a) in assign.iter().enumerate() {
        let (r, c, sq) = targets[ti];
        let si = a.unwrap();
        st.slots[si].role = r;
        st.slots[si].color = c;
        st.slots[si].sq = Some(sq);
    }
    let _ = instant_set;
    let set = st.set_idx();
    for i in 0..st.slots.len() {
        let (role, color, sq) = (st.slots[i].role, st.slots[i].color, st.slots[i].sq);
        let img = st.img(set, color, role);
        let old = st.pieces.row_data(i).unwrap();
        let item = match sq {
            Some(sq) => {
                let (col, row) = disp(sq, flipped);
                PieceItem { img, col, row, alpha: 1.0 }
            }
            None => PieceItem { img, col: old.col, row: old.row, alpha: 0.0 },
        };
        st.pieces.set_row_data(i, item);
    }
}

fn legal_from(pos: &Chess, sq: Square) -> Vec<Move> {
    pos.legal_moves().into_iter().filter(|m| m.from() == Some(sq)).collect()
}

fn eval_for_display(st: &State) -> (f32, String, bool, Option<usize>) {
    let pos = st.pos();
    if let Some(t) = review::terminal_of(pos) {
        let win = review::white_win(&t, pos) as f32;
        return (win, review::result_text(t.terminal.unwrap(), pos).to_string(), win < 50.0, None);
    }
    if st.var.is_empty() {
        if let Some(Some(e)) = st.evals.get(st.cur) {
            if let Some(l) = e.lines.first() {
                return (review::win_pct(l.score) as f32, score_label(l.score), review::win_pct(l.score) < 50.0, Some(st.cur));
            }
        }
    }
    if let Some((fen, lines)) = &st.live {
        if *fen == game::fen_of(pos) {
            if let Some(l) = lines.first() {
                return (review::win_pct(l.score) as f32, score_label(l.score), review::win_pct(l.score) < 50.0, None);
            }
        }
    }
    (50.0, String::new(), false, None)
}

fn current_lines(st: &State) -> Vec<PV> {
    if st.retry_waiting() {
        return vec![];
    }
    let pos = st.pos();
    if let Some((fen, lines)) = &st.live {
        if *fen == game::fen_of(pos) && !lines.is_empty() {
            return lines.clone();
        }
    }
    if st.var.is_empty() {
        if let Some(Some(e)) = st.evals.get(st.cur) {
            return e.lines.clone();
        }
    }
    vec![]
}

fn refresh(ui: &App, st: &mut State, instant: bool) {
    if instant {
        ui.set_anim(0);
        let w = ui.as_weak();
        let ms = st.anim_ms();
        slint::Timer::single_shot(Duration::from_millis(90), move || {
            if let Some(u) = w.upgrade() {
                u.set_anim(ms as _);
            }
        });
    } else {
        ui.set_anim(st.anim_ms() as _);
    }
    sync_pieces(st, 0);
    let pos = st.pos().clone();
    let flipped = st.flipped;
    let fen_now = game::fen_of(&pos);
    if fen_now != st.ann_fen {
        st.ann.clear();
        st.ann_fen = fen_now;
    }

    // theme
    let (l, d) = st.theme();
    ui.set_light(rgb(l, 255));
    ui.set_dark(rgb(d, 255));
    ui.set_coords(st.s.coordinates);
    ui.set_flipped(flipped);

    // highlights
    let mut hl: Vec<HlItem> = vec![];
    let last: Option<(Square, Square)> = if let Some(v) = st.var.last() {
        v.mv.from().map(|f| (f, king_aware_to(&v.mv)))
    } else if st.cur > 0 {
        let p = &st.game.plies[st.cur - 1];
        Some((p.from(), p.to()))
    } else {
        None
    };
    let rv = if st.var.is_empty() && st.retry.is_none() { st.review_at(st.cur).cloned() } else { None };
    if let Some((f, t)) = last {
        let col = match (&rv, st.s.tint_last_move) {
            (Some(r), true) => rgb(r.cls.rgb(), 150),
            _ => rgb(0xf5f682, 120),
        };
        for sq in [f, t] {
            let (c, r) = disp(sq, flipped);
            hl.push(HlItem { col: c as i32, row: r as i32, color: col });
        }
    }
    if let Some(sel) = st.selected {
        let (c, r) = disp(sel, flipped);
        hl.push(HlItem { col: c as i32, row: r as i32, color: rgb(0xf5f682, 160) });
    }
    if pos.is_check() {
        if let Some(k) = pos.board().king_of(pos.turn()) {
            let (c, r) = disp(k, flipped);
            hl.push(HlItem { col: c as i32, row: r as i32, color: rgb(0xe03c2e, 120) });
        }
    }
    st.base_hl = hl;

    // dots
    let mut dots = vec![];
    let dotsq = st.drag.map(|d| d.1).or(st.selected);
    if let Some(sq) = dotsq {
        for m in legal_from(&pos, sq) {
            let to = king_aware_to(&m);
            let (c, r) = disp(to, flipped);
            if !dots.iter().any(|d: &DotItem| d.col == c as i32 && d.row == r as i32) {
                dots.push(DotItem { col: c as i32, row: r as i32, capture: m.is_capture() });
            }
        }
    }
    ui.set_dots(ModelRc::new(VecModel::from(dots)));

    // badge
    match (&rv, st.s.show_badges, last) {
        (Some(r), true, Some((_, t))) => {
            let (c, rr) = disp(t, flipped);
            ui.set_badge_cls(r.cls.index());
            ui.set_badge_col(c as i32);
            ui.set_badge_row(rr as i32);
        }
        _ => ui.set_badge_cls(-1),
    }

    // eval bar
    let (win, label, neg, _) = eval_for_display(st);
    ui.set_eval_win(win);
    ui.set_eval_label(label.clone().into());

    // arrows + lines
    let mut arrows: Vec<ArrowItem> = vec![];
    let lines = if st.engine_on || st.reviewing { current_lines(st) } else { vec![] };
    let mut review_arrow = false;
    if st.s.show_best_arrow && st.var.is_empty() && st.cur > 0 && st.retry.is_none() {
        if let Some(r) = st.review_at(st.cur) {
            if r.cls.is_bad() || matches!(r.cls, Cls::Inaccuracy) {
                if let Some(b) = &r.best_uci {
                    let bp = &st.game.positions[st.cur - 1];
                    if let Some(a) = arrow_for(bp, b, flipped, 1.0, rgb(0x81b64c, 215)) {
                        arrows.push(a);
                        review_arrow = true;
                    }
                }
            }
        }
    }
    if st.retry.map(|r| r.1 == 1).unwrap_or(false) {
        // answer shown after solving
    }
    if !review_arrow && st.engine_on && st.s.show_best_arrow && !st.retry_waiting() {
        for (i, l) in lines.iter().take(3).enumerate().rev() {
            let (w, a) = if i == 0 { (1.0, 205) } else { (0.62, 120) };
            if let Some(it) = l.pv.first().and_then(|u| arrow_for(&pos, u, flipped, w, rgb(0x81b64c, a))) {
                arrows.push(it);
            }
        }
    }
    st.base_arrows = arrows;
    push_overlay(ui, st);

    let items: Vec<LineItem> = lines
        .iter()
        .take(st.s.live_lines as usize)
        .map(|l| {
            let sans = game::uci_line_to_san(&pos, &l.pv, 10);
            LineItem { score: score_label(l.score).into(), neg: review::win_pct(l.score) < 50.0, pv: fmt_line(&pos, &sans).into() }
        })
        .collect();
    ui.set_lines(ModelRc::new(VecModel::from(items)));
    ui.set_engine_on(st.engine_on);
    ui.set_show_lines(st.engine_on);
    let depth = lines.first().map(|l| l.depth).unwrap_or(0);
    ui.set_lines_status(
        if !st.engine_err.is_empty() { st.engine_err.clone() } else if st.retry_waiting() { "Hidden while you retry".into() } else if review::terminal_of(&pos).is_some() { "Game over".into() } else { "Analysing…".into() }.into(),
    );
    ui.set_lines_meta(if depth > 0 { format!("Depth {} · {}", depth, st.engine_name) } else { String::new() }.into());

    // plates
    let hv = |k: &str| st.game.headers.get(k).cloned().unwrap_or_default();
    let (wn, bn) = (if hv("White").is_empty() { "White".to_string() } else { hv("White") }, if hv("Black").is_empty() { "Black".to_string() } else { hv("Black") });
    let (we, be) = (hv("WhiteElo"), hv("BlackElo"));
    let clock_of = |c: Color| -> String {
        let upto = if st.var.is_empty() { st.cur } else { st.cur };
        st.game.plies[..upto.min(st.n())].iter().rev().find(|p| p.color == c).and_then(|p| p.clock.clone()).unwrap_or_default()
    };
    let accw = review::game_accuracy(&st.reviews, &st.game.plies, Color::White);
    let accb = review::game_accuracy(&st.reviews, &st.game.plies, Color::Black);
    let done = st.reviews.iter().all(|r| r.is_some()) && !st.reviews.is_empty();
    let fa = |a: Option<f64>| if done { a.map(|v| format!("{:.1}", v)).unwrap_or_default() } else { String::new() };
    let ini = |s: &str| s.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let (white_top, tn, ti, tr, tc, ta, bn2, bi, br, bc, ba) = if flipped {
        (true, wn.clone(), ini(&wn), we.clone(), clock_of(Color::White), fa(accw), bn.clone(), ini(&bn), be.clone(), clock_of(Color::Black), fa(accb))
    } else {
        (false, bn.clone(), ini(&bn), be.clone(), clock_of(Color::Black), fa(accb), wn.clone(), ini(&wn), we.clone(), clock_of(Color::White), fa(accw))
    };
    ui.set_top_white(white_top);
    ui.set_top_name(tn.into());
    ui.set_top_initial(ti.into());
    ui.set_top_rating(tr.into());
    ui.set_top_clock(tc.into());
    ui.set_top_acc(ta.into());
    ui.set_bot_white(!white_top);
    ui.set_bot_name(bn2.into());
    ui.set_bot_initial(bi.into());
    ui.set_bot_rating(br.into());
    ui.set_bot_clock(bc.into());
    ui.set_bot_acc(ba.into());

    // coach
    ui.set_game_title(if st.free { "Analysis board".to_string() } else { format!("{} vs {}", wn, bn) }.into());
    ui.set_white_name(wn.into());
    ui.set_black_name(bn.into());
    let opening = (0..=st.cur.min(st.n())).rev().find_map(|i| openings::opening_name(&st.game.positions[i])).map(|(e, n)| format!("{e} · {n}")).unwrap_or_default();
    ui.set_opening(opening.into());
    let total = st.evals.len().max(1);
    let have = st.evals.iter().filter(|e| e.is_some()).count();
    ui.set_reviewing(st.reviewing);
    ui.set_progress(have as f32 / total as f32);
    ui.set_status(if st.reviewing { format!("Reviewing… {} of {}", have.saturating_sub(1), st.n()) } else { String::new() }.into());
    ui.set_error(st.engine_err.clone().into());
    ui.set_acc_w(fa(accw).into());
    ui.set_acc_b(fa(accb).into());
    let mut sum = vec![];
    for c in Cls::SUMMARY {
        let count = |col: Color| st.reviews.iter().enumerate().filter(|(i, r)| st.game.plies[*i].color == col && r.as_ref().map(|r| r.cls == c).unwrap_or(false)).count() as i32;
        sum.push(SumRow { label: c.label().into(), cls: c.index(), wn: count(Color::White), bn: count(Color::Black) });
    }
    ui.set_summary(ModelRc::new(VecModel::from(sum)));

    let (mode, title, detail, cls, can_retry, has_best): (i32, String, String, i32, bool, bool) = if let Some((idx, state)) = st.retry {
        let best = st.reviews.get(idx).and_then(|r| r.as_ref()).and_then(|r| r.best_san.clone()).unwrap_or_default();
        match state {
            0 => (3, "Find the best move".into(), "Play the move you think is best on the board.".into(), 0, false, true),
            1 => (4, "Best move!".into(), format!("{best} was the best move here."), 0, false, false),
            _ => (5, "Not quite".into(), "That isn't the best move. Try again, or show the answer.".into(), 0, false, true),
        }
    } else if !st.var.is_empty() {
        let line: String = st.var.iter().map(|v| v.san.clone()).collect::<Vec<_>>().join(" ");
        (6, "Exploring a variation".into(), format!("{line}\nPress ← to step back, or return to the game."), 0, false, false)
    } else if st.free {
        (0, String::new(), String::new(), 0, false, false)
    } else if st.cur == 0 {
        (1, String::new(), String::new(), 0, false, false)
    } else if let Some(r) = st.review_at(st.cur) {
        (2, r.headline.clone(), r.detail.clone(), r.cls.index(), (r.cls.is_bad() || r.cls == Cls::Inaccuracy) && r.best_uci.is_some(), false)
    } else if st.reviewing {
        (7, String::new(), String::new(), 0, false, false)
    } else {
        (1, String::new(), String::new(), 0, false, false)
    };
    ui.set_coach_mode(mode);
    ui.set_coach_title(title.into());
    ui.set_coach_detail(detail.into());
    ui.set_coach_cls(cls);
    ui.set_coach_eval(label.into());
    ui.set_coach_eval_neg(neg);
    ui.set_can_retry(can_retry);
    ui.set_can_resume(!st.free && !st.reviewing && st.evals.iter().any(|e| e.is_none()) && !st.engine_path().is_empty());
    ui.set_has_best(has_best);

    // move list + graph
    if st.rows_dirty {
        rebuild_rows(st);
        st.rows_dirty = false;
        rebuild_graph(ui, st);
    }
    let active = if st.var.is_empty() { st.cur as i32 } else { -1 };
    ui.set_active_ply(active);
    if st.cur > 0 {
        let row = ((st.cur - 1) / 2) as f32;
        ui.set_scroll_to(((row - 3.0).max(0.0) * 30.0).into());
    } else {
        ui.set_scroll_to(0.0.into());
    }
    let n = st.n().max(1) as f32;
    ui.set_graph_marker(st.cur as f32 / n);
    ui.set_has_game_flag(!st.free);
}

fn rebuild_rows(st: &mut State) {
    let set = st.set_idx();
    let fig = st.s.figurines;
    let mut rows: Vec<MoveRow> = vec![];
    let plies = st.game.plies.clone();
    for (i, p) in plies.iter().enumerate() {
        let cls = st.reviews.get(i).and_then(|r| r.as_ref()).map(|r| r.cls.index()).unwrap_or(-1);
        let role = p.mv.role();
        let has_fig = fig && role != Role::Pawn && !matches!(p.mv, Move::Castle { .. });
        let image = if has_fig { st.img(set, p.color, role) } else { Default::default() };
        let san: String = if has_fig { p.san.chars().skip(1).collect() } else { p.san.clone() };
        let ply = i as i32 + 1;
        if p.color == Color::White {
            rows.push(MoveRow {
                no: format!("{}.", p.move_no).into(),
                w_san: san.into(), w_cls: cls, w_fig: image, w_has_fig: has_fig, w_ply: ply,
                b_san: "".into(), b_cls: -1, b_fig: Default::default(), b_has_fig: false, b_ply: -1,
            });
        } else if let Some(last) = rows.last_mut().filter(|r| r.b_ply == -1 && r.no == format!("{}.", p.move_no)) {
            last.b_san = san.into();
            last.b_cls = cls;
            last.b_fig = image;
            last.b_has_fig = has_fig;
            last.b_ply = ply;
        } else {
            rows.push(MoveRow {
                no: format!("{}.", p.move_no).into(),
                w_san: "…".into(), w_cls: -1, w_fig: Default::default(), w_has_fig: false, w_ply: -1,
                b_san: san.into(), b_cls: cls, b_fig: image, b_has_fig: has_fig, b_ply: ply,
            });
        }
    }
    st.rows.set_vec(rows);
}

fn rebuild_graph(ui: &App, st: &State) {
    let n = st.n();
    if n < 2 {
        ui.set_graph_area("".into());
        ui.set_graph_dots(ModelRc::new(VecModel::from(vec![])));
        return;
    }
    let mut wins = vec![];
    let mut last = 50.0;
    for i in 0..=n {
        if let Some(Some(e)) = st.evals.get(i) {
            last = review::white_win(e, &st.game.positions[i]);
        }
        wins.push(last);
    }
    let mut d = String::from("M 0 100");
    for (i, w) in wins.iter().enumerate() {
        d += &format!(" L {:.1} {:.1}", i as f32 / n as f32 * 1000.0, 100.0 - w);
    }
    d += " L 1000 100 Z";
    ui.set_graph_area(d.into());
    let mut dots = vec![];
    for (i, r) in st.reviews.iter().enumerate() {
        if let Some(r) = r {
            if r.cls.is_key() {
                dots.push(KeyDot { x: (i + 1) as f32 / n as f32, y: ((100.0 - wins[i + 1]) / 100.0) as f32, color: rgb(r.cls.rgb(), 255) });
            }
        }
    }
    ui.set_graph_dots(ModelRc::new(VecModel::from(dots)));
}

// ------------------------------------------------------------------ engine plumbing

fn process_evals(st: &mut State) {
    let n = st.n();
    let mut changed = false;
    for i in 0..n {
        if st.reviews[i].is_some() {
            continue;
        }
        if i > 0 && st.reviews[i - 1].is_none() {
            break;
        }
        let (Some(eb), Some(ea)) = (st.evals[i].as_ref(), st.evals[i + 1].as_ref()) else { break };
        let r = review::classify(&st.game, i, eb, ea, if i > 0 { st.reviews[i - 1].as_ref() } else { None });
        st.reviews[i] = Some(r);
        changed = true;
    }
    if changed {
        st.rows_dirty = true;
    }
}

fn save_cache(st: &State) {
    if st.free || st.evals.iter().any(|e| e.is_none()) {
        return;
    }
    let Some(p) = cache_path(&st.game.id, st.s.review_depth) else { return };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let all: Vec<&PosEval> = st.evals.iter().flatten().collect();
    if let Ok(s) = serde_json::to_string(&all) {
        let _ = std::fs::write(p, s);
    }
}

fn request_live(st: &mut State) {
    if !st.engine_on || st.reviewing || st.retry_waiting() || st.engine_path().is_empty() {
        return;
    }
    let pos = st.pos();
    if review::terminal_of(pos).is_some() {
        return;
    }
    let fen = game::fen_of(pos);
    st.live_gen = st.eng.submit(Job::Live { fen, depth: st.s.live_depth, lines: st.s.live_lines });
}

fn start_review_job(st: &mut State) {
    if st.free || st.n() == 0 {
        st.reviewing = false;
        return;
    }
    if st.engine_path().is_empty() {
        st.reviewing = false;
        return;
    }
    st.reviewing = true;
    st.review_gen = st.eng.submit(Job::Review { game: st.game.clone(), depth: st.s.review_depth });
}

fn apply_engine(st: &mut State) {
    let path = st.engine_path();
    if path.is_empty() {
        st.engine_err = "No Stockfish found. Install it (e.g. `yay -S stockfish`) or choose a binary in Settings → Engine.".into();
        return;
    }
    st.engine_err.clear();
    let cfg = EngineConfig { path, threads: st.s.threads, hash: st.s.hash };
    if st.last_cfg.as_ref() != Some(&cfg) {
        st.last_cfg = Some(cfg.clone());
        st.eng.submit(Job::Configure(cfg));
        // the configure job cancels whatever was running: restart it
        if st.reviewing || st.evals.iter().any(|e| e.is_none()) && !st.free && st.n() > 0 {
            start_review_job(st);
        } else {
            request_live(st);
        }
    }
}

fn open_game(ui: &App, st: &mut State, g: Game) {
    st.eng.cancel();
    st.retry = None;
    st.var.clear();
    st.selected = None;
    st.drag = None;
    st.live = None;
    st.free = g.plies.is_empty();
    if st.free {
        st.free_start = g.positions[0].clone();
        st.free_moves.clear();
        st.game = Arc::new(g);
        st.evals = vec![None];
        st.reviews = vec![];
        st.cur = 0;
        st.reviewing = false;
        st.rows_dirty = true;
        ui.set_tab(0);
        refresh(ui, st, true);
        request_live(st);
        return;
    }
    let n = g.plies.len();
    st.game = Arc::new(g);
    st.evals = (0..=n).map(|_| None).collect();
    st.reviews = (0..n).map(|_| None).collect();
    st.cur = 0;
    st.reviewing = false;
    st.rows_dirty = true;
    let mut cached = false;
    if let Some(p) = cache_path(&st.game.id, st.s.review_depth) {
        if let Some(v) = std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str::<Vec<PosEval>>(&s).ok()) {
            if v.len() == n + 1 {
                st.evals = v.into_iter().map(Some).collect();
                cached = true;
            }
        }
    }
    process_evals(st);
    if !cached {
        start_review_job(st);
    }
    ui.set_tab(0);
    refresh(ui, st, true);
    if cached {
        request_live(st);
    }
}

fn rebuild_free(st: &mut State) {
    let moves = st.free_moves.iter().cloned().map(|m| (m, None)).collect();
    st.game = Arc::new(game::build(HashMap::new(), st.free_start.clone(), moves));
    st.evals = (0..=st.n()).map(|_| None).collect();
    st.reviews = vec![];
    st.rows_dirty = true;
}

fn goto(ui: &App, st: &mut State, new: usize) {
    let new = new.min(st.n());
    let old = st.cur;
    if st.retry.is_some() {
        st.retry = None;
    }
    let was_var = !st.var.is_empty();
    st.var.clear();
    st.selected = None;
    st.cur = new;
    if new != old || was_var {
        let diff = (new as i64 - old as i64).abs();
        if diff == 1 {
            let idx = new.max(old) - 1;
            let k = sound_kind(&st.game.plies[idx].san);
            if st.s.sounds {
                st.sound.play(k, st.s.volume);
            }
        }
        refresh(ui, st, diff > 1 || was_var);
        request_live(st);
    }
}

fn user_move(ui: &App, st: &mut State, m: Move) {
    let pos = st.pos().clone();
    let san = game::san_of(&pos, &m);
    let uci = game::uci_of(&m);
    if st.s.sounds {
        st.sound.play(sound_kind(&san), st.s.volume);
    }
    st.selected = None;
    st.drag = None;
    // retry mode
    if let Some((idx, state)) = st.retry {
        if state != 1 {
            let best = st.reviews.get(idx).and_then(|r| r.as_ref()).and_then(|r| r.best_uci.clone());
            if best.as_deref() == Some(uci.as_str()) {
                let mut next = pos.clone();
                next.play_unchecked(m.clone());
                st.var.push(VarMove { pos: next, mv: m, san });
                st.retry = Some((idx, 1));
            } else {
                st.retry = Some((idx, 2));
            }
            refresh(ui, st, true);
            return;
        }
    }
    if st.free {
        st.free_moves.truncate(st.cur);
        st.free_moves.push(m);
        rebuild_free(st);
        st.cur = st.n();
        refresh(ui, st, true);
        request_live(st);
        return;
    }
    if st.var.is_empty() && st.cur < st.n() && st.game.plies[st.cur].uci == uci {
        st.cur += 1;
    } else {
        let mut next = pos.clone();
        next.play_unchecked(m.clone());
        st.var.push(VarMove { pos: next, mv: m, san });
    }
    refresh(ui, st, true);
    request_live(st);
}

fn find_move(pos: &Chess, from: Square, to: Square) -> Option<Move> {
    let ms: Vec<Move> = legal_from(pos, from).into_iter().filter(|m| king_aware_to(m) == to || m.to() == to && matches!(m, Move::Castle { .. })).collect();
    ms.iter().find(|m| m.promotion() == Some(Role::Queen)).cloned().or_else(|| ms.into_iter().next())
}

fn toast(ui: &App, st: &mut State, text: &str) {
    st.toast_n += 1;
    let n = st.toast_n;
    ui.set_toast(text.into());
    let w = ui.as_weak();
    slint::Timer::single_shot(Duration::from_secs(3), move || {
        if let Some(u) = w.upgrade() {
            // only clear if no newer toast replaced it
            let _ = n;
            u.set_toast("".into());
        }
    });
}

// ------------------------------------------------------------------ settings <-> UI

fn push_settings(ui: &App, st: &mut State) {
    let s = st.s.clone();
    ui.set_s_engine_path(s.engine_path.clone().into());
    ui.set_s_threads(s.threads as i32);
    ui.set_s_hash_idx(HASH_OPTS.iter().position(|h| *h == s.hash).unwrap_or(4) as i32);
    ui.set_s_depth_idx(DEPTH_OPTS.iter().position(|h| *h == s.review_depth).unwrap_or(1) as i32);
    ui.set_s_lines_idx(s.live_lines.clamp(1, 5) as i32 - 1);
    ui.set_s_anim_idx(s.animation_idx as i32);
    ui.set_s_volume(s.volume);
    ui.set_s_coords(s.coordinates);
    ui.set_s_badges(s.show_badges);
    ui.set_s_arrow(s.show_best_arrow);
    ui.set_s_tint(s.tint_last_move);
    ui.set_s_figurines(s.figurines);
    ui.set_s_sounds(s.sounds);
    ui.set_s_theme_idx(THEMES.iter().position(|t| t.0 == s.board_theme).unwrap_or(0) as i32);
    ui.set_s_set_idx(st.set_idx() as i32);
    ui.set_s_app_theme_idx(APP_THEMES.iter().position(|t| t.0 == s.app_theme).unwrap_or(0) as i32);
    ui.set_s_accent_idx(ACCENTS.iter().position(|a| a.0 == s.accent).unwrap_or(0) as i32);
    ui.set_s_max_threads(std::thread::available_parallelism().map(|n| n.get() as i32).unwrap_or(8));
    let chips: Vec<ChipItem> = st
        .engines
        .iter()
        .map(|p| {
            let short = std::path::Path::new(p).parent().and_then(|d| d.file_name()).map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
            ChipItem { label: format!("Stockfish · {}", std::path::Path::new(p).parent().map(|d| d.to_string_lossy().to_string()).unwrap_or(short.clone())).into(), path: p.clone().into(), on: *p == st.engine_path() }
        })
        .collect();
    ui.set_s_chips(ModelRc::new(VecModel::from(chips)));
    ui.set_s_engine_name(st.engine_name.clone().into());
}

fn read_settings(ui: &App, st: &mut State) {
    let s = &mut st.s;
    s.engine_path = ui.get_s_engine_path().to_string();
    s.threads = ui.get_s_threads().max(1) as u32;
    s.hash = HASH_OPTS[(ui.get_s_hash_idx().max(0) as usize).min(6)];
    s.review_depth = DEPTH_OPTS[(ui.get_s_depth_idx().max(0) as usize).min(3)];
    s.live_lines = (ui.get_s_lines_idx() + 1).clamp(1, 5) as u32;
    s.animation_idx = (ui.get_s_anim_idx().max(0) as usize).min(3);
    s.volume = ui.get_s_volume();
    s.coordinates = ui.get_s_coords();
    s.show_badges = ui.get_s_badges();
    s.show_best_arrow = ui.get_s_arrow();
    s.tint_last_move = ui.get_s_tint();
    s.figurines = ui.get_s_figurines();
    s.sounds = ui.get_s_sounds();
    s.board_theme = THEMES[(ui.get_s_theme_idx().max(0) as usize).min(THEMES.len() - 1)].0.to_string();
    s.app_theme = APP_THEMES[(ui.get_s_app_theme_idx().max(0) as usize).min(APP_THEMES.len() - 1)].0.to_string();
    s.accent = ACCENTS[(ui.get_s_accent_idx().max(0) as usize).min(ACCENTS.len() - 1)].0.to_string();
    s.piece_set = SETS[(ui.get_s_set_idx().max(0) as usize).min(SETS.len() - 1)].to_string();
}

fn games_model(st: &State) -> Vec<GameItem> {
    st.imported
        .iter()
        .map(|g| GameItem {
            white: g.white.clone().into(),
            black: g.black.clone().into(),
            wr: g.wr.clone().into(),
            br: g.br.clone().into(),
            outcome: g.outcome,
            res: g.res.clone().into(),
            speed: g.speed.clone().into(),
            ago: g.ago.clone().into(),
        })
        .collect()
}

// ------------------------------------------------------------------ run

pub fn run(arg: Option<String>) {
    // make sure the surface has an alpha channel so the rounded window corners are really transparent
    let _ = slint::BackendSelector::new().with_winit_window_attributes_hook(|a| a.with_transparent(true)).select();
    let ui = App::new().unwrap();
    slint::set_xdg_app_id("kibitz").ok();
    let (tx, rx) = mpsc::channel::<Msg>();
    let etx = tx.clone();
    let eng = EngineHandle::spawn(Arc::new(move |e| {
        let _ = etx.send(Msg::Engine(e));
    }));
    let settings = Settings::load();
    ui.window().set_size(slint::LogicalSize::new(settings.win_w.clamp(960, 4000) as f32, settings.win_h.clamp(620, 3000) as f32));
    let start = game::from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").unwrap();
    let st = Rc::new(RefCell::new(State {
        eng,
        tx: tx.clone(),
        sound: Sound::new(),
        free_start: start.positions[0].clone(),
        game: Arc::new(start),
        free: true,
        free_moves: vec![],
        cur: 0,
        var: vec![],
        evals: vec![None],
        reviews: vec![],
        reviewing: false,
        review_gen: 0,
        live_gen: 0,
        live: None,
        live_depth: 0,
        engine_on: true,
        flipped: false,
        selected: None,
        drag: None,
        slots: vec![],
        pieces: Rc::new(VecModel::default()),
        rows: Rc::new(VecModel::default()),
        rows_dirty: true,
        retry: None,
        imported: vec![],
        engines: engine::find_engines(),
        engine_name: String::new(),
        engine_err: String::new(),
        last_cfg: None,
        imgs: HashMap::new(),
        update_available: false,
        toast_n: 0,
        ann: vec![],
        ann_drag: None,
        ann_hover: None,
        ann_fen: String::new(),
        base_arrows: vec![],
        base_hl: vec![],
        s: settings,
    }));

    {
        let mut s = st.borrow_mut();
        ui.set_pieces(ModelRc::from(s.pieces.clone()));
        ui.set_rows(ModelRc::from(s.rows.clone()));
        // themes + sets
        let themes: Vec<ThemeItem> = THEMES.iter().map(|t| ThemeItem { name: t.0.into(), light: rgb(t.1, 255), dark: rgb(t.2, 255) }).collect();
        ui.set_s_themes(ModelRc::new(VecModel::from(themes)));
        let sets: Vec<SetItem> = SETS
            .iter()
            .enumerate()
            .map(|(i, n)| SetItem {
                name: (*n).into(),
                a: slint::Image::load_from_svg_data(svg(i, 4)).unwrap_or_default(),
                b: slint::Image::load_from_svg_data(svg(i, 10)).unwrap_or_default(),
            })
            .collect();
        ui.set_s_sets(ModelRc::new(VecModel::from(sets)));
        let app_themes: Vec<ThemeItem> = APP_THEMES.iter().map(|t| ThemeItem { name: t.0.into(), light: rgb(t.2, 255), dark: rgb(t.4, 255) }).collect();
        ui.set_s_app_themes(ModelRc::new(VecModel::from(app_themes)));
        let accents: Vec<slint::Color> = ACCENTS.iter().map(|a| rgb(a.1, 255)).collect();
        ui.set_s_accents(ModelRc::new(VecModel::from(accents)));
        ui.set_s_version(update::version().into());
        ui.set_g_user(s.s.chesscom_user.clone().into());
        apply_theme(&ui, &s.s);
        push_settings(&ui, &mut s);
        apply_engine(&mut s);
        let mut s2 = s;
        if let Some(a) = arg {
            if let Ok(text) = std::fs::read_to_string(&a) {
                match game::parse_input(&text) {
                    Ok(g) => open_game(&ui, &mut s2, g),
                    Err(e) => eprintln!("{e}"),
                }
            }
        } else {
            refresh(&ui, &mut s2, true);
            request_live(&mut s2);
        }
    }

    macro_rules! cb {
        ($reg:ident, |$s:ident, $u:ident $(, $a:ident)*| $body:block) => {{
            let st = st.clone();
            let w = ui.as_weak();
            ui.$reg(move |$($a),*| {
                let Some($u) = w.upgrade() else { return };
                let mut $s = st.borrow_mut();
                $body
            });
        }};
    }

    // ---- board interaction
    cb!(on_board_down, |s, u, x, y| {
        let board = u.get_board_px();
        if !s.ann.is_empty() {
            s.ann.clear();
            push_overlay(&u, &s);
        }
        let Some(sq) = square_at(x, y, board, s.flipped) else { return };
        let pos = s.pos().clone();
        if let Some(sel) = s.selected {
            if let Some(m) = find_move(&pos, sel, sq) {
                user_move(&u, &mut s, m);
                return;
            }
        }
        let mine = pos.board().color_at(sq) == Some(pos.turn());
        if mine && s.retry.map(|r| r.1 != 1).unwrap_or(true) {
            s.selected = Some(sq);
            let slot = s.slots.iter().position(|sl| sl.sq == Some(sq));
            if let Some(i) = slot {
                s.drag = Some((i, sq));
                u.set_drag_id(i as i32);
                u.set_drag_x(x.into());
                u.set_drag_y(y.into());
            }
            refresh_light(&u, &mut s);
        } else {
            s.selected = None;
            refresh_light(&u, &mut s);
        }
    });
    cb!(on_board_move, |s, u, x, y| {
        if s.drag.is_some() {
            u.set_drag_x(x.into());
            u.set_drag_y(y.into());
        }
    });
    cb!(on_board_up, |s, u, x, y| {
        let Some((_, from)) = s.drag.take() else { return };
        u.set_drag_id(-1);
        let board = u.get_board_px();
        let target = square_at(x, y, board, s.flipped);
        let pos = s.pos().clone();
        match target {
            Some(t) if t != from => {
                if let Some(m) = find_move(&pos, from, t) {
                    user_move(&u, &mut s, m);
                    return;
                }
                s.selected = None;
            }
            _ => {}
        }
        refresh(&u, &mut s, false);
    });

    cb!(on_board_rdown, |s, u, x, y, m| {
        let sq = square_at(x, y, u.get_board_px(), s.flipped);
        s.ann_drag = sq.map(|q| (q, m as u8));
        s.ann_hover = sq;
        push_overlay(&u, &s);
    });
    cb!(on_board_rmove, |s, u, x, y| {
        if s.ann_drag.is_some() {
            let h = square_at(x, y, u.get_board_px(), s.flipped);
            if h != s.ann_hover {
                s.ann_hover = h;
                push_overlay(&u, &s);
            }
        }
    });
    cb!(on_board_rup, |s, u, x, y, _m| {
        if let Some((from, m)) = s.ann_drag.take() {
            let to = square_at(x, y, u.get_board_px(), s.flipped).unwrap_or(from);
            let a = if to == from { Ann::Sq(from, m) } else { Ann::Arrow(from, to, m) };
            if let Some(i) = s.ann.iter().position(|e| *e == a) {
                s.ann.remove(i);
            } else {
                s.ann.push(a);
            }
            s.ann_hover = None;
            push_overlay(&u, &s);
        }
    });
    cb!(on_line_picked, |s, u, i| {
        if s.retry_waiting() {
            return;
        }
        let lines = current_lines(&s);
        if let Some(l) = lines.get(i as usize) {
            let pos = s.pos().clone();
            if let Some(m) = l.pv.first().and_then(|u| game::move_from_uci(&pos, u)) {
                user_move(&u, &mut s, m);
            }
        }
    });

    // ---- window chrome (custom title bar)
    {
        let w = ui.as_weak();
        ui.on_drag_window(move || {
            if let Some(u) = w.upgrade() {
                u.window().with_winit_window(|win| {
                    let _ = win.drag_window();
                });
            }
        });
        let w = ui.as_weak();
        ui.on_resize_edge(move |h| {
            use winit::window::ResizeDirection as D;
            let dir = match h {
                1 => D::North,
                2 => D::South,
                3 => D::West,
                4 => D::East,
                5 => D::NorthWest,
                6 => D::NorthEast,
                7 => D::SouthWest,
                _ => D::SouthEast,
            };
            if let Some(u) = w.upgrade() {
                u.window().with_winit_window(|win| {
                    let _ = win.drag_resize_window(dir);
                });
            }
        });
        let w = ui.as_weak();
        ui.on_toggle_maximize(move || {
            if let Some(u) = w.upgrade() {
                let m = u.window().is_maximized();
                u.window().set_maximized(!m);
                u.set_is_max(!m);
            }
        });
        let w = ui.as_weak();
        ui.on_minimize(move || {
            if let Some(u) = w.upgrade() {
                u.window().set_minimized(true);
            }
        });
        ui.on_close_app(|| {
            let _ = slint::quit_event_loop();
        });
    }

    // ---- navigation
    cb!(on_nav, |s, u, d| {
        if !s.var.is_empty() {
            match d {
                -1 => {
                    s.var.pop();
                    refresh(&u, &mut s, false);
                    request_live(&mut s);
                }
                -2 => {
                    s.var.clear();
                    refresh(&u, &mut s, true);
                    request_live(&mut s);
                }
                _ => {}
            }
            return;
        }
        let cur = s.cur;
        let n = s.n();
        let new = match d {
            -2 => 0,
            -1 => cur.saturating_sub(1),
            1 => (cur + 1).min(n),
            _ => n,
        };
        goto(&u, &mut s, new);
    });
    {
        let w = ui.as_weak();
        ui.on_key(move |k| {
            let Some(u) = w.upgrade() else { return };
            match k {
                1 => u.invoke_nav(-1),
                2 => u.invoke_nav(1),
                3 => u.invoke_nav(-2),
                4 => u.invoke_nav(2),
                5 => u.invoke_cancel_retry(),
                6 => u.invoke_flip_board(),
                7 => u.invoke_toggle_engine(),
                8 => u.invoke_retry(),
                9 => u.invoke_next_key(),
                _ => {}
            }
        });
    }
    cb!(on_flip_board, |s, u| {
        s.flipped = !s.flipped;
        refresh(&u, &mut s, false);
    });
    cb!(on_toggle_engine, |s, u| {
        s.engine_on = !s.engine_on;
        if s.engine_on {
            request_live(&mut s);
        } else if !s.reviewing {
            s.eng.cancel();
        }
        refresh(&u, &mut s, false);
    });
    cb!(on_graph_picked, |s, u, r| {
        let n = s.n();
        let i = (r * n as f32).round().max(0.0) as usize;
        goto(&u, &mut s, i);
    });
    cb!(on_move_picked, |s, u, p| {
        if p >= 0 {
            goto(&u, &mut s, p as usize);
        }
    });
    cb!(on_start_review, |s, u| {
        if !s.reviewing && s.evals.iter().any(|e| e.is_none()) {
            start_review_job(&mut s);
            refresh(&u, &mut s, false);
        } else if s.cur == 0 {
            goto(&u, &mut s, 1);
        }
    });
    cb!(on_prev_key, |s, u| {
        let cur = s.cur;
        if let Some(j) = (1..cur).rev().find(|&j| s.review_at(j).map(|r| r.cls.is_key()).unwrap_or(false)) {
            goto(&u, &mut s, j);
        }
    });
    cb!(on_next_key, |s, u| {
        let cur = s.cur;
        let n = s.n();
        if let Some(j) = (cur + 1..=n).find(|&j| s.review_at(j).map(|r| r.cls.is_key()).unwrap_or(false)) {
            goto(&u, &mut s, j);
        }
    });

    // ---- retry
    cb!(on_retry, |s, u| {
        let cur = s.cur;
        if cur == 0 || s.free {
            return;
        }
        if !s.review_at(cur).map(|r| r.best_uci.is_some()).unwrap_or(false) {
            return;
        }
        s.var.clear();
        s.cur = cur - 1;
        s.retry = Some((cur - 1, 0));
        s.eng.cancel();
        refresh(&u, &mut s, true);
    });
    cb!(on_cancel_retry, |s, u| {
        if let Some((idx, _)) = s.retry.take() {
            s.var.clear();
            s.cur = idx + 1;
            refresh(&u, &mut s, true);
            request_live(&mut s);
        } else if !s.var.is_empty() {
            s.var.clear();
            refresh(&u, &mut s, true);
            request_live(&mut s);
        } else {
            s.selected = None;
            refresh(&u, &mut s, false);
        }
    });
    cb!(on_show_answer, |s, u| {
        if let Some((idx, _)) = s.retry {
            let best = s.reviews.get(idx).and_then(|r| r.as_ref()).and_then(|r| r.best_uci.clone());
            if let Some(b) = best {
                let pos = s.game.positions[idx].clone();
                if let Some(a) = arrow_for(&pos, &b, s.flipped, 1.0, rgb(0x81b64c, 230)) {
                    u.set_arrows(ModelRc::new(VecModel::from(vec![a])));
                }
            }
        }
    });
    cb!(on_back_to_game, |s, u| {
        if let Some((idx, _)) = s.retry.take() {
            s.var.clear();
            s.cur = idx + 1;
        } else {
            s.var.clear();
        }
        refresh(&u, &mut s, true);
        request_live(&mut s);
    });

    // ---- games tab
    cb!(on_source_changed, |s, u, i| {
        let name = if i == 0 { s.s.chesscom_user.clone() } else { s.s.lichess_user.clone() };
        u.set_g_user(name.into());
        u.set_g_error("".into());
    });
    cb!(on_fetch_games, |s, u| {
        let user = u.get_g_user().to_string();
        let src = u.get_g_source();
        if src == 0 {
            s.s.chesscom_user = user.clone();
        } else {
            s.s.lichess_user = user.clone();
        }
        s.s.save();
        u.set_g_loading(true);
        u.set_g_error("".into());
        let tx = s.tx.clone();
        std::thread::spawn(move || {
            let r = if src == 0 { importers::chesscom(&user) } else { importers::lichess(&user) };
            let _ = tx.send(Msg::Games(r));
        });
    });
    cb!(on_open_game, |s, u, i| {
        let Some(g) = s.imported.get(i as usize) else { return };
        match game::parse_input(&g.pgn) {
            Ok(g) => open_game(&u, &mut s, g),
            Err(e) => u.set_g_error(e.into()),
        }
    });
    cb!(on_load_pgn, |s, u, t| {
        match game::parse_input(t.as_str()) {
            Ok(g) => open_game(&u, &mut s, g),
            Err(e) => u.set_g_error(e.into()),
        }
    });
    cb!(on_open_file, |s, _u| {
        let tx = s.tx.clone();
        std::thread::spawn(move || {
            if let Some(f) = rfd::FileDialog::new().add_filter("PGN / FEN", &["pgn", "txt", "fen"]).pick_file() {
                if let Ok(t) = std::fs::read_to_string(f) {
                    let _ = tx.send(Msg::FileText(t));
                }
            }
        });
    });
    cb!(on_new_board, |s, u| {
        let g = game::from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").unwrap();
        open_game(&u, &mut s, g);
    });

    // ---- settings
    cb!(on_settings_changed, |s, u| {
        let old_set = s.s.piece_set.clone();
        let old_depth = s.s.review_depth;
        let old_lines = s.s.live_lines;
        read_settings(&u, &mut s);
        apply_theme(&u, &s.s);
        s.s.save();
        if old_set != s.s.piece_set || true {
            s.rows_dirty = true;
        }
        apply_engine(&mut s);
        if s.s.review_depth != old_depth && !s.free {
            // different depth → different cache key; re-review in the background
            let n = s.n();
            s.evals = (0..=n).map(|_| None).collect();
            s.reviews = (0..n).map(|_| None).collect();
            start_review_job(&mut s);
        } else if old_lines != s.s.live_lines {
            request_live(&mut s);
        }
        refresh(&u, &mut s, true);
    });
    cb!(on_browse_engine, |s, _u| {
        let tx = s.tx.clone();
        std::thread::spawn(move || {
            if let Some(f) = rfd::FileDialog::new().set_title("Choose a UCI engine (Stockfish)").pick_file() {
                let _ = tx.send(Msg::EnginePath(f.to_string_lossy().to_string()));
            }
        });
    });
    cb!(on_pick_engine, |s, u, p| {
        s.s.engine_path = p.to_string();
        s.s.save();
        push_settings(&u, &mut s);
        apply_engine(&mut s);
        refresh(&u, &mut s, false);
    });
    cb!(on_settings_closed, |s, u| {
        s.s.save();
        refresh(&u, &mut s, false);
    });
    cb!(on_check_update, |s, u| {
        u.set_s_update_status("Checking…".into());
        let tx = s.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::UpdateChecked(update::check()));
        });
    });
    cb!(on_do_update, |s, u| {
        u.set_s_updating(true);
        u.set_s_update_status("Updating… the first rebuild after big changes can take a few minutes.".into());
        let tx = s.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::UpdateDone(update::run()));
        });
    });

    // background update check: at startup, then every 30 minutes
    {
        let tx = tx.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(4));
            let _ = tx.send(Msg::UpdateAuto(update::check()));
            std::thread::sleep(Duration::from_secs(30 * 60));
        });
    }

    // ---- message pump
    let timer = slint::Timer::default();
    {
        let st = st.clone();
        let w = ui.as_weak();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
            let Some(u) = w.upgrade() else { return };
            let mx = u.window().is_maximized();
            if mx != u.get_is_max() {
                u.set_is_max(mx);
            }
            let mut dirty = false;
            while let Ok(m) = rx.try_recv() {
                let mut s = st.borrow_mut();
                match m {
                    Msg::Engine(ev) => match ev {
                        Event::Ready { name } => {
                            s.engine_name = name;
                            s.engine_err.clear();
                            if !s.free && !s.reviewing && s.evals.iter().any(|e| e.is_none()) && s.n() > 0 {
                                start_review_job(&mut s);
                            }
                            u.set_s_engine_name(s.engine_name.clone().into());
                            dirty = true;
                        }
                        Event::Error(e) => {
                            s.engine_err = e;
                            s.reviewing = false;
                            dirty = true;
                        }
                        Event::ReviewEval { gen, idx, eval } => {
                            if gen == s.review_gen && idx < s.evals.len() {
                                s.evals[idx] = Some(eval);
                                process_evals(&mut s);
                                dirty = true;
                            }
                        }
                        Event::ReviewDone { gen } => {
                            if gen == s.review_gen {
                                s.reviewing = false;
                                process_evals(&mut s);
                                save_cache(&s);
                                s.rows_dirty = true;
                                request_live(&mut s);
                                dirty = true;
                            }
                        }
                        Event::Live { gen, fen, lines, .. } => {
                            if gen == s.live_gen {
                                s.live = Some((fen, lines));
                                s.live_depth = s.live.as_ref().and_then(|l| l.1.first()).map(|l| l.depth).unwrap_or(0);
                                dirty = true;
                            }
                        }
                    },
                    Msg::Games(r) => {
                        u.set_g_loading(false);
                        match r {
                            Ok(v) => {
                                s.imported = v;
                                u.set_g_games(ModelRc::new(VecModel::from(games_model(&s))));
                            }
                            Err(e) => u.set_g_error(e.into()),
                        }
                    }
                    Msg::FileText(t) => match game::parse_input(&t) {
                        Ok(g) => open_game(&u, &mut s, g),
                        Err(e) => u.set_g_error(e.into()),
                    },
                    Msg::EnginePath(p) => {
                        s.s.engine_path = p;
                        s.s.save();
                        push_settings(&u, &mut s);
                        apply_engine(&mut s);
                        dirty = true;
                    }
                    Msg::UpdateAuto(r) => {
                        if let Ok(n) = r {
                            if n > 0 {
                                s.update_available = true;
                                u.set_s_update_available(true);
                                u.set_s_update_status(format!("{n} new change{} available.", if n == 1 { "" } else { "s" }).into());
                            }
                        }
                    }
                    Msg::UpdateChecked(r) => match r {
                        Ok(0) => {
                            u.set_s_update_available(false);
                            u.set_s_update_status("You're up to date.".into());
                        }
                        Ok(n) => {
                            s.update_available = true;
                            u.set_s_update_available(true);
                            u.set_s_update_status(format!("{n} new change{} available.", if n == 1 { "" } else { "s" }).into());
                        }
                        Err(e) => u.set_s_update_status(e.into()),
                    },
                    Msg::UpdateDone(r) => {
                        u.set_s_updating(false);
                        match r {
                            Ok(bin) => {
                                update::relaunch(&bin);
                                let _ = slint::quit_event_loop();
                            }
                            Err(e) => u.set_s_update_status(e.into()),
                        }
                    }
                }
                if dirty {
                    let instant = false;
                    refresh_data(&u, &mut s, instant);
                    dirty = false;
                }
            }
        });
    }

    ui.run().unwrap();
    {
        let mut b = st.borrow_mut();
        let sz = ui.window().size();
        let sf = ui.window().scale_factor();
        if !ui.window().is_maximized() && sz.width > 200 {
            b.s.win_w = (sz.width as f32 / sf) as u32;
            b.s.win_h = (sz.height as f32 / sf) as u32;
        }
        b.s.save();
        b.eng.submit(Job::Quit);
    }
    std::thread::sleep(Duration::from_millis(150));
}

/// Cheap refresh used for streaming engine data (keeps piece animation untouched).
fn refresh_data(ui: &App, st: &mut State, _instant: bool) {
    let a = ui.get_anim();
    refresh(ui, st, false);
    ui.set_anim(a);
}

fn refresh_light(ui: &App, st: &mut State) {
    let a = ui.get_anim();
    refresh(ui, st, false);
    ui.set_anim(a);
}
