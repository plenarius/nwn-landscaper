// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! One copy of a module with everything in it that differs (docs/DESIGN-world.md, "One download"): the areas worked on in the
//! Landscaper as their exports make them, and the exits and routes that wait in the world file.
//!
//! An area worked on is exported without what the map changed, and put in a copy of the module first. The changes are then worked out
//! against that copy as they are against any module, so a door that was moved, or a captain taken out, is found or reported there. A
//! change with an end in an area that was left out waits: both sides of a join go in, or neither.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use mg_core::{ResRef, ResType};
use mg_gff::Value;
use mg_module::{Module as Mod, ModuleLocation};
use mg_resman::ResKey;
use nwn_bake::module_info::Info;
use serde::{Deserialize, Serialize};

use super::copy::{Book, Wanted, fit, original};
use super::exits::{Applied, Change};
use super::file::World;
use super::folk::Folk;
use super::graph::{Finding, solve};
use super::landing::arrive;
use super::read::{Module, changed, copies, folder, ground, info, module_file, modules, names, open_game, plan};
use super::routes::Plan;
use super::{spots, write};
use crate::publish::Exported;
use crate::validate::Refs;

/// How far an arrival may move when the ground under it was changed, in metres.
const FAR: f64 = 9.0;
/// The parts of an area in a module, with its editable area.
const PARTS: [ResType; 4] = [ResType::ARE, ResType::GIT, ResType::GIC, crate::roundtrip::RESTYPE];
/// What a module has one of: an export's is its own.
const OWN: [ResType; 4] = [ResType::IFO, ResType::FAC, ResType::JRL, ResType::ITP];

/// What the copy of a module would have in it.
#[derive(Debug, Serialize)]
pub struct Contents {
    /// The file it would be.
    pub file: String,
    /// Why none can be made; None when one can.
    pub cannot: Option<String>,
    /// The areas that differ.
    pub areas: Vec<Item>,
    /// How many changes no longer fit the module, and stay out.
    pub stale: usize,
}

/// An area that differs from the module's.
#[derive(Debug, Default, Serialize)]
pub struct Item {
    /// Its resref.
    pub area: String,
    /// Its name in the editor, when it was worked on there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// How many of its exits lead elsewhere.
    pub exits: usize,
    /// How many new routes leave it.
    pub routes: usize,
    /// How many new arrival points it gets.
    pub arrivals: usize,
}

/// Something that isn't in the copy, and why.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Left {
    /// The area it is about.
    pub area: String,
    /// `area`, `exit` or `route`.
    pub kind: &'static str,
    /// The exit's tag, or who offers the route; the area's name in the editor.
    pub what: String,
    /// The area it would lead to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    /// For a person to read.
    pub why: String,
}

/// A copy that was made.
#[derive(Debug, Serialize)]
pub struct Made {
    /// Its file's name.
    pub file: String,
    /// Where it is, as the builder knows it.
    pub path: String,
    /// The areas changed.
    pub areas: Vec<String>,
    /// How many exits and routes are in it.
    pub exits: usize,
    /// The routes.
    pub routes: usize,
    /// What was left out: it still waits.
    pub left: Vec<Left>,
    /// Worth knowing, for a person to read.
    pub notes: Vec<String>,
    /// What is wrong in it that isn't in the module.
    pub problems: Vec<Finding>,
    /// The haks it needs that the module didn't.
    pub haks: Vec<String>,
}

/// Exports the area it is given: its name in the editor, and its text.
pub type Export<'a> = &'a dyn Fn(&str, &str) -> Result<()>;

/// What this wrote last for a module, in the world files' folder.
#[derive(Default, Deserialize, Serialize)]
struct Note {
    /// The file's size and time: another's is not written over.
    stamp: String,
    /// The haks it needs that the module didn't.
    haks: Vec<String>,
}

fn stem(m: &Module) -> String {
    m.path.file_stem().map_or_default(|n| n.to_string_lossy().into_owned())
}

