// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! An area's edit history: every edit made to it, kept beside its working copy until the builder folds it. The editor makes
//! the steps (each one's command, and what it found and left: landscaper-web's `js/history.js`) and reads them; the engine
//! only keeps them, in the order they come.
//!
//! - `GET /api/history?area=[&after=<id>]`: `{ steps, bytes }`, every step, or those after step `after`. A step is what the
//!   editor said of it (`head`) with its `id`, `at` (Unix milliseconds), `by`, on a team server `user`, and `kept`, whether its
//!   record is there.
//! - `GET /api/history/step?area=&id=`: that step's record, as the editor sent it.
//! - `POST /api/history?area=[&after=<id>]` (`{ by, created, steps: [{ id, head, record? }] }`): adds steps; one whose id is there
//!   already (a retry) is passed over. Answers as GET does when `after` is given.
//! - `POST /api/history/fold?area=&before=<id>`: drops the records of the steps before step `before`. They stay in the list, but
//!   can't be taken back any more. Refused to someone there by invite.
//!
//! In `areas/<name>.history/`: `steps.jsonl`, a line of JSON for the history and then one for each step, and the records beside it
//! in the file the first line names, each compressed on its own, one after the other. A record is written before the line
//! that says where it is, and a fold writes a new records file before the lines that name it, so a crash loses at most the last
//! step.

use std::collections::HashSet;
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tiny_http::Method;

use super::query::area_name_ok;
use super::{Answer, Ask, fail, json_response, refuse, response_header};
use crate::workspace::areas_dir;

/// The most the editor may say of a step besides its record, and the most steps in one request.
const HEAD_MAX: usize = 8 << 10;
const STEPS_MAX: usize = 1000;
/// How far back from the end of the list a retried step is looked for.
const RETRY_BYTES: u64 = 512 << 10;

const STEPS: &str = "steps.jsonl";

/// The folder of area `name`'s history in `areas`, the folder of working copies.
pub(super) fn folder(areas: &Path, name: &str) -> PathBuf {
    areas.join(format!("{name}.history"))
}

/// Sets the history of area `name` aside at `now` (Unix seconds), as the working copy it belongs to was: another area takes its
/// name, or it starts over.
pub(super) fn set_aside(areas: &Path, name: &str, now: u64) {
    let dir = folder(areas, name);
    let lock = super::areas::area_lock(&dir);
    let _turn = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if dir.is_dir() {
        let _ = std::fs::rename(&dir, areas.join(format!("{name}.history.replaced-{now}")));
        crate::quota::prune_replaced(areas, name);
    }
}

/// The first line: the area's `created` (the editor's id for it, so another area of its name never adds to it) and the records'
/// file.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct Top {
    landscaper_history: u32,
    created: Value,
    records: String,
}

/// A step's line. `len` 0: no record (an undo or redo, which names the steps it takes back, or a step folded since).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct Line {
    id: String,
    at: u64,
    by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    off: u64,
    len: u64,
    head: Value,
}

impl Line {
    fn told(&self) -> Value {
        let mut v = json!({ "id": self.id, "at": self.at, "by": self.by, "kept": self.len > 0, "head": self.head });
        if let Some(u) = &self.user {
            v["user"] = u.clone().into();
        }
        v
    }
}

/// A step as the editor sends it.
#[derive(serde::Deserialize)]
struct Sent<'a> {
    id: String,
    head: Value,
    #[serde(borrow, default)]
    record: Option<&'a RawValue>,
}

#[derive(serde::Deserialize)]
struct Body<'a> {
    #[serde(default)]
    by: String,
    #[serde(default)]
    created: Value,
    #[serde(borrow)]
    steps: Vec<Sent<'a>>,
}

/// The history belongs to another area of the same name (409).
#[derive(Debug)]
struct Other;

impl std::fmt::Display for Other {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "another area of that name was made since: this one's steps aren't its history")
    }
}

impl std::error::Error for Other {}

fn id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The history in `dir`: its first line and its steps; None when there is none. A line cut short by a crash ends the list.
fn read(dir: &Path) -> Result<Option<(Top, Vec<Line>)>> {
    let file = match std::fs::File::open(dir.join(STEPS)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context("the area's history can't be read"),
    };
    let mut lines = std::io::BufReader::new(file).lines();
    let top: Top =
        serde_json::from_str(&lines.next().context("the area's history is empty")??).context("the area's history can't be read")?;
    let mut out = Vec::new();
    for line in lines {
        match serde_json::from_str(&line?) {
            Ok(l) => out.push(l),
            Err(_) => break,
        }
    }
    Ok(Some((top, out)))
}

fn write_all(dir: &Path, top: &Top, lines: &[Line]) -> Result<()> {
    let mut text = serde_json::to_string(top)?;
    text.push('\n');
    for l in lines {
        text.push_str(&serde_json::to_string(l)?);
        text.push('\n');
    }
    crate::atomic::write(&dir.join(STEPS), text.as_bytes())?;
    Ok(())
}

