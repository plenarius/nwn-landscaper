// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Ivy on a wall or fence: it roots here and there along the foot and climbs, in clumps with bare wall between them while there is
//! little of it, and over the top once there is a lot. Sprays of the game's own ivy leaves lie on both faces, smaller and in single
//! strands where it is still climbing, over a few bare stems.

use std::fmt::Write as _;

use super::fence::{Beam, beam};
use super::fit::{Key, Leg, P2, add as plus, between, key, left, mul};
use super::hedge::beside;
use super::wear::{Wear, cloud, smooth};
use super::{REPEAT, Style, Tri, Wall, across, join};

type P3 = [f64; 3];

/// A mass of its leaves, a strand of them, and its stems.
pub(crate) const IVY: [(&str, f64); 3] = [("tno01_ivy01", 0.0), ("tno01_ivy03", 0.0), ("trm02_bark01", 0.0)];
/// How far (m) one spray is from the next along a wall, and up it.
const EVERY: f64 = 0.25;
const ROW: f64 = 0.22;
/// How far apart (m) it may have rooted.
const ROOTS: f64 = 0.55;

/// A stretch of wall and what it stands on.
pub(super) struct Site<'a> {
    pub(super) w: &'a Wall,
    pub(super) legs: &'a [Leg],
    pub(super) seed: u32,
    pub(super) worn: &'a Wear,
    pub(super) ground: &'a dyn Fn(P2) -> Option<f64>,
    /// Whether another wall stands there, so high.
    pub(super) held: &'a dyn Fn(P2, f64) -> bool,
}

impl Site<'_> {
    /// How high (m) it has climbed at `p` of the wall's line, on its `side`: over the wall's height, it hangs over the top.
    fn climbed(&self, p: P2, side: f64) -> f64 {
        let amount = f64::from(self.w.ivy);
        let clump = 0.8 * cloud(self.w.seed ^ 31, 1.7, [p[0], p[1], 0.0]) + 0.2 * cloud(self.w.seed ^ 37, 0.6, [p[0], p[1], side * 3.0]);
        let from = 0.66 - 0.44 * amount;
        smooth(from, from + 0.26, clump) * f64::from(self.w.height) * (0.75 + 0.6 * amount)
    }
}

/// The ivy of `h`: `add` gets how far along each triangle is, which of [`IVY`] it has, and the triangle (its texture as metres).
pub(super) fn build(h: &Site<'_>, add: &mut dyn FnMut(f64, usize, Tri)) {
    let height = f64::from(h.w.height);
    let face = |up: f64| join::face_at(h.w, up);
    let open = h.w.style.fence();
    let id = key!(Key::of("ivy|"), "{}|", h.seed);
    let rows = (height / ROW).ceil().max(1.0) as usize;
    for (k, leg) in h.legs.iter().enumerate() {
        let id = key!(id, "{k}|");
        for side in [1.0, -1.0] {
            let by = |up: f64| side * (face(up) + 0.02);
            let reach = |end: usize| leg.ends[end].map_or(0.0, |c| c.reach(by(0.0)));
            let (from, to) = (-reach(0), leg.line.len + reach(1));
            let n = ((to - from) / EVERY).ceil().max(1.0) as usize;
            for i in 0..n {
                for j in 0..rows {
                    let id = key!(id, "{side}|{i}|{j}");
                    let r = |of: &str| id.and(of);
                    let s = between(from, to, ((i as f64 + 0.5 + r("s").jitter(0.45)) / n as f64).clamp(0.0, 1.0));
                    let on = s.clamp(0.0, leg.line.len);
                    let (mid, _) = leg.line.at(on);
                    let up = (j as f64 + 0.35 + r("z").jitter(0.4)) * ROW;
                    let left_to_climb = h.climbed(mid, side) - up;
                    let along = leg.from + on;
                    if left_to_climb < 0.0 || up > height - h.worn.drop(along) - 0.04 {
                        continue;
                    }
                    let Some(g) = (h.ground)(mid) else { continue };
                    let (p, t) = beside(leg, s, by(up) + side * (0.02 + 0.05 * r("off").random()));
                    if (h.held)(p, up) {
                        continue;
                    }
                    let l = mul(left(t), side);
                    // (Young at its edge: small, or one strand reaching up.)
                    let old = smooth(0.0, 0.5, left_to_climb);
                    let strand = r("strand").random() < 0.75 - 0.6 * old;
                    let spray = Spray {
                        at: [p[0], p[1], g + up],
                        out: [l[0], l[1], 0.10],
                        wide: [t[0], t[1], 0.0],
                        half: between(0.15, 0.22, old) * (1.0 + r("size").jitter(0.2)),
                        strand,
                        back: open,
                    };
                    lay(id, &spray, &mut |texture, tri| add(along, texture, tri));
                }
            }
        }
        // Over the top, where it has got so far.
        let n = (leg.line.len / (EVERY * 0.8)).ceil().max(1.0) as usize;
        for i in 0..n {
            let id = key!(id, "top{i}");
            let r = |of: &str| id.and(of);
            let s = ((i as f64 + 0.5 + r("s").jitter(0.4)) / n as f64) * leg.line.len;
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let (mid, t) = leg.line.at(s);
            let along = leg.from + s;
            let over = h.climbed(mid, side) - height;
            let top = height - h.worn.drop(along);
            let Some(g) = (h.ground)(mid) else { continue };
            if over < 0.0 || (h.held)(mid, top) {
                continue;
            }
            let l = mul(left(t), side);
            let p = plus(mid, mul(l, face(top) * r("x").random() * 0.8));
            let lean = if open { 0.9 } else { 0.45 };
            // (A rough wall's top is uneven: in among its loose rocks, not over them.)
            let settle = match h.w.style {
                Style::Rough => -0.12,
                Style::Coursed => 0.03,
                _ => 0.0,
            };
            let spray = Spray {
                at: [p[0], p[1], g + top + settle],
                out: [l[0] * lean, l[1] * lean, 1.0],
                wide: [t[0], t[1], 0.0],
                half: 0.17 + 0.10 * r("size").random() + (0.10 * over).min(0.06),
                strand: false,
                back: true,
            };
            lay(id, &spray, &mut |texture, tri| add(along, texture, tri));
        }
        stems(h, id, leg, &face, add);
    }
}

