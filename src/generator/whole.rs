// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: MIT

//! Models that go in an edge tile whole. The edge scenery draws a model's triangles, many trees in a mesh, with the fade's shader in
//! place of its own. A tree whose own vertex shader bends it, turns its leaves and lays its shadow can't be drawn so: that shader
//! works from the model's place and from texture coordinates past the first set, which the triangles don't keep. Its nodes go in the
//! tile as they are, each tree under its own place, with its own materials: it isn't faded, but the game's fog reaches it.

use std::sync::Arc;

use mg_core::ResType;
use mg_mdl::{Classification, Model, Node, NodeKind};
use mg_rules::GameData;

/// Model `name`, when its own vertex shader needs more of it than its triangles.
pub(super) fn needed(game: &GameData, name: &str) -> Option<Arc<Model>> {
    let model = Model::read(&game.resman.get_named(name, ResType::MDL).ok()?).ok()?;
    let shaded = |t: &String| {
        game.resman.get_named(t, ResType::MTR).is_ok_and(|d| mg_image::mtr::Mtr::parse(&d).shader_vs.is_some_and(|s| !s.is_empty()))
    };
    reads_more(&model, shaded).then(|| Arc::new(model))
}

/// Whether a mesh of `model` has texture coordinates past the first set and a material for which `shaded` says it has a vertex shader.
fn reads_more(model: &Model, shaded: impl Fn(&String) -> bool) -> bool {
    model
        .nodes
        .iter()
        .filter_map(Node::mesh)
        .any(|m| m.render && m.uvs[1..].iter().any(|u| !u.is_empty()) && m.material.iter().chain(m.textures[0].iter()).any(&shaded))
}

/// Where a model stands in its tile: its place from the tile's (0, 0, 0), its bearing and its size.
pub(super) struct Stand {
    pub(super) at: [f32; 3],
    pub(super) bearing: f32,
    pub(super) scale: f32,
}

/// `model`'s nodes as ASCII text to go among the children of tile `tile`'s root, named `<tile>_w<n>` and on.
pub(super) fn nodes(tile: &str, n: usize, model: &Model, stand: &Stand) -> String {
    let mut m = Model { name: tile.to_string(), classification: Classification::Tile, animation_scale: 1.0, ..Model::default() };
    m.nodes.push(Node::new(tile, NodeKind::Dummy));
    for (k, node) in model.nodes.iter().enumerate() {
        let mut c = node.clone();
        c.name = if k == 0 { format!("{tile}_w{n}") } else { format!("{tile}_w{n}_{k}") };
        c.children.clear();
        c.part = None;
        c.parent = Some(node.parent.map_or(0, |p| p + 1));
        if k == 0 {
            c.position = stand.at;
            c.orientation = glam::Quat::from_rotation_z(stand.bearing).to_array();
            c.scale = stand.scale;
        }
        m.nodes.push(c);
    }
    for i in 1..m.nodes.len() {
        if let Some(parent) = m.nodes[i].parent {
            m.nodes[parent].children.push(i);
        }
    }
    let text = mg_mdl::ascii_write::to_ascii(&m, &mg_mdl::ascii_write::Options { normals: true, banner: false });
    // The geometry's nodes after the root's.
    let geometry = text.split_once(&format!("beginmodelgeom {tile}\n")).map_or("", |(_, g)| g);
    let geometry = geometry.split_once(&format!("endmodelgeom {tile}\n")).map_or(geometry, |(g, _)| g);
    geometry.split_once("endnode\n").map_or_else(String::new, |(_, rest)| rest.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree of one mesh on a dummy, with texture coordinates in its first `sets` sets.
    fn tree(sets: usize) -> Model {
        let list = |k: usize| if k < sets { "0 0 0\n1 0 0\n0 1 0\n" } else { "" };
        let mut uvs = String::new();
        for (k, name) in ["tverts", "tverts1", "tverts2"].iter().enumerate().filter(|(k, _)| *k < sets) {
            uvs.push_str(&format!("{name} 3\n{}", list(k)));
        }
        let text = format!(
            "newmodel oak\nsetsupermodel oak NULL\nclassification CHARACTER\nbeginmodelgeom oak\nnode dummy oak\nparent NULL\nendnode\n\
             node trimesh crown\nparent oak\nposition 0 0 2\nbitmap oak_leaf\nmaterialname oak_leaf\nverts 3\n0 0 0\n1 0 0\n0 1 0\n{uvs}\
             faces 1\n0 1 2 1 0 1 2 1\nendnode\nendmodelgeom oak\ndonemodel oak\n"
        );
        Model::read(text.as_bytes()).expect("a model")
    }

    #[test]
    fn a_tree_goes_whole_when_its_vertex_shader_has_more_to_read_than_a_picture_s_place() {
        assert!(reads_more(&tree(3), |t| t == "oak_leaf"));
        assert!(!reads_more(&tree(3), |_| false), "no shader of its own");
        assert!(!reads_more(&tree(1), |_| true), "a swaying tree of one set is drawn faded, as its triangles");
    }

    #[test]
    fn a_whole_tree_stands_in_its_tile_with_all_its_texture_coordinates() {
        let stand = Stand { at: [-12.0, 3.0, 0.5], bearing: std::f32::consts::FRAC_PI_2, scale: 1.25 };
        let inside = nodes("area_00_00", 4, &tree(3), &stand);
        let tile = format!(
            "newmodel area_00_00\nsetsupermodel area_00_00 NULL\nclassification TILE\nbeginmodelgeom area_00_00\nnode dummy area_00_00\n\
             parent NULL\nendnode\n{inside}endmodelgeom area_00_00\ndonemodel area_00_00\n"
        );
        let compiled = mg_mdl::compile::compile(tile.as_bytes(), &Default::default()).expect("it compiles");
        let m = Model::read(&compiled.binary).expect("it reads back");
        let root = &m.nodes[m.node("area_00_00_w4").expect("its root")];
        assert_eq!((root.position, root.scale), ([-12.0, 3.0, 0.5], 1.25));
        assert!((root.orientation[2] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5, "{:?}", root.orientation);
        let crown = m.nodes.iter().find_map(Node::mesh).expect("its mesh");
        assert_eq!(crown.uvs.iter().filter(|u| u.len() == 3).count(), 3);
        assert_eq!(crown.material.as_deref(), Some("oak_leaf"));
    }
}
