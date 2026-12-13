// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The model's top surface on the area's grid, and the ground under the trees and roofs on it (docs/DESIGN-glb-import.md,
//! "Height").
//!
//! - **Footprint:** the bounding box of the base (the lowest 2% of the model's height), less 1% a side for a diorama's rim. The
//!   whole mesh's box is wrong: a tree or a roof hanging past the cut-away sides shifted the grid in the spike.
//! - **Top surface:** every triangle drawn into a depth buffer, keeping the highest, at half the area's spacing (two samples a
//!   sample each way, mixed down so the mesh's facets don't alias), a band of rows a task. Vertical faces (the diorama's sides)
//!   cover no sample. A sample no triangle covers takes the nearest hit's height and colour.
//! - **Things on the ground:** a grey-scale opening 8 m across gives the bare ground; samples over 1 m above it in tree or roof
//!   colours take that ground's height, blurred in. Meshy's ground has bumps of its own under 1 m, so the threshold stays above.

use anyhow::{Result, ensure};
use glam::Vec3;
use rayon::prelude::*;

use super::read::Model;
use super::{Options, PER_TILE, SPACING, Smooth, TopSurface};

/// Depth buffer samples per area sample, each way.
const SUPER: usize = 2;
/// The share of the model's height counted as its base, for the footprint.
const BASE: f32 = 0.02;
/// The share of the footprint's side cut off each side: a diorama's rim.
const MARGIN: f32 = 0.01;
/// The width of ground the opening finds under things (m): wider than a tree's crown or a cottage.
const OPENING_M: f32 = 8.0;
/// How far above the opened ground a thing stands (m) before it is taken off.
const THING_M: f32 = 1.0;
/// The wider opening that finds buildings too big for `OPENING_M` (m), and the largest building it takes (m²).
const WIDE_M: f32 = 30.0;
const WIDE_MOST: f32 = 1500.0;
/// A wide building: at least this big (m²), standing this far up in the middle (m), the middle slope inside its walls under
/// this (degrees) and its middle roughness under this (m), its colour this grey at most (saturation).
const WIDE_LEAST: f32 = 30.0;
const WIDE_UP: f32 = 3.5;
const WIDE_PITCH_DEG: f32 = 20.0;
const WIDE_ROUGH: f32 = 0.8;
const WIDE_GREY: f32 = 0.34;
/// How far past the model's edge its corners ease down to the flat (m).
const EASE_M: f32 = 15.0;
/// How wide the blur of the edge's heights drawn out over the corners is (samples).
const EASE_BLUR: f32 = 6.0;
/// How far an olive thing stands up before it counts as a tree (m).
const OLIVE_M: f32 = 2.0;
/// A boulder: a grey lump standing this far over the ground (m), this big from above (m², least and most), most of the ground
/// round it not grey (a crag among crags is the mountain, not a boulder on it), at most this saturated.
const BOULDER_UP: f32 = 0.6;
const BOULDER_LEAST: f32 = 1.0;
const BOULDER_MOST: f32 = 200.0;
const BOULDER_GREY: f32 = 0.2;
/// A boulder stands at least this high for its width and at most that (a dome): a flat stone pad or a yard is ground, and a
/// spire taller than it is wide is a crag of the land. And it is round on top: at most this share of it stands within a fifth
/// of its top (a raised pad is flat there).
const BOULDER_DOME: (f32, f32) = (0.3, 1.0);
const BOULDER_TOP: f32 = 0.4;

/// What [`top_surface`] made of a model, with the numbers the import reports.
pub struct Scan {
    /// The top surface on the area's grid.
    pub top: TopSurface,
    /// What stands on each sample: 0 nothing, 1 a tree, 2 a roof, 3 a boulder (taken off the ground).
    pub thing: Vec<u8>,
    /// How far each sample's top surface stands above the opened ground (m).
    #[allow(dead_code, reason = "for the features step (glb_features), which may read it")]
    pub bump: Vec<f32>,
    /// Each sample's ground slope (degrees).
    pub slope_deg: Vec<f32>,
    /// The model's triangles.
    pub triangles: usize,
    /// Metres of area per unit of the model.
    pub metres_per_unit: f32,
    /// The area's side (m): the footprint, scaled.
    pub footprint_m: f32,
    /// The ground's highest less its lowest (m).
    pub relief_m: f32,
    /// The share of samples under a tree or a roof.
    pub things_share: f32,
}

/// The depth buffer's grid: `res` by `res` samples from `(x0, y0)`, `step` model units apart.
#[derive(Clone, Copy)]
struct Grid {
    res: usize,
    x0: f32,
    y0: f32,
    step: f32,
}

/// One depth buffer sample: the highest triangle over it, and where on it.
#[derive(Clone, Copy)]
struct Hit {
    z: f32,
    tri: u32,
    /// Barycentric weights of the triangle's second and third corners.
    b: [f32; 2],
}

