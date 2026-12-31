// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The world map's pictures of the areas: each from straight above, cut to the area's edges, in three sizes, as a large module has
//! hundreds in view at once. They are drawn when they are first asked for, a few at a time on threads of their own (one takes 1 to 2
//! seconds), the last asked for first: that is what the map shows now. Each is kept in the data folder's `cache/world/` by what it is drawn from, so a
//! change to one area of a module draws that one again. Its ground is kept with them ([`floor`]), for the exits led there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result};
use base64::Engine;
use nwn_bake::area::FloorFile;
use nwn_bake::game::{Game, Haks, Tlk};
use nwn_bake::iso::{Format, IsoOptions, Picture, View};
use nwn_bake::module::ModuleSource;
use serde_json::Value;
use sha1::Digest;

use super::read::{folder, game_stamp, hex, stamp};
use crate::paint::Rgba;

/// Pixels the longest side has, at most.
const LONG: usize = 1024;
/// Pixels a tile has, at most: more shows nothing new in the game's textures from above.
const TILE_MOST: usize = 128;
/// The three sizes: what the largest is divided by. (A tile has a multiple of 8 pixels in it, so each divides evenly.)
const SIZES: [(&str, u32); 3] = [("large", 1), ("medium", 2), ("small", 8)];
/// How long the game stays open for more pictures.
const IDLE: Duration = Duration::from_mins(1);
/// How long a landing waits for its ground.
const PATIENCE: Duration = Duration::from_mins(2);
/// The most pictures waiting: more than any map shows. The oldest go, and a page still showing them asks again.
const WAITING: usize = 2000;
/// The most areas drawn at once: each holds its scene, about 100 MB for a large one.
const AT_ONCE: usize = 6;

/// A picture asked for.
#[derive(Clone, PartialEq)]
struct Want {
    module: PathBuf,
    /// The module's [`stamp`] when it was asked for.
    stamp: String,
    area: String,
}

#[derive(Default)]
struct Queue {
    /// The last is drawn next.
    wanted: Vec<Want>,
    drawing: Vec<Want>,
    /// The threads there are.
    threads: usize,
    /// The module they draw from.
    open: Option<Arc<Open>>,
    /// What came of each: its files' digest, or None when it can't be drawn; by module and area, with the module's stamp.
    done: HashMap<(PathBuf, String), (String, Option<String>)>,
}

static QUEUE: Mutex<Option<Queue>> = Mutex::new(None);
static ASKED: Condvar = Condvar::new();

fn queue() -> MutexGuard<'static, Option<Queue>> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The pictures of `areas` of the module at `path` in `size` (one of [`SIZES`]), as base64 WebP: null for one still being drawn (ask
/// again), false for one that can't be. None when there is no such size.
pub fn pictures(path: &Path, areas: &[String], size: &str) -> Result<Option<Value>> {
    if !SIZES.iter().any(|(s, _)| *s == size) {
        return Ok(None);
    }
    let module = std::fs::canonicalize(path).with_context(|| path.display().to_string())?;
    let (stamp, dir) = (stamp(&module), folder(&module));
    let mut out = serde_json::Map::new();
    let mut missing = Vec::new();
    let mut q = queue();
    let q = q.get_or_insert_default();
    // (Only a name that can be an area's: it is part of a file's name.)
    let plain = |a: &str| !a.is_empty() && a.len() <= 32 && a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    for a in areas.iter().filter(|a| plain(a)) {
        let known = q.done.get(&(module.clone(), a.clone())).filter(|(s, _)| *s == stamp);
        let v = match known {
            Some((_, None)) => Value::Bool(false),
            Some((_, Some(digest))) => std::fs::read(file(&dir, a, digest, size))
                .map_or(Value::Null, |b| Value::from(base64::engine::general_purpose::STANDARD.encode(b))),
            None => Value::Null,
        };
        let want = Want { module: module.clone(), stamp: stamp.clone(), area: a.clone() };
        if v.is_null() && !q.drawing.contains(&want) {
            missing.push(want);
        }
        out.insert(a.clone(), v);
    }
    if !missing.is_empty() {
        q.wanted.retain(|w| !missing.contains(w));
        q.wanted.extend(missing.into_iter().rev());
        let over = q.wanted.len().saturating_sub(WAITING);
        q.wanted.drain(..over);
        hands(q)?;
    }
    Ok(Some(Value::Object(out)))
}

