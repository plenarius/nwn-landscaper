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
    // (These open, and are left out of the export: one of them must not cost the area.)
    let unbuilt = |points: serde_json::Value| {
        let of = |style: &str| {
            let w = wall(serde_json::json!({ "points": points, "style": style }));
            format!("{:#}", model(&w, &|_, _| Some(0.0)).unwrap_err())
        };
        assert_eq!(of("coursed"), of("rough"));
        of("rough")
    };
    assert!(unbuilt(serde_json::json!([[5, 5], [5.8, 5]])).contains("1.2 m"));
    assert!(unbuilt(serde_json::json!([[5, 5], [15, 5], [15, 10], [10, 0]])).contains("crosses"));
    assert!(unbuilt(serde_json::json!([[5, 5], [10, 5], [5, 5.6]])).contains("bend"));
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

#[test]
fn a_rough_wall_is_lighter_uneven_on_top_and_stands_in_the_ground_on_any_slope() {
    let ground = |x: f32, y: f32| Some(10.0 + x / 5.0 - y / 5.0);
    for w in [
        serde_json::json!({ "points": [[5, 5], [15, 9], [25, 5]], "height": 1.2, "style": "rough" }),
        serde_json::json!({ "points": [[5, 5], [15, 5], [15, 15], [5, 15]], "closed": true, "height": 0.6, "style": "rough" }),
        serde_json::json!({ "points": [[5, 5], [6.3, 5]], "height": 1.8, "style": "rough", "seed": 9 }),
    ] {
        let w = wall(w);
        let t = tris(&w, &ground);
        let above = |p: &[f32; 3]| p[2] - ground(p[0], p[1]).unwrap();
        let long = w.line().len as f32;
        assert!(t.len() as f32 / long < 1200.0 * w.height.max(1.0), "{} triangles on {long} m", t.len());
        let top = t.iter().flatten().map(above).fold(f32::MIN, f32::max);
        assert!((w.height - 0.25..w.height + 0.3).contains(&top), "{top} m up, not {}", w.height);
        assert!(t.iter().all(|t| t.iter().any(|p| above(p) >= -0.081)), "a triangle under the ground");
        // Its foot is in the ground all along, and no stone sticks out past what blocks walking by more than a hand.
        let (line, [ox, oy]) = (w.line(), w.points[0].map(f64::from));
        let spots = Spots::of(&line);
        let along = |p: &[f32; 3]| spots.along([f64::from(p[0]) - ox, f64::from(p[1]) - oy]);
        for k in 0..long as usize {
            let foot = t.iter().flatten().filter(|p| (along(p) - k as f64 - 0.5).abs() < 0.5).map(above).fold(f32::MAX, f32::min);
            assert!(foot < 0.0, "its foot is {foot} m up {k} m along");
        }
        for p in t.iter().flatten() {
            let (m, _) = line.at(along(p));
            let off = (f64::from(p[0]) - ox - m[0]).hypot(f64::from(p[1]) - oy - m[1]);
            assert!(off < 0.55, "a stone {off} m from its middle");
        }
    }
    assert!(Wall::of(&serde_json::json!({ "points": [[5, 5], [15, 5]], "style": "brick" })).is_err());
}

#[test]
fn a_rough_wall_s_stones_look_outwards_and_come_out_the_same_again() {
    let of = |seed: u32| tris(&wall(serde_json::json!({ "points": [[5, 5], [15, 5]], "style": "rough", "seed": seed })), &|_, _| Some(0.0));
    let t = of(3);
    assert_eq!(t, of(3));
    assert_ne!(t, of(4));
    let (mut south, mut north, mut up) = (0.0, 0.0, 0.0);
    for t in &t {
        let n = across(t.map(|p| p.map(f64::from)));
        let mid = |k: usize| (t[0][k] + t[1][k] + t[2][k]) / 3.0;
        if n[1].abs() > n[0].hypot(n[2]) && (mid(1) - 5.0).abs() > 0.22 {
            *(if mid(1) < 5.0 { &mut south } else { &mut north }) += n[1];
        }
        if mid(2) > 1.0 {
            up += n[2];
        }
    }
    assert!(south < -10.0 && north > 10.0 && up > 1.0, "{south} {north} {up}");
}

