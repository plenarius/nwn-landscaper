// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The two fences that need no hole dug: split rails stacked crosswise in a zigzag (a worm or snake fence), and poles on crossed legs
//! (buck and rail). Both are far wider than a fence on posts.

use std::fmt::Write as _;

use super::Tri;
use super::fence::{Beam, FOOT, Pitch, Post, Site, beam};
use super::fit::{Key, between, key, left};

type P3 = [f64; 3];

/// How far (m) each side of the line a zigzag's joints are, and how much of a rail is past one.
const SWING: f64 = 0.42;
const PAST: f64 = 0.17;
/// From joint to joint along the line (m), and how thick a rail is.
const PANEL: Pitch = Pitch { apart: 2.1, near: 0.9, hump: 0.15, bow: 0.35 };
const RAIL: f64 = 0.115;
/// From buck to buck.
const BAY: Pitch = Pitch { apart: 2.5, near: 1.1, hump: 0.18, bow: 0.12 };
/// How thick (m) a buck's legs are, and its poles at their butts and tips.
const LEG: f64 = 0.105;
const POLE: [f64; 2] = [0.115, 0.075];

/// A length of wood in two halves, so it sags or bulges, and each is in its own part of the model: `s` is how far along each half is.
fn timber(id: Key, ends: [P3; 2], sag: f64, l: P3, size: [[f64; 2]; 3], sides: usize, s: [f64; 2], add: &mut dyn FnMut(f64, f64, Tri)) {
    let mid = [0, 1, 2].map(|k| f64::midpoint(ends[0][k], ends[1][k]) - if k == 2 { sag } else { 0.0 });
    let look = id.and("look").random();
    let halves = [([ends[0], mid], [size[0], size[1]], [true, false]), ([mid, ends[1]], [size[1], size[2]], [false, true])];
    for ((ends, size, capped), s) in halves.into_iter().zip(s) {
        beam(id, &Beam { ends, l, size, sides, capped }, &mut |t| add(s, look, t));
    }
}

/// A timber that came off lying at the fence's foot, from `a` to `b` of its line and `off` to one side.
fn fallen(f: &Site<'_>, id: Key, [a, b]: [f64; 2], off: f64, size: [f64; 2], sides: usize, add: &mut dyn FnMut(f64, f64, Tri)) {
    let side = if id.and("side").random() < 0.5 { 1.0 } else { -1.0 };
    let end = |s: f64, of: &str| {
        let (p, t) = f.line.at(s);
        let by = side * (off + id.and(of).jitter(0.12));
        let p = [p[0] + left(t)[0] * by, p[1] + left(t)[1] * by];
        let g = (f.ground)(p).filter(|_| !(f.held)(p))?;
        Some(([p[0], p[1], g + size[1] * 0.35], t))
    };
    let (Some((p, t)), Some((q, _))) = (end(a, "from"), end(b, "to")) else { return };
    let l = [left(t)[0], left(t)[1], 0.0];
    timber(id, [p, q], 0.0, l, [size; 3], sides, [between(a, b, 0.25), between(a, b, 0.75)], add);
}

