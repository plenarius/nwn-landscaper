// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Geomorphs: small squares of finished ground kept in a library (a *set*) and joined into new areas
//! (docs/DESIGN-geomorphs.md, steps 1 and 2). This is the storage, the socket reader and turning; the layout generator is
//! [`plan`], the routes serve/geomorphs.rs.
//!
//! One folder a set, `geomorphs/<set>/` in the workspace:
//!
//! ```text
//! set.json      the set: its size in tiles, kind, roof, and each geomorph's name, weight, sockets, palette and lists
//! <id>.lscb     one geomorph's ground in the canvas block format (crate::canvas, `LSCB`), 16 samples a tile plus one a side
//! ```
//!
//! **Sockets** are read from the ground on every save ([`read_sockets`]): one a tile edge, at its middle, open where the floor
//! reaches the edge and closed where rock does. Each side reads in one direction whatever the geomorph's turn: north and
//! south from the west, east and west from the south, so neighbours compare index by index ([`fits`]). A builder's override
//! (`override`, null for "as read") wins over the reading.
//!
//! **Turns and mirrors** ([`Transform`]) move samples to samples: the grid has the same spacing both ways and an odd number of
//! samples a side, so nothing is resampled.

pub mod plan;
pub mod stamp;
pub mod starter;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::canvas::{Block, Damaged, TILE_SAMPLES};

/// The set's file in its folder.
pub const SET_FILE: &str = "set.json";
/// `set.json`'s format.
pub const FORMAT: u64 = 1;
/// The largest geomorph a side, in tiles (an area's limit).
pub const MAX_TILES: usize = 32;
/// Metres between samples.
pub const SPACING: f64 = 0.625;
/// A level step (the export's tile levels, `TRANSITION` in generator/terrain.rs).
pub const LEVEL_M: f64 = 5.0;
/// A cave's rock is void from this far under its roof up (heightmap.rs `VOID_BELOW`).
const VOID_BELOW: f32 = crate::heightmap::VOID_BELOW;
/// The samples of a tile edge the reader looks at: the middle 7.5 m of its 10 m (2 to 14 of 0 to 16), where the game's
/// pathfinding crosses between tiles.
const MIDDLE: std::ops::RangeInclusive<usize> = 2..=14;
/// Floor samples of the middle 13 that make a socket open: 2.5 m and more.
const OPEN_AT: usize = 5;

/// A set's or geomorph's name: 1 to 16 lower case letters, digits or `_` (the id is a file name).
pub fn name_ok(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

/// The workspace's sets.
pub fn dir(root: &Path) -> PathBuf {
    root.join("geomorphs")
}

/// How wide an open socket is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Width {
    /// Narrower than the tile edge (6 to 8 m in a cave).
    Passage,
    /// Floor across the whole tile edge.
    Wide,
}

/// An open socket: its floor's level in 5 m steps over the geomorph's base, and its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Socket {
    pub level: i32,
    pub width: Width,
}

/// A side's sockets, one a tile edge; None is closed.
pub type SideSockets = Vec<Option<Socket>>;

/// A side of a geomorph or of a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dir {
    N,
    E,
    S,
    W,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::N, Dir::E, Dir::S, Dir::W];

    pub fn opposite(self) -> Dir {
        match self {
            Dir::N => Dir::S,
            Dir::E => Dir::W,
            Dir::S => Dir::N,
            Dir::W => Dir::E,
        }
    }

    /// The step to the neighbour on this side, (east, north).
    pub fn step(self) -> (i64, i64) {
        match self {
            Dir::N => (0, 1),
            Dir::E => (1, 0),
            Dir::S => (0, -1),
            Dir::W => (-1, 0),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Dir::N => "n",
            Dir::E => "e",
            Dir::S => "s",
            Dir::W => "w",
        }
    }
}

/// The four sides' sockets: `n` and `s` read from the west, `e` and `w` from the south.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sockets {
    pub n: SideSockets,
    pub e: SideSockets,
    pub s: SideSockets,
    pub w: SideSockets,
}

