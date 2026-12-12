// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The layout generator (docs/DESIGN-geomorphs.md, "The generator"): from a set and a seed, a grid of slots each filled with
//! one geomorph, turned and perhaps mirrored. Two stages, both from the seed alone, so the same seed and settings give the
//! same layout:
//!
//! 1. **The plan**: which neighbouring slots connect. A random spanning tree grown from the entrance reaches every slot;
//!    `loops` adds links that aren't in the tree; `dead_ends: prune` gives every dead end but the entrance and the exit one
//!    more link. Each slot gets a floor level, one step up or down from the slot it was reached from at most, within
//!    `levels`. The entrance and the exit open off the layout's edge; every other outer side is closed.
//! 2. **The fill**: each slot takes a geomorph, turn and mirror whose sides are open exactly where the plan links them and whose
//!    sockets fit its neighbours' socket for socket ([`super::fits`]). A constraint search: the slot with the fewest choices
//!    left goes first, a choice is drawn by weight, and a dead end backs up.
//!
//! A set that can't make a link fails naming it ([`Unmet`]), never with a half-filled layout.

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::{Dir, Set, Sockets, Transform, fits};

/// The most slots a side (an area of 32 tiles holds 32 one-tile geomorphs).
pub const MAX_SLOTS: usize = 32;
/// Steps of the fill before it gives up: a set that fits takes a few hundred on 64 slots.
const MAX_STEPS: usize = 200_000;

/// A place on the layout's edge: its side and the slot along it (`n`, `s` from the west, `e`, `w` from the south).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub side: SideName,
    pub index: usize,
}

/// A side, as JSON names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SideName {
    #[serde(rename = "n")]
    N,
    #[serde(rename = "e")]
    E,
    #[serde(rename = "s")]
    S,
    #[serde(rename = "w")]
    W,
}

impl SideName {
    pub fn dir(self) -> Dir {
        match self {
            SideName::N => Dir::N,
            SideName::E => Dir::E,
            SideName::S => Dir::S,
            SideName::W => Dir::W,
        }
    }

    pub fn of(d: Dir) -> SideName {
        match d {
            Dir::N => SideName::N,
            Dir::E => SideName::E,
            Dir::S => SideName::S,
            Dir::W => SideName::W,
        }
    }
}

/// How many links the plan adds beyond its tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loops {
    #[default]
    None,
    Few,
    Many,
}

/// What the plan does with slots that have one link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeadEnds {
    #[default]
    Keep,
    Prune,
}

/// A slot the builder keeps through a reroll.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Locked {
    pub x: usize,
    pub y: usize,
    pub id: String,
    #[serde(default)]
    pub turn: u8,
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub level: i32,
}

/// What the builder asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Slots west to east and south to north.
    pub slots: [usize; 2],
    #[serde(default)]
    pub entrance: Option<Edge>,
    #[serde(default)]
    pub exit: Option<Edge>,
    #[serde(default)]
    pub loops: Loops,
    #[serde(default)]
    pub dead_ends: DeadEnds,
    #[serde(default)]
    pub seed: u64,
    /// The lowest and highest floor level, in 5 m steps.
    #[serde(default)]
    pub levels: [i32; 2],
    #[serde(default)]
    pub locked: Vec<Locked>,
    /// A second seed for the fill alone: the plan comes from `seed`, the fill from this (rerolling slots keeps the plan).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_seed: Option<u64>,
}

/// One filled slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub x: usize,
    pub y: usize,
    pub id: String,
    pub turn: u8,
    pub mirror: bool,
    /// Its floor in 5 m steps: stamp its heights at `h - base + level * 5`.
    pub level: i32,
}

/// Where the entrance or exit is: its slot and the side it opens off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    pub x: usize,
    pub y: usize,
    pub side: SideName,
}

/// A generated layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub set: String,
    /// Tiles a side of each slot.
    pub size: usize,
    pub seed: u64,
    pub settings: Settings,
    pub entrance: Opening,
    pub exit: Opening,
    /// Row by row from the south-west.
    pub slots: Vec<Slot>,
    /// The plan's links: each slot linked to its neighbour on side `n` or `e`.
    pub links: Vec<(usize, usize, SideName)>,
}

