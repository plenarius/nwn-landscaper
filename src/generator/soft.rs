// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Soft paint: where a baked tile's textures meet, drawn from the paint smoothed, not along its 0.625 m grid
//! (docs: the soft paint design, plenarius/nwn-landscaper#88). The editor (nwn-landscaper-web) draws the same edges and must
//! follow this file to the letter: every constant and step its view needs is here.
//!
//! 0. **At a face's foot.** A sample at a corner of both steep and walkable cells, the steep ones rising from it and the
//!    walkable ones gentle ([`FOOT_GENTLE_NZ`]), takes the walkable ground's paint beside it, and inside a brush's fade its
//!    weights there too ([`foot_paint`]; `LS_OLD_FOOT_PAINT=1` skips it), so a face's texture stops at its foot.
//! 1. **Weights.** Each palette entry's samples (1 where it is painted, 0 elsewhere, the halo's beyond the area and the nearest
//!    sample's past that) are smoothed by a Gaussian of [`SIGMA`] metres: separable, taps `d` = -R..=R samples with
//!    R = ceil(3 [`SIGMA`] / spacing) + 1, each `exp(-d² / (2 s²))` with s = [`SIGMA`] / spacing, divided by their sum; first
//!    along rows, then columns, in f32.
//! 2. **Two strongest a sample.** Each sample keeps the entry weighing most (ties: the lower palette index), the second, and the
//!    second's share of the two, `round(255 w2 / (w1 + w2))` as a byte; a share of 0 keeps the first alone. This is [`Soft::top`],
//!    and what the editor uploads for its view. A sample with a blend layer (a second texture and its weight `w` > 0, soft
//!    paint's stage 2: weights from the brush) takes its own instead: `[paint, second, w]`, or `[second, paint, 255 - w]` when
//!    `w` > 128, `[t, t, 0]` when the two are one texture ([`layered`]). The smoothing still reads the paint alone.
//! 3. **A point's weights.** The four samples around it, bilinear: each adds its weight times (1 - share) to its first and its
//!    weight times share to its second. Entries weighing [`MIN_WEIGHT`] or less are dropped.
//! 4. **Edge style.** The softest of the entries left in the catalog (`edge`): soft when any is soft, else broken when any is
//!    broken, else crisp. A soft point's colour is its entries' colours weighed by their weights (no scores).
//! 5. **Scores.** Crisp: an entry's weight. Broken: its weight, plus [`NOISE`] × [`fbm`](x / [`NOISE_SCALE`], y / [`NOISE_SCALE`],
//!    seed), plus [`LUM`] × (luminance of its colour there − its picture's mean luminance) × [`toward`] its partner; seed:
//!    [`seed`] of its texture id; luminance: 0.3 R + 0.59 G + 0.11 B ([`luminance`]). The heaviest entry's partner is the
//!    second heaviest, everyone else's the heaviest. [`toward`] is the two mean luminances' difference over [`CONTRAST`], at
//!    most 1, positive for the darker of the two (on a tie, 0): the darker texture's light pixels reach into the lighter one
//!    (gravel's stones into snow) and the lighter one's dark pixels reach back. Two textures alike in brightness (two grasses)
//!    get little of it: picking by brightness there draws a pale or dark outline along the edge.
//! 6. **Colour.** Each entry's colour times `exp((score − best score) / tau)`, divided by their sum; tau [`TAU_CRISP`] or
//!    [`TAU_BROKEN`] (in weight: a few centimetres of ground at a usual edge).
//! 7. **A brush's fade.** A sample whose blend layer gives it two textures by weight (its share above 0, the two not one) is
//!    faded, and so is a sample of one texture (its share 0) beside a faded one; a point's fade `f` is its four samples',
//!    bilinear (1 faded, 0 not). Where `f` > 0 an entry's score before its light and dark ([`score`]) moves towards
//!    `1 + tau (ln w + FADE_NOISE n min(1, 4 w (1 - w)))` by `f` (`w` at least [`MIN_WEIGHT`]; `n`: step 5's [`fbm`], on a broken
//!    edge only), so that step 6 shows each texture by its weight there: the edge as wide as the brush faded it, moved by the
//!    noise and, on a broken edge, by the textures' own light and dark. Elsewhere steps 5 and 6 are as they were.
//!
//! The bake leaves out entries whose score can't come within [`CUTOFF`] tau of the best (it doesn't read their colour); their
//! share would be under e^-12.

use crate::heightmap::Heightmap;
use crate::paint::Edge;

/// The smoothing's Gaussian sigma (m).
pub const SIGMA: f32 = 0.6;
/// Score easing of a crisp edge.
pub const TAU_CRISP: f32 = 0.03;
/// Score easing of a broken edge.
pub const TAU_BROKEN: f32 = 0.04;
/// How far noise moves a broken edge's scores.
pub const NOISE: f32 = 0.16;
/// The noise's larger features are about this many metres across.
pub const NOISE_SCALE: f32 = 1.5;
/// How far a texture's own light and dark move a broken edge's scores.
pub const LUM: f32 = 0.6;
/// The difference in mean luminance at which [`LUM`] counts in full.
pub const CONTRAST: f32 = 0.25;
/// Entries of a point weighing this or less are dropped.
pub const MIN_WEIGHT: f32 = 0.02;
/// Entries scoring more than this many tau under the best are left out.
const CUTOFF: f32 = 12.0;
/// How far noise moves a faded point's weights (in log weight, before tau: e^±1 at most).
pub const FADE_NOISE: f32 = 1.0;

/// A point's entries: up to the four samples' two each.
pub(super) type Mix = ([(u8, f32); 8], usize);

/// The paint's smoothed weights, two a sample, over the area and its halo.
pub(super) struct Soft {
    spacing: f32,
    /// The grid's first sample (below 0 with a halo) and its size.
    i0: i64,
    j0: i64,
    w: usize,
    h: usize,
    /// Per sample, rows from the south: [first, second, the second's share (0 to 255)].
    top: Vec<[u8; 3]>,
    /// Per sample, whether a brush faded it (step 7); empty when none is.
    faded: Vec<bool>,
    /// Per sample, whether [`foot_paint`] gave it the ground's paint; empty when it gave none.
    feet: Vec<bool>,
}

impl Soft {
    /// The weights of `hm`'s paint.
    pub(super) fn new(hm: &Heightmap) -> Soft {
        let sp = hm.spacing;
        let r = (hm.reach() / sp).round() as i64;
        let (i0, j0) = (-r, -r);
        let (w, h) = ((hm.width as i64 + 2 * r) as usize, (hm.height as i64 + 2 * r) as usize);
        let at = |k: usize| (i0 + (k % w) as i64, j0 + (k / w) as i64);
        let mut mats: Vec<u8> = (0..w * h).map(|k| hm.material(at(k).0, at(k).1)).collect();
        let mut blend: Vec<[u8; 2]> =
            if hm.blend.is_empty() { Vec::new() } else { (0..w * h).map(|k| hm.blend(at(k).0, at(k).1)).collect() };
        let mut feet = Vec::new();
        if !old_foot_paint() {
            let (nx, ny) = (hm.width, hm.height);
            let area = |k: usize| ((k % nx) as i64, (k / nx) as i64);
            let area_mats: Vec<u8> = (0..nx * ny).map(|k| hm.material(area(k).0, area(k).1)).collect();
            let heights: Vec<f32> = (0..nx * ny).map(|k| hm.sample_height(area(k).0, area(k).1)).collect();
            let area_blend: Vec<[u8; 2]> =
                if blend.is_empty() { Vec::new() } else { (0..nx * ny).map(|k| hm.blend(area(k).0, area(k).1)).collect() };
            for (k, m, b) in foot_paint(&area_mats, &area_blend, &heights, nx, ny, sp) {
                let (i, j) = (area(k).0 - i0, area(k).1 - j0);
                let g = j as usize * w + i as usize;
                feet.resize(w * h, false);
                feet[g] = true;
                mats[g] = m;
                if let Some(o) = blend.get_mut(g) {
                    *o = b;
                }
            }
        }
        let mut top = top_two(&mats, w, h, sp);
        let mut faded = Vec::new();
        if !blend.is_empty() {
            faded = own_weights(&mut top, &mats, &blend, w, reach(sp));
        }
        Soft { spacing: sp, i0, j0, w, h, top, faded, feet }
    }

