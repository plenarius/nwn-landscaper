// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The area plan: each tile's walkmesh and PathNode layout, worked out together so the engine's pathing can cross every
//! tile edge, and the in-tile crossings too costly for it cut.

use super::{
    CLIFF_OVERRIDE, FLAT_OVERRIDE, MAT_GRASS, MAT_NONWALK, TILE, WALKABLE_NZ, flat, normal_z, rugged, tile_level, tiles_x, tiles_y,
    transition,
};
use crate::{heightmap, mincut, pathnode, rtin, seams, sim};

/// One tile's walkmesh, as written to its `.wok`.
#[derive(Clone)]
pub(crate) struct Walk {
    /// The vertices, tile-centred (m).
    pub(crate) verts: Vec<[f32; 3]>,
    /// The faces, each with its surfacemat.2da row.
    pub(crate) faces: Vec<([u32; 3], u32)>,
    /// Faces made non-walkable on purpose (masonry, untangle's cuts): hole filling must leave them alone. Empty: none.
    locked: Vec<bool>,
}

impl Walk {
    /// This walkmesh with its faces under `z` made non-walkable, and kept so, but those `keep` takes (by face).
    pub(super) fn shut_below(mut self, z: f32, keep: impl Fn(&Walk, [u32; 3]) -> bool) -> Walk {
        let low: Vec<bool> = self
            .faces
            .iter()
            .map(|(f, _)| f.iter().map(|&v| self.verts[v as usize][2]).sum::<f32>() / 3.0 < z && !keep(&self, *f))
            .collect();
        for ((_, m), &low) in self.faces.iter_mut().zip(&low) {
            if low {
                *m = MAT_NONWALK;
            }
        }
        if self.locked.is_empty() {
            self.locked = low;
        } else {
            for (locked, low) in self.locked.iter_mut().zip(low) {
                *locked |= low;
            }
        }
        self
    }

    /// A walkmesh of these vertices and faces.
    pub(super) fn new(verts: Vec<[f32; 3]>, faces: Vec<([u32; 3], u32)>) -> Walk {
        Walk { verts, faces, locked: Vec::new() }
    }

    /// This walkmesh with fewer faces where it is plain (simplify.rs), as the tile's files carry it.
    pub(super) fn simplified(&self) -> Walk {
        let (verts, faces) = super::simplify::walkmesh(&self.verts, &self.faces);
        Walk { verts, faces, locked: Vec::new() }
    }
}

/// Walkmesh height error allowed (m) when simplifying.
const WALK_ERROR: f32 = 0.25;
/// Walkmesh samples a tile side (2^k + 1): 0.625 m apart.
const WALK_SAMPLES: usize = 17;
/// LS_SAMPLES overrides WALK_SAMPLES (2^k + 1), for experiments.
fn walk_samples() -> usize {
    std::env::var("LS_SAMPLES").ok().and_then(|v| v.parse().ok()).unwrap_or(WALK_SAMPLES)
}

/// A tile's walkmesh: an RTIN over the terrain (see rtin.rs), split where the height error exceeds WALK_ERROR or walkability changes.
/// A tile's walkmesh, from the area plan (see `area_plan`).
pub(crate) fn walkmesh(tx: usize, ty: usize) -> Walk {
    area_plan().0[ty * tiles_x() + tx].clone()
}

/// The whole area's walkmeshes and PathNode layouts, worked out together and
/// kept for the terrain variant last asked for (a new load of the terrain is a
/// new variant, so an older plan is never asked for again):
/// 1. each tile's walkmesh on its own (RTIN);
/// 2. shared edges reconciled (seams.rs: small pieces pruned, edge segments
///    walkable only if walkable on both sides);
/// 3. layouts chosen (pathnode.rs);
/// 4. walkable regions touching a tile edge that no layout node owns are
///    made non-walkable (the engine has no node for them, so a crossing
///    landing there fails), then back to 2, until nothing changes;
/// 5. on a diving floor, the water step 4 shut opened again (open_water.rs).
pub(crate) fn area_plan() -> std::sync::Arc<(Vec<Walk>, Vec<(char, u8)>)> {
    use std::sync::atomic::Ordering::Relaxed;
    type Plan = std::sync::Arc<(Vec<Walk>, Vec<(char, u8)>)>;
    type Variant = (u32, u8, bool, bool, usize, u64);
    static CACHE: std::sync::Mutex<Option<(Variant, Plan)>> = std::sync::Mutex::new(None);
    let terrain = heightmap::current().map_or(0, |h| h.serial);
    // (Not LS_WALK_ERROR: an environment variable stays the same for the whole process.)
    let variant = (CLIFF_OVERRIDE.load(Relaxed), FLAT_OVERRIDE.load(Relaxed), flat(), rugged(), walk_samples(), terrain);
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((v, plan)) = cache.as_ref()
        && *v == variant
    {
        return plan.clone();
    }
    // (The plan before goes first: a 32 by 32 one holds a few megabytes of walkmeshes.)
    *cache = None;
    let plan: Plan = {
        let t0 = std::time::Instant::now();
        let mut kept = kept_tiles();
        // Bridges: the deck layer first, for every tile; the tiles not stacked are held as it has them (stack.rs).
        let view = super::stack::deck_view(&kept);
        if let Some(v) = &view {
            v.hold(&mut kept);
        }
        let mut walks: Vec<Walk> = (0..tiles_x() * tiles_y())
            .map(|i| match &kept[i] {
                Some((w, ..)) => w.clone(),
                None => walkmesh_raw(i % tiles_x(), i / tiles_x()),
            })
            .collect();
        if std::env::var_os("LS_TIMING").is_some() {
            progress!("  walkmeshes {:.2}s", t0.elapsed().as_secs_f32());
        }
        let mut nodes = plan_rounds_with(&mut walks, &kept);
        // Experimental, opt-in: its cuts are undone by hole filling and it is slow (FINDINGS "Time budget").
        if std::env::var_os("LS_OLD_SEAMS").is_none() && std::env::var_os("LS_UNTANGLE").is_some() {
            nodes = untangle(&mut walks, nodes);
        }
        super::open_water::open(&mut walks, &nodes);
        if let Ok(spec) = std::env::var("LS_DEBUG_SEAM") {
            // "a,b": tiles a and b; print each one's faces touching their shared edge.
            let ts: Vec<usize> = spec.split(',').filter_map(|v| v.parse().ok()).collect();
            for &t in &ts {
                let w = &walks[t];
                let mut segs: Vec<String> = Vec::new();
                for (f, m) in &w.faces {
                    for k in 0..3 {
                        let (p, q) = (w.verts[f[k] as usize], w.verts[f[(k + 1) % 3] as usize]);
                        if (p[0] - q[0]).abs() < 1e-3 && p[0].abs() >= 4.999 {
                            let ox = (t % tiles_x()) as f32 * TILE + TILE / 2.0;
                            let oy = (t / tiles_x()) as f32 * TILE + TILE / 2.0;
                            segs.push(format!(
                                "x{:.2} y{:.2}-{:.2}:{}",
                                p[0] + ox,
                                p[1].min(q[1]) + oy,
                                p[1].max(q[1]) + oy,
                                if *m == MAT_NONWALK { "." } else { "#" }
                            ));
                        }
                    }
                }
                segs.sort();
                progress!("tile {t}: {}", segs.join(" "));
            }
        }
        print_path_nodes(&nodes);
        let plan = std::sync::Arc::new((walks, nodes));
        super::stack::remember(&plan, view);
        plan
    };
    *cache = Some((variant, plan.clone()));
    plan
}

/// Tile `i`'s walkmesh placed in the area, for the checks that look across tile edges.
pub(super) fn tile_mesh(i: usize, w: &Walk) -> seams::TileMesh {
    seams::TileMesh {
        locked: w.locked.clone(),
        origin: ((i % tiles_x()) as f32 * TILE + TILE / 2.0, (i / tiles_x()) as f32 * TILE + TILE / 2.0),
        verts: w.verts.clone(),
        faces: w.faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect(),
    }
}

/// Each tile planned as the original tileset's (its walkmesh as placed, walkable as surfacemat.2da says, and its path node in the
/// area's frame): those an import keeps, and the rebuilt ones whose ground walks as the original's where nothing has changed since
/// the import ([`verdict`]): on the original's walkmesh all over where nothing new walks ([`Verdict::Held`]), else there only, and
/// on their own ground where it changed ([`mixed`]). Their own model is drawn over it. The plan fits the other tiles to these; they
/// never change. So a passage the original tile lets a creature through stays open, however the Landscaper's own sampling would
/// close it, and the original's path node still serves it.
pub(crate) fn original_walks() -> std::sync::Arc<Vec<Option<(Walk, char, u8)>>> {
    type Walks = std::sync::Arc<Vec<Option<(Walk, char, u8)>>>;
    static CACHE: std::sync::Mutex<Option<(u64, Walks)>> = std::sync::Mutex::new(None);
    let serial = heightmap::current().map_or(0, |h| h.serial);
    if let Some((s, w)) = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
        && *s == serial
    {
        return w.clone();
    }
    let n = tiles_x() * tiles_y();
    let found: Vec<Option<(Walk, char, u8)>> = match crate::keep::original_tiles() {
        Some(originals) if originals.tiles.len() == n => {
            let game = crate::models::game().ok();
            let surfacemat = game.and_then(|g| g.table("surfacemat").ok());
            let walkable = |m: u32| surfacemat.as_ref().and_then(|t| t.get(m as usize, "Walk")).is_some_and(|v| v.trim() == "1");
            let changes = game.and_then(|g| changes_since_import(g, &originals.name));
            let tiles: Vec<usize> = (0..n).collect();
            in_parallel(&tiles, |i| {
                let t = originals.tiles[i].as_ref()?;
                let (tx, ty) = (i % tiles_x(), i / tiles_x());
                let kept = crate::keep::kept(tx, ty).is_some();
                let faces = game.and_then(|g| crate::keep::walkmesh(g, &t.model, t.orientation).ok())?;
                let shift = if kept { 0.0 } else { t.height as f32 * originals.transition - tile_level(tx, ty) as f32 * transition() };
                let walk = original_walk(&faces, &walkable, shift);
                let layout = (t.path_node, crate::keep::area_path_orientation(t));
                if kept {
                    return Some((walk, layout.0, layout.1));
                }
                let (ox, oy, base) = ((tx as f32 + 0.5) * TILE, (ty as f32 + 0.5) * TILE, tile_level(tx, ty) as f32 * transition());
                let point = |x: f32, y: f32| {
                    let (z, blocked) = super::terrain::walk_point(ox + x, oy + y, AS_STEP);
                    (z - base, blocked)
                };
                // (A bridge's deck over it is the Landscaper's own: such a tile is built as ever.)
                let n = (TILE / AS_STEP).round() as usize;
                let decked = super::stack::pressed().is_some_and(|p| {
                    (0..=n * n + 2 * n).any(|k| {
                        p.on_deck(ox - TILE / 2.0 + (k % (n + 1)) as f32 * AS_STEP, oy - TILE / 2.0 + (k / (n + 1)) as f32 * AS_STEP)
                    })
                });
                let here =
                    if decked { Err("a bridge's deck") } else { changes.as_ref().map(|c| c.on(tx, ty)).ok_or("no record of the import") };
                let reused = here.and_then(|c| {
                    // (Its cost as the game searches it: simplified, as the export writes it.)
                    let cost = |w: &Walk| costliest_crossing(i, &w.simplified(), layout);
                    reuse(&walk, &point, &c, layout, &|w| super::tile::split_by_surface(w, tx, ty), &cost)
                });
                if std::env::var_os("LS_DEBUG_ORIGINAL").is_some() {
                    progress!(
                        "original walkmesh: tile {tx:02}{ty:02}: {}",
                        reused.as_ref().map_or_else(
                            |why| format!("rebuilt: {why}"),
                            |(w, how)| {
                                let cost = costliest_crossing(i, &w.simplified(), layout);
                                format!("{how}: {} faces, crossing cost {cost}", w.faces.len())
                            }
                        )
                    );
                }
                reused.ok().map(|(w, _)| (w, layout.0, layout.1))
            })
        }
        _ => vec![None; n],
    };
    let walks: Walks = std::sync::Arc::new(found);
    *CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((serial, walks.clone()));
    walks
}

/// What a rebuilt tile with original walkmesh `original`, ground `point` (as [`verdict`]), `changes` since import and the original's
/// path node `layout` is planned on, and how, each split where the surface changes (`split`): the original's walkmesh where
/// [`verdict`] holds it all; else merged with the tile's own ground where walking there differs ([`mixed`]), coarsely, or
/// failing that finely. A merge must walk as the ground does everywhere ([`walks_as`]; ground too steep to walk blocks, and
/// blocking where the original blocks too is no worse), keep every gap the ground has open ([`keeps_passages`]), the layout
/// serve it as it did the original ([`served`]), and the game's in-tile search across it cost no more than its limit (`cost`). Else (Err, why) it is built as any rebuilt tile.
fn reuse(
    original: &Walk,
    point: &dyn Fn(f32, f32) -> (f32, bool),
    changes: &Changes,
    layout: (char, u8),
    split: &dyn Fn(&Walk) -> Walk,
    cost: &dyn Fn(&Walk) -> i64,
) -> Result<(Walk, &'static str), &'static str> {
    match verdict(point, &Original::new(original), changes) {
        Verdict::Held => return Ok((split(original), "the original's")),
        Verdict::Rebuilt(why) => return Err(why),
        Verdict::Mixed(_) => {}
    }
    let mut why = "";
    let mut tried: Option<Walk> = None;
    for (fine, how) in [(false, "the original's where unchanged"), (true, "the original's where unchanged, merged finely")] {
        let (m, changed) = mixed(original, point, changes, fine);
        if tried.as_ref().is_some_and(|t| t.faces == m.faces && t.verts == m.verts) {
            continue;
        }
        tried = Some(m.clone());
        let m = match merge_holds(original, &m, &changed, point, layout) {
            Ok(m) => split(&m),
            Err(e) => {
                why = e;
                continue;
            }
        };
        if cost(&m) <= CROSSING_LIMIT {
            return Ok((m, how));
        }
        why = "merged with its changes, its path node's crossings cost the game's search past its limit";
    }
    Err(why)
}

/// Merge `m` of `original` ([`mixed`], `changed` its faces of the ground's own) with the ground no node of path node `layout`
/// serves blocked ([`served`]), if it walks as ground `point` does and the layout serves it as it did the original ([`reuse`]);
/// else why not.
fn merge_holds(
    original: &Walk,
    m: &Walk,
    changed: &[bool],
    point: &dyn Fn(f32, f32) -> (f32, bool),
    layout: (char, u8),
) -> Result<Walk, &'static str> {
    // (Where a face of its own ground is too steep to walk, the ground blocks, as on any tile built: the ground's own sampling
    // can't see a slope that short.)
    let steep: Vec<([u32; 3], u32)> = m
        .faces
        .iter()
        .zip(changed)
        .filter(|((f, _), c)| **c && ground_steep(&f.map(|k| m.verts[k as usize]), point))
        .map(|((f, _), _)| (*f, MAT_GRASS))
        .collect();
    let steep = Walk { faces: steep, ..m.clone() };
    let steep = Original::new(&steep);
    let ground = |x: f32, y: f32| {
        let (z, blocked) = point(x, y);
        (z, blocked || steep.at(x, y, z).0.is_some())
    };
    // (Blocked where the original blocks too: no worse than the original.)
    let (merged, o) = (Original::new(m), Original::new(original));
    let as_original = |x: f32, y: f32| {
        let z = ground(x, y).0;
        merged.at(x, y, z).0.is_none() && o.at(x, y, z).0.is_none()
    };
    if !walks_as(&ground, &merged, &as_original) {
        return Err("merged with its changes, it doesn't walk as its ground");
    }
    if !keeps_passages(&o, &merged, &ground) {
        return Err("merged with its changes, it closes a gap its ground has");
    }
    served(original, m, layout).ok_or("merged with its changes, the original's path node doesn't serve it as it did")
}

