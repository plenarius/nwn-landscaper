// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Stacked tiles for NWNX WalkLayers (plenarius/unified, `Plugins/WalkLayers`): a bridge's deck over lower ground, walked over and
//! under at once. The engine finds heights and plans paths in 2D, so the plugin swaps in a walkmesh of one layer by a creature's
//! height. The area places a tile with every layer (what clients draw and click on); the tileset also holds a tile for each layer,
//! never placed, each with its layer's walkmesh and its own path node; [`config`] says which, in `<area>.jui` in the hak.
//!
//! The floor layer is the area plan's tile as it is. The deck layer is the ground with the deck pressed into it (its height where
//! the deck is over it), so the deck and the rims it rests on are one walkmesh, cut like any other tile. Its path nodes are chosen
//! with every other tile held as the plan has it, so its seams agree with theirs; and every tile the deck comes [`NEAR`] is
//! stacked, so no seam with an unstacked tile changes.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use super::plan::{Walk, area_plan, plan_digest, plan_rounds_with, sim_area_of, simulate_all, walkmesh_on};
use super::{MAT_NONWALK, TILE, WALKABLE_NZ, aabb_body, blocked, height, mdl, num, tile_level, tile_name, tiles_x, tiles_y, transition};
use crate::heightmap::{self, Bridge};

/// How near (m) a deck may come to a tile for it to be stacked: past the walkmesh samples beside the deck, whose faces the deck
/// changes too.
const NEAR: f32 = 1.25;
/// A deck this far (m) over the ground under it is a layer of its own; nearer, it rests on the ground.
const OVER: f32 = 0.5;
/// Less room (m) than this under a deck and creatures under it would stand in it: said in the export.
const HEADROOM: f32 = 2.5;
/// The deck's thickness (m), drawn.
const THICK: f32 = 0.4;
/// The deck's texture (the base game's planks) and walkmesh surface (surfacemat.2da: wood).
const PLANKS: &str = "tin01_plank";
const MAT_WOOD: u32 = 5;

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
}

/// The loaded area's bridges.
fn bridges() -> Vec<Bridge> {
    heightmap::current().map_or_else(Vec::new, |h| h.bridges.clone())
}

/// The highest deck over area point (x, y), if any.
fn deck_at(bridges: &[Bridge], x: f32, y: f32) -> Option<f32> {
    bridges.iter().filter_map(|b| b.deck_at(x, y)).reduce(f32::max)
}

/// Points 0.3125 m apart over tile (tx, ty), `pad` metres beyond it each way (area metres).
fn points(tx: usize, ty: usize, pad: f32) -> impl Iterator<Item = (f32, f32)> {
    let step = 0.3125;
    let n = ((TILE + 2.0 * pad) / step).round() as usize;
    let (x0, y0) = (tx as f32 * TILE - pad, ty as f32 * TILE - pad);
    (0..=n).flat_map(move |j| (0..=n).map(move |i| (x0 + i as f32 * step, y0 + j as f32 * step)))
}

/// The tiles a deck comes [`NEAR`].
fn stacked(bridges: &[Bridge]) -> Vec<usize> {
    (0..tiles_x() * tiles_y())
        .filter(|&i| points(i % tiles_x(), i / tiles_x(), NEAR).any(|(x, y)| deck_at(bridges, x, y).is_some()))
        .collect()
}

/// The area's stacked tiles, None without bridges; worked out once a plan.
pub(crate) fn layers() -> Option<Arc<Layers>> {
    type Plan = Arc<(Vec<Walk>, Vec<(char, u8)>)>;
    static CACHE: Mutex<Option<(Plan, Option<Arc<Layers>>)>> = Mutex::new(None);
    let bridges = bridges();
    if bridges.is_empty() {
        return None;
    }
    let plan = area_plan();
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((p, l)) = cache.as_ref()
        && Arc::ptr_eq(p, &plan)
    {
        return l.clone();
    }
    let l = plan_layers(&bridges, &plan.0, &plan.1).map(Arc::new);
    *cache = Some((plan, l.clone()));
    l
}

