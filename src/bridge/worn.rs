// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What years break on a bridge (its `age`'s `wear`): boards gone, snapped and uneven, rails off or hanging by one end, posts
//! leaning, a rope bridge's slats and ties missing, a stone one's parapets broken down. Only what is seen: the deck is walked as
//! before, so no two boards beside each other go, nor those at its ends. Its stains, moss and ivy are ageing.rs's.

use std::fmt::Write as _;

use super::{
    COARSE_M, FINE_M, Frame, LIFT, Mesh, PARAPET_HIGH, PLANK_THICK, RAIL_HIGH, RAIL_SPAN, SLAT_EVERY, SLAT_LONG, SLAT_THICK, Textures, dot,
    sweep,
};
use crate::wall::fit::{Key, key};
use crate::wall::rough::{Boulder, boulder};

/// A board's width along the bridge (m): the game's plank texture has nine in its 2 m.
const BOARD: f32 = 2.0 / 9.0;
/// A parapet breaks by blocks this long and courses this high (m).
const BLOCK: f32 = 0.36;
const COURSE: f32 = 0.17;

/// How worn a bridge is (0 to 1), and which way.
#[derive(Clone, Copy)]
pub(super) struct Worn {
    pub(super) by: f32,
    pub(super) id: Key,
}

impl Worn {
    pub(super) fn of(age: crate::ageing::Age) -> Option<Worn> {
        (age.wear > 0.0).then(|| Worn { by: age.wear, id: key!(Key::of("bridge|"), "{}|", age.seed) })
    }
}

/// `id`'s number `of`, 0 to 1, or from `-by` to `by`.
fn random(id: Key, of: &str) -> f32 {
    id.and(of).random() as f32
}
fn jitter(id: Key, of: &str, by: f32) -> f32 {
    id.and(of).jitter(f64::from(by)) as f32
}

/// The bridge's middle line's length, half its width, and its deck's top along it.
pub(super) struct Deck<'a> {
    pub(super) len: f32,
    pub(super) half: f32,
    pub(super) top: &'a dyn Fn(f32) -> f32,
}

/// One board across the bridge, from `s0` to `s1` along it and between the first and last of `ts` across it, its top at `top(s, t)`.
fn board(m: &mut Mesh, f: &Frame<'_>, texture: &str, [s0, s1]: [f32; 2], ts: &[f32], thick: f32, top: &dyn Fn(f32, f32) -> f32) {
    let turned = f.deck.is_some_and(|d| d.1);
    let uv = |s: f32, t: f32| if turned { [t / FINE_M, s / FINE_M] } else { [s / FINE_M, t / FINE_M] };
    let at = |s: f32, t: f32, down: f32| f.at(s, t, top(s, t) - down);
    let mid = (s0 + s1) / 2.0;
    for w in ts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let laid = [uv(s0, a), uv(s1, a), uv(s1, b), uv(s0, b)];
        for (down, out) in [(0.0, 1.0), (thick, -1.0)] {
            m.quad_uv(texture, [at(s0, a, down), at(s1, a, down), at(s1, b, down), at(s0, b, down)], laid, [0.0, 0.0, out]);
        }
        for (s, out) in [(s0, -1.0), (s1, 1.0)] {
            let laid = [uv(s, a), uv(s, b), uv(s + thick, b), uv(s + thick, a)];
            m.quad_uv(texture, [at(s, a, 0.0), at(s, b, 0.0), at(s, b, thick), at(s, a, thick)], laid, f.dir(mid, out, 0.0, 0.0));
        }
    }
    for (t, out) in [(ts[0], -1.0), (ts[ts.len() - 1], 1.0)] {
        let laid = [uv(s0, t), uv(s1, t), uv(s1, t + thick), uv(s0, t + thick)];
        m.quad_uv(texture, [at(s0, t, 0.0), at(s1, t, 0.0), at(s1, t, thick), at(s0, t, thick)], laid, f.dir(mid, 0.0, out, 0.0));
    }
}

