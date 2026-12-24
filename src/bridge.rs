// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A bridge's model, made to its span: the deck, the rails or parapets, and what holds it up, as triangles in area metres. The
//! export bakes it like any baked object (objects.rs: drawn into the tiles it crosses, casting and taking shadows), and the
//! editor shows the same triangles (`GET /api/bridge`). The deck's walking is stack.rs's and the plan's: this is what is seen, and
//! the posts' and the arch's feet, which block walking under the deck.
//!
//! Three styles ([`BridgeStyle`]): planks on two timber beams, on pairs of posts down to the ground where it is more than
//! [`POST_MIN`] below (none in a chasm); a stone deck over a masonry arch springing from the banks; and slats on two ropes hung
//! between posts at the banks, with rope handrails. Textures are the base game's, the ones the starter texture library names
//! (`floorPlank`, `wallWood`, `floorCobble`, `wallFieldstone`) and the rope of the game's coil of rope placeable, so every
//! install has them and nothing is shipped. A bridge may name its own instead ([`crate::heightmap::BridgeTextures`]): the game's
//! or a hak's, referenced by name like these.
//!
//! A server may also have bridge kits ([`Kit`], [`kits`]): three placeable models of the game's or a hak's (a start, a middle and
//! an end piece), laid end to end along the span, the start at `from`, the end at `to` and as many middles between as fit, these
//! stretched along the bridge so the whole is exactly its length ([`fit`]). They are described in `bridge_kits.json`, never in
//! code; none ship with the Landscaper.
//!
//! One can be old (its `age`, as a baked object's): its wear breaks it ([`worn`]), and its stains, moss and ivy are ageing.rs's.

mod worn;

use crate::heightmap::{Bridge, BridgeStyle};
use crate::models::Flat;
use worn::{Deck, Worn};

/// The planks on the deck (the starter library's `floorPlank`) and the timber of the beams, posts and rails (`wallWood`).
const PLANKS: &str = "tin01_plank";
const TIMBER: &str = "tcm02_wood01";
/// The stone deck's cobbles (`floorCobble`) and the arch's and parapets' masonry (`wallFieldstone`).
const COBBLES: &str = "tcm02_cobble01";
const MASONRY: &str = "trm02_wall01";
/// The rope bridge's ropes: the game's coil of rope's (`plc_rope01`, a twisted strand along its width).
const ROPE: &str = "plc_rope01";

/// The deck's top over its walking height (m): 3 cm, so the walkmesh under it never shows through.
const LIFT: f32 = 0.03;
/// The plank deck's thickness and its beams' depth under it (m).
const PLANK_THICK: f32 = 0.15;
const BEAM_DEEP: f32 = 0.35;
/// Ground more than this (m) under the beams gets posts; nearer, the beams rest on it.
pub const POST_MIN: f32 = 0.6;
/// Posts no longer than this (m): a deeper drop is spanned, not stood in.
const POST_MAX: f32 = 40.0;
/// At most this far (m) between pairs of posts, and between a rail's posts.
const POST_SPAN: f32 = 4.0;
const RAIL_SPAN: f32 = 2.0;
/// The rails' height over the deck (m), and the parapets'.
const RAIL_HIGH: f32 = 1.0;
const PARAPET_HIGH: f32 = 0.85;
/// The masonry under the deck at its thinnest, and over the arch's crown (m).
const ARCH_SLAB: f32 = 0.6;
const ARCH_CROWN: f32 = 0.9;
/// How far (m) the arch springs below the ground at each end, so its foot is in the bank.
const ARCH_FOOT: f32 = 0.4;
/// The arch springs no lower than this (m) under the deck's top.
const ARCH_DEPTH: f32 = 12.0;
/// Under an arch lower than this over the ground (m), creatures can't walk: its feet block it.
const ARCH_HEADROOM: f32 = 1.8;
/// A pier between arches is this share of an arch's span thick along the bridge, within these (m).
const PIER_SHARE: f32 = 0.18;
const PIER_MIN: f32 = 1.0;
const PIER_MAX: f32 = 3.0;
/// A pier's cutwaters reach out from the bridge's sides this share of its thickness, and rise this far (m) above the higher
/// of the arches' springs beside it.
const CUTWATER_REACH: f32 = 0.6;
const CUTWATER_OVER: f32 = 1.0;
/// An arch beside a pier rises at least this much (m) from where it springs to its crown.
const PIER_RISE_MIN: f32 = 1.0;
/// A rope bridge's slats: one every this many metres, this long along it and this thick (m).
const SLAT_EVERY: f32 = 0.4;
const SLAT_LONG: f32 = 0.3;
const SLAT_THICK: f32 = 0.06;
/// Its ropes' half thickness (m): the two under the slats, the handrails, and the ties between them every [`TIE_EVERY`] metres.
const ROPE_HALF: f32 = 0.04;
const RAIL_ROPE_HALF: f32 = 0.03;
const TIE_HALF: f32 = 0.012;
const TIE_EVERY: f32 = 1.0;
/// Its posts at the banks: half their thickness, how far they reach over the handrails and how deep into the bank (m).
const ROPE_POST_HALF: f32 = 0.13;
const ROPE_POST_OVER: f32 = 0.3;
const ROPE_POST_FOOT: f32 = 0.6;
/// The deck is cut every this many metres along, so it follows its ramps and the arch its curve.
const STEP: f32 = 0.5;
/// How many metres one repeat of a texture covers (the starter library's 2 m for planks and cobbles, 4 m for the timber and walls).
const FINE_M: f32 = 2.0;
const COARSE_M: f32 = 4.0;

/// Triangles gathered by texture.
#[derive(Default)]
struct Mesh {
    groups: Vec<(String, Vec<[[f32; 3]; 3]>, Vec<[[f32; 2]; 3]>)>,
    footprint: Vec<[[f32; 2]; 3]>,
}

impl Mesh {
    fn tri(&mut self, texture: &str, t: [[f32; 3]; 3], uv: [[f32; 2]; 3], out: [f32; 3]) {
        let n = normal(t);
        let (t, uv) = if dot(n, out) < 0.0 { ([t[0], t[2], t[1]], [uv[0], uv[2], uv[1]]) } else { (t, uv) };
        let k = match self.groups.iter().position(|g| g.0 == texture) {
            Some(k) => k,
            None => {
                self.groups.push((texture.to_string(), Vec::new(), Vec::new()));
                self.groups.len() - 1
            }
        };
        self.groups[k].1.push(t);
        self.groups[k].2.push(uv);
    }

    /// Quad a-b-c-d (in order round it), facing `out`, its corners at texture coordinates `uv`.
    fn quad_uv(&mut self, texture: &str, q: [[f32; 3]; 4], uv: [[f32; 2]; 4], out: [f32; 3]) {
        self.tri(texture, [q[0], q[1], q[2]], [uv[0], uv[1], uv[2]], out);
        self.tri(texture, [q[0], q[2], q[3]], [uv[0], uv[2], uv[3]], out);
    }

    /// Quad a-b-c-d (in order round it), facing `out`, its texture laid by `uv` (metres to texture coordinates).
    fn quad(&mut self, texture: &str, q: [[f32; 3]; 4], out: [f32; 3], uv: &dyn Fn([f32; 3]) -> [f32; 2]) {
        let u = q.map(uv);
        self.tri(texture, [q[0], q[1], q[2]], [u[0], u[1], u[2]], out);
        self.tri(texture, [q[0], q[2], q[3]], [u[0], u[2], u[3]], out);
    }

    fn flat(self) -> Flat {
        let mut f = Flat::default();
        for (texture, tris, uvs) in self.groups {
            f.mesh.groups.push((texture, f.mesh.positions.len() / 3, tris.len()));
            f.mesh.transparency.push(0);
            for (t, uv) in tris.into_iter().zip(uvs) {
                let n = normal(t);
                f.mesh.positions.extend(t);
                f.mesh.uvs.extend(uv);
                f.normals.extend([n; 3]);
            }
        }
        f.mesh.footprint = self.footprint;
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &f.mesh.positions {
            for c in 0..3 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
            }
        }
        if !f.mesh.positions.is_empty() {
            (f.mesh.min, f.mesh.max) = (lo, hi);
        }
        f
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Triangle `t`'s unit normal, its corners anticlockwise seen from the side it faces.
fn normal(t: [[f32; 3]; 3]) -> [f32; 3] {
    let (a, b) = ([t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]], [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]]);
    let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let len = dot(n, n).sqrt();
    if len > 0.0 { n.map(|c| c / len) } else { [0.0, 0.0, 1.0] }
}

/// The bridge's frame: area points from metres along its middle line (bending with it), across it (left positive) and up.
struct Frame<'a> {
    line: &'a crate::heightmap::Line,
    /// The deck's texture, and whether it is laid with its width across the deck rather than along it ([`deck_turned`]).
    deck: Option<(&'a str, bool)>,
    /// How far (m) either side of its middle an old bridge's deck is trodden, where less moss grows.
    tread: Option<f32>,
}

