// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Round trips with the toolset (docs/DESIGN-round-trip.md): the editable area an export leaves beside the area in the module
//! (its companion, an area file with `exported.json`), finding it again when the module comes back, and merging in what the
//! toolset changed since that export.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use mg_core::ResType;
use mg_gff::Struct;
use serde_json::{Value as Json, json};

use crate::things::{LISTS, MARK, position_of};

/// The companion's extension beside an area's files (it is an area file, [`crate::areafile`]).
pub const EXT: &str = crate::areafile::EXT;
/// The companion's type in a module file, under the area's resref: an ERF entry needs one of the game's types.
pub const RESTYPE: ResType = ResType::DAT;
/// `exported.json`'s format.
const FORMAT: u64 = 1;
/// How far (m) or how much (radians) a thing must have moved to count as moved: a toolset rewrite rounds floats.
pub(crate) const MOVED: f32 = 0.01;

/// The workspace's copy of the last export's companion (`exports/<name>.source.lsarea`).
pub fn kept_path(name: &str) -> PathBuf {
    crate::workspace::exports_dir().join(format!("{name}.source.{EXT}"))
}

/// Where the next export finds the module's ARE and GIT as a merge found them (`exports/<name>.toolset/`).
pub fn staged_dir(name: &str) -> PathBuf {
    crate::workspace::exports_dir().join(format!("{name}.toolset"))
}

/// The area's own settings as the editor reads them, less the hidden mark (an export's team mark isn't the builder's change).
fn settings_of(are: &Struct, git: &Struct) -> Json {
    let name =
        are.locstring("Name").and_then(|l| l.text(mg_core::Language::ENGLISH, mg_core::Gender::Male)).map(std::borrow::Cow::into_owned);
    let mut s = crate::settings::read(are, git, name);
    if let Some(o) = s.as_object_mut() {
        o.remove("gitVars");
    }
    if let Some(vars) = s["vars"].as_array_mut() {
        vars.retain(|v| v["name"] != crate::marker::VAR);
    }
    if let Some(c) = s["comments"].as_str() {
        let kept: Vec<&str> = c.lines().filter(|l| !l.starts_with("ref:")).collect();
        s["comments"] = kept.join("\n").into();
    }
    s
}

/// A GFF struct as JSON with its keys sorted, for a hash that doesn't depend on the order a writer put the fields in.
fn canonical(v: &Json) -> Json {
    match v {
        Json::Object(m) => {
            let sorted: std::collections::BTreeMap<String, Json> = m.iter().map(|(k, v)| (k.clone(), canonical(v))).collect();
            Json::Object(sorted.into_iter().collect())
        }
        Json::Array(a) => Json::Array(a.iter().map(canonical).collect()),
        _ => v.clone(),
    }
}

/// A hash of what a thing's GIT entry holds besides where it stands and faces (and the marks), and with `look` its visual
/// transform too: a summary keeps both, `plain` without it, so an older summary's `rest` still compares.
pub(crate) fn rest_hash(s: &Struct, look: bool) -> String {
    use sha2::Digest;
    let mut s = s.clone();
    for l in ["X", "Y", "Z", "Bearing", "XPosition", "YPosition", "ZPosition", "XOrientation", "YOrientation"] {
        s.remove(l);
    }
    if !look {
        s.remove("VisTransformList");
    }
    if let Some(vars) = s.list_mut("VarTable") {
        vars.retain(|v| v.string("Name") != Some(crate::marker::VAR.as_bytes()));
    }
    let json = mg_gff::struct_to_json(&s, mg_core::Codepage::default()).map_or(Json::Null, |j| canonical(&j));
    let d = sha2::Sha256::digest(json.to_string().as_bytes());
    d.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// The editor's id of an object-mode placeable the export placed (tagged `<prefix>_p<id>`, crate::objects::tag).
fn object_id(o: &Struct) -> Option<i64> {
    if let Some(id) = crate::objects::object_mark(o) {
        return Some(id);
    }
    let tag = String::from_utf8_lossy(o.string("Tag")?).into_owned();
    let (_, n) = tag.rsplit_once("_p")?;
    (!n.is_empty() && n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok()).flatten()
}

/// Whether GIT entry `o` of `list` is one an export made for the editor (a thing, an object-mode placeable, an entrance's door),
/// not one placed in the toolset.
pub fn editors(list: &str, o: &Struct) -> bool {
    (list == "Placeable List" && object_id(o).is_some())
        || (list == "Door List" && crate::generator::engine_door(o).is_some())
        || crate::things::mark_of(o).is_some()
}

/// The GIT of area `name` as its next export will keep it: the one a merge staged, else the installed module's (the area on its
/// own tileset in module `module`). None when there is neither.
pub fn module_git(name: &str, module: &str) -> Option<Struct> {
    let dir = staged_dir(name);
    if dir.join("area.are").is_file() {
        return std::fs::read(dir.join("area.git")).ok().and_then(|g| mg_gff::Gff::read(&g).ok()).map(|g| g.root);
    }
    let plain = !module.is_empty() && module.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let path = crate::workspace::nwn_folder("modules").filter(|_| plain)?.join(format!("{module}.mod"));
    git_on(&mg_module::Module::open(&path).ok()?, name)
}

/// The GIT of module `m`'s area on tileset `name`.
pub(crate) fn git_on(m: &mg_module::Module, name: &str) -> Option<Struct> {
    let res = area_on(m, name).ok()??;
    m.gff(&mg_resman::ResKey { resref: res, restype: ResType::GIT })?.ok().map(|g| g.root)
}

/// The objects placed in the toolset that GIT `git` holds: it less the export's own.
pub fn toolset_only(git: &Struct) -> Struct {
    let mut out = git.clone();
    for list in LISTS {
        if let Some(l) = out.list_mut(list) {
            l.retain(|o| !editors(list, o));
        }
    }
    out
}

/// Whether two poses (`{x, y, bearing}`, and a placeable's `pitch` and `roll`) are apart by more than a rewrite's rounding.
fn apart(a: &Json, b: &Json) -> bool {
    let f = |v: &Json, k: &str| v[k].as_f64().unwrap_or(0.0) as f32;
    ["x", "y", "bearing", "pitch", "roll"].iter().any(|k| (f(a, k) - f(b, k)).abs() > MOVED)
}

/// Whether two looks (`scale`, `pitch`, `roll`, left out at their defaults) are apart by more than a rewrite's rounding.
fn looks_apart(a: &Json, b: &Json) -> bool {
    let f = |v: &Json, k: &str, d: f64| v[k].as_f64().unwrap_or(d) as f32;
    [("scale", 1.0), ("pitch", 0.0), ("roll", 0.0)].iter().any(|&(k, d)| (f(a, k, d) - f(b, k, d)).abs() > MOVED)
}

/// The height the export works out at a point of the area as it was last exported: `(list, x, y)` to that height, and how far off it
/// (m) a toolset that puts an object on the walkmesh there may be. None when it isn't known.
pub(crate) type Ground<'a> = dyn Fn(&str, f32, f32) -> Option<(f32, f32)> + 'a;

/// How far (m) the toolset has an object of `list` above the height the export works out, when it changed that since the export
/// (`e`, `th`: its poses then and now): `was` is its raise then. An object the toolset moved it also put on the ground there, so its
/// raise is read against that ground, give or take what the walkmesh and our ground differ by. None: as it was, or not known (an
/// export before heights were kept).
fn raise_now(list: &str, e: &Json, th: &Json, was: f32, ground: &Ground<'_>) -> Option<f32> {
    let f = |v: &Json, k: &str| v[k].as_f64().map(|v| v as f32);
    let (ez, z, x, y) = (f(e, "z")?, f(th, "z")?, f(th, "x")?, f(th, "y")?);
    let moved = (x - f(e, "x")?).abs() > MOVED || (y - f(e, "y")?).abs() > MOVED;
    let now = if !moved {
        was + z - ez
    } else if matches!(list, "TriggerList" | "Encounter List") {
        // (Aurora stands these at 0, their outline's points at their heights.)
        return None;
    } else {
        let (h, near) = ground(list, x, y)?;
        match z - h {
            r if (r - was).abs() <= near => return None,
            r if r.abs() <= near => 0.0,
            r => r,
        }
    };
    let now = now.clamp(*crate::heightmap::RAISE.start(), *crate::heightmap::RAISE.end());
    // (To the millimetre, so a rewrite's rounding is no raise.)
    let now = (now * 1000.0).round() / 1000.0;
    ((now - was).abs() > MOVED).then_some(if now.abs() <= MOVED { 0.0 } else { now })
}

/// Sets `o`'s `key` (a thing's `raise`, an object's `lift`) to `v` metres, left out at 0.
fn set_height(o: &mut Json, key: &str, v: f32) {
    if v == 0.0 {
        o.as_object_mut().map(|o| o.remove(key));
    } else {
        // (through its text: 0.35, not 0.3499999940395355)
        o[key] = json!(v.to_string().parse::<f64>().unwrap_or(0.0));
    }
}

/// The summary the last export of area or piece `name` here left ([`kept_path`]).
fn kept_summary(name: &str) -> Option<Json> {
    let kept = std::fs::read(kept_path(name)).ok()?;
    if let Some(c) = crate::canvas_back::Companion::read(&kept).ok()? {
        return Some(c.exported);
    }
    serde_json::from_slice(crate::areafile::AreaFile::read(&kept).ok()?.exported.as_deref()?).ok()
}

/// [`Ground`] of area `name` from the files of its last export here, when that is the export `exported` describes.
pub(crate) fn exported_ground(name: &str, exported: &Json) -> Option<impl Fn(&str, f32, f32) -> Option<(f32, f32)> + use<>> {
    if kept_summary(name)? != *exported {
        return None;
    }
    let hm = crate::heightmap::read(&crate::workspace::exports_dir().join(format!("{name}.json"))).ok()?;
    let scene = crate::objects::scene_of(&hm);
    let imported = crate::import::original(name).is_some();
    let sills = crate::import::Sills::new(imported.then_some(name));
    Some(move |list: &str, x: f32, y: f32| {
        if let Some(z) = sills.height(x, y).filter(|_| list == "Door List") {
            return Some((z, 0.02));
        }
        let at = |x: f32, y: f32| crate::things::stands_at(&hm, scene.as_ref(), x, y);
        let h = at(x, y);
        // (On a slope the walkmesh cuts across our samples; an imported tile's can be 20 cm off them anywhere.)
        let relief =
            [(0.3, 0.0), (-0.3, 0.0), (0.0, 0.3), (0.0, -0.3)].iter().map(|(a, b)| (at(x + a, y + b) - h).abs()).fold(0.0, f32::max);
        Some((h, (0.02 + relief + if imported { 0.25 } else { 0.0 }).min(0.5)))
    })
}

/// A hash of an area's tiles (model, turn, height of each): the export's own, which the toolset leaves as they are.
pub(crate) fn tiles_hash(are: &Struct) -> Json {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    for t in are.list("Tile_List").unwrap_or(&[]) {
        for l in ["Tile_ID", "Tile_Orientation", "Tile_Height"] {
            h.update(t.integer(l).unwrap_or(0).to_le_bytes());
        }
    }
    h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect::<String>().into()
}

/// What an area's ARE and GIT hold that a merge compares: `exported.json` (written at the export, of the module it left) or the
/// same of the module as it came back.
pub fn summary(are: &Struct, git: Option<&Struct>) -> Json {
    let empty = Struct::new(0);
    let git = git.unwrap_or(&empty);
    let (mut things, mut originals) = (serde_json::Map::new(), serde_json::Map::new());
    let (mut objects, mut doors) = (serde_json::Map::new(), serde_json::Map::new());
    let mut others = 0;
    let pose = |list: &str, o: &Struct| {
        let ([x, y, z], bearing) = position_of(list, o).unwrap_or(([0.0; 3], 0.0));
        json!({ "x": x, "y": y, "z": z, "bearing": bearing })
    };
    for list in LISTS {
        for o in git.list(list).unwrap_or(&[]) {
            if list == "Placeable List"
                && let Some(id) = object_id(o)
            {
                let mut p = pose(list, o);
                for (k, v) in ["pitch", "roll"].iter().zip(crate::objects::tilt_of(o)).filter(|(_, v)| *v != 0.0) {
                    p[k] = json!(v);
                }
                objects.insert(id.to_string(), p);
                continue;
            }
            if list == "Door List"
                && let Some(id) = crate::generator::door_mark(o)
            {
                let mut d = pose(list, o);
                d["link"] = String::from_utf8_lossy(o.string("LinkedTo").unwrap_or_default()).into_owned().into();
                doors.insert(id.to_string(), d);
                continue;
            }
            // (A gate stands where its wall has it: one moved in the toolset goes back.)
            if list == "Door List" && crate::generator::engine_door(o).is_some() {
                continue;
            }
            if let Some(key) = crate::things::orig_mark(o) {
                let mut look = pose(list, o);
                look.as_object_mut().map(|o| o.remove("bearing"));
                for (k, v) in crate::things::look_of(list, o) {
                    look[k] = json!(v);
                }
                originals.insert(key, look);
            }
            match crate::things::mark_of(o) {
                Some(id) => {
                    let ([x, y, z], bearing) = position_of(list, o).unwrap_or(([0.0; 3], 0.0));
                    let mut t = json!({ "list": list, "x": x, "y": y, "z": z, "bearing": bearing, "rest": rest_hash(o, true), "plain": rest_hash(o, false) });
                    for (k, v) in crate::things::look_of(list, o) {
                        t[k] = json!(v);
                    }
                    things.insert(id.to_string(), t);
                }
                None => others += 1,
            }
        }
    }
    json!({
        "format": FORMAT,
        "settings": settings_of(are, git),
        "atmosphere": crate::atmosphere::read(are),
        "things": things,
        "objects": objects,
        "doors": doors,
        "originals": originals,
        "others": others,
        "tiles": tiles_hash(are),
    })
}

/// The companion of area `name` (its working copy as saved, `area`) whose export left `are` and `git` in the module.
pub fn companion(area: Vec<u8>, are: &Struct, git: Option<&Struct>) -> Result<Vec<u8>> {
    let v: Json = serde_json::from_slice(&area).context("the area isn't JSON")?;
    let name = v["name"].as_str().context("the area has no name")?.to_string();
    let mut file = crate::areafile::AreaFile::gather(area, None)?;
    file.exported = Some(serde_json::to_vec(&summary(are, git))?);
    file.zip(&name)
}

/// The companion of area `resref` in what `path` is (a module file, a folder of the module's source, an area's own file), if it
/// has one.
pub fn find(path: &Path, resref: &str) -> Option<Vec<u8>> {
    let resref = resref.to_ascii_lowercase();
    let file = format!("{resref}.{EXT}");
    if path.is_file() {
        let lower = path.file_name()?.to_string_lossy().to_ascii_lowercase();
        #[expect(clippy::case_sensitive_file_extension_comparisons, reason = "`lower` is the name in lower case already")]
        let is_area = lower.ends_with(".are") || lower.ends_with(".are.json");
        if is_area {
            return std::fs::read(path.with_file_name(file)).ok();
        }
        let m = mg_module::Module::open(path).ok()?;
        let key = mg_resman::ResKey { resref: mg_core::ResRef::from_str(&resref).ok()?, restype: RESTYPE };
        return m.get(&key).map(<[u8]>::to_vec);
    }
    // A folder: beside the area's own file, wherever that is in it (a few levels down at most).
    fn walk(dir: &Path, file: &str, depth: usize) -> Option<PathBuf> {
        let mut subs = Vec::new();
        for e in std::fs::read_dir(dir).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                subs.push(p);
            } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(file) {
                return Some(p);
            }
        }
        if depth == 0 {
            return None;
        }
        subs.into_iter().find_map(|s| walk(&s, file, depth - 1))
    }
    walk(path, &file, 4).and_then(|p| std::fs::read(p).ok())
}