/// Whether merge `merged` of walkmesh `original` keeps open every gap ground `point` has: from each point (on a grid [`AS_FINE`]
/// apart) the merge walks beside one the ground and the original walk but the merge doesn't, every such point within
/// [`AS_REACH`] on the ground (as the original joins it) is no more than [`AS_DETOUR`] further through the merge's faces, from
/// middle to middle of faces that meet edge to edge, as the game walks them. [`walks_as`] lets a merge block a strip beside where
/// the ground does; across a gate, that strip shuts it, and faces meeting only at a corner don't let creatures through.
fn keeps_passages(original: &Original<'_>, merged: &Original<'_>, point: &dyn Fn(f32, f32) -> (f32, bool)) -> bool {
    let walkable = |w: &Walk| -> Vec<([u32; 3], bool)> { w.faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect() };
    let ro = pathnode::Regions::strict(&original.walk.verts, &walkable(original.walk), &[]);
    // (The merge's walkable faces that meet edge to edge, by position, and their middles.)
    let w = merged.walk;
    let pos = |i: u32| w.verts[i as usize].map(|v| (v * 1000.0).round() as i64);
    let mut edges: std::collections::HashMap<_, Vec<usize>> = Default::default();
    for (k, (f, _)) in w.faces.iter().enumerate().filter(|(_, (_, m))| *m != MAT_NONWALK) {
        for e in 0..3 {
            let (a, b) = (pos(f[e]), pos(f[(e + 1) % 3]));
            edges.entry(if a < b { (a, b) } else { (b, a) }).or_default().push(k);
        }
    }
    let mut meets = vec![Vec::new(); w.faces.len()];
    for ks in edges.values() {
        for &a in ks {
            meets[a].extend(ks.iter().copied().filter(|&b| b != a));
        }
    }
    let mid: Vec<glam::Vec3> =
        w.faces.iter().map(|(f, _)| f.iter().map(|&k| glam::Vec3::from(w.verts[k as usize])).sum::<glam::Vec3>() / 3.0).collect();
    // (Each point: its ground's height, the original's region, and the merge's face, if each walks there.)
    let half = TILE / 2.0;
    let n = (TILE / AS_FINE).round() as usize + 1;
    let at = |i: usize| (i as f32 * AS_FINE).clamp(0.05, TILE - 0.05) - half;
    let pts: Vec<Option<(f32, usize, Option<usize>)>> = (0..n * n)
        .map(|k| {
            let (x, y) = (at(k % n), at(k / n));
            let (z, blocked) = point(x, y);
            let r = original.face_at(x, y, z).and_then(|(f, _)| ro.face_region(f)).filter(|_| !blocked)?;
            Some((z, r, merged.face_at(x, y, z).filter(|(_, h)| (h - z).abs() <= AS_HIGH).map(|(f, _)| f)))
        })
        .collect();
    let next = |k: usize| {
        [(!k.is_multiple_of(n)).then(|| k - 1), (k % n + 1 < n).then_some(k + 1), (k >= n).then(|| k - n), (k + n < n * n).then_some(k + n)]
            .into_iter()
            .flatten()
    };
    let on_ground =
        |a: usize, b: usize| matches!((pts[a], pts[b]), (Some((za, ra, _)), Some((zb, rb, _))) if ra == rb && (za - zb).abs() <= AS_HIGH);
    let lost = |k: usize| pts[k].is_some_and(|(_, _, f)| f.is_none());
    let face = |k: usize| pts[k].and_then(|(_, _, f)| f);
    let beside: Vec<usize> = (0..n * n).filter(|&k| face(k).is_some() && next(k).any(|q| lost(q) && on_ground(k, q))).collect();
    let is_beside: std::collections::HashSet<usize> = beside.iter().copied().collect();
    let most = AS_REACH * 2.0 + AS_DETOUR;
    // (Where faces meet edge to edge, points along each shared edge no more than half a metre apart, and the faces either side.)
    let mut ways: Vec<([f32; 2], [usize; 2])> = Vec::new();
    let mut ways_of: Vec<Vec<usize>> = vec![Vec::new(); w.faces.len()];
    for ks in edges.values().filter(|ks| ks.len() == 2) {
        let (a, b) = (ks[0], ks[1]);
        let shared: Vec<[f32; 3]> =
            w.faces[a].0.iter().map(|&v| w.verts[v as usize]).filter(|v| w.faces[b].0.iter().any(|&u| w.verts[u as usize] == *v)).collect();
        let [p, q] = [shared[0], shared[shared.len() - 1]];
        let steps = ((p[0] - q[0]).hypot(p[1] - q[1]) / 0.5).ceil().max(1.0) as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            ways_of[a].push(ways.len());
            ways_of[b].push(ways.len());
            ways.push(([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t], [a, b]));
        }
    }
    // (Seen from above, from `p` on face `fp` to `q` on face `fq`, through the edges, no further than `most`.)
    let across = |p: [f32; 2], fp: usize, q: [f32; 2], fq: usize, most: f32| {
        let far = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        if fp == fq {
            return far(p, q) <= most;
        }
        let mut dist: std::collections::HashMap<usize, f32> = Default::default();
        let mut heap = std::collections::BinaryHeap::new();
        for &e in &ways_of[fp] {
            let d = far(p, ways[e].0);
            dist.insert(e, d);
            heap.push(std::cmp::Reverse((d.to_bits(), e)));
        }
        while let Some(std::cmp::Reverse((d, e))) = heap.pop() {
            let d = f32::from_bits(d);
            if d > most {
                return false;
            }
            if d > dist[&e] {
                continue;
            }
            if ways[e].1.contains(&fq) && d + far(ways[e].0, q) <= most {
                return true;
            }
            for &g in &ways[e].1 {
                for &o in &ways_of[g] {
                    let to = d + far(ways[e].0, ways[o].0);
                    if dist.get(&o).is_none_or(|&x| to < x) {
                        dist.insert(o, to);
                        heap.push(std::cmp::Reverse((to.to_bits(), o)));
                    }
                }
            }
        }
        false
    };
    let mut through: std::collections::HashMap<usize, std::collections::HashMap<usize, f32>> = Default::default();
    beside.iter().all(|&b| {
        // (On the ground, in steps of the grid.)
        let mut ground: std::collections::HashMap<usize, u32> = [(b, 0)].into();
        let mut queue = std::collections::VecDeque::from([b]);
        while let Some(k) = queue.pop_front() {
            let d = ground[&k];
            if d as f32 * AS_FINE >= AS_REACH {
                continue;
            }
            for q in next(k) {
                if !ground.contains_key(&q) && on_ground(k, q) {
                    ground.insert(q, d + 1);
                    queue.push_back(q);
                }
            }
        }
        let fb = face(b).unwrap_or_default();
        let merge = through.entry(fb).or_insert_with(|| {
            let mut dist: std::collections::HashMap<usize, f32> = [(fb, 0.0)].into();
            let mut heap = std::collections::BinaryHeap::from([std::cmp::Reverse((0u32, fb))]);
            while let Some(std::cmp::Reverse((d, k))) = heap.pop() {
                let d = f32::from_bits(d);
                if d > dist[&k] || d > most {
                    continue;
                }
                for &q in &meets[k] {
                    let e = d + mid[k].distance(mid[q]);
                    if dist.get(&q).is_none_or(|&o| e < o) {
                        dist.insert(q, e);
                        heap.push(std::cmp::Reverse((e.to_bits(), q)));
                    }
                }
            }
            dist
        });
        let p = |k: usize| [at(k % n), at(k / n)];
        ground.iter().filter(|(q, _)| is_beside.contains(q)).all(|(&q, &d)| {
            let most = d as f32 * AS_FINE + AS_DETOUR;
            // (From face middle to face middle is quick but long across big faces: only past it, measured through the edges.)
            face(q).is_some_and(|fq| merge.get(&fq).is_some_and(|&m| m <= most) || across(p(b), fb, p(q), fq, most))
        })
    })
}

/// Walkmesh `merged` as path node `layout` serves it as it does walkmesh `original`, if it can ([`pathnode::Regions::strict`]):
/// the exits on walkable ground in the original grouped into regions alike (the same as another, or apart), each other exit on
/// none or in its own node's region, each node standing as it did or in its own exits' region, and no two in one region the
/// original kept apart; and the ground at the edge in no region of theirs blocked, as the plan prunes its own tiles, but where it
/// is all the original's, as it was, in no region of theirs there either. A node's exits split apart strand creatures, two nodes
/// in one region crash the game, and ground at the edge no node serves strands those who cross into it. (The original may fail the plan's own
/// test of a layout, [`pathnode::Regions::allows`], and serve in the game.)
fn served(original: &Walk, merged: &Walk, layout: (char, u8)) -> Option<Walk> {
    let layouts = pathnode::layouts();
    let l = layouts.iter().find(|l| (l.letter, l.orientation) == layout)?;
    let edge = pathnode::edge_points(layouts);
    let regions = |w: &Walk| {
        let verts: Vec<[f32; 3]> = w.verts.iter().map(|v| [v[0] + TILE / 2.0, v[1] + TILE / 2.0, v[2]]).collect();
        let faces: Vec<([u32; 3], bool)> = w.faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect();
        pathnode::Regions::strict(&verts, &faces, &edge)
    };
    // (Each exit with its node.)
    let exits: Vec<(usize, pathnode::Pt)> = l.nodes.iter().enumerate().flat_map(|(n, e)| e.iter().map(move |&p| (n, p))).collect();
    let ro = regions(original);
    let was: Vec<Option<usize>> = exits.iter().map(|&(_, p)| ro.region(p)).collect();
    let was_at: Vec<Option<usize>> = l.positions.iter().map(|&p| ro.region_at(p)).collect();
    let rm = regions(merged);
    let kept: Vec<Option<usize>> = exits
        .iter()
        .zip(&was)
        .filter(|(_, w)| w.is_some())
        .map(|(&(_, p), _)| rm.region(p))
        .chain(l.positions.iter().map(|&p| rm.region_at(p)))
        .collect();
    let at_edge = |v: &[f32; 3]| v[0].abs() >= TILE / 2.0 - 1e-3 || v[1].abs() >= TILE / 2.0 - 1e-3;
    let edged: std::collections::HashSet<usize> = (0..merged.faces.len())
        .filter(|&k| merged.faces[k].0.iter().any(|&v| at_edge(&merged.verts[v as usize])))
        .filter_map(|k| rm.face_region(k))
        .collect();
    // (But ground no node served in the original, as it was there: it stays.)
    let reached: Vec<Option<usize>> = was.iter().chain(&was_at).copied().filter(Option::is_some).collect();
    let o = Original::new(original);
    let cut: std::collections::HashSet<usize> = (0..merged.faces.len())
        .filter_map(|k| rm.face_region(k).filter(|r| edged.contains(r) && !kept.contains(&Some(*r))).map(|r| (k, r)))
        .filter(|&(k, _)| {
            let c = merged.faces[k].0.map(|v| merged.verts[v as usize]);
            let mid = [(c[0][0] + c[1][0] + c[2][0]) / 3.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0, (c[0][2] + c[1][2] + c[2][2]) / 3.0];
            o.face_at(mid[0], mid[1], mid[2])
                .filter(|(_, h)| (h - mid[2]).abs() <= AS_HIGH)
                .is_none_or(|(f, _)| reached.contains(&ro.face_region(f)))
        })
        .map(|(_, r)| r)
        .collect();
    let mut pruned = merged.clone();
    for (k, (_, m)) in pruned.faces.iter_mut().enumerate() {
        if rm.face_region(k).is_some_and(|r| cut.contains(&r)) {
            *m = MAT_NONWALK;
        }
    }
    let rp = regions(&pruned);
    let now: Vec<Option<usize>> = exits.iter().map(|&(_, p)| rp.region(p)).collect();
    let now_at: Vec<Option<usize>> = l.positions.iter().map(|&p| rp.region_at(p)).collect();
    // (A region by the first exit the original walks in it: the same grouping, the same labels.)
    let first = |rs: &[Option<usize>], q: Option<usize>| q.and_then(|q| (0..exits.len()).find(|&i| was[i].is_some() && rs[i] == Some(q)));
    let own = |n: usize| (0..exits.len()).find(|&i| exits[i].0 == n && was[i].is_some()).and_then(|i| now[i]);
    let exits_ok = (0..exits.len()).all(|i| match was[i] {
        Some(_) => now[i].is_some() && first(&now, now[i]) == first(&was, was[i]),
        None => now[i].is_none() || now[i] == own(exits[i].0),
    });
    let nodes_ok = (0..l.positions.len()).all(|n| {
        let alike = now_at[n].is_some() == was_at[n].is_some() && first(&now, now_at[n]) == first(&was, was_at[n]);
        alike || (now_at[n].is_some() && now_at[n] == own(n))
    });
    // (Two nodes in one region the original kept apart, whatever their exits.)
    let apart = (0..l.positions.len()).all(|a| {
        (a + 1..l.positions.len()).all(|b| now_at[a].is_none() || now_at[a] != now_at[b] || (was_at[a].is_some() && was_at[a] == was_at[b]))
    });
    (exits_ok && nodes_ok && apart).then_some(pruned)
}

/// A tile's original walkmesh `faces` (tile-centred, each with its surfacemat.2da row) as the plan holds it: walkable where
/// `walkable` says, `shift` metres up (a rebuilt tile's level, not the original's; 0 for a tile kept).
fn original_walk(faces: &[([glam::Vec3; 3], u32)], walkable: &dyn Fn(u32) -> bool, shift: f32) -> Walk {
    let faces: Vec<([glam::Vec3; 3], u32)> = faces.iter().map(|(p, m)| (*p, if walkable(*m) { MAT_GRASS } else { MAT_NONWALK })).collect();
    placed_walk(&faces, shift)
}

/// The most the game's in-tile search spends on one crossing of tile `i` with walkmesh `w` and path node `layout`, on its own (up
/// to a little past [`CROSSING_LIMIT`]). On this thread, its routes not kept: the plan's own are ([`simulate_all`]).
fn costliest_crossing(i: usize, w: &Walk, layout: (char, u8)) -> i64 {
    let n = tiles_x() * tiles_y();
    let mut walks = vec![Walk { verts: Vec::new(), faces: Vec::new(), locked: Vec::new() }; n];
    walks[i] = w.clone();
    let nodes = vec![layout; n];
    let area = sim_area_of(&walks, &nodes);
    let mut worst = 0;
    for (_, from, to) in crossings_of(&area, &nodes, &[i]) {
        let q = sim::Query { intra_cap: CROSSING_LIMIT, ..sim::Query::new(from, to) };
        worst = worst.max(sim::area::simulate(&area, &q, false).stats.intra_used);
        if worst > CROSSING_LIMIT {
            break;
        }
    }
    worst
}

/// Walkmesh faces `faces` (tile-centred, each with its surface) as a [`Walk`], `dz` metres up.
fn placed_walk(faces: &[([glam::Vec3; 3], u32)], dz: f32) -> Walk {
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut at: std::collections::HashMap<[u32; 3], u32> = Default::default();
    let mut index = |p: glam::Vec3| {
        let v = [p.x, p.y, p.z + dz];
        *at.entry(v.map(f32::to_bits)).or_insert_with(|| {
            verts.push(v);
            verts.len() as u32 - 1
        })
    };
    let faces = faces.iter().map(|(p, m)| (p.map(&mut index), *m)).collect();
    Walk { verts, faces, locked: Vec::new() }
}

/// What has changed on a tile since its import (tile-centred), for [`verdict`].
#[derive(Default)]
struct Changes {
    /// The heightmap cells (south-west corner; [`Changes::spacing`] a side) whose ground isn't the import's.
    cells: Vec<[f32; 2]>,
    /// The heightmap's spacing (m).
    spacing: f32,
    /// The footprints of the objects that block walking and weren't imported as they stand (added, moved, or a bridge's).
    blockers: Vec<[[f32; 2]; 3]>,
    /// Where imported objects moved or gone since blocked as imported: it must block still.
    unblocked: Vec<[[f32; 2]; 3]>,
    /// Something the original walkmesh can't stand for: a walkable top added.
    other: bool,
}

/// What has changed since import `name`, every tile's ([`AreaChanges::on`]). None when the import can't be found again, the
/// area's size has changed since, or more than [`AS_DRIFTED`] of its heights have.
fn changes_since_import(game: &mg_rules::GameData, name: &str) -> Option<AreaChanges> {
    let hm = heightmap::current()?;
    let then = crate::import::as_imported(name)?;
    if then.width != hm.tiles * 16 + 1 || then.heights.len() != then.width * (hm.tiles_y * 16 + 1) {
        return None;
    }
    let scene = crate::objects::scene();
    let prefix = format!("{}{name}:", crate::paint::IMPORT).to_ascii_lowercase();
    let mut present = std::collections::HashSet::new();
    let (mut blockers, mut tops) = (Vec::new(), Vec::new());
    for (k, p) in scene.iter().flat_map(|s| s.objects.iter()).enumerate().filter(|(_, p)| !p.halo) {
        // (Past the area's objects: its bridges'.)
        let o = hm.objects.get(k);
        let key = o.and_then(|o| o.model.to_ascii_lowercase().strip_prefix(&prefix).map(str::to_string));
        let imported = o.zip(key.as_ref()).is_some_and(|(o, key)| {
            then.objects
                .get(key)
                .is_some_and(|w| (o.x - w[0]).abs() <= AS_PLACED && (o.y - w[1]).abs() <= AS_PLACED && (o.z - w[2]).abs() <= AS_PLACED)
                && o.bearing.abs() < 1e-4
                && o.tilt == [0.0; 2]
                && o.age.is_none()
                && (o.scale - 1.0).abs() < 1e-4
                && o.solid
        });
        if imported {
            present.extend(key);
            continue;
        }
        if o.is_none_or(|o| o.solid) {
            blockers.extend(p.footprint.iter().copied());
        }
        if o.is_some_and(|o| o.top.is_some() && o.baked) {
            tops.push([[p.min[0], p.min[1]], [p.max[0], p.max[1]]]);
        }
    }
    // (Gone or moved: where it blocked when imported. Unreadable: everywhere near.)
    let mut unblocked = Vec::new();
    for (key, at) in then.objects.iter().filter(|(key, _)| !present.contains(*key)) {
        match crate::models::flat(game, &format!("{prefix}{key}")) {
            Ok(f) => unblocked.extend(f.footprint.iter().map(|t| t.map(|q| [q[0] + at[0], q[1] + at[1]]))),
            Err(_) => tops.push([[at[0] - TILE, at[1] - TILE], [at[0] + TILE, at[1] + TILE]]),
        }
    }
    let changed: Vec<bool> = (0..then.heights.len()).map(|k| (hm.data[k] - then.heights[k]).abs() > AS_GROUND).collect();
    if std::env::var_os("LS_DEBUG_ORIGINAL").is_some() {
        progress!("original walkmesh: {} of {} heights changed since import", changed.iter().filter(|c| **c).count(), changed.len());
    }
    if drifted(&changed) {
        return None;
    }
    Some(AreaChanges { width: then.width, spacing: hm.spacing, changed, blockers, unblocked, other: tops })
}

/// Whether more than [`AS_DRIFTED`] of an area's heights are off the import's (`changed`, each): an import re-read by code that
/// has changed since reads its ground differently, and what changed there can't be told from that.
fn drifted(changed: &[bool]) -> bool {
    changed.iter().filter(|c| **c).count() as f32 > AS_DRIFTED * changed.len() as f32
}

/// What has changed in an area since its import ([`changes_since_import`]).
struct AreaChanges {
    /// Height samples across.
    width: usize,
    /// Their spacing (m).
    spacing: f32,
    /// Each sample: whether its ground isn't the import's.
    changed: Vec<bool>,
    /// The footprints of objects not as imported (area metres).
    blockers: Vec<[[f32; 2]; 3]>,
    /// The footprints imported objects moved or gone since had as imported (area metres).
    unblocked: Vec<[[f32; 2]; 3]>,
    /// The boxes (area metres, low and high corners) of the other changes: walkable tops added (and imported objects gone that
    /// can't be read again).
    other: Vec<[[f32; 2]; 2]>,
}

impl AreaChanges {
    /// Tile (tx, ty)'s.
    fn on(&self, tx: usize, ty: usize) -> Changes {
        let (ox, oy) = ((tx as f32 + 0.5) * TILE, (ty as f32 + 0.5) * TILE);
        let (lo, hi) = ([ox - TILE / 2.0, oy - TILE / 2.0], [ox + TILE / 2.0, oy + TILE / 2.0]);
        let touches = |a: [f32; 2], b: [f32; 2]| a[0] < hi[0] && b[0] > lo[0] && a[1] < hi[1] && b[1] > lo[1];
        let k = (TILE / self.spacing).round() as usize;
        let changed = |i: usize, j: usize| self.changed[j * self.width + i];
        let mut cells = Vec::new();
        for cj in 0..k {
            for ci in 0..k {
                let (i, j) = (tx * k + ci, ty * k + cj);
                if changed(i, j) || changed(i + 1, j) || changed(i, j + 1) || changed(i + 1, j + 1) {
                    cells.push([ci as f32 * self.spacing - TILE / 2.0, cj as f32 * self.spacing - TILE / 2.0]);
                }
            }
        }
        let mine = |ts: &[[[f32; 2]; 3]]| -> Vec<[[f32; 2]; 3]> {
            ts.iter()
                .filter(|t| {
                    let (a, b) = t.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(a, b), q| {
                        ([a[0].min(q[0]), a[1].min(q[1])], [b[0].max(q[0]), b[1].max(q[1])])
                    });
                    touches(a, b)
                })
                .map(|t| t.map(|q| [q[0] - ox, q[1] - oy]))
                .collect()
        };
        Changes {
            cells,
            spacing: self.spacing,
            blockers: mine(&self.blockers),
            unblocked: mine(&self.unblocked),
            other: self.other.iter().any(|[a, b]| touches(*a, *b)),
        }
    }
}