impl<'a> Frame<'a> {
    fn of(b: &'a Bridge) -> Frame<'a> {
        Frame { line: &b.line, deck: None, tread: None }
    }

    fn at(&self, s: f32, t: f32, z: f32) -> [f32; 3] {
        let p = self.line.at(s, t);
        [p[0], p[1], z]
    }

    /// A direction in the frame where it is `at` metres along (`along`, `across`, up) in area axes.
    fn dir(&self, at: f32, along: f32, across: f32, z: f32) -> [f32; 3] {
        let d = self.line.tangent(at);
        [d[0] * along - d[1] * across, d[1] * along + d[0] * across, z]
    }
}

/// A beam swept along the bridge from `s0` to `s1`, between `t0` and `t1` across it, its top at `top(s)` and its bottom at
/// `bottom(s)` (heights, m): its top in `top_tex`, its other faces in `side_tex`; `caps` closes its ends.
fn sweep(
    m: &mut Mesh,
    f: &Frame<'_>,
    [s0, s1]: [f32; 2],
    [t0, t1]: [f32; 2],
    top: &dyn Fn(f32) -> f32,
    bottom: &dyn Fn(f32) -> f32,
    [top_tex, side_tex]: [&str; 2],
    caps: bool,
) {
    let n = ((s1 - s0) / STEP).ceil().max(1.0) as usize;
    let stations: Vec<f32> = (0..=n).map(|k| s0 + (s1 - s0) * k as f32 / n as f32).collect();
    // The deck's top is laid along the bridge (round its bends), its boards across it.
    let deck_uv = f.deck.filter(|(t, _)| *t == top_tex).map(|(_, turned)| {
        let m = if top_tex == side_tex { COARSE_M } else { FINE_M };
        move |s: f32, t: f32| if turned { [t / m, s / m] } else { [s / m, t / m] }
    });
    let fine = |p: [f32; 3]| [p[0] / FINE_M, p[1] / FINE_M];
    // Upright faces take the texture along the bridge (round its bends) and up, so it isn't smeared.
    let up = |s: f32, z: f32| [s / COARSE_M, -z / COARSE_M];
    let level = |p: [f32; 3]| [p[0] / COARSE_M, p[1] / COARSE_M];
    let top_uv: &dyn Fn([f32; 3]) -> [f32; 2] = if top_tex == side_tex { &level } else { &fine };
    // The underside's texture runs along it as it curves (an arch's is near upright at its feet), not as seen from above.
    let mut run = 0.0;
    for w in stations.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (ta, tb, ba, bb) = (top(a), top(b), bottom(a), bottom(b));
        let q = [f.at(a, t0, ta), f.at(b, t0, tb), f.at(b, t1, tb), f.at(a, t1, ta)];
        match deck_uv {
            // (an old one's in strips, for the moss beside its trodden middle)
            Some(uv) if f.tread.is_some_and(|x| t0 < -x && t1 > x) => {
                let x = f.tread.unwrap_or_default();
                for [l, r] in [[t0, -x], [-x, x], [x, t1]] {
                    let q = [f.at(a, l, ta), f.at(b, l, tb), f.at(b, r, tb), f.at(a, r, ta)];
                    m.quad_uv(top_tex, q, [uv(a, l), uv(b, l), uv(b, r), uv(a, r)], [0.0, 0.0, 1.0]);
                }
            }
            Some(uv) => m.quad_uv(top_tex, q, [uv(a, t0), uv(b, t0), uv(b, t1), uv(a, t1)], [0.0, 0.0, 1.0]),
            None => m.quad(top_tex, q, [0.0, 0.0, 1.0], top_uv),
        }
        let next = run + ((b - a).powi(2) + (bb - ba).powi(2)).sqrt();
        if ba < ta - 1e-3 || bb < tb - 1e-3 {
            let curved = |t: f32, v: f32| [t / COARSE_M, v / COARSE_M];
            let q = [f.at(a, t0, ba), f.at(b, t0, bb), f.at(b, t1, bb), f.at(a, t1, ba)];
            let u = [curved(t0, run), curved(t0, next), curved(t1, next), curved(t1, run)];
            let down = [0.0, 0.0, -1.0];
            m.quad_uv(side_tex, q, u, down);
            let mid = (a + b) / 2.0;
            for (t, out) in [(t1, 1.0), (t0, -1.0)] {
                let q = [f.at(a, t, ba), f.at(b, t, bb), f.at(b, t, tb), f.at(a, t, ta)];
                m.quad_uv(side_tex, q, [up(a, ba), up(b, bb), up(b, tb), up(a, ta)], f.dir(mid, 0.0, out, 0.0));
            }
        }
        run = next;
    }
    if caps {
        for (s, out) in [(s0, -1.0), (s1, 1.0)] {
            let (zt, zb) = (top(s), bottom(s));
            cap(m, f, s, [t0, t1], [zb, zt], out, side_tex);
        }
    }
}

/// An upright post centred at (`s`, `t`), `half` metres a side each way, from `z0` up to `z1`.
fn post(m: &mut Mesh, f: &Frame<'_>, s: f32, t: f32, half: f32, [z0, z1]: [f32; 2], texture: &str) {
    sweep(m, f, [s - half, s + half], [t - half, t + half], &|_| z1, &|_| z0, [texture, texture], true);
}

/// A rope of square section, `half` metres from its middle to each side, along `path` (area points), facing out on all four
/// sides; `texture`'s width runs round it and its length along it, as [`ROPE`]'s strand.
fn rope(m: &mut Mesh, texture: &str, path: &[[f32; 3]], half: f32) {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let unit = |v: [f32; 3]| {
        let l = dot(v, v).sqrt().max(1e-6);
        v.map(|c| c / l)
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    // One repeat of the texture's width covers about a rope's girth along it.
    let repeat = 8.0 * half;
    let mut run = 0.0;
    for w in path.windows(2) {
        let (p, q) = (w[0], w[1]);
        let along = sub(q, p);
        let l = dot(along, along).sqrt();
        if l < 1e-4 {
            continue;
        }
        let tangent = along.map(|c| c / l);
        let reference = if tangent[2].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let side = unit(cross(tangent, reference));
        let up = cross(side, tangent);
        // Its four faces' outward directions, round it.
        let outs = [up, side, up.map(|c| -c), side.map(|c| -c)];
        for k in 0..4 {
            let (o, next) = (outs[k], outs[(k + 1) % 4]);
            let corner = |c: [f32; 3], d: [f32; 3], e: [f32; 3]| [0, 1, 2].map(|i| c[i] + (d[i] + e[i]) * half);
            let prev = outs[(k + 3) % 4];
            let (a0, a1) = (corner(p, o, prev), corner(p, o, next));
            let (b0, b1) = (corner(q, o, prev), corner(q, o, next));
            let (u0, u1, v0, v1) = (run / repeat, (run + l) / repeat, k as f32 / 4.0, (k + 1) as f32 / 4.0);
            m.tri(texture, [a0, b0, b1], [[u0, v0], [u1, v0], [u1, v1]], o);
            m.tri(texture, [a0, b1, a1], [[u0, v0], [u1, v1], [u0, v1]], o);
        }
        run += l;
    }
}

/// The textures bridge `b` is built of: its own ([`crate::heightmap::BridgeTextures`]), else its style's.
struct Textures<'a> {
    deck: &'a str,
    wood: &'a str,
    stone: &'a str,
    rope: &'a str,
}

