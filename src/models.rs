// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Placeable models for baking into the terrain: the game's (and haks') placeables as flat textured triangles in the model's space, at
//! rest, and the footprint of their walkmesh (`.pwk`) where it can't be walked.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use mg_core::ResType;
use mg_rules::GameData;

/// The game's data as the editor reads it: the install and user folder (`--root`, `--user`, else as the game finds them: NWN_ROOT,
/// NWN_HOME) with the editor's haks over them ([`editor_haks`]), opened once, and again after [`reopen`] or when its haks or talk
/// table are replaced on disk ([`CHECK_EVERY`]). The haks are only mapped and their tables read: with a module's 57 haks (16 GB) it
/// opens and reads its 21,201 placeables in 0.16 s.
pub fn game() -> Result<&'static GameData> {
    Ok(&opened()?.data)
}

/// The game [`game`] gives. Each one opened is kept for good (a job may still be reading the one before a [`reopen`], and what
/// is kept per game goes by its address: [`game_key`]); a new hak list is rare.
static GAME: RwLock<Option<&'static nwn_bake::game::Game>> = RwLock::new(None);
/// Held while the game is opened, so it is opened once at a time; it keeps what the open game's files were.
static OPENING: Mutex<Watch> = Mutex::new(Watch { every: CHECK_EVERY, at: None, seen: Vec::new() });
/// Bumped each time [`GAME`] is set: see [`generation`].
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// How often the open game's haks and talk table are looked at on disk: a deployment that replaces them is read without a restart.
const CHECK_EVERY: Duration = Duration::from_secs(30);

fn kept() -> Option<&'static nwn_bake::game::Game> {
    *GAME.read().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Which opening of the editor's game [`game`] gives: changes when it is opened again, for caches that hold what was read from
/// it but aren't kept by [`game_key`].
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

fn keep(g: nwn_bake::game::Game) -> &'static nwn_bake::game::Game {
    let g: &'static nwn_bake::game::Game = Box::leak(Box::new(g));
    *GAME.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(g);
    GENERATION.fetch_add(1, Ordering::Relaxed);
    g
}

/// The game [`game`] gives, opened. While a review service is set but hasn't given the module's haks (it is down as the server
/// starts), the game without haks stands in, and each call asks again (the answer is kept: see `review::module_haks`).
pub fn opened() -> Result<&'static nwn_bake::game::Game> {
    static STAND_IN: OnceLock<nwn_bake::game::Game> = OnceLock::new();
    if let Some(g) = kept() {
        return Ok(checked(g));
    }
    let mut watch = OPENING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(g) = kept() {
        return Ok(g);
    }
    // (Read under the lock: a list changed while this call waited is the one opened.)
    let haks = editor_haks();
    if !haks.settled {
        if let Some(g) = STAND_IN.get() {
            return Ok(g);
        }
        progress!("the review service hasn't given the module's haks yet: the editor offers the game's own placeables until it does");
        let g = open_editor(&[])?;
        return Ok(STAND_IN.get_or_init(|| g));
    }
    let g = open_editor(&haks.list)?;
    if !haks.list.is_empty() {
        progress!("haks: {} ({}), first highest", haks.list.join(", "), haks.from);
    }
    if !g.missing_haks().is_empty() {
        progress!("haks not found in the user folder's hak/ or the game's data/hk/: {}", g.missing_haks().join(", "));
    }
    watch.saw(files_of(&g), Instant::now());
    Ok(keep(g))
}

/// `g`, or the game opened again when its files changed on disk since it was opened (looked at once each [`CHECK_EVERY`]). One
/// that won't open (a hak half written) leaves `g` in use, and is tried again at the next look.
fn checked(g: &'static nwn_bake::game::Game) -> &'static nwn_bake::game::Game {
    // (Another call opening it, or looking: this one goes on with the game it has.)
    let mut watch = match OPENING.try_lock() {
        Ok(w) => w,
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return g,
    };
    if !kept().is_some_and(|k| std::ptr::eq(k, g)) {
        return kept().unwrap_or(g);
    }
    let reopened = watch.refresh(
        Instant::now(),
        || files_of(g),
        || {
            let again = open_editor(g.haks())?;
            progress!("the game's haks or talk table changed on disk: opened again");
            Ok(again)
        },
    );
    match reopened {
        Ok(Some(again)) => keep(again),
        Ok(None) => g,
        Err(e) => {
            progress!(
                "the game's files changed on disk but don't open (kept the game as it was, trying again in {}s): {e:#}",
                watch.every.as_secs()
            );
            g
        }
    }
}

/// Opens the game again at the next [`game`], with the editor's haks as they are then: the builder changed the list.
pub fn reopen() {
    let _one = OPENING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    *GAME.write().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// A file the open game read, as it is on disk: its path, size, time and (on unix) inode; None where there is none. A hak copied
/// over (rsync writes a new file and renames it) differs in at least its time and inode.
type Stamp = Option<(std::path::PathBuf, u64, Option<SystemTime>, u64)>;

fn stamp(path: Option<&std::path::Path>) -> Stamp {
    let path = path?;
    let m = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let ino = 0;
    Some((path.to_path_buf(), m.len(), m.modified().ok(), ino))
}

/// The open game's haks (where the game finds each now: a hak that turns up, or one in a higher folder, counts as a change) and
/// its talk table, as they are on disk.
fn files_of(g: &nwn_bake::game::Game) -> Vec<Stamp> {
    let haks = g.haks().iter().map(|h| stamp(g.install().find_hak(h).as_deref()));
    haks.chain([stamp(g.tlk_path())]).collect()
}

/// The files `g` reads (its haks and talk table, and the install's index) as they are on disk, in one text: what is kept on disk of
/// what was read from the game goes by it.
pub fn files_mark(g: &nwn_bake::game::Game) -> String {
    let base = stamp(Some(&g.install().root.join("data").join("nwn_base.key")));
    format!("{base:?} {:?}", files_of(g))
}

/// When the open game's files were last looked at, and what they were when it was opened.
struct Watch {
    every: Duration,
    at: Option<Instant>,
    seen: Vec<Stamp>,
}

impl Watch {
    /// The game was opened from `files`, at `now`.
    fn saw(&mut self, files: Vec<Stamp>, now: Instant) {
        (self.seen, self.at) = (files, Some(now));
    }

    /// The game `open` gives, when [`Watch::every`] has gone by since the last look and the files `look` finds differ from those
    /// it was opened from; None when it isn't time or they don't. When `open` fails the files stay as they were, so the next look
    /// tries again.
    fn refresh<G>(&mut self, now: Instant, look: impl FnOnce() -> Vec<Stamp>, open: impl FnOnce() -> Result<G>) -> Result<Option<G>> {
        if self.at.is_some_and(|at| now.saturating_duration_since(at) < self.every) {
            return Ok(None);
        }
        self.at = Some(now);
        let files = look();
        if files == self.seen {
            return Ok(None);
        }
        let g = open()?;
        // (The files as they were before it opened: one replaced while it opened is opened again at the next look.)
        self.seen = files;
        Ok(Some(g))
    }
}

fn open_editor(haks: &[String]) -> Result<nwn_bake::game::Game> {
    let list = if haks.is_empty() { nwn_bake::game::Haks::None } else { nwn_bake::game::Haks::List(haks.to_vec()) };
    // The module's own talk table (blueprint and area names are in it), when the user folder has one (--tlk, LANDSCAPER_TLK).
    open_game(list, nwn_bake::game::Tlk::named_or_auto(crate::config::tlk()))
}

/// The talk table the editor's game read (its file name without `.tlk`), when it was opened with haks: an exported module names
/// it with the haks, or the names of their placeables (rows of that table) show blank in the game. None without haks.
pub fn game_tlk() -> Option<String> {
    let g = opened().ok()?;
    if g.haks().is_empty() {
        return None;
    }
    g.tlk_path().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned())
}

/// Sets module.ifo root `info`'s talk table (`Mod_CustomTlk`) to the editor's ([`game_tlk`]) when it names none.
pub fn give_tlk(info: &mut mg_gff::Struct) {
    let named = info.get("Mod_CustomTlk").is_some_and(|v| matches!(v, mg_gff::Value::String(b) if !b.trim_ascii().is_empty()));
    if let (false, Some(t)) = (named, game_tlk()) {
        info.set("Mod_CustomTlk", mg_gff::Value::String(t.into_bytes()));
    }
}

/// A key for what is kept per opened game (its models, its blueprints): the game's address, which never changes (it is never
/// dropped) and differs between the stand-in, the game with the module's haks and one opened again with other haks.
pub fn game_key(game: &GameData) -> usize {
    std::ptr::from_ref(game) as usize
}

/// The haks the editor reads the game with, and where the list came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorHaks {
    /// The haks, first highest, as a module lists them.
    pub list: Vec<String>,
    /// Where they came from, for the start line.
    pub from: &'static str,
    /// False while a review service is set and hasn't given the module's list: ask again later.
    pub settled: bool,
}

/// `--haks` or `LANDSCAPER_HAKS` (a list, or `module` for the checkout's; the environment's, else the settings file's, where the
/// editor keeps the builder's list), else on a team server the module's haks from the review service, else none: the editor
/// offers the game's own placeables, as before there was a setting.
pub fn editor_haks() -> EditorHaks {
    let review = crate::config::review_service().is_some();
    let mut haks = editor_haks_from(crate::config::haks(), review, crate::review::module_haks, checkout_haks);
    // (a list is the environment's or --haks's only when one of them sets it; else the editor's Module haks wrote it)
    if haks.from == crate::config::HAKS {
        haks.from = crate::config::haks_fixed().unwrap_or("the editor's Module haks");
    }
    haks
}

fn editor_haks_from(
    setting: crate::config::Haks,
    review: bool,
    from_review: impl FnOnce() -> Vec<String>,
    from_checkout: impl FnOnce() -> Vec<String>,
) -> EditorHaks {
    use crate::config::Haks;
    match setting {
        Haks::List(list) => EditorHaks { list, from: "LANDSCAPER_HAKS", settled: true },
        Haks::Module => EditorHaks { list: from_checkout(), from: "the module checkout's module.ifo.json", settled: true },
        Haks::Unset if review => {
            let list = from_review();
            let settled = !list.is_empty();
            EditorHaks { list, from: "the review service", settled }
        }
        Haks::Unset => EditorHaks { list: Vec::new(), from: "none", settled: true },
    }
}