/// What a rebuilt tile takes of its original's walkmesh ([`verdict`]).
#[derive(Debug, PartialEq)]
enum Verdict {
    /// All of it: nothing new on it but where the original blocks ([`Changes`]: each new blocker's footprint over the original's
    /// blocked ground, an imported object's footprint as imported blocked still, each cell whose ground changed blocked in both),
    /// and its ground as it is ([`walks_as`]) the original's.
    Held,
    /// Where nothing changed; for why not all.
    Mixed(&'static str),
    /// None; for why.
    Rebuilt(&'static str),
}

/// What a rebuilt tile with walkmesh `original`, ground `point` (tile-centred: its height over the tile's base and whether it
/// is blocked, as [`super::terrain::walk_point`]) and `changes` since import takes of the original: its ground must walk as the
/// original's where nothing changed ([`walks_as`]), and only a walkable top added takes none.
fn verdict(point: &dyn Fn(f32, f32) -> (f32, bool), original: &Original<'_>, changes: &Changes) -> Verdict {
    if changes.other {
        return Verdict::Rebuilt("a walkable top added");
    }
    let at = |x: f32, y: f32| changes.at(x, y, original, point);
    let near = |x: f32, y: f32| at(x, y) || around(AS_NEAR).iter().any(|(dx, dy)| at(x + dx, y + dy));
    if !walks_as(point, original, &near) {
        return Verdict::Rebuilt("its ground doesn't walk as the original");
    }
    let half = TILE / 2.0;
    let on_tile = |p: &[f32; 2]| p[0].abs() <= half && p[1].abs() <= half;
    if !changes.blockers.iter().all(|t| lattice(t, AS_FINE).filter(on_tile).all(|[x, y]| original.blocked_near(x, y, AS_SNUG))) {
        return Verdict::Mixed("a new blocker where the original walks");
    }
    let blocks = |x: f32, y: f32| point(x, y).1 || around(AS_SNUG).iter().any(|(dx, dy)| point(x + dx, y + dy).1);
    if !changes.unblocked.iter().all(|t| lattice(t, AS_FINE).filter(on_tile).all(|[x, y]| blocks(x, y))) {
        return Verdict::Mixed("an imported object moved or gone, walkable where it blocked");
    }
    let k = (changes.spacing / AS_FINE).ceil() as usize;
    let inset = |a: usize| 0.02 + a as f32 * (changes.spacing - 0.04) / k as f32;
    let cell_ok =
        |&[x0, y0]: &[f32; 2], test: &dyn Fn(f32, f32) -> bool| (0..=k).all(|b| (0..=k).all(|a| test(x0 + inset(a), y0 + inset(b))));
    if !changes.cells.iter().all(|c| cell_ok(c, &|x, y| original.at(x, y, 0.0).0.is_none())) {
        return Verdict::Mixed("ground changed where the original walks");
    }
    if !changes.cells.iter().all(|c| cell_ok(c, &|x, y| point(x, y).1)) {
        return Verdict::Mixed("ground changed where the original blocks, walkable now");
    }
    Verdict::Held
}

/// Original walkmesh `original` with the tile's own ground where walking on it may have changed since import: the cells whose
/// ground changed where either walks, the new blockers' outlines where the original walks, the outlines of imported objects moved
/// or gone where the ground walks now, and beside them where the ground doesn't walk as the original. Each face over any of them
/// is split to the ground's own sampling ([`REFINED`], half that where the ground blocks under part of it), its corners set at
/// the ground's height (but where a face kept shares them), and it walks as the ground does (blocked under any point of it
/// [`AS_FINE`] apart, or too steep); elsewhere as the original. With it, which of its faces are the ground's.
fn mixed(original: &Walk, point: &dyn Fn(f32, f32) -> (f32, bool), changes: &Changes, fine: bool) -> (Walk, Vec<bool>) {
    let o = Original::new(original);
    let half = TILE / 2.0;
    let on_tile = |p: &[f32; 2]| p[0].abs() <= half && p[1].abs() <= half;
    let k = (changes.spacing / AS_FINE).ceil() as usize;
    let s = changes.spacing;
    let cells: Vec<Vec<[f32; 2]>> = changes
        .cells
        .iter()
        .filter(|&&[x0, y0]| {
            (0..=k).any(|b| {
                (0..=k).any(|a| {
                    let (x, y) = (x0 + a as f32 * s / k as f32, y0 + b as f32 * s / k as f32);
                    o.at(x, y, 0.0).0.is_some() || !point(x, y).1
                })
            })
        })
        .map(|&[x0, y0]| vec![[x0, y0], [x0 + s, y0], [x0 + s, y0 + s], [x0, y0 + s]])
        .collect();
    let outlines: Vec<Vec<[f32; 2]>> = changes
        .blockers
        .iter()
        .filter(|t| lattice(t, AS_FINE).filter(on_tile).any(|[x, y]| !o.blocked_near(x, y, AS_SNUG)))
        .chain(changes.unblocked.iter().filter(|t| lattice(t, AS_FINE).filter(on_tile).any(|[x, y]| !point(x, y).1)))
        .map(|t| t.to_vec())
        .collect();
    let over = |shapes: &[Vec<[f32; 2]>], c: &[[f32; 3]; 3]| {
        let t = c.map(|p| [p[0], p[1]]);
        shapes.iter().any(|q| overlaps(&t, q))
    };
    // (And where the ground doesn't walk as the original beside a change, as [`verdict`] lets it.)
    let at = |x: f32, y: f32| changes.at(x, y, &o, point);
    let near = |x: f32, y: f32| at(x, y) || around(AS_NEAR).iter().any(|(dx, dy)| at(x + dx, y + dy));
    let differs = |c: &[[f32; 3]; 3]| {
        let t = c.map(|p| [p[0], p[1]]);
        lattice(&t, AS_STEP).chain(samples_in(&t)).any(|[x, y]| near(x, y) && !walks_as_at(point, &o, x, y))
    };
    // (Where the ground changed, the original no longer stands for it: a patch raised under [`AS_HIGH`] walked at the old height.)
    let high = |x: f32, y: f32| if changes.in_cell(x, y) { AS_MOVED } else { AS_HIGH };
    // (Only where walking there differs from the original, at points [`AS_FINE`] apart: elsewhere it stays the original's.)
    let walks_otherwise = |x: f32, y: f32| {
        let (z, blocked) = point(x, y);
        match o.at(x, y, z) {
            (Some(w), _) if !blocked => (w - z).abs() > high(x, y),
            (Some(_), _) => !o.blocked_near(x, y, AS_SNUG),
            (None, _) => !blocked && !around(AS_SNUG).iter().any(|(dx, dy)| o.at(x + dx, y + dy, z).0.is_some()),
        }
    };
    let otherwise = |c: &[[f32; 3]; 3]| {
        let t = c.map(|p| [p[0], p[1]]);
        lattice(&t, AS_FINE).chain(samples_in(&t)).any(|[x, y]| walks_otherwise(x, y))
    };
    let seen: std::cell::RefCell<std::collections::HashMap<[u32; 9], bool>> = Default::default();
    let touched = |c: &[[f32; 3]; 3]| {
        let key: [u32; 9] = std::array::from_fn(|i| c[i / 3][i % 3].to_bits());
        if let Some(&t) = seen.borrow().get(&key) {
            return t;
        }
        let t = (over(&cells, c) || over(&outlines, c) || differs(c)) && otherwise(c);
        seen.borrow_mut().insert(key, t);
        t
    };
    // (Finer where it is blocked in part: such a face blocks all over, no further from where the ground blocks than walking
    // takes as beside it.)
    let straddles = |c: &[[f32; 3]; 3]| {
        let t = c.map(|p| [p[0], p[1]]);
        let mut blocked = lattice(&t, AS_FINE).map(|[x, y]| point(x, y).1);
        let first = blocked.next();
        blocked.any(|b| Some(b) != first)
    };
    let w = refined_where(original, REFINED, &touched);
    let w = if fine { refined_where(&w, REFINED / 2.0, &|c| touched(c) && straddles(c)) } else { w };
    let changed: Vec<bool> = w.faces.iter().map(|(f, _)| touched(&f.map(|k| w.verts[k as usize]))).collect();
    // (A face the ground's takes only for a corner it moved is split as finely too, its pieces the ground's, and so on out until
    // no face of the ground's is longer: one left whole would walk, or block, all over as the ground at a few points of it.)
    let mut w = Walk { locked: changed, ..w };
    let moved = loop {
        // (A corner an unchanged walkable face shares keeps the original's height where the ground is near it: moved, it would tilt
        // that face off the original's ground. Where the ground isn't, it moves, and that face is the ground's too. An unchanged
        // face that doesn't walk tilts with it, blocking the same ground seen from above.)
        let far: Vec<bool> = w.verts.iter().map(|v| (point(v[0], v[1]).0 - v[2]).abs() > high(v[0], v[1])).collect();
        let changed = &mut w.locked;
        let moved = loop {
            let mut moved = vec![false; w.verts.len()];
            for ((f, _), _) in w.faces.iter().zip(changed.iter()).filter(|(_, c)| **c) {
                for &k in f {
                    moved[k as usize] = true;
                }
            }
            let still = |(f, m): &([u32; 3], u32), c: bool| (!c && *m != MAT_NONWALK).then_some(*f);
            for f in w.faces.iter().zip(changed.iter()).filter_map(|(f, c)| still(f, *c)) {
                for &k in &f {
                    moved[k as usize] &= far[k as usize];
                }
            }
            let mut grew = false;
            for ((f, _), c) in w.faces.iter().zip(changed.iter_mut()).filter(|((_, m), c)| !**c && *m != MAT_NONWALK) {
                if f.iter().any(|&k| moved[k as usize]) {
                    *c = true;
                    grew = true;
                }
            }
            if !grew {
                break moved;
            }
        };
        let n = w.faces.len();
        w = refined_tagged(&w, REFINED, &|_, c| c);
        if fine {
            w = refined_tagged(&w, REFINED / 2.0, &|c, t| t && straddles(c));
        }
        if w.faces.len() == n {
            break moved;
        }
    };
    let changed = std::mem::take(&mut w.locked);
    for (v, _) in w.verts.iter_mut().zip(&moved).filter(|(_, m)| **m) {
        v[2] = point(v[0], v[1]).0;
    }
    let (mut faces, mut mine) = (Vec::with_capacity(w.faces.len()), Vec::with_capacity(w.faces.len()));
    let upright = |f: &[u32; 3]| area_2d(&f.map(|k| [w.verts[k as usize][0], w.verts[k as usize][1]])).abs() < 1e-6;
    for (&(f, m), &c) in w.faces.iter().zip(&changed) {
        // (Upright, the original's or split from one: nothing to walk or block seen from above, and a piece split off one may
        // meet nothing edge to edge.)
        if upright(&f) {
            continue;
        }
        if !c {
            faces.push((f, m));
            mine.push(false);
            continue;
        }
        let corners = f.map(|k| w.verts[k as usize]);
        let flat = corners.map(|p| [p[0], p[1]]);
        // (Its inside, drawn in a little from its edges, which the faces beside it test too.)
        let mid = [(flat[0][0] + flat[1][0] + flat[2][0]) / 3.0, (flat[0][1] + flat[1][1] + flat[2][1]) / 3.0];
        let inner = flat.map(|p| [mid[0] + (p[0] - mid[0]) * 0.9, mid[1] + (p[1] - mid[1]) * 0.9]);
        let blocked = std::iter::once(mid).chain(lattice(&inner, AS_FINE)).any(|[x, y]| point(x, y).1) || ground_steep(&corners, point);
        faces.push((f, if blocked { MAT_NONWALK } else { MAT_GRASS }));
        mine.push(true);
    }
    w.faces = faces;
    (w, mine)
}

/// Whether the ground `point` has under face corners `c` (by its heights there, not the corners': one kept at the original's
/// height beside ground moved isn't a slope) is too steep to walk; so is a face with no normal.
fn ground_steep(c: &[[f32; 3]; 3], point: &dyn Fn(f32, f32) -> (f32, bool)) -> bool {
    let nz = normal_z(&c.map(|p| [p[0], p[1], point(p[0], p[1]).0]), [0, 1, 2]);
    nz.is_nan() || nz < WALKABLE_NZ
}

/// The signed area of triangle `t` seen from above.
fn area_2d(t: &[[f32; 2]; 3]) -> f32 {
    ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1])) / 2.0
}

/// Whether convex polygons `a` and `b` overlap (more than touch), seen from above.
fn overlaps(a: &[[f32; 2]], b: &[[f32; 2]]) -> bool {
    let apart = |p: &[[f32; 2]], q: &[[f32; 2]]| {
        (0..p.len()).any(|i| {
            let (u, v) = (p[i], p[(i + 1) % p.len()]);
            let n = [v[1] - u[1], u[0] - v[0]];
            if n == [0.0, 0.0] {
                return false;
            }
            let proj = |r: &[[f32; 2]]| {
                r.iter().map(|z| z[0] * n[0] + z[1] * n[1]).fold((f32::MAX, f32::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)))
            };
            let ((a0, a1), (b0, b1)) = (proj(p), proj(q));
            let slack = 1e-5 * n[0].hypot(n[1]);
            a1 <= b0 + slack || b1 <= a0 + slack
        })
    };
    !apart(a, b) && !apart(b, a)
}

impl Changes {
    /// Whether walking at (x, y) (tile-centred) may have changed from walkmesh `original`: in a cell whose ground did, under a new
    /// blocker where the original walks, or under an imported object's footprint as imported where the ground (`point`) walks now.
    fn at(&self, x: f32, y: f32, original: &Original<'_>, point: &dyn Fn(f32, f32) -> (f32, bool)) -> bool {
        self.in_cell(x, y)
            || (self.blockers.iter().any(|t| crate::objects::inside(t, x, y)) && !original.blocked_near(x, y, AS_SNUG))
            || (self.unblocked.iter().any(|t| crate::objects::inside(t, x, y)) && !point(x, y).1)
    }

    /// Whether (x, y) (tile-centred) is in a cell whose ground changed, or on its edge.
    fn in_cell(&self, x: f32, y: f32) -> bool {
        let s = self.spacing;
        self.cells.iter().any(|c| (c[0] - 1e-3..=c[0] + s + 1e-3).contains(&x) && (c[1] - 1e-3..=c[1] + s + 1e-3).contains(&y))
    }
}

/// Points of triangle `t` `step` metres apart, and along its edges and at its corners.
pub(super) fn lattice(t: &[[f32; 2]; 3], step: f32) -> impl Iterator<Item = [f32; 2]> + '_ {
    let (lo, hi) =
        t.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(a, b), q| ([a[0].min(q[0]), a[1].min(q[1])], [b[0].max(q[0]), b[1].max(q[1])]));
    let (nx, ny) = (((hi[0] - lo[0]) / step).ceil() as usize, ((hi[1] - lo[1]) / step).ceil() as usize);
    let inner = (0..=ny).flat_map(move |j| (0..=nx).map(move |i| [lo[0] + i as f32 * step, lo[1] + j as f32 * step]));
    let edges = (0..3).flat_map(move |e| {
        let (a, b) = (t[e], t[(e + 1) % 3]);
        let n = ((a[0] - b[0]).hypot(a[1] - b[1]) / step).ceil().max(1.0) as usize;
        (0..n).map(move |s| {
            let w = s as f32 / n as f32;
            [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w]
        })
    });
    inner.filter(move |p| crate::objects::inside(t, p[0], p[1])).chain(edges)
}

/// A tile's original walkmesh, its faces found by a grid [`GRID`] metres a cell.
struct Original<'a> {
    walk: &'a Walk,
    /// Each cell's faces, rows from the south.
    cells: Vec<Vec<u32>>,
}

/// How big (m) a cell of [`Original`]'s grid is.
const GRID: f32 = 0.5;

impl<'a> Original<'a> {
    fn new(walk: &'a Walk) -> Self {
        let n = (TILE / GRID).round() as usize;
        let mut cells = vec![Vec::new(); n * n];
        let cell = |v: f32| (((v + TILE / 2.0) / GRID).floor() as i64).clamp(0, n as i64 - 1) as usize;
        for (k, (f, _)) in walk.faces.iter().enumerate() {
            let c = f.map(|v| walk.verts[v as usize]);
            let (x0, x1) = (c.iter().map(|p| p[0]).fold(f32::MAX, f32::min), c.iter().map(|p| p[0]).fold(f32::MIN, f32::max));
            let (y0, y1) = (c.iter().map(|p| p[1]).fold(f32::MAX, f32::min), c.iter().map(|p| p[1]).fold(f32::MIN, f32::max));
            // (A hair over, as `height_in`'s slack: a point on a cell's edge finds the face beyond it too.)
            for j in cell(y0 - 1e-3)..=cell(y1 + 1e-3) {
                for i in cell(x0 - 1e-3)..=cell(x1 + 1e-3) {
                    cells[j * n + i].push(k as u32);
                }
            }
        }
        Original { walk, cells }
    }

    /// At (x, y): the height of the walkable face there nearest `near`, if any, and whether a blocked face is there too or none
    /// is. On an edge between them, both.
    fn at(&self, x: f32, y: f32, near: f32) -> (Option<f32>, bool) {
        let half = TILE / 2.0;
        if !(-half - 1e-3..=half + 1e-3).contains(&x) || !(-half - 1e-3..=half + 1e-3).contains(&y) {
            return (None, true);
        }
        let n = (TILE / GRID).round() as usize;
        let cell = |v: f32| (((v + half) / GRID).floor() as i64).clamp(0, n as i64 - 1) as usize;
        let (mut walk, mut blocked): (Option<f32>, bool) = (None, false);
        for &k in &self.cells[cell(y) * n + cell(x)] {
            let (f, m) = &self.walk.faces[k as usize];
            let Some(z) = height_in(&f.map(|k| self.walk.verts[k as usize]), x, y) else { continue };
            if *m == MAT_NONWALK {
                blocked = true;
            } else if walk.is_none_or(|w| (z - near).abs() < (w - near).abs()) {
                walk = Some(z);
            }
        }
        (walk, blocked || walk.is_none())
    }