impl<'a> Textures<'a> {
    fn of(b: &'a Bridge) -> Textures<'a> {
        let own = &b.textures;
        let paving = if matches!(b.style, BridgeStyle::Arch) { COBBLES } else { PLANKS };
        Textures {
            deck: own.deck.as_deref().unwrap_or(paving),
            wood: own.wood.as_deref().unwrap_or(TIMBER),
            stone: own.stone.as_deref().unwrap_or(MASONRY),
            rope: own.rope.as_deref().unwrap_or(ROPE),
        }
    }
}

/// Bridge `b`'s model in area metres. `ground` gives the ground's height at an area point, None where there is none to stand on
/// (a chasm): no post or arch foot goes there.
pub fn model(b: &Bridge, ground: &dyn Fn(f32, f32) -> Option<f32>) -> Flat {
    let flat = as_new(b, ground);
    match b.age {
        Some(age) => aged(b, &flat, age, ground),
        None => flat,
    }
}

/// How far (m) either side of its middle the deck of `b` is trodden.
fn tread(b: &Bridge) -> f32 {
    (b.width / 2.0 - 0.45).max(b.width * 0.25)
}

/// `flat`, the model of `b`, stained, mossy and grown over: moss least where it is trodden, ivy from its banks along its sides, never
/// over the deck.
fn aged(b: &Bridge, flat: &Flat, age: crate::ageing::Age, ground: &dyn Fn(f32, f32) -> Option<f32>) -> Flat {
    let len = b.length();
    // (The ground under its middle to the centimetre, all the editor knows of it: the same ivy in the view and the export.)
    let n = (len / STEP).ceil().max(1.0) as usize;
    let under: Vec<Option<f32>> = (0..=n)
        .map(|k| {
            let p = b.line.at(len * k as f32 / n as f32, 0.0);
            ground(p[0], p[1]).map(|g| (g * 100.0).round() / 100.0)
        })
        .collect();
    let tread = tread(b);
    // (How far over the deck a place is, and across it.)
    let on = |p: [f32; 3]| {
        let (s, t) = b.frame(p[0], p[1]);
        (s, t, p[2] - b.height_along(s.clamp(0.0, len)) - LIFT)
    };
    let up = |p: [f32; 3]| profile_at(&under, b.frame(p[0], p[1]).0 / len * n as f32).map_or(ARCH_DEPTH, |g| p[2] - g);
    crate::ageing::bridge(
        flat,
        age,
        &crate::ageing::Span {
            long: len,
            up: &up,
            moss: &|p, n| {
                let (_, t, over) = on(p);
                if n[2] > 0.6 && over.abs() < 0.1 && t.abs() < tread + 0.02 { 0.45 } else { 1.0 }
            },
            // (over the deck, and close under it, only on what faces away from it: anything else would hang into the way across, or
            // come up through its boards)
            grows: &|p, n| {
                let (s, t, over) = on(p);
                let d = b.line.tangent(s.clamp(0.0, len));
                over < -0.8 || (n[1] * d[0] - n[0] * d[1]) * t.signum() > 0.5
            },
            roots: &|p| {
                let (s, _, _) = on(p);
                up(p) < 0.5 && (s < 2.5 || s > len - 2.5)
            },
        },
    )
}

/// The height `k` steps along the ground under a bridge's middle, `profile`; None in a chasm.
fn profile_at(profile: &[Option<f32>], k: f32) -> Option<f32> {
    let k = k.clamp(0.0, (profile.len() - 1) as f32);
    let (i, t) = (k.floor() as usize, k.fract());
    let (a, b) = (profile[i], profile[(i + 1).min(profile.len() - 1)]);
    match (a, b) {
        (Some(a), Some(b)) => Some(a + (b - a) * t),
        (Some(a), None) if t < 0.5 => Some(a),
        (None, Some(b)) if t >= 0.5 => Some(b),
        _ => None,
    }
}

/// Bridge `b` whole but for what its wear has broken (see [`model`]).
fn as_new(b: &Bridge, ground: &dyn Fn(f32, f32) -> Option<f32>) -> Flat {
    if let BridgeStyle::Kit(kit) = &b.style {
        let game = crate::models::game();
        return kit_model(b, kit, &|model| game.as_ref().map_err(|e| anyhow::anyhow!("{e:#}")).and_then(|g| crate::models::flat(g, model)));
    }
    let tex = Textures::of(b);
    let f = Frame { deck: Some((tex.deck, deck_turned(tex.deck) != b.turn)), tread: b.age.map(|_| tread(b)), ..Frame::of(b) };
    let worn = b.age.and_then(Worn::of);
    let len = b.length();
    let half = b.width / 2.0;
    let deck = |s: f32| b.height_along(s) + LIFT;
    let mut m = Mesh::default();
    match b.style {
        BridgeStyle::Kit(_) => unreachable!("built above"),
        BridgeStyle::Planks => {
            let under = |s: f32| deck(s) - PLANK_THICK;
            let d = Deck { len, half, top: &deck };
            match worn {
                Some(w) => worn::boards(&mut m, &f, &tex, &d, w),
                None => sweep(&mut m, &f, [0.0, len], [-half, half], &deck, &under, [tex.deck, tex.wood], true),
            }
            // Two beams under the deck's edges.
            let beam = |s: f32| under(s) - BEAM_DEEP;
            for t in [-half + 0.1, half - 0.35] {
                sweep(&mut m, &f, [0.0, len], [t, t + 0.25], &under, &beam, [tex.wood, tex.wood], true);
            }
            // Pairs of posts under the beams, where the ground is far enough below, and a cross beam between them.
            let pairs = (len / POST_SPAN).ceil().max(1.0) as usize;
            for k in 1..pairs {
                let s = len * k as f32 / pairs as f32;
                let foot = |t: f32| {
                    let p = f.at(s, t, 0.0);
                    ground(p[0], p[1]).filter(|g| (POST_MIN..POST_MAX).contains(&(beam(s) - g)))
                };
                let (left, right) = (foot(half - 0.225), foot(-half + 0.225));
                let (Some(gl), Some(gr)) = (left, right) else { continue };
                for (t, g) in [(half - 0.225, gl), (-half + 0.225, gr)] {
                    post(&mut m, &f, s, t, 0.125, [g - 0.3, beam(s)], tex.wood);
                    let c = [
                        f.at(s - 0.2, t - 0.2, 0.0),
                        f.at(s + 0.2, t - 0.2, 0.0),
                        f.at(s + 0.2, t + 0.2, 0.0),
                        f.at(s - 0.2, t + 0.2, 0.0),
                    ];
                    m.footprint.push([[c[0][0], c[0][1]], [c[1][0], c[1][1]], [c[2][0], c[2][1]]]);
                    m.footprint.push([[c[0][0], c[0][1]], [c[2][0], c[2][1]], [c[3][0], c[3][1]]]);
                }
                sweep(
                    &mut m,
                    &f,
                    [s - 0.1, s + 0.1],
                    [-half + 0.1, half - 0.1],
                    &|_| beam(s),
                    &|_| beam(s) - 0.2,
                    [tex.wood, tex.wood],
                    true,
                );
            }
            if let Some(w) = worn.filter(|_| b.rails) {
                worn::rails(&mut m, &f, &tex, &d, w);
            } else if b.rails {
                let posts = (len / RAIL_SPAN).ceil().max(1.0) as usize;
                for side in [-1.0f32, 1.0] {
                    let t = side * (half - 0.08);
                    for k in 0..=posts {
                        let s = (len * k as f32 / posts as f32).clamp(0.08, (len - 0.08).max(0.08));
                        post(&mut m, &f, s, t, 0.07, [deck(s) - 0.05, deck(s) + RAIL_HIGH], tex.wood);
                    }
                    for (z0, z1) in [(RAIL_HIGH - 0.12, RAIL_HIGH - 0.02), (RAIL_HIGH * 0.5 - 0.05, RAIL_HIGH * 0.5 + 0.04)] {
                        sweep(
                            &mut m,
                            &f,
                            [0.0, len],
                            [t - 0.05, t + 0.05],
                            &|s| deck(s) + z1,
                            &|s| deck(s) + z0,
                            [tex.wood, tex.wood],
                            true,
                        );
                    }
                }
            }
        }
        BridgeStyle::Arch => arch_bridge(&mut m, b, &tex, &f, &deck, ground, worn),
        BridgeStyle::Rope { .. } => rope_bridge(&mut m, b, &tex, &f, &deck, worn),
    }
    m.flat()
}

/// A rope bridge's slats, ropes and posts (see [`model`]): `deck(s)`, its slats' top `s` metres along.
fn rope_bridge(m: &mut Mesh, b: &Bridge, tex: &Textures<'_>, f: &Frame<'_>, deck: &dyn Fn(f32) -> f32, worn: Option<Worn>) {
    let len = b.length();
    let half = b.width / 2.0;
    let n = (len / SLAT_EVERY).floor().max(1.0) as usize;
    let gap = (len - SLAT_LONG) / n.max(1) as f32;
    if let Some(w) = worn {
        worn::slats(m, f, tex, &Deck { len, half, top: deck }, w);
    }
    for k in (0..=n).filter(|_| worn.is_none()) {
        let s0 = (k as f32 * gap).min(len - SLAT_LONG).max(0.0);
        let s1 = (s0 + SLAT_LONG).min(len);
        sweep(m, f, [s0, s1], [-half, half], deck, &|s| deck(s) - SLAT_THICK, [tex.deck, tex.deck], true);
    }
    // The ropes follow the deck every half metre.
    let stations: Vec<f32> = {
        let n = (len / STEP).ceil().max(1.0) as usize;
        (0..=n).map(|k| len * k as f32 / n as f32).collect()
    };
    let along = |t: f32, over: f32| -> Vec<[f32; 3]> { stations.iter().map(|&s| f.at(s, t, deck(s) + over)).collect() };
    let under = -SLAT_THICK - ROPE_HALF;
    for side in [-1.0f32, 1.0] {
        rope(m, tex.rope, &along(side * (half - 0.2), under), ROPE_HALF);
        if b.rails {
            let high = |s: f32| deck(s) + RAIL_HIGH - worn::slack(worn, len, side, s);
            let rail: Vec<[f32; 3]> = stations.iter().map(|&s| f.at(s, side * half, high(s))).collect();
            rope(m, tex.rope, &rail, RAIL_ROPE_HALF);
            let ties = (len / TIE_EVERY).round().max(1.0) as usize;
            for k in (1..ties).filter(|&k| !worn::untied(worn, side, k)) {
                let s = len * k as f32 / ties as f32;
                rope(m, tex.rope, &[f.at(s, side * (half - 0.2), deck(s) + under), f.at(s, side * half, high(s))], TIE_HALF);
            }
        }
        // A post either side of each bank's edge it hangs from, beside the deck, into the bank; it blocks walking where it stands.
        let BridgeStyle::Rope { hang, .. } = b.style else { unreachable!("a rope bridge") };
        for s in hang.map(|h| h * len) {
            let z = b.height_along(s);
            let t = side * (half + ROPE_POST_HALF - 0.03);
            post(m, f, s, t, ROPE_POST_HALF, [z - ROPE_POST_FOOT, z + LIFT + RAIL_HIGH + ROPE_POST_OVER], tex.wood);
            let r = ROPE_POST_HALF + 0.05;
            let c = [f.at(s - r, t - r, 0.0), f.at(s + r, t - r, 0.0), f.at(s + r, t + r, 0.0), f.at(s - r, t + r, 0.0)];
            m.footprint.push([[c[0][0], c[0][1]], [c[1][0], c[1][1]], [c[2][0], c[2][1]]]);
            m.footprint.push([[c[0][0], c[0][1]], [c[2][0], c[2][1]], [c[3][0], c[3][1]]]);
        }
    }
}

/// A stone bridge's masonry and parapets (see [`model`]). Its arches span where the ground falls away under the deck (with room
/// for a crown), `b.arches` of them side by side on piers, each pier where there is ground to stand it on (one over a chasm is
/// left out, the arches beside it made one). Each arch springs from the lowest ground under it (a little into it, no lower than
/// [`ARCH_DEPTH`] under the deck, over a chasm or a deep gorge) and rises in a half ellipse to its crown, [`ARCH_CROWN`] under the
/// deck; beyond them the masonry goes down into the banks, and each pier down into the ground, with a cutwater either side.
/// Never nearer the deck than [`ARCH_SLAB`].
fn arch_bridge(
    m: &mut Mesh,
    b: &Bridge,
    tex: &Textures<'_>,
    f: &Frame<'_>,
    deck: &dyn Fn(f32) -> f32,
    ground: &dyn Fn(f32, f32) -> Option<f32>,
    worn: Option<Worn>,
) {
    let len = b.length();
    let half = b.width / 2.0;
    let n = (len / STEP).ceil().max(1.0) as usize;
    let at = |s: f32| {
        let p = f.at(s, 0.0, 0.0);
        ground(p[0], p[1])
    };
    let stations: Vec<f32> = (0..=n).map(|k| len * k as f32 / n as f32).collect();
    let top = stations.iter().map(|&s| b.height_along(s)).fold(f32::MIN, f32::max);
    let open: Vec<f32> = stations.iter().copied().filter(|&s| at(s).is_none_or(|g| g < b.height_along(s) - ARCH_CROWN - 0.3)).collect();
    let span = open.first().zip(open.last()).map(|(&a, &z)| ((a - STEP).max(0.0), (z + STEP).min(len)));
    // The piers, [start, end] along the bridge, between equal arches.
    let mut piers: Vec<[f32; 2]> = Vec::new();
    if let Some((a, z)) = span
        && b.arches > 1
    {
        let k = b.arches as f32;
        let thick = (PIER_SHARE * (z - a) / k).clamp(PIER_MIN, PIER_MAX);
        let clear = ((z - a) - (k - 1.0) * thick) / k;
        if clear >= PIER_MIN {
            for i in 1..b.arches {
                let p0 = a + i as f32 * clear + (i - 1) as f32 * thick;
                if at(p0 + thick / 2.0).is_some() {
                    piers.push([p0, p0 + thick]);
                }
            }
        }
    }
    // Each pier's foot, in the ground under it.
    let feet: Vec<f32> =
        piers.iter().map(|&[p0, p1]| [p0, (p0 + p1) / 2.0, p1].into_iter().filter_map(at).fold(f32::MAX, f32::min) - ARCH_FOOT).collect();
    // The arches' openings, between the banks and the piers, and the height each springs from.
    let openings: Vec<(f32, f32)> = span.map_or_else(Vec::new, |(a, z)| {
        let ends = std::iter::once(a).chain(piers.iter().map(|p| p[1]));
        ends.zip(piers.iter().map(|p| p[0]).chain(std::iter::once(z))).collect()
    });
    let springs: Vec<f32> = openings
        .iter()
        .enumerate()
        .map(|(i, &(a, z))| {
            let floor = stations.iter().filter(|&&s| (a..=z).contains(&s)).filter_map(|&s| at(s)).fold(f32::MAX, f32::min);
            let spring = (floor - ARCH_FOOT).max(top - ARCH_DEPTH);
            // Beside a pier, from its top, with room to walk under it there: only the pier blocks the way, as one obstacle
            // the game's search goes round (a low arch beside it would make the obstacle larger and ragged). Never so high it
            // has no rise.
            let beside = [i.checked_sub(1), (i < piers.len()).then_some(i)];
            let pier_top = beside.into_iter().flatten().map(|j| feet[j] + ARCH_FOOT + ARCH_HEADROOM + 0.1).fold(f32::MIN, f32::max);
            let crown = b.height_along((a + z) / 2.0) - ARCH_CROWN;
            spring.max(pier_top.min(crown - PIER_RISE_MIN)).max(spring)
        })
        .collect();
    // The underside of arch `i` (and the bank beyond it), `s` metres along.
    let arch = |i: usize, s: f32| {
        let spring = springs.get(i).copied().unwrap_or(f32::MAX);
        let under = match openings.get(i) {
            Some(&(a, z)) if (a..=z).contains(&s) => {
                let (mid, half_span) = ((a + z) / 2.0, ((z - a) / 2.0).max(1e-3));
                let rise = (b.height_along(mid) - ARCH_CROWN - spring).max(0.0);
                let u = (s - mid) / half_span;
                spring + rise * (1.0 - u * u).max(0.0).sqrt()
            }
            _ => at(s).map_or(spring, |g| g - ARCH_FOOT),
        };
        under.min(deck(s) - ARCH_SLAB)
    };
    let pier = |j: usize, s: f32| feet[j].min(deck(s) - ARCH_SLAB);
    // The masonry's underside anywhere along it.
    let under = |s: f32| match piers.iter().position(|p| (p[0]..=p[1]).contains(&s)) {
        Some(j) => pier(j, s),
        None => arch(piers.iter().filter(|p| p[1] <= s).count(), s),
    };
    if piers.is_empty() {
        sweep(m, f, [0.0, len], [-half, half], deck, &|s| arch(0, s), [tex.deck, tex.stone], true);
    } else {
        let mut from = 0.0;
        for (j, &[p0, p1]) in piers.iter().enumerate() {
            sweep(m, f, [from, p0], [-half, half], deck, &|s| arch(j, s), [tex.deck, tex.stone], false);
            sweep(m, f, [p0, p1], [-half, half], deck, &|s| pier(j, s), [tex.deck, tex.stone], false);
            // The pier's faces under the arches either side.
            cap(m, f, p0, [-half, half], [pier(j, p0), arch(j, p0)], -1.0, tex.stone);
            cap(m, f, p1, [-half, half], [pier(j, p1), arch(j + 1, p1)], 1.0, tex.stone);
            cutwaters(m, f, [p0, p1], half, [feet[j], springs[j].max(springs[j + 1]) + CUTWATER_OVER], deck, tex.stone);
            from = p1;
        }
        sweep(m, f, [from, len], [-half, half], deck, &|s| arch(piers.len(), s), [tex.deck, tex.stone], false);
        cap(m, f, 0.0, [-half, half], [under(0.0), deck(0.0)], -1.0, tex.stone);
        cap(m, f, len, [-half, half], [under(len), deck(len)], 1.0, tex.stone);
    }
    // Too little room under the masonry to walk: its feet and piers, where the ground is, each run of them one rectangle (fewer
    // edges for the game's search to test a walk against).
    let low = |k: usize| {
        let (s0, s1) = (len * k as f32 / n as f32, len * (k + 1) as f32 / n as f32);
        let mid = f.at((s0 + s1) / 2.0, 0.0, 0.0);
        ground(mid[0], mid[1]).is_some_and(|g| under((s0 + s1) / 2.0) - g < ARCH_HEADROOM && b.height_along((s0 + s1) / 2.0) - g > 0.5)
    };
    let mut k = 0;
    while k < n {
        if !low(k) {
            k += 1;
            continue;
        }
        let first = k;
        while k < n && low(k) {
            k += 1;
        }
        let (s0, s1) = (len * first as f32 / n as f32, len * k as f32 / n as f32);
        let c = [f.at(s0, -half, 0.0), f.at(s1, -half, 0.0), f.at(s1, half, 0.0), f.at(s0, half, 0.0)];
        m.footprint.push([[c[0][0], c[0][1]], [c[1][0], c[1][1]], [c[2][0], c[2][1]]]);
        m.footprint.push([[c[0][0], c[0][1]], [c[2][0], c[2][1]], [c[3][0], c[3][1]]]);
    }
    if let Some(w) = worn.filter(|_| b.rails) {
        worn::parapets(m, f, tex, &Deck { len, half, top: deck }, 0.3, w);
    } else if b.rails {
        for t in [-half, half - 0.3] {
            sweep(m, f, [0.0, len], [t, t + 0.3], &|s| deck(s) + PARAPET_HIGH, deck, [tex.stone, tex.stone], true);
        }
    }
}

/// An upright face across the bridge `s` metres along, between `t0` and `t1` across it, from `z0` up to `z1`, facing along it
/// (`out` 1) or back (-1); none if `z1` isn't above `z0`.
fn cap(m: &mut Mesh, f: &Frame<'_>, s: f32, [t0, t1]: [f32; 2], [z0, z1]: [f32; 2], out: f32, texture: &str) {
    if z0 < z1 - 1e-3 {
        let uv = |t: f32, z: f32| [t / COARSE_M, -z / COARSE_M];
        let q = [f.at(s, t0, z0), f.at(s, t1, z0), f.at(s, t1, z1), f.at(s, t0, z1)];
        m.quad_uv(texture, q, [uv(t0, z0), uv(t1, z0), uv(t1, z1), uv(t0, z1)], f.dir(s, out, 0.0, 0.0));
    }
}

/// The cutwaters of the pier from `p0` to `p1` along the bridge: a pointed nose of masonry on each side, as long as the pier is
/// thick and [`CUTWATER_REACH`] of it out from the bridge's side, from `foot` up to `top`, its top sloping up to the side. They
/// block walking where they stand.
fn cutwaters(m: &mut Mesh, f: &Frame<'_>, [p0, p1]: [f32; 2], half: f32, [foot, top]: [f32; 2], deck: &dyn Fn(f32) -> f32, texture: &str) {
    let mid = (p0 + p1) / 2.0;
    let reach = (p1 - p0) * CUTWATER_REACH;
    // Its top meets the bridge's side this much higher than at its point, and never nearer the deck than the arches.
    let top = top.min(deck(mid) - ARCH_SLAB - reach * 0.8);
    if top < foot + 0.5 {
        return;
    }
    let level = |p: [f32; 3]| [p[0] / COARSE_M, p[1] / COARSE_M];
    for side in [-1.0f32, 1.0] {
        let point = f.at(mid, side * (half + reach), 0.0);
        let (a, z) = (f.at(p0, side * half, 0.0), f.at(p1, side * half, 0.0));
        let up = |p: [f32; 3], h: f32| [p[0], p[1], h];
        let high = top + reach * 0.8;
        for (corner, out) in [(a, f.dir(p0, -1.0, side, 0.0)), (z, f.dir(p1, 1.0, side, 0.0))] {
            let face = move |p: [f32; 3]| [((p[0] - corner[0]).powi(2) + (p[1] - corner[1]).powi(2)).sqrt() / COARSE_M, -p[2] / COARSE_M];
            m.quad(texture, [up(corner, foot), up(point, foot), up(point, top), up(corner, high)], out, &face);
        }
        let t = [up(a, high), up(z, high), up(point, top)];
        m.tri(texture, t, t.map(level), [0.0, 0.0, 1.0]);
        m.footprint.push([[a[0], a[1]], [z[0], z[1]], [point[0], point[1]]]);
    }
}

/// The model of the bridge the editor shows (`GET /api/bridge`): `j` is its area-file entry (`from`, `to`, `width`, `deck`, `style`,
/// `rails`) with `ground`, the ground's height at even steps along its middle from `from` to `to` (null: a chasm), the
/// editor's ground as it is now, not yet saved.
pub fn preview(j: &serde_json::Value) -> anyhow::Result<Flat> {
    let profile: Vec<Option<f32>> =
        j["ground"].as_array().map_or_else(Vec::new, |a| a.iter().map(|h| h.as_f64().map(|h| h as f32)).collect());
    anyhow::ensure!(profile.len() >= 2 && profile.len() <= 4096, "bridge: ground is its heights along it, 2 to 4096 of them");
    let ends = profile.first().copied().flatten().zip(profile.last().copied().flatten());
    let mut list = crate::heightmap::bridges_of(&serde_json::Value::Array(vec![j.clone()]), |_, _| 0.0)?;
    let mut b = list.pop().expect("one bridge in, one out");
    let len = b.length();
    if let Some((a, z)) = ends {
        b.z = [a, z];
    }
    let frame = (b.clone(), (profile.len() - 1) as f32 / len);
    let ground = |x: f32, y: f32| profile_at(&profile, frame.0.frame(x, y).0 * frame.1);
    // (A rope's sag was fitted to no ground: again, to this.)
    b.fit_rope(&ground);
    Ok(model(&b, &ground))
}

/// The walkmesh surface (surfacemat.2da row: its footsteps) of bridge `b`'s deck: its own, else its style's ([`style_surface`]).
/// One the game says isn't walked on is its style's, as a deck nobody could walk on is no bridge.
pub fn surface(b: &Bridge) -> u32 {
    match b.surface {
        Some(m) if walkable(m) != Some(false) => m,
        _ => style_surface(&b.style),
    }
}

/// Whether the game walks on surfacemat.2da row `m`; None without the game.
fn walkable(m: u32) -> Option<bool> {
    let table = crate::models::game().ok()?.table("surfacemat").ok()?;
    Some(table.get(m as usize, "Walk").is_some_and(|v| v.trim() == "1"))
}

/// The walkmesh surface of a deck of style `style`: the server's for it (`LANDSCAPER_BRIDGE_SURFACES`), else wood for planks
/// and rope, stone for an arch; a kit's own.
pub fn style_surface(style: &BridgeStyle) -> u32 {
    let (name, built_in) = match style {
        BridgeStyle::Planks => ("planks", 5),
        BridgeStyle::Arch => ("arch", 4),
        BridgeStyle::Rope { .. } => ("rope", 5),
        BridgeStyle::Kit(kit) => return kit.surface,
    };
    server_surfaces(crate::config::setting(SURFACES).as_deref()).get(name).copied().unwrap_or(built_in)
}

/// The setting that gives each style's deck surface, as `planks=5, arch=4, rope=5`.
pub const SURFACES: &str = "LANDSCAPER_BRIDGE_SURFACES";

/// [`SURFACES`]' surfaces by style; an entry that isn't `<planks|arch|rope>=<row>` is said and left out.
fn server_surfaces(setting: Option<&str>) -> std::collections::BTreeMap<&'static str, u32> {
    let mut out = std::collections::BTreeMap::new();
    for entry in setting.unwrap_or("").split([',', ';', '\n']).filter(|e| !e.trim().is_empty()) {
        let parsed = entry.split_once('=').and_then(|(k, v)| {
            let k = ["planks", "arch", "rope"].into_iter().find(|s| s.eq_ignore_ascii_case(k.trim()))?;
            let v = v.trim().parse::<u32>().ok().filter(|&v| u64::from(v) <= crate::heightmap::MAX_SURFACE)?;
            Some((k, v))
        });
        match parsed {
            Some((k, v)) => {
                out.insert(k, v);
            }
            None => progress!("{SURFACES}: {entry:?} is not planks, arch or rope = a surfacemat.2da row, so it is ignored"),
        }
    }
    out
}