impl Sockets {
    pub fn side(&self, d: Dir) -> &SideSockets {
        match d {
            Dir::N => &self.n,
            Dir::E => &self.e,
            Dir::S => &self.s,
            Dir::W => &self.w,
        }
    }

    fn side_mut(&mut self, d: Dir) -> &mut SideSockets {
        match d {
            Dir::N => &mut self.n,
            Dir::E => &mut self.e,
            Dir::S => &mut self.s,
            Dir::W => &mut self.w,
        }
    }

    /// Mirrored west to east: east and west swap, north and south read backwards.
    pub fn mirrored(&self) -> Sockets {
        let rev = |s: &SideSockets| s.iter().rev().copied().collect();
        Sockets { n: rev(&self.n), e: self.w.clone(), s: rev(&self.s), w: self.e.clone() }
    }

    /// Turned 90° anticlockwise: north becomes west, east north, south east, west south (each read its own way).
    pub fn turned(&self) -> Sockets {
        let rev = |s: &SideSockets| s.iter().rev().copied().collect();
        Sockets { w: self.n.clone(), n: rev(&self.e), e: self.s.clone(), s: rev(&self.w) }
    }

    /// Under `t`: mirrored first, then turned.
    pub fn under(&self, t: Transform) -> Sockets {
        let mut s = if t.mirror { self.mirrored() } else { self.clone() };
        for _ in 0..t.turn % 4 {
            s = s.turned();
        }
        s
    }

    /// Whether side `d` has an open socket.
    pub fn open(&self, d: Dir) -> bool {
        self.side(d).iter().any(Option::is_some)
    }
}

/// A turn by `turn` times 90° anticlockwise after a mirror west to east when `mirror`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Transform {
    pub turn: u8,
    pub mirror: bool,
}

impl Transform {
    /// Where point (x, y) of a square `side` long goes (metres or sample units).
    pub fn point(self, x: f64, y: f64, side: f64) -> (f64, f64) {
        let (mut x, mut y) = if self.mirror { (side - x, y) } else { (x, y) };
        for _ in 0..self.turn % 4 {
            (x, y) = (side - y, x);
        }
        (x, y)
    }

    /// Where a bearing (degrees anticlockwise from east) goes.
    pub fn bearing(self, b: f64) -> f64 {
        let b = if self.mirror { 180.0 - b } else { b };
        (b + 90.0 * f64::from(self.turn % 4)).rem_euclid(360.0)
    }

    /// Where whole cell (x, y) of an `n` by `n` grid goes (a sample of a grid of n samples, or a tile).
    pub fn cell(self, x: usize, y: usize, n: usize) -> (usize, usize) {
        let last = n - 1;
        let (mut x, mut y) = if self.mirror { (last - x, y) } else { (x, y) };
        for _ in 0..self.turn % 4 {
            (x, y) = (last - y, x);
        }
        (x, y)
    }
}

/// A square grid of `n` by `n` values, rows from the south, under `t`.
pub fn transform_grid<T: Copy>(grid: &[T], n: usize, t: Transform) -> Vec<T> {
    let mut out = grid.to_vec();
    for y in 0..n {
        for x in 0..n {
            let (tx, ty) = t.cell(x, y, n);
            out[ty * n + tx] = grid[y * n + x];
        }
    }
    out
}

/// A square block under `t`.
pub fn transform_block(b: &Block, t: Transform) -> Block {
    let n = b.width;
    Block {
        width: n,
        height: n,
        heights: transform_grid(&b.heights, n, t),
        paint: transform_grid(&b.paint, n, t),
        chasm: b.chasm.as_ref().map(|c| transform_grid(c, n, t)),
        blend: b.blend.as_ref().map(|c| transform_grid(c, n, t)),
        cover: b.cover.as_ref().map(|c| transform_grid(c, n, t)),
    }
}

