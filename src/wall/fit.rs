// SPDX-FileCopyrightText: Copyright (C) 2026 Finux contributors
// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT

//! Which stones a dry-stone wall is laid with, and where: ajh's fitter (`finux-wall-e04.1`, JavaScript) in Rust. The same line and
//! seed give the same stones as his (`tests::stones_are_laid_as_the_original_lays_them`), so its arithmetic keeps his order of
//! operations, its random numbers his text keys. It knows nothing of the ground: a wall is laid once and set on whatever is under it.
//!
//! Each face is five bands of two courses. A band's lower course is fitted along the face's own line by a search over stone widths
//! and joints ([`course`]); a few wide stones of it stand through both courses, and the upper course is fitted between them, its
//! joints kept off the lower one's. Each stone's back is then narrowed or widened until it clears its neighbours round a bend.

use std::fmt::Write as _;

pub(super) type P2 = [f64; 2];

/// The wall's height from its foot to its crown, and to its coping's bed (m).
pub(super) const CROWN: f64 = 1.8288;
pub(super) const BED: f64 = 1.56;
/// Its thickness at the foot and at the coping's bed (m), and how much each face leans in a metre up.
pub(super) const FOOT_THICK: f64 = 0.85;
pub(super) const BED_THICK: f64 = 0.48;
pub(super) const LEAN: f64 = (FOOT_THICK - BED_THICK) / (2.0 * BED);
/// How deep a face stone and an end stone reach in (m).
const FACE_DEEP: f64 = 0.145;
const HEAD_DEEP: f64 = 0.09;
/// The heights (m) of each band's lower and upper course; they add up to [`BED`].
pub(super) const BANDS: [[f64; 2]; 5] = [[0.20, 0.16], [0.15, 0.19], [0.21, 0.15], [0.18, 0.15], [0.09, 0.08]];
const WIDTHS: [f64; 12] = [0.09, 0.12, 0.15, 0.18, 0.21, 0.24, 0.27, 0.30, 0.36, 0.42, 0.48, 0.54];
const HEAD_WIDTHS: [f64; 13] = [0.06, 0.09, 0.12, 0.15, 0.18, 0.21, 0.24, 0.27, 0.30, 0.36, 0.42, 0.48, 0.54];
const CAP_WIDTHS: [f64; 6] = [0.09, 0.12, 0.15, 0.18, 0.21, 0.24];
const POINTED_WIDTHS: [f64; 7] = [0.06, 0.075, 0.09, 0.105, 0.12, 0.135, 0.15];
/// How much wider or narrower (m, each side) a stone's back may be than its front.
const TAPERS: [f64; 13] = [-0.065, -0.05, -0.035, -0.025, -0.015, -0.008, 0.0, 0.008, 0.015, 0.025, 0.035, 0.05, 0.065];
/// How loosely the wall is laid, 0 to 100: the original's own default.
const LOOSE: f64 = 12.0;
/// The wall's line is cut at least this often (m), and into no more points than [`MAX_LINE`].
const LINE_STEP: f64 = 0.025;
pub(super) const MAX_LINE: usize = 16_000;
const EPS: f64 = 1e-7;

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
pub(super) fn add(a: P2, b: P2) -> P2 {
    [a[0] + b[0], a[1] + b[1]]
}
pub(super) fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}
pub(super) fn mul(a: P2, s: f64) -> P2 {
    [a[0] * s, a[1] * s]
}
fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
pub(super) fn left(a: P2) -> P2 {
    [-a[1], a[0]]
}
/// A vector's length, summed as JavaScript's `Math.hypot` does: the last bit decides which of two equal fits wins.
fn norm(a: P2) -> f64 {
    let max = a[0].abs().max(a[1].abs());
    if max == 0.0 {
        return 0.0;
    }
    let (mut sum, mut lost) = (0.0, 0.0);
    for v in a {
        let n = v.abs() / max;
        let term = n * n - lost;
        let next = sum + term;
        lost = (next - sum) - term;
        sum = next;
    }
    sum.sqrt() * max
}
fn dist(a: P2, b: P2) -> f64 {
    norm(sub(a, b))
}
fn unit(a: P2) -> P2 {
    let n = norm(a);
    mul(a, 1.0 / if n == 0.0 { 1.0 } else { n })
}

/// A hash of text as it is written (FNV-1a), carried on from the text before it.
#[derive(Clone, Copy)]
pub(crate) struct Key(u32);

impl Key {
    pub(crate) fn of(text: &str) -> Key {
        Key(2_166_136_261).and(text)
    }
    pub(crate) fn and(self, text: &str) -> Key {
        Key(text.bytes().fold(self.0, |h, b| (h ^ u32::from(b)).wrapping_mul(16_777_619)))
    }
    /// A number from 0 to 1 that depends only on the text.
    pub(crate) fn random(self) -> f64 {
        f64::from(self.bits()) / 4_294_967_296.0
    }
    /// Any whole number, the same way.
    pub(crate) fn bits(self) -> u32 {
        let mut a = self.0;
        a ^= a >> 16;
        a = a.wrapping_mul(0x7feb_352d);
        a ^= a >> 15;
        a = a.wrapping_mul(0x846c_a68b);
        a ^ (a >> 16)
    }
    /// A number from `-by` to `by` that depends only on the text.
    pub(crate) fn jitter(self, by: f64) -> f64 {
        by * (self.random() * 2.0 - 1.0)
    }
}

impl std::fmt::Write for Key {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        *self = self.and(s);
        Ok(())
    }
}

/// `write!` into a key, without making the text.
macro_rules! key {
    ($from:expr, $($arg:tt)*) => {{
        let mut k: Key = $from;
        let _ = write!(k, $($arg)*);
        k
    }};
}
pub(crate) use key;

