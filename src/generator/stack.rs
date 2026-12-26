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
/// Less room (m) than this under a deck and creatures under it would stand in it: said in the export.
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
    /// the deck rests on the ground in both (a ramp down to a bank lower than the ground under the deck's middle).
    fn over(&self, x: f32, y: f32) -> Option<f32> {
        self.over_ground(x, y).filter(|&d| self.split_at(x, y).is_none_or(|(s, base)| d - base >= s))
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
            progress!("  bridge: tile ({}, {}) is an original tile kept as it was: no stacked tiles", i % w, i / w);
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
            // ground under the deck), and the ground past its end (a bank under the split by its end): there the plugin gives
            // the floor layer, which has them too, and the deck layer goes on.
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
                progress!(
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
/// deck and the deck's lowest over it.
fn split_of(p: &Pressed, tx: usize, ty: usize) -> f32 {
    let base = tile_level(tx, ty) as f32 * transition();
    let (mut floor, mut deck, mut cramped) = (f32::MIN, f32::MAX, false);
    for (x, y) in points(tx, ty) {
        if let Some(d) = p.over_ground(x, y) {
            let g = walk_ground(x, y);
            floor = floor.max(g);
            deck = deck.min(d);
            cramped |= d - g < HEADROOM;
        }
    }
    if cramped {
        progress!("  bridge over tile ({tx}, {ty}): less than {HEADROOM} m under the deck in places");
    }
    (floor + deck) / 2.0 - base
}

/// Face `f` of tile (tx, ty)'s walkmesh `w`: its middle (area x, y; z over the tile's base) and the bridge whose deck it lies on.
fn deck_of(bridges: &[Bridge], w: &Walk, f: [u32; 3], tx: usize, ty: usize) -> ([f32; 3], Option<usize>) {
    deck_over(bridges, tile_level(tx, ty) as f32 * transition(), w, f, tx, ty)
}

/// [`deck_of`], the tile's base `base`.
fn deck_over(bridges: &[Bridge], base: f32, w: &Walk, f: [u32; 3], tx: usize, ty: usize) -> ([f32; 3], Option<usize>) {
    let (ox, oy) = (tx as f32 * TILE + TILE / 2.0, ty as f32 * TILE + TILE / 2.0);
    let c = f.map(|v| w.verts[v as usize]);
    let (x, y, z) =
        ((c[0][0] + c[1][0] + c[2][0]) / 3.0 + ox, (c[0][1] + c[1][1] + c[2][1]) / 3.0 + oy, (c[0][2] + c[1][2] + c[2][2]) / 3.0);
    ([x, y, z], bridges.iter().position(|b| b.deck_at(x, y).is_some_and(|d| (d - base - z).abs() < 0.25)))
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

/// Room (m) a click's line along a deck needs clear of non-walkable faces: from this under the deck to [`CLEAR_ABOVE`] over it.
const CLEAR_BELOW: f32 = 0.1;
const CLEAR_ABOVE: f32 = 2.1;

/// The surfacemat.2da rows the game doesn't walk: non-walkable and deep water, and any other the game's table says.
fn unwalked() -> std::collections::HashSet<u32> {
    let mut rows: std::collections::HashSet<u32> = super::analyse::unwalked_rows().into_keys().collect();
    rows.extend([MAT_NONWALK, super::MAT_DEEP_WATER]);
    rows
}

/// The placed tile's walkmesh, the one clients click on, built to the plugin's README ("Building the tiles"): the deck layer's
/// faces on the deck where the floor layer has none walkable, first (the client takes the first walkable face under a point);
/// then the floor layer's, but for its non-walkable faces in a creature's way on the deck (a cliff under its end); welded where
/// they meet, the client following shared edges only. The floor layer tile keeps those faces: the server walks the layer tiles.
pub(super) fn placed(floor: &Walk, deck: &Walk, tx: usize, ty: usize) -> Walk {
    placed_on(&bridges(), tile_level(tx, ty) as f32 * transition(), &unwalked(), floor, deck, tx, ty)
}

/// [`placed`], of these bridges, the tile's base `base` and the surfaces `unwalked` the game doesn't walk.
fn placed_on(
    bridges: &[Bridge],
    base: f32,
    unwalked: &std::collections::HashSet<u32>,
    floor: &Walk,
    deck: &Walk,
    tx: usize,
    ty: usize,
) -> Walk {
    let walks = |m: u32| !unwalked.contains(&m);
    let corners = |w: &Walk, f: [u32; 3]| f.map(|v| w.verts[v as usize]);
    // Where the deck rests on a bank the floor layer has it too: the deck layer's faces there only where the floor's leave off,
    // cut along them. (A simplified deck face can reach from the bank far over the water: kept or left out whole, it covered the
    // floor's twice or left a hole.) Deep water at the deck's height is no deck.
    let cover: Vec<[[f32; 3]; 3]> = floor.faces.iter().filter(|(_, m)| walks(*m)).map(|(f, _)| corners(floor, *f)).collect();
    let mut top: Vec<([[f32; 3]; 3], u32)> = Vec::new();
    for (f, m) in &deck.faces {
        if deck_over(bridges, base, deck, *f, tx, ty).1.is_none() {
            continue;
        }
        let t = corners(deck, *f);
        let mut pieces = vec![t.map(|p| [p[0], p[1]]).to_vec()];
        for c in cover.iter().filter(|c| overlap(&t, c)) {
            let mid = [0, 1].map(|i| (c[0][i] + c[1][i] + c[2][i]) / 3.0);
            if (plane_z(&t, mid[0], mid[1]) - (c[0][2] + c[1][2] + c[2][2]) / 3.0).abs() < 0.25 {
                pieces = pieces.iter().flat_map(|p| minus(p, c)).collect();
            }
        }
        for p in pieces {
            for k in 1..p.len() - 1 {
                let tri = [p[0], p[k], p[k + 1]].map(|q| [q[0], q[1], plane_z(&t, q[0], q[1])]);
                if area(&tri) > 1e-6 {
                    top.push((tri, *m));
                }
            }
        }
    }
    let walked: Vec<[[f32; 3]; 3]> = top.iter().filter(|(_, m)| walks(*m)).map(|(t, _)| *t).collect();
    let in_way = |t: [[f32; 3]; 3]| {
        let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
        walked.iter().any(|d| {
            let (dlo, dhi) = d.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
            hi > dlo - CLEAR_BELOW && lo < dhi + CLEAR_ABOVE && overlap(d, &t)
        })
    };
    let low = floor.faces.iter().filter(|(f, m)| walks(*m) || !in_way(corners(floor, *f)));
    // One vertex a point, so the deck and the ground share theirs where they meet.
    let (mut verts, mut at) = (Vec::new(), std::collections::HashMap::new());
    let mut index = |p: [f32; 3]| {
        *at.entry(p.map(|c| (c * 1000.0).round() as i64)).or_insert_with(|| {
            verts.push(p);
            verts.len() as u32 - 1
        })
    };
    let whole = |(f, _): &([u32; 3], u32)| f[0] != f[1] && f[1] != f[2] && f[2] != f[0];
    let mut faces: Vec<([u32; 3], u32)> = top.iter().map(|(t, m)| (t.map(&mut index), *m)).filter(whole).collect();
    faces.extend(low.map(|(f, m)| (f.map(|v| index(floor.verts[v as usize])), *m)).filter(whole));
    let faces = weld(&verts, faces, &walks);
    let used: std::collections::HashSet<u32> = faces.iter().flat_map(|(f, _)| *f).collect();
    // (No vertex left only to a dropped face.)
    let keep: Vec<u32> = (0..verts.len() as u32).filter(|v| used.contains(v)).collect();
    let mut new = vec![0; verts.len()];
    for (k, &v) in keep.iter().enumerate() {
        new[v as usize] = k as u32;
    }
    Walk::new(keep.iter().map(|&v| verts[v as usize]).collect(), faces.into_iter().map(|(f, m)| (f.map(|v| new[v as usize]), m)).collect())
}

/// Triangle `t`'s plane's height at (x, y), past its edges too.
fn plane_z(t: &[[f32; 3]; 3], x: f32, y: f32) -> f32 {
    let [a, b, c] = t;
    let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if d.abs() < 1e-9 {
        return (a[2] + b[2] + c[2]) / 3.0;
    }
    let l1 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / d;
    let l2 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / d;
    l1 * a[2] + l2 * b[2] + (1.0 - l1 - l2) * c[2]
}

/// Triangle `t`'s area seen from above.
fn area(t: &[[f32; 3]; 3]) -> f32 {
    ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1])).abs() / 2.0
}

