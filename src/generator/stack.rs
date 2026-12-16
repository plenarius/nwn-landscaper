// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Stacked tiles for NWNX WalkLayers (plenarius/unified, `Plugins/WalkLayers`): a bridge's deck over lower ground, walked over and
//! under at once. The engine finds heights and plans paths in 2D, so the plugin swaps in a walkmesh of one layer by a creature's
//! height. The area places a tile with every layer (what clients draw and click on); the tileset also holds a tile for each layer,
//! never placed, each with its layer's walkmesh and its own path node; [`config`] says which, in `<area>.jui` in the hak.
//!
//! Only a tile with walkable ground well under the deck is stacked ([`Pressed`]): everywhere else the deck is pressed into the
//! ground, as where it rests on the rims, and those tiles are plain tiles with the deck in their walkmesh. The tiles not stacked
//! are worked out first ([`deck_view`]), beside each stacked tile's two layers at once, so their seams are walkable where either
//! layer's is; then each layer of the stacked tiles is fitted to them, its own side of a seam giving way where it has nothing
//! there. The floor layer is the area plan's tile. The deck layer is the ground with the deck pressed into it, so the deck and
//! the rims it rests on are one walkmesh, cut like any other tile.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use super::plan::{Walk, area_plan, plan_digest, plan_rounds_with, sim_area_of, simulate_all, walkmesh_on};
use super::{MAT_NONWALK, TILE, WALKABLE_NZ, aabb_body, num, tile_level, tile_name, tiles_x, tiles_y, transition, walk_ground};
use crate::heightmap::{self, Bridge};

/// A deck this far (m) over the ground under it is a layer of its own; nearer, it rests on the ground.
const OVER: f32 = 0.5;
/// Less room (m) than this under a deck and creatures under it would stand in it: said in the export. A tile with ground this far
/// under its deck sets its split by that ground alone.
const HEADROOM: f32 = 2.5;

/// The resource type of [`config`] in the hak, `<area>.jui`: the game has no JSON type, and nothing else opens a JUI by an area's
/// resref (the plugin's README, "Setup file").
pub(super) const CONFIG_TYPE: mg_core::ResType = mg_core::ResType::JUI;

/// The area's stacked tiles.
pub(crate) struct Layers {
    /// The stacked tiles (indices, rows from the south), in order.
    pub(crate) tiles: Vec<usize>,
    /// Each one's deck layer: walkmesh (the plan's, before surfaces) and path node.
    pub(crate) deck: Vec<(Walk, (char, u8))>,
    /// Each one's z between its layers, over its base: the floor layer below, the deck above.
    pub(crate) split: Vec<f32>,
    /// Whether the game's planner (the simulator) walks each bridge from end to end on the deck layer.
    pub(crate) crossed: Vec<bool>,
    /// Each one's placed tile's path node: joining every pair of exits either layer's joins ([`joined_node`]).
    pub(crate) placed: Vec<(char, u8)>,
}

/// The loaded area's bridges.
fn bridges() -> Vec<Bridge> {
    heightmap::current().map_or_else(Vec::new, |h| h.bridges.clone())
}

/// By tile: whether a bridge's deck is over some of it; worked out once a terrain.
pub(super) fn deck_tiles() -> Arc<Vec<bool>> {
    static CACHE: Mutex<Option<(u64, Arc<Vec<bool>>)>> = Mutex::new(None);
    let serial = heightmap::current().map_or(0, |h| h.serial);
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((s, d)) = cache.as_ref()
        && *s == serial
    {
        return d.clone();
    }
    let bridges = bridges();
    let w = tiles_x();
    let d: Arc<Vec<bool>> = Arc::new(
        (0..w * tiles_y()).map(|i| !bridges.is_empty() && points(i % w, i / w).any(|(x, y)| deck_at(&bridges, x, y).is_some())).collect(),
    );
    *cache = Some((serial, d.clone()));
    d
}

/// Whether area point (x, y) is ground straight past a deck's end, within its width and a tile of it, and less than [`HEADROOM`]
/// under that end: what a creature steps onto off the deck.
fn ahead(bridges: &[Bridge], x: f32, y: f32) -> bool {
    bridges.iter().any(|b| {
        let (along, across) = b.frame(x, y);
        let past = if along < 0.0 { Some((-along, b.z[0])) } else { (along > b.length()).then(|| (along - b.length(), b.z[1])) };
        past.is_some_and(|(by, end)| by <= TILE && across.abs() <= b.width / 2.0 && end - walk_ground(x, y) < HEADROOM)
    })
}

