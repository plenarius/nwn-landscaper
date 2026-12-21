// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! An area from a diorama GLB (docs/DESIGN-glb-import.md): an AI-made model of one square of land (Meshy's and the like), its
//! top surface taken as the area's heights, its colours grouped and each group painted with a library texture, and pictures of
//! it kept as references to build by.
//!
//! The steps, each in its own file under `glb/`: reading the GLB (`read`), the top surface and the ground under what stands on
//! it (`surface`), the colour groups and their textures (`groups`), the pictures (`pictures`), and the area file
//! (`area`). The roads, water, trees and buildings the model shows are found by [`super::glb_features`] from the same
//! [`TopSurface`] and [`Groups`]. The spike these were ported from is on the branch `spike/glb-terrain`
//! (`research/glb-terrain/`).

mod area;
mod groups;
mod pictures;
mod read;
mod surface;

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub use self::area::area_json;
pub use self::groups::{default_roles, groups, library_colours, paint};
pub use self::pictures::{height_png, look_png, top_png};
pub use self::read::read;
pub use self::surface::{Scan, top_surface};

/// Samples a tile's side, as every area grid.
pub const PER_TILE: usize = 16;
/// Metres between samples.
pub const SPACING: f32 = 0.625;
/// The most tiles a side an import makes: the editor's largest area.
pub const MAX_TILES: usize = 32;
/// The most bytes a GLB may be: Meshy's dioramas are 66 to 276 MB (the larger ones carry 4096 px pictures).
pub const MAX_BYTES: usize = 512 * 1024 * 1024;

/// What the top of the model looks like from straight above, on the area's grid. Rows from the south, `nx` samples a row,
/// 0.625 m apart; sample `j * nx + i` is `i * 0.625` m east and `j * 0.625` m north of the area's south-west corner.
#[derive(Clone, Debug, Default)]
pub struct TopSurface {
    /// Samples a row (`tiles * 16 + 1`).
    pub nx: usize,
    /// Rows (`tiles * 16 + 1`).
    pub ny: usize,
    /// The ground's height (m): trees and roofs taken off, smoothing applied. The lowest top surface is at 0.
    pub height: Vec<f32>,
    /// The top surface's height (m) before trees and roofs were taken off or the ground smoothed.
    pub raw: Vec<f32>,
    /// The top surface's colour (sRGB) at each sample.
    pub colour: Vec<[u8; 3]>,
    /// False where no triangle lies over the sample: its height and colour are the nearest hit's.
    pub hit: Vec<bool>,
}

/// The colours of the model's ground, in groups ([`groups`]).
#[derive(Clone, Debug, Default)]
pub struct Groups {
    /// How many groups there are.
    pub k: usize,
    /// Each sample's group id, as [`TopSurface`]'s samples.
    pub of_sample: Vec<u8>,
    /// The groups, by id (`groups[id].id == id`), the largest first.
    pub groups: Vec<Group>,
}

/// One colour group.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Group {
    /// Its id: its place in [`Groups::groups`].
    pub id: u8,
    /// Its mean colour in CIE Lab (D65).
    pub lab: [f32; 3],
    /// Its mean colour, sRGB.
    pub srgb: [u8; 3],
    /// The share of the area's samples in it (0 to 1).
    pub share: f32,
    /// Most of its ground is steeper than 40°: it is painted with rock only.
    pub steep: bool,
    /// The library texture suggested for it (an id in the texture library).
    pub suggested: String,
}

/// What a colour group is on the ground, which says what the features are made from (`glb_features`) and which texture suits it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Grass and meadow.
    Grass,
    /// Bare earth and sand.
    Earth,
    /// Rock and cliffs.
    Rock,
    /// Roads and paths.
    Road,
    /// Still or running water.
    Water,
    /// Rapids and falls: white in the water.
    WhiteWater,
    /// Trees standing on the ground.
    Tree,
    /// Roofs of buildings.
    Roof,
    /// None of these.
    Other,
}

impl Role {
    /// Every role, in the contract's order.
    pub const ALL: [Role; 9] =
        [Role::Grass, Role::Earth, Role::Rock, Role::Road, Role::Water, Role::WhiteWater, Role::Tree, Role::Roof, Role::Other];

