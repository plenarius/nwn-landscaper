// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A clipped hedge on a wall's line: a dark core nothing shows through, and over it sprays of leaves, flat cut-out pictures laid
//! like shingles, each at its own slant, so its outline is leaves and not a box. Worn, it is one nobody has clipped: its top
//! dips, and sprays stand out of it.

use std::fmt::Write as _;

use super::corner::miter;
use super::fit::{Key, Leg, P2, add as plus, between, key, left, mul};
use super::wear::Wear;
use super::{Tri, across};

type P3 = [f64; 3];

/// The leaves, the game's, and what is behind them. (A part of a wall has three looks: the third isn't used.)
pub(super) const LEAVES: [(&str, f64); 3] = [("trm02_leaves04", 1.0), ("trm02_leaf01", 0.0), ("trm02_bark01", 0.0)];
/// How far (m) its faces are from its middle at the ground, and how much nearer a metre up: narrower on top, as hedges are kept so
/// light reaches their feet.
const HALF: f64 = 0.44;
const LEAN: f64 = 0.05;
/// How far (m) behind its leaves the core is, and how deep in the ground.
const INSIDE: f64 = 0.09;
const FOOT: f64 = 0.30;
/// How wide (m) a spray is, and how far one is from the next.
const SPRAY: f64 = 0.62;
const EVERY: f64 = 0.34;
/// The core is cut this often (m) along.
const STEP: f64 = 0.5;

/// How far (m) its faces are from its middle, `up` metres over the ground.
pub(super) fn face_at(up: f64) -> f64 {
    HALF - LEAN * up.max(0.0)
}

/// A hedge's stretch and what it stands on.
pub(super) struct Site<'a> {
    pub(super) legs: &'a [Leg],
    pub(super) closed: bool,
    pub(super) height: f64,
    pub(super) seed: u32,
    pub(super) wear: f64,
    pub(super) worn: &'a Wear,
    pub(super) ground: &'a dyn Fn(P2) -> Option<f64>,
    /// Whether a wall or hedge it runs into stands there, so high.
    pub(super) held: &'a dyn Fn(P2, f64) -> bool,
}

/// A place on a leg, `s` metres along and `by` to its left, straight on past its ends; and the way it runs there.
pub(super) fn beside(leg: &Leg, s: f64, by: f64) -> (P2, P2) {
    let (p, t) = leg.line.at(s);
    let on = s - s.clamp(0.0, leg.line.len);
    (plus(plus(p, mul(t, on)), mul(left(t), by)), t)
}

/// Where a spray is: how far along the stretch, its middle, the way it looks and the way its width runs.
pub(super) struct Spot {
    pub(super) s: f64,
    pub(super) at: P3,
    pub(super) out: P3,
    pub(super) wide: P3,
    /// Whether it is on an edge, where its back shows over the hedge.
    pub(super) edge: bool,
}

/// What is behind a hedge's leaves, or a dead one's branches.
pub(super) struct Inside {
    /// How far from the middle the faces are, so high.
    pub(super) face: fn(f64) -> f64,
    /// How far (m) behind them it is, and under the hedge's top.
    pub(super) inset: f64,
    pub(super) under: f64,
    /// Whether it is lit as what looks down is, so its gaps look deep.
    pub(super) dark: bool,
}