const NONE: Hit = Hit { z: f32::NEG_INFINITY, tri: u32::MAX, b: [0.0; 2] };

/// The footprint: the base's bounding box less its rim, as a square `(x0, y0, side)` in model units centred on it, and the
/// model's lowest and highest z.
pub fn footprint(positions: &[Vec3]) -> Result<(f32, f32, f32, f32, f32)> {
    let (zmin, zmax) = positions.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p.z), b.max(p.z)));
    let cut = zmin + BASE * (zmax - zmin);
    let (mut lo, mut hi) = (glam::Vec2::splat(f32::INFINITY), glam::Vec2::splat(f32::NEG_INFINITY));
    for p in positions.iter().filter(|p| p.z <= cut) {
        lo = lo.min(p.truncate());
        hi = hi.max(p.truncate());
    }
    let size = (hi - lo).max_element();
    ensure!(size.is_finite() && size > 0.0, "the model's base has no width");
    let side = size * (1.0 - 2.0 * MARGIN);
    let c = (lo + hi) / 2.0;
    Ok((c.x - side / 2.0, c.y - side / 2.0, side, zmin, zmax))
}

/// The top surface of `model` on an area `opts.tiles` a side.
pub fn top_surface(model: &Model, opts: Options) -> Result<Scan> {
    let n = opts.tiles * PER_TILE + 1;
    let res = (n - 1) * SUPER + 1;
    let (x0, y0, side, _, _) = footprint(&model.positions)?;
    let grid = Grid { res, x0, y0, step: side / (res - 1) as f32 };
    let hits = raster(model, grid);
    let holes = hits.iter().filter(|h| h.tri == u32::MAX).count();
    ensure!(holes < hits.len(), "no triangle lies over the model's footprint");
    let side_m = (n - 1) as f32 * SPACING;
    let mpu = side_m / side;

    // Heights and colours of the depth buffer, holes filled from the nearest hit.
    let near = nearest_hit(&hits, res);
    let zmin = hits.iter().filter(|h| h.tri != u32::MAX).map(|h| h.z).fold(f32::INFINITY, f32::min);
    let scale = mpu * opts.exaggerate;
    let hi_h: Vec<f32> = near.par_iter().map(|&k| (hits[k].z - zmin) * scale).collect();
    let hi_c: Vec<[f32; 3]> = near.par_iter().map(|&k| colour(model, &hits[k])).collect();

    // Down to the area's grid: each sample the [1 2 1] mix of the depth buffer's about it.
    let raw = down(&hi_h, res, n, |v| v);
    let colour_f = down(&hi_c, res, n, |v| v);
    let colour: Vec<[u8; 3]> = colour_f.iter().map(|c| c.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)).collect();
    let hit: Vec<bool> = (0..n * n).map(|k| hits[(k / n) * SUPER * res + (k % n) * SUPER].tri != u32::MAX).collect();
    // Off the model (an island's corners): flat ground at the model's lowest, eased up into its edge.
    let base = raw.iter().zip(&hit).filter(|&(_, &h)| h).map(|(&r, _)| r).fold(f32::INFINITY, f32::min);
    let away = chamfer(&hit, n);
    // (the nearest edge's heights, blurred: drawn out from the edge they run in ridges)
    let edge = blur(&raw, n, EASE_BLUR);
    let raw: Vec<f32> = (0..n * n)
        .map(|k| {
            if hit[k] {
                return raw[k];
            }
            let t = (away[k] * SPACING / EASE_M).min(1.0);
            let from = edge[k] + (raw[k] - edge[k]) * (-away[k]).exp();
            base + (from - base) * (1.0 - t * t * (3.0 - 2.0 * t))
        })
        .collect();

    // The ground under trees and roofs.
    let radius = OPENING_M / 2.0 / SPACING;
    let opened = dilate(&erode(&raw, n, radius), n, radius);
    let ground = blur(&opened, n, 1.0);
    let bump: Vec<f32> = raw.iter().zip(&ground).map(|(r, g)| r - g).collect();
    let mut thing: Vec<u8> = (0..n * n).map(|k| if hit[k] { thing_at(colour_f[k], bump[k]) } else { 0 }).collect();
    // (a sample round each, so a crown's soft edge goes too)
    let grown = grow(&thing, n);
    thing = grown;
    // Buildings wider than the opening: from the roofs found, every sample joined to them that stands over the ground of a
    // wider opening, taken off down to that ground.
    let wide_r = WIDE_M / 2.0 / SPACING;
    let wide = blur(&dilate(&erode(&raw, n, wide_r), n, wide_r), n, 1.0);
    let under_wide = wide_roofs(&thing, &raw, &wide, &hit, &colour_f, n);
    for &k in &under_wide {
        thing[k] = 2;
    }
    let mut ground = ground;
    for &k in &under_wide {
        ground[k] = wide[k];
    }
    // (a big boulder is wider than the opening: measured over the wide one's ground, and taken off down to it)
    let wide_bump: Vec<f32> = raw.iter().zip(&wide).zip(&bump).map(|((&r, &w), &b)| (r - w).max(b)).collect();
    for k in boulders(&thing, &wide_bump, &hit, &colour_f, n) {
        thing[k] = 3;
        ground[k] = ground[k].min(wide[k]);
    }
    let mut height: Vec<f32> = raw.iter().zip(&ground).zip(&thing).map(|((&r, &g), &t)| if t > 0 { g.min(r) } else { r }).collect();
    let soft = blur(&height, n, 1.5);
    for k in 0..n * n {
        if thing[k] > 0 {
            height[k] = soft[k];
        }
    }
    let sigma = match opts.smooth {
        Smooth::Off => 0.0,
        Smooth::Light => 0.7,
        Smooth::Medium => 1.4,
    };
    if sigma > 0.0 {
        height = blur(&height, n, sigma);
    }
    let low = height.iter().copied().fold(f32::INFINITY, f32::min);
    for h in &mut height {
        *h -= low;
    }
    let raw: Vec<f32> = raw.iter().map(|h| h - low).collect();
    let relief = height.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let slope_deg = slopes(&height, n);
    let things = thing.iter().filter(|&&t| t > 0).count();
    Ok(Scan {
        top: TopSurface { nx: n, ny: n, height, raw, colour, hit },
        thing,
        bump,
        slope_deg,
        triangles: model.triangles.len(),
        metres_per_unit: mpu,
        footprint_m: side_m,
        relief_m: relief,
        things_share: things as f32 / (n * n) as f32,
    })
}

