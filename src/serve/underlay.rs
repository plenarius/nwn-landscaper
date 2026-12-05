// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! An area's underlay: pictures the editor lays under the ground to trace over (a battlemat, a scanned map), kept beside the
//! working copy, so they are there on another computer and for an admin looking: picture `main` (the one an area had before
//! there could be several) as `areas/<name>.underlay`, another as `areas/<name>.underlay-<id>`. Where each lies (its place,
//! size, turn, how see-through) is in the area's JSON; only the pictures are here. Nothing exports them.
//!
//! `/api/underlay?name=<area>[&picture=<id>]`: GET, PUT or DELETE one picture (none given: `main`); `&list=1` with GET: the ids
//! the area has, `{ "pictures": [...] }`.

use anyhow::Result;
use tiny_http::Method;

use super::areas::{area_exists, guard_assignment};
use super::query::area_name_ok;
use super::{Answer, Ask, fail, json_response, read_body, refuse, response_header};
use crate::workspace::areas_dir;

/// The most pictures an area keeps (the editor's `PICTURES_MAX`).
pub(crate) const PICTURES_MAX: usize = 16;
/// The picture an area had before there could be several.
pub(super) const MAIN: &str = "main";

/// Whether `id` is a picture's id: 1 to 16 small letters or digits.
pub(crate) fn picture_ok(id: &str) -> bool {
    (1..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// The file of area `name`'s picture `id` (checked) in folder `dir`.
pub(crate) fn picture_path(dir: &std::path::Path, name: &str, id: &str) -> std::path::PathBuf {
    if id == MAIN { dir.join(format!("{name}.underlay")) } else { dir.join(format!("{name}.underlay-{id}")) }
}

/// The pictures area `name` has in folder `dir`, by id, sorted (`main` the one file an area had before).
pub(crate) fn pictures_in(dir: &std::path::Path, name: &str) -> Vec<String> {
    let main = format!("{name}.underlay");
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let f = e.file_name().into_string().ok()?;
            if f == main {
                return Some(MAIN.to_string());
            }
            f.strip_prefix(&main)?.strip_prefix('-').filter(|id| picture_ok(id) && *id != MAIN).map(str::to_string)
        })
        .collect();
    out.sort();
    out
}

/// The pictures area JSON `area` names: its `underlays`' ids, or `main` for the one `underlay` an area saved before them had.
pub(crate) fn named(area: &serde_json::Value) -> Vec<String> {
    match area["underlays"].as_array() {
        Some(list) => list.iter().filter_map(|u| u["id"].as_str()).filter(|id| picture_ok(id)).map(str::to_string).collect(),
        None if area["underlay"].is_object() => vec![MAIN.to_string()],
        None => Vec::new(),
    }
}

/// How long a picture file no saved record names is kept: an editor's undo may still bring its picture back, or another
/// editor's edit placing it may not be saved yet.
const GRACE: u64 = 3600;

/// Of the pictures `had`, those to clear when the area is full: none of `named` names them, and `age` says they were written
/// [`GRACE`] seconds ago or more.
fn stale(had: &[String], named: &[String], age: impl Fn(&str) -> Option<u64>) -> Vec<String> {
    had.iter().filter(|id| !named.contains(id) && age(id).is_some_and(|a| a >= GRACE)).cloned().collect()
}

/// Answers `/api/underlay`; `None` for any other request.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    if cx.path != "/api/underlay" {
        return None;
    }
    let name = cx.query.text("name");
    if !area_name_ok(&name) {
        return Some(refuse(400, &format!("bad area name {name:?}")));
    }
    if let Err(e) = guard_assignment(&name, &[]) {
        return Some(fail(403, &e));
    }
    let id = match cx.query.raw("picture") {
        None => MAIN.to_string(),
        Some(_) => cx.query.text("picture"),
    };
    if !picture_ok(&id) {
        return Some(refuse(400, &format!("bad picture id {id:?}: 1 to 16 small letters or digits")));
    }
    if cx.method == Method::Get && cx.query.raw("list").is_some() {
        return Some(json_response(200, &serde_json::json!({ "pictures": pictures_in(&areas_dir(), &name) })));
    }
    let path = picture_path(&areas_dir(), &name, &id);
    Some(match cx.method {
        Method::Get => match crate::atomic::read(&path) {
            Ok(picture) => match kind(&picture) {
                Some(mime) => tiny_http::Response::from_data(picture)
                    .with_header(response_header("Content-Type", mime))
                    .with_header(response_header("Cache-Control", "no-store")),
                None => refuse(500, &format!("{name}'s underlay isn't a picture")),
            },
            Err(_) => refuse(404, &format!("{name} has no underlay")),
        },
        Method::Put => {
            let body = match read_body(cx.req, super::body_max::UNDERLAY) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            match save(&name, &id, &body) {
                Ok(()) => json_response(200, &serde_json::json!({ "saved": body.len() })),
                Err(e) if e.downcast_ref::<crate::quota::Full>().is_some() => fail(413, &e),
                Err(e) if e.downcast_ref::<NotPicture>().is_some() => fail(415, &e),
                Err(e) if e.downcast_ref::<TooMany>().is_some() => fail(409, &e),
                Err(e) => fail(404, &e),
            }
        }
        Method::Delete => {
            let _ = std::fs::remove_file(&path);
            crate::quota::forget();
            json_response(200, &serde_json::json!({ "removed": name }))
        }
        _ => refuse(405, "GET, PUT or DELETE"),
    })
}

