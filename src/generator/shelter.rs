// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Rain and snow kept out of placed shelters: a hidden roof over each shed, tent and awning.
//!
//! The game stops a raindrop only at the `aabb` mesh of a tile's model. A placeable never stops one, nor does what a tile only draws.
//! So each roof somebody can stand under gets a flat, undrawn cover in that mesh, and nowhere else: the `.wok` files, which the
//! server and the path nodes read, stay as they are.
//!
//! The cover hangs higher than the roof it stands for. While the mouse button is held, the client looks for the ground under the
//! pointer from [`HELD`] under one height transition over the character (`CClientExoAppInternal::FeedbackHitCheckHostile`), and stops
//! at any surface that stops rain. Lower, the cover would turn the character back; from there up it is passed over. A single click
//! sees only walkable surfaces, and never this one.

use super::{MAT_NONWALK, TILE, Walk};
use crate::{heightmap, objects};

/// How far (m) under one height transition over the character the client starts to look for the ground while the button is held.
const HELD: f32 = 0.5;
/// The cover's height (m) over where that look starts.
const OVER: f32 = 0.1;
/// The highest (m) over the ground a cover may be: rain starts 6 m over the character, and a drop that starts under it falls on.
const HIGHEST: f32 = 5.5;
/// Room to stand under a roof (m).
const ROOM: f32 = 1.9;
/// A surface more than this (m) over the ground shelters nobody.
const TALLEST: f32 = 12.0;
/// The widest object (m) taken for a shelter: past it are sky domes and seas made as placeables, which would keep a whole area dry.
const WIDEST: f32 = 80.0;
/// A surface lower than this (m) is a floor to stand on, not in the way.
const FLOOR: f32 = 0.4;
/// The size (m) of the squares a roof is worked out in.
const CELL: f32 = 0.25;
/// A shelter has a free square this many cells (1 m) a side: a branch, a sign or a lamp's arm has none.
const FREE: usize = 4;
/// How far (m) a lower cell's surface may lie off its neighbour's plane and still be the same canvas, sloping on down.
const FOLD: f32 = 0.2;
/// How far (m) round a shelter higher ground counts, as somebody on it points under the roof.
const ROUND: f32 = 3.0;
/// A rectangle, or else the hull, stands for the roof unless it covers more than this many times as much (an L, a ring).
const LOOSE: f32 = 1.15;
/// A roof fills at least this much of its hull: bare branches and a ship's yards don't.
const FILLED: f32 = 0.5;

/// One hidden cover: a convex outline (area metres, anticlockwise) at one height.
pub(super) struct Cover {
    outline: Vec<[f32; 2]>,
    z: f32,
}

/// The ground's height at a point, None where there is none to stand on.
type Ground<'a> = dyn Fn(f32, f32) -> Option<f32> + 'a;

/// The loaded area's covers; none in a cave, where no rain falls.
pub(super) fn plan() -> Vec<Cover> {
    let (Some(hm), Some(scene), Ok(game)) = (heightmap::current(), objects::scene(), crate::models::game()) else {
        return Vec::new();
    };
    if hm.roof.is_some() {
        return Vec::new();
    }
    // (Water counts as ground: nobody stands under a boat.)
    let ground = |x: f32, y: f32| (!hm.in_chasm(x, y)).then(|| hm.surface_at(x, y).map_or(hm.at(x, y), |w| w.max(hm.at(x, y))));
    let shut = |x: f32, y: f32| scene.blocks(x, y) || scene.top_at(x, y).is_some();
    let leaves = |texture: &str| foliage(texture) || crate::models::cut_out(game, texture);
    scene.objects.iter().flat_map(|o| covers(o, super::transition(), &ground, &shut, &leaves)).collect()
}

/// Whether `texture` is foliage's by its name: some trees' crowns are painted on solid pictures.
fn foliage(texture: &str) -> bool {
    ["leaf", "leaves", "branch", "treefol", "_fol"].iter().any(|n| texture.to_ascii_lowercase().contains(n))
}

