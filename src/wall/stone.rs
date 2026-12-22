// SPDX-FileCopyrightText: Copyright (C) 2026 Finux contributors
// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT

//! The shape of one stone of a dry-stone wall ([`super::fit`] says where it lies): ajh's chipped blocks and coping stones, with the
//! faces nobody sees left out. A block has 8 sides where his had 12, and no back or underside (they lie against the wall's
//! core and the stones below): 34 triangles for 72. Lengths are metres: x along the stone's front, y into the wall, z up from its bed.

use std::fmt::Write as _;

use super::fit::{Key, Kind, Split, Stone, between, key};

type P3 = [f64; 3];

/// A triangle of a stone: its corners, where each is on the stone's surface unrolled flat (m, for its texture), and which way the
/// surface looks there (any length). Triangles that meet at a corner share all three, so the game stores the corner once: a wall
/// with a flat normal a triangle made a hak five times the size.
pub(super) struct Tri {
    pub(super) p: [P3; 3],
    pub(super) uv: [[f64; 2]; 3],
    pub(super) n: [P3; 3],
}

/// A stone's triangles, each block of it with a number from 0 to 1 to pick its look by.
pub(super) fn shape(s: &Stone, pointed: bool) -> Vec<(f64, Vec<Tri>)> {
    let (w, h) = (s.w, s.z1 - s.z0);
    let kind = match s.kind {
        Kind::Face => "body",
        Kind::Tall => "anchor",
        Kind::Head => "head",
        Kind::Cap => "coping",
    };
    let split = match (s.kind, s.split) {
        (Kind::Cap, _) if pointed => "thin-pointed",
        (_, Split::One) => "single",
        (_, Split::Layers) => "layer-two",
        (_, Split::Sides) => "side-two",
        (_, Split::Three) => "offset-three",
    };
    // (Rust writes a negative zero with its sign.)
    let z = |v: f64| v + 0.0;
    let id = key!(Key::of(""), "{w:.5}|{h:.5}|{:.5}|{:.5}|{:.5}|{}|{kind}|{split}", s.depth, z(s.taper), z(s.front), s.variant);
    let chance = |of: &str| id.and(of).random();
    let blocks: Vec<[f64; 4]> = match s.split {
        _ if s.kind == Kind::Cap => return vec![(chance("top"), cap(s, id, pointed))],
        Split::Three if w > 0.24 && h > 0.20 => {
            let (x, z) = (w * (0.58 + 0.07 * id.jitter(1.0)), h * (0.46 + 0.06 * id.and("z").jitter(1.0)));
            vec![[0.0, x, 0.0, h], [x, w, 0.0, z], [x, w, z, h]]
        }
        Split::Layers => {
            let z = h * (0.29 + 0.19 * chance("bed"));
            vec![[0.0, w, 0.0, z], [0.0, w, z, h]]
        }
        Split::Sides => {
            let x = w * (0.35 + 0.25 * chance("split"));
            vec![[0.0, x, 0.0, h], [x, w, 0.0, h]]
        }
        _ => vec![[0.0, w, 0.0, h]],
    };
    blocks
        .into_iter()
        .enumerate()
        .map(|(k, b)| {
            let id = key!(id, "|{k}");
            let mut tris = block(s, id, b);
            tris.iter_mut().flat_map(|t| &mut t.p).for_each(|p| within(s, p));
            (id.and("col").random(), tris)
        })
        .collect()
}

/// Keeps a corner inside the outline the stone was fitted by.
fn within(s: &Stone, p: &mut P3) {
    let margin = 0.004_f64.min(s.w * 0.035);
    let edge = margin - between(s.front, s.taper, (p[1] / s.depth).clamp(0.0, 1.0)) * (1.0 - 2.0 * margin / s.w);
    p[0] = p[0].max(edge).min(s.w - edge);
}

