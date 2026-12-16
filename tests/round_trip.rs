// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Round trips with the toolset (docs/DESIGN-round-trip.md) from the outside: a builder's own module, uploaded and imported on a
//! real `landscaper serve` with no game files.
//!
//! - A module whose area carries the editable area an export left (`<resref>.dat`) opens that area, not a tile import, with the
//!   toolset's changes since the export merged in (a new tag, a deleted thing), and a note saying so.
//! - The same module without it is imported as any area (here, with no game, the import fails as it always has).

mod common;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use mg_core::{ResRef, ResType};
use mg_gff::{Gff, Struct, Value};
use mg_resman::ResKey;
use serde_json::{Value as Json, json};

struct Server {
    child: Child,
    port: u16,
    root: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

impl Server {
    fn start(tag: &str) -> Server {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("round_trip-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tex = root.join("xdg/landscaper/textures");
        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(tex.join("catalog.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join("web")).unwrap();
        std::fs::write(root.join("web/index.html"), "<!doctype html><title>t</title>").unwrap();
        for d in ["home", "nogame"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_landscaper"));
        cmd.args(["serve", "--port", "0", "--web"])
            .arg(root.join("web"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", root.join("home"))
            .env("XDG_DATA_HOME", root.join("xdg"))
            .env("NWN_ROOT", root.join("nogame"))
            .env("NWN_HOME", root.join("nogame"))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (k, v) in std::env::vars_os() {
            if cfg!(windows) && ["SystemRoot", "SystemDrive", "TEMP", "TMP"].iter().any(|w| k.eq_ignore_ascii_case(w)) {
                cmd.env(k, v);
            }
        }
        let mut child = cmd.spawn().expect("start landscaper serve");
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let port = lines
            .by_ref()
            .map_while(Result::ok)
            .find_map(|line| {
                line.split_whitespace().find_map(|w| {
                    let w = w.trim_start_matches("http://").trim_end_matches('/');
                    w.rsplit_once(':').filter(|(h, _)| h.contains('.')).and_then(|(_, p)| p.parse::<u16>().ok())
                })
            })
            .expect("the server printed no address");
        std::thread::spawn(move || lines.for_each(drop));
        let started = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(started.elapsed() < Duration::from_secs(60), "the server didn't start");
            std::thread::sleep(Duration::from_millis(50));
        }
        Server { child, port, root }
    }

    fn json(&self, method: &str, target: &str, body: &[u8]) -> (u16, Json) {
        let head = format!(
            "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Landscaper: 1\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            self.port,
            body.len()
        );
        let out = common::exchange(self.port, &head, body, Duration::from_secs(60));
        let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(out.len());
        let head = String::from_utf8_lossy(&out[..split]).to_ascii_lowercase();
        let status = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let mut b = out.get(split + 4..).unwrap_or_default().to_vec();
        if head.contains("transfer-encoding: chunked") {
            b = dechunk(&b);
        }
        (status, serde_json::from_slice(&b).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&b) })))
    }
}

fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = b.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(std::str::from_utf8(&b[..eol]).unwrap_or("0").trim(), 16).unwrap_or(0);
        if size == 0 || b.len() < eol + 2 + size {
            break;
        }
        out.extend_from_slice(&b[eol + 2..eol + 2 + size]);
        b = b.get(eol + 2 + size + 2..).unwrap_or_default();
    }
    out
}

/// The working copy the export was made from: a 3 by 3 tile area `glade` with two placeables of the editor's.
fn working_copy() -> Json {
    use base64::Engine;
    let n = 49 * 49;
    let b64 = base64::engine::general_purpose::STANDARD;
    let thing = |id: u32, x: f32| json!({ "id": id, "kind": "placeable", "blueprint": "plc_chest1", "x": x, "y": 10.0, "bearing": 0.0, "tag": format!("T{id}") });
    json!({
        "name": "glade", "tiles": 3, "tilesY": 3, "heights": b64.encode(vec![0u8; n * 4]), "materials": b64.encode(vec![0u8; n]),
        "palette": ["grassMedium"], "module": "glade", "created": "glade-1", "settings": { "tag": "Glade" },
        "curves": [{ "id": 1, "kind": "road" }], "things": [thing(1, 10.0), thing(2, 20.0)],
    })
}

