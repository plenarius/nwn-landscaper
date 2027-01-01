// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's areas: the list for its Open, saving and loading one, the waypoints and doors other areas can lead to, and an
//! imported area's original objects. Also the checks every route that works on an area makes: the assignment it needs, and
//! that a new area doesn't take an existing one's name.

use std::path::PathBuf;

use anyhow::{Context, Result};
use tiny_http::Method;

use super::query::{area_name_ok, area_name_why};
use super::{Answer, Ask, fail, json_response, refuse, response_header};
use crate::workspace::{areas_dir, exports_dir};

/// Answers the routes of the editor's areas; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    let query = cx.query;
    Some(match (&cx.method, cx.path) {
        // The editor's Open: exported areas, one area to load back, and the entrance doors of a module (for Leads to).
        (Method::Get, "/api/areas") => json_response(200, &list_areas()),
        (Method::Post, "/api/save") | (Method::Put, "/api/save") => {
            let name = query.text("name");
            let (body, _turn) = match super::read_large_body(cx.req, super::body_max::BEDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let base = query.nonempty("base");
            if super::session::busy(&name) {
                return Some(live(&name));
            }
            match save_area(&name, &body, query.one("new"), query.one("replace"), base.as_deref()) {
                Ok((at, version)) => json_response(200, &serde_json::json!({ "saved": at, "version": version })),
                Err(e) if e.downcast_ref::<crate::quota::Full>().is_some() => fail(413, &e),
                Err(e) => conflict(&name, &e).unwrap_or_else(|| fail(400, &e)),
            }
        }
        // Deleting an area (see `delete_area`); a heavy job's turn, so no export or import of it is under way meanwhile.
        (Method::Delete, "/api/area") => {
            let name = query.text("name");
            if area_name_ok(&name) && super::session::busy(&name) {
                return Some(live(&name));
            }
            let deleted = {
                let _job = super::job_as("deleting an area");
                delete_area(&name, query.nonempty("base").as_deref())
            };
            crate::audit::log(
                "delete",
                Some(&name),
                deleted.is_ok(),
                &deleted.as_ref().map_or_else(|e| format!("{e:#}"), |kept| format!("set aside in {kept}")),
            );
            match deleted {
                Ok(_) => {
                    super::invites::end_area(&name);
                    json_response(200, &serde_json::json!({ "deleted": name }))
                }
                Err(e) if e.downcast_ref::<Denied>().is_some() => fail(403, &e),
                Err(e) if e.downcast_ref::<NoArea>().is_some() => fail(404, &e),
                Err(e) => match e.downcast_ref::<InUse>() {
                    Some(u) => {
                        json_response(409, &serde_json::json!({ "error": crate::workspace::scrub(&format!("{e:#}")), "used_by": u.by }))
                    }
                    None => conflict(&name, &e).unwrap_or_else(|| fail(400, &e)),
                },
            }
        }
        // An imported area's original objects, for the editor to draw and edit.
        (Method::Get, "/api/originals") => {
            let name = query.text("name");
            if !area_name_ok(&name) {
                refuse(400, &format!("bad area name {name:?}"))
            } else if let Err(e) = guard_assignment(&name, &[]) {
                fail(403, &e)
            } else {
                let list = match crate::models::game() {
                    Ok(g) => {
                        crate::import::original(&name).and_then(|o| o.git).map_or_default(|git| crate::things::describe_originals(g, &git))
                    }
                    _ => Vec::new(),
                };
                json_response(200, &serde_json::json!({ "originals": list }))
            }
        }
        // What was placed in the toolset and comes back at every export, for the editor to show (it can't change them).
        (Method::Get, "/api/toolset-objects") => {
            let name = query.text("name");
            if !area_name_ok(&name) {
                refuse(400, &format!("bad area name {name:?}"))
            } else if super::canvases::canvas_exists(&name) {
                match super::canvases::toolset_objects(&name) {
                    Ok(list) => json_response(200, &serde_json::json!({ "objects": list })),
                    Err(e) => fail(if e.downcast_ref::<Denied>().is_some() { 403 } else { 400 }, &e),
                }
            } else if let Err(e) = guard_assignment(&name, &[]) {
                fail(403, &e)
            } else {
                json_response(200, &serde_json::json!({ "objects": toolset_objects(&name) }))
            }
        }
        // The waypoints and doors the areas of a module have, for a transition or a door to lead to.
        // (`all=1`: of every area, for the editor to go to the one a door or transition leads to)
        (Method::Get, "/api/links") => {
            let module = if query.one("all") { None } else { Some(query.text("module")) };
            json_response(200, &serde_json::json!({ "links": module_links(module.as_deref()) }))
        }
        // The version (`X-Landscaper-Version`) goes with the area, for its next save to send as `base`.
        (Method::Get, "/api/area") => match load_area(&query.text("name")) {
            Ok((a, version)) => tiny_http::Response::from_data(a)
                .with_header(response_header("Content-Type", "application/json"))
                .with_header(response_header("X-Landscaper-Version", version.as_str())),
            Err(e) => fail(404, &e),
        },
        (Method::Get, "/api/doors") => json_response(200, &module_doors(&query.text("module"))),
        // An existing area's waypoints, for a transition to lead to (the review service has them).
        (Method::Get, "/api/waypoints") => match area_waypoints(&query.text("area")) {
            Ok(v) => json_response(200, &v),
            Err(e) => fail(400, &e),
        },
        _ => return None,
    })
}

/// The 409 that refuses a save or delete of area `name` while a live session edits it (`serve/session.rs`): it saves through
/// the session, and a save past it would lose the session's changes, or they it.
pub(super) fn live(name: &str) -> Answer {
    json_response(
        409,
        &serde_json::json!({ "error": format!("{name} is being edited live: join its live session (Share live) to change it"), "live": true }),
    )
}

