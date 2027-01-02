// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Placeables baked into the terrain: the editor's objects, their models' triangles copied into the tiles (clipped at tile edges, each
//! tile its share, textures referenced by name), their walkmesh footprints made ground nothing can walk on (so the path-node planner
//! and the simulator see them), and their triangles casting shadows (occluders.rs). A baked object with a walkable top gives the
//! walkmesh its surfaces instead ([`Scene::top_at`]): where its top covers the ground, the top is walked on.

use std::sync::{Arc, RwLock};

use anyhow::Result;

use crate::heightmap::Object;
use crate::models::{self, Flat};

/// An object placed: its model's flattened triangles and footprint, in area metres.
pub struct Placed {
    /// Three positions a triangle.
    pub positions: Vec<[f32; 3]>,
    /// Each position's texture coordinates.
    pub uvs: Vec<[f32; 2]>,
    /// Each position's normal, turned as it stands; empty when its model gives none ([`Flat::normals`]).
    pub normals: Vec<[f32; 3]>,
    /// How much moss grows at each position (0 to 1; less than 0: rust); empty: none ([`Flat::moss`]).
    pub moss: Vec<f32>,
    /// The soil on a wall at each position; empty: none ([`Flat::soil`]).
    pub soil: Vec<[f32; 2]>,
    /// How much brighter (percent) each group is than its texture; empty: as it is ([`Flat::tones`]).
    pub tones: Vec<i16>,
    /// (texture, first triangle, count, transparency hint).
    pub groups: Vec<(String, usize, usize, u32)>,
    /// Each group's self-illumination colour; empty: none glows.
    pub glow: Vec<[f32; 3]>,
    /// The triangles it covers on the ground (x, y): where it blocks walking or casts its patch.
    pub footprint: Vec<[[f32; 2]; 3]>,
    /// Its bounding box's low corner (area metres).
    pub min: [f32; 3],
    /// Its bounding box's high corner (area metres).
    pub max: [f32; 3],
    /// Baked: its shadows and shade are the export's (occluders.rs, object_shade.rs) and its triangles go into the tiles, unless
    /// it is [`Placed::placeable`] (else an object: footprint only).
    pub baked: bool,
    /// Written as a placeable, the game drawing its model: set so in the editor (not baked), or a tree under Trees as
    /// placeables ([`is_tree`]), which keeps its baked shadows.
    pub placeable: bool,
    /// Standing on the halo, beyond the area's edge (the neighbour's): drawn in the edge scenery and casting shadows, never in a
    /// tile or blocking.
    pub halo: bool,
    /// Its model draws its own sun shadow ([`own_shadow`]): the shade maps leave its sun shadow out and keep a light sky shade.
    pub own_shadow: bool,
    /// Its model and placement, for the shadow cache.
    pub what: String,
    /// A digest of its model's triangles, texture coordinates and textures ([`model_digest`]), for the shadow cache: the same
    /// name may be another model after a hak changes.
    pub model: [u8; 20],
}

/// A digest of what of model `f` casts a shadow: its triangles, their texture coordinates, and each group's texture and
/// transparency.
pub fn model_digest(f: &Flat) -> [u8; 20] {
    use sha1::Digest;
    let mut h = sha1::Sha1::new();
    for p in f.positions.iter().flatten() {
        h.update(p.to_le_bytes());
    }
    for u in f.uvs.iter().flatten() {
        h.update(u.to_le_bytes());
    }
    for ((texture, first, count), hint) in f.groups.iter().zip(&f.transparency) {
        h.update(texture.as_bytes());
        h.update([0]);
        for v in [*first as u64, *count as u64, u64::from(*hint)] {
            h.update(v.to_le_bytes());
        }
    }
    h.finalize().into()
}

/// Whether any of `corners` has moss, rust or soil on it (a wall's [`Placed::moss`] and [`Placed::soil`]), which its own shader draws.
pub fn grown(moss: &[f32], soil: &[[f32; 2]], corners: std::ops::Range<usize>) -> bool {
    moss.get(corners.clone()).is_some_and(|m| m.iter().any(|v| *v != 0.0))
        || soil.get(corners).is_some_and(|s| s.iter().any(|v| v[0] > 0.0))
}

/// The most a model leans (radians, about 14 degrees) and still blocks where its walkmesh lies: past it, what blocks is the outline
/// of what stands within a person's height.
const LEANS: f32 = 0.25;
/// How far up (m) a model tilted past [`LEANS`] is in the way.
const IN_THE_WAY: f32 = 2.0;

