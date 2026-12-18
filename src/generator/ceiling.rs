// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A cave's ceiling: rock over its open floor and water at the roof, so a camera tilted up inside it sees rock instead of the
//! black sky. Its faces look down only. The client culls a mesh's back faces unless its material is two-sided (nwmain-analysis
//! `decompiled/blended-order`, `RenderDrawBucket`: sub-bucket 1, cull off, is twosided only), so the usual camera, above the roof
//! and looking down, sees through it to the cave as before. Each face leans 25 degrees from level at most, so a camera above the roof
//! sees none of it until it looks down at less than that over the horizon.
//!
//! The ceiling is a grid of [`STEP`] metres [`UNDER`] under the roof ([`crate::heightmap::Heightmap::roof_at`], so a roof that follows the floor
//! too), let down by its relief ([`drop`]: domes and hollows about 20 m across, smaller swells, a few hanging dips, as deep as the
//! area's `ceiling_relief`), never closer than [`HEADROOM`] to the floor or water under it. The relief is then eased wherever it
//! would lean a face more than 25 degrees ([`eased`]), so a camera above the roof still sees none of it. Where rock stands up to
//! the roof it lies inside the rock and is left out. It has no walkmesh: the walkmesh is the ground's.

use super::{TILE, VOID_BELOW, mdl::Grid};

/// Metres between the ceiling's vertices: 5 cells a tile, 50 faces at most.
pub(super) const STEP: f32 = 2.0;
/// Cells along a tile's side.
const CELLS: usize = (TILE / STEP) as usize;
/// How far (m) the ceiling's highest is under the roof: under the walls' rock tops, black from [`VOID_BELOW`] under it (tile.rs), so
/// the walls' textured rock runs on into the ceiling with no black line between them.
const UNDER: f32 = VOID_BELOW + 0.1;
/// The relief never brings the ceiling closer than this (m) to the floor or the water under it.
pub(super) const HEADROOM: f32 = 2.5;
/// The relief's large domes and hollows: the noise's lattice (m; about twice that from one dome to the next) and its share of
/// the relief; the smaller swells' the same.
const DOME_METRES: f32 = 11.0;
const DOME: f32 = 0.75;
const SWELL_METRES: f32 = 4.5;
const SWELL: f32 = 0.25;
/// A hanging dip's depth at most, as a part of the relief, and the share of vertices that have one.
const DIP: f32 = 0.25;
const DIP_SHARE: f32 = 0.12;
/// The most a face leans from level (degrees). A face's two sides along the grid each rise [`SLOPE`] a metre at most, so it leans
/// atan(SLOPE * sqrt 2) at most: a little under this.
#[cfg(test)]
const MAX_LEAN: f32 = 25.0;
const SLOPE: f32 = 0.329;

/// Tile (tx, ty)'s ceiling (a halo tile's beyond the area's west or south: negative), in area metres: `roof` at a point (None: no
/// roof), `floor` the ground or water's surface there, the higher; `relief` how deep its domes and hollows go (m, the export
/// settings' `ceiling_relief`). None when it has no face (all rock to the roof).
pub(super) fn ceiling(
    tx: i64,
    ty: i64,
    roof: &dyn Fn(f32, f32) -> Option<f32>,
    floor: &dyn Fn(f32, f32) -> f32,
    relief: f32,
) -> Option<Grid> {
    let n = CELLS + 1;
    // (whole grid steps from the area's corner, so a vertex on a tile's side is the same in both tiles)
    let (gi, gj) = (tx * CELLS as i64, ty * CELLS as i64);
    let mut tops = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let (x, y) = ((gi + i as i64) as f32 * STEP, (gj + j as i64) as f32 * STEP);
            tops.push(roof(x, y)? - UNDER);
        }
    }
    let drops = eased(gi, gj, roof, floor, relief);
    let verts: Vec<[f32; 3]> = (0..n * n)
        .map(|k| {
            let (i, j) = ((gi + (k % n) as i64) as f32, (gj + (k / n) as i64) as f32);
            [i * STEP, j * STEP, tops[k] - drops[k]]
        })
        .collect();
    // A point in rock up to its roof: the ceiling is inside the rock there.
    let rock = |x: f32, y: f32| roof(x, y).is_none_or(|r| floor(x, y) >= r - VOID_BELOW);
    let at = |i: usize, j: usize| (j * n + i) as u32;
    let mut tris = Vec::with_capacity(CELLS * CELLS * 2);
    for j in 0..CELLS {
        for i in 0..CELLS {
            // Clockwise seen from above: facing down.
            for t in [[at(i, j), at(i + 1, j + 1), at(i + 1, j)], [at(i, j), at(i, j + 1), at(i + 1, j + 1)]] {
                let c = t.map(|v| verts[v as usize]);
                // (its corners, the middles of its sides and its middle: a passage's edge can cross a cell between its corners)
                let mid = |a: usize, b: usize| ((c[a][0] + c[b][0]) / 2.0, (c[a][1] + c[b][1]) / 2.0);
                let centre = ((c[0][0] + c[1][0] + c[2][0]) / 3.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0);
                let points = [(c[0][0], c[0][1]), (c[1][0], c[1][1]), (c[2][0], c[2][1]), mid(0, 1), mid(1, 2), mid(2, 0), centre];
                if !points.iter().all(|&(x, y)| rock(x, y)) {
                    tris.push(t);
                }
            }
        }
    }
    (!tris.is_empty()).then_some(Grid { verts, tris })
}

