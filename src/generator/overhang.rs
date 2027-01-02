// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Edge scenery from the halo (`docs/DESIGN-canvas-cut.md`, "Edge scenery", variants G and T): each boundary tile's model reaches
//! out over the halo beside it, so the game draws the real ground beyond the area's edge, lit and culled with the tile. The edge
//! models the client repeats 5 deep stay empty on an area with a halo.
//!
//! - **Ground:** a vertex every 2.5 m, no walkmesh. A 2.5 m cell a shore runs through, or whose ground the coarse grid misses by
//!   more than [`MISS`] (a road's groove, a ditch, a bank), is drawn at the samples' 0.625 m. Cells meet without cracks: an edge takes
//!   the finer side's vertices, and an edge on the area's border takes every vertex of the tile's own outline.
//! - **Its texture:** one [`HALO_BAKE`] pixel picture a halo tile, the paint and the baked shade in it; the ring touching the area
//!   at [`RING_BAKE`], or the area's own bake beside a canvas's cut, which a player crosses and so sees as close as the tile
//!   beside it.
//! - **A chasm:** its walls and floor are meshes of their own, in the materials the area's tiles give them (tile.rs), with the fade.
//! - **Water:** the halo's wet samples as rectangles at their level.
//! - **Trees:** the halo's baked objects, each drawn by the boundary tile nearest it with room for it ([`TILE_HALO_TRIANGLES`]).
//!   A tree [`CARD_FROM`] or more past the edge is cards (`cards`), the rest their models. One its own shader bends and colours goes
//!   in whole (`whole`), not faded.
//! - **Walls and bridges:** the neighbour's, and what is past the edge of a wall that crosses it, with their moss and soil.
//! - **A cave's:** its band's rock up to the roof is left out, black like the area's own rock tops (void), and its ceiling
//!   (`ceiling`) carries on over the band.
//! - **The fade:** everything here is drawn by `ls_fd_fs`, which mixes towards the fog colour from [`crate::shared::FADE`] metres past the area's
//!   edge, so the scenery's end meets the background instead of stopping.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use mg_core::ResType;

use super::cards::{self, Atlas, CARD_FROM};
use super::painter::{mtr_name, tile_mtr};
use super::tile::{CHASM_NO_FOG, Part, part};
use super::{ENTRANCE_DARK, Grid, Painter, TILE, WATER_METRES, height, mdl, shadow_strength, tiles_x, tiles_y, tileset_name, whole};
use crate::{heightmap, objects, paint};

/// A coarse cell's side (m).
const COARSE: f32 = 2.5;
/// Fine cells a coarse cell's side: the samples' 0.625 m.
const FINE: usize = 4;
/// The picture of a halo tile (pixels a side): its paint and shade.
pub(super) const HALO_BAKE: u32 = 128;
/// The picture of a halo tile touching the area's outer edge (pixels a side), at most the area's own bake: in game shots of a
/// road leaving the grassland showcase it showed no line, and saves 8.5 MB on a 16 by 16 area against 512 px. At a canvas's cut
/// a low camera saw a soft line at 256 px, so the ring there is baked at the area's own size; at 128 px a cut showed a band.
pub(super) const RING_BAKE: u32 = 256;
/// The picture size of halo tile (i, j) round an `nx` by `ny` area whose sides `cuts` are a canvas's cuts ([`Halo::cuts`]): for
/// the ring touching it, the area's own bake beside a cut and [`RING_BAKE`] beside an outer edge; [`HALO_BAKE`] beyond.
fn halo_bake(i: i64, j: i64, nx: i64, ny: i64, cuts: [bool; 4]) -> u32 {
    let ring = |v: i64, n: i64| if v < 0 { -v } else { v - n + 1 };
    if ring(i, nx).max(ring(j, ny)) > 1 {
        return HALO_BAKE;
    }
    let by_cut = (i < 0 && cuts[0]) || (i >= nx && cuts[1]) || (j < 0 && cuts[2]) || (j >= ny && cuts[3]);
    let full = super::painter::bake_size();
    if by_cut { full } else { RING_BAKE.min(full) }
}

/// Pixels a side of a halo tile's shadow map (31 cm each): the shade changes slowly that far out.
const HALO_SHADOW: u32 = 32;

/// Pixels a side of halo tile (i, j)'s shadow map round an `nx` by `ny` area: the ring touching it as an area tile's beside it,
/// so a shadow crossing the edge keeps its sharpness; [`HALO_SHADOW`] beyond.
fn halo_shadow_size(i: i64, j: i64, nx: i64, ny: i64) -> u32 {
    let ring = |v: i64, n: i64| if v < 0 { -v } else { v - n + 1 };
    if ring(i, nx).max(ring(j, ny)) > 1 {
        return HALO_SHADOW;
    }
    if super::painter::objects_shade(i, j) { super::painter::SHADOW_MAP_FINE } else { super::painter::SHADOW_MAP }
}

/// Shadow map `m` at (u, v) over its square (0 to 1, rows from the south), bilinear between texel centres.
fn sample(m: &mg_image::Rgba, u: f32, v: f32) -> [f32; 3] {
    let n = m.width as usize;
    let (fx, fy) = ((u * n as f32 - 0.5).clamp(0.0, (n - 1) as f32), (v * n as f32 - 0.5).clamp(0.0, (n - 1) as f32));
    let (a, b) = ((fx.floor() as usize).min(n - 2), (fy.floor() as usize).min(n - 2));
    let (tx, ty) = (fx - a as f32, fy - b as f32);
    [0, 1, 2].map(|k| {
        let at = |a: usize, b: usize| f32::from(m.data[(b * n + a) * 4 + k]) / 255.0;
        (at(a, b) * (1.0 - tx) + at(a + 1, b) * tx) * (1.0 - ty) + (at(a, b + 1) * (1.0 - tx) + at(a + 1, b + 1) * tx) * ty
    })
}

/// The most triangles of the halo's objects one boundary tile draws. A built model takes about 87 bytes a triangle (a 294,511
/// triangle corner tile came to 25.6 MB), and NWSync serves no file over 20 MB: this leaves room for the tile's own ground and
/// objects. A busy band near a corner is shared among the tiles along the edge instead.
const TILE_HALO_TRIANGLES: usize = 100_000;
/// What a card tree costs its tile, near enough (its cards' triangles).
const CARD_TRIANGLES: usize = 32;

/// The boundary tile that draws each of the halo's objects (`(index, x, y, triangles)`, area metres) round an `nx` by `ny` area:
/// the nearest one with room for it under [`TILE_HALO_TRIANGLES`], else the least loaded. Nearest objects choose first, so each
/// stays with the tile beside it where it can; one that can't still draws with the tile it is culled with no worse, as a tile's
/// bounds take in all it draws.
fn share_out(drawn: &[(usize, f32, f32, usize)], nx: usize, ny: usize) -> HashMap<(usize, usize), Vec<usize>> {
    let mut edge: Vec<(usize, usize)> = Vec::new();
    for ty in 0..ny {
        for tx in 0..nx {
            if tx == 0 || ty == 0 || tx + 1 == nx || ty + 1 == ny {
                edge.push((tx, ty));
            }
        }
    }
    // The distance from a point to a tile's square (m).
    let gap = |(tx, ty): (usize, usize), x: f32, y: f32| {
        let d = |v: f32, t: usize| (t as f32 * TILE - v).max(v - (t as f32 + 1.0) * TILE).max(0.0);
        d(x, tx).hypot(d(y, ty))
    };
    let (w, h) = (nx as f32 * TILE, ny as f32 * TILE);
    let outside = |x: f32, y: f32| (-x).max(x - w).max(0.0).hypot((-y).max(y - h).max(0.0));
    let mut order: Vec<&(usize, f32, f32, usize)> = drawn.iter().collect();
    order.sort_by(|a, b| outside(a.1, a.2).total_cmp(&outside(b.1, b.2)).then(a.0.cmp(&b.0)));
    let mut load: HashMap<(usize, usize), usize> = HashMap::new();
    let mut out: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for &&(i, x, y, cost) in &order {
        let mut near: Vec<(usize, usize)> = edge.clone();
        near.sort_by(|a, b| gap(*a, x, y).total_cmp(&gap(*b, x, y)).then(a.cmp(b)));
        let room = |t: &(usize, usize)| load.get(t).copied().unwrap_or(0) + cost <= TILE_HALO_TRIANGLES;
        let tile = near.iter().find(|t| room(t)).copied().unwrap_or_else(|| {
            *near.iter().min_by_key(|t| (load.get(t).copied().unwrap_or(0), gap(**t, x, y).to_bits())).unwrap_or(&(0, 0))
        });
        *load.entry(tile).or_default() += cost;
        out.entry(tile).or_default().push(i);
    }
    for list in out.values_mut() {
        list.sort_unstable();
    }
    out
}