/// The workspace area an export of which `are` is: its tileset is that export's own (the area's name), or its hidden mark is. The
/// area may be deleted since: its last export's companion ([`kept_path`]) stays.
pub fn workspace_area(are: &Struct, git: Option<&Struct>) -> Option<String> {
    let tileset = are.resref("Tileset")?.to_string().to_ascii_lowercase();
    // (Its tiles as that export laid them, too: a workspace area that happens to share a name with a game tileset isn't it.)
    let exported = |n: &str| {
        std::fs::read(kept_path(n))
            .ok()
            .and_then(|z| crate::areafile::AreaFile::read(&z).ok())
            .and_then(|f| serde_json::from_slice::<Json>(f.exported.as_deref()?).ok())
            .is_some_and(|e| e["tiles"] == tiles_hash(are))
    };
    if crate::workspace::plain_name(&tileset) && exported(&tileset) {
        return Some(tileset);
    }
    marked_area(are, git).filter(|area| exported(area))
}

/// The area its hidden mark says this is, when the mark is the acting builder's.
fn marked_area(are: &Struct, git: Option<&Struct>) -> Option<String> {
    // (In the GIT, where the toolset keeps an area's variables; an older export left it in the ARE.)
    let mark = git
        .into_iter()
        .chain([are])
        .flat_map(|s| s.list("VarTable").unwrap_or(&[]))
        .find(|v| v.string("Name") == Some(crate::marker::VAR.as_bytes()));
    let id = mark.and_then(|v| v.string("Value")).map(|b| String::from_utf8_lossy(b).into_owned())?;
    let who = crate::marker::who(&id).ok().flatten()?;
    let (user, area) = who.split_once('/')?;
    (user == crate::workspace::acting_user()).then(|| area.to_string())
}

/// The canvas of this workspace that has a piece of the name `tileset` (each piece is an area on a tileset of its own name), or had
/// one when it was last exported.
fn canvas_with(tileset: &str) -> Option<String> {
    let dir = crate::workspace::canvases_dir();
    let has = |h: &crate::canvas::Header| crate::cut::pieces(h).iter().any(|p| p.name == tileset);
    if let Some((canvas, ..)) = crate::canvas::list(&dir).into_iter().find(|(_, h, _)| h.as_ref().is_ok_and(has)) {
        return Some(canvas);
    }
    // (Renamed or taken out since: its last export names the canvas's module.)
    let header = std::fs::read(crate::workspace::exports_dir().join(format!("{tileset}.json"))).ok()?;
    let header = serde_json::from_slice::<Json>(&header).ok()?;
    let module = header["module"].as_str()?.to_string();
    let piece = header["origin"]["kind"] == "canvas" || !kept_path(tileset).exists();
    (piece && crate::canvas::name_ok(&module) && crate::canvas::Canvas::at(&dir, &module).exists()).then_some(module)
}

/// Why an area on tileset `tileset` can't be imported, when that is a piece of one of this workspace's canvases by its name and
/// nothing says what its export left; None when it isn't one of theirs (another builder's says nothing of itself).
pub fn canvas_piece_named(tileset: &str) -> Option<String> {
    let tileset = tileset.to_ascii_lowercase();
    let canvas = Some(&tileset).filter(|t| crate::workspace::plain_name(t)).and_then(|t| canvas_with(t))?;
    Some(crate::canvas_back::refusal(
        &tileset,
        &canvas,
        "the file doesn't hold what its export left there, so what changed since can't be told",
        &format!("export {canvas} again and work in the toolset on that module"),
    ))
}

/// [`canvas_piece_named`] of the area `are` (with its GIT), when it is certain that a canvas export made it: its hidden mark is
/// this builder's, or its tiles are those the canvas's module has. (Its name alone could be a game tileset's.)
pub fn canvas_piece(are: &Struct, git: Option<&Struct>) -> Option<String> {
    let tileset = are.resref("Tileset")?.to_string().to_ascii_lowercase();
    let said = canvas_piece_named(&tileset)?;
    let marked = || marked_area(are, git).is_some_and(|area| area == tileset);
    let laid = || {
        let path = crate::workspace::nwn_folder("modules")?.join(format!("{}.mod", canvas_with(&tileset)?));
        let m = mg_module::Module::open(&path).ok()?;
        let res = area_on(&m, &tileset).ok()??;
        let last = m.gff(&mg_resman::ResKey { resref: res, restype: ResType::ARE })?.ok()?;
        Some(tiles_hash(&last.root) == tiles_hash(are))
    };
    (marked() || laid() == Some(true)).then_some(said)
}

/// What a merge did: sentences for the builder, the clashes (each with the editor's value, to undo it), and the things handed to
/// the toolset.
#[derive(Debug, Default)]
pub struct Merged {
    pub changes: Vec<String>,
    pub clashes: Vec<Json>,
    pub released: Vec<i64>,
    pub toolset_objects: usize,
    /// An imported area's own objects the toolset raised or lowered, by key, each with its raise now (m).
    pub raised: Vec<(String, f32)>,
}

