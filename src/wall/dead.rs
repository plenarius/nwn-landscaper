// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A dead hedge: cut branches laid lengthwise between two rows of stakes. The branches are timber, shaded round, over a dark core
//! nothing shows through; bare twigs and withered leaves, flat cut-out pictures, stand out of them.

use std::fmt::Write as _;

use super::Tri;
use super::fence::{Beam, FOOT, beam};
use super::fit::{Key, Leg, between, key, left};
use super::hedge::{Inside, Site, Spot, beside, core, lay};

/// Its branches, the game's bark and weathered timber; its twigs, leaves and the dark behind them.
pub(super) const BRUSH: [(&str, f64); 3] = [("tno01_bark02", 0.5), ("twc03_wood02", 0.3), ("tno01_bark04", 0.2)];
pub(super) const SPRAYS: [(&str, f64); 3] = [("trm02_branch02", 0.68), ("trm02_treefol04", 0.32), ("ttf02_grass01", 0.0)];
/// How far (m) its faces are from its middle, and its stakes.
pub(super) const HALF: f64 = 0.30;
const STAKES: f64 = 0.29;
/// From stake to stake (m), from one row of branches to the next and from one branch to the next in it.
const APART: f64 = 0.85;
const ROW: f64 = 0.10;
const EVERY: f64 = 0.62;
/// How far (m) under the stakes' tops the brush is piled.
const UNDER: f64 = 0.10;
/// How much of it is twigs: one each so many metres of each side, and of its top.
const TWIGS: f64 = 0.30;
/// How wide (m) a spray of them is at most.
const SPRAY: f64 = 0.80;

/// What `add` gets of a piece: how far along it is, a number to pick its texture by (None: the dark behind), and a triangle.
type Add<'a> = dyn FnMut(f64, Option<f64>, Tri) + 'a;

/// Dead hedge `h`; `twig` gets the same of its sprays and its inside.
pub(super) fn build(h: &Site<'_>, repeat: f64, add: &mut Add<'_>, twig: &mut Add<'_>) {
    let id = key!(Key::of("dead|"), "{}|", h.seed);
    for (k, leg) in h.legs.iter().enumerate() {
        let id = key!(id, "{k}|");
        let inside = Inside { face: |_| HALF, inset: 0.10, under: UNDER, dark: true };
        core(h, leg, &inside, &mut |s, _, t| twig(s, None, t));
        stakes(h, leg, id, add);
        branches(h, leg, id, add);
        twigs(h, leg, id, repeat, twig);
    }
}

/// How high its brush is `s` metres along the stretch.
fn top(h: &Site<'_>, s: f64) -> f64 {
    h.height - UNDER - h.worn.drop(s)
}

fn stakes(h: &Site<'_>, leg: &Leg, id: Key, add: &mut Add<'_>) {
    let len = leg.line.len;
    for side in [1.0, -1.0] {
        let by = side * STAKES;
        // (From corner to corner of its own side; one stands in each, the next leg's first.)
        let reach = |end: usize| leg.ends[end].map_or(-0.06, |c| c.reach(by));
        let (from, to) = (-reach(0), len + reach(1));
        let n = ((to - from) / APART).ceil().max(1.0) as usize;
        for k in 0..if leg.ends[1].is_some() || h.closed { n } else { n + 1 } {
            let id = key!(id, "stake{side}|{k}");
            let r = |of: &str| id.and(of);
            let (p, t) = beside(leg, between(from, to, k as f64 / n as f64), by);
            let Some(g) = (h.ground)(p) else { continue };
            if (h.held)(p, 0.0) {
                continue;
            }
            let l = left(t);
            let lean = [r("lean").jitter(0.03 + 0.12 * h.wear), side * (0.02 + 0.05 * h.wear * r("out").random())];
            let high = h.height + r("high").jitter(0.05);
            let at = |z: f64| {
                let [u, v] = lean.map(|v| v * z.max(0.0));
                [p[0] + t[0] * u + l[0] * v, p[1] + t[1] * u + l[1] * v, g + z]
            };
            let thick = 0.065 * (1.0 + r("thick").jitter(0.2));
            let (sin, cos) = r("turn").jitter(1.0).sin_cos();
            let b = Beam {
                ends: [at(-FOOT), at(high)],
                l: [cos, sin, 0.0],
                size: [[thick; 2], [thick * 0.8; 2]],
                sides: 5,
                capped: [false, true],
            };
            let look = r("look").random();
            let s = leg.from + between(from, to, k as f64 / n as f64).clamp(0.0, len);
            beam(id, &b, &mut |t| add(s, Some(look), t));
        }
    }
}