    /// At (x, y): the walkable face there whose height is nearest `near`, and that height.
    fn face_at(&self, x: f32, y: f32, near: f32) -> Option<(usize, f32)> {
        let half = TILE / 2.0;
        if !(-half - 1e-3..=half + 1e-3).contains(&x) || !(-half - 1e-3..=half + 1e-3).contains(&y) {
            return None;
        }
        let n = (TILE / GRID).round() as usize;
        let cell = |v: f32| (((v + half) / GRID).floor() as i64).clamp(0, n as i64 - 1) as usize;
        let mut best: Option<(usize, f32)> = None;
        for &k in &self.cells[cell(y) * n + cell(x)] {
            let (f, m) = &self.walk.faces[k as usize];
            if *m == MAT_NONWALK {
                continue;
            }
            let Some(z) = height_in(&f.map(|k| self.walk.verts[k as usize]), x, y) else { continue };
            if best.is_none_or(|(_, w)| (z - near).abs() < (w - near).abs()) {
                best = Some((k as usize, z));
            }
        }
        best
    }

    /// Whether the original blocks at (x, y) or within `r` of it (eight ways).
    fn blocked_near(&self, x: f32, y: f32, r: f32) -> bool {
        self.at(x, y, 0.0).1 || around(r).iter().any(|(dx, dy)| self.at(x + dx, y + dy, 0.0).1)
    }
}

/// Eight points `r` metres around one.
fn around(r: f32) -> [(f32, f32); 8] {
    let d = r / std::f32::consts::SQRT_2;
    [(r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r), (d, d), (d, -d), (-d, d), (-d, -d)]
}

/// Whether the ground `point` gives (tile-centred: its height over the tile's base and whether it is blocked, as
/// [`super::terrain::walk_point`]) walks as walkmesh `original` does, every [`AS_STEP`] over the tile: walkable or not alike, but
/// within [`AS_NEAR`] of where the original's changes, and the same height (within [`AS_HIGH`]) where both are walkable; but
/// where `skip` holds. How near the import's own ground came to the original's.
fn walks_as(point: &dyn Fn(f32, f32) -> (f32, bool), original: &Original<'_>, skip: &dyn Fn(f32, f32) -> bool) -> bool {
    let n = (TILE / AS_STEP).round() as usize;
    (0..=n).all(|j| {
        (0..=n).all(|i| {
            let (x, y) =
                ((i as f32 * AS_STEP).clamp(0.05, TILE - 0.05) - TILE / 2.0, (j as f32 * AS_STEP).clamp(0.05, TILE - 0.05) - TILE / 2.0);
            skip(x, y) || walks_as_at(point, original, x, y)
        })
    })
}

/// The points [`walks_as`] samples in triangle `t` (tile-centred), its edges included.
fn samples_in(t: &[[f32; 2]; 3]) -> impl Iterator<Item = [f32; 2]> + '_ {
    let n = (TILE / AS_STEP).round() as i64;
    let at = |i: i64| (i as f32 * AS_STEP).clamp(0.05, TILE - 0.05) - TILE / 2.0;
    let index = |v: f32| ((v + TILE / 2.0) / AS_STEP).floor() as i64;
    let (lo, hi) =
        t.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(a, b), q| ([a[0].min(q[0]), a[1].min(q[1])], [b[0].max(q[0]), b[1].max(q[1])]));
    let (i0, i1) = ((index(lo[0]) - 1).max(0), (index(hi[0]) + 1).min(n));
    let (j0, j1) = ((index(lo[1]) - 1).max(0), (index(hi[1]) + 1).min(n));
    let flat = t.map(|p| [p[0], p[1], 0.0]);
    (j0..=j1).flat_map(move |j| (i0..=i1).map(move |i| [at(i), at(j)])).filter(move |p| height_in(&flat, p[0], p[1]).is_some())
}

/// [`walks_as`] at (x, y).
fn walks_as_at(point: &dyn Fn(f32, f32) -> (f32, bool), original: &Original<'_>, x: f32, y: f32) -> bool {
    let (z, blocked) = point(x, y);
    let (walk, its_blocked) = original.at(x, y, z);
    if blocked {
        // (Blocked where the original walks: only beside where it stops.)
        return its_blocked || original.blocked_near(x, y, AS_NEAR);
    }
    match walk {
        Some(w) => (w - z).abs() <= AS_HIGH,
        // (Walkable where the original isn't: only beside where it walks, at the height.)
        None => around(AS_NEAR).iter().any(|(dx, dy)| original.at(x + dx, y + dy, z).0.is_some_and(|w| (w - z).abs() <= AS_HIGH)),
    }
}

/// How far apart (m) [`walks_as`] samples a tile.
const AS_STEP: f32 = 0.25;
/// How far (m) heights may differ where a rebuilt tile walks as its original ([`walks_as`]): the import's own sampling of it.
const AS_HIGH: f32 = 0.5;
/// How far (m) heights may differ in a cell whose ground changed since import ([`mixed`]): rounding.
const AS_MOVED: f32 = 0.05;
/// How near (m) to where the original's walkable ground ends a point walkable in only one of them may lie ([`walks_as`]).
const AS_NEAR: f32 = 0.3;
/// How far (m) on the ground [`keeps_passages`] looks from beside ground a merge blocks.
const AS_REACH: f32 = 2.0;
/// How much further (m) than on the ground [`keeps_passages`] lets a merge's way round ground it blocks be: more than a merge's
/// faces block beside the ground's, less than round a fence with a gate shut.
const AS_DETOUR: f32 = 3.0;
/// How far apart (m) [`verdict`] tests a new blocker's footprint and a changed cell.
const AS_FINE: f32 = 0.1;
/// How near (m) the original's blocked ground a new blocker's footprint may reach ([`verdict`]): rounding.
const AS_SNUG: f32 = 0.02;
/// How far (m) an imported object may lie from where it was imported and stand as imported: the editor keeps millimetres.
const AS_PLACED: f32 = 0.002;
/// How far (m) a height sample may lie from the import's and be its ground still: the editor keeps millimetres.
const AS_GROUND: f32 = 0.005;
/// The share of an area's heights changed since its import past which [`changes_since_import`] holds no record of it.
const AS_DRIFTED: f32 = 0.9;
/// The longest edge (m) of a face of an original walkmesh where the tile's own ground has changed ([`mixed`]), or the surface
/// painted on it does ([`super::tile::surfaced_with`]): the ground's own sampling.
pub(super) const REFINED: f32 = 0.625;

/// Walkmesh `w` with each edge longer than `longest` of the faces `pick` takes (by corners) split in half, until none is; each
/// face split from one keeps its surface. The same edge splits alike either side, so the faces still meet edge to edge; elsewhere
/// the faces stay as they were, the game searching no more of them than it must.
pub(super) fn refined_where(w: &Walk, longest: f32, pick: &dyn Fn(&[[f32; 3]; 3]) -> bool) -> Walk {
    refined_tagged(w, longest, &|c, _| pick(c))
}

/// [`refined_where`], `pick` also given each face's lock (false where `w` has none), which each face split from one keeps.
fn refined_tagged(w: &Walk, longest: f32, pick: &dyn Fn(&[[f32; 3]; 3], bool) -> bool) -> Walk {
    let mut out = w.clone();
    let locked = out.locked.len() == out.faces.len();
    loop {
        let long = |v: &[[f32; 3]], a: u32, b: u32| {
            let (p, q) = (v[a as usize], v[b as usize]);
            (p[0] - q[0]).hypot(p[1] - q[1]).hypot(p[2] - q[2]) > longest
        };
        let mut marked: std::collections::HashSet<(u32, u32)> = Default::default();
        for (k, (f, _)) in out.faces.iter().enumerate() {
            let edges: Vec<(u32, u32)> = (0..3).map(|e| (f[e], f[(e + 1) % 3])).filter(|&(a, b)| long(&out.verts, a, b)).collect();
            if !edges.is_empty() && pick(&f.map(|k| out.verts[k as usize]), locked && out.locked[k]) {
                marked.extend(edges.into_iter().map(|(a, b)| (a.min(b), a.max(b))));
            }
        }
        if marked.is_empty() {
            return out;
        }
        let mut mids: std::collections::HashMap<(u32, u32), u32> = Default::default();
        let (mut faces, mut locks) = (Vec::with_capacity(out.faces.len() * 2), Vec::new());
        for (k, &(f, m)) in out.faces.iter().enumerate() {
            let split: Vec<bool> = (0..3).map(|e| marked.contains(&(f[e].min(f[(e + 1) % 3]), f[e].max(f[(e + 1) % 3])))).collect();
            let mut mid = |e: usize| {
                let (a, b) = (f[e], f[(e + 1) % 3]);
                *mids.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    let (p, q) = (out.verts[a as usize], out.verts[b as usize]);
                    out.verts.push([(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0, (p[2] + q[2]) / 2.0]);
                    out.verts.len() as u32 - 1
                })
            };
            let before = faces.len();
            match split.iter().filter(|s| **s).count() {
                0 => faces.push((f, m)),
                1 => {
                    // (Turned so the split edge is the first: a b c, a-b split at d.)
                    let e = split.iter().position(|s| *s).unwrap_or(0);
                    let (a, b, c) = (f[e], f[(e + 1) % 3], f[(e + 2) % 3]);
                    let d = mid(e);
                    faces.extend([([a, d, c], m), ([d, b, c], m)]);
                }
                2 => {
                    // (Turned so the edge kept is the last: a b c, a-b at d and b-c at g split, c-a kept.)
                    let e = (split.iter().position(|s| !*s).unwrap_or(0) + 1) % 3;
                    let (a, b, c) = (f[e], f[(e + 1) % 3], f[(e + 2) % 3]);
                    let (d, g) = (mid(e), mid((e + 1) % 3));
                    faces.extend([([d, b, g], m), ([a, d, g], m), ([a, g, c], m)]);
                }
                _ => {
                    let (d, g, h) = (mid(0), mid(1), mid(2));
                    faces.extend([([f[0], d, h], m), ([d, f[1], g], m), ([h, g, f[2]], m), ([d, g, h], m)]);
                }
            }
            if locked {
                locks.extend(std::iter::repeat_n(out.locked[k], faces.len() - before));
            }
        }
        out.faces = faces;
        if locked {
            out.locked = locks;
        }
    }
}

/// The height of triangle `t` straight over (x, y), if it covers that point seen from above.
fn height_in(t: &[[f32; 3]; 3], x: f32, y: f32) -> Option<f32> {
    let d = (t[1][1] - t[2][1]) * (t[0][0] - t[2][0]) + (t[2][0] - t[1][0]) * (t[0][1] - t[2][1]);
    if d.abs() < 1e-9 {
        return None;
    }
    let a = ((t[1][1] - t[2][1]) * (x - t[2][0]) + (t[2][0] - t[1][0]) * (y - t[2][1])) / d;
    let b = ((t[2][1] - t[0][1]) * (x - t[2][0]) + (t[0][0] - t[2][0]) * (y - t[2][1])) / d;
    let c = 1.0 - a - b;
    (a >= -1e-4 && b >= -1e-4 && c >= -1e-4).then(|| a * t[0][2] + b * t[1][2] + c * t[2][2])
}

/// [`original_walks`] as the plan holds them.
fn kept_tiles() -> Vec<Option<(Walk, char, u8)>> {
    original_walks().as_ref().clone()
}

/// Steps 2-4 of `area_plan` until stable; returns the layouts.
fn plan_rounds(walks: &mut [Walk]) -> Vec<(char, u8)> {
    plan_rounds_with(walks, &kept_tiles())
}

/// [`plan_rounds`] with `kept` tiles held as given (walkmesh and path node), the others fitted to them.
pub(super) fn plan_rounds_with(walks: &mut [Walk], kept: &[Option<(Walk, char, u8)>]) -> Vec<(char, u8)> {
    let old = std::env::var_os("LS_OLD_SEAMS").is_some();
    let fixed: Vec<Option<(char, u8)>> = kept.iter().map(|k| k.as_ref().map(|(_, l, o)| (*l, *o))).collect();
    let mut nodes = Vec::new();
    for round in 0..8 {
        if !old {
            let mut meshes: Vec<seams::TileMesh> = walks.iter().enumerate().map(|(i, w)| tile_mesh(i, w)).collect();
            seams::reconcile(&mut meshes, TILE);
            for (w, m) in walks.iter_mut().zip(&meshes) {
                for (face, (_, walk)) in w.faces.iter_mut().zip(&m.faces) {
                    face.1 = if *walk { MAT_GRASS } else { MAT_NONWALK };
                }
            }
            // A kept tile's walkmesh is the original's: only the rebuilt side of a seam gives way.
            for (w, k) in walks.iter_mut().zip(kept) {
                if let Some((orig, ..)) = k {
                    w.faces.clone_from(&orig.faces);
                }
            }
        }
        let t0 = std::time::Instant::now();
        let (picked, pruned) = choose_path_nodes_for(walks, !old && std::env::var_os("LS_NO_PRUNE").is_none(), &fixed);
        if std::env::var_os("LS_TIMING").is_some() {
            progress!("  round {round}: choose {:.2}s, pruned {pruned}", t0.elapsed().as_secs_f32());
        }
        nodes = picked;
        if std::env::var_os("LS_DEBUG_PLAN").is_some() {
            progress!("  plan round {round}: pruned {pruned} faces");
        }
        if pruned == 0 || round == 7 {
            break;
        }
    }
    nodes
}