/// The highest deck over area point (x, y), if any.
fn deck_at(bridges: &[Bridge], x: f32, y: f32) -> Option<f32> {
    bridges.iter().filter_map(|b| b.deck_at(x, y)).reduce(f32::max)
}

/// Room (m) over the game's grass a deck needs, past its blades' height: less and they show through the deck.
const GRASS_ROOM: f32 = 0.3;
/// How far past a deck's sides and ends (m) the grass is kept off too, so blades beside it don't lean through its edge.
const GRASS_BESIDE: f32 = 0.5;

/// Whether ground at height `z` at area point (x, y) is under (or beside) a deck too low over it for the game's grass `height`
/// tall to grow there.
pub(super) fn grass_under_deck(bridges: &[Bridge], x: f32, y: f32, z: f32, height: f32) -> bool {
    bridges.iter().any(|b| {
        if !b.line.near(x, y, b.width / 2.0 + GRASS_BESIDE) {
            return false;
        }
        let (along, across) = b.frame(x, y);
        let len = b.length();
        (-GRASS_BESIDE..=len + GRASS_BESIDE).contains(&along)
            && across.abs() <= b.width / 2.0 + GRASS_BESIDE
            && b.height_along(along.clamp(0.0, len)) - z < height + GRASS_ROOM
    })
}

/// Whether a creature stands on the ground at (x, y): no steeper than the walkmesh's slope limit (a cliff under a deck's end is not).
fn level(x: f32, y: f32) -> bool {
    let s = 0.3125;
    let g = walk_ground;
    let steep = ((g(x + s, y) - g(x - s, y)).abs()).max((g(x, y + s) - g(x, y - s)).abs()) / (2.0 * s);
    steep < (1.0 - WALKABLE_NZ * WALKABLE_NZ).sqrt() / WALKABLE_NZ
}

/// Points 0.3125 m apart over tile (tx, ty) (area metres), its edges included.
fn points(tx: usize, ty: usize) -> impl Iterator<Item = (f32, f32)> {
    let step = 0.3125;
    let n = (TILE / step).round() as usize;
    let (x0, y0) = (tx as f32 * TILE, ty as f32 * TILE);
    (0..=n).flat_map(move |j| (0..=n).map(move |i| (x0 + i as f32 * step, y0 + j as f32 * step)))
}

/// Where the area's decks are layers of their own, and the ground the area plan has with the other decks pressed into it.
pub(crate) struct Pressed {
    bridges: Vec<Bridge>,
    /// By tile: stacked.
    stacked: Vec<bool>,
    /// By stacked tile: the z between its layers, over its base ([`split_of`]).
    split: Vec<f32>,
}

impl Pressed {
    /// The deck over (x, y) when it is over walkable ground more than [`OVER`] under it.
    fn over_ground(&self, x: f32, y: f32) -> Option<f32> {
        deck_at(&self.bridges, x, y).filter(|&d| d - walk_ground(x, y) > OVER && level(x, y))
    }

    /// [`Pressed::over_ground`], but not where the deck is under its tile's split: there the plugin gives the floor layer, so
    /// the deck rests on the ground in both (a ramp down to a bank lower than the ground under the deck's middle). Over the split,
    /// over any ground under it: the floor layer has that ground, not a piece of deck walled in by it.
    fn over(&self, x: f32, y: f32) -> Option<f32> {
        match self.split_at(x, y) {
            Some((s, base)) => deck_at(&self.bridges, x, y).filter(|&d| {
                let g = walk_ground(x, y);
                d - base >= s && (d - g > OVER && level(x, y) || d > g && g - base < s)
            }),
            None => self.over_ground(x, y),
        }
    }

    /// The split of the stacked tile (x, y) lies in, and that tile's base; None in a tile not stacked, or before the splits are
    /// known.
    fn split_at(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (tx, ty) = (((x / TILE) as usize).min(tiles_x() - 1), ((y / TILE) as usize).min(tiles_y() - 1));
        let i = ty * tiles_x() + tx;
        self.split.get(i).filter(|_| self.stacked[i]).map(|&s| (s, tile_level(tx, ty) as f32 * transition()))
    }

    /// Whether [`Pressed::point`] gives a deck at (x, y).
    pub(super) fn on_deck(&self, x: f32, y: f32) -> bool {
        deck_at(&self.bridges, x, y).is_some() && self.over(x, y).is_none()
    }

