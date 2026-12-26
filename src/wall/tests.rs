// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The original fitter's stones for three walls (docs in the file): made once from ajh's `demo.js`.
const ORIGINAL: &str = include_str!("original.json");

/// The model of `w` with no other wall near.
fn alone(w: &Wall, ground: &Ground<'_>) -> Result<Vec<Flat>> {
    model(w, std::iter::empty(), ground)
}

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
    alone(w, ground).unwrap().iter().flat_map(|f| f.mesh.positions.as_chunks::<3>().0.to_vec()).collect()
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
    let parts = alone(&w, &|_, _| Some(0.0)).unwrap();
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
    let parts = alone(&w, &|x, _| Some(x)).unwrap();
    assert!(parts.iter().all(|f| f.mesh.max[2] - f.mesh.min[2] < 5.2), "a 45 degree slope");
    let gentle = alone(&w, &|x, _| Some(x / 3.0)).unwrap();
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
            format!("{:#}", alone(&w, &|_, _| Some(0.0)).unwrap_err())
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
    assert!((d[0].position[0] - 10.0).abs() < 0.03 && (d[0].position[2] - 1.2).abs() < 1e-3, "{d:?}");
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
fn a_gate_follows_the_slope_between_upright_posts() {
    let at = |slope: f32, flip: bool, kind: &str| {
        let gate = serde_json::json!({ "id": 1, "kind": kind, "at": 0.5, "flip": flip });
        let w = wall(serde_json::json!({ "id": 4, "points": [[5, 5], [25, 5]], "gates": [gate] }));
        let ground = move |x: f32, _: f32| Some(1.0 + x * slope);
        let d = doors(std::slice::from_ref(&w), &ground).remove(0);
        // (Where the game draws a point of the leaf: moonglow's visual_matrix, matched against the client.)
        let (size, lean) = d.lies().unwrap_or((1.0, 0.0));
        let drawn = move |x: f32, z: f32| {
            let (s, c) = lean.to_radians().sin_cos();
            let (x, z) = ((c * x + s * z) * size, (-s * x + c * z) * size);
            (d.position[0] + x * d.bearing.cos(), d.position[2] + z)
        };
        (w, ground, drawn, size)
    };
    for flip in [false, true] {
        for (kind, wide, tall) in [("field", 3.69_f32, 1.4), ("garden", 2.05, 1.6), ("iron", 2.04, 2.1)] {
            let (w, ground, drawn, size) = at(0.2, flip, kind);
            assert!((size - 1.0198).abs() < 1e-3, "{size}");
            for end in [-1.0_f32, 1.0] {
                let (x, z) = drawn(end * wide / 2.0, 0.0);
                assert!((z - ground(x, 5.0).unwrap()).abs() < 0.01, "{kind}: its foot is {z} at {x}");
                // Each corner is in its post or short of it, never out the other side.
                let post = if kind == "iron" { 0.42 } else { 0.28 };
                for up in [0.0, tall] {
                    let (x, _) = drawn(end * wide / 2.0, up);
                    assert!((x - 15.0).abs() < wide / 2.0 + 0.02 + post, "{kind}: a corner at {x}");
                }
            }
            // The posts are upright: no wider from their foot to their head than they are thick.
            let posts: Vec<_> = tris(&w, &ground).into_iter().flatten().filter(|p| (p[0] - 15.0).abs() < wide / 2.0 + 0.32).collect();
            assert!(posts.iter().all(|p| (p[0] - 15.0).abs() > wide / 2.0), "a post leans into the gateway");
        }
    }
    // Level ground: as the game has it, no transform; a cliff: no more than 20 degrees.
    assert_eq!(at(0.0, false, "field").3, 1.0);
    assert!((at(2.0, false, "field").3 - 1.0 / 20.0_f32.to_radians().cos()).abs() < 1e-3);
}