/// The deepest [`drop`] of a relief (m).
fn deepest(relief: f32) -> f32 {
    relief * (DOME + SWELL + DIP)
}

/// How far the ceiling hangs under its top at each vertex of the tile whose grid starts at (gi, gj), rows from the south: the
/// relief where the headroom allows it ([`room`]), eased so it changes by [`SLOPE`] a metre at most between any two vertices.
/// That is the greatest such that is nowhere deeper than allowed: at each vertex, the least of the allowed drop at every vertex
/// around it plus SLOPE times the distance. Taken over every vertex near enough to matter (one farther than the deepest drop
/// over SLOPE can't be the least, from here or from a neighbour), it depends on the position alone: neighbouring tiles agree.
fn eased(gi: i64, gj: i64, roof: &dyn Fn(f32, f32) -> Option<f32>, floor: &dyn Fn(f32, f32) -> f32, relief: f32) -> Vec<f32> {
    let n = CELLS + 1;
    if relief <= 0.0 {
        return vec![0.0; n * n];
    }
    let reach = ((deepest(relief) / SLOPE) / STEP).ceil() as i64 + 2;
    let side = n as i64 + 2 * reach;
    let mut allowed = Vec::with_capacity((side * side) as usize);
    for j in 0..side {
        for i in 0..side {
            let (i, j) = (gi - reach + i, gj - reach + j);
            let (x, y) = (i as f32 * STEP, j as f32 * STEP);
            allowed.push(drop(i, j, x, y, relief).min(room(roof, floor, x, y)));
        }
    }
    let mut out = Vec::with_capacity(n * n);
    for j in 0..n as i64 {
        for i in 0..n as i64 {
            let mut least = f32::MAX;
            for dj in -reach..=reach {
                for di in -reach..=reach {
                    let a = allowed[((j + reach + dj) * side + i + reach + di) as usize];
                    least = least.min(a + SLOPE * STEP * ((di * di + dj * dj) as f32).sqrt());
                }
            }
            out.push(least);
        }
    }
    out
}

/// How far the ceiling may hang at area point (x, y) and keep its headroom: none where there is no roof.
fn room(roof: &dyn Fn(f32, f32) -> Option<f32>, floor: &dyn Fn(f32, f32) -> f32, x: f32, y: f32) -> f32 {
    roof(x, y).map_or(0.0, |r| (r - UNDER - floor(x, y) - HEADROOM).max(0.0))
}

/// How far the relief lets grid vertex (i, j), at area point (x, y), down from the roof (m), `relief` the domes' depth.
fn drop(i: i64, j: i64, x: f32, y: f32, relief: f32) -> f32 {
    let noise = super::terrain::value_noise;
    // (the domes' noise stretched a little: it seldom reaches its ends)
    let dome = ((noise(x / DOME_METRES, y / DOME_METRES, 0xce11) - 0.5) * 1.3 + 0.5).clamp(0.0, 1.0);
    let swell = noise(x / SWELL_METRES, y / SWELL_METRES, 0xce12);
    let h = lattice(i, j, 0x5a1a);
    let dip = if h < DIP_SHARE { DIP * (0.5 + 0.5 * h / DIP_SHARE) } else { 0.0 };
    relief * (DOME * dome + SWELL * swell + dip)
}

