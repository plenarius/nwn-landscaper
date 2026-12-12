// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading a GLB: every triangle of its scene in world space (its nodes' transforms applied), turned from glTF's Y up to the
//! area's x east, y north, z up, with the UVs and base colour picture of its material. Only what a binary GLB holds is read:
//! a file that points at other files or at data URIs is refused, so an upload never makes the server read anything else.

use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Vec3};
use gltf::buffer::Source as BufferSource;
use gltf::image::Source as ImageSource;

/// The most triangles a model may have: Meshy's dioramas have 1 to 2 million.
const MAX_TRIANGLES: usize = 20_000_000;
/// The most pixels a side a base colour picture may have.
const MAX_PICTURE: usize = 16384;

/// A base colour picture: `width` by `height` sRGB pixels, rows from the top (as glTF's UVs read it).
pub struct Picture {
    /// Pixels across.
    pub width: usize,
    /// Pixels down.
    pub height: usize,
    /// RGB, three bytes a pixel, the top row first.
    pub rgb: Vec<u8>,
}

impl Picture {
    /// The colour at `(u, v)`, glTF's UVs (v down from the top), repeated outside 0..1, mixed from the four pixels about it.
    pub fn at(&self, u: f32, v: f32) -> [f32; 3] {
        let (w, h) = (self.width, self.height);
        let x = u.rem_euclid(1.0) * (w - 1) as f32;
        let y = v.rem_euclid(1.0) * (h - 1) as f32;
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let px = |x: usize, y: usize, k: usize| f32::from(self.rgb[(y * w + x) * 3 + k]);
        std::array::from_fn(|k| {
            let top = px(x0, y0, k) * (1.0 - fx) + px(x1, y0, k) * fx;
            let bottom = px(x0, y1, k) * (1.0 - fx) + px(x1, y1, k) * fx;
            top * (1.0 - fy) + bottom * fy
        })
    }
}

/// A material's base colour: its factor, times its picture where it has one.
pub struct Material {
    /// The base colour factor's RGB (linear, as glTF gives it; 1 is white).
    pub factor: [f32; 3],
    /// The picture, an index in [`Model::pictures`].
    pub picture: Option<usize>,
    /// Which UV set the picture is drawn with (only set 0 is kept: others read as 0).
    pub uv_set: u32,
}

/// The triangles of a GLB's scene, in metres of the model (x east, y north, z up).
pub struct Model {
    /// Vertex positions.
    pub positions: Vec<Vec3>,
    /// Each vertex's UV (set 0; 0 when the mesh has none).
    pub uvs: Vec<[f32; 2]>,
    /// Triangles: three vertex indices each.
    pub triangles: Vec<[u32; 3]>,
    /// Each triangle's material, an index in `materials`.
    pub material_of: Vec<u16>,
    /// The materials used.
    pub materials: Vec<Material>,
    /// The base colour pictures.
    pub pictures: Vec<Picture>,
}