/// What stands on a sample of colour `c` (0 to 255) standing `bump` metres above the ground: 1 a tree, 2 a roof, 0 neither.
/// The spike's rules (`glb_to_area.py` classify): trees are a duller green than the grass and stand over a metre up; roofs are
/// blue-grey and stand up off the ground.
fn thing_at(c: [f32; 3], bump: f32) -> u8 {
    let [r, g, b] = c.map(|v| v / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let s = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
    let lum = (r + g + b) / 3.0;
    let grey = s < 0.16;
    let green = g > r && g > b + 0.08;
    let blue = b > r + 0.06 && b > g + 0.02 && s > 0.12;
    // (olive crowns, as in a savanna, count where they stand taller: a grassy knoll is as olive)
    let leafy = g > r + 0.02 || g >= r - 0.02 && bump > OLIVE_M;
    let tree = bump > THING_M && !grey && !blue && lum < 0.42 && s < 0.7 && leafy;
    if tree {
        return 1;
    }
    // (only blue standing a metre off the ground is a roof: a river's rapids are blue too)
    let roof = bump > THING_M && (blue || !green && b > r + 0.01 && s < 0.3);
    if roof { 2 } else { 0 }
}

/// The samples of boulders: pieces of grey samples standing [`BOULDER_UP`] over the ground (`bump`), with nothing else on
/// them, [`BOULDER_LEAST`] to [`BOULDER_MOST`] m² and most of the ring round them not grey; with a sample round each, so the
/// lump's foot goes too. Meshy's boulders painted as ground were lumps of pebbles and cliff rock in a meadow.
fn boulders(thing: &[u8], bump: &[f32], hit: &[bool], colour: &[[f32; 3]], n: usize) -> Vec<usize> {
    let grey = |k: usize| {
        let [r, g, b] = colour[k];
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        mx > 0.0 && (mx - mn) / mx < BOULDER_GREY
    };
    let up = |k: usize| hit[k] && thing[k] == 0 && bump[k] > BOULDER_UP && grey(k);
    let near = |k: usize| {
        let (i, j) = (k % n, k / n);
        [(i > 0).then(|| k - 1), (i + 1 < n).then(|| k + 1), (j > 0).then(|| k - n), (j + 1 < n).then(|| k + n)].into_iter().flatten()
    };
    let (least, most) = ((BOULDER_LEAST / (SPACING * SPACING)) as usize, (BOULDER_MOST / (SPACING * SPACING)) as usize);
    let mut seen = vec![false; n * n];
    let mut out = Vec::new();
    for seed in 0..n * n {
        if seen[seed] || !up(seed) {
            continue;
        }
        let mut piece = vec![seed];
        seen[seed] = true;
        let mut at = 0;
        while at < piece.len() && piece.len() <= most {
            let k = piece[at];
            at += 1;
            for m in near(k) {
                if !seen[m] && up(m) {
                    seen[m] = true;
                    piece.push(m);
                }
            }
        }
        if piece.len() < least || piece.len() > most {
            continue;
        }
        let across = 2.0 * (piece.len() as f32 * SPACING * SPACING / std::f32::consts::PI).sqrt();
        let top = piece.iter().map(|&k| bump[k]).fold(0.0, f32::max);
        let flat = piece.iter().filter(|&&k| bump[k] >= 0.8 * top).count() as f32 / piece.len() as f32;
        if top < BOULDER_DOME.0 * across || top > BOULDER_DOME.1 * across || flat > BOULDER_TOP {
            continue;
        }
        let inside: std::collections::HashSet<usize> = piece.iter().copied().collect();
        let mut ring: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for &k in &piece {
            for m in near(k).flat_map(|m| std::iter::once(m).chain(near(m))) {
                if !inside.contains(&m) {
                    ring.insert(m);
                }
            }
        }
        if ring.iter().filter(|&&m| hit[m] && !grey(m)).count() * 2 > ring.len() {
            out.extend(&piece);
            out.extend(ring.iter().filter(|&&m| thing[m] == 0 && grey(m)));
        }
    }
    out
}

/// The samples of buildings wider than the opening: pieces of grey or brown-grey samples (no greener than red) standing over
/// `wide` by a metre, kept when they are 30 to `WIDE_MOST` m², stand `WIDE_UP` in the middle, and are flat inside their walls
/// (a boulder is round, a rock rough; a pitched roof is left to the roof colours).
fn wide_roofs(thing: &[u8], raw: &[f32], wide: &[f32], hit: &[bool], colour: &[[f32; 3]], n: usize) -> Vec<usize> {
    let roofish = |k: usize| {
        let [r, g, b] = colour[k];
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        mx > 0.0 && (mx - mn) / mx < WIDE_GREY && g <= r
    };
    let up = |k: usize| hit[k] && thing[k] != 1 && raw[k] - wide[k] > THING_M && roofish(k);
    let (least, most) = ((WIDE_LEAST / (SPACING * SPACING)) as usize, (WIDE_MOST / (SPACING * SPACING)) as usize);
    let steep = slopes(raw, n);
    let smooth = blur(raw, n, 1.5);
    let median = |mut v: Vec<f32>| {
        v.sort_unstable_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let mut seen = vec![false; n * n];
    let mut out = Vec::new();
    for seed in 0..n * n {
        if seen[seed] || !up(seed) {
            continue;
        }
        let mut piece = vec![seed];
        seen[seed] = true;
        let mut at = 0;
        while at < piece.len() {
            let k = piece[at];
            at += 1;
            let (i, j) = (k % n, k / n);
            for m in [(i > 0).then(|| k - 1), (i + 1 < n).then(|| k + 1), (j > 0).then(|| k - n), (j + 1 < n).then(|| k + n)]
                .into_iter()
                .flatten()
            {
                if !seen[m] && up(m) {
                    seen[m] = true;
                    piece.push(m);
                }
            }
        }
        if !(least..=most).contains(&piece.len()) {
            continue;
        }
        let stands = median(piece.iter().map(|&k| raw[k] - wide[k]).collect());
        // (over the piece's inside, two samples in from its edge: a house's walls are steep, its roof not)
        let mut inside = vec![false; n * n];
        for &k in &piece {
            inside[k] = true;
        }
        let inner: Vec<f32> = piece
            .iter()
            .filter(|&&k| {
                let (i, j) = ((k % n) as isize, (k / n) as isize);
                (-2..=2isize).all(|d| {
                    [(i + d, j), (i, j + d)]
                        .iter()
                        .all(|&(a, b)| a >= 0 && b >= 0 && (a as usize) < n && (b as usize) < n && inside[b as usize * n + a as usize])
                })
            })
            .map(|&k| steep[k])
            .collect();
        if inner.len() < 8 {
            continue;
        }
        let pitch = median(inner);
        let rough = median(piece.iter().map(|&k| (raw[k] - smooth[k]).abs()).collect());
        if stands > WIDE_UP && pitch < WIDE_PITCH_DEG && rough < WIDE_ROUGH {
            out.extend(piece);
        }
    }
    out
}

/// Each sample's distance from the nearest marked one (samples; 0 on a mark), by a two-pass chamfer.
fn chamfer(mark: &[bool], n: usize) -> Vec<f32> {
    let mut d: Vec<f32> = mark.iter().map(|&m| if m { 0.0 } else { f32::INFINITY }).collect();
    let steps = [(-1isize, 0isize, 1.0f32), (0, -1, 1.0), (-1, -1, std::f32::consts::SQRT_2), (1, -1, std::f32::consts::SQRT_2)];
    let at = |i: isize, j: isize| (i >= 0 && j >= 0 && (i as usize) < n && (j as usize) < n).then(|| j as usize * n + i as usize);
    for pass in 0..2 {
        for j0 in 0..n as isize {
            for i0 in 0..n as isize {
                let (i, j, sign) = if pass == 0 { (i0, j0, 1) } else { (n as isize - 1 - i0, n as isize - 1 - j0, -1) };
                let k = j as usize * n + i as usize;
                for &(di, dj, w) in &steps {
                    if let Some(m) = at(i + sign * di, j + sign * dj) {
                        d[k] = d[k].min(d[m] + w);
                    }
                }
            }
        }
    }
    d
}

/// Each sample marked when it or a neighbour is (with the neighbour's mark).
fn grow(mark: &[u8], n: usize) -> Vec<u8> {
    (0..n * n)
        .into_par_iter()
        .map(|k| {
            if mark[k] > 0 {
                return mark[k];
            }
            let (i, j) = ((k % n) as isize, (k / n) as isize);
            for (di, dj) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (a, b) = (i + di, j + dj);
                if a >= 0 && b >= 0 && (a as usize) < n && (b as usize) < n && mark[b as usize * n + a as usize] > 0 {
                    return mark[b as usize * n + a as usize];
                }
            }
            0
        })
        .collect()
}

/// The depth buffer: rows shared out in bands, each band drawing the triangles over it.
fn raster(model: &Model, g: Grid) -> Vec<Hit> {
    let res = g.res;
    let band_rows = 8;
    let bands = res.div_ceil(band_rows);
    // Which bands each triangle covers.
    let to_grid = |p: Vec3| ((p.x - g.x0) / g.step, (p.y - g.y0) / g.step);
    let mut per_band: Vec<Vec<u32>> = vec![Vec::new(); bands];
    for (t, tri) in model.triangles.iter().enumerate() {
        let ys = tri.map(|v| to_grid(model.positions[v as usize]).1);
        let (lo, hi) = (ys[0].min(ys[1]).min(ys[2]), ys[0].max(ys[1]).max(ys[2]));
        if hi < 0.0 || lo > (res - 1) as f32 || !lo.is_finite() {
            continue;
        }
        let (r0, r1) = (lo.ceil().max(0.0) as usize, (hi.floor() as usize).min(res - 1));
        if r0 > r1 {
            continue;
        }
        for band in &mut per_band[r0 / band_rows..=r1 / band_rows] {
            band.push(t as u32);
        }
    }
    let mut out = vec![NONE; res * res];
    out.par_chunks_mut(band_rows * res).zip(per_band.par_iter()).enumerate().for_each(|(b, (rows, tris))| {
        let j0 = b * band_rows;
        let j1 = (j0 + rows.len() / res).min(res) - 1;
        for &t in tris {
            let tri = model.triangles[t as usize];
            let p = tri.map(|v| model.positions[v as usize]);
            let [a, bb, c] = p.map(to_grid);
            let (v0, v1) = ((bb.0 - a.0, bb.1 - a.1), (c.0 - a.0, c.1 - a.1));
            let den = v0.0 * v1.1 - v1.0 * v0.1;
            // (a face seen edge on from above: a diorama's side)
            if den.abs() < 1e-9 {
                continue;
            }
            let xs = [a.0, bb.0, c.0];
            let ys = [a.1, bb.1, c.1];
            let i0 = xs.iter().copied().fold(f32::INFINITY, f32::min).ceil().max(0.0) as usize;
            let i1 = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max).floor();
            if i1 < 0.0 {
                continue;
            }
            let i1 = (i1 as usize).min(res - 1);
            let r0 = (ys.iter().copied().fold(f32::INFINITY, f32::min).ceil().max(0.0) as usize).max(j0);
            let r1 = (ys.iter().copied().fold(f32::NEG_INFINITY, f32::max).floor().max(-1.0) as isize).min(j1 as isize);
            if r1 < r0 as isize || i1 < i0 {
                continue;
            }
            for j in r0..=r1 as usize {
                for i in i0..=i1 {
                    let (dx, dy) = (i as f32 - a.0, j as f32 - a.1);
                    let l1 = (dx * v1.1 - v1.0 * dy) / den;
                    let l2 = (v0.0 * dy - dx * v0.1) / den;
                    let l0 = 1.0 - l1 - l2;
                    const EPS: f32 = -1e-5;
                    if l0 < EPS || l1 < EPS || l2 < EPS {
                        continue;
                    }
                    let z = l0 * p[0].z + l1 * p[1].z + l2 * p[2].z;
                    let cell = &mut rows[(j - j0) * res + i];
                    if z > cell.z {
                        *cell = Hit { z, tri: t, b: [l1, l2] };
                    }
                }
            }
        }
    });
    out
}