/// A coarse cell whose ground the 2.5 m grid misses by more than this (m) is drawn at the samples' spacing.
const MISS: f32 = 0.25;

/// What the edge scenery holds, counted (triangles).
#[derive(Default)]
pub(super) struct Counts {
    pub(super) ground: AtomicUsize,
    pub(super) water: AtomicUsize,
    pub(super) trees: AtomicUsize,
    pub(super) cards: AtomicUsize,
    pub(super) card_trees: AtomicUsize,
    pub(super) model_trees: AtomicUsize,
    /// Walls and bridges.
    pub(super) built: AtomicUsize,
}

/// The edge scenery of the loaded area, worked out once for every boundary tile.
pub(super) struct Overhang {
    hm: Arc<heightmap::Heightmap>,
    /// Halo tiles beyond each side.
    k: i64,
    /// The coarse cells drawn fine (2.5 m cells, counted from the area's south-west corner).
    fine: HashSet<(i64, i64)>,
    /// The halo's baked objects (indices into the scene's) by the boundary tile that draws them.
    trees: HashMap<(usize, usize), Vec<usize>>,
    /// The fade material of each texture the halo's tree models use.
    materials: BTreeMap<String, String>,
    /// The textures of those models that are left out: see [`crate::models::reads_screen`].
    unseen: HashSet<String>,
    /// The models that go in whole (`whole`), by name.
    whole: HashMap<String, Arc<mg_mdl::Model>>,
    /// Those of walls with moss or soil on, or brighter or darker than their texture (by how much, percent).
    mossy: BTreeMap<(String, i16), String>,
    /// The atlases of the models drawn as cards, and each one's number.
    atlases: BTreeMap<String, (Arc<Atlas>, usize)>,
    /// A cave's ceiling over the halo: its first texture and the metres a repeat; None when the area has none.
    ceiling: Option<(String, f32)>,
    pub(super) counts: Counts,
}

/// The name of halo tile (i, j) (tiles from the area's south-west corner; negative beyond its west or south), `k` tiles of halo:
/// its picture's and its material's.
fn halo_name(i: i64, j: i64, k: i64) -> String {
    format!("{}_h{:02}{:02}", tileset_name(), i + k, j + k)
}

/// A fade material: our shaders, `bitmap`, the area's size for the fade, the fragment shader `fs` (`ls_fd_fs`, or `ls_fdt_fs` for
/// the top of a card).
fn fade_mtr(bitmap: &str, fs: &str) -> String {
    let (w, h) = (tiles_x() as f32 * TILE, tiles_y() as f32 * TILE);
    format!(
        "// NWN Landscaper: edge scenery, fading to the fog colour past the area's edge\ncustomshadervs ls_lm_vs\ncustomshaderfs {fs}\n\
         texture0 {bitmap}\n{}",
        crate::shared::fade_params([w, h], super::painter::edge_fade())
    )
}

/// Material `mtr` (painter.rs `tile_mtr`) past the area's edge: the same, with its shader's fade.
fn past_edge(mtr: &str) -> String {
    let (w, h) = (tiles_x() as f32 * TILE, tiles_y() as f32 * TILE);
    mtr.replace("customshaderfs ls_tp_fs", &format!("customshaderfs {}", crate::shared::FADED_TRIPLANAR_FS))
        .replace("customshaderfs ls_lm_fs", "customshaderfs ls_fd_fs")
        + &crate::shared::fade_params([w, h], super::painter::edge_fade())
}

/// What a halo tree's fade material draws for the name `name` its mesh gives: the picture, and the TXI to give the fade material.
/// A mesh may name a material (an MTR, as the TAP trees' do) rather than a picture: then its `texture0`, and the TXI the game
/// reads for that name (the TAP leaves' punchthrough), since `texture0 <an MTR's name>` finds no picture and draws white.
fn tree_texture(game: &mg_rules::GameData, name: &str) -> (String, Option<Vec<u8>>) {
    let txi = game.resman.get_named(name, ResType::TXI).ok().map(|d| d.to_vec());
    let Ok(d) = game.resman.get_named(name, ResType::MTR) else { return (name.to_string(), txi) };
    let texture0 = String::from_utf8_lossy(&d).lines().find_map(|l| {
        let mut w = l.split_whitespace();
        (w.next().is_some_and(|k| k.eq_ignore_ascii_case("texture0")))
            .then(|| w.next().map(str::to_ascii_lowercase))
            .flatten()
            .filter(|t| t != "null")
    });
    match texture0 {
        Some(t) => {
            let txi = txi.or_else(|| game.resman.get_named(&t, ResType::TXI).ok().map(|d| d.to_vec()));
            (t, txi)
        }
        None => (name.to_string(), txi),
    }
}

impl Overhang {
    /// The loaded area's edge scenery; None without a halo. `dump`: each card atlas written there as a picture. `painter`: for a
    /// cave's ceiling's texture, the area tiles' (tile.rs).
    pub(super) fn plan(dump: Option<&std::path::Path>, painter: Option<&Painter>) -> Result<Option<Overhang>> {
        let Some(hm) = heightmap::current() else { return Ok(None) };
        let Some(halo) = hm.halo.as_ref() else { return Ok(None) };
        let per_tile = (TILE / hm.spacing).round() as usize;
        let k = (halo.n / per_tile) as i64;
        if k == 0 {
            return Ok(None);
        }
        let (nx, ny) = (tiles_x() as i64, tiles_y() as i64);
        let per = (TILE / COARSE) as i64;
        let inside = |ci: i64, cj: i64| (0..nx * per).contains(&ci) && (0..ny * per).contains(&cj);
        let mut fine = HashSet::new();
        for cj in -k * per..(ny + k) * per {
            for ci in -k * per..(nx + k) * per {
                if !inside(ci, cj) && Self::refine(&hm, ci, cj) {
                    fine.insert((ci, cj));
                }
            }
        }
        let (mut trees, mut materials, mut atlases): (HashMap<_, Vec<usize>>, BTreeMap<_, _>, BTreeMap<String, (Arc<Atlas>, usize)>) =
            Default::default();
        let (mut mossy, mut unseen) = (BTreeMap::new(), HashSet::new());
        let mut wholes: HashMap<String, Option<Arc<mg_mdl::Model>>> = HashMap::new();
        if let Some(scene) = objects::scene() {
            // (each with what it costs its tile: its triangles, a card tree's as few as its cards)
            let mut drawn: Vec<(usize, f32, f32, usize)> = Vec::new();
            for (i, o) in scene.objects.iter().enumerate().filter(|(_, o)| o.baked) {
                let triangles: usize = o.groups.iter().map(|g| g.2).sum();
                let Some(placed) = hm.objects.get(i).filter(|_| !aged(o)) else {
                    // An object that has aged, a wall's part or a bridge, which has no place of its own.
                    if o.halo || (o.what.starts_with(objects::WALL) && crosses(o, hm.size())) {
                        drawn.push((i, (o.min[0] + o.max[0]) / 2.0, (o.min[1] + o.max[1]) / 2.0, triangles));
                        for (k, (texture, ..)) in o.groups.iter().enumerate() {
                            let key = texture.to_ascii_lowercase();
                            if let Some(tone) = mossy_tone(o, k) {
                                let n = mossy.len();
                                mossy.entry((key, tone)).or_insert_with(|| format!("{}_w{n}", tileset_name()));
                            } else {
                                let n = materials.len();
                                materials.entry(key).or_insert_with(|| format!("{}_f{n}", tileset_name()));
                            }
                        }
                    }
                    continue;
                };
                if !o.halo {
                    continue;
                }
                drawn.push((i, placed.x, placed.y, triangles));
                // (one atlas a model however its name is cased: the game's resrefs aren't)
                let model = placed.model.to_ascii_lowercase();
                let whole = wholes.entry(model.clone()).or_insert_with_key(|m| whole::needed(crate::models::game().ok()?, m));
                if whole.is_some() {
                    continue;
                }
                if past(&hm, placed.x, placed.y) >= CARD_FROM && cards::is_tree(&model) {
                    if !atlases.contains_key(&model) {
                        match cards::atlas(&placed.model) {
                            Ok(a) => {
                                if let Some(dir) = dump {
                                    cards::dump(dir, &model, &a)?;
                                }
                                let n = atlases.len();
                                atlases.insert(model.clone(), (Arc::new(a), n));
                            }
                            Err(e) => progress!("  {}: drawn as its model past the edge, no cards ({e:#})", placed.model),
                        }
                    }
                    if atlases.contains_key(&model) {
                        continue;
                    }
                }
                for (texture, _, _, _) in &o.groups {
                    // (the fade's material would draw what its shader reads off the screen as a solid block)
                    if crate::models::game().is_ok_and(|g| crate::models::reads_screen(g, texture)) {
                        unseen.insert(texture.to_ascii_lowercase());
                        continue;
                    }
                    let n = materials.len();
                    materials.entry(texture.to_ascii_lowercase()).or_insert_with(|| format!("{}_f{n}", tileset_name()));
                }
            }
            for d in &mut drawn {
                let Some(model) = hm.objects.get(d.0).filter(|o| o.age.is_none()).map(|o| o.model.to_ascii_lowercase()) else { continue };
                if atlases.contains_key(&model) && past(&hm, d.1, d.2) >= CARD_FROM {
                    d.3 = CARD_TRIANGLES;
                }
            }
            trees = share_out(&drawn, nx as usize, ny as usize);
        }
        let whole = wholes.into_iter().filter_map(|(name, m)| Some((name, m?))).collect();
        let ceiling = (hm.underground && hm.roof.is_some() && hm.export_settings().ceiling).then(|| {
            painter
                .and_then(|p| p.ceiling_paints().first().map(|c| (c.bitmap.clone(), c.repeat.metres)))
                .unwrap_or_else(|| ("ttr01_rock00".to_string(), paint::TEXTURE_METRES))
        });
        Ok(Some(Overhang { hm, k, fine, trees, materials, unseen, whole, mossy, atlases, ceiling, counts: Counts::default() }))
    }

