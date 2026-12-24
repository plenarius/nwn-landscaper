// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The minimaps from above: the exported area drawn straight down by nwn-bake from its own files (the tiles in the hak it
//! wrote, the placeables and doors of its `.git`, their real textures), cut into each tile's [`MINIMAP`] pixels a side. Where
//! nwn-bake draws nothing (a cave's void) the terrain's own minimap ([`super::minimap`]) shows through.

use anyhow::{Context, Result, ensure};
use mg_core::{ResRef, ResType};
use mg_resman::{LayerClass, MemContainer, ResKey};
use nwn_bake::area::SceneOptions;
use nwn_bake::iso::region::Region;
use nwn_bake::iso::{Background, GAME_SUN, IsoOptions, Look, Picture, View};
use nwn_bake::module::AreaFiles;

use super::{MINIMAP, TILE};

/// Pixels of the top view a minimap pixel takes along each side (each drawn as nwn-bake's 2 by 2 supersamples).
const OVERSAMPLE: u32 = 2;

/// Shadows half as long as the game's sun casts them: a wall's shadow still marks it on the minimap, a 10 m tower's (4.3 m) stays
/// off the next tile.
const SHADOW_LENGTH: f32 = 0.5;

/// The most texels a side the top view reads of a tile's baked ground: four times the pixels it draws a tile in, so every mip level
/// it samples is still there. (A 20 by 20 area's 1024-texel baked tiles took 2.1 GB decoded with their mips; at this size, 130 MB.)
const BAKED_SIDE: usize = (MINIMAP * OVERSAMPLE * 4) as usize;

/// Pixels a side of a blended tile's picture: as many as the top view draws the tile in (each the mean of its ground, so finer
/// ones look the same and take the export seconds longer).
pub(super) const BLENDED_SIDE: u32 = MINIMAP * OVERSAMPLE;

/// A tile of blended ground as the top view draws it: nwn-bake has no blend shader and draws the texture the mesh names, one paint
/// over the whole tile, so `picture`, the tile's ground baked at [`BLENDED_SIDE`], is laid over its square instead.
pub(super) struct Blended {
    pub tile: [usize; 2],
    /// The textures its blended meshes name.
    pub bitmaps: [String; 2],
    pub picture: mg_image::Rgba,
}

/// The area `area` (`are`, `git`) drawn from above, north up, at [`OVERSAMPLE`] pixels a minimap pixel, with the game opened over
/// `haks` (the module's hak list: the area's own hak, then the shared one). `baked`: the tiles' baked ground textures (DDS) as the
/// area's hak has them, read at [`BAKED_SIDE`]. `blended`: its tiles of blended ground.
pub(super) fn top_view(
    haks: &[String],
    area: &str,
    are: mg_gff::Gff,
    git: Option<mg_gff::Gff>,
    baked: &[(ResRef, &[u8])],
    blended: &[Blended],
) -> Result<Picture> {
    let t0 = std::time::Instant::now();
    let mut game = crate::models::open_game(nwn_bake::game::Haks::List(haks.to_vec()), nwn_bake::game::Tlk::None)?;
    // (Over the hak: the game's lookup tries every directory layer before any hak.)
    game.data.resman.add(mg_resman::priority::TEMP, "baked ground for the minimaps", LayerClass::Directory, small_copies(baked));
    let t_open = t0.elapsed().as_secs_f32();
    // (An import's own haks may be missing here: what they hold is then left out, as in the toolset.)
    let ours = &haks[..haks.len().min(2)];
    ensure!(!game.missing_haks().iter().any(|h| ours.contains(h)), "haks not found: {}", game.missing_haks().join(", "));
    if !game.missing_haks().is_empty() {
        progress!("  the minimaps leave out what is in the haks not found: {}", game.missing_haks().join(", "));
    }
    let files = AreaFiles { resref: area.to_ascii_lowercase(), are, git };
    let mut scene = nwn_bake::area::scene(&game, &files, &SceneOptions { objects: true, threads: crate::config::export_threads() })?;
    // Faces looking down (a cave's ceiling, generator/ceiling.rs) are back faces seen from above, which the game does not draw;
    // nwn-bake draws both sides.
    scene.triangles.retain(|t| !looks_down(t.p));
    leave_out_mist(&mut scene);
    lay_blended(&mut scene.textures, &mut scene.triangles, blended, super::tiles_x(), super::height);
    let size = scene.size();
    if std::env::var_os("LS_TIMING").is_some() {
        progress!("  minimap: game opened {t_open:.1}s, scene {:.1}s", t0.elapsed().as_secs_f32() - t_open);
    }
    let o = IsoOptions {
        views: vec![View::Top],
        scale: (MINIMAP * OVERSAMPLE) as f32 / TILE,
        // (No padding: the picture is the area, cut exactly at its edges. The game's sun, so shadows fall south-west as in the game
        // and on the terrain's own baked shadows.)
        look: Look { padding: 0.0, sun: Some(GAME_SUN), shadow_length: SHADOW_LENGTH, ..Look::default() },
        region: Some(Region::new([0.0, 0.0], size)?),
        background: Background::Transparent,
        ..IsoOptions::default()
    };
    let rendered = nwn_bake::iso::render(&scene, &o)?;
    rendered.pictures.into_iter().next().context("no top view")
}

