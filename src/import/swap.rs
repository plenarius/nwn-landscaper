// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Swapping one tile of an import for another tile of its tileset that fits the same place: the same terrain and height at each
//! corner and the same crossers on each edge, turned as needed ([`fits`]). The swap ([`swap`]) imports the tile again with its
//! neighbours round it and rewrites only that tile's files (its picture, its part of the area's picture, its objects and ground
//! patches, its cliff texture, its part of the pick map, its record in `keep.json`); the editor applies the heights, objects and
//! water it answers. Tiles of a group of more than one tile are left out: their model draws the others' ground.
//!
//! `keep.json`'s fingerprints are of the area as the editor saves it, so they are brought up to date in two steps: the swap notes
//! which of the tile and its 8 neighbours still match the area as saved before it, and once the editor has saved the swap,
//! [`refresh_keep`] gives those the fingerprints of the area as saved now. An export then still places them as the game's tiles.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use base64::Engine as _;
use mg_rules::GameData;

use super::{Imported, PICK, import};
use crate::heightmap::Heightmap;
use crate::paint;

/// The tiles swapped from the kept original: `{ "<index>": choice }`.
const SWAPS: &str = "swaps.json";
/// What a swap leaves for [`refresh_keep`]: the tile and those round it whose fingerprints matched before it.
const PENDING: &str = "swap-pending.json";
/// Samples a tile side.
const PER: usize = 16;

/// A tile as placed: the tileset's tile, its quarter turns anticlockwise and its height in the tileset's steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Choice {
    pub id: u32,
    pub orientation: u8,
    pub height: i32,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Pending {
    tile: usize,
    matched: Vec<usize>,
}

/// The game an import's tileset is read from: the haks it was imported with, else the module's too.
pub fn game_for(dir: &Path) -> Result<nwn_bake::game::Game> {
    let haks: Vec<String> = std::fs::read(dir.join("haks.json")).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    let mut game = crate::models::open_game(nwn_bake::game::Haks::List(haks.clone()), nwn_bake::game::Tlk::None)?;
    let are = read_are(dir)?;
    let tileset = are.root.resref("Tileset").map_or_default(|t| t.to_string());
    let have = |g: &GameData| mg_resman::ResKey::parse(&tileset, mg_core::ResType::SET).is_some_and(|k| g.resman.contains(&k));
    if !have(&game) {
        let more: Vec<String> =
            super::source::default_haks().into_iter().filter(|h| !haks.iter().any(|s| s.eq_ignore_ascii_case(h))).collect();
        if !more.is_empty() {
            game.add_haks(&more)?;
        }
    }
    Ok(game)
}