/// A line as points: how far along each is, and its direction there.
#[derive(Clone)]
pub(super) struct Line {
    pub(super) points: Vec<P2>,
    pub(super) along: Vec<f64>,
    pub(super) dirs: Vec<P2>,
    pub(super) len: f64,
    pub(super) closed: bool,
    /// How far along its corners are, in order: where it turns at once, not in a curve.
    pub(super) corners: Vec<f64>,
}

/// The least turn (radians) that is a corner: a lesser one shows as none. And the most: past it the faces meet in a blade.
const TURN_LEAST: f64 = 0.02;
const TURN_MOST: f64 = 2.1;
/// The least wall (m) between a corner and the next one, the wall's end or a gate, along the shorter of its faces.
const LEG_LEAST: f64 = 0.6;

/// A stretch of a line from corner to corner.
pub(super) struct Leg {
    pub(super) line: Line,
    /// How far along the whole line it starts.
    pub(super) from: f64,
    /// The corner at its start and at its end; None: the wall's own end.
    pub(super) ends: [Option<Corner>; 2],
}

/// A corner a leg ends at: how far the line turns there (radians, to the left more than 0) and its number on the wall.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Corner {
    pub(super) turn: f64,
    pub(super) id: u32,
}

impl Corner {
    /// How much further than the line itself a face `by` metres to its left runs to where it meets the next leg's: less than 0 on
    /// the inside of the turn.
    pub(super) fn reach(self, by: f64) -> f64 {
        -by * (self.turn / 2.0).tan()
    }

    /// How far course `row`'s cornerstone reaches along the leg before the corner and the one after it, on the outer face: long one
    /// way, short the other, the next course the other way round, so the two walls are bonded.
    pub(super) fn arms(self, seed: u32, row: usize) -> [f64; 2] {
        let id = key!(Key::of("quoin|"), "{seed}|{}|{row}", self.id);
        let (long, short) = (0.40 + id.and("l").jitter(0.05), 0.23 + id.and("s").jitter(0.03));
        if row.is_multiple_of(2) { [long, short] } else { [short, long] }
    }

    /// How far to each side of the corner its coping stone reaches along the wall's middle.
    pub(super) fn cap(self) -> f64 {
        self.reach(BED_THICK / 2.0).abs() + 0.06
    }
}

impl Line {
    fn of(points: Vec<P2>, closed: bool) -> Line {
        let mut along = vec![0.0];
        for w in points.windows(2) {
            along.push(along[along.len() - 1] + dist(w[1], w[0]));
        }
        let n = points.len();
        let mut dirs: Vec<P2> = (0..n)
            .map(|i| {
                let a = if closed && i == 0 { points[n - 2] } else { points[i.saturating_sub(1)] };
                let b = if closed && i == n - 1 { points[1] } else { points[(i + 1).min(n - 1)] };
                unit(sub(b, a))
            })
            .collect();
        if closed {
            dirs[n - 1] = dirs[0];
        }
        Line { len: along[n - 1], points, along, dirs, closed, corners: Vec::new() }
    }

