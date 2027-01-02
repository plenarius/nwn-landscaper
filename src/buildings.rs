// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Buildings cut out of the game's own tiles (a cottage, a tower, a windmill), to place anywhere as baked scenery. Nothing of the
//! game's is shipped: `buildings.json` says which triangles of which tiles make each one and what it blocks, and the model is put
//! together from the user's own game ([`flat`]). One is named [`PREFIX`] and its id, as an object's model: `@building:thatch1`.
//!
//! ```json
//! { "id": "thatch1", "name": "Thatched Cottage",
//!   "tiles": [{ "model": "tno01_v00_10", "at": [-1.2, 0.4, 0], "parts": [[3, 120, [[0, 40], [60, 12]]], [4, 8]] }],
//!   "footprint": [[[0, 0], [4, 0], [4, 4]]] }
//! ```
//! A tile's `at` is where its middle stands from the building's; a part is a mesh's place among the tile's nodes, how many
//! triangles it has (another number is another model than the one this was made for: the building is refused, not drawn wrong), and
//! the runs of them that are the building's (none: all).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};
use mg_core::ResType;
use mg_rules::GameData;

use crate::models::Flat;

/// What a building's name starts with, where an object's model is named.
pub const PREFIX: &str = "@building:";
/// Their [`crate::models::Placeable::source`].
pub const SOURCE: &str = "buildings";

#[derive(serde::Serialize, serde::Deserialize)]
struct Building {
    id: String,
    name: String,
    tiles: Vec<Tile>,
    footprint: Vec<[[f32; 2]; 3]>,
    /// A fence: its footprint is thinner than the walkmesh's samples are apart ([`Flat::thin`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    thin: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Tile {
    model: String,
    at: [f32; 3],
    /// Degrees it is turned counter-clockwise about its middle before it is moved to `at`: a fence's corner is one stretch twice.
    #[serde(default, skip_serializing_if = "is_zero")]
    turn: f32,
    parts: Vec<Part>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if passes a reference")]
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Part {
    /// (node, its triangles, the runs of them taken: first, count)
    Some(usize, usize, Vec<[usize; 2]>),
    /// (node, its triangles)
    All(usize, usize),
}

fn all() -> &'static [Building] {
    static ALL: OnceLock<Vec<Building>> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("buildings.json")).expect("buildings.json is ours and parses"))
}

