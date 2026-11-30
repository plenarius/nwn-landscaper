// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A bridge exported against a real game install: the tiles where its deck is over the canyon floor are stacked for NWNX
//! WalkLayers, each with a layer tile for the floor and one for the deck in the tileset, and the hak's configuration names them
//! with a height between the layers. The tiles where it rests on the rims are plain tiles with the deck in their walkmesh. Ignored by default, because it needs the game's files: run it with
//! `NWN_ROOT=<the game> cargo test --test walklayers -- --ignored`. It works in scratch folders and never touches the real ones.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const NONWALK: u32 = 7;

struct Run {
    root: PathBuf,
}

impl Run {
    fn new() -> Run {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("walklayers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/hak", "home/modules", "xdg", "areas"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Run { root }
    }

    fn landscaper(&self, args: &[&str]) -> String {
        let game = std::env::var_os("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
        let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
            .args(args)
            .env("NWN_ROOT", game)
            .env("NWN_HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("xdg"))
            .env("HOME", &self.root)
            .env("LS_MINIMAP", "terrain")
            .env_remove("LANDSCAPER_MODULE_REPO")
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "landscaper {args:?} failed:\n{text}");
        text
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

type Wok = (Vec<[f32; 3]>, Vec<([usize; 3], u32)>);

fn wok(text: &str) -> Wok {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let count = |key: &str| {
        let at = lines.iter().position(|l| l.starts_with(key)).unwrap_or_else(|| panic!("no {key} in the walkmesh"));
        (at, lines[at][key.len()..].trim().parse::<usize>().unwrap())
    };
    let (v, nv) = count("verts ");
    let verts = lines[v + 1..=v + nv]
        .iter()
        .map(|l| {
            let n: Vec<f32> = l.split_whitespace().map(|x| x.parse().unwrap()).collect();
            [n[0], n[1], n[2]]
        })
        .collect();
    let (f, nf) = count("faces ");
    let faces = lines[f + 1..=f + nf]
        .iter()
        .map(|l| {
            let n: Vec<u32> = l.split_whitespace().map(|x| x.parse().unwrap()).collect();
            ([n[0] as usize, n[1] as usize, n[2] as usize], n[7])
        })
        .collect();
    (verts, faces)
}

/// The heights of the walkable faces over tile point (x, y) (tile-centred).
fn walkable_at((verts, faces): &Wok, x: f32, y: f32) -> Vec<f32> {
    faces
        .iter()
        .filter(|(_, m)| *m != NONWALK)
        .filter_map(|(f, _)| {
            let [a, b, c] = f.map(|v| verts[v]);
            let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
            let l1 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / d;
            let l2 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / d;
            let l3 = 1.0 - l1 - l2;
            (l1 >= -1e-4 && l2 >= -1e-4 && l3 >= -1e-4).then(|| l1 * a[2] + l2 * b[2] + l3 * c[2])
        })
        .collect()
}

/// The walkable faces joined (by shared edges) to the walkable face over (x, y), as their vertices' (x, y).
fn region((verts, faces): &Wok, x: f32, y: f32) -> Vec<[f32; 2]> {
    let key =
        |v: usize| [(verts[v][0] * 1000.0).round() as i32, (verts[v][1] * 1000.0).round() as i32, (verts[v][2] * 100.0).round() as i32];
    let walk: Vec<usize> = (0..faces.len()).filter(|&k| faces[k].1 != NONWALK).collect();
    let mut by_edge: HashMap<([i32; 3], [i32; 3]), Vec<usize>> = HashMap::new();
    for &k in &walk {
        let f = faces[k].0;
        for e in 0..3 {
            let (a, b) = (key(f[e]), key(f[(e + 1) % 3]));
            by_edge.entry(if a < b { (a, b) } else { (b, a) }).or_default().push(k);
        }
    }
    let inside = |k: usize| !walkable_at(&(verts.clone(), vec![faces[k]]), x, y).is_empty();
    let start = *walk.iter().find(|&&k| inside(k)).expect("a walkable face there");
    let (mut seen, mut todo) = (HashSet::from([start]), vec![start]);
    while let Some(k) = todo.pop() {
        let f = faces[k].0;
        for e in 0..3 {
            let (a, b) = (key(f[e]), key(f[(e + 1) % 3]));
            for &n in &by_edge[&if a < b { (a, b) } else { (b, a) }] {
                if seen.insert(n) {
                    todo.push(n);
                }
            }
        }
    }
    seen.iter().flat_map(|&k| faces[k].0.map(|v| [verts[v][0], verts[v][1]])).collect()
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test walklayers -- --ignored"]
fn a_bridges_tiles_are_stacked_with_a_layer_tile_each_for_the_floor_and_the_deck() {
    let run = Run::new();
    // 6 by 6 tiles: a canyon 8 m deep from x = 20 to 40 m (walls 2 m wide), a bridge across it at y = 25 m, and a ramp from the
    // canyon floor up to the west rim north of it.
    let tiles = 6;
    let n = tiles * 16 + 1;
    let h = |x: f32, y: f32| {
        let d = if (20.0..=40.0).contains(&x) {
            0.0
        } else if x < 20.0 {
            20.0 - x
        } else {
            x - 40.0
        };
        let z = (d * 4.0f32).min(8.0);
        if (12.0..=28.0).contains(&x) && y >= 34.0 { (8.0 * (54.0 - y) / 20.0).max(0.0) } else { z }
    };
    let dir = run.root.join("areas");
    let data: Vec<u8> = (0..n * n).flat_map(|k| h((k % n) as f32 * 0.625, (k / n) as f32 * 0.625).to_le_bytes()).collect();
    std::fs::write(dir.join("wlc.f32"), data).unwrap();
    let header = serde_json::json!({
        "name": "wlc", "tiles": tiles, "spacing": 0.625, "width": n, "height": n, "data": "wlc.f32",
        "bridges": [{ "from": [16, 25], "to": [44, 25], "width": 4 }],
    });
    let area = dir.join("wlc.json");
    std::fs::write(&area, header.to_string()).unwrap();
    run.landscaper(&["export", area.to_str().unwrap()]);

    let hak = std::fs::read(run.root.join("home/hak/wlc.hak")).unwrap();
    let erf = mg_erf::Erf::read(&hak).unwrap();
    let file = |name: &str| -> String {
        let e = erf.entries.iter().find(|e| e.filename().eq_ignore_ascii_case(name)).unwrap_or_else(|| panic!("no {name} in the hak"));
        String::from_utf8(erf.data(e).unwrap().into_owned()).unwrap()
    };
    // The configuration: the two tiles the deck crosses over the canyon floor, each a floor tile below the split and a deck tile
    // above it.
    let txt = erf.entries.iter().find(|e| e.filename().to_ascii_lowercase().ends_with(".jui")).expect("the WalkLayers configuration");
    let config: serde_json::Value = serde_json::from_slice(&erf.data(txt).unwrap()).unwrap();
    let stacked: Vec<(u64, u64)> =
        config["tiles"].as_array().unwrap().iter().map(|t| (t["x"].as_u64().unwrap(), t["y"].as_u64().unwrap())).collect();
    assert_eq!(stacked, [(2, 2), (3, 2)], "{config}");
    let set = file("wlc.set");
    assert!(set.contains("[TILES]\r\nCount=40\r\n"), "36 tiles and 4 layer tiles");
    for (k, t) in config["tiles"].as_array().unwrap().iter().enumerate() {
        let (x, y) = (t["x"].as_u64().unwrap(), t["y"].as_u64().unwrap());
        let layers = t["layers"].as_array().unwrap();
        let (floor_id, deck_id) = (layers[0]["tile"].as_u64().unwrap(), layers[1]["tile"].as_u64().unwrap());
        assert_eq!((floor_id, deck_id), (36 + 2 * k as u64, 37 + 2 * k as u64));
        let split = layers[0]["max"].as_f64().unwrap() as f32;
        assert_eq!(layers[1]["min"].as_f64().unwrap() as f32, split);
        let name = format!("wlc_{x:02}{y:02}");
        assert!(
            set.contains(&format!("[TILE{floor_id}]\r\nModel={name}f\r\n"))
                && set.contains(&format!("[TILE{deck_id}]\r\nModel={name}d\r\n"))
        );
        let (floor, deck, placed) =
            (wok(&file(&format!("{name}f.wok"))), wok(&file(&format!("{name}d.wok"))), wok(&file(&format!("{name}.wok"))));
        // Over the canyon floor (the middle of the deck, 25 m north): the floor below the split, the deck above it, both placed.
        let (f, d) = (walkable_at(&floor, 0.0, 0.0), walkable_at(&deck, 0.0, 0.0));
        assert!(f.len() == 1 && f[0] < split && d.len() == 1 && d[0] > split, "tile {x}: floor {f:?}, deck {d:?}, split {split}");
        assert!((d[0] - f[0] - 8.0).abs() < 0.3, "the deck 8 m over the floor: {f:?} {d:?}");
        assert_eq!(walkable_at(&placed, 0.0, 0.0).len(), 2, "the placed tile has both");
        // The deck runs on, one walkable piece, across the tile's west and east edges; not past its sides: under 3 m from the
        // middle (4 m wide, its edge samples not walkable).
        let piece = region(&deck, 0.0, 0.0);
        assert!(piece.iter().any(|p| p[0] <= -4.99) && piece.iter().any(|p| p[0] >= 4.99), "tile {x}: the deck reaches both edges");
        assert!(piece.iter().all(|p| p[1].abs() <= 2.0), "tile {x}: the deck stays inside its width");
    }
    // The rim tiles the deck rests on: plain tiles, no layer tiles; the deck in their walkmesh, walkable and wood (surfacemat.2da
    // row 5) from the rim to the edge it crosses into the stacked tile.
    for (x, inner) in [(1, 4.99f32), (4, -4.99)] {
        let name = format!("wlc_{x:02}02");
        assert!(!erf.entries.iter().any(|e| e.filename().eq_ignore_ascii_case(&format!("{name}d.wok"))), "{name}: not stacked");
        let placed = wok(&file(&format!("{name}.wok")));
        let piece = region(&placed, inner.signum() * 4.5, 0.0);
        assert!(piece.iter().any(|p| p[0] * inner.signum() >= 4.99), "{name}: the deck reaches the canyon side");
        let (verts, faces) = &placed;
        let wood = faces.iter().any(|(f, m)| *m == 5 && f.iter().all(|&v| verts[v][1].abs() <= 2.0 && verts[v][0] * inner > 0.0));
        assert!(wood, "{name}: the deck is wood");
    }
}
