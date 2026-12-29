// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Ground cover painted with the Paint tool: pebbles, grass shoots, weeds, wild flowers and dandelions grown out of the ground where it is
//! painted, as small meshes in the tiles. They block nothing and cast no shadow.
//!
//! In the area file: `"cover": "<base64>"`, one byte a sample in the heights' order, of the area's own samples or of its halo's
//! grid: the kind ([`Kind`]) in the high three bits and how much (1 to 31) in the low five; 0: none.
//!
//! What grows where, and each blade of it, is worked out from the sample and the place alone ([`spot`], [`grow`]), in whole-number
//! hashes, so the editor's js/covergrowth.js grows the same plants. They are little models, not pictures on cards: blades, leaves and
//! petals of a triangle or three, coloured from a small sheet of gradients ([`sheet`]), foot to tip.

use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, ensure};
use mg_image::Rgba;

use crate::heightmap::Heightmap;
use crate::models::Flat;

/// The sheet's name in the shared hak.
pub const TEXTURE: &str = "ls_cover";

/// How far apart (m) plants stand at the thickest.
const EVERY: f64 = 0.5;
/// How wide (m) the patches are they gather in.
const PATCH: f64 = 1.8;
/// How far (m) past the area's edge its cover thins out, where the band has none of its own.
const PAST: f32 = 12.0;
/// Ground steeper than this (a unit normal's up part) grows none.
const FLAT_NZ: f32 = 0.72;
/// The most a sample holds.
const FULL: u8 = 31;

/// What is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pebbles,
    Grass,
    Weeds,
    Flowers,
    Mixed,
    Dandelions,
}

/// Sample `v`'s kind and how much of it (0 to 1).
pub fn read(v: u8) -> Option<(Kind, f64)> {
    let kind =
        [Kind::Pebbles, Kind::Grass, Kind::Weeds, Kind::Flowers, Kind::Mixed, Kind::Dandelions].get(usize::from(v >> 5).checked_sub(1)?)?;
    (v & FULL > 0).then(|| (*kind, f64::from(v & FULL) / f64::from(FULL)))
}

/// The cover in an area header `j`, over its halo's grid (`n` samples past each side of `width` by `height`); empty: none. One
/// given for the area alone thins out past its edge.
pub fn of(j: &serde_json::Value, width: usize, height: usize, n: usize, spacing: f32) -> Result<Vec<u8>> {
    use base64::Engine;
    if j.is_null() {
        return Ok(Vec::new());
    }
    let own = base64::engine::general_purpose::STANDARD.decode(j.as_str().context("cover: base64")?).context("cover: not base64")?;
    let (fw, fh) = (width + 2 * n, height + 2 * n);
    ensure!(own.len() == width * height || own.len() == fw * fh, "cover: {} samples, {} expected", own.len(), width * height);
    ensure!(own.iter().all(|v| *v == 0 || read(*v).is_some()), "cover: a sample of no known kind");
    if own.iter().all(|v| *v == 0) {
        return Ok(Vec::new());
    }
    if own.len() == fw * fh {
        return Ok(own);
    }
    let mut out = Vec::with_capacity(fw * fh);
    for j in 0..fh {
        for i in 0..fw {
            let (a, b) = (i.saturating_sub(n).min(width - 1), j.saturating_sub(n).min(height - 1));
            let past = ((i as f32 - (a + n) as f32).hypot(j as f32 - (b + n) as f32)) * spacing;
            let v = own[b * width + a];
            let much = (f32::from(v & FULL) * (1.0 - past / PAST).max(0.0)).round() as u8;
            out.push(if much > 0 { v & !FULL | much } else { 0 });
        }
    }
    Ok(out)
}

/// `cover` without what lies under the area file's `curves`: a road keeps its own ground clear, and gives the cover back when it
/// is moved (js/cover.js `coverShown`).
pub fn clear_curves(cover: &mut [u8], curves: &serde_json::Value) {
    for run in curves.as_array().into_iter().flatten().filter_map(|c| c["runs"].as_array()).flatten() {
        let (Some(first), Some(count)) = (run[0].as_u64(), run[1].as_u64()) else { continue };
        let last = (first as usize).saturating_add(count as usize).min(cover.len());
        cover[(first as usize).min(last)..last].fill(0);
    }
}