/// The deck surfaces for the editor's Draw, Bridge (`GET /api/bridge-kits`): each style's, and the game's walkable surfaces
/// (surfacemat.2da's rows with `Walk` 1) to choose from, by row and label.
pub fn surfaces_json() -> serde_json::Value {
    let styles = serde_json::json!({
        "planks": style_surface(&BridgeStyle::Planks),
        "arch": style_surface(&BridgeStyle::Arch),
        "rope": style_surface(&BridgeStyle::Rope { sag: 0.0, hang: [0.0, 1.0] }),
    });
    let rows: Vec<serde_json::Value> =
        walkable_surfaces().into_iter().map(|(row, label)| serde_json::json!({ "row": row, "label": label })).collect();
    serde_json::json!({ "styles": styles, "rows": rows })
}

/// surfacemat.2da's walkable rows (`Walk` 1) and their labels; none without the game.
pub fn walkable_surfaces() -> Vec<(u32, String)> {
    let Some(table) = crate::models::game().ok().and_then(|g| g.table("surfacemat").ok()) else { return Vec::new() };
    (0..table.rows.len())
        .filter(|&r| table.get(r, "Walk").is_some_and(|v| v.trim() == "1"))
        .map(|r| (r as u32, table.get(r, "Label").map_or_else(|| format!("row {r}"), |l| l.trim().to_string())))
        .collect()
}

/// Whether texture `name` is laid on a deck with its width across the deck: its boards run along its width (the game's
/// textures and a hak's alike, read once). The deck is laid along the bridge with the texture's height across it, which runs
/// the boards across the deck as a bridge's are when they run up the picture; a texture whose boards run across the picture
/// is turned. Unknown (no game, a texture it can't read, no grain to tell) is not turned.
fn deck_turned(name: &str) -> bool {
    static SEEN: std::sync::Mutex<Option<std::collections::HashMap<String, bool>>> = std::sync::Mutex::new(None);
    if let Some(&t) = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert_default().get(name) {
        return t;
    }
    let turned = crate::models::game()
        .ok()
        .and_then(|g| nwn_bake::texture::rgba(g, name).ok())
        .and_then(|img| grain(img.width as usize, img.height as usize, &img.data))
        == Some(Grain::Across);
    SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert_default().insert(name.to_string(), turned);
    turned
}