    /// A stacked tile's floor layer at (x, y) (height, blocked; `step` apart): a deck where it is not [`Pressed::over`] the
    /// ground, else the ground's ([`super::terrain::walk_point`]).
    pub(super) fn point(&self, x: f32, y: f32, step: f32) -> (f32, bool) {
        match deck_at(&self.bridges, x, y) {
            Some(d) if self.over(x, y).is_none() => (d, false),
            // Ground under the deck above the split: a creature there would be given the deck layer, which has the deck there.
            Some(_) if self.split_at(x, y).is_some_and(|(s, base)| walk_ground(x, y) - base >= s) => {
                (super::terrain::walk_point(x, y, step).0, true)
            }
            _ => super::terrain::walk_point(x, y, step),
        }
    }
}

/// The loaded area's decks, None without any over walkable ground; worked out once a terrain.
pub(super) fn pressed() -> Option<Arc<Pressed>> {
    static CACHE: Mutex<Option<(u64, Option<Arc<Pressed>>)>> = Mutex::new(None);
    let serial = heightmap::current().map_or(0, |h| h.serial);
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((s, p)) = cache.as_ref()
        && *s == serial
    {
        return p.clone();
    }
    let bridges = bridges();
    let p = (!bridges.is_empty()).then(|| Pressed { stacked: Vec::new(), split: Vec::new(), bridges }).and_then(|mut p| {
        let w = tiles_x();
        p.stacked = (0..w * tiles_y()).map(|i| points(i % w, i / w).any(|(x, y)| p.over_ground(x, y).is_some())).collect();
        if let Some(i) = (0..p.stacked.len()).find(|&i| p.stacked[i] && crate::keep::kept(i % w, i / w).is_some()) {
            eprintln!("  bridge: tile ({}, {}) is an original tile kept as it was: no stacked tiles", i % w, i / w);
            return None;
        }
        let split = (0..p.stacked.len()).map(|i| if p.stacked[i] { split_of(&p, i % w, i / w) } else { 0.0 }).collect();
        p.split = split;
        p.stacked.contains(&true).then(|| Arc::new(p))
    });
    *cache = Some((serial, p.clone()));
    p
}

/// The area's layers worked out together (see the module comment).
pub(super) struct DeckView {
    pressed: Arc<Pressed>,
    /// The area plan's tiles held as given: the kept ones, and the tiles not stacked as they are with both layers beside them.
    held: Vec<Option<(Walk, char, u8)>>,
    /// The deck layer: every tile's walkmesh and path node, and each stacked tile's split (by tile).
    walks: Vec<Walk>,
    nodes: Vec<(char, u8)>,
    split: Vec<f32>,
}

impl DeckView {
    /// `kept` (the area plan's tiles held as given) with the tiles not stacked as they are beside both layers.
    pub(super) fn hold(&self, kept: &mut [Option<(Walk, char, u8)>]) {
        kept.clone_from_slice(&self.held);
    }
}

/// The area's tiles not stacked, and its deck layer (see the module comment), `kept` tiles as given; None without stacked tiles.
pub(super) fn deck_view(kept: &[Option<(Walk, char, u8)>]) -> Option<DeckView> {
    let pressed = pressed()?;
    let (bridges, stacked) = (&pressed.bridges, &pressed.stacked);
    let w = tiles_x();
    let point = |x: f32, y: f32, step: f32| deck_at(bridges, x, y).map_or_else(|| super::terrain::walk_point(x, y, step), |d| (d, false));
    let on_deck = |i: usize| walkmesh_on(i % w, i / w, &point, &|x, y| deck_at(bridges, x, y).is_some());
    // First the tiles not stacked, beside each stacked tile's two layers in one (held, so only their side of a seam gives way):
    // a seam walkable on either layer stays walkable on theirs.
    let mut both = kept.to_vec();
    for i in (0..stacked.len()).filter(|&i| stacked[i] && kept[i].is_none()) {
        let floor = walkmesh_on(i % w, i / w, &|x, y, step| pressed.point(x, y, step), &|x, y| pressed.on_deck(x, y));
        both[i] = Some((placed(&floor, &on_deck(i), i % w, i / w), 'A', 0));
    }
    let mut walks: Vec<Walk> = (0..stacked.len()).map(|i| both[i].as_ref().map_or_else(|| on_deck(i), |k| k.0.clone())).collect();
    let nodes = plan_rounds_with(&mut walks, &both);
    let held: Vec<_> =
        (0..stacked.len()).map(|i| if stacked[i] { kept[i].clone() } else { Some((walks[i].clone(), nodes[i].0, nodes[i].1)) }).collect();
    // Then the deck layer of the stacked tiles, fitted to them. (Nothing walkable of the floor layer: the ground under the split
    // is shut, the canyon floor beside the deck too.)
    let split = pressed.split.clone();
    let mut walks: Vec<Walk> = (0..stacked.len())
        .map(|i| {
            // The deck where it rests on the ground stays, though under the split (a ramp down to a bank lower than the
            // ground under the deck), and the ground past its end: there the plugin gives the floor layer, which has them too,
            // and the deck layer goes on.
            let rests = |walk: &Walk, f: [u32; 3]| {
                let ([x, y, _], b) = deck_of(bridges, walk, f, i % w, i / w);
                if b.is_some() { pressed.over(x, y).is_none() } else { ahead(bridges, x, y) }
            };
            held[i].as_ref().map_or_else(|| on_deck(i).shut_below(split[i], rests), |k| k.0.clone())
        })
        .collect();
    let nodes = plan_rounds_with(&mut walks, &held);
    Some(DeckView { pressed, held, walks, nodes, split })
}

