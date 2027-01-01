// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Handing an area over to another builder of a team server (`POST /api/areas/handover?area=&to=[&owner=][&dry=1]`): the
//! area leaves its owner's workspace for the new owner's, with everything its export and publish read there, so the new owner
//! edits, exports, packages and publishes it as their own. One owner at a time: a move, not a copy. The old owner keeps a copy
//! in `deleted/`, as a delete leaves one.
//!
//! What moves, from the old workspace to the same place in the new one (found as export and publish find their inputs):
//! - the working copy (`areas/<name>.json`, its `.bak`, underlay pictures and history);
//! - everything of the area's in `exports/` (`<name>.json`, `.f32`, `.materials`, `.blend`, the import `<name>.import/` with
//!   its `source.json`, which makes a publish a rework, the import's pictures, the toolset round trip's files, and
//!   `<name>.handover.json`, who it was handed over from, which a publish sends): every entry named `<name>.<anything>`;
//! - its hak (`nwn/hak/<name>.hak`), which with the export's header makes the export id a publish sends;
//! - the module the export installed (`nwn/modules/<module>.mod`), which publish reads the area from; copied instead when
//!   other areas of the old workspace are exported into it.
//!
//! What is copied, being shared with the old owner's other areas: the other imports the area paints or places from, the
//! builder's own blueprints, conversations and scripts it names (what Publish sends with it), the uploaded module its import
//! came from (for a re-import), and the texture library's and skies' haks when the new workspace has none or older ones.
//!
//! An area imported from the module keeps its standing: the new owner is given the assignment of each module area it is
//! built from, ending when the old owner's did (none: an admin's hand-over of one whose assignment had ended). The texture
//! library is the team's, so nothing of it moves.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use tiny_http::Method;

use super::query::area_name_ok;
use super::{Answer, Ask, json_response, refuse};
use crate::workspace::{Identity, clean_user, in_workspace, workspaces_dir};

/// Answers `POST /api/areas/handover`; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    if cx.path != "/api/areas/handover" {
        return None;
    }
    if cx.method != Method::Post {
        return Some(refuse(405, "a hand-over is a POST"));
    }
    if !crate::workspace::team() {
        return Some(refuse(404, "handing an area over is for a team server: on your own machine every area is yours"));
    }
    let q = cx.query;
    let (area, to, dry) = (q.text("area"), q.text("to").to_ascii_lowercase(), q.one("dry"));
    let owner = q.nonempty("owner");
    let done = {
        // (No export, import or delete runs meanwhile; a publish is kept out by `publish::moving`.)
        let _job = (!dry).then(|| super::job_as("handing an area over"));
        hand_over(&cx.me, owner.as_deref(), &area, &to, dry)
    };
    Some(match done {
        Ok(v) => {
            if !dry {
                let (from, to) = (v["from"].as_str().unwrap_or(""), v["to"].as_str().unwrap_or(""));
                crate::audit::log("handover", Some(&area), true, &format!("{from}'s {area} to {to}: {}", v["log"].as_str().unwrap_or("")));
                crate::audit::notify_throttled(
                    &format!("handover:{}", cx.me.user),
                    format!("**{}** handed `{area}` over from {from} to {to}", cx.me.user),
                );
            }
            json_response(200, &v)
        }
        Err(No { status, body }) => {
            if !dry {
                let who = owner.as_deref().unwrap_or(&cx.me.user);
                crate::audit::log(
                    "handover",
                    Some(&area),
                    false,
                    &format!("{who}'s {area} to {to}: {}", body["error"].as_str().unwrap_or("")),
                );
            }
            json_response(status, &body)
        }
    })
}

/// A refusal: its status and JSON (`{ error, ... }`).
struct No {
    status: u16,
    body: Value,
}

fn no(status: u16, why: impl Into<String>) -> No {
    No { status, body: json!({ "error": why.into() }) }
}

