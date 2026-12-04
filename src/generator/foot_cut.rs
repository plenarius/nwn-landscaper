// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The ground cut along a face's foot where the smoothing repainted it ([`super::soft::foot_paint`]).
//!
//! A face of the 0.5 m mesh is drawn whole as walkable ground (the ground's smoothed paint) or as steep ground (its own paint),
//! by its slope. Where a foot runs across the mesh's squares, that edge steps from square to square. The smoothed paint used to
//! carry the face's paint a little onto the ground and hid the steps; with the foot given the ground's paint, they stood as teeth
//! of grass in the rock and of rock in the grass. Beside such a foot, each face is cut where the ground turns too steep to walk
//! by the faces' own slope, smoothed across the squares ([`FaceSlope`]), and each piece is drawn by its side of that line, so
//! the edge runs straight along the foot. The cut points lie on the faces' edges: the ground keeps its shape, and the walkmesh is
//! made apart from it.

use std::collections::HashMap;

use super::Grid;

/// What [`cut`] reads of the area.
pub(super) struct Foot<'a> {
    /// The tile's middle and base in the area: a vertex of the grid is at this plus its own coordinates.
    pub(super) origin: [f32; 3],
    /// How far area point (x, y) is from the nearest foot the smoothing repainted (m; infinite past [`REACH`]).
    pub(super) reach: &'a dyn Fn(f32, f32) -> f32,
    /// How far the ground at area point (x, y) faces up ([`FaceSlope::up`]); the least ground drawn as walkable does at a foot
    /// (`gentle`: the ground the foot rule wants), and from [`REACH`] off (`walkable`), blended in between.
    pub(super) up: &'a dyn Fn(f32, f32) -> f32,
    pub(super) gentle: f32,
    pub(super) walkable: f32,
    /// The paint steep ground takes at area point (x, y) when no steep face beside it gives one.
    pub(super) paint: &'a dyn Fn(f32, f32) -> u8,
}

/// The faces' own slope, smooth across the mesh's squares: at each point of the grid, the up part of the normals of the eight faces
/// round it, averaged; between them, blended bilinearly. Where it crosses the walkable limit runs along the edge the faces' slopes
/// make, through the middle of its steps (the smooth normal of the terrain is taken wider, and stood off it at a ridge's end).
pub(super) struct FaceSlope<'a> {
    step: f32,
    /// The mesh's vertex for an area point ([`super::render_point`]).
    point: &'a dyn Fn(f32, f32) -> [f32; 3],
    at: std::cell::RefCell<HashMap<(i64, i64), f32>>,
}

impl<'a> FaceSlope<'a> {
    pub(super) fn new(step: f32, point: &'a dyn Fn(f32, f32) -> [f32; 3]) -> Self {
        FaceSlope { step, point, at: Default::default() }
    }

    fn vertex(&self, i: i64, j: i64) -> f32 {
        if let Some(&u) = self.at.borrow().get(&(i, j)) {
            return u;
        }
        let p = |a: i64, b: i64| (self.point)(a as f32 * self.step, b as f32 * self.step);
        let mut sum = 0.0;
        for (a, b) in [(i - 1, j - 1), (i, j - 1), (i - 1, j), (i, j)] {
            for t in [[p(a, b), p(a + 1, b), p(a + 1, b + 1)], [p(a, b), p(a + 1, b + 1), p(a, b + 1)]] {
                let n = super::face_normal(t);
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                sum += if len > 0.0 { n[2] / len } else { 1.0 };
            }
        }
        let u = sum / 8.0;
        self.at.borrow_mut().insert((i, j), u);
        u
    }

    pub(super) fn up(&self, x: f32, y: f32) -> f32 {
        let (fx, fy) = (x / self.step, y / self.step);
        let (i, j) = (fx.floor(), fy.floor());
        let (sx, sy) = (fx - i, fy - j);
        let (i, j) = (i as i64, j as i64);
        (1.0 - sy) * ((1.0 - sx) * self.vertex(i, j) + sx * self.vertex(i + 1, j))
            + sy * ((1.0 - sx) * self.vertex(i, j + 1) + sx * self.vertex(i + 1, j + 1))
    }
}

/// How far from a foot the faces are cut (m): two samples. The limit goes from `gentle` at the foot (a cliff's lower slope, 40 to
/// 50 degrees, stays the face's, as the strip drew it) to `walkable` here, where the faces drawn whole by their slope take over:
/// where a foot's line ends, the cut meets them without a step.
pub(super) const REACH: f32 = 1.25;