    /// Whether coarse cell (ci, cj) is drawn fine: a shore runs through it (wet and dry samples in it), or the coarse grid misses its
    /// ground by more than [`MISS`].
    fn refine(hm: &heightmap::Heightmap, ci: i64, cj: i64) -> bool {
        let f = FINE as i64;
        let (i0, j0) = (ci * f, cj * f);
        let corner = |a: i64, b: i64| hm.sample_height(i0 + a * f, j0 + b * f);
        let (h00, h10, h01, h11) = (corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1));
        let mut wet = (false, false);
        for b in 0..=f {
            for a in 0..=f {
                if hm.surface_level(i0 + a, j0 + b).is_some() {
                    wet.0 = true;
                } else {
                    wet.1 = true;
                }
                let (u, v) = (a as f32 / f as f32, b as f32 / f as f32);
                let coarse = (h00 * (1.0 - u) + h10 * u) * (1.0 - v) + (h01 * (1.0 - u) + h11 * u) * v;
                if (hm.sample_height(i0 + a, j0 + b) - coarse).abs() > MISS {
                    return true;
                }
            }
        }
        wet.0 && wet.1
    }

    /// The halo tiles boundary tile (tx, ty) draws: the row of halo tiles beyond each of its sides on the border, and at a corner
    /// of the area the block beyond it.
    fn owned(&self, tx: usize, ty: usize) -> Vec<(i64, i64)> {
        let (nx, ny, k) = (tiles_x() as i64, tiles_y() as i64, self.k);
        let (tx, ty) = (tx as i64, ty as i64);
        let (west, east, south, north) = (tx == 0, tx == nx - 1, ty == 0, ty == ny - 1);
        let mut out = Vec::new();
        let xs = |lo: bool, hi: bool| -> Vec<i64> {
            let mut v = Vec::new();
            if lo {
                v.extend(-k..0);
            }
            if hi {
                v.extend(nx..nx + k);
            }
            v
        };
        let ys = |lo: bool, hi: bool| -> Vec<i64> {
            let mut v = Vec::new();
            if lo {
                v.extend(-k..0);
            }
            if hi {
                v.extend(ny..ny + k);
            }
            v
        };
        for i in xs(west, east) {
            out.push((i, ty));
        }
        for j in ys(south, north) {
            out.push((tx, j));
        }
        for i in xs(west, east) {
            for j in ys(south, north) {
                out.push((i, j));
            }
        }
        out
    }

    /// Every halo tile, with its picture as a DDS and its material.
    pub(super) fn textures(&self, painter: Option<&Painter>) -> Vec<Vec<(String, ResType, Vec<u8>)>> {
        let (nx, ny, k) = (tiles_x() as i64, tiles_y() as i64, self.k);
        let tiles: Vec<(i64, i64)> = (-k..ny + k)
            .flat_map(|j| (-k..nx + k).map(move |i| (i, j)))
            .filter(|&(i, j)| !((0..nx).contains(&i) && (0..ny).contains(&j)))
            .collect();
        let strength = shadow_strength();
        let hm = self.hm.clone();
        super::in_parallel(&tiles, |(i, j)| {
            let (ox, oy) = (i as f32 * TILE, j as f32 * TILE);
            // The area's own shadow map over the square, objects' shadows and all, so the shade runs on across the edge.
            let shade = super::painter::shadowed(i, j, strength)
                .then(|| super::painter::square_shadow_map(i, j, halo_shadow_size(i, j, nx, ny), strength));
            let shade_at = |u: f32, v: f32| shade.as_ref().map_or([1.0; 3], |m| sample(m, u, v));
            let name = halo_name(i, j, k);
            // Blended ground: score maps and the shade as a shadow map (texture7), drawn by `ls_blf_fs`.
            if let Some((p, paints)) = painter.and_then(|p| p.blend_square(i, j).map(|m| (p, m))) {
                let size = super::painter::maps_size(&paints);
                let mut out = Vec::new();
                let mut maps = Vec::new();
                for (n, img) in p.score_maps_over(ox, oy, &paints, size).iter().enumerate() {
                    let map = format!("{name}{}", ['b', 'c'][n]);
                    out.push((map.clone(), ResType::TGA, super::painter::score_tga(img, paints.len(), n)));
                    maps.push(map);
                }
                let n = shade.as_ref().map_or(HALO_SHADOW, |m| m.width);
                let shade_map = paint::picture(n, n, |px, py| {
                    let (u, v) = ((px as f32 + 0.5) / n as f32, (py as f32 + 0.5) / n as f32);
                    shade_at(u, v)
                });
                let shade = format!("{name}l");
                out.push((shade.clone(), ResType::DDS, paint::dds(&shade_map)));
                let area = [tiles_x() as f32 * TILE, tiles_y() as f32 * TILE];
                let mtr = super::painter::blend_mtr_over(p, [ox, oy], &paints, &maps, Some(&shade), Some(area));
                out.push((name, ResType::MTR, mtr.into_bytes()));
                return out;
            }
            let size = halo_bake(i, j, nx, ny, hm.halo.as_ref().map_or([false; 4], |h| h.cuts));
            let colour = painter.map(|p| p.bake_square(ox, oy, size));
            let picture = paint::picture(size, size, |px, py| {
                let (u, v) = ((px as f32 + 0.5) / size as f32, (py as f32 + 0.5) / size as f32);
                let c = colour.as_ref().map_or([0.30, 0.38, 0.18], |c| {
                    let p = c.pixel(px, py);
                    [f32::from(p[0]) / 255.0, f32::from(p[1]) / 255.0, f32::from(p[2]) / 255.0]
                });
                // The shade multiplies the picture as the shader multiplies the light by a shadow map, both in the texture's
                // colour space.
                let s = shade_at(u, v);
                [0, 1, 2].map(|k| c[k] * s[k])
            });
            let mtr = fade_mtr(&name, "ls_fd_fs");
            let dds = crate::dds::dds_with(&picture, hm.smaller_download());
            vec![(name.clone(), ResType::DDS, dds), (name, ResType::MTR, mtr.into_bytes())]
        })
    }

    /// The fade materials of the halo's tree textures and cards, their TXIs, and the card atlases: (resref, MTR), (resref, TXI) and
    /// (resref, DDS).
    #[expect(clippy::type_complexity, reason = "three plain lists of named files")]
    pub(super) fn materials(&self) -> (Vec<(String, String)>, Vec<(String, Vec<u8>)>, Vec<(String, Vec<u8>)>) {
        let game = crate::models::game().ok();
        let mut mtrs = Vec::new();
        let mut txis = Vec::new();
        for (t, m) in &self.materials {
            let (bitmap, txi) = game.map_or_else(|| (t.clone(), None), |g| tree_texture(g, t));
            mtrs.push((m.clone(), fade_mtr(&bitmap, "ls_fd_fs")));
            if let Some(d) = txi {
                txis.push((m.clone(), d));
            }
        }
        for ((t, tone), m) in &self.mossy {
            let (bitmap, _) = game.map_or_else(|| (t.clone(), None), |g| tree_texture(g, t));
            if *tone == crate::ageing::AGED {
                let mtr = fade_mtr(&bitmap, crate::shared::FADED_AGED_FS);
                mtrs.push((m.clone(), format!("{mtr}texture1 {}\ntexture8 {}\n", crate::wall::MOSS, crate::ageing::BRICKS)));
                continue;
            }
            let tone = f32::from(*tone) / 100.0;
            let mtr = fade_mtr(&bitmap, crate::shared::FADED_MOSS_FS);
            mtrs.push((m.clone(), format!("{mtr}texture1 {}\nparameter float lsTone {tone:.2}\n", crate::wall::MOSS)));
        }
        let mut atlases = Vec::new();
        for (model, (a, n)) in &self.atlases {
            let atlas = cards::atlas_name(model);
            mtrs.push((self.card_mtr(*n, false), fade_mtr(&atlas, "ls_fd_fs")));
            mtrs.push((self.card_mtr(*n, true), fade_mtr(&atlas, "ls_fdt_fs")));
            atlases.push((atlas, cards::dds(&a.image)));
        }
        if let Some((bitmap, _)) = &self.ceiling {
            mtrs.push((self.ceiling_mtr(), fade_mtr(bitmap, "ls_fd_fs")));
        }
        (mtrs, txis, atlases)
    }

    /// A cave's ceiling's fade material over the halo (no halo tile's name has letters after its `_h`).
    fn ceiling_mtr(&self) -> String {
        format!("{}_hceil", tileset_name())
    }

    fn card_mtr(&self, n: usize, top: bool) -> String {
        format!("{}_{}{n}", tileset_name(), if top { 't' } else { 'c' })
    }

    /// The edge scenery's nodes for boundary tile (tx, ty) (empty for any other), in its model `name` whose (0, 0, 0) is area point
    /// `origin`. `g`: the tile's ground mesh as drawn (tile-centred), whose vertices on the area's border the scenery meets. `mtrs`:
    /// the tile's materials, which those of a chasm's walls and floor join.
    #[expect(clippy::too_many_arguments, reason = "the tile's own pieces, as tile.rs has them")]
    pub(super) fn nodes(
        &self,
        name: &str,
        tx: usize,
        ty: usize,
        g: &Grid,
        origin: [f32; 3],
        painter: Option<&Painter>,
        mtrs: &mut Vec<(String, String)>,
    ) -> String {
        let owned = self.owned(tx, ty);
        let mut s = String::new();
        if owned.is_empty() && !self.trees.contains_key(&(tx, ty)) {
            return s;
        }
        let [ox, oy, base] = origin;
        let (w, h) = (tiles_x() as f32 * TILE, tiles_y() as f32 * TILE);
        // The tile's vertices on the area's border, in area metres, by side (west, east, south, north), sorted along it.
        let mut outline: [Vec<[f32; 3]>; 4] = Default::default();
        for v in &g.verts {
            let p = [v[0] + ox, v[1] + oy, v[2] + base];
            for (side, on) in
                [p[0].abs() < 1e-3, (p[0] - w).abs() < 1e-3, p[1].abs() < 1e-3, (p[1] - h).abs() < 1e-3].into_iter().enumerate()
            {
                if on {
                    outline[side].push(p);
                }
            }
        }
        for (side, l) in outline.iter_mut().enumerate() {
            let along = if side < 2 { 1 } else { 0 };
            l.sort_by(|a, b| a[along].total_cmp(&b[along]));
            l.dedup_by(|a, b| (a[along] - b[along]).abs() < 1e-4);
        }
        let mesh = Mesh { fine: &self.fine, outline: &outline, size: [w, h] };
        for (n, &(i, j)) in owned.iter().enumerate() {
            let (verts, mut faces) = mesh.tile(i, j);
            // (a cave's rock up to its roof: void, as the area's rock tops)
            if self.hm.underground {
                below_roof(&verts, &mut faces, &|x, y| self.hm.roof_at(x, y));
            }
            if let Some((bitmap, metres)) = &self.ceiling
                && let Some(c) = super::ceiling::ceiling(
                    i,
                    j,
                    &|x, y| self.hm.roof_at(x, y),
                    &|x, y| self.floor(x, y),
                    self.hm.export_settings().ceiling_relief,
                )
            {
                let local: Vec<[f32; 3]> = c.verts.iter().map(|p| [p[0] - ox, p[1] - oy, p[2] - base]).collect();
                let uvs: Vec<[f32; 2]> = c.verts.iter().map(|p| [p[0] / metres, p[1] / metres]).collect();
                let props = format!("  materialname {}\n", self.ceiling_mtr());
                mdl::write_node(
                    &mut s,
                    &format!("{name}_hc{n}"),
                    name,
                    bitmap,
                    &props,
                    &local,
                    None,
                    &uvs,
                    None,
                    None,
                    &c.tris,
                    &c.tris,
                    &[],
                );
            }
            if faces.is_empty() {
                continue;
            }
            self.counts.ground.fetch_add(faces.len(), Ordering::Relaxed);
            let (x0, y0) = (i as f32 * TILE, j as f32 * TILE);
            // (the halo tile's picture, a library texture's side and the depths all go by area metres: `origin`)
            let square = |v: [f32; 3]| [v[0] + ox - x0, v[1] + oy - y0].map(|d| (d / TILE).clamp(0.002, 0.998));
            let g = Grid { verts: verts.iter().map(|p| [p[0] - ox, p[1] - oy, p[2] - base]).collect(), tris: faces };
            // As the area's tiles: steep ground and a chasm's walls and floor are meshes of their own, so the rim's ground isn't
            // drawn by the wall's slope, nor the wall by the rim's.
            let (mut ground, mut rock, mut walls, mut floor) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for &t in &g.tris {
                match part(Some(&*self.hm), t.map(|v| g.verts[v as usize]), origin) {
                    Part::Ground | Part::Void => ground.push(t),
                    Part::Rock => rock.push(t),
                    Part::Wall => walls.push(t),
                    Part::Floor => floor.push(t),
                }
            }
            let tex = halo_name(i, j, self.k);
            let blended = self.hm.ground() == crate::atmosphere::Ground::Blended;
            // (a picture isn't blended by the slope: one mesh does)
            if !blended {
                ground.append(&mut rock);
            }
            for (node, faces) in [("h", &ground), ("hr", &rock)] {
                if faces.is_empty() {
                    continue;
                }
                let (verts, faces) = mdl::used(&g, faces);
                let normals: Vec<[f32; 3]> = verts.iter().map(|p| self.hm.normal(p[0] + ox, p[1] + oy)).collect();
                let uvs: Vec<[f32; 2]> = verts.iter().map(|v| square(*v)).collect();
                let slopes = blended.then(|| mdl::blend_uvs(&verts, &faces, origin, None));
                mdl::write_node(
                    &mut s,
                    &format!("{name}_{node}{n}"),
                    name,
                    &tex,
                    &format!("  materialname {tex}\n"),
                    &verts,
                    Some(&normals),
                    &uvs,
                    blended.then_some(uvs.as_slice()),
                    slopes.as_deref(),
                    &faces,
                    &faces,
                    &[],
                );
            }
            if !floor.is_empty() {
                let mat = material(mtrs, name, past_edge(&super::tile::chasm_floor_mtr()));
                let props = format!("  materialname {mat}\n");
                mdl::trimesh_with(&mut s, &format!("{name}_hcf{n}"), name, ENTRANCE_DARK, &props, &g, &floor, |v| [v[0], v[1]]);
            }
            if !walls.is_empty() {
                let texture = wall_paint(
                    painter,
                    (i, j),
                    walls.iter().map(|t| {
                        let c = t.map(|v| g.verts[v as usize]);
                        [(c[0][0] + c[1][0] + c[2][0]) / 3.0 + ox, (c[0][1] + c[1][1] + c[2][1]) / 3.0 + oy]
                    }),
                );
                let (bitmap, repeat) = match texture {
                    Some((bitmap, repeat)) => (bitmap, Some(repeat)),
                    None => (tex.clone(), None),
                };
                let mtr = tile_mtr(&bitmap, Some(crate::shared::CHASM_FADE), repeat) + CHASM_NO_FOG;
                let mat = material(mtrs, name, past_edge(&mtr));
                let depth = |v: [f32; 3]| self.hm.chasm_fall(v[0] + ox, v[1] + oy);
                let fade = |v: [f32; 3]| [crate::shared::chasm_fade_u(depth(v) / heightmap::CHASM_DEPTH), 0.5];
                mdl::terrain_mesh(
                    &mut s,
                    &format!("{name}_hcw{n}"),
                    name,
                    &bitmap,
                    &format!("  materialname {mat}\n"),
                    &g,
                    &walls,
                    origin,
                    repeat.map_or(mdl::Mapping::Vertex(&square), mdl::Mapping::Boxed),
                    Some(&fade),
                    &[],
                    mdl::Slopes::Wall,
                );
            }
            if let Some(water) = self.water(i, j) {
                self.counts.water.fetch_add(water.len() / 3, Ordering::Relaxed);
                let verts: Vec<[f32; 3]> = water.iter().map(|p| [p[0] - ox, p[1] - oy, p[2] - base]).collect();
                let uvs: Vec<[f32; 2]> = water.iter().map(|p| [p[0] / WATER_METRES, p[1] / WATER_METRES]).collect();
                let (wtex, wprops) = super::water_mesh();
                mdl::trimesh_listed(&mut s, &format!("{name}_hw{n}"), name, &wtex, &wprops, &verts, &uvs, None, None, None);
            }
        }
        if let Some(list) = self.trees.get(&(tx, ty)) {
            self.tree_nodes(&mut s, name, list, origin);
        }
        s
    }

    /// The ground or the water's surface at area point (x, y), the higher.
    fn floor(&self, x: f32, y: f32) -> f32 {
        let g = self.hm.at(x, y);
        self.hm.water_at(x, y).map_or(g, |w| w.max(g))
    }

    /// Halo tile (i, j)'s water: each row's run of wet sample cells at one level as a rectangle, and each sloping cell as its own quad
    /// (two triangles, three vertices each, area metres); None when dry.
    fn water(&self, i: i64, j: i64) -> Option<Vec<[f32; 3]>> {
        let hm = &self.hm;
        let per = (TILE / hm.spacing).round() as i64;
        let sp = hm.spacing;
        // (A cell's surface as the area's tiles draw it; one that slopes, down a step or a drop, is a quad of its own.)
        let mut out = Vec::new();
        const FULL: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let flat = |q: &[[f32; 3]; 4]| (0..4).all(|k| q[k][2].to_bits() == q[0][2].to_bits() && q[k][..2] == FULL[k]);
        let level = |a: i64, b: i64| match hm.cell_surface(a, b).as_slice() {
            [q] if flat(q) => Some(q[0][2]),
            _ => None,
        };
        for b in j * per..(j + 1) * per {
            for a in i * per..(i + 1) * per {
                if level(a, b).is_some() {
                    continue;
                }
                for q in hm.cell_surface(a, b) {
                    let p = q.map(|[u, v, z]| [(a as f32 + u) * sp, (b as f32 + v) * sp, z]);
                    out.extend([p[0], p[1], p[2], p[0], p[2], p[3]]);
                }
            }
        }
        // Runs per row, then runs that repeat on the next row joined into one rectangle.
        let mut open: HashMap<(i64, i64, u32), i64> = HashMap::new();
        let mut rects: Vec<(i64, i64, i64, i64, f32)> = Vec::new();
        for b in j * per..=(j + 1) * per {
            let mut runs: Vec<(i64, i64, u32)> = Vec::new();
            if b < (j + 1) * per {
                let mut a = i * per;
                while a < (i + 1) * per {
                    if let Some(l) = level(a, b) {
                        let start = a;
                        while a < (i + 1) * per && level(a, b).is_some_and(|m| m.to_bits() == l.to_bits()) {
                            a += 1;
                        }
                        runs.push((start, a, l.to_bits()));
                    } else {
                        a += 1;
                    }
                }
            }
            let mut next = HashMap::new();
            for r in &runs {
                next.insert(*r, open.remove(r).unwrap_or(b));
            }
            for ((a0, a1, l), b0) in open.drain() {
                rects.push((a0, b0, a1, b, f32::from_bits(l)));
            }
            open = next;
        }
        if rects.is_empty() && out.is_empty() {
            return None;
        }
        rects.sort_by_key(|r| (r.1, r.0));
        for (a0, b0, a1, b1, l) in rects {
            let (x0, y0, x1, y1) = (a0 as f32 * sp, b0 as f32 * sp, a1 as f32 * sp, b1 as f32 * sp);
            out.extend([[x0, y0, l], [x1, y0, l], [x1, y1, l], [x0, y0, l], [x1, y1, l], [x0, y1, l]]);
        }
        Some(out)
    }

    /// Wall part or bridge `o` (the scene's object `i`), what of it is past the area's edge.
    fn built_nodes(&self, models: &mut mdl::Batches, i: usize, o: &objects::Placed, [ox, oy, base]: [f32; 3]) {
        // (to the millimetre, as a tile's own walls are)
        let short = |v: f32| (v * 1e3).round() / 1e3;
        let smooth = !o.normals.is_empty();
        for (k, (texture, first, count, hint)) in o.groups.iter().enumerate() {
            let tone = mossy_tone(o, k);
            let plain = mdl::Look::new(texture, *hint, false, o.glow.get(k), smooth);
            let look = mdl::Look { mossy: tone.is_some(), tone: tone.unwrap_or(0), ..plain };
            let mut part = mdl::Batch::default();
            for t in *first..first + count {
                let c = [3 * t, 3 * t + 1, 3 * t + 2];
                let tri = c.map(|k| o.positions[k]);
                let piece = (tri, c.map(|k| o.uvs[k]), if smooth { c.map(|k| o.normals[k]) } else { [[0.0; 3]; 3] });
                let pieces = if o.halo { vec![piece] } else { outside(piece, self.hm.size()) };
                for (p, u, n) in pieces {
                    if tone.is_some() {
                        let moss = c.map(|k| o.moss.get(k).copied().unwrap_or(0.0));
                        let soil = c.map(|k| o.soil.get(k).copied().unwrap_or_default());
                        // (nothing past the edge is shaded, but the moss goes with the shade)
                        part.shade.extend([1.0; 3]);
                        part.moss.extend(p.map(|v| short(super::tile::between(&tri, moss, v))));
                        part.soil.extend(p.map(|v| [0, 1].map(|k| short(super::tile::between(&tri, soil.map(|s| s[k]), v)))));
                    }
                    part.verts.extend(p.map(|v| [v[0] - ox, v[1] - oy, v[2] - base].map(short)));
                    part.uvs.extend(u);
                    if smooth {
                        part.normals.extend(n);
                    }
                }
            }
            self.counts.built.fetch_add(part.verts.len() / 3, Ordering::Relaxed);
            models.get(i, k, look).append(part);
        }
    }

    /// The halo's trees that boundary tile `origin` draws: cards past [`CARD_FROM`], else their models' triangles.
    fn tree_nodes(&self, s: &mut String, name: &str, list: &[usize], origin: [f32; 3]) {
        let Some(scene) = objects::scene() else { return };
        let [ox, oy, base] = origin;
        // Card triangles by model: the sides and the tops, each one node.
        let mut sides: BTreeMap<usize, (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>)> = BTreeMap::new();
        let mut tops: BTreeMap<usize, (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>)> = BTreeMap::new();
        // The rest as their models, one node a look.
        let mut models = mdl::Batches::new();
        for &i in list {
            let Some(o) = scene.objects.get(i) else { continue };
            let card =
                |p: &heightmap::Object| self.atlases.get(&p.model.to_ascii_lowercase()).filter(|_| past(&self.hm, p.x, p.y) >= CARD_FROM);
            let Some(p) = self.hm.objects.get(i).filter(|_| !aged(o)) else {
                self.built_nodes(&mut models, i, o, origin);
                continue;
            };
            if let Some((a, n)) = card(p) {
                self.counts.card_trees.fetch_add(1, Ordering::Relaxed);
                let (sn, cs) = p.bearing.sin_cos();
                let turn =
                    |v: [f32; 3], scale: f32| [cs * v[0] * scale - sn * v[1] * scale, sn * v[0] * scale + cs * v[1] * scale, v[2] * scale];
                let all = cards::cards(a, true);
                for (k, (v, nrm, uv)) in all.into_iter().enumerate() {
                    let q = turn(v, p.scale);
                    let at = [p.x + q[0] - ox, p.y + q[1] - oy, p.z + q[2] - base];
                    let nm = turn(nrm, 1.0);
                    let into = if k < 24 { sides.entry(*n).or_default() } else { tops.entry(*n).or_default() };
                    into.0.push(at);
                    into.1.push(nm);
                    into.2.push(uv);
                }
                continue;
            }
            self.counts.model_trees.fetch_add(1, Ordering::Relaxed);
            if let Some(model) = self.whole.get(&p.model.to_ascii_lowercase()) {
                let stand = whole::Stand { at: [p.x - ox, p.y - oy, p.z - base], bearing: p.bearing, scale: p.scale };
                s.push_str(&whole::nodes(name, i, model, &stand));
                self.counts.trees.fetch_add(o.groups.iter().map(|g| g.2).sum(), Ordering::Relaxed);
                continue;
            }
            let smooth = !o.normals.is_empty();
            for (k, (texture, first, count, hint)) in o.groups.iter().enumerate() {
                if *count == 0 || self.unseen.contains(&texture.to_ascii_lowercase()) {
                    continue;
                }
                let b = models.get(i, k, mdl::Look::new(texture, *hint, false, o.glow.get(k), smooth));
                let corners = 3 * first..3 * (first + count);
                b.verts.extend(o.positions[corners.clone()].iter().map(|v| [v[0] - ox, v[1] - oy, v[2] - base]));
                b.uvs.extend_from_slice(&o.uvs[corners.clone()]);
                if smooth {
                    b.normals.extend_from_slice(&o.normals[corners]);
                }
                self.counts.trees.fetch_add(*count, Ordering::Relaxed);
            }
        }
        models.write(s, &format!("{name}_ht"), &mut 0, name, |look| {
            let key = look.texture.to_ascii_lowercase();
            if look.mossy { self.mossy.get(&(key, look.tone)) } else { self.materials.get(&key) }
                .map_or_else(String::new, |m| format!("  materialname {m}\n"))
        });
        for (top, map) in [(false, sides), (true, tops)] {
            for (n, (verts, normals, uvs)) in map {
                let Some(model) = self.atlases.iter().find(|(_, (_, m))| *m == n).map(|(model, _)| model) else { continue };
                self.counts.cards.fetch_add(verts.len() / 3, Ordering::Relaxed);
                let props = format!("  transparencyhint 1\n  materialname {}\n", self.card_mtr(n, top));
                // (in nodes the game can hold: every card's corners are its own, so the vertices run out first)
                let per = 3 * mdl::NODE_FACES.min(mdl::NODE_VERTICES / 3);
                for (part, start) in (0..verts.len()).step_by(per).enumerate() {
                    let end = (start + per).min(verts.len());
                    let faces: Vec<[u32; 3]> = (0..(end - start) as u32 / 3).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
                    let kind = if top { "bt" } else { "bc" };
                    let node = if part == 0 { format!("{name}_{kind}{n}") } else { format!("{name}_{kind}{n}_{part}") };
                    mdl::write_node(
                        s,
                        &node,
                        name,
                        &cards::atlas_name(model),
                        &props,
                        &verts[start..end],
                        Some(&normals[start..end]),
                        &uvs[start..end],
                        None,
                        None,
                        &faces,
                        &faces,
                        &[],
                    );
                }
            }
        }
    }
}

