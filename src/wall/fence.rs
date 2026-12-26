// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Wooden fences on a wall's line: split rails between posts, pales on two rails, or rods woven between stakes (wattle). Posts stand
//! upright on the ground under them, one at every corner and end, and what hangs between two of them runs straight from one to the
//! other: they stand closer where the ground or the line bends, so it neither floats nor digs in.

use std::fmt::Write as _;

use super::fit::{Key, Line, P2, between, key, left};
use super::wear::Wear;
use super::{Style, Tri, across, iron, palisade, split};

type P3 = [f64; 3];

/// The game's weathered timber; the last is for what is round, wattle's rods and stakes.
pub(super) const WOOD: [(&str, f64); 3] = [("twc03_wood02", 0.5), ("tno01_wood04", 0.3), ("ttd01_wood04", 0.2)];
/// How much finer than a wall's stones (as many times) a timber's grain is.
const GRAIN: f64 = 1.6;
/// How a fence's posts are spaced (m).
pub(super) struct Pitch {
    /// The furthest one stands from the next, and the nearest.
    pub(super) apart: f64,
    pub(super) near: f64,
    /// How far the ground, and the fence's line, may be off the straight between two.
    pub(super) hump: f64,
    pub(super) bow: f64,
}

const POSTS: Pitch = Pitch { apart: 2.1, near: 0.5, hump: 0.12, bow: 0.05 };
/// How deep (m) a post stands in the ground.
pub(super) const FOOT: f64 = 0.35;

/// How far (m) a fence's faces are from its middle.
pub(super) const HALF: f64 = 0.06;

/// A fence's stretch and what it stands on.
pub(super) struct Site<'a> {
    pub(super) line: &'a Line,
    pub(super) height: f64,
    /// How high (m) over the area's ground its own is: the top of the low wall it stands on.
    pub(super) lift: f64,
    pub(super) seed: u32,
    /// How broken down it is, 0 to 1, and where its top has sunk.
    pub(super) wear: f64,
    pub(super) worn: &'a Wear,
    /// Whether a gate's post stands at its start and its end, in place of its own.
    pub(super) hung: [bool; 2],
    /// Whether another wall meets it there (told only to a fence on a low wall).
    pub(super) met: [bool; 2],
    pub(super) ground: &'a dyn Fn(P2) -> Option<f64>,
    /// Whether a wall or hedge it runs into stands there.
    pub(super) held: &'a dyn Fn(P2) -> bool,
}

/// Where a post stands: how far along, the place, the way the line runs there and the ground's height.
#[derive(Clone, Copy)]
pub(super) struct Post {
    pub(super) s: f64,
    pub(super) at: P2,
    pub(super) way: P2,
    pub(super) ground: f64,
}

/// A length of wood from `a` to `b` (its middle at each end), its section `side` by `up` metres at each end: `side` along `l`.
pub(crate) struct Beam {
    pub(crate) ends: [P3; 2],
    pub(crate) l: P3,
    pub(crate) size: [[f64; 2]; 2],
    /// How many sides it has; four: sawn or split, its faces flat.
    pub(crate) sides: usize,
    /// Whether its ends show.
    pub(crate) capped: [bool; 2],
}

