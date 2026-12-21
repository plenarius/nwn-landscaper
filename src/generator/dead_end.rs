// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A sinkhole's way down in the walkmesh: a few large faces, not the sample grid's.
//!
//! The game's in-tile search remembers where it has been in a table of 256 places, 16 to each walkmesh face. Built from the
//! samples, a way down had some 35 small faces (its walls' edges keep a vertex every 0.625 m): a route starting beside it went
//! in first, the places evicted each other and the search walked the same paths again until it ran out of time (up to 19 times
//! its limit). Here the faces round the way down are cut out of the tile's walkmesh and put back as the way down itself, one
//! rectangle per plane (four faces), and a ring joining it to the rest of the tile; the ground the game draws is unchanged.
//!
//! An experiment, off unless LS_WAY_DOWN_FACES is set, and a sinkhole's only: it takes the pit's own cost away, but its tile is
//! still too winding (the ground round the pit's head and walls is thin faces the search's line tests fail on), and on a stair it
//! cut off the side slopes joining it to its tile. docs/DESIGN-entrances.md says what it showed.

use super::entrance::{self, Entrance};
use super::{MAT_GRASS, MAT_NONWALK, TILE, WALKABLE_NZ, normal_z};

/// How far round the way down the walkmesh is rebuilt (m): only the faces on it, so the ground round it walks as it did.
const MARGIN: f32 = 0.05;
/// How far the way down's planes may stray from the ground's samples under them (m).
const FIT: f32 = 0.15;
/// The hollow round the way down whose walkable ground is shut: from this far before its head (m), this far beside it (m), and
/// this far under the ground at its head (m).
const HEAD: f32 = 0.6;
const SIDE: f32 = 1.6;
const DEPTH: f32 = 0.3;
/// How far a ring face may stray from the walkmesh it replaces and still be walked (m).
const RING_FIT: f32 = 0.2;

/// Rebuilds tile (tx, ty)'s walkmesh (tile-centred `verts`, `base` the tile's height) round each way down in it. `ground` is
/// the walkmesh's ground at an area point (height, blocked). A way down whose planes don't fit the ground, or whose cut
/// can't be joined to the rest, keeps the faces it had.
pub(super) fn coarsen(
    tx: usize,
    ty: usize,
    base: f32,
    verts: &mut Vec<[f32; 3]>,
    faces: &mut Vec<([u32; 3], u32)>,
    ground: &dyn Fn(f32, f32) -> (f32, bool),
) {
    if std::env::var_os("LS_WAY_DOWN_FACES").is_none() {
        return;
    }
    let Some(hm) = crate::heightmap::current() else { return };
    let origin = (tx as f32 * TILE + TILE / 2.0, ty as f32 * TILE + TILE / 2.0);
    for e in &hm.entrances {
        // (a sinkhole's only: shutting the hollow beside a stair's head cut off the side slopes joining it to its tile)
        if e.approach != entrance::Approach::Spiral {
            continue;
        }
        let Some(way) = entrance::way_down(e) else { continue };
        let debug = std::env::var_os("LS_DEBUG_WAY_DOWN").is_some();
        let Some(way) = in_tile(e, way, tx, ty) else { continue };
        let (off, u, v) = misfit(e, &way, ground);
        if off > 0.0 {
            if debug {
                eprintln!("LS_DEBUG_WAY_DOWN tile ({tx}, {ty}): its planes are {off:.2} m off the ground at u {u:.2}, v {v:.2}");
            }
            continue;
        }
        match rebuilt(e, &way, origin, base, verts, faces, ground) {
            Ok((v, f)) => {
                *verts = v;
                *faces = f;
            }
            Err(why) if debug => eprintln!("LS_DEBUG_WAY_DOWN tile ({tx}, {ty}): {why}"),
            Err(_) => {}
        }
    }
}

