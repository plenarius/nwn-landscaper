// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The world map's routes (docs/DESIGN-world.md), on your own machine only: a team server's answer would tell a builder of areas they
//! weren't given.
//!
//! - `GET /api/world/modules`: the modules there are, as `{ name, from }`.
//! - `GET /api/world?module=<name>`: one's areas, the ways between them, what is broken, where they lie, and its world file.

use tiny_http::Method;

use super::{Answer, Ask, fail, json_response, refuse};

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
        (Method::Get, "/api/world") => {
            // (Only a name on the list: it never reaches a path.)
            let name = cx.query.text("module");
            let Some(m) = crate::world::modules().into_iter().find(|m| m.name == name) else {
                return Some(refuse(404, "there is no such module"));
            };
            match crate::world::answer(&m).and_then(|a| Ok(serde_json::to_value(a)?)) {
                Ok(v) => json_response(200, &v),
                Err(e) => fail(500, &e),
            }
        }
        _ => return None,
    })
}
