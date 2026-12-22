// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A rough field wall, as in the Yorkshire Dales: weathered stones as they came out of the ground, fitted into each other without
//! courses, with loose rocks along an uneven top. Its face is one band round the wall, cut into the cells nearest to scattered
//! points (a Voronoi diagram): each cell is a stone, its corners worn
//! round and its front domed, pushed in or out.

use std::fmt::Write as _;

use super::corner::miter;
use super::fit::{Key, Leg, Line, P2, add as plus, between, key, left, mul};
use super::wear::Wear;
use super::{Tri, across};

type P3 = [f64; 3];

/// A stone's usual length (m), and the height of the lowest row of points; each row above is lower by `HIGHER`.
const LONG: f64 = 0.36;
const ROW: f64 = 0.26;
const HIGHER: f64 = 0.95;
/// The lowest stones' foot (m), in the ground.
const FOOT: f64 = -0.35;
/// How far (m) the wall's faces are from its middle at the ground, and how much nearer a metre up.
const HALF: f64 = 0.33;
const LEAN: f64 = 0.07;
/// How far (m) behind the faces the dark core is.
const INSIDE: f64 = 0.15;
/// How much of the height (m) the loose rocks on top make up.
const TOP: f64 = 0.20;
/// The length (m) of the face round an end.
const END: f64 = std::f64::consts::PI * HALF;
/// How far apart (m) the core is cut along the wall.
const STEP: f64 = 0.5;

/// How far (m) from the middle of the turn a wall's face goes round an outer corner: tighter than round an end.
const ROUND: f64 = 0.17;

/// How far (m) a wall's face is from its middle, `up` metres over the ground.
pub(super) fn face_at(up: f64) -> f64 {
    HALF - LEAN * up
}

/// A wall's face: a band `long` metres round, up both sides, that meets itself.
struct Band<'a> {
    line: &'a Line,
    /// Its pieces, each with how far round it starts.
    pieces: Vec<(f64, Piece<'a>)>,
    long: f64,
}

/// A piece of a band.
enum Piece<'a> {
    /// Beside a leg: from `start` metres along it, `way` along (1) or back (-1), on its right or its left. Past the leg's ends it
    /// runs straight on.
    Beside { leg: &'a Leg, start: f64, way: f64 },
    /// Round a corner or an end, `s` metres along the wall: about `at`, from looking `out`, `radius` metres from the face.
    Turn { s: f64, at: P2, out: P2, radius: f64 },
}

impl<'a> Band<'a> {
    /// The bands of the wall along `line`, `legs` its legs: a ring has an outer and an inner one, an open wall one round both ends.
    fn of(line: &'a Line, legs: &'a [Leg]) -> Vec<Band<'a>> {
        let mut sides: Vec<Vec<(f64, Piece<'a>)>> = Vec::new();
        for way in [1.0, -1.0] {
            let mut pieces = Vec::new();
            for k in 0..legs.len() {
                let leg = &legs[if way > 0.0 { k } else { legs.len() - 1 - k }];
                // How far along it this side of it starts and stops: at an end short of it, at an outer corner a little past it.
                let reach = |end: usize| match leg.ends[end] {
                    None if line.closed => 0.0,
                    None => -HALF,
                    Some(c) if c.reach(-way) > 0.0 => c.reach(-way * (HALF - ROUND)),
                    Some(c) => c.reach(-way * HALF),
                };
                let span = [-reach(0), leg.line.len + reach(1)];
                let (first, last) = if way > 0.0 { (0, 1) } else { (1, 0) };
                pieces.push((span[1] - span[0], Piece::Beside { leg, start: span[first], way }));
                // (An end is turned round about a point short of it, as it runs there.)
                let short = if leg.ends[last].is_none() && !line.closed { HALF } else { 0.0 };
                let on = if last == 1 { leg.line.len - short } else { short };
                let ((p, t), s) = (leg.line.at(on), leg.from + on);
                let out = mul(left(t), -way);
                match leg.ends[last] {
                    None if !line.closed => {
                        pieces.push((END, Piece::Turn { s, at: p, out, radius: HALF }));
                    }
                    Some(c) if c.reach(-way) > 0.0 => {
                        let at = plus(p, miter(t, c, last, -way * (HALF - ROUND)));
                        pieces.push((c.turn.abs() * ROUND, Piece::Turn { s, at, out, radius: ROUND }));
                    }
                    _ => {}
                }
            }
            sides.push(pieces);
        }
        if !line.closed {
            let back = sides.pop().unwrap_or_default();
            sides[0].extend(back);
        }
        let band = |pieces: Vec<(f64, Piece<'a>)>| {
            let mut long = 0.0;
            let mut start = |by: f64| {
                long += by;
                long - by
            };
            let pieces = pieces.into_iter().map(|(by, p)| (start(by), p)).collect();
            Band { line, pieces, long }
        };
        sides.into_iter().map(band).collect()
    }

