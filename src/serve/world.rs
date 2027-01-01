// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The world map's routes (docs/DESIGN-world.md), on your own machine only: a team server's answer would tell a builder of areas they
//! weren't given.
//!
//! - `GET /api/world/modules`: the modules there are, as `{ name, from }`.
//! - `GET /api/world?module=<name>`: one's areas, the ways between them, what is broken, where they lie, the builder's working copies
//!   of them, and its world file with its version.
//! - `PUT /api/world?module=<name>&base=<version>` with a world file: keeps it, and answers as the `GET` does. 409 when the file is not
//!   the version `base` any more.
//! - `GET /api/world/spots?module=<name>&area=<area>`: `{ spots }`, the area's doors, waypoints and transitions.
//! - `POST /api/world/lead?module=<name>` with an exit, the area it should lead to and where one arrives there: `{ exits, version }`,
//!   the world file's `exits` with that made and the version they are for. The page keeps them with its next `PUT`.
//! - `GET /api/world/crew?module=<name>&area=<area>`: `{ crew }`, the captains and portals there, what each offers, and whether a route
//!   can be added.
//! - `GET /api/world/looks?module=<name>&area=<area>&mode=ship|portal`: `{ looks, tickets, gold, item }`, what a new one can look like and
//!   what they usually cost.
//! - `POST /api/world/route?module=<name>` with who should offer a route, where to, and where one arrives: `{ routes, people, version }`,
//!   as `lead` answers for an exit.
//! - `POST /api/world/open?module=<name>&area=<area>`: brings the builder's working copy of the area up to the changes waiting, and
//!   answers `{ name, lost, others, crew }`: its name, the exits it doesn't have any more, the areas at the other end, and the captains
//!   and portals with a new route, which a copy can't have.
//! - `GET /api/world/make?module=<name>`: what a copy of the module with everything in it that differs would have. `POST` with
//!   `&areas=<a>,<b>` (the areas to take from the editor) makes it, as the builder's export job.
//! - `GET /api/world/download?module=<name>`: the copy last made, with the haks it needs, as a zip.
//! - `GET /api/world/pictures?module=<name>&size=small|medium|large&areas=<a>,<b>`: a picture of each area from above, as base64 WebP;
//!   null for one still being drawn (ask again), false for one that can't be.

use anyhow::{Context, Result};
use tiny_http::Method;

use super::{Answer, Ask, fail, json_response, read_body, refuse};
use crate::world::{Book, Module, Stale, World, module_file};

/// The most a download may hold, in bytes: what the page can save.
const DOWNLOAD: u64 = super::body_max::SAVE as u64;

