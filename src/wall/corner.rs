// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A coursed wall's corners: in every course one squared stone turns the outer corner, long along one leg and short along the
//! other, the next course's the other way round, as masons bond a corner; and one coping stone lies over all of it. The legs'
//! own courses stop short of them ([`super::fit`]).

use std::fmt::Write as _;

use super::fit::{self, Corner, Key, P2, add, between, key, left, mul};
use super::{Tri, across};

type P3 = [f64; 3];

/// Where the two legs meet: the corner's place and the ways in and out of it.
pub(super) struct Turn {
    pub(super) at: P2,
    pub(super) ways: [P2; 2],
    pub(super) corner: Corner,
}

impl Turn {
    /// The way out of the corner on its outer side, as long as makes a point 1 m off both legs' middles.
    fn out(&self) -> P2 {
        miter(self.ways[1], self.corner, 0, -self.corner.turn.signum())
    }
}

/// Where the lines `by` metres to the left of both legs at `corner` meet, from the corner: `way` is the leg's own direction there,
/// `end` which of its ends that is.
pub(super) fn miter(way: P2, corner: Corner, end: usize, by: f64) -> P2 {
    let reach = corner.reach(by) * if end == 0 { -1.0 } else { 1.0 };
    add(mul(left(way), by), mul(way, reach))
}

/// A corner of a stone, the way its surface looks there and its place on the texture.
type Point = (P3, P3, P2);

/// Triangle `t`, wound to look the way its corners do.
fn facing(t: [Point; 3]) -> Tri {
    let n = across(t.map(|c| c.0));
    let looks = t.iter().map(|c| (0..3).map(|k| n[k] * c.1[k]).sum::<f64>()).sum::<f64>();
    let [a, b, c] = if looks < 0.0 { [t[0], t[2], t[1]] } else { t };
    ([a.0, b.0, c.0], [a.2, b.2, c.2], [a.1, b.1, c.1])
}

/// Adds the stones of corner `t`: `ground(k, by)` is the height of the wall's foot `by` metres along leg `k` from the corner (less
/// than 0: before it); `add` gets a number from 0 to 1 to pick each stone's look by and its triangles.
pub(super) fn build(t: &Turn, seed: u32, pointed: bool, ground: &dyn Fn(usize, f64) -> Option<f64>, add: &mut dyn FnMut(f64, Tri)) {
    let mut z0 = 0.0;
    for (row, h) in fit::BANDS.into_iter().flatten().enumerate() {
        let band: f64 = fit::BANDS[..row / 2].iter().flatten().sum::<f64>() + fit::BANDS[row / 2].iter().sum::<f64>() / 2.0;
        quoin(t, seed, row, [z0, z0 + h], band, &|k, by, z| Some(ground(k, by)? + fit::profile(z, pointed)), add);
        z0 += h;
    }
    cap(t, seed, pointed, ground, add);
}