/// The deck layer of the plan last worked out, for [`layers`].
static VIEW: Mutex<Option<(Arc<(Vec<Walk>, Vec<(char, u8)>)>, Arc<DeckView>)>> = Mutex::new(None);

/// Keeps `plan`'s deck layer, for [`layers`].
pub(super) fn remember(plan: &Arc<(Vec<Walk>, Vec<(char, u8)>)>, view: Option<DeckView>) {
    *VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = view.map(|v| (plan.clone(), Arc::new(v)));
}

/// The area's stacked tiles, None without any; worked out once a plan.
pub(crate) fn layers() -> Option<Arc<Layers>> {
    type Plan = Arc<(Vec<Walk>, Vec<(char, u8)>)>;
    static CACHE: Mutex<Option<(Plan, Option<Arc<Layers>>)>> = Mutex::new(None);
    pressed()?;
    let plan = area_plan();
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((p, l)) = cache.as_ref()
        && Arc::ptr_eq(p, &plan)
    {
        return l.clone();
    }
    let view = VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().filter(|(p, _)| Arc::ptr_eq(p, &plan));
    let l = view.map(|(_, v)| Arc::new(plan_layers(&v, &plan.1)));
    *cache = Some((plan, l.clone()));
    l
}

/// [`layers`] of the deck layer given, `floor` the floor layer's path nodes (the area plan's).
fn plan_layers(v: &DeckView, floor: &[(char, u8)]) -> Layers {
    let tiles: Vec<usize> = (0..v.pressed.stacked.len()).filter(|&i| v.pressed.stacked[i]).collect();
    // From the ground 3 m beyond each end to 3 m beyond the other, as a creature on the deck layer plans it.
    let ends: Vec<_> = v.pressed.bridges.iter().map(|b| b.walk_ends(3.0)).collect();
    let routes = simulate_all(&sim_area_of(&v.walks, &v.nodes), plan_digest(&v.walks, &v.nodes), &ends, i64::MAX);
    let crossed = ends.iter().zip(&routes).map(|((_, to), r)| (r.end.0 - to.0).hypot(r.end.1 - to.1) < 1.5).collect();
    let deck = tiles.iter().map(|&i| (v.walks[i].clone(), v.nodes[i])).collect();
    let split = tiles.iter().map(|&i| v.split[i]).collect();
    let placed = tiles
        .iter()
        .map(|&i| {
            joined_node(floor[i], v.nodes[i]).unwrap_or_else(|| {
                eprintln!(
                    "  bridge: tile ({}, {}): no path node joins both layers' exits; clicks onto its deck from near by fail",
                    i % tiles_x(),
                    i / tiles_x()
                );
                floor[i]
            })
        })
        .collect();
    Layers { tiles, deck, split, crossed, placed }
}