/// A builder turned away from an area: what the activity log records as `denied`, and the import route tells the admins about.
#[derive(Debug)]
pub(super) enum Denied {
    /// An import of a production area (its resref) that isn't assigned to them.
    NotAssigned(String),
    /// Work on an import whose assignment (of this resref) has ended.
    Ended(String),
    /// A new area (or a copy of an uploaded one) named like one of the module's areas.
    ProductionName(String),
}

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Denied::NotAssigned(resref) => write!(f, "{resref} isn't assigned to you: ask an admin for it"),
            Denied::Ended(resref) => write!(f, "your assignment of {resref} has ended: ask an admin"),
            Denied::ProductionName(name) => {
                write!(f, "{name} is the name of an existing area of {}: pick another name", crate::config::project())
            }
        }
    }
}

impl std::error::Error for Denied {}

/// What a person may do with an area built from an existing one (or referring to an import): their assignment must still stand. A
/// builder's export, check or re-import of one whose assignment ended is refused.
pub(super) fn guard_assignment(name: &str, referenced: &[String]) -> Result<()> {
    // A name that isn't plain (`../`, `/`...) is refused for everyone: it would name a folder outside the workspace.
    for n in std::iter::once(name).chain(referenced.iter().map(String::as_str)) {
        anyhow::ensure!(crate::workspace::plain_name(n), "bad area name {n:?}");
    }
    // (An invitee's request was checked whole, the owner's assignments included, before it got here: serve/invites.rs.)
    if crate::workspace::acting_admin() || crate::workspace::guest_of().is_some() {
        return Ok(());
    }
    let me = crate::workspace::acting_user();
    for n in std::iter::once(name.to_string()).chain(referenced.iter().cloned()) {
        if let Some(area) = crate::import::recorded(&n)?
            && !crate::assignments::allows(&me, &area)?
        {
            return Err(Denied::Ended(area).into());
        }
    }
    Ok(())
}

/// A new (not imported) area can't take an existing area's name or tag, unless it is that area's resref (and no other's tag)
/// and the builder is assigned that area, whose publish it replaces: as a canvas's piece may. Their own new area stays theirs to
/// change once it is published. Refused, too, when the module's area list isn't available (a review service that has never
/// answered): the name can't be checked.
pub(super) fn guard_new_name(name: &str) -> Result<()> {
    // (An invitee only ever saves the owner's existing area, through its live session.)
    if crate::workspace::acting_admin() || crate::workspace::guest_of().is_some() || crate::import::recorded(name)?.is_some() {
        return Ok(());
    }
    let taken = crate::import::production_areas(name)?;
    if taken.is_empty()
        || (taken.iter().all(|a| a.eq_ignore_ascii_case(name)) && crate::assignments::allows(&crate::workspace::acting_user(), name)?)
    {
        return Ok(());
    }
    Err(Denied::ProductionName(name.to_string()).into())
}

/// The imports an area refers to (`@import:<name>` in its paint or objects).
pub(super) fn imports_in(palette: &[String], objects: &serde_json::Value) -> Vec<String> {
    let mut out: Vec<String> =
        palette.iter().filter_map(|p| p.strip_prefix(crate::paint::IMPORT)).map(|r| r.split(':').next().unwrap_or(r).to_string()).collect();
    for o in objects["objects"].as_array().into_iter().flatten() {
        if let Some(r) = o["model"].as_str().and_then(|m| m.strip_prefix(crate::paint::IMPORT)) {
            out.push(r.split(':').next().unwrap_or(r).to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A save that would replace a different area of the same name, or an import named like an area there is (answered 409,
/// see [`save_area`]).
#[derive(Debug)]
pub(super) struct Taken(pub(super) String);

impl std::fmt::Display for Taken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "there is already an area called {}: open it, pick another name, or replace it", self.0)
    }
}

impl std::error::Error for Taken {}

/// A save that started from a version of the working copy that isn't the one on disk now: another tab or computer saved the
/// area since (answered 409 with `"moved": true`, see [`save_area`]).
#[derive(Debug)]
pub(super) struct Moved {
    name: String,
    /// When the working copy there now was saved (Unix seconds); `None` when there is none (the area was imported again).
    saved: Option<u64>,
    /// The version there now ([`version`]).
    version: String,
}

impl std::fmt::Display for Moved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} was saved from another tab or computer since you opened it: keep yours or open that one", self.name)
    }
}

impl std::error::Error for Moved {}

/// The 409 that answers a refusal of area `name` as [`Taken`] (`{ error, exists }`) or [`Moved`] (with `moved`, `saved` and
/// `version` too), which the editor tells apart; `None` for any other error.
pub(super) fn conflict(name: &str, e: &anyhow::Error) -> Option<Answer> {
    let error = crate::workspace::scrub(&format!("{e:#}"));
    if let Some(m) = e.downcast_ref::<Moved>() {
        return Some(json_response(
            409,
            &serde_json::json!({ "error": error, "exists": name, "moved": true, "saved": m.saved, "version": m.version }),
        ));
    }
    e.downcast_ref::<Taken>().is_some().then(|| json_response(409, &serde_json::json!({ "error": error, "exists": name })))
}

/// A delete of an area the workspace hasn't got (answered 404).
#[derive(Debug)]
struct NoArea(String);

impl std::fmt::Display for NoArea {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "there is no area called {}", self.0)
    }
}

impl std::error::Error for NoArea {}

/// A delete of an area whose import other areas of the workspace use (`@import:<name>` in their paint or objects), answered
/// 409 with `used_by`: they would lose their ground and objects.
#[derive(Debug)]
struct InUse {
    name: String,
    /// The areas that use it, by name.
    by: Vec<String>,
}

impl std::fmt::Display for InUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} is imported, and {} use{} its ground or objects: delete {} first",
            self.name,
            self.by.join(", "),
            if self.by.len() == 1 { "s" } else { "" },
            if self.by.len() == 1 { "it" } else { "them" }
        )
    }
}

impl std::error::Error for InUse {}

