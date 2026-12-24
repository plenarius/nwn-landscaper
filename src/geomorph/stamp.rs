// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A layout stamped into a new area, as the editor saves one (`landscaper geomorph stamp`): each slot's ground turned,
//! mirrored and lifted to its level, the seams blended (docs/DESIGN-geomorphs.md, "Seams"), paint mapped to one palette, and
//! the tile lights moved with their tiles. Waypoints `WP_<area>_in` and `WP_<area>_out` mark the entrance and the exit.
//! The editor's own Stamp does the same with every list a geomorph carries; this one is for the command line and tests.

use std::path::Path;

use anyhow::{Result, ensure};
use base64::Engine;
use serde_json::{Value, json};

use super::plan::Layout;
use super::{Dir, LEVEL_M, Set, Transform, ground, load, transform_block};
use crate::canvas::{Block, TILE_SAMPLES};

/// Samples each side of a seam that ease towards the shared row: half a tile.
const EASE: usize = TILE_SAMPLES / 2;
/// The most tiles an area has a side.
const AREA_TILES: usize = 32;
/// Rock is void from this far under the roof up.
const VOID_BELOW: f32 = crate::heightmap::VOID_BELOW;

/// One slot's ground as placed: heights lifted, paint in the area's palette.
struct Placed {
    ground: Block,
    /// Each sample: rock (void), kept at the roof through the blend.
    rock: Vec<bool>,
}

