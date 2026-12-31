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
//! - `GET /api/world/pictures?module=<name>&size=small|medium|large&areas=<a>,<b>`: a picture of each area from above, as base64 WebP;
//!   null for one still being drawn (ask again), false for one that can't be.

use tiny_http::Method;

use super::{Answer, Ask, fail, json_response, read_body, refuse};
use crate::world::{Module, Stale, World, module_file};

/// Answers the world map's routes; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    if cx.path != "/api/world" && !cx.path.starts_with("/api/world/") {
        return None;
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