fn file_name(m: &Module) -> String {
    format!("{}_world.mod", stem(m))
}

fn note_file(m: &Module) -> PathBuf {
    crate::paint::data_dir().join("worlds").join("made").join(format!("{}.json", stem(m)))
}

fn note(m: &Module) -> Note {
    crate::atomic::read(&note_file(m)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Where the copy of `m` goes; an error when something this didn't make is there.
fn place(m: &Module) -> Result<PathBuf> {
    anyhow::ensure!(
        m.path.is_file(),
        "{} is a folder, and only a module file can be copied yet: build it into a .mod first, then open that here",
        m.name
    );
    let to = crate::workspace::nwn_folder("modules").context("there is no folder for modules: is the game's user folder set?")?;
    let to = to.join(file_name(m));
    anyhow::ensure!(
        !to.exists() || super::read::times(std::slice::from_ref(&to)) == note(m).stamp,
        "{} in your modules folder is not as it was made here, so it is not written over: rename it or move it away",
        file_name(m)
    );
    Ok(to)
}

/// What a copy of `m` would have in it.
pub fn contents(m: &Module) -> Result<Contents> {
    let (info, folk) = info(&m.path)?;
    let world = World::open(&module_file(m))?.0.unwrap_or_default();
    let exits = changed(m, &info, &world)?.waiting;
    let routes = plan(m, &info, &folk, &world)?.waiting;
    let mut areas: BTreeMap<String, Item> = BTreeMap::new();
    for (area, copy) in worked(m, &info) {
        areas.entry(area).or_default().copy = Some(copy);
    }
    let mut arrivals = BTreeSet::new();
    for w in exits.iter().filter(|w| w.stale.is_none()) {
        areas.entry(w.change.area.clone()).or_default().exits += 1;
        arrivals.extend(w.made.then(|| (w.change.into.clone(), w.change.to.clone())));
    }
    for t in routes.iter().filter(|t| t.stale.is_none()) {
        areas.entry(t.route.area.clone()).or_default().routes += 1;
        arrivals.extend(t.made.then(|| (t.route.into.clone(), t.route.to.clone())));
    }
    for (area, _) in arrivals {
        areas.entry(area).or_default().arrivals += 1;
    }
    let stale = exits.iter().filter(|w| w.stale.is_some()).count() + routes.iter().filter(|t| t.stale.is_some()).count();
    let areas = areas.into_iter().map(|(area, item)| Item { area, ..item }).collect();
    Ok(Contents { file: file_name(m), cannot: place(m).err().map(|e| format!("{e:#}")), areas, stale })
}

/// The areas of `m` the builder saved work on in the editor, and the name each has there. (One only imported is still the module's.)
fn worked(m: &Module, info: &Info) -> BTreeMap<String, String> {
    let saved = |name: &str| crate::workspace::areas_dir().join(format!("{name}.json")).is_file();
    copies(m).into_iter().filter(|(area, name)| info.areas.iter().any(|a| a.resref == *area) && saved(name)).collect()
}

fn key(name: &str, kind: ResType) -> Result<ResKey> {
    Ok(ResKey::new(ResRef::from_str(name).with_context(|| format!("{name:?} is no file's name"))?, kind))
}

/// The builder's area `name`, a copy of `area` of `m`, without what was brought into it from the map.
fn own(m: &Module, area: &str, name: &str) -> Result<String> {
    let text = crate::atomic::read(&crate::workspace::areas_dir().join(format!("{name}.json")))?;
    let mut book = Book::open(name);
    if book.has(&Wanted::default()) {
        return Ok(String::from_utf8(text)?);
    }
    let mut ours: serde_json::Value = serde_json::from_slice(&text).context("the working copy isn't JSON")?;
    fit(&mut ours, &mut book, &Wanted::default(), &original(name), &spots::of(&m.path, area)?, &|r| r.to_string())?;
    Ok(serde_json::to_string(&ours)?)
}

/// What the module has that an area can lead to or use, for the check of an export.
fn refs(info: &Info, m: &Mod) -> Refs {
    let named = |kinds: &[ResType]| kinds.iter().flat_map(|k| m.keys_of(*k)).map(|k| k.resref.to_string().to_ascii_lowercase()).collect();
    let mut out = Refs { scripts: named(&[ResType::NCS, ResType::NSS]), dialogs: named(&[ResType::DLG]), ..Refs::default() };
    for a in &info.areas {
        for e in &a.ends {
            let list = if e.kind == "door" { &mut out.doors } else { &mut out.waypoints };
            list.entry(e.tag.to_ascii_lowercase()).or_default().push(a.resref.clone());
        }
        for l in a.links.iter().filter(|l| !l.linked_to.is_empty()) {
            out.links.entry(l.linked_to.to_ascii_lowercase()).or_default().push(a.resref.clone());
        }
    }
    out
}

/// A digest of what an export of the area `name` (as `text`) was made from and what it wrote: the same later, it needn't be made again.
fn export_stamp(name: &str, text: &str) -> Option<String> {
    use sha1::Digest;
    let header: serde_json::Value =
        serde_json::from_slice(&crate::atomic::read(&crate::workspace::exports_dir().join(format!("{name}.json"))).ok()?).ok()?;
    let module = crate::workspace::nwn_folder("modules")?.join(format!("{}.mod", header["module"].as_str().unwrap_or(name)));
    let hak = crate::workspace::nwn_folder("hak")?.join(format!("{name}.hak"));
    if !module.is_file() || !hak.is_file() {
        return None;
    }
    let textures = crate::paint::data_dir().join("textures");
    let text = super::read::hex(&sha1::Sha1::digest(text.as_bytes()));
    Some(format!("{text}-{}-{}", super::read::times(&[module, hak, textures]), super::read::SOURCE))
}

/// Exports the area `name` when its last export isn't of this `text`, and answers what it made; an error when it can't go in.
fn exported(name: &str, text: &str, refs: &Refs, export: Export<'_>) -> Result<Exported> {
    let kept = crate::paint::import_dir(name).join("world-export.txt");
    let as_kept = || crate::atomic::read_to_string(&kept).ok().is_some_and(|k| Some(k) == export_stamp(name, text));
    if !as_kept() {
        export(name, text)?;
        if let Some(s) = export_stamp(name, text) {
            crate::atomic::write(&kept, s.as_bytes())?;
        }
    }
    let errors: Vec<String> = crate::publish::findings_in(name, Some(refs))?
        .into_iter()
        .filter(|f| f.level == "error")
        .map(|f| if f.what.is_empty() { f.msg } else { format!("{}: {}", f.what, f.msg) })
        .collect();
    anyhow::ensure!(errors.is_empty(), "fix this first: {}", errors.join("; "));
    crate::publish::exported(name)
}

/// Puts the area `res` of the export `made` in `m` as `area`, with what it uses that `m` lacks.
fn take(m: &mut Mod, area: &str, made: &Mod, res: ResRef, notes: &mut Vec<String>) -> Result<()> {
    for t in PARTS {
        let from = ResKey::new(res, t);
        let to = key(area, t)?;
        if t == ResType::ARE {
            let mut are = made.gff(&from).context("the export has no area")??;
            are.root.set("ResRef", Value::resref(to.resref));
            m.set_gff(to, &are)?;
        } else if let Some(b) = made.shared(&from) {
            m.set(to, b.clone());
        } else {
            anyhow::ensure!(t != ResType::GIT, "the export has no objects");
            m.remove(&to);
        }
    }
    let mut keep = Vec::new();
    for k in made.keys().filter(|k| !PARTS.contains(&k.restype) && !OWN.contains(&k.restype)) {
        let Some(theirs) = made.shared(k) else { continue };
        match m.get(k) {
            None => m.set(*k, theirs.clone()),
            Some(ours) if *ours != **theirs => keep.push(k.to_string()),
            Some(_) => {}
        }
    }
    if !keep.is_empty() {
        keep.sort();
        notes.push(format!(
            "Your {area} comes with {} of its own, and the module has others by those names: the module's are kept.",
            keep.join(", ")
        ));
    }
    Ok(())
}

/// The world file's changes that go in: those with neither end in an area of `out`.
fn without(world: &World, out: &BTreeSet<String>) -> World {
    let mut w = world.clone();
    w.exits.retain(|c| !out.contains(&c.area) && !out.contains(&c.into));
    w.routes.retain(|r| !out.contains(&r.area) && !out.contains(&r.into));
    w
}

/// Whether `a` and `b` are the two sides of one join.
fn joined(a: &Change, b: &Change) -> bool {
    a.area == b.into && a.into == b.area
}

/// The changes of `world` that fit the module `m`, what they change in it, and what does not (added to `left`). `theirs` says whether
/// an exit was led somewhere else in the editor, so the map's change of it is not wanted.
fn settle(
    m: &Module,
    world: &mut World,
    theirs: &dyn Fn(&Change, &str) -> bool,
    left: &mut Vec<Left>,
) -> Result<(Info, Vec<Folk>, Applied, Plan)> {
    let (info, folk) = info(&m.path)?;
    loop {
        let exits = changed(m, &info, world)?;
        let routes = plan(m, &info, &folk, world)?;
        let mut out: Vec<Change> = Vec::new();
        for w in &exits.waiting {
            let why = match w.stale {
                Some(why) => why,
                None if theirs(&w.change, &w.was) => "You led it somewhere else in the Landscaper.",
                None => continue,
            };
            left.push(exit_left(&w.change, why));
            out.push(w.change.clone());
        }
        for c in world.exits.iter().filter(|c| !out.contains(c) && out.iter().any(|o| joined(o, c))) {
            left.push(exit_left(c, "The exit at the other end could not be changed."));
        }
        let gone: Vec<&str> = routes.waiting.iter().filter(|t| t.stale.is_some()).map(|t| t.route.id.as_str()).collect();
        for t in &routes.waiting {
            if let Some(why) = t.stale {
                left.push(Left {
                    area: t.route.area.clone(),
                    kind: "route",
                    what: t.name.clone(),
                    into: Some(t.route.into.clone()),
                    why: why.into(),
                });
            }
        }
        if out.is_empty() && gone.is_empty() {
            return Ok((info, folk, exits, routes));
        }
        world.exits.retain(|c| !out.iter().any(|o| o == c || joined(o, c)));
        world.routes.retain(|r| !gone.contains(&r.id.as_str()));
    }
}

fn exit_left(c: &Change, why: &str) -> Left {
    Left { area: c.area.clone(), kind: "exit", what: c.tag.clone(), into: Some(c.into.clone()), why: why.into() }
}

/// Moves the arrivals and the new captains and portals of `world` in area `r` of `m` onto the ground it has now; those with none are
/// taken out and added to `left`.
fn onto_ground(m: &Module, info: &Info, r: &str, world: &mut World, left: &mut Vec<Left>) -> Result<()> {
    const WHY: &str = "Nobody can stand there on the ground you made: choose another spot on the map.";
    let new = world.exits.iter().any(|c| c.into == r && c.new.is_some())
        || world.routes.iter().any(|q| q.into == r && q.new.is_some())
        || world.people.iter().any(|p| p.area == r);
    if !new {
        return Ok(());
    }
    let size = info.areas.iter().find(|a| a.resref == r).context("the area is gone")?.tiles.map(|t| t as f64 * 10.0);
    // (Read once, not for each.)
    let read = ground(m, r)?;
    let floor = std::cell::OnceCell::new();
    let floor = super::landing::Ground {
        spots: read.spots,
        floor: Box::new(move || {
            if floor.get().is_none() {
                let _ = floor.set((read.floor)()?);
            }
            floor.get().cloned().context("the ground")
        }),
    };
    let mut lost = BTreeSet::new();
    let mut beside: Vec<[f64; 2]> = Vec::new();
    for p in world.people.iter_mut().filter(|p| p.area == r) {
        match arrive(size, &floor, p.stands.at, None, FAR, &beside) {
            Ok(at) => p.stands = super::exits::Arrival { face: p.stands.face, ..at },
            Err(_) => {
                lost.insert(p.id.clone());
            }
        }
        beside.push(p.stands.at);
    }
    let mut spots: BTreeMap<String, Option<super::exits::Arrival>> = BTreeMap::new();
    let mut spot = |tag: &str, was: super::exits::Arrival| {
        *spots.entry(tag.to_string()).or_insert_with(|| {
            arrive(size, &floor, was.at, None, FAR, &beside).ok().map(|at| super::exits::Arrival { face: was.face, ..at })
        })
    };
    let mut out: Vec<Change> = Vec::new();
    for c in world.exits.iter_mut().filter(|c| c.into == r) {
        let Some(was) = c.new else { continue };
        match spot(&c.to, was) {
            Some(at) => (c.new, c.lands) = (Some(at), at.at),
            None => out.push(c.clone()),
        }
    }
    for c in world.exits.iter().filter(|c| out.iter().any(|o| o == *c || joined(o, c))) {
        left.push(exit_left(c, WHY));
    }
    world.exits.retain(|c| !out.iter().any(|o| o == c || joined(o, c)));
    world.routes.retain_mut(|q| {
        let stands = q.person.as_ref().is_none_or(|p| !lost.contains(p));
        let lands = match q.new.filter(|_| q.into == r) {
            Some(was) => spot(&q.to, was).map(|at| (q.new, q.lands) = (Some(at), at.at)).is_some(),
            None => true,
        };
        if !(stands && lands) {
            let who = q.person.as_ref().and_then(|id| world.people.iter().find(|p| p.id == *id)).map(|p| p.name.clone());
            let who = who.or_else(|| q.who.as_ref().map(|w| w.name.clone())).unwrap_or_default();
            left.push(Left { area: q.area.clone(), kind: "route", what: who, into: Some(q.into.clone()), why: WHY.into() });
        }
        stands && lands
    });
    Ok(())
}

/// A file or folder removed when this goes.
struct Gone(PathBuf);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_dir_all(folder(&self.0));
    }
}

