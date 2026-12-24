// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The low wall an iron fence may stand on: two courses of dressed blocks, their edges cut back so each shows, under slabs that
//! stick out a little on both sides. It runs with the ground as every wall's courses do.

use std::fmt::Write as _;

use super::corner::miter;
use super::fit::{Key, Leg, P2, add as plus, between, key, left, mul};
use super::wear::{cloud, smooth};
use super::{Ground, Tri, Wall, across};
use crate::models::Flat;

type P3 = [f64; 3];

/// What it is of, the same stone as a gate's pillars and here and there a browner block: dressed from one quarry.
/// The last is for what lichen has grown over ([`of`]).
pub(super) const DRESSED: [(&str, f64); 3] = [("tts01_stone18", 0.85), ("ttf01_rock00", 0.15), ("tts02_rock00", 0.0)];
/// How far (m) from its open end a post on it stands.
pub(super) const IN: f64 = 0.10;
/// How high (m) it stands out of the ground, and how high the fence on it must at least be with it.
pub(super) const HIGH: f64 = 0.45;
pub(super) const WITH_FENCE: f32 = 1.0;
/// How far (m) its faces are from its middle, and its slabs'.
pub(super) const HALF: f64 = 0.15;
const SLAB: f64 = 0.19;
/// Where its courses start and end over the ground: the lowest is mostly in it.
const COURSES: [[f64; 2]; 2] = [[-0.45, 0.18], [0.18, 0.37]];
/// About how long (m) a block and a slab are.
const BLOCK: f64 = 0.5;
const LONG: f64 = 0.75;
/// How far behind its faces what closes its joints is, and how often (m) that is cut.
const BEHIND: f64 = 0.03;
const STEP: f64 = 0.4;

/// A place on a leg: `s` metres along it, or `past` a joint or an end there, whose cut is mitred at a corner.
#[derive(Clone, Copy)]
struct Cut {
    s: f64,
    past: f64,
}

struct Site<'a> {
    leg: &'a Leg,
    ground: &'a dyn Fn(P2) -> Option<f64>,
}

impl Site<'_> {
    /// The point at `c`, `by` metres to the left of the middle and `up` over the ground there.
    fn point(&self, c: Cut, by: f64, up: f64) -> Option<P3> {
        let line = &self.leg.line;
        let end = if c.s <= 0.0 { Some(0) } else { (c.s >= line.len).then_some(1) };
        let (p, t) = line.at(c.s);
        let off = end.and_then(|e| self.leg.ends[e].map(|k| miter(t, k, e, by))).unwrap_or_else(|| mul(left(t), by));
        let at = plus(plus(p, off), mul(t, c.past));
        let g = (self.ground)(line.at((c.s + c.past).clamp(0.0, line.len)).0)?;
        Some([at[0], at[1], g + up])
    }

    /// Where its joints are: `n` pieces, or fewer when `bonded`, the first and last then half as long again.
    fn joints(&self, id: Key, long: f64, bonded: bool) -> Vec<f64> {
        let len = self.leg.line.len;
        let n = (len / long).floor().max(1.0);
        let shift = if bonded { 0.5 } else { 0.0 };
        let mut out = vec![0.0];
        for j in 1..n as usize {
            let at = (j as f64 + shift + id.and("joint").and(&j.to_string()).jitter(0.12)) / n;
            if at < 1.0 - shift / n - 1e-9 {
                out.push(at * len);
            }
        }
        out.push(len);
        out
    }
}

