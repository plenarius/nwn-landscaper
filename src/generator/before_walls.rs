// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Steep ground that stands before an import's own walls. A rebuilt tile draws the original's cliffs, and the ground's slope behind
//! them to fill what they leave open. The ground is a grid, so its slope runs up to a square before the original's foot or face:
//! there it was drawn as slabs over the cliff, and over a cave's mouth. Such pieces go, and the ground they rose from runs on level
//! to the wall's foot. A piece of slope with one of the original's walls a little further behind it takes that wall's texture: the
//! dark at the back of a cave, whose own faces can reach past the tile's edge and be cut off there.

use super::Grid;

/// How far before a wall (m) a piece of slope is hidden by it: a square of the grid across its diagonal, about.
const REACH: f32 = 0.9;
/// How far behind a piece of slope that stays (m) a wall still gives it its texture.
const LIKE: f32 = 2.0;
/// How far outward of a piece its wall is looked for (m), so a piece that lies in the wall counts as before it.
const OUT: f32 = 0.05;
/// How far inside the area a wall must be to hide slope (m): a piece's own size, so none goes that the wall covers only in part.
const INSIDE: f32 = 0.15;
/// Pieces a side a slope's face is cut into where some of it is before a wall.
const CUTS: usize = 6;

/// A wall's face near a tile: its corners in the area's metres, its front the side that is seen, and its texture's number.
pub(super) type Wall = ([[f32; 3]; 3], usize);

/// What the cut gives beside the slope it leaves.
#[derive(Default)]
pub(super) struct Cut {
    /// Level ground in place of the slope that went.
    pub(super) floor: Vec<[u32; 3]>,
    /// Slope to draw in a wall's texture.
    pub(super) like: std::collections::BTreeMap<usize, Vec<[u32; 3]>>,
}

/// The near corner and the far one of what is drawn (area metres): the area. What a wall has outside it is cut off.
pub(super) type Drawn = [[f32; 2]; 2];

/// What a piece of slope comes to.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Gone,
    Like(usize),
    Stays,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How far from `o` along `d` the front of the nearest of `walls` lies, and its texture.
fn meets(walls: &[&Wall], o: [f32; 3], d: [f32; 3]) -> Option<(f32, usize)> {
    let hits = walls.iter().filter_map(|(t, texture)| {
        let (e1, e2) = (sub(t[1], t[0]), sub(t[2], t[0]));
        if dot(cross(e1, e2), d) >= 0.0 {
            return None;
        }
        let p = cross(d, e2);
        let det = dot(e1, p);
        if det.abs() < 1e-9 {
            return None;
        }
        let s = sub(o, t[0]);
        let q = cross(s, e1);
        let (u, v, at) = (dot(s, p) / det, dot(d, q) / det, dot(e2, q) / det);
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && at >= 0.0).then_some((at, *texture))
    });
    hits.min_by(|a, b| a.0.total_cmp(&b.0))
}