    /// The smooth curve through `corners` (Catmull-Rom), as a wall's middle runs.
    pub(super) fn through(corners: &[P2], closed: bool) -> Line {
        // (Two points: a third half way, the search needs a curve.)
        let half;
        let corners = if let ([a, b], false) = (corners, closed) {
            half = [*a, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], *b];
            &half[..]
        } else {
            corners
        };
        let n = corners.len() as isize;
        let at = |i: isize| corners[if closed { (i + n) % n } else { i.clamp(0, n - 1) } as usize];
        let mut points = Vec::new();
        for i in 0..if closed { n } else { n - 1 } {
            let (b, c) = (at(i), at(i + 1));
            let (a, d) = (Self::eased(at(i - 1), b, c), Self::eased(at(i + 2), c, b));
            let steps = Self::steps(dist(b, c));
            for k in 0..steps {
                let t = k as f64 / steps as f64;
                let (t2, t3) = (t * t, t * t * t);
                points.push([0, 1].map(|j| {
                    0.5 * ((2.0 * b[j])
                        + (-a[j] + c[j]) * t
                        + (2.0 * a[j] - 5.0 * b[j] + 4.0 * c[j] - d[j]) * t2
                        + (-a[j] + 3.0 * b[j] - 3.0 * c[j] + d[j]) * t3)
                }));
            }
        }
        points.push(if closed { points[0] } else { corners[n as usize - 1] });
        Line::of(points, closed)
    }

    /// [`Line::through`], but it turns at once at those of `points` numbered in `sharp` (in order): each stretch between two is a
    /// curve of its own.
    pub(super) fn sharp(points: &[P2], closed: bool, sharp: &[usize]) -> Line {
        let (Some(&first), n) = (sharp.first(), points.len()) else { return Line::through(points, closed) };
        let mut breaks = sharp.to_vec();
        if closed {
            breaks.push(first + n);
        } else {
            breaks.insert(0, 0);
            breaks.push(n - 1);
        }
        let mut all: Vec<P2> = Vec::new();
        for w in breaks.windows(2) {
            let leg: Vec<P2> = (w[0]..=w[1]).map(|k| points[k % n]).collect();
            all.pop();
            all.extend(Line::through(&leg, false).points);
        }
        if closed {
            // (Round again to its first point, from which its gates are measured: the curve goes through it exactly.)
            all.pop();
            let start = all.iter().position(|p| *p == points[0]).unwrap_or(0);
            all.rotate_left(start);
            all.push(all[0]);
        }
        let mut line = Line::of(all, closed);
        let last = line.points.len() - 1;
        line.corners = sharp
            .iter()
            .filter_map(|k| line.points.iter().position(|p| *p == points[*k]))
            .filter(|k| {
                let before = if *k == 0 { last - 1 } else { k - 1 };
                Self::turn(sub(line.points[*k], line.points[before]), sub(line.points[k + 1], line.points[*k])).abs() >= TURN_LEAST
            })
            .map(|k| line.along[k])
            .collect();
        line.corners.sort_by(f64::total_cmp);
        line
    }

    /// How far the direction turns from `a` to `b` (radians, to the left more than 0).
    fn turn(a: P2, b: P2) -> f64 {
        dot(left(a), b).atan2(dot(a, b))
    }

    /// Its stretches from corner to corner; itself when it has none.
    pub(super) fn legs(&self) -> Vec<Leg> {
        let Some(first) = self.corners.first() else { return vec![Leg { line: self.clone(), from: 0.0, ends: [None; 2] }] };
        let mut at = self.corners.clone();
        if self.closed {
            at.push(first + self.len);
        } else {
            at.insert(0, 0.0);
            at.push(self.len);
        }
        let mut legs: Vec<Leg> = at.windows(2).map(|w| Leg { line: self.slice(w[0], w[1]), from: w[0], ends: [None; 2] }).collect();
        let n = legs.len();
        for k in 0..if self.closed { n } else { n - 1 } {
            let next = (k + 1) % n;
            let (a, b) = (&legs[k].line, &legs[next].line);
            let c = Corner { turn: Self::turn(a.dirs[a.dirs.len() - 1], b.dirs[0]), id: k as u32 };
            legs[k].ends[1] = Some(c);
            legs[next].ends[0] = Some(c);
        }
        legs
    }

    /// An open line with `by[0]` metres more straight on before its start and `by[1]` past its end; less than 0: so much cut off.
    fn reaching(&self, by: [f64; 2]) -> Line {
        let mut l = self.slice((-by[0]).max(0.0), self.len + by[1].min(0.0));
        let last = l.points.len() - 1;
        if by[0] > 1e-6 {
            l.points.insert(0, add(self.points[0], mul(self.dirs[0], -by[0])));
        }
        if by[1] > 1e-6 {
            let (p, t) = (l.points[l.points.len() - 1], l.dirs[last]);
            l.points.push(add(p, mul(t, by[1])));
        }
        Line::of(l.points, false)
    }

    /// `far`, the corner before `near` on the way to `next`, drawn in where it is so much farther off than `next` that the curve
    /// would swing back over itself (a short step after a long one).
    fn eased(far: P2, near: P2, next: P2) -> P2 {
        const MOST: f64 = 3.0;
        let (way, span) = (dist(far, next), dist(near, next));
        if way <= MOST * span { far } else { add(next, mul(sub(far, next), MOST * span / way)) }
    }

    /// How many points the curve between two corners `span` metres apart is cut into.
    pub(super) fn steps(span: f64) -> usize {
        20.max((span / LINE_STEP).ceil() as usize)
    }

    /// The stretch of it from `from` to `to` metres along, `to` past its length for one that goes on round where a ring closes.
    pub(super) fn slice(&self, from: f64, to: f64) -> Line {
        let round = |s: f64| if self.closed { s.rem_euclid(self.len) } else { s };
        let mut points = vec![self.at(round(from)).0];
        for by in if self.closed { vec![0.0, self.len] } else { vec![0.0] } {
            // (Its points, but none so near an end that the direction there would be a rounding's. A ring's last is its first.)
            let last = self.points.len() - usize::from(self.closed);
            let within = |k: &usize| (from + 0.01..to - 0.01).contains(&(self.along[*k] + by));
            points.extend((0..last).filter(within).map(|k| self.points[k]));
        }
        points.push(self.at(round(to)).0);
        let mut line = Line::of(points, false);
        let within = |c: &f64| (from + 0.01..to - 0.01).contains(c);
        line.corners = self.corners.iter().chain(&self.corners).copied().collect();
        let half = self.corners.len();
        line.corners.iter_mut().skip(half).for_each(|c| *c += self.len);
        if !self.closed {
            line.corners.truncate(half);
        }
        line.corners.retain(within);
        line.corners.iter_mut().for_each(|c| *c -= from);
        line
    }

    fn offset(&self, by: f64) -> Line {
        Line::of(self.points.iter().zip(&self.dirs).map(|(p, t)| add(*p, mul(left(*t), by))).collect(), self.closed)
    }

    /// The piece `s` metres along falls in. `hint`: the last piece asked for, near which the next one nearly always is.
    fn piece(&self, s: f64, hint: &mut usize) -> usize {
        let (at, end) = (&self.along, self.along.len() - 1);
        let mut k = (*hint).min(end - 1);
        for _ in 0..24 {
            if k + 1 < end && at[k + 1] <= s {
                k += 1;
            } else if k > 0 && at[k] > s {
                k -= 1;
            } else {
                *hint = k;
                return k;
            }
        }
        *hint = at.partition_point(|v| *v <= s).clamp(1, end) - 1;
        *hint
    }

    fn point(&self, s: f64, hint: &mut usize) -> P2 {
        let s = s.clamp(0.0, self.len);
        let k = self.piece(s, hint);
        let gap = self.along[k + 1] - self.along[k];
        let q = (s - self.along[k]) / if gap == 0.0 { 1.0 } else { gap };
        let (a, b) = (self.points[k], self.points[k + 1]);
        [a[0] + (b[0] - a[0]) * q, a[1] + (b[1] - a[1]) * q]
    }

    /// The point `s` metres along and the direction there.
    pub(super) fn at(&self, s: f64) -> (P2, P2) {
        let mut hint = 0;
        let p = self.point(s, &mut hint);
        let s = s.clamp(0.0, self.len);
        let gap = self.along[hint + 1] - self.along[hint];
        let q = (s - self.along[hint]) / if gap == 0.0 { 1.0 } else { gap };
        (p, unit(add(mul(self.dirs[hint], 1.0 - q), mul(self.dirs[hint + 1], q))))
    }

    /// Whether the line crosses itself.
    pub(super) fn crosses(&self) -> bool {
        let n = self.points.len() - 1;
        let orient = |a: P2, b: P2, c: P2| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let mut cells: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
        for j in 0..n {
            let (c, d) = (self.points[j], self.points[j + 1]);
            let span = |k: usize| (c[k].min(d[k]) - EPS).floor() as i64..=(c[k].max(d[k]) + EPS).floor() as i64;
            for cell in span(0).flat_map(|x| span(1).map(move |y| (x, y))) {
                let here = cells.entry(cell).or_default();
                for &i in here.iter().filter(|i| **i + 2 <= j && !(self.closed && **i == 0 && j == n - 1)) {
                    let (a, b) = (self.points[i], self.points[i + 1]);
                    if orient(a, b, c) * orient(a, b, d) < -1e-12 && orient(c, d, a) * orient(c, d, b) < -1e-12 {
                        return true;
                    }
                }
                here.push(j);
            }
        }
        false
    }
}

