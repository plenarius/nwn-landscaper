// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The modules there are, what their files say (kept on disk: a large module takes 15 to 20 seconds to read), and the answer of
//! `/api/world` and `landscaper world`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use anyhow::{Context, Result};
use nwn_bake::game::{Haks, Tlk};
use nwn_bake::module::ModuleSource;
use nwn_bake::module_info::{self, End, Info};
use serde::{Deserialize, Serialize};
use sha1::Digest;

use super::copy::{Book, Wanted, wanted};
use super::exits::{Applied, Change, Waiting, apply};
use super::file::{Person, Route, World};
use super::folk::{self, Folk};
use super::graph::{Graph, solve};
use super::landing::{Ground, Lead, alone, tags};
use super::routes::{self, Crew, Looks, Plan, Trip, ports};
use super::spots::{self, Spot};
use super::talk::Talks;
use super::write;

/// A digest of this build's source: what another build kept may differ.
pub(super) const SOURCE: &str = env!("LANDSCAPER_SOURCE_DIGEST");

/// A module on this machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    /// What `/api/world` calls it: its file's name.
    pub name: String,
    /// The file or folder it is.
    pub path: PathBuf,
    /// `checkout` (`LANDSCAPER_MODULE_REPO`), `modules` (the user folder's) or `game` (the campaigns the game comes with).
    pub from: &'static str,
}

/// What a module's files said, as it is kept.
#[derive(Deserialize, Serialize)]
struct Kept {
    /// [`stamp`] when they were read.
    stamp: String,
    info: Info,
    /// Each area's doors and waypoints, which `Info` leaves out of its JSON.
    ends: Vec<Vec<End>>,
    /// Those who may be captains and portals.
    folk: Vec<Folk>,
}

/// The answer of `/api/world`.
#[derive(Serialize)]
pub struct Answer {
    /// The module's name.
    pub module: String,
    /// What was worked out.
    #[serde(flatten)]
    pub graph: Graph,
    /// The builder's working copies: the area of the module, and the name the copy has in the editor.
    pub copies: BTreeMap<String, String>,
    /// The exits led elsewhere that the module doesn't have yet.
    pub changes: Vec<Waiting>,
    /// The routes by ship and portal the module doesn't have yet.
    pub routes: Vec<Trip>,
    /// The areas whose working copy doesn't have those changes as they are now.
    pub behind: Vec<String>,
    /// The world file as it is kept.
    pub world: Option<World>,
    /// The world file's version, which a save names; empty when there is none.
    pub version: String,
}

/// The modules on this machine: the checkout, those of the user folder's `modules/`, and the game's own campaigns.
pub fn modules() -> Vec<Module> {
    let mut out = Vec::new();
    let checkout = crate::config::module_repo();
    if crate::config::Layout::from_env().areas_dir().is_dir()
        && let Some(name) = std::fs::canonicalize(&checkout).ok().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
    {
        out.push(Module { name, path: checkout, from: "checkout" });
    }
    let (root, _) = crate::models::game_folders();
    let folders = [
        (crate::workspace::nwn_folder("modules"), "mod", "modules"),
        (root.as_ref().map(|r| r.join("data").join("nwm")), "nwm", "game"),
        (root.map(|r| r.join("nwm")), "nwm", "game"),
    ];
    for (folder, ext, from) in folders {
        let mut found: Vec<PathBuf> = folder
            .into_iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flatten()
            .flatten()
            .map(|e| e.path())
            // (A module being worked on in the toolset can be a folder.)
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) || p.join("module.ifo").is_file())
            .collect();
        found.sort();
        for path in found {
            let name = path.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
            if !out.iter().any(|m| m.name == name) {
                out.push(Module { name, path, from });
            }
        }
    }
    out
}

/// The world file of `m`: at the root of a checkout, so it is versioned with the module, else in the data folder's `worlds/`.
pub fn module_file(m: &Module) -> PathBuf {
    if m.from == "checkout" {
        return m.path.join("world.json");
    }
    let stem = m.path.file_stem().map_or_default(|n| n.to_string_lossy().into_owned());
    crate::paint::data_dir().join("worlds").join(format!("{stem}.json"))
}

/// The world of `m`, as it is now.
pub fn answer(m: &Module) -> Result<Answer> {
    let (info, folk) = info(&m.path)?;
    let (world, version) = World::open(&module_file(m))?;
    let file = world.clone().unwrap_or_default();
    let changed = changed(m, &info, &file)?;
    let plan = plan(m, &info, &folk, &file)?;
    let mut graph = solve(&changed.info, &World { ways: plan.ways, ..file });
    changed.mark(&mut graph);
    let copies: BTreeMap<String, String> = copies(m).into_iter().filter(|(area, _)| graph.areas.contains_key(area)).collect();
    let behind = copies.iter().filter(|(area, name)| !Book::open(name).has(&wanted(area, &changed.waiting, &plan.waiting)));
    let behind = behind.map(|(area, _)| area.clone()).collect();
    Ok(Answer { module: m.name.clone(), graph, copies, changes: changed.waiting, routes: plan.waiting, behind, world, version })
}