/// A number from 0 to 1 (not 1) for cell (`i`, `j`), another for each `salt` (js/cover.js `hash`).
fn hash(i: i32, j: i32, salt: u32) -> f64 {
    let mix = |mut h: u32| {
        h = (h ^ (h >> 16)).wrapping_mul(0x85EB_CA6B);
        h = (h ^ (h >> 13)).wrapping_mul(0xC2B2_AE35);
        h ^ (h >> 16)
    };
    let h = mix((i as u32).wrapping_mul(0x9E37_79B1).wrapping_add(salt));
    f64::from(mix(h ^ (j as u32).wrapping_mul(0x27D4_EB2F))) / 4_294_967_296.0
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How thick a patch grows at (x, y), 0 to 1.
fn patch(x: f64, y: f64) -> f64 {
    let (u, v) = (x / PATCH, y / PATCH);
    let (i, j) = (u.floor(), v.floor());
    let (s, t) = (smooth(u - i), smooth(v - j));
    let at = |a: i32, b: i32| hash(i as i32 + a, j as i32 + b, 1);
    let row = |b: i32| at(0, b) * (1.0 - s) + at(1, b) * s;
    smooth((row(0) * (1.0 - t) + row(1) * t - 0.3) / 0.42)
}

/// One plant or handful of pebbles: where, what (never [`Kind::Mixed`]) and how big, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub kind: Kind,
    pub size: f64,
}

/// What grows in cell (`i`, `j`) ([`EVERY`] a side) of ground whose cover at (x, y) is `at` (js/cover.js `spot`).
pub fn spot(i: i32, j: i32, at: &dyn Fn(f64, f64) -> u8) -> Option<Spot> {
    let x = (f64::from(i) + 0.05 + 0.9 * hash(i, j, 2)) * EVERY;
    let y = (f64::from(j) + 0.05 + 0.9 * hash(i, j, 3)) * EVERY;
    let (kind, much) = read(at(x, y))?;
    if hash(i, j, 4) >= much * (0.25 + 1.1 * patch(x, y)) {
        return None;
    }
    let kind = match (kind, hash(i, j, 5)) {
        (Kind::Mixed, r) if r < 0.5 => Kind::Grass,
        (Kind::Mixed, r) if r < 0.65 => Kind::Weeds,
        (Kind::Mixed, r) if r < 0.85 => Kind::Flowers,
        (Kind::Mixed, _) => Kind::Pebbles,
        (k, _) => k,
    };
    Some(Spot { x, y, kind, size: hash(i, j, 7) })
}

/// The sheet's columns, each a gradient from a foot (or a flower's middle) to a tip: colours in sRGB.
const COLUMNS: [[[u8; 3]; 3]; 16] = [
    // grass: fresh, meadow, olive, straw
    [[52, 66, 28], [92, 122, 48], [138, 164, 74]],
    [[46, 58, 28], [78, 104, 46], [116, 142, 66]],
    [[56, 60, 30], [102, 108, 52], [146, 146, 80]],
    [[74, 68, 38], [146, 132, 76], [188, 172, 110]],
    // leaves: broad, dark, and a seeding stalk
    [[52, 62, 28], [88, 110, 46], [120, 140, 62]],
    [[44, 52, 26], [70, 88, 40], [96, 114, 54]],
    [[70, 76, 38], [134, 122, 68], [150, 108, 74]],
    // a flower's stem
    [[46, 58, 28], [76, 98, 44], [98, 122, 56]],
    // petals, middle to edge: daisy, buttercup, violet, poppy, cornflower
    [[212, 168, 48], [232, 230, 220], [244, 243, 236]],
    [[196, 140, 24], [236, 196, 44], [246, 216, 76]],
    [[226, 190, 80], [134, 98, 178], [160, 126, 200]],
    [[44, 30, 28], [190, 52, 36], [214, 82, 54]],
    [[70, 64, 120], [84, 116, 196], [116, 148, 220]],
    // stones: grey, warm, dark
    [[104, 101, 95], [134, 131, 124], [158, 155, 147]],
    [[112, 101, 86], [142, 130, 112], [166, 154, 136]],
    [[78, 77, 75], [102, 101, 98], [126, 124, 120]],
];
/// Columns added after the first sixteen, numbered on from 16 (see [`u_of`]).
const ADDED: [[[u8; 3]; 3]; 5] = [
    // a dandelion's leaves: fresh, dark; its stem
    [[60, 82, 34], [88, 128, 50], [112, 152, 64]],
    [[50, 68, 30], [72, 108, 42], [94, 130, 54]],
    [[96, 110, 58], [122, 142, 72], [138, 156, 80]],
    // its head, middle to edge, and the green under it (a bud's tip turning yellow)
    [[222, 150, 18], [246, 198, 28], [252, 222, 64]],
    [[52, 74, 30], [84, 112, 44], [150, 160, 58]],
];
/// The first column of each.
const GRASS: u32 = 0;
const LEAF: u32 = 4;
const SEED: u32 = 6;
const STEM: u32 = 7;
const PETAL: u32 = 8;
const STONE: u32 = 13;
const DLEAF: u32 = 16;
const DSTEM: u32 = 18;
const DHEAD: u32 = 19;
const BRACT: u32 = 20;
/// A column's width and the sheet's height, in texels.
const COLUMN: u32 = 16;
const HIGH: u32 = 64;
/// Places for columns across the sheet. The first sixteen keep the middles they had on a sheet of sixteen, so tiles exported
/// before more were added still find their colours: theirs are the odd places, the added ones the even places between.
const SLOTS: u32 = 32;

