// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The sizes of things in the area file the export writes: a sized creature, door or placeable carries its visual transform (a
//! sized placeable isn't static: the game sends a static one without it), one at its own size carries none, and a kind with no
//! model has no size. Ignored by default, because it needs the game's files:
//! `NWN_ROOT=<the game> cargo test --test thing_sizes -- --ignored`. It works in a scratch folder. The raise of things, too.

use std::path::{Path, PathBuf};
use std::process::Command;

use mg_core::{ResRef, ResType};
use mg_gff::{Struct, Value};
use mg_resman::ResKey;

/// Exports so far, for a scratch folder of its own each.
static EXPORTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Exports a flat 4 by 4 tile area holding `things` into a scratch folder, and answers its GIT.
fn export(things: serde_json::Value) -> Struct {
    let game = std::env::var_os("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "thing_sizes-{}-{}",
        std::process::id(),
        EXPORTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["home/hak", "home/modules", "xdg", "areas"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let n = 65;
    std::fs::write(root.join("areas/tsz.bin"), vec![0u8; n * n * 4]).unwrap();
    let area = serde_json::json!({ "name": "tsz", "tiles": 4, "spacing": 0.625, "width": n, "height": n, "data": "tsz.bin",
        "things": things });
    std::fs::write(root.join("areas/tsz.json"), area.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
        .args(["export", "--jobs", "4"])
        .arg(root.join("areas/tsz.json"))
        .env("NWN_ROOT", game)
        .env("NWN_HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("HOME", &root)
        .env_remove("LANDSCAPER_MODULE_REPO")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "the export failed:\n{text}");
    let m = mg_module::Module::open(&root.join("home/modules/tsz.mod")).unwrap();
    let git = m.gff(&ResKey { resref: ResRef::from_str("tsz").unwrap(), restype: ResType::GIT }).unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&root);
    git.root
}

/// The editor's id of each entry of `list`, its size (its visual transform's, the same on each axis; None: none) and whether it
/// is static.
fn sizes(git: &Struct, list: &str) -> Vec<(i32, Option<f32>, bool)> {
    let mut out: Vec<_> = git
        .list(list)
        .unwrap_or(&[])
        .iter()
        .map(|s| {
            let id = s
                .list("VarTable")
                .and_then(|v| v.iter().find(|v| v.string("Name") == Some(b"ls_thing".as_slice())))
                .and_then(|v| v.integer("Value"))
                .unwrap() as i32;
            let size = s.list("VisTransformList").map(|l| {
                assert_eq!(l.len(), 1, "{id}: one transform");
                let axis = |a: &str| match l[0].get(a) {
                    Some(Value::Struct(s)) => s.float("ValueTo").unwrap(),
                    v => panic!("{id}: {a} is {v:?}"),
                };
                let s = axis("ScaleX");
                assert_eq!((axis("ScaleY"), axis("ScaleZ"), l[0].integer("Scope")), (s, s, Some(0)), "{id}");
                s
            });
            (id, size, s.get("Static") == Some(&Value::Byte(1)))
        })
        .collect();
    out.sort_by_key(|t| t.0);
    out
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test thing_sizes -- --ignored"]
fn a_sized_creature_door_or_placeable_carries_its_size_and_nothing_else_does() {
    let thing = |id: u32, kind: &str, blueprint: &str, x: f32, scale: f32| serde_json::json!({ "id": id, "kind": kind, "blueprint": blueprint, "x": x, "y": 20, "bearing": 0, "scale": scale });
    let git = export(serde_json::json!([
        thing(1, "creature", "nw_goblina", 10.0, 0.4),
        thing(2, "creature", "nw_goblina", 14.0, 1.0),
        thing(3, "door", "", 20.0, 1.5),
        thing(4, "placeable", "plc_chest1", 26.0, 2.0),
        thing(5, "placeable", "plc_chest1", 30.0, 1.0),
        thing(6, "waypoint", "", 34.0, 0.5),
    ]));
    assert_eq!(sizes(&git, "Creature List"), [(1, Some(0.4), false), (2, None, false)]);
    assert_eq!(sizes(&git, "Door List"), [(3, Some(1.5), false)]);
    assert_eq!(sizes(&git, "Placeable List").iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), [(4, Some(2.0)), (5, None)]);
    assert!(!sizes(&git, "Placeable List")[0].2, "a sized placeable isn't static");
    assert!(sizes(&git, "WaypointList").iter().all(|t| t.1.is_none()), "a waypoint has no size");
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test thing_sizes -- --ignored"]
fn a_thing_stands_its_raise_above_the_ground_and_one_with_none_is_written_as_before() {
    const KINDS: [(&str, &str, &str, &str); 9] = [
        ("creature", "nw_goblina", "Creature List", "ZPosition"),
        ("door", "", "Door List", "Z"),
        ("placeable", "plc_chest1", "Placeable List", "Z"),
        ("waypoint", "", "WaypointList", "ZPosition"),
        ("sound", "", "SoundList", "ZPosition"),
        ("item", "nw_it_torch001", "List", "ZPosition"),
        ("store", "", "StoreList", "ZPosition"),
        ("trigger", "", "TriggerList", "PointZ"),
        ("encounter", "", "Encounter List", "Z"),
    ];
    let things = |raise: Option<f32>| {
        let all = KINDS.iter().enumerate().map(|(i, (kind, blueprint, ..))| {
            let x = 4.0 * (i + 1) as f32;
            let mut t = serde_json::json!({ "id": i + 1, "kind": kind, "blueprint": blueprint, "x": x, "y": 20.0, "bearing": 0.0 });
            if matches!(*kind, "trigger" | "encounter") {
                t["outline"] = serde_json::json!([[x, 20.0], [x + 2.0, 20.0], [x + 2.0, 23.0]]);
            }
            if let Some(r) = raise {
                t["raise"] = r.into();
            }
            t
        });
        serde_json::Value::Array(all.collect())
    };
    // Each kind's height: its own, or its outline's points'.
    let heights = |git: &Struct| {
        KINDS.map(|(kind, _, list, z)| {
            let s = &git.list(list).unwrap_or_else(|| panic!("no {kind}"))[0];
            s.list("Geometry").filter(|g| !g.is_empty()).map_or_else(|| s.float(z), |g| g[1].float(z)).unwrap()
        })
    };
    let plain = export(things(None));
    assert!(export(things(Some(0.0))) == plain, "a raise of 0 is none");
    let ground = heights(&plain);
    for raise in [1.75, -0.5] {
        let to = heights(&export(things(Some(raise))));
        for (i, (kind, ..)) in KINDS.iter().enumerate() {
            assert!((to[i] - ground[i] - raise).abs() < 1e-4, "{kind}: {} over {}, raised {raise}", to[i], ground[i]);
        }
    }
}