/// Model `f` as object `o` tilts it about its foot, as the game does (Moonglow's `mg_preview::visual_turn`); None: upright, or an import's
/// fixed part, which has no foot of its own.
fn tilted(o: &Object, f: &Flat) -> Option<Flat> {
    if o.tilt == [0.0; 2] || f.fixed {
        return None;
    }
    let turn = glam::Mat3::from_rotation_x(o.tilt[0]) * glam::Mat3::from_rotation_y(o.tilt[1]);
    let at = |p: [f32; 3]| (turn * glam::Vec3::from_array(p)).to_array();
    let mut f = f.clone();
    f.mesh.positions.iter_mut().for_each(|p| *p = at(*p));
    f.normals.iter_mut().for_each(|n| *n = at(*n));
    (f.mesh.min, f.mesh.max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in &f.mesh.positions {
        for k in 0..3 {
            f.mesh.min[k] = f.mesh.min[k].min(p[k]);
            f.mesh.max[k] = f.mesh.max[k].max(p[k]);
        }
    }
    let lean = turn.z_axis.z.clamp(-1.0, 1.0).acos();
    if lean <= LEANS {
        f.mesh.footprint.iter_mut().flatten().for_each(|p| {
            let q = at([p[0], p[1], 0.0]);
            *p = [q[0], q[1]];
        });
    } else if !f.mesh.footprint.is_empty() {
        let high = IN_THE_WAY / o.scale.max(1e-3);
        let mut hull: Vec<[f32; 2]> = f.mesh.positions.iter().filter(|p| (0.0..=high).contains(&p[2])).map(|p| [p[0], p[1]]).collect();
        hull.extend([0.0, high].into_iter().flat_map(|z| section(&f.mesh.positions, z)));
        let hull = convex_hull(hull);
        f.mesh.footprint = (2..hull.len()).map(|k| [hull[0], hull[k - 1], hull[k]]).collect();
    }
    Some(f)
}

fn place(o: &Object, f: &Flat, model: [u8; 20]) -> Placed {
    let (s, c) = o.bearing.sin_cos();
    let at = |p: [f32; 3]| {
        let (x, y, z) = (p[0] * o.scale, p[1] * o.scale, p[2] * o.scale);
        [o.x + c * x - s * y, o.y + s * x + c * y, o.z + z]
    };
    let positions: Vec<[f32; 3]> = f.positions.iter().map(|p| at(*p)).collect();
    // (Scaled alike every way, so only turned.)
    let normals = if f.normals.len() == f.positions.len() {
        f.normals.iter().map(|n| [c * n[0] - s * n[1], s * n[0] + c * n[1], n[2]]).collect()
    } else {
        Vec::new()
    };
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    for p in &positions {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    let footprint = f
        .footprint
        .iter()
        .map(|t| {
            t.map(|p| {
                let q = at([p[0], p[1], 0.0]);
                [q[0], q[1]]
            })
        })
        .collect();
    let groups = f.groups.iter().zip(&f.transparency).map(|((t, a, n), h)| (t.clone(), *a, *n, *h)).collect();
    let mut what = format!("{}:{}:{}:{}:{}:{}", o.model, o.x, o.y, o.z, o.bearing, o.scale);
    if o.tilt != [0.0; 2] {
        what += &format!(":{:?}", o.tilt);
    }
    if let Some(a) = o.age {
        what += &format!(":{a:?}");
    }
    Placed {
        positions,
        uvs: f.uvs.clone(),
        normals,
        moss: f.moss.clone(),
        soil: f.soil.clone(),
        tones: f.tones.clone(),
        groups,
        glow: f.glow.clone(),
        footprint,
        min,
        max,
        baked: o.baked,
        placeable: !o.baked,
        halo: false,
        own_shadow: own_shadow(f, model),
        what,
        model,
    }
}

/// Whether model `f` (digest `model`) draws its own sun shadow: one of its meshes' materials runs a fragment shader the project
/// names in `LANDSCAPER_OWN_SHADOW_SHADERS` ([`crate::config::own_shadow_shaders`]). A shadow painted for the game's fixed sun
/// would point another way than the one it draws.
fn own_shadow(f: &Flat, model: [u8; 20]) -> bool {
    static SEEN: std::sync::Mutex<Option<(Vec<String>, std::collections::HashMap<[u8; 20], bool>)>> = std::sync::Mutex::new(None);
    let shaders = crate::config::own_shadow_shaders();
    if shaders.is_empty() {
        return false;
    }
    let mut seen = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if seen.as_ref().is_none_or(|(s, _)| *s != shaders) {
        *seen = Some((shaders.clone(), std::collections::HashMap::new()));
    }
    let Some((_, by_model)) = seen.as_mut() else { return false };
    *by_model.entry(model).or_insert_with(|| {
        let Ok(game) = models::game() else { return false };
        // (A mesh names its material, or its texture is one: an MTR of that name.)
        let names = f.materials.iter().flatten().chain(f.groups.iter().map(|g| &g.0));
        names.filter_map(|m| nwn_bake::texture::material(game, m)?.shader_fs).any(|s| shaders.contains(&s.to_ascii_lowercase()))
    })
}

/// The current terrain's objects placed, and an index of their footprints.
pub struct Scene {
    /// Every object, placed.
    pub objects: Vec<Placed>,
    /// Footprint triangles by 2 m cell.
    cells: std::collections::HashMap<(i32, i32), Vec<[[f32; 2]; 3]>>,
    /// Dry-stone walls' and fences' footprints by the same cells: thinner than the walkmesh's samples are apart, they block every
    /// face they touch ([`Scene::masonry_intersects`]).
    masonry_cells: std::collections::HashMap<(i32, i32), Vec<[[f32; 2]; 3]>>,
    /// The baked ones' triangles, for shadows.
    occluders: Option<crate::occluders::Occluders>,
    /// The area's lowest ground (m): how far below an object its shadow can fall.
    pub lowest: f32,
    /// The models that couldn't be read (sorted, each once): their objects stand with no triangles and block nothing.
    pub missing: Vec<String>,
    /// Walkable tops' triangles (area metres) by 2 m cell, each with its surfacemat.2da row.
    tops: std::collections::HashMap<(i32, i32), Vec<([[f32; 3]; 3], u32)>>,
    /// Walkable tops' footprints by 2 m cell: they block only where no top covers them.
    under: std::collections::HashMap<(i32, i32), Vec<[[f32; 2]; 3]>>,
    /// The footprints of the objects written as placeables, one list per object, at their height (area metres): the game tests a
    /// straight walk against a placeable's own walkmesh, whether or not it is solid in the editor, and the tiles' walkmesh has only
    /// what the ground's samples caught of it.
    pub placeable_walls: Vec<Vec<[[f32; 3]; 3]>>,
    /// Where those objects stand, east (x, area metres): the game's creature test on a line scans the area's objects by x.
    pub placeable_xs: Vec<f32>,
    serial: u64,
}

const CELL: f32 = 2.0;
static SCENE: RwLock<Option<Arc<Scene>>> = RwLock::new(None);

/// The objects of the loaded terrain (built once per load).
pub fn scene() -> Option<Arc<Scene>> {
    let hm = crate::heightmap::current()?;
    if let Some(s) = SCENE.read().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().filter(|s| s.serial == hm.serial) {
        return Some(s.clone());
    }
    let built = Arc::new(scene_of(&hm)?);
    *SCENE.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(built.clone());
    Some(built)
}

/// The objects of area `hm`, placed; None when it has none.
pub fn scene_of(hm: &crate::heightmap::Heightmap) -> Option<Scene> {
    // (an entrance's dressing after the area's own objects, so they keep their places: the generator matches them by index)
    let dressing: Vec<Object> = hm.entrances.iter().flat_map(crate::generator::entrance::dressing).collect();
    if hm.objects.is_empty()
        && hm.bridges.is_empty()
        && hm.walls.is_empty()
        && hm.halo_bridges.is_empty()
        && hm.cover.is_empty()
        && dressing.is_empty()
    {
        return None;
    }
    let ground = |x: f32, y: f32| (!hm.in_chasm(x, y)).then(|| hm.at(x, y));
    let list: std::borrow::Cow<'_, [Object]> =
        if dressing.is_empty() { (&hm.objects[..]).into() } else { [&hm.objects[..], &dressing[..]].concat().into() };
    let mut built = build(&list, hm.serial, area_of(hm), hm.halo.is_some(), hm.export_settings().tree_placeables, &ground);
    if !(hm.bridges.is_empty() && hm.halo_bridges.is_empty()) {
        add_bridges(&mut built, hm.bridges.iter().chain(&hm.halo_bridges), &|x, y| (!hm.in_chasm(x, y)).then(|| hm.at(x, y)), area_of(hm));
    }
    if !hm.walls.is_empty() {
        add_walls(&mut built, &hm.walls, &ground, area_of(hm), hm.reach());
    }
    add_cover(&mut built, hm);
    built.lowest = hm.data.iter().copied().fold(f32::MAX, f32::min);
    Some(built)
}

/// The loaded objects' models that can't be read (sorted, each once): an area from another install or the web demo may use
/// models this one lacks, which then block nothing and are left out of the tiles.
pub fn missing() -> Vec<String> {
    scene().map_or_else(Vec::new, |s| s.missing.clone())
}

/// The area's size in metres, east and north.
fn area_of(hm: &crate::heightmap::Heightmap) -> [f32; 2] {
    hm.size()
}

/// The cells of size `cell` from `lo` to `hi` metres, no further than a cell beyond the area's `size` either way: nothing
/// outside it asks whether a footprint blocks it or what stands over it, so a large footprint costs no more than the area does.
fn cells_between(lo: f32, hi: f32, cell: f32, size: f32) -> std::ops::RangeInclusive<i32> {
    ((lo.max(-cell) / cell).floor() as i32)..=((hi.min(size + cell) / cell).floor() as i32)
}

/// `halo`: the area has one, so an object standing beyond its edge is the halo's ([`Placed::halo`]). `trees`: Trees as placeables.
/// An object whose model can't be read stays in the list as one with no triangles (the generator matches objects to the area's by
/// index), and its model is named in [`Scene::missing`].
/// `ground`: the area's height at a point, for objects sunk into it ([`sunk_footprint`]).
fn build(list: &[Object], serial: u64, area: [f32; 2], halo: bool, trees: bool, ground: &Ground<'_>) -> Scene {
    let game = models::game();
    build_with(list, serial, area, halo, trees, ground, &|model| {
        game.as_ref().map_err(|e| anyhow::anyhow!("{e:#}")).and_then(|g| models::flat(g, model)).map(|f| with_ground_then(model, f))
    })
}

/// Imported fixed part `f` (model `model`, `@import:<name>:<xxyy>`) with its footprint's ground as imported, found again from its
/// import's original when its file kept none ([`crate::import::as_imported`]). Any other model as it is.
fn with_ground_then(model: &str, f: Arc<Flat>) -> Arc<Flat> {
    if !f.fixed || f.footprint_ground.len() == f.footprint.len() {
        return f;
    }
    let Some((name, key)) = model.strip_prefix(crate::paint::IMPORT).and_then(|r| r.split_once(':')) else { return f };
    let Some(found) = crate::import::as_imported(&name.to_ascii_lowercase()) else { return f };
    with_ground_from(f, key, &found.fixed)
}

/// Fixed part `f` (tile key `key`) with its footprint's ground from `all`, by triangle; triangles it has none for NaN.
pub(crate) fn with_ground_from(f: Arc<Flat>, key: &str, all: &crate::import::FixedGround) -> Arc<Flat> {
    let mine = all.get(key);
    let mut g = (*f).clone();
    g.footprint_ground =
        f.footprint.iter().map(|t| mine.and_then(|m| m.get(&crate::import::tri_key(t))).copied().unwrap_or([f32::NAN; 3])).collect();
    Arc::new(g)
}

/// The ground's height at area point (x, y); None where there is none (a chasm).
type Ground<'a> = dyn Fn(f32, f32) -> Option<f32> + 'a;

/// An object sunk deeper than this (m) into the ground at its origin blocks only where its model shows above it.
const SUNK: f32 = 0.1;

/// The footprint of object `o` (placed as `p`, of model `f`) sunk `sink` m into the ground at its origin: its walkmesh's,
/// which lies at the model's base, cut to the outline (convex) of the model where the ground meets it. Buried, a tree's walkmesh
/// still covers its roots' flare a metre down, far wider than its trunk where it comes out of the ground. Wholly buried, nothing.
/// None: as placed (no part of the model where the ground is, as a model floating over it).
fn sunk_footprint(o: &Object, p: &Placed, f: &Flat, sink: f32) -> Option<Vec<[[f32; 2]; 3]>> {
    let z = sink / o.scale.max(1e-3);
    if f.positions.is_empty() {
        return None;
    }
    if z > f.max[2] {
        return Some(Vec::new());
    }
    let (s, c) = o.bearing.sin_cos();
    let hull: Vec<[f32; 2]> = section(&f.positions, z)
        .into_iter()
        .map(|[x, y]| [o.x + c * x * o.scale - s * y * o.scale, o.y + s * x * o.scale + c * y * o.scale])
        .collect();
    let hull = convex_hull(hull);
    (hull.len() >= 3).then(|| p.footprint.iter().flat_map(|t| clip_to(t, &hull)).collect())
}

/// The footprint of imported fixed part `o` (a tile's cliffs and rocks, heights their own about an origin at the tile's middle,
/// not on the ground), placed as `p`, of model `f`. Where the ground under a footprint triangle has been raised more than [`SUNK`]
/// over what it was at import (the part's own lift taken off; between its corners as they were raised), it blocks only where the
/// part's triangles show above the ground now, as [`sunk_footprint`] does for a model; elsewhere as imported. An import that kept
/// no ground for it: the triangle is left out only where the part lies deeper than [`SUNK`] under the ground all over it. Its
/// origin says nothing of how deep any one rock sits, and its cliffs reach deep under the ground as imported, so neither measures
/// it.
fn sunk_fixed_footprint(o: &Object, p: &Placed, f: &Flat, ground: &Ground<'_>) -> Vec<[[f32; 2]; 3]> {
    // (Each model triangle's corners: where they are and their height over the ground, no ground (a chasm) as shown; and its box.)
    let tris: Vec<([[f32; 3]; 3], [f32; 4])> = p
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| (t.map(|q| [q[0], q[1], ground(q[0], q[1]).map_or(f32::MAX, |g| q[2] - g)]), box_2d(t.iter().map(|q| [q[0], q[1]]))))
        .collect();
    let grid = BoxGrid::new(tris.iter().map(|(_, b)| *b));
    let mut seen = vec![u32::MAX; tris.len()];
    let mut out = Vec::new();
    for (k, t) in p.footprint.iter().enumerate() {
        let b = box_2d(t.iter().copied());
        let mut near = Vec::new();
        grid.each(b, |i| {
            if seen[i] != k as u32 {
                seen[i] = k as u32;
                let m = tris[i].1;
                if m[0] <= b[2] && m[2] >= b[0] && m[1] <= b[3] && m[3] >= b[1] {
                    near.push(i);
                }
            }
        });
        let over = || near.iter().map(|&i| &tris[i].0);
        let then = f.footprint_ground.get(k).filter(|g| g.iter().all(|z| z.is_finite()));
        let Some(then) = then else {
            let hull = if area_2d(&t.map(|q| [q[0], q[1], 0.0])) < 0.0 { [t[0], t[2], t[1]] } else { *t };
            let mut cut = over().map(|m| clip_heights(m, &hull)).filter(|c| !c.is_empty()).peekable();
            // (Nothing of it over the triangle: blocked ground as imported.)
            if cut.peek().is_none() || cut.any(|c| c.iter().any(|q| q[2] >= -SUNK)) {
                out.push(*t);
            }
            continue;
        };
        let raised: Vec<Option<f32>> = t.iter().zip(then).map(|(q, g)| ground(q[0], q[1]).map(|now| now - (o.z + g * o.scale))).collect();
        // (A corner over a chasm: the triangle as a whole, by its others.)
        let known: Vec<f32> = raised.iter().flatten().copied().collect();
        let mean = known.iter().sum::<f32>() / known.len().max(1) as f32;
        let over_by: Vec<[f32; 3]> = t.iter().zip(&raised).map(|(q, r)| [q[0], q[1], r.unwrap_or(mean) - SUNK]).collect();
        let (low, high) =
            (part_at_most(&over_by, 0.0), part_at_most(&over_by.iter().map(|q| [q[0], q[1], -q[2]]).collect::<Vec<_>>(), 0.0));
        if known.is_empty() || high.len() < 3 {
            out.push(*t);
            continue;
        }
        out.extend(fan_2d(&low));
        for m in over() {
            let shown = above(m);
            if shown.len() >= 3 && polygon_area(&shown) > 1e-4 {
                out.extend(fan_2d(&clip_polygon(high.clone(), &shown)));
            }
        }
    }
    out
}

/// Polygon `poly`'s part (x, y) where its linear third value is at most `v`.
fn part_at_most(poly: &[[f32; 3]], v: f32) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        if p[2] <= v {
            out.push([p[0], p[1]]);
        }
        if (p[2] <= v) != (q[2] <= v) {
            let k = (v - p[2]) / (q[2] - p[2]);
            out.push([p[0] + (q[0] - p[0]) * k, p[1] + (q[1] - p[1]) * k]);
        }
    }
    out
}