thread_local! {
    /// Whether this thread is running an export ([`as_export`]).
    static EXPORTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f`, run as an export: [`in_parallel`] on this thread works on [`crate::config::export_threads`] threads (every core
/// unless `--jobs` says otherwise) rather than a check's [`crate::config::threads`].
pub(super) fn as_export<R>(f: impl FnOnce() -> R) -> R {
    /// Puts back what the thread was doing before, even when `f` panics.
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            EXPORTING.set(self.0);
        }
    }
    let _restore = Restore(EXPORTING.replace(true));
    f()
}

/// `f` of each item, in order, worked on `--jobs` threads: by default every core in an export ([`as_export`]), half the cores
/// otherwise (a check).
pub(crate) fn in_parallel<T: Sync + Copy, R: Send>(items: &[T], f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let threads = if EXPORTING.get() { crate::config::export_threads() } else { crate::config::threads() };
    in_parallel_on(threads, items, f)
}

/// `f` of each item, in order, worked on at most `threads` threads (started for this call and gone when it returns).
pub(crate) fn in_parallel_on<T: Sync + Copy, R: Send>(threads: usize, items: &[T], f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let threads = threads.max(1).min(items.len().max(1));
    // One thread (and always in the browser build, which has none to start): on this one.
    if threads == 1 || cfg!(target_family = "wasm") {
        return items.iter().map(|&item| f(item)).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, R)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&item) = items.get(k) else { break };
                        mine.push((k, f(item)));
                    }
                    mine
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().expect("a worker thread panicked (its message is above)")).collect()
    });
    out.sort_by_key(|(k, _)| *k);
    out.into_iter().map(|(_, r)| r).collect()
}

/// The simulator's view of a plan.
pub(super) fn sim_area_of(walks: &[Walk], nodes: &[(char, u8)]) -> sim::Area {
    let tiles = (0..tiles_x() * tiles_y())
        .map(|i| sim::TileInput {
            verts: walks[i].verts.clone(),
            faces: walks[i].faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect(),
            letter: nodes[i].0,
            pn_orient: nodes[i].1,
            orient: 0,
            level: tile_level(i % tiles_x(), i / tiles_x()),
        })
        .collect();
    let mut area = sim::Area::new(tiles_x() as i32, tiles_y() as i32, tiles, transition());
    area.placeables = placeable_walls().into_iter().map(sim::Placeable::new).collect();
    area.object_xs = placeable_xs();
    area.object_xs.sort_by(f32::total_cmp);
    area
}

/// Where the placeables stand, east ([`crate::objects::Scene::placeable_xs`]).
fn placeable_xs() -> Vec<f32> {
    crate::objects::scene().map_or_else(Vec::new, |s| s.placeable_xs.clone())
}

/// The placeables' walkmesh footprints the simulator tests straight lines against ([`crate::objects::Scene::placeable_walls`]).
fn placeable_walls() -> Vec<Vec<[[f32; 3]; 3]>> {
    crate::objects::scene().map_or_else(Vec::new, |s| s.placeable_walls.clone())
}

/// A digest of a plan as the simulator sees it ([`sim_area_of`]'s inputs).
pub(super) fn plan_digest(walks: &[Walk], nodes: &[(char, u8)]) -> [u8; 20] {
    use sha1::Digest;
    let mut h = sha1::Sha1::new();
    h.update((tiles_x() as u64).to_le_bytes());
    h.update((tiles_y() as u64).to_le_bytes());
    for v in placeable_walls().iter().flatten().flatten().flatten().chain(&placeable_xs()) {
        h.update(v.to_le_bytes());
    }
    for (i, (w, (letter, orient))) in walks.iter().zip(nodes).enumerate() {
        h.update(tile_level(i % tiles_x(), i / tiles_x()).to_le_bytes());
        h.update((*letter as u32).to_le_bytes());
        h.update([*orient]);
        h.update((w.verts.len() as u64).to_le_bytes());
        for v in w.verts.iter().flatten() {
            h.update(v.to_le_bytes());
        }
        h.update((w.faces.len() as u64).to_le_bytes());
        for (f, m) in &w.faces {
            for k in f {
                h.update(k.to_le_bytes());
            }
            h.update([u8::from(*m != MAT_NONWALK)]);
        }
    }
    h.finalize().into()
}

/// Simulated routes by their ends (the bits of `from` and `to`), in-tile cap and walker (a player's click or not): a capped result
/// never stands in for a full one, nor an NPC's for a player's.
type Routes = std::collections::HashMap<([u32; 4], i64, bool), sim::SimResult>;

/// The simulated routes of the last plans, by [`plan_digest`], oldest first: an area exported (or checked) again with the same
/// walkmeshes (only its paint, light, settings or objects that don't block changed) has the same routes.
static SIMULATED: std::sync::Mutex<Vec<([u8; 20], Routes)>> = std::sync::Mutex::new(Vec::new());

/// How many plans' routes [`SIMULATED`] keeps.
const SIMULATED_PLANS: usize = 6;

/// The oracle creature's route between each pair of points (`sim::Query::new`, in-tile searches stopped past `cap`) in `area`, the
/// simulator's view of the plan whose digest is `plan`, on the cores; the last ones where the plan and cap were the same.
pub(super) fn simulate_all(area: &sim::Area, plan: [u8; 20], pairs: &[((f32, f32), (f32, f32))], cap: i64) -> Vec<sim::SimResult> {
    simulate_pairs(area, plan, pairs, cap, false)
}

/// A player's click between each pair of points (`sim::Query::player`), as [`simulate_all`]: the path check's routes.
pub(super) fn simulate_clicks(area: &sim::Area, plan: [u8; 20], pairs: &[((f32, f32), (f32, f32))]) -> Vec<sim::SimResult> {
    simulate_pairs(area, plan, pairs, i64::MAX, true)
}

fn simulate_pairs(area: &sim::Area, plan: [u8; 20], pairs: &[((f32, f32), (f32, f32))], cap: i64, player: bool) -> Vec<sim::SimResult> {
    let key = |(a, b): ((f32, f32), (f32, f32))| ([a.0.to_bits(), a.1.to_bits(), b.0.to_bits(), b.1.to_bits()], cap, player);
    let kept = || SIMULATED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_, mut known) = {
        let mut kept = kept();
        kept.iter().position(|(d, _)| *d == plan).map_or_else(|| (plan, Routes::new()), |i| kept.remove(i))
    };
    let fresh: Vec<_> = pairs.iter().copied().filter(|&p| !known.contains_key(&key(p))).collect();
    let made = in_parallel(&fresh, |(from, to)| {
        let q = if player { sim::Query::player(from, to) } else { sim::Query::new(from, to) };
        sim::area::simulate(area, &sim::Query { intra_cap: cap, ..q }, false)
    });
    known.extend(fresh.into_iter().map(key).zip(made));
    let out = pairs.iter().map(|&p| known[&key(p)].clone()).collect();
    let mut kept = kept();
    if kept.len() >= SIMULATED_PLANS {
        kept.remove(0);
    }
    kept.push((plan, known));
    out
}

/// In-tile crossings between exits of one node, with their simulated cost: (units, tile, from, to), area coordinates, worst first.
/// In-tile crossings of the given tiles (see `untangle`); each one's search stops once it costs more than `cap`.
pub(super) fn tile_crossings_for(
    walks: &[Walk],
    nodes: &[(char, u8)],
    tiles: &[usize],
    cap: i64,
) -> Vec<(i64, usize, (f32, f32), (f32, f32))> {
    tile_crossings_in(&sim_area_of(walks, nodes), plan_digest(walks, nodes), nodes, tiles, cap)
}

/// [`tile_crossings_for`] in `area`, the simulator's view of the plan whose digest is `digest` (as [`simulate_all`]).
pub(super) fn tile_crossings_in(
    area: &sim::Area,
    digest: [u8; 20],
    nodes: &[(char, u8)],
    tiles: &[usize],
    cap: i64,
) -> Vec<(i64, usize, (f32, f32), (f32, f32))> {
    // Every crossing on its own, spread over the cores (a few tiles hold most of the work).
    let crossings = crossings_of(area, nodes, tiles);
    let pairs: Vec<_> = crossings.iter().map(|&(_, from, to)| (from, to)).collect();
    let routes = simulate_all(area, digest, &pairs, cap);
    let mut rows: Vec<_> = crossings.into_iter().zip(routes).map(|((t, from, to), r)| (r.stats.intra_used, t, from, to)).collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    rows
}

/// The in-tile crossings of `tiles` in `area` with layouts `nodes`: (tile, from, to), area coordinates.
fn crossings_of(area: &sim::Area, nodes: &[(char, u8)], tiles: &[usize]) -> Vec<(usize, (f32, f32), (f32, f32))> {
    let layouts = pathnode::layouts();
    let n = tiles_x();
    let old = std::env::var_os("LS_OLD_CROSSINGS").is_some();
    let mut crossings: Vec<(usize, (f32, f32), (f32, f32))> = Vec::new();
    for &t in tiles {
        let (tx, ty) = ((t % n) as f32 * TILE, (t / n) as f32 * TILE);
        let Some(l) = layouts.iter().find(|l| (l.letter, l.orientation) == nodes[t]) else { continue };
        let bounds = (tx + 0.4, ty + 0.4, tx + 9.6, ty + 9.6);
        for node in &l.nodes {
            // Each exit's end, where a creature can stand (crossing_end).
            let ends: Vec<_> =
                node.iter().map(|&a| crossing_end(area, (a.0.clamp(0.4, 9.6) + tx, a.1.clamp(0.4, 9.6) + ty), bounds, old)).collect();
            for &from in &ends {
                for &to in &ends {
                    if from != to && area.on_walkmesh(from.0, from.1) && area.on_walkmesh(to.0, to.1) {
                        crossings.push((t, from, to));
                    }
                }
            }
        }
    }
    crossings
}

/// A crossing's end at exit point `p` (0.4 m inside the tile): the nearest spot within 2 m, inside `bounds`, where a creature has room
/// to stand, else `p` (LS_OLD_CROSSINGS: always `p`). Exits sit on walkmesh sample lines, so an exit often lies exactly on the edge of
/// a cliff foot or a tree's footprint: no creature reaches such a point, and the search runs through every bound and the server's
/// whole time for it whatever the tile's shape. A route there aims at a spot with room on the exit's edge (`choose_exit_box`).
fn crossing_end(area: &sim::Area, p: (f32, f32), bounds: (f32, f32, f32, f32), old: bool) -> (f32, f32) {
    if old || !area.on_walkmesh(p.0, p.1) {
        return p;
    }
    sim::spawn::standing_spot(area, p, 2.0, bounds).unwrap_or(p)
}

/// In-tile crossings costing more than this (simulated work units) get cut.
pub(super) const CROSSING_LIMIT: i64 = 200_000;

/// Breaks U-shaped regions the engine's in-tile search can't cross in time: for the most expensive in-tile crossing, removes the
/// fewest walkable faces separating its two ends (mincut.rs) and re-plans, keeping the cut only if the two ends stay connected through
/// other tiles and that crossing is no longer over the limit. Repeats until nothing is left to fix; crossings it can't fix are left
/// for the export check to report.
fn untangle(walks: &mut Vec<Walk>, mut nodes: Vec<(char, u8)>) -> Vec<(char, u8)> {
    let debug = std::env::var_os("LS_DEBUG_PLAN").is_some();
    let mut given_up: Vec<(usize, (i32, i32), (i32, i32))> = Vec::new();
    let key = |p: (f32, f32)| ((p.0 * 10.0).round() as i32, (p.1 * 10.0).round() as i32);
    let tiles = tiles_x() * tiles_y();
    // Crossing costs per tile, recomputed only for tiles that change.
    let mut cache: Vec<Vec<(i64, usize, (f32, f32), (f32, f32))>> = vec![Vec::new(); tiles];
    let mut stale: Vec<usize> = (0..tiles).collect();
    for _ in 0..60 {
        // Uncapped: the worst crossing is cut first.
        let fresh = tile_crossings_for(walks, &nodes, &stale, i64::MAX);
        for &t in &stale {
            cache[t].clear();
        }
        for row in fresh {
            cache[row.1].push(row);
        }
        let mut rows: Vec<_> = cache.iter().flatten().copied().collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.0));
        let worst = rows.into_iter().filter(|r| r.0 > CROSSING_LIMIT).find(|r| !given_up.contains(&(r.1, key(r.2), key(r.3))));
        let Some((units, t, from, to)) = worst else { break };
        stale.clear();
        let (ox, oy) = ((t % tiles_x()) as f32 * TILE + TILE / 2.0, (t / tiles_x()) as f32 * TILE + TILE / 2.0);
        let w = &walks[t];
        let faces: Vec<([u32; 3], bool)> = w.faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect();
        let face_at = |p: (f32, f32)| -> Option<usize> {
            let (x, y) = (p.0 - ox, p.1 - oy);
            faces.iter().position(|(f, walk)| {
                *walk && {
                    let [a, b, c] = f.map(|i| w.verts[i as usize]);
                    let s = |u: [f32; 3], v: [f32; 3]| (v[0] - u[0]) * (y - u[1]) - (v[1] - u[1]) * (x - u[0]);
                    let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
                    !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
                }
            })
        };
        let cut = match (face_at(from), face_at(to)) {
            (Some(a), Some(b)) => mincut::min_cut(&faces, &[a], &[b]),
            _ => None,
        };
        let Some(cut) = cut else {
            given_up.push((t, key(from), key(to)));
            continue;
        };
        let mut trial = walks.clone();
        if trial[t].locked.is_empty() {
            trial[t].locked = vec![false; trial[t].faces.len()];
        }
        for &f in &cut {
            trial[t].faces[f].1 = MAT_NONWALK;
            trial[t].locked[f] = true;
        }
        let trial_nodes = plan_rounds(&mut trial);
        let meshes: Vec<seams::TileMesh> = trial.iter().enumerate().map(|(i, w)| tile_mesh(i, w)).collect();
        let conn = seams::Connectivity::new(&meshes, TILE);
        let still_connected = matches!((conn.component(from.0, from.1), conn.component(to.0, to.1)), (Some(a), Some(b)) if a == b);
        let area = sim_area_of(&trial, &trial_nodes);
        let after = sim::area::simulate(&area, &sim::Query::new(from, to), false).stats.intra_used;
        if debug {
            progress!(
                "  untangle tile ({},{}) ({:.1},{:.1})->({:.1},{:.1}) {units} units: cut {} faces; connected {still_connected}, \
                 now {after} units",
                t % tiles_x(),
                t / tiles_x(),
                from.0,
                from.1,
                to.0,
                to.1,
                cut.len()
            );
        }
        if still_connected && after <= CROSSING_LIMIT {
            // Tiles whose walkmesh or layout changed need their costs again.
            stale = (0..tiles)
                .filter(|&i| trial_nodes[i] != nodes[i] || trial[i].faces.iter().zip(&walks[i].faces).any(|(a, b)| a.1 != b.1))
                .collect();
            *walks = trial;
            nodes = trial_nodes;
        } else {
            given_up.push((t, key(from), key(to)));
        }
    }
    nodes
}

/// One tile's walkmesh on its own (before the edges are reconciled).
pub(super) fn walkmesh_raw(tx: usize, ty: usize) -> Walk {
    match super::stack::pressed() {
        // Bridges: their decks pressed into the ground where they are not a layer of their own (stack.rs).
        Some(p) => walkmesh_on(tx, ty, &|x, y, step| p.point(x, y, step), &|x, y| p.on_deck(x, y)),
        None => walkmesh_on(tx, ty, &super::terrain::walk_point, &|_, _| false),
    }
}

/// [`walkmesh_raw`] of other ground: each point's height and whether it is blocked, as [`super::terrain::walk_point`] gives them
/// (with a bridge's deck, stack.rs), and whether it is on a deck `point` gives (`deck`).
pub(super) fn walkmesh_on(
    tx: usize,
    ty: usize,
    point: &(dyn Fn(f32, f32, f32) -> (f32, bool) + Sync),
    deck: &(dyn Fn(f32, f32) -> bool + Sync),
) -> Walk {
    let scene = crate::objects::scene();
    // (A wall under a bridge blocks the ground, not the deck.)
    let over = |t: &[[f32; 2]; 3]| deck((t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0);
    let masonry = |t: [[f32; 2]; 3]| scene.as_ref().is_some_and(|s| s.masonry_intersects(&t) && !over(&t));
    walkmesh_walled(tx, ty, point, deck, &masonry, tile_level(tx, ty) as f32 * transition())
}

/// [`walkmesh_on`] of a tile whose level is `base`, every face `masonry` says a wall touches blocked, its corners walkable or not.
pub(super) fn walkmesh_walled(
    tx: usize,
    ty: usize,
    point: &(dyn Fn(f32, f32, f32) -> (f32, bool) + Sync),
    deck: &(dyn Fn(f32, f32) -> bool + Sync),
    masonry: &dyn Fn([[f32; 2]; 3]) -> bool,
    base: f32,
) -> Walk {
    let n = walk_samples();
    let step = TILE / (n - 1) as f32;
    let (ox, oy) = (tx as f32 * TILE, ty as f32 * TILE);
    // Each sample's height and whether it is blocked, three samples past the tile's edges (the opening below looks that far): the
    // ground's, or a walkable top's where one covers it (terrain::on_top).
    const PAD: usize = 3;
    let m = n + 2 * PAD;
    let ground: Vec<(f32, bool)> = (0..m * m)
        .map(|k| {
            let (x, y) = (ox + ((k % m) as f32 - PAD as f32) * step, oy + ((k / m) as f32 - PAD as f32) * step);
            point(x, y, step)
        })
        .collect();
    let at = |i: f32, j: f32| ground[(j as isize + PAD as isize) as usize * m + (i as isize + PAD as isize) as usize];
    let h = |i: f32, j: f32| at(i, j).0;
    let decks: Vec<bool> =
        (0..m * m).map(|k| deck(ox + ((k % m) as f32 - PAD as f32) * step, oy + ((k / m) as f32 - PAD as f32) * step)).collect();
    let on_deck = |i: f32, j: f32| decks[(j as isize + PAD as isize) as usize * m + (i as isize + PAD as isize) as usize];
    let floors: Vec<bool> = (0..m * m)
        .map(|k| {
            super::entrance::floor_at(ox + ((k % m) as f32 - PAD as f32) * step, oy + ((k / m) as f32 - PAD as f32) * step)
                .is_some_and(|f| f.1)
        })
        .collect();
    let on_floor = |i: f32, j: f32| floors[(j as isize + PAD as isize) as usize * m + (i as isize + PAD as isize) as usize];
    let mut heights = Vec::with_capacity(n * n);
    let mut walkable = Vec::with_capacity(n * n);
    let max_rise = step * (1.0 - WALKABLE_NZ * WALKABLE_NZ).sqrt() / WALKABLE_NZ;
    const N4: [(f32, f32); 4] = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
    // Walkable if no neighbour (one sample away, even across the tile edge) is steeper than the slope limit. A deck's samples
    // heed only the deck's: the drop at its sides would take a sample off each, and the opening below the rest of a narrow one.
    // An entrance's floor likewise heeds only its own, and keeps its edges: its walls are rock, not a ledge.
    let raw = |fi: f32, fj: f32| -> bool {
        let (z, d) = (h(fi, fj), on_deck(fi, fj) || on_floor(fi, fj));
        !N4.iter()
            .any(|(di, dj)| (!d || on_deck(fi + di, fj + dj) || on_floor(fi + di, fj + dj)) && (h(fi + di, fj + dj) - z).abs() > max_rise)
            && !at(fi, fj).1
    };
    // Morphological opening (erode, then dilate, by one sample): removes bridges and spurs under ~2 samples wide. A one-sample ledge
    // across a cliff is no use to a creature, and sends the engine's in-tile search exploring for millions of steps. Computed on the
    // global sample grid, so neighbouring tiles agree.
    let open = std::env::var_os("LS_NO_OPENING").is_none();
    let eroded = |fi: f32, fj: f32| raw(fi, fj) && N4.iter().all(|(di, dj)| raw(fi + di, fj + dj));
    for j in 0..n {
        for i in 0..n {
            let (fi, fj) = (i as f32, j as f32);
            heights.push(h(fi, fj));
            let w = if open && !on_floor(fi, fj) {
                raw(fi, fj) && (eroded(fi, fj) || N4.iter().any(|(di, dj)| eroded(fi + di, fj + dj)))
            } else {
                raw(fi, fj)
            };
            walkable.push(w);
        }
    }
    let samples = rtin::Samples { size: n, height: heights.clone(), walkable: walkable.clone() };
    let seams = std::env::var_os("LS_OLD_SEAMS").is_none();
    let max_error = std::env::var("LS_WALK_ERROR").ok().and_then(|v| v.parse().ok()).unwrap_or(WALK_ERROR);
    let covers_masonry = |t: [(usize, usize); 3]| masonry(t.map(|(i, j)| [ox + i as f32 * step, oy + j as f32 * step]));
    let mesh = rtin::build(&samples, max_error, seams, covers_masonry);
    // Heights to the millimetre: the .wok is text, and the digits an f32 prints past that were 14% of the grassland showcase's.
    // (x and y are multiples of the step already.)
    let mm = |z: f32| (z * 1000.0).round() / 1000.0;
    let verts: Vec<[f32; 3]> = mesh
        .verts
        .iter()
        .map(|&(i, j)| [i as f32 * step - TILE / 2.0, j as f32 * step - TILE / 2.0, mm(heights[j * n + i] - base)])
        .collect();
    let walk_at = |v: u32| {
        let (i, j) = mesh.verts[v as usize];
        walkable[j * n + i]
    };
    // The edge of `t` lying on the tile border, if any.
    let border_edge = |t: [u32; 3]| -> Option<(u32, u32)> {
        (0..3).map(|k| (t[k], t[(k + 1) % 3])).find(|&(a, b)| {
            let (p, q) = (mesh.verts[a as usize], mesh.verts[b as usize]);
            (p.0 == q.0 && (p.0 == 0 || p.0 == n - 1)) || (p.1 == q.1 && (p.1 == 0 || p.1 == n - 1))
        })
    };
    // The finest triangles still have area. Mark every intersecting one, even if all its
    // vertices are walkable or it is a border face. Lock these against seam hole filling.
    let locked: Vec<bool> = mesh.tris.iter().map(|t| covers_masonry(t.map(|v| mesh.verts[v as usize]))).collect();
    let faces = mesh
        .tris
        .iter()
        .zip(&locked)
        .map(|(&t, &locked)| {
            let walk = !locked
                && match border_edge(t).filter(|_| seams) {
                    // A face on the tile border is walkable as its border edge is, so the tiles either side agree on every point of the
                    // edge (the server picks a crossing from one side's walkmesh and starts the next tile there).
                    Some((a, b)) => walk_at(a) && walk_at(b),
                    None => t.iter().all(|&v| walk_at(v)) && normal_z(&verts, t) >= WALKABLE_NZ,
                };
            (t, if walk { MAT_GRASS } else { MAT_NONWALK })
        })
        .collect();
    let locked = if locked.iter().any(|&b| b) { locked } else { Vec::new() };
    Walk { verts, faces, locked }
}

/// Each tile's PathNode, from its walkmesh (see pathnode.rs).
pub(super) fn choose_path_nodes() -> Vec<(char, u8)> {
    area_plan().1.clone()
}

/// Prints the plan's path nodes, once a plan (LS_QUIET: never).
fn print_path_nodes(nodes: &[(char, u8)]) {
    if std::env::var_os("LS_QUIET").is_some() {
        return;
    }
    let rows: Vec<String> = (0..tiles_y())
        .rev()
        .map(|ty| {
            (0..tiles_x())
                .map(|tx| {
                    let (l, o) = nodes[ty * tiles_x() + tx];
                    format!("{l}{o}")
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    progress!("path nodes (north row first): {}", rows.join(" | "));
}

/// Chooses each tile's layout from its walkmesh; with `prune`, also makes non-walkable the border-touching regions no chosen node
/// owns. Returns the layouts and how many faces were pruned.
/// Where on each tile the ground inside `ring` is more than any piece of ground outside it: a point of it, in the tile's coordinates.
fn ring_ground(ring: &[(f32, f32)], regions: &[pathnode::Regions]) -> Vec<(usize, (f32, f32))> {
    const STEP: f32 = 0.5;
    let inside = |(x, y): (f32, f32)| {
        let sides = ring.iter().zip(ring.iter().cycle().skip(1));
        sides.filter(|(a, b)| (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0)).count() % 2 == 1
    };
    let (n, side) = (tiles_x(), (TILE / STEP) as usize);
    let near = |t: usize| {
        let (x, y) = ((t % n) as f32 * TILE, (t / n) as f32 * TILE);
        let over = |low: f32, v: &dyn Fn(&(f32, f32)) -> f32| ring.iter().any(|p| v(p) > low) && ring.iter().any(|p| v(p) < low + TILE);
        over(x, &|p| p.0) && over(y, &|p| p.1)
    };
    (0..regions.len())
        .filter(|t| near(*t))
        .filter_map(|t| {
            // Each piece's samples outside and inside, and one inside.
            let mut pieces: std::collections::BTreeMap<usize, ([usize; 2], (f32, f32))> = Default::default();
            for k in 0..side * side {
                let p = [k % side, k / side].map(|v| (v as f32 + 0.5) * STEP);
                let Some(r) = regions[t].region_at((p[0], p[1])) else { continue };
                let within = inside(((t % n) as f32 * TILE + p[0], (t / n) as f32 * TILE + p[1]));
                let piece = pieces.entry(r).or_default();
                piece.0[usize::from(within)] += 1;
                if within {
                    piece.1 = (p[0], p[1]);
                }
            }
            let ([out, within], p) = *pieces.values().max_by_key(|(n, _)| n[0] + n[1])?;
            (within > out).then_some((t, p))
        })
        .collect()
}

fn choose_path_nodes_for(walks: &mut [Walk], prune: bool, fixed: &[Option<(char, u8)>]) -> (Vec<(char, u8)>, usize) {
    let layouts: std::borrow::Cow<'_, [pathnode::Layout]> = if std::env::var_os("LS_UPPER").is_some() {
        pathnode::layouts().iter().filter(|l| l.letter.is_ascii_uppercase()).cloned().collect()
    } else {
        pathnode::layouts().into()
    };
    let points = pathnode::edge_points(&layouts);
    let mut regions: Vec<pathnode::Regions> = walks
        .iter()
        .map(|w| {
            let verts: Vec<[f32; 3]> = w.verts.iter().map(|v| [v[0] + TILE / 2.0, v[1] + TILE / 2.0, v[2]]).collect();
            let faces: Vec<([u32; 3], bool)> = w.faces.iter().map(|(f, m)| (*f, *m != MAT_NONWALK)).collect();
            if std::env::var_os("LS_LOOSE_EXITS").is_some() {
                pathnode::Regions::new(&verts, &faces, &points)
            } else {
                pathnode::Regions::strict(&verts, &faces, &points)
            }
        })
        .collect();
    let decked = super::stack::deck_tiles();
    for (r, _) in regions.iter_mut().zip(decked.iter()).filter(|(_, d)| **d) {
        r.cross_to_nearest();
    }
    let originals = crate::keep::original_tiles();
    for (i, (r, f)) in regions.iter_mut().zip(fixed).enumerate() {
        if let Some((letter, orientation)) = f {
            r.fix(*letter, *orientation);
        } else if let Some(Some(o)) = originals.as_ref().and_then(|o| o.tiles.get(i)) {
            r.prefer(o.path_node, crate::keep::area_path_orientation(o));
        }
    }
    // (an entrance's door: its tile's layout gives the ground before it a node)
    let hm = heightmap::current();
    for e in hm.iter().flat_map(|h| &h.entrances) {
        let (x, y) = e.before_door();
        let (tx, ty) = ((x / TILE).floor(), (y / TILE).floor());
        if tx >= 0.0 && ty >= 0.0 && (tx as usize) < tiles_x() && (ty as usize) < tiles_y() {
            regions[ty as usize * tiles_x() + tx as usize].keep((x - tx * TILE, y - ty * TILE));
        }
    }
    // (a ring's inside: a wall near a tile's edge leaves a strip outside it on the same tile, whose layout took the ground inside away)
    for ring in hm.iter().flat_map(|h| &h.walls).filter_map(crate::wall::gated_ring) {
        for (t, p) in ring_ground(&ring, &regions) {
            regions[t].keep(p);
        }
    }
    pathnode::serve_kept(&layouts, &mut regions, tiles_x());
    let lone = std::env::var_os("LS_NO_LONE").is_none();
    if lone {
        pathnode::serve_lone_regions(&layouts, &mut regions, tiles_x(), &[]);
    }
    if std::env::var_os("LS_TIMING").is_some() {
        progress!("    regions done");
    }
    let mut picks = pathnode::choose(&layouts, &regions, tiles_x(), tiles_y());
    // Ground the choice left an island (its exits face water, say): served through crossings too, then chosen again.
    let islands = if lone { pathnode::cut_off(&layouts, &regions, &picks, tiles_x(), tiles_y()) } else { Vec::new() };
    if !islands.is_empty() && pathnode::serve_lone_regions(&layouts, &mut regions, tiles_x(), &islands) > 0 {
        picks = pathnode::choose(&layouts, &regions, tiles_x(), tiles_y());
    }
    let mut pruned = 0;
    if prune {
        for (i, p) in picks.iter().enumerate() {
            if let Some(j) = p.filter(|_| fixed.get(i).is_none_or(Option::is_none)) {
                for f in regions[i].unowned_border_faces(&layouts[j]) {
                    walks[i].faces[f].1 = MAT_NONWALK;
                    pruned += 1;
                }
            }
        }
        if std::env::var_os("LS_KEEP_UNREPRESENTED").is_none() {
            for (t, f) in pathnode::unrepresented_crossings(&layouts, &regions, &picks, tiles_x(), tiles_y()) {
                if fixed.get(t).is_none_or(Option::is_none) && walks[t].faces[f].1 != MAT_NONWALK {
                    walks[t].faces[f].1 = MAT_NONWALK;
                    pruned += 1;
                }
            }
        }
    }
    let out = picks
        .iter()
        .enumerate()
        .map(|(i, p)| match p {
            Some(j) => (layouts[*j].letter, layouts[*j].orientation),
            None => {
                progress!("  tile {i}: no PathNode layout fits its walkmesh; using A");
                ('A', 0)
            }
        })
        .collect();
    (out, pruned)
}

#[cfg(test)]
mod tests {
    use super::{
        AreaChanges, Changes, EXPORTING, MAT_GRASS, MAT_NONWALK, Original, TILE, Verdict, Walk, as_export, mixed, original_walk,
        refined_where, reuse, simulate_all, verdict, walks_as,
    };

    /// Two pillars 1 m apart in the middle of a flat tile (tile-centred): x 0.5 to 1.5 m either side, y -1 to 1.
    fn pillar(x: f32, y: f32) -> bool {
        (0.5..1.5).contains(&x.abs()) && (-1.0..1.0).contains(&y)
    }

    /// A tile's original walkmesh: squares 0.25 m a side, blocked where `pillar` holds at their middles.
    fn original() -> Walk {
        let (n, s) = (40, 0.25);
        let verts: Vec<[f32; 3]> =
            (0..=n).flat_map(|j| (0..=n).map(move |i| [i as f32 * s - TILE / 2.0, j as f32 * s - TILE / 2.0, 0.0])).collect();
        let mut faces = Vec::new();
        for j in 0..n {
            for i in 0..n {
                let k = |a: usize, b: usize| ((j + b) * (n + 1) + i + a) as u32;
                let m = if pillar((i as f32 + 0.5) * s - TILE / 2.0, (j as f32 + 0.5) * s - TILE / 2.0) { MAT_NONWALK } else { MAT_GRASS };
                faces.push(([k(0, 0), k(1, 0), k(1, 1)], m));
                faces.push(([k(0, 0), k(1, 1), k(0, 1)], m));
            }
        }
        Walk { verts, faces, locked: Vec::new() }
    }

    /// A rebuilt tile walks as its original where its ground is the original's, pillar edges a little off included; not where
    /// something new closes the gap between the pillars, one is buried, or the ground is raised.
    #[test]
    fn a_rebuilt_tile_walks_as_its_original_only_where_its_ground_is_the_originals() {
        let w = original();
        assert!(walks_as(&|x, y| (0.0, pillar(x, y)), &Original::new(&w), &|_, _| false), "the same ground");
        assert!(walks_as(&|x, y| (0.05, pillar(x * 1.1, y)), &Original::new(&w), &|_, _| false), "its edges a little off, a little higher");
        assert!(
            !walks_as(&|x, y| (0.0, pillar(x, y) || (x.abs() < 0.5 && y.abs() < 1.0)), &Original::new(&w), &|_, _| false),
            "the gap closed"
        );
        assert!(!walks_as(&|x, y| (0.0, pillar(x, y) && x > 0.0), &Original::new(&w), &|_, _| false), "the west pillar buried");
        assert!(
            !walks_as(&|x, y| (if x > 3.0 { 1.0 } else { 0.0 }, pillar(x, y)), &Original::new(&w), &|_, _| false),
            "the east side raised a metre"
        );
    }

    /// A box's two triangles (x0..x1, y0..y1).
    fn boxed(x0: f32, x1: f32, y0: f32, y1: f32) -> Vec<[[f32; 2]; 3]> {
        vec![[[x0, y0], [x1, y0], [x1, y1]], [[x0, y0], [x1, y1], [x0, y1]]]
    }

    /// Nothing new on a rebuilt tile but where its original blocks anyway: it takes the original's walkmesh. A fence between the
    /// samples, a blocker reaching past the pillar, ground changed where the original walks, or an imported rock gone: only where
    /// nothing changed, though its samples alone would let it all. A walkable top, or its ground walking otherwise where nothing
    /// changed: none.
    #[test]
    fn a_rebuilt_tile_takes_its_original_only_where_nothing_new_walks() {
        let w = original();
        let o = Original::new(&w);
        let same = |x: f32, y: f32| (0.0, pillar(x, y));
        let changes = |blockers: Vec<[[f32; 2]; 3]>| Changes { blockers, spacing: 0.625, ..Changes::default() };
        let mixed_ = |v: Verdict| matches!(v, Verdict::Mixed(_));
        assert_eq!(verdict(&same, &o, &Changes::default()), Verdict::Held, "nothing new");
        // (0.15 m thick, between the sample rows at x 2.5 and 2.75.)
        assert!(mixed_(verdict(&same, &o, &changes(boxed(2.55, 2.7, -1.0, 1.0)))), "a thin fence");
        assert_eq!(verdict(&same, &o, &changes(boxed(-1.4, -0.6, -0.9, 0.9))), Verdict::Held, "a rock inside the pillar");
        assert!(mixed_(verdict(&same, &o, &changes(boxed(-1.4, -0.3, -0.9, 0.9)))), "one reaching past it");
        assert!(matches!(verdict(&same, &o, &Changes { other: true, ..Changes::default() }), Verdict::Rebuilt(_)), "a walkable top");
        let closed = |x: f32, y: f32| (0.0, pillar(x, y) || (x.abs() < 0.5 && y.abs() < 1.0));
        assert!(matches!(verdict(&closed, &o, &Changes::default()), Verdict::Rebuilt(_)), "the gap closed, nothing changed");
        // An imported rock lifted with the pillar's ground, or gone.
        let lifted = Changes { blockers: boxed(0.5, 1.5, -1.0, 1.0), unblocked: boxed(0.5, 1.5, -1.0, 1.0), ..Changes::default() };
        assert_eq!(verdict(&same, &o, &lifted), Verdict::Held, "lifted where it was");
        assert!(mixed_(verdict(&|x, y| (0.0, pillar(x, y) && x < 0.0), &o, &lifted)), "gone, its ground walkable");
        // The ground raised 0.45 m everywhere: within the import's own sampling, but every cell changed.
        let raised = |x: f32, y: f32| (0.45, pillar(x, y));
        let all: Vec<[f32; 2]> = (0..256).map(|k| [(k % 16) as f32 * 0.625 - 5.0, (k / 16) as f32 * 0.625 - 5.0]).collect();
        assert!(walks_as(&raised, &o, &|_, _| false), "its samples alone");
        assert!(mixed_(verdict(&raised, &o, &Changes { cells: all, spacing: 0.625, ..Changes::default() })), "raised everywhere");
        // A cell inside the east pillar raised: blocked both ways, unless the ground buried it.
        let cell = Changes { cells: vec![[0.625, -0.625]], spacing: 0.625, ..Changes::default() };
        assert_eq!(verdict(&same, &o, &cell), Verdict::Held, "raised inside the pillar");
        let buried = |x: f32, y: f32| (0.0, pillar(x, y) && !((0.625..1.25).contains(&x) && (-0.625..0.0).contains(&y)));
        assert!(mixed_(verdict(&buried, &o, &cell)), "raised over the pillar");
    }

    /// A tile changed in places takes its own ground there and the original's elsewhere: a fence blocks, a cell raised over the
    /// pillar walks at its new height inside, the gap between the pillars stays the original's.
    #[test]
    fn a_tile_changed_in_places_is_the_original_elsewhere() {
        let w = original();
        let fence = |x: f32, y: f32| (2.55..2.7).contains(&x) && y.abs() < 1.0;
        let cell = |x: f32, y: f32| (0.625..=1.25).contains(&x) && (-0.625..=0.0).contains(&y);
        let point = |x: f32, y: f32| (if cell(x, y) { 0.5 } else { 0.0 }, (pillar(x, y) && !cell(x, y)) || fence(x, y));
        let c = Changes { cells: vec![[0.625, -0.625]], spacing: 0.625, blockers: boxed(2.55, 2.7, -1.0, 1.0), ..Changes::default() };
        let (m, _) = mixed(&w, &point, &c, true);
        let face_at = |x: f32, y: f32| {
            m.faces.iter().find(|(f, _)| super::height_in(&f.map(|k| m.verts[k as usize]), x, y).is_some()).map(|(_, mat)| *mat)
        };
        assert_eq!(face_at(2.6, 0.1), Some(MAT_NONWALK), "the fence");
        assert_eq!(face_at(2.6, 1.5), Some(MAT_GRASS), "past its end");
        assert_eq!(face_at(0.9, -0.3), Some(MAT_GRASS), "the raised cell");
        // (Its edge's corners are the faces' beside it too, the original's.)
        let inside = |v: &&[f32; 3]| (0.63..1.24).contains(&v[0]) && (-0.62..-0.01).contains(&v[1]);
        assert!(
            m.verts.iter().filter(inside).count() > 0 && m.verts.iter().filter(inside).all(|v| (v[2] - 0.5).abs() < 1e-6),
            "at its height"
        );
        assert_eq!(face_at(1.4, 0.5), Some(MAT_NONWALK), "the pillar beyond it");
        assert_eq!(face_at(0.0, 0.0), Some(MAT_GRASS), "the gap");
    }

    /// A flat original walkmesh of squares `size` metres a side, cut also at `cuts` (either way), each square blocked where
    /// `blocked` holds at its middle.
    fn slab(size: f32, cuts: &[f32], blocked: &dyn Fn(f32, f32) -> bool) -> Walk {
        let mut xs: Vec<f32> =
            (0..=(TILE / size).round() as usize).map(|i| i as f32 * size - TILE / 2.0).chain(cuts.iter().copied()).collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup();
        let verts: Vec<[f32; 3]> = xs.iter().flat_map(|&y| xs.iter().map(move |&x| [x, y, 0.0])).collect();
        let mut faces = Vec::new();
        for j in 0..xs.len() - 1 {
            for i in 0..xs.len() - 1 {
                let k = |a: usize, b: usize| ((j + b) * xs.len() + i + a) as u32;
                let m = if blocked((xs[i] + xs[i + 1]) / 2.0, (xs[j] + xs[j + 1]) / 2.0) { MAT_NONWALK } else { MAT_GRASS };
                faces.push(([k(0, 0), k(1, 0), k(1, 1)], m));
                faces.push(([k(0, 0), k(1, 1), k(0, 1)], m));
            }
        }
        Walk { verts, faces, locked: Vec::new() }
    }

    /// Whether walkmesh `w` walks at (x, y), and at what height.
    fn walks_at(w: &Walk, x: f32, y: f32) -> Option<f32> {
        let o = Original::new(w);
        let (z, blocked) = o.at(x, y, 0.0);
        z.filter(|_| !blocked)
    }

    /// [`reuse`] with the plan's other steps left out: no split, no search cost.
    fn reused(original: &Walk, point: &dyn Fn(f32, f32) -> (f32, bool), c: &Changes, layout: (char, u8)) -> Result<Walk, &'static str> {
        reuse(original, point, c, layout, &|w| w.clone(), &|_| 0).map(|(w, _)| w)
    }

    /// On an original of big faces (5 m and 10 m), what changed since import is the tile's own, however small against its faces:
    /// a thin fence blocks all along, a small rock blocks its middle, a raised cell walks at its height; the rest walks as before.
    #[test]
    fn a_big_faced_original_takes_small_changes() {
        for size in [5.0, 10.0] {
            let w = slab(size, &[], &|_, _| false);
            // An 8 m fence 0.15 m thick.
            let fence = |x: f32, y: f32| x.abs() < 4.0 && (2.5..2.65).contains(&y);
            let c = Changes { blockers: boxed(-4.0, 4.0, 2.5, 2.65), spacing: 0.625, ..Changes::default() };
            let m = reused(&w, &|x, y| (0.0, fence(x, y)), &c, ('A', 0)).unwrap_or_else(|e| panic!("{size} m faces, a fence: {e}"));
            let along: Vec<f32> = (0..79).map(|i| -3.9 + i as f32 * 0.1).filter(|&x| walks_at(&m, x, 2.575).is_some()).collect();
            assert!(along.is_empty(), "{size} m faces: the fence walks at x {along:?}");
            assert!(walks_at(&m, 4.4, 2.575).is_some() && walks_at(&m, 0.0, 0.0).is_some(), "{size} m faces: past its end, away from it");
            // A rock 1 m across.
            let rock = |x: f32, y: f32| (1.0..2.0).contains(&x) && (-2.0..-1.0).contains(&y);
            let c = Changes { blockers: boxed(1.0, 2.0, -2.0, -1.0), spacing: 0.625, ..Changes::default() };
            let m = reused(&w, &|x, y| (0.0, rock(x, y)), &c, ('A', 0)).unwrap_or_else(|e| panic!("{size} m faces, a rock: {e}"));
            assert!(walks_at(&m, 1.5, -1.5).is_none(), "{size} m faces: the rock's middle");
            assert!(walks_at(&m, -2.0, 2.0).is_some(), "{size} m faces: away from it");
            // A cell raised 2 m, its sides too steep to walk.
            let raised = |x: f32, y: f32| {
                let d = ((x - 0.9375).abs() - 0.3125).max((y - 0.9375).abs() - 0.3125).max(0.0);
                ((2.0 - d * 4.0).max(0.0), d > 0.0 && d < 0.5)
            };
            let cells = (0..36).map(|k| [(k % 6) as f32 * 0.625 - 0.625, (k / 6) as f32 * 0.625 - 0.625]).collect();
            let c = Changes { cells, spacing: 0.625, ..Changes::default() };
            let m = reused(&w, &raised, &c, ('A', 0)).unwrap_or_else(|e| panic!("{size} m faces, a raised cell: {e}"));
            assert!(walks_at(&m, 0.9375, 0.9375).is_some_and(|z| (z - 2.0).abs() < 0.05), "{size} m faces: the cell's middle");
            assert!(walks_at(&m, -3.0, -3.0).is_some_and(|z| z.abs() < 1e-6), "{size} m faces: away from it");
        }
    }

    /// Ground raised less than [`super::AS_HIGH`] since import walks at its new height, not the original's: a player walked
    /// 0.3 m over a patch of it.
    #[test]
    fn ground_raised_a_little_walks_at_its_new_height() {
        // (Raised 0.3 m over x and y 0 to 2.5, sloping back down over the next cell.)
        let d = |x: f32, y: f32| (-x).max(x - 2.5).max(-y).max(y - 2.5).max(0.0);
        let raised = |x: f32, y: f32| ((0.3 - d(x, y) * 0.3 / 0.625).max(0.0), false);
        let cells = (0..36).map(|k| [(k % 6) as f32 * 0.625 - 0.625, (k / 6) as f32 * 0.625 - 0.625]).collect();
        let c = Changes { cells, spacing: 0.625, ..Changes::default() };
        for w in [original(), slab(5.0, &[], &|_, _| false)] {
            let w = Walk { faces: w.faces.iter().map(|(f, _)| (*f, MAT_GRASS)).collect(), ..w };
            let m = reused(&w, &raised, &c, ('A', 0)).unwrap_or_else(|e| panic!("{e}"));
            for (x, y) in [(1.25, 1.25), (0.1, 2.4), (2.0, 0.5), (2.8, 1.0), (-3.0, -3.0)] {
                let want = raised(x, y).0;
                assert!(walks_at(&m, x, y).is_some_and(|z| (z - want).abs() < 0.05), "at ({x}, {y}): {:?}, not {want}", walks_at(&m, x, y));
            }
        }
    }

    /// On an original of big faces, a change that leaves the original's path node misplaced builds the tile anew: a rock
    /// imported between two nodes' sides gone, so both lie in one region (the game crashes); a fence across one node's region,
    /// so its exits lie apart (creatures are stranded). A node off its ground brought onto it is merged, and ground cut off from
    /// every node blocked.
    #[test]
    fn a_big_faced_original_its_path_node_no_longer_fits_is_built_anew() {
        for size in [5.0, 10.0] {
            // (Path node M: one node west of the middle, one east; the rock between them, 1 m wide.)
            let wall = |x: f32| x.abs() < 0.5;
            let w = slab(size, &[-0.5, 0.5], &|x, _| wall(x));
            let as_was = |x: f32, _: f32| (0.0, wall(x));
            let none = Changes { spacing: 0.625, ..Changes::default() };
            assert!(reused(&w, &as_was, &none, ('M', 0)).is_ok(), "{size} m faces: as imported");
            let gone = Changes { unblocked: boxed(-0.5, 0.5, -5.0, 5.0), spacing: 0.625, ..Changes::default() };
            assert_eq!(
                reused(&w, &|_, _| (0.0, false), &gone, ('M', 0)).err(),
                Some("merged with its changes, the original's path node doesn't serve it as it did"),
                "{size} m faces: the rock gone"
            );
            // A rock gone from under the west node, that stood off its ground: now on it, as the game would have it.
            let under = |x: f32, y: f32| (-3.0..-2.0).contains(&x) && y.abs() < 0.5;
            let w = slab(size, &[-3.0, -2.0, -0.5, 0.5], &|x, y| wall(x) || under(x, y));
            let gone = Changes { unblocked: boxed(-3.0, -2.0, -0.5, 0.5), spacing: 0.625, ..Changes::default() };
            assert!(reused(&w, &as_was, &gone, ('M', 0)).is_ok(), "{size} m faces: the rock under a node gone");
            // (Path node A: one node, its exits on all four sides; the fence right across it.)
            let w = slab(size, &[], &|_, _| false);
            let fence = |_: f32, y: f32| (2.5..2.65).contains(&y);
            let c = Changes { blockers: boxed(-5.0, 5.0, 2.5, 2.65), spacing: 0.625, ..Changes::default() };
            assert_eq!(
                reused(&w, &|x, y| (0.0, fence(x, y)), &c, ('A', 0)).err(),
                Some("merged with its changes, the original's path node doesn't serve it as it did"),
                "{size} m faces: a fence across"
            );
            // A fence across its north-east corner: the corner touches two edges and holds no exit, so no node serves it: it is
            // blocked, as the plan prunes its own tiles' such ground.
            let corner = |x: f32, y: f32| (3.0..3.15).contains(&x) && y >= 3.0 || (3.0..3.15).contains(&y) && x >= 3.0;
            let mut fences = boxed(3.0, 3.15, 3.0, 5.0);
            fences.extend(boxed(3.0, 5.0, 3.0, 3.15));
            let c = Changes { blockers: fences, spacing: 0.625, ..Changes::default() };
            let m = reused(&w, &|x, y| (0.0, corner(x, y)), &c, ('A', 0)).unwrap_or_else(|e| panic!("{size} m faces, a corner: {e}"));
            assert!(walks_at(&m, 4.2, 4.2).is_none(), "{size} m faces: the corner cut off");
            assert!(walks_at(&m, 2.0, 2.0).is_some() && walks_at(&m, 4.5, 0.0).is_some(), "{size} m faces: the rest");
        }
    }

    /// On an original of big faces, a gate left in a new fence stays open: a merge that shuts it is refused, though it blocks no
    /// more than a strip beside the fence. (The fence ends short of the tile's edges, so the path node can't tell.)
    #[test]
    fn a_gate_in_a_new_fence_stays_open() {
        for size in [5.0, 10.0] {
            let w = slab(size, &[], &|_, _| false);
            for gate in [0.5, 1.0] {
                let (g0, g1) = (0.2, 0.2 + gate);
                let fence = |x: f32, y: f32| x.abs() < 4.0 && !(g0..g1).contains(&x) && (2.5..2.65).contains(&y);
                let mut fences = boxed(-4.0, g0, 2.5, 2.65);
                fences.extend(boxed(g1, 4.0, 2.5, 2.65));
                let c = Changes { blockers: fences, spacing: 0.625, ..Changes::default() };
                let m =
                    reused(&w, &|x, y| (0.0, fence(x, y)), &c, ('A', 0)).unwrap_or_else(|e| panic!("{size} m faces, a {gate} m gate: {e}"));
                let x = (g0 + g1) / 2.0;
                let shut: Vec<f32> = (0..25).map(|i| 2.0 + i as f32 * 0.05).filter(|&y| walks_at(&m, x, y).is_none()).collect();
                assert!(shut.is_empty(), "{size} m faces, a {gate} m gate: shut at y {shut:?}");
                assert!(walks_at(&m, -2.0, 2.575).is_none(), "{size} m faces, a {gate} m gate: the fence");
            }
        }
    }

    /// Ground at the edge no node serves in the original stays as it was when a change elsewhere merges the tile: only ground
    /// the change cut off is blocked.
    #[test]
    fn ground_no_node_served_stays_as_it_was() {
        for size in [5.0, 10.0] {
            let corner = |x: f32, y: f32| (3.0..3.15).contains(&x) && y >= 3.0 || (3.0..3.15).contains(&y) && x >= 3.0;
            let w = slab(size, &[3.0, 3.15], &corner);
            let rock = |x: f32, y: f32| (-4.0..-3.5).contains(&x) && (-4.0..-3.5).contains(&y);
            let c = Changes { blockers: boxed(-4.0, -3.5, -4.0, -3.5), spacing: 0.625, ..Changes::default() };
            let m = reused(&w, &|x, y| (0.0, corner(x, y) || rock(x, y)), &c, ('A', 0))
                .unwrap_or_else(|e| panic!("{size} m faces, a rock: {e}"));
            assert!(walks_at(&m, -3.75, -3.75).is_none(), "{size} m faces: the rock");
            assert!(walks_at(&m, 4.2, 4.2).is_some(), "{size} m faces: the walled-off corner, as in the original");
        }
    }

    /// Two nodes each on an island no exit reaches: the rock between them gone joins them in one region, which crashes the
    /// game, so the tile is built anew.
    #[test]
    fn two_island_nodes_joined_are_built_anew() {
        for size in [5.0, 10.0] {
            let island = |x: f32, y: f32| x.abs() < 3.0 && y.abs() < 3.0;
            let wall = |x: f32, y: f32| !island(x, y) || x.abs() < 0.5;
            let w = slab(size, &[-3.0, -0.5, 0.5, 3.0], &wall);
            let as_was = |x: f32, y: f32| (0.0, wall(x, y));
            let none = Changes { spacing: 0.625, ..Changes::default() };
            assert!(reused(&w, &as_was, &none, ('M', 0)).is_ok(), "{size} m faces: as imported");
            let gone = Changes { unblocked: boxed(-0.5, 0.5, -3.0, 3.0), spacing: 0.625, ..Changes::default() };
            assert_eq!(
                reused(&w, &|x, y| (0.0, !island(x, y)), &gone, ('M', 0)).err(),
                Some("merged with its changes, the original's path node doesn't serve it as it did"),
                "{size} m faces: the rock between them gone"
            );
        }
    }

    /// A cliff of thin, near-upright faces fanned from its foot's west end, under a plateau of 2.5 m squares: a rock against
    /// the cliff's top east of a corner the squares share takes that corner down to the ground's, which rounds the cliff off,
    /// and the square west of it, which the rock doesn't touch, is the ground's too, split to its sampling, not tilted whole; the
    /// cliff's faces, which don't walk, tilt with it.
    #[test]
    fn a_face_a_moved_corner_reaches_is_split_not_tilted() {
        let xs = [-5.0, -2.5, 0.0, 2.5, 5.0];
        // (The foot's corners, then the plateau's rows, from the cliff's top north.)
        let mut verts: Vec<[f32; 3]> = vec![[-5.0, -5.0, 0.0], [5.0, -5.0, 0.0], [5.0, 0.0, 0.0], [-5.0, 0.0, 0.0]];
        for y in [0.05, 2.5, 5.0] {
            verts.extend(xs.iter().map(|&x| [x, y, 3.0]));
        }
        let at = |row: usize, i: usize| (4 + row * 5 + i) as u32;
        let mut faces = vec![([0, 1, 2], MAT_GRASS), ([0, 2, 3], MAT_GRASS)];
        faces.extend((0..4).map(|i| ([3, at(0, i + 1), at(0, i)], MAT_NONWALK)));
        faces.push(([3, 2, at(0, 4)], MAT_NONWALK));
        for row in 0..2 {
            for i in 0..4 {
                faces.push(([at(row, i), at(row, i + 1), at(row + 1, i + 1)], MAT_GRASS));
                faces.push(([at(row, i), at(row + 1, i + 1), at(row + 1, i)], MAT_GRASS));
            }
        }
        let w = Walk { verts, faces, locked: Vec::new() };
        let rounded = |x: f32| 1.2 * (1.0 - (x - 0.6).abs() / 1.5).max(0.0);
        let rock = |x: f32, y: f32| (0.0..0.5).contains(&x) && (0.05..0.5).contains(&y);
        let point = |x: f32, y: f32| {
            if y < 0.0 {
                (0.0, false)
            } else if y <= 0.05 {
                (y / 0.05 * (3.0 - rounded(x)), true)
            } else {
                (3.0, rock(x, y))
            }
        };
        let c = Changes { blockers: boxed(0.0, 0.5, 0.05, 0.5), spacing: 0.625, ..Changes::default() };
        let m = reused(&w, &point, &c, ('A', 0)).unwrap_or_else(|e| panic!("merged: {e}"));
        assert!(walks_at(&m, -1.0, 1.0).is_some_and(|z| (z - 3.0).abs() < 0.05), "the plateau west of the rock");
        for fine in [false, true] {
            let (m, _) = mixed(&w, &point, &c, fine);
            let moved = |v: &[f32; 3]| {
                w.verts.iter().any(|o| (o[0] - v[0]).abs() < 1e-4 && (o[1] - v[1]).abs() < 1e-4 && (o[2] - v[2]).abs() > 1e-3)
            };
            let long: Vec<[[f32; 3]; 3]> = m
                .faces
                .iter()
                .filter(|(_, mat)| *mat != MAT_NONWALK)
                .map(|(f, _)| f.map(|k| m.verts[k as usize]))
                .filter(|c| c.iter().any(moved))
                .filter(|c| (0..3).any(|e| (c[e][0] - c[(e + 1) % 3][0]).hypot(c[e][1] - c[(e + 1) % 3][1]) > super::REFINED + 1e-3))
                .collect();
            assert!(long.is_empty(), "fine {fine}: {} walkable faces with a corner moved left long, as {:?}", long.len(), long.first());
        }
    }

    /// Ground beside a strip a merge blocks along a fence is as near through the merge as on the ground, though the merge's
    /// faces there are long and thin, their middles metres apart.
    #[test]
    fn long_thin_faces_beside_a_blocked_strip_keep_their_ground_near() {
        // (Strips 0.2 m wide running the tile's length, each two thin faces; the merge blocks the one along the fence.)
        let xs: Vec<f32> = (0..=49).map(|i| -4.95 + i as f32 * 0.2).collect();
        let verts: Vec<[f32; 3]> = xs.iter().flat_map(|&x| [[x, -5.0, 0.0], [x, 5.0, 0.0]]).collect();
        let strips = |blocked: &dyn Fn(f32) -> bool| {
            let mut faces = Vec::new();
            for (i, &x) in xs.iter().take(49).enumerate() {
                let (a, b, c, d) = ((2 * i) as u32, (2 * i + 2) as u32, (2 * i + 3) as u32, (2 * i + 1) as u32);
                let m = if blocked(x) { MAT_NONWALK } else { MAT_GRASS };
                faces.extend([([a, b, c], m), ([a, c, d], m)]);
            }
            Walk { verts: verts.clone(), faces, locked: Vec::new() }
        };
        let (o, m) = (strips(&|_| false), strips(&|x| (x - 0.05).abs() < 1e-3));
        let fence = |x: f32, _: f32| (0.0, (0.0..0.05).contains(&x));
        assert!(super::keeps_passages(&Original::new(&o), &Original::new(&m), &fence));
    }

    /// A merge whose search costs past the limit is built anew, never kept unsplit; a tile nothing changed on is the original's,
    /// split, whatever its cost.
    #[test]
    fn a_merge_too_costly_is_built_anew() {
        let w = slab(5.0, &[], &|_, _| false);
        let fence = |x: f32, y: f32| x.abs() < 4.0 && (2.5..2.65).contains(&y);
        let c = Changes { blockers: boxed(-4.0, 4.0, 2.5, 2.65), spacing: 0.625, ..Changes::default() };
        let split = |w: &Walk| Walk { locked: vec![true; w.faces.len()], ..w.clone() };
        let dear = |_: &Walk| super::CROSSING_LIMIT + 1;
        let r = reuse(&w, &|x, y| (0.0, fence(x, y)), &c, ('A', 0), &split, &dear);
        assert_eq!(r.err(), Some("merged with its changes, its path node's crossings cost the game's search past its limit"));
        let none = Changes { spacing: 0.625, ..Changes::default() };
        let (held, _) = reuse(&w, &|_, _| (0.0, false), &none, ('A', 0), &split, &dear).unwrap();
        assert_eq!(held.locked.len(), held.faces.len(), "split");
    }

    /// A face of the original standing upright, flattened by a change: nothing to walk on, so gone; and seen from above, shapes
    /// meeting edge to edge don't overlap.
    #[test]
    fn a_flattened_upright_face_is_dropped() {
        let mut w = slab(10.0, &[], &|_, _| false);
        // (An upright face 0.5 m long and 1 m high, in the cell changed.)
        let k = w.verts.len() as u32;
        w.verts.extend([[0.7, -4.7, 0.0], [1.2, -4.7, 0.0], [1.2, -4.7, 1.0]]);
        w.faces.push(([k, k + 1, k + 2], MAT_GRASS));
        let c = Changes { cells: vec![[0.625, -5.0]], spacing: 0.625, ..Changes::default() };
        let (m, _) = mixed(&w, &|_, _| (1.0, false), &c, true);
        let flat = |f: &[u32; 3]| super::area_2d(&f.map(|k| [m.verts[k as usize][0], m.verts[k as usize][1]])).abs() < 1e-6;
        assert!(!m.faces.iter().any(|(f, _)| flat(f)), "no face of no area");
        assert!(!super::overlaps(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]], &[[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]), "edge to edge");
        assert!(super::overlaps(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]], &[[0.2, 0.2], [3.0, 0.2], [0.2, 3.0]]), "over");
    }

    /// An area with more than 90% of its heights off the import's holds no record of it; one with fewer, however many, does.
    #[test]
    fn nearly_every_height_off_is_no_record_of_the_import() {
        let off = |n: usize| (0..1000).map(|k| k < n).collect::<Vec<bool>>();
        assert!(!super::drifted(&off(0)) && !super::drifted(&off(850)) && !super::drifted(&off(900)), "up to 90%");
        assert!(super::drifted(&off(901)) && super::drifted(&off(1000)), "past it");
    }

    /// An area's changes go to the tiles they touch, tile-centred: a changed height to the four cells round it.
    #[test]
    fn an_areas_changes_go_to_the_tiles_they_touch() {
        let mut changed = vec![false; 33 * 17];
        changed[3 * 33 + 20] = true;
        let blockers = boxed(12.0, 13.0, 4.0, 5.0);
        let unblocked = boxed(2.0, 3.0, 2.0, 3.0);
        let a = AreaChanges { width: 33, spacing: 0.625, changed, blockers, unblocked, other: vec![[[9.9, 9.0], [10.1, 9.5]]] };
        let (west, east) = (a.on(0, 0), a.on(1, 0));
        assert!(west.cells.is_empty() && west.blockers.is_empty() && west.other);
        assert_eq!(west.unblocked, boxed(-3.0, -2.0, -3.0, -2.0));
        assert!(east.unblocked.is_empty());
        let mut cells = east.cells.clone();
        cells.sort_by(|p, q| p.partial_cmp(q).unwrap());
        assert_eq!(cells, [[-3.125, -3.75], [-3.125, -3.125], [-2.5, -3.75], [-2.5, -3.125]]);
        assert_eq!(east.blockers, boxed(-3.0, -2.0, -1.0, 0.0));
        assert!(east.other);
    }

    /// A rebuilt tile's original walkmesh split small: the same ground, the same surfaces, faces still meeting edge to edge, no
    /// edge longer than asked for.
    #[test]
    fn an_original_walkmesh_split_small_is_the_same_ground() {
        let v = [[-5.0, -5.0, -0.5], [5.0, -5.0, 0.5], [5.0, 5.0, 0.5], [-5.0, 5.0, -0.5]];
        let w = Walk { verts: v.to_vec(), faces: vec![([0, 1, 2], MAT_GRASS), ([0, 2, 3], MAT_NONWALK)], locked: Vec::new() };
        let r = refined_where(&w, 0.625, &|_| true);
        let mut edges: std::collections::HashMap<(u32, u32), usize> = Default::default();
        let mut area = [0.0f32; 2];
        for (f, m) in &r.faces {
            let c = f.map(|k| r.verts[k as usize]);
            area[usize::from(*m == MAT_NONWALK)] +=
                ((c[1][0] - c[0][0]) * (c[2][1] - c[0][1]) - (c[2][0] - c[0][0]) * (c[1][1] - c[0][1])) / 2.0;
            for e in 0..3 {
                let (a, b) = (f[e], f[(e + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
                let (p, q) = (r.verts[a as usize], r.verts[b as usize]);
                assert!((p[0] - q[0]).hypot(p[1] - q[1]).hypot(p[2] - q[2]) <= 0.625);
            }
        }
        assert!((area[0] - 50.0).abs() < 1e-3 && (area[1] - 50.0).abs() < 1e-3, "{area:?}: each anticlockwise, as was");
        for ((a, b), n) in edges {
            let (p, q) = (r.verts[a as usize], r.verts[b as usize]);
            let rim = |k: usize| p[k].abs() > 4.999 && q[k].abs() > 4.999 && p[k] == q[k];
            assert!(n == 2 || (n == 1 && (rim(0) || rim(1))), "edge {p:?} {q:?} in {n} faces");
        }
        assert!(r.verts.iter().all(|p| (p[2] - p[0] / 10.0).abs() < 1e-5), "on the same plane");
    }

    /// A tile's original walkmesh read from its `.wok` and placed: turned with the tile, walkable as surfacemat.2da says, moved to
    /// a rebuilt tile's level; a kept tile's as it stands.
    #[test]
    fn an_original_walkmesh_is_turned_moved_and_split_as_its_tile() {
        // (Its south-east half blocked: surfacemat row 2 doesn't walk.)
        let v = [[-5.0, -5.0, 0.0], [5.0, -5.0, 0.0], [5.0, 5.0, 0.0], [-5.0, 5.0, 0.0]];
        let wok = Walk { verts: v.to_vec(), faces: vec![([0, 1, 2], 2), ([0, 2, 3], 1)], locked: Vec::new() };
        let data = super::super::tile::crlf(&super::super::tile::tile_wok("t", &wok));
        let faces = crate::keep::walkmesh_of(&data, 1).unwrap();
        let walkable = |m: u32| m != 2;
        let blocked = |w: &Walk| -> Vec<[f32; 3]> {
            w.faces.iter().filter(|(_, m)| *m == MAT_NONWALK).flat_map(|(f, _)| f.map(|k| w.verts[k as usize])).collect()
        };
        let kept = original_walk(&faces, &walkable, 0.0);
        assert_eq!(kept.faces.len(), 2);
        // (A quarter turn anticlockwise: the north-east half blocked, its corner (5, -5) now at (5, 5).)
        let b = blocked(&kept);
        assert!(b.iter().any(|p| (p[0] - 5.0).abs() < 1e-4 && (p[1] - 5.0).abs() < 1e-4));
        assert!(b.iter().all(|p| p[0] + p[1] > -1e-4), "{b:?}");
        let rebuilt = original_walk(&faces, &walkable, 2.5);
        assert!(rebuilt.faces.len() == 2 && rebuilt.verts.iter().all(|p| (p[2] - 2.5).abs() < 1e-5));
        let b = blocked(&rebuilt);
        assert!(!b.is_empty() && b.iter().all(|p| p[0] + p[1] > -1e-4), "the same half, turned");
    }

    /// What an export writes of a rebuilt tile planned on its original's walkmesh: that walkmesh, split only along a painted path
    /// so its faces take the path's surface, and path node as the plan held them, and the `.wok` reading back the same.
    #[test]
    fn an_export_writes_a_rebuilt_tile_on_its_originals_walkmesh() {
        let n = super::tiles_x() * super::tiles_y();
        let (tx, ty) = (5 % super::tiles_x(), 5 / super::tiles_x());
        // (A path painted 1 m wide down the tile's middle: surfacemat row 1, dirt.)
        let mid = (tx as f32 + 0.5) * TILE;
        let path = |x: f32, _: f32| if (x - mid).abs() < 0.5 { 1 } else { MAT_GRASS };
        let v = [[-5.0, -5.0, 0.0], [5.0, -5.0, 0.0], [5.0, 5.0, 0.0], [-5.0, 5.0, 0.0]];
        let big = Walk { verts: v.to_vec(), faces: vec![([0, 1, 2], MAT_GRASS), ([0, 2, 3], MAT_GRASS)], locked: Vec::new() };
        let mine = super::super::tile::split_where(&big, tx, ty, &path);
        let mut kept = vec![None; n];
        kept[5] = Some((mine.clone(), 'C', 1u8));
        let mut walks: Vec<Walk> = (0..n).map(|i| super::walkmesh_raw(i % super::tiles_x(), i / super::tiles_x())).collect();
        walks[5] = mine.clone();
        let layouts = super::plan_rounds_with(&mut walks, &kept);
        assert_eq!(layouts[5], ('C', 1));
        assert_eq!((&walks[5].verts, &walks[5].faces), (&mine.verts, &mine.faces), "held as given");
        let surfaced = super::super::tile::surfaced_with(&walks[5], tx, ty, path);
        let on_path = |f: &[u32; 3]| f.iter().all(|&k| surfaced.verts[k as usize][0].abs() <= 0.5 + 0.625);
        assert!(surfaced.faces.iter().filter(|(_, m)| *m == 1).count() >= 8, "the path's faces");
        assert!(surfaced.faces.iter().filter(|(_, m)| *m == 1).all(|(f, _)| on_path(f)), "only near it");
        // (Split only along it: the game searches few more faces.)
        let everywhere = refined_where(&big, 0.625, &|_| true).faces.len();
        assert!(surfaced.faces.len() < everywhere / 2, "{} faces, {everywhere} split everywhere", surfaced.faces.len());
        let unsplit = super::super::tile::surfaced_with(&big, tx, ty, path);
        assert!(unsplit.faces.iter().all(|(_, m)| *m == MAT_GRASS), "unsplit, its two faces miss it");
        let data = super::super::tile::crlf(&super::super::tile::tile_wok("t", &surfaced));
        let back = crate::keep::walkmesh_of(&data, 0).unwrap();
        assert_eq!(back.len(), surfaced.faces.len());
        for ((p, m), (f, want)) in back.iter().zip(&surfaced.faces) {
            assert_eq!(m, want);
            for (a, k) in p.iter().zip(f) {
                let b = surfaced.verts[*k as usize];
                assert!((a.x - b[0]).abs() < 1e-3 && (a.y - b[1]).abs() < 1e-3 && (a.z - b[2]).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn an_export_is_marked_only_while_it_runs() {
        assert!(!EXPORTING.get());
        assert!(as_export(|| as_export(|| EXPORTING.get()) && EXPORTING.get()));
        assert!(!EXPORTING.get());
        // Put back after a panic too, and only on the thread that exported.
        assert!(std::panic::catch_unwind(|| as_export(|| panic!("in an export"))).is_err());
        assert!(!EXPORTING.get());
        assert!(as_export(|| !std::thread::scope(|s| s.spawn(|| EXPORTING.get()).join().unwrap())));
    }

    #[test]
    fn walkmesh_heights_are_whole_millimetres() {
        let w = super::walkmesh_raw(1, 1);
        for v in &w.verts {
            let mm = v[2] * 1000.0;
            assert!((mm - mm.round()).abs() < 0.01, "{v:?}");
            // (printed as the .wok has it: no more than three decimals)
            assert!(super::super::num(v[2]).split('.').nth(1).is_none_or(|d| d.len() <= 3), "{}", super::super::num(v[2]));
        }
    }

    // ajh's tests of thin walls on the walkmesh, on a flat floor: the real footprint, scene, RTIN, seams and simplifier.
    /// The footprint of a wall from `a` to `b`, with a 2.67 m opening for a gate `fraction` of the way.
    fn collision_wall(a: [f64; 2], b: [f64; 2], fraction: Option<f64>) -> Vec<[[f32; 2]; 3]> {
        let at = |t: f64| [(a[0] + (b[0] - a[0]) * t) as f32, (a[1] + (b[1] - a[1]) * t) as f32];
        let run = |t0: f64, t1: f64| {
            crate::wall::Wall {
                points: vec![at(t0), at(t1)],
                closed: false,
                corners: Vec::new(),
                height: 1.2,
                pointed: false,
                style: crate::wall::Style::Coursed,
                base: false,
                wear: 0.0,
                moss: 0.0,
                soil: 0.0,
                weeds: 0.0,
                ivy: 0.0,
                textures: Vec::new(),
                brightness: 1.0,
                seed: 1,
                id: 0,
                gates: Vec::new(),
            }
            .footprint()
        };
        let half = 1.335 / (b[0] - a[0]).hypot(b[1] - a[1]);
        fraction.map_or_else(|| run(0.0, 1.0), |f| [run(0.0, f - half), run(f + half, 1.0)].concat())
    }

    fn collision_scene(walls: &[Vec<[[f32; 2]; 3]>], size: [usize; 2]) -> crate::objects::Scene {
        crate::objects::masonry_test_scene(&walls.concat(), size.map(|n| n as f32 * TILE))
    }

    fn collision_meshes(scene: &crate::objects::Scene, size: [usize; 2], exact: bool) -> Vec<crate::seams::TileMesh> {
        let mut meshes = Vec::new();
        for ty in 0..size[1] {
            for tx in 0..size[0] {
                let floor = |x: f32, y: f32, _: f32| (5.0, scene.blocks(x, y));
                let w = super::walkmesh_walled(tx, ty, &floor, &|_, _| false, &|t| exact && scene.masonry_intersects(&t), 0.0);
                meshes.push(crate::seams::TileMesh {
                    locked: w.locked,
                    origin: (tx as f32 * 10.0 + 5.0, ty as f32 * 10.0 + 5.0),
                    verts: w.verts,
                    faces: w.faces.into_iter().map(|(f, m)| (f, m != MAT_NONWALK)).collect(),
                });
            }
        }
        crate::seams::reconcile(&mut meshes, TILE);
        meshes
    }

    fn collision_readback(scene: &crate::objects::Scene, meshes: Vec<crate::seams::TileMesh>) -> crate::seams::Connectivity {
        let simplified: Vec<_> = meshes
            .into_iter()
            .map(|m| {
                // The normal export simplifies the WOK after reconciling it. No walkable
                // triangle in that output may overlap a fitted masonry footprint.
                for (i, (_, walk)) in m.faces.iter().enumerate() {
                    assert!(!m.locked.get(i).copied().unwrap_or(false) || !walk, "hole filling reopened masonry");
                }
                let w = Walk {
                    verts: m.verts,
                    faces: m.faces.into_iter().map(|(f, walk)| (f, if walk { MAT_GRASS } else { MAT_NONWALK })).collect(),
                    locked: m.locked,
                }
                .simplified();
                let m = crate::seams::TileMesh {
                    locked: Vec::new(),
                    origin: m.origin,
                    verts: w.verts,
                    faces: w.faces.into_iter().map(|(f, mat)| (f, mat != MAT_NONWALK)).collect(),
                };
                for (f, walk) in &m.faces {
                    let t = f.map(|v| {
                        let p = m.verts[v as usize];
                        [p[0] + m.origin.0, p[1] + m.origin.1]
                    });
                    assert!(!walk || !scene.masonry_intersects(&t), "walkable WOK triangle covers masonry: {t:?}");
                }
                m
            })
            .collect();
        // The WOK simplifier can coalesce adjacent same-surface border segments.
        // NWN crosses by position, so match overlapping spans on the shared edge.
        crate::seams::Connectivity::with_loose(&simplified, TILE, &vec![true; simplified.len()])
    }

    fn check_gate_passage(conn: &crate::seams::Connectivity, centre: [f64; 2], direction: [f64; 2]) {
        let at = |along: f64, across: f64| {
            [
                (centre[0] + along * direction[0] - across * direction[1]) as f32,
                (centre[1] + along * direction[1] + across * direction[0]) as f32,
            ]
        };
        // The masonry flanks of the original native probe are +/-3.735 m from the gate.
        for along in [-3.735, 3.735] {
            let [x, y] = at(along, 0.0);
            assert!(conn.component(x, y).is_none(), "masonry flank can be walked at {x},{y}");
        }
        // A direct crossing of the open masonry aperture must be walkable throughout,
        // in either direction. Test the centre and two neighbouring lines, not a route
        // that might go around the wall end. Door/PWK state is tested on native NWN.
        for along in [-0.1, 0.0, 0.1] {
            let mut component = None;
            for k in -24..=24 {
                let [x, y] = at(along, f64::from(k) * 0.05);
                let c = conn.component(x, y).unwrap_or_else(|| panic!("gate corridor blocked at {x},{y}"));
                assert!(component.is_none_or(|old| old == c), "gate corridor disconnected");
                component = Some(c);
            }
        }
    }

    #[test]
    fn actual_five_gate_fixture_keeps_masonry_and_open_passages() {
        // gatesqa.json / native-readback.json from the failed 3dc485f qualification.
        // Exact authored endpoints and fractions (not the offset door leaf planes).
        let data = [
            ([5.049944625132291, 5.981299857590443], [34.88596494022466, 5.981299857590436], 0.580597014925374),
            ([12.95091420192665, 13.885842562160484], [25.178504974786218, 13.885842562160484], 0.5729927007299255),
            ([12.925189903495355, 21.824137008381797], [25.17888607550372, 21.824137008381797], 0.5072992700729904),
            ([12.899355529436653, 29.79639983447378], [25.179268806971255, 29.79639983447378], 0.5729927007299258),
            ([12.873410371706733, 37.802849536643414], [25.179653179678365, 37.802849536643414], 0.5729927007299258),
        ];
        let walls: Vec<_> = data.iter().map(|&(a, b, f)| collision_wall(a, b, Some(f))).collect();
        let scene = collision_scene(&walls, [5, 5]);
        // Old point sampling misses both complete Iron arch flanks.
        let y = 37.802849536643414_f64 as f32;
        let xs = [16.18979767_f64, 23.65979767].map(|x| x as f32);
        let old = crate::seams::Connectivity::new(&collision_meshes(&scene, [5, 5], false), TILE);
        for x in xs {
            assert!(scene.blocks(x, y));
            assert!(!scene.blocks(x, 37.5) && !scene.blocks(x, 38.125));
            assert!(old.component(x, y).is_some());
        }
        let conn = collision_readback(&scene, collision_meshes(&scene, [5, 5], true));
        for (a, b, fraction) in data {
            let centre = [a[0] + (b[0] - a[0]) * fraction, a[1] + (b[1] - a[1]) * fraction];
            check_gate_passage(&conn, centre, [1.0, 0.0]);
        }
    }

    #[test]
    fn fitted_masonry_covers_grid_phases_rotations_and_tile_edges() {
        // Translate within a walkmesh cell, rotate, and cross a shared tile edge or corner.
        for angle in [0.0f64, 15.0, 30.0, 45.0, 60.0, 90.0, 135.0, 165.0] {
            let direction = [angle.to_radians().cos(), angle.to_radians().sin()];
            for [dx, dy] in [[0.0, 0.0], [0.15625, 0.15625], [0.3125, 0.3125], [0.3125, 0.46875], [0.46875, 0.0]] {
                let centre = [10.0 + dx, 10.0 + dy];
                let a = std::array::from_fn(|i| centre[i] - direction[i] * 7.0);
                let b = std::array::from_fn(|i| centre[i] + direction[i] * 7.0);
                let scene = collision_scene(&[collision_wall(a, b, Some(0.5))], [2, 2]);
                let conn = collision_readback(&scene, collision_meshes(&scene, [2, 2], true));
                check_gate_passage(&conn, centre, direction);
            }
        }
    }

    #[test]
    fn short_masonry_is_not_reopened_as_a_small_hole() {
        // An interior course shorter than the hole-fill threshold, centred in
        // the same sample gap as the reported failure.
        let scene = collision_scene(&[collision_wall([4.2, 5.3125], [5.4, 5.3125], None)], [1, 1]);
        let mut meshes = collision_meshes(&scene, [1, 1], true);
        assert!(meshes[0].locked.iter().any(|&locked| locked));
        let conn = collision_readback(&scene, collision_meshes(&scene, [1, 1], true));
        // The unprotected version is a small interior hole, which the existing
        // reconciler deliberately fills. The protection is per face, not a global switch.
        if std::env::var_os("LS_KEEP_HOLES").is_none() {
            meshes[0].locked.clear();
            crate::seams::reconcile(&mut meshes, TILE);
            assert!(crate::seams::Connectivity::new(&meshes, TILE).component(4.8, 5.3125).is_some());
        }
        assert!(conn.component(4.8, 5.3125).is_none());
        assert!(conn.component(4.8, 3.5).is_some() && conn.component(4.8, 7.0).is_some());
    }

    #[test]
    fn capped_and_full_routes_are_kept_apart() {
        let area = crate::sim::area::tests::u_tile();
        let (plan, ends) = ([0xc4; 20], [((2.0, 1.0), (8.0, 1.0))]);
        let used_at = |cap| simulate_all(&area, plan, &ends, cap)[0].stats.intra_used;
        let capped = used_at(200_000);
        let used = used_at(i64::MAX);
        assert!(capped > 200_000 && used > capped, "{capped} capped, {used} full");
        // Both kept for the plan, neither stands in for the other.
        assert_eq!((used_at(200_000), used_at(i64::MAX)), (capped, used));
    }
}