/// Takes the pieces of `rock` (faces of `g`, its vertices about `origin`; `paints`: the texture of each) that stand before `walls`
/// out, and gives the level ground to put in their place: faces of `g`, from each face that rose from one of `ground`. `own`: whether
/// a face (its corners, its paint) is drawn in the import's cliff texture, not a paint of the user's: only then does it take a wall's.
pub(super) fn cut(
    g: &mut Grid,
    ground: &[[u32; 3]],
    rock: &mut Vec<[u32; 3]>,
    mut paints: Option<&mut Vec<u8>>,
    origin: [f32; 3],
    walls: &[Wall],
    drawn: Drawn,
    own: &dyn Fn([[f32; 3]; 3], Option<u8>) -> bool,
) -> Cut {
    let mut made = Cut::default();
    if walls.is_empty() || rock.is_empty() {
        return made;
    }
    let level: std::collections::HashSet<u32> = ground.iter().flatten().copied().collect();
    let (mut kept, mut kept_paints) = (Vec::new(), Vec::new());
    for (k, &t) in rock.iter().enumerate() {
        let paint = paints.as_ref().and_then(|p| p.get(k).copied());
        let c = t.map(|v| g.verts[v as usize]);
        let n = cross(sub(c[1], c[0]), sub(c[2], c[0]));
        let across = n[0].hypot(n[1]);
        let near: Vec<&Wall> = walls
            .iter()
            .filter(|(w, _)| {
                (0..3).all(|a| {
                    let of = |t: &[[f32; 3]; 3], o: f32| {
                        (t.iter().map(|v| v[a] + o).fold(f32::MAX, f32::min), t.iter().map(|v| v[a] + o).fold(f32::MIN, f32::max))
                    };
                    let ((lo, hi), (from, to)) = (of(&c, origin[a]), of(w, 0.0));
                    from <= hi + LIKE && to >= lo - LIKE
                })
            })
            .collect();
        let mut put = |t: [u32; 3], fate: Fate| match fate {
            Fate::Gone => {}
            Fate::Like(texture) => made.like.entry(texture).or_default().push(t),
            Fate::Stays => {
                kept.push(t);
                kept_paints.extend(paint);
            }
        };
        if near.is_empty() || across < 1e-6 {
            put(t, Fate::Stays);
            continue;
        }
        let own = own(c, paint);
        let out = [n[0] / across, n[1] / across, 0.0];
        let at = |i: usize, j: usize| -> [f32; 3] {
            let (u, v) = (i as f32 / CUTS as f32, j as f32 / CUTS as f32);
            std::array::from_fn(|a| c[0][a] + (c[1][a] - c[0][a]) * u + (c[2][a] - c[0][a]) * v)
        };
        let mut pieces = Vec::with_capacity(CUTS * CUTS);
        for i in 0..CUTS {
            for j in 0..CUTS - i {
                pieces.push([(i, j), (i + 1, j), (i, j + 1)]);
                if i + j + 2 <= CUTS {
                    pieces.push([(i + 1, j), (i + 1, j + 1), (i, j + 1)]);
                }
            }
        }
        let inside = |o: [f32; 3], far: f32| {
            (0..2).all(|a| {
                let at = o[a] - out[a] * far;
                at > drawn[0][a] + INSIDE && at < drawn[1][a] - INSIDE
            })
        };
        let fate = |p: &[(usize, usize); 3]| {
            let q = p.map(|(i, j)| at(i, j));
            let middle: [f32; 3] = std::array::from_fn(|a| (q[0][a] + q[1][a] + q[2][a]) / 3.0 + origin[a] + out[a] * OUT);
            let back = [-out[0], -out[1], 0.0];
            let hidden = |o: [f32; 3]| meets(&near, o, back).is_some_and(|(far, _)| far <= REACH + OUT && inside(o, far));
            // (all of it: one the wall covers in part would leave a hole)
            let corner = |c: [f32; 3]| std::array::from_fn(|a| middle[a] + (c[a] + origin[a] + out[a] * OUT - middle[a]) * 0.9);
            if hidden(middle) && q.iter().all(|&c| hidden(corner(c))) {
                return Fate::Gone;
            }
            match meets(&near, middle, back) {
                Some((far, texture)) if own && far <= LIKE + OUT => Fate::Like(texture),
                _ => Fate::Stays,
            }
        };
        let mut fates: Vec<Fate> = pieces.iter().map(fate).collect();
        // (one texture for all that stays of a face: by the piece, the two met in teeth as tall as the slope. Its lower half says
        // which, as a cave's roof hides the upper.)
        let half = (c.iter().map(|v| v[2]).fold(f32::MAX, f32::min) + c.iter().map(|v| v[2]).fold(f32::MIN, f32::max)) / 2.0;
        let mut count = std::collections::BTreeMap::<usize, usize>::new();
        for (p, f) in pieces.iter().zip(&fates) {
            if let Fate::Like(texture) = f {
                let low = p.iter().map(|&(i, j)| at(i, j)[2]).sum::<f32>() / 3.0 < half;
                *count.entry(*texture).or_default() += if low { 1000 } else { 1 };
            }
        }
        if let Some((&texture, _)) = count.iter().max_by_key(|(_, n)| **n) {
            for f in fates.iter_mut().filter(|f| **f != Fate::Gone) {
                *f = Fate::Like(texture);
            }
        }
        // (whole where all of it comes to the same)
        if fates[0] != Fate::Gone && fates.iter().all(|f| *f == fates[0]) {
            put(t, fates[0]);
            continue;
        }
        let mut points = std::collections::HashMap::from([((0, 0), t[0]), ((CUTS, 0), t[1]), ((0, CUTS), t[2])]);
        for (p, &fate) in pieces.iter().zip(&fates).filter(|(_, f)| **f != Fate::Gone) {
            let piece = p.map(|(i, j)| {
                *points.entry((i, j)).or_insert_with(|| {
                    g.verts.push(at(i, j));
                    (g.verts.len() - 1) as u32
                })
            });
            put(piece, fate);
        }
        if !fates.contains(&Fate::Gone) {
            continue;
        }
        let foot = c.iter().map(|v| v[2]).fold(f32::MAX, f32::min);
        if t.iter().any(|&v| level.contains(&v) && g.verts[v as usize][2] - foot < 0.01) {
            made.floor.push(t.map(|v| {
                let [x, y, z] = g.verts[v as usize];
                if z - foot < 0.01 {
                    return v;
                }
                g.verts.push([x, y, foot]);
                (g.verts.len() - 1) as u32
            }));
        }
    }
    *rock = kept;
    if let Some(p) = paints.as_mut() {
        **p = kept_paints;
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Drawn = [[-9.0; 2], [9.0; 2]];

    /// Level ground at 0 west of x = 0, a slope of a square up to 4 m at x = 0.5, 1 m wide.
    fn bank() -> (Grid, Vec<[u32; 3]>, Vec<[u32; 3]>) {
        let verts = [-0.5, 0.0, 0.5].iter().flat_map(|&x| [0.0, 1.0].map(|y| [x, y, if x > 0.0 { 4.0 } else { 0.0 }])).collect();
        let square = |a: u32| [[a, a + 2, a + 3], [a, a + 3, a + 1]];
        (Grid { verts, tris: Vec::new() }, square(0).to_vec(), square(2).to_vec())
    }

    /// An upright wall at `x`, from the ground to `top`, seen from the west.
    fn wall(x: f32, top: f32) -> [Wall; 2] {
        let v = |y: f32, z: f32| [x, y, z];
        [[v(-1.0, -1.0), v(2.0, top), v(2.0, -1.0)], [v(-1.0, -1.0), v(-1.0, top), v(2.0, top)]].map(|t| (t, 7))
    }

    fn area(g: &Grid, faces: &[[u32; 3]]) -> f32 {
        faces
            .iter()
            .map(|t| {
                let c = t.map(|v| g.verts[v as usize]);
                let n = cross(sub(c[1], c[0]), sub(c[2], c[0]));
                dot(n, n).sqrt() / 2.0
            })
            .sum()
    }

    #[test]
    fn a_slope_before_a_wall_goes_and_the_ground_runs_on_to_its_foot() {
        let (mut g, ground, mut rock) = bank();
        let whole = area(&g, &rock);
        let mut paints = vec![3, 3];
        // The wall in the middle of the slope's square: the slope's lower half is before it, its upper half behind.
        let floor = cut(&mut g, &ground, &mut rock, Some(&mut paints), [0.0; 3], &wall(0.25, 5.0), ALL, &|_, _| false).floor;
        let left = area(&g, &rock) / whole;
        assert!((0.35..0.6).contains(&left), "{left}");
        let middle = |t: &[u32; 3]| t.iter().map(|&v| g.verts[v as usize][0]).sum::<f32>() / 3.0;
        assert!(rock.iter().all(|t| middle(t) > 0.15), "none before the wall");
        assert_eq!((paints.len(), paints.iter().all(|&p| p == 3)), (rock.len(), true));
        assert!(floor.iter().flatten().all(|&v| g.verts[v as usize][2] == 0.0));
        assert!((area(&g, &floor) - 0.5).abs() < 1e-3, "level under the whole square");
        assert!(floor.iter().all(|t| super::super::face_normal(t.map(|v| g.verts[v as usize]))[2] > 0.0), "seen from above");
    }

    #[test]
    fn a_slope_no_wall_stands_behind_is_left_as_it_was() {
        // None there, one far off, one low (the slope over it stays), one seen from the other side.
        let was = bank().2;
        let turned = wall(0.25, 5.0).map(|([a, b, c], t)| ([a, c, b], t));
        for walls in [&[][..], &wall(3.0, 5.0), &turned] {
            let (mut g, ground, mut rock) = bank();
            let made = cut(&mut g, &ground, &mut rock, None, [0.0; 3], walls, ALL, &|_, _| true);
            assert!(made.floor.is_empty() && made.like.is_empty());
            assert_eq!(rock, was);
        }
        let (mut g, ground, mut rock) = bank();
        cut(&mut g, &ground, &mut rock, None, [0.0; 3], &wall(0.45, 1.0), ALL, &|_, _| false);
        let low = rock.iter().flatten().map(|&v| g.verts[v as usize][2]).fold(f32::MAX, f32::min);
        assert!((0.4..1.5).contains(&low), "{low}");
    }

    #[test]
    fn a_slope_with_a_wall_further_behind_takes_its_texture_unless_it_was_painted() {
        for own in [true, false] {
            let (mut g, ground, mut rock) = bank();
            let whole = rock.clone();
            let made = cut(&mut g, &ground, &mut rock, None, [0.0; 3], &wall(1.6, 5.0), ALL, &|_, _| own);
            assert!(made.floor.is_empty());
            let like = made.like.get(&7).cloned().unwrap_or_default();
            assert_eq!((like, rock), if own { (whole, Vec::new()) } else { (Vec::new(), whole) });
        }
    }

    #[test]
    fn a_wall_past_the_areas_edge_hides_nothing_but_gives_its_texture() {
        let (mut g, ground, mut rock) = bank();
        let whole = rock.clone();
        let made = cut(&mut g, &ground, &mut rock, None, [0.0; 3], &wall(0.6, 5.0), [[-9.0; 2], [0.5, 9.0]], &|_, _| true);
        assert!(made.floor.is_empty() && rock.is_empty());
        assert_eq!(made.like.get(&7), Some(&whole));
    }
}
