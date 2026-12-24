// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's geomorph sets (docs/DESIGN-geomorphs.md; the files are `crate::geomorph`):
//!
//! - `GET /api/geomorphs`: `{ sets: [{ name, title, size, kind, count }] }`; one that can't be read has `damaged` instead. A
//!   workspace with no `geomorphs/` folder gets the starter set first.
//! - `GET /api/geomorph-set?set=`: the set's `set.json`, each geomorph with a `preview` (a PNG data URI, top down).
//! - `GET /api/geomorph?set=&id=`: `{ geomorph, ground: { width, size, heights, paint, materials, chasm?, blend?, lights } }`,
//!   the ground's grids in base64 as `/api/canvas-save` sends a block's (paint under both its names) and the tile lights.
//! - `POST /api/geomorph-save?set=&id=` with `{ name, ground, kind, roof, rock?, base?, clearance?, size?, weight?,
//!   no_mirror?, override?, palette?, lists?, ... }`: the geomorph saved (the set made by its first save), answered with the sockets read from its
//!   ground: `{ geomorph }`.
//! - `DELETE /api/geomorph?set=&id=`: `{ deleted }`; a set goes with its last geomorph.
//! - `POST /api/geomorph-generate?set=` with the settings (`crate::geomorph::plan::Settings`): `{ layout }`, or 422 with
//!   `{ error, connection: { a, b, side } }` naming the link no geomorph of the set can make.
//!
//! On a team server a set is one more item of the builder's workspace, as an area is: the same quota and log, an admin reads
//! it without changing it, and a geomorph that paints with an import or places its objects needs the assignment for it.

use anyhow::{Context, Result};
use base64::Engine;
use serde_json::{Map, Value, json};
use tiny_http::Method;

use super::areas::{Denied, guard_assignment, imports_in};
use super::{Answer, Ask, json_response, read_body};
use crate::canvas::{Block, Damaged};
use crate::geomorph::{self, Missing, Override, plan};

/// Answers the geomorph routes; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    let query = cx.query;
    let root = crate::workspace::root;
    Some(match (&cx.method, cx.path) {
        (Method::Get, "/api/geomorphs") => answer(list(&root())),
        (Method::Get, "/api/geomorph-set") => answer(get_set(&root(), &query.text("set"))),
        (Method::Get, "/api/geomorph") => answer(get_one(&root(), &query.text("set"), &query.text("id"))),
        (Method::Post | Method::Put, "/api/geomorph-save") => {
            let (set, id) = (query.text("set"), query.text("id"));
            let body = match read_body(cx.req, super::body_max::AREA) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let saved = save(&root(), &set, &id, &body);
            crate::audit::log(
                "geomorph_save",
                Some(&format!("{set}/{id}")),
                saved.is_ok(),
                &saved.as_ref().map_or_else(|e| format!("{e:#}"), |_| String::new()),
            );
            answer(saved.map(|g| json!({ "geomorph": g })))
        }
        (Method::Delete, "/api/geomorph") => {
            let (set, id) = (query.text("set"), query.text("id"));
            let deleted = delete(&root(), &set, &id);
            crate::audit::log(
                "geomorph_delete",
                Some(&format!("{set}/{id}")),
                deleted.is_ok(),
                &deleted.as_ref().map_or_else(|e| format!("{e:#}"), |()| String::new()),
            );
            answer(deleted.map(|()| json!({ "deleted": id })))
        }
        (Method::Post, "/api/geomorph-generate") => {
            let body = match read_body(cx.req, super::body_max::FIELDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            answer(generate(&root(), &query.text("set"), &body))
        }
        _ => return None,
    })
}

fn answer(r: Result<Value>) -> Answer {
    match r {
        Ok(v) => json_response(200, &v),
        Err(e) => {
            let (status, v) = error_json(&e);
            json_response(status, &v)
        }
    }
}