    /// How far round the core behind it is cut: evenly, and in a wall with corners where each piece starts too.
    fn cuts(&self) -> Vec<f64> {
        let even = |from: f64, to: f64| {
            let n = ((to - from) / STEP).ceil().max(1.0) as usize;
            (0..n).map(move |k| from + (to - from) * k as f64 / n as f64)
        };
        let mut out: Vec<f64> = if self.line.corners.is_empty() {
            even(0.0, self.long).collect()
        } else {
            let ends = self.pieces.iter().skip(1).map(|(from, _)| *from).chain([self.long]);
            self.pieces.iter().zip(ends).flat_map(|((from, _), to)| even(*from, to)).collect()
        };
        out.push(self.long);
        out
    }

    /// The middle of the inner corner that `u`, where a piece starts or stops, is at; None for any other place.
    fn fold(&self, u: f64) -> Option<P2> {
        let n = self.pieces.len();
        let k = self.pieces.iter().position(|(from, _)| (from - u).abs() < 1e-6).or((u > self.long - 1e-6).then_some(0))?;
        match (&self.pieces[(k + n - 1) % n].1, &self.pieces[k].1) {
            (Piece::Beside { .. }, Piece::Beside { leg, way, .. }) if !self.line.corners.is_empty() => {
                Some(leg.line.at(if *way > 0.0 { 0.0 } else { leg.line.len }).0)
            }
            _ => None,
        }
    }

    /// The place `u` along the band: how far along the wall's middle, a point [`HALF`] metres in from the face at the ground, and the
    /// direction outwards there.
    fn at(&self, u: f64) -> (f64, P2, P2) {
        let u = u.rem_euclid(self.long);
        let (from, piece) = &self.pieces[self.pieces.partition_point(|(from, _)| *from <= u).max(1) - 1];
        match piece {
            Piece::Beside { leg, start, way } => {
                let s = start + way * (u - from);
                let on = s.clamp(0.0, leg.line.len);
                let (p, t) = leg.line.at(on);
                (leg.from + on, plus(p, mul(t, s - on)), mul(left(t), -way))
            }
            Piece::Turn { s, at, out, radius } => {
                let (sin, cos) = ((u - from) / radius).sin_cos();
                let d = [out[0] * cos - out[1] * sin, out[0] * sin + out[1] * cos];
                (*s, plus(*at, mul(d, radius - HALF)), d)
            }
        }
    }
}

/// A corner of a stone: its place, where that is on its texture (m) and the direction its surface looks in.
type Corner = (P3, P2, P3);

/// The middle of `ring`'s corners.
fn middle(ring: &[P2]) -> P2 {
    [0, 1].map(|j| ring.iter().map(|p| p[j]).sum::<f64>() / ring.len() as f64)
}

/// A number from -1 to 1 that changes smoothly along the wall, about every `every` metres.
fn wave(line: &Line, id: Key, every: f64, s: f64) -> f64 {
    let n = (line.len / every).round().max(2.0);
    let x = (s / line.len * n).clamp(0.0, n);
    let knot = |k: f64| key!(id, "{}", if line.closed { k % n } else { k }).jitter(1.0);
    let t = x.fract();
    between(knot(x.floor()), knot(x.floor() + 1.0), t * t * (3.0 - 2.0 * t))
}