/// Lays each blended tile's picture over its square, on the ground's faces: those of its model in its blended meshes' textures, with
/// no corner a metre above the ground (a wall's or a rock's may be in the same texture). `width`: tiles a row.
fn lay_blended(
    textures: &mut Vec<nwn_bake::area::SceneTexture>,
    faces: &mut [nwn_bake::area::Triangle],
    blended: &[Blended],
    width: usize,
    ground: impl Fn(f32, f32) -> f32,
) {
    let own = textures.len();
    let tiles: std::collections::HashMap<u32, usize> =
        blended.iter().enumerate().map(|(k, b)| ((b.tile[1] * width + b.tile[0]) as u32, k)).collect();
    textures.extend(blended.iter().map(|b| {
        let name = format!("blended ground {} {}", b.tile[0], b.tile[1]);
        let image = nwn_bake::texture::Mipped::new(name.clone(), &b.picture);
        nwn_bake::area::SceneTexture { name, image: Some(std::sync::Arc::new(image)) }
    }));
    for f in faces {
        let nwn_bake::area::Part::Tile(i) = f.part else { continue };
        let Some(&k) = tiles.get(&i) else { continue };
        let b = &blended[k];
        let named = textures.get(f.texture as usize).is_some_and(|t| b.bitmaps.iter().any(|m| m.eq_ignore_ascii_case(&t.name)));
        if named && f.p.iter().all(|p| p[2] < ground(p[0], p[1]) + 1.0) {
            f.texture = (own + k) as u32;
            f.uv = f.p.map(|p| super::painter::picture_uv([p[0] / TILE - b.tile[0] as f32, p[1] / TILE - b.tile[1] as f32]));
        }
    }
}

/// Takes the mist ([`crate::mist`]) out of `scene`: only its shader makes it faint, and nwn-bake, without it, draws solid white.
pub(crate) fn leave_out_mist(scene: &mut nwn_bake::area::Scene) {
    drop_mist(&scene.textures, &mut scene.triangles);
}

fn drop_mist(textures: &[nwn_bake::area::SceneTexture], faces: &mut Vec<nwn_bake::area::Triangle>) {
    let mist: Vec<bool> = textures.iter().map(|t| [crate::mist::NOISE, crate::mist::GATE].contains(&t.name.as_str())).collect();
    faces.retain(|t| !mist.get(t.texture as usize).is_some_and(|m| *m));
}

/// Whether a face looks down more than it looks sideways (its unit normal's up part under -0.7).
fn looks_down(p: [[f32; 3]; 3]) -> bool {
    let n = super::face_normal(p);
    n[2] < -0.7 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
}