/// Makes the copy of `m`: the areas of `chosen` as the editor has them, and the changes waiting on the map. `export` makes an area's
/// export; `step` is told what is being done.
pub fn make(m: &Module, chosen: &[String], export: Export<'_>, busy: &dyn Fn(&str) -> bool, step: &dyn Fn(&str)) -> Result<Made> {
    let to = place(m)?;
    step("Reading the module");
    let (before, folk) = info(&m.path)?;
    let world = World::open(&module_file(m))?.0.unwrap_or_default();
    // (What no longer fits the module itself isn't this copy's to tell: the map does.)
    let mut fits = world.clone();
    fits.exits = changed(m, &before, &world)?.waiting.into_iter().filter(|w| w.stale.is_none()).map(|w| w.change).collect();
    fits.routes = plan(m, &before, &folk, &world)?.waiting.into_iter().filter(|t| t.stale.is_none()).map(|t| t.route).collect();
    let was: BTreeMap<(String, String, usize), String> =
        changed(m, &before, &fits)?.waiting.into_iter().map(|w| ((w.change.area, w.change.kind, w.change.n), w.was)).collect();

    let mut copy = Mod::open(&m.path).map_err(|e| anyhow::anyhow!("opening {}: {e}", m.path.display()))?;
    let known = refs(&before, &copy);
    let (mut left, mut notes, mut haks, mut more) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut out, mut taken) = (BTreeSet::new(), Vec::new());
    for (area, name) in worked(m, &before).into_iter().filter(|(area, _)| chosen.contains(area)) {
        step(&name);
        let made = (|| {
            anyhow::ensure!(!busy(&name), "it is open in a live session: end it, then try again");
            exported(&name, &own(m, &area, &name)?, &known, export)
        })();
        match made.and_then(|e| take(&mut copy, &area, &e.module, e.res, &mut notes).map(|()| e)) {
            Ok(e) => {
                let theirs = e.module.haks()?;
                let sky = theirs.iter().any(|h| h.eq_ignore_ascii_case(crate::skies::HAK));
                haks.extend(crate::generator::our_haks(&name, sky));
                more.extend(theirs);
                taken.push(area);
            }
            Err(e) if e.is::<crate::generator::Cancelled>() => return Err(e),
            Err(e) => {
                left.push(Left { area: area.clone(), kind: "area", what: name, into: None, why: format!("{e:#}") });
                out.insert(area);
            }
        }
    }
    let mut ours = without(&fits, &out);
    for c in fits.exits.iter().filter(|c| !ours.exits.contains(c)) {
        left.push(exit_left(c, "It has an end in an area that was left out."));
    }
    for r in fits.routes.iter().filter(|r| !ours.routes.contains(r)) {
        let who = r.person.as_ref().and_then(|id| fits.people.iter().find(|p| p.id == *id)).map(|p| p.name.clone());
        let who = who.or_else(|| r.who.as_ref().map(|w| w.name.clone())).unwrap_or_default();
        let why = "It has an end in an area that was left out.".to_string();
        left.push(Left { area: r.area.clone(), kind: "route", what: who, into: Some(r.into.clone()), why });
    }

    step("Putting it together");
    let own_haks = copy.haks()?;
    let work = Gone(crate::paint::data_dir().join("cache").join("world").join(format!("{}-{}.mod", stem(m), std::process::id())));
    if !taken.is_empty() {
        let mut ifo = copy.info()?;
        let list = crate::generator::module_haks(&haks, own_haks.iter().cloned(), more);
        ifo.root.set("Mod_HakList", mg_module::attach::hak_list(&ifo.root, &list));
        copy.set_info(&ifo)?;
        std::fs::create_dir_all(work.0.parent().context("the cache")?)?;
        copy.save_as(&ModuleLocation::Archive(work.0.clone())).map_err(|e| anyhow::anyhow!("writing {}: {e}", work.0.display()))?;
    }
    let base = Module { path: if taken.is_empty() { m.path.clone() } else { work.0.clone() }, ..m.clone() };
    let (now, _) = info(&base.path)?;
    for r in &taken {
        step("Finding the new ground");
        onto_ground(&base, &now, r, &mut ours, &mut left)?;
    }
    if let Some(start) = copy.info()?.root.resref("Mod_Entry_Area").map(|r| r.to_string()).filter(|r| taken.contains(r)) {
        start_on_ground(&base, &now, &start, &mut copy)?;
    }
    let theirs =
        |c: &Change, now: &str| taken.contains(&c.area) && was.get(&(c.area.clone(), c.kind.clone(), c.n)).is_some_and(|w| w != now);
    let (now, folk, exits, plan) = settle(&base, &mut ours, &theirs, &mut left)?;

    step("Writing the module");
    let source = nwn_bake::module::ModuleSource::open(&base.path)?;
    let game = open_game(&source)?;
    let mut areas =
        write::put(&mut copy, &write::Changes { exits: &exits.waiting, plan: &plan, folk: &folk, names: &names(&now), game: &game })?;
    areas.extend(taken);
    areas.sort();
    areas.dedup();
    anyhow::ensure!(
        !areas.is_empty(),
        "nothing is left to put in: {}",
        left.first().map_or("nothing differs from the module", |l| l.why.as_str())
    );
    let had: BTreeSet<_> = solve(&before, &world).findings.iter().map(same).collect();
    let after = solve(&exits.info, &World { ways: plan.ways, ..world.clone() });
    let problems = after.findings.into_iter().filter(|f| !f.note && !had.contains(&same(f))).collect();

    // (Asked again: making it can take minutes.)
    let to = place(m).map(|_| to)?;
    crate::atomic::write(&to, &copy.to_archive_bytes()?)?;
    let new: BTreeSet<String> = copy.haks()?.into_iter().filter(|h| !own_haks.iter().any(|o| o.eq_ignore_ascii_case(h))).collect();
    let haks: Vec<String> = new.into_iter().collect();
    let note = Note { stamp: super::read::times(std::slice::from_ref(&to)), haks: haks.clone() };
    std::fs::create_dir_all(note_file(m).parent().context("the world files' folder")?)?;
    crate::atomic::write(&note_file(m), &serde_json::to_vec(&note)?)?;
    keep_arrangement(m, world)?;
    Ok(Made {
        file: file_name(m),
        path: crate::workspace::shown(&to),
        areas,
        exits: exits.waiting.len(),
        routes: plan.waiting.len(),
        left,
        notes,
        problems,
        haks,
    })
}

