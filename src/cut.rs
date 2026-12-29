// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Cutting a canvas into pieces (docs/DESIGN-canvas-cut.md, build step 4): each piece becomes the area files this engine reads,
//! with its halo from the canvas around it, the water seeded inside it, the things that stand in it, and the crossings along its
//! cuts. The routes are serve/canvases.rs; the canvas's storage is `crate::canvas`.
//!
//! The canvas header carries, besides what `crate::canvas` checks, the landscape's lists in canvas terms (metres from the
//! canvas's south-west corner; samples on the canvas's grid, 16 a tile plus one):
//!
//! - `palette` (the blocks' paint and blend layer index it), `water` (`[{ i, j, level, bounds? }]`), `objects`, `things`, `entrances`, `ambience`, `falls`, `bridges`, `walls`, `lights` (two a tile over
//!   the whole canvas, rows from the south), `shadow`, `settings` and `atmosphere` (each piece's own, `pieces[k].settings` and
//!   `pieces[k].atmosphere`, merged over the canvas's);
//! - `crossingsOff`: stretches the builder turned off, by their key `x<i>_<j>` (the stretch's middle sample);
//! - `startPiece`: the piece a player comes in by, for the canvas route check (else the first piece).
//! - `tagPrefix`: what the engine's tags start with in every piece (else the canvas's name): a canvas made from an area keeps
//!   that area's name here, so the doors and objects it had keep their tags.

use crate::export_settings::DeepWater;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use crate::canvas::{BLOCK_TILES, Canvas, Header, TILE_SAMPLES};

/// Metres between samples.
const SPACING: f32 = 0.625;
/// Metres a tile.
const TILE_M: f32 = 10.0;
/// The halo each piece carries: the most the area format takes (5 tiles), the depth the client's edge scenery covers.
pub const HALO: usize = crate::heightmap::MAX_HALO_TILES * TILE_SAMPLES;
/// A crossing's trigger: how deep it reaches into its piece (m), and how far its arrival waypoint stands from the cut (m), past
/// the other side's trigger so nobody is sent straight back.
const TRIGGER_DEPTH: f32 = 1.5;
const ARRIVE: f32 = 4.0;
/// Samples each side of a cut that must be walkable for a crossing: out to the arrival waypoint.
const REACH: isize = 7;
/// The longest crossing, in samples (2 tiles), and the shortest stretch worth one (about 2 m).
const MOST: usize = 32;
const LEAST: usize = 3;
/// Water deeper than this (m) can't be walked (the generator's own).
const SHALLOW: f32 = 0.5;
/// The game's script that sends whoever enters a transition to its target; walking into a trigger only runs its OnEnter.
const CROSS_SCRIPT: &str = "nw_g0_transition";
/// A solid object this close to a cut (m) is walked through from the other side.
const NEAR_CUT: f32 = 2.0;
/// The most a wall, its soil and its weeds reach from its middle (m).
const WALL_WIDE: f32 = 2.0;

/// A piece of the canvas, in tiles from its south-west corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub id: u64,
    pub name: String,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub json: Value,
}

impl Piece {
    /// Its south-west corner in canvas metres.
    pub fn corner(&self) -> [f64; 2] {
        [self.x, self.y].map(|v| v as f64 * f64::from(TILE_M))
    }

    /// Its rectangle in canvas metres: west, south, east, north.
    fn metres(&self) -> [f32; 4] {
        let t = |v: usize| v as f32 * TILE_M;
        [t(self.x), t(self.y), t(self.x + self.w), t(self.y + self.h)]
    }

    /// Whether canvas point (x, y) is in it: its west and south edges in, its east and north out, except on the canvas's own
    /// east and north border, so a point on a cut is in exactly one piece.
    fn holds(&self, x: f32, y: f32, canvas: [f32; 2]) -> bool {
        let [w, s, e, n] = self.metres();
        x >= w && y >= s && (x < e || (x == e && e == canvas[0])) && (y < n || (y == n && n == canvas[1]))
    }

    /// Whether canvas point (x, y) is inside it, not on its edges.
    fn within(&self, x: f32, y: f32) -> bool {
        let [w, s, e, n] = self.metres();
        x > w && x < e && y > s && y < n
    }

    /// Whether canvas point (x, y) is in it or on its edges.
    fn covers(&self, x: f32, y: f32) -> bool {
        let [w, s, e, n] = self.metres();
        (w..=e).contains(&x) && (s..=n).contains(&y)
    }
}

/// What the tags of canvas `canvas`'s pieces start with: its header's `tagPrefix` (a canvas made from an area keeps that area's,
/// so its doors keep their tags), else its name.
fn tag_prefix<'a>(canvas: &'a str, header: &'a Header) -> &'a str {
    header.json["tagPrefix"].as_str().unwrap_or(canvas)
}

/// The pieces in `header`, as `crate::canvas::check_pieces` checked them.
pub fn pieces(header: &Header) -> Vec<Piece> {
    header.json["pieces"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let u = |k: &str| p[k].as_u64().map(|v| v as usize);
            Some(Piece {
                id: p["id"].as_u64()?,
                name: p["name"].as_str()?.to_string(),
                x: u("x")?,
                y: u("y")?,
                w: u("w")?,
                h: u("h")?,
                json: p.clone(),
            })
        })
        .collect()
}

/// `v` metres moved by `by`, to the nanometre, in f64: in f32 a point 90 m out moves 2 µm, enough to tip an object's footprint over
/// a walkmesh cell, so a piece that is a whole area would not give that area back.
fn slid(v: &Value, by: f64) -> f64 {
    v.as_f64().map_or(0.0, |x| ((x + by) * 1e9).round() / 1e9)
}

/// Record `v` of the canvas's (an object, a thing, an entrance, a particle spot) in the metres of a piece whose corner is `corner`:
/// its place, its outline, and an entrance's door where the toolset put it.
pub fn in_piece(v: &Value, corner: [f64; 2]) -> Value {
    let [west, south] = corner;
    let mut out = v.clone();
    out["x"] = slid(&v["x"], -west).into();
    out["y"] = slid(&v["y"], -south).into();
    if let Some(l) = v["outline"].as_array().filter(|l| !l.is_empty()) {
        out["outline"] = l.iter().map(|q| json!([slid(&q[0], -west), slid(&q[1], -south)])).collect();
    }
    if let (Some(x), Some(y)) = (v["door"]["x"].as_f64(), v["door"]["y"].as_f64()) {
        // (A canvas made from an area once kept such doors in that area's metres: a door stands by its entrance, so the
        // nearer reading is the right one.)
        let off = |x: f64, y: f64| (x - v["x"].as_f64().unwrap_or(0.0)).hypot(y - v["y"].as_f64().unwrap_or(0.0));
        if off(x, y) <= off(x + west, y + south) {
            out["door"]["x"] = slid(&v["door"]["x"], -west).into();
            out["door"]["y"] = slid(&v["door"]["y"], -south).into();
        }
    }
    out
}

/// [`in_piece`]'s inverse for one place: `[x, y]` of the piece's in canvas metres.
pub fn on_canvas(x: &Value, y: &Value, corner: [f64; 2]) -> [f64; 2] {
    [slid(x, corner[0]), slid(y, corner[1])]
}

/// The whole canvas's ground, its blocks put together, and its water flooded.
pub struct Ground {
    /// Samples across and up.
    pub w: usize,
    pub h: usize,
    pub heights: Vec<f32>,
    pub paint: Vec<u8>,
    pub chasm: Vec<bool>,
    /// The soft paint's blend layer, [second, weight] a sample; empty: no block has one.
    pub blend: Vec<[u8; 2]>,
    /// Painted ground cover, one byte a sample (crate::cover), none under the curves; empty: no block has any.
    pub cover: Vec<u8>,
    /// Each sample's water level (NaN: dry), as `crate::heightmap::flood` gives it.
    pub water: Vec<f32>,
    /// The water bodies, each sample's level (as f32 bits) to the body's own.
    levels: BTreeMap<u32, f64>,
    /// How deep water is walked (the canvas's export settings, [`crate::export_settings::Settings::deep_water`]).
    pub deep_water: DeepWater,
    /// At swim depth, how deep the bed is walked ([`crate::heightmap::Heightmap::wade_to`]).
    pub wade_to: Option<f32>,
    /// [`crate::export_settings::Settings::deep_from`].
    pub deep_from: Option<f32>,
    /// Its diving floor ([`crate::dive`]), worked out on first use.
    floor: std::sync::OnceLock<crate::dive::Floor>,
}

impl Ground {
    /// Canvas `c`'s ground: every block (flat ground for one never saved), the water flooded from the header's seeds on the
    /// whole canvas, chasms walls to it as in an area.
    pub fn load(c: &Canvas, header: &Header) -> Result<Ground> {
        let (w, h) = (header.size.tiles_x * TILE_SAMPLES + 1, header.size.tiles_y * TILE_SAMPLES + 1);
        let mut heights = vec![header.ground; w * h];
        let mut paint = vec![0u8; w * h];
        let mut chasm = vec![false; w * h];
        let mut blend: Vec<[u8; 2]> = Vec::new();
        let mut cover: Vec<u8> = Vec::new();
        for id in header.size.all() {
            let (b, _) = c.block(header, id)?;
            let (x0, y0) = (id.x * BLOCK_TILES * TILE_SAMPLES, id.y * BLOCK_TILES * TILE_SAMPLES);
            for j in 0..b.height {
                let (from, to) = (j * b.width, (y0 + j) * w + x0);
                heights[to..to + b.width].copy_from_slice(&b.heights[from..from + b.width]);
                paint[to..to + b.width].copy_from_slice(&b.paint[from..from + b.width]);
                if let Some(m) = &b.chasm {
                    for i in 0..b.width {
                        chasm[to + i] = m[from + i] == 1;
                    }
                }
                if let Some(l) = &b.blend {
                    if blend.is_empty() {
                        blend = vec![[0, 0]; w * h];
                    }
                    blend[to..to + b.width].copy_from_slice(&l[from..from + b.width]);
                }
                if let Some(l) = &b.cover {
                    if cover.is_empty() {
                        cover = vec![0; w * h];
                    }
                    cover[to..to + b.width].copy_from_slice(&l[from..from + b.width]);
                }
            }
        }
        let mut g = Ground::new(w, h, heights, paint, chasm, &header.json["water"])?;
        g.blend = blend;
        if !cover.is_empty() {
            crate::cover::clear_curves(&mut cover, &header.json["curves"]);
        }
        g.cover = cover;
        let s = crate::export_settings::Settings::of(header.json.get("export"), None);
        g.deep_water = s.deep_water;
        g.wade_to = s.wade_to();
        g.deep_from = s.deep_from();
        Ok(g)
    }