impl From<anyhow::Error> for No {
    fn from(e: anyhow::Error) -> No {
        no(500, crate::workspace::scrub(&format!("{e:#}")))
    }
}

/// How a path is carried over.
#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    /// Moved: the new owner's alone from now on.
    Move,
    /// Copied: the old owner's other areas use it too. Skipped when the new owner has the same already.
    Copy,
    /// Copied when the new owner has none, or an older one (a hak every export rewrites from the team's library).
    Newer,
}

/// What a hand-over does, worked out (and checked) before anything is changed. Paths are relative to a workspace's root.
struct Plan {
    from: String,
    to: String,
    name: String,
    files: Vec<(PathBuf, How)>,
    /// What the old owner's deleted copy keeps, as a delete keeps it.
    aside: Vec<PathBuf>,
    /// What the old owner had only as scratch for this area (the Check's copy, a re-export's held files): removed.
    scratch: Vec<PathBuf>,
    /// The module areas it is built from (resrefs), and the end of each assignment the new owner gets (None: no end); empty
    /// for those the new owner holds already.
    grants: Vec<(String, Option<u64>)>,
    /// Whether the new owner was invited to the area: their invite ends, as they own it now.
    invited: bool,
}

/// Hands `owner`'s (default: the one asking) area `name` over to `to`; with `dry`, only says what it would do.
fn hand_over(me: &Identity, owner: Option<&str>, name: &str, to: &str, dry: bool) -> Result<Value, No> {
    if !area_name_ok(name) {
        return Err(no(400, "which area? (1-9 lower case letters, digits or _)"));
    }
    let from = match owner {
        None => me.user.clone(),
        Some(o) => clean_user(o).ok_or_else(|| no(400, "owner: not a user name"))?,
    };
    if from != me.user && !me.admin {
        return Err(no(403, "only the area's owner or an admin may hand it over"));
    }
    let to = clean_user(to).ok_or_else(|| no(400, "to whom? (a team user's sign-in name)"))?;
    if to == from {
        return Err(no(400, format!("{from} owns {name} already")));
    }
    for u in [&from, &to] {
        if !workspaces_dir().join(u).is_dir() {
            return Err(no(404, format!("{u} has no workspace here (they sign in once to have one)")));
        }
    }
    if dry {
        return Ok(summary(&plan(&from, &to, name)?, None));
    }
    // (Held from the checks to the move: no publish starts on it, and no save lands between the copy kept and the move.)
    let _moving = in_workspace(&from, || crate::publish::moving(name)).map_err(|e| no(409, format!("{e:#}")))?;
    let lock = super::areas::area_lock(&root(&from).join("areas").join(format!("{name}.json")));
    let _saves = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let plan = plan(&from, &to, name)?;
    let aside = carry(&plan)?;
    let shown = in_workspace(&from, || crate::workspace::shown(&aside)).replace('\\', "/");
    let mut granted = Vec::new();
    for (area, until) in &plan.grants {
        let note = format!("came with {name}, handed over from {from} by {}", me.user);
        crate::assignments::grant_until(&to, area, &me.user, *until, Some(note)).map_err(|e| {
            no(500, format!("{name} was handed over, but {to}'s assignment of {area} couldn't be written ({e:#}): grant it by hand"))
        })?;
        granted.push(area.clone());
    }
    if plan.invited {
        let why = format!("{to} owns {name} now");
        let _ = super::session::end_and_remove(&from, name, &to, &why, || crate::invites::revoke(&from, name, Some(&to), &me.user));
    }
    let noted = in_workspace(&to, || record(name, &from));
    in_workspace(&from, crate::quota::forget);
    in_workspace(&to, crate::quota::forget);
    noted.map_err(|e| {
        no(
            500,
            format!(
                "{name} was handed over, but the note that it came from {from} couldn't be written ({e:#}): its publish may be refused"
            ),
        )
    })?;
    Ok(summary(&plan, Some(&shown)))
}