fn swaps_of(dir: &Path) -> BTreeMap<usize, Choice> {
    std::fs::read(dir.join(SWAPS)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

fn original_are(dir: &Path) -> Result<mg_gff::Gff> {
    let data = std::fs::read(dir.join("area.are")).context("this import kept no original area: import it again to swap its tiles")?;
    Ok(mg_gff::Gff::read(&data)?)
}

/// The kept original with the tiles swapped since.
fn read_are(dir: &Path) -> Result<mg_gff::Gff> {
    let mut are = original_are(dir)?;
    for (i, c) in swaps_of(dir) {
        set_choice(&mut are.root, i, c);
    }
    Ok(are)
}

fn choice_at(root: &mg_gff::Struct, i: usize) -> Option<Choice> {
    let t = root.list("Tile_List")?.get(i)?;
    Some(Choice {
        id: u32::try_from(t.integer("Tile_ID")?).ok()?,
        orientation: t.integer("Tile_Orientation").unwrap_or(0).rem_euclid(4) as u8,
        height: t.integer("Tile_Height").unwrap_or(0) as i32,
    })
}

fn set_choice(root: &mut mg_gff::Struct, i: usize, c: Choice) {
    if let Some(t) = root.list_mut("Tile_List").and_then(|l| l.get_mut(i)) {
        t.set("Tile_ID", mg_gff::Value::Int(c.id as i32));
        t.set("Tile_Orientation", mg_gff::Value::Int(i32::from(c.orientation)));
        t.set("Tile_Height", mg_gff::Value::Int(c.height));
    }
}

fn size_of(root: &mg_gff::Struct) -> (usize, usize) {
    (root.integer("Width").unwrap_or(0).max(0) as usize, root.integer("Height").unwrap_or(0).max(0) as usize)
}

/// Corner places in `mg_set::CORNERS` order and edge places in `EDGES` order, as (x, y) about the tile's middle.
const CORNER_AT: [(i32, i32); 4] = [(-1, 1), (1, 1), (-1, -1), (1, -1)];
const EDGE_AT: [(i32, i32); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];

/// (x, y) turned `r` quarter turns anticlockwise.
fn turned((x, y): (i32, i32), r: u8) -> (i32, i32) {
    (0..r).fold((x, y), |(x, y), _| (-y, x))
}

/// What tile `s` turned `r` shows at each corner place (terrain, height step) and on each edge place (crosser), in the area.
fn sides(s: &mg_set::Tile, r: u8) -> ([(String, i32); 4], [String; 4]) {
    let at = |places: &[(i32, i32); 4], k: usize| places.iter().position(|&p| turned(p, r) == places[k]).unwrap_or(k);
    (
        std::array::from_fn(|k| {
            let (t, h) = &s.corners[at(&CORNER_AT, k)];
            (t.to_ascii_lowercase(), *h)
        }),
        std::array::from_fn(|k| s.edges[at(&EDGE_AT, k)].to_ascii_lowercase()),
    )
}

/// The tiles of groups of more than one tile.
fn grouped(ts: &mg_set::Tileset) -> HashSet<u32> {
    ts.groups.iter().filter(|g| g.rows * g.columns > 1).flat_map(|g| g.tiles.iter().flatten().copied()).collect()
}

/// The tiles that fit where `now` stands, in the tileset's order, `now` among them: each turned the way `now` is when that
/// fits, else the first way that does, and raised or lowered so its corners stand where `now`'s do. Empty when `now` is part of
/// a group of more than one tile, or no tile of the tileset.
pub fn fitting(ts: &mg_set::Tileset, now: Choice) -> Vec<Choice> {
    let groups = grouped(ts);
    let Some(cur) = ts.tiles.get(now.id as usize).filter(|t| !t.is_hole() && !groups.contains(&now.id)) else { return Vec::new() };
    let (corners, edges) = sides(cur, now.orientation);
    let mut out = Vec::new();
    for (id, t) in ts.tiles.iter().enumerate() {
        let id = id as u32;
        if t.is_hole() || groups.contains(&id) {
            continue;
        }
        let ways = std::iter::once(now.orientation).chain((0..4).filter(|&r| r != now.orientation));
        let fit = ways.into_iter().find_map(|r| {
            let (c, e) = sides(t, r);
            let height = now.height + corners[0].1 - c[0].1;
            let same = (0..4).all(|k| c[k].0 == corners[k].0 && height + c[k].1 == now.height + corners[k].1) && e == edges;
            same.then_some(Choice { id, orientation: r, height })
        });
        out.extend(fit);
    }
    out
}

/// The tileset's tile `id`'s model.
fn model_of(ts: &mg_set::Tileset, id: u32) -> String {
    ts.tiles.get(id as usize).map_or_default(|t| t.model.to_ascii_lowercase())
}

fn tileset_of(game: &GameData, are: &mg_gff::Struct) -> Result<mg_set::Tileset> {
    let r = are.resref("Tileset").context("the area has no tileset")?;
    Ok(nwn_bake::area::tileset(game, r).with_context(|| format!("the tileset {r} isn't in the game or the import's haks"))?.tileset)
}

/// The tile at (x, y) of the import in `dir` and the tiles that fit there ([`fitting`]): `{ tile, fits, why? }`, each `{ id,
/// orientation, height, model }`.
pub fn fits(game: &GameData, dir: &Path, x: usize, y: usize) -> Result<serde_json::Value> {
    let are = read_are(dir)?;
    let (w, h) = size_of(&are.root);
    anyhow::ensure!(x < w && y < h, "the area has no tile ({x}, {y})");
    let ts = tileset_of(game, &are.root)?;
    let now = choice_at(&are.root, y * w + x).context("the area's tile list is short")?;
    let fits = fitting(&ts, now);
    let json =
        |c: &Choice| serde_json::json!({ "id": c.id, "orientation": c.orientation, "height": c.height, "model": model_of(&ts, c.id) });
    let why = if fits.is_empty() { "this tile is part of a piece of several tiles: those can't be swapped" } else { "" };
    Ok(serde_json::json!({ "tile": json(&now), "fits": fits.iter().map(json).collect::<Vec<_>>(), "why": why }))
}

/// `area` cut down to the 3 by 3 tiles round (x, y), and where that window starts.
fn window(area: &mg_gff::Struct, x: usize, y: usize) -> (mg_gff::Struct, usize, usize) {
    let (w, h) = size_of(area);
    let (x0, y0) = (x.saturating_sub(1).min(w - 3), y.saturating_sub(1).min(h - 3));
    let list = area.list("Tile_List").unwrap_or_default();
    let tiles: Vec<mg_gff::Struct> = (0..9).filter_map(|k| list.get((y0 + k / 3) * w + x0 + k % 3).cloned()).collect();
    let mut win = area.clone();
    win.set("Width", mg_gff::Value::Int(3));
    win.set("Height", mg_gff::Value::Int(3));
    win.set("Tile_List", mg_gff::Value::List(tiles));
    (win, x0, y0)
}

/// Swaps the tile at (x, y) of the import in `dir` for `to` (one of [`fitting`]'s). `before`: the area as the editor last saved
/// it, which `keep.json`'s fingerprints are checked against. Returns what the editor applies: `rect` (its samples), `heights`
/// (base64 of their f32 bytes, rows from the south), `objects` and `water` (as the import's header lists them), `tile`.
/// Each fixed part's footprint corners' ground as imported, by tile key (`<xx><yy>`) and footprint triangle ([`tri_key`]): for an
/// import made before its parts kept them ([`crate::models::Flat::footprint_ground`]), found by importing its kept original (with
/// its swaps) again, once a version of it. None when the original can't be read (an import that kept none, its tileset missing).
pub fn fixed_ground(name: &str) -> Option<Arc<FixedGround>> {
    static DONE: std::sync::Mutex<BTreeMap<std::path::PathBuf, (Vec<std::time::SystemTime>, Option<Arc<FixedGround>>)>> =
        std::sync::Mutex::new(BTreeMap::new());
    let dir = paint::import_dir(name);
    let when = |f: &str| std::fs::metadata(dir.join(f)).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
    let version = vec![when("area.are"), when(SWAPS)];
    // (held while one imports: the scene and a check can ask at once, and an import is seconds)
    let mut done = DONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((v, g)) = done.get(&dir)
        && *v == version
    {
        return g.clone();
    }
    let found = (|| -> Result<FixedGround> {
        let game = game_for(&dir)?;
        let imp = import(&game.data, &read_are(&dir)?.root)?;
        Ok(imp
            .objects
            .iter()
            .filter(|o| o.flat.fixed)
            .map(|o| (o.key.clone(), o.flat.footprint.iter().map(tri_key).zip(o.flat.footprint_ground.iter().copied()).collect()))
            .collect())
    })();
    let found =
        found.map_err(|e| eprintln!("{name}: the imported tiles' ground as imported can't be found again ({e:#})")).ok().map(Arc::new);
    done.insert(dir, (version, found.clone()));
    found
}

/// A fixed part's footprint corners' ground as imported: by tile key, then by footprint triangle ([`tri_key`]).
pub type FixedGround = BTreeMap<String, std::collections::HashMap<[i32; 6], [f32; 3]>>;

/// Footprint triangle `t`, to the millimetre: how [`FixedGround`] finds a triangle again.
pub fn tri_key(t: &[[f32; 2]; 3]) -> [i32; 6] {
    let m = |v: f32| (v * 1000.0).round() as i32;
    [m(t[0][0]), m(t[0][1]), m(t[1][0]), m(t[1][1]), m(t[2][0]), m(t[2][1])]
}

pub fn swap(game: &GameData, dir: &Path, x: usize, y: usize, to: Choice, before: Option<&Heightmap>) -> Result<serde_json::Value> {
    let mut are = read_are(dir)?;
    let (w, h) = size_of(&are.root);
    anyhow::ensure!(x < w && y < h && w >= 3 && h >= 3, "the area has no tile ({x}, {y})");
    let i = y * w + x;
    let ts = tileset_of(game, &are.root)?;
    let now = choice_at(&are.root, i).context("the area's tile list is short")?;
    anyhow::ensure!(fitting(&ts, now).contains(&to), "tile {} turned {} doesn't fit at ({x}, {y})", to.id, to.orientation);
    set_choice(&mut are.root, i, to);
    let (win, x0, y0) = window(&are.root, x, y);
    let imp = import(game, &win)?;
    let lt = (y - y0) * 3 + (x - x0);
    let name = dir.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".import")).context("not an import's folder")?;
    let key = format!("{x:02}{y:02}");

    // Which of the tile and its neighbours matched the area as saved, before anything changes.
    let keep_path = dir.join("keep.json");
    let mut rec: crate::keep::Record = serde_json::from_slice(&std::fs::read(&keep_path)?)?;
    let fps = before.map_or_default(|hm| crate::keep::fingerprints(hm).1);
    let mut matched = Vec::new();
    for ty in y.saturating_sub(1)..=(y + 1).min(h - 1) {
        for tx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
            let k = ty * w + tx;
            if rec.tiles.get(k).and_then(Option::as_ref).is_some_and(|t| fps.get(k) == Some(&t.fingerprint)) {
                matched.push(k);
            }
        }
    }

    // Its heights: the samples it owns (the last row and column only at the area's edge).
    let (i0, j0) = (x * PER, y * PER);
    let (i1, j1) = (i0 + PER - 1 + usize::from(x + 1 == w), j0 + PER - 1 + usize::from(y + 1 == h));
    let wn = 3 * PER + 1;
    let mut heights = Vec::new();
    for j in j0..=j1 {
        for i in i0..=i1 {
            heights.extend_from_slice(&imp.heights[(j - y0 * PER) * wn + (i - x0 * PER)].to_le_bytes());
        }
    }

    // Its picture, and its part of the editor's picture of the whole area.
    paint::write_png(&dir.join(format!("{key}.png")), &imp.pictures[lt])?;
    let view = dir.with_file_name(format!("{name}.import.view.png"));
    if let Ok(mut all) = paint::read_png(&view) {
        let per = (4096 / (w.max(h) as u32)).clamp(16, 128);
        let small = super::files::shrink(&imp.pictures[lt], per, per);
        let (s, row) = (per as usize, all.width as usize * 4);
        for r in 0..s {
            let at = (y * s + r) * row + x * s * 4;
            all.data[at..at + s * 4].copy_from_slice(&small.data[r * s * 4..(r + 1) * s * 4]);
        }
        paint::write_png(&view, &all)?;
    }

    // Its objects and their ground patches, the old ones gone.
    for e in std::fs::read_dir(dir)?.flatten() {
        let f = e.file_name().to_string_lossy().into_owned();
        let mine = |pre: &str, ext: &str| {
            f.strip_prefix(pre).and_then(|r| r.strip_suffix(ext)).is_some_and(|r| r == key || r.starts_with(&format!("{key}_")))
        };
        if mine("obj_", ".json") || mine("decal_", ".png") {
            std::fs::remove_file(e.path())?;
        }
    }
    let local = format!("{:02}{:02}", x - x0, y - y0);
    let (dx, dy) = (x0 as f32 * super::TILE, y0 as f32 * super::TILE);
    let mut objects = Vec::new();
    for o in imp.objects.iter().filter(|o| o.key == local || o.key.starts_with(&format!("{local}_"))) {
        let k = format!("{key}{}", &o.key[local.len()..]);
        let mut flat = o.flat.clone();
        if let Some(d) = flat.decal.as_mut() {
            d.file = format!("decal_{k}.png");
        }
        std::fs::write(dir.join(format!("obj_{k}.json")), serde_json::to_vec(&flat)?)?;
        if let (Some(img), Some(d)) = (&o.decal, &flat.decal) {
            paint::write_png(&dir.join(&d.file), img)?;
        }
        objects.push(serde_json::json!({
            "model": format!("{}{name}:{k}", paint::IMPORT), "x": o.x + dx, "y": o.y + dy, "z": o.z,
            "bearing": 0.0, "scale": 1.0, "solid": true, "baked": true,
        }));
    }

    // Its cliff texture, its part of the pick map and the textures the hak needs.
    let cliffs_path = dir.join("cliffs.json");
    let mut cliffs: Vec<Option<String>> = serde_json::from_slice(&std::fs::read(&cliffs_path)?)?;
    if let Some(c) = cliffs.get_mut(i) {
        c.clone_from(&imp.cliffs[lt]);
    }
    std::fs::write(&cliffs_path, serde_json::to_vec(&cliffs)?)?;
    merge_pick(dir, &imp, (x, y), (x - x0, y - y0))?;
    write_textures(game, &dir.join("tex"), &imp.textures)?;

    // Its record for the export (fingerprinted once the editor has saved it), and the choice kept.
    if let Some(t) = rec.tiles.get_mut(i) {
        *t = imp.keep.tiles.get(lt).cloned().flatten().map(|mut t| {
            t.fingerprint = String::new();
            t.rim = String::new();
            t
        });
    }
    std::fs::write(&keep_path, serde_json::to_vec(&rec)?)?;
    let mut swaps = swaps_of(dir);
    if choice_at(&original_are(dir)?.root, i) == Some(to) {
        swaps.remove(&i);
    } else {
        swaps.insert(i, to);
    }
    if swaps.is_empty() {
        let _ = std::fs::remove_file(dir.join(SWAPS));
    } else {
        std::fs::write(dir.join(SWAPS), serde_json::to_vec(&swaps)?)?;
    }
    std::fs::write(dir.join(PENDING), serde_json::to_vec(&Pending { tile: i, matched })?)?;

    let shift = |v: usize, by: usize| v + by * PER;
    let water: Vec<serde_json::Value> = imp
        .water
        .iter()
        .filter(|b| b.tile == lt)
        .map(|b| {
            let [a, c, d, e] = b.bounds;
            serde_json::json!({
                "i": shift(b.i, x0), "j": shift(b.j, y0), "level": b.level,
                "bounds": [shift(a, x0), shift(c, y0), shift(d, x0), shift(e, y0)],
            })
        })
        .collect();
    Ok(serde_json::json!({
        "tile": { "x": x, "y": y, "id": to.id, "orientation": to.orientation, "height": to.height, "model": model_of(&ts, to.id) },
        "rect": { "i0": i0, "i1": i1, "j0": j0, "j1": j1 },
        "heights": base64::engine::general_purpose::STANDARD.encode(&heights),
        "objects": objects,
        "water": water,
    }))
}