/// The cornerstone in course `row`, from `z0` to `z1`: its two faces, its top and its ends. `middle` is the height at which its
/// band's courses were fitted.
fn quoin(
    t: &Turn,
    seed: u32,
    row: usize,
    [z0, z1]: [f64; 2],
    middle: f64,
    up: &dyn Fn(usize, f64, f64) -> Option<f64>,
    add: &mut dyn FnMut(f64, Tri),
) {
    const GAP: f64 = 0.0035;
    const DEEP: f64 = 0.145;
    let id = key!(Key::of("quoin stone|"), "{seed}|{}|{row}|", t.corner.id);
    let side = -t.corner.turn.signum();
    let outwards = t.ways.map(|w| mul(left(w), side));
    let arms = t.corner.arms(seed, row);
    let off = |z: f64| fit::FOOT_THICK / 2.0 - fit::LEAN * z;
    // How far past the corner its edge is, at height `z`.
    let past = |z: f64| t.corner.reach(side * off(z));
    let bevel = [0, 1].map(|k| 0.020 + 0.022 * key!(id, "bevel{k}").random());
    let worn = 0.016 + 0.030 * id.and("worn").random();
    // Its columns, along one leg to the edge and on along the other: which leg, how far from its end to the edge, how far in the
    // face's surface is, and how much it looks round towards its end and towards the corner.
    let half = |k: usize| 0.42 + key!(id, "half{k}").jitter(0.12);
    let columns: [(usize, f64, f64, f64, f64); 8] = [
        (0, 0.0, 1.0, 0.8, 0.0),
        (0, bevel[0] / arms[0], 0.0, 0.1, 0.0),
        (0, half(0), 0.0, 0.0, 0.0),
        (0, 1.0 - worn / arms[0], 0.0, 0.0, 0.7),
        (1, 1.0 - worn / arms[1], 0.0, 0.0, 0.7),
        (1, half(1), 0.0, 0.0, 0.0),
        (1, bevel[1] / arms[1], 0.0, 0.1, 0.0),
        (1, 0.0, 1.0, 0.8, 0.0),
    ];
    let low = 0.020_f64.min((z1 - z0) * 0.2);
    let rows: [(f64, f64, f64); 4] = [(z0 + GAP, 1.0, -0.6), (z0 + low, 0.0, 0.0), (z1 - low, 0.0, 0.05), (z1 - GAP, 1.0, 0.6)];
    let from = [id.and("u").random() * 3.0, id.and("v").random() * 3.0];
    let point = |c: usize, r: usize| -> Option<Point> {
        let ((leg, along, edge, away, round), (z, rim, tip)) = (columns[c], rows[r]);
        let id = key!(id, "p{c}|{r}");
        let z = (z - rim * tip.signum() * 0.010 * id.and("z").random()).clamp(z0 + GAP, z1 - GAP);
        let sunk = 0.004 + 0.005 * id.random() + 0.016 * f64::max(edge, rim);
        // From the stone's end, where the course beside it was fitted, to the edge.
        let way = if leg == 0 { 1.0 } else { -1.0 };
        let by = between(past(middle) - arms[leg] + 0.004, past(z), along) * way;
        let d = off(z) - sunk;
        let (o, w) = (outwards[leg], t.ways[leg]);
        let p = [0, 1].map(|j| t.at[j] + o[j] * d + w[j] * by);
        let n = [0, 1].map(|j| o[j] + round * outwards[1 - leg][j] - w[j] * way * away);
        let ground_at = if leg == 0 { by.min(0.0) } else { by.max(0.0) };
        let u = if leg == 0 { by } else { 2.0 * past(z) + by };
        Some(([p[0], p[1], up(leg, ground_at, z)?], [n[0], n[1], tip], [u + from[0], z + from[1]]))
    };
    let look = id.and("look").random();
    let Some(grid) = (0..8).map(|c| (0..4).map(|r| point(c, r)).collect::<Option<Vec<_>>>()).collect::<Option<Vec<_>>>() else { return };
    let mut quad = |q: [Point; 4]| {
        add(look, facing([q[0], q[1], q[2]]));
        add(look, facing([q[0], q[2], q[3]]));
    };
    for w in grid.windows(2) {
        for r in 0..3 {
            quad([w[0][r], w[1][r], w[1][r + 1], w[0][r + 1]]);
        }
    }
    // Its top and its two ends, back into the wall: seen down the joints.
    let inner = |leg: usize, by: f64, d: f64, z: f64| -> Option<P3> {
        let p = [0, 1].map(|j| t.at[j] + outwards[leg][j] * d + t.ways[leg][j] * by);
        Some([p[0], p[1], up(leg, if leg == 0 { by.min(0.0) } else { by.max(0.0) }, z)?])
    };
    let mut back = Vec::new();
    for (leg, c) in [(0, 0), (1, 7)] {
        let way = if leg == 0 { 1.0 } else { -1.0 };
        let by = (past(middle) - arms[leg] + 0.004) * way;
        let n = mul(t.ways[leg], -way);
        let deep = [z0 + GAP, z1 - GAP].map(|z| inner(leg, by, off(z) - DEEP, z));
        let [Some(lo), Some(hi)] = deep else { return };
        let at = |p: P3, u: f64, v: f64| (p, [n[0], n[1], 0.0], [u + from[0], v + from[1]]);
        quad([at(grid[c][0].0, 0.0, z0), at(lo, DEEP, z0), at(hi, DEEP, z1), at(grid[c][3].0, 0.0, z1)]);
        back.push(hi);
    }
    let d = off(z1) - DEEP;
    let Some(heart) = inner(0, t.corner.reach(side * d), d, z1 - GAP) else { return };
    let flat = |p: P3| (p, [0.0, 0.0, 1.0], [p[0] + from[0], p[1] + from[1]]);
    let rim: Vec<P3> = [back[0]].into_iter().chain(grid.iter().map(|c| c[3].0)).chain([back[1]]).collect();
    for w in rim.windows(2) {
        add(look, facing([flat(w[0]), flat(w[1]), flat(heart)]));
    }
}

