// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The size, tilt and raise the editor gives an imported area's own objects, through a real export from `landscaper serve` and a
//! re-export over the installed module: written as their visual transform; one the editor no longer sets back as the original had it; one the editor never
//! touched as the toolset left it. Ignored by default, because it needs the game's files:
//! `NWN_ROOT=<the game> cargo test --test original_looks -- --ignored`. It works in a scratch folder.

mod common;

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use mg_core::{ResRef, ResType};
use mg_gff::{Gff, Struct, Value};
use mg_resman::ResKey;
use serde_json::json;

struct Run {
    root: PathBuf,
    server: Option<(Child, u16)>,
}

impl Run {
    fn new() -> Run {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("original_looks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/hak", "home/modules", "xdg", "areas"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Run { root, server: None }
    }

    /// Starts `landscaper serve` on this run's folders.
    fn serve(&mut self) {
        std::fs::create_dir_all(self.root.join("web")).unwrap();
        std::fs::write(self.root.join("web/index.html"), "<!doctype html><title>t</title>").unwrap();
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let child = self
            .command()
            .args(["serve", "--port", &port.to_string(), "--web"])
            .arg(self.root.join("web"))
            .env("LANDSCAPER_DEFAULT_SKIES", "off")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.server = Some((child, port));
        let started = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(started.elapsed() < Duration::from_secs(300), "the server didn't start");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Exports area `name` as the editor does: the ground, paint, palette and objects of `import` (its header as the import left
    /// it, from the import's own files, read once), with `json` (its originals...) on top.
    fn export(&self, name: &str, import: &(serde_json::Value, Vec<u8>, Vec<u8>), json: &serde_json::Value) {
        let port = self.server.as_ref().expect("serve first").1;
        let (h, heights, materials) = import;
        let tiles = h["tiles"].as_u64().unwrap();
        let mut body = heights.clone();
        body.extend(materials);
        let mut j = json.clone();
        for k in ["palette", "objects"] {
            if !h[k].is_null() {
                j[k] = h[k].clone();
            }
        }
        body.extend(j.to_string().into_bytes());
        let host = format!("127.0.0.1:{port}");
        let head = format!(
            "POST /api/export?name={name}&tiles={tiles}&tilesY={} HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nX-Landscaper: 1\r\n\
             Connection: close\r\nContent-Length: {}\r\n\r\n",
            h["tilesY"].as_u64().unwrap_or(tiles),
            body.len()
        );
        let out = String::from_utf8(common::exchange(port, &head, &body, Duration::from_secs(1800))).unwrap();
        let (head, text) = out.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{text}");
    }

    fn command(&self) -> Command {
        let game = std::env::var_os("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
        let mut c = Command::new(env!("CARGO_BIN_EXE_landscaper"));
        c.env("NWN_ROOT", game)
            .env("NWN_HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("xdg"))
            .env("HOME", &self.root)
            .env_remove("LANDSCAPER_MODULE_REPO");
        c
    }

    fn landscaper(&self, args: &[&str]) -> String {
        let out = self.command().args(args).output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "landscaper {args:?} failed:\n{text}");
        text
    }

    fn module(&self, name: &str) -> PathBuf {
        self.root.join("home/modules").join(format!("{name}.mod"))
    }

    /// The GIT of area `area` in module `name`.
    fn git(&self, name: &str, area: &str) -> Gff {
        let m = mg_module::Module::open(&self.module(name)).unwrap();
        m.gff(&ResKey { resref: ResRef::from_str(area).unwrap(), restype: ResType::GIT }).unwrap().unwrap()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if let Some((mut c, _)) = self.server.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// The whole object's visual transform value `field` (ScaleX, RotateY...) of `s`, None without one.
fn transform(s: &Struct, field: &str) -> Option<f32> {
    let e = s.list("VisTransformList")?.iter().find(|e| e.integer("Scope").unwrap_or(0) == 0)?;
    e.child(field)?.float("ValueTo")
}

/// The one entry of `list` whose original's key starts with `list:index:`.
fn original<'a>(git: &'a Struct, list: &str, index: usize) -> &'a Struct {
    let key = format!("{list}:{index}:");
    let found: Vec<&Struct> = git
        .list(list)
        .unwrap()
        .iter()
        .filter(|s| {
            s.list("VarTable").into_iter().flatten().any(|v| {
                v.string("Name") == Some(b"ls_orig".as_slice()) && v.string("Value").is_some_and(|k| k.starts_with(key.as_bytes()))
            })
        })
        .collect();
    assert_eq!(found.len(), 1, "{key}");
    found[0]
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test original_looks -- --ignored"]
fn an_originals_size_and_tilt_are_written_put_back_and_otherwise_the_toolsets() {
    let mut run = Run::new();
    // An area with a goblin, a door and two chests, exported and imported back: those are the import's originals.
    let n = 65;
    std::fs::write(run.root.join("areas/src.bin"), vec![0u8; n * n * 4]).unwrap();
    let thing = |id: u32, kind: &str, blueprint: &str, x: f32| json!({ "id": id, "kind": kind, "blueprint": blueprint, "x": x, "y": 20, "bearing": 0 });
    let area = json!({ "name": "src", "tiles": 4, "spacing": 0.625, "width": n, "height": n, "data": "src.bin", "things": [
        thing(1, "creature", "nw_goblina", 10.0), thing(2, "door", "", 20.0), thing(3, "placeable", "plc_chest1", 26.0),
        thing(4, "placeable", "plc_chest1", 30.0),
    ] });
    std::fs::write(run.root.join("areas/src.json"), area.to_string()).unwrap();
    run.landscaper(&["export", "--jobs", "4", run.root.join("areas/src.json").to_str().unwrap()]);
    let source = format!("{}:src", run.module("src").display());
    run.landscaper(&["import", &source, "imp"]);
    let exports = run.root.join("xdg/landscaper/exports");
    let og = Gff::read(&std::fs::read(exports.join("imp.import/area.git")).unwrap()).unwrap();
    let key = |list: &str, i: usize| {
        let tag = String::from_utf8_lossy(og.root.list(list).unwrap()[i].string("Tag").unwrap_or_default()).into_owned();
        format!("{list}:{i}:{tag}")
    };
    let (goblin, door, chest, other) = (key("Creature List", 0), key("Door List", 0), key("Placeable List", 0), key("Placeable List", 1));
    // The editor sizes the goblin and the door, and sizes and tilts a chest.
    let h: serde_json::Value = serde_json::from_slice(&std::fs::read(exports.join("imp.json")).unwrap()).unwrap();
    let file = |k: &str| h[k].as_str().map_or_default(|f| std::fs::read(exports.join(f)).unwrap());
    let import = (h.clone(), file("data"), file("materials"));
    run.serve();
    let mut sent = json!({ "originals": { "removed": [], "moved": {}, "edited": {
        &goblin: { "scale": 0.4, "raise": 1.5 }, &door: { "scale": 1.5, "raise": 2.0 }, &chest: { "scale": 2.0, "pitch": 0.3, "roll": -0.2 },
    } } });
    run.export("imp", &import, &sent);
    let git = run.git("imp", "imp").root;
    let near = |a: Option<f32>, b: f32| a.is_some_and(|a| (a - b).abs() < 1e-3);
    assert!(near(transform(original(&git, "Creature List", 0), "ScaleZ"), 0.4));
    assert!(near(transform(original(&git, "Door List", 0), "ScaleX"), 1.5));
    let c = original(&git, "Placeable List", 0);
    assert!(near(transform(c, "ScaleY"), 2.0) && near(transform(c, "RotateY"), 0.3f32.to_degrees()));
    assert!(near(transform(c, "RotateZ"), (-0.2f32).to_degrees()));
    assert_eq!(c.get("Static"), Some(&Value::Byte(0)), "a sized placeable isn't static");
    assert_eq!(transform(original(&git, "Placeable List", 1), "ScaleX"), None, "the other chest as it was");
    let own = |list: &str, z: &str| og.root.list(list).unwrap()[0].float(z).unwrap();
    let (goblin_z, door_z) = (own("Creature List", "ZPosition"), own("Door List", "Z"));
    assert!(near(original(&git, "Creature List", 0).float("ZPosition"), goblin_z + 1.5));
    assert!(near(original(&git, "Door List", 0).float("Z"), door_z + 2.0));
    // In the toolset: the other chest made three times its size.
    let mut m = mg_module::Module::open(&run.module("imp")).unwrap();
    let mut g = run.git("imp", "imp");
    for s in g.root.list_mut("Placeable List").unwrap() {
        if s.list("VarTable").into_iter().flatten().any(|v| v.string("Value") == Some(other.as_bytes())) {
            s.set("VisTransformList", toolset_transform(3.0));
        }
    }
    m.set_gff(ResKey { resref: ResRef::from_str("imp").unwrap(), restype: ResType::GIT }, &g).unwrap();
    std::fs::write(run.module("imp"), m.to_archive_bytes().unwrap()).unwrap();
    // The goblin's size taken off in the editor, the chest's tilt kept: exported again over the installed module.
    sent["originals"]["edited"] = json!({ &door: { "scale": 1.5, "raise": 2.0 }, &chest: { "pitch": 0.3, "roll": -0.2 } });
    run.export("imp", &import, &sent);
    let git = run.git("imp", "imp").root;
    let gob = original(&git, "Creature List", 0);
    assert!(transform(gob, "ScaleX").is_none_or(|v| v == 1.0), "the goblin at its own size again");
    assert!(near(gob.float("ZPosition"), goblin_z), "and put back down");
    assert!(near(original(&git, "Door List", 0).float("Z"), door_z + 2.0), "raised once, not twice");
    assert!(near(transform(original(&git, "Door List", 0), "ScaleX"), 1.5));
    let c = original(&git, "Placeable List", 0);
    assert!(near(transform(c, "ScaleX"), 1.0) && near(transform(c, "RotateY"), 0.3f32.to_degrees()), "its size back, its tilt kept");
    assert!(near(transform(original(&git, "Placeable List", 1), "ScaleX"), 3.0), "the toolset's size kept");
}

/// A visual transform at size `scale`, as the toolset writes one.
fn toolset_transform(scale: f32) -> Value {
    let axis = |v: f32| {
        let mut a = Struct::new(0);
        a.set("TimerType", Value::Int(0));
        a.set("ValueTo", Value::Float(v));
        a.set("LerpType", Value::Int(0));
        Value::Struct(a)
    };
    let mut e = Struct::new(6);
    e.set("Scope", Value::Int(0));
    e.set("AnimationSpeed", axis(1.0));
    for f in ["ScaleX", "ScaleY", "ScaleZ"] {
        e.set(f, axis(scale));
    }
    for f in ["RotateX", "RotateY", "RotateZ", "TranslateX", "TranslateY", "TranslateZ"] {
        e.set(f, axis(0.0));
    }
    Value::List(vec![e])
}
