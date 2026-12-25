// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Cave and crypt mouths, and doors under a balcony: a tile's doorway with a floor behind or round it that runs under ground
//! people walk on. The ground holds one height a spot, the upper one's, so it stood up at the door like a curtain and hid it. Here
//! the ground goes down to the lower floor, and what is over it becomes part of the tile's fixed object.

use std::collections::VecDeque;

use glam::Vec3;

use super::picture::raster;
use super::{Face, PICTURE, SPACING, STEEP_NZ, TILE, WalkFace};

/// How far from its doorway a hollow may begin (m).
const BEGINS: f32 = 3.0;
/// The least headroom of a hollow (m): less is a ledge or a boulder's foot.
const HEADROOM: f32 = 1.5;
/// How far a hollow's floor may lie from its doorway's height (m).
const LEVEL: f32 = 1.5;
/// Pixels a height sample.
const PER: usize = (PICTURE as f32 / TILE * SPACING) as usize;
/// How much further than its floor a hollow is opened, in pixels: the slope up starts at the last whole sample in it, and its
/// walls lean back.
const MARGIN: usize = 2 * PER;
/// How far the hill over a hollow stands off the ground it overlaps (m), so the two don't flicker.
const LIFT: f32 = 0.02;
/// Height samples a tile's side.
const SAMPLES: usize = PICTURE as usize / PER;

/// A tile's opened mouths.
pub(super) struct Mouths {
    /// The ground as it was, the hill's.
    pub top: Vec<f32>,
    /// The hill over the hollow, and the hollow's roof: faces the ground no longer is.
    pub roof: Vec<Face>,
    /// The hollow's floor where the original doesn't let anyone walk (metres about the tile's middle).
    pub floor: Vec<[[f32; 2]; 3]>,
}

fn px(v: f32) -> f32 {
    (v + TILE / 2.0) / TILE * PICTURE as f32
}