/// The version of a working copy, as the editor sends it back as `base`: 16 hex digits of the file's FNV-1a hash, or
/// [`NO_COPY`] when there is no working copy (an area opened from its export or a fresh import). Taken from the bytes, not
/// the file's time: two saves within one second (or one clock tick of the file system) still differ, and a save of the same
/// bytes changes nothing anyone could lose.
/// The area saved at `path` (`name`'s), or None when there is none. An error when it is there but can't be read: taken as
/// none, the save would replace it with no copy kept, past the check that the editor holds its latest version.
pub(super) fn saved_copy(path: &std::path::Path, name: &str) -> Result<Option<Vec<u8>>> {
    match crate::atomic::read(path) {
        Ok(d) => Ok(Some(d)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => anyhow::bail!("{name}'s saved copy ({name}.json) can't be read ({e}): nothing was saved; fix or restore it"),
    }
}

pub(super) fn version(saved: Option<&[u8]>) -> String {
    let Some(bytes) = saved else { return NO_COPY.to_string() };
    // FNV-1a, 64 bits (its published offset basis and prime): stable across Rust versions, unlike `DefaultHasher`, so a
    // restart or an upgrade never makes every open tab's version stale.
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

/// The version of an area with no working copy (see [`version`]).
pub(super) const NO_COPY: &str = "none";

/// Whether the workspace has an area called `name`: a working copy, an export or an import.
pub(super) fn area_exists(name: &str) -> bool {
    areas_dir().join(format!("{name}.json")).exists()
        || exports_dir().join(format!("{name}.json")).exists()
        || exports_dir().join(format!("{name}.import")).exists()
}

/// The lock of one working copy (its path): two saves of the same area take turns, so they never interleave their renames, and
/// a delete or a re-import, which move it aside, take it too.
pub(super) fn area_lock(path: &std::path::Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    type Locks = std::collections::HashMap<PathBuf, std::sync::Arc<std::sync::Mutex<()>>>;
    static LOCKS: std::sync::Mutex<Option<Locks>> = std::sync::Mutex::new(None);
    let mut g = LOCKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    g.get_or_insert_with(Default::default).entry(path.to_path_buf()).or_default().clone()
}

/// Saves the editor's area `name` (its JSON). Returns when (Unix seconds).
///
/// - Written whole or not at all ([`crate::atomic::write`]), and saves of one area take turns ([`area_lock`]): a team server
///   answers on many threads, and two overlapping saves (two tabs, an autosave during a slow one) used to leave no
///   `name.json` at all, only `.bak`.
/// - The copy before is kept as `name.json.bak` (a hard link, so `name.json` itself is never moved away).
/// - `new` (`/api/save?new=1`, the first save of an area the editor's New made): refused with [`Taken`] (409) when the
///   workspace already has an area called `name` (a working copy, an export or an import), unless `replace` (`&replace=1`).
/// - A save whose JSON has a `created` value (the editor's id for the area, set when it was made) is refused the same way when
///   the working copy has a different one, unless `replace`: it is another area that happens to have the name.
/// - `base` (`&base=<version>`): the [`version`] of the working copy the editor's area started from (its open, or its last
///   save). Refused with [`Moved`] (409) when the working copy on disk isn't that one any more, unless `replace`: two tabs on
///   one area used to save over each other, the last save winning. A save without `base` (an older editor) isn't checked.
/// - A replaced working copy is kept as `name.json.replaced-<Unix seconds>`, which the next autosave doesn't overwrite. A new
///   area (`new`, or another `created`) that replaces one removes that one's underlay (`underlay.rs`).
///
/// Returns when it was saved (Unix seconds) and its new [`version`].
pub(super) fn save_area(name: &str, body: &[u8], new: bool, replace: bool, base: Option<&str>) -> Result<(u64, String)> {
    save_checked(name, body, new, replace, base, false)
}

/// Saves `body`, a new area, in the place of area `name` while its live session has people in it: as [`save_area`] replaces one,
/// but the invites to it stand, as those people are the ones invited.
pub(super) fn replace_live(name: &str, body: &[u8]) -> Result<(u64, String)> {
    save_checked(name, body, true, true, None, true)
}

fn save_checked(name: &str, body: &[u8], new: bool, replace: bool, base: Option<&str>, keep_invites: bool) -> Result<(u64, String)> {
    anyhow::ensure!(area_name_ok(name), "bad area name {name:?}");
    guard_new_name(name)?;
    let v: serde_json::Value = serde_json::from_slice(body).context("the area isn't JSON")?;
    anyhow::ensure!(
        v["name"].as_str() == Some(name) && v["tiles"].as_u64().is_some() && v["heights"].is_string(),
        "that isn't area {name}"
    );
    let dir = areas_dir();
    std::fs::create_dir_all(&dir)?;
    let (path, bak) = (dir.join(format!("{name}.json")), dir.join(format!("{name}.json.bak")));
    let lock = area_lock(&path);
    let _turn = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let created = |v: &serde_json::Value| v.get("created").filter(|c| !c.is_null() && c.as_str() != Some("")).cloned();
    let old = saved_copy(&path, name)?;
    let other = || {
        let theirs = old.as_deref().and_then(|d| serde_json::from_slice::<serde_json::Value>(d).ok()).and_then(|o| created(&o));
        matches!((created(&v), theirs), (Some(a), Some(b)) if a != b)
    };
    // (A canvas is never replaced by an area: `replace` doesn't reach it.)
    anyhow::ensure!(!(new && super::canvases::canvas_exists(name)), "there is a canvas called {name}: pick another name");
    if !replace && ((new && area_exists(name)) || other()) {
        return Err(Taken(name.to_string()).into());
    }
    let there = version(old.as_deref());
    let moved = base.is_some_and(|b| b != there);
    if !replace && moved {
        let saved = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        return Err(Moved { name: name.to_string(), saved: old.as_ref().and(saved.map(|d| d.as_secs())), version: there }.into());
    }
    // (A team server's disk quota, crate::quota: the save, and the copy of the area it replaces.)
    let replacing = old.as_ref().filter(|_| replace && (new || other() || moved)).map_or(0, Vec::len);
    crate::quota::room(name, (body.len() + replacing) as u64)?;
    // A new area that replaces another (`new`, or another `created`) doesn't take over its underlay: the picture was traced for
    // that one.
    if replace && (new || other()) {
        for id in super::underlay::pictures_in(&dir, name) {
            let _ = std::fs::remove_file(super::underlay::picture_path(&dir, name, &id));
        }
        super::history::set_aside(&dir, name, now);
        if !keep_invites {
            super::invites::end_area(name);
        }
    }
    if let Some(old) = &old {
        if replacing > 0 {
            crate::atomic::write(&dir.join(format!("{name}.json.replaced-{now}")), old)?;
            crate::quota::prune_replaced(&dir, name);
        }
        let _ = std::fs::remove_file(&bak);
        if std::fs::hard_link(&path, &bak).is_err() {
            crate::atomic::write(&bak, old)?;
        }
    }
    crate::atomic::write(&path, body)?;
    crate::quota::wrote((body.len() + replacing) as u64);
    Ok((now, version(Some(body))))
}

/// Deletes area `name` of the workspace, as the editor's Delete does. `base`: the [`version`] of the working copy the editor
/// holds; refused with [`Moved`] (409) when the one on disk isn't that one any more, so a tab never deletes what another tab
/// has saved since. Refused, too, when the builder's assignment of the area has ended ([`guard_assignment`], 403), when the
/// workspace has no such area ([`NoArea`], 404), and when other areas use its import ([`InUse`], 409).
///
/// What it has goes as follows; the area's name is free again at once, and it no longer counts as one of the workspace's areas
/// ([`crate::quota`]):
/// - its working copy (`areas/<name>.json`, its underlay `areas/<name>.underlay` and its history `areas/<name>.history/`), its import (`exports/<name>.import/`
///   and its picture) and its record of hand-overs (a new area of that name is no one else's) are moved, as they are,
///   into a folder of their own in `deleted/` (`<name>-<Unix seconds>/`, see [`crate::workspace::deleted_dir`]), for an admin
///   to bring back. On a team server, the newest 3 deleted copies of each name stay, and they count towards its size limit.
/// - what can be made again from them is removed: the copy before the last save (`.bak`), the last export (its header,
///   heights, paint and build folder) and what the editor's Check left of it.
/// - the installed module and the area's hak stay: the module is the builder's own work and may hold other areas, and it
///   needs the hak to load this one. Assignments stay too: they are an admin's, of the production area, not of this copy.
///
/// Returns where the area was set aside, as the builder knows it ([`crate::workspace::shown`]).
fn delete_area(name: &str, base: Option<&str>) -> Result<String> {
    anyhow::ensure!(area_name_ok(name), "bad area name {name:?}");
    let base = base.context("base missing: the version of the area the editor holds")?;
    guard_assignment(name, &[])?;
    let (areas, exports) = (areas_dir(), exports_dir());
    let path = areas.join(format!("{name}.json"));
    let lock = area_lock(&path);
    let _turn = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !area_exists(name) {
        return Err(NoArea(name.to_string()).into());
    }
    let old = saved_copy(&path, name)?;
    let there = version(old.as_deref());
    if base != there {
        let saved = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        return Err(Moved { name: name.to_string(), saved: old.as_ref().and(saved.map(|d| d.as_secs())), version: there }.into());
    }
    let import = exports.join(format!("{name}.import"));
    if import.is_dir() {
        let by = import_users(name);
        if !by.is_empty() {
            return Err(InUse { name: name.to_string(), by }.into());
        }
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let deleted = crate::workspace::deleted_dir();
    std::fs::create_dir_all(&deleted)?;
    // (One folder a delete: when the same name was deleted within the same second, the next second's.)
    let aside = (now..now + 60)
        .map(|at| deleted.join(format!("{name}-{at}")))
        .find(|d| std::fs::create_dir(d).is_ok())
        .with_context(|| format!("no folder for {name} in {}", deleted.display()))?;
    let pictures =
        super::underlay::pictures_in(&areas, name).into_iter().map(|id| (super::underlay::picture_path(&areas, name, &id), "areas"));
    for (from, dir) in [(path.clone(), "areas"), (super::history::folder(&areas, name), "areas")].into_iter().chain(pictures).chain([
        (import, "exports"),
        (exports.join(format!("{name}.import.view.png")), "exports"),
        (crate::publish::handover_record(name), "exports"),
    ]) {
        if from.exists() {
            let to = aside.join(dir);
            std::fs::create_dir_all(&to)?;
            std::fs::rename(&from, to.join(from.file_name().context("a file name")?))
                .with_context(|| format!("setting {} aside", crate::workspace::shown(&from)))?;
        }
    }
    crate::quota::prune_deleted(&deleted, name);
    // What can be made again: the copy before the last save, the last export and the Check's scratch copy.
    let _ = std::fs::remove_file(areas.join(format!("{name}.json.bak")));
    for dir in [exports.clone(), exports.join(".check")] {
        for ext in ["json", "f32", "materials", "blend", "import.png"] {
            let file = format!("{name}.{ext}");
            let _ = std::fs::remove_file(dir.join(&file));
            let _ = std::fs::remove_file(dir.join(format!(".{file}.rollback")));
        }
        let _ = std::fs::remove_dir_all(dir.join(format!("{name}_nwn")));
    }
    crate::quota::forget();
    Ok(crate::workspace::shown(&aside))
}

/// The other areas of the workspace that use area `name`'s import (`@import:<name>` in their paint or objects): working copies
/// and exports, by name, and canvases, as `canvas <name>` (one made from the area keeps its paint and baked objects). Only what
/// [`imports_in`] reads of each file is kept, not its heights.
pub(super) fn import_users(name: &str) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Uses {
        #[serde(default)]
        palette: Vec<serde_json::Value>,
        #[serde(default)]
        objects: serde_json::Value,
    }
    let uses = |path: &std::path::Path| {
        let Some(uses) = crate::atomic::read(path).ok().and_then(|d| serde_json::from_slice::<Uses>(&d).ok()) else { return false };
        let palette: Vec<String> = uses.palette.iter().filter_map(|p| p.as_str().map(str::to_string)).collect();
        imports_in(&palette, &serde_json::json!({ "objects": uses.objects })).iter().any(|i| i == name)
    };
    let mut by = std::collections::BTreeSet::new();
    for dir in [areas_dir(), exports_dir()] {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            let Some(other) = file.strip_suffix(".json").filter(|n| area_name_ok(n) && *n != name) else { continue };
            if uses(&e.path()) {
                by.insert(other.to_string());
            }
        }
    }
    let canvases = crate::workspace::canvases_dir();
    let mut used: Vec<String> = std::fs::read_dir(&canvases)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().filter(|n| crate::canvas::name_ok(n)).map(str::to_string))
        .filter(|c| uses(&crate::canvas::Canvas::at(&canvases, c).dir.join(crate::canvas::HEADER)))
        .map(|c| format!("canvas {c}"))
        .collect();
    used.sort();
    by.into_iter().chain(used).collect()
}

