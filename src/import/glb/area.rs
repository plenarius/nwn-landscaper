// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's area file of an imported model (the format File > Download area saves and `editor_area` reads): its heights and
//! paint, the plain settings a new area gets ([`crate::config::area_template`]), a day's light, and the band past its edge grown
//! from the ground near the edge ([`band_json`]), as the editor's `refill_band` grows it.

use anyhow::{Result, ensure};
use base64::Engine;
use serde_json::{Value, json};

use super::{Groups, TopSurface, paint};

/// Samples a band has past each side: 5 tiles, as the editor's (`band.js` BAND).
const BAND: usize = 80;
/// How far a grown band's paint wanders along the edge as it is mirrored, per sample out (`band.js` WARP).
const WARP: f32 = 0.6;
/// Samples a grown band's wandering varies over (`band.js` CELL).
const CELL: f32 = 12.0;
/// Samples over which a grown band's mirrored slope levels off (`band.js` FALL).
const FALL: f32 = 24.0;
/// Passes of the band's softening across its rings (`band.js` SOFTEN).
const SOFTEN: usize = 24;
/// How wide the paint's edges between groups are blended (m, sigma of a Gaussian over each texture's samples): a group's edge
/// in a model is where its light or its grass changes over metres, not a line, and painted hard it was a shape dropped on top.
const SOFT_SIGMA: f32 = 1.5;
/// A second texture with less than this share of a sample is left out.
const SOFT_LEAST: f32 = 0.03;

/// The editor's area file for an import: `top`'s ground heights, painted by `groups` with `textures[id]` for each group.
pub fn area_json(name: &str, top: &TopSurface, groups: &Groups, textures: &[String], tiles: usize) -> Result<Value> {
    let n = top.nx;
    ensure!(n == tiles * super::PER_TILE + 1 && top.ny == n, "the top surface is {}x{}, not an area of {tiles} tiles", top.nx, top.ny);
    let (palette, materials) = paint(groups, textures);
    let (materials, blend) = soft_paint(&materials, palette.len(), n, top.ny);
    let b64 = base64::engine::general_purpose::STANDARD;
    let heights: Vec<u8> = top.height.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut settings = crate::config::area_template();
    if let Some(o) = settings.as_object_mut() {
        o.remove("_note");
        o.insert("tag".into(), json!(name));
    }
    let band = band_json(top, &materials);
    Ok(json!({
        "name": name,
        "tiles": tiles,
        "tilesY": tiles,
        "heights": b64.encode(heights),
        "materials": b64.encode(&materials),
        "blend": blend.map(|b| b64.encode(b)),
        "chasm": null,
        "palette": palette,
        "atmosphere": {
            "preset": "day", "time": "day", "fogClip": 200,
            "sun": { "ambient": "#6f7468", "diffuse": "#fff0d4", "fog": "#c8d6e2", "fogAmount": 10, "shadows": true },
            "moon": { "ambient": "#101020", "diffuse": "#404870", "fog": "#101828", "fogAmount": 8, "shadows": false },
            "skyRow": 1,
            "grass": { "on": true, "density": 5, "height": 0.9, "texture": "grass" }
        },
        "water": [],
        "shadow": 0.6,
        "lights": vec![[0, 0]; tiles * tiles],
        "entrances": [],
        "objects": [],
        "nextObjectId": 1,
        "ambience": [],
        "kind": "surface",
        "roof": null,
        "clearance": null,
        "module": name,
        "things": [],
        "nextThingId": 1,
        "entranceNextId": 1,
        "settings": settings,
        "originals": { "removed": [], "moved": {}, "edited": {} },
        "created": format!("{:016x}", fastrand::u64(..)),
        "underlay": null,
        "band": band,
        "curves": [],
        "nextCurveId": 1,
        "layers": []
    }))
}