/// For each depth buffer sample, the nearest one a triangle covers (itself when one does), by a breadth-first walk out from the
/// hits: a hole takes the height and colour of the ground at its edge.
fn nearest_hit(hits: &[Hit], res: usize) -> Vec<usize> {
    let mut near = vec![usize::MAX; hits.len()];
    let mut queue = std::collections::VecDeque::new();
    for (k, h) in hits.iter().enumerate() {
        if h.tri != u32::MAX {
            near[k] = k;
            queue.push_back(k);
        }
    }
    while let Some(k) = queue.pop_front() {
        let (i, j) = (k % res, k / res);
        let mut visit = |m: usize| {
            if near[m] == usize::MAX {
                near[m] = near[k];
                queue.push_back(m);
            }
        };
        if i > 0 {
            visit(k - 1);
        }
        if i + 1 < res {
            visit(k + 1);
        }
        if j > 0 {
            visit(k - res);
        }
        if j + 1 < res {
            visit(k + res);
        }
    }
    near
}

/// The colour (0 to 255, sRGB) at a hit: its material's factor times its picture through the UVs.
fn colour(model: &Model, h: &Hit) -> [f32; 3] {
    let t = h.tri as usize;
    let tri = model.triangles[t];
    let m = &model.materials[usize::from(model.material_of[t])];
    let factor = m.factor.map(linear_to_srgb);
    let Some(p) = m.picture else { return factor.map(|f| f * 255.0) };
    let [u0, u1, u2] = tri.map(|v| model.uvs[v as usize]);
    let l0 = 1.0 - h.b[0] - h.b[1];
    let u = l0 * u0[0] + h.b[0] * u1[0] + h.b[1] * u2[0];
    let v = l0 * u0[1] + h.b[0] * u1[1] + h.b[1] * u2[1];
    let c = model.pictures[p].at(u, v);
    [c[0] * factor[0], c[1] * factor[1], c[2] * factor[2]]
}

