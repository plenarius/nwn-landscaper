// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Painted terrain from the editor: a JSON header and a raw height grid.
//!
//! ```json
//! { "name": "riverbend", "tiles": 8, "spacing": 0.625,
//!   "width": 129, "height": 129, "data": "riverbend.f32" }
//! ```
//! `data` (relative to the JSON) holds `width * height` little-endian f32
//! heights in metres, row by row from the south edge (y = 0) to the north,
//! each row west (x = 0) to east. The grid covers the whole area
//! (`tiles * 10` m a side) including both edges.
//!
//! Painted textures, optional: `"materials": "riverbend.materials"` holds one byte a sample in the same order, an index into
//! `"palette": ["grassMedium", "dirt", ...]` (texture library ids).
//!
//! Blend, optional (soft paint's stage 2, with `materials`): `"blend": "riverbend.blend"` holds two bytes a sample in the same
//! order, a second palette index and its weight (0 to 255, its share of the sample); weight 0: no second texture, the paint is
//! smoothed at bake time (generator/soft.rs). An engine older than it ignores it.
//!
//! Water, optional: `"water": [{ "i": 40, "j": 12, "level": 6.5 }, ...]`, bodies of water each filled from a sample (i, j) to a level:
//! every sample joined to it (4-connected) through samples lower than the level is under water. The editor floods them the same
//! way. A sample under less than [`WET_DEPTH`] is dry ground to walk and paint ([`Heightmap::water_level`]), but the water's
//! surface is drawn over it too ([`Heightmap::surface_level`]), so the shore is where the ground comes up through it.
//!
//! Ground cover, optional: `"cover"`, painted pebbles, grass, weeds and flowers, one byte a sample in base64 (see `cover`).
//!
//! Chasms, optional: `"chasm": [[first, count], ...]`, runs of samples (indices in the order above) that drop away into a bottomless
//! chasm: each is lowered to [`CHASM_DEPTH`] under its rim (the nearest sample that is not in a chasm, see [`fit_chasm`]), nothing
//! walks there, and it is drawn fading to black. Water never fills a chasm.
//!
//! Tile lights, optional: `"lights": [[1, 30], ...]`, each tile's two main light colours (rows of `lightcolor.2da`, 0 to
//! [`MAX_LIGHT`], the game's `TILE_MAIN_LIGHT_COLOR_*`), a pair a tile, rows of tiles from the south, each west to east. They
//! become the `.are`'s `Tile_MainLight1` and `Tile_MainLight2`; without them every tile's lights are 0, black (off).
//!
//! Halo, optional: `"halo": 80`, how many samples of ground the grids carry beyond each side of the area (whole tiles, at most
//! [`MAX_HALO_TILES`]): a piece of a canvas carries its neighbours' ground, a single area the band sculpted around it. The height,
//! paint and chasm grids are then `width + 2 * halo` by `height + 2 * halo` samples, the area in their middle, and the chasm runs and
//! water bodies' samples count in that grid. Its ground is read for the area's normals, shade, chasm rims, ceilings and edge
//! scenery, and never built into tiles. Objects may stand on it (the neighbour's trees); things and entrances may not.
//! `"haloCuts": [true, false, false, false]` (a canvas's pieces) says which sides (i below 0, past the area, j below 0, past
//! it) are cuts, ground a player crosses onto: their edge scenery is drawn as sharp as the area.
//!
//! Bridges, optional: `"bridges": [{ "from": [16, 25], "to": [44, 25], "width": 4, "deck": 8, "style": "planks", "rails": true }]`,
//! decks (area metres) a creature walks over while others walk under them, for NWNX WalkLayers (generator/stack.rs). `from` and `to`
//! are the middles of its ends, on the ground it joins, and `via` (optional) the points between it bends through ([`Line`]);
//! `deck` its height, the ends ramping to it from the ground they meet
//! ([`Bridge::height_along`]), else a deck sloping straight from one end's ground to the other's. `style` (`planks`, `arch`, `rope`
//! or `kit:<id>`, a kit of the server's), `rails`, `arches` (a stone bridge's, side by side on piers; 1 when not given) and
//! `textures` ([`BridgeTextures`]), `turn` (its deck's texture laid the other way) and `surface` (its deck's surfacemat.2da row) say
//! how bridge.rs models it; planks with rails of the base game's textures when not given. A rope
//! bridge ignores `deck`: it hangs from one end's ground to the other's ([`Bridge::fit_rope`]). A kit's deck is level at `deck`,
//! else slopes straight from end to end, and is as wide as its pieces' walkable width; a kit the server doesn't have is built
//! as planks.
//!
//! Walls, optional: `"walls": [{ "points": [[12, 30], [25, 34], [41, 31]], "height": 1.2 }]`, dry-stone walls (wall.rs has the rest).
//!
//! Tag prefix, optional: `"tagPrefix": "rivl"`, what the tags the engine gives start with (entrance doors `<prefix>_ent<id>`,
//! object-mode placeables `<prefix>_p<id>`) in place of the area's name: a canvas's pieces share the canvas's, so a re-cut that moves
//! a door into another piece keeps its tag.

use crate::export_settings::DeepWater;
use std::path::Path;
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result, bail};

/// A cave entrance (see generator/entrance.rs): the middle of its mouth on the floor, the direction into the slope (radians from east,
/// anticlockwise), its width and depth (m) and its floor's height.
#[derive(Clone, Debug, PartialEq)]
pub struct Entrance {
    /// Its id in the area (1 and up): its door's tag is `<area>_ent<id>` (`generator::entrance::door_tag`). Given
    /// once, when the editor makes the entrance, and never reused in the area (see [`entrances_of`]), so taking an entrance
    /// out never renames the others' doors (transitions and scripts refer to them by tag).
    pub id: u32,
    /// The middle of its mouth, east (area metres).
    pub x: f32,
    /// The middle of its mouth, north (area metres).
    pub y: f32,
    /// The direction into the slope, radians anticlockwise from east.
    pub dir: f32,
    /// How wide its mouth is (m).
    pub width: f32,
    /// How far it goes into the slope (m).
    pub depth: f32,
    /// Its floor's height (m).
    pub floor: f32,
    /// The texture (library id) of its rock; unset: rockCliff.
    pub rock: Option<String>,
    /// The tag of the door it leads to (another entrance's, in the same module); unset: linked in the toolset, if at all.
    pub link: Option<String>,
    /// Where its door stands and faces when the toolset moved it (`door: {x, y, z, bearing}`, crate::roundtrip): kept there.
    pub door: Option<([f32; 3], f32)>,
    /// Its door was deleted in the toolset (`door: false`): the export makes none.
    pub no_door: bool,
    /// What it is (docs/DESIGN-entrances.md): a natural cave mouth unless the area file says otherwise.
    pub kind: crate::generator::entrance::Kind,
    /// Its opening's height over its floor (m).
    pub height: f32,
    /// What closes it: the door's look, or what chokes the mouth.
    pub closure: crate::generator::entrance::Closure,
    /// How it is reached.
    pub approach: crate::generator::entrance::Approach,
    /// How far its floor is over the ground before it (steps up) or under it (down, a sinkhole's depth), m.
    pub rise: f32,
    /// What stands round it.
    pub dressing: Vec<crate::generator::entrance::Dress>,
    /// Its parts' own textures, by part (generator::entrance::PARTS): the rest are the kind's.
    pub textures: Vec<(String, String)>,
    /// Its floor's walkmesh surface (a surfacemat.2da row); None: its kind's.
    pub surface: Option<u32>,
    /// The heights of the ground samples (column, row) its carving changed, as they were (`was`): the hill it was cut into.
    pub was: Arc<std::collections::HashMap<(i64, i64), f32>>,
}

/// An area no side of which is longer (m) has its bed told to diving scripts in cells of 1 m, a larger one of 2 m.
const DIVE_FINE: f32 = 160.0;

/// How a bridge is built (bridge.rs): what it is made of and what holds it up.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum BridgeStyle {
    /// A plank deck on timber beams, on pairs of posts where the ground is far enough below.
    #[default]
    Planks,
    /// A stone deck on a masonry arch springing from the banks.
    Arch,
    /// Slats on two ropes hung from posts at the banks' edges: on the straight line between its ends, but between `hang` (the
    /// edges, as fractions of its length) sagging `sag` metres under it at the middle ([`Bridge::fit_rope`] sets both).
    Rope { sag: f32, hang: [f32; 2] },
    /// A kit of three game placeables, `kit:<id>` in the area file (bridge.rs [`crate::bridge::Kit`]).
    Kit(Arc<crate::bridge::Kit>),
}

impl BridgeStyle {
    /// The style named `name` in an area file (`planks`, `arch`, `rope`, `kit:<id>` of a kit in [`crate::bridge::kits`]); None
    /// for any other. A rope's sag is 0 until [`Bridge::fit_rope`].
    pub fn of(name: &str) -> Option<BridgeStyle> {
        match name {
            "planks" => Some(BridgeStyle::Planks),
            "arch" => Some(BridgeStyle::Arch),
            "rope" => Some(BridgeStyle::Rope { sag: 0.0, hang: [0.0, 1.0] }),
            _ => {
                let id = name.strip_prefix("kit:")?;
                crate::bridge::kits().into_iter().find(|k| k.id == id).map(BridgeStyle::Kit)
            }
        }
    }
}

/// A bridge's middle line: a smooth curve from one end through its bends to the other, as points every [`LINE_STEP`] or less
/// (only its two ends when it has no bends: straight), with the distance along it to each.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    points: Vec<[f32; 2]>,
    along: Vec<f32>,
    /// Its bounds, west-south and east-north.
    lo: [f32; 2],
    hi: [f32; 2],
}

/// A bent bridge's middle line has a point at least this often (m).
const LINE_STEP: f32 = 0.5;

impl Line {
    /// The line from `from` through `via` to `to`: straight with no bends, else a centripetal Catmull-Rom curve through each
    /// (it never loops or overshoots between them).
    pub fn of(from: [f32; 2], via: &[[f32; 2]], to: [f32; 2]) -> Line {
        let knots: Vec<[f32; 2]> = std::iter::once(from).chain(via.iter().copied()).chain(std::iter::once(to)).collect();
        let mut points = vec![from];
        if via.is_empty() {
            points.push(to);
        } else {
            let n = knots.len();
            // Each end's tangent mirrors its neighbour: a phantom knot beyond it.
            let mirror = |a: [f32; 2], b: [f32; 2]| [2.0 * a[0] - b[0], 2.0 * a[1] - b[1]];
            let at = |i: isize| -> [f32; 2] {
                if i < 0 {
                    mirror(knots[0], knots[1])
                } else if i as usize >= n {
                    mirror(knots[n - 1], knots[n - 2])
                } else {
                    knots[i as usize]
                }
            };
            for i in 0..n - 1 {
                let [p0, p1, p2, p3] = [at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2)];
                let gap = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]).hypot(b[1] - a[1]).sqrt().max(1e-4);
                let (t1, t2, t3) = (gap(p0, p1), gap(p0, p1) + gap(p1, p2), gap(p0, p1) + gap(p1, p2) + gap(p2, p3));
                let steps = ((p2[0] - p1[0]).hypot(p2[1] - p1[1]) / LINE_STEP).ceil().max(1.0) as usize;
                for k in 1..=steps {
                    let t = t1 + (t2 - t1) * k as f32 / steps as f32;
                    let lerp = |a: [f32; 2], b: [f32; 2], ta: f32, tb: f32| {
                        let w = (t - ta) / (tb - ta);
                        [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w]
                    };
                    let (a1, a2, a3) = (lerp(p0, p1, 0.0, t1), lerp(p1, p2, t1, t2), lerp(p2, p3, t2, t3));
                    let (b1, b2) = (lerp(a1, a2, 0.0, t2), lerp(a2, a3, t1, t3));
                    points.push(if k == steps { p2 } else { lerp(b1, b2, t1, t2) });
                }
            }
        }
        let mut along = vec![0.0];
        for w in points.windows(2) {
            along.push(along.last().unwrap() + (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
        }
        let lo = points.iter().fold([f32::MAX; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
        let hi = points.iter().fold([f32::MIN; 2], |m, p| [m[0].max(p[0]), m[1].max(p[1])]);
        Line { points, along, lo, hi }
    }

    /// Its length (m).
    pub fn length(&self) -> f32 {
        *self.along.last().unwrap()
    }

    /// The piece `s` metres along that holds it, and how far into that piece (0 to 1; beyond either end, along its last piece).
    fn piece(&self, s: f32) -> (usize, f32) {
        let k = self.along.partition_point(|&a| a <= s).clamp(1, self.points.len() - 1) - 1;
        let len = (self.along[k + 1] - self.along[k]).max(1e-6);
        (k, (s - self.along[k]) / len)
    }

    /// The unit direction of piece `k`.
    fn heading(&self, k: usize) -> [f32; 2] {
        let (a, b) = (self.points[k], self.points[k + 1]);
        let l = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-6);
        [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
    }

    /// Its unit direction `s` metres along: turning smoothly from piece to piece (the mean of two pieces' at the point they
    /// share), so what is built across it has no gaps at the bends.
    pub fn tangent(&self, s: f32) -> [f32; 2] {
        let (k, w) = self.piece(s);
        let at_point = |i: usize| {
            let (a, b) = (self.heading(i.saturating_sub(1).min(self.points.len() - 2)), self.heading(i.min(self.points.len() - 2)));
            let m = [a[0] + b[0], a[1] + b[1]];
            let l = m[0].hypot(m[1]).max(1e-6);
            [m[0] / l, m[1] / l]
        };
        let (a, b) = (at_point(k), at_point(k + 1));
        let m = [a[0] + (b[0] - a[0]) * w.clamp(0.0, 1.0), a[1] + (b[1] - a[1]) * w.clamp(0.0, 1.0)];
        let l = m[0].hypot(m[1]).max(1e-6);
        [m[0] / l, m[1] / l]
    }

    /// The area point `s` metres along it and `t` across it (left of the way along positive).
    pub fn at(&self, s: f32, t: f32) -> [f32; 2] {
        let (k, w) = self.piece(s);
        let (a, b) = (self.points[k], self.points[k + 1]);
        let d = self.tangent(s);
        [a[0] + (b[0] - a[0]) * w - d[1] * t, a[1] + (b[1] - a[1]) * w + d[0] * t]
    }

    /// Area point (x, y) as metres along it (from its start; below 0 or past its length beyond its ends) and across it: from
    /// the nearest point of it.
    pub fn frame(&self, x: f32, y: f32) -> (f32, f32) {
        let last = self.points.len() - 2;
        let mut best = (f32::MAX, 0.0, 0.0);
        for k in 0..=last {
            let (a, d) = (self.points[k], self.heading(k));
            let len = self.along[k + 1] - self.along[k];
            let (px, py) = (x - a[0], y - a[1]);
            let raw = px * d[0] + py * d[1];
            let u = raw.clamp(if k == 0 { f32::MIN } else { 0.0 }, if k == last { f32::MAX } else { len });
            let (cx, cy) = (px - d[0] * u, py - d[1] * u);
            let dist = cx.hypot(cy);
            if dist < best.0 {
                best = (dist, self.along[k] + u, py * d[0] - px * d[1]);
            }
        }
        (best.1, best.2)
    }

    /// Whether (x, y) may be within `r` metres of it.
    pub fn near(&self, x: f32, y: f32, r: f32) -> bool {
        x >= self.lo[0] - r && x <= self.hi[0] + r && y >= self.lo[1] - r && y <= self.hi[1] + r
    }

    /// The tightest bend's radius (m): how far its middle may be from the inside of a bend before the deck folds. Infinite
    /// when straight.
    pub fn tightest(&self) -> f32 {
        let mut r = f32::INFINITY;
        for k in 1..self.points.len().saturating_sub(1) {
            let (a, b) = (self.heading(k - 1), self.heading(k));
            let turn = (a[0] * b[1] - a[1] * b[0]).abs().atan2(a[0] * b[0] + a[1] * b[1]).max(1e-6);
            let piece = ((self.along[k + 1] - self.along[k - 1]) / 2.0).max(1e-6);
            r = r.min(piece / turn);
        }
        r
    }
}

/// A bridge's deck (see the module comment): the middles of its ends, its width, and its height at each end and between (m).
#[derive(Clone, Debug, PartialEq)]
pub struct Bridge {
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// The points it bends through between its ends, in order (none: straight).
    pub via: Vec<[f32; 2]>,
    /// Its middle line through them ([`Line::of`]).
    pub line: Line,
    pub width: f32,
    /// Its height at `from` and at `to`: the ground it meets there.
    pub z: [f32; 2],
    /// The deck's height between the ramps from its ends; None: it slopes straight from one end to the other.
    pub deck: Option<f32>,
    /// How it is built.
    pub style: BridgeStyle,
    /// Whether it has rails (planks) or parapets (arch) along its sides.
    pub rails: bool,
    /// How many arches a stone bridge has, side by side on piers between them (1 to [`MAX_ARCHES`]); other styles ignore it.
    pub arches: u32,
    /// The textures it is built of in place of its style's.
    pub textures: BridgeTextures,
    /// Its deck's texture a quarter turn from the way the engine lays it (its boards across the deck: bridge.rs).
    pub turn: bool,
    /// Its deck's walkmesh surface (a surfacemat.2da row: its footsteps); None: its style's ([`crate::bridge::style_surface`]).
    pub surface: Option<u32>,
    /// What years have done to it, as a baked object's: worn, mossy and grown over with ivy (never one of its states).
    pub age: Option<crate::ageing::Age>,
}

/// A bridge's own textures (`"textures": { "deck": "tin01_plank", "wood": ..., "stone": ..., "rope": ... }` in the area file),
/// each the name of a texture of the game's or a hak's; one not given is its style's (bridge.rs). A kit's pieces keep their own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BridgeTextures {
    /// The deck: planks, a rope bridge's slats, or an arch's paving.
    pub deck: Option<String>,
    /// The timber of the beams, posts and rails.
    pub wood: Option<String>,
    /// An arch's masonry and parapets.
    pub stone: Option<String>,
    /// A rope bridge's ropes.
    pub rope: Option<String>,
}

impl BridgeTextures {
    /// Bridge `k`'s `textures` in an area file (null or absent: none of its own).
    fn of(k: usize, j: &serde_json::Value) -> Result<BridgeTextures> {
        let mut t = BridgeTextures::default();
        if j.is_null() {
            return Ok(t);
        }
        let Some(o) = j.as_object() else { bail!("bridge {k}: textures are {{ \"deck\": \"<texture>\", ... }}") };
        for (key, v) in o {
            if v.is_null() {
                continue;
            }
            let name = v
                .as_str()
                .filter(|n| (1..=16).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
                .with_context(|| format!("bridge {k}: its {key} texture is {v}, not a texture's name (up to 16 letters, digits and _)"))?
                .to_ascii_lowercase();
            let slot = match key.as_str() {
                "deck" => &mut t.deck,
                "wood" => &mut t.wood,
                "stone" => &mut t.stone,
                "rope" => &mut t.rope,
                _ => bail!("bridge {k}: a bridge's textures are deck, wood, stone and rope, not {key:?}"),
            };
            *slot = Some(name);
        }
        Ok(t)
    }
}

/// The highest surfacemat.2da row a bridge's `surface` may name.
pub const MAX_SURFACE: u64 = 255;

/// How much (m) a bridge's ramp rises a metre from an end to its deck: about 19 degrees, well under the walkmesh's 50.
pub const BRIDGE_RAMP: f32 = 0.35;

/// A rope bridge sags this much of the span it hangs over (bank edge to bank edge) under the straight line between its ends, at
/// most.
pub const ROPE_SAG: f32 = 1.0 / 12.0;
/// A rope bridge's deck stays this far (m) over the ground or water under it, where the straight line between its ends does;
/// near the banks it may sink this little into them.
const ROPE_CLEAR: f32 = 0.5;
const ROPE_SINK: f32 = 0.25;

impl Bridge {
    /// Its sides (area metres), about half a metre apart.
    pub fn sides(&self) -> Vec<[f32; 2]> {
        let len = self.length();
        let n = (len / 0.5).ceil().max(1.0) as usize;
        (0..=n).flat_map(|k| [-0.5, 0.5].map(|t| self.line.at(len * k as f32 / n as f32, t * self.width))).collect()
    }

    /// Whether any of it is over the rectangle from `lo` to `hi`, its edges not counted.
    pub fn over(&self, lo: [f32; 2], hi: [f32; 2]) -> bool {
        self.sides().iter().any(|p| (0..2).all(|k| p[k] > lo[k] && p[k] < hi[k]))
    }

    /// Its length (m), end to end along its middle line.
    pub fn length(&self) -> f32 {
        self.line.length()
    }

    /// The deck's height `s` metres from `from` along it: each end's ground, ramping at [`BRIDGE_RAMP`] to the deck's height and
    /// level between. Ramps that would meet before reaching it meet where they cross when the deck is over or under both ends,
    /// and else give way to a straight slope from end to end. A kit's deck has no ramps: level at its height, else straight.
    pub fn height_along(&self, s: f32) -> f32 {
        let len = self.length();
        let [a, b] = self.z;
        let s = s.clamp(0.0, len);
        let straight = a + (b - a) * s / len.max(1e-6);
        if let BridgeStyle::Rope { sag, hang: [h0, h1] } = self.style {
            let v = (s / len.max(1e-6) - h0) / (h1 - h0).max(1e-6);
            return if (0.0..=1.0).contains(&v) { straight - sag * 4.0 * v * (1.0 - v) } else { straight };
        }
        let Some(d) = self.deck else { return straight };
        if matches!(self.style, BridgeStyle::Kit(_)) {
            return d;
        }
        let k = BRIDGE_RAMP;
        if d >= a && d >= b {
            d.min(a + k * s).min(b + k * (len - s))
        } else if d <= a && d <= b {
            d.max(a - k * s).max(b - k * (len - s))
        } else if ((d - a).abs() + (d - b).abs()) / k <= len {
            let ramp = |e: f32, from_end: f32| (e - d).signum() * ((e - d).abs() - k * from_end).max(0.0);
            d + ramp(a, s) + ramp(b, len - s)
        } else {
            straight
        }
    }

    /// Fits a rope bridge to what is under it: `under` (x, y), the ground or water's top, None where there is nothing (a chasm).
    /// It hangs between the banks' edges, the last places from each end where what is under it is within [`ROPE_CLEAR`] of the
    /// straight line between its ends (its ends when nothing is farther below), and lies on that line over the banks. Between,
    /// it sags [`ROPE_SAG`] of that span, less where its ends' steeper slope would pass [`BRIDGE_RAMP`] (a parabola's ends are
    /// 4 sag / span steeper than its chord) or where it would come nearer than [`ROPE_CLEAR`] to what is under it. No other
    /// style changes.
    pub fn fit_rope(&mut self, under: &dyn Fn(f32, f32) -> Option<f32>) {
        let BridgeStyle::Rope { .. } = self.style else { return };
        let len = self.length();
        let [a, b] = self.z;
        let n = (len / 0.5).ceil().max(1.0) as usize;
        // What is under it at step k across its width, against the straight line: `chord - top`, None for nothing.
        let below = |k: usize| -> Vec<Option<f32>> {
            let u = k as f32 / n as f32;
            let chord = a + (b - a) * u;
            [-self.width / 2.0, 0.0, self.width / 2.0]
                .iter()
                .map(|&t| {
                    let p = self.line.at(u * len, t);
                    under(p[0], p[1]).map(|g| chord - g)
                })
                .collect()
        };
        let drops = |k: usize| below(k).iter().any(|d| d.is_none_or(|d| d > ROPE_CLEAR));
        let (k0, k1) = match ((1..n).find(|&k| drops(k)), (1..n).rev().find(|&k| drops(k))) {
            (Some(f), Some(l)) => (f - 1, l + 1),
            _ => (0, n),
        };
        let span = len * (k1 - k0) as f32 / n as f32;
        let mut sag = (ROPE_SAG * span).min(((BRIDGE_RAMP - (b - a).abs() / len.max(1e-6)) * span / 4.0).max(0.0));
        for k in k0 + 1..k1 {
            let v = (k - k0) as f32 / (k1 - k0) as f32;
            for d in below(k).into_iter().flatten() {
                sag = sag.min((d - ROPE_CLEAR).max(ROPE_SINK) / (4.0 * v * (1.0 - v)));
            }
        }
        self.style = BridgeStyle::Rope { sag, hang: [k0 as f32 / n as f32, k1 as f32 / n as f32] };
    }

    /// Area point (x, y) in the bridge's frame: metres along its middle line from `from`, and across it (left of the way to
    /// `to` positive).
    pub fn frame(&self, x: f32, y: f32) -> (f32, f32) {
        self.line.frame(x, y)
    }

    /// Where a walk across it starts and ends: on its middle line carried on `beyond` metres past each end, the way it runs there.
    pub fn walk_ends(&self, beyond: f32) -> ((f32, f32), (f32, f32)) {
        let len = self.length();
        let (a, z) = (self.line.tangent(0.0), self.line.tangent(len));
        ((self.from[0] - a[0] * beyond, self.from[1] - a[1] * beyond), (self.to[0] + z[0] * beyond, self.to[1] + z[1] * beyond))
    }

    /// The deck's height at area point (x, y), if the deck is over it.
    pub fn deck_at(&self, x: f32, y: f32) -> Option<f32> {
        if !self.line.near(x, y, self.width) {
            return None;
        }
        let (along, across) = self.frame(x, y);
        ((0.0..=self.length()).contains(&along) && across.abs() <= self.width / 2.0).then(|| self.height_along(along))
    }
}

/// The area's bridges in `j` (see the module comment), their heights from `at` (the ground) where not given.
/// The most arches a stone bridge may have.
pub const MAX_ARCHES: u32 = 8;

/// The most points a bridge may bend through.
pub const MAX_BENDS: usize = 16;

/// The tightest a bridge `width` metres wide may bend: its middle line's radius (m), so its inner side stays a curve.
pub fn bend_min(width: f32) -> f32 {
    width / 2.0 + 1.0
}

pub(crate) fn bridges_of(j: &serde_json::Value, at: impl Fn(f32, f32) -> f32) -> Result<Vec<Bridge>> {
    let Some(list) = j.as_array() else { return Ok(Vec::new()) };
    list.iter()
        .enumerate()
        .map(|(k, b)| {
            let pt = |key: &str| -> Option<[f32; 2]> {
                let a = b[key].as_array().filter(|a| a.len() == 2)?;
                Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32])
            };
            let (from, to) = (pt("from"), pt("to"));
            let (Some(from), Some(to)) = (from, to) else { bail!("bridge {k}: from and to are [x, y]") };
            let width = b["width"].as_f64().unwrap_or(4.0) as f32;
            let via: Vec<[f32; 2]> = match &b["via"] {
                serde_json::Value::Null => Vec::new(),
                v => v
                    .as_array()
                    .filter(|a| a.len() <= MAX_BENDS)
                    .and_then(|a| {
                        a.iter()
                            .map(|p| {
                                let p = p.as_array().filter(|p| p.len() == 2)?;
                                Some([p[0].as_f64()? as f32, p[1].as_f64()? as f32])
                            })
                            .collect()
                    })
                    .with_context(|| format!("bridge {k}: via is up to {MAX_BENDS} points [x, y] it bends through"))?,
            };
            let line = Line::of(from, &via, to);
            let len = line.length();
            anyhow::ensure!(len >= 1.0 && (1.5..=10.0).contains(&width), "bridge {k}: at least 1 m long and 1.5 to 10 m wide");
            anyhow::ensure!(
                line.tightest() >= bend_min(width),
                "bridge {k}: a bend is too tight for its width (its middle at least {:.1} m from the inside of each bend): move its \
                 bend points apart, or make it narrower",
                bend_min(width)
            );
            let z = [at(from[0], from[1]), at(to[0], to[1])];
            let deck = b["deck"].as_f64().map(|d| d as f32);
            let style = match b["style"].as_str() {
                None => BridgeStyle::Planks,
                // (The kits are the server's: an area moved to one without this kit still exports, as planks.)
                Some(name) if name.starts_with("kit:") => BridgeStyle::of(name).unwrap_or_else(|| {
                    progress!("  bridge {k}: no bridge kit {:?} here, so it is built as planks", &name[4..]);
                    BridgeStyle::Planks
                }),
                Some(name) => {
                    BridgeStyle::of(name).with_context(|| format!("bridge {k}: style {name:?} is not planks, arch, rope or a kit"))?
                }
            };
            let width = match &style {
                BridgeStyle::Kit(kit) => kit.width(),
                _ => width,
            };
            let rails = b["rails"].as_bool().unwrap_or(true);
            let textures = BridgeTextures::of(k, &b["textures"])?;
            let arches = match &b["arches"] {
                serde_json::Value::Null => 1,
                v => v
                    .as_u64()
                    .filter(|n| (1..=u64::from(MAX_ARCHES)).contains(n))
                    .with_context(|| format!("bridge {k}: arches is {v}, not a whole number from 1 to {MAX_ARCHES}"))?
                    as u32,
            };
            let turn = match &b["turn"] {
                serde_json::Value::Null => false,
                v => v.as_bool().with_context(|| format!("bridge {k}: turn is {v}, not true or false"))?,
            };
            let surface = match &b["surface"] {
                serde_json::Value::Null => None,
                v => Some(
                    v.as_u64()
                        .filter(|&n| n <= MAX_SURFACE)
                        .with_context(|| format!("bridge {k}: surface is {v}, not a surfacemat.2da row (0 to {MAX_SURFACE})"))?
                        as u32,
                ),
            };
            let age =
                crate::ageing::Age { state: crate::ageing::State::Standing, ..crate::ageing::Age::read(&b["age"]).unwrap_or_default() };
            let age = (age.wear > 0.0 || age.moss > 0.0 || age.ivy > 0.0).then_some(age);
            let mut bridge = Bridge { from, to, via, line, width, z, deck, style, rails, arches, textures, turn, surface, age };
            bridge.fit_rope(&|x, y| Some(at(x, y)));
            Ok(bridge)
        })
        .collect()
}