/// A stone's front along a line: from `s` to `e`, a straight chord `w` wide from `a` to `b`.
#[derive(Clone, Copy)]
struct Chord {
    s: f64,
    e: f64,
    w: f64,
    a: P2,
    b: P2,
    t: P2,
    sag: f64,
}

/// The chord `w` wide that starts `s` along `l`; None past `end`, or where the line bends away from it by more than 2.5 cm.
fn chord(l: &Line, s: f64, w: f64, end: f64, hint: &mut usize) -> Option<Chord> {
    let a = l.point(s, hint);
    let (mut lo, mut hi) = (s + w * 0.999_999, end.min(s + w * 1.22 + 0.002));
    let mut near = *hint;
    if hi < lo - EPS || dist(a, l.point(hi, &mut near)) < w - 1e-7 {
        return None;
    }
    for _ in 0..15 {
        let m = (lo + hi) / 2.0;
        if dist(a, l.point(m, &mut near)) < w {
            lo = m;
        } else {
            hi = m;
        }
    }
    let e = (hi + lo) / 2.0;
    let b = l.point(e, &mut near);
    let t = unit(sub(b, a));
    let sag = dist(l.point((s + e) / 2.0, &mut near), mul(add(a, b), 0.5));
    (sag <= 0.025).then_some(Chord { s, e, w, a, b, t, sag })
}

/// What a joint at `s` costs for how close it is to one of `avoid` (sorted): joints one above another run a crack up the wall.
fn joint_cost(s: f64, avoid: &[f64]) -> f64 {
    let k = avoid.partition_point(|q| *q < s);
    let over = avoid.get(k).map_or(1.0, |q| q - s);
    let under = k.checked_sub(1).map_or(1.0, |k| s - avoid[k]);
    let near = over.min(under).min(1.0);
    if near < 0.065 { (0.065 - near) * 38.0 } else { 0.0 }
}

/// Stones of `widths` laid from `start` to `end` along `l` with even joints, no two like stones side by side and no joint near one
/// of `avoid`: the cheapest way to fill the length exactly, by a search over where each joint falls (8 mm apart). None: none does.
fn course(l: &Line, start: f64, end: f64, seed: &str, widths: &[f64], avoid: &[f64]) -> Option<Vec<Chord>> {
    struct Step {
        s: f64,
        cost: f64,
        from: usize,
        stone: Option<Chord>,
    }
    const APART: f64 = 0.008;
    let joint = 0.005 + LOOSE * 0.000_075;
    let pad = 0.5 * joint;
    if end - start < widths[0] + 2.0 * pad - 0.02 {
        return None;
    }
    let gaps: Vec<f64> =
        [0.002, 0.004, 0.006, 0.008, 0.010, 0.012, 0.016, 0.020].into_iter().filter(|g| *g <= 0.011 + LOOSE * 0.0001).collect();
    let mut avoid = avoid.to_vec();
    avoid.sort_by(f64::total_cmp);
    let base = Key::of(seed).and("|");
    let names: Vec<String> = widths.iter().map(|w| format!("|{w}")).collect();
    let n = ((end - start) / APART).ceil() as usize + 3;
    let mut steps: Vec<Option<Step>> = (0..n).map(|_| None).collect();
    steps[0] = Some(Step { s: start + pad, cost: 0.0, from: 0, stone: None });
    let mut best: Option<(f64, usize, Chord)> = None;
    let mut hint = 0;
    for i in 0..n {
        let Some((s, cost, last)) = steps[i].as_ref().map(|p| (p.s, p.cost, p.stone.map_or(0.0, |c| c.w))) else { continue };
        let here = key!(base, "{i}");
        for (w, name) in widths.iter().copied().zip(&names) {
            let Some(c) = chord(l, s, w, end, &mut hint) else { continue };
            let rest = end - c.e;
            let own = 0.15
                + ((w - 0.30) / 0.22) * ((w - 0.30) / 0.22) * 0.16
                + if w < 0.15 { 1.5 } else { 0.0 }
                + if w == last { 0.30 } else { 0.0 }
                + here.and(name).random() * 0.40
                + joint_cost(c.e, &avoid)
                + c.sag * 2.0;
            if (0.001..=0.010 + LOOSE * 0.000_07).contains(&rest) {
                let score = cost + own + (rest - pad).abs() * 70.0;
                if best.as_ref().is_none_or(|b| score < b.0) {
                    best = Some((score, i, c));
                }
            }
            for g in &gaps {
                let next = c.e + g;
                if next + widths[0] + 0.002 > end + EPS {
                    continue;
                }
                let k = ((next - start - pad) / APART + 0.5).floor() as usize;
                if k <= i || k >= n {
                    continue;
                }
                let score = cost + own + (g - joint).abs() * 30.0;
                if steps[k].as_ref().is_none_or(|p| score < p.cost) {
                    steps[k] = Some(Step { s: next, cost: score, from: i, stone: Some(c) });
                }
            }
        }
    }
    let (_, mut k, last) = best?;
    let mut out = vec![last];
    while let Some(Step { from, stone: Some(c), .. }) = &steps[k] {
        out.push(*c);
        k = *from;
    }
    out.reverse();
    Some(out)
}