/// The model in GLB `bytes`.
pub fn read(bytes: &[u8]) -> Result<Model> {
    ensure!(bytes.starts_with(b"glTF"), "not a GLB (a binary glTF file starts with \"glTF\")");
    let gltf = gltf::Gltf::from_slice(bytes).context("reading the GLB")?;
    let blob = gltf.blob.as_deref();
    let doc = &gltf.document;
    for b in doc.buffers() {
        if let BufferSource::Uri(_) = b.source() {
            bail!("buffer {}: in another file or a data URI; only a GLB's own binary chunk is read", b.index());
        }
    }
    let buffer = |b: gltf::Buffer<'_>| match b.source() {
        BufferSource::Bin => blob,
        BufferSource::Uri(_) => None,
    };

    // The pictures base colours use, decoded once each.
    let mut pictures = Vec::new();
    let mut picture_of_image = std::collections::HashMap::new();
    let mut materials: Vec<Material> = Vec::new();
    let mut material_of_gltf = std::collections::HashMap::new();
    let mut material = |m: gltf::Material<'_>, pictures: &mut Vec<Picture>| -> Result<(u16, u32)> {
        let key = m.index();
        if let Some(&k) = material_of_gltf.get(&key) {
            return Ok(k);
        }
        let pbr = m.pbr_metallic_roughness();
        let f = pbr.base_color_factor();
        let mut picture = None;
        let mut uv_set = 0;
        if let Some(info) = pbr.base_color_texture() {
            uv_set = info.tex_coord();
            let image = info.texture().source();
            let i = image.index();
            if let Some(&p) = picture_of_image.get(&i) {
                picture = Some(p);
            } else {
                let ImageSource::View { view, mime_type } = image.source() else {
                    bail!("image {i}: in another file; only a GLB's own pictures are read")
                };
                let data = blob.context("the GLB has no binary chunk")?;
                let bytes = data.get(view.offset()..view.offset() + view.length()).context("image {i}: past the binary chunk")?;
                pictures.push(decode(bytes, mime_type).with_context(|| format!("image {i}"))?);
                picture_of_image.insert(i, pictures.len() - 1);
                picture = Some(pictures.len() - 1);
            }
        }
        materials.push(Material { factor: [f[0], f[1], f[2]], picture, uv_set });
        let k = u16::try_from(materials.len() - 1).context("more than 65,535 materials")?;
        material_of_gltf.insert(key, (k, uv_set));
        Ok((k, uv_set))
    };

    let mut model = Model {
        positions: Vec::new(),
        uvs: Vec::new(),
        triangles: Vec::new(),
        material_of: Vec::new(),
        materials: Vec::new(),
        pictures: Vec::new(),
    };
    let scene = doc.default_scene().or_else(|| doc.scenes().next()).context("the GLB has no scene")?;
    let mut stack: Vec<(gltf::Node<'_>, Mat4, usize)> = scene.nodes().map(|n| (n, Mat4::IDENTITY, 0)).collect();
    while let Some((node, parent, depth)) = stack.pop() {
        ensure!(depth < 64, "nodes nested more than 64 deep");
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        for child in node.children() {
            stack.push((child, world, depth + 1));
        }
        let Some(mesh) = node.mesh() else { continue };
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(buffer);
            let Some(positions) = reader.read_positions() else { continue };
            let start = model.positions.len();
            for p in positions {
                let w = world.transform_point3(Vec3::from(p));
                // glTF: Y up, -Z forward (north).
                model.positions.push(Vec3::new(w.x, -w.z, w.y));
            }
            let count = model.positions.len() - start;
            let (m, uv_set) = material(prim.material(), &mut pictures)?;
            match reader.read_tex_coords(uv_set) {
                Some(uv) => model.uvs.extend(uv.into_f32()),
                None => model.uvs.extend(std::iter::repeat_n([0.0, 0.0], count)),
            }
            ensure!(model.uvs.len() == model.positions.len(), "mesh {}: fewer UVs than positions", mesh.index());
            let base = u32::try_from(start).context("more than 4 G vertices")?;
            let before = model.triangles.len();
            match reader.read_indices() {
                Some(ix) => {
                    let ix: Vec<u32> = ix.into_u32().collect();
                    for t in ix.chunks_exact(3) {
                        ensure!(t.iter().all(|&v| (v as usize) < count), "mesh {}: an index past its vertices", mesh.index());
                        model.triangles.push([base + t[0], base + t[1], base + t[2]]);
                    }
                }
                None => {
                    for t in 0..count / 3 {
                        let t = t as u32 * 3;
                        model.triangles.push([base + t, base + t + 1, base + t + 2]);
                    }
                }
            }
            model.material_of.extend(std::iter::repeat_n(m, model.triangles.len() - before));
            ensure!(model.triangles.len() <= MAX_TRIANGLES, "more than {MAX_TRIANGLES} triangles");
        }
    }
    ensure!(!model.triangles.is_empty(), "the GLB's scene has no triangles");
    ensure!(model.positions.iter().all(|p| p.is_finite()), "a vertex that is not a number");
    model.materials = materials;
    model.pictures = pictures;
    Ok(model)
}

/// A PNG or JPEG's pixels.
fn decode(bytes: &[u8], mime: &str) -> Result<Picture> {
    let png = bytes.starts_with(b"\x89PNG");
    let jpeg = bytes.starts_with(&[0xff, 0xd8]);
    if png {
        let img = crate::paint::decode_png(bytes, "base colour picture")?;
        let (w, h) = (img.width as usize, img.height as usize);
        ensure!(w <= MAX_PICTURE && h <= MAX_PICTURE, "{w} by {h} pixels, more than {MAX_PICTURE} a side");
        // (decode_png gives rows from the bottom; UVs read from the top)
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in (0..h).rev() {
            for x in 0..w {
                rgb.extend_from_slice(&img.data[(y * w + x) * 4..][..3]);
            }
        }
        return Ok(Picture { width: w, height: h, rgb });
    }
    ensure!(jpeg, "a {mime} picture; only PNG and JPEG are read");
    let mut d = jpeg_decoder::Decoder::new(bytes);
    d.read_info().context("reading the JPEG")?;
    let info = d.info().context("reading the JPEG")?;
    let (w, h) = (usize::from(info.width), usize::from(info.height));
    ensure!(w > 0 && h > 0 && w <= MAX_PICTURE && h <= MAX_PICTURE, "{w} by {h} pixels (1 to {MAX_PICTURE} a side)");
    let px = d.decode().context("decoding the JPEG")?;
    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => px,
        jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|&l| [l, l, l]).collect(),
        jpeg_decoder::PixelFormat::L16 => px.chunks_exact(2).flat_map(|l| [l[0], l[0], l[0]]).collect(),
        jpeg_decoder::PixelFormat::CMYK32 => px
            .chunks_exact(4)
            .flat_map(|p| {
                let k = 255 - u16::from(p[3]);
                [p[0], p[1], p[2]].map(|c| ((255 - u16::from(c)) * k / 255) as u8)
            })
            .collect(),
    };
    ensure!(rgb.len() == w * h * 3, "the JPEG decoded to {} bytes, not {}", rgb.len(), w * h * 3);
    Ok(Picture { width: w, height: h, rgb })
}
