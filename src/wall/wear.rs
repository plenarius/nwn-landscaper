// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What years do to a wall. Worn, its top has slumped here and there, some of its coping is gone and stones lie at its foot;
//! never low enough to walk over, and whole at its ends, corners, gates and where other walls meet it. Mossy, moss grows on it in
//! patches, most on what looks up and near the ground: how much is worked out here for each corner of its mesh, and the shader
//! draws it (`ls_ms_fs`, shared.rs), so it costs no triangles. The idea of both is ajh's.

use std::fmt::Write as _;

use super::fit::{Key, Line, P2, key};
use super::rough::{Boulder, boulder};
use super::{Ground, Tri, Wall};
use crate::models::Flat;

/// Notches are this far (m) apart, one a stretch of it at most.
const EVERY: f64 = 3.5;
/// The most of its height a wall loses.
const MOST: f64 = 0.5;
/// How near (m) an end, a corner or a joint a wall is whole, and how far from it it may be as worn as anywhere.
const WHOLE: [f64; 2] = [0.4, 1.4];

pub(super) fn smooth(from: f64, to: f64, v: f64) -> f64 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A place where the top has slumped.
struct Notch {
    at: f64,
    half: f64,
    deep: f64,
}

/// How worn one stretch of a wall is.
pub(super) struct Wear {
    amount: f64,
    id: Key,
    len: f64,
    closed: bool,
    whole: Vec<f64>,
    notches: Vec<Notch>,
}

impl Wear {
    /// Stretch `line` of `w`; `joints` are where other walls meet it, in the line's metres.
    pub(super) fn of(w: &Wall, line: &Line, seed: u32, joints: &[P2]) -> Wear {
        let amount = f64::from(w.wear);
        let id = key!(Key::of("wear|"), "{seed}|");
        let mut whole = line.corners.clone();
        if !line.closed {
            whole.extend([0.0, line.len]);
        }
        whole.extend(joints.iter().filter_map(|p| {
            let far = |k: usize| (line.points[k][0] - p[0]).hypot(line.points[k][1] - p[1]);
            let k = (0..line.points.len()).min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
            (far(k) < 1.0).then_some(line.along[k])
        }));
        let n = if amount > 0.0 { (line.len / EVERY).ceil() as usize } else { 0 };
        let notches = (0..n)
            .filter_map(|k| {
                let r = |of: &str| key!(id, "{of}{k}").random();
                (r("gone") < 0.2 + 0.8 * amount).then(|| Notch {
                    at: (k as f64 + 0.15 + 0.7 * r("at")) / n as f64 * line.len,
                    half: (0.5 + 1.3 * r("half")) * (0.4 + 0.6 * amount),
                    deep: f64::from(w.height) * MOST * amount * (0.45 + 0.55 * r("deep")),
                })
            })
            .collect();
        Wear { amount, id, len: line.len, closed: line.closed, whole, notches }
    }

    pub(super) fn whole(&self) -> bool {
        self.notches.is_empty()
    }

    fn apart(&self, a: f64, b: f64) -> f64 {
        let d = (a - b).abs();
        if self.closed { d.min(self.len - d) } else { d }
    }

    /// How worn it may be `s` metres along: 0 where it is whole.
    fn free(&self, s: f64) -> f64 {
        self.whole.iter().map(|w| smooth(WHOLE[0], WHOLE[1], self.apart(*w, s))).fold(1.0, f64::min)
    }

    /// How much (m) lower its top is `s` metres along.
    pub(super) fn drop(&self, s: f64) -> f64 {
        let deepest = |n: &Notch| n.deep * (1.0 - self.apart(n.at, s) / n.half).max(0.0).powf(0.7);
        self.notches.iter().map(deepest).fold(0.0, f64::max) * self.free(s)
    }

    /// Whether the stone on top `s` metres along, the one called `name`, has gone.
    pub(super) fn gone(&self, s: f64, name: &str) -> bool {
        self.drop(s) > 0.03 || (self.free(s) > 0.5 && key!(self.id, "top{name}").random() < 0.28 * self.amount)
    }