fn error_json(e: &anyhow::Error) -> (u16, Value) {
    let error = crate::workspace::scrub(&format!("{e:#}"));
    if let Some(u) = e.downcast_ref::<plan::Unmet>() {
        return (422, json!({ "error": error, "connection": { "a": [u.a.0, u.a.1], "b": u.b.map(|b| [b.0, b.1]), "side": u.side.key() } }));
    }
    let status = if e.downcast_ref::<Missing>().is_some() {
        404
    } else if e.downcast_ref::<Denied>().is_some() {
        403
    } else if e.downcast_ref::<crate::quota::Full>().is_some() {
        413
    } else if e.downcast_ref::<Damaged>().is_some() {
        500
    } else {
        400
    };
    (status, json!({ "error": error }))
}

fn list(root: &std::path::Path) -> Result<Value> {
    geomorph::ensure_starter(root)?;
    let rows: Vec<Value> = geomorph::list(root)
        .into_iter()
        .map(|(name, set)| match set {
            Ok(s) => json!({ "name": name, "title": s.name, "size": s.size, "kind": s.kind, "count": s.geomorphs.len() }),
            Err(e) => json!({ "name": name, "damaged": crate::workspace::scrub(&format!("{e:#}")) }),
        })
        .collect();
    Ok(json!({ "sets": rows }))
}

fn get_set(root: &std::path::Path, set: &str) -> Result<Value> {
    geomorph::ensure_starter(root)?;
    let s = geomorph::load(root, set)?;
    let mut v = serde_json::to_value(&s)?;
    let b64 = base64::engine::general_purpose::STANDARD;
    if let Some(list) = v["geomorphs"].as_array_mut() {
        for (row, g) in list.iter_mut().zip(&s.geomorphs) {
            let picture = geomorph::ground(root, set, &s, &g.id).and_then(|b| geomorph::preview(&b, Some(s.roof as f32), 4));
            row["preview"] = match picture {
                Ok(png) => format!("data:image/png;base64,{}", b64.encode(png)).into(),
                Err(_) => Value::Null,
            };
        }
    }
    Ok(v)
}

/// The ground as the routes send it: the block's grids, under both names the editor knows (`paint` as a canvas block,
/// `materials` as an area file), its size in samples and tiles, and the geomorph's tile lights.
fn ground_json(b: &Block, lights: Option<&Value>) -> Value {
    let b64 = base64::engine::general_purpose::STANDARD;
    let heights: Vec<u8> = b.heights.iter().flat_map(|h| h.to_le_bytes()).collect();
    let paint = b64.encode(&b.paint);
    json!({
        "width": b.width,
        "size": (b.width - 1) / crate::canvas::TILE_SAMPLES,
        "heights": b64.encode(heights),
        "paint": paint,
        "materials": paint,
        "chasm": b.chasm.as_ref().map(|c| b64.encode(c)),
        "blend": b.blend.as_ref().map(|c| b64.encode(c.as_flattened())),
        "cover": b.cover.as_ref().map(|c| b64.encode(c)),
        "lights": lights,
    })
}

fn get_one(root: &std::path::Path, set: &str, id: &str) -> Result<Value> {
    let s = geomorph::load(root, set)?;
    let b = geomorph::ground(root, set, &s, id)?;
    let lights = s.get(id).and_then(|g| g.rest.get("lists")).and_then(|l| l.get("lights"));
    Ok(json!({ "geomorph": s.get(id), "ground": ground_json(&b, lights) }))
}

/// The ground sent: samples a side as `width`, or tiles a side as `size`; paint as `paint` or `materials`; tile lights, if
/// sent, are kept in the geomorph's `lists.lights`.
#[derive(serde::Deserialize)]
struct GroundBody {
    #[serde(default)]
    width: Option<usize>,
    #[serde(default)]
    size: Option<usize>,
    heights: String,
    #[serde(default)]
    paint: Option<String>,
    #[serde(default)]
    materials: Option<String>,
    #[serde(default)]
    lights: Option<Value>,
    #[serde(default)]
    chasm: Option<String>,
    #[serde(default)]
    blend: Option<String>,
    #[serde(default)]
    cover: Option<String>,
}

