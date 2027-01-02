// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The textures the editor is sent (`GET /api/texture/<name>`): no larger than [`EDITOR_MAX`] a side. A 2048 texture was a 7 MB
//! PNG, and a bridge kit's three were 20 MB to fetch and decode before it was coloured; the editor's view never shows that much
//! detail. The game, previews and exports keep every texture at full size.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use mg_core::ResType;
use mg_rules::GameData;

use super::seasons::{self, Season};

/// The longest side of a texture as the editor is sent it.
pub(super) const EDITOR_MAX: u32 = 1024;

/// What [`editor_png`] keeps of the game's textures, at most: about 40 of the scaled-down ones.
const KEPT_BYTES: usize = 64 << 20;

/// Texture `name` as PNG for the editor: an import's copy of it, else the image the game means by it, scaled down to `max`
/// (at most [`EDITOR_MAX`]) on its longest side, a season tree's in the colours of `season`; a picker's thumbnails ask for a small one. The game's are kept per opened game
/// (`models::game_key`) and size; an import's are read each time, as they belong to one workspace.
pub(super) fn editor_png(game: &GameData, name: &str, max: u32, season: Season) -> Result<Arc<Vec<u8>>> {
    type Kept = VecDeque<((usize, String, u32, Season), Arc<Vec<u8>>)>;
    let max = max.clamp(16, EDITOR_MAX);
    static KEPT: Mutex<Kept> = Mutex::new(VecDeque::new());
    if let Some(own) = crate::models::import_texture(name) {
        return Ok(Arc::new(png(own.0, &own.1, max)?));
    }
    if name == crate::cover::TEXTURE {
        return Ok(Arc::new(png(ResType::DDS, &crate::cover::dds(), max)?));
    }
    let key = (crate::models::game_key(game), name.to_string(), max, season);
    if let Some((_, p)) = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(k, _)| *k == key) {
        return Ok(p.clone());
    }
    let (restype, data) = nwn_bake::texture::image(game, name).with_context(|| format!("no texture {name}"))?;
    let image = mg_image::read(restype, &data)?.to_rgba();
    let mtr = game.resman.get_named(name, ResType::MTR).ok().map(|d| mg_image::mtr::Mtr::parse(&d));
    let p = Arc::new(match mtr.and_then(|m| seasons::coloured(&image, &m, season)) {
        Some(tree) => encoded(seasons::thickened(shrunk(tree, max)), max)?,
        None => encoded(image, max)?,
    });
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !kept.iter().any(|(k, _)| *k == key) {
        kept.push_back((key, p.clone()));
    }
    while kept.iter().map(|(_, p)| p.len()).sum::<usize>() > KEPT_BYTES && kept.len() > 1 {
        kept.pop_front();
    }
    Ok(p)
}

/// A DDS or TGA as PNG (rows top first), scaled down to `max` on its longest side.
fn png(restype: ResType, data: &[u8], max: u32) -> Result<Vec<u8>> {
    encoded(mg_image::read(restype, data)?.to_rgba(), max)
}

/// [`png`] of a picture already read.
fn encoded(image: mg_image::Rgba, max: u32) -> Result<Vec<u8>> {
    let rgba = shrunk(image, max).top_down();
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, rgba.width, rgba.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&rgba.data)?;
    }
    Ok(out)
}