/// Hedge `h`: `add` gets how far along each triangle is, which of [`LEAVES`] it has, and the triangle (its texture as metres).
pub(super) fn build(h: &Site<'_>, repeat: f64, add: &mut dyn FnMut(f64, usize, Tri)) {
    let id = key!(Key::of("hedge|"), "{}|", h.seed);
    // How high the middle of row `j` of a face's sprays is: the lowest reaches the ground, the highest the top.
    let row = |j: usize, rows: usize| between(0.16, h.height - 0.26, j as f64 / (rows - 1) as f64);
    for (k, leg) in h.legs.iter().enumerate() {
        core(h, leg, &Inside { face: face_at, inset: INSIDE, under: INSIDE, dark: false }, add);
        let id = key!(id, "{k}|");
        // How steeply the ground climbs along it: its sprays lie with it.
        let slope = |s: f64| {
            let at = |by: f64| (h.ground)(leg.line.at(s + by).0);
            at(0.2).zip(at(-0.2)).map_or(0.0, |(a, b)| (a - b) / 0.4)
        };
        let mut spray = |id: Key, spot: Spot| lay(h, id, &spot, SPRAY, repeat, add);
        // Its two sides, each to where it meets the next leg's.
        for side in [1.0, -1.0] {
            let rows = ((h.height / EVERY).ceil() as usize).max(2);
            for j in 0..rows {
                let up = row(j, rows);
                let by = side * face_at(up);
                let reach = |end: usize| leg.ends[end].map_or(0.0, |c| c.reach(by));
                let (from, to) = (-reach(0), leg.line.len + reach(1));
                let n = ((to - from) / EVERY).ceil().max(1.0) as usize;
                for i in 0..n {
                    let id = key!(id, "{side}|{j}|{i}");
                    let half = if j % 2 == 0 { 0.25 } else { 0.75 };
                    let s = between(from, to, (i as f64 + half + id.and("s").jitter(0.3)) / n as f64);
                    let up = up + id.and("z").jitter(0.08);
                    let (p, t) = beside(leg, s, by);
                    let Some(g) = (h.ground)(leg.line.at(s).0) else { continue };
                    let along = leg.from + s.clamp(0.0, leg.line.len);
                    if up > h.height - h.worn.drop(along) || (h.held)(p, up) {
                        continue;
                    }
                    let l = mul(left(t), side);
                    spray(
                        id,
                        Spot {
                            s: along,
                            at: [p[0], p[1], g + up],
                            out: [l[0], l[1], LEAN + 0.12],
                            wide: [t[0], t[1], slope(s)],
                            edge: j + 1 == rows,
                        },
                    );
                }
            }
        }
        // Its top, three abreast.
        let n = (leg.line.len / EVERY).ceil().max(1.0) as usize;
        for i in 0..n {
            for (j, across) in [-0.5, 0.0, 0.5].into_iter().enumerate() {
                let id = key!(id, "top{i}|{j}");
                let s = between(0.0, leg.line.len, (i as f64 + 0.5 + id.and("s").jitter(0.35)) / n as f64);
                let along = leg.from + s;
                let top = h.height - h.worn.drop(along);
                let (p, t) = beside(leg, s, across * face_at(top) + id.and("x").jitter(0.04));
                let Some(g) = (h.ground)(leg.line.at(s).0) else { continue };
                if (h.held)(p, top) {
                    continue;
                }
                let l = left(t);
                let (lean, up) = (across * 0.7, slope(s));
                let out = [l[0] * lean - t[0] * up, l[1] * lean - t[1] * up, 1.0];
                spray(id, Spot { s: along, at: [p[0], p[1], g + top - 0.03], out, wide: [t[0], t[1], up], edge: true });
            }
        }
        // Its ends.
        for end in (0..2).filter(|e| leg.ends[*e].is_none() && !h.closed) {
            let way = if end == 0 { -1.0 } else { 1.0 };
            let s = if end == 0 { 0.0 } else { leg.line.len };
            let rows = ((h.height / EVERY).ceil() as usize).max(2);
            for j in 0..rows {
                for i in 0..3 {
                    let id = key!(id, "end{end}|{j}|{i}");
                    let up = row(j, rows) + id.and("z").jitter(0.06);
                    let (p, t) = beside(leg, s, (f64::from(i) - 1.0) * face_at(up) * 0.36 + id.and("x").jitter(0.04));
                    let Some(g) = (h.ground)(leg.line.at(s).0) else { continue };
                    if (h.held)(p, up) {
                        continue;
                    }
                    let l = left(t);
                    let at = [p[0] - t[0] * way * 0.05, p[1] - t[1] * way * 0.05, g + up];
                    spray(id, Spot { s: leg.from + s, at, out: [t[0] * way, t[1] * way, 0.15], wide: [l[0], l[1], 0.0], edge: true });
                }
            }
        }
    }
}

