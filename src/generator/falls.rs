// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Falling water (docs/DESIGN-falling-water.md): a curtain down every drop, baked into the tiles.
//!
//! - **Found:** wherever water at one level reaches, across dry ground, water at least [`MIN_DROP`] lower. Each wet sample on its
//!   water's edge that looks across the drop is one column of the curtain; neighbouring columns share their edges. On the way down
//!   the water may cross dry ledges (a cascade): it runs over each as a film and falls again from its edge.
//! - **Drawn:** Draw > Waterfall's lips (the area's `falls`): a column every sample's width along the lip, falling to the side
//!   whose ground is lower, until it lands (on water, or on ground that levels out) or has fallen its `height`.
//! - **Its look:** the shared hak's `ls_fall` material, its own repeating texture scrolled down by the vertex shader `ls_fl_vs`
//!   (the game's clock), stretched with the square root of the distance fallen so the streaks speed up as they fall; foam where
//!   it leaves the lip and where it lands, and a foam apron on the water at its foot (`ls_flf_fs`). Two-sided, so it shows from
//!   behind. Tinted by the area's water colour (Atmosphere). `LS_FALL_LOOK=stock` draws the base game's flipbook instead.
//! - **Around it:** spray from the Ambience `waterfall` kind at its foot, and a looping stock sound there ([`sounds`]).
//!
//! Render only: the walkmesh is the ground's (the rock under a curtain is already too steep to walk).

use super::{TILE, heightmap};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A drop shorter than this (m) between two waters is a step in a stream, not a fall.
pub const MIN_DROP: f32 = 1.0;
/// How far across (m) a column looks for where it lands.
const REACH: f32 = 40.0;
/// March step (m).
const STEP: f32 = 0.05;
/// Ground this far over the water (m) in its way is a bank: no fall there (a lower rim spills over).
const BANK: f32 = 0.1;
/// Where the ground drops this far under the water (m), the water leaves it and falls.
const BRINK: f32 = 0.3;
/// Speed (m/s) the water leaves an edge at, and how far (m) the curtain stands off the rock it runs down.
const LIP_SPEED: f32 = 1.1;
const OFF_ROCK: f32 = 0.12;
/// How far (m) a column runs on over a dry ledge before it is taken as dry ground, not a cascade.
const LEDGE_MAX: f32 = 4.0;
/// A drawn fall lands where the ground stays within LAND_LEVEL a metre of level for [`LAND_RUN`] m.
const LAND_LEVEL: f32 = 0.25;
const LAND_RUN: f32 = 1.0;
/// How far (m) either side of a column's line the rock it runs down is looked at: a sample's half width and the fringe, so
/// the curtain's sides stand off a side wall too.
const BESIDE: f32 = 0.85;
/// How far (m) the curtain starts back over the upper water and runs on into the lower, hiding both joins; how deep (m) under
/// the upper water its back edge starts.
const OVERLAP: f32 = 0.3;
const SINK: f32 = 0.08;
/// How far (m) at most the falling sheet bulges out from the line it falls on.
const BULGE: f32 = 0.22;
/// Rows of a column.
pub const ROWS: usize = 40;
/// The flow texture: metres across a repeat, and how its coordinate runs down (repeats per square-root metre fallen).
const FLOW_ACROSS: f32 = 3.0;
const FLOW_DOWN: f32 = 0.8;
/// The foam apron on the water at a fall's foot: how far out (m), in how many rows, and how its texture slows (repeats a metre).
const APRON: f32 = 2.2;
const APRON_ROWS: usize = 4;
const APRON_RUN: f32 = 1.4;
/// The spray rim around a fall's foot: how far out and up (m) it leans, in how many rows.
const PLUME_OUT: f32 = 0.6;
const PLUME_UP: f32 = 0.8;
const PLUME_ROWS: usize = 3;
/// How wide (m) the fringe fading out each side of a fall is.
const FRINGE: f32 = 0.9;
/// One spray placement every this many metres along a lip.
const SPRAY_EVERY: f32 = 2.5;
/// A fall at least this wide (m) gets the large stock sound.
const LARGE_SOUND: f32 = 4.0;
/// A sound the builder placed within this far (m) of a fall's foot stands for its own.
pub const OWN_SOUND_REACH: f32 = 8.0;

/// Whether `LS_FALL_DEBUG_BAR` asks for the debug texture ([`flow_texture`]).
pub fn debug_bar() -> bool {
    std::env::var_os("LS_FALL_DEBUG_BAR").is_some()
}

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

/// The shared hak's materials for the flow look (curtain, and the fringe at its sides), their textures and their shaders.
pub const FLOW_MTR: &str = "ls_fall";
pub const FLOW_TEXTURE: &str = "ls_fallw";
pub const FRINGE_MTR: &str = "ls_fallf";
pub const FRINGE_TEXTURE: &str = "ls_fallfw";
pub const FLOW_VS: &str = "ls_fl_vs";
pub const FLOW_FS: &str = "ls_flf_fs";
/// The base game's waterfall texture the stock look uses.
pub const STOCK_TEXTURE: &str = "trs02_wtfall01";
/// The stock sounds (blueprints): a narrow fall's and a wide one's.
pub const SOUND_SMALL: &str = "waterfallsmal";
pub const SOUND_LARGE: &str = "waterfalllarge";

/// One column's line down the fall: `ROWS` points (area metres), each one's distance along it (m), where along it the water
/// first leaves an edge and where it lands, where along it it leaves each ledge's edge (`launches`, the first the brink) and
/// lands on each ledge (`ledges`), and where it lands (on water: `wet`; a drawn fall on level ground: `grounded`).
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub points: Vec<[f32; 3]>,
    pub along: Vec<f32>,
    pub brink: f32,
    pub land: f32,
    pub launches: Vec<f32>,
    pub ledges: Vec<f32>,
    pub foot: [f32; 3],
    pub wet: bool,
    pub grounded: bool,
    /// The way it falls (unit, across the ground).
    pub dir: [f32; 2],
}

/// How a column may end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ends {
    /// Found from the water: only on water at least MIN_DROP under `top`.
    Water,
    /// Drawn: on lower water, on ground that levels out, or after falling `height` m (0: no limit).
    Drawn { height: f32 },
}

/// The ground and water a column falls over: the area's, or a test's.
pub trait Terrain {
    fn ground(&self, x: f32, y: f32) -> f32;
    fn water(&self, x: f32, y: f32) -> Option<f32>;
    /// Metres between the ground's samples, if it has them (it runs straight between them).
    fn spacing(&self) -> Option<f32> {
        None
    }
    /// The ground as the game draws it, which may stand over [`Terrain::ground`] between its vertices.
    fn drawn(&self, x: f32, y: f32) -> f32 {
        self.ground(x, y)
    }
}

/// The ground as a tile's mesh draws it (mdl.rs `grid`): a vertex every [`super::RENDER_STEP`] at the ground's height, each
/// square cut into two triangles from its south-west corner to its north-east. Where the ground bends between samples (a
/// cliff's foot) its straight sides cut the corner, up to a few tenths of a metre over the samples' own slope.
fn mesh_ground(t: &dyn Terrain, x: f32, y: f32) -> f32 {
    let s = super::RENDER_STEP;
    let (i, j) = ((x / s).floor(), (y / s).floor());
    let (fx, fy) = (x / s - i, y / s - j);
    let h = |a: f32, b: f32| t.ground((i + a) * s, (j + b) * s);
    if fx >= fy {
        h(0.0, 0.0) + (h(1.0, 0.0) - h(0.0, 0.0)) * fx + (h(1.0, 1.0) - h(1.0, 0.0)) * fy
    } else {
        h(0.0, 0.0) + (h(0.0, 1.0) - h(0.0, 0.0)) * fy + (h(1.0, 1.0) - h(0.0, 1.0)) * fx
    }
}