/// A chipped block filling `x0` to `x1`, `z0` to `z1` of stone `s`'s front: its front, the bevel round it and its sides.
fn block(s: &Stone, id: Key, [x0, x1, z0, z1]: [f64; 4]) -> Vec<Tri> {
    let r = |of: &str| id.and(of).random();
    let n = |of: &str, k: usize| key!(id, "{of}{k}");
    let gx = 0.004_f64.min((x1 - x0) * 0.035);
    let gz = 0.0035;
    let (x0, x1, z0, z1) = (x0 + gx, x1 - gx, z0 + gz, z1 - gz);
    let (w, h) = (x1 - x0, z1 - z0);
    let (cx, cz) = ((x0 + x1) / 2.0, (z0 + z1) / 2.0);
    let broken = r("fracture") < 0.20;
    let cut_x = (if broken { 0.055_f64 } else { 0.027 }).min(w * 0.24);
    let cut_z = (if broken { 0.041_f64 } else { 0.021 }).min(h * 0.29);
    let a = |k: usize| 0.18 + 0.82 * n("c", k).random();
    let shift = |k: usize| n("j", k).jitter(0.015_f64.min(h * 0.12)).abs();
    let ring: [[f64; 2]; 8] = [
        [x0 + cut_x * a(0), z0],
        [between(x0, x1, 0.22 + 0.20 * r("b1")), z0 + shift(1)],
        [x1 - cut_x * a(2), z0 + shift(2)],
        [x1, z0 + cut_z * a(3)],
        [x1 - cut_x * a(5), z1],
        [x0 + w * (0.62 + 0.13 * r("midT")), z1 - shift(6)],
        [x0 + cut_x * a(7), z1 - shift(7)],
        [x0, z1 - cut_z * a(8)],
    ];
    let bevel = 0.026_f64.min(h * 0.22).min(w * 0.16);
    let inner: [P3; 8] = std::array::from_fn(|i| {
        let [x, z] = ring[i];
        // The two ends of a chipped corner move in together: apart, they could change places and cross the outline.
        let pair = if i == 3 || i == 7 { i - 1 } else { i };
        [
            between(x, cx, 0.10 + 0.14 * n("shoulder", pair).random()),
            0.001_f64.max(0.007 + n("inner", i).jitter(0.004)),
            between(z, cz, 0.12 + 0.12 * n("shoulderz", pair).random()),
        ]
    });
    let front: [P3; 8] =
        std::array::from_fn(|i| [ring[i][0], 0.002_f64.max(0.005 + bevel * 0.55 + n("outer", i).jitter(0.008)), ring[i][1]]);
    let back: [P3; 8] = std::array::from_fn(|i| [ring[i][0] + s.taper * (2.0 * ring[i][0] / s.w - 1.0), s.depth, ring[i][1]]);
    // The sides unrolled outwards from the front, so the grain runs on over the edges.
    let flat = |p: &P3| [p[0], p[2]];
    let out: [[f64; 2]; 8] = std::array::from_fn(|i| {
        let o = [(ring[i][0] - cx) / w, (ring[i][1] - cz) / h];
        let len = o[0].hypot(o[1]).max(1e-6);
        o.map(|v| v / len)
    });
    let rolled: [[f64; 2]; 8] = std::array::from_fn(|i| [ring[i][0] + out[i][0] * s.depth, ring[i][1] + out[i][1] * s.depth]);
    // The front looks outwards, the sides away from the stone's middle and the edge between them half way: worn, not sawn.
    let looks = |i: usize, side: f64| [out[i][0] * side, side - 1.0, out[i][1] * side];
    type Corner = (P3, [f64; 2], P3);
    let face: [Corner; 8] = std::array::from_fn(|i| (inner[i], flat(&inner[i]), looks(i, 0.12)));
    let edge: [Corner; 8] = std::array::from_fn(|i| (front[i], flat(&front[i]), looks(i, 0.5)));
    let deep: [Corner; 8] = std::array::from_fn(|i| (back[i], rolled[i], looks(i, 1.0)));
    let tri = |c: [Corner; 3]| Tri { p: c.map(|c| c.0), uv: c.map(|c| c.1), n: c.map(|c| c.2) };
    let mut tris = Vec::with_capacity(34);
    tris.extend(ears(&inner).map(|t| tri(t.map(|i| face[i]))));
    for i in 0..8 {
        let j = (i + 1) % 8;
        tris.push(tri([face[i], face[j], edge[j]]));
        tris.push(tri([face[i], edge[j], edge[i]]));
        // (0 to 2 is its underside, on the stones below.)
        if i >= 2 {
            tris.push(tri([edge[i], edge[j], deep[j]]));
            tris.push(tri([edge[i], deep[j], deep[i]]));
        }
    }
    tris
}