/// The module checkout's hak list (`Mod_HakList` of its `module.ifo.json`), first highest; empty when it has none.
pub fn checkout_haks() -> Vec<String> {
    let ifo =
        std::fs::read(crate::config::Layout::from_env().ifo_path()).ok().and_then(|d| serde_json::from_slice::<serde_json::Value>(&d).ok());
    ifo.and_then(|v| {
        v["Mod_HakList"]["value"].as_array().map(|a| a.iter().filter_map(|h| h["Mod_Hak"]["value"].as_str().map(str::to_string)).collect())
    })
    .unwrap_or_default()
}

/// The haks the editor's game was opened with and found (first highest): an exported module lists them, so the placeables and
/// baked models taken from them are there in the game. Empty before the game is opened, and for the stand-in.
pub fn game_haks() -> Vec<String> {
    match opened() {
        Ok(g) => g.haks().iter().filter(|h| !g.missing_haks().iter().any(|m| m.eq_ignore_ascii_case(h))).cloned().collect(),
        Err(_) => Vec::new(),
    }
}

/// Opens the game where `--root` and `--user` say, else where the game finds it (NWN_ROOT, NWN_HOME), with `haks` and talk table
/// `tlk`: the one way the Landscaper opens it.
pub fn open_game(haks: nwn_bake::game::Haks, tlk: nwn_bake::game::Tlk) -> Result<nwn_bake::game::Game> {
    let (root, user) = (crate::config::game_root(), crate::config::game_user());
    let mut game = nwn_bake::game::open(&nwn_bake::game::GameOptions { root, user, haks, tlk })?;
    if std::env::var_os("LS_BLANK_ROWS").is_none() {
        rows_as_the_game_counts(&mut game.data);
    }
    Ok(game)
}

/// The tables whose rows an area's objects name by number (`Appearance`): placeables, doors and creatures.
const APPEARANCE_TABLES: [&str; 4] = ["placeables", "genericdoors", "doortypes", "appearance"];

/// Lays [`APPEARANCE_TABLES`] without their blank lines over the game, where the winning copy has any between its rows. The game
/// skips a blank (or blank but for spaces) line when it numbers a table's rows; Moonglow's reader counts it as an empty row, so
/// every row after it was one number off: an import's placeables drew another row's model, and the Place panel wrote rows the
/// game reads as the next one. (Checked in the game client of 2025-10-06: a placeables.2da with a blank line after row 1 and one of spaces and a tab
/// after row 2 read rows 0-3 as its four models, `Get2DARowCount` 4.) `LS_BLANK_ROWS` keeps the old count, to compare.
pub(crate) fn rows_as_the_game_counts(game: &mut GameData) {
    let mut layer = mg_resman::MemContainer::new();
    let mut any = false;
    for name in APPEARANCE_TABLES {
        let key = mg_resman::ResKey::parse(name, ResType::TWODA).expect("a valid resref");
        if let Ok(bytes) = game.resman.get(&key)
            && let Some(table) = without_blank_rows(&bytes)
        {
            layer.insert(key, table);
            any = true;
        }
    }
    if any {
        game.resman.add(mg_resman::priority::TEMP, "2da rows as the game counts them", mg_resman::LayerClass::Directory, layer);
        game.invalidate();
    }
}

/// 2DA text `bytes` without the blank lines between its rows (the ones before its column names stay), or None when it has none
/// or isn't a 2DA.
fn without_blank_rows(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut lines = bytes.split_inclusive(|&b| b == b'\n');
    let signature = lines.next().filter(|l| l.trim_ascii() == b"2DA V2.0")?;
    // The head: the signature, any blank lines and `DEFAULT:`, and the column names.
    let mut head = signature.len();
    for line in lines.by_ref() {
        head += line.len();
        let text = line.trim_ascii();
        if !text.is_empty() && !text.starts_with(b"DEFAULT:") {
            break;
        }
    }
    let rows: Vec<&[u8]> = lines.collect();
    // (Blank lines after the last row are no rows to either reader.)
    let last = rows.iter().rposition(|l| !l.trim_ascii().is_empty())?;
    if !rows[..last].iter().any(|l| l.trim_ascii().is_empty()) {
        return None;
    }
    let mut out = bytes[..head].to_vec();
    for line in rows.iter().filter(|l| !l.trim_ascii().is_empty()) {
        out.extend_from_slice(line);
    }
    Some(out)
}

/// The game install and user folder the Landscaper uses, as `--root`, `--user` or the game's own rule find them, without opening
/// the game (the same rule as `nwn_bake::game::open`).
pub fn game_folders() -> (Option<std::path::PathBuf>, Option<std::path::PathBuf>) {
    let given = crate::config::game_user();
    match crate::config::game_root() {
        Some(root) => (Some(root), given.or_else(mg_resman::GameInstall::detect_user_dir)),
        None => {
            let detected = mg_resman::GameInstall::detect();
            (detected.as_ref().map(|g| g.root.clone()), given.or_else(|| detected.and_then(|g| g.user_dir)))
        }
    }
}

/// A placeable as the Place and Scatter panels offer it: placeables.2da's row, its name (the talk table's, else its label), its
/// model and where the model comes from.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Placeable {
    /// Its row in placeables.2da; None: no placeable of the game's, so it can only be baked (buildings.rs).
    pub row: Option<usize>,
    /// The row's `Label` column.
    pub label: String,
    /// The name shown for it.
    pub name: String,
    /// Its model's resref, lower case.
    pub model: String,
    /// The hak its model is in, `game` for the game's own files (its data, `override/`, `development/`), `buildings` for one cut
    /// out of the game's tiles, None when there is no such model (it can't be drawn or baked).
    pub source: Option<String>,
    /// The light the game hangs on it, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lamp: Option<Lamp>,
}

/// The light the game hangs on a placeable by its placeables.2da row (`LightColor`, `LightOffsetX` to `Z`), in every state. The
/// client draws a star there.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Lamp {
    /// Its colour (lightcolor.2da), 1 the full light; some rows go over.
    pub color: [f32; 3],
    /// Its place in the model (m): x east, y north, z up.
    pub at: [f32; 3],
}

/// The [`Lamp`] of placeables.2da row `row`; None when it has none, or a black one.
pub fn lamp_of(game: &GameData, row: usize) -> Option<Lamp> {
    let t = game.table("placeables").ok()?;
    let light: usize = t.get(row, "LightColor")?.trim().parse().ok()?;
    let colors = game.table("lightcolor").ok()?;
    let number = |v: Option<&str>| v.and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
    let color = ["RED", "GREEN", "BLUE"].map(|c| number(colors.get(light, c)));
    let at = ["LightOffsetX", "LightOffsetY", "LightOffsetZ"].map(|c| number(t.get(row, c)));
    color.iter().any(|&c| c > 0.0).then_some(Lamp { color, at })
}

/// placeables.2da's rows with a model, from the haks' table when they have one, each with its model's [`Placeable::source`]. Read
/// once per game: 21,201 rows with a module's haks.
pub fn placeables(game: &GameData) -> Result<Arc<Vec<Placeable>>> {
    static KEPT: Mutex<Vec<(usize, Arc<Vec<Placeable>>)>> = Mutex::new(Vec::new());
    let key = game_key(game);
    if let Some((_, l)) = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(k, _)| *k == key) {
        return Ok(l.clone());
    }
    let mut sources: HashMap<String, Option<String>> = HashMap::new();
    let list: Vec<Placeable> = nwn_bake::placeables(game)?
        .into_iter()
        .map(|p| {
            let source = sources.entry(p.model.clone()).or_insert_with(|| source_of(game, &p.model)).clone();
            Placeable { row: Some(p.row), label: p.label, name: p.name, model: p.model, source, lamp: lamp_of(game, p.row) }
        })
        .chain(crate::buildings::list(game).map(|(model, name)| Placeable {
            row: None,
            label: "Building".into(),
            name: name.into(),
            model,
            source: Some(crate::buildings::SOURCE.into()),
            lamp: None,
        }))
        .collect();
    let list = Arc::new(list);
    KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((key, list.clone()));
    Ok(list)
}

/// The textures the game and its haks have (TGA and DDS), by name: lower case, each once, in order. Read once for each game.
pub fn texture_names(game: &GameData) -> Arc<Vec<String>> {
    static KEPT: Mutex<Vec<(usize, Arc<Vec<String>>)>> = Mutex::new(Vec::new());
    let key = game_key(game);
    if let Some((_, l)) = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(k, _)| *k == key) {
        return l.clone();
    }
    let mut names: Vec<String> =
        [ResType::TGA, ResType::DDS].iter().flat_map(|&t| game.resman.list(t)).map(|r| r.to_string().to_ascii_lowercase()).collect();
    names.sort_unstable();
    names.dedup();
    let names = Arc::new(names);
    KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((key, names.clone()));
    names
}

/// Whether texture `name` could be a surface's, by the game's naming: portraits (`po_`), icons (`is_`, `ife_`…), the
/// interface's pictures, effects and a tileset's sky reflections (`_env`, `_ref`) are not, and only clutter a picker of what to
/// build with.
pub fn surface_texture(name: &str) -> bool {
    const NOT: [&str; 13] = ["po_", "is_", "iss_", "ife_", "ir_", "gui", "gu_", "ctl_", "pnl_", "fx", "pdag_", "dag_", "c_"];
    !NOT.iter().any(|p| name.starts_with(p)) && !name.contains("_env") && !name.contains("_ref")
}

/// Whether texture `name` is a cut-out picture: from a tenth to nine tenths of it see-through. Read once for each game.
pub fn cut_out(game: &GameData, name: &str) -> bool {
    type Kept = HashMap<(usize, String), bool>;
    static KEPT: std::sync::LazyLock<Mutex<Kept>> = std::sync::LazyLock::new(Mutex::default);
    let key = (game_key(game), name.to_string());
    if let Some(known) = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
        return *known;
    }
    let cut = nwn_bake::texture::rgba(game, name).is_ok_and(|t| {
        let texels = t.data.as_chunks::<4>().0;
        let clear = texels.iter().filter(|p| p[3] < 128).count();
        (texels.len() / 10..=texels.len() * 9 / 10).contains(&clear)
    });
    KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, cut);
    cut
}