/// The highest ground on the straight line from `a` to `b`: at both ends and wherever it crosses a line of samples, so a sill
/// a sample wide is never stepped over.
fn peak(t: &dyn Terrain, a: [f32; 2], b: [f32; 2]) -> f32 {
    let mut top = t.ground(a[0], a[1]).max(t.ground(b[0], b[1]));
    if let Some(s) = t.spacing() {
        for c in 0..2 {
            let (lo, hi) = (a[c].min(b[c]), a[c].max(b[c]));
            let mut k = (lo / s).ceil();
            while k * s <= hi && hi > lo {
                let f = (k * s - a[c]) / (b[c] - a[c]);
                top = top.max(t.ground(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f));
                k += 1.0;
            }
        }
    }
    top
}

impl Terrain for heightmap::Heightmap {
    fn ground(&self, x: f32, y: f32) -> f32 {
        self.at(x, y)
    }
    fn water(&self, x: f32, y: f32) -> Option<f32> {
        self.surface_at(x, y)
    }
    fn spacing(&self) -> Option<f32> {
        Some(self.spacing)
    }
    fn drawn(&self, x: f32, y: f32) -> f32 {
        self.at(x, y).max(mesh_ground(self, x, y))
    }
}

/// The column from area point `start` (on the water, or on a drawn lip) the way `dir` (unit), its water at `top`.
pub fn march(t: &dyn Terrain, start: [f32; 2], dir: [f32; 2], top: f32, ends: Ends) -> Option<Column> {
    let at = |d: f32| [start[0] + dir[0] * d, start[1] + dir[1] * d];
    // The lowest the water may run at `d`: off the highest rock across its width, as the game draws it.
    let side = [-dir[1], dir[0]];
    let floor = |d: f32| {
        let [x, y] = at(d);
        [-1.0, -0.5, 0.0, 0.5, 1.0].iter().map(|k| t.drawn(x + side[0] * k * BESIDE, y + side[1] * k * BESIDE)).fold(f32::MIN, f32::max)
            + OFF_ROCK
    };
    let mut line: Vec<[f32; 3]> = Vec::new();
    let mut dist: Vec<f32> = Vec::new();
    // Back over the upper water (or the lip), rising out of it: its back edge under the surface, so no hard line shows there.
    let mut d = -OVERLAP;
    while d < -1e-4 {
        let [x, y] = at(d);
        line.push([x, y, top + 0.02 + d / OVERLAP * SINK]);
        dist.push(d);
        d += STEP;
    }
    let (mut brink, mut land, mut foot) = (None, None, None);
    let mut grounded = false;
    // The water: on its shelf until the first edge, then thrown, landing on rock or a ledge and thrown again from its edge.
    let mut z = top + 0.02;
    let mut flight: Option<(f32, f32)> = None;
    let (mut ledge, mut level_run) = (0.0f32, 0.0f32);
    let (mut launches, mut ledges) = (Vec::new(), Vec::new());
    let mut d = 0.0;
    while d <= REACH {
        let [x, y] = at(d);
        let g = t.ground(x, y);
        let water = t.water(x, y);
        if brink.is_none() {
            if (if d > 0.0 { peak(t, at(d - STEP), [x, y]) } else { g }) > top + BANK {
                return None;
            }
            // (on dry ground past the water's edge: the bed under the upper water is no brink)
            if g < top - BRINK && water.is_none_or(|l| l < top - MIN_DROP) {
                brink = Some(d);
                launches.push(d);
                flight = Some((d, z));
            }
        } else {
            let lower = water.filter(|&l| l < top - MIN_DROP);
            if water.is_some() && lower.is_none() && ends == Ends::Water {
                return None;
            }
            match flight {
                Some((d0, z0)) => {
                    let s = (d - d0) / LIP_SPEED;
                    z = z0 - 4.9 * s * s;
                    let f = floor(d);
                    if z < f {
                        z = f;
                        flight = None;
                        // (landing on a ledge, not on the steep rock it then runs down)
                        let [ax, ay] = at(d + STEP);
                        if (t.ground(ax, ay) - g).abs() < STEP && lower.is_none() {
                            ledges.push(d);
                        }
                    }
                }
                None => {
                    // On rock or a ledge: a rise it can't climb holds it back; over its edge it falls again.
                    if g + OFF_ROCK > z + BANK {
                        return None;
                    }
                    let steep = z - floor(d) > STEP;
                    z = floor(d);
                    let [ax, ay] = at(d + STEP);
                    let ahead = t.ground(ax, ay);
                    if ahead < g - STEP * 0.5 {
                        // (thrown on as fast as it ran down the rock behind, so the line bends smoothly, with no kink)
                        let [bx, by] = at(d - STEP);
                        let behind = (t.ground(bx, by) - g) / STEP;
                        let lead = behind.max(0.0) * LIP_SPEED * LIP_SPEED / 9.8;
                        flight = Some((d - lead, z + 4.9 * (lead / LIP_SPEED).powi(2)));
                        // (the edge of a ledge: not the steep rock it runs down, where it leaves the rock at every step)
                        if behind < 1.0 {
                            launches.push(d);
                        }
                    }
                    // A level stretch: a ledge (found falls), or where a drawn fall lands.
                    if steep && (ahead - g).abs() < STEP * 0.5 && lower.is_none() {
                        ledges.push(d);
                    }
                    if (ahead - g).abs() < LAND_LEVEL * STEP {
                        ledge += STEP;
                        level_run += STEP;
                    } else {
                        level_run = 0.0;
                    }
                    if ends == Ends::Water && ledge > LEDGE_MAX {
                        return None;
                    }
                    if matches!(ends, Ends::Drawn { .. }) && top - z >= MIN_DROP && level_run >= LAND_RUN {
                        // (where the level ground begins; on to where the water is down on it, past the rock the game
                        // draws over a cliff's foot)
                        let back = d - LAND_RUN;
                        let [bx, by] = at(back);
                        let low = t.ground(bx, by) + OFF_ROCK + 0.05;
                        let back = dist.iter().zip(&line).find(|(e, p)| **e >= back - 1e-4 && p[2] <= low).map_or(back, |(e, _)| *e);
                        let [fx, fy] = at(back);
                        land = Some(back);
                        foot = Some(([fx, fy, t.ground(fx, fy)], false));
                        grounded = true;
                        // (the line ends where it landed)
                        while dist.last().is_some_and(|&e| e > back + 1e-4) {
                            dist.pop();
                            line.pop();
                        }
                        break;
                    }
                }
            }
            // Landed in lower water: once down to it, not where it first passes over it.
            if let Some(l) = lower
                && (flight.is_none() || z <= l + 0.02)
            {
                land = Some(d);
                foot = Some(([x, y, l], true));
                line.push([x, y, l + 0.02]);
                dist.push(d);
                break;
            }
            if let Ends::Drawn { height } = ends
                && height > 0.0
                && top - z >= height
            {
                z = top - height;
                land = Some(d);
                foot = Some(([x, y, z], false));
                line.push([x, y, z]);
                dist.push(d);
                break;
            }
        }
        line.push([x, y, z]);
        dist.push(d);
        d += STEP;
    }
    let (brink, land, (foot, wet)) = (brink?, land?, foot?);
    if top - foot[2] < MIN_DROP {
        return None;
    }
    // Never under the water it lands in (the rock it ran down may go deeper), and a little on into it.
    if wet {
        for p in &mut line {
            p[2] = p[2].max(foot[2] + 0.02);
        }
        let mut d = land + STEP;
        while d <= land + OVERLAP {
            let [x, y] = at(d);
            line.push([x, y, foot[2] + 0.02]);
            dist.push(d);
            d += STEP;
        }
    } else if grounded {
        // (on down onto the ground it lands on and a little along it, under its foam, so it meets the ground)
        let mut d = land + STEP;
        while d <= land + OVERLAP {
            let [x, y] = at(d);
            line.push([x, y, t.drawn(x, y) + 0.05]);
            dist.push(d);
            d += STEP;
        }
    }
    // Bulges out from the rock as it falls, unevenly across and down, so the sheet isn't one flat plane; none at its ends.
    let lateral = start[0] * side[0] + start[1] * side[1];
    for (p, &e) in line.iter_mut().zip(&dist) {
        let ease = smooth((e - brink) / 0.8) * smooth((land - e) / 0.8);
        if ease > 0.0 {
            let out = BULGE * ease * wave(lateral / 1.3, e / 2.2);
            p[0] += dir[0] * out;
            p[1] += dir[1] * out;
        }
    }
    if line.len() < 2 {
        return None;
    }
    let mut along = vec![-OVERLAP];
    for w in line.windows(2) {
        let s = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt();
        along.push(along.last().copied().unwrap_or(0.0) + s);
    }
    // Where along the line the brink and the landing are.
    let along_at = |d: f32| {
        let k = dist.iter().position(|&e| e >= d - 1e-4).unwrap_or(dist.len() - 1);
        along[k]
    };
    let (brink_along, land_along) = (along_at(brink), along_at(land));
    // (a ledge's landing the curtain's last rock: not the water it lands in)
    let launches = launches.into_iter().map(along_at).collect();
    let ledges = ledges.into_iter().filter(|&e| e < land - 1e-4).map(along_at).collect();
    let (first, total) = (along[0], *along.last()?);
    let mut points = Vec::with_capacity(ROWS);
    let mut at_rows = Vec::with_capacity(ROWS);
    let mut k = 0;
    for r in 0..ROWS {
        let want = first + (total - first) * r as f32 / (ROWS - 1) as f32;
        while k + 2 < along.len() && along[k + 1] < want {
            k += 1;
        }
        let f = ((want - along[k]) / (along[k + 1] - along[k]).max(1e-6)).clamp(0.0, 1.0);
        points.push(std::array::from_fn(|c| line[k][c] + (line[k + 1][c] - line[k][c]) * f));
        at_rows.push(want);
    }
    Some(Column { points, along: at_rows, brink: brink_along, land: land_along, launches, ledges, foot, wet, grounded, dir })
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth value noise, 0 to 1, a lattice point every unit.
fn wave(x: f32, y: f32) -> f32 {
    let h = |a: f32, b: f32| {
        let n = (a as i64).wrapping_mul(374_761_393) ^ (b as i64).wrapping_mul(668_265_263);
        let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        ((n ^ (n >> 16)) & 0xffff) as f32 / 65535.0
    };
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (smooth(x - xi), smooth(y - yi));
    let row = |b: f32| h(xi, b) + (h(xi + 1.0, b) - h(xi, b)) * fx;
    row(yi) + (row(yi + 1.0) - row(yi)) * fy
}

const DIRS: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// The found column from wet sample (i, j) out across its dry neighbour (i + d.0, j + d.1), if it falls to lower water.
pub fn found(hm: &heightmap::Heightmap, i: i64, j: i64, d: (i64, i64)) -> Option<Column> {
    let top = hm.surface_level(i, j)?;
    if hm.surface_level(i + d.0, j + d.1).is_some() {
        return None;
    }
    let s = hm.spacing;
    march(hm, [i as f32 * s, j as f32 * s], [d.0 as f32, d.1 as f32], top, Ends::Water)
}

/// A drawn fall's lip, a point every `spacing` m along it, with the way it falls there (unit): to the side whose ground is
/// lower, the same side all along; and its water's level: the water's at the lip, else 4 cm over the ground's.
pub fn lip_points(t: &dyn Terrain, fall: &heightmap::Fall, spacing: f32) -> Vec<([f32; 2], [f32; 2], f32)> {
    let mut pts = Vec::new();
    for w in fall.lip.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if len < 1e-4 {
            continue;
        }
        let n = (len / spacing).round().max(1.0) as usize;
        let normal = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
        for k in 0..n {
            let f = (k as f32 + 0.5) / n as f32;
            pts.push(([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f], normal));
        }
    }
    // The lower side, by the ground 2 m out either way along the lip.
    let lower: f32 =
        pts.iter().map(|(p, n)| t.ground(p[0] - n[0] * 2.0, p[1] - n[1] * 2.0) - t.ground(p[0] + n[0] * 2.0, p[1] + n[1] * 2.0)).sum();
    let sign = if lower > 0.0 { 1.0 } else { -1.0 };
    pts.into_iter()
        .map(|(p, n)| {
            let top = t.water(p[0], p[1]).unwrap_or_else(|| t.ground(p[0], p[1]) + 0.04);
            (p, [n[0] * sign, n[1] * sign], top)
        })
        .collect()
}