/// What the area list and the links read of a saved area or an export's header. Its heights and paint, by far the biggest
/// part of a saved area, are skipped without being kept. Each field is as the file has it (null when it has none).
#[derive(serde::Deserialize)]
struct Header {
    #[serde(default)]
    name: serde_json::Value,
    #[serde(default)]
    tiles: serde_json::Value,
    #[serde(default, rename = "tilesY")]
    tiles_y: serde_json::Value,
    #[serde(default)]
    kind: serde_json::Value,
    #[serde(default)]
    module: serde_json::Value,
    #[serde(default)]
    imported: serde_json::Value,
    #[serde(default)]
    things: serde_json::Value,
    #[serde(default)]
    entrances: serde_json::Value,
    #[serde(default, rename = "tagPrefix")]
    tag_prefix: serde_json::Value,
    #[serde(default)]
    originals: serde_json::Value,
    #[serde(default)]
    created: serde_json::Value,
    #[serde(default)]
    origin: serde_json::Value,
}

impl Header {
    /// The header of the area at `path`, if it is one.
    fn read(path: &std::path::Path) -> Option<Header> {
        serde_json::from_slice(&crate::atomic::read(path).ok()?).ok()
    }

    /// The area's row in the list (without when it was saved or exported).
    fn row(&self, name: &str) -> serde_json::Value {
        serde_json::json!({
            "name": name, "tiles": self.tiles, "tilesY": self.tiles_y.as_u64().or(self.tiles.as_u64()),
            "kind": self.kind.as_str().unwrap_or("surface"), "module": self.module(name), "origin": origin(name, &self.origin),
        })
    }