/// Leg `leg` of it, worn by `wear` (0 to 1): `add` gets how far along the whole line each triangle is, a number from 0 to 1 to pick
/// its look by (None: what is behind its joints), and the triangle.
pub(super) fn build(
    leg: &Leg,
    closed: bool,
    seed: u32,
    wear: f64,
    ground: &dyn Fn(P2) -> Option<f64>,
    add: &mut dyn FnMut(f64, Option<f64>, Tri),
) {
    let site = Site { leg, ground };
    let id = key!(Key::of("plinth|"), "{seed}|{:.2}|", leg.from);
    for (row, [z0, z1]) in COURSES.into_iter().enumerate() {
        for side in [1.0, -1.0] {
            let id = key!(id, "{row}|{side}|");
            for (k, w) in site.joints(id, BLOCK, row == 1).windows(2).enumerate() {
                block(&site, key!(id, "{k}"), [w[0], w[1]], [z0, z1], side, wear, add);
            }
        }
    }
    for (k, w) in site.joints(key!(id, "slabs"), LONG, false).windows(2).enumerate() {
        slab(&site, key!(id, "slab{k}"), [w[0], w[1]], wear, add);
    }
    core(&site, add);
    for end in (0..2).filter(|e| !closed && leg.ends[*e].is_none()) {
        shut(&site, key!(id, "end{end}"), end, add);
    }
}

/// Quad `q` (in order round it) that looks towards `out`, `uv` its texture as metres.
fn quad(q: [Option<P3>; 4], uv: [P2; 4], out: P3, add: &mut dyn FnMut(Tri)) {
    let [Some(a), Some(b), Some(c), Some(d)] = q else { return };
    let q = [a, b, c, d];
    for t in [[0, 1, 2], [0, 2, 3]] {
        let n = across(t.map(|k| q[k]));
        let t = if (0..3).map(|k| n[k] * out[k]).sum::<f64>() < 0.0 { [t[0], t[2], t[1]] } else { t };
        add((t.map(|k| q[k]), t.map(|k| uv[k]), [across(t.map(|k| q[k])); 3]));
    }
}

/// Which way the leg's left is at `s`.
fn out(site: &Site<'_>, s: f64) -> P2 {
    left(site.leg.line.at(s).1)
}

/// The face of a block from `a` to `b` metres along and `z0` to `z1` up, on its `side`: flat, its edges cut back to the joints.
fn block(site: &Site<'_>, id: Key, [a, b]: [f64; 2], [z0, z1]: [f64; 2], side: f64, wear: f64, add: &mut dyn FnMut(f64, Option<f64>, Tri)) {
    let edge = |of: &str| 0.010 + (0.006 + 0.034 * wear * id.and(of).and("worn").random()) * id.and(of).random();
    let (face, joint) = (side * (HALF + id.and("out").jitter(0.004 + 0.012 * wear)), side * (HALF - 0.014));
    let [ea, eb, e0, e1] = ["a", "b", "low", "high"].map(edge);
    // (The lowest one's foot is in the ground.)
    let foot = z0 < 0.0;
    let rim = [(a, 0.0, z0), (b, 0.0, z0), (b, 0.0, z1), (a, 0.0, z1)];
    let flat = [(a, ea, z0 + if foot { 0.0 } else { e0 }), (b, -eb, z0 + if foot { 0.0 } else { e0 }), (b, -eb, z1 - e1), (a, ea, z1 - e1)];
    let from = [id.and("u").random() * 3.0, id.and("v").random() * 3.0];
    let look = id.and("look").random();
    let at = |(s, past, z): (f64, f64, f64), by: f64| site.point(Cut { s, past }, by, z);
    let uv = |(s, past, z): (f64, f64, f64)| [s + past + from[0], z + from[1]];
    let l = mul(out(site, f64::midpoint(a, b)), side);
    let mut push = |t: Tri| add(site.leg.from + f64::midpoint(a, b), Some(look), t);
    quad(flat.map(|c| at(c, face)), flat.map(uv), [l[0], l[1], 0.0], &mut push);
    for k in (0..4).filter(|k| *k > 0 || !foot) {
        let j = (k + 1) % 4;
        let q = [at(rim[k], joint), at(rim[j], joint), at(flat[j], face), at(flat[k], face)];
        quad(q, [uv(rim[k]), uv(rim[j]), uv(flat[j]), uv(flat[k])], [l[0], l[1], 0.0], &mut push);
    }
}

