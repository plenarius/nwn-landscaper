// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The starter set `caves` (docs/DESIGN-geomorphs.md, "Second step"): five cave geomorphs, 4 by 4 tiles, made in code so a
//! builder can generate before authoring anything. A dead end, a bend, a straight, a T and a crossing: a chamber in the
//! middle and a passage 6.5 m wide to each open side.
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
/// How far a passage runs straight in from the edge before it turns to the chamber.
const STRAIGHT: f64 = 7.0;
/// Paint: the palette's rock, floor and the floor's edge.
const PALETTE: [&str; 3] = ["rockCave", "gravelGrey", "dirtDark"];
/// The tile light the chamber tiles get (lightcolor.2da: a torch's orange).
const LIGHT: u32 = 28;

/// The five: id, name, open sides, the chamber's radius.
const SHAPES: [(&str, &str, &[Dir], f64); 5] = [
    ("deadend", "Dead end", &[Dir::S], 7.0),
    ("bend", "Bend", &[Dir::S, Dir::E], 5.5),
    ("straight", "Straight", &[Dir::N, Dir::S], 4.5),
    ("tee", "T", &[Dir::W, Dir::E, Dir::S], 6.5),
    ("cross", "Crossing", &[Dir::N, Dir::E, Dir::S, Dir::W], 8.0),
];

/// Where open side `d`'s passage meets the edge (metres from the south-west corner of a square `side` long).
fn mouth(d: Dir, side: f64) -> ((f64, f64), (f64, f64)) {
    let t = side / SIZE as f64;
    // (the point on the edge, the way in)
    match d {
        Dir::N => ((1.5 * t, side), (0.0, -1.0)),
        Dir::E => ((side, 2.5 * t), (-1.0, 0.0)),
        Dir::S => ((2.5 * t, 0.0), (0.0, 1.0)),
        Dir::W => ((0.0, 1.5 * t), (1.0, 0.0)),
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
fn shape(open: &[Dir], chamber: f64) -> (Block, Vec<[u32; 2]>) {
    let n = SIZE * TILE_SAMPLES + 1;
    let side = (n - 1) as f64 * SPACING;
    let centre = (side / 2.0, side / 2.0);
    let paths: Vec<[(f64, f64); 3]> = open
        .iter()
        .map(|&d| {
            let (edge, (ix, iy)) = mouth(d, side);
            let bend = (edge.0 + ix * STRAIGHT, edge.1 + iy * STRAIGHT);
            [edge, bend, centre]
        })
        .collect();
    let mut heights = vec![ROOF; n * n];
    let mut paint = vec![0u8; n * n];
    let mut blend = vec![0u8; n * n * 2];
    for j in 0..n {
        for i in 0..n {
            let p = (i as f64 * SPACING, j as f64 * SPACING);
            let along = paths
                .iter()
                .map(|q| segment_distance(p, q[0], q[1]).min(segment_distance(p, q[1], q[2])) - HALF)
                .fold(f64::INFINITY, f64::min);
            let room = ((p.0 - centre.0).powi(2) + (p.1 - centre.1).powi(2)).sqrt() - chamber;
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
        }
    }
    let ground =
        Block::new(n, n, heights, paint, None).and_then(|b| b.with_blend(Some(&blend))).unwrap_or_else(|_| Block::flat(n, n, ROOF));
    let mut lights = vec![[0, 0]; SIZE * SIZE];
    for ty in 0..SIZE {
        for tx in 0..SIZE {
            let c = ((tx as f64 + 0.5) * 10.0, (ty as f64 + 0.5) * 10.0);
            let near = ((c.0 - centre.0).powi(2) + (c.1 - centre.1).powi(2)).sqrt() < chamber + 6.0;
            if near {
                lights[ty * SIZE + tx] = [LIGHT, 0];
            }
        }
    }
    (ground, lights)
}

/// The set and its ground, geomorph by geomorph.
pub fn make() -> (Set, Vec<(String, Block)>) {
    let mut geomorphs = Vec::new();
    let mut grounds = Vec::new();
    for (id, name, open, chamber) in SHAPES {
        let (ground, lights) = shape(open, chamber);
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
        for ((id, _, open, _), g) in SHAPES.iter().zip(&set.geomorphs) {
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