    /// Its name, as the route and the features file write it (`white_water`).
    pub fn name(self) -> &'static str {
        match self {
            Role::Grass => "grass",
            Role::Earth => "earth",
            Role::Rock => "rock",
            Role::Road => "road",
            Role::Water => "water",
            Role::WhiteWater => "white_water",
            Role::Tree => "tree",
            Role::Roof => "roof",
            Role::Other => "other",
        }
    }

    /// The role called `name` ([`Role::name`]).
    pub fn of_name(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.name() == name)
    }
}

/// Each colour group's role, by group id: `roles.0[id]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupRoles(pub Vec<Role>);

impl GroupRoles {
    /// Group `id`'s role ([`Role::Other`] for an id it doesn't have).
    pub fn of(&self, id: u8) -> Role {
        self.0.get(usize::from(id)).copied().unwrap_or(Role::Other)
    }
}

/// How much the ground is smoothed after trees and roofs are taken off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Smooth {
    /// Not at all: the model's own lumps.
    Off,
    /// A light pass, for the lumps under a metre that make ground too steep to walk.
    #[default]
    Light,
    /// Twice as wide.
    Medium,
}

impl std::str::FromStr for Smooth {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Smooth> {
        Ok(match s {
            "off" | "none" => Smooth::Off,
            "light" => Smooth::Light,
            "medium" => Smooth::Medium,
            _ => bail!("smoothing {s:?}: off, light or medium"),
        })
    }
}

impl Smooth {
    /// Its name, as the route and the command line take it.
    pub fn name(self) -> &'static str {
        match self {
            Smooth::Off => "off",
            Smooth::Light => "light",
            Smooth::Medium => "medium",
        }
    }
}

/// How a model becomes an area.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Tiles a side (1 to [`MAX_TILES`]); the model's footprint is scaled to fit.
    pub tiles: usize,
    /// Heights times this (0.25 to 4), over the footprint's own scale: 1 keeps the model's proportions.
    pub exaggerate: f32,
    /// Smoothing of the ground.
    pub smooth: Smooth,
}

impl Default for Options {
    fn default() -> Options {
        Options { tiles: 16, exaggerate: 1.0, smooth: Smooth::Light }
    }
}

impl Options {
    /// The options, checked.
    pub fn checked(self) -> Result<Options> {
        anyhow::ensure!((1..=MAX_TILES).contains(&self.tiles), "tiles: {} (1 to {MAX_TILES})", self.tiles);
        anyhow::ensure!((0.25..=4.0).contains(&self.exaggerate), "exaggerate: {} (0.25 to 4)", self.exaggerate);
        Ok(self)
    }
}

/// Everything an import makes of one model, before the builder picks textures.
pub struct Imported {
    /// The model's top surface and the ground under it.
    pub scan: Scan,
    /// Its colour groups, each with a suggested texture.
    pub groups: Groups,
    /// Each group's role, as [`default_roles`] guesses it.
    pub roles: GroupRoles,
}

/// Reads GLB `bytes` and makes its top surface and colour groups, on [`crate::config::threads`] threads.
pub fn import_bytes(bytes: &[u8], opts: Options) -> Result<Imported> {
    let opts = opts.checked()?;
    let pool = rayon::ThreadPoolBuilder::new().num_threads(crate::config::threads()).build().context("glb import: threads")?;
    pool.install(|| {
        let model = read(bytes)?;
        let mut scan = top_surface(&model, opts)?;
        drop(model);
        let library = library_colours();
        let mut groups = groups(&scan.top, &scan.slope_deg, &scan.thing, &library);
        let mut roles = default_roles(&scan, &groups);
        groups::merge_shades(&mut groups, &mut roles, &library);
        groups::fill_off(&mut scan.top, &mut groups, &roles);
        // (the ground under trees is the open ground's about them, not a green of its own: the largest grass, else earth)
        let open = [Role::Grass, Role::Earth].into_iter().find_map(|r| {
            groups.groups.iter().filter(|g| roles.of(g.id) == r).max_by(|a, b| a.share.total_cmp(&b.share)).map(|g| g.suggested.clone())
        });
        if let Some(open) = open {
            for g in &mut groups.groups {
                if roles.of(g.id) == Role::Tree {
                    g.suggested.clone_from(&open);
                }
            }
        }
        // (water is drawn by the editor over a bed: the bed is earth, not the water's white or blue)
        for g in &mut groups.groups {
            if matches!(roles.of(g.id), Role::Water | Role::WhiteWater) {
                g.suggested = groups::suggest_in(g.lab, Some("Earth"), &library);
            }
        }
        Ok(Imported { scan, groups, roles })
    })
}

