// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Landscaper's own skies: the game's low-sun models by day too, so an evening look has an evening sky with no sky pack
//! installed. An area that is always day shows only its sky's DAY model, and a cycling one shows it for most of the day; no row of
//! the game's has a dusk there. They need no files: each is a row in [`super::HAK`]'s `skyboxes.2da`.

use super::*;

/// The catalog's `pack` of these skies. It has no record among the packs: there is nothing to download or remove.
const PACK: &str = "landscaper";

/// Id, name, the preset it suits, and its models at dawn, by day, at dusk and by night.
///
/// Desert Clear's dawn is a low sun over a pale warm horizon, which suits an evening as well. Grass Clear's own don't: its dusk is
/// deep purple, its dawn mostly blue.
const SKIES: [(&str, &str, &str, [&str; 4]); 3] = [
    ("ls-evening", "Evening", "dusk", ["dskyda_001", "dskyda_001", "dskyd_001", "skyn_001"]),
    ("ls-early", "Early morning", "dawn", ["dskyda_001", "dskyda_001", "dskyda_001", "skyn_001"]),
    ("ls-low-sun", "Low sun", "golden", ["dskyda_001", "dskyda_001", "dskyd_001", "dskyn_001"]),
];

/// Puts these skies in the module's sky library, each on a free row, where they aren't there yet.
pub(super) fn ensure() -> Result<()> {
    let game = module_game()?;
    let has = |r: &str, t: ResType| below_ours(game, r, t).is_some();
    ensure_in(&sky_dir(), &Module { table: module_table(game)?, has: &has })
}

pub(super) fn ensure_in(dir: &Path, module: &Module<'_>) -> Result<()> {
    let _one = lock();
    let mut library = Library::open(dir)?;
    let mut changed = false;
    for (id, name, preset, m) in SKIES {
        let models = Models { dawn: m[0].into(), day: m[1].into(), dusk: m[2].into(), night: m[3].into() };
        let mut sky = json!({ "id": id, "name": name, "preset": preset, "models": models, "pack": PACK });
        let had = library.sky(id).cloned();
        // (a pack's own sky of this id stays the pack's)
        if had.as_ref().is_some_and(|h| h["pack"] != PACK) || !m.iter().all(|r| (module.has)(r, ResType::MDL)) {
            continue;
        }
        // Its row stays while the module leaves it free: areas exported with it name it.
        let kept = had.as_ref().and_then(|h| h["row"].as_u64()).map(|r| r as usize).filter(|&r| free_for(&module.table, r, &sky));
        let others: BTreeSet<usize> =
            library.skies.iter().filter(|s| s["id"] != id).filter_map(|s| s["row"].as_u64()).map(|r| r as usize).collect();
        sky["row"] = match kept.filter(|r| !others.contains(r)) {
            Some(r) => r,
            None => choose_rows(&module.table, &others, 1)?,
        }
        .into();
        if had.as_ref() != Some(&sky) {
            library.skies.retain(|s| s["id"] != id);
            library.skies.push(sky);
            changed = true;
        }
    }
    if changed { library.save() } else { Ok(()) }
}
