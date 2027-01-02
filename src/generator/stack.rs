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

use std::collections::{HashMap, HashSet};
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
    /// Each one's placed tile's path node: joining what either layer's joins ([`placed_nodes`]).
    pub(crate) placed: Vec<(char, u8)>,
    /// The tiles whose placed path node leaves out a way one of their layers has: clicks that need it fail.
    pub(crate) cut: Vec<usize>,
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
/// under that end (`ground` its height): what a creature steps onto off the deck.
fn ahead(bridges: &[Bridge], ground: f32, x: f32, y: f32) -> bool {
    bridges.iter().any(|b| {
        let (along, across) = b.frame(x, y);
        let past = if along < 0.0 { Some((-along, b.z[0])) } else { (along > b.length()).then(|| (along - b.length(), b.z[1])) };
        past.is_some_and(|(by, end)| by <= TILE && across.abs() <= b.width / 2.0 && end - ground < HEADROOM)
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
        both[i] = Some((placed(&floor, &on_deck(i), Meet::Planned, i % w, i / w), 'A', 0));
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
                if b.is_some() { pressed.over(x, y).is_none() } else { ahead(bridges, walk_ground(x, y), x, y) }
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
    let layers: Vec<_> = tiles.iter().map(|&i| (i, v.nodes[i])).collect();
    let (placed, cut) = placed_nodes(floor, &layers, tiles_x());
    Layers { tiles, deck, split, crossed, placed, cut }
}

/// An edge point in centimetres.
type Exit = (i32, i32);
/// The exits each way through a tile joins.
type Ways = Vec<HashSet<Exit>>;

fn exit(p: crate::pathnode::Pt) -> Exit {
    ((p.0 * 100.0).round() as i32, (p.1 * 100.0).round() as i32)
}

/// The exits path nodes `of` join between them, as groups merged where they share one.
fn ways(of: &[(char, u8)]) -> Ways {
    let mut joined: Ways = Vec::new();
    for l in crate::pathnode::layouts().iter().filter(|l| of.contains(&(l.letter, l.orientation))) {
        for n in &l.nodes {
            let mut group: HashSet<_> = n.iter().map(|&p| exit(p)).collect();
            let (meet, apart): (Vec<_>, Vec<_>) = joined.into_iter().partition(|g| !g.is_disjoint(&group));
            group.extend(meet.into_iter().flatten());
            joined = apart;
            joined.push(group);
        }
    }
    joined
}

/// Each stacked tile's placed path node (`decks`: the tile and its deck layer's node; `floor`: every tile's floor layer's, rows of
/// `across`), and the tiles whose one leaves a way out. [`joined_node`] where a layout has every exit of both layers; else one
/// with an exit to each way through each tile beside it that either layer leads to, as many of them as any has: two exits to
/// the same way are one to the client, which only asks whether the tiles connect.
fn placed_nodes(floor: &[(char, u8)], decks: &[(usize, (char, u8))], across: usize) -> (Vec<(char, u8)>, Vec<usize>) {
    let mut chosen: HashMap<usize, (char, u8)> = decks.iter().filter_map(|&(i, deck)| Some((i, joined_node(floor[i], deck)?))).collect();
    let deck_at: HashMap<usize, (char, u8)> = decks.iter().copied().collect();
    let mut cut = Vec::new();
    for &(i, deck) in decks {
        if chosen.contains_key(&i) {
            continue;
        }
        let (x, y) = (i % across, i / across);
        // The tiles beside it, how far one of this tile's exits is moved to be one of theirs, and the ways through them (both
        // layers' where stacked), each with only the exits its placed path node has, when that is chosen.
        let mut beside = Vec::new();
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else { continue };
            let n = ny * across + nx;
            if nx >= across || n >= floor.len() {
                continue;
            }
            let through = deck_at.get(&n).map_or_else(|| ways(&[floor[n]]), |&d| ways(&[floor[n], d]));
            let open: Option<HashSet<Exit>> = chosen.get(&n).map(|&c| ways(&[c]).into_iter().flatten().collect());
            beside.push(((dx as i32, dy as i32), through, open));
        }
        // By way through this tile: the exits that lead to each way beside it.
        let need: Vec<Vec<HashSet<Exit>>> = ways(&[floor[i], deck])
            .iter()
            .map(|g| {
                let mut links = Vec::new();
                for ((dx, dy), through, open) in &beside {
                    let edge = |&&(ex, ey): &&Exit| match (dx, dy) {
                        (-1, _) => ex == 0,
                        (1, _) => ex == 1000,
                        (_, -1) => ey == 0,
                        _ => ey == 1000,
                    };
                    for way in through {
                        let over = |&(ex, ey): &Exit| (ex - dx * 1000, ey - dy * 1000);
                        let to: HashSet<Exit> = g.iter().filter(edge).filter(|p| way.contains(&over(p))).copied().collect();
                        if !to.is_empty() {
                            links.push(to.into_iter().filter(|p| open.as_ref().is_none_or(|o| o.contains(&over(p)))).collect());
                        }
                    }
                }
                links
            })
            .collect();
        let of_all: usize = need.iter().map(Vec::len).sum();
        let ((left_out, ..), node) = crate::pathnode::layouts()
            .iter()
            .map(|l| {
                let nodes: Vec<HashSet<Exit>> = l.nodes.iter().map(|n| n.iter().map(|&p| exit(p)).collect()).collect();
                let met = |n: &HashSet<Exit>, links: &[HashSet<Exit>]| links.iter().filter(|to| !to.is_disjoint(n)).count();
                let mut used = HashSet::new();
                let mut kept = 0;
                for links in need.iter().filter(|links| !links.is_empty()) {
                    let best = (0..nodes.len()).max_by_key(|&k| (met(&nodes[k], links), std::cmp::Reverse(k))).expect("a layout has nodes");
                    kept += met(&nodes[best], links);
                    used.insert(best);
                }
                let merged = need.iter().filter(|links| !links.is_empty()).count() - used.len();
                ((of_all - kept, merged, nodes.iter().map(HashSet::len).sum::<usize>()), (l.letter, l.orientation))
            })
            .min()
            .expect("there are layouts");
        if left_out > 0 {
            cut.push(i);
        }
        chosen.insert(i, node);
    }
    (decks.iter().map(|(i, _)| chosen[i]).collect(), cut)
}

/// The layout joining every pair of exits `a`'s or `b`'s joins, with the fewest other joins, then the fewest other exits. Clients
/// plan clicks on the placed tile's path node alone, which knows nothing of layers (the plugin's README, "Building the tiles").
pub(super) fn joined_node(a: (char, u8), b: (char, u8)) -> Option<(char, u8)> {
    let layouts = crate::pathnode::layouts();
    let joined = ways(&[a, b]);
    let need: usize = joined.iter().map(HashSet::len).sum();
    layouts
        .iter()
        .filter_map(|l| {
            let node: HashMap<_, usize> = l.nodes.iter().enumerate().flat_map(|(k, n)| n.iter().map(move |&p| (exit(p), k))).collect();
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
fn unwalked() -> HashSet<u32> {
    let mut rows: HashSet<u32> = super::analyse::unwalked_rows().into_keys().collect();
    rows.extend([MAT_NONWALK, super::MAT_DEEP_WATER]);
    rows
}

/// The placed tile's walkmesh, the one clients click on, built to the plugin's README ("Building the tiles"): the deck layer's
/// faces on the deck where the floor layer has none walkable, first (the client takes the first walkable face under a point);
/// then the floor layer's, but for its non-walkable faces in a creature's way on the deck (a cliff under its end); welded where
/// they meet, the client following shared edges only. The floor layer tile keeps those faces: the server walks the layer tiles.
pub(super) fn placed(floor: &Walk, deck: &Walk, meet: Meet, tx: usize, ty: usize) -> Walk {
    placed_on(&bridges(), tile_level(tx, ty) as f32 * transition(), &unwalked(), floor, deck, meet, tx, ty)
}

/// How a placed tile's two layers are cut where they meet ([`shares`]).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Meet {
    /// As the plan has them, which needs only what is walkable on the tile's edges: each floor face whole where its middle is near the
    /// deck. A finer cut here changes the path nodes of tiles whose walkmesh it doesn't.
    Planned,
    /// As clients click on them: one floor, joined edge to edge.
    Joined,
}

/// [`placed`], of these bridges, the tile's base `base` and the surfaces `unwalked` the game doesn't walk.
fn placed_on(bridges: &[Bridge], base: f32, unwalked: &HashSet<u32>, floor: &Walk, deck: &Walk, meet: Meet, tx: usize, ty: usize) -> Walk {
    let walks = |m: u32| !unwalked.contains(&m);
    let corners = |w: &Walk, f: [u32; 3]| f.map(|v| w.verts[v as usize]);
    // Where the deck rests on a bank the floor layer has it too: each patch of floor is one layer's ([`shares`]), cut along the
    // other's faces. (A simplified deck face can reach from the bank far over the water: kept or left out whole, it covered the
    // floor's twice or left a hole.) Deep water at the deck's height is no deck.
    let (ox, oy) = (tx as f32 * TILE + TILE / 2.0, ty as f32 * TILE + TILE / 2.0);
    let deck_corner = |p: [f32; 3]| bridges.iter().any(|b| b.deck_at(p[0] + ox, p[1] + oy).is_some_and(|d| (d - base - p[2]).abs() < SAME));
    // The deck's faces, and the walkable ones down from its side to ground beside it, which a creature on it walks too.
    let decks: Vec<([[f32; 3]; 3], u32)> = deck
        .faces
        .iter()
        .map(|(f, m)| (*f, corners(deck, *f), *m))
        .filter(|(f, t, m)| {
            deck_over(bridges, base, deck, *f, tx, ty).1.is_some()
                || (meet == Meet::Joined && walks(*m) && t.iter().any(|p| deck_corner(*p)))
        })
        .map(|(_, t, m)| (t, m))
        .collect();
    let cover: Vec<([[f32; 3]; 3], u32)> = floor.faces.iter().filter(|(_, m)| walks(*m)).map(|(f, m)| (corners(floor, *f), *m)).collect();
    let mut top: Vec<([[f32; 3]; 3], u32)> = Vec::new();
    for (t, m) in &decks {
        let lost: Vec<Vec<[f32; 2]>> = cover
            .iter()
            .flat_map(|(c, _)| {
                let [floors, decks] = shares(t, c, meet);
                // (A non-walkable deck face covers no floor.)
                [Some(floors), (!walks(*m)).then_some(decks)]
            })
            .flatten()
            .collect();
        top.extend(without(t, &lost).into_iter().map(|t| (t, *m)));
    }
    let mut ground: Vec<([[f32; 3]; 3], u32)> = Vec::new();
    for (t, m) in &cover {
        let lost: Vec<Vec<[f32; 2]>> = decks.iter().filter(|(_, m)| walks(*m)).map(|(d, _)| shares(d, t, meet)[1].clone()).collect();
        ground.extend(without(t, &lost).into_iter().map(|t| (t, *m)));
    }
    let walked: Vec<[[f32; 3]; 3]> = top.iter().filter(|(_, m)| walks(*m)).map(|(t, _)| *t).collect();
    let in_way = |t: [[f32; 3]; 3]| {
        let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
        walked.iter().any(|d| {
            let (dlo, dhi) = d.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
            hi > dlo - CLEAR_BELOW && lo < dhi + CLEAR_ABOVE && overlap(d, &t)
        })
    };
    let blocked = floor.faces.iter().map(|(f, m)| (corners(floor, *f), *m)).filter(|(t, m)| !walks(*m) && !in_way(*t));
    let step = if meet == Meet::Joined { JOIN } else { 1e-3 };
    let (verts, faces) = joined(top, ground, blocked, step, &walks);
    let faces = weld(&verts, faces, step, &walks);
    let used: HashSet<u32> = faces.iter().flat_map(|(f, _)| *f).collect();
    // (No vertex left only to a dropped face.)
    let keep: Vec<u32> = (0..verts.len() as u32).filter(|v| used.contains(v)).collect();
    let mut new = vec![0; verts.len()];
    for (k, &v) in keep.iter().enumerate() {
        new[v as usize] = k as u32;
    }
    Walk::new(keep.iter().map(|&v| verts[v as usize]).collect(), faces.into_iter().map(|(f, m)| (f.map(|v| new[v as usize]), m)).collect())
}

/// Where a deck face and a floor face are this near (m) all over what they share, they are the same floor. (More than twice
/// [`super::simplify::WALK_HEIGHT`]: each layer is simplified on its own.)
const SAME: f32 = 0.1;
/// Where one layer's floor leaves off and the other's goes on, a step up to this (m) between them is closed: they share the edge.
const JOIN: f32 = 0.25;
/// Points nearer than this (m) seen from above are one.
const POINT: f32 = 2e-3;

/// What deck face `d` and floor face `c`, both walkable, share seen from above: the parts (convex, or empty) the floor's face
/// keeps and the deck's. The whole is the floor's where they are the [`SAME`], the deck's where the floor falls away under it, and
/// cut where they cross. Ground [`OVER`] under the deck is a floor of its own: neither's. (But see [`Meet::Planned`].)
#[inline(never)]
fn shares(d: &[[f32; 3]; 3], c: &[[f32; 3]; 3], meet: Meet) -> [Vec<[f32; 2]>; 2] {
    if !overlap(d, c) {
        return [Vec::new(), Vec::new()];
    }
    let turn = turn(c);
    let both = (0..3).fold(d.map(|p| [p[0], p[1]]).to_vec(), |p, k| cut(&p, &|q| side(c[k], c[(k + 1) % 3], q) * turn));
    let gap = |q: [f32; 2]| plane_z(d, q[0], q[1]) - plane_z(c, q[0], q[1]);
    if meet == Meet::Planned {
        let middle = [0, 1].map(|i| (c[0][i] + c[1][i] + c[2][i]) / 3.0);
        return [if gap(middle).abs() < 0.25 { both } else { Vec::new() }, Vec::new()];
    }
    let (lo, hi) = both.iter().map(|q| gap(*q)).fold((f32::MAX, f32::MIN), |(lo, hi), g| (lo.min(g), hi.max(g)));
    let near = cut(&cut(&both, &|q| OVER - gap(q)), &|q| OVER + gap(q));
    if hi <= SAME {
        [near, Vec::new()]
    } else if lo >= -SAME {
        [Vec::new(), near]
    } else {
        [cut(&near, &|q| -gap(q)), cut(&near, &gap)]
    }
}

/// Triangle `t` less the convex polygons `lost`, in triangles on its plane.
#[inline(never)]
fn without(t: &[[f32; 3]; 3], lost: &[Vec<[f32; 2]>]) -> Vec<[[f32; 3]; 3]> {
    let mut pieces = vec![t.map(|p| [p[0], p[1]]).to_vec()];
    let mut whole = true;
    for c in lost.iter().filter(|c| c.len() >= 3) {
        pieces = pieces.iter().flat_map(|p| minus(p, c)).collect();
        whole = false;
    }
    if whole {
        return vec![*t];
    }
    let fan = |p: &Vec<[f32; 2]>| {
        (1..p.len() - 1).map(|k| [p[0], p[k], p[k + 1]].map(|q| [q[0], q[1], plane_z(t, q[0], q[1])])).collect::<Vec<_>>()
    };
    pieces.iter().flat_map(fan).filter(|t| area(t) > 1e-6).collect()
}

/// The faces of the deck `top`, the walkable `ground` and the `blocked` ground, in that order, on shared vertices: one a point, the
/// ground's where the deck meets it at most `step` (m) over or under.
fn joined(
    top: Vec<([[f32; 3]; 3], u32)>,
    ground: Vec<([[f32; 3]; 3], u32)>,
    blocked: impl Iterator<Item = ([[f32; 3]; 3], u32)>,
    step: f32,
    walks: &dyn Fn(u32) -> bool,
) -> (Vec<[f32; 3]>, Vec<([u32; 3], u32)>) {
    let mut verts: Vec<[f32; 3]> = Vec::new();
    // The vertex at `p`, at most `off` from its height: the nearest there is, else a new one at `new`'s height.
    let mut index = |p: [f32; 3], off: f32, new: &dyn Fn([f32; 3]) -> f32| {
        let near = |v: &[f32; 3]| (v[0] - p[0]).hypot(v[1] - p[1]) < POINT && (v[2] - p[2]).abs() <= off;
        let found = (0..verts.len()).filter(|&k| near(&verts[k])).min_by(|&a, &b| {
            let to = |k: usize| (verts[k][2] - p[2]).abs();
            to(a).total_cmp(&to(b))
        });
        found.unwrap_or_else(|| {
            verts.push([p[0], p[1], new(p)]);
            verts.len() - 1
        }) as u32
    };
    let own = |p: [f32; 3]| p[2];
    let low: Vec<_> = ground.iter().map(|(t, m)| (t.map(|p| index(p, POINT, &own)), *m)).collect();
    // (Along the ground's edges the deck's vertices lie on them.)
    let on_ground = |p: [f32; 3]| {
        let at = |(a, b): ([f32; 3], [f32; 3])| along(a, b, p).map(|t| a[2] + (b[2] - a[2]) * t).filter(|z| (z - p[2]).abs() <= step);
        let edges = ground.iter().flat_map(|(t, _)| (0..3).map(|k| (t[k], t[(k + 1) % 3])));
        edges.filter_map(at).min_by(|a, b| (a - p[2]).abs().total_cmp(&(b - p[2]).abs())).unwrap_or(p[2])
    };
    let whole = |(f, _): &([u32; 3], u32)| f[0] != f[1] && f[1] != f[2] && f[2] != f[0];
    let mut faces: Vec<_> = top
        .iter()
        .map(|(t, m)| if walks(*m) { (t.map(|p| index(p, step, &on_ground)), *m) } else { (t.map(|p| index(p, POINT, &own)), *m) })
        .collect();
    faces.extend(low);
    faces.extend(blocked.map(|(t, m)| (t.map(|p| index(p, 5e-4, &own)), m)));
    faces.retain(whole);
    (verts, faces)
}

/// How far along the edge from `a` to `b` (0 to 1) point `p` lies, seen from above; None when not on it, or at an end.
#[inline(never)]
fn along(a: [f32; 3], b: [f32; 3], p: [f32; 3]) -> Option<f32> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    let t = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (len * len);
    let off = side(a, b, [p[0], p[1]]).abs() / len;
    (len > 0.0 && off < POINT && t * len > POINT && (1.0 - t) * len > POINT).then_some(t)
}

/// Which side of the line from `a` to `b` point `q` is, seen from above: over 0 to its left.
fn side(a: [f32; 3], b: [f32; 3], q: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])
}