/// What the routes of `world` change in `m`. (Its conversations are only read when there are any.)
pub(super) fn plan(m: &Module, info: &Info, folk: &[Folk], world: &World) -> Result<Plan> {
    if world.routes.is_empty() {
        return routes::plan(info, folk, world, &|_| Ok(None));
    }
    let source = ModuleSource::open(&m.path)?;
    let talks = Talks::of(&m.path, &source);
    routes::plan(info, folk, world, &|name| talks.get(name))
}

/// The module `m`, which says `info`, with the exits its world file leads elsewhere.
pub(super) fn changed(m: &Module, info: &Info, world: &World) -> Result<Applied> {
    apply(info, &world.exits, &|area| spots::of(&m.path, area))
}

/// The doors, waypoints and transitions of area `area` of `m`; None when it has no such area.
pub fn spots(m: &Module, area: &str) -> Result<Option<Vec<Spot>>> {
    let (info, folk) = info(&m.path)?;
    if !info.areas.iter().any(|a| a.resref == area) {
        return Ok(None);
    }
    let world = World::open(&module_file(m))?.0.unwrap_or_default();
    let used = tags(&info, &world.made());
    let ports = ports(&folk, &world.travel());
    let mut all = spots::of(&m.path, area)?;
    for s in &mut all {
        s.own = alone(&used, &s.tag);
        if s.kind == "waypoint" {
            s.ports = ports.get(s.tag.as_str()).map_or_default(|p| p.iter().copied().collect());
        }
    }
    Ok(Some(all))
}

/// The world file's `exits` with one led where `ask` says, and the version of the file they were worked out from. Nothing is kept:
/// the page saves them, so its undo takes back both sides at once.
pub fn lead(m: &Module, ask: &Lead) -> Result<(Vec<Change>, String)> {
    let (info, _) = info(&m.path)?;
    let (world, version) = World::open(&module_file(m))?;
    let mut world = world.unwrap_or_default();
    // (Those the module has by now go, and each is noted at its exit's place in the list now.)
    let kept = changed(m, &info, &world)?.waiting;
    world.exits = kept.into_iter().map(|w| Change { n: w.now, ..w.change }).collect();
    let made = super::landing::lead(&info, &world, ask, &|r| ground(m, r))?;
    Ok((made, version))
}

/// Area `r` of `m`, for where somebody arrives in it.
pub(super) fn ground(m: &Module, r: &str) -> Result<Ground> {
    let (path, area) = (m.path.clone(), r.to_string());
    Ok(Ground { spots: spots::of(&m.path, r)?, floor: Box::new(move || super::pictures::floor(&path, &area)) })
}

/// The world file's `routes` and `people` with the route `ask` makes, and the version of the file they were worked out from. Nothing
/// is kept, as in [`lead`].
pub fn route(m: &Module, ask: &routes::Ask) -> Result<(Vec<Route>, Vec<Person>, String)> {
    let (info, folk) = info(&m.path)?;
    let (world, version) = World::open(&module_file(m))?;
    let mut world = world.unwrap_or_default();
    // (Those the module has by now go.)
    world.routes = plan(m, &info, &folk, &world)?.waiting.into_iter().map(|t| t.route).collect();
    let known = |r: &str| info.areas.iter().any(|a| a.resref == r);
    anyhow::ensure!(known(&ask.area) && known(&ask.into), "that area is not in the module");
    let source = ModuleSource::open(&m.path)?;
    let talks = Talks::of(&m.path, &source);
    let module =
        routes::Module { info: &info, folk: &folk, talk: &|name| talks.get(name), talks: &|name| talks.has(name), area: &|r| ground(m, r) };
    let (routes, people) = routes::route(&module, &world, ask)?;
    Ok((routes, people, version))
}

/// Those in area `area` of `m` who can take a player somewhere; None when it has no such area.
pub fn crew(m: &Module, area: &str) -> Result<Option<Vec<Crew>>> {
    let (info, folk) = info(&m.path)?;
    if !info.areas.iter().any(|a| a.resref == area) {
        return Ok(None);
    }
    let world = World::open(&module_file(m))?.0.unwrap_or_default();
    let source = ModuleSource::open(&m.path)?;
    let talks = Talks::of(&m.path, &source);
    // (Opened only for a line that is a number of the talk table.)
    let game = std::cell::OnceCell::new();
    let strref = |n: mg_core::StrRef| {
        let game = game.get_or_init(|| open_game(&source).ok());
        game.as_ref()?.string(n)
    };
    routes::crew(&info, &folk, &world, area, &|name| talks.get(name), &strref).map(Some)
}

