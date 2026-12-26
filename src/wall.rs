// SPDX-FileCopyrightText: Copyright (C) 2026 Finux contributors
// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT

//! Dry-stone walls: a line drawn on the ground becomes a field wall of single stones laid without mortar, as ajh designed them for
//! his fork (his source came with commit "Stage Dry Stone wall source for maintainer review"). [`fit`] lays the stones, [`stone`]
//! shapes them, and this module sets them on the ground. The export bakes a wall like a bridge (objects.rs) and the editor shows
//! the same triangles (`GET /api/wall`), so nothing about a wall but its line, height and seed is saved or sent.
//!
//! In the area file: `"walls": [{ "points": [[12, 30], [25, 34], [41, 31]], "height": 1.2 }]`, the points its middle runs through
//! in a smooth curve (area metres). `closed` joins the last to the first. `height` is how much stands out of the ground
//! ([`HEIGHT`]); the rest of the same 1.83 m wall is under it, so a slope never shows its foot. `cap` is `broad` (the default) or
//! `pointed`, `seed` picks other stones. `style` is `coursed` (the default, ajh's) or `rough` ([`rough`]: rubble with loose rocks
//! on top, which has no `cap`), a fence ([`fence`]: `rail`, `picket`, `wattle`; [`split`]: `zigzag`, `buck`; [`iron`]: `iron`; [`palisade`]: `palisade`), a clipped `hedge` ([`hedge`]) or a
//! `deadhedge` ([`dead`]), which stand on the same line and take the same gates and corners. `base` stands an iron fence on a low stone wall ([`plinth`]). `corners` numbers the points (from 0) at which it turns at once instead of in a curve
//! ([`corner`]). `gates` are its ways through ([`gate`]). A wall that ends in another or crosses it is joined to it ([`join`]).
//! `wear` and `moss` (0 to 1) are how broken down and how mossy it is ([`wear`]), `soil` and `weeds` how much has gathered at its
//! foot ([`foot`]), and `ivy` how much of it climbs it ([`ivy`]). `textures` are the stone, wood or leaves it is made of in place of its style's own ([`Wall::looks`]), and
//! `brightness` ([`BRIGHTNESS`]) makes them darker or lighter.
//!
//! His own mesh is about 5,700 triangles a metre. Here it is about 2,000 at 1.2 m: stones have fewer sides and no backs, the core
//! behind them is coarser, and what is under the ground is left out.

mod corner;
mod dead;
pub(crate) mod fence;
pub(crate) mod fit;
mod foot;
mod gate;
mod hedge;
mod iron;
pub(crate) mod ivy;
mod join;
mod palisade;
mod plinth;
pub(crate) mod rough;
mod split;
pub mod stockade;
mod stone;
pub(crate) mod wear;

use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, bail, ensure};

use crate::models::Flat;
use fit::{Kind, Leg, Line, P2, Stone, left};
pub use foot::Soil;
pub use gate::{Gate, GateKind, doors, doorsteps, gate_look, gated_ring, ring};
use wear::Wear;

/// How far (m) a wall may stand out of the ground: from 2 to 6 feet; and the most a hedge or an iron fence may, over anyone's head,
/// and a palisade, which stands 2.6 m when no height is given.
pub const HEIGHT: std::ops::RangeInclusive<f32> = 0.6..=1.8;
const TALL_MOST: f32 = 2.5;
const PALISADE_MOST: f32 = 3.0;
const HEIGHT_USUAL: f32 = 1.2;
const PALISADE_USUAL: f32 = 2.6;
/// How bright a wall's textures may be made: 1 is as they are.
const BRIGHTNESS: std::ops::RangeInclusive<f32> = 0.4..=1.6;
/// The most points a wall may run through, and the least there may be between two of them (m).
pub const MAX_POINTS: usize = 64;
const APART_MIN: f32 = 0.5;
/// The textures of its stones, the game's plain rock, and the share of the stones that have it: mostly grey, some with lichen, a
/// few brown (all three alike in number look like a chessboard). The core seen between them is the darkest.
const STONES: [(&str, f64); 3] = [("tts01_stone18", 0.5), ("tts02_rock00", 0.34), ("ttf01_rock00", 0.16)];
const ROUGH: [(&str, f64); 3] = [("tts02_rock00", 0.45), ("tts01_stone18", 0.35), ("ttf02_stone06", 0.20)];
const CORE: &str = "trm02_rock01";
/// A wall's three textures and the share of its pieces that have each.
type Looks<'a> = [(&'a str, f64); 3];
/// The game's moss, drawn on its stones by the shader.
pub const MOSS: &str = "tdm01_moss01";
/// How many metres one repeat of a stone's texture covers: finer than on the ground, so a 30 cm stone has grain.
pub(crate) const REPEAT: f64 = 1.5;
/// Triangles this far (m) under the ground are left out: the export's ground is within a few centimetres of the area's.
const BURIED: f64 = 0.08;
/// The core goes this far (m) under the wall's foot, so ground falling away across the wall opens no gap.
const CORE_FOOT: f64 = 0.6;
/// The core is cut this often (m) along.
const CORE_STEP: f64 = 0.4;
/// How far (m) to each side of a stone the slope it is lit by is measured.
const SLOPE_STEP: f64 = 0.15;
/// Half how wide (m) a wall blocks walking, a hedge, and a fence with its rails or legs far out.
const BLOCKS: f64 = 0.30;
const HEDGE_BLOCKS: f64 = 0.40;
const WIDE_BLOCKS: f64 = 0.45;
/// The model is cut into parts this long (m). Under 4 m from top to bottom on any slope, so the game's tiles don't fade its top as
/// a tree's crown (generator/tile.rs `FADE_HEIGHT`).
const PART: f64 = 2.0;

/// What a wall is made of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// Stones in courses, ajh's.
    Coursed,
    /// Rubble.
    Rough,
    /// Split rails between posts.
    Rail,
    /// Pointed pales.
    Picket,
    /// Rods woven between stakes.
    Wattle,
    /// Split rails stacked crosswise.
    Zigzag,
    /// Poles on crossed legs.
    Buck,
    /// Wrought iron bars.
    Iron,
    /// Sharpened logs side by side.
    Palisade,
    Hedge,
    /// Cut branches between stakes.
    DeadHedge,
}

impl Style {
    fn of(name: &str) -> Option<Style> {
        Some(match name {
            "coursed" => Style::Coursed,
            "rough" => Style::Rough,
            "rail" => Style::Rail,
            "picket" => Style::Picket,
            "wattle" => Style::Wattle,
            "zigzag" => Style::Zigzag,
            "buck" => Style::Buck,
            "iron" => Style::Iron,
            "palisade" => Style::Palisade,
            "hedge" => Style::Hedge,
            "deadhedge" => Style::DeadHedge,
            _ => return None,
        })
    }

