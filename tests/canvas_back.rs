// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A canvas's piece back from the toolset (docs/DESIGN-canvas-roundtrip.md), as the editor does it: a canvas made from an area is
//! exported, its two pieces are changed in the module as the toolset would, and each is imported from the builder's own file. The
//! changes land on the canvas, the area it was made from stays as it was, and the next export keeps what was placed there. Ignored
//! by default, as it needs the game's files: `NWN_ROOT=<the game> cargo test --test canvas_back -- --ignored`.

mod common;

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use mg_core::{ResRef, ResType};
use mg_gff::{Struct, Value};
use mg_resman::ResKey;
use serde_json::{Value as Json, json};

struct Server {
    child: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn start(root: &Path) -> Server {
        let game = std::env::var_os("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
        std::fs::create_dir_all(root.join("web")).unwrap();
        std::fs::write(root.join("web/index.html"), "<!doctype html><title>t</title>").unwrap();
        for d in ["home/hak", "home/modules", "xdg"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let child = Command::new(env!("CARGO_BIN_EXE_landscaper"))
            .args(["serve", "--port", &port.to_string(), "--web"])
            .arg(root.join("web"))
            .env("LANDSCAPER_DEFAULT_SKIES", "off")
            .env("NWN_ROOT", game)
            .env("NWN_HOME", root.join("home"))
            .env("XDG_DATA_HOME", root.join("xdg"))
            .env("HOME", root)
            .env_remove("LANDSCAPER_MODULE_REPO")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let server = Server { child, port };
        let started = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(started.elapsed() < Duration::from_secs(300), "the server didn't start");
            std::thread::sleep(Duration::from_millis(200));
        }
        server
    }

    fn json(&self, method: &str, target: &str, body: &[u8]) -> (u16, Json) {
        let host = format!("127.0.0.1:{}", self.port);
        let head = format!(
            "{method} {target} HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nX-Landscaper: 1\r\nConnection: close\r\n\
             Content-Length: {}\r\n\r\n",
            body.len()
        );
        let out = common::exchange(self.port, &head, body, Duration::from_secs(900));
        let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(out.len());
        let status = String::from_utf8_lossy(&out[..split]).split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let rest = String::from_utf8_lossy(&out[split..]).into_owned();
        // (a large answer comes in chunks; a small one doesn't)
        let from = rest.find('{').unwrap_or(rest.len());
        (status, serde_json::from_str(rest[from..].trim()).unwrap_or(Json::String(rest)))
    }

    fn ok(&self, method: &str, target: &str, body: &[u8]) -> Json {
        let (status, v) = self.json(method, target, body);
        assert_eq!(status, 200, "{method} {target}: {v}");
        v
    }

    fn canvas(&self) -> Json {
        self.ok("GET", "/api/canvas?name=vale", b"")["header"].clone()
    }
}

/// The area of `m` on the tileset `piece`.
fn area_on(m: &mg_module::Module, piece: &str) -> ResRef {
    let on = |r: &ResRef| {
        let are = m.gff(&ResKey { resref: *r, restype: ResType::ARE }).unwrap().unwrap();
        are.root.resref("Tileset").is_some_and(|t| t.to_string().eq_ignore_ascii_case(piece))
    };
    m.areas().unwrap().into_iter().find(on).unwrap()
}

/// Changes piece `piece`'s ARE and GIT in the module at `path`, as saving it in the toolset does. Its area's resref.
fn toolset(path: &Path, piece: &str, edit: impl FnOnce(&mut Struct, &mut Struct)) -> String {
    let mut m = mg_module::Module::open(path).unwrap();
    let resref = area_on(&m, piece);
    let key = |restype| ResKey { resref, restype };
    let (mut are, mut git) = (m.gff(&key(ResType::ARE)).unwrap().unwrap(), m.gff(&key(ResType::GIT)).unwrap().unwrap());
    edit(&mut are.root, &mut git.root);
    m.set_gff(key(ResType::ARE), &are).unwrap();
    m.set_gff(key(ResType::GIT), &git).unwrap();
    std::fs::write(path, m.to_archive_bytes().unwrap()).unwrap();
    resref.to_string()
}

fn tagged<'a>(git: &'a mut Struct, tag: &str) -> &'a mut Struct {
    let tags = |o: &Struct| o.string("Tag").map(|t| String::from_utf8_lossy(t).into_owned());
    let list = git.list_mut("Placeable List").unwrap();
    let all: Vec<_> = list.iter().map(tags).collect();
    list.iter_mut().find(|o| tags(o).as_deref() == Some(tag)).unwrap_or_else(|| panic!("no {tag} in {all:?}"))
}