/// `image` scaled down so its longest side is at most `max`, its shape kept. Each new texel is the average of the old ones under it,
/// colour weighted by alpha so a cut-out's edge does not turn dark (as the mip levels are made). Unchanged when it is no larger.
fn shrunk(image: mg_image::Rgba, max: u32) -> mg_image::Rgba {
    let (w, h) = (image.width, image.height);
    if w.max(h) <= max {
        return image;
    }
    let scale = f64::from(max) / f64::from(w.max(h));
    let (nw, nh) = (((f64::from(w) * scale).round() as u32).max(1), ((f64::from(h) * scale).round() as u32).max(1));
    // The old texels under new texel `i` of `n` along a side of `old`: at least one.
    let span = |i: u32, n: u32, old: u32| {
        let a = (u64::from(i) * u64::from(old) / u64::from(n)) as usize;
        let b = (u64::from(i + 1) * u64::from(old) / u64::from(n)) as usize;
        a..b.max(a + 1)
    };
    let mut out = mg_image::Rgba::new(nw, nh);
    for y in 0..nh {
        let rows = span(y, nh, h);
        for x in 0..nw {
            let cols = span(x, nw, w);
            let (mut sum, mut n) = ([0u64; 4], 0u64);
            for sy in rows.clone() {
                for p in image.data[(sy * w as usize + cols.start) * 4..(sy * w as usize + cols.end) * 4].as_chunks::<4>().0 {
                    let a = u64::from(p[3]);
                    for c in 0..3 {
                        sum[c] += u64::from(p[c]) * a;
                    }
                    sum[3] += a;
                    n += 1;
                }
            }
            let px = if sum[3] > 0 {
                let a = sum[3];
                [((sum[0] + a / 2) / a) as u8, ((sum[1] + a / 2) / a) as u8, ((sum[2] + a / 2) / a) as u8, ((a + n / 2) / n) as u8]
            } else {
                [0; 4]
            };
            let at = (y as usize * nw as usize + x as usize) * 4;
            out.data[at..at + 4].copy_from_slice(&px);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{EDITOR_MAX, png, shrunk};

    fn decoded(p: &[u8]) -> (u32, u32, Vec<u8>) {
        let mut r = png::Decoder::new(p).read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    #[test]
    fn a_large_texture_is_sent_at_1024_its_shape_and_alpha_kept() {
        // A 2048 by 512 TGA (32-bit): left half opaque red, right half a see-through cut-out whose hidden colour is blue.
        let (w, h) = (2048u32, 512u32);
        let mut img = mg_image::Rgba::new(w, h);
        for (i, px) in img.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *px = if (i as u32 % w) < w / 2 { [255, 0, 0, 255] } else { [0, 0, 255, 0] };
        }
        let tga = mg_image::write_tga(&img);
        // (write_tga writes 24 bits: make it 32 with the alpha, as a cut-out's TGA is.)
        let mut tga32 = tga[..18].to_vec();
        tga32[16] = 32;
        tga32[17] = 8;
        for px in img.data.as_chunks::<4>().0 {
            tga32.extend([px[2], px[1], px[0], px[3]]);
        }
        let (pw, ph, data) = decoded(&png(mg_core::ResType::TGA, &tga32, EDITOR_MAX).unwrap());
        assert_eq!((pw, ph), (EDITOR_MAX, 256));
        // A picker's thumbnail is as small as it asks.
        assert_eq!(decoded(&png(mg_core::ResType::TGA, &tga32, 64).unwrap()).0, 64);
        let at = |x: u32, y: u32| &data[((y * pw + x) * 4) as usize..][..4];
        assert_eq!(at(0, 0), [255, 0, 0, 255]);
        assert_eq!(at(pw - 1, ph - 1), [0, 0, 0, 0]);
        // The texel on the edge takes its colour only from the texels that show.
        let edge = shrunk(img.clone(), 3);
        assert_eq!((edge.width, edge.height), (3, 1));
        assert_eq!(edge.pixel(1, 0), [255, 0, 0, 128]);
        // A texture no larger than the limit is sent as it is.
        let small = mg_image::Rgba::new(EDITOR_MAX, 64);
        assert_eq!(shrunk(small.clone(), EDITOR_MAX), small);
    }

    #[test]
    fn a_tall_odd_sized_texture_keeps_its_shape() {
        let img = mg_image::Rgba::new(600, 1500);
        let s = shrunk(img, EDITOR_MAX);
        assert_eq!((s.width, s.height), (410, 1024));
    }
}
