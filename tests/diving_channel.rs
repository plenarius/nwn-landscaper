// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Water to dive in on a tile it shares with a cliff's top, and a narrow channel from it to the next tile: no path node layout
//! stands for either, and both stay open to a swimmer, alike on both sides of the tiles' border.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The channel's south and north bank (m).
const CHANNEL: (f32, f32) = (13.0, 16.0);

/// A lake 5 m deep in the north, its level 0; ground at 6 m in the south, up to y = 13 m. A headland from the north, x = 18 to
/// 22 m, leaves only the channel between the tiles (1, 1) and (2, 1), which hold the cliff's top too.
fn ground(x: f32, y: f32) -> f32 {
    let headland = (18.0..=22.0).contains(&x) && y > CHANNEL.1;
    if y < CHANNEL.0 || headland { 6.0 } else { -5.0 }
}

struct Run {
    root: PathBuf,
}

impl Run {
    fn new() -> Run {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("diving-channel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("xdg")).unwrap();
        let (tiles, rows) = (4, 3);
        let (w, h) = (tiles * 16 + 1, rows * 16 + 1);
        let heights = (0..w * h).flat_map(|k| ground((k % w) as f32 * 0.625, (k / w) as f32 * 0.625).to_le_bytes());
        std::fs::write(root.join("lake.f32"), heights.collect::<Vec<u8>>()).unwrap();
        let area = serde_json::json!({
            "name": "lake", "tiles": tiles, "tilesY": rows, "spacing": 0.625, "width": w, "height": h, "data": "lake.f32",
            "water": [{ "i": 2, "j": 28, "level": 0.0 }], "export": { "deep_water": "dive" },
        });
        std::fs::write(root.join("lake.json"), area.to_string()).unwrap();
        Run { root }
    }

    /// What `landscaper check` prints of the area with debugging switch `switch` set.
    fn check(&self, switch: (&str, &str)) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
            .arg("check")
            .arg(self.root.join("lake.json"))
            .env("XDG_DATA_HOME", self.root.join("xdg"))
            .env("HOME", &self.root)
            .env_remove("NWN_ROOT")
            .env_remove("LANDSCAPER_MODULE_REPO")
            .env(switch.0, switch.1)
            .output()
            .unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        said
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

#[test]
fn a_channel_no_path_node_stands_for_stays_open_to_a_swimmer() {
    let run = Run::new();
    // Each side of the border at x = 20 m, as "y<from>-<to>:<# walkable, . not>".
    let said = run.check(("LS_DEBUG_SEAM", "5,6"));
    let side = |t: &str| -> Vec<String> {
        let line = said.lines().find_map(|l| l.strip_prefix(t)).unwrap_or_else(|| panic!("no {t}: {said}"));
        let segments: Vec<&str> = line.split_whitespace().collect();
        segments.chunks(2).filter(|s| s[0] == "x20.00").map(|s| s[1].to_string()).collect()
    };
    let (west, east) = (side("tile 5: "), side("tile 6: "));
    assert_eq!(west, east);
    let open = |s: &&String| s.ends_with('#') && s[1..].split('-').next().unwrap().parse::<f32>().unwrap() > CHANNEL.0;
    assert_eq!(west.iter().filter(open).count(), 2, "{west:?}");
    // A swimmer goes straight through it, and a walker along the cliff's top as before.
    let clicks = run.root.join("clicks.json");
    std::fs::write(&clicks, "[[17, 14.4, 23, 14.4], [23, 14.4, 17, 14.4], [11, 11, 29, 11]]").unwrap();
    let said = run.check(("LS_SIM_CLICKS", clicks.to_str().unwrap()));
    let routes: Vec<serde_json::Value> =
        said.lines().filter(|l| l.starts_with("{\"i\"")).map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(routes.len(), 3, "{said}");
    for r in &routes {
        assert_eq!(r["outcome"], "direct line", "{r}");
    }
}