/// The layout joining every pair of exits `a`'s or `b`'s joins, with the fewest other joins, then the fewest other exits. Clients
/// plan clicks on the placed tile's path node alone, which knows nothing of layers (the plugin's README, "Building the tiles").
pub(super) fn joined_node(a: (char, u8), b: (char, u8)) -> Option<(char, u8)> {
    use std::collections::{HashMap, HashSet};
    let layouts = crate::pathnode::layouts();
    let key = |p: crate::pathnode::Pt| ((p.0 * 100.0).round() as i32, (p.1 * 100.0).round() as i32);
    // The exits joined, as groups merged where they share one.
    let mut joined: Vec<HashSet<(i32, i32)>> = Vec::new();
    for l in layouts.iter().filter(|l| [a, b].contains(&(l.letter, l.orientation))) {
        for n in &l.nodes {
            let mut group: HashSet<_> = n.iter().map(|&p| key(p)).collect();
            let (meet, apart): (Vec<_>, Vec<_>) = joined.into_iter().partition(|g| !g.is_disjoint(&group));
            group.extend(meet.into_iter().flatten());
            joined = apart;
            joined.push(group);
        }
    }
    let need: usize = joined.iter().map(HashSet::len).sum();
    layouts
        .iter()
        .filter_map(|l| {
            let node: HashMap<_, usize> = l.nodes.iter().enumerate().flat_map(|(k, n)| n.iter().map(move |&p| (key(p), k))).collect();
            let mut used = HashSet::new();
            for g in &joined {
                let of: HashSet<_> = g.iter().map(|p| node.get(p)).collect();
                if of.len() != 1 || of.contains(&None) {
                    return None;
                }
                used.extend(of);
            }
            Some(((joined.len() - used.len(), node.len() - need), (l.letter, l.orientation)))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, n)| n)
}

/// The z between stacked tile (tx, ty)'s layers, over its base: halfway between the highest ground a creature stands on under its
/// deck and the deck's lowest over it, by the ground with room under the deck where the tile has any (a deck's end low over
/// its bank would set it over the deck's higher middle).
fn split_of(p: &Pressed, tx: usize, ty: usize) -> f32 {
    let base = tile_level(tx, ty) as f32 * transition();
    // (highest ground, lowest deck over it): with room, and without.
    let (mut roomy, mut cramped) = ((f32::MIN, f32::MAX), (f32::MIN, f32::MAX));
    for (x, y) in points(tx, ty) {
        if let Some(d) = p.over_ground(x, y) {
            let g = walk_ground(x, y);
            let r = if d - g >= HEADROOM { &mut roomy } else { &mut cramped };
            *r = (r.0.max(g), r.1.min(d));
        }
    }
    if cramped.0 > f32::MIN {
        eprintln!("  bridge over tile ({tx}, {ty}): less than {HEADROOM} m under the deck in places");
    }
    let (floor, deck) = if roomy.0 > f32::MIN { roomy } else { cramped };
    (floor + deck) / 2.0 - base
}

/// Face `f` of tile (tx, ty)'s walkmesh `w`: its middle (area x, y; z over the tile's base) and the bridge whose deck it lies on.
fn deck_of(bridges: &[Bridge], w: &Walk, f: [u32; 3], tx: usize, ty: usize) -> ([f32; 3], Option<usize>) {
    let base = tile_level(tx, ty) as f32 * transition();
    let (ox, oy) = (tx as f32 * TILE + TILE / 2.0, ty as f32 * TILE + TILE / 2.0);
    let c = f.map(|v| w.verts[v as usize]);
    let (x, y, z) =
        ((c[0][0] + c[1][0] + c[2][0]) / 3.0 + ox, (c[0][1] + c[1][1] + c[2][1]) / 3.0 + oy, (c[0][2] + c[1][2] + c[2][2]) / 3.0);
    ([x, y, z], bridges.iter().position(|b| b.deck_at(x, y).is_some_and(|d| (d - base - z).abs() < 0.25)))
}

/// Face `f` of tile (tx, ty)'s walkmesh `w`: its middle (area x, y; z over the tile's base) and whether it lies on a deck.
fn on_deck(bridges: &[Bridge], w: &Walk, f: [u32; 3], tx: usize, ty: usize) -> ([f32; 3], bool) {
    let (c, k) = deck_of(bridges, w, f, tx, ty);
    (c, k.is_some())
}

/// Tile (tx, ty)'s walkmesh with its surfaces (`surfaced` before): the walkable faces on a deck its bridge's ([`crate::bridge::surface`]).
pub(super) fn wooden(mut w: Walk, tx: usize, ty: usize) -> Walk {
    let bridges = bridges();
    if bridges.is_empty() {
        return w;
    }
    let surfaces: Vec<u32> = bridges.iter().map(crate::bridge::surface).collect();
    let on: Vec<Option<usize>> = w.faces.iter().map(|(f, _)| deck_of(&bridges, &w, *f, tx, ty).1).collect();
    for ((_, m), on) in w.faces.iter_mut().zip(on) {
        if let Some(k) = on
            && *m != MAT_NONWALK
        {
            *m = surfaces[k];
        }
    }
    w
}

