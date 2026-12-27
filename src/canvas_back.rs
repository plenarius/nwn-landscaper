// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A canvas's piece back from the toolset (docs/DESIGN-canvas-roundtrip.md): the companion each piece's export leaves in the
//! module, and what the toolset changed since merged into the canvas's header, record by record. The ground never comes back.
//!
//! The merge itself is an area's ([`crate::roundtrip::merge`]), run in the piece's metres; only the records it changed are written
//! to the canvas. The module's own area waits in the canvas's folder, `toolset/<piece id>/`, for that piece's next export.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use mg_core::ResType;
use mg_gff::Struct;
use serde_json::{Value as Json, json};

use crate::canvas::{Canvas, Header};
use crate::cut::{CROSSING_IDS, in_piece, on_canvas};
use crate::roundtrip::{Merged, summary, tiles_hash};
use crate::things::LISTS;

/// The part that tells a piece's companion from an area's.
pub const PIECE: &str = "piece.json";
/// `piece.json`'s format.
const FORMAT: u64 = 1;
/// The most either part of a companion may unpack to.
const MAX_PART: u64 = 32 << 20;
/// The folder in a canvas's that holds the areas waiting for the next export.
const STAGED: &str = "toolset";
/// The lists of records a merge changes, with their kind in a note.
const RECORDS: [(&str, &str); 3] = [("things", "thing"), ("objects", "object"), ("entrances", "entrance")];

/// Which piece of which canvas an export is of (`crate::cut::area` writes it into the area's header).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Piece {
    pub canvas: String,
    /// The canvas's `created`: one deleted and another made under its name isn't the same.
    pub created: Json,
    pub id: u64,
    /// Its name at the export.
    pub name: String,
    /// Its rectangle at the export, tiles: x, y, w, h.
    pub rect: [usize; 4],
    /// The canvas's size at the export, tiles.
    pub tiles: [usize; 2],
}

impl Piece {
    /// The piece the exported area `header` is, if it is one.
    pub fn of(header: &Json) -> Option<Piece> {
        let p: Piece = serde_json::from_value(header.get("piece")?.clone()).ok()?;
        crate::canvas::name_ok(&p.canvas).then_some(p)
    }

    fn at(&self) -> Canvas {
        Canvas::at(&crate::workspace::canvases_dir(), &self.canvas)
    }

    /// Where its area as the toolset left it waits for its next export.
    pub fn staged_dir(&self) -> PathBuf {
        staged_dir(&self.at(), self.id)
    }

    /// The things of the staged area that are the toolset's now: those its merge handed over, less those put back since.
    pub fn released(&self) -> Vec<i64> {
        self.at().header().map_or_default(|h| released(&self.at(), &h.json, self.id))
    }

    /// Writes the piece's companion into module `work`, beside its area, and the workspace's copy: `header` is the area as exported.
    pub fn write_companion(&self, header: &Json, work: &Path) -> Result<()> {
        let mut m = mg_module::Module::open(work).with_context(|| format!("opening {}", work.display()))?;
        let Some(res) = crate::roundtrip::area_on(&m, &self.name)? else { return Ok(()) };
        let key = |restype| mg_resman::ResKey { resref: res, restype };
        let are = m.gff(&key(ResType::ARE)).context("the area's ARE")??;
        let git = m.gff(&key(ResType::GIT)).transpose()?.map(|g| g.root);
        let zip = Companion::of(self.clone(), header, &are.root, git.as_ref()).zip()?;
        m.set(key(crate::roundtrip::RESTYPE), zip.clone());
        crate::atomic::write(work, &m.to_archive_bytes()?)?;
        crate::atomic::write(&crate::roundtrip::kept_path(&self.name), &zip)
    }
}

fn staged_dir(c: &Canvas, id: u64) -> PathBuf {
    c.dir.join(STAGED).join(id.to_string())
}

/// Whether piece `id` of canvas `c` came back from the toolset and hasn't been exported since.
pub fn waiting(c: &Canvas, id: u64) -> bool {
    staged_dir(c, id).join("area.are").is_file()
}

/// Copies the areas waiting in canvas folder `from` to `to`, the canvas resized.
pub fn copy_staged(from: &Path, to: &Path) -> Result<()> {
    for piece in std::fs::read_dir(from.join(STAGED)).into_iter().flatten().flatten() {
        let dir = to.join(STAGED).join(piece.file_name());
        std::fs::create_dir_all(&dir)?;
        for f in std::fs::read_dir(piece.path())?.flatten() {
            std::fs::copy(f.path(), dir.join(f.file_name()))?;
        }
    }
    Ok(())
}

/// What of piece `id`'s staged area is the toolset's: as its note on the canvas (`header`) says, else, on a canvas an editor that
/// knows no notes has saved since, as the merge said, less what the canvas has.
fn released(c: &Canvas, header: &Json, id: u64) -> Vec<i64> {
    let staged: Json =
        crate::atomic::read(&staged_dir(c, id).join("back.json")).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    let ids = |v: &Json| v["released"].as_array().into_iter().flatten().filter_map(Json::as_i64).collect::<Vec<_>>();
    if let Some(n) = note_of(header, id).filter(|n| n["at"] == staged["at"]) {
        return ids(n);
    }
    let there = |id: &i64| header["things"].as_array().into_iter().flatten().any(|t| t["id"].as_i64() == Some(*id));
    ids(&staged).into_iter().filter(|id| !there(id)).collect()
}

fn note_of(header: &Json, id: u64) -> Option<&Json> {
    header["roundTrips"].as_array()?.iter().find(|n| n["piece"].as_u64() == Some(id))
}

/// What an export of a piece left in the module, and the canvas's records it was made of.
pub struct Companion {
    pub piece: Piece,
    /// The records as exported, in the piece's metres, with the canvas's ids.
    base: Json,
    /// The export's summary ([`summary`]).
    pub exported: Json,
    /// The crossings' tags, by id: every export makes them again.
    crossings: BTreeMap<String, String>,
    /// The objects placed in the toolset that the export kept, by [`placed_key`].
    placed: HashSet<String>,
}