/// A body that isn't one of the pictures a browser draws ([`kind`]), answered 415.
#[derive(Debug)]
struct NotPicture;

impl std::fmt::Display for NotPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "that isn't a PNG, JPEG, WebP, GIF or BMP picture")
    }
}

impl std::error::Error for NotPicture {}

/// A new picture for an area that has [`PICTURES_MAX`] already, answered 409.
#[derive(Debug)]
struct TooMany;

impl std::fmt::Display for TooMany {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "an area keeps at most {PICTURES_MAX} pictures: remove one first")
    }
}

impl std::error::Error for TooMany {}

/// The media type of picture `bytes`, from its first bytes: PNG, JPEG, WebP, GIF or BMP; `None` for anything else. It is
/// answered as that type, never as what the upload claimed, so a page or a script can't be stored and served as one.
pub(super) fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"BM") && bytes.len() >= 26 {
        Some("image/bmp")
    } else {
        None
    }
}

/// Keeps `picture` as area `name`'s underlay, written whole or not at all. The area must be saved first (its working copy, an
/// export or an import): an underlay of no area would be a file nothing removes.
fn save(name: &str, id: &str, picture: &[u8]) -> Result<()> {
    if kind(picture).is_none() {
        return Err(NotPicture.into());
    }
    anyhow::ensure!(area_exists(name), "there is no area called {name}: save it first");
    let dir = areas_dir();
    std::fs::create_dir_all(&dir)?;
    let mut had = pictures_in(&dir, name);
    if !had.iter().any(|h| h == id) && had.len() >= PICTURES_MAX {
        // (full: the files the saved area names no picture of, and that nothing has written for an hour, make room)
        if let Some(area) = crate::atomic::read(&dir.join(format!("{name}.json"))).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            let now = std::time::SystemTime::now();
            let age = |id: &str| {
                let at = std::fs::metadata(picture_path(&dir, name, id)).and_then(|m| m.modified()).ok()?;
                Some(now.duration_since(at).map_or(0, |d| d.as_secs()))
            };
            for id in stale(&had, &named(&area), age) {
                let _ = std::fs::remove_file(picture_path(&dir, name, &id));
            }
            crate::quota::forget();
            had = pictures_in(&dir, name);
        }
        if had.len() >= PICTURES_MAX {
            return Err(TooMany.into());
        }
    }
    let path = picture_path(&dir, name, id);
    let before = std::fs::metadata(&path).map_or(0, |m| m.len());
    crate::quota::room(name, (picture.len() as u64).saturating_sub(before))?;
    crate::atomic::write(&path, picture)?;
    crate::quota::wrote((picture.len() as u64).saturating_sub(before));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_told_by_their_first_bytes() {
        assert_eq!(kind(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(kind(b"\xff\xd8\xff\xe0...."), Some("image/jpeg"));
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(kind(b"GIF89a.."), Some("image/gif"));
        assert_eq!(kind(&[b"BM".as_slice(), &[0; 30]].concat()), Some("image/bmp"));
        for not in [&b"<html><script>"[..], b"%PDF-1.7", b"", b"BM", b"RIFF\0\0\0\0WAVE"] {
            assert_eq!(kind(not), None, "{not:?}");
        }
    }

    #[test]
    fn pictures_are_found_by_their_files_and_main_is_the_old_one() {
        let dir = std::env::temp_dir().join(format!("ls-underlay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["town.underlay", "town.underlay-p1a", "town.underlay-BAD", "town.underlay-main", "townx.underlay-p2", "town.json"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        assert_eq!(pictures_in(&dir, "town"), ["main", "p1a"]);
        assert_eq!(picture_path(&dir, "town", "main"), dir.join("town.underlay"));
        assert_eq!(picture_path(&dir, "town", "p1a"), dir.join("town.underlay-p1a"));
        for bad in ["", "Main", "a-b", "a.b", "../x", "abcdefghijklmnopq"] {
            assert!(!picture_ok(bad), "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_pictures_an_area_names_and_the_unnamed_old_ones_a_full_area_clears() {
        let pic = |id: &str| serde_json::json!({ "id": id });
        assert_eq!(named(&serde_json::json!({ "underlays": [pic("main"), pic("p1"), pic("../x")] })), ["main", "p1"]);
        assert_eq!(named(&serde_json::json!({ "underlay": { "x": 1 } })), ["main"]);
        assert!(named(&serde_json::json!({ "underlay": null })).is_empty());
        let had: Vec<String> = ["main", "p1", "p2", "p3"].map(String::from).to_vec();
        let ages = |id: &str| Some(if id == "p3" { 10 } else { GRACE + 1 });
        // p1 named; p3 unnamed but new (an undo, or another editor's picture not saved yet): kept.
        assert_eq!(stale(&had, &["main".into(), "p1".into()], ages), ["p2"]);
    }
}