/// Column `column`'s place across the sheet, as a texture's u: its middle.
fn u_of(column: u32) -> f64 {
    let slot = if column < 16 { 2 * column + 1 } else { 2 * (column - 16) + 2 };
    f64::from(slot) / f64::from(SLOTS)
}

/// The colours, a column each, bottom row first. Place `s` reaches half a column each side of its middle; a place with no
/// column of its own repeats its left neighbour's, so none bleeds into another as the picture is made smaller.
pub fn sheet() -> Rgba {
    let mut img = Rgba::new(COLUMN * SLOTS, HIGH);
    for (k, p) in img.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (k as u32 % img.width, k as u32 / img.width);
        let s = (x + COLUMN / 2) / COLUMN % SLOTS;
        let own = (s.is_multiple_of(2) && s >= 2).then(|| ADDED.get(((s - 2) / 2) as usize)).flatten();
        let [a, b, c] = *own.unwrap_or(&COLUMNS[((s + 2 * 16 - 1) / 2 % 16) as usize]);
        let t = 2.0 * (y as f32 + 0.5) / HIGH as f32;
        let (from, to, t) = if t < 1.0 { (a, b, t) } else { (b, c, t - 1.0) };
        let v: [u8; 3] = std::array::from_fn(|c| (f32::from(from[c]) + (f32::from(to[c]) - f32::from(from[c])) * t).round() as u8);
        *p = [v[0], v[1], v[2], 255];
    }
    img
}

/// A triangle's corners, UVs and normals.
type Triangle = ([[f64; 3]; 3], [[f64; 2]; 3], [[f64; 3]; 3]);

/// A mesh being made.
#[derive(Default)]
struct Mesh {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    normals: Vec<[f32; 3]>,
}

/// A corner: where, how far up its column's gradient, and its normal.
type Corner = ([f64; 3], f64, [f64; 3]);

impl Mesh {
    fn add(&mut self, t: [Corner; 3], column: u32) {
        for (p, v, n) in t {
            self.positions.push(p.map(|c| c as f32));
            self.uvs.push([u_of(column) as f32, (0.02 + 0.96 * v) as f32]);
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
            self.normals.push(n.map(|c| (c / len) as f32));
        }
    }

    /// A triangle seen from both sides. (Not an MTR's `twosided`: the game lights the back of such a face as if turned away.)
    fn both(&mut self, [a, b, c]: [Corner; 3], column: u32) {
        self.add([a, b, c], column);
        self.add([a, c, b], column);
    }

    fn flat(self) -> Flat {
        let mut f = Flat { normals: self.normals, ..Flat::default() };
        f.mesh.groups = vec![(TEXTURE.to_string(), 0, self.positions.len() / 3)];
        f.mesh.transparency = vec![0];
        f.mesh.positions = self.positions;
        f.mesh.uvs = self.uvs;
        f
    }
}

/// A blade or leaf: from its foot, `high` up and `out` along `turn`, `wide` at its widest (`belly`: near its middle, as a leaf;
/// else at the foot, as grass), bent over the more the further it leans.
struct Blade {
    foot: [f64; 3],
    turn: f64,
    high: f64,
    out: f64,
    wide: f64,
    belly: bool,
    /// Straight, a single triangle.
    plain: bool,
    column: u32,
}

