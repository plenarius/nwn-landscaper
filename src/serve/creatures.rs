// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Creatures' looks without a review service: nwn-bake bakes a creature blueprint here, from this machine's game, into the same
//! files the service gives (`scene.json`, `tex/`). A bake is kept under a name made from all it was made of (the blueprint with
//! the items it wears, the game's files, the baker's version), so a change to any of them is another bake.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// The most the kept bakes take on disk; past it the oldest go.
const DISK_MAX: u64 = 400 << 20;

/// The folder of the kept bakes.
fn dir() -> PathBuf {
    crate::paint::data_dir().join("cache").join("creatures")
}

/// The file `file` (`scene.json`, `tex/<name>`) of the bake `key`, both already checked by the caller; None when there is none.
pub(super) fn file(key: &str, file: &str) -> Option<Vec<u8>> {
    std::fs::read(dir().join(key).join(file)).ok()
}

/// The creature blueprint `resref` baked, in `look` (its row of `appearance.2da`) when it wears another than its own, unless it is
/// kept already: its key (64 hexadecimal digits).
#[cfg(not(target_family = "wasm"))]
pub(super) fn bake(resref: &str, look: Option<u16>) -> Result<String> {
    use std::sync::{Mutex, OnceLock, PoisonError};

    // One at a time: a bake holds the creature's models and textures in memory.
    static ONE: Mutex<()> = Mutex::new(());
    static GPU: OnceLock<Option<mg_render::Gpu>> = OnceLock::new();

    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let opened = crate::models::opened()?;
    let mut gff = mg_gff::Gff::new(*b"UTC ");
    gff.root = crate::things::dressed(&opened.data, resref)?;
    if let Some(row) = look {
        gff.root.set("Appearance_Type", mg_gff::Value::Word(row));
    }
    let utc = gff.to_bytes()?;
    let key = crate::export_id::sha256_bytes(&[&utc, crate::models::files_mark(opened).as_bytes(), env!("CARGO_PKG_VERSION").as_bytes()]);
    let kept = dir().join(&key);
    if kept.join("scene.json").is_file() {
        return Ok(key);
    }
    let gpu = GPU.get_or_init(nwn_bake::creature::gpu).as_ref().context("no graphics driver to load creatures' models with")?;
    let making = dir().join(format!("{key}.{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&making);
    let done = nwn_bake::creature::bake_creature(&opened.data, gpu, &utc, &nwn_bake::items::Items::game(), &making, "pause1", 0.0)
        .and_then(|_| Ok(std::fs::rename(&making, &kept)?));
    if let Err(e) = done {
        let _ = std::fs::remove_dir_all(&making);
        return Err(e.context(format!("baking {resref}")));
    }
    prune(&dir(), &key, DISK_MAX);
    Ok(key)
}

#[cfg(target_family = "wasm")]
pub(super) fn bake(_resref: &str, _look: Option<u16>) -> Result<String> {
    anyhow::bail!("creatures aren't drawn in the browser's own engine")
}

/// Takes the oldest bakes in `dir` away until the rest take `max` bytes, `keep` never.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
fn prune(dir: &Path, keep: &str, max: u64) {
    let size = |p: &Path| -> u64 {
        [p.to_path_buf(), p.join("tex")]
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flat_map(Iterator::flatten)
            .filter_map(|f| f.metadata().ok())
            .filter(std::fs::Metadata::is_file)
            .map(|m| m.len())
            .sum()
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut all: Vec<_> = entries
        .flatten()
        .filter(|e| e.file_name() != keep)
        .filter_map(|e| {
            let made = std::fs::metadata(e.path().join("scene.json")).or_else(|_| e.metadata()).ok()?;
            Some((made.modified().ok()?, size(&e.path()), e.path()))
        })
        .collect();
    all.sort();
    let mut total = size(&dir.join(keep)) + all.iter().map(|b| b.1).sum::<u64>();
    for (_, bytes, path) in all {
        if total <= max {
            return;
        }
        if std::fs::remove_dir_all(&path).is_ok() {
            total -= bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_bakes_go_first_and_never_the_new_one() {
        let dir = std::env::temp_dir().join(format!("ls-creatures-{}", std::process::id()));
        for (i, name) in ["a", "b", "c"].iter().enumerate() {
            let tex = dir.join(name).join("tex");
            std::fs::create_dir_all(&tex).unwrap();
            std::fs::write(tex.join("t.webp"), vec![0; 100]).unwrap();
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000 * (i as u64 + 1));
            std::fs::File::create(dir.join(name).join("scene.json")).unwrap().set_modified(at).unwrap();
        }
        prune(&dir, "a", 250);
        let left: Vec<bool> = ["a", "b", "c"].iter().map(|n| dir.join(n).exists()).collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(left, [true, false, true]);
    }
}