/// A grid vertex's value in 0..1.
fn lattice(i: i64, j: i64, seed: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x8da6_b343) ^ (j as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65536.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(c: [[f32; 3]; 3]) -> [f32; 3] {
        let n = super::super::face_normal(c);
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|v| v / l)
    }

    fn faces(g: &Grid) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        g.tris.iter().map(|t| t.map(|v| g.verts[v as usize]))
    }

    /// The default relief.
    const R: f32 = crate::export_settings::CEILING_RELIEF;

    #[test]
    fn an_open_floor_is_roofed_by_faces_that_look_down() {
        let g = ceiling(3, 4, &|_, _| Some(8.0), &|_, _| 0.0, R).expect("a ceiling");
        assert_eq!(g.tris.len(), 2 * CELLS * CELLS);
        // Over the tile's square.
        for v in &g.verts {
            assert!((30.0..=40.0).contains(&v[0]) && (40.0..=50.0).contains(&v[1]), "{v:?}");
        }
        let lean = MAX_LEAN.to_radians().cos();
        for relief in [0.0, R, crate::export_settings::CEILING_RELIEF_MOST] {
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for (tx, ty) in (0..12).flat_map(|x| (0..12).map(move |y| (x, y))) {
                let g = ceiling(tx, ty, &|_, _| Some(8.0), &|_, _| 0.0, relief).unwrap();
                for c in faces(&g) {
                    assert!(normal(c)[2] <= -lean, "{c:?} faces down, leaning {MAX_LEAN} degrees at most ({relief} m)");
                }
                // Under the roof's void, by the relief at most.
                for v in &g.verts {
                    assert!(v[2] <= 8.0 - UNDER && v[2] >= 8.0 - UNDER - deepest(relief) - 1e-4, "{v:?}");
                    (lo, hi) = (lo.min(v[2]), hi.max(v[2]));
                }
            }
            // Domes and hollows nearly as deep as the relief; none without one.
            assert!(hi - lo >= 0.75 * relief && (relief > 0.0 || hi == lo), "{relief} m: {lo} to {hi}");
        }
    }

    #[test]
    fn its_domes_are_tens_of_metres_across() {
        // Along a line, the ceiling turns from rising to falling every 10 m or more, mostly (the dips and swells aside).
        let line: Vec<f32> = (0..10)
            .flat_map(|tx| ceiling(tx, 3, &|_, _| Some(8.0), &|_, _| 0.0, R).unwrap().verts.into_iter().filter(|v| v[1] == 30.0))
            .map(|v| v[2])
            .collect();
        let smooth: Vec<f32> = line.windows(5).map(|w| w.iter().sum::<f32>() / 5.0).collect();
        let turns = smooth.windows(3).filter(|w| (w[1] - w[0]) * (w[2] - w[1]) < 0.0).count();
        assert!((1..=10).contains(&turns), "{turns} turns over 100 m");
    }

    #[test]
    fn neighbouring_tiles_meet_on_their_shared_side() {
        let roof = |x: f32, y: f32| Some(6.0 + 0.1 * x - 0.05 * y);
        let floor = |x: f32, _: f32| x * 0.02;
        let (a, b) = (ceiling(2, 2, &roof, &floor, R).unwrap(), ceiling(3, 2, &roof, &floor, R).unwrap());
        let east: Vec<_> = a.verts.iter().filter(|v| v[0] == 30.0).collect();
        let west: Vec<_> = b.verts.iter().filter(|v| v[0] == 30.0).collect();
        assert_eq!(east.len(), CELLS + 1);
        assert_eq!(east, west);
        // A halo tile past the area's west edge meets the area's first tile.
        let (a, b) = (ceiling(-1, 2, &roof, &floor, R).unwrap(), ceiling(0, 2, &roof, &floor, R).unwrap());
        let east: Vec<_> = a.verts.iter().filter(|v| v[0] == 0.0).collect();
        let west: Vec<_> = b.verts.iter().filter(|v| v[0] == 0.0).collect();
        assert_eq!((east.len(), east), (CELLS + 1, west));
    }

    #[test]
    fn it_follows_the_roof_and_keeps_its_headroom() {
        // A ceiling that follows the floor 3 m over it: the relief stops 2.5 m over the floor.
        let floor = |x: f32, _: f32| x * 0.1;
        let g = ceiling(0, 0, &|x, y| Some(floor(x, y) + 3.0), &floor, R).unwrap();
        for v in &g.verts {
            let f = floor(v[0], v[1]);
            assert!(v[2] <= f + 3.0 - UNDER + 1e-4 && v[2] >= f + HEADROOM - 1e-4, "{v:?}");
        }
        // Under a flat roof over ground rising steeply to a ledge: the relief eases off towards it, keeping both its headroom and
        // its lean.
        let ramp = |x: f32, _: f32| ((x - 20.0) * 0.6).clamp(0.0, 5.0);
        let lean = MAX_LEAN.to_radians().cos();
        for tx in 0..5 {
            let g = ceiling(tx, 1, &|_, _| Some(8.0), &ramp, crate::export_settings::CEILING_RELIEF_MOST).unwrap();
            for v in &g.verts {
                assert!(v[2] >= (ramp(v[0], v[1]) + HEADROOM).min(8.0 - UNDER) - 1e-4, "{v:?}");
            }
            for c in faces(&g) {
                assert!(normal(c)[2] <= -lean, "{c:?}");
            }
        }
        // Water counts as the floor.
        let g = ceiling(0, 0, &|_, _| Some(5.0), &|_, _| 4.0, R).unwrap();
        assert!(g.verts.iter().all(|v| v[2] == 5.0 - UNDER), "1 m over the water: no relief");
    }

    #[test]
    fn rock_up_to_the_roof_has_none() {
        assert!(ceiling(0, 0, &|_, _| Some(6.0), &|_, _| 6.0, R).is_none());
        assert!(ceiling(0, 0, &|_, _| None, &|_, _| 0.0, R).is_none());
        // A passage along the tile's middle (y 3 to 7): the cells over it only, and those its edge crosses.
        let floor = |_: f32, y: f32| if (3.0..=7.0).contains(&y) { 0.0 } else { 6.0 };
        let g = ceiling(0, 0, &|_, _| Some(6.0), &floor, R).unwrap();
        assert!(g.tris.len() < 2 * CELLS * CELLS);
        for c in faces(&g) {
            let (lo, hi) = c.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v[1]), hi.max(v[1])));
            assert!(hi >= 3.0 && lo <= 7.0, "{c:?} reaches the passage");
        }
        // Every point of the passage is under a face.
        for y in [3.0, 4.5, 6.0, 7.0] {
            for x in [0.1, 2.5, 5.0, 9.9] {
                assert!(faces(&g).any(|c| inside(c, x, y)), "({x}, {y}) roofed");
            }
        }
    }

    #[test]
    fn its_edge_runs_into_the_walls_rock_under_their_black_tops() {
        // A wall rising from the floor to the roof across the tile (x 4 to 6), and a passage's end round (25, 5).
        let wall = |x: f32, y: f32| {
            let t = ((x - 4.0) / 2.0).clamp(0.0, 1.0).min((((x - 25.0).hypot(y - 5.0) - 3.0) / 2.0).clamp(0.0, 1.0));
            6.0 * t * t * (3.0 - 2.0 * t)
        };
        for tx in 0..3 {
            let Some(g) = ceiling(tx, 0, &|_, _| Some(6.0), &wall, R) else { continue };
            // Every vertex is under the void, so no black rock top shows between the wall and the ceiling.
            for v in &g.verts {
                assert!(v[2] <= 6.0 - VOID_BELOW - 0.05, "{v:?} under the void");
            }
            // An edge of the ceiling (a side of one face only) inside the tile lies in the wall's rock: the wall rises past it, so
            // the two overlap with no gap.
            let mut sides = std::collections::HashMap::new();
            for t in &g.tris {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    *sides.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                }
            }
            let (x0, x1) = (tx as f32 * TILE, (tx + 1) as f32 * TILE);
            let mut edges = 0;
            for (&(a, b), _) in sides.iter().filter(|&(_, &n)| n == 1) {
                let (a, b) = (g.verts[a as usize], g.verts[b as usize]);
                let border = |p: [f32; 3]| p[0] == x0 || p[0] == x1 || p[1] == 0.0 || p[1] == TILE;
                if border(a) && border(b) && (a[0] == b[0] || a[1] == b[1]) {
                    continue;
                }
                edges += 1;
                for v in [a, b] {
                    assert!(wall(v[0], v[1]) >= v[2] + 0.05, "{v:?} in the wall's rock ({})", wall(v[0], v[1]));
                }
            }
            assert!(edges > 0, "tile {tx} has an edge at a wall");
        }
    }

    fn inside(c: [[f32; 3]; 3], x: f32, y: f32) -> bool {
        let s = |a: [f32; 3], b: [f32; 3]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let (d0, d1, d2) = (s(c[0], c[1]), s(c[1], c[2]), s(c[2], c[0]));
        (d0 >= -1e-5 && d1 >= -1e-5 && d2 >= -1e-5) || (d0 <= 1e-5 && d1 <= 1e-5 && d2 <= 1e-5)
    }
}