/// Whether two touching sides fit: socket for socket, both closed, or both open with the same width at the same level
/// (each its own level plus its slot's `lift`).
pub fn fits(a: &[Option<Socket>], lift_a: i32, b: &[Option<Socket>], lift_b: i32) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| match (x, y) {
            (None, None) => true,
            (Some(x), Some(y)) => x.width == y.width && x.level + lift_a == y.level + lift_b,
            _ => false,
        })
}

/// The sockets of `ground`, a geomorph `size` tiles a side under roof `roof` (rock from `roof - 0.3` up is void), and the base
/// its levels count from: `base` when given (the editor sends the cave's floor), else the lowest open socket's floor rounded
/// to a 5 m step (0 with none open).
pub fn read_sockets(ground: &Block, size: usize, roof: Option<f32>, base: Option<f64>) -> (Sockets, f64) {
    let n = size * TILE_SAMPLES + 1;
    let floor = |k: usize| ground.chasm.as_ref().is_none_or(|c| c[k] == 0) && roof.is_none_or(|r| ground.heights[k] < r - VOID_BELOW);
    let at = |d: Dir, t: usize| match d {
        Dir::N => (n - 1) * n + t,
        Dir::S => t,
        Dir::E => t * n + n - 1,
        Dir::W => t * n,
    };
    // Each tile edge's floor: (its median height, wide) or closed.
    let mut found: Vec<(Dir, usize, Option<(f32, Width)>)> = Vec::new();
    for d in Dir::ALL {
        for k in 0..size {
            let edge: Vec<usize> = (0..=TILE_SAMPLES).map(|s| at(d, k * TILE_SAMPLES + s)).collect();
            let mut mid: Vec<f32> = MIDDLE.map(|s| edge[s]).filter(|&s| floor(s)).map(|s| ground.heights[s]).collect();
            let open = (mid.len() >= OPEN_AT).then(|| {
                mid.sort_by(f32::total_cmp);
                let wide = edge.iter().all(|&s| floor(s));
                (mid[mid.len() / 2], if wide { Width::Wide } else { Width::Passage })
            });
            found.push((d, k, open));
        }
    }
    let lowest = found.iter().filter_map(|f| f.2.map(|o| f64::from(o.0))).fold(f64::INFINITY, f64::min);
    let base = base.unwrap_or(if lowest.is_finite() { LEVEL_M * (lowest / LEVEL_M).round() } else { 0.0 });
    let mut s = Sockets { n: vec![None; size], e: vec![None; size], s: vec![None; size], w: vec![None; size] };
    for (d, k, open) in found {
        s.side_mut(d)[k] = open.map(|(h, width)| Socket { level: ((f64::from(h) - base) / LEVEL_M).round() as i32, width });
    }
    (s, base)
}

/// A builder's correction to one socket: closed, or open as given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Fix {
    Closed(Closed),
    Open(Socket),
}

/// The word `"closed"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Closed {
    Closed,
}

/// The builder's corrections, side by side as [`Sockets`] reads; null: as read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    #[serde(default)]
    pub n: Vec<Option<Fix>>,
    #[serde(default)]
    pub e: Vec<Option<Fix>>,
    #[serde(default)]
    pub s: Vec<Option<Fix>>,
    #[serde(default)]
    pub w: Vec<Option<Fix>>,
}

impl Override {
    fn side(&self, d: Dir) -> &Vec<Option<Fix>> {
        match d {
            Dir::N => &self.n,
            Dir::E => &self.e,
            Dir::S => &self.s,
            Dir::W => &self.w,
        }
    }
}

fn one() -> f64 {
    1.0
}