/// A linear colour channel (0 to 1) as sRGB (0 to 1).
fn linear_to_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Values that mix: heights and colours.
trait Mix: Copy + Send + Sync {
    fn zero() -> Self;
    fn add(self, other: Self, w: f32) -> Self;
    fn scale(self, w: f32) -> Self;
}

impl Mix for f32 {
    fn zero() -> f32 {
        0.0
    }
    fn add(self, o: f32, w: f32) -> f32 {
        self + o * w
    }
    fn scale(self, w: f32) -> f32 {
        self * w
    }
}

impl Mix for [f32; 3] {
    fn zero() -> [f32; 3] {
        [0.0; 3]
    }
    fn add(self, o: [f32; 3], w: f32) -> [f32; 3] {
        [self[0] + o[0] * w, self[1] + o[1] * w, self[2] + o[2] * w]
    }
    fn scale(self, w: f32) -> [f32; 3] {
        self.map(|v| v * w)
    }
}

/// The depth buffer's `res` square down to the area's `n`: each area sample the [1 2 1] mix of the depth buffer's about it.
fn down<T: Mix>(hi: &[T], res: usize, n: usize, f: impl Fn(T) -> T + Sync) -> Vec<T> {
    (0..n * n)
        .into_par_iter()
        .map(|k| {
            let (ci, cj) = ((k % n) * SUPER, (k / n) * SUPER);
            let (mut sum, mut wsum) = (T::zero(), 0.0);
            for dj in -1isize..=1 {
                for di in -1isize..=1 {
                    let (i, j) = (ci as isize + di, cj as isize + dj);
                    if i < 0 || j < 0 || i as usize >= res || j as usize >= res {
                        continue;
                    }
                    let w = ((2 - di.abs()) * (2 - dj.abs())) as f32;
                    sum = sum.add(f(hi[j as usize * res + i as usize]), w);
                    wsum += w;
                }
            }
            sum.scale(1.0 / wsum)
        })
        .collect()
}