/// Convex polygon `p` (seen from above) less triangle `c`: the convex pieces of it outside each of `c`'s edges in turn.
fn minus(p: &[[f32; 2]], c: &[[f32; 3]; 3]) -> Vec<Vec<[f32; 2]>> {
    let turn = (c[1][0] - c[0][0]) * (c[2][1] - c[0][1]) - (c[2][0] - c[0][0]) * (c[1][1] - c[0][1]);
    if turn.abs() < 1e-9 {
        return vec![p.to_vec()];
    }
    let (mut rest, mut out) = (p.to_vec(), Vec::new());
    for k in 0..3 {
        let (a, b) = (c[k], c[(k + 1) % 3]);
        // > 0 inside the triangle, whichever way round it is.
        let side = |q: [f32; 2]| ((b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])) * turn.signum();
        let outside = cut(&rest, |q| -side(q));
        if outside.len() >= 3 {
            out.push(outside);
        }
        rest = cut(&rest, side);
        if rest.len() < 3 {
            break;
        }
    }
    out
}

/// Convex polygon `p` where `side` isn't negative (Sutherland-Hodgman).
fn cut(p: &[[f32; 2]], side: impl Fn([f32; 2]) -> f32) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for k in 0..p.len() {
        let (a, b) = (p[k], p[(k + 1) % p.len()]);
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa < 0.0) != (sb < 0.0) && sa != sb {
            let t = sa / (sa - sb);
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    out
}