#[derive(serde::Deserialize)]
struct SaveBody {
    #[serde(default)]
    name: String,
    ground: GroundBody,
    kind: String,
    roof: f64,
    #[serde(default)]
    rock: Option<f64>,
    #[serde(default)]
    clearance: Option<f64>,
    #[serde(default)]
    size: Option<usize>,
    #[serde(default)]
    base: Option<f64>,
    #[serde(default)]
    weight: Option<f64>,
    #[serde(default)]
    no_mirror: Option<bool>,
    #[serde(default)]
    r#override: Option<Override>,
    /// `palette`, `lists` and anything else the editor keeps with a geomorph.
    #[serde(flatten)]
    rest: Map<String, Value>,
}

/// The ground sent, checked as a canvas block is.
fn block_of(g: &GroundBody) -> Result<Block> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let n = g.width.or(g.size.map(|t| t * crate::canvas::TILE_SAMPLES + 1)).context("the ground's width (samples) or size (tiles)")?;
    anyhow::ensure!(n > 1 && n <= geomorph::MAX_TILES * crate::canvas::TILE_SAMPLES + 1, "the ground is {n} samples a side");
    let bytes = |what: &str, s: &str| b64.decode(s).with_context(|| format!("the ground's {what} aren't base64"));
    let heights = bytes("heights", &g.heights)?;
    anyhow::ensure!(heights.len() == n * n * 4, "{} bytes of heights, {} expected", heights.len(), n * n * 4);
    let heights = heights.as_chunks::<4>().0.iter().map(|q| f32::from_le_bytes(*q)).collect();
    let chasm = g.chasm.as_deref().map(|s| bytes("chasm mask", s)).transpose()?;
    let blend = g.blend.as_deref().map(|s| bytes("blend layer", s)).transpose()?;
    let cover = g.cover.as_deref().map(|s| bytes("ground cover", s)).transpose()?;
    let paint = g.paint.as_deref().or(g.materials.as_deref()).context("the ground's paint (or materials)")?;
    Block::new(n, n, heights, bytes("paint", paint)?, chasm)
        .and_then(|b| b.with_blend(blend.as_deref()))
        .and_then(|b| b.with_cover(cover.as_deref()))
}

fn save(root: &std::path::Path, set: &str, id: &str, body: &[u8]) -> Result<Value> {
    let mut sent: SaveBody = serde_json::from_slice(body).context("the save isn't a geomorph save")?;
    if let Some(l) = sent.ground.lights.take().filter(|l| !l.is_null()) {
        let lists = sent.rest.entry("lists").or_insert_with(|| json!({}));
        anyhow::ensure!(lists.is_object(), "lists: an object");
        lists["lights"] = l;
    }
    anyhow::ensure!(sent.base.is_none_or(f64::is_finite), "base: a height in metres");
    anyhow::ensure!(sent.rock.is_none_or(|r| r.is_finite() && r > 0.0), "rock: metres over the floor");
    let palette: Vec<String> =
        sent.rest.get("palette").and_then(Value::as_array).into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
    let objects = sent.rest.get("lists").cloned().unwrap_or(Value::Null);
    guard_assignment(set, &imports_in(&palette, &objects))?;
    let ground = block_of(&sent.ground)?;
    crate::quota::room(set, body.len() as u64)?;
    let g = geomorph::save(
        root,
        set,
        geomorph::Save {
            id: id.to_string(),
            name: sent.name,
            size: sent.size,
            kind: sent.kind,
            roof: sent.roof,
            rock: sent.rock,
            clearance: sent.clearance,
            ground,
            base: sent.base,
            weight: sent.weight,
            no_mirror: sent.no_mirror,
            r#override: sent.r#override,
            rest: sent.rest,
        },
    )?;
    crate::quota::wrote(body.len() as u64);
    Ok(serde_json::to_value(g)?)
}