/// Which way a picture's boards run.
#[derive(Debug, PartialEq)]
enum Grain {
    /// Up the picture (along its height).
    Up,
    /// Across it (along its width).
    Across,
}

/// The way the boards of a `w` by `h` RGBA picture run, if it has a grain: the seams and grain of boards running up a picture
/// change its brightness most from side to side, of boards running across it from top to bottom. None when neither is a fifth
/// stronger.
fn grain(w: usize, h: usize, rgba: &[u8]) -> Option<Grain> {
    if w < 4 || h < 4 || rgba.len() < w * h * 4 {
        return None;
    }
    let lum = |x: usize, y: usize| {
        let p = &rgba[(y * w + x) * 4..];
        f64::from(p[0]) * 0.299 + f64::from(p[1]) * 0.587 + f64::from(p[2]) * 0.114
    };
    let (mut side, mut up) = (0.0, 0.0);
    for y in 0..h {
        for x in 0..w {
            let l = lum(x, y);
            side += (lum((x + 1) % w, y) - l).abs();
            up += (lum(x, (y + 1) % h) - l).abs();
        }
    }
    if side > up * 1.2 {
        Some(Grain::Up)
    } else if up > side * 1.2 {
        Some(Grain::Across)
    } else {
        None
    }
}

/// One piece of a [`Kit`]: its model, and its walking surface's height over the model's origin and width (m).
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub model: String,
    pub deck: f32,
    pub width: f32,
}

/// A bridge kit: an entry of `bridge_kits.json` (see [`kits`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    /// What the area file names it by, `kit:<id>`.
    pub id: String,
    /// What the editor's Style list shows.
    pub name: String,
    /// Start, middle and end.
    pub pieces: [Piece; 3],
    /// Its deck's walkmesh surface (surfacemat.2da row); wood when not given.
    pub surface: u32,
    /// The models run along their x axis (`"axis": "x"`), not their y (the default): from the start's end to the end's.
    pub along_x: bool,
}

impl Kit {
    /// How wide its deck is walked (m): its narrowest piece's walkable width.
    pub fn width(&self) -> f32 {
        self.pieces.iter().map(|p| p.width).fold(f32::MAX, f32::min)
    }

    fn of(j: &serde_json::Value) -> anyhow::Result<Kit> {
        use anyhow::Context as _;
        let id = j["id"].as_str().filter(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)));
        let id = id.context("a kit's id is letters, digits, _, - and .")?.to_string();
        let piece = |k: &str| -> anyhow::Result<Piece> {
            let p = &j[k];
            let model = p["model"].as_str().filter(|m| !m.is_empty() && m.len() <= 16);
            let model = model.with_context(|| format!("kit {id}: {k}.model is a model's resref"))?.to_ascii_lowercase();
            let deck = p["deck"].as_f64().with_context(|| format!("kit {id}: {k}.deck is its walking height (m)"))? as f32;
            // (A narrower deck isn't crossed: the walkmesh cut along its edges leaves too little.)
            let width = p["width"].as_f64().filter(|w| (2.0..=10.0).contains(w));
            let width = width.with_context(|| format!("kit {id}: {k}.width is its walkable width, 2 to 10 m"))? as f32;
            Ok(Piece { model, deck, width })
        };
        Ok(Kit {
            name: j["name"].as_str().unwrap_or(&id).to_string(),
            pieces: [piece("start")?, piece("middle")?, piece("end")?],
            surface: j["surface"].as_u64().map_or(5, |s| s as u32),
            along_x: j["axis"].as_str() == Some("x"),
            id,
        })
    }
}

/// The bridge kits file: `LANDSCAPER_BRIDGE_KITS`, else `bridge_kits.json` in the data folder.
pub fn kits_file() -> std::path::PathBuf {
    std::env::var_os("LANDSCAPER_BRIDGE_KITS")
        .filter(|v| !v.is_empty())
        .map_or_else(|| crate::paint::data_dir().join("bridge_kits.json"), std::path::PathBuf::from)
}

/// The server's bridge kits, from [`kits_file`]: a JSON list of `{"id", "name", "start", "middle", "end", "surface", "axis"}`,
/// each piece `{"model", "deck", "width"}`. None when there is no file; a kit that can't be read is said and left out.
pub fn kits() -> Vec<std::sync::Arc<Kit>> {
    let path = kits_file();
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(&text) else {
        progress!("{}: not a JSON list of bridge kits", path.display());
        return Vec::new();
    };
    list.iter().filter_map(|j| Kit::of(j).map_err(|e| progress!("{}: {e:#}", path.display())).ok()).map(std::sync::Arc::new).collect()
}

/// The kits for the editor's Style list (`GET /api/bridge-kits`).
pub fn kits_json() -> serde_json::Value {
    let kits: Vec<_> = kits()
        .iter()
        .map(|k| serde_json::json!({ "id": format!("kit:{}", k.id), "name": k.name, "width": k.width(), "surface": k.surface }))
        .collect();
    serde_json::json!({ "kits": kits, "surfaces": surfaces_json() })
}

/// Where a kit's pieces go along a span of `len` m, as (piece: 0 start, 1 middle, 2 end; from, to): the start and end at their
/// own lengths `l`, and between them as many middles as their length fits best (at least one where there is room), each stretched
/// alike so the pieces meet the ends exactly. A span shorter than the start and end has no middle, and they are squeezed alike.
pub fn fit(l: [f32; 3], len: f32) -> Vec<(usize, f32, f32)> {
    let [a, m, c] = l.map(|x| x.max(1e-3));
    let rest = len - a - c;
    if rest <= 0.0 {
        let k = len / (a + c);
        return vec![(0, 0.0, a * k), (2, a * k, len)];
    }
    let n = (rest / m).round().max(1.0) as usize;
    let step = rest / n as f32;
    let mut out = vec![(0, 0.0, a)];
    out.extend((0..n).map(|i| (1, a + step * i as f32, a + step * (i + 1) as f32)));
    out.push((2, len - c, len));
    out
}

