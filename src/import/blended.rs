// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tiles a Landscaper export made, imported as tiles: their ground is up to eight textures the export's shaders blend by score
//! maps, over the area's own metres, not by the mesh's texture coordinates. Read as any material is, by its first texture, each
//! tile came out one flat square.

use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;
use mg_image::mtr::Mtr;
use mg_rules::GameData;
use nwn_bake::blend::{self, Blend};
use nwn_bake::texture::{self, Mipped};

use super::picture::raster;
use super::{Face, PICTURE, TILE};

/// One material's ground: what draws it, and which of its textures shows where.
pub(super) struct Ground {
    blend: Blend,
    /// Its textures, by resref, and the metres one repeat of each covers.
    pub(super) paints: Vec<(String, f32)>,
    maps: Vec<Arc<Mipped>>,
    /// Its tile's south-west corner (m), and the texels along a score map's side.
    at: [f32; 2],
    map_n: f32,
}

/// What a face's material is.
#[derive(Clone)]
pub(super) enum Look {
    Plain,
    Ground(Arc<Ground>),
    /// A mist sheet over the ground, which drawn as a picture hides what is under it.
    Mist,
}

/// The materials of the tiles read so far, by name, and the pictures they share.
#[derive(Default)]
pub(super) struct Looks {
    by_name: HashMap<String, Look>,
    images: HashMap<String, Option<Arc<Mipped>>>,
}

impl Looks {
    pub(super) fn of(&mut self, game: &GameData, name: &str) -> Look {
        if let Some(l) = self.by_name.get(name) {
            return l.clone();
        }
        let look = texture::material(game, name).map_or(Look::Plain, |m| {
            if blend::is_mist(&m) { Look::Mist } else { self.ground(game, &m).map_or(Look::Plain, |g| Look::Ground(Arc::new(g))) }
        });
        self.by_name.insert(name.to_string(), look.clone());
        look
    }

    /// None when `m` is no such ground, or lacks one of its pictures.
    fn ground(&mut self, game: &GameData, m: &Mtr) -> Option<Ground> {
        let names = blend::images(m)?;
        let images: Vec<Arc<Mipped>> = names
            .iter()
            .map(|n| self.images.entry(n.clone()).or_insert_with(|| texture::mipped(game, n).ok().map(Arc::new)).clone())
            .collect::<Option<_>>()?;
        Ground::new(m, &names, images)
    }
}

impl Ground {
    fn new(m: &Mtr, names: &[String], images: Vec<Arc<Mipped>>) -> Option<Ground> {
        let float = |name: &str, or: f32| m.float(name).and_then(|v| v.first().copied()).unwrap_or(or);
        let blend = Blend::new(m, images.clone())?;
        let n = if blend.mixes() { float("lsCount", 0.0) as usize } else { 1 };
        let metres = |k: usize| if blend.mixes() { float(&format!("lsM{k}"), 4.0) } else { float("lsMetres", 4.0) }.max(0.01);
        Some(Ground {
            paints: names[..n].iter().enumerate().map(|(k, t)| (t.clone(), metres(k))).collect(),
            maps: images[n..].to_vec(),
            at: [float("lsTileX", 0.0), float("lsTileY", 0.0)],
            map_n: float("lsMapN", 64.0).max(1.0),
            blend,
        })
    }

    /// The one of its textures that shows most at area point `p`.
    pub(super) fn top(&self, p: Vec3) -> usize {
        let uv = [(p.x, self.at[0]), (p.y, self.at[1])]
            .map(|(v, from)| (v - from) / TILE * ((self.map_n - 1.0) / self.map_n) + 0.5 / self.map_n);
        let scores = self.maps.iter().flat_map(|m| m.sample(uv[0], uv[1], 0.0, true)).take(self.paints.len());
        scores.enumerate().fold((0, f32::MIN), |best, (k, s)| if s > best.1 { (k, s) } else { best }).0
    }

    /// Its colour at area point `p` of a face looking along `n`, over [`STEP`] pixels of a tile's picture.
    fn colour(&self, p: Vec3, n: Vec3) -> [u8; 3] {
        self.blend.colour(p.to_array(), n.to_array(), STEP as f32 * TILE / PICTURE as f32).map(|c| c.round().clamp(0.0, 255.0) as u8)
    }
}

/// Pixels a side of a tile's picture that share one colour (4 cm): each its own took an import three times as long.
const STEP: usize = 2;

/// What a tile's picture was given so far, a square of [`STEP`] pixels at a time.
pub(super) struct Brush {
    wide: usize,
    /// Each square's material, height, colour and top texture.
    drawn: Vec<Option<(Arc<Ground>, f32, [u8; 3], usize)>>,
}

impl Brush {
    /// For a picture `s` pixels a side.
    pub(super) fn new(s: usize) -> Brush {
        let wide = s.div_ceil(STEP);
        Brush { wide, drawn: vec![None; wide * wide] }
    }

    /// The colour of `ground` at pixel (i, j), which is area point `p` of a face looking along `n`, and its texture that shows most.
    pub(super) fn at(&mut self, ground: &Arc<Ground>, [i, j]: [usize; 2], p: Vec3, n: Vec3) -> ([u8; 3], usize) {
        let k = j / STEP * self.wide + i / STEP;
        match &self.drawn[k] {
            // (Not that of other ground, over or under it or beside it in the tile's other material.)
            Some((of, z, colour, top)) if Arc::ptr_eq(of, ground) && (z - p.z).abs() < 0.3 => (*colour, *top),
            _ => {
                let (colour, top) = (ground.colour(p, n), ground.top(p));
                self.drawn[k] = Some((ground.clone(), p.z, colour, top));
                (colour, top)
            }
        }
    }
}