/// Opens the mouths at doorways `doors` in `ground` (a tile's heights by picture pixel), its model `faces` and the walkmesh faces
/// the game walks `walk`. None: there are none.
pub(super) fn open(ground: &mut [f32], faces: &[&Face], walk: &[&WalkFace], doors: &[Vec3]) -> Option<Mouths> {
    let s = PICTURE as usize;
    if doors.is_empty() {
        return None;
    }
    // The model's lowest floor under each pixel.
    let mut floor = vec![f32::NAN; s * s];
    for f in faces {
        let n = (f.p[1] - f.p[0]).cross(f.p[2] - f.p[0]);
        if n.length() < 1e-6 || n.z / n.length() < STEEP_NZ {
            continue;
        }
        raster(f.p.map(|v| Vec3::new(px(v.x), px(v.y), v.z)), s, |i, j, b| {
            let z = b[0] * f.p[0].z + b[1] * f.p[1].z + b[2] * f.p[2].z;
            let k = j * s + i;
            if floor[k].is_nan() || z < floor[k] {
                floor[k] = z;
            }
        });
    }
    // (The tile's edges keep their heights: its neighbours share them.)
    let inner = |i: usize, j: usize| (PER..=s - PER).contains(&i) && (PER..=s - PER).contains(&j);
    let mut low = vec![f32::NAN; s * s];
    let mut edge = VecDeque::new();
    for d in doors {
        let away = |i: usize, j: usize| ((i as f32 + 0.5 - px(d.x)).hypot(j as f32 + 0.5 - px(d.y))) / px(1.0 - TILE / 2.0);
        let hollow = |i: usize, j: usize| {
            let k = j * s + i;
            inner(i, j) && ground[k] - floor[k] >= HEADROOM && (floor[k] - d.z).abs() <= LEVEL
        };
        let mut next: Vec<usize> = (0..s * s).filter(|k| away(k % s, k / s) <= BEGINS && hollow(k % s, k / s)).collect();
        while let Some(k) = next.pop() {
            if !low[k].is_nan() {
                continue;
            }
            low[k] = floor[k];
            edge.push_back((k, 0));
            let (i, j) = (k % s, k / s);
            for (i, j) in [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)] {
                if low[j * s + i].is_nan() && hollow(i, j) {
                    next.push(j * s + i);
                }
            }
        }
    }
    if edge.is_empty() {
        return None;
    }
    // Further in all round, so the slope back up to the hill stands behind the hollow's own walls.
    while let Some((k, n)) = edge.pop_front() {
        if n > MARGIN {
            continue;
        }
        let (i, j) = (k % s, k / s);
        for (i, j) in [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)] {
            let to = j * s + i;
            if inner(i, j) && low[to].is_nan() && ground[to] > low[k] {
                low[to] = low[k];
                edge.push_back((to, n + 1));
            }
        }
    }
    let top = ground.to_vec();
    for (g, z) in ground.iter_mut().zip(&low) {
        if !z.is_nan() {
            *g = *z;
        }
    }
    // Where the original walks at the lower floor.
    let mut walked = vec![false; s * s];
    for f in walk {
        raster(f.p.map(|v| Vec3::new(px(v.x), px(v.y), v.z)), s, |i, j, b| {
            let z = b[0] * f.p[0].z + b[1] * f.p[1].z + b[2] * f.p[2].z;
            let k = j * s + i;
            walked[k] |= (z - ground[k]).abs() <= HEADROOM / 2.0;
        });
    }
    // The squares between samples that a lowered one is a corner of are blocked where nobody walked. (The slope back up round them
    // is too steep to walk as it is.)
    let lowered = |i: usize, j: usize| i < SAMPLES && j < SAMPLES && !low[j * PER * s + i * PER].is_nan();
    let open = |i: usize, j: usize| lowered(i, j) || lowered(i + 1, j) || lowered(i, j + 1) || lowered(i + 1, j + 1);
    let at = |n: usize| n as f32 * SPACING - TILE / 2.0;
    let mut blocked = Vec::new();
    for (i, j) in (0..SAMPLES * SAMPLES).map(|k| (k % SAMPLES, k / SAMPLES)).filter(|&(i, j)| open(i, j)) {
        let middle = (j * PER + PER / 2) * s + i * PER + PER / 2;
        if !low[middle].is_nan() && !walked[middle] {
            let [x0, y0, x1, y1] = [at(i), at(j), at(i + 1), at(j + 1)];
            blocked.extend([[[x0, y0], [x1, y0], [x1, y1]], [[x0, y0], [x1, y1], [x0, y1]]]);
        }
    }
    // What is over them, and a square more all round: the ground's edge there dips and darkens. In runs along each row.
    let covered = |i: usize, j: usize| {
        (j.saturating_sub(1)..=(j + 1).min(SAMPLES - 1)).any(|j| (i.saturating_sub(1)..=(i + 1).min(SAMPLES - 1)).any(|i| open(i, j)))
    };
    let door = doors.iter().map(|d| d.z).fold(f32::MAX, f32::min);
    // (The faces told to be the ground's, by the same measure: a lip hangs over ground that is low right under it. Steep faces are the
    // tile's object's already.)
    let lying: Vec<&Face> = faces
        .iter()
        .copied()
        .filter(|f| {
            let n = (f.p[1] - f.p[0]).cross(f.p[2] - f.p[0]);
            let c = (f.p[0] + f.p[1] + f.p[2]) / 3.0;
            n.length() >= 1e-6 && (n.z / n.length()).abs() >= STEEP_NZ && c.z <= super::ground_about(&top, c).1 + super::ON_GROUND
        })
        .collect();
    let mut roof = Vec::new();
    for j in 0..SAMPLES {
        let mut i = 0;
        while i < SAMPLES {
            let from = i;
            while i < SAMPLES && covered(i, j) {
                i += 1;
            }
            if i == from {
                i += 1;
                continue;
            }
            for f in &lying {
                let n = (f.p[1] - f.p[0]).cross(f.p[2] - f.p[0]);
                let lift = Vec3::new(0.0, 0.0, if n.z > 0.0 { LIFT } else { 0.0 });
                for part in clip(f, [at(from), at(j), at(i), at(j + 1)]) {
                    let c = (part.p[0] + part.p[1] + part.p[2]) / 3.0;
                    if c.z >= door + HEADROOM / 2.0 {
                        roof.push(Face { p: part.p.map(|v| v + lift), ..part });
                    }
                }
            }
        }
    }
    Some(Mouths { top, roof, floor: blocked })
}

