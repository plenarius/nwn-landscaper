// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Library textures' normal maps in the shared hak: BioWare DDS, DXT5 with x in alpha and y in green ("DXT5nm"), docs/DESIGN-normal-maps.md.

use mg_image::Rgba;

use crate::dds::{dxt1_block, half};

/// A normal map as a BioWare DDS (4 channels, DXT5) with its whole mip chain, "DXT5nm": `img` holds a unit normal per pixel as
/// `n * 0.5 + 0.5` in red, green and blue (OpenGL: green up the picture; rows bottom first); the file keeps x in alpha (its own
/// 8-bit block, so smooth slopes don't step) and y in green. Blue holds each level's mean facing ([`NORMAL_FACING_SCALE`]): the
/// tile shaders divide by it, so a normal map shades the ground about as bright as it was flat (docs/DESIGN-normal-maps.md, the
/// verdict). Each level's own mean, as the levels average the relief away: far-off ground isn't brightened.
pub fn dds_normal(img: &Rgba) -> Vec<u8> {
    let top = dxt5nm(img);
    let mut out = Vec::new();
    out.extend(img.width.to_le_bytes());
    out.extend(img.height.to_le_bytes());
    out.extend(4u32.to_le_bytes());
    out.extend((top.len() as u32).to_le_bytes());
    out.extend(1f32.to_le_bytes());
    out.extend(&top);
    let mut level = img.clone();
    while level.width > 1 || level.height > 1 {
        level = half(&level);
        out.extend(dxt5nm(&level));
    }
    out
}

/// How a level's mean facing (the mean of z rebuilt from x and y, 0.75 to 1) is kept in its blue: `(1 - mean) * this`, 0 to 1,
/// so blue's 5 bits step the brightness by 0.8 %. The shader reads it back as `1 - blue / this`.
pub const NORMAL_FACING_SCALE: f32 = 4.0;

/// The mean facing of normal picture `img`: the mean of each pixel's z rebuilt from its x and y, as the shader rebuilds it.
pub fn normal_facing(img: &Rgba) -> f32 {
    let mut sum = 0f64;
    for p in img.data.as_chunks::<4>().0 {
        let (x, y) = (f32::from(p[0]) / 127.5 - 1.0, f32::from(p[1]) / 127.5 - 1.0);
        sum += f64::from((1.0 - x * x - y * y).max(0.0).sqrt());
    }
    (sum / f64::from((img.width * img.height).max(1))) as f32
}

/// One level of [`dds_normal`].
fn dxt5nm(img: &Rgba) -> Vec<u8> {
    let facing = normal_facing(img);
    let blue = ((1.0 - facing) * NORMAL_FACING_SCALE).clamp(0.0, 1.0);
    // (Exactly a 5-bit level, so every pixel of every block decodes to the same blue.)
    let blue = (blue * 31.0).round() * 255.0 / 31.0;
    let (w, h) = (img.width, img.height);
    let mut out = Vec::with_capacity(((w as usize).div_ceil(4)) * ((h as usize).div_ceil(4)) * 16);
    for by in (0..h).step_by(4) {
        for bx in (0..w).step_by(4) {
            let px: [[u8; 4]; 16] = std::array::from_fn(|i| img.pixel((bx + i as u32 % 4).min(w - 1), (by + i as u32 / 4).min(h - 1)));
            out.extend(alpha_block(&px.map(|p| p[0])));
            out.extend(dxt1_block(&px.map(|p| [0.0, f32::from(p[1]), blue])));
        }
    }
    out
}