/// `landscaper import glb`: the area file `<name>.json`, its features `<name>.features.json` and its reference pictures, written
/// to `dir` (the exports folder when not given).
#[expect(clippy::disallowed_macros, reason = "the command's output: the imported area's file")]
pub fn run(model: &Path, name: &str, dir: Option<&Path>, opts: Options) -> Result<()> {
    // (as the editor's names: they prefix every resref of the export)
    anyhow::ensure!(
        !name.is_empty() && name.len() <= 9 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
        "area name {name:?}: lower case letters, digits and _, at most 9"
    );
    let size = std::fs::metadata(model).with_context(|| format!("{}", model.display()))?.len();
    anyhow::ensure!(size as usize <= MAX_BYTES, "{}: {size} bytes, more than the {MAX_BYTES} a model may be", model.display());
    let bytes = std::fs::read(model).with_context(|| format!("{}", model.display()))?;
    let started = std::time::Instant::now();
    let imp = import_bytes(&bytes, opts).with_context(|| format!("{}", model.display()))?;
    drop(bytes);
    let dir = dir.map_or_else(crate::workspace::exports_dir, Path::to_path_buf);
    std::fs::create_dir_all(&dir).with_context(|| format!("{}", dir.display()))?;
    let textures: Vec<String> = imp.groups.groups.iter().map(|g| g.suggested.clone()).collect();
    let feats = features_of(&imp);
    let area = area_json(name, &imp.scan.top, &imp.groups, &textures, opts.tiles)?;
    crate::atomic::write(&dir.join(format!("{name}.json")), serde_json::to_string(&area)?.as_bytes())?;
    crate::atomic::write(&dir.join(format!("{name}.features.json")), serde_json::to_string_pretty(&feats)?.as_bytes())?;
    for (file, png) in references(&imp.scan.top)? {
        crate::atomic::write(&dir.join(format!("{name}.{file}.png")), &png)?;
    }
    let s = &imp.scan;
    progress!(
        "{name}: {} triangles, {} by {} tiles ({:.2} m a model unit), smoothing {}, {:.1} m of relief, {:.1}% of the ground under \
         trees or roofs, {:.2}% of it off the model, {} colour groups ({}), {:.1} s",
        s.triangles,
        opts.tiles,
        opts.tiles,
        s.metres_per_unit,
        opts.smooth.name(),
        s.relief_m,
        100.0 * s.things_share,
        100.0 * s.top.hit.iter().filter(|&&h| !h).count() as f32 / s.top.hit.len().max(1) as f32,
        imp.groups.k,
        imp.groups
            .groups
            .iter()
            .map(|g| format!("{} {:.0}% {}", imp.roles.of(g.id).name(), 100.0 * g.share, g.suggested))
            .collect::<Vec<_>>()
            .join(", "),
        started.elapsed().as_secs_f32()
    );
    println!("{}", dir.join(format!("{name}.json")).display());
    Ok(())
}

/// The features the model shows, as the features file holds them (docs: the contract's "Features file").
pub fn features_of(imp: &Imported) -> serde_json::Value {
    serde_json::to_value(super::glb_features::features_with(&imp.scan.top, &imp.groups, &imp.roles, &imp.scan.thing))
        .unwrap_or_else(|_| serde_json::json!({}))
}

/// The reference pictures of a top surface: the map seen from above (`top`), and two looks from low down (`look1`, `look2`),
/// as `(name, PNG bytes)`.
pub fn references(top: &TopSurface) -> Result<Vec<(&'static str, Vec<u8>)>> {
    Ok(vec![("top", top_png(top, 4)?), ("look1", look_png(top, 225.0)?), ("look2", look_png(top, 45.0)?)])
}