    /// Ground from its grids, the water flooded from `water` (`[{ i, j, level, bounds? }]`).
    pub fn new(w: usize, h: usize, heights: Vec<f32>, paint: Vec<u8>, chasm: Vec<bool>, water: &Value) -> Result<Ground> {
        let mut bodies = Vec::new();
        for b in water.as_array().into_iter().flatten() {
            let bounds = crate::heightmap::bounds_of(&b["bounds"]);
            let (Some(i), Some(j), Some(level)) =
                (crate::heightmap::seed_of(&b["i"]), crate::heightmap::seed_of(&b["j"]), b["level"].as_f64())
            else {
                bail!("water: each body needs i, j and level");
            };
            bodies.push(crate::heightmap::Body { i, j, level, bounds });
        }
        let levels = bodies.iter().map(|b| ((b.level as f32).to_bits(), b.level)).collect();
        let walled: Vec<f32> = heights.iter().zip(&chasm).map(|(&v, &c)| if c { f32::INFINITY } else { v }).collect();
        let water = if bodies.is_empty() { Vec::new() } else { crate::heightmap::flood(&walled, w, &bodies) };
        Ok(Ground {
            w,
            h,
            heights,
            paint,
            chasm,
            blend: Vec::new(),
            cover: Vec::new(),
            water,
            levels,
            deep_water: DeepWater::Blocked,
            wade_to: None,
            deep_from: None,
            floor: Default::default(),
        })
    }

    /// The sample nearest (i, j), which may be off the canvas: its own edge carries on outward there.
    fn at(&self, i: isize, j: isize) -> usize {
        let i = i.clamp(0, self.w as isize - 1) as usize;
        let j = j.clamp(0, self.h as isize - 1) as usize;
        j * self.w + i
    }

    fn water_at(&self, k: usize) -> f32 {
        self.water.get(k).copied().unwrap_or(f32::NAN)
    }

    /// Whether a player can stand at sample (i, j): no chasm, no water deeper than they wade (unless deep water is walked), no slope
    /// steeper than the walkmesh takes.
    fn walkable(&self, i: isize, j: isize) -> bool {
        let k = self.at(i, j);
        if self.chasm[k] {
            return false;
        }
        let l = self.water_at(k);
        if self.deep_water == DeepWater::Blocked && !l.is_nan() && l - self.heights[k] > SHALLOW {
            return false;
        }
        // (a swimmer's slope is the swim surface's or the diving floor's: crate::heightmap::Heightmap::swim_at, dive_at)
        let floor = (self.deep_water == DeepWater::Dive && !self.water.is_empty()).then(|| {
            self.floor.get_or_init(|| {
                let ground = crate::dive::Ground {
                    width: self.w,
                    spacing: SPACING,
                    bed: &self.heights,
                    water: &self.water,
                    wade_to: self.wade_to,
                    deep_from: self.deep_from,
                };
                ground.floor(&|k| self.chasm[k], &|_| true)
            })
        });
        let swim = self.deep_water == DeepWater::Swim;
        let h = |di: isize, dj: isize| {
            let k = self.at(i + di, j + dj);
            if let Some(f) = floor {
                return f.z[k];
            }
            let l = self.water_at(k);
            if swim && !l.is_nan() { crate::heightmap::swim_z(self.heights[k], l, self.wade_to) } else { self.heights[k] }
        };
        let (dx, dy) = ((h(1, 0) - h(-1, 0)) / (2.0 * SPACING), (h(0, 1) - h(0, -1)) / (2.0 * SPACING));
        let nz = 1.0 / (1.0 + dx * dx + dy * dy).sqrt();
        nz >= crate::generator::WALKABLE_NZ
    }
}

/// One way across a cut: a transition trigger in the piece a player leaves, leading to a waypoint in the one they arrive in.
#[derive(Clone, Debug, PartialEq)]
pub struct Crossing {
    /// The trigger's tag, `<canvas>_x<i>_<j><d>`, and its arrival waypoint's, `<canvas>_w<i>_<j><d>`: (i, j) the stretch's
    /// middle sample on the canvas, d the way the player goes (`n`, `s`, `e`, `w`).
    pub tag: String,
    pub waypoint: String,
    /// The stretch's key, `x<i>_<j>`, the same both ways: what `crossingsOff` names.
    pub key: String,
    /// The pieces it leads from and to, by name.
    pub from: String,
    pub to: String,
    pub dir: char,
    /// The trigger's outline and the waypoint's place and facing, canvas metres and radians from east.
    pub outline: [[f32; 2]; 4],
    pub arrive: [f32; 2],
    pub bearing: f32,
    /// The things' ids in the piece, from its place, so a re-export finds its own (above any id the editor gives).
    pub id: u32,
}

impl Crossing {
    fn json(&self) -> Value {
        json!({
            "tag": self.tag, "waypoint": self.waypoint, "key": self.key, "from": self.from, "to": self.to,
            "dir": self.dir.to_string(), "outline": self.outline, "arrive": self.arrive, "bearing": self.bearing,
        })
    }
}

/// The ids crossings' things take: from here up, the editor's never reach them, and still a game int (the `ls_thing` mark).
pub const CROSSING_IDS: u32 = 1_000_000_000;

/// A cut between two pieces: `a` west of (or south of) `b`, on tile line `at`, shared from tile `lo` to `hi`.
struct Cut<'a> {
    a: &'a Piece,
    b: &'a Piece,
    /// True: a west-east cut (a south of b); false: a north-south one (a west of b).
    across: bool,
    at: usize,
    lo: usize,
    hi: usize,
}

fn cuts(pieces: &[Piece]) -> Vec<Cut<'_>> {
    let mut out = Vec::new();
    for a in pieces {
        for b in pieces {
            if a.x + a.w == b.x {
                let (lo, hi) = (a.y.max(b.y), (a.y + a.h).min(b.y + b.h));
                if lo < hi {
                    out.push(Cut { a, b, across: false, at: b.x, lo, hi });
                }
            }
            if a.y + a.h == b.y {
                let (lo, hi) = (a.x.max(b.x), (a.x + a.w).min(b.x + b.w));
                if lo < hi {
                    out.push(Cut { a, b, across: true, at: b.y, lo, hi });
                }
            }
        }
    }
    out
}

