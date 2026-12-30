// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Water to dive in that the plan shut only because no path node stands for it (`plan.rs`, step 4), opened again.
//!
//! A tile's path node layout has few exits, at fixed points. Water beside a cliff's top on one tile, or meeting the next tile
//! between two exits, often fits none, and the plan makes it non-walkable so that no route is sent into it. A swimmer steered by
//! keyboard needs no route: to them it is an invisible wall in open water. So on a diving floor that water is walkable after all,
//! with the path nodes the plan chose. Routes go where they went: this only adds ground, and none where it could mislead one.
//!
//! The server takes ground no node stands for: a point there counts as the nearest node's. It crashes only where two nodes share a
//! piece of ground, so opened water never joins two nodes'. A click to or from such water may find no way.

use std::collections::{HashMap, HashSet};

use super::plan::{Walk, original_walks, walkmesh_raw};
use super::{MAT_GRASS, MAT_NONWALK, TILE, tile_level, tiles_x, transition};
use crate::pathnode::{self, Regions};
use crate::{heightmap, seams};

/// How near (m) the walked floor of the water a face's corners lie to be on it, not on a deck or a top over it.
const ON_FLOOR: f32 = 0.05;

/// Opens the water of `walks` the plan shut (see the module comment), when the area has a diving floor; `nodes` its path nodes.
pub(super) fn open(walks: &mut [Walk], nodes: &[(char, u8)]) {
    if !heightmap::current().is_some_and(|h| h.dive_floor().is_some()) {
        return;
    }
    let shut: Vec<Vec<bool>> = original_walks()
        .iter()
        .enumerate()
        .map(|(i, kept)| if kept.is_some() { vec![false; walks[i].faces.len()] } else { shut_water(i, &walks[i]) })
        .collect();
    let opened = openable(walks, nodes, shut, tiles_x());
    let mut count = 0;
    for (w, opened) in walks.iter_mut().zip(&opened) {
        for ((_, m), _) in w.faces.iter_mut().zip(opened).filter(|(_, o)| **o) {
            *m = MAT_GRASS;
            count += 1;
        }
    }
    if std::env::var_os("LS_DEBUG_PLAN").is_some() {
        progress!("  water opened again: {count} faces");
    }
}

/// The faces of tile `i`'s walkmesh `w` on the water's floor that are walkable on their own (before the plan).
fn shut_water(i: usize, w: &Walk) -> Vec<bool> {
    let (tx, ty) = (i % tiles_x(), i / tiles_x());
    let raw = walkmesh_raw(tx, ty);
    if raw.faces.len() != w.faces.len() {
        return vec![false; w.faces.len()];
    }
    let (ox, oy, base) = (tx as f32 * TILE + TILE / 2.0, ty as f32 * TILE + TILE / 2.0, tile_level(tx, ty) as f32 * transition());
    let hm = heightmap::current();
    let on_water = |f: &[u32; 3]| {
        let c = f.map(|v| w.verts[v as usize]);
        let mid = [0, 1].map(|k| (c[0][k] + c[1][k] + c[2][k]) / 3.0);
        hm.as_ref().is_some_and(|h| {
            h.water_at(mid[0] + ox, mid[1] + oy).is_some()
                && c.iter().all(|v| h.dive_at(v[0] + ox, v[1] + oy).is_some_and(|z| (z - base - v[2]).abs() < ON_FLOOR))
        })
    };
    let faces = w.faces.iter().zip(&raw.faces);
    faces.map(|((f, m), (r, open))| *m == MAT_NONWALK && *open != MAT_NONWALK && f == r && on_water(f)).collect()
}