    fn fence(self) -> bool {
        matches!(self, Style::Rail | Style::Picket | Style::Wattle | Style::Zigzag | Style::Buck | Style::Iron | Style::Palisade)
    }

    /// Half how wide (m) it blocks walking.
    fn blocks(self) -> f64 {
        match self {
            Style::Hedge | Style::DeadHedge => HEDGE_BLOCKS,
            Style::Zigzag | Style::Buck => WIDE_BLOCKS,
            _ => BLOCKS,
        }
    }
}

/// A wall as the area file has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    /// The editor's number for it, which its gates' doors are tagged by; 0 when it has none.
    pub id: u32,
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
    /// Which of its points are corners, in order.
    pub corners: Vec<usize>,
    pub height: f32,
    pub pointed: bool,
    pub style: Style,
    /// Whether it is an iron fence on a low stone wall, `height` the two together.
    pub base: bool,
    /// How broken down it is, and how mossy: 0 to 1 each.
    pub wear: f32,
    pub moss: f32,
    /// How much soil and how many weeds have gathered at its foot: 0 to 1 each.
    pub soil: f32,
    pub weeds: f32,
    /// How much ivy climbs it, 0 to 1 (none on a hedge).
    pub ivy: f32,
    /// The textures it is made of, up to three; empty: its style's own.
    pub textures: Vec<String>,
    pub brightness: f32,
    pub seed: u32,
    pub gates: Vec<Gate>,
}

/// The walls in `j`, an area file's `walls`.
pub fn walls_of(j: &serde_json::Value) -> Result<Vec<Wall>> {
    let Some(list) = j.as_array() else {
        ensure!(j.is_null(), "walls is a list");
        return Ok(Vec::new());
    };
    list.iter().enumerate().map(|(k, w)| Wall::of(w).with_context(|| format!("wall {k}"))).collect()
}

