// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The world map's download (docs/DESIGN-world.md, "One download") through a real server on a scratch data and user folder, with a
//! module of the game's: `NWN_ROOT=<the game> cargo test --release --test world_download -- --ignored`.

mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};

const MODULE: &str = "module=Chapter2.nwm";
/// The area worked on, one it is led to, and one that only the map changes.
const WORKED: &str = "east_road";
const OTHER: &str = "map_m2q5new";
const APART: &str = "a08_barracks";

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

fn start() -> Server {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("world_download-{}", std::process::id()));
    for d in ["web", "home", "user/modules", "user/hak"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("web/index.html"), "<!doctype html><title>t</title>").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_landscaper"))
        .args(["serve", "--port", "0", "--web"])
        .arg(root.join("web"))
        .arg("--user")
        .arg(root.join("user"))
        .env("LANDSCAPER_DEFAULT_SKIES", "off")
        .env("HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("xdg"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start landscaper serve");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let port = lines
        .by_ref()
        .map_while(Result::ok)
        .find_map(|l| l.split_once("http://127.0.0.1:").and_then(|(_, r)| r.split('/').next()?.parse().ok()))
        .expect("the server printed no address");
    std::thread::spawn(move || lines.for_each(drop));
    Server { child, port, root }
}

impl Server {
    fn bytes(&self, method: &str, target: &str, body: &[u8]) -> Vec<u8> {
        let head = format!(
            "{method} {target} HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nX-Landscaper: 1\r\nContent-Length: {}\r\n\r\n",
            self.port,
            body.len()
        );
        let out = common::exchange(self.port, &head, body, Duration::from_secs(300));
        let split = out.windows(4).position(|w| w == b"\r\n\r\n").expect("an answer");
        let status = String::from_utf8_lossy(&out[..split]).split(' ').nth(1).unwrap_or_default().to_string();
        assert!(status.starts_with('2'), "{method} {target}: {status} {:.600}", String::from_utf8_lossy(&out[split..]));
        out[split + 4..].to_vec()
    }

    fn ask(&self, method: &str, target: &str, body: &Value) -> Value {
        let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
        serde_json::from_slice(&self.bytes(method, target, &body)).unwrap()
    }