/// [`course`] from `start` to `end`, or as much of it as one fills: up to 2 cm less at each end.
fn course_within(l: &Line, [start, end]: [f64; 2], seed: &str, widths: &[f64], avoid: &[f64]) -> Option<Vec<Chord>> {
    (0..=5).map(|k| f64::from(k) * 0.004).find_map(|less| course(l, start + less, end - less, seed, widths, avoid))
}

/// What a stone is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    /// In a face, one course high.
    Face,
    /// In a face, standing through both courses of its band.
    Tall,
    /// Closing an open wall's end.
    Head,
    /// On top, across the whole wall.
    Cap,
}

/// How a face stone is split into smaller ones inside its own outline.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Split {
    One,
    /// Two, one on the other.
    Layers,
    /// Two, side by side.
    Sides,
    /// A tall one beside two.
    Three,
}

/// A stone as laid, in the wall's own metres: heights from its foot.
#[derive(Clone, Debug)]
pub(super) struct Stone {
    /// Its front edge, `w` long, from `a` to `b`, along `t`; `inward` points into the wall.
    pub(super) a: P2,
    pub(super) b: P2,
    pub(super) t: P2,
    pub(super) inward: P2,
    pub(super) w: f64,
    pub(super) depth: f64,
    pub(super) z0: f64,
    pub(super) z1: f64,
    /// How much wider its back (and a cap's front) is than `w`, each side.
    pub(super) taper: f64,
    pub(super) front: f64,
    /// How far it is set in or out of the face.
    pub(super) nudge: f64,
    pub(super) kind: Kind,
    pub(super) split: Split,
    pub(super) variant: u32,
}

impl Stone {
    fn new(c: &Chord, side: f64, [z0, z1]: [f64; 2], middle: f64, id: &str, kind: Kind, depth: f64) -> Stone {
        let inward = mul(left(c.t), -side);
        let shift = mul(inward, LEAN * ((z0 + z1) / 2.0 - middle));
        let variant = (Key::of(id).and("v").random() * 8.0).floor() as u32;
        Stone {
            a: add(c.a, shift),
            b: add(c.b, shift),
            t: c.t,
            inward,
            w: c.w,
            depth,
            z0,
            z1,
            taper: 0.0,
            front: 0.0,
            nudge: 0.0,
            kind,
            split: Split::One,
            variant,
        }
    }

    pub(super) fn middle(&self) -> P2 {
        mul(add(self.a, self.b), 0.5)
    }

    /// Its outline from above at height `z`: front left, front right, back right, back left.
    fn outline(&self, z: f64) -> [P2; 4] {
        let leans = matches!(self.kind, Kind::Face | Kind::Tall);
        let into = if leans { LEAN * (z - (self.z0 + self.z1) / 2.0) + self.nudge } else { 0.0 };
        let front = if self.kind == Kind::Cap { self.front } else { 0.0 };
        let inset = 0.004_f64.min(self.w * 0.035);
        let a = add(self.a, mul(self.inward, into));
        let b = add(self.b, mul(self.inward, into));
        let f = inset - front * (1.0 - 2.0 * inset / self.w);
        let k = inset - self.taper * (1.0 - 2.0 * inset / self.w);
        let deep = mul(self.inward, self.depth);
        [add(a, mul(self.t, f)), add(b, mul(self.t, -f)), add(add(b, mul(self.t, -k)), deep), add(add(a, mul(self.t, k)), deep)]
    }

    fn corners(&self) -> [[f64; 3]; 8] {
        let (lo, hi) = (self.outline(self.z0), self.outline(self.z1));
        std::array::from_fn(|i| {
            let (p, z) = if i < 4 { (lo[i], self.z0) } else { (hi[i - 4], self.z1) };
            [p[0], p[1], z]
        })
    }
}

/// Whether two outlines overlap (by more than a micron along every edge's normal).
fn overlap(a: &[P2; 4], b: &[P2; 4]) -> bool {
    let span = |p: &[P2; 4], n: P2| p.iter().map(|x| dot(*x, n)).fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    ![a, b].into_iter().any(|p| {
        (0..4).any(|i| {
            let n = unit(left(sub(p[(i + 1) % 4], p[i])));
            let (x, y) = (span(a, n), span(b, n));
            x.1.min(y.1) - x.0.max(y.0) < 1e-6
        })
    })
}

/// [`overlap`] of two stones at either end of the heights they share, `slack` in from each.
fn clash(a: &Stone, b: &Stone, slack: f64) -> bool {
    let (lo, hi) = (a.z0.max(b.z0) + slack, a.z1.min(b.z1) - slack);
    lo < hi && (overlap(&a.outline(lo), &b.outline(lo)) || overlap(&a.outline(hi), &b.outline(hi)))
}

/// Whether two stones' solids overlap: no plane along a face of either, or along an edge of each, parts them.
fn solids_overlap(a: &[[f64; 3]; 8], b: &[[f64; 3]; 8]) -> bool {
    const FACES: [[usize; 3]; 6] = [[0, 3, 2], [4, 5, 6], [0, 1, 5], [1, 2, 6], [2, 3, 7], [3, 0, 4]];
    const EDGES: [[usize; 2]; 12] = [[0, 1], [1, 2], [2, 3], [3, 0], [4, 5], [5, 6], [6, 7], [7, 4], [0, 4], [1, 5], [2, 6], [3, 7]];
    let less = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let parts = |n: [f64; 3]| {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len < 1e-10 {
            return false;
        }
        let n = n.map(|v| v / len);
        let span = |p: &[[f64; 3]; 8]| {
            p.iter().map(|v| v[0] * n[0] + v[1] * n[1] + v[2] * n[2]).fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
        };
        let (x, y) = (span(a), span(b));
        x.1.min(y.1) - x.0.max(y.0) < 1e-6
    };
    !([a, b].into_iter().any(|v| FACES.iter().any(|f| parts(cross(less(v[f[1]], v[f[0]]), less(v[f[2]], v[f[0]])))))
        || EDGES.iter().any(|e| EDGES.iter().any(|f| parts(cross(less(a[e[1]], a[e[0]]), less(b[f[1]], b[f[0]]))))))
}