/// The covers over `o`, in tiles `transition` metres a height step: none unless it has a roof with room under it on open `ground`.
/// `shut`: where nobody can stand. `leaves`: whether a texture is foliage's, a cut-out as a rule, which keeps no rain out.
fn covers(
    o: &objects::Placed,
    transition: f32,
    ground: &Ground<'_>,
    shut: &dyn Fn(f32, f32) -> bool,
    leaves: &dyn Fn(&str) -> bool,
) -> Vec<Cover> {
    // (A bridge's deck is walked, and in the mesh already where the ground under it is too.)
    let built = [objects::WALL, objects::COVER, "bridge:"].iter().any(|p| o.what.starts_with(p));
    if built || o.halo || o.max[2] - o.min[2] < FLOOR {
        return Vec::new();
    }
    let [nx, ny] = [0, 1].map(|k| ((o.max[k] - o.min[k]) / CELL).ceil() as usize);
    if nx.min(ny) < FREE || nx.max(ny) as f32 * CELL > WIDEST {
        return Vec::new();
    }
    let at = |k: usize| [o.min[0] + ((k % nx) as f32 + 0.5) * CELL, o.min[1] + ((k / nx) as f32 + 0.5) * CELL];
    let grounds: Vec<Option<f32>> = (0..nx * ny).map(at).map(|[x, y]| ground(x, y)).collect();
    // Each cell's highest surface with room under it, and its highest lower one, which is in the way.
    let mut roof = vec![Lie::NONE; nx * ny];
    let mut lower = vec![Lie::NONE; nx * ny];
    for (texture, first, count, _) in &o.groups {
        let tris = &o.positions.as_chunks::<3>().0[*first..first + count];
        if tris.is_empty() || leaves(texture) {
            continue;
        }
        for t in tris.iter().filter(|t| objects::area_2d(t).abs() > 1e-6) {
            let span = |k: usize, n: usize| {
                let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
                ((lo - o.min[k]) / CELL).floor().max(0.0) as usize..(((hi - o.min[k]) / CELL).ceil().max(0.0) as usize).min(n)
            };
            for (cy, cx) in span(1, ny).flat_map(|cy| span(0, nx).map(move |cx| (cy, cx))) {
                let k = cy * nx + cx;
                let [x, y] = at(k);
                let (Some(z), Some(g)) = (objects::height_on(t, x, y), grounds[k]) else { continue };
                if z > g + TALLEST {
                    continue;
                } else if z >= g + ROOM {
                    roof[k] = roof[k].higher(z, t);
                } else if z > g + FLOOR {
                    lower[k] = lower[k].higher(z, t);
                }
            }
        }
    }
    let covered: Vec<bool> = roof.iter().map(|r| r.z > f32::MIN).collect();
    let free: Vec<bool> = (0..nx * ny).map(|k| covered[k] && lower[k].z == f32::MIN && !shut(at(k)[0], at(k)[1])).collect();
    let mut seen = vec![false; nx * ny];
    let mut out = Vec::new();
    for start in 0..nx * ny {
        if seen[start] || !covered[start] {
            continue;
        }
        let mut cells = vec![start];
        seen[start] = true;
        let mut next = 0;
        while let Some(&k) = cells.get(next) {
            next += 1;
            for b in beside(k, nx, ny) {
                if covered[b] && !std::mem::replace(&mut seen[b], true) {
                    cells.push(b);
                }
            }
        }
        let room = |k: usize| k % nx + FREE <= nx && k / nx + FREE <= ny && (0..FREE * FREE).all(|i| free[k + i % FREE + i / FREE * nx]);
        if !cells.iter().any(|&k| room(k)) {
            continue;
        }
        let top = cells.iter().map(|&k| roof[k].z).fold(f32::MIN, f32::max);
        let (low, high) = cells.iter().filter_map(|&k| grounds[k]).fold((f32::MAX, f32::MIN), |(lo, hi), g| (lo.min(g), hi.max(g)));
        let hull_of = |cells: &[usize]| {
            let h = CELL / 2.0;
            let corners = cells.iter().map(|&k| at(k)).flat_map(|[x, y]| [[x - h, y - h], [x + h, y - h], [x + h, y + h], [x - h, y + h]]);
            objects::convex_hull(corners.collect())
        };
        let hull = hull_of(&cells);
        if (cells.len() as f32 * CELL * CELL) < FILLED * objects::polygon_area(&hull) {
            continue;
        }
        let near = (0..16).filter_map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 16.0).sin_cos();
            let p = hull.iter().copied().max_by(|a, b| (a[0] * c + a[1] * s).total_cmp(&(b[0] * c + b[1] * s)))?;
            ground(p[0] + ROUND * c, p[1] + ROUND * s)
        });
        let step = transition - HELD + OVER;
        let Some(z) = height(low, high, near.fold(high, f32::max), top, step) else { continue };
        // Its sides too, where they slope on down to the ground: rain would fall along the inside of a tent's walls. (Not where the
        // ground is so high that the cover would turn held walking back.)
        let sides = sides(&cells, &roof, &lower, [nx, ny], &|k| grounds[k].is_some_and(|g| g + step <= z + 1e-3));
        let hull = if sides.is_empty() { hull } else { hull_of(&[&cells[..], &sides[..]].concat()) };
        cells.extend(sides);
        let area = cells.len() as f32 * CELL * CELL;
        let fits = |outline: &[[f32; 2]]| objects::polygon_area(outline) <= LOOSE * area;
        let plain = rectangle_round(&hull);
        if fits(&plain) {
            out.push(Cover { outline: plain, z });
        } else if fits(&hull) {
            out.push(Cover { outline: smoothed(hull), z });
        } else {
            let set: std::collections::HashSet<usize> = cells.into_iter().collect();
            out.extend(rectangles(&set, nx).into_iter().map(|[x0, y0, x1, y1]| {
                let [x0, x1] = [x0, x1].map(|x| o.min[0] + x as f32 * CELL);
                let [y0, y1] = [y0, y1].map(|y| o.min[1] + y as f32 * CELL);
                Cover { outline: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], z }
            }));
        }
    }
    out
}