/// Adds the stones of a wall `height` metres high along `line`: `add` gets how far along each is, a number from 0 to 1 to pick
/// its look by (None: the core) and its triangles. `ground` is the ground's height under a point of its middle; `held` says whether a
/// loose rock there, so high over the ground, would lie in a wall it joins; `loose` gets those rocks' triangles, as `add` the rest.
pub(super) fn build(
    line: &Line,
    height: f64,
    seed: u32,
    wear: &Wear,
    ground: &dyn Fn(P2) -> Option<f64>,
    held: &dyn Fn(P2, f64) -> bool,
    add: &mut dyn FnMut(f64, Option<f64>, Tri),
    loose: &mut dyn FnMut(f64, f64, Tri),
) {
    let legs = line.legs();
    let id = key!(Key::of("rough|"), "{seed}|");
    // Where the face stops and the loose rocks begin: up and down, with a slump here and there.
    let top = |s: f64| {
        let slump = (wave(line, id.and("slump"), 5.0, s) - 0.35).max(0.0) * 0.35 * height;
        height - TOP + 0.07 * wave(line, id.and("top"), 1.1, s) - slump.min(0.28 * height).max(wear.drop(s))
    };
    for (k, band) in Band::of(line, &legs).iter().enumerate() {
        face(band, key!(id, "face{k}|"), &top, ground, add);
    }
    rocks(line, &legs, id, &top, wear, ground, held, loose);
    wear.rubble(line, 8, &|s| top(s) - 0.04, ground, held, loose);
}

/// A flat triangle, its texture laid on from the side it faces most, `from` there.
fn flat(p: [P3; 3], from: P2) -> Tri {
    let n = across(p);
    let [x, y, z] = n.map(f64::abs);
    let on = |c: P3| {
        if z >= x.max(y) {
            [c[0], c[1]]
        } else if x > y {
            [c[1], c[2]]
        } else {
            [c[0], c[2]]
        }
    };
    (p, p.map(|c| [0, 1].map(|k| on(c)[k] + from[k])), [n; 3])
}