fn unit(v: P3) -> P3 {
    let len = dot(v, v).sqrt().max(1e-9);
    v.map(|c| c / len)
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Adds `beam`, its grain along it, each from its own piece of the texture (`id`).
pub(crate) fn beam(id: Key, b: &Beam, add: &mut dyn FnMut(Tri)) {
    let along = unit([0, 1, 2].map(|k| b.ends[1][k] - b.ends[0][k]));
    let side = unit([0, 1, 2].map(|k| b.l[k] - along[k] * dot(b.l, along)));
    let up = cross(along, side);
    let long = (0..3).map(|k| (b.ends[1][k] - b.ends[0][k]).powi(2)).sum::<f64>().sqrt();
    let from = [id.and("u").random() * 3.0, id.and("v").random() * 3.0];
    let square = b.sides == 4;
    let out = |j: usize| {
        let a = (j as f64 + if square { 0.5 } else { 0.0 }) / b.sides as f64 * std::f64::consts::TAU;
        // (Four sides: its corners, as far out as its section is wide.)
        let by = if square { std::f64::consts::SQRT_2 } else { 1.0 };
        [a.cos() * by, a.sin() * by]
    };
    let corner = |end: usize, j: usize| {
        let (o, [w, h]) = (out(j), b.size[end]);
        [0, 1, 2].map(|k| b.ends[end][k] + side[k] * o[0] * w / 2.0 + up[k] * o[1] * h / 2.0)
    };
    let looks = |j: usize| {
        let o = out(j);
        [0, 1, 2].map(|k| side[k] * o[0] + up[k] * o[1])
    };
    let mut round = 0.0;
    for j in 0..b.sides {
        let q = [corner(0, j), corner(0, j + 1), corner(1, j + 1), corner(1, j)];
        let wide = (0..3).map(|k| (q[1][k] - q[0][k]).powi(2)).sum::<f64>().sqrt();
        let uv = [[round, 0.0], [round + wide, 0.0], [round + wide, long], [round, long]].map(|c| [0, 1].map(|k| c[k] * GRAIN + from[k]));
        round += wide;
        let n = if square { [across([q[0], q[1], q[2]]); 4] } else { [looks(j), looks(j + 1), looks(j + 1), looks(j)] };
        for [x, y, z] in [[0, 1, 2], [0, 2, 3]] {
            add(([q[x], q[y], q[z]], [uv[x], uv[y], uv[z]], [n[x], n[y], n[z]]));
        }
    }
    for end in (0..2).filter(|e| b.capped[*e]) {
        let n = along.map(|v| if end == 0 { -v } else { v });
        for j in 1..b.sides - 1 {
            let t = if end == 0 { [0, j + 1, j] } else { [0, j, j + 1] };
            add((t.map(|j| corner(end, j)), t.map(|j| [0, 1].map(|k| out(j)[k] * b.size[end][k] * GRAIN / 2.0 + from[k])), [n; 3]));
        }
    }
}

impl Site<'_> {
    pub(super) fn id(&self, of: &str) -> Key {
        key!(Key::of("fence|"), "{}|{of}|", self.seed)
    }

    pub(super) fn post(&self, s: f64) -> Option<Post> {
        let (at, way) = self.line.at(s);
        Some(Post { s, at, way, ground: (self.ground)(at)? })
    }

    /// Its posts in order along it; None where there is no ground. A ring's last is its first again.
    pub(super) fn posts(&self, pitch: &Pitch) -> Vec<Option<Post>> {
        let len = self.line.len;
        let mut stops = vec![0.0];
        stops.extend(self.line.corners.iter().filter(|c| **c > 1e-6 && **c < len - 1e-6));
        stops.push(len);
        let mut out = vec![self.post(0.0)];
        for w in stops.windows(2) {
            let n = ((w[1] - w[0]) / pitch.apart).ceil().max(1.0) as usize;
            for k in 0..n {
                let at = |k: usize| w[0] + (w[1] - w[0]) * k as f64 / n as f64;
                self.between(at(k), at(k + 1), pitch, &mut out);
                out.push(self.post(at(k + 1)));
            }
        }
        out
    }

    /// Adds the posts it takes from `a` to `b` metres along for the ground and the line to stay near the straight between two.
    fn between(&self, a: f64, b: f64, pitch: &Pitch, out: &mut Vec<Option<Post>>) {
        if b - a < 2.0 * pitch.near {
            return;
        }
        // (A hair inside: at a corner the line's direction is neither leg's.)
        let (Some(p), Some(q)) = (self.post(a), self.post(b)) else { return self.halve(a, b, pitch, out) };
        let off = (1..8).any(|k| {
            let t = f64::from(k) / 8.0;
            let Some(m) = self.post(between(a, b, t)) else { return true };
            let on = [between(p.at[0], q.at[0], t), between(p.at[1], q.at[1], t)];
            (m.at[0] - on[0]).hypot(m.at[1] - on[1]) > pitch.bow || (m.ground - between(p.ground, q.ground, t)).abs() > pitch.hump
        });
        if off {
            self.halve(a, b, pitch, out);
        }
    }

    fn halve(&self, a: f64, b: f64, pitch: &Pitch, out: &mut Vec<Option<Post>>) {
        let m = (a + b) / 2.0;
        self.between(a, m, pitch, out);
        out.push(self.post(m));
        self.between(m, b, pitch, out);
    }

    /// Adds its posts, `wide` across and as high as it is and `over`, `off` to the left of its line, each leaning as it is worn; `add` gets how far along, the look
    /// and a triangle.
    pub(super) fn stand(&self, posts: &[Option<Post>], [wide, over, off]: P3, round: bool, add: &mut dyn FnMut(f64, f64, Tri)) {
        let n = posts.len();
        for (k, p) in posts.iter().enumerate() {
            let Some(p) = p else { continue };
            // (A ring's last post is its first.)
            let gate = (k == 0 && self.hung[0]) || (k == n - 1 && (self.hung[1] || self.line.closed));
            if gate || (self.held)(p.at) {
                continue;
            }
            let id = key!(self.id("post"), "{k}");
            let r = |of: &str| id.and(of);
            let lean = [r("lean").jitter(0.015 + 0.13 * self.wear), r("tip").jitter(0.015 + 0.09 * self.wear)];
            let high = self.height + over + r("high").jitter(0.02 + 0.05 * self.wear);
            let l = left(p.way);
            let at = |z: f64| {
                let [u, v] = lean.map(|v| v * z.max(0.0));
                [p.at[0] + p.way[0] * u + l[0] * (v + off), p.at[1] + p.way[1] * u + l[1] * (v + off), p.ground + z]
            };
            let size = [wide * (1.0 + r("size").jitter(0.10)), wide * (1.0 + r("deep").jitter(0.10))];
            let (sin, cos) = r("turn").jitter(if round { 1.0 } else { 0.08 }).sin_cos();
            let turned = [l[0] * cos - l[1] * sin, l[0] * sin + l[1] * cos, 0.0];
            let look = r("look").random();
            // Its head is weathered to a blunt point.
            let (neck, head) = (high - 0.035, [size[0] * 0.55, size[1] * 0.55]);
            let sides = if round { 6 } else { 4 };
            let shaft = Beam { ends: [at(-FOOT), at(neck)], l: turned, size: [size, size.map(|v| v * 0.95)], sides, capped: [false; 2] };
            let top = Beam { ends: [at(neck), at(high)], l: turned, size: [size.map(|v| v * 0.95), head], sides, capped: [false, true] };
            for b in [shaft, top] {
                beam(id, &b, &mut |t| add(p.s, look, t));
            }
        }
    }
}