/// A tile's ground heights `z` (`s` by `s` pixels) as its own ground among `faces` has them, where it has any.
pub(super) fn heights(z: &mut [f32], faces: &[&Face], s: usize) {
    let px = |v: f32| (v + TILE / 2.0) / TILE * s as f32;
    let mut own = vec![f32::NEG_INFINITY; z.len()];
    for f in faces.iter().filter(|f| f.is_ground()) {
        let p = f.p;
        raster(p.map(|v| Vec3::new(px(v.x), px(v.y), v.z)), s, |i, j, b| {
            let k = j * s + i;
            own[k] = own[k].max(b[0] * p[0].z + b[1] * p[1].z + b[2] * p[2].z);
        });
    }
    for (z, own) in z.iter_mut().zip(own).filter(|(_, own)| own.is_finite()) {
        *z = own;
    }
}

/// `f` (its corners `off` from the area's) as an object or a cliff is drawn, in one texture: the one of `ground` that shows most
/// at its middle, laid on it from the side it faces.
pub(super) fn dress(f: &mut Face, ground: &Arc<Ground>, off: Vec3) {
    let p = f.p.map(|v| v + off);
    let (tex, metres) = &ground.paints[ground.top((p[0] + p[1] + p[2]) / 3.0)];
    f.tex.clone_from(tex);
    let n = normal(&f.p).abs();
    f.uv = p.map(|v| {
        let (a, b) = if n.z >= n.x.max(n.y) {
            (v.x, v.y)
        } else if n.x >= n.y {
            (v.y, v.z)
        } else {
            (v.x, v.z)
        };
        [a / metres, b / metres]
    });
    f.ground = Some(ground.clone());
}

/// The way a face looks (up for one of no size).
pub(super) fn normal(p: &[Vec3; 3]) -> Vec3 {
    (p[1] - p[0]).cross(p[2] - p[0]).try_normalize().unwrap_or(Vec3::Z)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(rgba: &[[u8; 4]], width: u32) -> Arc<Mipped> {
        let image = mg_image::Rgba { width, height: rgba.len() as u32 / width, data: rgba.as_flattened().to_vec() };
        Arc::new(Mipped::new(String::new(), &image))
    }

    #[test]
    fn a_blended_tile_is_drawn_in_each_of_its_textures_where_it_shows() {
        // Grass in the west of the tile at (20, 30), rock in its east.
        let m = Mtr::parse(
            b"customshaderfs ls_bl_fs\ntexture0 grass\ntexture1 rock\ntexture8 map\nparameter float lsTileX 20.0\n\
              parameter float lsTileY 30.0\nparameter float lsMapN 2.0\nparameter float lsCount 2.0\nparameter float lsTau 0.04\n\
              parameter float lsM1 5.0\n",
        );
        let map = [[255, 0, 0, 0], [0, 255, 0, 0], [255, 0, 0, 0], [0, 255, 0, 0]];
        let names = blend::images(&m).unwrap();
        let g = Ground::new(&m, &names, vec![flat(&[[0, 200, 0, 255]], 1), flat(&[[200, 0, 0, 255]], 1), flat(&map, 2)]).unwrap();
        let (west, east) = (Vec3::new(21.0, 35.0, 0.0), Vec3::new(29.0, 35.0, 0.0));
        assert_eq!((g.top(west), g.top(east)), (0, 1));
        assert_eq!((g.colour(west, Vec3::Z), g.colour(east, Vec3::Z)), ([0, 200, 0], [200, 0, 0]));
        // A cliff in its east, on the tile's own middle: rock, seen from the side it faces, a repeat each 5 m.
        let p = [Vec3::new(4.0, -5.0, 0.0), Vec3::new(4.0, 5.0, 0.0), Vec3::new(4.0, 5.0, 5.0)];
        let mut f = Face { p, uv: [[0.0; 2]; 3], tex: "tile_m0".to_string(), hint: 0, ground: None, material: String::new() };
        dress(&mut f, &Arc::new(g), Vec3::new(25.0, 35.0, 0.0));
        assert_eq!((f.tex.as_str(), f.uv), ("rock", [[6.0, 0.0], [8.0, 0.0], [8.0, 1.0]]));
    }

    #[test]
    fn a_tiles_own_ground_is_its_height_where_nobody_walks_and_its_ceiling_is_not() {
        let m = Mtr::parse(b"customshaderfs ls_tp_fs\ntexture0 rock\n");
        let g = Arc::new(Ground::new(&m, &blend::images(&m).unwrap(), vec![flat(&[[90, 90, 90, 255]], 1)]).unwrap());
        // A slope from 0 to 20 m over the tile's east half, and a ceiling over it all.
        let face = |p: [[f32; 3]; 3]| Face {
            p: p.map(Vec3::from_array),
            uv: [[0.0; 2]; 3],
            tex: String::new(),
            hint: 0,
            ground: Some(g.clone()),
            material: String::new(),
        };
        let slope =
            [face([[0.0, -5.0, 0.0], [5.0, -5.0, 20.0], [5.0, 5.0, 20.0]]), face([[0.0, -5.0, 0.0], [5.0, 5.0, 20.0], [0.0, 5.0, 0.0]])];
        let ceiling = face([[-9.0, -9.0, 30.0], [-9.0, 9.0, 30.0], [30.0, 0.0, 30.0]]);
        let mut z = vec![1.0; 100];
        heights(&mut z, &[&slope[0], &slope[1], &ceiling], 10);
        assert_eq!(z[50], 1.0, "the walkmesh's, where it has none");
        assert!((z[59] - 18.0).abs() < 1e-3, "{}", z[59]);
    }
}
