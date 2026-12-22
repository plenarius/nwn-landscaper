// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A rough field wall, as in the Yorkshire Dales: angular stones as they came out of the ground, fitted into each other without
//! courses, with loose rocks along an uneven top. Its face is one band round the wall, cut into the cells nearest to scattered
//! points (a Voronoi diagram): each cell is a stone, pushed in or out and broken to a point off its middle.

use std::fmt::Write as _;

use super::fit::{Key, Line, P2, between, key, left};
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
const INSIDE: f64 = 0.13;
/// How much of the height (m) the loose rocks on top make up.
const TOP: f64 = 0.20;
/// How far apart (m) the core is cut along the wall.
const STEP: f64 = 0.5;

/// A wall's face: a band `long` metres round, up both sides, that meets itself.
struct Band<'a> {
    line: &'a Line,
    side: Side,
    long: f64,
}

/// Which of a wall's faces a band is: a ring has an outer and an inner one, an open wall one round both ends.
#[derive(Clone, Copy)]
enum Side {
    Right,
    Left,
    Round,
}

/// The length of the face round an end, and how far the middle of its turn is from the wall's end.
const END: f64 = std::f64::consts::PI * HALF;

impl Band<'_> {
    fn of(line: &Line) -> Vec<Band<'_>> {
        if line.closed {
            [Side::Right, Side::Left].map(|side| Band { line, side, long: line.len }).into()
        } else {
            vec![Band { line, side: Side::Round, long: 2.0 * (line.len - 2.0 * HALF) + 2.0 * END }]
        }
    }

    /// The place `u` along the band: how far along the wall's middle, and the direction outwards there.
    fn at(&self, u: f64) -> (f64, P2, P2) {
        let u = u.rem_euclid(self.long);
        let on = |s: f64, sign: f64| {
            let (p, t) = self.line.at(s.clamp(0.0, self.line.len));
            (s, p, left(t).map(|v| v * sign))
        };
        let straight = self.line.len - 2.0 * HALF;
        match self.side {
            Side::Right => on(u, -1.0),
            Side::Left => on(self.line.len - u, 1.0),
            Side::Round if u < straight => on(HALF + u, -1.0),
            Side::Round if u < straight + END => turn(on(HALF + straight, -1.0), (u - straight) / HALF),
            Side::Round if u < 2.0 * straight + END => on(HALF + straight - (u - straight - END), 1.0),
            Side::Round => turn(on(HALF, 1.0), (u - 2.0 * straight - END) / HALF),
        }
    }
}