/// The coping stone over the corner: as wide as the wall along both legs, its top broken and falling to its edges.
fn cap(t: &Turn, seed: u32, pointed: bool, ground: &dyn Fn(usize, f64) -> Option<f64>, add: &mut dyn FnMut(f64, Tri)) {
    let id = key!(Key::of("corner cap|"), "{seed}|{}|", t.corner.id);
    let side = -t.corner.turn.signum();
    let half = fit::BED_THICK / 2.0 - 0.005;
    let arm = t.corner.cap() - 0.006;
    let out = t.out();
    // Its outline from above, round from the leg before's inner side: the leg each point is on and how far along it, for the ground.
    let on = |leg: usize, sign: f64| {
        let by = if leg == 0 { -arm } else { arm };
        let (l, w) = (mul(left(t.ways[leg]), side * sign * half), t.ways[leg]);
        (leg, by, [0, 1].map(|j| l[j] + w[j] * by))
    };
    let outline = [on(0, -1.0), on(0, 1.0), (0, 0.0, mul(out, half)), on(1, 1.0), on(1, -1.0), (0, 0.0, mul(out, -half))];
    // Its rings from the bed up: how high (of its height) and how much of the way out.
    let rings: [(f64, f64); 4] = if pointed {
        [(0.0, 1.0), (0.40, 0.97), (0.72, 0.62), (0.90, 0.30)]
    } else {
        [(0.0, 1.0), (0.74, 0.985), (0.90, 0.92), (0.97, 0.60)]
    };
    let from = [id.and("u").random() * 3.0, id.and("v").random() * 3.0];
    let high = fit::CROWN - fit::BED;
    let z = |leg: usize, by: f64, up: f64| Some(ground(leg, by)? + fit::profile(fit::BED + high * up, pointed));
    let ring = |r: usize| -> Option<Vec<Point>> {
        let (up, wide) = rings[r];
        outline
            .iter()
            .enumerate()
            .map(|(k, (leg, by, p))| {
                let id = key!(id, "{r}|{k}");
                let shift = if r == 0 { 0.0 } else { 1.0 };
                let wide = wide * (1.0 - shift * 0.05 * id.random());
                let up = (up + shift * id.and("z").jitter(0.05)).clamp(0.0, 0.99);
                let q = mul(*p, wide);
                let len = q[0].hypot(q[1]).max(1e-6);
                let flat = [1.0, 0.95, 0.5, 0.1][r];
                Some(([t.at[0] + q[0], t.at[1] + q[1], z(*leg, by * wide, up)?], [q[0] / len * flat, q[1] / len * flat, 1.0 - flat], from))
            })
            .collect()
    };
    let (Some(rings), Some(top)) = ((0..4).map(ring).collect::<Option<Vec<_>>>(), z(0, 0.0, 1.0)) else { return };
    let look = id.and("look").random();
    let crest = ([t.at[0], t.at[1], top], [0.0, 0.0, 1.0], from);
    let mut add = |look: f64, (p, _, n): Tri| {
        let d = across(p);
        let long = d[0].hypot(d[1]);
        let uv = p.map(|c| {
            let q = [c[0] - t.at[0], c[1] - t.at[1]];
            let on = if d[2].abs() > long { q } else { [(q[1] * d[0] - q[0] * d[1]) / long, c[2] - top] };
            [on[0] + from[0], on[1] + from[1]]
        });
        add(look, (p, uv, n));
    };
    for k in 0..6 {
        let j = (k + 1) % 6;
        for w in rings.windows(2) {
            add(look, facing([w[0][k], w[0][j], w[1][j]]));
            add(look, facing([w[0][k], w[1][j], w[1][k]]));
        }
        add(look, facing([rings[3][k], rings[3][j], crest]));
    }
}