/// A link (or the entrance or exit's opening) no geomorph of the set can make: slot `a`'s side `side`, to slot `b` (None:
/// off the layout's edge).
#[derive(Debug)]
pub struct Unmet {
    pub a: (usize, usize),
    pub b: Option<(usize, usize)>,
    pub side: Dir,
    pub why: String,
}

impl std::fmt::Display for Unmet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

impl std::error::Error for Unmet {}

/// SplitMix64: a small generator whose output is fixed by its seed on every platform and version.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The plan: links, levels, entrance and exit.
#[derive(Debug)]
struct Plan {
    w: usize,
    h: usize,
    /// For slot k, whether it links on each side (N, E, S, W).
    open: Vec<[bool; 4]>,
    level: Vec<i32>,
    entrance: Opening,
    exit: Opening,
}

fn side_index(d: Dir) -> usize {
    match d {
        Dir::N => 0,
        Dir::E => 1,
        Dir::S => 2,
        Dir::W => 3,
    }
}

impl Plan {
    fn neighbour(&self, x: usize, y: usize, d: Dir) -> Option<(usize, usize)> {
        let (dx, dy) = d.step();
        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
        (nx >= 0 && ny >= 0 && (nx as usize) < self.w && (ny as usize) < self.h).then_some((nx as usize, ny as usize))
    }

    fn link(&mut self, x: usize, y: usize, d: Dir) {
        if let Some((nx, ny)) = self.neighbour(x, y, d) {
            self.open[y * self.w + x][side_index(d)] = true;
            self.open[ny * self.w + nx][side_index(d.opposite())] = true;
        }
    }

    fn links(&self, k: usize) -> usize {
        let (x, y) = (k % self.w, k / self.w);
        Dir::ALL.iter().filter(|&&d| self.open[k][side_index(d)] && self.neighbour(x, y, d).is_some()).count()
    }
}

/// Edge `e` of a `w` by `h` layout as a slot and side, checked.
fn edge_slot(e: Edge, w: usize, h: usize, what: &str) -> Result<Opening> {
    let d = e.side.dir();
    let along = if matches!(d, Dir::N | Dir::S) { w } else { h };
    ensure!(e.index < along, "the {what} is slot {} along side {}, which has {along}", e.index, d.key());
    let (x, y) = match d {
        Dir::N => (e.index, h - 1),
        Dir::S => (e.index, 0),
        Dir::E => (w - 1, e.index),
        Dir::W => (0, e.index),
    };
    Ok(Opening { x, y, side: e.side })
}

/// A random place on the layout's edge.
fn random_edge(rng: &mut Rng, w: usize, h: usize) -> Edge {
    let d = Dir::ALL[rng.below(4)];
    let along = if matches!(d, Dir::N | Dir::S) { w } else { h };
    Edge { side: SideName::of(d), index: rng.below(along) }
}

/// A locked slot as the plan sees it: its sockets as placed and its level.
struct Fixed {
    k: usize,
    sockets: Sockets,
    level: i32,
}

/// The two slots of the link from slot `k` on side `d`, lower first.
fn pair(w: usize, k: usize, d: Dir) -> (usize, usize) {
    let (dx, dy) = d.step();
    let m = ((k / w) as i64 + dy) as usize * w + ((k % w) as i64 + dx) as usize;
    (k.min(m), k.max(m))
}