/// Convex polygon `poly` as triangles (none for fewer than three corners).
fn fan_2d(poly: &[[f32; 2]]) -> Vec<[[f32; 2]; 3]> {
    (1..poly.len().saturating_sub(1)).map(|i| [poly[0], poly[i], poly[i + 1]]).collect()
}

/// Boxes (x0, y0, x1, y1) by the [`BOX_CELL`] cells they cover.
struct BoxGrid {
    cells: std::collections::HashMap<(i32, i32), Vec<usize>>,
}

/// How big (m) a cell of a [`BoxGrid`] is.
const BOX_CELL: f32 = 1.0;

impl BoxGrid {
    fn new(boxes: impl Iterator<Item = [f32; 4]>) -> Self {
        let mut cells: std::collections::HashMap<(i32, i32), Vec<usize>> = Default::default();
        for (i, b) in boxes.enumerate() {
            let ([x0, y0], [x1, y1]) = (Self::cell(b[0], b[1]), Self::cell(b[2], b[3]));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        BoxGrid { cells }
    }

    fn cell(x: f32, y: f32) -> [i32; 2] {
        [(x / BOX_CELL).floor().clamp(-1e6, 1e6) as i32, (y / BOX_CELL).floor().clamp(-1e6, 1e6) as i32]
    }

    /// Calls `f` with each box in a cell box `b` covers: some more than once.
    fn each(&self, b: [f32; 4], mut f: impl FnMut(usize)) {
        let ([x0, y0], [x1, y1]) = (Self::cell(b[0], b[1]), Self::cell(b[2], b[3]));
        for y in y0..=y1 {
            for x in x0..=x1 {
                for &i in self.cells.get(&(x, y)).into_iter().flatten() {
                    f(i);
                }
            }
        }
    }
}

/// Triangle `m`'s part not below the ground (its corners' third value: their height over it), seen from above, anticlockwise.
fn above(m: &[[f32; 3]; 3]) -> Vec<[f32; 2]> {
    let mut poly = Vec::with_capacity(4);
    for i in 0..3 {
        let (p, q) = (m[i], m[(i + 1) % 3]);
        if p[2] >= 0.0 {
            poly.push([p[0], p[1]]);
        }
        if (p[2] >= 0.0) != (q[2] >= 0.0) {
            let k = p[2] / (p[2] - q[2]);
            poly.push([p[0] + (q[0] - p[0]) * k, p[1] + (q[1] - p[1]) * k]);
        }
    }
    if polygon_area(&poly) < 0.0 {
        poly.reverse();
    }
    poly
}

/// The signed area of polygon `poly` (positive anticlockwise).
pub(crate) fn polygon_area(poly: &[[f32; 2]]) -> f32 {
    (0..poly.len())
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f32>()
        / 2.0
}

/// The box round `points`: x0, y0, x1, y1.
fn box_2d(points: impl Iterator<Item = [f32; 2]>) -> [f32; 4] {
    points.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])])
}

/// Polygon `m` (x, y and a value) cut to convex polygon `hull` (anticlockwise), the value carried along.
fn clip_heights(m: &[[f32; 3]], hull: &[[f32; 2]]) -> Vec<[f32; 3]> {
    let mut poly = m.to_vec();
    for k in 0..hull.len() {
        let (a, b) = (hull[k], hull[(k + 1) % hull.len()]);
        let side = |p: [f32; 3]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        let mut next = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let (sp, sq) = (side(p), side(q));
            if sp >= 0.0 {
                next.push(p);
            }
            if (sp >= 0.0) != (sq >= 0.0) {
                let k = sp / (sp - sq);
                next.push([p[0] + (q[0] - p[0]) * k, p[1] + (q[1] - p[1]) * k, p[2] + (q[2] - p[2]) * k]);
            }
        }
        poly = next;
        if poly.is_empty() {
            break;
        }
    }
    poly
}

/// Where triangles `positions` (three a triangle) cross height `z`: the points of their edges there (x, y).
fn section(positions: &[[f32; 3]], z: f32) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for t in positions.as_chunks::<3>().0 {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if (a[2] - z) * (b[2] - z) > 0.0 || a[2] == b[2] {
                continue;
            }
            let k = (z - a[2]) / (b[2] - a[2]);
            out.push([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]);
        }
    }
    out
}

/// The convex hull of `points`, anticlockwise (Andrew's monotone chain).
pub(crate) fn convex_hull(mut points: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut hull: Vec<[f32; 2]> = Vec::with_capacity(points.len() * 2);
    for pass in [false, true] {
        let start = hull.len();
        let it: Box<dyn Iterator<Item = &[f32; 2]>> = if pass { Box::new(points.iter().rev()) } else { Box::new(points.iter()) };
        for &q in it {
            while hull.len() >= start + 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], q) <= 0.0 {
                hull.pop();
            }
            hull.push(q);
        }
        hull.pop();
    }
    hull
}

/// Triangle `t`'s part inside convex polygon `hull` (anticlockwise), as triangles.
fn clip_to(t: &[[f32; 2]; 3], hull: &[[f32; 2]]) -> Vec<[[f32; 2]; 3]> {
    fan_2d(&clip_polygon(t.to_vec(), hull))
}

/// Convex polygon `poly`'s part inside convex polygon `hull` (anticlockwise); fewer than three corners when none.
pub(crate) fn clip_polygon(mut poly: Vec<[f32; 2]>, hull: &[[f32; 2]]) -> Vec<[f32; 2]> {
    for k in 0..hull.len() {
        let (a, b) = (hull[k], hull[(k + 1) % hull.len()]);
        let side = |p: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        let mut next = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let (sp, sq) = (side(p), side(q));
            if sp >= 0.0 {
                next.push(p);
            }
            if (sp >= 0.0) != (sq >= 0.0) {
                let k = sp / (sp - sq);
                next.push([p[0] + (q[0] - p[0]) * k, p[1] + (q[1] - p[1]) * k]);
            }
        }
        poly = next;
        if poly.len() < 3 {
            return Vec::new();
        }
    }
    poly
}