/// One geomorph of a set, as `set.json` holds it. What the engine doesn't read (`palette`, `lists`, anything the editor adds)
/// is kept as it came.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Geomorph {
    pub id: String,
    pub name: String,
    #[serde(default = "one")]
    pub weight: f64,
    #[serde(default)]
    pub no_mirror: bool,
    /// The height (m) its socket levels count from.
    #[serde(default)]
    pub base: f64,
    /// The sockets as read from its ground.
    pub sockets: Sockets,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#override: Option<Override>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Geomorph {
    /// Its sockets with the builder's corrections.
    pub fn effective(&self) -> Sockets {
        let mut s = self.sockets.clone();
        if let Some(o) = &self.r#override {
            for d in Dir::ALL {
                for (k, fix) in o.side(d).iter().enumerate() {
                    if let (Some(fix), Some(slot)) = (fix, s.side_mut(d).get_mut(k)) {
                        *slot = match fix {
                            Fix::Closed(_) => None,
                            Fix::Open(o) => Some(*o),
                        };
                    }
                }
            }
        }
        s
    }
}

/// Metres of rock over the floor of a cave whose file says nothing else (the editor's CAVE_ROCK).
pub const ROCK: f64 = 6.0;

/// A set, as `set.json` holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Set {
    pub format: u64,
    pub name: String,
    /// Tiles a side.
    pub size: usize,
    /// `underground` or `interior`, as an area's kind.
    pub kind: String,
    pub roof: f64,
    /// Metres of rock from the floor up to `roof`, when not the usual 6.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rock: Option<f64>,
    #[serde(default)]
    pub clearance: Option<f64>,
    pub geomorphs: Vec<Geomorph>,
}

impl Set {
    /// The set in `bytes`, checked.
    pub fn parse(bytes: &[u8]) -> Result<Set> {
        let set: Set = serde_json::from_slice(bytes).context("not a geomorph set")?;
        ensure!(set.format <= FORMAT, "format {} (this engine reads {FORMAT})", set.format);
        ensure!((1..=MAX_TILES).contains(&set.size), "a geomorph is 1 to {MAX_TILES} tiles a side, not {}", set.size);
        ensure!(matches!(set.kind.as_str(), "underground" | "interior"), "kind {:?}: underground or interior", set.kind);
        ensure!(set.roof.is_finite(), "roof: a height in metres");
        let mut ids = std::collections::BTreeSet::new();
        for g in &set.geomorphs {
            ensure!(name_ok(&g.id), "geomorph id {:?}: 1 to 16 lower case letters, digits or _", g.id);
            ensure!(ids.insert(g.id.as_str()), "geomorph {} twice", g.id);
            ensure!(g.weight.is_finite() && g.weight >= 0.0, "geomorph {}: weight {} (0 or more)", g.id, g.weight);
            for d in Dir::ALL {
                ensure!(
                    g.sockets.side(d).len() == set.size,
                    "geomorph {}: {} sockets on side {}, {} expected",
                    g.id,
                    g.sockets.side(d).len(),
                    d.key(),
                    set.size
                );
            }
        }
        Ok(set)
    }

    /// Samples a side of its geomorphs' ground.
    pub fn samples(&self) -> usize {
        self.size * TILE_SAMPLES + 1
    }

    pub fn get(&self, id: &str) -> Option<&Geomorph> {
        self.geomorphs.iter().find(|g| g.id == id)
    }
}

/// A set the workspace hasn't got, or a geomorph a set hasn't.
#[derive(Debug)]
pub struct Missing(pub String);

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Missing {}