fn plan(s: &Settings, locked: &[Fixed], rng: &mut Rng) -> Result<Plan> {
    let [w, h] = s.slots;
    ensure!((1..=MAX_SLOTS).contains(&w) && (1..=MAX_SLOTS).contains(&h), "a layout is 1 to {MAX_SLOTS} slots each way, not {w} by {h}");
    ensure!(s.levels[0] <= s.levels[1], "levels {:?}: the lowest first", s.levels);
    let n = w * h;
    // Links a locked slot decides: open where its sockets are, closed where they aren't; two locked neighbours must agree.
    // A locked slot open off the layout's edge is the entrance or the exit there.
    let mut fixed: std::collections::BTreeMap<(usize, usize), bool> = std::collections::BTreeMap::new();
    let mut outer: Vec<Edge> = Vec::new();
    let mut lifted = vec![None; n];
    for f in locked {
        let (x, y) = (f.k % w, f.k / w);
        lifted[f.k] = Some(f.level);
        for d in Dir::ALL {
            let open = f.sockets.open(d);
            let (dx, dy) = d.step();
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                if open {
                    let index = if matches!(d, Dir::N | Dir::S) { x } else { y };
                    outer.push(Edge { side: SideName::of(d), index });
                }
                continue;
            }
            let key = pair(w, f.k, d);
            if fixed.insert(key, open).is_some_and(|was| was != open) {
                bail!(Unmet {
                    a: (x, y),
                    b: Some((nx as usize, ny as usize)),
                    side: d,
                    why: format!("the locked slots ({x}, {y}) and ({nx}, {ny}) don't agree whether they connect: unlock one"),
                });
            }
        }
    }
    let entrance = match s.entrance.or_else(|| outer.first().copied()) {
        Some(e) => e,
        None => random_edge(rng, w, h),
    };
    let entrance = edge_slot(entrance, w, h, "entrance")?;
    let mut p = Plan { w, h, open: vec![[false; 4]; n], level: vec![0; n], entrance, exit: entrance };
    // The tree: grown from the entrance, each step from a random slot already reached to a random neighbour not yet.
    let start = entrance.y * w + entrance.x;
    let mut reached = vec![false; n];
    let mut depth = vec![0usize; n];
    reached[start] = true;
    p.level[start] = lifted[start].unwrap_or(s.levels[0].max(0).min(s.levels[1]));
    let mut frontier = vec![start];
    let mut tree: BTreeSet<(usize, usize)> = BTreeSet::new();
    while !frontier.is_empty() {
        let pick = rng.below(frontier.len());
        let k = frontier[pick];
        let (x, y) = (k % w, k / w);
        let free: Vec<Dir> = Dir::ALL
            .into_iter()
            .filter(|&d| p.neighbour(x, y, d).is_some_and(|(nx, ny)| !reached[ny * w + nx]) && fixed.get(&pair(w, k, d)) != Some(&false))
            .collect();
        if free.is_empty() {
            frontier.swap_remove(pick);
            continue;
        }
        let d = free[rng.below(free.len())];
        let (nx, ny) = p.neighbour(x, y, d).unwrap_or((x, y));
        let m = ny * w + nx;
        reached[m] = true;
        depth[m] = depth[k] + 1;
        let step = if s.levels[0] == s.levels[1] { 0 } else { [0, 0, 1, -1][rng.below(4)] };
        p.level[m] = lifted[m].unwrap_or((p.level[k] + step).clamp(s.levels[0], s.levels[1]));
        p.link(x, y, d);
        tree.insert((k.min(m), k.max(m)));
        frontier.push(m);
    }
    if let Some(k) = (0..n).find(|&k| !reached[k]) {
        bail!(Unmet {
            a: (k % w, k / w),
            b: None,
            side: Dir::N,
            why: format!("the locked slots wall slot ({}, {}) off from the entrance: unlock one beside it", k % w, k / w),
        });
    }
    for (&(a, b), &open) in &fixed {
        if open {
            let d = if b == a + 1 { Dir::E } else { Dir::N };
            p.link(a % w, a / w, d);
        }
    }
    // Loops: links between neighbours the tree left apart (and no locked slot decides).
    let extra = match s.loops {
        Loops::None => 0,
        Loops::Few => n.div_ceil(10),
        Loops::Many => n.div_ceil(4),
    };
    let mut spare: Vec<(usize, Dir)> = Vec::new();
    for k in 0..n {
        for d in [Dir::N, Dir::E] {
            if let Some((nx, ny)) = p.neighbour(k % w, k / w, d) {
                let m = ny * w + nx;
                if !tree.contains(&(k.min(m), k.max(m))) && !fixed.contains_key(&(k.min(m), k.max(m))) {
                    spare.push((k, d));
                }
            }
        }
    }
    for _ in 0..extra.min(spare.len()) {
        let (k, d) = spare.swap_remove(rng.below(spare.len()));
        p.link(k % w, k / w, d);
    }
    // The exit: as asked, or the slot on the edge farthest along the tree from the entrance, opening off its edge.
    let outer_exit = outer.iter().copied().find(|e| edge_slot(*e, w, h, "exit").is_ok_and(|o| o != entrance));
    p.exit = match s.exit.or(outer_exit) {
        Some(e) => edge_slot(e, w, h, "exit")?,
        None => {
            let on_edge = |k: usize| {
                let (x, y) = (k % w, k / w);
                Dir::ALL.into_iter().find(|&d| p.neighbour(x, y, d).is_none() && !(k == start && d == entrance.side.dir()))
            };
            let far = (0..n)
                .filter(|&k| k != start || n == 1)
                .filter_map(|k| on_edge(k).map(|d| (depth[k], k, d)))
                .max_by_key(|t| (t.0, std::cmp::Reverse(t.1)));
            match far {
                Some((_, k, d)) => Opening { x: k % w, y: k / w, side: SideName::of(d) },
                None => entrance,
            }
        }
    };
    let exit_k = p.exit.y * w + p.exit.x;
    if s.dead_ends == DeadEnds::Prune {
        for k in 0..n {
            if k == start || k == exit_k || p.links(k) != 1 || n == 1 {
                continue;
            }
            let (x, y) = (k % w, k / w);
            let more: Vec<Dir> = Dir::ALL
                .into_iter()
                .filter(|&d| p.neighbour(x, y, d).is_some() && !p.open[k][side_index(d)] && !fixed.contains_key(&pair(w, k, d)))
                .collect();
            if !more.is_empty() {
                p.link(x, y, more[rng.below(more.len())]);
            }
        }
    }
    for o in [p.entrance, p.exit] {
        p.open[o.y * w + o.x][side_index(o.side.dir())] = true;
    }
    Ok(p)
}