/// Answers the world map's routes; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    if cx.path != "/api/world" && !cx.path.starts_with("/api/world/") {
        return None;
    }
    // (First, so the browser build leaves out the code behind it.)
    if cfg!(target_family = "wasm") {
        return Some(refuse(404, "the browser build has no world map"));
    }
    if crate::workspace::team() {
        return Some(refuse(404, "a team server has no world map"));
    }
    Some(match (&cx.method, cx.path) {
        (Method::Get, "/api/world/modules") => {
            let list: Vec<_> = crate::world::modules().iter().map(|m| serde_json::json!({ "name": m.name, "from": m.from })).collect();
            json_response(200, &serde_json::json!(list))
        }
        (Method::Get, "/api/world") => match module(cx) {
            Ok(m) => whole(&m),
            Err(refused) => refused,
        },
        (Method::Put, "/api/world") => match module(cx) {
            Ok(m) => save(cx, &m),
            Err(refused) => refused,
        },
        (Method::Get, "/api/world/pictures") => match module(cx) {
            Ok(m) => {
                let areas: Vec<String> = cx.query.text("areas").split(',').map(str::to_string).collect();
                match crate::world::pictures(&m.path, &areas, &cx.query.text("size")) {
                    Ok(Some(v)) => json_response(200, &v),
                    Ok(None) => refuse(400, "size is small, medium or large"),
                    Err(e) => fail(500, &e),
                }
            }
            Err(refused) => refused,
        },
        (Method::Get, "/api/world/spots") => match module(cx) {
            Ok(m) => match crate::world::spots(&m, &cx.query.text("area")) {
                Ok(Some(spots)) => json_response(200, &serde_json::json!({ "spots": spots })),
                Ok(None) => refuse(404, "that area is not in the module"),
                Err(e) => fail(500, &e),
            },
            Err(refused) => refused,
        },
        (Method::Post, "/api/world/lead") => match module(cx) {
            Ok(m) => {
                let body = match read_body(cx.req, super::body_max::AREA) {
                    Ok(b) => b,
                    Err(refused) => return Some(refused),
                };
                let ask = serde_json::from_slice(&body).context("which exit, and where to?");
                match ask.and_then(|a| crate::world::lead(&m, &a)) {
                    Ok((exits, version)) => json_response(200, &serde_json::json!({ "exits": exits, "version": version })),
                    Err(e) => fail(400, &e),
                }
            }
            Err(refused) => refused,
        },
        (Method::Get, "/api/world/crew") => match module(cx) {
            Ok(m) => match crate::world::crew(&m, &cx.query.text("area")) {
                Ok(Some(crew)) => json_response(200, &serde_json::json!({ "crew": crew })),
                Ok(None) => refuse(404, "that area is not in the module"),
                Err(e) => fail(500, &e),
            },
            Err(refused) => refused,
        },
        (Method::Get, "/api/world/looks") => match module(cx) {
            Ok(m) => match crate::world::looks(&m, &cx.query.text("mode"), &cx.query.text("area")) {
                Ok(looks) => json_response(200, &serde_json::json!(looks)),
                Err(e) => fail(500, &e),
            },
            Err(refused) => refused,
        },
        (Method::Post, "/api/world/route") => match module(cx) {
            Ok(m) => {
                let body = match read_body(cx.req, super::body_max::AREA) {
                    Ok(b) => b,
                    Err(refused) => return Some(refused),
                };
                let ask = serde_json::from_slice(&body).context("who, and where to?");
                match ask.and_then(|a| crate::world::route(&m, &a)) {
                    Ok((routes, people, version)) => {
                        json_response(200, &serde_json::json!({ "routes": routes, "people": people, "version": version }))
                    }
                    Err(e) => fail(400, &e),
                }
            }
            Err(refused) => refused,
        },
        (Method::Get, "/api/world/make") => match module(cx) {
            Ok(m) => match crate::world::contents(&m) {
                Ok(c) => json_response(200, &serde_json::json!(c)),
                Err(e) => fail(500, &e),
            },
            Err(refused) => refused,
        },
        // (As the builder's export job: it makes exports, and `GET /api/export/job` follows it.)
        (Method::Post, "/api/world/make") => match module(cx) {
            Ok(m) => {
                let chosen: Vec<String> = cx.query.text("areas").split(',').filter(|a| !a.is_empty()).map(str::to_string).collect();
                super::export::start_job(cx, &m.name.clone(), move |turn| make(&m, &chosen, turn))
            }
            Err(refused) => refused,
        },
        (Method::Get, "/api/world/download") => match module(cx) {
            Ok(m) => match crate::world::zip(&m, DOWNLOAD) {
                Ok((zip, file)) => tiny_http::Response::from_data(zip)
                    .with_header(super::response_header("Content-Type", "application/zip"))
                    .with_header(super::response_header("Content-Disposition", format!("attachment; filename=\"{file}\""))),
                Err(e) => fail(400, &e),
            },
            Err(refused) => refused,
        },
        (Method::Post, "/api/world/open") => match module(cx) {
            Ok(m) => {
                let area = cx.query.text("area");
                match open(&m, &area) {
                    Ok(Some(v)) => json_response(200, &v),
                    Ok(None) => refuse(404, "you have no copy of that area"),
                    Err(e) => {
                        crate::audit::log("world_open", Some(&area), false, &format!("{e:#}"));
                        fail(409, &e)
                    }
                }
            }
            Err(refused) => refused,
        },
        _ => return None,
    })
}

/// The module the request names. (Only a name on the list: it never reaches a path.)
fn module(cx: &Ask<'_>) -> Result<Module, Answer> {
    let name = cx.query.text("module");
    crate::world::modules().into_iter().find(|m| m.name == name).ok_or_else(|| refuse(404, "there is no such module"))
}