/// A surface over a cell's middle: its height there, and how much it climbs a metre east and north.
#[derive(Clone, Copy)]
struct Lie {
    z: f32,
    climb: [f32; 2],
}

impl Lie {
    /// No surface.
    const NONE: Lie = Lie { z: f32::MIN, climb: [0.0; 2] };

    /// The higher of this and triangle `t`, at `z` here.
    fn higher(self, z: f32, t: &[[f32; 3]; 3]) -> Lie {
        if z <= self.z {
            return self;
        }
        let [u, v] = [1, 2].map(|k| [0, 1, 2].map(|i| t[k][i] - t[0][i]));
        let d = u[0] * v[1] - v[0] * u[1];
        Lie { z, climb: [(u[2] * v[1] - v[2] * u[1]) / d, (v[2] * u[0] - u[2] * v[0]) / d] }
    }

    /// Whether `other`, `dx` and `dy` metres from here, carries this surface on: either's plane meets the other.
    fn runs_on(self, other: Lie, [dx, dy]: [f32; 2]) -> bool {
        let off = |l: Lie| (self.z + l.climb[0] * dx + l.climb[1] * dy - other.z).abs();
        self.z > f32::MIN && other.z > f32::MIN && off(self).min(off(other)) <= FOLD
    }
}

/// The cells beside cell `k` of a grid `nx` by `ny`.
fn beside(k: usize, nx: usize, ny: usize) -> impl Iterator<Item = usize> {
    let (cx, cy) = (k % nx, k / nx);
    [(cx > 0).then(|| k - 1), (cx + 1 < nx).then_some(k + 1), (cy > 0).then(|| k - nx), (cy + 1 < ny).then_some(k + nx)]
        .into_iter()
        .flatten()
}

/// The cells past a roof's `cells` where its surface slopes on down (`lower`), as far as it goes and `open` allows. Two cells wide at
/// least: a guy rope is not.
fn sides(cells: &[usize], roof: &[Lie], lower: &[Lie], [nx, ny]: [usize; 2], open: &dyn Fn(usize) -> bool) -> Vec<usize> {
    let covered = |k: usize| roof[k].z > f32::MIN;
    let lie = |k: usize| if covered(k) { roof[k] } else { lower[k] };
    let some = |k: usize| lie(k).z > f32::MIN;
    let wide = |k: usize| {
        let (cx, cy) = (k % nx, k / nx);
        let pair = |c: usize, n: usize| (c.saturating_sub(1)..=c).filter(move |a| a + 1 < n);
        pair(cy, ny).any(|y| pair(cx, nx).any(|x| [0, 1, nx, nx + 1].iter().all(|i| some(y * nx + x + i))))
    };
    let mut queue = cells.to_vec();
    let mut found = std::collections::BTreeSet::new();
    while let Some(k) = queue.pop() {
        for b in beside(k, nx, ny) {
            let step = [(b % nx) as f32 - (k % nx) as f32, (b / nx) as f32 - (k / nx) as f32].map(|v| v * CELL);
            if !covered(b) && !found.contains(&b) && open(b) && wide(b) && lie(k).runs_on(lower[b], step) {
                found.insert(b);
                queue.push(b);
            }
        }
    }
    found.into_iter().collect()
}

