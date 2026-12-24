// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A wrought iron fence on a wall's line: thin upright bars with spear heads through two flat rails, between heavier posts with a
//! knob on top. Worn, some bars are bent and some have gone, and it rusts, most at its foot and where the bars go through the rails:
//! how much is worked out here for each corner of its mesh and the shader draws it, in moss's place ([`crate::shared::MOSS_FS`]).

use std::fmt::Write as _;

use super::fence::{Beam, Pitch, Post, Site, beam};
use super::fit::{Key, P2, between, key, left};
use super::wear::{cloud, smooth};
use super::{Ground, Tri, Wall, across, plinth};
use crate::models::Flat;

type P3 = [f64; 3];

/// The game's dark forged metal.
pub(super) const IRON: [(&str, f64); 3] = [("tts02_metal03", 1.0), ("tts02_metal03", 0.0), ("tts02_metal03", 0.0)];
/// How far (m) its rails' faces are from its middle.
pub(super) const HALF: f64 = 0.014;
/// How its posts are spaced, how thick one is, and how far over the bars it stands (m).
const POSTS: Pitch = Pitch { apart: 2.4, near: 0.5, hump: 0.10, bow: 0.04 };
const POST: f64 = 0.055;
const OVER: f64 = 0.07;
/// How deep (m) a post stands in the ground.
const FOOT: f64 = 0.35;
/// How deep (m) what stands on a low wall is let into it.
const SET: f64 = 0.03;
/// How thick a bar is, and how far (m) from one to the next.
const BAR: f64 = 0.019;
const EVERY: f64 = 0.125;
/// A spear head: how long, how wide and how thick (m).
const HEAD: P3 = [0.115, 0.044, 0.020];
/// A rail's height.
const RAIL: f64 = 0.038;

/// How high (m) over the ground the rails of a fence `height` high are.
fn rails(height: f64) -> [f64; 2] {
    [0.17, height - 0.24]
}

/// Fence `f`: `add` gets how far along each triangle is, a number from 0 to 1 to pick its look by, and the triangle.
pub(super) fn build(f: &Site<'_>, add: &mut dyn FnMut(f64, f64, Tri)) {
    let mut posts = f.posts(&POSTS);
    let n = posts.len();
    if f.lift > 0.0 && !f.line.closed {
        // (Whole on its slab.)
        for (k, s) in [(0, plinth::IN), (n - 1, f.line.len - plinth::IN)] {
            let end = usize::from(k > 0);
            if !f.hung[end] && !f.met[end] {
                posts[k] = f.post(s);
            }
        }
    }
    for (k, p) in posts.iter().enumerate() {
        let Some(p) = p else { continue };
        // (A ring's last post is its first.)
        let gate = (k == 0 && f.hung[0]) || (k == n - 1 && (f.hung[1] || f.line.closed));
        if !gate && !(f.held)(p.at) {
            post(f, key!(f.id("post"), "{k}"), p, add);
        }
    }
    for (k, w) in posts.windows(2).enumerate() {
        if let [Some(a), Some(b)] = w {
            bay(f, key!(f.id("bay"), "{k}"), a, b, add);
        }
    }
}

fn post(f: &Site<'_>, id: Key, p: &Post, add: &mut dyn FnMut(f64, f64, Tri)) {
    let l = left(p.way);
    let lean = [id.and("lean").jitter(0.004 + 0.035 * f.wear), id.and("tip").jitter(0.004 + 0.045 * f.wear)];
    let at = |z: f64| {
        let [u, v] = lean.map(|v| v * z.max(0.0));
        [p.at[0] + p.way[0] * u + l[0] * v, p.at[1] + p.way[1] * u + l[1] * v, p.ground + z]
    };
    let high = f.height + OVER - 0.08;
    let look = id.and("look").random();
    // (Cut above the ground, where its rust ends.)
    let mut stops = vec![if f.lift > 0.0 { -SET } else { -FOOT }, high];
    if f.wear > 0.0 {
        stops.insert(1, 0.35 * f.height);
    }
    for z in stops.windows(2) {
        let last = z[1] >= high;
        let b = Beam { ends: [at(z[0]), at(z[1])], l: [l[0], l[1], 0.0], size: [[POST; 2]; 2], sides: 4, capped: [false, last] };
        beam(id, &b, &mut |t| add(p.s, look, t));
    }
    knob(at(high + 0.034), 0.042, &mut |t| add(p.s, look, t));
}

/// A ball on a post's head, `r` in radius with its middle at `c`.
fn knob(c: P3, r: f64, add: &mut dyn FnMut(Tri)) {
    const SIDES: usize = 6;
    let ring = |z: f64, j: usize| {
        let a = j as f64 / SIDES as f64 * std::f64::consts::TAU;
        let out = (1.0 - z * z).sqrt();
        [a.cos() * out, a.sin() * out, z]
    };
    let mut push = |n: [P3; 3]| {
        let p = n.map(|n| [0, 1, 2].map(|k| c[k] + n[k] * r));
        add((p, n.map(|n| [n[0] * r + n[1] * r, n[2] * r]), n));
    };
    for j in 0..SIDES {
        let [a, b, d, e] = [ring(-0.5, j), ring(-0.5, j + 1), ring(0.5, j + 1), ring(0.5, j)];
        push([a, b, d]);
        push([a, d, e]);
        push([e, d, [0.0, 0.0, 1.0]]);
        push([b, a, [0.0, 0.0, -1.0]]);
    }
}

