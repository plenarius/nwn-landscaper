// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Falling water (prototype, docs/DESIGN-falling-water.md): a curtain down every drop from water at one level to water at a
//! lower level, found from the area's water alone. Each wet sample on its water's edge that looks across a drop to lower water
//! is one column of the curtain; neighbouring columns share their edges. The curtain runs level over the lip, falls as thrown
//! water does, hugs the rock where the rock stands further out, and ends a little into the lower water.
//!
//! Two looks, to compare in the game (`LS_FALL_LOOK`: `flow`, the default, or `stock`):
//! - `flow`: the shared hak's `ls_fall` material: its own texture (repeating with no seam) scrolled down by the vertex shader `ls_fl_vs` (the
//!   game's clock), its coordinates stretched with the square root of the distance fallen, so the streaks speed up as they fall.
//! - `stock`: a base game waterfall texture (`trs02_wtfall01`, its TXI an eight-frame `cycle` at 12 frames a second), one strip
//!   a column, stretched over the whole drop as the stock tiles do.

use super::{TILE, heightmap};

/// A drop shorter than this (m) between two waters is a step in a stream, not a fall.
pub const MIN_DROP: f32 = 1.0;
/// How far across (m) a column looks for the lower water.
const REACH: f32 = 20.0;
/// March step (m).
const STEP: f32 = 0.05;
/// Ground this far over the upper water (m) on the way out is a bank: no fall there.
const BANK: f32 = 0.1;
/// Where the ground has dropped this far under the upper water (m), the water leaves the lip.
const BRINK: f32 = 0.3;
/// Speed (m/s) the water leaves the lip at, and how far (m) the curtain stands off the rock it runs down.
const LIP_SPEED: f32 = 1.1;
const OFF_ROCK: f32 = 0.12;
/// How far (m) the curtain starts back over the upper water and runs on into the lower, hiding both joins.
const OVERLAP: f32 = 0.3;
/// Rows of a column.
pub const ROWS: usize = 24;
/// The flow texture: metres across a repeat, and how its coordinate runs down (repeats per square-root metre fallen).
const FLOW_ACROSS: f32 = 2.5;
const FLOW_DOWN: f32 = 0.9;

/// The look of the curtains.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Flow,
    Stock,
}

pub fn look() -> Look {
    match std::env::var("LS_FALL_LOOK").as_deref() {
        Ok("stock") => Look::Stock,
        _ => Look::Flow,
    }
}

/// The shared hak's material for the flow look, its texture and its vertex shader.
pub const FLOW_MTR: &str = "ls_fall";
pub const FLOW_TEXTURE: &str = "ls_fallw";
pub const FRINGE_MTR: &str = "ls_fallf";
pub const FRINGE_TEXTURE: &str = "ls_fallfw";
pub const FLOW_VS: &str = "ls_fl_vs";
/// The base game's waterfall texture the stock look uses.
pub const STOCK_TEXTURE: &str = "trs02_wtfall01";

/// One column's line down the fall: `ROWS` points (area metres) and each one's distance along it (m).
#[derive(Clone, Debug)]
pub struct Column {
    pub points: Vec<[f32; 3]>,
    pub along: Vec<f32>,
    /// The lower water's level, and where the column meets it.
    pub foot: [f32; 3],
}

