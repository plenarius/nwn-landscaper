// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A season tree's picture in colour. Such a tree has one picture for the whole year: red is its shading, green the order its leaves
//! fall in (the highest its wood), blue a number a leaf, and its material's parameters say the colours its shader gives them
//! (`ltSummer` and the rest). Drawn as it is, as the editor draws a texture, it is purple with a green trunk.

use mg_image::Rgba;
use mg_image::mtr::{Mtr, Param};

/// A time of year the editor can show a season tree in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Season {
    Spring,
    #[default]
    Summer,
    Autumn,
    Winter,
}

impl Season {
    /// The season called `name`; summer for any other.
    pub(super) fn named(name: &str) -> Season {
        match name {
            "spring" => Season::Spring,
            "autumn" => Season::Autumn,
            "winter" => Season::Winter,
            _ => Season::Summer,
        }
    }
}

/// Green at or above this is wood: it never falls.
const WOOD: f32 = 0.74;
/// Green below this is nothing in any season: the gaps of the picture.
const GAP: f32 = 0.3;

/// Picture `image` in `season` by the colours of its material `m`; None when the material is no season tree's.
pub(super) fn coloured(image: &Rgba, m: &Mtr, season: Season) -> Option<Rgba> {
    let colour = |name: &str| {
        m.params.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).and_then(|(_, p)| match p {
            Param::Float(v) if v.len() == 4 => Some([v[0], v[1], v[2], v[3]]),
            _ => None,
        })
    };
    let summer = colour("ltSummer")?;
    let bark = colour("ltBark").unwrap_or([0.44, 0.40, 0.35, 1.0]);
    let falls = summer[3] > 0.5;
    let or = |name: &str| colour(name).unwrap_or(summer);
    // (each leaf's colour lies between two by its number; an evergreen keeps its summer's all year)
    let (a, b, gone) = match season {
        Season::Autumn if falls => (or("ltAutumnA"), or("ltAutumnB"), GAP),
        Season::Winter if falls => (summer, summer, WOOD),
        Season::Spring if falls => {
            let blossom = or("ltBlossom");
            // (the first leaves: yellower, some still with the bud's colour in them)
            let fresh = [summer[0] * 1.75, summer[1] * 1.6, summer[2] * 1.15, 1.0];
            let bud = colour("ltSpring").filter(|s| s[3] > 0.5).unwrap_or(fresh);
            let budding = [0, 1, 2, 3].map(|k| fresh[k] * 0.6 + bud[k] * 0.4);
            if blossom[3] > 0.5 { (blossom, blossom, GAP) } else { (budding, fresh, 0.42) }
        }
        _ => (summer, summer.map(|v| v * 0.85), GAP),
    };
    let mut out = image.clone();
    for px in out.data.as_chunks_mut::<4>().0 {
        let [shade, order, leaf] = [px[0], px[1], px[2]].map(|v| f32::from(v) / 255.0);
        for k in 0..3 {
            let c = if order >= WOOD { bark[k] } else { a[k] + (b[k] - a[k]) * leaf };
            px[k] = ((c * shade * 1.9).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        px[3] = if order < gone { 0 } else { 255 };
    }
    Some(out)
}

/// How much of a shrunk texel a leaf must cover to be drawn whole: fine leaves are narrower than a texel, and averaged away a birch
/// stands bare in summer (the game's shader draws more of them the farther off it is).
const LEAST: f32 = 0.4;

/// A shrunk picture of `coloured`'s with its fine leaves kept: a texel's cover counted as if [`LEAST`] were all of it. The empty
/// texels take the colour of the leaves' edges, which smaller copies of the picture mix in.
pub(super) fn thickened(mut image: Rgba) -> Rgba {
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    for px in image.data.as_chunks::<4>().0.iter().filter(|p| (1..255).contains(&p[3])) {
        (0..3).for_each(|k| sum[k] += u64::from(px[k]));
        n += 1;
    }
    for px in image.data.as_chunks_mut::<4>().0 {
        if px[3] == 0 && n > 0 {
            (0..3).for_each(|k| px[k] = (sum[k] / n) as u8);
        }
        px[3] = (f32::from(px[3]) / LEAST).min(255.0) as u8;
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_season_tree_is_green_in_summer_gold_in_autumn_and_bare_in_winter() {
        let m = Mtr::parse(
            b"texture0 maple\nparameter float ltSummer 0.3 0.5 0.1 1\nparameter float ltAutumnA 0.9 0.5 0.1 1\n\
              parameter float ltAutumnB 0.9 0.5 0.1 1\nparameter float ltBark 0.4 0.4 0.4 1\n",
        );
        let mut image = Rgba::new(3, 1);
        // A leaf, wood, a gap.
        image.data = vec![134, 128, 0, 255, 134, 255, 0, 255, 134, 0, 0, 255];
        let at = |s| coloured(&image, &m, s).unwrap().data;
        let (summer, autumn, winter) = (at(Season::Summer), at(Season::Autumn), at(Season::Winter));
        assert!(summer[1] > summer[0] && summer[3] == 255 && summer[11] == 0);
        assert!(autumn[0] > autumn[1] && autumn[3] == 255);
        assert_eq!((winter[3], winter[7]), (0, 255), "the leaf has fallen, the wood stands");
        assert!(coloured(&image, &Mtr::parse(b"texture0 maple\n"), Season::Summer).is_none());
        image.data = vec![9, 9, 9, 51, 9, 9, 9, 200, 9, 9, 9, 0];
        assert_eq!(thickened(image).data.iter().skip(3).step_by(4).copied().collect::<Vec<_>>(), [127, 255, 0]);
    }
}