/// The game's and haks' surface textures ([`surface_texture`]) whose names hold `q` (letters, digits and _; case aside), those
/// starting with it first, at most `limit`: `[{ name, source }]`, `source` the hak's name or `game`. `cut_out_only`: only pictures with
/// see-through gaps ([`cut_out`]), as a hedge's leaves need.
pub fn search_textures(game: &GameData, q: &str, limit: usize, cut_out_only: bool) -> Vec<serde_json::Value> {
    let q = q.trim().to_ascii_lowercase();
    let names = texture_names(game);
    let (first, rest): (Vec<&String>, Vec<&String>) =
        names.iter().filter(|n| n.contains(&q) && surface_texture(n)).partition(|n| n.starts_with(&q));
    first
        .into_iter()
        .chain(rest)
        .filter(|n| !cut_out_only || cut_out(game, n))
        .take(limit)
        .map(|n| {
            let origin = mg_core::ResRef::cut(n)
                .and_then(|r| [ResType::DDS, ResType::TGA].iter().find_map(|&t| game.resman.origin(&mg_resman::ResKey::new(r, t))));
            serde_json::json!({ "name": n, "source": origin.map_or_else(|| "game".to_string(), source_name) })
        })
        .collect()
}

/// One of [`hak_textures`]: its name and its hak's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HakTexture {
    /// The texture.
    pub name: String,
    /// The hak it comes from.
    pub hak: String,
}

/// The haks' own surface textures ([`surface_texture`]), by name: what a builder may add to the texture library. A map that goes
/// with another picture (`<name>_n`, its normal map; `_s`, `_r`, `_h`, `_i` likewise) is left out. Read once for each game.
pub fn hak_textures(game: &GameData) -> Arc<Vec<HakTexture>> {
    type Kept = Vec<(usize, Arc<Vec<HakTexture>>)>;
    static KEPT: Mutex<Kept> = Mutex::new(Vec::new());
    let key = game_key(game);
    if let Some((_, l)) = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(k, _)| *k == key) {
        return l.clone();
    }
    let names = texture_names(game);
    let list: Vec<HakTexture> = names
        .iter()
        .filter(|n| surface_texture(n) && !is_map_of(n, |base| names.binary_search_by(|x| x.as_str().cmp(base)).is_ok()))
        .filter_map(|n| {
            let r = mg_core::ResRef::cut(n)?;
            let label = [ResType::DDS, ResType::TGA].iter().find_map(|&t| game.resman.origin(&mg_resman::ResKey::new(r, t)))?;
            Some(HakTexture { name: n.clone(), hak: label.strip_prefix("hak:")?.to_ascii_lowercase() })
        })
        .collect();
    let list = Arc::new(list);
    KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((key, list.clone()));
    list
}

/// Whether texture `name` is another's map: that one's name, which `there` knows, and `_n`, `_s`, `_r`, `_h` or `_i`.
fn is_map_of(name: &str, there: impl Fn(&str) -> bool) -> bool {
    ["_n", "_s", "_r", "_h", "_i"].iter().any(|t| name.strip_suffix(t).is_some_and(&there))
}

/// Where model `model` comes from: the hak's name, `game`, or None when no layer has it.
fn source_of(game: &GameData, model: &str) -> Option<String> {
    let r = mg_core::ResRef::cut(model)?;
    let label = game.resman.origin(&mg_resman::ResKey::new(r, ResType::MDL))?;
    Some(source_name(label))
}

/// A resource manager layer's label as a source: `hak:<name>` is the hak, anything else (the game's keys, `override/`,
/// `development/`, the workshop) is the game's own.
fn source_name(label: &str) -> String {
    label.strip_prefix("hak:").map_or_else(|| "game".to_string(), str::to_ascii_lowercase)
}

/// A model as the editor shows and places it: nwn-bake's flattened model plus what an import adds to the things it finds standing
/// on a tile. Written to and read from an import's `obj_<xxyy>*.json` in exactly the format these files had when the two fields
/// were part of `nwn_bake::Flat` (the model's fields, then `decal` when there is one, then `fixed` when it is set). Read through
/// [`FlatFile`], not `flatten`: serde buffers a flattened struct whole before reading it, about three times slower on a large model.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(from = "FlatFile")]
pub struct Flat {
    /// The model's triangles, as nwn-bake flattens them.
    #[serde(flatten, serialize_with = "mesh_as_stored")]
    pub mesh: nwn_bake::Flat,
    /// An imported thing's patch of ground (the earth under a tree), drawn on the ground wherever it stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decal: Option<Decal>,
    /// Imported cliffs and blocked ground: fixed to their tile, heights their own (not set on the ground when touched).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
    /// A fixed part's footprint triangles' corners' ground heights as imported, one a triangle: an export blocks less where the
    /// ground has been raised over them since. Empty in an import made before it was kept ([`crate::import::as_imported`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footprint_ground: Vec<[f32; 3]>,
    /// Each group's self-illumination colour (the model's `selfillumcolor`), so a glowing mesh still glows when baked; empty
    /// when no group glows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub glow: Vec<[f32; 3]>,
    /// Each corner's normal ([`normals_of`]), one a position, so a baked copy shades as the model does; empty when the model has
    /// none to give (an import's things). Neither written nor read, so the editor's `/api/model` answer and the imports' files stay
    /// as they were.
    #[serde(skip)]
    pub normals: Vec<[f32; 3]>,
    /// How much moss grows at each corner (0 to 1), one a position: a dry-stone wall's (wall.rs). Empty: none. Not written, as the
    /// normals.
    #[serde(skip)]
    pub moss: Vec<f32>,
    /// How much soil its foot has at each corner of a wall, and the corner's height (m) over the ground, one a position. Empty: none.
    /// Not written either.
    #[serde(skip)]
    pub soil: Vec<[f32; 2]>,
    /// How much brighter (percent) each group's texture is drawn than its picture, below 0 darker: a wall's. Empty: none. Not written
    /// either.
    #[serde(skip)]
    pub tones: Vec<i16>,
    /// What the model throws off ([`effects_of`]: a torch's flame, a fountain's spray). Empty: none. Not written either; `/api/model`
    /// adds it.
    #[serde(skip)]
    pub effects: Vec<Effect>,
    /// A fence cut from tiles ([`crate::buildings`]): its footprint is thinner than the walkmesh's samples are apart, so it blocks
    /// every face it touches, as a wall's does. Not written either.
    #[serde(skip)]
    pub thin: bool,
    /// A building's doors ([`crate::buildings`]): where each of its tiles' tileset puts one (`[TILE<n>DOOR<d>]`), in the
    /// building's own metres, and the bearing it hangs at (radians). The editor levels the ground under a building at the height
    /// of the ground at its door, so the door is flush with it. Empty: none. Not written either; `/api/model` adds it.
    #[serde(skip)]
    pub doors: Vec<[f32; 4]>,
}

/// A particle emitter of a model: the game draws its particles, a flattened model (and so a baked copy) has none.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Effect {
    /// Its texture (`fxpa_flame01`), lower case: what it looks like.
    pub texture: String,
    /// Where it is on the model at rest (m).
    pub at: [f32; 3],
    /// How it throws its particles, for the editor to draw them.
    pub emitter: Emitter,
    /// The [`STATES`] of a placeable it runs in.
    pub states: Vec<&'static str>,
}

/// An emitter's settings as they run ([`effects_of`]), in the units the client uses them in (its `PartEmitter`, `Particle` and
/// `FountainEmitter`; the names are the model format's). A setting an animation keys is its average over that animation.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Emitter {
    /// `Fountain`, `Single` or `Lightning`.
    pub update: String,
    /// How a particle's square faces: `Normal`, `Linked`, `Motion_Blur`, `Aligned_to_World_Z`, `Billboard_to_World_Z`...
    pub render: String,
    /// `Normal`, `Punch-Through`; anything else adds its light (`Lighten`).
    pub blend: String,
    /// The emitter's own x axis on the model at rest.
    pub x: [f32; 3],
    /// Its own z axis: the way the particles go.
    pub z: [f32; 3],
    /// Particles a second.
    pub rate: f32,
    /// How long a particle lives (s); below 0 for ever.
    pub life: f32,
    /// A particle's speed (m/s), and the most it is faster or slower.
    pub velocity: [f32; 2],
    /// The full angle of the cone they leave in (radians).
    pub spread: f32,
    /// How they fall: so many times the earth's 9.81 m/s², below 0 up.
    pub mass: f32,
    /// How fast a particle's square turns (radians a second).
    pub spin: f32,
    /// The rectangle they start in, along the emitter's x and y (m).
    pub area: [f32; 2],
    /// A square's width at birth and at death, then its height (m).
    pub size: [f32; 4],
    /// Its colour at birth and at death (0 to 1).
    pub color: [[f32; 3]; 2],
    /// Its opacity at birth and at death.
    pub alpha: [f32; 2],
    /// The pictures in the texture, across and down.
    pub grid: [u32; 2],
    /// The first and the last picture shown, counted along the rows from the top.
    pub frames: [f32; 2],
    /// Pictures a second.
    pub fps: f32,
    /// Whether a particle starts at any of the pictures, not the first.
    pub random: bool,
    /// How far behind a `Motion_Blur` square's tail is (s).
    pub blur: f32,
    /// Whether the area's light colours the particles.
    pub tinted: bool,
    /// Whether they fly to a target instead (`p2p`).
    pub p2p: bool,
    /// Whether they are models (`chunkName`), not squares.
    pub chunk: bool,
}

