// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Water textures of the area's own for the editor's dark water looks (Murky, Stagnant green, Dark pool): the game's
//! textures for those were drawn for its own tilesets' shallows, a brown or green ground, and the water read as a strip of
//! dark ground; without shiny water the surface is that texture, and EE's water shader takes its colour from its average.
//! These are dark in the look's hue under a sheen of thin bright ripples, so the water still reads as water.

/// One of the looks: the game texture and tint the editor sets for it (atmosphere.js WATER_LOOKS), and the texture written
/// for it instead, its deep colour, its ripples' colour and its alpha.
pub struct Own {
    pub stock: &'static str,
    pub tint: Option<u32>,
    pub texture: &'static str,
    deep: [f32; 3],
    sheen: [f32; 3],
    alpha: f32,
}

pub const OWN: [Own; 3] = [
    Own {
        stock: "trm02_water01",
        tint: Some(0xa09880),
        texture: "ls_wmurky",
        deep: [0.12, 0.14, 0.13],
        sheen: [0.58, 0.64, 0.70],
        alpha: 0.95,
    },
    Own {
        stock: "tds01_water01",
        tint: Some(0x948c70),
        texture: "ls_wstagnant",
        deep: [0.10, 0.14, 0.08],
        sheen: [0.46, 0.55, 0.52],
        alpha: 0.95,
    },
    Own { stock: "ttf01_water01", tint: None, texture: "ls_wdark", deep: [0.05, 0.06, 0.075], sheen: [0.42, 0.48, 0.58], alpha: 0.96 },
];

/// The look whose game texture and tint these are, as the editor sets them; a look set by hand keeps its own.
pub fn own(texture: Option<&str>, tint: Option<[f32; 3]>) -> Option<&'static Own> {
    let rgb = |c: u32| [(c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF].map(|v| v as f32 / 255.0);
    OWN.iter().find(|o| texture == Some(o.stock) && tint == o.tint.map(rgb))
}

impl Own {
    /// The tint a fall into this water takes (falls.rs `props`): its deep colour half way to its ripples', as the pool looks.
    pub fn fall_tint(&self) -> [f32; 3] {
        std::array::from_fn(|i| (self.deep[i] + self.sheen[i]) * 0.5)
    }
}

/// The TXI of the game's own water (ttr01_water01), line for line: its environment map and bumps, and the ripples' wobble and
/// speed (left out, `speed` is 1 and the ripples crawl).
pub const TXI: &str = "bumpyshinytexture ttr01__env\nbumpmaptexture shinywater\n\nproceduretype arturo\nchannelscale 4\n0\n0\n0\n0\n\t\n\
                       channeltranslate 4\n0\n0\n1\n0.5\n\ndistort 1\narturowidth 32\narturoheight 32\ndistortionamplitude 6\nspeed 20\n\n\
                       defaultheight 64\ndefaultwidth 64\n\ndownsamplemin 0\ndownsamplemax 0\n\nalphamean 0.999\n";

const N: usize = 128;

/// Periodic value noise over an N x N picture, `cells` across and `rows` down, quintic between lattice points.
fn noise(cells: usize, rows: usize, seed: u64) -> Vec<f32> {
    let hash = |x: usize, y: usize| {
        let mut h = (x as u64).wrapping_mul(374_761_393) ^ (y as u64).wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_147_483_647);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
    };
    let q = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let axis = |i: usize, c: usize| {
        let x = (i * c) as f32 / N as f32;
        let i0 = x.floor() as usize;
        (i0 % c, (i0 + 1) % c, q(x - i0 as f32))
    };
    let mut out = vec![0.0; N * N];
    for y in 0..N {
        let (b0, b1, fy) = axis(y, rows);
        for x in 0..N {
            let (a0, a1, fx) = axis(x, cells);
            let top = hash(a0, b0) + (hash(a1, b0) - hash(a0, b0)) * fx;
            let bot = hash(a0, b1) + (hash(a1, b1) - hash(a0, b1)) * fx;
            out[y * N + x] = top + (bot - top) * fy;
        }
    }
    out
}

/// Look `o`'s texture: a 32-bit TGA, repeating both ways with no seam.
pub fn texture(o: &Own) -> Vec<u8> {
    let (n1, n2) = (noise(4, 12, 1), noise(8, 24, 2));
    let (swell, grain) = (noise(2, 2, 4), noise(16, 16, 5));
    let mut out = vec![0u8; 18 + N * N * 4];
    out[2] = 2;
    out[12..14].copy_from_slice(&(N as u16).to_le_bytes());
    out[14..16].copy_from_slice(&(N as u16).to_le_bytes());
    out[16] = 32;
    out[17] = 8;
    for k in 0..N * N {
        // (thin lines where the noise crosses its middle: long across, short down, as wind lays ripples)
        let n = 0.55 * n1[k] + 0.45 * n2[k];
        let ridge = ((1.0 - (2.0 * n - 1.0).abs() - 0.82) / 0.18).clamp(0.0, 1.0).powf(1.5);
        let r = (ridge * (0.45 + 0.45 * swell[k])).clamp(0.0, 1.0);
        let shade = 0.92 + 0.16 * grain[k];
        let c: [f32; 3] = std::array::from_fn(|i| ((o.deep[i] + (o.sheen[i] - o.deep[i]) * r) * shade).clamp(0.0, 1.0));
        let a = (o.alpha - 0.04 * r).clamp(0.0, 1.0);
        let p = 18 + k * 4;
        out[p..p + 4].copy_from_slice(&[(c[2] * 255.0) as u8, (c[1] * 255.0) as u8, (c[0] * 255.0) as u8, (a * 255.0) as u8]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_looks_the_editor_sets_get_their_own_texture_and_one_set_by_hand_keeps_its_own() {
        let rgb = |c: u32| [(c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF].map(|v| v as f32 / 255.0);
        assert_eq!(own(Some("trm02_water01"), Some(rgb(0xa09880))).map(|o| o.texture), Some("ls_wmurky"));
        assert_eq!(own(Some("tds01_water01"), Some(rgb(0x948c70))).map(|o| o.texture), Some("ls_wstagnant"));
        assert_eq!(own(Some("ttf01_water01"), None).map(|o| o.texture), Some("ls_wdark"));
        assert!(own(Some("trm02_water01"), Some(rgb(0xffffff))).is_none());
        assert!(own(Some("ttf01_water01"), Some(rgb(0x808080))).is_none());
        assert!(own(Some("ttr01_water01"), None).is_none());
    }

    #[test]
    fn its_textures_are_dark_with_lighter_ripples_and_tile() {
        for o in &OWN {
            let t = texture(o);
            assert_eq!(t.len(), 18 + N * N * 4);
            let lum = |k: usize| t[18 + k * 4..18 + k * 4 + 3].iter().map(|&v| f32::from(v) / 255.0).sum::<f32>() / 3.0;
            let mean = (0..N * N).map(lum).sum::<f32>() / (N * N) as f32;
            let top = (0..N * N).map(lum).fold(0.0, f32::max);
            assert!(mean < 0.22 && top > mean + 0.15, "{}: mean {mean}, brightest {top}", o.texture);
            // (its last column runs on into its first, and its last row into its first)
            for y in 0..N {
                assert!((lum(y * N + N - 1) - lum(y * N)).abs() < 0.2, "{} seam at row {y}", o.texture);
            }
            for x in 0..N {
                assert!((lum((N - 1) * N + x) - lum(x)).abs() < 0.2, "{} seam at column {x}", o.texture);
            }
        }
    }
}
