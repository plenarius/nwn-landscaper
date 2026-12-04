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
    /// How many of the six faces that meet at area point (x, y), a point of the grid, are steeper than a limit
    /// ([`FaceSlope::steep_round`]). A point with no more than half of them steep is on the foot, and the line passes through
    /// it: along a straight foot the rock ends at its edge, not past it, and across steps it cuts only their corners.
    pub(super) steep_round: &'a dyn Fn(f32, f32, f32) -> usize,
    /// The paint steep ground takes at area point (x, y) when no steep face beside it gives one.
    pub(super) paint: &'a dyn Fn(f32, f32) -> u8,
}

/// The faces' own slope: at each point of the grid, the up part of the normal of the steepest of the six faces that meet there;
/// between them, blended bilinearly. Ground turns steep only where it crosses the limit, so the line keeps outside every steep
/// face ([`Foot::steep_round`] then pulls it back onto a straight foot).
pub(super) struct FaceSlope<'a> {
    step: f32,
    /// The mesh's vertex for an area point ([`super::render_point`]).
    point: &'a dyn Fn(f32, f32) -> [f32; 3],
    at: std::cell::RefCell<HashMap<(i64, i64), [f32; 6]>>,
}

impl<'a> FaceSlope<'a> {
    pub(super) fn new(step: f32, point: &'a dyn Fn(f32, f32) -> [f32; 3]) -> Self {
        FaceSlope { step, point, at: Default::default() }
    }

    /// The up part of the six faces that meet at grid point (i, j).
    fn round(&self, i: i64, j: i64) -> [f32; 6] {
        if let Some(&u) = self.at.borrow().get(&(i, j)) {
            return u;
        }
        let p = |a: i64, b: i64| (self.point)(a as f32 * self.step, b as f32 * self.step);
        let up = |t: [[f32; 3]; 3]| {
            let n = super::face_normal(t);
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len > 0.0 { n[2] / len } else { 1.0 }
        };
        let (a, b) = (i - 1, j - 1);
        let u = [
            up([p(a, b), p(i, b), p(i, j)]),
            up([p(a, b), p(i, j), p(a, j)]),
            up([p(i, b), p(i + 1, j), p(i, j)]),
            up([p(a, j), p(i, j), p(i, j + 1)]),
            up([p(i, j), p(i + 1, j), p(i + 1, j + 1)]),
            up([p(i, j), p(i + 1, j + 1), p(i, j + 1)]),
        ];
        self.at.borrow_mut().insert((i, j), u);
        u
    }

    fn vertex(&self, i: i64, j: i64) -> f32 {
        self.round(i, j).into_iter().fold(f32::INFINITY, f32::min)
    }