    /// The stones that came off it, for `add` (how far along, a number to pick its look by, a triangle): some lie in the notches,
    /// each on the top there, `top` metres over the ground; the others at its foot, on `ground`. `sides`: how many each has.
    pub(super) fn rubble(
        &self,
        line: &Line,
        sides: usize,
        top: &dyn Fn(f64) -> f64,
        ground: &dyn Fn(P2) -> Option<f64>,
        held: &dyn Fn(P2, f64) -> bool,
        add: &mut dyn FnMut(f64, f64, Tri),
    ) {
        let round = |s: f64| if self.closed { s.rem_euclid(self.len) } else { s.clamp(0.0, self.len) };
        for (k, n) in self.notches.iter().enumerate() {
            let mut lay = |id: Key, s: f64, off: f64, size: f64, on_top: bool| {
                let (p, t) = line.at(s);
                let at = [p[0] - t[1] * off, p[1] + t[0] * off];
                let Some(g) = ground(if on_top { p } else { at }) else { return };
                let up = if on_top { top(s) } else { 0.0 };
                if held(at, up) {
                    return;
                }
                let (sin, cos) = id.and("turn").jitter(1.5).sin_cos();
                let t = [t[0] * cos - t[1] * sin, t[0] * sin + t[1] * cos];
                let b = Boulder {
                    at,
                    t,
                    foot: g + up - 0.09 - 0.2 * size,
                    long: size * (1.0 + 0.5 * id.and("long").random()),
                    deep: size * 0.45,
                    high: size * (0.35 + 0.35 * id.and("high").random()),
                    lean: [id.and("tip").jitter(0.35), id.and("lean").jitter(0.35)],
                    sides,
                };
                boulder(id, &b, &mut |look, tri| add(s, look, tri));
            };
            // On the broken top, two abreast.
            let mut s = n.at - n.half;
            for j in 0.. {
                if s > n.at + n.half {
                    break;
                }
                for side in [-1.0, 1.0] {
                    let id = key!(self.id, "top{k}|{j}|{side}");
                    let on = round(s + id.and("s").jitter(0.05));
                    if self.drop(on) > 0.05 && id.and("there").random() < 0.8 {
                        lay(id, on, side * (0.10 + id.and("off").jitter(0.05)), 0.15 + 0.12 * id.and("size").random(), true);
                    }
                }
                s += 0.20;
            }
            // At its foot, fewer the further out.
            for j in 0..(n.half * n.deep * 45.0 * self.free(n.at)).round() as usize {
                let id = key!(self.id, "foot{k}|{j}");
                let s = n.at + id.and("s").jitter(n.half * 1.1);
                if !self.closed && !(0.0..=self.len).contains(&s) {
                    continue;
                }
                let side = if id.and("side").random() < 0.5 { -1.0 } else { 1.0 };
                let off = 0.50 + 0.65 * id.and("off").random().powi(2);
                lay(id, round(s), side * off, 0.16 + 0.20 * id.and("size").random(), false);
            }
        }
    }
}

/// A number from 0 to 1 that changes smoothly over about `every` metres.
pub(super) fn cloud(seed: u32, every: f64, p: [f64; 3]) -> f64 {
    let q = p.map(|v| v / every);
    let (cell, t) = (q.map(f64::floor), q.map(|v| smooth(0.0, 1.0, v - v.floor())));
    let knot = |dx: i64, dy: i64, dz: i64| {
        let c = [cell[0] as i64 + dx, cell[1] as i64 + dy, cell[2] as i64 + dz].map(|v| v as u32);
        let mut h = seed ^ 0x9e37_79b9;
        for v in c {
            h = (h ^ v).wrapping_mul(0x0100_0193);
            h ^= h >> 15;
            h = h.wrapping_mul(0x2c1b_3c6d);
            h ^= h >> 12;
        }
        f64::from(h) / f64::from(u32::MAX)
    };
    let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let row = |dy, dz| mix(knot(0, dy, dz), knot(1, dy, dz), t[0]);
    mix(mix(row(0, 0), row(1, 0), t[1]), mix(row(0, 1), row(1, 1), t[1]), t[2])
}

/// How much moss, of `amount` in all, grows on each corner of `f`, a part of wall `w`'s model (0 to 1, in steps the export's text keeps short).
pub(super) fn moss(w: &Wall, amount: f32, f: &Flat, ground: &Ground<'_>) -> Vec<f32> {
    let [ox, oy] = w.points[0];
    let amount = f64::from(amount);
    let one = |p: [f32; 3], n: [f32; 3]| {
        let up = ground(p[0], p[1]).map_or(1.0, |g| f64::from(p[2] - g));
        let q = [p[0] - ox, p[1] - oy, p[2]].map(f64::from);
        let patch = 0.65 * cloud(w.seed, 1.3, q) + 0.35 * cloud(w.seed ^ 7, 0.4, q);
        // (North is y: the shaded side has a little more.)
        let likes = patch + 0.38 * f64::from(n[2]) + 0.30 * (1.0 - smooth(0.0, 0.55, up)) + 0.10 * f64::from(n[1]);
        let grown = ((likes - 1.05 + 0.85 * amount) / 0.6).clamp(0.0, 1.0);
        ((grown * 50.0).round() / 50.0) as f32
    };
    f.mesh.positions.iter().zip(&f.normals).map(|(p, n)| one(*p, *n)).collect()
}
