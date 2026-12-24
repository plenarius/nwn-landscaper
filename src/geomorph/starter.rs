// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The starter set `caves` (docs/DESIGN-geomorphs.md, "Second step"): ten cave geomorphs, 4 by 4 tiles, made in code so a
//! builder can generate before authoring anything. Two each of a dead end, a bend, a straight, a T and a crossing, with
//! passages 6.5 m wide that run only along the lines through tile centres, and rooms at tile centres.
//!
//! Every open side has its passage at the second tile edge counted clockwise (north: tile 1 from the west; east: tile 2 from
//! the south; south: tile 2 from the west; west: tile 1 from the south). Any turn keeps that, so each shape fits every way
//! round; a mirrored geomorph has its passages at the third tile edge clockwise, which is where an unmirrored neighbour's
//! meets it, so the generator lays them like a chess board's colours.

use std::path::Path;

use anyhow::Result;
use serde_json::{Map, json};

use super::{Dir, FORMAT, Geomorph, SET_FILE, SPACING, Set, read_sockets};
use crate::canvas::{Block, TILE_SAMPLES};

/// The set's folder name.
pub const NAME: &str = "caves";
/// Tiles a side.
const SIZE: usize = 4;
/// The rock's top: the roof.
const ROOF: f32 = 6.0;
/// A passage's half width (6.5 m wide).
const HALF: f64 = 3.25;
/// How far the wall climbs to the rock.
const WALL: f64 = 1.75;
/// Paint: the palette's rock, floor and the floor's edge.
const PALETTE: [&str; 3] = ["rockCave", "gravelGrey", "dirtDark"];
/// The tile light the lit tiles get (lightcolor.2da: a torch's orange).
const LIGHT: u32 = 28;