/// The sets of the workspace at `root`: each folder's name and its set, or what is wrong with it.
pub fn list(root: &Path) -> Vec<(String, Result<Set>)> {
    let mut out: Vec<(String, Result<Set>)> = std::fs::read_dir(dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().filter(|n| name_ok(n)).map(str::to_string))
        .filter(|n| dir(root).join(n).join(SET_FILE).is_file())
        .map(|n| {
            let set = load(root, &n);
            (n, set)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn set_dir(root: &Path, set: &str) -> Result<PathBuf> {
    ensure!(name_ok(set), "bad set name {set:?} (1 to 16 lower case letters, digits or _)");
    Ok(dir(root).join(set))
}

/// Set `set` of the workspace at `root`.
pub fn load(root: &Path, set: &str) -> Result<Set> {
    let file = set_dir(root, set)?.join(SET_FILE);
    let bytes = match crate::atomic::read(&file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Missing(format!("there is no geomorph set called {set}")).into()),
        Err(e) => return Err(e).with_context(|| format!("reading geomorphs/{set}/{SET_FILE}")),
    };
    Set::parse(&bytes).map_err(|e| Damaged { file: format!("geomorphs/{set}/{SET_FILE}"), why: format!("{e:#}") }.into())
}

/// Geomorph `id`'s ground in `set`, kept in folder `folder`.
pub fn ground(root: &Path, folder: &str, set: &Set, id: &str) -> Result<Block> {
    if set.get(id).is_none() {
        bail!(Missing(format!("set {folder} has no geomorph {id}")));
    }
    let file = set_dir(root, folder)?.join(format!("{id}.lscb"));
    let bytes = crate::atomic::read(&file).with_context(|| format!("reading geomorphs/{folder}/{id}.lscb"))?;
    let n = set.samples();
    Block::decode(&bytes, n, n).map_err(|e| Damaged { file: format!("geomorphs/{folder}/{id}.lscb"), why: format!("{e:#}") }.into())
}

/// What a save sends: one geomorph's ground and what goes with it.
pub struct Save {
    pub id: String,
    pub name: String,
    pub size: Option<usize>,
    pub kind: String,
    pub roof: f64,
    pub rock: Option<f64>,
    pub clearance: Option<f64>,
    pub ground: Block,
    /// The height levels count from; None: read from the ground.
    pub base: Option<f64>,
    pub weight: Option<f64>,
    pub no_mirror: Option<bool>,
    pub r#override: Option<Override>,
    /// `palette`, `lists` and anything else the editor keeps with it.
    pub rest: Map<String, Value>,
}

/// Saves geomorph `s.id` into set `set` (made with this save's size, kind and roof if it is new) and answers it with its
/// sockets read. A save into an existing set must have its size and kind.
pub fn save(root: &Path, set: &str, s: Save) -> Result<Geomorph> {
    ensure!(name_ok(&s.id), "bad geomorph id {:?} (1 to 16 lower case letters, digits or _)", s.id);
    let folder = set_dir(root, set)?;
    let lock = crate::canvas::lock(&folder);
    let _turn = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut current = match load(root, set) {
        Ok(c) => c,
        Err(e) if e.downcast_ref::<Missing>().is_some() => {
            let n = s.ground.width;
            ensure!(n > 1 && (n - 1).is_multiple_of(TILE_SAMPLES), "the ground is {n} samples a side: 16 a tile plus one");
            Set {
                format: FORMAT,
                name: set.to_string(),
                size: s.size.unwrap_or((n - 1) / TILE_SAMPLES),
                kind: s.kind.clone(),
                roof: s.roof,
                rock: s.rock.filter(|r| *r != ROCK),
                clearance: s.clearance,
                geomorphs: Vec::new(),
            }
        }
        Err(e) => return Err(e),
    };
    ensure!(matches!(s.kind.as_str(), "underground" | "interior"), "a geomorph is cut from a cave or an interior, not {:?}", s.kind);
    ensure!(s.kind == current.kind, "set {set} holds {} geomorphs; this one is {}", current.kind, s.kind);
    if let Some(size) = s.size {
        ensure!(size == current.size, "set {set}'s geomorphs are {0} by {0} tiles; this one is {size} by {size}", current.size);
    }
    let n = current.samples();
    ensure!(
        s.ground.width == n && s.ground.height == n,
        "the ground is {} by {} samples; set {set}'s geomorphs are {n} by {n} ({} tiles a side)",
        s.ground.width,
        s.ground.height,
        current.size
    );
    let (sockets, base) = read_sockets(&s.ground, current.size, Some(current.roof as f32), s.base);
    let old = current.get(&s.id).cloned();
    let g = Geomorph {
        id: s.id.clone(),
        name: if s.name.trim().is_empty() { s.id.clone() } else { s.name.trim().to_string() },
        weight: s.weight.or(old.as_ref().map(|o| o.weight)).unwrap_or(1.0),
        no_mirror: s.no_mirror.or(old.as_ref().map(|o| o.no_mirror)).unwrap_or(false),
        base,
        sockets,
        r#override: s.r#override.filter(|o| *o != Override::default()),
        rest: s.rest,
    };
    ensure!(g.weight.is_finite() && g.weight >= 0.0, "weight {}: 0 or more", g.weight);
    match current.geomorphs.iter_mut().find(|o| o.id == g.id) {
        Some(o) => *o = g.clone(),
        None => current.geomorphs.push(g.clone()),
    }
    std::fs::create_dir_all(&folder).with_context(|| format!("making geomorphs/{set}"))?;
    crate::atomic::write(&folder.join(format!("{}.lscb", g.id)), &s.ground.encode())?;
    crate::atomic::write(&folder.join(SET_FILE), &serde_json::to_vec_pretty(&current)?)?;
    Ok(g)
}

/// Deletes geomorph `id` from set `set`; the set's folder goes with its last geomorph.
pub fn delete(root: &Path, set: &str, id: &str) -> Result<()> {
    let folder = set_dir(root, set)?;
    let lock = crate::canvas::lock(&folder);
    let _turn = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut current = load(root, set)?;
    let before = current.geomorphs.len();
    current.geomorphs.retain(|g| g.id != id);
    if current.geomorphs.len() == before {
        bail!(Missing(format!("set {set} has no geomorph {id}")));
    }
    if current.geomorphs.is_empty() {
        std::fs::remove_dir_all(&folder).with_context(|| format!("removing geomorphs/{set}"))?;
    } else {
        crate::atomic::write(&folder.join(SET_FILE), &serde_json::to_vec_pretty(&current)?)?;
        let _ = std::fs::remove_file(folder.join(format!("{id}.lscb")));
    }
    Ok(())
}

/// The starter set, written into the workspace at `root` the first time it has no `geomorphs/` folder.
pub fn ensure_starter(root: &Path) -> Result<()> {
    let d = dir(root);
    if d.exists() {
        return Ok(());
    }
    starter::write(&d)
}

/// A top-down picture of `ground` as a PNG, `px` pixels a metre: floor light by height, rock dark, chasm black.
pub fn preview(ground: &Block, roof: Option<f32>, px: usize) -> Result<Vec<u8>> {
    let n = ground.width;
    let side_m = (n - 1) as f64 * SPACING;
    let w = (side_m * px as f64).round() as usize;
    let floors: Vec<f32> = ground.heights.iter().copied().filter(|h| roof.is_none_or(|r| *h < r - VOID_BELOW)).collect();
    let (lo, hi) = floors.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), h| (a.min(*h), b.max(*h)));
    let span = (hi - lo).max(1.0);
    let mut rgba = vec![0u8; w * w * 4];
    for py in 0..w {
        for pxl in 0..w {
            let i = ((pxl as f64 + 0.5) / px as f64 / SPACING).round().min((n - 1) as f64) as usize;
            let j = ((side_m - (py as f64 + 0.5) / px as f64) / SPACING).round().clamp(0.0, (n - 1) as f64) as usize;
            let k = j * n + i;
            let h = ground.heights[k];
            let chasm = ground.chasm.as_ref().is_some_and(|c| c[k] == 1);
            let rgb = if chasm {
                [0, 0, 0]
            } else if roof.is_some_and(|r| h >= r - VOID_BELOW) {
                [58, 52, 48]
            } else {
                let t = ((h - lo) / span).clamp(0.0, 1.0);
                let v = (150.0 + 90.0 * t) as u8;
                [v, (f32::from(v) * 0.92) as u8, (f32::from(v) * 0.8) as u8]
            };
            let o = (py * w + pxl) * 4;
            rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w as u32, w as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(&rgba)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(level: i32) -> Option<Socket> {
        Some(Socket { level, width: Width::Passage })
    }

    fn sample() -> Sockets {
        Sockets {
            n: vec![s(0), None, None, s(1)],
            e: vec![None, s(2), None, None],
            s: vec![None, None, Some(Socket { level: 0, width: Width::Wide }), None],
            w: vec![s(-1), None, None, None],
        }
    }

    #[test]
    fn four_turns_and_two_mirrors_are_the_same_sockets() {
        let a = sample();
        assert_eq!(a.turned().turned().turned().turned(), a);
        assert_eq!(a.mirrored().mirrored(), a);
        assert_ne!(a.turned(), a);
        assert_ne!(a.mirrored(), a);
        for turn in 0..4 {
            for mirror in [false, true] {
                let t = Transform { turn, mirror };
                // The ground turned and read again has the sockets turned.
                assert_eq!(a.under(t).turned().turned().turned().turned(), a.under(t));
            }
        }
    }

    /// A 2 by 2 tile cave: rock at 6, floor dug where `open` says.
    fn ground(size: usize, open: impl Fn(f64, f64) -> Option<f32>) -> Block {
        let n = size * TILE_SAMPLES + 1;
        let mut heights = vec![6.0; n * n];
        for j in 0..n {
            for i in 0..n {
                if let Some(h) = open(i as f64 * SPACING, j as f64 * SPACING) {
                    heights[j * n + i] = h;
                }
            }
        }
        Block::new(n, n, heights, vec![0; n * n], None).unwrap()
    }

    #[test]
    fn the_reader_finds_passages_at_tile_edges() {
        // A passage 6 m wide from the west at y = 15 (tile 1's middle) to the north at x = 5, floor at 10 m (base 10),
        // the north end 5 m higher; and one 2 m wide to the south at x = 15 (too narrow: closed).
        let g = ground(2, |x, y| {
            if (y - 15.0).abs() < 3.0 && x < 8.0 {
                Some(10.0)
            } else if (x - 5.0).abs() < 3.0 && y > 12.0 {
                Some(if y > 17.0 { 15.0 } else { 10.0 })
            } else if (x - 15.0).abs() < 1.0 && y < 10.0 {
                Some(10.0)
            } else {
                None
            }
        });
        // Under a roof at 26 the rock at 6 is floor too: every socket is open.
        assert!(read_sockets(&g, 2, Some(26.0), None).0.n.iter().all(Option::is_some));
        let g = ground(2, |x, y| {
            if (y - 15.0).abs() < 3.0 && x < 8.0 {
                Some(-10.0)
            } else if (x - 5.0).abs() < 3.0 && y > 12.0 {
                Some(if y > 17.0 { -5.0 } else { -10.0 })
            } else if (x - 15.0).abs() < 1.0 && y < 10.0 {
                Some(-10.0)
            } else {
                None
            }
        });
        let (sockets, base) = read_sockets(&g, 2, Some(6.0), None);
        assert_eq!(base, -10.0);
        assert_eq!(sockets.w, vec![None, s(0)]);
        assert_eq!(sockets.n, vec![s(1), None]);
        assert_eq!(sockets.s, vec![None, None], "a 2 m slot is closed");
        assert_eq!(sockets.e, vec![None, None]);
        // Floor across a whole tile edge is wide.
        let g = ground(2, |_, y| (y <= 10.0).then_some(0.0));
        let (sockets, _) = read_sockets(&g, 2, Some(6.0), None);
        assert_eq!(sockets.s, vec![Some(Socket { level: 0, width: Width::Wide }); 2]);
        assert_eq!(sockets.w[0], Some(Socket { level: 0, width: Width::Wide }));
        assert_eq!(sockets.w[1], None);
    }

    #[test]
    fn the_ground_turned_reads_the_sockets_turned() {
        let g = ground(3, |x, y| {
            ((x > 10.0 && x < 20.0 && y > 10.0 && y < 20.0)
                || ((y - 15.0).abs() < 3.5 && x < 15.0)
                || ((x - 25.0).abs() < 3.5 && y > 15.0)
                || (y > 14.0 && y < 20.0 && x > 14.0))
                .then_some(if x > 25.0 { 5.0 } else { 0.0 })
        });
        let (read, _) = read_sockets(&g, 3, Some(16.0), None);
        for turn in 0..4 {
            for mirror in [false, true] {
                let t = Transform { turn, mirror };
                let moved = transform_block(&g, t);
                assert_eq!(read_sockets(&moved, 3, Some(16.0), None).0, read.under(t), "{t:?}");
            }
        }
        let back = transform_block(
            &transform_block(
                &transform_block(&transform_block(&g, Transform { turn: 1, mirror: false }), Transform { turn: 1, mirror: false }),
                Transform { turn: 1, mirror: false },
            ),
            Transform { turn: 1, mirror: false },
        );
        assert_eq!(back, g);
        let m = Transform { turn: 0, mirror: true };
        assert_eq!(transform_block(&transform_block(&g, m), m), g);
    }

    #[test]
    fn points_and_bearings_turn_with_the_grid() {
        for turn in 0..4 {
            for mirror in [false, true] {
                let t = Transform { turn, mirror };
                // Sample (i, j) of a 65 grid sits at the same place as its point.
                let (i, j) = t.cell(3, 10, 65);
                let (x, y) = t.point(3.0 * SPACING, 10.0 * SPACING, 64.0 * SPACING);
                assert!((x - i as f64 * SPACING).abs() < 1e-9 && (y - j as f64 * SPACING).abs() < 1e-9, "{t:?}");
                // A bearing points the way the turned grid does.
                let b = t.bearing(0.0);
                let (ex, ey) = t.point(1.0, 0.0, 0.0);
                let (ox, oy) = t.point(0.0, 0.0, 0.0);
                let want = (ey - oy).atan2(ex - ox).to_degrees().rem_euclid(360.0);
                assert!((b - want).abs() < 1e-9, "{t:?}: {b} against {want}");
            }
        }
    }

    #[test]
    fn a_set_round_trips_through_its_files() {
        let root = std::env::temp_dir().join(format!("ls-geo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let n = 2 * TILE_SAMPLES + 1;
        let block = ground(2, |x, y| ((y - 15.0).abs() < 3.0 || x > 30.0).then_some(0.0));
        let mut rest = Map::new();
        rest.insert("palette".into(), serde_json::json!(["rockCave"]));
        let save = |id: &str, b: Block| Save {
            id: id.into(),
            name: "Hall".into(),
            size: None,
            kind: "underground".into(),
            roof: 6.0,
            rock: None,
            clearance: None,
            ground: b,
            base: None,
            weight: Some(2.0),
            no_mirror: None,
            r#override: Some(Override { n: vec![Some(Fix::Closed(Closed::Closed)), None], ..Override::default() }),
            rest: rest.clone(),
        };
        let g = super::save(&root, "halls", save("hall", block.clone())).unwrap();
        assert_eq!(g.sockets.w, vec![None, s(0)]);
        let set = load(&root, "halls").unwrap();
        assert_eq!(set.size, 2);
        assert_eq!(set.get("hall"), Some(&g));
        assert_eq!(super::ground(&root, "halls", &set, "hall").unwrap(), block);
        assert_eq!(set.get("hall").unwrap().rest["palette"], serde_json::json!(["rockCave"]));
        assert!(super::save(&root, "halls", save("big", Block::flat(n + 16, n + 16, 0.0))).is_err(), "another size");
        delete(&root, "halls", "hall").unwrap();
        assert!(load(&root, "halls").unwrap_err().downcast_ref::<Missing>().is_some());
        let _ = std::fs::remove_dir_all(&root);
    }
}
