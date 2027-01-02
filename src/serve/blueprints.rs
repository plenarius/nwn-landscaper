// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the editor places and how it looks: the game's blueprints and what they hold, a builder's own new blueprints (their
//! fields, a creature's gear, an item's properties), the placeables and door looks there are, and a model or texture from the
//! game's data (read through Moonglow).

use anyhow::Context;
use tiny_http::{Method, Response};

use super::query::percent_decode;
use super::{Answer, Ask, fail, json_response, read_body, refuse, response_header};

/// Answers the blueprint, model and texture routes; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    let query = cx.query;
    Some(match (&cx.method, cx.path) {
        // What the editor needs to place things: each kind's fields, and the new-area template.
        (Method::Get, "/api/things-meta") => json_response(200, &crate::blueprints::meta()),
        // A creature blueprint's look: the review service bakes it; the editor fetches the scene and its textures through here.
        // What a placeable's or door's blueprint looks like: the model its appearance names (the editor draws it
        // from /api/model); an item's: its inventory icon (the review service says which, and draws it).
        // What a blueprint holds now (a container's, creature's or store's items, an encounter's creatures), for the
        // editor to start a change from.
        (Method::Get, "/api/blueprint-contents") => {
            let (kind, resref) = (query.lower("kind"), query.lower("resref"));
            match (
                crate::things::kind_of(&kind).filter(|_| matches!(kind.as_str(), "placeable" | "creature" | "store" | "encounter")),
                crate::newbp::resref_ok(&resref),
            ) {
                (Some(k), true) => match crate::models::game().and_then(|g| crate::things::contents_of(g, k, &resref)) {
                    Ok(v) => json_response(200, &v),
                    Err(e) => fail(404, &e),
                },
                _ => refuse(400, "a placeable, creature, store or encounter resref, please"),
            }
        }
        // A blueprint's own values for the settings the editor may change on a thing made from it, so its form can say what
        // "the blueprint's" is (Locked: the blueprint's (on)).
        (Method::Get, "/api/blueprint-fields") => {
            let (kind, resref) = (query.lower("kind"), query.lower("resref"));
            match (crate::things::kind_of(&kind), crate::newbp::resref_ok(&resref)) {
                (Some(k), true) => match crate::models::game().and_then(|g| crate::things::blueprint_fields(g, k, &resref)) {
                    Ok(v) => json_response(200, &v),
                    Err(e) => fail(404, &e),
                },
                _ => refuse(400, "a kind (creature, placeable, door, trigger, waypoint, encounter, store or item) and a resref, please"),
            }
        }
        (Method::Get, "/api/blueprint-model") => {
            let (kind, resref) = (query.lower("kind"), query.lower("resref"));
            match (
                crate::things::kind_of(&kind).filter(|_| matches!(kind.as_str(), "placeable" | "door")),
                crate::newbp::resref_ok(&resref),
            ) {
                (Some(k), true) => match crate::models::game().and_then(|g| crate::things::model_of(g, k, &resref)) {
                    Ok(m) => json_response(200, &m),
                    Err(e) => fail(404, &e),
                },
                _ => refuse(400, "a placeable or door resref, please"),
            }
        }
        // The seat a placeable of `model` with the OnUsed script `script` is (seats.rs), null when nobody sits on it: the editor
        // draws the way a sitter faces.
        (Method::Get, "/api/seat") => {
            let (model, script) = (query.lower("model"), query.lower("script"));
            if !super::query::resource_name_ok(&model) || !(script.is_empty() || crate::newbp::resref_ok(&script)) {
                refuse(400, "a model and a script's resref, please")
            } else {
                match crate::models::game() {
                    Ok(g) => json_response(200, &serde_json::json!({ "seat": crate::seats::seat(g, &model, &script) })),
                    Err(e) => fail(500, &e),
                }
            }
        }
        (Method::Get, "/api/area-lists") => match crate::models::game() {
            Ok(g) => json_response(200, &crate::settings::lists(g)),
            Err(e) => fail(500, &e),
        },
        // A row of the music or ambient sound list, for the editor to preview (`list`: music or ambient).
        (Method::Get, "/api/area-sound") => match (query.lower("list"), query.number::<usize>("row")) {
            (list, Some(row)) if list == "music" || list == "ambient" => {
                match crate::models::game().and_then(|g| crate::settings::sound(g, &list, row)) {
                    // The game's sounds don't change while it runs.
                    Ok((bytes, kind)) => Response::from_data(bytes)
                        .with_header(response_header("Content-Type", kind))
                        .with_header(response_header("Cache-Control", "max-age=3600")),
                    Err(e) => fail(404, &e),
                }
            }
            _ => refuse(400, "a list (music or ambient) and a row, please"),
        },
        // A placed sound's blueprint's sound `n` (default the first), for Things' Play.
        (Method::Get, "/api/thing-sound") => {
            let resref = query.text("resref");
            match crate::models::game().and_then(|g| crate::settings::blueprint_sound(g, &resref, query.number::<usize>("n").unwrap_or(0)))
            {
                Ok((bytes, kind)) => Response::from_data(bytes)
                    .with_header(response_header("Content-Type", kind))
                    .with_header(response_header("Cache-Control", "max-age=3600")),
                Err(e) => fail(404, &e),
            }
        }
        // The builder's own new blueprints (a creature or item copied from an existing one, then changed); `/api/blueprints`
        // lists them with the game's.
        (Method::Get, "/api/new-blueprint") => match crate::newbp::get(&query.text("ext"), &query.text("resref")) {
            Ok(v) => json_response(200, &v),
            Err(e) => fail(404, &e),
        },
        (Method::Post, p @ ("/api/new-blueprint" | "/api/new-blueprint-edit" | "/api/new-blueprint-delete")) => {
            let body = match read_body(cx.req, super::body_max::FIELDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let (ext, resref) = (query.text("ext"), query.text("resref"));
            let r = crate::models::game().and_then(|g| match p {
                "/api/new-blueprint" => crate::newbp::create(g, &ext, &resref, &query.text("from"), &query.text("name")),
                "/api/new-blueprint-edit" => {
                    let fields: serde_json::Value = serde_json::from_slice(&body)?;
                    crate::newbp::edit(&ext, &resref, fields.as_object().context("fields as an object")?)
                }
                _ => crate::newbp::delete(&ext, &resref).map(|()| serde_json::json!({})),
            });
            match r {
                Ok(v) => {
                    crate::audit::log(p.trim_start_matches("/api/"), Some(&resref), true, &ext);
                    json_response(200, &v)
                }
                Err(e) => fail(400, &e),
            }
        }
        // What a new creature of the builder's carries and wears.
        (Method::Post, "/api/new-blueprint-gear") => {
            let resref = query.text("resref");
            let body = match read_body(cx.req, super::body_max::FIELDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let r = crate::models::game().and_then(|g| {
                let v: serde_json::Value = serde_json::from_slice(&body)?;
                let inv = v["inventory"].as_array().map(|a| {
                    a.iter()
                        .filter_map(|i| Some((i["resref"].as_str()?.to_ascii_lowercase(), i["infinite"].as_bool().unwrap_or(false))))
                        .collect()
                });
                let eq = v["equipment"].as_array().map(|a| {
                    a.iter().filter_map(|i| Some((i["slot"].as_str()?.to_string(), i["resref"].as_str()?.to_ascii_lowercase()))).collect()
                });
                let ext = query.raw("ext").unwrap_or("utc");
                crate::newbp::set_gear(g, ext, &resref, inv, eq)
            });
            match r {
                Ok(v) => json_response(200, &v),
                Err(e) => fail(400, &e),
            }
        }
        // The properties of a new item of the builder's.
        (Method::Get, p @ ("/api/itemprops" | "/api/itemprops-types" | "/api/itemprops-choices")) => {
            let num = |k: &str| query.number::<u16>(k).unwrap_or(0);
            let r = crate::models::game().and_then(|g| match p {
                "/api/itemprops" => crate::itemprops::get(g, &query.text("resref")),
                "/api/itemprops-types" => crate::itemprops::types(g, &query.text("resref")),
                _ => crate::itemprops::choices(g, &query.text("resref"), num("property"), num("subtype")),
            });
            match r {
                Ok(v) => json_response(200, &v),
                Err(e) => fail(400, &e),
            }
        }
        (Method::Post, p @ ("/api/itemprops-add" | "/api/itemprops-remove")) => {
            let body = match read_body(cx.req, super::body_max::FIELDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let r = crate::models::game().and_then(|g| match p {
                "/api/itemprops-add" => crate::itemprops::add(g, &query.text("resref"), &serde_json::from_slice(&body)?),
                _ => crate::itemprops::remove(g, &query.text("resref"), query.text("index").parse()?),
            });
            match r {
                Ok(v) => json_response(200, &v),
                Err(e) => fail(400, &e),
            }
        }
        (Method::Get, "/api/blueprints") => match query.get("kind").as_deref().and_then(crate::things::kind_of) {
            None => refuse(400, "which kind of blueprint?"),
            Some(kind) => {
                let limit = query.number::<usize>("limit").unwrap_or(60).clamp(1, 200);
                match crate::models::game().and_then(|g| crate::blueprints::search(g, kind, &query.text("q"), limit)) {
                    Ok(list) => json_response(200, &serde_json::json!({ "blueprints": list })),
                    Err(e) => fail(502, &e),
                }
            }
        },
        (Method::Get, "/api/placeables") => match crate::models::game().and_then(crate::models::placeables) {
            Ok(list) => json_response(200, &serde_json::json!({ "placeables": &*list })),
            Err(e) => fail(500, &e),
        },
        // The plants among them, measured once: the Place and Scatter panels' Small plants and Large plants (plants.rs).
        (Method::Get, "/api/placeable-groups") => match crate::models::game().and_then(crate::plants::plants) {
            Ok(list) => json_response(
                200,
                &serde_json::json!({ "large_from": crate::plants::LARGE_FROM, "max_width": crate::plants::MAX_WIDTH, "plants": &*list }),
            ),
            Err(e) => fail(500, &e),
        },
        // The particle pack's kinds: the Ambience tool's palette, colours and live counts.
        // (The pack the export bakes from: built in, or `LANDSCAPER_PARTICLES`.)
        (Method::Get, "/api/particles") => match crate::ambience::installed() {
            Ok(pack) => json_response(200, &pack.json),
            Err(e) => refuse(404, e),
        },
        // Every door look there is: the generic doors (genericdoors.2da) and the tile doors (doortypes.2da).
        (Method::Get, "/api/door-appearances") => match crate::models::game().and_then(crate::models::door_appearances) {
            Ok(list) => json_response(200, &serde_json::json!({ "doors": list })),
            Err(e) => fail(500, &e),
        },
        // A bridge's model (bridge.rs) as the editor draws it, in the shape of /api/model's: `b`, its entry and the ground under it.
        (Method::Get, "/api/bridge") => {
            match serde_json::from_str(&query.text("b")).map_err(anyhow::Error::from).and_then(|j| crate::bridge::preview(&j)) {
                // (an old one says how it is drawn, as a wall does)
                Ok(f) if !f.tones.is_empty() => wall_response(&f),
                Ok(f) => model_response(&f),
                Err(e) => fail(400, &e),
            }
        }
        // A dry-stone wall's model (wall.rs), the same way: `w`, its entry and the ground under it.
        (Method::Get, "/api/wall") => {
            match serde_json::from_str(&query.text("w")).map_err(anyhow::Error::from).and_then(|j| crate::wall::preview(&j)) {
                Ok(f) => wall_response(&f),
                Err(e) => fail(400, &e),
            }
        }
        // The game's and haks' textures by name, for a bridge's or a wall's own (`q`: part of a name; `cut`: only cut-out ones).
        (Method::Get, "/api/game-textures") => {
            let limit = query.number::<usize>("limit").unwrap_or(60).clamp(1, 200);
            match crate::models::game() {
                Ok(g) => {
                    let found = crate::models::search_textures(g, &query.text("q"), limit, query.text("cut") == "1");
                    json_response(200, &serde_json::json!({ "textures": found }))
                }
                Err(e) => fail(502, &e),
            }
        }
        // The server's bridge kits (bridge.rs `kits`), for the editor's Style list.
        (Method::Get, "/api/bridge-kits") => json_response(200, &crate::bridge::kits_json()),
        (Method::Get, p) if p.starts_with("/api/model/") || p.starts_with("/api/texture/") => {
            let name = percent_decode(p.rsplit('/').next().unwrap_or("")).to_ascii_lowercase();
            // A resref, a building cut from the game's tiles (@building:<id>), or an import's standing things (@import:<name>:<xxyy>).
            let building = name.strip_prefix(crate::buildings::PREFIX).is_some_and(super::query::resource_name_ok);
            let imported = name
                .strip_prefix(crate::paint::IMPORT)
                .is_some_and(|r| r.len() <= 24 && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':'));
            if !imported && !building && !super::query::resource_name_ok(&name) {
                refuse(400, "bad resref")
            } else if p.starts_with("/api/model/") {
                // (`age`: a baked object's, as its place in the area says: ageing.rs)
                let age = serde_json::from_str(&query.text("age")).ok().and_then(|a| crate::ageing::Age::read(&a));
                match crate::models::game()
                    .and_then(|g| Ok(crate::models::seen(&crate::models::flat(g, &name)?, |t| crate::models::reads_screen(g, t))))
                {
                    Ok(f) if age.is_some() => wall_response(&age.map_or_else(|| f.clone(), |a| crate::ageing::aged(&f, a))),
                    Ok(f) => model_response(&f),
                    Err(e) => fail(404, &e),
                }
            } else {
                // (`size`: its longest side, for a picker's thumbnails; else as large as the editor takes)
                let max = query.number::<u32>("size").unwrap_or(super::texture::EDITOR_MAX);
                let season = super::seasons::Season::named(&query.text("season"));
                match crate::models::game().and_then(|g| super::texture::editor_png(g, &name, max, season)) {
                    // The game's textures don't change while it runs.
                    Ok(png) => Response::from_data(png.to_vec())
                        .with_header(response_header("Content-Type", "image/png"))
                        .with_header(response_header("Cache-Control", "max-age=3600")),
                    Err(e) => fail(404, &e),
                }
            }
        }
        _ => return None,
    })
}

/// A model as the editor reads it (`/api/model`, `/api/bridge`): its positions to the millimetre and its UVs to 1/10,000 (a fifth of
/// a 2048 texture's texel), written from their f32. Through a `serde_json::Value` every number was an f64 of 17 digits: a bridge
/// was 4 to 23 MB.
fn model_response(f: &crate::models::Flat) -> Answer {
    let mut text = serde_json::to_vec(&short(f)).unwrap_or_default();
    if !f.effects.is_empty() {
        text.pop();
        text.extend(b",\"effects\":");
        text.extend(serde_json::to_vec(&f.effects).unwrap_or_default());
        text.push(b'}');
    }
    // (a building's doors, to the centimetre: where the editor levels the ground under it from)
    if !f.doors.is_empty() {
        let doors: Vec<[f32; 4]> = f.doors.iter().map(|d| d.map(|v| (v * 100.0).round() / 100.0 + 0.0)).collect();
        text.pop();
        text.extend(b",\"doors\":");
        text.extend(serde_json::to_vec(&doors).unwrap_or_default());
        text.push(b'}');
    }
    Response::from_data(text).with_header(response_header("Content-Type", "application/json"))
}

/// [`model_response`] with each corner's normal: a wall's stones are shaded round, which its triangles alone don't tell.
fn wall_response(f: &crate::models::Flat) -> Answer {
    let mut text = serde_json::to_vec(&short(f)).unwrap_or_default();
    // (Written after the rest: a Flat keeps its normals, its moss, its soil and its tones to itself.)
    let normals: Vec<[f32; 3]> = f.normals.iter().map(|n| n.map(|v| v + 0.0)).collect();
    text.pop();
    text.extend(b",\"normals\":");
    text.extend(serde_json::to_vec(&normals).unwrap_or_default());
    if !f.moss.is_empty() {
        text.extend(b",\"moss\":");
        text.extend(serde_json::to_vec(&f.moss).unwrap_or_default());
    }
    if !f.soil.is_empty() {
        text.extend(b",\"soil\":");
        text.extend(serde_json::to_vec(&f.soil).unwrap_or_default());
    }
    if !f.tones.is_empty() {
        text.extend(b",\"tones\":");
        text.extend(serde_json::to_vec(&f.tones).unwrap_or_default());
    }
    text.push(b'}');
    Response::from_data(text).with_header(response_header("Content-Type", "application/json"))
}

/// `f` with its numbers written short, without its normals.
fn short(f: &crate::models::Flat) -> crate::models::Flat {
    // (Divided, not multiplied by a step: the nearest f32 to k / 1000, which is written in the fewest digits.)
    let round = |v: f32, per: f32| (v * per).round() / per + 0.0;
    let mut f = f.clone();
    f.normals = Vec::new();
    f.moss = Vec::new();
    f.soil = Vec::new();
    for p in &mut f.mesh.positions {
        *p = p.map(|v| round(v, 1e3));
    }
    for uv in &mut f.mesh.uvs {
        *uv = uv.map(|v| round(v, 1e4));
    }
    f
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_wall_is_sent_with_its_normals() {
        let mut f = crate::models::Flat::default();
        f.mesh.positions = vec![[0.1, -1.0, 2.0]];
        f.normals = vec![[-0.0, 0.6, -0.8]];
        let j: serde_json::Value = serde_json::from_reader(super::wall_response(&f).into_reader()).unwrap();
        assert_eq!((j["positions"].as_array().unwrap().len(), j["normals"].to_string().as_str()), (1, "[[0.0,0.6,-0.8]]"));
    }

    #[test]
    fn a_models_numbers_are_written_short_in_the_same_shape() {
        let mut f = crate::models::Flat::default();
        f.mesh.positions = vec![[0.1, -1.000_04, 123.456_79]];
        f.mesh.uvs = vec![[0.333_333_34, -0.000_01]];
        f.mesh.groups = vec![("tin01_plank".into(), 0, 1)];
        f.mesh.max = [0.1, 1.0, 2.0];
        let text = String::from_utf8(super::model_response(&f).into_reader().into_inner()).unwrap();
        assert_eq!(
            text,
            r#"{"positions":[[0.1,-1.0,123.457]],"uvs":[[0.3333,0.0]],"groups":[["tin01_plank",0,1]],"transparency":[],"footprint":[],"min":[0.0,0.0,0.0],"max":[0.1,1.0,2.0]}"#
        );
    }

    #[test]
    fn a_buildings_doors_are_sent_to_the_centimetre() {
        let f = crate::models::Flat { doors: vec![[1.157_3, 2.19, -0.020_4, std::f32::consts::FRAC_PI_2]], ..Default::default() };
        let j: serde_json::Value = serde_json::from_reader(super::model_response(&f).into_reader()).unwrap();
        assert_eq!(j["doors"].to_string(), "[[1.16,2.19,-0.02,1.57]]");
        // (a model without any says nothing of them)
        let none: serde_json::Value = serde_json::from_reader(super::model_response(&Default::default()).into_reader()).unwrap();
        assert!(none.get("doors").is_none());
    }
}