fn face(
    band: &Band<'_>,
    id: Key,
    top: &dyn Fn(f64) -> f64,
    ground: &dyn Fn(P2) -> Option<f64>,
    add: &mut dyn FnMut(f64, Option<f64>, Tri),
) {
    // The point `u` round, `z` over the ground and `out` metres out of the face.
    let place = |[u, z, out]: P3| -> Option<P3> {
        let (_, p, d) = band.at(u);
        let r = HALF - LEAN * z + out;
        Some([p[0] + d[0] * r, p[1] + d[1] * r, ground(p)? + z])
    };
    // Points are scattered on a grid of `n` columns and as many rows as reach the top; `up` is a row's height.
    let n = (band.long / LONG).round().max(4.0) as i64;
    let wide = band.long / n as f64;
    let up = |g: f64| FOOT + ROW * (1.0 - HIGHER.powf(g)) / (1.0 - HIGHER);
    let rows = (0..40).take_while(|k| up(f64::from(*k)) < 2.2).count() as i64;
    let point = |i: i64, k: i64| -> Option<P2> {
        let id = key!(id, "{}|{k}", i.rem_euclid(n));
        // (One in six is left out: its neighbours grow into its place, so sizes vary.)
        (id.and("gone").random() > 0.17).then(|| {
            let half = if k % 2 == 0 { 0.0 } else { 0.5 };
            [i as f64 + half + id.and("x").jitter(0.40), k as f64 + 0.5 + id.and("z").jitter(0.40)]
        })
    };
    for k in 0..rows {
        for i in 0..n {
            let Some(c) = point(i, k) else { continue };
            let (s, ..) = band.at(c[0] * wide);
            if up(c[1]) > top(s) {
                continue;
            }
            // Its cell: a box, cut half way to each point near it.
            let mut cell: Vec<P2> = [[-1.6, -1.4], [1.6, -1.4], [1.6, 1.4], [-1.6, 1.4]].map(|d| [c[0] + d[0], c[1] + d[1]]).into();
            for (di, dk) in (-3..=3).flat_map(|di| (-3..=3).map(move |dk| (di, dk))).filter(|d| *d != (0, 0)) {
                if let Some(q) = point(i + di, k + dk) {
                    cut(&mut cell, c, q);
                }
            }
            let id = key!(id, "stone{i}|{k}|");
            let r = |of: &str| id.and(of);
            let mut ring: Vec<P2> = cell.iter().map(|p| [p[0] * wide, up(p[1])]).collect();
            // (Corners this near are one.)
            let mut k = 0;
            while k < ring.len() && ring.len() > 4 {
                let next = ring[(k + 1) % ring.len()];
                if (next[0] - ring[k][0]).hypot(next[1] - ring[k][1]) < 0.055 {
                    ring.remove(k);
                } else {
                    k += 1;
                }
            }
            let mid = middle(&ring);
            // Its corners are worn off, some stones' more than others': each becomes two.
            let wear = 0.09 + 0.13 * r("wear").random();
            let worn: Vec<P2> = (0..ring.len())
                .flat_map(|j| {
                    let (a, b) = (ring[j], ring[(j + 1) % ring.len()]);
                    let by = |of: &str| wear + 0.08 * key!(id, "{of}{j}").random();
                    [by("near"), 1.0 - by("far")].map(|t| [between(a[0], b[0], t), between(a[1], b[1], t)])
                })
                .collect();
            let m = worn.len();
            // It lies in or out of the face and leans its own way.
            let (out, lean) = (r("out").jitter(0.04), [r("lean").jitter(0.20), r("tip").jitter(0.24)]);
            let front = |p: P2| out + lean[0] * (p[0] - mid[0]) + lean[1] * (p[1] - mid[1]);
            let gap = 0.035 * r("gap").random();
            // Its rim, back in the joint, and its shoulder, where its side has turned into its front.
            let ring = |inwards: f64, back: f64, side: f64| -> Vec<Corner> {
                worn.iter()
                    .enumerate()
                    .map(|(j, p)| {
                        let id = key!(id, "{side}{j}");
                        let by = inwards + id.jitter(0.25 * inwards);
                        let q = [between(p[0], mid[0], by), between(p[1], mid[1], by)];
                        let o = [q[0] - mid[0], q[1] - mid[1]];
                        let len = o[0].hypot(o[1]).max(1e-6);
                        let uv = [0, 1].map(|k| q[k] + o[k] / len * back);
                        let n = [o[0] / len * side - lean[0], o[1] / len * side - lean[1], 1.0];
                        ([q[0], q[1], (front(q) - back + id.and("d").jitter(0.012)).max(-INSIDE)], uv, n)
                    })
                    .collect()
            };
            let (rim, shoulder) = (ring(gap, 0.075, 2.2), ring(0.17, 0.012, 0.45));
            let q = [mid[0] + r("mx").jitter(0.04), mid[1] + r("mz").jitter(0.03)];
            let crown: Corner = ([q[0], q[1], front(q) + 0.012 + 0.012 * r("bulge").random()], q, [-lean[0], -lean[1], 1.0]);
            let look = r("look").random();
            let from = [r("u").random() * 3.0, r("v").random() * 3.0];
            // (Corners share their normals, so it is shaded round.)
            let mut push = |t: [&Corner; 3]| {
                if let [Some(a), Some(b), Some(c)] = t.map(|c| place(c.0)) {
                    let n = t.map(|(p, _, n)| {
                        let (_, _, d) = band.at(p[0]);
                        [d[0] * n[2] - d[1] * n[0], d[1] * n[2] + d[0] * n[0], n[1]]
                    });
                    add(s, Some(look), ([a, b, c], t.map(|c| [c.1[0] + from[0], c.1[1] + from[1]]), n));
                }
            };
            for j in 0..m {
                let i = (j + 1) % m;
                push([&shoulder[j], &shoulder[i], &crown]);
                push([&rim[j], &rim[i], &shoulder[i]]);
                push([&rim[j], &shoulder[i], &shoulder[j]]);
            }
            // Near the top one sees over the wall on to its stones' backs: only those have one, straight across the rim.
            if up(c[1]) > top(s) - 0.45 {
                let back: Vec<Corner> = rim.iter().map(|(p, uv, _)| (*p, *uv, [0.0, 0.0, -1.0])).collect();
                for j in 1..m - 1 {
                    push([&back[0], &back[j + 1], &back[j]]);
                }
            }
        }
    }
    // The core behind them.
    for w in band.cuts().windows(2) {
        // (Up to the end of a piece, not over to the next's start: at an inner corner the wall's middle jumps there.)
        let [u, v] = [w[0], w[1] - 1e-9];
        let high = |u: f64| top(band.at(u).0) - 0.16;
        let [a, b, c, d] = [[u, FOOT, -INSIDE], [v, FOOT, -INSIDE], [v, high(v), -INSIDE], [u, high(u), -INSIDE]];
        let s = band.at(u).0;
        let mut push = |t: [P3; 3]| {
            if let [Some(a), Some(b), Some(c)] = t.map(place) {
                add(s, None, flat([a, b, c], [0.0; 2]));
            }
        };
        push([a, b, c]);
        push([a, c, d]);
        // (Its lid, to the wall's middle.)
        let middle = |u: f64, z: f64| {
            let p = band.line.at(band.at(u).0.rem_euclid(band.line.len.next_up())).0;
            Some([p[0], p[1], ground(p)? + z])
        };
        if let (Some(d), Some(c), Some(n), Some(m)) = (place(d), place(c), middle(v, c[1]), middle(u, d[1])) {
            add(s, None, flat([d, c, n], [0.0; 2]));
            add(s, None, flat([d, n, m], [0.0; 2]));
            // (At an inner corner, on to the corner's middle and from it.)
            if let Some(g) = band.fold(v).and_then(|p| Some([p[0], p[1], ground(p)? + high(v)])) {
                add(s, None, flat([c, g, n], [0.0; 2]));
            }
            if let Some(g) = band.fold(u).and_then(|p| Some([p[0], p[1], ground(p)? + high(u)])) {
                add(s, None, flat([d, m, g], [0.0; 2]));
                // (Its faces lean apart there: the slit between them.)
                let ends = [[u - 1e-9, FOOT, -INSIDE], [u - 1e-9, high(u), -INSIDE], [u, FOOT, -INSIDE]].map(place);
                if let [Some(e), Some(f), Some(a)] = ends {
                    for t in [[f, d, g], [e, a, d], [e, d, f]] {
                        add(s, None, flat(t, [0.0; 2]));
                    }
                }
            }
        }
    }
}