/// A point of the area, to a tenth of a millimetre: the same for a vertex in each tile that has it.
type Key = (i64, i64);

/// Cuts the faces of `ground` and `rock` (tile faces of `g`, `paints` the texture of each of `rock`) beside a repainted foot where
/// the ground turns too steep to walk, and gives each piece the side it lies on; a piece of ground that turns steep takes the
/// paint of a steep face it touches. Faces away from a foot are left as they are.
pub(super) fn cut(g: &mut Grid, ground: &mut Vec<[u32; 3]>, rock: &mut Vec<[u32; 3]>, paints: &mut Vec<u8>, foot: &Foot<'_>) {
    let o = foot.origin;
    let area = |v: [f32; 3]| (v[0] + o[0], v[1] + o[1]);
    let key = |v: [f32; 3]| {
        let (x, y) = area(v);
        ((f64::from(x) * 1e4).round() as i64, (f64::from(y) * 1e4).round() as i64)
    };
    let mut reach: HashMap<u32, f32> = HashMap::new();
    let mut from = |g: &Grid, v: u32| {
        *reach.entry(v).or_insert_with(|| {
            let (x, y) = area(g.verts[v as usize]);
            (foot.reach)(x, y)
        })
    };
    let mut is_near = |g: &Grid, v: u32| from(g, v) < REACH;
    if !ground.iter().chain(rock.iter()).any(|t| t.iter().any(|&v| is_near(g, v))) {
        return;
    }
    // How far each vertex is above the walkable limit (never on it: a cut lands between two ends, not on one).
    let mut side: HashMap<u32, f32> = HashMap::new();
    let mut lead = |g: &Grid, v: u32| {
        *side.entry(v).or_insert_with(|| {
            let (x, y) = area(g.verts[v as usize]);
            let d = ((foot.reach)(x, y) / REACH).clamp(0.0, 1.0);
            let s = (foot.up)(x, y) - (foot.gentle + d * (foot.walkable - foot.gentle));
            if s.abs() < 1e-5 { 1e-5 } else { s }
        })
    };
    // The steep faces' paint by their corners, for ground that turns steep.
    let mut paint_at: HashMap<Key, u8> = HashMap::new();
    for (t, &m) in rock.iter().zip(paints.iter()) {
        for &v in t {
            paint_at.entry(key(g.verts[v as usize])).or_insert(m);
        }
    }
    // Each edge's cut, by its ends' points: where it crosses the limit, with an end beside a foot.
    let mut points: HashMap<(Key, Key), u32> = HashMap::new();
    let faces: Vec<([u32; 3], Option<u8>)> =
        rock.iter().zip(paints.iter()).map(|(&t, &m)| (t, Some(m))).chain(ground.iter().map(|&t| (t, None))).collect();
    let (mut new_ground, mut new_rock, mut new_paints) = (Vec::new(), Vec::new(), Vec::new());
    for (t, was) in faces {
        let s = t.map(|v| lead(g, v));
        let mid: [Option<u32>; 3] = std::array::from_fn(|e| {
            let (a, b) = (t[e], t[(e + 1) % 3]);
            if (s[e] > 0.0) == (s[(e + 1) % 3] > 0.0) || !(is_near(g, a) || is_near(g, b)) {
                return None;
            }
            // (from the lower point, so both faces on the edge put it in the same place)
            let (ka, kb) = (key(g.verts[a as usize]), key(g.verts[b as usize]));
            let ((a, sa), (b, sb)) = if ka <= kb { ((a, s[e]), (b, s[(e + 1) % 3])) } else { ((b, s[(e + 1) % 3]), (a, s[e])) };
            let k = (ka.min(kb), ka.max(kb));
            Some(*points.entry(k).or_insert_with(|| {
                let f = (sa / (sa - sb)).clamp(0.01, 0.99);
                let (pa, pb) = (g.verts[a as usize], g.verts[b as usize]);
                g.verts.push(std::array::from_fn(|d| pa[d] + f * (pb[d] - pa[d])));
                (g.verts.len() - 1) as u32
            }))
        });
        let in_zone = t.iter().any(|&v| is_near(g, v));
        let mut put = |g: &Grid, piece: [u32; 3], steep: bool| {
            if !steep {
                new_ground.push(piece);
                return;
            }
            let m = was.unwrap_or_else(|| {
                piece.iter().find_map(|&v| paint_at.get(&key(g.verts[v as usize])).copied()).unwrap_or_else(|| {
                    let c = piece.map(|v| area(g.verts[v as usize]));
                    (foot.paint)((c[0].0 + c[1].0 + c[2].0) / 3.0, (c[0].1 + c[1].1 + c[2].1) / 3.0)
                })
            });
            new_rock.push(piece);
            new_paints.push(m);
        };
        match (0..3).find_map(|a| Some((a, mid[a]?, mid[(a + 2) % 3]?))) {
            // Across the line: the corner alone on its side, and the four-sided rest.
            Some((a, after, before)) => {
                let (b, c) = ((a + 1) % 3, (a + 2) % 3);
                put(g, [t[a], after, before], s[a] <= 0.0);
                put(g, [after, t[b], t[c]], s[b] <= 0.0);
                put(g, [after, t[c], before], s[b] <= 0.0);
            }
            None if mid.iter().any(Option::is_some) => {
                // Cut on one edge only (the other end of the line is away from a foot): fanned, as it was drawn.
                let poly: Vec<u32> = (0..3).flat_map(|e| std::iter::once(t[e]).chain(mid[e])).collect();
                let k = poly.len() as f32;
                let centre = poly.iter().fold([0.0; 3], |m, &v| {
                    let p = g.verts[v as usize];
                    [m[0] + p[0] / k, m[1] + p[1] / k, m[2] + p[2] / k]
                });
                g.verts.push(centre);
                let id = (g.verts.len() - 1) as u32;
                for e in 0..poly.len() {
                    put(g, [id, poly[e], poly[(e + 1) % poly.len()]], was.is_some());
                }
            }
            // Whole: beside a foot, by its side (all its corners on one); elsewhere as it was drawn.
            None => put(g, t, if in_zone { s[0] <= 0.0 } else { was.is_some() }),
        }
    }
    *ground = new_ground;
    *rock = new_rock;
    *paints = new_paints;
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: u32 = 20;
    const STEP: f32 = 0.5;

    /// A tile's grid as [`super::super::grid`] makes it, over flat ground, its faces in two by `steep` at their middles.
    fn tile(steep: &dyn Fn(f32, f32) -> bool) -> (Grid, Vec<[u32; 3]>, Vec<[u32; 3]>, Vec<u8>) {
        let at = |i: u32, j: u32| j * (N + 1) + i;
        let verts = (0..=N).flat_map(|j| (0..=N).map(move |i| [i as f32 * STEP - 5.0, j as f32 * STEP - 5.0, 0.0])).collect();
        let g = Grid { verts, tris: Vec::new() };
        let (mut ground, mut rock) = (Vec::new(), Vec::new());
        for j in 0..N {
            for i in 0..N {
                for t in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                    let c = t.map(|v| g.verts[v as usize]);
                    let (x, y) = ((c[0][0] + c[1][0] + c[2][0]) / 3.0 + 5.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0 + 5.0);
                    if steep(x, y) { rock.push(t) } else { ground.push(t) }
                }
            }
        }
        let paints = vec![7; rock.len()];
        (g, ground, rock, paints)
    }

    fn middle(g: &Grid, t: [u32; 3]) -> (f32, f32) {
        let c = t.map(|v| g.verts[v as usize]);
        ((c[0][0] + c[1][0] + c[2][0]) / 3.0 + 5.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0 + 5.0)
    }

    fn twice_area(g: &Grid, t: [u32; 3]) -> f32 {
        let c = t.map(|v| g.verts[v as usize]);
        (c[1][0] - c[0][0]) * (c[2][1] - c[0][1]) - (c[2][0] - c[0][0]) * (c[1][1] - c[0][1])
    }

    /// How far off the line a cut may land: it stays 1% of an edge from its ends, 5 mm, which is 0.0005 of UP here.
    const SLIVER: f32 = 1e-3;

    /// A foot along a slant (x + 0.6 y = 7): steep beyond it.
    const UP: fn(f32, f32) -> f32 = |x, y| 0.64 - 0.1 * (x + 0.6 * y - 7.0);

    #[test]
    fn at_a_slanted_foot_each_piece_lies_on_its_side_of_the_line_and_the_edge_runs_along_it() {
        // The faces as their slope cut them: in steps along the squares.
        let (mut g, mut ground, mut rock, mut paints) = tile(&|x, y| UP(x, y) < 0.64);
        let foot = Foot { origin: [5.0, 5.0, 0.0], reach: &|_, _| 0.0, up: &UP, gentle: 0.64, walkable: 0.64, paint: &|_, _| 3 };
        let before: f32 = ground.iter().chain(&rock).map(|&t| twice_area(&g, t)).sum();
        cut(&mut g, &mut ground, &mut rock, &mut paints, &foot);
        assert_eq!(paints.len(), rock.len());
        let after: f32 = ground.iter().chain(&rock).map(|&t| twice_area(&g, t)).sum();
        assert!((before - after).abs() < 1e-3, "the ground's area: {before} then {after}");
        assert!(ground.iter().chain(&rock).all(|&t| twice_area(&g, t) > 0.0), "a piece turned over or flat");
        for &t in &ground {
            let (x, y) = middle(&g, t);
            assert!(UP(x, y) >= 0.64 - SLIVER, "ground beyond the foot at ({x}, {y})");
        }
        for &t in &rock {
            let (x, y) = middle(&g, t);
            assert!(UP(x, y) < 0.64 + SLIVER, "rock before the foot at ({x}, {y})");
        }
        // Where ground meets rock, both ends of the side are on the line: no steps.
        let mut sides: HashMap<(u32, u32), (usize, usize)> = HashMap::new();
        for (list, k) in [(&ground, 0), (&rock, 1)] {
            for t in list {
                for e in 0..3 {
                    let (a, b) = (t[e].min(t[(e + 1) % 3]), t[e].max(t[(e + 1) % 3]));
                    let s = sides.entry((a, b)).or_default();
                    if k == 0 { s.0 += 1 } else { s.1 += 1 }
                }
            }
        }
        let edge: Vec<_> = sides.iter().filter(|(_, (gr, ro))| *gr > 0 && *ro > 0).map(|(&e, _)| e).collect();
        assert!(edge.len() > 20, "{} sides on the edge", edge.len());
        for (a, b) in edge {
            for v in [a, b] {
                let p = g.verts[v as usize];
                assert!((UP(p[0] + 5.0, p[1] + 5.0) - 0.64).abs() < SLIVER, "a side of the edge off the line at {p:?}");
            }
        }
        // Each side inside the tile has a face on both: no vertex in the middle of a side (it shows the sky through as specks).
        for (&(a, b), &(gr, ro)) in &sides {
            let on_border = [a, b].iter().all(|&v| {
                let p = g.verts[v as usize];
                [p[0], p[1]].iter().any(|c| (c.abs() - 5.0).abs() < 1e-4)
            }) && {
                let (p, q) = (g.verts[a as usize], g.verts[b as usize]);
                (p[0] - q[0]).abs() < 1e-4 || (p[1] - q[1]).abs() < 1e-4
            };
            assert!(on_border || gr + ro == 2, "side {a}-{b} has {} faces", gr + ro);
        }
        // The ground that turned steep took the steep faces' paint beside it.
        assert!(paints.iter().all(|&m| m == 7));
    }

    #[test]
    fn away_from_a_foot_the_faces_are_left_as_they_are() {
        let (mut g, mut ground, mut rock, mut paints) = tile(&|x, y| UP(x, y) < 0.64);
        let (g0, ground0, rock0, paints0) = (g.verts.clone(), ground.clone(), rock.clone(), paints.clone());
        let foot = Foot { origin: [5.0, 5.0, 0.0], reach: &|_, _| f32::INFINITY, up: &UP, gentle: 0.64, walkable: 0.64, paint: &|_, _| 3 };
        cut(&mut g, &mut ground, &mut rock, &mut paints, &foot);
        assert_eq!((g.verts, ground, rock, paints), (g0, ground0, rock0, paints0));
    }

    #[test]
    fn beside_a_foot_only_the_faces_near_it_are_cut() {
        // The foot runs only across the tile's south half: the north half keeps its steps.
        let (mut g, mut ground, mut rock, mut paints) = tile(&|x, y| UP(x, y) < 0.64);
        let rock_north = rock.iter().filter(|&&t| middle(&g, t).1 > 6.0).count();
        let foot = Foot {
            origin: [5.0, 5.0, 0.0],
            reach: &|_, y| if y < 4.0 { 0.0 } else { f32::INFINITY },
            up: &UP,
            gentle: 0.64,
            walkable: 0.64,
            paint: &|_, _| 3,
        };
        cut(&mut g, &mut ground, &mut rock, &mut paints, &foot);
        assert_eq!(rock.iter().filter(|&&t| middle(&g, t).1 > 6.0).count(), rock_north);
        let south_off = ground.iter().filter(|&&t| middle(&g, t).1 < 3.0 && UP(middle(&g, t).0, middle(&g, t).1) < 0.64 - SLIVER).count();
        assert_eq!(south_off, 0, "ground before the foot in the south half");
    }
}