/// A cover's height, for a roof up to `top` over ground from `low` to `high`, with ground up to `near` round it: at least `step`
/// over the ground under it, else held walking breaks there. None when rain would start under that.
fn height(low: f32, high: f32, near: f32, top: f32, step: f32) -> Option<f32> {
    let (least, most) = (high + step, low + HIGHEST);
    (least <= most).then(|| (near + step).max(top).clamp(least, most))
}

/// The smallest rectangle round `hull`, one of whose sides it lies along.
fn rectangle_round(hull: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let along = |k: usize| {
        let (a, b) = (hull[k], hull[(k + 1) % hull.len()]);
        let (s, c) = (b[1] - a[1]).atan2(b[0] - a[0]).sin_cos();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in hull {
            for (i, v) in [c * p[0] + s * p[1], c * p[1] - s * p[0]].into_iter().enumerate() {
                (lo[i], hi[i]) = (lo[i].min(v), hi[i].max(v));
            }
        }
        [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]].map(|[u, v]| [c * u - s * v, s * u + c * v]).to_vec()
    };
    (0..hull.len()).map(along).min_by(|a, b| objects::polygon_area(a).total_cmp(&objects::polygon_area(b))).unwrap_or_default()
}

/// `hull` without the corners the cells' steps left: those within half a cell of the line past them.
fn smoothed(mut hull: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let off = |a: [f32; 2], p: [f32; 2], b: [f32; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        ((p[0] - a[0]) * d[1] - (p[1] - a[1]) * d[0]).abs() / d[0].hypot(d[1]).max(1e-6)
    };
    while hull.len() > 4 {
        let n = hull.len();
        let least = (0..n).map(|k| (off(hull[(k + n - 1) % n], hull[k], hull[(k + 1) % n]), k)).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, k)) = least.filter(|l| l.0 < CELL / 2.0) else { break };
        hull.remove(k);
    }
    hull
}

/// `cells` (row by row, `nx` a row) as rectangles of whole cells: each `[x0, y0, x1, y1]`.
fn rectangles(cells: &std::collections::HashSet<usize>, nx: usize) -> Vec<[usize; 4]> {
    let mut left: std::collections::BTreeSet<usize> = cells.iter().copied().collect();
    let mut out = Vec::new();
    while let Some(&k) = left.first() {
        let (x0, y0) = (k % nx, k / nx);
        let mut x1 = x0 + 1;
        while x1 < nx && left.contains(&(y0 * nx + x1)) {
            x1 += 1;
        }
        let mut y1 = y0 + 1;
        while (x0..x1).all(|x| left.contains(&(y1 * nx + x))) {
            y1 += 1;
        }
        for y in y0..y1 {
            for x in x0..x1 {
                left.remove(&(y * nx + x));
            }
        }
        out.push([x0, y0, x1, y1]);
    }
    out
}