/// The offsets of a disc `radius` samples across.
fn disc(radius: f32) -> Vec<(isize, isize)> {
    let r = radius.floor() as isize;
    let mut out = Vec::new();
    for dj in -r..=r {
        for di in -r..=r {
            if ((di * di + dj * dj) as f32) <= radius * radius {
                out.push((di, dj));
            }
        }
    }
    out
}

/// The lowest (`low`) or highest value within a disc about each sample.
fn extreme(v: &[f32], n: usize, radius: f32, low: bool) -> Vec<f32> {
    let disc = disc(radius);
    (0..n * n)
        .into_par_iter()
        .map(|k| {
            let (i, j) = ((k % n) as isize, (k / n) as isize);
            let mut best = if low { f32::INFINITY } else { f32::NEG_INFINITY };
            for &(di, dj) in &disc {
                let (a, b) = (i + di, j + dj);
                if a < 0 || b < 0 || a as usize >= n || b as usize >= n {
                    continue;
                }
                let x = v[b as usize * n + a as usize];
                best = if low { best.min(x) } else { best.max(x) };
            }
            best
        })
        .collect()
}

/// Grey-scale erosion: the lowest within the disc.
pub(super) fn erode(v: &[f32], n: usize, radius: f32) -> Vec<f32> {
    extreme(v, n, radius, true)
}

