// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Pictures of an imported model (docs/DESIGN-glb-import.md, "References"): its top seen from straight above, which the editor
//! lays over the area as a map, its heights in grey for the import dialog's preview, and looks at it from low down, drawn from the
//! top surface and its colours (trees and roofs left on), so the engine needs no renderer of its own.

use anyhow::Result;
use glam::{Mat4, Vec3, Vec4Swizzles};

use super::{SPACING, TopSurface};

/// A PNG of `w` by `h` RGB pixels, `rgb` the top row first.
pub fn png(w: usize, h: usize, rgb: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w as u32, h as u32);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(rgb)?;
    }
    Ok(out)
}

/// The top surface's colours from straight above, north up, `scale` pixels a sample (mixed between samples).
pub fn top_png(top: &TopSurface, scale: usize) -> Result<Vec<u8>> {
    let (n, m) = (top.nx, top.ny);
    let (w, h) = ((n - 1) * scale + 1, (m - 1) * scale + 1);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for py in 0..h {
        // (rows from the north, as a picture is read)
        let y = (h - 1 - py) as f32 / scale as f32;
        for px in 0..w {
            let x = px as f32 / scale as f32;
            let (i0, j0) = ((x.floor() as usize).min(n - 1), (y.floor() as usize).min(m - 1));
            let (i1, j1) = ((i0 + 1).min(n - 1), (j0 + 1).min(m - 1));
            let (fx, fy) = (x - i0 as f32, y - j0 as f32);
            let c = |i: usize, j: usize, k: usize| f32::from(top.colour[j * n + i][k]);
            for k in 0..3 {
                let v = (c(i0, j0, k) * (1.0 - fx) + c(i1, j0, k) * fx) * (1.0 - fy) + (c(i0, j1, k) * (1.0 - fx) + c(i1, j1, k) * fx) * fy;
                rgb.push((v + 0.5) as u8);
            }
        }
    }
    png(w, h, &rgb)
}

/// The ground's heights in grey, low dark and high light, north up, a pixel a sample.
pub fn height_png(top: &TopSurface) -> Result<Vec<u8>> {
    let (n, m) = (top.nx, top.ny);
    let (lo, hi) = top.height.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &h| (a.min(h), b.max(h)));
    let span = (hi - lo).max(1e-3);
    let mut rgb = Vec::with_capacity(n * m * 3);
    for j in (0..m).rev() {
        for i in 0..n {
            let v = ((top.height[j * n + i] - lo) / span * 255.0 + 0.5) as u8;
            rgb.extend([v, v, v]);
        }
    }
    png(n, m, &rgb)
}

/// Pixels across and down a look.
const LOOK: (usize, usize) = (960, 540);