/// [`layers`] of the plan given.
fn plan_layers(bridges: &[Bridge], walks: &[Walk], nodes: &[(char, u8)]) -> Option<Layers> {
    let tiles = stacked(bridges);
    if tiles.is_empty() {
        return None;
    }
    let w = tiles_x();
    if let Some(&i) = tiles.iter().find(|&&i| crate::keep::kept(i % w, i / w).is_some()) {
        eprintln!("  bridge: tile ({}, {}) is an original tile kept as it was: no stacked tiles", i % w, i / w);
        return None;
    }
    let ground = |x: f32, y: f32| deck_at(bridges, x, y).unwrap_or_else(|| height(x, y));
    let blocks = |x: f32, y: f32| deck_at(bridges, x, y).is_none() && blocked(x, y);
    let mut deck: Vec<Walk> = walks.to_vec();
    let mut kept: Vec<Option<(Walk, char, u8)>> = walks.iter().zip(nodes).map(|(w, n)| Some((w.clone(), n.0, n.1))).collect();
    let split: Vec<f32> = tiles.iter().map(|&i| split_of(bridges, i % w, i / w)).collect();
    for (&i, &z) in tiles.iter().zip(&split) {
        // (Nothing walkable of the floor layer: the ground under the split is shut, the canyon floor beside the deck too.)
        deck[i] = walkmesh_on(i % w, i / w, &ground, &blocks).shut_below(z);
        kept[i] = None;
    }
    let deck_nodes = plan_rounds_with(&mut deck, &kept);
    // From the ground 3 m beyond each end to 3 m beyond the other, as a creature on the deck layer plans it.
    let ends: Vec<_> = bridges
        .iter()
        .map(|b| {
            let (dx, dy) = (b.to[0] - b.from[0], b.to[1] - b.from[1]);
            let k = 3.0 / dx.hypot(dy);
            ((b.from[0] - dx * k, b.from[1] - dy * k), (b.to[0] + dx * k, b.to[1] + dy * k))
        })
        .collect();
    let routes = simulate_all(&sim_area_of(&deck, &deck_nodes), plan_digest(&deck, &deck_nodes), &ends, i64::MAX);
    let crossed = ends.iter().zip(&routes).map(|((_, to), r)| (r.end.0 - to.0).hypot(r.end.1 - to.1) < 1.5).collect();
    let deck = tiles.iter().map(|&i| (deck[i].clone(), deck_nodes[i])).collect();
    Some(Layers { tiles, deck, split, crossed })
}

/// The z between tile (tx, ty)'s layers, over its base: halfway between the highest ground a creature stands on under its deck
/// and the deck's lowest over it.
fn split_of(bridges: &[Bridge], tx: usize, ty: usize) -> f32 {
    let base = tile_level(tx, ty) as f32 * transition();
    // (Ground a creature stands on: no steeper than the walkmesh's slope limit; a cliff under the deck's end is not.)
    let s = 0.3125;
    let level = |x: f32, y: f32| {
        let steep = ((height(x + s, y) - height(x - s, y)).abs()).max((height(x, y + s) - height(x, y - s)).abs()) / (2.0 * s);
        steep < (1.0 - WALKABLE_NZ * WALKABLE_NZ).sqrt() / WALKABLE_NZ
    };
    let (mut floor, mut deck, mut lowest, mut cramped) = (f32::MIN, f32::MAX, f32::MAX, false);
    for (x, y) in points(tx, ty, 0.0) {
        if let Some(d) = deck_at(bridges, x, y) {
            lowest = lowest.min(d);
            let g = height(x, y);
            if d - g > OVER && level(x, y) {
                floor = floor.max(g);
                deck = deck.min(d);
                cramped |= d - g < HEADROOM;
            }
        }
    }
    if deck == f32::MAX {
        // Nothing to stand on under it here: the deck layer from 1 m under it.
        let lowest = if lowest == f32::MAX { bridges.iter().map(|b| b.z[0].min(b.z[1])).fold(f32::MAX, f32::min) } else { lowest };
        return lowest - 1.0 - base;
    }
    if cramped {
        eprintln!("  bridge over tile ({tx}, {ty}): less than {HEADROOM} m under the deck in places");
    }
    (floor + deck) / 2.0 - base
}