/// The most an entrance's id may be (its door's tag, `<area>_ent<id>`, stays within the game's 32 characters).
pub const MAX_ENTRANCE_ID: u64 = 99_999;

/// The entrances in a header's `entrances` list (one without its numbers is left out, as before). Each keeps its `id`; one
/// without (an area saved or exported before entrances had ids) gets its place in the list, counting from 1, which is the
/// number its door's tag always had, so no existing tag changes. Ids must be 1 to [`MAX_ENTRANCE_ID`] and different.
pub fn entrances_of(list: &serde_json::Value) -> Result<Vec<Entrance>> {
    let mut out: Vec<Entrance> = Vec::new();
    for e in list.as_array().into_iter().flatten() {
        let f = |k: &str| e[k].as_f64().map(|v| v as f32);
        let (Some(x), Some(y), Some(dir), Some(width), Some(depth), Some(floor)) =
            (f("x"), f("y"), f("dir"), f("width"), f("depth"), f("floor"))
        else {
            continue;
        };
        let id = match &e["id"] {
            serde_json::Value::Null => out.len() as u64 + 1,
            v => v
                .as_u64()
                .filter(|id| (1..=MAX_ENTRANCE_ID).contains(id))
                .with_context(|| format!("the entrance at ({x}, {y}): its id is {v}, not a whole number from 1 to {MAX_ENTRANCE_ID}"))?,
        };
        if let Some(twin) = out.iter().find(|o| u64::from(o.id) == id) {
            bail!("two entrances have the id {id} (at ({}, {}) and ({x}, {y})): each needs its own", twin.x, twin.y);
        }
        out.push(Entrance {
            id: id as u32,
            x,
            y,
            dir,
            width,
            depth,
            floor,
            rock: e["rock"].as_str().map(str::to_string),
            link: e["link"].as_str().filter(|l| !l.is_empty()).map(str::to_string),
            door: (|| {
                let d = &e["door"];
                let g = |k: &str| d[k].as_f64().map(|v| v as f32);
                Some(([g("x")?, g("y")?, g("z")?], g("bearing")?))
            })(),
            no_door: e["door"] == false,
            was: Arc::new(crate::generator::entrance::was_heights(e, x, y)),
            ..Entrance::options(e)
        });
    }
    Ok(out)
}

/// The area's next entrance id after an export of `entrances` (the request's, ids as [`entrances_of`] gives them), given the
/// last export's header `before` (its `entranceNextId`, else one past its entrances' ids): one past the highest id the area has
/// ever had, so an id is never given twice. An entrance the request names by an `id` of its own that the last export didn't
/// have, and that is below the last export's counter, is refused: that id belonged to an entrance taken out since, and its door's
/// tag may still be in transitions and scripts.
pub fn next_entrance_id(entrances: &serde_json::Value, before: Option<&serde_json::Value>) -> Result<u64> {
    let now = entrances_of(entrances)?;
    let then = before.map(|b| entrances_of(&b["entrances"])).transpose()?.unwrap_or_default();
    let counter =
        before.and_then(|b| b["entranceNextId"].as_u64()).unwrap_or(0).max(then.iter().map(|e| u64::from(e.id) + 1).max().unwrap_or(1));
    let given = entrances.as_array().into_iter().flatten().filter(|e| !e["id"].is_null()).filter_map(|e| e["id"].as_u64());
    for id in given {
        if id < counter && !then.iter().any(|e| u64::from(e.id) == id) {
            bail!("entrance id {id} was an entrance's that has been taken out: a new entrance needs a new id ({counter} or more)");
        }
    }
    Ok(counter.max(now.iter().map(|e| u64::from(e.id) + 1).max().unwrap_or(1)))
}

/// A placeable baked into the terrain (see objects.rs): its model, where its origin stands (area metres), its bearing (radians,
/// anticlockwise from east, as the game's) and its scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    /// The model's resref.
    pub model: String,
    /// Where its origin stands, east (area metres).
    pub x: f32,
    /// Where its origin stands, north (area metres).
    pub y: f32,
    /// Its origin's height (m).
    pub z: f32,
    /// Its facing: radians anticlockwise from east, as the game's.
    pub bearing: f32,
    /// Its tilt about its foot (radians): tipped about its own X, and leaned about its own Y.
    pub tilt: [f32; 2],
    /// What years have done to it; only a baked one ages.
    pub age: Option<crate::ageing::Age>,
    /// Its size, 1 as the model is.
    pub scale: f32,
    /// Whether its walkmesh blocks walking (decoration like flowers or pebbles doesn't; it still casts shadows).
    pub solid: bool,
    /// Baked into the terrain (scenery), else written as a placeable to use and script (object mode).
    pub baked: bool,
    /// placeables.2da's row (object mode's appearance).
    pub appearance: Option<u32>,
    /// The editor's number for it: its tag in object mode (`<area>_p<id>`).
    pub id: Option<u32>,
    /// A walkable top: its surfaces go into the tile walkmesh with this surfacemat.2da row (walk sounds), so it can be walked on.
    /// Baked objects only. None: it only blocks.
    pub top: Option<u32>,
}

/// An area as the editor saved it: its ground, paint, water and what stands on it. The generator reads the loaded one ([`current`]).
pub struct Heightmap {
    /// Lower-case, 1-9 characters [a-z0-9_]: prefixes every resref.
    pub name: String,
    /// Tiles across (west to east).
    pub tiles: usize,
    /// Tiles up (south to north).
    pub tiles_y: usize,
    /// Metres between samples (0.625: 16 a tile).
    pub spacing: f32,
    /// Samples across: 16 a tile, plus one.
    pub width: usize,
    /// Samples up: 16 a tile, plus one.
    pub height: usize,
    /// Each sample's height (m), rows from the south.
    pub data: Vec<f32>,
    /// Each sample's index into `palette`; empty when unpainted.
    pub materials: Vec<u8>,
    /// The texture ids `materials` indexes.
    pub palette: Vec<String>,
    /// Each sample's second texture and its weight (see the module comment); empty when the area has none.
    pub blend: Vec<[u8; 2]>,
    /// Painted ground cover, one byte a sample of the halo's grid (the area's without one; see `cover`); empty: none.
    pub cover: Vec<u8>,
    /// Each sample's water level (NaN: dry), from the water bodies, the shallows under [`WET_DEPTH`] included.
    pub water: Vec<f32>,
    /// Cave entrances, from the editor.
    pub entrances: Vec<Entrance>,
    /// Placeables baked in, from the editor.
    pub objects: Vec<Object>,
    /// Bridges over lower ground (see the module comment).
    pub bridges: Vec<Bridge>,
    /// Those wholly on the halo: a neighbouring piece's, drawn in the edge scenery and never walked.
    pub halo_bridges: Vec<Bridge>,
    /// Dry-stone walls (wall.rs).
    pub walls: Vec<crate::wall::Wall>,
    /// Particle placements baked into the tiles (see `ambience`).
    pub ambience: Vec<crate::ambience::Placement>,
    /// Waterfalls drawn by hand (Draw > Waterfall; generator/falls.rs).
    pub falls: Vec<Fall>,
    /// A cave or an interior: no sky; rock tops at `roof` and above are void (drawn black).
    pub underground: bool,
    /// An interior (rooms): flagged interior only, not underground or natural.
    pub interior: bool,
    /// The height (m) from which rock tops are void in a cave or an interior; None: none are.
    pub roof: Option<f32>,
    /// Each sample's ceiling, when the roof follows the floor (`clearance`): empty, the flat `roof`.
    pub ceiling: Vec<f32>,
    /// How high each sample's black rock top is drawn under a roof higher than [`CAP`] ([`caps`]); empty: at the roof.
    pub cap: Vec<f32>,
    /// Each sample's rim height when the area has a chasm ([`fit_chasm`]): a chasm sample's is its nearest open sample's, an open
    /// one's its own. Empty: no chasm.
    pub rim: Vec<f32>,
    /// Each tile's two main light colours (`lightcolor.2da` rows), tiles from the south; empty: all black.
    pub lights: Vec<[u8; 2]>,
    /// Baked shadows' strength (0..1), if the editor set it.
    pub shadow: Option<f32>,
    /// The editor's light and fog (see `atmosphere`), if set.
    pub atmosphere: Option<serde_json::Value>,
    /// The area's export settings (see `export_settings`), if set.
    pub export: Option<serde_json::Value>,
    /// Creatures, doors, triggers, waypoints, sounds... the editor placed (see `things`).
    pub things: Vec<crate::things::Thing>,
    /// The area's own settings (see `settings`), if set.
    pub settings: Option<serde_json::Value>,
    /// Edits to an imported area's original objects: `{ removed: ["List:3"], moved: { "List:4": { x, y, bearing } } }`.
    pub originals: Option<serde_json::Value>,
    /// The ground beyond the area's edge ([`Halo`]); None: the edge samples carry on outward.
    pub halo: Option<Halo>,
    /// What the engine's own tags start with (see the module comment): the header's `tagPrefix`, else the area's name.
    pub tag_prefix: String,
    /// Bumped on every load, so caches keyed on the terrain notice.
    pub serial: u64,
    /// Each sample's normal ([`Heightmap::normal`]), the halo's included, made on first use.
    pub(crate) normals: std::sync::OnceLock<Normals>,
    /// Its export settings' [`deep_water`](crate::export_settings::Settings::deep_water) and [`Heightmap::wade_to`], and its
    /// diving floor ([`Heightmap::dive_floor`]), read on first use.
    pub(crate) walk_deep: WalkDeep,
}

/// How an area's deep water is walked, worked out on first use.
#[derive(Default)]
pub(crate) struct WalkDeep {
    settings: std::sync::OnceLock<(DeepWater, Option<f32>)>,
    /// Its diving floor, over the halo's samples too.
    floor: std::sync::OnceLock<crate::dive::Floor>,
}

/// The most tiles a halo reaches beyond the area: the game client's scene covers 5 cells around an area, and edge scenery past
/// that may be culled.
pub const MAX_HALO_TILES: usize = 5;