/// Adds `from` to the record of who area `name` (now in this workspace) was handed over from ([`crate::publish::handed_from`]),
/// which came along with the area's other `exports/<name>.*`.
fn record(name: &str, from: &str) -> Result<()> {
    let mut handed = crate::publish::handed_from(name);
    if !handed.iter().any(|u| u == from) {
        handed.push(from.to_string());
    }
    let path = crate::publish::handover_record(name);
    std::fs::create_dir_all(path.parent().context("a folder")?)?;
    crate::atomic::write(&path, json!({ "handed_from": handed }).to_string().as_bytes())
}

/// What the answer (and, as `log`, the activity log) says of `plan`: done once `aside` (the old owner's deleted copy) is given.
fn summary(plan: &Plan, aside: Option<&str>) -> Value {
    let list = |how: How| -> Vec<String> {
        plan.files.iter().filter(|(_, h)| *h == how).map(|(p, _)| p.display().to_string().replace('\\', "/")).collect()
    };
    let (moved, copied) = (list(How::Move), [list(How::Copy), list(How::Newer)].concat());
    let assignments: Vec<&str> = plan.grants.iter().map(|(a, _)| a.as_str()).collect();
    let mut log = format!("moved {}", moved.join(", "));
    if !copied.is_empty() {
        log.push_str(&format!("; copied {}", copied.join(", ")));
    }
    if !assignments.is_empty() {
        log.push_str(&format!("; assigned {} to {}", assignments.join(", "), plan.to));
    }
    if let Some(a) = aside {
        log.push_str(&format!("; {}'s copy in {a}", plan.from));
    }
    json!({
        "area": plan.name, "from": plan.from, "to": plan.to, "moved": moved, "copied": copied, "assignments": assignments,
        "aside": aside, "dry": aside.is_none(), "log": log,
    })
}

/// The root of `user`'s workspace.
fn root(user: &str) -> PathBuf {
    workspaces_dir().join(user)
}