/// Fence `f` of `style`: `add` gets how far along each triangle is, a number from 0 to 1 to pick its look by, and the triangle.
pub(super) fn build(f: &Site<'_>, style: Style, add: &mut dyn FnMut(f64, f64, Tri)) {
    match style {
        Style::Picket => picket(f, add),
        Style::Wattle => wattle(f, add),
        Style::Zigzag => split::zigzag(f, add),
        Style::Buck => split::buck(f, add),
        Style::Iron => iron::build(f, add),
        Style::Palisade => palisade::build(f, add),
        _ => rails(f, add),
    }
}

/// The ends of a stretch from post `a` to `b`, `z` over the ground at each and `off` to the left of the line between them.
fn span(a: &Post, b: &Post, z: [f64; 2], off: f64) -> [P3; 2] {
    let l = left(way(a, b));
    let end = |p: &Post, z: f64| [p.at[0] + l[0] * off, p.at[1] + l[1] * off, p.ground + z];
    [end(a, z[0]), end(b, z[1])]
}

fn way(a: &Post, b: &Post) -> P2 {
    let d = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
    let len = d[0].hypot(d[1]).max(1e-9);
    d.map(|v| v / len)
}

/// Split rails let into posts: two of them on a low fence, four on a high one. Worn, some have gone and some hang by one end.
fn rails(f: &Site<'_>, add: &mut dyn FnMut(f64, f64, Tri)) {
    let posts = f.posts(&POSTS);
    f.stand(&posts, [0.13, 0.0, 0.0], false, add);
    let n = if f.height < 0.95 {
        2
    } else if f.height < 1.5 {
        3
    } else {
        4
    };
    for (k, w) in posts.windows(2).enumerate() {
        let [Some(a), Some(b)] = w else { continue };
        for j in 0..n {
            let id = key!(f.id("rail"), "{k}|{j}");
            let r = |of: &str| id.and(of);
            if r("gone").random() < 0.22 * f.wear {
                continue;
            }
            // (The highest a hand under the posts' heads, the lowest a foot off the ground.)
            let level = between(0.28 * f.height, f.height - 0.12, f64::from(j) / f64::from(n - 1));
            let mut z = [level + r("a").jitter(0.03), level + r("b").jitter(0.03)];
            let fallen = r("fallen").random() < 0.28 * f.wear;
            let mut off = r("off").jitter(0.012);
            if fallen {
                let end = usize::from(r("end").random() < 0.5);
                z[end] = 0.05;
                off = if r("side").random() < 0.5 { 0.10 } else { -0.10 };
            }
            let size = ["s", "t"].map(|e| [0.055 + r(e).and("w").jitter(0.012), 0.115 + r(e).and("h").jitter(0.022)]);
            let l = left(way(a, b));
            let ends = span(a, b, z, off);
            // (Split, not sawn: it bows a little, and is thickest in the middle.)
            let mid =
                [0, 1, 2].map(|k| (ends[0][k] + ends[1][k]) / 2.0 + if k == 2 { r("sag").jitter(0.012) - 0.02 * f.wear } else { 0.0 });
            let thick = [(size[0][0] + size[1][0]) / 1.9, (size[0][1] + size[1][1]) / 1.9];
            let look = r("look").random();
            let tilt = r("tilt").jitter(0.25);
            let l = [l[0], l[1], tilt];
            for (h, b) in [
                Beam { ends: [ends[0], mid], l, size: [size[0], thick], sides: 4, capped: [fallen, false] },
                Beam { ends: [mid, ends[1]], l, size: [thick, size[1]], sides: 4, capped: [false, fallen] },
            ]
            .iter()
            .enumerate()
            {
                let at = between(a.s, b_s(w), if h == 0 { 0.25 } else { 0.75 });
                beam(id, b, &mut |t| add(at, look, t));
            }
        }
    }
}