/// The column from wet sample (i, j) out across its dry neighbour (i + d.0, j + d.1), if it falls to lower water.
pub fn column(hm: &heightmap::Heightmap, i: i64, j: i64, d: (i64, i64)) -> Option<Column> {
    let top = hm.surface_level(i, j)?;
    if hm.surface_level(i + d.0, j + d.1).is_some() {
        return None;
    }
    let s = hm.spacing;
    let (x0, y0) = (i as f32 * s, j as f32 * s);
    let n = [d.0 as f32, d.1 as f32];
    let at = |t: f32| [x0 + n[0] * t, y0 + n[1] * t];
    // Out across: the brink, then the lower water.
    let (mut brink, mut bottom) = (None, None);
    let mut t = 0.0;
    while t <= REACH {
        let [x, y] = at(t);
        let g = hm.at(x, y);
        if brink.is_none() {
            if g > top + BANK {
                return None;
            }
            // (on dry ground past the water's edge: the bed under the upper water is no brink)
            if g < top - BRINK && hm.surface_at(x, y).is_none() {
                brink = Some(t);
            }
        }
        if t > s
            && let Some(l) = hm.surface_at(x, y)
        {
            if l < top - MIN_DROP {
                bottom = Some((t, l));
                break;
            }
            if l > top - MIN_DROP && brink.is_some() {
                return None;
            }
        }
        t += STEP;
    }
    let (brink, (end, low)) = (brink?, bottom?);
    // The line: level over the lip, then thrown, never inside the rock, down to the lower water and a little on.
    let mut line = Vec::new();
    let mut t = -OVERLAP;
    while t <= end + OVERLAP {
        let [x, y] = at(t);
        let z = if t < brink {
            top + 0.02
        } else {
            let fall = (t - brink) / LIP_SPEED;
            (top + 0.02 - 4.9 * fall * fall).max(hm.at(x, y) + OFF_ROCK).max(low + 0.02)
        };
        let z = if t > end { low + 0.02 } else { z };
        line.push([x, y, z]);
        t += STEP;
    }
    let mut along = vec![0.0f32];
    for w in line.windows(2) {
        let d = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt();
        along.push(along.last().copied().unwrap_or(0.0) + d);
    }
    let total = *along.last()?;
    // ROWS points evenly along it.
    let mut points = Vec::with_capacity(ROWS);
    let mut at_rows = Vec::with_capacity(ROWS);
    let mut k = 0;
    for r in 0..ROWS {
        let want = total * r as f32 / (ROWS - 1) as f32;
        while k + 2 < along.len() && along[k + 1] < want {
            k += 1;
        }
        let f = ((want - along[k]) / (along[k + 1] - along[k]).max(1e-6)).clamp(0.0, 1.0);
        points.push(std::array::from_fn(|c| line[k][c] + (line[k + 1][c] - line[k][c]) * f));
        at_rows.push(want);
    }
    let [fx, fy] = at(end);
    Some(Column { points, along: at_rows, foot: [fx, fy, low] })
}

const DIRS: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// The samples whose columns tile (tx, ty) draws: those standing in it.
fn samples(hm: &heightmap::Heightmap, tx: usize, ty: usize) -> impl Iterator<Item = (i64, i64)> + use<> {
    let s = hm.spacing;
    let (x0, y0) = (tx as f32 * TILE, ty as f32 * TILE);
    let first = |a: f32| (a / s).ceil() as i64;
    let (i0, i1, j0, j1) = (first(x0), first(x0 + TILE), first(y0), first(y0 + TILE));
    (j0..j1).flat_map(move |j| (i0..i1).map(move |i| (i, j)))
}

/// A tile's curtain: triangles as corner lists (tile-centred, as the model's meshes are), their texture coordinates, and the
/// feet of its columns (area metres) for the spray.
#[derive(Default)]
pub struct Curtain {
    pub corners: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// The fringe along each side of a fall (flow look): its own material, fading out sideways.
    pub fringe: Vec<[f32; 3]>,
    pub fringe_uvs: Vec<[f32; 2]>,
    pub feet: Vec<[f32; 3]>,
}

/// How wide (m) the fringe fading out each side of a fall is.
const FRINGE: f32 = 0.45;

/// Two triangles a row between `left` and `right` (left of the flow first, so they face out from the rock), each corner's
/// texture coordinates from its side's `u` and its row.
fn strip(
    corners: &mut Vec<[f32; 3]>,
    uvs: &mut Vec<[f32; 2]>,
    left: &[[f32; 3]],
    right: &[[f32; 3]],
    ul: f32,
    ur: f32,
    uv: &dyn Fn(f32, usize) -> [f32; 2],
    origin: [f32; 3],
) {
    for r in 0..ROWS - 1 {
        let quad = [(left[r], ul, r), (right[r], ur, r), (right[r + 1], ur, r + 1), (left[r + 1], ul, r + 1)];
        for tri in [[0, 1, 2], [0, 2, 3]] {
            for k in tri {
                let (p, u, row) = quad[k];
                corners.push([p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]]);
                uvs.push(uv(u, row));
            }
        }
    }
}

