// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's water looks exported against a real game install: each dark look's water is drawn with its own texture, which the
//! shared hak holds with the rural tiles' whole water TXI, and a fall into it takes the look's colour; Clear keeps the game's
//! water. Ignored by default, because it needs the game's files: `NWN_ROOT=<the game> cargo test --test water_looks -- --ignored`.
//! It works in scratch folders.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    root: PathBuf,
}

impl Run {
    fn new(tag: &str) -> Run {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("water_looks-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/hak", "home/modules", "xdg", "areas"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Run { root }
    }

    /// Area `wlk`, 4 by 4 tiles: high ground at 8 m to y = 13 m, a cliff down to a pond's bed at 1 m from y = 17 m under water
    /// at 2.5 m, and a fall along the cliff's top; `water` the atmosphere's water as the editor saves it. Exported: the area
    /// hak's and the shared hak's files, by name.
    fn export(&self, water: Option<serde_json::Value>) -> (BTreeMap<String, Vec<u8>>, BTreeMap<String, Vec<u8>>) {
        let n = 4 * 16 + 1;
        let ground = |y: f32| {
            if y <= 13.0 {
                8.0
            } else if y >= 17.0 {
                1.0
            } else {
                8.0 - (y - 13.0) * 1.75
            }
        };
        let dir = self.root.join("areas");
        std::fs::write(dir.join("wlk.f32"), (0..n * n).flat_map(|k| ground((k / n) as f32 * 0.625).to_le_bytes()).collect::<Vec<u8>>())
            .unwrap();
        let mut header = serde_json::json!({
            "name": "wlk", "tiles": 4, "spacing": 0.625, "width": n, "height": n, "data": "wlk.f32",
            "water": [{ "i": 32, "j": 48, "level": 2.5 }],
            "falls": [{ "height": 0, "lip": [[10.0, 12.5], [30.0, 12.5]], "sound": false }],
        });
        // (the editor's Swamp preset, as copyPreset saves it with no sky pack installed, but for its water)
        let sky = |ambient: &str, diffuse: &str, fog: &str| serde_json::json!({ "ambient": ambient, "diffuse": diffuse, "fog": fog, "fogAmount": 10, "shadows": true });
        header["atmosphere"] = serde_json::json!({
            "preset": "swamp", "time": "cycle", "fogClip": 150, "skyRow": 2,
            "sun": sky("#4e3127", "#b4c594", "#6b844a"), "moon": sky("#302821", "#425238", "#183117"),
        });
        if let Some(w) = water {
            header["atmosphere"]["water"] = w;
        }
        let area = dir.join("wlk.json");
        std::fs::write(&area, header.to_string()).unwrap();
        let game = std::env::var_os("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
        let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
            .args(["export", area.to_str().unwrap()])
            .env("NWN_ROOT", game)
            .env("NWN_HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("xdg"))
            .env("HOME", &self.root)
            .env("LS_MINIMAP", "terrain")
            .env_remove("LANDSCAPER_MODULE_REPO")
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "landscaper export failed:\n{text}");
        let read = |name: &str| {
            let bytes = std::fs::read(self.root.join("home/hak").join(name)).unwrap();
            let erf = mg_erf::Erf::read(&bytes).unwrap();
            erf.entries.iter().map(|e| (e.filename().to_ascii_lowercase(), erf.data(e).unwrap().into_owned())).collect()
        };
        (read("wlk.hak"), read("ls_textures.hak"))
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// The tile models' trimesh nodes whose names end in `suffix`, as text.
fn nodes(hak: &BTreeMap<String, Vec<u8>>, suffix: &str) -> Vec<String> {
    hak.iter()
        .filter(|(k, _)| Path::new(k).extension().is_some_and(|e| e == "mdl"))
        .flat_map(|(_, v)| {
            let text = mg_mdl::decompile(v).unwrap();
            text.split("node trimesh ")
                .skip(1)
                .filter(|n| n.lines().next().is_some_and(|l| l.trim().ends_with(suffix)))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A node's `key` values.
fn values(node: &str, key: &str) -> Vec<f32> {
    let line = node.lines().map(str::trim).find(|l| l.starts_with(&format!("{key} "))).unwrap_or_else(|| panic!("no {key}:\n{node}"));
    line.split_whitespace().skip(1).map(|v| v.parse().unwrap()).collect()
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test water_looks -- --ignored"]
fn each_dark_look_exports_its_own_water_texture_and_its_falls_take_its_colour() {
    // (WATER_LOOKS in nwn-landscaper-web js/atmosphere.js, as copyPreset saves them; the falls' colours are water.rs
    // `fall_tint` half way to white, falls.rs `props`)
    let looks = [
        (None, "ttr01_water01", [0.90, 0.94, 0.96]),
        (Some(serde_json::json!({ "texture": "trm02_water01", "tint": "#a09880" })), "ls_wmurky", [0.675, 0.695, 0.708]),
        (Some(serde_json::json!({ "texture": "tds01_water01", "tint": "#948c70" })), "ls_wstagnant", [0.640, 0.673, 0.650]),
        (Some(serde_json::json!({ "texture": "ttf01_water01" })), "ls_wdark", [0.618, 0.635, 0.664]),
    ];
    for (water, texture, fall) in looks {
        let run = Run::new(texture);
        let (area, shared) = run.export(water);
        let surface = nodes(&area, "_wat");
        assert!(!surface.is_empty(), "{texture}: no water in the tiles");
        for n in &surface {
            assert!(n.lines().any(|l| l.trim() == format!("bitmap {texture}")), "{texture}:\n{n}");
        }
        let curtain = nodes(&area, "_fall");
        assert!(!curtain.is_empty(), "{texture}: no fall in the tiles");
        for n in &curtain {
            let d = values(n, "diffuse");
            assert!(d.iter().zip(fall).all(|(a, b)| (a - b).abs() < 0.002), "{texture}: the fall's colour is {d:?}, not {fall:?}");
        }
        if texture.starts_with("ls_") {
            assert!(shared.contains_key(&format!("{texture}.tga")), "{texture}: not in the shared hak");
            let txi = String::from_utf8(shared[&format!("{texture}.txi")].clone()).unwrap();
            // (the stock water's every setting: without speed 20 its ripples crawl at 1)
            for line in ["bumpyshinytexture ttr01__env", "proceduretype arturo", "distortionamplitude 6", "speed 20", "downsamplemax 0"] {
                assert!(txi.lines().any(|l| l == line), "{texture}.txi has no '{line}':\n{txi}");
            }
        }
    }
}