impl Wall {
    fn of(j: &serde_json::Value) -> Result<Wall> {
        let closed = match &j["closed"] {
            serde_json::Value::Null => false,
            v => v.as_bool().with_context(|| format!("closed is {v}, not true or false"))?,
        };
        let points: Vec<[f32; 2]> = serde_json::from_value(j["points"].clone()).context("points is a list of [x, y]")?;
        let least = if closed { 3 } else { 2 };
        ensure!((least..=MAX_POINTS).contains(&points.len()), "{} points, not {least} to {MAX_POINTS}", points.len());
        ensure!(points.iter().flatten().all(|v| v.is_finite() && v.abs() < 10_000.0), "its points must be places in the area");
        let next = points.iter().skip(1).chain(closed.then(|| &points[0]));
        let spans: Vec<f32> = points.iter().zip(next).map(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1])).collect();
        ensure!(spans.iter().all(|d| *d >= APART_MIN), "its points must be at least {APART_MIN} m apart");
        ensure!(
            spans.iter().map(|d| Line::steps(f64::from(*d))).sum::<usize>() < fit::MAX_LINE,
            "it is too long: at most {} m",
            fit::MAX_LINE / 40
        );
        let corners: Vec<usize> = match &j["corners"] {
            serde_json::Value::Null => Vec::new(),
            v => serde_json::from_value(v.clone()).context("corners is a list of its points' numbers")?,
        };
        let inner = if closed { 0..points.len() } else { 1..points.len() - 1 };
        ensure!(
            corners.windows(2).all(|w| w[0] < w[1]) && corners.iter().all(|k| inner.contains(k)),
            "its corners are numbers of its points, in order, and not of its ends"
        );
        let pointed = match &j["cap"] {
            serde_json::Value::Null => false,
            v => match v.as_str() {
                Some("broad") => false,
                Some("pointed") => true,
                _ => bail!("cap is {v}, not broad or pointed"),
            },
        };
        let style = match &j["style"] {
            serde_json::Value::Null => Style::Coursed,
            v => v.as_str().and_then(Style::of).with_context(|| {
                format!("style is {v}, not coursed, rough, rail, picket, wattle, zigzag, buck, iron, palisade, hedge or deadhedge")
            })?,
        };
        let height = match &j["height"] {
            serde_json::Value::Null if style == Style::Palisade => PALISADE_USUAL,
            serde_json::Value::Null => HEIGHT_USUAL,
            v => v.as_f64().with_context(|| format!("height is {v}, not a number of metres"))? as f32,
        };
        let most = match style {
            Style::Hedge | Style::Iron => TALL_MOST,
            Style::Palisade => PALISADE_MOST,
            _ => *HEIGHT.end(),
        };
        let base = match &j["base"] {
            serde_json::Value::Null => false,
            v => v.as_bool().with_context(|| format!("base is {v}, not true or false"))? && style == Style::Iron,
        };
        let least = if base { plinth::WITH_FENCE } else { *HEIGHT.start() };
        ensure!((least..=most).contains(&height), "its height is {height}, not {least} to {most} m");
        let seed = match &j["seed"] {
            serde_json::Value::Null => 1,
            v => v.as_u64().and_then(|v| u32::try_from(v).ok()).with_context(|| format!("seed is {v}, not a whole number"))?,
        };
        let id = match &j["id"] {
            serde_json::Value::Null => 0,
            v => v.as_u64().and_then(|v| u32::try_from(v).ok()).with_context(|| format!("id is {v}, not a whole number"))?,
        };
        let share = |name: &str| -> Result<f32> {
            let v = match &j[name] {
                serde_json::Value::Null => 0.0,
                v => v.as_f64().with_context(|| format!("{name} is {v}, not a number"))? as f32,
            };
            ensure!((0.0..=1.0).contains(&v), "{name} is 0 to 1");
            Ok(v)
        };
        let (wear, moss, soil, weeds, ivy) = (share("wear")?, share("moss")?, share("soil")?, share("weeds")?, share("ivy")?);
        let textures: Vec<String> = match &j["textures"] {
            serde_json::Value::Null => Vec::new(),
            v => serde_json::from_value(v.clone()).with_context(|| format!("textures is {v}, not a list of textures' names"))?,
        };
        ensure!(textures.len() <= 3, "it has {} textures, not up to 3", textures.len());
        for t in &textures {
            ensure!(
                (1..=16).contains(&t.len()) && t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
                "{t:?} is not a texture's name (up to 16 letters, digits and _)"
            );
        }
        let textures = textures.iter().map(|t| t.to_ascii_lowercase()).collect();
        let brightness = match &j["brightness"] {
            serde_json::Value::Null => 1.0,
            v => v.as_f64().with_context(|| format!("brightness is {v}, not a number"))? as f32,
        };
        ensure!(BRIGHTNESS.contains(&brightness), "its brightness is {brightness}, not {} to {}", BRIGHTNESS.start(), BRIGHTNESS.end());
        let gates = gate::gates_of(&j["gates"])?;
        // (One that can't be built still opens: the export leaves it out and says why.)
        Ok(Wall {
            id,
            points,
            closed,
            corners,
            height,
            pointed,
            style,
            base,
            wear,
            moss,
            soil,
            weeds,
            ivy,
            textures,
            brightness,
            seed,
            gates,
        })
    }

    /// Those of its own textures this install doesn't have (an area from another one may name a hak's): it is then built of its
    /// style's.
    pub fn missing(&self) -> Vec<&str> {
        let Some(game) = crate::models::game().ok().filter(|_| !self.textures.is_empty()) else { return Vec::new() };
        let names = crate::models::texture_names(game);
        self.textures.iter().map(String::as_str).filter(|t| names.binary_search_by(|n| n.as_str().cmp(t)).is_err()).collect()
    }

    /// What it is made of: its own textures, or its style's. Of two the first is on more of it; three are shared out as its
    /// style's are. A hedge's are its leaves, then its inside.
    fn looks(&self) -> Looks<'_> {
        let own = match self.style {
            Style::Coursed => STONES,
            Style::Rough => ROUGH,
            Style::Hedge => hedge::LEAVES,
            Style::DeadHedge => dead::BRUSH,
            Style::Iron => iron::IRON,
            _ => fence::WOOD,
        };
        let [first, rest @ ..] = &self.textures[..] else { return own };
        if !self.missing().is_empty() {
            return own;
        }
        match rest {
            [] if self.style == Style::Hedge => [(first, 1.0), own[1], own[2]],
            [] => [(first, 1.0), (first, 0.0), (first, 0.0)],
            [second] if self.style == Style::Hedge => [(first, 1.0), (second, 0.0), own[2]],
            [second] => [(first, 0.6), (second, 0.4), (first, 0.0)],
            [second, third, ..] => [(first, own[0].1), (second, own[1].1), (third, own[2].1)],
        }
    }

    /// Whether moss grows on it, or rust where it is iron.
    fn grown(&self) -> bool {
        match self.style {
            Style::Hedge => false,
            Style::Iron => self.wear > 0.0 || self.mossy_base(),
            _ => self.moss > 0.0,
        }
    }

    /// Whether moss grows on the low wall it stands on.
    fn mossy_base(&self) -> bool {
        self.base && self.moss > 0.0
    }

    /// How high (m) over the ground its fence starts.
    fn lift(&self) -> f64 {
        if self.base { plinth::HIGH } else { 0.0 }
    }

    /// How much brighter (percent) its textures are than their pictures; below 0, darker.
    fn tone(&self) -> i16 {
        ((self.brightness - 1.0) * 100.0).round() as i16
    }

    /// Its middle, from its first point at (0, 0): stones then come out the same wherever it is moved to.
    fn line(&self) -> Line {
        let [x, y] = self.points[0];
        let points: Vec<P2> = self.points.iter().map(|p| [f64::from(p[0]) - f64::from(x), f64::from(p[1]) - f64::from(y)]).collect();
        Line::sharp(&points, self.closed, &self.corners)
    }

    /// The triangles it blocks walking with (area metres): its stretches of wall and its gates' posts. (A gate that is shut blocks
    /// by itself, as any door.) A wall whose gates don't fit isn't built, and blocks nothing.
    pub fn footprint(&self) -> Vec<[[f32; 2]; 3]> {
        let line = self.line();
        let Ok((runs, seats)) = gate::cut(&line, &self.gates) else { return Vec::new() };
        let posts = seats.iter().flat_map(gate::Seat::blocks).map(|t| t.map(|p| self.in_area(p)));
        runs.iter().flat_map(Line::legs).flat_map(|leg| self.strip(&leg)).chain(posts).collect()
    }

    /// The points its middle runs through, curves and all (area metres).
    pub fn path(&self) -> Vec<[f32; 2]> {
        self.line().points.iter().map(|p| self.in_area(*p)).collect()
    }

    /// Point `p` of its line's own metres in the area's.
    fn in_area(&self, p: P2) -> [f32; 2] {
        let [x, y] = self.points[0].map(f64::from);
        [(p[0] + x) as f32, (p[1] + y) as f32]
    }

    /// The strip that `leg` of it blocks, to where it meets the next one's at a corner.
    fn strip(&self, leg: &Leg) -> Vec<[[f32; 2]; 3]> {
        let line = &leg.line;
        let n = (line.len / CORE_STEP).ceil().max(1.0) as usize;
        let mut points: Vec<P2> = (0..=n).map(|k| line.at(line.len * k as f64 / n as f64).0).collect();
        // (A straight run is one strip: a point nearly on the line between its neighbours goes.)
        let mut kept: Vec<P2> = Vec::new();
        for (k, p) in points.iter().enumerate() {
            let turns = kept.last().zip(points.get(k + 1)).is_none_or(|(a, b)| {
                let (u, v) = ([p[0] - a[0], p[1] - a[1]], [b[0] - p[0], b[1] - p[1]]);
                (u[0] * v[1] - u[1] * v[0]).abs() > 0.005 * u[0].hypot(u[1]) * v[0].hypot(v[1])
            });
            if turns {
                kept.push(*p);
            }
        }
        points = kept;
        let half = self.style.blocks();
        let last = points.len() - 2;
        points
            .windows(2)
            .enumerate()
            .flat_map(|(k, w)| {
                let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
                let len = d[0].hypot(d[1]).max(1e-9);
                let n = [-d[1] / len * half, d[0] / len * half];
                let at = |end: usize, s: f64| {
                    let corner = leg.ends[end].filter(|_| k == if end == 0 { 0 } else { last });
                    let way = [d[0] / len, d[1] / len];
                    let by = corner.map_or([s * n[0], s * n[1]], |c| corner::miter(way, c, end, s * half));
                    self.in_area(fit::add(w[end], by))
                };
                let [l, r, s, t] = [at(0, 1.0), at(0, -1.0), at(1, 1.0), at(1, -1.0)];
                [[l, r, t], [l, t, s]]
            })
            .collect()
    }
}

/// The ground's height at an area point; None where there is none (a chasm).
pub type Ground<'a> = dyn Fn(f32, f32) -> Option<f32> + 'a;

/// A wall as laid: its stretches between gates, each with its legs from corner to corner and their stones (a rough one's are made on
/// the ground), and its gates' places.
type Laid = Arc<(Vec<(Line, Vec<(Leg, Vec<Stone>)>)>, Vec<gate::Seat>)>;