impl Blade {
    /// Its triangles, three or one, lit as the ground (`up`) turned a little the way it leans; its tip.
    fn grow(&self, up: [f64; 3], mesh: &mut Mesh) -> [f64; 3] {
        let (c, s) = (self.turn.cos(), self.turn.sin());
        let n = [up[0] + 0.35 * c, up[1] + 0.35 * s, up[2]];
        let [x, y, z] = self.foot;
        let at = |out: f64, high: f64, side: f64| [x + c * out - s * side, y + s * out + c * side, z + high];
        let (foot, mid) = if self.belly { (0.2, 0.5) } else { (0.5, 0.36) };
        let (a, b) = (at(0.0, 0.0, foot * self.wide), at(0.0, 0.0, -foot * self.wide));
        let (d, e) = (at(self.out * 0.36, self.high * 0.62, mid * self.wide), at(self.out * 0.36, self.high * 0.62, -mid * self.wide));
        let tip = at(self.out, self.high, 0.0);
        if self.plain {
            mesh.both([(a, 0.0, n), (b, 0.0, n), (tip, 1.0, n)], self.column);
            return tip;
        }
        mesh.both([(a, 0.0, n), (b, 0.0, n), (e, 0.6, n)], self.column);
        mesh.both([(a, 0.0, n), (e, 0.6, n), (d, 0.6, n)], self.column);
        mesh.both([(d, 0.6, n), (e, 0.6, n), (tip, 1.0, n)], self.column);
        tip
    }
}

/// `s` grown in cell (`i`, `j`) on `ground`, whose normal there is `up`.
fn grow(s: &Spot, [i, j]: [i32; 2], up: [f64; 3], ground: &dyn Fn(f64, f64) -> f64, out: &mut Mesh) {
    use std::f64::consts::TAU;
    // (Eight numbers for each part of a plant.)
    let r = |part: u32, n: u32| hash(i, j, 16 + 8 * part + n);
    // Part `k` of `of`, spread round the plant, its foot `away` from the middle.
    let start = hash(i, j, 8) * TAU;
    let round = |k: u32, of: u32, away: f64| {
        let turn = start + (f64::from(k) + 0.8 * (r(k, 0) - 0.5)) * TAU / f64::from(of);
        let (x, y) = (s.x + turn.cos() * away, s.y + turn.sin() * away);
        ([x, y, ground(x, y) - 0.008], turn)
    };
    // `n` blades of grass, `tall` at most.
    let tuft = |first: u32, n: u32, tall: f64, out: &mut Mesh| {
        let column = GRASS + (hash(i, j, 6) * 4.0) as u32;
        for k in first..first + n {
            let (foot, turn) = round(k, n, 0.012 + 0.03 * r(k, 1));
            let high = tall * (0.55 + 0.45 * r(k, 2));
            let blade = Blade {
                foot,
                turn,
                high,
                out: high * (0.15 + 0.7 * r(k, 3)),
                wide: 0.011 + 0.008 * r(k, 4),
                belly: false,
                plain: k % 2 == 1,
                column,
            };
            blade.grow(up, out);
        }
    };
    match s.kind {
        Kind::Pebbles | Kind::Mixed => pebbles(s, [i, j], ground, out),
        Kind::Dandelions => dandelion(s, up, &round, &r, out),
        Kind::Grass => tuft(0, 5 + (hash(i, j, 9) * 5.0) as u32, 0.10 + 0.14 * s.size, out),
        // Low broad leaves round a middle, or a few seeding stalks in a tuft.
        Kind::Weeds if hash(i, j, 10) < 0.6 => {
            let n = 5 + (hash(i, j, 9) * 4.0) as u32;
            let column = LEAF + (hash(i, j, 6) * 2.0) as u32;
            for k in 0..n {
                let (foot, turn) = round(k, n, 0.01);
                let long = (0.07 + 0.08 * s.size) * (0.7 + 0.3 * r(k, 2));
                let high = long * (0.35 + 0.5 * r(k, 3));
                Blade { foot, turn, high, out: long * 0.85, wide: long * (0.26 + 0.12 * r(k, 4)), belly: true, plain: false, column }
                    .grow(up, out);
            }
        }
        Kind::Weeds => {
            let n = 2 + (hash(i, j, 9) * 3.0) as u32;
            for k in 0..n {
                let (foot, turn) = round(k, n, 0.02);
                let high = (0.22 + 0.16 * s.size) * (0.75 + 0.25 * r(k, 2));
                let tip =
                    Blade { foot, turn, high, out: high * (0.12 + 0.3 * r(k, 3)), wide: 0.008, belly: false, plain: true, column: SEED }
                        .grow(up, out);
                let head = [tip[0], tip[1], tip[2] - 0.03];
                Blade { foot: head, turn, high: 0.06, out: 0.02, wide: 0.022, belly: true, plain: false, column: SEED }.grow(up, out);
            }
            tuft(n, 4, 0.15, out);
        }
        // Stems, each with a flower, and a little grass at the foot. One sort to a drift.
        Kind::Flowers => {
            let drift = hash((s.x / 2.6).floor() as i32, (s.y / 2.6).floor() as i32, 11);
            let sort = (if hash(i, j, 10) < 0.75 { drift } else { hash(i, j, 6) } * 5.0) as u32;
            let n = 1 + (hash(i, j, 9) * 3.0) as u32;
            for k in 0..n {
                let (foot, turn) = round(k, n, 0.03 + 0.05 * r(k, 1));
                let high = (0.10 + 0.12 * s.size) * (0.7 + 0.3 * r(k, 2));
                let stem = Blade { foot, turn, high, out: high * 0.3 * r(k, 3), wide: 0.007, belly: false, plain: true, column: STEM };
                let at = stem.grow(up, out);
                flower(at, 0.020 + 0.012 * r(k, 4), turn, 0.25 + 0.4 * r(k, 5), PETAL + sort, up, out);
            }
            tuft(n, 3, 0.09, out);
        }
    }
}