/// The heights over tile (tx, ty)'s base of `w`'s walkable faces over tile point (x, y) (tile-centred).
fn walkable_at(w: &Walk, x: f32, y: f32) -> impl Iterator<Item = f32> + '_ {
    w.faces.iter().filter(|(_, m)| *m != MAT_NONWALK).filter_map(move |(f, _)| {
        let [a, b, c] = f.map(|v| w.verts[v as usize]);
        let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        let l1 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / d;
        let l2 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / d;
        let l3 = 1.0 - l1 - l2;
        (d != 0.0 && l1 >= -1e-4 && l2 >= -1e-4 && l3 >= -1e-4).then(|| l1 * a[2] + l2 * b[2] + l3 * c[2])
    })
}

/// Room (m) a click's line along a deck needs clear of non-walkable faces: from this under the deck to [`CLEAR_ABOVE`] over it.
const CLEAR_BELOW: f32 = 0.1;
const CLEAR_ABOVE: f32 = 2.1;

/// The placed tile's walkmesh, the one clients click on, built to the plugin's README ("Building the tiles"): the deck layer's
/// faces on the deck where the floor layer has none walkable, first (the client takes the first walkable face under a point);
/// then the floor layer's, but for its non-walkable faces in a creature's way on the deck (a cliff under its end); welded where
/// they meet, the client following shared edges only. The floor layer tile keeps those faces: the server walks the layer tiles.
pub(super) fn placed(floor: &Walk, deck: &Walk, tx: usize, ty: usize) -> Walk {
    let bridges = bridges();
    let (ox, oy) = (tx as f32 * TILE + TILE / 2.0, ty as f32 * TILE + TILE / 2.0);
    let corners = |w: &Walk, f: [u32; 3]| f.map(|v| w.verts[v as usize]);
    let top: Vec<([u32; 3], u32)> = deck
        .faces
        .iter()
        .filter(|(f, _)| {
            let (c, on) = on_deck(&bridges, deck, *f, tx, ty);
            on && !walkable_at(floor, c[0] - ox, c[1] - oy).any(|z| (z - c[2]).abs() < 0.25)
        })
        .copied()
        .collect();
    let walked: Vec<[[f32; 3]; 3]> = top.iter().filter(|(_, m)| *m != MAT_NONWALK).map(|(f, _)| corners(deck, *f)).collect();
    let in_way = |t: [[f32; 3]; 3]| {
        let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
        walked.iter().any(|d| {
            let (dlo, dhi) = d.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
            hi > dlo - CLEAR_BELOW && lo < dhi + CLEAR_ABOVE && overlap(d, &t)
        })
    };
    let low = floor.faces.iter().filter(|(f, m)| *m != MAT_NONWALK || !in_way(corners(floor, *f)));
    // One vertex a point, so the deck and the ground share theirs where they meet.
    let (mut verts, mut at) = (Vec::new(), std::collections::HashMap::new());
    let mut index = |p: [f32; 3]| {
        *at.entry(p.map(|c| (c * 1000.0).round() as i64)).or_insert_with(|| {
            verts.push(p);
            verts.len() as u32 - 1
        })
    };
    let whole = |(f, _): &([u32; 3], u32)| f[0] != f[1] && f[1] != f[2] && f[2] != f[0];
    let mut faces: Vec<([u32; 3], u32)> = top.iter().map(|(f, m)| (f.map(|v| index(deck.verts[v as usize])), *m)).filter(whole).collect();
    let decked = faces.len();
    faces.extend(low.map(|(f, m)| (f.map(|v| index(floor.verts[v as usize])), *m)).filter(whole));
    let faces = weld(&verts, faces, decked);
    let used: std::collections::HashSet<u32> = faces.iter().flat_map(|(f, _)| *f).collect();
    // (No vertex left only to a dropped face.)
    let keep: Vec<u32> = (0..verts.len() as u32).filter(|v| used.contains(v)).collect();
    let mut new = vec![0; verts.len()];
    for (k, &v) in keep.iter().enumerate() {
        new[v as usize] = k as u32;
    }
    Walk::new(keep.iter().map(|&v| verts[v as usize]).collect(), faces.into_iter().map(|(f, m)| (f.map(|v| new[v as usize]), m)).collect())
}

