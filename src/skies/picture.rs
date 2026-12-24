// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Pictures of a sky for the editor. The game draws a sky's model around the camera, so a picture is the model's textured
//! triangles seen from its origin, laid out by direction: a column per sixth of a degree of bearing (column 0 looks east, and
//! they turn north from there), a row per sixth of a degree of height, the zenith at the top. The Sky & fog panel shows a
//! strip of the horizon ([`Kind::Strip`]); the 3D view wraps the whole panorama around its camera ([`Kind::Panorama`]).
//! Where no triangle is, the picture is clear: the game shows its fog colour there.
//!
//! A mesh drawn with a material (`.mtr`) shows the material's first texture. The night domes whose shader draws the stars from a
//! catalogue ([`STAR_SHADERS`]) get them drawn in here ([`stars`]), and their panorama is twice as fine, since a star is a point.
//!
//! A picture is made once for a model and the bytes of its textures, and kept in the sky library's `pictures` folder: an
//! 8,192 px DDS takes about a second to read and project, the kept PNG a few milliseconds.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use mg_core::ResType;
use mg_image::Rgba;
use sha2::Digest;

/// Pixels a degree, across and up.
const PER_DEGREE: usize = 6;
/// The panorama's top and bottom, in degrees above the horizon: the zenith, and as far below the horizon as the view's camera
/// looks over an area.
const TOP: f32 = 90.0;
const BOTTOM: f32 = -30.0;
/// The panorama's size: 360° across.
pub const WIDTH: usize = 360 * PER_DEGREE;
pub const HEIGHT: usize = (TOP - BOTTOM) as usize * PER_DEGREE;
/// The strip: from 25° above the horizon to 5° below it, where every sky has its picture (Real Skies' band reaches 30°), at a
/// third of the panorama's size (720 by 60 px).
const STRIP_TOP: f32 = 25.0;
const STRIP_BOTTOM: f32 = -5.0;
const STRIP_SCALE: usize = 3;
/// How much finer the panorama of a sky with drawn stars is.
const STARRY: usize = 2;
/// Changes with the way pictures are made, so the kept ones are made again.
const MADE_BY: &[u8] = b"sky picture 1";
/// Changes with the way stars are drawn.
const STARS_BY: &[u8] = b"stars 1";
/// The fragment shaders that draw stars over the dome, and the texture unit of their catalogue: Layonara skies' (the pack,
/// `packs/layonara-skies/lcs_f.shd`) and the Layonara module's own.
const STAR_SHADERS: [(&str, usize); 2] = [("lcs_f", 1), ("lsky_f", 2)];

/// Which picture of a sky.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The horizon: 720 by 60 px.
    Strip,
    /// All around: [`WIDTH`] by [`HEIGHT`] px, or [`STARRY`] times that a side.
    Panorama,
}

impl Kind {
    /// `strip` or `panorama`.
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "strip" => Some(Kind::Strip),
            "panorama" => Some(Kind::Panorama),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Strip => "strip",
            Kind::Panorama => "panorama",
        }
    }
}

/// Where a sky's model and textures are read from: the sky library's files first, then the game's (when there is one).
pub struct Files<'a> {
    /// The sky library: `<model>.mdl`, `<texture>.dds` or `.tga`, `<material>.mtr`.
    pub library: &'a Path,
    /// The game with the module's haks.
    pub game: Option<&'a mg_rules::GameData>,
}

impl Files<'_> {
    fn model(&self, name: &str) -> Result<Vec<u8>> {
        if let Ok(d) = std::fs::read(self.library.join(format!("{name}.mdl"))) {
            return Ok(d);
        }
        let game = self.game.with_context(|| format!("no model {name} in the sky library, and the game isn't open"))?;
        Ok(game.resman.get_named(name, ResType::MDL).with_context(|| format!("no model {name}"))?.into_owned())
    }

    fn texture(&self, name: &str) -> Result<(ResType, Vec<u8>)> {
        for t in [ResType::DDS, ResType::TGA] {
            if let Ok(d) = std::fs::read(self.library.join(format!("{name}.{t}"))) {
                return Ok((t, d));
            }
        }
        let game = self.game.with_context(|| format!("no texture {name} in the sky library, and the game isn't open"))?;
        let (t, d) = nwn_bake::texture::image(game, name).with_context(|| format!("no texture {name}"))?;
        Ok((t, d.into_owned()))
    }
}

