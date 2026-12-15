// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A 3 m rope bridge over a deep canyon, off its tiles' middle lines, is crossed by the path check. Its deck's sides drop 19 m,
//! which once took a walkmesh sample off each side and left too little for a tile's path node, and the bank tile it leaves
//! had no exit towards it: the game's exits are at fixed points, and the deck met the bank's edge between them.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    root: PathBuf,
}

impl Drop for Run {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

#[test]
fn a_narrow_rope_bridge_off_its_tiles_middle_is_crossed() {
    let run = Run { root: Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("narrow-deck-{}", std::process::id())) };
    let _ = std::fs::remove_dir_all(&run.root);
    std::fs::create_dir_all(run.root.join("xdg")).unwrap();
    // 8 by 8 tiles: banks at 25 m, a canyon floor at 6 m from y 32 to 48, its walls 4 m across.
    let (tiles, n) = (8, 8 * 16 + 1);
    let z = |y: f32| match y {
        y if (32.0..=48.0).contains(&y) => 6.0,
        y if !(28.0..=52.0).contains(&y) => 25.0,
        y => 6.0 + 19.0 * if y < 32.0 { 32.0 - y } else { y - 48.0 } / 4.0,
    };
    let heights: Vec<u8> = (0..n * n).flat_map(|k| z((k / n) as f32 * 0.625).to_le_bytes()).collect();
    std::fs::write(run.root.join("cny.f32"), heights).unwrap();
    std::fs::write(run.root.join("cny.materials"), vec![0u8; n * n]).unwrap();
    // Its middle 2.4 m into its tiles: the north-south exits are at 5 m (or 2.5 and 7.5 m together).
    let area = serde_json::json!({
        "name": "cny", "tiles": tiles, "tilesY": tiles, "spacing": 0.625, "width": n, "height": n, "data": "cny.f32",
        "materials": "cny.materials", "palette": ["grassMedium"],
        "bridges": [{ "from": [42.4, 22.0], "to": [42.4, 58.0], "width": 3, "style": "rope" }],
    });
    let file = run.root.join("cny.json");
    std::fs::write(&file, area.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
        .args(["check", "--json", file.to_str().unwrap()])
        .env("XDG_DATA_HOME", run.root.join("xdg"))
        .env("HOME", &run.root)
        .env_remove("NWN_ROOT")
        .env_remove("LANDSCAPER_MODULE_REPO")
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{said}");
    let report: serde_json::Value = serde_json::Deserializer::from_str(&said[said.find("\n{").map_or(0, |k| k + 1)..])
        .into_iter()
        .next()
        .and_then(Result::ok)
        .unwrap_or_else(|| panic!("no report in: {said}"));
    assert_eq!(report["bridges"][0]["crossed"], true, "{}", report["warnings"]);
}