/// Writes a mesh as `obj_*.json` files and the editor have it: without `materials`, which nothing here reads.
fn mesh_as_stored<S: serde::Serializer>(mesh: &nwn_bake::Flat, to: S) -> Result<S::Ok, S::Error> {
    #[derive(serde::Serialize)]
    struct Stored<'a> {
        positions: &'a [[f32; 3]],
        uvs: &'a [[f32; 2]],
        groups: &'a [(String, usize, usize)],
        transparency: &'a [u32],
        footprint: &'a [[[f32; 2]; 3]],
        min: [f32; 3],
        max: [f32; 3],
    }
    let nwn_bake::Flat { positions, uvs, groups, materials: _, transparency, footprint, min, max } = mesh;
    serde::Serialize::serialize(&Stored { positions, uvs, groups, transparency, footprint, min: *min, max: *max }, to)
}

/// An `obj_*.json` file as read: every field of `nwn_bake::Flat` but `materials`, and the four of [`Flat`] it keeps. (A field added to `nwn_bake::Flat` stops
/// the conversion below from compiling, so it cannot be left out here.)
#[derive(serde::Deserialize)]
struct FlatFile {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    groups: Vec<(String, usize, usize)>,
    transparency: Vec<u32>,
    footprint: Vec<[[f32; 2]; 3]>,
    min: [f32; 3],
    max: [f32; 3],
    #[serde(default)]
    decal: Option<Decal>,
    #[serde(default)]
    fixed: bool,
    #[serde(default)]
    footprint_ground: Vec<[f32; 3]>,
    #[serde(default)]
    glow: Vec<[f32; 3]>,
}

impl From<FlatFile> for Flat {
    fn from(f: FlatFile) -> Self {
        let FlatFile { positions, uvs, mut groups, transparency, footprint, min, max, decal, fixed, footprint_ground, glow } = f;
        // (An import before 0.8.3 kept texture names past 16 characters: cut, as nwn-bake cuts them now and the game finds them.)
        for g in &mut groups {
            g.0 = nwn_bake::texture::game_name(&g.0);
        }
        Flat {
            mesh: nwn_bake::Flat { positions, uvs, groups, materials: Vec::new(), transparency, footprint, min, max },
            decal,
            fixed,
            footprint_ground,
            glow,
            normals: Vec::new(),
            moss: Vec::new(),
            soil: Vec::new(),
            tones: Vec::new(),
            effects: Vec::new(),
            thin: false,
            doors: Vec::new(),
        }
    }
}

impl From<nwn_bake::Flat> for Flat {
    fn from(mut mesh: nwn_bake::Flat) -> Self {
        // (Unused here, and out of step once a model's groups are cut or added to.)
        mesh.materials = Vec::new();
        Flat {
            mesh,
            decal: None,
            fixed: false,
            footprint_ground: Vec::new(),
            glow: Vec::new(),
            normals: Vec::new(),
            moss: Vec::new(),
            soil: Vec::new(),
            tones: Vec::new(),
            effects: Vec::new(),
            thin: false,
            doors: Vec::new(),
        }
    }
}

/// The average of a controller's first `N` columns over an animation of `length` seconds, its keys joined by straight lines; the first
/// and the last key hold to the ends.
fn average<const N: usize>(c: &mg_mdl::Controller, length: f32) -> Option<[f32; N]> {
    if c.columns < N || c.times.is_empty() || c.values.len() < c.times.len() * c.columns {
        return None;
    }
    let row = |i: usize| -> [f32; N] { std::array::from_fn(|k| c.row(i)[k]) };
    let last = c.times.len() - 1;
    let (mut sum, mut time) = ([0.0; N], 0.0);
    let mut add = |a: [f32; N], b: [f32; N], dt: f32| {
        let dt = dt.max(0.0);
        time += dt;
        for k in 0..N {
            sum[k] += (a[k] + b[k]) / 2.0 * dt;
        }
    };
    add(row(0), row(0), c.times[0]);
    for i in 0..last {
        add(row(i), row(i + 1), c.times[i + 1] - c.times[i]);
    }
    add(row(last), row(last), length - c.times[last]);
    Some(if time > 0.0 { sum.map(|s| s / time) } else { row(0) })
}

/// The state of a static placeable: the game plays none of its animations, so its emitters run as they are made.
pub const STILL: &str = "still";

/// The states of a placeable an effect may run in: the animation the game plays for it, or none ([`STILL`]).
const STATES: [&str; 6] = ["default", "on", "open", "close", "off", STILL];

/// The particle emitters of `model` that run in the game, each where it is at rest. Left out: one with no texture (it shows nothing), and
/// one that waits for an event (most placeables have the dust they break into). A torch's flame may be keyed only while `on`: placed in
/// another state, it doesn't burn.
pub fn effects_of(model: &mg_mdl::Model) -> Vec<Effect> {
    let pose = nwn_bake::rest_pose(model);
    let emits = |(i, node): (usize, &mg_mdl::Node)| {
        let mg_mdl::NodeKind::Emitter(e) = &node.kind else { return None };
        let texture = e.texture.as_deref().filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("null"))?;
        // (its settings in animation `anim`: the controllers it keys there, and how long it is)
        let keyed = |anim: &str| {
            let a = model.animations.iter().find(|a| a.name.eq_ignore_ascii_case(anim))?;
            let n = a.nodes.iter().find(|n| n.name.eq_ignore_ascii_case(&node.name))?;
            Some((&n.controllers[..], a.length))
        };
        let rates = |of: Option<(&[mg_mdl::Controller], f32)>| {
            of.and_then(|(c, _)| c.iter().find(|c| c.name == "birthrate")).map(|c| c.values.clone())
        };
        // (under 1 particle a second the client makes none)
        let runs = |rates: Option<Vec<f32>>| {
            let single = e.update.eq_ignore_ascii_case("single");
            !e.update.eq_ignore_ascii_case("explosion") && (single || rates.is_some_and(|r| r.iter().any(|r| *r >= 1.0)))
        };
        let made = node.value("birthrate").map(<[f32]>::to_vec);
        let runs_in = |state: &str| runs(rates(keyed(state)).or_else(|| made.clone()));
        let states: Vec<&'static str> = STATES.into_iter().filter(|s| runs_in(s)).collect();
        let playing = keyed(states.first()?);
        let at = pose[i];
        Some(Effect {
            texture: texture.to_ascii_lowercase(),
            at: at.w_axis.truncate().to_array(),
            emitter: emitter_of(node, e, playing, &at),
            states,
        })
    };
    model.nodes.iter().enumerate().filter_map(emits).collect()
}

/// The settings of emitter `e` of `node`, standing at `at`, while the animation `playing` (what it keys of the node, and its length) runs.
fn emitter_of(node: &mg_mdl::Node, e: &mg_mdl::Emitter, playing: Option<(&[mg_mdl::Controller], f32)>, at: &glam::Mat4) -> Emitter {
    fn setting<const N: usize>(node: &mg_mdl::Node, playing: Option<(&[mg_mdl::Controller], f32)>, name: &str) -> [f32; N] {
        let keyed = playing.and_then(|(c, length)| average(c.iter().find(|c| c.name == name)?, length));
        let v = keyed.or_else(|| node.controllers.iter().find(|c| c.name == name).and_then(|c| average(c, 0.0))).unwrap_or([0.0; N]);
        // (a model's NaN would not be JSON)
        v.map(|v| if v.is_finite() { v } else { 0.0 })
    }
    let one = |name: &str| setting::<1>(node, playing, name)[0];
    let two = |a: &str, b: &str| [one(a), one(b)];
    let color = |name: &str| setting::<3>(node, playing, name).map(|v| v.clamp(0.0, 1.0));
    let axis = |v: glam::Vec4| v.truncate().normalize_or_zero().to_array();
    let [width, wide] = two("sizestart", "sizeend");
    // (no height given: square)
    let [height, high] = match two("sizestart_y", "sizeend_y") {
        [0.0, 0.0] => [width, wide],
        h => h,
    };
    Emitter {
        update: e.update.clone(),
        render: e.render.clone(),
        blend: e.blend.clone(),
        x: axis(at.x_axis),
        z: axis(at.z_axis),
        rate: one("birthrate"),
        life: one("lifeexp"),
        velocity: two("velocity", "randvel"),
        spread: one("spread"),
        mass: one("mass"),
        spin: one("particlerot"),
        // (xsize and ysize are in centimetres)
        area: two("xsize", "ysize").map(|v| v / 100.0),
        size: [width, wide, height, high],
        color: [color("colorstart"), color("colorend")],
        alpha: two("alphastart", "alphaend").map(|v| v.clamp(0.0, 1.0)),
        grid: [e.xgrid.max(1), e.ygrid.max(1)],
        frames: two("framestart", "frameend"),
        fps: one("fps"),
        random: e.flags & 0x20 != 0,
        blur: one("blurlength"),
        tinted: e.flags & 0x8 != 0,
        p2p: e.flags & 0x1 != 0,
        chunk: e.chunk.as_deref().is_some_and(|c| !c.is_empty() && !c.eq_ignore_ascii_case("null")),
    }
}

/// The self-illumination colour of each of `groups` (nwn-bake's: one a drawn, textured mesh, in node order) in `model`, the
/// model they were flattened from; empty when none glows, or when the meshes don't line up with the groups (then nothing glows
/// rather than the wrong mesh).
pub fn glow_of(model: &mg_mdl::Model, groups: &[(String, usize, usize)]) -> Vec<[f32; 3]> {
    let mut glow = Vec::with_capacity(groups.len());
    for node in &model.nodes {
        let Some(mesh) = node.mesh() else { continue };
        // (nwn-bake's choice of meshes: drawn, with vertices, a texture, and at least one triangle)
        let Some(texture) = mesh.textures[0].as_deref().filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("null")) else { continue };
        if !mesh.render || mesh.vertices.is_empty() {
            continue;
        }
        let count = mesh.triangles().count();
        if count == 0 {
            continue;
        }
        match groups.get(glow.len()) {
            Some((t, _, n)) if t.eq_ignore_ascii_case(texture) && *n == count => {}
            _ => return Vec::new(),
        }
        let c = node.value("selfillumcolor").filter(|v| v.len() >= 3).map_or([0.0; 3], |v| [v[0], v[1], v[2]]);
        glow.push(c.map(|x| x.clamp(0.0, 1.0)));
    }
    if glow.len() != groups.len() || glow.iter().all(|c| *c == [0.0; 3]) {
        return Vec::new();
    }
    glow
}