    /// Sample (i, j)'s [first, second, share], clamped to the grid.
    pub(super) fn sample(&self, i: i64, j: i64) -> [u8; 3] {
        let x = (i - self.i0).clamp(0, self.w as i64 - 1) as usize;
        let y = (j - self.j0).clamp(0, self.h as i64 - 1) as usize;
        self.top[y * self.w + x]
    }

    /// How faded (x, y) is (step 7): its four samples', bilinear.
    pub(super) fn fade(&self, x: f32, y: f32) -> f32 {
        if self.faded.is_empty() {
            return 0.0;
        }
        let fx = (x / self.spacing - self.i0 as f32).clamp(0.0, (self.w - 1) as f32);
        let fy = (y / self.spacing - self.j0 as f32).clamp(0.0, (self.h - 1) as f32);
        let (ix, iy) = ((fx.floor() as usize).min(self.w - 2), (fy.floor() as usize).min(self.h - 2));
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let f = |i: usize, j: usize| f32::from(u8::from(self.faded[j * self.w + i]));
        (1.0 - ty) * ((1.0 - tx) * f(ix, iy) + tx * f(ix + 1, iy)) + ty * ((1.0 - tx) * f(ix, iy + 1) + tx * f(ix + 1, iy + 1))
    }

    /// Whether [`foot_paint`] gave any foot the ground's paint.
    pub(super) fn has_feet(&self) -> bool {
        self.feet.iter().any(|&f| f)
    }

    /// How far area point (x, y) is from the nearest foot [`foot_paint`] gave the ground's paint, looking `samples` round it
    /// (infinite past them).
    pub(super) fn foot_distance(&self, x: f32, y: f32, samples: i64) -> f32 {
        let (fx, fy) = (x / self.spacing - self.i0 as f32, y / self.spacing - self.j0 as f32);
        let (ci, cj) = (fx.round() as i64, fy.round() as i64);
        let mut best = f32::INFINITY;
        for j in cj - samples..=cj + samples {
            for i in ci - samples..=ci + samples {
                if i < 0
                    || j < 0
                    || i >= self.w as i64
                    || j >= self.h as i64
                    || !self.feet.get(j as usize * self.w + i as usize).copied().unwrap_or(false)
                {
                    continue;
                }
                best = best.min(((i as f32 - fx).powi(2) + (j as f32 - fy).powi(2)).sqrt() * self.spacing);
            }
        }
        best
    }

    /// The feet [`foot_paint`] gave the ground's paint, in area metres (for LS_DUMP's feet.txt).
    pub(super) fn feet(&self) -> Vec<(f32, f32)> {
        (0..self.feet.len())
            .filter(|&k| self.feet[k])
            .map(|k| ((self.i0 + (k % self.w) as i64) as f32 * self.spacing, (self.j0 + (k / self.w) as i64) as f32 * self.spacing))
            .collect()
    }

    /// Whether one of the four samples round (x, y) is a face's foot that [`foot_paint`] gave the ground's paint: a steep face
    /// there is drawn from the paint itself, as outside a brush's fade, since the smoothed paint has the ground's at its foot.
    pub(super) fn near_foot(&self, x: f32, y: f32) -> bool {
        if self.feet.is_empty() {
            return false;
        }
        let fx = (x / self.spacing - self.i0 as f32).clamp(0.0, (self.w - 1) as f32);
        let fy = (y / self.spacing - self.j0 as f32).clamp(0.0, (self.h - 1) as f32);
        let (ix, iy) = ((fx.floor() as usize).min(self.w - 2), (fy.floor() as usize).min(self.h - 2));
        [(ix, iy), (ix + 1, iy), (ix, iy + 1), (ix + 1, iy + 1)].iter().any(|&(i, j)| self.feet[j * self.w + i])
    }

    /// Whether sample (i, j) is faded (step 7), clamped to the grid.
    pub(super) fn sample_faded(&self, i: i64, j: i64) -> bool {
        if self.faded.is_empty() {
            return false;
        }
        let x = (i - self.i0).clamp(0, self.w as i64 - 1) as usize;
        let y = (j - self.j0).clamp(0, self.h as i64 - 1) as usize;
        self.faded[y * self.w + x]
    }

    /// The entries at (x, y) weighing more than [`MIN_WEIGHT`], heaviest first.
    pub(super) fn mix(&self, x: f32, y: f32) -> Mix {
        let fx = (x / self.spacing - self.i0 as f32).clamp(0.0, (self.w - 1) as f32);
        let fy = (y / self.spacing - self.j0 as f32).clamp(0.0, (self.h - 1) as f32);
        let (ix, iy) = ((fx.floor() as usize).min(self.w - 2), (fy.floor() as usize).min(self.h - 2));
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let mut out = ([(0u8, 0f32); 8], 0usize);
        let mut add = |m: u8, v: f32| {
            if v <= 0.0 {
                return;
            }
            match out.0[..out.1].iter_mut().find(|e| e.0 == m) {
                Some(e) => e.1 += v,
                None => {
                    out.0[out.1] = (m, v);
                    out.1 += 1;
                }
            }
        };
        for (i, j, b) in
            [(ix, iy, (1.0 - tx) * (1.0 - ty)), (ix + 1, iy, tx * (1.0 - ty)), (ix, iy + 1, (1.0 - tx) * ty), (ix + 1, iy + 1, tx * ty)]
        {
            let [a, s, q] = self.top[j * self.w + i];
            let share = f32::from(q) / 255.0;
            add(a, b * (1.0 - share));
            add(s, b * share);
        }
        // (Dropped, then heaviest first; ties by palette index, so the order never depends on the samples' order.)
        let n = out.1;
        let mut kept = 0;
        for k in 0..n {
            if out.0[k].1 > MIN_WEIGHT {
                out.0[kept] = out.0[k];
                kept += 1;
            }
        }
        out.0[..kept].sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        out.1 = kept;
        out
    }
}

/// The samples with a blend layer take their own weights in place of the smoothing's. Which are faded (step 7), `w` a row:
/// empty when none is. The samples without a layer within `reach` (the smoothing's) of a faded one are faded too, in their own
/// paint alone: the smoothing reads a faded sample's paint (its heavier texture) as hard paint, and would spill it a few
/// samples past the brush's fade, where it shows by weight. Except within [`HARD_EDGE`] of a hard edge (two unfaded samples
/// of different textures side by side, a mix's patches inside its soft rim): those keep the smoothing and the edge style, or
/// the edge would show the grid's steps.
fn own_weights(top: &mut [[u8; 3]], mats: &[u8], blend: &[[u8; 2]], w: usize, reach: usize) -> Vec<bool> {
    let mut own = vec![false; top.len()];
    let mut layer = vec![false; top.len()];
    let mut any = false;
    for (k, ((t, &m), &b)) in top.iter_mut().zip(mats).zip(blend).enumerate() {
        if let Some(o) = layered(m, b) {
            *t = o;
            layer[k] = true;
            own[k] = o[2] > 0 && o[0] != o[1];
            any |= own[k];
        }
    }
    if !any {
        return Vec::new();
    }
    // (How far each sample is from a faded one, in samples along rows then columns, up to `reach`: a square about each.)
    let h = own.len() / w;
    let mut row = vec![false; own.len()];
    for y in 0..h {
        for x in 0..w {
            row[y * w + x] = (x.saturating_sub(reach)..=(x + reach).min(w - 1)).any(|i| own[y * w + i]);
        }
    }
    // (Each unfaded sample's one texture: its paint, or its pinned layer's.)
    let hard: Vec<Option<u8>> = (0..own.len()).map(|k| (!own[k]).then(|| if layer[k] { top[k][0] } else { mats[k] })).collect();
    let square = |k: usize, r: usize| {
        let (x, y) = (k % w, k / w);
        (y.saturating_sub(r)..=(y + r).min(h - 1)).flat_map(move |j| (x.saturating_sub(r)..=(x + r).min(w - 1)).map(move |i| j * w + i))
    };
    // (A hard edge: two such samples side by side, nothing faded between them.)
    let edge: Vec<bool> = (0..own.len()).map(|k| hard[k].is_some_and(|t| square(k, 1).any(|n| hard[n].is_some_and(|o| o != t)))).collect();
    let mut faded = vec![false; own.len()];
    for (k, f) in faded.iter_mut().enumerate() {
        let (x, y) = (k % w, k / w);
        if own[k] {
            *f = true;
        } else if (y.saturating_sub(reach)..=(y + reach).min(h - 1)).any(|j| row[j * w + x]) && !square(k, HARD_EDGE).any(|n| edge[n]) {
            *f = true;
            if !layer[k] {
                top[k] = [mats[k], mats[k], 0];
            }
        }
    }
    faded
}

