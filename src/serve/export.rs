// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What leaves the editor: an export (or the editor's Check), publishing an area or a module through the review service, a
//! package to download instead, a version in Gitea, and a trial on the dev server.

use std::path::Path;

use anyhow::{Context, Result};
use tiny_http::{Method, Response};

use super::areas::{guard_assignment, guard_new_name, imports_in};
use super::query::{Query, area_name_ok, checked_area_name, short_name_ok};
use super::{Answer, Ask, fail, json_response, read_body, refuse, response_header};
use crate::workspace::{areas_dir, exports_dir};

/// Answers the routes of exports, publishing and trials; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    let query = cx.query;
    Some(match (&cx.method, cx.path) {
        (Method::Post, p @ ("/api/export" | "/api/check")) => {
            let check = p == "/api/check";
            let (body, _turn) = match super::read_large_body(cx.req, super::body_max::BEDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let area = query.text("name");
            // (A team server's disk quota, crate::quota: a check writes its files too, in exports/.check.)
            if let Err(full) = crate::quota::room(&area, body.len() as u64) {
                return Some(refuse(413, &full.to_string()));
            }
            let (status, answer) = export_answer(query.as_str(), &body, check, &area, &|| true);
            json_response(status, &answer)
        }
        // What the game will make of the area before it is exported: its sky as the module's tables give it, where its doors and
        // transitions lead. Writes nothing.
        (Method::Post, "/api/game-check") => {
            let body = match read_body(cx.req, super::body_max::FIELDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            match game_check(&query.text("name"), &body) {
                Ok(v) => json_response(200, &v),
                Err(e) => fail(400, &e),
            }
        }
        // The same export as a job (the editor's, with its progress bar): answered at once, its progress asked for after.
        (Method::Post, "/api/export/job") => {
            if cfg!(target_family = "wasm") {
                return Some(refuse(501, "the browser's engine exports with /api/export; its progress comes in its LS_PROGRESS lines"));
            }
            let (body, large) = match super::read_large_body(cx.req, super::body_max::BEDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let area = query.text("name");
            if let Err(full) = crate::quota::room(&area, body.len() as u64) {
                return Some(refuse(413, &full.to_string()));
            }
            let query = query.as_str().to_string();
            // (A large body waiting for the export's turn still counts against the large ones: given back once it runs, one at a time.)
            start_job(cx, &area.clone(), move |turn| export_answer(&query, &body, false, &area, &super::Large::until(large, turn)))
        }
        (Method::Get, "/api/export/job") => {
            let jobs = export_jobs();
            json_response(200, &jobs.get(&cx.me.user).map_or_else(|| serde_json::json!({ "job": 0, "running": false }), ExportJob::json))
        }
        (Method::Post, "/api/export/job/cancel") => {
            let mut jobs = export_jobs();
            let Some(j) = jobs.get_mut(&cx.me.user).filter(|j| j.running) else {
                return Some(refuse(409, "no export of yours is under way"));
            };
            // (Waiting for its turn: it never starts. Under way: it stops at its next tile or step.)
            j.cancelled = true;
            if j.started {
                crate::generator::cancel_export();
            }
            json_response(200, &j.json())
        }
        (Method::Post, "/api/publish") => {
            let name = query.text("name");
            let dry = query.one("dry");
            match publish_request(&name, &query.text("note"), dry) {
                Ok(v) => {
                    crate::audit::log(
                        if dry { "publish-check" } else { "publish" },
                        Some(&name),
                        true,
                        v["pr_urls"]["nwn_module"].as_str().unwrap_or(""),
                    );
                    json_response(200, &v)
                }
                Err(e) => {
                    crate::audit::log("publish", Some(&name), false, &format!("{e:#}"));
                    fail(400, &e)
                }
            }
        }
        // Publishing without a review service: what a package of the area would hold, and the package as a zip.
        (Method::Post, "/api/package") => match package_request(&query.text("name"), query.one("whole")) {
            Ok(v) => json_response(200, &v),
            Err(e) => fail(400, &e),
        },
        (Method::Get, "/api/package-download") => {
            let name = query.text("name");
            match package_download(&name, query.one("whole")) {
                Ok((zip, file)) => {
                    crate::audit::log("package", Some(&name), true, &file);
                    Response::from_data(zip)
                        .with_header(response_header("Content-Type", "application/zip"))
                        .with_header(response_header("Content-Disposition", format!("attachment; filename=\"{file}\"")))
                }
                Err(e) => fail(400, &e),
            }
        }
        // Try on dev: the areas Publish would send, on the dev server with no restart (one trial per builder).
        (Method::Get, "/api/dev-trial") => match crate::devtrial::status(query.flag("touch")) {
            Ok(mut v) => {
                v["join"] = crate::config::dev_join().into();
                json_response(200, &v)
            }
            Err(e) => fail(502, &e),
        },
        (Method::Post, "/api/dev-trial") => {
            let name = query.text("name");
            match trial_request(&name, query.one("whole"), &query.text("note")) {
                Ok(v) => {
                    let areas: Vec<&str> = v["revs"].as_object().into_iter().flatten().map(|(a, _)| a.as_str()).collect();
                    crate::audit::log("dev-trial", Some(&name), true, &areas.join(", "));
                    json_response(200, &v)
                }
                Err(e) => {
                    crate::audit::log("dev-trial", Some(&name), false, &format!("{e:#}"));
                    fail(400, &e)
                }
            }
        }
        (Method::Post, "/api/dev-trial/release") => match crate::devtrial::release() {
            Ok(v) => {
                crate::audit::log("dev-trial-release", None, true, "");
                json_response(200, &v)
            }
            Err(e) => fail(400, &e),
        },
        (Method::Post, "/api/publish-module") => {
            let module = query.text("module");
            let dry = query.one("dry");
            match publish_module_request(&module, &query.text("note"), dry) {
                Ok(v) => {
                    crate::audit::log(
                        if dry { "publish-check" } else { "publish" },
                        Some(&module),
                        true,
                        &format!("module: {}", v["pr_urls"]["nwn_module"].as_str().unwrap_or("")),
                    );
                    json_response(200, &v)
                }
                Err(e) => {
                    crate::audit::log("publish", Some(&module), false, &format!("module: {e:#}"));
                    fail(400, &e)
                }
            }
        }
        (Method::Post, "/api/version") => match version_request(&query.text("name"), query.get("note")) {
            Ok(v) => {
                crate::audit::log("version", query.get("name").as_deref(), true, v["commit"].as_str().unwrap_or(""));
                json_response(200, &v)
            }
            Err(e) => {
                crate::audit::log("version", query.get("name").as_deref(), false, &format!("{e:#}"));
                fail(400, &e)
            }
        },
        _ => return None,
    })
}

/// An export or a check of area `area` from the editor's request (`query`, `body`), recorded in the activity log: its status and
/// JSON (the report, or `{ error }`). `turn` is called once the heavy jobs before it are done; false: it was cancelled meanwhile.
/// [`/api/game-check`](route): `body` is `{kind, atmosphere, links: [validate::Link], waypoints: [tag], doors: [tag]}`, the last two
/// the area's own. Answers `{findings, skipped}`.
fn game_check(area: &str, body: &[u8]) -> Result<serde_json::Value> {
    #[derive(serde::Deserialize)]
    struct Ask {
        #[serde(default)]
        kind: String,
        #[serde(default)]
        atmosphere: serde_json::Value,
        #[serde(default)]
        links: Vec<crate::validate::Link>,
        #[serde(default)]
        waypoints: Vec<String>,
        #[serde(default)]
        doors: Vec<String>,
    }
    let ask: Ask = serde_json::from_slice(body).context("the game check's JSON")?;
    let (mut findings, mut skipped) = (Vec::new(), Vec::new());
    if ask.kind.is_empty() || ask.kind == "surface" {
        crate::skies::game_check(area, &ask.atmosphere, &mut findings, &mut skipped);
    }
    if !ask.links.is_empty() {
        match crate::review::refs() {
            Some(refs) => {
                let low = |v: &[String]| v.iter().map(|t| t.to_ascii_lowercase()).collect();
                findings.extend(crate::validate::links(&ask.links, &refs, &low(&ask.waypoints), &low(&ask.doors)));
            }
            None => skipped.push("links: this engine has no review service, so the module's door and waypoint tags are unknown".into()),
        }
    }
    findings.sort_by_key(|f| if f.level == "error" { 0 } else { 1 });
    Ok(serde_json::json!({ "findings": findings, "skipped": skipped }))
}

fn export_answer(query: &str, body: &[u8], check: bool, area: &str, turn: &dyn Fn() -> bool) -> (u16, serde_json::Value) {
    let asked = check.then(|| check_digest(query, body));
    if let Some(report) = asked.as_ref().and_then(|d| repeat_check(query, body, d)) {
        return (200, report);
    }
    let done = {
        let _job = super::job_as(format!("the {} of {area}", if check { "path check" } else { "export" }));
        if turn() { export_request(query, body, check) } else { Err(crate::generator::Cancelled.into()) }
    };
    // (An export writes a module and a hak, of sizes known only now: measured again. A check is measured with the next walk.)
    if check {
        crate::quota::wrote(body.len() as u64);
    } else {
        crate::quota::forget();
    }
    match done {
        Ok(mut report) => {
            // (Where the module was built and installed, as the builder knows it: crate::workspace::shown.)
            for key in ["module", "installed_module"] {
                if let Some(path) = report[key].as_str().map(std::path::PathBuf::from) {
                    report[key] = crate::workspace::shown(&path).into();
                }
            }
            // (Checks run all the time as someone edits: only exports are recorded, their routes counted as the editor counts them.)
            if !check {
                crate::audit::log("export", Some(area), true, &crate::generator::routes_work(&report));
            }
            if let Some(d) = asked {
                keep_check(area, d, &report);
            }
            (200, report)
        }
        Err(e) => {
            let msg = format!("{e:#}");
            progress!("export failed: {msg}");
            // Being turned away (an ended assignment, a taken name) is recorded either way.
            if e.downcast_ref::<super::areas::Denied>().is_some() {
                crate::audit::log("denied", Some(area), false, &format!("{}: {msg}", if check { "check" } else { "export" }));
            } else if !check {
                crate::audit::log("export", Some(area), false, &msg);
            }
            let cancelled = e.downcast_ref::<crate::generator::Cancelled>().is_some();
            (400, serde_json::json!({ "error": crate::workspace::scrub(&msg), "cancelled": cancelled }))
        }
    }
}

/// How long a path check's answer stands for the same request: as long as the blueprints a check reads are kept
/// (things.rs), so a repeat sees nothing older than a fresh check could.
const CHECK_KEPT: std::time::Duration = std::time::Duration::from_secs(120);

/// Each builder's last path check of each area: (area, the digest of what it was asked) and when, and its answer. The editor's
/// Live check asks again after edits that change nothing it sends, and a large area's check takes many seconds of every core.
type Checks = std::collections::HashMap<(String, String), ([u8; 32], std::time::Instant, serde_json::Value)>;

fn checks() -> std::sync::MutexGuard<'static, Checks> {
    static CHECKS: std::sync::LazyLock<std::sync::Mutex<Checks>> = std::sync::LazyLock::new(Default::default);
    CHECKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A digest of a check's request and of the area's last export, which a check compares against.
fn check_digest(query: &str, body: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(crate::workspace::acting_user().as_bytes());
    h.update([0]);
    h.update(query.as_bytes());
    h.update([0]);
    h.update(body);
    let name = Query::new(query).text("name");
    if area_name_ok(&name)
        && let Ok(m) = std::fs::metadata(exports_dir().join(format!("{name}.json")))
    {
        h.update(m.len().to_le_bytes());
        h.update(format!("{:?}", m.modified().ok()).as_bytes());
    }
    h.finalize().into()
}

/// The answer of the same check asked again within [`CHECK_KEPT`], once its guards still let it through (an assignment may
/// have ended since).
fn repeat_check(query: &str, body: &[u8], digest: &[u8; 32]) -> Option<serde_json::Value> {
    let r = request_parts(query, body).ok()?;
    let key = (crate::workspace::acting_user(), Query::new(query).text("name"));
    let report = {
        let checks = checks();
        let (d, at, report) = checks.get(&key)?;
        (d == digest && at.elapsed() < CHECK_KEPT).then(|| report.clone())?
    };
    (guard_new_name(&r.name).is_ok() && guard_assignment(&r.name, &r.imports).is_ok()).then_some(report)
}

/// Keeps a check's answer for [`repeat_check`]; drops the ones too old to be used.
fn keep_check(area: &str, digest: [u8; 32], report: &serde_json::Value) {
    let mut checks = checks();
    checks.retain(|_, (_, at, _)| at.elapsed() < CHECK_KEPT);
    checks.insert((crate::workspace::acting_user(), area.to_string()), (digest, std::time::Instant::now(), report.clone()));
}

/// A builder's export job under way or last ended (`/api/export/job`). Jobs take turns with every other heavy job (`job()`);
/// each builder has one at a time.
#[derive(Default)]
struct ExportJob {
    id: u64,
    area: String,
    running: bool,
    /// Its turn came: the export's progress is its own.
    started: bool,
    /// Its progress when it ended.
    progress: Option<serde_json::Value>,
    error: Option<String>,
    /// Its builder cancelled it.
    cancelled: bool,
    result: Option<serde_json::Value>,
}

impl ExportJob {
    fn json(&self) -> serde_json::Value {
        let progress = match &self.progress {
            Some(p) => p.clone(),
            None if self.started => crate::generator::export_progress(),
            // (What it waits behind and for how long: one that never starts says why.)
            None => match super::turn_holder() {
                Some((what, s)) => {
                    serde_json::json!({ "step": "waiting", "waiting_on": what, "waiting_on_for": (s * 10.0).round() / 10.0 })
                }
                None => serde_json::json!({ "step": "waiting" }),
            },
        };
        serde_json::json!({
            "job": self.id, "area": self.area, "running": self.running, "progress": progress, "error": self.error,
            "cancelled": self.cancelled, "result": self.result,
        })
    }
}

/// Starts `work` as this builder's export job of `label` (one at a time; refused while theirs runs) on a thread of its own, as
/// the request's thread would run it: the job's JSON, answered 202. `work` gets the job's turn, which it calls once it holds the
/// engine's job lock (false: cancelled while waiting), and gives the answer's status and JSON. An export of several areas (a
/// canvas's pieces) runs the same way, each piece's export reporting its progress in turn.
pub(super) fn start_job(
    cx: &Ask<'_>,
    label: &str,
    work: impl FnOnce(&dyn Fn() -> bool) -> (u16, serde_json::Value) + Send + 'static,
) -> Answer {
    let user = cx.me.user.clone();
    let n = {
        let mut jobs = export_jobs();
        if jobs.get(&user).is_some_and(|j| j.running) {
            return refuse(409, "an export of yours is under way: wait for it to finish, or cancel it");
        }
        let n = NEXT_JOB.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        jobs.insert(user.clone(), ExportJob { id: n, area: label.to_string(), running: true, ..ExportJob::default() });
        n
    };
    let (admin, workspace, address) = (cx.me.admin, crate::workspace::user(), crate::audit::address());
    let who = user.clone();
    std::thread::spawn(move || {
        // (As the request's own thread would: whose workspace, who acts, from where.)
        crate::workspace::set_user(workspace);
        crate::workspace::set_acting(&who, admin);
        crate::audit::set_address(address);
        // (Its turn comes once the exports before it are done: its progress is the export's from then on.)
        let turn = || {
            let mut jobs = export_jobs();
            let Some(j) = jobs.get_mut(&who).filter(|j| j.id == n) else { return false };
            j.started = !j.cancelled;
            crate::generator::reset_progress();
            j.started
        };
        let (status, answer) = work(&turn);
        if let Some(j) = export_jobs().get_mut(&who).filter(|j| j.id == n) {
            j.running = false;
            j.progress = Some(if j.started { crate::generator::export_progress() } else { serde_json::json!({ "step": "failed" }) });
            if status == 200 {
                // (A cancel too late: it got through.)
                j.cancelled = false;
                j.result = Some(answer);
            } else {
                j.error = Some(answer["error"].as_str().unwrap_or("the export failed").to_string());
                j.cancelled = answer["cancelled"] == true;
            }
        }
    });
    json_response(202, &export_jobs()[&user].json())
}

/// Names what the acting builder's running export job is on (a canvas export: its piece), shown as the job's `area`.
pub(super) fn job_label(label: &str) {
    if let Some(j) = export_jobs().get_mut(&crate::workspace::acting_user()).filter(|j| j.running) {
        j.area = label.to_string();
    }
}

/// Whether `user`'s export job is on area `area` and not finished (waiting for its turn, or under way).
pub(super) fn export_running(user: &str, area: &str) -> bool {
    export_jobs().get(user).is_some_and(|j| j.running && j.area == area)
}

/// Each builder's export job, by user.
fn export_jobs() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, ExportJob>> {
    static JOBS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, ExportJob>>> =
        std::sync::LazyLock::new(Default::default);
    JOBS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

static NEXT_JOB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What an export's query string may no longer carry: lists and objects, which come in its body's JSON (see [`export_request`]).
/// They made the request's line grow with the area (an area's entrances, its water's shores), up to the 1 MB a request's head
/// may take.
const IN_BODY: [&str; 4] = ["palette", "water", "entrances", "atmosphere"];

/// Export (or with `check`, only analyse: the editor's Check paths, in a scratch folder so the last export's files, which
/// re-exports read, stay).
///
/// The query string has the area's name and its simple settings: `tiles`, `tilesY`, `shadow`, `module`, `kind`, `roof`,
/// `rock` (the roof over the floor, when not 6 m) and `clearance`. The body is the heights (f32 a sample, rows from the south), then the paint (one byte a sample: an index into the
/// palette), then JSON: `palette` (the paint's texture ids), `blend` (soft paint's second texture and weight, two bytes a sample
/// in base64, see heightmap.rs; in the JSON so an older engine ignores it), `cover` (crate::cover), `water`, `chasm`, `lights`, `entrances`, `atmosphere`, `objects`,
/// `things`, `settings`, `originals`, `groups` (the editor's saved groups, kept in the header) and `ambience`. A query string that
/// still has one of [`IN_BODY`] (an editor older than this engine) is refused.
pub(super) fn export_request(query: &str, body: &[u8], check: bool) -> Result<serde_json::Value> {
    let r = request_parts(query, body)?;
    export_area(&r.name, r.header, r.heights, r.materials, r.blend.as_flattened(), &r.imports, check)
}

/// Area `name` as the editor last saved it, read as its export would read it (None: never saved, and not imported either): what
/// an import's `keep.json` fingerprints are checked against. Its files are written to a scratch folder of the exports.
pub(super) fn saved_terrain(name: &str) -> Result<Option<std::sync::Arc<crate::heightmap::Heightmap>>> {
    let saved = areas_dir().join(format!("{name}.json"));
    let Ok(text) = crate::atomic::read_to_string(&saved) else {
        // (freshly imported, never saved: the import's own header)
        let header = exports_dir().join(format!("{name}.json"));
        return if header.is_file() { crate::heightmap::read(&header).map(Some) } else { Ok(None) };
    };
    let r = crate::editor_area::request(&text)?;
    let p = request_parts(&r.query, &r.body)?;
    let dir = exports_dir().join(".tile-swap");
    std::fs::create_dir_all(&dir)?;
    let mut header = p.header;
    crate::atomic::write(&dir.join(format!("{name}.f32")), p.heights)?;
    header["data"] = format!("{name}.f32").into();
    if p.materials.is_empty() {
        if let Some(h) = header.as_object_mut() {
            h.remove("palette");
        }
    } else {
        crate::atomic::write(&dir.join(format!("{name}.materials")), p.materials)?;
        header["materials"] = format!("{name}.materials").into();
    }
    let blend = p.blend.as_flattened();
    if !p.materials.is_empty() && blend.chunks(2).any(|b| b[1] > 0) {
        crate::atomic::write(&dir.join(format!("{name}.blend")), blend)?;
        header["blend"] = format!("{name}.blend").into();
    }
    let json = dir.join(format!("{name}.json"));
    crate::atomic::write(&json, serde_json::to_string_pretty(&header)?.as_bytes())?;
    crate::heightmap::read(&json).map(Some)
}

/// What [`export_request`] reads of a request, checked, before anything is written.
struct Parts<'a> {
    name: String,
    header: serde_json::Value,
    heights: &'a [u8],
    materials: &'a [u8],
    blend: Vec<[u8; 2]>,
    imports: Vec<String>,
}

fn request_parts<'a>(query: &str, body: &'a [u8]) -> Result<Parts<'a>> {
    let query = Query::new(query);
    if let Some(key) = IN_BODY.iter().find(|k| query.raw(k).is_some()) {
        anyhow::bail!(
            "the export's {key} goes in the request's JSON body now, not its query string: this editor is older than the engine, \
             reload the page"
        );
    }
    let param = |k: &str| query.get(k);
    // Checked before anything is written: the name becomes file names in the exports folder.
    let name = checked_area_name(&query.required("name")?)?;
    // Tiles across, and up (as many as across when not given).
    let tiles: usize = query.required("tiles")?.parse().context("tiles")?;
    let tiles_y: usize = match param("tilesY") {
        Some(v) => v.parse().context("tilesY")?,
        None => tiles,
    };
    anyhow::ensure!(TILES.contains(&tiles) && TILES.contains(&tiles_y), "an area is 3 to 32 tiles each way, not {tiles} by {tiles_y}");
    let (nx, ny) = (tiles * 16 + 1, tiles_y * 16 + 1);
    // The band round the area, its halo (samples a side): the heights and paint cover it too, the area in their middle.
    let halo: usize = match param("halo") {
        Some(v) => v.parse().context("halo")?,
        None => 0,
    };
    anyhow::ensure!(
        halo.is_multiple_of(16) && halo <= crate::heightmap::MAX_HALO_TILES * 16,
        "halo {halo}: whole tiles of samples (16 a tile), at most {} tiles",
        crate::heightmap::MAX_HALO_TILES
    );
    let samples = (nx + 2 * halo) * (ny + 2 * halo);
    // Heights, then the paint and the JSON, when there are (see above).
    let (heights, rest) = body.split_at(body.len().min(samples * 4));
    let (materials, tail) = if rest.len() >= samples { rest.split_at(samples) } else { (rest, &[][..]) };
    let extra: serde_json::Value = if tail.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(tail).context("the JSON after the heights and materials")?
    };
    anyhow::ensure!(
        heights.len() == samples * 4,
        "expected {} bytes of heights for {tiles} by {tiles_y} tiles and a halo of {halo}, got {}",
        samples * 4,
        body.len()
    );
    let palette: Vec<String> = match extra.get("palette").filter(|p| !p.is_null()) {
        Some(p) => serde_json::from_value(p.clone()).context("palette: a list of texture ids")?,
        None => Vec::new(),
    };
    let blend = match extra.get("blend").and_then(serde_json::Value::as_str).filter(|b| !b.is_empty() && !materials.is_empty()) {
        Some(b) => {
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD.decode(b).context("blend: not base64")?;
            crate::heightmap::blend_of(&bytes, samples, palette.len())?
        }
        None => Vec::new(),
    };
    // (Anything built from an existing area: its imports are named in the paint's palette and in its objects.)
    let imports = imports_in(&palette, &extra);
    let mut header = serde_json::json!({
        "name": name, "tiles": tiles, "tilesY": tiles_y, "spacing": 0.625, "width": nx, "height": ny,
    });
    if halo > 0 {
        header["halo"] = halo.into();
    }
    if !materials.is_empty() {
        header["palette"] = palette.into();
    }
    if let Some(v) = query.number::<f64>("shadow") {
        header["shadow"] = v.into();
    }
    // The module it goes in (another area's, to link them), else its own.
    let module = param("module").filter(|m| short_name_ok(m)).map_or_else(|| name.clone(), |m| m.to_ascii_lowercase());
    header["module"] = module.into();
    if let Some(kind) = param("kind").filter(|k| k == "underground" || k == "interior") {
        header["kind"] = kind.into();
        if let Some(r) = query.number::<f64>("roof") {
            header["roof"] = r.into();
        }
        if let Some(r) = query.number::<f64>("rock").filter(|r| *r > 0.0) {
            header["rock"] = r.into();
        }
        if let Some(c) = query.number::<f64>("clearance").filter(|c| *c > 0.0) {
            header["clearance"] = c.into();
        }
    }
    if let Some(objects) = extra.get("objects") {
        header["objects"] = objects.clone();
    }
    // The things the editor placed (creatures, triggers...), the area's own settings, its particles, its drawn waterfalls and its
    // export settings.
    for key in ["things", "settings", "originals", "ambience", "falls", "export", "bridges", "walls"] {
        if let Some(v) = extra.get(key).filter(|v| !v.is_null()) {
            header[key] = v.clone();
        }
    }
    if let Some(entrances) = extra.get("entrances").filter(|e| !e.is_null()) {
        header["entrances"] = entrances.clone();
    }
    // The editor's saved groups stay with its objects (crate::groups); the game gets nothing of them.
    if let Some(groups) = extra.get("groups").filter(|g| !g.is_null()) {
        crate::groups::check(groups)?;
        if groups.as_array().is_some_and(|g| !g.is_empty()) {
            header["groups"] = groups.clone();
        }
    }
    // The design layers too (crate::layers): the builder's organisation of the curves; a hidden one's are exported as any.
    if let Some(layers) = extra.get("layers").filter(|l| !l.is_null()) {
        crate::layers::check(layers)?;
        if layers.as_array().is_some_and(|l| !l.is_empty()) {
            header["layers"] = layers.clone();
        }
    }
    // (The editor gives the water's samples and the chasm's in the area's own grid; with a halo the header counts them in the
    // larger one.)
    if let Some(water) = extra.get("water") {
        header["water"] = into_halo_water(water, nx, ny, halo);
    }
    // (checked as the header is read, `heightmap::chasm_of` and `heightmap::lights_of`)
    for key in ["chasm", "lights"] {
        if let Some(v) = extra.get(key).filter(|v| !v.is_null()) {
            header[key] = if key == "chasm" { into_halo_chasm(v, nx, ny, halo)? } else { v.clone() };
        }
    }
    // (one byte a sample of the area's own grid, checked as the header is read: crate::cover)
    if let Some(c) = extra.get("cover").filter(|c| !c.is_null()) {
        header["cover"] = c.clone();
    }
    if let Some(a) = extra.get("atmosphere") {
        header["atmosphere"] = a.clone();
    }
    Ok(Parts { name, header, heights, materials, blend, imports })
}