/// The bare stems it climbs by, each from a root at the foot.
fn stems(h: &Site<'_>, id: Key, leg: &Leg, face: &dyn Fn(f64) -> f64, add: &mut dyn FnMut(f64, usize, Tri)) {
    let height = f64::from(h.w.height);
    let n = (leg.line.len / ROOTS).floor() as usize;
    for (side, k) in [1.0, -1.0].into_iter().flat_map(|side| (0..n).map(move |k| (side, k))) {
        let id = key!(id, "stem{side}|{k}");
        let mut s = (k as f64 + 0.5 + id.and("s").jitter(0.4)) / n as f64 * leg.line.len;
        let high = h.climbed(leg.line.at(s).0, side).min(height) * 0.8;
        if high < 0.35 {
            continue;
        }
        let steps = (high / 0.3).ceil() as usize;
        let mut last: Option<P3> = None;
        for j in 0..=steps {
            let up = high * j as f64 / steps as f64;
            let along = leg.from + s.clamp(0.0, leg.line.len);
            let (p, t) = beside(leg, s.clamp(0.0, leg.line.len), side * (face(up) + 0.008));
            let Some(g) = (h.ground)(leg.line.at(s.clamp(0.0, leg.line.len)).0) else { break };
            if up > height - h.worn.drop(along) || (h.held)(p, up) {
                break;
            }
            let at = [p[0], p[1], g + up - if j == 0 { 0.06 } else { 0.0 }];
            if let Some(from) = last {
                let thick = |j: usize| 0.028 - 0.018 * j as f64 / steps as f64;
                let size = [[thick(j - 1); 2], [thick(j); 2]];
                let b = Beam { ends: [from, at], l: [t[0], t[1], 0.0], size, sides: 3, capped: [false; 2] };
                beam(id, &b, &mut |tri| add(along, 2, tri));
            }
            last = Some(at);
            s += key!(id, "way{j}").jitter(0.12);
        }
    }
}

/// A spray of leaves: its middle, the way it looks, the way along the wall, half how wide it is (m), whether it is one strand and
/// whether its back shows.
pub(crate) struct Spray {
    pub(crate) at: P3,
    pub(crate) out: P3,
    pub(crate) wide: P3,
    pub(crate) half: f64,
    pub(crate) strand: bool,
    pub(crate) back: bool,
}

/// Lays `spray`, a flat picture with its top up the wall, turned and slanted a little its own way.
pub(crate) fn lay(id: Key, spray: &Spray, add: &mut dyn FnMut(usize, Tri)) {
    let r = |of: &str| id.and(of);
    let norm = |v: P3| {
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        v.map(|c| c / len)
    };
    let cross = |a: P3, b: P3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let (out, wide) = (norm(spray.out), norm(spray.wide));
    let high = {
        let h = cross(out, wide);
        if h[2] < 0.0 { h.map(|c| -c) } else { h }
    };
    let lean = [r("a").jitter(0.22), r("b").jitter(0.18)];
    let (sin, cos) = r("turn").jitter(if spray.strand { 0.5 } else { 0.8 }).sin_cos();
    let axis = |x: f64, y: f64| norm([0, 1, 2].map(|k| wide[k] * x + high[k] * y + out[k] * (lean[0] * x + lean[1] * y)));
    let (u, v) = (axis(cos, sin), axis(-sin, cos));
    // (A strand is the middle of its picture; mirrored as often as not.)
    let (u0, u1, half_wide) = if spray.strand { (0.24, 0.72, spray.half * 0.5) } else { (0.0, 1.0, spray.half) };
    let (u0, u1) = if r("mirror").random() < 0.5 { (u0, u1) } else { (u1, u0) };
    let corner = |x: f64, y: f64| {
        let p = [0, 1, 2].map(|k| spray.at[k] + u[k] * x * half_wide + v[k] * y * spray.half);
        // (Lit as a tuft: its rim looks out to its own side.)
        let n = [0, 1, 2].map(|k| out[k] + 0.4 * (u[k] * x + v[k] * y) + if k == 2 { 0.25 } else { 0.0 });
        (p, [between(u0, u1, (x + 1.0) / 2.0) * REPEAT, (y + 1.0) / 2.0 * REPEAT], n)
    };
    let c = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
    let texture = usize::from(spray.strand);
    for t in [[0, 1, 2], [0, 2, 3]] {
        let t = t.map(|k| &c[k]);
        let n = across(t.map(|c| c.0));
        let t = if (0..3).map(|k| n[k] * out[k]).sum::<f64>() < 0.0 { [t[0], t[2], t[1]] } else { t };
        add(texture, (t.map(|c| c.0), t.map(|c| c.1), t.map(|c| c.2)));
        if spray.back {
            // (The game draws one side of a triangle.)
            let t = [t[0], t[2], t[1]];
            add(texture, (t.map(|c| c.0), t.map(|c| c.1), t.map(|c| [c.2[0], c.2[1], c.2[2].max(0.5)])));
        }
    }
}
