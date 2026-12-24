// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What gathers at a wall's foot: soil, dark and damp on the ground beside it and splashed up its lowest stones, and weeds no scythe
//! reaches. The ground's is in the tiles' shadow maps ([`Soil`]) and the stones' is drawn by the shader ([`stain`]), so neither
//! costs a triangle; a weed is two or three small cards. The idea of all three is ajh's.

use std::fmt::Write as _;

use super::fit::{self, Key, Line, P2, add as plus, between, key, left, mul};
use super::wear::{cloud, smooth};
use super::{Ground, REPEAT, Style, Tri, Wall, gate, hedge, rough};
use crate::models::Flat;

/// The plants, the game's.
pub(super) const WEEDS: [(&str, f64); 3] = [("trm02_grass3d", 0.0), ("trm02_bush01", 0.0), ("trm02_plants", 0.0)];

/// What soil at its darkest leaves of the ground's colour (the editor's js/soil.js has the same).
pub(super) const DARK: [f64; 3] = [0.40, 0.31, 0.22];
/// The most soil reaches from a wall's face (m).
const REACH: f64 = 0.9;

/// Where a wall stands, in its line's own metres: its stretches between gates, and how far its faces are from its middle at the
/// ground.
struct Stand {
    runs: Vec<(Vec<P2>, bool)>,
    half: f64,
}

impl Stand {
    /// None where the wall can't be built.
    fn of(w: &Wall) -> Option<Stand> {
        let line = w.line();
        if fit::refusal(&line).is_some() {
            return None;
        }
        let (runs, _) = gate::cut(&line, &w.gates).ok()?;
        // (A point each 25 cm is enough, and its corners.)
        let coarse = |l: &Line| {
            let last = l.points.len() - 1;
            let kept = |k: usize| k.is_multiple_of(10) || k == last || l.corners.iter().any(|c| (l.along[k] - c).abs() < 1e-6);
            (0..=last).filter(|k| kept(*k)).map(|k| l.points[k]).collect()
        };
        Some(Stand { runs: runs.iter().map(|l| (coarse(l), l.closed)).collect(), half: half(w) })
    }

    /// How far (m) `p` is from its faces: below 0 inside it.
    fn off_face(&self, p: P2) -> f64 {
        let mut least = f64::MAX;
        for (points, closed) in &self.runs {
            let long: f64 = points.windows(2).map(|s| (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1])).sum();
            let mut from = 0.0;
            for s in points.windows(2) {
                let d = [s[1][0] - s[0][0], s[1][1] - s[0][1]];
                let len = d[0].hypot(d[1]);
                if len < 1e-6 {
                    continue;
                }
                let v = [p[0] - s[0][0], p[1] - s[0][1]];
                let (on, by) = ((v[0] * d[0] + v[1] * d[1]) / len, (v[1] * d[0] - v[0] * d[1]).abs() / len);
                // (Square at its ends, not round: a gateway stays clear.)
                let (past, left) = if on < 0.0 { (-on, from) } else { ((on - len).max(0.0), long - from - len) };
                let far = if past > 0.0 && !closed && left < self.half {
                    let out = past - left;
                    if out > 0.0 { out.hypot((by - self.half).max(0.0)) } else { by - self.half }
                } else {
                    past.hypot(by) - self.half
                };
                from += len;
                least = least.min(far);
            }
        }
        least
    }
}

/// How far (m) wall `w`'s faces are from its middle at the ground.
fn half(w: &Wall) -> f64 {
    match w.style {
        Style::Coursed => fit::FOOT_THICK / 2.0 - fit::LEAN * (fit::CROWN - f64::from(w.height)),
        Style::Rough => rough::face_at(0.0),
        Style::Hedge => hedge::face_at(0.0),
        Style::DeadHedge => super::dead::HALF,
        // (Weeds and soil gather among the rails and legs, not beside them.)
        Style::Zigzag => 0.15,
        Style::Buck => 0.10,
        Style::Iron if w.base => super::plinth::HALF,
        Style::Iron => super::iron::HALF,
        _ => super::fence::HALF,
    }
}

/// The soil on the ground along the walls near a place.
pub struct Soil<'a>(Vec<(&'a Wall, Stand)>);