/// `materials` (indices into a palette of `palette` textures, `nx` samples a row) with their edges blended: each texture's
/// samples smoothed by a Gaussian of [`SOFT_SIGMA`], each sample painted with the heaviest and given the second as the editor's
/// blend layer (`blend.js`: per sample the second's index, then its share of the two out of 255, at most 127 as the paint is
/// the heavier). The layer's bytes, or None when nothing blends.
fn soft_paint(materials: &[u8], palette: usize, nx: usize, ny: usize) -> (Vec<u8>, Option<Vec<u8>>) {
    if palette < 2 || materials.len() != nx * ny {
        return (materials.to_vec(), None);
    }
    let s = SOFT_SIGMA / super::SPACING;
    let r = (3.0 * s).ceil() as isize + 1;
    let taps: Vec<f32> = (-r..=r).map(|d| (-((d * d) as f32) / (2.0 * s * s)).exp()).collect();
    let sum: f32 = taps.iter().sum();
    let taps: Vec<f32> = taps.iter().map(|t| t / sum).collect();
    // (past the edge, the nearest sample's)
    let blur = |v: &[f32]| -> Vec<f32> {
        let mut rows = vec![0.0f32; v.len()];
        for j in 0..ny {
            for i in 0..nx {
                let mut acc = 0.0;
                for (t, d) in taps.iter().zip(-r..=r) {
                    let a = (i as isize + d).clamp(0, nx as isize - 1) as usize;
                    acc += t * v[j * nx + a];
                }
                rows[j * nx + i] = acc;
            }
        }
        let mut out = vec![0.0f32; v.len()];
        for j in 0..ny {
            for i in 0..nx {
                let mut acc = 0.0;
                for (t, d) in taps.iter().zip(-r..=r) {
                    let b = (j as isize + d).clamp(0, ny as isize - 1) as usize;
                    acc += t * rows[b * nx + i];
                }
                out[j * nx + i] = acc;
            }
        }
        out
    };
    let weights: Vec<Vec<f32>> = (0..palette)
        .map(|p| {
            let p = p as u8;
            if materials.contains(&p) {
                blur(&materials.iter().map(|&m| f32::from(u8::from(m == p))).collect::<Vec<_>>())
            } else {
                Vec::new()
            }
        })
        .collect();
    let mut out = materials.to_vec();
    let mut layer = vec![0u8; 2 * materials.len()];
    let mut any = false;
    for k in 0..materials.len() {
        let (mut first, mut second) = ((0usize, -1.0f32), (0usize, -1.0f32));
        for (p, w) in weights.iter().enumerate().filter(|(_, w)| !w.is_empty()) {
            let w = w[k];
            if w > first.1 {
                second = first;
                first = (p, w);
            } else if w > second.1 {
                second = (p, w);
            }
        }
        out[k] = first.0 as u8;
        let share = second.1.max(0.0) / (first.1 + second.1.max(0.0)).max(f32::EPSILON);
        if share >= SOFT_LEAST {
            layer[2 * k] = second.0 as u8;
            layer[2 * k + 1] = (255.0 * share).round().clamp(1.0, 127.0) as u8;
            any = true;
        }
    }
    (out, any.then_some(layer))
}

/// A number from 0 to 1 for whole (x, y) and stream `s` (`band.js` hash).
fn hash(x: i32, y: i32, s: i32) -> f32 {
    let mut h = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263)).wrapping_add(s.wrapping_mul(1_442_695_041));
    h = (h ^ ((h as u32) >> 13) as i32).wrapping_mul(1_274_126_177);
    ((h ^ ((h as u32) >> 16) as i32) as u32) as f32 / 4_294_967_296.0
}

/// Smooth value noise from -1 to 1 at (x, y), stream `s` (`band.js` wander).
fn wander(x: f32, y: f32, s: i32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (u, v) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (xi, yi) = (x0 as i32, y0 as i32);
    let a = hash(xi, yi, s) + (hash(xi + 1, yi, s) - hash(xi, yi, s)) * u;
    let b = hash(xi, yi + 1, s) + (hash(xi + 1, yi + 1, s) - hash(xi, yi + 1, s)) * u;
    (a + (b - a) * v) * 2.0 - 1.0
}

/// The band past the area's edge, grown from the ground near it as the editor's `Band.grown` grows it (`refill_band`): each
/// band sample takes the paint the area has as far in as it is out, mirrored and wandering along the edge, and its height goes
/// on with the slope at the edge, levelling off farther out, then softened across its rings. A diorama's cut-off side, carried
/// straight out as a new area's first fill carries its edge, made stripes 50 m long; this doesn't. Saved as a shaped band (heights
/// to the centimetre about a base, `band.js` toJSON), so the editor opens it as it is and an export builds it.
pub fn band_json(top: &TopSurface, materials: &[u8]) -> Value {
    let (ax, ay) = (top.nx as isize, top.ny as isize);
    let n = BAND as isize;
    let (nx, ny) = (ax + 2 * n, ay + 2 * n);
    let mut h = vec![0.0f32; (nx * ny) as usize];
    let mut m = vec![0u8; (nx * ny) as usize];
    let clamp = |v: isize, hi: isize| v.clamp(0, hi - 1);
    for j in 0..ny {
        for i in 0..nx {
            let k = (j * nx + i) as usize;
            let (ai, aj) = (i - n, j - n);
            let (ei, ej) = (clamp(ai, ax), clamp(aj, ay));
            let e = (ej * ax + ei) as usize;
            let (dx, dy) = (ai - ei, aj - ej);
            let t = dx.abs().max(dy.abs());
            if t == 0 {
                h[k] = top.height[e];
                m[k] = materials[e];
                continue;
            }
            let w = t as f32 * WARP;
            let (ci, cj) = (i as f32 / CELL, j as f32 / CELL);
            let mi = clamp((ei as f32 - dx as f32 + wander(ci, cj, 1) * w).round() as isize, ax);
            let mj = clamp((ej as f32 - dy as f32 + wander(ci, cj, 2) * w).round() as isize, ay);
            m[k] = materials[(mj * ax + mi) as usize];
            let he = top.height[e];
            let hm = top.height[(clamp(ej - dy, ay) * ax + clamp(ei - dx, ax)) as usize];
            h[k] = he + (he - hm) * (-(t as f32) / FALL).exp();
        }
    }
    soften(&mut h, nx as usize, ny as usize, BAND);
    // The band's own samples (not the area's in its middle), heights in centimetres about a whole-metre base.
    let own: Vec<usize> = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .filter(|&(i, j)| i < n || j < n || i >= n + ax || j >= n + ay)
        .map(|(i, j)| (j * nx + i) as usize)
        .collect();
    let (low, high) = own.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &k| (a.min(h[k]), b.max(h[k])));
    let base = f64::from((low + high) / 2.0).round();
    let b64 = base64::engine::general_purpose::STANDARD;
    if (f64::from(high) - base).max(base - f64::from(low)) >= 320.0 {
        return Value::Null;
    }
    let cm: Vec<u8> = own.iter().flat_map(|&k| (((f64::from(h[k]) - base) * 100.0).round() as i16).to_le_bytes()).collect();
    let own_m: Vec<u8> = own.iter().map(|&k| m[k]).collect();
    json!({ "n": BAND, "base": base, "cm": b64.encode(cm), "own": b64.encode(own_m) })
}