/// The steps file of `dir` open to add lines to, its first line, and the ids of its last steps. A last line without its end
/// (a crash as it was written) is taken off.
fn open(dir: &Path) -> Result<(std::fs::File, Top, HashSet<String>)> {
    let mut f = std::fs::OpenOptions::new().read(true).append(true).open(dir.join(STEPS))?;
    let mut first = String::new();
    std::io::BufReader::new(&f).read_line(&mut first)?;
    let top: Top = serde_json::from_str(&first).context("the area's history can't be read")?;
    let len = f.metadata()?.len();
    let from = len.saturating_sub(RETRY_BYTES);
    f.seek(SeekFrom::Start(from))?;
    let mut tail = Vec::new();
    f.read_to_end(&mut tail)?;
    if let Some(end) = tail.iter().rposition(|b| *b == b'\n')
        && end + 1 < tail.len()
    {
        // (Windows cuts no file open to append)
        std::fs::OpenOptions::new().write(true).open(dir.join(STEPS))?.set_len(from + end as u64 + 1)?;
        tail.truncate(end + 1);
    }
    #[derive(serde::Deserialize)]
    struct Id {
        id: String,
    }
    let ids = tail.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice::<Id>(l).ok()).map(|l| l.id).collect();
    Ok((f, top, ids))
}

fn packed(record: &str) -> Result<Vec<u8>> {
    let mut z = flate2::write::GzEncoder::new(Vec::with_capacity(record.len() / 4), flate2::Compression::default());
    z.write_all(record.as_bytes())?;
    Ok(z.finish()?)
}

/// Adds `body`'s steps to the history in `dir` of area `name`, at `at`, by `by` (on a team server, `user`).
fn add(dir: &Path, name: &str, body: &Body<'_>, at: u64, by: &str, user: Option<&str>) -> Result<()> {
    anyhow::ensure!(body.steps.len() <= STEPS_MAX, "at most {STEPS_MAX} steps at once");
    for s in &body.steps {
        anyhow::ensure!(id_ok(&s.id), "a step's id is 1 to 64 letters, digits, - or _");
        anyhow::ensure!(s.head.is_object() && serde_json::to_string(&s.head)?.len() <= HEAD_MAX, "a step's head is a small JSON object");
    }
    let bytes: usize = body.steps.iter().map(|s| s.record.map_or(0, |r| r.get().len() / 3) + 512).sum();
    crate::quota::room(name, bytes as u64)?;
    if !dir.join(STEPS).exists() {
        std::fs::create_dir_all(dir)?;
        let top = Top { landscaper_history: 1, created: body.created.clone(), records: "records-1".into() };
        write_all(dir, &top, &[])?;
    }
    let (mut steps, top, had) = open(dir)?;
    if !body.created.is_null() && !top.created.is_null() && body.created != top.created {
        return Err(Other.into());
    }
    let mut records = std::fs::OpenOptions::new().append(true).create(true).open(dir.join(&top.records))?;
    let mut off = records.metadata()?.len();
    let mut lines = String::new();
    let mut wrote = 0;
    let mut seen = HashSet::new();
    for s in body.steps.iter().filter(|s| !had.contains(&s.id)) {
        if !seen.insert(&s.id) {
            continue;
        }
        let record = s.record.map(|r| packed(r.get())).transpose()?.unwrap_or_default();
        records.write_all(&record)?;
        let len = record.len() as u64;
        let line = Line { id: s.id.clone(), at, by: by.to_string(), user: user.map(str::to_string), off, len, head: s.head.clone() };
        lines.push_str(&serde_json::to_string(&line)?);
        lines.push('\n');
        off += len;
        wrote += len;
    }
    records.flush()?;
    steps.write_all(lines.as_bytes())?;
    crate::quota::wrote(wrote + lines.len() as u64);
    Ok(())
}

/// The record of step `id` in `dir`, None when it has none (or there is no such step).
fn record(dir: &Path, id: &str) -> Result<Option<Vec<u8>>> {
    let Some((top, lines)) = read(dir)? else { return Ok(None) };
    let Some(l) = lines.iter().find(|l| l.id == id && l.len > 0) else { return Ok(None) };
    let mut f = std::fs::File::open(dir.join(&top.records))?;
    f.seek(SeekFrom::Start(l.off))?;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(f.take(l.len)).read_to_end(&mut out).context("that step's record is damaged")?;
    Ok(Some(out))
}