/// How far along the second of two posts is.
fn b_s(w: &[Option<Post>]) -> f64 {
    w[1].map_or(0.0, |p| p.s)
}

/// Pointed pales nailed to two rails, the posts behind them. Worn, some have gone, some are broken off and some lean.
fn picket(f: &Site<'_>, add: &mut dyn FnMut(f64, f64, Tri)) {
    const WIDE: f64 = 0.095;
    const EVERY: f64 = 0.145;
    let posts = f.posts(&POSTS);
    // (Behind the rails, so no pale stands in one.)
    f.stand(&posts, [0.11, -0.10, -0.045], false, add);
    for (k, w) in posts.windows(2).enumerate() {
        let [Some(a), Some(b)] = w else { continue };
        let id = key!(f.id("bay"), "{k}");
        let way = way(a, b);
        let l = left(way);
        let long = (b.at[0] - a.at[0]).hypot(b.at[1] - a.at[1]);
        for (j, level) in [0.24, 0.76].into_iter().enumerate() {
            let id = key!(id, "rail{j}");
            let z = level * f.height + id.and("z").jitter(0.01);
            let ends = span(a, b, [z; 2], 0.0);
            let look = id.and("look").random();
            let b = Beam { ends, l: [l[0], l[1], 0.0], size: [[0.045, 0.085]; 2], sides: 4, capped: [false; 2] };
            // (Cut in the middle: each half is in its own part of the model.)
            let mid = [0, 1, 2].map(|k| (ends[0][k] + ends[1][k]) / 2.0);
            for (h, ends) in [[ends[0], mid], [mid, ends[1]]].into_iter().enumerate() {
                let at = between(a.s, b_s(w), if h == 0 { 0.25 } else { 0.75 });
                beam(id, &Beam { ends, ..b }, &mut |t| add(at, look, t));
            }
        }
        let n = (long / EVERY).round().max(1.0) as usize;
        for j in 0..n {
            let id = key!(id, "pale{j}");
            let r = |of: &str| id.and(of);
            if r("gone").random() < 0.20 * f.wear {
                continue;
            }
            let t = (j as f64 + 0.5) / n as f64;
            let on = [between(a.at[0], b.at[0], t), between(a.at[1], b.at[1], t)];
            let Some(under) = (f.ground)(on) else { continue };
            if (f.held)(on) {
                continue;
            }
            let g = between(a.ground, b.ground, t);
            let broken = r("broken").random() < 0.16 * f.wear;
            let high = f.height * if broken { 0.35 + 0.45 * r("at").random() } else { 1.0 } + r("high").jitter(0.012 + 0.03 * f.wear);
            let lean = r("lean").jitter(0.012 + 0.10 * f.wear);
            // (On the rails' outer face, clear of the ground.)
            let (front, back) = (0.022 + 0.022, 0.022);
            let wide = WIDE * (1.0 + r("wide").jitter(0.12)) / 2.0;
            let foot = (under - g).max(-0.06) + 0.05;
            // Its outline from the foot up, its head cut to a point (a broken one's slantwise).
            let slant = r("slant").jitter(0.06);
            let mut outline: Vec<P2> = vec![[-wide, foot], [wide, foot]];
            if broken {
                outline.extend([[wide, high + slant], [-wide, high - slant]]);
            } else {
                outline.extend([[wide, high - 0.07], [0.0, high], [-wide, high - 0.07]]);
            }
            let place = |[u, z]: P2, out: f64| {
                let u = u + lean * (z - f.height / 2.0);
                [on[0] + way[0] * u + l[0] * out, on[1] + way[1] * u + l[1] * out, g + z]
            };
            let from = [r("u").random() * 3.0, r("v").random() * 3.0];
            let uv = |c: P2| [0, 1].map(|k| c[k] * GRAIN + from[k]);
            let look = r("look").random();
            let s = between(a.s, b_s(w), t);
            let mut push = |p: [P3; 3], c: [P2; 3]| add(s, look, (p, c.map(uv), [across(p); 3]));
            for j in 1..outline.len() - 1 {
                let c = [outline[0], outline[j], outline[j + 1]];
                let c = [c[0], c[2], c[1]];
                push(c.map(|c| place(c, front)), c);
                let c = [c[0], c[2], c[1]];
                push(c.map(|c| place(c, back)), c);
            }
            for j in 1..outline.len() {
                let (p, q) = (outline[j], outline[(j + 1) % outline.len()]);
                let edge = |c: P2| [c[0] + 0.022, c[1]];
                push([place(p, back), place(q, back), place(q, front)], [p, q, edge(q)]);
                push([place(p, back), place(q, front), place(p, front)], [p, edge(q), edge(p)]);
            }
        }
    }
}

