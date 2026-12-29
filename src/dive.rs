// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The walkmesh floor under water to dive in (Export's **Deep water: Diving**), for a module whose scripts draw a swimmer anywhere
//! between the surface and the bed by lifting their body from the walkmesh. Such a script needs a floor with no holes, whatever
//! the drawn bed does: it starts at swim depth ([`SWIM_DEPTH`]) where a creature swims off from the shore, and goes evenly down to
//! the depth of the water's bed [`RAMP`] metres out. It is worked out a sample at a time over the whole grid, so tiles meet.
//!
//! The shore is where Swim depth would have a creature wade in from dry ground, up to where it swims
//! ([`crate::export_settings::DeepWater::Swim`]): those shallows stay as Swim depth has them. The rest of the water is open
//! ([`Floor::open`]). Its floor doesn't follow the bed, not over a shoal or a rock under the water either.

use crate::heightmap::{SWIM_DEPTH, SWIM_SLACK, swim_z};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// How far (m) from the shore the floor reaches its full depth.
pub const RAMP: f32 = 24.0;
/// How far (m) below swim depth it goes at least, in water hardly deeper than that.
const LEAST: f32 = 0.5;
/// The steepest the floor falls (m a metre), under the walkmesh's limit (1.2) with room for its triangles: water over 17 m deep has a
/// longer ramp, and a step between two levels a longer slope.
const STEEPEST: f32 = 1.0;
/// The part of a water's bed that is no deeper than its full depth.
const DEEP_PART: f32 = 0.95;

/// The ground and water a floor is worked out for: grids of samples, `width` a row.
pub struct Ground<'a> {
    pub width: usize,
    /// Metres between samples.
    pub spacing: f32,
    pub bed: &'a [f32],
    /// Each sample's water level (NaN: dry).
    pub water: &'a [f32],
    /// As [`crate::export_settings::Settings::wade_to`].
    pub wade_to: Option<f32>,
    /// As [`crate::export_settings::Settings::deep_from`].
    pub deep_from: Option<f32>,
}

/// A diving floor.
pub struct Floor {
    /// Each sample's walk height.
    pub z: Vec<f32>,
    /// Whether each sample is open water, its height the diving floor's; else it is as at swim depth.
    pub open: Vec<bool>,
    /// The bodies of water no creature can walk into, all at full depth: a sample in each and its area (samples).
    pub shoreless: Vec<(usize, usize)>,
}

