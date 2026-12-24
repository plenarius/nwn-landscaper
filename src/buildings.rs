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
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Tile {
    model: String,
    at: [f32; 3],
    parts: Vec<Part>,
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
                let p = pose[node].transform_point3(glam::Vec3::from_array(mesh.vertices[v])) + glam::Vec3::from_array(tile.at);
                f.mesh.positions.push(p.to_array());
                f.mesh.uvs.push(mesh.uvs[0].get(v).copied().unwrap_or_default());
                let n = mesh.normals.get(v).copied().unwrap_or_default();
                f.normals.push(pose[node].transform_vector3(glam::Vec3::from_array(n)).normalize_or_zero().to_array());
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
    Ok(f)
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
                    tiles.push(Tile { model: name.clone(), at: at.to_array().map(round), parts });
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
            out.push(Building { id: from.id, name: from.name, tiles, footprint });
        }
        let lines: Vec<String> = out.iter().map(|b| serde_json::to_string(b).unwrap()).collect();
        std::fs::write("src/buildings.json", format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
    }
}
