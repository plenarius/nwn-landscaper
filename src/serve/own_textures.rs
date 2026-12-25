// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A builder's own textures (`/api/textures/own`, Paint's Add your own…): the haks' textures to pick from, adding those or
//! picture files to the library, and taking them out again. On a team server the library is everyone's, so only admins do.

use anyhow::{Context, Result};
use serde_json::{Value, json};
use tiny_http::Method;

use super::{Answer, Ask, fail, json_response, read_body, read_large_body, refuse};
use crate::textures::own::{self, About, Added, File, How};

/// The most textures one request adds.
const AT_ONCE: usize = 200;
/// The most of the haks' textures one answer lists.
const PAGE: usize = 200;

/// Answers the routes; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    if cx.path != "/api/textures/own" && !cx.path.starts_with("/api/textures/own/") {
        return None;
    }
    if cx.method == Method::Post && !cx.me.admin {
        return Some(refuse(403, "only an admin adds or removes textures: the library is the whole team's"));
    }
    Some(match (&cx.method, cx.path) {
        // What the dialog opens with: the haks there are textures in, and the library's own.
        (Method::Get, "/api/textures/own") => match own::list() {
            Ok(list) => {
                let own: Vec<Value> = list
                    .iter()
                    .map(|e| json!({ "id": e["id"], "name": e["name"], "category": e["category"], "swatch": e["swatch"] }))
                    .collect();
                let haks = if crate::config::has_game() { haks() } else { Ok(Vec::new()) };
                let (haks, error) = match haks {
                    Ok(h) => (h, None),
                    Err(e) => (Vec::new(), Some(crate::workspace::scrub(&format!("{e:#}")))),
                };
                json_response(200, &json!({ "add": cx.me.admin, "own": own, "haks": haks, "haks_error": error }))
            }
            Err(e) => fail(500, &e),
        },
        // The haks' textures, a page at a time (`q`: part of a name; `hak`: one hak's only; `skip`: those already shown).
        (Method::Get, "/api/textures/own/haks") => match crate::models::game() {
            Ok(g) => {
                let (q, hak) = (cx.query.text("q").trim().to_ascii_lowercase(), cx.query.text("hak").to_ascii_lowercase());
                let all = crate::models::hak_textures(g);
                let found: Vec<_> = all.iter().filter(|t| t.name.contains(&q) && (hak.is_empty() || t.hak == hak)).collect();
                let skip = cx.query.number::<usize>("skip").unwrap_or(0);
                let page: Vec<Value> = found.iter().skip(skip).take(PAGE).map(|t| json!({ "name": t.name, "hak": t.hak })).collect();
                json_response(200, &json!({ "textures": page, "total": found.len() }))
            }
            Err(e) => fail(502, &e),
        },
        (Method::Post, "/api/textures/own") => {
            let body = match read_body(cx.req, super::body_max::FIELDS) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let (wanted, about) = match asked(&body) {
                Ok(a) => a,
                Err(e) => return Some(fail(400, &e)),
            };
            // (An export under way reads the library: adding waits for it.)
            let _turn = super::job_as("a change to the texture library");
            let r = crate::models::game().and_then(|g| own::add_from_game(g, &wanted, &about));
            logged(r.map(|(added, problems)| answer(&added, &problems)))
        }
        // One picture file, its normal map's bytes after its own (`colour`: how many are its own; `normal`: the map's file name).
        (Method::Post, "/api/textures/own/picture") => {
            let (body, _large) = match read_large_body(cx.req, super::body_max::PICTURE) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let q = &cx.query;
            let (file, normal, name) = (q.text("file"), q.text("normal"), q.text("name"));
            let about = match About::new(&q.text("category"), q.number("surface"), q.number("metres")) {
                Ok(a) => About { pattern: q.text("pattern") == "1", ..a },
                Err(e) => return Some(fail(400, &e)),
            };
            let Some((colour, map)) = body.split_at_checked(q.number("colour").unwrap_or(body.len())) else {
                return Some(refuse(400, "the picture is shorter than it says"));
            };
            let map = (!normal.is_empty()).then_some(File { name: &normal, data: map });
            let _turn = super::job_as("a change to the texture library");
            match own::add_picture(File { name: &file, data: colour }, map, &name, &about) {
                Ok(a) => logged(Ok(answer(&[a], &[]))),
                Err(e) => fail(400, &e),
            }
        }
        (Method::Post, "/api/textures/own/remove") => {
            let id = cx.query.text("id");
            if id.is_empty() || id.len() > 16 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Some(refuse(400, "that is not a texture's id"));
            }
            let _turn = super::job_as("a change to the texture library");
            match own::remove(&id) {
                Ok(_) => {
                    crate::audit::log("texture_own_remove", None, true, &format!("removed {id}"));
                    json_response(200, &json!({ "removed": id }))
                }
                Err(e) => {
                    crate::audit::log("texture_own_remove", None, false, &format!("removing {id}: {e:#}"));
                    match e.downcast_ref::<crate::textures::brought::InUse>() {
                        Some(u) => json_response(409, &json!({ "error": crate::workspace::scrub(&u.to_string()), "areas": u.areas })),
                        None => fail(400, &e),
                    }
                }
            }
        }
        _ => refuse(405, "GET or POST /api/textures/own; GET /api/textures/own/haks; POST /api/textures/own/picture, /remove"),
    })
}