/// What a new `mode` (`ship` or `portal`) in area `area` of `m` can look like and cost.
pub fn looks(m: &Module, mode: &str, area: &str) -> Result<Looks> {
    let (_, folk) = info(&m.path)?;
    let world = World::open(&module_file(m))?.0.unwrap_or_default();
    Ok(routes::looks(&folk, &world.travel(), mode, area))
}

/// Writes a copy of the module file of `m` to `out`, with the exits and routes of its world file in it; the areas changed. The
/// builder's Landscaper copies are not in it.
pub fn write(m: &Module, out: &Path) -> Result<Vec<String>> {
    let (info, folk) = info(&m.path)?;
    let world = World::open(&module_file(m))?.0.unwrap_or_default();
    let exits = changed(m, &info, &world)?.waiting;
    let plan = plan(m, &info, &folk, &world)?;
    let game = open_game(&ModuleSource::open(&m.path)?)?;
    write::copy(&m.path, out, &write::Changes { exits: &exits, plan: &plan, folk: &folk, names: &names(&info), game: &game })
}

/// The game with the haks and the talk table of `source`.
pub(super) fn open_game(source: &ModuleSource) -> Result<nwn_bake::game::Game> {
    let tlk = Tlk::given_or_module(None, source.tlk().map(str::to_string));
    crate::models::open_game(Haks::List(source.haks().to_vec()), tlk)
}

/// Every area's name.
pub(super) fn names(info: &Info) -> BTreeMap<String, String> {
    info.areas.iter().map(|a| (a.resref.clone(), a.name.clone().unwrap_or_else(|| a.resref.clone()))).collect()
}

/// The builder's working copy of area `area` of `m`, and what it should have of the changes waiting.
pub struct Copy {
    /// Its name in the editor.
    pub name: String,
    /// What it should have.
    pub wanted: Wanted,
    /// The area's exits, as the module has them.
    pub spots: Vec<Spot>,
    /// Every area's name.
    pub names: BTreeMap<String, String>,
}

/// [`Copy`] of `area`; None when there is none.
pub fn copy_of(m: &Module, area: &str) -> Result<Option<Copy>> {
    let Some(name) = copies(m).remove(area) else { return Ok(None) };
    let (info, folk) = info(&m.path)?;
    if !info.areas.iter().any(|a| a.resref == area) {
        return Ok(None);
    }
    let world = World::open(&module_file(m))?.0.unwrap_or_default();
    let waiting = changed(m, &info, &world)?.waiting;
    let trips = plan(m, &info, &folk, &world)?.waiting;
    Ok(Some(Copy { name, wanted: wanted(area, &waiting, &trips), spots: spots::of(&m.path, area)?, names: names(&info) }))
}

/// The builder's working copies of `m`'s areas, by area: the imports whose note names the module. One imported from the checkout by
/// File > Import names none, as there is only the one checkout.
pub(super) fn copies(m: &Module) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut names: Vec<String> = std::fs::read_dir(crate::workspace::exports_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".import").map(str::to_string))
        // (An import the editor hasn't saved yet is only among the exports.)
        .filter(|n| [crate::workspace::areas_dir(), crate::workspace::exports_dir()].iter().any(|d| d.join(format!("{n}.json")).is_file()))
        .collect();
    names.sort();
    for name in names {
        let note = crate::atomic::read(&crate::paint::import_dir(&name).join("source.json")).ok();
        let Some(note) = note.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
        let from = note["module"].as_str();
        if (from == Some(m.name.as_str()) || (from.is_none() && m.from == "checkout"))
            && let Some(area) = note["area"].as_str().filter(|a| !a.is_empty())
        {
            out.entry(area.to_string()).or_insert(name);
        }
    }
    out
}

/// One read at a time: a second page asking for the same module waits and finds it kept.
static READING: Mutex<()> = Mutex::new(());