/// The stones of `w`. Laying them takes far longer than setting them on the ground, and only a wall's line, gates, coping and
/// seed change them, so the last [`KEEP`] walls' are kept: moving the ground or the height under a wall lays nothing again.
fn laid(w: &Wall) -> Result<Laid> {
    type Shape = (Vec<[u32; 2]>, Vec<usize>, [bool; 2], Style, u32, Vec<(u32, GateKind)>);
    const KEEP: usize = 64;
    static LAID: Mutex<Vec<(Shape, Laid)>> = Mutex::new(Vec::new());
    let [x, y] = w.points[0];
    // (By its shape to a hundredth of a millimetre: a wall moved keeps its stones.)
    let place = |v: f32, o: f32| (((f64::from(v) - f64::from(o)) * 1e5).round() / 1e5) as f32;
    let shape: Shape = (
        w.points.iter().map(|p| [place(p[0], x).to_bits(), place(p[1], y).to_bits()]).collect(),
        w.corners.clone(),
        [w.closed, w.pointed],
        w.style,
        w.seed,
        w.gates.iter().map(|g| (g.at.to_bits(), g.kind)).collect(),
    );
    let lock = || LAID.lock().unwrap_or_else(PoisonError::into_inner);
    {
        let mut kept = lock();
        if let Some(k) = kept.iter().position(|(s, _)| *s == shape) {
            // (The last used at the end: the first goes.)
            let hit = kept.remove(k);
            let out = hit.1.clone();
            kept.push(hit);
            return Ok(out);
        }
    }
    let line = w.line();
    let no = |why: fit::Refusal| anyhow::anyhow!("the wall can't be built: {why}");
    if let Some(why) = fit::refusal(&line) {
        return Err(no(why));
    }
    let (runs, seats) = gate::cut(&line, &w.gates)?;
    let mut stretches = Vec::new();
    let mut k = 0;
    for run in runs {
        if let Some(why) = fit::refusal(&run) {
            return Err(no(why));
        }
        let mut legs = Vec::new();
        for leg in if w.style == Style::Coursed { run.legs() } else { Vec::new() } {
            let stones = fit::lay_leg(&leg.line, leg.ends, stretch_seed(w.seed, k), w.seed, w.pointed).map_err(no)?;
            legs.push((leg, stones));
            k += 1;
        }
        stretches.push((run, legs));
    }
    let out: Laid = Arc::new((stretches, seats));
    let mut kept = lock();
    if kept.len() >= KEEP {
        kept.remove(0);
    }
    kept.push((shape, out.clone()));
    Ok(out)
}

/// The seed of stretch `k` of a wall with `seed`: the first keeps it, so a wall's stones before its first gate stay as they were.
fn stretch_seed(seed: u32, k: u32) -> u32 {
    seed.wrapping_add(k.wrapping_mul(0x9E37_79B1))
}

/// A triangle's positions, texture coordinates and normals.
pub(crate) type Tri = ([[f64; 3]; 3], [[f64; 2]; 3], [[f64; 3]; 3]);

/// A part of a wall's triangles by texture ([`STONES`], then [`CORE`]).
#[derive(Default)]
struct Part([Vec<Tri>; 4]);

/// Wall `w`'s model in area metres, on `ground`, in parts along it ([`PART`]). Their footprints are empty: [`Wall::footprint`] is
/// the whole wall's. `others` are the area's other walls, each with whether it comes after `w` in its list: `w` is cut off where it
/// joins one.
pub fn model<'a>(w: &Wall, others: impl Iterator<Item = (&'a Wall, bool)>, ground: &Ground<'_>) -> Result<Vec<Flat>> {
    let laid = laid(w)?;
    let (runs, seats) = &*laid;
    let others: Vec<(&Wall, bool)> = others.collect();
    let joints = if w.wear > 0.0 || w.base { join::joints(w, others.iter().map(|o| o.0)) } else { Vec::new() };
    let looks = w.looks();
    let ctx = Build { w, looks, bodies: join::cutters(w, others.into_iter()), ground };
    let mut out: Vec<Flat> = Vec::new();
    let mut twigs: Vec<Flat> = Vec::new();
    let mut k = 0;
    for (run, legs) in runs {
        let worn = Wear::of(w, run, stretch_seed(w.seed, k), &joints);
        let seed = stretch_seed(w.seed, k);
        match w.style {
            Style::Coursed => out.extend(ctx.rubble(run, &worn)),
            Style::Rough => out.extend(ctx.rough(run, seed, &worn)),
            Style::Hedge => out.extend(ctx.hedge(run, seed, &worn)),
            Style::DeadHedge => {
                let [brush, bare] = ctx.dead(run, seed, &worn);
                out.extend(brush);
                twigs.extend(bare);
            }
            _ => out.extend(ctx.fence(run, seed, &worn, seats, &joints)),
        }
        k += u32::from(w.style != Style::Coursed);
        for (leg, stones) in legs {
            out.extend(ctx.leg(leg, stones, &worn));
            k += 1;
        }
        out.extend(ctx.corners(legs));
    }
    let iron = w.style == Style::Iron;
    if iron && w.wear > 0.0 {
        for f in &mut out {
            f.moss = iron::rust(w, f, ground);
        }
    }
    // (An iron fence's gates hang on stone, which isn't painted with it but ages as it does, as the low wall under it.)
    let mut pillars: Vec<Flat> = seats.iter().filter_map(|s| s.posts(w, &looks, ground)).collect();
    if w.base {
        for (k, (run, _)) in runs.iter().enumerate() {
            pillars.extend(ctx.plinth(run, stretch_seed(w.seed, k as u32)));
        }
    }
    if iron && w.grown() {
        for f in &mut pillars {
            f.moss = plinth::aged(w, f, ground);
        }
    }
    if iron && w.wear > 0.0 {
        for f in &mut pillars {
            f.tones = vec![plinth::tone(w.wear); f.mesh.groups.len()];
        }
    }
    if !iron {
        out.append(&mut pillars);
    }
    if w.tone() != 0 {
        for f in out.iter_mut().chain(&mut twigs) {
            f.tones = vec![w.tone(); f.mesh.groups.len()];
        }
    }
    out.append(&mut pillars);
    if w.grown() && !iron {
        for f in &mut out {
            f.moss = wear::moss(w, w.moss, f, ground);
        }
    }
    if w.soil > 0.0 && w.style != Style::Hedge {
        for f in &mut out {
            f.soil = foot::stain(w, f, ground);
        }
    }
    // (Neither moss nor soil on a cut-out picture.)
    out.extend(twigs);
    if w.ivy > 0.0 && !matches!(w.style, Style::Hedge | Style::DeadHedge) {
        for (k, (run, _)) in runs.iter().enumerate() {
            let seed = stretch_seed(w.seed, k as u32);
            out.extend(ctx.ivy(run, seed, &Wear::of(w, run, seed, &joints)));
        }
    }
    if w.weeds > 0.0 {
        for (k, (run, _)) in runs.iter().enumerate() {
            out.extend(ctx.weeds(run, stretch_seed(w.seed, k as u32)));
        }
    }
    Ok(out)
}

/// A wall being built on the ground, and the walls it is cut off by.
struct Build<'a> {
    w: &'a Wall,
    looks: Looks<'a>,
    bodies: Vec<join::Body>,
    ground: &'a Ground<'a>,
}

