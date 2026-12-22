// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The original fitter's stones for three walls (docs in the file): made once from ajh's `demo.js`.
const ORIGINAL: &str = include_str!("original.json");

fn wall(j: serde_json::Value) -> Wall {
    Wall::of(&j).unwrap()
}

#[test]
fn stones_are_laid_as_the_original_lays_them() {
    let all: serde_json::Value = serde_json::from_str(ORIGINAL).unwrap();
    for w in all["walls"].as_array().unwrap() {
        let name = &w["name"];
        let points: Vec<P2> = serde_json::from_value(w["points"].clone()).unwrap();
        let line = Line::through(&points, w["closed"].as_bool().unwrap());
        let ours = fit::lay(&line, w["seed"].as_u64().unwrap() as u32, w["pointed"].as_bool().unwrap()).unwrap();
        let theirs = w["stones"].as_array().unwrap();
        assert_eq!(ours.len(), theirs.len(), "{name}: stones");
        for (k, (s, t)) in ours.iter().zip(theirs).enumerate() {
            let split = match s.split {
                fit::Split::One => 0,
                fit::Split::Layers => 1,
                fit::Split::Sides => 2,
                fit::Split::Three => 3,
            };
            assert_eq!(t[0].as_u64().unwrap(), s.kind as u64, "{name}: stone {k}'s kind");
            assert_eq!(t[1].as_u64().unwrap(), split, "{name}: stone {k}'s split");
            assert_eq!(t[2].as_u64().unwrap(), u64::from(s.variant), "{name}: stone {k}'s variant");
            for (i, v) in [s.a[0], s.a[1], s.w, s.z0, s.z1, s.taper, s.front].into_iter().enumerate() {
                assert!((t[3 + i].as_f64().unwrap() - v).abs() < 2e-4, "{name}: stone {k}: {s:?}, not {t}");
            }
        }
    }
}

/// Triangles of `w` on `ground`, all parts.
fn tris(w: &Wall, ground: &Ground<'_>) -> Vec<[[f32; 3]; 3]> {
    model(w, ground).unwrap().iter().flat_map(|f| f.mesh.positions.as_chunks::<3>().0.to_vec()).collect()
}

#[test]
fn a_wall_costs_about_2000_triangles_a_metre_and_a_lower_one_less() {
    let of = |h: f32| tris(&wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "height": h })), &|_, _| Some(3.0)).len() as f32 / 20.0;
    let (low, usual, high) = (of(0.6), of(1.2), of(1.8));
    assert!(low < usual && usual < high, "{low} {usual} {high}");
    assert!(usual < 2300.0, "{usual} triangles a metre");
}

#[test]
fn a_wall_stands_its_height_out_of_the_ground_and_nothing_is_left_buried() {
    let w = wall(serde_json::json!({ "points": [[5, 5], [15, 9], [25, 5]], "height": 0.9 }));
    // Ground that rises 1 in 5 to the east and falls 1 in 5 to the north.
    let ground = |x: f32, y: f32| Some(10.0 + x / 5.0 - y / 5.0);
    let t = tris(&w, &ground);
    let above = |p: &[f32; 3]| p[2] - ground(p[0], p[1]).unwrap();
    let top = t.iter().flatten().map(above).fold(f32::MIN, f32::max);
    assert!((0.8..1.15).contains(&top), "its top is {top} m up");
    assert!(t.iter().all(|t| t.iter().any(|p| above(p) >= -0.081)), "a triangle under the ground");
    // Its foot is in the ground all along, on the falling side too.
    let foot = |x: f32| t.iter().flatten().filter(|p| (p[0] - x).abs() < 0.3).map(above).fold(f32::MAX, f32::min);
    assert!((6..24).all(|x| foot(x as f32) < 0.0));
}