impl Files<'_> {
    /// The material a mesh whose texture is `name` draws with: the game takes the `.mtr` of that name, when there is one.
    fn material(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.library.join(format!("{name}.mtr")))
            .ok()
            .or_else(|| self.game?.resman.get_named(name, ResType::MTR).ok().map(std::borrow::Cow::into_owned))
    }
}

/// What a mesh is drawn with: its texture, and the star catalogue its shader draws over it, if it does.
#[derive(Clone, Debug, PartialEq)]
struct Surface {
    texture: String,
    stars: Option<String>,
}

impl Surface {
    /// The surface of a mesh whose texture is `name`, with the bytes of its material `mtr`, if it has one.
    fn of(name: &str, mtr: Option<&[u8]>) -> Surface {
        let mtr = mtr.map_or_default(mg_image::mtr::Mtr::parse);
        let unit = mtr.shader_fs.as_deref().and_then(|f| STAR_SHADERS.iter().find(|(s, _)| *s == f)).map(|(_, unit)| *unit);
        let ok = |t: &Option<String>| t.clone().filter(|t| resref_ok(t));
        Surface { texture: ok(&mtr.textures[0]).unwrap_or_else(|| name.to_string()), stars: unit.and_then(|u| ok(&mtr.textures[u])) }
    }
}