/// A drawn fall's columns, along its lip: each point, and its column (None where the water can't fall there).
fn drawn(t: &dyn Terrain, fall: &heightmap::Fall, spacing: f32) -> Vec<([f32; 2], Option<Column>)> {
    lip_points(t, fall, spacing).into_iter().map(|(p, n, top)| (p, march(t, p, n, top, Ends::Drawn { height: fall.height }))).collect()
}

/// Triangles as corner lists (tile-centred, as the model's meshes are), their texture coordinates (the second: metres from the
/// brink, and to the landing, negative on the apron) and their normals.
#[derive(Default)]
pub struct Mesh {
    pub corners: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub uvs1: Vec<[f32; 2]>,
    pub normals: Vec<[f32; 3]>,
}

/// A tile's curtain, and the fringe along its sides (its own material).
#[derive(Default)]
pub struct Curtain {
    pub main: Mesh,
    pub fringe: Mesh,
}

/// Quads between two lines of points, `a` and `b` (in that order they face out from the rock, or up), each corner's coordinates
/// from `uv` (whether it is on `a`, its row); both sides when `two`.
fn strip(out: &mut Mesh, a: &[[f32; 3]], b: &[[f32; 3]], uv: &dyn Fn(bool, usize) -> ([f32; 2], [f32; 2]), origin: [f32; 3], two: bool) {
    // Each row's normal from the rows either side of it, so the light changes smoothly where the water bends over a ledge.
    let last = a.len() - 1;
    let normals: Vec<[f32; 3]> = (0..=last)
        .map(|r| {
            let (p, q) = (r.saturating_sub(1), (r + 1).min(last));
            let down = [0, 1, 2].map(|c| (a[q][c] + b[q][c] - a[p][c] - b[p][c]) / 2.0);
            let n = normal(a[r], b[r], [0, 1, 2].map(|c| b[r][c] + down[c]));
            if n == [0.0; 3] { [0.0, 0.0, 1.0] } else { n }
        })
        .collect();
    for r in 0..last {
        let quad = [(a[r], true, r), (b[r], false, r), (b[r + 1], false, r + 1), (a[r + 1], true, r + 1)];
        let sides: &[([[usize; 3]; 2], f32)] = &[([[0, 1, 2], [0, 2, 3]], 1.0), ([[0, 2, 1], [0, 3, 2]], -1.0)];
        for (tris, sign) in &sides[..if two { 2 } else { 1 }] {
            for tri in tris {
                for &k in tri {
                    let (pt, on_a, row) = quad[k];
                    let (t0, t1) = uv(on_a, row);
                    out.corners.push([pt[0] - origin[0], pt[1] - origin[1], pt[2] - origin[2]]);
                    out.uvs.push(t0);
                    out.uvs1.push(t1);
                    out.normals.push(normals[row].map(|v| v * sign));
                }
            }
        }
    }
}

