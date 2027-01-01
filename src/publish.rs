// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Publishing an area: what a builder built, as pull requests on the team's repositories (through the review service).
//!
//! The team server holds no GitHub token. It packs the area's files and sends them to the review service
//! (`/api/v1/areas/publish`), which checks them and opens the PRs. Packed here:
//!
//! - the area's ARE, GIT and GIC from the module the last export installed, as nwn_gff JSON,
//!   under the resref the module will know it by (an area built from an existing one keeps that
//!   one's resref and replaces it), with the builder's hidden mark taken out (it is for
//!   tracing leaks, not for the module);
//! - the area's tile files (its hak), without the textures an import copied from the game or the module's haks;
//! - the shared texture library hak, which the review service sends on only if the module's haks lack it;
//! - the skies' hak (`ls_skies.hak`, with its `skyboxes.2da`), only when an area has a Landscaper sky: without it the area's
//!   sky row would name a row the module's table doesn't have.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use mg_core::ResType;
use mg_module::Module;
use mg_resman::ResKey;
use serde_json::{Value, json};

use crate::marker;

/// GFF bytes as nwn_gff's JSON text.
pub(crate) fn gff_to_json(bytes: &[u8], ext: &str) -> Result<Value> {
    let dir = std::env::temp_dir().join(format!("ls-publish-{}-{}", std::process::id(), fastrand::u32(..)));
    std::fs::create_dir_all(&dir)?;
    let r = (|| {
        let src = dir.join(format!("a.{ext}"));
        let out = dir.join(format!("a.{ext}.json"));
        std::fs::write(&src, bytes)?;
        let st = std::process::Command::new("nwn_gff")
            .args(["-i", &src.to_string_lossy(), "-o", &out.to_string_lossy()])
            .status()
            .context("nwn_gff isn't installed")?;
        anyhow::ensure!(st.success(), "nwn_gff could not convert the {ext}");
        Ok(serde_json::from_slice(&std::fs::read(&out)?)?)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// Takes the builder's mark (`ls_ref` variables and the `ref:` line in Comments) out of a GFF JSON tree.
fn strip_mark(v: &mut Value) {
    match v {
        Value::Object(map) => {
            if let Some(list) = map.get_mut("VarTable").and_then(|t| t.get_mut("value")).and_then(Value::as_array_mut) {
                let ours = |n: &str| n == marker::VAR || crate::things::MARKS.contains(&n);
                list.retain(|e| !e["Name"]["value"].as_str().is_some_and(ours));
            }
            if map.get("VarTable").is_some_and(|t| t["value"].as_array().is_some_and(Vec::is_empty)) {
                map.remove("VarTable");
            }
            if let Some(c) = map.get_mut("Comments").and_then(|c| c.get_mut("value"))
                && let Some(text) = c.as_str()
            {
                let kept: Vec<&str> = text.lines().filter(|l| !l.starts_with("ref:")).collect();
                *c = Value::String(kept.join("\n"));
            }
            for child in map.values_mut() {
                strip_mark(child);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(strip_mark),
        _ => {}
    }
}

fn zip_of(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::with_capacity(files.iter().map(|(_, d)| d.len()).sum::<usize>() / 2)));
    // Deflate for all: an area's DDS still shrinks to about 2/3, and a pack is made once (in the background after a check).
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in files {
        z.start_file(name, opts)?;
        z.write_all(data)?;
    }
    Ok(z.finish()?.into_inner())
}

/// Every resource of a hak as (`resref.ext`, bytes).
fn hak_files(path: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let data = crate::atomic::read(path).with_context(|| format!("no {}", path.display()))?;
    let erf = mg_erf::Erf::read(&data)?;
    erf.entries.iter().map(|e| Ok((e.filename(), erf.data(e)?.into_owned()))).collect()
}

/// The git blob id of `data`, as GitHub's trees list it (the review service compares a dry run's files with nwn-haks by it).
fn blob_sha(data: &[u8]) -> String {
    use sha1::Digest;
    let mut h = sha1::Sha1::new();
    h.update(format!("blob {}\0", data.len()).as_bytes());
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A hak's files as a publish sends them: read once, its zip and its list (names, blob ids, sizes) made when first asked for.
pub(crate) struct Pack {
    files: Vec<(String, Vec<u8>)>,
    zip: std::sync::Mutex<Option<Arc<Vec<u8>>>>,
    manifest: std::sync::OnceLock<Vec<u8>>,
}

impl Pack {
    fn new(files: Vec<(String, Vec<u8>)>) -> Self {
        Pack { files, zip: Default::default(), manifest: Default::default() }
    }

    /// The files as a zip (packed once).
    fn zip(&self) -> Result<Arc<Vec<u8>>> {
        let mut z = self.zip.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(z) = &*z {
            return Ok(z.clone());
        }
        let made = Arc::new(zip_of(&self.files)?);
        *z = Some(made.clone());
        Ok(made)
    }

    /// The files as a dry run names them: JSON `{file: [git blob id, size]}`.
    fn manifest(&self) -> Vec<u8> {
        self.manifest
            .get_or_init(|| {
                let m: serde_json::Map<String, Value> =
                    self.files.iter().map(|(n, d)| (n.clone(), json!([blob_sha(d), d.len()]))).collect();
                serde_json::to_vec(&m).unwrap_or_default()
            })
            .clone()
    }

    fn bytes(&self) -> usize {
        self.files.iter().map(|(_, d)| d.len()).sum::<usize>()
            + self.zip.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map_or(0, |z| z.len())
    }
}

/// What a hak's [`Pack`] was made from: the file as it was, and anything else that chose its files.
#[derive(PartialEq, Eq, Clone)]
struct PackKey {
    path: PathBuf,
    modified: Option<std::time::SystemTime>,
    len: u64,
    other: u64,
}

/// Bytes of packs kept (the last ones used); an area's are about twice its hak.
const KEPT_BYTES: usize = 768 << 20;

/// `path`'s files as `make` chooses them, from the cache while the hak (and `other`) is unchanged: a check, the pull requests and a
/// try on dev of the same export pack it once.
fn packed(path: &Path, other: u64, make: impl FnOnce(Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<u8>)>) -> Result<Arc<Pack>> {
    static KEPT: std::sync::Mutex<Vec<(PackKey, Arc<Pack>)>> = std::sync::Mutex::new(Vec::new());
    let meta = std::fs::metadata(path).with_context(|| format!("no {}", path.display()))?;
    let key = PackKey { path: path.to_path_buf(), modified: meta.modified().ok(), len: meta.len(), other };
    let lock = || KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    {
        let mut kept = lock();
        if let Some(i) = kept.iter().position(|(k, _)| *k == key) {
            let hit = kept.remove(i);
            let pack = hit.1.clone();
            kept.push(hit);
            return Ok(pack);
        }
    }
    let pack = Arc::new(Pack::new(make(hak_files(path)?)));
    let mut kept = lock();
    kept.retain(|(k, _)| k.path != key.path);
    kept.push((key, pack.clone()));
    while kept.len() > 1 && kept.iter().map(|(_, p)| p.bytes()).sum::<usize>() > KEPT_BYTES {
        kept.remove(0);
    }
    Ok(pack)
}

/// A multipart/form-data body: text fields, then files (field, file name, bytes).
fn multipart(fields: &[(&str, String)], files: &[(&str, &str, &[u8])]) -> (String, Vec<u8>) {
    let boundary = format!("----ls{:016x}", fastrand::u64(..));
    let mut body = Vec::with_capacity(files.iter().map(|(_, _, d)| d.len() + 200).sum::<usize>() + 1024);
    for (k, v) in fields {
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    for (k, name, data) in files {
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"; filename=\"{name}\"\r\nContent-Type: {}\r\n\r\n",
                if Path::new(name).extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                    "application/json"
                } else {
                    "application/zip"
                }
            )
            .as_bytes(),
        );
        body.extend_from_slice(data);
        body.extend(b"\r\n");
    }
    body.extend(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// One area ready to send: where it will be in nwn-module, whether it replaces an existing area, its files.
struct Packed {
    name: String,
    target: String,
    rework: bool,
    module_files: Vec<(String, Vec<u8>)>,
    tiles: Arc<Pack>,
    /// The builder's new blueprints this area uses (`<resref>.<ext>.json`).
    blueprints: Vec<(String, Vec<u8>)>,
    /// Whether its sky is a Landscaper sky: it needs the skies' hak.
    sky: bool,
    /// Its editable area as the export left it in the module (`<target>.lsarea`, crate::roundtrip), when there is one.
    source: Option<(String, Vec<u8>)>,
}

/// Whether an area whose `SkyBox` is `row` needs the skies' hak: the row is an installed sky's (`ours`), or, a sky pack removed
/// since, a row from 32 up in a module that lists the skies' hak (`lists`).
fn needs_sky(row: u8, lists: bool, ours: impl Fn(u8) -> bool) -> bool {
    ours(row) || (lists && usize::from(row) >= crate::skies::FIRST_ROW)
}

/// Whether the export `e`'s area has a Landscaper sky.
fn has_sky(e: &Exported) -> bool {
    let row = e.module.gff(&ResKey { resref: e.res, restype: ResType::ARE }).and_then(Result::ok).and_then(|a| a.root.integer("SkyBox"));
    let lists = e.module.haks().unwrap_or_default().iter().any(|h| h.eq_ignore_ascii_case(crate::skies::HAK));
    row.and_then(|r| u8::try_from(r).ok()).is_some_and(|r| needs_sky(r, lists, crate::skies::is_skys_row))
}

/// The skies' hak the exports carry, when one of `areas` has a Landscaper sky; an error when it should and the hak is gone.
fn skies(areas: &[&Packed]) -> Result<Option<Arc<Pack>>> {
    skies_named(&areas.iter().filter(|a| a.sky).map(|a| a.name.clone()).collect::<Vec<_>>())
}

/// Where `name`'s last export is: the module it installed, the area on its tileset, and what the area will be in
/// nwn-module (its own name, or the production area it replaces).
pub(crate) struct Exported {
    /// That module.
    pub module: Module,
    /// The area in it.
    pub res: mg_core::ResRef,
    target: String,
    rework: bool,
    hak_dir: PathBuf,
}

pub(crate) fn exported(name: &str) -> Result<Exported> {
    let exports = crate::workspace::exports_dir();
    let header: Value = serde_json::from_slice(
        &crate::atomic::read(&exports.join(format!("{name}.json"))).with_context(|| format!("{name} hasn't been exported yet"))?,
    )?;
    let module = header["module"].as_str().unwrap_or(name).to_string();
    let installed = crate::workspace::nwn_folder("modules").context("no module folder")?.join(format!("{module}.mod"));
    anyhow::ensure!(installed.is_file(), "export {name} to NWN first: publishing sends what the last export built");

    // The area on this tileset, from the module the export installed.
    let m = Module::open(&installed)?;
    let mut found = None;
    for a in m.areas()? {
        let Some(Ok(are)) = m.gff(&ResKey { resref: a, restype: ResType::ARE }) else { continue };
        if are.root.resref("Tileset").is_some_and(|t| t.to_string().eq_ignore_ascii_case(name)) {
            anyhow::ensure!(found.is_none(), "more than one area in {module}.mod is on {name}'s tileset");
            found = Some(a);
        }
    }
    let res = found.with_context(|| format!("{module}.mod has no area on {name}'s tileset: export again"))?;
    // An area built from an existing one replaces it; any other is new.
    let rework = crate::import::recorded(name)?;
    let target = rework.clone().unwrap_or_else(|| name.to_string());
    Ok(Exported {
        module: m,
        res,
        target,
        rework: rework.is_some(),
        hak_dir: crate::workspace::nwn_folder("hak").context("no hak folder")?,
    })
}

/// What a reviewer would find wrong with `name`'s last export (see `validate`).
pub fn findings(name: &str) -> Result<Vec<crate::validate::Finding>> {
    findings_in(name, crate::review::refs().as_ref())
}

/// [`findings`] in a module that has `refs`.
pub(crate) fn findings_in(name: &str, refs: Option<&crate::validate::Refs>) -> Result<Vec<crate::validate::Finding>> {
    let e = exported(name)?;
    let gff = |t: ResType| e.module.gff(&ResKey { resref: e.res, restype: t }).and_then(Result::ok);
    let are = gff(ResType::ARE).context("the exported area has no ARE")?;
    let git = gff(ResType::GIT).context("the exported area has no GIT")?;
    // Every waypoint and door tag in the builder's own module (links between its areas), and each door's way back.
    let (mut waypoints, mut doors): (HashMap<String, Vec<String>>, HashMap<String, (Vec<String>, String)>) =
        (HashMap::new(), HashMap::new());
    for a in e.module.areas()? {
        let Some(Ok(g)) = e.module.gff(&ResKey { resref: a, restype: ResType::GIT }) else { continue };
        let tag = |s: &mg_gff::Struct| s.string("Tag").map_or_default(|b| String::from_utf8_lossy(b).to_ascii_lowercase());
        for w in g.root.list("WaypointList").unwrap_or(&[]) {
            waypoints.entry(tag(w)).or_default().push(a.to_string());
        }
        for d in g.root.list("Door List").unwrap_or(&[]) {
            let link = d.string("LinkedTo").map_or_default(|b| String::from_utf8_lossy(b).into_owned());
            doors.entry(tag(d)).or_insert_with(|| (Vec::new(), link)).0.push(a.to_string());
        }
    }
    let mut local_links: HashMap<String, Vec<String>> = HashMap::new();
    for a in e.module.areas()? {
        let Some(Ok(g)) = e.module.gff(&ResKey { resref: a, restype: ResType::GIT }) else { continue };
        for l in ["Door List", "TriggerList"] {
            for o in g.root.list(l).unwrap_or(&[]) {
                let to = o.string("LinkedTo").map_or_default(|b| String::from_utf8_lossy(b).to_ascii_lowercase());
                if !to.is_empty() && o.integer("LinkedToFlags").unwrap_or(0) != 0 {
                    local_links.entry(to).or_default().push(a.to_string());
                }
            }
        }
    }
    let game = crate::models::game().ok();
    let has = |n: &str, t: ResType| game.is_some_and(|g| g.resman.get_named(n, t).is_ok());
    let ctx = crate::validate::Ctx {
        target: &e.target,
        is_new: !e.rework,
        local_waypoints: &waypoints,
        local_doors: &doors,
        local_links: &local_links,
        refs,
        game_script: &|n| has(n, ResType::NCS),
        game_dialog: &|n| has(n, ResType::DLG),
    };
    let mut out = crate::validate::check(&are.root, &git.root, &ctx);
    // A tile file the review service would refuse stops the publish at the upload: say so here.
    if let Ok(pack) = tiles(name, &e.hak_dir) {
        for (file, _) in pack.files.iter().filter(|(f, _)| !publishable_file(f)) {
            out.push(crate::validate::Finding {
                level: "error",
                what: file.clone(),
                msg: format!(
                    "the tile file {file} can't be published: a tile file's name is 1 to 16 lower-case letters, digits and _, \
                     and its type one of {}",
                    TILE_TYPES.join(", ")
                ),
            });
        }
    }
    // NWSync, which serves a server's haks to its players, refuses a file over its limit: the server's whole hak build stops.
    if let Ok(pack) = tiles(name, &e.hak_dir) {
        for (file, data) in pack.files.iter().filter(|(_, d)| d.len() as u64 > NWSYNC_FILE_MAX) {
            out.push(crate::validate::Finding {
                level: "error",
                what: file.clone(),
                msg: format!(
                    "{file} is {:.1} MB, and NWSync serves a file of at most {} MB: lighten what stands past the edge near it (or \
                     set Scenery past the edge to None) and export again",
                    data.len() as f64 / 1_048_576.0,
                    NWSYNC_FILE_MAX >> 20
                ),
            });
        }
    }
    // The builder's own scripts this area (or what it uses) names must compile: a broken script would reach the live server.
    if let Some(g) = game {
        let docs: Vec<Value> =
            [(&are, "are"), (&git, "git")].iter().filter_map(|(f, ext)| gff_to_json(&f.to_bytes().ok()?, ext).ok()).collect();
        #[expect(clippy::case_sensitive_file_extension_comparisons, reason = "used_by() writes script names as `<resref>.nss`")]
        for (file, text) in crate::newbp::used_by(&docs.iter().collect::<Vec<_>>()).into_iter().filter(|(n, _)| n.ends_with(".nss")) {
            let resref = file.trim_end_matches(".nss");
            match crate::newscript::check(g, resref, &text) {
                Ok(r) if r["ok"] == true => {}
                Ok(r) => out.push(crate::validate::Finding {
                    level: "error",
                    what: resref.to_string(),
                    msg: format!("your script {resref} doesn't compile: {}", r["error"]["message"].as_str().unwrap_or("")),
                }),
                Err(e) => out.push(crate::validate::Finding {
                    level: "error",
                    what: resref.to_string(),
                    msg: format!("your script {resref} couldn't be checked: {e:#}"),
                }),
            }
        }
    }
    Ok(out)
}

/// An export's area files as nwn_gff JSON (`<target>.<ext>.json`, mark taken out) and the new blueprints they use.
type AreaFiles = (Vec<(String, Vec<u8>)>, Vec<(String, Vec<u8>)>);

/// [`AreaFiles`] of the export `e`.
fn area_files(e: &Exported) -> Result<AreaFiles> {
    let (m, res, target) = (&e.module, e.res, &e.target);
    let mut module_files = Vec::new();
    for (t, ext) in [(ResType::ARE, "are"), (ResType::GIT, "git"), (ResType::GIC, "gic")] {
        let Some(Ok(g)) = m.gff(&ResKey { resref: res, restype: t }) else {
            anyhow::ensure!(t == ResType::GIC, "the exported area has no {ext}");
            continue;
        };
        let mut json = gff_to_json(&g.to_bytes()?, ext)?;
        strip_mark(&mut json);
        if t == ResType::ARE {
            json["ResRef"] = json!({ "type": "resref", "value": target });
        }
        module_files.push((format!("{target}.{ext}.json"), serde_json::to_vec_pretty(&json)?));
    }
    let docs: Vec<Value> = module_files.iter().filter_map(|(_, b)| serde_json::from_slice(b).ok()).collect();
    let blueprints = crate::newbp::used_by(&docs.iter().collect::<Vec<_>>()).into_iter().map(|(n, t)| (n, t.into_bytes())).collect();
    Ok((module_files, blueprints))
}

/// `name`'s last export from the module it installed, as the files the review service takes.
fn pack_area(name: &str) -> Result<Packed> {
    let e = exported(name)?;
    let (module_files, blueprints) = area_files(&e)?;
    let target = e.target.clone();
    let tiles = tiles(name, &e.hak_dir)?;
    let source = e
        .module
        .get(&ResKey { resref: e.res, restype: crate::roundtrip::RESTYPE })
        .map(|b| (format!("{target}.{}", crate::roundtrip::EXT), b.to_vec()));
    Ok(Packed { name: name.to_string(), target, rework: e.rework, module_files, tiles, blueprints, sky: has_sky(&e), source })
}

/// `name`'s tile files a publish sends: its hak's, less the textures an import copied.
/// The largest file NWSync serves, as servers build it (`nwn_nwsync_write --limit-file-size=20`; its own default is 15 MB).
pub const NWSYNC_FILE_MAX: u64 = 20 << 20;

fn tiles(name: &str, hak_dir: &Path) -> Result<Arc<Pack>> {
    let copied = import_textures(name);
    let other = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let mut sorted: Vec<&String> = copied.iter().collect();
        sorted.sort();
        sorted.hash(&mut h);
        h.finish()
    };
    packed(&hak_dir.join(format!("{name}.hak")), other, |files| own_files(files, &copied))
}

/// The tile file types the review service takes (ops-api services/publish.py `FILE`).
/// (`jui`: an area's stacked tiles, which the export writes beside a bridge over walkable ground.)
const TILE_TYPES: [&str; 13] = ["mdl", "wok", "pwk", "dwk", "set", "tga", "dds", "plt", "txi", "shd", "mtr", "2da", "jui"];

/// Whether the review service takes `stem` as a tile file's name: 1 to 16 lower-case letters, digits and `_`.
pub(crate) fn publishable_stem(stem: &str) -> bool {
    (1..=16).contains(&stem.len()) && stem.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether the review service takes `file` (`stem.ext`) as a tile file.
fn publishable_file(file: &str) -> bool {
    file.rsplit_once('.').is_some_and(|(stem, ext)| publishable_stem(stem) && TILE_TYPES.contains(&ext))
}

/// `name`'s last export as a trusted service fetches it: its area files and new blueprints as JSON, without packing the tiles.
pub fn service_export(name: &str) -> Result<Value> {
    let e = exported(name)?;
    let (module_files, blueprints) = area_files(&e)?;
    let mut docs = json!({ "are": null, "git": null, "gic": null });
    for (file, bytes) in &module_files {
        if let Some(ext) = file.strip_suffix(".json").and_then(|f| f.rsplit('.').next()) {
            docs[ext] = serde_json::from_slice(bytes)?;
        }
    }
    // (Scripts are text; everything else the area uses is nwn_gff JSON.)
    let blueprints: serde_json::Map<String, Value> = blueprints
        .iter()
        .map(|(file, bytes)| match file.strip_suffix(".json") {
            Some(stem) => Ok((stem.to_string(), serde_json::from_slice(bytes)?)),
            None => Ok((file.clone(), String::from_utf8_lossy(bytes).into_owned().into())),
        })
        .collect::<Result<_>>()?;
    Ok(json!({ "name": name, "area": e.target, "new": !e.rework, "docs": docs, "blueprints": blueprints }))
}

/// The texture files imports copied from the game and the module's haks (`<import>/tex/`, lower case): an export puts
/// them in its hak so it looks right on its own, but they are the game's, so a publish doesn't send them.
fn import_textures(name: &str) -> std::collections::HashSet<String> {
    let mut dirs = vec![crate::paint::import_dir(name).join("tex")];
    for e in std::fs::read_dir(crate::workspace::exports_dir()).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().ends_with(".import") {
            dirs.push(e.path().join("tex"));
        }
    }
    dirs.iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| {
            // (as the hak names it: an import before 0.8.3 wrote names past 16 characters, which the export cuts)
            let f = e.file_name().to_string_lossy().to_lowercase();
            f.rsplit_once('.').map_or_else(|| f.clone(), |(stem, ext)| format!("{}.{ext}", nwn_bake::texture::game_name(stem)))
        })
        .collect()
}

/// The hak's files the Landscaper made: its textures that are copies an import made are left out.
fn own_files(files: Vec<(String, Vec<u8>)>, copied: &std::collections::HashSet<String>) -> Vec<(String, Vec<u8>)> {
    const TEXTURES: [&str; 3] = [".dds", ".tga", ".txi"];
    files
        .into_iter()
        .filter(|(f, _)| {
            let f = f.to_lowercase();
            !(TEXTURES.iter().any(|x| f.ends_with(x)) && copied.contains(&f))
        })
        .collect()
}

/// The shared texture library the exports carry (the review service sends it on only if the module's haks lack it).
fn library() -> Result<Option<Arc<Pack>>> {
    let Some(dir) = crate::workspace::nwn_folder("hak") else { return Ok(None) };
    library_in(&dir, crate::shared::current, crate::shared::ensure)
}

/// [`library`] from `dir`: built again first when it is behind the library and shaders, as an export would, so a publish never
/// sends an old copy over the newer one every area shares.
fn library_in(dir: &Path, current: impl Fn(&Path) -> Result<bool>, ensure: impl Fn(&Path) -> Result<bool>) -> Result<Option<Arc<Pack>>> {
    let path = dir.join(format!("{}.hak", crate::shared::HAK));
    if !path.is_file() {
        return Ok(None);
    }
    if !current(dir)? {
        ensure(dir)
            .with_context(|| format!("{}.hak is out of date and could not be built again: export again first", crate::shared::HAK))?;
    }
    packed(&path, 0, |f| f).map(Some)
}

/// [`skies`] for the areas `with_sky` (by name) that have a Landscaper sky.
fn skies_named(with_sky: &[String]) -> Result<Option<Arc<Pack>>> {
    let Some(first) = with_sky.first() else { return Ok(None) };
    let path = crate::workspace::nwn_folder("hak").context("no module folder")?.join(format!("{}.hak", crate::skies::HAK));
    anyhow::ensure!(path.is_file(), "{first} has a Landscaper sky, and its hak {}.hak is missing: export it again", crate::skies::HAK);
    packed(&path, 0, |f| f).map(Some)
}

/// Fields and files for the review service, as one multipart form.
type Form = (Vec<(&'static str, String)>, Vec<(String, String, Arc<Vec<u8>>)>);

/// Posts a multipart form to the review service; a refusal is a [`crate::review::Refused`].
pub(crate) fn post_form(path: &str, (fields, files): &Form, service: &str) -> Result<Value> {
    let (url, key) = crate::review::config().context("publishing isn't set up on this server (the review service)")?;
    let borrowed: Vec<(&str, &str, &[u8])> = files.iter().map(|(f, n, d)| (f.as_str(), n.as_str(), d.as_slice())).collect();
    let (ctype, body) = multipart(&fields.iter().map(|(k, v)| (*k, v.clone())).collect::<Vec<_>>(), &borrowed);
    // A trial has no size limit: a second more per MB sent, for the upload and the service putting it on dev.
    let timeout = std::time::Duration::from_secs(900 + (body.len() >> 20) as u64);
    let r = ureq::post(&format!("{url}{path}"))
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", &ctype)
        .timeout(timeout)
        .send_bytes(&body);
    match r {
        Ok(r) => Ok(r.into_json()?),
        Err(ureq::Error::Status(code, r)) => Err(crate::review::Refused::of(code, r.into_json().unwrap_or(Value::Null)).into()),
        Err(e) => anyhow::bail!("{service} didn't answer: {}", crate::remote::why(&e)),
    }
}

fn send(path: &str, form: &Form) -> Result<Value> {
    send_result(post_form(path, form, "the publishing service"))
}

/// Whether a dry run's refusal is an older review service's that wants the tile files themselves, not their list.
fn wants_the_files(e: &anyhow::Error) -> bool {
    e.downcast_ref::<crate::review::Refused>()
        .is_some_and(|r| r.status == 422 && (r.body["detail"].is_array() || r.detail.contains("tile files are missing")))
}

/// The service's refusal for size alone (`code` too_large, with `detail`, `size`, `limit` and `unit`): Try on dev takes any size.
fn too_large(e: &anyhow::Error) -> Option<Value> {
    e.downcast_ref::<crate::review::Refused>().filter(|r| r.body["code"] == "too_large").map(|r| r.body.clone())
}

/// Sends a check: the form naming the tile files (`listed`), or to an older review service the one with the files (`full`).
/// A check that passes packs the zips in the background, for the pull requests or a try on dev that usually follow. One refused
/// only for its size answers `{plan: null, pr_urls: null, too_large}`: it can't be published, but it can be tried on dev.
fn send_check(path: &str, listed: &Form, full: impl FnOnce() -> Result<Form>, packs: Vec<Arc<Pack>>) -> Result<Value> {
    let r = match post_form(path, listed, "the publishing service") {
        Err(e) if wants_the_files(&e) => post_form(path, &full()?, "the publishing service"),
        r => r,
    };
    let r = match r {
        Err(e) => match too_large(&e) {
            Some(why) => Ok(json!({ "plan": null, "pr_urls": null, "too_large": why })),
            None => send_result(Err(e)),
        },
        ok => ok,
    };
    if r.is_ok() {
        std::thread::spawn(move || packs.iter().for_each(|p| drop(p.zip())));
    }
    r
}

fn send_result(r: Result<Value>) -> Result<Value> {
    r.map_err(|e| match e.downcast_ref::<crate::review::Refused>() {
        Some(r) => anyhow::anyhow!("the publishing service said {}: {}", r.status, r.detail),
        None => e,
    })
}

/// A file of a form.
fn part(field: &str, file: &str, data: Vec<u8>) -> (String, String, Arc<Vec<u8>>) {
    part_of(field, file, Arc::new(data))
}

/// A hak's part of a form (`<stem>.zip`): its zip, or for a check its list of files (`<stem>.json`).
fn tiles_part(field: &str, listed_field: &str, stem: &str, pack: &Pack, listed: bool) -> Result<(String, String, Arc<Vec<u8>>)> {
    Ok(if listed {
        part(listed_field, &format!("{stem}.json"), pack.manifest())
    } else {
        part_of(field, &format!("{stem}.zip"), pack.zip()?)
    })
}

fn part_of(field: &str, file: &str, data: Arc<Vec<u8>>) -> (String, String, Arc<Vec<u8>>) {
    (field.to_string(), file.to_string(), data)
}

/// The areas being published, or handed over, now, by their export header's path: a publish reads the export's files over
/// seconds without the heavy jobs' turn, so a hand-over (serve/handover.rs) must not move them meanwhile. A count of the
/// publishes of each (a module publish names its areas again for its form), or [`MOVING`].
fn in_flight() -> std::sync::MutexGuard<'static, HashMap<PathBuf, isize>> {
    static NOW: std::sync::LazyLock<std::sync::Mutex<HashMap<PathBuf, isize>>> = std::sync::LazyLock::new(Default::default);
    NOW.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// An area being handed over, in [`in_flight`].
const MOVING: isize = -1;

/// Areas marked in [`in_flight`] until dropped.
pub(crate) struct InFlight(Vec<PathBuf>);

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut now = in_flight();
        for p in &self.0 {
            if let Some(n) = now.get_mut(p) {
                *n = if *n == MOVING { 0 } else { *n - 1 };
                if *n == 0 {
                    now.remove(p);
                }
            }
        }
    }
}

/// Marks `names` of this workspace as being published; refused for one being handed over.
fn sending(names: &[String]) -> Result<InFlight> {
    let mut now = in_flight();
    let paths: Vec<_> = names.iter().map(|n| crate::workspace::exports_dir().join(format!("{n}.json"))).collect();
    if let Some(i) = paths.iter().position(|p| now.get(p) == Some(&MOVING)) {
        anyhow::bail!("{} is being handed over to another builder: nothing was sent", names[i]);
    }
    for p in &paths {
        *now.entry(p.clone()).or_default() += 1;
    }
    Ok(InFlight(paths))
}

/// Marks area `name` of this workspace as being handed over: refused while it is being published.
pub(crate) fn moving(name: &str) -> Result<InFlight> {
    let mut now = in_flight();
    let p = crate::workspace::exports_dir().join(format!("{name}.json"));
    anyhow::ensure!(!now.contains_key(&p), "{name} is being published (or tried on dev) now: hand it over once that is done");
    now.insert(p.clone(), MOVING);
    Ok(InFlight(vec![p]))
}

/// Where `name`'s record of its hand-overs is kept (`exports/<name>.handover.json`): it moves with the area's other `exports/<name>.*`.
pub(crate) fn handover_record(name: &str) -> PathBuf {
    crate::workspace::exports_dir().join(format!("{name}.handover.json"))
}

/// Who `name` was handed over from, earliest first (none: always this builder's). A publish sends them as `handed_from`, so the
/// review service takes the earlier owners' published tiles of the area as this builder's own.
pub(crate) fn handed_from(name: &str) -> Vec<String> {
    crate::atomic::read(&handover_record(name))
        .ok()
        .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
        .and_then(|v| v["handed_from"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|u| u.as_str().map(str::to_string))
        .collect()
}

/// Packs `name`'s last export and sends it to the review service. With `dry_run`, the review service only checks
/// it and says what the PRs would hold (sent the tile files' names and blob ids, not the files).
pub fn publish(name: &str, note: &str, dry_run: bool) -> Result<Value> {
    crate::review::config().context("publishing isn't set up on this server (the review service)")?;
    let _sending = sending(&[name.to_string()])?;
    let a = pack_area(name)?;
    let lib = library()?;
    let sky = skies(&[&a])?;
    let mut fields = vec![
        ("user", crate::workspace::acting_user()),
        ("name", name.to_string()),
        ("area", a.target.clone()),
        ("new", (!a.rework).to_string()),
        ("export", crate::export_id::export_id(name)?),
        ("note", note.chars().take(300).collect()),
        ("dry_run", dry_run.to_string()),
    ];
    let handed = handed_from(name);
    if !handed.is_empty() {
        fields.push(("handed_from", serde_json::to_string(&handed)?));
    }
    let form = |listed: bool| -> Result<Form> {
        let mut files = vec![
            part("module_files", "module.zip", zip_of(&a.module_files)?),
            tiles_part("hak_files", "hak_manifest", "tiles", &a.tiles, listed)?,
        ];
        if let Some(lib) = &lib {
            files.push(tiles_part("library_files", "library_manifest", "library", lib, listed)?);
        }
        if let Some(sky) = &sky {
            files.push(tiles_part("skies_files", "skies_manifest", "skies", sky, listed)?);
        }
        if !a.blueprints.is_empty() {
            files.push(part("blueprint_files", "blueprints.zip", zip_of(&a.blueprints)?));
        }
        // (A part of its own: a review service that doesn't know it yet takes the rest as before.)
        if let Some((file, b)) = &a.source {
            files.push(part_of("area_source", file, Arc::new(b.clone())));
        }
        Ok((fields.clone(), files))
    };
    let path = "/api/v1/areas/publish";
    if !dry_run {
        return send(path, &form(false)?);
    }
    send_check(path, &form(true)?, || form(false), std::iter::once(a.tiles.clone()).chain(lib.clone()).chain(sky.clone()).collect())
}

/// Several areas of one module as one pair of PRs.
pub fn publish_module(names: &[String], note: &str, dry_run: bool) -> Result<Value> {
    let path = "/api/v1/areas/publish-module";
    let dry = |mut f: Form| {
        f.0.push(("dry_run", dry_run.to_string()));
        f
    };
    if !dry_run {
        return send(path, &dry(module_form(names, note)?));
    }
    let (listed, packs) = module_form_of(names, note, true)?;
    send_check(path, &dry(listed), || Ok(dry(module_form(names, note)?)), packs)
}

/// `names`' last exports as `publish-module`'s form, without `dry_run` (Try on dev sends the same).
pub(crate) fn module_form(names: &[String], note: &str) -> Result<Form> {
    Ok(module_form_of(names, note, false)?.0)
}

/// [`module_form`], or (`listed`, a check) naming the tile files instead of sending them; and the packs it is made of.
fn module_form_of(names: &[String], note: &str, listed: bool) -> Result<(Form, Vec<Arc<Pack>>)> {
    crate::review::config().context("publishing isn't set up on this server (the review service)")?;
    anyhow::ensure!(!names.is_empty(), "no areas to publish");
    let _sending = sending(names)?;
    let mut meta = Vec::new();
    let mut files = Vec::new();
    let mut packs = Vec::new();
    let mut blueprints: std::collections::BTreeMap<String, Vec<u8>> = Default::default();
    let mut with_sky = Vec::new();
    for n in names {
        let a = pack_area(n).with_context(|| n.clone())?;
        blueprints.extend(a.blueprints.iter().cloned());
        if a.sky {
            with_sky.push(a.name.clone());
        }
        let mut entry = module_entry(&a, &area_folder(&a.target));
        entry["export"] = crate::export_id::export_id(n)?.into();
        let handed = handed_from(n);
        if !handed.is_empty() {
            entry["handed_from"] = json!(handed);
        }
        meta.push(entry);
        files.push(part(&format!("module_{}", a.name), "module.zip", zip_of(&a.module_files)?));
        if let Some((file, b)) = &a.source {
            files.push(part_of(&format!("source_{}", a.name), file, Arc::new(b.clone())));
        }
        files.push(tiles_part(&format!("hak_{}", a.name), &format!("hakmanifest_{}", a.name), "tiles", &a.tiles, listed)?);
        packs.push(a.tiles.clone());
    }
    if let Some(lib) = library()? {
        files.push(tiles_part("library_files", "library_manifest", "library", &lib, listed)?);
        packs.push(lib);
    }
    if let Some(sky) = skies_named(&with_sky)? {
        files.push(tiles_part("skies_files", "skies_manifest", "skies", &sky, listed)?);
        packs.push(sky);
    }
    if !blueprints.is_empty() {
        files.push(part("blueprint_files", "blueprints.zip", zip_of(&blueprints.into_iter().collect::<Vec<_>>())?));
    }
    let fields = vec![
        ("user", crate::workspace::acting_user()),
        ("note", note.chars().take(300).collect()),
        ("areas", serde_json::to_string(&meta)?),
    ];
    Ok(((fields, files), packs))
}

/// One area of `publish-module`'s `areas` list: its `kind` is the group its files go in, as in a package ([`area_folder`]).
fn module_entry(a: &Packed, kind: &str) -> Value {
    json!({ "name": a.name, "area": a.target, "new": !a.rework, "kind": kind })
}

/// Where a new area's files go in the module's source: the folder the same area is already in (in the module checkout), else
/// `LANDSCAPER_AREA_FOLDER` (see config::Layout). Relative to the areas folder; empty when areas sit directly in it.
fn area_folder(target: &str) -> String {
    let layout = crate::config::Layout::from_env();
    area_folder_in(&layout, &layout.areas_dir(), target)
}

/// [`area_folder`] with the layout and the checkout's areas folder given.
fn area_folder_in(layout: &crate::config::Layout, areas: &Path, target: &str) -> String {
    for e in std::fs::read_dir(areas).into_iter().flatten().flatten() {
        if e.path().join(format!("{target}.are.json")).is_file() {
            return e.file_name().to_string_lossy().into_owned();
        }
    }
    layout.area_folder.clone()
}

/// What `names`' last exports are, as a package for a team to commit to its own module: files in the layout of the module's
/// source (nasher's JSON), `haks/<area>/` for each area's tile files, and a `MANIFEST.md`. Returns the files and a plan of
/// what is in it (the shape Publish's check shows).
pub fn package(names: &[String]) -> Result<(Vec<(String, Vec<u8>)>, Value)> {
    anyhow::ensure!(!names.is_empty(), "no areas to package");
    let layout = crate::config::Layout::from_env();
    let mut files: std::collections::BTreeMap<String, Vec<u8>> = Default::default();
    let mut manifest = String::from(
        "# Landscaper package\n\nFiles in the layout of the module's source (nasher's JSON): copy them into the module's repository, \
         build the haks, and commit.\n\n",
    );
    let (mut areas, mut new_areas, mut tile_files) = (Vec::new(), Vec::new(), 0usize);
    let mut blueprints: std::collections::BTreeMap<String, Vec<u8>> = Default::default();
    let mut notes = Vec::new();
    let mut with_sky = Vec::new();
    for n in names {
        let a = pack_area(n).with_context(|| n.clone())?;
        if a.sky {
            with_sky.push(a.name.clone());
        }
        let folder = area_folder(&a.target);
        for (f, b) in a.module_files.iter().chain(&a.source) {
            files.insert(crate::config::rel(&[&layout.areas, &folder, f]), b.clone());
        }
        for (f, b) in &a.tiles.files {
            files.insert(format!("haks/{}/{f}", a.name), b.clone());
        }
        tile_files += a.tiles.files.len();
        blueprints.extend(a.blueprints.iter().cloned());
        manifest += &format!(
            "- **{}** ({}): `{}/`, tile files in `haks/{}/` (put them in a hak that your module lists)\n",
            a.target,
            if a.rework { "replaces the area of that name" } else { "a new area" },
            crate::config::rel(&[&layout.areas, &folder]),
            a.name
        );
        areas.push(a.target.clone());
        if !a.rework {
            new_areas.push(a.target.clone());
        }
    }
    let lib = library()?;
    if let Some(lib) = &lib {
        for (f, b) in &lib.files {
            files.insert(format!("haks/{}/{f}", crate::shared::HAK), b.clone());
        }
        manifest +=
            &format!("- the shared texture library every Landscaper area uses: `haks/{}/` (one hak for all areas)\n", crate::shared::HAK);
    }
    let sky = skies_named(&with_sky)?;
    if let Some(sky) = &sky {
        for (f, b) in &sky.files {
            files.insert(format!("haks/{}/{f}", crate::skies::HAK), b.clone());
        }
        manifest += &format!(
            "- the Landscaper skies {} use{}: `haks/{h}/`, with a `skyboxes.2da` that is your module's with their rows added. List \
             `{h}` above every hak of your module that has its own `skyboxes.2da`\n",
            with_sky.join(", "),
            if with_sky.len() == 1 { "s" } else { "" },
            h = crate::skies::HAK
        );
    }
    for (f, b) in &blueprints {
        let path = if let Some(ext) = f.strip_suffix(".json").and_then(|s| s.rsplit('.').next()) {
            crate::config::rel(&[&layout.blueprint_rel(ext), f])
        } else {
            crate::config::rel(&[&layout.scripts, "landscaper", f])
        };
        files.insert(path, b.clone());
    }
    if !blueprints.is_empty() {
        manifest += &format!(
            "- new blueprints, conversations and scripts: {}\n",
            blueprints.keys().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")
        );
    }
    // A new area goes into the module's area list: written out when there is a checkout to start from.
    if !new_areas.is_empty() {
        let ifo_path = layout.ifo_path();
        match std::fs::read(&ifo_path).ok().and_then(|d| serde_json::from_slice::<Value>(&d).ok()) {
            Some(mut ifo) => {
                let list = ifo["Mod_Area_list"]["value"].as_array_mut();
                if let Some(list) = list {
                    for a in &new_areas {
                        if !list.iter().any(|x| x["Area_Name"]["value"] == json!(a)) {
                            list.push(json!({ "__struct_id": 6, "Area_Name": { "type": "resref", "value": a } }));
                        }
                    }
                    files.insert(layout.ifo.clone(), (serde_json::to_string_pretty(&ifo)? + "\n").into_bytes());
                    manifest += &format!("- `{}`: your module's with the new area(s) added to `Mod_Area_list`\n", layout.ifo);
                }
            }
            None => {
                manifest += &format!("\nAdd the new area(s) to `Mod_Area_list` in `{}`: {}\n", layout.ifo, new_areas.join(", "));
                notes.push(format!("add {} to Mod_Area_list in module.ifo.json (no module checkout to do it from)", new_areas.join(", ")));
            }
        }
    }
    files.insert("MANIFEST.md".to_string(), manifest.into_bytes());
    let plan = json!({
        "area": areas.join(", "), "areas": areas, "new": new_areas.len() == areas.len(),
        "module_files": files.keys().filter(|k| !k.starts_with("haks/") && *k != "MANIFEST.md").collect::<Vec<_>>(),
        "hak_files": tile_files, "library": lib.is_some(), "skies": sky.is_some(), "warnings": notes, "review": "",
    });
    Ok((files.into_iter().collect(), plan))
}

/// A zip of the package's files.
pub fn package_zip(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    zip_of(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_area_with_a_landscaper_sky_carries_the_skies_hak() {
        let ours = |r: u8| r == 33;
        assert!(needs_sky(33, false, ours), "an installed sky's row");
        assert!(needs_sky(40, true, ours), "a row from 32 up in a module that lists the skies' hak");
        assert!(!needs_sky(40, false, ours), "a module's own row, no skies' hak: nothing changes");
        assert!(!needs_sky(1, true, ours), "a stock sky");
    }

    #[test]
    fn an_imports_copied_textures_stay_out_of_the_publish() {
        let copied: std::collections::HashSet<String> = ["tcn01_cobb02.dds", "ttr01_runes.txi"].map(String::from).into();
        let files = ["hlint_mai_a01.mdl", "TCN01_COBB02.dds", "ttr01_runes.txi", "hlint_mai_a01.dds", "hlint_mai.set"]
            .map(|f| (f.to_string(), vec![1u8]));
        let kept: Vec<String> = own_files(files.into(), &copied).into_iter().map(|(f, _)| f).collect();
        assert_eq!(kept, ["hlint_mai_a01.mdl", "hlint_mai_a01.dds", "hlint_mai.set"]);
    }

    #[test]
    fn the_mark_is_taken_out_everywhere() {
        let mut v = json!({
            "Comments": { "type": "cexostring", "value": "keep\nref:abc123" },
            "VarTable": { "type": "list", "value": [{ "Name": { "type": "cexostring", "value": "ls_ref" } }] },
            "Placeable List": { "type": "list", "value": [
                { "VarTable": { "type": "list", "value": [
                    { "Name": { "type": "cexostring", "value": "ls_ref" } },
                    { "Name": { "type": "cexostring", "value": "mine" } } ] } },
                { "VarTable": { "type": "list", "value": [{ "Name": { "type": "cexostring", "value": "ls_ref" } }] } } ] },
        });
        strip_mark(&mut v);
        assert_eq!(v["Comments"]["value"], "keep");
        assert!(v.get("VarTable").is_none());
        let list = v["Placeable List"]["value"].as_array().unwrap();
        assert_eq!(list[0]["VarTable"]["value"].as_array().unwrap().len(), 1);
        assert_eq!(list[0]["VarTable"]["value"][0]["Name"]["value"], "mine");
        assert!(list[1].get("VarTable").is_none());
    }

    #[test]
    fn publish_module_sends_the_group_the_areas_files_go_in_not_always_core() {
        // It used to send "kind": "core" whatever the layout said.
        let layout =
            |pairs: &[(&str, &str)]| crate::config::Layout::from(&|k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()));
        let areas = std::env::temp_dir().join(format!("ls-publish-kind-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(areas.join("towns")).unwrap();
        std::fs::write(areas.join("towns/elmwood.are.json"), "{}").unwrap();
        let packed = |target: &str, rework: bool| Packed {
            name: "mine".into(),
            target: target.into(),
            rework,
            module_files: Vec::new(),
            tiles: Arc::new(Pack::new(Vec::new())),
            blueprints: Vec::new(),
            sky: false,
            source: None,
        };
        let kind = |l: &crate::config::Layout, target: &str| area_folder_in(l, &areas, target);
        // nasher's layout (the default): new areas in no group.
        let nasher = layout(&[]);
        assert_eq!(
            module_entry(&packed("newarea", false), &kind(&nasher, "newarea")),
            json!({ "name": "mine", "area": "newarea", "new": true, "kind": "" })
        );
        // The folders layout, and a group of the team's own.
        assert_eq!(module_entry(&packed("newarea", false), &kind(&layout(&[("LANDSCAPER_LAYOUT", "folders")]), "newarea"))["kind"], "core");
        let towns = layout(&[("LANDSCAPER_LAYOUT", "folders"), ("LANDSCAPER_AREA_FOLDER", "/wild/")]);
        assert_eq!(module_entry(&packed("newarea", false), &kind(&towns, "newarea"))["kind"], "wild");
        // Set but empty: no group, even with the folders layout.
        assert_eq!(kind(&layout(&[("LANDSCAPER_LAYOUT", "folders"), ("LANDSCAPER_AREA_FOLDER", "")]), "newarea"), "");
        // A rework goes where the area already is in the module checkout.
        assert_eq!(
            module_entry(&packed("elmwood", true), &kind(&nasher, "elmwood")),
            json!({ "name": "mine", "area": "elmwood", "new": false, "kind": "towns" })
        );
        let _ = std::fs::remove_dir_all(&areas);
    }

    #[test]
    fn a_tile_file_is_named_as_the_review_service_takes_it() {
        assert!(publishable_file("spg_docks_s0.mtr") && publishable_file("ls_tr_fs.shd") && publishable_file("abcdefghijklmnop.dds"));
        assert!(publishable_file("canyon.jui"), "an area's stacked tiles");
        // A hak texture's name with `-` (a tree MTR is named after its texture), too long, upper case, or a type it won't take.
        for f in ["rexvpotted-plant.mtr", "abcdefghijklmnopq.dds", "Tree01.mtr", "area.are", "noext"] {
            assert!(!publishable_file(f), "{f}");
        }
    }

    #[test]
    fn a_blob_id_is_gits() {
        // `printf hello | git hash-object --stdin`
        assert_eq!(blob_sha(b"hello"), "b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0");
        assert_eq!(blob_sha(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
    }

    #[test]
    fn an_out_of_date_shared_hak_is_built_again_before_it_is_sent() {
        let dir = std::env::temp_dir().join(format!("ls-publish-lib-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |text: &[u8]| {
            let mut w = mg_erf::ErfWriter::new(*b"HAK ");
            w.add(mg_core::ResRef::from_str("ls_tp_fs").unwrap(), ResType::SHD, text).unwrap();
            std::fs::write(dir.join(format!("{}.hak", crate::shared::HAK)), w.to_bytes().unwrap()).unwrap();
        };
        let shader = |p: &Pack| serde_json::from_slice::<Value>(&p.manifest()).unwrap()["ls_tp_fs.shd"].clone();
        // (No shared hak: nothing to send, nothing built.)
        let none = library_in(&dir, |_| panic!("not asked"), |_| panic!("not built")).unwrap();
        assert!(none.is_none());
        write(b"old");
        let current = library_in(&dir, |_| Ok(true), |_| panic!("a current hak is not built again")).unwrap().unwrap();
        assert_eq!(shader(&current), json!([blob_sha(b"old"), 3]));
        let rebuilt = library_in(
            &dir,
            |_| Ok(false),
            |_| {
                write(b"newer");
                Ok(true)
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(shader(&rebuilt), json!([blob_sha(b"newer"), 5]), "the rebuilt hak is sent, not the old one");
        let failed = library_in(&dir, |_| Ok(false), |_| anyhow::bail!("no texture library")).err().expect("an error");
        assert!(format!("{failed:#}").contains("export again first"), "{failed:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hak_is_packed_once_until_it_changes() {
        let dir = std::env::temp_dir().join(format!("ls-publish-pack-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let hak = dir.join("area.hak");
        let write = |text: &[u8]| {
            let mut w = mg_erf::ErfWriter::new(*b"HAK ");
            w.add(mg_core::ResRef::from_str("area").unwrap(), ResType::SET, text).unwrap();
            w.add(mg_core::ResRef::from_str("area_a01").unwrap(), ResType::DDS, b"dds").unwrap();
            std::fs::write(&hak, w.to_bytes().unwrap()).unwrap();
        };
        write(b"one");
        let made = std::sync::atomic::AtomicUsize::new(0);
        let pack = |other| {
            packed(&hak, other, |f| {
                made.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                f
            })
            .unwrap()
        };
        let (a, b) = (pack(1), pack(1));
        assert!(Arc::ptr_eq(&a, &b) && made.load(std::sync::atomic::Ordering::SeqCst) == 1);
        assert!(Arc::ptr_eq(&a.zip().unwrap(), &b.zip().unwrap()));
        let m: Value = serde_json::from_slice(&a.manifest()).unwrap();
        assert_eq!(m["area.set"], json!([blob_sha(b"one"), 3]));
        assert_eq!(m["area_a01.dds"], json!([blob_sha(b"dds"), 3]));
        // Other files chosen, or the hak exported again: packed again.
        assert!(!Arc::ptr_eq(&a, &pack(2)));
        write(b"three");
        let c = pack(2);
        assert!(!Arc::ptr_eq(&a, &c) && made.load(std::sync::atomic::Ordering::SeqCst) == 3);
        assert_eq!(serde_json::from_slice::<Value>(&c.manifest()).unwrap()["area.set"], json!([blob_sha(b"three"), 5]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_older_review_service_is_sent_the_files() {
        let refused = |status, detail: Value| anyhow::Error::from(crate::review::Refused::of(status, json!({ "detail": detail })));
        // FastAPI's own refusal of a form without hak_files, and publish-module's.
        assert!(wants_the_files(&refused(422, json!([{ "loc": ["body", "hak_files"], "msg": "Field required" }]))));
        assert!(wants_the_files(&refused(422, json!("bay1: the area files or the tile files are missing"))));
        assert!(!wants_the_files(&refused(422, json!("bay1.mdl already exists in nwn-haks (tilesets/x) with different content"))));
        assert!(!wants_the_files(&refused(502, json!("can't list nwn-haks"))));
    }

    #[test]
    fn a_refusal_for_size_alone_can_still_be_tried_on_dev() {
        let body = json!({ "detail": "lsforest: the tile files are 476 MB, more than the 200 MB a publish takes", "code": "too_large",
                           "size": 499_122_176, "limit": 209_715_200, "unit": "bytes" });
        let e = anyhow::Error::from(crate::review::Refused::of(422, body.clone()));
        assert_eq!(too_large(&e), Some(body));
        assert_eq!(too_large(&anyhow::Error::from(crate::review::Refused::of(422, json!({ "detail": "bad area name" })))), None);
        assert_eq!(too_large(&anyhow::anyhow!("the publishing service didn't answer")), None);
    }

    #[test]
    fn multipart_has_every_field_and_file() {
        let (ctype, body) = multipart(&[("a", "1".into())], &[("f", "x.zip", &[1, 2, 3])]);
        let boundary = ctype.split("boundary=").nth(1).unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"a\"\r\n\r\n1\r\n") && text.contains("filename=\"x.zip\""));
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
    }
}
