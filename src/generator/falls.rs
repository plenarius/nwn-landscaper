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
//!   it leaves the lip and where it lands (`ls_flf_fs`). Two-sided, so it shows from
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
/// How far a drawn fall runs on along the ground it lands on (m), fading out there: ending sooner, its fade left the dark rock of
/// the cliff's foot showing as a band under it.
const GROUND_RUN: f32 = 0.6;
/// How far (m) either side of a column's line the rock it runs down is looked at: a sample's half width and the fringe, so
/// the curtain's sides stand off a side wall too.
const BESIDE: f32 = 0.85;
/// The fastest the water is thrown off the edge over a cave's mouth, to fall clear (m) of the rock over it, down and out (its
/// ragged lip comes further out between the columns than on them), and how far beside the mouth the fall still leaves faster, less and
/// less, so it stays one sheet.
const THROW_MAX: f32 = 3.0;
const THROW_CLEAR: f32 = 0.3;
const THROW_OUT: f32 = 0.2;
const THROW_BESIDE: f32 = 2.5;
/// How far (m) the curtain starts back over the upper water and runs on into the lower, hiding both joins; how deep (m) under
/// the upper water its back edge starts.
const OVERLAP: f32 = 0.3;
const SINK: f32 = 0.08;
/// How thick (m) the water lies on the dry lip it runs over from its edge to the brink.
const FILM: f32 = 0.03;
/// How far (m) under the upper water the sheet lies up to that edge: it comes out where the ground does, the shore its front.
const DIP: f32 = 0.03;
/// How far (m) past its last column a found fall's side reaches at most, and how much further at its foot a metre it drops.
const ROOM: f32 = 1.5;
const SPREAD: f32 = 0.15;
/// How wide (m) a found fall's side fades out over at least: from this far inside its last column to its edge.
const SOFT: f32 = 0.3;
/// A side's columns landing this much further on (m) than those beside them run down the bank, not the channel ([`strays`]), and
/// how many of them there are at most.
const STRAY: f32 = 1.0;
const STRAYS: usize = 3;
/// How far (m) at most the falling sheet bulges out from the line it falls on.
const BULGE: f32 = 0.22;
/// Rows of a column.
pub const ROWS: usize = 40;
/// The flow texture: metres across a repeat, and how its coordinate runs down (repeats per square-root metre fallen).
pub(super) const FLOW_ACROSS: f32 = 3.0;
pub(super) const FLOW_DOWN: f32 = 0.8;
/// How wide (m) the fringe fading out each side of a fall is.
pub(super) const FRINGE: f32 = 0.9;
/// One spray placement every this many metres along a lip.
const SPRAY_EVERY: f32 = 2.5;
/// The spray's scale where a fall lands on dry ground: full size, its splash on grass read as grey shrubs; less, none showed.
const DRY_SPRAY: f32 = 0.7;
/// The second texture coordinate's first over the upper water, behind a fall's lip, and how far on it starts from each edge
/// after the brink (`ls_flf_fs` reads it).
pub(super) const BACK: f32 = -20.0;
const LEDGE_LIP: f32 = 3.0;
/// A fall at least this wide (m), or dropping at least LARGE_DROP m, gets the large stock sound.
const LARGE_SOUND: f32 = 4.0;
const LARGE_DROP: f32 = 8.0;
/// One sound every this many metres along a fall's foot, at most MOST_SOUNDS a fall: the client plays 8 looping sounds at a
/// time (prioritygroups.2da), first come first served, and an area has others.
const SOUND_EVERY: f32 = 5.0;
const MOST_SOUNDS: usize = 4;
/// Two falls' sounds keep this far (m) apart, the bigger fall's kept: a cascade over rough ledges is many small falls side by side.
const FALLS_APART: f32 = 4.0;
/// How far (m) a fall is heard: the stock sounds' reach, and as much further as it drops, up to FAR_HEARD. The client fades a
/// sound evenly from 1 m to its MaxDistance and never reads its MinDistance, so reach is also how loud it is on the way.
const HEARD: f32 = 10.0;
const FAR_HEARD: f32 = 40.0;
/// A waterfall sound the builder placed within this far (m) of one of a fall's stands for that one.
pub const OWN_SOUND_REACH: f32 = 3.0;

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

/// One column's line down the fall: `ROWS` points (area metres), each one's distance along it (m), where along it the sheet comes
/// out from under the upper water onto its dry lip (`shore`, 0 without one), where the water first leaves an edge and where it lands, where along it it leaves each ledge's edge (`launches`, the first the brink) and
/// lands on each ledge (`ledges`), and where it lands (on water: `wet`; a drawn fall on level ground: `grounded`).
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub points: Vec<[f32; 3]>,
    pub along: Vec<f32>,
    pub shore: f32,
    pub brink: f32,
    pub land: f32,
    pub launches: Vec<f32>,
    pub ledges: Vec<f32>,
    pub foot: [f32; 3],
    pub wet: bool,
    pub grounded: bool,
    /// The way it falls (unit, across the ground).
    pub dir: [f32; 2],
    /// A found fall's room beside it, to the left of its flow and the right: how far (m) the water it comes from reaches at its lip,
    /// and the water it lands in at its foot. A side of the curtain keeps within it. None for a drawn fall, or where the same fall goes
    /// on beyond ([`goes_on`]).
    pub room: [Option<[f32; 2]>; 2],
}

/// How a column may end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ends {
    /// Found from the water: only on water at least MIN_DROP under `top`, or before a cave behind it ([`Terrain::lands`]).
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
    /// The floor of the cave whose rock, over its mouth or raised beside it, (x, y) is on; None elsewhere.
    fn mouth(&self, _x: f32, _y: f32) -> Option<f32> {
        None
    }
    /// Whether (x, y) is on a cave's hood, part of [`Terrain::ground`] but no ground a fall lands on: it runs on off its lip.
    fn hood(&self, _x: f32, _y: f32) -> bool {
        false
    }
    /// Whether a found fall may land on the dry ground at (x, y), `z` high: before a cave behind it.
    fn lands(&self, _x: f32, _y: f32, _z: f32) -> bool {
        false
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
    /// The ground, and a cave's hood over it as rock (the water runs over the hood, not down inside the cave).
    fn ground(&self, x: f32, y: f32) -> f32 {
        let g = self.at(x, y);
        if self.entrances.is_empty() {
            return g;
        }
        super::entrance::hood_top(&self.entrances, x, y, &|x, y| self.at(x, y)).map_or(g, |h| h.max(g))
    }
    fn mouth(&self, x: f32, y: f32) -> Option<f32> {
        super::entrance::mouth_floor(&self.entrances, x, y)
    }
    fn hood(&self, x: f32, y: f32) -> bool {
        !self.entrances.is_empty() && super::entrance::hood_top(&self.entrances, x, y, &|x, y| self.at(x, y)).is_some()
    }
    fn lands(&self, x: f32, y: f32, z: f32) -> bool {
        super::entrance::fall_lands(&self.entrances, x, y, z)
    }
    fn water(&self, x: f32, y: f32) -> Option<f32> {
        self.surface_at(x, y)
    }
    fn spacing(&self) -> Option<f32> {
        Some(self.spacing)
    }
    fn drawn(&self, x: f32, y: f32) -> f32 {
        Terrain::ground(self, x, y).max(mesh_ground(self, x, y))
    }
}

/// How fast water leaves the edge at `start`, `z` high, falling the way `dir`: as off any edge, but over a cave's mouth fast
/// enough to fall in one sheet clear of the rock over the mouth and beside it (js/falls.js `throwSpeed`).
fn throw_speed(t: &dyn Terrain, start: [f32; 2], dir: [f32; 2], z: f32) -> f32 {
    let mut speed = LIP_SPEED;
    for b in (-4..=4).map(|k| k as f32 * 0.5) {
        for d in (1..=60).map(|q| q as f32 * 0.1) {
            let (x, y) = (start[0] + dir[0] * d - dir[1] * b, start[1] + dir[1] * d + dir[0] * b);
            let Some(floor) = t.mouth(x, y) else { continue };
            let g = t.drawn(x, y);
            if g < floor + 1.0 || z - g < MIN_DROP {
                continue;
            }
            let over = (d + THROW_OUT) / ((z - g - OFF_ROCK - THROW_CLEAR) / 4.9).sqrt();
            speed = speed.max(LIP_SPEED + (over - LIP_SPEED) * (1.0 - b.abs() / THROW_BESIDE));
        }
    }
    speed.min(THROW_MAX)
}