/// Each corner's normal for `flat`, flattened from `model` by nwn-bake: the meshes' own normals (stored, or from their smoothing
/// groups), turned with their nodes at rest, in nwn-bake's order (drawn, textured meshes, their triangles' corners). Empty when the
/// meshes don't line up with the groups, or one has no normal a vertex: then the copy keeps a flat normal a face.
pub fn normals_of(model: &mg_mdl::Model, flat: &nwn_bake::Flat) -> Vec<[f32; 3]> {
    let pose = nwn_bake::rest_pose(model);
    let (mut out, mut group) = (Vec::with_capacity(flat.positions.len()), 0);
    for (i, node) in model.nodes.iter().enumerate() {
        let Some(mesh) = node.mesh() else { continue };
        // (nwn-bake's choice of meshes, as glow_of)
        let Some(texture) = mesh.textures[0].as_deref().filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("null")) else { continue };
        if !mesh.render || mesh.vertices.is_empty() {
            continue;
        }
        let count = mesh.triangles().count();
        if count == 0 {
            continue;
        }
        match flat.groups.get(group) {
            Some((t, _, n)) if t.eq_ignore_ascii_case(texture) && *n == count && mesh.normals.len() >= mesh.vertices.len() => {}
            _ => return Vec::new(),
        }
        group += 1;
        for t in mesh.triangles() {
            for v in t {
                let n = mesh.normals.get(v as usize).copied().unwrap_or_default();
                out.push(pose[i].transform_vector3(glam::Vec3::from_array(n)).normalize_or_zero().to_array());
            }
        }
    }
    if group != flat.groups.len() || out.len() != flat.positions.len() {
        return Vec::new();
    }
    out
}

impl std::ops::Deref for Flat {
    type Target = nwn_bake::Flat;
    fn deref(&self) -> &nwn_bake::Flat {
        &self.mesh
    }
}

impl std::ops::DerefMut for Flat {
    fn deref_mut(&mut self) -> &mut nwn_bake::Flat {
        &mut self.mesh
    }
}

/// A picture laid on the ground under a model: `file` (in its import's folder, rows from the south) over `rect` (x0, y0, x1, y1,
/// metres about the model's origin).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Decal {
    /// The picture's file, in its import's folder.
    pub file: String,
    /// Where it lies: x0, y0, x1, y1 (m, about the model's origin).
    pub rect: [f32; 4],
}

/// Whether the game draws texture `name`'s surface over what is behind it (its material's `sample_framebuffer`): a shade or haze its
/// shader works out from the screen. Drawn as a plain texture it is a solid block.
pub(crate) fn reads_screen(game: &GameData, name: &str) -> bool {
    game.resman.get_named(name, ResType::MTR).is_ok_and(|d| mg_image::mtr::Mtr::parse(&d).sample_framebuffer > 0)
}

/// `f` without the groups whose texture is `hidden`, and its box round what is left; as it was when none is, or all are.
pub(crate) fn seen(f: &Arc<Flat>, hidden: impl Fn(&str) -> bool) -> Arc<Flat> {
    let keep: Vec<bool> = f.groups.iter().map(|(t, ..)| !hidden(t)).collect();
    if keep.iter().all(|k| *k) || !keep.contains(&true) {
        return f.clone();
    }
    let mut out = Flat::clone(f);
    let corners: Vec<usize> =
        f.groups.iter().zip(&keep).filter(|(_, k)| **k).flat_map(|((_, first, count), _)| first * 3..(first + count) * 3).collect();
    fn of<T: Copy>(v: &mut Vec<T>, corners: &[usize], all: usize) {
        if v.len() == all {
            *v = corners.iter().map(|c| v[*c]).collect();
        }
    }
    let all = f.positions.len();
    of(&mut out.normals, &corners, all);
    of(&mut out.mesh.uvs, &corners, all);
    of(&mut out.mesh.positions, &corners, all);
    let mut first = 0;
    for (g, _) in out.mesh.groups.iter_mut().zip(&keep).filter(|(_, k)| **k) {
        g.1 = first;
        first += g.2;
    }
    let kept = |k: &mut std::slice::Iter<'_, bool>| *k.next().unwrap_or(&true);
    let mut k = keep.iter();
    out.mesh.groups.retain(|_| kept(&mut k));
    let mut k = keep.iter();
    out.mesh.transparency.retain(|_| kept(&mut k));
    let mut k = keep.iter();
    out.glow.retain(|_| kept(&mut k));
    (out.mesh.min, out.mesh.max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in &out.mesh.positions {
        for a in 0..3 {
            out.mesh.min[a] = out.mesh.min[a].min(p[a]);
            out.mesh.max[a] = out.mesh.max[a].max(p[a]);
        }
    }
    Arc::new(out)
}

/// The model `resref`, flattened (cached).
pub fn flat(game: &GameData, resref: &str) -> Result<Arc<Flat>> {
    static CACHE: OnceLock<Mutex<HashMap<(usize, String), Arc<Flat>>>> = OnceLock::new();
    let key = resref.to_ascii_lowercase();
    // An imported tile's standing things (`@import:<name>:<xxyy>`) belong to a person's workspace and change when they re-import or
    // lose the area: read from their folder each time, never shared between requests (two people can each have an import of the same
    // name).
    if let Some(rest) = key.strip_prefix(crate::paint::IMPORT) {
        let (name, tile) = rest.split_once(':').with_context(|| format!("bad imported model {key}"))?;
        let path = crate::paint::import_dir(name).join(format!("obj_{tile}.json"));
        return Ok(Arc::new(serde_json::from_slice(&std::fs::read(&path).with_context(|| format!("no imported model {name}:{tile}"))?)?));
    }
    let cache = CACHE.get_or_init(Default::default);
    let kept = (game_key(game), key);
    if let Some(f) = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&kept) {
        return Ok(f.clone());
    }
    if let Some(id) = kept.1.strip_prefix(crate::buildings::PREFIX) {
        let mut f = crate::buildings::flat(game, id)?;
        f.doors = crate::buildings::doors(game, id);
        let f = Arc::new(f);
        cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(kept, f.clone());
        return Ok(f);
    }
    let mut f = Flat::from(nwn_bake::flatten(game, &kept.1)?);
    // (nwn-bake leaves self-illumination and normals out: read again here, cached with the rest)
    if let Ok(data) = game.resman.get_named(&kept.1, ResType::MDL)
        && let Ok(model) = mg_mdl::Model::read(&data)
    {
        f.glow = glow_of(&model, &f.groups);
        f.normals = normals_of(&model, &f.mesh);
        f.effects = effects_of(&model);
    }
    let f = Arc::new(f);
    cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(kept, f.clone());
    Ok(f)
}

/// The game's placeable blueprint (`.utp`) with appearance `row`, else the plainest there is (no scripts, no inventory, no
/// conversation) made into one of that row: its appearance set to `row` and its name and description to the row's (placeables.2da's
/// `StrRef`, else its label). Most of a module's hak placeables have no blueprint of their own, and the first blueprint by name
/// gave a cactus a skeleton's name and scripts. (Its resref, its fields.)
pub fn blueprint(game: &GameData, row: u32) -> Result<(String, mg_gff::Struct)> {
    /// Per game: the first blueprint of each appearance, and the plainest blueprint (fewest of the things above, then by name).
    type Index = (HashMap<u32, String>, Option<(usize, String)>);
    static INDEX: Mutex<Vec<(usize, Arc<Index>)>> = Mutex::new(Vec::new());
    let key = game_key(game);
    let kept = INDEX.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(k, _)| *k == key).map(|(_, i)| i.clone());
    let index = kept.unwrap_or_else(|| {
        let mut by_row = HashMap::new();
        let mut plainest: Option<(usize, String)> = None;
        for r in game.resman.list(ResType::UTP) {
            let name = r.to_string();
            if let Ok(data) = game.resman.get_named(&name, ResType::UTP)
                && let Ok(g) = mg_gff::Gff::read(&data)
                && let Some(a) = g.root.integer("Appearance")
            {
                let fuss = fuss(&g.root);
                if plainest.as_ref().is_none_or(|(f, n)| (fuss, &name) < (*f, n)) {
                    plainest = Some((fuss, name.clone()));
                }
                by_row.entry(a as u32).or_insert(name);
            }
        }
        let index = Arc::new((by_row, plainest));
        INDEX.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((key, index.clone()));
        index
    });
    let (name, exact) = match index.0.get(&row) {
        Some(n) => (n.clone(), true),
        None => (index.1.as_ref().map_or_else(String::new, |(_, n)| n.clone()), false),
    };
    // (A game with no placeable blueprints at all, as the web demo's: an empty one, which the module's placing fills in.)
    let mut s =
        if name.is_empty() { mg_gff::Struct::new(u32::MAX) } else { mg_gff::Gff::read(&game.resman.get_named(&name, ResType::UTP)?)?.root };
    if !exact {
        let v = match s.get("Appearance") {
            Some(mg_gff::Value::Dword(_)) | None => mg_gff::Value::Dword(row),
            Some(mg_gff::Value::Int(_)) => mg_gff::Value::Int(row as i32),
            Some(_) => mg_gff::Value::Dword(row),
        };
        s.set("Appearance", v);
        s.set("LocName", mg_gff::Value::LocString(row_name(game, row as usize)));
        s.set("Description", mg_gff::Value::LocString(mg_core::LocString::default()));
    }
    Ok((name, s))
}

/// How much a blueprint does besides look like its model: its scripts, an inventory, a conversation. The plainest stands in for a
/// placeables.2da row with no blueprint of its own.
fn fuss(s: &mg_gff::Struct) -> usize {
    let scripts =
        s.fields.iter().filter(|f| f.label.as_bytes().starts_with(b"On") && f.value.as_resref().is_some_and(|r| !r.is_empty())).count();
    let conversation = s.resref("Conversation").is_some_and(|r| !r.is_empty());
    scripts + usize::from(s.integer("HasInventory").unwrap_or(0) != 0) + usize::from(conversation)
}

