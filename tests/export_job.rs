// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's export as a job (`/api/export/job`): answered at once, its progress asked for until it ends, with an estimate
//! made before the tiles start that counts the tiles a past export keeps; and cancelled, it leaves nothing installed. Ignored by
//! default, as it needs the game's files: `NWN_ROOT=<the game> cargo test --test export_job -- --ignored`. It works in scratch
//! folders.

mod common;

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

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
        .env("LANDSCAPER_DEFAULT_SKIES", "off")
        .arg(root.join("web"))
        .env("NWN_ROOT", game)
        .env("NWN_HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("HOME", root)
        .env_remove("LANDSCAPER_MODULE_REPO")
        .env("LANDSCAPER_LOG", "1")
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(root.join("serve.log")).unwrap())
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

/// `method` `target` with `body`: the answer's status and JSON.
fn ask(s: &Server, method: &str, target: &str, body: &[u8]) -> (u16, serde_json::Value) {
    ask_within(s, method, target, body, Duration::from_secs(60))
}

/// How long the 32 tile path check may take to answer: it took 201 to 219 s in a debug build on a slow machine (8 cores at
/// about a third of a desktop's speed a thread), so 600 s leaves room for a slower one and still ends a hung test.
const CHECK_WAIT: Duration = Duration::from_secs(600);

/// [`ask`], waiting at most `wait` for the answer.
fn ask_within(s: &Server, method: &str, target: &str, body: &[u8], wait: Duration) -> (u16, serde_json::Value) {
    let host = format!("127.0.0.1:{}", s.port);
    let head = format!(
        "{method} {target} HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nX-Landscaper: 1\r\nConnection: close\r\n\
         Content-Length: {}\r\n\r\n",
        body.len()
    );
    let out = String::from_utf8(common::exchange(s.port, &head, body, wait)).unwrap();
    let (head, json) = out.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (status, serde_json::from_str(json).unwrap_or_else(|_| json.into()))
}

/// Area `name`, `tiles` a side, rolling, painted in stripes of two textures and its ground baked (so every tile has a ground of
/// its own to bake), as the editor sends it: its query string and body.
fn area(name: &str, tiles: usize) -> (String, Vec<u8>) {
    let n = tiles * 16 + 1;
    let mut body: Vec<u8> = (0..n * n).flat_map(|k| (((k % n) as f32 * 0.21).sin() * 2.0 + 4.0).to_le_bytes()).collect();
    body.extend((0..n * n).map(|k| u8::from((k % n) / 5 % 2 == 1)));
    body.extend(serde_json::json!({ "palette": ["grassMedium", "dirt"], "export": { "ground": "baked" } }).to_string().into_bytes());
    (format!("/api/export/job?name={name}&tiles={tiles}"), body)
}