/// Whether `name` can be a model's or texture's resref (and so a file name in the library).
fn resref_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 16 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The picture `kind` of the sky model `model` as PNG, kept in `kept` (made there first if it isn't).
pub fn picture(files: &Files<'_>, model: &str, kind: Kind, kept: &Path) -> Result<Vec<u8>> {
    let model = model.trim().to_ascii_lowercase();
    ensure!(resref_ok(&model), "{model} isn't a model's name");
    let bytes = files.model(&model)?;
    let mdl = mg_mdl::Model::read(&bytes).map_err(|e| anyhow::anyhow!("{model}: not a model ({e})"))?;
    // The textures, read once each, and the key: the model's and textures' bytes.
    let mut key = sha2::Sha256::new();
    key.update(MADE_BY);
    key.update(&bytes);
    let mut textures = BTreeMap::new();
    let mut surfaces: BTreeMap<String, Surface> = BTreeMap::new();
    for node in &mdl.nodes {
        let Some(name) = node.mesh().and_then(|m| m.textures[0].as_deref()).map(|t| t.trim().to_ascii_lowercase()) else { continue };
        if name.is_empty() || name == "null" || surfaces.contains_key(&name) || !resref_ok(&name) {
            continue;
        }
        let mtr = files.material(&name);
        let surface = Surface::of(&name, mtr.as_deref());
        if let Some(mtr) = &mtr {
            key.update(mtr);
        }
        for t in [Some(&surface.texture), surface.stars.as_ref()].into_iter().flatten() {
            if !textures.contains_key(t) {
                let (kind, data) = files.texture(t)?;
                key.update(t.as_bytes());
                key.update(&data);
                textures.insert(t.clone(), (kind, data));
            }
        }
        surfaces.insert(name, surface);
    }
    // The dome's stars (a sky has one catalogue).
    let catalogue = surfaces.values().find_map(|s| s.stars.clone());
    if catalogue.is_some() {
        key.update(STARS_BY);
    }
    let hex: String = key.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect();
    let file = |k: Kind| kept.join(format!("{hex}-{}.png", k.name()));
    if let Ok(png) = crate::atomic::read(&file(kind)) {
        return Ok(png);
    }
    let mut decoded = BTreeMap::new();
    for (name, (t, data)) in textures {
        let img = mg_image::read(t, &data).map_err(|e| anyhow::anyhow!("{name}: {e}"))?.to_rgba();
        // (The catalogue is read texel by texel.)
        let img = if catalogue.as_deref() == Some(name.as_str()) { img } else { fit(img) };
        decoded.insert(name, img);
    }
    let mut pano = panorama(&mdl, &surfaces, &decoded);
    let mut band = strip(&pano);
    let (mut width, mut height) = (WIDTH, HEIGHT);
    if let Some(cat) = catalogue.and_then(|c| decoded.remove(&c)) {
        pano = finer(&pano, WIDTH, HEIGHT, STARRY);
        (width, height) = (WIDTH * STARRY, HEIGHT * STARRY);
        stars(&mut pano, width, TOP, &cat);
        stars(&mut band, WIDTH / STRIP_SCALE, STRIP_TOP, &cat);
    }
    let made = [(Kind::Panorama, png(&pano, width, height)?), (Kind::Strip, png(&band, WIDTH / STRIP_SCALE, strip_rows())?)];
    // (Kept for next time; a library that can't be written to still gets its picture.)
    if std::fs::create_dir_all(kept).is_ok() {
        for (k, p) in &made {
            let _ = crate::atomic::write(&file(*k), p);
        }
    }
    Ok(made.into_iter().find_map(|(k, p)| (k == kind).then_some(p)).unwrap_or_default())
}

/// `img` halved until it is no more than twice the panorama's width: a sky's texture goes once around, so a texel then covers
/// about half a pixel and needs no more filtering than [`sample`]'s.
fn fit(mut img: Rgba) -> Rgba {
    while img.width as usize > 2 * WIDTH {
        img = crate::dds::half(&img);
    }
    img
}

/// Rows of the strip.
fn strip_rows() -> usize {
    ((STRIP_TOP - STRIP_BOTTOM) as usize * PER_DEGREE) / STRIP_SCALE
}

/// The model's triangles around its origin: RGBA, rows from the top ([`WIDTH`] by [`HEIGHT`]), clear where none is.
fn panorama(model: &mg_mdl::Model, surfaces: &BTreeMap<String, Surface>, textures: &BTreeMap<String, Rgba>) -> Vec<u8> {
    let pose = nwn_bake::rest_pose(model);
    let mut out = vec![0u8; WIDTH * HEIGHT * 4];
    for (i, node) in model.nodes.iter().enumerate() {
        let Some(mesh) = node.mesh() else { continue };
        let surface = mesh.textures[0].as_deref().and_then(|t| surfaces.get(&t.trim().to_ascii_lowercase()));
        let Some(tex) = surface.and_then(|s| textures.get(&s.texture)) else { continue };
        if !mesh.render || mesh.vertices.is_empty() {
            continue;
        }
        let corners: Vec<Corner> = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(k, v)| {
                let p = pose[i].transform_point3(glam::Vec3::from_array(*v)).to_array();
                Corner::at(p, mesh.uvs[0].get(k).copied().unwrap_or([0.0, 0.0]))
            })
            .collect();
        for t in mesh.triangles() {
            let Some(c) = t.map(|v| corners.get(v as usize).copied()).into_iter().collect::<Option<Vec<_>>>() else { continue };
            triangle(&mut out, [c[0], c[1], c[2]], tex);
        }
    }
    out
}

/// A triangle's corner in the panorama: column and row (pixels, not wrapped), its texture coordinates, and whether it is
/// straight above or below the origin (its bearing is any).
#[derive(Clone, Copy, Debug)]
struct Corner {
    x: f32,
    y: f32,
    uv: [f32; 2],
    pole: bool,
}

impl Corner {
    /// The corner at `p` (metres from the origin; x east, y north, z up).
    fn at(p: [f32; 3], uv: [f32; 2]) -> Corner {
        let flat = p[0].hypot(p[1]);
        let height = p[2].atan2(flat).to_degrees();
        let bearing = p[1].atan2(p[0]).to_degrees().rem_euclid(360.0);
        let d = PER_DEGREE as f32;
        Corner { x: bearing * d, y: (TOP - height) * d, uv, pole: flat <= 1e-4 * p[2].abs() }
    }
}