impl<'a> Soil<'a> {
    /// That of `walls` that reaches the square from `lo` to `hi` (area metres); None when there is none.
    pub fn near(walls: &'a [Wall], lo: [f32; 2], hi: [f32; 2]) -> Option<Soil<'a>> {
        // (A curve swings out past its points by less than half their span.)
        let near = |w: &&Wall| {
            let far = w.points.windows(2).map(|p| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1])).fold(0.0, f32::max) / 2.0 + 2.0;
            (0..2).all(|k| w.points.iter().any(|p| p[k] > lo[k] - far) && w.points.iter().any(|p| p[k] < hi[k] + far))
        };
        let reaches = |w: &Wall, s: &Stand| {
            let far = s.half + REACH;
            let at = |p: &P2| [0, 1].map(|k| p[k] + f64::from(w.points[0][k]));
            s.runs.iter().flat_map(|r| &r.0).map(at).any(|p| (0..2).all(|k| p[k] > f64::from(lo[k]) - far && p[k] < f64::from(hi[k]) + far))
        };
        let stands = walls.iter().filter(|w| w.soil > 0.0).filter(near).filter_map(|w| Some((w, Stand::of(w)?)));
        let list: Vec<_> = stands.filter(|(w, s)| reaches(w, s)).collect();
        (!list.is_empty()).then_some(Soil(list))
    }

    /// What it leaves of the ground's colour at area point (x, y).
    pub fn tint(&self, x: f32, y: f32) -> [f32; 3] {
        let one = |(w, s): &(&Wall, Stand)| {
            let p = [f64::from(x) - f64::from(w.points[0][0]), f64::from(y) - f64::from(w.points[0][1])];
            soiled(w, p, s.off_face(p))
        };
        let most = self.0.iter().map(one).fold(0.0, f64::max);
        DARK.map(|d| between(1.0, d, most) as f32)
    }
}

/// How dark (0 to 1) wall `w`'s soil is at `p` of its line's own metres, `far` from its face: in patches, its edge uneven.
fn soiled(w: &Wall, p: P2, far: f64) -> f64 {
    let amount = f64::from(w.soil);
    let at = [p[0], p[1], 0.0];
    let reach = (0.15 + 0.45 * amount) * (0.5 + cloud(w.seed ^ 11, 1.2, at));
    if far >= reach {
        return 0.0;
    }
    (1.15 * amount).min(1.0) * (0.65 + 0.35 * cloud(w.seed ^ 13, 0.45, at)) * (1.0 - smooth(0.3 * reach, reach, far))
}

/// The soil on wall `w` itself, for each corner of `f`, a part of its model: how much its foot has there, and how high (m) the
/// corner is over the ground. The shader makes the stain of the two ([`crate::shared::MOSS_FS`]), so a post with corners only at
/// its foot and its top is stained at its foot alone.
pub(super) fn stain(w: &Wall, f: &Flat, ground: &Ground<'_>) -> Vec<[f32; 2]> {
    let [ox, oy] = w.points[0];
    let one = |p: &[f32; 3]| {
        let up = ground(p[0], p[1]).map_or(1.0, |g| p[2] - g);
        let much = f64::from(w.soil) * (0.55 + 0.45 * cloud(w.seed ^ 17, 0.5, [p[0] - ox, p[1] - oy, 0.0].map(f64::from)));
        [((much * 50.0).round() / 50.0) as f32, (up * 100.0).round() / 100.0]
    };
    f.mesh.positions.iter().map(one).collect()
}

/// A plant: which of [`WEEDS`] it is in, where there its foot's two corners and its top's two are, how many cards it is of, how far
/// they lean out, how tall it is (m, least and most) and how common.
struct Plant {
    texture: usize,
    corners: [[f64; 2]; 4],
    cards: usize,
    lean: f64,
    tall: [f64; 2],
    often: f64,
}

/// Two tussocks, two clumps of seeding stalks, a nettle, a viper's bugloss and a fern (the last two lie on their sides in the picture).
const PLANTS: [Plant; 7] = [
    Plant { texture: 0, corners: upright(0.0, 0.505, 0.5, 0.97), cards: 2, lean: 0.0, tall: [0.20, 0.42], often: 0.26 },
    Plant { texture: 0, corners: upright(0.505, 0.505, 1.0, 0.99), cards: 2, lean: 0.0, tall: [0.18, 0.36], often: 0.20 },
    Plant { texture: 0, corners: upright(0.10, 0.005, 0.41, 0.45), cards: 2, lean: 0.0, tall: [0.28, 0.50], often: 0.12 },
    Plant { texture: 0, corners: upright(0.505, 0.005, 0.97, 0.45), cards: 2, lean: 0.0, tall: [0.28, 0.50], often: 0.14 },
    Plant {
        texture: 1,
        corners: [[0.13, 0.005], [0.90, 0.005], [0.62, 0.72], [0.33, 0.72]],
        cards: 2,
        lean: 0.0,
        tall: [0.30, 0.60],
        often: 0.14,
    },
    Plant {
        texture: 2,
        corners: [[0.995, 0.48], [0.995, 0.78], [0.04, 0.78], [0.04, 0.48]],
        cards: 2,
        lean: 0.0,
        tall: [0.35, 0.60],
        often: 0.05,
    },
    Plant {
        texture: 2,
        corners: [[0.005, 0.39], [0.005, 0.06], [0.98, 0.06], [0.98, 0.39]],
        cards: 3,
        lean: 0.75,
        tall: [0.30, 0.52],
        often: 0.09,
    },
];