/// Starts the export job of area `name` and asks for its progress until it ends: its last answer, and every progress seen.
fn follow(s: &Server, name: &str, tiles: usize, cancel: bool) -> (serde_json::Value, Vec<serde_json::Value>) {
    let (target, body) = area(name, tiles);
    let (status, job) = ask(s, "POST", &target, &body);
    assert_eq!(status, 202, "{job}");
    assert_eq!(job["running"], true, "{job}");
    if cancel {
        let (status, answer) = ask(s, "POST", "/api/export/job/cancel", b"");
        assert_eq!(status, 200, "{answer}");
    }
    let mut seen = Vec::new();
    let started = Instant::now();
    loop {
        let (status, job) = ask(s, "GET", "/api/export/job", b"");
        assert_eq!(status, 200, "{job}");
        seen.push(job["progress"].clone());
        if job["running"] == false {
            return (job, seen);
        }
        assert!(started.elapsed() < Duration::from_secs(900), "the export didn't end");
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test export_job -- --ignored"]
fn an_export_job_estimates_its_time_counts_kept_tiles_and_can_be_cancelled() {
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("export_job-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let s = start(&root);
    // Nothing kept yet: an estimate as the tiles start, none of them cached, and the report at the end.
    let (job, seen) = follow(&s, "jobs", 4, false);
    assert_eq!(job["error"], serde_json::Value::Null, "{job}");
    assert!(job["result"]["routes"].is_object(), "{job}");
    let p = &job["progress"];
    assert_eq!(
        (p["step"].as_str(), p["done"].as_u64(), p["total"].as_u64(), p["cached"].as_u64()),
        (Some("done"), Some(16), Some(16), Some(0))
    );
    assert!(p["estimate"].as_f64().is_some_and(|e| e > 0.0), "{p}");
    assert!(seen.iter().any(|p| p["step"] == "tiles" && p["left"].is_number()), "{seen:?}");
    // What it measured is kept for the next estimate.
    let speed: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("xdg/landscaper/export-speed.json")).unwrap()).unwrap();
    assert!(speed["bake"].as_f64().is_some_and(|b| b > 0.0), "{speed}");
    // The same again: every tile's ground and shadows kept.
    let (job, _) = follow(&s, "jobs", 4, false);
    assert_eq!(job["progress"]["cached"], 16, "{job}");
    // Cancelled at once: it stops, says so, and installs nothing.
    let (job, _) = follow(&s, "jobc", 12, true);
    assert_eq!(job["cancelled"], true, "{job}");
    assert!(job["error"].as_str().is_some_and(|e| e.contains("cancelled")), "{job}");
    assert!(!root.join("home/modules/jobc.mod").exists());
    assert!(!root.join("home/hak/jobc.hak").exists());
    drop(s);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test export_job -- --ignored"]
fn an_export_posted_during_a_check_says_what_it_waits_for_then_finishes() {
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("export_wait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let s = start(&root);
    let (target, body) = area("held", 32);
    let target = target.replace("/api/export/job", "/api/check");
    std::thread::scope(|scope| {
        let check = scope.spawn(|| ask_within(&s, "POST", &target, &body, CHECK_WAIT));
        // (once its request is in, the check has the engine's turn: a 32 tile check takes a while)
        let posted = Instant::now();
        while !std::fs::read_to_string(root.join("serve.log")).unwrap_or_default().contains("POST /api/check?name=held") {
            assert!(posted.elapsed() < Duration::from_secs(60), "the check wasn't asked for");
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(300));
        // While it runs, the editor's other requests are answered at once: a job's status, a live session's, a save.
        let save = br#"{"name":"quick","tiles":4,"heights":""}"#;
        for (method, target, body) in
            [("GET", "/api/export/job", &b""[..]), ("GET", "/api/session?area=held", b""), ("POST", "/api/save?name=quick", save)]
        {
            let asked = Instant::now();
            let (status, answer) = ask(&s, method, target, body);
            assert_eq!(status, 200, "{method} {target}: {answer}");
            assert!(asked.elapsed() < Duration::from_secs(1), "{method} {target} took {:?} during the check", asked.elapsed());
        }
        assert!(!check.is_finished(), "the check ended before the requests: they show nothing");
        let (job, seen) = follow(&s, "jobw", 4, false);
        let (status, report) = check.join().unwrap();
        assert_eq!(status, 200, "{report}");
        // Its first answers say it waits behind the check, and for how long; then it runs to the end.
        assert_eq!(seen[0]["step"], "waiting", "{seen:?}");
        assert_eq!(seen[0]["waiting_on"], "the path check of held", "{seen:?}");
        assert!(seen[0]["waiting_on_for"].as_f64().is_some_and(|t| t > 0.0), "{seen:?}");
        // (Its polls are answered while the check runs: they used to wait behind it.)
        assert!(seen.iter().filter(|p| p["step"] == "waiting").count() >= 3, "{seen:?}");
        // The shared hak (a fresh data folder's) is a step of its own.
        assert!(seen.iter().any(|p| p["step"] == "textures"), "{seen:?}");
        assert!(seen.iter().any(|p| p["step"] == "tiles" && p["step_for"].is_number()), "{seen:?}");
        assert_eq!((job["error"].clone(), job["progress"]["step"].clone()), (serde_json::Value::Null, "done".into()), "{job}");
    });
    drop(s);
    // The log puts the wait and the export's steps in order, with the time.
    let log = std::fs::read_to_string(root.join("serve.log")).unwrap();
    let at = |what: &str| log.lines().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what:?} in the log:\n{log}"));
    let waits = at("the export of jobw waits for its turn behind the path check of held (for ");
    let turn = at("the export of jobw takes its turn after waiting ");
    let (preparing, done) = (at("export: preparing at "), at("export: done at "));
    let textures = at("export: textures at ");
    assert!(waits < turn && turn < preparing && preparing < textures && textures < done, "{log}");
    assert!(log.lines().nth(waits).unwrap().split(' ').next().is_some_and(|t| t.ends_with('Z') && t.len() == 13), "{log}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test export_job -- --ignored"]
fn a_drawn_waterfall_reaches_the_tile_models() {
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("export_fall-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let s = start(&root);
    // 3 by 3 tiles, no water: high ground to y = 13 m, a cliff down to level ground from y = 17 m; a fall drawn along its top.
    let n = 3 * 16 + 1;
    let ground = |y: f32| {
        if y <= 13.0 {
            8.0
        } else if y >= 17.0 {
            2.0
        } else {
            8.0 - (y - 13.0) * 1.5
        }
    };
    let mut body: Vec<u8> = (0..n * n).flat_map(|k| ground((k / n) as f32 * 0.625).to_le_bytes()).collect();
    body.extend(std::iter::repeat_n(0u8, n * n));
    let lip = [[6.0, 12.5], [24.0, 12.5]];
    body.extend(
        serde_json::json!({ "palette": ["grassMedium"], "falls": [{ "height": 0, "lip": lip, "sound": true }] }).to_string().into_bytes(),
    );
    let (status, job) = ask(&s, "POST", "/api/export/job?name=dfall&tiles=3", &body);
    assert_eq!(status, 202, "{job}");
    let started = Instant::now();
    let job = loop {
        let (_, job) = ask(&s, "GET", "/api/export/job", b"");
        if job["running"] == false {
            break job;
        }
        assert!(started.elapsed() < Duration::from_secs(900), "the export didn't end");
        std::thread::sleep(Duration::from_millis(250));
    };
    assert_eq!(job["error"], serde_json::Value::Null, "{job}");
    // Each tile model's curtain: its columns are ROWS points down, so its vertices over the faces of one column count them.
    let hak = std::fs::read(root.join("home/hak/dfall.hak")).unwrap();
    let erf = mg_erf::Erf::read(&hak).unwrap();
    let mut tiles = 0;
    let mut tops = std::collections::BTreeSet::new();
    for e in erf.entries.iter().filter(|e| e.filename().to_ascii_lowercase().ends_with(".mdl")) {
        let text = mg_mdl::decompile(&erf.data(e).unwrap()).unwrap();
        let Some(node) = text.split("node trimesh ").skip(1).find(|n| n.lines().next().is_some_and(|l| l.trim().ends_with("_fall"))) else {
            continue;
        };
        tiles += 1;
        // (the lip's points: the curtain's highest vertices, by where they stand along the lip, x to the decimetre in the tile)
        let lines: Vec<&str> = node.lines().map(str::trim).collect();
        let at = lines.iter().position(|l| l.starts_with("verts ")).expect("verts");
        let count: usize = lines[at]["verts ".len()..].trim().parse().unwrap();
        let verts: Vec<[f32; 3]> = lines[at + 1..=at + count]
            .iter()
            .map(|l| l.split_whitespace().map(|x| x.parse().unwrap()).collect::<Vec<f32>>())
            .map(|v| [v[0], v[1], v[2]])
            .collect();
        let top = verts.iter().map(|v| v[2]).fold(f32::MIN, f32::max);
        for v in verts.iter().filter(|v| v[2] > top - 0.01) {
            tops.insert((e.filename().clone(), (v[0] * 10.0).round() as i32));
        }
    }
    // The lip crosses three tiles; 18 m of it is a column every 0.625 m, each column's two top corners shared with its neighbours.
    assert_eq!(tiles, 3, "tiles with a curtain");
    assert!(tops.len() >= 25, "only {} column edges at the lip", tops.len());
    drop(s);
    let _ = std::fs::remove_dir_all(&root);
}