/// A square bar from `p` to `q` (area points), `half` metres from its middle to each side.
fn bar(m: &mut Mesh, texture: &str, p: [f32; 3], q: [f32; 3], half: f32) {
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let along = [0, 1, 2].map(|k| q[k] - p[k]);
    let long = dot(along, along).sqrt();
    if long < 1e-3 {
        return;
    }
    let along = along.map(|v| v / long);
    let side = cross(along, if along[2].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] });
    let side = side.map(|v| v / dot(side, side).sqrt().max(1e-6));
    let up = cross(side, along);
    let corner = |e: [f32; 3], a: f32, b: f32| [0, 1, 2].map(|k| e[k] + (side[k] * a + up[k] * b) * half);
    let round = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];
    for k in 0..4 {
        let (a, b) = (round[k], round[(k + 1) % 4]);
        let out = [0, 1, 2].map(|i| side[i] * (a[0] + b[0]) + up[i] * (a[1] + b[1]));
        let v = [k as f32, (k + 1) as f32].map(|k| k * 2.0 * half / COARSE_M);
        let laid = [[0.0, v[0]], [long / COARSE_M, v[0]], [long / COARSE_M, v[1]], [0.0, v[1]]];
        m.quad_uv(texture, [corner(p, a[0], a[1]), corner(q, a[0], a[1]), corner(q, b[0], b[1]), corner(p, b[0], b[1])], laid, out);
    }
    for (e, out) in [(p, along.map(|v| -v)), (q, along)] {
        let laid = round.map(|[a, b]| [a * half / COARSE_M, b * half / COARSE_M]);
        m.quad_uv(texture, round.map(|[a, b]| corner(e, a, b)), laid, out);
    }
}

/// Where a board of the deck from `t0` to `t1` across it is cut lengthways: at the edges of its trodden middle.
fn across(f: &Frame<'_>, t0: f32, t1: f32) -> Vec<f32> {
    let tread = f.tread.into_iter().flat_map(|x| [-x, x]).filter(|t| (t0 + 0.05..t1 - 0.05).contains(t));
    std::iter::once(t0).chain(tread).chain(std::iter::once(t1)).collect()
}

/// A plank bridge's deck, board by board.
pub(super) fn boards(m: &mut Mesh, f: &Frame<'_>, tex: &Textures<'_>, d: &Deck<'_>, worn: Worn) {
    let by = worn.by;
    let n = (d.len / BOARD).round().max(1.0) as usize;
    let pitch = d.len / n as f32;
    let gap = 0.005 + 0.012 * by;
    let mut gone = false;
    for k in 0..n {
        let id = key!(worn.id, "board{k}|");
        let inner = k >= 2 && k + 2 < n;
        gone = inner && !gone && random(id, "gone") < 0.16 * by;
        if gone {
            continue;
        }
        let span = [k as f32 * pitch + if k > 0 { gap } else { 0.0 }, (k + 1) as f32 * pitch - if k + 1 < n { gap } else { 0.0 }];
        let mut ends = [-d.half + jitter(id, "left", 0.07 * by), d.half + jitter(id, "right", 0.07 * by)];
        // Snapped: what is left of it hangs from the beam on its side.
        let snapped = (inner && random(id, "snapped") < 0.10 * by).then(|| if random(id, "side") < 0.5 { -1.0 } else { 1.0 });
        if let Some(side) = snapped {
            ends[if side < 0.0 { 1 } else { 0 }] = side * d.half * (0.1 + 0.5 * random(id, "where"));
        }
        let droop = 0.05 + 0.10 * random(id, "droop");
        let (lift, tilt) = (jitter(id, "lift", 0.012 * by), jitter(id, "tilt", 0.012 * by / d.half));
        let top = |s: f32, t: f32| {
            let hangs = snapped.map_or(0.0, |side| droop * (1.0 - side * t / d.half).clamp(0.0, 1.0));
            (d.top)(s) + lift + tilt * t - hangs
        };
        board(m, f, tex.deck, span, &across(f, ends[0], ends[1]), PLANK_THICK, &top);
    }
}

