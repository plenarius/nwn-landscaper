// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A cave's ceiling: rock over its open floor and water at the roof, so a camera tilted up inside it sees rock instead of the
//! black sky. Its faces look down only. The client culls a mesh's back faces unless its material is two-sided (nwmain-analysis
//! `decompiled/blended-order`, `RenderDrawBucket`: sub-bucket 1, cull off, is twosided only), so the usual camera, above the roof
//! and looking down, sees through it to the cave as before. Each face leans 25 degrees from level at most, so a camera above the roof
//! sees none of it until it looks down at less than that over the horizon.
//!
//! The ceiling is a grid of [`STEP`] metres [`UNDER`] under the roof ([`crate::heightmap::Heightmap::roof_at`], so a roof that follows the floor
//! too), let down a little by a slow swell and by a few hanging dips, never closer than [`HEADROOM`] to the floor or water under
//! it. Where rock stands up to the roof it lies inside the rock and is left out. It has no walkmesh: the walkmesh is the ground's.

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
/// How far (m) the swell lets the ceiling down at most, and its size (m).
const SWELL: f32 = 0.3;
const SWELL_METRES: f32 = 7.0;
/// How far (m) a hanging dip lets its vertex down at most, and the share of vertices that have one.
const DIP: f32 = 0.5;
const DIP_SHARE: f32 = 0.12;
/// The most a face leans from level (degrees): the swell's steepest and the deepest dip over one cell, with room to spare.
#[cfg(test)]
const MAX_LEAN: f32 = 25.0;

/// Tile (tx, ty)'s ceiling (a halo tile's beyond the area's west or south: negative), in area metres: `roof` at a point (None: no roof), `floor` the ground or water's surface there, the
/// higher. None when it has no face (all rock to the roof).
pub(super) fn ceiling(tx: i64, ty: i64, roof: &dyn Fn(f32, f32) -> Option<f32>, floor: &dyn Fn(f32, f32) -> f32) -> Option<Grid> {
    let n = CELLS + 1;
    // (whole grid steps from the area's corner, so a vertex on a tile's side is the same in both tiles)
    let (gi, gj) = (tx * CELLS as i64, ty * CELLS as i64);
    let mut verts = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let (gi, gj) = (gi + i as i64, gj + j as i64);
            let (x, y) = (gi as f32 * STEP, gj as f32 * STEP);
            let r = roof(x, y)? - UNDER;
            verts.push([x, y, r - drop(gi, gj, x, y).min((r - floor(x, y) - HEADROOM).max(0.0))]);
        }
    }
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

/// How far the relief lets grid vertex (i, j), at area point (x, y), down from the roof (m).
fn drop(i: i64, j: i64, x: f32, y: f32) -> f32 {
    let swell = SWELL * super::terrain::value_noise(x / SWELL_METRES, y / SWELL_METRES, 0xce11);
    let h = lattice(i, j, 0x5a1a);
    let dip = if h < DIP_SHARE { DIP * (0.5 + 0.5 * h / DIP_SHARE) } else { 0.0 };
    swell + dip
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

    #[test]
    fn an_open_floor_is_roofed_by_faces_that_look_down() {
        let g = ceiling(3, 4, &|_, _| Some(8.0), &|_, _| 0.0).expect("a ceiling");
        assert_eq!(g.tris.len(), 2 * CELLS * CELLS);
        let lean = MAX_LEAN.to_radians().cos();
        for (tx, ty) in (0..12).flat_map(|x| (0..12).map(move |y| (x, y))) {
            for c in faces(&ceiling(tx, ty, &|_, _| Some(8.0), &|_, _| 0.0).unwrap()) {
                assert!(normal(c)[2] <= -lean, "{c:?} faces down, leaning {MAX_LEAN} degrees at most");
            }
        }
        // Under the roof's void, by the relief at most, and over the tile's square.
        for v in &g.verts {
            assert!(v[2] <= 8.0 - UNDER && v[2] >= 8.0 - UNDER - SWELL - DIP, "{v:?}");
            assert!((30.0..=40.0).contains(&v[0]) && (40.0..=50.0).contains(&v[1]), "{v:?}");
        }
        assert!(g.verts.iter().any(|v| v[2] < 8.0 - UNDER - SWELL), "some vertices hang as dips");
    }

    #[test]
    fn neighbouring_tiles_meet_on_their_shared_side() {
        let roof = |x: f32, y: f32| Some(6.0 + 0.1 * x - 0.05 * y);
        let floor = |x: f32, _: f32| x * 0.02;
        let (a, b) = (ceiling(2, 2, &roof, &floor).unwrap(), ceiling(3, 2, &roof, &floor).unwrap());
        let east: Vec<_> = a.verts.iter().filter(|v| v[0] == 30.0).collect();
        let west: Vec<_> = b.verts.iter().filter(|v| v[0] == 30.0).collect();
        assert_eq!(east.len(), CELLS + 1);
        assert_eq!(east, west);
        // A halo tile past the area's west edge meets the area's first tile.
        let (a, b) = (ceiling(-1, 2, &roof, &floor).unwrap(), ceiling(0, 2, &roof, &floor).unwrap());
        let east: Vec<_> = a.verts.iter().filter(|v| v[0] == 0.0).collect();
        let west: Vec<_> = b.verts.iter().filter(|v| v[0] == 0.0).collect();
        assert_eq!((east.len(), east), (CELLS + 1, west));
    }

    #[test]
    fn it_follows_the_roof_and_keeps_its_headroom() {
        // A ceiling that follows the floor 3 m over it: the relief stops 2.5 m over the floor.
        let floor = |x: f32, _: f32| x * 0.1;
        let g = ceiling(0, 0, &|x, y| Some(floor(x, y) + 3.0), &floor).unwrap();
        for v in &g.verts {
            let f = floor(v[0], v[1]);
            assert!(v[2] <= f + 3.0 - UNDER + 1e-4 && v[2] >= f + HEADROOM - 1e-4, "{v:?}");
        }
        // Water counts as the floor.
        let g = ceiling(0, 0, &|_, _| Some(5.0), &|_, _| 4.0).unwrap();
        assert!(g.verts.iter().all(|v| v[2] == 5.0 - UNDER), "1 m over the water: no relief");
    }

    #[test]
    fn rock_up_to_the_roof_has_none() {
        assert!(ceiling(0, 0, &|_, _| Some(6.0), &|_, _| 6.0).is_none());
        assert!(ceiling(0, 0, &|_, _| None, &|_, _| 0.0).is_none());
        // A passage along the tile's middle (y 3 to 7): the cells over it only, and those its edge crosses.
        let floor = |_: f32, y: f32| if (3.0..=7.0).contains(&y) { 0.0 } else { 6.0 };
        let g = ceiling(0, 0, &|_, _| Some(6.0), &floor).unwrap();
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
            let Some(g) = ceiling(tx, 0, &|_, _| Some(6.0), &wall) else { continue };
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