/// Whether steep faces' paint is smoothed onto the ground at their foot as it was before 2026-12-04 (`LS_OLD_FOOT_PAINT=1`).
fn old_foot_paint() -> bool {
    std::env::var_os("LS_OLD_FOOT_PAINT").is_some_and(|v| v == "1")
}

/// The lesser up part of cell (i, j)'s two unit normals (heights `h`, `nx` a row, `spacing` apart), its triangles split as the
/// render grid splits its cells. In f64, as the editor reckons it.
fn cell_up(h: &[f32], nx: usize, spacing: f32, i: usize, j: usize) -> f64 {
    let z = |i: usize, j: usize| f64::from(h[j * nx + i]);
    let s = f64::from(spacing);
    let (h00, h10, h11, h01) = (z(i, j), z(i + 1, j), z(i + 1, j + 1), z(i, j + 1));
    let up = |a: f64, b: f64| s / (a * a + b * b + s * s).sqrt();
    up(h10 - h00, h11 - h10).min(up(h11 - h01, h01 - h00))
}

/// Whether cell (i, j) is too steep to walk: either triangle's up part under [`super::WALKABLE_NZ`].
fn steep_cell(h: &[f32], nx: usize, spacing: f32, i: usize, j: usize) -> bool {
    cell_up(h, nx, spacing, i, j) < f64::from(super::WALKABLE_NZ)
}

/// The up part every walkable cell at a foot has for [`foot_paint`] to repaint it: ground under about 40 degrees. On ground
/// near the walkable limit the render grid's walkable and steep faces interleave along the foot, and the ground's paint there
/// cut grass teeth into the face.
pub const FOOT_GENTLE_NZ: f32 = 0.766;

/// How far round a foot (samples, each way) [`foot_paint`] looks at the face: 1.25 m, the reach of the cut along it
/// (foot_cut.rs).
pub const FOOT_CLEAN: usize = 2;

/// The up part every steep cell within [`FOOT_CLEAN`] of a foot has for [`foot_paint`] to repaint it: steeper than 65 degrees.
/// A face whose lower part slopes up gently (a mound's flank: 50 to 65 degrees there) keeps the smoothed paint, as before: its
/// render faces interleave walkable and steep up the slope, and the ground's paint there cut grass teeth into it.
pub const FOOT_WALL_NZ: f32 = 0.42;

/// How far along a foot (samples) [`foot_paint`] eases its paint in from a foot that keeps the smoothed paint: 1.9 m, so the
/// face's skirt there fades into the repainted foot's clean edge instead of ending in a step.
pub const FOOT_TAPER: usize = 3;

/// The share of the ground's paint repainted foot (i, j) takes (`kind` as [`foot_paint`] marks the samples): its distance
/// along the foot (through feet, 8 ways, a diagonal step √2) to the nearest foot that keeps the smoothed paint, over
/// [`FOOT_TAPER`]; 1 at that or further.
fn foot_taper(kind: &[u8], nx: usize, ny: usize, i: usize, j: usize) -> f64 {
    let r = FOOT_TAPER as i64;
    let side = (2 * r + 1) as usize;
    let at = |dx: i64, dy: i64| {
        let (x, y) = (i as i64 + dx, j as i64 + dy);
        if x < 0 || y < 0 || x >= nx as i64 || y >= ny as i64 { 0 } else { kind[y as usize * nx + x as usize] }
    };
    let mut d = vec![f64::INFINITY; side * side];
    d[(r * side as i64 + r) as usize] = 0.0;
    let mut best = r as f64;
    // (a few rounds of relaxing the window's steps settle every path inside it)
    for _ in 0..side * 2 {
        for dy in -r..=r {
            for dx in -r..=r {
                let here = ((dy + r) as usize) * side + (dx + r) as usize;
                if at(dx, dy) == 0 || (dx, dy) == (0, 0) {
                    continue;
                }
                for (sx, sy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let (fx, fy) = (dx + sx, dy + sy);
                    if fx.abs() > r || fy.abs() > r || (at(fx, fy) == 0 && (fx, fy) != (0, 0)) {
                        continue;
                    }
                    let step = if sx != 0 && sy != 0 { std::f64::consts::SQRT_2 } else { 1.0 };
                    let from = d[((fy + r) as usize) * side + (fx + r) as usize];
                    // (through feet that are repainted only: a foot that keeps it ends the path)
                    if (fx, fy) != (0, 0) && at(fx, fy) != 2 {
                        continue;
                    }
                    d[here] = d[here].min(from + step);
                }
            }
        }
    }
    for dy in -r..=r {
        for dx in -r..=r {
            if at(dx, dy) == 1 {
                best = best.min(d[((dy + r) as usize) * side + (dx + r) as usize]);
            }
        }
    }
    best / r as f64
}

/// The paint and blend layer the ground's smoothing reads in place of steep ground's at its edge: `[(sample, paint, layer)]`
/// over the area's samples (`mats`, `blend` (empty: none), `heights`, `nx` by `ny`, rows from the south). A sample at a face's
/// foot (a corner of both steep and walkable cells, each steep cell rising from it, each walkable one gentler than
/// [`FOOT_GENTLE_NZ`]) takes the walkable ground's beside it (its eight neighbours that are corners of no steep cell): where
/// none of them has a brush's two textures, the paint most of them have (a tie to the lower palette index) and no layer; else
/// their textures' weights together (each 255 a sample: a layered one `255 - w` its paint's and `w` its second's), the heaviest
/// its paint and the next its layer at its share, so a fade runs on to the foot as the brush gave it beside it. The face keeps
/// its own (split.rs reads the paint itself), so the ground's edge lands at its foot. Smoothed as it was, a cliff's rock
/// reached 0.3 m onto the grass before its foot, lying flat: a kerb along every face in the game. Not at a face's top, where
/// the ground rolls over into it and grass read as a dark band.
pub(super) fn foot_paint(mats: &[u8], blend: &[[u8; 2]], heights: &[f32], nx: usize, ny: usize, spacing: f32) -> Vec<(usize, u8, [u8; 2])> {
    if nx < 2 || ny < 2 {
        return Vec::new();
    }
    let (mut steep, mut walk) = (vec![false; nx * ny], vec![false; nx * ny]);
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let on = if steep_cell(heights, nx, spacing, i, j) { &mut steep } else { &mut walk };
            for k in [j * nx + i, j * nx + i + 1, (j + 1) * nx + i, (j + 1) * nx + i + 1] {
                on[k] = true;
            }
        }
    }
    let layer = |k: usize| blend.get(k).copied().unwrap_or([0, 0]);
    // (a brush's two textures, as own_weights fades them: a second texture of some weight but not all)
    let two = |k: usize| matches!(layer(k), [b, 1..=254] if b != mats[k]);
    // (each sample: 0 no foot, 1 a foot that keeps the smoothed paint, 2 one repainted)
    let mut kind = vec![0u8; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let k = j * nx + i;
            if !(steep[k] && walk[k]) {
                continue;
            }
            // (a foot: each steep cell it is a corner of rises from it, its highest corner further above it than its lowest below)
            let h0 = f64::from(heights[k]);
            let rises = |cx: usize, cy: usize| {
                let c = [(cx, cy), (cx + 1, cy), (cx, cy + 1), (cx + 1, cy + 1)].map(|(x, y)| f64::from(heights[y * nx + x]));
                let (hi, lo) = (c.iter().copied().fold(f64::MIN, f64::max), c.iter().copied().fold(f64::MAX, f64::min));
                hi - h0 > h0 - lo
            };
            let foot = (j.saturating_sub(1)..=j.min(ny - 2))
                .flat_map(|cy| (i.saturating_sub(1)..=i.min(nx - 2)).map(move |cx| (cx, cy)))
                .filter(|&(cx, cy)| steep_cell(heights, nx, spacing, cx, cy))
                .all(|(cx, cy)| rises(cx, cy));
            // (and the ground before it gentle: each walkable cell it is a corner of)
            let gentle = (j.saturating_sub(1)..=j.min(ny - 2))
                .flat_map(|cy| (i.saturating_sub(1)..=i.min(nx - 2)).map(move |cx| (cx, cy)))
                .map(|(cx, cy)| cell_up(heights, nx, spacing, cx, cy))
                .filter(|&u| u >= f64::from(super::WALKABLE_NZ))
                .all(|u| u >= f64::from(FOOT_GENTLE_NZ));
            // (and a straight wall: each steep cell within FOOT_CLEAN samples of it steeper than FOOT_WALL_NZ)
            let wall = (j.saturating_sub(FOOT_CLEAN)..=(j + FOOT_CLEAN - 1).min(ny - 2))
                .flat_map(|cy| (i.saturating_sub(FOOT_CLEAN)..=(i + FOOT_CLEAN - 1).min(nx - 2)).map(move |cx| (cx, cy)))
                .map(|(cx, cy)| cell_up(heights, nx, spacing, cx, cy))
                .filter(|&u| u < f64::from(super::WALKABLE_NZ))
                .all(|u| u < f64::from(FOOT_WALL_NZ));
            if foot {
                kind[k] = if gentle && wall { 2 } else { 1 };
            }
        }
    }
    let mut out = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let k = j * nx + i;
            if kind[k] != 2 {
                continue;
            }
            let (mut weight, mut brushed) = ([0u32; 256], false);
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let (x, y) = (i as i64 + dx, j as i64 + dy);
                if x < 0 || y < 0 || x >= nx as i64 || y >= ny as i64 {
                    continue;
                }
                let n = y as usize * nx + x as usize;
                if steep[n] {
                    continue;
                }
                // (a layer pinned to its second at 255 weighs as that)
                let [b, w] = layer(n);
                weight[mats[n] as usize] += 255 - u32::from(w);
                weight[b as usize] += u32::from(w);
                brushed |= two(n);
            }
            // (the heaviest and the next, ties to the lower index)
            let first = (0..256).rev().max_by_key(|&m| weight[m]).filter(|&m| weight[m] > 0);
            let Some(first) = first else { continue };
            let second = (0..256).rev().filter(|&m| m != first).max_by_key(|&m| weight[m]).filter(|&m| weight[m] > 0);
            let got = match second.filter(|_| brushed) {
                // (the second's share of the two, rounded: at most 128, so the first stays the paint)
                Some(s) => {
                    let (a, b) = (weight[first], weight[s]);
                    let q = ((510 * b + a + b) / (2 * (a + b))) as u8;
                    (first as u8, if q == 0 { [0, 0] } else { [s as u8, q] })
                }
                // (near a foot that keeps the smoothed paint, the face's paint at FOOT_TAPER's share: its skirt fades out)
                None => match foot_taper(&kind, nx, ny, i, j) {
                    t if t < 1.0 && mats[k] != first as u8 => {
                        let w = (255.0 * (1.0 - t)).round() as u8;
                        (first as u8, if w == 0 { [0, 0] } else { [mats[k], w] })
                    }
                    _ => (first as u8, [0, 0]),
                },
            };
            // (unchanged where the foot already has the ground's paint and no brush's two textures of its own)
            if (got.0 == mats[k] && !two(k) && !brushed) || got == (mats[k], layer(k)) {
                continue;
            }
            out.push((k, got.0, got.1));
        }
    }
    out
}