/// Draws a triangle into `out`, its texture `tex`. A triangle across the panorama's seam (east) is drawn whole and wrapped; one
/// with a corner straight overhead is a fan's wedge, drawn up to the top along both its other corners' bearings.
fn triangle(out: &mut [u8], mut c: [Corner; 3], tex: &Rgba) {
    let w = WIDTH as f32;
    let Some(first) = c.iter().position(|k| !k.pole) else { return };
    let base = c[first].x;
    for k in c.iter_mut().filter(|k| !k.pole) {
        if k.x - base > w / 2.0 {
            k.x -= w;
        } else if base - k.x > w / 2.0 {
            k.x += w;
        }
    }
    match c.iter().filter(|k| k.pole).count() {
        0 => fill(out, c, tex),
        1 => {
            let p = c.iter().position(|k| k.pole).unwrap_or(0);
            let (a, b, pole) = (c[(p + 1) % 3], c[(p + 2) % 3], c[p]);
            let a2 = Corner { x: a.x, ..pole };
            let b2 = Corner { x: b.x, ..pole };
            fill(out, [a, b, b2], tex);
            fill(out, [a, b2, a2], tex);
        }
        _ => {}
    }
}

/// Fills a triangle of the panorama, its texture coordinates spread across it.
fn fill(out: &mut [u8], c: [Corner; 3], tex: &Rgba) {
    let area = (c[1].x - c[0].x) * (c[2].y - c[0].y) - (c[2].x - c[0].x) * (c[1].y - c[0].y);
    if area.abs() < 1e-6 {
        return;
    }
    let (x0, x1) = (c.iter().map(|k| k.x).fold(f32::MAX, f32::min), c.iter().map(|k| k.x).fold(f32::MIN, f32::max));
    let (y0, y1) = (c.iter().map(|k| k.y).fold(f32::MAX, f32::min), c.iter().map(|k| k.y).fold(f32::MIN, f32::max));
    let ys = (y0.floor().max(0.0) as usize)..(y1.ceil().min(HEIGHT as f32).max(0.0) as usize);
    for py in ys {
        for px in (x0.floor() as i64)..(x1.ceil() as i64) {
            let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
            // Barycentric weights; inside when all three are (allowing for rounding, so neighbours leave no gap).
            let w0 = ((c[1].x - x) * (c[2].y - y) - (c[2].x - x) * (c[1].y - y)) / area;
            let w1 = ((c[2].x - x) * (c[0].y - y) - (c[0].x - x) * (c[2].y - y)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }
            let uv = [0, 1].map(|k| w0 * c[0].uv[k] + w1 * c[1].uv[k] + w2 * c[2].uv[k]);
            let col = px.rem_euclid(WIDTH as i64) as usize;
            let i = (py * WIDTH + col) * 4;
            let s = sample(tex, uv);
            out[i..i + 3].copy_from_slice(&s[..3]);
            out[i + 3] = 255;
        }
    }
}