/// A slab from `a` to `b` metres along, over both faces: its top's edges are worn off, and its ends cut back to the joints.
fn slab(site: &Site<'_>, id: Key, [a, b]: [f64; 2], wear: f64, add: &mut dyn FnMut(f64, Option<f64>, Tri)) {
    let (low, off) = (COURSES[1][1], id.and("off").jitter(0.003 + 0.022 * wear));
    let round = 0.014 + 0.022 * wear * id.and("round").random();
    // Worn, it has settled at one end or the other, and to one side.
    let sunk = ["a", "b"].map(|e| 0.022 * wear * id.and(e).and("sunk").random());
    let tip = id.and("tip").jitter(0.06 * wear);
    // Its section from under one side over the top to under the other: how far left, and how high.
    let half = [(HALF - 0.02, low), (SLAB, low), (SLAB, HIGH - round), (SLAB - 1.6 * round, HIGH)];
    let section: Vec<P2> = half.iter().map(|(x, z)| [*x, *z]).chain(half.iter().rev().map(|(x, z)| [-x, *z])).collect();
    let in_by = |c: P2, by: f64| [c[0] - by * c[0].signum(), if c[1] > low { c[1] - by } else { c[1] }];
    let cut = 0.010 + 0.008 * wear;
    // (At an end or a corner it stays where it is: only there do two meet.)
    let shift = |s: f64| if s <= 0.0 || s >= site.leg.line.len { 0.0 } else { off };
    let ring = |s: f64, past: f64, by: f64| -> Vec<Option<P3>> {
        let down = |c: P2| if c[1] > low && shift(s) != 0.0 { sunk[usize::from(s > a)] - tip * c[0] } else { 0.0 };
        section.iter().map(|c| in_by(*c, by)).map(|c| site.point(Cut { s, past }, c[0] + shift(s), c[1] - down(c))).collect()
    };
    let rings = [(a, 0.0, 0.009), (a, cut, 0.0), (b, -cut, 0.0), (b, 0.0, 0.009)];
    let from = [id.and("u").random() * 3.0, id.and("v").random() * 3.0];
    // (Never the browner one: a row of them shows from far off.)
    let look = 0.8 * id.and("look").random();
    let l = out(site, f64::midpoint(a, b));
    for w in rings.windows(2) {
        let (p, q) = (ring(w[0].0, w[0].1, w[0].2), ring(w[1].0, w[1].1, w[1].2));
        let mut round = 0.0;
        for k in 0..section.len() - 1 {
            let (c, d) = (section[k], section[k + 1]);
            let wide = (d[0] - c[0]).hypot(d[1] - c[1]);
            let (u0, u1) = (w[0].0 + w[0].1 + from[0], w[1].0 + w[1].1 + from[0]);
            let uv = [[u0, round], [u1, round], [u1, round + wide], [u0, round + wide]].map(|c| [c[0], c[1] + from[1]]);
            round += wide;
            let n = [d[1] - c[1], c[0] - d[0]];
            let s = site.leg.from + f64::midpoint(a, b);
            quad([p[k], q[k], q[k + 1], p[k + 1]], uv, [l[0] * n[0], l[1] * n[0], n[1]], &mut |t| add(s, Some(look), t));
        }
    }
}

/// What is behind the joints, in the dark: where the ground bends under a block its neighbours stand a little off it.
fn core(site: &Site<'_>, add: &mut dyn FnMut(f64, Option<f64>, Tri)) {
    let len = site.leg.line.len;
    let n = (len / STEP).ceil().max(1.0) as usize;
    let s = |k: usize| len * k as f64 / n as f64;
    for k in 0..n {
        for side in [1.0, -1.0] {
            let by = side * (HALF - BEHIND);
            let at = |s: f64, z: f64| site.point(Cut { s, past: 0.0 }, by, z);
            let [z0, z1] = [COURSES[0][0], HIGH - 0.04];
            let q = [at(s(k), z0), at(s(k + 1), z0), at(s(k + 1), z1), at(s(k), z1)];
            let uv = [[s(k), z0], [s(k + 1), z0], [s(k + 1), z1], [s(k), z1]];
            let l = mul(out(site, f64::midpoint(s(k), s(k + 1))), side);
            quad(q, uv, [l[0], l[1], 0.0], &mut |t| add(site.leg.from + s(k), None, t));
        }
    }
}