/// A dandelion: a low rosette of long toothed leaves and one to five bare stems of differing height, each with a yellow head
/// (green under it), now and then a closed bud. `round` and `r` are [`grow`]'s.
fn dandelion(s: &Spot, up: [f64; 3], round: &dyn Fn(u32, u32, f64) -> ([f64; 3], f64), r: &dyn Fn(u32, u32) -> f64, out: &mut Mesh) {
    let h = |n: u32| r(15, n);
    let n = 4 + (h(0) * 3.0) as u32;
    let column = DLEAF + (h(1) * 2.0) as u32;
    for k in 0..n {
        let (foot, turn) = round(k, n, 0.012);
        let long = (0.09 + 0.08 * s.size) * (0.7 + 0.3 * r(k, 2));
        leaf(foot, turn, [long, 0.12 + 0.5 * r(k, 3), long * (0.16 + 0.06 * r(k, 4))], column, up, out);
    }
    let stems = 1 + (h(2).powi(2) * 5.0) as u32;
    for k in 8..8 + stems {
        let (foot, turn) = round(k, stems, 0.008 + 0.012 * r(k, 1));
        let bud = r(k, 6) < 0.14;
        let high = (0.14 + 0.16 * s.size) * (0.55 + 0.45 * r(k, 2)) * if bud { 0.6 } else { 1.0 };
        let stem = Blade { foot, turn, high, out: high * (0.08 + 0.3 * r(k, 3)), wide: 0.006, belly: false, plain: true, column: DSTEM };
        let tip = stem.grow(up, out);
        if bud {
            for t in [turn, turn + std::f64::consts::FRAC_PI_2] {
                let foot = [tip[0], tip[1], tip[2] - 0.005];
                Blade { foot, turn: t, high: 0.028, out: 0.006, wide: 0.016, belly: false, plain: true, column: BRACT }.grow(up, out);
            }
        } else {
            head(tip, 0.020 + 0.010 * r(k, 4), turn, 0.1 + 0.35 * r(k, 5), &|q| r(16 + k, q), up, out);
        }
    }
}

/// A runcinate leaf from `foot`, `long` along `turn` and rising `lift` of that: three lobes `wide` at the most, each a triangle
/// whose back corners stand out as teeth pointing back to the foot, the last and largest the leaf's tip.
fn leaf(foot: [f64; 3], turn: f64, [long, lift, wide]: [f64; 3], column: u32, up: [f64; 3], out: &mut Mesh) {
    let (c, s) = (turn.cos(), turn.sin());
    let n = [up[0] + 0.35 * c, up[1] + 0.35 * s, up[2]];
    let reach = long * (1.0 - 0.4 * lift);
    let at = |t: f64, side: f64| -> Corner {
        let (o, z) = (reach * t, long * lift * (1.0 - (1.0 - t) * (1.0 - t)));
        ([foot[0] + c * o - s * side, foot[1] + s * o + c * side, foot[2] + z], t, n)
    };
    for (back, tip, w) in [(0.06, 0.5, 0.55), (0.36, 0.76, 0.8), (0.62, 1.0, 1.0)] {
        out.both([at(tip, 0.0), at(back, w * wide), at(back + 0.03, -w * wide)], column);
    }
}

