// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Colour groups (docs/DESIGN-glb-import.md, "Paint"): the model's ground colours clustered by k-means in CIE Lab, each group
//! given the library texture nearest it in hue (lightness weighed 0.35, since Meshy bakes its light into the colours), steep
//! groups rock only. In the spike's round trip this painted 88% of the samples with the right kind of ground, against 68% for
//! each sample's nearest texture colour. Each group also gets a role from its colour, slope and what stands on it, which the
//! features are made from.

use rayon::prelude::*;

use super::surface::Scan;
use super::{Group, GroupRoles, Groups, Role, TopSurface};

/// Groups a model's colours fall into.
pub const K: usize = 8;
/// Lightness counts this much against the colour (a and b) when a texture is matched to a group.
const LIGHTNESS: f32 = 0.35;
/// A group whose middle slope is steeper than this (degrees) is painted with rock.
const STEEP_DEG: f32 = 40.0;
/// k-means stops after this many rounds, or once no sample changes group.
const ROUNDS: usize = 60;
/// Roads are grey: a gentle group less saturated than this (and neither dark nor pale). Meshy's olive outcrops are 0.19.
const ROAD_SATURATION: f32 = 0.12;
/// A white group larger than this share of the area is snow or pale rock rather than rapids.
const WHITE_WATER_MOST: f32 = 0.05;
/// A group whose middle slope is under this (degrees) lies level: green-blue there is water.
const LEVEL_DEG: f32 = 6.0;
/// A darker patch's median slope under which it lies flat (degrees), its largest share, how much darker than the open
/// ground it is (Lab lightness), and its spread under which it is one sheet (see `spread`).
const FLAT_DEG: f32 = 3.0;
const PATCH_MOST: f32 = 0.15;
const PATCH_DARKER: f32 = 6.0;
const SHEET_SPREAD: f32 = 0.5;
/// How far above the ground about it a blue group stands before it is no water (m).
const ABOVE_M: f32 = 1.0;
/// How far `spread` looks for another group (samples: 2.5 m).
const SPREAD: usize = 4;
/// A grey group's median slope over which it is cliff, not road (degrees).
const ROAD_DEG: f32 = 25.0;
/// How wide (samples, sigma of a Gaussian) the ground about a sample is, against which a channel lies low: 5 m.
const CHANNEL_SIGMA: f32 = 8.0;
/// Ground texture categories a group may be painted with (not floors and walls).
const GROUND: [&str; 5] = ["Grass", "Earth", "Sand", "Rock", "Snow"];

/// A library texture's colour, for matching: its id, category and mean colour in Lab.
#[derive(Clone, Debug)]
pub struct LibraryColour {
    /// The texture's id in the library.
    pub id: String,
    /// Its category (`Grass`, `Rock`...).
    pub category: String,
    /// Its mean colour, Lab.
    pub lab: [f32; 3],
    /// How far its pixels lie from that mean on average (Lab, lightness counted half): high for a patchy texture, whose mean
    /// is a colour none of it is.
    pub spread: f32,
}

/// The library's ground textures with their mean colours (from each one's small picture), or, with no library, a few starter
/// textures at colours of our own choosing, so the command line and the tests still suggest something.
pub fn library_colours() -> Vec<LibraryColour> {
    from_library().filter(|l| !l.is_empty()).unwrap_or_else(fallback)
}

fn from_library() -> Option<Vec<LibraryColour>> {
    let dir = crate::paint::texture_dir();
    let catalog: serde_json::Value = serde_json::from_slice(&crate::atomic::read(&dir.join("catalog.json")).ok()?).ok()?;
    let mut out = Vec::new();
    for t in catalog["textures"].as_array()? {
        let (Some(id), Some(category)) = (t["id"].as_str(), t["category"].as_str()) else { continue };
        if !GROUND.contains(&category) {
            continue;
        }
        let Ok(img) =
            crate::paint::read_png(&dir.join(format!("{id}_128.png"))).or_else(|_| crate::paint::read_png(&dir.join(format!("{id}.png"))))
        else {
            continue;
        };
        let px = img.data.as_chunks::<4>().0;
        let n = px.len().max(1) as f32;
        let sum = px.iter().fold([0.0f32; 3], |s, p| [s[0] + f32::from(p[0]), s[1] + f32::from(p[1]), s[2] + f32::from(p[2])]);
        let mean = lab(sum.map(|v| v / n));
        let spread = px
            .iter()
            .map(|p| {
                let l = lab([f32::from(p[0]), f32::from(p[1]), f32::from(p[2])]);
                (0.25 * (l[0] - mean[0]).powi(2) + (l[1] - mean[1]).powi(2) + (l[2] - mean[2]).powi(2)).sqrt()
            })
            .sum::<f32>()
            / n;
        out.push(LibraryColour { id: id.to_string(), category: category.to_string(), lab: mean, spread });
    }
    Some(out)
}

