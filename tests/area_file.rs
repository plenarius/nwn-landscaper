// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Area files (docs/TEAM-SERVER.md "Area files") from the outside: an area saved to a file on a builder's own Landscaper, then
//! opened on a team server, both real `landscaper serve`s on scratch data folders with no game files.
//!
//! - The file carries the textures the area paints with; the team's library adds the ones it lacks under "Brought in", with a
//!   line in the activity log, matches the ones it has, and gives a clashing one a new id rather than replace the library's.
//! - A name taken in the workspace is answered 409 with a free name, and never replaced unasked.
//! - An area imported from an existing area of the module needs the builder's assignment of it.
//! - An invitee can't save or open one in the workspace they are invited to.
//! - Only an admin takes a brought-in texture out of the library, and not while an area paints with it.
//! - What the engine doesn't read in an area (the editor's Draw curves) comes back as saved, and an area without them byte for
//!   byte.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Server {
    child: Child,
    port: u16,
    root: PathBuf,
    team: bool,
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

/// The body of a chunked response.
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

/// A PNG of `side` by `side` px, all `rgb`.
fn png(rgb: [u8; 3], side: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, side, side);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let data: Vec<u8> = (0..side * side).flat_map(|_| rgb).collect();
    e.write_header().unwrap().write_image_data(&data).unwrap();
    out
}

impl Server {
    /// A server on a scratch folder whose texture library holds `moss` of colour `moss` (none for `None`); a team server with
    /// `env` when `team`.
    fn start(tag: &str, team: bool, moss: Option<[u8; 3]>, env: &[(&str, &str)]) -> Server {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("area_file-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tex = root.join("xdg/landscaper/textures");
        std::fs::create_dir_all(&tex).unwrap();
        let catalog = match moss {
            Some(c) => {
                std::fs::write(tex.join("moss.png"), png(c, 16)).unwrap();
                std::fs::write(tex.join("moss_128.png"), png(c, 16)).unwrap();
                json!({ "textures": [{
                    "id": "moss", "name": "Moss", "category": "Grass", "source": "my pictures", "file": "moss.png", "render": "moss.png",
                    "swatch": "moss_128.png", "surface": 3, "edge": "broken", "size": [16, 16], "original": "moss.png",
                }] })
            }
            None => json!({}),
        };
        std::fs::write(tex.join("catalog.json"), catalog.to_string()).unwrap();
        std::fs::create_dir_all(root.join("web")).unwrap();
        std::fs::write(root.join("web/index.html"), "<!doctype html><title>t</title>").unwrap();
        for d in ["home", "nogame"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_landscaper"));
        cmd.args(["serve", "--port", "0", "--web"])
            .arg(root.join("web"))
            .env_clear()
            .env("LANDSCAPER_DEFAULT_SKIES", "off")
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", root.join("home"))
            .env("XDG_DATA_HOME", root.join("xdg"))
            .env("NWN_ROOT", root.join("nogame"))
            .env("NWN_HOME", root.join("nogame"))
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if team {
            cmd.arg("--team");
        }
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
        Server { child, port, root, team }
    }

    fn data(&self) -> PathBuf {
        self.root.join("xdg/landscaper")
    }

    /// A request (from `user` through the sign-in proxy, on a team server): status, headers in lower case and body.
    fn send(&self, user: &str, method: &str, target: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
        let host = if self.team { "landscaper.test".to_string() } else { format!("127.0.0.1:{}", self.port) };
        let who = if self.team { format!("X-Forwarded-User: {user}\r\n") } else { String::new() };
        let head = format!(
            "{method} {target} HTTP/1.1\r\nHost: {host}\r\nX-Landscaper: 1\r\n{who}Connection: close\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let out = common::exchange(self.port, &head, body, Duration::from_secs(60));
        let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(out.len());
        let head = String::from_utf8_lossy(&out[..split]).to_ascii_lowercase();
        let status = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        (status, head, out.get(split + 4..).unwrap_or_default().to_vec())
    }

    fn json(&self, user: &str, method: &str, target: &str, body: &[u8]) -> (u16, Value) {
        let (st, head, mut b) = self.send(user, method, target, body);
        if head.contains("transfer-encoding: chunked") {
            b = dechunk(&b);
        }
        (st, serde_json::from_slice(&b).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&b) })))
    }

    fn audit(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(self.data().join("audit")).into_iter().flatten().flatten() {
            out.extend(std::fs::read_to_string(e.path()).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap()));
        }
        out
    }

    fn catalog(&self) -> Vec<Value> {
        let c: Value = serde_json::from_slice(&std::fs::read(self.data().join("textures/catalog.json")).unwrap()).unwrap();
        c["textures"].as_array().cloned().unwrap_or_default()
    }
}