/// 1 for a triangle counter-clockwise seen from above, -1 for a clockwise one, 0 for an upright one.
fn turn(t: &[[f32; 3]; 3]) -> f32 {
    let s = side(t[0], t[1], [t[2][0], t[2][1]]);
    if s.abs() < 1e-9 { 0.0 } else { s.signum() }
}

/// Triangle `t`'s plane's height at (x, y), past its edges too.
#[inline(never)]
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

/// Convex polygon `p` (seen from above) less convex polygon `c`: the convex pieces of it outside each of `c`'s edges in turn.
fn minus(p: &[[f32; 2]], c: &[[f32; 2]]) -> Vec<Vec<[f32; 2]>> {
    let flat = |q: [f32; 2]| [q[0], q[1], 0.0];
    let turned: f32 = (1..c.len() - 1).map(|k| side(flat(c[0]), flat(c[k]), c[k + 1])).sum();
    if turned.abs() < 1e-6 {
        return vec![p.to_vec()];
    }
    // > 0 inside `c`, whichever way round it is.
    let inner = |k: usize, q: [f32; 2]| side(flat(c[k]), flat(c[(k + 1) % c.len()]), q) * turned.signum();
    let edges = (0..c.len()).filter(|&k| (c[k][0] - c[(k + 1) % c.len()][0]).hypot(c[k][1] - c[(k + 1) % c.len()][1]) > 1e-5);
    let (mut rest, mut out) = (p.to_vec(), Vec::new());
    for k in edges {
        let outside = cut(&rest, &|q| -inner(k, q));
        if outside.len() >= 3 {
            out.push(outside);
        }
        rest = cut(&rest, &|q| inner(k, q));
        if rest.len() < 3 {
            break;
        }
    }
    out
}