/// A look at the model from low down, from the compass bearing `from_deg` (0 north, 90 east), drawn from the top surface (trees
/// and roofs on) with its colours, lit from the side.
pub fn look_png(top: &TopSurface, from_deg: f32) -> Result<Vec<u8>> {
    let (n, m) = (top.nx, top.ny);
    let (w, h) = LOOK;
    let side = (n - 1) as f32 * SPACING;
    let heights = if top.raw.len() == n * m { &top.raw } else { &top.height };
    let (lo, hi) = heights.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
    let centre = Vec3::new(side / 2.0, (m - 1) as f32 * SPACING / 2.0, lo + (hi - lo) * 0.3);
    let bearing = from_deg.to_radians();
    let dir = Vec3::new(bearing.sin(), bearing.cos(), 0.0);
    let pitch = 24f32.to_radians();
    let dist = side * 0.95;
    let eye = centre + dir * dist * pitch.cos() + Vec3::Z * dist * pitch.sin();
    let view = Mat4::look_at_rh(eye, centre, Vec3::Z);
    let proj = Mat4::perspective_rh(45f32.to_radians(), w as f32 / h as f32, 1.0, dist * 4.0);
    let vp = proj * view;
    let sun = Vec3::new((bearing + 1.2).sin(), (bearing + 1.2).cos(), 1.1).normalize();

    let mut depth = vec![f32::INFINITY; w * h];
    let mut rgb = vec![0u8; w * h * 3];
    // A pale sky behind.
    for py in 0..h {
        let t = py as f32 / h as f32;
        let sky = [170.0 + 50.0 * t, 195.0 + 35.0 * t, 225.0 + 20.0 * t];
        for px in 0..w {
            rgb[(py * w + px) * 3..][..3].copy_from_slice(&sky.map(|v| v as u8));
        }
    }
    let point = |i: usize, j: usize| Vec3::new(i as f32 * SPACING, j as f32 * SPACING, heights[j * n + i]);
    let screen = |p: Vec3| {
        let c = vp * p.extend(1.0);
        let d = c.xyz() / c.w;
        (Vec3::new((d.x + 1.0) * 0.5 * w as f32, (1.0 - d.y) * 0.5 * h as f32, d.z), c.w)
    };
    let projected: Vec<(Vec3, f32)> = (0..n * m).map(|k| screen(point(k % n, k / n))).collect();
    for j in 0..m - 1 {
        for i in 0..n - 1 {
            let ks = [j * n + i, j * n + i + 1, (j + 1) * n + i + 1, (j + 1) * n + i];
            for tri in [[ks[0], ks[1], ks[2]], [ks[0], ks[2], ks[3]]] {
                if tri.iter().any(|&k| projected[k].1 <= 0.0) {
                    continue;
                }
                let p = tri.map(|k| point(k % n, k / n));
                let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
                let light = 0.45 + 0.65 * normal.dot(sun).max(0.0);
                let col = tri.iter().fold([0.0f32; 3], |s, &k| {
                    let c = top.colour[k];
                    [s[0] + f32::from(c[0]) / 3.0, s[1] + f32::from(c[1]) / 3.0, s[2] + f32::from(c[2]) / 3.0]
                });
                let col = col.map(|v| (v * light).clamp(0.0, 255.0) as u8);
                fill(&mut rgb, &mut depth, w, h, tri.map(|k| projected[k].0), col);
            }
        }
    }
    png(w, h, &rgb)
}

/// One triangle into the picture, nearest wins.
fn fill(rgb: &mut [u8], depth: &mut [f32], w: usize, h: usize, p: [Vec3; 3], col: [u8; 3]) {
    let (x0, x1) = (p.iter().map(|v| v.x).fold(f32::INFINITY, f32::min), p.iter().map(|v| v.x).fold(f32::NEG_INFINITY, f32::max));
    let (y0, y1) = (p.iter().map(|v| v.y).fold(f32::INFINITY, f32::min), p.iter().map(|v| v.y).fold(f32::NEG_INFINITY, f32::max));
    if x1 < 0.0 || y1 < 0.0 || x0 >= w as f32 || y0 >= h as f32 {
        return;
    }
    let den = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
    if den.abs() < 1e-12 {
        return;
    }
    for py in (y0.max(0.0).floor() as usize)..=(y1.min(h as f32 - 1.0).ceil() as usize).min(h - 1) {
        for px in (x0.max(0.0).floor() as usize)..=(x1.min(w as f32 - 1.0).ceil() as usize).min(w - 1) {
            let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
            let l1 = ((x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (y - p[0].y)) / den;
            let l2 = ((p[1].x - p[0].x) * (y - p[0].y) - (x - p[0].x) * (p[1].y - p[0].y)) / den;
            let l0 = 1.0 - l1 - l2;
            if l0 < -1e-4 || l1 < -1e-4 || l2 < -1e-4 {
                continue;
            }
            let z = l0 * p[0].z + l1 * p[1].z + l2 * p[2].z;
            let k = py * w + px;
            if z < depth[k] {
                depth[k] = z;
                rgb[k * 3..][..3].copy_from_slice(&col);
            }
        }
    }
}