/// The ground around an area, `n` samples beyond each side, with the area's own in its middle (sample (i, j) of the area is
/// (i + n, j + n) here). Read for what looks past the edge; tiles are built from the area's grids only.
pub struct Halo {
    /// Samples beyond each side.
    pub n: usize,
    /// Samples across, the area's and the halo's.
    pub width: usize,
    /// Samples up, the area's and the halo's.
    pub height: usize,
    /// Each sample's height (m), chasms dropped.
    pub data: Vec<f32>,
    /// Each sample's paint (palette index); empty when unpainted.
    pub materials: Vec<u8>,
    /// Each sample's second texture and weight; empty when none.
    pub blend: Vec<[u8; 2]>,
    /// Each sample's water level (NaN: dry), the shallows included; empty: no water.
    pub water: Vec<f32>,
    /// Each sample's chasm rim; empty: no chasm.
    pub rim: Vec<f32>,
    /// Each sample's ceiling; empty: the flat roof, if any.
    pub ceiling: Vec<f32>,
    /// The black rock tops' heights ([`Heightmap::cap`]).
    pub cap: Vec<f32>,
    /// Which sides (i below 0, i past the area, j below 0, j past it) are a canvas's cut, ground a player crosses onto: the
    /// header's `haloCuts`. The other sides are past the canvas's or the area's own edge.
    pub cuts: [bool; 4],
}

/// The grids samples are read from: the halo's when there is one, else the area's (`n` 0).
struct Grids<'a> {
    n: usize,
    width: usize,
    height: usize,
    data: &'a [f32],
    materials: &'a [u8],
    blend: &'a [[u8; 2]],
    water: &'a [f32],
    rim: &'a [f32],
    ceiling: &'a [f32],
    cap: &'a [f32],
}

/// How far in from its edge (samples) the band looks for a library paint to carry out instead of an import's picture.
const PAST_IMPORT: usize = 16;

/// The band's samples (not past a canvas's cut, `cuts` as [`Halo::cuts`]) painted with an import's picture (`imported` by palette
/// index) take the first library paint in from the area's edge beside them, within [`PAST_IMPORT`] samples: the band draws a
/// picture from above, stretched up its rock as pale, smooth walls, where a sliver of it was left along the edge. Grids `materials`
/// and `blend` (empty: none) are `area` samples plus `n` on each side.
fn paint_band_past_import(materials: &mut [u8], blend: &mut [[u8; 2]], area: [usize; 2], n: usize, cuts: [bool; 4], imported: &[bool]) {
    let [w, h] = area;
    let fw = w + 2 * n;
    let is_import = |m: u8| imported.get(m as usize).copied().unwrap_or(false);
    if !imported.contains(&true) {
        return;
    }
    for fj in 0..h + 2 * n {
        for fi in 0..fw {
            let (i, j) = (fi as i64 - n as i64, fj as i64 - n as i64);
            let (wi, hj) = (w as i64, h as i64);
            if (0..wi).contains(&i) && (0..hj).contains(&j) || !is_import(materials[fj * fw + fi]) {
                continue;
            }
            let side_cut = (i < 0 && cuts[0]) || (i >= wi && cuts[1]) || (j < 0 && cuts[2]) || (j >= hj && cuts[3]);
            if side_cut {
                continue;
            }
            // The edge sample beside it, and the way in from there.
            let (ei, ej) = (i.clamp(0, wi - 1), j.clamp(0, hj - 1));
            let (di, dj) = ((ei - i).signum(), (ej - j).signum());
            let found = (0..PAST_IMPORT as i64)
                .map(|s| (ei + di * s, ej + dj * s))
                .take_while(|&(ai, aj)| (0..wi).contains(&ai) && (0..hj).contains(&aj))
                .map(|(ai, aj)| (aj as usize + n) * fw + ai as usize + n)
                .find(|&k| !is_import(materials[k]));
            if let Some(k) = found {
                materials[fj * fw + fi] = materials[k];
                if !blend.is_empty() {
                    blend[fj * fw + fi] = blend[k];
                }
            }
        }
    }
}

/// The area's own `width` by `height` samples out of a grid `n` samples wider on each side (empty stays empty).
fn cut_out<T: Copy>(full: &[T], n: usize, width: usize, height: usize) -> Vec<T> {
    if full.is_empty() || n == 0 {
        return full.to_vec();
    }
    let fw = width + 2 * n;
    (0..height).flat_map(|j| full[(j + n) * fw + n..(j + n) * fw + n + width].iter().copied()).collect()
}

/// The ground's normals ([`Heightmap::normal`]), made on first use.
#[derive(Default)]
pub(crate) struct Normals {
    /// Each sample's, on the grid the heights are (the halo's included).
    each: Vec<[f32; 3]>,
    /// By grid index, those near the samples natural caves cut under their roofs
    /// ([`hidden_cut`](crate::generator::entrance::hidden_cut)), the cut filled back as it was ([`Heightmap::uncut_normal`]).
    uncut: std::collections::HashMap<usize, [f32; 3]>,
}

static CURRENT: RwLock<Option<Arc<Heightmap>>> = RwLock::new(None);

/// How many samples each way steep ground's normal is taken over ([`Heightmap::normal`]): 1.25 m at 0.625 m a sample, about
/// as far as a river's bank climbs.
const WIDE: usize = 2;
/// The tilts (as the up part of the wide normal) between which steep ground's normal turns from its own slope to the wide one:
/// 15 and 30 degrees. Gentler ground keeps the light on its every bump.
const GENTLE_NZ: f32 = 0.966;
const STEEP_NZ: f32 = 0.866;

/// The area loaded last (by [`load`]), which the generator builds from; None before any.
pub fn current() -> Option<Arc<Heightmap>> {
    CURRENT.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// The loaded terrain's height at area coordinates, if one is loaded (cheap: no Arc clone; called for every sample).
pub fn sample(x: f32, y: f32) -> Option<f32> {
    CURRENT.read().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map(|h| h.at(x, y))
}

/// Whether area point (x, y) is under more than `shallow` metres of water
/// (cheap when there is none: called for every walkmesh sample).
pub fn deep_water(x: f32, y: f32, shallow: f32) -> bool {
    CURRENT
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|h| h.water_at(x, y).is_some_and(|l| l - h.at(x, y) > shallow))
}

/// Whether the loaded area's deep water is walked ground ([`crate::export_settings::Settings::deep_water`]).
pub fn walks_deep_water() -> bool {
    CURRENT.read().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().is_some_and(|h| h.deep_water() != DeepWater::Blocked)
}

/// How far under the water's surface a swimmer's walkmesh lies (m), where the bed is deeper. Swim animations hold the body about
/// 0.6 to 0.7 m over the ground the creature stands on (a common pack's root sits at z 0.60 to 0.71), so a walkmesh this far
/// down keeps the head and shoulders out of the water; on the bed, a swimmer is under it.
pub const SWIM_DEPTH: f32 = 0.9;

/// How near full swim depth a face must lie to take the deep-water surface at swim depth (m). A swim script switches on that
/// surface, and a swimmer on the slope up to the shore, shallower than this, would stick out of the water or lie on it.
pub const SWIM_SLACK: f32 = 0.1;

/// Past the short swimmers' band, how fast the walkmesh rises back to [`SWIM_DEPTH`] as the bed falls (m a metre of bed): half as
/// steep as the bed, so the band's edge is a slope, not a step.
pub const SHORT_BAND_RISE: f32 = 0.5;

/// A swimmer's walk height over a sample with its bed at `bed` under water at `level`: [`SWIM_DEPTH`] under the surface, or the
/// bed where that is higher. With `wade_to` (the short swimmers' band's deepest bed, deeper than swim depth), the bed down to
/// that depth, then rising back to swim depth past it ([`SHORT_BAND_RISE`]).
pub fn swim_z(bed: f32, level: f32, wade_to: Option<f32>) -> f32 {
    match wade_to {
        None => bed.max(level - SWIM_DEPTH),
        Some(to) => {
            let depth = level - bed;
            if depth <= to { bed } else { level - (to - (depth - to) * SHORT_BAND_RISE).max(SWIM_DEPTH) }
        }
    }
}

/// The loaded area's walk height at (x, y) when its deep water is walked at swimming depth ([`Heightmap::swim_at`]) or on a diving
/// floor ([`Heightmap::dive_at`]); None otherwise or with no terrain.
pub fn swim_height(x: f32, y: f32) -> Option<f32> {
    {
        let current = CURRENT.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let h = current.as_ref().filter(|h| !h.water.is_empty())?;
        match h.deep_water() {
            DeepWater::Swim => return Some(h.swim_at(x, y)),
            DeepWater::Dive if h.walk_deep.floor.get().is_some() => return h.dive_at(x, y),
            DeepWater::Dive => {}
            DeepWater::Blocked | DeepWater::Walkable => return None,
        }
    }
    // (the diving floor's first use reads the area's objects, which read the terrain themselves: not under the lock)
    current()?.dive_at(x, y)
}

/// The height at (x, y) a walkable top must reach to be walked on, when the loaded area has a diving floor: a creature swims over
/// one lower than swim depth, as at swim depth, and the floor has no hole for it. None otherwise.
pub fn dive_over(x: f32, y: f32) -> Option<f32> {
    let current = CURRENT.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    current.as_ref().filter(|h| !h.water.is_empty() && h.deep_water() == DeepWater::Dive).map(|h| h.swim_at(x, y))
}

/// Reads the terrain `json_path` (see the module comment) and makes it the loaded one ([`current`]).
pub fn load(json_path: &Path) -> Result<Arc<Heightmap>> {
    let hm = read(json_path)?;
    *CURRENT.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(hm.clone());
    Ok(hm)
}

/// Reads the terrain `json_path`, checked, without loading it.
pub(crate) fn read(json_path: &Path) -> Result<Arc<Heightmap>> {
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let text = crate::atomic::read_to_string(json_path).with_context(|| format!("reading {}", json_path.display()))?;
    let j: serde_json::Value = serde_json::from_str(&text)?;
    let name = j["name"].as_str().context("name")?.to_lowercase();
    if name.is_empty() || name.len() > 9 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        bail!("name must be 1-9 characters of a-z, 0-9, _ (it prefixes every resref, 16 characters at most)");
    }
    // `tiles` across (west to east), `tilesY` up (south to north; as many as across when not given).
    let tiles = j["tiles"].as_u64().context("tiles")? as usize;
    let tiles_y = j["tilesY"].as_u64().map_or(tiles, |v| v as usize);
    // (3 at least: a side of 2 tiles can't be given a tileset the module builder accepts: "no tile fits cell (0, 0)".)
    if !(3..=32).contains(&tiles) || !(3..=32).contains(&tiles_y) {
        bail!("an area is 3 to 32 tiles each way, not {tiles} by {tiles_y}");
    }
    let spacing = j["spacing"].as_f64().context("spacing")? as f32;
    anyhow::ensure!(spacing.is_finite() && spacing >= 0.1, "spacing {spacing}: a sample every 0.1 m at least");
    let (width, height) = (j["width"].as_u64().context("width")? as usize, j["height"].as_u64().context("height")? as usize);
    let samples = |t: usize| (t as f32 * 10.0 / spacing).round() as usize + 1;
    if width != samples(tiles) || height != samples(tiles_y) {
        bail!("{tiles} by {tiles_y} tiles at {spacing} m need a {} x {} grid, not {width} x {height}", samples(tiles), samples(tiles_y));
    }
    // The halo: whole tiles of samples beyond each side, which every grid file carries around the area.
    let per_tile = (10.0 / spacing).round() as usize;
    let n = match &j["halo"] {
        serde_json::Value::Null => 0,
        v => v
            .as_u64()
            .map(|v| v as usize)
            .filter(|&v| v % per_tile.max(1) == 0 && v <= MAX_HALO_TILES * per_tile)
            .with_context(|| format!("halo {v}: whole tiles of samples ({per_tile} a tile), at most {MAX_HALO_TILES} tiles"))?,
    };
    let (fw, fh) = (width + 2 * n, height + 2 * n);
    let data_path = json_path.parent().unwrap_or(Path::new(".")).join(j["data"].as_str().context("data")?);
    let bytes = crate::atomic::read(&data_path).with_context(|| format!("reading {}", data_path.display()))?;
    if bytes.len() != fw * fh * 4 {
        bail!("{}: {} bytes, expected {}", data_path.display(), bytes.len(), fw * fh * 4);
    }
    let mut data: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    if let Some(k) = data.iter().position(|h| !h.is_finite()) {
        bail!("the height at sample ({}, {}) is {}: heights must be numbers", k % fw, k / fw, data[k]);
    }
    let tag_prefix = match j["tagPrefix"].as_str() {
        None => name.clone(),
        Some(p) => {
            let p = p.to_lowercase();
            anyhow::ensure!(
                !p.is_empty() && p.len() <= 9 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "tagPrefix must be 1-9 characters of a-z, 0-9, _"
            );
            p
        }
    };
    // An enclosed area whose roof follows the floor: the rock is cut down to `clearance` over the nearest open ground.
    let enclosed = matches!(j["kind"].as_str(), Some("underground" | "interior"));
    // (a cave's rock, before the ceiling cuts it: never a chasm's rim)
    let rock: Vec<bool> = match (enclosed, j["roof"].as_f64()) {
        (true, Some(roof)) => data.iter().map(|&h| h >= roof as f32 - VOID_BELOW).collect(),
        _ => Vec::new(),
    };
    let ceiling = match (enclosed, j["roof"].as_f64(), j["clearance"].as_f64()) {
        (true, Some(roof), Some(clearance)) if clearance > 0.0 => fit_ceiling(&mut data, fw, roof as f32, clearance as f32),
        _ => Vec::new(),
    };
    let cap = match (enclosed, j["roof"].as_f64()) {
        (true, Some(roof)) => {
            let over = j["rock"].as_f64().filter(|r| r.is_finite()).map_or(CAP, |r| r as f32);
            caps(fw * fh, roof as f32, over, &ceiling, j["clearance"].as_f64().map_or(0.0, |c| c as f32))
        }
        _ => Vec::new(),
    };
    let (mut materials, mut palette) = (Vec::new(), Vec::new());
    if let Some(file) = j["materials"].as_str() {
        let path = json_path.parent().unwrap_or(Path::new(".")).join(file);
        materials = crate::atomic::read(&path).with_context(|| format!("reading {}", path.display()))?;
        if materials.len() != fw * fh {
            bail!("{}: {} bytes, expected {}", path.display(), materials.len(), fw * fh);
        }
        palette =
            j["palette"].as_array().context("materials without a palette")?.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect();
        if let Some(bad) = materials.iter().find(|&&m| m as usize >= palette.len()) {
            bail!("material {bad} is past the palette's {} textures", palette.len());
        }
    }
    let mut blend = match j["blend"].as_str().filter(|_| !materials.is_empty()) {
        Some(file) => {
            let path = json_path.parent().unwrap_or(Path::new(".")).join(file);
            let bytes = crate::atomic::read(&path).with_context(|| format!("reading {}", path.display()))?;
            blend_of(&bytes, fw * fh, palette.len()).with_context(|| path.display().to_string())?
        }
        None => Vec::new(),
    };
    if n > 0 && !materials.is_empty() {
        let cuts: [bool; 4] = std::array::from_fn(|k| j["haloCuts"][k].as_bool().unwrap_or(false));
        let imported: Vec<bool> = palette.iter().map(|p| p.starts_with("@import:")).collect();
        paint_band_past_import(&mut materials, &mut blend, [width, height], n, cuts, &imported);
    }
    // A chasm: its samples dropped under their rims (after the ceiling: a chasm is open ground).
    // (fitted with the halo in view: a rim near the edge may be the neighbour's ground, and both pieces of a cut fit it alike)
    let chasm = chasm_of(&j["chasm"], fw * fh)?;
    let rim = if chasm.iter().any(|&c| c) { fit_chasm(&mut data, fw, &chasm, &rock) } else { Vec::new() };
    let water = match j["water"].as_array().filter(|b| !b.is_empty()) {
        Some(bodies) => {
            let bodies: Vec<Body> = bodies
                .iter()
                .map(|b| {
                    let bounds = bounds_of(&b["bounds"]);
                    Some(Body { i: seed_of(&b["i"])?, j: seed_of(&b["j"])?, level: b["level"].as_f64()?, bounds })
                })
                .collect::<Option<_>>()
                .context("water: each body needs i, j and level")?;
            // (water never runs into a chasm: its samples are walls to it)
            let walled: Vec<f32> = data.iter().zip(&chasm).map(|(&h, &c)| if c { f32::INFINITY } else { h }).collect();
            flood(&walled, fw, &bodies)
        }
        None => Vec::new(),
    };
    let halo = (n > 0).then(|| Halo {
        n,
        width: fw,
        height: fh,
        data: data.clone(),
        materials: materials.clone(),
        blend: blend.clone(),
        water: water.clone(),
        rim: rim.clone(),
        ceiling: ceiling.clone(),
        cap: cap.clone(),
        cuts: std::array::from_fn(|k| j["haloCuts"][k].as_bool().unwrap_or(false)),
    });
    let (data, materials, blend, water, rim, ceiling, cap) = (
        cut_out(&data, n, width, height),
        cut_out(&materials, n, width, height),
        cut_out(&blend, n, width, height),
        cut_out(&water, n, width, height),
        cut_out(&rim, n, width, height),
        cut_out(&ceiling, n, width, height),
        cut_out(&cap, n, width, height),
    );
    // (a bad water look stops the check and the export here, naming it)
    crate::atmosphere::water_look(j.get("atmosphere").filter(|a| a.is_object()))?;
    let mut hm = Heightmap {
        name,
        tiles,
        tiles_y,
        spacing,
        width,
        height,
        data,
        materials,
        palette,
        blend,
        cover: crate::cover::of(&j["cover"], width, height, n, spacing)?,
        atmosphere: j.get("atmosphere").filter(|a| a.is_object()).cloned(),
        export: j.get("export").filter(|a| a.is_object()).cloned(),
        things: j["things"]
            .as_array()
            .map(|l| l.iter().map(|t| crate::things::Thing::parse(t).map_err(anyhow::Error::msg)).collect::<Result<Vec<_>>>())
            .transpose()?
            .unwrap_or_default(),
        settings: j.get("settings").filter(|a| a.is_object()).cloned(),
        originals: j.get("originals").filter(|a| a.is_object()).cloned(),
        water,
        shadow: j["shadow"].as_f64().map(|v| v as f32),
        lights: lights_of(&j["lights"], tiles * tiles_y)?,
        entrances: entrances_of(&j["entrances"])?,
        underground: matches!(j["kind"].as_str(), Some("underground" | "interior")),
        interior: j["kind"].as_str() == Some("interior"),
        roof: j["roof"].as_f64().map(|v| v as f32),
        ceiling,
        cap,
        rim,
        objects: j["objects"].as_array().map_or_default(|list| {
            list.iter()
                .filter_map(|o| {
                    let f = |k: &str| o[k].as_f64().map(|v| v as f32);
                    Some(Object {
                        model: o["model"].as_str()?.to_ascii_lowercase(),
                        x: f("x")?,
                        y: f("y")?,
                        z: f("z")?,
                        bearing: f("bearing").unwrap_or(0.0),
                        tilt: ["pitch", "roll"].map(|k| f(k).unwrap_or(0.0)),
                        age: crate::ageing::Age::read(&o["age"]),
                        scale: f("scale").unwrap_or(1.0),
                        solid: o["solid"].as_bool().unwrap_or(true),
                        baked: o["baked"].as_bool().unwrap_or(true),
                        appearance: o["appearance"].as_u64().map(|v| v as u32),
                        id: o["id"].as_u64().map(|v| v as u32),
                        top: o["walkTop"].as_bool().unwrap_or(false).then(|| surface_row(o["walkSurface"].as_str())),
                    })
                })
                .collect()
        }),
        ambience: crate::ambience::placements_of(&j["ambience"])?,
        falls: falls_of(&j["falls"])?,
        halo,
        tag_prefix,
        serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        normals: Default::default(),
        walk_deep: Default::default(),
        bridges: Vec::new(),
        halo_bridges: Vec::new(),
        walls: Vec::new(),
    };
    hm.bridges = bridges_of(&j["bridges"], |x, y| hm.at(x, y))?;
    hm.walls = crate::wall::walls_of(&j["walls"])?;
    // (A rope hangs clear of the water too; a chasm has nothing under it to touch.)
    let mut bridges = std::mem::take(&mut hm.bridges);
    let under = |x: f32, y: f32| (!hm.in_chasm(x, y)).then(|| hm.at(x, y).max(hm.surface_at(x, y).unwrap_or(f32::MIN)));
    bridges.iter_mut().for_each(|b| b.fit_rope(&under));
    (hm.halo_bridges, hm.bridges) = bridges.into_iter().partition(|b| hm.halo.is_some() && !b.over([0.0, 0.0], hm.size()));
    let hm = Arc::new(hm);
    in_range(&hm)?;
    Ok(hm)
}