/// placeables.2da row `row`'s name: its `StrRef` (a talk table row), else its label as text.
fn row_name(game: &GameData, row: usize) -> mg_core::LocString {
    let t = game.table("placeables").ok();
    let strref = t.as_ref().and_then(|t| t.get(row, "StrRef")).and_then(|v| v.trim().parse::<u32>().ok());
    match strref {
        Some(r) => mg_core::LocString::from_strref(mg_core::StrRef(r)),
        None => {
            let label = t.as_ref().and_then(|t| t.get(row, "Label")).unwrap_or("").replace('_', " ");
            mg_core::LocString::from_text(mg_core::Language::ENGLISH, mg_core::Gender::Male, label.into_bytes())
        }
    }
}

/// A tileset texture an import copied (exports/*.import/tex), the module's haks' version of it.
pub fn import_texture(name: &str) -> Option<(ResType, Vec<u8>)> {
    let dir = crate::workspace::exports_dir();
    for e in std::fs::read_dir(&dir).ok()?.flatten() {
        let tex = e.path().join("tex");
        if !e.file_name().to_string_lossy().ends_with(".import") || !tex.is_dir() {
            continue;
        }
        for (t, ext) in [(ResType::DDS, "dds"), (ResType::TGA, "tga")] {
            if let Some(d) = import_file(&tex, name, ext) {
                return Some((t, d));
            }
        }
    }
    None
}

/// The file `<name>.<ext>` in an import's `tex` folder, else one whose name cuts to `name` ([`nwn_bake::texture::game_name`]): an
/// import before 0.8.3 wrote textures under names past 16 characters, which the models now name cut.
pub(crate) fn import_file(tex: &std::path::Path, name: &str, ext: &str) -> Option<Vec<u8>> {
    if let Ok(d) = std::fs::read(tex.join(format!("{name}.{ext}"))) {
        return Some(d);
    }
    if name.len() < mg_core::ResRef::MAX_LEN {
        return None;
    }
    std::fs::read_dir(tex).ok()?.flatten().find_map(|e| {
        let f = e.file_name().to_str()?.to_ascii_lowercase();
        let stem = f.strip_suffix(&format!(".{ext}"))?;
        (stem.len() > mg_core::ResRef::MAX_LEN && nwn_bake::texture::game_name(stem).eq_ignore_ascii_case(name))
            .then(|| std::fs::read(e.path()).ok())
            .flatten()
    })
}