#[test]
fn a_gate_with_no_room_or_on_a_bend_says_so() {
    let why = |j: serde_json::Value| alone(&wall(j), &|_, _| Some(0.0)).unwrap_err().to_string();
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
        assert!(!alone(&ring, &|_, _| Some(0.0)).unwrap().is_empty());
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

/// What `t`'s triangles leave open: how much of the ground plan within `half` metres of the middle has no triangle over it.
fn bare(t: &[[[f32; 3]; 3]], w: &Wall, half: f32) -> Vec<[f32; 2]> {
    let line = w.line();
    let o = w.points[0];
    let spots = Spots::of(&line);
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in t.iter().flatten() {
        for k in 0..2 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    let mut out = Vec::new();
    let steps = |k: usize| ((hi[k] - lo[k]) / 0.05) as usize;
    for (i, j) in (0..steps(0)).flat_map(|i| (0..steps(1)).map(move |j| (i, j))) {
        let p = [lo[0] + (i as f32 + 0.37) * 0.05, lo[1] + (j as f32 + 0.37) * 0.05];
        let q = [f64::from(p[0] - o[0]), f64::from(p[1] - o[1])];
        let s = spots.along(q);
        let (m, _) = line.at(s);
        // (Not past an open wall's own ends.)
        if (line.closed || (0.4..line.len - 0.4).contains(&s))
            && (q[0] - m[0]).hypot(q[1] - m[1]) < f64::from(half)
            && !t.iter().any(|t| crate::objects::inside(&t.map(|p| [p[0], p[1]]), p[0], p[1]))
        {
            out.push(p);
        }
    }
    out
}

/// A wall that turns by `turn` degrees at its middle point.
fn elbow(turn: f32, style: &str, seed: u32) -> Wall {
    let (s, c) = turn.to_radians().sin_cos();
    wall(serde_json::json!({ "points": [[5, 5], [9, 5], [9.0 + 4.0 * c, 5.0 + 4.0 * s]], "corners": [1], "style": style, "seed": seed }))
}

#[test]
fn a_corner_is_whole_at_any_turn_and_stays_within_its_faces() {
    for style in ["coursed", "rough"] {
        for turn in [-118.0_f32, -90.0, -45.0, 3.0, 20.0, 60.0, 90.0, 118.0] {
            for seed in 1..4 {
                let w = elbow(turn, style, seed);
                let t = tris(&w, &|_, _| Some(0.0));
                let open = bare(&t, &w, 0.2);
                assert!(open.is_empty(), "{style} {turn}: open at {open:?}");
                // No further off the corner than where its faces meet.
                let out = 0.5 / (turn.abs().to_radians() / 2.0).cos();
                let off = t.iter().flatten().filter(|p| p[0] > 8.6).map(|p| {
                    let (s, c) = turn.to_radians().sin_cos();
                    let along = (p[0] - 9.0) * c + (p[1] - 5.0) * s;
                    if along > 0.0 {
                        ((p[1] - 5.0) * c - (p[0] - 9.0) * s).abs()
                    } else {
                        (p[0] - 9.0).hypot(p[1] - 5.0).min((p[1] - 5.0).abs())
                    }
                });
                let off = off.fold(0.0, f32::max);
                assert!(off < out + 0.06, "{style} {turn}: {off} m out, not {out}");
            }
        }
    }
}

#[test]
fn a_corner_s_stones_look_outwards_and_do_not_overlap_the_legs_own() {
    let w = elbow(90.0, "coursed", 2);
    let line = w.line();
    assert_eq!(line.corners.len(), 1);
    let legs = line.legs();
    let quoins: Vec<_> = (0..10).map(|row| legs[0].ends[1].unwrap().arms(w.seed, row)).collect();
    assert!(quoins.windows(2).all(|q| (q[0][0] > q[0][1]) != (q[1][0] > q[1][1])), "long and short by turns: {quoins:?}");
    for (k, leg) in legs.iter().enumerate() {
        for s in fit::lay_leg(&leg.line, leg.ends, 1, w.seed, false).unwrap() {
            // (The outer faces of a left turn are on the right: south of the first leg, east of the second.)
            let ends = [s.a, s.b];
            let far = if k == 0 {
                ends.map(|p| p[0]).into_iter().fold(f64::MIN, f64::max)
            } else {
                -ends.map(|p| p[1]).into_iter().fold(f64::MAX, f64::min)
            };
            assert!(far < 4.0 * f64::from(u8::from(k == 0)) + 0.24, "leg {k}: {s:?}");
        }
    }
    for f in alone(&w, &|_, _| Some(0.0)).unwrap() {
        for (p, n) in f.mesh.positions.as_chunks::<3>().0.iter().zip(f.normals.as_chunks::<3>().0) {
            let a = across(p.map(|p| p.map(f64::from)));
            if p.iter().any(|p| (p[0] - 9.0).hypot(p[1] - 5.0) > 0.7) {
                continue;
            }
            assert!((0..3).map(|k| a[k] * f64::from(n[0][k] + n[1][k] + n[2][k])).sum::<f64>() > -1e-3, "lit from behind: {p:?} {n:?}");
        }
    }
}

#[test]
fn a_garden_with_four_corners_and_a_gate_is_square_and_shut() {
    for style in ["coursed", "rough", "rail", "picket", "wattle", "zigzag", "buck", "iron", "palisade", "hedge", "deadhedge"] {
        let w = wall(
            serde_json::json!({ "points": [[5, 5], [15, 5], [15, 13], [5, 13]], "closed": true, "corners": [0, 1, 2, 3], "style": style,
            "gates": [{ "id": 1, "kind": "gap", "at": 5.0 / 36.0 }] }),
        );
        let line = w.line();
        assert!((line.len - 36.0).abs() < 1e-3 && line.corners.len() == 4, "{} {:?}", line.len, line.corners);
        assert!(!alone(&w, &|x, y| Some(x * 0.1 - y * 0.2)).unwrap().is_empty());
        // Every way out of its middle is blocked but the gate's.
        let foot = w.footprint();
        for k in 0..720 {
            let (s, c) = (k as f32 * 0.5_f32).to_radians().sin_cos();
            let hit = (0..900).map(|r| r as f32 * 0.01).any(|r| foot.iter().any(|t| crate::objects::inside(t, 10.0 + c * r, 9.0 + s * r)));
            let gate = s < 0.0 && (c / s * 4.0).abs() < 1.02;
            assert!(hit || gate, "{style}: a way out at {} degrees", k as f32 * 0.5);
        }
        // Its corners are blocked out to where the faces meet.
        assert!(
            [[4.75, 4.75], [15.25, 4.75], [15.25, 13.25], [4.75, 13.25]]
                .iter()
                .all(|[x, y]| foot.iter().any(|t| crate::objects::inside(t, *x, *y)))
        );
    }
}

#[test]
fn a_corner_too_sharp_or_crowded_says_so() {
    let why = |j: serde_json::Value| alone(&wall(j), &|_, _| Some(0.0)).unwrap_err().to_string();
    assert!(why(serde_json::json!({ "points": [[5, 5], [10, 5], [6, 7]], "corners": [1] })).contains("too sharp"));
    assert!(why(serde_json::json!({ "points": [[5, 5], [10, 5], [10, 6], [15, 6]], "corners": [1, 2] })).contains("too near"));
    let gate = serde_json::json!([{ "id": 1, "kind": "gap", "at": 0.5 }]);
    assert!(why(serde_json::json!({ "points": [[5, 5], [10, 5], [10, 10]], "corners": [1], "gates": gate })).contains("bend"));
    for bad in [serde_json::json!([0]), serde_json::json!([2]), serde_json::json!([1, 1]), serde_json::json!(["a"])] {
        assert!(Wall::of(&serde_json::json!({ "points": [[5, 5], [10, 5], [10, 10]], "corners": bad })).is_err());
    }
    // A turn that is hardly one is built too, as a corner or as none.
    for turn in [0.0, 0.8, 1.5, 4.0, 9.0] {
        let w = elbow(turn, "coursed", 1);
        assert_eq!(w.line().corners.len(), usize::from(turn > 1.2));
        assert!(alone(&w, &|_, _| Some(0.0)).is_ok(), "{turn} degrees");
    }
}

#[test]
fn a_wall_that_ends_in_another_or_crosses_it_stops_at_its_face() {
    let ground = |x: f32, y: f32| Some(x * 0.1 + y * 0.05);
    for (a, b) in [("coursed", "coursed"), ("coursed", "rough"), ("rough", "coursed"), ("rough", "rough")] {
        let long = wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "style": a }));
        for (points, sides) in [([[15, 5], [15, 12]], 1.0), ([[15, 5], [19, 12]], 1.0), ([[15, 12], [15, -2]], 2.0)] {
            let other = wall(serde_json::json!({ "points": points, "style": b, "seed": 5 }));
            let of = |w: &Wall, o: &Wall, later: bool| -> Vec<[[f32; 3]; 3]> {
                let m = model(w, [(o, later)].into_iter(), &ground).unwrap();
                m.iter().flat_map(|f| f.mesh.positions.as_chunks::<3>().0.to_vec()).collect()
            };
            let cut = of(&other, &long, false);
            let (n, whole) = (cut.len(), tris(&other, &ground).len());
            assert!(n < whole, "{a} {b}: nothing cut off");
            // Nothing of it in the other's middle, and it still reaches the other's face from its side.
            let deep = cut.iter().flatten().filter(|p| (p[1] - 5.0).abs() < 0.12 && p[2] - ground(p[0], p[1]).unwrap() < 0.6).count();
            assert_eq!(deep, 0, "{a} {b} {points:?}");
            let near = cut.iter().flatten().filter(|p| p[1] > 5.0).map(|p| p[1]).fold(f32::MAX, f32::min);
            assert!(near < 5.35, "{a} {b}: it stops {near}");
            assert_eq!(cut.iter().flatten().any(|p| p[1] < 4.0), sides > 1.0);
            // The one it joins is whole.
            assert_eq!(of(&long, &other, true).len(), tris(&long, &ground).len());
        }
    }
}

#[test]
fn walls_that_only_come_near_leave_each_other_alone() {
    let long = wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "gates": [{ "id": 1, "kind": "field", "at": 0.5 }] }));
    // One in the gateway, one at the wall's end point, one beside it.
    for points in [[[15, 5], [15, 12]], [[25, 5], [25, 12]], [[8, 6], [20, 7]]] {
        let w = wall(serde_json::json!({ "points": points }));
        assert!(join::cutters(&w, [(&long, false)].into_iter()).is_empty(), "{points:?}");
    }
    // Two that end in each other's sides are cut once.
    let (a, b) = (wall(serde_json::json!({ "points": [[0, 0], [10, 0]] })), wall(serde_json::json!({ "points": [[9.4, 0.1], [9.4, 8]] })));
    assert_eq!(join::cutters(&b, [(&a, false)].into_iter()).len(), 1);
    assert!(join::cutters(&a, [(&b, true)].into_iter()).is_empty());
}