/// The one of `looks` that a number from 0 to 1 picks.
fn pick(looks: &Looks<'_>, look: f64) -> usize {
    let mut upto = 0.0;
    let at = looks.iter().position(|(_, share)| {
        upto += share;
        look < upto
    });
    at.unwrap_or(0)
}

impl Build<'_> {
    /// The ground's height at a point of the wall's line's own metres.
    fn height(&self, x: f64, y: f64) -> Option<f64> {
        let [ox, oy] = self.w.points[0].map(f64::from);
        (self.ground)((x + ox) as f32, (y + oy) as f32).map(f64::from)
    }

    /// How deep the wall's foot is: the original's 1.83 m wall is sunk until its height of it shows.
    fn sunk(&self) -> f64 {
        fit::CROWN - f64::from(self.w.height)
    }

    /// A triangle in the area's metres; None when all of it is under the ground there.
    fn seen(&self, (p, uv, n): Tri) -> Option<Tri> {
        let [ox, oy] = self.w.points[0].map(f64::from);
        let buried = p.iter().all(|c| self.height(c[0], c[1]).is_some_and(|g| c[2] < g - BURIED));
        (!buried).then(|| (p.map(|c| [c[0] + ox, c[1] + oy, c[2]]), uv.map(|c| c.map(|v| v / REPEAT)), n))
    }

    /// Puts what of a triangle is outside the walls it joins in `part`.
    fn add(&self, part: &mut Part, texture: usize, t: Tri) {
        if let Some(t) = self.seen(t) {
            join::trim(t, &self.bodies, self.ground, &mut |t| part.0[texture].push(t));
        }
    }

    /// The parts `line` is cut into, and which of them is `s` metres along it.
    fn parts(line: &Line) -> (Vec<Part>, impl Fn(f64) -> usize) {
        Self::parts_of(line, PART)
    }

    /// The same, each `long` metres.
    fn parts_of(line: &Line, long: f64) -> (Vec<Part>, impl Fn(f64) -> usize) {
        let (n, len) = ((line.len / long).ceil().max(1.0) as usize, line.len);
        ((0..n).map(|_| Part::default()).collect(), move |s: f64| ((s / len * n as f64) as usize).min(n - 1))
    }

    /// Stretch `line` of a rough wall.
    fn rough(&self, line: &Line, seed: u32, worn: &Wear) -> Vec<Flat> {
        let (parts, part) = Self::parts(line);
        let parts = std::cell::RefCell::new(parts);
        let [ox, oy] = self.w.points[0].map(f64::from);
        let under = |p: P2| self.height(p[0], p[1]);
        let held = |p: P2, up: f64| join::held(&self.bodies, [p[0] + ox, p[1] + oy], up);
        let mut add = |s: f64, look: Option<f64>, t: Tri| {
            self.add(&mut parts.borrow_mut()[part(s)], look.map_or(STONES.len(), |l| pick(&self.looks, l)), t);
        };
        // (Loose rocks are whole or not there: one cut through shows.)
        let mut loose = |s: f64, look: f64, t: Tri| parts.borrow_mut()[part(s)].0[pick(&self.looks, look)].extend(self.seen(t));
        rough::build(line, f64::from(self.w.height), seed, worn, &under, &held, &mut add, &mut loose);
        flats(parts.into_inner(), &self.looks)
    }

    /// Stretch `line` of a fence, `seats` the wall's gates and `joints` where others meet it.
    fn fence(&self, line: &Line, seed: u32, worn: &Wear, seats: &[gate::Seat], joints: &[P2]) -> Vec<Flat> {
        // (A tall one's parts are shorter, to stay too low to fade.)
        let (mut parts, part) = Self::parts_of(line, if self.w.height > *HEIGHT.end() { PART / 2.0 } else { PART });
        let [ox, oy] = self.w.points[0].map(f64::from);
        let last = line.points.len() - 1;
        let hung = [line.points[0], line.points[last]].map(|p| !line.closed && seats.iter().any(|s| s.has_post_by(p)));
        let met = [line.points[0], line.points[last]].map(|p| joints.iter().any(|j| (j[0] - p[0]).hypot(j[1] - p[1]) < 0.5));
        let lift = self.w.lift();
        let site = fence::Site {
            line,
            height: f64::from(self.w.height) - lift,
            lift,
            seed,
            wear: f64::from(self.w.wear),
            worn,
            hung,
            met,
            ground: &|p| Some(self.height(p[0], p[1])? + lift),
            held: &|p| join::held(&self.bodies, [p[0] + ox, p[1] + oy], lift),
        };
        fence::build(&site, self.w.style, &mut |s, look, t| self.add(&mut parts[part(s)], pick(&self.looks, look), t));
        flats(parts, &self.looks)
    }

    /// The low wall under stretch `line` of an iron fence.
    fn plinth(&self, line: &Line, seed: u32) -> Vec<Flat> {
        let (mut parts, part) = Self::parts(line);
        for leg in line.legs() {
            plinth::build(&leg, line.closed, seed, f64::from(self.w.wear), &|p| self.height(p[0], p[1]), &mut |s, look, t| {
                self.add(&mut parts[part(s)], look.map_or(3, |l| plinth::of(l, f64::from(self.w.wear))), t);
            });
        }
        flats(parts, &plinth::DRESSED)
    }

    /// Stretch `line` of a hedge.
    fn hedge(&self, line: &Line, seed: u32, worn: &Wear) -> Vec<Flat> {
        // (A tall one's parts are shorter, to stay too low to fade.)
        let (mut parts, part) = Self::parts_of(line, PART / 2.0);
        let [ox, oy] = self.w.points[0].map(f64::from);
        let site = hedge::Site {
            legs: &line.legs(),
            closed: line.closed,
            height: f64::from(self.w.height),
            seed,
            wear: f64::from(self.w.wear),
            worn,
            ground: &|p| self.height(p[0], p[1]),
            held: &|p, up| join::held(&self.bodies, [p[0] + ox, p[1] + oy], up),
        };
        hedge::build(&site, REPEAT, &mut |s, texture, t| self.add(&mut parts[part(s)], texture, t));
        flats(parts, &self.looks)
    }

    /// Stretch `line` of a dead hedge: its branches, and its twigs.
    fn dead(&self, line: &Line, seed: u32, worn: &Wear) -> [Vec<Flat>; 2] {
        let (parts, part) = Self::parts(line);
        let parts = [parts, Self::parts(line).0].map(std::cell::RefCell::new);
        let [ox, oy] = self.w.points[0].map(f64::from);
        let site = hedge::Site {
            legs: &line.legs(),
            closed: line.closed,
            height: f64::from(self.w.height),
            seed,
            wear: f64::from(self.w.wear),
            worn,
            ground: &|p| self.height(p[0], p[1]),
            held: &|p, up| join::held(&self.bodies, [p[0] + ox, p[1] + oy], up),
        };
        let mut brush = |s: f64, look: Option<f64>, t: Tri| {
            self.add(&mut parts[0].borrow_mut()[part(s)], look.map_or(0, |l| pick(&self.looks, l)), t);
        };
        let mut twig = |s: f64, look: Option<f64>, t: Tri| {
            self.add(&mut parts[1].borrow_mut()[part(s)], look.map_or(2, |l| pick(&dead::SPRAYS, l)), t);
        };
        dead::build(&site, REPEAT, &mut brush, &mut twig);
        let [brush, twigs] = parts.map(std::cell::RefCell::into_inner);
        [flats(brush, &self.looks), flats(twigs, &dead::SPRAYS)]
    }

    /// The ivy on stretch `line`.
    fn ivy(&self, line: &Line, seed: u32, worn: &Wear) -> Vec<Flat> {
        let (mut parts, part) = Self::parts(line);
        let [ox, oy] = self.w.points[0].map(f64::from);
        let site = ivy::Site {
            w: self.w,
            legs: &line.legs(),
            seed,
            worn,
            ground: &|p| self.height(p[0], p[1]),
            held: &|p, up| join::held(&self.bodies, [p[0] + ox, p[1] + oy], up),
        };
        ivy::build(&site, &mut |s, texture, t| parts[part(s)].0[texture].extend(self.seen(t)));
        flats(parts, &ivy::IVY)
    }

    /// The weeds along stretch `line`.
    fn weeds(&self, line: &Line, seed: u32) -> Vec<Flat> {
        let (mut parts, part) = Self::parts(line);
        let [ox, oy] = self.w.points[0].map(f64::from);
        let held = |p: P2| join::held(&self.bodies, [p[0] + ox, p[1] + oy], 0.0);
        foot::weeds(self.w, line, seed, &|p| self.height(p[0], p[1]), &held, &mut |s, t| parts[part(s)].0[0].extend(self.seen(t)));
        flats(parts, &[foot::WEEDS[0]; 3])
    }

    /// The stones that came off coursed stretch `line`.
    fn rubble(&self, line: &Line, worn: &Wear) -> Vec<Flat> {
        let (mut parts, part) = Self::parts(line);
        let [ox, oy] = self.w.points[0].map(f64::from);
        let top = |s: f64| fit::profile(fit::BED, self.w.pointed) - worn.drop(s) - self.sunk();
        let held = |p: P2, up: f64| join::held(&self.bodies, [p[0] + ox, p[1] + oy], up);
        worn.rubble(line, 6, &top, &|p| self.height(p[0], p[1]), &held, &mut |s, look, t| {
            parts[part(s)].0[pick(&self.looks, look)].extend(self.seen(t));
        });
        flats(parts, &self.looks)
    }

    /// The cornerstones and coping of a coursed stretch's corners, between its `legs`.
    fn corners(&self, legs: &[(Leg, Vec<Stone>)]) -> Vec<Flat> {
        let mut parts = Vec::new();
        for (k, (leg, _)) in legs.iter().enumerate() {
            let Some(corner) = leg.ends[1] else { continue };
            let next = &legs[(k + 1) % legs.len()].0.line;
            let last = leg.line.points.len() - 1;
            let turn = corner::Turn { at: leg.line.points[last], ways: [leg.line.dirs[last], next.dirs[0]], corner };
            let foot = |k: usize, by: f64| {
                let (p, _) = if k == 0 { leg.line.at(leg.line.len + by) } else { next.at(by) };
                Some(self.height(p[0], p[1])? - self.sunk())
            };
            let mut part = Part::default();
            corner::build(&turn, self.w.seed, self.w.pointed, &foot, &mut |look, t| self.add(&mut part, pick(&self.looks, look), t));
            parts.push(part);
        }
        flats(parts, &self.looks)
    }

    /// `leg` of a coursed wall, of `stones`.
    fn leg(&self, leg: &Leg, stones: &[Stone], worn: &Wear) -> Vec<Flat> {
        let (w, line, sunk) = (self.w, &leg.line, self.sunk());
        let height = |x: f64, y: f64| self.height(x, y);
        let (mut parts, part) = Self::parts(line);
        let spots = Spots::of(line);
        let mut add = |k: usize, texture: usize, t: Tri| self.add(&mut parts[k], texture, t);
        let bed = Bed::of(line, &height);
        for (k, s) in stones.iter().enumerate() {
            // Every corner stands on the ground under the wall's middle beside it, both faces and the coping alike: the courses run
            // with a slope and still meet, where stones kept level would step apart.
            let along = spots.along(s.middle());
            let lost = match s.kind {
                Kind::Cap => worn.gone(leg.from + along, &format!("{:.2}", leg.from + along)),
                _ => Some(worn.drop(leg.from + along)).is_some_and(|d| d > 0.0 && s.z1 > fit::BED - d + 0.015),
            };
            if lost {
                continue;
            }
            let (mid, way) = line.at(along);
            let under = |by: f64| bed.at(along + by);
            let Some(g) = under(0.0) else { continue };
            let slope = under(SLOPE_STEP).zip(under(-SLOPE_STEP)).map_or(0.0, |(a, b)| (a - b) / (2.0 * SLOPE_STEP));
            let leans = matches!(s.kind, Kind::Face | Kind::Tall);
            let nudge = if leans { s.nudge } else { 0.0 };
            let (sin, cos) = (s.t[1], s.t[0]);
            let l = left(s.t);
            let sign = if l[0] * s.inward[0] + l[1] * s.inward[1] > 0.0 { 1.0 } else { -1.0 };
            let h = s.z1 - s.z0;
            let place = |p: [f64; 3]| {
                let y = sign * (p[1] + if leans { fit::LEAN * (p[2] - h / 2.0) } else { 0.0 });
                let at = [s.a[0] + s.inward[0] * nudge + cos * p[0] - sin * y, s.a[1] + s.inward[1] * nudge + sin * p[0] + cos * y];
                let g = under((at[0] - mid[0]) * way[0] + (at[1] - mid[1]) * way[1]).unwrap_or(g);
                [at[0], at[1], g - sunk + fit::profile(s.z0 + p[2], w.pointed)]
            };
            for (look, tris) in stone::shape(s, w.pointed) {
                let texture = pick(&self.looks, look);
                // Each stone from its own piece of the texture.
                let from = [look * 7.0, k as f64 * 0.618_034].map(|v| v.fract() * REPEAT);
                for t in tris {
                    let uv = t.uv.map(|u| [u[0] + from[0], u[1] + from[1]]);
                    let n = t.n.map(|n| {
                        let lean = slope * n[2];
                        [cos * n[0] - sin * sign * n[1] - lean * way[0], sin * n[0] + cos * sign * n[1] - lean * way[1], n[2]]
                    });
                    let p = t.p.map(place);
                    add(
                        part(along),
                        texture,
                        if sign > 0.0 { ([p[0], p[2], p[1]], [uv[0], uv[2], uv[1]], [n[0], n[2], n[1]]) } else { (p, uv, n) },
                    );
                }
            }
        }
        core(leg, w.pointed, &height, sunk, worn, &mut |s, t| add(part(s), STONES.len(), t));
        flats(parts, &self.looks)
    }
}