    /// The module the area is exported into (its own name when it names none).
    fn module<'a>(&'a self, name: &'a str) -> &'a str {
        self.module.as_str().unwrap_or(name)
    }
}

/// The ways an area made in the editor records it was made, in its file's `origin` ({ kind, from }): New area, a copy of a showcase
/// area, an area file opened, a piece cut from a canvas.
const MADE: [&str; 4] = ["new", "showcase", "file", "canvas"];

/// Where area `name` came from, from what was recorded when it was made, never guessed: its import's note
/// (`<name>.import/source.json`: `{ kind: "import", area, module }` for an area of the project's module, `{ kind: "upload", file,
/// area }` for one of the builder's own module files), else the `origin` its file was given (`{ kind, from }`, see [`MADE`]). Null
/// when neither says.
fn origin(name: &str, made: &serde_json::Value) -> serde_json::Value {
    let text = |v: &serde_json::Value| v.as_str().map(|s| s.chars().take(64).collect::<String>()).filter(|s| !s.is_empty());
    let note = area_name_ok(name)
        .then(|| crate::atomic::read(&crate::paint::import_dir(name).join("source.json")).ok())
        .flatten()
        .and_then(|d| serde_json::from_slice::<serde_json::Value>(&d).ok());
    if let Some(n) = note {
        if n["upload"].is_object() {
            return serde_json::json!({ "kind": "upload", "file": text(&n["upload"]["file"]), "area": text(&n["upload"]["area"]) });
        }
        if let Some(area) = text(&n["area"]) {
            return serde_json::json!({ "kind": "import", "area": area, "module": text(&n["module"]).unwrap_or_else(crate::config::project) });
        }
    }
    match made["kind"].as_str() {
        Some(kind) if MADE.contains(&kind) => serde_json::json!({ "kind": kind, "from": text(&made["from"]) }),
        _ => serde_json::Value::Null,
    }
}

/// The working copy in `file` of the areas folder (its path `path`): its name and header, or why it can't be listed (as a
/// builder reads it). An area is opened by its file's name ([`load_area`]), so its `name` must be that, and a name the editor
/// can make.
fn working_copy(path: &std::path::Path, file: &str) -> std::result::Result<(String, Header), String> {
    let bytes = crate::atomic::read(path).map_err(|e| format!("it can't be read ({e})"))?;
    let h: Header = serde_json::from_slice(&bytes).map_err(|e| match e.classify() {
        serde_json::error::Category::Data => "it isn't an area: its JSON has no area header (name, tiles, heights)".to_string(),
        _ => format!("it isn't valid JSON ({e})"),
    })?;
    let name = match &h.name {
        serde_json::Value::String(n) => n.clone(),
        serde_json::Value::Null => return Err("it has no \"name\"".to_string()),
        _ => return Err("its \"name\" isn't text".to_string()),
    };
    if let Some(why) = area_name_why(&name) {
        return Err(format!("its name {name:?} {why}"));
    }
    if file.strip_suffix(".json") != Some(name.as_str()) {
        return Err(format!("its name is {name:?} but the file is {file}: an area is opened by its file's name, so rename it {name}.json"));
    }
    Ok((name, h))
}