/// Tile (tx, ty)'s curtain, its (0, 0, 0) at area point `origin`.
pub fn curtain(tx: usize, ty: usize, origin: [f32; 3], look: Look) -> Curtain {
    let mut c = Curtain::default();
    let Some(hm) = heightmap::current().filter(|h| !h.water.is_empty()) else { return c };
    let s = hm.spacing;
    for (i, j) in samples(&hm, tx, ty) {
        if hm.surface_level(i, j).is_none() {
            continue;
        }
        for d in DIRS {
            let Some(me) = column(&hm, i, j, d) else { continue };
            // Across the fall: the side to the left of the flow, and the right.
            let side = (-d.1, d.0);
            let edge = |k: i64| {
                let other = column(&hm, i + side.0 * k, j + side.1 * k, d);
                (0..ROWS)
                    .map(|r| match &other {
                        Some(o) => std::array::from_fn(|q| (me.points[r][q] + o.points[r][q]) / 2.0),
                        None => {
                            let p = me.points[r];
                            [p[0] + side.0 as f32 * k as f32 * s / 2.0, p[1] + side.1 as f32 * k as f32 * s / 2.0, p[2]]
                        }
                    })
                    .collect::<Vec<[f32; 3]>>()
            };
            let (left, right) = (edge(1), edge(-1));
            // Across coordinate: the sample's place along the lip (m), so neighbouring columns run on.
            let lateral = (i * side.0 + j * side.1) as f32 * s;
            let (ul, ur) = (lateral + s / 2.0, lateral - s / 2.0);
            let total = me.along[ROWS - 1].max(1e-3);
            let uv = |u: f32, r: usize| match look {
                Look::Flow => [u / FLOW_ACROSS, -(me.along[r] + 0.25).sqrt() * FLOW_DOWN],
                Look::Stock => [if u == ul { 0.0 } else { 1.0 }, 1.0 - me.along[r] / total],
            };
            strip(&mut c.corners, &mut c.uvs, &left, &right, ul, ur, &uv, origin);
            // A side with no column beyond it: a fringe fading out (its texture's alpha runs 0 to 1 across u).
            if look == Look::Flow {
                let v = |r: usize| uv(0.0, r)[1];
                for k in [1i64, -1] {
                    if column(&hm, i + side.0 * k, j + side.1 * k, d).is_some() {
                        continue;
                    }
                    let inner = if k == 1 { &left } else { &right };
                    let outer: Vec<[f32; 3]> = inner
                        .iter()
                        .map(|p| [p[0] + side.0 as f32 * k as f32 * FRINGE, p[1] + side.1 as f32 * k as f32 * FRINGE, p[2]])
                        .collect();
                    let fuv = |u: f32, r: usize| [u, v(r)];
                    if k == 1 {
                        strip(&mut c.fringe, &mut c.fringe_uvs, &outer, inner, 0.0, 1.0, &fuv, origin);
                    } else {
                        strip(&mut c.fringe, &mut c.fringe_uvs, inner, &outer, 1.0, 0.0, &fuv, origin);
                    }
                }
            }
            c.feet.push(me.foot);
        }
    }
    c
}

/// The feet of every fall in the area, one a run of `SPRAY_EVERY` m along a lip, for the spray (area metres, the lower
/// water's level).
pub fn spray_points() -> Vec<([f32; 3], f32)> {
    let Some(hm) = heightmap::current().filter(|h| !h.water.is_empty()) else { return Vec::new() };
    let mut feet = Vec::new();
    for ty in 0..super::tiles_y() {
        for tx in 0..super::tiles_x() {
            for (i, j) in samples(&hm, tx, ty) {
                for d in DIRS {
                    if let Some(c) = column(&hm, i, j, d) {
                        feet.push((c.foot, (d.1 as f32).atan2(d.0 as f32)));
                    }
                }
            }
        }
    }
    // One spray every SPRAY_EVERY m: the first foot of each cell of that size.
    let mut seen = std::collections::HashSet::new();
    feet.retain(|(f, _)| seen.insert(((f[0] / SPRAY_EVERY).floor() as i64, (f[1] / SPRAY_EVERY).floor() as i64)));
    feet
}