/// `tex` at `uv` (v up, as the game maps a texture: rows are stored from the bottom), between its four nearest texels; it wraps
/// across and stops at the top and bottom.
fn sample(tex: &Rgba, uv: [f32; 2]) -> [u8; 4] {
    let (w, h) = (i64::from(tex.width), i64::from(tex.height));
    if w == 0 || h == 0 {
        return [0; 4];
    }
    let fx = uv[0] * w as f32 - 0.5;
    let fy = (uv[1] * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
    let (tx, ty) = (fx - ix as f32, fy - iy as f32);
    let at = |x: i64, y: i64| tex.pixel(x.rem_euclid(w) as u32, y.clamp(0, h - 1) as u32);
    let (a, b, c, d) = (at(ix, iy), at(ix + 1, iy), at(ix, iy + 1), at(ix + 1, iy + 1));
    std::array::from_fn(|k| {
        let top = f32::from(a[k]) * (1.0 - tx) + f32::from(b[k]) * tx;
        let bottom = f32::from(c[k]) * (1.0 - tx) + f32::from(d[k]) * tx;
        (top * (1.0 - ty) + bottom * ty).round() as u8
    })
}

/// The strip from the panorama: its rows from [`STRIP_TOP`] to [`STRIP_BOTTOM`], each [`STRIP_SCALE`] square averaged (the
/// clear pixels left out of the colour).
fn strip(pano: &[u8]) -> Vec<u8> {
    let first = (TOP - STRIP_TOP) as usize * PER_DEGREE;
    let (w, h, s) = (WIDTH / STRIP_SCALE, strip_rows(), STRIP_SCALE);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in 0..s {
                for dx in 0..s {
                    let i = ((first + y * s + dy) * WIDTH + x * s + dx) * 4;
                    let a = u32::from(pano[i + 3]);
                    for k in 0..3 {
                        sum[k] += u32::from(pano[i + k]) * a;
                    }
                    sum[3] += a;
                }
            }
            let o = (y * w + x) * 4;
            for k in 0..3 {
                out[o + k] = (sum[k] + sum[3] / 2).checked_div(sum[3]).unwrap_or(0) as u8;
            }
            out[o + 3] = (sum[3] / (s * s) as u32) as u8;
        }
    }
    out
}

/// `rgba` (`w` by `h`, once around) drawn `n` times as large a side, blended between its pixels.
fn finer(rgba: &[u8], w: usize, h: usize, n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() * n * n);
    // Where an output pixel's centre falls among `len` input pixels: the one before it and the share of the next.
    let at = |k: usize| {
        let x = (k as f32 + 0.5) / n as f32 - 0.5;
        (x.floor() as i64, x - x.floor())
    };
    for y in 0..h * n {
        let (y0, ty) = at(y);
        let row = |r: i64| r.clamp(0, h as i64 - 1) as usize * w;
        let (a, b) = (row(y0), row(y0 + 1));
        for x in 0..w * n {
            let (x0, tx) = at(x);
            let col = |c: i64| c.rem_euclid(w as i64) as usize;
            let (l, r) = (col(x0), col(x0 + 1));
            for k in 0..4 {
                let p = |row: usize, col: usize| f32::from(rgba[(row + col) * 4 + k]);
                let top = p(a, l) * (1.0 - tx) + p(a, r) * tx;
                let bottom = p(b, l) * (1.0 - tx) + p(b, r) * tx;
                out.push((top * (1.0 - ty) + bottom * ty).round() as u8);
            }
        }
    }
    out
}

