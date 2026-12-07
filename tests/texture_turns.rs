// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Turned textures exported against a real game install: an area painted with a library texture turned and mirrored draws
//! each turn with its own copy in the shared hak, the library's picture turned, and a second area painting a turn the first
//! did shares its copy. Ignored by default, because it needs the game's files:
//! `NWN_ROOT=<the game> cargo test --test texture_turns -- --ignored`. It works in scratch folders.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    root: PathBuf,
}

impl Run {
    fn new() -> Run {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("texture_turns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/hak", "home/modules", "xdg", "areas"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Run { root }
    }

    /// Flat area `name`, 3 by 3 tiles, painted in four bands from the south with `palette`'s entries. Exported: the area
    /// hak's and the shared hak's files, by name.
    fn export(&self, name: &str, palette: &[&str]) -> (BTreeMap<String, Vec<u8>>, BTreeMap<String, Vec<u8>>) {
        let n = 3 * 16 + 1;
        let dir = self.root.join("areas");
        std::fs::write(dir.join(format!("{name}.f32")), (0..n * n).flat_map(|_| 2.0f32.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        let band = |k: usize| ((k / n) * palette.len() / n) as u8;
        std::fs::write(dir.join(format!("{name}.materials")), (0..n * n).map(band).collect::<Vec<u8>>()).unwrap();
        let header = serde_json::json!({
            "name": name, "tiles": 3, "spacing": 0.625, "width": n, "height": n, "data": format!("{name}.f32"),
            "materials": format!("{name}.materials"), "palette": palette,
        });
        let area = dir.join(format!("{name}.json"));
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
        let read = |file: &str| {
            let bytes = std::fs::read(self.root.join("home/hak").join(file)).unwrap();
            let erf = mg_erf::Erf::read(&bytes).unwrap();
            erf.entries.iter().map(|e| (e.filename().to_ascii_lowercase(), erf.data(e).unwrap().into_owned())).collect()
        };
        (read(&format!("{name}.hak")), read("ls_textures.hak"))
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// The text of every material in `hak`.
fn materials(hak: &BTreeMap<String, Vec<u8>>) -> String {
    hak.iter()
        .filter(|(k, _)| Path::new(k).extension().is_some_and(|e| e == "mtr"))
        .map(|(_, v)| String::from_utf8_lossy(v).into_owned())
        .collect()
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test texture_turns -- --ignored"]
fn each_turn_is_its_own_copy_in_the_shared_hak_shared_by_the_areas_painting_it() {
    let run = Run::new();
    let (area, shared) = run.export("turna", &["dirt", "dirt~90", "dirt~270m", "grassMedium"]);
    let mtr = materials(&area);
    for name in ["ls_dirt", "ls1dirt", "ls7dirt"] {
        assert!(mtr.lines().any(|l| l.ends_with(&format!(" {name}"))), "the tiles draw no {name}:\n{mtr}");
        assert!(shared.contains_key(&format!("{name}.dds")), "the shared hak has no {name}");
    }
    assert!(!area.keys().any(|k| k.starts_with("ls1") || k.starts_with("ls7")), "a turned copy went into the area's own hak");
    // The copy is the library's picture turned: a clockwise quarter turn takes the picture's north to its east (rows from the
    // south), a mirror swaps west and east first.
    let decoded = |name: &str| mg_image::read(mg_core::ResType::DDS, &shared[&format!("{name}.dds")]).unwrap().to_rgba();
    let (plain, quarter, mirrored) = (decoded("ls_dirt"), decoded("ls1dirt"), decoded("ls7dirt"));
    let w = plain.width as usize;
    assert_eq!((quarter.width, quarter.height, mirrored.width), (plain.width, plain.height, plain.width));
    let off = |img: &mg_image::Rgba, from: &dyn Fn(usize, usize) -> (usize, usize)| {
        let mut sum = 0u64;
        for y in 0..w {
            for x in 0..w {
                let (sx, sy) = from(x, y);
                for c in 0..3 {
                    sum += u64::from(img.data[(y * w + x) * 4 + c].abs_diff(plain.data[(sy * w + sx) * 4 + c]));
                }
            }
        }
        sum as f64 / (w * w * 3) as f64
    };
    // (turn 1: from (w-1-y, x); turn 7, mirrored then a quarter turn anticlockwise: from (w-1-y, w-1-x))
    let (q, m) = (off(&quarter, &|x, y| (w - 1 - y, x)), off(&mirrored, &|x, y| (w - 1 - y, w - 1 - x)));
    let unturned = off(&quarter, &|x, y| (x, y));
    assert!(q < 4.0 && m < 4.0 && unturned > 3.0 * q.max(m), "off by {q:.2} and {m:.2}, unturned {unturned:.2}");
    assert_ne!(shared["ls1dirt.dds"], shared["ls_dirt.dds"]);
    // A second area painting one of those turns and a new one: the shared hak keeps the first's and adds the new one, once.
    let (_, shared) = run.export("turnb", &["dirt~90", "dirt~m"]);
    for name in ["ls_dirt", "ls1dirt", "ls7dirt", "ls4dirt"] {
        assert!(shared.contains_key(&format!("{name}.dds")), "the shared hak has no {name}");
    }
    let turns = std::fs::read_to_string(run.root.join("xdg/landscaper/ls_textures.turns")).unwrap();
    assert_eq!(turns, "dirt~270m\ndirt~90\ndirt~m\n");
    // An area painted before turns: nothing turned, and the shared hak isn't built again for it.
    let stamp = std::fs::read(run.root.join("xdg/landscaper/ls_textures.stamp")).unwrap();
    let (area, _) = run.export("turnc", &["dirt", "grassMedium"]);
    assert!(!materials(&area).lines().any(|l| l.contains(" ls1") || l.contains(" ls4") || l.contains(" ls7")));
    assert_eq!(std::fs::read(run.root.join("xdg/landscaper/ls_textures.stamp")).unwrap(), stamp);
}