#[test]
fn the_editor_sees_a_joined_wall_as_the_export_bakes_it() {
    let long = serde_json::json!({ "points": [[5, 5], [25, 5]], "height": 1.4, "later": true });
    let j = serde_json::json!({ "points": [[15, 5], [15, 12]], "ground": vec![[2.0, 2.0, 2.0]; 8], "others": [long] });
    let seen = preview(&j).unwrap();
    let baked = model(&wall(j.clone()), [(&wall(long), true)].into_iter(), &|_, _| Some(2.0)).unwrap();
    assert_eq!(seen.mesh.positions.len(), baked.iter().map(|f| f.mesh.positions.len()).sum::<usize>());
    assert!(seen.mesh.positions.len() < tris(&wall(j), &|_, _| Some(2.0)).len() * 3);
}

#[test]
fn a_worn_wall_slumps_but_never_opens_a_way_through() {
    let ground = |x: f32, _: f32| Some(x * 0.1);
    for style in ["coursed", "rough"] {
        for seed in 1..5 {
            let of = |wear: f32| {
                let gate = serde_json::json!([{ "id": 1, "kind": "gap", "at": 0.5 }]);
                wall(serde_json::json!({ "points": [[5, 5], [35, 5]], "style": style, "seed": seed, "wear": wear, "gates": gate }))
            };
            // How high it stands over each quarter of a metre.
            let tops = |w: &Wall| {
                let mut up = vec![0.0f32; 120];
                for p in tris(w, &ground).iter().flatten().filter(|p| (p[1] - 5.0).abs() < 0.3) {
                    let k = (((p[0] - 5.0) * 4.0).max(0.0) as usize).min(119);
                    up[k] = up[k].max(p[2] - p[0] * 0.1);
                }
                up
            };
            let (new, worn) = (of(0.0), of(1.0));
            let (a, b) = (tops(&new), tops(&worn));
            // (The gap in the middle is open in both.)
            let wall = |k: &usize| !(53..67).contains(k);
            assert!((0..120).filter(wall).any(|k| b[k] < a[k] - 0.25), "{style} {seed}: nothing has slumped");
            for k in (0..120).filter(wall) {
                assert!(b[k] > 0.42 * 1.2, "{style} {seed}: {} m high {} m along", b[k], k as f32 / 4.0);
            }
            // Whole at its ends, and it blocks where it did.
            assert!((b[0] - a[0]).abs() < 0.05 && (b[119] - a[119]).abs() < 0.05, "{style} {seed}: its ends");
            assert_eq!(new.footprint(), worn.footprint());
        }
    }
}

#[test]
fn moss_costs_no_triangles_and_likes_what_looks_up_and_the_ground() {
    let ground = |_: f32, _: f32| Some(2.0);
    for style in ["coursed", "rough"] {
        let of =
            |moss: f32| alone(&wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "style": style, "moss": moss })), &ground).unwrap();
        let (bare, some, full) = (of(0.0), of(0.4), of(1.0));
        assert!(bare.iter().all(|f| f.moss.is_empty()));
        let mean = |m: &[Flat], keep: &dyn Fn([f32; 3], [f32; 3]) -> bool| {
            let all = m.iter().flat_map(|f| f.mesh.positions.iter().zip(&f.normals).zip(&f.moss));
            let (n, sum) = all.filter(|((p, n), _)| keep(**p, **n)).fold((0, 0.0), |(n, s), (_, v)| (n + 1, s + v));
            sum / n as f32
        };
        for (b, m) in bare.iter().zip(&full) {
            assert_eq!(b.mesh.positions, m.mesh.positions);
            assert_eq!(m.moss.len(), m.mesh.positions.len());
            assert!(m.moss.iter().all(|v| (0.0..=1.0).contains(v)));
        }
        assert!(mean(&some, &|_, _| true) < mean(&full, &|_, _| true) - 0.2);
        let side = |n: [f32; 3]| n[2].abs() < 0.3;
        assert!(mean(&some, &|_, n| n[2] > 0.8) > mean(&some, &|_, n| side(n)) + 0.1, "{style}: what looks up");
        assert!(mean(&some, &|p, n| side(n) && p[2] < 2.2) > mean(&some, &|p, n| side(n) && p[2] > 2.7) + 0.1, "{style}: low down");
    }
}

const SOFT: [&str; 9] = ["rail", "picket", "wattle", "zigzag", "buck", "iron", "palisade", "hedge", "deadhedge"];

#[test]
fn a_fence_or_hedge_stands_its_height_on_any_slope_for_few_triangles() {
    // Ground that rises 1 in 4 to the east, with a hump in it.
    let ground = |x: f32, y: f32| Some(10.0 + x / 4.0 - y / 5.0 + 0.8 * (-(x - 12.0).powi(2) / 4.0).exp());
    for (style, most) in [
        ("rail", 60.0),
        ("picket", 260.0),
        ("wattle", 420.0),
        ("zigzag", 100.0),
        ("buck", 170.0),
        ("iron", 380.0),
        ("palisade", 160.0),
        ("hedge", 330.0),
        ("deadhedge", 480.0),
    ] {
        for j in [
            serde_json::json!({ "points": [[5, 5], [15, 9], [25, 5]], "height": 1.2 }),
            serde_json::json!({ "points": [[5, 5], [15, 5], [15, 15], [5, 15]], "closed": true, "height": 0.6 }),
            serde_json::json!({ "points": [[5, 5], [15, 5], [15, 15]], "corners": [1], "height": 1.8, "wear": 1.0, "seed": 9 }),
        ] {
            let mut j = j;
            j["style"] = style.into();
            let w = wall(j);
            let t = tris(&w, &ground);
            let long = w.line().len as f32;
            assert!((t.len() as f32) < most * long * w.height.max(1.0), "{style}: {} triangles on {long} m", t.len());
            let above = |p: &[f32; 3]| p[2] - ground(p[0], p[1]).unwrap();
            let top = t.iter().flatten().map(above).fold(f32::MIN, f32::max);
            assert!((w.height - 0.1..w.height + 0.45).contains(&top), "{style}: {top} m up, not {}", w.height);
            assert!(t.iter().all(|t| t.iter().any(|p| above(p) >= -0.081)), "{style}: a triangle under the ground");
            let (line, [ox, oy]) = (w.line(), w.points[0].map(f64::from));
            let spots = Spots::of(&line);
            let along = |p: &[f32; 3]| spots.along([f64::from(p[0]) - ox, f64::from(p[1]) - oy]);
            // No stretch as long as from post to post stands wholly off the ground.
            for k in 0..(long / 2.2) as usize {
                let near = |p: &&[f32; 3]| (along(p) - 2.2 * k as f64 - 1.1).abs() < 1.15;
                let foot = t.iter().flatten().filter(near).map(above).fold(f32::MAX, f32::min);
                assert!(foot < 0.0, "{style}: its foot is {foot} m up {k} m along");
            }
            for p in t.iter().flatten() {
                let (m, _) = line.at(along(p));
                let off = (f64::from(p[0]) - ox - m[0]).hypot(f64::from(p[1]) - oy - m[1]);
                // (A sprig of an overgrown hedge, at the outside of a corner.)
                let most = match style {
                    "hedge" | "deadhedge" => 1.15,
                    // (What came off lies beside it.)
                    "zigzag" | "buck" => 1.0,
                    _ => 0.45,
                };
                assert!(off < most, "{style}: something {off} m from its middle");
            }
            assert_eq!(t, tris(&w, &ground), "{style}: the same each time");
        }
    }
}