/// Whether `o` is partly past the edge of the area of `size` (m).
fn crosses(o: &objects::Placed, size: [f32; 2]) -> bool {
    (0..2).any(|k| o.min[k] < 0.0 || o.max[k] > size[k])
}

/// Whether `o` is drawn by the ageing shader.
fn aged(o: &objects::Placed) -> bool {
    o.tones.contains(&crate::ageing::AGED)
}

/// How much brighter (percent) group `k` of wall part `o` is than its texture, when that, moss or soil has it drawn by the walls'
/// own shader; None when it is drawn plain.
fn mossy_tone(o: &objects::Placed, k: usize) -> Option<i16> {
    let tone = o.tones.get(k).copied().unwrap_or(0);
    let (_, first, count, _) = o.groups[k];
    let corners = 3 * first..3 * (first + count);
    (tone != 0 || objects::grown(&o.moss, &o.soil, corners)).then_some(tone)
}

/// What of a triangle is past the edge of the area of `size` (m).
fn outside(piece: objects::Piece, [w, h]: [f32; 2]) -> Vec<objects::Piece> {
    const FAR: f32 = 1e5;
    [[-FAR, 0.0, -FAR, FAR], [w, FAR, -FAR, FAR], [0.0, w, -FAR, 0.0], [0.0, w, h, FAR]]
        .into_iter()
        .flat_map(|[x0, x1, y0, y1]| objects::clip(piece, x0, x1, y0, y1))
        .collect()
}