/// The direction outwards at `at` turned anticlockwise by `angle`: round a wall's end.
fn turn((s, p, d): (f64, P2, P2), angle: f64) -> (f64, P2, P2) {
    let (sin, cos) = angle.sin_cos();
    (s, p, [d[0] * cos - d[1] * sin, d[0] * sin + d[1] * cos])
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
/// its look by (None: the core) and its triangles. `ground` is the ground's height under a point of its middle.
pub(super) fn build(line: &Line, height: f64, seed: u32, ground: &dyn Fn(P2) -> Option<f64>, add: &mut dyn FnMut(f64, Option<f64>, Tri)) {
    let id = key!(Key::of("rough|"), "{seed}|");
    // Where the face stops and the loose rocks begin: up and down, with a slump here and there.
    let top = |s: f64| {
        let slump = (wave(line, id.and("slump"), 5.0, s) - 0.35).max(0.0) * 0.35 * height;
        height - TOP + 0.07 * wave(line, id.and("top"), 1.1, s) - slump.min(0.28 * height)
    };
    for (k, band) in Band::of(line).iter().enumerate() {
        face(band, key!(id, "face{k}|"), &top, ground, add);
    }
    rocks(line, id, &top, ground, add);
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
            let m = ring.len();
            let mid = [0, 1].map(|j| ring.iter().map(|p| p[j]).sum::<f64>() / m as f64);
            // It lies in or out of the face and leans its own way.
            let (out, lean) = (r("out").jitter(0.05), [r("lean").jitter(0.30), r("tip").jitter(0.36)]);
            let front = |p: P2| out + lean[0] * (p[0] - mid[0]) + lean[1] * (p[1] - mid[1]);
            let edge: Vec<P3> = ring
                .iter()
                .enumerate()
                .map(|(j, p)| {
                    let id = key!(id, "corner{j}");
                    let gap = 0.03 + 0.10 * id.random();
                    let q = [between(p[0], mid[0], gap), between(p[1], mid[1], gap)];
                    [q[0], q[1], front(q) - 0.014 + id.and("d").jitter(0.014)]
                })
                .collect();
            // Broken to a point off its middle, so its front is a few plain faces.
            let to = &edge[((r("to").random() * m as f64) as usize).min(m - 1)];
            let far = 0.15 + 0.5 * r("far").random();
            let q = [between(mid[0], to[0], far), between(mid[1], to[1], far)];
            let tip = [q[0], q[1], front(q) + 0.004 + 0.022 * r("bulge").random()];
            let look = r("look").random();
            let from = [r("u").random() * 3.0, r("v").random() * 3.0];
            let mut push = |t: [P3; 3]| {
                if let [Some(a), Some(b), Some(c)] = t.map(place) {
                    add(s, Some(look), flat([a, b, c], from));
                }
            };
            for j in 0..m {
                let (a, b) = (edge[j], edge[(j + 1) % m]);
                push([a, b, tip]);
                let deep = |p: P3| [p[0], p[1], -INSIDE];
                push([deep(a), deep(b), b]);
                push([deep(a), b, a]);
            }
        }
    }
    // The core behind them.
    let steps = (band.long / STEP).ceil() as usize;
    for k in 0..steps {
        let [u, v] = [k, k + 1].map(|k| band.long * k as f64 / steps as f64);
        let high = |u: f64| top(band.at(u).0) - 0.12;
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
        let r = |z: f64| -(HALF - LEAN * z);
        push([d, c, [v, c[1], r(c[1])]]);
        push([d, [v, c[1], r(c[1])], [u, d[1], r(d[1])]]);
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
fn rocks(line: &Line, id: Key, top: &dyn Fn(f64) -> f64, ground: &dyn Fn(P2) -> Option<f64>, add: &mut dyn FnMut(f64, Option<f64>, Tri)) {
    const SIDES: usize = 6;
    let mut s = 0.02;
    for k in 0.. {
        let id = key!(id, "rock{k}|");
        let long = (0.24 + 0.30 * id.and("long").random().powi(2)).min(line.len - 0.02 - s);
        if long < 0.12 {
            break;
        }
        let mid = s + long / 2.0;
        s += long * 0.92;
        let two = id.and("two").random() < 0.4;
        let half = HALF - LEAN * top(mid);
        for (side, id) in [(-1.0, id.and("a")), (1.0, id.and("b"))].into_iter().take(if two { 2 } else { 1 }) {
            let r = |of: &str| id.and(of);
            let (off, deep) =
                if two { (side * half * 0.52, half * 0.62) } else { (r("off").jitter(0.05), half * (0.85 + 0.25 * r("deep").random())) };
            let high = (0.09 + 0.15 * r("high").random().powi(2)) * if two { 0.85 } else { 1.0 };
            let (p, t) = line.at(mid);
            let (Some(g), l) = (ground(p), left(t)) else { continue };
            let (sin, cos) = r("turn").jitter(0.45).sin_cos();
            let lean = [r("tip").jitter(0.42), r("lean").jitter(0.30)];
            // The corner `a` round it, `out` of the way to its side, `z` up.
            let at = |a: f64, out: f64, z: f64| -> P3 {
                let q = [a.cos() * out * long * 0.56, a.sin() * out * deep];
                let q = [q[0] * cos - q[1] * sin, q[0] * sin + q[1] * cos + off];
                [
                    p[0] + t[0] * q[0] + l[0] * q[1],
                    p[1] + t[1] * q[0] + l[1] * q[1],
                    g + top(mid) - 0.09 + z + (lean[0] * q[0] + lean[1] * q[1]) * (z / high),
                ]
            };
            let angle = |j: usize| (j as f64 + key!(id, "a{j}").jitter(0.32)) / SIDES as f64 * std::f64::consts::TAU;
            let foot: [P3; SIDES] = std::array::from_fn(|j| at(angle(j), 1.0 + key!(id, "f{j}").jitter(0.14), 0.0));
            let crest: [P3; SIDES] = std::array::from_fn(|j| {
                at(angle(j), 0.80 + key!(id, "c{j}").jitter(0.16), 0.09 + high * (0.85 + key!(id, "h{j}").jitter(0.15)))
            });
            let look = r("look").random();
            let from = [r("u").random() * 3.0, r("v").random() * 3.0];
            let mut push = |t: [P3; 3]| add(mid, Some(look), flat(t, from));
            for j in 0..SIDES {
                let i = (j + 1) % SIDES;
                let (a, b, c, d) = (foot[j], foot[i], crest[i], crest[j]);
                push([a, b, c]);
                push([a, c, d]);
            }
            for j in 1..SIDES - 1 {
                push([crest[0], crest[j], crest[j + 1]]);
            }
        }
    }
}