#[test]
fn timber_faces_the_way_its_light_says() {
    for style in ["rail", "picket", "wattle", "zigzag", "buck", "iron", "palisade"] {
        let w = wall(serde_json::json!({ "points": [[5, 5], [12, 8], [20, 5]], "style": style, "wear": 0.5 }));
        for f in alone(&w, &|x, _| Some(x * 0.1)).unwrap() {
            for (p, n) in f.mesh.positions.as_chunks::<3>().0.iter().zip(f.normals.as_chunks::<3>().0) {
                let a = across(p.map(|c| c.map(f64::from)));
                let lit = n.iter().map(|n| (0..3).map(|k| a[k] * f64::from(n[k])).sum::<f64>()).sum::<f64>();
                assert!(lit > -1e-9, "{style}: {p:?} looks {a:?}, lit {n:?}");
            }
        }
    }
}

#[test]
fn a_fence_or_hedge_has_gates_as_a_wall_does() {
    for style in SOFT {
        let w = wall(serde_json::json!({ "id": 4, "points": [[5, 5], [25, 5]], "style": style, "gates": [
            { "id": 2, "kind": "field", "at": 0.75 }, { "id": 1, "kind": "iron", "at": 0.25 }] }));
        let ground = |x: f32, _: f32| Some(1.0 + x * 0.02);
        assert_eq!(doors(std::slice::from_ref(&w), &ground).len(), 2);
        let foot = w.footprint();
        let inside = |p: &[f32]| (p[0] - 10.0).abs() < 1.0 || (p[0] - 20.0).abs() < 1.8;
        assert!(!foot.iter().flatten().any(|p| inside(p)), "{style}: a gateway is blocked");
        // (A gate's leaves swing: a leaf or two of a hedge past its post is in nobody's way.)
        let deep = |p: &[f32]| (p[0] - 10.0).abs() < 0.8 || (p[0] - 20.0).abs() < 1.6;
        assert!(!tris(&w, &ground).iter().flatten().any(|p| deep(p)), "{style}: something in a gateway");
        // Its timber gate hangs on timber, iron on stone.
        let posts: Vec<String> = alone(&w, &ground)
            .unwrap()
            .iter()
            .rev()
            .map(|f| f.mesh.groups[0].0.clone())
            .filter(|t| dead::SPRAYS.iter().all(|s| s.0 != t))
            .take(2)
            .collect();
        let timber = if style == "deadhedge" { dead::BRUSH[0].0 } else { fence::WOOD[0].0 };
        // (An iron fence's hangs on stone as well.)
        let first = if style == "iron" { STONES[0].0 } else { timber };
        assert_eq!(posts, [first, STONES[0].0], "{style}");
    }
}

#[test]
fn the_softer_of_two_that_meet_gives_way() {
    let ground = |x: f32, y: f32| Some(x * 0.1 + y * 0.05);
    let cut = |a: &str, b: &str| {
        let (long, side) = (
            wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "style": a })),
            wall(serde_json::json!({ "points": [[15, 5], [15, 12]], "style": b })),
        );
        [true, false].map(|later| {
            [(&long, &side, !later), (&side, &long, later)].map(|(w, o, later)| join::cutters(w, [(o, later)].into_iter()).len())
        })
    };
    for soft in SOFT {
        for stone in ["coursed", "rough"] {
            // Whichever was drawn first, and whichever ends in the other.
            assert_eq!(cut(stone, soft), [[0, 1]; 2], "{soft} into {stone}");
            assert_eq!(cut(soft, stone), [[1, 0]; 2], "{stone} into {soft}");
        }
    }
    assert_eq!(cut("hedge", "rail"), [[0, 1]; 2]);
    assert_eq!(cut("hedge", "hedge"), [[0, 1]; 2]);
    assert_eq!(cut("rail", "wattle"), [[0, 0]; 2], "fences leave each other whole");
    // No pale stands in the stone it runs into.
    let long = wall(serde_json::json!({ "points": [[5, 5], [25, 5]] }));
    for style in ["rail", "picket", "wattle", "zigzag", "buck", "iron", "palisade"] {
        let w = wall(serde_json::json!({ "points": [[15, 12], [15, 5]], "style": style }));
        let m = model(&w, [(&long, false)].into_iter(), &ground).unwrap();
        let t: Vec<_> = m.iter().flat_map(|f| f.mesh.positions.as_chunks::<3>().0.to_vec()).collect();
        let near = t.iter().flatten().map(|p| p[1]).fold(f32::MAX, f32::min);
        assert!((5.1..5.4).contains(&near), "{style}: it stops {near}");
    }
}

#[test]
fn a_worn_fence_blocks_as_a_new_one_does() {
    for style in SOFT {
        let of = |wear: f32| wall(serde_json::json!({ "points": [[5, 5], [35, 5]], "style": style, "wear": wear }));
        assert_eq!(of(0.0).footprint(), of(1.0).footprint(), "{style}");
        let count = |w: Wall| tris(&w, &|_, _| Some(0.0)).len();
        // (Iron bends more than it breaks, and is cut finer for it.)
        assert!(style == "iron" || count(of(1.0)) < count(of(0.0)), "{style}: nothing has come off it");
    }
}

#[test]
fn a_hedge_may_be_over_ones_head_and_still_not_fade() {
    let of = |style: &str, h: f32| Wall::of(&serde_json::json!({ "points": [[5, 5], [15, 5]], "style": style, "height": h }));
    assert!(of("hedge", 2.5).is_ok() && of("hedge", 2.6).is_err() && of("rail", 1.9).is_err() && of("coursed", 1.9).is_err());
    for f in alone(&of("hedge", 2.5).unwrap(), &|x, _| Some(x * 0.5)).unwrap() {
        assert!(f.mesh.max[2] - f.mesh.min[2] < crate::objects::TREE_HEIGHT, "a part of it is a tree's height");
    }
}

#[test]
fn soil_lies_along_the_foot_and_not_in_the_gateway() {
    for (style, beside) in [("coursed", 0.45), ("rough", 0.45), ("rail", 0.2), ("hedge", 0.55)] {
        let of = |soil: f32| {
            wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "style": style, "soil": soil,
                "gates": [{ "id": 1, "kind": "gap", "at": 0.5 }] }))
        };
        assert!(Soil::near(&[of(0.0)], [0.0; 2], [30.0; 2]).is_none());
        let walls = [of(1.0)];
        assert!(Soil::near(&walls, [30.0, 0.0], [40.0, 10.0]).is_none(), "{style}: 5 m off");
        let soil = Soil::near(&walls, [0.0; 2], [10.0; 2]).unwrap();
        let light = |x: f32, y: f32| soil.tint(x, y)[1];
        for k in 0..30 {
            let x = 6.0 + k as f32 / 10.0;
            assert!(light(x, 5.0 + beside) < 0.85, "{style}: beside it, {}", light(x, 5.0 + beside));
            assert_eq!(light(x, 6.5), 1.0, "{style}: a metre and a half off");
        }
        assert_eq!(soil.tint(15.0, 5.0), [1.0; 3], "{style}: in the gateway");
        // Brown: least blue.
        let [r, g, b] = soil.tint(8.0, 5.0);
        assert!(r > g && g > b, "{r} {g} {b}");
    }
}