/// The haks with surface textures of their own, in the module's order, and how many each has.
fn haks() -> Result<Vec<Value>> {
    let all = crate::models::hak_textures(crate::models::game()?);
    let mut order: Vec<String> = crate::models::editor_haks().list.iter().map(|h| h.to_ascii_lowercase()).collect();
    for t in all.iter() {
        if !order.contains(&t.hak) {
            order.push(t.hak.clone());
        }
    }
    let counted = order.into_iter().map(|h| (all.iter().filter(|t| t.hak == h).count(), h));
    Ok(counted.filter(|(n, _)| *n > 0).map(|(n, h)| json!({ "name": h, "textures": n })).collect())
}

/// `{ textures: [{ resref, name }], category, surface, metres, pattern }`: what to add from the haks.
fn asked(body: &[u8]) -> Result<(Vec<(String, String)>, About)> {
    let v: Value = serde_json::from_slice(body).context("the request is not JSON")?;
    let surface = v["surface"].as_u64().map(|s| u32::try_from(s).unwrap_or(u32::MAX));
    let mut about = About::new(v["category"].as_str().unwrap_or(""), surface, v["metres"].as_f64())?;
    about.pattern = v["pattern"].as_bool().unwrap_or(false);
    let mut wanted = Vec::new();
    for t in v["textures"].as_array().context("send {\"textures\": [{\"resref\": a texture's name}]}")? {
        let resref = t["resref"].as_str().unwrap_or("");
        anyhow::ensure!(super::query::resource_name_ok(resref), "{resref:?} is not a texture's name");
        wanted.push((resref.to_string(), t["name"].as_str().unwrap_or("").to_string()));
    }
    anyhow::ensure!((1..=AT_ONCE).contains(&wanted.len()), "add 1 to {AT_ONCE} textures at a time");
    Ok((wanted, about))
}

/// What the editor is told: each texture's id, name and how it went in, and what didn't.
fn answer(added: &[Added], problems: &[String]) -> Value {
    let problems: Vec<String> = problems
        .iter()
        .cloned()
        .chain(added.iter().filter_map(|a| a.note.as_ref().map(|n| format!("{}: {n}", a.name))))
        .map(|p| crate::workspace::scrub(&p))
        .collect();
    let how = |h: How| match h {
        How::Added => "added",
        How::Updated => "updated",
        How::Kept => "kept",
    };
    let list: Vec<Value> = added.iter().map(|a| json!({ "id": a.id, "name": a.name, "how": how(a.how) })).collect();
    json!({ "textures": list, "problems": problems })
}

fn logged(r: Result<Value>) -> Answer {
    match r {
        Ok(v) => {
            let ids: Vec<&str> = v["textures"].as_array().into_iter().flatten().filter_map(|t| t["id"].as_str()).collect();
            crate::audit::log("texture_own", None, !ids.is_empty(), &format!("added {}", ids.join(", ")));
            json_response(200, &v)
        }
        Err(e) => {
            crate::audit::log("texture_own", None, false, &format!("{e:#}"));
            fail(500, &e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::asked;

    #[test]
    fn a_request_names_textures_and_what_they_are() {
        let (w, a) =
            asked(br#"{"textures":[{"resref":"my_road","name":"Road"},{"resref":"b"}],"category":"Earth","surface":1,"pattern":true}"#)
                .unwrap();
        assert_eq!(w, [("my_road".into(), "Road".into()), ("b".into(), String::new())]);
        assert_eq!((a.category.as_str(), a.surface, a.metres, a.pattern), ("Earth", Some(1), 4.0, true));
        for bad in ["{}", r#"{"textures":[]}"#, r#"{"textures":[{"resref":"../x"}]}"#, r#"{"textures":[{"resref":"a"}],"metres":0}"#, "x"] {
            assert!(asked(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