/// A dandelion's head at `at`: a ragged disc of rays `wide` across from its middle (`ray(q)`, 0 to 1, for each of its seven
/// points), domed, facing up and `tilt` towards `turn`, and under it a green cup seen from below.
fn head(at: [f64; 3], wide: f64, turn: f64, tilt: f64, ray: &dyn Fn(u32) -> f64, up: [f64; 3], out: &mut Mesh) {
    use std::f64::consts::TAU;
    const RAYS: u32 = 7;
    let (c, s) = (turn.cos(), turn.sin());
    let n = [up[0] + 0.5 * tilt * c, up[1] + 0.5 * tilt * s, up[2]];
    let rim = |a: f64, far: f64, down: f64| {
        let (u, v) = (a.cos() * far, a.sin() * far);
        [at[0] + c * u - s * v, at[1] + s * u + c * v, at[2] - tilt * u - down]
    };
    let middle = [at[0], at[1], at[2] + 0.2 * wide];
    for q in 0..RAYS {
        let point = |q: u32| (rim(f64::from(q) * TAU / f64::from(RAYS), wide * (0.8 + 0.2 * ray(q % RAYS)), 0.1 * wide), 1.0, n);
        out.add([(middle, 0.0, n), point(q), point(q + 1)], DHEAD);
    }
    let below = n.map(|v| -v);
    let under = [at[0], at[1], at[2] - 0.35 * wide];
    for q in 0..3 {
        let cup = |q: u32| (rim(f64::from(q) * TAU / 3.0 + 0.5, 0.7 * wide, 0.12 * wide), 0.5, below);
        out.add([(under, 0.0, below), cup(q + 1), cup(q)], BRACT);
    }
}

/// `s`, plant number `cell`, on `ground`, for what else grows the cover's plants (a wall's foot): each triangle's corners, UVs in
/// [`TEXTURE`] and normals. Its `size` may be over 1.
pub(crate) fn plant(s: &Spot, cell: [i32; 2], up: [f64; 3], ground: &dyn Fn(f64, f64) -> f64, add: &mut dyn FnMut(Triangle)) {
    let mut mesh = Mesh::default();
    grow(s, cell, up, ground, &mut mesh);
    let corners = mesh.positions.as_chunks::<3>().0.iter().zip(mesh.uvs.as_chunks::<3>().0).zip(mesh.normals.as_chunks::<3>().0);
    for ((p, uv), n) in corners {
        add((p.map(|c| c.map(f64::from)), uv.map(|c| c.map(f64::from)), n.map(|c| c.map(f64::from))));
    }
}

/// A flower at `at`: five petals `wide` long round its middle, facing up and `tilt` towards `turn`.
fn flower(at: [f64; 3], wide: f64, turn: f64, tilt: f64, column: u32, up: [f64; 3], out: &mut Mesh) {
    const PETALS: u32 = 5;
    let (c, s) = (turn.cos(), turn.sin());
    let n = [up[0] + 0.5 * tilt * c, up[1] + 0.5 * tilt * s, up[2]];
    let rim = |a: f64, far: f64| {
        let (u, v) = (a.cos() * far, a.sin() * far);
        [at[0] + c * u - s * v, at[1] + s * u + c * v, at[2] - tilt * u + 0.25 * far]
    };
    for k in 0..PETALS {
        let a = f64::from(k) * std::f64::consts::TAU / f64::from(PETALS);
        let (l, r) = (rim(a - 0.44, wide), rim(a + 0.44, wide));
        out.both([(at, 0.0, n), (l, 1.0, n), (r, 1.0, n)], column);
    }
}