fn branches(h: &Site<'_>, leg: &Leg, id: Key, add: &mut Add<'_>) {
    let len = leg.line.len;
    // One from `s` to either side, `by` from the middle and `up` over the ground.
    let mut one = |id: Key, s: f64, by: f64, up: f64| {
        let r = |of: &str| id.and(of);
        let reach = |end: usize| leg.ends[end].map_or(0.05, |c| c.reach(by) + 0.05);
        let half = (0.35 + 0.45 * r("long").random()) * if h.wear > 0.0 { 1.0 - 0.2 * h.wear } else { 1.0 };
        let stray = if r("stray").random() < 0.12 + 0.18 * h.wear { r("far").random() * 0.16 } else { 0.0 };
        // (Most lie along it, some every way.)
        let steep = if r("steep").random() < 0.55 { 0.07 } else { 0.30 } + 0.08 * h.wear;
        let point = |way: f64, of: &str| {
            let at =
                (s + way * half).clamp(-reach(0) - r(of).and("cut").random() * 0.05, len + reach(1) + r(of).and("cut").random() * 0.05);
            let (p, t) = beside(leg, at, by + r(of).jitter(0.04) + if way > 0.0 { by.signum() * stray } else { 0.0 });
            let g = (h.ground)(p)?;
            // (Its ends lie no lower than the ground, and no higher than the pile.)
            Some(([p[0], p[1], g + (up + r(of).and("z").jitter(steep)).clamp(0.02, h.height)], t))
        };
        let along = s.clamp(0.0, len);
        let (Some((a, t)), Some((b, _))) = (point(-1.0, "a"), point(1.0, "b")) else { return };
        if (h.held)([f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])], up) {
            return;
        }
        let thick = 0.040 + 0.075 * r("thick").random().powi(3);
        let size = if r("turned").random() < 0.5 { [thick, thick * 0.5] } else { [thick * 0.5, thick] }.map(|v| [v; 2]);
        let l = left(t);
        let look = r("look").random();
        // (An edge outwards; the face opposite, against the dark inside, isn't seen but near the top.)
        let hidden = up < top(h, leg.from + along) - 0.25;
        let l = [l[0] * by.signum(), l[1] * by.signum(), 0.0];
        let mut n = 0;
        beam(id, &Beam { ends: [a, b], l, size, sides: 3, capped: [true; 2] }, &mut |t| {
            if !(hidden && (n == 2 || n == 3)) {
                add(leg.from + along, Some(look), t);
            }
            n += 1;
        });
    };
    let rows = ((h.height - UNDER) / ROW).ceil().max(1.0) as usize;
    for side in [1.0, -1.0] {
        let face = side * (HALF - 0.045);
        let reach = |end: usize| leg.ends[end].map_or(0.0, |c| c.reach(face));
        let (from, to) = (-reach(0), len + reach(1));
        let n = ((to - from) / EVERY).ceil().max(1.0) as usize;
        for j in 0..rows {
            for i in 0..n {
                let id = key!(id, "{side}|{j}|{i}");
                let s = between(from, to, (i as f64 + 0.5 + id.and("s").jitter(0.5)) / n as f64);
                let up = (j as f64 + 0.5 + id.and("up").jitter(0.4)) * ROW;
                if up < top(h, leg.from + s.clamp(0.0, len)) {
                    one(id, s, face, up);
                }
            }
        }
    }
    // Its top, heaped in the middle.
    let n = (len / (EVERY * 0.8)).ceil().max(1.0) as usize;
    for i in 0..n {
        for j in 0..4 {
            let id = key!(id, "top{i}|{j}");
            let x = (f64::from(j) - 1.5) / 1.5;
            let s = between(0.0, len, (i as f64 + 0.5 + id.and("s").jitter(0.5)) / n as f64);
            one(id, s, x * (HALF - 0.07), top(h, leg.from + s) + 0.05 * (1.0 - x * x) + id.and("up").jitter(0.03));
        }
    }
}

fn twigs(h: &Site<'_>, leg: &Leg, id: Key, repeat: f64, add: &mut Add<'_>) {
    let len = leg.line.len;
    let n = (len / TWIGS).ceil().max(1.0) as usize;
    for i in 0..n {
        for (j, x) in [1.0, -1.0, 0.0].into_iter().enumerate() {
            let id = key!(id, "twig{i}|{j}");
            let r = |of: &str| id.and(of);
            // (None reaches far past an open end: a gate swings there.)
            let clear = |end: usize| if leg.ends[end].is_some() || h.closed { 0.0 } else { 0.35_f64.min(len / 2.0) };
            let s = between(clear(0), len - clear(1), (i as f64 + 0.5 + r("s").jitter(0.45)) / n as f64);
            let along = leg.from + s;
            let most = top(h, along);
            let up = if x == 0.0 { most - 0.1 } else { between(0.22, (most - 0.2).max(0.22), r("up").random()) };
            let (p, t) = beside(leg, s, x * (HALF + 0.01) + if x == 0.0 { r("x").jitter(0.12) } else { 0.0 });
            let Some(g) = (h.ground)(p) else { continue };
            if (h.held)(p, up) {
                continue;
            }
            let l = left(t);
            let out = if x == 0.0 { [l[0] * r("tip").jitter(0.6), l[1] * r("tip").jitter(0.6), 1.0] } else { [l[0] * x, l[1] * x, 0.35] };
            let spray = SPRAY * between(0.65, 1.0, r("wide").random());
            let spot = Spot { s: along, at: [p[0], p[1], g + up], out, wide: [t[0], t[1], 0.0], edge: x == 0.0 || up > most - 0.4 };
            let look = r("look").random();
            lay(h, id, &spot, spray, repeat, &mut |s, _, t| add(s, Some(look), t));
        }
    }
}