fn normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l < 1e-9 { [0.0; 3] } else { n.map(|v| v / l) }
}

/// One column's part of the curtain, `left` and `right` its neighbours along the lip (left: across the flow, to its left),
/// `half` half its width, `lateral` its place along the lip (m).
fn emit(
    c: &mut Curtain,
    me: &Column,
    left: Option<&Column>,
    right: Option<&Column>,
    half: f32,
    lateral: f32,
    look: Look,
    origin: [f32; 3],
) {
    let side = [-me.dir[1], me.dir[0]];
    let edge = |other: Option<&Column>, k: f32| -> Vec<[f32; 3]> {
        (0..ROWS)
            .map(|r| match other {
                Some(o) => std::array::from_fn(|q| (me.points[r][q] + o.points[r][q]) / 2.0),
                None => {
                    // (a fall's own side wavers in and out down the fall, so its sides don't run parallel)
                    let p = me.points[r];
                    let w = k * half * (1.0 - 0.6 * wave(lateral + k * 17.0, me.along[r] / 1.6));
                    [p[0] + side[0] * w, p[1] + side[1] * w, p[2]]
                }
            })
            .collect()
    };
    let (l, r) = (edge(left, 1.0), edge(right, -1.0));
    let (ul, ur) = (lateral + half, lateral - half);
    let total = me.along[ROWS - 1] - me.along[0];
    let v = |row: usize| -(me.along[row].max(0.0) + 0.25).sqrt() * FLOW_DOWN;
    // (from the nearest edge it leaves, and to its landing or, nearer, a ledge it lands on: the shader's foam)
    let second = |row: usize| {
        let a = me.along[row];
        let lip = me.launches.iter().map(|&l| a - l).min_by(|p, q| p.abs().total_cmp(&q.abs())).unwrap_or(a - me.brink);
        let land = me.ledges.iter().map(|&l| (a - l).abs()).fold(me.land - a, f32::min);
        [lip, land]
    };
    let uv = |on_left: bool, row: usize| -> ([f32; 2], [f32; 2]) {
        let u = if on_left { ul } else { ur };
        match look {
            Look::Flow => ([u / FLOW_ACROSS, v(row)], second(row)),
            Look::Stock => ([if on_left { 0.0 } else { 1.0 }, 1.0 - (me.along[row] - me.along[0]) / total.max(1e-3)], second(row)),
        }
    };
    strip(&mut c.main, &l, &r, &uv, origin, true);
    // The foam apron on the water it lands in (or on the ground a drawn fall lands on).
    if (me.wet || me.grounded) && look == Look::Flow {
        let lift = if me.wet { 0.03 } else { 0.05 };
        let foot_row = (0..ROWS).rev().find(|&k| me.along[k] <= me.land + 1e-4).unwrap_or(ROWS - 1);
        let ring = |e: &[[f32; 3]]| -> Vec<[f32; 3]> {
            (0..=APRON_ROWS)
                .map(|k| {
                    let d = APRON * k as f32 / APRON_ROWS as f32;
                    let p = e[foot_row];
                    [p[0] + me.dir[0] * d, p[1] + me.dir[1] * d, me.foot[2] + lift]
                })
                .collect()
        };
        let (la, ra) = (ring(&l), ring(&r));
        let v0 = v(foot_row);
        // (its first coordinate 100 inside the fall and 101 at a side with no column beyond: the shader fades it out there)
        let apron_uv = |on_left: bool, row: usize| -> ([f32; 2], [f32; 2]) {
            let d = APRON * row as f32 / APRON_ROWS as f32;
            let (u, open) = if on_left { (ul, left.is_none()) } else { (ur, right.is_none()) };
            ([u / FLOW_ACROSS, v0 - d * APRON_RUN], [if open { 101.0 } else { 100.0 }, -d - 0.01])
        };
        // (seen from above the flow's left comes first)
        strip(&mut c.main, &la, &ra, &apron_uv, origin, false);
        // Spray thrown up and out around the impact: a ragged rim leaning out from the foot, its foam thinning upwards.
        let rim = |e: &[[f32; 3]]| -> Vec<[f32; 3]> {
            (0..=PLUME_ROWS)
                .map(|k| {
                    let t = k as f32 / PLUME_ROWS as f32;
                    let p = e[foot_row];
                    let out = 0.1 + PLUME_OUT * t;
                    [p[0] + me.dir[0] * out, p[1] + me.dir[1] * out, me.foot[2] + lift + PLUME_UP * t]
                })
                .collect()
        };
        let (lp, rp) = (rim(&l), rim(&r));
        let plume_uv = |on_left: bool, row: usize| -> ([f32; 2], [f32; 2]) {
            let t = row as f32 / PLUME_ROWS as f32;
            let (u, open) = if on_left { (ul, left.is_none()) } else { (ur, right.is_none()) };
            ([u / FLOW_ACROSS * 1.7, v0 + t * 0.6], [if open { 101.0 } else { 100.0 }, -0.3 - 1.7 * t])
        };
        strip(&mut c.main, &lp, &rp, &plume_uv, origin, true);
    }
    // A side with no column beyond it: a fringe fading out (its texture's alpha runs 0 to 1 across u).
    if look == Look::Flow {
        for (k, nb, inner) in [(1.0f32, left, &l), (-1.0, right, &r)] {
            if nb.is_some() {
                continue;
            }
            // (wider lower down, as the water spreads; its u kept off the texture's wrap, which drew a line down the join)
            let outer: Vec<[f32; 3]> = inner
                .iter()
                .enumerate()
                .map(|(r, p)| {
                    let w =
                        k * FRINGE * (0.4 + 0.9 * wave(lateral - k * 31.0, me.along[r] / 1.3)) * (0.6 + 0.8 * r as f32 / (ROWS - 1) as f32);
                    [p[0] + side[0] * w, p[1] + side[1] * w, p[2]]
                })
                .collect();
            // (no foam on the fringe: stretched across it, the foam's noise drew sideways smears)
            let fuv = |is_outer: bool, row: usize| {
                let [lip, land] = second(row);
                ([if is_outer { 0.02 } else { 0.98 }, v(row)], [lip.max(1.5), if land >= 0.0 { land + 3.0 } else { land }])
            };
            if k > 0.0 {
                strip(&mut c.fringe, &outer, inner, &fuv, origin, true);
            } else {
                strip(&mut c.fringe, inner, &outer, &|on_inner, row| fuv(!on_inner, row), origin, true);
            }
        }
    }
}