/// The blend layer in `bytes` (two a sample, see the module comment) for `samples` samples of a `palette`-entry palette,
/// checked; empty when no sample has a second texture, so such an area reads as one without.
pub fn blend_of(bytes: &[u8], samples: usize, palette: usize) -> Result<Vec<[u8; 2]>> {
    anyhow::ensure!(bytes.len() == samples * 2, "blend: {} bytes, expected {} (two a sample)", bytes.len(), samples * 2);
    let pairs = bytes.as_chunks::<2>().0;
    if let Some(k) = pairs.iter().position(|p| p[1] > 0 && p[0] as usize >= palette) {
        bail!("blend: sample {k}'s second texture {} is past the palette's {palette} textures", pairs[k][0]);
    }
    Ok(if pairs.iter().any(|p| p[1] > 0) { pairs.to_vec() } else { Vec::new() })
}

/// How far outside the area (metres) a placed object, thing or entrance may stand: the editor keeps them inside (it clamps a
/// move to the area), so this is only room for rounding.
pub const MARGIN: f32 = 10.0;

/// The sizes an object may be scaled to: the editor's own range (`SCALE_RANGE` in landscaper-web's `transform.js`, and the Size
/// box's `min` and `max`).
pub const SCALE: std::ops::RangeInclusive<f32> = 0.1..=5.0;

/// How far (m) a thing may be raised over the height the export works out, or sunk under it: the editor's own range (`RAISE_MAX` in
/// landscaper-web's `area.js`).
pub const RAISE: std::ops::RangeInclusive<f32> = -100.0..=100.0;

/// Whether what was placed on `hm` is where an area can hold it: positions within the area (plus [`MARGIN`]), every number a
/// number, objects and things within [`SCALE`], an entrance no wider or deeper than the area. The request body says all of it, and an
/// object scaled by 1e5 or placed a million metres away has the export's footprint and shadow grids loop over millions of cells
/// (a 3 by 3 area's check was killed out of memory at 3 GB).
fn in_range(hm: &Heightmap) -> Result<()> {
    let (w, h) = (hm.tiles as f32 * 10.0, hm.tiles_y as f32 * 10.0);
    let inside = |x: f32, y: f32| (-MARGIN..=w + MARGIN).contains(&x) && (-MARGIN..=h + MARGIN).contains(&y);
    // (Objects may stand on the halo: the neighbour's trees in the edge scenery.)
    let reach = hm.reach().max(MARGIN);
    let on_ground = |x: f32, y: f32| (-reach..=w + reach).contains(&x) && (-reach..=h + reach).contains(&y);
    let at = |x: f32, y: f32| format!("({x}, {y})");
    for o in &hm.objects {
        let what = || format!("object {} at {}", o.model, at(o.x, o.y));
        anyhow::ensure!(on_ground(o.x, o.y), "{}: outside the {w} by {h} m area and its halo", what());
        anyhow::ensure!(o.z.is_finite() && o.bearing.is_finite(), "{}: its height and bearing must be numbers", what());
        anyhow::ensure!(o.tilt.iter().all(|v| v.is_finite()), "{}: its tilt must be numbers", what());
        anyhow::ensure!(SCALE.contains(&o.scale), "{}: its size is {}, not {} to {}", what(), o.scale, SCALE.start(), SCALE.end());
    }
    for t in &hm.things {
        anyhow::ensure!(inside(t.x, t.y), "thing {} at {}: outside the {w} by {h} m area", t.id, at(t.x, t.y));
        anyhow::ensure!(t.bearing.is_finite(), "thing {}: its bearing must be a number", t.id);
        anyhow::ensure!(RAISE.contains(&t.raise), "thing {}: its raise is {}, not {} to {}", t.id, t.raise, RAISE.start(), RAISE.end());
        anyhow::ensure!(t.tilt.iter().all(|v| v.is_finite()), "thing {}: its tilt must be numbers", t.id);
        anyhow::ensure!(SCALE.contains(&t.scale), "thing {}: its size is {}, not {} to {}", t.id, t.scale, SCALE.start(), SCALE.end());
        if let Some(p) = t.outline.iter().find(|p| !inside(p[0], p[1])) {
            bail!("thing {}: its outline point {} is outside the {w} by {h} m area", t.id, at(p[0], p[1]));
        }
    }
    for e in &hm.entrances {
        anyhow::ensure!(inside(e.x, e.y), "the entrance at {}: outside the {w} by {h} m area", at(e.x, e.y));
        anyhow::ensure!(
            e.dir.is_finite() && e.floor.is_finite() && e.width > 0.0 && e.width <= w.max(h) && e.depth > 0.0 && e.depth <= w.max(h),
            "the entrance at {}: its direction and floor must be numbers, its width and depth more than 0 and at most the area's side",
            at(e.x, e.y)
        );
    }
    for a in &hm.ambience {
        let what = || format!("ambience {} at {}", a.kind, at(a.x, a.y));
        anyhow::ensure!(inside(a.x, a.y), "{}: outside the {w} by {h} m area", what());
        anyhow::ensure!(a.z.is_finite() && a.bearing.is_finite(), "{}: its height and bearing must be numbers", what());
        anyhow::ensure!(SCALE.contains(&a.scale), "{}: its size is {}, not {} to {}", what(), a.scale, SCALE.start(), SCALE.end());
    }
    // (A canvas piece has the whole of a wall that crosses into it, however far it goes on in the next: its stones and gates are
    // then the same on both sides of the cut. An area of its own has halo at most.)
    let cut = hm.halo.as_ref().is_some_and(|h| h.cuts.contains(&true));
    for (k, wall) in hm.walls.iter().enumerate().filter(|_| !cut) {
        if let Some(p) = wall.points.iter().find(|p| !on_ground(p[0], p[1])) {
            bail!("wall {k}: its point {} is outside the {w} by {h} m area and its halo", at(p[0], p[1]));
        }
    }
    for (k, f) in hm.falls.iter().enumerate() {
        anyhow::ensure!(f.lip.len() <= MAX_FALL_POINTS, "waterfall {k}: its lip has more than {MAX_FALL_POINTS} points");
        if let Some(p) = f.lip.iter().find(|p| !inside(p[0], p[1])) {
            bail!("waterfall {k}: its lip point {} is outside the {w} by {h} m area", at(p[0], p[1]));
        }
    }
    for (k, v) in [("roof", hm.roof), ("shadow", hm.shadow)] {
        anyhow::ensure!(v.is_none_or(f32::is_finite), "the {k} must be a number");
    }
    Ok(())
}

/// A body of water: filled from sample (i, j) to `level`, within `bounds` (samples i0, j0, i1, j1, inclusive) if given: an imported
/// area's water stays where its tiles drew it.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    /// The sample it fills from: column.
    pub i: usize,
    /// The sample it fills from: row.
    pub j: usize,
    /// The water's height (m).
    pub level: f64,
    /// The samples it may fill (i0, j0, i1, j1, inclusive); None: as far as it flows.
    pub bounds: Option<[usize; 4]>,
}

/// A waterfall drawn by hand (Draw > Waterfall): its lip, a line of area points; how far it falls at most (m; 0: until it lands);
/// whether it gets a sound at its foot.
#[derive(Clone, Debug, PartialEq)]
pub struct Fall {
    pub lip: Vec<[f32; 2]>,
    pub height: f32,
    pub sound: bool,
}

/// The waterfalls in an area header's `falls` list (`[{ "lip": [[x, y], ...], "height": 6, "sound": true }]`); none without one.
pub fn falls_of(list: &serde_json::Value) -> Result<Vec<Fall>> {
    let Some(items) = list.as_array() else { return Ok(Vec::new()) };
    items
        .iter()
        .enumerate()
        .map(|(k, f)| {
            let lip: Option<Vec<[f32; 2]>> =
                f["lip"].as_array().and_then(|a| a.iter().map(|p| Some([p[0].as_f64()? as f32, p[1].as_f64()? as f32])).collect());
            let lip = lip.filter(|l| l.len() >= 2 && l.iter().all(|p| p.iter().all(|v| v.is_finite())));
            let lip = lip.with_context(|| format!("waterfall {k}: its lip needs two or more points [x, y]"))?;
            let height = f["height"].as_f64().unwrap_or(0.0) as f32;
            anyhow::ensure!(height.is_finite() && (0.0..=200.0).contains(&height), "waterfall {k}: its height is 0 to 200 m");
            Ok(Fall { lip, height, sound: f["sound"].as_bool().unwrap_or(true) })
        })
        .collect()
}

/// A water body's seed sample index from `v`: a coast's sea past the area's edge is seeded there, below 0 without the halo, and
/// floods nothing then (out of the grid).
pub fn seed_of(v: &serde_json::Value) -> Option<usize> {
    v.as_i64().map(|x| usize::try_from(x).unwrap_or(usize::MAX))
}

/// A water body's `bounds` (`[i0, j0, i1, j1]`), if it has four. A coast's sea may run out past the area's edge, its bounds
/// then below 0: they stop at the grid's edge.
pub fn bounds_of(v: &serde_json::Value) -> Option<[usize; 4]> {
    let v: Vec<usize> = v.as_array().filter(|a| a.len() == 4)?.iter().filter_map(|x| x.as_i64().map(|x| x.max(0) as usize)).collect();
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

/// Each sample's water level (NaN: dry): each body floods from its sample through 4-connected samples lower than its level (within its
/// bounds); where bodies meet, the higher level.
pub fn flood(heights: &[f32], n: usize, bodies: &[Body]) -> Vec<f32> {
    // n samples a row; as many rows as the heights hold.
    let rows = heights.len() / n.max(1);
    let mut level = vec![f32::NAN; heights.len()];
    let mut seen = vec![false; heights.len()];
    for b in bodies {
        let (i, j, l) = (b.i, b.j, b.level);
        if i >= n || j >= rows {
            continue;
        }
        let [i0, j0, i1, j1] = b.bounds.unwrap_or([0, 0, n - 1, rows - 1]);
        seen.iter_mut().for_each(|s| *s = false);
        let mut stack = vec![j * n + i];
        while let Some(k) = stack.pop() {
            let (x, y) = (k % n, k / n);
            if seen[k] || f64::from(heights[k]) >= l || x < i0 || x > i1 || y < j0 || y > j1 {
                continue;
            }
            seen[k] = true;
            if level[k].is_nan() || level[k] < l as f32 {
                level[k] = l as f32;
            }
            if x > 0 {
                stack.push(k - 1);
            }
            if x + 1 < n {
                stack.push(k + 1);
            }
            if y > 0 {
                stack.push(k - n);
            }
            if y + 1 < rows {
                stack.push(k + n);
            }
        }
    }
    level
}

/// Water shallower than this (m) is dry ground to walk and paint: the game's water shader draws it almost clear, so it reads as
/// dry until a footstep ripples it. The editor has the same (area.js). It still joins the water when it floods, so a shallow ford
/// doesn't split a river in two.
pub const WET_DEPTH: f32 = 0.15;

/// How far (m) the water's surface dips under dry ground a little lower than its level ([`Heightmap::cell_surface`]): well past
/// the ground's 1 cm tolerance near water (generator/simplify.rs), so the ground hides it.
pub const DROP_DIP: f32 = 0.1;

/// The most (m) a cell's water slopes down to a corner lower than its level ([`Heightmap::cell_surface`]); past it the water
/// ends at the corners on its level instead.
pub const DROP_SLOPE: f32 = 0.3;

/// A rock sample is void from this far below its ceiling up.
pub const VOID_BELOW: f32 = 0.3;

/// Makes the roof follow the floor: every sample's ceiling is the height of the nearest open (not rock) sample plus
/// `clearance`, never over the `roof`, and the rock samples are cut down to it. Returns the ceilings.
pub fn fit_ceiling(data: &mut [f32], width: usize, roof: f32, clearance: f32) -> Vec<f32> {
    let height = data.len() / width;
    let open: Vec<bool> = data.iter().map(|&h| h < roof - VOID_BELOW).collect();
    let mut from = vec![usize::MAX; data.len()];
    let mut queue = std::collections::VecDeque::new();
    for k in 0..data.len() {
        if open[k] {
            from[k] = k;
            queue.push_back(k);
        }
    }
    while let Some(k) = queue.pop_front() {
        let (i, j) = ((k % width) as i64, (k / width) as i64);
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || a >= width as i64 || b >= height as i64 {
                continue;
            }
            let n = b as usize * width + a as usize;
            if from[n] == usize::MAX {
                from[n] = from[k];
                queue.push_back(n);
            }
        }
    }
    // No open ground at all: the flat roof stays.
    let ceiling: Vec<f32> =
        (0..data.len()).map(|k| if from[k] == usize::MAX { roof } else { (data[from[k]] + clearance).min(roof) }).collect();
    for k in 0..data.len() {
        if !open[k] {
            data[k] = ceiling[k].min(data[k]);
        }
    }
    ceiling
}

/// How high (m) over the floor a cave's black rock tops are drawn at most. The game's camera looks down over them: as high as a
/// taller roof, they hid a passage 8 m wide whole (10 m up) and half a hall (14 m up). The walls and the ceiling still go up to the
/// roof, their faces seen from inside only.
pub const CAP: f32 = 6.0;

/// The height each of `n` samples' black rock top is drawn at: [`CAP`] over the floor, which lies `over` under the flat `roof`, or
/// `clearance` under a `ceiling` that follows it. Empty when that is no lower than the roof anywhere.
fn caps(n: usize, roof: f32, over: f32, ceiling: &[f32], clearance: f32) -> Vec<f32> {
    // (a ceiling the roof cut off is nearer its floor than `clearance`: no lower than over the floor caves are dug down to)
    let cap: Vec<f32> = if ceiling.is_empty() {
        vec![roof - over + CAP; n]
    } else {
        let at = |c: f32| if c < roof { c - clearance + CAP } else { roof - over.min(clearance) + CAP };
        ceiling.iter().map(|&c| at(c).min(roof)).collect()
    };
    let top = |k: usize| ceiling.get(k).copied().unwrap_or(roof);
    if (0..n).any(|k| cap[k] < top(k) - 0.01) { cap } else { Vec::new() }
}

/// How far a chasm drops under its rim (m). Deep enough that its walls fade to black well before the bottom and that the game's
/// fog (outdoor areas start it at 20 to 40 m from the camera) takes the rest; the floor is black anyway, so no camera angle shows
/// one. The editor's `CHASM_DEPTH` is the same.
pub const CHASM_DEPTH: f32 = 20.0;

/// Ground more than this under its rim (m) is in a chasm: nothing walks there.
pub const CHASM_BELOW: f32 = 0.3;

/// The most points a waterfall's lip may have (a lip of the editor's curve points, 64 anchors' worth).
const MAX_FALL_POINTS: usize = 4096;

/// The most chasm runs a header may list: one a sample, on the largest area (32 by 32 tiles) with the widest halo.
const MAX_CHASM_RUNS: usize = (513 + 2 * 80) * (513 + 2 * 80);

/// The chasm samples of a header's `chasm` list (runs of `[first, count]` over `samples` samples; null or missing: none).
pub fn chasm_of(list: &serde_json::Value, samples: usize) -> Result<Vec<bool>> {
    let mut mask = vec![false; samples];
    if list.is_null() {
        return Ok(mask);
    }
    let runs = list.as_array().context("chasm: a list of [first, count] runs")?;
    anyhow::ensure!(runs.len() <= MAX_CHASM_RUNS, "chasm: {} runs, at most {MAX_CHASM_RUNS}", runs.len());
    for r in runs {
        let (Some(first), Some(count)) = (r.get(0).and_then(serde_json::Value::as_u64), r.get(1).and_then(serde_json::Value::as_u64))
        else {
            bail!("chasm: each run is [first, count], not {r}");
        };
        let (first, count) = (first as usize, count as usize);
        anyhow::ensure!(
            first.checked_add(count).is_some_and(|end| end <= samples),
            "chasm: the run [{first}, {count}] goes past the area's {samples} samples"
        );
        mask[first..first + count].iter_mut().for_each(|c| *c = true);
    }
    Ok(mask)
}

/// The last row of `lightcolor.2da` a tile's main light may take (`TILE_MAIN_LIGHT_COLOR_ORANGE`).
pub const MAX_LIGHT: u64 = 31;

/// The walk surfaces a walkable top can have (`walkSurface`), by name, and their surfacemat.2da rows.
pub const WALK_SURFACES: [(&str, u32); 8] =
    [("stone", 4), ("wood", 5), ("dirt", 1), ("grass", 3), ("carpet", 9), ("metal", 10), ("sand", 20), ("snow", 19)];

/// The surfacemat.2da row of walk surface `name` (stone when none or unknown).
pub fn surface_row(name: Option<&str>) -> u32 {
    WALK_SURFACES.iter().find(|(n, _)| Some(*n) == name).map_or(4, |(_, r)| *r)
}

