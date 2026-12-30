// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where players start: a sliver of ground at the area's middle was taken before the open ground beside it, and the check said
//! nothing led to it.

use std::path::Path;
use std::process::Command;

/// The check's report on 40 m by 40 m whose ground at (x, y) metres is `f` high.
fn check(name: &str, f: impl Fn(f32, f32) -> f32) -> serde_json::Value {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("start-point-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("xdg")).unwrap();
    let (tiles, n) = (4, 4 * 16 + 1);
    let heights: Vec<u8> = (0..n * n).flat_map(|k| f((k % n) as f32 * 0.625, (k / n) as f32 * 0.625).to_le_bytes()).collect();
    std::fs::write(root.join("mid.f32"), heights).unwrap();
    let area = serde_json::json!({
        "name": "mid", "tiles": tiles, "tilesY": tiles, "spacing": 0.625, "width": n, "height": n, "data": "mid.f32",
        "palette": ["grassMedium"],
    });
    let file = root.join("mid.json");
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

fn start(report: &serde_json::Value) -> (f64, f64, bool) {
    let p = report["fixed"]["points"].as_array().unwrap().iter().find(|p| p["tag"] == "start").unwrap();
    (p["at"][0].as_f64().unwrap(), p["at"][1].as_f64().unwrap(), p["walkmesh"].as_bool().unwrap())
}

#[test]
fn players_start_on_open_ground_not_on_a_sliver_nor_a_rock_s_top() {
    // (a ridge a sample wide across the middle, steep both sides; the ground each side is as large, so the south's, first in tile
    // order, is taken every time)
    let (x, y, on) = start(&check("ridge", |_, y| {
        if (y - 20.0).abs() < 0.4 {
            9.0
        } else if (y - 20.0).abs() < 4.0 {
            6.0
        } else {
            5.0
        }
    }));
    assert!(on && y < 19.0, "({x}, {y})");
    // (a flat rock 8 m across in the middle, nothing leading up it)
    let (x, y, on) = start(&check("rock", |x, y| if (x - 20.0).hypot(y - 20.0) < 4.0 { 12.0 } else { 5.0 }));
    assert!(on && (x - 20.0).hypot(y - 20.0) > 4.0, "({x}, {y})");
    let (x, y, on) = start(&check("flat", |_, _| 5.0));
    assert!(on && (x - 20.0).hypot(y - 20.0) < 1.0, "({x}, {y})");
}
