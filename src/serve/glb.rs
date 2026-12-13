// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! An area from a 3D model, in two steps (docs/DESIGN-glb-import.md, "Where each part runs"): the editor sends the GLB and gets
//! a preview and the model's colour groups back (`POST /api/import/glb`); once the builder has picked a texture and a role for
//! each group, it confirms (`POST /api/import/glb/confirm`) and gets the area, saved in their workspace, with its features and
//! reference pictures. Between the two the import waits here, in memory, as a job only its sender can confirm.

#[cfg(not(target_family = "wasm"))]
pub(super) use self::native::{available, route};

/// The browser build takes no models.
#[cfg(target_family = "wasm")]
pub(super) fn available() -> bool {
    false
}

/// The browser build takes no models: the editor doesn't offer it there (`/api/me`'s `import_glb`).
#[cfg(target_family = "wasm")]
pub(super) fn route(_cx: &mut super::Ask<'_>) -> Option<super::Answer> {
    None
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result};
    use base64::Engine;
    use serde_json::{Value, json};
    use tiny_http::Method;

    use crate::import::glb::{self, GroupRoles, Imported, Options, Role, Smooth};
    use crate::serve::query::area_name_why;
    use crate::serve::{Answer, Ask, fail, json_response, read_body, refuse};

    /// How long an import waits for its confirmation.
    const KEEP: Duration = Duration::from_secs(60 * 60);
    /// The most imports waiting at once, everyone's: the oldest goes first.
    const MOST: usize = 16;

    /// An import waiting for its confirmation.
    struct Job {
        user: String,
        made: Instant,
        opts: Options,
        imported: Imported,
    }

    fn jobs() -> std::sync::MutexGuard<'static, HashMap<String, Job>> {
        static JOBS: LazyLock<Mutex<HashMap<String, Job>>> = LazyLock::new(Mutex::default);
        JOBS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether this engine takes models: not the in-browser engine (no threads), and not for a guest in someone's workspace.
    pub(in crate::serve) fn available() -> bool {
        !cfg!(target_family = "wasm") && crate::workspace::guest_of().is_none()
    }

    /// Answers the model import's routes; `None` for any other request.
    pub(in crate::serve) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
        let query = cx.query;
        Some(match (&cx.method, cx.path) {
            (Method::Post, "/api/import/glb") => {
                if !available() {
                    return Some(refuse(403, "making an area from a 3D model isn't open to you here"));
                }
                let opts = match options(query.number("tiles"), query.number("exaggerate"), query.get("smooth")) {
                    Ok(o) => o,
                    Err(e) => return Some(fail(400, &e)),
                };
                if let Err(full) = crate::quota::room("", 0) {
                    return Some(refuse(413, &full.to_string()));
                }
                let body = match read_body(cx.req, glb::MAX_BYTES) {
                    Ok(b) => b,
                    Err(refused) => return Some(refused),
                };
                let started = Instant::now();
                let made = {
                    let _job = crate::serve::job_as("an import of a 3D model");
                    glb::import_bytes(&body, opts)
                };
                drop(body);
                match made.and_then(|imp| preview(cx.me.user.clone(), opts, imp)) {
                    Ok(r) => {
                        crate::audit::log(
                            "import",
                            None,
                            true,
                            &format!(
                                "a 3D model, {} tiles, smoothing {}, {:.1} s",
                                opts.tiles,
                                opts.smooth.name(),
                                started.elapsed().as_secs_f32()
                            ),
                        );
                        json_response(200, &r)
                    }
                    Err(e) => {
                        crate::audit::log("import", None, false, &format!("a 3D model: {e:#}"));
                        fail(400, &e)
                    }
                }
            }
            (Method::Post, "/api/import/glb/confirm") => {
                if !available() {
                    return Some(refuse(403, "making an area from a 3D model isn't open to you here"));
                }
                let body = match read_body(cx.req, crate::serve::body_max::FIELDS) {
                    Ok(b) => b,
                    Err(refused) => return Some(refused),
                };
                let id = query.text("job");
                let Some(job) = take_job(&id, &cx.me.user) else {
                    return Some(refuse(410, "that import has expired or isn't yours: send the model again"));
                };
                let _job = crate::serve::job_as("an import of a 3D model");
                match confirm(&job, &body, query.one("replace")) {
                    Ok(r) => {
                        crate::audit::log("import", r["area"].as_str(), true, "from a 3D model");
                        json_response(200, &r)
                    }
                    Err(e) => {
                        // (A name already taken: the job stays, so the builder can pick another name and confirm again.)
                        jobs().insert(id, job);
                        if let Some(conflict) = crate::serve::areas::conflict(&e.name, &e.error) {
                            return Some(conflict);
                        }
                        if e.error.downcast_ref::<crate::quota::Full>().is_some() {
                            return Some(fail(413, &e.error));
                        }
                        fail(400, &e.error)
                    }
                }
            }
            _ => return None,
        })
    }

    /// The options from the route's query, checked.
    fn options(tiles: Option<usize>, exaggerate: Option<f32>, smooth: Option<String>) -> Result<Options> {
        let d = Options::default();
        let smooth = smooth.as_deref().map_or(Ok(d.smooth), str::parse::<Smooth>)?;
        Options { tiles: tiles.unwrap_or(d.tiles), exaggerate: exaggerate.unwrap_or(d.exaggerate), smooth }.checked()
    }

    /// A data URL of PNG bytes.
    fn data_url(png: &[u8]) -> String {
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
    }

    /// Keeps the import as a job and answers with its preview and groups.
    fn preview(user: String, opts: Options, imp: Imported) -> Result<Value> {
        let top = &imp.scan.top;
        let answer = json!({
            "preview": {
                "top_png": data_url(&glb::top_png(top, 2)?),
                "height_png": data_url(&glb::height_png(top)?),
                "relief_m": imp.scan.relief_m,
                "footprint_m": imp.scan.footprint_m,
                "metres_per_unit": imp.scan.metres_per_unit,
                "triangles": imp.scan.triangles,
                "things_share": imp.scan.things_share,
            },
            "groups": groups_json(&imp),
            "roles": Role::ALL.map(Role::name),
        });
        let id = format!("{:016x}", fastrand::u64(..));
        let mut jobs = jobs();
        jobs.retain(|_, j| j.made.elapsed() < KEEP);
        while jobs.len() >= MOST {
            let oldest = jobs.iter().min_by_key(|(_, j)| j.made).map(|(k, _)| k.clone()).expect("not empty");
            jobs.remove(&oldest);
        }
        jobs.insert(id.clone(), Job { user, made: Instant::now(), opts, imported: imp });
        let mut answer = answer;
        answer["job"] = json!(id);
        Ok(answer)
    }

    /// Each group as the dialog shows it, with its role and suggested texture.
    fn groups_json(imp: &Imported) -> Vec<Value> {
        imp.groups
            .groups
            .iter()
            .map(|g| {
                json!({ "id": g.id, "srgb": g.srgb, "share": g.share, "steep": g.steep, "role": imp.roles.of(g.id).name(),
                        "suggested": g.suggested })
            })
            .collect()
    }

    /// Job `id`, taken out, when it is `user`'s and still waiting.
    fn take_job(id: &str, user: &str) -> Option<Job> {
        let mut jobs = jobs();
        let job = jobs.remove(id)?;
        if job.user != user || job.made.elapsed() >= KEEP {
            if job.user != user {
                jobs.insert(id.to_string(), job);
            }
            return None;
        }
        Some(job)
    }

    /// Why a confirmation failed, with the name it was for.
    struct Failed {
        name: String,
        error: anyhow::Error,
    }

    /// The confirmation: the area painted with the builder's textures, saved as `name` in their workspace, its features (the kinds
    /// ticked), and its reference pictures.
    fn confirm(job: &Job, body: &[u8], replace: bool) -> std::result::Result<Value, Failed> {
        let sent: Value =
            serde_json::from_slice(body).map_err(|e| Failed { name: String::new(), error: anyhow::anyhow!("the body isn't JSON: {e}") })?;
        let name = sent["name"].as_str().unwrap_or_default().to_string();
        let failed = |error: anyhow::Error| Failed { name: name.clone(), error };
        if let Some(why) = area_name_why(&name) {
            return Err(failed(anyhow::anyhow!("the name {why}")));
        }
        confirmed(job, &sent, &name, replace).map_err(failed)
    }

    fn confirmed(job: &Job, sent: &Value, name: &str, replace: bool) -> Result<Value> {
        let imp = &job.imported;
        let k = imp.groups.k;
        let mut textures: Vec<String> = imp.groups.groups.iter().map(|g| g.suggested.clone()).collect();
        if let Some(m) = sent["textures"].as_object() {
            for (id, t) in m {
                let id: usize = id.parse().with_context(|| format!("textures: {id:?} isn't a group id"))?;
                let t = t.as_str().with_context(|| format!("textures: group {id}'s texture isn't text"))?;
                anyhow::ensure!(id < k, "textures: there is no group {id}");
                anyhow::ensure!(
                    !t.is_empty() && t.len() <= 64 && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '@')),
                    "textures: {t:?} isn't a texture id"
                );
                textures[id] = t.to_string();
            }
        }
        let mut roles = imp.roles.clone();
        if let Some(m) = sent["roles"].as_object() {
            for (id, r) in m {
                let id: usize = id.parse().with_context(|| format!("roles: {id:?} isn't a group id"))?;
                anyhow::ensure!(id < k, "roles: there is no group {id}");
                let r = r.as_str().and_then(Role::of_name).with_context(|| format!("roles: group {id}: {r} isn't a role"))?;
                roles.0[id] = r;
            }
        }
        let area = glb::area_json(name, &imp.scan.top, &imp.groups, &textures, job.opts.tiles)?;
        let body = serde_json::to_vec(&area)?;
        let (saved, version) = crate::serve::areas::save_area(name, &body, true, replace, None)?;
        let features = filtered(
            serde_json::to_value(crate::import::glb_features::features_with(
                &imp.scan.top,
                &imp.groups,
                &GroupRoles(roles.0),
                &imp.scan.thing,
            ))?,
            &sent["features"],
        );
        let names = ["Model from above", "Model from the south-west", "Model from the north-east"];
        let references: Vec<Value> = glb::references(&imp.scan.top)?
            .into_iter()
            .zip(names)
            .map(|((file, png), label)| json!({ "name": label, "png": data_url(&png), "look": file != "top" }))
            .collect();
        Ok(json!({ "area": name, "saved": saved, "version": version, "area_json": area, "features": features, "references": references }))
    }

    /// The features file with only the kinds `ticks` ask for (`{ roads, water, trees, buildings, boulders }`; a kind not given is
    /// kept).
    fn filtered(mut features: Value, ticks: &Value) -> Value {
        let off = |k: &str| ticks[k].as_bool() == Some(false);
        for (tick, kinds) in [
            ("roads", &["roads"][..]),
            ("water", &["lakes", "rivers"]),
            ("trees", &["trees"]),
            ("buildings", &["buildings"]),
            ("boulders", &["boulders"]),
        ] {
            if off(tick) {
                for kind in kinds {
                    if features.get(*kind).is_some() {
                        features[*kind] = json!([]);
                    }
                }
            }
        }
        features
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn options_take_the_defaults_and_refuse_what_is_out_of_range() {
            let o = options(None, None, None).unwrap();
            assert_eq!((o.tiles, o.exaggerate, o.smooth), (16, 1.0, Smooth::Light));
            assert!(options(Some(64), None, None).is_err());
            assert!(options(None, Some(9.0), None).is_err());
            assert!(options(None, None, Some("lots".into())).is_err());
            assert_eq!(options(Some(8), Some(1.5), Some("medium".into())).unwrap().smooth, Smooth::Medium);
        }

        #[test]
        fn unticked_kinds_are_left_out() {
            let f = json!({ "format": 1, "roads": [1], "lakes": [2], "rivers": [3], "trees": [4], "buildings": [5], "boulders": [6] });
            let out = filtered(f, &json!({ "water": false, "trees": true, "boulders": false }));
            assert_eq!(
                out,
                json!({ "format": 1, "roads": [1], "lakes": [], "rivers": [], "trees": [4], "buildings": [5], "boulders": [] })
            );
        }
    }
}