/// `faces` (the deck's first, then the ground's) split where a walkable vertex lies inside an edge, so they meet
/// edge to edge: the deck and the ground, and the deck's pieces cut along the ground's.
fn weld(verts: &[[f32; 3]], mut faces: Vec<([u32; 3], u32)>, walks: &dyn Fn(u32) -> bool) -> Vec<([u32; 3], u32)> {
    // (In order, so an export is the same each time.)
    let walked: std::collections::BTreeSet<u32> = faces.iter().filter(|(_, m)| walks(*m)).flat_map(|(f, _)| *f).collect();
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
        let split = (0..3).find_map(|e| {
            let (a, b) = (f[e], f[(e + 1) % 3]);
            walked.iter().find(|&&v| inside(verts[a as usize], verts[b as usize], verts[v as usize])).map(|&v| (e, v))
        });
        match split {
            Some((e, v)) => {
                let (a, b, c) = (f[e], f[(e + 1) % 3], f[(e + 2) % 3]);
                faces[k] = ([a, v, c], m);
                faces.insert(k + 1, ([v, b, c], m));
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
            age: None,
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
        let faces = weld(&verts, vec![([0, 1, 2], 5), ([5, 4, 3], 3)], &|m| m != MAT_NONWALK);
        assert_eq!(faces, [([0, 3, 2], 5), ([3, 1, 2], 5), ([5, 4, 3], 3)]);
    }

    #[test]
    fn a_deck_resting_on_a_bank_over_deep_water_is_one_floor_without_holes() {
        // A stone deck 1 m up, across tile (0, 0) from west to east, simplified to two faces. The floor layer has it where it rests
        // on the west bank (x < -1), a slope under it east of that, and deep water 5 cm under it past x = 2.
        let b = Bridge {
            from: [0.0, 5.0],
            to: [10.0, 5.0],
            line: heightmap::Line::of([0.0, 5.0], &[], [10.0, 5.0]),
            z: [1.0, 1.0],
            ..bridge()
        };
        let quad = |x0: f32, x1: f32, z0: f32, z1: f32, m: u32, at: u32| {
            let v = vec![[x0, -2.0, z0], [x1, -2.0, z1], [x1, 2.0, z1], [x0, 2.0, z0]];
            (v, vec![([at, at + 1, at + 2], m), ([at, at + 2, at + 3], m)])
        };
        let deck = {
            let (v, f) = quad(-5.0, 5.0, 1.0, 1.0, 4, 0);
            Walk::new(v, f)
        };
        let (mut verts, mut faces) = (Vec::new(), Vec::new());
        for (x0, x1, z0, z1, m) in [(-5.0, -1.0, 1.0, 1.0, 4), (-1.0, 2.0, 0.5, -1.0, MAT_NONWALK), (2.0, 5.0, 0.95, 0.95, 17)] {
            let (v, f) = quad(x0, x1, z0, z1, m, verts.len() as u32);
            verts.extend(v);
            faces.extend(f);
        }
        let floor = Walk::new(verts, faces);
        let unwalked = [MAT_NONWALK, 17].into_iter().collect();
        let w = placed_on(&[b], 0.0, &unwalked, &floor, &deck, 0, 0);
        let on_deck: Vec<usize> = (0..w.faces.len())
            .filter(|&k| !unwalked.contains(&w.faces[k].1) && w.faces[k].0.iter().all(|&v| (w.verts[v as usize][2] - 1.0).abs() < 1e-3))
            .collect();
        let tri = |k: usize| w.faces[k].0.map(|v| w.verts[v as usize]);
        for i in 0..27 {
            for j in 0..11 {
                let (x, y) = (-4.83 + i as f32 * 0.37, -1.87 + j as f32 * 0.37);
                let n = on_deck.iter().filter(|&&k| plane_z(&tri(k), x, y).is_finite() && inside(&tri(k), x, y)).count();
                assert_eq!(n, 1, "the deck at ({x}, {y}): {n} walkable faces, one wanted");
            }
        }
        // One piece, joined edge to edge, the client following shared edges only.
        let mut group: Vec<usize> = (0..w.faces.len()).collect();
        fn root(g: &mut [usize], k: usize) -> usize {
            if g[k] == k {
                k
            } else {
                let r = root(g, g[k]);
                g[k] = r;
                r
            }
        }
        let edges = |k: usize| {
            let f = w.faces[k].0;
            (0..3).map(move |e| {
                let (a, b) = (f[e], f[(e + 1) % 3]);
                (a.min(b), a.max(b))
            })
        };
        for &a in &on_deck {
            for &b in &on_deck {
                if edges(a).any(|e| edges(b).any(|g| g == e)) && a != b {
                    let (ra, rb) = (root(&mut group, a), root(&mut group, b));
                    group[ra] = rb;
                }
            }
        }
        let roots: std::collections::HashSet<usize> = on_deck.iter().map(|&k| root(&mut group, k)).collect();
        assert_eq!(roots.len(), 1, "the deck walks as one");
        assert!(!w.faces.iter().any(|(_, m)| *m == 17), "the deep water just under the deck is in a creature's way there");
    }

    fn inside(t: &[[f32; 3]; 3], x: f32, y: f32) -> bool {
        let s = |a: [f32; 3], b: [f32; 3]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let (d1, d2, d3) = (s(t[0], t[1]), s(t[1], t[2]), s(t[2], t[0]));
        (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0)
    }

    #[test]
    fn triangles_touching_at_an_edge_do_not_overlap() {
        let a = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(!overlap(&a, &[[1.0, 0.0, 5.0], [0.0, 1.0, 5.0], [1.0, 1.0, 5.0]]));
        assert!(overlap(&a, &[[0.2, 0.2, 5.0], [2.0, 0.2, 5.0], [0.2, 2.0, 5.0]]));
    }
}
