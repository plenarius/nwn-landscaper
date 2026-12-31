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
use nwn_bake::module_info::{self, Info};
use serde::{Deserialize, Serialize};
use sha1::Digest;

use super::file::World;
use super::graph::{Graph, solve};

/// A digest of this build's source: what another build kept may differ.
const SOURCE: &str = env!("LANDSCAPER_SOURCE_DIGEST");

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
    let info = info(&m.path)?;
    let (world, version) = World::open(&module_file(m))?;
    let graph = solve(&info, world.as_ref().unwrap_or(&World::default()));
    let copies = copies(m).into_iter().filter(|(area, _)| graph.areas.contains_key(area)).collect();
    Ok(Answer { module: m.name.clone(), graph, copies, world, version })
}

/// The builder's working copies of `m`'s areas, by area: the imports whose note names the module. One imported from the checkout by
/// File > Import names none, as there is only the one checkout.
fn copies(m: &Module) -> BTreeMap<String, String> {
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

/// What the module at `path` says: as it was kept while nothing it was read from has changed, else read again.
fn info(path: &Path) -> Result<Info> {
    let path = std::fs::canonicalize(path).with_context(|| path.display().to_string())?;
    let _one = READING.lock().unwrap_or_else(PoisonError::into_inner);
    let stamp = stamp(&path);
    let file = folder(&path).join("module.json");
    let kept = crate::atomic::read(&file).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok());
    if let Some(k) = kept.filter(|k| k.stamp == stamp) {
        return Ok(k.info);
    }
    let source = ModuleSource::open(&path)?;
    let tlk = Tlk::given_or_module(None, source.tlk().map(str::to_string));
    let game = crate::models::open_game(Haks::List(source.haks().to_vec()), tlk)?;
    let kept = Kept { stamp, info: module_info::info(&path, &source, &game) };
    // (Not kept only means it is read again next time.)
    if let Err(e) = serde_json::to_vec(&kept).map_err(Into::into).and_then(|b| crate::atomic::write(&file, &b)) {
        progress!("the world of {} was not kept: {e:#}", path.display());
    }
    Ok(kept.info)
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
fn times(files: &[PathBuf]) -> String {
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

/// `landscaper world <module>`: `module` is a file or folder, or the name of one of [`modules`].
#[expect(clippy::disallowed_macros, reason = "the command's output: the world as JSON")]
pub fn run(module: &str) -> Result<()> {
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
    println!("{}", serde_json::to_string_pretty(&answer(&m)?)?);
    Ok(())
}