/// The door looks the game has: generic doors (`genericdoors.2da`, chosen with `Appearance` 0 and `GenericType_New`) and tile doors
/// (`doortypes.2da`, chosen with `Appearance`): `[{generic, row, name, model}]`.
pub fn door_appearances(game: &GameData) -> Result<Vec<serde_json::Value>> {
    let mut out = Vec::new();
    for (table, generic, model_col, name_col) in
        [("genericdoors", true, "ModelName", "Name"), ("doortypes", false, "Model", "StringRefGame")]
    {
        let Ok(t) = game.table(table) else { continue };
        for row in 0..t.len() {
            let model = t.get(row, model_col).map(str::trim).filter(|m| !m.is_empty() && *m != "****").map(str::to_lowercase);
            if model.is_none() {
                continue;
            }
            let label = t.get(row, "Label").unwrap_or("").to_string();
            let name = t
                .get(row, name_col)
                .and_then(|s| s.parse::<u32>().ok())
                .and_then(|s| game.string(mg_core::StrRef(s)))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| label.clone());
            out.push(serde_json::json!({ "generic": generic, "row": row, "label": label, "name": name, "model": model }));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{Decal, EditorHaks, Flat, STILL, effects_of, import_file, normals_of, surface_texture};
    use crate::config::Haks;

    #[test]
    fn a_surface_the_game_draws_from_the_screen_is_left_out_of_a_model() {
        let mut f = Flat::default();
        f.mesh.positions = (0..9).map(|k| [k as f32, 0.0, if k < 3 { 50.0 } else { 1.0 }]).collect();
        f.mesh.uvs = vec![[0.0; 2]; 9];
        f.mesh.groups = vec![("shade".into(), 0, 1), ("bark".into(), 1, 2)];
        f.mesh.transparency = vec![0, 1];
        let f = std::sync::Arc::new(f);
        let s = super::seen(&f, |t| t == "shade");
        assert_eq!((s.groups.clone(), s.transparency.clone()), (vec![("bark".into(), 0, 2)], vec![1]));
        assert_eq!((s.positions.len(), s.positions[0][0], s.max[2]), (6, 3.0, 1.0));
        assert_eq!(super::seen(&f, |_| false).groups.len(), 2);
    }

    /// A hak replaced on disk as a deployment does (written beside it, then renamed over it) is opened again at the first look
    /// after the interval, not before; one that won't open keeps the game as it was and is tried again at the next look.
    #[test]
    fn a_texture_picker_offers_surfaces_not_portraits_or_icons() {
        for n in ["tin01_plank", "plc_rope01", "tcm02_wood01", "my_hak_planks"] {
            assert!(surface_texture(n), "{n}");
        }
        for n in
            ["po_plc_rope01_m", "is_stoneskn", "ife_woodstride", "c_golstone", "fxpa_rope", "gui_scrollbar", "ttr01__env0", "tm_refl_wood1"]
        {
            assert!(!surface_texture(n), "{n}");
        }
    }

    #[test]
    fn a_map_that_goes_with_a_picture_is_no_texture_of_its_own() {
        let there = |n: &str| n == "road";
        assert!(super::is_map_of("road_n", there) && super::is_map_of("road_s", there));
        assert!(!super::is_map_of("road", there) && !super::is_map_of("wall_n", there) && !super::is_map_of("road_x", there));
    }

    #[test]
    fn a_torchs_flame_is_an_effect_where_it_burns() {
        const FLAME: &str = "  update Fountain\n  render Normal\n  blend Lighten\n  birthrate 5\n  texture FXPA_Flame01\n  \
                             orientation 1 0 0 1.5707964\n  lifeexp 2\n  velocity 0.5\n  randvel 0.1\n  xsize 20\n  ysize 10\n  \
                             sizestart 1\n  sizeend 2\n  alphastart 1\n  alphaend 0.25\n  colorstart 1 0.5 0\n  xgrid 4\n  ygrid 2\n  \
                             frameend 7\n  fps 24\n  random 1\n";
        let node = |kind: &str, name: &str, parent: &str, z: f32, rest: &str| {
            format!("node {kind} {name}\n  parent {parent}\n  position 0 0 {z}\n{rest}endnode\n")
        };
        let emitter = |name: &str, update: &str, rate: i32, texture: &str| {
            node("emitter", name, "top", 0.5, &format!("  update {update}\n  birthrate {rate}\n  texture {texture}\n"))
        };
        let nodes = [
            node("dummy", "top", "t", 2.0, ""),
            node("emitter", "flame", "top", 0.5, FLAME),
            emitter("none", "Fountain", 5, "null"),
            emitter("dust", "Fountain", 0, "fxpa_smoke01"),
            emitter("burst", "Explosion", 9, "fxpa_smoke01"),
            emitter("switched", "Fountain", -4, "fxpa_cndl01"),
        ];
        let on = "newanim on t\n  length 1\n  transtime 0\n  animroot t\nnode dummy t\n  parent null\nendnode\n\
                  node emitter switched\n  parent t\n  birthratekey 1\n    0 6\n  endlist\n  \
                  sizestartkey 2\n    0 1\n    0.5 3\n  endlist\nendnode\ndoneanim on t\n";
        let text = format!(
            "newmodel t\nsetsupermodel t null\nbeginmodelgeom t\nnode dummy t\n  parent null\nendnode\n{}endmodelgeom t\n{on}donemodel t\n",
            nodes.concat()
        );
        let model = mg_mdl::Model::read(text.as_bytes()).unwrap();
        let effects = effects_of(&model);
        assert_eq!(
            effects.iter().map(|e| (&*e.texture, e.at)).collect::<Vec<_>>(),
            [("fxpa_flame01", [0.0, 0.0, 2.5]), ("fxpa_cndl01", [0.0, 0.0, 2.5])]
        );
        assert_eq!(effects[0].states, ["default", "on", "open", "close", "off", STILL], "whatever its state");
        assert_eq!(effects[1].states, ["on"], "only while it is switched on");
        let (flame, switched) = (&effects[0].emitter, &effects[1].emitter);
        assert_eq!((&*flame.update, &*flame.blend, flame.rate, flame.life), ("Fountain", "Lighten", 5.0, 2.0));
        assert!((glam::Vec3::from(flame.z) - glam::Vec3::NEG_Y).length() < 1e-5, "it throws where it is turned: {:?}", flame.z);
        assert_eq!((flame.velocity, flame.area), ([0.5, 0.1], [0.2, 0.1]), "its area in metres");
        assert_eq!(flame.size, [1.0, 2.0, 1.0, 2.0], "square, with no height given");
        assert_eq!((flame.color[0], flame.alpha), ([1.0, 0.5, 0.0], [1.0, 0.25]));
        assert_eq!((flame.grid, flame.frames, flame.fps, flame.random), ([4, 2], [0.0, 7.0], 24.0, true));
        assert_eq!((switched.rate, switched.size[0]), (6.0, 2.5), "as `on` keys them: the size on average over its second");
    }

    #[test]
    fn a_hak_replaced_on_disk_is_opened_again_at_the_next_look() {
        use std::time::{Duration, Instant};
        let dir = std::env::temp_dir().join(format!("ls-hak-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hak = dir.join("mine.hak");
        let replace = |text: &str| {
            std::fs::write(dir.join(".mine.hak.part"), text).unwrap();
            std::fs::rename(dir.join(".mine.hak.part"), &hak).unwrap();
        };
        replace("one");
        let look = || vec![super::stamp(Some(&hak))];
        let open = || std::fs::read_to_string(&hak).map_err(anyhow::Error::from);
        let start = Instant::now();
        let mut watch = super::Watch { every: Duration::from_secs(30), at: None, seen: Vec::new() };
        watch.saw(look(), start);
        let mut game = open().unwrap();
        let mut refresh = |watch: &mut super::Watch, at: Duration, open: &dyn Fn() -> anyhow::Result<String>| {
            if let Some(again) = watch.refresh(start + at, look, open).unwrap_or(None) {
                game = again;
            }
            game.clone()
        };
        assert_eq!(refresh(&mut watch, Duration::from_secs(31), &open), "one", "unchanged");
        // (A new size: Windows has no inode, and two writes this close can share a modified time.)
        replace("the second");
        assert_eq!(refresh(&mut watch, Duration::from_secs(40), &open), "one", "before the interval");
        let broken = || anyhow::bail!("half written");
        assert_eq!(refresh(&mut watch, Duration::from_secs(61), &broken), "one", "kept when it won't open");
        assert_eq!(refresh(&mut watch, Duration::from_secs(91), &open), "the second", "tried again at the next look");
        assert_eq!(refresh(&mut watch, Duration::from_secs(121), &|| anyhow::bail!("not opened again")), "the second", "seen as it is");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_old_imports_long_texture_names_are_read_as_the_game_finds_them() {
        // An import before 0.8.3: its objects and its copied textures named past 16 characters.
        let obj = r#"{"positions":[],"uvs":[],"groups":[["wsf01_fieldstne44",0,0],["tdm01_rock",0,0]],"transparency":[0,0],
            "footprint":[],"min":[0,0,0],"max":[0,0,0]}"#;
        let f: Flat = serde_json::from_str(obj).unwrap();
        let names: Vec<&str> = f.mesh.groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(names, ["wsf01_fieldstne4", "tdm01_rock"]);
        let tex = std::env::temp_dir().join(format!("ls-old-import-tex-{}", std::process::id()));
        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(tex.join("wsf01_fieldstne44.dds"), b"long").unwrap();
        std::fs::write(tex.join("tdm01_rock.dds"), b"short").unwrap();
        assert_eq!(import_file(&tex, "wsf01_fieldstne4", "dds").as_deref(), Some(&b"long"[..]));
        assert_eq!(import_file(&tex, "tdm01_rock", "dds").as_deref(), Some(&b"short"[..]));
        assert_eq!(import_file(&tex, "wsf01_fieldstne4", "tga"), None);
        let _ = std::fs::remove_dir_all(&tex);
    }

    #[test]
    fn a_model_s_normals_are_turned_with_its_nodes_one_a_corner() {
        // One triangle facing +x in a node turned a quarter round z (so it faces +y in the model), and a second node with no
        // texture, which nwn-bake leaves out.
        let text = "newmodel t\nbeginmodelgeom t\nnode dummy t\n  parent NULL\nendnode\nnode trimesh a\n  parent t\n  \
                    orientation 0 0 1 1.5707964\n  bitmap bark\n  verts 3\n    0 0 0\n    0 1 0\n    0 0 1\n  tverts 1\n    0 0 0\n  \
                    faces 1\n    0 1 2 1 0 0 0 0\nendnode\nnode trimesh b\n  parent t\n  bitmap NULL\n  verts 3\n    0 0 0\n  \
                    1 0 0\n    0 1 0\n  faces 1\n    0 1 2 1 0 0 0 0\nendnode\nendmodelgeom t\ndonemodel t\n";
        let model = mg_mdl::Model::read(text.as_bytes()).unwrap();
        let flat = nwn_bake::Flat { positions: vec![[0.0; 3]; 3], groups: vec![("bark".into(), 0, 1)], ..Default::default() };
        let n = normals_of(&model, &flat);
        assert_eq!(n.len(), 3);
        assert!(n.iter().all(|n| n[0].abs() < 1e-5 && (n[1] - 1.0).abs() < 1e-5 && n[2].abs() < 1e-5), "{n:?}");
        // Groups that don't match the meshes: none, rather than another mesh's.
        let other = nwn_bake::Flat { groups: vec![("leaves".into(), 0, 1)], ..flat };
        assert!(normals_of(&model, &other).is_empty());
    }

    /// Blank lines between rows go, spaces-only and CRLF ones too; the head and a table with none stay as they were.
    #[test]
    fn a_table_loses_the_blank_lines_between_its_rows_only() {
        let t = b"2DA V2.0\nDEFAULT: ****\n\n Label ModelName\n0 A a0\r\n \t\r\n\n1 B b1\n2 C c2\n\n";
        let out = super::without_blank_rows(t).unwrap();
        assert_eq!(out, b"2DA V2.0\nDEFAULT: ****\n\n Label ModelName\n0 A a0\r\n1 B b1\n2 C c2\n");
        assert_eq!(super::without_blank_rows(b"2DA V2.0\n\n Label\n0 A\n1 B\n\n\n"), None, "blank lines at the end only");
        assert_eq!(super::without_blank_rows(b"not a table\n\n0 A\n\n1 B\n"), None);
    }

    /// A game of `layers` (label, files), the first highest, each a placeables.2da (its rows after the header) and models.
    fn small_game(layers: &[(&str, Option<&str>, &[&str])]) -> mg_rules::GameData {
        let mut rm = mg_resman::ResMan::new();
        for (label, table, models) in layers.iter().rev() {
            let mut mem = mg_resman::MemContainer::new();
            if let Some(rows) = table {
                let text = format!("2DA V2.0\n\n   Label StrRef ModelName\n{rows}");
                mem.insert(mg_resman::ResKey::parse("placeables", mg_core::ResType::TWODA).unwrap(), text.into_bytes());
            }
            for m in *models {
                mem.insert(mg_resman::ResKey::parse(m, mg_core::ResType::MDL).unwrap(), b"model".to_vec());
            }
            // (A hak over the game, as `nwn_bake::game::open` stacks them.)
            let (priority, class) = match label.strip_prefix("hak:") {
                Some(_) => (mg_resman::priority::HAK, mg_resman::LayerClass::Erf),
                None => (mg_resman::priority::KEY, mg_resman::LayerClass::Key),
            };
            rm.add(priority, *label, class, mem);
        }
        mg_rules::GameData::new(rm, mg_tlk::Tlk::new(mg_core::Language::ENGLISH))
    }

    #[test]
    fn a_placeables_light_is_its_rows_colour_and_place() {
        let mut mem = mg_resman::MemContainer::new();
        for (name, text) in [
            (
                "placeables",
                "2DA V2.0\n\n Label StrRef ModelName LightColor LightOffsetX LightOffsetY LightOffsetZ\n0 Torch **** plc_j03 1 0.5 -0.25 3\n\
                 1 Rock **** plc_rock **** **** **** ****\n2 Dark **** plc_dark 0 0 0 1\n",
            ),
            ("lightcolor", "2DA V2.0\n\n RED GREEN BLUE LABEL\n0 0 0 0 Black\n1 1.9 1.9 1 PaleYellow\n"),
        ] {
            mem.insert(mg_resman::ResKey::parse(name, mg_core::ResType::TWODA).unwrap(), text.as_bytes().to_vec());
        }
        let mut rm = mg_resman::ResMan::new();
        rm.add(mg_resman::priority::KEY, "key:data/nwn_base", mg_resman::LayerClass::Key, mem);
        let game = mg_rules::GameData::new(rm, mg_tlk::Tlk::new(mg_core::Language::ENGLISH));
        assert_eq!(super::lamp_of(&game, 0), Some(super::Lamp { color: [1.9, 1.9, 1.0], at: [0.5, -0.25, 3.0] }));
        assert_eq!([1, 2, 9].map(|r| super::lamp_of(&game, r)), [None; 3], "none, a black one, no such row");
    }

    /// With a hak's placeables.2da over the game's, its rows are offered (the game's own table is not), each saying where its
    /// model is: the hak, the game, or nowhere.
    #[test]
    fn a_haks_placeables_are_offered_with_where_their_models_are() {
        let game = small_game(&[
            (
                "hak:My_Cacti",
                Some("0 Rock **** plc_rock\n1 Saguaro_cactus **** my_cactus01\n2 Lost **** my_gone\n3 Blank **** ****"),
                &["my_cactus01"],
            ),
            ("key:data/nwn_base", Some("0 Rock **** plc_rock"), &["plc_rock"]),
        ]);
        let list = super::placeables(&game).unwrap();
        let got: Vec<(usize, &str, &str, Option<&str>)> =
            list.iter().map(|p| (p.row.unwrap(), p.name.as_str(), p.model.as_str(), p.source.as_deref())).collect();
        assert_eq!(
            got,
            [(0, "Rock", "plc_rock", Some("game")), (1, "Saguaro_cactus", "my_cactus01", Some("my_cacti")), (2, "Lost", "my_gone", None)]
        );
        // Kept for that game: the same list, not read again.
        assert!(std::sync::Arc::ptr_eq(&list, &super::placeables(&game).unwrap()));
        // Without the hak, the game's own.
        let base = small_game(&[("key:data/nwn_base", Some("0 Rock **** plc_rock"), &["plc_rock"])]);
        assert_eq!(super::placeables(&base).unwrap().iter().map(|p| p.model.as_str()).collect::<Vec<_>>(), ["plc_rock"]);
    }

    /// A placeables.2da row with no blueprint of its own gets the plainest blueprint (not the first by name, which has a script),
    /// with the row's appearance and name.
    #[test]
    fn a_row_without_a_blueprint_gets_the_plainest_named_for_the_row() {
        use mg_gff::Value;
        let utp = |appearance: u32, script: &str| {
            let mut g = mg_gff::Gff::new(*b"UTP ");
            g.root.set("Appearance", Value::Dword(appearance));
            g.root.set("OnUsed", Value::resref(mg_core::ResRef::from_str(script).unwrap()));
            g.root.set("LocName", Value::LocString(mg_core::LocString::from_strref(mg_core::StrRef(14530))));
            g.to_bytes().unwrap()
        };
        let rows: String = (0..4).map(|r| format!("{r} Row_{r} **** plc_{r}\n")).collect::<String>() + "4 Saguaro_cactus **** my_cactus\n";
        let mut game = small_game(&[("key:data/nwn_base", Some(&rows), &[])]);
        let mut mem = mg_resman::MemContainer::new();
        mem.insert(mg_resman::ResKey::parse("a_skeleton", mg_core::ResType::UTP).unwrap(), utp(1, "skel_used"));
        mem.insert(mg_resman::ResKey::parse("z_plain", mg_core::ResType::UTP).unwrap(), utp(2, ""));
        game.resman.add(mg_resman::priority::HAK, "hak:bp", mg_resman::LayerClass::Erf, mem);
        // Its own blueprint, as it is.
        let (name, s) = super::blueprint(&game, 1).unwrap();
        assert_eq!((name.as_str(), s.integer("Appearance")), ("a_skeleton", Some(1)));
        // None of its own: the plain one, made into the row's.
        let (name, s) = super::blueprint(&game, 4).unwrap();
        assert_eq!((name.as_str(), s.integer("Appearance")), ("z_plain", Some(4)));
        let l = s.locstring("LocName").unwrap();
        assert_eq!(l.text(mg_core::Language::ENGLISH, mg_core::Gender::Male).as_deref(), Some("Saguaro cactus"));
        assert!(s.locstring("Description").is_some_and(|d| d.text(mg_core::Language::ENGLISH, mg_core::Gender::Male).is_none()));
    }

    #[test]
    fn a_layer_is_a_hak_or_the_games_own() {
        assert_eq!(super::source_name("hak:L64_Placeables"), "l64_placeables");
        for label in ["key:data/nwn_base.key", "override", "development", "workshop:123"] {
            assert_eq!(super::source_name(label), "game", "{label}");
        }
    }

    /// `--haks` or LANDSCAPER_HAKS wins; `module` reads the checkout; unset, a team server asks its review service (and asks
    /// again while it gives none), else none at all, as before the setting.
    #[test]
    fn the_editors_haks_come_from_the_setting_then_the_review_service() {
        let list = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        let never = || -> Vec<String> { panic!("not asked") };
        let given = super::editor_haks_from(Haks::List(list(&["a", "b"])), true, never, never);
        assert_eq!(given, EditorHaks { list: list(&["a", "b"]), from: "LANDSCAPER_HAKS", settled: true });
        let module = super::editor_haks_from(Haks::Module, true, never, || list(&["m1", "m2"]));
        assert_eq!((module.list, module.settled), (list(&["m1", "m2"]), true));
        let service = super::editor_haks_from(Haks::Unset, true, || list(&["s1"]), never);
        assert_eq!((service.list, service.from, service.settled), (list(&["s1"]), "the review service", true));
        // The service down (or not answering yet): no haks for now, and not settled, so the next call asks again.
        let down = super::editor_haks_from(Haks::Unset, true, Vec::new, never);
        assert_eq!((down.list.len(), down.settled), (0, false));
        let alone = super::editor_haks_from(Haks::Unset, false, never, never);
        assert_eq!((alone.list.len(), alone.settled), (0, true));
    }

    /// `nwn_bake::Flat` as it was before `decal` and `fixed` moved here: the format an import's `obj_*.json` files are in.
    #[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
    struct Before {
        positions: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        groups: Vec<(String, usize, usize)>,
        transparency: Vec<u32>,
        footprint: Vec<[[f32; 2]; 3]>,
        min: [f32; 3],
        max: [f32; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decal: Option<Decal>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fixed: bool,
    }

    fn both(decal: Option<Decal>, fixed: bool) -> (Flat, Before) {
        // Awkward floats on purpose: the flattened field is read through serde's buffer, and must come out bit for bit the same.
        let positions = vec![[0.1, -0.0, 1e-7], [123.456_79, -7.25, 3.402_823_5e38], [1.0 / 3.0, 2.0 / 3.0, -1e-30]];
        let uvs = vec![[0.0, 1.0], [0.333_333_34, 0.999_999_9], [-2.5, 17.125]];
        let groups = vec![("tdm01_rock".to_string(), 0, 1)];
        let footprint = vec![[[0.1, 0.2], [0.3, 0.4], [-0.5, 0.6]]];
        let (min, max) = ([-7.25, -0.0, -1e-30], [123.456_79, 2.0 / 3.0, 3.402_823_5e38]);
        let mesh = nwn_bake::Flat {
            positions: positions.clone(),
            uvs: uvs.clone(),
            groups: groups.clone(),
            materials: Vec::new(),
            transparency: vec![2],
            footprint: footprint.clone(),
            min,
            max,
        };
        let new = Flat {
            mesh,
            decal: decal.clone(),
            fixed,
            footprint_ground: Vec::new(),
            glow: Vec::new(),
            normals: Vec::new(),
            moss: Vec::new(),
            soil: Vec::new(),
            tones: Vec::new(),
            effects: Vec::new(),
            thin: false,
            doors: Vec::new(),
        };
        let old = Before { positions, uvs, groups, transparency: vec![2], footprint, min, max, decal, fixed };
        (new, old)
    }

    fn cases() -> Vec<(Flat, Before)> {
        let decal = || Some(Decal { file: "decal_0102_3.png".into(), rect: [-1.25, -0.1, 2.5, 0.7] });
        vec![both(None, false), both(None, true), both(decal(), false), both(decal(), true)]
    }

    /// The import writes `obj_*.json` with `serde_json::to_vec`: the bytes are the same as before the move, in every combination of
    /// the two fields.
    #[test]
    fn obj_json_is_written_as_before() {
        for (new, old) in cases() {
            assert_eq!(serde_json::to_vec(&new).unwrap(), serde_json::to_vec(&old).unwrap());
            assert_eq!(serde_json::to_vec_pretty(&new).unwrap(), serde_json::to_vec_pretty(&old).unwrap());
        }
    }

    /// Files written before the move read back to the same model, and write back byte for byte.
    #[test]
    fn obj_json_written_before_reads_the_same() {
        for (_, old) in cases() {
            let bytes = serde_json::to_vec(&old).unwrap();
            let read: Flat = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(serde_json::to_vec(&read).unwrap(), bytes);
            let bits = |v: &[[f32; 3]]| v.iter().flatten().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&read.positions), bits(&old.positions));
            assert_eq!(read.min.map(f32::to_bits), old.min.map(f32::to_bits));
            assert_eq!(read.max.map(f32::to_bits), old.max.map(f32::to_bits));
            assert_eq!((read.decal.is_some(), read.fixed), (old.decal.is_some(), old.fixed));
        }
    }

    /// A model of two textured meshes, the second glowing orange, and an untextured one between them (nwn-bake leaves it out).
    const GLOWING: &str = "newmodel g\nbeginmodelgeom g\nnode dummy g\n  parent NULL\nendnode\n\
        node trimesh stem\n  parent g\n  bitmap plc_stem\n  verts 3\n    0 0 0\n    1 0 0\n    0 1 0\n  faces 1\n    0 1 2 1 0 0 0 0\nendnode\n\
        node trimesh bare\n  parent g\n  bitmap NULL\n  verts 3\n    0 0 0\n    1 0 0\n    0 1 0\n  faces 1\n    0 1 2 1 0 0 0 0\nendnode\n\
        node trimesh cap\n  parent g\n  bitmap plc_cap\n  selfillumcolor 1 0.5 0\n  verts 3\n    0 0 1\n    1 0 1\n    0 1 1\n  faces 1\n    0 1 2 1 0 0 0 0\nendnode\n\
        endmodelgeom g\ndonemodel g\n";

    #[test]
    fn a_glowing_mesh_keeps_its_glow() {
        let model = mg_mdl::Model::read(GLOWING.as_bytes()).unwrap();
        let groups = vec![("plc_stem".to_string(), 0, 1), ("plc_cap".to_string(), 1, 1)];
        assert_eq!(super::glow_of(&model, &groups), [[0.0; 3], [1.0, 0.5, 0.0]]);
        // Meshes that don't line up with the groups: no glow rather than the wrong mesh's.
        assert!(super::glow_of(&model, &groups[1..]).is_empty());
        assert!(super::glow_of(&model, &[("plc_stem".into(), 0, 1), ("plc_cap".into(), 1, 2)]).is_empty());
        // Nothing glowing: none.
        let dull = mg_mdl::Model::read(GLOWING.replace("  selfillumcolor 1 0.5 0\n", "").as_bytes()).unwrap();
        assert!(super::glow_of(&dull, &groups).is_empty());
    }

    /// The exact text, so a change to `nwn_bake::Flat` itself (a field renamed, added or reordered) shows here too.
    #[test]
    fn a_flat_mesh_is_written_as_the_exact_json_the_editor_reads() {
        let decal = Decal { file: "decal_0102_3.png".into(), rect: [-1.25, -0.5, 2.5, 0.75] };
        let mesh = nwn_bake::Flat {
            positions: vec![[0.5, 1.0, 2.0], [1.5, 1.0, 2.0], [0.5, 2.0, 2.25]],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            groups: vec![("tdm01_rock".into(), 0, 1)],
            materials: vec![None],
            transparency: vec![0],
            footprint: vec![[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]],
            min: [0.5, 1.0, 2.0],
            max: [1.5, 2.0, 2.25],
        };
        let flat = Flat {
            mesh,
            decal: Some(decal),
            fixed: true,
            footprint_ground: Vec::new(),
            glow: Vec::new(),
            normals: vec![[0.0, 0.0, 1.0]; 3],
            moss: Vec::new(),
            soil: Vec::new(),
            tones: Vec::new(),
            effects: Vec::new(),
            thin: false,
            doors: Vec::new(),
        };
        assert_eq!(
            serde_json::to_string(&flat).unwrap(),
            concat!(
                r#"{"positions":[[0.5,1.0,2.0],[1.5,1.0,2.0],[0.5,2.0,2.25]],"uvs":[[0.0,0.0],[1.0,0.0],[0.0,1.0]],"#,
                r#""groups":[["tdm01_rock",0,1]],"transparency":[0],"footprint":[[[0.0,0.0],[1.0,0.0],[0.0,1.0]]],"#,
                r#""min":[0.5,1.0,2.0],"max":[1.5,2.0,2.25],"decal":{"file":"decal_0102_3.png","rect":[-1.25,-0.5,2.5,0.75]},"fixed":true}"#
            )
        );
        let plain = Flat { decal: None, fixed: false, ..flat };
        assert!(!serde_json::to_string(&plain).unwrap().contains("decal"));
        assert!(!serde_json::to_string(&plain).unwrap().contains("fixed"));
    }
}