/// Whether face `f` of tile (tx, ty)'s walkmesh `w` lies on a deck, clear of the ground under it.
fn on_deck(bridges: &[Bridge], w: &Walk, f: [u32; 3], tx: usize, ty: usize) -> bool {
    let base = tile_level(tx, ty) as f32 * transition();
    let (ox, oy) = (tx as f32 * TILE + TILE / 2.0, ty as f32 * TILE + TILE / 2.0);
    let c = f.map(|v| w.verts[v as usize]);
    let (x, y, z) =
        ((c[0][0] + c[1][0] + c[2][0]) / 3.0 + ox, (c[0][1] + c[1][1] + c[2][1]) / 3.0 + oy, (c[0][2] + c[1][2] + c[2][2]) / 3.0);
    deck_at(bridges, x, y).is_some_and(|d| (d - base - z).abs() < 0.25 && d - height(x, y) > OVER)
}

/// The deck layer's walkmesh with its surfaces (`surfaced` before): the deck's walkable faces wood.
pub(super) fn wooden(mut w: Walk, tx: usize, ty: usize) -> Walk {
    let bridges = bridges();
    let on: Vec<bool> = w.faces.iter().map(|(f, _)| on_deck(&bridges, &w, *f, tx, ty)).collect();
    for ((_, m), on) in w.faces.iter_mut().zip(on) {
        if on && *m != MAT_NONWALK {
            *m = MAT_WOOD;
        }
    }
    w
}

/// The placed tile's walkmesh: the floor layer's, and the deck layer's faces on the deck.
pub(super) fn placed(floor: &Walk, deck: &Walk, tx: usize, ty: usize) -> Walk {
    let bridges = bridges();
    let mut verts = floor.verts.clone();
    let mut faces = floor.faces.clone();
    let mut at = std::collections::HashMap::new();
    for (f, m) in &deck.faces {
        if on_deck(&bridges, deck, *f, tx, ty) {
            let f = f.map(|v| {
                *at.entry(v).or_insert_with(|| {
                    verts.push(deck.verts[v as usize]);
                    verts.len() as u32 - 1
                })
            });
            faces.push((f, *m));
        }
    }
    Walk::new(verts, faces)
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

/// The decks over tile (tx, ty), drawn: a plank slab, cut at the tile's edges. `origin`: the tile's (0, 0, 0) in the area.
pub(super) fn deck_nodes(name: &str, tx: usize, ty: usize, origin: [f32; 3]) -> String {
    let mut s = String::new();
    let (x0, y0) = (tx as f32 * TILE, ty as f32 * TILE);
    for (k, b) in bridges().iter().enumerate() {
        let poly = clip(b.outline().to_vec(), [x0, y0, x0 + TILE, y0 + TILE]);
        if poly.len() < 3 {
            continue;
        }
        let g = slab(&poly, [x0, y0, x0 + TILE, y0 + TILE], origin);
        mdl::trimesh(&mut s, &format!("{name}_br{k}"), name, PLANKS, &g, &g.tris, |v| [(v[0] + origin[0]) / 2.0, (v[1] + origin[1]) / 2.0]);
    }
    s
}

/// `poly` (x, y, z; z flat or sloping evenly) cut to the rectangle `[x0, y0, x1, y1]` (Sutherland-Hodgman).
fn clip(mut poly: Vec<[f32; 3]>, r: [f32; 4]) -> Vec<[f32; 3]> {
    // Each side: which coordinate, the limit, and whether inside is below it.
    for (axis, limit, below) in [(0, r[0], false), (0, r[2], true), (1, r[1], false), (1, r[3], true)] {
        let inside = |p: &[f32; 3]| if below { p[axis] <= limit } else { p[axis] >= limit };
        let mut out = Vec::new();
        for k in 0..poly.len() {
            let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
            if inside(&a) {
                out.push(a);
            }
            if inside(&a) != inside(&b) {
                let t = (limit - a[axis]) / (b[axis] - a[axis]);
                out.push(std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t));
            }
        }
        poly = out;
        if poly.is_empty() {
            break;
        }
    }
    poly
}