#[test]
fn a_short_step_before_a_long_one_makes_no_loop() {
    for points in [serde_json::json!([[5, 5], [5.8, 5], [25, 5]]), serde_json::json!([[5, 5], [20, 6], [20.6, 6.2], [38, 12]])] {
        let w = wall(serde_json::json!({ "points": points }));
        assert_eq!(fit::refusal(&w.line()).map(|r| r.to_string()), None, "{points}");
    }
}

#[test]
fn a_coursed_wall_runs_with_a_slope_and_opens_no_gaps() {
    let w = wall(serde_json::json!({ "points": [[2, 5], [14, 5]] }));
    let level = tris(&w, &|_, _| Some(0.0));
    for rise in [0.36, 1.0] {
        let hill = |x: f32, _: f32| Some(x.clamp(2.0, 14.0) * rise);
        let t = tris(&w, &hill);
        // (What is buried is left out by the ground beside each corner, so a few may differ at the foot.)
        assert!(t.len().abs_diff(level.len()) < level.len() / 50, "{} and {}", t.len(), level.len());
        let key = |p: &[f32; 3], g: f32| [p[0], p[1], p[2] - g].map(|v| (v * 100.0).round() as i32);
        let flat: std::collections::HashSet<_> = level.iter().flatten().map(|p| key(p, 0.0)).collect();
        let near = |k: [i32; 3]| (-2..=2).any(|d| flat.contains(&[k[0], k[1], k[2] + d]));
        let off = t.iter().flatten().filter(|p| !near(key(p, hill(p[0], p[1]).unwrap()))).count();
        assert!(off < t.len() * 3 / 50, "{off} corners of {} moved off their courses at {rise}", t.len() * 3);
    }
}

#[test]
fn a_ring_s_ground_runs_on_past_where_it_closes() {
    let ring = wall(serde_json::json!({ "points": [[0, 0], [10, 0], [10, 10], [0, 10]], "closed": true })).line();
    let bed = Bed::of(&ring, &|x, y| Some((x - y) * 0.6));
    for s in [-0.2, -0.01, 0.0, 0.2, ring.len + 0.1] {
        let (p, _) = ring.at(s.rem_euclid(ring.len));
        assert!((bed.at(s).unwrap() - (p[0] - p[1]) * 0.6).abs() < 1e-6, "{s} along");
    }
}

#[test]
fn a_gate_opens_the_wall_and_hangs_a_door_between_its_posts() {
    let w = wall(serde_json::json!({ "id": 4, "points": [[5, 5], [25, 5]], "gates": [
        { "id": 2, "kind": "field", "at": 0.75 }, { "id": 1, "kind": "garden", "at": 0.25, "flip": true }] }));
    let ground = |x: f32, _: f32| Some(1.0 + x * 0.02);
    let d = doors(std::slice::from_ref(&w), &ground);
    let ids: Vec<_> = d.iter().map(|d| (d.wall, d.gate, d.look)).collect();
    assert_eq!(ids, [(4, 1, 5029), (4, 2, 5028)]);
    assert!((d[0].position[0] - 10.0).abs() < 1e-3 && (d[0].position[2] - 1.2).abs() < 1e-3, "{d:?}");
    assert!((d[0].bearing.abs() - std::f32::consts::PI).abs() < 1e-3 && d[1].bearing.abs() < 1e-3, "{d:?}");
    // The leaves' own room: no stone in it, and nothing blocks there but the door.
    let inside = |p: &[f32]| (p[0] - 10.0).abs() < 1.02 || (p[0] - 20.0).abs() < 1.84;
    assert!(!tris(&w, &ground).iter().flatten().any(|p| inside(p)), "stone in a gateway");
    assert!(!w.footprint().iter().flatten().any(|p| inside(p)), "a gateway is blocked");
    // The wall and its posts meet: nothing slips past beside a gate.
    let blocked = |x: f32| {
        w.footprint().iter().any(|t| {
            let (a, b) = (t.iter().map(|p| p[0]).fold(f32::MAX, f32::min), t.iter().map(|p| p[0]).fold(f32::MIN, f32::max));
            (a - 1e-3..=b + 1e-3).contains(&x)
        })
    };
    for k in 0..200 {
        let x = 5.0 + k as f32 * 0.1;
        assert!(blocked(x) || (x - 10.0).abs() < 1.05 || (x - 20.0).abs() < 1.87, "a way through at {x}");
    }
}