/// Draws the stars of `cat` over `rgba`, a picture `w` px around whose top row is `top` degrees up, as the shader draws them on a
/// screen of its resolution, none flickering (`Stars` in `packs/layonara-skies/lcs_f.shd`: a change there belongs here too).
///
/// Each texel of the catalogue is a cell of the dome with at most one star: its place in the cell (red, green), the square root
/// of its brightness (blue) and its colour from warm to cool (alpha). Columns run clockwise from north, rows from below the
/// horizon to the zenith.
fn stars(rgba: &mut [u8], w: usize, top: f32, cat: &Rgba) {
    let (cols, rows) = (cat.width as f32, cat.height as f32);
    let per = w as f32 / 360.0; // px a degree
    let h = rgba.len() / 4 / w;
    // The strip's few pixels a degree hold only the brighter stars: all of them together would be a snowstorm.
    let (faint, sig) = if per < PER_DEGREE as f32 { (0.15, 0.58f32) } else { (0.0, 0.68) };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let smooth = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mut light = vec![0f32; w * h * 3];
    for cy in 0..cat.height {
        for cx in 0..cat.width {
            let s = cat.pixel(cx, cy).map(|v| f32::from(v) / 255.0);
            let b = (s[2] * s[2] - faint) / (1.0 - faint);
            let up = ((cy as f32 + s[1]) / rows - 0.041) * 92.4;
            let y = (top - up) * per;
            if b <= 0.0 || up < 0.0 || up > TOP || y > h as f32 + 4.0 {
                continue;
            }
            let bearing = 90.0 - (cx as f32 + s[0]) / cols * 360.0;
            let x = bearing * per;
            let across = up.to_radians().cos().max(0.02); // px of sky a column is wide here
            let air = smooth(-0.5, 11.0, up);
            let tint: [f32; 3] = std::array::from_fn(|k| {
                let (warm, white, cool) = ([1.0, 0.74, 0.50][k], [1.0, 0.97, 0.94][k], [0.68, 0.80, 1.0][k]);
                let c = if s[3] < 0.5 { mix(warm, white, s[3] * 2.0) } else { mix(white, cool, s[3] * 2.0 - 1.0) };
                c * b * mix([0.30, 0.24, 0.18][k], 1.0, air)
            });
            let wide = sig * (1.0 + 0.55 * b * b);
            let reach = 4.0f32;
            for py in ((y - reach).floor().max(0.0) as usize)..((y + reach).ceil().clamp(0.0, h as f32) as usize) {
                for px in ((x - reach / across).floor() as i64)..((x + reach / across).ceil() as i64) {
                    let (dx, dy) = ((px as f32 + 0.5 - x) * across, py as f32 + 0.5 - y);
                    let r = dx.hypot(dy);
                    if r > reach {
                        continue;
                    }
                    let shape = (-0.5 * r * r / (wide * wide)).exp() + 0.13 * b * (-r / (2.6 * sig)).exp();
                    let i = (py * w + px.rem_euclid(w as i64) as usize) * 3;
                    for k in 0..3 {
                        light[i + k] += tint[k] * shape * 255.0;
                    }
                }
            }
        }
    }
    for (p, l) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(light.as_chunks::<3>().0) {
        // (Clear where the dome isn't.)
        if p[3] > 0 {
            for k in 0..3 {
                p[k] = (f32::from(p[k]) + l[k]).round().min(255.0) as u8;
            }
        }
    }
}