/// Exports (or with `check`, only analyses) area `name` from its `header` as the engine reads it (grids counted with its halo,
/// without its file names, which this gives), its `heights`, `materials` (empty: unpainted) and `blend` layer (two bytes a
/// sample, empty: none): the editor's export of one area, and each piece of a canvas's. `imports` are the existing areas it is built from, whose assignments must stand.
pub(super) fn export_area(
    name: &str,
    mut header: serde_json::Value,
    heights: &[u8],
    materials: &[u8],
    blend: &[u8],
    imports: &[String],
    check: bool,
) -> Result<serde_json::Value> {
    // On a team server: a new area can't take an existing area's name, and
    // anything built from an existing area needs the assignment to stand.
    guard_new_name(name)?;
    // (guard_assignment also refuses an import named with anything but a plain name.)
    guard_assignment(name, imports)?;
    let dir = if check { exports_dir().join(".check") } else { exports_dir() };
    std::fs::create_dir_all(&dir)?;
    // The ground the installed module was last built on, so its objects can follow the terrain's changes.
    let old = previous_heights(&dir, name);
    // The last export's header, a check's too: the scratch copy is only the last check's, by which an entrance undone and
    // redone between checks looked like a taken-out entrance's id given again.
    // (Freshly imported, not exported since: the installed module has never had this light, whatever the header says.)
    // (One that can't be read stops the export: taken as none, the area's entrance ids would start again, and a door's tag
    // could be given twice.)
    let old_header = match crate::atomic::read(&exports_dir().join(format!("{name}.json"))) {
        Ok(d) => Some(serde_json::from_slice::<serde_json::Value>(&d).with_context(|| {
            format!("{name}'s last export ({name}.json in its exports) doesn't parse: nothing was exported; restore it, or remove it to export afresh")
        })?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => anyhow::bail!("{name}'s last export ({name}.json in its exports) can't be read ({e}): nothing was exported; fix or restore it"),
    };
    let just_imported = old_header.as_ref().is_some_and(|h| h["imported"].as_bool() == Some(true));
    // The entrances (each with its id) and the area's next entrance id, which never goes down: an id is never given twice.
    let entrance_next = crate::heightmap::next_entrance_id(&header["entrances"], old_header.as_ref())?;
    let old_settings = old_header.as_ref().filter(|_| !just_imported).map(|h| h["settings"].clone());
    let old_originals = old_header.as_ref().map(|h| h["originals"].clone()).filter(serde_json::Value::is_object);
    let old_atmosphere = old_header.filter(|_| !just_imported).map(|h| h["atmosphere"].clone());
    // (A check works in its own folder and never installs anything: nothing of it needs putting back.)
    let rollback = (!check).then(|| Rollback::of(&dir, name));
    crate::atomic::write(&dir.join(format!("{name}.f32")), heights)?;
    header["data"] = format!("{name}.f32").into();
    if materials.is_empty() {
        if let Some(h) = header.as_object_mut() {
            h.remove("palette");
        }
    } else {
        crate::atomic::write(&dir.join(format!("{name}.materials")), materials)?;
        header["materials"] = format!("{name}.materials").into();
    }
    // (All weights 0 is no layer: the export is the same as without one.)
    if !materials.is_empty() && blend.chunks(2).any(|p| p[1] > 0) {
        crate::atomic::write(&dir.join(format!("{name}.blend")), blend)?;
        header["blend"] = format!("{name}.blend").into();
    } else {
        let _ = std::fs::remove_file(dir.join(format!("{name}.blend")));
    }
    header["entranceNextId"] = entrance_next.into();
    // Without one (an export not from the editor), the last one carries on.
    if header["atmosphere"].is_null()
        && let Some(a) = old_atmosphere.as_ref().filter(|a| a.is_object())
    {
        header["atmosphere"] = a.clone();
    }
    let json = dir.join(format!("{name}.json"));
    crate::atomic::write(&json, serde_json::to_string_pretty(&header)?.as_bytes())?;
    if check {
        return crate::generator::check(&json);
    }
    let before = crate::generator::Before {
        heights: old,
        atmosphere: old_atmosphere,
        settings: old_settings,
        originals: old_originals,
        just_imported,
        things: header["things"].is_array(),
    };
    let report = crate::generator::export(&json, &before)?;
    if let Some(r) = rollback {
        r.keep();
    }
    Ok(report)
}

/// What an export replaces before it knows whether it will work, held so a failure can put it back: the last export's header,
/// heights and paint (what the next export compares against: `old_atmosphere`, `old_settings`, `previous_heights`) and the
/// area's hak. Without this, an export that failed (a missing model, say) left its header behind as "the last export", the next
/// one saw no change in light, fog or settings and didn't write them to the module, and objects followed the failed attempt's
/// ground. Put back when dropped (an error or a panic) before [`Rollback::keep`].
///
/// Each file is held by a hard link beside it (`.<file>.rollback`), not read into memory: a 32 by 32 area's hak is over 100 MB.
/// That works because an export replaces each of them by a rename ([`crate::atomic::write`]), which leaves the link holding the
/// old file; a file written in place would change under the link too.
struct Rollback {
    /// Each file, and its link (None: it wasn't there).
    files: Vec<(std::path::PathBuf, Option<std::path::PathBuf>)>,
    kept: bool,
}

impl Rollback {
    fn of(dir: &Path, name: &str) -> Rollback {
        let mut paths: Vec<std::path::PathBuf> =
            ["json", "f32", "materials", "blend"].iter().map(|e| dir.join(format!("{name}.{e}"))).collect();
        paths.extend(crate::workspace::nwn_folder("hak").map(|d| d.join(format!("{name}.hak"))));
        Rollback::holding(paths)
    }

    /// A rollback of these files.
    fn holding(paths: Vec<std::path::PathBuf>) -> Rollback {
        let files = paths
            .into_iter()
            .map(|p| {
                let held = Rollback::link_of(&p);
                // (One left by a server that stopped in the middle of an export: what is in place now is newer.)
                let _ = std::fs::remove_file(&held);
                // (Without hard links, a copy.)
                let was = p.is_file() && (std::fs::hard_link(&p, &held).is_ok() || std::fs::copy(&p, &held).is_ok());
                (p, was.then_some(held))
            })
            .collect();
        Rollback { files, kept: false }
    }

    /// Where `path`'s old file is held: a hidden name beside it.
    fn link_of(path: &Path) -> std::path::PathBuf {
        let name = path.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
        path.with_file_name(format!(".{name}.rollback"))
    }

    /// The export worked: what it wrote stays.
    fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for Rollback {
    fn drop(&mut self) {
        for (path, held) in &self.files {
            if self.kept {
                if let Some(h) = held {
                    let _ = std::fs::remove_file(h);
                }
                continue;
            }
            let put_back = match held {
                Some(h) => std::fs::rename(h, path),
                None => std::fs::remove_file(path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
            };
            if let Err(e) = put_back {
                progress!("a failed export couldn't put back {}: {e:#}", path.display());
            }
        }
    }
}

/// Water bodies `water` as the editor gives them (samples of an `nx` by `ny` area's own grid) counted in a grid `halo` samples wider
/// on each side: each one's seed and bounds moved by `halo`. A bound on the area's edge (an import's water, bounded to its tile)
/// moves out to the grid's, so the water carries on over the band instead of stopping at the edge.
fn into_halo_water(water: &serde_json::Value, nx: usize, ny: usize, halo: usize) -> serde_json::Value {
    let mut water = water.clone();
    if halo == 0 {
        return water;
    }
    for b in water.as_array_mut().into_iter().flatten() {
        // (a coast's sea past the area's edge is seeded there, below 0)
        for k in ["i", "j"] {
            if let Some(v) = b[k].as_i64() {
                b[k] = (v + halo as i64).into();
            }
        }
        // (a coast's sea may run out past the edge: its bounds then reach below 0)
        if let Some(bounds) = b["bounds"].as_array_mut() {
            let last = |k: usize| if k.is_multiple_of(2) { nx } else { ny } as i64 - 1;
            let inside =
                bounds.len() == 4 && bounds.iter().enumerate().all(|(k, v)| v.as_i64().is_some_and(|x| (0..=last(k)).contains(&x)));
            for (k, v) in bounds.iter_mut().enumerate() {
                if let Some(x) = v.as_i64() {
                    *v = match k {
                        0 | 1 if inside && x == 0 => 0,
                        2 | 3 if inside && x == last(k) => last(k) + 2 * halo as i64,
                        _ => (x + halo as i64).max(0),
                    }
                    .into();
                }
            }
        }
    }
    water
}

/// Chasm runs `runs` over an `nx` by `ny` area's samples, counted in a grid `halo` samples wider on each side (a run that
/// crosses a row's end splits there).
fn into_halo_chasm(runs: &serde_json::Value, nx: usize, ny: usize, halo: usize) -> Result<serde_json::Value> {
    if halo == 0 {
        return Ok(runs.clone());
    }
    let mask = crate::heightmap::chasm_of(runs, nx * ny)?;
    let fw = nx + 2 * halo;
    let mut out: Vec<[usize; 2]> = Vec::new();
    for j in 0..ny {
        let mut i = 0;
        while i < nx {
            if !mask[j * nx + i] {
                i += 1;
                continue;
            }
            let first = i;
            while i < nx && mask[j * nx + i] {
                i += 1;
            }
            out.push([(j + halo) * fw + first + halo, i - first]);
        }
    }
    Ok(serde_json::json!(out))
}

/// The heights of the last export of `name`, if its files are complete (with a halo, the area's own out of its middle).
fn previous_heights(dir: &Path, name: &str) -> Option<crate::heightmap::Heightmap> {
    let header: serde_json::Value = serde_json::from_str(&crate::atomic::read_to_string(&dir.join(format!("{name}.json"))).ok()?).ok()?;
    let tiles = header["tiles"].as_u64()? as usize;
    let tiles_y = header["tilesY"].as_u64().map_or(tiles, |v| v as usize);
    let (nx, ny) = (tiles * 16 + 1, tiles_y * 16 + 1);
    let halo = header["halo"].as_u64().unwrap_or(0) as usize;
    let bytes = crate::atomic::read(&dir.join(format!("{name}.f32"))).ok()?;
    let fw = nx + 2 * halo;
    if bytes.len() != fw * (ny + 2 * halo) * 4 {
        return None;
    }
    let bytes: Vec<u8> =
        (0..ny).flat_map(|j| bytes[((j + halo) * fw + halo) * 4..((j + halo) * fw + halo + nx) * 4].iter().copied()).collect();
    Some(crate::heightmap::Heightmap {
        name: name.to_string(),
        tiles,
        tiles_y,
        spacing: 0.625,
        width: nx,
        height: ny,
        data: bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
        materials: Vec::new(),
        blend: Vec::new(),
        cover: Vec::new(),
        palette: Vec::new(),
        atmosphere: None,
        export: None,
        things: Vec::new(),
        settings: None,
        originals: None,
        water: Vec::new(),
        shadow: None,
        lights: Vec::new(),
        entrances: Vec::new(),
        objects: Vec::new(),
        ambience: Vec::new(),
        falls: Vec::new(),
        underground: false,
        interior: false,
        roof: None,
        ceiling: Vec::new(),
        cap: Vec::new(),
        rim: Vec::new(),
        serial: 0,
        halo: None,
        tag_prefix: name.to_string(),
        normals: Default::default(),
        walk_deep: Default::default(),
        bridges: Vec::new(),
        halo_bridges: Vec::new(),
        walls: Vec::new(),
    })
}

/// How many tiles an area may be each way (as `heightmap::load` checks once the files are written).
const TILES: std::ops::RangeInclusive<usize> = 3..=32;

/// The header of `name`'s last export (`<name>.json` in the exports folder), the file a publish or a package is built from.
fn exported(name: &str) -> Result<serde_json::Value> {
    crate::atomic::read(&exports_dir().join(format!("{name}.json")))
        .ok()
        .and_then(|d| serde_json::from_slice(&d).ok())
        .with_context(|| format!("{name} hasn't been exported yet"))
}

/// Refuses `header`'s area unless the acting builder may build on it and on every import it uses (see [`guard_assignment`]).
fn guard_area(name: &str, header: &serde_json::Value) -> Result<()> {
    let palette: Vec<String> = header["palette"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
    guard_assignment(name, &imports_in(&palette, header))
}

/// The last export of `name`, once the name, the production name and the assignment checks pass: the one gate that a publish,
/// a package and a module publish all go through, so they can't drift apart.
pub(super) fn guarded_export(name: &str) -> Result<serde_json::Value> {
    anyhow::ensure!(area_name_ok(name), "bad area name {name:?}");
    guard_new_name(name)?;
    let header = exported(name)?;
    guard_area(name, &header)?;
    Ok(header)
}

/// Every area exported into `module`, sorted by name: an area's module is its header's `module`, else its own name.
pub(super) fn areas_in_module(module: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for e in std::fs::read_dir(exports_dir()).into_iter().flatten().flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        let Some(name) = file.strip_suffix(".json").filter(|n| area_name_ok(n)) else { continue };
        let Some(h) = crate::atomic::read(&e.path()).ok().and_then(|d| serde_json::from_slice::<serde_json::Value>(&d).ok()) else {
            continue;
        };
        if h["tiles"].is_u64() && h["module"].as_str().unwrap_or(name) == module {
            names.push(name.to_string());
        }
    }
    names.sort();
    names
}

/// Publishes the last export of `name` as PRs (or, with `dry`, only checks what they would hold).
pub(super) fn publish_request(name: &str, note: &str, dry: bool) -> Result<serde_json::Value> {
    guarded_export(name)?;
    let findings = crate::publish::findings(name)?;
    refuse_errors(&findings, dry)?;
    let mut v = crate::publish::publish(name, note, dry)?;
    v["findings"] = serde_json::to_value(&findings)?;
    Ok(v)
}

/// What the check found wrong stops a real publish (a check on its own only reports it).
fn refuse_errors(findings: &[crate::validate::Finding], dry: bool) -> Result<()> {
    let errors: Vec<String> = findings
        .iter()
        .filter(|f| f.level == "error")
        .map(|f| if f.what.is_empty() { f.msg.clone() } else { format!("{}: {}", f.what, f.msg) })
        .collect();
    anyhow::ensure!(
        dry || errors.is_empty(),
        "fix these first ({} problem{}): {}",
        errors.len(),
        if errors.len() == 1 { "" } else { "s" },
        errors.iter().take(5).cloned().collect::<Vec<_>>().join("; ")
    );
    Ok(())
}

/// Tries `name` (or with `whole` its module) on dev: the areas a publish would send, checked as a publish is.
fn trial_request(name: &str, whole: bool, note: &str) -> Result<serde_json::Value> {
    let (names, findings) = package_areas(name, whole, false)?;
    let mut v = crate::devtrial::start(&names, note)?;
    v["findings"] = serde_json::to_value(&findings)?;
    Ok(v)
}

/// The areas a package, a publish or a trial on dev covers: `name`, or with `whole` every area exported into its module; each checked
/// (name guard, assignment, the pre-publish findings). Errors stop a package (not its check, `dry`).
fn package_areas(name: &str, whole: bool, dry: bool) -> Result<(Vec<String>, Vec<crate::validate::Finding>)> {
    checked_area_name(name)?;
    let names: Vec<String> = if whole {
        let header = exported(name)?;
        areas_in_module(header["module"].as_str().unwrap_or(name))
    } else {
        vec![name.to_string()]
    };
    anyhow::ensure!(!names.is_empty(), "no area has been exported");
    let findings = checked_areas(&names, dry)?;
    Ok((names, findings))
}

/// Each of `names` checked as a publish checks it (name guard, assignment, the pre-publish findings, each named when there are
/// several). Errors stop it unless `dry`.
pub(super) fn checked_areas(names: &[String], dry: bool) -> Result<Vec<crate::validate::Finding>> {
    let mut findings = Vec::new();
    for n in names {
        guarded_export(n)?;
        for mut f in crate::publish::findings(n)? {
            if names.len() > 1 {
                f.msg = format!("{n}: {}", f.msg);
            }
            findings.push(f);
        }
    }
    refuse_errors(&findings, dry)?;
    Ok(findings)
}

/// What a package of `name` (or its module) would hold, and what the check found.
fn package_request(name: &str, whole: bool) -> Result<serde_json::Value> {
    let (names, findings) = package_areas(name, whole, true)?;
    let (_, mut plan) = crate::publish::package(&names)?;
    plan["findings"] = serde_json::to_value(&findings)?;
    Ok(serde_json::json!({ "plan": plan, "findings": findings }))
}

/// The package itself as a zip, and a name for the file.
fn package_download(name: &str, whole: bool) -> Result<(Vec<u8>, String)> {
    let (names, _) = package_areas(name, whole, false)?;
    let (files, _) = crate::publish::package(&names)?;
    let file = if whole { format!("{}-package.zip", names.first().map_or(name, String::as_str)) } else { format!("{name}-package.zip") };
    Ok((crate::publish::package_zip(&files)?, file))
}

/// Every area exported into `module` (this workspace's), published as one set. Each area is checked as for a
/// single publish; one that isn't ready stops the lot, named.
fn publish_module_request(module: &str, note: &str, dry: bool) -> Result<serde_json::Value> {
    anyhow::ensure!(short_name_ok(module), "bad module name {module:?}");
    let names = areas_in_module(module);
    anyhow::ensure!(!names.is_empty(), "no area has been exported into module {module}");
    for name in &names {
        guarded_export(name)?;
    }
    let mut findings = Vec::new();
    for name in &names {
        for mut f in crate::publish::findings(name)? {
            f.msg = format!("{name}: {}", f.msg);
            findings.push(f);
        }
    }
    refuse_errors(&findings, dry)?;
    let mut v = crate::publish::publish_module(&names, note, dry)?;
    v["findings"] = serde_json::to_value(&findings)?;
    Ok(v)
}

/// Saves the editor's copy of `name` as a version in Gitea (a commit on
/// `build/<user>/<name>`). Autosave never does this; the builder asks.
fn version_request(name: &str, note: Option<String>) -> Result<serde_json::Value> {
    anyhow::ensure!(area_name_ok(name), "bad area name {name:?}");
    guard_new_name(name)?;
    let user = crate::workspace::acting_user();
    let body = crate::atomic::read(&areas_dir().join(format!("{name}.json"))).with_context(|| format!("{name} hasn't been saved yet"))?;
    let v: serde_json::Value = serde_json::from_slice(&body).context("the saved area isn't JSON")?;
    // The working copy, not the export: a version saves what the builder has now, so it is what must stand.
    guard_area(name, &v)?;
    let mut files = vec![(format!("{user}/{name}/area.json"), body)];
    if let Ok(src) = std::fs::read(exports_dir().join(format!("{name}.import")).join("source.json")) {
        files.push((format!("{user}/{name}/source.json"), src));
    }
    let note = note.map(|n| n.trim().chars().take(200).collect::<String>()).filter(|n| !n.is_empty());
    let message = format!("{user}: {name}{}", note.map_or_default(|n| format!(" - {n}")));
    crate::gitea::commit(&format!("build/{user}/{name}"), &files, &message, &user)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch folder with a last export's header and heights and its hak (`area.hak`), as an export finds them; no paint.
    fn last_export(test: &str) -> (std::path::PathBuf, Vec<std::path::PathBuf>) {
        let dir = std::env::temp_dir().join(format!("landscaper-rollback-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paths: Vec<std::path::PathBuf> = ["area.json", "area.f32", "area.materials", "area.hak"].iter().map(|f| dir.join(f)).collect();
        for p in paths.iter().filter(|p| !p.ends_with("area.materials")) {
            std::fs::write(p, format!("last {}", p.display())).unwrap();
        }
        (dir, paths)
    }

    /// What the folder holds: each file and its content.
    fn contents(dir: &Path) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(e.path()).unwrap()))
            .collect();
        all.sort();
        all
    }

    /// What an export does to the files: each replaced whole (as `atomic::write` does), the paint made.
    fn export_over(paths: &[std::path::PathBuf]) {
        for p in paths {
            crate::atomic::write(p, b"new").unwrap();
        }
    }

    #[test]
    fn saved_groups_go_into_the_header_checked_and_an_area_without_them_has_no_key() {
        let n = 49 * 49;
        let body = |extra: serde_json::Value| {
            let mut b = vec![0u8; n * 5];
            b.extend(serde_json::to_vec(&extra).unwrap());
            b
        };
        let groups = serde_json::json!([{ "id": "inn", "name": "Inn", "members": ["object:1", "thing:2", "original:Door List:4"] }]);
        let with = body(serde_json::json!({ "palette": ["a"], "groups": groups }));
        assert_eq!(request_parts("name=grp&tiles=3", &with).unwrap().header["groups"], groups);
        for extra in [serde_json::json!({ "palette": ["a"] }), serde_json::json!({ "palette": ["a"], "groups": [] })] {
            let b = body(extra);
            assert!(request_parts("name=grp&tiles=3", &b).unwrap().header.get("groups").is_none());
        }
        let bad = body(serde_json::json!({ "groups": [{ "id": "a", "name": "A", "members": ["object:1"] }] }));
        let e = format!("{:#}", request_parts("name=grp&tiles=3", &bad).err().unwrap());
        assert!(e.contains("2 to 1024 members"), "{e}");
    }

    #[test]
    fn design_layers_go_into_the_header_checked_and_an_area_without_them_has_no_key() {
        let n = 49 * 49;
        let body = |extra: serde_json::Value| {
            let mut b = vec![0u8; n * 5];
            b.extend(serde_json::to_vec(&extra).unwrap());
            b
        };
        let layers =
            serde_json::json!([{ "id": "l1", "name": "Survey", "order": 0, "items": ["curve:1", "picture:main"], "hidden": true }]);
        let with = body(serde_json::json!({ "palette": ["a"], "layers": layers }));
        assert_eq!(request_parts("name=grp&tiles=3", &with).unwrap().header["layers"], layers);
        for extra in [serde_json::json!({ "palette": ["a"] }), serde_json::json!({ "palette": ["a"], "layers": [] })] {
            let b = body(extra);
            assert!(request_parts("name=grp&tiles=3", &b).unwrap().header.get("layers").is_none());
        }
        let bad = body(serde_json::json!({ "layers": [{ "id": "a", "name": "A", "order": 0, "items": ["object:1"] }] }));
        let e = format!("{:#}", request_parts("name=grp&tiles=3", &bad).err().unwrap());
        assert!(e.contains("curve: or picture:"), "{e}");
    }

    #[test]
    fn the_same_check_asked_again_is_answered_from_the_last_until_anything_it_was_asked_changes() {
        let mut b = vec![0u8; 49 * 49 * 5];
        b.extend(serde_json::to_vec(&serde_json::json!({ "palette": ["a"] })).unwrap());
        let q = "name=rptchk&tiles=3";
        let d = check_digest(q, &b);
        assert_eq!(repeat_check(q, &b, &d), None);
        keep_check("rptchk", d, &serde_json::json!({ "routes": 1 }));
        assert_eq!(repeat_check(q, &b, &d), Some(serde_json::json!({ "routes": 1 })));
        // One sample changed: checked afresh.
        let mut c = b.clone();
        c[0] = 1;
        assert_ne!(check_digest(q, &c), d);
        assert_eq!(repeat_check(q, &c, &check_digest(q, &c)), None);
        // Too old.
        checks().get_mut(&(crate::workspace::acting_user(), "rptchk".into())).unwrap().1 -= CHECK_KEPT;
        assert_eq!(repeat_check(q, &b, &d), None);
    }

    #[test]
    fn drawn_waterfalls_go_into_the_header() {
        let mut b = vec![0u8; 49 * 49 * 5];
        let falls = serde_json::json!([{ "height": 0, "lip": [[10.0, 12.0], [14.0, 12.0]], "sound": true }]);
        b.extend(serde_json::to_vec(&serde_json::json!({ "palette": ["a"], "falls": falls })).unwrap());
        assert_eq!(request_parts("name=wf&tiles=3", &b).unwrap().header["falls"], falls);
    }

    #[test]
    fn the_editor_s_water_and_chasm_move_into_the_halo_s_grid() {
        let water = serde_json::json!([{ "i": 3, "j": 4, "level": 2.5, "bounds": [0, 1, 10, 12] }]);
        // (a 9 by 9 tile area: 145 samples a side)
        let moved = into_halo_water(&water, 145, 145, 16);
        assert_eq!(
            moved,
            serde_json::json!([{ "i": 19, "j": 20, "level": 2.5, "bounds": [0, 17, 26, 28] }]),
            "on the west edge: out to the grid's"
        );
        assert_eq!(into_halo_water(&water, 145, 145, 0), water);
        // An import's water bounded to a corner tile: on out over the band beside it.
        let corner = serde_json::json!([{ "i": 140, "j": 2, "level": 2.5, "bounds": [128, 0, 144, 16] }]);
        assert_eq!(into_halo_water(&corner, 145, 145, 16)[0]["bounds"], serde_json::json!([144, 0, 176, 32]));
        // A coast's sea out past the edge: its bounds below 0 stop at the grid's edge.
        let sea = serde_json::json!([{ "i": 3, "j": 4, "level": 2.5, "bounds": [-80, -80, 144, 40] }]);
        assert_eq!(into_halo_water(&sea, 145, 145, 16)[0]["bounds"], serde_json::json!([0, 0, 160, 56]));
        // Its pieces past the edge, seeded there.
        let past = serde_json::json!([{ "i": -5, "j": 4, "level": 2.5, "bounds": [-16, 0, -1, 15] }]);
        assert_eq!(
            into_halo_water(&past, 145, 145, 16),
            serde_json::json!([{ "i": 11, "j": 20, "level": 2.5, "bounds": [0, 16, 15, 31] }])
        );
        // A 4 by 3 grid: a run from the end of row 0 into row 1 splits at the row's end.
        let runs = serde_json::json!([[2, 4], [11, 1]]);
        let fw = 4 + 2 * 16;
        let at = |i: usize, j: usize| (j + 16) * fw + i + 16;
        assert_eq!(into_halo_chasm(&runs, 4, 3, 16).unwrap(), serde_json::json!([[at(2, 0), 2], [at(0, 1), 2], [at(3, 2), 1]]));
    }

    #[test]
    fn the_last_export_s_heights_are_the_area_s_out_of_its_halo() {
        let dir = std::env::temp_dir().join(format!("landscaper-prev-halo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (n, halo) = (49, 16);
        let fw = n + 2 * halo;
        let heights: Vec<u8> = (0..fw * fw).flat_map(|k| ((k % fw) as f32).to_le_bytes()).collect();
        std::fs::write(dir.join("a.f32"), heights).unwrap();
        std::fs::write(dir.join("a.json"), serde_json::json!({ "tiles": 3, "halo": halo }).to_string()).unwrap();
        let hm = previous_heights(&dir, "a").unwrap();
        assert_eq!((hm.width, hm.data.len()), (n, n * n));
        assert_eq!((hm.data[0], hm.data[n - 1]), (16.0, 64.0));
    }

    #[test]
    fn a_failed_export_puts_back_the_hak_and_the_last_exports_files() {
        let (dir, paths) = last_export("failed");
        let before = contents(&dir);
        let rollback = Rollback::holding(paths.clone());
        // The hak is held by a second link, not a copy in memory.
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::MetadataExt::nlink(&std::fs::metadata(&paths[3]).unwrap()), 2);
        export_over(&paths);
        drop(rollback);
        // The hak and the header and heights as they were, the paint that wasn't there gone, nothing held left behind.
        assert_eq!(contents(&dir), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_finished_export_keeps_what_it_wrote() {
        let (dir, paths) = last_export("kept");
        let rollback = Rollback::holding(paths.clone());
        export_over(&paths);
        rollback.keep();
        let names = ["area.f32", "area.hak", "area.json", "area.materials"];
        assert_eq!(contents(&dir), names.map(|n| (n.to_string(), "new".to_string())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_editor_s_joins_flood_and_fall_as_the_engine_s() {
        // An area the editor made with every kind of join (nwn-landscaper-web tests/joins.test.js `joinsArea`, written with
        // WATER_JOINS_FIXTURE): a stream from past the west edge into a lake at its level, a side stream into it, one stepping
        // down 0.6 m and one 2.5 m; with the editor's water surface over its band and its falls.
        let f: serde_json::Value = serde_json::from_str(include_str!("../../tests/data/water-joins.json")).unwrap();
        let r = crate::editor_area::request(&f["area"].to_string()).unwrap();
        let p = request_parts(&r.query, &r.body).unwrap();
        let dir = std::env::temp_dir().join(format!("landscaper-water-joins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("joins.f32"), p.heights).unwrap();
        let mut header = p.header;
        header["data"] = "joins.f32".into();
        std::fs::write(dir.join("joins.json"), header.to_string()).unwrap();
        let hm = crate::heightmap::read(&dir.join("joins.json")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        // The same water, sample for sample, in the area and its band.
        let band = f["band"].as_i64().unwrap();
        let w = hm.width as i64 + 2 * band;
        let want: std::collections::HashMap<i64, f32> =
            f["surface"].as_array().unwrap().iter().map(|e| (e[0].as_i64().unwrap(), e[1].as_f64().unwrap() as f32)).collect();
        let mut wet = 0;
        for k in 0..w * w {
            let (i, j) = (k % w - band, k / w - band);
            assert_eq!(hm.surface_level(i, j), want.get(&k).copied(), "sample {i}, {j}");
            wet += usize::from(want.contains_key(&k));
        }
        assert!(want.keys().any(|k| k % w < band), "water past the west edge");
        assert_eq!(wet, want.len());
        // The same falls: from the same samples, the same way, to the same foot.
        let falls = f["falls"].as_array().unwrap();
        assert!(!falls.is_empty());
        let mut found = 0;
        for j in 0..hm.height as i64 - 1 {
            for i in 0..hm.width as i64 - 1 {
                for d in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let Some(c) = crate::generator::falls::found(&hm, i, j, d) else { continue };
                    found += 1;
                    let e = falls
                        .iter()
                        .find(|e| (e[0].as_i64(), e[1].as_i64(), e[2].as_i64(), e[3].as_i64()) == (Some(i), Some(j), Some(d.0), Some(d.1)))
                        .unwrap_or_else(|| panic!("a fall from {i}, {j} the way {d:?} the editor hasn't"));
                    for q in 0..3 {
                        assert!((c.foot[q] - e[4 + q].as_f64().unwrap() as f32).abs() < 0.01, "{i}, {j}: foot {:?} vs {e}", c.foot);
                    }
                    assert_eq!(c.wet, e[7].as_bool().unwrap());
                }
            }
        }
        assert_eq!(found, falls.len(), "every fall the editor has");
    }
}