/// How many pairs of `stones` overlap.
fn overlaps<'a>(stones: impl Iterator<Item = &'a Stone>) -> usize {
    const CELL: f64 = 0.35;
    let mut cells: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    let mut solids: Vec<[[f64; 3]; 8]> = Vec::new();
    let mut pairs = 0;
    for s in stones {
        let v = s.corners();
        let span = |k: usize| {
            let (lo, hi) = v.iter().map(|p| p[k]).fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
            (lo / CELL).floor() as i64..=(hi / CELL).floor() as i64
        };
        let mut near = std::collections::BTreeSet::new();
        for cell in span(0).flat_map(|x| span(1).map(move |y| (x, y))) {
            let here = cells.entry(cell).or_default();
            near.extend(here.iter().copied());
            here.push(solids.len());
        }
        pairs += near
            .into_iter()
            .filter(|k| {
                let q = &solids[*k];
                v[7][2].min(q[7][2]) - v[0][2].max(q[0][2]) >= 1e-6 && solids_overlap(&v, q)
            })
            .count();
        solids.push(v);
    }
    pairs
}

/// Why a line can't be built along.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Refusal {
    Short,
    Crosses,
    Bend,
    Joints,
    Sharp,
    Corner,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refusal::Short => "it is under 1.2 m long",
            Refusal::Crosses => "it crosses itself",
            Refusal::Bend => "a bend is too tight for its thickness: spread its points out",
            Refusal::Joints => "no run of stones fills it",
            Refusal::Sharp => "a corner is too sharp: open it out to 60 degrees or more",
            Refusal::Corner => "a corner is too near the next one, a gate or the wall's end: move them apart",
        })
    }
}

/// Why nothing can be built along `line`, as far as that shows without laying it.
pub(super) fn refusal(line: &Line) -> Option<Refusal> {
    if line.len < 1.2 {
        return Some(Refusal::Short);
    }
    if line.crosses() {
        return Some(Refusal::Crosses);
    }
    // (The widest a face lies from the middle: the others fold only if this one does.)
    // (Bent tighter than that, the face runs backwards there; a hairpin's faces can change places without crossing.)
    let folds = |line: &Line, face: &Line| {
        let runs = |l: &Line, k: usize| sub(l.points[k + 1], l.points[k]);
        face.crosses() || (0..face.points.len() - 1).any(|k| dot(runs(face, k), runs(line, k)) < 0.0)
    };
    line.legs().iter().find_map(|leg| {
        let ends = || leg.ends.iter().flatten();
        if ends().any(|c| c.turn.abs() > TURN_MOST) {
            Some(Refusal::Sharp)
        } else if ends().next().is_some() && leg.line.len - ends().map(|c| c.reach(FOOT_THICK / 2.0).abs()).sum::<f64>() < LEG_LEAST {
            Some(Refusal::Corner)
        } else {
            [1.0, -1.0].iter().any(|s| folds(&leg.line, &leg.line.offset(s * FOOT_THICK / 2.0))).then_some(Refusal::Bend)
        }
    })
}

/// The stones of a wall without corners along `line`, or why there are none.
#[cfg(test)]
pub(super) fn lay(line: &Line, seed: u32, pointed: bool) -> Result<Vec<Stone>, Refusal> {
    refusal(line).map_or_else(|| lay_leg(line, [None; 2], seed, seed, pointed), Err)
}

/// The stones of one leg of a line that nothing refuses, up to its corners' stones, which are chosen by `quoins`. Four ways are
/// tried (`seed` and the three after it) and the one with the fewest stones overlapping kept.
pub(super) fn lay_leg(line: &Line, ends: [Option<Corner>; 2], seed: u32, quoins: u32, pointed: bool) -> Result<Vec<Stone>, Refusal> {
    let mut best: Option<((usize, usize), Vec<Stone>)> = None;
    for k in 0..4 {
        let (stones, short) = lay_once(line, ends, seed, seed.wrapping_add(k), quoins, pointed)?;
        let clashes = overlaps(stones.iter().filter(|s| s.kind != Kind::Cap)) + overlaps(stones.iter().filter(|s| s.kind == Kind::Cap));
        let score = (short + usize::from(clashes > 0), clashes);
        if best.as_ref().is_none_or(|b| score < b.0) {
            best = Some((score, stones));
        }
        if score == (0, 0) {
            break;
        }
    }
    Ok(best.expect("four tries").1)
}