/// One DXT5 alpha block of 16 values: the block's lowest and highest as endpoints (8-value mode), each value the nearest of the
/// eight.
fn alpha_block(a: &[u8; 16]) -> [u8; 8] {
    let (hi, lo) = (*a.iter().max().expect("16 values"), *a.iter().min().expect("16 values"));
    let mut out = [hi, lo, 0, 0, 0, 0, 0, 0];
    if hi == lo {
        return out;
    }
    // (Index 0 is hi, 1 lo, 2 to 7 six steps between, from hi.)
    let pal: [f32; 8] = std::array::from_fn(|i| match i {
        0 => f32::from(hi),
        1 => f32::from(lo),
        _ => ((8 - i) as f32 * f32::from(hi) + (i - 1) as f32 * f32::from(lo)) / 7.0,
    });
    let mut bits = 0u64;
    for (i, &v) in a.iter().enumerate() {
        let best = (0..8).min_by(|&x, &y| (pal[x] - f32::from(v)).abs().total_cmp(&(pal[y] - f32::from(v)).abs())).expect("0..8");
        bits |= (best as u64) << (i * 3);
    }
    out[2..8].copy_from_slice(&bits.to_le_bytes()[..6]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A normal picture of a slope rising `rise` metres a metre towards the picture's top (rows bottom first), OpenGL.
    fn slope(w: u32, h: u32, rise: f32) -> Rgba {
        let len = (1.0 + rise * rise).sqrt();
        let n = [0.0, -rise / len, 1.0 / len];
        crate::paint::picture(w, h, |_, _| n.map(|c| c * 0.5 + 0.5))
    }

    /// The largest level of a BioWare DDS, decoded (rows bottom first).
    fn decoded(dds: &[u8]) -> (mg_image::Texture, Rgba) {
        let t = mg_image::read(mg_core::ResType::DDS, dds).unwrap();
        let rgba = t.to_rgba();
        (t, rgba)
    }

    #[test]
    fn a_normal_map_is_dxt5_with_x_in_alpha_y_in_green_and_every_level() {
        let img = slope(512, 512, 0.5);
        let dds = dds_normal(&img);
        // The design's measure: 349,572 bytes at 512 px with its mip levels.
        assert_eq!(dds.len(), 349_572);
        let (t, rgba) = decoded(&dds);
        assert_eq!((t.width, t.height, t.mips.len()), (512, 512, 10));
        assert!(t.has_alpha);
        let p = rgba.pixel(100, 300);
        let (x, y) = (f32::from(p[3]) / 127.5 - 1.0, f32::from(p[1]) / 127.5 - 1.0);
        assert!(x.abs() < 0.02, "x {x}");
        assert!((y + 0.447).abs() < 0.02, "y {y}");
    }

    #[test]
    fn a_slope_rising_north_faces_south_as_the_shader_reads_it() {
        // Ground rising towards the picture's top, which lies north when drawn from above: its normal leans south, so the decoded y
        // (lsNmDecode: green) is negative, and x (alpha) is 0. Its mean facing is in blue.
        let (_, rgba) = decoded(&dds_normal(&slope(64, 64, 1.0)));
        for (x, y) in [(0, 0), (31, 40), (63, 63)] {
            let p = rgba.pixel(x, y);
            let (nx, ny) = (f32::from(p[3]) / 127.5 - 1.0, f32::from(p[1]) / 127.5 - 1.0);
            assert!(nx.abs() < 0.02 && (ny + 0.707).abs() < 0.03, "({x}, {y}): {nx} {ny}");
            let facing = 1.0 - f32::from(p[2]) / 255.0 / NORMAL_FACING_SCALE;
            assert!((facing - 0.75).abs() < 0.01, "a 45 degree slope faces 0.707 up, kept as the lowest, 0.75: {facing}");
        }
    }

    #[test]
    fn each_level_keeps_its_own_mean_facing() {
        // Ridges a pixel wide, leaning east and west in turn: the full picture faces 0.8 up on average, its halvings average
        // the leans away and face straight up.
        let img = crate::paint::picture(64, 64, |x, _| if x % 2 == 0 { [0.8, 0.5, 0.9] } else { [0.2, 0.5, 0.9] });
        assert!((normal_facing(&img) - 0.8).abs() < 0.01);
        let dds = dds_normal(&img);
        let t = mg_image::read(mg_core::ResType::DDS, &dds).unwrap();
        let blue = |level: usize| {
            let (w, h) = t.level_dims(level);
            let px = mg_image::bc::decode(t.format, w, h, &t.mips[level]);
            1.0 - f32::from(px[2]) / 255.0 / NORMAL_FACING_SCALE
        };
        assert!((blue(0) - 0.8).abs() < 0.01, "{}", blue(0));
        assert!((blue(1) - 1.0).abs() < 0.01, "{}", blue(1));
    }

    #[test]
    fn an_alpha_block_keeps_eight_bits_where_a_colour_endpoint_has_six() {
        let a: [u8; 16] = std::array::from_fn(|i| 100 + i as u8 * 3);
        let b = alpha_block(&a);
        assert_eq!((b[0], b[1]), (145, 100));
        let bits = u64::from_le_bytes([b[2], b[3], b[4], b[5], b[6], b[7], 0, 0]);
        for (i, &v) in a.iter().enumerate() {
            let k = ((bits >> (i * 3)) & 7) as usize;
            let got = match k {
                0 => 145.0,
                1 => 100.0,
                _ => ((8 - k) as f32 * 145.0 + (k - 1) as f32 * 100.0) / 7.0,
            };
            assert!((got - f32::from(v)).abs() <= 3.3, "{i}: {v} as {got}");
        }
        assert_eq!(alpha_block(&[7; 16]), [7, 7, 0, 0, 0, 0, 0, 0]);
    }
}