/// One way to fill a slot: a geomorph, its turn and mirror, and its sockets so placed.
#[derive(Clone, Debug)]
struct Choice {
    geomorph: usize,
    t: Transform,
    sockets: Sockets,
    weight: f64,
}

/// Every geomorph of `set` under every turn and mirror it allows, each distinct set of sockets once a geomorph.
fn choices(set: &Set) -> Vec<Choice> {
    let mut out = Vec::new();
    for (gi, g) in set.geomorphs.iter().enumerate() {
        if g.weight <= 0.0 {
            continue;
        }
        let base = g.effective();
        let mut seen = BTreeSet::new();
        for mirror in [false, true] {
            if mirror && g.no_mirror {
                continue;
            }
            for turn in 0..4 {
                let t = Transform { turn, mirror };
                let sockets = base.under(t);
                let key = serde_json::to_string(&sockets).unwrap_or_default();
                if seen.insert(key) {
                    out.push(Choice { geomorph: gi, t, sockets, weight: g.weight });
                }
            }
        }
    }
    out
}

/// Fills the plan: each slot's choice, or the link no choice makes.
fn fill(set: &Set, p: &Plan, locked: &[Locked], rng: &mut Rng) -> Result<Vec<usize>> {
    let all = choices(set);
    let n = p.w * p.h;
    // Each slot's choices that open exactly its linked sides (the sockets' levels are checked against neighbours).
    let mut domain: Vec<Vec<usize>> = Vec::with_capacity(n);
    for k in 0..n {
        let want = p.open[k];
        let mut d: Vec<usize> =
            (0..all.len()).filter(|&c| Dir::ALL.iter().all(|&s| all[c].sockets.open(s) == want[side_index(s)])).collect();
        let (x, y) = (k % p.w, k / p.w);
        if let Some(l) = locked.iter().find(|l| (l.x, l.y) == (x, y)) {
            let gi = set.geomorphs.iter().position(|g| g.id == l.id);
            let Some(gi) = gi else { bail!("slot ({x}, {y}) is locked to {}, which set {} hasn't got", l.id, set.name) };
            let t = Transform { turn: l.turn % 4, mirror: l.mirror };
            let sockets = set.geomorphs[gi].effective().under(t);
            d.retain(|&c| all[c].geomorph == gi && all[c].sockets == sockets);
            if d.is_empty() {
                bail!(Unmet {
                    a: (x, y),
                    b: None,
                    side: Dir::N,
                    why: format!("slot ({x}, {y}) is locked to {} as placed, which doesn't open the sides the plan links there", l.id),
                });
            }
        }
        if d.is_empty() {
            let sides: Vec<&str> = Dir::ALL.iter().filter(|&&s| want[side_index(s)]).map(|s| s.key()).collect();
            let side = Dir::ALL.into_iter().find(|&s| want[side_index(s)]).unwrap_or(Dir::N);
            bail!(Unmet {
                a: (x, y),
                b: p.neighbour(x, y, side),
                side,
                why: format!(
                    "no geomorph of set {} opens exactly side{} {} (slot ({x}, {y})): add one, or allow its turns and mirrors",
                    set.name,
                    if sides.len() == 1 { "" } else { "s" },
                    if sides.is_empty() { "none".to_string() } else { sides.join(", ") }
                ),
            });
        }
        domain.push(d);
    }
    // Pairs no two choices can make: named before searching.
    for k in 0..n {
        let (x, y) = (k % p.w, k / p.w);
        for d in [Dir::N, Dir::E] {
            let Some((nx, ny)) = p.neighbour(x, y, d) else { continue };
            let m = ny * p.w + nx;
            let ok = domain[k].iter().any(|&a| {
                domain[m].iter().any(|&b| fits(all[a].sockets.side(d), p.level[k], all[b].sockets.side(d.opposite()), p.level[m]))
            });
            if !ok {
                let linked = p.open[k][side_index(d)];
                bail!(Unmet {
                    a: (x, y),
                    b: Some((nx, ny)),
                    side: d,
                    why: format!(
                        "no two geomorphs of set {} fit between slot ({x}, {y}) and slot ({nx}, {ny}){}: {}",
                        set.name,
                        if linked { format!(", linked at levels {} and {}", p.level[k], p.level[m]) } else { String::new() },
                        if linked && p.level[k] != p.level[m] {
                            "the set has no geomorph whose sockets rise or fall a level there".to_string()
                        } else {
                            "their sockets don't line up on any turn or mirror".to_string()
                        }
                    ),
                });
            }
        }
    }
    // The search: the slot with the fewest choices that fit what is placed goes next; its choices in a weighted random
    // order; back up when one has none left.
    let mut placed: Vec<Option<usize>> = vec![None; n];
    let fits_here = |k: usize, c: usize, placed: &[Option<usize>]| {
        let (x, y) = (k % p.w, k / p.w);
        Dir::ALL.iter().all(|&d| match p.neighbour(x, y, d) {
            None => true,
            Some((nx, ny)) => {
                let m = ny * p.w + nx;
                placed[m].is_none_or(|o| fits(all[c].sockets.side(d), p.level[k], all[o].sockets.side(d.opposite()), p.level[m]))
            }
        })
    };
    // Each step of the stack: the slot, and its choices still to try.
    let mut stack: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut steps = 0;
    loop {
        steps += 1;
        if steps > MAX_STEPS {
            bail!(Unmet {
                a: (0, 0),
                b: None,
                side: Dir::N,
                why: format!("set {} found no fill in {MAX_STEPS} steps: its geomorphs' sockets rarely line up", set.name),
            });
        }
        // The open slot with the fewest choices left.
        let next =
            (0..n).filter(|&k| placed[k].is_none()).map(|k| (domain[k].iter().filter(|&&c| fits_here(k, c, &placed)).count(), k)).min();
        let Some((_, k)) = next else { break };
        let mut options: Vec<usize> = domain[k].iter().copied().filter(|&c| fits_here(k, c, &placed)).collect();
        // A weighted shuffle: each option keyed by u^(1/weight), largest first (Efraimidis and Spirakis).
        let mut keyed: Vec<(f64, usize)> = options.drain(..).map(|c| (rng.unit().powf(1.0 / all[c].weight), c)).collect();
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        options = keyed.into_iter().map(|(_, c)| c).collect();
        // Take the last (the largest key); an empty list backs up.
        let mut slot = k;
        loop {
            match options.pop() {
                Some(c) => {
                    placed[slot] = Some(c);
                    stack.push((slot, options));
                    break;
                }
                None => {
                    let Some((back, rest)) = stack.pop() else {
                        let (x, y) = (slot % p.w, slot / p.w);
                        bail!(Unmet {
                            a: (x, y),
                            b: None,
                            side: Dir::N,
                            why: format!("set {} can't fill slot ({x}, {y}) to fit all its neighbours", set.name),
                        });
                    };
                    placed[back] = None;
                    slot = back;
                    options = rest;
                }
            }
        }
    }
    Ok(placed.into_iter().map(|c| c.unwrap_or(0)).collect())
}