/// Merges into the working copy `ours` what the toolset changed since the export: `base` is the working copy the export wrote
/// (the companion's `area.json`), `exported` that export's summary, `theirs` the summary of the module as it came back. The
/// toolset's change wins a clash. `ground`: see [`Ground`].
pub fn merge(ours: &mut Json, base: &Json, exported: &Json, theirs: &Json, ground: &Ground<'_>) -> Merged {
    let first_edits = ours["originals"]["edited"].clone();
    let mut out = Merged { toolset_objects: theirs["others"].as_u64().unwrap_or(0) as usize, ..Merged::default() };
    // Settings and light: value by value.
    for (part, what) in [("settings", "the area's"), ("atmosphere", "the area's light and fog:")] {
        let Some(t) = theirs[part].as_object() else { continue };
        for (k, tv) in t {
            let ev = &exported[part][k];
            if tv == ev {
                continue;
            }
            // (None of its own yet: the whole of the module's, so nothing of it is left half set.)
            if !ours[part].is_object() {
                ours[part] = Json::Object(t.clone());
            }
            // (The area's name is read as `nameText`; the one the editor sets, and the export writes, is `name`.)
            let k = if part == "settings" && k == "nameText" && tv.is_string() { "name" } else { k.as_str() };
            let (ov, bv) = (ours[part][k].clone(), base[part][k].clone());
            if ov != bv && ov != *tv {
                out.clashes.push(json!({
                    "what": format!("{what} {k}"), "kind": part, "key": k, "editor": ov, "toolset": tv,
                }));
            } else {
                out.changes.push(format!("{what} {k} was changed in the toolset"));
            }
            ours[part][k] = tv.clone();
        }
    }
    // The editor's object-mode placeables: moved or turned in the toolset, they stand there (the export places them where the
    // editor has them); deleted there, they go.
    if let (Some(was), Some(list)) = (exported["objects"].as_object(), ours["objects"].as_array().cloned()) {
        let mut kept = Vec::new();
        for mut o in list {
            let Some(e) = o["id"].as_i64().and_then(|id| was.get(&id.to_string())) else {
                kept.push(o);
                continue;
            };
            let id = o["id"].as_i64().unwrap_or(0);
            let in_base = base["objects"].as_array().and_then(|b| b.iter().find(|b| b["id"].as_i64() == Some(id)));
            let label = format!("placeable {}", o["name"].as_str().or(o["model"].as_str()).unwrap_or("object"));
            match theirs["objects"].get(id.to_string()) {
                None => {
                    if in_base != Some(&o) {
                        out.clashes.push(
                            json!({ "what": format!("{label} was deleted in the toolset"), "kind": "object", "id": id, "editor": o }),
                        );
                    } else {
                        out.changes.push(format!("{label} was deleted in the toolset"));
                    }
                }
                Some(th) => {
                    // (Its height too: an object has its own, `z`, and says how far that is over the ground, `lift`.)
                    let lift = |o: &Json| o["lift"].as_f64().unwrap_or(0.0) as f32;
                    let was = in_base.map_or(0.0, lift);
                    let lifted = raise_now("Placeable List", e, th, was, ground);
                    let number = |v: &Json, k: &str| v[k].as_f64().unwrap_or(0.0);
                    let sideways = ["x", "y"].iter().any(|k| (number(th, k) - number(e, k)).abs() as f32 > MOVED);
                    if apart(th, e) || lifted.is_some() {
                        if in_base.is_some_and(|b| apart(b, &o) || (lift(b) - lift(&o)).abs() > MOVED) {
                            out.clashes.push(json!({ "what": format!("{label} was moved in the toolset"), "kind": "object", "id": id, "editor": o.clone() }));
                        } else {
                            out.changes.push(format!("{label} was moved in the toolset"));
                        }
                        if sideways && th["z"].is_number() {
                            o["z"] = th["z"].clone();
                        } else if let (Some(lifted), Some(z)) = (lifted, o["z"].as_f64()) {
                            o["z"] = json!(z + f64::from(lifted - lift(&o)));
                        }
                        if let Some(lifted) = lifted {
                            set_height(&mut o, "lift", lifted);
                        }
                        for k in ["x", "y", "bearing"] {
                            o[k] = th[k].clone();
                        }
                        for k in ["pitch", "roll"] {
                            match (&th[k], o.as_object_mut()) {
                                (Json::Null, Some(o)) => _ = o.remove(k),
                                (v, _) => o[k] = v.clone(),
                            }
                        }
                    }
                    kept.push(o);
                }
            }
        }
        ours["objects"] = Json::Array(kept);
    }
    // The entrances' doors: moved or turned in the toolset, the entrance keeps the door where the toolset put it; its
    // transition set there, the entrance links there; deleted there, the entrance stays and the export makes no door.
    if let (Some(was), Some(list)) = (exported["doors"].as_object(), ours.get_mut("entrances").and_then(Json::as_array_mut)) {
        for en in list {
            let Some(id) = en["id"].as_i64() else { continue };
            let Some(e) = was.get(&id.to_string()) else { continue };
            let label = format!("the door of entrance {id}");
            let in_base = base["entrances"].as_array().and_then(|b| b.iter().find(|b| b["id"].as_i64() == Some(id)));
            let mine = in_base != Some(&*en);
            let Some(th) = theirs["doors"].get(id.to_string()) else {
                if en["door"] == false {
                    continue;
                }
                // (Always undoable: Keep mine brings the door back.)
                out.clashes.push(json!({ "what": format!("{label} was deleted in the toolset"), "kind": "entrance", "id": id,
                    "editor": en.clone(), "both": mine }));
                en["door"] = false.into();
                continue;
            };
            let (moved, linked) = (apart(th, e), th["link"] != e["link"]);
            if !moved && !linked {
                continue;
            }
            let said = match (moved, linked) {
                (true, true) => "was moved and its transition changed in the toolset",
                (true, false) => "was moved in the toolset",
                _ => "had its transition changed in the toolset",
            };
            if mine {
                out.clashes.push(json!({ "what": format!("{label} {said}"), "kind": "entrance", "id": id, "editor": en.clone() }));
            } else {
                out.changes.push(format!("{label} {said}"));
            }
            if moved {
                en["door"] = json!({ "x": th["x"], "y": th["y"], "z": th["z"], "bearing": th["bearing"] });
            }
            if linked {
                match th["link"].as_str().filter(|l| !l.is_empty()) {
                    Some(l) => en["link"] = l.into(),
                    None => {
                        en.as_object_mut().map(|o| o.remove("link"));
                    }
                }
            }
        }
    }
    // An imported area's own objects the editor sized or tilted, sized or tilted in the toolset since: the editor takes the
    // toolset's look, so the next export doesn't size them over. (One the editor never sized keeps the toolset's anyway.)
    if let (Some(was), Some(now)) = (exported["originals"].as_object(), theirs["originals"].as_object()) {
        for (key, e) in was {
            let Some(th) = now.get(key).filter(|th| looks_apart(th, e)) else { continue };
            let (list, tag) = (key.split(':').next().unwrap_or_default(), key.splitn(3, ':').nth(2).unwrap_or_default());
            let keys: &[&str] = if list == "Placeable List" { &["scale", "pitch", "roll"] } else { &["scale"] };
            let mine = ours["originals"]["edited"].get(key).cloned();
            let had = base["originals"]["edited"].get(key);
            let looked = |v: Option<&Json>| v.is_some_and(|v| keys.iter().any(|k| v.get(k).is_some()));
            if !looked(mine.as_ref()) && !looked(had) {
                continue;
            }
            let kind = crate::things::kind_of_list(list).map_or("object", crate::things::kind_name);
            let label = format!("original {kind} {}", if tag.is_empty() { key } else { tag });
            let f = |v: &Json, k: &str, d: f64| v[k].as_f64().unwrap_or(d) as f32;
            let said = if (f(th, "scale", 1.0) - f(e, "scale", 1.0)).abs() > MOVED { "resized" } else { "tilted" };
            let num = |v: Option<&Json>, k: &str| v.and_then(|v| v[k].as_f64());
            let changed = keys.iter().any(|k| match (num(mine.as_ref(), k), num(had, k)) {
                (Some(a), Some(b)) => (a - b).abs() as f32 > MOVED,
                (a, b) => a.is_some() != b.is_some(),
            });
            if changed {
                out.clashes.push(json!({ "what": format!("{label} was {said} in the toolset"), "kind": "original", "key": key,
                    "editor": mine.clone().unwrap_or(Json::Null) }));
            } else {
                out.changes.push(format!("{label} was {said} in the toolset"));
            }
            if !ours["originals"].is_object() {
                ours["originals"] = json!({ "removed": [], "moved": {}, "edited": {} });
            }
            let edit = &mut ours["originals"]["edited"][key.as_str()];
            for &k in keys {
                edit[k] = json!(th[k].as_f64().unwrap_or(if k == "scale" { 1.0 } else { 0.0 }));
            }
        }
    }
    // Raised or lowered in the toolset: the editor's raise takes it, whether or not the editor had raised it, so it is drawn there.
    // (One the toolset moved sideways is the toolset's, as before.)
    if let (Some(was), Some(now)) = (exported["originals"].as_object(), theirs["originals"].as_object()) {
        for (key, e) in was {
            let Some(th) = now.get(key) else { continue };
            let raise = |v: &Json| crate::things::raise_in(&v[key.as_str()]);
            let had = raise(&base["originals"]["edited"]);
            let list = key.split(':').next().unwrap_or_default();
            let Some(raised) = raise_now(list, e, th, had, &|_, _, _| None) else { continue };
            let tag = key.splitn(3, ':').nth(2).unwrap_or_default();
            let kind = crate::things::kind_of_list(list).map_or("object", crate::things::kind_name);
            let label = format!("original {kind} {}", if tag.is_empty() { key } else { tag });
            let said = if raised > had { "raised" } else { "lowered" };
            if (raise(&first_edits) - had).abs() > MOVED {
                out.clashes.push(json!({ "what": format!("{label} was {said} in the toolset"), "kind": "original", "key": key,
                    "editor": first_edits.get(key).cloned().unwrap_or(Json::Null) }));
            } else {
                out.changes.push(format!("{label} was {said} in the toolset"));
            }
            if !ours["originals"].is_object() {
                ours["originals"] = json!({ "removed": [], "moved": {}, "edited": {} });
            }
            let edited = &mut ours["originals"]["edited"];
            set_height(&mut edited[key.as_str()], "raise", raised);
            if edited[key.as_str()].as_object().is_none_or(serde_json::Map::is_empty) {
                edited.as_object_mut().map(|o| o.remove(key));
            }
            out.raised.push((key.clone(), raised));
        }
    }
    // The editor's things.
    let base_things: Vec<Json> = base["things"].as_array().cloned().unwrap_or_default();
    let things = ours["things"].as_array().cloned().unwrap_or_default();
    let mut kept = Vec::new();
    let Some(was) = exported["things"].as_object() else {
        return out;
    };
    for mut t in things {
        let Some(id) = t["id"].as_i64() else {
            kept.push(t);
            continue;
        };
        let Some(e) = was.get(&id.to_string()) else {
            kept.push(t);
            continue;
        };
        let label = format!(
            "{} {}",
            t["kind"].as_str().unwrap_or("thing"),
            t["tag"].as_str().filter(|s| !s.is_empty()).map_or(id.to_string(), str::to_string)
        );
        let in_base = base_things.iter().find(|b| b["id"].as_i64() == Some(id));
        let ours_changed = in_base != Some(&t);
        let f = |v: &Json, k: &str| v[k].as_f64().unwrap_or(0.0) as f32;
        // (A clash keeps the editor's thing as it was before the merge, to put back.)
        let mine = t.clone();
        let clash = |out: &mut Merged, said: &str| {
            out.clashes.push(json!({ "what": format!("{label} {said}"), "kind": "thing", "id": id, "editor": mine.clone() }));
        };
        match theirs["things"].get(id.to_string()) {
            None => {
                if ours_changed {
                    clash(&mut out, "was deleted in the toolset");
                } else {
                    out.changes.push(format!("{label} was deleted in the toolset"));
                }
            }
            // (An export before sizes kept only `rest`, its look in it.)
            Some(th) if if e["plain"].is_string() { th["plain"] != e["plain"] } else { th["rest"] != e["rest"] } => {
                if ours_changed {
                    clash(&mut out, "was changed in the toolset: it is the toolset's now");
                } else {
                    out.changes.push(format!("{label} was changed in the toolset: it is the toolset's now"));
                }
                out.released.push(id);
            }
            Some(th) => {
                let moved = (f(th, "x") - f(e, "x")).abs() > MOVED
                    || (f(th, "y") - f(e, "y")).abs() > MOVED
                    || (f(th, "bearing") - f(e, "bearing")).abs() > MOVED;
                if moved {
                    let ours_moved = in_base.is_some_and(|b| ["x", "y", "bearing"].iter().any(|k| (f(b, k) - f(&t, k)).abs() > MOVED));
                    if ours_moved {
                        clash(&mut out, "was moved in the toolset");
                    } else {
                        out.changes.push(format!("{label} was moved in the toolset"));
                    }
                    t["x"] = json!(th["x"]);
                    t["y"] = json!(th["y"]);
                    t["bearing"] = json!(th["bearing"]);
                }
                // Raised or lowered there: the editor takes its height over the ground.
                let was = in_base.map_or(0.0, |b| f(b, "raise"));
                if let Some(raised) = raise_now(e["list"].as_str().unwrap_or_default(), e, th, was, ground) {
                    let said = if raised > was { "raised" } else { "lowered" };
                    if (f(&t, "raise") - was).abs() > MOVED {
                        clash(&mut out, &format!("was {said} in the toolset"));
                    } else {
                        out.changes.push(format!("{label} was {said} in the toolset"));
                    }
                    set_height(&mut t, "raise", raised);
                }
                // Sized or tilted in the toolset: the editor takes its look.
                if e["plain"].is_string() && looks_apart(th, e) {
                    let said = if (f(th, "scale") - f(e, "scale")).abs() > MOVED { "resized" } else { "tilted" };
                    if in_base.is_some_and(|b| looks_apart(b, &t)) {
                        clash(&mut out, &format!("was {said} in the toolset"));
                    } else {
                        out.changes.push(format!("{label} was {said} in the toolset"));
                    }
                    for k in ["scale", "pitch", "roll"] {
                        match (&th[k], t.as_object_mut()) {
                            (Json::Null, Some(o)) => _ = o.remove(k),
                            (v, _) => t[k] = v.clone(),
                        }
                    }
                }
                kept.push(t);
            }
        }
    }
    if ours["things"].is_array() {
        ours["things"] = Json::Array(kept);
    }
    out
}