/// One geomorph: id, name, open sides, the ring's sides it uses ([`RING`]: 0 north, 1 east, 2 south, 3 west) and its rooms
/// (centre, radius in metres), each at a tile's centre.
type Shape = (&'static str, &'static str, &'static [Dir], &'static [usize], &'static [((f64, f64), f64)]);

/// The ten, two of each: every passage runs along a line through tile centres and turns only at a tile's centre, so it crosses
/// tile edges at their middles and never passes a tile corner (docs/handbook/caves.md, "Dig passages").
const SHAPES: [Shape; 10] = [
    ("deadend", "Dead end", &[Dir::S], &[], &[((25.0, 15.0), 5.5)]),
    ("deadend2", "Dead end, long", &[Dir::S], &[1], &[((25.0, 25.0), 5.5)]),
    ("bend", "Bend", &[Dir::S, Dir::E], &[1], &[((25.0, 25.0), 5.0)]),
    ("bend2", "Bend, the long way", &[Dir::S, Dir::E], &[2, 3, 0], &[((15.0, 15.0), 5.0)]),
    ("straight", "Straight", &[Dir::N, Dir::S], &[0, 1], &[]),
    ("straight2", "Straight with a room", &[Dir::N, Dir::S], &[3, 2], &[((15.0, 15.0), 5.5)]),
    ("tee", "T", &[Dir::W, Dir::E, Dir::S], &[1, 2], &[((25.0, 15.0), 5.5)]),
    ("tee2", "T round a pillar", &[Dir::W, Dir::E, Dir::S], &[0, 1, 2, 3], &[]),
    ("cross", "Crossing", &[Dir::N, Dir::E, Dir::S, Dir::W], &[0, 1, 2], &[((25.0, 25.0), 5.5)]),
    ("cross2", "Crossing round a pillar", &[Dir::N, Dir::E, Dir::S, Dir::W], &[0, 1, 2, 3], &[]),
];

/// The inner ring through the four middle tiles' centres: each open side's passage runs straight in to one of them
/// ([`inner`]), and the ring's sides, each from one side's centre to the next clockwise, join them.
const RING: [(Dir, Dir); 4] = [(Dir::N, Dir::E), (Dir::E, Dir::S), (Dir::S, Dir::W), (Dir::W, Dir::N)];

/// Where open side `d`'s passage meets the edge: the middle of its second tile edge counted clockwise.
fn mouth(d: Dir) -> (f64, f64) {
    match d {
        Dir::N => (15.0, 40.0),
        Dir::E => (40.0, 25.0),
        Dir::S => (25.0, 0.0),
        Dir::W => (0.0, 15.0),
    }
}

/// Where side `d`'s passage, run straight in from its mouth, meets the ring: a middle tile's centre.
fn inner(d: Dir) -> (f64, f64) {
    match d {
        Dir::N => (15.0, 25.0),
        Dir::E => (25.0, 25.0),
        Dir::S => (25.0, 15.0),
        Dir::W => (15.0, 15.0),
    }
}

fn segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

/// A small, smooth roughness of the floor from a hash, 0 near the edges so neighbours' edge rows stay identical.
fn rough(x: f64, y: f64, side: f64) -> f64 {
    let edge = x.min(y).min(side - x).min(side - y);
    let fade = ((edge - 8.0) / 6.0).clamp(0.0, 1.0);
    let v = (x * 0.37).sin() * (y * 0.29).cos() + 0.6 * (x * 0.11 + y * 0.17).sin();
    0.18 * v * fade
}

/// One shape's ground and tile lights.
fn shape(open: &[Dir], ring: &[usize], rooms: &[((f64, f64), f64)]) -> (Block, Vec<[u32; 2]>) {
    let n = SIZE * TILE_SAMPLES + 1;
    let side = (n - 1) as f64 * SPACING;
    let mut segments: Vec<((f64, f64), (f64, f64))> = open.iter().map(|&d| (mouth(d), inner(d))).collect();
    segments.extend(ring.iter().map(|&r| (inner(RING[r].0), inner(RING[r].1))));
    let mut heights = vec![ROOF; n * n];
    let mut paint = vec![0u8; n * n];
    let mut blend = vec![0u8; n * n * 2];
    let mut lit = [false; SIZE * SIZE];
    for j in 0..n {
        for i in 0..n {
            let p = (i as f64 * SPACING, j as f64 * SPACING);
            let along = segments.iter().map(|q| segment_distance(p, q.0, q.1) - HALF).fold(f64::INFINITY, f64::min);
            let room = rooms.iter().map(|(c, r)| ((p.0 - c.0).powi(2) + (p.1 - c.1).powi(2)).sqrt() - r).fold(f64::INFINITY, f64::min);
            let d = along.min(room);
            let k = j * n + i;
            if d < WALL {
                let t = (d / WALL).clamp(0.0, 1.0);
                let s = t * t * (3.0 - 2.0 * t);
                heights[k] = (f64::from(ROOF - 0.5) * s + rough(p.0, p.1, side) * (1.0 - s)) as f32;
                paint[k] = if d < -1.0 { 1 } else { 2 };
                if d < 0.0 && d > -1.5 {
                    blend[k * 2] = 1;
                    blend[k * 2 + 1] = ((1.0 + d / 1.5) * 120.0) as u8;
                }
            }
            // A tile is lit when its centre is floor.
            if d < 0.0 && i % TILE_SAMPLES == TILE_SAMPLES / 2 && j % TILE_SAMPLES == TILE_SAMPLES / 2 {
                lit[(j / TILE_SAMPLES) * SIZE + i / TILE_SAMPLES] = true;
            }
        }
    }
    let ground =
        Block::new(n, n, heights, paint, None).and_then(|b| b.with_blend(Some(&blend))).unwrap_or_else(|_| Block::flat(n, n, ROOF));
    let lights = lit.iter().map(|&l| if l { [LIGHT, 0] } else { [0, 0] }).collect();
    (ground, lights)
}

/// The set and its ground, geomorph by geomorph.
pub fn make() -> (Set, Vec<(String, Block)>) {
    let mut geomorphs = Vec::new();
    let mut grounds = Vec::new();
    for (id, name, open, ring, rooms) in SHAPES {
        let (ground, lights) = shape(open, ring, rooms);
        let (sockets, base) = read_sockets(&ground, SIZE, Some(ROOF), None);
        let mut rest = Map::new();
        rest.insert("palette".into(), json!(PALETTE));
        rest.insert("lists".into(), json!({ "lights": lights }));
        geomorphs.push(Geomorph { id: id.into(), name: name.into(), weight: 1.0, no_mirror: false, base, sockets, r#override: None, rest });
        grounds.push((id.to_string(), ground));
    }
    let set = Set {
        format: FORMAT,
        name: "Caves".into(),
        size: SIZE,
        kind: "underground".into(),
        roof: f64::from(ROOF),
        rock: None,
        clearance: None,
        geomorphs,
    };
    (set, grounds)
}

/// Writes the starter set into `dir` (a workspace's `geomorphs/`) as `caves/`.
pub fn write(dir: &Path) -> Result<()> {
    let folder = dir.join(NAME);
    std::fs::create_dir_all(&folder)?;
    let (set, grounds) = make();
    for (id, g) in grounds {
        crate::atomic::write(&folder.join(format!("{id}.lscb")), &g.encode())?;
    }
    crate::atomic::write(&folder.join(SET_FILE), &serde_json::to_vec_pretty(&set)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{Socket, Width};
    use super::*;

    #[test]
    fn each_open_side_reads_one_passage_at_its_second_edge_clockwise() {
        let (set, _) = make();
        let p = Some(Socket { level: 0, width: Width::Passage });
        for ((id, _, open, _, _), g) in SHAPES.iter().zip(&set.geomorphs) {
            assert_eq!(g.base, 0.0, "{id}");
            for d in Dir::ALL {
                let want = if open.contains(&d) {
                    match d {
                        Dir::N | Dir::W => vec![None, p, None, None],
                        Dir::E | Dir::S => vec![None, None, p, None],
                    }
                } else {
                    vec![None; 4]
                };
                assert_eq!(g.sockets.side(d), &want, "{id} side {}", d.key());
            }
        }
    }
}