impl Companion {
    /// The companion of `piece`, exported as `header`, whose export left `are` and `git`.
    fn of(piece: Piece, header: &Json, are: &Struct, git: Option<&Struct>) -> Companion {
        let exported = summary(are, git);
        let list = |k: &str| header[k].as_array().cloned().unwrap_or_default();
        let crossing = |t: &Json| t["id"].as_i64().is_some_and(|id| id >= i64::from(CROSSING_IDS));
        let (crossings, things): (Vec<Json>, Vec<Json>) = list("things").into_iter().partition(crossing);
        // (Not the baked ones, nor the neighbours' on its edge: the module has neither.)
        let objects: Vec<Json> = list("objects")
            .into_iter()
            .filter(|o| o["id"].as_i64().is_some_and(|id| exported["objects"].get(id.to_string()).is_some()))
            .collect();
        let mut base = json!({ "things": things, "objects": objects, "entrances": list("entrances") });
        for k in ["settings", "atmosphere", "originals"] {
            if header[k].is_object() {
                base[k] = header[k].clone();
            }
        }
        let tag = |t: &Json| Some((t["id"].as_i64()?.to_string(), t["tag"].as_str()?.to_string()));
        let mut placed = HashSet::new();
        if let Some(g) = git {
            each_placed(g, |_, k, _| _ = placed.insert(k));
        }
        Companion { piece, base, exported, crossings: crossings.iter().filter_map(tag).collect(), placed }
    }

    fn zip(&self) -> Result<Vec<u8>> {
        let mut placed: Vec<&String> = self.placed.iter().collect();
        placed.sort_unstable();
        let manifest = json!({ "format": FORMAT, "kind": "landscaper-piece", "name": self.piece.name,
            "made_by": format!("NWN Landscaper {}", crate::version::text()) });
        let piece = json!({ "format": FORMAT, "piece": self.piece, "base": self.base, "crossings": self.crossings, "placed": placed });
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        // (no times in it, so the same piece makes the same bytes)
        let how = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        for (name, v) in [("manifest.json", &manifest), (PIECE, &piece), ("exported.json", &self.exported)] {
            z.start_file(name, how)?;
            z.write_all(&serde_json::to_vec(v)?)?;
        }
        Ok(z.finish()?.into_inner())
    }

    /// A piece's companion from its bytes; None when they aren't one's (an area's, say).
    pub fn read(bytes: &[u8]) -> Result<Option<Companion>> {
        let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else { return Ok(None) };
        if z.index_for_name(PIECE).is_none() {
            return Ok(None);
        }
        let mut part = |name: &str| -> Result<Json> {
            let mut data = Vec::new();
            z.by_name(name).with_context(|| format!("the piece's file has no {name}"))?.take(MAX_PART + 1).read_to_end(&mut data)?;
            ensure!(data.len() as u64 <= MAX_PART, "{name} is over {} MB", MAX_PART >> 20);
            serde_json::from_slice(&data).with_context(|| format!("{name} isn't JSON"))
        };
        let (mut p, exported) = (part(PIECE)?, part("exported.json")?);
        ensure!(
            p["format"].as_u64().unwrap_or(0) <= FORMAT && exported["format"].as_u64().unwrap_or(0) <= FORMAT,
            "the piece's file is from a newer Landscaper: update this one"
        );
        let piece = Piece::of(&p).context("the piece's file names no piece")?;
        ensure!(crate::workspace::plain_name(&piece.name), "the piece's file names a piece {:?}", piece.name);
        // (Numbers from a file: no canvas is larger.)
        ensure!(piece.rect.iter().chain(&piece.tiles).all(|v| *v <= crate::canvas::MAX_TILES), "the piece's file has no such canvas");
        Ok(Some(Companion {
            piece,
            base: p["base"].take(),
            exported,
            crossings: serde_json::from_value(p["crossings"].take()).unwrap_or_default(),
            placed: serde_json::from_value(p["placed"].take()).unwrap_or_default(),
        }))
    }
}

/// Whether `bytes` are a piece's companion.
pub fn is_piece(bytes: &[u8]) -> bool {
    zip::ZipArchive::new(std::io::Cursor::new(bytes)).is_ok_and(|z| z.index_for_name(PIECE).is_some())
}

/// An object placed in the toolset, told from the others by what it is and where it stands (its height left out: an export moves
/// it with the ground).
fn placed_key(list: &str, o: &Struct) -> String {
    let ([x, y, _], bearing) = crate::things::position_of(list, o).unwrap_or(([0.0; 3], 0.0));
    format!("{list}:{:.2}:{:.2}:{:.2}:{}", x + 0.0, y + 0.0, bearing + 0.0, crate::roundtrip::rest_hash(o, true))
}