/// Drops the records in `dir` of the steps before step `before`. How many it dropped; None when there is no such step.
fn fold(dir: &Path, before: &str) -> Result<Option<usize>> {
    let Some((mut top, mut lines)) = read(dir)? else { return Ok(None) };
    let Some(at) = lines.iter().position(|l| l.id == before) else { return Ok(None) };
    let old = top.records.clone();
    let n: u32 = old.strip_prefix("records-").and_then(|n| n.parse().ok()).unwrap_or(1);
    top.records = format!("records-{}", n + 1);
    let from = std::fs::File::open(dir.join(&old))?;
    let mut to = std::io::BufWriter::new(std::fs::File::create(dir.join(&top.records))?);
    let (mut off, mut dropped) = (0, 0);
    for (k, l) in lines.iter_mut().enumerate() {
        if k < at {
            dropped += usize::from(l.len > 0);
            (l.off, l.len) = (0, 0);
            continue;
        }
        let mut f = &from;
        f.seek(SeekFrom::Start(l.off))?;
        std::io::copy(&mut f.take(l.len), &mut to)?;
        l.off = off;
        off += l.len;
    }
    to.into_inner().map_err(std::io::IntoInnerError::into_error)?.sync_all()?;
    write_all(dir, &top, &lines)?;
    let _ = std::fs::remove_file(dir.join(old));
    Ok(Some(dropped))
}

/// The steps in `dir` after step `after` (all when it is None or isn't there), and the history's size on disk.
fn told(dir: &Path, after: Option<&str>) -> Result<Value> {
    let Some((_, lines)) = read(dir)? else { return Ok(json!({ "steps": [], "bytes": 0 })) };
    let from = after.and_then(|id| lines.iter().rposition(|l| l.id == id)).map_or(0, |k| k + 1);
    let bytes: u64 = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
    // (`from`: where these begin in the list, so an editor that asked for those after a step that is gone starts its own over)
    Ok(json!({ "steps": lines[from..].iter().map(Line::told).collect::<Vec<_>>(), "from": from, "bytes": bytes }))
}