/// Says in the server's log that the working copy at `path` isn't listed, and why: once, not at every listing (the editor asks
/// for the list at each Open). Again if the reason changes. Whether it said so.
fn warn_unlisted(path: &std::path::Path, why: &str) -> bool {
    static SAID: std::sync::Mutex<Option<std::collections::HashSet<(PathBuf, String)>>> = std::sync::Mutex::new(None);
    let mut said = SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let first = said.get_or_insert_with(Default::default).insert((path.to_path_buf(), why.to_string()));
    if first {
        progress!("warning: {} isn't in the area list: {why}", path.display());
    }
    first
}

/// The areas there are: saved by the editor, exported, or both; newest first. With `unlisted`, the `.json` files of the areas
/// folder left out of the list ({ file, why }), for the editor's Open to show: a file copied in by hand with a name the editor
/// can't open used to vanish without a word.
fn list_areas() -> serde_json::Value {
    let secs = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut by_name: std::collections::BTreeMap<String, serde_json::Value> = Default::default();
    let mut unlisted = Vec::new();
    for e in std::fs::read_dir(areas_dir()).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let file = e.file_name().to_string_lossy().into_owned();
        let (name, h) = match working_copy(&p, &file) {
            Ok(a) => a,
            Err(why) => {
                let _ = warn_unlisted(&p, &why);
                unlisted.push(serde_json::json!({ "file": file, "why": why }));
                continue;
            }
        };
        let mut row = h.row(&name);
        row["saved"] = e.metadata().and_then(|m| m.modified()).map_or(0, secs).into();
        by_name.insert(name, row);
    }
    unlisted.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
    let mut out: Vec<(std::time::SystemTime, serde_json::Value)> = Vec::new();
    if let Ok(dir) = std::fs::read_dir(exports_dir()) {
        for e in dir.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json")
                || p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.contains('.'))
            {
                continue;
            }
            let Some(h) = Header::read(&p) else { continue };
            let Some(name) = h.name.as_str().filter(|_| h.tiles.as_u64().is_some()) else { continue };
            let when = secs(e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH));
            match by_name.get_mut(name) {
                // Freshly imported (its export header written by the import): not exported yet, nothing to note but that it exists.
                Some(_) if h.imported.as_bool() == Some(true) => {}
                Some(a) => a["exported"] = when.into(),
                None => {
                    let mut row = h.row(name);
                    row[if h.imported.as_bool() == Some(true) { "saved" } else { "exported" }] = when.into();
                    by_name.insert(name.to_string(), row);
                }
            }
        }
    }
    out.extend(by_name.into_values().map(|mut a| {
        let latest = a["saved"].as_u64().max(a["exported"].as_u64()).unwrap_or(0);
        // Imported: it can be imported again from its kept original.
        a["imported"] = a["name"].as_str().is_some_and(|n| crate::paint::import_dir(n).join("area.are").exists()).into();
        (std::time::UNIX_EPOCH + std::time::Duration::from_secs(latest), a)
    }));
    out.sort_by_key(|a| std::cmp::Reverse(a.0));
    serde_json::json!({ "areas": out.into_iter().map(|(_, v)| v).collect::<Vec<_>>(), "unlisted": unlisted })
}

/// The `width` samples across in the middle of `grid` (`bytes` each), which has `halo` more on every side. None when it isn't whole rows.
fn middle(grid: &[u8], bytes: usize, width: usize, halo: usize) -> Option<Vec<u8>> {
    let row = (width + 2 * halo) * bytes;
    let rows = grid.len() / row;
    (grid.len().is_multiple_of(row) && rows > 2 * halo).then(|| {
        grid.chunks_exact(row).skip(halo).take(rows - 2 * halo).flat_map(|r| &r[halo * bytes..(halo + width) * bytes]).copied().collect()
    })
}

/// An area as the editor keeps one (Area.toJSON), as JSON: its saved working copy as it was saved, else its last export (header,
/// heights and paint in base64). With the working copy's [`version`] ([`NO_COPY`] for an export).
pub(super) fn load_area(name: &str) -> Result<(Vec<u8>, String)> {
    use base64::Engine;
    anyhow::ensure!(area_name_ok(name), "bad area name");
    // The editor's working copy (sent as it is, once it is known to be JSON), else the last export.
    if let Ok(saved) = crate::atomic::read(&areas_dir().join(format!("{name}.json"))) {
        serde_json::from_slice::<serde::de::IgnoredAny>(&saved)?;
        let version = version(Some(&saved));
        return Ok((saved, version));
    }
    let dir = exports_dir();
    let mut h: serde_json::Value =
        serde_json::from_str(&crate::atomic::read_to_string(&dir.join(format!("{name}.json"))).context("no such exported area")?)?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut grids = vec![("heights", 4, crate::atomic::read(&dir.join(format!("{name}.f32")))?)];
    if let Ok(m) = crate::atomic::read(&dir.join(format!("{name}.materials"))) {
        grids.push(("materials", 1, m));
    }
    if let Some(f) = h["blend"].as_str().map(str::to_string) {
        h["blend"] = serde_json::Value::Null;
        grids.extend(crate::atomic::read(&dir.join(f)).ok().map(|b| ("blend", 2, b)));
    }
    // An export with ground past the area's edge has it in the same grids, the area in their middle: the editor keeps it apart, as
    // the area's band.
    let halo = h["halo"].as_u64().unwrap_or(0) as usize;
    if halo > 0 {
        let width = h["width"].as_u64().context("the export has no width")? as usize;
        let mut band = serde_json::json!({ "n": halo });
        for (key, bytes, grid) in &mut grids {
            band[*key] = b64.encode(&grid).into();
            *grid = middle(grid, *bytes, width, halo).with_context(|| format!("the export's {key} don't fit its size"))?;
        }
        h["band"] = band;
        h.as_object_mut().context("the export's header isn't an object")?.remove("halo");
    }
    for (key, _, grid) in grids {
        h[key] = b64.encode(grid).into();
    }
    if h["palette"].is_null() {
        h["palette"] = serde_json::json!(["grassMedium"]);
    }
    Ok((serde_json::to_vec(&h)?, NO_COPY.to_string()))
}