fn delete(root: &std::path::Path, set: &str, id: &str) -> Result<()> {
    let s = geomorph::load(root, set)?;
    if let Some(g) = s.get(id) {
        let palette: Vec<String> =
            g.rest.get("palette").and_then(Value::as_array).into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
        guard_assignment(set, &imports_in(&palette, g.rest.get("lists").unwrap_or(&Value::Null)))?;
    }
    geomorph::delete(root, set, id)?;
    crate::quota::forget();
    Ok(())
}

fn generate(root: &std::path::Path, set: &str, body: &[u8]) -> Result<Value> {
    let settings: plan::Settings = serde_json::from_slice(body).context("the settings aren't a layout's (slots, seed, ...)")?;
    let s = geomorph::load(root, set)?;
    Ok(json!({ "layout": plan::generate(set, &s, &settings)? }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_get_generate_and_delete_through_the_routes_functions() {
        let root = std::env::temp_dir().join(format!("ls-geo-serve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sets = list(&root).unwrap();
        assert_eq!(sets["sets"][0]["name"], "caves");
        assert_eq!(sets["sets"][0]["count"], 10);
        let set = get_set(&root, "caves").unwrap();
        assert!(set["geomorphs"][0]["preview"].as_str().unwrap().starts_with("data:image/png;base64,"));
        // A geomorph read back and saved under another id into another set reads the same sockets.
        let one = get_one(&root, "caves", "tee").unwrap();
        let body = json!({ "name": "Tee again", "ground": one["ground"], "kind": "underground", "roof": 6, "palette": ["rockCave"],
            "lists": { "objects": [] }, "override": { "n": [null, null, null, "closed"] } });
        let saved = save(&root, "mine", "tee2", &serde_json::to_vec(&body).unwrap()).unwrap();
        assert_eq!(saved["sockets"], one["geomorph"]["sockets"]);
        assert_eq!(saved["override"]["n"][3], "closed");
        assert_eq!(saved["palette"], json!(["rockCave"]));
        let layout = generate(&root, "caves", br#"{ "slots": [3, 3], "seed": 3 }"#).unwrap();
        assert_eq!(layout["layout"]["slots"].as_array().unwrap().len(), 9);
        let refused = generate(&root, "mine", br#"{ "slots": [3, 3], "seed": 3 }"#).unwrap_err();
        assert_eq!(error_json(&refused).0, 422, "{refused:#}");
        assert!(error_json(&refused).1["connection"]["a"].is_array());
        // The area file's names, and a base sent: levels count from it.
        let g = &one["ground"];
        let mut body = json!({ "ground": { "size": 4, "heights": g["heights"], "materials": g["materials"], "blend": g["blend"],
            "chasm": null, "lights": [[28, 0]] }, "kind": "underground", "roof": 6, "base": -5 });
        let saved = save(&root, "mine", "tee3", &serde_json::to_vec(&body).unwrap()).unwrap();
        assert_eq!(saved["base"], -5.0);
        assert_eq!(saved["sockets"]["s"][2]["level"], 1);
        assert_eq!(saved["lists"]["lights"], json!([[28, 0]]));
        assert_eq!(get_one(&root, "mine", "tee3").unwrap()["ground"]["lights"], json!([[28, 0]]));
        delete(&root, "mine", "tee3").unwrap();
        // A set from a cave with a raised roof keeps how high it is over the floor; one at the usual height says nothing.
        body["rock"] = json!(12);
        body["roof"] = json!(12);
        save(&root, "tall", "tee", &serde_json::to_vec(&body).unwrap()).unwrap();
        assert_eq!(get_set(&root, "tall").unwrap()["rock"], 12.0);
        assert!(get_set(&root, "mine").unwrap().get("rock").is_none());
        delete(&root, "tall", "tee").unwrap();
        delete(&root, "mine", "tee2").unwrap();
        assert_eq!(error_json(&get_set(&root, "mine").unwrap_err()).0, 404);
        let _ = std::fs::remove_dir_all(&root);
    }
}