/// RGBA rows from the top as PNG.
fn png(rgba: &[u8], width: usize, height: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, width as u32, height as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(rgba)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A band 600 m out from 5.7° below the horizon (-60 m) to 30° above it (346 m), 36 sides, its texture once around: u
    /// from east turning north, v up.
    fn band(name: &str, bitmap: &str) -> String {
        let n = 36;
        let mut m = format!(
            "newmodel {name}\nsetsupermodel {name} NULL\nclassification EFFECT\nbeginmodelgeom {name}\nnode dummy {name}\n  parent null\n\
             endnode\nnode trimesh band\n  parent {name}\n  bitmap {bitmap}\n  render 1\n  verts {}\n",
            2 * (n + 1)
        );
        for i in 0..=n {
            let a = std::f32::consts::TAU * i as f32 / n as f32;
            m += &format!("    {} {} -60\n    {} {} 346.4\n", 600.0 * a.cos(), 600.0 * a.sin(), 600.0 * a.cos(), 600.0 * a.sin());
        }
        m += &format!("  faces {}\n", 2 * n);
        for i in 0..n {
            let (l, u, l2, u2) = (2 * i, 2 * i + 1, 2 * i + 2, 2 * i + 3);
            m += &format!("    {l} {l2} {u2} 1 {l} {l2} {u2} 0\n    {u2} {u} {l} 1 {u2} {u} {l} 0\n");
        }
        m += &format!("  tverts {}\n", 2 * (n + 1));
        for i in 0..=n {
            let u = i as f32 / n as f32;
            m += &format!("    {u} 0 0\n    {u} 1 0\n");
        }
        m + &format!("endnode\nendmodelgeom {name}\ndonemodel {name}\n")
    }

    /// A texture whose west half (u 0.25 to 0.75) is red, the rest blue, with a green bottom row.
    fn texture() -> Rgba {
        let (w, h) = (64, 16);
        let mut t = Rgba::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let west = (16..48).contains(&x);
                let c = if y == 0 {
                    [0, 255, 0]
                } else if west {
                    [255, 0, 0]
                } else {
                    [0, 0, 255]
                };
                t.data[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        t
    }

    /// A mesh's texture drawn as it is.
    fn plain(name: &str) -> BTreeMap<String, Surface> {
        BTreeMap::from([(name.to_string(), Surface::of(name, None))])
    }

    fn px(pano: &[u8], bearing: f32, height: f32) -> [u8; 4] {
        let (x, y) = ((bearing * PER_DEGREE as f32) as usize, ((TOP - height) * PER_DEGREE as f32) as usize);
        let i = (y * WIDTH + x) * 4;
        [pano[i], pano[i + 1], pano[i + 2], pano[i + 3]]
    }

    #[test]
    fn a_band_is_drawn_by_bearing_and_height_and_clear_elsewhere() {
        let model = mg_mdl::Model::read(band("tst_band", "tst_tex").as_bytes()).unwrap();
        let pano = panorama(&model, &plain("tst_tex"), &BTreeMap::from([("tst_tex".to_string(), texture())]));
        // East and north (u 0 and 0.25): blue; west (u 0.5): red.
        assert_eq!(px(&pano, 10.0, 10.0), [0, 0, 255, 255]);
        assert_eq!(px(&pano, 180.0, 10.0), [255, 0, 0, 255]);
        assert_eq!(px(&pano, 350.0, 20.0), [0, 0, 255, 255]);
        // Across the seam (east) without a gap.
        assert_eq!(px(&pano, 0.0, 10.0)[3], 255);
        assert_eq!(px(&pano, 359.9, 10.0)[3], 255);
        // The bottom row of the texture at the band's foot, below the horizon.
        assert_eq!(px(&pano, 180.0, -5.5)[..3], [0, 255, 0]);
        // Nothing overhead or far below.
        assert_eq!(px(&pano, 90.0, 60.0)[3], 0);
        assert_eq!(px(&pano, 90.0, -20.0)[3], 0);
    }

    #[test]
    fn a_fan_at_the_zenith_covers_the_top() {
        let n = 12;
        let mut m =
            format!("newmodel tst_cap\nbeginmodelgeom tst_cap\nnode trimesh cap\n  parent null\n  bitmap tst_tex\n  verts {}\n", n + 1);
        for i in 0..n {
            let a = std::f32::consts::TAU * i as f32 / n as f32;
            m += &format!("    {} {} 300\n", 500.0 * a.cos(), 500.0 * a.sin());
        }
        m += &format!("    0 0 600\n  faces {n}\n");
        for i in 0..n {
            m += &format!("    {i} {} {n} 1 0 0 0 0\n", (i + 1) % n);
        }
        m += "  tverts 1\n    0.5 0.5 0\nendnode\nendmodelgeom tst_cap\ndonemodel tst_cap\n";
        let model = mg_mdl::Model::read(m.as_bytes()).unwrap();
        let pano = panorama(&model, &plain("tst_tex"), &BTreeMap::from([("tst_tex".to_string(), texture())]));
        for bearing in [0.5, 45.0, 170.0, 300.0, 359.5] {
            for height in [89.9, 70.0, 45.0] {
                assert_eq!(px(&pano, bearing, height), [255, 0, 0, 255], "{bearing} {height}");
            }
            assert_eq!(px(&pano, bearing, 25.0)[3], 0, "{bearing}");
        }
    }

    /// A star stands where its cell says, over the material's picture, in a finer panorama.
    #[test]
    fn a_material_shows_its_first_texture_and_its_shaders_stars() {
        let mtr = b"customShaderFS lcs_f\ntexture0 tst_dark\ntexture1 tst_cat\n";
        assert_eq!(Surface::of("tst_dome", Some(mtr)), Surface { texture: "tst_dark".into(), stars: Some("tst_cat".into()) });
        let other = b"customShaderFS vfx\ntexture0 tst_dark\ntexture1 tst_cat\n";
        assert_eq!(Surface::of("tst_dome", Some(other)), Surface { texture: "tst_dark".into(), stars: None });
        assert_eq!(Surface::of("tst_dome", None).texture, "tst_dome");

        let dir = std::env::temp_dir().join(format!("ls-sky-stars-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 36 cells around (10 degrees each), 12 up (7.7 each): one bright white star, a quarter around from north (east), in the
        // middle of the cell 2.5 cells up: (2.5 / 12 - 0.041) * 92.4 = 15.5 degrees.
        let mut cat = Rgba::new(36, 12);
        let i = (2 * 36 + 9) * 4;
        cat.data[i..i + 4].copy_from_slice(&[128, 128, 255, 128]);
        let mut dark = Rgba::new(16, 4);
        dark.data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| *p = [10, 20, 40, 255]);
        std::fs::write(dir.join("tst_band.mdl"), band("tst_band", "tst_dome")).unwrap();
        std::fs::write(dir.join("tst_dome.mtr"), mtr).unwrap();
        std::fs::write(dir.join("tst_dark.tga"), mg_image::write_tga(&dark)).unwrap();
        std::fs::write(dir.join("tst_cat.tga"), mg_image::write_tga(&cat)).unwrap();
        let png = picture(&Files { library: &dir, game: None }, "tst_band", Kind::Panorama, &dir.join("pictures")).unwrap();
        let mut r = png::Decoder::new(std::io::Cursor::new(&png[..])).read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).unwrap();
        assert_eq!((info.width as usize, info.height as usize), (WIDTH * STARRY, HEIGHT * STARRY));
        let lit: Vec<(usize, usize)> = (0..WIDTH * HEIGHT * STARRY * STARRY)
            .filter(|i| buf[i * 4] > 100)
            .map(|i| (i % (WIDTH * STARRY), i / (WIDTH * STARRY)))
            .collect();
        let per = (PER_DEGREE * STARRY) as f32;
        assert!(!lit.is_empty() && lit.len() < 30, "{} px", lit.len());
        for (x, y) in lit {
            let (bearing, up) = (x as f32 / per, TOP - y as f32 / per);
            // East is column 0; half a cell on from it is 5 degrees clockwise.
            assert!((bearing - 355.0).abs() < 0.5 && (up - 15.5).abs() < 0.5, "{bearing} {up}");
        }
        assert_eq!(buf[((HEIGHT * STARRY - 10) * WIDTH * STARRY) * 4 + 3], 0, "clear below the dome still");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pictures_are_made_once_and_kept_by_their_files_bytes() {
        let dir = std::env::temp_dir().join(format!("ls-sky-picture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tst_band.mdl"), band("tst_band", "tst_tex")).unwrap();
        std::fs::write(dir.join("tst_tex.dds"), crate::dds::dds(&texture())).unwrap();
        let files = Files { library: &dir, game: None };
        let kept = dir.join("pictures");
        let strip = picture(&files, "TST_BAND", Kind::Strip, &kept).unwrap();
        let read = |png: &[u8]| {
            let mut r = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
            let mut buf = vec![0; r.output_buffer_size()];
            let info = r.next_frame(&mut buf).unwrap();
            (info.width, info.height, buf)
        };
        let (w, h, _) = read(&strip);
        assert_eq!((w, h), (720, 60));
        let (w, h, _) = read(&picture(&files, "tst_band", Kind::Panorama, &kept).unwrap());
        assert_eq!((w as usize, h as usize), (WIDTH, HEIGHT));
        assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 2, "both made at once");
        // Another texture under the same name: made again.
        let mut other = texture();
        other.data.iter_mut().step_by(4).for_each(|r| *r = 9);
        std::fs::write(dir.join("tst_tex.dds"), crate::dds::dds(&other)).unwrap();
        assert_ne!(picture(&files, "tst_band", Kind::Strip, &kept).unwrap(), strip);
        assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 4);
        assert!(picture(&files, "../x", Kind::Strip, &kept).is_err());
        assert!(picture(&files, "nothere", Kind::Strip, &kept).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