/// How far area point (x, y) is past the area's edge (m): 0 inside, else to the nearest point of the area, as the fade measures.
fn past(hm: &heightmap::Heightmap, x: f32, y: f32) -> f32 {
    let (w, h) = (hm.tiles as f32 * TILE, hm.tiles_y as f32 * TILE);
    let (dx, dy) = ((-x).max(x - w).max(0.0), (-y).max(y - h).max(0.0));
    (dx * dx + dy * dy).sqrt()
}

/// The name of material `text` of tile model `name`, made and added to `mtrs` unless the tile has it.
fn material(mtrs: &mut Vec<(String, String)>, name: &str, text: String) -> String {
    if let Some((mat, _)) = mtrs.iter().find(|(_, t)| *t == text) {
        return mat.clone();
    }
    let mat = mtr_name(name, mtrs.len());
    mtrs.push((mat.clone(), text));
    mat
}

/// The library texture a chasm's walls in halo tile (i, j) are drawn in, as tile.rs picks the area's: the one painted nearest most of
/// them (`middles`). None for an import's picture, which the halo tile's own carries on.
fn wall_paint(painter: Option<&Painter>, (i, j): (i64, i64), middles: impl Iterator<Item = [f32; 2]>) -> Option<(String, paint::Repeat)> {
    let Some(p) = painter else { return Some(("ttr01_rock00".to_string(), paint::Repeat::PLAIN)) };
    let mut count: BTreeMap<u8, usize> = BTreeMap::new();
    for [x, y] in middles {
        *count.entry(p.nearest(x, y)).or_default() += 1;
    }
    let most = count.iter().filter(|(m, _)| !p.imported(**m)).max_by_key(|(_, n)| **n).map(|(m, _)| *m);
    // (blended ground has no picture of its own: painter.rs `blend_square`)
    let m = most.or_else(|| p.blend_square(i, j).map(|m| m[0]))?;
    Some((paint::resref(&p.hm.palette[m as usize]), p.repeat(m)))
}