/// The tile lights of a header's `lights` list (a `[light1, light2]` pair for each of `tiles` tiles; null or missing: none, and
/// none when every one is black).
pub fn lights_of(list: &serde_json::Value, tiles: usize) -> Result<Vec<[u8; 2]>> {
    if list.is_null() {
        return Ok(Vec::new());
    }
    let pairs = list.as_array().context("lights: a list of [light1, light2] pairs, one a tile")?;
    anyhow::ensure!(pairs.len() == tiles, "lights: {} pairs for the area's {tiles} tiles", pairs.len());
    let lights = pairs
        .iter()
        .map(|p| {
            let row = |k: usize| p.get(k).and_then(serde_json::Value::as_u64).filter(|&c| c <= MAX_LIGHT).map(|c| c as u8);
            match (p.as_array().map(Vec::len), row(0), row(1)) {
                (Some(2), Some(a), Some(b)) => Ok([a, b]),
                _ => bail!("lights: each tile's is [light1, light2], rows 0 to {MAX_LIGHT} of lightcolor.2da, not {p}"),
            }
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(if lights.iter().all(|l| *l == [0, 0]) { Vec::new() } else { lights })
}

/// Drops the chasm (`chasm`, one flag a sample, rows `width` wide): every chasm sample's rim is the height of the nearest sample
/// that is not in it (breadth first, east, west, north, south in turn, as [`fit_ceiling`] and the editor's `chasmFit` go), and
/// it is lowered to [`CHASM_DEPTH`] under that rim. A cave's `rock` (one flag a sample; empty outdoors) is never a rim: a chasm
/// against a wall drops under the floor beside it, and the rock's own rim is that floor, so the wall stays lit down to the floor
/// ([`Heightmap::chasm_fall`]). Returns each sample's rim (an open sample's is its own height; with no open sample at all,
/// every sample's own).
pub fn fit_chasm(data: &mut [f32], width: usize, chasm: &[bool], rock: &[bool]) -> Vec<f32> {
    let height = data.len() / width;
    let mut from = vec![usize::MAX; data.len()];
    let mut queue = std::collections::VecDeque::new();
    let floor = |k: usize| !chasm[k] && !rock.get(k).copied().unwrap_or(false);
    // (no floor outside the chasm at all: the rock is its rim after all)
    let any_floor = (0..data.len()).any(floor);
    for k in 0..data.len() {
        if if any_floor { floor(k) } else { !chasm[k] } {
            from[k] = k;
            queue.push_back(k);
        }
    }
    while let Some(k) = queue.pop_front() {
        let (i, j) = ((k % width) as i64, (k / width) as i64);
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || a >= width as i64 || b >= height as i64 {
                continue;
            }
            let n = b as usize * width + a as usize;
            if from[n] == usize::MAX {
                from[n] = from[k];
                queue.push_back(n);
            }
        }
    }
    let rim: Vec<f32> = (0..data.len()).map(|k| if from[k] == usize::MAX { data[k] } else { data[from[k]] }).collect();
    for k in 0..data.len() {
        if chasm[k] {
            data[k] = rim[k] - CHASM_DEPTH;
        }
    }
    rim
}

/// A sample cell rising more than this (m) is an interior's wall ([`Heightmap::upright`]): a room's is its whole height, a ramp's
/// rise is under a metre.
const WALL_RISE: f32 = 1.5;

/// [`Heightmap::upright`] along one axis: where a vertex at `u` goes (samples `spacing` apart, vertices `step` apart, `h` the
/// height along the axis), where its height is read, and where its paint is. In a wall's cell: onto the foot, the top's height and
/// paint. On the foot (the floor's vertex nearest it, moved onto it, or one on it already): the floor's height, the top's paint,
/// so the wall's face takes the wall's paint down to the floor (the floor's own faces are baked, not painted by vertex). Else where
/// it is.
fn upright_axis(u: f32, spacing: f32, step: f32, h: impl Fn(f32) -> f32) -> (f32, f32, f32) {
    const EPS: f32 = 1e-3;
    let i = (u / spacing).floor();
    let (a, b) = (i * spacing, (i + 1.0) * spacing);
    let wall = |p: f32, q: f32| h(q) - h(p) > WALL_RISE;
    if u - a > EPS && b - u > EPS {
        if wall(a, b) {
            return (a, b, b);
        }
        if wall(b, a) {
            return (b, a, a);
        }
    }
    let on = (u / spacing).round() * spacing;
    if (u - on).abs() <= EPS {
        for top in [on - spacing, on + spacing] {
            if wall(on, top) {
                return (u, u, top);
            }
        }
    }
    if u - a > EPS && u - a < step - EPS && wall(a, a - spacing) {
        return (a, a, a - spacing);
    }
    if b - u > EPS && b - u < step - EPS && wall(b, b + spacing) {
        return (b, b, b + spacing);
    }
    (u, u, u)
}

impl Heightmap {
    /// Its export settings, the debugging switches applied ([`crate::export_settings`]).
    pub fn export_settings(&self) -> crate::export_settings::Settings {
        crate::export_settings::Settings::of(self.export.as_ref(), self.atmosphere.as_ref())
    }

    /// Whether its shade maps and baked objects take the sun's shadows, or only the sky's shade: none underground, nor where the
    /// area turns them off ([`crate::export_settings::Settings::sun_shadows`]).
    pub fn sun(&self) -> bool {
        !self.underground && self.export_settings().sun_shadows
    }

    /// How its tiles of several textures are drawn in the game ([`crate::atmosphere::Ground`]).
    pub fn ground(&self) -> crate::atmosphere::Ground {
        self.export_settings().ground
    }

    /// Whether its baked pictures are encoded for a smaller download.
    pub fn smaller_download(&self) -> bool {
        self.export_settings().smaller_download
    }

    /// The grids samples are read from: the halo's when there is one, else the area's.
    fn grids(&self) -> Grids<'_> {
        match &self.halo {
            Some(h) => Grids {
                n: h.n,
                width: h.width,
                height: h.height,
                data: &h.data,
                materials: &h.materials,
                blend: &h.blend,
                water: &h.water,
                rim: &h.rim,
                ceiling: &h.ceiling,
                cap: &h.cap,
            },
            None => Grids {
                n: 0,
                width: self.width,
                height: self.height,
                data: &self.data,
                materials: &self.materials,
                blend: &self.blend,
                water: &self.water,
                rim: &self.rim,
                ceiling: &self.ceiling,
                cap: &self.cap,
            },
        }
    }

    /// How large the area is (m), east and north.
    pub fn size(&self) -> [f32; 2] {
        [self.tiles, self.tiles_y].map(|t| t as f32 * crate::generator::TILE)
    }

    /// How far beyond the area's edge its ground reaches (m): the halo's, 0 without one.
    pub fn reach(&self) -> f32 {
        self.halo.as_ref().map_or(0.0, |h| h.n as f32 * self.spacing)
    }

    /// Area point (x, y) on the sample grid of `g`: the sample south-west of it (clamped so its north-east neighbour is in the
    /// grid) and how far towards that neighbour it lies.
    fn cell(&self, g: &Grids<'_>, x: f32, y: f32) -> (usize, usize, f32, f32) {
        let fx = (x / self.spacing + g.n as f32).clamp(0.0, (g.width - 1) as f32);
        let fy = (y / self.spacing + g.n as f32).clamp(0.0, (g.height - 1) as f32);
        let (ix, iy) = ((fx.floor() as usize).min(g.width - 2), (fy.floor() as usize).min(g.height - 2));
        (ix, iy, fx - ix as f32, fy - iy as f32)
    }

    /// A grid's value at area point (x, y), bilinear.
    fn bilinear(&self, g: &Grids<'_>, x: f32, y: f32, v: impl Fn(usize) -> f32) -> f32 {
        let (ix, iy, tx, ty) = self.cell(g, x, y);
        let k = |i: usize, j: usize| v(j * g.width + i);
        let a = k(ix, iy) + (k(ix + 1, iy) - k(ix, iy)) * tx;
        let b = k(ix, iy + 1) + (k(ix + 1, iy + 1) - k(ix, iy + 1)) * tx;
        a + (b - a) * ty
    }

    /// Area sample (i, j)'s index in the grid of `g`, clamped to it (negative and past the area's last: the halo's samples).
    fn index(g: &Grids<'_>, i: i64, j: i64) -> usize {
        let (i, j) = ((i + g.n as i64).clamp(0, g.width as i64 - 1) as usize, (j + g.n as i64).clamp(0, g.height as i64 - 1) as usize);
        j * g.width + i
    }

    /// The height of area sample (i, j), the halo's beyond the area (clamped to the ground there is).
    pub fn sample_height(&self, i: i64, j: i64) -> f32 {
        let g = self.grids();
        g.data[Self::index(&g, i, j)]
    }

    /// How far (x, y) is under its chasm's rim (m, bilinear): 0 on open ground, [`CHASM_DEPTH`] on a chasm's floor; 0 with no chasm.
    pub fn chasm_depth(&self, x: f32, y: f32) -> f32 {
        let g = self.grids();
        if g.rim.is_empty() {
            return 0.0;
        }
        self.bilinear(&g, x, y, |k| g.rim[k] - g.data[k]).max(0.0)
    }

    /// [`Heightmap::chasm_depth`] not cut at 0: a cave's rock is its height over the nearest floor under 0, so a wall from it
    /// down into a chasm fades from the floor's level, not from the rock's top.
    pub fn chasm_fall(&self, x: f32, y: f32) -> f32 {
        let g = self.grids();
        if g.rim.is_empty() {
            return 0.0;
        }
        self.bilinear(&g, x, y, |k| g.rim[k] - g.data[k])
    }

    /// Whether (x, y) is in a chasm: more than [`CHASM_BELOW`] under its rim.
    pub fn in_chasm(&self, x: f32, y: f32) -> bool {
        self.chasm_depth(x, y) > CHASM_BELOW
    }

    /// The ceiling at area coordinates: where the rock tops out (bilinear), the flat roof if it does not follow the floor.
    pub fn roof_at(&self, x: f32, y: f32) -> Option<f32> {
        let g = self.grids();
        if g.ceiling.is_empty() {
            return self.roof;
        }
        Some(self.bilinear(&g, x, y, |k| g.ceiling[k]))
    }

    /// `z`, a height at area coordinates, as the black over a cave's rock draws it: a rock top (up to its ceiling) down at its cap.
    pub fn capped(&self, x: f32, y: f32, z: f32) -> f32 {
        let g = self.grids();
        if g.cap.is_empty() || self.roof_at(x, y).is_none_or(|r| z < r - VOID_BELOW) {
            return z;
        }
        z.min(self.bilinear(&g, x, y, |k| g.cap[k]))
    }

    /// The water level over sample (i, j), if it is under [`WET_DEPTH`] or more of water (clamped; the halo's beyond the area).
    pub fn water_level(&self, i: i64, j: i64) -> Option<f32> {
        let g = self.grids();
        let k = Self::index(&g, i, j);
        g.water.get(k).copied().filter(|l| l - g.data[k] >= WET_DEPTH)
    }

    /// The level of the water's surface over sample (i, j), the shallows under [`WET_DEPTH`] included, if it is under any
    /// (clamped; the halo's beyond the area). The water is drawn from these: cut where the shallows dry ([`Self::water_level`]),
    /// its edge stepped along the samples' grid instead of following the shore.
    pub fn surface_level(&self, i: i64, j: i64) -> Option<f32> {
        let g = self.grids();
        g.water.get(Self::index(&g, i, j)).copied().filter(|l| !l.is_nan())
    }

    /// The water's surface over the cell whose low corner is sample (i, j), if any of its corners (i, j), (i + 1, j),
    /// (i + 1, j + 1), (i, j + 1) is under water: a quad per level of water there, each corner as (u, v, z), u and v 0 or 1
    /// across the cell. A corner on its level, or under ground standing higher, is at the level (running on under the bank).
    /// One a little lower ([`DROP_SLOPE`]) is where it is, the surface sloping down to it: to its own water's level, or a dip
    /// under its dry ground ([`DROP_DIP`]). One further down (past a stream's step, or ground beyond a body's bounds) is
    /// moved onto a neighbour on the level, so the water ends there and the fall's curtain carries it over the lip: drawn
    /// flat it hung in the air out over the drop, and sloped down to the foot it stood out in front of the step.
    pub fn cell_surface(&self, i: i64, j: i64) -> Vec<[[f32; 3]; 4]> {
        const UV: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
        let levels = corners.map(|(a, b)| self.surface_level(a, b));
        let ground = corners.map(|(a, b)| self.sample_height(a, b));
        let mut todo: Vec<f32> = levels.iter().flatten().copied().collect();
        todo.sort_by(|a, b| b.total_cmp(a));
        todo.dedup();
        let mut served = [false; 4];
        let mut out = Vec::new();
        for top in todo {
            // (a lower level whose corners a higher one's slope already reached has nothing left to draw)
            if (0..4).all(|k| levels[k] != Some(top) || served[k]) {
                continue;
            }
            // Each corner's height on this level's surface, or None where it is too far down.
            let z: [Option<f32>; 4] = std::array::from_fn(|k| match levels[k] {
                Some(l) if l == top => Some(top),
                _ if ground[k] >= top => Some(top),
                Some(l) if l > top => None,
                Some(l) => (top - l <= DROP_SLOPE).then_some(l),
                None => (top - ground[k] <= DROP_SLOPE).then_some(ground[k] - DROP_DIP),
            });
            // A corner too far down moves onto a neighbour on the cell's edge that isn't: with three corners left, the cell's
            // water is a triangle; with two or fewer it ends along an edge or the diagonal, nothing to draw.
            if z.iter().flatten().count() < 3 {
                continue;
            }
            for k in 0..4 {
                served[k] |= z[k].is_some() && levels[k].is_some_and(|l| l < top);
            }
            out.push(std::array::from_fn(|k| {
                let from = [k, (k + 3) % 4, (k + 1) % 4].into_iter().find(|&c| z[c].is_some()).unwrap_or(k);
                [UV[from][0], UV[from][1], z[from].unwrap_or(top)]
            }));
        }
        out
    }

    /// The water's surface at area point (x, y): the nearest sample's [`Self::surface_level`].
    pub fn surface_at(&self, x: f32, y: f32) -> Option<f32> {
        self.surface_level((x / self.spacing).round() as i64, (y / self.spacing).round() as i64)
    }

    /// Water at area point (x, y): the nearest sample's level, if wet.
    pub fn water_at(&self, x: f32, y: f32) -> Option<f32> {
        self.water_level((x / self.spacing).round() as i64, (y / self.spacing).round() as i64)
    }

    /// The painted texture (palette index) of sample (i, j), clamped (the halo's beyond the area).
    pub fn material(&self, i: i64, j: i64) -> u8 {
        let g = self.grids();
        g.materials.get(Self::index(&g, i, j)).copied().unwrap_or(0)
    }

    /// Sample (i, j)'s second texture and its weight, clamped (the halo's beyond the area); [0, 0] where there is none.
    pub fn blend(&self, i: i64, j: i64) -> [u8; 2] {
        let g = self.grids();
        g.blend.get(Self::index(&g, i, j)).copied().unwrap_or([0, 0])
    }

    /// Whether the area has paint: an unpainted one takes the default textures.
    pub fn painted(&self) -> bool {
        !self.materials.is_empty()
    }

    /// Bilinear height at area coordinates (clamped to the grid; the halo's ground beyond the area).
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let g = self.grids();
        self.bilinear(&g, x, y, |k| g.data[k])
    }

    /// The swimmer's walk height at area coordinates: each sample [`SWIM_DEPTH`] under its water's surface or its ground, whichever
    /// is higher (deeper in a short swimmers' band: [`swim_z`]), bilinear between them, so it meets the bank and a step between
    /// water levels as a slope, never a gap.
    pub fn swim_at(&self, x: f32, y: f32) -> f32 {
        let g = self.grids();
        let wade_to = self.wade_to();
        self.bilinear(&g, x, y, |k| match g.water.get(k) {
            Some(l) if !l.is_nan() => swim_z(g.data[k], *l, wade_to),
            _ => g.data[k],
        })
    }

    /// The area's diving floor ([`crate::dive`]); None unless its deep water is dived in. A shore is ground creatures walk in from:
    /// not where an object or a wall stands, nor past the area's edge (but over a canvas's cut).
    pub fn dive_floor(&self) -> Option<&crate::dive::Floor> {
        let g = self.grids();
        if g.water.is_empty() || self.deep_water() != DeepWater::Dive {
            return None;
        }
        if let Some(f) = self.walk_deep.floor.get() {
            return Some(f);
        }
        let scene = current().filter(|h| h.serial == self.serial).and_then(|_| crate::objects::scene());
        Some(self.walk_deep.floor.get_or_init(|| {
            let ground = crate::dive::Ground {
                width: g.width,
                spacing: self.spacing,
                bed: g.data,
                water: g.water,
                wade_to: self.wade_to(),
                deep_from: self.export_settings().deep_from(),
            };
            let place = |k: usize| ((k % g.width) as i64 - g.n as i64, (k / g.width) as i64 - g.n as i64);
            let beyond = |k: usize| {
                let (i, j) = place(k);
                [i < 0, i >= self.width as i64, j < 0, j >= self.height as i64]
            };
            let cuts = self.halo.as_ref().map_or([false; 4], |h| h.cuts);
            let shut = |k: usize| {
                let (i, j) = place(k);
                let (x, y) = (i as f32 * self.spacing, j as f32 * self.spacing);
                beyond(k).iter().zip(cuts).any(|(out, cut)| *out && !cut)
                    || self.in_chasm(x, y)
                    || (self.underground && self.roof_at(x, y).is_some_and(|r| self.at(x, y) >= r - VOID_BELOW))
                    || scene.as_ref().is_some_and(|s| s.blocks(x, y))
            };
            ground.floor(&shut, &|k| !beyond(k).contains(&true))
        }))
    }

    /// The walk height at area coordinates on the diving floor, bilinear between samples; None without one.
    pub fn dive_at(&self, x: f32, y: f32) -> Option<f32> {
        let floor = self.dive_floor()?;
        Some(self.bilinear(&self.grids(), x, y, |k| floor.z[k]))
    }

    /// Whether the sample nearest (x, y) is open water with a diving floor ([`crate::dive::Floor::open`]).
    pub fn dives(&self, x: f32, y: f32) -> bool {
        self.dive_floor()
            .is_some_and(|f| f.open[Self::index(&self.grids(), (x / self.spacing).round() as i64, (y / self.spacing).round() as i64)])
    }

    /// The area's water no creature can walk into, all of it at the diving floor's full depth: a point in each body and its size (m²).
    pub fn shoreless(&self) -> Vec<([f32; 2], f32)> {
        let g = self.grids();
        let at = |k: usize| [k % g.width, k / g.width].map(|i| (i as f32 - g.n as f32) * self.spacing);
        let bodies = self.dive_floor().map_or(&[][..], |f| &f.shoreless);
        bodies.iter().map(|&(k, n)| (at(k), n as f32 * self.spacing * self.spacing)).collect()
    }

    /// The water's surface height where the area walks deep water with a short swimmers' row and all its water lies at one level
    /// (crate::settings::WATER_Z_VAR); None with no such row, no water, or several levels, where no one height gives the depth.
    pub fn water_z(&self) -> Option<f32> {
        let s = self.export_settings();
        if s.deep_water == DeepWater::Blocked || s.deep_water_short_surface.is_none() {
            return None;
        }
        let mut levels = self.water.iter().filter(|l| !l.is_nan());
        let first = *levels.next()?;
        levels.all(|l| *l == first).then_some(first)
    }

    /// The area variables its module's scripts read: the water's height ([`Self::water_z`]), and where deep water is dived in, the
    /// surface and the bed ([`crate::settings::dive_vars`]).
    pub fn script_vars(&self) -> Vec<mg_gff::Struct> {
        let z = self.water_z().map(|z| serde_json::json!({ "name": crate::settings::WATER_Z_VAR, "type": "float", "value": z }));
        let vars: Vec<_> = z.into_iter().chain(self.dive_vars()).collect();
        match crate::settings::var_table(&vars) {
            Some(mg_gff::Value::List(list)) => list,
            _ => Vec::new(),
        }
    }

    /// The scripts know one surface: with water at several levels, the one most of it lies at. Water at another is land to them, as
    /// is what stands out of the water.
    fn dive_vars(&self) -> Vec<serde_json::Value> {
        if self.dive_floor().is_none() {
            return Vec::new();
        }
        let mut levels: Vec<(f32, usize)> = Vec::new();
        for l in self.water.iter().filter(|l| !l.is_nan()) {
            match levels.iter_mut().find(|(z, _)| (z - l).abs() < 0.05) {
                Some((_, n)) => *n += 1,
                None => levels.push((*l, 1)),
            }
        }
        let Some(&(z, _)) = levels.iter().max_by_key(|(_, n)| *n) else { return Vec::new() };
        let [w, h] = self.size();
        let cell = if w.max(h) > DIVE_FINE { 2.0 } else { 1.0 };
        let (cols, rows) = ((w / cell).round() as usize, (h / cell).round() as usize);
        let scene = current().filter(|h| h.serial == self.serial).and_then(|_| crate::objects::scene());
        let bed: Vec<f32> = (0..cols * rows)
            .map(|k| {
                let (x, y) = (((k % cols) as f32 + 0.5) * cell, ((k / cols) as f32 + 0.5) * cell);
                let wet = self.water_at(x, y).is_some_and(|l| (l - z).abs() < 0.05);
                // (a top over the water is a bridge: swum under)
                let top = scene.as_ref().and_then(|s| s.top_at(x, y)).map(|(t, _)| t).filter(|t| *t < z);
                let bed = self.at(x, y).max(top.unwrap_or(f32::MIN));
                if !wet || bed >= z || scene.as_ref().is_some_and(|s| s.blocks(x, y)) { f32::NAN } else { bed }
            })
            .collect();
        crate::settings::dive_vars(z, cell, cols, &bed)
    }

    /// How deep the bed is followed under its water at swim depth: the short swimmers' band's deepest bed when the area has that
    /// row and it is deeper than [`SWIM_DEPTH`]; None: the bed down to swim depth only.
    pub fn wade_to(&self) -> Option<f32> {
        self.walk_settings().1
    }

    fn walk_settings(&self) -> (DeepWater, Option<f32>) {
        *self.walk_deep.settings.get_or_init(|| {
            let s = self.export_settings();
            (s.deep_water, s.wade_to())
        })
    }

    /// How its deep water is walked ([`crate::export_settings::Settings::deep_water`]).
    pub fn deep_water(&self) -> DeepWater {
        self.walk_settings().0
    }

    /// Where a render mesh of vertices `step` metres apart puts its vertex for area point (x, y), and the point whose paint its
    /// steep faces take. In an interior, a wall rose across one sample (a room's edge), so the mesh drew it leaning by a sample's
    /// width: a door stood clear of it at the top and into it at the foot. There the vertices up the wall go onto its foot's line
    /// at the top's height and paint, and the floor's nearest onto that line too, so the wall stands upright on the room's edge.
    /// The foot's vertices take the top's paint as well: with the floor's, the wall's lower half took the floor's paint.
    /// A cave's dug walls keep their lean, but take the top's paint the same way. Elsewhere, the point itself at its bilinear
    /// height.
    pub fn upright(&self, x: f32, y: f32, step: f32) -> ([f32; 3], [f32; 2]) {
        if !self.underground {
            return ([x, y, self.at(x, y)], [x, y]);
        }
        let (px, hx, cx) = upright_axis(x, self.spacing, step, |u| self.at(u, y));
        let (py, hy, cy) = upright_axis(y, self.spacing, step, |v| self.at(x, v));
        if !self.interior {
            return ([x, y, self.at(x, y)], [cx, cy]);
        }
        ([px, py, self.at(hx, hy)], [cx, cy])
    }

    /// In an interior, area point (x, y) in a wall's cell moved onto the wall's foot, where the wall is drawn ([`Self::upright`]);
    /// elsewhere the point itself.
    pub fn wall_foot(&self, x: f32, y: f32) -> [f32; 2] {
        if !self.interior {
            return [x, y];
        }
        [upright_axis(x, self.spacing, 0.0, |u| self.at(u, y)).0, upright_axis(y, self.spacing, 0.0, |v| self.at(x, v)).0]
    }

    /// The ground a thing at area point (x, y) stands on: in an interior, one in a wall's cell stands at the wall's foot
    /// ([`Self::wall_foot`]), not up its slope; elsewhere the bilinear height.
    pub fn floor_at(&self, x: f32, y: f32) -> f32 {
        let [px, py] = self.wall_foot(x, y);
        self.at(px, py)
    }

    /// The ground's unit normal at area coordinates (x east, y north, z up), smooth across the whole area: each sample's
    /// ([`Self::normals`]), blended bilinearly between samples. The editor's view gives gentle ground the same normals
    /// (js/view.js, `updateNormals`), so slopes are textured alike in both ([`crate::triplanar`]); on steep ground they differ.
    /// With a halo, the samples on the area's edge take their slope across it, as the uncut ground has it. Beside a natural cave's
    /// notch, as if the cut under its roof were not there (js/view.js `updateNormals`), so the face beside it is lit as the face;
    /// not at a cut sample all of whose neighbours are cut too: the cut's edge rows are the notch's walls, seen beside the roof
    /// nearly edge on, and lit as the cut they showed as a dark line up from the arch.
    pub fn normal(&self, x: f32, y: f32) -> [f32; 3] {
        let g = self.grids();
        let each = &self.normals(&g).each;
        self.blended(&g, x, y, &|k| each[k])
    }

    /// [`Self::normal`] as the ground was before natural caves were cut under their roofs, there included: the ground their roofs
    /// are drawn as (js/view.js `groundRoof`).
    pub fn uncut_normal(&self, x: f32, y: f32) -> [f32; 3] {
        let g = self.grids();
        let n = self.normals(&g);
        self.blended(&g, x, y, &|k| n.uncut.get(&k).copied().unwrap_or(n.each[k]))
    }

    /// The samples' normals `at` (by grid index) round (x, y), blended bilinearly.
    fn blended(&self, g: &Grids<'_>, x: f32, y: f32, at: &dyn Fn(usize) -> [f32; 3]) -> [f32; 3] {
        let (ix, iy, tx, ty) = self.cell(g, x, y);
        let mut n = [0.0; 3];
        for (i, j, w) in
            [(ix, iy, (1.0 - tx) * (1.0 - ty)), (ix + 1, iy, tx * (1.0 - ty)), (ix, iy + 1, (1.0 - tx) * ty), (ix + 1, iy + 1, tx * ty)]
        {
            let s = at(j * g.width + i);
            for k in 0..3 {
                n[k] += s[k] * w;
            }
        }
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|c| c / len)
    }

    /// Each sample's unit normal, on the grid of `g`. On gentle ground, its slope between its neighbours. Where a steep face runs
    /// across the samples' grid at a slant (a river's bank), that slope swings from one sample to the next with how the face crosses
    /// them, and the game's sun drew it as dark blotches along the face. Steep ground takes the slope over [`WIDE`] samples each way
    /// instead, blended in between [`GENTLE_NZ`] and [`STEEP_NZ`] of that wide slope's tilt. Made once for every sample, on first
    /// use; those near a cave's hidden cut again with it filled (hidden samples are few).
    fn normals(&self, g: &Grids<'_>) -> &Normals {
        self.normals.get_or_init(|| {
            let mut each: Vec<[f32; 3]> =
                (0..g.height).flat_map(|j| (0..g.width).map(move |i| (i, j))).map(|(i, j)| self.sample_normal(g, g.data, i, j)).collect();
            let hidden = crate::generator::entrance::hidden_cut(
                &self.entrances,
                [self.width, self.height],
                &|i, j| self.sample_height(i, j),
                &|x, y| self.at(x, y),
            );
            let mut uncut = std::collections::HashMap::new();
            if hidden.is_empty() {
                return Normals { each, uncut };
            }
            let mut data = g.data.to_vec();
            for (&(i, j), &h) in &hidden {
                data[Self::index(g, i, j)] = h;
            }
            let (n, reach) = (g.n as i64, WIDE as i64 + 1);
            let near: std::collections::BTreeSet<(i64, i64)> = hidden
                .keys()
                .flat_map(|&(i, j)| (-reach..=reach).flat_map(move |dj| (-reach..=reach).map(move |di| (i + di, j + dj))))
                .filter(|&(i, j)| (0..g.width as i64).contains(&(i + n)) && (0..g.height as i64).contains(&(j + n)))
                .collect();
            for (i, j) in near {
                let k = Self::index(g, i, j);
                let filled = self.sample_normal(g, &data, (i + n) as usize, (j + n) as usize);
                uncut.insert(k, filled);
                let inside = (-1..=1).all(|dj| (-1..=1).all(|di| hidden.contains_key(&(i + di, j + dj))));
                if !inside {
                    each[k] = filled;
                }
            }
            Normals { each, uncut }
        })
    }

    /// Sample (i, j)'s unit normal on the grid of `g`, of the heights `data` on it ([`Self::normals`]).
    fn sample_normal(&self, g: &Grids<'_>, data: &[f32], i: usize, j: usize) -> [f32; 3] {
        let (near, wide) = (self.slope_normal(g, data, i, j, 0), self.slope_normal(g, data, i, j, WIDE));
        let t = ((wide[2] - GENTLE_NZ) / (STEEP_NZ - GENTLE_NZ)).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let n: [f32; 3] = std::array::from_fn(|k| near[k] + (wide[k] - near[k]) * t);
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|c| c / len)
    }

    /// Sample (i, j)'s unit normal from its rise per metre east and north between its neighbours, of the heights averaged over
    /// `r` samples each way (0: the heights themselves). Near the grid's edge the average takes fewer, as many on each side, so a
    /// plane's normal stays the plane's.
    fn slope_normal(&self, g: &Grids<'_>, data: &[f32], i: usize, j: usize, r: usize) -> [f32; 3] {
        let (width, height) = (g.width, g.height);
        let mean = |i: usize, j: usize| {
            let (ri, rj) = (r.min(i).min(width - 1 - i), r.min(j).min(height - 1 - j));
            let mut sum = 0.0;
            for y in j - rj..=j + rj {
                sum += data[y * width + i - ri..=y * width + i + ri].iter().sum::<f32>();
            }
            sum / ((2 * ri + 1) * (2 * rj + 1)) as f32
        };
        let (w, e, s, n) = (i.saturating_sub(1), (i + 1).min(width - 1), j.saturating_sub(1), (j + 1).min(height - 1));
        let east = (mean(e, j) - mean(w, j)) / ((e - w) as f32 * self.spacing);
        let north = (mean(i, n) - mean(i, s)) / ((n - s) as f32 * self.spacing);
        let len = (east * east + north * north + 1.0).sqrt();
        [-east / len, -north / len, 1.0 / len]
    }
}

