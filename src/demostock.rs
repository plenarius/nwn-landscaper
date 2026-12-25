// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The game's stock placeables for the web demo (docs/DESIGN-web-demo.md, "The stock placeables"): each placeable model, its
//! walkmesh and its textures as the game has them, the tables and shaders the engine reads with them, and the Place panel's
//! lists as the engine gives them; and the game's skies, each row of `skyboxes.2da` with its models and textures. The page
//! fetches a model's files when an area or a panel first needs it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result};
use mg_core::ResType;

/// What the page puts in the engine's `override` before anything else: the tables a model's footprint and an object-mode
/// placeable read, the skies' table (which decides a sky pack's rows, and an export's `ls_skies` copies), and the three
/// shaders an export's tiles are made from.
const START: [(&str, ResType); 6] = [
    ("surfacemat", ResType::TWODA),
    ("placeables", ResType::TWODA),
    ("skyboxes", ResType::TWODA),
    ("fslit", ResType::SHD),
    ("vslit", ResType::SHD),
    ("inc_lighting", ResType::SHD),
];

/// The textures the engine and the editor build with by name: walls, fences, hedges, their ready-made looks, ivy and weeds, bridges,
/// entrances, wear and moss, and those the showcase areas chose. The engine reads them as it builds, so they are put in at the
/// start too; without one it refuses the wall or bridge, and the page shows nothing where it stands.
const BUILT: &str = "plc_driftwood plc_rope01 tcm02_cobble01 tcm02_flrslabs01 tcm02_rock05 tcm02_wood01 tcm02_wood03 tcn01_brick03 \
    tcn01_stone18 tdm01_moss01 tdm01_rock03 tdr01_e_plt01 tin01_plank tni01_bark01 \
    tni01_irony tni02_stone01 tno01_bark02 tno01_bark04 tno01_ivy01 tno01_ivy03 tno01_leaves04 tno01_leaves08 tno01_metal01 \
    tno01_rock00 tno01_roof7 tno01_stone06 tno01_stucco1 tno01_window01 tno01_wood011 tno01_wood02 tno01_wood04 trm02_bark01 \
    trm02_bark04 trm02_branch02 trm02_bush01 trm02_grass3d trm02_ivy01 trm02_leaf01 trm02_leaves04 trm02_plants trm02_rock01 \
    trm02_rock02 trm02_stone06 trm02_treefol04 trm02_wall01 trm02_wood01 trm02_wood02 trm02_wood04 trs02_metal01 trs02_rock01 \
    ttd01_bark01 ttd01_rock00 ttd01_stone06 ttd01_wood04 ttf01_rock00 ttf02_grass01 ttf02_leaves02 ttf02_stone06 \
    ttf02_treefol03 tti01_rock3 ttr01_rock00 ttr01_stone06 ttr01_treefol04 ttr01_wood03 tts01_rock00 tts01_stone18 \
    tts02_metal03 tts02_rock00 tts02_rock03 tts02_wood01 tts02_wood05 ttu01_rock3 twc03_stone03 twc03_wood02";

/// The game's gates that hang in walls (wall/gate.rs), read with the wall and so put in at the start too.
const GATES: [&str; 3] = ["trm_udoor_09", "trm_udoor_10", "trm_udoor_11"];

/// The star the editor draws at a lamp's light.
const FLARE: &str = "fxpa_flare";

