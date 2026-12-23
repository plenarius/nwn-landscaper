// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A cave mouth whose ground was dug into a pool after it was carved (nwn-module#1843): its floor hung in the air, up to 4.8 m
//! over the pool, and the check said nothing.

use std::path::Path;
use std::process::Command;

const FLOOR: f32 = 14.9;

/// The check's report on a cave 8 m wide facing east into a cliff at (22, 20), the ground before it lowered by `dug` (metres into
/// the cave to metres; less than 0 is before the mouth).
fn check(name: &str, dug: impl Fn(f32) -> f32) -> serde_json::Value {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("dug-entrance-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("xdg")).unwrap();
    let (tiles, n) = (4, 4 * 16 + 1);
    let heights: Vec<u8> = (0..n * n)
        .flat_map(|k| {
            let (u, v) = ((k % n) as f32 * 0.625 - 22.0, (k / n) as f32 * 0.625 - 20.0);
            let rock = u > 4.0 || (u > -0.5 && v.abs() > 4.0);
            (if rock { FLOOR + 5.0 } else { FLOOR - dug(u) }).to_le_bytes()
        })
        .collect();
    std::fs::write(root.join("cave.f32"), heights).unwrap();
    let area = serde_json::json!({
        "name": "cave", "tiles": tiles, "tilesY": tiles, "spacing": 0.625, "width": n, "height": n, "data": "cave.f32",
        "palette": ["grassMedium"],
        "entrances": [{ "id": 3, "x": 22, "y": 20, "dir": 0, "width": 8, "depth": 4, "floor": FLOOR }],
    });
    let file = root.join("cave.json");
    std::fs::write(&file, area.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
        .args(["check", "--json", file.to_str().unwrap()])
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("HOME", &root)
        .env_remove("NWN_ROOT")
        .env_remove("LANDSCAPER_MODULE_REPO")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let report = serde_json::from_slice(&out.stdout).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    report
}

fn warning<'a>(report: &'a serde_json::Value, kind: &str) -> Option<&'a serde_json::Value> {
    report["warnings"].as_array().unwrap().iter().find(|w| w["kind"] == kind)
}

#[test]
fn an_entrance_on_its_ground_is_not_warned_of() {
    let report = check("whole", |_| 0.0);
    assert!(warning(&report, "entrance_floor_off_ground").is_none() && report["entrances"][0]["reached"] == true, "{report}");
}

/// Dug out in a bank a creature can climb: it walks up out of the pool and in, and the check says the floor is off its ground.
#[test]
fn a_cave_over_a_dug_pool_is_walked_into_up_the_bank() {
    let report = check("bank", |u| (1.5 - u).clamp(0.0, 4.8));
    let w = warning(&report, "entrance_floor_off_ground").unwrap_or_else(|| panic!("{report}"));
    let why = w["why"].as_str().unwrap();
    assert!(w["entrance"] == 3 && (w["gap"].as_f64().unwrap() - 2.875).abs() < 0.01, "{w}");
    assert!(why.contains("entrance 3's floor, at 14.9 m") && why.contains("the ground is 2.9 m under it"), "{why}");
    assert!(report["entrances"][0]["reached"] == true, "{report}");
}

/// Dug sheer, 4.8 m: no walking on air to the door.
#[test]
fn a_cave_over_a_sheer_dug_pool_is_not_walked_into() {
    let report = check("sheer", |u| if u < 1.0 { 4.8 } else { 0.0 });
    let w = warning(&report, "entrance_floor_off_ground").unwrap_or_else(|| panic!("{report}"));
    assert!((w["gap"].as_f64().unwrap() - 4.8).abs() < 0.01, "{w}");
    assert!(report["entrances"][0]["reached"] == false && warning(&report, "entrance_not_reached").is_some(), "{report}");
}
