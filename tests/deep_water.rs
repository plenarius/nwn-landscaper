// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Walkable deep water exported against a real game install: closed (the default, or said), the export is the same to the byte;
//! walkable, the deep water keeps the deep-water surface but is walked ground in the walkmesh, its tiles' path nodes cross it, the
//! path check routes across it where the game's surfacemat.2da walks its row (and says so where it doesn't), and nothing but the walkmeshes, tile models and tileset changes. At swim depth, the walkmesh
//! over it lies [`SWIM_DEPTH`] under the surface, on the bed where that is higher, with no step between. Ignored by default, because
//! it needs the game's files: `NWN_ROOT=<the game> cargo test --test deep_water -- --ignored`. It works in scratch folders.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// surfacemat.2da: deep water, and wading water.
const DEEP_WATER: u32 = 17;
const WATER: u32 = 6;
/// The channel's water level, and how far under it a swimmer walks (the engine's `heightmap::SWIM_DEPTH`).
const LEVEL: f32 = 2.5;
const SWIM_DEPTH: f32 = 0.9;
/// The channel's bed at area x.
fn bed(x: f32) -> f32 {
    let d = (x - 20.0).abs();
    if d <= 5.0 { 0.5 } else { (0.5 + (d - 5.0) * 0.5).min(3.0) }
}

struct Run {
    root: PathBuf,
}