/// The six triangles that fill outline `ring` (seen from the front, anticlockwise): its edges are notched, so a plain fan would
/// fold some of them over. The corner that turns most sharply is cut off first, then the next.
fn ears(ring: &[P3; 8]) -> impl Iterator<Item = [usize; 3]> {
    let mut left: Vec<usize> = (0..8).collect();
    let mut out = [[0; 3]; 6];
    for t in &mut out {
        let n = left.len();
        let around = |k: usize| [left[(k + n - 1) % n], left[k], left[(k + 1) % n]];
        let area = |[a, b, c]: [usize; 3]| {
            let [p, q, r] = [ring[a], ring[b], ring[c]];
            (q[0] - p[0]) * (r[2] - p[2]) - (q[2] - p[2]) * (r[0] - p[0])
        };
        let clear = |[a, b, c]: [usize; 3]| {
            left.iter().all(|&o| [a, b, c].contains(&o) || area([a, b, o]) < 0.0 || area([b, c, o]) < 0.0 || area([c, a, o]) < 0.0)
        };
        let worth = |k: usize| if clear(around(k)) { area(around(k)) } else { f64::MIN };
        let k = (0..n).max_by(|&a, &b| worth(a).total_cmp(&worth(b))).unwrap_or(0);
        let [a, b, c] = around(k);
        *t = [a, c, b];
        left.remove(k);
    }
    out.into_iter()
}