/// Puts the clash `i` of the working copy `ours`'s note back as the editor had it: a setting's value, or the thing.
pub fn undo(ours: &mut Json, i: usize) -> Result<()> {
    let c = ours["roundTrip"]["clashes"].get(i).cloned().context("no such clash")?;
    anyhow::ensure!(c["undone"] != true, "that one is undone already");
    match c["kind"].as_str() {
        Some(part @ ("settings" | "atmosphere")) => {
            let k = c["key"].as_str().context("the clash names no setting")?;
            ours[part][k] = c["editor"].clone();
        }
        Some("thing") => {
            let id = c["id"].as_i64().context("the clash names no thing")?;
            if !ours["things"].is_array() {
                ours["things"] = json!([]);
            }
            let list = ours["things"].as_array_mut().context("things")?;
            list.retain(|t| t["id"].as_i64() != Some(id));
            list.push(c["editor"].clone());
            if let Some(r) = ours["roundTrip"]["released"].as_array_mut() {
                r.retain(|x| x.as_i64() != Some(id));
            }
        }
        Some("original") => {
            let key = c["key"].as_str().context("the clash names no object")?;
            if !ours["originals"]["edited"].is_object() {
                ours["originals"]["edited"] = json!({});
            }
            let edited = ours["originals"]["edited"].as_object_mut().context("edited")?;
            match &c["editor"] {
                Json::Null => _ = edited.remove(key),
                e => _ = edited.insert(key.to_string(), e.clone()),
            }
        }
        Some(list @ ("object" | "entrance")) => {
            let id = c["id"].as_i64().context("the clash names nothing")?;
            let key = if list == "object" { "objects" } else { "entrances" };
            if !ours[key].is_array() {
                ours[key] = json!([]);
            }
            let items = ours[key].as_array_mut().context("list")?;
            items.retain(|t| t["id"].as_i64() != Some(id));
            items.push(c["editor"].clone());
        }
        _ => anyhow::bail!("that clash can't be undone"),
    }
    ours["roundTrip"]["clashes"][i]["undone"] = true.into();
    Ok(())
}

/// Opens the module's area `are` and `git` back into area `name`'s working copy `ours`, given its companion (`file`, which may be
/// the workspace's kept copy): merges the toolset's changes in, writes the note on it, and stages the module's ARE and GIT for the
/// next export. `from` names the module, for the note.
pub fn bring_back(
    name: &str,
    ours: &mut Json,
    file: &crate::areafile::AreaFile,
    are: &[u8],
    git: Option<&[u8]>,
    from: &str,
) -> Result<Merged> {
    let base: Json = serde_json::from_slice(&file.area).context("the companion's area isn't JSON")?;
    let exported: Json = serde_json::from_slice(file.exported.as_deref().context("the companion says nothing of its export")?)
        .context("the companion's exported.json isn't JSON")?;
    anyhow::ensure!(exported["format"].as_u64().unwrap_or(0) <= FORMAT, "the companion is from a newer Landscaper: update this one");
    let are_g = mg_gff::Gff::read(are).context("the area's ARE")?;
    let git_g = git.map(mg_gff::Gff::read).transpose().context("the area's GIT")?;
    let theirs = summary(&are_g.root, git_g.as_ref().map(|g| &g.root));
    // (The last export's ground is read, a second or so, only once an object moved.)
    let ground = std::cell::OnceCell::new();
    let m = merge(ours, &base, &exported, &theirs, &|list, x, y| {
        ground.get_or_init(|| exported_ground(name, &exported)).as_ref().and_then(|g| g(list, x, y))
    });
    ours["roundTrip"] = json!({
        "from": from, "at": crate::assignments::now(), "changes": m.changes, "clashes": m.clashes, "released": m.released,
        "toolsetObjects": m.toolset_objects,
    });
    stage(&staged_dir(name), are, git_g, git, &m.raised)?;
    Ok(m)
}

/// Keeps the module's ARE and GIT (`git_g` read, `git` its bytes) in `dir` for the next export, the originals `raised` in the
/// toolset marked with their raise.
fn stage(dir: &Path, are: &[u8], git_g: Option<mg_gff::Gff>, git: Option<&[u8]>, raised: &[(String, f32)]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::atomic::write(&dir.join("area.are"), are)?;
    match git {
        Some(_) if !raised.is_empty() => {
            let mut g = git_g.context("the area's GIT")?;
            mark_raised(&mut g.root, raised);
            crate::atomic::write(&dir.join("area.git"), &g.to_bytes()?)?;
        }
        Some(g) => crate::atomic::write(&dir.join("area.git"), g)?,
        None => {
            let _ = std::fs::remove_file(dir.join("area.git"));
        }
    }
    Ok(())
}

/// Marks the originals `raised` in the toolset with their raise: the next export then knows each one's own height from the raise
/// the editor has now.
pub(crate) fn mark_raised(git: &mut Struct, raised: &[(String, f32)]) {
    for list in LISTS {
        for o in git.list_mut(list).into_iter().flatten() {
            let to = crate::things::orig_mark(o).and_then(|k| raised.iter().find(|(r, _)| *r == k));
            if let Some((_, raise)) = to {
                crate::things::mark_raise(o, *raise);
            }
        }
    }
}

/// Takes the mark off the things `released` to the toolset, in GIT `git`.
pub(crate) fn unmark(git: &mut Struct, released: &[i64]) {
    for list in LISTS {
        for o in git.list_mut(list).into_iter().flatten() {
            if crate::things::mark_of(o).is_some_and(|id| released.contains(&id))
                && let Some(vars) = o.list_mut("VarTable")
            {
                vars.retain(|v| v.string("Name") != Some(MARK.as_bytes()));
            }
        }
    }
}