/// What makes two findings the same one.
fn same(f: &Finding) -> (String, String, Option<String>, Option<String>) {
    (format!("{:?}", f.kind), f.area.clone(), f.tag.clone(), f.to.clone())
}

/// Puts the start of the module, which is in area `r`, on the ground `r` has now. It stays where it is when nobody can stand there.
fn start_on_ground(m: &Module, info: &Info, r: &str, copy: &mut Mod) -> Result<()> {
    let mut ifo = copy.info()?;
    let at = ["Mod_Entry_X", "Mod_Entry_Y"].map(|l| f64::from(ifo.root.float(l).unwrap_or(0.0)));
    let size = info.areas.iter().find(|a| a.resref == r).context("the start area is gone")?.tiles.map(|t| t as f64 * 10.0);
    if let Ok(a) = arrive(size, &ground(m, r)?, at, None, FAR, &[]) {
        for (label, v) in [("Mod_Entry_X", a.at[0]), ("Mod_Entry_Y", a.at[1]), ("Mod_Entry_Z", a.z)] {
            ifo.root.set(label, Value::Float(v as f32));
        }
        copy.set_info(&ifo)?;
    }
    Ok(())
}

/// The copy opens on the map as `m` is arranged there, unless it has an arrangement of its own. What waits for `m` stays with `m`.
fn keep_arrangement(m: &Module, world: World) -> Result<()> {
    let Some(made) = modules().into_iter().find(|o| o.from == "modules" && o.name == file_name(m)) else { return Ok(()) };
    let to = module_file(&made);
    if to.exists() || !module_file(m).exists() {
        return Ok(());
    }
    World { exits: Vec::new(), routes: Vec::new(), people: Vec::new(), ..world }.save(&to, "")
}