/// The column from area point `start` (on the water, or on a drawn lip) the way `dir` (unit), its water at `top`.
pub fn march(t: &dyn Terrain, start: [f32; 2], dir: [f32; 2], top: f32, ends: Ends) -> Option<Column> {
    let at = |d: f32| [start[0] + dir[0] * d, start[1] + dir[1] * d];
    // The lowest the water may run at `d`, coming down from `z`: off the highest rock across its width, as the game draws it, but
    // never more than a stand-off over where it is or over its own water. Rock beside it standing higher is a wall it passes:
    // taken as its floor, a bank beside a stream's step lifted the sheet metres up the bank. Nor does rock beside it lift it above
    // where it came from: over a narrow stream's brink it stood up in a hump.
    let side = [-dir[1], dir[0]];
    let floor = |d: f32, z: f32, thrown: bool| {
        let [x, y] = at(d);
        let cap = z.min(top) + OFF_ROCK + BANK;
        let rock = |k: f32| t.drawn(x + side[0] * k * BESIDE, y + side[1] * k * BESIDE) + OFF_ROCK;
        let own = rock(0.0).min(cap);
        // (before a cave it falls clear of the rock cut away beside it, and so where it is thrown over one)
        if thrown || ends == Ends::Water && t.lands(x, y, own) {
            return own;
        }
        [-1.0, -0.5, 0.5, 1.0].iter().map(|&k| rock(k)).filter(|&f| f <= cap).map(|f| f.min(z)).fold(own, f32::max)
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
    // (how high the ground has come on the way to the brink, and where)
    let mut shore = (f32::MIN, 0.0);
    let mut grounded = false;
    // The water: on its shelf until the first edge, then thrown, landing on rock or a ledge and thrown again from its edge.
    let mut z = top + 0.02;
    let mut flight: Option<(f32, f32, f32)> = None;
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
            // Out over its dry lip the water lies on it as a film, up to the brink.
            // (its highest ground, where the line crosses a lip a little under the water, between two of its samples)
            if ends == Ends::Water && g > shore.0 && shore.0 < top - DIP - FILM {
                shore = (g, d);
            }
            if ends == Ends::Water && g >= top - DIP - FILM {
                z = (t.drawn(x, y) + FILM).clamp(top - DIP, top + BANK);
            }
            // (on dry ground past the water's edge: the bed under the upper water is no brink, nor where it rises to the lip)
            let [ax, ay] = at(d + STEP);
            if g < top - BRINK && water.is_none_or(|l| l < top - MIN_DROP) && t.ground(ax, ay) <= g {
                brink = Some(d);
                launches.push(d);
                flight = Some((d, z, throw_speed(t, [x, y], dir, z)));
            }
        } else {
            let lower = water.filter(|&l| l < top - MIN_DROP);
            if water.is_some() && lower.is_none() && ends == Ends::Water {
                return None;
            }
            // (ground past the brink standing over its water: a hump it can't run over)
            if g > top + BANK {
                return None;
            }
            match flight {
                Some((d0, z0, speed)) => {
                    let s = (d - d0) / speed;
                    let f = floor(d, z, speed > LIP_SPEED);
                    z = z0 - 4.9 * s * s;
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
                    // On rock or a ledge: a rise it can't climb holds it back (a cave's hood standing out of the rock it runs
                    // down, it runs over); over its edge it falls again.
                    if g + OFF_ROCK > z + BANK {
                        if !t.hood(x, y) {
                            return None;
                        }
                        z = g + OFF_ROCK;
                    }
                    let f = floor(d, z, false);
                    let steep = z - f > STEP;
                    z = f;
                    let [ax, ay] = at(d + STEP);
                    let ahead = t.ground(ax, ay);
                    if ahead < g - STEP * 0.5 {
                        // (thrown on as fast as it ran down the rock behind, so the line bends smoothly, with no kink)
                        let [bx, by] = at(d - STEP);
                        let behind = (t.ground(bx, by) - g) / STEP;
                        // (off a ledge's edge as off the brink, or down again within a metre of the brink)
                        let speed = if behind < 1.0 || top - z < 1.0 { throw_speed(t, [x, y], dir, z) } else { LIP_SPEED };
                        let run = if behind >= 1.0 && speed > LIP_SPEED { 0.0 } else { behind.max(0.0) };
                        let lead = run * speed * speed / 9.8;
                        flight = Some((d - lead, z + 4.9 * (lead / speed).powi(2), speed));
                        // (the edge of a ledge: not the steep rock it runs down, where it leaves the rock at every step)
                        if behind < 1.0 {
                            launches.push(d);
                        }
                    }
                    // A level stretch: a ledge (found falls), or where a drawn fall lands. (A cave's hood is neither: the water
                    // runs on over it and off its lip.)
                    let hood = t.hood(x, y);
                    if steep && (ahead - g).abs() < STEP * 0.5 && lower.is_none() && !hood {
                        ledges.push(d);
                    }
                    if (ahead - g).abs() < LAND_LEVEL * STEP && !hood {
                        ledge += STEP;
                        level_run += STEP;
                    } else {
                        level_run = 0.0;
                    }
                    let lands = ends != Ends::Water || t.lands(x, y, g);
                    if !lands && ledge > LEDGE_MAX {
                        return None;
                    }
                    // (before a cave the level ground is its apron, half a metre of it left past the sheet)
                    let run = if ends == Ends::Water { LAND_RUN / 2.0 } else { LAND_RUN };
                    if lands && top - z >= MIN_DROP && level_run >= run {
                        // (where the level ground begins; on to where the water is down on it, past the rock the game
                        // draws over a cliff's foot)
                        let back = d - run;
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
    // Under the upper water up to its shore: over it, it hid that water where the game draws the water after it.
    if shore.1 > 0.0 {
        for (p, &e) in line.iter_mut().zip(&dist) {
            if e < shore.1 - 1e-4 {
                p[2] = p[2].min(top - DIP);
            }
        }
    }
    // Its inner corners down stepped rock rounded off (over 60 cm), never into the rock: hugging every step it showed as flat
    // panes at angles, as glass.
    {
        let z: Vec<f32> = line.iter().map(|p| p[2]).collect();
        for k in 0..line.len() {
            if dist[k] > brink + 0.2 && dist[k] < land - 0.2 {
                let (lo, hi) = (k.saturating_sub(6), (k + 6).min(z.len() - 1));
                let avg = z[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
                line[k][2] = line[k][2].max(avg);
            }
        }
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
        // (on down onto the ground it lands on and a hand along it, so it meets the ground; lying flat in the sun any further
        // it showed as a bright strip)
        let mut d = land + STEP;
        while d <= land + GROUND_RUN {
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
    // How far the water reaches to each side: at the lip as far as both the upper water beside its start and the lip under it run,
    // at the foot as far as the lower water does.
    let room = [1.0, -1.0].map(|k: f32| {
        (ends == Ends::Water).then(|| {
            let reach = |d: f32, z: f32| {
                let [x, y] = at(d);
                let n = (1..=(ROOM / STEP) as usize)
                    .take_while(|&n| t.ground(x + side[0] * k * n as f32 * STEP, y + side[1] * k * n as f32 * STEP) < z)
                    .count();
                n as f32 * STEP
            };
            let lip = reach(0.0, top).min(reach((shore.1 + brink) / 2.0, top + FILM));
            [lip, reach(land, foot[2]).min(lip + SPREAD * (top - foot[2]))]
        })
    });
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
    // (landed where its run on along the water or the ground ends, so it fades out there: fading out before, it left the rock
    // behind showing as a dark band over the water or the ground)
    let shore_along = if shore.1 > 0.0 { along_at(shore.1) } else { 0.0 };
    let (brink_along, land_along) = (along_at(brink), if grounded || wet { *along.last()? } else { along_at(land) });
    // (a ledge's landing the curtain's last rock: not the water it lands in)
    // (nor a bump in the last 1.5 m of rock: part of the landing, where a ledge's foam showed as a band across)
    let near = land_along - 1.5;
    let launches = launches.into_iter().map(along_at).enumerate().filter(|&(k, a)| k == 0 || a < near).map(|(_, a)| a).collect();
    let ledges = ledges.into_iter().filter(|&e| e < land - 1e-4).map(along_at).filter(|&a| a < near).collect();
    let (first, total) = (along[0], *along.last()?);
    let mut points = Vec::with_capacity(ROWS);
    let mut at_rows = Vec::with_capacity(ROWS);
    let mut k = 0;
    for r in 0..ROWS {
        let every = (total - first) / (ROWS - 1) as f32;
        let want = first + every * r as f32;
        // (one row at the shore: the sheet shows from it on, no strip of the lip bare and none of the water hidden)
        let want = if shore_along > 0.0 && ((shore_along - first) / every).round() as usize == r { shore_along } else { want };
        while k + 2 < along.len() && along[k + 1] < want {
            k += 1;
        }
        let f = ((want - along[k]) / (along[k + 1] - along[k]).max(1e-6)).clamp(0.0, 1.0);
        points.push(std::array::from_fn(|c| line[k][c] + (line[k + 1][c] - line[k][c]) * f));
        at_rows.push(want);
    }
    Some(Column {
        points,
        along: at_rows,
        shore: shore_along,
        brink: brink_along,
        land: land_along,
        launches,
        ledges,
        foot,
        wet,
        grounded,
        dir,
        room,
    })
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
/// The diagonals, tried where the grid's own ways find no fall straight off the edge: down a narrow stream running across the
/// grid every way along it is into a bank or more stream.
const DIAGONALS: [(i64, i64); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
/// How far (the cosine, 40°) a sample's one found fall along the grid may face off its edge before the diagonals are tried too.
const SIDEWAYS: f32 = 0.766;
/// How many samples round a water's edge [`edge_normal`] reads.
const EDGE_REACH: i64 = 6;

/// The found column from wet sample (i, j) out across its dry neighbour (i + d.0, j + d.1), if it falls to lower water.
pub fn found(hm: &heightmap::Heightmap, i: i64, j: i64, d: (i64, i64)) -> Option<Column> {
    let top = hm.surface_level(i, j)?;
    if hm.surface_level(i + d.0, j + d.1).is_some() {
        return None;
    }
    let (s, l) = (hm.spacing, ((d.0 * d.0 + d.1 * d.1) as f32).sqrt());
    // (a diagonal between two samples of a bank standing over the water: through the bank)
    let bank = |a: i64, b: i64| hm.surface_level(a, b).is_none() && hm.at(a as f32 * s, b as f32 * s) > top + BANK;
    if d.0 != 0 && d.1 != 0 && bank(i + d.0, j) && bank(i, j + d.1) {
        return None;
    }
    march(hm, [i as f32 * s, j as f32 * s], [d.0 as f32 / l, d.1 as f32 / l], top, Ends::Water)
}

/// [`found`] along diagonal `d`, but not where the sample beside (i, j) on the grid falls that way itself: at the end of a lip, where
/// a bank holds the water straight ahead, that water runs along the shore to the lip beside; drawn, it crossed the whole fall.
fn slantwise(hm: &heightmap::Heightmap, i: i64, j: i64, d: (i64, i64)) -> Option<Column> {
    let top = hm.surface_level(i, j)?;
    let bank = |a: i64, b: i64| hm.surface_level(a, b).is_none() && hm.at(a as f32 * hm.spacing, b as f32 * hm.spacing) > top + BANK;
    let along_shore =
        (bank(i, j + d.1) && found(hm, i + d.0, j, (0, d.1)).is_some()) || (bank(i + d.0, j) && found(hm, i, j + d.1, (d.0, 0)).is_some());
    if along_shore { None } else { found(hm, i, j, d) }
}

/// The found columns from wet sample (i, j) along the grid, else along its diagonals.
fn grid_columns(hm: &heightmap::Heightmap, i: i64, j: i64) -> Vec<Column> {
    let axis: Vec<Column> = DIRS.iter().filter_map(|&d| found(hm, i, j, d)).collect();
    if !axis.is_empty() {
        return axis;
    }
    DIAGONALS.iter().filter_map(|&d| slantwise(hm, i, j, d)).collect()
}

/// The way the water's edge at wet sample (i, j), its water at `top`, faces out (unit): away from the low ground and lower water
/// within 6 samples of it, so a diagonal or curving edge falls straight off it, not along the grid (high banks don't count).
/// That far, a narrow stream's step falls on down the stream: nearer, the tight curve of its lip fanned it out round the bend
/// as a horseshoe, its sides falling sideways onto the banks.
fn edge_normal(hm: &heightmap::Heightmap, i: i64, j: i64, top: f32) -> Option<[f32; 2]> {
    let s = hm.spacing;
    let mut n = [0.0f32; 2];
    for dj in -EDGE_REACH..=EDGE_REACH {
        for di in -EDGE_REACH..=EDGE_REACH {
            let (a, b) = (i + di, j + dj);
            let low = match hm.surface_level(a, b) {
                Some(l) => l < top - MIN_DROP,
                None => hm.at(a as f32 * s, b as f32 * s) < top - BRINK,
            };
            let d2 = di * di + dj * dj;
            if low && d2 > 0 && d2 <= EDGE_REACH * EDGE_REACH {
                let w = 1.0 / (d2 as f32).sqrt();
                n[0] += di as f32 * w;
                n[1] += dj as f32 * w;
            }
        }
    }
    let l = n[0].hypot(n[1]);
    (l > 1e-3).then(|| [n[0] / l, n[1] / l])
}

/// The columns the curtain draws from wet sample (i, j): its found falls ([`found`], along the grid) that face about the same
/// way as one, falling straight off the water's edge ([`edge_normal`]); along the grid a diagonal edge drew a pane a sample
/// wide each way at every step, crossed at odd angles.
fn sheet_columns(hm: &heightmap::Heightmap, i: i64, j: i64) -> Vec<Column> {
    let Some(top) = hm.surface_level(i, j) else { return Vec::new() };
    let mut axis: Vec<((i64, i64), Column)> = DIRS.iter().filter_map(|&d| found(hm, i, j, d).map(|c| (d, c))).collect();
    let dot = |d: (i64, i64), n: [f32; 2]| (d.0 as f32 * n[0] + d.1 as f32 * n[1]) / ((d.0 * d.0 + d.1 * d.1) as f32).sqrt();
    // (one way only: a straight edge here, falling straight off it; the rock round it may lie lower to one side, and turned
    // that way the columns crossed lower down, twisting a narrow fall)
    let mut edge = None;
    if axis.len() < 2 {
        // (unless the edge runs across the grid: down a narrow diagonal stream the grid found nothing, or a pane sideways)
        // (one within 40° of straight off the edge stays, so a straight edge falls straight right up to a corner)
        edge = edge_normal(hm, i, j, top).filter(|&n| axis.first().is_none_or(|(d, _)| dot(*d, n) < SIDEWAYS));
        let Some(n) = edge else { return axis.into_iter().map(|(_, c)| c).collect() };
        axis.extend(DIAGONALS.iter().filter(|&&d| dot(d, n) > 0.2).filter_map(|&d| slantwise(hm, i, j, d).map(|c| (d, c))));
        if axis.len() < 2 {
            return axis.into_iter().map(|(_, c)| c).collect();
        }
    }
    let Some(n) = edge.or_else(|| edge_normal(hm, i, j, top)) else { return axis.into_iter().map(|(_, c)| c).collect() };
    let dot = |d: (i64, i64)| dot(d, n);
    let (mut with, mut out): (Vec<_>, Vec<Column>) = (Vec::new(), Vec::new());
    for (d, c) in axis {
        if dot(d) > 0.2 { with.push((d, c)) } else { out.push(c) }
    }
    if !with.is_empty() {
        let s = hm.spacing;
        // (straight off a straight edge: the found column itself)
        let best = with.iter().map(|(d, _)| dot(*d)).fold(f32::MIN, f32::max);
        let own = with.iter().position(|(d, _)| dot(*d) == best).unwrap_or(0);
        let c = if best > 0.995 { None } else { march(hm, [i as f32 * s, j as f32 * s], n, top, Ends::Water) };
        // (where it can't fall that way, the found column nearest that way, if near enough: one well off it drew a pane across)
        match c {
            Some(c) => out.push(c),
            None if best > 0.7 => out.push(with.swap_remove(own).1),
            None => {}
        }
    }
    out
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
/// brink, and to the landing) and their normals.
#[derive(Default)]
pub struct Mesh {
    pub corners: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub uvs1: Vec<[f32; 2]>,
    pub normals: Vec<[f32; 3]>,
}

impl Mesh {
    /// Its strips' quads (each two sides of two triangles, ROWS - 1 a strip) in order down the fall instead of strip by strip: over
    /// the lip the top hides what falls behind it, and strip by strip each one's lower part showed through the next as pale teeth.
    fn top_first(&mut self) {
        const QUAD: usize = 12;
        let strips = self.corners.len() / (QUAD * (ROWS - 1));
        let order: Vec<usize> =
            (0..ROWS - 1).flat_map(|r| (0..strips).flat_map(move |s| (0..QUAD).map(move |q| (s * (ROWS - 1) + r) * QUAD + q))).collect();
        self.corners = order.iter().map(|&k| self.corners[k]).collect();
        self.uvs = order.iter().map(|&k| self.uvs[k]).collect();
        self.uvs1 = order.iter().map(|&k| self.uvs1[k]).collect();
        self.normals = order.iter().map(|&k| self.normals[k]).collect();
    }
}

/// A tile's curtain, and the fringe along its sides (its own material).
#[derive(Default)]
pub struct Curtain {
    pub main: Mesh,
    pub fringe: Mesh,
}

/// Quads between two lines of points, `a` and `b` (in that order they face out from the rock, or up), each corner's coordinates
/// from `uv` (whether it is on `a`, its row); both sides when `two`.
pub(super) fn strip(
    out: &mut Mesh,
    a: &[[f32; 3]],
    b: &[[f32; 3]],
    uv: &dyn Fn(bool, usize) -> ([f32; 2], [f32; 2]),
    origin: [f32; 3],
    two: bool,
) {
    // Each row's normal from the rows either side of it, so the light changes smoothly where the water bends over a ledge.
    let last = a.len() - 1;
    let normals: Vec<[f32; 3]> = (0..=last)
        .map(|r| {
            let (p, q) = (r.saturating_sub(1), (r + 1).min(last));
            let down = [0, 1, 2].map(|c| (a[q][c] + b[q][c] - a[p][c] - b[p][c]) / 2.0);
            let n = normal(a[r], b[r], [0, 1, 2].map(|c| b[r][c] + down[c]));
            // (tipped off the vertical where it runs flat: lit full by the sun from above it showed as a bright strip)
            match n {
                [0.0, 0.0, 0.0] => [0.0, 0.0, 1.0],
                [x, y, z] if z.abs() > 0.5 && x.hypot(y) > 1e-3 => {
                    let k = (0.75f32).sqrt() / x.hypot(y);
                    [x * k, y * k, 0.5 * z.signum()]
                }
                n => n,
            }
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
    // (a found fall's side runs smoothly from the water's edge at its lip to the water's edge at its foot, never past it between:
    // drawn out by the same measure everywhere, a narrow fall bowed out over the rock beside its channel)
    let room = |k: f32, r: usize| {
        me.room[usize::from(k < 0.0)]
            .map(|[lip, foot]| lip + (foot - lip) * smooth((me.along[r] - me.brink) / (me.land - me.brink).max(0.1)))
    };
    // (drawn in a little over the last metre, so its foot's corners don't flare out over the ground)
    let foot_in = |r: usize| 1.0 - 0.3 * (1.0 - smooth((me.land - me.along[r]) / 1.2));
    let edge = |other: Option<&Column>, k: f32| -> Vec<[f32; 3]> {
        (0..ROWS)
            .map(|r| match other {
                Some(o) => std::array::from_fn(|q| (me.points[r][q] + o.points[r][q]) / 2.0),
                None => {
                    // (a fall's own side wavers in and out down the fall, slowly and well past its column, so its sides don't
                    // run parallel; drawn in at the lip, so its top corners are round, not square)
                    let p = me.points[r];
                    let a = me.along[r];
                    let sway = half * 0.5
                        + 0.5 * wave(lateral + k * 17.0, a / 4.5)
                        + 0.18 * wave(lateral + k * 3.0, a / 1.8)
                        + 0.08 * wave(lateral - k * 5.0, a / 0.9);
                    let round = 1.0 - 0.45 * (1.0 - smooth((a - me.brink + 0.2) / 1.6));
                    // (within its room, the rest of it the fringe's)
                    let w = k * room(k, r)
                        .map_or(sway * round * foot_in(r), |w| (w + SOFT) * (0.15 + 0.3 * wave(lateral + k * 17.0, a / 2.5)) - SOFT);
                    [p[0] + side[0] * w, p[1] + side[1] * w, p[2]]
                }
            })
            .collect()
    };
    let (l, r) = (edge(left, 1.0), edge(right, -1.0));
    // (at a join, halfway to the neighbour's place along the lip, so both give the seam the same u)
    let start = |o: &Column| [o.points[0][0] + o.dir[0] * OVERLAP, o.points[0][1] + o.dir[1] * OVERLAP];
    let seam = |o: Option<&Column>, k: f32| {
        o.map_or(lateral + k * half, |o| {
            let (a, b) = (start(me), start(o));
            lateral + ((b[0] - a[0]) * side[0] + (b[1] - a[1]) * side[1]) / 2.0
        })
    };
    let (ul, ur) = (seam(left, 1.0), seam(right, -1.0));
    let total = me.along[ROWS - 1] - me.along[0];
    let v = |row: usize| -(me.along[row].max(0.0) + 0.25).sqrt() * FLOW_DOWN;
    // (the first: from the edge it last left, negative before the brink, BACK and less over the upper water, and LEDGE_LIP on
    // from each later edge, so the shader's fade-in at the lip is the brink's alone and nothing jumps between two edges; the
    // second: to its landing or, nearer, a ledge it lands on)
    let second = |row: usize| {
        let a = me.along[row];
        let lip = match me.launches.iter().rposition(|&l| l <= a) {
            // (with a dry lip, from where it comes out onto it: the sheet shows from there, not only over the brink)
            None | Some(0) if me.shore > 0.0 => a - me.shore,
            None => a - me.brink,
            Some(0) => a - me.launches[0],
            Some(k) => a - me.launches[k] + LEDGE_LIP,
        };
        // (a ledge counted 0.8 m further, so its foam shows but the sheet doesn't fade out there as at its foot)
        let land = me.ledges.iter().map(|&l| (a - l).abs() + 0.8).fold(me.land - a, f32::min);
        [if a < me.shore - 1e-4 { BACK + a } else { lip }, land]
    };
    let uv = |on_left: bool, row: usize| -> ([f32; 2], [f32; 2]) {
        let u = if on_left { ul } else { ur };
        match look {
            Look::Flow => ([u / FLOW_ACROSS, v(row)], second(row)),
            Look::Stock => ([if on_left { 0.0 } else { 1.0 }, 1.0 - (me.along[row] - me.along[0]) / total.max(1e-3)], second(row)),
        }
    };
    strip(&mut c.main, &l, &r, &uv, origin, true);
    // A side with no column beyond it: a fringe fading out (its texture's alpha runs 0 to 1 across u).
    if look == Look::Flow {
        for (k, nb, inner) in [(1.0f32, left, &l), (-1.0, right, &r)] {
            if nb.is_some() {
                continue;
            }
            // (a little wider lower down, as the water spreads; more read as a flared hem; its u kept off the texture's wrap,
            // which drew a line down the join)
            let outer: Vec<[f32; 3]> = inner
                .iter()
                .enumerate()
                .map(|(r, p)| {
                    if let Some(w) = room(k, r) {
                        let q = me.points[r];
                        // (a hand past the water's edge, so it ends in the bank, not short of it)
                        let w = k * (w + SOFT / 3.0);
                        return [q[0] + side[0] * w, q[1] + side[1] * w, q[2]];
                    }
                    let w = k
                        * FRINGE
                        * (0.6 + 0.5 * wave(lateral - k * 31.0, me.along[r] / 2.0))
                        * (0.7 + 0.45 * r as f32 / (ROWS - 1) as f32)
                        * foot_in(r);
                    [p[0] + side[0] * w, p[1] + side[1] * w, p[2]]
                })
                .collect();
            // (no foam on the fringe: stretched across it, the foam's noise drew sideways smears)
            let fuv = |is_outer: bool, row: usize| {
                let [lip, land] = second(row);
                ([if is_outer { 0.02 } else { 0.98 }, v(row)], [lip, if land >= 0.0 { land + 3.0 } else { land }])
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

/// A drawn fall's column `k` (of `cols`, a sample `s` apart) into `c`.
fn emit_drawn(c: &mut Curtain, cols: &[([f32; 2], Option<Column>)], k: usize, s: f32, look: Look, origin: [f32; 3]) {
    let Some(me) = cols[k].1.as_ref() else { return };
    let (l, r, _) = drawn_sides(cols, k);
    // (its place along the lip: across the flow, as each neighbour's seam takes it)
    let p = cols[k].0;
    emit(c, me, l, r, s / 2.0, -me.dir[1] * p[0] + me.dir[0] * p[1], look, origin);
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

/// The columns from each sample asked, as [`sheet_columns`] gives them.
type Columns = HashMap<(i64, i64), Vec<Column>>;

/// Column `me`'s neighbour along the lip (`me` from sample (i, j)), to the left of its flow (`k` 1) or its right (-1), and its
/// sample: the nearest of the 8 samples round it falling about the same way.
fn beside(hm: &heightmap::Heightmap, cache: &mut Columns, (i, j): (i64, i64), me: &Column, k: f32) -> Option<((i64, i64), Column)> {
    let mut best: Option<(f32, (i64, i64), Column)> = None;
    for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
        if (di as f32 * -me.dir[1] + dj as f32 * me.dir[0]) * k <= 0.25 {
            continue;
        }
        let at = (i + di, j + dj);
        let dist = ((di * di + dj * dj) as f32).sqrt();
        for o in cache.entry(at).or_insert_with(|| sheet_columns(hm, at.0, at.1)) {
            if o.dir[0] * me.dir[0] + o.dir[1] * me.dir[1] > 0.6 && best.as_ref().is_none_or(|b| dist < b.0) {
                best = Some((dist, at, o.clone()));
            }
        }
    }
    best.map(|(_, at, o)| (at, o))
}

/// Whether the fall of column `me` (from sample (i, j)) goes on past its side `k` (as [`beside`]'s) though no column joins it there: at
/// a lip's corner two lie a sample or two apart, falling different ways. Its side overlaps theirs, as a slot between them would show.
fn goes_on(hm: &heightmap::Heightmap, cache: &mut Columns, (i, j): (i64, i64), me: &Column, k: f32) -> bool {
    (-3..=3).flat_map(|dj| (-3..=3).map(move |di| (di, dj))).any(|(di, dj): (i64, i64)| {
        // (to that side as either of the two falls: at a corner one lies straight behind the other)
        let to_side = |c: &Column| (di as f32 * -c.dir[1] + dj as f32 * c.dir[0]) * k > 0.5;
        let at = (i + di, j + dj);
        let cols = cache.entry(at).or_insert_with(|| sheet_columns(hm, at.0, at.1)).clone();
        cols.iter().any(|o| (to_side(me) || to_side(o)) && o.dir[0] * me.dir[0] + o.dir[1] * me.dir[1] > 0.2 && !strays(hm, cache, at, o))
    })
}

/// Whether column `me` (from sample `at`) is one of a fall's few last to a side that land [`STRAY`] m further on than those beside
/// them: past the channel's edge, they run on down the rock beside it, not into the water the fall lands in.
fn strays(hm: &heightmap::Heightmap, cache: &mut Columns, at: (i64, i64), me: &Column) -> bool {
    let on = |c: &Column| c.foot[0] * me.dir[0] + c.foot[1] * me.dir[1];
    [1.0, -1.0].into_iter().any(|k| {
        // (outward to the side's end, then inward to one landing well short of all of them)
        let (mut least, mut n) = (on(me), 1);
        let (mut p, mut c) = (at, me.clone());
        while let Some((q, o)) = beside(hm, cache, p, &c, k) {
            (least, n) = (least.min(on(&o)), n + 1);
            if n > STRAYS {
                return false;
            }
            (p, c) = (q, o);
        }
        (p, c) = (at, me.clone());
        while n <= STRAYS {
            let Some((q, o)) = beside(hm, cache, p, &c, -k) else { return false };
            if least - on(&o) > STRAY {
                return true;
            }
            (least, n) = (least.min(on(&o)), n + 1);
            (p, c) = (q, o);
        }
        false
    })
}

/// The part of [`curtain`] its found falls draw.
fn found_curtain(hm: &heightmap::Heightmap, tx: usize, ty: usize, origin: [f32; 3], look: Look) -> Curtain {
    let mut c = Curtain::default();
    let s = hm.spacing;
    if !hm.water.is_empty() {
        let mut cache: Columns = HashMap::new();
        for (i, j) in tile_samples(hm, tx, ty) {
            if hm.surface_level(i, j).is_none() {
                continue;
            }
            for mut me in cache.entry((i, j)).or_insert_with(|| sheet_columns(hm, i, j)).clone() {
                if strays(hm, &mut cache, (i, j), &me) {
                    continue;
                }
                let mut near = |k: f32| {
                    let (at, o) = beside(hm, &mut cache, (i, j), &me, k)?;
                    (!strays(hm, &mut cache, at, &o)).then_some(o)
                };
                let (l, r) = (near(1.0), near(-1.0));
                for (q, k) in [1.0, -1.0].into_iter().enumerate() {
                    if goes_on(hm, &mut cache, (i, j), &me, k) {
                        me.room[q] = None;
                    }
                }
                let lateral = (i as f32 * -me.dir[1] + j as f32 * me.dir[0]) * s;
                emit(&mut c, &me, l.as_ref(), r.as_ref(), s / 2.0, lateral, look, origin);
            }
        }
    }
    c.main.top_first();
    c.fringe.top_first();
    c
}

/// Tile (tx, ty)'s curtain, its (0, 0, 0) at area point `origin`.
pub fn curtain(tx: usize, ty: usize, origin: [f32; 3], look: Look) -> Curtain {
    let Some(hm) = heightmap::current() else { return Curtain::default() };
    let s = hm.spacing;
    let mut c = found_curtain(&hm, tx, ty, origin, look);
    for cols in drawn_falls(&hm).iter() {
        for k in 0..cols.len() {
            if in_tile(cols[k].0, tx, ty) {
                emit_drawn(&mut c, cols, k, s, look, origin);
            }
        }
    }
    c
}

/// Every column of the area, found and drawn, with whether it wants a sound (a drawn fall may not). `sheet`: the found ones as
/// the curtain draws them ([`sheet_columns`]), else along the grid.
fn all_columns(hm: &Arc<heightmap::Heightmap>, sheet: bool) -> Vec<(Column, bool)> {
    let mut out = Vec::new();
    let mut cache: Columns = HashMap::new();
    if !hm.water.is_empty() {
        for ty in 0..super::tiles_y() {
            for tx in 0..super::tiles_x() {
                for (i, j) in tile_samples(hm, tx, ty) {
                    if hm.surface_level(i, j).is_some() {
                        if sheet {
                            let cols = cache.entry((i, j)).or_insert_with(|| sheet_columns(hm, i, j)).clone();
                            out.extend(cols.into_iter().filter(|c| !strays(hm, &mut cache, (i, j), c)).map(|c| (c, true)));
                        } else {
                            out.extend(grid_columns(hm, i, j).into_iter().map(|c| (c, true)));
                        }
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

/// Whether a fall of the loaded area covers the mouth of its entrance `e` (entrance.rs `covered`); found once an area.
pub fn covers(e: &heightmap::Entrance) -> bool {
    static CACHE: Mutex<Option<(u64, usize, Vec<u32>)>> = Mutex::new(None);
    let Some(hm) = heightmap::current() else { return false };
    let key = (hm.serial, Arc::as_ptr(&hm) as usize);
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !cache.as_ref().is_some_and(|c| (c.0, c.1) == key) {
        let cols = all_columns(&hm, true);
        let under = hm.entrances.iter().filter(|e| super::entrance::covered(e, cols.iter().map(|(c, _)| c.points.as_slice())));
        *cache = Some((key.0, key.1, under.map(|e| e.id).collect()));
    }
    cache.as_ref().is_some_and(|c| c.2.contains(&e.id))
}

/// The columns and falls [`spray_points`] last found, with the area it found them in.
static FOUND: Mutex<Option<(u64, usize, usize, usize)>> = Mutex::new(None);

/// The loaded area's columns as the curtain draws them, and the falls they make (for the export's log): as [`spray_points`]
/// found them, else found now.
pub fn counts() -> (usize, usize) {
    let Some(hm) = heightmap::current() else { return (0, 0) };
    let key = (hm.serial, Arc::as_ptr(&hm) as usize);
    if let Some((serial, at, columns, falls)) = *FOUND.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        && (serial, at) == key
    {
        return (columns, falls);
    }
    let cols = all_columns(&hm, true);
    (cols.len(), group(&cols, hm.spacing).len())
}

/// A fall: its columns' feet, the way it falls (a bearing, radians anticlockwise from east), whether it wants a sound (none when
/// a drawn fall in it was turned silent), and its drop (m).
pub type Group = (Vec<[f32; 3]>, f32, bool, f32);

/// The loaded area's falls.
pub fn groups() -> Vec<Group> {
    let Some(hm) = heightmap::current() else { return Vec::new() };
    group(&all_columns(&hm, false), hm.spacing)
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
    let mut by: HashMap<usize, (Vec<[f32; 3]>, [f32; 2], bool, f32)> = HashMap::new();
    for (k, (c, sound)) in cols.iter().enumerate() {
        let e = by.entry(root(&mut parent, k)).or_insert_with(|| (Vec::new(), [0.0; 2], true, 0.0));
        e.0.push(c.foot);
        e.1[0] += c.dir[0];
        e.1[1] += c.dir[1];
        // (a drawn fall turned silent keeps the fall it joins silent too)
        e.2 &= *sound;
        e.3 = c.points.iter().fold(e.3, |d, p| d.max(p[2] - c.foot[2]));
    }
    let mut out: Vec<Group> = by.into_values().map(|(f, d, s, h)| (f, d[1].atan2(d[0]), s, h)).collect();
    out.sort_by(|a, b| a.0[0][0].total_cmp(&b.0[0][0]).then(a.0[0][1].total_cmp(&b.0[0][1])));
    out
}

/// The spray at the feet of the loaded area's falls: (point, bearing), one every SPRAY_EVERY m along each.
/// With each its scale: [`DRY_SPRAY`] where a drawn fall lands on dry ground. At the feet of the columns the curtain draws:
/// along the grid, a fall at a bend had its mist beside it.
pub fn spray_points() -> Vec<([f32; 3], f32, f32)> {
    let Some(hm) = heightmap::current() else { return Vec::new() };
    let cols = all_columns(&hm, true);
    let key = |p: [f32; 3]| ((p[0] * 100.0).round() as i64, (p[1] * 100.0).round() as i64);
    let dry: std::collections::HashSet<_> = cols.iter().filter(|(c, _)| !c.wet).map(|(c, _)| key(c.foot)).collect();
    let groups = group(&cols, hm.spacing);
    *FOUND.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some((hm.serial, Arc::as_ptr(&hm) as usize, cols.len(), groups.len()));
    spray_of(&groups).into_iter().map(|(p, b)| (p, b, if dry.contains(&key(p)) { DRY_SPRAY } else { 1.0 })).collect()
}

pub fn spray_of(groups: &[Group]) -> Vec<([f32; 3], f32)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (feet, bearing, ..) in groups {
        // (in each cell the foot a hash picks, not the first: one every SPRAY_EVERY m exactly read as a row of evenly spaced puffs)
        let pick = |f: &[f32; 3]| ((f[0] * 7.31 + f[1] * 3.17).sin() * 43758.547).fract().abs();
        let mut best: std::collections::BTreeMap<(i64, i64), [f32; 3]> = std::collections::BTreeMap::new();
        for f in feet {
            let cell = ((f[0] / SPRAY_EVERY).floor() as i64, (f[1] / SPRAY_EVERY).floor() as i64);
            if seen.contains(&cell) {
                continue;
            }
            let e = best.entry(cell).or_insert(*f);
            if pick(f) < pick(e) {
                *e = *f;
            }
        }
        for (cell, f) in best {
            seen.insert(cell);
            out.push((f, *bearing));
        }
    }
    out
}

/// A stock sound at a fall's foot: its blueprint, where it stands and how far it is heard (m).
pub type Sound = (&'static str, [f32; 3], f32);

/// The sounds at the feet of falls `groups`, for each that wants any: one every SOUND_EVERY m along its foot, the large stock
/// sound for a wide or tall fall. `own`: waterfall sounds the builder placed; each stands for those within OWN_SOUND_REACH of it.
pub fn sounds(groups: &[Group], spacing: f32, own: &[[f32; 2]]) -> Vec<Sound> {
    let flat = |a: &[f32; 3], b: &[f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let furthest = |feet: &[[f32; 3]], from: [f32; 3]| feet.iter().copied().max_by(|a, b| flat(a, &from).total_cmp(&flat(b, &from)));
    let mut falls: Vec<(f32, Vec<Sound>)> = Vec::new();
    for (feet, _, _, drop) in groups.iter().filter(|g| g.2) {
        // (one end of the foot: the furthest from any of it)
        let Some(end) = feet.first().and_then(|&f| furthest(feet, f)) else { continue };
        let along: Vec<(f32, [f32; 3])> = feet.iter().map(|f| (flat(f, &end), *f)).collect();
        // (its width: the feet's spread, and a column's own)
        let width = along.iter().fold(0.0f32, |w, a| w.max(a.0)) + spacing;
        let resref = if width >= LARGE_SOUND || *drop >= LARGE_DROP { SOUND_LARGE } else { SOUND_SMALL };
        let n = ((width / SOUND_EVERY).round() as usize).clamp(1, MOST_SOUNDS);
        // (the middle of each equal stretch of the foot)
        let at = (0..n).map(|k| width * (k as f32 + 0.5) / n as f32 - spacing * 0.5);
        let foot = |at: f32| along.iter().min_by(|a, b| (a.0 - at).abs().total_cmp(&(b.0 - at).abs())).map(|a| a.1);
        falls.push((width * drop, at.filter_map(foot).map(|f| (resref, f, (HEARD + drop).min(FAR_HEARD))).collect()));
    }
    falls.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Sound> = Vec::new();
    for (_, mut fall) in falls {
        fall.retain(|(_, f, _)| {
            !own.iter().any(|o| (o[0] - f[0]).hypot(o[1] - f[1]) <= OWN_SOUND_REACH) && !out.iter().any(|o| flat(&o.1, f) < FALLS_APART)
        });
        out.append(&mut fall);
    }
    out
}

/// The curtain's colour: white water half way to the area's water tint (Atmosphere), lit from within a little since
/// a vertical face gets only the area's ambient light. As mesh properties, after its transparency hint.
pub fn props(tint: Option<[f32; 3]>) -> String {
    let t = tint.unwrap_or([0.80, 0.88, 0.92]);
    let c = t.map(|v| 1.0 - (1.0 - v) * 0.5);
    let f = |v: f32| format!("{v:.3}");
    format!(
        "  transparencyhint 2\n  ambient {0} {1} {2}\n  diffuse {0} {1} {2}\n  selfillumcolor {3} {4} {5}\n",
        f(c[0]),
        f(c[1]),
        f(c[2]),
        f(c[0] * 0.45),
        f(c[1] * 0.45),
        f(c[2] * 0.45)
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
            let mut f = ((f - 0.3) / 0.45).clamp(0.0, 1.0);
            if !fringe {
                // (heavier and lighter bands of water across the sheet, slowly changing down it, so the streaks aren't even)
                f = (f * (0.45 + 0.9 * noise(u, v, 5, 1, 12))).clamp(0.0, 1.0);
            }
            let fx = x as f32 / (w - 1) as f32;
            if fringe {
                // (no streaks at all: out at the edge they ran along its waver as stacked lines, and one along its inner edge
                // drew a bright border, so the side read as a ribbon; a soft broken mist continuing the sheet instead)
                f = 0.2 + 0.5 * noise(u, v, 6, 10, 9) + 0.2 * noise(u, v, 12, 24, 11);
            }
            // (between the streaks the water is thin and tinted, the rock showing through; the streaks white and dense)
            let (base, top) = ([0.78, 0.86, 0.86], [0.97, 0.99, 0.99]);
            let mut rgb: [f32; 3] = std::array::from_fn(|k| base[k] + (top[k] - base[k]) * f);
            let mut a = 0.42 + 0.55 * f.powf(1.2);
            if fringe {
                // (ragged in broad soft tongues, not single strands: thin ones read as wires from afar)
                let reach = 0.55 * noise(u, v, 4, 3, 7) + 0.25 * noise(u, v, 8, 5, 8) + 0.2 * noise(u, v, 16, 14, 10);
                // (fading from its inner edge all the way across, so it has no edge of its own)
                let t = ((fx - 0.5 * (1.0 - reach)) / (0.5 + 0.5 * reach)).clamp(0.0, 1.0);
                a = (0.3 + 0.25 * f) * t * t * (3.0 - 2.0 * t);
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
    use std::f32::consts::FRAC_1_SQRT_2;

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
    fn a_found_fall_lands_on_the_dry_floor_before_a_cave_behind_it() {
        // A 12 m drop onto a shelf 8 m wide standing over the pool past it (js/falls.js's test).
        struct Shelf(bool);
        impl Terrain for Shelf {
            fn ground(&self, x: f32, _: f32) -> f32 {
                if x < 0.5 {
                    11.0
                } else if x < 8.5 {
                    0.2
                } else {
                    -2.0
                }
            }
            fn water(&self, x: f32, _: f32) -> Option<f32> {
                if x < 0.5 {
                    Some(12.0)
                } else if x < 8.5 {
                    None
                } else {
                    Some(0.0)
                }
            }
            fn lands(&self, _: f32, _: f32, _: f32) -> bool {
                self.0
            }
        }
        assert!(march(&Shelf(false), [0.0, 0.0], [1.0, 0.0], 12.0, Ends::Water).is_none(), "a ledge that long is dry ground");
        let c = march(&Shelf(true), [0.0, 0.0], [1.0, 0.0], 12.0, Ends::Water).expect("a fall");
        assert!(c.foot[0] > 1.0 && c.foot[0] < 4.0 && (c.foot[2] - 0.2).abs() < 1e-4 && !c.wet && c.grounded, "{:?}", c.foot);
    }

    #[test]
    fn a_fall_from_a_deep_pool_starts_at_its_lip_not_on_the_bed_rising_to_it() {
        // A pool 1.5 m deep at 7.5 right up to a lip 2 cm over it, 0.6 m wide, then a drop to water at 0.8. As the area's grid
        // gives it, the water ends half a sample before the lip, over the bed still rising to it.
        let ground = |x: f32, _: f32| match x {
            x if x < 0.0 => 6.0,
            x if x < 0.6 => 6.0 + 1.52 * x / 0.6,
            x if x < 1.2 => 7.52,
            _ => 0.3,
        };
        let water = |x: f32, _: f32| {
            if x < 0.3 {
                Some(7.5)
            } else if x > 1.5 {
                Some(0.8)
            } else {
                None
            }
        };
        let c = march(&T(ground, water), [0.0, 0.0], [1.0, 0.0], 7.5, Ends::Water).unwrap();
        assert!(c.wet && c.brink > 1.15 && c.brink < 1.3, "leaves its lip, not the pool's bed: {}", c.brink);
        assert!((c.shore - 0.6).abs() < 0.06, "comes out onto the lip at the water's edge: {}", c.shore);
        for (p, a) in c.points.iter().zip(&c.along) {
            assert!(p[0] > 0.55 || p[2] <= 7.53, "over the pool it lies at its water: {p:?}");
            assert!(*a <= c.shore || *a >= c.brink || p[2] >= 7.545, "over the lip it covers it: {p:?}");
        }
        // Nothing of it shows over the pool: it shows from the water's edge on.
        let mut out = Curtain::default();
        emit(&mut out, &c, None, None, 0.3125, 0.0, Look::Flow, [0.0; 3]);
        for (p, t) in out.main.corners.iter().zip(&out.main.uvs1) {
            assert!((p[0] > 0.5 || t[0] < BACK + 1.0) && (p[0] < 0.65 || t[0] > 0.0), "{p:?}: {t:?}");
        }
        // A drawn fall is as it was: no lip of its own.
        let d = march(&T(ground, water), [1.0, 0.0], [1.0, 0.0], 7.56, Ends::Drawn { height: 0.0 }).unwrap();
        assert_eq!(d.shore, 0.0);
    }

    #[test]
    fn a_narrow_channels_fall_keeps_inside_it_all_the_way_down() {
        // (channel.json: the showcase vale's lowest step but one, its channel 3 m wide between rock)
        let hm = areas::shared("channel");
        let drawn: Vec<[f32; 3]> = (0..2)
            .flat_map(|ty| (0..2).map(move |tx| (tx, ty)))
            .flat_map(|(tx, ty)| {
                let c = found_curtain(&hm, tx, ty, [0.0; 3], Look::Flow);
                [c.main.corners, c.fringe.corners].concat()
            })
            .filter(|p| p[1] > 9.0 && p[1] < 13.4 && p[2] > 6.6)
            .collect();
        assert!(!drawn.is_empty());
        // The water above it reaches from 14.4 to 16.9 m, the water it lands in from 14.4 to 16.9: no side past the next sample out.
        for p in drawn {
            assert!(p[0] > 13.9 && p[0] < 17.4, "out over the rock beside its channel at {p:?}");
        }
    }

    /// A lake 1.6 m deep on a plateau at 9 m, its water at 8.8 m to x 5.6 to 24.4 at its south shore, spilling between x 11 and
    /// 19 over a level lip at 8.82 m, 1.2 m wide, into water at 2.8 m.
    fn spilling_lake() -> heightmap::Heightmap {
        let (n, s) = (65usize, 0.625f32);
        let (mut data, mut water) = (vec![0.0f32; n * n], vec![f32::NAN; n * n]);
        for j in 0..n {
            for i in 0..n {
                let (x, y) = (i as f32 * s, j as f32 * s);
                let lip = 8.82 + ((x - 15.0).abs() - 4.0).max(0.0) * 0.35;
                let h = match y {
                    y if y < 16.9 => 2.0,
                    y if y < 20.3 => 2.0 + (y - 16.9) * 2.0,
                    _ if (x - 15.0).abs() > 9.5 || y > 35.0 => 9.0,
                    y => (lip - (y - 21.4).max(0.0) * 1.3).clamp(7.2, 9.0),
                };
                data[j * n + i] = h;
                if h < 8.8 && y > 20.3 {
                    water[j * n + i] = 8.8;
                } else if h < 2.8 {
                    water[j * n + i] = 2.8;
                }
            }
        }
        heightmap::Heightmap { spacing: s, width: n, height: n, data, water, ..heightmap::tests::plain() }
    }

    #[test]
    fn a_lake_spills_no_wider_than_its_lip_and_fades_out_at_its_sides() {
        let hm = spilling_lake();
        let parts: Vec<Curtain> = (0..3).map(|tx| found_curtain(&hm, tx, 2, [0.0; 3], Look::Flow)).collect();
        // Every column falls straight off the lip: none from the lip's ends slantwise across the whole fall.
        for (i, j) in (0..64).flat_map(|j| (0..64).map(move |i| (i, j))) {
            assert!(sheet_columns(&hm, i, j).iter().all(|c| c.dir == [0.0, -1.0]), "slantwise from {i}, {j}");
        }
        let (mut least, mut most) = (f32::MAX, f32::MIN);
        for c in &parts {
            for m in [&c.main, &c.fringe] {
                for (p, t) in m.corners.iter().zip(&m.uvs1) {
                    // (over the lip, where it shows)
                    if t[0] > BACK + 1.0 && p[1] > 20.4 {
                        (least, most) = (least.min(p[0]), most.max(p[0]));
                        assert!(p[1] < 22.1, "shows over the lake at {p:?}");
                    }
                }
            }
        }
        // (the lip is under the film to 11.0 - 0.1 and 19.0 + 0.1 m)
        assert!(least > 10.7 && most < 19.3, "over the lip from {least} to {most}");
        assert!(least < 11.3 && most > 18.7, "short of the lip's ends: {least} to {most}");
        // Its two sides fade out, and it is drawn from the top down, so no strip's foot shows through the next one's lip.
        let fringes: usize = parts.iter().map(|c| c.fringe.corners.len()).sum();
        assert_eq!(fringes, 2 * (ROWS - 1) * 12, "a fringe each side");
        for c in parts.iter().filter(|c| !c.main.corners.is_empty()) {
            assert!(c.main.uvs.windows(12).step_by(12).all(|w| w[0][1] >= w[11][1] - 1e-4));
            assert!(c.main.uvs[0][1] >= c.main.uvs[c.main.uvs.len() - 1][1]);
        }
    }

    #[test]
    fn a_fall_beside_a_higher_wall_stays_under_its_water() {
        // (a wall to 12 m along its north side, inside its width: the sheet once climbed it, metres over the pool it fell from)
        let walled = |x: f32, y: f32| if y > 0.6 && (9.0..14.0).contains(&x) { 12.0 } else { cliff(x, y) };
        let c = march(&T(walled, pools), [9.4, 0.0], [1.0, 0.0], 7.2, Ends::Water).expect("a fall");
        let top = c.points.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!(top <= 7.2 + OFF_ROCK + BANK + 1e-4, "up to {top}");
        assert!(c.wet && (c.foot[2] - 0.7).abs() < 1e-4);
    }

    #[test]
    fn low_banks_beside_a_narrow_streams_brink_dont_lift_its_water() {
        // (banks 8 cm over the water, inside the sheet's width: it stood 20 cm over the stream before it fell; its sill is at 7.22)
        let banked = |x: f32, y: f32| if y.abs() > 0.4 && (8.0..11.5).contains(&x) { 7.28 } else { cliff(x, y) };
        let c = march(&T(banked, pools), [9.4, 0.0], [1.0, 0.0], 7.2, Ends::Water).expect("a fall");
        let top = c.points.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!(top <= 7.22 + FILM + 1e-4, "up to {top}");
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
    fn no_fall_runs_over_a_dry_hump_standing_over_its_water() {
        // Past a stream's step: its lip 2 cm over the water above, a dip a sample wide, a hump, then the cliff to the water
        // below. The water is still in flight at the hump's side, and landed on top of it.
        // (its sides rising across it, as a stream's cut does: the water rests on the highest across its width)
        let ground = |hump: f32| {
            move |x: f32, y: f32| {
                let side = if (22.5..25.0).contains(&x) { 0.3 * y.abs() } else { 0.0 };
                side + if x < 20.0 {
                    8.9
                } else if x < 22.5 {
                    9.52
                } else if x < 23.125 {
                    9.52 - (9.52 - 8.4) * (x - 22.5) / 0.625
                } else if x < 23.75 {
                    8.4 + (hump - 8.4) * (x - 23.125) / 0.625
                } else if x < 25.0 {
                    hump
                } else if x < 27.0 {
                    hump - 3.75 * (x - 25.0)
                } else {
                    1.9
                }
            }
        };
        let water = |x: f32, _: f32| {
            if x < 20.0 {
                Some(9.5)
            } else if x >= 27.0 {
                Some(2.5)
            } else {
                None
            }
        };
        assert!(march(&T(ground(9.9), water), [19.4, 0.0], [1.0, 0.0], 9.5, Ends::Water).is_none(), "over the hump");
        // (a hump as high as the water: it runs over it, and falls)
        assert!(march(&T(ground(9.5), water), [19.4, 0.0], [1.0, 0.0], 9.5, Ends::Water).is_some_and(|c| c.wet));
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
        assert_eq!(out.main.corners.len(), (ROWS - 1) * 12);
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
                Terrain::ground(self, x, y).max(mesh_ground(self, x, y))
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
    fn a_fall_drawn_over_a_cave_runs_over_its_hood_and_lands_before_its_mouth() {
        // A 12 m cliff facing west, its foot at x 22.5, a cave cut into it there (its floor and apron level at 0) and a fall drawn
        // along the cliff's top over it (js/falls.js's test: the same numbers).
        let (s, n) = (0.625f32, 97usize);
        let e = heightmap::Entrance {
            id: 1,
            x: 22.5,
            y: 25.0,
            dir: 0.0,
            width: 2.5,
            depth: 4.0,
            floor: 0.0,
            rock: None,
            link: None,
            door: None,
            no_door: false,
            ..heightmap::Entrance::options(&serde_json::json!({ "kind": "waterfall" }))
        };
        let mut data = vec![0.0; n * n];
        for j in 0..n {
            for i in 0..n {
                let (x, y) = (i as f32 * s, j as f32 * s);
                let (u, v) = e.local(x, y);
                let cut = v.abs() <= 1.25 && (-1.5..=4.0).contains(&u);
                data[j * n + i] = if cut { 0.0 } else { (6.0 * (x - 22.5)).clamp(0.0, 12.0) };
            }
        }
        let hm = heightmap::Heightmap {
            spacing: s,
            width: n,
            height: n,
            data,
            water: vec![f32::NAN; n * n],
            entrances: vec![e.clone()],
            ..heightmap::tests::plain()
        };
        let fall = heightmap::Fall { lip: vec![[25.0, 21.0], [25.0, 29.0]], height: 0.0, sound: true };
        // (the columns from the lip over the mouth: each falls, and lands before it)
        let over: Vec<Option<Column>> =
            drawn(&hm, &fall, s).into_iter().filter(|(p, _)| (p[1] - e.y).abs() < 1.25).map(|(_, c)| c).collect();
        assert!(over.len() >= 3, "{} columns over the mouth", over.len());
        for c in &over {
            let c = c.as_ref().expect("falls");
            let (u, _) = e.local(c.foot[0], c.foot[1]);
            assert!(u < 0.0, "lands at u {u}, inside the cave");
            assert!(c.points.iter().all(|p| {
                let (u, v) = e.local(p[0], p[1]);
                !(u > 0.0 && u < e.depth && v.abs() < 1.25 && p[2] < e.floor + crate::generator::entrance::under(&e, u, v))
            }));
        }
    }

    /// A 12 m cliff facing west at x 22.5, 2 m thick, a cave behind falling water cut into its foot, with the ground its carving
    /// changed as the editor saves it (`was`), or without.
    fn cliff_cave(was: bool) -> (heightmap::Entrance, impl Fn(f32, f32) -> f32) {
        use base64::Engine;
        let cliff = |x: f32| (6.0 * (x - 22.5)).clamp(0.0, 12.0);
        let mut list = Vec::new();
        for (i, j) in (-3..=8).flat_map(|i| (-3..=3).map(move |j| (i, j))) {
            let x = (36 + i) as f32 * 0.625;
            for v in [i as f32, j as f32, cliff(x), 0.0, 0.0] {
                list.extend(v.to_le_bytes());
            }
        }
        let mut j =
            serde_json::json!([{ "id": 1, "x": 22.5, "y": 25, "dir": 0, "width": 2.5, "depth": 4, "floor": 0, "kind": "waterfall" }]);
        if was {
            j[0]["was"] = base64::engine::general_purpose::STANDARD.encode(list).into();
        }
        let e = heightmap::entrances_of(&j).unwrap().remove(0);
        let cut = e.clone();
        let ground = move |x: f32, y: f32| {
            let (u, v) = cut.local(x, y);
            if v.abs() <= 1.25 && (-1.5..=4.0).contains(&u) { 0.0 } else { cliff(x) }
        };
        (e, ground)
    }

    #[test]
    fn a_roof_over_a_cave_in_a_cliff_is_the_cliff_as_it_was() {
        let (e, h) = cliff_cave(true);
        assert_eq!(e.was.len(), 12 * 7);
        for (u, v) in (26..40).flat_map(|u| [-1.0, 0.0, 1.0].map(|v| (u as f32 / 10.0, v))) {
            let top = crate::generator::entrance::top(&e, u, v, &h);
            assert!((top - 12.0).abs() < 0.05, "at u {u} v {v}: {top}");
        }
    }

    #[test]
    fn a_fall_over_a_cave_is_thrown_clear_of_the_rock_over_its_mouth() {
        let (e, h) = cliff_cave(true);
        struct Cave<'a, F>(&'a [heightmap::Entrance], F);
        impl<F: Fn(f32, f32) -> f32> Terrain for Cave<'_, F> {
            fn ground(&self, x: f32, y: f32) -> f32 {
                let g = (self.1)(x, y);
                crate::generator::entrance::hood_top(self.0, x, y, &self.1).map_or(g, |t| t.max(g))
            }
            fn water(&self, x: f32, _: f32) -> Option<f32> {
                (x > 25.0).then_some(12.4)
            }
            fn mouth(&self, x: f32, y: f32) -> Option<f32> {
                crate::generator::entrance::mouth_floor(self.0, x, y)
            }
            fn lands(&self, x: f32, y: f32, z: f32) -> bool {
                crate::generator::entrance::fall_lands(self.0, x, y, z)
            }
        }
        let caves = [e.clone()];
        let t = Cave(&caves, h);
        let lines: Vec<Column> =
            (0..=6).map(|k| march(&t, [25.3, 23.5 + 0.5 * k as f32], [-1.0, 0.0], 12.4, Ends::Water).expect("a fall")).collect();
        for c in &lines {
            let (u, _) = e.local(c.foot[0], c.foot[1]);
            assert!(u < 0.0 && c.foot[2].abs() < 0.3, "lands at {:?}", c.foot);
            // Never level over a ledge on its way, and clear of the rock.
            let air: Vec<_> = c.points.iter().filter(|p| p[2] < 11.0 && p[2] > 1.0).collect();
            assert!(air.len() > 3 && air.windows(2).all(|w| w[0][2] - w[1][2] > (w[0][0] - w[1][0]).abs()), "{air:?}");
            assert!(air.iter().all(|p| p[2] > t.ground(p[0], p[1]) + OFF_ROCK), "{air:?}");
        }
        // Nor does the ragged lip of that rock come through the sheet between two columns.
        for k in 0..=60 {
            let y = 23.6 + 0.04 * k as f32;
            let v = e.local(e.x, y).1;
            let u = crate::generator::entrance::lip(&e, v);
            let z = e.floor + crate::generator::entrance::top(&e, u, v, &t.1);
            let across = (y - 23.5) / 0.5;
            let sheet = |c: &Column| {
                let w = c.points.windows(2).find(|w| w[0][2] >= z && w[1][2] < z).expect("water at the lip's height");
                w[0][0] + (w[1][0] - w[0][0]) * (w[0][2] - z) / (w[0][2] - w[1][2])
            };
            let (n, f) = (across as usize, across.fract());
            let x = sheet(&lines[n]) + (sheet(&lines[n + 1]) - sheet(&lines[n])) * f;
            let out = u - e.local(x, y).0;
            assert!(out > 0.05, "the lip is {out} m behind the water at {y}");
        }
        // So the mouth has no water of its own; it has where the fall is only beside it.
        let covered = |from: usize| crate::generator::entrance::covered(&e, lines[from..].iter().map(|c| c.points.as_slice()));
        assert!(covered(0) && !covered(4));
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
    fn over_a_diagonal_lip_the_curtain_falls_straight_off_it_one_column_a_sample() {
        // A pond south-west of the line x + y = 30, its edge a staircase of samples, over a cliff into a pool.
        let (s, n) = (0.625f32, 64usize);
        let mut data = vec![0.0; n * n];
        let mut water = vec![f32::NAN; n * n];
        for j in 0..n {
            for i in 0..n {
                let (x, y) = (i as f32 * s, j as f32 * s);
                let (d, inside) = (x + y, (x - y).abs() < 12.0);
                data[j * n + i] = if d < 30.0 {
                    if inside && d > 14.0 { 7.0 } else { 8.0 }
                } else if d < 30.7 {
                    if inside { 7.52 } else { 8.0 }
                } else if inside && d > 31.5 {
                    0.3
                } else {
                    1.0
                };
                if inside && d > 14.6 && d < 30.0 {
                    water[j * n + i] = 7.5;
                } else if inside && d > 32.0 {
                    water[j * n + i] = 0.8;
                }
            }
        }
        let hm = heightmap::Heightmap { spacing: s, width: n, height: n, data, water, ..heightmap::tests::plain() };
        let (mut axis, mut sheet, mut straight, mut twice) = (0, 0, 0, 0);
        for j in 0..n as i64 {
            for i in 0..n as i64 {
                axis += DIRS.iter().filter(|&&d| found(&hm, i, j, d).is_some()).count();
                let cols = sheet_columns(&hm, i, j);
                twice += usize::from(cols.len() > 1);
                for c in cols {
                    sheet += 1;
                    straight += usize::from((c.dir[0] - FRAC_1_SQRT_2).abs() < 0.05 && (c.dir[1] - FRAC_1_SQRT_2).abs() < 0.05);
                }
            }
        }
        assert!(axis > 20, "{axis} found along the grid");
        assert_eq!(twice, 0, "one a sample, not one each way");
        // (the staircase's inner corners too, which find none along the grid)
        assert!(sheet > axis, "{sheet} columns, {axis} along the grid");
        assert!(straight * 10 > sheet * 9, "{straight} of {sheet} fall straight off the lip");
    }

    #[test]
    fn a_narrow_stream_running_diagonally_over_a_cliff_falls_down_it() {
        // A stream a sample or two wide along x = y, over a cliff at x + y = 30 into a pool: along the grid its every way is
        // into a bank or more stream.
        let (s, n) = (0.625f32, 64usize);
        let mut data = vec![0.0; n * n];
        let mut water = vec![f32::NAN; n * n];
        for j in 0..n {
            for i in 0..n {
                let (x, y) = (i as f32 * s, j as f32 * s);
                let (d, inside) = (x + y, (x - y).abs() < 0.7);
                data[j * n + i] = if d < 30.0 {
                    if inside { 7.0 } else { 8.0 }
                } else if d < 30.7 {
                    if inside { 7.52 } else { 8.0 }
                } else if inside && d > 31.5 {
                    0.3
                } else {
                    1.0
                };
                if inside && d > 6.0 && d < 30.0 {
                    water[j * n + i] = 7.5;
                } else if (x - y).abs() < 3.0 && d > 32.0 {
                    water[j * n + i] = 0.8;
                }
            }
        }
        let hm = heightmap::Heightmap { spacing: s, width: n, height: n, data, water, ..heightmap::tests::plain() };
        let cols: Vec<Column> =
            (0..n as i64).flat_map(|j| (0..n as i64).map(move |i| (i, j))).flat_map(|(i, j)| sheet_columns(&hm, i, j)).collect();
        assert!(!cols.is_empty(), "no fall down the stream");
        for c in &cols {
            assert!(c.wet && (c.foot[2] - 0.8).abs() < 1e-3, "{:?}", c.foot);
            assert!(c.dir[0] > 0.5 && c.dir[1] > 0.5, "falls {:?}, not down the stream", c.dir);
        }
        // (its sound and spray too: the middle of its lip finds none along the grid)
        assert!(grid_columns(&hm, 23, 23).iter().any(|c| c.wet && c.dir[0] > 0.5 && c.dir[1] > 0.5));
    }

    #[test]
    fn falls_are_grouped_by_their_feet_with_sounds_along_them() {
        let col = |x: f32, sound: bool| {
            (
                Column {
                    points: vec![],
                    along: vec![],
                    shore: 0.0,
                    brink: 0.0,
                    land: 0.0,
                    launches: vec![],
                    ledges: vec![],
                    foot: [x, 0.0, 1.0],
                    wet: true,
                    grounded: false,
                    dir: [0.0, -1.0],
                    room: [None; 2],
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
        assert_eq!((s[0].2, s[1].2), (HEARD, HEARD));
        // A wide fall's stand along its foot, no more than MOST_SOUNDS; a tall one's is the large one, heard further.
        let wide = |m: f32| (0..=(m / 0.625) as usize).map(|k| col(k as f32 * 0.625, true)).collect::<Vec<_>>();
        let s = sounds(&group(&wide(15.0), 0.625), 0.625, &[]);
        assert_eq!(s.len(), 3);
        assert!(s.windows(2).all(|w| ((w[1].1[0] - w[0].1[0]).abs() - 5.0).abs() < 0.7), "{s:?}");
        assert_eq!(sounds(&group(&wide(60.0), 0.625), 0.625, &[]).len(), MOST_SOUNDS);
        // (a builder's by one of them stands for that one only)
        assert_eq!(sounds(&group(&wide(15.0), 0.625), 0.625, &[[s[1].1[0], 2.0]]).len(), 2);
        let mut tall = col(0.0, true);
        tall.0.points = vec![[0.0, 1.0, 21.0], [0.0, 0.0, 1.0]];
        let s = sounds(&group(std::slice::from_ref(&tall), 0.625), 0.625, &[]);
        assert_eq!((s.len(), s[0].0, s[0].2), (1, SOUND_LARGE, HEARD + 20.0));
        // Beside it, another fall's foot 2 m off: one sound for both, the taller's.
        let s = sounds(&group(&[col(2.0, true), tall], 0.625), 0.625, &[]);
        assert_eq!(s.iter().map(|s| s.1[0]).collect::<Vec<_>>(), [0.0]);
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
    fn the_curtain_shows_from_both_sides() {
        let c = march(&T(cliff, pools), [9.4, 0.0], [1.0, 0.0], 7.2, Ends::Water).unwrap();
        let mut out = Curtain::default();
        emit(&mut out, &c, None, None, 0.3125, 0.0, Look::Flow, [0.0; 3]);
        let rows = ROWS - 1;
        // Front and back.
        assert_eq!(out.main.corners.len(), rows * 12);
        let front = out.main.normals[0];
        assert!(front[0] < -0.5 || front[2] > 0.5, "the front faces out from the rock: {front:?}");
        assert_eq!(out.main.normals[6], front.map(|v| -v));
        // Fringes on both open sides, two-sided too.
        assert_eq!(out.fringe.corners.len(), 2 * rows * 12);
        assert!(out.fringe.uvs.iter().all(|t| t[0] == 0.02 || t[0] == 0.98));
        // Second coordinates: from the brink (BACK and less over the upper water), and to the landing (none left where it ends).
        assert!(out.main.uvs1[0][0] <= BACK && out.main.uvs1.last().unwrap()[1].abs() < 1e-4);
        assert!(out.main.uvs1.iter().filter(|t| t[0] > BACK + 1.0).all(|t| t[0] > -2.0));
        // The stock look: no fringe.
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
        assert!(props(None).contains("diffuse 0.900 0.940 0.960"), "{}", props(None));
        let p = props(Some([0.0, 0.5, 0.0]));
        assert!(p.contains("diffuse 0.500 0.750 0.500") && p.contains("transparencyhint 2"), "{p}");
    }
}

#[cfg(test)]
#[path = "falls_areas.rs"]
mod areas;