/// `faces` (the first `decked` on the deck, the others the ground) split where a walkable vertex of one part lies inside an edge of
/// the other's, so the two meet edge to edge.
fn weld(verts: &[[f32; 3]], mut faces: Vec<([u32; 3], u32)>, mut decked: usize) -> Vec<([u32; 3], u32)> {
    let mut of = [std::collections::HashSet::new(), std::collections::HashSet::new()];
    for (k, (f, m)) in faces.iter().enumerate() {
        if *m != MAT_NONWALK {
            of[usize::from(k >= decked)].extend(f.iter().copied());
        }
    }
    let inside = |a: [f32; 3], b: [f32; 3], p: [f32; 3]| {
        let d: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let len2 = d.iter().map(|c| c * c).sum::<f32>();
        let t = (0..3).map(|i| (p[i] - a[i]) * d[i]).sum::<f32>() / len2;
        let off = (0..3).map(|i| (a[i] + d[i] * t - p[i]).powi(2)).sum::<f32>().sqrt();
        len2 > 0.0 && t * len2.sqrt() > 1e-3 && (1.0 - t) * len2.sqrt() > 1e-3 && off < 1e-3
    };
    let mut k = 0;
    while k < faces.len() {
        let (f, m) = faces[k];
        let other = &of[usize::from(k < decked)];
        let split = (0..3).find_map(|e| {
            let (a, b) = (f[e], f[(e + 1) % 3]);
            other.iter().find(|&&v| inside(verts[a as usize], verts[b as usize], verts[v as usize])).map(|&v| (e, v))
        });
        match split {
            Some((e, v)) => {
                let (a, b, c) = (f[e], f[(e + 1) % 3], f[(e + 2) % 3]);
                faces[k] = ([a, v, c], m);
                faces.insert(k + 1, ([v, b, c], m));
                if k < decked {
                    decked += 1;
                }
            }
            None => k += 1,
        }
    }
    faces
}

/// Whether triangles `a` and `b` overlap seen from above, more than touching (separating axes).
fn overlap(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> bool {
    let axes = (0..3).flat_map(|k| [(a, k), (b, k)]).map(|(t, k)| {
        let (p, q) = (t[k], t[(k + 1) % 3]);
        [q[1] - p[1], p[0] - q[0]]
    });
    for n in axes {
        let span = |t: &[[f32; 3]; 3]| {
            t.iter().map(|p| p[0] * n[0] + p[1] * n[1]).fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)))
        };
        let ((a_lo, a_hi), (b_lo, b_hi)) = (span(a), span(b));
        let eps = 1e-3 * n[0].hypot(n[1]);
        if a_hi <= b_lo + eps || b_hi <= a_lo + eps {
            return false;
        }
    }
    true
}

/// A variant tile's model: its walkmesh alone (it is never drawn).
pub(super) fn variant_model(name: &str, w: &Walk) -> String {
    let mut s = format!(
        "newmodel {name}\nsetsupermodel {name} NULL\nclassification tile\nsetanimationscale 1\n\
         beginmodelgeom {name}\nnode dummy {name}\n  parent NULL\nendnode\n\
         node aabb {name}_wg\n  parent {name}\n  ambient 0.2 0.2 0.2\n  diffuse 0.8 0.8 0.8\n  specular 0 0 0\n  shininess 1\n  render 0\n"
    );
    aabb_body(&mut s, w);
    let _ = writeln!(s, "endnode\nendmodelgeom {name}\ndonemodel {name}");
    s
}

/// Stacked tile (tx, ty)'s layer tiles' models: `f` the floor, `d` the deck.
pub(super) fn variant_name(tx: usize, ty: usize, deck: bool) -> String {
    format!("{}{}", tile_name(tx, ty), if deck { 'd' } else { 'f' })
}

/// The tileset ids of stacked tile `k`'s layer tiles (floor, deck): after the area's own.
pub(super) fn variant_ids(k: usize) -> [usize; 2] {
    let n = tiles_x() * tiles_y();
    [n + 2 * k, n + 2 * k + 1]
}

/// The WalkLayers configuration of the area (`Plugins/WalkLayers/README.md`).
pub(super) fn config(l: &Layers) -> serde_json::Value {
    let tiles: Vec<serde_json::Value> = l
        .tiles
        .iter()
        .zip(&l.split)
        .enumerate()
        .map(|(k, (&i, &split))| {
            let [floor, deck] = variant_ids(k);
            let split = (split * 1000.0).round() / 1000.0;
            serde_json::json!({
                "x": i % tiles_x(), "y": i / tiles_x(),
                "layers": [{ "tile": floor, "max": split }, { "tile": deck, "min": split }],
            })
        })
        .collect();
    serde_json::json!({ "version": 1, "tiles": tiles })
}