/// Its open end `end`: the courses' and the slab's.
fn shut(site: &Site<'_>, id: Key, end: usize, add: &mut dyn FnMut(f64, Option<f64>, Tri)) {
    let s = if end == 0 { 0.0 } else { site.leg.line.len };
    let (_, t) = site.leg.line.at(s);
    let looks = mul(t, if end == 0 { -1.0 } else { 1.0 });
    let from = [id.and("u").random() * 3.0, id.and("v").random() * 3.0];
    let (joint, slab) = (HALF - 0.014, SLAB - 0.009);
    // Half how wide each is at its foot and its top, and how high those are (the slab's last: its worn edge).
    let faces = [
        (joint, joint, COURSES[0]),
        (joint, joint, COURSES[1]),
        (slab, slab, [COURSES[1][1], HIGH - 0.023]),
        (slab, slab - 0.022, [HIGH - 0.023, HIGH - 0.009]),
    ];
    for (k, (half, top, [z0, z1])) in faces.into_iter().enumerate() {
        let c = [[-half, z0], [half, z0], [top, z1], [-top, z1]];
        let q = c.map(|c| site.point(Cut { s, past: 0.0 }, c[0], c[1]));
        let look = key!(id, "{}", k.min(2)).and("look").random();
        quad(q, c.map(|c| [c[0] + from[0], c[1] + from[1]]), [looks[0], looks[1], 0.0], &mut |t| {
            add(site.leg.from + between(0.0, site.leg.line.len, end as f64), Some(look), t);
        });
    }
}

/// Which of [`DRESSED`] a block whose look is `look` is of, on a fence worn by `wear`: the older, the more lichen.
pub(super) fn of(look: f64, wear: f64) -> usize {
    if look < 0.45 * wear { 2 } else { usize::from(look > DRESSED[0].1) }
}

/// How much darker (percent) weather has made the stone of a fence worn by `wear`.
pub(super) fn tone(wear: f32) -> i16 {
    -(30.0 * wear).round() as i16
}

/// What has grown on `f`, a part of the stone under or beside iron fence `w`, by its corners: moss, more of it the older it is, and
/// where there is none (less than 0) rust washed off the bars onto its slabs.
pub(super) fn aged(w: &Wall, f: &Flat, ground: &Ground<'_>) -> Vec<f32> {
    let [ox, oy] = w.points[0];
    let moss = if w.base { w.moss } else { 0.0 };
    let stain = |p: &[f32; 3]| {
        let up = ground(p[0], p[1]).map_or(0.0, |g| f64::from(p[2] - g));
        let much = cloud(w.seed ^ 41, 0.7, [p[0] - ox, p[1] - oy, 0.0].map(f64::from));
        let on = if w.base { smooth(0.15, 0.40, up) * (1.0 - smooth(0.55, 0.75, up)) } else { 0.0 };
        -((f64::from(w.wear) * on * (0.10 + 0.42 * much) * 50.0).round() / 50.0) as f32
    };
    let grown = super::wear::moss(w, moss.max(0.5 * w.wear), f, ground);
    f.mesh.positions.iter().zip(grown).map(|(p, v)| if v > 0.1 { v } else { stain(p) }).collect()
}

/// How far (m) its faces are from its middle `up` metres over the ground.
pub(super) fn face_at(up: f64) -> f64 {
    if up < COURSES[1][1] { HALF } else { SLAB }
}