/// The parts that have anything in them, textured with `looks`.
fn flats(parts: Vec<Part>, looks: &Looks<'_>) -> Vec<Flat> {
    parts.into_iter().map(|p| p.flat(looks)).filter(|f| !f.mesh.positions.is_empty()).collect()
}

/// The direction triangle `p` looks in, as long as twice its area.
fn across(p: [[f64; 3]; 3]) -> [f64; 3] {
    let (u, v) = ([0, 1, 2].map(|k| p[1][k] - p[0][k]), [0, 1, 2].map(|k| p[2][k] - p[0][k]));
    [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
}

/// The packed small stuff between a wall's faces, seen only through its joints: one strip along it, following the ground.
fn core(leg: &Leg, pointed: bool, height: &dyn Fn(f64, f64) -> Option<f64>, sunk: f64, worn: &Wear, add: &mut dyn FnMut(f64, Tri)) {
    let line = &leg.line;
    // (Finer where it is worn: its top follows the notches.)
    let n = (line.len / if worn.whole() { CORE_STEP } else { CORE_STEP / 2.0 }).ceil().max(1.0) as usize;
    let bed = fit::profile(fit::BED, pointed);
    // How high and how far from the middle its section's corners are, up one side: right behind the stones' backs.
    let half = |z: f64| fit::FOOT_THICK / 2.0 - fit::LEAN * z.max(0.0) - 0.082;
    let up = [(-CORE_FOOT, half(0.0)), (bed / 2.0, half(bed / 2.0)), (bed - 0.05, half(bed)), (bed + 0.10, half(bed) - 0.02)];
    let column = |k: usize| {
        // (An open end stays behind its end stones; one at a corner meets the next leg's.)
        let back = leg.ends.map(|c| if line.closed || c.is_some() { 0.0 } else { 0.04 });
        let s = (line.len * k as f64 / n as f64).clamp(back[0], line.len - back[1]);
        let corner = if k == 0 { leg.ends[0].map(|c| (0, c)) } else { leg.ends[1].filter(|_| k == n).map(|c| (1, c)) };
        let (p, t) = line.at(s);
        let g = height(p[0], p[1])?;
        let l = corner.map_or(left(t), |(end, c)| corner::miter(t, c, end, 1.0));
        let low = [-0.15, 0.0, 0.15].map(|by| worn.drop(leg.from + s + by)).into_iter().fold(0.0, f64::max);
        // (Worn, it is no higher than the coping's bed: where a coping stone is gone it would stick up.)
        let top = if worn.whole() { f64::MAX } else { bed - 0.01 - if low > 0.0 { low + 0.02 } else { 0.0 } };
        let up = up.map(|(z, d)| if z > top { (top, half(top)) } else { (z, d) });
        let side = |sign: f64| up.map(|(z, d)| [p[0] + l[0] * sign * d, p[1] + l[1] * sign * d, g - sunk + z]);
        Some((s, side(1.0), side(-1.0)))
    };
    let mut quad = |s: f64, q: [[f64; 3]; 4], flat: bool| {
        // (Its top runs across the wall, not up it: by height alone its texture would smear into streaks.)
        let deep = if flat { (q[3][0] - q[0][0]).hypot(q[3][1] - q[0][1]) } else { 0.0 };
        let uv = [[s, q[0][2]], [s + CORE_STEP, q[1][2]], [s + CORE_STEP, q[2][2] + deep], [s, q[3][2] + deep]];
        let n = across([q[0], q[1], q[2]]);
        add(s, ([q[0], q[1], q[2]], [uv[0], uv[1], uv[2]], [n; 3]));
        add(s, ([q[0], q[2], q[3]], [uv[0], uv[2], uv[3]], [n; 3]));
    };
    let columns: Vec<_> = (0..=n).map(column).collect();
    for w in columns.windows(2) {
        let [Some((s, l0, r0)), Some((_, l1, r1))] = w else { continue };
        for k in 0..up.len() - 1 {
            quad(*s, [l1[k], l0[k], l0[k + 1], l1[k + 1]], false);
            quad(*s, [r0[k], r1[k], r1[k + 1], r0[k + 1]], false);
        }
        let k = up.len() - 1;
        quad(*s, [r0[k], r1[k], l1[k], l0[k]], true);
    }
    if !line.closed {
        for (c, first) in [(&columns[0], true), (&columns[n], false)] {
            if leg.ends[usize::from(!first)].is_some() {
                continue;
            }
            let Some((s, l, r)) = c else { continue };
            for k in 0..up.len() - 1 {
                let q = if first { [l[k], r[k], r[k + 1], l[k + 1]] } else { [r[k], l[k], l[k + 1], r[k + 1]] };
                quad(*s, q, false);
            }
        }
    }
}

/// The ground along a line, measured once: a wall has thousands of corners a metre.
struct Bed<'a> {
    line: &'a Line,
    heights: Vec<Option<f64>>,
}