/// Piece `piece`'s placeables in the module: tag, x, y, z.
fn placeables(path: &Path, piece: &str) -> Vec<(String, [f32; 3])> {
    let m = mg_module::Module::open(path).unwrap();
    let git = m.gff(&ResKey { resref: area_on(&m, piece), restype: ResType::GIT }).unwrap().unwrap();
    let mut out: Vec<_> = git
        .root
        .list("Placeable List")
        .unwrap_or_default()
        .iter()
        .map(|o| {
            let at = ["X", "Y", "Z"].map(|k| (o.float(k).unwrap_or(0.0) * 100.0).round() / 100.0);
            (String::from_utf8_lossy(o.string("Tag").unwrap_or_default()).into_owned(), at)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test canvas_back -- --ignored"]
fn what_the_toolset_did_in_a_piece_lands_on_the_canvas_and_the_next_export_keeps_the_rest() {
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("canvas_back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let s = Server::start(&root);
    let module = root.join("home/modules/vale.mod");
    // The area the canvas was made from, still in the workspace under the first piece's name.
    let areas = root.join("xdg/landscaper/areas");
    std::fs::create_dir_all(&areas).unwrap();
    let glade =
        json!({ "name": "glade", "tiles": 3, "tilesY": 3, "palette": ["grassMedium"], "created": "glade-1", "things": [] }).to_string();
    std::fs::write(areas.join("glade.json"), &glade).unwrap();
    let chest = |id: u32, x: f64| json!({ "id": id, "kind": "placeable", "blueprint": "plc_chest1", "x": x, "y": 10.0, "bearing": 0.0, "tag": format!("CHEST{id}") });
    let header = json!({
        "name": "vale", "tiles": 6, "tilesY": 3, "ground": 0.0, "palette": ["grassMedium"], "created": "vale-1", "pieceNextId": 3,
        "pieces": [{ "id": 1, "name": "glade", "x": 0, "y": 0, "w": 3, "h": 3 }, { "id": 2, "name": "dell", "x": 3, "y": 0, "w": 3, "h": 3 }],
        "settings": { "pvp": 1 }, "nextThingId": 5, "nextObjectId": 2,
        "things": [chest(1, 10.0), chest(2, 40.0), chest(3, 45.0), chest(4, 50.0)],
        "objects": [{ "id": 1, "model": "plc_a08", "appearance": 7, "x": 42.0, "y": 22.0, "z": 0.0, "bearing": 0.0, "scale": 1.0,
            "solid": true, "baked": false }],
    });
    s.ok("POST", "/api/canvas-new?name=vale", header.to_string().as_bytes());
    let before = s.canvas();
    s.ok("POST", "/api/canvas-export?name=vale", b"");

    // The toolset, in both pieces.
    let first = toolset(&module, "glade", |are, git| {
        are.set("Tag", Value::String(b"GLADE_T".to_vec()));
        tagged(git, "CHEST1").set("X", Value::Float(14.0));
    });
    let second = toolset(&module, "dell", |_, git| {
        tagged(git, "CHEST2").set("X", Value::Float(8.0));
        let z = tagged(git, "CHEST3").float("Z").unwrap();
        tagged(git, "CHEST3").set("Z", Value::Float(z + 0.5));
        tagged(git, "CHEST4").set("OnUsed", Value::resref(ResRef::from_str("pull").unwrap()));
        let object = git.list("Placeable List").unwrap().iter().find_map(|o| {
            let tag = String::from_utf8_lossy(o.string("Tag")?).into_owned();
            tag.ends_with("_p1").then_some(tag)
        });
        tagged(git, &object.expect("the object-mode chest")).set("Y", Value::Float(25.0));
        let mut own = tagged(git, "CHEST2").clone();
        own.set("Tag", Value::String(b"BY_HAND".to_vec()));
        own.set("X", Value::Float(20.0));
        own.remove("VarTable");
        git.list_mut("Placeable List").unwrap().push(own);
    });
    let file = std::fs::read(&module).unwrap();
    s.ok("POST", "/api/upload?file=back.mod", &file);

    // The first piece: into the canvas, not the area of its name.
    let r = s.ok("POST", &format!("/api/import?area={first}&name=glade&upload=back.mod"), b"");
    assert_eq!((r["name"].as_str(), r["piece"].as_u64(), r["changes"].as_u64()), (Some("vale"), Some(1), Some(2)), "{r}");
    assert_eq!(std::fs::read_to_string(areas.join("glade.json")).unwrap(), glade, "the area it was made from is as it was");
    let c = s.canvas();
    assert_eq!((c["things"][0]["x"].as_f64(), c["pieces"][0]["settings"]["tag"].as_str()), (Some(14.0), Some("GLADE_T")));
    assert_eq!((&c["pieces"][1], &c["settings"]), (&before["pieces"][1], &before["settings"]));

    // The second: places in canvas metres, a raise, one handed to the toolset.
    let r = s.ok("POST", &format!("/api/import?area={second}&name=other&upload=back.mod"), b"");
    assert_eq!((r["name"].as_str(), r["pieceName"].as_str(), r["clashes"].as_u64()), (Some("vale"), Some("dell"), Some(0)), "{r}");
    let c = s.canvas();
    let things = c["things"].as_array().unwrap();
    assert_eq!(things.iter().map(|t| t["id"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2, 3], "{c}");
    assert_eq!((things[1]["x"].as_f64(), things[2]["raise"].as_f64()), (Some(38.0), Some(0.5)));
    assert_eq!(c["objects"][0]["y"].as_f64(), Some(25.0));
    assert_eq!(c["roundTrips"][1]["left"], json!([]), "{}", c["roundTrips"]);
    // What stays the toolset's is drawn in canvas metres, before and after the export.
    let theirs = |s: &Server| {
        let v = s.ok("GET", "/api/toolset-objects?name=vale", b"");
        let mut l: Vec<_> = v["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (o["tag"].as_str().unwrap().to_string(), o["x"].as_f64().unwrap().round()))
            .collect();
        l.sort_by(|a, b| a.0.cmp(&b.0));
        l
    };
    let kept = [("BY_HAND".to_string(), 50.0), ("CHEST4".to_string(), 50.0)];
    assert_eq!(theirs(&s), kept);
    // Imported again before the export: refused, nothing lost.
    let (status, v) = s.json("POST", &format!("/api/import?area={second}&name=other&upload=back.mod"), b"");
    assert!(status == 400 && v["error"].as_str().unwrap().contains("export vale first"), "{status} {v}");
    let v = s.ok("GET", "/api/canvas-changes?name=vale", b"");
    assert!(v["pieces"].as_array().unwrap().iter().all(|p| p["stale"] == true), "{v}");

    // Exported again: all of it is in the module, once.
    s.ok("POST", "/api/canvas-export?name=vale", b"");
    let now = placeables(&module, "dell");
    let at = |tag: &str| now.iter().filter(|p| p.0 == tag).map(|p| p.1).collect::<Vec<_>>();
    assert_eq!(now.len(), 5, "{now:?}");
    assert_eq!((at("BY_HAND"), at("CHEST2")), (vec![[20.0, 10.0, 0.0]], vec![[8.0, 10.0, 0.0]]), "{now:?}");
    assert_eq!((at("CHEST3"), at("CHEST4")), (vec![[15.0, 10.0, 0.5]], vec![[20.0, 10.0, 0.0]]), "{now:?}");
    assert_eq!(theirs(&s), kept);
    let v = s.ok("GET", "/api/canvas-changes?name=vale", b"");
    assert!(v["pieces"].as_array().unwrap().iter().all(|p| p["stale"] == false), "{v}");
    // That export back again, untouched: nothing changes.
    s.ok("POST", "/api/upload?file=again.mod", &std::fs::read(&module).unwrap());
    let r = s.ok("POST", &format!("/api/import?area={second}&name=other&upload=again.mod"), b"");
    assert_eq!((r["changes"].as_u64(), r["clashes"].as_u64()), (Some(0), Some(0)), "{r}: {}", s.canvas()["roundTrips"]);
    drop(s);
    let _ = std::fs::remove_dir_all(&root);
}