/// Keeps the part of convex `cell` that is nearer to `c` than to `q`.
fn cut(cell: &mut Vec<P2>, c: P2, q: P2) {
    let d = [q[0] - c[0], q[1] - c[1]];
    let half = (q[0] * q[0] + q[1] * q[1] - c[0] * c[0] - c[1] * c[1]) / 2.0;
    let over = |p: &P2| p[0] * d[0] + p[1] * d[1] - half;
    let mut out = Vec::with_capacity(cell.len() + 1);
    for (k, a) in cell.iter().enumerate() {
        let b = &cell[(k + 1) % cell.len()];
        let (x, y) = (over(a), over(b));
        if x <= 0.0 {
            out.push(*a);
        }
        if (x < 0.0 && y > 0.0) || (x > 0.0 && y < 0.0) {
            let t = x / (x - y);
            out.push([between(a[0], b[0], t), between(a[1], b[1], t)]);
        }
    }
    *cell = out;
}

/// The loose rocks along the top: one across the wall or two beside each other, every one its own size, turned and tipped.
fn rocks(
    line: &Line,
    legs: &[Leg],
    id: Key,
    top: &dyn Fn(f64) -> f64,
    wear: &Wear,
    ground: &dyn Fn(P2) -> Option<f64>,
    held: &dyn Fn(P2, f64) -> bool,
    add: &mut dyn FnMut(f64, f64, Tri),
) {
    // Each one's number, how far along it is, how long, and how far out of the middle it lies: at a corner, on its outer side.
    let mut all: Vec<(Key, f64, f64, P2)> = Vec::new();
    for (k, leg) in legs.iter().enumerate() {
        let Some(c) = leg.ends[1] else { continue };
        let last = leg.line.points.len() - 1;
        let out = miter(leg.line.dirs[last], c, 1, -c.turn.signum() * 0.16);
        all.push((key!(id, "corner{k}|"), (leg.from + leg.line.len).rem_euclid(line.len.next_up()), 0.40, out));
    }
    let mut s = 0.02;
    for k in 0.. {
        let id = key!(id, "rock{k}|");
        let long = (0.24 + 0.30 * id.and("long").random().powi(2)).min(line.len - 0.02 - s);
        if long < 0.12 {
            break;
        }
        all.push((id, s + long / 2.0, long, [0.0; 2]));
        s += long * 0.92;
    }
    for (k, (id, mid, long, out)) in all.into_iter().enumerate() {
        if wear.gone(mid, &k.to_string()) {
            continue;
        }
        let two = out == [0.0; 2] && id.and("two").random() < 0.4;
        let half = HALF - LEAN * top(mid);
        for (side, id) in [(-1.0, id.and("a")), (1.0, id.and("b"))].into_iter().take(if two { 2 } else { 1 }) {
            let r = |of: &str| id.and(of);
            let (off, deep) =
                if two { (side * half * 0.52, half * 0.62) } else { (r("off").jitter(0.05), half * (0.80 + 0.22 * r("deep").random())) };
            let high = (0.09 + 0.15 * r("high").random().powi(2)) * if two { 0.85 } else { 1.0 };
            let (p, t) = line.at(mid);
            let p = plus(p, out);
            let (Some(g), l) = (ground(p), left(t)) else { continue };
            if held(plus(p, mul(l, off)), top(mid)) {
                continue;
            }
            let (sin, cos) = r("turn").jitter(0.45).sin_cos();
            let lean = [r("tip").jitter(0.42), r("lean").jitter(0.30)];
            // (Turned about its own middle, tipped along and across the wall.)
            let b = Boulder { at: plus(p, mul(l, off)), t, foot: g + top(mid) - 0.09, long, deep, high, lean, sides: 8 };
            turned_boulder(id, &b, [sin, cos], &mut |look, tri| add(mid, look, tri));
        }
    }
}