#[test]
fn soil_on_a_wall_costs_no_triangles_and_tells_each_corners_height() {
    let ground = |x: f32, _: f32| Some(x / 5.0);
    for style in ["coursed", "picket", "hedge"] {
        let of =
            |soil: f32| alone(&wall(serde_json::json!({ "points": [[5, 5], [15, 5]], "style": style, "soil": soil })), &ground).unwrap();
        let (clean, soiled) = (of(0.0), of(1.0));
        assert!(clean.iter().all(|f| f.soil.is_empty()));
        for (c, s) in clean.iter().zip(&soiled) {
            assert_eq!(c.mesh.positions, s.mesh.positions);
            if style == "hedge" {
                assert!(s.soil.is_empty(), "leaves have none");
                continue;
            }
            assert_eq!(s.soil.len(), s.mesh.positions.len());
            for (p, [much, up]) in s.mesh.positions.iter().zip(&s.soil) {
                assert!((0.5..=1.0).contains(much) && (up - (p[2] - p[0] / 5.0)).abs() < 0.006, "{p:?}: {much} {up}");
            }
        }
    }
}

#[test]
fn weeds_grow_beside_a_wall_on_the_ground_and_block_nothing() {
    let ground = |x: f32, y: f32| Some(10.0 + x / 4.0 - y / 6.0);
    let weeds = |parts: &[Flat]| -> Vec<[[f32; 3]; 3]> {
        let mine = |f: &&Flat| f.mesh.groups.iter().all(|g| foot::WEEDS.iter().any(|w| w.0 == g.0));
        parts.iter().filter(mine).flat_map(|f| f.mesh.positions.as_chunks::<3>().0.to_vec()).collect()
    };
    for style in ["coursed", "rough", "picket", "hedge"] {
        // A garden with a gate, so inside corners too.
        let of = |weeds: f32| {
            wall(
                serde_json::json!({ "points": [[5, 5], [15, 5], [15, 15], [5, 15]], "closed": true, "corners": [0, 1, 2, 3], "style": style,
                "weeds": weeds, "gates": [{ "id": 1, "kind": "field", "at": 0.125 }] }),
            )
        };
        let (none, some, full) = (alone(&of(0.0), &ground).unwrap(), alone(&of(0.4), &ground).unwrap(), alone(&of(1.0), &ground).unwrap());
        let (a, b, c) = (weeds(&none).len(), weeds(&some).len(), weeds(&full).len());
        assert!(a == 0 && b > 100 && c > 3 * b / 2, "{style}: {a} {b} {c}");
        assert!((c as f32) < 40.0 * 260.0, "{style}: {c} triangles");
        let half = if style == "picket" { 0.0 } else { 0.25 };
        let over = |p: &[f32; 3]| p[2] - ground(p[0], p[1]).unwrap();
        let rooted = weeds(&full).iter().filter(|t| t.iter().any(|p| over(p).abs() < 0.02)).count();
        assert!(rooted > c / 5, "{style}: {rooted} of {c} stand on the ground");
        for t in weeds(&full) {
            assert!(t.iter().all(|p| (-0.05..0.8).contains(&over(p))), "{style}: {t:?} is sunk or over a wall");
            // (Its middle is off the wall and near it, and out of the 3.7 m gateway.)
            let mid = [0, 1].map(|k| t.iter().map(|p| p[k]).sum::<f32>() / 3.0);
            let off = ((mid[0] - 10.0).abs().max((mid[1] - 10.0).abs()) - 5.0).abs();
            assert!((half - 0.15..1.2).contains(&off), "{style}: {off} m from its middle");
            assert!(mid[1] > 6.5 || (mid[0] - 10.0).abs() > 1.5, "{style}: in the gateway");
        }
        assert_eq!(of(0.0).footprint(), of(1.0).footprint());
    }
}

/// The walls whose soil the editor's own test (its tests/soil.test.js) works out too: these numbers are in both.
#[test]
fn the_editor_works_out_the_same_soil() {
    let walls = [
        wall(serde_json::json!({ "points": [[5, 5], [14, 8], [25, 5]], "style": "rough", "seed": 3, "soil": 0.6,
            "gates": [{ "id": 1, "kind": "garden", "at": 0.3 }] })),
        wall(serde_json::json!({ "points": [[8, 14], [18, 14], [18, 24], [8, 24]], "closed": true, "corners": [0, 1, 2, 3], "seed": 7,
            "height": 0.9, "soil": 1.0, "gates": [{ "id": 1, "kind": "field", "at": 0.125 }] })),
    ];
    let soil = Soil::near(&walls, [0.0; 2], [30.0; 2]).unwrap();
    let at = |x: f32, y: f32| ((1.0 - soil.tint(x, y)[2]) / (1.0 - foot::DARK[2] as f32) * 100.0).round() as i32;
    let places: [[f32; 2]; 14] = [
        [6.0625, 5.5625],
        [7.5625, 6.9375],
        [11.0625, 7.5625],
        [16.0625, 8.4375],
        [20.0625, 7.1875],
        [25.1875, 5.0625],
        [9.0625, 14.5625],
        [13.0625, 14.0625],
        [17.4375, 14.5625],
        [18.5625, 19.0625],
        [18.5625, 24.5625],
        [8.0625, 20.0625],
        [7.3125, 17.0625],
        [12.0625, 24.6875],
    ];
    assert_eq!(places.map(|[x, y]| at(x, y)), [58, 9, 0, 26, 57, 47, 84, 0, 84, 76, 29, 86, 12, 19]);
}

#[test]
fn a_wall_is_built_of_its_own_textures_and_stays_the_same_shape() {
    let ground = |x: f32, _: f32| Some(x / 8.0);
    let names = |parts: &[Flat]| -> std::collections::BTreeSet<String> {
        parts.iter().flat_map(|f| f.mesh.groups.iter().map(|g| g.0.clone())).collect()
    };
    let set = |list: &[&str]| -> std::collections::BTreeSet<String> { list.iter().map(|s| (*s).to_string()).collect() };
    // (The game's own, so an install the tests can see has them.)
    for (style, textures, all) in [
        ("coursed", vec!["TTU01_rock3"], vec!["ttu01_rock3", CORE]),
        ("rough", vec!["ttu01_rock3", "tdm01_rock03"], vec!["ttu01_rock3", "tdm01_rock03", CORE]),
        ("rail", vec!["trm02_wood01", "trm02_wood04", "trm02_wood02"], vec!["trm02_wood01", "trm02_wood04", "trm02_wood02"]),
        // (A hedge's one texture is its leaves; its gate still hangs on timber.)
        ("hedge", vec!["ttr01_treefol04"], vec!["ttr01_treefol04", hedge::LEAVES[1].0, fence::WOOD[0].0]),
        ("hedge", vec!["ttr01_treefol04", "ttd01_bark01"], vec!["ttr01_treefol04", "ttd01_bark01", fence::WOOD[0].0]),
    ] {
        let of = |textures: serde_json::Value| {
            wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "style": style, "textures": textures,
                "gates": [{ "id": 1, "kind": "field", "at": 0.5 }] }))
        };
        let (plain, own) = (of(serde_json::Value::Null), of(serde_json::json!(textures)));
        assert_eq!(names(&alone(&own, &ground).unwrap()), set(&all), "{style}");
        let corners = |w: &Wall| {
            let mut all: Vec<[u32; 3]> =
                alone(w, &ground).unwrap().iter().flat_map(|f| f.mesh.positions.iter().map(|p| p.map(f32::to_bits))).collect();
            all.sort_unstable();
            all
        };
        assert!(corners(&plain) == corners(&own), "{style}: another texture moved a stone");
    }
}