/// `baked` (DDS textures) as uncompressed TGAs no larger than [`BAKED_SIDE`] a side: the mip level of each that size, as nwn-bake
/// makes it, so the levels made from it are the ones the drawing would have read from the full-size texture. One that can't be read
/// is left out (the hak's own is drawn).
fn small_copies(baked: &[(ResRef, &[u8])]) -> MemContainer {
    let small = super::in_parallel(baked, |(r, dds)| {
        let rgba = mg_image::read(ResType::DDS, dds).ok()?.to_rgba();
        if rgba.width as usize <= BAKED_SIDE && rgba.height as usize <= BAKED_SIDE {
            return None;
        }
        let mut mips = nwn_bake::texture::Mipped::new(String::new(), &rgba);
        let level = mips.levels.swap_remove(mips.level_within(BAKED_SIDE));
        Some((r, tga32(level.width as u16, level.height as u16, &level.rgba)))
    });
    let mut layer = MemContainer::new();
    for (r, tga) in small.into_iter().flatten() {
        layer.insert(ResKey::new(r, ResType::TGA), tga);
    }
    layer
}

/// An uncompressed 32-bit TGA of `rgba` (rows from the bottom, as `mg_image` keeps them), alpha kept.
fn tga32(width: u16, height: u16, rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    out.extend(width.to_le_bytes());
    out.extend(height.to_le_bytes());
    out.extend([32, 8]);
    for p in rgba.as_chunks::<4>().0 {
        out.extend([p[2], p[1], p[0], p[3]]);
    }
    out
}