/// Writes the stock placeables of the game (`NWN_ROOT`, no haks) into `out`: `res/` (the files), `index.json` (each model's
/// files, each texture's file, the files to load at start), `placeables.json` and `placeable-groups.json` (the answers of
/// `/api/placeables` and `/api/placeable-groups`). Prints the count and size.
#[expect(clippy::disallowed_macros, reason = "the command's output: what it wrote")]
pub fn write(out: &Path) -> Result<()> {
    let game = crate::models::game()?;
    anyhow::ensure!(crate::models::editor_haks().list.is_empty(), "the demo's placeables are the game's own: unset LANDSCAPER_HAKS");
    let res = out.join("res");
    std::fs::create_dir_all(&res)?;
    let mut bytes = 0u64;
    let mut put = |name: &str, t: ResType, data: &[u8]| -> Result<String> {
        let file = format!("{name}.{}", t.extension().context("a type with no extension")?);
        std::fs::write(res.join(&file), data).with_context(|| format!("writing {file}"))?;
        bytes += data.len() as u64;
        Ok(file)
    };
    let mut start = Vec::new();
    for (name, t) in START {
        start.push(put(name, t, &game.resman.get_named(name, t).with_context(|| format!("the game has no {name}"))?)?);
    }
    // (Not the buildings: each would bring whole tiles for every visitor to fetch.)
    let list: Vec<_> = crate::models::placeables(game)?.iter().filter(|p| p.row.is_some()).cloned().collect();
    let mut models: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut textures: BTreeMap<String, String> = BTreeMap::new();
    let mut unread = BTreeSet::new();
    let wanted: BTreeSet<&str> = list.iter().filter(|p| p.source.is_some()).map(|p| p.model.as_str()).chain(GATES).collect();
    // (what their flames, smoke and glows are drawn with: the page asks for each by its name)
    let mut effects = BTreeSet::from([FLARE.to_string()]);
    for model in wanted {
        let Ok(flat) = nwn_bake::flatten(game, model) else {
            unread.insert(model.to_string());
            continue;
        };
        let data = game.resman.get_named(model, ResType::MDL)?;
        if let Ok(mdl) = mg_mdl::Model::read(&data) {
            effects.extend(crate::models::effects_of(&mdl).into_iter().map(|e| e.texture));
        }
        let mut files = vec![put(model, ResType::MDL, &data)?];
        if let Ok(pwk) = game.resman.get_named(model, ResType::PWK) {
            files.push(put(model, ResType::PWK, &pwk)?);
        }
        for (texture, _, _) in &flat.groups {
            if let Some(file) = textures.get(texture) {
                files.push(file.clone());
            } else if let Some((t, data)) = nwn_bake::texture::image(game, texture) {
                let file = put(texture, t, &data)?;
                textures.insert(texture.clone(), file.clone());
                files.push(file);
            }
        }
        files.dedup();
        models.insert(model.to_string(), files);
    }
    for name in BUILT.split_whitespace().map(str::to_string).chain(effects) {
        if textures.contains_key(&name) {
            continue;
        }
        if let Some((t, data)) = nwn_bake::texture::image(game, &name) {
            let file = put(&name, t, &data)?;
            textures.insert(name, file);
        } else {
            unread.insert(name);
        }
    }
    start.extend(BUILT.split_whitespace().filter_map(|name| textures.get(name)).cloned());
    start.extend(GATES.iter().filter_map(|model| models.get(*model)).flatten().cloned());
    start.sort();
    start.dedup();
    // The game's skies: `row-<n>` (as /api/sky-picture names it) to its models, each model's files under `models`.
    let table = game.resman.get_named("skyboxes", ResType::TWODA)?;
    let table = mg_2da::TwoDa::parse(&table, game.codepage()).map_err(|e| anyhow::anyhow!("skyboxes.2da: {e}"))?;
    let mut skies: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in 0..table.rows.len() {
        let mut row_models = Vec::new();
        for col in ["DAWN", "DAY", "DUSK", "NIGHT"] {
            let Some(model) = table.get(row, col).map(|m| m.trim().to_ascii_lowercase()).filter(|m| !m.is_empty() && m != "****") else {
                continue;
            };
            if !models.contains_key(&model) {
                let Ok(bytes) = game.resman.get_named(&model, ResType::MDL) else {
                    unread.insert(model);
                    continue;
                };
                let Ok(mdl) = mg_mdl::Model::read(&bytes) else {
                    unread.insert(model);
                    continue;
                };
                let mut files = vec![put(&model, ResType::MDL, &bytes)?];
                for node in &mdl.nodes {
                    let Some(texture) = node.mesh().and_then(|m| m.textures[0].as_deref()).map(|t| t.trim().to_ascii_lowercase()) else {
                        continue;
                    };
                    if texture.is_empty() || texture == "null" {
                        continue;
                    }
                    if let Some(file) = textures.get(&texture) {
                        files.push(file.clone());
                    } else if let Some((t, data)) = nwn_bake::texture::image(game, &texture) {
                        let file = put(&texture, t, &data)?;
                        textures.insert(texture.clone(), file.clone());
                        files.push(file);
                    }
                }
                files.sort();
                files.dedup();
                models.insert(model.clone(), files);
            }
            row_models.push(model);
        }
        row_models.dedup();
        if !row_models.is_empty() {
            skies.insert(format!("row-{row}"), row_models);
        }
    }
    let index = serde_json::json!({ "start": start, "models": models, "textures": textures, "skies": skies });
    std::fs::write(out.join("index.json"), serde_json::to_vec(&index)?)?;
    std::fs::write(out.join("placeables.json"), serde_json::to_vec(&serde_json::json!({ "placeables": list }))?)?;
    let plants = crate::plants::plants(game)?;
    let groups = serde_json::json!({ "large_from": crate::plants::LARGE_FROM, "max_width": crate::plants::MAX_WIDTH, "plants": &*plants });
    std::fs::write(out.join("placeable-groups.json"), serde_json::to_vec(&groups)?)?;
    println!(
        "{}: {} models, {} textures, {} skies, {:.1} MB{}",
        out.display(),
        models.len(),
        textures.len(),
        skies.len(),
        bytes as f64 / 1e6,
        if unread.is_empty() { String::new() } else { format!("; not read: {}", unread.into_iter().collect::<Vec<_>>().join(", ")) }
    );
    Ok(())
}