/// Area `name` (1 to 9 lower case letters, digits or `_`) from `layout`, its set read from the workspace at `root`.
pub fn area(root: &Path, layout: &Layout, name: &str) -> Result<Value> {
    ensure!((1..=9).contains(&name.len()) && super::name_ok(name), "an area's name is 1 to 9 lower case letters, digits or _");
    let set: Set = load(root, &layout.set)?;
    let [w, h] = layout.settings.slots;
    let (tx, ty) = (w * set.size, h * set.size);
    ensure!(tx <= AREA_TILES && ty <= AREA_TILES, "{tx} by {ty} tiles: an area has at most {AREA_TILES} a side");
    let n = set.samples();
    // Level 0's floor lies at 0 here, so the roof is as high as the set's is over its floor.
    let (from, roof) = (set.roof as f32, set.rock.unwrap_or(super::ROCK) as f32);
    let mut palette: Vec<String> = Vec::new();
    let mut placed: Vec<Placed> = Vec::new();
    let mut lights = vec![json!([0, 0]); tx * ty];
    // Objects, things and ambience, moved to their slot, numbered afresh; a tag gets its slot's number.
    let mut carried: [Vec<Value>; 3] = Default::default();
    let side_m = set.size as f64 * 10.0;
    for (slot_no, s) in layout.slots.iter().enumerate() {
        let g = set.get(&s.id).ok_or_else(|| anyhow::anyhow!("set {} has no geomorph {}", layout.set, s.id))?;
        let t = Transform { turn: s.turn, mirror: s.mirror };
        let mut b = transform_block(&ground(root, &layout.set, &set, &s.id)?, t);
        // Paint to the area's palette, by texture name.
        let names: Vec<String> =
            g.rest.get("palette").and_then(Value::as_array).into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
        let map: Vec<u8> = names
            .iter()
            .map(|p| {
                let k = palette.iter().position(|q| q == p).unwrap_or_else(|| {
                    palette.push(p.clone());
                    palette.len() - 1
                });
                u8::try_from(k).unwrap_or(0)
            })
            .collect();
        let to = |v: u8| map.get(usize::from(v)).copied().unwrap_or(0);
        b.paint.iter_mut().for_each(|p| *p = to(*p));
        if let Some(bl) = b.blend.as_mut() {
            bl.iter_mut().filter(|p| p[1] > 0).for_each(|p| p[0] = to(p[0]));
        }
        let lift = (f64::from(s.level) * LEVEL_M - g.base) as f32;
        let rock: Vec<bool> = b.heights.iter().map(|&v| v >= from - VOID_BELOW).collect();
        for (v, r) in b.heights.iter_mut().zip(&rock) {
            *v = if *r { roof } else { *v + lift };
        }
        placed.push(Placed { ground: b, rock });
        for (list, out) in ["objects", "things", "ambience"].iter().zip(carried.iter_mut()) {
            for item in g.rest.get("lists").and_then(|l| l.get(*list)).and_then(Value::as_array).into_iter().flatten() {
                let mut item = item.clone();
                let (Some(x), Some(y)) = (item["x"].as_f64(), item["y"].as_f64()) else { continue };
                let (x, y) = t.point(x, y, side_m);
                item["x"] = json!(s.x as f64 * side_m + x);
                item["y"] = json!(s.y as f64 * side_m + y);
                if let Some(z) = item["z"].as_f64() {
                    item["z"] = json!(z + f64::from(lift));
                }
                if let Some(b) = item["bearing"].as_f64() {
                    item["bearing"] = json!(t.bearing(b.to_degrees()).to_radians());
                }
                // (Mirrored, it tips the other way: its own X stays its X, its Y points the other way.)
                if let Some(p) = item["pitch"].as_f64().filter(|_| t.mirror) {
                    item["pitch"] = json!(-p);
                }
                if let Some(tag) = item["tag"].as_str().filter(|t| !t.is_empty()) {
                    item["tag"] = json!(format!("{tag}_{slot_no}"));
                }
                out.push(item);
            }
        }
        // The tile lights move with their tiles.
        if let Some(l) = g.rest.get("lists").and_then(|l| l.get("lights")).and_then(Value::as_array) {
            for (k, pair) in l.iter().enumerate().take(set.size * set.size) {
                let (cx, cy) = t.cell(k % set.size, k / set.size, set.size);
                lights[(s.y * set.size + cy) * tx + s.x * set.size + cx] = pair.clone();
            }
        }
    }
    blend_seams(&mut placed, w, h, n);
    // The area's grids.
    let (nx, ny) = (tx * TILE_SAMPLES + 1, ty * TILE_SAMPLES + 1);
    let mut heights = vec![roof; nx * ny];
    let mut paint = vec![0u8; nx * ny];
    let mut blend = vec![0u8; nx * ny * 2];
    for (s, p) in layout.slots.iter().zip(&placed) {
        let (ox, oy) = (s.x * (n - 1), s.y * (n - 1));
        for j in 0..n {
            for i in 0..n {
                let (k, a) = (j * n + i, (oy + j) * nx + ox + i);
                heights[a] = p.ground.heights[k];
                paint[a] = p.ground.paint[k];
                if let Some(bl) = &p.ground.blend {
                    blend[a * 2..a * 2 + 2].copy_from_slice(&bl[k]);
                }
            }
        }
    }
    let b64 = base64::engine::general_purpose::STANDARD;
    let height_bytes: Vec<u8> = heights.iter().flat_map(|v| v.to_le_bytes()).collect();
    let [mut objects, mut things, ambience] = carried;
    for (k, o) in objects.iter_mut().enumerate() {
        o["id"] = json!(k + 1);
    }
    for (o, what) in [(layout.entrance, "in"), (layout.exit, "out")] {
        let (x, y) = opening_point(&set, layout, o.x, o.y, o.side.dir());
        things.push(json!({ "kind": "waypoint", "blueprint": "", "x": x, "y": y, "bearing": 0, "tag": format!("WP_{name}_{what}") }));
    }
    for (k, o) in things.iter_mut().enumerate() {
        o["id"] = json!(k + 1);
    }
    Ok(json!({
        "name": name, "tiles": tx, "tilesY": ty,
        "heights": b64.encode(height_bytes), "materials": b64.encode(&paint),
        "blend": blend.as_chunks::<2>().0.iter().any(|p| p[1] > 0).then(|| b64.encode(&blend)),
        "chasm": null, "palette": palette,
        "atmosphere": { "preset": "custom", "time": "night", "fogClip": 45,
            "sun": { "ambient": "#120c08", "diffuse": "#2a1e14", "fog": "#000000", "fogAmount": 8, "shadows": false },
            "moon": { "ambient": "#120c08", "diffuse": "#2a1e14", "fog": "#000000", "fogAmount": 8, "shadows": false } },
        "water": [], "shadow": 0.7, "lights": lights, "entrances": [], "nextObjectId": objects.len() + 1, "objects": objects,
        "ambience": ambience, "kind": set.kind, "roof": roof, "rock": roof, "clearance": set.clearance.unwrap_or(0.0),
        "nextThingId": things.len() + 1, "things": things,
        "entranceNextId": 1, "originals": { "removed": [], "moved": {}, "edited": {} }, "underlay": null, "band": null,
        "curves": [], "nextCurveId": 1, "layers": [],
        "geomorphs": { "layout": layout, "edited": [] },
    }))
}