/// How much farther out from the shore at `d` metres the floor lies on its way from swim depth (0) to its full depth (1).
fn ease(d: f32, ramp: f32) -> f32 {
    let k = (d / ramp).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

impl Ground<'_> {
    fn wet(&self, k: usize) -> bool {
        !self.water[k].is_nan()
    }

    /// The walk height at swim depth.
    fn swim(&self, k: usize) -> f32 {
        if self.wet(k) { swim_z(self.bed[k], self.water[k], self.wade_to) } else { self.bed[k] }
    }

    /// Whether a creature swims at sample `k` at swim depth: its walkmesh takes the deep-water row there (generator/tile.rs).
    fn swum(&self, k: usize) -> bool {
        let under = self.water[k] - self.swim(k);
        under >= SWIM_DEPTH - SWIM_SLACK - 1e-3
            && self.deep_from.is_none_or(|from| {
                self.water[k] - self.bed[k] >= from - 1e-4 && (self.wade_to.is_none() || under <= SWIM_DEPTH + SWIM_SLACK + 1e-3)
            })
    }

    /// The samples beside `k`: the four along the grid, then the four across.
    fn beside(&self, k: usize) -> impl Iterator<Item = usize> + use<> {
        const BY: [(isize, isize); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];
        let (w, h) = (self.width as isize, (self.bed.len() / self.width) as isize);
        let (i, j) = (k as isize % w, k as isize / w);
        BY.into_iter()
            .map(move |(di, dj)| (i + di, j + dj))
            .filter(move |&(i, j)| (0..w).contains(&i) && (0..h).contains(&j))
            .map(move |(i, j)| (j * w + i) as usize)
    }

    /// The samples beside `k` along the grid.
    fn along(&self, k: usize) -> impl Iterator<Item = usize> + use<> {
        let (w, i) = (self.width, k % self.width);
        self.beside(k).filter(move |n| n % w == i || n / w == k / w)
    }

    fn apart(&self, a: usize, b: usize) -> f32 {
        let w = self.width;
        ((a % w).abs_diff(b % w) as f32).hypot((a / w).abs_diff(b / w) as f32) * self.spacing
    }

    /// Whether the straight line from sample `a` to `b` stays on the water.
    fn clear(&self, a: usize, b: usize) -> bool {
        let w = self.width;
        let at = |k: usize| ((k % w) as f32, (k / w) as f32);
        let ((ax, ay), (bx, by)) = (at(a), at(b));
        let n = (2.0 * (bx - ax).abs().max((by - ay).abs())) as usize;
        (1..n).all(|s| {
            let t = s as f32 / n as f32;
            let k = (ay + (by - ay) * t).round() as usize * w + (ax + (bx - ax) * t).round() as usize;
            k == a || self.wet(k)
        })
    }

    /// The bodies of water, by sample (`usize::MAX`: dry): samples joined where a swimmer could cross any step between levels.
    fn bodies(&self, rise: f32) -> (Vec<usize>, usize) {
        let mut body = vec![usize::MAX; self.bed.len()];
        let mut count = 0;
        for first in 0..body.len() {
            if body[first] != usize::MAX || !self.wet(first) {
                continue;
            }
            body[first] = count;
            let mut todo = vec![first];
            while let Some(k) = todo.pop() {
                for n in self.along(k) {
                    // (a dry sample's NaN fails the comparison)
                    if body[n] == usize::MAX && (self.water[n] - self.water[k]).abs() <= rise {
                        body[n] = count;
                        todo.push(n);
                    }
                }
            }
            count += 1;
        }
        (body, count)
    }

    /// The floor; `shut` says where no creature stands whatever the ground's slope, `inside` which samples are the area's own.
    pub fn floor(&self, shut: &dyn Fn(usize) -> bool, inside: &dyn Fn(usize) -> bool) -> Floor {
        let n = self.bed.len();
        let limit = (1.0 - crate::generator::WALKABLE_NZ.powi(2)).sqrt() / crate::generator::WALKABLE_NZ;
        let rise = limit * self.spacing;
        let mut z: Vec<f32> = (0..n).map(|k| self.swim(k)).collect();
        // Where a creature stands at swim depth, as the walkmesh has it (generator/plan.rs).
        let stands: Vec<bool> = (0..n).map(|k| !shut(k) && self.along(k).all(|b| (z[b] - z[k]).abs() <= rise)).collect();
        let swum: Vec<bool> = (0..n).map(|k| self.wet(k) && self.swum(k)).collect();
        // The shore: dry ground, and the shallows waded into from it.
        let mut shore: Vec<bool> = (0..n).map(|k| stands[k] && !self.wet(k)).collect();
        let mut todo: Vec<usize> = (0..n).filter(|&k| shore[k]).collect();
        while let Some(k) = todo.pop() {
            for b in self.along(k) {
                if !shore[b] && stands[b] && !swum[b] {
                    shore[b] = true;
                    todo.push(b);
                }
            }
        }
        // (the shallows right beside it stay as they are too, though nobody stands there: a boulder's foot, a steep bank's)
        let open: Vec<bool> =
            (0..n).map(|k| self.wet(k) && !shore[k] && (swum[k] || !self.beside(k).any(|b| shore[b] && self.wet(b)))).collect();

        // Each body's drop below swim depth, by how deep its open water's bed is (the area's own, where it has any).
        let (body, count) = self.bodies(rise);
        let mut depths: Vec<[Vec<f32>; 2]> = vec![Default::default(); count];
        let mut first = vec![usize::MAX; count];
        for k in (0..n).filter(|&k| open[k]) {
            let own = inside(k);
            depths[body[k]][usize::from(!own)].push(self.water[k] - self.bed[k]);
            if own && first[body[k]] == usize::MAX {
                first[body[k]] = k;
            }
        }
        let area: Vec<usize> = depths.iter().map(|d| d[0].len()).collect();
        let drops: Vec<f32> = depths
            .into_iter()
            .map(|[own, beyond]| (part(if own.is_empty() { beyond } else { own }, DEEP_PART) - SWIM_DEPTH).max(LEAST))
            .collect();
        // (a smooth step is 1.5 times as steep in its middle as from end to end)
        let ramps: Vec<f32> = drops.iter().map(|d| RAMP.max(1.5 * d / STEEPEST)).collect();

        let (far, entered) = self.far(&open, &shore, &stands, &body, &ramps);
        for k in (0..n).filter(|&k| open[k]) {
            z[k] = self.water[k] - SWIM_DEPTH - drops[body[k]] * ease(far[k], ramps[body[k]]);
        }
        self.slope(&mut z, &open, &body);
        let shoreless = (0..count).filter(|&b| area[b] > 0 && !entered[b]).map(|b| (first[b], area[b])).collect();
        Floor { z, open, shoreless }
    }

    /// Each water sample's distance (m) over the water from the shore, infinite past its body's ramp or with none; and which
    /// bodies have a shore. Straight where nothing dry is between, so the ramp has no corners of the grid's.
    fn far(&self, open: &[bool], shore: &[bool], stands: &[bool], body: &[usize], ramps: &[f32]) -> (Vec<f32>, Vec<bool>) {
        let mut far = vec![f32::INFINITY; open.len()];
        // Each sample's last corner on the way from the shore, and how far that is from it.
        let mut from = vec![(usize::MAX, 0.0f32); open.len()];
        let mut entered = vec![false; ramps.len()];
        // (distances are never negative, so their bits are in their order)
        let mut todo = BinaryHeap::new();
        for k in (0..open.len()).filter(|&k| open[k] && stands[k]) {
            for s in self.along(k).filter(|&s| shore[s]) {
                far[k] = self.spacing;
                from[k] = (s, 0.0);
                entered[body[k]] = true;
                todo.push(Reverse((far[k].to_bits(), k)));
            }
        }
        while let Some(Reverse((d, k))) = todo.pop() {
            if d != far[k].to_bits() || far[k] > ramps[body[k]] {
                continue;
            }
            for b in self.beside(k).filter(|&b| body[b] == body[k]) {
                let (corner, before) = from[k];
                let straight = before + self.apart(corner, b);
                if straight < far[b] && self.clear(corner, b) {
                    far[b] = straight;
                    from[b] = from[k];
                } else if far[k] + self.apart(k, b) < far[b] {
                    far[b] = far[k] + self.apart(k, b);
                    from[b] = (k, far[k]);
                } else {
                    continue;
                }
                todo.push(Reverse((far[b].to_bits(), b)));
            }
        }
        (far, entered)
    }

    /// Lowers the floor `z` beside a step between two levels of a body, so that it is nowhere steeper than [`STEEPEST`].
    fn slope(&self, z: &mut [f32], open: &[bool], body: &[usize]) {
        let mut todo: Vec<usize> = (0..z.len()).filter(|&k| open[k]).collect();
        while let Some(k) = todo.pop() {
            for b in self.beside(k).filter(|&b| open[b] && body[b] == body[k]) {
                let most = z[k] + STEEPEST * self.apart(k, b);
                if z[b] > most + 1e-4 {
                    z[b] = most;
                    todo.push(b);
                }
            }
        }
    }
}