/// The samples standing in tile (tx, ty).
fn tile_samples(hm: &heightmap::Heightmap, tx: usize, ty: usize) -> impl Iterator<Item = (i64, i64)> + use<> {
    let s = hm.spacing;
    let (x0, y0) = (tx as f32 * TILE, ty as f32 * TILE);
    let first = |a: f32| (a / s).ceil() as i64;
    let (i0, i1, j0, j1) = (first(x0), first(x0 + TILE), first(y0), first(y0 + TILE));
    (j0..j1).flat_map(move |j| (i0..i1).map(move |i| (i, j)))
}

fn in_tile(p: [f32; 2], tx: usize, ty: usize) -> bool {
    let (x0, y0) = (tx as f32 * TILE, ty as f32 * TILE);
    p[0] >= x0 && p[0] < x0 + TILE && p[1] >= y0 && p[1] < y0 + TILE
}

/// A drawn fall's columns' neighbours: for column `k`, (left of its flow, right of it, whether the lip runs to the left).
fn drawn_sides(cols: &[([f32; 2], Option<Column>)], k: usize) -> (Option<&Column>, Option<&Column>, bool) {
    let Some(me) = cols[k].1.as_ref() else { return (None, None, true) };
    let side = [-me.dir[1], me.dir[0]];
    let next = cols.get(k + 1).and_then(|c| c.1.as_ref());
    let prev = k.checked_sub(1).and_then(|k| cols.get(k)).and_then(|c| c.1.as_ref());
    // (the lip's next point lies to the flow's left when the lip runs that way)
    let next_left = cols.get(k + 1).or(k.checked_sub(1).and_then(|k| cols.get(k))).is_some_and(|o| {
        let s = (o.0[0] - cols[k].0[0]) * side[0] + (o.0[1] - cols[k].0[1]) * side[1];
        if cols.get(k + 1).is_some() { s > 0.0 } else { s < 0.0 }
    });
    if next_left { (next, prev, true) } else { (prev, next, false) }
}

/// A drawn fall's column `k` (of `cols`, a sample `s` apart) into `c`; its place along the lip counted to the flow's left, as
/// [`emit`] takes it.
fn emit_drawn(c: &mut Curtain, cols: &[([f32; 2], Option<Column>)], k: usize, s: f32, look: Look, origin: [f32; 3]) {
    let Some(me) = cols[k].1.as_ref() else { return };
    let (l, r, left) = drawn_sides(cols, k);
    emit(c, me, l, r, s / 2.0, if left { k as f32 * s } else { -(k as f32) * s }, look, origin);
}

/// The columns of each of the loaded area's drawn falls, made once an area (every tile's curtain and the sounds use them).
fn drawn_falls(hm: &Arc<heightmap::Heightmap>) -> Arc<Vec<Vec<([f32; 2], Option<Column>)>>> {
    type Cache = Option<(u64, usize, Arc<Vec<Vec<([f32; 2], Option<Column>)>>>)>;
    static CACHE: Mutex<Cache> = Mutex::new(None);
    let key = (hm.serial, Arc::as_ptr(hm) as usize);
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((serial, at, cols)) = cache.as_ref()
        && (*serial, *at) == key
    {
        return cols.clone();
    }
    let cols = Arc::new(hm.falls.iter().map(|f| drawn(hm.as_ref(), f, hm.spacing)).collect::<Vec<_>>());
    *cache = Some((key.0, key.1, cols.clone()));
    cols
}

/// Tile (tx, ty)'s curtain, its (0, 0, 0) at area point `origin`.
pub fn curtain(tx: usize, ty: usize, origin: [f32; 3], look: Look) -> Curtain {
    let mut c = Curtain::default();
    let Some(hm) = heightmap::current() else { return c };
    let s = hm.spacing;
    if !hm.water.is_empty() {
        let mut cache: HashMap<(i64, i64, (i64, i64)), Option<Column>> = HashMap::new();
        let mut get = |i: i64, j: i64, d: (i64, i64)| cache.entry((i, j, d)).or_insert_with(|| found(&hm, i, j, d)).clone();
        for (i, j) in tile_samples(&hm, tx, ty) {
            if hm.surface_level(i, j).is_none() {
                continue;
            }
            for d in DIRS {
                let Some(me) = get(i, j, d) else { continue };
                let side = (-d.1, d.0);
                let (l, r) = (get(i + side.0, j + side.1, d), get(i - side.0, j - side.1, d));
                let lateral = (i * side.0 + j * side.1) as f32 * s;
                emit(&mut c, &me, l.as_ref(), r.as_ref(), s / 2.0, lateral, look, origin);
            }
        }
    }
    for cols in drawn_falls(&hm).iter() {
        for k in 0..cols.len() {
            if in_tile(cols[k].0, tx, ty) {
                emit_drawn(&mut c, cols, k, s, look, origin);
            }
        }
    }
    c
}

/// Every column of the area, found and drawn, with whether it wants a sound (a drawn fall may not).
fn all_columns(hm: &Arc<heightmap::Heightmap>) -> Vec<(Column, bool)> {
    let mut out = Vec::new();
    if !hm.water.is_empty() {
        for ty in 0..super::tiles_y() {
            for tx in 0..super::tiles_x() {
                for (i, j) in tile_samples(hm, tx, ty) {
                    if hm.surface_level(i, j).is_some() {
                        out.extend(DIRS.iter().filter_map(|&d| found(hm, i, j, d)).map(|c| (c, true)));
                    }
                }
            }
        }
    }
    for (fall, cols) in hm.falls.iter().zip(drawn_falls(hm).iter()) {
        out.extend(cols.iter().filter_map(|(_, c)| c.clone()).map(|c| (c, fall.sound)));
    }
    out
}

/// A fall: its columns' feet, the way it falls (a bearing, radians anticlockwise from east), whether it wants a sound (none when a drawn fall in it was turned silent).
pub type Group = (Vec<[f32; 3]>, f32, bool);

/// The loaded area's falls.
pub fn groups() -> Vec<Group> {
    let Some(hm) = heightmap::current() else { return Vec::new() };
    group(&all_columns(&hm), hm.spacing)
}

/// Columns `cols` grouped into falls: those whose feet touch.
pub fn group(cols: &[(Column, bool)], spacing: f32) -> Vec<Group> {
    fn root(p: &mut [usize], mut k: usize) -> usize {
        while p[k] != k {
            p[k] = p[p[k]];
            k = p[k];
        }
        k
    }
    let n = cols.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for a in 0..n {
        for b in a + 1..n {
            let (fa, fb) = (cols[a].0.foot, cols[b].0.foot);
            if (fa[0] - fb[0]).hypot(fa[1] - fb[1]) <= spacing * 1.6 {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra] = rb;
            }
        }
    }
    let mut by: HashMap<usize, (Vec<[f32; 3]>, [f32; 2], bool)> = HashMap::new();
    for (k, (c, sound)) in cols.iter().enumerate() {
        let e = by.entry(root(&mut parent, k)).or_insert_with(|| (Vec::new(), [0.0; 2], true));
        e.0.push(c.foot);
        e.1[0] += c.dir[0];
        e.1[1] += c.dir[1];
        // (a drawn fall turned silent keeps the fall it joins silent too)
        e.2 &= *sound;
    }
    let mut out: Vec<Group> = by.into_values().map(|(f, d, s)| (f, d[1].atan2(d[0]), s)).collect();
    out.sort_by(|a, b| a.0[0][0].total_cmp(&b.0[0][0]).then(a.0[0][1].total_cmp(&b.0[0][1])));
    out
}

