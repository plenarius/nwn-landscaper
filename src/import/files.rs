// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! An import's files: the heights and header the editor and export read, the tile and area pictures, the objects' models and
//! ground patches, and the pick map (which texture is where) that [`pick_at`] reads back.

use std::path::Path;

use anyhow::{Context, Result};
use mg_image::Rgba;

use super::{Imported, PICK, Pick, SPACING, TILE, span, threads};
use crate::paint;

/// `pick.json` (the textures, their footsteps and the map's size) and `pick.bin` (the map) beside an import's pictures.
fn write_pick(pick: &Pick, dir: &Path) -> Result<()> {
    std::fs::write(
        dir.join("pick.json"),
        serde_json::to_vec(
            &serde_json::json!({ "per": PICK, "width": pick.width, "height": pick.height, "names": pick.names, "surface": pick.surface }),
        )?,
    )?;
    std::fs::write(dir.join("pick.bin"), &pick.map)?;
    Ok(())
}

/// An import's pick map, read back: which texture covers each patch of its ground.
struct PickMap {
    head: serde_json::Value,
    map: Vec<u8>,
    width: usize,
    height: usize,
    /// Metres a patch.
    metres: f32,
}

impl PickMap {
    fn read(dir: &Path) -> Result<Self> {
        let head: serde_json::Value = std::fs::read(dir.join("pick.json"))
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .context("this import has no texture map: import the area again to pick its textures")?;
        let (per, width, height) = (
            head["per"].as_u64().unwrap_or(0) as usize,
            head["width"].as_u64().unwrap_or(0) as usize,
            head["height"].as_u64().unwrap_or(0) as usize,
        );
        let map = std::fs::read(dir.join("pick.bin")).unwrap_or_default();
        anyhow::ensure!(per > 0 && width > 0 && map.len() == width * height, "this import's texture map is damaged: import the area again");
        Ok(Self { head, map, width, height, metres: TILE / per as f32 })
    }

    /// The texture (1-based; 0: none) nearest (x, y) metres within half a metre, nearest first (a hole under a rock).
    fn near(&self, x: f32, y: f32) -> Option<u8> {
        let (cx, cy) = ((x / self.metres).floor() as i64, (y / self.metres).floor() as i64);
        let reach = (0.5 / self.metres).ceil() as i64;
        let mut best: Option<(i64, u8)> = None;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (i, j) = (cx + dx, cy + dy);
                if i < 0 || j < 0 || i >= self.width as i64 || j >= self.height as i64 {
                    continue;
                }
                let v = self.map[j as usize * self.width + i as usize];
                let d = dx * dx + dy * dy;
                if v != 0 && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, v));
                }
            }
        }
        best.map(|(_, v)| v)
    }

    fn surface(&self, v: u8) -> u8 {
        self.head["surface"][v as usize - 1].as_u64().unwrap_or(0).min(255) as u8
    }
}

/// The tileset texture that covers the ground at (x, y) metres of an import (in its folder `dir`), with the surfacemat row it walks
/// as (0: unknown): the nearest covered sample within half a metre when that one has none (a hole under a rock). An import made
/// before this existed has no map: it has to be imported again.
pub fn pick_at(dir: &Path, x: f32, y: f32) -> Result<(String, u32)> {
    let pick = PickMap::read(dir)?;
    anyhow::ensure!(
        x >= 0.0 && y >= 0.0 && ((x / pick.metres) as usize) < pick.width && ((y / pick.metres) as usize) < pick.height,
        "that point is outside the area"
    );
    let v = pick.near(x, y).context("no tileset texture is under that spot (it may be hidden under something): try beside it")?;
    let name =
        pick.head["names"][v as usize - 1].as_str().context("this import's texture map is damaged: import the area again")?.to_string();
    Ok((name, u32::from(pick.surface(v))))
}

/// What an import's original ground was, sample by sample ([`ground_surfaces`]).
pub struct Ground {
    /// Samples across and up (16 a tile and one).
    pub nx: usize,
    pub ny: usize,
    /// The surfacemat row each sample walks as (0: none known), rows south to north.
    pub surface: Vec<u8>,
    /// Each tileset texture under the ground, with its surfacemat row and how many samples it covers, most first.
    pub textures: Vec<(String, u32, usize)>,
    /// Which of `textures` is under each sample, counted from 1 (0: none), rows as `surface`'s.
    pub texture: Vec<u8>,
}