/// A loose rock: its middle, the way its length runs, its foot's height, its size (m) and how it tips along and across.
pub(super) struct Boulder {
    pub(super) at: P2,
    pub(super) t: P2,
    pub(super) foot: f64,
    pub(super) long: f64,
    pub(super) deep: f64,
    pub(super) high: f64,
    pub(super) lean: P2,
    pub(super) sides: usize,
}

/// Adds rock `b`, shaped by `id`: `add` gets a number from 0 to 1 to pick its look by and each triangle.
pub(super) fn boulder(id: Key, b: &Boulder, add: &mut dyn FnMut(f64, Tri)) {
    turned_boulder(id, b, [0.0, 1.0], add);
}

fn turned_boulder(id: Key, b: &Boulder, [sin, cos]: P2, add: &mut dyn FnMut(f64, Tri)) {
    let Boulder { at, t, foot, long, deep, high, lean, sides } = *b;
    let (r, l) = (|of: &str| id.and(of), left(t));
    // `a` round it, `out` of the way to its side, `z` up; its surface looks away from its middle there.
    let round = |a: f64, out: f64, z: f64, up: f64| -> Corner {
        let turned = |q: P2| [q[0] * cos - q[1] * sin, q[0] * sin + q[1] * cos];
        let flat = [a.cos() * out * long * 0.56, a.sin() * out * deep];
        let q = turned(flat);
        let n = turned([a.cos() / long * 0.4, a.sin() / deep * 0.2]);
        let len = n[0].hypot(n[1]).max(1e-6);
        let (n, w) = (n.map(|v| v / len * (1.0 - up)), z / high);
        let tall = z;
        let z = foot + z + (lean[0] * q[0] + lean[1] * q[1]) * w;
        let across = |v: P2, k: usize| t[k] * v[0] + l[k] * v[1];
        // (Its texture is laid over it from the top, the sides folded out as far as they are high.)
        let wide = flat[0].hypot(flat[1]).max(1e-6);
        let fold = 1.0 + (0.09 + high - tall).max(0.0) / wide;
        ([at[0] + across(q, 0), at[1] + across(q, 1), z], flat.map(|v| v * fold), [across(n, 0), across(n, 1), up])
    };
    // Each way round it is its own size all the way up, so it is a lump, not a cake.
    let sizes: Vec<f64> = (0..sides).map(|j| 1.0 + key!(id, "a{j}").jitter(0.17)).collect();
    let ring = |out: f64, z: f64, up: f64| -> Vec<Corner> {
        (0..sides)
            .map(|j| {
                let id = key!(id, "{up}{j}");
                let a = (j as f64 + key!(r("turned"), "{j}").jitter(0.2)) / sides as f64 * std::f64::consts::TAU;
                round(a, out * sizes[j] + id.jitter(0.04), z * (1.0 + id.and("z").jitter(0.14)), up)
            })
            .collect()
    };
    let whole = 0.09 + high;
    let rings = [ring(0.92, 0.0, 0.0), ring(1.0, 0.45 * whole, 0.15), ring(0.78, 0.88 * whole, 0.50)];
    let crest = round(r("ca").random() * 6.0, 0.15, whole, 1.0);
    let look = r("look").random();
    let from = [r("u").random() * 3.0, r("v").random() * 3.0];
    let mut push = |t: [&Corner; 3]| add(look, (t.map(|c| c.0), t.map(|c| [c.1[0] + from[0], c.1[1] + from[1]]), t.map(|c| c.2)));
    for j in 0..sides {
        let i = (j + 1) % sides;
        for w in rings.windows(2) {
            push([&w[0][j], &w[0][i], &w[1][i]]);
            push([&w[0][j], &w[1][i], &w[1][j]]);
        }
        push([&rings[2][j], &rings[2][i], &crest]);
    }
}