/// The tile's part of the window's pick map into the import's: the window's textures given the import's numbers (new ones added
/// at the end), and those added by earlier swaps that nothing uses now taken away again, so swapping back gives the map back.
fn merge_pick(dir: &Path, imp: &Imported, (x, y): (usize, usize), (lx, ly): (usize, usize)) -> Result<()> {
    let mut head: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("pick.json"))?)?;
    let mut map = std::fs::read(dir.join("pick.bin"))?;
    let width = head["width"].as_u64().unwrap_or(0) as usize;
    let mut names: Vec<String> = serde_json::from_value(head["names"].clone())?;
    let mut surface: Vec<u32> = serde_json::from_value(head["surface"].clone())?;
    let base = head["base"].as_u64().map_or(names.len(), |b| b as usize);
    let ids: Vec<u8> = imp
        .pick
        .names
        .iter()
        .enumerate()
        .map(|(k, n)| match names.iter().position(|m| m == n) {
            Some(p) => p as u8 + 1,
            None if names.len() < 255 => {
                names.push(n.clone());
                surface.push(imp.pick.surface.get(k).copied().unwrap_or(0));
                names.len() as u8
            }
            None => 0,
        })
        .collect();
    let ww = imp.pick.width;
    for r in 0..PICK {
        let (to, from) = ((y * PICK + r) * width + x * PICK, (ly * PICK + r) * ww + lx * PICK);
        for c in 0..PICK {
            let v = imp.pick.map[from + c];
            map[to + c] = if v == 0 { 0 } else { ids[v as usize - 1] };
        }
    }
    let used: HashSet<u8> = map.iter().copied().collect();
    let mut renum: Vec<u8> = vec![0; names.len() + 1];
    let (mut kept_names, mut kept_surface) = (Vec::new(), Vec::new());
    for (k, n) in names.into_iter().enumerate() {
        if k < base || used.contains(&(k as u8 + 1)) {
            kept_names.push(n);
            kept_surface.push(surface[k]);
            renum[k + 1] = kept_names.len() as u8;
        }
    }
    for v in &mut map {
        *v = renum[*v as usize];
    }
    if let Some(o) = head.as_object_mut() {
        if kept_names.len() > base {
            o.insert("base".into(), base.into());
        } else {
            o.remove("base");
        }
    }
    head["names"] = kept_names.into();
    head["surface"] = kept_surface.into();
    std::fs::write(dir.join("pick.json"), serde_json::to_vec(&head)?)?;
    std::fs::write(dir.join("pick.bin"), &map)?;
    Ok(())
}