const fn upright(u0: f64, v0: f64, u1: f64, v1: f64) -> [[f64; 2]; 4] {
    [[u0, v0], [u1, v0], [u1, v1], [u0, v1]]
}

/// How far apart (m) there may be a weed along each side.
const EVERY: f64 = 0.17;

/// The weeds along stretch `line` of wall `w`, both sides, in patches: `add` gets how far along each triangle is, which of [`WEEDS`]
/// it has, and the triangle. None grows where `held` says another wall stands.
pub(super) fn weeds(
    w: &Wall,
    line: &Line,
    seed: u32,
    ground: &dyn Fn(P2) -> Option<f64>,
    held: &dyn Fn(P2) -> bool,
    add: &mut dyn FnMut(f64, usize, Tri),
) {
    let Some(stand) = Stand::of(w) else { return };
    let amount = f64::from(w.weeds);
    let n = (line.len / EVERY).floor() as usize;
    for (side, name) in [(1.0, "left"), (-1.0, "right")] {
        for k in 0..n {
            let id = key!(Key::of("weeds|"), "{seed}|{name}|{k}");
            let s = (k as f64 + 0.5 + id.and("s").jitter(0.45)) * line.len / n as f64;
            let (p, t) = line.at(s);
            let patch = smooth(0.35, 0.7, cloud(w.seed ^ 19, 1.6, [p[0], p[1], side]));
            if id.and("there").random() >= amount * (0.25 + 1.1 * patch) {
                continue;
            }
            let off = stand.half + 0.04 + 0.26 * id.and("off").random().powi(2);
            let at = plus(p, mul(left(t), side * off));
            // (Inside a corner the next leg stands there.)
            if stand.off_face(at) < 0.02 || held(at) {
                continue;
            }
            let mut pick = id.and("plant").random();
            let plant = PLANTS.iter().find(|p| {
                pick -= p.often;
                pick < 0.0
            });
            let tall = id.and("tall").random() * (0.6 + 0.4 * amount);
            grow(id, plant.unwrap_or(&PLANTS[0]), at, mul(left(t), side), tall, ground, &mut |texture, tri| add(s, texture, tri));
        }
    }
}

/// `plant` at `at`, `tall` of the way from its least height to its most, leaning a little `out` from the wall.
fn grow(id: Key, plant: &Plant, at: P2, out: P2, tall: f64, ground: &dyn Fn(P2) -> Option<f64>, add: &mut dyn FnMut(usize, Tri)) {
    let c = plant.corners;
    let far = |a: P2, b: P2| (a[0] - b[0]).hypot(a[1] - b[1]);
    let mid = |a: P2, b: P2| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let high = between(plant.tall[0], plant.tall[1], tall);
    let scale = high / far(mid(c[0], c[1]), mid(c[2], c[3]));
    let wide = [far(c[0], c[1]) * scale / 2.0, far(c[2], c[3]) * scale / 2.0];
    let bow = 0.04 + 0.10 * id.and("bow").random();
    let from = id.and("turn").random() * std::f64::consts::TAU;
    for k in 0..plant.cards {
        // (Two cross; three lean out from their foot.)
        let turn =
            from + k as f64 * if plant.lean > 0.0 { std::f64::consts::TAU / plant.cards as f64 } else { std::f64::consts::FRAC_PI_2 };
        let along = [turn.cos(), turn.sin()];
        let lean = plus(mul(out, bow), mul(left(along), plant.lean * high));
        let foot = |sign: f64| {
            let p = plus(at, mul(along, sign * wide[0]));
            Some([p[0], p[1], ground(p)? - 0.015])
        };
        let (Some(a), Some(b)) = (foot(-1.0), foot(1.0)) else { continue };
        let rise = high * (1.0 - plant.lean * plant.lean).max(0.0).sqrt();
        let top = |sign: f64| {
            let p = plus(plus(at, lean), mul(along, sign * wide[1]));
            [p[0], p[1], between(a[2], b[2], f64::midpoint(1.0, sign * wide[1] / wide[0])) + rise]
        };
        let (p, uv) = ([a, b, top(1.0), top(-1.0)], c.map(|c| c.map(|v| v * REPEAT)));
        // (Lit as the grass it stands in, whichever way a card looks, and seen from both sides: the game draws one.)
        let n = [[out[0] * 0.25, out[1] * 0.25, 1.0]; 3];
        for t in [[0, 1, 2], [0, 2, 3], [0, 2, 1], [0, 3, 2]] {
            add(plant.texture, (t.map(|k| p[k]), t.map(|k| uv[k]), n));
        }
    }
}