/// The spray at the feet of the loaded area's falls: (point, bearing), one every SPRAY_EVERY m along each.
pub fn spray_points() -> Vec<([f32; 3], f32)> {
    spray_of(&groups())
}

pub fn spray_of(groups: &[Group]) -> Vec<([f32; 3], f32)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (feet, bearing, _) in groups {
        for f in feet {
            if seen.insert(((f[0] / SPRAY_EVERY).floor() as i64, (f[1] / SPRAY_EVERY).floor() as i64)) {
                out.push((*f, *bearing));
            }
        }
    }
    out
}

/// The sounds at the feet of falls `groups`: (blueprint, point), one a fall that wants one, at its middle: the large stock
/// sound for a fall LARGE_SOUND m wide or more. `own`: sounds the builder placed; a fall with one within OWN_SOUND_REACH of
/// its foot keeps that instead.
pub fn sounds(groups: &[Group], spacing: f32, own: &[[f32; 2]]) -> Vec<(&'static str, [f32; 3])> {
    groups
        .iter()
        .filter(|g| g.2 && !g.0.is_empty())
        .filter_map(|(feet, _, _)| {
            let n = feet.len() as f32;
            let mid = [0, 1, 2].map(|c| feet.iter().map(|f| f[c]).sum::<f32>() / n);
            if own.iter().any(|o| (o[0] - mid[0]).hypot(o[1] - mid[1]) <= OWN_SOUND_REACH) {
                return None;
            }
            // (its width: the feet's spread, and a column's own)
            let spread = feet.iter().map(|f| (f[0] - mid[0]).hypot(f[1] - mid[1])).fold(0.0f32, f32::max) * 2.0 + spacing;
            Some((if spread >= LARGE_SOUND { SOUND_LARGE } else { SOUND_SMALL }, mid))
        })
        .collect()
}

/// The curtain's colour: white water a third of the way to the area's water tint (Atmosphere), lit from within a little since
/// a vertical face gets only the area's ambient light. As mesh properties, after its transparency hint.
pub fn props(tint: Option<[f32; 3]>) -> String {
    let t = tint.unwrap_or([0.80, 0.88, 0.92]);
    let c = t.map(|v| 1.0 - (1.0 - v) * 0.6);
    let f = |v: f32| format!("{v:.3}");
    format!(
        "  transparencyhint 2\n  ambient {0} {1} {2}\n  diffuse {0} {1} {2}\n  selfillumcolor {3} {4} {5}\n",
        f(c[0]),
        f(c[1]),
        f(c[2]),
        f(c[0] * 0.3),
        f(c[1] * 0.3),
        f(c[2] * 0.3)
    )
}

/// The flow look's texture: white water streaks over a pale grey, repeating both ways with no seam, its alpha the streaks'
/// density (a 32-bit TGA, bottom row first). `fringe`: the narrow texture of a fall's sides, thinning out to nothing at u = 0.
/// `debug`: one bright bar a repeat instead ([`debug_bar`]).
pub fn flow_texture(fringe: bool, debug: bool) -> Vec<u8> {
    let w: usize = if fringe { 64 } else { 256 };
    const H: usize = 512;
    let hash = |x: i64, y: i64, seed: i64| -> f32 {
        let mut h = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_147_483_647)) as u64;
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
    };
    // Periodic value noise, `cells` across and `rows` down, quintic between lattice points; each lattice column shifted down by
    // its own amount, so the streaks don't all change at the same height (that drew level bands across the sheet).
    let noise = |u: f32, v: f32, cells: i64, rows: i64, seed: i64| {
        let x = u * cells as f32;
        let xi = x.floor() as i64;
        let q = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let column = |a: i64| {
            let a = a.rem_euclid(cells);
            let y = v * rows as f32 + hash(a, 11, seed) * rows as f32;
            let yi = y.floor() as i64;
            let p = |b: i64| hash(a, b.rem_euclid(rows), seed);
            p(yi) + (p(yi + 1) - p(yi)) * q(y - yi as f32)
        };
        column(xi) + (column(xi + 1) - column(xi)) * q(x - xi as f32)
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
            // Long soft streaks: fine across, coarse down; a slow swell down the sheet; a little grain.
            let streak =
                0.45 * noise(u, v, 18, 2, 1) + 0.3 * noise(u, v, 36, 4, 2) + 0.15 * noise(u, v, 72, 6, 3) + 0.1 * noise(u, v, 9, 1, 4);
            let swell = noise(u, v, 3, 3, 5);
            let grain = noise(u, v, 96, 48, 6);
            let f = (streak * 0.75 + swell * 0.25 + (grain - 0.5) * 0.12).clamp(0.0, 1.0);
            let f = ((f - 0.3) / 0.45).clamp(0.0, 1.0);
            // (between the streaks the water is thin and tinted, the rock showing through; the streaks white and dense)
            let (base, top) = ([0.66, 0.77, 0.76], [0.93, 0.97, 0.96]);
            let mut rgb: [f32; 3] = std::array::from_fn(|k| base[k] + (top[k] - base[k]) * f);
            let mut a = 0.3 + 0.62 * f.powf(1.3);
            if fringe {
                // (ragged: each strand reaches out its own way, by the coarse streaks)
                let fx = x as f32 / (w - 1) as f32;
                let reach = noise(u, v, 18, 2, 1);
                let t = ((fx - 0.75 * (1.0 - reach)) / 0.35).clamp(0.0, 1.0);
                a *= t * t * (3.0 - 2.0 * t);
            }
            if debug {
                (rgb, a) = if y < H / 12 { ([1.0, 0.2, 0.2], 1.0) } else { ([0.1, 0.1, 0.3], 1.0) };
            }
            let k = 18 + (y * w + x) * 4;
            out[k] = (rgb[2] * 255.0) as u8;
            out[k + 1] = (rgb[1] * 255.0) as u8;
            out[k + 2] = (rgb[0] * 255.0) as u8;
            out[k + 3] = (a * 255.0) as u8;
        }
    }
    out
}