/// The textures `names` the hak needs, where `tex` lacks them (as an import writes them).
fn write_textures(game: &GameData, tex: &Path, names: &[String]) -> Result<()> {
    std::fs::create_dir_all(tex)?;
    for t in names {
        if ["dds", "tga"].iter().any(|e| tex.join(format!("{t}.{e}")).is_file()) {
            continue;
        }
        let resolved = nwn_bake::texture::resolve(game, t);
        if let Some((rt, d)) = resolved.as_ref().and_then(|r| r.plain(game)) {
            std::fs::write(tex.join(format!("{t}.{}", if rt == mg_core::ResType::DDS { "dds" } else { "tga" })), &*d)?;
        }
        if let Some(d) = resolved.as_ref().and_then(|r| r.txi(game)) {
            std::fs::write(tex.join(format!("{t}.txi")), &*d)?;
        }
    }
    Ok(())
}

/// After the editor saved a swap (`after`: the area as saved now), gives the swapped tile and its neighbours that matched before
/// it their fingerprints now, so an export keeps them as the game's tiles. How many it gave; 0 with no swap waiting.
pub fn refresh_keep(dir: &Path, after: &Heightmap) -> Result<usize> {
    let Ok(d) = std::fs::read(dir.join(PENDING)) else { return Ok(0) };
    let p: Pending = serde_json::from_slice(&d)?;
    let keep_path = dir.join("keep.json");
    let mut rec: crate::keep::Record = serde_json::from_slice(&std::fs::read(&keep_path)?)?;
    let (_, fps) = crate::keep::fingerprints(after);
    let rims = crate::keep::rims(after);
    let mut n = 0;
    for &k in &p.matched {
        if let (Some(Some(t)), Some(f), Some(r)) = (rec.tiles.get_mut(k), fps.get(k), rims.get(k)) {
            t.fingerprint.clone_from(f);
            t.rim.clone_from(r);
            n += 1;
        }
    }
    std::fs::write(&keep_path, serde_json::to_vec(&rec)?)?;
    std::fs::remove_file(dir.join(PENDING))?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(corners: [(&str, i32); 4], edges: [&str; 4]) -> mg_set::Tile {
        mg_set::Tile {
            model: "t".into(),
            corners: corners.map(|(t, h)| (t.to_string(), h)),
            edges: edges.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn a_turned_tile_shows_its_corners_and_edges_turned() {
        // Grass on top, water below, a road across the left edge.
        let t = tile([("grass", 0), ("grass", 0), ("water", 0), ("water", 0)], ["", "", "", "road"]);
        let (c, e) = sides(&t, 1);
        // A quarter turn anticlockwise: what was top-left is bottom-left, the top edge is the left one.
        assert_eq!(c.map(|c| c.0), ["grass", "water", "grass", "water"]);
        assert_eq!(e, ["", "", "road", ""]);
        assert_eq!(sides(&t, 4 % 4), sides(&t, 0));
    }

    #[test]
    fn the_tiles_that_fit_share_terrain_heights_and_crossers_and_leave_groups_out() {
        let grass = tile([("grass", 0); 4], [""; 4]);
        let raised = tile([("grass", 1); 4], [""; 4]);
        let half = tile([("grass", 0), ("grass", 0), ("water", 0), ("water", 0)], [""; 4]);
        let turned = tile([("water", 0), ("grass", 0), ("water", 0), ("grass", 0)], [""; 4]);
        let road = tile([("grass", 0); 4], ["road", "", "road", ""]);
        let ts = mg_set::Tileset {
            tiles: vec![grass.clone(), raised, half, turned, road, grass],
            groups: vec![mg_set::Group { name: "big".into(), strref: Default::default(), rows: 1, columns: 2, tiles: vec![Some(5), None] }],
            general: Default::default(),
            grass: Default::default(),
            terrains: Vec::new(),
            crossers: Vec::new(),
            primary_rules: Vec::new(),
            secondary_rules: Vec::new(),
            ini: Default::default(),
            warnings: Vec::new(),
            missing_sections: Vec::new(),
        };
        let now = Choice { id: 0, orientation: 2, height: 1 };
        // Plain grass: itself turned as it is, and the raised grass a step lower; not the grouped copy, the road or the shore.
        assert_eq!(fitting(&ts, now), vec![now, Choice { id: 1, orientation: 2, height: 0 }]);
        // The shore, grass to the north: the other shore tile (grass to the east) turned a quarter anticlockwise.
        let shore = fitting(&ts, Choice { id: 2, orientation: 0, height: 0 });
        assert_eq!(shore, vec![Choice { id: 2, orientation: 0, height: 0 }, Choice { id: 3, orientation: 1, height: 0 }]);
        assert!(fitting(&ts, Choice { id: 5, orientation: 0, height: 0 }).is_empty(), "a group's tile isn't swapped");
    }

    /// Every file in `dir` (and the import's picture of the whole area beside it), by name, but the hak's textures.
    fn files_of(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        let mut out: BTreeMap<String, Vec<u8>> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
            .collect();
        let view = dir.with_file_name("swp.import.view.png");
        out.insert("view".into(), std::fs::read(view).unwrap());
        out
    }

    /// The import's header with tile `key`'s heights and objects replaced by a swap's answer, saved in `to`, read back: what the
    /// editor saves after applying it.
    fn saved_with(from: &Path, to: &Path, key: &str, answer: Option<&serde_json::Value>) -> Arc<Heightmap> {
        std::fs::create_dir_all(to).unwrap();
        for ext in ["f32", "materials"] {
            std::fs::copy(from.join(format!("swp.{ext}")), to.join(format!("swp.{ext}"))).unwrap();
        }
        let mut header: serde_json::Value = serde_json::from_slice(&std::fs::read(from.join("swp.json")).unwrap()).unwrap();
        if let Some(a) = answer {
            let mine = format!("{}swp:{key}", paint::IMPORT);
            let objects = header["objects"].as_array_mut().unwrap();
            objects.retain(|o| {
                let m = o["model"].as_str().unwrap();
                m != mine && !m.starts_with(&format!("{mine}_"))
            });
            objects.extend(a["objects"].as_array().unwrap().iter().cloned());
            let mut h: Vec<u8> = std::fs::read(to.join("swp.f32")).unwrap();
            let block = base64::engine::general_purpose::STANDARD.decode(a["heights"].as_str().unwrap()).unwrap();
            let r = &a["rect"];
            let n = header["width"].as_u64().unwrap() as usize;
            let [i0, i1, j0, j1] = ["i0", "i1", "j0", "j1"].map(|k| r[k].as_u64().unwrap() as usize);
            let mut at = 0;
            for j in j0..=j1 {
                for i in i0..=i1 {
                    h[(j * n + i) * 4..(j * n + i) * 4 + 4].copy_from_slice(&block[at..at + 4]);
                    at += 4;
                }
            }
            std::fs::write(to.join("swp.f32"), h).unwrap();
        }
        std::fs::write(to.join("swp.json"), serde_json::to_vec(&header).unwrap()).unwrap();
        crate::heightmap::read(&to.join("swp.json")).unwrap()
    }

    #[test]
    #[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test --lib import::swap -- --ignored"]
    fn a_swap_keeps_the_tiles_for_the_export_and_a_swap_back_leaves_every_file_as_it_was() {
        let game = crate::models::open_game(nwn_bake::game::Haks::None, nwn_bake::game::Tlk::None).unwrap();
        let ts = nwn_bake::area::tileset(&game, mg_core::ResRef::new_name("ttr01").unwrap()).unwrap().tileset;
        // Plain grass, and the grass tiles that fit in its place (trees, rocks): a 5 by 5 field of them.
        let plain = (0..ts.tiles.len() as u32)
            .map(|id| Choice { id, orientation: 0, height: 0 })
            .find(|c| {
                let t = &ts.tiles[c.id as usize];
                t.corners.iter().all(|(n, h)| n.eq_ignore_ascii_case("grass") && *h == 0) && fitting(&ts, *c).len() > 3
            })
            .unwrap();
        let grass = fitting(&ts, plain);
        let mut are = mg_gff::Gff::new(*b"ARE ");
        are.root.set("Tileset", mg_gff::Value::resref(mg_core::ResRef::new_name("ttr01").unwrap()));
        are.root.set("Width", mg_gff::Value::Int(5));
        are.root.set("Height", mg_gff::Value::Int(5));
        are.root.set("Flags", mg_gff::Value::Dword(4));
        let tiles = (0..25)
            .map(|k| {
                let mut t = mg_gff::Struct::new(1);
                t.set("Tile_ID", mg_gff::Value::Int(grass[k % 2].id as i32));
                t.set("Tile_Orientation", mg_gff::Value::Int(0));
                t.set("Tile_Height", mg_gff::Value::Int(0));
                t
            })
            .collect();
        are.root.set("Tile_List", mg_gff::Value::List(tiles));
        let root = std::env::temp_dir().join(format!("ls-swap-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (exports, saved, again) = (root.join("exports"), root.join("saved"), root.join("again"));
        let imp = import(&game, &are.root).unwrap();
        super::super::files::write(&imp, "swp", &exports).unwrap();
        let dir = exports.join("swp.import");
        std::fs::write(dir.join("area.are"), are.to_bytes().unwrap()).unwrap();
        let first = files_of(&dir);
        let at_import = saved_with(&exports, &saved, "0202", None);

        // The middle tile swapped for another grass tile: its picture changes, and the editor saves the swap.
        let was = choice_at(&are.root, 12).unwrap();
        let to = *fitting(&ts, was).iter().find(|c| c.id != grass[0].id && c.id != grass[1].id).unwrap();
        let answer = swap(&game, &dir, 2, 2, to, Some(&at_import)).unwrap();
        assert_ne!(files_of(&dir)["0202.png"], first["0202.png"], "its picture is the new tile's");
        let after = saved_with(&exports, &again, "0202", Some(&answer));
        assert_eq!(refresh_keep(&dir, &after).unwrap(), 9, "the tile and its 8 neighbours");
        // An export of the area as saved keeps every tile as the game's, the swapped one as its new model.
        let rec: crate::keep::Record = serde_json::from_slice(&std::fs::read(dir.join("keep.json")).unwrap()).unwrap();
        let plan = crate::keep::plan_of(&rec, &crate::keep::fingerprints(&after));
        assert_eq!(plan.count(), 25, "{:?}", plan.notes);
        assert_eq!(plan.tiles[12].as_ref().unwrap().model, model_of(&ts, to.id));

        // Swapped back, and the editor's undo saved: every file as the import wrote it.
        swap(&game, &dir, 2, 2, was, Some(&after)).unwrap();
        assert_eq!(refresh_keep(&dir, &at_import).unwrap(), 9);
        let now = files_of(&dir);
        assert_eq!(now.keys().collect::<Vec<_>>(), first.keys().collect::<Vec<_>>());
        for (name, bytes) in &first {
            assert!(now[name] == *bytes, "{name} differs after swapping back");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