/// `top` cut into each tile's minimap (row by row from the south, as `under`), drawn over the terrain's minimaps `under`: a minimap
/// pixel is the mean of the top view's pixels whose centres are in its square of the ground, and shows `under` where they are
/// transparent.
pub(super) fn slice(top: &Picture, tiles: [usize; 2], under: &[mg_image::Rgba]) -> Vec<mg_image::Rgba> {
    let m = MINIMAP as usize;
    let step = TILE / MINIMAP as f32;
    let t = &top.transform;
    // A game coordinate's pixel edge along x or y, rounded to the nearest pixel boundary.
    let column = |x: f32| (t.project([x, 0.0, 0.0])[0].round().max(0.0) as usize).min(top.width as usize);
    let row = |y: f32| (t.project([0.0, y, 0.0])[1].round().max(0.0) as usize).min(top.height as usize);
    (0..tiles[1])
        .flat_map(|ty| (0..tiles[0]).map(move |tx| (tx, ty)))
        .zip(under)
        .map(|((tx, ty), under)| {
            let mut out = under.clone();
            for py in 0..m {
                // (Minimap rows from the south; the top view's from the north.)
                let (y0, y1) = (ty as f32 * TILE + py as f32 * step, ty as f32 * TILE + (py + 1) as f32 * step);
                let (r0, r1) = (row(y1).min(row(y0)), row(y1).max(row(y0)));
                for px in 0..m {
                    let (x0, x1) = (tx as f32 * TILE + px as f32 * step, tx as f32 * TILE + (px + 1) as f32 * step);
                    let (c0, c1) = (column(x0), column(x1));
                    let (mut sum, mut n) = ([0f32; 4], 0f32);
                    for j in r0..r1 {
                        for i in c0..c1 {
                            let p = &top.rgba[(j * top.width as usize + i) * 4..][..4];
                            let a = f32::from(p[3]) / 255.0;
                            for k in 0..3 {
                                sum[k] += f32::from(p[k]) * a;
                            }
                            sum[3] += a;
                            n += 1.0;
                        }
                    }
                    if n == 0.0 {
                        continue;
                    }
                    let cover = sum[3] / n;
                    let at = (py * m + px) * 4;
                    for k in 0..3 {
                        let drawn = if sum[3] > 0.0 { sum[k] / sum[3] } else { 0.0 };
                        out.data[at + k] = (drawn * cover + f32::from(under.data[at + k]) * (1.0 - cover)).round() as u8;
                    }
                    out.data[at + 3] = 255;
                }
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nwn_bake::iso::Transform;

    #[test]
    fn mist_is_left_out_and_the_rest_stays() {
        let texture = |name: &str| nwn_bake::area::SceneTexture { name: name.into(), image: None };
        let mut textures: Vec<_> = ["grass", crate::mist::NOISE, crate::mist::GATE].map(texture).into();
        let face = |texture: u32| nwn_bake::area::Triangle {
            p: [[0.0; 3]; 3],
            uv: [[0.0; 2]; 3],
            texture,
            part: nwn_bake::area::Part::Tile(0),
            chasm: false,
        };
        let mut faces: Vec<_> = [0, 1, 0, 2].map(face).into();
        drop_mist(&textures, &mut faces);
        assert_eq!(faces.iter().map(|t| t.texture).collect::<Vec<_>>(), [0, 0]);
        textures.truncate(1);
        drop_mist(&textures, &mut faces);
        assert_eq!(faces.len(), 2);
    }

    /// A blended tile's ground is drawn by its own picture, laid once over the tile's square; a wall in the same texture, another
    /// texture and another tile keep their own.
    #[test]
    fn a_blended_tile_s_ground_is_drawn_by_its_own_picture() {
        let blended = [Blended { tile: [2, 1], bitmaps: ["LS_Grass".into(), "ls_grass".into()], picture: grey() }];
        let mut textures: Vec<_> = ["ls_grass", "ls_rock"].map(|n| nwn_bake::area::SceneTexture { name: n.into(), image: None }).into();
        let face = |texture, tile, z| nwn_bake::area::Triangle {
            p: [[20.0, 10.0, 5.0], [30.0, 10.0, 5.0], [25.0, 20.0, z]],
            uv: [[7.0; 2]; 3],
            texture,
            part: nwn_bake::area::Part::Tile(tile),
            chasm: false,
        };
        // (Three tiles a row: tile (2, 1) is number 5.)
        let mut faces = [face(0, 5, 5.0), face(0, 5, 8.0), face(1, 5, 5.0), face(0, 4, 5.0)];
        lay_blended(&mut textures, &mut faces, &blended, 3, |_, _| 5.0);
        assert_eq!(faces.each_ref().map(|f| f.texture), [2, 0, 1, 0]);
        assert!(textures[2].image.is_some());
        assert_eq!(faces[0].uv, [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]].map(super::super::painter::picture_uv));
        assert_eq!(faces[1].uv, [[7.0; 2]; 3]);
    }

    /// A top view of a `tiles` area at [`OVERSAMPLE`], each pixel coloured by where it is: red the column, green the row (from
    /// the top), blue 255 in the south-west tile only; transparent in the north-east tile.
    fn picture(tiles: [usize; 2]) -> Picture {
        let s = (MINIMAP * OVERSAMPLE) as f32 / TILE;
        let (w, h) = (tiles[0] as u32 * MINIMAP * OVERSAMPLE, tiles[1] as u32 * MINIMAP * OVERSAMPLE);
        let tile = (MINIMAP * OVERSAMPLE) as usize;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for j in 0..h as usize {
            for i in 0..w as usize {
                let (tx, ty) = (i / tile, tiles[1] - 1 - j / tile);
                let p = &mut rgba[(j * w as usize + i) * 4..][..4];
                p.copy_from_slice(&[(i % 256) as u8, (j % 256) as u8, if (tx, ty) == (0, 0) { 255 } else { 0 }, 255]);
                if (tx, ty) == (tiles[0] - 1, tiles[1] - 1) {
                    p[3] = 0;
                }
            }
        }
        let transform = Transform {
            view: View::Top,
            elevation_deg: 90.0,
            scale: s,
            width: w,
            height: h,
            rotation: [[1, 0], [0, 1]],
            offset: [0.0, h as f32],
            matrix: [[s, 0.0, 0.0, 0.0], [0.0, -s, 0.0, h as f32]],
        };
        Picture { view: View::Top, width: w, height: h, rgba, transform, exposure: 1.0, depth: None, time: Default::default() }
    }

    fn grey() -> mg_image::Rgba {
        let mut g = mg_image::Rgba::new(MINIMAP, MINIMAP);
        g.data.chunks_mut(4).for_each(|p| p.copy_from_slice(&[9, 9, 9, 255]));
        g
    }

    /// A baked tile read small draws as the full-size one: the copy's mip levels are the full-size texture's from [`BAKED_SIDE`]
    /// down, so each level the drawing picks (one per halving fewer) holds the same texels, alpha kept.
    #[test]
    fn a_small_copy_has_the_full_size_textures_levels() {
        let mut img = mg_image::Rgba::new(1024, 512);
        for (k, p) in img.data.chunks_mut(4).enumerate() {
            let (x, y) = (k % 1024, k / 1024);
            p.copy_from_slice(&[(x * 7 % 256) as u8, (y * 3 % 256) as u8, ((x ^ y) % 256) as u8, if x < 40 { 0 } else { 255 }]);
        }
        let dds = crate::dds::dds(&img);
        let r = ResRef::from_str("ls_0000t").unwrap();
        let layer = small_copies(&[(r, dds.as_slice())]);
        let tga = layer.shared(&ResKey::new(r, ResType::TGA)).expect("a small copy");
        let full = nwn_bake::texture::Mipped::new(String::new(), &mg_image::read(ResType::DDS, &dds).unwrap().to_rgba());
        let small = nwn_bake::texture::Mipped::new(String::new(), &mg_image::read(ResType::TGA, tga).unwrap().to_rgba());
        assert_eq!((small.levels[0].width, small.levels[0].height), (BAKED_SIDE, BAKED_SIDE / 2));
        let skip = full.levels.len() - small.levels.len();
        assert_eq!(skip, 2);
        assert!(small.levels.iter().zip(&full.levels[skip..]).all(|(a, b)| a == b));
        // One already that small has none: the hak's own is read.
        let tiny = crate::dds::dds(&mg_image::Rgba::new(64, 64));
        assert!(small_copies(&[(r, tiny.as_slice())]).shared(&ResKey::new(r, ResType::TGA)).is_none());
    }

    /// Each tile takes its own square, north up, rows from the south; a transparent top view shows the terrain's minimap.
    #[test]
    fn each_tile_gets_its_own_square_north_up() {
        let tiles = [3, 2];
        let top = picture(tiles);
        let under = vec![grey(); 6];
        let maps = slice(&top, tiles, &under);
        assert_eq!(maps.len(), 6);
        let px = |k: usize, x: usize, y: usize| maps[k].data[(y * MINIMAP as usize + x) * 4..][..4].to_vec();
        let (o, h) = (OVERSAMPLE as usize, tiles[1] * (MINIMAP * OVERSAMPLE) as usize);
        // The mean of the 2 by 2 top-view pixels a minimap pixel covers (two neighbours' mean, a + 0.5, rounds up).
        let want = |tx: usize, ty: usize, x: usize, y: usize| {
            let (i, j) = (tx * MINIMAP as usize * o + x * o, h - (ty * MINIMAP as usize * o + y * o + o));
            vec![(i % 256 + 1) as u8, (j % 256 + 1) as u8, if (tx, ty) == (0, 0) { 255 } else { 0 }, 255]
        };
        for (k, (tx, ty)) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1)].into_iter().enumerate() {
            for (x, y) in [(0, 0), (31, 0), (0, 31), (31, 31), (5, 17)] {
                assert_eq!(px(k, x, y), want(tx, ty, x, y), "tile ({tx}, {ty}) pixel ({x}, {y})");
            }
        }
        // The south-west tile's south-west pixel is the picture's bottom-left; the north-west tile's north-west, its top-left.
        assert_eq!(px(0, 0, 0), [1, (h - 1) as u8, 255, 255]);
        assert_eq!(px(3, 0, 31), [1, 1, 0, 255]);
        // Tile (2, 1), the north-east one, is transparent: the terrain's minimap.
        assert!(maps[5].data.chunks(4).all(|p| p == [9, 9, 9, 255]));
    }
}