/// Works out (and checks) handing `from`'s area `name` over to `to`; nothing is changed.
fn plan(from: &str, to: &str, name: &str) -> Result<Plan, No> {
    let (old, new) = (root(from), root(to));
    let mut plan = Plan {
        from: from.into(),
        to: to.into(),
        name: name.into(),
        files: Vec::new(),
        aside: Vec::new(),
        scratch: Vec::new(),
        grants: Vec::new(),
        invited: false,
    };
    let rel = |dir: &str, file: &str| Path::new(dir).join(file);

    // In the old workspace: the area, what it uses, and nothing under way on it.
    let (area, header, imports, uploads) = in_workspace(from, || -> Result<_, No> {
        if !super::areas::area_exists(name) {
            return Err(no(404, format!("{from} has no area called {name}")));
        }
        let (area, _) = super::areas::load_area(name).map_err(|e| no(400, format!("{name} can't be read: {e:#}")))?;
        let area: Value = serde_json::from_slice(&area).map_err(|e| no(400, format!("{name} isn't JSON: {e}")))?;
        let header: Option<Value> =
            crate::atomic::read(&old.join(format!("exports/{name}.json"))).ok().and_then(|d| serde_json::from_slice(&d).ok());
        let mut imports = crate::areafile::imports_used(&area);
        if let Some(h) = &header {
            imports.extend(crate::areafile::imports_used(h));
        }
        imports.sort();
        imports.dedup();
        imports.retain(|i| i != name);
        // The same check an export makes: an owner whose assignment ended can't take the area off by handing it over.
        super::areas::guard_assignment(name, &imports).map_err(|e| no(403, format!("{e:#}")))?;
        if super::session::busy(name) {
            return Err(No {
                status: 409,
                body: json!({ "error": format!("{name} is being edited live: hand it over once its live session has ended"), "live": true }),
            });
        }
        if super::export::export_running(from, name) {
            return Err(no(409, format!("{from}'s export of {name} is under way: hand it over once it is done")));
        }
        if old.join(format!("exports/{name}.import")).is_dir() {
            let by = super::areas::import_users(name);
            if !by.is_empty() {
                return Err(No {
                    status: 409,
                    body: json!({ "error": format!("{name} is imported, and {} use its ground or objects: they would lose it", by.join(", ")), "used_by": by }),
                });
            }
        }
        let mut uploads = Vec::new();
        for n in std::iter::once(name).chain(imports.iter().map(String::as_str)) {
            let note = crate::atomic::read(&crate::paint::import_dir(n).join("source.json"))
                .ok()
                .and_then(|d| serde_json::from_slice::<Value>(&d).ok());
            if let Some(f) = note.as_ref().and_then(|n| n["upload"]["file"].as_str()).filter(|f| crate::upload::file_ok(f)) {
                uploads.push(f.to_string());
            }
        }
        Ok((area, header, imports, uploads))
    })?;

    // Invites: the new owner's own ends with the hand-over; anyone else's must be ended first, by whoever invited them.
    let t = crate::assignments::now();
    let invites = crate::invites::all().map_err(|e| no(500, format!("{e:#}")))?;
    let mut others: Vec<String> = Vec::new();
    for i in invites.iter().filter(|i| i.owner == from && i.area == name && i.active_at(t)) {
        if i.user == to {
            plan.invited = true;
        } else {
            others.push(i.user.clone());
        }
    }
    if !others.is_empty() {
        return Err(No {
            status: 409,
            body: json!({ "error": format!("{} {} invited to {name}: revoke the invite{} first", others.join(", "),
                                           if others.len() == 1 { "is" } else { "are" }, if others.len() == 1 { "" } else { "s" }),
                          "invited": others }),
        });
    }

    // What moves.
    let entries = |dir: &str| -> Vec<String> {
        std::fs::read_dir(old.join(dir)).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
    };
    let areas_dir = old.join("areas");
    let mut moving = vec![format!("{name}.json"), format!("{name}.json.bak"), format!("{name}.history")];
    moving.extend(
        super::underlay::pictures_in(&areas_dir, name)
            .iter()
            .filter_map(|id| super::underlay::picture_path(&areas_dir, name, id).file_name().map(|f| f.to_string_lossy().into_owned())),
    );
    for f in moving {
        if areas_dir.join(&f).exists() {
            plan.files.push((rel("areas", &f), How::Move));
        }
    }
    let own = format!("{name}.");
    for f in entries("exports") {
        if f.starts_with(&own) || f == format!("{name}_nwn") {
            plan.files.push((rel("exports", &f), How::Move));
        }
    }
    if old.join(format!("nwn/hak/{name}.hak")).is_file() {
        plan.files.push((rel("nwn/hak", &format!("{name}.hak")), How::Move));
    }
    let module = header.as_ref().map(|h| h["module"].as_str().unwrap_or(name).to_string());
    if let Some(m) = module.filter(|m| old.join(format!("nwn/modules/{m}.mod")).is_file()) {
        let shared = in_workspace(from, || super::export::areas_in_module(&m)).iter().any(|a| a != name);
        plan.files.push((rel("nwn/modules", &format!("{m}.mod")), if shared { How::Copy } else { How::Move }));
    }

    // What is copied: what the old owner's other areas may use too.
    for i in &imports {
        for f in [format!("{i}.import"), format!("{i}.import.view.png")] {
            if old.join("exports").join(&f).exists() {
                plan.files.push((rel("exports", &f), How::Copy));
            }
        }
    }
    let (mut blueprints, mut scripts) = in_workspace(from, || crate::areafile::own_files(&area));
    if let Some(h) = &header {
        let (b, s) = in_workspace(from, || crate::areafile::own_files(h));
        blueprints.extend(b);
        scripts.extend(s);
    }
    for (r, e, _) in &blueprints {
        plan.files.push((rel("blueprints", &format!("{r}.{e}.json")), How::Copy));
    }
    for (r, _) in &scripts {
        plan.files.push((rel("scripts", &format!("{r}.nss")), How::Copy));
    }
    for u in &uploads {
        if old.join("uploads").join(u).is_file() {
            plan.files.push((rel("uploads", u), How::Copy));
        }
    }
    for hak in [crate::shared::HAK, crate::skies::HAK] {
        if old.join(format!("nwn/hak/{hak}.hak")).is_file() {
            plan.files.push((rel("nwn/hak", &format!("{hak}.hak")), How::Newer));
        }
    }
    plan.files.sort_by(|a, b| a.0.cmp(&b.0));
    plan.files.dedup_by(|a, b| a.0 == b.0);

    // What the old owner's deleted copy keeps (as a delete keeps it), and what was only scratch.
    for (p, how) in &plan.files {
        let f = p.file_name().map_or_default(|f| f.to_string_lossy().into_owned());
        let keep = *how == How::Move
            && ((p.starts_with("areas") && f != format!("{name}.json.bak"))
                || f == format!("{name}.import")
                || f == format!("{name}.import.view.png"));
        if keep {
            plan.aside.push(p.clone());
        }
    }
    for dir in ["exports/.check", "exports/.tile-swap"] {
        for f in entries(dir).into_iter().filter(|f| f.starts_with(&own) || *f == format!("{name}_nwn")) {
            plan.scratch.push(rel(dir, &f));
        }
    }
    let held = format!(".{name}.");
    for dir in ["exports", "nwn/hak"] {
        for f in entries(dir).into_iter().filter(|f| f.starts_with(&held) && f.ends_with(".rollback")) {
            plan.scratch.push(rel(dir, &f));
        }
    }

    // In the new workspace: nothing of that name, and room for it.
    let clash = in_workspace(to, || super::areas::area_exists(name) || super::canvases::canvas_exists(name));
    if clash {
        return Err(No {
            status: 409,
            body: json!({ "error": format!("{to} already has an area, import or canvas called {name}: they rename or delete theirs first"), "exists": name }),
        });
    }
    let mut bytes = 0;
    for (p, how) in &plan.files {
        let (src, dst) = (old.join(p), new.join(p));
        bytes += size(&src);
        if !dst.exists() {
            continue;
        }
        let shown = p.display().to_string().replace('\\', "/");
        match how {
            How::Move => {
                return Err(no(409, format!("{to} has {shown} already (left by an area of theirs): they move it out of the way first")));
            }
            How::Copy if !same(&src, &dst) => {
                return Err(no(409, format!("{to} has another {shown}: one of the two must be renamed before {name} can go to them")));
            }
            _ => {}
        }
    }
    in_workspace(to, || crate::quota::room(name, bytes)).map_err(|e| no(413, format!("{to}'s workspace has no room for {name}: {e}")))?;

    // The standing an import of the module's area gives: the new owner gets each assignment the old owner's work rested on.
    let mut productions: Vec<String> = Vec::new();
    for n in std::iter::once(name).chain(imports.iter().map(String::as_str)) {
        if let Some(p) = in_workspace(from, || crate::import::recorded(n)).map_err(|e| no(409, format!("{e:#}")))? {
            productions.push(p.to_ascii_lowercase());
        }
    }
    productions.sort();
    productions.dedup();
    for p in productions {
        if crate::assignments::allows(to, &p).map_err(|e| no(500, format!("{e:#}")))? {
            continue;
        }
        let held: Vec<_> = crate::assignments::active_for(from)
            .map_err(|e| no(500, format!("{e:#}")))?
            .into_iter()
            .filter(|a| crate::assignments::covers(&a.area, &p))
            .collect();
        // (None held: only an admin gets this far, whose hand-over stands for the assignment.)
        let until = if held.iter().any(|a| a.expires_at.is_none()) { None } else { held.iter().filter_map(|a| a.expires_at).max() };
        plan.grants.push((p, until));
    }
    Ok(plan)
}