    /// Makes the module, and answers what was made.
    fn make(&self) -> Value {
        self.ask("POST", &format!("/api/world/make?{MODULE}&areas={WORKED}"), &Value::Null);
        let started = Instant::now();
        loop {
            let job = self.ask("GET", "/api/export/job", &Value::Null);
            if job["running"] == false {
                assert!(job["error"].is_null(), "{job}");
                return job["result"].clone();
            }
            assert!(started.elapsed() < Duration::from_secs(900), "still at it: {job}");
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// The ways from area `r` of the world `w`.
fn ways<'a>(w: &'a Value, r: &str) -> Vec<&'a Value> {
    w["ways"].as_array().unwrap().iter().filter(|x| x["from"] == r).collect()
}

/// Where the exit `tag` of area `r` of the world `w` leads.
fn leads(w: &Value, r: &str, tag: &Value) -> String {
    ways(w, r).iter().find(|x| x["tag"] == *tag).and_then(|x| x["to"].as_str()).unwrap_or_default().to_string()
}

/// Every sample of an area's ground a metre and a half higher.
fn raised(heights: &Value) -> Value {
    let b64 = base64::engine::general_purpose::STANDARD;
    let bytes = b64.decode(heights.as_str().unwrap()).unwrap();
    let up = |c: &[u8; 4]| (f32::from_le_bytes(*c) + 1.5).to_le_bytes();
    b64.encode(bytes.as_chunks::<4>().0.iter().flat_map(up).collect::<Vec<u8>>()).into()
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --release --test world_download -- --ignored"]
fn both_sides_of_a_join_with_an_area_worked_on_are_in_the_download_or_neither_is() {
    let s = start();
    let world = format!("/api/world?{MODULE}");
    let w = s.ask("GET", &world, &Value::Null);
    let middle = |r: &str| [0, 1].map(|i| w["areas"][r]["size"][i].as_f64().unwrap() / 2.0);

    // The area's ground is raised in the editor.
    s.ask("POST", &format!("/api/import?name=myroad&{MODULE}&area={WORKED}"), &Value::Null);
    let mut mine = s.ask("GET", "/api/area?name=myroad", &Value::Null);
    mine["heights"] = raised(&mine["heights"]);
    s.ask("PUT", "/api/save?name=myroad&replace=1", &mine);

    // On the map an exit of it is joined to another area, one of a third area is led there, and it gets a captain.
    let exit = |r: &str| ways(&w, r).into_iter().find(|x| x["kind"] == "door").unwrap().clone();
    let [out, back, apart] = [WORKED, OTHER, APART].map(exit);
    let change = |step: &str, ask: Value| {
        let mut made = s.ask("POST", &format!("/api/world/{step}?{MODULE}"), &ask);
        let base = made.as_object_mut().unwrap().remove("version").unwrap();
        let mut file = s.ask("GET", &world, &Value::Null)["world"].take();
        if file.is_null() {
            file = json!({ "format": "nwn-world", "version": 1 });
        }
        file.as_object_mut().unwrap().extend(made.as_object().unwrap().clone());
        s.ask("PUT", &format!("{world}&base={}", base.as_str().unwrap()), &file)
    };
    let side = |x: &Value| json!({ "kind": x["kind"], "n": x["n"] });
    let led = |from: &str, x: &Value, back: Value| json!({ "area": from, "kind": x["kind"], "n": x["n"], "into": OTHER, "land": { "at": middle(OTHER) }, "back": back });
    change("lead", led(WORKED, &out, side(&back)));
    change("lead", led(APART, &apart, Value::Null));
    let captain = json!({ "new": { "at": middle(WORKED), "name": "Old Salt", "gold": 50 } });
    let ask = json!({ "area": WORKED, "into": OTHER, "mode": "ship", "by": captain, "land": { "at": middle(OTHER) }, "says": "Off." });
    let waiting = change("route", ask);
    assert_eq!(waiting["world"]["exits"].as_array().unwrap().len(), 3);

    let made = s.make();
    assert_eq!(made["areas"], json!([APART, WORKED, OTHER]), "{made}");
    assert!(made["left"] == json!([]) && made["problems"] == json!([]), "{made}");
    let copy = || s.ask("GET", "/api/world?module=Chapter2_world.mod", &Value::Null);
    let c = copy();
    assert!(c["changes"] == json!([]) && c["routes"] == json!([]), "what waits for the module waits for the copy too");
    assert_eq!([leads(&c, WORKED, &out["tag"]), leads(&c, OTHER, &back["tag"]), leads(&c, APART, &apart["tag"])], [OTHER, WORKED, OTHER]);
    assert!(ways(&c, WORKED).iter().any(|x| x["who"] == "Old Salt" && x["to"] == OTHER), "the captain isn't in it");
    // The captain stands on the ground as it was raised.
    let stood = waiting["world"]["people"][0]["z"].as_f64().unwrap();
    let m = mg_module::Module::open(&s.root.join("user/modules/Chapter2_world.mod")).unwrap();
    let git = mg_resman::ResKey::new(mg_core::ResRef::from_str(WORKED).unwrap(), mg_core::ResType::GIT);
    let git = m.gff(&git).unwrap().unwrap();
    let stands = git.root.list("Creature List").unwrap().iter().find(|x| x.string("Tag") == Some(&b"wb_ship_1"[..])).unwrap();
    let z = f64::from(stands.float("ZPosition").unwrap());
    assert!((z - stood - 1.5).abs() < 0.05, "{z} on ground that was at {stood}");
    let zip = s.bytes("GET", &format!("/api/world/download?{MODULE}"), b"");
    for name in ["modules/Chapter2_world.mod", "hak/myroad.hak"] {
        assert!(zip.windows(name.len()).any(|w| w == name.as_bytes()), "{name} isn't in the download");
    }

    // When that area can't be exported, neither side of its join is changed and both wait; the other change goes in.
    let file = s.root.join("xdg/landscaper/areas/myroad.json");
    mine["tiles"] = json!(2);
    std::fs::write(&file, mine.to_string()).unwrap();
    let made = s.make();
    assert_eq!(made["areas"], json!([APART, OTHER]), "{made}");
    let left: Vec<_> =
        made["left"].as_array().unwrap().iter().map(|l| (l["kind"].as_str().unwrap(), l["area"].as_str().unwrap())).collect();
    assert_eq!(left, [("area", WORKED), ("exit", WORKED), ("exit", OTHER), ("route", WORKED)]);
    let c = copy();
    let sides = [leads(&c, WORKED, &out["tag"]), leads(&c, OTHER, &back["tag"])];
    assert_eq!(sides, [&out, &back].map(|x| x["to"].as_str().unwrap()), "a side of the join was changed");
    assert_eq!(leads(&c, APART, &apart["tag"]), OTHER);
    assert_eq!(s.ask("GET", &world, &Value::Null)["world"], waiting["world"], "the changes don't wait any more");
}