/// [`build`] with models from `load`.
fn build_with(
    list: &[Object],
    serial: u64,
    [aw, ah]: [f32; 2],
    halo: bool,
    trees: bool,
    ground: &Ground<'_>,
    load: &dyn Fn(&str) -> Result<Arc<Flat>>,
) -> Scene {
    let mut objects = Vec::new();
    let mut missing = std::collections::BTreeSet::new();
    let mut cells: std::collections::HashMap<(i32, i32), Vec<[[f32; 2]; 3]>> = Default::default();
    let mut under: std::collections::HashMap<(i32, i32), Vec<[[f32; 2]; 3]>> = Default::default();
    let mut tops: std::collections::HashMap<(i32, i32), Vec<([[f32; 3]; 3], u32)>> = Default::default();
    let mut masonry_cells: std::collections::HashMap<(i32, i32), Vec<[[f32; 2]; 3]>> = Default::default();
    let mut placeable_walls = Vec::new();
    let mut placeable_xs = Vec::new();
    // (Each model's digest once: a forest places a few models thousands of times. The model is held, so its address isn't
    // another's later.)
    let mut digests: std::collections::HashMap<*const Flat, ([u8; 20], Arc<Flat>)> = Default::default();
    for o in list {
        let flat = match load(&o.model) {
            Ok(f) => f,
            Err(e) => {
                if missing.insert(o.model.clone()) {
                    progress!("{}: model not readable, so it blocks nothing and isn't baked ({e:#})", o.model);
                }
                Arc::new(Flat::default())
            }
        };
        let thin = flat.thin;
        let aged = o.age.filter(|_| o.baked);
        let flat = aged.map_or_else(|| flat.clone(), |a| crate::ageing::aged(&flat, a));
        let model = digests.entry(Arc::as_ptr(&flat)).or_insert_with(|| (model_digest(&flat), flat.clone())).0;
        let upright = flat;
        let tilted = tilted(o, &upright);
        let flat = tilted.as_ref().unwrap_or(&upright);
        let mut p = place(o, flat, model);
        if p.positions.is_empty() {
            (p.min, p.max) = ([o.x, o.y, o.z], [o.x, o.y, o.z]);
        }
        p.halo = halo && !((0.0..=aw).contains(&o.x) && (0.0..=ah).contains(&o.y));
        if flat.fixed {
            p.footprint = sunk_fixed_footprint(o, &p, flat, ground);
        } else if let Some(sink) = ground(o.x, o.y).map(|g| g - o.z).filter(|&d| d > SUNK && !p.footprint.is_empty())
            && let Some(cut) = sunk_footprint(o, &p, flat, sink)
        {
            p.footprint = cut;
        }
        // (A sliver a cut leaves, its corners in a line, would block its whole cell: `inside` holds anywhere for it.)
        p.footprint.retain(|t| area_2d(&t.map(|q| [q[0], q[1], 0.0])).abs() > 1e-6);
        // (A placeable can't stand past the edge, and needs a placeables.2da row and a tag.)
        p.placeable |=
            trees && aged.is_none() && o.baked && !p.halo && o.top.is_none() && o.appearance.is_some() && o.id.is_some() && is_tree(&p);
        if p.placeable && !p.halo {
            // (The game places the appearance's walkmesh as it is: a visual transform's scale and tilt change only the model drawn,
            // `CNWSPlaceable::AddToArea`.)
            let (s, c) = o.bearing.sin_cos();
            placeable_xs.push(o.x);
            placeable_walls
                .push(upright.footprint.iter().map(|t| t.map(|q| [o.x + c * q[0] - s * q[1], o.y + s * q[0] + c * q[1], o.z])).collect());
        }
        // A walkable top: only baked objects (a placeable's own walkmesh blocks), never the halo's.
        let top = o.top.filter(|_| o.baked && !p.halo);
        // Decoration (not solid) doesn't block walking, nor does the halo's.
        for t in p.footprint.iter().filter(|_| o.solid && !p.halo) {
            let (x0, x1) = (t.iter().map(|q| q[0]).fold(f32::MAX, f32::min), t.iter().map(|q| q[0]).fold(f32::MIN, f32::max));
            let (y0, y1) = (t.iter().map(|q| q[1]).fold(f32::MAX, f32::min), t.iter().map(|q| q[1]).fold(f32::MIN, f32::max));
            let index = if top.is_some() {
                &mut under
            } else if thin {
                &mut masonry_cells
            } else {
                &mut cells
            };
            for cy in cells_between(y0, y1, CELL, ah) {
                for cx in cells_between(x0, x1, CELL, aw) {
                    index.entry((cx, cy)).or_default().push(*t);
                }
            }
        }
        if let Some(surface) = top {
            // (Upright faces have no height to give.)
            for t in p.positions.as_chunks::<3>().0.iter().copied().filter(|t| area_2d(t).abs() > 1e-6) {
                let (x0, x1) = (t.iter().map(|q| q[0]).fold(f32::MAX, f32::min), t.iter().map(|q| q[0]).fold(f32::MIN, f32::max));
                let (y0, y1) = (t.iter().map(|q| q[1]).fold(f32::MAX, f32::min), t.iter().map(|q| q[1]).fold(f32::MIN, f32::max));
                for cy in cells_between(y0, y1, CELL, ah) {
                    for cx in cells_between(x0, x1, CELL, aw) {
                        tops.entry((cx, cy)).or_default().push((t, surface));
                    }
                }
            }
        }
        objects.push(p);
    }
    let occluders = crate::occluders::Occluders::build(&objects);
    Scene {
        objects,
        cells,
        masonry_cells,
        occluders,
        lowest: 0.0,
        missing: missing.into_iter().collect(),
        tops,
        under,
        placeable_walls,
        placeable_xs,
        serial,
    }
}