/// Which of the `shut` faces (by tile, `width` tiles across) can be walkable, `nodes` as they are: those that lead on to
/// walkable ground, open on both sides of a tile's border, that join no two nodes of a tile and mislead no route's crossing.
fn openable(walks: &[Walk], nodes: &[(char, u8)], mut shut: Vec<Vec<bool>>, width: usize) -> Vec<Vec<bool>> {
    let layouts = pathnode::layouts();
    let height = walks.len() / width.max(1);
    let regions = |i: usize, with: Option<&[bool]>| {
        let w = &walks[i];
        let verts: Vec<[f32; 3]> = w.verts.iter().map(|v| [v[0] + TILE / 2.0, v[1] + TILE / 2.0, v[2]]).collect();
        let open = |k: usize| w.faces[k].1 != MAT_NONWALK || with.is_some_and(|s| s[k]);
        let faces: Vec<([u32; 3], bool)> = w.faces.iter().enumerate().map(|(k, (f, _))| (*f, open(k))).collect();
        Regions::strict(&verts, &faces, &pathnode::edge_points(layouts))
    };
    let links = Links::new(walks, width);
    links.drop_unmet(walks, &mut shut);
    links.drop_unreached(walks, &mut shut);
    let before: Vec<Regions> = (0..walks.len()).map(|i| regions(i, None)).collect();
    // Each tile's layout and the ground its nodes stand for.
    let planned: Vec<Option<pathnode::Planned<'_>>> = nodes
        .iter()
        .zip(&before)
        .map(|(&n, r)| layouts.iter().find(|l| (l.letter, l.orientation) == n).and_then(|l| r.planned(l)))
        .collect();
    loop {
        let after: Vec<Option<Regions>> = (0..walks.len()).map(|i| shut[i].contains(&true).then(|| regions(i, Some(&shut[i])))).collect();
        let sides = |i: usize| (&before[i], after[i].as_ref().unwrap_or(&before[i]));
        let mut wrong: HashSet<(usize, usize)> = HashSet::new();
        for (t, plan) in planned.iter().enumerate() {
            let Some(plan) = plan else { continue };
            if after[t].as_ref().is_some_and(|r| !plan.apart(r)) {
                wrong.extend((0..shut[t].len()).filter(|&f| shut[t][f]).map(|f| (t, f)));
                continue;
            }
            for p in plan.exits() {
                let Some(n) = pathnode::beside(t, p, width, height) else { continue };
                let Some(other) = planned[n].as_ref().filter(|_| after[t].is_some() || after[n].is_some()) else { continue };
                for (here, there) in plan.misled(p, sides(t), other, sides(n)) {
                    wrong.extend(sides(t).1.faces_at(here).filter(|&f| shut[t][f]).map(|f| (t, f)));
                    wrong.extend(sides(n).1.faces_at(there).filter(|&f| shut[n][f]).map(|f| (n, f)));
                }
            }
        }
        if wrong.is_empty() {
            return shut;
        }
        if std::env::var_os("LS_DEBUG_PLAN").is_some() {
            let tiles: std::collections::BTreeSet<usize> = wrong.iter().map(|w| w.0).collect();
            progress!("  water left shut for the routes' sake: {} faces, tiles {tiles:?}", wrong.len());
        }
        for (t, f) in wrong {
            shut[t][f] = false;
        }
        links.drop_unmet(walks, &mut shut);
        links.drop_unreached(walks, &mut shut);
    }
}

/// Which faces of the area's walkmeshes meet, within a tile and across its borders. A face is (tile, its place there).
struct Links {
    next: HashMap<(usize, usize), Vec<(usize, usize)>>,
    /// The two faces of each piece of a tile's border.
    borders: Vec<[(usize, usize); 2]>,
    /// The faces on a border whose other side has no edge like theirs (an original tile's an import keeps).
    odd: Vec<(usize, usize)>,
}

impl Links {
    fn new(walks: &[Walk], width: usize) -> Links {
        let mut next: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();
        let mut sides: HashMap<_, Vec<(usize, usize)>> = HashMap::new();
        for (t, w) in walks.iter().enumerate() {
            let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
            for (k, (f, _)) in w.faces.iter().enumerate() {
                for e in 0..3 {
                    let (a, b) = (f[e], f[(e + 1) % 3]);
                    edges.entry((a.min(b), a.max(b))).or_default().push(k);
                }
            }
            for pair in edges.values().filter(|p| p.len() == 2) {
                next.entry((t, pair[0])).or_default().push((t, pair[1]));
                next.entry((t, pair[1])).or_default().push((t, pair[0]));
            }
            let origin = ((t % width) as f32 * TILE, (t / width) as f32 * TILE);
            let mesh = seams::TileMesh {
                locked: Vec::new(),
                origin,
                verts: w.verts.clone(),
                faces: w.faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect(),
            };
            for (seg, f) in seams::border_faces(&mesh, TILE) {
                sides.entry(seg).or_default().push((t, f));
            }
        }
        // (the area's own edge: tile middles at whole tiles, so its sides lie half a tile out)
        let mm = |tiles: usize| ((tiles as f32 - 0.5) * TILE * 1000.0) as i64;
        let (east, north, west) = (mm(width), mm(walks.len() / width.max(1)), mm(0));
        let outer = |((ax, ay), (bx, by)): ((i64, i64), (i64, i64))| {
            (ax == bx && (ax == west || ax == east)) || (ay == by && (ay == west || ay == north))
        };
        let (mut borders, mut odd) = (Vec::new(), Vec::new());
        for (seg, s) in sides {
            match s[..] {
                [a, b] => borders.push([a, b]),
                _ if outer(seg) => {}
                _ => odd.extend(s),
            }
        }
        for &[a, b] in &borders {
            next.entry(a).or_default().push(b);
            next.entry(b).or_default().push(a);
        }
        Links { next, borders, odd }
    }

    /// Takes from `shut` the faces on a border whose other side stays shut: both sides must agree.
    fn drop_unmet(&self, walks: &[Walk], shut: &mut [Vec<bool>]) {
        for &(t, f) in &self.odd {
            shut[t][f] = false;
        }
        for (a, b) in self.borders.iter().flat_map(|&[a, b]| [(a, b), (b, a)]) {
            if walks[b.0].faces[b.1].1 == MAT_NONWALK && !shut[b.0][b.1] {
                shut[a.0][a.1] = false;
            }
        }
    }