/// The companion an export leaves: an area file of the working copy, and what the export left in the module (its tag, and the
/// two placeables).
fn companion() -> Vec<u8> {
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let place = |x: f32| json!({ "list": "Placeable List", "x": x, "y": 10.0, "bearing": 0.0, "rest": "r" });
    let parts = [
        ("manifest.json", json!({ "format": 1, "kind": "landscaper-area", "name": "glade", "made_by": "NWN Landscaper" })),
        ("area.json", working_copy()),
        (
            "exported.json",
            json!({ "format": 1, "settings": { "tag": "Glade" }, "atmosphere": {}, "things": { "1": place(10.0), "2": place(20.0) }, "others": 0 }),
        ),
    ];
    for (name, v) in parts {
        z.start_file(name, deflated).unwrap();
        z.write_all(v.to_string().as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// The module as the toolset saved it: the area `glade1` on the export's tileset, its tag changed, placeable 2 deleted and a
/// waypoint added; with the companion when `with`.
fn module(with: bool) -> Vec<u8> {
    let r = ResRef::from_str("glade1").unwrap();
    let mut m = mg_module::Module::new();
    let mut info = Gff::new(*b"IFO ");
    let mut entry = Struct::new(6);
    entry.set("Area_Name", Value::resref(r));
    info.root.set("Mod_Area_list", Value::List(vec![entry]));
    m.set_info(&info).unwrap();
    let mut are = Gff::new(*b"ARE ");
    are.root.set("Tileset", Value::resref(ResRef::from_str("glade").unwrap()));
    are.root.set("Tag", Value::String(b"Toolset".to_vec()));
    for (k, v) in [("Width", 3), ("Height", 3)] {
        are.root.set(k, Value::Int(v));
    }
    m.set_gff(ResKey { resref: r, restype: ResType::ARE }, &are).unwrap();
    let mut p1 = Struct::new(9);
    for (l, v) in [("X", 10.0), ("Y", 10.0), ("Z", 0.0), ("Bearing", 0.0)] {
        p1.set(l, Value::Float(v));
    }
    let mut mark = Struct::new(0);
    mark.set("Name", Value::String(b"ls_thing".to_vec()));
    mark.set("Type", Value::Dword(1));
    mark.set("Value", Value::Int(1));
    p1.set("VarTable", Value::List(vec![mark]));
    let mut wp = Struct::new(5);
    wp.set("Tag", Value::String(b"WP_TOOLSET".to_vec()));
    let mut git = Gff::new(*b"GIT ");
    git.root.set("Placeable List", Value::List(vec![p1]));
    git.root.set("WaypointList", Value::List(vec![wp]));
    m.set_gff(ResKey { resref: r, restype: ResType::GIT }, &git).unwrap();
    if with {
        m.set(ResKey { resref: r, restype: ResType::DAT }, companion());
    }
    m.to_archive_bytes().unwrap()
}

#[test]
fn a_module_with_the_editable_area_opens_it_with_the_toolsets_changes_and_one_without_is_imported() {
    let s = Server::start("open");
    assert_eq!(s.json("POST", "/api/upload?file=back.mod", &module(true)).0, 200);
    let (st, v) = s.json("POST", "/api/import?area=glade1&name=other&upload=back.mod", b"");
    assert_eq!(st, 200, "{v}");
    assert_eq!((v["broughtBack"].as_bool(), v["name"].as_str()), (Some(true), Some("glade")), "{v}");
    // The editable area, under its own name: its curve, the toolset's tag, placeable 2 gone, placeable 1 (whose entry isn't the one
    // the export wrote: the summary's hash is made up here) the toolset's now, and the note.
    let (st, a) = s.json("GET", "/api/area?name=glade", b"");
    assert_eq!(st, 200);
    assert_eq!(a["curves"][0]["kind"], "road");
    assert_eq!(a["settings"]["tag"], "Toolset");
    assert_eq!(a["things"].as_array().map(Vec::len), Some(0));
    assert_eq!(a["roundTrip"]["released"], json!([1]));
    assert_eq!(a["roundTrip"]["toolsetObjects"], 1);
    assert!(a["roundTrip"]["changes"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().contains("deleted")), "{a}");
    assert!(!s.root.join("xdg/landscaper/exports/other.import").exists(), "no tile import");
    // The module's area as it came back waits for the next export.
    assert!(s.root.join("xdg/landscaper/exports/glade.toolset/area.git").is_file());
    // The note put away.
    let (st, r) = s.json("POST", "/api/round-trip?name=glade", b"");
    assert_eq!((st, r["roundTrip"]["seen"].as_bool()), (200, Some(true)), "{r}");

    // Without the editable area beside it, and no area of the workspace's: the tile import (which needs the game's files).
    assert_eq!(s.json("POST", "/api/upload?file=plain.mod", &module(false)).0, 200);
    let (st, v) = s.json("POST", "/api/import?area=glade1&name=plain&upload=plain.mod", b"");
    assert_ne!(v["broughtBack"].as_bool(), Some(true), "{v}");
    assert_ne!(st, 200, "{v}");
}