/// A coping stone: a slab on edge across the wall, its crest broken, thinner at the ends than in the middle or the other way
/// round. Its underside, on the wall, is left out.
fn cap(s: &Stone, id: Key, pointed: bool) -> Vec<Tri> {
    let (w, h, depth) = (s.w, s.z1 - s.z0, s.depth);
    let r = |of: &str| id.and(of).random();
    // (The first is whole: a wall's height is measured there.)
    let whole = s.variant == 0;
    let top = h * if whole {
        1.0
    } else if pointed {
        0.67 + 0.32 * r("top")
    } else {
        0.71 + 0.28 * r("top")
    };
    let (q0, q1) = (0.004, w - 0.004);
    let cut = 0.035_f64.min(w * 0.28);
    let section = |height: f64, end: &str| -> [[f64; 2]; 7] {
        let e = |of: &str| id.and(end).and(of);
        if pointed {
            let lean = (0.12 + 0.76 * r("slate-lean")) * w;
            let tip = (lean + e("fracture").jitter(0.10) * w).clamp(q0 + 0.09 * w, q1 - 0.09 * w);
            let (low, high) = (0.28 + 0.17 * e("low").random(), 0.48 + 0.22 * e("high").random());
            let right = tip > w * 0.50;
            let chipped = !whole && r("crest-fracture") < 0.29;
            let (near, over) =
                if chipped { (0.26, 0.955 + 0.025 * e("break").random()) } else { (0.44, 0.63 + 0.19 * e("left-chip").random()) };
            [
                [q0, 0.001],
                [q1, 0.001],
                [q1 - 0.009_f64.min(w * 0.09), height * if right { high } else { low }],
                [between(tip, q1, 0.48).clamp(q0, q1), height * (0.61 + 0.19 * e("right-chip").random())],
                [tip, height],
                [between(tip, q0, near).clamp(q0, q1), height * over],
                [q0 + 0.009_f64.min(w * 0.08), height * if right { low } else { high }],
            ]
        } else {
            let lean = e("lean").jitter(0.16) * w;
            let apex = (w * (0.25 + 0.50 * e("apex").random()) + lean).clamp(q0 + cut * 0.45, q1 - cut * 0.45);
            [
                [q0, 0.004],
                [q1, 0.004],
                [q1 - 0.008_f64.min(w * 0.06), height * (0.65 + 0.20 * e("r").random())],
                [q1 - cut * 0.45, height * (0.83 + 0.12 * e("r2").random())],
                [apex, height],
                [q0 + cut * 0.4, height * (0.80 + 0.14 * e("l2").random())],
                [q0 + 0.008_f64.min(w * 0.06), height * (0.63 + 0.23 * e("l").random())],
            ]
        }
    };
    let (front_top, back_top, mid_top) = if whole {
        (top, top * (0.83 + 0.17 * r("rt")), top)
    } else {
        (top * (0.86 + 0.14 * r("ft")), top * (0.83 + 0.17 * r("rt")), top * (0.91 + 0.09 * r("midTop")))
    };
    let widen = |x: f64, by: f64| x + by * (2.0 * x / w - 1.0);
    let f = section(front_top, "front").map(|[x, z]| [widen(x, s.front), 0.005, z]);
    let b = section(back_top, "rear").map(|[x, z]| [widen(x, s.taper), depth - 0.005, z]);
    let flat_mid = section(mid_top, "mid");
    let m: [P3; 7] = std::array::from_fn(|i| {
        let [x, z] = flat_mid[i];
        [widen(x, (s.front + s.taper) / 2.0), depth * 0.5 + key!(id, "depth{i}").jitter(0.027), z]
    });
    let (cf, cb) = ([w / 2.0, 0.003, front_top * 0.51], [w / 2.0, depth - 0.003, back_top * 0.52]);
    // How far round the crest each corner is, for the long sides' texture.
    let mut round = [0.0; 8];
    for i in 0..7 {
        let (p, q) = (flat_mid[i], flat_mid[(i + 1) % 7]);
        round[i + 1] = round[i] + (q[0] - p[0]).hypot(q[1] - p[1]);
    }
    let mut out = Vec::with_capacity(38);
    let mut push = |p: [P3; 3], uv: [[f64; 2]; 3], n: [P3; 3]| {
        let mut p = p;
        p.iter_mut().for_each(|p| within(s, p));
        out.push(Tri { p, uv, n });
    };
    // Its long sides look away from its middle, so its crest is rounded.
    let away: [P3; 7] = std::array::from_fn(|i| {
        let [x, z] = flat_mid[i];
        let o = [(x - w / 2.0) / w, (z / top - 0.45).max(0.0)];
        let len = o[0].hypot(o[1]).max(1e-6);
        [o[0] / len, 0.0, o[1] / len]
    });
    let end = |p: &P3| [p[0], p[2]];
    for i in 0..7 {
        let j = (i + 1) % 7;
        for (p, y) in [([cf, f[j], f[i]], -1.0), ([cb, b[i], b[j]], 1.0)] {
            push(p, p.each_ref().map(end), [[0.0, y, 0.0]; 3]);
        }
        if i == 0 {
            continue;
        }
        let at = |p: &P3, k: usize| [round[k], p[1]];
        for (p, q) in [(&f, &m), (&m, &b)] {
            push([p[i], p[j], q[j]], [at(&p[i], i), at(&p[j], i + 1), at(&q[j], i + 1)], [away[i], away[j], away[j]]);
            push([p[i], q[j], q[i]], [at(&p[i], i), at(&q[j], i + 1), at(&q[i], i)], [away[i], away[j], away[i]]);
        }
    }
    out
}