/// The layout of `set` (kept in folder `folder`) for settings `s`.
pub fn generate(folder: &str, set: &Set, s: &Settings) -> Result<Layout> {
    ensure!(!set.geomorphs.is_empty(), "set {folder} has no geomorphs");
    let mut rng = Rng(s.seed ^ 0x6765_6f6d_6f72_7068);
    let [w, h] = s.slots;
    let mut locked = Vec::new();
    for l in &s.locked {
        ensure!(l.x < w && l.y < h, "locked slot ({}, {}) is off a {w} by {h} layout", l.x, l.y);
        let g = set.get(&l.id).with_context(|| format!("slot ({}, {}) is locked to {}, which set {folder} hasn't got", l.x, l.y, l.id))?;
        let sockets = g.effective().under(Transform { turn: l.turn % 4, mirror: l.mirror });
        locked.push(Fixed { k: l.y * w + l.x, sockets, level: l.level });
    }
    let p = plan(s, &locked, &mut rng)?;
    if let Some(f) = s.fill_seed {
        rng = Rng(f ^ 0x6669_6c6c_7365_6564);
    }
    let chosen = fill(set, &p, &s.locked, &mut rng)?;
    let all = choices(set);
    let slots = chosen
        .iter()
        .enumerate()
        .map(|(k, &c)| {
            let (x, y) = (k % p.w, k / p.w);
            // A locked slot keeps its own turn and mirror (another placing with the same sockets is the same fit).
            let t = s.locked.iter().find(|l| (l.x, l.y) == (x, y)).map_or(all[c].t, |l| Transform { turn: l.turn % 4, mirror: l.mirror });
            Slot { x, y, id: set.geomorphs[all[c].geomorph].id.clone(), turn: t.turn, mirror: t.mirror, level: p.level[k] }
        })
        .collect();
    let mut links = Vec::new();
    for k in 0..p.w * p.h {
        for d in [Dir::N, Dir::E] {
            if p.open[k][side_index(d)] && p.neighbour(k % p.w, k / p.w, d).is_some() {
                links.push((k % p.w, k / p.w, SideName::of(d)));
            }
        }
    }
    Ok(Layout {
        set: folder.to_string(),
        size: set.size,
        seed: s.seed,
        settings: s.clone(),
        entrance: p.entrance,
        exit: p.exit,
        slots,
        links,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Socket, Width, starter};
    use super::*;

    fn settings(w: usize, h: usize, seed: u64) -> Settings {
        Settings {
            slots: [w, h],
            entrance: None,
            exit: None,
            loops: Loops::None,
            dead_ends: DeadEnds::Keep,
            seed,
            levels: [0, 0],
            locked: Vec::new(),
            fill_seed: None,
        }
    }

    fn edge_of(o: Opening) -> Edge {
        Edge { side: o.side, index: if matches!(o.side, SideName::N | SideName::S) { o.x } else { o.y } }
    }

    fn lock(s: &Slot) -> Locked {
        Locked { x: s.x, y: s.y, id: s.id.clone(), turn: s.turn, mirror: s.mirror, level: s.level }
    }

    #[test]
    fn rerolling_one_slot_keeps_the_plan_and_every_other_slot() {
        let (set, _) = starter::make();
        let mut choice = 0;
        for seed in 0..10 {
            let mut s = settings(3, 3, seed);
            s.loops = Loops::Few;
            let first = generate("caves", &set, &s).unwrap();
            for free in [4, 0, 8] {
                let mut r = s.clone();
                r.entrance = Some(edge_of(first.entrance));
                r.exit = Some(edge_of(first.exit));
                r.locked = first.slots.iter().enumerate().filter(|(k, _)| *k != free).map(|(_, x)| lock(x)).collect();
                let mut seen = BTreeSet::new();
                for fill in 0..12 {
                    r.fill_seed = Some(fill);
                    let again = generate("caves", &set, &r).unwrap_or_else(|e| panic!("seed {seed} slot {free} fill {fill}: {e:#}"));
                    assert_eq!(again.links, first.links, "the plan is kept");
                    for (k, (a, b)) in first.slots.iter().zip(&again.slots).enumerate() {
                        if k != free {
                            assert_eq!(a, b, "seed {seed}: locked slot {k} kept");
                        }
                    }
                    assert!(all_reached(&set, &again));
                    seen.insert((again.slots[free].id.clone(), again.slots[free].turn, again.slots[free].mirror));
                }
                assert_eq!(generate("caves", &set, &r).unwrap(), generate("caves", &set, &r).unwrap(), "deterministic");
                choice += usize::from(seen.len() > 1);
            }
        }
        // The starter set's second variants give a reroll another fit in most slots.
        assert!(choice >= 20, "{choice} of 30 rerolls found another fit");
    }

    #[test]
    fn rerolling_all_with_some_slots_locked_keeps_them() {
        let (set, _) = starter::make();
        for seed in 0..10 {
            let first = generate("caves", &set, &settings(4, 4, seed)).unwrap();
            let mut r = settings(4, 4, 1000 + seed);
            r.entrance = Some(edge_of(first.entrance));
            r.exit = Some(edge_of(first.exit));
            r.locked = [1, 6, 9].iter().map(|&k| lock(&first.slots[k])).collect();
            for reroll in 0..5 {
                r.seed = 1000 + seed * 10 + reroll;
                let l = generate("caves", &set, &r).unwrap_or_else(|e| panic!("seed {} with locks: {e:#}", r.seed));
                for k in [1, 6, 9] {
                    assert_eq!(l.slots[k], first.slots[k], "seed {}: slot {k} kept", r.seed);
                }
                assert!(all_reached(&set, &l), "seed {}", r.seed);
            }
        }
        // Locks without the entrance given: a locked slot open off the edge becomes it.
        let first = generate("caves", &set, &settings(3, 3, 3)).unwrap();
        let e = first.entrance;
        let mut r = settings(3, 3, 77);
        r.locked = vec![lock(&first.slots[e.y * 3 + e.x])];
        let l = generate("caves", &set, &r).unwrap();
        assert_eq!((l.entrance.x, l.entrance.y, l.entrance.side), (e.x, e.y, e.side));
    }

    /// Every slot of `l` reached from the entrance through linked sides whose sockets fit.
    fn all_reached(set: &Set, l: &Layout) -> bool {
        let [w, h] = l.settings.slots;
        let sockets: Vec<Sockets> =
            l.slots.iter().map(|s| set.get(&s.id).unwrap().effective().under(Transform { turn: s.turn, mirror: s.mirror })).collect();
        let mut seen = vec![false; w * h];
        let mut todo = vec![l.entrance.y * w + l.entrance.x];
        seen[todo[0]] = true;
        while let Some(k) = todo.pop() {
            let (x, y) = (k % w, k / w);
            for d in Dir::ALL {
                let (dx, dy) = d.step();
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                    continue;
                }
                let m = ny as usize * w + nx as usize;
                let open = sockets[k].open(d);
                assert!(fits(sockets[k].side(d), l.slots[k].level, sockets[m].side(d.opposite()), l.slots[m].level), "seam {k} {m}");
                if open && !seen[m] {
                    seen[m] = true;
                    todo.push(m);
                }
            }
        }
        seen.iter().all(|s| *s)
    }

    #[test]
    fn the_same_seed_gives_the_same_layout_and_every_slot_is_reached() {
        let (set, _) = starter::make();
        for (w, h) in [(3, 3), (1, 1), (5, 2), (8, 8)] {
            for seed in 0..20 {
                for (loops, dead) in [(Loops::None, DeadEnds::Keep), (Loops::Many, DeadEnds::Prune), (Loops::Few, DeadEnds::Keep)] {
                    let mut s = settings(w, h, seed);
                    s.loops = loops;
                    s.dead_ends = dead;
                    let a = generate("caves", &set, &s);
                    if w * h == 1 {
                        // One slot: the entrance and the exit open off the same side, a dead end.
                        assert!(a.is_ok(), "{a:?}");
                        continue;
                    }
                    let a = a.unwrap();
                    assert_eq!(a, generate("caves", &set, &s).unwrap(), "{w}x{h} seed {seed}");
                    assert_eq!(a.slots.len(), w * h);
                    assert!(all_reached(&set, &a), "{w}x{h} seed {seed}");
                    // The entrance and the exit open off the edge.
                    for o in [a.entrance, a.exit] {
                        let s = &a.slots[o.y * w + o.x];
                        assert!(set.get(&s.id).unwrap().effective().under(Transform { turn: s.turn, mirror: s.mirror }).open(o.side.dir()));
                    }
                }
            }
        }
        assert_ne!(generate("caves", &set, &settings(3, 3, 1)).unwrap().slots, generate("caves", &set, &settings(3, 3, 2)).unwrap().slots);
    }

    #[test]
    fn prune_leaves_no_dead_end_but_the_entrance_and_exit() {
        let (set, _) = starter::make();
        for seed in 0..20 {
            let mut s = settings(4, 4, seed);
            s.dead_ends = DeadEnds::Prune;
            let l = generate("caves", &set, &s).unwrap();
            for slot in &l.slots {
                let open = set.get(&slot.id).unwrap().effective().under(Transform { turn: slot.turn, mirror: slot.mirror });
                let n = Dir::ALL.iter().filter(|&&d| open.open(d)).count();
                let ends = [(l.entrance.x, l.entrance.y), (l.exit.x, l.exit.y)];
                assert!(n > 1 || ends.contains(&(slot.x, slot.y)), "seed {seed}: ({}, {}) is a dead end", slot.x, slot.y);
            }
        }
    }

    #[test]
    fn a_set_without_a_needed_shape_names_the_link() {
        let (mut set, _) = starter::make();
        set.geomorphs.retain(|g| !g.id.starts_with("tee") && !g.id.starts_with("cross"));
        let mut failed = None;
        for seed in 0..50 {
            let mut s = settings(4, 4, seed);
            s.loops = Loops::Many;
            if let Err(e) = generate("caves", &set, &s) {
                failed = Some(e);
                break;
            }
        }
        let e = failed.expect("some layout needs a T");
        let u = e.downcast_ref::<Unmet>().expect("an unmet link");
        assert!(u.why.contains("opens exactly sides"), "{}", u.why);
        // Levels the set can't climb name the link.
        let (set, _) = starter::make();
        let mut s = settings(3, 3, 4);
        s.levels = [-3, 0];
        let e = (0..20).find_map(|seed| generate("caves", &set, &Settings { seed, ..s.clone() }).err()).expect("a level change");
        let u = e.downcast_ref::<Unmet>().unwrap();
        assert!(u.b.is_some() && u.why.contains("rise or fall"), "{}", u.why);
    }

    #[test]
    fn a_locked_slot_is_kept_and_a_ramp_makes_levels() {
        let (mut set, _) = starter::make();
        let s0 = generate("caves", &set, &settings(3, 3, 7)).unwrap();
        let keep = s0.slots[4].clone();
        let mut s = settings(3, 3, 99);
        s.entrance = Some(s0.settings.entrance.unwrap_or(Edge {
            side: s0.entrance.side,
            index: if matches!(s0.entrance.side, SideName::N | SideName::S) { s0.entrance.x } else { s0.entrance.y },
        }));
        s.locked = vec![Locked { x: 1, y: 1, id: keep.id.clone(), turn: keep.turn, mirror: keep.mirror, level: 0 }];
        if let Ok(l) = generate("caves", &set, &s) {
            let k = &l.slots[4];
            assert_eq!(
                set.get(&k.id).unwrap().effective().under(Transform { turn: k.turn, mirror: k.mirror }),
                set.get(&keep.id).unwrap().effective().under(Transform { turn: keep.turn, mirror: keep.mirror })
            );
        }
        // A straight whose north end is a level up: with it the plan may climb.
        let mut ramp = set.get("straight").unwrap().clone();
        ramp.id = "ramp".into();
        ramp.sockets.n[1] = Some(Socket { level: 1, width: Width::Passage });
        set.geomorphs.push(ramp);
        let mut s = settings(1, 3, 0);
        s.entrance = Some(Edge { side: SideName::S, index: 0 });
        s.exit = Some(Edge { side: SideName::N, index: 0 });
        s.levels = [0, 2];
        let climbed = (0..200)
            .filter_map(|seed| generate("caves", &set, &Settings { seed, ..s.clone() }).ok())
            .find(|l| l.slots.iter().any(|x| x.level > 0));
        let l = climbed.expect("a layout that climbs");
        assert!(l.slots.iter().any(|x| x.id == "ramp"));
        assert!(all_reached(&set, &l));
    }
}