/// Answers the routes of an area's history; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    if cx.path != "/api/history" && !cx.path.starts_with("/api/history/") {
        return None;
    }
    let name = cx.query.text("area");
    if !area_name_ok(&name) {
        return Some(refuse(400, &format!("bad area name {name:?}")));
    }
    if let Err(e) = super::areas::guard_assignment(&name, &[]) {
        return Some(fail(403, &e));
    }
    let dir = folder(&areas_dir(), &name);
    let after = cx.query.nonempty("after");
    let lock = super::areas::area_lock(&dir);
    let turn = || lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let answer = |r: Result<Value>| match r {
        Ok(v) => json_response(200, &v),
        Err(e) if e.downcast_ref::<crate::quota::Full>().is_some() => fail(413, &e),
        Err(e) if e.downcast_ref::<Other>().is_some() => fail(409, &e),
        Err(e) => fail(400, &e),
    };
    Some(match (&cx.method, cx.path) {
        (Method::Get, "/api/history") => {
            let _turn = turn();
            answer(told(&dir, after.as_deref()))
        }
        (Method::Get, "/api/history/step") => {
            let _turn = turn();
            match record(&dir, &cx.query.text("id")) {
                Ok(Some(r)) => tiny_http::Response::from_data(r).with_header(response_header("Content-Type", "application/json")),
                Ok(None) => refuse(404, "that step's record isn't kept"),
                Err(e) => fail(500, &e),
            }
        }
        (Method::Post, "/api/history") => {
            let (body, _large) = match super::read_large_body(cx.req, super::body_max::BEDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let sent: Body<'_> = match serde_json::from_slice(&body) {
                Ok(b) => b,
                Err(e) => return Some(refuse(400, &format!("those aren't steps: {e}"))),
            };
            if !super::areas::area_exists(&name) {
                return Some(refuse(404, &format!("there is no area called {name}: save it first")));
            }
            let team = crate::workspace::team();
            let by = if team { cx.me.name.clone() } else { sent.by.chars().filter(|c| !c.is_control()).take(40).collect() };
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            let done = {
                let _turn = turn();
                add(&dir, &name, &sent, at, by.trim(), team.then_some(cx.me.user.as_str()))
                    .and_then(|()| if after.is_some() { told(&dir, after.as_deref()) } else { Ok(json!({})) })
            };
            if done.is_ok() {
                super::session::history_grew(&name);
            }
            answer(done)
        }
        (Method::Post, "/api/history/fold") => {
            if crate::workspace::guest_of().is_some() {
                return Some(refuse(403, "only the area's owner folds its history"));
            }
            let done = {
                let _turn = turn();
                fold(&dir, &cx.query.text("before"))
            };
            crate::quota::forget();
            match done {
                Ok(Some(n)) => {
                    crate::audit::log("history_fold", Some(&name), true, &format!("the records of {n} steps dropped"));
                    json_response(200, &json!({ "folded": n }))
                }
                Ok(None) => refuse(404, "there is no such step"),
                Err(e) => fail(500, &e),
            }
        }
        _ => refuse(405, "GET or POST"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ls-history-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("town.history")
    }

    fn put(dir: &Path, text: &str) -> Result<()> {
        add(dir, "town", &serde_json::from_str(text).unwrap(), 5, "Ann", None)
    }

    fn ids(dir: &Path) -> Vec<String> {
        read(dir).unwrap().unwrap().1.into_iter().map(|l| l.id).collect()
    }

    fn text(dir: &Path, id: &str) -> Option<String> {
        record(dir, id).unwrap().map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn steps_are_kept_in_order_with_their_records_byte_for_byte_and_a_retry_is_passed_over() {
        let dir = scratch("order");
        put(&dir, r#"{"created":"c1","steps":[{"id":"a","head":{"name":"Raise"},"record":{"x":1.50, "y":[1,2]}}]}"#).unwrap();
        put(&dir, r#"{"created":"c1","steps":[{"id":"a","head":{}},{"id":"b","head":{"undo":["a"]}},{"id":"c","head":{},"record":[3]}]}"#)
            .unwrap();
        assert_eq!(ids(&dir), ["a", "b", "c"]);
        assert_eq!(text(&dir, "a").unwrap(), r#"{"x":1.50, "y":[1,2]}"#);
        assert_eq!((text(&dir, "b"), text(&dir, "c").unwrap().as_str()), (None, "[3]"));
        let all = told(&dir, None).unwrap();
        assert_eq!(all["steps"][0]["head"]["name"], "Raise");
        assert_eq!(
            (&all["steps"][0]["by"], &all["steps"][0]["kept"], &all["steps"][1]["kept"]),
            (&json!("Ann"), &json!(true), &json!(false))
        );
        let since = told(&dir, Some("a")).unwrap();
        assert_eq!((since["steps"].as_array().unwrap().len(), &since["from"]), (2, &json!(1)));
        assert_eq!(told(&dir, Some("gone")).unwrap()["from"], 0);
    }

    #[test]
    fn a_line_cut_short_is_taken_off_before_the_next() {
        let dir = scratch("cut");
        put(&dir, r#"{"steps":[{"id":"a","head":{},"record":1}]}"#).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(dir.join(STEPS)).unwrap();
        f.write_all(br#"{"id":"b","at":5,"by"#).unwrap();
        assert_eq!(ids(&dir), ["a"]);
        put(&dir, r#"{"steps":[{"id":"c","head":{},"record":2}]}"#).unwrap();
        assert_eq!(ids(&dir), ["a", "c"]);
        assert_eq!(text(&dir, "c").unwrap(), "2");
    }

    #[test]
    fn another_area_of_the_name_adds_nothing() {
        let dir = scratch("other");
        put(&dir, r#"{"created":"c1","steps":[{"id":"a","head":{}}]}"#).unwrap();
        let e = put(&dir, r#"{"created":"c2","steps":[{"id":"b","head":{}}]}"#).unwrap_err();
        assert!(e.downcast_ref::<Other>().is_some());
        put(&dir, r#"{"steps":[{"id":"b","head":{}}]}"#).unwrap();
        assert_eq!(ids(&dir), ["a", "b"]);
    }

    #[test]
    fn a_fold_drops_the_records_before_a_step_and_keeps_the_rest_readable() {
        let dir = scratch("fold");
        put(&dir, r#"{"steps":[{"id":"a","head":{"name":"A"},"record":"aa"},{"id":"b","head":{},"record":"bb"},{"id":"c","head":{},"record":"cc"}]}"#)
            .unwrap();
        assert_eq!(fold(&dir, "nowhere").unwrap(), None);
        assert_eq!(fold(&dir, "c").unwrap(), Some(2));
        assert_eq!((text(&dir, "a"), text(&dir, "b"), text(&dir, "c").unwrap().as_str()), (None, None, r#""cc""#));
        assert_eq!(ids(&dir), ["a", "b", "c"]);
        put(&dir, r#"{"steps":[{"id":"d","head":{},"record":"dd"}]}"#).unwrap();
        assert_eq!((text(&dir, "c").unwrap().as_str(), text(&dir, "d").unwrap().as_str()), (r#""cc""#, r#""dd""#));
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        assert_eq!(files, ["records-2", "steps.jsonl"]);
    }

    #[test]
    fn ids_and_heads_are_checked() {
        let dir = scratch("checked");
        assert!(put(&dir, r#"{"steps":[{"id":"../a","head":{}}]}"#).is_err());
        assert!(put(&dir, r#"{"steps":[{"id":"a","head":[1]}]}"#).is_err());
        let big = format!(r#"{{"steps":[{{"id":"a","head":{{"n":"{}"}}}}]}}"#, "x".repeat(HEAD_MAX));
        assert!(put(&dir, &big).is_err());
        assert!(!dir.exists());
    }
}