/// The halo's ground, meshed: what a halo tile's cells need to know about their neighbours.
struct Mesh<'a> {
    fine: &'a HashSet<(i64, i64)>,
    /// The boundary tile's vertices on the area's border: west, east, south, north (area metres, sorted along the side).
    outline: &'a [Vec<[f32; 3]>; 4],
    size: [f32; 2],
}

impl Mesh<'_> {
    /// Halo tile (i, j)'s ground: vertices (area metres) and triangles, counter-clockwise from above.
    fn tile(&self, i: i64, j: i64) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
        let per = (TILE / COARSE) as i64;
        let mut verts: Vec<[f32; 3]> = Vec::new();
        let mut index: HashMap<(i64, i64), u32> = HashMap::new();
        let mut faces = Vec::new();
        for cj in j * per..(j + 1) * per {
            for ci in i * per..(i + 1) * per {
                let (x0, y0) = (ci as f32 * COARSE, cj as f32 * COARSE);
                if self.fine.contains(&(ci, cj)) {
                    let f = COARSE / FINE as f32;
                    for b in 0..FINE {
                        for a in 0..FINE {
                            let (fx, fy) = (x0 + a as f32 * f, y0 + b as f32 * f);
                            self.cell([fx, fy], [fx + f, fy + f], false, &mut verts, &mut index, &mut faces);
                        }
                    }
                } else {
                    self.cell([x0, y0], [x0 + COARSE, y0 + COARSE], true, &mut verts, &mut index, &mut faces);
                }
            }
        }
        (verts, faces)
    }

    /// Whether area point (x, y) is inside the area (not on its border).
    fn inside(&self, x: f32, y: f32) -> bool {
        x > 1e-3 && y > 1e-3 && x < self.size[0] - 1e-3 && y < self.size[1] - 1e-3
    }

    /// Which side of the area's border (x, y) lies on, if any: 0 west, 1 east, 2 south, 3 north.
    fn border(&self, x: f32, y: f32) -> Option<usize> {
        let (w, h) = (self.size[0], self.size[1]);
        let on_x = (-1e-3..=w + 1e-3).contains(&x);
        let on_y = (-1e-3..=h + 1e-3).contains(&y);
        if x.abs() < 1e-3 && on_y {
            Some(0)
        } else if (x - w).abs() < 1e-3 && on_y {
            Some(1)
        } else if y.abs() < 1e-3 && on_x {
            Some(2)
        } else if (y - h).abs() < 1e-3 && on_x {
            Some(3)
        } else {
            None
        }
    }

    /// The point (x, y) on the ground: on the area's border, on the tile's outline there (linear between its vertices, so the two
    /// meshes share the line), else the ground's height.
    fn point(&self, x: f32, y: f32) -> [f32; 3] {
        if let Some(side) = self.border(x, y) {
            let l = &self.outline[side];
            let (along, t) = if side < 2 { (1, y) } else { (0, x) };
            if let Some(k) = l.iter().position(|p| p[along] >= t - 1e-4)
                && !l.is_empty()
            {
                let b = l[k];
                if (b[along] - t).abs() < 1e-4 || k == 0 {
                    return [x, y, b[2]];
                }
                let a = l[k - 1];
                let u = (t - a[along]) / (b[along] - a[along]);
                return [x, y, a[2] + (b[2] - a[2]) * u];
            }
        }
        [x, y, height(x, y)]
    }

    /// The points strictly between `a` and `b` (an edge of a cell, along x or y) that the cell on its other side has: the tile's
    /// outline on the area's border, the fine spacing beside a fine cell (for a coarse edge), else none.
    fn between(&self, a: [f32; 2], b: [f32; 2], coarse: bool, out_dir: [f32; 2]) -> Vec<[f32; 2]> {
        let along = if (a[0] - b[0]).abs() < 1e-4 { 1 } else { 0 };
        let (lo, hi) = (a[along].min(b[along]), a[along].max(b[along]));
        let mid = [(a[0] + b[0]) / 2.0 + out_dir[0] * 0.01, (a[1] + b[1]) / 2.0 + out_dir[1] * 0.01];
        let mut pts: Vec<[f32; 2]> = Vec::new();
        if self.inside(mid[0], mid[1]) {
            if let Some(side) = self.border((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0) {
                pts = self.outline[side].iter().filter(|p| p[along] > lo + 1e-4 && p[along] < hi - 1e-4).map(|p| [p[0], p[1]]).collect();
            }
        } else if coarse {
            let neighbour = ((mid[0] / COARSE).floor() as i64, (mid[1] / COARSE).floor() as i64);
            if self.fine.contains(&neighbour) {
                let f = COARSE / FINE as f32;
                pts = (1..FINE).map(|k| if along == 0 { [lo + k as f32 * f, a[1]] } else { [a[0], lo + k as f32 * f] }).collect();
            }
        }
        // From a to b.
        if a[along] > b[along] {
            pts.reverse();
        }
        pts
    }

    /// One cell from `lo` to `hi` (area metres): two triangles, or a fan from its middle when its sides carry more points.
    fn cell(
        &self,
        lo: [f32; 2],
        hi: [f32; 2],
        coarse: bool,
        verts: &mut Vec<[f32; 3]>,
        index: &mut HashMap<(i64, i64), u32>,
        faces: &mut Vec<[u32; 3]>,
    ) {
        let corners = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
        let outward = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];
        let mut ring: Vec<[f32; 2]> = Vec::new();
        for e in 0..4 {
            ring.push(corners[e]);
            ring.extend(self.between(corners[e], corners[(e + 1) % 4], coarse, outward[e]));
        }
        let mut id = |p: [f32; 2]| -> u32 {
            let key = ((p[0] * 1000.0).round() as i64, (p[1] * 1000.0).round() as i64);
            *index.entry(key).or_insert_with(|| {
                verts.push(self.point(p[0], p[1]));
                (verts.len() - 1) as u32
            })
        };
        let ids: Vec<u32> = ring.iter().map(|&p| id(p)).collect();
        if ids.len() == 4 {
            faces.push([ids[0], ids[1], ids[2]]);
            faces.push([ids[0], ids[2], ids[3]]);
        } else {
            let c = id([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]);
            for k in 0..ids.len() {
                faces.push([c, ids[k], ids[(k + 1) % ids.len()]]);
            }
        }
    }
}