    /// Takes from `shut` the faces no walkable ground leads to over the others.
    fn drop_unreached(&self, walks: &[Walk], shut: &mut [Vec<bool>]) {
        let faces = |t: usize| (0..walks[t].faces.len()).map(move |f| (t, f));
        let mut todo: Vec<_> = (0..walks.len()).flat_map(faces).filter(|&(t, f)| walks[t].faces[f].1 != MAT_NONWALK).collect();
        let mut left = shut.to_vec();
        while let Some(at) = todo.pop() {
            for &(t, f) in self.next.get(&at).into_iter().flatten() {
                if std::mem::take(&mut left[t][f]) {
                    todo.push((t, f));
                }
            }
        }
        for (shut, left) in shut.iter_mut().flatten().zip(left.iter().flatten()) {
            *shut &= !left;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples along a tile's side, and the metres between them.
    const N: usize = 17;
    const STEP: f32 = 0.625;

    /// A tile's flat walkmesh, each face walkable where `walk` takes its middle (tile coordinates).
    fn tile(walk: impl Fn(f32, f32) -> bool) -> Walk {
        let verts = (0..N * N).map(|k| [(k % N) as f32 * STEP - 5.0, (k / N) as f32 * STEP - 5.0, 0.0]).collect::<Vec<_>>();
        let cells = (0..(N - 1) * (N - 1)).map(|k| (k / (N - 1) * N + k % (N - 1)) as u32);
        let n = N as u32;
        let faces = cells.flat_map(|a| [[a, a + 1, a + n + 1], [a, a + n + 1, a + n]]);
        let middle = |f: [u32; 3], k: usize| f.iter().map(|&v| verts[v as usize][k]).sum::<f32>() / 3.0 + 5.0;
        let faces = faces.map(|f| (f, if walk(middle(f, 0), middle(f, 1)) { MAT_GRASS } else { MAT_NONWALK })).collect();
        Walk::new(verts, faces)
    }

    /// The faces of `tile(water)` that are walkable.
    fn water(at: impl Fn(f32, f32) -> bool) -> Vec<bool> {
        tile(at).faces.iter().map(|(_, m)| *m != MAT_NONWALK).collect()
    }

    fn count(v: &[bool]) -> usize {
        v.iter().filter(|o| **o).count()
    }

    /// The layout with the most exits of those with `nodes` nodes that fit `w`.
    fn fitting(w: &Walk, nodes: usize) -> (char, u8) {
        let layouts = pathnode::layouts();
        let verts: Vec<_> = w.verts.iter().map(|v| [v[0] + 5.0, v[1] + 5.0, v[2]]).collect();
        let faces: Vec<_> = w.faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect();
        let r = Regions::strict(&verts, &faces, &pathnode::edge_points(layouts));
        let fit = layouts.iter().filter(|l| l.nodes.len() == nodes && r.allows(l));
        fit.max_by_key(|l| l.nodes.iter().map(Vec::len).sum::<usize>()).map(|l| (l.letter, l.orientation)).expect("a layout fits")
    }

    #[test]
    fn water_opens_on_both_sides_of_a_border_or_neither() {
        // West: a cliff's top in the south, shut water in the north. East: water, its west edge shut up to y = 8.
        let walks = [tile(|_, y| y < 5.0), tile(|x, _| x > 2.5)];
        let nodes = [fitting(&walks[0], 1), fitting(&walks[1], 1)];
        let west = water(|_, y| y > 6.25);
        let all = openable(&walks, &nodes, vec![west.clone(), water(|x, _| x < 2.5)], 2);
        assert_eq!(all[0], west, "all the water in the north opens");
        // The border's northern metre alone can open in the east: the west opens there, and stays shut on the border south of it.
        let part = openable(&walks, &nodes, vec![west.clone(), water(|x, y| x < 2.5 && y > 8.75)], 2);
        let left = (0..west.len()).filter(|&f| west[f] && !part[0][f]);
        let kept: Vec<[u32; 3]> = left.map(|f| walks[0].faces[f].0).collect();
        assert_eq!(kept.len(), 4, "{kept:?}");
        for f in kept {
            let c = f.map(|v| walks[0].verts[v as usize]);
            assert!(c.iter().filter(|v| v[0] == 5.0).count() == 2 && c.iter().all(|v| v[1] <= 3.75), "{c:?}");
        }
    }

    #[test]
    fn water_nothing_leads_to_stays_shut() {
        let walks = [tile(|_, y| y < 5.0)];
        let open = openable(&walks, &[fitting(&walks[0], 1)], vec![water(|_, y| y > 6.25)], 1);
        assert_eq!(count(&open[0]), 0);
    }

    #[test]
    fn water_that_would_join_two_nodes_stays_shut() {
        let walks = [tile(|x, _| !(3.75..6.25).contains(&x))];
        let between = water(|x, _| (3.75..6.25).contains(&x));
        let two = openable(&walks, &[fitting(&walks[0], 2)], vec![between.clone()], 1);
        assert_eq!(count(&two[0]), 0);
        // (beside one of them alone it opens)
        let beside = water(|x, _| (3.75..5.0).contains(&x));
        assert_eq!(openable(&walks, &[fitting(&walks[0], 2)], vec![beside.clone()], 1)[0], beside);
    }
}