/// The value `part` (0 to 1) of the way through `v` in order, between two of them where it falls there; 0 of none.
fn part(mut v: Vec<f32>, part: f32) -> f32 {
    v.sort_by(f32::total_cmp);
    let Some(last) = v.len().checked_sub(1) else { return 0.0 };
    let at = last as f32 * part;
    let (a, b) = (v[at as usize], v[(at as usize + 1).min(last)]);
    a + (b - a) * at.fract()
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: f32 = 0.625;
    const LEVEL: f32 = 20.0;
    /// Every test's grid: 129 samples (80 m) a side.
    const W: usize = 129;

    fn grid(bed: impl Fn(f32, f32) -> f32) -> Vec<f32> {
        (0..W * W).map(|k| bed((k % W) as f32 * S, (k / W) as f32 * S)).collect()
    }

    fn at(x: f32, y: f32) -> usize {
        (y / S).round() as usize * W + (x / S).round() as usize
    }

    /// A bank falling 1 in 2 from the west, dry to x = 10 m, to a bed `depth` m deep.
    fn bank(x: f32, depth: f32) -> f32 {
        LEVEL - ((x - 10.0) / 2.0).min(depth)
    }

    fn water(bed: &[f32]) -> Vec<f32> {
        bed.iter().map(|b| if *b < LEVEL { LEVEL } else { f32::NAN }).collect()
    }

    fn ground<'a>(bed: &'a [f32], water: &'a [f32]) -> Ground<'a> {
        Ground { width: W, spacing: S, bed, water, wade_to: None, deep_from: None }
    }

    fn floor(g: &Ground<'_>) -> Floor {
        g.floor(&|_| false, &|_| true)
    }

    /// The steepest edge (m a metre) between two open samples side by side.
    fn steepest(g: &Ground<'_>, f: &Floor) -> f32 {
        let edges = (0..f.z.len()).filter(|&k| f.open[k]).flat_map(|k| g.along(k).filter(|&b| f.open[b]).map(move |b| (k, b)));
        edges.map(|(k, b)| (f.z[k] - f.z[b]).abs() / S).fold(0.0, f32::max)
    }

    #[test]
    fn it_leaves_the_shore_as_at_swim_depth_and_goes_evenly_down_to_the_beds_depth_24_m_out() {
        let bed = grid(|x, _| bank(x, 8.0));
        let wet = water(&bed);
        let g = ground(&bed, &wet);
        let f = floor(&g);
        assert!(f.shoreless.is_empty());
        let row = |i: usize| (f.z[64 * W + i], f.open[64 * W + i], g.swim(64 * W + i));
        let start = (0..W).find(|&i| row(i).1).unwrap();
        assert!((start as f32 * S - 11.8).abs() < S, "it starts where the bed is at swim depth, not at sample {start}");
        for i in 0..start {
            assert_eq!(row(i).0.to_bits(), row(i).2.to_bits(), "sample {i} by the shore");
        }
        assert!((row(start).0 - (LEVEL - SWIM_DEPTH)).abs() < 0.05, "it starts at swim depth");
        for i in start..W {
            let k = ((i - start + 1) as f32 * S / RAMP).min(1.0);
            let want = LEVEL - SWIM_DEPTH - (8.0 - SWIM_DEPTH) * k * k * (3.0 - 2.0 * k);
            assert!((row(i).0 - want).abs() < 1e-3, "sample {i}: {} for {want}", row(i).0);
            assert!(i == start || row(i).0 <= row(i - 1).0, "it rises at sample {i}");
        }
        assert!((row(start + 38).0 - (LEVEL - 8.0)).abs() < 0.02, "full depth 24 m out");
        // Water hardly deeper than a swimmer: half a metre of floor under them, below the bed.
        let bed = grid(|x, _| bank(x, 1.0));
        let wet = water(&bed);
        assert!((floor(&ground(&bed, &wet)).z[at(70.0, 40.0)] - (LEVEL - SWIM_DEPTH - 0.5)).abs() < 1e-4);
    }

    #[test]
    fn a_pillar_a_shoal_and_a_cliff_under_the_water_leave_no_hole() {
        // Under the water at x = 40 m, a cliff 6 m high; a pillar to 0.3 m under the surface, another to 5 cm, a rough bed.
        let bed = grid(|x, y| {
            let pillar = |px: f32, py: f32| (x - px).hypot(y - py) < 2.0;
            if pillar(30.0, 20.0) {
                LEVEL - 0.3
            } else if pillar(30.0, 60.0) {
                LEVEL - 0.05
            } else if x > 40.0 {
                LEVEL - 10.0 - ((x * 1.6) as i32 % 3) as f32
            } else {
                bank(x, 4.0)
            }
        });
        let wet = water(&bed);
        let g = ground(&bed, &wet);
        let f = floor(&g);
        assert!((0..W * W).filter(|k| (k % W) as f32 * S > 12.0).all(|k| f.open[k]), "all of it open water");
        assert!(steepest(&g, &f) <= STEEPEST);
        assert!((f.z[at(30.0, 20.0)] - f.z[at(30.0, 40.0)]).abs() < 1e-3, "the floor goes under the pillar as beside it");
        // A rock out of the water stays a rock, the water round it no shore.
        let rock = grid(|x, y| if (x - 60.0).hypot(y - 40.0) < 3.0 { LEVEL + 1.0 } else { bank(x, 8.0) });
        let wet = water(&rock);
        let f = floor(&ground(&rock, &wet));
        assert_eq!(f.z[at(60.0, 40.0)], LEVEL + 1.0);
        assert!((f.z[at(65.0, 40.0)] - (LEVEL - 8.0)).abs() < 1e-3, "full depth beside it: {}", f.z[at(65.0, 40.0)]);
    }

    #[test]
    fn water_between_cliffs_has_no_shore_and_lies_at_full_depth() {
        let bed = grid(|x, _| if x < 10.0 { LEVEL + 5.0 } else { LEVEL - 6.0 });
        let wet = water(&bed);
        let g = ground(&bed, &wet);
        let f = floor(&g);
        assert_eq!(f.shoreless.len(), 1);
        assert!((0..W * W).filter(|&k| f.open[k]).all(|k| (f.z[k] - (LEVEL - 6.0)).abs() < 1e-3));
        // A beach walled off from it is none either.
        let bed = grid(|x, _| bank(x, 6.0));
        let wet = water(&bed);
        let g = ground(&bed, &wet);
        assert!(floor(&g).shoreless.is_empty());
        assert_eq!(g.floor(&|k| (k % W) as f32 * S < 13.0, &|_| true).shoreless.len(), 1);
    }

    #[test]
    fn the_shore_is_as_far_as_the_way_there_over_the_water() {
        // A dry wall runs out from the south at x = 30 m to y = 60 m: behind it, the way from the bank goes round its end.
        let bed = grid(|x, y| if (x - 30.0).abs() < 1.0 && y < 60.0 { LEVEL + 9.0 } else { bank(x, 8.0) });
        let wet = water(&bed);
        let f = floor(&ground(&bed, &wet));
        assert!((f.z[at(33.0, 5.0)] - (LEVEL - 8.0)).abs() < 1e-3, "behind the wall, far from the bank");
        assert!(f.z[at(27.0, 5.0)] > LEVEL - 7.0, "before it, 15 m out");
    }

    #[test]
    fn a_weir_is_a_slope_a_swimmer_crosses_and_a_waterfall_parts_the_water() {
        let bed = grid(|x, _| bank(x, 8.0));
        for (step, joined) in [(0.7, true), (3.0, false)] {
            let wet: Vec<f32> = bed
                .iter()
                .enumerate()
                .map(|(k, b)| {
                    if *b >= LEVEL {
                        f32::NAN
                    } else if k / W > 64 {
                        LEVEL - step
                    } else {
                        LEVEL
                    }
                })
                .collect();
            let bed: Vec<f32> = bed.iter().zip(&wet).map(|(b, w)| if w.is_nan() { *b } else { b.min(w - 0.01) }).collect();
            let g = ground(&bed, &wet);
            let f = floor(&g);
            assert_eq!(steepest(&g, &f) <= STEEPEST + 1e-3, joined, "a step of {step} m: {}", steepest(&g, &f));
        }
    }

    #[test]
    fn very_deep_water_has_a_longer_ramp_and_stays_walkable() {
        let bed = grid(|x, _| if x < 14.0 { bank(x, 2.0) } else { LEVEL - 40.0 });
        let wet = water(&bed);
        let g = ground(&bed, &wet);
        let f = floor(&g);
        assert!(steepest(&g, &f) <= STEEPEST + 1e-3);
        assert!((f.z[at(79.0, 40.0)] - (LEVEL - 40.0)).abs() < 0.01);
    }

    #[test]
    fn the_short_swimmers_band_stays_as_at_swim_depth() {
        let bed = grid(|x, _| LEVEL - ((x - 10.0) / 8.0).min(6.0));
        let wet = water(&bed);
        let g = Ground { wade_to: Some(1.35), deep_from: Some(1.35), ..ground(&bed, &wet) };
        let f = floor(&g);
        for k in (0..W * W).filter(|&k| !f.open[k]) {
            assert_eq!(f.z[k].to_bits(), g.swim(k).to_bits());
        }
        // The band and the slope back up from it (to a bed 2.05 m deep, x = 26.4 m) are no open water; past it, all is.
        assert!(!f.open[at(20.0, 40.0)] && !f.open[at(25.0, 40.0)] && f.open[at(28.0, 40.0)]);
        assert!(steepest(&g, &f) <= STEEPEST);
    }
}