/// The flow look's material for `texture`: scrolled by `ls_fl_vs` at 1.5 repeats a second (a whole number a minute, so the
/// shader's minute-long clock wraps without a jump), its foam drawn by `ls_flf_fs`.
pub fn flow_mtr(texture: &str) -> String {
    format!(
        "// NWN Landscaper: falling water, its texture scrolled down by the game's clock\ncustomshadervs {FLOW_VS}\n\
         customshaderfs {FLOW_FS}\ntexture0 {texture}\nparameter float lsFlow 1.5\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ground and water from closures, for columns over made-up terrain.
    struct T<G: Fn(f32, f32) -> f32, W: Fn(f32, f32) -> Option<f32>>(G, W);
    impl<G: Fn(f32, f32) -> f32, W: Fn(f32, f32) -> Option<f32>> Terrain for T<G, W> {
        fn ground(&self, x: f32, y: f32) -> f32 {
            (self.0)(x, y)
        }
        fn water(&self, x: f32, y: f32) -> Option<f32> {
            (self.1)(x, y)
        }
    }

    /// A pool at 7.2 m west of x = 9.5, a sill to 10.5, a cliff to 12.5 down to a pool at 0.7 m.
    fn cliff(x: f32, _: f32) -> f32 {
        if x < 9.5 {
            6.6
        } else if x < 10.5 {
            7.22
        } else if x < 12.5 {
            7.22 - (x - 10.5) / 2.0 * 7.22
        } else {
            0.0
        }
    }
    fn pools(x: f32, _: f32) -> Option<f32> {
        if x < 9.5 {
            Some(7.2)
        } else if x >= 12.5 {
            Some(0.7)
        } else {
            None
        }
    }

    #[test]
    fn water_over_a_cliff_into_lower_water_falls_down_its_face() {
        let c = march(&T(cliff, pools), [9.4, 0.0], [1.0, 0.0], 7.2, Ends::Water).expect("a fall");
        assert_eq!(c.points.len(), ROWS);
        assert!(c.wet);
        assert!((c.foot[2] - 0.7).abs() < 1e-4 && (c.foot[0] - 12.5).abs() < 0.06, "{:?}", c.foot);
        // Rising out of the upper water to level over the lip, then only down, never into the rock.
        assert!((c.points[0][2] - (7.22 - SINK)).abs() < 1e-3);
        let lip = c.along.iter().position(|&a| a >= 0.0).unwrap();
        assert!(c.points[..=lip].windows(2).all(|w| w[1][2] >= w[0][2] - 1e-4), "{:?}", c.points);
        assert!(c.points[lip..].windows(2).all(|w| w[1][2] <= w[0][2] + 1e-4), "{:?}", c.points);
        let into = c.points.iter().filter(|p| pools(p[0], 0.0).is_none()).map(|p| cliff(p[0], 0.0) - p[2]).fold(f32::MIN, f32::max);
        assert!(into <= 1e-3, "into the rock by {into}");
        assert!(c.brink > 0.0 && c.land > c.brink);
    }

    #[test]
    fn a_bank_or_water_at_the_same_level_is_no_fall() {
        let bank = |x: f32, y: f32| if (9.5..10.5).contains(&x) { 7.5 } else { cliff(x, y) };
        assert!(march(&T(bank, pools), [9.4, 0.0], [1.0, 0.0], 7.2, Ends::Water).is_none());
        // Lower water less than MIN_DROP down.
        let near = |x: f32, y: f32| if x >= 12.5 { Some(6.5) } else { pools(x, y) };
        assert!(march(&T(cliff, near), [9.4, 0.0], [1.0, 0.0], 7.2, Ends::Water).is_none());
        // No lower water: a found fall needs one.
        let none = |x: f32, _: f32| if x < 9.5 { Some(7.2) } else { None };
        assert!(march(&T(cliff, none), [9.4, 0.0], [1.0, 0.0], 7.2, Ends::Water).is_none());
    }

    /// Three drops of 2 m with 2 m ledges between from x = 10, then a pool at 2.3 m from x = 16.
    fn steps(x: f32, _: f32) -> f32 {
        if x < 9.0 {
            7.5
        } else if x < 10.0 {
            8.0
        } else {
            let k = ((x - 10.0) / 2.0).floor();
            if k >= 3.0 { 0.0 } else { 8.0 - 2.0 * (k + 1.0) }
        }
    }

    #[test]
    fn a_cascade_runs_over_dry_ledges_and_falls_again() {
        let water = |x: f32, _: f32| {
            if x < 9.0 {
                Some(8.2)
            } else if x >= 16.0 {
                Some(2.3)
            } else {
                None
            }
        };
        // (the upper water's own: its top rises over the sill's 8 m)
        let c = march(&T(steps, water), [8.9, 0.0], [1.0, 0.0], 8.05, Ends::Water).expect("a cascade");
        assert!(c.wet && (c.foot[2] - 2.3).abs() < 1e-4);
        for ledge in [6.0, 4.0] {
            assert!(c.points.iter().any(|p| (p[2] - (ledge + OFF_ROCK)).abs() < 0.05), "no rest on the {ledge} m ledge: {:?}", c.points);
        }
        // A ledge longer than LEDGE_MAX is dry ground, not a cascade.
        let long = |x: f32, y: f32| {
            if x < 10.0 {
                steps(x, y)
            } else if x < 20.0 {
                6.0
            } else {
                steps(x - 8.0, y)
            }
        };
        let water2 = |x: f32, _: f32| {
            if x < 9.0 {
                Some(8.05)
            } else if x >= 24.0 {
                Some(2.3)
            } else {
                None
            }
        };
        assert!(march(&T(long, water2), [8.9, 0.0], [1.0, 0.0], 8.05, Ends::Water).is_none());
    }

    #[test]
    fn a_drawn_fall_lands_on_level_ground_or_stops_at_its_height() {
        let ground = |x: f32, _: f32| {
            if x < 10.0 {
                6.0
            } else if x < 11.0 {
                6.0 - (x - 10.0) * 5.0
            } else {
                1.0
            }
        };
        let dry = |_: f32, _: f32| None;
        let c = march(&T(ground, dry), [9.8, 0.0], [1.0, 0.0], 6.04, Ends::Drawn { height: 0.0 }).expect("lands");
        assert!(!c.wet && c.grounded && (c.foot[2] - 1.0).abs() < 1e-3, "{:?}", c.foot);
        // (foam where it lands, as a found fall's on its pool: white from above too)
        let mut out = Curtain::default();
        emit(&mut out, &c, None, None, 0.3125, 0.0, Look::Flow, [0.0; 3]);
        assert_eq!(out.main.corners.len(), (ROWS - 1) * 12 + APRON_ROWS * 6 + PLUME_ROWS * 12);
        let c = march(&T(ground, dry), [9.8, 0.0], [1.0, 0.0], 6.04, Ends::Drawn { height: 2.0 }).expect("stops");
        assert!(!c.grounded && (c.foot[2] - 4.04).abs() < 1e-3, "{:?}", c.foot);
        // On level ground there is nothing to fall over.
        assert!(march(&T(|_, _| 6.0, dry), [9.8, 0.0], [1.0, 0.0], 6.04, Ends::Drawn { height: 0.0 }).is_none());
    }

    #[test]
    fn the_curtain_stays_off_the_rock_as_the_game_draws_it() {
        // A cliff's foot between two of the mesh's vertices (13.5 and 14.0): its straight side stands over the samples' slope.
        struct Mesh;
        impl Terrain for Mesh {
            fn ground(&self, _: f32, y: f32) -> f32 {
                if y < 13.75 {
                    1.0
                } else if y < 16.25 {
                    1.0 + (y - 13.75) * 2.6
                } else {
                    7.5
                }
            }
            fn water(&self, _: f32, _: f32) -> Option<f32> {
                None
            }
            fn drawn(&self, x: f32, y: f32) -> f32 {
                self.ground(x, y).max(mesh_ground(self, x, y))
            }
        }
        assert!(mesh_ground(&Mesh, 2.0, 13.8) > Mesh.ground(2.0, 13.8) + 0.2);
        let c = march(&Mesh, [2.0, 16.6], [0.0, -1.0], 7.54, Ends::Drawn { height: 0.0 }).expect("lands");
        // (past its back edge, which starts in the ground over the lip)
        for (p, _) in c.points.iter().zip(&c.along).filter(|(_, a)| **a >= 0.0) {
            assert!(p[2] >= Mesh.drawn(p[0], p[1]) + 0.05, "in the drawn rock at {p:?}");
        }
        // (and on down to the level ground, no band of rock under it)
        assert!(c.points[ROWS - 1][2] < 1.3, "{:?}", c.points[ROWS - 1]);
    }

    #[test]
    fn a_drawn_lip_falls_to_its_lower_side() {
        let ground = |_: f32, y: f32| if y > 0.0 { 6.0 } else { 0.0 };
        let fall = heightmap::Fall { lip: vec![[0.0, 0.0], [3.0, 0.0]], height: 0.0, sound: true };
        let pts = lip_points(&T(ground, |_, _| None), &fall, 0.625);
        assert_eq!(pts.len(), 5);
        assert!(pts.iter().all(|(_, n, _)| n[1] < -0.99), "falls south, to the lower side");
        let fall = heightmap::Fall { lip: vec![[3.0, 0.0], [0.0, 0.0]], ..fall };
        assert!(lip_points(&T(ground, |_, _| None), &fall, 0.625).iter().all(|(_, n, _)| n[1] < -0.99));
    }

    #[test]
    fn a_drawn_falls_columns_join_whichever_way_its_lip_runs() {
        let ground = |_: f32, y: f32| {
            if y > 0.0 {
                6.0
            } else if y > -1.0 {
                6.0 + y * 5.0
            } else {
                1.0
            }
        };
        for lip in [vec![[0.0, 0.1], [3.0, 0.1]], vec![[3.0, 0.1], [0.0, 0.1]]] {
            let fall = heightmap::Fall { lip, height: 0.0, sound: true };
            let cols = drawn(&T(ground, |_, _| None), &fall, 0.625);
            assert!(cols.iter().all(|c| c.1.is_some()));
            for k in 0..cols.len() {
                let me = cols[k].1.as_ref().unwrap();
                let side = [-me.dir[1], me.dir[0]];
                let (l, r, _) = drawn_sides(&cols, k);
                let on = |o: Option<&Column>| {
                    o.map(|o| (o.points[0][0] - me.points[0][0]) * side[0] + (o.points[0][1] - me.points[0][1]) * side[1])
                };
                assert!(on(l).is_none_or(|s| s > 0.0) && on(r).is_none_or(|s| s < 0.0), "column {k}");
            }
            // Where two columns meet, their texture meets too: one u at each shared corner.
            let mut c = Curtain::default();
            for k in 0..cols.len() {
                emit_drawn(&mut c, &cols, k, 0.625, Look::Flow, [0.0; 3]);
            }
            let mut u: HashMap<(i64, i64, i64), f32> = HashMap::new();
            for (p, t) in c.main.corners.iter().zip(&c.main.uvs) {
                let key = (p.map(|v| (v * 100.0).round() as i64)).into();
                let was = *u.entry(key).or_insert(t[0]);
                assert!((was - t[0]).abs() < 1e-4, "u {was} and {} at {p:?}", t[0]);
            }
        }
    }

    #[test]
    fn falls_are_grouped_by_their_feet_with_one_sound_each() {
        let col = |x: f32, sound: bool| {
            (
                Column {
                    points: vec![],
                    along: vec![],
                    brink: 0.0,
                    land: 0.0,
                    launches: vec![],
                    ledges: vec![],
                    foot: [x, 0.0, 1.0],
                    wet: true,
                    grounded: false,
                    dir: [0.0, -1.0],
                },
                sound,
            )
        };
        // A 5 m fall (9 columns) and, 10 m off, a narrow one.
        let mut cols: Vec<_> = (0..9).map(|k| col(k as f32 * 0.625, true)).collect();
        cols.push(col(15.0, true));
        cols.push(col(15.625, true));
        let g = group(&cols, 0.625);
        assert_eq!(g.len(), 2);
        let s = sounds(&g, 0.625, &[]);
        assert_eq!(s.iter().map(|s| s.0).collect::<Vec<_>>(), [SOUND_LARGE, SOUND_SMALL]);
        assert!((s[0].1[0] - 2.5).abs() < 1e-4);
        // A sound the builder placed near a fall stands for it; a fall drawn without sound gets none.
        assert_eq!(sounds(&g, 0.625, &[[3.0, 2.0]]).len(), 1);
        let quiet: Vec<_> = cols.iter().map(|(c, _)| (c.clone(), false)).collect();
        assert!(sounds(&group(&quiet, 0.625), 0.625, &[]).is_empty());
        // A silent drawn fall whose foot touches a found one's: the builder's choice holds for both.
        let mut joined = cols.clone();
        joined[0].1 = false;
        assert_eq!(sounds(&group(&joined, 0.625), 0.625, &[]).len(), 1, "only the narrow fall's");
        // Spray: one every SPRAY_EVERY m along each.
        assert_eq!(spray_of(&g).len(), 3 + 1);
    }

    #[test]
    fn the_curtain_shows_from_both_sides_and_its_apron_from_above() {
        let c = march(&T(cliff, pools), [9.4, 0.0], [1.0, 0.0], 7.2, Ends::Water).unwrap();
        let mut out = Curtain::default();
        emit(&mut out, &c, None, None, 0.3125, 0.0, Look::Flow, [0.0; 3]);
        let rows = ROWS - 1;
        // Front and back, then the apron (one-sided, facing up), then the spray rim (two-sided).
        assert_eq!(out.main.corners.len(), rows * 12 + APRON_ROWS * 6 + PLUME_ROWS * 12);
        let front = out.main.normals[0];
        assert!(front[0] < -0.5 || front[2] > 0.5, "the front faces out from the rock: {front:?}");
        assert_eq!(out.main.normals[6], front.map(|v| -v));
        assert!(out.main.normals[rows * 12..rows * 12 + APRON_ROWS * 6].iter().all(|n| n[2] > 0.99));
        // Fringes on both open sides, two-sided too.
        assert_eq!(out.fringe.corners.len(), 2 * rows * 12);
        assert!(out.fringe.uvs.iter().all(|t| t[0] == 0.02 || t[0] == 0.98));
        // Second coordinates: from the brink (negative back over the lip), and to the landing (negative on the apron).
        assert!(out.main.uvs1[0][0] < 0.0 && out.main.uvs1[rows * 12][1] < 0.0);
        // The stock look: no apron, no fringe.
        let mut stock = Curtain::default();
        emit(&mut stock, &c, None, None, 0.3125, 0.0, Look::Stock, [0.0; 3]);
        assert_eq!(stock.main.corners.len(), rows * 12);
        assert!(stock.fringe.corners.is_empty());
    }

    #[test]
    fn the_textures_repeat_without_a_seam_and_the_fringe_fades_out() {
        let t = flow_texture(false, false);
        let (w, h) = (256usize, 512usize);
        assert_eq!(t.len(), 18 + w * h * 4);
        let a = |x: usize, y: usize| i32::from(t[18 + (y * w + x) * 4 + 3]);
        let seam_x: i32 = (0..h).map(|y| (a(0, y) - a(w - 1, y)).abs()).max().unwrap();
        let seam_y: i32 = (0..w).map(|x| (a(x, 0) - a(x, h - 1)).abs()).max().unwrap();
        assert!(seam_x < 40 && seam_y < 40, "{seam_x} {seam_y}");
        let f = flow_texture(true, false);
        let fa = |x: usize, y: usize| f[18 + (y * 64 + x) * 4 + 3];
        assert!((0..h).all(|y| fa(0, y) == 0) && (0..h).map(|y| u32::from(fa(63, y))).sum::<u32>() > 50 * h as u32);
    }

    #[test]
    fn the_colour_follows_the_area_water_tint() {
        assert!(props(None).contains("diffuse 0.880 0.928 0.952"), "{}", props(None));
        let p = props(Some([0.0, 0.5, 0.0]));
        assert!(p.contains("diffuse 0.400 0.700 0.400") && p.contains("transparencyhint 2"), "{p}");
    }
}