/// Convex polygon `p` where `side` isn't negative (Sutherland-Hodgman). (`dyn`, and one copy of it and of the others marked so:
/// a copy for each caller took the browser build over its size limit.)
#[inline(never)]
fn cut(p: &[[f32; 2]], side: &dyn Fn([f32; 2]) -> f32) -> Vec<[f32; 2]> {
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
/// edge to edge: the deck and the ground, and the deck's pieces cut along the ground's. A walkable edge at most `step` (m) over or
/// under the vertex goes to it; a wall stays where it is.
fn weld(verts: &[[f32; 3]], mut faces: Vec<([u32; 3], u32)>, step: f32, walks: &dyn Fn(u32) -> bool) -> Vec<([u32; 3], u32)> {
    // (In order, so an export is the same each time.)
    let walked: std::collections::BTreeSet<u32> = faces.iter().filter(|(_, m)| walks(*m)).flat_map(|(f, _)| *f).collect();
    let inside =
        |a: [f32; 3], b: [f32; 3], p: [f32; 3], off: f32| along(a, b, p).is_some_and(|t| (a[2] + (b[2] - a[2]) * t - p[2]).abs() <= off);
    let mut k = 0;
    while k < faces.len() {
        let (f, m) = faces[k];
        let off = if walks(m) { step } else { 1e-3 };
        let split = (0..3).find_map(|e| {
            let (a, b) = (verts[f[e] as usize], verts[f[(e + 1) % 3] as usize]);
            walked.iter().find(|&&v| inside(a, b, verts[v as usize], off)).map(|&v| (e, v))
        });
        match split {
            // A sliver: the faces past its long edge are split at the same vertex, and close over it.
            Some((e, v)) if v == f[(e + 2) % 3] => {
                faces.remove(k);
            }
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
#[inline(never)]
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
    fn a_placed_path_node_keeps_an_exit_to_each_way_beside_it_when_none_has_them_all() {
        // A stone arch over a stream, across tiles (1, 1) and (1, 2): no layout has every exit of c1 and Z3, or of J2 and G1.
        let floor = [
            ('H', 0),
            ('H', 1),
            ('c', 2), // south
            ('F', 1),
            ('c', 1),
            ('J', 2),
            ('c', 3),
            ('J', 2),
            ('c', 2),
            ('c', 3),
            ('I', 1),
            ('U', 0), // north
        ];
        assert_eq!((joined_node(('c', 1), ('Z', 3)), joined_node(('J', 2), ('G', 1))), (None, None));
        let (placed, cut) = placed_nodes(&floor, &[(4, ('Z', 3)), (7, ('G', 1))], 3);
        assert!(cut.is_empty(), "{placed:?}");
        // Both join their banks: west and east, and the two tiles to each other.
        let sides = |n: (char, u8)| {
            let all = ways(&[n]);
            let side = |on: fn(&Exit) -> bool| all.iter().position(|g| g.iter().any(on));
            [side(|p| p.0 == 0), side(|p| p.0 == 1000), side(|p| p.1 == 0), side(|p| p.1 == 1000)]
        };
        let [west, east, _, north] = sides(placed[0]);
        assert!(west.is_some() && west == east && east == north, "{placed:?}");
        let [west, east, south, north] = sides(placed[1]);
        assert!(west.is_some() && west == east && east == south && south == north, "{placed:?}");
    }

    #[test]
    fn a_deck_edge_passing_a_ground_vertex_is_split_there() {
        // Deck face 0 has its edge (0,0)-(2,0); ground face 1 meets it at (1,0) only.
        let verts = [[0.0, 0.0, 1.0], [2.0, 0.0, 1.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0], [1.0, -1.0, 1.0], [0.0, 0.0, 1.0]];
        let faces = weld(&verts, vec![([0, 1, 2], 5), ([5, 4, 3], 3)], JOIN, &|m| m != MAT_NONWALK);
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
        let w = placed_on(&[b], 0.0, &unwalked, &floor, &deck, Meet::Joined, 0, 0);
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
        let roots: HashSet<usize> = on_deck.iter().map(|&k| root(&mut group, k)).collect();
        assert_eq!(roots.len(), 1, "the deck walks as one");
        assert!(!w.faces.iter().any(|(_, m)| *m == 17), "the deep water just under the deck is in a creature's way there");
    }

    fn inside(t: &[[f32; 3]; 3], x: f32, y: f32) -> bool {
        let s = |a: [f32; 3], b: [f32; 3]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let (d1, d2, d3) = (s(t[0], t[1]), s(t[1], t[2]), s(t[2], t[0]));
        (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0)
    }

    /// A dock out over a sloping bank, across several tiles: its bridge, and the ground's height at an area point.
    struct Dock {
        bridge: Bridge,
        ground: fn(f32, f32) -> f32,
    }

    /// Its area's tiles a side.
    const DOCK_TILES: usize = 4;

    impl Dock {
        fn new(from: [f32; 2], to: [f32; 2], width: f32, z: [f32; 2], ground: fn(f32, f32) -> f32) -> Dock {
            Dock { bridge: Bridge { from, to, line: heightmap::Line::of(from, &[], to), width, z, ..bridge() }, ground }
        }

        /// The deck where it is over walkable ground, as [`Pressed::over_ground`] has it.
        fn over(&self, x: f32, y: f32) -> Option<f32> {
            self.bridge.deck_at(x, y).filter(|d| d - (self.ground)(x, y) > OVER)
        }

        /// Tile (tx, ty)'s floor and deck layers as an export writes them, and whether it is stacked.
        fn layers(&self, tx: usize, ty: usize) -> (Walk, Walk, bool) {
            let deck_at = |x: f32, y: f32| self.bridge.deck_at(x, y);
            let mesh = |point: &(dyn Fn(f32, f32, f32) -> (f32, bool) + Sync), deck: &(dyn Fn(f32, f32) -> bool + Sync)| {
                super::super::plan::walkmesh_walled(tx, ty, point, deck, &|_| false, 0.0)
            };
            let rests = |x: f32, y: f32| deck_at(x, y).filter(|_| self.over(x, y).is_none());
            let floor = mesh(&|x, y, _| (rests(x, y).unwrap_or_else(|| (self.ground)(x, y)), false), &|x, y| rests(x, y).is_some());
            let deck = mesh(&|x, y, _| (deck_at(x, y).unwrap_or_else(|| (self.ground)(x, y)), false), &|x, y| deck_at(x, y).is_some());
            let (mut low, mut high) = (f32::MIN, f32::MAX);
            for (x, y) in points(tx, ty) {
                if let Some(d) = self.over(x, y) {
                    (low, high) = (low.max((self.ground)(x, y)), high.min(d));
                }
            }
            let bridges = [self.bridge.clone()];
            let deck = deck.shut_below((low + high) / 2.0, |w, f| {
                let ([x, y, _], b) = deck_over(&bridges, 0.0, w, f, tx, ty);
                if b.is_some() { self.over(x, y).is_none() } else { ahead(&bridges, (self.ground)(x, y), x, y) }
            });
            (floor.simplified(), deck.simplified(), low > f32::MIN)
        }

        /// Every tile: (its placed walkmesh, its deck layer if stacked).
        fn placed(&self) -> Vec<(Walk, Option<Walk>)> {
            let unwalked = [MAT_NONWALK, 17].into_iter().collect();
            (0..DOCK_TILES * DOCK_TILES)
                .map(|i| {
                    let (tx, ty) = (i % DOCK_TILES, i / DOCK_TILES);
                    let (floor, deck, stacked) = self.layers(tx, ty);
                    if !stacked {
                        return (floor, None);
                    }
                    (placed_on(std::slice::from_ref(&self.bridge), 0.0, &unwalked, &floor, &deck, Meet::Joined, tx, ty), Some(deck))
                })
                .collect()
        }
    }

    /// Docks over banks: straight and slanting over the tiles, level and sloped, over banks steep and gentle, along and across them.
    fn docks() -> &'static [(Dock, Vec<(Walk, Option<Walk>)>)] {
        static DOCKS: std::sync::LazyLock<Vec<(Dock, Vec<(Walk, Option<Walk>)>)>> = std::sync::LazyLock::new(|| {
            let docks = banks();
            let placed = crate::generator::plan::in_parallel_on(docks.len(), &docks.iter().collect::<Vec<_>>(), Dock::placed);
            docks.into_iter().zip(placed).collect()
        });
        &DOCKS
    }

    fn banks() -> Vec<Dock> {
        let bank = |x: f32, y: f32| 4.0 - 0.3 * (x - 9.0 - 0.35 * (y - 15.0)).clamp(0.0, 20.0);
        let rough = |x: f32, y: f32| 4.0 - 0.22 * (x - 7.0).clamp(0.0, 24.0) + 0.25 * (x * 0.9).sin() * (y * 0.7).cos();
        let side = |x: f32, y: f32| 4.0 - 0.25 * (y - 10.0).clamp(0.0, 14.0) - 0.05 * (x - 6.0).max(0.0);
        vec![
            Dock::new([6.0, 15.0], [36.0, 15.0], 4.0, [4.0, 3.2], bank),
            Dock::new([6.3, 13.1], [35.0, 18.9], 3.4, [4.1, 3.4], bank),
            Dock::new([5.0, 22.2], [33.0, 12.4], 5.0, [4.0, 4.0], rough),
            Dock::new([4.0, 11.6], [36.0, 14.7], 4.4, [4.0, 3.3], side),
        ]
    }

    /// The walkable corners of `w`'s faces.
    fn walkable(w: &Walk) -> Vec<[[f32; 3]; 3]> {
        w.faces.iter().filter(|(_, m)| *m != MAT_NONWALK).map(|(f, _)| f.map(|v| w.verts[v as usize])).collect()
    }

    /// The heights of the triangles `t` over (x, y).
    fn heights(t: &[[[f32; 3]; 3]], x: f32, y: f32) -> Vec<f32> {
        t.iter().filter(|t| inside(t, x, y)).map(|t| plane_z(t, x, y)).collect()
    }

    /// Points 0.25 m apart on a stacked tile's deck, and those with no walkable face of the placed tile within 0.3 m of its height.
    fn holes((d, tiles): &(Dock, Vec<(Walk, Option<Walk>)>)) -> (usize, usize) {
        let (mut all, mut holes) = (0, 0);
        for (i, (placed, deck)) in tiles.iter().enumerate() {
            let Some(deck) = deck else { continue };
            let (placed, deck) = (walkable(placed), walkable(deck));
            for k in 0..40 * 40 {
                let (x, y) = ((k % 40) as f32 * 0.25 - 4.873, (k / 40) as f32 * 0.25 - 4.871);
                let area = ((i % DOCK_TILES) as f32 * TILE + x + TILE / 2.0, (i / DOCK_TILES) as f32 * TILE + y + TILE / 2.0);
                let Some(z) = d.bridge.deck_at(area.0, area.1) else { continue };
                if heights(&deck, x, y).iter().any(|h| (h - z).abs() < 0.1) {
                    all += 1;
                    holes += usize::from(!heights(&placed, x, y).iter().any(|h| (h - z).abs() < 0.3));
                }
            }
        }
        (all, holes)
    }

    /// The tiles `walks`, for the client's straight-line test.
    fn area_of(walks: &[&Walk]) -> crate::sim::Area {
        let tile = |w: &&Walk| crate::sim::TileInput {
            verts: w.verts.clone(),
            faces: w.faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect(),
            letter: 'A',
            pn_orient: 0,
            orient: 0,
            level: 0,
        };
        crate::sim::Area::new(DOCK_TILES as i32, DOCK_TILES as i32, walks.iter().map(tile).collect(), 5.0)
    }

    /// Straight lines between points of the bank past the dock's end and of its deck, both ways: those a creature on the deck layer
    /// walks, and those of them the client passes on the placed tiles.
    fn clicks((d, tiles): &(Dock, Vec<(Walk, Option<Walk>)>)) -> (usize, usize) {
        let placed = area_of(&tiles.iter().map(|(w, _)| w).collect::<Vec<_>>());
        let deck = area_of(&tiles.iter().map(|(w, deck)| deck.as_ref().unwrap_or(w)).collect::<Vec<_>>());
        let passes = |area: &crate::sim::Area, p: (f32, f32), q: (f32, f32)| {
            let query = crate::sim::Query::player(p, q);
            crate::sim::area::Planner::new(area, &query, false).test_direct_line(p.0, p.1, q.0, q.1, query.rad, query.hgt) == 1
        };
        let (b, t) = (&d.bridge, d.bridge.line.tangent(0.0));
        let at = |along: f32, across: f32| (b.from[0] + t[0] * along - t[1] * across, b.from[1] + t[1] * along + t[0] * across);
        let across = |k: usize| (k % 4) as f32 * 0.7 - 1.06;
        let (mut walked, mut passed) = (0, 0);
        for bank in 0..12 {
            let from = at(-0.4 - 0.31 * (bank / 4) as f32, across(bank));
            for deck_at in 0..60 {
                let to = at(1.0 + (b.length() - 2.0) * (deck_at / 4) as f32 / 14.0, across(deck_at));
                for (p, q) in [(from, to), (to, from)] {
                    if passes(&deck, p, q) {
                        walked += 1;
                        passed += usize::from(passes(&placed, p, q));
                    }
                }
            }
        }
        (walked, passed)
    }

    #[test]
    fn a_dock_over_a_sloping_bank_has_no_holes_in_its_deck() {
        let found: Vec<_> = docks().iter().map(holes).collect();
        assert!(found.iter().all(|(all, holes)| *all > 500 && *holes == 0), "(points, holes) by dock: {found:?}");
    }

    #[test]
    fn a_straight_click_from_the_bank_reaches_a_docks_deck() {
        let found: Vec<_> = docks().iter().map(clicks).collect();
        assert!(
            found.iter().all(|(walked, passed)| *walked > 1000 && walked == passed),
            "(clicks a creature walks, passed) by dock: {found:?}"
        );
    }

    /// No edge of three walkable faces (the client keeps one pair of them), no two walkable faces less than [`OVER`] apart over
    /// each other, no walkable vertex inside another's edge.
    #[test]
    fn a_docks_placed_walkmesh_is_one_floor_at_each_height() {
        for (k, (_, tiles)) in docks().iter().enumerate() {
            for (i, (w, _)) in tiles.iter().enumerate().filter(|(_, (_, deck))| deck.is_some()) {
                let mut edges = HashMap::new();
                for (f, _) in w.faces.iter().filter(|(_, m)| *m != MAT_NONWALK) {
                    for e in 0..3 {
                        *edges.entry((f[e].min(f[(e + 1) % 3]), f[e].max(f[(e + 1) % 3]))).or_insert(0) += 1;
                    }
                }
                assert!(edges.values().all(|&n| n <= 2), "dock {k}, tile {i}: an edge of three walkable faces");
                let walk = walkable(w);
                for p in 0..80 * 80 {
                    let (x, y) = ((p % 80) as f32 * 0.125 - 4.937, (p / 80) as f32 * 0.125 - 4.933);
                    let mut z = heights(&walk, x, y);
                    z.sort_by(f32::total_cmp);
                    assert!(z.windows(2).all(|z| z[1] - z[0] > OVER - 0.05), "dock {k}, tile {i}: walkable at ({x}, {y}) {z:?}");
                }
            }
        }
    }

    #[test]
    fn triangles_touching_at_an_edge_do_not_overlap() {
        let a = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(!overlap(&a, &[[1.0, 0.0, 5.0], [0.0, 1.0, 5.0], [1.0, 1.0, 5.0]]));
        assert!(overlap(&a, &[[0.2, 0.2, 5.0], [2.0, 0.2, 5.0], [0.2, 2.0, 5.0]]));
    }
}