/// The surfacemat row each ground sample (SPACING apart, rows south to north) of an import walks as, from its original tiles'
/// textures, and the textures by share: what was a dock's planks or a paved square before the editor painted over it.
pub fn ground_surfaces(dir: &Path) -> Result<Ground> {
    let pick = PickMap::read(dir)?;
    let per = (TILE / pick.metres).round() as usize;
    let (nx, ny) = (pick.width / per * 16 + 1, pick.height / per * 16 + 1);
    let mut surface = vec![0u8; nx * ny];
    let mut texture = vec![0u8; nx * ny];
    let mut count = std::collections::BTreeMap::<u8, usize>::new();
    for j in 0..ny {
        for i in 0..nx {
            if let Some(v) = pick.near(i as f32 * SPACING, j as f32 * SPACING) {
                surface[j * nx + i] = pick.surface(v);
                texture[j * nx + i] = v;
                *count.entry(v).or_default() += 1;
            }
        }
    }
    let mut listed: Vec<(u8, String, usize)> =
        count.into_iter().filter_map(|(v, n)| Some((v, pick.head["names"][v as usize - 1].as_str()?.to_string(), n))).collect();
    listed.sort_by_key(|a| std::cmp::Reverse(a.2));
    // (at most 255 in a pick map, so a place in the list fits a byte)
    let mut place = [0u8; 256];
    for (k, (v, ..)) in listed.iter().enumerate() {
        place[*v as usize] = (k + 1) as u8;
    }
    for t in &mut texture {
        *t = place[*t as usize];
    }
    let textures = listed.into_iter().map(|(v, name, n)| (name, u32::from(pick.surface(v)), n)).collect();
    Ok(Ground { nx, ny, surface, textures, texture })
}

/// Writes the import where the editor and export find it: the heights and a heightmap header in `dir` (as an export's), each tile's
/// picture as `<name>.import/<xx><yy>.png`, and the editor's smaller picture of the whole area as `<name>.import.view.png`.
pub(super) fn write(imp: &Imported, name: &str, dir: &Path) -> Result<()> {
    let (nx, ny) = (imp.width as usize * 16 + 1, imp.height as usize * 16 + 1);
    std::fs::create_dir_all(dir)?;
    let bytes: Vec<u8> = imp.heights.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(dir.join(format!("{name}.f32")), bytes)?;
    std::fs::write(dir.join(format!("{name}.materials")), vec![0u8; nx * ny])?;
    let pics = dir.join(format!("{name}.import"));
    std::fs::create_dir_all(&pics)?;
    // For the editor: at most 128 pixels a tile, 4096 in all.
    let per = (4096 / imp.width.max(imp.height)).clamp(16, 128);
    // Each tile's picture, and the tile shrunk for the editor's.
    let tiles: Vec<usize> = (0..imp.pictures.len()).collect();
    let written = span("  tile pngs", || {
        crate::generator::in_parallel_on(threads(), &tiles, |t| -> Result<Rgba> {
            let (tx, ty) = (t % imp.width as usize, t / imp.width as usize);
            paint::write_png(&pics.join(format!("{tx:02}{ty:02}.png")), &imp.pictures[t])?;
            Ok(shrink(&imp.pictures[t], per, per))
        })
    });
    let mut view = Rgba::new(per * imp.width, per * imp.height);
    let (s, row) = (per as usize, (per * imp.width * 4) as usize);
    for (t, small) in written.into_iter().enumerate() {
        let small = small?;
        let (tx, ty) = (t % imp.width as usize, t / imp.width as usize);
        for y in 0..s {
            let at = (ty * s + y) * row + tx * s * 4;
            view.data[at..at + s * 4].copy_from_slice(&small.data[y * s * 4..(y + 1) * s * 4]);
        }
    }
    span("  view png", || paint::write_png(&dir.join(format!("{name}.import.view.png")), &view))?;
    // What stands on each tile, as models to bake (objects the editor can
    // select, move and delete like any other), and their ground patches.
    let ids: Vec<usize> = (0..imp.objects.len()).collect();
    let written = span("  objects", || {
        crate::generator::in_parallel_on(threads(), &ids, |id| -> Result<()> {
            let o = &imp.objects[id];
            std::fs::write(pics.join(format!("obj_{}.json", o.key)), serde_json::to_vec(&o.flat)?)?;
            if let (Some(d), Some(decal)) = (&o.decal, &o.flat.decal) {
                paint::write_png(&pics.join(&decal.file), d)?;
            }
            Ok(())
        })
    });
    written.into_iter().collect::<Result<()>>()?;
    let mut objects = Vec::new();
    for (id, o) in imp.objects.iter().enumerate() {
        objects.push(serde_json::json!({
            "model": format!("{}{name}:{}", paint::IMPORT, o.key), "x": o.x, "y": o.y, "z": o.z,
            "bearing": 0.0, "scale": 1.0, "solid": true, "baked": true, "id": id + 1,
        }));
    }
    // Which key each object's id was given (id = place + 1): what the editor's legacy tile purge tells the tiles' own objects by.
    let keys: Vec<&str> = imp.objects.iter().map(|o| o.key.as_str()).collect();
    std::fs::write(pics.join(super::original::LEGACY_TILES), serde_json::to_vec(&keys)?)?;
    std::fs::write(pics.join("cliffs.json"), serde_json::to_vec(&imp.cliffs)?)?;
    write_pick(&imp.pick, &pics)?;
    super::as_imported::AsImported::of(imp).write(&pics)?;
    let header = serde_json::json!({
        "name": name, "tiles": imp.width, "tilesY": imp.height, "spacing": SPACING, "width": nx, "height": ny,
        "data": format!("{name}.f32"), "materials": format!("{name}.materials"),
        "palette": [format!("{}{name}", paint::IMPORT)],
        "kind": imp.kind,
        "objects": objects,
        "atmosphere": imp.atmosphere,
        "settings": imp.settings,
        "imported": true,
        "water": imp
            .water
            .iter()
            .map(|b| serde_json::json!({ "i": b.i, "j": b.j, "level": b.level, "bounds": b.bounds }))
            .collect::<Vec<_>>(),
        "import": { "tileset": imp.tileset, "pictures": format!("{name}.import") },
    });
    std::fs::write(dir.join(format!("{name}.json")), serde_json::to_string_pretty(&header)?)?;
    // What the export needs to keep the tiles left as they were: the import as the editor reads it, fingerprinted.
    crate::keep::write(&pics, &dir.join(format!("{name}.json")), imp.keep.clone())?;
    Ok(())
}