/// A 3 by 3 tile area called `name`, painted all over with `palette[0]` (49 x 49 samples).
fn area(name: &str, palette: &[&str]) -> Vec<u8> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let n = 49 * 49;
    json!({
        "name": name, "tiles": 3, "tilesY": 3, "heights": b64.encode(vec![0u8; n * 4]), "materials": b64.encode(vec![0u8; n]),
        "palette": palette, "module": name, "created": format!("{name}-1"),
        // (its underlay picture, which the file carries: one the area doesn't name stays behind)
        "underlay": { "x": 15, "y": 15, "w": 30, "h": 30, "angle": 0, "opacity": 0.6, "shown": true },
    })
    .to_string()
    .into_bytes()
}

/// A review service stand-in whose module has the areas `chess` and `bay`.
fn review() -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut byte = [0u8];
                while !head.ends_with(b"\r\n\r\n") && c.read(&mut byte).is_ok_and(|n| n == 1) {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head);
                let (status, body) = if head.split(' ').nth(1) == Some("/api/v1/areas/index") {
                    ("200 OK", r#"{"areas":[{"area":"chess","tag":"CHESS"},{"area":"bay","tag":"BAY"}]}"#)
                } else {
                    ("404 Not Found", "{}")
                };
                let _ = write!(
                    c,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    url
}

/// The area file of `name` (painting with `palette`) from a Landscaper on a builder's own computer whose `moss` is `moss`.
fn file_from_home(tag: &str, name: &str, palette: &[&str], moss: [u8; 3]) -> Vec<u8> {
    let home = Server::start(tag, false, Some(moss), &[]);
    let (st, b) = home.json("", "PUT", &format!("/api/save?name={name}&new=1"), &area(name, palette));
    assert_eq!(st, 200, "{b}");
    assert_eq!(home.send("", "PUT", &format!("/api/underlay?name={name}"), &png([9, 9, 9], 4)).0, 200);
    let (st, head, zip) = home.send("", "GET", &format!("/api/area-file?name={name}"), b"");
    assert_eq!(st, 200, "{}", String::from_utf8_lossy(&zip));
    assert!(head.contains(&format!("filename=\"{name}.lsarea\"")), "{head}");
    assert!(zip.starts_with(b"PK"));
    zip
}

#[test]
fn an_area_file_brings_its_textures_to_a_team_server_and_obeys_its_rules() {
    let url = review();
    let env = [
        ("LANDSCAPER_AUTH", "headers"),
        ("LANDSCAPER_ALLOWED_GROUPS", "*"),
        ("LANDSCAPER_ADMIN_USERS", "root"),
        ("LANDSCAPER_INSECURE", "1"),
        ("LANDSCAPER_REVIEW_URL", url.as_str()),
        ("LANDSCAPER_REVIEW_KEY", "k"),
    ];
    let team = Server::start("team", true, None, &env);
    let green = file_from_home("home-green", "glade", &["moss"], [0, 160, 0]);

    // bob opens it: the area, its underlay, and moss added to the team's library under "Brought in", with who and which area.
    let (st, v) = team.json("bob", "POST", "/api/area-file", &green);
    assert_eq!(st, 200, "{v}");
    assert!(v["notes"].to_string().contains("Brought in"), "{v}");
    let ws = team.data().join("workspaces/bob/areas");
    assert!(ws.join("glade.json").exists() && ws.join("glade.underlay").exists());
    let moss = team.catalog().into_iter().find(|e| e["id"] == "moss").expect("moss in the library");
    assert_eq!((moss["category"].as_str(), moss["brought"]["by"].as_str()), (Some("Brought in"), Some("bob")));
    let line = team.audit().into_iter().find(|l| l["action"] == "texture_brought").expect("an activity line");
    assert_eq!((line["user"].as_str(), line["area"].as_str()), (Some("bob"), Some("glade")));
    assert!(line["detail"].as_str().unwrap().contains("moss"), "{line}");

    // Again: the name is taken, so 409 with a free one, and nothing replaced.
    let before = std::fs::read(ws.join("glade.json")).unwrap();
    let (st, v) = team.json("bob", "POST", "/api/area-file", &green);
    assert_eq!((st, v["exists"].as_str(), v["free"].as_str()), (409, Some("glade"), Some("glade2")), "{v}");
    assert_eq!(std::fs::read(ws.join("glade.json")).unwrap(), before);
    // Under the free name: the library's moss is the same picture, so nothing is added.
    let (st, v) = team.json("bob", "POST", "/api/area-file?as=glade2", &green);
    assert_eq!(st, 200, "{v}");
    let saved: Value = serde_json::from_slice(&std::fs::read(ws.join("glade2.json")).unwrap()).unwrap();
    assert_eq!((saved["name"].as_str(), saved["palette"][0].as_str()), (Some("glade2"), Some("moss")));
    assert_eq!(team.catalog().len(), 1);
    // Or replacing it, asked for.
    assert_eq!(team.json("bob", "POST", "/api/area-file?replace=1", &green).0, 200);

    // Another builder's moss, another picture: added under a new id, the area repainted with that, the library's moss untouched.
    let red = file_from_home("home-red", "heath", &["moss"], [200, 0, 0]);
    let (st, v) = team.json("carol", "POST", "/api/area-file", &red);
    assert_eq!(st, 200, "{v}");
    let saved: Value = serde_json::from_slice(&std::fs::read(team.data().join("workspaces/carol/areas/heath.json")).unwrap()).unwrap();
    assert_eq!(saved["palette"][0].as_str(), Some("moss2"), "{v}");
    assert_eq!(team.catalog().into_iter().find(|e| e["id"] == "moss").unwrap()["brought"]["by"].as_str(), Some("bob"));

    // A new area may not take the name of an existing area of the module.
    let (st, v) = team.json("bob", "POST", "/api/area-file?as=chess", &green);
    assert_eq!(st, 403, "{v}");

    // An area imported from the module's chess needs bob's assignment of chess.
    let mut imported = area("chs", &["@import:chs", "moss"]);
    let zip = {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("manifest.json", o).unwrap();
        z.write_all(br#"{"format":1,"textures":[],"imports":[{"name":"chs","area":"chess","from":"chess"}]}"#).unwrap();
        z.start_file("area.json", o).unwrap();
        z.write_all(&std::mem::take(&mut imported)).unwrap();
        z.finish().unwrap().into_inner()
    };
    let (st, v) = team.json("bob", "POST", "/api/area-file", &zip);
    assert_eq!(st, 403, "{v}");
    assert!(v["error"].as_str().unwrap().contains("chess isn't assigned to you"), "{v}");
    assert!(!team.data().join("workspaces/bob/areas/chs.json").exists() && !team.data().join("workspaces/bob/exports/chs.import").exists());
    assert!(team.audit().iter().any(|l| l["action"] == "area_file_open" && l["ok"] == false && l["user"] == "bob"));
    // With the assignment and chess imported as chs already, it opens on that import.
    let import = team.data().join("workspaces/bob/exports/chs.import");
    std::fs::create_dir_all(&import).unwrap();
    std::fs::write(import.join("source.json"), r#"{"area":"chess","by":"bob","at":1}"#).unwrap();
    assert_eq!(team.json("root", "POST", "/api/assignments?user=bob&area=chess", b"").0, 200);
    let (st, v) = team.json("bob", "POST", "/api/area-file?replace=1", &zip);
    assert_eq!(st, 200, "{v}");

    // An invitee can't save or open one in the workspace they are invited to.
    assert_eq!(team.json("bob", "POST", "/api/invites?area=glade&user=dave", b"").0, 200);
    assert_eq!(team.json("dave", "GET", "/api/area-file?name=glade&in=bob", b"").0, 403);
    assert_eq!(team.json("dave", "POST", "/api/area-file?in=bob&as=other", &green).0, 403);
    assert!(!team.data().join("workspaces/bob/areas/other.json").exists());

    // Taking a brought-in texture out: an admin's only, and not while an area paints with it.
    assert_eq!(team.json("bob", "POST", "/api/textures/brought/remove?id=moss", b"").0, 403);
    let (st, v) = team.json("root", "POST", "/api/textures/brought/remove?id=moss", b"");
    assert_eq!(st, 409, "{v}");
    assert!(v["areas"].to_string().contains("bob: glade"), "{v}");
    let (_, listed) = team.json("root", "GET", "/api/textures/packs", b"");
    assert_eq!(listed["brought"].as_array().map(Vec::len), Some(2), "{listed}");
}

#[test]
fn a_damaged_or_hostile_file_writes_nothing() {
    let env = [("LANDSCAPER_AUTH", "headers"), ("LANDSCAPER_ALLOWED_GROUPS", "*"), ("LANDSCAPER_INSECURE", "1")];
    let team = Server::start("hostile", true, None, &env);
    let zip = |name: &str| {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("manifest.json", o).unwrap();
        z.write_all(br#"{"format":1,"textures":[]}"#).unwrap();
        z.start_file("area.json", o).unwrap();
        z.write_all(&area("evil", &["grassMedium"])).unwrap();
        z.start_file(name, o).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap().into_inner()
    };
    for bad in ["../../../escape", "textures/../../evil.png", "areas/evil.json"] {
        let (st, v) = team.json("bob", "POST", "/api/area-file", &zip(bad));
        assert_eq!(st, 400, "{bad}: {v}");
    }
    let (st, v) = team.json("bob", "POST", "/api/area-file?as=..%2Fx", &area("evil", &["grassMedium"]));
    assert_eq!(st, 400, "{v}");
    assert!(!team.data().join("workspaces/bob/areas/evil.json").exists());
    assert!(!team.root.join("escape").exists() && !team.data().join("evil.png").exists());
    // A plain area JSON opens, as the browser's downloads do.
    let (st, v) = team.json("bob", "POST", "/api/area-file", &area("plain", &["grassMedium"]));
    assert_eq!(st, 200, "{v}");
    assert!(v["notes"].to_string().contains("grassMedium"), "the library hasn't got it: {v}");
}

#[test]
fn an_area_keeps_its_draw_curves_through_save_open_and_its_area_file() {
    let s = Server::start("curves", false, None, &[]);
    let load = |name: &str| {
        let (st, _, b) = s.send("", "GET", &format!("/api/area?name={name}"), b"");
        assert_eq!(st, 200, "{}", String::from_utf8_lossy(&b));
        b
    };
    // An area from before curves: as saved, byte for byte.
    let plain = area("plain", &["grassMedium"]);
    assert_eq!(s.json("", "PUT", "/api/save?name=plain&new=1", &plain).0, 200);
    assert!(load("plain") == plain);
    // One with a road (nwn-landscaper-web roads.js): the same.
    let mut v: Value = serde_json::from_slice(&area("road", &["grassMedium", "cobble"])).unwrap();
    v["curves"] = json!([{ "id": 1, "featureKind": "road", "anchors": [{ "x": 1.5, "y": 2.25, "out": { "x": 2.0, "y": 0.0 } },
        { "x": 20.125, "y": 9.0 }], "width": 4, "texture": "cobble", "runs": [[52, 3, 0, 0, 1], [101, 4, 0, 0, 1]] }]);
    v["nextCurveId"] = 2.into();
    let road = v.to_string().into_bytes();
    assert_eq!(s.json("", "PUT", "/api/save?name=road&new=1", &road).0, 200);
    assert!(load("road") == road);
    // Carried in its area file and opened under another name: the curves come with it.
    let (st, _, zip) = s.send("", "GET", "/api/area-file?name=road", b"");
    assert_eq!(st, 200);
    let (st, b) = s.json("", "POST", "/api/area-file?as=road2", &zip);
    assert_eq!(st, 200, "{b}");
    let opened: Value = serde_json::from_slice(&load("road2")).unwrap();
    assert_eq!(opened["curves"], v["curves"]);
    assert_eq!(opened["nextCurveId"], 2);
}

/// Area `name` painting every texture of `palette` (each sample the next one).
fn painted(name: &str, palette: &[&str]) -> Vec<u8> {
    use base64::Engine;
    let mut v: Value = serde_json::from_slice(&area(name, palette)).unwrap();
    let k = palette.len();
    v["materials"] = base64::engine::general_purpose::STANDARD.encode((0..49 * 49).map(|i| (i % k) as u8).collect::<Vec<u8>>()).into();
    v.to_string().into_bytes()
}

/// An area file holding `area` and the textures `carried`, as (id, picture).
fn file_with(area: &[u8], carried: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let textures: Vec<Value> = carried
        .iter()
        .map(|(id, _)| json!({ "id": id, "name": id, "category": "Rock", "surface": 4, "file": format!("textures/{id}.png") }))
        .collect();
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("manifest.json", o).unwrap();
    z.write_all(json!({ "format": 1, "textures": textures }).to_string().as_bytes()).unwrap();
    z.start_file("area.json", o).unwrap();
    z.write_all(area).unwrap();
    for (id, p) in carried {
        z.start_file(format!("textures/{id}.png"), o).unwrap();
        z.write_all(p).unwrap();
    }
    z.finish().unwrap().into_inner()
}

impl Server {
    /// Puts the starter set's `rockGrey` in the library as a picture of the team's own (`rgb`), as a curated library may hold it.
    fn own_rock_grey(&self, rgb: [u8; 3]) {
        let tex = self.data().join("textures");
        std::fs::write(tex.join("rockGrey.png"), png(rgb, 16)).unwrap();
        std::fs::write(tex.join("rockGrey_128.png"), png(rgb, 16)).unwrap();
        let mut c: Value = serde_json::from_slice(&std::fs::read(tex.join("catalog.json")).unwrap()).unwrap();
        c["textures"].as_array_mut().unwrap().push(json!({
            "id": "rockGrey", "name": "Grey rock", "category": "Rock", "source": "ours", "file": "rockGrey.png", "render": "rockGrey.png",
            "swatch": "rockGrey_128.png", "surface": 4, "edge": "broken", "size": [16, 16], "original": "rockGrey.png",
        }));
        std::fs::write(tex.join("catalog.json"), c.to_string()).unwrap();
    }

    fn saved(&self, user: &str, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.data().join(format!("workspaces/{user}/areas/{name}.json"))).unwrap()).unwrap()
    }
}

const TEAM: [(&str, &str); 3] = [("LANDSCAPER_AUTH", "headers"), ("LANDSCAPER_ALLOWED_GROUPS", "*"), ("LANDSCAPER_INSECURE", "1")];

#[test]
fn a_starter_texture_the_library_lacks_is_named_where_there_is_no_game_to_make_it() {
    let mut env = TEAM.to_vec();
    env.push(("LANDSCAPER_GAME", "none"));
    let team = Server::start("starter-nogame", true, Some([0, 160, 0]), &env);
    team.own_rock_grey([90, 90, 90]);
    let grey = std::fs::read(team.data().join("textures/rockGrey.png")).unwrap();
    let file = file_with(&painted("cliff", &["rockPale", "rockGrey"]), &[]);

    // No game: rockPale is named, and why it wasn't made; the library's own rockGrey is used as it is.
    let (st, v) = team.json("bob", "POST", "/api/area-file", &file);
    assert_eq!(st, 200, "{v}");
    let notes = v["notes"].to_string();
    assert!(notes.contains("neither the file nor the library has: rockPale."), "{v}");
    assert!(notes.contains("The starter set's rockPale wasn't made from the game: this Landscaper has none of the game's files"), "{v}");
    assert!(team.catalog().iter().all(|e| e["id"] != "rockPale"));
    assert_eq!(std::fs::read(team.data().join("textures/rockGrey.png")).unwrap(), grey);
    assert!(!team.audit().iter().any(|l| l["action"] == "texture_starter"));

    // A file carrying its own rockPale (the builder's picture in its place) brings that in, as before: under a new id, as a
    // starter id is never taken, and nothing is made from the game.
    let carried = file_with(&painted("crag", &["rockPale"]), &[("rockPale", png([200, 0, 0], 8))]);
    let (st, v) = team.json("bob", "POST", "/api/area-file", &carried);
    assert_eq!(st, 200, "{v}");
    assert!(!v["notes"].to_string().contains("neither") && !v["notes"].to_string().contains("starter set"), "{v}");
    assert_eq!(team.saved("bob", "crag")["palette"][0].as_str(), Some("rockPale2"));
    assert!(team.catalog().iter().any(|e| e["id"] == "rockPale2" && e["category"] == "Brought in"));

    // A game set but not readable: named likewise, with what went wrong.
    let unreadable = Server::start("starter-badgame", true, Some([0, 160, 0]), &TEAM);
    unreadable.own_rock_grey([90, 90, 90]);
    let (st, v) = unreadable.json("bob", "POST", "/api/area-file", &file);
    assert_eq!(st, 200, "{v}");
    assert!(v["notes"].to_string().contains("rockPale wasn't made from the game: the game's files couldn't be read here"), "{v}");
    assert!(unreadable.catalog().iter().all(|e| e["id"] != "rockPale"));
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test area_file -- --ignored"]
fn a_starter_texture_the_library_lacks_is_made_from_the_game_where_the_file_opens() {
    let game = std::env::var("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
    let mut env = TEAM.to_vec();
    env.push(("NWN_ROOT", game.as_str()));
    let team = Server::start("starter-game", true, Some([0, 160, 0]), &env);
    team.own_rock_grey([90, 90, 90]);
    let grey = std::fs::read(team.data().join("textures/rockGrey.png")).unwrap();

    // A file saved where the library has rockPale from the game carries none of it; the team's library lacks it, so it's made.
    let file = file_with(&painted("cliff", &["rockPale", "rockGrey"]), &[]);
    let (st, v) = team.json("bob", "POST", "/api/area-file", &file);
    assert_eq!(st, 200, "{v}");
    let notes = v["notes"].to_string();
    assert!(notes.contains("Added to the texture library, made from the game's files as the starter set makes them: rockPale."), "{v}");
    assert!(!notes.contains("neither") && !notes.contains("wasn't made"), "{v}");
    assert_eq!(team.saved("bob", "cliff")["palette"], json!(["rockPale", "rockGrey"]));
    let made = team.catalog().into_iter().find(|e| e["id"] == "rockPale").expect("rockPale in the library");
    assert_eq!((made["original"].as_str(), made["category"].as_str()), (Some("game:ttf02_stone06"), Some("Rock")), "{made}");
    assert!(made.get("brought").is_none(), "the starter set's, not brought in: {made}");
    // The library's own rockGrey is untouched.
    assert_eq!(std::fs::read(team.data().join("textures/rockGrey.png")).unwrap(), grey);
    let line = team.audit().into_iter().find(|l| l["action"] == "texture_starter").expect("an activity line");
    assert_eq!((line["user"].as_str(), line["area"].as_str(), line["ok"].as_bool()), (Some("bob"), Some("cliff"), Some(true)), "{line}");
    assert!(line["detail"].as_str().unwrap().contains("rockPale"), "{line}");

    // Its picture is the starter set's: the same as `landscaper textures add` makes from rockPale's line of the starter list.
    let list: Value = serde_json::from_str(include_str!("../src/starter_textures.json")).unwrap();
    let line = list["textures"].as_array().unwrap().iter().find(|t| t["id"] == "rockPale").unwrap().clone();
    let scratch = team.root.join("add");
    std::fs::create_dir_all(&scratch).unwrap();
    std::fs::write(scratch.join("list.json"), json!({ "textures": [line] }).to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
        .args(["textures", "add"])
        .arg(scratch.join("list.json"))
        .env("XDG_DATA_HOME", &scratch)
        .env("HOME", &scratch)
        .env("NWN_ROOT", &game)
        .env("NWN_HOME", team.root.join("nogame"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    for f in ["rockPale.png", "rockPale_128.png"] {
        let theirs = std::fs::read(scratch.join("landscaper/textures").join(f)).unwrap();
        assert!(std::fs::read(team.data().join("textures").join(f)).unwrap() == theirs, "{f} differs from the starter set's");
    }
}