/// Split rails laid across each other's ends where the fence turns, left and right by turns. An open end, or one at a gate, is at a
/// post on the line. Worn, its top rails have come off and some lie beside it.
pub(super) fn zigzag(f: &Site<'_>, add: &mut dyn FnMut(f64, f64, Tri)) {
    let mut posts = f.posts(&PANEL);
    let closed = f.line.closed;
    if closed && posts.len().is_multiple_of(2) {
        // (An odd panel round a ring would lie in the same courses as the next.)
        let long = |k: usize| posts[k + 1].zip(posts[k]).map_or(0.0, |(b, a)| b.s - a.s);
        let k = (0..posts.len() - 1).max_by(|a, b| long(*a).total_cmp(&long(*b))).unwrap_or(0);
        if let (Some(a), Some(b)) = (posts[k], posts[k + 1]) {
            posts.insert(k + 1, f.post((a.s + b.s) / 2.0));
        }
    }
    let n = posts.len();
    if !closed {
        let ends: Vec<_> = posts.iter().enumerate().map(|(k, p)| p.filter(|_| k == 0 || k == n - 1)).collect();
        f.stand(&ends, [0.14, 0.03, 0.0], false, add);
    }
    let corner = |s: f64| f.line.corners.iter().any(|c| (c - s).abs() < 1e-6 || (closed && ((c - s).abs() - f.line.len).abs() < 1e-6));
    let long = |k: usize| posts.get(k + 1).copied().flatten().zip(posts[k]).map(|(b, a)| b.s - a.s);
    // Each joint's place, on the ground there.
    let joints: Vec<Option<Post>> = (0..n)
        .map(|k| {
            let p = posts[k]?;
            if corner(p.s) || (!closed && (k == 0 || k == n - 1)) {
                return Some(p);
            }
            let before = long(if k == 0 { n - 2 } else { k - 1 });
            let short = [before, long(if k == n - 1 { 0 } else { k })].into_iter().flatten().fold(PANEL.apart, f64::min);
            let by = SWING * short / PANEL.apart * if k.is_multiple_of(2) { 1.0 } else { -1.0 };
            let l = left(p.way);
            let at = [p.at[0] + l[0] * by, p.at[1] + l[1] * by];
            Some(Post { at, ground: (f.ground)(at)?, ..p })
        })
        .collect();
    let courses = (f.height / RAIL).round().max(4.0) as usize;
    let thick = f.height / courses as f64;
    // How many courses each panel still has: none lies on a course that has gone from the next panel.
    let mut left_of: Vec<usize> = (0..n - 1)
        .map(|k| {
            let Some((a, b)) = posts[k].zip(posts[k + 1]) else { return 0 };
            let drop = f.worn.drop((a.s + b.s) / 2.0);
            courses - ((drop / thick).round() as usize).min(courses / 2)
        })
        .collect();
    for _ in 0..courses {
        for k in 0..n - 1 {
            let near =
                [if k > 0 { Some(k - 1) } else { closed.then_some(n - 2) }, if k + 2 < n { Some(k + 1) } else { closed.then_some(0) }];
            left_of[k] = near.into_iter().flatten().map(|j| left_of[j] + 1).fold(left_of[k], usize::min);
        }
    }
    for k in 0..n - 1 {
        let (Some(a), Some(b)) = (joints[k], joints[k + 1]) else { continue };
        let d = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
        let far = d[0].hypot(d[1]).max(1e-9);
        let way = d.map(|v| v / far);
        let l = left(way);
        let open = [!closed && k == 0, !closed && k == n - 2];
        for j in (k % 2..courses).step_by(2) {
            let id = key!(f.id("zigzag"), "{k}|{j}");
            let r = |of: &str| id.and(of);
            let size = ["s", "m", "t"].map(|e| [0.105 + r(e).and("w").jitter(0.022), thick * (0.97 + r(e).and("h").jitter(0.03))]);
            if j >= left_of[k] {
                if r("kept").random() < 0.45 {
                    fallen(f, id, [between(a.s, b.s, 0.04), between(a.s, b.s, 0.96)], SWING + 0.22, size[1], 4, add);
                }
                continue;
            }
            let z = (j as f64 + 0.5) * thick;
            let end = |p: &Post, e: usize| {
                let out = if open[e] { 0.0 } else { PAST + r(["a", "b"][e]).jitter(0.05) } * if e == 0 { -1.0 } else { 1.0 };
                let by = r(["c", "d"][e]).jitter(0.018);
                // (It rests at the joint, and runs on past it with its own slope.)
                let rise = (b.ground - a.ground) / far * out;
                [p.at[0] + way[0] * out + l[0] * by, p.at[1] + way[1] * out + l[1] * by, p.ground + z + rise]
            };
            let s = [between(a.s, b.s, 0.25), between(a.s, b.s, 0.75)];
            timber(id, [end(&a, 0), end(&b, 1)], r("sag").jitter(0.010), [l[0], l[1], r("tilt").jitter(0.10)], size, 4, s, add);
        }
    }
}