    /// How many of the six faces that meet at the grid point nearest (x, y) are steeper than `limit`.
    pub(super) fn steep_round(&self, x: f32, y: f32, limit: f32) -> usize {
        let (i, j) = ((x / self.step).round() as i64, (y / self.step).round() as i64);
        self.round(i, j).iter().filter(|&&u| u < limit).count()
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
/// the ground turns too steep to walk: a piece of ground on the steep side turns steep, taking the paint of a steep face it
/// touches; a steep face is cut only so its edges meet the ground's, and stays steep. Faces away from a foot are left as they are.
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
    // How far each vertex is above the walkable limit: 0 on the foot ([`Foot::steep_round`]), where the line passes through it;
    // else never on it, so a cut lands between two ends, not on one.
    let mut side: HashMap<u32, f32> = HashMap::new();
    let mut lead = |g: &Grid, v: u32| {
        *side.entry(v).or_insert_with(|| {
            let (x, y) = area(g.verts[v as usize]);
            let d = ((foot.reach)(x, y) / REACH).clamp(0.0, 1.0);
            let limit = foot.gentle + d * (foot.walkable - foot.gentle);
            let s = (foot.up)(x, y) - limit;
            if s < 0.0 && (foot.steep_round)(x, y, limit) <= 3 {
                0.0
            } else if s.abs() < 1e-5 {
                1e-5
            } else {
                s
            }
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
            if s[e] * s[(e + 1) % 3] >= 0.0 || !(is_near(g, a) || is_near(g, b)) {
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
            // (a steep face stays steep, all of it: only ground turns steep here, so no face loses its rock to the cut)
            if !steep && was.is_none() {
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
            // Across the line from a corner on it: in two at the cut.
            None if (0..3).any(|e| mid[e].is_some() && s[(e + 2) % 3] == 0.0) => {
                let e = (0..3).find(|&e| mid[e].is_some()).unwrap_or_default();
                let (a, b, c, m) = (t[e], t[(e + 1) % 3], t[(e + 2) % 3], mid[e].unwrap_or_default());
                put(g, [a, m, c], s[e] < 0.0);
                put(g, [m, b, c], s[(e + 1) % 3] < 0.0);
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
            // Whole: beside a foot, by its side (all its corners on one, or on the line); elsewhere as it was drawn.
            None => put(g, t, if in_zone && s.iter().any(|&v| v != 0.0) { s.iter().any(|&v| v < 0.0) } else { was.is_some() }),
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

    fn up_of(c: [[f32; 3]; 3]) -> f32 {
        let n = super::super::face_normal(c);
        n[2] / (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
    }

    /// A tile's grid as [`super::super::grid`] makes it over ground of height `h` (area metres; the tile's middle at 5, 5), its
    /// faces steep or walkable by their own slope, as the export draws them.
    fn tile(h: &dyn Fn(f32, f32) -> f32) -> (Grid, Vec<[u32; 3]>, Vec<[u32; 3]>, Vec<u8>) {
        let at = |i: u32, j: u32| j * (N + 1) + i;
        let verts = (0..=N)
            .flat_map(|j| (0..=N).map(move |i| (i as f32 * STEP, j as f32 * STEP)))
            .map(|(x, y)| [x - 5.0, y - 5.0, h(x, y)])
            .collect();
        let g = Grid { verts, tris: Vec::new() };
        let (mut ground, mut rock) = (Vec::new(), Vec::new());
        for j in 0..N {
            for i in 0..N {
                for t in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                    if up_of(t.map(|v| g.verts[v as usize])) < 0.64 { rock.push(t) } else { ground.push(t) }
                }
            }
        }
        let paints = vec![7; rock.len()];
        (g, ground, rock, paints)
    }

    /// The faces of `h`'s tile cut beside a foot everywhere (`reach` 0: the limit is the foot's gentle one, as at the foot).
    fn cut_beside_a_foot(h: &dyn Fn(f32, f32) -> f32) -> (Grid, Vec<[u32; 3]>, Vec<[u32; 3]>, Vec<u8>) {
        let (mut g, mut ground, mut rock, mut paints) = tile(h);
        let point = |x: f32, y: f32| [x, y, h(x, y)];
        let slope = FaceSlope::new(STEP, &point);
        let foot = Foot {
            origin: [5.0, 5.0, 0.0],
            reach: &|_, _| 0.0,
            up: &|x, y| slope.up(x, y),
            gentle: 0.766,
            walkable: 0.64,
            steep_round: &|x, y, limit| slope.steep_round(x, y, limit),
            paint: &|_, _| 3,
        };
        cut(&mut g, &mut ground, &mut rock, &mut paints, &foot);
        assert_eq!(paints.len(), rock.len());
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

    /// The faces with two or more sides where ground meets rock, bigger than a sliver: a tooth's tip (faces-map.py's spikes).
    fn teeth(g: &Grid, ground: &[[u32; 3]], rock: &[[u32; 3]]) -> usize {
        let key = |v: u32| {
            let p = g.verts[v as usize];
            ((p[0] * 1e4).round() as i64, (p[1] * 1e4).round() as i64)
        };
        let mut sides: HashMap<(Key, Key), [usize; 2]> = HashMap::new();
        let side = |t: &[u32; 3], e: usize| {
            let (a, b) = (key(t[e]), key(t[(e + 1) % 3]));
            (a.min(b), a.max(b))
        };
        for (list, k) in [(ground, 0), (rock, 1)] {
            for t in list {
                for e in 0..3 {
                    sides.entry(side(t, e)).or_default()[k] += 1;
                }
            }
        }
        [(ground, 1), (rock, 0)]
            .iter()
            .flat_map(|&(list, other)| list.iter().map(move |t| (t, other)))
            .filter(|&(t, other)| twice_area(g, *t) >= 0.02 && (0..3).filter(|&e| sides[&side(t, e)][other] > 0).count() >= 2)
            .count()
    }

    /// A cliff rising from flat ground along a slant (x + 0.6 y = 7): the faces across its foot step from square to square.
    fn slanted(x: f32, y: f32) -> f32 {
        4.0 * (x + 0.6 * y - 7.0).max(0.0)
    }

    #[test]
    fn at_a_slanted_foot_the_rock_keeps_every_steep_face_and_ends_without_teeth() {
        let (g0, _, rock0, _) = tile(&slanted);
        let rock_before: f32 = rock0.iter().map(|&t| twice_area(&g0, t)).sum();
        let (g, ground, rock, paints) = cut_beside_a_foot(&slanted);
        // No face loses its rock: every piece drawn as ground is walkable (else grass up the face, a bay in its foot).
        for &t in &ground {
            let up = up_of(t.map(|v| g.verts[v as usize]));
            assert!(up >= 0.64, "a steep piece drawn as ground at {:?} (up {up})", middle(&g, t));
        }
        let rock_after: f32 = rock.iter().map(|&t| twice_area(&g, t)).sum();
        assert!(rock_after >= rock_before - 1e-3, "rock {rock_before} then {rock_after}");
        assert_eq!(teeth(&g, &ground, &rock), 0, "teeth along the foot");
        // The rock fills the steps' corners, and reaches onto the flat little further than their tips (a fill's cut lands between
        // a tip and the next point of the mesh).
        let past = |g: &Grid, rock: &[[u32; 3]]| {
            rock.iter()
                .flatten()
                .map(|&v| {
                    let p = g.verts[v as usize];
                    (7.0 - (p[0] + 5.0) - 0.6 * (p[1] + 5.0)) / 1.36f32.sqrt()
                })
                .fold(f32::MIN, f32::max)
        };
        assert!(past(&g, &rock) <= past(&g0, &rock0) + 0.1, "rock {} m onto the flat, the steps {}", past(&g, &rock), past(&g0, &rock0));
        assert!(paints.iter().all(|&m| m == 7), "the ground that turned steep took the steep faces' paint");
    }

    #[test]
    fn along_a_straight_foot_the_rock_ends_at_it() {
        // A cliff rising from x = 6, along the mesh's squares: nothing to smooth, and no rock onto the flat.
        let cliff = |x: f32, _: f32| 4.0 * (x - 6.0).max(0.0);
        let (_, ground0, rock0, _) = tile(&cliff);
        let (g, ground, rock, _) = cut_beside_a_foot(&cliff);
        assert_eq!((ground.len(), rock.len()), (ground0.len(), rock0.len()));
        assert!(rock.iter().all(|&t| middle(&g, t).0 > 6.0), "rock onto the flat");
    }

    #[test]
    fn beside_a_foot_a_face_near_50_degrees_keeps_its_rock_and_one_near_45_turns_steep() {
        // Flat, then 45 degrees from x = 3, then 52 from x = 6: walkable, then the lower slope the foot rule leaves the face's.
        let slopes = |x: f32, _: f32| (x - 3.0).clamp(0.0, 3.0) + 1.28 * (x - 6.0).max(0.0);
        let (g, ground, rock, _) = cut_beside_a_foot(&slopes);
        for &t in &ground {
            assert!(middle(&g, t).0 < 3.0, "ground on the slope at {:?}", middle(&g, t));
        }
        for &t in &rock {
            assert!(middle(&g, t).0 > 3.0, "rock on the flat at {:?}", middle(&g, t));
        }
        let rock_area: f32 = rock.iter().map(|&t| twice_area(&g, t)).sum();
        assert!((rock_area - 2.0 * 7.0 * 10.0).abs() < 1e-2, "the slope's rock: {rock_area} of {}", 2.0 * 7.0 * 10.0);
    }

    #[test]
    fn away_from_a_foot_the_faces_are_left_as_they_are() {
        let (mut g, mut ground, mut rock, mut paints) = tile(&slanted);
        let (g0, ground0, rock0, paints0) = (g.verts.clone(), ground.clone(), rock.clone(), paints.clone());
        let point = |x: f32, y: f32| [x, y, slanted(x, y)];
        let slope = FaceSlope::new(STEP, &point);
        let foot = Foot {
            origin: [5.0, 5.0, 0.0],
            reach: &|_, _| f32::INFINITY,
            up: &|x, y| slope.up(x, y),
            gentle: 0.766,
            walkable: 0.64,
            steep_round: &|x, y, limit| slope.steep_round(x, y, limit),
            paint: &|_, _| 3,
        };
        cut(&mut g, &mut ground, &mut rock, &mut paints, &foot);
        assert_eq!((g.verts, ground, rock, paints), (g0, ground0, rock0, paints0));
    }

    #[test]
    fn beside_a_foot_only_the_faces_near_it_are_cut() {
        // The foot runs only across the tile's south half: the north half keeps its steps.
        let (mut g, mut ground, mut rock, mut paints) = tile(&slanted);
        let north = |g: &Grid, list: &[[u32; 3]]| list.iter().filter(|&&t| middle(g, t).1 > 6.0).count();
        let (ground_north, rock_north) = (north(&g, &ground), north(&g, &rock));
        let point = |x: f32, y: f32| [x, y, slanted(x, y)];
        let slope = FaceSlope::new(STEP, &point);
        let foot = Foot {
            origin: [5.0, 5.0, 0.0],
            reach: &|_, y| if y < 4.0 { 0.0 } else { f32::INFINITY },
            up: &|x, y| slope.up(x, y),
            gentle: 0.766,
            walkable: 0.64,
            steep_round: &|x, y, limit| slope.steep_round(x, y, limit),
            paint: &|_, _| 3,
        };
        cut(&mut g, &mut ground, &mut rock, &mut paints, &foot);
        assert_eq!((north(&g, &ground), north(&g, &rock)), (ground_north, rock_north));
        let south: Vec<_> = ground.iter().filter(|&&t| middle(&g, t).1 < 3.0).copied().collect();
        let south_rock: Vec<_> = rock.iter().filter(|&&t| middle(&g, t).1 < 3.0).copied().collect();
        assert_eq!(teeth(&g, &south, &south_rock), 0, "teeth in the south half");
    }
}