/// At an export's install: puts the ARE and GIT a merge staged in `dir` for area `name` into the module `work`'s area on that tileset
/// (made from the freshly generated `fresh` when `work` has none), taking the marks off the things the note hands to the toolset.
/// Whether anything was staged.
pub fn apply_staged(dir: &Path, name: &str, work: &Path, fresh: &Path, released: &[i64]) -> Result<bool> {
    let Ok(are) = std::fs::read(dir.join("area.are")) else { return Ok(false) };
    let git = std::fs::read(dir.join("area.git")).ok();
    if !work.exists() || std::fs::metadata(work).map_or(0, |m| m.len()) == 0 {
        std::fs::copy(fresh, work).with_context(|| format!("copying {}", fresh.display()))?;
    }
    let mut m = mg_module::Module::open(work).with_context(|| format!("opening {}", work.display()))?;
    let area = area_on(&m, name)?.context("the module has no area on this area's tileset")?;
    let mut are_g = mg_gff::Gff::read(&are)?;
    are_g.root.set("ResRef", mg_gff::Value::resref(area));
    // (a canvas's piece may be called something else since the export it came back from)
    are_g.root.set("Tileset", mg_gff::Value::resref(mg_core::ResRef::from_str(name)?));
    m.set_gff(mg_resman::ResKey { resref: area, restype: ResType::ARE }, &are_g)?;
    if let Some(g) = git {
        let mut git_g = mg_gff::Gff::read(&g)?;
        unmark(&mut git_g.root, released);
        m.set_gff(mg_resman::ResKey { resref: area, restype: ResType::GIT }, &git_g)?;
    }
    crate::atomic::write(work, &m.to_archive_bytes()?)?;
    Ok(true)
}

/// At an export's install, once the module `work` is as it will be installed: writes area `name`'s companion into it (and the
/// workspace's copy), from its working copy. Nothing when it has none (an export from the command line).
pub fn write_companion(name: &str, work: &Path) -> Result<()> {
    let Ok(area) = crate::atomic::read(&crate::workspace::areas_dir().join(format!("{name}.json"))) else { return Ok(()) };
    if let Some(zip) = put_companion(&area, name, work)? {
        crate::atomic::write(&kept_path(name), &zip)?;
    }
    Ok(())
}

/// The area of module `module` on area `name`'s tileset (the export's own).
pub(crate) fn area_on(m: &mg_module::Module, name: &str) -> Result<Option<mg_core::ResRef>> {
    Ok(m.areas()?.into_iter().find(|a| {
        m.gff(&mg_resman::ResKey { resref: *a, restype: ResType::ARE })
            .and_then(Result::ok)
            .and_then(|g| g.root.resref("Tileset"))
            .is_some_and(|t| t.to_string().eq_ignore_ascii_case(name))
    }))
}