/// What the module at `path` says, and who may be its captains and portals: as it was kept while nothing it was read from has changed,
/// else read again.
pub(super) fn info(path: &Path) -> Result<(Info, Vec<Folk>)> {
    let path = std::fs::canonicalize(path).with_context(|| path.display().to_string())?;
    let _one = READING.lock().unwrap_or_else(PoisonError::into_inner);
    let stamp = stamp(&path);
    let file = folder(&path).join("module.json");
    let kept = crate::atomic::read(&file).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok());
    if let Some(k) = kept.filter(|k| k.stamp == stamp) {
        let mut info = k.info;
        for (a, ends) in info.areas.iter_mut().zip(k.ends) {
            a.ends = ends;
        }
        return Ok((info, k.folk));
    }
    let source = ModuleSource::open(&path)?;
    let game = open_game(&source)?;
    let info = module_info::info(&path, &source, &game);
    let words = |t: &mg_core::LocString| game.locstring(t);
    let of = |a: &module_info::Area| Some(folk::read(&a.resref, &source.area(&a.resref).ok()?.git?.root, &words));
    let areas: Vec<_> = info.areas.iter().collect();
    let folk = crate::generator::in_parallel(&areas, of).into_iter().flatten().flatten().collect();
    let kept = Kept { stamp, ends: info.areas.iter().map(|a| a.ends.clone()).collect(), info, folk };
    // (Not kept only means it is read again next time.)
    if let Err(e) = serde_json::to_vec(&kept).map_err(Into::into).and_then(|b| crate::atomic::write(&file, &b)) {
        progress!("the world of {} was not kept: {e:#}", path.display());
    }
    Ok((kept.info, kept.folk))
}

/// The folder what was read and drawn of the module at `path` is kept in.
pub(super) fn folder(path: &Path) -> PathBuf {
    let name = hex(&sha1::Sha1::digest(path.as_os_str().as_encoded_bytes()));
    crate::paint::data_dir().join("cache").join("world").join(name)
}

/// `bytes` in hexadecimal.
pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A digest of the size and time of everything [`info`] reads: the module's files, and what [`game_stamp`] covers.
pub(super) fn stamp(path: &Path) -> String {
    let mut files = vec![path.to_path_buf()];
    let mut folders: Vec<PathBuf> = path.is_dir().then(|| path.to_path_buf()).into_iter().collect();
    while let Some(d) = folders.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            // (A link to a folder isn't followed: it could lead back.)
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if !name.starts_with('.') {
                    folders.push(e.path());
                }
            } else if name == "nasher.cfg" || [".are", ".git", ".ifo"].iter().any(|x| name.trim_end_matches(".json").ends_with(x)) {
                files.push(e.path());
            }
        }
    }
    files.sort();
    format!("{}-{}-{SOURCE}", times(&files), game_stamp())
}

/// A digest of the size and time of the folders a module's haks are in (one that comes or goes changes its folder's time) and
/// the talk tables.
pub(super) fn game_stamp() -> String {
    let mut files = Vec::new();
    let (root, user) = crate::models::game_folders();
    files.extend(root);
    files.extend(user);
    for folder in ["hak", "tlk"].into_iter().filter_map(crate::workspace::nwn_folder) {
        if folder.ends_with("tlk") {
            let tables = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path());
            let from = files.len();
            files.extend(tables);
            files[from..].sort();
        }
        files.push(folder);
    }
    times(&files)
}

/// A digest of each of `files`' path, size and time.
pub(super) fn times(files: &[PathBuf]) -> String {
    let mut h = sha1::Sha1::new();
    for f in files {
        h.update(f.as_os_str().as_encoded_bytes());
        if let Ok(m) = std::fs::metadata(f) {
            let at = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).unwrap_or_default();
            h.update(m.len().to_le_bytes());
            h.update(at.as_nanos().to_le_bytes());
        }
    }
    hex(&h.finalize())
}

/// `landscaper world <module>`: `module` is a file or folder, or the name of one of [`modules`]. With `copy`, writes a copy of it with
/// its changes there instead.
#[expect(clippy::disallowed_macros, reason = "the command's output: the world as JSON")]
pub fn run(module: &str, copy: Option<&Path>) -> Result<()> {
    let path = PathBuf::from(module);
    let named = |m: &Module| m.name.eq_ignore_ascii_case(module) || m.path.file_stem().is_some_and(|s| s.eq_ignore_ascii_case(module));
    let known = modules();
    let same = |m: &&Module| std::fs::canonicalize(&m.path).is_ok_and(|p| std::fs::canonicalize(&path).is_ok_and(|q| p == q));
    let m = if path.exists() {
        let name = std::fs::canonicalize(&path)?.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
        known.iter().find(same).cloned().unwrap_or(Module { name, path, from: "modules" })
    } else {
        known.into_iter().find(named).with_context(|| {
            format!("{module}: no such file, and no module of that name in the user folder's modules/ or among the game's campaigns")
        })?
    };
    if let Some(out) = copy {
        let areas = write(&m, out)?;
        println!("{}: {} areas changed: {}", out.display(), areas.len(), areas.join(", "));
        return Ok(());
    }
    println!("{}", serde_json::to_string_pretty(&answer(&m)?)?);
    Ok(())
}
