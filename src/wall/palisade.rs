// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A palisade: round logs sharpened to a point, set upright side by side in the ground and tied to two rails behind them. Each log
//! stands on the ground under it, so it follows any slope; the rails run straight between bays, as a fence's do.

use std::fmt::Write as _;

use super::Tri;
use super::fence::{Beam, Pitch, Site, beam};
use super::fit::{Key, P2, between, key, left};

type P3 = [f64; 3];

/// How thick (m) a log is, and how far apart their middles are: a little less, so no light shows between new ones.
const LOG: f64 = 0.26;
const EVERY: f64 = 0.25;
/// How far (m) under its own ground a log goes: enough for the downhill side of it on a slope.
const FOOT: f64 = 0.15;
/// How long its point is, as many times as it is thick.
const POINT: f64 = 1.3;
/// The rails' bays: they run straight from one end of a bay to the other.
const BAYS: Pitch = Pitch { apart: 2.1, near: 0.5, hump: 0.12, bow: 0.05 };
/// How far (m) behind the logs' middle the rails are, and how thick they are across and up.
const BEHIND: f64 = 0.19;
const RAIL: [f64; 2] = [0.07, 0.11];
/// Half how wide (m) it is, its rails with it.
pub(super) const HALF: f64 = BEHIND + RAIL[0] / 2.0;

/// Palisade `f`. Worn, some logs have gone, some are broken off and many lean; its rails have come off in places.
pub(super) fn build(f: &Site<'_>, add: &mut dyn FnMut(f64, f64, Tri)) {
    let bays = f.posts(&BAYS);
    for (k, w) in bays.windows(2).enumerate() {
        let [Some(a), Some(b)] = w else { continue };
        let id = key!(f.id("bay"), "{k}");
        let d = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
        let long = d[0].hypot(d[1]);
        let way = d.map(|v| v / long.max(1e-9));
        let l = left(way);
        let n = (long / EVERY).round().max(1.0) as usize;
        let on = |t: f64| [between(a.at[0], b.at[0], t), between(a.at[1], b.at[1], t)];
        let held: Vec<bool> = (0..n).map(|j| (f.held)(on((j as f64 + 0.5) / n as f64))).collect();
        for j in 0..n {
            let mut t = (j as f64 + 0.5) / n as f64;
            if held[j] {
                // (The last before a wall it runs into slides up to its face, so no gap shows.)
                let toward = if j > 0 && !held[j - 1] {
                    -1.0
                } else if j + 1 < n && !held[j + 1] {
                    1.0
                } else {
                    continue;
                };
                let step = 0.02 / long.max(1e-9);
                let room = (0.4 / n as f64 / step) as usize;
                let Some(k) = (1..=room).find(|k| !(f.held)(on(t + toward * step * *k as f64))) else { continue };
                t += toward * step * k as f64;
            }
            log(f, key!(id, "log{j}"), on(t), between(a.s, b.s, t), way, add);
        }
        for (j, level) in [0.28, 0.72].into_iter().enumerate() {
            let id = key!(id, "rail{j}");
            if id.and("gone").random() < 0.25 * f.wear {
                continue;
            }
            let z = |g: f64, end: &str| g + level * f.height + id.and(end).jitter(0.02);
            let end = |p: P2, g: f64, e: &str| [p[0] - l[0] * BEHIND, p[1] - l[1] * BEHIND, z(g, e)];
            // (A rail higher than the wall it runs into would lie on it: it ends at its face.)
            let (from, to) = (clear(f, a.at, b.at), clear(f, b.at, a.at));
            if (to[0] - from[0]).hypot(to[1] - from[1]) < 0.3 {
                continue;
            }
            let ends = [end(from, a.ground, "a"), end(to, b.ground, "b")];
            let look = id.and("look").random();
            let mid = [0, 1, 2].map(|c| f64::midpoint(ends[0][c], ends[1][c]));
            // (In halves, each in its own part of the model, as a fence's rails are.)
            for (h, ends) in [[ends[0], mid], [mid, ends[1]]].into_iter().enumerate() {
                let s = between(a.s, b.s, if h == 0 { 0.25 } else { 0.75 });
                let r = Beam { ends, l: [l[0], l[1], 0.0], size: [RAIL; 2], sides: 4, capped: [false; 2] };
                beam(id, &r, &mut |t| add(s, look, t));
            }
        }
    }
}

/// The first place from `p` towards `q` that no wall it runs into stands on.
fn clear(f: &Site<'_>, p: P2, q: P2) -> P2 {
    let steps = ((q[0] - p[0]).hypot(q[1] - p[1]) / 0.05).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|k| k as f64 / steps as f64)
        .map(|t| [between(p[0], q[0], t), between(p[1], q[1], t)])
        .find(|c| !(f.held)(*c))
        .unwrap_or(q)
}

/// One log at `on`, `s` metres along, the fence's line running `way` there.
fn log(f: &Site<'_>, id: Key, on: P2, s: f64, way: P2, add: &mut dyn FnMut(f64, f64, Tri)) {
    let r = |of: &str| id.and(of);
    if r("gone").random() < 0.10 * f.wear {
        return;
    }
    let Some(g) = (f.ground)(on) else { return };
    let thick = LOG * (1.0 + r("thick").jitter(0.15));
    let broken = r("broken").random() < 0.18 * f.wear;
    let whole = f.height - f.worn.drop(s) * 0.6 + r("high").jitter(0.04 + 0.05 * f.wear);
    let high = if broken { whole * (0.35 + 0.4 * r("at").random()) } else { whole };
    let lean = [r("lean").jitter(0.010 + 0.07 * f.wear), r("tip").jitter(0.010 + 0.10 * f.wear)];
    let l = left(way);
    let at = |z: f64| {
        let [u, v] = lean.map(|v| v * z.max(0.0));
        [on[0] + way[0] * u + l[0] * v, on[1] + way[1] * u + l[1] * v, g + z]
    };
    // (Turned at random, so the logs' sides don't line up.)
    let (sin, cos) = r("turn").jitter(std::f64::consts::PI).sin_cos();
    let turned: P3 = [l[0] * cos - l[1] * sin, l[0] * sin + l[1] * cos, 0.0];
    let look = r("look").random();
    let size = [thick, thick * (1.0 + r("deep").jitter(0.08))];
    let neck = if broken { high } else { high - thick * POINT };
    let shaft = Beam { ends: [at(-FOOT), at(neck)], l: turned, size: [size, size.map(|v| v * 0.96)], sides: 7, capped: [false, broken] };
    beam(id, &shaft, &mut |t| add(s, look, t));
    if !broken {
        let tip = Beam { ends: [at(neck), at(high)], l: turned, size: [size.map(|v| v * 0.96), [0.012; 2]], sides: 7, capped: [false; 2] };
        beam(id, &tip, &mut |t| add(s, look, t));
    }
}