/// The band's heights softened ring by ring out from the area, the area's own samples held: each pass mixes every band sample
/// with its four neighbours, so the edge's bumps spread into slopes rather than running out as ridges.
fn soften(h: &mut [f32], nx: usize, ny: usize, n: usize) {
    let inside = |i: usize, j: usize| i >= n && j >= n && i < nx - n && j < ny - n;
    for _ in 0..SOFTEN {
        let src = h.to_vec();
        for j in 0..ny {
            for i in 0..nx {
                if inside(i, j) {
                    continue;
                }
                let (mut s, mut c) = (src[j * nx + i], 1.0);
                for (a, b) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                    if a < nx && b < ny {
                        s += src[b * nx + a];
                        c += 1.0;
                    }
                }
                h[j * nx + i] = s / c;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_groups_meet_over_metres_not_along_a_line() {
        // (texture 0 west of x = 20 m, texture 1 east of it)
        let (nx, ny) = (65, 9);
        let m: Vec<u8> = (0..nx * ny).map(|k| u8::from((k % nx) as f32 * super::super::SPACING >= 20.0)).collect();
        let (paint, layer) = soft_paint(&m, 2, nx, ny);
        let layer = layer.expect("a blend layer");
        let share = |i: usize| {
            let k = 4 * nx + i;
            let w = f32::from(layer[2 * k + 1]) / 255.0;
            if paint[k] == 1 { 1.0 - w } else { w }
        };
        // (texture 1's share rises from none to all across the edge, steadily, over about 4 m)
        let shares: Vec<f32> = (0..nx).map(share).collect();
        assert!(shares.windows(2).all(|w| w[1] >= w[0] - 1e-3), "{shares:?}");
        assert_eq!(shares[16], 0.0);
        assert!((shares[32] - 0.5).abs() < 0.12, "{}", shares[32]);
        assert_eq!(shares[48], 1.0);
        let wide = shares.iter().filter(|&&v| v > 0.05 && v < 0.95).count() as f32 * super::super::SPACING;
        assert!((2.5..6.0).contains(&wide), "{wide} m");
        // (the paint is the heavier: the layer's weight is at most 127)
        assert!(layer.chunks(2).all(|c| c[1] <= 127));
    }

    #[test]
    fn a_band_grown_from_a_slope_goes_on_falling_and_levels_off() {
        // An area rising to the east: past its west edge the band goes on down, gently.
        let n = 17;
        let height: Vec<f32> = (0..n * n).map(|k| 10.0 + (k % n) as f32 * 0.5).collect();
        let top = TopSurface { nx: n, ny: n, height, raw: vec![], colour: vec![], hit: vec![] };
        let b = band_json(&top, &vec![0; n * n]);
        let base = b["base"].as_f64().unwrap();
        let cm = base64::engine::general_purpose::STANDARD.decode(b["cm"].as_str().unwrap()).unwrap();
        let own = (n + 2 * BAND).pow(2) - n * n;
        assert_eq!(cm.len(), own * 2);
        // The first own sample is the band's south-west corner, 50 m out: below the area's edge.
        let corner = base + f64::from(i16::from_le_bytes([cm[0], cm[1]])) / 100.0;
        assert!(corner < 10.0 && corner > 0.0, "{corner}");
    }
}