#[cfg(test)]
pub(crate) use tests::plain;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_straight_line_is_measured_as_before_and_a_bent_one_along_its_curve() {
        // No bends: from (16, 25) to (44, 25), along and across as a straight bridge always was, beyond its ends too.
        let straight = Line::of([16.0, 25.0], &[], [44.0, 25.0]);
        assert_eq!(straight.length(), 28.0);
        assert_eq!(straight.frame(20.0, 26.0), (4.0, 1.0));
        assert_eq!(straight.frame(10.0, 24.0), (-6.0, -1.0));
        assert_eq!(straight.at(4.0, 1.0), [20.0, 26.0]);
        assert_eq!(straight.tightest(), f32::INFINITY);
        // Bent through (30, 35): longer than its chord, through its bend point, and every point round trips.
        let bent = Line::of([16.0, 25.0], &[[30.0, 35.0]], [44.0, 25.0]);
        assert!(bent.length() > 30.0 && bent.length() < 36.0, "{}", bent.length());
        let (s, t) = bent.frame(30.0, 35.0);
        assert!(t.abs() < 0.05 && (s - bent.length() / 2.0).abs() < 0.3, "the bend point on it, halfway: {s} {t}");
        for s in [2.0, 9.0, 17.0, 25.0, 31.0] {
            for t in [-1.5, 0.0, 1.5] {
                let p = bent.at(s, t);
                let (s2, t2) = bent.frame(p[0], p[1]);
                assert!((s2 - s).abs() < 0.05 && (t2 - t).abs() < 0.05, "({s}, {t}) came back as ({s2}, {t2})");
            }
        }
        // Its direction turns smoothly: no jump between neighbouring stations.
        let turn = |a: [f32; 2], b: [f32; 2]| (a[0] * b[0] + a[1] * b[1]).clamp(-1.0, 1.0).acos().to_degrees();
        let mut s = 0.0;
        while s < bent.length() - 0.25 {
            assert!(turn(bent.tangent(s), bent.tangent(s + 0.25)) < 5.0, "a jump at {s}");
            s += 0.25;
        }
        assert!(bent.tightest() > bend_min(4.0), "loose enough for a 4 m bridge: {}", bent.tightest());
    }

    #[test]
    fn a_bridge_bends_through_its_points_and_refuses_a_bend_too_tight_for_its_width() {
        let ground = |_: f32, _: f32| 8.0;
        let j = serde_json::json!([{ "from": [16, 25], "to": [44, 25], "via": [[30, 35]], "width": 4, "deck": 8, "style": "planks" }]);
        let b = bridges_of(&j, ground).unwrap().remove(0);
        assert_eq!(b.via, [[30.0, 35.0]]);
        assert!(b.deck_at(30.0, 35.0).is_some(), "the deck is over its bend point");
        assert!(b.deck_at(30.0, 25.0).is_none(), "not over the straight line between its ends");
        let ((x0, y0), (x1, y1)) = b.walk_ends(3.0);
        assert!(x0 < 16.0 && y0 < 25.0 && x1 > 44.0 && y1 < 25.0, "each walk end carried on the way it runs there");
        // A hairpin: its middle line turns within 3 m.
        let hairpin = serde_json::json!([{ "from": [16, 25], "to": [17, 25], "via": [[16.5, 28]], "width": 4, "deck": 8 }]);
        let err = bridges_of(&hairpin, ground).unwrap_err().to_string();
        assert!(err.contains("too tight"), "{err}");
        let many = serde_json::json!([{ "from": [0, 0], "to": [1, 0], "via": vec![[0, 1]; MAX_BENDS + 1] }]);
        assert!(bridges_of(&many, ground).unwrap_err().to_string().contains("via is up to"));
    }

    impl Body {
        /// A body flooding from sample (`i`, `j`) up to `level`, with no bounds.
        fn new(i: usize, j: usize, level: f64) -> Body {
            Body { i, j, level, bounds: None }
        }
    }

    /// A 3 by 3 tile area in a scratch folder: its header `extra` merged into a plain one, its heights `heights` (all 1 m
    /// when None). Returns the header's path.
    fn area(tag: &str, extra: serde_json::Value, heights: Option<Vec<f32>>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ls-heightmap-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let n = 3 * 16 + 1;
        let heights = heights.unwrap_or_else(|| vec![1.0; n * n]);
        std::fs::write(dir.join("t.f32"), heights.iter().flat_map(|h| h.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        let mut header = serde_json::json!({ "name": "t", "tiles": 3, "spacing": 0.625, "width": n, "height": n, "data": "t.f32" });
        for (k, v) in extra.as_object().unwrap() {
            header[k] = v.clone();
        }
        let path = dir.join("t.json");
        std::fs::write(&path, header.to_string()).unwrap();
        path
    }

    #[test]
    fn objects_things_entrances_and_ambience_out_of_range_are_refused() {
        let object = |o: serde_json::Value| {
            let mut base = serde_json::json!({ "model": "plc_a01", "x": 15, "y": 15, "z": 1, "bearing": 0, "scale": 1 });
            for (k, v) in o.as_object().unwrap() {
                base[k] = v.clone();
            }
            serde_json::json!({ "objects": [base] })
        };
        let thing = |t: serde_json::Value| serde_json::json!({ "things": [t] });
        let entrance = |e: serde_json::Value| serde_json::json!({ "entrances": [e] });
        let ambience = |a: serde_json::Value| {
            let mut base = serde_json::json!({ "kind": "mist", "x": 15, "y": 15, "z": 1, "scale": 1, "seed": 7 });
            for (k, v) in a.as_object().unwrap() {
                base[k] = v.clone();
            }
            serde_json::json!({ "ambience": [base] })
        };
        let fine = [
            object(serde_json::json!({})),
            object(serde_json::json!({ "scale": 0.1, "x": 0, "y": 30 })),
            object(serde_json::json!({ "scale": 5, "x": -5, "y": 35 })),
            thing(serde_json::json!({ "id": 1, "kind": "trigger", "x": 1, "y": 2, "outline": [[1, 2], [29, 2], [29, 29]] })),
            thing(serde_json::json!({ "id": 1, "kind": "creature", "x": 1, "y": 2, "scale": 0.1 })),
            entrance(serde_json::json!({ "x": 15, "y": 0, "dir": 1.57, "width": 6, "depth": 8, "floor": 0 })),
            ambience(serde_json::json!({})),
            ambience(serde_json::json!({ "x": -5, "bearing": 1.57, "scale": 0.5 })),
            serde_json::json!({ "falls": [{ "lip": [[5, 5], [8, 5]], "height": 4, "sound": false }] }),
        ];
        for (k, extra) in fine.into_iter().enumerate() {
            read(&area(&format!("fine{k}"), extra.clone(), None)).unwrap_or_else(|e| panic!("{extra}: {e:#}"));
        }
        let refused = [
            (object(serde_json::json!({ "scale": 1e5 })), "its size is 100000"),
            (object(serde_json::json!({ "scale": 0.01 })), "its size is 0.01"),
            (object(serde_json::json!({ "x": 1e9 })), "outside the 30 by 30 m area"),
            (object(serde_json::json!({ "y": -11 })), "outside the 30 by 30 m area"),
            (object(serde_json::json!({ "z": 1e39 })), "must be numbers"),
            (thing(serde_json::json!({ "id": 2, "kind": "creature", "x": 1e9, "y": 2 })), "thing 2"),
            (thing(serde_json::json!({ "id": 4, "kind": "creature", "x": 1, "y": 2, "scale": 6 })), "thing 4: its size is 6"),
            (
                thing(serde_json::json!({ "id": 3, "kind": "trigger", "x": 1, "y": 2, "outline": [[1, 2], [5e8, 2], [5, 5]] })),
                "outline point",
            ),
            (
                entrance(serde_json::json!({ "x": 15, "y": 0, "dir": 1.57, "width": 1e9, "depth": 8, "floor": 0 })),
                "at most the area's side",
            ),
            (entrance(serde_json::json!({ "x": -1e9, "y": 0, "dir": 1.57, "width": 6, "depth": 8, "floor": 0 })), "outside"),
            (ambience(serde_json::json!({ "x": 1e9 })), "ambience mist at (1000000000, 15): outside"),
            (serde_json::json!({ "falls": [{ "lip": [[5, 5], [5e8, 5]] }] }), "waterfall 0: its lip point (500000000, 5) is outside"),
            (serde_json::json!({ "falls": [{ "lip": [[5, 5]] }] }), "two or more points"),
            (serde_json::json!({ "falls": [{ "lip": [[5, 5], [8, 5]], "height": 500 }] }), "height is 0 to 200"),
            (ambience(serde_json::json!({ "scale": 1e5 })), "its size is 100000"),
            (ambience(serde_json::json!({ "z": 1e39 })), "must be numbers"),
            (ambience(serde_json::json!({ "z": "high" })), "x, y and z must be numbers"),
        ];
        for (k, (extra, why)) in refused.into_iter().enumerate() {
            let e = format!("{:#}", read(&area(&format!("bad{k}"), extra.clone(), None)).err().unwrap_or_else(|| panic!("{extra}: taken")));
            assert!(e.contains(why), "{extra}: {e}");
        }
    }

    #[test]
    fn an_interior_s_walls_stand_upright_on_the_room_s_edge() {
        // A room cut 6 m down into the mass, its walls at x and y 11.25 and 18.75 m: off the mesh's 0.5 m grid.
        let n = 3 * 16 + 1;
        let room = |k: usize| (18..=30).contains(&k);
        let heights: Vec<f32> = (0..n * n).map(|k| if room(k % n) && room(k / n) { 5.0 } else { 11.0 }).collect();
        let interior = read(&area("upright", serde_json::json!({ "kind": "interior", "roof": 11 }), Some(heights.clone()))).unwrap();
        let at = |x: f32| interior.upright(x, 15.0, 0.5);
        // Up the west wall: onto its foot's line at the top's height, its paint the top's; the floor's nearest onto it too, with the
        // top's paint, so the wall's face is one paint to the floor.
        assert_eq!(at(11.0), ([11.25, 15.0, 11.0], [10.625, 15.0]));
        assert_eq!(at(11.5), ([11.25, 15.0, 5.0], [10.625, 15.0]));
        // A vertex on the foot already takes the top's paint too.
        assert_eq!(upright_axis(11.25, 0.625, 0.5, |u| if u < 11.0 { 11.0 } else { 5.0 }), (11.25, 11.25, 10.625));
        // The floor and the rock beyond stay where they are.
        assert_eq!(at(12.0), ([12.0, 15.0, 5.0], [12.0, 15.0]));
        assert_eq!(at(10.5), ([10.5, 15.0, 11.0], [10.5, 15.0]));
        // The east wall, the other way round.
        assert_eq!(at(18.5), ([18.75, 15.0, 5.0], [19.375, 15.0]));
        assert_eq!(at(19.0), ([18.75, 15.0, 11.0], [19.375, 15.0]));
        // The south wall, along y.
        assert_eq!(interior.upright(15.0, 11.0, 0.5), ([15.0, 11.25, 11.0], [15.0, 10.625]));
        // A door pushed into the wall goes onto its foot, on the floor.
        assert_eq!(
            (interior.wall_foot(11.0, 15.0), interior.wall_foot(18.9, 15.0), interior.wall_foot(10.5, 15.0)),
            ([11.25, 15.0], [18.75, 15.0], [10.5, 15.0])
        );
        assert_eq!((interior.floor_at(11.0, 15.0), interior.floor_at(18.9, 15.0), interior.floor_at(10.5, 15.0)), (5.0, 5.0, 11.0));
        // A cave keeps its dug walls where they are, but paints them as an interior does: the top's paint down to the floor.
        let cave = read(&area("upright-cave", serde_json::json!({ "kind": "underground", "roof": 11 }), Some(heights))).unwrap();
        let (p, paint) = cave.upright(11.0, 15.0, 0.5);
        assert_eq!((p[0], p[1], paint), (11.0, 15.0, [10.625, 15.0]));
        assert!((p[2] - 7.4).abs() < 1e-4 && (cave.floor_at(11.0, 15.0) - 7.4).abs() < 1e-4, "{}", p[2]);
        assert_eq!(cave.upright(11.5, 15.0, 0.5), ([11.5, 15.0, 5.0], [10.625, 15.0]));
        assert_eq!(cave.upright(12.0, 15.0, 0.5), ([12.0, 15.0, 5.0], [12.0, 15.0]));
    }

    #[test]
    fn tile_lights_are_a_pair_a_tile() {
        let mut pairs = vec![serde_json::json!([0, 0]); 9];
        pairs[4] = serde_json::json!([30, 31]);
        let hm = read(&area("lights", serde_json::json!({ "lights": pairs }), None)).unwrap();
        assert_eq!((hm.lights.len(), hm.lights[4], hm.lights[0]), (9, [30, 31], [0, 0]));
        // All black, or none: no lights.
        assert!(read(&area("dark", serde_json::json!({ "lights": vec![[0, 0]; 9] }), None)).unwrap().lights.is_empty());
        assert!(read(&area("unlit", serde_json::json!({}), None)).unwrap().lights.is_empty());
        let refused = [
            (serde_json::json!(vec![[1, 1]; 8]), "8 pairs for the area's 9 tiles"),
            (serde_json::json!([[32, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0]]), "rows 0 to 31"),
            (serde_json::json!([[1], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0]]), "[light1, light2]"),
            (serde_json::json!([[-1, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0]]), "[light1, light2]"),
            (serde_json::json!("orange"), "a list"),
        ];
        for (k, (lights, why)) in refused.into_iter().enumerate() {
            let e = format!(
                "{:#}",
                read(&area(&format!("badlight{k}"), serde_json::json!({ "lights": lights }), None)).err().expect("refused")
            );
            assert!(e.contains(why), "{e}");
        }
    }

    #[test]
    fn a_height_that_isnt_a_number_is_refused() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut h = vec![1.0; 49 * 49];
            h[49 + 2] = bad;
            let e = format!("{:#}", read(&area("nan", serde_json::json!({}), Some(h))).err().expect("refused"));
            assert!(e.contains("sample (2, 1)"), "{bad}: {e}");
        }
    }

    #[test]
    fn the_roof_follows_the_floor() {
        // A row: a floor at 5, a floor at 0, rock (roof 11) between and beyond.
        let mut d = vec![11.0, 5.0, 11.0, 11.0, 0.0, 11.0];
        let c = fit_ceiling(&mut d, 6, 11.0, 4.0);
        assert_eq!(c[1], 9.0);
        assert_eq!(c[4], 4.0);
        // Rock beside each floor is cut to that floor's ceiling; the floors are untouched.
        assert_eq!((d[0], d[1], d[4], d[5]), (9.0, 5.0, 0.0, 4.0));
        assert!(d[1] < c[1] - VOID_BELOW && d[0] >= c[0] - VOID_BELOW);
        // Never over the roof: the rock there stays its top, void.
        let mut d = vec![11.0, 5.0, 11.0];
        assert_eq!(fit_ceiling(&mut d, 3, 11.0, 10.0), [11.0; 3]);
        assert_eq!(d, [11.0, 5.0, 11.0]);
    }

    #[test]
    fn a_tall_roof_s_black_rock_tops_are_drawn_6_m_over_the_floor() {
        // The usual cave, and one that says its height is the usual: as ever.
        assert!(caps(3, 11.0, 6.0, &[], 0.0).is_empty());
        assert!(caps(2, 11.0, 6.0, &[9.0, 4.0], 4.0).is_empty());
        assert_eq!(caps(2, 19.0, 14.0, &[], 0.0), [11.0; 2]);
        // A ceiling that follows two floors, at 5 and at 0, 9 m over each.
        assert_eq!(caps(2, 19.0, 14.0, &[14.0, 9.0], 9.0), [11.0, 6.0]);
        // Through a file: the walls' own height stays, the tops' black comes down, the floor and the wall's foot don't.
        let n = 3 * 16 + 1;
        let heights = (0..n * n).map(|k| if k / n < 20 { 19.0 } else { 5.0 }).collect();
        let header = serde_json::json!({ "kind": "underground", "roof": 19.0, "rock": 14.0 });
        let hm = read(&area("tall-roof", header, Some(heights))).unwrap();
        assert_eq!(hm.at(10.0, 5.0), 19.0);
        assert_eq!((hm.capped(10.0, 5.0, 19.0), hm.capped(10.0, 12.0, 15.0), hm.capped(10.0, 20.0, 5.0)), (11.0, 15.0, 5.0));
    }

    #[test]
    fn a_chasm_drops_under_its_nearest_rim() {
        // A row: ground at 5, two chasm samples, ground at 12.
        let mut d = vec![5.0, 9.0, 9.0, 12.0];
        let rim = fit_chasm(&mut d, 4, &[false, true, true, false], &[]);
        assert_eq!(rim, vec![5.0, 5.0, 12.0, 12.0]);
        assert_eq!(d, vec![5.0, 5.0 - CHASM_DEPTH, 12.0 - CHASM_DEPTH, 12.0]);
        // All of it chasm: no rim, each sample drops from its own height.
        let mut d = vec![3.0, 4.0];
        assert_eq!(fit_chasm(&mut d, 2, &[true, true], &[]), vec![3.0, 4.0]);
        assert_eq!(d, vec![3.0 - CHASM_DEPTH, 4.0 - CHASM_DEPTH]);
    }

    #[test]
    fn in_a_cave_a_chasm_s_rim_is_the_floor_never_the_rock() {
        // A row: rock cut to its ceiling at 8, a chasm against it, floor at 2. The rock is nearer in the breadth-first order.
        let mut d = vec![8.0, 2.0, 2.0];
        let rim = fit_chasm(&mut d, 3, &[false, true, false], &[true, false, false]);
        assert_eq!(rim, vec![2.0, 2.0, 2.0]);
        assert_eq!(d, vec![8.0, 2.0 - CHASM_DEPTH, 2.0]);
        // Rock and chasm only: the rock is the rim after all.
        let mut d = vec![8.0, 2.0];
        assert_eq!(fit_chasm(&mut d, 2, &[false, true], &[true, false]), vec![8.0, 8.0]);
    }

    #[test]
    fn chasm_runs_are_read_and_checked() {
        let mask = chasm_of(&serde_json::json!([[1, 2], [6, 1]]), 8).unwrap();
        assert_eq!(mask, vec![false, true, true, false, false, false, true, false]);
        assert_eq!(chasm_of(&serde_json::Value::Null, 3).unwrap(), vec![false; 3]);
        for bad in [serde_json::json!([[7, 2]]), serde_json::json!([[1]]), serde_json::json!({ "a": 1 }), serde_json::json!([[-1, 2]])] {
            assert!(chasm_of(&bad, 8).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_loaded_chasm_is_deep_unwalkable_and_dry() {
        // A 3 by 3 tile area at 1 m, a lake to 3 m over all of it, and a chasm across row 20 (the whole row).
        let n = 3 * 16 + 1;
        let path = area("chasm", serde_json::json!({ "chasm": [[20 * n, n]], "water": [{ "i": 2, "j": 2, "level": 3.0 }] }), None);
        let hm = read(&path).unwrap();
        let (y, x) = (20.0 * 0.625, 10.0);
        assert_eq!(hm.at(x, y), 1.0 - CHASM_DEPTH);
        assert_eq!(hm.chasm_depth(x, y), CHASM_DEPTH);
        assert!(hm.in_chasm(x, y) && !hm.in_chasm(x, 5.0));
        // Halfway down its wall, between the rim's row and the chasm's.
        assert!((hm.chasm_depth(x, 19.5 * 0.625) - CHASM_DEPTH / 2.0).abs() < 1e-4);
        // The lake stops at the chasm: it never fills it, so it stays south of it.
        assert!(hm.water_at(x, y).is_none() && hm.water_at(x, 5.0).is_some() && hm.water_at(x, 25.0).is_none());
        // No chasm: no rims, nothing in one.
        let plain = read(&area("plain", serde_json::json!({}), None)).unwrap();
        assert!(plain.rim.is_empty() && !plain.in_chasm(x, y));
    }

    #[test]
    fn a_cave_s_chasm_against_a_wall_drops_under_the_floor_and_the_wall_is_lit_down_to_it() {
        // A cave (roof 11, 6 m of headroom): rock south of row 20, floor at 2 from it on, and a chasm along row 20, against the rock.
        let n = 3 * 16 + 1;
        let heights = (0..n * n).map(|k| if k / n < 20 { 11.0 } else { 2.0 }).collect();
        let header = serde_json::json!({ "kind": "underground", "roof": 11.0, "clearance": 6.0, "chasm": [[20 * n, n]] });
        let hm = read(&area("cave-chasm", header, Some(heights))).unwrap();
        let x = 10.0;
        assert_eq!(hm.at(x, 20.0 * 0.625), 2.0 - CHASM_DEPTH);
        assert_eq!(hm.chasm_depth(x, 20.0 * 0.625), CHASM_DEPTH);
        // The rock beside it (cut to its ceiling, 8) is 6 m over that floor: not in the chasm, its wall fading from the floor's level.
        let rock = 19.0 * 0.625;
        assert_eq!(hm.roof_at(x, rock), Some(8.0));
        assert_eq!(hm.chasm_depth(x, rock), 0.0);
        assert_eq!(hm.chasm_fall(x, rock), -6.0);
        assert!(!hm.in_chasm(x, rock));
    }

    #[test]
    fn a_swimmer_walks_swim_depth_under_the_surface_or_on_higher_ground_with_no_step() {
        // Each row: a bed at 0 m, 2 m, then dry ground at 3 m; water at 2.5 m over the first two samples.
        let nan = f32::NAN;
        let hm = Heightmap { data: [0.0, 2.0, 3.0].repeat(3), water: [2.5, 2.5, nan].repeat(3), ..plain() };
        let s = |x: f32| hm.swim_at(x, 5.0);
        assert!((s(0.0) - (2.5 - SWIM_DEPTH)).abs() < 1e-6, "deep: swim depth under the surface");
        assert!((s(5.0) - 2.0).abs() < 1e-6, "shallower than swim depth: the bed");
        assert!((s(10.0) - 3.0).abs() < 1e-6, "dry: the ground");
        // Bilinear between the samples, so no gap or step at the change-over.
        assert!((s(2.5) - (1.6 + 2.0) / 2.0).abs() < 1e-6);
        assert!((0..=100).map(|k| s(k as f32 * 0.1)).collect::<Vec<_>>().windows(2).all(|w| (w[1] - w[0]).abs() < 0.03));
        // With no water, the ground itself.
        let dry = Heightmap { data: [0.0, 2.0, 3.0].repeat(3), ..plain() };
        assert_eq!(dry.swim_at(2.5, 5.0), dry.at(2.5, 5.0));
    }

    #[test]
    fn a_short_swimmers_band_walks_the_bed_to_its_deep_end_then_rises_back_to_swim_depth() {
        let level = 3.0;
        let walk = |depth: f32, wade: Option<f32>| level - swim_z(level - depth, level, wade);
        // No band: the bed to swim depth, then swim depth.
        for (d, w) in [(0.3, 0.3), (0.9, 0.9), (1.3, 0.9), (2.5, 0.9)] {
            assert!((walk(d, None) - w).abs() < 1e-6, "{d}: {}", walk(d, None));
        }
        // The band to 1.35 m: the bed to there, then back up half as fast as the bed falls, to swim depth at 2.25 m.
        let wade = Some(1.35);
        for (d, w) in [(0.3, 0.3), (1.2, 1.2), (1.35, 1.35), (1.55, 1.25), (2.25, 0.9), (2.5, 0.9)] {
            assert!((walk(d, wade) - w).abs() < 1e-5, "{d}: {}", walk(d, wade));
        }
        // No step anywhere: the walk depth changes no more than the bed does.
        let steps: Vec<f32> = (0..=300).map(|k| walk(k as f32 * 0.01, wade)).collect();
        assert!(steps.windows(2).all(|w| (w[1] - w[0]).abs() <= 0.01 + 1e-5));
        // Without the band the height is the old expression's, to the bit.
        for bed in [-1.0f32, 0.37, 2.1, 2.95] {
            assert_eq!(swim_z(bed, level, None).to_bits(), bed.max(level - SWIM_DEPTH).to_bits());
        }
    }

    #[test]
    fn the_water_height_goes_to_a_script_only_with_a_short_swimmers_row_and_one_level() {
        let nan = f32::NAN;
        let export = serde_json::json!({ "deep_water": "swim", "deep_water_short_surface": 25 });
        let one = Heightmap { water: vec![2.5, 2.5, nan, 2.5], export: Some(export.clone()), ..plain() };
        assert_eq!(one.water_z(), Some(2.5));
        let two = Heightmap { water: vec![2.5, 1.0, nan, 2.5], export: Some(export), ..plain() };
        assert_eq!(two.water_z(), None, "two levels");
        let no_row = Heightmap { water: vec![2.5; 4], export: Some(serde_json::json!({ "deep_water": "swim" })), ..plain() };
        assert_eq!(no_row.water_z(), None, "no short swimmers' row");
        let closed = Heightmap { water: vec![2.5; 4], export: Some(serde_json::json!({ "deep_water_short_surface": 25 })), ..plain() };
        assert_eq!(closed.water_z(), None, "deep water closed");
        assert_eq!(Heightmap { water: vec![nan; 4], ..one }.water_z(), None, "dry");
    }

    #[test]
    fn an_area_to_dive_in_tells_its_scripts_the_surface_and_the_bed() {
        // One tile: dry ground in its west, a bed 4 m under the water at 5 m in its east.
        let n = 17;
        let wet = |k: usize| k % n >= 8;
        let vars = |deep: &str| {
            let data = (0..n * n).map(|k| if wet(k) { 1.0 } else { 6.0 }).collect();
            let water = (0..n * n).map(|k| if wet(k) { 5.0 } else { f32::NAN }).collect();
            let export = Some(serde_json::json!({ "deep_water": deep }));
            Heightmap { tiles: 1, tiles_y: 1, width: n, height: n, spacing: 0.625, data, water, export, ..plain() }.script_vars()
        };
        let (vars, swum) = (vars("dive"), vars("swim"));
        let get = |name: &str| vars.iter().find(|v| v.string("Name") == Some(name.as_bytes())).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(get("dive_area").integer("Value"), Some(1));
        assert_eq!(get("dive_surface").float("Value"), Some(5.0));
        assert_eq!((get("dive_cols").integer("Value"), get("dive_rows").integer("Value")), (Some(10), Some(10)));
        assert_eq!(get("dive_cell").float("Value"), Some(1.0));
        let row = String::from_utf8(get("dive_bed_9").string("Value").unwrap().to_vec()).unwrap();
        assert_eq!(row, " 990 990 990 990 990  10  10  10  10  10");
        assert!(!vars.iter().any(|v| v.string("Name") == Some(b"dive_bed_10")));
        assert!(!swum.iter().any(|v| v.string("Name").unwrap().starts_with(b"dive_")), "swum in, not dived in");
    }

    #[test]
    fn bilinear_at_grid_points_and_between() {
        let hm = Heightmap {
            name: "t".into(),
            tiles: 2,
            tiles_y: 2,
            spacing: 10.0,
            width: 3,
            height: 3,
            data: vec![0.0, 1.0, 2.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0],
            materials: vec![],
            blend: vec![],
            cover: vec![],
            palette: vec![],
            atmosphere: None,
            export: None,
            things: vec![],
            settings: None,
            originals: None,
            water: vec![],
            shadow: None,
            lights: Vec::new(),
            entrances: vec![],
            objects: vec![],
            ambience: vec![],
            falls: vec![],
            underground: false,
            interior: false,
            roof: None,
            ceiling: vec![],
            cap: vec![],
            rim: vec![],
            serial: 0,
            halo: None,
            tag_prefix: String::new(),
            normals: Default::default(),
            walk_deep: Default::default(),
            bridges: Vec::new(),
            halo_bridges: Vec::new(),
            walls: Vec::new(),
        };
        assert_eq!(hm.at(10.0, 0.0), 1.0);
        assert_eq!(hm.at(5.0, 0.0), 0.5);
        assert_eq!(hm.at(0.0, 15.0), 2.0); // halfway between 0 (row 1) and 4 (row 2)
        assert_eq!(hm.at(100.0, 100.0), 6.0); // clamped
    }

    #[test]
    fn a_plane_s_normal_is_the_same_everywhere_on_it_edges_and_all() {
        // Rising 1 m a metre east and 2 m a metre north (samples 1 m apart): the normal (-1, -2, 1), made unit.
        let data = (0..4).flat_map(|j| (0..4).map(move |i| i as f32 + 2.0 * j as f32)).collect();
        let hm = Heightmap { spacing: 1.0, width: 4, height: 4, data, ..plain() };
        let want = [-1.0, -2.0, 1.0].map(|c: f32| c / 6.0f32.sqrt());
        for (x, y) in [(0.0, 0.0), (1.5, 2.25), (3.0, 3.0), (2.0, 0.5)] {
            let n = hm.normal(x, y);
            assert!(n.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "({x}, {y}): {n:?}");
        }
    }

    #[test]
    fn a_bank_slanting_across_the_samples_is_lit_evenly_and_gentle_ground_keeps_its_own_slope() {
        // Gentle ground (3 degrees, rising east) with a river's bank across it at a slant: 1.6 m in one sample, along y = 0.4 x + 8.
        let (n, sp) = (49, 0.625);
        let data = (0..n)
            .flat_map(|j| (0..n).map(move |i| (i as f32 * sp, j as f32 * sp)))
            .map(|(x, y)| 0.05 * x + if y > 0.4 * x + 8.0 { 1.6 } else { 0.0 })
            .collect();
        let hm = Heightmap { spacing: sp, width: n, height: n, data, ..plain() };
        // Each sample's own slope, blended as `normal` blends: the normals before steep ground took the wide one.
        let near = |x: f32, y: f32| {
            let (fx, fy) = (x / sp, y / sp);
            let (i, j, tx, ty) = (fx as usize, fy as usize, fx.fract(), fy.fract());
            let mut v = [0.0; 3];
            for (i, j, w) in
                [(i, j, (1.0 - tx) * (1.0 - ty)), (i + 1, j, tx * (1.0 - ty)), (i, j + 1, (1.0 - tx) * ty), (i + 1, j + 1, tx * ty)]
            {
                let s = hm.slope_normal(&hm.grids(), &hm.data, i, j, 0);
                for k in 0..3 {
                    v[k] += s[k] * w;
                }
            }
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            v.map(|c| c / len)
        };
        // The sun's light (from the south, 37 degrees up) along the face, every 0.1 m: how far it swings.
        let sun = [0.0, -0.8, 0.6];
        let swing = |f: &dyn Fn(f32, f32) -> [f32; 3]| {
            let light: Vec<f32> = (50..200)
                .map(|k| k as f32 / 10.0)
                .map(|x| f(x, 0.4 * x + 8.0))
                .map(|v| v[0] * sun[0] + v[1] * sun[1] + v[2] * sun[2])
                .collect();
            light.iter().copied().fold(f32::MIN, f32::max) - light.iter().copied().fold(f32::MAX, f32::min)
        };
        let (before, now) = (swing(&near), swing(&|x, y| hm.normal(x, y)));
        assert!(before > 0.15 && now < 0.03, "light along the bank swings {before:.3} on each sample's slope, {now:.3} now");
        // 4 m from the bank, the ground's own slope, as before.
        let len = (0.05f32 * 0.05 + 1.0).sqrt();
        for x in [8.0, 12.0, 16.0] {
            let v = hm.normal(x, 0.4 * x + 4.0);
            assert!(v.iter().zip([-0.05 / len, 0.0, 1.0 / len]).all(|(a, b)| (a - b).abs() < 1e-6), "({x}): {v:?}");
        }
    }

    /// A flat 3 x 3 terrain of nothing else, for tests to change.
    pub(crate) fn plain() -> Heightmap {
        Heightmap {
            name: "t".into(),
            tiles: 1,
            tiles_y: 1,
            spacing: 5.0,
            width: 3,
            height: 3,
            data: vec![0.0; 9],
            materials: vec![],
            blend: vec![],
            cover: vec![],
            palette: vec![],
            atmosphere: None,
            export: None,
            things: vec![],
            settings: None,
            originals: None,
            water: vec![],
            shadow: None,
            lights: Vec::new(),
            entrances: vec![],
            objects: vec![],
            ambience: vec![],
            falls: vec![],
            underground: false,
            interior: false,
            roof: None,
            ceiling: vec![],
            cap: vec![],
            rim: vec![],
            serial: 0,
            halo: None,
            tag_prefix: String::new(),
            normals: Default::default(),
            walk_deep: Default::default(),
            bridges: Vec::new(),
            halo_bridges: Vec::new(),
            walls: Vec::new(),
        }
    }

    #[test]
    fn water_fills_the_hollow_it_starts_in() {
        // Two hollows (heights 0) parted by a ridge (5); the left one filled to 2.
        let h = [0.0, 5.0, 0.0, 0.0, 5.0, 0.0, 0.0, 5.0, 0.0];
        let w = flood(&h, 3, &[Body::new(0, 0, 2.0)]);
        assert_eq!(w.iter().filter(|l| !l.is_nan()).count(), 3);
        assert!(w[2].is_nan() && w[0] == 2.0);
        // Higher than the ridge: both.
        assert_eq!(flood(&h, 3, &[Body::new(0, 0, 6.0)]).iter().filter(|l| !l.is_nan()).count(), 9);
        // Bounded to the first column: only it, however high.
        let b = Body { bounds: Some([0, 0, 0, 2]), ..Body::new(0, 0, 6.0) };
        assert_eq!(flood(&h, 3, &[b]).iter().filter(|l| !l.is_nan()).count(), 3);
    }

    #[test]
    fn the_band_past_an_import_s_sliver_takes_the_library_paint_in_from_the_edge() {
        // A 3 by 3 area, 2 samples of band a side: its north row the import's picture (0), the rest rock (1).
        let (w, n) = (3, 2);
        let fw = w + 2 * n;
        let mut m: Vec<u8> = (0..fw * fw).map(|k| if k / fw >= n + w - 1 { 0 } else { 1 }).collect();
        let mut blend = vec![[0u8; 2]; fw * fw];
        paint_band_past_import(&mut m, &mut blend, [w, w], n, [false; 4], &[true, false]);
        assert!((0..fw).all(|i| m[(fw - 1) * fw + i] == 1), "the band north of it: rock, {m:?}");
        assert!((n..n + w).all(|i| m[(n + w - 1) * fw + i] == 0), "the area's own row stays");
        // Past a canvas's cut it is the neighbour's ground: as it is.
        let mut m2: Vec<u8> = (0..fw * fw).map(|k| if k / fw >= n + w - 1 { 0 } else { 1 }).collect();
        paint_band_past_import(&mut m2, &mut blend, [w, w], n, [false, false, false, true], &[true, false]);
        assert_eq!(m2[(fw - 1) * fw + n], 0);
        // An import with no library paint within reach keeps its picture.
        let mut all = vec![0u8; fw * fw];
        paint_band_past_import(&mut all, &mut blend, [w, w], n, [false; 4], &[true, false]);
        assert!(all.iter().all(|&p| p == 0));
    }

    #[test]
    fn a_sea_s_bounds_below_0_stop_at_the_edge_and_still_bound_it() {
        // Low ground all over; a sea out past the west edge bounded to the first 10 columns: the rest stays dry.
        let water = serde_json::json!({ "water": [{ "i": 2, "j": 2, "level": 3.0, "bounds": [-80, -80, 10, 128] }] });
        let hm = read(&area("sea", water, None)).unwrap();
        assert!(hm.water_at(1.0, 10.0).is_some() && hm.water_at(15.0, 10.0).is_none());
        // A piece seeded past the edge, with no halo to flood: nothing, and no error.
        let past = serde_json::json!({ "water": [{ "i": -5, "j": 2, "level": 3.0, "bounds": [-16, 0, -1, 15] }] });
        let hm = read(&area("past", past, None)).unwrap();
        assert!(hm.water_at(1.0, 10.0).is_none());
    }

    #[test]
    fn water_shallower_than_wet_depth_is_dry_but_still_carries_the_flood_and_the_surface() {
        // A lake to 1.5 m over ground at 1 m, half of it a shelf under a few centimetres of water, rising to dry land at the east.
        let n = 3 * 16 + 1;
        let heights = (0..n * n)
            .map(|k| match k % n {
                0..24 => 1.0,
                24..40 => 1.5 - WET_DEPTH / 2.0,
                _ => 2.0,
            })
            .collect();
        let hm = read(&area("shallows", serde_json::json!({ "water": [{ "i": 2, "j": 2, "level": 1.5 }] }), Some(heights))).unwrap();
        assert!(hm.water_at(5.0, 10.0).is_some() && hm.water_at(20.0, 10.0).is_none());
        // The shelf is dry to walk, but the surface runs over it up to the bank, so the shore is where the ground meets it.
        assert_eq!((hm.surface_at(5.0, 10.0), hm.surface_at(20.0, 10.0), hm.surface_at(27.0, 10.0)), (Some(1.5), Some(1.5), None));
        // A ford (1.95) between two pools (0) with water to 2: it joins them.
        let h = [0.0, 1.95, 0.0];
        assert!(flood(&h, 3, &[Body::new(0, 0, 2.0)]).iter().all(|&l| l == 2.0));
    }

    /// An entrance as the editor sends one, with `id` if given.
    fn entrance(x: f32, id: Option<u64>) -> serde_json::Value {
        let mut e = serde_json::json!({ "x": x, "y": 0, "dir": 1.57, "width": 6, "depth": 8, "floor": 0 });
        if let Some(id) = id {
            e["id"] = id.into();
        }
        e
    }

    fn ids(list: &serde_json::Value) -> Vec<u32> {
        entrances_of(list).unwrap().iter().map(|e| e.id).collect()
    }

    #[test]
    fn an_area_from_before_entrance_ids_keeps_its_door_tags() {
        // Saved or exported before ids: each gets its place in the list, the number its door's tag always had
        // (`door_tag(k)` was `<area>_ent<k + 1>` over the entrances read, an unreadable one left out).
        let old = serde_json::json!([entrance(10.0, None), { "x": 1, "y": 2 }, entrance(20.0, None), entrance(30.0, None)]);
        assert_eq!(ids(&old), [1, 2, 3]);
        // Its next id starts after the highest.
        assert_eq!(next_entrance_id(&old, None).unwrap(), 4);
        assert_eq!(next_entrance_id(&serde_json::Value::Null, Some(&serde_json::json!({ "entrances": old }))).unwrap(), 4);
    }

    #[test]
    fn taking_out_a_middle_entrance_leaves_the_others_tags() {
        let all = serde_json::json!([entrance(10.0, Some(1)), entrance(20.0, Some(2)), entrance(30.0, Some(3))]);
        let without_2 = serde_json::json!([entrance(10.0, Some(1)), entrance(30.0, Some(3))]);
        assert_eq!(ids(&without_2), [1, 3], "entrance 3 keeps its id, so its door stays <area>_ent3");
        let before = serde_json::json!({ "entrances": all, "entranceNextId": 4 });
        assert_eq!(next_entrance_id(&without_2, Some(&before)).unwrap(), 4, "the counter doesn't go down");
    }

    #[test]
    fn an_entrance_id_is_never_given_twice() {
        // The last export had 1 and 3 (2 taken out earlier) and counted to 4.
        let before = serde_json::json!({ "entrances": [entrance(10.0, Some(1)), entrance(30.0, Some(3))], "entranceNextId": 4 });
        let with = |id| serde_json::json!([entrance(10.0, Some(1)), entrance(30.0, Some(3)), entrance(40.0, Some(id))]);
        let e = next_entrance_id(&with(2), Some(&before)).unwrap_err().to_string();
        assert!(e.contains("entrance id 2 was an entrance's that has been taken out") && e.contains("4 or more"), "{e}");
        assert_eq!(next_entrance_id(&with(4), Some(&before)).unwrap(), 5);
        // 4 taken out again: the counter, kept in the header, still remembers it.
        let after = serde_json::json!({ "entrances": [entrance(10.0, Some(1)), entrance(30.0, Some(3))], "entranceNextId": 5 });
        assert!(next_entrance_id(&with(4), Some(&after)).is_err());
        assert_eq!(next_entrance_id(&with(7), Some(&after)).unwrap(), 8, "a gap is fine");
        // Two with one id, and ids that can't be one.
        assert!(
            entrances_of(&serde_json::json!([entrance(1.0, Some(5)), entrance(2.0, Some(5))]))
                .unwrap_err()
                .to_string()
                .contains("two entrances")
        );
        for bad in [serde_json::json!(0), serde_json::json!(-1), serde_json::json!(1.5), serde_json::json!("2"), serde_json::json!(100_000)]
        {
            let mut e = entrance(1.0, None);
            e["id"] = bad.clone();
            assert!(entrances_of(&serde_json::json!([e])).is_err(), "{bad}");
        }
    }

    /// A 3 by 3 tile area with a halo of one tile (16 samples) a side: `height(i, j)` of each sample of the whole grid (the
    /// area's (0, 0) is its (16, 16)), the header `extra` merged in.
    fn haloed(tag: &str, extra: serde_json::Value, height: impl Fn(usize, usize) -> f32) -> Arc<Heightmap> {
        let full = 3 * 16 + 1 + 32;
        let heights = (0..full * full).map(|k| height(k % full, k / full)).collect();
        let mut header = serde_json::json!({ "halo": 16 });
        for (k, v) in extra.as_object().unwrap() {
            header[k] = v.clone();
        }
        read(&area(tag, header, Some(heights))).unwrap()
    }

    #[test]
    fn a_blend_layer_is_read_with_the_halo_and_checked() {
        // A 3 by 3 tile area with a halo of 16: 81 x 81 samples, painted 0 and 1, a second texture (2) on every seventh.
        let full = 81 * 81;
        let write = |tag: &str, blend: &[u8]| {
            let path = area(tag, serde_json::json!({}), None);
            let dir = path.parent().unwrap().to_path_buf();
            std::fs::write(dir.join("t.materials"), (0..full).map(|k| (k % 2) as u8).collect::<Vec<u8>>()).unwrap();
            std::fs::write(dir.join("t.blend"), blend).unwrap();
            serde_json::json!({ "halo": 16, "materials": "t.materials", "palette": ["a", "b", "c"], "blend": "t.blend" })
        };
        let blend: Vec<u8> = (0..full).flat_map(|k| if k % 7 == 0 { [2, (k % 250) as u8 + 1] } else { [0, 0] }).collect();
        let hm = haloed("blend", write("blend", &blend), |_, _| 1.0);
        // Sample (i, j) of the area is (i + 16, j + 16) of the grid, the halo's beyond.
        for (i, j) in [(0i64, 0i64), (5, 9), (-16, -3), (48, 64), (20, 20)] {
            let k = ((j + 16) * 81 + i + 16) as usize;
            assert_eq!(hm.blend(i, j), [blend[2 * k], blend[2 * k + 1]], "({i}, {j})");
        }
        assert_eq!(hm.blend.len(), 49 * 49);
        // All weights 0: no layer.
        let none = haloed("blend-none", write("blend-none", &[1u8, 0].repeat(full)), |_, _| 1.0);
        assert!(none.blend.is_empty() && none.halo.as_ref().unwrap().blend.is_empty());
        // Past the palette, or the wrong size: refused.
        let mut bad = blend.clone();
        bad[2 * 7] = 3;
        for (tag, bytes) in [("blend-past", bad), ("blend-short", blend[2..].to_vec())] {
            assert!(read(&area(tag, write(tag, &bytes), Some(vec![1.0; full]))).is_err(), "{tag}");
        }
    }

    #[test]
    fn a_halo_is_read_beyond_the_edge_and_the_area_is_cut_out_of_it() {
        let hm = haloed("halo-read", serde_json::json!({}), |i, j| i as f32 * 0.1 + j as f32 * 0.01);
        let h = hm.halo.as_ref().unwrap();
        assert_eq!((h.n, h.width, h.height), (16, 81, 81));
        // The area's own grid is the middle, sample for sample.
        assert_eq!(hm.data.len(), 49 * 49);
        assert!((hm.data[0] - (1.6 + 0.16)).abs() < 1e-5);
        // Heights, past the west edge, are the halo's: 5 m out is 8 samples into it.
        assert!((hm.at(-5.0, 0.0) - (0.8 + 0.16)).abs() < 1e-4, "{}", hm.at(-5.0, 0.0));
        assert!((hm.sample_height(-16, -16) - 0.0).abs() < 1e-6);
        assert!((hm.reach() - 10.0).abs() < 1e-6);
    }

    #[test]
    fn water_at_the_edge_falls_out_into_the_halo_s_water() {
        // A pond on high ground from the west edge to a cliff at x = 20 m, the sea below it to the east; past the west edge the
        // halo's ground is low, with water of its own from 3.75 m out (bodies in the whole grid's samples) (the editor's falls.js reads its band the same).
        let height = |gi: usize, _| if gi < 16 || (gi - 16) as f32 * 0.625 >= 20.0 { 5.0 } else { 10.0 };
        let water = serde_json::json!({ "water": [
            { "i": 18, "j": 18, "level": 10.3, "bounds": [16, 0, 47, 80] },
            { "i": 56, "j": 18, "level": 5.5, "bounds": [52, 0, 80, 80] },
            { "i": 4, "j": 18, "level": 5.5, "bounds": [0, 0, 10, 80] },
        ] });
        let hm = haloed("halo-falls", water, height);
        let off =
            |d| (0..48).filter_map(|j| crate::generator::falls::found(&hm, if d < 0 { 0 } else { 31 }, j, (d, 0))).collect::<Vec<_>>();
        let (west, east) = (off(-1), off(1));
        assert_eq!(east.len(), 48, "over the cliff into the sea");
        assert_eq!(west.len(), 48, "out past the edge into the halo's water");
        assert!(west.iter().all(|c| c.wet && c.foot[0] < 0.0 && (c.foot[2] - 5.5).abs() < 1e-4), "{:?}", west[0].foot);
    }

    #[test]
    fn the_ground_beside_a_caves_notch_is_lit_as_the_cliff_it_was_cut_from() {
        // A cliff rising 5 m a metre from x = 19.5 to 8 m, and a cave's notch cut into it down to its floor (the cliff as it was
        // kept in its `was`).
        let (sp, n) = (0.625, 65);
        let o = |i: i64| ((i as f32 * sp - 19.5) * 5.0).clamp(0.0, 8.0);
        let cut = |i: i64, j: i64| (19.0..=25.2).contains(&(i as f32 * sp)) && (j as f32 * sp - 30.0).abs() <= 3.2 && o(i) > 0.0;
        let data = (0..n * n).map(|k| (k % n, k / n)).map(|(i, j)| if cut(i, j) { 0.0 } else { o(i) }).collect();
        let was = (0..n).flat_map(|j| (0..n).map(move |i| (i, j))).filter(|&(i, j)| cut(i, j)).map(|(i, j)| ((i, j), o(i))).collect();
        let e = Entrance {
            x: 20.0,
            y: 30.0,
            width: 4.0,
            depth: 4.0,
            floor: 0.0,
            was: Arc::new(was),
            ..Entrance::options(&serde_json::json!({}))
        };
        let hm = Heightmap { spacing: sp, width: n as usize, height: n as usize, data, entrances: vec![e], ..plain() };
        let same = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5);
        // (the notch's side wall, y 33.125: a cut sample with uncut ones beside it, lit as the cliff's face)
        let wall = [21.25, 33.125];
        assert!(same(hm.normal(wall[0], wall[1]), hm.uncut_normal(wall[0], wall[1])) && hm.normal(wall[0], wall[1])[0] < -0.5);
        // (deep in the cut, its floor, lit as itself; the roof over it is drawn as the cliff)
        let floor = [22.5, 30.0];
        assert!(hm.normal(floor[0], floor[1])[2] > 0.999 && hm.uncut_normal(floor[0], floor[1])[2] < 0.999);
        // (far from it, as before)
        assert!(same(hm.normal(5.0, 5.0), hm.uncut_normal(5.0, 5.0)));
    }

    #[test]
    fn with_a_halo_the_edge_s_normal_takes_the_ground_across_it() {
        // A ridge along the area's west edge: the uncut ground is level across its crest.
        let ridge = |i: usize, _| 5.0 - (i as f32 - 16.0).abs() * 0.3;
        let hm = haloed("halo-normal", serde_json::json!({}), ridge);
        let n = hm.normal(0.0, 15.0);
        assert!(n[0].abs() < 1e-3 && n[2] > 0.999, "{n:?}");
        // Without one, the edge sees only its own side: tilted.
        let plain =
            read(&area("halo-normal-plain", serde_json::json!({}), Some((0..49 * 49).map(|k| ridge(k % 49 + 16, 0)).collect()))).unwrap();
        assert!(plain.normal(0.0, 15.0)[0] > 0.1, "{:?}", plain.normal(0.0, 15.0));
    }

    #[test]
    fn a_chasm_s_rim_is_fitted_with_the_halo_in_view() {
        // Low ground in the west halo, high in the area; a chasm along the area's first three columns.
        let full = 81;
        let runs: Vec<serde_json::Value> = (0..full).map(|j| serde_json::json!([j * full + 16, 3])).collect();
        let hm = haloed("halo-chasm", serde_json::json!({ "chasm": runs }), |i, _| if i < 16 { 0.0 } else { 5.0 });
        // The first column's nearest open sample is the halo's, 0 m: it drops to 20 m under that; the third's is the area's.
        assert!((hm.data[16 * 49] - (0.0 - CHASM_DEPTH)).abs() < 1e-4, "{}", hm.data[16 * 49]);
        assert!((hm.data[16 * 49 + 2] - (5.0 - CHASM_DEPTH)).abs() < 1e-4, "{}", hm.data[16 * 49 + 2]);
        assert!(hm.in_chasm(0.0, 10.0) && !hm.in_chasm(-5.0, 10.0));
    }

    #[test]
    fn halos_are_whole_tiles_up_to_five_and_objects_may_stand_on_them() {
        for (bad, says) in [(10, "whole tiles"), (96, "at most 5 tiles")] {
            let e = read(&area(&format!("halo-bad{bad}"), serde_json::json!({ "halo": bad }), None))
                .err()
                .map_or_else(String::new, |e| format!("{e:#}"));
            assert!(e.contains(says), "{e}");
        }
        let tree = |x: f32| serde_json::json!({ "objects": [{ "model": "tnp_tree_t21", "x": x, "y": 15, "z": 1 }] });
        assert!(haloed("halo-tree", tree(-9.0), |_, _| 1.0).objects.len() == 1);
        let e = read(&area("halo-tree-far", tree(-12.0), None)).err().map_or_else(String::new, |e| format!("{e:#}"));
        assert!(e.contains("outside the 30 by 30 m area"), "{e}");
    }

    #[test]
    fn the_tag_prefix_is_the_canvas_s_name_or_the_area_s() {
        let hm = read(&area("prefix", serde_json::json!({ "tagPrefix": "Rivl" }), None)).unwrap();
        assert_eq!(hm.tag_prefix, "rivl");
        assert_eq!(read(&area("prefix-none", serde_json::json!({}), None)).unwrap().tag_prefix, "t");
        assert!(read(&area("prefix-bad", serde_json::json!({ "tagPrefix": "a-b" }), None)).is_err());
    }
}