/// Lays a spray `across_it` metres wide at `spot`: a square picture of leaves turned and slanted its own way, bent out along its middle so light falls on it
/// as on a tuft.
pub(super) fn lay(h: &Site<'_>, id: Key, spot: &Spot, across_it: f64, repeat: f64, add: &mut dyn FnMut(f64, usize, Tri)) {
    let r = |of: &str| id.and(of);
    let norm = |v: P3| {
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        v.map(|c| c / len)
    };
    let cross = |a: P3, b: P3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let out = norm(spot.out);
    let slack = 0.16 + 0.30 * h.wear;
    let wide = norm(spot.wide);
    let high = cross(out, wide);
    // (Slanted: its width and its height each lean out of the face or into it.)
    let lean = [r("a").jitter(slack), r("b").jitter(slack)];
    let (sin, cos) = (r("turn").random() * std::f64::consts::TAU).sin_cos();
    let axis = |x: f64, y: f64| norm([0, 1, 2].map(|k| wide[k] * x + high[k] * y + out[k] * (lean[0] * x + lean[1] * y)));
    let (u, v) = (axis(cos, sin), axis(-sin, cos));
    let half = across_it / 2.0 * (1.0 + r("size").jitter(0.14));
    let off = r("off").jitter(0.025) + 0.10 * h.wear * r("stray").random().powi(2);
    let at = |x: f64, y: f64, by: f64| [0, 1, 2].map(|k| spot.at[k] + (u[k] * x + v[k] * y) * half + out[k] * (off + by));
    let looks = |x: f64, y: f64| [0, 1, 2].map(|k| out[k] + 0.35 * (u[k] * x + v[k] * y));
    let uv = |x: f64, y: f64| [(x + 1.0) / 2.0 * repeat, (y + 1.0) / 2.0 * repeat];
    let c = |x: f64, y: f64, by: f64| (at(x, y, by), uv(x, y), looks(x, y));
    let mid = c(0.0, 0.0, 0.035);
    let rim = [c(-1.0, -1.0, -0.03), c(1.0, -1.0, -0.03), c(1.0, 1.0, -0.03), c(-1.0, 1.0, -0.03)];
    for k in 0..4 {
        let t = [&rim[k], &rim[(k + 1) % 4], &mid];
        // (Wound to look out, whichever way its axes came out.)
        let n = across(t.map(|c| c.0));
        let t = if (0..3).map(|k| n[k] * out[k]).sum::<f64>() < 0.0 { [t[0], t[2], t[1]] } else { t };
        add(spot.s, 0, (t.map(|c| c.0), t.map(|c| c.1), t.map(|c| c.2)));
        if spot.edge {
            // (The game draws one side of a triangle: seen from behind, its back, lit as the leaves round it are.)
            let t = [t[0], t[2], t[1]];
            add(spot.s, 0, (t.map(|c| c.0), t.map(|c| c.1), t.map(|c| [c.2[0], c.2[1], c.2[2].max(0.6)])));
        }
    }
}

/// The dark inside of `leg`: a strip along it behind its leaves.
pub(super) fn core(h: &Site<'_>, leg: &Leg, inside: &Inside, add: &mut dyn FnMut(f64, usize, Tri)) {
    let line = &leg.line;
    let n = (line.len / STEP).ceil().max(1.0) as usize;
    let column = |k: usize| {
        let s = line.len * k as f64 / n as f64;
        let (p, t) = line.at(s);
        let g = (h.ground)(p)?;
        let corner = if k == 0 { leg.ends[0].map(|c| (0, c)) } else { leg.ends[1].filter(|_| k == n).map(|c| (1, c)) };
        let l = corner.map_or(left(t), |(end, c)| miter(t, c, end, 1.0));
        // (An open end stays behind its leaves.)
        let back = if corner.is_some() || h.closed || (k > 0 && k < n) {
            0.0
        } else if k == 0 {
            inside.inset
        } else {
            -inside.inset
        };
        let top = h.height - h.worn.drop(leg.from + s) - inside.under;
        let at = |side: f64, z: f64| {
            let by = side * ((inside.face)(z) - inside.inset);
            [p[0] + t[0] * back + l[0] * by, p[1] + t[1] * back + l[1] * by, g + z]
        };
        Some((s, [at(1.0, -FOOT), at(1.0, top)], [at(-1.0, -FOOT), at(-1.0, top)]))
    };
    let mut quad = |s: f64, q: [P3; 4], flat: bool| {
        let deep = if flat { (q[3][0] - q[0][0]).hypot(q[3][1] - q[0][1]) } else { 0.0 };
        let long = (q[1][0] - q[0][0]).hypot(q[1][1] - q[0][1]);
        let uv = [[s, q[0][2]], [s + long, q[1][2]], [s + long, q[2][2] + deep], [s, q[3][2] + deep]];
        let n = across([q[0], q[1], q[2]]);
        let n = if inside.dark { [n[0] * 0.3, n[1] * 0.3, -n[0].hypot(n[1]).max(n[2].abs())] } else { n };
        add(leg.from + s, 1, ([q[0], q[1], q[2]], [uv[0], uv[1], uv[2]], [n; 3]));
        add(leg.from + s, 1, ([q[0], q[2], q[3]], [uv[0], uv[2], uv[3]], [n; 3]));
    };
    let columns: Vec<_> = (0..=n).map(column).collect();
    for w in columns.windows(2) {
        let [Some((s, l0, r0)), Some((_, l1, r1))] = w else { continue };
        quad(*s, [l1[0], l0[0], l0[1], l1[1]], false);
        quad(*s, [r0[0], r1[0], r1[1], r0[1]], false);
        quad(*s, [r0[1], r1[1], l1[1], l0[1]], true);
    }
    if h.closed {
        return;
    }
    for (c, first) in [(&columns[0], true), (&columns[n], false)] {
        if leg.ends[usize::from(!first)].is_some() {
            continue;
        }
        if let Some((s, l, r)) = c {
            quad(*s, if first { [l[0], r[0], r[1], l[1]] } else { [r[0], l[0], l[1], r[1]] }, false);
        }
    }
}