/// A plank bridge's posts and rails: some off, some hanging by one end.
pub(super) fn rails(m: &mut Mesh, f: &Frame<'_>, tex: &Textures<'_>, d: &Deck<'_>, worn: Worn) {
    let by = worn.by;
    let n = (d.len / RAIL_SPAN).ceil().max(1.0) as usize;
    for side in [-1.0f32, 1.0] {
        let t = side * (d.half - 0.08);
        let id = key!(worn.id, "rail{side}|");
        // Each post's foot, and how far its top leans along the bridge and across it.
        let posts: Vec<(f32, [f32; 2])> = (0..=n)
            .map(|k| {
                let s = (d.len * k as f32 / n as f32).clamp(0.08, (d.len - 0.08).max(0.08));
                let id = key!(id, "post{k}|");
                (s, [jitter(id, "along", 0.13 * by), jitter(id, "across", 0.11 * by)])
            })
            .collect();
        // A place `z` metres up post `k`.
        let on = |k: usize, z: f32| {
            let (s, [a, c]) = posts[k];
            let k = z / RAIL_HIGH;
            f.at(s + a * k, t + c * k, (d.top)(s) + z)
        };
        for k in 0..=n {
            bar(m, tex.wood, on(k, -0.05), on(k, RAIL_HIGH), 0.07);
        }
        for (k, (rail, z)) in (0..n).flat_map(|k| [(k, ("top", RAIL_HIGH - 0.07)), (k, ("low", RAIL_HIGH * 0.5))]) {
            let id = key!(id, "{rail}{k}|");
            if random(id, "gone") < 0.30 * by {
                continue;
            }
            let fallen = if random(id, "loose") < 0.28 * by { (z - 0.12) * (0.6 + 0.4 * random(id, "far")) } else { 0.0 };
            let [a, b] = if random(id, "end") < 0.5 { [fallen, 0.0] } else { [0.0, fallen] };
            let up = |e: &str| z + jitter(id, e, 0.02 * by);
            bar(m, tex.wood, on(k, up("a") - a), on(k + 1, up("b") - b), 0.048);
        }
    }
}

/// A rope bridge's slats.
pub(super) fn slats(m: &mut Mesh, f: &Frame<'_>, tex: &Textures<'_>, d: &Deck<'_>, worn: Worn) {
    let by = worn.by;
    let n = (d.len / SLAT_EVERY).floor().max(1.0) as usize;
    let every = (d.len - SLAT_LONG) / n as f32;
    let mut gone = false;
    for k in 0..=n {
        let id = key!(worn.id, "slat{k}|");
        gone = k >= 2 && k + 2 <= n && !gone && random(id, "gone") < 0.16 * by;
        if gone {
            continue;
        }
        let s0 = (k as f32 * every).min(d.len - SLAT_LONG).max(0.0);
        let turn = jitter(id, "turn", 0.05 * by);
        let tilt = jitter(id, "tilt", 0.03 * by / d.half);
        let ends = [-d.half + jitter(id, "left", 0.09 * by), d.half + jitter(id, "right", 0.09 * by)];
        let top = |s: f32, t: f32| (d.top)(s) + tilt * t - 0.01 * by;
        board(
            m,
            f,
            tex.deck,
            [s0 + turn.max(0.0), (s0 + SLAT_LONG + turn.min(0.0)).min(d.len)],
            &across(f, ends[0], ends[1]),
            SLAT_THICK,
            &top,
        );
    }
}

/// How far (m) a rope bridge's handrail on `side` hangs down `s` metres along it.
pub(super) fn slack(worn: Option<Worn>, len: f32, side: f32, s: f32) -> f32 {
    let Some(w) = worn else { return 0.0 };
    let n = (len / 4.0).ceil().max(1.0);
    let at = (s / len.max(1e-3) * n).clamp(0.0, n - 1e-3);
    let deep = random(key!(w.id, "slack{side}|{}|", at.floor()), "deep");
    let t = at.fract();
    w.by * (0.08 + 0.24 * deep) * 4.0 * t * (1.0 - t)
}