/// Carries out `plan`: the old owner's deleted copy first, then the copies, then the moves (put back if one fails). Returns
/// where the deleted copy is.
fn carry(plan: &Plan) -> Result<PathBuf, No> {
    let (old, new) = (root(&plan.from), root(&plan.to));
    let deleted = old.join("deleted");
    std::fs::create_dir_all(&deleted).context("making the deleted folder")?;
    let now = crate::assignments::now();
    let aside = (now..now + 60)
        .map(|at| deleted.join(format!("{}-{at}", plan.name)))
        .find(|d| std::fs::create_dir(d).is_ok())
        .ok_or_else(|| no(500, format!("no folder for {} in deleted/", plan.name)))?;
    let undo_aside = |e: anyhow::Error| {
        let _ = std::fs::remove_dir_all(&aside);
        No::from(e)
    };
    for p in &plan.aside {
        copy_tree(&old.join(p), &aside.join(p)).map_err(undo_aside)?;
    }
    let note = json!({ "handed_over_to": plan.to, "by": crate::workspace::acting_user(), "at": now });
    crate::atomic::write(&aside.join("handed-over.json"), note.to_string().as_bytes()).map_err(undo_aside)?;
    in_workspace(&plan.from, || crate::quota::prune_deleted(&deleted, &plan.name));

    for (p, how) in &plan.files {
        let (src, dst) = (old.join(p), new.join(p));
        let copy = match how {
            How::Move => false,
            How::Copy => !dst.exists(),
            How::Newer => !dst.exists() || modified(&src) > modified(&dst),
        };
        if copy {
            if *how == How::Newer {
                let _ = std::fs::remove_file(&dst);
            }
            copy_tree(&src, &dst).with_context(|| format!("copying {}", p.display()))?;
        }
    }
    let mut moved: Vec<&Path> = Vec::new();
    for (p, _) in plan.files.iter().filter(|(_, h)| *h == How::Move) {
        let (src, dst) = (old.join(p), new.join(p));
        let done = (|| -> Result<()> {
            std::fs::create_dir_all(dst.parent().context("a folder")?)?;
            if std::fs::rename(&src, &dst).is_err() {
                // (Another file system: copied, then taken away.)
                copy_tree(&src, &dst)?;
                remove(&src)?;
            }
            Ok(())
        })();
        if let Err(e) = done {
            for p in moved.iter().rev() {
                let _ = std::fs::rename(new.join(p), old.join(p));
            }
            let _ = std::fs::remove_dir_all(&aside);
            return Err(no(500, format!("{} couldn't be moved ({e:#}): nothing was handed over", p.display())));
        }
        moved.push(p);
    }
    for p in &plan.scratch {
        let _ = remove(&old.join(p));
    }
    Ok(aside)
}

/// A file's or folder's size in bytes, all it holds.
fn size(path: &Path) -> u64 {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| size(&e.path())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// When a file was last changed (None: it can't be read).
fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Whether `a` and `b` hold the same: a file's bytes, or a folder's files by name. An import's folder is the same when its
/// note is (`source.json`): the same import of the same area, whose pictures are made from it.
fn same(a: &Path, b: &Path) -> bool {
    if a.is_dir() {
        return b.is_dir()
            && std::fs::read(a.join("source.json")).ok().is_some_and(|x| std::fs::read(b.join("source.json")).ok() == Some(x));
    }
    std::fs::metadata(a).ok().map(|m| m.len()) == std::fs::metadata(b).ok().map(|m| m.len())
        && std::fs::read(a).ok() == std::fs::read(b).ok()
}

/// Copies the file or folder `from` to `to` (made as it goes): real copies, never links, as an import's files are written in
/// place and the two owners' copies must not change together.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(from).with_context(|| format!("reading {}", from.display()))?;
    if meta.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
    } else if meta.is_file() {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(from, to).with_context(|| format!("copying {}", from.display()))?;
    }
    Ok(())
}

/// Removes a file or a folder and all it holds.
fn remove(path: &Path) -> std::io::Result<()> {
    if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}