/// Where the entrance or exit's passage leaves slot (x, y) by side `d`: 3 m in from the edge, at its first open socket.
fn opening_point(set: &Set, layout: &Layout, x: usize, y: usize, d: Dir) -> (f64, f64) {
    let slot = &layout.slots[y * layout.settings.slots[0] + x];
    let sockets =
        set.get(&slot.id).map_or_else(Default::default, |g| g.effective().under(Transform { turn: slot.turn, mirror: slot.mirror }));
    let k = sockets.side(d).iter().position(Option::is_some).unwrap_or(0);
    let side = set.size as f64 * 10.0;
    let along = k as f64 * 10.0 + 5.0;
    let (lx, ly) = match d {
        Dir::N => (along, side - 3.0),
        Dir::S => (along, 3.0),
        Dir::E => (side - 3.0, along),
        Dir::W => (3.0, along),
    };
    (x as f64 * side + lx, y as f64 * side + ly)
}

/// Makes each seam's shared row the mean of its two sides and eases half a tile each side towards it; rock stays rock.
fn blend_seams(placed: &mut [Placed], w: usize, h: usize, n: usize) {
    // (a slot, its neighbour, the side between)
    let mut seams = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if x + 1 < w {
                seams.push((y * w + x, y * w + x + 1, Dir::E));
            }
            if y + 1 < h {
                seams.push((y * w + x, (y + 1) * w + x, Dir::N));
            }
        }
    }
    let last = n - 1;
    // Sample t along the seam, d in from it, of a slot on side `d` of the seam.
    let at = |side: Dir, t: usize, d: usize| match side {
        Dir::E => t * n + last - d,
        Dir::W => t * n + d,
        Dir::N => (last - d) * n + t,
        Dir::S => d * n + t,
    };
    for (a, b, side) in seams {
        for t in 0..n {
            let (ka, kb) = (at(side, t, 0), at(side.opposite(), t, 0));
            if placed[a].rock[ka] || placed[b].rock[kb] {
                continue;
            }
            let mean = (placed[a].ground.heights[ka] + placed[b].ground.heights[kb]) / 2.0;
            for (slot, s) in [(a, side), (b, side.opposite())] {
                let delta = mean - placed[slot].ground.heights[at(s, t, 0)];
                if delta == 0.0 {
                    continue;
                }
                for d in 0..=EASE {
                    let k = at(s, t, d);
                    if !placed[slot].rock[k] {
                        placed[slot].ground.heights[k] += delta * (1.0 - d as f32 / (EASE + 1) as f32);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::plan::{DeadEnds, Loops, Settings, generate};
    use super::super::starter;
    use super::*;

    #[test]
    fn a_seam_between_two_flat_floors_changes_nothing_and_a_step_is_eased() {
        let flat = |hgt: f32| {
            let n = 2 * TILE_SAMPLES + 1;
            Placed { ground: Block::flat(n, n, hgt), rock: vec![false; n * n] }
        };
        let n = 2 * TILE_SAMPLES + 1;
        let mut two = vec![flat(1.0), flat(1.0)];
        blend_seams(&mut two, 2, 1, n);
        assert!(two.iter().all(|p| p.ground.heights.iter().all(|&v| v == 1.0)));
        let mut two = vec![flat(0.0), flat(1.0)];
        blend_seams(&mut two, 2, 1, n);
        // The shared column is the mean on both sides; past half a tile nothing moved.
        assert_eq!(two[0].ground.heights[n - 1], 0.5);
        assert_eq!(two[1].ground.heights[0], 0.5);
        assert_eq!(two[0].ground.heights[n - 1 - EASE - 1], 0.0);
        assert_eq!(two[1].ground.heights[EASE + 1], 1.0);
    }

    #[test]
    fn a_stamped_layout_has_identical_rows_where_slots_meet() {
        let root = std::env::temp_dir().join(format!("ls-geo-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        starter::write(&super::super::dir(&root)).unwrap();
        let set = load(&root, starter::NAME).unwrap();
        let s = Settings {
            slots: [3, 3],
            entrance: None,
            exit: None,
            loops: Loops::Few,
            dead_ends: DeadEnds::Keep,
            seed: 5,
            levels: [0, 0],
            locked: vec![],
            fill_seed: None,
        };
        let l = generate(starter::NAME, &set, &s).unwrap();
        let a = area(&root, &l, "geotest").unwrap();
        assert_eq!(a["tiles"], 12);
        assert_eq!(a["lights"].as_array().unwrap().len(), 144);
        assert_eq!(a["things"][0]["tag"], "WP_geotest_in");
        let _ = std::fs::remove_dir_all(&root);
    }
}