/// Poles on bucks, pairs of legs crossed near their tops: some on the legs' left side, one low on the right to brace them, and one in
/// the crotch over all of them. Worn, it leans, and poles have gone or hang by one end.
pub(super) fn buck(f: &Site<'_>, add: &mut dyn FnMut(f64, f64, Tri)) {
    /// How far (m) an open end's last buck is from it: its poles run on past.
    const INSET: f64 = 0.16;
    let mut posts = f.posts(&BAY);
    let (n, closed) = (posts.len(), f.line.closed);
    if !closed {
        posts[0] = f.post(INSET);
        posts[n - 1] = f.post(f.line.len - INSET);
    }
    let high = f.height;
    // Its legs' section: how far out they are at the ground and at their tops.
    let foot = (0.42 * high).clamp(0.28, 0.60);
    let tip = foot * 0.34;
    let slope = (foot + tip) / high;
    let leg_out = |z: f64| foot - slope * z;
    let lean =
        |k: usize, z: f64| key!(f.id("buck"), "{}", if closed && k == n - 1 { 0 } else { k }).and("lean").jitter(0.02 + 0.16 * f.wear) * z;
    let place = |k: usize, p: &Post, out: f64, along: f64, z: f64| {
        let l = left(p.way);
        let along = along + lean(k, z);
        [p.at[0] + l[0] * out + p.way[0] * along, p.at[1] + l[1] * out + p.way[1] * along, p.ground + z]
    };
    for (k, p) in posts.iter().enumerate().take(if closed { n - 1 } else { n }) {
        let Some(p) = p else { continue };
        if (f.held)(p.at) {
            continue;
        }
        for side in [1.0, -1.0] {
            let id = key!(f.id("leg"), "{k}|{side}");
            let l = left(p.way);
            let under = (f.ground)([p.at[0] + l[0] * side * foot, p.at[1] + l[1] * side * foot]).unwrap_or(p.ground);
            let low = (under - p.ground).clamp(-0.45, 0.2) - 0.4 * FOOT;
            let top = high + id.and("top").jitter(0.03);
            let along = side * LEG * 0.46;
            let ends = [place(k, p, side * leg_out(low), along, low), place(k, p, side * leg_out(top), along, top)];
            let thick = LEG * (1.0 + id.and("thick").jitter(0.12));
            let look = id.and("look").random();
            let b =
                Beam { ends, l: [p.way[0], p.way[1], 0.0], size: [[thick * 1.08; 2], [thick * 0.86; 2]], sides: 6, capped: [false, true] };
            beam(id, &b, &mut |t| add(p.s, look, t));
        }
    }
    // Where its poles are: on which side of the legs (0: in the crotch), and how high.
    let crotch = foot / slope;
    let bars = if high < 0.95 {
        2
    } else if high < 1.5 {
        3
    } else {
        4
    };
    let mut poles: Vec<(f64, f64)> = (0..bars).map(|j| (1.0, between(0.17, 0.60, f64::from(j) / f64::from(bars - 1)) * high)).collect();
    poles.push((-1.0, 0.33 * high));
    poles.push((0.0, crotch));
    let long = slope.hypot(1.0);
    let off = (LEG + POLE[0]) / 2.0 * 0.95;
    for (k, w) in posts.windows(2).enumerate() {
        let [Some(a), Some(b)] = w else { continue };
        for (j, (side, z)) in poles.iter().enumerate() {
            let id = key!(f.id("pole"), "{k}|{j}");
            let r = |of: &str| id.and(of);
            // (Butt to tip by turns, and the next bay's a pole's width over it.)
            let turned = (k + j).is_multiple_of(2);
            let thick = if turned { [POLE[0], POLE[1]] } else { [POLE[1], POLE[0]] }.map(|t| t * (1.0 + r("thick").jitter(0.12)));
            if r("gone").random() < 0.22 * f.wear {
                if r("kept").random() < 0.4 {
                    fallen(f, id, [between(a.s, b.s, 0.03), between(a.s, b.s, 0.97)], foot + 0.2, [thick[0]; 2], 6, add);
                }
                continue;
            }
            let step = if k.is_multiple_of(2) { 0.045 } else { -0.045 };
            let hung = r("hung").random() < 0.22 * f.wear;
            let down = usize::from(r("end").random() < 0.5);
            let end = |k: usize, p: &Post, e: usize| {
                if hung && e == down {
                    return place(k, p, if *side == 0.0 { foot * 1.2 } else { side * foot * 1.25 }, 0.0, 0.05);
                }
                if *side == 0.0 {
                    let up = off / (slope / long);
                    return place(k, p, 0.0, 0.0, crotch + up + step * 0.4);
                }
                let z = z + step + r(["a", "b"][e]).jitter(0.02);
                place(k, p, side * (leg_out(z) + off / long), 0.0, z + off * slope / long)
            };
            let (p, q) = (end(k, a, 0), end(k + 1, b, 1));
            // On past the bucks it rests on.
            let d = [0, 1, 2].map(|c| q[c] - p[c]);
            let far = d.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
            let past = |open: bool, e: &str| if open { INSET - 0.03 } else { 0.17 + r(e).jitter(0.05) } / far;
            let (u, v) = (past(!closed && k == 0, "p"), past(!closed && k == n - 2, "q"));
            let ends = [[0, 1, 2].map(|c| p[c] - d[c] * u), [0, 1, 2].map(|c| q[c] + d[c] * v)];
            let size = [[thick[0]; 2], [f64::midpoint(thick[0], thick[1]); 2], [thick[1]; 2]];
            let l = left([d[0] / far, d[1] / far]);
            let s = [between(a.s, b.s, 0.25), between(a.s, b.s, 0.75)];
            timber(id, ends, 0.012 + r("sag").jitter(0.012), [l[0], l[1], 0.0], size, 6, s, add);
        }
    }
}