/// How near (samples, a square) a hard edge's samples keep a sample beside a fade unfaded ([`own_weights`]).
const HARD_EDGE: usize = 1;

/// The smoothing's reach (samples) at sample spacing `spacing`.
fn reach(spacing: f32) -> usize {
    (3.0 * SIGMA / spacing).ceil() as usize + 1
}

/// An entry's score before its light and dark (steps 5 and 7): weight `w`, noise `n` (`fbm` there on a broken edge, else 0),
/// at a point faded `fade`, eased by `tau`.
pub(super) fn score(w: f32, n: f32, fade: f32, tau: f32) -> f32 {
    let hard = w + NOISE * n;
    if fade <= 0.0 {
        return hard;
    }
    // (The noise eases out towards the fade's ends, so a texture weighing little there isn't made to show, nor cut off, by it.)
    let soft = 1.0 + tau * (w.max(MIN_WEIGHT).ln() + FADE_NOISE * n * (4.0 * w * (1.0 - w)).min(1.0));
    hard + fade * (soft - hard)
}

/// A sample's own [first, second, share] from its paint and blend layer ([second, weight]); None without a second texture.
/// (Heaviest first, as the smoothing's; the editor writes the heavier in the paint, so it's mostly as stored.)
pub(super) fn layered(paint: u8, [second, w]: [u8; 2]) -> Option<[u8; 3]> {
    Some(match w {
        0 => return None,
        _ if second == paint => [paint, paint, 0],
        1..=128 => [paint, second, w],
        _ => [second, paint, 255 - w],
    })
}

/// What [`colour`] needs of each palette entry.
pub(super) struct Look {
    pub edge: Edge,
    /// [`seed`] of its id.
    pub seed: u32,
    /// Its picture's mean luminance.
    pub mean: f32,
    /// How far any of its pixels' luminance is from the mean (bounds the [`LUM`] term).
    pub range: f32,
}

/// The ground's colour where `mix` was read at (x, y), faded `fade` ([`Soft::fade`]): `sample(m)` is entry m's colour there (read
/// only when it can show).
pub(super) fn colour(mix: &Mix, fade: f32, x: f32, y: f32, looks: &[Look], sample: impl Fn(u8) -> [f32; 3]) -> [f32; 3] {
    let entries = &mix.0[..mix.1];
    match entries {
        [] => return [0.0; 3],
        [(m, _)] => return sample(*m),
        _ => {}
    }
    let edge = entries.iter().map(|(m, _)| looks[*m as usize].edge).max().unwrap_or(Edge::Crisp);
    if edge == Edge::Soft {
        let (mut out, mut total) = ([0.0; 3], 0.0);
        for &(m, w) in entries {
            let c = sample(m);
            total += w;
            for k in 0..3 {
                out[k] += c[k] * w;
            }
        }
        return out.map(|v| v / total);
    }
    let broken = edge == Edge::Broken;
    let tau = if broken { TAU_BROKEN } else { TAU_CRISP };
    let noise = |m: u8| if broken { fbm(x / NOISE_SCALE, y / NOISE_SCALE, looks[m as usize].seed) } else { 0.0 };
    let (first, second) = (entries[0].0, entries[1].0);
    let partner = |m: u8| if m == first { second } else { first };
    // (Heaviest first, so the best score is usually known before the rest are judged.)
    let mut read: [([f32; 3], f32); 8] = [([0.0; 3], 0.0); 8];
    let (mut n, mut best) = (0, f32::MIN);
    for &(m, w) in entries {
        let l = &looks[m as usize];
        let base = score(w, noise(m), fade, tau);
        if broken && base + LUM * l.range < best - CUTOFF * tau || !broken && base < best - CUTOFF * tau {
            continue;
        }
        let c = sample(m);
        let s = if broken { base + LUM * (luminance(c) - l.mean) * toward(looks, m, partner(m)) } else { base };
        best = best.max(s);
        read[n] = (c, s);
        n += 1;
    }
    let (mut out, mut total) = ([0.0; 3], 0.0);
    for (c, s) in &read[..n] {
        let e = ((s - best) / tau).exp();
        total += e;
        for k in 0..3 {
            out[k] += c[k] * e;
        }
    }
    out.map(|v| v / total)
}

/// How far entry `m`'s own light (positive) or dark (negative) pixels reach into `other`'s ground: towards the other's look, by
/// how different the two are in brightness (-1 to 1).
pub(super) fn toward(looks: &[Look], m: u8, other: u8) -> f32 {
    ((looks[other as usize].mean - looks[m as usize].mean) / CONTRAST).clamp(-1.0, 1.0)
}

/// Each sample's two heaviest entries of the smoothed paint `mats` (`w` x `h`, rows from the south) and the second's share.
fn top_two(mats: &[u8], w: usize, h: usize, spacing: f32) -> Vec<[u8; 3]> {
    let s = SIGMA / spacing;
    let r = (3.0 * s).ceil() as i64 + 1;
    let kernel: Vec<f32> = {
        let k: Vec<f32> = (-r..=r).map(|d| (-(d * d) as f32 / (2.0 * s * s)).exp()).collect();
        let t: f32 = k.iter().sum();
        k.into_iter().map(|v| v / t).collect()
    };
    let mut used = [false; 256];
    for &m in mats {
        used[m as usize] = true;
    }
    // (First and second, with their weights.)
    let mut best: Vec<(u8, f32, u8, f32)> = vec![(0, -1.0, 0, -1.0); w * h];
    let (mut row, mut field) = (vec![0f32; w * h], vec![0f32; w * h]);
    for p in (0..256).filter(|&p| used[p]) {
        let p = p as u8;
        for y in 0..h {
            for x in 0..w {
                let mut a = 0.0;
                for (k, kv) in kernel.iter().enumerate() {
                    let xx = (x as i64 + k as i64 - r).clamp(0, w as i64 - 1) as usize;
                    if mats[y * w + xx] == p {
                        a += kv;
                    }
                }
                row[y * w + x] = a;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let mut a = 0.0;
                for (k, kv) in kernel.iter().enumerate() {
                    let yy = (y as i64 + k as i64 - r).clamp(0, h as i64 - 1) as usize;
                    a += row[yy * w + x] * kv;
                }
                field[y * w + x] = a;
            }
        }
        for (b, &v) in best.iter_mut().zip(&field) {
            if v > b.1 {
                *b = (p, v, b.0, b.1);
            } else if v > b.3 {
                (b.2, b.3) = (p, v);
            }
        }
    }
    best.into_iter()
        .map(|(a, wa, b, wb)| {
            let q = if wb > 0.0 { (255.0 * wb / (wa + wb)).round() as u8 } else { 0 };
            if q == 0 { [a, a, 0] } else { [a, b, q] }
        })
        .collect()
}