/// Adds `bridges`' models (bridge.rs) to `scene`, after the area's objects, baked: drawn into the tiles and casting shadows like
/// them, their posts' and arch's feet blocking walking. Their decks are walked by stack.rs and the plan, not as walkable tops.
fn add_bridges<'a>(
    scene: &mut Scene,
    bridges: impl Iterator<Item = &'a crate::heightmap::Bridge>,
    ground: &dyn Fn(f32, f32) -> Option<f32>,
    [aw, ah]: [f32; 2],
) {
    for b in bridges {
        let flat = crate::bridge::model(b, ground);
        let o = Object {
            model: String::new(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        let mut p = place(&o, &flat, model_digest(&flat));
        p.what = format!("bridge:{b:?}");
        p.halo = past(&p, [aw, ah], 0.0);
        for t in &p.footprint {
            let (x0, x1) = (t.iter().map(|q| q[0]).fold(f32::MAX, f32::min), t.iter().map(|q| q[0]).fold(f32::MIN, f32::max));
            let (y0, y1) = (t.iter().map(|q| q[1]).fold(f32::MAX, f32::min), t.iter().map(|q| q[1]).fold(f32::MIN, f32::max));
            for cy in cells_between(y0, y1, CELL, ah) {
                for cx in cells_between(x0, x1, CELL, aw) {
                    scene.cells.entry((cx, cy)).or_default().push(*t);
                }
            }
        }
        scene.objects.push(p);
    }
    scene.occluders = crate::occluders::Occluders::build(&scene.objects);
}

/// Whether `p` is wholly more than `by` metres outside the area of `size`.
fn past(p: &Placed, size: [f32; 2], by: f32) -> bool {
    (0..2).any(|k| p.max[k] < -by || p.min[k] > size[k] + by)
}

/// What a wall's [`Placed::what`] starts with.
pub const WALL: &str = "wall:";

/// Adds `walls`' models (wall.rs) to `scene`, as [`add_bridges`] adds bridges'. A wall is thinner than the walkmesh's samples are
/// apart, so its footprint also blocks every face it touches ([`Scene::masonry_intersects`]).
fn add_walls(scene: &mut Scene, walls: &[crate::wall::Wall], ground: &crate::wall::Ground<'_>, [aw, ah]: [f32; 2], reach: f32) {
    for (k, w) in walls.iter().enumerate() {
        let others = walls.iter().enumerate().filter(|(j, _)| *j != k).map(|(j, o)| (o, j > k));
        for t in w.missing() {
            progress!("  wall {k}: no texture {t} in this install: built of its style's own");
        }
        let parts = match crate::wall::model(w, others, ground) {
            Ok(parts) => parts,
            Err(e) => {
                progress!("  wall {k}: left out: {e:#}");
                continue;
            }
        };
        for flat in parts {
            let o = Object {
                model: String::new(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                bearing: 0.0,
                tilt: [0.0; 2],
                age: None,
                scale: 1.0,
                solid: true,
                baked: true,
                appearance: None,
                id: None,
                top: None,
            };
            let mut p = place(&o, &flat, model_digest(&flat));
            p.what = format!("{WALL}{w:?}");
            // (Beyond the area's edge: the neighbour's piece has it.)
            p.halo = past(&p, [aw, ah], 0.0);
            // (Beyond the halo there is no ground to stand it on. An area without one keeps what it had.)
            if reach > 0.0 && past(&p, [aw, ah], reach) {
                continue;
            }
            scene.objects.push(p);
        }
        add_masonry(&mut scene.masonry_cells, &w.footprint(), [aw, ah]);
    }
    scene.occluders = crate::occluders::Occluders::build(&scene.objects);
}

/// What painted cover's [`Placed::what`] starts with.
pub const COVER: &str = "cover:";

/// Adds the painted ground cover (cover.rs) to `scene`, a tile's at a time, after everything it grows round: drawn into the tiles,
/// blocking nothing, and left out of the occluders (added after they are built), so it casts no shadow.
fn add_cover(scene: &mut Scene, hm: &crate::heightmap::Heightmap) {
    /// How far (m) over the ground a walkable top (a floor, a step) keeps the ground under it bare.
    const UNDER: f32 = 1.5;
    let taken = |x: f32, y: f32| scene.blocks(x, y) || scene.top_at(x, y).is_some_and(|(z, _)| z < hm.at(x, y) + UNDER);
    let grown = crate::cover::meshes(hm, &taken);
    for (k, flat) in grown.into_iter().enumerate() {
        let o = Object {
            model: String::new(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: false,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        let mut p = place(&o, &flat, [0; 20]);
        p.what = format!("{COVER}{k}");
        p.halo = past(&p, area_of(hm), 0.0);
        scene.objects.push(p);
    }
}

/// Puts a wall's `footprint` in the cells it reaches.
fn add_masonry(cells: &mut std::collections::HashMap<(i32, i32), Vec<[[f32; 2]; 3]>>, footprint: &[[[f32; 2]; 3]], [aw, ah]: [f32; 2]) {
    for t in footprint {
        let (x0, x1) = (t.iter().map(|q| q[0]).fold(f32::MAX, f32::min), t.iter().map(|q| q[0]).fold(f32::MIN, f32::max));
        let (y0, y1) = (t.iter().map(|q| q[1]).fold(f32::MAX, f32::min), t.iter().map(|q| q[1]).fold(f32::MIN, f32::max));
        for cy in cells_between(y0, y1, CELL, ah) {
            for cx in cells_between(x0, x1, CELL, aw) {
                cells.entry((cx, cy)).or_default().push(*t);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn masonry_test_scene(footprint: &[[[f32; 2]; 3]], size: [f32; 2]) -> Scene {
    let mut scene = build_with(&[], 0, size, false, false, &|_, _| None, &|m| anyhow::bail!("no model {m}"));
    add_masonry(&mut scene.masonry_cells, footprint, size);
    scene
}

/// The bake fades what stands higher than this (m) over a model's base (generator/tile.rs `FADE_HEIGHT`): a tree's crown.
pub const TREE_HEIGHT: f32 = 4.0;

/// Whether placed object `p` is a tree for Trees as placeables: taller than [`TREE_HEIGHT`], so its crown is what the bake would
/// copy into every tile under it. Bushes, ferns, weeds and rocks are lower, and stay baked and merged per texture.
pub fn is_tree(p: &Placed) -> bool {
    p.max[2] - p.min[2] > TREE_HEIGHT
}

/// Twice triangle `t`'s area seen from above (signed).
pub(crate) fn area_2d(t: &[[f32; 3]; 3]) -> f32 {
    (t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1])
}

/// The height of triangle `t` straight above or below (x, y), if it covers that point seen from above.
pub(crate) fn height_on(t: &[[f32; 3]; 3], x: f32, y: f32) -> Option<f32> {
    let d = area_2d(t);
    let w1 = ((x - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (y - t[0][1])) / d;
    let w2 = ((t[1][0] - t[0][0]) * (y - t[0][1]) - (x - t[0][0]) * (t[1][1] - t[0][1])) / d;
    let w0 = 1.0 - w1 - w2;
    const E: f32 = -1e-5;
    (w0 >= E && w1 >= E && w2 >= E).then(|| w0 * t[0][2] + w1 * t[1][2] + w2 * t[2][2])
}

/// Whether (x, y) lies in triangle `t` (either winding), its edges included.
pub(crate) fn inside(t: &[[f32; 2]; 3], x: f32, y: f32) -> bool {
    let d = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let (d0, d1, d2) = (d(t[0], t[1]), d(t[1], t[2]), d(t[2], t[0]));
    // (A hair's slack: a point on the seam of two triangles a cut left, rounded apart, is in one of them.)
    const E: f32 = 1e-5;
    (d0 >= -E && d1 >= -E && d2 >= -E) || (d0 <= E && d1 <= E && d2 <= E)
}

/// Closed intersection of two nondegenerate XY triangles, by their separating axes.
/// Use f64 for the edge tests; a contact on an edge counts as obstruction too.
pub(crate) fn triangles_touch(a: &[[f32; 2]; 3], b: &[[f32; 2]; 3]) -> bool {
    let separates = |p: &[[f32; 2]; 3], q: &[[f32; 2]; 3]| {
        (0..3).any(|i| {
            let [x, y] = p[i].map(f64::from);
            let [u, v] = p[(i + 1) % 3].map(f64::from);
            let side = |c: [f32; 2]| (u - x) * (f64::from(c[1]) - y) - (v - y) * (f64::from(c[0]) - x);
            let own = side(p[(i + 2) % 3]);
            (own > 0.0 && q.iter().all(|&c| side(c) < 0.0)) || (own < 0.0 && q.iter().all(|&c| side(c) > 0.0))
        })
    };
    !separates(a, b) && !separates(b, a)
}

impl Scene {
    /// Whether an area-space walkmesh triangle intersects a fitted masonry footprint.
    /// The 2 m cells are only a broad phase: rotated courses and their independent
    /// gate openings use the triangles themselves, not their bounding boxes.
    pub(crate) fn masonry_intersects(&self, triangle: &[[f32; 2]; 3]) -> bool {
        if self.masonry_cells.is_empty() {
            return false;
        }
        let range = |axis: usize| {
            let lo = triangle.iter().map(|p| p[axis]).fold(f32::MAX, f32::min);
            let hi = triangle.iter().map(|p| p[axis]).fold(f32::MIN, f32::max);
            ((lo / CELL).floor() as i32)..=((hi / CELL).floor() as i32)
        };
        range(1).any(|cy| {
            range(0).any(|cx| self.masonry_cells.get(&(cx, cy)).is_some_and(|ts| ts.iter().any(|t| triangles_touch(t, triangle))))
        })
    }

    /// Whether an object's footprint covers (x, y): a walkable top's only where its top doesn't.
    pub fn blocks(&self, x: f32, y: f32) -> bool {
        let cell = ((x / CELL).floor() as i32, (y / CELL).floor() as i32);
        self.cells.get(&cell).is_some_and(|ts| ts.iter().any(|t| inside(t, x, y)))
            || self.masonry_cells.get(&cell).is_some_and(|ts| ts.iter().any(|t| inside(t, x, y)))
            || (self.under.get(&cell).is_some_and(|ts| ts.iter().any(|t| inside(t, x, y))) && self.top_at(x, y).is_none())
    }

    /// Whether any walkable top's triangle may lie within `r` metres (under 2) of (x, y).
    pub fn near_top(&self, x: f32, y: f32, r: f32) -> bool {
        let cells = |v: f32| [((v - r) / CELL).floor() as i32, ((v + r) / CELL).floor() as i32];
        let ([x0, x1], [y0, y1]) = (cells(x), cells(y));
        [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().any(|c| self.tops.contains_key(c))
    }

    /// The highest walkable top over (x, y) and its surface (surfacemat.2da row). The highest surface whichever way its faces
    /// wind (models don't agree on it): the walkmesh is one surface a point, so a top over the ground is walked on, not under.
    pub fn top_at(&self, x: f32, y: f32) -> Option<(f32, u32)> {
        let ts = self.tops.get(&((x / CELL).floor() as i32, (y / CELL).floor() as i32))?;
        ts.iter().filter_map(|(t, s)| height_on(t, x, y).map(|z| (z, *s))).max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The baked objects' triangles, for shadows (None: none baked).
    pub fn occluders(&self) -> Option<&crate::occluders::Occluders> {
        self.occluders.as_ref()
    }
}

/// The local variable on each object-mode placeable the engine makes (an int: the object's id), so a re-export finds it again
/// when the toolset gave it another tag.
pub const OBJECT_MARK: &str = "ls_object";

/// The object id a placeable carries in its [`OBJECT_MARK`], if the engine made it.
pub fn object_mark(p: &mg_gff::Struct) -> Option<i64> {
    p.list("VarTable")?.iter().find(|v| v.string("Name") == Some(OBJECT_MARK.as_bytes())).and_then(|v| v.integer("Value"))
}

/// The tag of an object-mode placeable: how a re-export finds the ones it placed.
pub fn tag(id: u32) -> String {
    format!("{}_p{id}", crate::generator::tag_prefix())
}

/// Placed trees' shade (generator/object_shade.rs), by their index in the scene: the `Material` struct each placeable carries.
pub type TreeShades = std::collections::BTreeMap<usize, mg_gff::Struct>;

/// A visual transform as Aurora writes one: the model at size `scale`, turned by `rotate` (degrees). The game turns it about its
/// upright axis by the first, tips it about its X by the second and leans it about its Y by the third.
pub fn visual_transform(scale: f32, rotate: [f32; 3]) -> mg_gff::Value {
    use mg_gff::Value;
    let axis = |v: f32| {
        let mut a = mg_gff::Struct::new(0);
        a.set("TimerType", Value::Int(0));
        a.set("ValueTo", Value::Float(v));
        a.set("LerpType", Value::Int(0));
        Value::Struct(a)
    };
    let mut entry = mg_gff::Struct::new(6);
    entry.set("Scope", Value::Int(0));
    entry.set("AnimationSpeed", axis(1.0));
    for (prefix, v) in [("Scale", [scale; 3]), ("Rotate", rotate), ("Translate", [0.0; 3])] {
        for (a, v) in ["X", "Y", "Z"].iter().zip(v) {
            entry.set(&format!("{prefix}{a}"), axis(v));
        }
    }
    Value::List(vec![entry])
}

/// The whole object's entry of `s`'s visual transform (scope 0), if it has one.
fn transform_of(s: &mg_gff::Struct) -> Option<&mg_gff::Struct> {
    s.list("VisTransformList").and_then(|l| l.iter().find(|e| e.integer("Scope").unwrap_or(0) == 0))
}

/// How placeable `s` is tilted by its visual transform (radians, [`Object::tilt`]).
pub fn tilt_of(s: &mg_gff::Struct) -> [f32; 2] {
    let entry = transform_of(s);
    ["RotateY", "RotateZ"].map(|l| entry.and_then(|e| e.child(l)?.float("ValueTo")).unwrap_or(0.0).to_radians())
}

/// The size object `s` is drawn at by its visual transform (its X scale; the editor's are the same on every axis), 1 without one.
pub fn scale_of(s: &mg_gff::Struct) -> f32 {
    transform_of(s).and_then(|e| e.child("ScaleX")?.float("ValueTo")).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0)
}

/// The object-mode placeables, as the toolset places a blueprint: the blueprint with their appearance, not static, at their place and
/// bearing, tagged by `tag`, scaled and tilted by a visual transform as Aurora writes one. Then the trees Trees as placeables takes out of the
/// tiles ([`Placed::placeable`]), the same way but static, unless `shades` shades them or they are sized.
pub fn instances(game: &mg_rules::GameData, shades: Option<&TreeShades>) -> Result<Vec<mg_gff::Struct>> {
    use anyhow::Context;
    use mg_gff::Value;
    let Some(hm) = crate::heightmap::current() else { return Ok(Vec::new()) };
    let placing = mg_module::instances::Placing { game, item: &|_| None };
    let scene = scene();
    // (The scene's objects are the heightmap's, by index.)
    let tree = |i: usize| scene.as_ref().is_some_and(|s| s.objects.get(i).is_some_and(|p| p.baked && p.placeable));
    // (Across the whole area: its diagonal.)
    let reach = (hm.width as f32).hypot(hm.height as f32) * hm.spacing + 10.0;
    let mut out = Vec::new();
    for (i, o) in hm.objects.iter().enumerate().filter(|&(i, o)| !o.baked || tree(i)) {
        let (Some(row), Some(id)) = (o.appearance, o.id) else { continue };
        let (resref, blueprint) = models::blueprint(game, row)?;
        let at = mg_module::instances::Placement { position: [o.x, o.y, o.z], rotation: o.bearing };
        let mut s = mg_module::instances::instance(&placing, mg_core::ResType::UTP, &blueprint, at, &[])
            .with_context(|| format!("placing {resref}"))?;
        s.set("Tag", Value::String(tag(id).into_bytes()));
        crate::things::add_var(&mut s, OBJECT_MARK, &serde_json::json!({ "type": "int", "value": id }));
        // A tree static: the game draws it as far as the tiles and hides it between the camera and the player as it does a baked
        // crown; not static, the server sends it only within 45 m, so it pops in. A shaded tree is not static (the game reads a
        // placeable's material parameters only for one the server sends), seen across the area instead. So is a sized one: the
        // server sends a static placeable without its visual transform (`CNWSArea::PackAreaIntoMessage`), drawn upright at size 1.
        let shade = shades.and_then(|m| m.get(&i));
        let sized = (o.scale - 1.0).abs() > 1e-3 || o.tilt.iter().any(|v| v.abs() > 1e-4);
        s.set("Static", Value::Byte(u8::from(tree(i) && shade.is_none() && !sized)));
        if tree(i) && (shade.is_some() || sized) {
            let mut misc = mg_gff::Struct::new(0);
            misc.set("VisibleDistance", Value::Float(reach));
            s.set("MiscVisuals", Value::Struct(misc));
        }
        if let Some(material) = shade {
            s.set("Material", Value::Struct(material.clone()));
        }
        if sized {
            s.set("VisTransformList", visual_transform(o.scale, [0.0, o.tilt[0].to_degrees(), o.tilt[1].to_degrees()]));
        }
        out.push(s);
    }
    Ok(out)
}

/// A triangle's corner: its position, texture coordinates and normal.
type Corner = ([f32; 3], [f32; 2], [f32; 3]);

/// A triangle, its corners' texture coordinates and their normals (zero for a model with none: then they stay zero).
pub type Piece = ([[f32; 3]; 3], [[f32; 2]; 3], [[f32; 3]; 3]);

/// Where edge a-b crosses the plane `p[axis] = at`, on the plane exactly. The edge is taken from its lower end whichever way it is
/// walked, so the two pieces on either side of a cut get the same point, bit for bit.
fn crossing(a: &Corner, b: &Corner, axis: usize, at: f32) -> Corner {
    let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let t = (at - a.0[axis]) / (b.0[axis] - a.0[axis]);
    let mut p = [0.0; 3];
    for k in 0..3 {
        p[k] = a.0[k] + (b.0[k] - a.0[k]) * t;
    }
    p[axis] = at;
    // (The normal as the texture coordinates, then made unit again: the cut's corners shade as the surface between its ends.)
    let mut n = [0.0; 3];
    for k in 0..3 {
        n[k] = a.2[k] + (b.2[k] - a.2[k]) * t;
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 0.0 {
        n = n.map(|v| v / len);
    }
    (p, [a.1[0] + (b.1[0] - a.1[0]) * t, a.1[1] + (b.1[1] - a.1[1]) * t], n)
}

/// The part of polygon `poly` where `(p[axis] - at) * sign >= 0`.
fn keep(poly: &[Corner], axis: usize, at: f32, sign: f32) -> Vec<Corner> {
    let f = |v: &Corner| (v.0[axis] - at) * sign;
    let mut out = Vec::new();
    for k in 0..poly.len() {
        let (a, b) = (&poly[k], &poly[(k + 1) % poly.len()]);
        let (fa, fb) = (f(a), f(b));
        if fa >= 0.0 {
            out.push(*a);
        }
        // (A corner on the plane is kept as it is, not crossed again.)
        if (fa > 0.0 && fb < 0.0) || (fa < 0.0 && fb > 0.0) {
            out.push(crossing(a, b, axis, at));
        }
    }
    out
}

/// A convex polygon as triangles (a fan from its first corner).
fn fan(poly: &[Corner]) -> Vec<Piece> {
    (1..poly.len().saturating_sub(1))
        .map(|k| ([poly[0].0, poly[k].0, poly[k + 1].0], [poly[0].1, poly[k].1, poly[k + 1].1], [poly[0].2, poly[k].2, poly[k + 1].2]))
        .collect()
}

/// Clips a triangle (positions, UVs and normals) to the square [x0, x1] x [y0, y1]; the pieces as triangles.
pub fn clip((tri, uv, nrm): Piece, x0: f32, x1: f32, y0: f32, y1: f32) -> Vec<Piece> {
    let mut poly: Vec<Corner> = (0..3).map(|k| (tri[k], uv[k], nrm[k])).collect();
    for (axis, at, sign) in [(0, x0, 1.0), (0, x1, -1.0), (1, y0, 1.0), (1, y1, -1.0)] {
        if poly.is_empty() {
            break;
        }
        poly = keep(&poly, axis, at, sign);
    }
    fan(&poly)
}

/// Splits a triangle at height `z`: the pieces below and those above. A triangle on one side is that side's whole; the pieces of
/// one that crosses share their cut edge's points exactly, so nothing opens between them.
pub fn split_at_height((tri, uv, nrm): Piece, z: f32) -> (Vec<Piece>, Vec<Piece>) {
    if tri.iter().all(|p| p[2] <= z) {
        return (vec![(tri, uv, nrm)], Vec::new());
    }
    if tri.iter().all(|p| p[2] >= z) {
        return (Vec::new(), vec![(tri, uv, nrm)]);
    }
    let poly: Vec<Corner> = (0..3).map(|k| (tri[k], uv[k], nrm[k])).collect();
    (fan(&keep(&poly, 2, z, -1.0)), fan(&keep(&poly, 2, z, 1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_and_soil_need_the_walls_shader_as_moss_does() {
        assert!(!grown(&[], &[], 0..3) && !grown(&[0.0; 6], &[[0.0, 1.0]; 6], 3..6));
        let iron = [0.0, 0.0, 0.0, 0.0, -0.4, 0.0];
        assert!(!grown(&iron, &[], 0..3) && grown(&iron, &[], 3..6), "rust alone");
        assert!(grown(&[0.0, 0.2, 0.0], &[], 0..3) && grown(&[], &[[0.3, 0.1]; 3], 0..3));
    }

    #[test]
    fn a_model_s_digest_changes_with_what_casts_its_shadow() {
        let f = Flat {
            mesh: nwn_bake::Flat {
                positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]],
                uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
                groups: vec![("leaves".into(), 0, 1)],
                transparency: vec![0],
                ..Default::default()
            },
            ..Default::default()
        };
        let base = model_digest(&f);
        assert_eq!(base, model_digest(&f.clone()));
        let changed = |change: &dyn Fn(&mut Flat)| {
            let mut g = f.clone();
            change(&mut g);
            model_digest(&g)
        };
        assert_ne!(base, changed(&|g| g.positions[2][2] = 3.0), "a corner moved");
        assert_ne!(base, changed(&|g| g.uvs[1][0] = 0.5), "its texture coordinates");
        assert_ne!(base, changed(&|g| g.groups[0].0 = "bark".into()), "its texture");
        assert_ne!(base, changed(&|g| g.transparency[0] = 1), "its transparency");
    }

    #[test]
    fn an_object_whose_model_can_t_be_read_stands_with_no_triangles_and_blocks_nothing() {
        let o = |model: &str, x: f32| Object {
            model: model.into(),
            x,
            y: 5.0,
            z: 0.0,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        let list = [o("ls_no_such_mdl", 5.0), o("ls_no_such_mdl", 15.0), o("ls_nor_this_one", 25.0)];
        let scene = build(&list, 0, [30.0, 10.0], false, false, &|_, _| None);
        // (Kept in the list: the generator matches objects to the area's by index.)
        assert_eq!(scene.objects.len(), 3);
        assert!(scene.objects.iter().all(|p| p.positions.is_empty() && p.footprint.is_empty()));
        assert_eq!(scene.objects[1].min, [15.0, 5.0, 0.0]);
        assert_eq!(scene.missing, ["ls_no_such_mdl", "ls_nor_this_one"]);
        assert!(!scene.blocks(5.0, 5.0));
    }

    #[test]
    fn masonry_triangle_intersection_is_not_a_bounding_box_or_vertex_test() {
        let a = [[0., 0.], [2., 0.], [0., 2.]];
        let disjoint = [[1.5, 1.5], [2.5, 1.5], [1.5, 2.5]];
        let crossing = [[-1., 0.5], [3., 0.5], [3., 0.75]];
        let inside = [[0.1, 0.1], [0.2, 0.1], [0.1, 0.2]];
        let touching = [[2., 0.], [3., 0.], [2., 1.]];
        assert!(!triangles_touch(&a, &disjoint));
        for b in [crossing, inside, touching] {
            assert!(triangles_touch(&a, &b) && triangles_touch(&b, &a));
            assert!(triangles_touch(&[a[2], a[1], a[0]], &b));
        }
    }

    #[test]
    fn a_fence_cut_from_tiles_blocks_every_face_it_touches_as_a_wall_does() {
        // A rail 0.2 m wide: the walkmesh's samples, 0.625 m apart, can fall either side of it.
        let flat = |thin: bool| {
            let mut f = Flat { thin, ..Flat::default() };
            f.mesh.positions = vec![[-1.0, -0.1, 0.0], [1.0, -0.1, 0.0], [1.0, 0.1, 1.0]];
            f.mesh.uvs = vec![[0.0; 2]; 3];
            f.mesh.groups = vec![("x".into(), 0, 1)];
            f.mesh.transparency = vec![0];
            f.mesh.footprint = vec![[[-1.0, -0.1], [1.0, -0.1], [1.0, 0.1]], [[-1.0, -0.1], [1.0, 0.1], [-1.0, 0.1]]];
            (f.mesh.min, f.mesh.max) = ([-1.0, -0.1, 0.0], [1.0, 0.1, 1.0]);
            Arc::new(f)
        };
        let o = |model: &str, x: f32| Object {
            model: model.into(),
            x,
            y: 5.0,
            z: 0.0,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        let list = [o("fence", 5.0), o("box", 15.0)];
        let scene = build_with(&list, 0, [20.0, 10.0], false, false, &|_, _| None, &|m| Ok(flat(m == "fence")));
        let face = |x: f32| [[x - 0.3, 4.7], [x + 0.3, 4.7], [x, 4.75]];
        assert!(scene.blocks(5.0, 5.0) && scene.blocks(15.0, 5.0));
        assert!(scene.masonry_intersects(&[[4.5, 4.7], [5.5, 4.7], [5.0, 5.3]]), "the fence's");
        assert!(!scene.masonry_intersects(&face(5.0)), "past it");
        assert!(!scene.masonry_intersects(&[[14.5, 4.7], [15.5, 4.7], [15.0, 5.3]]), "an ordinary solid keeps its point rule");
    }

    #[test]
    fn a_walkable_top_is_walked_where_it_covers_and_blocks_only_where_it_doesn_t() {
        // A 2 m box 1 m high, its footprint 3 m wide (wider than its top), and a plain one beside it.
        let quad = |z: f32, x0: f32, x1: f32| vec![[x0, -1.0, z], [x1, -1.0, z], [x1, 1.0, z], [x0, -1.0, z], [x1, 1.0, z], [x0, 1.0, z]];
        let mut f = Flat::default();
        f.mesh.positions =
            [quad(1.0, -1.0, 1.0), quad(0.0, -1.0, 1.0), vec![[-1.0, -1.0, 0.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0]]].concat();
        f.mesh.footprint = vec![[[-1.5, -1.5], [1.5, -1.5], [1.5, 1.5]], [[-1.5, -1.5], [1.5, 1.5], [-1.5, 1.5]]];
        let f = Arc::new(f);
        let o = |x: f32, top: Option<u32>, baked: bool| Object {
            model: "box".into(),
            x,
            y: 5.0,
            z: 0.5,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked,
            appearance: None,
            id: None,
            top,
        };
        let list = [o(5.0, Some(5), true), o(15.0, None, true), o(25.0, Some(5), false)];
        let scene = build_with(&list, 0, [30.0, 10.0], false, false, &|_, _| None, &|_| Ok(f.clone()));
        // The highest face, whichever way it winds; nothing off the top.
        assert_eq!(scene.top_at(5.5, 5.5), Some((1.5, 5)));
        assert_eq!(scene.top_at(6.2, 5.0), None);
        assert!(!scene.blocks(5.5, 5.5) && scene.blocks(6.2, 5.0), "its footprint blocks only past its top");
        assert!(scene.blocks(15.5, 5.5) && scene.top_at(15.5, 5.5).is_none(), "the plain one only blocks");
        assert!(scene.blocks(25.5, 5.5) && scene.top_at(25.5, 5.5).is_none(), "a placeable's top isn't walked: its walkmesh blocks");
        assert!(scene.near_top(6.5, 5.0, 0.5) && !scene.near_top(15.0, 5.0, 0.5));
        // Ordinary solids, walkable tops, and native placeables keep their point rules.
        for x in [5.0, 15.0, 25.0] {
            assert!(!scene.masonry_intersects(&[[x, 4.0], [x + 1.0, 5.0], [x, 6.0]]));
        }
    }

    #[test]
    fn a_tilted_object_turns_as_the_game_turns_it_and_blocks_where_it_lies() {
        // A post 4 m tall and 0.4 m across, its walkmesh its foot.
        let r = 0.2;
        let mut f = Flat::default();
        let ring = [[-r, -r], [r, -r], [r, r], [-r, r]];
        for k in 0..4 {
            let (a, b) = (ring[k], ring[(k + 1) % 4]);
            let at = |p: [f32; 2], z: f32| [p[0], p[1], z];
            f.mesh.positions.extend([at(a, 0.0), at(b, 0.0), at(b, 4.0), at(a, 0.0), at(b, 4.0), at(a, 4.0)]);
        }
        (f.mesh.min, f.mesh.max) = ([-r, -r, 0.0], [r, r, 4.0]);
        f.mesh.footprint = vec![[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]];
        let f = Arc::new(f);
        let o = |x: f32, bearing: f32, tilt: [f32; 2]| Object {
            model: "post".into(),
            x,
            y: 5.0,
            z: 0.0,
            bearing,
            tilt,
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        let list = [o(5.0, 0.4, [0.0; 2]), o(12.0, 0.4, [0.1, -0.2]), o(20.0, 0.0, [0.0, std::f32::consts::FRAC_PI_2])];
        let scene = build_with(&list, 0, [30.0, 10.0], false, false, &|_, _| None, &|_| Ok(f.clone()));
        // Every corner where the client's own transform puts it.
        for (o, p) in list.iter().zip(&scene.objects) {
            let game = glam::Mat4::from_translation(glam::vec3(o.x, o.y, o.z))
                * glam::Mat4::from_rotation_z(o.bearing)
                * glam::Mat4::from_rotation_x(o.tilt[0])
                * glam::Mat4::from_rotation_y(o.tilt[1]);
            for (a, b) in f.positions.iter().zip(&p.positions) {
                assert!(game.transform_point3(glam::Vec3::from_array(*a)).distance(glam::Vec3::from_array(*b)) < 1e-4);
            }
        }
        // A little lean blocks at its foot alone; lying down (towards its own X), all along it.
        assert!(scene.blocks(12.0, 5.0) && !scene.blocks(12.0, 6.0));
        assert!(scene.blocks(23.0, 5.0) && !scene.blocks(19.0, 5.0) && !scene.blocks(23.0, 5.6));
    }

    #[test]
    fn trees_as_placeables_takes_only_tall_objects_inside_the_area_out_of_the_tiles() {
        // A 6 m tree and a 2 m bush, as boxes of one triangle each.
        let model = |h: f32| {
            let mut f = Flat::default();
            f.mesh.positions = vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, h]];
            f.mesh.footprint = vec![[[-1.0, -1.0], [1.0, -1.0], [0.0, 1.0]]];
            Arc::new(f)
        };
        let (tree, bush) = (model(6.0), model(2.0));
        let o = |m: &str, x: f32, appearance: Option<u32>| Object {
            model: m.into(),
            x,
            y: 5.0,
            z: 0.0,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance,
            id: Some(1),
            top: None,
        };
        let list = [o("tree", 5.0, Some(1)), o("bush", 15.0, Some(2)), o("tree", 35.0, Some(1)), o("tree", 25.0, None)];
        let load = |m: &str| Ok(if m == "tree" { tree.clone() } else { bush.clone() });
        let placeable = |trees| {
            build_with(&list, 0, [30.0, 10.0], true, trees, &|_, _| None, &load).objects.iter().map(|p| p.placeable).collect::<Vec<_>>()
        };
        assert_eq!(placeable(false), [false; 4], "off: all baked, as before");
        // The bush stays baked, the halo's tree too (a placeable can't stand past the edge), and one with no placeables.2da row.
        assert_eq!(placeable(true), [true, false, false, false]);
        let scene = build_with(&list, 0, [30.0, 10.0], true, true, &|_, _| None, &load);
        assert!(scene.objects[0].baked, "it is still baked for shadows (occluders.rs takes the baked ones)");
        assert!(scene.blocks(5.0, 4.5), "and blocks walking");
    }

    #[test]
    fn a_triangle_across_a_tile_edge_is_split_between_the_tiles() {
        let tri = [[8.0, 2.0, 0.0], [12.0, 2.0, 1.0], [8.0, 6.0, 0.0]];
        let uv = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        // (Normals: west at the first corner, east at the second.)
        let nrm = [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let area = |ps: &[Piece]| {
            ps.iter()
                .map(|(t, ..)| ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1])).abs() / 2.0)
                .sum::<f32>()
        };
        let left = clip((tri, uv, nrm), 0.0, 10.0, 0.0, 10.0);
        let right = clip((tri, uv, nrm), 10.0, 20.0, 0.0, 10.0);
        assert!((area(&left) + area(&right) - 8.0).abs() < 1e-4);
        // Past x = 10: the corner (10, 2), (12, 2), (10, 4).
        assert!((area(&right) - 2.0).abs() < 1e-4);
        // The cut's height, UV and normal are interpolated, the normal made unit again. Halfway from west to east it is zero, and
        // stays zero rather than pointing anywhere.
        let cut = right
            .iter()
            .flat_map(|(t, u, n)| t.iter().zip(u).zip(n))
            .find(|((p, _), _)| (p[0] - 10.0).abs() < 1e-5 && (p[1] - 2.0).abs() < 1e-5)
            .unwrap();
        assert!((cut.0.0[2] - 0.5).abs() < 1e-5 && (cut.0.1[0] - 0.5).abs() < 1e-5);
        assert_eq!(*cut.1, [0.0; 3]);
        // Where (10, 4) cuts edge 1-2: from east (1, 0, 0) halfway to up (0, 0, 1), made unit.
        let far = right.iter().flat_map(|(t, _, n)| t.iter().zip(n)).find(|(p, _)| (p[1] - 4.0).abs() < 1e-5).unwrap().1;
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((far[0] - h).abs() < 1e-5 && far[1].abs() < 1e-6 && (far[2] - h).abs() < 1e-5, "{far:?}");
    }

    /// A tree whose trunk tapers from 2 m across at its base to 1 m at 2 m up, and whose walkmesh is a 5 m plate at its base:
    /// stood on the ground it blocks its whole plate; sunk a metre, only its trunk where it leaves the ground; buried, nothing.
    #[test]
    fn an_object_sunk_into_the_ground_blocks_only_where_it_shows_above_it() {
        // (an eight-sided trunk, `r` m round at z 0 and `r / 2` at z 2)
        let ring = |r: f32, z: f32| {
            (0..8).map(move |k| {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                [r * a.cos(), r * a.sin(), z]
            })
        };
        let (low, high): (Vec<_>, Vec<_>) = (ring(1.0, 0.0).collect(), ring(0.5, 2.0).collect());
        let mut positions = Vec::new();
        for k in 0..8 {
            let j = (k + 1) % 8;
            positions.extend([low[k], low[j], high[j], low[k], high[j], high[k]]);
        }
        let mut f = Flat::default();
        f.mesh.positions = positions;
        f.mesh.uvs = vec![[0.0; 2]; f.mesh.positions.len()];
        f.mesh.groups = vec![("bark".into(), 0, 16)];
        f.mesh.transparency = vec![0];
        (f.mesh.min, f.mesh.max) = ([-1.0, -1.0, 0.0], [1.0, 1.0, 2.0]);
        f.mesh.footprint = vec![[[-2.5, -2.5], [2.5, -2.5], [2.5, 2.5]], [[-2.5, -2.5], [2.5, 2.5], [-2.5, 2.5]]];
        let f = Arc::new(f);
        let tree = |z: f32| Object {
            model: "tree".into(),
            x: 5.0,
            y: 5.0,
            z,
            bearing: 0.3,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        let ground = |_: f32, _: f32| Some(3.0);
        let scene = |z: f32| build_with(&[tree(z)], 0, [10.0, 10.0], false, false, &ground, &|_| Ok(f.clone()));
        let on = scene(3.0);
        assert!(on.blocks(7.2, 5.0) && on.blocks(5.0, 2.8), "on the ground: its whole plate");
        let sunk = scene(2.0);
        // (its trunk 1.5 m across where the ground meets it, a metre up)
        assert!(sunk.blocks(5.0, 5.0) && sunk.blocks(5.6, 5.0) && sunk.blocks(5.0, 4.4), "its trunk");
        assert!(!sunk.blocks(6.0, 5.0) && !sunk.blocks(7.2, 5.0) && !sunk.blocks(5.0, 2.8), "not its buried roots' plate");
        let area: f32 = sunk.objects[0].footprint.iter().map(|t| area_2d(&t.map(|q| [q[0], q[1], 0.0])).abs() / 2.0).sum();
        assert!((1.4..1.7).contains(&area), "about an octagon 0.75 m round: {area}");
        let buried = scene(0.5);
        assert!(buried.objects[0].footprint.is_empty() && !buried.blocks(5.0, 5.0), "wholly buried: nothing");
        // A hair under the ground (as any object on a slope): as placed.
        assert_eq!(scene(2.95).objects[0].footprint, on.objects[0].footprint);
    }

    /// A footprint triangle with its corners in a line (a cut can leave one) blocks nothing: the test for a point inside a
    /// triangle holds anywhere for it, so it blocked its whole cell.
    #[test]
    fn a_footprint_sliver_blocks_nothing() {
        let mut f = Flat::default();
        f.mesh.footprint = vec![[[0.5, 0.5], [0.5, 0.5], [0.5, 0.5]], [[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]];
        let f = Arc::new(f);
        let o = Object {
            model: "rock".into(),
            x: 5.0,
            y: 5.0,
            z: 0.0,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        let scene = build_with(&[o], 0, [10.0, 10.0], false, false, &|_, _| None, &|_| Ok(f.clone()));
        assert!(!scene.blocks(4.6, 5.9) && !scene.blocks(5.5, 5.5), "nothing in its cell");
    }

    /// An import's fixed part (a tile's rocks along its cliffs, heights their own about the tile's middle at height 0) with three
    /// rocks on 3 m plates, 2 m out of the ground as imported at 1 m (the first reaching a metre under it, as cliffs do), and a
    /// blocked rim with no model west and east (`ground_then`: the footprint keeps the ground as imported); and the part.
    fn imported_rocks(ground_then: bool) -> (Arc<Flat>, Object) {
        let ring = |cx: f32, r: f32, z: f32| {
            (0..8).map(move |k| {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                [cx + r * a.cos(), r * a.sin(), z]
            })
        };
        let mut f = Flat::default();
        for (cx, foot) in [(-3.0, 0.0), (0.5, 1.0), (4.0, 1.0)] {
            let (low, high): (Vec<_>, Vec<_>) = (ring(cx, 1.0, foot).collect(), ring(cx, 0.5, 3.0).collect());
            for k in 0..8 {
                let j = (k + 1) % 8;
                f.mesh.positions.extend([low[k], low[j], high[j], low[k], high[j], high[k], [cx, 0.0, 3.0], high[k], high[j]]);
            }
            f.mesh.footprint.push([[cx - 1.5, -1.5], [cx + 1.5, -1.5], [cx + 1.5, 1.5]]);
            f.mesh.footprint.push([[cx - 1.5, -1.5], [cx + 1.5, 1.5], [cx - 1.5, 1.5]]);
        }
        for cx in [-3.0, 0.5] {
            f.mesh.footprint.push([[cx - 1.0, 2.5], [cx + 1.0, 2.5], [cx, 3.5]]);
        }
        if ground_then {
            f.footprint_ground = vec![[1.0; 3]; f.mesh.footprint.len()];
        }
        f.mesh.uvs = vec![[0.0; 2]; f.mesh.positions.len()];
        f.mesh.groups = vec![("rock".into(), 0, f.mesh.positions.len() / 3)];
        f.mesh.transparency = vec![0];
        (f.mesh.min, f.mesh.max) = ([-4.0, -1.0, 0.0], [5.0, 1.0, 3.0]);
        f.fixed = true;
        let part = Object {
            model: "@import:t:0000".into(),
            x: 5.0,
            y: 5.0,
            z: 0.0,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        (Arc::new(f), part)
    }

    /// The ground as imported (1 m) west of x 3.75, raised a metre round the second rock to x 7.25, over the third's top past it.
    fn raised(x: f32, _: f32) -> Option<f32> {
        Some(if x < 3.75 {
            1.0
        } else if x < 7.25 {
            2.0
        } else {
            3.5
        })
    }

    /// The rocks of [`imported_rocks`], whose import kept the ground: where the ground was raised over them, each blocks only where
    /// it comes out of the ground, the bare rim nothing; where it wasn't, as imported. Not by the ground at the tile's middle.
    #[test]
    fn an_imported_tiles_rocks_block_where_they_show_above_raised_ground() {
        let (f, part) = imported_rocks(true);
        let scene = build_with(&[part], 0, [12.0, 10.0], false, false, &raised, &|_| Ok(f.clone()));
        assert!(scene.blocks(2.0, 5.0) && scene.blocks(0.7, 3.7) && scene.blocks(3.3, 6.3), "as imported: its whole plate");
        assert!(scene.blocks(2.0, 8.0), "the rim as imported");
        // (its trunk 1.5 m across where the raised ground meets it)
        assert!(scene.blocks(5.5, 5.0) && scene.blocks(6.1, 5.0), "raised a metre: where it comes out of the ground");
        assert!(!scene.blocks(6.6, 5.0) && !scene.blocks(4.3, 3.8), "raised a metre: not its buried plate");
        assert!(!scene.blocks(5.5, 8.0), "the rim under raised ground: nothing");
        assert!(!scene.blocks(9.0, 5.0) && !scene.blocks(8.0, 4.0), "buried: nothing");
    }

    /// An imported fixed part's footprint triangle, 6 m a side, whose ground was raised from nothing at its west corners to 0.4 m
    /// at its east one: it still blocks where the ground was raised less than [`SUNK`], as imported, and only there (its part has
    /// nothing showing above the ground), not all of it or none by its corners' mean.
    #[test]
    fn a_triangle_raised_at_one_corner_blocks_where_it_was_raised_little() {
        let mut f = Flat::default();
        f.mesh.footprint = vec![[[-3.0, -3.0], [3.0, -3.0], [-3.0, 3.0]]];
        f.footprint_ground = vec![[0.0; 3]];
        f.fixed = true;
        let f = Arc::new(f);
        let part = Object {
            model: "@import:t:0000".into(),
            x: 5.0,
            y: 5.0,
            z: 0.0,
            bearing: 0.0,
            tilt: [0.0; 2],
            age: None,
            scale: 1.0,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        };
        let ground = |x: f32, _: f32| Some(0.4 * (x - 2.0) / 6.0);
        let scene = build_with(&[part], 0, [10.0, 10.0], false, false, &ground, &|_| Ok(f.clone()));
        // (Raised more than SUNK east of x 3.5.)
        assert!(scene.blocks(2.5, 5.0) && scene.blocks(3.3, 2.5), "raised less: as imported");
        assert!(!scene.blocks(3.7, 2.5) && !scene.blocks(5.0, 3.0) && !scene.blocks(7.5, 2.2), "raised more: nothing showing");
    }

    /// The rocks of [`imported_rocks`] from an import that kept no ground (and whose original can't be read again): only where
    /// the part lies under the ground all over does it stop blocking.
    #[test]
    fn an_older_imports_rocks_stop_blocking_only_where_buried() {
        let (f, part) = imported_rocks(false);
        let scene = build_with(&[part], 0, [12.0, 10.0], false, false, &raised, &|_| Ok(f.clone()));
        assert!(scene.blocks(2.0, 5.0) && scene.blocks(0.7, 3.7) && scene.blocks(3.3, 6.3), "as imported: its whole plate");
        assert!(scene.blocks(5.5, 5.0) && scene.blocks(4.3, 3.8) && scene.blocks(6.8, 6.2), "showing a metre: its whole plate");
        assert!(scene.blocks(2.0, 8.0) && scene.blocks(5.5, 8.0), "the rims: no model to tell by");
        assert!(!scene.blocks(9.0, 5.0) && !scene.blocks(8.0, 4.0), "buried: nothing");
    }
}