/// One try at [`lay`], its courses fitted by `fit`, and how many of its end stones were left out.
fn lay_once(
    line: &Line,
    ends: [Option<Corner>; 2],
    seed: u32,
    fit: u32,
    quoins: u32,
    pointed: bool,
) -> Result<(Vec<Stone>, usize), Refusal> {
    let cornered = ends.iter().any(Option::is_some);
    let mut stones: Vec<Stone> = Vec::new();
    let mut foot = 0.0;
    // Each side's joints in the course below, as shares of its length.
    let mut below: [Vec<f64>; 2] = Default::default();
    for (band, [h0, h1]) in BANDS.into_iter().enumerate() {
        let middle = foot + (h0 + h1) / 2.0;
        for (side, below) in [1.0, -1.0].into_iter().zip(&mut below) {
            let by = side * (FOOT_THICK / 2.0 - LEAN * middle);
            let mut face = line.offset(by);
            if face.crosses() {
                return Err(Refusal::Bend);
            }
            if cornered {
                face = face.reaching(ends.map(|c| c.map_or(0.0, |c| c.reach(by))));
            }
            // Where each course starts and stops: on a corner's outer face it leaves room for the cornerstone.
            let arm =
                |end: usize, row: usize| ends[end].filter(|c| c.reach(by) > 0.0).map_or(0.0, |c| c.arms(quoins, 2 * band + row)[1 - end]);
            let [low, high] = [0, 1].map(|row| [arm(0, row), face.len - arm(1, row)]);
            let key = format!("{side}|{band}");
            let prior: Vec<f64> = below.iter().map(|x| x * face.len).collect();
            let first = course_within(&face, low, &format!("{fit}|{key}"), &WIDTHS, &prior).ok_or(Refusal::Joints)?;
            let joints: Vec<f64> = first.iter().map(|c| c.e).collect();
            // A few wide stones stand through both courses.
            let wide: Vec<usize> = (0..first.len())
                .filter(|i| {
                    first[*i].w >= 0.36
                        && band < 4
                        && *i > 1
                        && *i + 2 < first.len()
                        && (!cornered || (first[*i].s > high[0] + 0.12 && first[*i].e < high[1] - 0.12))
                        && key!(Key::of(""), "{seed}|anchor|{key}|{i}").random() < 0.25
                })
                .collect();
            let mut tall: Vec<usize> =
                (0..wide.len()).filter(|k| *k == 0 || first[wide[*k]].s - first[wide[k - 1]].e > 0.45).map(|k| wide[k]).collect();
            // The upper course between them; a tall stone no course fits beside is taken out again.
            let mut done: std::collections::HashMap<(usize, u64, u64), Option<Vec<Chord>>> = std::collections::HashMap::new();
            let upper = loop {
                let mut bounds = vec![high[0]];
                bounds.extend(tall.iter().flat_map(|i| [first[*i].s, first[*i].e]));
                bounds.push(high[1]);
                let runs: Option<Vec<Vec<Chord>>> = bounds
                    .chunks(2)
                    .enumerate()
                    .filter(|(_, r)| r[1] - r[0] >= 0.035)
                    .map(|(k, r)| {
                        done.entry((k, r[0].to_bits(), r[1].to_bits()))
                            .or_insert_with(|| course(&face, r[0], r[1], &format!("{fit}|upper|{key}|{}", 2 * k), &WIDTHS, &joints))
                            .clone()
                    })
                    .collect();
                match runs {
                    Some(r) => break r.concat(),
                    None => match tall.pop() {
                        Some(_) => {}
                        None => {
                            break course_within(&face, high, &format!("{fit}|upper|{key}|0"), &WIDTHS, &joints).ok_or(Refusal::Joints)?;
                        }
                    },
                }
            };
            let ids = |row: usize, i: usize| format!("{seed}|{key}|{row}|{i}");
            let mut laid: Vec<(Stone, String)> = Vec::new();
            for (i, c) in first.iter().enumerate() {
                let up = tall.contains(&i);
                let (kind, top) = if up { (Kind::Tall, foot + h0 + h1) } else { (Kind::Face, foot + h0) };
                let id = ids(0, i);
                laid.push((Stone::new(c, side, [foot, top], middle, &id, kind, FACE_DEEP), id));
            }
            let lower = laid.len();
            for (i, c) in upper.iter().enumerate() {
                let id = ids(1, i);
                laid.push((Stone::new(c, side, [foot + h0, foot + h0 + h1], middle, &id, Kind::Face, FACE_DEEP), id));
            }
            // The two courses, each from end to end, the tall ones in both.
            let start = |k: usize| if k < lower { first[k].s } else { upper[k - lower].s };
            let mut top_row: Vec<usize> = (lower..laid.len()).chain(tall.iter().copied()).collect();
            top_row.sort_by(|a, b| start(*a).total_cmp(&start(*b)));
            let rows = [(0..lower).collect::<Vec<usize>>(), top_row];
            let mut near: Vec<Vec<(usize, usize)>> = vec![Vec::new(); laid.len()];
            for row in &rows {
                let round = (line.closed && row.len() > 1).then(|| (row[row.len() - 1], row[0]));
                for (a, b) in row.windows(2).map(|w| (w[0], w[1])).chain(round) {
                    near[a].push((a, b));
                    near[b].push((a, b));
                }
            }
            for (s, id) in &mut laid {
                s.nudge = key!(Key::of(id), "depth").jitter(0.001 + LOOSE * 0.000_04);
            }
            for _ in 0..3 {
                for m in 0..laid.len() {
                    let half = laid[m].0.w / 2.0;
                    let mut best: Option<(f64, f64)> = None;
                    for v in TAPERS.into_iter().filter(|v| half + v > 0.028) {
                        laid[m].0.taper = v;
                        let fail = near[m].iter().filter(|(a, b)| clash(&laid[*a].0, &laid[*b].0, 0.0001)).count();
                        let score = fail as f64 * 1000.0 + v.abs() * 10.0;
                        if best.is_none_or(|b| score < b.1) {
                            best = Some((v, score));
                        }
                    }
                    laid[m].0.taper = best.map_or(0.0, |b| b.0);
                }
            }
            *below = rows[1].iter().map(|k| if *k < lower { first[*k].e } else { upper[*k - lower].e } / face.len).collect();
            for (mut s, id) in laid {
                let chance = |of: &str| Key::of(&id).and(of).random();
                s.split = if s.kind == Kind::Tall && chance("cluster") < 0.42 {
                    Split::Three
                } else if s.w >= 0.27 && s.z1 - s.z0 >= 0.15 && chance("split") < 0.33 {
                    Split::Layers
                } else if s.w >= 0.36 && chance("cluster") < 0.30 {
                    Split::Sides
                } else {
                    Split::One
                };
                stones.push(s);
            }
        }
        foot += h0 + h1;
    }
    let mut short = 0;
    if !line.closed {
        short += heads(line, ends.map(|c| c.is_none()), seed, fit, &mut stones);
    }
    stones.extend(caps(line, ends, seed, fit, pointed).ok_or(Refusal::Joints)?);
    Ok((stones, short))
}