impl Run {
    fn new(tag: &str) -> Run {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("deep_water-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/hak", "home/modules", "xdg", "areas"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Run { root }
    }

    fn landscaper(&self, args: &[&str], env: &[(&str, &Path)]) -> String {
        let game = std::env::var_os("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
        let mut c = Command::new(env!("CARGO_BIN_EXE_landscaper"));
        c.args(args)
            .env("NWN_ROOT", game)
            .env("NWN_HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("xdg"))
            .env("HOME", &self.root)
            .env("LS_MINIMAP", "terrain")
            .env_remove("LANDSCAPER_MODULE_REPO")
            .env_remove("LS_WALK_DEEP_WATER");
        for (k, v) in env {
            c.env(k, v);
        }
        let out = c.output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "landscaper {args:?} failed:\n{text}");
        text
    }

    /// Area `dwl`, 4 by 4 tiles: ground at 3 m cut north to south by a channel, its floor at 0.5 m from x = 15 to 25 m, its
    /// banks sloping up to 3 m at x = 10 and 30 m, under water at 2.5 m (deeper than wading from x = 12 to 28 m); `export` its
    /// export settings. Its file.
    fn area(&self, export: Option<serde_json::Value>) -> PathBuf {
        let n = 4 * 16 + 1;
        let h = bed;
        let dir = self.root.join("areas");
        std::fs::write(dir.join("dwl.f32"), (0..n * n).flat_map(|k| h((k % n) as f32 * 0.625).to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        let mut header = serde_json::json!({
            "name": "dwl", "tiles": 4, "spacing": 0.625, "width": n, "height": n, "data": "dwl.f32",
            "water": [{ "i": 32, "j": 32, "level": LEVEL }],
        });
        if let Some(e) = export {
            header["export"] = e;
        }
        let area = dir.join("dwl.json");
        std::fs::write(&area, header.to_string()).unwrap();
        area
    }

    /// Exports `area`: the hak's files and the module, by name.
    fn export(&self, area: &Path) -> BTreeMap<String, Vec<u8>> {
        self.landscaper(&["export", area.to_str().unwrap()], &[]);
        let hak = std::fs::read(self.root.join("home/hak/dwl.hak")).unwrap();
        let erf = mg_erf::Erf::read(&hak).unwrap();
        let mut files: BTreeMap<String, Vec<u8>> =
            erf.entries.iter().map(|e| (e.filename().to_ascii_lowercase(), erf.data(e).unwrap().into_owned())).collect();
        files.insert("module".into(), std::fs::read(self.root.join("home/modules/dwl.mod")).unwrap());
        files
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

fn wok(text: &[u8]) -> Wok {
    let text = String::from_utf8_lossy(text);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let count = |key: &str| {
        let at = lines.iter().position(|l| l.starts_with(key)).unwrap_or_else(|| panic!("no {key} in the walkmesh"));
        (at, lines[at][key.len()..].trim().parse::<usize>().unwrap())
    };
    let (v, nv) = count("verts ");
    let verts = lines[v + 1..=v + nv]
        .iter()
        .map(|l| l.split_whitespace().map(|x| x.parse().unwrap()).collect::<Vec<f32>>())
        .map(|n| [n[0], n[1], n[2]]);
    let (f, nf) = count("faces ");
    let faces = lines[f + 1..=f + nf].iter().map(|l| l.split_whitespace().map(|x| x.parse().unwrap()).collect::<Vec<u32>>());
    (verts.collect(), faces.map(|n| ([n[0] as usize, n[1] as usize, n[2] as usize], n[7])).collect())
}

/// The surfaces of the faces whose middle is within the tile's x range `xs` (tile-centred).
fn surfaces((verts, faces): &Wok, xs: std::ops::Range<f32>) -> Vec<u32> {
    faces.iter().filter(|(f, _)| xs.contains(&(f.iter().map(|&v| verts[v][0]).sum::<f32>() / 3.0))).map(|(_, m)| *m).collect()
}

/// Tile `id`'s path node and orientation in the .set.
fn set_node(set: &[u8], id: u64) -> String {
    let set = String::from_utf8_lossy(set);
    let entry = set.split(&format!("[TILE{id}]\r\n")).nth(1).unwrap_or_else(|| panic!("no TILE{id}"));
    let field = |k: &str| entry.lines().find_map(|l| l.strip_prefix(k)).unwrap_or_else(|| panic!("TILE{id}: no {k}")).to_string();
    format!("{}{}", field("PathNode="), field("Orientation="))
}

/// `landscaper sim` from the west bank to the east one over area `area`: where the route ends.
fn crossing(run: &Run, area: &Path) -> (f32, f32) {
    let said = run.landscaper(&["sim", "5", "20", "35", "20"], &[("LS_HEIGHTMAP", area)]);
    let end = said.lines().find_map(|l| l.strip_prefix("end: (")).unwrap_or_else(|| panic!("no end in: {said}"));
    let (x, rest) = end.split_once(',').unwrap();
    (x.parse().unwrap(), rest.split(')').next().unwrap().parse().unwrap())
}

/// `landscaper check` of area `area`: its warnings of ground on a surface row the game doesn't walk.
fn unwalked(run: &Run, area: &Path) -> Vec<serde_json::Value> {
    let said = run.landscaper(&["check", "--json", area.to_str().unwrap()], &[]);
    let json = &said[said.find("\n{").map_or(0, |i| i + 1)..];
    let report: serde_json::Value = serde_json::Deserializer::from_str(json).into_iter().next().unwrap().unwrap();
    report["warnings"].as_array().unwrap().iter().filter(|w| w["kind"] == "unwalked_surface").cloned().collect()
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test deep_water -- --ignored"]
fn walkable_deep_water_keeps_its_surface_and_closed_changes_nothing() {
    let (plain, said, walked) = (Run::new("plain"), Run::new("blocked"), Run::new("walkable"));
    let (plain_area, said_area, walked_area) = (
        plain.area(None),
        said.area(Some(serde_json::json!({ "deep_water": "blocked" }))),
        walked.area(Some(serde_json::json!({ "deep_water": "walkable" }))),
    );
    let (a, b, c) = (plain.export(&plain_area), said.export(&said_area), walked.export(&walked_area));
    // Closed, said or not: the same export, to the byte.
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (k, v) in &a {
        assert!(b[k] == *v, "{k} differs with deep water closed");
    }
    // Walkable: the same files, the pictures and the water the same; only walkmeshes, tile models, the tileset and the module
    // (its area's tiles) may change.
    assert_eq!(a.keys().collect::<Vec<_>>(), c.keys().collect::<Vec<_>>());
    for (k, v) in &a {
        let ext = Path::new(k).extension().and_then(|e| e.to_str()).unwrap_or("");
        let may = matches!(ext, "wok" | "mdl" | "set") || k == "module";
        assert!(may || c[k] == *v, "{k} changed with deep water walkable");
    }
    // Tile (1, 1), x 10 to 20 m: the channel's floor (tile x 2 to 5) is deep water both ways; the walkmesh face surfaces
    // don't say what the Landscaper walks, the tileset's path nodes do.
    for files in [&a, &c] {
        let floor = surfaces(&wok(&files["dwl_0101.wok"]), 2.5..5.0);
        assert!(!floor.is_empty() && floor.iter().all(|m| *m == DEEP_WATER), "{floor:?}");
    }
    let set = |f: &BTreeMap<String, Vec<u8>>| set_node(&f["dwl.set"], 5);
    assert_ne!(set(&a), set(&c), "the channel's tile has the same path node walkable as closed");
    // The path check: closed, a route from bank to bank stops at the water. Walkable on row 17, which the game's own
    // surfacemat.2da doesn't walk, it stops too, as in the game, and the check says why; on a row the game walks, it crosses.
    let (closed_end, walked_end) = (crossing(&plain, &plain_area), crossing(&walked, &walked_area));
    assert!(closed_end.0 < 15.0, "closed: the route ended at {closed_end:?}");
    assert!(walked_end.0 < 15.0, "walkable on row 17: the route ended at {walked_end:?}");
    let said = unwalked(&walked, &walked_area);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["surface"], DEEP_WATER);
    assert!((12.0..28.0).contains(&said[0]["at"][0].as_f64().unwrap()), "{said:?}");
    // (the stock table's water row the game walks is offered as the fix)
    assert_eq!(said[0]["suggest"], WATER, "{said:?}");
    assert!(unwalked(&plain, &plain_area).is_empty());
    let wading = Run::new("wading");
    let wading_area = wading.area(Some(serde_json::json!({ "deep_water": "walkable", "deep_water_surface": WATER })));
    let end = crossing(&wading, &wading_area);
    assert!((end.0 - 35.0).abs() < 1.5 && (end.1 - 20.0).abs() < 1.5, "walkable on row 6: the route ended at {end:?}");
    assert!(unwalked(&wading, &wading_area).is_empty());
    // A surface row of the area's own: the walked faces take it, and nothing else changes (the path nodes neither).
    let row = Run::new("row");
    let row_area = row.area(Some(serde_json::json!({ "deep_water": "walkable", "deep_water_surface": 24 })));
    let e = row.export(&row_area);
    for (k, v) in &c {
        let ext = Path::new(k).extension().and_then(|e| e.to_str()).unwrap_or("");
        assert!(matches!(ext, "wok" | "mdl") || k == "module" || e[k] == *v, "{k} changed with surface row 24");
    }
    let floor = surfaces(&wok(&e["dwl_0101.wok"]), 2.5..5.0);
    assert!(!floor.is_empty() && floor.iter().all(|m| *m == 24), "{floor:?}");
    drop((plain, said, walked, row));

    // Swim depth: the same files as walkable may change, and the same surfaces over the channel.
    let swim = Run::new("swim");
    let swim_area = swim.area(Some(serde_json::json!({ "deep_water": "swim" })));
    let d = swim.export(&swim_area);
    assert_eq!(a.keys().collect::<Vec<_>>(), d.keys().collect::<Vec<_>>());
    for (k, v) in &a {
        let ext = Path::new(k).extension().and_then(|e| e.to_str()).unwrap_or("");
        assert!(matches!(ext, "wok" | "mdl" | "set") || k == "module" || d[k] == *v, "{k} changed at swim depth");
    }
    // Tile (1, 1)'s walkmesh: every walkable vertex at the swim surface, the per-sample max of the bed and the water's level less
    // SWIM_DEPTH, bilinear between samples (0.625 m): on the bed up the bank, at the swim depth over the channel's middle.
    let (verts, faces) = wok(&d["dwl_0101.wok"]);
    let surface = |x: f32| {
        let s = |k: f32| bed(k * 0.625).max(if bed(k * 0.625) < LEVEL { LEVEL - SWIM_DEPTH } else { f32::MIN });
        let (k, t) = ((x / 0.625).floor(), (x / 0.625).fract());
        s(k) + (s(k + 1.0) - s(k)) * t
    };
    let walked_verts: Vec<[f32; 3]> = faces.iter().filter(|(_, m)| *m != 7).flat_map(|(f, _)| f.map(|v| verts[v])).collect();
    // (heights are over the tile's base: the dry bank's edge, x = 10 m, gives it)
    let edge = walked_verts.iter().find(|v| (v[0] + 5.0).abs() < 1e-3).expect("a walkable vertex on the bank's edge");
    let base = bed(10.0) - edge[2];
    for v in &walked_verts {
        let x = v[0] + 15.0;
        assert!((v[2] + base - surface(x)).abs() < 0.02, "at x = {x}: {} where the swim surface is {}", v[2] + base, surface(x));
    }
    assert!(walked_verts.iter().any(|v| v[0] + 15.0 > 16.0 && (v[2] + base - (LEVEL - SWIM_DEPTH)).abs() < 0.01), "none at swim depth");
    let floor = surfaces(&(verts.clone(), faces.clone()), 2.5..5.0);
    assert!(!floor.is_empty() && floor.iter().all(|m| *m == DEEP_WATER), "{floor:?}");
    // Only faces at swim depth take it: those whose highest corner is 0.8 m or more under the water. The strip up to the shore,
    // over deep water but shallower than that, keeps the wading surface.
    let (mut deep, mut strip) = (0, 0);
    for (f, m) in faces.iter().filter(|(_, m)| *m != 7) {
        let c = f.map(|v| verts[v]);
        let x = c.iter().map(|v| v[0]).sum::<f32>() / 3.0 + 15.0;
        if x < 12.2 {
            continue; // (the bed shallower than 0.5 m: wading water either way)
        }
        let under = LEVEL - (c.iter().map(|v| v[2]).fold(f32::MIN, f32::max) + base);
        let want = if under >= SWIM_DEPTH - 0.1 - 1e-3 { DEEP_WATER } else { WATER };
        assert_eq!(*m, want, "face at x = {x}, its highest corner {under} m under the water");
        if want == DEEP_WATER { deep += 1 } else { strip += 1 }
    }
    assert!(deep > 0 && strip > 0, "{deep} faces at swim depth, {strip} in the strip");
    // The path check doesn't cross it on row 17, which the game doesn't walk; on a row the game walks, it does.
    let end = crossing(&swim, &swim_area);
    assert!(end.0 < 15.0, "swim on row 17: the route ended at {end:?}");
    assert_eq!(unwalked(&swim, &swim_area).len(), 1);
    let swum = Run::new("swum");
    let swum_area = swum.area(Some(serde_json::json!({ "deep_water": "swim", "deep_water_surface": WATER })));
    let end = crossing(&swum, &swum_area);
    assert!((end.0 - 35.0).abs() < 1.5 && (end.1 - 20.0).abs() < 1.5, "swim on row 6: the route ended at {end:?}");
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test deep_water -- --ignored"]
fn the_short_swimmers_row_marks_the_band_of_bed_depths_between_wading_and_deep() {
    // Without a row, the band is off: its depths alone change nothing.
    let (off, depths) = (Run::new("short-off"), Run::new("short-depths"));
    let (off_area, depths_area) = (
        off.area(Some(serde_json::json!({ "deep_water": "swim", "deep_water_surface": 24 }))),
        depths.area(Some(serde_json::json!({ "deep_water": "swim", "deep_water_surface": 24, "short_swim_depths": [0.6, 1.2] }))),
    );
    let (a, b) = (off.export(&off_area), depths.export(&depths_area));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (k, v) in &a {
        assert!(b[k] == *v, "{k} differs with the short swimmers' depths but no row");
    }
    drop((off, depths));
    // With row 25: tile (1, 1)'s walked water faces go by the bed under them, its shallowest corner: under 0.6 m wading (6),
    // 0.6 to 1.2 m row 25 (x 12.2 to 13.4 m), deeper row 24; and only the surfaces change, the walkmesh's heights don't.
    let short = Run::new("short");
    let area = short.area(Some(serde_json::json!({ "deep_water": "swim", "deep_water_surface": 24, "deep_water_short_surface": 25 })));
    let s = short.export(&area);
    let (verts, faces) = wok(&s["dwl_0101.wok"]);
    // (simplified by surface, its faces differ from the export without the band, but each vertex still lies on the swim surface)
    let surface = |x: f32| {
        let s = |k: f32| bed(k * 0.625).max(if bed(k * 0.625) < LEVEL { LEVEL - SWIM_DEPTH } else { f32::MIN });
        let (k, t) = ((x / 0.625).floor(), (x / 0.625).fract());
        s(k) + (s(k + 1.0) - s(k)) * t
    };
    let edge = verts.iter().find(|v| (v[0] + 5.0).abs() < 1e-3).expect("a vertex on the bank's edge");
    let base = bed(10.0) - edge[2];
    for v in faces.iter().filter(|(_, m)| *m != 7).flat_map(|(f, _)| f.map(|k| verts[k])) {
        let x = v[0] + 15.0;
        assert!((v[2] + base - surface(x)).abs() < 0.02, "at x = {x}: {} where the swim surface is {}", v[2] + base, surface(x));
    }
    let mut counts = [0; 3];
    for (f, m) in &faces {
        if *m == 7 {
            continue;
        }
        let xs = f.map(|v| verts[v][0] + 15.0);
        let x = xs.iter().sum::<f32>() / 3.0;
        if x < 12.0 {
            continue; // (the bank)
        }
        // (the bed rises westward, so a face's shallowest corner is its westmost)
        let depth = LEVEL - bed(xs.iter().copied().fold(f32::MAX, f32::min).max(10.0));
        let want = if depth < 0.6 - 1e-3 {
            WATER
        } else if depth < 1.2 - 1e-3 {
            25
        } else {
            24
        };
        assert_eq!(*m, want, "face at x = {x}, its shallowest bed {depth} m under the water");
        counts[[WATER, 25, 24].iter().position(|r| *r == want).unwrap()] += 1;
    }
    assert!(counts.iter().all(|n| *n > 0), "{counts:?} wading, short, deep");
    // The path check: row 25 isn't walked in the game's own surfacemat.2da, so it says so for each band (one each bank).
    let said = unwalked(&short, &area);
    let bands: Vec<_> = said.iter().filter(|w| w["surface"] == 25).collect();
    assert_eq!(bands.len(), 2, "{said:?}");
    assert!(bands.iter().all(|w| w["short"] == true && w["why"].as_str().unwrap().contains("short creatures")), "{bands:?}");
}