/// The part of face `f` inside box `b` (x0, y0, x1, y1), as triangles.
fn clip(f: &Face, b: [f32; 4]) -> Vec<Face> {
    let mut poly: Vec<(Vec3, [f32; 2])> = f.p.iter().copied().zip(f.uv).collect();
    let inside: [&dyn Fn(Vec3) -> f32; 4] = [&|p| p.x - b[0], &|p| p.y - b[1], &|p| b[2] - p.x, &|p| b[3] - p.y];
    for side in inside {
        let mut kept = Vec::with_capacity(poly.len() + 1);
        for (k, &(p, uv)) in poly.iter().enumerate() {
            let (q, quv) = poly[(k + 1) % poly.len()];
            let (d, e) = (side(p), side(q));
            if d >= 0.0 {
                kept.push((p, uv));
            }
            if (d >= 0.0) != (e >= 0.0) {
                let t = d / (d - e);
                kept.push((p.lerp(q, t), [uv[0] + (quv[0] - uv[0]) * t, uv[1] + (quv[1] - uv[1]) * t]));
            }
        }
        poly = kept;
    }
    (2..poly.len())
        .map(|k| Face { p: [poly[0].0, poly[k - 1].0, poly[k].0], uv: [poly[0].1, poly[k - 1].1, poly[k].1], ..f.clone() })
        .filter(|f| (f.p[1] - f.p[0]).cross(f.p[2] - f.p[0]).length() > 1e-4)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An upright-facing rectangle at height `z`, as two faces.
    fn slab([x0, y0, x1, y1]: [f32; 4], z: f32) -> [Face; 2] {
        let v = |x: f32, y: f32| Vec3::new(x, y, z);
        [[v(x0, y0), v(x1, y0), v(x1, y1)], [v(x0, y0), v(x1, y1), v(x0, y1)]].map(|p| Face {
            uv: p.map(|q| [q.x, q.y]),
            p,
            tex: "rock".into(),
            hint: 0,
            ground: None,
            material: String::new(),
        })
    }

    /// A hill 4 m up over the north half of a tile, a floor running 2.5 m in under it, 2 m wide.
    fn hill() -> (Vec<f32>, Vec<Face>) {
        let s = PICTURE as usize;
        let ground = (0..s * s).map(|k| if k / s < s / 2 { 0.0 } else { 4.0 }).collect();
        let faces = [slab([-5.0, -5.0, 5.0, 0.0], 0.0), slab([-5.0, 0.0, 5.0, 5.0], 4.0), slab([-1.0, 0.0, 1.0, 2.5], 0.1)];
        (ground, faces.into_iter().flatten().collect())
    }
    fn at(g: &[f32], x: f32, y: f32) -> f32 {
        g[px(y) as usize * PICTURE as usize + px(x) as usize]
    }

    #[test]
    fn the_ground_goes_down_to_a_mouth_s_floor_and_the_hill_over_it_stays() {
        let (mut ground, faces) = hill();
        let faces: Vec<&Face> = faces.iter().collect();
        let m = open(&mut ground, &faces, &[], &[Vec3::new(0.0, -0.4, 0.0)]).expect("a mouth");
        assert_eq!((at(&ground, 0.0, 1.5), at(&ground, 0.0, 3.6)), (0.1, 0.1), "the floor, and past its back");
        assert_eq!((at(&ground, 0.0, 4.0), at(&ground, 3.0, 1.5)), (4.0, 4.0), "the hill round it");
        assert_eq!(at(&m.top, 0.0, 1.5), 4.0);
        // The hill over every lowered square, at its height, and no more of it than that.
        let area: f32 = m.roof.iter().map(|f| (f.p[1] - f.p[0]).cross(f.p[2] - f.p[0]).length() / 2.0).sum();
        assert!(m.roof.iter().flat_map(|f| f.p).all(|p| p.z == 4.0 + LIFT && p.y >= 0.0));
        assert!((18.0..38.0).contains(&area), "{area}");
        assert!(m.roof.iter().all(|f| (0..3).all(|k| (f.uv[k][0] - f.p[k].x).abs() < 1e-4)), "its texture stays put");
        assert!(!m.floor.is_empty(), "nobody walks into the hill");
        // (a balcony, the ground under it walked: the floor stays free)
        let (mut ground, _) = hill();
        let v = |x: f32, y: f32| Vec3::new(x, y, 0.0);
        let walk =
            [[v(-5.0, -5.0), v(5.0, -5.0), v(5.0, 5.0)], [v(-5.0, -5.0), v(5.0, 5.0), v(-5.0, 5.0)]].map(|p| WalkFace { p, material: 3 });
        let m = open(&mut ground, &faces, &walk.iter().collect::<Vec<_>>(), &[Vec3::new(0.0, -0.4, 0.0)]).expect("a mouth");
        assert!(m.floor.is_empty());
    }

    #[test]
    fn a_lip_that_hangs_out_over_the_ground_before_a_mouth_is_kept() {
        let (mut ground, mut faces) = hill();
        // The hill's top runs on 0.4 m over the ground before it, over the doorway.
        faces.extend(slab([-1.0, -0.4, 1.0, 0.0], 4.0));
        let faces: Vec<&Face> = faces.iter().collect();
        let m = open(&mut ground, &faces, &[], &[Vec3::new(0.0, -0.4, 0.0)]).expect("a mouth");
        let out = m.roof.iter().flat_map(|f| f.p).map(|p| p.y).fold(f32::MAX, f32::min);
        assert!((out + 0.4).abs() < 1e-3, "{out}");
    }

    #[test]
    fn a_hill_without_a_doorway_or_a_hollow_is_left_alone() {
        let (mut ground, faces) = hill();
        let was = ground.clone();
        let faces: Vec<&Face> = faces.iter().collect();
        assert!(open(&mut ground, &faces, &[], &[]).is_none());
        assert!(open(&mut ground, &faces, &[], &[Vec3::new(0.0, -4.5, 0.0)]).is_none(), "a doorway too far off");
        assert!(open(&mut ground, &faces, &[], &[Vec3::new(0.0, 0.5, 4.0)]).is_none(), "one on top of the hill");
        assert!(open(&mut ground, &faces[..4], &[], &[Vec3::new(0.0, -0.4, 0.0)]).is_none(), "a door flat on the hillside");
        assert_eq!(ground, was);
    }
}
