// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The desktop app's own routes ([`crate::AppRoutes`]):
//!
//! - `POST /api/app/open` with `{"what": "data" | "log" | "folders" | "saved"}` opens the data folder, the log or the folder of
//!   the file the app saved last with the system, or shows the app's game-folder page. It answers 204, or `{"error": ...}` with
//!   409 when the app can't.
//! - `POST /api/app/save?name=<file name>` with the file as its body asks where to save it (the system's Save dialog) and writes
//!   it there: `{"path", "folder", "file"}` (what was written), 204 when the person cancelled, or `{"error": ...}` with 409.
//!   The page's own download would go to the Downloads folder unasked, and the page couldn't say where. `GET /api/app/save`
//!   answers `{"dialog": true}`, so the editor can tell this app from an older one before it sends a file the older one wouldn't
//!   read.
//! - `GET /api/app/update` answers the app's updater as JSON (`{"state": "checking" | "none" | "available" | "installing", ...}`),
//!   and `POST /api/app/update` installs the update it offers: 202, or `{"error": ...}` with 409.
//!
//! Only the app has them: `serve_local` registers what to do ([`set_routes`]); `landscaper serve` and team servers never do, so
//! for them the routes are unknown, like any other.

use std::sync::OnceLock;

use tiny_http::{Method, Response};

use super::{Answer, Ask, json_response, read_body, refuse};

static ROUTES: OnceLock<crate::AppRoutes> = OnceLock::new();

/// Registers the app's handlers, once, before it serves.
pub(crate) fn set_routes(routes: crate::AppRoutes) {
    let _ = ROUTES.set(routes);
}

/// Answers `/api/app/open`, `/api/app/update` and `/api/app/save` when the app registered its handlers; `None` for anything
/// else, and for those routes without them.
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    if !matches!(cx.path, "/api/app/open" | "/api/app/update" | "/api/app/save") || crate::workspace::team() {
        return None;
    }
    let routes = ROUTES.get()?;
    match (cx.path, &cx.method) {
        ("/api/app/save", Method::Post) => {
            let name = cx.query.text("name");
            if name.trim().is_empty() {
                return Some(refuse(400, "name: the file's name"));
            }
            Some(match read_body(cx.req, super::body_max::SAVE) {
                Ok(body) => saved((routes.save)(&name, &body)),
                Err(answer) => answer,
            })
        }
        ("/api/app/save", Method::Get) => Some(json_response(200, &serde_json::json!({ "dialog": true }))),
        ("/api/app/save", _) => Some(refuse(405, "GET or POST /api/app/save")),
        ("/api/app/update", Method::Get) => Some(json_response(200, &(routes.update)())),
        ("/api/app/update", Method::Post) => Some(done((routes.install)(), 202)),
        ("/api/app/update", _) => Some(refuse(405, "GET or POST /api/app/update")),
        (_, Method::Post) => Some(match read_body(cx.req, 4096) {
            Ok(body) => open(&routes.open, &body),
            Err(answer) => answer,
        }),
        _ => Some(refuse(405, "POST /api/app/open")),
    }
}

/// `status` with no body when the app did it, else 409 with why not.
fn done(outcome: Result<(), String>, status: u16) -> Answer {
    match outcome {
        Ok(()) => Response::from_data(Vec::new()).with_status_code(status),
        Err(why) => json_response(409, &serde_json::json!({ "error": why })),
    }
}

fn open(open: &crate::AppOpen, body: &[u8]) -> Answer {
    let what = serde_json::from_slice::<serde_json::Value>(body).ok().and_then(|v| v["what"].as_str().map(str::to_string));
    match what.as_deref() {
        Some(w @ ("data" | "log" | "folders" | "saved")) => done(open(w), 204),
        _ => refuse(400, "what: data, log, folders or saved"),
    }
}

/// Where the app saved a file, for the editor to say: the whole path, its folder and its name (which may have gained a number
/// or an extension); 204 when the person cancelled; 409 with why it couldn't.
fn saved(outcome: Result<Option<std::path::PathBuf>, String>) -> Answer {
    match outcome {
        Ok(Some(path)) => json_response(
            200,
            &serde_json::json!({
                "path": path.display().to_string(),
                "folder": path.parent().map_or_default(|d| d.display().to_string()),
                "file": path.file_name().map_or_default(|f| f.to_string_lossy().into_owned()),
            }),
        ),
        Ok(None) => Response::from_data(Vec::new()).with_status_code(204),
        Err(why) => json_response(409, &serde_json::json!({ "error": why })),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_opens_the_three_things_and_says_why_not() {
        let open: crate::AppOpen = Box::new(|w| if w == "log" { Err("no log".into()) } else { Ok(()) });
        assert_eq!(super::open(&open, br#"{"what":"data"}"#).status_code().0, 204);
        assert_eq!(super::open(&open, br#"{"what":"folders"}"#).status_code().0, 204);
        assert_eq!(super::open(&open, br#"{"what":"saved"}"#).status_code().0, 204);
        assert_eq!(super::open(&open, br#"{"what":"log"}"#).status_code().0, 409);
        assert_eq!(super::open(&open, br#"{"what":"/etc"}"#).status_code().0, 400);
        assert_eq!(super::open(&open, b"not json").status_code().0, 400);
    }

    #[test]
    fn a_save_says_where_the_file_went_or_that_nothing_was_written() {
        let path = std::path::Path::new("downloads").join("lake (2).lsarea");
        let answer = super::saved(Ok(Some(path.clone())));
        assert_eq!(answer.status_code().0, 200);
        let mut body = Vec::new();
        std::io::Read::read_to_end(&mut answer.into_reader(), &mut body).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["path"], path.display().to_string());
        assert_eq!(v["folder"], "downloads");
        assert_eq!(v["file"], "lake (2).lsarea");
        assert_eq!(super::saved(Ok(None)).status_code().0, 204);
        assert_eq!(super::saved(Err("the disk is full".into())).status_code().0, 409);
    }

    #[test]
    fn an_install_answers_202_or_why_not() {
        assert_eq!(super::done(Ok(()), 202).status_code().0, 202);
        assert_eq!(super::done(Err("nothing to install".into()), 202).status_code().0, 409);
    }
}