/// The heights a stacked tile's layers are told apart by, printed (for the export's log).
pub(super) fn describe(l: &Layers) -> String {
    let w = tiles_x();
    let tiles: Vec<String> = l.tiles.iter().zip(&l.split).map(|(&i, s)| format!("({}, {}) at {}", i % w, i / w, num(*s))).collect();
    let crossed: Vec<String> = l
        .crossed
        .iter()
        .enumerate()
        .map(|(k, c)| format!("bridge {k} {}", if *c { "crossed" } else { "NOT crossed on its deck" }))
        .collect();
    format!("stacked tiles (WalkLayers): {}; {}", tiles.join(", "), crossed.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bridge() -> Bridge {
        Bridge {
            from: [16.0, 25.0],
            to: [44.0, 25.0],
            via: Vec::new(),
            line: heightmap::Line::of([16.0, 25.0], &[], [44.0, 25.0]),
            width: 4.0,
            z: [8.0, 8.0],
            deck: None,
            style: heightmap::BridgeStyle::Planks,
            rails: true,
            arches: 1,
            textures: Default::default(),
            turn: false,
            surface: None,
        }
    }

    #[test]
    fn a_deck_is_over_its_outline_only() {
        let b = bridge();
        assert_eq!(b.deck_at(30.0, 25.0), Some(8.0));
        assert_eq!(b.deck_at(30.0, 26.9), Some(8.0));
        assert_eq!(b.deck_at(30.0, 27.1), None);
        assert_eq!(b.deck_at(15.0, 25.0), None);
        let sloped = Bridge { z: [8.0, 4.0], ..bridge() };
        assert!((sloped.deck_at(30.0, 25.0).unwrap() - 6.0).abs() < 1e-4);
    }

    #[test]
    fn no_grass_grows_where_its_blades_would_come_through_a_deck() {
        let b = [bridge()];
        // The deck at 8 m: ground at 7.5 m under it, 0.5 m beside it and past its end grows none; 3 m under it, grass 0.9 m
        // tall grows; 1 m beside it, it grows.
        assert!(grass_under_deck(&b, 30.0, 25.0, 7.5, 0.9));
        assert!(grass_under_deck(&b, 30.0, 27.4, 7.5, 0.9));
        assert!(grass_under_deck(&b, 15.6, 25.0, 7.5, 0.9));
        assert!(!grass_under_deck(&b, 30.0, 25.0, 5.0, 0.9));
        assert!(!grass_under_deck(&b, 30.0, 28.0, 7.5, 0.9));
        assert!(!grass_under_deck(&b, 15.0, 25.0, 7.5, 0.9));
        assert!(!grass_under_deck(&[], 30.0, 25.0, 7.5, 0.9));
    }

    #[test]
    fn the_placed_path_node_joins_both_layers_exits() {
        // The canyon floor south-north-east (I2) and the deck west-east (L3): one node for all four sides, none left out.
        assert_eq!(joined_node(('I', 2), ('L', 3)), Some(('A', 0)));
        // A layer alone keeps its own.
        assert_eq!(joined_node(('I', 2), ('I', 2)), Some(('I', 2)));
    }

    #[test]
    fn a_deck_edge_passing_a_ground_vertex_is_split_there() {
        // Deck face 0 has its edge (0,0)-(2,0); ground face 1 meets it at (1,0) only.
        let verts = [[0.0, 0.0, 1.0], [2.0, 0.0, 1.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0], [1.0, -1.0, 1.0], [0.0, 0.0, 1.0]];
        let faces = weld(&verts, vec![([0, 1, 2], 5), ([5, 4, 3], 3)], 1);
        assert_eq!(faces, [([0, 3, 2], 5), ([3, 1, 2], 5), ([5, 4, 3], 3)]);
    }

    #[test]
    fn triangles_touching_at_an_edge_do_not_overlap() {
        let a = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(!overlap(&a, &[[1.0, 0.0, 5.0], [0.0, 1.0, 5.0], [1.0, 1.0, 5.0]]));
        assert!(overlap(&a, &[[0.2, 0.2, 5.0], [2.0, 0.2, 5.0], [0.2, 2.0, 5.0]]));
    }
}