/// The rails and bars from post `a` to `b`.
fn bay(f: &Site<'_>, id: Key, a: &Post, b: &Post, add: &mut dyn FnMut(f64, f64, Tri)) {
    let d = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
    let long = d[0].hypot(d[1]).max(1e-9);
    let way: P2 = d.map(|v| v / long);
    let l = left(way);
    let l3 = [l[0], l[1], 0.0];
    let on = |t: f64, z: f64| [between(a.at[0], b.at[0], t), between(a.at[1], b.at[1], t), between(a.ground, b.ground, t) + z];
    let level = rails(f.height);
    for (j, z) in level.into_iter().enumerate() {
        let id = key!(id, "rail{j}");
        // (In as many lengths as put each in its own part of the model.)
        for h in 0..2 {
            let t = [f64::from(h) / 2.0, f64::from(h + 1) / 2.0];
            let b = Beam { ends: t.map(|t| on(t, z)), l: l3, size: [[2.0 * HALF, RAIL]; 2], sides: 4, capped: [false; 2] };
            let s = between(a.s, a.s + long, f64::midpoint(t[0], t[1]));
            beam(id, &b, &mut |t| add(s, 0.0, t));
        }
    }
    let n = (long / EVERY).round().max(1.0) as usize;
    for j in 1..n {
        let id = key!(id, "bar{j}");
        let r = |of: &str| id.and(of);
        if r("gone").random() < 0.10 * f.wear * f.wear {
            continue;
        }
        let t = j as f64 / n as f64;
        let mid = on(t, 0.0);
        let Some(under) = (f.ground)([mid[0], mid[1]]) else { continue };
        if (f.held)([mid[0], mid[1]]) {
            continue;
        }
        let s = between(a.s, a.s + long, t);
        let look = r("look").random();
        // Clear of the ground, wherever it is between the posts.
        let clear = if f.lift > 0.0 { -SET } else { 0.05 };
        let foot = (under - mid[2] + clear).clamp(-0.15, level[0] - RAIL);
        // Bent between the rails, along the fence and out of it, or its head knocked over.
        let bent = r("bent").random() < 0.22 * f.wear;
        let bow = if bent { [r("bow").jitter(0.07), r("out").jitter(0.09)] } else { [0.0; 2] };
        let tip = if r("knocked").random() < 0.20 * f.wear { [r("tip").jitter(0.07), r("over").jitter(0.07)] } else { [0.0; 2] };
        let place = |z: f64, [u, v]: P2| {
            let p = on(t, z);
            [p[0] + way[0] * u + l[0] * v, p[1] + way[1] * u + l[1] * v, p[2]]
        };
        let neck = f.height - HEAD[0];
        let still = [0.0; 2];
        let mut stops = vec![(foot, still), (neck, tip)];
        if f.wear > 0.0 {
            // (Cut at its joints, where it rusts, and half way, where it may bend.)
            stops.splice(1..1, [(level[0], still), (f64::midpoint(level[0], level[1]), bow), (level[1], still)]);
        }
        for w in stops.windows(2) {
            let b = Beam { ends: [place(w[0].0, w[0].1), place(w[1].0, w[1].1)], l: l3, size: [[BAR; 2]; 2], sides: 4, capped: [false; 2] };
            beam(id, &b, &mut |t| add(s, look, t));
        }
        // Its head: widest a third of the way up.
        let c = place(neck, tip);
        let top = place(f.height, tip.map(|v| v * 1.35));
        let foot = [c[0], c[1], c[2] - 0.012];
        let waist = |u: f64, v: f64| {
            let p = [0, 1, 2].map(|k| between(foot[k], top[k], 0.36));
            [p[0] + way[0] * u + l[0] * v, p[1] + way[1] * u + l[1] * v, p[2]]
        };
        let ring = [waist(HEAD[1] / 2.0, 0.0), waist(0.0, HEAD[2] / 2.0), waist(-HEAD[1] / 2.0, 0.0), waist(0.0, -HEAD[2] / 2.0)];
        for k in 0..4 {
            let (p, q) = (ring[k], ring[(k + 1) % 4]);
            for tri in [[p, q, top], [q, p, foot]] {
                add(s, look, (tri, tri.map(|c| [c[0] + c[1], c[2]]), [across(tri); 3]));
            }
        }
    }
}

/// How rusty each corner of `f` is, a part of iron fence `w`'s model: less than 0, down to -1, which the shader reads as rust where
/// over 0 is moss.
pub(super) fn rust(w: &Wall, f: &Flat, ground: &Ground<'_>) -> Vec<f32> {
    let [ox, oy] = w.points[0];
    let amount = f64::from(w.wear);
    let lift = w.lift();
    let joints = rails(f64::from(w.height) - lift);
    let one = |p: &[f32; 3]| {
        let up = ground(p[0], p[1]).map_or(1.0, |g| f64::from(p[2] - g) - lift);
        let q = [p[0] - ox, p[1] - oy, p[2]].map(f64::from);
        let patch = 0.6 * cloud(w.seed ^ 23, 0.9, q) + 0.4 * cloud(w.seed ^ 29, 0.25, q);
        let joint = joints.iter().map(|z| 1.0 - smooth(0.0, 0.10, (up - z).abs())).fold(0.0, f64::max);
        let likes = patch + 0.32 * (1.0 - smooth(0.0, 0.45, up)) + 0.22 * joint;
        let grown = ((likes - 1.0 + 0.86 * amount) / 0.55).clamp(0.0, 1.0);
        -((grown * 50.0).round() / 50.0) as f32
    };
    f.mesh.positions.iter().map(one).collect()
}