#[test]
fn a_wall_made_darker_is_so_but_for_its_weeds() {
    let ground = |_: f32, _: f32| Some(0.0);
    let of = |brightness: f32| {
        let j = serde_json::json!({ "points": [[5, 5], [15, 5]], "weeds": 1.0, "brightness": brightness });
        alone(&wall(j), &ground).unwrap()
    };
    assert!(of(1.0).iter().all(|f| f.tones.is_empty()));
    for f in of(0.65) {
        let weeds = f.mesh.groups.iter().all(|g| foot::WEEDS.iter().any(|w| w.0 == g.0));
        assert_eq!(f.tones, if weeds { Vec::new() } else { vec![-35; f.mesh.groups.len()] });
    }
    // The editor is told by group.
    let mut j = serde_json::json!({ "points": [[5, 5], [15, 5]], "weeds": 1.0, "ground": [[0, 0, 0], [0, 0, 0]] });
    assert!(preview(&j).unwrap().tones.is_empty());
    j["brightness"] = 1.3.into();
    let f = preview(&j).unwrap();
    assert_eq!(f.tones.len(), f.mesh.groups.len());
    for (g, tone) in f.mesh.groups.iter().zip(&f.tones) {
        assert_eq!(*tone, if foot::WEEDS.iter().any(|w| w.0 == g.0) { 0 } else { 30 }, "{}", g.0);
    }
}

#[test]
fn a_walls_textures_and_brightness_are_checked() {
    let err = |j: serde_json::Value| {
        let mut w = serde_json::json!({ "points": [[5, 5], [15, 5]] });
        w.as_object_mut().unwrap().extend(j.as_object().unwrap().clone());
        format!("{:#}", Wall::of(&w).unwrap_err())
    };
    assert!(err(serde_json::json!({ "textures": "rock" })).contains("list of textures' names"));
    assert!(err(serde_json::json!({ "textures": ["a", "b", "c", "d"] })).contains("not up to 3"));
    assert!(err(serde_json::json!({ "textures": ["../rock"] })).contains("not a texture's name"));
    assert!(err(serde_json::json!({ "brightness": 0.1 })).contains("0.4 to 1.6"));
}

/// The triangles of `parts` of these textures.
fn of_these(parts: &[Flat], textures: &[(&str, f64)]) -> Vec<[[f32; 3]; 3]> {
    let mine = |f: &&Flat| f.mesh.groups.iter().all(|g| textures.iter().any(|w| w.0 == g.0));
    parts.iter().filter(mine).flat_map(|f| f.mesh.positions.as_chunks::<3>().0.to_vec()).collect()
}

/// The low wall's own, and what is behind its joints.
const DRESSED: [(&str, f64); 4] = [plinth::DRESSED[0], plinth::DRESSED[1], plinth::DRESSED[2], (CORE, 0.0)];

#[test]
fn iron_rusts_as_it_wears_most_low_down_and_grows_no_moss() {
    let ground = |x: f32, _: f32| Some(x / 6.0);
    let of = |wear: f32, moss: f32| {
        alone(&wall(serde_json::json!({ "points": [[5, 5], [45, 5]], "style": "iron", "wear": wear, "moss": moss })), &ground).unwrap()
    };
    assert!(of(0.0, 1.0).iter().all(|f| f.moss.is_empty()), "new iron has neither");
    let mean = |m: &[Flat], keep: &dyn Fn(f32) -> bool| {
        let all = m.iter().flat_map(|f| f.mesh.positions.iter().zip(&f.moss));
        let (n, sum) = all.filter(|(p, _)| keep(p[2] - p[0] / 6.0)).fold((0, 0.0), |(n, s), (_, v)| (n + 1, s - v));
        sum / n as f32
    };
    let (some, full) = (of(0.4, 1.0), of(1.0, 0.0));
    for f in some.iter().chain(&full) {
        assert!(f.moss.len() == f.mesh.positions.len() && f.moss.iter().all(|v| (-1.0..=0.0).contains(v)));
    }
    assert!(mean(&some, &|_| true) < mean(&full, &|_| true) - 0.2);
    assert!(mean(&some, &|up| up < 0.2) > mean(&some, &|up| (0.4..0.8).contains(&up)) + 0.1, "low down");
    // Bars that don't break stand where they did.
    assert_eq!(wall(serde_json::json!({ "points": [[5, 5], [45, 5]], "style": "iron", "wear": 1.0 })).footprint().len(), 2);
}

#[test]
fn an_iron_fence_may_be_tall_and_still_not_fade() {
    let of = |h: f32, base: bool| Wall::of(&serde_json::json!({ "points": [[5, 5], [15, 5]], "style": "iron", "height": h, "base": base }));
    assert!(of(2.6, false).is_err() && of(0.6, false).is_ok());
    assert!(of(0.9, true).unwrap_err().to_string().contains("not 1 to 2.5 m"), "a low wall leaves no room for less");
    for base in [false, true] {
        for f in alone(&of(2.5, base).unwrap(), &|x, _| Some(x * 0.5)).unwrap() {
            assert!(f.mesh.max[2] - f.mesh.min[2] < crate::objects::TREE_HEIGHT, "a part of it is a tree's height");
        }
    }
}

#[test]
fn an_iron_fence_stands_on_its_low_wall_wherever_the_ground_goes() {
    let ground = |x: f32, y: f32| Some(10.0 + x / 4.0 - y / 5.0 + 0.8 * (-(x - 12.0).powi(2) / 4.0).exp());
    let above = |p: &[f32; 3]| p[2] - ground(p[0], p[1]).unwrap();
    for j in [
        serde_json::json!({ "points": [[5, 5], [15, 9], [25, 5]], "height": 1.7 }),
        serde_json::json!({ "points": [[5, 5], [15, 5], [15, 15], [5, 15]], "closed": true, "height": 1.0 }),
        serde_json::json!({ "points": [[5, 5], [15, 5], [15, 15]], "corners": [1], "height": 2.5, "wear": 1.0, "seed": 9 }),
        serde_json::json!({ "points": [[5, 5], [10, 5], [8, 10]], "corners": [1], "height": 1.5 }),
        serde_json::json!({ "points": [[5, 5], [25, 5]], "height": 1.5, "gates": [{ "id": 1, "kind": "iron", "at": 0.5 }] }),
    ] {
        let mut j = j;
        j["style"] = "iron".into();
        j["base"] = true.into();
        let w = wall(j.clone());
        let m = alone(&w, &ground).unwrap();
        let (iron, stone) = (of_these(&m, &iron::IRON), of_these(&m, &DRESSED));
        assert!(!iron.is_empty() && ((iron.len() + stone.len()) as f64) < 700.0 * w.line().len, "{j}");
        let foot = iron.iter().flatten().map(above).fold(f32::MAX, f32::min);
        assert!((0.25..0.45).contains(&foot), "its iron starts {foot} m up: {j}");
        let top = iron.iter().flatten().map(above).fold(f32::MIN, f32::max);
        assert!((w.height - 0.1..w.height + 0.45).contains(&top), "{top} m up: {j}");
        let line = w.line();
        let spots = Spots::of(&line);
        for p in stone.iter().flatten().filter(|_| w.gates.is_empty()) {
            let q = [f64::from(p[0]) - 5.0, f64::from(p[1]) - 5.0];
            let (c, _) = line.at(spots.along(q));
            let off = (q[0] - c[0]).hypot(q[1] - c[1]);
            // (A sharp corner's outer edge is twice as far.)
            assert!(off < 0.42 && above(p) < 0.70, "{p:?} is {off} m off, {} up: {j}", above(p));
        }
        for f in &m {
            for (p, n) in f.mesh.positions.as_chunks::<3>().0.iter().zip(f.normals.as_chunks::<3>().0) {
                let a = across(p.map(|c| c.map(f64::from)));
                let lit = n.iter().map(|n| (0..3).map(|k| a[k] * f64::from(n[k])).sum::<f64>()).sum::<f64>();
                assert!(lit > -1e-6, "lit from behind: {p:?} {n:?}");
            }
        }
        assert_eq!(tris(&w, &ground), tris(&w, &ground));
        // It blocks as the fence alone does, and no other style has one.
        let mut plain = j.clone();
        plain["base"] = false.into();
        assert_eq!(w.footprint(), wall(plain).footprint());
        if j["height"].as_f64() <= Some(1.8) {
            j["style"] = "rail".into();
            assert!(!wall(j).base);
        }
    }
}