/// Every crossing of the canvas: along each cut, each stretch where the ground is walkable on the cut and out to the arrival
/// waypoints on both sides, and no solid object or wall stands, becomes crossings of at most 2 tiles, one each way. Stretches in
/// `crossingsOff` are left out. Also the warnings: solid objects players walk through from the other side of a cut.
pub fn crossings(canvas: &str, header: &Header, g: &Ground, pieces: &[Piece]) -> (Vec<Crossing>, Vec<Value>) {
    let prefix = tag_prefix(canvas, header);
    let off: BTreeSet<&str> = header.json["crossingsOff"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let solid: Vec<(f32, f32, f32, String)> = header.json["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["solid"].as_bool().unwrap_or(true))
        .filter_map(|o| {
            let r = o["scale"].as_f64().unwrap_or(1.0) as f32;
            Some((o["x"].as_f64()? as f32, o["y"].as_f64()? as f32, r, o["model"].as_str().unwrap_or("an object").to_string()))
        })
        .collect();
    // (walls that can't be read are refused by name when their piece is cut out)
    let walls: Vec<[[f32; 2]; 3]> = walls_of(header).unwrap_or_default().iter().flat_map(|(_, w)| w.footprint()).collect();
    let mut out = Vec::new();
    let mut warnings = Vec::new();
    for cut in cuts(pieces) {
        let c = (cut.at * TILE_SAMPLES) as isize;
        // (t along the cut, k across it: negative into a, positive into b)
        let sample = |t: isize, k: isize| if cut.across { (t, c + k) } else { (c + k, t) };
        let cut_m = cut.at as f32 * TILE_M;
        for (x, y, _, model) in &solid {
            let (along, off_cut) = if cut.across { (*x, *y - cut_m) } else { (*y, *x - cut_m) };
            if off_cut.abs() < NEAR_CUT && (cut.lo as f32 * TILE_M..=cut.hi as f32 * TILE_M).contains(&along) {
                let (mine, other) = if off_cut < 0.0 { (cut.a, cut.b) } else { (cut.b, cut.a) };
                warnings.push(json!({
                    "kind": "object_at_cut", "at": [x, y], "piece": mine.name,
                    "why": format!("{model} stands within {NEAR_CUT} m of the cut: players in {} walk through it", other.name),
                }));
            }
        }
        // (Off the pieces' corners by two samples: a trigger stays inside its piece.)
        let (t0, t1) = ((cut.lo * TILE_SAMPLES + 2) as isize, (cut.hi * TILE_SAMPLES - 2) as isize);
        // A rectangle along the cut from `a0` to `a1`, across it from `o0` to `o1`.
        let rect = |a0: f32, a1: f32, o0: f32, o1: f32| -> [[f32; 2]; 4] {
            if cut.across { [[a0, o0], [a1, o0], [a1, o1], [a0, o1]] } else { [[o0, a0], [o0, a1], [o1, a1], [o1, a0]] }
        };
        let far = REACH as f32 * SPACING;
        let side = usize::from(cut.across);
        let walls: Vec<&[[f32; 2]; 3]> =
            walls.iter().filter(|t| t.iter().any(|q| q[side] > cut_m - far) && t.iter().any(|q| q[side] < cut_m + far)).collect();
        let walled = |along: f32| {
            let [a, b, c, d] = rect(along - SPACING / 2.0, along + SPACING / 2.0, cut_m - far, cut_m + far);
            walls.iter().any(|w| [[a, b, c], [a, c, d]].iter().any(|t| crate::objects::triangles_touch(w, t)))
        };
        let open = |t: isize| -> bool {
            let along = t as f32 * SPACING;
            (-REACH..=REACH).all(|k| {
                let (i, j) = sample(t, k);
                g.walkable(i, j)
            }) && !solid.iter().any(|(x, y, r, _)| {
                let (a, o) = if cut.across { (*x, *y - cut_m) } else { (*y, *x - cut_m) };
                (a - along).abs() < *r && o.abs() < REACH as f32 * SPACING + r
            }) && !walled(along)
        };
        let mut t = t0;
        while t <= t1 {
            if !open(t) {
                t += 1;
                continue;
            }
            let first = t;
            while t <= t1 && open(t) {
                t += 1;
            }
            let last = t - 1;
            let len = (last - first) as usize;
            if len < LEAST {
                continue;
            }
            let n = len.div_ceil(MOST);
            for p in 0..n {
                let (s0, s1) = (first + (len * p / n) as isize, first + (len * (p + 1) / n) as isize);
                let mid = (s0 + s1) / 2;
                let (i, j) = sample(mid, 0);
                let key = format!("x{i}_{j}");
                if off.contains(key.as_str()) {
                    continue;
                }
                let (lo, hi) = (s0 as f32 * SPACING, s1 as f32 * SPACING);
                let mid_m = mid as f32 * SPACING;
                // Each way: (from, to, direction, its index, which side the trigger is on: -1 a, +1 b)
                let ways = if cut.across {
                    [(cut.a, cut.b, 'n', 0u32, -1.0f32), (cut.b, cut.a, 's', 1, 1.0)]
                } else {
                    [(cut.a, cut.b, 'e', 2, -1.0), (cut.b, cut.a, 'w', 3, 1.0)]
                };
                for (from, to, dir, d, side) in ways {
                    // The trigger 1.5 m deep in the piece left, its outer side 5 cm in from the cut.
                    let (near, far) = (cut_m + side * 0.05, cut_m + side * TRIGGER_DEPTH);
                    let (o0, o1) = (near.min(far), near.max(far));
                    let outline = rect(lo, hi, o0, o1);
                    let arrive_off = cut_m - side * ARRIVE;
                    let arrive = if cut.across { [mid_m, arrive_off] } else { [arrive_off, mid_m] };
                    let bearing = match dir {
                        'n' => std::f32::consts::FRAC_PI_2,
                        's' => -std::f32::consts::FRAC_PI_2,
                        'e' => 0.0,
                        _ => std::f32::consts::PI,
                    };
                    out.push(Crossing {
                        tag: format!("{prefix}_x{i}_{j}{dir}"),
                        waypoint: format!("{prefix}_w{i}_{j}{dir}"),
                        key: key.clone(),
                        from: from.name.clone(),
                        to: to.name.clone(),
                        dir,
                        outline,
                        arrive,
                        bearing,
                        id: CROSSING_IDS + ((d * 2049 + j as u32) * 2049 + i as u32) * 2,
                    });
                }
            }
        }
    }
    (out, warnings)
}

/// One piece cut out: the area header as the engine reads it (grids counted with its halo, no file names), its heights and
/// paint (empty when the canvas is unpainted), and what the cut says about it.
pub struct Area {
    pub name: String,
    pub header: Value,
    pub heights: Vec<u8>,
    pub materials: Vec<u8>,
    /// Its blend layer, two bytes a sample of the same grid; empty: none.
    pub blend: Vec<u8>,
}

/// Piece `p` of canvas `canvas` as an area: the canvas's ground in it and `halo` samples round it (past the canvas's own edge,
/// its edge carried outward), one water seed for each part of the canvas's water in that grid (flooding inside it reaches the
/// same samples, since each part is joined inside it), what stands in it moved to its own metres (objects, bridges and walls round
/// it on its halo too, a wall that crosses a cut whole in both pieces), and the crossings that leave it and arrive in it. Refused:
/// a trigger or encounter whose outline crosses a cut, a cave entrance whose cave does, and a bridge that does.
pub fn area(canvas: &str, header: &Header, g: &Ground, p: &Piece, crossings: &[Crossing], halo: usize) -> Result<Area> {
    let (nx, ny) = (p.w * TILE_SAMPLES + 1, p.h * TILE_SAMPLES + 1);
    let (fw, fh) = (nx + 2 * halo, ny + 2 * halo);
    let (i0, j0) = ((p.x * TILE_SAMPLES) as isize - halo as isize, (p.y * TILE_SAMPLES) as isize - halo as isize);
    let src: Vec<usize> = (0..fh).flat_map(|b| (0..fw).map(move |a| (a, b))).map(|(a, b)| g.at(i0 + a as isize, j0 + b as isize)).collect();
    let heights: Vec<u8> = src.iter().flat_map(|&k| g.heights[k].to_le_bytes()).collect();
    let palette = header.json["palette"].as_array().cloned().unwrap_or_default();
    let materials: Vec<u8> = if palette.is_empty() { Vec::new() } else { src.iter().map(|&k| g.paint[k]).collect() };
    let blend: Vec<u8> =
        if materials.is_empty() || g.blend.is_empty() { Vec::new() } else { src.iter().flat_map(|&k| g.blend[k]).collect() };
    let mut h = json!({
        "name": p.name, "tiles": p.w, "tilesY": p.h, "spacing": SPACING, "width": nx, "height": ny,
        "tagPrefix": tag_prefix(canvas, header), "module": canvas, "origin": { "kind": "canvas", "from": canvas },
        // (what brings it back from the toolset: crate::canvas_back)
        "piece": {
            "canvas": canvas, "created": header.json["created"], "id": p.id, "name": p.name, "rect": [p.x, p.y, p.w, p.h],
            "tiles": [header.size.tiles_x, header.size.tiles_y],
        },
    });
    if halo > 0 {
        h["halo"] = halo.into();
        // (a side inside the canvas is a cut: its halo is the neighbouring ground a player crosses onto)
        h["haloCuts"] = json!([p.x > 0, (p.x + p.w) * TILE_SAMPLES + 1 < g.w, p.y > 0, (p.y + p.h) * TILE_SAMPLES + 1 < g.h]);
    }
    if !palette.is_empty() {
        h["palette"] = Value::Array(palette);
    }
    // Chasm runs over the piece's grid.
    let mut runs: Vec<[usize; 2]> = Vec::new();
    for (k, &s) in src.iter().enumerate() {
        if g.chasm[s] {
            match runs.last_mut() {
                Some(r) if r[0] + r[1] == k && k % fw != 0 => r[1] += 1,
                _ => runs.push([k, 1]),
            }
        }
    }
    if !runs.is_empty() {
        h["chasm"] = json!(runs);
    }
    if !g.cover.is_empty() {
        use base64::Engine;
        let mine: Vec<u8> = src.iter().map(|&s| g.cover[s]).collect();
        if mine.iter().any(|v| *v != 0) {
            h["cover"] = base64::engine::general_purpose::STANDARD.encode(mine).into();
        }
    }
    if !g.water.is_empty() {
        h["water"] = Value::Array(water_seeds(g, &src, fw));
    }
    let [west, south, east, north] = p.metres();
    let canvas_m = [header.size.tiles_x as f32 * TILE_M, header.size.tiles_y as f32 * TILE_M];
    let shift = |x: f32, y: f32| [x - west, y - south];
    let corner = p.corner();
    let moved = |v: &Value| [slid(&v[0], -corner[0]), slid(&v[1], -corner[1])];
    let f = |v: &Value, k: &str| v[k].as_f64().map(|x| x as f32);
    // Objects: those standing in it, and those on its halo (drawn only in its edge scenery).
    let reach = halo as f32 * SPACING;
    // (what stands in the piece, as the editor names it: the saved groups keep those of their members)
    let mut held = std::collections::HashSet::new();
    let mut objects = Vec::new();
    for o in header.json["objects"].as_array().into_iter().flatten() {
        let (Some(x), Some(y)) = (f(o, "x"), f(o, "y")) else { continue };
        let on_halo = x >= west - reach && x <= east + reach && y >= south - reach && y <= north + reach;
        if p.holds(x, y, canvas_m) {
            held.insert(format!("object:{}", o["id"]));
        }
        if p.holds(x, y, canvas_m) || (on_halo && !p.covers(x, y)) {
            objects.push(in_piece(o, corner));
        }
    }
    if !objects.is_empty() {
        h["objects"] = Value::Array(objects);
    }
    // Things: by their place, a trigger's or an encounter's by its whole outline.
    let mut things = Vec::new();
    for t in header.json["things"].as_array().into_iter().flatten() {
        let (Some(x), Some(y)) = (f(t, "x"), f(t, "y")) else { continue };
        let outline: Vec<[f32; 2]> =
            t["outline"].as_array().into_iter().flatten().filter_map(|q| Some([q[0].as_f64()? as f32, q[1].as_f64()? as f32])).collect();
        let named = || t["name"].as_str().or(t["tag"].as_str()).map_or_else(|| format!("thing {}", t["id"]), str::to_string);
        let mine = if outline.is_empty() {
            p.holds(x, y, canvas_m)
        } else {
            let inside = outline.iter().filter(|q| p.covers(q[0], q[1])).count();
            if inside > 0 && inside < outline.len() {
                bail!("{}'s outline crosses the edge of piece {}: move it inside one piece", named(), p.name);
            }
            let n = outline.len() as f32;
            let (cx, cy) = (outline.iter().map(|q| q[0]).sum::<f32>() / n, outline.iter().map(|q| q[1]).sum::<f32>() / n);
            inside == outline.len() && p.holds(cx, cy, canvas_m)
        };
        if mine {
            held.insert(format!("thing:{}", t["id"]));
            things.push(in_piece(t, corner));
        }
    }
    for c in crossings {
        if c.from == p.name {
            let mut fields = serde_json::Map::new();
            fields.insert("Type".into(), 1.into());
            fields.insert("LinkedTo".into(), c.waypoint.clone().into());
            fields.insert("LinkedToFlags".into(), 2.into());
            fields.insert("ScriptOnEnter".into(), CROSS_SCRIPT.into());
            let mid = [(c.outline[0][0] + c.outline[2][0]) / 2.0, (c.outline[0][1] + c.outline[2][1]) / 2.0];
            let [lx, ly] = shift(mid[0], mid[1]);
            things.push(json!({
                "id": c.id, "kind": "trigger", "blueprint": "", "x": lx, "y": ly, "bearing": 0,
                "outline": c.outline.iter().map(|q| shift(q[0], q[1])).collect::<Vec<_>>(),
                "tag": c.tag, "name": format!("To {}", c.to), "fields": Value::Object(fields),
            }));
        }
        if c.to == p.name {
            let [lx, ly] = shift(c.arrive[0], c.arrive[1]);
            things.push(json!({
                "id": c.id + 1, "kind": "waypoint", "blueprint": "", "x": lx, "y": ly, "bearing": c.bearing,
                "tag": c.waypoint, "name": format!("From {}", c.from),
            }));
        }
    }
    if !things.is_empty() {
        h["things"] = Value::Array(things);
    }
    // Entrances: by their mouth; the cave they dig must stay in the piece.
    let mut entrances = Vec::new();
    for e in header.json["entrances"].as_array().into_iter().flatten() {
        let (Some(x), Some(y)) = (f(e, "x"), f(e, "y")) else { continue };
        if !p.holds(x, y, canvas_m) {
            continue;
        }
        let (dir, width, depth) = (f(e, "dir").unwrap_or(0.0), f(e, "width").unwrap_or(0.0), f(e, "depth").unwrap_or(0.0));
        let (c, s) = (dir.cos(), dir.sin());
        let corners = [(-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (1.0, 1.0)]
            .map(|(side, along)| (x - s * side * width / 2.0 + c * along * depth, y + c * side * width / 2.0 + s * along * depth));
        if corners.iter().any(|(cx, cy)| !p.covers(*cx, *cy)) {
            bail!("entrance {}'s cave crosses the edge of piece {}: move it inside one piece", e["id"], p.name);
        }
        entrances.push(in_piece(e, corner));
    }
    if !entrances.is_empty() {
        h["entrances"] = Value::Array(entrances);
    }
    let ambience: Vec<Value> = header.json["ambience"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| f(a, "x").zip(f(a, "y")).is_some_and(|(x, y)| p.holds(x, y, canvas_m)))
        .map(|a| in_piece(a, corner))
        .collect();
    if !ambience.is_empty() {
        h["ambience"] = Value::Array(ambience);
    }
    // Drawn waterfalls: those whose lip lies in the piece; one across its edge is refused, as an entrance is.
    let mut falls = Vec::new();
    for (k, w) in crate::editor_area::falls_of(&header.json).iter().enumerate() {
        let lip: Vec<(f32, f32)> =
            w["lip"].as_array().into_iter().flatten().filter_map(|q| Some((q[0].as_f64()? as f32, q[1].as_f64()? as f32))).collect();
        let held = lip.iter().filter(|(x, y)| p.holds(*x, *y, canvas_m)).count();
        if held == 0 {
            continue;
        }
        if lip.iter().any(|(x, y)| !p.covers(*x, *y)) {
            // (a lip in the next piece that only touches this one's edge is that piece's)
            if !lip.iter().any(|(x, y)| p.within(*x, *y)) {
                continue;
            }
            bail!("waterfall {k}'s lip crosses the edge of piece {}: move it inside one piece", p.name);
        }
        let mut w = w.clone();
        w["lip"] = Value::Array(lip.iter().map(|(x, y)| moved(&json!([x, y]))).map(|[x, y]| json!([x, y])).collect());
        falls.push(w);
    }
    if !falls.is_empty() {
        h["falls"] = Value::Array(falls);
    }
    // Bridges: those wholly in it, then those on its halo (drawn only in its edge scenery). One across its edge is refused: a
    // player would change area half way over.
    let mut bridges = Vec::new();
    let mut beyond = Vec::new();
    for (b, line) in bridges_of(header)? {
        let sides = line.sides();
        let mine = sides.iter().all(|q| p.covers(q[0], q[1]));
        if !mine && line.over([west, south], [east, north]) {
            let [x, y] = line.line.at(line.length() / 2.0, 0.0);
            bail!("the bridge at ({x:.0}, {y:.0}) crosses the edge of piece {}: move it inside one piece", p.name);
        }
        let near = |q: &[f32; 2]| q[0] >= west - reach && q[0] <= east + reach && q[1] >= south - reach && q[1] <= north + reach;
        if !mine && !(halo > 0 && sides.iter().all(near)) {
            continue;
        }
        let mut b = b.clone();
        for end in ["from", "to"] {
            b[end] = json!(moved(&b[end]));
        }
        if let Some(via) = b["via"].as_array() {
            b["via"] = json!(via.iter().map(moved).collect::<Vec<_>>());
        }
        (if mine { &mut bridges } else { &mut beyond }).push(b);
    }
    // (its own first: a check names a bridge by its place in the list)
    bridges.append(&mut beyond);
    if !bridges.is_empty() {
        h["bridges"] = Value::Array(bridges);
    }
    // Walls: every one that comes near it, whole, so its stones, gates and joins are the same in each piece it runs through.
    let mut walls = Vec::new();
    for (w, wall) in walls_of(header)? {
        let near = |q: &[f32; 2]| {
            let by = reach + WALL_WIDE;
            q[0] >= west - by && q[0] <= east + by && q[1] >= south - by && q[1] <= north + by
        };
        if wall.path().iter().any(near) {
            let mut w = w.clone();
            w["points"] = json!(w["points"].as_array().into_iter().flatten().map(moved).collect::<Vec<_>>());
            walls.push(w);
        }
    }
    if !walls.is_empty() {
        h["walls"] = Value::Array(walls);
    }
    if let Some(lights) = header.json["lights"].as_array().filter(|l| !l.is_empty()) {
        let tx = header.size.tiles_x;
        ensure!(
            lights.len() == tx * header.size.tiles_y,
            "lights: two colours a tile of the canvas, {} expected",
            tx * header.size.tiles_y
        );
        h["lights"] = json!(
            (p.y..p.y + p.h)
                .flat_map(|ty| (p.x..p.x + p.w).map(move |x| (x, ty)))
                .map(|(x, ty)| lights[ty * tx + x].clone())
                .collect::<Vec<_>>()
        );
    }
    // The saved groups (crate::groups), each with the members the piece holds; a group left with one is none.
    if let Some(g) = header.json.get("groups").filter(|g| crate::groups::check(g).is_ok())
        && let Some(kept) = crate::groups::kept(g, |m| held.contains(m))
    {
        h["groups"] = kept;
    }
    // An imported area's own objects as the editor changed them, in its own metres: the piece made from it carries them.
    if let Some(o) = p.json.get("originals").filter(|o| o.is_object()) {
        h["originals"] = o.clone();
    }
    for key in ["settings", "atmosphere"] {
        if let Some(v) = own_or_canvas(&header.json, p, key) {
            h[key] = v;
        }
    }
    if let Some(s) = header.json["shadow"].as_f64() {
        h["shadow"] = s.into();
    }
    // The canvas's export settings are every piece's.
    if let Some(e) = header.json.get("export").filter(|e| e.is_object()) {
        h["export"] = e.clone();
    }
    Ok(Area { name: p.name.clone(), header: h, heights, materials, blend })
}

/// The canvas's bridges, each as its header has it and as read (its heights are not: they come from the ground of its piece).
fn bridges_of(header: &Header) -> Result<Vec<(&Value, crate::heightmap::Bridge)>> {
    let list = &header.json["bridges"];
    Ok(list.as_array().into_iter().flatten().zip(crate::heightmap::bridges_of(list, |_, _| 0.0)?).collect())
}

/// The canvas's walls, each as its header has it and as read.
fn walls_of(header: &Header) -> Result<Vec<(&Value, crate::wall::Wall)>> {
    let list = &header.json["walls"];
    Ok(list.as_array().into_iter().flatten().zip(crate::wall::walls_of(list)?).collect())
}

/// Piece `p`'s `key` (settings, atmosphere): its own laid on the canvas's, not in place of it, so a piece given its own name keeps
/// the canvas's scripts.
pub fn own_or_canvas(header: &Value, p: &Piece, key: &str) -> Option<Value> {
    let mut v = header.get(key).filter(|v| v.is_object()).cloned().unwrap_or(Value::Null);
    if let Some(own) = p.json.get(key).filter(|v| v.is_object()) {
        merge(&mut v, own);
    }
    v.is_object().then_some(v)
}

/// `over` laid on `base`, object by object: what `over` sets wins, what it leaves out stays.
fn merge(base: &mut Value, over: &Value) {
    match (base.as_object_mut(), over.as_object()) {
        (Some(b), Some(o)) => {
            for (k, v) in o {
                merge(b.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        _ => *base = over.clone(),
    }
}

/// One water seed for each part of the canvas's water inside a piece's grid (`src`: each grid sample's canvas sample, `fw`
/// across): the samples of one level joined inside the grid, seeded at the first, bounded by the part's extent, at the level of
/// the body it came from.
fn water_seeds(g: &Ground, src: &[usize], fw: usize) -> Vec<Value> {
    let n = src.len();
    let level = |k: usize| g.water_at(src[k]);
    let mut seen = vec![false; n];
    let mut out = Vec::new();
    for start in 0..n {
        let l = level(start);
        if seen[start] || l.is_nan() {
            continue;
        }
        let (mut lo, mut hi) = ([start % fw, start / fw], [start % fw, start / fw]);
        let mut queue = VecDeque::from([start]);
        seen[start] = true;
        while let Some(k) = queue.pop_front() {
            let (x, y) = (k % fw, k / fw);
            lo = [lo[0].min(x), lo[1].min(y)];
            hi = [hi[0].max(x), hi[1].max(y)];
            let mut next = |m: usize| {
                if !seen[m] && level(m).to_bits() == l.to_bits() {
                    seen[m] = true;
                    queue.push_back(m);
                }
            };
            if x > 0 {
                next(k - 1);
            }
            if x + 1 < fw {
                next(k + 1);
            }
            if y > 0 {
                next(k - fw);
            }
            if k + fw < n {
                next(k + fw);
            }
        }
        let body = g.levels.get(&l.to_bits()).copied().unwrap_or(f64::from(l));
        out.push(json!({ "i": start % fw, "j": start / fw, "level": body, "bounds": [lo[0], lo[1], hi[0], hi[1]] }));
    }
    out
}

/// Things on the canvas that no piece holds (in a gap): never exported, listed so the builder knows.
pub fn in_gaps(header: &Header, pieces: &[Piece]) -> Vec<Value> {
    let canvas_m = [header.size.tiles_x as f32 * TILE_M, header.size.tiles_y as f32 * TILE_M];
    let mut out = Vec::new();
    for (list, what) in [("things", "thing"), ("entrances", "entrance")] {
        for t in header.json[list].as_array().into_iter().flatten() {
            let (Some(x), Some(y)) = (t["x"].as_f64(), t["y"].as_f64()) else { continue };
            if !pieces.iter().any(|p| p.holds(x as f32, y as f32, canvas_m)) {
                out.push(json!({ "kind": "in_gap", "what": what, "id": t["id"], "at": [x, y],
                    "why": format!("this {what} stands where no piece is: it isn't exported") }));
            }
        }
    }
    let mut gap = |what: &str, v: &Value, at: [f32; 2]| {
        out.push(json!({ "kind": "in_gap", "what": what, "id": v["id"], "at": at,
            "why": format!("this {what} stands where no piece is: it isn't exported") }));
    };
    for (v, b) in bridges_of(header).unwrap_or_default() {
        if !pieces.iter().any(|p| b.sides().iter().any(|q| p.within(q[0], q[1]))) {
            gap("bridge", v, b.line.at(b.length() / 2.0, 0.0));
        }
    }
    for (v, w) in walls_of(header).unwrap_or_default() {
        if !pieces.iter().any(|p| w.path().iter().any(|q| p.covers(q[0], q[1]))) {
            gap("wall", v, w.points[0]);
        }
    }
    out
}

/// The route check across the canvas, from each piece's check (`reports`: piece name to its report, whose `fixed` lists its
/// crossings' and entrances' places and the routes that join them): a graph whose nodes are those places and whose edges are
/// working routes inside a piece and crossings between pieces. Reports pieces no crossing leads into, pieces a player can't
/// reach from the start piece, and crossings whose trigger or arrival stands where no route reaches.
pub fn canvas_routes(pieces: &[Piece], crossings: &[Crossing], reports: &BTreeMap<String, Value>, start: Option<&str>) -> Value {
    // (Node: piece and tag.)
    let mut walk: BTreeSet<(String, String)> = BTreeSet::new();
    let mut joined: BTreeMap<(String, String), Vec<(String, String)>> = BTreeMap::new();
    for (piece, r) in reports {
        for pt in r["fixed"]["points"].as_array().into_iter().flatten() {
            if pt["walkmesh"].as_bool() == Some(true) {
                walk.insert((piece.clone(), pt["tag"].as_str().unwrap_or_default().to_string()));
            }
        }
        for pair in r["fixed"]["joined"].as_array().into_iter().flatten() {
            let (Some(a), Some(b)) = (pair[0].as_str(), pair[1].as_str()) else { continue };
            let (a, b) = ((piece.clone(), a.to_string()), (piece.clone(), b.to_string()));
            joined.entry(a.clone()).or_default().push(b.clone());
            joined.entry(b).or_default().push(a);
        }
    }
    for c in crossings {
        joined.entry((c.from.clone(), c.tag.clone())).or_default().push((c.to.clone(), c.waypoint.clone()));
    }
    let start = start.map(str::to_string).or_else(|| pieces.first().map(|p| p.name.clone()));
    let mut reached: BTreeSet<(String, String)> = BTreeSet::new();
    // (From the module's start point when the start piece's check has it on the walkmesh, else from all its places.)
    let from_start = start.clone().map(|p| (p, crate::generator::START.to_string())).filter(|n| walk.contains(n));
    let mut queue: VecDeque<(String, String)> = match from_start {
        Some(n) => VecDeque::from([n]),
        None => walk.iter().filter(|(p, _)| Some(p) == start.as_ref()).cloned().collect(),
    };
    reached.extend(queue.iter().cloned());
    while let Some(n) = queue.pop_front() {
        for m in joined.get(&n).into_iter().flatten() {
            if walk.contains(m) && reached.insert(m.clone()) {
                queue.push_back(m.clone());
            }
        }
    }
    let checked = |p: &str| reports.contains_key(p);
    // (Some pieces only: crossings from the others are in their last exports, which the export checks match the cut; a walk
    // from a start piece left out proves nothing.)
    let start_checked = start.as_deref().is_some_and(checked);
    let mut problems = Vec::new();
    for p in pieces.iter().filter(|p| checked(&p.name)) {
        let ins: Vec<&Crossing> = crossings.iter().filter(|c| c.to == p.name).collect();
        if Some(&p.name) != start.as_ref() && !ins.iter().any(|c| walk.contains(&(p.name.clone(), c.waypoint.clone()))) {
            problems.push(json!({ "kind": "no_way_in", "piece": p.name, "why": format!("no crossing leads into {}", p.name) }));
        } else if start_checked && Some(&p.name) != start.as_ref() && !reached.iter().any(|(q, _)| *q == p.name) {
            problems.push(json!({ "kind": "unreached", "piece": p.name,
                "why": format!("a player can't walk to {} from {}", p.name, start.clone().unwrap_or_default()) }));
        }
    }
    for c in crossings.iter().filter(|c| checked(&c.from) && checked(&c.to)) {
        let trig = (c.from.clone(), c.tag.clone());
        let way = (c.to.clone(), c.waypoint.clone());
        if !walk.contains(&trig) {
            problems.push(json!({ "kind": "crossing_off_walkmesh", "tag": c.tag, "piece": c.from,
                "why": format!("{}'s trigger stands where the walkmesh doesn't reach", c.tag) }));
        }
        if !walk.contains(&way) {
            problems.push(json!({ "kind": "arrival_off_walkmesh", "tag": c.waypoint, "piece": c.to,
                "why": format!("{} arrives where the walkmesh doesn't reach", c.tag) }));
        } else if joined.get(&way).is_none_or(Vec::is_empty) {
            problems.push(json!({ "kind": "arrival_stranded", "tag": c.waypoint, "piece": c.to,
                "why": format!("no route leads on from where {} arrives", c.tag) }));
        }
    }
    json!({
        "start": start,
        "reached": pieces.iter().filter(|p| reached.iter().any(|(q, _)| *q == p.name)).map(|p| p.name.clone()).collect::<Vec<_>>(),
        "problems": problems,
    })
}

/// The canvas cut, without building anything: its pieces, crossings and what the cut says (for the editor's piece view).
pub fn summary(canvas: &Canvas) -> Result<Value> {
    let header = canvas.header()?;
    let ground = Ground::load(canvas, &header)?;
    let list = pieces(&header);
    let (crossings, mut warnings) = crossings(&canvas.name, &header, &ground, &list);
    warnings.extend(in_gaps(&header, &list));
    let mut rows = Vec::new();
    for p in &list {
        match area(&canvas.name, &header, &ground, p, &crossings, HALO) {
            Ok(a) => rows.push(json!({
                "name": p.name, "id": p.id,
                "things": a.header["things"].as_array().map_or(0, Vec::len),
                "objects": a.header["objects"].as_array().map_or(0, Vec::len),
                "entrances": a.header["entrances"].as_array().map_or(0, Vec::len),
                "bridges": a.header["bridges"].as_array().map_or(0, Vec::len),
                "walls": a.header["walls"].as_array().map_or(0, Vec::len),
                "water": a.header["water"].as_array().map_or(0, Vec::len),
            })),
            Err(e) => rows.push(json!({ "name": p.name, "id": p.id, "refused": format!("{e:#}") })),
        }
    }
    Ok(json!({
        "canvas": canvas.name, "pieces": rows,
        "crossings": crossings.iter().map(Crossing::json).collect::<Vec<_>>(),
        "warnings": warnings,
    }))
}

/// The pieces of `list` named in `only` (all of them when it is empty), each name checked.
pub fn chosen<'a>(list: &'a [Piece], only: &[String]) -> Result<Vec<&'a Piece>> {
    if only.is_empty() {
        return Ok(list.iter().collect());
    }
    only.iter().map(|n| list.iter().find(|p| &p.name == n).with_context(|| format!("the canvas has no piece {n}"))).collect()
}

/// The crossings' JSON, for a report.
pub fn crossings_json(list: &[Crossing]) -> Value {
    Value::Array(list.iter().map(Crossing::json).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Size;

    fn header(json: Value) -> Header {
        Header::parse("rivl", json, String::new()).unwrap()
    }

    fn base(tiles: u64, tiles_y: u64, pieces: Value) -> Value {
        json!({ "name": "rivl", "tiles": tiles, "tilesY": tiles_y, "ground": 0.0, "palette": ["grass", "dirt"], "pieces": pieces })
    }

    fn piece(id: u64, x: u64, y: u64, w: u64, h: u64) -> Value {
        json!({ "id": id, "name": format!("rivl{id:02}"), "x": x, "y": y, "w": w, "h": h })
    }

    /// Ground of `size` with heights `f(i, j)` and the paint `p(i, j)`.
    fn ground(size: Size, f: impl Fn(usize, usize) -> f32, water: &Value) -> Ground {
        let (w, h) = (size.tiles_x * 16 + 1, size.tiles_y * 16 + 1);
        let heights = (0..h).flat_map(|j| (0..w).map(move |i| (i, j))).map(|(i, j)| f(i, j)).collect();
        let paint = (0..w * h).map(|k| u8::from(k % w > 100)).collect();
        Ground::new(w, h, heights, paint, vec![false; w * h], water).unwrap()
    }

    #[test]
    fn a_piece_is_cut_out_with_the_canvas_round_it_and_its_edge_carried_on_past_the_canvas() {
        let h = header(base(20, 10, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10)])));
        let g = ground(h.size, |i, j| i as f32 * 0.01 + j as f32 * 0.001, &Value::Null);
        let list = pieces(&h);
        let a = area("rivl", &h, &g, &list[1], &[], 16).unwrap();
        let fw = 161 + 32;
        assert_eq!(a.heights.len(), fw * fw * 4);
        let read = |i: usize, j: usize| {
            let k = (j * fw + i) * 4;
            f32::from_le_bytes([a.heights[k], a.heights[k + 1], a.heights[k + 2], a.heights[k + 3]])
        };
        // The piece's own south-west sample is the canvas's (160, 0); 16 west of it, the neighbour's (144, 0).
        assert_eq!(read(16, 16), 160.0 * 0.01);
        assert_eq!(read(0, 16), 144.0 * 0.01);
        // Past the canvas's south and east edges: its edge samples carried outward.
        assert_eq!(read(16, 0), read(16, 16));
        assert_eq!(read(fw - 1, 16), 320.0 * 0.01);
        assert_eq!(a.header["tagPrefix"], "rivl");
        assert_eq!(a.header["module"], "rivl");
        assert_eq!(a.materials.len(), fw * fw);
        // Its west side meets the other piece (a cut); the rest is the canvas's edge. And the other way round for that one.
        assert_eq!(a.header["haloCuts"], json!([true, false, false, false]));
        assert_eq!(area("rivl", &h, &g, &list[0], &[], 16).unwrap().header["haloCuts"], json!([false, true, false, false]));
        assert!(a.blend.is_empty(), "no layer on the canvas: none in the piece");
        // A blend layer on the canvas: cut out with the paint, two bytes a sample.
        let mut g = g;
        g.blend = (0..g.w * g.h).map(|k| [1, (k % 7) as u8]).collect();
        let b = area("rivl", &h, &g, &list[1], &[], 16).unwrap();
        assert_eq!(b.blend.len(), fw * fw * 2);
        let k = 16 * fw + 16;
        assert_eq!(&b.blend[2 * k..2 * k + 2], &[1, ((160) % 7) as u8]);
    }

    #[test]
    fn a_pieces_own_settings_are_merged_over_the_canvases() {
        let mut j = base(20, 10, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10)]));
        j["settings"] = json!({ "name": "Riverlands", "scripts": { "OnEnter": "rivl_enter", "OnExit": "rivl_exit" } });
        j["pieces"][1]["settings"] = json!({ "name": "Riverford", "scripts": { "OnExit": "ford_exit" } });
        let h = header(j);
        let g = flat(h.size, &Value::Null);
        let list = pieces(&h);
        let a = area("rivl", &h, &g, &list[0], &[], 16).unwrap();
        assert_eq!(a.header["settings"]["name"], "Riverlands");
        let b = area("rivl", &h, &g, &list[1], &[], 16).unwrap();
        assert_eq!(b.header["settings"]["name"], "Riverford");
        assert_eq!(b.header["settings"]["scripts"]["OnEnter"], "rivl_enter", "the canvas's script stays");
        assert_eq!(b.header["settings"]["scripts"]["OnExit"], "ford_exit");
    }

    fn flat(size: Size, water: &Value) -> Ground {
        ground(size, |_, _| 5.0, water)
    }

    #[test]
    fn water_seeded_in_one_piece_floods_its_neighbour_the_same() {
        // A channel west to east across the cut at x = 100 m, seeded in the east piece only.
        let h = header(base(20, 10, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10)])));
        let channel = |_: usize, j: usize| if (60..70).contains(&j) { 2.0 } else { 5.0 };
        let g = ground(h.size, channel, &json!([{ "i": 250, "j": 64, "level": 3.0 }]));
        let list = pieces(&h);
        for p in &list {
            let a = area("rivl", &h, &g, p, &[], 32).unwrap();
            let fw = 161 + 64;
            let heights: Vec<f32> = a.heights.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
            let bodies: Vec<crate::heightmap::Body> = a.header["water"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| {
                    let v: Vec<usize> = b["bounds"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
                    crate::heightmap::Body {
                        i: b["i"].as_u64().unwrap() as usize,
                        j: b["j"].as_u64().unwrap() as usize,
                        level: b["level"].as_f64().unwrap(),
                        bounds: Some([v[0], v[1], v[2], v[3]]),
                    }
                })
                .collect();
            assert_eq!(bodies.len(), 1, "{}: one part of the channel", p.name);
            let mine = crate::heightmap::flood(&heights, fw, &bodies);
            let (i0, j0) = (p.x as isize * 16 - 32, p.y as isize * 16 - 32);
            for (k, l) in mine.iter().enumerate() {
                let want = g.water_at(g.at(i0 + (k % fw) as isize, j0 + (k / fw) as isize));
                assert_eq!(l.to_bits(), want.to_bits(), "{} sample {k}", p.name);
            }
        }
    }

    #[test]
    fn streams_lakes_and_their_joins_across_cuts_flood_each_piece_as_the_canvas() {
        // The editor's joins area (tests/data/water-joins.json: a stream into a lake at its level, a side stream, rapids and a
        // fall) with its band, as an 18-tile canvas cut in four at the area's x = 40 m and y = 40 m: across the cuts run the
        // stream, its sill and mouth, and the lake's water.
        let f: Value = serde_json::from_str(include_str!("../tests/data/water-joins.json")).unwrap();
        let r = crate::editor_area::request(&f["area"].to_string()).unwrap();
        let w = 18 * 16 + 1;
        let heights: Vec<f32> = r.body[..w * w * 4].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        let json: Value = serde_json::from_slice(&r.body[w * w * 5..]).unwrap();
        let water: Vec<Value> = json["water"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| {
                let s = |v: &Value| v.as_i64().unwrap() + 80;
                let bounds: Vec<i64> = b["bounds"].as_array().unwrap().iter().map(s).collect();
                json!({ "i": s(&b["i"]), "j": s(&b["j"]), "level": b["level"], "bounds": bounds })
            })
            .collect();
        let h = header(base(18, 18, json!([piece(1, 0, 0, 9, 9), piece(2, 9, 0, 9, 9), piece(3, 0, 9, 9, 9), piece(4, 9, 9, 9, 9)])));
        let g = Ground::new(w, w, heights, vec![0; w * w], vec![false; w * w], &Value::Array(water)).unwrap();
        // (the stream at y = 55 m and the lake both reach across the cut at x = 40 m: 9 tiles in)
        let at = |x: f32, y: f32| g.water_at(g.at(80 + (x / 0.625) as isize, 80 + (y / 0.625) as isize));
        assert!(at(39.0, 55.0) == 7.0 && at(41.0, 55.0) == 7.0, "the stream across the cut");
        assert!(
            at(60.0, 30.0) == 7.6 && at(60.0, 39.0) == 7.0 && at(60.0, 41.0) == 7.0,
            "the rapids: its own water, then its mouth across the other cut"
        );
        for p in &pieces(&h) {
            let a = area("rivl", &h, &g, p, &[], 32).unwrap();
            let fw = 9 * 16 + 1 + 64;
            let heights: Vec<f32> = a.heights.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
            let bodies: Vec<crate::heightmap::Body> = a.header["water"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| {
                    let v: Vec<usize> = b["bounds"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
                    crate::heightmap::Body {
                        i: b["i"].as_u64().unwrap() as usize,
                        j: b["j"].as_u64().unwrap() as usize,
                        level: b["level"].as_f64().unwrap(),
                        bounds: Some([v[0], v[1], v[2], v[3]]),
                    }
                })
                .collect();
            let mine = crate::heightmap::flood(&heights, fw, &bodies);
            let (i0, j0) = (p.x as isize * 16 - 32, p.y as isize * 16 - 32);
            for (k, l) in mine.iter().enumerate() {
                let want = g.water_at(g.at(i0 + (k % fw) as isize, j0 + (k / fw) as isize));
                assert_eq!(l.to_bits(), want.to_bits(), "{} sample {k}", p.name);
            }
        }
    }

    #[test]
    fn a_piece_keeps_the_saved_groups_members_it_holds_and_a_group_of_one_is_none() {
        let mut j = base(30, 10, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10)]));
        j["objects"] = json!([
            { "id": 1, "model": "house", "x": 50, "y": 50, "z": 5 },
            { "id": 2, "model": "well", "x": 60, "y": 50, "z": 5 },
            // On the halo of the west piece, standing in the east one.
            { "id": 3, "model": "rock", "x": 120, "y": 30, "z": 5 },
            { "id": 4, "model": "rock", "x": 40, "y": 40, "z": 5 },
        ]);
        j["things"] = json!([
            { "id": 1, "kind": "door", "blueprint": "", "x": 52, "y": 50 },
            { "id": 2, "kind": "waypoint", "blueprint": "", "x": 130, "y": 50 },
        ]);
        j["groups"] = json!([
            { "id": "inn", "name": "Inn", "members": ["object:1", "thing:1", "object:2"] },
            { "id": "split", "name": "Split", "members": ["object:3", "thing:2", "object:4"] },
        ]);
        let h = header(j.clone());
        let g = flat(h.size, &Value::Null);
        let list = pieces(&h);
        let west = area("rivl", &h, &g, &list[0], &[], 80).unwrap();
        let east = area("rivl", &h, &g, &list[1], &[], 80).unwrap();
        assert_eq!(west.header["groups"], json!([{ "id": "inn", "name": "Inn", "members": ["object:1", "thing:1", "object:2"] }]));
        assert_eq!(east.header["groups"], json!([{ "id": "split", "name": "Split", "members": ["object:3", "thing:2"] }]));
        // Groups that aren't ones, and a canvas without any: no key.
        j["groups"] = json!([{ "id": "a", "name": "A", "members": ["object:1", "object:1"] }]);
        assert!(area("rivl", &header(j.clone()), &g, &list[0], &[], 80).unwrap().header.get("groups").is_none());
        j.as_object_mut().unwrap().remove("groups");
        assert!(area("rivl", &header(j), &g, &list[0], &[], 80).unwrap().header.get("groups").is_none());
    }

    #[test]
    fn things_go_by_their_place_and_an_outline_across_a_cut_is_refused() {
        let mut j = base(30, 10, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10)]));
        j["things"] = json!([
            { "id": 1, "kind": "creature", "blueprint": "nw_goblina", "x": 50, "y": 50 },
            // On the cut: the east piece's.
            { "id": 2, "kind": "waypoint", "blueprint": "", "x": 100, "y": 20 },
            { "id": 3, "kind": "trigger", "blueprint": "", "x": 150, "y": 50, "outline": [[140, 40], [160, 40], [160, 60]] },
            // In the gap east of both pieces.
            { "id": 4, "kind": "waypoint", "blueprint": "", "x": 250, "y": 20 },
        ]);
        j["objects"] = json!([
            { "model": "tree", "x": 99, "y": 30, "z": 5 },
            { "model": "rock", "x": 120, "y": 30, "z": 5 },
        ]);
        let h = header(j.clone());
        let g = flat(h.size, &Value::Null);
        let list = pieces(&h);
        let west = area("rivl", &h, &g, &list[0], &[], 80).unwrap();
        let east = area("rivl", &h, &g, &list[1], &[], 80).unwrap();
        let ids = |a: &Area| a.header["things"].as_array().map_or_else(Vec::new, |l| l.iter().map(|t| t["id"].as_u64().unwrap()).collect());
        assert_eq!(ids(&west), [1]);
        assert_eq!(ids(&east), [2, 3]);
        let t3 = &east.header["things"][1];
        assert_eq!((t3["x"].as_f64(), t3["outline"][0][0].as_f64()), (Some(50.0), Some(40.0)), "in the piece's own metres");
        // Objects: its own, and its neighbour's within the halo (edge scenery), in its metres.
        let xs = |a: &Area| a.header["objects"].as_array().unwrap().iter().map(|o| o["x"].as_f64().unwrap()).collect::<Vec<_>>();
        assert_eq!(xs(&west), [99.0, 120.0]);
        assert_eq!(xs(&east), [-1.0, 20.0]);
        let gaps = in_gaps(&h, &list);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0]["id"], 4);
        // A trigger across the cut: refused by both pieces, by name.
        j["things"][2]["outline"] = json!([[90, 40], [110, 40], [110, 60]]);
        j["things"][2]["name"] = json!("Ambush");
        let h = header(j.clone());
        let e = format!("{:#}", area("rivl", &h, &g, &list[0], &[], 80).err().unwrap());
        assert!(e.contains("Ambush's outline crosses the edge of piece rivl01"), "{e}");
        // A cave dug across the cut.
        j["things"] = json!([]);
        j["entrances"] = json!([{ "id": 1, "x": 95, "y": 50, "dir": 0, "width": 4, "depth": 8, "floor": 5 }]);
        let h = header(j.clone());
        let e = format!("{:#}", area("rivl", &h, &g, &list[0], &[], 80).err().unwrap());
        assert!(e.contains("entrance 1's cave crosses the edge of piece rivl01"), "{e}");
        // Drawn waterfalls: by their lip, in the piece's metres; one across the cut refused.
        j["entrances"] = json!([]);
        // (a canvas keeps them as the Draw tool's curves)
        j["curves"] = json!([{ "id": 1, "featureKind": "waterfall", "anchors": [], "lip": [[120, 30], [124, 30]], "height": 3 }]);
        let h = header(j.clone());
        assert!(area("rivl", &h, &g, &list[0], &[], 80).unwrap().header["falls"].is_null());
        let east = area("rivl", &h, &g, &list[1], &[], 80).unwrap();
        assert_eq!(east.header["falls"], json!([{ "lip": [[20.0, 30.0], [24.0, 30.0]], "height": 3, "sound": true }]));
        j["curves"] = Value::Null;
        // One ending on the cut: the west piece's alone.
        j["falls"] = json!([{ "lip": [[96, 30], [100, 30]] }]);
        let h = header(j.clone());
        assert_eq!(area("rivl", &h, &g, &list[0], &[], 80).unwrap().header["falls"][0]["lip"], json!([[96.0, 30.0], [100.0, 30.0]]));
        assert!(area("rivl", &h, &g, &list[1], &[], 80).unwrap().header["falls"].is_null());
        j["falls"] = json!([{ "lip": [[98, 30], [102, 30]] }]);
        let h = header(j);
        let e = format!("{:#}", area("rivl", &h, &g, &list[0], &[], 80).err().unwrap());
        assert!(e.contains("waterfall 0's lip crosses the edge of piece rivl01"), "{e}");
    }

    #[test]
    fn a_wall_across_a_cut_is_whole_in_both_pieces_and_a_bridge_across_one_is_refused() {
        let mut j = base(40, 10, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10), piece(3, 30, 0, 10, 10)]));
        j["walls"] = json!([
            // Across the first cut, and on past the west piece's halo.
            { "id": 4, "points": [[60, 50], [100, 55], [190, 50]], "height": 1.2, "seed": 9, "gates": [{ "id": 1, "kind": "field", "at": 0.1 }] },
            // In the west piece, out of the east one's sight; and in the gap, on the east pieces' halos.
            { "id": 5, "points": [[10, 20], [30, 20]], "height": 1.2, "seed": 1 },
            { "id": 6, "points": [[240, 20], [260, 20]], "height": 1.2, "seed": 1 },
        ]);
        j["bridges"] = json!([
            { "id": 1, "from": [120, 20], "to": [140, 20], "via": [[130, 22]], "width": 3, "deck": 8 },
            { "id": 2, "from": [70, 20], "to": [90, 20], "width": 3, "deck": 8 },
            { "id": 3, "from": [220, 20], "to": [235, 20], "width": 3, "deck": 8 },
        ]);
        let h = header(j.clone());
        let g = flat(h.size, &Value::Null);
        let list = pieces(&h);
        let made: Vec<Area> = list.iter().map(|p| area("rivl", &h, &g, p, &[], 80).unwrap()).collect();
        let ids =
            |a: &Area, k: &str| a.header[k].as_array().map_or_else(Vec::new, |l| l.iter().map(|t| t["id"].as_u64().unwrap()).collect());
        assert_eq!(made.iter().map(|a| ids(a, "walls")).collect::<Vec<_>>(), [vec![4, 5], vec![4, 6], vec![6]]);
        // (each piece's own bridge first, then those its edge scenery shows)
        assert_eq!(made.iter().map(|a| ids(a, "bridges")).collect::<Vec<_>>(), [vec![2, 1], vec![1, 2, 3], vec![]]);
        let mut whole = j["walls"][0].clone();
        assert_eq!(made[0].header["walls"][0]["points"], json!([[60.0, 50.0], [100.0, 55.0], [190.0, 50.0]]));
        whole["points"] = json!([[-40.0, 50.0], [0.0, 55.0], [90.0, 50.0]]);
        assert_eq!(made[1].header["walls"][0], whole, "in the piece's metres, the rest as it was");
        assert_eq!(made[1].header["bridges"][0]["via"], json!([[30.0, 22.0]]));
        let gaps: Vec<_> = in_gaps(&h, &list).iter().map(|v| (v["what"].clone(), v["id"].clone())).collect();
        assert_eq!(gaps, [(json!("bridge"), json!(3)), (json!("wall"), json!(6))]);
        // No way through the wall: its stretch of the cut is closed, the rest open.
        let (ways, _) = crossings("rivl", &h, &g, &list);
        let east: Vec<&Crossing> = ways.iter().filter(|c| c.dir == 'e').collect();
        assert!(east.iter().all(|c| c.outline.iter().all(|q| q[1] < 54.7) || c.outline.iter().all(|q| q[1] > 55.3)), "{east:?}");
        assert!(east.iter().any(|c| c.arrive[1] < 50.0) && east.iter().any(|c| c.arrive[1] > 60.0));
        // One along the cut shuts all it runs beside.
        j["walls"] = json!([{ "id": 4, "points": [[102, 0.5], [102, 99.5]], "height": 1.2, "seed": 9 }]);
        assert!(crossings("rivl", &header(j.clone()), &g, &list).0.is_empty());
        // A bridge across the cut: refused by both, by its place; one that only reaches it is its piece's.
        for (from, to, crosses) in [(90, 110, true), (90, 100, false)] {
            j["bridges"] = json!([{ "id": 1, "from": [from, 20], "to": [to, 20], "width": 3, "deck": 8 }]);
            let h = header(j.clone());
            for p in &list[..2] {
                let e = area("rivl", &h, &g, p, &[], 80).err().map(|e| format!("{e:#}"));
                assert_eq!(
                    e.is_some_and(|e| e.contains(&format!("the bridge at (100, 20) crosses the edge of piece {}", p.name))),
                    crosses
                );
            }
        }
    }

    #[test]
    fn a_piece_read_back_from_its_export_file_sums_as_cut() {
        // Crossings carry f32 numbers (an outline 5 cm off the cut, a bearing of pi/2); the export's file must give them back
        // to the bit, or every piece holding one reads as changed since its export.
        let h = header(base(20, 20, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10), piece(3, 0, 10, 10, 10)])));
        let g = flat(h.size, &Value::Null);
        let list = pieces(&h);
        let (all, _) = crossings("rivl", &h, &g, &list);
        for p in &list {
            let a = area("rivl", &h, &g, p, &all, HALO).unwrap();
            let now = crate::canvas_publish::print(&a.header, &a.heights, &a.materials, &a.blend).unwrap();
            let file: Value = serde_json::from_str(&serde_json::to_string_pretty(&a.header).unwrap()).unwrap();
            let read = crate::canvas_publish::print(&file, &a.heights, &a.materials, &a.blend).unwrap();
            assert_eq!(read, now, "{}", p.name);
        }
    }

    #[test]
    fn crossings_cover_the_open_ground_of_each_cut_both_ways() {
        let mut j = base(20, 20, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10), piece(3, 0, 10, 10, 10)]));
        let h = header(j.clone());
        let size = h.size;
        let g = flat(size, &Value::Null);
        let list = pieces(&h);
        let (all, warnings) = crossings("rivl", &h, &g, &list);
        assert!(warnings.is_empty());
        // Each cut: 156 open samples (2 off each corner), 5 crossings of at most 32, each way.
        assert_eq!(all.len(), 2 * 2 * 5);
        let east: Vec<&Crossing> = all.iter().filter(|c| c.dir == 'e').collect();
        assert_eq!(east.len(), 5);
        let c = east[0];
        assert_eq!((c.from.as_str(), c.to.as_str()), ("rivl01", "rivl02"));
        assert!(c.tag.starts_with("rivl_x160_") && c.tag.ends_with('e') && c.tag.len() <= 32);
        assert_eq!(c.waypoint, c.tag.replace("_x", "_w"));
        assert_eq!(c.arrive[0], 104.0);
        assert!(c.outline.iter().all(|q| (98.5..100.0).contains(&q[0])), "{:?}", c.outline);
        let back = all.iter().find(|b| b.key == c.key && b.dir == 'w').unwrap();
        assert!(back.outline.iter().all(|q| (100.0..=101.5).contains(&q[0])) && back.arrive[0] == 96.0);
        assert!(all.iter().all(|c| (c.outline[0][1] - c.outline[2][1]).abs() <= 20.0 || (c.outline[0][0] - c.outline[2][0]).abs() <= 20.0));
        // Ids: each crossing's own pair, never twice.
        let ids: BTreeSet<u32> = all.iter().flat_map(|c| [c.id, c.id + 1]).collect();
        assert_eq!(ids.len(), all.len() * 2);
        // (The largest canvas's last sample, the last direction: still a game int.)
        assert!(CROSSING_IDS + ((3 * 2049 + 2048) * 2049 + 2048) * 2 + 1 < i32::MAX as u32);
        // In the pieces: the trigger where the player leaves, linked to the waypoint where they arrive.
        let a = area("rivl", &h, &g, &list[0], &all, 80).unwrap();
        let things = a.header["things"].as_array().unwrap();
        let trig = things.iter().find(|t| t["tag"] == c.tag.as_str()).unwrap();
        assert_eq!(trig["fields"]["LinkedTo"], c.waypoint.as_str());
        assert_eq!((trig["fields"]["Type"].as_u64(), trig["fields"]["LinkedToFlags"].as_u64()), (Some(1), Some(2)));
        assert_eq!(trig["fields"]["ScriptOnEnter"], CROSS_SCRIPT);
        let b = area("rivl", &h, &g, &list[1], &all, 80).unwrap();
        let way = b.header["things"].as_array().unwrap().iter().find(|t| t["tag"] == c.waypoint.as_str()).unwrap();
        assert_eq!((way["kind"].as_str(), way["x"].as_f64(), way["bearing"].as_f64()), (Some("waypoint"), Some(4.0), Some(0.0)));
        // Deep water across the cut splits its stretch; a stretch turned off is gone both ways.
        let wet =
            ground(size, |i, j| if i > 140 && (70..80).contains(&j) { 2.0 } else { 5.0 }, &json!([{ "i": 150, "j": 75, "level": 4.0 }]));
        let (split, _) = crossings("rivl", &h, &wet, &list);
        let e: Vec<&Crossing> = split.iter().filter(|c| c.dir == 'e').collect();
        assert!(e.iter().all(|c| c.outline.iter().all(|q| q[1] <= 70.0 * 0.625 || q[1] >= 80.0 * 0.625)), "none over the water");
        // Walked deep water doesn't.
        let mut walked =
            ground(size, |i, j| if i > 140 && (70..80).contains(&j) { 2.0 } else { 5.0 }, &json!([{ "i": 150, "j": 75, "level": 4.0 }]));
        walked.deep_water = DeepWater::Walkable;
        let (through, _) = crossings("rivl", &h, &walked, &list);
        let over = |c: &&Crossing| c.dir == 'e' && c.outline.iter().any(|q| (71.0 * 0.625..79.0 * 0.625).contains(&q[1]));
        assert!(through.iter().any(|c| over(&c)), "one over the water");
        // A rough bed too steep to walk on: closed walked on its bed, open at swimming depth (its surface flat over it).
        let rough = |j: usize| if j % 4 < 2 { 0.0 } else { 2.0 };
        let mut bed = ground(
            size,
            |i, j| if i > 140 && (70..80).contains(&j) { rough(j) } else { 5.0 },
            &json!([{ "i": 150, "j": 75, "level": 4.0 }]),
        );
        bed.deep_water = DeepWater::Walkable;
        let (on_bed, _) = crossings("rivl", &h, &bed, &list);
        assert!(!on_bed.iter().any(|c| over(&c)), "none over the rough bed");
        bed.deep_water = DeepWater::Swim;
        let (swum, _) = crossings("rivl", &h, &bed, &list);
        assert!(swum.iter().any(|c| over(&c)), "one at swimming depth");
        bed.deep_water = DeepWater::Dive;
        let (dived, _) = crossings("rivl", &h, &bed, &list);
        assert!(dived.iter().any(|c| over(&c)), "one over the diving floor");
        j["crossingsOff"] = json!([c.key]);
        let (fewer, _) = crossings("rivl", &header(j), &g, &list);
        assert_eq!(fewer.len(), all.len() - 2);
    }

    #[test]
    fn the_canvas_route_check_finds_pieces_no_one_reaches() {
        let h = header(base(30, 10, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10), piece(3, 20, 0, 10, 10)])));
        let g = flat(h.size, &Value::Null);
        let list = pieces(&h);
        let (all, _) = crossings("rivl", &h, &g, &list);
        // Every place on the walkmesh, and each piece's places all joined: everything is reached.
        let report = |piece: &str, off: &[&str], joined: bool| {
            let tags: Vec<String> = all
                .iter()
                .flat_map(|c| [(c.from.clone(), c.tag.clone()), (c.to.clone(), c.waypoint.clone())])
                .filter(|(p, _)| p == piece)
                .map(|(_, t)| t)
                .collect();
            let pairs: Vec<Value> = if joined {
                tags.iter().flat_map(|a| tags.iter().filter(move |b| a < *b).map(move |b| json!([a, b]))).collect()
            } else {
                vec![]
            };
            json!({ "fixed": {
                "points": tags.iter().map(|t| json!({ "tag": t, "walkmesh": !off.contains(&t.as_str()) })).collect::<Vec<_>>(),
                "joined": pairs } })
        };
        let mut reports: BTreeMap<String, Value> =
            ["rivl01", "rivl02", "rivl03"].iter().map(|p| (p.to_string(), report(p, &[], true))).collect();
        let r = canvas_routes(&list, &all, &reports, None);
        assert_eq!(r["reached"], json!(["rivl01", "rivl02", "rivl03"]));
        assert_eq!(r["problems"], json!([]));
        // The middle piece's places are walkable but nothing joins them: the far piece can't be reached, and arrivals there
        // lead nowhere.
        reports.insert("rivl02".into(), report("rivl02", &[], false));
        let r = canvas_routes(&list, &all, &reports, None);
        assert_eq!(r["reached"], json!(["rivl01", "rivl02"]));
        let kinds: BTreeSet<&str> = r["problems"].as_array().unwrap().iter().filter_map(|p| p["kind"].as_str()).collect();
        assert!(kinds.contains("unreached") && kinds.contains("arrival_stranded"), "{kinds:?}");
        // Every arrival in the far piece off the walkmesh: no way in.
        let arrivals: Vec<String> = all.iter().filter(|c| c.to == "rivl03").map(|c| c.waypoint.clone()).collect();
        let off: Vec<&str> = arrivals.iter().map(String::as_str).collect();
        reports.insert("rivl02".into(), report("rivl02", &[], true));
        reports.insert("rivl03".into(), report("rivl03", &off, true));
        let r = canvas_routes(&list, &all, &reports, Some("rivl01"));
        assert!(r["problems"].as_array().unwrap().iter().any(|p| p["kind"] == "no_way_in" && p["piece"] == "rivl03"), "{r}");
        // The middle piece exported alone: its neighbours' crossings into it count, and no walk from the start is claimed.
        let alone: BTreeMap<String, Value> = [("rivl02".to_string(), report("rivl02", &[], true))].into_iter().collect();
        let r = canvas_routes(&list, &all, &alone, Some("rivl01"));
        assert_eq!(r["problems"], json!([]), "{r}");
    }

    #[test]
    fn a_canvas_made_from_an_area_tags_its_pieces_and_crossings_with_that_area_s_prefix() {
        let mut j = base(20, 10, json!([piece(1, 0, 0, 10, 10), piece(2, 10, 0, 10, 10)]));
        j["tagPrefix"] = "lsplains".into();
        let h = header(j.clone());
        let g = flat(h.size, &Value::Null);
        let list = pieces(&h);
        let (all, _) = crossings("rivl", &h, &g, &list);
        assert!(all.iter().all(|c| c.tag.starts_with("lsplains_x") && c.waypoint.starts_with("lsplains_w")));
        let a = area("rivl", &h, &g, &list[0], &all, 0).unwrap();
        assert_eq!(a.header["tagPrefix"], "lsplains");
        assert_eq!(a.header["module"], "rivl");
        j["tagPrefix"] = "Not-one".into();
        assert!(Header::parse("rivl", j, String::new()).is_err());
    }
}