/// Luminance of a colour (0..1).
pub fn luminance(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// A texture's noise seed: FNV-1a (32 bit) of its id's bytes, so its edge looks the same whatever its place in the palette.
pub fn seed(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// A lattice point's value in -1..1. (32-bit wrapping arithmetic: in JavaScript, `Math.imul` and `>>> 0`.)
fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ s.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0 * 2.0 - 1.0
}

/// Value noise: the lattice's values about (x, y), eased by smoothstep.
fn value(x: f32, y: f32, s: u32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (tx, ty) = (x - xi, y - yi);
    let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let (xi, yi) = (xi as i32, yi as i32);
    let a = hash(xi, yi, s) + (hash(xi + 1, yi, s) - hash(xi, yi, s)) * tx;
    let b = hash(xi, yi + 1, s) + (hash(xi + 1, yi + 1, s) - hash(xi, yi + 1, s)) * tx;
    a + (b - a) * ty
}

/// Noise in about -1..1: features about 1 unit across and a third of that.
pub fn fbm(x: f32, y: f32, s: u32) -> f32 {
    0.65 * value(x, y, s) + 0.35 * value(x * 3.1 + 17.0, y * 3.1 - 5.0, s.wrapping_add(101))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn soft(mats: Vec<u8>, w: usize, h: usize) -> Soft {
        Soft { spacing: 0.625, i0: 0, j0: 0, w, h, top: top_two(&mats, w, h, 0.625), faded: Vec::new(), feet: Vec::new() }
    }

    fn looks(edge: Edge) -> Vec<Look> {
        (0..4).map(|m| Look { edge, seed: m, mean: 0.5, range: 0.0 }).collect()
    }

    /// 14 by 10 samples: a 3 m step up between columns 5 and 6 (one further east from row 5), rock from the sample before the step
    /// to column 9, grass (0) beside it and on the top past column 9, a gravel (2) patch in front at rows 0 and 1; samples (11, 1)
    /// and (2, 9) brushed half rock. The editor's tests/softpaint.test.js builds the same and expects the same lists.
    fn stepped() -> (Vec<u8>, Vec<[u8; 2]>, Vec<f32>, usize, usize) {
        let (nx, ny) = (14usize, 10usize);
        let step = |j: usize| if j >= 5 { 7 } else { 6 };
        let heights =
            (0..nx * ny).map(|k| if k % nx >= step(k / nx) { 3.0 + 0.05 * (k / nx) as f32 } else { 0.02 * (k % nx) as f32 }).collect();
        let mats = (0..nx * ny)
            .map(|k| {
                let (i, j) = (k % nx, k / nx);
                if i + 1 >= step(j) && i <= 9 {
                    1
                } else if j <= 1 && i < 5 {
                    2
                } else {
                    0
                }
            })
            .collect();
        let blend = (0..nx * ny).map(|k| if k == nx + 11 || k == 9 * nx + 2 { [1, 128] } else { [0, 0] }).collect();
        (mats, blend, heights, nx, ny)
    }

    #[test]
    fn steep_grounds_paint_stops_at_its_foot_for_the_ground_beside_it() {
        let (mats, blend, heights, nx, ny) = stepped();
        // The step's foot takes the ground's paint in front (gravel where that is most), the brushed (2, 9) a few samples off
        // or not; the top keeps its rock; the plateau's own edge (column 9 to 10, walkable) is untouched.
        let out = foot_paint(&mats, &blend, &heights, nx, ny, 0.625);
        let n = [0, 0];
        assert_eq!(
            out,
            [(5, 2, n), (19, 2, n), (33, 0, n), (47, 0, n), (61, 0, n), (76, 0, n), (90, 0, n), (104, 0, n), (118, 0, n), (132, 0, n)]
        );
        // Smoothed, rock weighs under half on the walkable cell before the foot (it weighed 0.71 at the foot sample itself).
        let mut soft_mats = mats.clone();
        for (k, m, _) in out {
            soft_mats[k] = m;
        }
        let rock = |mats: &[u8], x: f32, y: f32| {
            let s =
                Soft { spacing: 0.625, i0: 0, j0: 0, w: nx, h: ny, top: top_two(mats, nx, ny, 0.625), faded: Vec::new(), feet: Vec::new() };
            let m = s.mix(x, y);
            m.0[..m.1].iter().find(|e| e.0 == 1).map_or(0.0, |e| e.1)
        };
        let foot = 5.0 * 0.625;
        assert!(rock(&mats, foot, 2.5 * 0.625) > 0.6, "before: rock at the foot");
        for d in [0.0, 0.1, 0.2, 0.3] {
            let w = rock(&soft_mats, foot - d, 2.5 * 0.625);
            assert!(w < 0.5, "rock weighs {w} at {d} m before the foot");
        }
    }

    #[test]
    fn a_cliffs_rock_doesnt_lie_on_the_ground_before_its_foot() {
        if old_foot_paint() {
            return; // (the switch keeps the old smoothing)
        }
        let (mats, blend, heights, nx, ny) = stepped();
        let hm = Heightmap {
            spacing: 0.625,
            width: nx,
            height: ny,
            data: heights,
            materials: mats,
            blend,
            palette: vec!["grass".into(), "rock".into(), "gravel".into()],
            ..crate::heightmap::plain()
        };
        let s = Soft::new(&hm);
        let rock = |x: f32, y: f32| {
            let m = s.mix(x, y);
            m.0[..m.1].iter().find(|e| e.0 == 1).map_or(0.0, |e| e.1)
        };
        // Row 1.5 (between rows 1 and 2), its foot at column 5 (3.125 m): before the fix rock weighed 0.71 at the foot and the
        // ground showed it 0.3 m out; now under half all the way to the foot, and the face itself still rock past it.
        for d in [0.0, 0.1, 0.2, 0.3, 0.6] {
            let w = rock(3.125 - d, 0.9375);
            assert!(w < 0.5, "rock weighs {w} on the ground {d} m before the foot");
        }
        assert!(rock(3.125 + 0.625, 0.9375) > 0.5, "the face");
    }

    #[test]
    fn near_the_walkable_limit_the_ground_before_a_foot_is_left_alone() {
        // [`stepped`] with the ground before the step rising 0.6 m a sample (44 degrees: walkable, not gentle) to a step up to
        // 8 m: no foot is repainted, so the render grid's walkable and steep faces along it keep one paint.
        let (mats, blend, mut heights, nx, ny) = stepped();
        let step = |j: usize| if j >= 5 { 7 } else { 6 };
        for (k, h) in heights.iter_mut().enumerate() {
            *h = if k % nx >= step(k / nx) { 8.0 } else { 0.6 * (k % nx) as f32 };
        }
        assert!(!steep_cell(&heights, nx, 0.625, 2, 2) && cell_up(&heights, nx, 0.625, 2, 2) < f64::from(FOOT_GENTLE_NZ));
        assert_eq!(foot_paint(&mats, &blend, &heights, nx, ny, 0.625), []);
    }

    /// [`stepped`] on a 3.9 m plateau, its step's first sample 0.9 m up (a sloped lower part) in rows 0 to 2: those feet keep the
    /// smoothed paint, the straight wall's beyond them are repainted.
    fn half_sloped() -> (Vec<u8>, Vec<[u8; 2]>, Vec<f32>, usize, usize) {
        let (mats, blend, mut heights, nx, ny) = stepped();
        let step = |j: usize| if j >= 5 { 7 } else { 6 };
        for (k, h) in heights.iter_mut().enumerate() {
            let (i, j) = (k % nx, k / nx);
            *h = if i > step(j) || (i == step(j) && j > 2) {
                3.9
            } else if i == step(j) {
                0.9
            } else {
                0.02 * i as f32
            };
        }
        (mats, blend, heights, nx, ny)
    }

    #[test]
    fn a_repainted_run_eases_in_from_a_foot_that_keeps_the_smoothed_paint() {
        // Rows 0 to 3 keep it (row 3 has the sloped part within FOOT_CLEAN); the next foot, a sample on, takes the face's rock (1)
        // under the ground's paint at 170, the one after, a diagonal step on (1 + √2), at 50, the rest none: the skirt fades over
        // FOOT_TAPER samples instead of ending in a step.
        let (mats, blend, heights, nx, ny) = half_sloped();
        assert_eq!(
            foot_paint(&mats, &blend, &heights, nx, ny, 0.625),
            [(61, 0, [1, 170]), (76, 0, [1, 50]), (90, 0, [0, 0]), (104, 0, [0, 0]), (118, 0, [0, 0]), (132, 0, [0, 0])]
        );
    }

    #[test]
    fn a_wall_whose_lower_part_slopes_gently_is_left_as_it_was() {
        // [`stepped`] with the step's first sample 0.9 m up (55 degrees: steep, but no straight wall), the rest 3 m above that:
        // a mound's flank, whose render faces interleave walkable and steep up it. No foot is repainted: the smoothing as before.
        let (mats, blend, mut heights, nx, ny) = stepped();
        let step = |j: usize| if j >= 5 { 7 } else { 6 };
        for (k, h) in heights.iter_mut().enumerate() {
            let (i, j) = (k % nx, k / nx);
            *h = if i > step(j) {
                3.9
            } else if i == step(j) {
                0.9
            } else {
                0.02 * i as f32
            };
        }
        let u = cell_up(&heights, nx, 0.625, 5, 2);
        assert!(u < f64::from(super::super::WALKABLE_NZ) && u >= f64::from(FOOT_WALL_NZ), "the lower part: up {u}");
        assert_eq!(foot_paint(&mats, &blend, &heights, nx, ny, 0.625), []);
    }

    /// [`stepped`] with a brush's fade at the foot in rows 6 to 8: the ground before it (column 5) grass with rock at 40, the
    /// foot (column 6) rock with grass at 60.
    fn faded_foot() -> (Vec<u8>, Vec<[u8; 2]>, Vec<f32>, usize, usize) {
        let (mats, mut blend, heights, nx, ny) = stepped();
        for j in 6..=8 {
            blend[j * nx + 5] = [1, 40];
            blend[j * nx + 6] = [0, 60];
        }
        (mats, blend, heights, nx, ny)
    }

    #[test]
    fn inside_a_fade_the_foot_takes_the_grounds_weights() {
        let (mats, blend, heights, nx, ny) = faded_foot();
        let out = foot_paint(&mats, &blend, &heights, nx, ny, 0.625);
        let at = |k: usize| out.iter().find(|o| o.0 == k).map(|o| (o.1, o.2));
        // The feet take their walkable neighbours' weights: rows 5 to 7 only brushed ones (rock's share 40), row 8 two of them and
        // an unbrushed grass (27), row 9 one and one (20); the grass corner (5, 5) beside the fade too (10); the row before as
        // without a fade.
        for j in 5..=7 {
            assert_eq!(at(j * nx + 6), Some((0, [1, 40])), "row {j}");
        }
        assert_eq!(at(8 * nx + 6), Some((0, [1, 27])));
        assert_eq!(at(9 * nx + 6), Some((0, [1, 20])));
        assert_eq!(at(5 * nx + 5), Some((0, [1, 10])));
        assert_eq!(at(4 * nx + 5), Some((0, [0, 0])));
    }

    #[test]
    fn a_fade_runs_on_to_the_foot_and_its_rock_stays_on_the_face() {
        if old_foot_paint() {
            return; // (the switch keeps the old smoothing)
        }
        let (mats, blend, heights, nx, ny) = faded_foot();
        let hm = Heightmap {
            spacing: 0.625,
            width: nx,
            height: ny,
            data: heights,
            materials: mats,
            blend,
            palette: vec!["grass".into(), "rock".into(), "gravel".into()],
            ..crate::heightmap::plain()
        };
        let s = Soft::new(&hm);
        let rock = |x: f32, y: f32| {
            let m = s.mix(x, y);
            m.0[..m.1].iter().find(|e| e.0 == 1).map_or(0.0, |e| e.1)
        };
        // Row 7, its foot at column 6 (3.75 m): the fade's rock (0.16 beside it) runs on to the foot, where the foot's own rock
        // (0.76) stood before; the face past it still rock.
        assert!(s.sample_faded(6, 7) && s.sample_faded(5, 7));
        for d in [0.0, 0.1, 0.2, 0.3, 0.6] {
            let w = rock(3.75 - d, 4.375);
            assert!((w - 40.0 / 255.0).abs() < 0.01, "rock weighs {w} on the ground {d} m before the foot");
        }
        assert!(rock(3.75 + 0.625, 4.375) > 0.9, "the face");
        // The faces touching the foot are drawn from the paint itself (tile.rs), not the smoothed paint's ground there.
        assert!(s.near_foot(3.75 + 0.3, 4.375) && !s.near_foot(1.0, 4.375) && !s.near_foot(3.75 + 1.3, 4.375));
    }

    #[test]
    fn one_texture_far_from_another_is_alone() {
        // Texture 1 in the east half of 40 x 8 samples.
        let s = soft((0..320).map(|k| u8::from(k % 40 >= 20)).collect(), 40, 8);
        assert_eq!(s.sample(2, 4), [0, 0, 0]);
        assert_eq!(s.sample(37, 4), [1, 1, 0]);
        // Next to the edge: both, the nearer side first, the shares rising towards it.
        let [a, b, q1] = s.sample(18, 4);
        assert_eq!((a, b), (0, 1));
        let [_, _, q2] = s.sample(19, 4);
        assert!(q1 < q2 && q2 < 128, "{q1} {q2}");
        let m = s.mix(5.0, 2.5);
        assert_eq!(m.1, 1);
    }

    #[test]
    fn a_staircase_s_edge_is_smoothed_into_a_line() {
        // A diagonal staircase of single samples (the sawtooth): the 50% line of the bilinear weights stays within a few
        // centimetres of the diagonal, where the sample grid's own edge strays 0.3 m from it.
        let n = 40;
        let s = soft((0..n * n).map(|k| u8::from(k % n > k / n)).collect(), n, n);
        let mut worst = 0f32;
        for k in 0..200 {
            // Points along the diagonal's normal through (t, t), find where texture 1 starts winning.
            let t = 8.0 + k as f32 * 0.06;
            let at = |d: f32| {
                let m = s.mix(t + d, t - d);
                m.0[..m.1].iter().find(|e| e.0 == 1).map_or(0.0, |e| e.1)
            };
            let mut d = -0.6;
            while at(d) < 0.5 && d < 0.6 {
                d += 0.002;
            }
            // (By symmetry the edge lies half a sample east of the diagonal: x - y = 0.3125 m, so d = 0.156 m.)
            worst = worst.max((d - 0.15625).abs());
        }
        assert!(worst < 0.02, "the smoothed edge strays {worst} m");
    }

    #[test]
    fn a_crisp_edge_is_sharp_and_a_broken_one_moves() {
        let s = soft((0..40 * 40).map(|k| u8::from(k % 40 >= 20)).collect(), 40, 40);
        let paint = |m: u8| if m == 0 { [0.0; 3] } else { [1.0; 3] };
        let crisp = looks(Edge::Crisp);
        // Across the crisp edge (half way between samples 19 and 20, 12.19 m): from black to white within 15 cm.
        let row: Vec<f32> = (0..400)
            .map(|k| {
                colour(
                    &s.mix(10.0 + k as f32 * 0.01, 12.0),
                    s.fade(10.0 + k as f32 * 0.01, 12.0),
                    10.0 + k as f32 * 0.01,
                    12.0,
                    &crisp,
                    paint,
                )[0]
            })
            .collect();
        let first = row.iter().position(|v| *v > 0.05).expect("white starts");
        let last = row.iter().position(|v| *v > 0.95).expect("white wins");
        assert!(last - first <= 15, "{first}..{last}");
        // Broken: the edge's place differs along it, by tens of centimetres.
        let broken = looks(Edge::Broken);
        let edge_at = |y: f32| {
            (0..400).position(|k| {
                colour(&s.mix(10.0 + k as f32 * 0.01, y), s.fade(10.0 + k as f32 * 0.01, y), 10.0 + k as f32 * 0.01, y, &broken, paint)[0]
                    > 0.5
            })
        };
        let places: Vec<usize> = (0..40).filter_map(|k| edge_at(4.0 + k as f32 * 0.4)).collect();
        let (lo, hi) = (places.iter().min().unwrap(), places.iter().max().unwrap());
        assert!(hi - lo >= 15, "{lo}..{hi}");
    }

    #[test]
    fn a_crisp_texture_beside_a_broken_one_is_broken() {
        let s = soft((0..40 * 8).map(|k| u8::from(k % 40 >= 20)).collect(), 40, 8);
        let mut l = looks(Edge::Crisp);
        l[1].edge = Edge::Broken;
        let paint = |m: u8| if m == 0 { [0.0; 3] } else { [1.0; 3] };
        // At the smoothed edge's middle, noise decides: not always the 50:50 a crisp pair gives there.
        let x = 20.0 * 0.625 - 0.3125;
        let c: Vec<f32> =
            (0..20).map(|k| colour(&s.mix(x, k as f32 * 0.2), s.fade(x, k as f32 * 0.2), x, k as f32 * 0.2, &l, paint)[0]).collect();
        assert!(c.iter().any(|v| (v - 0.5).abs() > 0.3), "{c:?}");
    }

    #[test]
    fn the_darker_texture_s_light_pixels_reach_into_the_lighter_and_alike_ones_hardly() {
        let mut l = looks(Edge::Broken);
        (l[0].mean, l[1].mean, l[2].mean) = (0.25, 0.85, 0.28);
        // Gravel and snow: gravel's light pixels, snow's dark ones, in full.
        assert_eq!((toward(&l, 0, 1), toward(&l, 1, 0)), (1.0, -1.0));
        // Two grasses: a little, so the edge draws no pale or dark outline.
        assert!((toward(&l, 0, 2) - 0.12).abs() < 1e-6 && (toward(&l, 2, 0) + 0.12).abs() < 1e-6);
    }

    /// The blend layer a round soft brush of texture `t` lays along the line through `a` and `b` (m) over `mats` (`w` wide):
    /// texture t's share falls from 1 within `core` of the line to 0 at `core + feather`. The heavier texture goes in the paint,
    /// fully covered samples are pinned ([t, t, 255]), as the editor's brush writes them.
    fn brush(mats: &mut [u8], w: usize, t: u8, a: [f32; 2], b: [f32; 2], core: f32, feather: f32) -> Vec<[u8; 2]> {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let mut blend = vec![[0u8; 2]; mats.len()];
        for (k, m) in mats.iter_mut().enumerate() {
            let (x, y) = ((k % w) as f32 * 0.625, (k / w) as f32 * 0.625);
            let u = (((x - a[0]) * dx + (y - a[1]) * dy) / len2).clamp(0.0, 1.0);
            let d = ((x - a[0] - u * dx).powi(2) + (y - a[1] - u * dy).powi(2)).sqrt();
            let share = ((core + feather - d) / feather).clamp(0.0, 1.0);
            let q = (share * 255.0).round() as u8;
            if q == 0 {
                continue;
            }
            let other = *m;
            blend[k] = if other == t || q == 255 {
                *m = t;
                [t, 255]
            } else if q >= 128 {
                *m = t;
                [other, 255 - q]
            } else {
                [t, q]
            };
        }
        blend
    }

    #[test]
    fn a_sample_s_own_weights_heaviest_first() {
        assert_eq!(layered(3, [5, 0]), None);
        assert_eq!(layered(3, [5, 40]), Some([3, 5, 40]));
        assert_eq!(layered(3, [5, 128]), Some([3, 5, 128]));
        assert_eq!(layered(3, [5, 129]), Some([5, 3, 126]));
        assert_eq!(layered(3, [5, 255]), Some([5, 3, 0]));
        // (Pinned: the paint alone, never smoothed.)
        assert_eq!(layered(3, [3, 255]), Some([3, 3, 0]));
    }

    #[test]
    fn weights_of_zero_change_nothing() {
        let mats: Vec<u8> = (0..40 * 40).map(|k| u8::from(k % 40 > k / 40)).collect();
        let plain = top_two(&mats, 40, 40, 0.625);
        let mut top = plain.clone();
        own_weights(&mut top, &mats, &(0..40 * 40).map(|k| [(k % 3) as u8, 0]).collect::<Vec<_>>(), 40, reach(0.625));
        assert_eq!(top, plain);
    }

    /// Texture 1 east of `at` m over 40 by 8 samples, its weights ramping from 0 to 1 over `width` m about it, as a soft brush
    /// lays them: the paint, the blend layer and the soft grid with them.
    fn ramp(at: f32, width: f32) -> (Vec<u8>, Vec<[u8; 2]>, Soft) {
        let (w, h) = (40, 8);
        let mut mats: Vec<u8> = (0..w * h).map(|k| u8::from((k % w) as f32 * 0.625 >= at)).collect();
        let mut blend = vec![[0u8; 2]; w * h];
        for k in 0..w * h {
            let x = (k % w) as f32 * 0.625;
            let q = ((0.5 + (x - at) / width).clamp(0.0, 1.0) * 255.0).round() as u8;
            if q > 0 && q < 255 {
                (mats[k], blend[k]) = if q > 127 { (1, [0, 255 - q]) } else { (0, [1, q]) };
            } else if q == 255 {
                // (the brush's core, pinned)
                blend[k] = [1, 255];
            }
        }
        let mut s = soft(mats.clone(), w, h);
        s.faded = own_weights(&mut s.top, &mats, &blend, w, reach(0.625));
        (mats, blend, s)
    }

    /// Where texture 1's share across row y of `s` first passes 5%, 50% and 95% (m), every 5 mm from 8 m.
    fn crossing(s: &Soft, y: f32, l: &[Look]) -> [f32; 3] {
        let paint = |m: u8| if m == 0 { [0.0; 3] } else { [1.0; 3] };
        let row: Vec<f32> = (0..1600).map(|k| 8.0 + k as f32 * 0.005).collect();
        let c: Vec<f32> = row.iter().map(|&x| colour(&s.mix(x, y), s.fade(x, y), x, y, l, paint)[0]).collect();
        [0.05, 0.5, 0.95].map(|t| row[c.iter().position(|v| *v > t).expect("an edge")])
    }

    #[test]
    fn a_brush_s_fade_shows_as_wide_as_it_was_painted_where_it_said() {
        // A ramp 1.25 m wide about 12.4 m, where the paint's own grid edge lies at 12.19 m.
        let (mats, _, s) = ramp(12.4, 1.25);
        assert!(s.sample_faded(19, 2) && s.sample_faded(21, 2) && !s.sample_faded(5, 2) && !s.sample_faded(35, 2));
        for y in [1.0, 2.2, 3.1] {
            let [lo, half, hi] = crossing(&s, y, &looks(Edge::Crisp));
            assert!((half - 12.4).abs() < 0.02, "the edge at {half} m, not 12.4");
            // By weight: 5% to 95% over about the ramp, give or take a sample's bilinear (a crisp edge from the smoothing is
            // under 15 cm).
            assert!(hi - lo > 1.0 && hi - lo < 1.25 + 0.7, "{lo}..{hi}");
        }
        // A wider fade, a wider edge: 4 m.
        let (_, _, wide) = ramp(12.4, 4.0);
        let [lo, half, hi] = crossing(&wide, 2.2, &looks(Edge::Crisp));
        assert!((half - 12.4).abs() < 0.02 && hi - lo > 3.4 && hi - lo < 4.0 + 0.7, "{lo} {half} {hi}");
        // Broken: as wide, its middle moved by the noise, not by metres.
        let [lo, half, hi] = crossing(&wide, 2.2, &looks(Edge::Broken));
        assert!((half - 12.4).abs() < 0.5 && hi - lo > 2.5, "{lo} {half} {hi}");
        // Without the weights the edge stays on the paint's grid, crisp.
        let plain = soft(mats, 40, 8);
        let [lo, half, hi] = crossing(&plain, 2.2, &looks(Edge::Crisp));
        assert!((half - 12.1875).abs() < 0.03 && hi - lo <= 0.15, "{lo} {half} {hi}");
    }

    #[test]
    fn a_faded_score_is_the_hard_one_without_a_fade_and_its_log_weight_with_one() {
        for (w, n) in [(0.3f32, 0.0f32), (0.8, 0.4), (0.05, -0.7)] {
            assert_eq!(score(w, n, 0.0, TAU_BROKEN).to_bits(), (w + NOISE * n).to_bits());
            let s = score(w, n, 1.0, TAU_BROKEN);
            assert!((s - (1.0 + TAU_BROKEN * (w.ln() + FADE_NOISE * n * (4.0 * w * (1.0 - w)).min(1.0)))).abs() < 1e-6);
        }
        // Two entries' shares at tau are their weights, without noise.
        let (a, b) = (score(0.3, 0.0, 1.0, TAU_CRISP), score(0.7, 0.0, 1.0, TAU_CRISP));
        let e = ((a - b) / TAU_CRISP).exp();
        assert!((e / (1.0 + e) - 0.3).abs() < 1e-4);
    }

    #[test]
    fn a_fade_s_neighbours_are_faded_and_drawn_in_their_own_paint() {
        // 12 by 1: a pinned sample, a faded one, then plain ones.
        let mats = vec![1u8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut blend = vec![[0u8; 2]; 12];
        blend[0] = [1, 255];
        let mut top = top_two(&mats, 12, 1, 0.625);
        assert!(own_weights(&mut top, &mats, &blend, 12, 4).is_empty());
        let smoothed = top_two(&mats, 12, 1, 0.625);
        assert!(smoothed[2][2] > 0 && smoothed[4][2] > 0, "{smoothed:?}");
        blend[1] = [0, 40];
        let faded = own_weights(&mut top, &mats, &blend, 12, 4);
        assert_eq!(faded, (0..12).map(|k| k <= 5).collect::<Vec<_>>());
        // (Those within the smoothing's reach in their own paint; the next as the smoothing has it.)
        assert!((2..=5).all(|k| top[k] == [0, 0, 0]), "{top:?}");
        assert_eq!(top[6], smoothed[6]);
        assert_eq!(reach(0.625), 4);
    }

    #[test]
    fn a_hard_edge_beside_a_fade_keeps_the_smoothing() {
        // 12 by 4: textures 0 and 2 meeting hard between columns 5 and 6 (a mix's patches), a faded sample at column 2.
        let mats: Vec<u8> = (0..48).map(|k| if k % 12 >= 6 { 2 } else { 0 }).collect();
        let mut blend = vec![[0u8; 2]; 48];
        blend[12 + 2] = [1, 60];
        let smoothed = top_two(&mats, 12, 4, 0.625);
        let mut top = smoothed.clone();
        let faded = own_weights(&mut top, &mats, &blend, 12, 4);
        // (The samples either side of the edge, and one more each way, as the smoothing has them and drawn by the edge style.)
        for k in (0..48).filter(|k| (4..=7).contains(&(k % 12))) {
            assert!(!faded[k] && top[k] == smoothed[k], "sample {k}");
        }
        assert!(faded[12 + 2] && faded[3] && top[3] == [0, 0, 0]);
    }

    #[test]
    fn a_soft_texture_blends_by_its_weights_and_wins() {
        let s = soft((0..40 * 8).map(|k| u8::from(k % 40 >= 20)).collect(), 40, 8);
        let mut l = looks(Edge::Broken);
        l[1].edge = Edge::Soft;
        let paint = |m: u8| if m == 0 { [0.0; 3] } else { [1.0; 3] };
        for k in 0..100 {
            let x = 10.0 + k as f32 * 0.04;
            let m = s.mix(x, 2.5);
            let want: f32 = m.0[..m.1].iter().filter(|e| e.0 == 1).map(|e| e.1).sum::<f32>() / m.0[..m.1].iter().map(|e| e.1).sum::<f32>();
            assert!((colour(&m, 0.0, x, 2.5, &l, paint)[0] - want).abs() < 1e-5);
        }
    }

    /// Writes the editor's parity fixture (nwn-landscaper-web `tests/fixtures/softpaint-bake.json`) to `$SOFTPAINT_FIXTURE`:
    /// `cargo test --lib write_editor_fixture -- --ignored`.
    #[test]
    #[ignore = "writes the editor's fixture"]
    fn write_editor_fixture() {
        use serde_json::json;
        let path = std::env::var("SOFTPAINT_FIXTURE").expect("SOFTPAINT_FIXTURE: where to write it");
        let (nx, ny, sp) = (28usize, 22usize, 0.625f32);
        let ids = ["snowPacked", "gravelGrey", "cobbleGrey"];
        let base = [[0.86f32, 0.89, 0.93], [0.46, 0.41, 0.36], [0.53, 0.52, 0.5]];
        // A staircase trail of gravel, a block of cobbles and a line of them one sample wide.
        let mut mats: Vec<u8> = (0..nx * ny)
            .map(|k| {
                let (i, j) = (k % nx, k / nx);
                if (i + 3 == j * 2 || i + 2 == j * 2) && j < 14 {
                    1
                } else if (i >= 20 && j <= 6) || (j == 17 && (4..14).contains(&i)) {
                    2
                } else {
                    0
                }
            })
            .collect();
        // A soft brush's trail of gravel across them, as stage 2 stores it.
        let blend = brush(&mut mats, nx, 1, [2.0, 1.0], [17.0, 7.0], 0.6, 0.9);
        let mut top = top_two(&mats, nx, ny, sp);
        let faded = own_weights(&mut top, &mats, &blend, nx, reach(sp));
        let s = Soft { spacing: sp, i0: 0, j0: 0, w: nx, h: ny, top: top.clone(), faded, feet: Vec::new() };
        let looks = |edges: [Edge; 3]| -> Vec<Look> {
            (0..3).map(|m| Look { edge: edges[m], seed: seed(ids[m]), mean: luminance(base[m]), range: 0.12 }).collect()
        };
        let colour_at = |x: f32, y: f32| {
            move |m: u8| {
                let r = 0.12 * (x * 5.3 + y * 3.7 + f32::from(m)).sin() * (y * 4.1 - x * 2.3).cos();
                base[m as usize].map(|v| v + r)
            }
        };
        let round = |v: f32| (v * 1e5).round() / 1e5;
        let style = |edges: [Edge; 3]| {
            let l = looks(edges);
            let mut points = Vec::new();
            for j in 0..28 {
                for i in 0..56 {
                    let (x, y) = (round(i as f32 * 0.31), round(j as f32 * 0.47));
                    let c = colour(&s.mix(x, y), s.fade(x, y), x, y, &l, colour_at(x, y));
                    points.push(json!([x, y, round(c[0]), round(c[1]), round(c[2])]));
                }
            }
            json!({ "edges": edges.map(Edge::name), "points": points })
        };
        let fbm_points: Vec<_> = (0..200)
            .map(|k| {
                let (x, y, sd) = (-20.0 + k as f32 * 0.37, 30.0 * (k as f32 * 0.7).sin(), seed(ids[k % 3]).wrapping_add(k as u32));
                json!([round(x), y, sd, fbm(round(x), y, sd)])
            })
            .collect();
        let out = json!({
            "source": "nwn-landscaper src/generator/soft.rs write_editor_fixture (soft paint stage 2: the blend layer; step 7: a brush's fade)",
            "nx": nx, "ny": ny, "spacing": sp, "ids": ids,
            "materials": mats,
            "blend": blend.as_flattened(),
            "top": top.as_flattened(),
            "faded": s.faded.iter().map(|&f| u8::from(f)).collect::<Vec<_>>(),
            "base": base, "means": base.map(luminance).map(round), "seeds": ids.map(seed),
            "fbm": fbm_points,
            "crisp": style([Edge::Crisp; 3]),
            "broken": style([Edge::Broken; 3]),
            "mixed": style([Edge::Broken, Edge::Broken, Edge::Crisp]),
            "soft": style([Edge::Broken, Edge::Soft, Edge::Crisp]),
        });
        std::fs::write(path, serde_json::to_string(&out).unwrap()).unwrap();
    }

    #[test]
    fn the_noise_matches_the_editor_s() {
        // Values the editor's port must give (nwn-landscaper-web keeps the same numbers in its test).
        assert_eq!(seed("grassMedium"), 0xad9f_7dfe);
        let v = [fbm(0.0, 0.0, 1), fbm(1.37, -2.5, seed("dirt")), fbm(213.3, 97.1, seed("snowFresh"))];
        for (a, b) in v.iter().zip([0.216_716_23, 0.260_154_55, 0.051_045_932]) {
            assert!((a - b).abs() < 1e-6, "{v:?}");
        }
    }
}