/// One to three pebbles, the first the biggest: low five-sided domes.
fn pebbles(s: &Spot, [i, j]: [i32; 2], ground: &dyn Fn(f64, f64) -> f64, out: &mut Mesh) {
    const SIDES: usize = 5;
    for k in 0..1 + (hash(i, j, 9) * 3.0) as u32 {
        let r = |n: u32| hash(i, j, 16 + 16 * k + n);
        let half = if k == 0 { 0.03 + 0.055 * s.size.powi(3) } else { 0.016 + 0.018 * r(0) };
        let (x, y) = if k == 0 { (s.x, s.y) } else { (s.x + 0.4 * (r(1) - 0.5), s.y + 0.4 * (r(2) - 0.5)) };
        let (long, turn) = (0.65 + 0.35 * r(3), r(4) * std::f64::consts::TAU);
        let z = ground(x, y);
        let column = STONE + (r(5) * 3.0) as u32;
        let rim: [Corner; SIDES] = std::array::from_fn(|c| {
            let a = (c as f64 + 0.5 * (r(8 + c as u32) - 0.5)) * std::f64::consts::TAU / SIDES as f64;
            let (p, q) = (a.cos() * half, a.sin() * half * long);
            let (dx, dy) = (p * turn.cos() - q * turn.sin(), p * turn.sin() + q * turn.cos());
            ([x + dx, y + dy, z - 0.006], 0.1 + 0.4 * r(8 + c as u32), [dx / half, dy / half, 0.45])
        });
        let top: Corner =
            ([x + (r(6) - 0.5) * half * 0.6, y + (r(7) - 0.5) * half * 0.6, z + half * (0.45 + 0.3 * r(13))], 0.9, [0.0, 0.0, 1.0]);
        for c in 0..SIDES {
            out.add([rim[c], rim[(c + 1) % SIDES], top], column);
        }
    }
}

/// Whether anything grows at (x, y): gentle ground, dry, not a chasm's, a cave's rock or an entrance's floor.
fn grows(hm: &Heightmap, x: f32, y: f32) -> bool {
    let z = hm.at(x, y);
    !hm.in_chasm(x, y)
        && hm.surface_at(x, y).is_none_or(|l| l <= z + 0.02)
        && !(hm.underground && hm.roof_at(x, y).is_some_and(|r| z >= r - crate::heightmap::VOID_BELOW))
        && hm.normal(x, y)[2] >= FLAT_NZ
        && !hm.entrances.iter().any(|e| {
            let (u, v) = e.local(x, y);
            e.on_floor(u, v)
        })
}

/// The loaded area's cover, a mesh for each tile it roots in (the halo's too, numbered on past the area's edges); none where
/// `taken` says something stands.
pub fn meshes(hm: &Heightmap, taken: &(dyn Fn(f32, f32) -> bool + Sync)) -> Vec<Flat> {
    if hm.cover.is_empty() {
        return Vec::new();
    }
    const TILE: i32 = (crate::generator::TILE as f64 / EVERY) as i32;
    let reach = (hm.reach().min(PAST + 10.0) / crate::generator::TILE).ceil() as i32;
    let n = hm.halo.as_ref().map_or(0, |h| h.n);
    let (fw, fh) = (hm.width + 2 * n, hm.height + 2 * n);
    let at = |x: f64, y: f64| {
        let k = |v: f64, most: usize| ((v / f64::from(hm.spacing)).round() + n as f64).clamp(0.0, (most - 1) as f64) as usize;
        hm.cover[k(y, fh) * fw + k(x, fw)]
    };
    let ground = |x: f64, y: f64| f64::from(hm.at(x as f32, y as f32));
    let tiles: Vec<(i32, i32)> =
        (-reach..hm.tiles_y as i32 + reach).flat_map(|ty| (-reach..hm.tiles as i32 + reach).map(move |tx| (tx, ty))).collect();
    let made = crate::generator::in_parallel(&tiles, |(tx, ty)| {
        let mut out = Mesh::default();
        for j in ty * TILE..(ty + 1) * TILE {
            for i in tx * TILE..(tx + 1) * TILE {
                let Some(s) = spot(i, j, &at) else { continue };
                let (x, y) = (s.x as f32, s.y as f32);
                if grows(hm, x, y) && !taken(x, y) {
                    grow(&s, [i, j], hm.normal(x, y).map(f64::from), &ground, &mut out);
                }
            }
        }
        out
    });
    made.into_iter().filter(|m| !m.positions.is_empty()).map(Mesh::flat).collect()
}

/// The sheet as the game takes it: a BioWare DDS, made once.
pub fn dds() -> Arc<Vec<u8>> {
    static MADE: OnceLock<Arc<Vec<u8>>> = OnceLock::new();
    MADE.get_or_init(|| Arc::new(crate::dds::dds(&sheet()))).clone()
}

#[cfg(test)]
mod tests;
