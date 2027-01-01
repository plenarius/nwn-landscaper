// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Handing an area over to another builder (`POST /api/areas/handover`, docs/TEAM-SERVER.md "Handing an area over") through a
//! real team server on a scratch data folder. The areas are written by hand as an import and an export leave them (no game files
//! needed); a real export, hand-over and publish is the ignored test at the end:
//! `NWN_ROOT=<the game> cargo test --test handover -- --ignored`.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::Digest;

/// What a Windows program can't start without, kept through `env_clear`. Nothing elsewhere.
fn windows_basics() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let wanted = ["SystemRoot", "SystemDrive", "TEMP", "TMP"];
    std::env::vars_os().filter(|(k, _)| cfg!(windows) && wanted.iter().any(|w| k.eq_ignore_ascii_case(w))).collect()
}

const KEY: &str = "test-service-key-0123456789abcdef";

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
    fn data(&self) -> PathBuf {
        self.root.join("xdg/landscaper")
    }

    fn ws(&self, user: &str) -> PathBuf {
        self.data().join("workspaces").join(user)
    }

    /// A request from the editor of `user` (alice is an admin); its status and JSON.
    fn ask(&self, user: &str, method: &str, target: &str, body: &[u8]) -> (u16, Value) {
        self.ask_with(user, method, target, body, &[])
    }

    fn ask_with(&self, user: &str, method: &str, target: &str, body: &[u8], extra: &[(&str, &str)]) -> (u16, Value) {
        let mut head = format!(
            "{method} {target} HTTP/1.1\r\nHost: landscaper.test\r\nX-Landscaper: 1\r\nX-Forwarded-User: {user}\r\nConnection: close\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (k, v) in extra {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        let out = common::exchange(self.port, &head, body, Duration::from_secs(900));
        let split = out.windows(4).position(|w| w == b"\r\n\r\n").expect("an answer");
        let status = String::from_utf8_lossy(&out[..split]).split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let json = serde_json::from_slice(&out[split + 4..]).unwrap_or(Value::Null);
        (status, json)
    }

    /// A service route as the review service calls it.
    fn service(&self, method: &str, target: &str) -> (u16, Value) {
        let head = format!("{method} {target} HTTP/1.1\r\nAuthorization: Bearer {KEY}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
        let out = common::exchange(self.port, &head, b"", Duration::from_secs(120));
        let split = out.windows(4).position(|w| w == b"\r\n\r\n").expect("an answer");
        let status = String::from_utf8_lossy(&out[..split]).split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        (status, serde_json::from_slice(&out[split + 4..]).unwrap_or(Value::Null))
    }

    /// The activity log's lines.
    fn log(&self) -> String {
        std::fs::read_dir(self.data().join("audit"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| std::fs::read_to_string(e.path()).unwrap_or_default())
            .collect()
    }
}

/// The scratch folders of a test called `tag`, with a workspace for each of `users`.
fn scratch(tag: &str, users: &[&str]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("handover-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("xdg/landscaper/textures")).unwrap();
    std::fs::write(root.join("xdg/landscaper/textures/catalog.json"), "{}").unwrap();
    std::fs::create_dir_all(root.join("web")).unwrap();
    std::fs::write(root.join("web/index.html"), "<!doctype html><title>t</title>").unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    for u in users {
        std::fs::create_dir_all(root.join("xdg/landscaper/workspaces").join(u).join("areas")).unwrap();
    }
    root
}

fn start(root: PathBuf, env: &[(&str, &str)]) -> Server {
    let game = std::env::var_os("NWN_ROOT").unwrap_or_else(|| root.join("nogame").into_os_string());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_landscaper"));
    cmd.args(["serve", "--team", "--port", "0", "--web"])
        .arg(root.join("web"))
        .env_clear()
        .env("LANDSCAPER_DEFAULT_SKIES", "off")
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .envs(windows_basics())
        .env("HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("NWN_ROOT", game)
        .env("LANDSCAPER_AUTH", "headers")
        .env("LANDSCAPER_ALLOWED_GROUPS", "*")
        .env("LANDSCAPER_ADMIN_GROUPS", "none")
        .env("LANDSCAPER_ADMIN_USERS", "alice")
        .env("LANDSCAPER_PUBLIC_HOST", "landscaper.test")
        .env("LANDSCAPER_INSECURE", "1")
        .env("LANDSCAPER_SERVICE_KEY", KEY);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start landscaper serve");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let port = lines
        .by_ref()
        .map_while(Result::ok)
        .find_map(|l| l.split_once(" on ").and_then(|(_, r)| r.split_whitespace().next()?.rsplit_once(':')?.1.parse::<u16>().ok()))
        .expect("the server printed no address");
    std::thread::spawn(move || lines.for_each(drop));
    let started = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(started.elapsed() < Duration::from_secs(120), "the server didn't start");
        std::thread::sleep(Duration::from_millis(50));
    }
    Server { child, port, root }
}

fn sha(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// `user`'s area `name` as an import of module area `from` leaves it, saved and exported once: its working copy and `.bak`, an
/// underlay, its export (header, heights), its import (note, a picture), its hak and module, and a blueprint and a script of the
/// builder's that it names. Returns the hak's bytes.
fn reworked(data: &Path, user: &str, name: &str, from: &str) -> Vec<u8> {
    let ws = data.join("workspaces").join(user);
    for d in ["areas", "exports", "nwn/hak", "nwn/modules", "blueprints", "scripts"] {
        std::fs::create_dir_all(ws.join(d)).unwrap();
    }
    let area = json!({ "name": name, "tiles": 3, "heights": "AAAA", "palette": ["grassMedium"], "created": "c1",
                       "things": [{ "kind": "creature", "tag": "guard", "resref": "my_guard" }],
                       "settings": { "scripts": { "OnEnter": "my_enter" } } });
    std::fs::write(ws.join(format!("areas/{name}.json")), area.to_string()).unwrap();
    std::fs::write(ws.join(format!("areas/{name}.json.bak")), area.to_string()).unwrap();
    std::fs::write(ws.join(format!("areas/{name}.underlay")), b"\x89PNG underlay").unwrap();
    std::fs::create_dir_all(ws.join(format!("areas/{name}.history"))).unwrap();
    std::fs::write(ws.join(format!("areas/{name}.history/steps.jsonl")), "{}\n").unwrap();
    std::fs::write(ws.join(format!("exports/{name}.json")), format!(r#"{{"name":"{name}","tiles":3,"module":"{name}"}}"#)).unwrap();
    std::fs::write(ws.join(format!("exports/{name}.f32")), [0u8; 64]).unwrap();
    std::fs::create_dir_all(ws.join(format!("exports/{name}.import/pics"))).unwrap();
    std::fs::write(ws.join(format!("exports/{name}.import/source.json")), format!(r#"{{"area":"{from}","by":"{user}","at":1}}"#)).unwrap();
    std::fs::write(ws.join(format!("exports/{name}.import/pics/0000.png")), b"a picture").unwrap();
    std::fs::write(ws.join(format!("exports/{name}.import.view.png")), b"view").unwrap();
    let hak: Vec<u8> = (0..200_000u32).map(|i| (i * 13 % 251) as u8).collect();
    std::fs::write(ws.join(format!("nwn/hak/{name}.hak")), &hak).unwrap();
    std::fs::write(ws.join("nwn/hak/ls_textures.hak"), b"the library").unwrap();
    std::fs::write(ws.join(format!("nwn/modules/{name}.mod")), b"a module").unwrap();
    std::fs::write(ws.join("blueprints/my_guard.utc.json"), r#"{"TemplateResRef":{"type":"resref","value":"my_guard"}}"#).unwrap();
    std::fs::write(ws.join("scripts/my_enter.nss"), "void main() {}\n").unwrap();
    // What only the editor's Check left: scratch, removed.
    std::fs::create_dir_all(ws.join("exports/.check")).unwrap();
    std::fs::write(ws.join(format!("exports/.check/{name}.json")), "{}").unwrap();
    hak
}

/// Writes `assignments.json` with these (user, area) grants, by alice, without an end.
fn assign(data: &Path, rows: &[(&str, &str)]) {
    let list: Vec<Value> =
        rows.iter().map(|(u, a)| json!({ "user": u, "area": a, "granted_by": "alice", "granted_at": 1, "note": null })).collect();
    std::fs::write(data.join("assignments.json"), Value::Array(list).to_string()).unwrap();
}

/// The one folder in `user`'s `deleted/` named after `name`.
fn deleted_copy(s: &Server, user: &str, name: &str) -> PathBuf {
    let found: Vec<PathBuf> = std::fs::read_dir(s.ws(user).join("deleted"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{name}-")))
        .map(|e| e.path())
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    found[0].clone()
}

#[test]
fn the_owner_hands_an_area_over_and_the_new_owner_has_all_a_publish_reads() {
    let root = scratch("owner", &["bob", "carol"]);
    let data = root.join("xdg/landscaper");
    let hak = reworked(&data, "bob", "bay", "town");
    // bob holds town until a set time; carol nothing yet.
    let until = 4_000_000_000u64;
    std::fs::write(
        data.join("assignments.json"),
        json!([{ "user": "bob", "area": "town", "granted_by": "alice", "granted_at": 1, "expires_at": until }]).to_string(),
    )
    .unwrap();
    let s = start(root, &[]);
    let (status, before) = s.service("GET", "/api/service/exports?user=bob");
    assert_eq!(status, 200);
    let header = std::fs::read(s.ws("bob").join("exports/bay.json")).unwrap();
    assert_eq!(before[0]["export"], sha(&[header.as_slice(), sha(&hak).as_bytes()].concat()).as_str());

    // A dry run says what would go, and changes nothing.
    let (status, plan) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=carol&dry=1", b"");
    assert_eq!(status, 200, "{plan}");
    assert_eq!(plan["dry"], true);
    let moved: Vec<&str> = plan["moved"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for f in [
        "areas/bay.json",
        "areas/bay.json.bak",
        "areas/bay.underlay",
        "areas/bay.history",
        "exports/bay.json",
        "exports/bay.f32",
        "exports/bay.import",
        "exports/bay.import.view.png",
        "nwn/hak/bay.hak",
        "nwn/modules/bay.mod",
    ] {
        assert!(moved.contains(&f), "{f} in {moved:?}");
    }
    let copied: Vec<&str> = plan["copied"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for f in ["blueprints/my_guard.utc.json", "scripts/my_enter.nss", "nwn/hak/ls_textures.hak"] {
        assert!(copied.contains(&f), "{f} in {copied:?}");
    }
    assert_eq!(plan["assignments"], json!(["town"]));
    assert!(s.ws("bob").join("areas/bay.json").is_file() && !s.ws("carol").join("areas/bay.json").exists());

    let (status, done) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=carol", b"");
    assert_eq!(status, 200, "{done}");
    assert_eq!((done["from"].as_str(), done["to"].as_str(), done["dry"].as_bool()), (Some("bob"), Some("carol"), Some(false)));

    // Everything moved, byte for byte; nothing of bay is left in bob's workspace but his deleted copy.
    for f in moved {
        assert!(s.ws("carol").join(f).exists(), "{f} moved");
        assert!(!s.ws("bob").join(f).exists(), "{f} left bob's workspace");
    }
    assert_eq!(std::fs::read(s.ws("carol").join("nwn/hak/bay.hak")).unwrap(), hak);
    assert_eq!(std::fs::read(s.ws("carol").join("exports/bay.json")).unwrap(), header);
    assert!(s.ws("carol").join("exports/bay.import/pics/0000.png").is_file());
    assert!(!s.ws("bob").join("exports/.check/bay.json").exists(), "the Check's scratch copy is gone");
    // The blueprint and script it names are copied (bob's other areas may use them too).
    assert!(s.ws("bob").join("scripts/my_enter.nss").is_file() && s.ws("carol").join("scripts/my_enter.nss").is_file());
    assert!(s.ws("carol").join("blueprints/my_guard.utc.json").is_file());

    // bob's copy is set aside as a delete sets it aside, with a note of where it went.
    let aside = deleted_copy(&s, "bob", "bay");
    assert_eq!(done["aside"].as_str().unwrap(), format!("deleted/{}", aside.file_name().unwrap().to_string_lossy()));
    for f in [
        "areas/bay.json",
        "areas/bay.underlay",
        "areas/bay.history/steps.jsonl",
        "exports/bay.import/source.json",
        "exports/bay.import/pics/0000.png",
        "exports/bay.import.view.png",
    ] {
        assert!(aside.join(f).is_file(), "{f} kept in bob's deleted copy");
    }
    let note: Value = serde_json::from_slice(&std::fs::read(aside.join("handed-over.json")).unwrap()).unwrap();
    assert_eq!((note["handed_over_to"].as_str(), note["by"].as_str()), (Some("carol"), Some("bob")));

    // carol has bob's standing on town, ending when his does; her area lists as bay, a rework of town, with bob's export id.
    let (_, mine) = s.ask("carol", "GET", "/api/assignments", b"");
    let rows = mine["assignments"].as_array().unwrap();
    let town = rows.iter().find(|a| a["user"] == "carol" && a["area"] == "town").unwrap_or_else(|| panic!("{mine}"));
    assert_eq!(town["expires_at"], until);
    let (status, after) = s.service("GET", "/api/service/exports?user=carol");
    assert_eq!(status, 200, "{after}");
    assert_eq!(
        (after[0]["name"].as_str(), after[0]["area"].as_str(), after[0]["new"].as_bool()),
        (Some("bay"), Some("town"), Some(false)),
        "{after}"
    );
    assert_eq!(after[0]["export"], before[0]["export"], "the same export: publish checks the id it fetched");
    let (status, gone) = s.service("GET", "/api/service/exports?user=bob");
    assert_eq!((status, gone.as_array().map(Vec::len)), (200, Some(0)), "{gone}");
    let (_, list) = s.ask("carol", "GET", "/api/areas", b"");
    assert!(list["areas"].as_array().unwrap().iter().any(|a| a["name"] == "bay"), "{list}");
    let (_, list) = s.ask("bob", "GET", "/api/areas", b"");
    assert!(!list["areas"].as_array().unwrap().iter().any(|a| a["name"] == "bay"), "{list}");

    // Recorded, naming who handed what to whom.
    let log = s.log();
    assert!(
        log.lines().any(|l| l.contains(r#""action":"handover""#) && l.contains(r#""user":"bob""#) && l.contains("bob's bay to carol")),
        "{log}"
    );
}

#[test]
fn an_admin_hands_over_anyones_area_and_nobody_else_can() {
    let root = scratch("admin", &["bob", "carol", "dave", "alice"]);
    let data = root.join("xdg/landscaper");
    reworked(&data, "bob", "bay", "town");
    reworked(&data, "dave", "keep", "fort");
    // bob's assignment has ended (none held): only an admin can still take his area on.
    assign(&data, &[("dave", "fort")]);
    let s = start(root, &[]);

    // Another builder may not, for himself or for anyone; nor the owner a builder's assignment has run out on.
    let (status, why) = s.ask("carol", "POST", "/api/areas/handover?area=bay&to=carol&owner=bob", b"");
    assert_eq!(status, 403, "{why}");
    let (status, _) = s.ask("carol", "POST", "/api/areas/handover?area=keep&to=bob&owner=dave", b"");
    assert_eq!(status, 403);
    let (status, why) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=carol", b"");
    assert_eq!(status, 403, "{why}");
    assert!(why["error"].as_str().unwrap().contains("town"), "{why}");
    assert!(s.ws("bob").join("areas/bay.json").is_file(), "nothing moved");
    // Names that would leave the workspaces, and no such user or area.
    for q in [
        "area=..%2Fbay&to=carol&owner=bob",
        "area=bay&to=..%2Fcarol&owner=bob",
        "area=bay&to=carol&owner=..%2Fbob",
        "area=bay&to=erin&owner=bob",
        "area=nope&to=carol&owner=bob",
        "area=bay&to=bob&owner=bob",
    ] {
        let (status, why) = s.ask("alice", "POST", &format!("/api/areas/handover?{q}"), b"");
        assert!((400..=404).contains(&status), "{q}: {status} {why}");
    }
    assert!(s.ws("bob").join("areas/bay.json").is_file(), "nothing moved");

    // An admin, while viewing bob's workspace read-only, hands bay to herself: hers, with the assignment it needs.
    let (status, done) = s.ask_with("alice", "POST", "/api/areas/handover?area=bay&to=alice&owner=bob", b"", &[("Cookie", "ls_as=bob")]);
    assert_eq!(status, 200, "{done}");
    assert!(s.ws("alice").join("areas/bay.json").is_file() && !s.ws("bob").join("areas/bay.json").exists());
    assert_eq!(done["assignments"], json!(["town"]));
    let (_, all) = s.ask("alice", "GET", "/api/assignments", b"");
    let town = all["assignments"].as_array().unwrap().iter().find(|a| a["user"] == "alice" && a["area"] == "town").cloned();
    assert!(town.is_some_and(|t| t["expires_at"].is_null() && t["granted_by"] == "alice"), "{all}");
    deleted_copy(&s, "bob", "bay");
    // And another of dave's to carol.
    let (status, done) = s.ask("alice", "POST", "/api/areas/handover?area=keep&to=carol&owner=dave", b"");
    assert_eq!(status, 200, "{done}");
    assert!(s.ws("carol").join("exports/keep.import/source.json").is_file());
    assert!(s.log().lines().any(|l| l.contains(r#""user":"alice""#) && l.contains("dave's keep to carol")));
}

/// Who `user`'s area `name` was handed over from, as its record says (None: no record).
fn handed_from(s: &Server, user: &str, name: &str) -> Option<Value> {
    let d = std::fs::read(s.ws(user).join(format!("exports/{name}.handover.json"))).ok()?;
    Some(serde_json::from_slice::<Value>(&d).unwrap()["handed_from"].clone())
}

#[test]
fn the_area_keeps_who_it_was_handed_over_from_through_every_hand_over() {
    let root = scratch("chain", &["bob", "carol", "dave"]);
    let data = root.join("xdg/landscaper");
    reworked(&data, "bob", "bay", "town");
    assign(&data, &[("bob", "town")]);
    let s = start(root, &[]);
    assert_eq!(handed_from(&s, "bob", "bay"), None);

    let (status, done) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=carol", b"");
    assert_eq!(status, 200, "{done}");
    assert_eq!(handed_from(&s, "carol", "bay"), Some(json!(["bob"])));
    let (status, done) = s.ask("carol", "POST", "/api/areas/handover?area=bay&to=dave", b"");
    assert_eq!(status, 200, "{done}");
    assert_eq!(handed_from(&s, "dave", "bay"), Some(json!(["bob", "carol"])), "in order, earliest first");
    assert_eq!(handed_from(&s, "carol", "bay"), None, "it moved with the area");
    // Back to bob: listed once.
    let (status, done) = s.ask("dave", "POST", "/api/areas/handover?area=bay&to=bob", b"");
    assert_eq!(status, 200, "{done}");
    assert_eq!(handed_from(&s, "bob", "bay"), Some(json!(["bob", "carol", "dave"])));

    // Deleted, the record goes with the area into deleted/: a new area of that name is no one else's.
    let saved = std::fs::read(s.ws("bob").join("areas/bay.json")).unwrap();
    let base = format!("{:016x}", saved.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)));
    let (status, out) = s.ask("bob", "DELETE", &format!("/api/area?name=bay&base={base}"), b"");
    assert_eq!(status, 200, "{out}");
    assert_eq!(handed_from(&s, "bob", "bay"), None);
    let kept =
        std::fs::read_dir(s.ws("bob").join("deleted")).unwrap().flatten().any(|e| e.path().join("exports/bay.handover.json").is_file());
    assert!(kept, "the record is in bob's deleted copy");
}

#[test]
fn a_name_the_new_owner_has_an_invite_or_a_live_session_stops_it_and_nothing_moves() {
    let root = scratch("clash", &["bob", "carol", "dave"]);
    let data = root.join("xdg/landscaper");
    reworked(&data, "bob", "bay", "town");
    assign(&data, &[("bob", "town")]);
    // carol has an area called bay of her own.
    std::fs::write(data.join("workspaces/carol/areas/bay.json"), r#"{"name":"bay","tiles":3,"heights":"AAAA"}"#).unwrap();
    // dave is invited to bob's bay.
    std::fs::write(data.join("invites.json"), json!([{ "owner": "bob", "area": "bay", "user": "dave", "by": "bob", "at": 1 }]).to_string())
        .unwrap();
    let s = start(root, &[]);
    let everything = |s: &Server| -> Vec<PathBuf> {
        fn walk(d: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                out.push(e.path());
                if e.path().is_dir() {
                    walk(&e.path(), out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&s.data().join("workspaces"), &mut out);
        out.sort();
        out
    };
    let before = everything(&s);

    let (status, why) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=carol", b"");
    assert_eq!(status, 409, "{why}");
    assert_eq!(why["invited"], json!(["dave"]), "{why}");
    // dave's invite ended: now carol's own area of that name stops it.
    let (status, _) = s.ask("bob", "POST", "/api/invites/revoke?area=bay&user=dave", b"");
    assert_eq!(status, 200);
    let (status, why) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=carol", b"");
    assert_eq!(status, 409, "{why}");
    assert_eq!(why["exists"], "bay", "{why}");
    // dave has none, but a hak of that name a deleted area of his left: refused too, never written over.
    std::fs::create_dir_all(data.join("workspaces/dave/nwn/hak")).unwrap();
    std::fs::write(data.join("workspaces/dave/nwn/hak/bay.hak"), b"dave's").unwrap();
    let (status, why) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=dave", b"");
    assert_eq!(status, 409, "{why}");
    assert!(why["error"].as_str().unwrap().contains("nwn/hak/bay.hak"), "{why}");
    std::fs::remove_file(data.join("workspaces/dave/nwn/hak/bay.hak")).unwrap();
    // A script of dave's own of the same name and other text.
    std::fs::create_dir_all(data.join("workspaces/dave/scripts")).unwrap();
    std::fs::write(data.join("workspaces/dave/scripts/my_enter.nss"), "// dave's\n").unwrap();
    let (status, why) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=dave", b"");
    assert_eq!(status, 409, "{why}");
    assert!(why["error"].as_str().unwrap().contains("scripts/my_enter.nss"), "{why}");
    std::fs::remove_dir_all(data.join("workspaces/dave/scripts")).unwrap();
    std::fs::remove_dir_all(data.join("workspaces/dave/nwn")).unwrap();
    assert_eq!(everything(&s), before, "nothing moved, nothing set aside");

    // A live session on it: joined by bob, it is refused until he leaves.
    let (status, joined) = s.ask("bob", "POST", "/api/session/join?area=bay", b"{}");
    assert_eq!(status, 200, "{joined}");
    let (status, why) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=dave", b"");
    assert_eq!((status, why["live"].as_bool()), (409, Some(true)), "{why}");
    let pid = joined["pid"].as_str().unwrap();
    let (status, _) = s.ask("bob", "POST", &format!("/api/session/leave?area=bay&pid={pid}"), b"");
    assert_eq!(status, 200);
    // The new owner's own invite ends with the hand-over.
    let (status, _) = s.ask("bob", "POST", "/api/invites?area=bay&user=dave", b"");
    assert_eq!(status, 200);
    let (status, done) = s.ask("bob", "POST", "/api/areas/handover?area=bay&to=dave", b"");
    assert_eq!(status, 200, "{done}");
    let (_, inv) = s.ask("bob", "GET", "/api/invites?area=bay", b"");
    assert!(inv["invites"].as_array().unwrap().iter().all(|i| i["active"] == false), "{inv}");
    // bob's late autosave from a tab still open can't bring it back unasked: the copy it started from is gone.
    let area = br#"{"name":"bay","tiles":3,"heights":"AAAA","created":"c1"}"#;
    let (status, why) = s.ask("bob", "POST", "/api/save?name=bay&base=0123456789abcdef", area);
    assert!(status >= 400, "{status} {why}");
    assert!(!s.ws("bob").join("areas/bay.json").exists());
}

/// What the stand-in review service was sent: path and body of each POST.
type Seen = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// A review service with an empty module that takes every publish.
fn review() -> (u16, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut len = 0;
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':')
                    && k.eq_ignore_ascii_case("content-length")
                {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let json = match path.split('?').next().unwrap_or("") {
                "/api/v1/areas/index" => json!({ "areas": [{ "area": "town" }] }),
                "/api/v1/areas/publish" => json!({ "plan": { "area": "fga", "areas": ["fga"], "new": true, "module_files": [],
                                                              "hak_files": 1, "library": true, "warnings": [], "review": "" },
                                                    "pr_urls": null }),
                _ => json!({ "detail": "not here" }),
            };
            let status = if json.get("detail").is_some() { 404 } else { 200 };
            if len > 0 {
                kept.lock().unwrap().push((path, body));
            }
            let text = json.to_string();
            let _ = write!(
                c,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (port, seen)
}

/// The text field `name` of a multipart body.
fn field(body: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let at = text.find(&format!("name=\"{name}\"\r\n\r\n"))? + name.len() + 11;
    Some(text[at..].split("\r\n").next()?.to_string())
}

#[test]
#[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --test handover -- --ignored"]
fn a_real_export_handed_over_is_published_and_exported_again_by_its_new_owner() {
    let (port, seen) = review();
    let url = format!("http://127.0.0.1:{port}");
    let root = scratch("real", &["bob", "carol"]);
    std::fs::remove_dir_all(root.join("xdg/landscaper/textures")).unwrap();
    let s = start(root, &[("LANDSCAPER_REVIEW_URL", &url), ("LANDSCAPER_REVIEW_KEY", "k")]);
    let n = 3 * 16 + 1;
    let mut body: Vec<u8> = (0..n * n).flat_map(|_| 1.0f32.to_le_bytes()).collect();
    body.extend(vec![0u8; n * n]);
    body.extend(br#"{"palette":["grassMedium"]}"#);
    let (status, out) = s.ask("bob", "POST", "/api/export?name=fga&tiles=3", &body);
    assert_eq!(status, 200, "export: {out}");
    let (_, list) = s.service("GET", "/api/service/exports?user=bob");
    let id = list[0]["export"].as_str().expect("bob's export").to_string();

    let (status, done) = s.ask("bob", "POST", "/api/areas/handover?area=fga&to=carol", b"");
    assert_eq!(status, 200, "{done}");

    // carol publishes it as it is: the export bob made, now hers.
    let (status, out) = s.ask("carol", "POST", "/api/publish?name=fga&dry=0&note=mine+now", b"");
    assert_eq!(status, 200, "publish: {out}");
    let sent = seen.lock().unwrap().iter().rev().find(|(p, _)| p == "/api/v1/areas/publish").cloned().expect("a publish");
    assert_eq!(
        (field(&sent.1, "export").as_deref(), field(&sent.1, "user").as_deref(), field(&sent.1, "new").as_deref()),
        (Some(id.as_str()), Some("carol"), Some("true"))
    );
    // It says whose it was, so the review service takes bob's published tiles of fga as carol's to publish again.
    assert_eq!(field(&sent.1, "handed_from").as_deref(), Some(r#"["bob"]"#));
    // So do a module publish and Try on dev (one form), in the area's entry.
    let _ = s.ask("carol", "POST", "/api/publish-module?module=fga&dry=0&note=mine+now", b"");
    let _ = s.ask("carol", "POST", "/api/dev-trial?name=fga", b"");
    for path in ["/api/v1/areas/publish-module", "/api/v1/dev/trial"] {
        let sent = seen.lock().unwrap().iter().rev().find(|(p, _)| p == path).cloned().unwrap_or_else(|| panic!("{path} sent"));
        let areas: Value = serde_json::from_str(&field(&sent.1, "areas").expect("areas")).unwrap();
        assert_eq!(areas[0]["handed_from"], json!(["bob"]), "{path}: {areas}");
    }
    // bob can't: it isn't his any more.
    let (status, _) = s.ask("bob", "POST", "/api/publish?name=fga&dry=1", b"");
    assert_eq!(status, 400);
    // carol exports it again, into her own module and hak.
    let (status, out) = s.ask("carol", "POST", "/api/export?name=fga&tiles=3", &body);
    assert_eq!(status, 200, "export again: {out}");
    assert!(s.ws("carol").join("nwn/hak/fga.hak").is_file() && s.ws("carol").join("nwn/modules/fga.mod").is_file());
    assert!(!s.ws("bob").join("nwn/hak/fga.hak").exists());
}
