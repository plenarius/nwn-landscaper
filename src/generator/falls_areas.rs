// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: MIT

//! The shared fall areas (tests/data/falls, the same files as the editor's tests/fixtures/falls): the curtain's columns
//! ([`super::sheet_columns`]) are the ones the editor's view draws.

use super::*;

/// Shared fall area `name` as a heightmap.
pub(super) fn shared(name: &str) -> heightmap::Heightmap {
    let f = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/falls/{name}.json"));
    read(&serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap())
}

fn read(v: &serde_json::Value) -> heightmap::Heightmap {
    let num = |k: &str| v[k].as_array().unwrap().iter().map(|x| x.as_f64().map_or(f32::NAN, |x| x as f32)).collect::<Vec<f32>>();
    heightmap::Heightmap {
        spacing: v["spacing"].as_f64().unwrap() as f32,
        width: v["nx"].as_u64().unwrap() as usize,
        height: v["ny"].as_u64().unwrap() as usize,
        data: num("heights"),
        water: num("water"),
        ..heightmap::tests::plain()
    }
}

#[test]
fn the_shared_fall_areas_fall_where_the_editor_falls() {
    // (tests/data/falls: the same areas and columns as the editor's tests/fixtures/falls, as [i, j, dx, dy, wet])
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/falls");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    assert!(!files.is_empty());
    for f in files {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        let hm = read(&v);
        let (nx, ny) = (hm.width, hm.height);
        let mut got = Vec::new();
        for j in 0..ny as i64 - 1 {
            for i in 0..nx as i64 - 1 {
                for c in sheet_columns(&hm, i, j) {
                    let r = |x: f32| format!("{:.2}", x + 0.0);
                    got.push(format!("{i},{j},{},{},{}", r(c.dir[0]), r(c.dir[1]), c.wet));
                }
            }
        }
        let mut want: Vec<String> = v["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| format!("{},{},{:.2},{:.2},{}", c[0], c[1], c[2].as_f64().unwrap(), c[3].as_f64().unwrap(), c[4]))
            .collect();
        got.sort();
        want.sort();
        assert_eq!(got, want, "{}", f.display());
    }
}
