// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The features of an area made from a diorama GLB (docs/DESIGN-glb-import.md, Roads to Buildings): roads, lakes, rivers with
//! level steps, tree patches and buildings, found in the top surface and its colour groups. Pure functions over the grid; the
//! editor draws them with its own commands (draw_road, draw_lake, draw_stream), so each holds to what those commands accept.
//!
//! Everything works on the area's samples (0.625 m apart, south row first): masks of the samples a role covers, their
//! skeletons, and centre lines or outlines in metres from the area's south-west corner.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::glb::{GroupRoles, Groups, Role, SPACING, TopSurface};

/// The features file (`<name>.features.json`, CONTRACT.md): metres, x east and y north from the area's south-west corner.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Features {
    pub format: u32,
    pub roads: Vec<Road>,
    pub lakes: Vec<Lake>,
    pub rivers: Vec<River>,
    pub trees: Vec<TreePatch>,
    pub buildings: Vec<Building>,
    /// Boulders, placed as rock objects: Meshy's painted as ground were lumps of pebbles in a meadow.
    #[serde(default)]
    pub boulders: Vec<Boulder>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Boulder {
    pub at: [f32; 2],
    /// Across, as a round stone of its area from above (m).
    pub size: f32,
    /// How far it stood over the ground (m).
    pub height: f32,
    /// Its mean colour in the model (sRGB), so it is placed as a rock of its colour: a red desert boulder stood out in a grey
    /// alpine meadow.
    #[serde(default)]
    pub colour: [u8; 3],
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Road {
    pub points: Vec<[f32; 2]>,
    pub width: f32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Lake {
    pub outline: Vec<[f32; 2]>,
    /// The level it is drawn at: no higher than its lowest shore holds.
    pub level: f32,
    /// The model's water surface (m, the middle of its sheet), and how far the drawn level lies under it (m): over a few
    /// tenths, the model's shore is lower than its water, and the bank wants raising for the water to show.
    #[serde(default)]
    pub surface: f32,
    #[serde(default)]
    pub below: f32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct River {
    /// The centre line, from its high end down.
    pub bed: Vec<[f32; 2]>,
    pub width: f32,
    /// Level pools, lowest first; none where the banks can't hold water.
    pub steps: Vec<Step>,
    /// The stretches of centre line with no step, from the high end down, each ending a bed's width and a metre short of a
    /// step: drawn as dry streams after the steps, they cut nothing beside a step's water.
    pub dry: Vec<Vec<[f32; 2]>>,
    pub falls: Vec<Fall>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Step {
    /// Its water's edge: the bed's width round the piece of centre line it covers.
    pub outline: Vec<[f32; 2]>,
    pub level: f32,
    /// The piece of the river's centre line it covers, high end first: draw it as a stream with this level.
    pub bed: Vec<[f32; 2]>,
    /// How deep the bed is cut under the water (m).
    pub depth: f32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Fall {
    pub at: [f32; 2],
    pub drop: f32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TreePatch {
    pub outline: Vec<[f32; 2]>,
    /// The share of the patch that trees stand on.
    pub density: f32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Building {
    pub at: [f32; 2],
    /// Along its long side, then across it (m).
    pub size: [f32; 2],
    /// How far its roof stands over the ground (m).
    pub height: f32,
    /// The long side's direction, radians anticlockwise from east, 0 to pi.
    pub turn: f32,
}

/// The features with the boulders `thing` marks (3, as the scan marks them; empty: none).
pub fn features_with(top: &TopSurface, groups: &Groups, roles: &GroupRoles, thing: &[u8]) -> Features {
    let mut f = features(top, groups, roles);
    if thing.len() == top.height.len() {
        let g = Grid { nx: top.nx, ny: top.ny };
        let mask: Vec<bool> = thing.iter().map(|&t| t == 3).collect();
        let (lbl, n) = label(&g, &mask);
        for ks in members(&lbl, n) {
            let pts = g.metres(&ks);
            let m = pts.len() as f32;
            let at = [pts.iter().map(|p| p[0]).sum::<f32>() / m, pts.iter().map(|p| p[1]).sum::<f32>() / m];
            let size = 2.0 * (m * SPACING * SPACING / std::f32::consts::PI).sqrt();
            let height = ks.iter().map(|&k| top.raw[k] - top.height[k]).fold(0.0, f32::max);
            let mut sum = [0.0f32; 3];
            for c in ks.iter().filter_map(|&k| top.colour.get(k)) {
                for i in 0..3 {
                    sum[i] += f32::from(c[i]);
                }
            }
            let colour = sum.map(|v| (v / m).round().clamp(0.0, 255.0) as u8);
            if size >= BOULDER_LEAST {
                f.boulders.push(Boulder { at: round_pt(at), size: round2(size), height: round2(height), colour });
            }
        }
    }
    f
}

/// The smallest boulder placed (m across).
const BOULDER_LEAST: f32 = 1.0;

/// The editor takes 2 to 64 points a curve (roads.js ANCHORS_MAX).
const POINTS_MAX: usize = 64;
/// A thing stands on the ground when it is this much over it (m): Meshy's ground has its own bumps under a metre.
const STANDS: f32 = 1.0;
/// A road is no steeper than this (degrees), and its colour this even (the luminance's deviation round it, 0 to 1).
const ROAD_SLOPE: f32 = 32.0;
const ROAD_EVEN: f32 = 0.06;
/// Road widths (m): narrower than the least is too narrow to walk in the game (Meshy's roads are 1 to 3 m at 16 tiles), and a
/// "road" wider than the most is a yard or a blob of smooth rock.
const ROAD_WIDTH: (f32, f32) = (2.5, 10.0);
/// Samples an opening of the road mask erodes each way to find yards: 7 by 7 samples, a square 4.4 m a side, wider than
/// Meshy's roads at 16 tiles.
const YARD: usize = 3;
/// The shortest road and river kept (m), and the longest gap a road or river is joined across (m): shadows and junctions.
const ROAD_MIN: f32 = 8.0;
const RIVER_MIN: f32 = 12.0;
const GAP_MAX: f32 = 8.0;
/// Water lying this level (the height's deviation, m) is a lake; at least this big (m²).
const LAKE_FLAT: f32 = 0.3;
const LAKE_MIN: f32 = 30.0;
/// The rim left out when measuring how level a lake lies (samples).
const LAKE_RIM: usize = 3;
/// A river bed with most of its length this near the model's or the area's edge is dropped (m).
const EDGE_BED: f32 = 4.0;
/// How far under its lowest rim a lake is drawn (m).
const LAKE_MARGIN: f32 = 0.05;
/// How far past its outline the editor may draw a lake's water (m): the outline is simplified to 0.6 m and the editor's curve
/// runs smooth through it (Runestone Falls' lake 1: its banks cut 0.4 m lower than the outline alone says).
const LAKE_EDGE_SLACK: f32 = 0.8;
/// A river step: its ground falls at most this much along it (m), its water stands at most this far under the ground at its
/// low end (m; more and the banks are too low to hold it), and it is at least this long (m).
const STEP_FALL: f32 = 0.8;
const STEP_SUNK: f32 = 0.5;
const STEP_MIN: f32 = 2.5;
/// How deep a step's bed is cut under its water (m), and how far from the area's edge its water stays (m).
const STEP_DEPTH: f32 = 0.6;
const EDGE_KEEP: f32 = 3.0;
/// A fall where the ground drops at least this much (m) within FALL_RUN along the river, or white water drops FALL_WHITE.
const FALL_DROP: f32 = 1.0;
const FALL_WHITE: f32 = 0.6;
const FALL_RUN: f32 = 2.5;
/// Tree patches and buildings at least this big (m²).
const PATCH_MIN: f32 = 20.0;
const BUILDING_MIN: f32 = 4.0;

/// The features of `top`, its samples' groups in `groups` given `roles`.
pub fn features(top: &TopSurface, groups: &Groups, roles: &GroupRoles) -> Features {
    let g = Grid { nx: top.nx, ny: top.ny };
    let role: Vec<Role> = (0..g.len()).map(|k| if top.hit[k] { roles.of(groups.of_sample[k]) } else { Role::Other }).collect();
    let is = |r: &[Role]| -> Vec<bool> { role.iter().map(|x| r.contains(x)).collect() };
    let water = is(&[Role::Water, Role::WhiteWater]);
    let (lakes, lake_mask) = lakes(&g, top, &water);
    // (and not the strips round a lake's rim, left out of it when measured)
    let near_lake = dilate(&g, &lake_mask, LAKE_RIM + 1);
    let river_water: Vec<bool> = water.iter().zip(&near_lake).map(|(&w, &l)| w && !l).collect();
    let ground = lake_banks(&g, &top.height, &lakes);
    Features {
        format: 1,
        roads: roads(&g, top, &is(&[Role::Road])),
        lakes,
        rivers: rivers(&g, top, ground, &river_water, &is(&[Role::WhiteWater])),
        trees: tree_patches(&g, top, &is(&[Role::Tree])),
        buildings: buildings(&g, top, &is(&[Role::Roof])),
        boulders: Vec::new(),
    }
}

// Roads.

fn roads(g: &Grid, top: &TopSurface, road: &[bool]) -> Vec<Road> {
    let slope = slope_deg(g, &top.height);
    let even = lum_deviation(g, &top.colour);
    let mut mask: Vec<bool> = (0..g.len())
        .map(|k| road[k] && slope[k] < ROAD_SLOPE && even[k] <= ROAD_EVEN && top.raw[k] - top.height[k] < STANDS * 0.5)
        .collect();
    // (a shadow or a speck of another colour across a road breaks it: closed over a sample)
    mask = close(g, &mask, 1);
    mask = remove_small(g, &mask, (12.0 / (SPACING * SPACING)) as usize);
    let dist = edt(g, &mask);
    let mut sk = thin(g, &mask);
    // (a yard, a square or a fort's stone floor is road-coloured but no road: what an opening the size of a wide road keeps,
    // with a sample round it, is left out; the roads stop at its edge)
    let yard = dilate(g, &open(g, &mask, YARD), 1);
    for (s, y) in sk.iter_mut().zip(&yard) {
        *s &= !y;
    }
    join_gaps(g, &mut sk, &top.height, GAP_MAX, ROAD_SLOPE);
    let mut out = Vec::new();
    for path in branched_paths(g, &sk, (ROAD_MIN / SPACING) as usize) {
        let Some(width) = width_of(&path, &dist) else { continue };
        if width > ROAD_WIDTH.1 {
            continue;
        }
        let points = simplified(&g.metres(&path), 0.6);
        out.push(Road { points, width: round2(width.max(ROAD_WIDTH.0)) });
    }
    out
}

/// A road's or river's width (m) from its centre line's distances to the mask's edge: a band `w` samples wide puts its centre
/// (w + 1) / 2 samples from the nearest sample outside. None when the line has none inside the mask (all joined gaps).
fn width_of(path: &[usize], dist: &[f32]) -> Option<f32> {
    let mut d: Vec<f32> = path.iter().map(|&k| dist[k]).filter(|&v| v > 0.0).collect();
    if d.is_empty() {
        return None;
    }
    d.sort_unstable_by(f32::total_cmp);
    Some(((2.0 * d[d.len() / 2] - 1.0) * SPACING).max(SPACING))
}

// Lakes.

/// The level pieces of water, and the samples they cover.
fn lakes(g: &Grid, top: &TopSurface, water: &[bool]) -> (Vec<Lake>, Vec<bool>) {
    let mask = open(g, water, 1);
    let (lbl, n) = label(g, &mask);
    let mut out = Vec::new();
    let mut covered = vec![false; g.len()];
    for (c, ks) in members(&lbl, n).into_iter().enumerate() {
        if (ks.len() as f32) * SPACING * SPACING < LAKE_MIN {
            continue;
        }
        let hs: Vec<f32> = ks.iter().map(|&k| top.height[k]).collect();
        let inside: Vec<bool> = (0..g.len()).map(|k| lbl[k] == c as u32 + 1).collect();
        // (how level it lies: over its interior, as a model's water climbs its shore at the rim, and as the median's spread, as a
        // dip in its bed lies under the water anyway)
        let core = erode(g, &inside, LAKE_RIM);
        let mut flat: Vec<f32> = ks.iter().filter(|&&k| core[k]).map(|&k| top.height[k]).collect();
        if (flat.len() as f32) * SPACING * SPACING < LAKE_MIN / 2.0 {
            flat.clone_from(&hs);
        }
        let mid = median_of(&mut flat);
        let mut off: Vec<f32> = flat.iter().map(|h| (h - mid).abs()).collect();
        let dev = 1.4826 * median_of(&mut off);
        if dev > LAKE_FLAT {
            continue;
        }
        let mut sorted = hs.clone();
        sorted.sort_unstable_by(f32::total_cmp);
        // (no higher than the ground in a ring round it: the editor refuses water that spills over a low shore)
        let ring = dilate(g, &inside, 2);
        let shore = (0..g.len()).filter(|&k| ring[k] && !inside[k]).map(|k| top.height[k]).fold(f32::INFINITY, f32::min);
        let outline = outline_of(g, &inside, 0.6);
        if outline.len() < 3 {
            continue;
        }
        // (a little under its rim: the editor's samples fall a hair off ours)
        let level = floor_dm(sorted[sorted.len() / 2].min(shore).min(rim_of(g, &top.height, &outline) - LAKE_MARGIN));
        for &k in &ks {
            covered[k] = true;
        }
        out.push(Lake { outline, level, surface: round2(mid), below: round2((mid - level).max(0.0)) });
    }
    (out, covered)
}

/// The ground `h` as the lakes leave it: the editor slopes a lake's banks up from its water at 45 degrees (lake.js), so a sample
/// d metres out stands no higher than the level plus d. (A river drawn after them must keep its water within those banks.)
fn lake_banks(g: &Grid, h: &[f32], lakes: &[Lake]) -> Vec<f32> {
    let mut out = h.to_vec();
    for l in lakes {
        let dry: Vec<bool> = wet_of(g, &l.outline).iter().map(|w| !w).collect();
        // (in samples to the nearest wet one, less one: the outline may lie up to a sample past it; and less LAKE_EDGE_SLACK)
        for (k, d) in edt(g, &dry).into_iter().enumerate() {
            out[k] = out[k].min(l.level + ((d - 1.0) * SPACING - LAKE_EDGE_SLACK).max(0.0));
        }
    }
    out
}

/// The lowest ground right outside `outline` as the editor tests a lake (lake.js): a sample inside it is wet, and a neighbour
/// outside under the water's level lets it out.
fn rim_of(g: &Grid, h: &[f32], outline: &[[f32; 2]]) -> f32 {
    let wet = wet_of(g, outline);
    (0..g.len()).filter(|&k| wet[k]).flat_map(|k| g.around(k)).filter(|&q| !wet[q]).map(|q| h[q]).fold(f32::INFINITY, f32::min)
}

/// The samples inside `outline`.
fn wet_of(g: &Grid, outline: &[[f32; 2]]) -> Vec<bool> {
    let inside = |k: usize| {
        let (i, j) = g.xy(k);
        let (x, y) = (i as f32 * SPACING, j as f32 * SPACING);
        let mut odd = false;
        for (a, b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
            if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                odd = !odd;
            }
        }
        odd
    };
    (0..g.len()).map(inside).collect()
}

/// The middle of `v` (sorted in place; 0 when empty).
fn median_of(v: &mut [f32]) -> f32 {
    v.sort_unstable_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

// Rivers.

fn rivers(g: &Grid, top: &TopSurface, ground: Vec<f32>, water: &[bool], white: &[bool]) -> Vec<River> {
    let mut mask = close(g, water, 2);
    mask = remove_small(g, &mask, (6.0 / (SPACING * SPACING)) as usize);
    let dist = edt(g, &mask);
    let mut sk = thin(g, &mask);
    join_gaps(g, &mut sk, &top.height, GAP_MAX, 60.0);
    let mut out = Vec::new();
    // (the ground as the lakes and the rivers' steps leave it, drawn in this order: fit_steps)
    let mut cut = ground;
    // (a bed traced along the model's edge or the area's is the model's side, not a river)
    let band = (EDGE_BED / SPACING) as usize;
    let off: Vec<bool> = top.hit.iter().map(|&h| !h).collect();
    let near_off = dilate(g, &off, band);
    let edgy = |k: usize| {
        let (i, j) = g.xy(k);
        near_off[k] || i < band || j < band || i + band >= g.nx || j + band >= g.ny
    };
    for mut path in branched_paths(g, &sk, (RIVER_MIN / SPACING) as usize) {
        if path.iter().filter(|&&k| edgy(k)).count() * 2 > path.len() {
            continue;
        }
        let Some(width) = width_of(&path, &dist) else { continue };
        let width = round2(width.clamp(2.0, 30.0));
        if top.height[path[0]] < top.height[path[path.len() - 1]] {
            path.reverse();
        }
        let line = g.metres(&path);
        let bed = simplified(&line, 0.8);
        let along = resample(&line, SPACING);
        let (steps, spans) = fit_steps(g, top, &along, width, &mut cut);
        let falls = falls_of(g, top, &along, white, &steps);
        let dry = dry_of(&along, &spans, width);
        out.push(River { bed, width, steps, dry, falls });
    }
    out
}

/// A river's points every `SPACING` along its centre line (high end first).
struct Along {
    p: Vec<[f32; 2]>,
}

fn resample(line: &[[f32; 2]], every: f32) -> Along {
    let mut p = vec![line[0]];
    let mut left = every;
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = dist2(a, b);
        let mut at = left;
        while at <= len {
            let t = at / len;
            p.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            at += every;
        }
        left = at - len;
    }
    Along { p }
}

/// Level steps down a river, lowest first, each fitted to its banks as the editor tests them (streams.js streamBodies and
/// sills): a stream holds water over the samples within half its width of its line, so its level must stand no higher than
/// the ground of any sample next to those, its banks and the lip it meets the step below at included. Here that is every
/// sample from a little inside half the width to a sample's diagonal past it (the editor's curve runs smooth through the
/// points, a few centimetres off the line), floored to the 10 cm. A step grows up the river from its low end while its ground
/// falls no more than STEP_FALL and its water stands no further than STEP_SUNK under the ground at its low end; where no step
/// of STEP_MIN fits (low banks), the river runs dry for a sample and tries again. Also returns each step's span of `along`.
/// The steps' cuts go into `cut` (the ground as the rivers drawn so far leave it).
fn fit_steps(g: &Grid, top: &TopSurface, along: &Along, width: f32, cut: &mut [f32]) -> (Vec<Step>, Vec<(usize, usize)>) {
    let n = along.p.len();
    if n < 2 {
        return (Vec::new(), Vec::new());
    }
    let gr: Vec<f32> = along.p.iter().map(|&q| g.height_at(&top.height, q)).collect();
    // (water never climbs: the lowest ground from the high end down)
    let mut low = gr.clone();
    for i in 1..n {
        low[i] = low[i].min(low[i - 1]);
    }
    let half = width / 2.0;
    let (inner, outer) = (half - 0.2, half + SPACING * std::f32::consts::SQRT_2);
    // (each sample's distance to the step's line so far, out to `outer`)
    let add = |near: &mut HashMap<usize, f32>, p: [f32; 2], q: [f32; 2]| near_segment(g, near, p, q, outer);
    // (`cut`: the ground as the steps drawn so far leave it, this river's and those before it: each cuts its bed under its water
    // and its banks down to a metre over it a metre out (streams.js BANK_SLOPE); where a step meets the one below end to end,
    // that one's water is the lip, at the ground it was, which the editor's sill raises it back to)
    let mut wet_below: Vec<usize> = Vec::new();
    let banks = |near: &HashMap<usize, f32>, cut: &[f32], lip: &[usize]| {
        near.iter()
            .filter(|(_, d)| **d > inner)
            .map(|(&k, _)| if lip.contains(&k) { top.height[k] } else { cut[k] })
            .fold(f32::INFINITY, f32::min)
    };
    let near_edge = |q: [f32; 2]| !g.inside_by(q, half + EDGE_KEEP);
    let min_len = (STEP_MIN / SPACING).ceil() as usize;
    let mut steps = Vec::new();
    let mut spans = Vec::new();
    // (a step that doesn't meet the one below end to end keeps clear of its banks, which the editor cuts down to that water)
    let clear = ((width + 1.5) / SPACING).ceil() as usize;
    let mut top_of_last: Option<usize> = None;
    let mut b = n - 1;
    while b > 0 {
        if near_edge(along.p[b]) || top_of_last.is_some_and(|t| t != b && t - b < clear) {
            b -= 1;
            continue;
        }
        let lip: &[usize] = if top_of_last == Some(b) { &wet_below } else { &[] };
        // (the step [a, b] and its level, grown up the river while it holds)
        let mut best = None;
        let mut near = HashMap::new();
        add(&mut near, along.p[b], along.p[b]);
        let mut a = b;
        while a > 0 {
            a -= 1;
            if near_edge(along.p[a]) || low[a] - low[b] > STEP_FALL {
                break;
            }
            add(&mut near, along.p[a], along.p[a + 1]);
            let level = floor_dm(banks(&near, cut, lip));
            if gr[b] - level > STEP_SUNK {
                break;
            }
            if b - a >= min_len {
                best = Some((a, level));
            }
        }
        match best {
            Some((a, level)) => {
                let line: Vec<[f32; 2]> = (a..=b).map(|i| along.p[i]).collect();
                steps.push(Step { outline: band_outline(&line, half), level, bed: simplified(&line, 0.3), depth: STEP_DEPTH });
                spans.push((a, b));
                top_of_last = Some(a);
                let mut reach = HashMap::new();
                for i in a..b {
                    near_segment(g, &mut reach, along.p[i], along.p[i + 1], half + 4.0);
                }
                wet_below = reach.iter().filter(|(_, d)| **d < half).map(|(&k, _)| k).collect();
                for (&k, &d) in &reach {
                    cut[k] = cut[k].min(if d < half { level - STEP_DEPTH } else { level + (d - half) });
                }
                b = a;
            }
            None => b -= 1,
        }
    }
    (steps, spans)
}

/// Puts each sample within `reach` metres of the segment `p` to `q` in `near`, with its distance (the least, if it was there).
fn near_segment(g: &Grid, near: &mut HashMap<usize, f32>, p: [f32; 2], q: [f32; 2], reach: f32) {
    let lo = |v: f32| ((v - reach) / SPACING).floor().max(0.0) as usize;
    let (i0, j0) = (lo(p[0].min(q[0])), lo(p[1].min(q[1])));
    let i1 = (((p[0].max(q[0]) + reach) / SPACING).ceil() as usize).min(g.nx - 1);
    let j1 = (((p[1].max(q[1]) + reach) / SPACING).ceil() as usize).min(g.ny - 1);
    for j in j0..=j1 {
        for i in i0..=i1 {
            let d = segment_distance([i as f32 * SPACING, j as f32 * SPACING], p, q);
            if d <= reach {
                let e = near.entry(j * g.nx + i).or_insert(d);
                *e = e.min(d);
            }
        }
    }
}

/// How far `p` is from the segment `a` to `b` (m).
fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    dist2(p, [a[0] + dx * t, a[1] + dy * t])
}

/// The stretches of a river's points `along` outside its steps' `spans`, ending `width` and a metre short of each, none under
/// STEP_MIN long.
fn dry_of(along: &Along, spans: &[(usize, usize)], width: f32) -> Vec<Vec<[f32; 2]>> {
    let n = along.p.len();
    let keep = ((width + 1.0) / SPACING).ceil() as usize;
    let mut wet = vec![false; n];
    for &(a, b) in spans {
        for w in &mut wet[a.saturating_sub(keep)..(b + keep + 1).min(n)] {
            *w = true;
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if wet[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && !wet[i] {
            i += 1;
        }
        // (by its simplified line's length: n points span n - 1 gaps, and simplifying cuts corners)
        let line = simplified(&along.p[start..i], 0.3);
        if line.windows(2).map(|w| dist2(w[0], w[1])).sum::<f32>() >= STEP_MIN {
            out.push(line);
        }
    }
    out
}

/// Falls down a river: where the ground drops FALL_DROP within FALL_RUN, or white water drops FALL_WHITE, one each drop (its
/// steepest point), and between two steps whose levels differ by FALL_DROP or more.
fn falls_of(g: &Grid, top: &TopSurface, along: &Along, white: &[bool], steps: &[Step]) -> Vec<Fall> {
    let n = along.p.len();
    let run = (FALL_RUN / SPACING).round() as usize;
    let gr: Vec<f32> = along.p.iter().map(|&q| g.height_at(&top.height, q)).collect();
    let mut falls: Vec<Fall> = Vec::new();
    let mut i = 0;
    while i + run < n {
        let drop = gr[i] - gr[i + run];
        let w = g.sample(along.p[i + run / 2]).is_some_and(|k| white[k]);
        if drop >= FALL_DROP || w && drop >= FALL_WHITE {
            // (the steepest sample of the run)
            let at = (i..i + run).max_by(|&a, &b| (gr[a] - gr[a + 1]).total_cmp(&(gr[b] - gr[b + 1]))).unwrap_or(i);
            falls.push(Fall { at: round_pt(along.p[at]), drop: round2(drop) });
            i += run;
        } else {
            i += 1;
        }
    }
    for w in steps.windows(2) {
        // (lowest first: w[1] is the one above w[0], meeting it at w[0]'s high end)
        let drop = w[1].level - w[0].level;
        let at = w[0].bed[0];
        if drop >= FALL_DROP && !falls.iter().any(|f| dist2(f.at, at) < FALL_RUN) {
            falls.push(Fall { at: round_pt(at), drop: round2(drop) });
        }
    }
    falls
}

/// A closed outline `half` metres each side of `line` (two or more points).
fn band_outline(line: &[[f32; 2]], half: f32) -> Vec<[f32; 2]> {
    let core = simplified(line, 0.3);
    let n = core.len();
    let normal = |i: usize| {
        let (a, b) = (core[i.saturating_sub(1)], core[(i + 1).min(n - 1)]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-6);
        [-dy / l * half, dx / l * half]
    };
    let mut out: Vec<[f32; 2]> = (0..n).map(|i| round_pt([core[i][0] + normal(i)[0], core[i][1] + normal(i)[1]])).collect();
    out.extend((0..n).rev().map(|i| round_pt([core[i][0] - normal(i)[0], core[i][1] - normal(i)[1]])));
    cap(out, simplify)
}

// Trees and buildings.

fn tree_patches(g: &Grid, top: &TopSurface, tree: &[bool]) -> Vec<TreePatch> {
    let standing: Vec<bool> = (0..g.len()).map(|k| tree[k] && top.raw[k] - top.height[k] > STANDS).collect();
    // (lumps a few metres apart are one wood)
    let mut patch = close(g, &dilate(g, &standing, 1), 3);
    patch = remove_small(g, &patch, (PATCH_MIN / (SPACING * SPACING)) as usize);
    let (lbl, n) = label(g, &patch);
    let mut out = Vec::new();
    for (c, ks) in members(&lbl, n).into_iter().enumerate() {
        let inside: Vec<bool> = lbl.iter().map(|&l| l == c as u32 + 1).collect();
        let outline = outline_of(g, &inside, 1.0);
        if outline.len() < 3 {
            continue;
        }
        let density = ks.iter().filter(|&&k| standing[k]).count() as f32 / ks.len() as f32;
        out.push(TreePatch { outline, density: round2(density) });
    }
    out
}

fn buildings(g: &Grid, top: &TopSurface, roof: &[bool]) -> Vec<Building> {
    let standing: Vec<bool> = (0..g.len()).map(|k| roof[k] && top.raw[k] - top.height[k] > STANDS).collect();
    let mask = remove_small(g, &open(g, &standing, 1), (BUILDING_MIN / (SPACING * SPACING)) as usize);
    let (lbl, n) = label(g, &mask);
    let mut out = Vec::new();
    for ks in members(&lbl, n) {
        let pts = g.metres(&ks);
        let m = pts.len() as f32;
        let (cx, cy) = (pts.iter().map(|p| p[0]).sum::<f32>() / m, pts.iter().map(|p| p[1]).sum::<f32>() / m);
        // (its long side from the samples' spread: the principal axis)
        let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
        for p in &pts {
            let (dx, dy) = (p[0] - cx, p[1] - cy);
            sxx += dx * dx;
            syy += dy * dy;
            sxy += dx * dy;
        }
        let mut turn = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        if turn < 0.0 {
            turn += std::f32::consts::PI;
        }
        let (c, s) = (turn.cos(), turn.sin());
        let span = |f: &dyn Fn(&[f32; 2]) -> f32| {
            let v: Vec<f32> = pts.iter().map(f).collect();
            v.iter().copied().fold(f32::NEG_INFINITY, f32::max) - v.iter().copied().fold(f32::INFINITY, f32::min) + SPACING
        };
        let long = span(&|p| (p[0] - cx) * c + (p[1] - cy) * s);
        let across = span(&|p| -(p[0] - cx) * s + (p[1] - cy) * c);
        let height = ks.iter().map(|&k| top.raw[k] - top.height[k]).fold(0.0, f32::max);
        out.push(Building {
            at: round_pt([cx, cy]),
            size: [round2(long), round2(across)],
            height: round2(height),
            turn: (turn * 1000.0).round() / 1000.0,
        });
    }
    out
}

// The grid, masks and their shapes.

struct Grid {
    nx: usize,
    ny: usize,
}

impl Grid {
    fn len(&self) -> usize {
        self.nx * self.ny
    }
    fn xy(&self, k: usize) -> (usize, usize) {
        (k % self.nx, k / self.nx)
    }
    fn metres(&self, ks: &[usize]) -> Vec<[f32; 2]> {
        ks.iter().map(|&k| self.xy(k)).map(|(i, j)| [i as f32 * SPACING, j as f32 * SPACING]).collect()
    }
    /// The 8 samples round `k` that are in the grid.
    fn around(&self, k: usize) -> impl Iterator<Item = usize> + '_ {
        let (i, j) = self.xy(k);
        NB8.iter().filter_map(move |&(di, dj)| {
            let (a, b) = (i as isize + di, j as isize + dj);
            (a >= 0 && b >= 0 && (a as usize) < self.nx && (b as usize) < self.ny).then(|| b as usize * self.nx + a as usize)
        })
    }
    fn size(&self) -> [f32; 2] {
        [(self.nx - 1) as f32 * SPACING, (self.ny - 1) as f32 * SPACING]
    }
    /// Whether `p` is at least `by` metres in from the area's edge.
    fn inside_by(&self, p: [f32; 2], by: f32) -> bool {
        let s = self.size();
        p[0] >= by && p[1] >= by && p[0] <= s[0] - by && p[1] <= s[1] - by
    }
    fn sample(&self, p: [f32; 2]) -> Option<usize> {
        let (i, j) = ((p[0] / SPACING).round(), (p[1] / SPACING).round());
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny).then(|| j as usize * self.nx + i as usize)
    }
    /// `h` at `p`, between its four samples (as the editor's groundAt).
    fn height_at(&self, h: &[f32], p: [f32; 2]) -> f32 {
        let fx = (p[0] / SPACING).clamp(0.0, (self.nx - 1) as f32);
        let fy = (p[1] / SPACING).clamp(0.0, (self.ny - 1) as f32);
        let (i, j) = ((fx as usize).min(self.nx - 2), (fy as usize).min(self.ny - 2));
        let (tx, ty) = (fx - i as f32, fy - j as f32);
        let at = |a: usize, b: usize| h[b * self.nx + a];
        let s = at(i, j) * (1.0 - tx) + at(i + 1, j) * tx;
        let n = at(i, j + 1) * (1.0 - tx) + at(i + 1, j + 1) * tx;
        s * (1.0 - ty) + n * ty
    }
}

const NB8: [(isize, isize); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

fn slope_deg(g: &Grid, h: &[f32]) -> Vec<f32> {
    (0..g.len())
        .map(|k| {
            let (i, j) = g.xy(k);
            let (a, b) = (i.saturating_sub(1), (i + 1).min(g.nx - 1));
            let (c, d) = (j.saturating_sub(1), (j + 1).min(g.ny - 1));
            let dx = (h[j * g.nx + b] - h[j * g.nx + a]) / ((b - a).max(1) as f32 * SPACING);
            let dy = (h[d * g.nx + i] - h[c * g.nx + i]) / ((d - c).max(1) as f32 * SPACING);
            dx.hypot(dy).atan().to_degrees()
        })
        .collect()
}

/// The luminance's standard deviation over the 3 by 3 samples round each (0 to 1): a road's colour is even, rock's isn't.
fn lum_deviation(g: &Grid, colour: &[[u8; 3]]) -> Vec<f32> {
    let lum: Vec<f32> = colour.iter().map(|c| (f32::from(c[0]) + f32::from(c[1]) + f32::from(c[2])) / 765.0).collect();
    (0..g.len())
        .map(|k| {
            let v: Vec<f32> = std::iter::once(k).chain(g.around(k)).map(|q| lum[q]).collect();
            let m = v.iter().sum::<f32>() / v.len() as f32;
            (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
        })
        .collect()
}

fn dilate(g: &Grid, m: &[bool], times: usize) -> Vec<bool> {
    let mut m = m.to_vec();
    for _ in 0..times {
        m = (0..g.len()).map(|k| m[k] || g.around(k).any(|q| m[q])).collect();
    }
    m
}

fn erode(g: &Grid, m: &[bool], times: usize) -> Vec<bool> {
    let mut m = m.to_vec();
    for _ in 0..times {
        m = (0..g.len()).map(|k| m[k] && g.around(k).all(|q| m[q])).collect();
    }
    m
}

fn close(g: &Grid, m: &[bool], times: usize) -> Vec<bool> {
    erode(g, &dilate(g, m, times), times)
}

fn open(g: &Grid, m: &[bool], times: usize) -> Vec<bool> {
    dilate(g, &erode(g, m, times), times)
}

/// The 8-connected pieces of `m`, numbered from 1 (0: outside), and how many.
fn label(g: &Grid, m: &[bool]) -> (Vec<u32>, usize) {
    let mut lbl = vec![0u32; g.len()];
    let mut n = 0;
    for s in 0..g.len() {
        if !m[s] || lbl[s] != 0 {
            continue;
        }
        n += 1;
        lbl[s] = n as u32;
        let mut stack = vec![s];
        while let Some(k) = stack.pop() {
            for q in g.around(k) {
                if m[q] && lbl[q] == 0 {
                    lbl[q] = n as u32;
                    stack.push(q);
                }
            }
        }
    }
    (lbl, n)
}

/// Each label's samples, in sample order.
fn members(lbl: &[u32], n: usize) -> Vec<Vec<usize>> {
    let mut out = vec![Vec::new(); n];
    for (k, &l) in lbl.iter().enumerate() {
        if l > 0 {
            out[l as usize - 1].push(k);
        }
    }
    out
}

fn remove_small(g: &Grid, m: &[bool], least: usize) -> Vec<bool> {
    let (lbl, n) = label(g, m);
    let keep: Vec<bool> = members(&lbl, n).iter().map(|ks| ks.len() >= least).collect();
    lbl.iter().map(|&l| l > 0 && keep[l as usize - 1]).collect()
}

/// Each sample's distance (in samples) to the nearest sample outside `m`: 0 outside (Felzenszwalb and Huttenlocher's exact
/// transform, a row pass then a column pass).
fn edt(g: &Grid, m: &[bool]) -> Vec<f32> {
    const FAR: f32 = 1e12;
    let mut d: Vec<f32> = m.iter().map(|&v| if v { FAR } else { 0.0 }).collect();
    let pass = |f: &[f32]| -> Vec<f32> {
        let n = f.len();
        let (mut v, mut z) = (vec![0usize; n], vec![0f32; n + 1]);
        let mut k = 0;
        z[0] = f32::NEG_INFINITY;
        z[1] = f32::INFINITY;
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32));
                if s <= z[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                if s <= z[k] {
                    // (k is 0: the first parabola never goes)
                    v[0] = q;
                    z[1] = f32::INFINITY;
                    break;
                }
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
        k = 0;
        (0..n)
            .map(|q| {
                while z[k + 1] < q as f32 {
                    k += 1;
                }
                let p = v[k];
                (q as f32 - p as f32).powi(2) + f[p]
            })
            .collect()
    };
    for j in 0..g.ny {
        let row = pass(&d[j * g.nx..(j + 1) * g.nx]);
        d[j * g.nx..(j + 1) * g.nx].copy_from_slice(&row);
    }
    for i in 0..g.nx {
        let col: Vec<f32> = (0..g.ny).map(|j| d[j * g.nx + i]).collect();
        for (j, v) in pass(&col).into_iter().enumerate() {
            d[j * g.nx + i] = v;
        }
    }
    d.into_iter().map(f32::sqrt).collect()
}

/// `m` thinned to lines a sample wide (Zhang and Suen's thinning).
fn thin(g: &Grid, m: &[bool]) -> Vec<bool> {
    let mut m = m.to_vec();
    // (P2..P9 clockwise from north, as the paper numbers them)
    let ring = [(0isize, 1isize), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1)];
    loop {
        let mut changed = false;
        for pass in 0..2 {
            let mut gone = Vec::new();
            for k in 0..g.len() {
                if !m[k] {
                    continue;
                }
                let (i, j) = g.xy(k);
                if i == 0 || j == 0 || i == g.nx - 1 || j == g.ny - 1 {
                    continue;
                }
                let p: Vec<bool> = ring.iter().map(|&(di, dj)| m[(j as isize + dj) as usize * g.nx + (i as isize + di) as usize]).collect();
                let b = p.iter().filter(|&&v| v).count();
                let a = (0..8).filter(|&q| !p[q] && p[(q + 1) % 8]).count();
                let (n, e, s, w) = (p[0], p[2], p[4], p[6]);
                let ok = if pass == 0 { !(n && e && s) && !(e && s && w) } else { !(n && e && w) && !(n && s && w) };
                if (2..=6).contains(&b) && a == 1 && ok {
                    gone.push(k);
                }
            }
            changed |= !gone.is_empty();
            for k in gone {
                m[k] = false;
            }
        }
        if !changed {
            return m;
        }
    }
}

/// Joins the skeleton's loose ends to the nearest line ahead of them within `gap` metres (a shadow across a road, a junction
/// whose branch stopped short), when the ground between rises no steeper than `steepest` degrees: a straight line of samples.
fn join_gaps(g: &Grid, sk: &mut [bool], h: &[f32], gap: f32, steepest: f32) {
    let reach = (gap / SPACING).ceil() as isize;
    let ends: Vec<usize> = (0..g.len()).filter(|&k| sk[k] && g.around(k).filter(|&q| sk[q]).count() == 1).collect();
    for e in ends {
        if !(sk[e] && g.around(e).filter(|&q| sk[q]).count() == 1) {
            continue;
        }
        // (its line's direction: from 5 samples back along it to the end; and those near along it, which it may not join)
        let near = walk_back(g, sk, e, reach as usize * 2);
        let Some(&back) = near.get(5.min(near.len() - 1)) else { continue };
        if back == e {
            continue;
        }
        let (ei, ej) = g.xy(e);
        let (bi, bj) = g.xy(back);
        let (dx, dy) = (ei as f32 - bi as f32, ej as f32 - bj as f32);
        let dl = dx.hypot(dy);
        let mut best: Option<(f32, usize)> = None;
        for dj in -reach..=reach {
            for di in -reach..=reach {
                let (i, j) = (ei as isize + di, ej as isize + dj);
                if i < 0 || j < 0 || i >= g.nx as isize || j >= g.ny as isize {
                    continue;
                }
                let q = j as usize * g.nx + i as usize;
                let len = (di as f32).hypot(dj as f32);
                if !sk[q] || len < 1.5 || len > reach as f32 || near.contains(&q) {
                    continue;
                }
                let cos = (di as f32 * dx + dj as f32 * dy) / (len * dl);
                if cos < 0.6 {
                    continue;
                }
                let rise = (h[q] - h[e]).abs() / (len * SPACING);
                if rise.atan().to_degrees() > steepest {
                    continue;
                }
                let cost = len * (2.0 - cos);
                if best.is_none_or(|(c, _)| cost < c) {
                    best = Some((cost, q));
                }
            }
        }
        if let Some((_, q)) = best {
            let (qi, qj) = g.xy(q);
            let steps = (qi as isize - ei as isize).abs().max((qj as isize - ej as isize).abs());
            for s in 1..steps {
                let t = s as f32 / steps as f32;
                let i = (ei as f32 + (qi as f32 - ei as f32) * t).round() as usize;
                let j = (ej as f32 + (qj as f32 - ej as f32) * t).round() as usize;
                sk[j * g.nx + i] = true;
            }
        }
    }
}

/// The skeleton's samples within `most` steps of `e` along it (breadth first), `e` first.
fn walk_back(g: &Grid, sk: &[bool], e: usize, most: usize) -> Vec<usize> {
    let mut seen = vec![e];
    let mut q = VecDeque::from([(e, 0)]);
    while let Some((k, d)) = q.pop_front() {
        if d == most {
            continue;
        }
        for n in g.around(k) {
            if sk[n] && !seen.contains(&n) {
                seen.push(n);
                q.push_back((n, d + 1));
            }
        }
    }
    seen
}

/// Centre lines of a skeleton as through lines and their branches: per piece its longest path, then the longest of what is left,
/// and so on, each branch starting on the line it leaves (so the roads drawn meet), none shorter than `least` samples.
fn branched_paths(g: &Grid, sk: &[bool], least: usize) -> Vec<Vec<usize>> {
    let mut left = sk.to_vec();
    let mut used = vec![false; g.len()];
    let mut out = Vec::new();
    loop {
        let (lbl, n) = label(g, &left);
        let mut pieces = members(&lbl, n);
        pieces.sort_by_key(|p| std::cmp::Reverse(p.len()));
        let mut took = false;
        for piece in pieces {
            if piece.len() < least {
                for k in piece {
                    left[k] = false;
                }
                continue;
            }
            let mut path = longest_path(g, &left, piece[0]);
            // (where it leaves a line already taken, it starts on that line)
            let touch = |k: usize| g.around(k).find(|&q| used[q]);
            if let Some(q) = touch(path[0]) {
                path.insert(0, q);
            }
            if let Some(q) = touch(path[path.len() - 1]) {
                path.push(q);
            }
            for &k in &path {
                left[k] = false;
            }
            if path.len() < least {
                continue;
            }
            for &k in &path {
                used[k] = true;
            }
            out.push(path);
            took = true;
            // (labels change once a path is taken out: label again)
            break;
        }
        if !took {
            return out;
        }
    }
}

/// The longest path through `m`'s piece holding `start`: the farthest sample from it, then the farthest from that.
fn longest_path(g: &Grid, m: &[bool], start: usize) -> Vec<usize> {
    let far = |s: usize| -> (usize, HashMap<usize, usize>) {
        let mut parent = HashMap::from([(s, usize::MAX)]);
        let mut q = VecDeque::from([s]);
        let mut last = s;
        while let Some(k) = q.pop_front() {
            last = k;
            for n in g.around(k) {
                if m[n] && !parent.contains_key(&n) {
                    parent.insert(n, k);
                    q.push_back(n);
                }
            }
        }
        (last, parent)
    };
    let (a, _) = far(start);
    let (b, parent) = far(a);
    let mut path = vec![b];
    while let Some(&p) = parent.get(path.last().unwrap_or(&a)) {
        if p == usize::MAX {
            break;
        }
        path.push(p);
    }
    path
}

/// The outline of the piece `inside` (one 8-connected piece), traced round its border (Moore's neighbour tracing), simplified to
/// within `eps` metres and to at most POINTS_MAX points.
fn outline_of(g: &Grid, inside: &[bool], eps: f32) -> Vec<[f32; 2]> {
    let Some(start) = (0..g.len()).find(|&k| inside[k]) else { return Vec::new() };
    let at = |i: isize, j: isize| i >= 0 && j >= 0 && (i as usize) < g.nx && (j as usize) < g.ny && inside[j as usize * g.nx + i as usize];
    // (the start is the piece's first sample in row order: the one west of it is outside)
    let (si, sj) = g.xy(start);
    let (mut ci, mut cj) = (si as isize, sj as isize);
    let mut from = 4; // (NB8 index of the outside neighbour we came from: west)
    let mut out = vec![[ci as f32 * SPACING, cj as f32 * SPACING]];
    for _ in 0..g.len() * 4 {
        let mut moved = false;
        for t in 1..=8 {
            let d = (from + t) % 8;
            let (ni, nj) = (ci + NB8[d].0, cj + NB8[d].1);
            if at(ni, nj) {
                // (the next sweep starts from the sample it came from, seen from the new one)
                from = (d + 4) % 8;
                ci = ni;
                cj = nj;
                moved = true;
                break;
            }
        }
        if !moved || (ci as usize, cj as usize) == (si, sj) {
            break;
        }
        out.push([ci as f32 * SPACING, cj as f32 * SPACING]);
    }
    if out.len() < 3 {
        return Vec::new();
    }
    cap(simplify(&out, eps), simplify)
}

/// `line` simplified to within `eps` metres, to at most POINTS_MAX points, rounded to the centimetre.
fn simplified(line: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    cap(simplify(line, eps), simplify).into_iter().map(round_pt).collect()
}

/// `p` simplified again with a doubling tolerance until it has at most POINTS_MAX points.
fn cap(mut p: Vec<[f32; 2]>, again: impl Fn(&[[f32; 2]], f32) -> Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let mut eps = 0.5;
    while p.len() > POINTS_MAX {
        p = again(&p, eps);
        eps *= 2.0;
    }
    p
}

/// Ramer, Douglas and Peucker's simplification of a line to within `eps` metres.
fn simplify(p: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let (a, b) = (p[0], p[p.len() - 1]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    let off = |q: [f32; 2]| if len > 0.0 { (dx * (q[1] - a[1]) - dy * (q[0] - a[0])).abs() / len } else { dist2(q, a) };
    let (i, d) = (1..p.len() - 1).map(|i| (i, off(p[i]))).fold((0, -1.0), |m, v| if v.1 > m.1 { v } else { m });
    if d > eps {
        let mut l = simplify(&p[..=i], eps);
        l.pop();
        l.extend(simplify(&p[i..], eps));
        l
    } else {
        vec![a, b]
    }
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn round_pt(p: [f32; 2]) -> [f32; 2] {
    [round2(p[0]), round2(p[1])]
}

/// To the 10 cm below, as the editor's default level (drawtool.js lowestGround).
fn floor_dm(v: f32) -> f32 {
    (v * 10.0).floor() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid `nx` by `ny` of ground `h(x, y)` (metres), every sample in group 0 but those `group(x, y)` puts in another.
    fn surface(nx: usize, ny: usize, h: impl Fn(f32, f32) -> f32, group: impl Fn(f32, f32) -> u8) -> (TopSurface, Groups) {
        let xy = |k: usize| ((k % nx) as f32 * SPACING, (k / nx) as f32 * SPACING);
        let height: Vec<f32> = (0..nx * ny).map(|k| h(xy(k).0, xy(k).1)).collect();
        let of_sample: Vec<u8> = (0..nx * ny).map(|k| group(xy(k).0, xy(k).1)).collect();
        let top = TopSurface { nx, ny, raw: height.clone(), height, colour: vec![[110, 108, 104]; nx * ny], hit: vec![true; nx * ny] };
        let groups = Groups { k: 2, of_sample, groups: Vec::new() };
        (top, groups)
    }

    fn roles(r: &[(u8, Role)]) -> GroupRoles {
        let mut v = vec![Role::Other; 3];
        for &(id, role) in r {
            v[usize::from(id)] = role;
        }
        GroupRoles(v)
    }

    /// The samples within half of `width` of `bed`.
    fn wet(g: &Grid, bed: &[[f32; 2]], width: f32) -> Vec<bool> {
        let line = resample(bed, 0.1).p;
        (0..g.len())
            .map(|k| {
                let (i, j) = g.xy(k);
                let p = [i as f32 * SPACING, j as f32 * SPACING];
                line.iter().any(|&q| dist2(p, q) < width / 2.0)
            })
            .collect()
    }

    /// Whether a river's steps spill, as the editor tests each (streams.js streamBodies): a sample within half the width of its
    /// bed is wet; a neighbour of one, outside it, whose ground is under its level lets it out, unless that neighbour is the
    /// water of the step below, which it steps down into at its mouth.
    fn spilling(g: &Grid, h: &[f32], r: &River) -> Vec<f32> {
        let mut below: Option<Vec<bool>> = None;
        let mut out = Vec::new();
        for s in &r.steps {
            let w = wet(g, &s.bed, r.width);
            if (0..g.len()).any(|k| w[k] && g.around(k).any(|q| !w[q] && h[q] < s.level && !below.as_ref().is_some_and(|b| b[q]))) {
                out.push(s.level);
            }
            below = Some(w);
        }
        out
    }

    #[test]
    fn a_road_broken_by_a_shadow_joins_into_one() {
        // (a road 2.5 m wide along y = 20 m, from x = 4 to 56 m, missing from 28 to 32 m)
        let (top, groups) = surface(
            97,
            65,
            |_, _| 3.0,
            |x, y| u8::from((18.75..=21.25).contains(&y) && (4.0..56.0).contains(&x) && !(28.0..32.0).contains(&x)),
        );
        let f = features(&top, &groups, &roles(&[(0, Role::Grass), (1, Role::Road)]));
        assert_eq!(f.roads.len(), 1, "{:?}", f.roads);
        let r = &f.roads[0];
        let xs: Vec<f32> = r.points.iter().map(|p| p[0]).collect();
        let (lo, hi) = (xs.iter().copied().fold(f32::INFINITY, f32::min), xs.iter().copied().fold(0.0, f32::max));
        assert!(lo < 8.0 && hi > 52.0, "the whole road: {:?}", r.points);
        assert!(r.points.iter().all(|p| (p[1] - 20.0).abs() < 1.0), "along its middle: {:?}", r.points);
        assert!((2.5..=4.0).contains(&r.width), "{}", r.width);
    }

    #[test]
    fn a_branch_starts_on_the_road_it_leaves() {
        // (a road along y = 20 m and a branch north from x = 30 m, stopping 3 m short of it)
        let (top, groups) = surface(
            97,
            81,
            |_, _| 3.0,
            |x, y| {
                u8::from(
                    (18.75..=21.25).contains(&y) && (4.0..56.0).contains(&x) || (28.75..=31.25).contains(&x) && (24.5..46.0).contains(&y),
                )
            },
        );
        let f = features(&top, &groups, &roles(&[(1, Role::Road)]));
        assert_eq!(f.roads.len(), 2, "{:?}", f.roads);
        let branch = &f.roads[1];
        let end = branch.points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        assert!(end < 21.0, "the branch reaches the road: {:?}", branch.points);
    }

    #[test]
    fn a_sloped_channel_gives_steps_that_hold_their_water() {
        // (ground falling 1 m in 10 m eastward, a V valley along y = 20 m, water 2.5 m wide in its bottom)
        let (top, groups) = surface(129, 65, |x, y| 12.0 - x * 0.1 + 0.3 * (y - 20.0).abs(), |_, y| u8::from((y - 20.0).abs() <= 1.25));
        let g = Grid { nx: top.nx, ny: top.ny };
        let f = features(&top, &groups, &roles(&[(0, Role::Grass), (1, Role::Water)]));
        assert!(f.lakes.is_empty(), "{:?}", f.lakes);
        assert_eq!(f.rivers.len(), 1);
        let r = &f.rivers[0];
        assert!(r.bed[0][0] < r.bed[r.bed.len() - 1][0], "from its high end down: {:?}", r.bed);
        assert!(r.steps.len() >= 5, "{} steps", r.steps.len());
        for w in r.steps.windows(2) {
            assert!(w[0].level < w[1].level, "lowest first");
        }
        assert!(r.steps.iter().all(|s| s.bed.len() >= 2 && s.bed.len() <= POINTS_MAX));
        assert_eq!(spilling(&g, &top.height, r), Vec::<f32>::new(), "{:?}", r.steps);
    }

    #[test]
    fn a_hillside_channel_with_a_low_bank_runs_dry_there() {
        // (the valley's south bank is cut away from x = 30 to 45 m: ground there falls south, lower than the water)
        let h = |x: f32, y: f32| {
            let v = 12.0 - x * 0.1 + 0.3 * (y - 20.0).abs();
            if (30.0..45.0).contains(&x) && y < 20.0 { 12.0 - x * 0.1 - 1.0 * (20.0 - y) } else { v }
        };
        let (top, groups) = surface(129, 65, h, |_, y| u8::from((y - 20.0).abs() <= 1.25));
        let g = Grid { nx: top.nx, ny: top.ny };
        let f = features(&top, &groups, &roles(&[(1, Role::Water)]));
        let r = &f.rivers[0];
        assert_eq!(spilling(&g, &top.height, r), Vec::<f32>::new(), "{:?}", r.steps);
        assert!(r.steps.iter().all(|s| s.bed.iter().all(|p| !(32.0..43.0).contains(&p[0]))), "dry by the low bank");
    }

    #[test]
    fn a_river_ending_by_a_lake_keeps_its_water_off_the_lake_s_cut_banks() {
        // (the sloped channel's valley ending over a pond 14 m across at 5 m, steep-shored, its edge 2 m past where the channel's
        // water stops: steeper than the editor cuts a lake's banks, so the channel's last banks go down with them)
        let r = |x: f32, y: f32| (x - 66.0).hypot(y - 20.0);
        let h = |x: f32, y: f32| (14.0 - x * 0.1 + 0.3 * (y - 20.0).abs()).min(5.0 + (r(x, y) - 7.0).max(0.0) * 2.0);
        let (top, groups) = surface(129, 65, h, |x, y| u8::from((y - 20.0).abs() <= 1.25 && x < 57.0 || r(x, y) < 7.0));
        let g = Grid { nx: top.nx, ny: top.ny };
        let f = features(&top, &groups, &roles(&[(0, Role::Grass), (1, Role::Water)]));
        assert_eq!(f.lakes.len(), 1, "{:?}", f.lakes);
        assert_eq!(f.rivers.len(), 1, "{:?}", f.rivers);
        let banks = lake_banks(&g, &top.height, &f.lakes);
        assert_eq!(spilling(&g, &banks, &f.rivers[0]), Vec::<f32>::new(), "{:?}", f.rivers[0].steps);
        assert!(!f.rivers[0].steps.is_empty());
    }

    #[test]
    fn a_level_pond_gives_one_lake() {
        // (a pond 6 m across at 5 m, the ground rising from its shore)
        let (top, groups) = surface(
            65,
            65,
            |x, y| 5.0 + ((x - 20.0).hypot(y - 20.0) - 6.0).max(0.0) * 0.2,
            |x, y| u8::from((x - 20.0).hypot(y - 20.0) < 6.0),
        );
        let f = features(&top, &groups, &roles(&[(0, Role::Grass), (1, Role::Water)]));
        assert_eq!(f.lakes.len(), 1, "{:?}", f.lakes);
        assert!(f.rivers.is_empty(), "{:?}", f.rivers);
        let l = &f.lakes[0];
        assert!((l.level - 5.0).abs() < 0.11, "{}", l.level);
        assert!(l.outline.len() >= 6 && l.outline.len() <= POINTS_MAX);
        assert!(l.outline.iter().all(|p| ((p[0] - 20.0).hypot(p[1] - 20.0) - 6.0).abs() < 1.5), "round its shore: {:?}", l.outline);
    }

    #[test]
    fn a_pond_with_a_low_notch_in_its_rim_gets_the_rim_s_level() {
        // (a pond 6 m across at 5 m, its shore rising, but a notch at 4.6 m cut through it to the east)
        let ground = |x: f32, y: f32| {
            let r = (x - 20.0).hypot(y - 20.0);
            if (6.0..9.0).contains(&r) && x > 20.0 && (y - 20.0).abs() < 1.5 { 4.6 } else { 5.0 + (r - 6.0).max(0.0) * 0.2 }
        };
        let (top, groups) = surface(65, 65, ground, |x, y| u8::from((x - 20.0).hypot(y - 20.0) < 6.0));
        let f = features(&top, &groups, &roles(&[(0, Role::Grass), (1, Role::Water)]));
        assert_eq!(f.lakes.len(), 1, "{:?}", f.lakes);
        let l = &f.lakes[0];
        assert!(l.level <= 4.6, "{}", l.level);
        assert!(rim_of(&Grid { nx: 65, ny: 65 }, &top.height, &l.outline) >= l.level, "it spills");
        assert!(l.below > 0.3, "{}", l.below);
    }

    #[test]
    fn trees_become_patches_and_roofs_buildings() {
        // (a wood of lumps 2 m tall every 2.5 m in a 15 m square, and a roof 8 by 4 m turned 30 degrees, 3 m tall)
        let (c, s) = (30f32.to_radians().cos(), 30f32.to_radians().sin());
        let roof = |x: f32, y: f32| {
            let (dx, dy) = (x - 45.0, y - 20.0);
            (dx * c + dy * s).abs() < 4.0 && (-dx * s + dy * c).abs() < 2.0
        };
        let lump = |x: f32, y: f32| (5.0..20.0).contains(&x) && (5.0..20.0).contains(&y) && (x % 2.5 < 1.3) && (y % 2.5 < 1.3);
        let (mut top, groups) = surface(
            97,
            65,
            |_, _| 2.0,
            |x, y| {
                if roof(x, y) {
                    2
                } else if lump(x, y) {
                    1
                } else {
                    0
                }
            },
        );
        for k in 0..top.raw.len() {
            top.raw[k] += match groups.of_sample[k] {
                1 => 2.0,
                2 => 3.0,
                _ => 0.0,
            };
        }
        let f = features(&top, &groups, &roles(&[(0, Role::Grass), (1, Role::Tree), (2, Role::Roof)]));
        assert_eq!(f.trees.len(), 1, "{:?}", f.trees);
        assert!((0.2..0.6).contains(&f.trees[0].density), "{}", f.trees[0].density);
        assert_eq!(f.buildings.len(), 1, "{:?}", f.buildings);
        let b = &f.buildings[0];
        assert!(dist2(b.at, [45.0, 20.0]) < 0.5 && (b.turn - 30f32.to_radians()).abs() < 0.1, "{b:?}");
        assert!((7.0..=9.5).contains(&b.size[0]) && (3.0..=5.5).contains(&b.size[1]) && (b.height - 3.0).abs() < 0.01, "{b:?}");
    }

    /// A model's features as the import finds them, its groups' roles changed by `GLB_ROLES` (`7=white_water,3=tree`), as the
    /// dialog lets the builder: `GLB_MODEL=FILE.glb GLB_FEATURES_OUT=FILE cargo test --release glb_features::tests::model -- --ignored`.
    #[test]
    #[ignore = "needs a model"]
    fn model() {
        let bytes = std::fs::read(std::env::var("GLB_MODEL").expect("GLB_MODEL")).unwrap();
        let tiles = std::env::var("GLB_TILES").map_or(16, |t| t.parse().unwrap());
        let mut im =
            super::super::glb::import_bytes(&bytes, super::super::glb::Options { tiles, exaggerate: 1.0, smooth: Default::default() })
                .unwrap();
        for pair in std::env::var("GLB_ROLES").unwrap_or_default().split(',').filter(|p| !p.is_empty()) {
            let (id, role) = pair.split_once('=').unwrap();
            im.roles.0[id.parse::<usize>().unwrap()] = Role::of_name(role).unwrap();
        }
        for g in &im.groups.groups {
            eprintln!("group {} {:?} {:.3} steep {} {}", g.id, g.srgb, g.share, g.steep, im.roles.of(g.id).name());
        }
        let t = std::time::Instant::now();
        let f = features(&im.scan.top, &im.groups, &im.roles);
        let steps: usize = f.rivers.iter().map(|r| r.steps.len()).sum();
        eprintln!(
            "{} ms: {} roads, {} lakes, {} rivers ({} steps, {} falls), {} tree patches, {} buildings",
            t.elapsed().as_millis(),
            f.roads.len(),
            f.lakes.len(),
            f.rivers.len(),
            steps,
            f.rivers.iter().map(|r| r.falls.len()).sum::<usize>(),
            f.trees.len(),
            f.buildings.len()
        );
        // (steps the editor would refuse, the lakes drawn first)
        let g = Grid { nx: im.scan.top.nx, ny: im.scan.top.ny };
        let banks = lake_banks(&g, &im.scan.top.height, &f.lakes);
        for (i, r) in f.rivers.iter().enumerate() {
            let s = spilling(&g, &banks, r);
            if !s.is_empty() {
                eprintln!("river {} spills at {s:?}", i + 1);
            }
        }
        if let Ok(out) = std::env::var("GLB_FEATURES_OUT") {
            std::fs::write(&out, serde_json::to_string_pretty(&f).unwrap()).unwrap();
            // (each sample's group, south row first, for a picture of the groups)
            std::fs::write(format!("{out}.groups.u8"), &im.groups.of_sample).unwrap();
            if std::env::var("GLB_DEBUG").is_ok() {
                let g = Grid { nx: im.scan.top.nx, ny: im.scan.top.ny };
                let top = &im.scan.top;
                let f32s = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
                std::fs::write(format!("{out}.slope.f32"), f32s(&slope_deg(&g, &top.height))).unwrap();
                std::fs::write(format!("{out}.even.f32"), f32s(&lum_deviation(&g, &top.colour))).unwrap();
                let bump: Vec<f32> = top.raw.iter().zip(&top.height).map(|(r, h)| r - h).collect();
                std::fs::write(format!("{out}.bump.f32"), f32s(&bump)).unwrap();
            }
        }
    }
}