/// A picture scaled down to w by h (box filter).
pub fn shrink(img: &Rgba, w: u32, h: u32) -> Rgba {
    let mut out = Rgba::new(w, h);
    let (fx, fy) = (img.width / w, img.height / h);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in 0..fy {
                for dx in 0..fx {
                    let k = (((y * fy + dy) * img.width + x * fx + dx) * 4) as usize;
                    for (s, &v) in sum.iter_mut().zip(&img.data[k..k + 4]) {
                        *s += u32::from(v);
                    }
                }
            }
            let k = ((y * w + x) * 4) as usize;
            for (o, s) in out.data[k..k + 4].iter_mut().zip(sum) {
                *o = (s / (fx * fy)) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spot_finds_the_texture_under_it_or_the_nearest_beside_it() {
        // Two tiles wide, one high: the left tile grass (1), the right stone (2) but for a hole (0) at its middle.
        let (width, height) = (2 * PICK, PICK);
        let mut map = vec![1u8; width * height];
        for j in 0..height {
            for i in PICK..width {
                map[j * width + i] = 2;
            }
        }
        let mid = (PICK / 2) * width + PICK + PICK / 2;
        map[mid] = 0;
        let pick = Pick { names: vec!["tcn01_grass01".into(), "tcn01_rock01".into()], surface: vec![3, 4], map, width, height };
        let dir = std::env::temp_dir().join(format!("ls-pick-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_pick(&pick, &dir).unwrap();
        assert_eq!(pick_at(&dir, 2.0, 3.0).unwrap(), ("tcn01_grass01".to_string(), 3));
        assert_eq!(pick_at(&dir, 15.0, 5.0).unwrap(), ("tcn01_rock01".to_string(), 4));
        // The hole: the sample beside it.
        let m = TILE / PICK as f32;
        assert_eq!(pick_at(&dir, 10.0 + (PICK / 2) as f32 * m + 0.01, (PICK / 2) as f32 * m + 0.01).unwrap().0, "tcn01_rock01");
        // Off the area, and an import with no map.
        assert!(pick_at(&dir, -1.0, 2.0).is_err());
        assert!(pick_at(&dir, 25.0, 2.0).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(pick_at(&dir, 2.0, 2.0).unwrap_err().to_string().contains("import the area again"));
    }

    #[test]
    fn each_ground_sample_says_what_its_original_tile_walked_as() {
        // Two tiles wide, one high: grass (3) on the left tile, wood planks (5) on the right.
        let (width, height) = (2 * PICK, PICK);
        let map: Vec<u8> = (0..width * height).map(|k| if k % width < PICK { 1 } else { 2 }).collect();
        let pick = Pick { names: vec!["tcn01_grass01".into(), "tcn01_wood01".into()], surface: vec![3, 5], map, width, height };
        let dir = std::env::temp_dir().join(format!("ls-ground-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_pick(&pick, &dir).unwrap();
        let g = ground_surfaces(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((g.nx, g.ny, g.surface.len()), (33, 17, 33 * 17));
        assert_eq!(g.surface[5 * g.nx + 3], 3);
        assert_eq!(g.surface[5 * g.nx + 20], 5);
        let under = |k: usize| g.textures[g.texture[k] as usize - 1].0.as_str();
        assert_eq!((under(5 * g.nx + 3), under(5 * g.nx + 20)), ("tcn01_grass01", "tcn01_wood01"));
        assert_eq!(g.textures.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().len(), 2);
    }
}
