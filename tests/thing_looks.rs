// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the engine tells the editor of how a thing looks: a creature's bake in another look than its blueprint's, a model's flames.
//! Ignored by default, because it needs the game's files: `NWN_ROOT=<the game> cargo test --test thing_looks -- --ignored`.
//! It works in a scratch folder.

mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// `landscaper serve` over the game's files, and its scratch folder; stopped when dropped.
struct Server {
    child: Child,
    port: u16,
    root: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Server {
    fn start(tag: &str) -> Server {
        let game = std::env::var_os("NWN_ROOT").expect("NWN_ROOT: this test needs the game's files");
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("thing_looks-{tag}-{}", std::process::id()));
        for d in ["home/hak", "home/modules", "xdg", "web"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("web/index.html"), "editor").unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_landscaper"))
            .args(["serve", "--port", "0", "--web"])
            .env("LANDSCAPER_DEFAULT_SKIES", "off")
            .arg(root.join("web"))
            .env("NWN_ROOT", game)
            .env("NWN_HOME", root.join("home"))
            .env("XDG_DATA_HOME", root.join("xdg"))
            .env("HOME", &root)
            .env_remove("LANDSCAPER_MODULE_REPO")
            .env_remove("LANDSCAPER_DATA")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok);
        let port = lines
            .find_map(|l| l.split_once("http://127.0.0.1:").and_then(|(_, p)| p.split('/').next()?.trim().parse().ok()))
            .expect("the server printed no address");
        std::thread::spawn(move || lines.for_each(drop));
        Server { child, port, root }
    }

    fn get(&self, path: &str) -> serde_json::Value {
        let head = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Landscaper: 1\r\nConnection: close\r\n\r\n", self.port);
        let answer = common::exchange(self.port, &head, b"", Duration::from_secs(120));
        let at = answer.windows(4).position(|w| w == b"\r\n\r\n").expect("no answer") + 4;
        serde_json::from_slice(&answer[at..]).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test thing_looks -- --ignored"]
fn a_creature_is_baked_in_the_look_it_is_asked_in() {
    let s = Server::start("creature");
    // A cow, as itself and as row 37 (a white stag).
    let cow = s.get("/api/preview/creature?resref=nw_cow");
    let stag = s.get("/api/preview/creature?resref=nw_cow&look=37");
    assert_eq!((&cow["look"], &stag["look"]), (&serde_json::Value::Null, &37.into()));
    assert!(cow["key"].is_string() && stag["key"].is_string() && cow["key"] != stag["key"], "{cow} {stag}");
    assert_eq!(s.get("/api/preview/creature?resref=nw_cow&look=stag")["error"], "which look?");
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test thing_looks -- --ignored"]
fn a_model_says_what_burns_on_it_and_not_the_dust_it_breaks_into() {
    let s = Server::start("effects");
    let effects = |model: &str| {
        let e = s.get(&format!("/api/model/{model}"))["effects"].clone();
        let mut t: Vec<String> = e.as_array().into_iter().flatten().map(|e| e["texture"].as_str().unwrap().to_string()).collect();
        t.sort();
        t
    };
    assert_eq!(effects("plc_i06"), ["fxpa_flame00", "fxpa_smoke01"], "a campfire");
    assert_eq!(effects("plc_j03"), ["fxpa_flame00"], "a torch bracket");
    assert!(effects("plc_c05").is_empty(), "a boulder");
    let torch = s.get("/api/blueprint-model?kind=placeable&resref=plc_freetorch");
    assert_eq!(torch["model"], "plc_j03");
    assert!(torch["lamp"]["at"][2].as_f64().is_some_and(|z| z > 3.0), "its light is at its top: {torch}");
}