#[test]
fn its_faces_look_outwards() {
    let w = wall(serde_json::json!({ "points": [[5, 5], [15, 5]] }));
    let parts = model(&w, &|_, _| Some(0.0)).unwrap();
    // What each side shows, summed by area: the south face's triangles left of the middle look south, the north's north.
    let (mut south, mut north, mut up) = (0.0, 0.0, 0.0);
    for f in &parts {
        for (p, n) in f.mesh.positions.as_chunks::<3>().0.iter().zip(f.normals.as_chunks::<3>().0) {
            let mid = |k: usize| (p[0][k] + p[1][k] + p[2][k]) / 3.0;
            let across = across(p.map(|p| p.map(f64::from)));
            assert!(
                (0..3).map(|k| across[k] * f64::from(n[0][k] + n[1][k] + n[2][k])).sum::<f64>() > -1e-3,
                "lit from behind: {p:?} {n:?}"
            );
            if across[1].abs() > across[0].hypot(across[2]) {
                *(if mid(1) < 5.0 { &mut south } else { &mut north }) += across[1];
            }
            if mid(2) > 1.0 {
                up += across[2];
            }
        }
    }
    assert!(south < -10.0 && north > 10.0 && up > 0.0, "{south} {north} {up}");
}

#[test]
fn a_wall_moved_or_raised_keeps_its_stones() {
    let at = |x: f32, h: f32| wall(serde_json::json!({ "points": [[x, 5.0], [x + 6.0, 8.0], [x + 12.0, 5.0]], "height": h, "seed": 7 }));
    let (a, b) = (laid(&at(5.0, 1.2)).unwrap(), laid(&at(25.5, 0.6)).unwrap());
    assert!(Arc::ptr_eq(&a, &b));
}

#[test]
fn a_wall_is_cut_in_parts_too_low_to_fade_and_blocks_where_it_stands() {
    let w = wall(serde_json::json!({ "points": [[5, 5], [35, 5]], "height": 1.8 }));
    let parts = model(&w, &|x, _| Some(x)).unwrap();
    assert!(parts.iter().all(|f| f.mesh.max[2] - f.mesh.min[2] < 5.2), "a 45 degree slope");
    let gentle = model(&w, &|x, _| Some(x / 3.0)).unwrap();
    assert!(gentle.iter().all(|f| f.mesh.max[2] - f.mesh.min[2] < 4.0));
    let foot = w.footprint();
    assert_eq!(foot.len(), 2, "a straight wall is one strip");
    assert!(foot.iter().any(|t| crate::objects::inside(t, 20.0, 5.2)) && !foot.iter().any(|t| crate::objects::inside(t, 20.0, 5.4)));
}

#[test]
fn what_no_wall_can_be_built_of_says_why() {
    let why = |j: serde_json::Value| format!("{:#}", Wall::of(&j).unwrap_err());
    assert!(why(serde_json::json!({ "points": [[5, 5], [5.8, 5]] })).contains("1.2 m"));
    assert!(why(serde_json::json!({ "points": [[5, 5], [15, 5], [15, 10], [10, 0]] })).contains("crosses"));
    assert!(why(serde_json::json!({ "points": [[5, 5], [10, 5], [5, 5.6]] })).contains("bend"));
    assert!(why(serde_json::json!({ "points": [[5, 5]] })).contains("points"));
    assert!(why(serde_json::json!({ "points": [[5, 5], [15, 5]], "height": 3 })).contains("height"));
    assert!(why(serde_json::json!({ "points": [[5, 5], [15, 5]], "cap": "flat" })).contains("cap"));
    assert!(walls_of(&serde_json::Value::Null).unwrap().is_empty());
}

#[test]
fn the_editor_sees_the_wall_the_export_bakes() {
    let j = serde_json::json!({ "points": [[5, 5], [15, 5]], "ground": vec![[2.0, 2.0, 2.0]; 11] });
    let seen = preview(&j).unwrap();
    let baked = tris(&wall(j), &|_, _| Some(2.0));
    assert_eq!(seen.mesh.positions.len(), 3 * baked.len());
    assert!(!seen.mesh.footprint.is_empty());
}