/// Puts the companion of working copy `area` (area `name`'s) into module `work`, beside its area; the companion, or None when
/// the module has no area of it.
pub fn put_companion(area: &[u8], name: &str, work: &Path) -> Result<Option<Vec<u8>>> {
    let mut m = mg_module::Module::open(work).with_context(|| format!("opening {}", work.display()))?;
    let Some(res) = area_on(&m, name)? else { return Ok(None) };
    let are = m.gff(&mg_resman::ResKey { resref: res, restype: ResType::ARE }).context("the area's ARE")??;
    let git = m.gff(&mg_resman::ResKey { resref: res, restype: ResType::GIT }).transpose()?;
    // (The note of the last merge is the builder's, not part of what was exported.)
    let mut v: Json = serde_json::from_slice(area).context("the working copy isn't JSON")?;
    if let Some(o) = v.as_object_mut() {
        o.remove("roundTrip");
    }
    let zip = companion(serde_json::to_vec(&v)?, &are.root, git.as_ref().map(|g| &g.root))?;
    m.set(mg_resman::ResKey { resref: res, restype: RESTYPE }, zip.clone());
    crate::atomic::write(work, &m.to_archive_bytes()?)?;
    Ok(Some(zip))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No export's ground to read a moved object's height against.
    fn unknown(_: &str, _: f32, _: f32) -> Option<(f32, f32)> {
        None
    }

    fn thing(id: i64, x: f64, y: f64) -> Json {
        json!({ "id": id, "kind": "placeable", "blueprint": "plc_chest1", "x": x, "y": y, "bearing": 0.0, "tag": format!("T{id}") })
    }

    fn summary_of(things: &[(i64, f32, f32, &str)], tag: &str) -> Json {
        let t: serde_json::Map<String, Json> = things
            .iter()
            .map(|(id, x, y, rest)| (id.to_string(), json!({ "list": "Placeable List", "x": x, "y": y, "bearing": 0.0, "rest": rest })))
            .collect();
        json!({ "format": 1, "settings": { "tag": tag, "pvp": 0 }, "atmosphere": { "fogClip": 150.0 }, "things": t, "others": 2 })
    }

    #[test]
    fn the_toolsets_changes_come_in_and_a_clash_goes_its_way_with_the_editors_value_kept() {
        let base = json!({ "settings": { "tag": "Old", "pvp": 0 }, "atmosphere": { "fogClip": 150.0 },
            "things": [thing(1, 10.0, 10.0), thing(2, 20.0, 20.0), thing(3, 30.0, 30.0), thing(4, 40.0, 40.0)] });
        let exported = summary_of(&[(1, 10.0, 10.0, "a"), (2, 20.0, 20.0, "b"), (3, 30.0, 30.0, "c"), (4, 40.0, 40.0, "d")], "Old");
        // The toolset: a new tag, thing 1 moved, thing 2 deleted, thing 3 given a script, thing 4 moved.
        let mut theirs = summary_of(&[(1, 12.0, 10.0, "a"), (3, 30.0, 30.0, "c2"), (4, 41.0, 40.0, "d")], "New");
        theirs["others"] = 5.into();
        // The editor since: thing 4 moved too, the fog changed (the toolset left it).
        let mut ours = base.clone();
        ours["things"][3] = thing(4, 44.0, 40.0);
        ours["atmosphere"]["fogClip"] = 90.0.into();
        let m = merge(&mut ours, &base, &exported, &theirs, &unknown);
        assert_eq!(ours["settings"]["tag"], "New");
        assert_eq!(ours["atmosphere"]["fogClip"], 90.0, "the editor's own change stays");
        let ids: Vec<i64> = ours["things"].as_array().unwrap().iter().map(|t| t["id"].as_i64().unwrap()).collect();
        assert_eq!(ids, [1, 4], "deleted and handed-over things leave the editor");
        assert_eq!(ours["things"][0]["x"].as_f64(), Some(12.0));
        assert_eq!(ours["things"][1]["x"].as_f64(), Some(41.0), "the toolset wins the clash");
        assert_eq!(m.released, [3]);
        assert_eq!(m.toolset_objects, 5);
        assert_eq!(m.clashes.len(), 1);
        assert_eq!(m.clashes[0]["editor"]["x"].as_f64(), Some(44.0));
        // Undone: the editor's thing is back.
        ours["roundTrip"] = json!({ "clashes": m.clashes, "released": m.released });
        undo(&mut ours, 0).unwrap();
        let t4 = ours["things"].as_array().unwrap().iter().find(|t| t["id"] == 4).unwrap();
        assert_eq!(t4["x"].as_f64(), Some(44.0));
        assert!(undo(&mut ours, 0).is_err(), "once");
    }

    #[test]
    fn a_setting_changed_on_both_sides_is_a_clash_the_toolset_wins() {
        let base = json!({ "settings": { "tag": "Old", "pvp": 0 }, "atmosphere": {}, "things": [] });
        let exported = summary_of(&[], "Old");
        let theirs = summary_of(&[], "Toolset");
        let mut ours = base.clone();
        ours["settings"]["tag"] = "Editor".into();
        let m = merge(&mut ours, &base, &exported, &theirs, &unknown);
        assert_eq!(ours["settings"]["tag"], "Toolset");
        assert_eq!((m.clashes[0]["key"].as_str(), m.clashes[0]["editor"].as_str()), (Some("tag"), Some("Editor")));
        ours["roundTrip"] = json!({ "clashes": m.clashes });
        undo(&mut ours, 0).unwrap();
        assert_eq!(ours["settings"]["tag"], "Editor");
    }

    /// A creature the export placed (thing `id`), at size `scale`, as its GIT entry.
    fn creature_at(id: i64, scale: f32) -> Struct {
        let mut c = Struct::new(4);
        for (l, v) in [("XPosition", 5.0), ("YPosition", 6.0), ("ZPosition", 0.0), ("XOrientation", 1.0), ("YOrientation", 0.0)] {
            c.set(l, mg_gff::Value::Float(v));
        }
        crate::things::add_var(&mut c, MARK, &json!({ "type": "int", "value": id }));
        if scale != 1.0 {
            c.set("VisTransformList", crate::objects::visual_transform(scale, [0.0; 3]));
        }
        c
    }

    fn summary_with(creatures: Vec<Struct>) -> Json {
        let mut git = Struct::new(0);
        git.set("Creature List", mg_gff::Value::List(creatures));
        summary(&Struct::new(0), Some(&git))
    }

    #[test]
    fn a_size_given_in_the_toolset_comes_back_and_the_thing_stays_the_editors() {
        let small = json!({ "id": 1, "kind": "creature", "blueprint": "nw_goblina", "x": 5.0, "y": 6.0, "bearing": 0.0, "scale": 0.5 });
        let base = json!({ "settings": {}, "atmosphere": {}, "things": [small] });
        let exported = summary_with(vec![creature_at(1, 0.5)]);
        assert_eq!(exported["things"]["1"]["scale"].as_f64(), Some(0.5));
        // Made bigger in the toolset: still the editor's, at the toolset's size.
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &exported, &summary_with(vec![creature_at(1, 1.5)]), &unknown);
        assert_eq!((m.released.len(), m.clashes.len()), (0, 0), "{m:?}");
        assert_eq!(m.changes, ["creature 1 was resized in the toolset"]);
        assert_eq!(ours["things"][0]["scale"].as_f64(), Some(1.5));
        // Back to its own size there: the editor's has none.
        let mut ours = base.clone();
        merge(&mut ours, &base, &exported, &summary_with(vec![creature_at(1, 1.0)]), &unknown);
        assert_eq!(ours["things"][0].get("scale"), None);
        // Resized in the editor too: a clash, the toolset's size used, the editor's kept to put back.
        let mut ours = base.clone();
        ours["things"][0]["scale"] = json!(0.3);
        let m = merge(&mut ours, &base, &exported, &summary_with(vec![creature_at(1, 1.5)]), &unknown);
        assert_eq!(m.clashes.len(), 1, "{m:?}");
        assert_eq!((ours["things"][0]["scale"].as_f64(), m.clashes[0]["editor"]["scale"].as_f64()), (Some(1.5), Some(0.3)));
        // Untouched: nothing comes in.
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &exported, &exported, &unknown);
        assert!(m.changes.is_empty() && m.clashes.is_empty() && m.released.is_empty() && ours == base);
    }

    /// Original `key` of an imported area, at size `scale`, as the export left it in the GIT.
    fn original_at(key: &str, scale: f32) -> Struct {
        let mut c = creature_at(0, scale);
        c.set("VarTable", mg_gff::Value::List(Vec::new()));
        crate::things::add_var(&mut c, crate::things::ORIG, &json!({ "type": "string", "value": key }));
        c
    }

    #[test]
    fn an_original_the_editor_sized_takes_the_toolsets_size_and_one_it_never_sized_is_left_to_the_toolset() {
        let (k1, k2) = ("Creature List:0:goblin", "Creature List:1:orc");
        let base = json!({ "settings": {}, "atmosphere": {}, "things": [],
            "originals": { "removed": [], "moved": {}, "edited": { k1: { "scale": 0.5, "tag": "small" } } } });
        let exported = summary_with(vec![original_at(k1, 0.5), original_at(k2, 1.0)]);
        assert_eq!(exported["originals"][k1], json!({ "x": 5.0, "y": 6.0, "z": 0.0, "scale": 0.5 }));
        let theirs = summary_with(vec![original_at(k1, 2.0), original_at(k2, 3.0)]);
        // Resized in the toolset: the editor's edit takes its size (and keeps the rest); the other is the toolset's alone.
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &exported, &theirs, &unknown);
        assert_eq!(
            (m.changes.as_slice(), m.clashes.len()),
            (["original creature goblin was resized in the toolset".to_string()].as_slice(), 0)
        );
        assert_eq!(ours["originals"]["edited"][k1], json!({ "scale": 2.0, "tag": "small" }));
        assert_eq!(ours["originals"]["edited"].get(k2), None);
        // Resized in the editor too: a clash, the toolset's size used, Keep mine puts the editor's back.
        let mut ours = base.clone();
        ours["originals"]["edited"][k1]["scale"] = json!(0.3);
        let m = merge(&mut ours, &base, &exported, &theirs, &unknown);
        assert_eq!(m.clashes.len(), 1, "{m:?}");
        assert_eq!(ours["originals"]["edited"][k1]["scale"].as_f64(), Some(2.0));
        ours["roundTrip"] = json!({ "clashes": m.clashes });
        undo(&mut ours, 0).unwrap();
        assert_eq!(ours["originals"]["edited"][k1], json!({ "scale": 0.3, "tag": "small" }));
        // Back to its own size in the toolset: written as 1, so the export doesn't size it again.
        let mut ours = base.clone();
        merge(&mut ours, &base, &exported, &summary_with(vec![original_at(k1, 1.0), original_at(k2, 1.0)]), &unknown);
        assert_eq!(ours["originals"]["edited"][k1]["scale"].as_f64(), Some(1.0));
        // Untouched in the toolset: nothing comes in.
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &exported, &exported, &unknown);
        assert!(m.changes.is_empty() && m.clashes.is_empty() && ours == base);
    }

    /// GIT entry `s` (as [`creature_at`] makes one) at (x, z) instead.
    fn at(mut s: Struct, x: f32, z: f32) -> Struct {
        s.set("XPosition", mg_gff::Value::Float(x));
        s.set("ZPosition", mg_gff::Value::Float(z));
        s
    }

    #[test]
    fn a_height_given_in_the_toolset_comes_back_as_the_things_raise() {
        let base = json!({ "settings": {}, "atmosphere": {}, "things": [
            { "id": 1, "kind": "creature", "blueprint": "nw_goblina", "x": 5.0, "y": 6.0, "bearing": 0.0, "raise": 1.5 }] });
        // (on ground at 2 m, which lies at 4 m from x = 10 on, give or take 5 cm)
        let ground = |_: &str, x: f32, _: f32| Some((if x < 10.0 { 2.0 } else { 4.0 }, 0.05));
        let exported = summary_with(vec![at(creature_at(1, 1.0), 5.0, 3.5)]);
        let back =
            |x: f32, z: f32, ours: &mut Json| merge(ours, &base, &exported, &summary_with(vec![at(creature_at(1, 1.0), x, z)]), &ground);
        let raise = |v: &Json| v["things"][0]["raise"].as_f64();
        // Raised, lowered, put on the ground, sunk under it: still the editor's, at that height.
        for (z, want, said) in
            [(5.0, Some(3.0), "raised"), (2.25, Some(0.25), "lowered"), (2.0, None, "lowered"), (1.0, Some(-1.0), "lowered")]
        {
            let mut ours = base.clone();
            let m = back(5.0, z, &mut ours);
            assert_eq!((raise(&ours), m.changes), (want, vec![format!("creature 1 was {said} in the toolset")]), "at {z}");
            assert!(m.clashes.is_empty() && m.released.is_empty());
        }
        // A rewrite's rounding is no raise.
        let mut ours = base.clone();
        let m = back(5.0, 3.504, &mut ours);
        assert!(m.changes.is_empty() && ours == base, "{:?}", m.changes);
        // Moved, and put down on the ground there (the walkmesh's, a little off ours): no raise. Moved at its height, or over it.
        for (z, want) in [(4.03, None), (5.52, Some(1.5)), (7.0, Some(3.0))] {
            let mut ours = base.clone();
            back(12.0, z, &mut ours);
            assert_eq!((ours["things"][0]["x"].as_f64(), raise(&ours)), (Some(12.0), want), "at {z}");
        }
        // Moved over ground that isn't known: its raise stays as it was.
        let mut ours = base.clone();
        merge(&mut ours, &base, &exported, &summary_with(vec![at(creature_at(1, 1.0), 12.0, 9.0)]), &unknown);
        assert_eq!(raise(&ours), Some(1.5));
        // Raised in the editor too: a clash, the toolset's used, Keep mine puts the editor's back.
        let mut ours = base.clone();
        ours["things"][0]["raise"] = json!(0.5);
        let m = back(5.0, 5.0, &mut ours);
        assert_eq!((raise(&ours), m.clashes.len()), (Some(3.0), 1), "{m:?}");
        ours["roundTrip"] = json!({ "clashes": m.clashes });
        undo(&mut ours, 0).unwrap();
        assert_eq!(raise(&ours), Some(0.5));
        // An export from before heights were kept: nothing to compare, nothing comes in.
        let mut old = exported.clone();
        old["things"]["1"].as_object_mut().unwrap().remove("z");
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &old, &summary_with(vec![at(creature_at(1, 1.0), 5.0, 9.0)]), &ground);
        assert!(m.changes.is_empty() && ours == base, "{:?}", m.changes);
    }

    #[test]
    fn an_originals_height_given_in_the_toolset_is_its_raise_and_its_edit_goes_once_it_says_nothing() {
        let key = "Creature List:0:goblin";
        let base = json!({ "settings": {}, "atmosphere": {}, "things": [] });
        let own = original_at(key, 1.0);
        let exported = summary_with(vec![at(own.clone(), 5.0, 2.0)]);
        let raised = summary_with(vec![at(own.clone(), 5.0, 3.25)]);
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &exported, &raised, &unknown);
        assert_eq!(ours["originals"]["edited"], json!({ key: { "raise": 1.25 } }));
        assert_eq!(m.changes, ["original creature goblin was raised in the toolset"]);
        assert_eq!(m.raised, [(key.to_string(), 1.25)]);
        // Put back down there: no raise, and no edit left; the same when the editor had taken the raise off too (a clash).
        let base = ours.clone();
        for mut ours in [base.clone(), json!({ "originals": { "removed": [], "moved": {}, "edited": {} } })] {
            merge(&mut ours, &base, &raised, &exported, &unknown);
            assert_eq!(ours["originals"]["edited"], json!({}));
        }
    }

    #[test]
    fn a_placeable_objects_height_given_in_the_toolset_is_its_lift() {
        let base = json!({ "things": [], "objects": [{ "id": 5, "x": 10.0, "y": 10.0, "z": 2.0, "bearing": 0.0, "model": "plc_a09", "baked": false }] });
        let summary = |x: f32, z: f32| {
            json!({ "format": 1, "settings": {}, "atmosphere": {}, "things": {}, "others": 0,
                "objects": { "5": { "x": x, "y": 10.0, "z": z, "bearing": 0.0 } } })
        };
        let ground = |_: &str, _: f32, _: f32| Some((2.0, 0.05));
        for (x, z, want) in [(10.0, 3.5, (3.5, Some(1.5))), (14.0, 2.02, (2.02, None)), (14.0, 1.0, (1.0, Some(-1.0)))] {
            let mut ours = base.clone();
            merge(&mut ours, &base, &summary(10.0, 2.0), &summary(x, z), &ground);
            let o = &ours["objects"][0];
            let z = o["z"].as_f64().unwrap();
            assert!((z - want.0).abs() < 1e-3 && o["lift"].as_f64() == want.1 && o["x"].as_f64() == Some(f64::from(x)), "{o}");
        }
        let mut ours = base.clone();
        merge(&mut ours, &base, &summary(10.0, 2.0), &summary(10.0, 2.004), &ground);
        assert_eq!(ours, base);
    }

    #[test]
    fn a_summary_from_before_sizes_still_finds_a_thing_unchanged_and_a_resized_one_changed() {
        let t = json!({ "id": 1, "kind": "creature", "blueprint": "nw_goblina", "x": 5.0, "y": 6.0, "bearing": 0.0 });
        let base = json!({ "settings": {}, "atmosphere": {}, "things": [t] });
        let mut old = summary_with(vec![creature_at(1, 1.0)]);
        old["things"]["1"].as_object_mut().unwrap().remove("plain");
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &old, &summary_with(vec![creature_at(1, 1.0)]), &unknown);
        assert!(m.changes.is_empty() && m.released.is_empty(), "{m:?}");
        // (Its look was part of what an older export hashed: a size given in the toolset hands it over, as before.)
        let m = merge(&mut ours, &base, &old, &summary_with(vec![creature_at(1, 0.5)]), &unknown);
        assert_eq!(m.released, [1]);
    }

    #[test]
    fn nothing_changed_is_nothing_merged() {
        let base = json!({ "settings": { "tag": "A", "pvp": 0 }, "atmosphere": { "fogClip": 150.0 }, "things": [thing(1, 1.0, 1.0)] });
        let s = summary_of(&[(1, 1.0, 1.0, "a")], "A");
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &s, &s, &unknown);
        assert_eq!(ours, base);
        assert!(m.changes.is_empty() && m.clashes.is_empty() && m.released.is_empty());
    }

    #[test]
    fn the_summary_reads_the_editors_things_and_ignores_the_hidden_mark_and_field_order() {
        let mut p = Struct::new(9);
        for (l, v) in [("X", 5.0), ("Y", 6.0), ("Z", 1.0), ("Bearing", 0.5)] {
            p.set(l, mg_gff::Value::Float(v));
        }
        crate::things::add_var(&mut p, MARK, &json!({ "type": "int", "value": 7 }));
        p.set("Tag", mg_gff::Value::String(b"CHEST".to_vec()));
        let mut git = Struct::new(0);
        git.set("Placeable List", mg_gff::Value::List(vec![p.clone()]));
        let are = Struct::new(0);
        let a = summary(&are, Some(&git));
        assert_eq!(a["things"]["7"]["x"].as_f64(), Some(5.0));
        assert_eq!(a["others"], 0);
        // The same thing with the team mark added and its fields in another order: the same.
        let mut q = Struct::new(9);
        q.set("Tag", mg_gff::Value::String(b"CHEST".to_vec()));
        for (l, v) in [("Bearing", 0.5), ("Z", 3.0), ("Y", 6.0), ("X", 5.0)] {
            q.set(l, mg_gff::Value::Float(v));
        }
        crate::things::add_var(&mut q, MARK, &json!({ "type": "int", "value": 7 }));
        crate::things::add_var(&mut q, crate::marker::VAR, &json!({ "type": "string", "value": "abc" }));
        git.set("Placeable List", mg_gff::Value::List(vec![q]));
        let b = summary(&are, Some(&git));
        assert_eq!(a["things"]["7"]["rest"], b["things"]["7"]["rest"]);
    }

    #[test]
    fn toolset_only_keeps_what_was_placed_in_the_toolset_and_drops_the_exports_own() {
        let tagged = |tag: &str| {
            let mut o = Struct::new(9);
            o.set("Tag", mg_gff::Value::String(tag.as_bytes().to_vec()));
            o
        };
        let mut thing = tagged("CHEST");
        crate::things::add_var(&mut thing, MARK, &json!({ "type": "int", "value": 7 }));
        let mut door = tagged("ar_ent1");
        crate::things::add_var(&mut door, crate::generator::DOOR_MARK, &json!({ "type": "int", "value": 1 }));
        let mut git = Struct::new(0);
        git.set("Placeable List", mg_gff::Value::List(vec![thing, tagged("ls_p12"), tagged("THEIR_BARREL")]));
        git.set("Door List", mg_gff::Value::List(vec![door, tagged("THEIR_DOOR")]));
        git.set("Creature List", mg_gff::Value::List(vec![tagged("THEIR_CAT")]));
        let out = toolset_only(&git);
        let tags = |l: &str| -> Vec<String> {
            out.list(l).unwrap().iter().map(|o| String::from_utf8_lossy(o.string("Tag").unwrap()).into_owned()).collect()
        };
        assert_eq!(tags("Placeable List"), ["THEIR_BARREL"]);
        assert_eq!(tags("Door List"), ["THEIR_DOOR"]);
        assert_eq!(tags("Creature List"), ["THEIR_CAT"]);
    }

    /// A module file `path` with one area `glade1` on the export's tileset `glade`: its ARE's `tag` and the GIT's placeables.
    fn module(path: &Path, tag: &str, placeables: Vec<Struct>) {
        use mg_gff::{Gff, Value};
        let r = mg_core::ResRef::from_str("glade1").unwrap();
        let mut m = mg_module::Module::new();
        let mut info = Gff::new(*b"IFO ");
        let mut entry = Struct::new(6);
        entry.set("Area_Name", Value::resref(r));
        info.root.set("Mod_Area_list", Value::List(vec![entry]));
        m.set_info(&info).unwrap();
        let mut a = Gff::new(*b"ARE ");
        a.root.set("Tileset", Value::resref(mg_core::ResRef::from_str("glade").unwrap()));
        a.root.set("Tag", Value::String(tag.as_bytes().to_vec()));
        m.set_gff(mg_resman::ResKey { resref: r, restype: ResType::ARE }, &a).unwrap();
        let mut g = Gff::new(*b"GIT ");
        g.root.set("Placeable List", Value::List(placeables));
        m.set_gff(mg_resman::ResKey { resref: r, restype: ResType::GIT }, &g).unwrap();
        std::fs::write(path, m.to_archive_bytes().unwrap()).unwrap();
    }

    /// One of the editor's placeables (`ls_thing` `id`) at (x, y), as the export places it.
    fn placed(id: i64, x: f32, y: f32) -> Struct {
        let mut p = Struct::new(9);
        p.set("Tag", mg_gff::Value::String(format!("T{id}").into_bytes()));
        for (l, v) in [("X", x), ("Y", y), ("Z", 0.0), ("Bearing", 0.0)] {
            p.set(l, mg_gff::Value::Float(v));
        }
        crate::things::add_var(&mut p, MARK, &json!({ "type": "int", "value": id }));
        p
    }

    fn area_files(path: &Path) -> (Vec<u8>, Option<Vec<u8>>) {
        let m = mg_module::Module::open(path).unwrap();
        let r = mg_core::ResRef::from_str("glade1").unwrap();
        let get = |t| m.get(&mg_resman::ResKey { resref: r, restype: t }).map(<[u8]>::to_vec);
        (get(ResType::ARE).unwrap(), get(ResType::GIT))
    }

    #[test]
    fn an_exported_area_comes_back_from_its_module_with_the_toolsets_work_and_goes_out_again_unchanged() {
        let dir = std::env::temp_dir().join(format!("ls-roundtrip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::workspace::with_scratch(&dir, || {
            // The export: two of the editor's placeables, and the working copy beside it.
            let installed = dir.join("glade.mod");
            module(&installed, "Glade", vec![placed(1, 10.0, 10.0), placed(2, 20.0, 20.0)]);
            let area = json!({ "name": "glade", "tiles": 3, "heights": "", "palette": ["grassMedium"],
                "settings": { "tag": "Glade" }, "things": [thing(1, 10.0, 10.0), thing(2, 20.0, 20.0)] });
            let zip = put_companion(&serde_json::to_vec(&area).unwrap(), "glade", &installed).unwrap().expect("a companion");
            assert_eq!(find(&installed, "GLADE1").as_deref(), Some(&zip[..]), "in the module, by the area's resref");
            // The same as a module's source in folders: beside the area's file.
            let src = dir.join("src/areas");
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("glade1.lsarea"), &zip).unwrap();
            std::fs::write(src.join("glade1.are.json"), b"{}").unwrap();
            assert_eq!(find(&dir.join("src"), "glade1").as_deref(), Some(&zip[..]));
            assert_eq!(find(&src.join("glade1.are.json"), "glade1").as_deref(), Some(&zip[..]));

            // The workspace knows its export again by its tileset and tiles, without the module's copy (as the install keeps it).
            let are_of = |p: &Path| mg_gff::Gff::read(&area_files(p).0).unwrap().root;
            assert_eq!(workspace_area(&are_of(&installed), None), None, "not exported from this workspace yet");
            std::fs::create_dir_all(crate::workspace::exports_dir()).unwrap();
            std::fs::write(kept_path("glade"), &zip).unwrap();
            assert_eq!(workspace_area(&are_of(&installed), None).as_deref(), Some("glade"));
            let mut other = are_of(&installed);
            let mut t = Struct::new(1);
            t.set("Tile_ID", mg_gff::Value::Int(3));
            other.set("Tile_List", mg_gff::Value::List(vec![t]));
            assert_eq!(workspace_area(&other, None), None, "other tiles: another area on a tileset of that name");

            // The toolset: a new tag, placeable 1 moved, placeable 2 given a script, a guard placed.
            let mut p2 = placed(2, 20.0, 20.0);
            p2.set("OnUsed", mg_gff::Value::resref(mg_core::ResRef::from_str("tool_used").unwrap()));
            let mut guard = Struct::new(9);
            guard.set("Tag", mg_gff::Value::String(b"guard".to_vec()));
            for (l, v) in [("X", 5.0), ("Y", 5.0)] {
                guard.set(l, mg_gff::Value::Float(v));
            }
            let mut m = mg_module::Module::open(&installed).unwrap();
            let r = mg_core::ResRef::from_str("glade1").unwrap();
            let mut are = m.gff(&mg_resman::ResKey { resref: r, restype: ResType::ARE }).unwrap().unwrap();
            are.root.set("Tag", mg_gff::Value::String(b"Toolset".to_vec()));
            m.set_gff(mg_resman::ResKey { resref: r, restype: ResType::ARE }, &are).unwrap();
            let mut git = m.gff(&mg_resman::ResKey { resref: r, restype: ResType::GIT }).unwrap().unwrap();
            git.root.set("Placeable List", mg_gff::Value::List(vec![placed(1, 15.0, 10.0), p2, guard]));
            m.set_gff(mg_resman::ResKey { resref: r, restype: ResType::GIT }, &git).unwrap();
            std::fs::write(&installed, m.to_archive_bytes().unwrap()).unwrap();
            // The editor since: placeable 1 moved too.
            let mut ours = area.clone();
            ours["things"][0] = thing(1, 11.0, 10.0);

            // Opened from the module: its import source finds the companion; the merge takes the toolset's work.
            let source = crate::import::Source::module(&installed, "glade1").unwrap();
            let file = crate::areafile::AreaFile::read(source.companion.as_deref().expect("found")).unwrap();
            let m = bring_back("glade", &mut ours, &file, &source.are, source.git.as_deref(), &source.label).unwrap();
            assert_eq!(ours["settings"]["tag"], "Toolset");
            assert_eq!(ours["things"].as_array().unwrap().len(), 1, "placeable 2 is the toolset's now");
            assert_eq!(ours["things"][0]["x"].as_f64(), Some(15.0), "the toolset wins the clash");
            assert_eq!(m.clashes.len(), 1);
            assert_eq!(ours["roundTrip"]["clashes"][0]["editor"]["x"].as_f64(), Some(11.0), "the editor's, to undo");
            assert_eq!((m.released.as_slice(), m.toolset_objects), (&[2][..], 1));

            // The next export, into a workspace that hasn't the module: the module's area as it came back, placeable 2 unmarked.
            let (fresh, work) = (dir.join("fresh.mod"), dir.join("work.mod"));
            module(&fresh, "Glade", vec![placed(1, 15.0, 10.0)]);
            assert!(apply_staged(&staged_dir("glade"), "glade", &work, &fresh, &m.released).unwrap());
            let (are, git) = area_files(&work);
            let git = mg_gff::Gff::read(&git.unwrap()).unwrap();
            let p = git.root.list("Placeable List").unwrap();
            assert_eq!(p.len(), 3);
            assert_eq!(p[1].resref("OnUsed").map(|r| r.to_string()).as_deref(), Some("tool_used"));
            assert_eq!(crate::things::mark_of(&p[1]), None, "handed to the toolset");
            assert_eq!(mg_gff::Gff::read(&are).unwrap().root.string("Tag"), Some(&b"Toolset"[..]));
            // What goes out again is what came in: a second trip finds nothing new.
            let mut again = ours.clone();
            let zip = put_companion(&serde_json::to_vec(&ours).unwrap(), "glade", &work).unwrap().unwrap();
            let file = crate::areafile::AreaFile::read(&zip).unwrap();
            let (are, git) = area_files(&work);
            let m = bring_back("glade", &mut again, &file, &are, git.as_deref(), "work.mod").unwrap();
            assert!(m.changes.is_empty() && m.clashes.is_empty() && m.released.is_empty(), "{:?}", m.changes);
        });
        // With no companion, an import is an import.
        let plain = dir.join("plain.mod");
        module(&plain, "Glade", vec![]);
        assert!(crate::import::Source::module(&plain, "glade1").unwrap().companion.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_piece_of_the_builders_own_canvas_is_known_and_nobody_elses() {
        let dir = std::env::temp_dir().join(format!("ls-canvas-piece-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::workspace::with_scratch(&dir, || {
            let installed = dir.join("a.mod");
            module(&installed, "Glade", vec![]);
            let are = mg_gff::Gff::read(&area_files(&installed).0).unwrap().root;
            // No canvas here has a piece `glade`: someone else's, or no canvas's at all.
            assert_eq!((canvas_piece_named("glade"), canvas_piece(&are, None)), (None, None));
            let canvas = |piece: &str| {
                let folder = crate::workspace::canvases_dir().join("rivl");
                std::fs::create_dir_all(&folder).unwrap();
                let header = json!({ "name": "rivl", "tiles": 20, "pieces": [{ "id": 1, "name": piece, "x": 0, "y": 0, "w": 8, "h": 8 }] });
                std::fs::write(folder.join("canvas.json"), header.to_string()).unwrap();
            };
            canvas("glade");
            let said = canvas_piece_named("GLADE").expect("a piece");
            assert!(said.contains("glade, a piece of your canvas rivl"), "{said}");
            // By its name alone it may be a game tileset's: certain only once the canvas's module has the same tiles.
            assert_eq!(canvas_piece(&are, None), None);
            let modules = crate::workspace::nwn_folder("modules").unwrap();
            std::fs::create_dir_all(&modules).unwrap();
            std::fs::copy(&installed, modules.join("rivl.mod")).unwrap();
            assert_eq!(canvas_piece(&are, None), Some(said.clone()));
            let mut other = are.clone();
            let mut t = Struct::new(1);
            t.set("Tile_ID", mg_gff::Value::Int(3));
            other.set("Tile_List", mg_gff::Value::List(vec![t]));
            assert_eq!(canvas_piece(&other, None), None);
            // Renamed on the canvas since: its last export says whose it was.
            canvas("meadow");
            assert_eq!(canvas_piece_named("glade"), None);
            std::fs::create_dir_all(crate::workspace::exports_dir()).unwrap();
            std::fs::write(crate::workspace::exports_dir().join("glade.json"), br#"{"name":"glade","module":"rivl"}"#).unwrap();
            assert_eq!(canvas_piece_named("glade"), Some(said));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_placeable_or_an_entrance_door_the_toolset_moved_stays_where_it_put_it() {
        let object =
            |id: i64, x: f64| json!({ "id": id, "x": x, "y": 10.0, "bearing": 0.0, "model": "plc_a09", "appearance": 8, "baked": false });
        let entrance = json!({ "id": 1, "x": 20.0, "y": 30.0, "dir": 0.0, "width": 4.0, "depth": 4.0, "floor": 2.0 });
        let base = json!({ "objects": [object(5, 10.0), object(6, 20.0)], "entrances": [entrance], "things": [] });
        let pose = |x: f32, b: f32| json!({ "x": x, "y": 10.0, "z": 0.0, "bearing": b });
        let summary = |o5: Json, door: Json| {
            json!({ "format": 1, "settings": {}, "atmosphere": {}, "things": {}, "objects": { "5": o5, "6": pose(20.0, 0.0) },
                "doors": { "1": door }, "others": 0 })
        };
        let exported = summary(pose(10.0, 0.0), json!({ "x": 23.85, "y": 30.0, "z": 2.0, "bearing": 1.5 }));
        // The toolset: placeable 5 moved east and turned, the door moved and turned; the editor had moved placeable 6 only.
        let mut moved = pose(14.0, 0.5);
        moved["pitch"] = json!(0.3);
        let theirs = summary(moved, json!({ "x": 22.0, "y": 31.0, "z": 2.5, "bearing": 0.0 }));
        let mut ours = base.clone();
        ours["objects"][1]["x"] = 25.0.into();
        let m = merge(&mut ours, &base, &exported, &theirs, &unknown);
        assert!(m.clashes.is_empty(), "{:?}", m.clashes);
        assert_eq!(m.changes.len(), 2, "{:?}", m.changes);
        assert_eq!((ours["objects"][0]["x"].as_f64(), ours["objects"][0]["bearing"].as_f64()), (Some(14.0), Some(0.5)));
        assert_eq!((ours["objects"][0]["pitch"].as_f64(), ours["objects"][0].get("roll")), (Some(0.3), None), "tilted there too");
        assert_eq!(ours["objects"][1]["x"].as_f64(), Some(25.0), "the editor's own move stays");
        // The next export places the door where the toolset put it (the object as any: where the working copy has it).
        let e = crate::heightmap::entrances_of(&ours["entrances"]).unwrap();
        assert_eq!(e[0].door(), ([22.0, 31.0, 2.5], 0.0));
        // Moved on both sides: the toolset's, and Keep mine puts the editor's back (the door where the entrance makes it).
        let mut ours = base.clone();
        ours["objects"][0]["x"] = 11.0.into();
        ours["entrances"][0]["width"] = 5.0.into();
        let m = merge(&mut ours, &base, &exported, &theirs, &unknown);
        assert_eq!(m.clashes.len(), 2, "{:?}", m.clashes);
        assert_eq!(ours["objects"][0]["x"].as_f64(), Some(14.0));
        ours["roundTrip"] = json!({ "clashes": m.clashes });
        undo(&mut ours, 0).unwrap();
        undo(&mut ours, 1).unwrap();
        let o5 = ours["objects"].as_array().unwrap().iter().find(|o| o["id"] == 5).unwrap();
        assert_eq!(o5["x"].as_f64(), Some(11.0));
        let e = crate::heightmap::entrances_of(&ours["entrances"]).unwrap();
        assert!(e[0].door.is_none());
    }

    #[test]
    fn a_door_deleted_in_the_toolset_stays_deleted_until_keep_mine_and_its_transition_comes_in() {
        let entrance =
            |id: i64| json!({ "id": id, "x": 20.0, "y": 10.0 * id as f64, "dir": 0.0, "width": 4.0, "depth": 4.0, "floor": 0.0 });
        let base = json!({ "entrances": [entrance(1), entrance(2)], "things": [] });
        let door = |link: &str| json!({ "x": 23.85, "y": 10.0, "z": 0.0, "bearing": 1.5, "link": link });
        let summary = |doors: Json| json!({ "format": 1, "settings": {}, "atmosphere": {}, "things": {}, "objects": {}, "doors": doors, "others": 0 });
        let exported = summary(json!({ "1": door(""), "2": door("") }));
        // The toolset: door 1 deleted, door 2 linked to a waypoint.
        let theirs = summary(json!({ "2": door("wp_far") }));
        let mut ours = base.clone();
        let m = merge(&mut ours, &base, &exported, &theirs, &unknown);
        assert_eq!(ours["entrances"][0]["door"], false, "the entrance stays, without its door");
        assert_eq!(ours["entrances"][1]["link"], "wp_far");
        assert_eq!(m.changes, ["the door of entrance 2 had its transition changed in the toolset"]);
        assert_eq!((m.clashes.len(), &m.clashes[0]["both"]), (1, &json!(false)), "listed with Keep mine");
        let e = crate::heightmap::entrances_of(&ours["entrances"]).unwrap();
        assert!(e[0].no_door && !e[1].no_door);
        // The next trip, the door still deleted: nothing new.
        let again = summary(json!({ "2": door("wp_far") }));
        let mut next = ours.clone();
        assert!(merge(&mut next, &ours, &again, &again, &unknown).clashes.is_empty());
        // Keep mine: the door comes back.
        ours["roundTrip"] = json!({ "clashes": m.clashes });
        undo(&mut ours, 0).unwrap();
        let e = crate::heightmap::entrances_of(&ours["entrances"]).unwrap();
        assert!(e.iter().all(|e| !e.no_door));
    }

    #[test]
    fn the_summary_knows_the_editors_placeables_and_entrance_doors() {
        let mut p = Struct::new(9);
        p.set("Tag", mg_gff::Value::String(b"glade_p5".to_vec()));
        for (l, v) in [("X", 14.0), ("Y", 10.0), ("Bearing", 0.5)] {
            p.set(l, mg_gff::Value::Float(v));
        }
        p.set("VisTransformList", crate::objects::visual_transform(1.0, [0.0, 90.0, 0.0]));
        let mut d = Struct::new(8);
        for (l, v) in [("X", 22.0), ("Y", 31.0), ("Z", 2.5), ("Bearing", 0.0)] {
            d.set(l, mg_gff::Value::Float(v));
        }
        crate::things::add_var(&mut d, crate::generator::DOOR_MARK, &json!({ "type": "int", "value": 1 }));
        let mut git = Struct::new(0);
        // (and one the toolset gave its own tag: known by its mark)
        let mut renamed = Struct::new(9);
        renamed.set("Tag", mg_gff::Value::String(b"ToolChest".to_vec()));
        crate::things::add_var(&mut renamed, crate::objects::OBJECT_MARK, &json!({ "type": "int", "value": 7 }));
        git.set("Placeable List", mg_gff::Value::List(vec![p, renamed]));
        git.set("Door List", mg_gff::Value::List(vec![d]));
        let s = summary(&Struct::new(0), Some(&git));
        assert_eq!((s["objects"]["5"]["x"].as_f64(), s["objects"]["5"]["bearing"].as_f64()), (Some(14.0), Some(0.5)));
        assert!((s["objects"]["5"]["pitch"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-3);
        assert_eq!(s["doors"]["1"]["z"].as_f64(), Some(2.5));
        assert!(s["objects"]["7"].is_object());
        assert_eq!(s["others"], 0);
    }
}