/// The copy last made of `m`, with the haks it needs that `m` didn't, as a zip laid out as the game's user folder is; and its name.
pub fn zip(m: &Module, most: u64) -> Result<(Vec<u8>, String)> {
    let note = note(m);
    let modules = crate::workspace::nwn_folder("modules").context("there is no folder for modules")?;
    let folder = crate::workspace::nwn_folder("hak").context("there is no folder for haks")?;
    let file = file_name(m);
    let mut files = vec![(format!("modules/{file}"), modules.join(&file))];
    files.extend(note.haks.iter().map(|h| (format!("hak/{h}.hak"), folder.join(format!("{h}.hak")))));
    let mut size = 0;
    for (name, path) in &files {
        size += std::fs::metadata(path).with_context(|| format!("{name} is gone: make the module again"))?.len();
    }
    anyhow::ensure!(
        size <= most,
        "it is {} MB, too much for one download: copy {} from your Neverwinter Nights folder",
        size >> 20,
        files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>().join(", ")
    );
    let read = |(name, path): &(String, PathBuf)| Ok((name.clone(), read_file(path)?));
    let files = files.iter().map(read).collect::<Result<Vec<_>>>()?;
    Ok((crate::publish::package_zip(&files)?, format!("{}.zip", file.trim_end_matches(".mod"))))
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    crate::atomic::read(path).with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use mg_gff::{Gff, Struct};

    use super::super::exits::tests::change;
    use super::super::file::Route;
    use super::*;

    fn gff(m: &mut Mod, name: &str, kind: ResType, tag: &str) {
        let mut g = Gff::new(*b"GFF ");
        g.root = Struct::new(u32::MAX);
        g.root.set("Tag", Value::String(tag.as_bytes().to_vec()));
        m.set_gff(key(name, kind).unwrap(), &g).unwrap();
    }

    fn tag(m: &Mod, name: &str, kind: ResType) -> Option<String> {
        let g = m.gff(&key(name, kind).unwrap())?.unwrap();
        g.root.string("Tag").map(|t| String::from_utf8_lossy(t).into_owned())
    }

    fn lead(from: &str, to: &str) -> Change {
        Change { area: from.into(), ..change("gate", to, "in", false) }
    }

    fn sail(id: &str, from: &str, to: &str) -> Route {
        serde_json::from_value(serde_json::json!({ "id": id, "area": from, "mode": "ship", "into": to, "to": "in", "lands": [1, 1] }))
            .unwrap()
    }

    #[test]
    fn an_exported_area_takes_the_place_of_the_modules_and_the_modules_own_files_stay() {
        let mut m = Mod::new();
        for t in PARTS {
            gff(&mut m, "hill", t, "old");
        }
        gff(&mut m, "module", ResType::IFO, "the module");
        gff(&mut m, "chair", ResType::UTP, "the module's");
        gff(&mut m, "same", ResType::UTP, "one");
        let mut made = Mod::new();
        for t in [ResType::ARE, ResType::GIT] {
            gff(&mut made, "myhill", t, "new");
        }
        gff(&mut made, "module", ResType::IFO, "the export");
        gff(&mut made, "chair", ResType::UTP, "mine");
        gff(&mut made, "same", ResType::UTP, "one");
        gff(&mut made, "lamp", ResType::UTP, "mine");
        let mut notes = Vec::new();
        take(&mut m, "hill", &made, ResRef::from_str("myhill").unwrap(), &mut notes).unwrap();

        let are = m.gff(&key("hill", ResType::ARE).unwrap()).unwrap().unwrap();
        assert_eq!(are.root.resref("ResRef").unwrap().to_string(), "hill");
        assert_eq!(tag(&m, "hill", ResType::GIT).as_deref(), Some("new"));
        assert!(tag(&m, "hill", ResType::GIC).is_none(), "comments of the objects that were there");
        assert!(tag(&m, "myhill", ResType::ARE).is_none(), "the area is in it twice");
        assert_eq!(tag(&m, "module", ResType::IFO).as_deref(), Some("the module"));
        assert_eq!(tag(&m, "chair", ResType::UTP).as_deref(), Some("the module's"));
        assert_eq!(tag(&m, "lamp", ResType::UTP).as_deref(), Some("mine"));
        assert!(notes.len() == 1 && notes[0].contains("chair") && !notes[0].contains("same"), "{notes:?}");
    }

    #[test]
    fn both_sides_of_a_join_wait_when_one_of_its_areas_is_left_out() {
        let world = World {
            exits: vec![lead("a", "b"), lead("b", "a"), lead("a", "c")],
            routes: vec![sail("r1", "c", "b"), sail("r2", "a", "c")],
            ..World::default()
        };
        let w = without(&world, &BTreeSet::from(["b".to_string()]));
        assert_eq!(w.exits, [lead("a", "c")]);
        assert_eq!(w.routes.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r2"]);
        assert!(joined(&world.exits[0], &world.exits[1]) && !joined(&world.exits[0], &world.exits[2]));
    }
}