/// `way` cut to tile (tx, ty), 0.3 m inside its edges (its head may lie over them), if the rest of it lies there.
fn in_tile(e: &Entrance, mut way: entrance::WayDown, tx: usize, ty: usize) -> Option<entrance::WayDown> {
    let (x0, y0) = (tx as f32 * TILE + 0.3, ty as f32 * TILE + 0.3);
    let (x1, y1) = (x0 + TILE - 0.6, y0 + TILE - 0.6);
    let inside = |u: f32, v: f32| {
        let (x, y) = e.at(u, v);
        (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
    };
    let fine = |w: &entrance::WayDown, u: f32| inside(u, -w.half) && inside(u, w.half);
    let end = way.pieces.last()?.1;
    if !fine(&way, end) {
        return None;
    }
    while !fine(&way, way.pieces[0].0) {
        let (u0, u1, z0, z1) = way.pieces[0];
        let u = u0 + 0.05;
        if u > u1 - 0.3 {
            return None;
        }
        way.pieces[0] = (u, u1, z0 + (z1 - z0) * (u - u0) / (u1 - u0), z1);
    }
    Some(way)
}

/// Where the way down's planes stray furthest from the ground's samples under them: (by how much less the allowance, u, v).
fn misfit(e: &Entrance, way: &entrance::WayDown, ground: &dyn Fn(f32, f32) -> (f32, bool)) -> (f32, f32, f32) {
    let mut worst = (f32::MIN, 0.0, 0.0);
    for &(u0, u1, z0, z1) in &way.pieces {
        let n = ((u1 - u0) / 0.3).ceil().max(1.0) as usize;
        let m = ((2.0 * way.half) / 0.3).ceil().max(1.0) as usize;
        for i in 0..=n {
            let u = u0 + (u1 - u0) * i as f32 / n as f32;
            let z = z0 + (z1 - z0) * (u - u0) / (u1 - u0);
            for j in 0..=m {
                let v = -way.half + 2.0 * way.half * j as f32 / m as f32;
                let (x, y) = e.at(u, v);
                let off = (ground(x, y).0 - z).abs() - FIT - way.slack;
                if off > worst.0 {
                    worst = (off, u, v);
                }
            }
        }
    }
    worst
}

type Mesh = (Vec<[f32; 3]>, Vec<([u32; 3], u32)>);

/// The tile's walkmesh with the faces round `way` cut out and the way down and a ring put in their place, if that works.
fn rebuilt(
    e: &Entrance,
    way: &entrance::WayDown,
    origin: (f32, f32),
    base: f32,
    verts: &[[f32; 3]],
    faces: &[([u32; 3], u32)],
    ground: &dyn Fn(f32, f32) -> (f32, bool),
) -> Result<Mesh, &'static str> {
    let local = |u: f32, v: f32| {
        let (x, y) = e.at(u, v);
        [x - origin.0, y - origin.1]
    };
    let (u_top, u_end) = (way.pieces[0].0, way.pieces[way.pieces.len() - 1].1);
    let h = way.half;
    // The cut: the faces overlapping the way down and MARGIN round it.
    let cut = [
        local(u_top - MARGIN, -h - MARGIN),
        local(u_end + MARGIN, -h - MARGIN),
        local(u_end + MARGIN, h + MARGIN),
        local(u_top - MARGIN, h + MARGIN),
    ];
    let p2 = |v: u32| [verts[v as usize][0], verts[v as usize][1]];
    let removed: Vec<bool> = faces.iter().map(|(t, _)| super::plan::overlaps(&t.map(p2), &cut)).collect();
    let gone: Vec<([u32; 3], u32)> = faces.iter().zip(&removed).filter(|(_, r)| **r).map(|(f, _)| *f).collect();
    // The cut's outline, counter-clockwise: the edges of removed faces that no other removed face has.
    let edges: std::collections::HashSet<(u32, u32)> = gone.iter().flat_map(|(t, _)| (0..3).map(|k| (t[k], t[(k + 1) % 3]))).collect();
    let mut next: std::collections::HashMap<u32, u32> = Default::default();
    for &(a, b) in &edges {
        if !edges.contains(&(b, a)) && next.insert(a, b).is_some() {
            return Err("the cut's outline crosses itself");
        }
    }
    let &start = next.keys().min().ok_or("nothing cut")?;
    let mut outer = vec![start];
    while let Some(&n) = outer.last().and_then(|v| next.get(v)) {
        if n == start {
            break;
        }
        if outer.len() > next.len() {
            return Err("the cut's outline is not one loop");
        }
        outer.push(n);
    }
    if outer.len() != next.len() {
        return Err("the cut has a hole");
    }
    // The way down's outline: down one side, back up the other (counter-clockwise), its corners new vertices.
    let mut verts = verts.to_vec();
    let mut corner = |u: f32, v: f32, z: f32| {
        let p = local(u, v);
        verts.push([p[0], p[1], ((z - base) * 1000.0).round() / 1000.0]);
        verts.len() as u32 - 1
    };
    let right: Vec<u32> =
        std::iter::once(corner(u_top, -h, way.pieces[0].2)).chain(way.pieces.iter().map(|&(_, u1, _, z1)| corner(u1, -h, z1))).collect();
    let left: Vec<u32> =
        std::iter::once(corner(u_top, h, way.pieces[0].2)).chain(way.pieces.iter().map(|&(_, u1, _, z1)| corner(u1, h, z1))).collect();
    let at = |v: u32| [verts[v as usize][0], verts[v as usize][1]];
    // (every corner inside the cut's outline)
    let outline: Vec<[f32; 2]> = outer.iter().map(|&v| at(v)).collect();
    if right.iter().chain(&left).any(|&v| !inside_polygon(&outline, at(v))) {
        return Err("the way down reaches the cut's outline");
    }
    let hole: Vec<u32> = right.iter().copied().chain(left.iter().rev().copied()).rev().collect();
    let mut ring = triangulate(&outer, &hole, &at).ok_or("the ring can't be triangulated")?;
    // The new faces: the way down, walkable; the ring, walkable where the faces it replaces were and it lies on them.
    let mut new: Vec<([u32; 3], u32)> = Vec::new();
    for k in 0..way.pieces.len() {
        new.push(([right[k], right[k + 1], left[k + 1]], MAT_GRASS));
        new.push(([right[k], left[k + 1], left[k]], MAT_GRASS));
    }
    let z_on = |t: [u32; 3], p: [f32; 2]| -> Option<f32> {
        let q = t.map(|v| verts[v as usize]);
        let d = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1]);
        if d.abs() < 1e-9 {
            return None;
        }
        let l1 = ((p[0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[2][0] - q[0][0]) * (p[1] - q[0][1])) / d;
        let l2 = ((q[1][0] - q[0][0]) * (p[1] - q[0][1]) - (p[0] - q[0][0]) * (q[1][1] - q[0][1])) / d;
        let l0 = 1.0 - l1 - l2;
        (l0 >= -1e-4 && l1 >= -1e-4 && l2 >= -1e-4).then(|| l0 * q[0][2] + l1 * q[1][2] + l2 * q[2][2])
    };
    let walks = |t: [u32; 3]| {
        normal_z(&verts, t) >= WALKABLE_NZ
            && super::plan::lattice(&t.map(at), 0.3).all(|p| {
                let Some(z) = z_on(t, p) else { return false };
                gone.iter().any(|&(o, m)| m != MAT_NONWALK && z_on(o, p).is_some_and(|zo| (zo - z).abs() <= RING_FIT))
            })
    };
    // (the way in: the ring face on its head walkable, its far corner moved along the outline by flipping edges until it is)
    let head = [right[0], left[0]];
    for _ in 0..8 {
        let Some(i) = ring.iter().position(|t| head.iter().all(|v| t.contains(v))) else { break };
        if walks(ring[i]) {
            break;
        }
        let t = ring[i];
        let k = (0..3).find(|&k| !head.contains(&t[k])).ok_or("no head face")?;
        let (a, b, c) = (t[(k + 1) % 3], t[(k + 2) % 3], t[k]);
        // (across each of the face's other edges: the neighbour's far corner w, and the two faces a flip there makes)
        let mut options = Vec::new();
        for (p, q, keep) in [(b, c, a), (c, a, b)] {
            let Some(j) = ring.iter().position(|n| (0..3).any(|m| n[m] == q && n[(m + 1) % 3] == p)) else { continue };
            let n = ring[j];
            let Some(&w) = n.iter().find(|&&x| x != p && x != q) else { continue };
            let (f1, f2) = if keep == a { ([a, b, w], [a, w, c]) } else { ([a, b, w], [w, b, c]) };
            if [f1, f2].iter().all(|f| cross(at(f[0]), at(f[1]), at(f[2])) > 1e-4) {
                let good = walks(f1);
                let d = {
                    let (pw, pm) = (at(w), [(at(a)[0] + at(b)[0]) / 2.0, (at(a)[1] + at(b)[1]) / 2.0]);
                    (pw[0] - pm[0]).hypot(pw[1] - pm[1])
                };
                options.push((!good, d, j, f1, f2));
            }
        }
        let Some(&(_, _, j, f1, f2)) = options.iter().min_by(|x, y| (x.0, x.1).partial_cmp(&(y.0, y.1)).unwrap()) else { break };
        ring[i] = f1;
        ring[j] = f2;
    }
    // (the face on its head judged by the ground under it: its corners at the cut's edge touch the wall's foot)
    let on_ground = |t: [u32; 3]| {
        let q = t.map(|v| verts[v as usize]);
        normal_z(&verts, t) >= WALKABLE_NZ
            && [(0, 1), (1, 2), (2, 0), (0, 0)].iter().all(|&(i, j)| {
                let (x, y, z) = if i == j {
                    ((q[0][0] + q[1][0] + q[2][0]) / 3.0, (q[0][1] + q[1][1] + q[2][1]) / 3.0, (q[0][2] + q[1][2] + q[2][2]) / 3.0)
                } else {
                    ((q[i][0] + q[j][0]) / 2.0, (q[i][1] + q[j][1]) / 2.0, (q[i][2] + q[j][2]) / 2.0)
                };
                let (g, blocked) = ground(x + origin.0, y + origin.1);
                !blocked && (g - base - z).abs() <= RING_FIT
            })
    };
    for t in ring {
        let walk = if head.iter().all(|v| t.contains(v)) { on_ground(t) || walks(t) } else { walks(t) };
        new.push((t, if walk { MAT_GRASS } else { MAT_NONWALK }));
    }
    if !new[2 * way.pieces.len()..].iter().any(|(t, m)| *m != MAT_NONWALK && head.iter().all(|v| t.contains(v))) {
        if std::env::var_os("LS_DEBUG_WAY_DOWN").is_some() {
            for (t, m) in new.iter().filter(|(t, _)| head.iter().any(|v| t.contains(v))) {
                let c: Vec<String> = t.iter().map(|&v| format!("{:?}", verts[v as usize].map(|q| (q * 100.0).round() / 100.0))).collect();
                eprintln!("LS_DEBUG_WAY_DOWN head face {} walk {}", c.join(" "), *m != MAT_NONWALK);
            }
        }
        return Err("no walkable ground on its head");
    }
    // (the same ground covered)
    let area = |t: [u32; 3]| {
        let q = t.map(at);
        ((q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1])) / 2.0
    };
    let before: f32 = gone.iter().map(|(t, _)| area(*t)).sum();
    let after: f32 = new.iter().map(|(t, _)| area(*t)).sum();
    if (before - after).abs() > 1e-3 * before.max(1.0) || new.iter().any(|(t, _)| area(*t) <= 1e-6) {
        return Err("the ring doesn't cover the cut");
    }
    let mut out: Vec<([u32; 3], u32)> = faces.iter().zip(&removed).filter(|(_, r)| !**r).map(|(f, _)| *f).collect();
    let way_faces = out.len()..out.len() + 2 * way.pieces.len();
    out.extend(new);
    // Walkable ground left in the hollow beside the way down (a round pit's sides, the ground cut beside a stair's head) shut:
    // thin strips of small faces, a search starting beside them walked them all.
    let top = e.floor + e.rise;
    for (k, (t, m)) in out.iter_mut().enumerate() {
        if *m == MAT_NONWALK || way_faces.contains(&k) {
            continue;
        }
        let c = t.map(|v| verts[v as usize]);
        let (x, y, z) = ((c[0][0] + c[1][0] + c[2][0]) / 3.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0, (c[0][2] + c[1][2] + c[2][2]) / 3.0);
        let (u, v) = e.local(x + origin.0, y + origin.1);
        if (u_top - HEAD..=u_end + 0.3).contains(&u) && v.abs() <= h + SIDE && z + base < top - DEPTH {
            *m = MAT_NONWALK;
        }
    }
    Ok((verts, out))
}