/// Rods woven in and out of stakes, each row the other way round from the one under it. Worn, its top rows have gone in places.
fn wattle(f: &Site<'_>, add: &mut dyn FnMut(f64, f64, Tri)) {
    const STAKES: Pitch = Pitch { apart: 0.42, ..POSTS };
    const ROW: f64 = 0.060;
    const THICK: f64 = 0.064;
    /// How far (m) a rod passes from the stakes' middles.
    const WEAVE: f64 = 0.034;
    let posts = f.posts(&STAKES);
    f.stand(&posts, [0.055, 0.10, 0.0], true, add);
    let rows = ((f.height - 0.02) / ROW).floor().max(1.0) as usize;
    let n = posts.len();
    for j in 0..rows {
        let id = key!(f.id("rod"), "{j}");
        // Where it passes stake `k`, and its height there.
        let pass = |k: usize| -> Option<(P3, P3)> {
            let p = posts[k]?;
            let l = left(p.way);
            // (A ring's last stake is its first: with an odd number of bays the rod runs straight past there.)
            let ring = f.line.closed && (k == 0 || k == n - 1);
            let side = if ring {
                0.0
            } else if (k + j).is_multiple_of(2) {
                WEAVE
            } else {
                -WEAVE
            };
            let near = key!(id, "{}", if ring { 0 } else { k });
            let z = 0.03 + (j as f64 + 0.5) * ROW + near.jitter(0.007);
            Some(([p.at[0] + l[0] * side, p.at[1] + l[1] * side, p.ground + z], [l[0], l[1], 0.0]))
        };
        // (Every few bays a rod ends and another takes over, thicker or thinner.)
        let gone = |k: usize| {
            let (Some(p), Some(q)) = (posts[k], posts[k + 1]) else { return true };
            let high = (j as f64 + 1.0) * ROW;
            high > f.height - f.worn.drop((p.s + q.s) / 2.0) || key!(id, "end{k}").and("gone").random() < 0.05 * f.wear
        };
        for k in (0..n - 1).filter(|k| !gone(*k)) {
            let (Some((a, l)), Some((b, m)), Some(p), Some(q)) = (pass(k), pass(k + 1), posts[k], posts[k + 1]) else { continue };
            let s = (p.s + q.s) / 2.0;
            let rod = key!(id, "{}", (k + j * 3) / 5);
            let thick = THICK * (1.0 + rod.and("t").jitter(0.22));
            let look = rod.and("look").random();
            let mid = [0, 1, 2].map(|c| (l[c] + m[c]) / 2.0);
            // (Three sides, shaded round: there are hundreds of them. An end shows only where the next one is missing.)
            let capped = [k == 0 || gone(k - 1), k == n - 2 || gone(k + 1)];
            let b = Beam { ends: [a, b], l: mid, size: [[thick * 0.8, thick * 1.15]; 2], sides: 3, capped };
            beam(rod, &b, &mut |t| add(s, look, t));
        }
    }
}