/// Each building that can be cut from this game (a hak may replace a tile): (its model's name, the name shown).
pub fn list(game: &GameData) -> impl Iterator<Item = (String, &'static str)> + '_ {
    all().iter().filter(|b| flat(game, &b.id).is_ok()).map(|b| (format!("{PREFIX}{}", b.id), b.name.as_str()))
}

/// Building `id`'s model, from the game's tiles, its footprint what it blocks.
pub fn flat(game: &GameData, id: &str) -> Result<Flat> {
    let b = all().iter().find(|b| b.id == id).with_context(|| format!("no building {id}"))?;
    let mut f = Flat { mesh: nwn_bake::Flat { min: [f32::MAX; 3], max: [f32::MIN; 3], ..Default::default() }, ..Default::default() };
    for tile in &b.tiles {
        let model = read(game, &tile.model)?;
        let pose = nwn_bake::rest_pose(&model);
        let turn = glam::Quat::from_rotation_z(tile.turn.to_radians());
        for part in &tile.parts {
            let (node, count, runs) = match part {
                Part::Some(node, count, runs) => (*node, *count, runs.clone()),
                Part::All(node, count) => (*node, *count, vec![[0, *count]]),
            };
            let mesh = model.nodes.get(node).and_then(|n| n.mesh());
            let triangles: Vec<[u32; 3]> = mesh.map_or_default(|m| m.triangles().collect());
            let mesh = mesh.filter(|_| triangles.len() == count).with_context(|| {
                format!("building {id}: tile {} isn't the game's own (another file replaces it), so it can't be cut from it", tile.model)
            })?;
            let texture = mesh.textures[0].as_deref().unwrap_or_default();
            let start = f.mesh.positions.len() / 3;
            for v in runs.iter().flat_map(|[first, n]| &triangles[*first..first + n]).flatten().map(|v| *v as usize) {
                let p = turn * pose[node].transform_point3(glam::Vec3::from_array(mesh.vertices[v])) + glam::Vec3::from_array(tile.at);
                f.mesh.positions.push(p.to_array());
                f.mesh.uvs.push(mesh.uvs[0].get(v).copied().unwrap_or_default());
                let n = mesh.normals.get(v).copied().unwrap_or_default();
                f.normals.push((turn * pose[node].transform_vector3(glam::Vec3::from_array(n))).normalize_or_zero().to_array());
                for k in 0..3 {
                    f.mesh.min[k] = f.mesh.min[k].min(p[k]);
                    f.mesh.max[k] = f.mesh.max[k].max(p[k]);
                }
            }
            f.mesh.groups.push((nwn_bake::texture::game_name(texture).to_ascii_lowercase(), start, f.mesh.positions.len() / 3 - start));
            f.mesh.transparency.push(mesh.transparency_hint);
        }
    }
    f.mesh.footprint.clone_from(&b.footprint);
    f.thin = b.thin;
    Ok(f)
}

/// Building `id`'s doors: each of its tiles' in its tileset's `.set` (`[TILE<n>DOOR<d>]`, the first tile there of that model), turned
/// and moved as the tile is, `[x, y, z, bearing]` (the building's metres, radians). None from a tile whose tileset can't be read.
/// Apart from [`flat`], which the list of buildings reads for each one: a tileset is 0.6 MB of text.
pub fn doors(game: &GameData, id: &str) -> Vec<[f32; 4]> {
    let Some(b) = all().iter().find(|b| b.id == id) else { return Vec::new() };
    let mut sets: HashMap<&str, Option<mg_set::Tileset>> = HashMap::new();
    let mut out = Vec::new();
    for tile in &b.tiles {
        // (a tile's model is named for its tileset: `tno01_v00_10` is the City Exterior's, `tno01`)
        let name = tile.model.split('_').next().unwrap_or_default();
        let set = sets.entry(name).or_insert_with(|| {
            let resref = mg_core::ResRef::from_str(name).ok()?;
            nwn_bake::area::tileset(game, resref).ok().map(|t| t.tileset)
        });
        let Some(t) = set.as_ref().and_then(|s| s.tiles.iter().find(|t| t.model.eq_ignore_ascii_case(&tile.model))) else { continue };
        let turn = tile.turn.to_radians();
        let (sin, cos) = turn.sin_cos();
        for d in &t.doors {
            let [x, y, z] = d.position;
            let bearing = (d.orientation.to_radians() + turn).rem_euclid(std::f32::consts::TAU);
            out.push([x * cos - y * sin + tile.at[0], x * sin + y * cos + tile.at[1], z + tile.at[2], bearing]);
        }
    }
    out
}

fn read(game: &GameData, tile: &str) -> Result<Arc<mg_mdl::Model>> {
    let data = game.resman.get_named(tile, ResType::MDL).with_context(|| format!("the game has no tile {tile}"))?;
    Ok(Arc::new(mg_mdl::Model::read(&data).with_context(|| format!("reading {tile}"))?))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn each_building_is_named_once_and_blocks_something() {
        let ids: std::collections::BTreeSet<&str> = all().iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids.len(), all().len());
        for b in all() {
            assert!(!b.footprint.is_empty() && !b.tiles.is_empty(), "{}", b.id);
            // (The name an area may hold as a model's, and /api/model takes.)
            assert!(b.id.len() <= 16 && b.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()), "{}", b.id);
            for part in b.tiles.iter().flat_map(|t| &t.parts) {
                let Part::Some(_, count, runs) = part else { continue };
                assert!(runs.iter().all(|[first, n]| *n > 0 && first + n <= *count), "{}", b.id);
            }
        }
    }

    #[test]
    fn every_building_comes_out_of_the_game() {
        let Ok(game) = crate::models::game() else { return };
        if list(game).next().is_none() {
            return;
        }
        for b in all() {
            let f = flat(game, &b.id).unwrap();
            assert_eq!(f.normals.len(), f.positions.len());
            // It stands on the ground, over the outline it blocks.
            assert!(f.min[2] < 0.6 && f.max[2] > 1.5, "{}: {:?} to {:?}", b.id, f.min, f.max);
            for p in b.footprint.iter().flatten() {
                assert!((0..2).all(|k| p[k] > f.min[k] - 0.3 && p[k] < f.max[k] + 0.3), "{}: {p:?}", b.id);
            }
        }
    }

    #[test]
    fn the_farmhouse_pairs_gallery_to_its_upper_door_is_kept() {
        let Ok(game) = crate::models::game() else { return };
        if list(game).next().is_none() {
            return;
        }
        // The gallery stands out 1.6 m from the gable wall, which ends at y 6.7; it and the ground under it are the building's.
        let f = flat(game, "farm2x1").unwrap();
        assert!(f.max[1] > 8.0, "{:?}", f.max);
        let b = all().iter().find(|b| b.id == "farm2x1").unwrap();
        assert!(b.footprint.iter().flatten().any(|p| p[1] > 8.0));
    }

    #[test]
    fn a_buildings_doors_are_where_its_tiles_tileset_puts_them() {
        let Ok(game) = crate::models::game() else { return };
        if list(game).next().is_none() {
            return;
        }
        // The Thatched Cottage: one City Exterior tile, whose one door stands at (0.97, 2.27, 5) facing 90 degrees on it.
        let d = doors(game, "thatch1");
        assert_eq!(d.len(), 1, "{d:?}");
        let [x, y, z, bearing] = d[0];
        assert!((x - 1.157).abs() < 0.01 && (y - 2.19).abs() < 0.01 && (z + 0.02).abs() < 0.01, "{d:?}");
        assert!((bearing - std::f32::consts::FRAC_PI_2).abs() < 1e-4, "{d:?}");
        // A tile turned turns its door: the hovel's door tile is the one not turned, its hill's are.
        assert!(doors(game, "hovel5").iter().all(|d| d.iter().all(|v| v.is_finite())));
        // Most buildings have a door at their ground, a step up at most: what the editor levels the ground to (38 of the 66 in the
        // base game; fences, fountains and tents have none).
        let at_ground = all().iter().filter(|b| doors(game, &b.id).iter().any(|d| d[2].abs() < 0.6)).count();
        assert!(at_ground >= 35, "{at_ground} of {} buildings", all().len());
        assert!(doors(game, "nosuch").is_empty());
    }

    #[test]
    fn a_straight_fence_ends_in_posts_on_its_line_so_pieces_join_end_to_end() {
        let Ok(game) = crate::models::game() else { return };
        if list(game).next().is_none() {
            return;
        }
        for (id, long) in [("railfence", 2.47), ("railgate", 9.2), ("logfence", 7.08)] {
            let f = flat(game, id).unwrap();
            assert!(all().iter().any(|b| b.id == id && b.thin), "{id}");
            // Each end's post: the middle of the corners within half a metre of that end, at its foot.
            let post = |end: f32| {
                let near: Vec<&[f32; 3]> = f.positions.iter().filter(|p| (p[0] - end).abs() < 0.5 && p[2] < 0.5).collect();
                let n = near.len() as f32;
                (near.iter().map(|p| p[0]).sum::<f32>() / n, near.iter().map(|p| p[1]).sum::<f32>() / n)
            };
            let ((x0, y0), (x1, y1)) = (post(f.min[0]), post(f.max[0]));
            assert!(y0.abs() < 0.08 && y1.abs() < 0.08, "{id}: posts at y {y0} and {y1}");
            assert!((x0 + x1).abs() < 0.1 && (x1 - x0 - long).abs() < 0.1, "{id}: posts at x {x0} and {x1}");
        }
    }

    /// Makes `buildings.json` from finished models: `BUILDINGS_FROM` is a folder with `from.json` (`[{ id, name, tiles }]`) and each
    /// one's `<id>.mdl` and `<id>.pwk`, cut from the tiles by hand and eye. Finds each triangle in the tile it came from.
    #[test]
    #[ignore = "makes buildings.json"]
    #[expect(clippy::disallowed_macros, reason = "what the generator did, for who runs it")]
    fn make() {
        #[derive(serde::Deserialize)]
        struct From {
            id: String,
            name: String,
            tiles: Vec<String>,
            /// Pieces to take that this doesn't find: (tile, node).
            also: Vec<(String, usize)>,
        }
        type Tri = [glam::Vec3; 3];
        let dir = std::path::PathBuf::from(std::env::var("BUILDINGS_FROM").unwrap());
        let game = crate::models::game().unwrap();
        // Every drawn triangle of a model: (node, its number in the mesh, texture, corners).
        let triangles = |m: &mg_mdl::Model| -> Vec<(usize, usize, String, Tri)> {
            let pose = nwn_bake::rest_pose(m);
            let mut out = Vec::new();
            for (i, n) in m.nodes.iter().enumerate() {
                let Some(mesh) = n.mesh().filter(|m| m.render) else { continue };
                let Some(t) = mesh.textures[0].as_deref().filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("null")) else { continue };
                for (k, tri) in mesh.triangles().enumerate() {
                    out.push((i, k, t.to_ascii_lowercase(), tri.map(|v| pose[i].transform_point3(mesh.vertices[v as usize].into()))));
                }
            }
            out
        };
        let middle = |t: &Tri| (t[0] + t[1] + t[2]) / 3.0;
        let shape = |t: &Tri| {
            let mut e = [t[0].distance(t[1]), t[1].distance(t[2]), t[2].distance(t[0])].map(|v| (v * 200.0).round() as i32);
            e.sort_unstable();
            e
        };
        let round = |v: f32| (v * 1000.0).round() / 1000.0 + 0.0;
        let list: Vec<From> = serde_json::from_slice(&std::fs::read(dir.join("from.json")).unwrap()).unwrap();
        let mut out = Vec::new();
        for from in list {
            let model = mg_mdl::Model::read(&std::fs::read(dir.join(format!("{}.mdl", from.id))).unwrap()).unwrap();
            let want = triangles(&model);
            let mut shapes: HashMap<[i32; 3], Vec<glam::Vec3>> = HashMap::new();
            let mut left: HashMap<[i32; 3], usize> = HashMap::new();
            let cell = |p: glam::Vec3| (p * 50.0).round().as_ivec3().to_array();
            for (_, _, _, tri) in &want {
                shapes.entry(shape(tri)).or_default().push(middle(tri));
                *left.entry(cell(middle(tri))).or_default() += 1;
            }
            // Every 10 cm its surface goes through.
            let corners = || want.iter().flat_map(|w| w.3);
            let (lo, hi) = (corners().reduce(glam::Vec3::min).unwrap(), corners().reduce(glam::Vec3::max).unwrap());
            let mut skin = std::collections::HashSet::new();
            for (_, _, _, t) in &want {
                let n = ((t[0].distance(t[1]).max(t[0].distance(t[2])) / 0.08).ceil() as usize).max(1);
                for i in 0..=n {
                    for j in 0..=n - i {
                        let p = t[0] + (t[1] - t[0]) * (i as f32 / n as f32) + (t[2] - t[0]) * (j as f32 / n as f32);
                        skin.insert((p * 10.0).round().as_ivec3().to_array());
                    }
                }
            }
            let mut tiles = Vec::new();
            let mut found = 0;
            // Where each tile stands: the move that lays most of its triangles on the building's. Tiles stand 10 m apart, so the one
            // sure of its place says where the others may.
            let votes = |mine: &[(usize, usize, String, Tri)], may: &dyn Fn(glam::Vec3) -> bool| {
                let mut votes: HashMap<[i32; 3], (usize, glam::Vec3)> = HashMap::new();
                for (_, _, _, tri) in mine {
                    for p in shapes.get(&shape(tri)).into_iter().flatten() {
                        let d = *p - middle(tri);
                        if may(d) {
                            let v = votes.entry((d * 20.0).round().as_ivec3().to_array()).or_default();
                            *v = (v.0 + 1, v.1 + d);
                        }
                    }
                }
                votes.into_values().max_by_key(|v| v.0).map(|(n, sum)| (n, sum / n as f32))
            };
            let read_all: Vec<_> = from.tiles.iter().map(|t| read(game, t).unwrap()).collect();
            let sure = read_all.iter().filter_map(|t| votes(&triangles(t), &|_| true)).max_by_key(|v| v.0).unwrap().1;
            let grid = |d: glam::Vec3| {
                let off = (d - sure) / 10.0;
                (off.x - off.x.round()).abs() < 0.004 && (off.y - off.y.round()).abs() < 0.004 && off.z.abs() < 0.004
            };
            for (name, tile) in from.tiles.iter().zip(&read_all) {
                let mine = triangles(tile);
                let Some((_, at)) = votes(&mine, &grid) else { continue };
                let mut took: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
                for (node, k, _, tri) in &mine {
                    let c = cell(middle(tri) + at);
                    let near = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [c[0] + x, c[1] + y, c[2] + z])));
                    let hit = near.into_iter().find(|c| left.get(c).is_some_and(|n| *n > 0));
                    if let Some(c) = hit {
                        *left.get_mut(&c).unwrap() -= 1;
                        took.entry(*node).or_default().push(*k);
                        found += 1;
                    }
                }
                // A piece the finished model has another make of (a hak's finer wheel on a wagon): the tile's own, where it lies on it.
                let mut by_node: std::collections::BTreeMap<usize, Vec<(usize, &Tri)>> = Default::default();
                mine.iter().for_each(|(node, k, _, tri)| by_node.entry(*node).or_default().push((*k, tri)));
                by_node.retain(|n, _| !took.contains_key(n));
                for (node, tris) in by_node {
                    let on = |p: glam::Vec3| {
                        let c = (p * 10.0).round().as_ivec3().to_array();
                        (-1..=1).any(|x| (-1..=1).any(|y| (-1..=1).any(|z| skin.contains(&[c[0] + x, c[1] + y, c[2] + z]))))
                    };
                    let n = tris.iter().filter(|(_, t)| t.iter().chain([&middle(t)]).all(|p| on(*p + at))).count();
                    let high = tris.iter().flat_map(|(_, t)| *t).map(|p| p.z + at.z).fold(f32::MIN, f32::max);
                    if n * 10 >= tris.len() * 8 && high > 0.3 || from.also.iter().any(|(t, n)| t == name && *n == node) {
                        println!("  {name}: node {node} ({}) by its place, {} triangles", tile.nodes[node].name, tris.len());
                        took.insert(node, tris.iter().map(|(k, _)| *k).collect());
                    } else if high > 0.3 {
                        let inside = tris.iter().filter(|(_, t)| (0..3).all(|k| (lo[k]..hi[k]).contains(&(middle(t) + at)[k]))).count();
                        if inside * 10 > tris.len() * 9 {
                            let t = tile.nodes[node].mesh().unwrap().textures[0].clone().unwrap_or_default();
                            println!(
                                "  {name}: left out {node} ({}, {t}), {} triangles, {n} by its place, {high:.1} m",
                                tile.nodes[node].name,
                                tris.len()
                            );
                        }
                    }
                }
                let parts = took.into_iter().map(|(node, ks)| {
                    let count = tile.nodes[node].mesh().unwrap().triangles().count();
                    if ks.len() == count {
                        return Part::All(node, count);
                    }
                    let mut runs: Vec<[usize; 2]> = Vec::new();
                    for k in ks {
                        match runs.last_mut() {
                            Some(r) if r[0] + r[1] == k => r[1] += 1,
                            _ => runs.push([k, 1]),
                        }
                    }
                    Part::Some(node, count, runs)
                });
                let parts: Vec<Part> = parts.collect();
                if !parts.is_empty() {
                    tiles.push(Tile { model: name.clone(), at: at.to_array().map(round), turn: 0.0, parts });
                }
            }
            let pwk = std::fs::read(dir.join(format!("{}.pwk", from.id))).unwrap();
            let w = mg_mdl::walkmesh::Walkmesh::read(&pwk, mg_mdl::walkmesh::WalkmeshKind::Placeable).unwrap();
            let pose = nwn_bake::rest_pose(&w.model);
            let mut footprint = Vec::new();
            for s in &w.surfaces {
                let mesh = w.model.nodes[s.node].mesh().unwrap();
                footprint.extend(mesh.faces.iter().map(|f| {
                    f.vertices.map(|v| {
                        let p = pose[s.node].transform_point3(mesh.vertices[v as usize].into());
                        [round(p.x), round(p.y)]
                    })
                }));
            }
            println!("{:10} {found} of {} triangles, {} tiles", from.id, want.len(), tiles.len());
            out.push(Building { id: from.id, name: from.name, tiles, footprint, thin: false });
        }
        let lines: Vec<String> = out.iter().map(|b| serde_json::to_string(b).unwrap()).collect();
        std::fs::write("src/buildings.json", format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
    }

    /// Every drawn mesh of the tiles `BUILDINGS_DUMP` names (comma-separated): its place among the nodes, name, texture,
    /// triangles and box, then the box of the walkmesh's faces nothing walks on, by surface. To write a cut ([`cut`]) by.
    #[test]
    #[ignore = "lists tiles' meshes"]
    #[expect(clippy::disallowed_macros, reason = "what it lists, for who runs it")]
    fn dump() {
        let game = crate::models::game().unwrap();
        for name in std::env::var("BUILDINGS_DUMP").unwrap().split(',') {
            let m = read(game, name).unwrap();
            let pose = nwn_bake::rest_pose(&m);
            println!("{name}");
            for (i, n) in m.nodes.iter().enumerate() {
                let Some(mesh) = n.mesh() else { continue };
                let tex = mesh.textures[0].as_deref().unwrap_or_default();
                let (mut lo, mut hi) = (glam::Vec3::MAX, glam::Vec3::MIN);
                for v in &mesh.vertices {
                    let p = pose[i].transform_point3(glam::Vec3::from_array(*v));
                    (lo, hi) = (lo.min(p), hi.max(p));
                }
                let r = if mesh.render { "" } else { " (not drawn)" };
                let count = mesh.triangles().count();
                println!(
                    "  {i:3} {:20} {tex:18} {count:4}  {:.1} {:.1} {:.1} .. {:.1} {:.1} {:.1}{r}",
                    n.name, lo.x, lo.y, lo.z, hi.x, hi.y, hi.z
                );
            }
            let surfacemat = game.table("surfacemat").ok();
            let walkable = |s: u32| surfacemat.as_ref().and_then(|t| t.get(s as usize, "Walk")).is_some_and(|v| v.trim() == "1");
            let mut by: std::collections::BTreeMap<u32, (usize, glam::Vec3, glam::Vec3)> = Default::default();
            for (p, s) in walkmesh(game, name) {
                let e = by.entry(s).or_insert((0, glam::Vec3::MAX, glam::Vec3::MIN));
                *e = (e.0 + 1, p.iter().fold(e.1, |a, b| a.min(*b)), p.iter().fold(e.2, |a, b| a.max(*b)));
            }
            for (s, (n, lo, hi)) in by {
                let w = if walkable(s) { "walked" } else { "blocked" };
                println!("  surface {s:2} {w:7} {n:4} faces  {:.1} {:.1} {:.1} .. {:.1} {:.1} {:.1}", lo.x, lo.y, lo.z, hi.x, hi.y, hi.z);
            }
        }
    }

    /// Writes each building `BUILDINGS_SHOW` names (comma-separated; `all`: every one) as an ASCII model `<id>.mdl` in folder
    /// `BUILDINGS_TO`, a mesh a texture, and prints its footprint's edges as a picture's lines, to look at it with nwn-bake.
    #[test]
    #[ignore = "writes models to look at"]
    #[expect(clippy::disallowed_macros, reason = "what it wrote, for who runs it")]
    fn show() {
        use std::fmt::Write as _;
        let game = crate::models::game().unwrap();
        let to = std::path::PathBuf::from(std::env::var("BUILDINGS_TO").unwrap());
        let want = std::env::var("BUILDINGS_SHOW").unwrap();
        for b in all().iter().filter(|b| want == "all" || want.split(',').any(|w| w == b.id)) {
            let f = flat(game, &b.id).unwrap();
            let mut m = format!(
                "newmodel {0}\nsetsupermodel {0} null\nclassification placeable\nbeginmodelgeom {0}\nnode dummy {0}\n  parent NULL\nendnode\n",
                b.id
            );
            for (k, (tex, first, count)) in f.groups.iter().enumerate() {
                let _ = writeln!(m, "node trimesh m{k}\n  parent {}\n  bitmap {tex}\n  verts {}", b.id, count * 3);
                for p in &f.positions[first * 3..(first + count) * 3] {
                    let _ = writeln!(m, "    {} {} {}", p[0], p[1], p[2]);
                }
                let _ = writeln!(m, "  tverts {}", count * 3);
                for t in &f.uvs[first * 3..(first + count) * 3] {
                    let _ = writeln!(m, "    {} {} 0", t[0], t[1]);
                }
                let _ = writeln!(m, "  faces {count}");
                for t in 0..*count {
                    let _ = writeln!(m, "    {0} {1} {2} 1 {0} {1} {2} 0", t * 3, t * 3 + 1, t * 3 + 2);
                }
                m.push_str("endnode\n");
            }
            let _ = write!(m, "endmodelgeom {0}\ndonemodel {0}\n", b.id);
            std::fs::write(to.join(format!("{}.mdl", b.id)), m).unwrap();
            let lines: Vec<String> = b
                .footprint
                .iter()
                .flat_map(|t| (0..3).map(move |k| (t[k], t[(k + 1) % 3])))
                .map(|(a, c)| format!(r##"{{"from":[{},{},0.05],"to":[{},{},0.05],"colour":"#ff3030"}}"##, a[0], a[1], c[0], c[1]))
                .collect();
            println!("{} {:?} {:?} lines [{}]", b.id, f.min, f.max, lines.join(","));
        }
    }

    /// Tile `name`'s walkmesh faces, each with its surface (surfacemat.2da row).
    fn walkmesh(game: &GameData, name: &str) -> Vec<([glam::Vec3; 3], u32)> {
        let data = game.resman.get_named(name, ResType::WOK).unwrap();
        let wok = mg_mdl::walkmesh::Walkmesh::read(&data, mg_mdl::walkmesh::WalkmeshKind::Tile).unwrap();
        let pose = nwn_bake::rest_pose(&wok.model);
        let mut out = Vec::new();
        for (i, node) in wok.model.nodes.iter().enumerate() {
            let Some(mesh) = node.mesh() else { continue };
            out.extend(
                mesh.faces.iter().map(|f| (f.vertices.map(|v| pose[i].transform_point3(mesh.vertices[v as usize].into())), f.material)),
            );
        }
        out
    }

    /// Adds to `buildings.json` (or replaces there) the buildings `src/buildings-cut.json` cuts straight from tiles, where there is
    /// no finished model to find their triangles by ([`make`]): each tile's drawn triangles whose middles lie in its box, but those
    /// of the textures left out (the ground's), or only its meshes named. What one blocks is its tiles' walkmesh's unwalked faces in
    /// the boxes, or the rectangles given. It stands on the walked ground's middle height in its box, its middle the middle of
    /// what it blocks.
    #[test]
    #[ignore = "adds to buildings.json"]
    #[expect(clippy::disallowed_macros, reason = "what the generator did, for who runs it")]
    fn cut() {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Cut {
            id: String,
            name: String,
            tiles: Vec<CutTile>,
            /// Texture names (their starts) none of it is made of.
            #[serde(default)]
            leave: Vec<String>,
            /// The rectangles (opposite corners) it blocks, as placed; none: the walkmesh's.
            #[serde(default)]
            blocks: Vec<[[f32; 2]; 2]>,
            #[serde(default)]
            thin: bool,
            /// What it blocks is the walkmesh's faces themselves, not the outline round them (a doorway's recess is walked).
            #[serde(default)]
            exact: bool,
            /// The height it stands on (m, its tiles' own), where its walked faces' middle height isn't: a tile whose ground slopes.
            #[serde(default)]
            ground: Option<f32>,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct CutTile {
            model: String,
            /// Where its middle stands, and how it is turned ([`Tile::turn`]).
            #[serde(default)]
            at: [f32; 2],
            #[serde(default)]
            turn: f32,
            /// The box (opposite corners, as placed) its triangles' middles lie in.
            keep: [[f32; 2]; 2],
            /// Only these meshes, by name; none: any.
            #[serde(default)]
            nodes: Vec<String>,
            /// Not these (a tree beside it).
            #[serde(default)]
            skip: Vec<String>,
            /// Nothing higher (m, the tile's own heights): a shelter's roof over a fence.
            #[serde(default)]
            top: Option<f32>,
        }
        let game = crate::models::game().unwrap();
        let surfacemat = game.table("surfacemat").unwrap();
        let walkable = |s: u32| surfacemat.get(s as usize, "Walk").is_some_and(|v| v.trim() == "1");
        let round = |v: f32| (v * 1000.0).round() / 1000.0 + 0.0;
        let inside = |b: &[[f32; 2]; 2], p: glam::Vec3| (0..2).all(|k| (b[0][k].min(b[1][k])..=b[0][k].max(b[1][k])).contains(&p[k]));
        let cuts: Vec<Cut> = serde_json::from_slice(&std::fs::read("src/buildings-cut.json").unwrap()).unwrap();
        let mut made = Vec::new();
        for c in cuts {
            let mut tiles = Vec::new();
            let mut footprint: Vec<[[f32; 2]; 3]> = Vec::new();
            let mut ground = Vec::new();
            // What is kept spans, as placed: no walkmesh face blocks further out than it shows.
            let (mut lo, mut hi) = (glam::Vec3::MAX, glam::Vec3::MIN);
            for t in &c.tiles {
                let model = read(game, &t.model).unwrap();
                let pose = nwn_bake::rest_pose(&model);
                let turn = glam::Quat::from_rotation_z(t.turn.to_radians());
                let place = |p: glam::Vec3| turn * p + glam::vec3(t.at[0], t.at[1], 0.0);
                let mut parts = Vec::new();
                for (i, n) in model.nodes.iter().enumerate() {
                    let Some(mesh) = n.mesh().filter(|m| m.render) else { continue };
                    let Some(tex) = mesh.textures[0].as_deref().filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("null")) else {
                        continue;
                    };
                    let tex = tex.to_ascii_lowercase();
                    if c.leave.iter().any(|l| tex.starts_with(l.as_str()))
                        || !(t.nodes.is_empty() || t.nodes.iter().any(|w| w.eq_ignore_ascii_case(&n.name)))
                        || t.skip.iter().any(|w| w.eq_ignore_ascii_case(&n.name))
                    {
                        continue;
                    }
                    let all: Vec<[u32; 3]> = mesh.triangles().collect();
                    let mut runs: Vec<[usize; 2]> = Vec::new();
                    for (k, tri) in all.iter().enumerate() {
                        let corners = tri.map(|v| pose[i].transform_point3(mesh.vertices[v as usize].into()));
                        let middle = corners.iter().sum::<glam::Vec3>() / 3.0;
                        if !inside(&t.keep, place(middle)) || t.top.is_some_and(|top| middle.z > top) {
                            continue;
                        }
                        (lo, hi) = corners.iter().fold((lo, hi), |(l, h), p| (l.min(place(*p)), h.max(place(*p))));
                        match runs.last_mut() {
                            Some(r) if r[0] + r[1] == k => r[1] += 1,
                            _ => runs.push([k, 1]),
                        }
                    }
                    match runs.as_slice() {
                        [] => {}
                        [[0, n]] if *n == all.len() => parts.push(Part::All(i, all.len())),
                        _ => parts.push(Part::Some(i, all.len(), runs)),
                    }
                }
                // (The ground's faces are large: those near a fence's narrow box too.)
                let near = [
                    [t.keep[0][0].min(t.keep[1][0]) - 2.0, t.keep[0][1].min(t.keep[1][1]) - 2.0],
                    [t.keep[0][0].max(t.keep[1][0]) + 2.0, t.keep[0][1].max(t.keep[1][1]) + 2.0],
                ];
                for (p, s) in walkmesh(game, &t.model) {
                    let p = p.map(place);
                    let middle = (p[0] + p[1] + p[2]) / 3.0;
                    if walkable(s) && inside(&near, middle) {
                        ground.push(middle.z);
                    } else if !walkable(s) && c.blocks.is_empty() && inside(&t.keep, middle) {
                        footprint.push(p.map(|q| [q.x, q.y]));
                    }
                }
                println!("  {}: {} meshes", t.model, parts.len());
                // (A tile only some of what it blocks is on.)
                if !parts.is_empty() {
                    tiles.push((t, parts));
                }
            }
            if !(c.exact || footprint.is_empty()) {
                let hull = crate::objects::convex_hull(footprint.iter().flatten().copied().collect());
                footprint = (2..hull.len()).map(|k| [hull[0], hull[k - 1], hull[k]]).collect();
            }
            footprint.iter_mut().flatten().for_each(|p| *p = [p[0].clamp(lo.x - 0.2, hi.x + 0.2), p[1].clamp(lo.y - 0.2, hi.y + 0.2)]);
            for b in &c.blocks {
                let ([x0, y0], [x1, y1]) = (b[0], b[1]);
                footprint.extend([[[x0, y0], [x1, y0], [x1, y1]], [[x0, y0], [x1, y1], [x0, y1]]]);
            }
            ground.sort_by(f32::total_cmp);
            let z = c.ground.or_else(|| ground.get(ground.len() / 2).copied()).unwrap_or_default();
            let corners = || footprint.iter().flatten();
            let lo = corners().fold([f32::MAX; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
            let hi = corners().fold([f32::MIN; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
            let middle = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
            let tiles = tiles
                .into_iter()
                .map(|(t, parts)| Tile {
                    model: t.model.clone(),
                    at: [round(t.at[0] - middle[0]), round(t.at[1] - middle[1]), round(-z)],
                    turn: t.turn,
                    parts,
                })
                .collect();
            let footprint = footprint.iter().map(|t| t.map(|p| [round(p[0] - middle[0]), round(p[1] - middle[1])])).collect();
            println!("{:10} {:.1} by {:.1} m, ground {z:.2} m", c.id, hi[0] - lo[0], hi[1] - lo[1]);
            made.push(Building { id: c.id, name: c.name, tiles, footprint, thin: c.thin });
        }
        // The file's other lines as they are, one building a line; one made goes where it was, else before the first named after it.
        let text = std::fs::read_to_string("src/buildings.json").unwrap();
        let mut lines: Vec<(String, String)> = text
            .lines()
            .filter(|l| l.starts_with('{'))
            .map(|l| {
                let l = l.trim_end_matches(',');
                let b: Building = serde_json::from_str(l).unwrap();
                (b.id, l.to_owned())
            })
            .collect();
        for b in &made {
            let line = serde_json::to_string(b).unwrap();
            if let Some(old) = lines.iter_mut().find(|(id, _)| *id == b.id) {
                old.1 = line;
                continue;
            }
            let name = |id: &str| all().iter().find(|o| o.id == id).map_or("", |o| o.name.as_str()).to_owned();
            let at = lines.iter().position(|(id, _)| name(id) > b.name).unwrap_or(lines.len());
            lines.insert(at, (b.id.clone(), line));
        }
        let lines: Vec<String> = lines.into_iter().map(|(_, l)| l).collect();
        std::fs::write("src/buildings.json", format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
    }
}