/// Whether `p` is inside polygon `poly`.
fn inside_polygon(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut inside = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            inside = !inside;
        }
    }
    inside
}

fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

/// Triangles filling polygon `outer` (counter-clockwise) less the hole `hole` (clockwise) inside it, on their vertices only, the
/// fattest ear first.
fn triangulate(outer: &[u32], hole: &[u32], at: &dyn Fn(u32) -> [f32; 2]) -> Option<Vec<[u32; 3]>> {
    // A bridge from the hole's rightmost vertex to an outer vertex it sees, as one polygon.
    let (hi, &hv) = hole.iter().enumerate().max_by(|a, b| at(*a.1)[0].total_cmp(&at(*b.1)[0]))?;
    let hp = at(hv);
    let mut best: Option<(f32, usize)> = None;
    for i in 0..outer.len() {
        let (a, b) = (at(outer[i]), at(outer[(i + 1) % outer.len()]));
        if (a[1] > hp[1]) == (b[1] > hp[1]) {
            continue;
        }
        let x = a[0] + (hp[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
        if x >= hp[0] && best.is_none_or(|(bx, _)| x < bx) {
            best = Some((x, if a[0] > b[0] { i } else { (i + 1) % outer.len() }));
        }
    }
    let (ix, mut m) = best?;
    // (a reflex outer vertex inside the triangle hole vertex, hit, candidate is nearer the ray: take the one at least angle)
    let hit = [ix, hp[1]];
    let mp = at(outer[m]);
    let tri = if mp[1] < hp[1] { [hp, mp, hit] } else { [hp, hit, mp] };
    let mut angle = f32::MAX;
    for (i, &v) in outer.iter().enumerate() {
        let p = at(v);
        if i == m || p[0] < hp[0] {
            continue;
        }
        if cross(tri[0], tri[1], p) >= 0.0 && cross(tri[1], tri[2], p) >= 0.0 && cross(tri[2], tri[0], p) >= 0.0 {
            let a = (p[1] - hp[1]).abs().atan2(p[0] - hp[0]);
            if a < angle {
                angle = a;
                m = i;
            }
        }
    }
    let mut poly: Vec<u32> = outer[..=m].to_vec();
    poly.extend((0..=hole.len()).map(|k| hole[(hi + k) % hole.len()]));
    poly.extend_from_slice(&outer[m..]);
    // Ear clipping.
    let mut out = Vec::new();
    while poly.len() > 3 {
        let n = poly.len();
        let mut pick: Option<(f32, usize)> = None;
        for i in 0..n {
            let (a, b, c) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let (pa, pb, pc) = (at(a), at(b), at(c));
            if cross(pa, pb, pc) <= 1e-6 {
                continue;
            }
            let blocked = poly.iter().any(|&v| {
                let p = at(v);
                p != pa && p != pb && p != pc && cross(pa, pb, p) >= -1e-6 && cross(pb, pc, p) >= -1e-6 && cross(pc, pa, p) >= -1e-6
            });
            if blocked {
                continue;
            }
            let fat = min_angle(pa, pb, pc);
            if pick.is_none_or(|(f, _)| fat > f) {
                pick = Some((fat, i));
            }
        }
        let (_, i) = pick?;
        out.push([poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]]);
        poly.remove(i);
    }
    let (pa, pb, pc) = (at(poly[0]), at(poly[1]), at(poly[2]));
    if cross(pa, pb, pc) <= 1e-6 {
        return None;
    }
    out.push([poly[0], poly[1], poly[2]]);
    Some(out)
}

/// A triangle's least angle (radians).
fn min_angle(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    let ang = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        let (u, v) = ([q[0] - p[0], q[1] - p[1]], [r[0] - p[0], r[1] - p[1]]);
        (u[0] * v[1] - u[1] * v[0]).abs().atan2(u[0] * v[0] + u[1] * v[1])
    };
    ang(a, b, c).min(ang(b, c, a)).min(ang(c, a, b))
}