/// Leaves out of `faces` (into `verts`, area metres) those wholly at a cave's roof (`roof` at a point; None: none there): rock up
/// to the roof, void as the area's own rock tops.
fn below_roof(verts: &[[f32; 3]], faces: &mut Vec<[u32; 3]>, roof: &dyn Fn(f32, f32) -> Option<f32>) {
    let top = |p: [f32; 3]| roof(p[0], p[1]).is_some_and(|r| p[2] >= r - heightmap::VOID_BELOW);
    faces.retain(|f| !f.iter().all(|&v| top(verts[v as usize])));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caves_band_leaves_out_its_rock_up_to_the_roof() {
        // Floor, a wall's face from the floor to the roof, and the rock's top at the roof.
        let verts = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 6.0], [2.0, 1.0, 5.8], [2.0, 2.0, 6.0]];
        let all = vec![[0, 1, 2], [1, 3, 2], [3, 4, 5]];
        let mut faces = all.clone();
        below_roof(&verts, &mut faces, &|_, _| Some(6.0));
        assert_eq!(faces, [[0, 1, 2], [1, 3, 2]]);
        let mut faces = all.clone();
        below_roof(&verts, &mut faces, &|_, _| None);
        assert_eq!(faces, all, "no roof: all of it");
    }

    /// The halo tile west of a 4 by 4 area's south-west tile, meshed against an outline of 0.5 m steps with one more vertex (a
    /// split face's) at 3.3 m, one coarse cell drawn fine.
    fn west_tile() -> (Vec<[f32; 3]>, Vec<[u32; 3]>, Vec<[f32; 3]>) {
        let mut west: Vec<[f32; 3]> = (0..=20).map(|k| [0.0, k as f32 * 0.5, height(0.0, k as f32 * 0.5)]).collect();
        west.push([0.0, 3.3, height(0.0, 3.3) + 0.01]);
        west.sort_by(|a, b| a[1].total_cmp(&b[1]));
        let outline = [west.clone(), Vec::new(), Vec::new(), Vec::new()];
        let fine: HashSet<(i64, i64)> = [(-1, 1), (-3, 2)].into_iter().collect();
        let mesh = Mesh { fine: &fine, outline: &outline, size: [40.0, 40.0] };
        let (verts, faces) = mesh.tile(-1, 0);
        (verts, faces, west)
    }

    #[test]
    fn the_ring_touching_the_area_is_baked_sharper_than_the_rest_and_sharpest_at_a_cut() {
        let full = super::super::painter::bake_size();
        let outer = RING_BAKE.min(full);
        for (i, j) in [(-1, -1), (-1, 3), (4, 0), (2, -1), (4, 4)] {
            assert_eq!(halo_bake(i, j, 4, 4, [false; 4]), outer, "({i}, {j})");
        }
        for (i, j) in [(-2, 0), (5, 2), (0, -5), (-2, -2), (5, 5)] {
            assert_eq!(halo_bake(i, j, 4, 4, [true; 4]), HALO_BAKE, "({i}, {j})");
        }
        // A cut on the west (i below 0): its ring and the corners it shares at the area's own bake, the other sides' ring not.
        let west = [true, false, false, false];
        for (i, j) in [(-1, 0), (-1, 3), (-1, -1), (-1, 4)] {
            assert_eq!(halo_bake(i, j, 4, 4, west), full, "({i}, {j})");
        }
        for (i, j) in [(4, 0), (2, -1), (2, 4), (4, 4)] {
            assert_eq!(halo_bake(i, j, 4, 4, west), outer, "({i}, {j})");
        }
    }

    #[test]
    fn the_halo_s_ground_covers_its_tile_once_without_cracks() {
        let (verts, faces, _) = west_tile();
        let mut area = 0.0;
        for f in &faces {
            let [a, b, c] = f.map(|v| verts[v as usize]);
            let doubled = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
            assert!(doubled > 0.0, "every face counter-clockwise from above");
            area += doubled / 2.0;
        }
        assert!((area - TILE * TILE).abs() < 1e-3, "{area}");
        // No vertex lies inside another face's edge: a T there would open a crack.
        for f in &faces {
            for e in 0..3 {
                let (a, b) = (verts[f[e] as usize], verts[f[(e + 1) % 3] as usize]);
                for p in &verts {
                    let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
                    let dot = (p[0] - a[0]) * (b[0] - a[0]) + (p[1] - a[1]) * (b[1] - a[1]);
                    let len2 = (b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2);
                    assert!(!(cross.abs() < 1e-5 && dot > 1e-4 && dot < len2 - 1e-4), "{p:?} inside the edge {a:?}-{b:?}");
                }
            }
        }
    }

    #[test]
    fn the_halo_s_ground_takes_every_vertex_of_the_tile_s_outline() {
        let (verts, _, west) = west_tile();
        for o in &west {
            assert!(verts.iter().any(|v| (v[0] - o[0]).abs() < 1e-4 && (v[1] - o[1]).abs() < 1e-4 && (v[2] - o[2]).abs() < 1e-5), "{o:?}");
        }
        // And nothing else on the border but points on the outline's line (a fine cell's corner between two of its vertices).
        for v in verts.iter().filter(|v| v[0].abs() < 1e-4) {
            let k = west.iter().position(|o| o[1] >= v[1] - 1e-4).unwrap();
            let z = if (west[k][1] - v[1]).abs() < 1e-4 {
                west[k][2]
            } else {
                let (a, b) = (west[k - 1], west[k]);
                a[2] + (b[2] - a[2]) * (v[1] - a[1]) / (b[1] - a[1])
            };
            assert!((v[2] - z).abs() < 1e-5, "{v:?} off the outline");
        }
    }

    #[test]
    fn coarse_cells_are_two_triangles_and_fine_ones_draw_the_samples() {
        let (_, faces, _) = west_tile();
        // 16 coarse cells: 13 plain (2 each, some fanned beside the fine cells and the outline) and 2 fine (16 cells each).
        assert!(faces.len() > 16 * 2 + 2 * 16 * 2 - 26 && faces.len() < 200, "{}", faces.len());
    }

    #[test]
    fn the_halo_s_picture_reads_its_shadow_map_as_it_is() {
        // (The texture7 a blended halo tile takes and the shade a baked one multiplies in: one value, no colour-space step.)
        let m = paint::picture(4, 4, |px, py| [0.2 * px as f32 + 0.05 * py as f32; 3]);
        for (px, py) in [(0u32, 0u32), (1, 2), (3, 3)] {
            let (u, v) = ((px as f32 + 0.5) / 4.0, (py as f32 + 0.5) / 4.0);
            assert!((sample(&m, u, v)[0] - f32::from(m.data[((py * 4 + px) * 4) as usize]) / 255.0).abs() < 1e-6, "({px}, {py})");
        }
        assert!((sample(&m, 0.25, 0.125)[0] - (sample(&m, 0.125, 0.125)[0] + sample(&m, 0.375, 0.125)[0]) / 2.0).abs() < 1e-6, "between");
    }

    #[test]
    fn a_light_band_stays_with_the_nearest_tile_and_a_heavy_corner_is_shared_along_the_edge() {
        // A 4 by 4 area (40 m): one palm past each side's middle, light, keeps the tile beside it.
        let light = [(0, -5.0, 15.0, 2_000), (1, 45.0, 25.0, 2_000), (2, 15.0, -5.0, 2_000), (3, 35.0, 45.0, 2_000)];
        let got = share_out(&light, 4, 4);
        assert_eq!(
            (got[&(0, 1)].clone(), got[&(3, 2)].clone(), got[&(1, 0)].clone(), got[&(3, 3)].clone()),
            (vec![0], vec![1], vec![2], vec![3])
        );
        // Sixty heavy palms past the south-east corner: no tile draws more than the budget, and they go to the corner's neighbours.
        let heavy: Vec<(usize, f32, f32, usize)> =
            (0..60).map(|i| (i, 42.0 + (i % 6) as f32 * 3.0, -2.0 - (i / 6) as f32 * 3.0, 9_000)).collect();
        let got = share_out(&heavy, 4, 4);
        assert_eq!(got.values().map(Vec::len).sum::<usize>(), 60, "every one drawn once");
        for (t, list) in &got {
            assert!(list.len() * 9_000 <= TILE_HALO_TRIANGLES, "{t:?} draws {} triangles", list.len() * 9_000);
        }
        assert_eq!(got[&(3, 0)].len(), TILE_HALO_TRIANGLES / 9_000, "the corner fills first");
        assert!(
            got.keys().all(|&(tx, ty)| tx == 3 || ty == 0),
            "along the south and east edges, the corner's: {:?}",
            got.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn what_is_past_the_edge_of_a_triangle_across_a_corner_is_all_of_it_but_the_area_s_part() {
        let tri = [[30.0, 30.0, 0.0], [50.0, 30.0, 0.0], [50.0, 50.0, 0.0]];
        let area = |t: &[[f32; 3]; 3]| ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[1][1] - t[0][1]) * (t[2][0] - t[0][0])).abs() / 2.0;
        let out = outside((tri, [[0.0; 2]; 3], [[0.0; 3]; 3]), [40.0, 40.0]);
        // (200 m2 in all, 50 of them inside)
        assert!((out.iter().map(|p| area(&p.0)).sum::<f32>() - 150.0).abs() < 1e-2);
        assert!(out.iter().all(|(t, ..)| t.iter().all(|v| v[0] >= 40.0) || t.iter().all(|v| v[1] >= 40.0)));
        assert!(outside(([[1.0, 1.0, 0.0], [2.0, 1.0, 0.0], [2.0, 2.0, 0.0]], [[0.0; 2]; 3], [[0.0; 3]; 3]), [40.0, 40.0]).is_empty());
    }

    #[test]
    fn a_halo_tile_s_name_fits_a_resref() {
        assert!(halo_name(-5, 41, 5).len() <= 16);
    }
}