/// Enough threads for what is wanted.
fn hands(q: &mut Queue) -> Result<()> {
    while q.threads < crate::config::threads().min(AT_ONCE).min(q.wanted.len()) {
        std::thread::Builder::new().name("world pictures".into()).spawn(work)?;
        q.threads += 1;
    }
    ASKED.notify_all();
    Ok(())
}

/// The ground of `area` of the module at `path`: where one can walk, and how high it is. It waits until the area is drawn.
pub(super) fn floor(path: &Path, area: &str) -> Result<FloorFile> {
    let module = std::fs::canonicalize(path).with_context(|| path.display().to_string())?;
    let want = Want { stamp: stamp(&module), module, area: area.to_string() };
    let until = std::time::Instant::now() + PATIENCE;
    let mut asked = false;
    loop {
        {
            let mut q = queue();
            let q = q.get_or_insert_default();
            let done = q.done.get(&(want.module.clone(), want.area.clone())).filter(|(s, _)| *s == want.stamp);
            match done.map(|(_, digest)| digest.clone()) {
                Some(None) => anyhow::bail!("the ground of {area} can't be read"),
                Some(Some(digest)) => {
                    if let Ok(b) = std::fs::read(ground(&folder(&want.module), area, &digest)) {
                        return FloorFile::read(&b);
                    }
                    anyhow::ensure!(!asked, "the ground of {area} was not kept");
                    q.done.remove(&(want.module.clone(), want.area.clone()));
                }
                None => {}
            }
            if !q.drawing.contains(&want) && q.wanted.last() != Some(&want) {
                q.wanted.retain(|w| *w != want);
                q.wanted.push(want.clone());
                hands(q)?;
            }
            asked = true;
        }
        anyhow::ensure!(std::time::Instant::now() < until, "reading the ground of {area} takes too long: try again in a moment");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn ground(dir: &Path, area: &str, digest: &str) -> PathBuf {
    dir.join(format!("{area}.{digest}.floor"))
}

fn file(dir: &Path, area: &str, digest: &str, size: &str) -> PathBuf {
    dir.join(format!("{area}.{digest}.{size}.webp"))
}

/// The module being drawn from.
struct Open {
    module: PathBuf,
    stamp: String,
    source: ModuleSource,
    /// Opened for the first picture that isn't kept.
    game: Mutex<Option<Arc<Game>>>,
}

/// Draws what is wanted until nothing has been for [`IDLE`].
fn work() {
    loop {
        let want = {
            let mut q = queue();
            loop {
                let state = q.get_or_insert_default();
                if let Some(w) = state.wanted.pop() {
                    state.drawing.push(w.clone());
                    break w;
                }
                let (back, waited) = ASKED.wait_timeout(q, IDLE).unwrap_or_else(PoisonError::into_inner);
                q = back;
                let state = q.get_or_insert_default();
                if waited.timed_out() && state.wanted.is_empty() {
                    state.threads -= 1;
                    if state.threads == 0 {
                        state.open = None;
                    }
                    return;
                }
            }
        };
        // (A model that panics nwn-bake costs its own picture, not every later one.)
        let made = std::panic::catch_unwind(|| draw(&want)).unwrap_or_else(|_| Err(anyhow::anyhow!("drawing it failed")));
        if let Err(e) = &made {
            progress!("the picture of {} was not drawn: {e:#}", want.area);
        }
        let mut q = queue();
        let state = q.get_or_insert_default();
        state.drawing.retain(|w| *w != want);
        state.done.insert((want.module, want.area), (want.stamp, made.ok()));
    }
}

/// The module `want` is of, opened once for all that is drawn from it.
fn open(want: &Want) -> Result<Arc<Open>> {
    let mut q = queue();
    let state = q.get_or_insert_default();
    if let Some(o) = state.open.as_ref().filter(|o| o.module == want.module && o.stamp == want.stamp) {
        return Ok(Arc::clone(o));
    }
    let source = ModuleSource::open(&want.module)?;
    let o = Arc::new(Open { module: want.module.clone(), stamp: want.stamp.clone(), source, game: Mutex::new(None) });
    state.open = Some(Arc::clone(&o));
    Ok(o)
}

impl Open {
    fn game(&self) -> Result<Arc<Game>> {
        let mut game = self.game.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(g) = game.as_ref() {
            return Ok(Arc::clone(g));
        }
        let tlk = Tlk::given_or_module(None, self.source.tlk().map(str::to_string));
        let g = Arc::new(crate::models::open_game(Haks::List(self.source.haks().to_vec()), tlk)?);
        *game = Some(Arc::clone(&g));
        Ok(g)
    }
}

/// Draws the picture `want` unless it is kept, and answers its digest.
fn draw(want: &Want) -> Result<String> {
    let open = open(want)?;
    let files = open.source.area(&want.area)?;
    let mut h = sha1::Sha1::new();
    h.update(format!("{} {LONG} {TILE_MOST} {}", nwn_bake::iso::PICTURES_VERSION, game_stamp()));
    h.update(files.are.to_bytes()?);
    if let Some(g) = &files.git {
        h.update(g.to_bytes()?);
    }
    let digest = hex(&h.finalize())[..16].to_string();
    let dir = folder(&want.module);
    if ground(&dir, &want.area, &digest).is_file() && SIZES.iter().all(|(s, _)| file(&dir, &want.area, &digest, s).is_file()) {
        return Ok(digest);
    }
    let game = open.game()?;
    // (One thread each: the areas themselves are drawn side by side.)
    let scene = nwn_bake::area::scene(&game, &files, &nwn_bake::area::SceneOptions { objects: true, threads: 1 })?;
    let tiles = scene.size().map(|m| (m / 10.0).round().max(1.0) as usize);
    let tile = pixels_a_tile(tiles);
    let options = IsoOptions { views: vec![View::Top], scale: tile as f32 / 10.0, ..IsoOptions::default() };
    let drawn = nwn_bake::iso::render(&scene, &options)?.pictures.into_iter().next().context("nwn-bake drew no picture")?;
    let whole = cut(&drawn, tiles.map(|t| t * tile));
    // (The ones before it: of the area as it was.)
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(&format!("{}.", want.area)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    crate::atomic::write(&ground(&dir, &want.area, &digest), &scene.probe.floor_file())?;
    for (size, by) in SIZES {
        let i = crate::import::shrink(&whole, whole.width / by, whole.height / by);
        let p = Picture { width: i.width, height: i.height, rgba: i.data, ..drawn.clone() };
        crate::atomic::write(&file(&dir, &want.area, &digest, size), &nwn_bake::iso::encode(&p, Format::Webp, false)?)?;
    }
    Ok(digest)
}

/// Pixels a tile of an area of `tiles`: as many as its longest side has room for, a multiple of 8.
fn pixels_a_tile(tiles: [usize; 2]) -> usize {
    (LONG / tiles[0].max(tiles[1]).max(1)).clamp(8, TILE_MOST) / 8 * 8
}

/// The part of `p` its area covers, `size` pixels: what stands at an edge hangs over it, and the map lays another area there.
fn cut(p: &Picture, size: [usize; 2]) -> Rgba {
    let mut out = Rgba::new(size[0] as u32, size[1] as u32);
    // (The offset is where the south-west corner is.)
    let (left, top) = (p.transform.offset[0].round() as i64, p.transform.offset[1].round() as i64 - size[1] as i64);
    let (w, h) = (i64::from(p.width), i64::from(p.height));
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (from_x, from_y) = (left + x as i64, top + y as i64);
            if (0..w).contains(&from_x) && (0..h).contains(&from_y) {
                let (a, b) = (((from_y * w + from_x) * 4) as usize, (y * size[0] + x) * 4);
                out.data[b..b + 4].copy_from_slice(&p.rgba[a..a + 4]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_of_area_gets_even_pictures() {
        for t in 1..=32 {
            let p = pixels_a_tile([t, 3.min(t)]);
            assert!(p.is_multiple_of(8) && (8..=TILE_MOST).contains(&p) && p * t <= LONG, "{t} tiles: {p}");
        }
        assert_eq!((pixels_a_tile([32, 32]), pixels_a_tile([16, 8]), pixels_a_tile([2, 2])), (32, 64, 128));
    }

    #[test]
    fn a_name_that_is_no_areas_and_an_unknown_size_are_not_looked_for() {
        let here = std::env::current_dir().unwrap();
        assert!(pictures(&here, &["a".into()], "huge").unwrap().is_none());
        assert_eq!(pictures(&here, &["../up".into(), String::new()], "small").unwrap(), Some(serde_json::json!({})));
    }
}