#[test]
fn a_gate_with_no_room_or_on_a_bend_says_so() {
    let why = |j: serde_json::Value| model(&wall(j), &|_, _| Some(0.0)).unwrap_err().to_string();
    let end = why(serde_json::json!({ "points": [[0, 0], [10, 0]], "gates": [{ "id": 1, "kind": "field", "at": 0.05 }] }));
    assert!(end.contains("1.2 m of wall on each side"), "{end}");
    let close = serde_json::json!([{ "id": 1, "kind": "gap", "at": 0.4 }, { "id": 2, "kind": "gap", "at": 0.6 }]);
    assert!(why(serde_json::json!({ "points": [[0, 0], [10, 0]], "gates": close })).contains("the next gate"));
    let bend = why(serde_json::json!({ "points": [[0, 0], [6, 0], [6, 6]], "gates": [{ "id": 1, "kind": "field", "at": 0.5 }] }));
    assert!(bend.contains("on a bend"), "{bend}");
    for bad in [serde_json::json!([{ "id": 0, "kind": "gap", "at": 0.4 }]), serde_json::json!([{ "id": 1, "kind": "door", "at": 0.4 }])] {
        assert!(Wall::of(&serde_json::json!({ "points": [[0, 0], [10, 0]], "gates": bad })).is_err());
    }
}

#[test]
fn a_ring_with_a_gate_where_it_closes_is_whole_but_for_the_gate() {
    for rough in ["coursed", "rough"] {
        let ring = wall(serde_json::json!({ "points": [[10, 5], [15, 5], [15, 15], [5, 15], [5, 5]], "closed": true, "style": rough,
            "gates": [{ "id": 1, "kind": "gap", "at": 0.0 }] }));
        let line = ring.line();
        let (runs, seats) = gate::cut(&line, &ring.gates).unwrap();
        assert_eq!((runs.len(), seats.len()), (1, 1));
        assert!((runs[0].len - (line.len - 2.0)).abs() < 0.02, "{} of {}", runs[0].len, line.len);
        assert!(!model(&ring, &|_, _| Some(0.0)).unwrap().is_empty());
    }
}

#[test]
fn a_moved_gate_keeps_its_own_number_and_side() {
    let of = |id: u32, flip: bool| {
        let w = wall(
            serde_json::json!({ "id": 9, "points": [[0, 0], [12, 0]], "gates": [{ "id": id, "kind": "iron", "at": 0.5, "flip": flip }] }),
        );
        doors(&[w], &|_, _| Some(0.0)).remove(0)
    };
    // (The second wall is the first's shape, its stones kept from it.)
    let (a, b) = (of(1, false), of(7, true));
    assert_eq!((a.gate, b.gate), (1, 7));
    assert!((a.bearing - b.bearing).abs() > 3.0);
}

#[test]
fn a_gate_is_walked_from_a_step_off_each_side() {
    let w = wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "gates": [{ "id": 3, "kind": "iron", "at": 0.25 }] }));
    let [(3, [a, b])] = doorsteps(&w)[..] else { panic!("one gate, by its number") };
    assert!((a.0 - 10.0).abs() < 0.01 && (a.1 - 4.0).abs() < 0.01 && (b.0 - 10.0).abs() < 0.01 && (b.1 - 6.0).abs() < 0.01);
    assert!(ring(&w).is_none());
    let fold = wall(serde_json::json!({ "points": [[5, 5], [15, 5], [15, 15], [5, 15]], "closed": true }));
    let (middle, far) = ring(&fold).unwrap();
    assert!((middle.0 - 10.0).abs() < 0.05 && (middle.1 - 10.0).abs() < 0.05 && (7.0..8.0).contains(&far), "{middle:?} {far}");
}