#[test]
fn a_low_wall_under_a_fence_faces_outwards_and_may_be_mossy() {
    let of = |moss: f32, wear: f32| {
        let j = serde_json::json!({ "points": [[5, 5], [15, 5]], "style": "iron", "height": 1.5, "base": true, "moss": moss,
            "wear": wear, "brightness": 0.7, "gates": [{ "id": 1, "kind": "garden", "at": 0.5 }] });
        alone(&wall(j), &|_, _| Some(0.0)).unwrap()
    };
    let m = of(0.8, 0.8);
    let iron = |f: &Flat| f.mesh.groups[0].0 == iron::IRON[0].0;
    for f in &m {
        assert!(!iron(f) || f.moss.iter().all(|v| *v <= 0.0), "rust alone on the iron");
        assert_eq!(f.moss.len(), f.mesh.positions.len());
        // (Its brightness is the iron's; the stone is darker with its years.)
        assert!(f.tones.iter().all(|t| *t == if iron(f) { -30 } else { -24 }) && f.tones.len() == f.mesh.groups.len());
    }
    // Old, it is mossy and stained whether or not it was asked to be; new, it is as clean as the iron.
    let spread = |m: &[Flat]| {
        let all: Vec<f32> = m.iter().filter(|f| !iron(f)).flat_map(|f| f.moss.clone()).collect();
        (all.iter().any(|v| *v > 0.3), all.iter().any(|v| *v < -0.2))
    };
    assert_eq!(spread(&of(0.0, 1.0)), (true, true));
    assert!(of(0.0, 0.0).iter().all(|f| f.moss.is_empty() && (iron(f) || f.tones.is_empty())));
    assert!(m.iter().filter(|f| !iron(f)).any(|f| f.moss.iter().any(|v| *v > 0.3)));
    assert!(of(0.8, 0.0).iter().all(|f| f.moss.is_empty() == iron(f)), "moss without rust");
    let (mut south, mut north, mut up) = (0.0, 0.0, 0.0);
    for t in of_these(&m, &DRESSED) {
        let a = across(t.map(|p| p.map(f64::from)));
        let mid = t.iter().map(|p| p[1]).sum::<f32>() / 3.0;
        *(if mid < 5.0 { &mut south } else { &mut north }) += a[1];
        up += a[2].max(0.0);
    }
    assert!(south < -5.0 && north > 5.0 && up > 2.0, "{south} {north} {up}");
}

#[test]
fn low_walls_that_meet_are_cut_at_each_others_faces_and_their_fences_are_whole() {
    let ground = |_: f32, _: f32| Some(0.0);
    let of = |points: serde_json::Value, style: &str, base: bool| {
        wall(serde_json::json!({ "points": points, "style": style, "base": base, "height": 1.5 }))
    };
    let long = of(serde_json::json!([[5, 5], [25, 5]]), "iron", true);
    let side = of(serde_json::json!([[15, 12], [15, 5]]), "iron", true);
    let near = |t: &[[[f32; 3]; 3]]| t.iter().flatten().map(|p| p[1]).fold(f32::MAX, f32::min);
    let m = model(&side, [(&long, false)].into_iter(), &ground).unwrap();
    let stops = near(&of_these(&m, &DRESSED));
    assert!((5.05..5.25).contains(&stops), "its stone stops at {stops}, not at the other's");
    assert!(near(&of_these(&m, &iron::IRON)) < 5.1, "its rails run on to the other's");
    // End to end, both fences run to where they meet; an end nothing meets has its post on the slab.
    let on = of(serde_json::json!([[5, 5], [5, 12]]), "iron", true);
    let first = |m: &[Flat], k: usize| of_these(m, &iron::IRON).iter().flatten().map(|p| p[k]).fold(f32::MAX, f32::min);
    assert!(first(&model(&long, [(&on, true)].into_iter(), &ground).unwrap(), 0) < 5.0);
    assert!(first(&model(&on, [(&long, false)].into_iter(), &ground).unwrap(), 1) < 5.1);
    assert!((5.0..5.1).contains(&first(&alone(&long, &ground).unwrap(), 0)));
    assert!(join::cutters(&long, [(&side, true)].into_iter()).is_empty());
    // A lighter fence ends at the stone, and iron at a real wall.
    let rail = of(serde_json::json!([[15, 12], [15, 5]]), "rail", false);
    assert_eq!(join::cutters(&rail, [(&long, false)].into_iter()).len(), 1);
    let stone = of(serde_json::json!([[5, 5], [25, 5]]), "coursed", false);
    assert_eq!(join::cutters(&side, [(&stone, false)].into_iter()).len(), 1);
    assert!(join::cutters(&stone, [(&side, false)].into_iter()).is_empty());
}

#[test]
fn ivy_climbs_walls_and_fences_but_no_hedge_and_blocks_nothing() {
    let ground = |x: f32, y: f32| Some(10.0 + x / 5.0 - y / 6.0);
    for style in ["coursed", "rough", "rail", "picket", "wattle", "zigzag", "buck", "iron", "palisade", "hedge", "deadhedge"] {
        let of = |ivy: f32| {
            wall(serde_json::json!({ "points": [[5, 5], [25, 5], [25, 15]], "corners": [1], "style": style, "ivy": ivy,
                "gates": [{ "id": 1, "kind": "gap", "at": 0.3 }] }))
        };
        // (Its leaves: a hedge and a dead hedge have none of these.)
        let count = |w: &Wall| of_these(&alone(w, &ground).unwrap(), &ivy::IVY).len();
        let (none, some, full) = (count(&of(0.0)), count(&of(0.5)), count(&of(1.0)));
        if ["hedge", "deadhedge"].contains(&style) {
            assert_eq!([none, some, full], [0; 3], "{style}");
            continue;
        }
        assert!(none == 0 && some > 200 && full > 3 * some / 2, "{style}: {none} {some} {full}");
        assert!((full as f32) < 900.0 * 30.0, "{style}: {full} triangles of ivy");
        assert_eq!(of(0.0).footprint(), of(1.0).footprint());
        for p in of_these(&alone(&of(1.0), &ground).unwrap(), &ivy::IVY).iter().flatten() {
            let up = p[2] - ground(p[0], p[1]).unwrap();
            assert!((-0.55..of(1.0).height + 0.7).contains(&up), "{style}: a leaf {up} m up");
            // (The gap's middle is 9 m along; a leaf may hang into it.)
            assert!((p[0] - 14.0).abs() > 0.55 || (p[1] - 5.0).abs() > 1.0, "{style}: ivy in the gap at {p:?}");
        }
    }
    assert!(Wall::of(&serde_json::json!({ "points": [[5, 5], [15, 5]], "ivy": 1.5 })).is_err());
}

