// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Walkable deep water exported against a real game install: closed (the default, or said), the export is the same to the byte;
//! walkable, the deep water keeps the deep-water surface but is walked ground in the walkmesh, its tiles' path nodes cross it, the
//! path check routes across it where the game's surfacemat.2da walks its row (and says so where it doesn't), and nothing but the walkmeshes, tile models and tileset changes. At swim depth, the walkmesh
//! over it lies [`SWIM_DEPTH`] under the surface, on the bed where that is higher, with no step between; on a diving floor it goes down from there with no hole. Ignored by default, because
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
        let out = self.output(args, env);
        format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
    }

    /// [`Self::landscaper`]'s run, its output and log apart.
    fn output(&self, args: &[&str], env: &[(&str, &Path)]) -> std::process::Output {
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
        assert!(out.status.success(), "landscaper {args:?} failed:\n{}", String::from_utf8_lossy(&out.stderr));
        out
    }

    /// Area `dwl`, 4 by 4 tiles: ground at 3 m cut north to south by a channel, its floor at 0.5 m from x = 15 to 25 m, its
    /// banks sloping up to 3 m at x = 10 and 30 m, under water at 2.5 m (deeper than wading from x = 12 to 28 m); `export` its
    /// export settings. Its file.
    fn area(&self, export: Option<serde_json::Value>) -> PathBuf {
        self.area_at(export, LEVEL)
    }

    /// [`Self::area`] with its water at `level`.
    fn area_at(&self, export: Option<serde_json::Value>, level: f32) -> PathBuf {
        let n = 4 * 16 + 1;
        let h = bed;
        let dir = self.root.join("areas");
        std::fs::write(dir.join("dwl.f32"), (0..n * n).flat_map(|k| h((k % n) as f32 * 0.625).to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        let mut header = serde_json::json!({
            "name": "dwl", "tiles": 4, "spacing": 0.625, "width": n, "height": n, "data": "dwl.f32",
            "water": [{ "i": 32, "j": 32, "level": level }],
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
    let out = run.output(&["check", "--json", area.to_str().unwrap()], &[]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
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
    // 0.6 to 1.2 m row 25 (x 12.2 to 13.4 m), deeper row 24, but row 25 still where the walkmesh dips more than 1.0 m under.
    let short = Run::new("short");
    let area = short.area(Some(serde_json::json!({ "deep_water": "swim", "deep_water_surface": 24, "deep_water_short_surface": 25 })));
    // (and a variable of the builder's own, from Area settings)
    let mut header: serde_json::Value = serde_json::from_slice(&std::fs::read(&area).unwrap()).unwrap();
    header["settings"] = serde_json::json!({ "vars": [{ "name": "auto_explore", "type": "int", "value": 1 }] });
    std::fs::write(&area, header.to_string()).unwrap();
    let s = short.export(&area);
    let (verts, faces) = wok(&s["dwl_0101.wok"]);
    // The walkmesh follows the bed down to the band's 1.2 m, then rises back to swim depth by 1.8 m.
    let (base, _) = check_wade_surface(&(verts.clone(), faces.clone()), LEVEL, 1.2);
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
        let low = LEVEL - (f.iter().map(|&v| verts[v][2]).fold(f32::MAX, f32::min) + base);
        // (past the band, the slope back up to swim depth stays row 25: only faces at swim depth take row 24)
        // (simplifying may move a row's edge a little: 0.1 m of bed depth either way is taken)
        let want: &[u32] = if depth < 0.5 {
            &[WATER]
        } else if depth < 0.7 {
            &[WATER, 25]
        } else if depth < 1.1 || low > SWIM_DEPTH + 0.1 + 1e-3 {
            &[25]
        } else {
            &[25, 24]
        };
        assert!(want.contains(m), "face at x = {x}, its shallowest bed {depth} m under the water, its lowest walk {low}: row {m}");
        counts[[WATER, 25, 24].iter().position(|r| r == m).unwrap()] += 1;
    }
    assert!(counts.iter().all(|n| *n > 0), "{counts:?} wading, short, deep");
    // The path check: row 25 isn't walked in the game's own surfacemat.2da, so it says so for each band (one each bank).
    let said = unwalked(&short, &area);
    let bands: Vec<_> = said.iter().filter(|w| w["surface"] == 25).collect();
    assert_eq!(bands.len(), 2, "{said:?}");
    assert!(bands.iter().all(|w| w["short"] == true && w["why"].as_str().unwrap().contains("short creatures")), "{bands:?}");
    // The water's height goes into the area for a swim script, beside the builder's variable, in the GIT, where the game reads
    // an area's variables; without the row it doesn't.
    assert_eq!(water_z(&s), Some(LEVEL));
    let git = area_gff(&s, ".git");
    let explore = git.root.list("VarTable").unwrap().iter().find(|v| v.string("Name") == Some(b"auto_explore".as_slice()));
    assert_eq!(explore.and_then(|v| v.integer("Value")), Some(1));
    assert!(area_gff(&s, ".are").root.list("VarTable").is_none(), "nothing in the ARE's VarTable");
    assert_eq!(water_z(&a), None);
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test deep_water -- --ignored"]
fn a_wider_short_swimmers_band_walks_the_bed_to_its_deep_end_with_no_step() {
    // Water at 2.9 m: the bed from 0 m deep at x = 11.8 m to 2.4 m deep in the channel, deeper than the band and its slope back.
    let run = Run::new("wade");
    let area = run.area_at(
        Some(serde_json::json!({
            "deep_water": "swim", "deep_water_surface": 24, "deep_water_short_surface": 25, "short_swim_depths": [0.6, 1.35]
        })),
        2.9,
    );
    let e = run.export(&area);
    let wok = wok(&e["dwl_0101.wok"]);
    let (base, deepest) = check_wade_surface(&wok, 2.9, 1.35);
    // (the band's deep end falls between samples 0.3 m of bed depth apart, so the deepest vertex is a little shallower)
    assert!((1.25..1.36).contains(&deepest), "the deepest walk is {deepest} m under, not near the band's 1.35 m");
    // Each row's range of walk depths over the channel: row 25 down the band and up its slope, row 24 only at swim depth.
    let (verts, faces) = &wok;
    let mut rows = BTreeMap::new();
    for (f, m) in faces.iter().filter(|(_, m)| *m != 7) {
        let under: Vec<f32> = f.iter().map(|&v| 2.9 - (verts[v][2] + base)).collect();
        let x = f.iter().map(|&v| verts[v][0]).sum::<f32>() / 3.0 + 15.0;
        if x > 11.0 {
            let row = rows.entry(*m).or_insert((f32::MAX, f32::MIN));
            *row = (under.iter().copied().fold(row.0, f32::min), under.iter().copied().fold(row.1, f32::max));
        }
    }
    landscaper::progress!("walk depths by row: {rows:?}");
    let short = rows[&25];
    assert!(short.1 > 1.25, "row 25 reaches the band's deep end: {short:?}");
    // (faces are split where the row changes, so the wading row stops within a sample's slope of 0.6 m)
    let wading = rows[&WATER];
    assert!(wading.1 < 0.6 + 0.32, "wading water {wading:?} m under reaches where short creatures should swim");
    let deep = rows[&24];
    assert!(deep.0 > 0.8 - 1e-3 && deep.1 < 1.0 + 1e-3, "row 24 only at swim depth: {deep:?}");
    assert_eq!(water_z(&e), Some(2.9));
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test deep_water -- --ignored"]
fn a_diving_floor_goes_down_from_the_shore_with_no_hole_and_meets_at_the_tiles_borders() {
    // An 80 m lake to 12 m deep, its bed rough and with a cliff across it; a pillar under the water and a rock out of it.
    const TILES: usize = 9;
    const SURFACE: f32 = 15.0;
    let bed = |x: f32, y: f32| {
        let near = |px: f32, py: f32, r: f32| (x - px).hypot(y - py) < r;
        if near(45.0, 25.0, 2.0) {
            return SURFACE - 0.4;
        }
        if near(45.0, 65.0, 3.0) {
            return SURFACE + 2.0;
        }
        let shore = 40.0 - (x - 45.0).hypot(y - 45.0);
        let rough = ((x * 1.6) as i32 * 7 + (y * 1.6) as i32 * 5) % 3;
        let deep = if x > 50.0 { 12.0 } else { 6.0 + rough as f32 };
        SURFACE - (shore / 2.0).min(deep).max(-1.0)
    };
    let n = TILES * 16 + 1;
    let export = |run: &Run, export: serde_json::Value| {
        let dir = run.root.join("areas");
        let heights = (0..n * n).flat_map(|k| bed((k % n) as f32 * 0.625, (k / n) as f32 * 0.625).to_le_bytes());
        std::fs::write(dir.join("dwl.f32"), heights.collect::<Vec<u8>>()).unwrap();
        let header = serde_json::json!({
            "name": "dwl", "tiles": TILES, "spacing": 0.625, "width": n, "height": n, "data": "dwl.f32",
            "water": [{ "i": 72, "j": 72, "level": SURFACE }], "export": export,
        });
        let area = dir.join("dwl.json");
        std::fs::write(&area, header.to_string()).unwrap();
        (run.export(&area), area)
    };
    let rows = |deep: &str| serde_json::json!({ "deep_water": deep, "deep_water_surface": 24, "deep_water_short_surface": 25 });
    let (swim, dive) = (Run::new("dive-swim"), Run::new("dive"));
    let ((s, _), (d, area)) = (export(&swim, rows("swim")), export(&dive, rows("dive")));
    assert_eq!(water_z(&d), Some(SURFACE));
    let var = |files, name: &str| {
        let git = area_gff(files, ".git");
        git.root.list("VarTable").unwrap().iter().find(|v| v.string("Name") == Some(name.as_bytes())).cloned()
    };
    assert_eq!(var(&d, "dive_surface").and_then(|v| v.float("Value")), Some(SURFACE));
    // (12 m deep at x = 60.5, the rock out of the water at 45, 65)
    let bed = |x: usize, y: usize| {
        let row = var(&d, &format!("dive_bed_{y}")).and_then(|v| v.string("Value").map(<[u8]>::to_vec)).unwrap();
        String::from_utf8(row[x * 4..x * 4 + 4].to_vec()).unwrap().trim().parse::<i32>().unwrap()
    };
    assert!((25..=35).contains(&bed(60, 45)), "{}", bed(60, 45));
    assert_eq!(bed(45, 65), 990);
    assert!(var(&s, "dive_area").is_none(), "Swim depth says nothing of diving");
    // Each tile's faces in the area, by row (heights over the tile's base in its .are's Tile_Height, 5 m a step).
    let faces = |files: &BTreeMap<String, Vec<u8>>| {
        let are = area_gff(files, ".are");
        let tiles = are.root.list("Tile_List").unwrap().to_vec();
        let mut out = Vec::new();
        for (t, tile) in tiles.iter().enumerate() {
            let (tx, ty) = (t % TILES, t / TILES);
            let base = tile.integer("Tile_Height").unwrap() as f32 * 5.0;
            let (verts, tris) = wok(&files[&format!("dwl_{tx:02}{ty:02}.wok")]);
            let place = |v: usize| [verts[v][0] + tx as f32 * 10.0 + 5.0, verts[v][1] + ty as f32 * 10.0 + 5.0, verts[v][2] + base];
            out.extend(tris.into_iter().map(|(f, m)| ((tx, ty), f.map(place), m)));
        }
        out
    };
    let (swum, dived) = (faces(&s), faces(&d));
    let middle = |c: &[[f32; 3]; 3]| [0, 1].map(|k| c.iter().map(|v| v[k]).sum::<f32>() / 3.0);
    let out = |p: [f32; 2]| (p[0] - 45.0).hypot(p[1] - 45.0);
    let rock = |p: [f32; 2]| (p[0] - 45.0).hypot(p[1] - 65.0);
    // No hole: past the shallows, away from the rock, every face is the deep row's, and reaches the full depth.
    let open: Vec<_> = dived.iter().filter(|(_, c, _)| out(middle(c)) < 34.0 && rock(middle(c)) > 5.0).collect();
    assert!(open.len() > 100);
    for (_, c, m) in &open {
        assert_eq!(*m, 24, "at {:?}", middle(c));
    }
    let lowest = open.iter().flat_map(|(_, c, _)| c.map(|v| v[2])).fold(f32::MAX, f32::min);
    assert!((lowest - (SURFACE - 12.0)).abs() < 0.3, "the floor goes to {lowest} m");
    // (the rock is as closed as at swim depth)
    assert!(dived.iter().any(|(_, c, m)| *m != 24 && (2.0..5.0).contains(&rock(middle(c)))));
    // The shore: the shallow rows cover as much ground as at swim depth, their edges at most half a sample apart.
    let area_of = |list: &[((usize, usize), [[f32; 3]; 3], u32)], row: u32| {
        let on = list.iter().filter(|(_, c, m)| *m == row && out(middle(c)) > 30.0);
        on.map(|(_, [a, b, c], _)| ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0).sum::<f32>()
    };
    for row in [WATER, 25] {
        let (a, b) = (area_of(&swum, row), area_of(&dived, row));
        assert!(a > 10.0 && (a - b).abs() < 0.31 * 240.0, "row {row} covers {a} m2 by the shore at swim depth, {b} diving");
    }
    // The tiles meet: each border's line, as each side has it, at the same height.
    let mut borders: BTreeMap<(i32, i32, bool), Vec<Vec<[f32; 2]>>> = BTreeMap::new();
    for t in 0..TILES * TILES {
        let (tx, ty) = (t % TILES, t / TILES);
        for (east, line, along) in [(true, tx, ty), (true, tx + 1, ty), (false, ty, tx), (false, ty + 1, tx)] {
            let k = usize::from(!east);
            let on = dived.iter().filter(|(at, _, m)| *at == (tx, ty) && *m != 7).flat_map(|(_, c, _)| c);
            let mut side: Vec<[f32; 2]> = on.filter(|v| (v[k] - line as f32 * 10.0).abs() < 1e-3).map(|v| [v[1 - k], v[2]]).collect();
            side.sort_by(|a, b| a[0].total_cmp(&b[0]));
            side.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-3);
            borders.entry((line as i32, along as i32, east)).or_default().push(side);
        }
    }
    let height = |side: &[[f32; 2]], p: f32| {
        side.windows(2).find(|w| (w[0][0]..=w[1][0]).contains(&p)).map(|w| {
            let t = (p - w[0][0]) / (w[1][0] - w[0][0]).max(1e-6);
            w[0][1] + (w[1][1] - w[0][1]) * t
        })
    };
    let mut checked = 0;
    for sides in borders.values().filter(|s| s.len() == 2) {
        for (a, b) in [(&sides[0], &sides[1]), (&sides[1], &sides[0])] {
            // (as near as the simplified walkmesh keeps to the plan's, 2 cm, whatever the setting)
            for [p, z] in a.iter().filter(|v| v[1] <= SURFACE - SWIM_DEPTH) {
                let other = height(b, *p).unwrap_or(f32::NAN);
                assert!((other - z).abs() < 0.025, "a gap at a tile's border: {z} and {other} at {p}");
                checked += 1;
            }
        }
    }
    assert!(checked > 300);
    // The path check: a lake with a shore; on a row the game walks, a route crosses it over the pillar and the cliff.
    let check = |area: &Path| -> serde_json::Value {
        serde_json::from_slice(&dive.output(&["check", "--json", area.to_str().unwrap()], &[]).stdout).unwrap()
    };
    let shoreless = |r: &serde_json::Value| r["warnings"].as_array().unwrap().iter().filter(|w| w["kind"] == "water_without_shore").count();
    let report = check(&area);
    assert_eq!((report["export_settings"]["deep_water"].as_str(), shoreless(&report)), (Some("dive"), 0));
    let walked = Run::new("dive-walked");
    let (_, area) = export(&walked, serde_json::json!({ "deep_water": "dive", "deep_water_surface": WATER }));
    let report = check(&area);
    assert_eq!(report["routes"]["ok"], report["routes"]["total"], "{}", report["warnings"]);
    let said = walked.landscaper(&["sim", "22", "25", "68", "25"], &[("LS_HEIGHTMAP", &area)]);
    assert!(said.contains("end: (68") || said.contains("end: (67.9"), "{said}");
}

/// Checks tile (1, 1)'s walkmesh `wok` over the channel under water at `level` with the short swimmers' band to `wade_to`: each
/// walkable vertex on the bed to that depth, then rising to swim depth half as fast as the bed falls, and no edge steeper than
/// the bank. The tile's base height and the deepest walk under the water.
fn check_wade_surface((verts, faces): &Wok, level: f32, wade_to: f32) -> (f32, f32) {
    let z = |b: f32| {
        let d = level - b;
        if d <= wade_to { b } else { level - (wade_to - (d - wade_to) * 0.5).max(SWIM_DEPTH) }
    };
    let surface = |x: f32| {
        let s = |k: f32| z(bed(k * 0.625));
        let (k, t) = ((x / 0.625).floor(), (x / 0.625).fract());
        s(k) + (s(k + 1.0) - s(k)) * t
    };
    let edge = verts.iter().find(|v| (v[0] + 5.0).abs() < 1e-3).expect("a vertex on the bank's edge");
    let base = bed(10.0) - edge[2];
    let mut deepest = 0.0f32;
    for (f, _) in faces.iter().filter(|(_, m)| *m != 7) {
        let c = f.map(|k| verts[k]);
        for v in c {
            let x = v[0] + 15.0;
            // (faces split where the row changes put vertices on the plan's face, within its height error, not on a sample)
            assert!((v[2] + base - surface(x)).abs() < 0.1, "at x = {x}: {} where the walk surface is {}", v[2] + base, surface(x));
            deepest = deepest.max(level - (v[2] + base));
        }
        // (a slope, no step: no edge steeper than the bank's 0.5 m a metre)
        for (a, b) in [(c[0], c[1]), (c[1], c[2]), (c[2], c[0])] {
            let run = (a[0] - b[0]).hypot(a[1] - b[1]);
            assert!((a[2] - b[2]).abs() <= 0.5 * run + 0.02, "a step from {a:?} to {b:?}");
        }
    }
    (base, deepest)
}

/// The exported area's file ending in `ext` (`.are`, `.git`).
fn area_gff(files: &BTreeMap<String, Vec<u8>>, ext: &str) -> mg_gff::Gff {
    let erf = mg_erf::Erf::read(&files["module"]).unwrap();
    let e = erf.entries.iter().find(|e| e.filename().to_ascii_lowercase().ends_with(ext)).expect("an area");
    mg_gff::Gff::read(&erf.data(e).unwrap()).unwrap()
}

/// The exported area's `ls_water_z`, if it has one (in its GIT).
fn water_z(files: &BTreeMap<String, Vec<u8>>) -> Option<f32> {
    let gff = area_gff(files, ".git");
    gff.root.list("VarTable")?.iter().find(|v| v.string("Name") == Some(b"ls_water_z".as_slice()))?.float("Value")
}