const SPRAY_EVERY: f32 = 2.5;

/// The flow look's texture: white water streaks over a blue grey, repeating with no seam both ways, its alpha the streaks' density (a
/// 32-bit TGA, bottom row first).
pub fn flow_texture(fringe: bool) -> Vec<u8> {
    let w: usize = if fringe { 32 } else { 128 };
    const H: usize = 256;
    // Periodic value noise: `cells` across and `rows` down, a seeded hash at each lattice point, smooth between.
    let hash = |x: i64, y: i64, seed: i64| -> f32 {
        let mut h = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_147_483_647)) as u64;
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
    };
    let noise = |u: f32, v: f32, cells: i64, rows: i64, seed: i64| {
        let (x, y) = (u * cells as f32, v * rows as f32);
        let (xi, yi) = (x.floor() as i64, y.floor() as i64);
        let (fx, fy) = (x - xi as f32, y - yi as f32);
        let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
        let p = |a: i64, b: i64| hash(a.rem_euclid(cells), b.rem_euclid(rows), seed);
        let top = p(xi, yi) + (p(xi + 1, yi) - p(xi, yi)) * sx;
        let bottom = p(xi, yi + 1) + (p(xi + 1, yi + 1) - p(xi, yi + 1)) * sx;
        top + (bottom - top) * sy
    };
    let mut out = vec![0u8; 18 + w * H * 4];
    out[2] = 2;
    out[12..14].copy_from_slice(&(w as u16).to_le_bytes());
    out[14..16].copy_from_slice(&(H as u16).to_le_bytes());
    out[16] = 32;
    out[17] = 8;
    for y in 0..H {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / H as f32);
            // Long streaks: fine across, coarse down; a slow swell down the sheet; and small foam flecks.
            let streak = 0.55 * noise(u, v, 24, 3, 1) + 0.3 * noise(u, v, 48, 6, 2) + 0.15 * noise(u, v, 12, 2, 3);
            let fleck = noise(u, v, 32, 32, 4);
            let swell = noise(u, v, 4, 2, 5);
            let f = (streak * 0.8 + swell * 0.2 + (fleck - 0.7).max(0.0) * 1.2).clamp(0.0, 1.0);
            let f = ((f - 0.25) / 0.6).clamp(0.0, 1.0);
            let base = [0.62, 0.70, 0.74];
            let rgb: [f32; 3] = std::array::from_fn(|k| base[k] + (1.0 - base[k]) * f);
            // (the fringe: thinning out to nothing at u = 0, its streaks more broken)
            let a = if fringe { (0.3 + 0.65 * f) * u * (0.6 + 0.4 * fleck) } else { 0.5 + 0.48 * f };
            // (debug: one bright bar a repeat, to see which way it runs)
            let (rgb, a) = if std::env::var_os("LS_FALL_DEBUG_BAR").is_some() {
                if y < 24 { ([1.0, 0.2, 0.2], 1.0) } else { ([0.1, 0.1, 0.3], 1.0) }
            } else {
                (rgb, a)
            };
            let k = 18 + (y * w + x) * 4;
            out[k] = (rgb[2] * 255.0) as u8;
            out[k + 1] = (rgb[1] * 255.0) as u8;
            out[k + 2] = (rgb[0] * 255.0) as u8;
            out[k + 3] = (a * 255.0) as u8;
        }
    }
    out
}

/// The flow look's material: the texture scrolled by `ls_fl_vs`, lit as the ground's own shader lights (`ls_lm_fs`), at `speed`
/// repeats a second (a whole number a minute, so the shader's minute-long clock wraps without a jump).
pub fn flow_mtr(texture: &str) -> String {
    format!(
        "// NWN Landscaper: falling water, its texture scrolled down by the game's clock\ncustomshadervs {FLOW_VS}\n\
         customshaderfs ls_lm_fs\ntexture0 {texture}\nparameter float lsFlow 1.5\n"
    )
}