impl<'a> Bed<'a> {
    fn of(line: &'a Line, height: &dyn Fn(f64, f64) -> Option<f64>) -> Bed<'a> {
        Bed { line, heights: line.points.iter().map(|p| height(p[0], p[1])).collect() }
    }

    /// Its height `s` metres along: past where a ring closes, on round it.
    fn at(&self, s: f64) -> Option<f64> {
        let (line, h) = (self.line, &self.heights);
        let s = if line.closed { s.rem_euclid(line.len) } else { s.clamp(0.0, line.len) };
        let k = line.along.partition_point(|v| *v <= s).clamp(1, h.len() - 1);
        let (a, b) = (line.along[k - 1], line.along[k]);
        let q = if b > a { (s - a) / (b - a) } else { 0.0 };
        Some(h[k - 1]? * (1.0 - q) + h[k]? * q)
    }
}

/// Finds how far along a line a point beside it is: its points by [`Spots::CELL`].
struct Spots<'a> {
    line: &'a Line,
    cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
}

impl<'a> Spots<'a> {
    const CELL: f64 = 0.5;

    fn of(line: &'a Line) -> Spots<'a> {
        let mut cells: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
        for (k, p) in line.points.iter().enumerate() {
            cells.entry(Self::cell(*p)).or_default().push(k);
        }
        Spots { line, cells }
    }

    fn cell(p: P2) -> (i64, i64) {
        ((p[0] / Self::CELL).floor() as i64, (p[1] / Self::CELL).floor() as i64)
    }

    fn along(&self, p: P2) -> f64 {
        let (cx, cy) = Self::cell(p);
        let far = |k: usize| (self.line.points[k][0] - p[0]).hypot(self.line.points[k][1] - p[1]);
        let near = (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y))).filter_map(|c| self.cells.get(&c)).flatten();
        let nearest = near.copied().min_by(|a, b| far(*a).total_cmp(&far(*b)));
        // (Nothing of a wall is further from its middle than a cell, but a caller's point may be.)
        nearest.or_else(|| (0..self.line.points.len()).min_by(|a, b| far(*a).total_cmp(&far(*b)))).map_or(0.0, |k| self.line.along[k])
    }
}