/// Every object of `git` that is the toolset's own, with its list and [`placed_key`].
fn each_placed(git: &Struct, mut f: impl FnMut(&'static str, String, &Struct)) {
    for list in LISTS {
        for o in git.list(list).unwrap_or(&[]) {
            if !crate::roundtrip::editors(list, o) && crate::things::orig_mark(o).is_none() {
                f(list, placed_key(list, o), o);
            }
        }
    }
}

/// The toolset's own objects of two copies of a piece: `git`, coming back, takes those placed in the `installed` module since the
/// export both started from (which had `was`), and loses those taken out there. How many it took.
fn with_installed(git: &mut Struct, installed: &Struct, was: &HashSet<String>) -> usize {
    let (mut mine, mut there) = (HashSet::new(), HashSet::new());
    each_placed(git, |_, k, _| _ = mine.insert(k));
    let mut added: Vec<(&str, Struct)> = Vec::new();
    each_placed(installed, |list, k, o| {
        if !was.contains(&k) && !mine.contains(&k) {
            added.push((list, o.clone()));
        }
        there.insert(k);
    });
    let gone = |list: &str, o: &Struct| {
        let k = placed_key(list, o);
        was.contains(&k) && !there.contains(&k) && !crate::roundtrip::editors(list, o) && crate::things::orig_mark(o).is_none()
    };
    for list in LISTS {
        if let Some(l) = git.list_mut(list) {
            l.retain(|o| !gone(list, o));
        }
    }
    let n = added.len();
    for (list, o) in added {
        match git.list_mut(list) {
            Some(l) => l.push(o),
            None => git.set(list, mg_gff::Value::List(vec![o])),
        }
    }
    n
}

/// Why piece `piece` of the builder's canvas `canvas` can't come in (`why`), and what to do instead (`instead`).
pub fn refusal(piece: &str, canvas: &str, why: &str, instead: &str) -> String {
    format!(
        "this is {piece}, a piece of your canvas {canvas}, and it can't come back into it: {why}. Open {canvas} (File > Open canvas) and make the changes there, or {instead}"
    )
}

/// An import's area seen as a canvas's piece.
pub enum Found {
    /// A piece of this workspace's canvas.
    Ours(Box<Companion>),
    /// A piece of a canvas that isn't in this workspace.
    Elsewhere,
    /// No piece, or none that can be told.
    No,
}

/// Whether the area `are`, whose file has `companion` beside it, is a canvas's piece. An error: one of this workspace's that can't
/// come back, and why.
pub fn find(are: &Struct, git: Option<&Struct>, companion: Option<&[u8]>) -> Result<Found> {
    let tileset = are.resref("Tileset").map_or_default(|t| t.to_string().to_ascii_lowercase());
    let named = || match crate::roundtrip::canvas_piece(are, git) {
        Some(why) => Err(anyhow::anyhow!(why)),
        None => Ok(Found::No),
    };
    // (Without the file, the workspace's copy; a piece's only when the tiles are that export's.)
    let kept = || {
        let name = Some(&tileset).filter(|t| crate::workspace::plain_name(t))?;
        std::fs::read(crate::roundtrip::kept_path(name)).ok()
    };
    let Some(bytes) = companion.map(<[u8]>::to_vec).or_else(kept) else { return named() };
    let c = match Companion::read(&bytes).context("the piece's file beside it")? {
        Some(c) if companion.is_some() || c.exported["tiles"] == tiles_hash(are) => c,
        Some(_) => return named(),
        // An area's: unless a canvas's export left it (a canvas made from that area, before pieces had their own).
        None if !from_canvas(&tileset, &bytes) => return Ok(Found::No),
        None => {
            let Some(why) = crate::roundtrip::canvas_piece_named(&tileset) else { return Ok(Found::Elsewhere) };
            anyhow::bail!(why)
        }
    };
    let header = c.piece.at().header();
    Ok(if header.is_ok_and(|h| h.json["created"] == c.piece.created) { Found::Ours(Box::new(c)) } else { Found::Elsewhere })
}

/// Whether the area's companion `bytes` was left by a canvas's export: it holds crossings, or it is this workspace's last export
/// of `tileset`, a piece.
fn from_canvas(tileset: &str, bytes: &[u8]) -> bool {
    let exported =
        |b: &[u8]| -> Option<Json> { serde_json::from_slice(crate::areafile::AreaFile::read(b).ok()?.exported.as_deref()?).ok() };
    let Some(e) = exported(bytes) else { return false };
    if e["things"].as_object().is_some_and(|t| t.keys().any(|k| k.parse().is_ok_and(|id: i64| id >= i64::from(CROSSING_IDS)))) {
        return true;
    }
    let last = |file: PathBuf| std::fs::read(file).ok();
    crate::workspace::plain_name(tileset)
        && last(crate::workspace::exports_dir().join(format!("{tileset}.json")))
            .and_then(|d| serde_json::from_slice::<Json>(&d).ok())
            .is_some_and(|h| h["origin"]["kind"] == "canvas")
        && last(crate::roundtrip::kept_path(tileset)).and_then(|b| exported(&b)) == Some(e)
}

/// A piece's changes merged into a canvas's header.
#[derive(Debug)]
pub struct Back {
    /// The canvas's header with them, and the note of them.
    pub header: Json,
    /// The piece's name now (the export's, when it is gone).
    pub piece: String,
    pub merged: Merged,
    /// Whether the canvas still has the piece.
    pub there: bool,
}

/// Merges what the toolset changed in the piece of companion `c`, whose area came back as `are` and `git`, into its canvas's header.
/// `from` names the module, for the note. Refused, with why: tiles that aren't the export's, a cut moved since, a second copy.
pub fn merge(header: &Header, c: &Companion, are: &Struct, git: Option<&Struct>, from: &str) -> Result<Back> {
    let (canvas, was) = (&c.piece.canvas, &c.piece);
    let now = crate::cut::pieces(header).into_iter().find(|p| p.id == was.id);
    let name = now.as_ref().map_or(&was.name, |p| &p.name).clone();
    let export = format!("export {canvas} before you work on it in the toolset again");
    let refused = |why: &str| refusal(&name, canvas, why, &export);
    ensure!(c.exported["tiles"] == tiles_hash(are), refused("its tiles were changed in the toolset, and the canvas's ground makes them"));
    let [x, y, w, h] = was.rect;
    if let Some(p) = &now {
        ensure!([p.x, p.y] == [x, y] && p.w >= w && p.h >= h, refused("a cut of it was moved, or the canvas resized, since that export"));
        ensure!(
            !waiting(&was.at(), was.id),
            "{name}, a piece of your canvas {canvas}, came back from the toolset already: export {canvas} first, so that what was placed in \
             that copy is kept, then import this one"
        );
    }
    let corner = [x, y].map(|v| v as f64 * 10.0);
    let old = &header.json;
    let list = |v: &Json, k: &str| v[k].as_array().cloned().unwrap_or_default();
    let id = |v: &Json| v["id"].as_i64();

    // The canvas's records and the piece's settings, as the export would write them.
    let mut ours = json!({});
    for (k, _) in RECORDS {
        if old[k].is_array() {
            ours[k] = list(old, k).iter().map(|v| in_piece(v, corner)).collect();
        }
    }
    if now.is_none() {
        // (Nothing on the canvas says where a piece it no longer has lies: a resize moves every record alike.)
        let mut known = 0;
        let stays = RECORDS.iter().flat_map(|(k, _)| list(&c.base, k).into_iter().map(move |b| (*k, b))).any(|(k, b)| {
            let o = list(&ours, k).into_iter().find(|o| id(o) == id(&b));
            known += usize::from(o.is_some());
            o.is_some_and(|o| o["x"] == b["x"] && o["y"] == b["y"])
        });
        ensure!(
            [header.size.tiles_x, header.size.tiles_y] == was.tiles && (stays || known == 0),
            refused("it is no longer on the canvas, which was resized or changed since that export")
        );
    }
    let own = |k: &str| now.as_ref().map_or(&Json::Null, |p| &p.json[k]);
    for k in ["settings", "atmosphere"] {
        if let Some(v) = now.as_ref().and_then(|p| crate::cut::own_or_canvas(old, p, k)) {
            ours[k] = v;
        }
    }
    if own("originals").is_object() {
        ours["originals"] = own("originals").clone();
    }

    let mut theirs = summary(are, git);
    // (An imported area's own objects count there too: nobody placed those in the toolset.)
    let mut placed = 0;
    if let Some(g) = git {
        each_placed(g, |_, _, _| placed += 1);
    }
    theirs["others"] = placed.into();
    let left = left_there(c, &mut theirs, &ours, now.is_none());
    let before = ours.clone();
    // (The last export's ground is read, a second or so, only once an object moved.)
    let ground = std::cell::OnceCell::new();
    let mut merged = crate::roundtrip::merge(&mut ours, &c.base, &c.exported, &theirs, &|list, x, y| {
        ground.get_or_init(|| crate::roundtrip::exported_ground(&was.name, &c.exported)).as_ref().and_then(|g| g(list, x, y))
    });

    // Back onto the canvas, only what changed: each record it had, as it was, is in `undo`.
    let mut out = old.clone();
    let mut undo = Vec::new();
    for (k, kind) in RECORDS {
        let (was, mut now) = (list(&before, k), list(&ours, k).into_iter().peekable());
        let mut to = Vec::new();
        for (n, (mine, v)) in list(old, k).into_iter().zip(was).enumerate() {
            match now.next_if(|o| id(o) == id(&v)) {
                Some(o) if o == v => to.push(mine),
                Some(o) => {
                    undo.push(json!({ "kind": kind, "id": id(&v), "at": n, "editor": mine }));
                    to.push(moved_back(&mine, &v, o, corner));
                }
                None => undo.push(json!({ "kind": kind, "id": id(&v), "at": n, "editor": mine })),
            }
        }
        if out[k].is_array() {
            out[k] = Json::Array(to);
        }
    }
    if let Some(p) = out["pieces"].as_array_mut().into_iter().flatten().find(|p| p["id"].as_u64() == Some(was.id)) {
        for k in ["settings", "atmosphere"] {
            for (key, v) in ours[k].as_object().into_iter().flatten().filter(|(key, v)| before[k].get(*key) != Some(*v)) {
                undo.push(json!({ "kind": k, "key": key, "editor": p[k].get(key) }));
                if !p[k].is_object() {
                    p[k] = json!({});
                }
                // (None anywhere before: the whole of the module's, as an area takes it.)
                if before[k].is_object() {
                    let read = if key == "name" { "nameText" } else { key };
                    own_change(&mut p[k][key], &c.exported[k][read], &theirs[k][read]);
                } else {
                    p[k][key] = v.clone();
                }
            }
        }
        if ours["originals"] != before["originals"] {
            undo.push(json!({ "kind": "originals", "editor": p["originals"] }));
            p["originals"] = ours["originals"].clone();
        }
    }
    // (Keep mine puts back what the canvas had: its own record, and a setting the piece took from the canvas is the canvas's again.)
    for clash in &mut merged.clashes {
        let same = |u: &&Json| u["kind"] == clash["kind"] && u["id"] == clash["id"] && u["key"] == clash["key"];
        let Some(u) = undo.iter().find(same) else { continue };
        if clash["kind"] == "settings" || clash["kind"] == "atmosphere" {
            clash["own"] = u["editor"].clone();
        } else {
            clash["editor"] = u["editor"].clone();
            clash["at"] = u["at"].clone();
        }
    }
    let note = json!({
        "piece": was.id, "name": name, "from": from, "at": crate::assignments::now(), "changes": merged.changes, "clashes": merged.clashes,
        "released": merged.released, "left": left, "toolsetObjects": merged.toolset_objects, "undo": undo,
    });
    let mut notes = list(&out, "roundTrips");
    notes.retain(|n| n["piece"].as_u64() != Some(was.id));
    notes.push(note);
    out["roundTrips"] = Json::Array(notes);
    Ok(Back { header: out, piece: name, merged, there: now.is_some() })
}

/// What the toolset changed that the canvas can't take, in words; taken out of `theirs`, so the merge doesn't see it. `ours`: the
/// canvas's records; `gone`: the canvas no longer has the piece.
fn left_there(c: &Companion, theirs: &mut Json, ours: &Json, gone: bool) -> Vec<String> {
    let mut left = Vec::new();
    let changed = |part: &str, id: &str, theirs: &Json| {
        let (was, now) = (&c.exported[part][id], &theirs[part][id]);
        let far = |k: &str| (was[k].as_f64().unwrap_or(0.0) - now[k].as_f64().unwrap_or(0.0)).abs() > f64::from(crate::roundtrip::MOVED);
        now.is_null()
            || ["x", "y", "z", "bearing", "scale", "pitch", "roll"].iter().any(|k| far(k))
            || was["plain"] != now["plain"]
            || was["link"] != now["link"]
    };
    let ways: Vec<&str> = c.crossings.iter().filter(|(id, _)| changed("things", id, theirs)).map(|(_, tag)| tag.as_str()).collect();
    if !ways.is_empty() {
        let more = if ways.len() > 3 { format!(" and {} more", ways.len() - 3) } else { String::new() };
        left.push(format!(
            "crossings to the pieces beside it, changed in the toolset ({}{more}): every export makes them again from the cuts",
            ways[..ways.len().min(3)].join(", ")
        ));
    }
    for ((list, kind), part) in RECORDS.iter().zip(["things", "objects", "doors"]) {
        for (id, _) in c.exported[part].as_object().into_iter().flatten().filter(|(id, _)| !c.crossings.contains_key(*id)) {
            let has = |v: &&Json| v["id"].as_i64().map(|v| v.to_string()).as_ref() == Some(id);
            if ours[list].as_array().into_iter().flatten().any(|v| has(&v)) || theirs[part][id].is_null() || !changed(part, id, theirs) {
                continue;
            }
            let was = c.base[list].as_array().into_iter().flatten().find(has);
            let tag = was.and_then(|b| [&b["tag"], &b["name"], &b["model"]].into_iter().find_map(|v| v.as_str().filter(|s| !s.is_empty())));
            let what = was.and_then(|b| b["kind"].as_str()).unwrap_or(kind);
            left.push(format!("{what} {}, changed in the toolset: it was taken off the canvas since the export", tag.unwrap_or(id)));
        }
    }
    if !gone {
        return left;
    }
    if ["settings", "atmosphere", "originals"].iter().any(|k| theirs[k] != c.exported[k]) {
        left.push("the area's own settings, light and imported objects: the canvas no longer has this piece".to_string());
        for k in ["settings", "atmosphere", "originals"] {
            theirs[k] = c.exported[k].clone();
        }
    }
    // (Handed to the toolset, such a thing would leave the canvas for an area that is never exported again.)
    for (id, now) in theirs["things"].as_object_mut().into_iter().flatten() {
        let was = &c.exported["things"][id];
        if now["plain"] != was["plain"] && !c.crossings.contains_key(id) {
            left.push(format!("thing {id}'s tag, scripts or inventory, changed in the toolset: the canvas no longer has this piece"));
            now["plain"] = was["plain"].clone();
        }
    }
    if theirs["others"].as_u64().unwrap_or(0) > 0 {
        left.push("what was placed in the toolset: the canvas no longer has this piece, so it stays in that module".to_string());
        theirs["others"] = 0.into();
    }
    left
}

/// Record `now` of the piece's (merged from `was`) in canvas metres. What the merge left alone is the canvas's `mine`, to the bit.
fn moved_back(mine: &Json, was: &Json, mut now: Json, corner: [f64; 2]) -> Json {
    let to = |now: &Json| on_canvas(&now["x"], &now["y"], corner);
    let [x, y] = to(&now);
    // (The game's numbers are f32: one of the two unmoved comes back a hair off.)
    let same = |k: &str| (now[k].as_f64().unwrap_or(0.0) - was[k].as_f64().unwrap_or(0.0)).abs() <= f64::from(crate::roundtrip::MOVED);
    let (same_x, same_y, same_door) = (same("x"), same("y"), now["door"] == was["door"]);
    now["x"] = if same_x { mine["x"].clone() } else { x.into() };
    now["y"] = if same_y { mine["y"].clone() } else { y.into() };
    if mine["outline"].is_array() {
        now["outline"] = mine["outline"].clone();
    }
    if now["door"].is_object() {
        if same_door {
            now["door"] = mine["door"].clone();
        } else {
            let [x, y] = to(&now["door"]);
            now["door"]["x"] = x.into();
            now["door"]["y"] = y.into();
        }
    }
    now
}

/// Sets `own`, a piece's own setting, where the toolset's `now` differs from the export's `was`: what the toolset left alone still
/// follows the canvas.
fn own_change(own: &mut Json, was: &Json, now: &Json) {
    let (Some(w), Some(n)) = (was.as_object(), now.as_object()) else {
        *own = now.clone();
        return;
    };
    if !own.is_object() {
        *own = json!({});
    }
    for (k, v) in n.iter().filter(|(k, v)| w.get(*k) != Some(*v)) {
        own_change(&mut own[k], w.get(k).unwrap_or(&Json::Null), v);
    }
}

/// Puts what piece `id`'s last merge changed back as the canvas had it: clash `clash` of its note, or with none, everything.
pub fn undo(header: &mut Json, id: u64, clash: Option<usize>) -> Result<()> {
    let k = header["roundTrips"].as_array().and_then(|n| n.iter().position(|n| n["piece"].as_u64() == Some(id))).context("no such note")?;
    let mut note = header["roundTrips"][k].clone();
    if let Some(i) = clash {
        let c = note["clashes"].get(i).cloned().context("no such clash")?;
        ensure!(c["undone"] != true, "that one is undone already");
        put_back(header, id, &c)?;
        if c["kind"] == "thing"
            && let Some(r) = note["released"].as_array_mut()
        {
            r.retain(|x| *x != c["id"]);
        }
        note["clashes"][i]["undone"] = true.into();
    } else {
        ensure!(note["undone"] != true, "that is undone already");
        for u in note["undo"].as_array().into_iter().flatten() {
            put_back(header, id, u)?;
        }
        note["released"] = json!([]);
        note["undone"] = true.into();
        for c in note["clashes"].as_array_mut().into_iter().flatten() {
            c["undone"] = true.into();
        }
    }
    header["roundTrips"][k] = note;
    Ok(())
}

/// One of [`undo`]'s: `u` is a clash, or an entry of the note's `undo`.
fn put_back(header: &mut Json, id: u64, u: &Json) -> Result<()> {
    let kind = u["kind"].as_str().context("nothing to put back")?;
    if let Some((list, _)) = RECORDS.iter().find(|(_, k)| *k == kind) {
        ensure!(u["id"].is_i64() || u["id"].is_u64(), "nothing to put back");
        if !header[list].is_array() {
            header[list] = json!([]);
        }
        let l = header[list].as_array_mut().context("a list")?;
        match l.iter_mut().find(|v| v["id"] == u["id"]) {
            Some(v) => *v = u["editor"].clone(),
            None => l.insert(l.len().min(u["at"].as_u64().unwrap_or(u64::MAX) as usize), u["editor"].clone()),
        }
        return Ok(());
    }
    let piece = header["pieces"].as_array_mut().into_iter().flatten().find(|p| p["id"].as_u64() == Some(id));
    let piece = piece.context("the canvas no longer has that piece")?.as_object_mut().context("a piece")?;
    let set = |o: &mut serde_json::Map<String, Json>, key: &str, v: &Json| {
        if v.is_null() {
            o.remove(key);
        } else {
            o.insert(key.to_string(), v.clone());
        }
    };
    match (kind, u["key"].as_str()) {
        ("originals", _) => set(piece, "originals", &u["editor"]),
        ("original", Some(key)) => {
            let edited = &mut piece.entry("originals").or_insert(json!({ "removed": [], "moved": {} }))["edited"];
            if !edited.is_object() {
                *edited = json!({});
            }
            set(edited.as_object_mut().context("edited")?, key, &u["editor"]);
        }
        ("settings" | "atmosphere", Some(key)) => {
            // (a clash's `editor` is the value shown; `own` the piece's own, none when it had the canvas's)
            let own = u.get("own").unwrap_or(&u["editor"]);
            let part = piece.entry(kind).or_insert(json!({}));
            set(part.as_object_mut().context("settings")?, key, own);
            if part.as_object().is_some_and(serde_json::Map::is_empty) {
                piece.remove(kind);
            }
        }
        _ => anyhow::bail!("that can't be put back"),
    }
    Ok(())
}

/// Keeps the area `are` and `git` as it came back, for the next export of the piece, in a folder of its own beside where it goes;
/// [`Staged::keep`] puts it there once the canvas is saved. Without that it goes again.
pub fn stage(c: &Companion, are: &[u8], git: Option<&Struct>, back: &mut Back) -> Result<Staged> {
    let to = c.piece.staged_dir();
    let tmp = to.with_file_name(format!(".{}-{}", c.piece.id, crate::pid()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let staged = Staged { tmp, to, there: back.there };
    if !back.there {
        return Ok(staged);
    }
    crate::atomic::write(&staged.tmp.join("area.are"), are)?;
    let id = c.piece.id;
    let note = back.header["roundTrips"].as_array_mut().into_iter().flatten().find(|n| n["piece"].as_u64() == Some(id));
    let note = note.context("the note")?;
    if let Some(g) = git {
        let mut g = g.clone();
        crate::roundtrip::mark_raised(&mut g, &back.merged.raised);
        // Someone else's copy of the piece may have come back and been exported since this one's export.
        let installed = crate::workspace::nwn_folder("modules")
            .and_then(|d| mg_module::Module::open(&d.join(format!("{}.mod", c.piece.canvas))).ok())
            .and_then(|m| crate::roundtrip::git_on(&m, &back.piece));
        let kept = installed.map_or(0, |i| with_installed(&mut g, &i, &c.placed));
        if kept > 0 {
            note["toolsetObjects"] = (note["toolsetObjects"].as_u64().unwrap_or(0) + kept as u64).into();
        }
        let mut gff = mg_gff::Gff::new(*b"GIT ");
        gff.root = g;
        crate::atomic::write(&staged.tmp.join("area.git"), &gff.to_bytes()?)?;
    }
    let about = json!({ "at": note["at"], "released": note["released"] });
    crate::atomic::write(&staged.tmp.join("back.json"), &serde_json::to_vec(&about)?)?;
    Ok(staged)
}

/// See [`stage`].
pub struct Staged {
    tmp: PathBuf,
    to: PathBuf,
    there: bool,
}

impl Staged {
    pub fn keep(self) -> Result<()> {
        if self.there {
            let _ = std::fs::remove_dir_all(&self.to);
            std::fs::rename(&self.tmp, &self.to).context("keeping the area for the next export")?;
        }
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

/// The objects placed in the toolset that the next export of canvas `c` keeps: each piece's GIT holding them alone, its name and
/// its corner in canvas metres.
pub fn toolset_objects(c: &Canvas) -> Result<Vec<(String, [f64; 2], Struct)>> {
    let header = c.header()?;
    let module = crate::workspace::nwn_folder("modules").and_then(|d| mg_module::Module::open(&d.join(format!("{}.mod", c.name))).ok());
    let git = |p: &crate::cut::Piece| {
        if !waiting(c, p.id) {
            return crate::roundtrip::git_on(module.as_ref()?, &p.name);
        }
        let g = std::fs::read(staged_dir(c, p.id).join("area.git")).ok()?;
        let mut g = mg_gff::Gff::read(&g).ok()?.root;
        crate::roundtrip::unmark(&mut g, &released(c, &header.json, p.id));
        Some(g)
    };
    Ok(crate::cut::pieces(&header)
        .iter()
        .filter_map(|p| {
            let mut g = crate::roundtrip::toolset_only(&git(p)?);
            for list in LISTS {
                if let Some(l) = g.list_mut(list) {
                    l.retain(|o| crate::things::orig_mark(o).is_none());
                }
            }
            Some((p.name.clone(), p.corner(), g))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::things::add_var;
    use mg_gff::Value;

    /// A canvas `rivl` of two pieces side by side, 3 by 3 tiles each: the second, `vale`, has every kind of record on it.
    fn canvas() -> Json {
        let thing = |id: i64, x: f64| json!({ "id": id, "kind": "placeable", "x": x, "y": 10.1, "bearing": 0.0, "tag": format!("T{id}") });
        let object = |id: i64, x: f64| json!({ "id": id, "model": "plc_a09", "x": x, "y": 20.0, "z": 0.0, "bearing": 0.0 });
        json!({
            "name": "rivl", "tiles": 6, "tilesY": 3, "ground": 0.0, "palette": ["grassMedium"], "created": "rivl-1", "pieceNextId": 3,
            "pieces": [{ "id": 1, "name": "ford", "x": 0, "y": 0, "w": 3, "h": 3 },
                { "id": 2, "name": "vale", "x": 3, "y": 0, "w": 3, "h": 3, "settings": { "tag": "VALE" },
                  "originals": { "removed": [], "moved": {}, "edited": { "Placeable List:0:urn": { "raise": 0.5 } } } }],
            "settings": { "tag": "RIVL", "pvp": 0, "scripts": { "OnEnter": "rivl_enter", "OnExit": "rivl_exit" } },
            "things": [thing(1, 5.0), thing(2, 35.3), thing(3, 45.0), thing(4, 50.0)],
            "objects": [object(1, 6.0), object(2, 40.0)],
            "entrances": [{ "id": 1, "x": 52.0, "y": 25.0, "dir": 0.0, "width": 4.0, "depth": 4.0, "floor": 0.0 }],
        })
    }

    fn placed(x: f64, y: f64, marks: &[(&str, Json)]) -> Struct {
        let mut s = Struct::new(9);
        for (l, v) in [("X", x as f32), ("Y", y as f32), ("Z", 0.0), ("Bearing", 0.0)] {
            s.set(l, Value::Float(v));
        }
        for (name, v) in marks {
            add_var(&mut s, name, &json!({ "type": if v.is_string() { "string" } else { "int" }, "value": v }));
        }
        s
    }

    /// What an export of the canvas's `vale` leaves: its area's header, ARE and GIT (with a crossing, an original and one object
    /// placed in the toolset before).
    fn exported(canvas: &Json) -> (Json, Struct, Struct) {
        let header = Header::parse("rivl", canvas.clone(), "v".into()).unwrap();
        let p = crate::cut::pieces(&header).into_iter().find(|p| p.id == 2).unwrap();
        let mine = |k: &str| -> Vec<Json> {
            canvas[k].as_array().unwrap().iter().filter(|v| v["x"].as_f64().unwrap() >= 30.0).map(|v| in_piece(v, p.corner())).collect()
        };
        let mut things = mine("things");
        let crossing = i64::from(CROSSING_IDS) + 5;
        things.push(json!({ "id": crossing, "kind": "placeable", "x": 1.0, "y": 15.0, "bearing": 0.0, "tag": "rivl_x48_24e" }));
        let a = json!({
            "name": p.name, "things": things, "objects": mine("objects"), "entrances": mine("entrances"),
            "settings": crate::cut::own_or_canvas(canvas, &p, "settings"), "originals": p.json["originals"],
            "piece": { "canvas": "rivl", "created": "rivl-1", "id": 2, "name": p.name, "rect": [p.x, p.y, p.w, p.h], "tiles": [6, 3] },
        });
        let at = |v: &Json, mark: &str| placed(v["x"].as_f64().unwrap(), v["y"].as_f64().unwrap(), &[(mark, v["id"].clone())]);
        let mut list: Vec<Struct> = things.iter().map(|t| at(t, "ls_thing")).collect();
        list.extend(mine("objects").iter().map(|o| at(o, "ls_object")));
        list.push(placed(8.0, 8.0, &[("ls_orig", "Placeable List:0:urn".into())]));
        list.push(placed(3.0, 3.0, &[]));
        let mut git = Struct::new(0);
        git.set("Placeable List", Value::List(list));
        git.set("Door List", Value::List(mine("entrances").iter().map(|e| at(e, "ls_entrance")).collect()));
        let mut are = Struct::new(0);
        are.set("Tileset", Value::resref(mg_core::ResRef::from_str("vale").unwrap()));
        crate::settings::apply(&mut are, &mut git, &a["settings"]).unwrap();
        (a, are, git)
    }

    fn companion(canvas: &Json) -> (Companion, Struct, Struct) {
        let (a, are, git) = exported(canvas);
        let c = Companion::of(Piece::of(&a).unwrap(), &a, &are, Some(&git));
        (Companion::read(&c.zip().unwrap()).unwrap().unwrap(), are, git)
    }

    /// The entry of `git` with `mark` at `id`.
    fn entry<'a>(git: &'a mut Struct, list: &str, mark: &str, id: i64) -> &'a mut Struct {
        let is = |o: &Struct| {
            o.list("VarTable")
                .is_some_and(|v| v.iter().any(|v| v.string("Name") == Some(mark.as_bytes()) && v.integer("Value") == Some(id)))
        };
        git.list_mut(list).unwrap().iter_mut().find(|o| is(o)).unwrap()
    }

    fn back(canvas: &Json, c: &Companion, are: &Struct, git: &Struct) -> Result<Back> {
        merge(&Header::parse("rivl", canvas.clone(), "v".into()).unwrap(), c, are, Some(git), "rivl.mod:vale")
    }

    fn scratch<T>(tag: &str, f: impl FnOnce() -> T) -> T {
        let dir = std::env::temp_dir().join(format!("ls-canvas-back-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = crate::workspace::with_scratch(&dir, f);
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    fn by_id<'a>(h: &'a Json, list: &str, id: i64) -> Option<&'a Json> {
        h[list].as_array().unwrap().iter().find(|v| v["id"] == id)
    }

    /// `h` without its notes, to compare with the canvas before.
    fn bare(h: &Json) -> Json {
        let mut h = h.clone();
        h.as_object_mut().unwrap().remove("roundTrips");
        h
    }

    #[test]
    fn a_piece_nobody_touched_changes_nothing_on_the_canvas() {
        scratch("same", || {
            let canvas = canvas();
            let (c, are, git) = companion(&canvas);
            let b = back(&canvas, &c, &are, &git).unwrap();
            assert_eq!(bare(&b.header), canvas);
            assert!(b.merged.changes.is_empty() && b.merged.clashes.is_empty(), "{:?}", b.merged);
            assert_eq!(b.header["roundTrips"][0]["left"], json!([]));
            assert_eq!(b.merged.toolset_objects, 1);
        });
    }

    #[test]
    fn what_the_toolset_changed_lands_on_the_canvas_and_all_of_it_can_be_put_back() {
        scratch("changes", || {
            let canvas = canvas();
            let (c, mut are, mut git) = companion(&canvas);
            entry(&mut git, "Placeable List", "ls_thing", 2).set("X", Value::Float(7.5));
            let t3 = entry(&mut git, "Placeable List", "ls_thing", 3);
            t3.set("Z", Value::Float(0.75));
            t3.set("VisTransformList", crate::objects::visual_transform(2.0, [0.0; 3]));
            entry(&mut git, "Placeable List", "ls_thing", 4).set("OnUsed", Value::resref(mg_core::ResRef::from_str("pull").unwrap()));
            entry(&mut git, "Placeable List", "ls_object", 2).set("Y", Value::Float(22.0));
            entry(&mut git, "Door List", "ls_entrance", 1).set("X", Value::Float(21.0));
            let urn = git.list_mut("Placeable List").unwrap().iter_mut().find(|o| crate::things::orig_mark(o).is_some()).unwrap();
            urn.set("Z", Value::Float(0.25));
            are.set("OnExit", Value::resref(mg_core::ResRef::from_str("vale_exit").unwrap()));
            are.set("Name", Value::LocString(mg_core::LocString::from_text(mg_core::Language::ENGLISH, mg_core::Gender::Male, "The Vale")));
            let b = back(&canvas, &c, &are, &git).unwrap();
            let h = &b.header;
            assert!(b.merged.clashes.is_empty(), "{:?}", b.merged.clashes);
            let t2 = by_id(h, "things", 2).unwrap();
            assert_eq!((t2["x"].as_f64(), t2["y"].as_f64()), (Some(37.5), Some(10.1)), "its y is the canvas's to the bit");
            let t3 = by_id(h, "things", 3).unwrap();
            assert_eq!((t3["raise"].as_f64(), t3["scale"].as_f64(), t3["x"].as_f64()), (Some(0.75), Some(2.0), Some(45.0)));
            assert!(by_id(h, "things", 4).is_none(), "with a script of the toolset's it is the toolset's");
            assert_eq!(h["roundTrips"][0]["released"], json!([4]));
            assert_eq!(by_id(h, "objects", 2).unwrap()["y"].as_f64(), Some(22.0));
            assert_eq!(by_id(h, "entrances", 1).unwrap()["door"]["x"].as_f64(), Some(51.0));
            let p = &h["pieces"][1];
            assert_eq!(p["originals"]["edited"]["Placeable List:0:urn"]["raise"].as_f64(), Some(0.75));
            // Only what the toolset changed is the piece's own: OnEnter still follows the canvas.
            assert_eq!(p["settings"], json!({ "tag": "VALE", "name": "The Vale", "scripts": { "OnExit": "vale_exit" } }));
            // The rest of the canvas, the other piece's records with it, is as it was.
            for k in ["settings", "tiles", "palette", "ground"] {
                assert_eq!(h[k], canvas[k]);
            }
            assert_eq!(h["pieces"][0], canvas["pieces"][0]);
            assert_eq!((by_id(h, "things", 1), by_id(h, "objects", 1)), (by_id(&canvas, "things", 1), by_id(&canvas, "objects", 1)));
            let mut h = b.header.clone();
            undo(&mut h, 2, None).unwrap();
            assert_eq!(bare(&h), canvas);
            assert_eq!(h["roundTrips"][0]["released"], json!([]));
            assert!(undo(&mut h, 2, None).is_err(), "once");
        });
    }

    #[test]
    fn a_clash_goes_the_toolsets_way_and_keep_mine_puts_the_canvases_back() {
        scratch("clash", || {
            let was = canvas();
            let (c, mut are, mut git) = companion(&was);
            let mut canvas = was.clone();
            canvas["things"][1]["x"] = 36.0.into();
            canvas["things"][2]["y"] = 12.0.into();
            canvas["settings"]["pvp"] = 2.into();
            canvas["pieces"][1]["name"] = "dell".into();
            entry(&mut git, "Placeable List", "ls_thing", 2).set("X", Value::Float(9.0));
            git.list_mut("Placeable List").unwrap().retain(|o| crate::things::mark_of(o) != Some(3));
            are.set("PlayerVsPlayer", Value::Byte(3));
            let b = back(&canvas, &c, &are, &git).unwrap();
            assert_eq!((b.piece.as_str(), b.merged.clashes.len()), ("dell", 3), "{:?}", b.merged.clashes);
            assert_eq!(by_id(&b.header, "things", 2).unwrap()["x"].as_f64(), Some(39.0));
            assert!(by_id(&b.header, "things", 3).is_none());
            assert_eq!(b.header["pieces"][1]["settings"]["pvp"], 3);
            let mut h = b.header;
            for i in 0..3 {
                undo(&mut h, 2, Some(i)).unwrap();
            }
            assert_eq!(bare(&h), canvas, "each in its place, and the piece's pvp the canvas's again");
        });
    }

    #[test]
    fn what_cannot_come_back_is_refused_or_said() {
        scratch("refused", || {
            let canvas = canvas();
            let (c, are, mut git) = companion(&canvas);
            let refused = |canvas: &Json, are: &Struct| back(canvas, &c, are, &git).unwrap_err().to_string();
            // The ground is the canvas's.
            let mut other = are.clone();
            let mut t = Struct::new(1);
            t.set("Tile_ID", Value::Int(3));
            other.set("Tile_List", Value::List(vec![t]));
            let why = refused(&canvas, &other);
            assert!(why.starts_with("this is vale, a piece of your canvas rivl") && why.contains("tiles were changed"), "{why}");
            // A cut moved since.
            let mut moved = canvas.clone();
            moved["pieces"][1]["y"] = 1.into();
            moved["tilesY"] = 4.into();
            assert!(refused(&moved, &are).contains("a cut of it was moved"));
            // A second copy while the first waits for the export.
            let staged = c.piece.staged_dir();
            std::fs::create_dir_all(&staged).unwrap();
            std::fs::write(staged.join("area.are"), b"x").unwrap();
            assert!(refused(&canvas, &are).contains("export rivl first"));
            std::fs::remove_dir_all(&staged).unwrap();
            // A crossing the toolset moved, and a thing the canvas no longer has: said, not lost in silence.
            let mut fewer = canvas.clone();
            fewer["things"].as_array_mut().unwrap().retain(|t| t["id"] != 2);
            for id in [i64::from(CROSSING_IDS) + 5, 2] {
                entry(&mut git, "Placeable List", "ls_thing", id).set("Y", Value::Float(18.0));
            }
            let b = back(&fewer, &c, &are, &git).unwrap();
            let left = b.header["roundTrips"][0]["left"].to_string();
            assert!(left.contains("rivl_x48_24e") && left.contains("T2"), "{left}");
            assert_eq!(bare(&b.header), fewer);
        });
    }

    #[test]
    fn a_piece_taken_off_the_canvas_still_brings_what_stands_in_it() {
        scratch("gone", || {
            let was = canvas();
            let (c, mut are, mut git) = companion(&was);
            let mut canvas = was.clone();
            canvas["pieces"].as_array_mut().unwrap().remove(1);
            entry(&mut git, "Placeable List", "ls_thing", 2).set("X", Value::Float(9.0));
            entry(&mut git, "Placeable List", "ls_thing", 4).set("OnUsed", Value::resref(mg_core::ResRef::from_str("pull").unwrap()));
            are.set("PlayerVsPlayer", Value::Byte(3));
            let b = back(&canvas, &c, &are, &git).unwrap();
            assert!(!b.there);
            assert_eq!(by_id(&b.header, "things", 2).unwrap()["x"].as_f64(), Some(39.0));
            assert!(by_id(&b.header, "things", 4).is_some(), "no export would keep it for the toolset");
            assert_eq!(b.header["roundTrips"][0]["left"].as_array().unwrap().len(), 3, "{}", b.header["roundTrips"][0]["left"]);
            // Resized since: nothing says where the piece was.
            canvas["tiles"] = 8.into();
            assert!(back(&canvas, &c, &are, &git).unwrap_err().to_string().contains("no longer on the canvas"));
        });
    }

    #[test]
    fn an_older_copy_keeps_what_another_builder_placed_since() {
        let git = |xs: &[f64]| {
            let mut g = Struct::new(0);
            g.set("Placeable List", Value::List(xs.iter().map(|x| placed(*x, 5.0, &[])).collect()));
            g
        };
        let mut was = HashSet::new();
        each_placed(&git(&[1.0, 2.0]), |_, k, _| _ = was.insert(k));
        // Coming back: 1 and 2 of the export, 3 placed. Installed since: 1 taken out, 4 placed.
        let mut mine = git(&[1.0, 2.0, 3.0]);
        assert_eq!(with_installed(&mut mine, &git(&[2.0, 4.0]), &was), 1);
        let xs: Vec<f32> = mine.list("Placeable List").unwrap().iter().filter_map(|o| o.float("X")).collect();
        assert_eq!(xs, [2.0, 3.0, 4.0]);
    }

    #[test]
    fn a_canvas_that_is_not_here_is_never_taken_for_ours() {
        scratch("elsewhere", || {
            let canvas = canvas();
            let (c, are, git) = companion(&canvas);
            let zip = c.zip().unwrap();
            let seen = || find(&are, Some(&git), Some(&zip)).unwrap();
            assert!(matches!(seen(), Found::Elsewhere));
            let here = c.piece.at();
            std::fs::create_dir_all(here.dir.join("blocks")).unwrap();
            // One of the same name, made again.
            let mut again = canvas.clone();
            again["created"] = "rivl-2".into();
            std::fs::write(here.dir.join("canvas.json"), again.to_string()).unwrap();
            assert!(matches!(seen(), Found::Elsewhere));
            std::fs::write(here.dir.join("canvas.json"), canvas.to_string()).unwrap();
            assert!(matches!(seen(), Found::Ours(_)));
        });
    }
}