fn whole(m: &Module) -> Answer {
    match crate::world::answer(m).and_then(|a| Ok(serde_json::to_value(a)?)) {
        Ok(v) => json_response(200, &v),
        Err(e) => fail(500, &e),
    }
}

/// Keeps the request's world file as `m`'s, and answers what the world is then.
fn save(cx: &mut Ask<'_>, m: &Module) -> Answer {
    let body = match read_body(cx.req, super::body_max::AREA) {
        Ok(b) => b,
        Err(refused) => return refused,
    };
    let world = match std::str::from_utf8(&body).map_err(anyhow::Error::from).and_then(World::parse) {
        Ok(w) => w,
        Err(e) => return fail(400, &e),
    };
    // (Read first: a save that then can't be answered would be told as failed, and be kept.)
    if let Err(e) = crate::world::answer(m) {
        return fail(500, &e);
    }
    let saved = world.save(&module_file(m), &cx.query.text("base"));
    crate::audit::log("world_save", Some(&m.name), saved.is_ok(), &saved.as_ref().map_or_else(|e| format!("{e:#}"), |()| String::new()));
    match saved {
        Ok(()) => whole(m),
        Err(e) if e.is::<Stale>() => fail(409, &e),
        Err(e) => fail(400, &e),
    }
}

/// Makes the copy of `m` with everything in it that differs, once the heavy jobs before it are done: its status and JSON.
fn make(m: &Module, chosen: &[String], turn: &dyn Fn() -> bool) -> (u16, serde_json::Value) {
    let _job = super::job_as(format!("the copy of {}", m.name));
    let export = |_: &str, text: &str| {
        let r = crate::editor_area::request(text)?;
        super::export::export_request(&r.query, &r.body, false).map(|_| ())
    };
    let done = if turn() {
        crate::world::make(m, chosen, &export, &super::session::busy, &super::export::job_label)
    } else {
        Err(crate::generator::Cancelled.into())
    };
    crate::quota::forget();
    crate::audit::log("world_make", Some(&m.name), done.is_ok(), &done.as_ref().map_or_else(|e| format!("{e:#}"), |d| d.areas.join(", ")));
    match done.and_then(|d| Ok(serde_json::to_value(d)?)) {
        Ok(v) => (200, v),
        Err(e) => (400, serde_json::json!({ "error": format!("{e:#}"), "cancelled": e.is::<crate::generator::Cancelled>() })),
    }
}

/// Brings the builder's working copy of `area` up to the changes waiting; None when there is none.
fn open(m: &Module, area: &str) -> Result<Option<serde_json::Value>> {
    let Some(copy) = crate::world::copy_of(m, area)? else { return Ok(None) };
    let name = copy.name.as_str();
    let mut book = Book::open(name);
    let mut lost = Vec::new();
    // (Written only when something differs: an editor may have it open, and would find it changed.)
    if !book.has(&copy.wanted) {
        anyhow::ensure!(!super::session::busy(name), "{name} is open in a live session: end it, then open it from here again");
        let (saved, version) = super::areas::load_area(name)?;
        let unsaved = version == super::areas::NO_COPY;
        // (One the editor hasn't saved yet is its import: the header, with the ground in files beside it.)
        let header = crate::workspace::exports_dir().join(format!("{name}.json"));
        let text = if unsaved { crate::atomic::read(&header)? } else { saved };
        let mut ours: serde_json::Value = serde_json::from_slice(&text).context("the working copy isn't JSON")?;
        let called = |r: &str| copy.names.get(r).cloned().unwrap_or_else(|| r.to_string());
        lost = crate::world::fit(&mut ours, &mut book, &copy.wanted, &crate::world::original(name), &copy.spots, &called)?;
        let bytes = serde_json::to_vec(&ours)?;
        if unsaved {
            crate::atomic::write(&header, &bytes)?;
        } else {
            super::areas::save_area(name, &bytes, false, false, Some(&version))?;
        }
        book.save(name)?;
        crate::audit::log("world_open", Some(name), true, area);
    }
    Ok(Some(serde_json::json!({ "name": name, "lost": lost, "others": copy.wanted.others, "crew": copy.wanted.crew })))
}