impl Part {
    fn flat(self, looks: &Looks<'_>) -> Flat {
        let mut f = Flat::default();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (texture, tris) in looks.iter().map(|(t, _)| *t).chain([CORE]).zip(self.0) {
            let first = f.mesh.positions.len() / 3;
            for (p, uv, n) in tris {
                let long = |n: [f64; 3]| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                if long(across(p)) < 1e-9 {
                    continue;
                }
                for ((p, uv), n) in p.into_iter().zip(uv).zip(n) {
                    let len = long(n).max(1e-12);
                    // (To the millimetre and the like: the export writes them as text.)
                    let p = p.map(|v| ((v * 1e3).round() / 1e3) as f32);
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                    f.mesh.positions.push(p);
                    f.mesh.uvs.push(uv.map(|v| ((v * 1e3).round() / 1e3) as f32));
                    f.normals.push(n.map(|v| ((v / len * 1e2).round() / 1e2) as f32));
                }
            }
            let count = f.mesh.positions.len() / 3 - first;
            if count > 0 {
                f.mesh.groups.push((texture.to_string(), first, count));
                f.mesh.transparency.push(0);
            }
        }
        if !f.mesh.positions.is_empty() {
            (f.mesh.min, f.mesh.max) = (lo, hi);
        }
        f
    }
}

/// How far (m) to each side of a wall's middle the editor gives the ground's height for [`preview`].
const PREVIEW_SIDE: f64 = 0.5;

/// The model of the wall the editor shows (`GET /api/wall`): `j` is its area-file entry with `ground`, the ground's heights at even
/// steps along its middle (`[left, middle, right]`, 0.5 m to each side; null: a chasm), the editor's ground as it is now, not yet
/// saved. `others` are the walls it meets, each its area-file entry, with `later` for one after it in the area's list.
pub fn preview(j: &serde_json::Value) -> Result<Flat> {
    let w = Wall::of(j)?;
    let profile: Vec<[Option<f32>; 3]> =
        serde_json::from_value(j["ground"].clone()).context("ground is a list of [left, middle, right]")?;
    ensure!((2..=4096).contains(&profile.len()), "ground is its heights along it, 2 to 4096 of them");
    let others = walls_of(&j["others"])?;
    let later = |k: usize| j["others"][k]["later"].as_bool().unwrap_or(false);
    let line = w.line();
    let spots = Spots::of(&line);
    let [ox, oy] = w.points[0].map(f64::from);
    let ground = |x: f32, y: f32| -> Option<f32> {
        let p = [f64::from(x) - ox, f64::from(y) - oy];
        let s = spots.along(p);
        let (m, t) = line.at(s);
        let across = ((p[0] - m[0]) * -t[1] + (p[1] - m[1]) * t[0]) / PREVIEW_SIDE;
        let k = (s / line.len * (profile.len() - 1) as f64).clamp(0.0, (profile.len() - 1) as f64);
        let (i, u) = (k.floor() as usize, k.fract() as f32);
        let row = |r: &[Option<f32>; 3]| {
            let side = if across > 0.0 { r[0] } else { r[2] };
            Some(r[1]? + (side? - r[1]?) * (across.abs().min(1.5) as f32))
        };
        let (a, b) = (row(&profile[i]), row(&profile[(i + 1).min(profile.len() - 1)]));
        Some(a? + (b? - a?) * u)
    };
    let mut whole = Flat::default();
    type Group = ((String, i16), Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[f32; 3]>, Vec<f32>, Vec<[f32; 2]>);
    let mut groups: Vec<Group> = Vec::new();
    let gates = gate::hung(&w, &ground)?;
    let game = crate::models::game().ok();
    let drawn_by_us = |texture: &str| game.is_none_or(|g| crate::generator::shadeable(g, texture));
    for f in model(&w, others.iter().enumerate().map(|(k, o)| (o, later(k))), &ground)?.into_iter().chain(gates) {
        for (n, (texture, first, count)) in f.mesh.groups.iter().enumerate() {
            // (The game draws a texture with a material of its own as that says: neither moss nor brightness reaches it.)
            let ours = drawn_by_us(texture);
            let look = (texture.clone(), f.tones.get(n).copied().filter(|_| ours).unwrap_or(0));
            let k = groups.iter().position(|g| g.0 == look).unwrap_or_else(|| {
                groups.push((look, Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()));
                groups.len() - 1
            });
            groups[k].1.extend(&f.mesh.positions[3 * first..3 * (first + count)]);
            groups[k].2.extend(&f.mesh.uvs[3 * first..3 * (first + count)]);
            groups[k].3.extend(&f.normals[3 * first..3 * (first + count)]);
            if w.grown() {
                // (A gate's leaf has none.)
                let moss = f.moss.get(3 * first..3 * (first + count)).filter(|_| ours);
                groups[k].4.extend(moss.map_or_else(|| vec![0.0; 3 * count], <[f32]>::to_vec));
            }
            if w.soil > 0.0 && w.style != Style::Hedge {
                let soil = f.soil.get(3 * first..3 * (first + count)).filter(|_| ours);
                groups[k].5.extend(soil.map_or_else(|| vec![[0.0; 2]; 3 * count], <[[f32; 2]]>::to_vec));
            }
        }
        if whole.mesh.positions.is_empty() && whole.mesh.min == whole.mesh.max {
            (whole.mesh.min, whole.mesh.max) = (f.mesh.min, f.mesh.max);
        }
        for k in 0..3 {
            whole.mesh.min[k] = whole.mesh.min[k].min(f.mesh.min[k]);
            whole.mesh.max[k] = whole.mesh.max[k].max(f.mesh.max[k]);
        }
    }
    let toned = groups.iter().any(|g| g.0.1 != 0);
    for ((texture, tone), positions, uvs, normals, moss, soil) in groups {
        whole.tones.extend(toned.then_some(tone));
        whole.mesh.groups.push((texture, whole.mesh.positions.len() / 3, positions.len() / 3));
        whole.mesh.transparency.push(0);
        whole.mesh.positions.extend(positions);
        whole.mesh.uvs.extend(uvs);
        whole.normals.extend(normals);
        whole.moss.extend(moss);
        whole.soil.extend(soil);
    }
    whole.mesh.footprint = w.footprint();
    Ok(whole)
}

#[cfg(test)]
mod tests;