/// The tags of the waypoints and doors in the editor's areas, for a transition or a door to lead to, and for the editor to go to
/// the area one leads to: [{ tag, area, kind, module, created }]. Of the areas of `module`, or of every area (`None`). Each area's
/// placed waypoints and doors, its entrance doors (`<tagPrefix>_ent<id>`, as the export tags them) and an imported area's
/// original waypoints and doors that are still in it, with the tag the editor gave one. `created` is the area's identity
/// (null for an area made before there were ids, or imported), for the editor to check it opens the area it was shown.
fn module_links(module: Option<&str>) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    if module.is_some_and(|m| m.is_empty() || !m.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
        return out;
    }
    for (name, a) in headers() {
        let area_module = a.module(&name);
        if module.is_some_and(|m| m != area_module) {
            continue;
        }
        let mut push = |tag: &str, kind: &str| {
            if !tag.is_empty() {
                out.push(serde_json::json!({ "tag": tag, "area": name, "kind": kind, "module": area_module, "created": a.created }));
            }
        };
        for t in a.things.as_array().into_iter().flatten() {
            let (kind, tag) = (t["kind"].as_str().unwrap_or(""), t["tag"].as_str().unwrap_or(""));
            if matches!(kind, "waypoint" | "door") {
                push(tag, kind);
            }
        }
        let prefix = a.tag_prefix.as_str().unwrap_or(&name).to_string();
        for e in a.entrances.as_array().into_iter().flatten() {
            if let Some(id) = e["id"].as_u64() {
                push(&format!("{prefix}_ent{id}"), "door");
            }
        }
        // (an import whose assignment has ended shows nothing of its original)
        if guard_assignment(&name, &[]).is_ok() {
            for (tag, kind) in original_links(&name, &a.originals) {
                push(&tag, kind);
            }
        }
    }
    out
}

/// The headers of the editor's areas by name: each saved working copy, and each export that has none.
fn headers() -> std::collections::BTreeMap<String, Header> {
    let mut by_name = std::collections::BTreeMap::new();
    for e in std::fs::read_dir(areas_dir()).into_iter().flatten().flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        // (as the list takes them: `.json` only)
        if e.path().extension().and_then(|x| x.to_str()) == Some("json")
            && let Ok((name, h)) = working_copy(&e.path(), &file)
        {
            by_name.insert(name, h);
        }
    }
    for e in std::fs::read_dir(exports_dir()).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") || p.file_stem().and_then(|s| s.to_str()).is_none_or(|s| s.contains('.')) {
            continue;
        }
        let Some(h) = Header::read(&p) else { continue };
        let Some(name) = h.name.as_str().filter(|n| area_name_ok(n) && h.tiles.as_u64().is_some()).map(str::to_string) else { continue };
        by_name.entry(name).or_insert(h);
    }
    by_name
}

/// The waypoints and doors of imported area `name`'s original ([tag, kind]), as its export puts them back: without those the
/// editor took out (`edits`, the area's `originals`), with the tag the editor gave one.
fn original_links(name: &str, edits: &serde_json::Value) -> Vec<(String, &'static str)> {
    crate::atomic::read(&crate::paint::import_dir(name).join("area.git"))
        .ok()
        .and_then(|d| mg_gff::Gff::read(&d).ok())
        .map_or_default(|git| links_of_original(&git.root, edits))
}

/// [`original_links`] of the original's GIT `git`.
fn links_of_original(git: &mg_gff::Struct, edits: &serde_json::Value) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for (list, kind) in [("Door List", "door"), ("WaypointList", "waypoint")] {
        for (i, s) in git.list(list).unwrap_or(&[]).iter().enumerate() {
            let tag = s.string("Tag").map_or_default(|t| String::from_utf8_lossy(t).into_owned());
            let key = crate::things::orig_key(list, i, &tag);
            if edits["removed"].as_array().is_some_and(|r| r.iter().any(|k| k.as_str() == Some(key.as_str()))) {
                continue;
            }
            // (the same test the export makes before it gives the original the tag: originals.rs apply_edit)
            let edited = edits["edited"][&key]["tag"].as_str().filter(|t| t.len() <= 32 && !t.contains(char::is_whitespace));
            out.push((edited.map_or(tag, str::to_string), kind));
        }
    }
    out
}

/// The objects placed in the toolset that area `name`'s next export keeps, described as originals are, each keyed `toolset:<key>`.
fn toolset_objects(name: &str) -> Vec<serde_json::Value> {
    let module = load_area(name)
        .ok()
        .and_then(|(a, _)| serde_json::from_slice::<serde_json::Value>(&a).ok())
        .and_then(|v| v["module"].as_str().map(str::to_string))
        .unwrap_or_else(|| name.to_string());
    let (Ok(game), Some(git)) = (crate::models::game(), crate::roundtrip::module_git(name, &module)) else { return Vec::new() };
    let mut list = crate::things::describe_originals(game, &crate::roundtrip::toolset_only(&git));
    for o in &mut list {
        o["key"] = format!("toolset:{}", o["key"].as_str().unwrap_or_default()).into();
        o["toolset"] = true.into();
    }
    list
}

/// The landscaper entrance doors (tags `<area>_ent<n>`) in the installed module `module`: [{ tag, area }].
fn module_doors(module: &str) -> serde_json::Value {
    let mut out = Vec::new();
    let path = crate::workspace::nwn_folder("modules").map(|d| d.join(format!("{module}.mod")));
    if let Some(m) = path
        .filter(|_| !module.is_empty() && module.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .and_then(|p| mg_module::Module::open(&p).ok())
    {
        for a in m.areas().unwrap_or_default() {
            let Some(Ok(git)) = m.gff(&mg_resman::ResKey { resref: a, restype: mg_core::ResType::GIT }) else { continue };
            for d in git.root.list("Door List").unwrap_or(&[]) {
                let tag = d.string("Tag").map_or_default(|t| String::from_utf8_lossy(t).into_owned());
                if tag.rsplit_once("_ent").is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
                    out.push(serde_json::json!({ "tag": tag, "area": a.to_string() }));
                }
            }
        }
    }
    serde_json::json!({ "doors": out })
}