#[test]
fn a_palisade_is_logs_side_by_side_over_ones_head_and_still_not_fade() {
    let of = |j: serde_json::Value| Wall::of(&j);
    let line = |h: Option<f32>| {
        let mut j = serde_json::json!({ "points": [[5, 5], [15, 5]], "style": "palisade" });
        if let Some(h) = h {
            j["height"] = h.into();
        }
        of(j)
    };
    assert_eq!(line(None).unwrap().height, PALISADE_USUAL, "taller than a fence when no height is given");
    assert!(line(Some(3.0)).is_ok() && line(Some(3.1)).is_err() && line(Some(0.6)).is_ok());
    // On a slope of 1 in 2, no part of it is a tree's height, and each log stands on the ground under it.
    let ground = |x: f32, _: f32| Some(x * 0.5);
    let w = line(Some(3.0)).unwrap();
    for f in alone(&w, &ground).unwrap() {
        assert!(f.mesh.max[2] - f.mesh.min[2] < crate::objects::TREE_HEIGHT, "a part of it is a tree's height");
    }
    // Seen from in front, a new one has no gap between its logs.
    let low = |p: &[f32; 3]| p[2] - ground(p[0], p[1]).unwrap() < -0.1;
    let mut spans: Vec<[f32; 2]> = tris(&w, &ground)
        .iter()
        .filter(|t| t.iter().any(low))
        .map(|t| [t.iter().map(|p| p[0]).fold(f32::MAX, f32::min), t.iter().map(|p| p[0]).fold(f32::MIN, f32::max)])
        .collect();
    spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut reach = spans[0][1];
    for s in &spans[1..] {
        assert!(s[0] - reach < 0.03, "a gap from {reach} to {} m", s[0]);
        reach = reach.max(s[1]);
    }
    assert!(spans[0][0] < 5.2 && reach > 14.8, "its logs run from {} to {reach} m", spans[0][0]);
    // Its gate's posts are as tall as its logs.
    let gated = wall(serde_json::json!({ "points": [[5, 5], [25, 5]], "style": "palisade", "height": 2.8,
        "gates": [{ "id": 1, "kind": "field", "at": 0.5 }] }));
    let flat = |_: f32, _: f32| Some(0.0);
    let posts = alone(&gated, &flat)
        .unwrap()
        .into_iter()
        .filter(|f| f.mesh.max[0] - f.mesh.min[0] > 3.0 && f.mesh.max[0] < 18.0 && f.mesh.min[0] > 12.0)
        .collect::<Vec<_>>();
    assert_eq!(posts.len(), 1, "one model of its two posts");
    assert!(posts[0].mesh.max[2] > 2.85, "its posts stand {} m", posts[0].mesh.max[2]);
}

#[test]
fn the_stockade_gate_is_a_door_the_game_can_open_each_way() {
    let c = mg_mdl::compile::compile(stockade::model().as_bytes(), &Default::default()).expect("it compiles");
    let m = mg_mdl::Model::read(&c.binary).unwrap();
    for anim in ["closed", "opening1", "opened1", "closing1", "opening2", "opened2", "closing2", "die", "dead", "trans"] {
        assert!(m.animation(anim).is_some(), "no {anim}");
    }
    // Its leaves turn opposite ways about their hinges, and back.
    let turn = |anim: &str, node: &str| {
        let a = m.animation(anim).unwrap();
        let n = a.nodes.iter().find(|n| n.name.eq_ignore_ascii_case(node)).unwrap();
        let c = n.controllers.iter().find(|c| c.name == "orientation").unwrap();
        c.row(c.times.len() - 1).to_vec()
    };
    let (l, r) = (turn("opened1", "a_l"), turn("opened1", "a_r"));
    assert!((l[2] + r[2]).abs() < 1e-3 && l[2].abs() > 0.5, "{l:?} {r:?}");
    assert_ne!(turn("opened1", "a_l"), turn("opened2", "a_l"));
    // The game finds its walkmesh's parts by the model's last two letters.
    let w = stockade::walkmesh();
    for part in ["wg_closed", "wg_open1", "wg_open2", "dp_open1_01", "dp_open2_01", "dp_closed_01", "dp_closed_02"] {
        assert!(w.contains(&format!("node {} 01_DWK_{part}\n", if part.starts_with("wg") { "trimesh" } else { "dummy" })), "{part}");
    }
    assert!(stockade::MODEL.len() <= 16 && stockade::MODEL.ends_with("01"));
    // The editor draws its leaves shut, as tall as the game will, across its opening.
    let f = stockade::shut();
    assert!((f.mesh.max[2] - stockade::TOP as f32).abs() < 0.08 && f.mesh.min[2] > 0.0);
    assert!((f.mesh.max[0] - f.mesh.min[0] - stockade::WIDE as f32).abs() < 0.1);
}

#[test]
fn a_stockade_gate_takes_the_modules_row_and_a_beam_over_it_on_a_high_palisade() {
    let table = |rows: &str| {
        let mut mem = mg_resman::MemContainer::new();
        let text = format!("2DA V2.0\n\n Label Model TileSet TemplateResRef\n0 A trm_udoor_09 **** ****\n{rows}");
        mem.insert(mg_resman::ResKey::parse("doortypes", mg_core::ResType::TWODA).unwrap(), text.into_bytes());
        let mut rm = mg_resman::ResMan::new();
        rm.add(mg_resman::priority::KEY, "key:data/nwn_base", mg_resman::LayerClass::Key, mem);
        mg_rules::GameData::new(rm, mg_tlk::Tlk::new(mg_core::Language::ENGLISH))
    };
    assert_eq!(stockade::row(&table("1 B other **** ****\n2 LS_StockadeGate LS_PalGate_01 **** nw_door_ttr_07\n")), Some(2));
    assert_eq!(stockade::row(&table("1 B other **** ****\n")), None);
    assert!(stockade::missing_row().contains(stockade::MODEL));
    let of = |h: f32| {
        wall(serde_json::json!({ "id": 2, "points": [[5, 5], [25, 5]], "style": "palisade", "height": h,
            "gates": [{ "id": 1, "kind": "stockade", "at": 0.5 }] }))
    };
    let flat = |_: f32, _: f32| Some(0.0);
    let d = doors(std::slice::from_ref(&of(3.0)), &flat);
    assert_eq!(d.iter().map(|d| d.model).collect::<Vec<_>>(), [stockade::MODEL]);
    // Over the opening: nothing past its leaves on a palisade a little higher, a beam and logs to its top on a high one.
    let over =
        |w: &Wall| tris(w, &flat).iter().flatten().filter(|p| (p[0] - 15.0).abs() < 1.5 && p[2] > 2.45).map(|p| p[2]).fold(0.0, f32::max);
    assert!(over(&of(2.6)) < 0.1, "{}", over(&of(2.6)));
    assert!((2.95..3.1).contains(&over(&of(3.0))), "{}", over(&of(3.0)));
    // Its opening is clear below the beam.
    assert!(!tris(&of(3.0), &flat).iter().flatten().any(|p| (p[0] - 15.0).abs() < 1.6 && p[2] < 2.4));
}