/// A slab under the convex outline `poly` (area metres): its top, bottom, and sides where it is not cut by the tile's edge `r`;
/// tile-centred about `origin`.
fn slab(poly: &[[f32; 3]], r: [f32; 4], origin: [f32; 3]) -> mdl::Grid {
    let local = |p: [f32; 3], dz: f32| [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2] + dz];
    let mut g = mdl::Grid { verts: Vec::new(), tris: Vec::new() };
    let tri = |g: &mut mdl::Grid, t: [[f32; 3]; 3], up: [f32; 3]| {
        let n = super::face_normal(t);
        let t = if n[0] * up[0] + n[1] * up[1] + n[2] * up[2] < 0.0 { [t[0], t[2], t[1]] } else { t };
        let k = g.verts.len() as u32;
        g.verts.extend(t);
        g.tris.push([k, k + 1, k + 2]);
    };
    // (3 cm over the walkmesh, so the ground it rests on does not show through.)
    let (top, bottom): (Vec<_>, Vec<_>) = poly.iter().map(|&p| (local(p, 0.03), local(p, 0.03 - THICK))).unzip();
    for k in 1..poly.len() - 1 {
        tri(&mut g, [top[0], top[k], top[k + 1]], [0.0, 0.0, 1.0]);
        tri(&mut g, [bottom[0], bottom[k], bottom[k + 1]], [0.0, 0.0, -1.0]);
    }
    let centre = poly.iter().fold([0.0f32; 2], |c, p| [c[0] + p[0] / poly.len() as f32, c[1] + p[1] / poly.len() as f32]);
    let on_edge = |a: [f32; 3], b: [f32; 3]| {
        (0..2).any(|c| (a[c] - r[c]).abs() < 1e-3 && (b[c] - r[c]).abs() < 1e-3)
            || (0..2).any(|c| (a[c] - r[c + 2]).abs() < 1e-3 && (b[c] - r[c + 2]).abs() < 1e-3)
    };
    for k in 0..poly.len() {
        let j = (k + 1) % poly.len();
        if on_edge(poly[k], poly[j]) {
            continue;
        }
        let mid = [(poly[k][0] + poly[j][0]) / 2.0 - centre[0], (poly[k][1] + poly[j][1]) / 2.0 - centre[1], 0.0];
        tri(&mut g, [top[k], top[j], bottom[j]], mid);
        tri(&mut g, [top[k], bottom[j], bottom[k]], mid);
    }
    g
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
        Bridge { from: [16.0, 25.0], to: [44.0, 25.0], width: 4.0, z: [8.0, 8.0] }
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
    fn a_deck_cut_at_a_tile_keeps_its_slope_and_sides_off_the_cut() {
        let b = Bridge { z: [8.0, 4.0], ..bridge() };
        let poly = clip(b.outline().to_vec(), [20.0, 20.0, 30.0, 30.0]);
        assert_eq!(poly.len(), 4);
        for p in &poly {
            assert!((20.0..=30.0).contains(&p[0]) && (23.0..=27.0).contains(&p[1]));
            assert!((p[2] - b.deck_at(p[0].clamp(16.01, 43.99), 25.0).unwrap()).abs() < 1e-3, "{p:?}");
        }
        // Top and bottom 2 triangles each, the two long sides 2 each; the cut ends none.
        let g = slab(&poly, [20.0, 20.0, 30.0, 30.0], [25.0, 25.0, 0.0]);
        assert_eq!(g.tris.len(), 8);
        let up = g.tris.iter().filter(|t| super::super::face_normal(t.map(|v| g.verts[v as usize]))[2] > 0.9).count();
        assert_eq!(up, 2, "the top faces up");
    }
}