/// The stones that close an open wall's ends (those of the two that are `free`), added to `stones`; how many didn't fit.
fn heads(line: &Line, free: [bool; 2], seed: u32, fit: u32, stones: &mut Vec<Stone>) -> usize {
    let mut short = 0;
    let last = line.points.len() - 1;
    for (end, p, axis) in [(0, line.points[0], line.dirs[0]), (1, line.points[last], mul(line.dirs[last], -1.0))] {
        if !free[end] {
            continue;
        }
        let across = left(axis);
        let mut z0 = 0.0;
        for h in BANDS.into_iter().flatten() {
            let z1 = z0 + h;
            let half = FOOT_THICK / 2.0 - LEAN * z1 - FACE_DEEP - 0.008;
            let span = 2.0 * half;
            if span > 0.065 {
                let a = add(add(p, mul(axis, -0.026)), mul(across, -half));
                let l = Line::of(vec![a, add(a, mul(across, span))], false);
                let row = [0.0, 0.006, 0.012, 0.018]
                    .into_iter()
                    .find_map(|trim| course(&l, trim / 2.0, l.len - trim / 2.0, &format!("{fit}|head|{end}|{z0}"), &HEAD_WIDTHS, &[]));
                short += usize::from(row.is_none());
                for (i, c) in row.unwrap_or_default().iter().enumerate() {
                    let id = format!("{seed}|headvar|{end}|{z0}|{i}");
                    let s = Stone {
                        inward: axis,
                        nudge: 0.0,
                        variant: (Key::of(&id).random() * 8.0).floor() as u32,
                        a: c.a,
                        b: c.b,
                        ..Stone::new(c, 0.0, [z0, z1], (z0 + z1) / 2.0, &id, Kind::Head, HEAD_DEEP)
                    };
                    let clear = |q: &Stone| dist(s.middle(), q.middle()) > 0.8 || !clash(&s, q, 0.0002);
                    if stones.iter().all(clear) {
                        stones.push(s);
                    } else {
                        short += 1;
                    }
                }
            }
            z0 = z1;
        }
    }
    short
}

/// The coping: stones on edge across the whole wall, along its middle, up to its corners' own.
fn caps(line: &Line, ends: [Option<Corner>; 2], seed: u32, fit: u32, pointed: bool) -> Option<Vec<Stone>> {
    let widths: &[f64] = if pointed { &POINTED_WIDTHS } else { &CAP_WIDTHS };
    let room = ends.map(|c| c.map_or(0.0, Corner::cap));
    let row = course_within(line, [room[0], line.len - room[1]], &format!("{fit}|cap"), widths, &[])?;
    let mut caps: Vec<Stone> = row
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut s = Stone::new(c, -1.0, [BED, CROWN], BED, &format!("{seed}|cap|{i}"), Kind::Cap, BED_THICK);
            s.a = add(c.a, mul(left(c.t), -BED_THICK / 2.0));
            s.b = add(c.b, mul(left(c.t), -BED_THICK / 2.0));
            if i == 0 {
                s.variant = 0;
            }
            s
        })
        .collect();
    // Each one's front and back widened or narrowed towards an even joint with its neighbours, and never into them.
    let n = caps.len();
    let mut links: Vec<(usize, usize)> = (1..n).map(|k| (k - 1, k)).collect();
    if line.closed && n > 1 {
        links.push((n - 1, 0));
    }
    let mut near: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (a, b) in links {
        near[a].push((a, b));
        near[b].push((a, b));
    }
    for _ in 0..5 {
        for m in 0..n {
            let valid: Vec<f64> = TAPERS.into_iter().filter(|v| caps[m].w / 2.0 + v > 0.024).collect();
            let mut best: Option<(f64, f64, f64)> = None;
            for f in valid.iter().copied() {
                for v in valid.iter().copied() {
                    (caps[m].front, caps[m].taper) = (f, v);
                    let (mut fail, mut cost) = (0.0, 0.0);
                    for (a, b) in &near[m] {
                        let (p, q) = (caps[*a].outline(BED + 0.01), caps[*b].outline(BED + 0.01));
                        if overlap(&p, &q) {
                            fail += 1.0;
                        }
                        for g in [dist(p[1], q[0]), dist(p[2], q[3])] {
                            cost += (g - 0.013).abs() * 32.0 + (g - 0.024).max(0.0) * 65.0;
                        }
                    }
                    let score = fail * 1000.0 + cost + (v + f).abs() * 3.0 + (v.abs() + f.abs());
                    if best.is_none_or(|b| score < b.2) {
                        best = Some((f, v, score));
                    }
                }
            }
            (caps[m].front, caps[m].taper) = best.map_or((0.0, 0.0), |b| (b.0, b.1));
        }
    }
    Some(caps)
}

/// What a point at height `z` of the original's fixed profile stands at: pointed caps are taller, their bed that much lower.
pub(super) fn profile(z: f64, pointed: bool) -> f64 {
    const TALLER: f64 = 0.105;
    const FROM: f64 = BED - 0.40;
    if !pointed || z <= FROM || z >= CROWN {
        z
    } else if z <= BED {
        z - TALLER * (z - FROM) / (BED - FROM)
    } else {
        z - TALLER * (CROWN - z) / (CROWN - BED)
    }
}

/// Between `a` and `b`, for the stones' shapes.
pub(super) fn between(a: f64, b: f64, t: f64) -> f64 {
    mix(a, b, t)
}