/// Grey-scale dilation: the highest within the disc.
pub(super) fn dilate(v: &[f32], n: usize, radius: f32) -> Vec<f32> {
    extreme(v, n, radius, false)
}

/// A Gaussian blur of an `n` square, `sigma` samples wide, its edges held (rows, then columns).
pub(super) fn blur(v: &[f32], n: usize, sigma: f32) -> Vec<f32> {
    let r = (3.0 * sigma).ceil() as isize;
    let w: Vec<f32> = (-r..=r).map(|d| (-((d * d) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let pass = |src: &[f32], along_rows: bool| -> Vec<f32> {
        (0..n * n)
            .into_par_iter()
            .map(|k| {
                let (i, j) = ((k % n) as isize, (k / n) as isize);
                let (mut s, mut ws) = (0.0, 0.0);
                for d in -r..=r {
                    let (a, b) = if along_rows { (i + d, j) } else { (i, j + d) };
                    if a < 0 || b < 0 || a as usize >= n || b as usize >= n {
                        continue;
                    }
                    let wk = w[(d + r) as usize];
                    s += src[b as usize * n + a as usize] * wk;
                    ws += wk;
                }
                s / ws
            })
            .collect()
    };
    pass(&pass(v, true), false)
}

/// Each sample's slope (degrees) from its neighbours' heights.
pub(super) fn slopes(h: &[f32], n: usize) -> Vec<f32> {
    (0..n * n)
        .into_par_iter()
        .map(|k| {
            let (i, j) = (k % n, k / n);
            let at = |i: usize, j: usize| h[j * n + i];
            let (il, ir) = (i.saturating_sub(1), (i + 1).min(n - 1));
            let (jd, ju) = (j.saturating_sub(1), (j + 1).min(n - 1));
            let gx = (at(ir, j) - at(il, j)) / ((ir - il).max(1) as f32 * SPACING);
            let gy = (at(i, ju) - at(i, jd)) / ((ju - jd).max(1) as f32 * SPACING);
            gx.hypot(gy).atan().to_degrees()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::glb::read::{Material, Model};

    #[test]
    fn a_flat_topped_grey_house_comes_off_and_a_round_boulder_stays() {
        let n = 81;
        let grey = [120.0, 115.0, 110.0];
        let at = |k: usize| ((k % n) as f32 - 40.0, (k / n) as f32 - 40.0);
        // a 20 by 20 sample (12.5 m) flat roof 5 m up; then a dome 20 samples across, 5 m high
        let house: Vec<f32> = (0..n * n).map(|k| if at(k).0.abs() <= 10.0 && at(k).1.abs() <= 10.0 { 5.0 } else { 0.0 }).collect();
        let dome: Vec<f32> = (0..n * n).map(|k| (5.0 * (1.0 - (at(k).0.powi(2) + at(k).1.powi(2)) / 100.0)).max(0.0)).collect();
        let (flat, thing, hit, colour) = (vec![0.0; n * n], vec![0u8; n * n], vec![true; n * n], vec![grey; n * n]);
        assert_eq!(wide_roofs(&thing, &house, &flat, &hit, &colour, n).len(), 21 * 21);
        assert!(wide_roofs(&thing, &dome, &flat, &hit, &colour, n).is_empty());
        let green = vec![[90.0, 120.0, 60.0]; n * n];
        assert!(wide_roofs(&thing, &house, &flat, &hit, &green, n).is_empty());
    }

    /// A model of two triangles making a square `side` across at height `z`, with a sloping roof of `peak` over its middle.
    fn square(side: f32, z: f32) -> Model {
        let s = side / 2.0;
        Model {
            positions: vec![Vec3::new(-s, -s, z), Vec3::new(s, -s, z), Vec3::new(s, s, z), Vec3::new(-s, s, z)],
            uvs: vec![[0.0; 2]; 4],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            material_of: vec![0, 0],
            materials: vec![Material { factor: [0.2, 0.5, 0.1], picture: None }],
            pictures: vec![],
        }
    }

    #[test]
    fn the_footprint_is_the_base_less_its_rim_not_what_hangs_past_it() {
        let mut p = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 0.0), Vec3::new(5.0, 5.0, 1.0)];
        // A tree hanging 3 units past the base's east side, high up.
        p.push(Vec3::new(13.0, 5.0, 2.0));
        let (x0, y0, side, zmin, zmax) = footprint(&p).unwrap();
        assert!((side - 9.8).abs() < 1e-4, "{side}");
        assert!((x0 - 0.1).abs() < 1e-4 && (y0 - 0.1).abs() < 1e-4, "{x0} {y0}");
        assert_eq!((zmin, zmax), (0.0, 2.0));
    }

    #[test]
    fn the_depth_buffer_keeps_the_highest_triangle_and_skips_upright_ones() {
        let mut m = square(2.0, 0.0);
        // A second, higher square over the west half, and an upright face (a diorama's side) that covers nothing from above.
        let b = m.positions.len() as u32;
        m.positions.extend([Vec3::new(-1.0, -1.0, 0.5), Vec3::new(0.0, -1.0, 0.5), Vec3::new(0.0, 1.0, 0.5), Vec3::new(-1.0, 1.0, 0.5)]);
        m.triangles.extend([[b, b + 1, b + 2], [b, b + 2, b + 3]]);
        let c = m.positions.len() as u32;
        m.positions.extend([Vec3::new(0.5, -1.0, 0.0), Vec3::new(0.5, 1.0, 0.0), Vec3::new(0.5, 1.0, 9.0)]);
        m.triangles.push([c, c + 1, c + 2]);
        m.material_of = vec![0; m.triangles.len()];
        let g = Grid { res: 9, x0: -1.0, y0: -1.0, step: 0.25 };
        let hits = raster(&m, g);
        assert!(hits.iter().all(|h| h.tri != u32::MAX), "every sample is covered");
        for j in 0..9 {
            for i in 0..9 {
                let want = if i <= 4 { 0.5 } else { 0.0 };
                assert!((hits[j * 9 + i].z - want).abs() < 1e-6, "({i}, {j}): {}", hits[j * 9 + i].z);
            }
        }
    }

    #[test]
    fn holes_take_the_nearest_hit() {
        let mut hits = vec![NONE; 25];
        hits[0] = Hit { z: 1.0, tri: 0, b: [0.0; 2] };
        hits[24] = Hit { z: 2.0, tri: 1, b: [0.0; 2] };
        let near = nearest_hit(&hits, 5);
        assert_eq!(near[1], 0);
        assert_eq!(near[23], 24);
        assert_eq!(near[24], 24);
    }

    #[test]
    fn a_flat_model_makes_a_flat_area_of_its_colour() {
        let scan = top_surface(&square(100.0, 3.0), Options { tiles: 2, ..Options::default() }).unwrap();
        let top = &scan.top;
        assert_eq!((top.nx, top.ny), (33, 33));
        assert!(top.height.iter().all(|h| h.abs() < 1e-4));
        assert!(top.hit.iter().all(|&h| h));
        // (the factor is linear: 0.5 is sRGB 188)
        assert_eq!(top.colour[100], [124, 188, 89]);
        assert!((scan.footprint_m - 20.0).abs() < 1e-4);
    }

    #[test]
    fn a_lump_over_a_metre_in_tree_colour_comes_off_the_ground() {
        let n = 33;
        let mut raw = vec![0.0; n * n];
        let mut colour = vec![[120.0, 170.0, 80.0]; n * n];
        for j in 14..19 {
            for i in 14..19 {
                raw[j * n + i] = 5.0;
                colour[j * n + i] = [40.0, 70.0, 35.0];
            }
        }
        let radius = OPENING_M / 2.0 / SPACING;
        let ground = blur(&dilate(&erode(&raw, n, radius), n, radius), n, 1.0);
        assert!(ground[16 * n + 16].abs() < 1e-3, "the opening sees through the lump: {}", ground[16 * n + 16]);
        let k = 16 * n + 16;
        assert_eq!(thing_at(colour[k], raw[k] - ground[k]), 1);
        // Grass that high is a hill, not a tree.
        assert_eq!(thing_at([120.0, 170.0, 80.0], 5.0), 0);
    }

    #[test]
    fn a_grey_dome_in_a_meadow_is_a_boulder_and_a_flat_grey_pad_is_not() {
        // (a dome 5 m across and 2 m high, and a pad as wide standing a metre up, both grey, in green grass)
        let n = 48;
        let at = |k: usize, c: (f32, f32)| ((k % n) as f32 * SPACING - c.0).hypot((k / n) as f32 * SPACING - c.1);
        let (dome, pad) = ((8.0, 15.0), (22.0, 15.0));
        let bump: Vec<f32> = (0..n * n)
            .map(|k| {
                let d = at(k, dome) / 2.5;
                if d < 1.0 {
                    2.0 * (1.0 - d * d)
                } else if at(k, pad) < 2.5 {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        let colour: Vec<[f32; 3]> = (0..n * n).map(|k| if bump[k] > 0.0 { [0.5, 0.5, 0.48] } else { [0.3, 0.5, 0.2] }).collect();
        let found = boulders(&vec![0; n * n], &bump, &vec![true; n * n], &colour, n);
        assert!(!found.is_empty());
        assert!(found.iter().all(|&k| at(k, dome) < 3.5), "{found:?}");
        assert!(found.iter().any(|&k| at(k, dome) < 0.5));
    }
}