fn fallback() -> Vec<LibraryColour> {
    // Our own rough colours for a few starter textures, used only when there is no library to measure.
    [
        ("grassBright", "Grass", [100u8, 150, 60]),
        ("grassMedium", "Grass", [85, 120, 55]),
        ("grassForest", "Grass", [60, 85, 40]),
        ("grassDry", "Grass", [150, 140, 80]),
        ("dirt", "Earth", [120, 95, 65]),
        ("dirtDark", "Earth", [80, 65, 50]),
        ("gravelPebbles", "Earth", [140, 130, 115]),
        ("gravelGrey", "Earth", [125, 125, 120]),
        ("mudSwamp", "Earth", [80, 75, 55]),
        ("sandFine", "Sand", [200, 180, 140]),
        ("rockGrey", "Rock", [125, 125, 125]),
        ("rockBrown", "Rock", [120, 100, 80]),
        ("rockMossy", "Rock", [95, 105, 80]),
        ("snowFresh", "Snow", [235, 240, 245]),
    ]
    .into_iter()
    .map(|(id, category, c)| LibraryColour { id: id.to_string(), category: category.to_string(), lab: lab(c.map(f32::from)), spread: 0.0 })
    .collect()
}

/// sRGB (0 to 255) as CIE Lab, D65.
pub fn lab(rgb: [f32; 3]) -> [f32; 3] {
    let lin = rgb.map(|v| {
        let v = v / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let x = (0.412_456_4 * lin[0] + 0.357_576_1 * lin[1] + 0.180_437_5 * lin[2]) / 0.950_47;
    let y = 0.212_672_9 * lin[0] + 0.715_152_2 * lin[1] + 0.072_175 * lin[2];
    let z = (0.019_333_9 * lin[0] + 0.119_192 * lin[1] + 0.950_304_1 * lin[2]) / 1.088_83;
    let f = |t: f32| if t > 0.008_856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIE Lab (D65) as sRGB.
pub fn srgb(lab: [f32; 3]) -> [u8; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let (fx, fz) = (fy + lab[1] / 500.0, fy - lab[2] / 200.0);
    let inv = |f: f32| if f.powi(3) > 0.008_856 { f.powi(3) } else { (f - 16.0 / 116.0) / 7.787 };
    let (x, y, z) = (inv(fx) * 0.950_47, inv(fy), inv(fz) * 1.088_83);
    let lin = [
        3.240_454_2 * x - 1.537_138_5 * y - 0.498_531_4 * z,
        -0.969_266 * x + 1.876_010_8 * y + 0.041_556 * z,
        0.055_643_4 * x - 0.204_025_9 * y + 1.057_225_2 * z,
    ];
    lin.map(|v| {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0 + 0.5) as u8
    })
}

fn dist2(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// k-means of `points` into `k` groups: k-means++ starts from a fixed seed (the same model gives the same groups), the best of
/// three by their spread. Returns the centres and each point's group.
pub fn kmeans(points: &[[f32; 3]], k: usize) -> (Vec<[f32; 3]>, Vec<u8>) {
    let k = k.clamp(1, points.len().max(1));
    let mut best: Option<(f64, Vec<[f32; 3]>, Vec<u8>)> = None;
    for seed in 0..3u64 {
        let mut rng = fastrand::Rng::with_seed(0x6c62_7369 + seed);
        // k-means++ over a sample of the points (every point weighs in the rounds below).
        let step = (points.len() / 20_000).max(1);
        let sample: Vec<&[f32; 3]> = points.iter().step_by(step).collect();
        let mut centres = vec![*sample[rng.usize(..sample.len())]];
        let mut d: Vec<f32> = sample.iter().map(|p| dist2(p, &centres[0])).collect();
        while centres.len() < k {
            let total: f32 = d.iter().sum();
            let next = if total > 0.0 {
                let mut r = rng.f32() * total;
                d.iter()
                    .position(|&w| {
                        r -= w;
                        r <= 0.0
                    })
                    .unwrap_or(d.len() - 1)
            } else {
                rng.usize(..sample.len())
            };
            centres.push(*sample[next]);
            let c = centres[centres.len() - 1];
            for (w, p) in d.iter_mut().zip(&sample) {
                *w = w.min(dist2(p, &c));
            }
        }
        let mut of = vec![0u8; points.len()];
        for round in 0..ROUNDS {
            let next: Vec<u8> = points
                .par_iter()
                .map(|p| (0..k).min_by(|&a, &b| dist2(p, &centres[a]).total_cmp(&dist2(p, &centres[b]))).unwrap_or(0) as u8)
                .collect();
            let changed = round == 0 || next != of;
            of = next;
            let mut sum = vec![[0.0f64; 3]; k];
            let mut count = vec![0usize; k];
            for (p, &g) in points.iter().zip(&of) {
                let g = usize::from(g);
                for c in 0..3 {
                    sum[g][c] += f64::from(p[c]);
                }
                count[g] += 1;
            }
            for g in 0..k {
                if count[g] > 0 {
                    centres[g] = sum[g].map(|v| (v / count[g] as f64) as f32);
                } else {
                    // (an empty group starts again at the point farthest from its centre)
                    let far = points
                        .iter()
                        .enumerate()
                        .max_by(|a, b| dist2(a.1, &centres[usize::from(of[a.0])]).total_cmp(&dist2(b.1, &centres[usize::from(of[b.0])])));
                    if let Some((_, p)) = far {
                        centres[g] = *p;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // (summed in fixed chunks, in order: the same total whatever the threads)
        let spread: f64 = points
            .par_chunks(4096)
            .zip(of.par_chunks(4096))
            .map(|(p, o)| p.iter().zip(o).map(|(p, &g)| f64::from(dist2(p, &centres[usize::from(g)]))).sum::<f64>())
            .collect::<Vec<f64>>()
            .iter()
            .sum();
        if best.as_ref().is_none_or(|b| spread < b.0) {
            best = Some((spread, centres, of));
        }
    }
    let (_, centres, of) = best.expect("three tries");
    (centres, of)
}

/// The colour groups of `top`, the largest first, each with a texture suggested from `library`. The samples under trees and
/// roofs (`thing`, 1 and 2, as [`super::surface::Scan`] marks them) are a group each, whatever their colour: they are a few
/// percent of a model, scattered, so k-means never gives them one, and the features find trees and buildings by their group.
/// The rest are grouped by k-means into up to [`K`].
pub fn groups(top: &TopSurface, slope: &[f32], thing: &[u8], library: &[LibraryColour]) -> Groups {
    let points: Vec<[f32; 3]> = top.colour.par_iter().map(|c| lab(c.map(f32::from))).collect();
    // (a boulder, 3, takes the group of the ground round it below: it is placed as an object. It is still clustered with the
    // rest, as leaving its samples out moves every other group's edges: a model's water took its shaded banks.)
    let thing_at = |k: usize| if thing.len() == points.len() && thing[k] < 3 { thing[k] } else { 0 };
    let boulder = |k: usize| thing.len() == points.len() && thing[k] == 3;
    // (off the model is left out: `fill_off` gives it a group)
    let on = |k: usize| top.hit.get(k).copied().unwrap_or(true);
    let mut ground: Vec<usize> = (0..points.len()).filter(|&k| thing_at(k) == 0 && on(k)).collect();
    if ground.is_empty() {
        ground = (0..points.len()).collect();
    }
    let ground_points: Vec<[f32; 3]> = ground.iter().map(|&k| points[k]).collect();
    let (mut centres, of_ground) = kmeans(&ground_points, K);
    let k = centres.len();
    // Each sample's cluster: k-means' for the ground, then k for trees and k + 1 for roofs.
    let mut of: Vec<usize> = (0..points.len()).map(|k2| k + usize::from(thing_at(k2)).saturating_sub(1)).collect();
    for (&k2, &g) in ground.iter().zip(&of_ground) {
        of[k2] = usize::from(g);
    }
    for k2 in (0..points.len()).filter(|&k2| !on(k2) && thing_at(k2) == 0) {
        let d = |c: &[f32; 3]| (0..3).map(|i| (c[i] - points[k2][i]).powi(2)).sum::<f32>();
        of[k2] = (0..k).min_by(|&a, &b| d(&centres[a]).total_cmp(&d(&centres[b]))).unwrap_or(0);
    }
    // (each boulder sample: the group of the nearest sample round it that isn't one, breadth first)
    let nx = top.nx.max(1);
    let mut queue: std::collections::VecDeque<usize> = (0..points.len()).filter(|&k2| !boulder(k2)).collect();
    let mut done: Vec<bool> = (0..points.len()).map(|k2| !boulder(k2)).collect();
    while let Some(k2) = queue.pop_front() {
        let (i, j) = (k2 % nx, k2 / nx);
        for m in
            [(i > 0).then(|| k2 - 1), (i + 1 < nx).then(|| k2 + 1), (j > 0).then(|| k2 - nx), (k2 + nx < points.len()).then(|| k2 + nx)]
                .into_iter()
                .flatten()
        {
            if !done[m] {
                done[m] = true;
                of[m] = of[k2];
                queue.push_back(m);
            }
        }
    }
    let mut sum = [[0.0f64; 3]; 2];
    let mut n = [0usize; 2];
    for (k2, &c) in of.iter().enumerate() {
        if c >= k {
            for i in 0..3 {
                sum[c - k][i] += f64::from(points[k2][i]);
            }
            n[c - k] += 1;
        }
    }
    for t in 0..2 {
        centres.push(sum[t].map(|v| (v / n[t].max(1) as f64) as f32));
    }
    let mut count = vec![0usize; k + 2];
    for &c in &of {
        count[c] += 1;
    }
    // Ids by share, the largest first; empty groups dropped.
    let mut order: Vec<usize> = (0..k + 2).filter(|&g| count[g] > 0).collect();
    order.sort_by_key(|&g| std::cmp::Reverse(count[g]));
    let mut id_of = vec![0u8; k + 2];
    for (id, &g) in order.iter().enumerate() {
        id_of[g] = id as u8;
    }
    let of_sample: Vec<u8> = of.iter().map(|&g| id_of[g]).collect();
    let total = of_sample.len().max(1) as f32;
    let groups = order
        .iter()
        .enumerate()
        .map(|(id, &g)| {
            let mut s: Vec<f32> = slope.iter().zip(&of_sample).filter(|&(_, &o)| usize::from(o) == id).map(|(&s, _)| s).collect();
            s.sort_unstable_by(f32::total_cmp);
            let steep = g < k && s.get(s.len() / 2).is_some_and(|&m| m > STEEP_DEG);
            // (the ground under trees is grass, under roofs earth: what shows once they are off it)
            let only = match g.checked_sub(k) {
                Some(0) => Some("Grass"),
                Some(_) => Some("Earth"),
                None => steep.then_some("Rock"),
            };
            Group {
                id: id as u8,
                lab: centres[g],
                srgb: srgb(centres[g]),
                share: count[g] as f32 / total,
                steep,
                suggested: suggest_in(centres[g], only, library),
            }
        })
        .collect::<Vec<_>>();
    Groups { k: groups.len(), of_sample, groups }
}

/// The library texture nearest colour `lab` in hue (lightness weighed [`LIGHTNESS`]), a patchy one ([`PATCHY`]) counted farther,
/// from the textures of category `only` when given and the library has any. (By mean alone, snow with brown heather through it
/// was the nearest to a model's sunlit snow, and painted a mountain in blotches.)
pub(super) fn suggest_in(lab: [f32; 3], only: Option<&str>, library: &[LibraryColour]) -> String {
    let d = |t: &LibraryColour| {
        (LIGHTNESS * (t.lab[0] - lab[0])).powi(2)
            + (t.lab[1] - lab[1]).powi(2)
            + (t.lab[2] - lab[2]).powi(2)
            + (PATCHY_WEIGHT * (t.spread - PATCHY).max(0.0)).powi(2)
    };
    let pick = |only: Option<&str>| {
        library
            .iter()
            .filter(|t| only.is_none_or(|c| t.category == c) && (lab[0] >= SNOWY_L || !snowy(t)))
            .min_by(|a, b| d(a).total_cmp(&d(b)))
            .map(|t| t.id.clone())
    };
    only.and_then(|c| pick(Some(c))).or_else(|| pick(None)).unwrap_or_else(|| crate::textures::EDITOR_DEFAULTS[0].to_string())
}

/// A texture's spread ([`LibraryColour::spread`]) over which it counts as patchy, and how much each unit over counts against it as
/// a colour difference: a grass's blades and shadows spread 7 to 13, snow through heather 20.
const PATCHY: f32 = 14.0;
const PATCHY_WEIGHT: f32 = 2.0;

/// Lab lightness under which a group is no snow: a pale grey sand or stone is not offered a winter texture.
const SNOWY_L: f32 = 70.0;

fn snowy(t: &LibraryColour) -> bool {
    let id = t.id.to_ascii_lowercase();
    t.category == "Snow" || ["winter", "frost", "snow", "ice"].iter().any(|w| id.contains(w))
}

/// Each group's role as its colour, slope and what stands on it suggest, for the builder to change.
pub fn default_roles(scan: &Scan, groups: &Groups) -> GroupRoles {
    let n = groups.k;
    let top = &scan.top;
    // How far each sample lies below the ground about it (m; negative in a hollow or a channel), over about 10 m.
    let around = super::surface::blur(&top.height, top.nx, CHANNEL_SIGMA);
    let mut things = vec![[0usize; 3]; n];
    let mut count = vec![0usize; n];
    let mut slope: Vec<Vec<f32>> = vec![Vec::new(); n];
    let mut below: Vec<Vec<f32>> = vec![Vec::new(); n];
    for (k, &g) in groups.of_sample.iter().enumerate() {
        if !top.hit.get(k).copied().unwrap_or(true) {
            continue;
        }
        let g = usize::from(g);
        count[g] += 1;
        things[g][usize::from(if scan.thing[k] < 3 { scan.thing[k] } else { 0 })] += 1;
        slope[g].push(scan.slope_deg.get(k).copied().unwrap_or(0.0));
        below[g].push(top.height[k] - around[k]);
    }
    let median = |v: &mut Vec<f32>| {
        v.sort_unstable_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let incline: Vec<f32> = slope.iter_mut().map(median).collect();
    let below: Vec<f32> = below.iter_mut().map(median).collect();
    let spread = spread(&groups.of_sample, top.nx, n);
    // The lightness of the open ground: the largest level group with nothing on it.
    let ground_l = groups
        .groups
        .iter()
        .filter(|g| incline[usize::from(g.id)] < LEVEL_DEG && things[usize::from(g.id)][0] * 2 > count[usize::from(g.id)])
        .max_by(|a, b| a.share.total_cmp(&b.share))
        .map(|g| g.lab[0]);
    let roles: Vec<Role> = groups
        .groups
        .iter()
        .map(|g| {
            let id = usize::from(g.id);
            let c = count[id].max(1) as f32;
            let incline = incline[id];
            let (level, in_channels) = (incline < LEVEL_DEG, below[id] < 0.0);
            // A darker patch on the flat, smaller than the ground about it: as one sheet still water, spread out a track.
            let patch = incline < FLAT_DEG && g.share <= PATCH_MOST && ground_l.is_some_and(|l| g.lab[0] < l - PATCH_DARKER);
            let [r, gr, b] = g.srgb.map(|v| f32::from(v) / 255.0);
            let (mx, mn) = (r.max(gr).max(b), r.min(gr).min(b));
            let s = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
            let blue = b > r + 0.06 && b > gr + 0.02 && s > 0.12;
            // (green-blue, a lake's or a river's, only where it lies level or down a channel, falls and all: a teal roof or
            // rock is not water)
            let teal = b > r + 0.06 && (b - gr).abs() <= 0.06 && s > 0.12 && (level || in_channels);
            let white = mx > 0.62 && s < 0.14;
            if things[id][1] as f32 / c > 0.5 {
                Role::Tree
            } else if things[id][2] as f32 / c > 0.5 {
                Role::Roof
            } else if (blue || teal) && below[id] > ABOVE_M {
                // (blue standing well above the ground about it is a tent or a roof, not water)
                Role::Roof
            } else if blue || teal {
                Role::Water
            } else if white && g.share <= WHITE_WATER_MOST && in_channels {
                // Rapids: a little white, down in the channels a river cuts. Wide white, or white on the heights, is snow or
                // pale stone.
                Role::WhiteWater
            } else if g.steep || white {
                Role::Rock
            } else if gr >= r - 0.02 && gr > b + 0.08 {
                // (yellow-green counts: alpine meadows and dry grass are as red as they are green)
                Role::Grass
            } else if s < ROAD_SATURATION && (0.28..0.62).contains(&mx) && incline < ROAD_DEG {
                Role::Road
            } else if r > gr && s > 0.18 && patch {
                if spread[id] < SHEET_SPREAD { Role::Water } else { Role::Road }
            } else if r > gr && s > 0.18 {
                Role::Earth
            } else if s < 0.2 {
                Role::Rock
            } else {
                Role::Other
            }
        })
        .collect();
    GroupRoles(roles)
}

/// Two ground groups are one surface in two lights when their hues are this close (degrees), their chromas within this ratio and
/// their lightness within this (Lab): Meshy bakes sun, shade and occlusion into its colours, so k-means cuts one grass into
/// bands of brightness, which painted with textures of their own drew a meadow as patches of three greens and a brown. Greys
/// (chroma under GREY_C) are one surface within GREY_DL of lightness.
const SHADE_HUE: f32 = 15.0;
const SHADE_CHROMA: f32 = 2.2;
const SHADE_DL: f32 = 20.0;
const GREY_C: f32 = 8.0;
const GREY_DL: f32 = 20.0;

/// How far apart groups `a` and `b` are as one surface: 1 or under, the same surface in another light; infinite, never.
fn shade_apart(a: &Group, b: &Group) -> f32 {
    let chroma = |l: &[f32; 3]| l[1].hypot(l[2]);
    let (ca, cb) = (chroma(&a.lab), chroma(&b.lab));
    let dl = (a.lab[0] - b.lab[0]).abs();
    if ca < GREY_C && cb < GREY_C {
        return dl / GREY_DL;
    }
    if ca < GREY_C || cb < GREY_C || dl > SHADE_DL {
        return f32::INFINITY;
    }
    let hue = |l: &[f32; 3]| l[2].atan2(l[1]).to_degrees();
    let mut dh = (hue(&a.lab) - hue(&b.lab)).abs();
    if dh > 180.0 {
        dh = 360.0 - dh;
    }
    (dh / SHADE_HUE).max((ca / cb).ln().abs() / SHADE_CHROMA.ln())
}

/// Groups of one ground surface in different light ([`shade_apart`]) made one, the closest pairs first and every member within
/// reach of every other, so a run of small steps never joins two surfaces. Only ground joins: grass with grass or earth (an
/// alpine meadow's sunlit side reads yellow), rock with rock, road with road, each steep or not alike; trees, roofs and water
/// keep theirs, as the features are found by them. The joined group takes the larger's role and steepness, the members' mean
/// colour weighed by share, and a texture suggested afresh; ids go by share again.
pub fn merge_shades(groups: &mut Groups, roles: &mut GroupRoles, library: &[LibraryColour]) {
    let n = groups.k;
    let kind = |r: Role| match r {
        Role::Grass | Role::Earth => Some(0),
        Role::Rock => Some(1),
        Role::Road => Some(2),
        _ => None,
    };
    let joins = |a: usize, b: usize| {
        let (ga, gb) = (&groups.groups[a], &groups.groups[b]);
        kind(roles.of(ga.id)).is_some() && kind(roles.of(ga.id)) == kind(roles.of(gb.id)) && ga.steep == gb.steep
    };
    // (each group's set, by its first member)
    let mut set: Vec<usize> = (0..n).collect();
    loop {
        let members = |s: usize, set: &[usize]| (0..n).filter(move |&g| set[g] == s).collect::<Vec<_>>();
        let mut best: Option<(f32, usize, usize)> = None;
        let heads: Vec<usize> = (0..n).filter(|&g| set[g] == g).collect();
        for (i, &x) in heads.iter().enumerate() {
            for &y in &heads[i + 1..] {
                let (mx, my) = (members(x, &set), members(y, &set));
                if !mx.iter().all(|&a| my.iter().all(|&b| joins(a, b))) {
                    continue;
                }
                let d = mx
                    .iter()
                    .flat_map(|&a| my.iter().map(move |&b| (a, b)))
                    .map(|(a, b)| shade_apart(&groups.groups[a], &groups.groups[b]))
                    .fold(0.0, f32::max);
                if d <= 1.0 && best.is_none_or(|(e, _, _)| d < e) {
                    best = Some((d, x, y));
                }
            }
        }
        let Some((_, x, y)) = best else { break };
        for s in &mut set {
            if *s == y {
                *s = x;
            }
        }
    }
    if (0..n).all(|g| set[g] == g) {
        return;
    }
    let heads: Vec<usize> = (0..n).filter(|&g| set[g] == g).collect();
    let merged: Vec<(Group, Role)> = heads
        .iter()
        .map(|&h| {
            let ms: Vec<&Group> = (0..n).filter(|&g| set[g] == h).map(|g| &groups.groups[g]).collect();
            let big = ms.iter().max_by(|a, b| a.share.total_cmp(&b.share)).copied().unwrap_or(&groups.groups[h]);
            let share: f32 = ms.iter().map(|g| g.share).sum();
            let mut lab = [0.0f32; 3];
            for g in &ms {
                for (i, v) in lab.iter_mut().enumerate() {
                    *v += g.lab[i] * g.share / share.max(f32::EPSILON);
                }
            }
            let role = roles.of(big.id);
            let suggested = if ms.len() == 1 {
                big.suggested.clone()
            } else {
                let only = match role {
                    Role::Grass => Some("Grass"),
                    Role::Rock => Some("Rock"),
                    _ => big.steep.then_some("Rock"),
                };
                suggest_in(lab, only, library)
            };
            (Group { id: 0, lab, srgb: srgb(lab), share, steep: big.steep, suggested }, role)
        })
        .collect();
    let mut order: Vec<usize> = (0..heads.len()).collect();
    order.sort_by(|&a, &b| merged[b].0.share.total_cmp(&merged[a].0.share));
    let mut new_of_head = vec![0u8; n];
    for (id, &m) in order.iter().enumerate() {
        new_of_head[heads[m]] = id as u8;
    }
    let remap: Vec<u8> = (0..n).map(|g| new_of_head[set[g]]).collect();
    for o in &mut groups.of_sample {
        *o = remap[usize::from(*o)];
    }
    let mut out = Vec::with_capacity(order.len());
    let mut out_roles = Vec::with_capacity(order.len());
    for (id, &m) in order.iter().enumerate() {
        let (mut g, r) = merged[m].clone();
        g.id = id as u8;
        out.push(g);
        out_roles.push(r);
    }
    groups.k = out.len();
    groups.groups = out;
    *roles = GroupRoles(out_roles);
}

/// For each group, the share of its samples with another group's sample within `SPREAD` samples across or down: low for one
/// solid sheet, high for a strip or a scatter.
fn spread(of_sample: &[u8], nx: usize, k: usize) -> Vec<f32> {
    let ny = of_sample.len() / nx.max(1);
    let mut edge = vec![0usize; k];
    let mut count = vec![0usize; k];
    for (at, &g) in of_sample.iter().enumerate() {
        let (i, j) = (at % nx, at / nx);
        count[usize::from(g)] += 1;
        let across = (i.saturating_sub(SPREAD)..=(i + SPREAD).min(nx - 1)).any(|a| of_sample[j * nx + a] != g);
        if across || (j.saturating_sub(SPREAD)..=(j + SPREAD).min(ny - 1)).any(|b| of_sample[b * nx + i] != g) {
            edge[usize::from(g)] += 1;
        }
    }
    edge.iter().zip(&count).map(|(&e, &c)| e as f32 / c.max(1) as f32).collect()
}

/// Off the model (an island's corners): every sample to one group, the lowest earth or sand group (by its middle height),
/// else the group most common along the model's edge; its colour too, for the pictures. Shares are counted again.
pub fn fill_off(top: &mut TopSurface, groups: &mut Groups, roles: &GroupRoles) {
    let n = top.nx;
    let off: Vec<usize> = (0..top.hit.len()).filter(|&k| !top.hit[k]).collect();
    if off.is_empty() {
        return;
    }
    let mut heights: Vec<Vec<f32>> = vec![Vec::new(); groups.k];
    let mut edge = vec![0usize; groups.k];
    for k in (0..top.hit.len()).filter(|&k| top.hit[k]) {
        let g = usize::from(groups.of_sample[k]);
        heights[g].push(top.height[k]);
        let (i, j) = (k % n, k / n);
        if [(i > 0).then(|| k - 1), (i + 1 < n).then(|| k + 1), (j > 0).then(|| k - n), (k + n < top.hit.len()).then(|| k + n)]
            .into_iter()
            .flatten()
            .any(|m| !top.hit[m])
        {
            edge[g] += 1;
        }
    }
    let low = |g: &Group| {
        let v = &mut heights[usize::from(g.id)].clone();
        v.sort_unstable_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(f32::INFINITY)
    };
    let fill = groups
        .groups
        .iter()
        .filter(|g| roles.of(g.id) == Role::Earth && !heights[usize::from(g.id)].is_empty())
        .min_by(|a, b| low(a).total_cmp(&low(b)))
        .map(|g| g.id)
        .or_else(|| (0..groups.k).max_by_key(|&g| edge[g]).map(|g| g as u8))
        .unwrap_or(0);
    let colour = groups.groups[usize::from(fill)].srgb;
    for &k in &off {
        groups.of_sample[k] = fill;
        top.colour[k] = colour;
    }
    let total = groups.of_sample.len().max(1) as f32;
    for g in &mut groups.groups {
        g.share = groups.of_sample.iter().filter(|&&o| o == g.id).count() as f32 / total;
    }
}

/// The area's paint: its palette (each texture once, in the order the groups first use them) and each sample's index in it,
/// from each group's texture (`textures[id]`).
pub fn paint(groups: &Groups, textures: &[String]) -> (Vec<String>, Vec<u8>) {
    let mut palette: Vec<String> = Vec::new();
    let index: Vec<u8> = (0..groups.k)
        .map(|id| {
            let t = textures.get(id).cloned().unwrap_or_else(|| groups.groups[id].suggested.clone());
            let at = palette.iter().position(|p| *p == t).unwrap_or_else(|| {
                palette.push(t);
                palette.len() - 1
            });
            at as u8
        })
        .collect();
    (palette, groups.of_sample.iter().map(|&g| index[usize::from(g)]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_round_trips_and_knows_white() {
        let w = lab([255.0, 255.0, 255.0]);
        assert!((w[0] - 100.0).abs() < 0.1 && w[1].abs() < 0.1 && w[2].abs() < 0.1, "{w:?}");
        for c in [[12, 200, 40], [200, 180, 140], [90, 90, 90]] {
            assert_eq!(srgb(lab(c.map(f32::from))), c);
        }
    }

    #[test]
    fn kmeans_finds_three_clumps_whatever_their_order() {
        let mut points = Vec::new();
        for i in 0..300 {
            let jitter = (i % 7) as f32 * 0.1;
            points.push([10.0 + jitter, 0.0, 0.0]);
            points.push([50.0, 40.0 + jitter, 0.0]);
            if i % 3 == 0 {
                points.push([90.0, 0.0, -30.0 + jitter]);
            }
        }
        let (centres, of) = kmeans(&points, 3);
        let mut c: Vec<i32> = centres.iter().map(|c| c[0].round() as i32).collect();
        c.sort_unstable();
        assert_eq!(c, [10, 50, 90]);
        assert_eq!(of[0], of[3]);
        assert_ne!(of[0], of[1]);
        // The same points give the same groups.
        assert_eq!(kmeans(&points, 3).1, of);
    }

    #[test]
    fn steep_groups_get_rock_and_green_gets_grass() {
        let lib = fallback();
        let green = lab([95.0, 140.0, 58.0]);
        assert!(suggest_in(green, None, &lib).starts_with("grass"), "{}", suggest_in(green, None, &lib));
        let cat = |id: String| lib.iter().find(|t| t.id == id).unwrap().category.clone();
        assert_eq!(cat(suggest_in(green, Some("Rock"), &lib)), "Rock");
    }

    #[test]
    fn only_snow_light_groups_are_offered_winter_textures() {
        let at = |id: &str, srgb: [f32; 3]| LibraryColour { id: id.into(), category: "Rock".into(), lab: lab(srgb), spread: 0.0 };
        let lib = [at("winterRock", [150.0, 150.0, 152.0]), at("rockBrown", [120.0, 100.0, 80.0])];
        assert_eq!(suggest_in(lab([150.0, 148.0, 145.0]), None, &lib), "rockBrown");
        assert_eq!(suggest_in(lab([230.0, 230.0, 232.0]), None, &lib), "winterRock");
    }

    #[test]
    fn spread_tells_a_sheet_from_a_strip() {
        // 40 by 40: group 1 a 30 by 30 sheet, group 2 a strip 2 wide.
        let of: Vec<u8> = (0..1600)
            .map(|k| match (k % 40, k / 40) {
                (2..32, 2..32) => 1,
                (35..37, _) => 2,
                _ => 0,
            })
            .collect();
        let s = spread(&of, 40, 3);
        assert!(s[1] < SHEET_SPREAD && s[2] > SHEET_SPREAD, "{s:?}");
    }

    /// A scan `n` a side of grass with a channel down its middle (column 16, 2 m deep), and two groups: grass, and white at the
    /// columns `white` picks.
    fn channel(white: impl Fn(usize) -> bool) -> (Scan, Groups) {
        let n = 33;
        let height: Vec<f32> = (0..n * n).map(|k| if k % n == 16 { 8.0 } else { 10.0 }).collect();
        let of_sample: Vec<u8> = (0..n * n).map(|k| u8::from(white(k % n))).collect();
        let share = of_sample.iter().filter(|&&g| g == 1).count() as f32 / (n * n) as f32;
        let group = |id: u8, srgb: [u8; 3], share: f32| Group { id, srgb, share, ..Group::default() };
        let groups = Groups { k: 2, of_sample, groups: vec![group(0, [90, 140, 60], 1.0 - share), group(1, [200, 205, 210], share)] };
        let top = TopSurface { nx: n, ny: n, raw: height.clone(), height, colour: vec![], hit: vec![true; n * n] };
        let scan = Scan {
            top,
            thing: vec![0; n * n],
            bump: vec![0.0; n * n],
            slope_deg: vec![0.0; n * n],
            triangles: 2,
            metres_per_unit: 1.0,
            footprint_m: 20.0,
            relief_m: 2.0,
            things_share: 0.0,
        };
        (scan, groups)
    }

    #[test]
    fn a_little_white_down_a_channel_is_white_water_and_on_the_heights_rock() {
        let (scan, groups) = channel(|i| i == 16);
        assert_eq!(default_roles(&scan, &groups).0, [Role::Grass, Role::WhiteWater]);
        let (scan, groups) = channel(|i| i == 30);
        assert_eq!(default_roles(&scan, &groups).0, [Role::Grass, Role::Rock]);
    }

    #[test]
    fn paint_shares_a_texture_between_groups() {
        let g = |id| Group { id, ..Group::default() };
        let groups = Groups { k: 3, of_sample: vec![0, 1, 2, 2], groups: vec![g(0), g(1), g(2)] };
        let (palette, materials) = paint(&groups, &["dirt".into(), "rockGrey".into(), "dirt".into()]);
        assert_eq!(palette, ["dirt", "rockGrey"]);
        assert_eq!(materials, [0, 1, 0, 0]);
    }

    #[test]
    fn one_grass_in_sun_and_shade_is_one_group_and_water_and_brown_keep_theirs() {
        // (Meshy's grass lit and shaded, a little olive in between, a bare brown, a lake of the same lightness)
        let labs = [[55.0, -25.0, 45.0], [38.0, -18.0, 32.0], [46.0, -14.0, 36.0], [45.0, 10.0, 30.0], [46.0, -10.0, -20.0]];
        let roles = [Role::Grass, Role::Grass, Role::Grass, Role::Earth, Role::Water];
        let groups: Vec<Group> = labs
            .iter()
            .enumerate()
            .map(|(id, &lab)| Group { id: id as u8, lab, srgb: srgb(lab), share: 0.2, suggested: format!("t{id}"), ..Group::default() })
            .collect();
        let mut groups = Groups { k: 5, of_sample: vec![0, 1, 2, 3, 4], groups };
        let mut roles = GroupRoles(roles.to_vec());
        merge_shades(&mut groups, &mut roles, &fallback());
        assert_eq!(groups.k, 3, "{:?}", groups.groups);
        let grass = groups.of_sample[0];
        assert_eq!(&groups.of_sample[..3], [grass; 3]);
        assert_ne!(groups.of_sample[3], grass);
        assert_eq!(roles.of(groups.of_sample[4]), Role::Water);
        assert!((groups.groups[usize::from(grass)].share - 0.6).abs() < 1e-6);
        assert_eq!(groups.groups.iter().map(|g| g.id).collect::<Vec<_>>(), [0, 1, 2]);
    }

    #[test]
    fn a_patchy_texture_loses_to_a_plain_one_its_mean_matches_less_well() {
        let tex = |id: &str, lab: [f32; 3], spread: f32| LibraryColour { id: id.into(), category: "Snow".into(), lab, spread };
        // (snow through heather averages to the model's sunlit snow; plain snow is bluer)
        let library = [tex("patchySnow", [80.0, 1.0, -2.0], 20.0), tex("snow", [89.0, -2.0, -8.0], 2.0)];
        assert_eq!(suggest_in([84.0, 0.5, -1.0], Some("Snow"), &library), "snow");
        let library = [tex("patchySnow", [80.0, 1.0, -2.0], 12.0), tex("snow", [89.0, -2.0, -8.0], 2.0)];
        assert_eq!(suggest_in([84.0, 0.5, -1.0], Some("Snow"), &library), "patchySnow");
    }
}