/// An existing area's waypoints (tags and places) from the review service, for a transition to lead to.
fn area_waypoints(area: &str) -> Result<serde_json::Value> {
    anyhow::ensure!(resref_ok(area), "which area?");
    crate::review::call("GET", &format!("/api/v1/areas/{}/waypoints", area.to_ascii_lowercase()), None)
}

/// An existing area's resref as the service's path may carry it: letters, digits, `_ . -`, up to 64, not starting with `.`.
fn resref_ok(n: &str) -> bool {
    (1..=64).contains(&n.len()) && !n.starts_with('.') && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 by 2 samples of two bytes, one more on every side: the area's own, row by row; a grid that isn't whole rows is refused.
    #[test]
    fn the_area_is_the_middle_of_a_grid_with_ground_past_its_edge() {
        let grid: Vec<u8> = (0..20u8).flat_map(|k| [k, 100 + k]).collect();
        assert_eq!(middle(&grid, 2, 3, 1).unwrap(), [6u8, 7, 8, 11, 12, 13].map(|k| [k, 100 + k]).concat());
        assert!(middle(&grid[..38], 2, 3, 1).is_none());
        assert!(middle(&grid[..20], 2, 3, 1).is_none());
    }

    #[test]
    fn an_originals_links_are_those_its_export_keeps_with_the_tags_it_gives() {
        let tagged = |tag: &str| {
            let mut s = mg_gff::Struct::new(0);
            s.set("Tag", mg_gff::Value::String(tag.as_bytes().to_vec()));
            s
        };
        let mut git = mg_gff::Struct::new(0);
        git.set("Door List", mg_gff::Value::List(vec![tagged("door_a"), tagged("door_b"), tagged("")]));
        git.set("WaypointList", mg_gff::Value::List(vec![tagged("wp_in")]));
        git.set("TriggerList", mg_gff::Value::List(vec![tagged("trap")]));
        let edits = serde_json::json!({
            "removed": ["Door List:0:door_a"],
            "edited": { "Door List:1:door_b": { "tag": "door_c" }, "WaypointList:0:wp_in": { "tag": "has space" } },
        });
        assert_eq!(
            links_of_original(&git, &edits),
            [("door_c".to_string(), "door"), (String::new(), "door"), ("wp_in".to_string(), "waypoint")]
        );
        // (an origin a file claims that the editor doesn't make is no origin)
        assert!(origin("nosuchimp", &serde_json::json!({ "kind": "admin" })).is_null());
        assert_eq!(origin("nosuchimp", &serde_json::json!({ "kind": "new" })), serde_json::json!({ "kind": "new", "from": null }));
    }

    #[test]
    fn resrefs_that_may_be_passed_on() {
        for ok in ["bay1", "WP_gate", "a-b.c"] {
            assert!(resref_ok(ok), "{ok}");
        }
        for bad in ["", ".x", "a b", "a/b", "a;b", &"x".repeat(65)] {
            assert!(!resref_ok(bad), "{bad}");
        }
    }

    /// Why the working copy `file`, holding `body`, isn't listed (`None`: it is).
    fn unlisted(dir: &std::path::Path, file: &str, body: &str) -> Option<String> {
        let path = dir.join(file);
        std::fs::write(&path, body).unwrap();
        working_copy(&path, file).err()
    }

    #[test]
    fn a_working_copy_the_list_leaves_out_says_why() {
        let dir = std::env::temp_dir().join(format!("landscaper-unlisted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let area = |name: &str| format!(r#"{{"name":"{name}","tiles":3,"heights":"AAAA"}}"#);
        assert_eq!(unlisted(&dir, "bay.json", &area("bay")), None);
        let (name, h) = working_copy(&dir.join("bay.json"), "bay.json").unwrap();
        assert_eq!((name.as_str(), h.tiles.as_u64()), ("bay", Some(3)));
        // A bad name: too long, or other characters.
        assert_eq!(
            unlisted(&dir, "showcanyon.json", &area("showcanyon")).unwrap(),
            r#"its name "showcanyon" is longer than 9 characters (1-9 lower case letters, digits or _)"#
        );
        assert!(unlisted(&dir, "Bay-1.json", &area("Bay-1")).unwrap().contains("characters other than"));
        // Not JSON, or JSON that isn't an area.
        let why = unlisted(&dir, "broken.json", r#"{"name":"broken","tiles":"#).unwrap();
        assert!(why.starts_with("it isn't valid JSON (") && why.contains("line 1"), "{why}");
        assert_eq!(unlisted(&dir, "empty.json", "").unwrap().split(' ').take(4).collect::<Vec<_>>(), ["it", "isn't", "valid", "JSON"]);
        assert!(unlisted(&dir, "list.json", "7").unwrap().starts_with("it isn't an area: "));
        // No name, or one that isn't text.
        assert_eq!(unlisted(&dir, "noname.json", r#"{"tiles":3}"#).unwrap(), r#"it has no "name""#);
        assert_eq!(unlisted(&dir, "num.json", r#"{"name":5}"#).unwrap(), r#"its "name" isn't text"#);
        // A name the file doesn't have: opening it would ask for another file.
        assert_eq!(
            unlisted(&dir, "copy.json", &area("bay")).unwrap(),
            r#"its name is "bay" but the file is copy.json: an area is opened by its file's name, so rename it bay.json"#
        );
        assert!(unlisted(&dir, "showcanyon2.json", &area("showcan")).unwrap().contains("rename it showcan.json"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unlisted_file_is_logged_once_and_again_when_its_reason_changes() {
        let path = std::path::Path::new("/nowhere/areas/once.json");
        assert!(warn_unlisted(path, "its name is bad"));
        assert!(!warn_unlisted(path, "its name is bad"));
        assert!(warn_unlisted(path, "it isn't valid JSON"));
        assert!(warn_unlisted(std::path::Path::new("/nowhere/areas/other.json"), "its name is bad"));
    }
}