/// Whether a rope bridge's tie `k` on `side` has gone.
pub(super) fn untied(worn: Option<Worn>, side: f32, k: usize) -> bool {
    worn.is_some_and(|w| random(key!(w.id, "tie{side}|{k}|"), "gone") < 0.4 * w.by)
}

/// A stone bridge's parapets: broken down here and there by whole stones, some lying beside them on the deck.
pub(super) fn parapets(m: &mut Mesh, f: &Frame<'_>, tex: &Textures<'_>, d: &Deck<'_>, thick: f32, worn: Worn) {
    let by = worn.by;
    for side in [-1.0f32, 1.0] {
        let id = key!(worn.id, "parapet{side}|");
        let t0 = if side < 0.0 { -d.half } else { d.half - thick };
        let gaps = (d.len / 3.2).ceil().max(1.0) as usize;
        let notches: Vec<(Key, f32, f32, f32)> = (0..gaps)
            .map(|k| (key!(id, "notch{k}|"), k))
            .filter(|(id, _)| random(*id, "there") < 0.2 + 0.75 * by)
            .map(|(id, k)| {
                let at = (k as f32 + 0.2 + 0.6 * random(id, "at")) / gaps as f32 * d.len;
                let wide = (0.5 + 1.1 * random(id, "wide")) * (0.45 + 0.55 * by);
                (id, at, wide, PARAPET_HIGH * by * (0.45 + 0.5 * random(id, "deep")))
            })
            .collect();
        let n = (d.len / BLOCK).ceil().max(1.0) as usize;
        let courses: Vec<usize> = (0..n)
            .map(|k| {
                let s = (k as f32 + 0.5) / n as f32 * d.len;
                let deep =
                    notches.iter().map(|(_, at, wide, deep)| deep * (1.0 - (s - at).abs() / wide).max(0.0).powf(0.7)).fold(0.0, f32::max);
                let odd = jitter(key!(id, "block{k}|"), "odd", 0.5);
                if deep > 0.02 { (deep / COURSE + odd).round().clamp(0.0, 4.0) as usize } else { 0 }
            })
            .collect();
        // Each run of blocks as high as each other, one length of wall.
        let mut from = 0;
        while from < n {
            let to = (from..n).find(|k| courses[*k] != courses[from]).unwrap_or(n);
            let high = PARAPET_HIGH - courses[from] as f32 * COURSE;
            let run = [from, to].map(|k| k as f32 / n as f32 * d.len);
            sweep(m, f, run, [t0, t0 + thick], &|s| (d.top)(s) + high, d.top, [tex.stone, tex.stone], true);
            from = to;
        }
        for (id, at, wide, deep) in notches {
            for k in 0..(wide * deep * 11.0).round() as usize {
                let id = key!(id, "stone{k}|");
                let s = (at + jitter(id, "s", wide * 1.2)).clamp(0.3, (d.len - 0.3).max(0.3));
                let size = 0.17 + 0.17 * random(id, "size");
                let t = side * (d.half - thick - size * 0.5 - 0.35 * random(id, "off").powi(2));
                let p = f.at(s, t, (d.top)(s));
                let turn = f64::from(random(id, "turn")) * std::f64::consts::TAU;
                let size = f64::from(size);
                let b = Boulder {
                    at: [f64::from(p[0]), f64::from(p[1])],
                    t: [turn.cos(), turn.sin()],
                    foot: f64::from(p[2] - LIFT) - 0.10,
                    long: size * 1.3,
                    deep: size * 0.5,
                    high: size * 0.6,
                    lean: [id.and("tip").jitter(0.25), id.and("lean").jitter(0.25)],
                    sides: 5,
                };
                boulder(id, &b, &mut |_, (q, uv, n)| {
                    let out = [0, 1, 2].map(|k| (n[0][k] + n[1][k] + n[2][k]) as f32);
                    m.tri(tex.stone, q.map(|p| p.map(|v| v as f32)), uv.map(|t| t.map(|v| v as f32 / FINE_M)), out);
                });
            }
        }
    }
}
