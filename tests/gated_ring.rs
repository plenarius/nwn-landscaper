// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Walled rings with a gate whose walls run near a tile's edge: the strip outside them took their tile, and the ground inside was shut.

use std::path::Path;
use std::process::Command;

/// A ring 10 m a side round each of `middles`, a gap in the middle of its south side, on flat ground through `landscaper check`:
/// each gate's entry in the report.
fn gates(middles: &[[f32; 2]]) -> Vec<serde_json::Value> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gated-ring-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("xdg")).unwrap();
    let (tiles, n) = (8, 8 * 16 + 1);
    std::fs::write(root.join("rings.f32"), 5f32.to_le_bytes().repeat(n * n)).unwrap();
    let walls: Vec<_> = middles
        .iter()
        .zip(1..)
        .map(|([x, y], id)| {
            serde_json::json!({
                "id": id, "points": [[x - 5.0, y - 5.0], [x + 5.0, y - 5.0], [x + 5.0, y + 5.0], [x - 5.0, y + 5.0]],
                "closed": true, "corners": [0, 1, 2, 3], "style": "rough", "gates": [{ "id": 1, "kind": "gap", "at": 0.125 }],
            })
        })
        .collect();
    let area = serde_json::json!({
        "name": "rings", "tiles": tiles, "tilesY": tiles, "spacing": 0.625, "width": n, "height": n, "data": "rings.f32",
        "palette": ["grassMedium"], "walls": walls,
    });
    let file = root.join("rings.json");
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
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    report["gates"].as_array().unwrap().clone()
}

/// The first fills a tile to a metre from its north edge. Each one's inside was shut, with no word of it from the check.
#[test]
fn a_ring_s_inside_is_kept_over_the_strip_outside_it() {
    for g in gates(&[[15.0, 24.0], [56.0, 23.0], [17.0, 63.0], [64.0, 63.0]]) {
        // (Its middle to and from the ground round the ring is among them; a long way round it may be too much for one click.)
        let n = |k: &str| g[k].as_u64().unwrap();
        assert!(n("walks") > 30 && n("arrived") + 6 > n("walks"), "{g}");
    }
}
