// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The sizes of an area's placeables in the area file the export writes: each sized one carries its visual transform and isn't
//! static, as the game sends a static placeable to the client without it (drawn at size 1, under its baked shadow at the size).
//! Ignored by default, because it needs the game's files: `NWN_ROOT=<the game> cargo test --test placeable_sizes -- --ignored`.
//! It works in scratch folders.

use std::path::{Path, PathBuf};
use std::process::Command;

use mg_core::{ResRef, ResType};
use mg_gff::{Struct, Value};
use mg_resman::ResKey;

/// placeables.2da's rows: a boulder (plc_c05), a rock (plc_rock01) and a tree (tnp_tree_t01).
const BOULDER: u32 = 187;
const ROCK: u32 = 406;
const TREE: u32 = 552;

/// Exports a flat 4 by 4 tile area named `szs` holding `objects` into a scratch folder, with `env` set, and answers its GIT's
/// placeables.
fn export(tag: &str, objects: serde_json::Value, env: &[(&str, &str)]) -> Vec<Struct> {
    let game = std::env::var_os("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("placeable_sizes-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["home/hak", "home/modules", "xdg", "areas"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let n = 65;
    std::fs::write(root.join("areas/szs.bin"), vec![0u8; n * n * 4]).unwrap();
    let area = serde_json::json!({ "name": "szs", "tiles": 4, "spacing": 0.625, "width": n, "height": n, "data": "szs.bin",
        "objects": objects });
    std::fs::write(root.join("areas/szs.json"), area.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
        .args(["export", "--jobs", "8"])
        .arg(root.join("areas/szs.json"))
        .env("NWN_ROOT", game)
        .env("NWN_HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("HOME", &root)
        .env_remove("LANDSCAPER_MODULE_REPO")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "the export failed:\n{text}");
    let m = mg_module::Module::open(&root.join("home/modules/szs.mod")).unwrap();
    let git = m.gff(&ResKey { resref: ResRef::from_str("szs").unwrap(), restype: ResType::GIT }).unwrap().unwrap();
    let list = git.root.list("Placeable List").unwrap().to_vec();
    let _ = std::fs::remove_dir_all(&root);
    list
}

/// A placeable's tag, whether it is static and its size (its visual transform's, the same on each axis; None: none).
fn sizes(list: &[Struct]) -> Vec<(String, bool, Option<f32>)> {
    let mut out: Vec<_> = list
        .iter()
        .map(|p| {
            let tag = String::from_utf8_lossy(p.string("Tag").unwrap()).into_owned();
            let size = p.list("VisTransformList").map(|l| {
                assert_eq!(l.len(), 1, "{tag}: one transform");
                let axis = |a: &str| match l[0].get(a) {
                    Some(Value::Struct(s)) => s.float("ValueTo").unwrap(),
                    v => panic!("{tag}: {a} is {v:?}"),
                };
                let s = axis("ScaleX");
                assert_eq!((axis("ScaleY"), axis("ScaleZ"), l[0].integer("Scope")), (s, s, Some(0)), "{tag}");
                s
            });
            (tag, p.get("Static") == Some(&Value::Byte(1)), size)
        })
        .collect();
    out.sort_by_key(|p| p.0[5..].parse::<u32>().unwrap());
    out
}

/// Each object at sizes 0.5, 1 and 2: placed boulders and rocks, and trees Trees as placeables takes out of the tiles.
fn objects() -> serde_json::Value {
    let mut list = Vec::new();
    for (k, scale) in [0.5, 1.0, 2.0].into_iter().enumerate() {
        let x = 8.0 + 11.0 * k as f32;
        for (j, (model, row, baked, y)) in
            [("plc_c05", BOULDER, false, 6.0), ("plc_rock01", ROCK, false, 16.0), ("tnp_tree_t01", TREE, true, 28.0)]
                .into_iter()
                .enumerate()
        {
            list.push(serde_json::json!({ "model": model, "x": x, "y": y, "z": 0, "scale": scale, "baked": baked,
                "appearance": row, "id": 1 + 3 * k + j }));
        }
    }
    serde_json::Value::Array(list)
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test placeable_sizes -- --ignored"]
fn every_sized_placeable_carries_its_size_and_none_is_static() {
    // Ids 1 to 3 at size 0.5, 4 to 6 at 1, 7 to 9 at 2: boulder, rock, tree. The 0.5 tree stands under 4 m: baked, no placeable.
    let want = |tree_static: bool| {
        [(1, false, Some(0.5)), (2, false, Some(0.5)), (4, false, None), (5, false, None), (6, tree_static, None)]
            .into_iter()
            .chain([(7, false, Some(2.0)), (8, false, Some(2.0)), (9, false, Some(2.0))])
            .map(|(id, fixed, size)| (format!("szs_p{id}"), fixed, size))
            .collect::<Vec<_>>()
    };
    // Shaded trees are never static; unshaded, only a tree at size 1 is.
    assert_eq!(sizes(&export("shaded", objects(), &[])), want(false));
    let unshaded = export("unshaded", objects(), &[("LS_UNSHADED_TREES", "1")]);
    assert_eq!(sizes(&unshaded), want(true));
    // An unshaded sized tree, no longer static, is still seen across the area, as a static one is.
    let p9 = unshaded.iter().find(|p| p.string("Tag") == Some(b"szs_p9")).unwrap();
    let far = match p9.get("MiscVisuals") {
        Some(Value::Struct(m)) => m.float("VisibleDistance").unwrap(),
        v => panic!("MiscVisuals is {v:?}"),
    };
    assert!(far > 50.0, "{far}");
}