/// Walkmesh `w` of the tile centred on (`ox`, `oy`), its ground level at `base`, with the parts of `covers` over that tile: for the
/// tile's model only. None when no cover reaches it.
pub(super) fn over(w: &Walk, covers: &[Cover], [ox, oy, base]: [f32; 3]) -> Option<Walk> {
    let r = TILE / 2.0;
    let tile = [[ox - r, oy - r], [ox + r, oy - r], [ox + r, oy + r], [ox - r, oy + r]];
    let mut out: Option<Walk> = None;
    for c in covers {
        let piece = objects::clip_polygon(c.outline.clone(), &tile);
        if piece.len() < 3 || objects::polygon_area(&piece) < 1e-3 {
            continue;
        }
        let w = out.get_or_insert_with(|| w.clone());
        let first = w.verts.len() as u32;
        w.verts.extend(piece.iter().map(|p| [p[0] - ox, p[1] - oy, c.z - base]));
        w.faces.extend((1..piece.len() as u32 - 1).map(|k| ([first, first + k, first + k + 1], MAT_NONWALK)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat square-cornered sheet from (`x0`, `y0`) to (`x1`, `y1`) at height `z`, about the object's origin.
    fn sheet([x0, y0, x1, y1]: [f32; 4], z: f32) -> Vec<[f32; 3]> {
        vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y0, z], [x1, y1, z], [x0, y1, z]]
    }

    /// `positions` in one group of `texture`, turned by `bearing`, sized by `scale` and set down at (`x`, `y`) on ground at 4 m.
    fn placed(positions: &[[f32; 3]], texture: &str, [x, y]: [f32; 2], bearing: f32, scale: f32) -> objects::Placed {
        let (s, c) = bearing.sin_cos();
        let positions: Vec<[f32; 3]> = positions
            .iter()
            .map(|p| p.map(|v| v * scale))
            .map(|p| [x + c * p[0] - s * p[1], y + s * p[0] + c * p[1], 4.0 + p[2]])
            .collect();
        let corner = |pick: fn(f32, f32) -> f32, from: f32| [0, 1, 2].map(|k| positions.iter().map(|p| p[k]).fold(from, pick));
        objects::Placed {
            min: corner(f32::min, f32::MAX),
            max: corner(f32::max, f32::MIN),
            uvs: vec![[0.0; 2]; positions.len()],
            groups: vec![(texture.into(), 0, positions.len() / 3, 0)],
            positions,
            normals: Vec::new(),
            moss: Vec::new(),
            soil: Vec::new(),
            tones: Vec::new(),
            glow: Vec::new(),
            footprint: Vec::new(),
            baked: false,
            placeable: true,
            halo: false,
            own_shadow: false,
            what: "test".into(),
            model: [0; 20],
        }
    }

    /// A shed 6 by 4 m, its roof a ridge from 2.6 m at the eaves to 3.6 m, on four posts, with a floor.
    fn shed() -> Vec<[f32; 3]> {
        let mut s = sheet([-3.0, -2.0, 3.0, 2.0], 0.1);
        for (y, z) in [(-2.0f32, 2.6f32), (2.0, 2.6)] {
            s.extend([[-3.0, y, z], [3.0, y, z], [3.0, 0.0, 3.6], [-3.0, y, z], [3.0, 0.0, 3.6], [-3.0, 0.0, 3.6]]);
        }
        for (x, y) in [(-2.8f32, -1.8f32), (2.8, -1.8), (2.8, 1.8), (-2.8, 1.8)] {
            s.extend(sheet([x - 0.1, y - 0.1, x + 0.1, y + 0.1], 2.5));
        }
        s
    }

    /// The covers over `o` on flat ground at 4 m, in tiles 5 m a height step; textures named `leaf` are cut-outs.
    fn on_flat(o: &objects::Placed) -> Vec<Cover> {
        covers(o, 5.0, &|_, _| Some(4.0), &|_, _| false, &|t| t == "leaf")
    }

    fn within(c: &Cover, x: f32, y: f32) -> bool {
        (1..c.outline.len() - 1).any(|k| objects::inside(&[c.outline[0], c.outline[k], c.outline[k + 1]], x, y))
    }

    #[test]
    fn a_shed_is_covered_to_its_eaves_just_over_where_a_held_button_looks_from() {
        let found = on_flat(&placed(&shed(), "wood", [15.0, 15.0], 0.0, 1.0));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].outline.len(), 4, "a plain roof takes two faces");
        assert!((found[0].z - 8.6).abs() < 1e-3, "4.6 m over the ground, not {}", found[0].z - 4.0);
        assert!([(12.1, 13.1), (17.9, 16.9), (15.0, 15.0)].iter().all(|&(x, y)| within(&found[0], x, y)));
        assert!([(11.7, 15.0), (18.3, 15.0), (15.0, 12.7), (15.0, 17.3)].iter().all(|&(x, y)| !within(&found[0], x, y)));
    }

    /// A ridge tent 4 m wide and 5 m long, its ridge at 2.8 m, its sides down to the ground.
    fn tent() -> Vec<[f32; 3]> {
        [-2.0f32, 2.0]
            .iter()
            .flat_map(|&x| [[x, -2.5, 0.0], [0.0, -2.5, 2.8], [0.0, 2.5, 2.8], [x, -2.5, 0.0], [0.0, 2.5, 2.8], [x, 2.5, 0.0]])
            .collect()
    }

    #[test]
    fn a_tent_is_covered_down_its_sides_at_the_height_its_ridge_asks_for() {
        let found = on_flat(&placed(&tent(), "cloth", [15.0, 15.0], 0.0, 1.0));
        assert_eq!(found.len(), 1);
        assert!((found[0].z - 8.6).abs() < 1e-3, "{}", found[0].z);
        assert!([(13.35, 15.0), (16.65, 15.0), (13.35, 12.7), (16.65, 17.3)].iter().all(|&(x, y)| within(&found[0], x, y)));
        assert!([(12.9, 15.0), (17.1, 15.0), (15.0, 12.3)].iter().all(|&(x, y)| !within(&found[0], x, y)));
        // (Nobody can stand under it when it is this low: its sides don't make it a shelter.)
        assert!(on_flat(&placed(&tent(), "cloth", [15.0, 15.0], 0.0, 0.7)).is_empty());
    }

    #[test]
    fn a_table_a_crate_and_a_guy_rope_beside_a_shelter_are_left_out() {
        let shed_and = |more: Vec<[f32; 3]>| on_flat(&placed(&[shed(), more].concat(), "wood", [15.0, 15.0], 0.0, 1.0));
        for (what, more) in [("a table", sheet([3.0, -1.0, 5.0, 1.0], 0.9)), ("a crate", sheet([3.0, -1.0, 4.5, 1.0], 1.6))] {
            let found = shed_and(more);
            assert!(!found.is_empty() && !found.iter().any(|c| within(c, 18.6, 15.0)), "{what} got a cover");
        }
        let mut camp = tent();
        camp.extend([[-1.0, 0.0, 1.4], [-4.0, -0.1, 0.45], [-4.0, 0.1, 0.45]]);
        let found = on_flat(&placed(&camp, "cloth", [15.0, 15.0], 0.0, 1.0));
        assert!(!found.is_empty() && !found.iter().any(|c| within(c, 12.4, 15.0)), "a guy rope got a cover");
    }

    #[test]
    fn a_turned_and_enlarged_shed_is_covered_where_it_stands() {
        let turn = 0.6f32;
        let found = on_flat(&placed(&shed(), "wood", [20.0, 15.0], turn, 1.5));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].outline.len(), 4, "a plain roof takes two faces, turned too");
        let (s, c) = turn.sin_cos();
        let at = |x: f32, y: f32| (20.0 + c * x - s * y, 15.0 + s * x + c * y);
        for (x, y, inside) in [(4.3, 2.8, true), (-4.3, 2.8, true), (4.3, -2.8, true), (5.0, 0.0, false), (0.0, 3.5, false)] {
            let (px, py) = at(x, y);
            assert_eq!(within(&found[0], px, py), inside, "({x}, {y}) of the shed");
        }
    }

    #[test]
    fn foliage_low_furniture_and_thin_arms_are_no_roof() {
        let none = |what: &str, p: &[[f32; 3]], texture: &str| {
            assert!(on_flat(&placed(p, texture, [15.0, 15.0], 0.0, 1.0)).is_empty(), "{what} got a cover");
        };
        none("a crown of leaves", &sheet([-3.0, -3.0, 3.0, 3.0], 4.0), "leaf");
        none("a table", &[sheet([-1.0, -1.0, 1.0, 1.0], 0.9), sheet([-1.0, -1.0, 1.0, 1.0], 0.0)].concat(), "wood");
        none("a cart", &[sheet([-2.0, -1.0, 2.0, 1.0], 1.6), sheet([-2.0, -1.0, 2.0, 1.0], 0.0)].concat(), "wood");
        none("a lamp's arm", &[sheet([-0.4, -2.0, 0.4, 2.0], 3.0), sheet([-0.4, -2.0, 0.4, 2.0], 0.0)].concat(), "iron");
        none("a sky dome", &sheet([-150.0, -150.0, 150.0, 150.0], 8.0), "sky");
        let branches = (0..8).map(|k| k as f32 - 4.0).flat_map(|k| sheet([k, -4.0, k + 0.2, 4.0], 3.0));
        let trunk = sheet([-4.0, -0.6, 4.0, 0.6], 3.0);
        none("bare branches", &[branches.collect(), trunk, sheet([-0.2, -0.2, 0.2, 0.2], 0.0)].concat(), "bark");
        none("a cupboard", &[sheet([-1.0, -1.0, 1.0, 1.0], 2.2), sheet([-1.0, -1.0, 1.0, 1.0], 1.0)].concat(), "wood");
    }

    #[test]
    fn a_solid_picture_of_leaves_is_foliage_and_a_roof_s_is_not() {
        assert!(["tno01_leaves10", "TNO01_TreeFol02", "tx_md20_fol03", "branch001w"].iter().all(|t| foliage(t)));
        assert!(["ttf01_fabric", "tcn01_roof11", "fwood1"].iter().all(|t| !foliage(t)));
    }

    #[test]
    fn a_house_nobody_can_enter_and_a_roof_over_a_chasm_get_no_cover() {
        let o = placed(&shed(), "wood", [15.0, 15.0], 0.0, 1.0);
        assert!(covers(&o, 5.0, &|_, _| Some(4.0), &|_, _| true, &|_| false).is_empty());
        assert!(covers(&o, 5.0, &|_, _| None, &|_, _| false, &|_| false).is_empty());
    }

    #[test]
    fn a_cover_clears_the_ground_round_it_and_stays_under_where_rain_starts() {
        assert_eq!(height(0.0, 0.0, 0.0, 3.6, 4.6), Some(4.6));
        assert_eq!(height(0.0, 0.0, 0.5, 3.6, 4.6), Some(5.1), "a rise beside it");
        assert_eq!(height(0.0, 0.0, 3.0, 3.6, 4.6), Some(HIGHEST), "a hill beside it");
        assert_eq!(height(0.0, 0.0, 0.0, 9.0, 4.6), Some(HIGHEST), "a barn");
        assert_eq!(height(0.0, 2.0, 2.0, 3.6, 4.6), None, "ground too steep under it for both");
        assert_eq!(height(0.0, 0.0, 0.0, 3.0, 9.6), None, "a tileset with 10 m steps");
    }

    #[test]
    fn a_ring_of_awnings_is_covered_and_its_open_middle_is_not() {
        let ring: Vec<[f32; 3]> = [[-4.0, -4.0, 4.0, -2.0], [-4.0, 2.0, 4.0, 4.0], [-4.0, -2.0, -2.0, 2.0], [2.0, -2.0, 4.0, 2.0]]
            .iter()
            .flat_map(|&b| sheet(b, 2.5))
            .collect();
        let found = on_flat(&placed(&[ring, sheet([-4.0, -4.0, 4.0, 4.0], 0.0)].concat(), "cloth", [15.0, 15.0], 0.0, 1.0));
        assert!((2..=6).contains(&found.len()), "{} covers", found.len());
        let hit = |x: f32, y: f32| found.iter().any(|c| within(c, x, y));
        assert!(hit(12.0, 12.0) && hit(18.0, 15.0) && hit(15.0, 18.0) && !hit(15.0, 15.0));
    }

    #[test]
    fn a_shed_across_a_tile_edge_is_split_between_the_tiles_and_the_ground_s_faces_stay() {
        let found = on_flat(&placed(&shed(), "wood", [20.0, 15.0], 0.4, 1.0));
        let w = super::super::walkmesh(0, 0);
        let mut area = 0.0;
        for ox in [15.0, 25.0] {
            let got = over(&w, &found, [ox, 15.0, 5.0]).expect("a cover in both tiles");
            assert_eq!(got.verts[..w.verts.len()], w.verts);
            assert_eq!(got.faces[..w.faces.len()], w.faces);
            for (f, m) in &got.faces[w.faces.len()..] {
                assert_eq!(*m, MAT_NONWALK);
                let t = f.map(|v| got.verts[v as usize]);
                assert!(t.iter().all(|p| p[0].abs() <= 5.001 && p[1].abs() <= 5.001 && (p[2] - 3.6).abs() < 1e-3), "{t:?}");
                area += objects::area_2d(&t) / 2.0;
            }
        }
        assert!((24.0..28.0).contains(&area), "{area} m2 of cover facing up, for a 24 m2 shed");
        assert!(over(&w, &found, [45.0, 15.0, 5.0]).is_none(), "a tile with no shelter keeps its own mesh");
    }
}