/// Bridge `b` built of `kit`'s pieces ([`fit`]), their models from `load`, each piece's walking height at the deck's. A model
/// that can't be read leaves its pieces out (said). A kit blocks nothing under it: its pieces' own walkmeshes are not read.
fn kit_model(b: &Bridge, kit: &Kit, load: &dyn Fn(&str) -> anyhow::Result<std::sync::Arc<Flat>>) -> Flat {
    let f = Frame::of(b);
    let models: Vec<Option<std::sync::Arc<Flat>>> =
        kit.pieces.iter().map(|p| load(&p.model).map_err(|e| progress!("bridge kit {}: {}: {e:#}", kit.id, p.model)).ok()).collect();
    // Each model's extent along its run, and its length.
    let ext: Vec<[f32; 2]> = models
        .iter()
        .map(|m| {
            let along = m.as_ref().map(|m| m.mesh.positions.iter().map(|p| if kit.along_x { p[0] } else { p[1] }));
            along.map_or([0.0, 0.0], |a| a.fold([f32::MAX, f32::MIN], |[lo, hi], v| [lo.min(v), hi.max(v)]))
        })
        .collect();
    let lens = [0, 1, 2].map(|k| (ext[k][1] - ext[k][0]).max(0.0));
    // Each vertex raised by the deck's height where it stands along the bridge: a sloped deck shears its pieces, so their posts
    // stay upright.
    let len = b.length();
    let rise = (b.height_along(len) - b.height_along(0.0)) / len.max(1e-6);
    let deck = |s: f32| b.height_along(s) + LIFT;
    let mut out = Flat::default();
    for (k, s0, s1) in fit(lens, len) {
        let Some(m) = &models[k] else { continue };
        let stretch = (s1 - s0) / lens[k].max(1e-3);
        // Model (along, across to its right, up) to area metres, turned, never mirrored; the frame's across is to the left.
        let local = |p: &[f32; 3]| if kit.along_x { (p[0], -p[1]) } else { (p[1], p[0]) };
        let first = out.mesh.positions.len() / 3;
        let mut stations = Vec::with_capacity(m.mesh.positions.len());
        for p in &m.mesh.positions {
            let (a, r) = local(p);
            let s = s0 + (a - ext[k][0]) * stretch;
            stations.push(s);
            out.mesh.positions.push(f.at(s, -r, deck(s) - kit.pieces[k].deck + p[2]));
        }
        if m.normals.len() == m.mesh.positions.len() {
            for (n, &s) in m.normals.iter().zip(&stations) {
                let (a, r) = local(n);
                // (A normal under the shear z += rise * s, turned with the bridge where it stands.)
                let d = f.dir(s, a - rise * n[2], -r, n[2]);
                let l = d.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-6);
                out.normals.push(d.map(|c| c / l));
            }
        } else {
            out.normals.extend(m.mesh.positions.as_chunks::<3>().0.iter().map(|_| [0.0, 0.0, 1.0]).flat_map(|n| [n; 3]));
        }
        out.mesh.uvs.extend(&m.mesh.uvs);
        out.mesh.groups.extend(m.mesh.groups.iter().map(|(t, a, n)| (t.clone(), first + a, *n)));
        out.mesh.transparency.extend(&m.mesh.transparency);
        if !m.glow.is_empty() || !out.glow.is_empty() {
            out.glow.resize(out.mesh.groups.len() - m.mesh.groups.len(), [0.0; 3]);
            out.glow.extend(if m.glow.is_empty() { vec![[0.0; 3]; m.mesh.groups.len()] } else { m.glow.clone() });
        }
    }
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in &out.mesh.positions {
        for c in 0..3 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    if !out.mesh.positions.is_empty() {
        (out.mesh.min, out.mesh.max) = (lo, hi);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bridge(style: BridgeStyle) -> Bridge {
        Bridge {
            from: [16.0, 25.0],
            to: [44.0, 25.0],
            via: Vec::new(),
            line: crate::heightmap::Line::of([16.0, 25.0], &[], [44.0, 25.0]),
            width: 4.0,
            z: [8.0, 8.0],
            deck: Some(8.0),
            style,
            rails: true,
            arches: 1,
            textures: Default::default(),
            turn: false,
            surface: None,
            age: None,
        }
    }

    #[test]
    fn the_deck_ramps_from_each_bank_to_its_height() {
        let b = Bridge { z: [8.0, 6.0], ..bridge(BridgeStyle::Planks) };
        assert!((b.height_along(0.0) - 8.0).abs() < 1e-5);
        assert!((b.height_along(28.0) - 6.0).abs() < 1e-5, "the lower end meets its bank");
        assert!((b.height_along(14.0) - 8.0).abs() < 1e-5, "level with the higher bank between");
        // 2 m at 0.35 a metre: the ramp is about 5.7 m long.
        assert!((b.height_along(28.0 - 2.0) - (6.0 + 0.7)).abs() < 1e-4);
        // A deck over both banks, too short for its ramps: they meet where they cross.
        let short = Bridge {
            to: [20.0, 25.0],
            line: crate::heightmap::Line::of([16.0, 25.0], &[], [20.0, 25.0]),
            deck: Some(12.0),
            ..bridge(BridgeStyle::Planks)
        };
        assert!((short.height_along(2.0) - 8.7).abs() < 1e-4);
        // None: straight from bank to bank.
        let straight = Bridge { z: [8.0, 4.0], deck: None, ..bridge(BridgeStyle::Planks) };
        assert!((straight.height_along(14.0) - 6.0).abs() < 1e-4);
    }

    #[test]
    fn a_plank_bridge_over_a_gully_stands_on_posts_and_spans_a_chasm() {
        let gully = |x: f32, _: f32| Some(if (20.0..40.0).contains(&x) { 3.0 } else { 8.0 });
        let f = model(&bridge(BridgeStyle::Planks), &gully);
        assert!(!f.mesh.footprint.is_empty(), "posts stand in the gully");
        assert!(f.mesh.footprint.iter().flatten().all(|p| (19.7..40.3).contains(&p[0])), "only where the ground is low");
        assert!(f.mesh.min[2] < 3.0, "the posts reach the gully's floor: {:?}", f.mesh.min);
        assert!((f.mesh.max[2] - (8.0 + LIFT + RAIL_HIGH)).abs() < 0.01, "the rails on top: {:?}", f.mesh.max);
        let chasm = |x: f32, _: f32| (!(20.0..40.0).contains(&x)).then_some(8.0);
        let f = model(&bridge(BridgeStyle::Planks), &chasm);
        assert!(f.mesh.footprint.is_empty(), "nothing stands in a chasm");
        let textures: Vec<&str> = f.mesh.groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(textures, [PLANKS, TIMBER]);
    }

    #[test]
    fn a_stone_arch_rises_from_the_banks_and_blocks_only_where_it_is_low() {
        // A gully with sloping sides, 6 m deep, 16 m wide at its floor.
        let gully = |x: f32, _: f32| Some((2.0 + (22.0 - x).max(x - 38.0).max(0.0)).min(8.0));
        let b = bridge(BridgeStyle::Arch);
        let f = model(&b, &gully);
        let lowest = |x0: f32, x1: f32| f.mesh.positions.iter().filter(|p| (x0..x1).contains(&p[0])).map(|p| p[2]).fold(f32::MAX, f32::min);
        // Its crown under the deck's middle, its feet in the banks.
        assert!((lowest(29.5, 30.5) - (8.0 - ARCH_CROWN)).abs() < 0.05, "{}", lowest(29.5, 30.5));
        assert!(lowest(15.9, 16.6) < 8.0 - 0.3, "its ends go down into the banks");
        // Walkable under its middle (5 m of room), blocked near its feet, where the gully's sides rise under it.
        let blocked = |x: f32| f.mesh.footprint.iter().any(|t| crate::objects::inside(t, x, 25.0));
        assert!(!blocked(30.0) && blocked(19.0));
        // Every face outward: the top up, the arch's underside down.
        let up = f.normals.iter().zip(&f.mesh.positions).filter(|(n, p)| n[2] > 0.9 && (p[2] - (8.0 + LIFT)).abs() < 1e-3).count();
        assert!(up > 0);
    }

    #[test]
    fn a_long_stone_bridge_stands_on_piers_with_cutwaters_between_its_arches() {
        // A river 20 m wide, its bed 8 m under the banks.
        let river = |x: f32, _: f32| Some(if (20.0..40.0).contains(&x) { 0.0 } else { 8.0 });
        let b = Bridge { arches: 3, ..bridge(BridgeStyle::Arch) };
        let f = model(&b, &river);
        let blocked = |x: f32, y: f32| f.mesh.footprint.iter().any(|t| crate::objects::inside(t, x, y));
        // Two piers, a third of the way across and two thirds, standing in the riverbed; walkable under each arch's middle.
        assert!(blocked(26.3, 25.0) && blocked(33.7, 25.0), "the piers block walking");
        assert!(!blocked(22.6, 25.0) && !blocked(30.0, 25.0) && !blocked(37.4, 25.0), "the arches don't");
        // Their cutwaters reach out past the bridge's sides.
        assert!(blocked(26.3, 27.3) && blocked(33.7, 22.7), "the cutwaters block walking beside the piers");
        assert!(!blocked(30.0, 27.3), "nothing beside the arches");
        let lowest = |x0: f32, x1: f32| f.mesh.positions.iter().filter(|p| (x0..x1).contains(&p[0])).map(|p| p[2]).fold(f32::MAX, f32::min);
        assert!(lowest(26.0, 26.6) < 0.0, "a pier's foot in the riverbed: {}", lowest(26.0, 26.6));
        assert!((lowest(29.8, 30.2) - (8.0 - ARCH_CROWN)).abs() < 0.3, "the middle arch's crown: {}", lowest(29.8, 30.2));
        // Over a chasm a pier has nothing to stand on: one arch, as without piers.
        let chasm = |x: f32, _: f32| (!(20.0..40.0).contains(&x)).then_some(8.0);
        let one = model(&bridge(BridgeStyle::Arch), &chasm);
        assert_eq!(model(&b, &chasm).mesh.positions, one.mesh.positions);
    }

    #[test]
    fn every_style_bends_with_its_bridge() {
        let gully = |x: f32, _: f32| Some(if (20.0..40.0).contains(&x) { 3.0 } else { 8.0 });
        let via = vec![[30.0, 35.0]];
        let line = crate::heightmap::Line::of([16.0, 25.0], &via, [44.0, 25.0]);
        for style in [BridgeStyle::Planks, BridgeStyle::Arch, BridgeStyle::Rope { sag: 1.0, hang: [0.2, 0.8] }] {
            let b = Bridge { via: via.clone(), line: line.clone(), ..bridge(style.clone()) };
            let f = model(&b, &gully);
            assert!(f.mesh.positions.iter().flatten().all(|v| v.is_finite()), "{style:?}");
            // Its deck over its bend point, not over the straight line between its ends.
            let near = |x: f32, y: f32| f.mesh.positions.iter().any(|p| (p[0] - x).hypot(p[1] - y) < 2.5 && p[2] > 6.0);
            assert!(near(30.0, 35.0) && !near(30.0, 25.0), "{style:?} follows its bend");
        }
        // Its edges both run forward all along it: neither folds back on itself at the bend.
        let len = line.length();
        for t in [-2.0, 2.0] {
            let mut s = 0.0;
            while s < len - 0.25 {
                let (p, q, d) = (line.at(s, t), line.at(s + 0.25, t), line.tangent(s + 0.125));
                assert!((q[0] - p[0]) * d[0] + (q[1] - p[1]) * d[1] > 0.0, "its edge {t} m across folds at {s}");
                s += 0.25;
            }
        }
    }

    #[test]
    fn the_editor_preview_reads_the_ground_along_the_bridge() {
        // 28 m at 0.5 m: 57 heights, a gully 5 m deep in the middle, a chasm in its middle 2 m.
        let ground: Vec<serde_json::Value> = (0..57)
            .map(|k| if k == 28 { serde_json::Value::Null } else { serde_json::json!(if (8..48).contains(&k) { 3.0 } else { 8.0 }) })
            .collect();
        let j = serde_json::json!({ "from": [16, 25], "to": [44, 25], "width": 4, "deck": 8, "style": "planks", "ground": ground });
        let f = preview(&j).unwrap();
        assert!(f.mesh.min[2] < 3.0 && !f.mesh.footprint.is_empty());
        assert!(preview(&serde_json::json!({ "from": [0, 0], "to": [5, 0], "ground": [1] })).is_err());
        assert!(preview(&serde_json::json!({ "from": [0, 0], "to": [5, 0], "style": "vine", "ground": [1, 1] })).is_err());
    }

    /// A rope bridge from x = 16 to 44 at y = 25, its ends at `z`, fitted to `under`.
    fn rope_over(z: [f32; 2], under: &dyn Fn(f32, f32) -> Option<f32>) -> Bridge {
        let mut b = Bridge { z, deck: Some(20.0), ..bridge(BridgeStyle::Rope { sag: 0.0, hang: [0.0, 1.0] }) };
        b.fit_rope(under);
        b
    }

    fn sag(b: &Bridge) -> f32 {
        let BridgeStyle::Rope { sag, .. } = b.style else { panic!("not a rope") };
        sag
    }

    #[test]
    fn a_rope_bridge_hangs_from_its_banks_a_twelfth_of_its_span() {
        // 28 m over a gully 10 m deep: free to sag the full 28 / 12.
        let gully = |x: f32, _: f32| Some(if (16.2..43.8).contains(&x) { -2.0 } else { 8.0 });
        let b = rope_over([8.0, 8.0], &gully);
        assert!((b.height_along(0.0) - 8.0).abs() < 1e-5 && (b.height_along(28.0) - 8.0).abs() < 1e-5, "its ends at the banks");
        assert!((sag(&b) - 28.0 / 12.0).abs() < 1e-4, "{}", sag(&b));
        assert!((b.height_along(14.0) - (8.0 - 28.0 / 12.0)).abs() < 1e-4, "lowest in the middle, deck ignored");
        let steepest = (b.height_along(0.0) - b.height_along(0.01)) / 0.01;
        assert!(steepest <= crate::heightmap::BRIDGE_RAMP + 1e-3, "walkable at its ends: {steepest}");
        // Uneven banks: the steeper end keeps within the ramp's slope, the sag less.
        let b = rope_over([8.0, 5.0], &gully);
        let ends = [(b.height_along(0.0) - b.height_along(0.01)) / 0.01, (b.height_along(28.0) - b.height_along(27.99)) / 0.01];
        assert!(ends.iter().all(|e| e.abs() <= crate::heightmap::BRIDGE_RAMP + 1e-3), "{ends:?}");
        assert!(sag(&b) < 28.0 / 12.0 && sag(&b) > 0.5, "{}", sag(&b));
        // Ends too far apart in height for any sag: straight.
        assert_eq!(sag(&rope_over([8.0, -4.0], &gully)), 0.0);
        // Water or ground near under it: the sag shrinks to keep clear of it.
        let shallow = |x: f32, _: f32| Some(if (16.2..43.8).contains(&x) { 7.0 } else { 8.0 });
        let b = rope_over([8.0, 8.0], &shallow);
        let clear =
            (1..56).map(|k| b.height_along(k as f32 * 0.5) - shallow(16.0 + k as f32 * 0.5, 25.0).unwrap()).fold(f32::MAX, f32::min);
        assert!(clear >= 0.5 - 1e-3, "{clear}");
        assert!((sag(&b) - 0.5).abs() < 0.01, "a metre down, half a metre clear: {}", sag(&b));
        // Its ends set back 2 m from the gully's edges: it lies on the banks and hangs a twelfth of the gully from its edges (the
        // last half-metre steps on the banks, x = 17.5 and 42).
        let set_back = |x: f32, _: f32| Some(if (18.0..42.0).contains(&x) { -2.0 } else { 8.0 });
        let b = rope_over([8.0, 8.0], &set_back);
        assert!([0.0, 1.0, 1.5, 26.0, 28.0].iter().all(|&s| (b.height_along(s) - 8.0).abs() < 1e-5), "level on the banks");
        assert!((sag(&b) - 24.5 / 12.0).abs() < 1e-4, "{}", sag(&b));
        assert!((b.height_along(13.75) - (8.0 - 24.5 / 12.0)).abs() < 1e-4, "lowest over the gully's middle");
        let m = model(&b, &set_back);
        assert!(m.mesh.footprint.iter().flatten().all(|p| (p[0] - 17.5).abs() < 0.5 || (p[0] - 42.0).abs() < 0.5), "posts at the edges");
        // A chasm (nothing under it) leaves the full sag.
        assert!((sag(&rope_over([8.0, 8.0], &|x, _| (!(16.2..43.8).contains(&x)).then_some(8.0))) - 28.0 / 12.0).abs() < 1e-4);
    }

    #[test]
    fn a_bridge_is_built_of_its_own_textures_where_it_names_them() {
        let flat = |x: f32, _: f32| Some(if (20.0..40.0).contains(&x) { 3.0 } else { 8.0 });
        let names = |b: &Bridge| -> Vec<String> { model(b, &flat).mesh.groups.iter().map(|g| g.0.clone()).collect() };
        let own = |deck: Option<&str>, wood: Option<&str>, stone: Option<&str>, rope: Option<&str>| crate::heightmap::BridgeTextures {
            deck: deck.map(str::to_string),
            wood: wood.map(str::to_string),
            stone: stone.map(str::to_string),
            rope: rope.map(str::to_string),
        };
        // Planks: its deck and timber; the others it hasn't got change nothing.
        let b = Bridge { textures: own(Some("tdt01_plank"), Some("ttr01_wood"), Some("unused"), None), ..bridge(BridgeStyle::Planks) };
        assert_eq!(names(&b), ["tdt01_plank", "ttr01_wood"]);
        // Only the wood: the deck stays the style's.
        let b = Bridge { textures: own(None, Some("ttr01_wood"), None, None), ..bridge(BridgeStyle::Planks) };
        assert_eq!(names(&b), [PLANKS, "ttr01_wood"]);
        // An arch: its paving and masonry.
        let b = Bridge { textures: own(Some("tcn01_paving"), None, Some("tcn01_wall"), None), ..bridge(BridgeStyle::Arch) };
        assert_eq!(names(&b), ["tcn01_paving", "tcn01_wall"]);
        // A rope bridge: its slats, ropes and posts.
        let mut b = Bridge {
            textures: own(Some("light_slat"), Some("pale_post"), None, Some("hemp")),
            ..bridge(BridgeStyle::Rope { sag: 0.0, hang: [0.0, 1.0] })
        };
        b.fit_rope(&flat);
        assert_eq!(names(&b), ["light_slat", "hemp", "pale_post"]);
    }

    #[test]
    fn an_area_file_names_a_bridge_s_textures_by_role() {
        let of = |t: serde_json::Value| {
            crate::heightmap::bridges_of(&serde_json::json!([{ "from": [16, 25], "to": [40, 25], "textures": t }]), |_, _| 8.0)
        };
        let b = of(serde_json::json!({ "deck": "TDT01_Plank", "rope": null })).unwrap().remove(0);
        assert_eq!(b.textures.deck.as_deref(), Some("tdt01_plank"), "lower case, as the game names them");
        assert_eq!(b.textures.rope, None);
        assert_eq!(of(serde_json::Value::Null).unwrap()[0].textures, Default::default());
        let err = |t| format!("{:#}", of(t).unwrap_err());
        assert!(err(serde_json::json!({ "rail": "x" })).contains("deck, wood, stone and rope"));
        assert!(err(serde_json::json!({ "deck": "far_too_long_a_texture_name" })).contains("not a texture's name"));
        assert!(err(serde_json::json!({ "deck": "../etc" })).contains("not a texture's name"));
        assert!(err(serde_json::json!(["deck"])).contains("textures are"));
    }

    #[test]
    fn a_rope_bridge_is_slats_and_rope_on_posts_at_its_banks() {
        let gully = |x: f32, _: f32| Some(if (16.2..43.8).contains(&x) { -2.0 } else { 8.0 });
        let b = rope_over([8.0, 8.0], &gully);
        let f = model(&b, &gully);
        let textures: Vec<&str> = f.mesh.groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(textures, [PLANKS, ROPE, TIMBER]);
        // Four posts at the banks block walking, nothing in the gully.
        assert_eq!(f.mesh.footprint.len(), 8);
        assert!(f.mesh.footprint.iter().flatten().all(|p| p[0] < 16.5 || p[0] > 43.5));
        assert!(f.mesh.min[2] > 8.0 - 28.0 / 12.0 - 0.3, "nothing hangs below its ropes: {:?}", f.mesh.min);
        // The handrails follow the deck a metre over it.
        let rail_mid = f.mesh.positions.iter().filter(|p| (p[0] - 30.0).abs() < 0.3 && (p[1] - 23.0).abs() < 0.05).map(|p| p[2]);
        let top = rail_mid.fold(f32::MIN, f32::max);
        assert!((top - (b.height_along(14.0) + RAIL_HIGH + RAIL_ROPE_HALF)).abs() < 0.05, "{top}");
        // Without rails: no handrails or ties, the posts stay.
        let without = model(&Bridge { rails: false, ..b.clone() }, &gully);
        assert!(without.mesh.positions.len() < f.mesh.positions.len());
        assert_eq!(without.mesh.footprint.len(), 8);
        assert_eq!(surface(&b), 5);
        assert_eq!(surface(&Bridge { surface: Some(4), ..b.clone() }), 4);
    }

    #[test]
    fn a_server_sets_each_styles_surface() {
        let s = server_surfaces(Some("planks=1, Arch = 9\nrope=x, kit=3 tree"));
        assert_eq!(s.into_iter().collect::<Vec<_>>(), vec![("arch", 9), ("planks", 1)]);
        assert!(server_surfaces(None).is_empty());
        assert!(server_surfaces(Some("rope=256")).is_empty(), "past surfacemat's rows");
    }

    #[test]
    fn a_textures_boards_are_told_by_their_seams() {
        // Boards 8 px wide running up a 32 px picture: dark seams every 8 columns.
        let picture = |up: bool| -> Vec<u8> {
            (0..32 * 32)
                .flat_map(|i| {
                    let (x, y) = (i % 32, i / 32);
                    let v = if (if up { x } else { y }) % 8 == 0 { 40 } else { 160 + ((x * 7 + y * 3) % 5) as u8 };
                    [v, v, v, 255]
                })
                .collect()
        };
        assert_eq!(grain(32, 32, &picture(true)), Some(Grain::Up));
        assert_eq!(grain(32, 32, &picture(false)), Some(Grain::Across));
        assert_eq!(grain(32, 32, &[128; 32 * 32 * 4]), None, "a plain picture has no grain");
        assert_eq!(grain(2, 2, &[0; 16]), None);
    }

    #[test]
    fn a_turned_deck_lays_its_texture_the_other_way() {
        let ground = |x: f32, _: f32| if (16.0..44.0).contains(&x) { 0.0 } else { 8.0 };
        let gully = |x: f32, y: f32| Some(ground(x, y));
        let j = serde_json::json!([{ "from": [16, 25], "to": [44, 25], "width": 4 }]);
        let b = crate::heightmap::bridges_of(&j, ground).unwrap().remove(0);
        let deck_uvs = |b: &Bridge| {
            let f = model(b, &gully);
            let tex = Textures::of(b);
            let &(_, first, count) = f.mesh.groups.iter().find(|g| g.0 == tex.deck).unwrap();
            // The UV spread of the deck's upward faces, along the bridge (x) and across it (y).
            let mut spread = [[f32::MAX, f32::MIN]; 2];
            for v in first * 3..(first + count) * 3 {
                if f.normals[v][2] > 0.9 {
                    for a in 0..2 {
                        spread[a] = [spread[a][0].min(f.mesh.uvs[v][a]), spread[a][1].max(f.mesh.uvs[v][a])];
                    }
                }
            }
            spread.map(|[lo, hi]| hi - lo)
        };
        let laid = deck_uvs(&b);
        let turned = deck_uvs(&Bridge { turn: true, ..b.clone() });
        assert!(laid[0] > laid[1] * 3.0, "along the bridge on u: {laid:?}");
        assert!(turned[1] > turned[0] * 3.0, "turned, along it on v: {turned:?}");
    }

    #[test]
    fn a_rope_bridge_is_read_and_previewed() {
        let j = serde_json::json!([{ "from": [16, 25], "to": [40, 25], "width": 4, "style": "rope", "rails": false }]);
        let list = crate::heightmap::bridges_of(&j, |x, _| if (16.2..39.8).contains(&x) { 0.0 } else { 6.0 }).unwrap();
        assert!(matches!(list[0].style, BridgeStyle::Rope { sag, .. } if (sag - 2.0).abs() < 1e-4), "{:?}", list[0].style);
        assert!(!list[0].rails);
        // The editor's profile: 24 m every 0.5 m, a gully 6 m deep.
        let ground: Vec<f32> = (0..49).map(|k| if (1..48).contains(&k) { 0.0 } else { 6.0 }).collect();
        let f = preview(&serde_json::json!({ "from": [16, 25], "to": [40, 25], "width": 4, "style": "rope", "ground": ground })).unwrap();
        assert!((f.mesh.min[2] - (6.0 - 2.0 - SLAT_THICK - 2.0 * ROPE_HALF)).abs() < 0.1, "sags 2 m: {:?}", f.mesh.min);
    }

    fn old(wear: f32, moss: f32, ivy: f32, seed: u32) -> Option<crate::ageing::Age> {
        Some(crate::ageing::Age { wear, moss, ivy, seed, state: crate::ageing::State::Standing })
    }

    #[test]
    fn a_worn_bridge_is_broken_to_look_at_and_walked_as_before() {
        let gully = |x: f32, _: f32| Some(if (20.0..40.0).contains(&x) { 3.0 } else { 8.0 });
        for style in [BridgeStyle::Planks, BridgeStyle::Arch, BridgeStyle::Rope { sag: 1.0, hang: [0.2, 0.8] }] {
            let new = bridge(style.clone());
            let worn = Bridge { age: old(1.0, 0.0, 0.0, 3), ..new.clone() };
            let (a, b) = (model(&new, &gully), model(&worn, &gully));
            assert!(b.mesh.positions.iter().flatten().chain(b.normals.iter().flatten()).all(|v| v.is_finite()), "{style:?}");
            assert_eq!(a.mesh.footprint, b.mesh.footprint, "{style:?}: what blocks walking stays");
            assert_ne!(a.mesh.positions, b.mesh.positions, "{style:?} is broken");
            assert_eq!(b.mesh.positions, model(&worn, &gully).mesh.positions, "{style:?}: the same each time");
            let other = model(&Bridge { age: old(1.0, 0.0, 0.0, 4), ..new.clone() }, &gully);
            assert_ne!(b.mesh.positions, other.mesh.positions, "{style:?}: another seed, other damage");
            // It hides nothing a player walks on: no hole wider than two boards, a rope bridge's wider than two slats.
            let deck = Textures::of(&worn).deck;
            let &(_, first, count) = b.mesh.groups.iter().find(|g| g.0 == deck).unwrap();
            let covered = |s: f32| {
                (first..first + count).any(|t| {
                    let xs = [0, 1, 2].map(|k| b.mesh.positions[t * 3 + k][0] - 16.0);
                    b.normals[t * 3][2] > 0.6 && xs.iter().any(|x| *x <= s) && xs.iter().any(|x| *x >= s)
                })
            };
            let (mut hole, mut widest) = (0.0f32, 0.0f32);
            for k in 1..280 {
                hole = if covered(k as f32 * 0.1) { 0.0 } else { hole + 0.1 };
                widest = widest.max(hole);
            }
            let most = if matches!(style, BridgeStyle::Rope { .. }) { 2.0 * SLAT_EVERY } else { 0.5 };
            assert!(widest <= most, "{style:?}: a hole {widest} m long");
        }
    }

    #[test]
    fn an_old_bridge_is_mossy_and_grown_over_beside_its_trodden_middle() {
        let gully = |x: f32, _: f32| Some(if (20.0..40.0).contains(&x) { 3.0 } else { 8.0 });
        for style in [BridgeStyle::Planks, BridgeStyle::Arch, BridgeStyle::Rope { sag: 1.0, hang: [0.2, 0.8] }] {
            let b = Bridge { age: old(0.0, 0.9, 1.0, 5), ..bridge(style.clone()) };
            let f = model(&b, &gully);
            assert_eq!(f.moss.len(), f.mesh.positions.len(), "{style:?}");
            // The most moss on the deck's top within `t` metres of its middle, and beside its edges.
            let most = |lo: f32, hi: f32| {
                (0..f.mesh.positions.len())
                    .filter(|&k| f.normals[k][2] > 0.9 && (lo..hi).contains(&(f.mesh.positions[k][1] - 25.0).abs()))
                    .map(|k| f.moss[k])
                    .fold(0.0, f32::max)
            };
            let (trodden, beside) = (most(0.0, 1.56), most(1.6, 2.01));
            assert!(trodden > 0.0 && trodden < beside * 0.6, "{style:?}: {trodden} {beside}");
            let ivy: Vec<[f32; 3]> = f
                .mesh
                .groups
                .iter()
                .filter(|g| g.0.contains("ivy"))
                .flat_map(|g| f.mesh.positions[g.1 * 3..(g.1 + g.2) * 3].to_vec())
                .collect();
            if !matches!(style, BridgeStyle::Rope { .. }) {
                assert!(!ivy.is_empty(), "{style:?} has ivy");
            }
            let trodden = ivy.iter().filter(|p| (p[1] - 25.0).abs() < 1.3 && p[2] > b.height_along(p[0] - 16.0) + 0.05).count();
            assert_eq!(trodden, 0, "{style:?}: none over where it is walked");
        }
    }

    #[test]
    fn the_editor_and_the_export_age_a_bridge_alike() {
        // The editor sends the ground under the bridge every half metre; the export reads its own.
        let ground = |x: f32| if (20.0..40.0).contains(&x) { 3.0 } else { 8.0 };
        let profile: Vec<f32> = (0..57).map(|k| ground(16.0 + k as f32 * 0.5)).collect();
        let j = serde_json::json!({ "from": [16, 25], "to": [44, 25], "width": 4, "deck": 8, "style": "planks",
            "age": { "wear": 0.7, "moss": 0.5, "ivy": 0.8, "seed": 9, "state": "ruined" }, "ground": profile });
        let b = crate::heightmap::bridges_of(&serde_json::json!([j]), |x, _| ground(x)).unwrap().remove(0);
        assert_eq!(b.age, old(0.7, 0.5, 0.8, 9), "never one of an object's states");
        let ivy = |f: &Flat| f.mesh.groups.iter().filter(|g| g.0 != PLANKS && g.0 != TIMBER).map(|g| g.2).sum::<usize>();
        let (seen, made) = (preview(&j).unwrap(), model(&b, &|x, _| Some(ground(x))));
        assert!(ivy(&made) > 0);
        assert_eq!(ivy(&seen), ivy(&made));
        // Nothing set is as new.
        let none = serde_json::json!([{ "from": [16, 25], "to": [44, 25], "age": { "wear": 0, "seed": 4 } }]);
        assert_eq!(crate::heightmap::bridges_of(&none, |x, _| ground(x)).unwrap()[0].age, None);
    }

    #[test]
    fn rails_off_leaves_only_the_deck_and_its_supports() {
        let flat = |_: f32, _: f32| Some(8.0);
        let with = model(&bridge(BridgeStyle::Planks), &flat);
        let without = model(&Bridge { rails: false, ..bridge(BridgeStyle::Planks) }, &flat);
        assert!(without.mesh.positions.len() < with.mesh.positions.len());
        assert!(without.mesh.max[2] < 8.1);
    }

    /// A stand-in piece: a box `len` m along y, 3 m wide, its top 0.5 m over its origin.
    fn slab(len: f32) -> Flat {
        let mut m = Mesh::default();
        let line = crate::heightmap::Line::of([0.0, -len / 2.0], &[], [0.0, len / 2.0]);
        let f = Frame { line: &line, deck: None, tread: None };
        sweep(&mut m, &f, [0.0, len], [-1.5, 1.5], &|_| 0.5, &|_| 0.0, ["stand_in", "stand_in"], true);
        m.flat()
    }

    fn kit() -> Kit {
        let piece = |model: &str, width| Piece { model: model.to_string(), deck: 0.5, width };
        Kit {
            id: "test".to_string(),
            name: "Test".to_string(),
            pieces: [piece("start", 5.0), piece("middle", 4.5), piece("end", 5.0)],
            surface: 4,
            along_x: false,
        }
    }

    #[test]
    fn kit_pieces_fill_the_span_exactly() {
        for len in [3.0, 9.0, 10.0, 17.3, 28.0, 41.0] {
            let pieces = fit([2.0, 3.0, 2.0], len);
            assert_eq!(pieces.first().map(|p| (p.0, p.1)), Some((0, 0.0)), "{len}: the start at from");
            assert!(pieces.last().is_some_and(|p| p.0 == 2 && (p.2 - len).abs() < 1e-4), "{len}: the end at to");
            assert!(pieces.windows(2).all(|w| (w[0].2 - w[1].1).abs() < 1e-4), "{len}: end to end");
            for &(_, s0, s1) in pieces.iter().filter(|p| p.0 == 1) {
                assert!(((s1 - s0) / 3.0 - 1.0).abs() <= 0.5, "{len}: a middle stretched {}", (s1 - s0) / 3.0);
            }
        }
        assert_eq!(fit([2.0, 3.0, 2.0], 28.0).len(), 10, "eight middles of 3 m in 24");
        assert_eq!(fit([2.0, 3.0, 2.0], 3.0).len(), 2, "too short for a middle: start and end squeezed");
    }

    #[test]
    fn a_kit_bridge_slopes_bank_to_bank_its_pieces_sheared() {
        let models = |m: &str| -> anyhow::Result<std::sync::Arc<Flat>> {
            match m {
                "start" | "end" => Ok(std::sync::Arc::new(slab(2.0))),
                "middle" => Ok(std::sync::Arc::new(slab(3.0))),
                _ => anyhow::bail!("no {m}"),
            }
        };
        let b = Bridge { z: [7.0, 8.0], deck: None, width: kit().width(), ..bridge(BridgeStyle::Kit(std::sync::Arc::new(kit()))) };
        assert_eq!(b.width, 4.5, "walked as wide as its narrowest piece");
        assert!((b.height_along(0.0) - 7.0).abs() < 1e-5 && (b.height_along(28.0) - 8.0).abs() < 1e-5, "meets both banks");
        assert!((b.height_along(14.0) - 7.5).abs() < 1e-5, "straight between, no ramps");
        let f = kit_model(&b, &kit(), &models);
        let (xs, _): (Vec<f32>, Vec<f32>) = f.mesh.positions.iter().map(|p| (p[0], p[2])).unzip();
        assert!((xs.iter().fold(f32::MAX, |a, &b| a.min(b)) - 16.0).abs() < 1e-3, "from the start bank");
        assert!((xs.iter().fold(f32::MIN, |a, &b| a.max(b)) - 44.0).abs() < 1e-3, "to the end bank");
        assert!(f.mesh.positions.iter().all(|p| (p[1] - 25.0).abs() <= 1.5 + 1e-4), "as wide as its models");
        assert_eq!(f.mesh.groups.len(), 10, "start, eight middles and end");
        assert!(f.mesh.footprint.is_empty(), "nothing blocked under it");
        // Every vertex on the deck's line where it stands (its top) or 0.5 m under it (its bottom), straight under its top: the
        // slab's upright sides stay upright.
        let line = |x: f32| 7.0 + (x - 16.0) / 28.0 + LIFT;
        let (top, bottom): (Vec<&[f32; 3]>, Vec<&[f32; 3]>) = f.mesh.positions.iter().partition(|p| (p[2] - line(p[0])).abs() < 1e-4);
        assert!(!top.is_empty() && bottom.iter().all(|p| (p[2] - (line(p[0]) - 0.5)).abs() < 1e-4), "on the line or 0.5 under");
        assert!(
            bottom.iter().all(|p| top.iter().any(|q| (q[0] - p[0]).abs() < 1e-5 && (q[1] - p[1]).abs() < 1e-5)),
            "every foot straight under its top"
        );
        // Faces still face out: the top's normals up the slope's way, given and worked out alike.
        let up: Vec<_> =
            f.mesh.positions.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|p| (p[2] - line(p[0])).abs() < 1e-4)).collect();
        assert!(!up.is_empty() && up.iter().all(|t| (normal(**t)[0] + 1.0 / 28.0).abs() < 1e-3 && normal(**t)[2] > 0.99));
        let given = f.mesh.positions.iter().zip(&f.normals).filter(|(p, _)| (p[2] - line(p[0])).abs() < 1e-4);
        assert!(
            given.clone().any(|(_, n)| n[2] > 0.99) && given.filter(|(_, n)| n[2] > 0.99).all(|(_, n)| (n[0] + 1.0 / 28.0).abs() < 1e-3)
        );
        // With a Deck height it stays level there.
        let level = Bridge { deck: Some(9.0), ..b.clone() };
        assert_eq!((level.height_along(0.0), level.height_along(14.0)), (9.0, 9.0));
        let f = kit_model(&level, &kit(), &models);
        assert!(f.mesh.positions.iter().all(|p| (p[2] - (9.0 + LIFT)).abs() < 1e-4 || (p[2] - (8.5 + LIFT)).abs() < 1e-4));
        // A model that can't be read: its pieces left out, the rest laid.
        let none = |m: &str| if m == "middle" { anyhow::bail!("no {m}") } else { models(m) };
        assert_eq!(kit_model(&b, &kit(), &none).mesh.groups.len(), 2);
    }

    #[test]
    fn kits_are_read_from_their_file() {
        let k = Kit::of(&serde_json::json!({
            "id": "stand-in", "name": "Stand-in", "axis": "x",
            "start": { "model": "PLC_X0_BEN", "deck": 0.6, "width": 4 },
            "middle": { "model": "plc_m05", "deck": 0.9, "width": 5 },
            "end": { "model": "plc_x0_ben", "deck": 0.6, "width": 4 }
        }))
        .unwrap();
        assert_eq!((k.pieces[0].model.as_str(), k.width(), k.surface, k.along_x), ("plc_x0_ben", 4.0, 5, true));
        assert!(Kit::of(&serde_json::json!({ "id": "a b" })).is_err());
        let narrow = serde_json::json!({ "model": "plc_m05", "deck": 0.9, "width": 1.5 });
        assert!(Kit::of(&serde_json::json!({ "id": "x", "start": narrow, "middle": narrow, "end": narrow })).is_err(), "under 2 m");
        assert!(Kit::of(&serde_json::json!({ "id": "x", "start": {}, "middle": {}, "end": {} })).is_err());
    }
}
