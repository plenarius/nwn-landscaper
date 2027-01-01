// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Entrances: ways into the hillside for area transitions, of many kinds (docs/DESIGN-entrances.md). The editor carves each one's
//! notch into the heights (a flat floor into the slope, rock walls and a rim round it, and its approach) and records it; here it
//! gets what a heightfield can't have: a hood over the mouth (a rough rock arch, or a square-cut opening), a black backdrop at the
//! back, the kind's frame (a carved facade, pillars and a lintel, a timber frame, standing slabs, stair walls and steps), its inside
//! darkened in the shadow map, its dressing (stock models, baked), and a door to link: invisible (doortypes.2da's RuralCave, as
//! BioWare's rural cave tiles use) or a visible one in the opening.
//!
//! An entrance's own frame: u into the slope along `dir`, v across it (to the left of u), from the middle of the mouth on the floor.

use std::collections::HashMap;

use super::{TILE, falls, heightmap, tiles_x, tiles_y};
pub use crate::heightmap::{Entrance, Object};

/// What an entrance is: a preset of its shape, frame, closure and dressing (docs/DESIGN-entrances.md). The editor's js/entrance.js
/// has the same list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    /// A natural cave mouth, as entrances always were.
    #[default]
    Cave,
    /// A cave mouth choked by rubble or vines, a gap left to pass.
    Choked,
    /// A great gate carved into a cliff: a flat-cut face, pillars, a lintel, stone doors and steps up.
    Gate,
    /// A mine adit: a square cut, a timber frame, rails into the dark.
    Adit,
    /// A barrow or tomb: standing slabs and a capstone in a long mound.
    Barrow,
    /// A walled stairwell down to a door under the ground.
    Stairwell,
    /// A cave mouth at the bottom of a round pit, a ledge spiralling down to it.
    Sinkhole,
    /// A cave mouth at the water's edge.
    SeaCave,
    /// A cave mouth behind a waterfall.
    Waterfall,
}

impl Kind {
    /// The name the area file keeps.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Cave => "cave",
            Kind::Choked => "choked",
            Kind::Gate => "gate",
            Kind::Adit => "adit",
            Kind::Barrow => "barrow",
            Kind::Stairwell => "stairwell",
            Kind::Sinkhole => "sinkhole",
            Kind::SeaCave => "seacave",
            Kind::Waterfall => "waterfall",
        }
    }

    /// The kind named `s`, or None.
    pub fn parse(s: &str) -> Option<Kind> {
        [Kind::Cave, Kind::Choked, Kind::Gate, Kind::Adit, Kind::Barrow, Kind::Stairwell, Kind::Sinkhole, Kind::SeaCave, Kind::Waterfall]
            .into_iter()
            .find(|k| k.name() == s)
    }

    /// Its opening is cut square (a built way in), not a rough rock arch.
    pub fn square(self) -> bool {
        matches!(self, Kind::Gate | Kind::Adit | Kind::Barrow | Kind::Stairwell)
    }

    /// Its opening's height when the area file gives none (m): the cave's 2.9 is what every entrance had before kinds.
    pub fn height(self) -> f32 {
        match self {
            Kind::Gate => 4.2,
            Kind::Adit => 2.6,
            Kind::Barrow => 2.2,
            Kind::Stairwell => 1.8,
            Kind::Sinkhole => 1.9,
            _ => 2.9,
        }
    }

    /// Its closure when the area file gives none.
    pub fn closure(self) -> Closure {
        match self {
            Kind::Choked => Closure::Rubble,
            Kind::Gate => Closure::Double,
            Kind::Barrow => Closure::Stone,
            Kind::Stairwell => Closure::Wood,
            Kind::Waterfall => Closure::Water,
            _ => Closure::Open,
        }
    }

    /// Its approach when the area file gives none.
    pub fn approach(self) -> Approach {
        match self {
            Kind::Gate => Approach::Steps,
            Kind::Stairwell => Approach::Down,
            Kind::Sinkhole => Approach::Spiral,
            _ => Approach::Level,
        }
    }

    /// Its dressing when the area file gives none.
    pub fn dressing(self) -> Vec<Dress> {
        match self {
            Kind::Gate => vec![Dress::Pillars, Dress::Statues],
            Kind::Adit => vec![Dress::Rails, Dress::Spoil],
            Kind::Barrow => vec![Dress::Stones, Dress::Skulls],
            Kind::Sinkhole => vec![],
            Kind::SeaCave => vec![Dress::Moss],
            _ => Vec::new(),
        }
    }
}

/// What closes an entrance: the door's look, or what is across the mouth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Closure {
    /// Open and dark: an invisible door at the back.
    #[default]
    Open,
    /// A wooden door in the opening.
    Wood,
    /// An iron door.
    Iron,
    /// A stone door.
    Stone,
    /// A great double door.
    Double,
    /// A portcullis.
    Portcullis,
    /// Bars.
    Bars,
    /// Rubble across the mouth, a gap to pass; the door invisible at the back.
    Rubble,
    /// Vines hanging over the mouth; the door invisible at the back.
    Vines,
    /// A waterfall in front of the mouth (the editor's fall); the door invisible at the back.
    Water,
}

impl Closure {
    /// The names the area file keeps, in order.
    pub const NAMES: [(&'static str, Closure); 10] = [
        ("open", Closure::Open),
        ("wood", Closure::Wood),
        ("iron", Closure::Iron),
        ("stone", Closure::Stone),
        ("double", Closure::Double),
        ("portcullis", Closure::Portcullis),
        ("bars", Closure::Bars),
        ("rubble", Closure::Rubble),
        ("vines", Closure::Vines),
        ("water", Closure::Water),
    ];

    /// The closure named `s`, or None.
    pub fn parse(s: &str) -> Option<Closure> {
        Self::NAMES.iter().find(|(n, _)| *n == s).map(|(_, c)| *c)
    }

    /// The door's look: (doortypes.2da row, genericdoors.2da row when the first is 0, the generic one). None: invisible.
    pub fn door(self) -> Option<(u32, u32)> {
        match self {
            Closure::Wood => Some((0, 0)),
            Closure::Iron => Some((0, 5)),
            Closure::Stone => Some((0, 7)),
            Closure::Double => Some((DOUBLE_DOOR, 0)),
            Closure::Portcullis => Some((0, 2)),
            Closure::Bars => Some((0, 3)),
            _ => None,
        }
    }
}

/// doortypes.2da's great double door (`CastleDoor1*CN`, `TCN_UDoor_07`).
pub const DOUBLE_DOOR: u32 = 44;

/// How an entrance is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Approach {
    /// An apron and a ramp blended into the ground before it.
    #[default]
    Level,
    /// Its floor raised over the ground before it, a flight of steps up.
    Steps,
    /// Its floor under the ground, a stair down along it between walls.
    Down,
    /// At the bottom of a round pit, a ledge spiralling down its wall.
    Spiral,
}

impl Approach {
    /// The names the area file keeps.
    pub const NAMES: [(&'static str, Approach); 4] =
        [("level", Approach::Level), ("steps", Approach::Steps), ("down", Approach::Down), ("spiral", Approach::Spiral)];

    /// The approach named `s`, or None.
    pub fn parse(s: &str) -> Option<Approach> {
        Self::NAMES.iter().find(|(n, _)| *n == s).map(|(_, a)| *a)
    }
}

/// How tall a stock door's model is over the floor it stands on (m): genericdoors.2da's, about 3 m (t_door01 to 2.97).
const DOOR_TOP: f32 = 3.05;

/// What may stand round an entrance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dress {
    /// Square pillars carrying a lintel (built kinds).
    Pillars,
    /// Statues either side.
    Statues,
    /// Rune stones either side.
    Runes,
    /// Skulls at the mouth.
    Skulls,
    /// Cobwebs in the opening's upper corners.
    Cobwebs,
    /// Moss on the floor by the walls.
    Moss,
    /// Rails into the dark.
    Rails,
    /// A spoil heap and fallen timber beside it.
    Spoil,
    /// Standing stones before it.
    Stones,
    /// A rope at the edge (a sinkhole's rim).
    Rope,
}

impl Dress {
    /// The names the area file keeps.
    pub const NAMES: [(&'static str, Dress); 10] = [
        ("pillars", Dress::Pillars),
        ("statues", Dress::Statues),
        ("runes", Dress::Runes),
        ("skulls", Dress::Skulls),
        ("cobwebs", Dress::Cobwebs),
        ("moss", Dress::Moss),
        ("rails", Dress::Rails),
        ("spoil", Dress::Spoil),
        ("stones", Dress::Stones),
        ("rope", Dress::Rope),
    ];

    /// The dressing named `s`, or None.
    pub fn parse(s: &str) -> Option<Dress> {
        Self::NAMES.iter().find(|(n, _)| *n == s).map(|(_, d)| *d)
    }
}

/// The steps' rise and tread (m).
pub const STEP_RISE: f32 = 0.3;
/// A step's tread (m).
pub const STEP_TREAD: f32 = 0.6;
/// A stair down's tread (m): shorter, so the stair and the room it leads to fit in one tile.
pub const STAIR_TREAD: f32 = 0.45;
/// Where the floor's level apron in front of the mouth ends (u): the steps or the stair start there.
pub const APRON: f32 = -1.5;
/// Where a square-cut opening's face is (u).
pub const FACE: f32 = -0.3;

/// The shape of a natural cave mouth (the editor's js/entrance.js has the same; keep them in step). Heights are over the entrance's
/// floor; u and v in its own frame.
///
/// The hill is drawn on over the cave: the roof's top blends the slope's surface across the opening (a Coons patch of the ground
/// beside and behind it and the lip in front, ending on that ground), so the paint runs on to the lip. Its underside is a rough arch. (The editor's carve
/// raises lower ground round a cave to its roof, the opening's height and 1.6 m over its floor, as a rocky outcrop, so there is a
/// hill to draw on.) Where the lip is (u), on average.
const LIP: f32 = -0.6;
/// How far the roof reaches past the opening's sides (into the walls).
const SIDE: f32 = 0.3;

/// How far the roof reaches past the opening's sides (m): a barrow's over the whole slot cut through its mound for the chamber,
/// whose walls would show round it from above.
fn side(e: &Entrance) -> f32 {
    if e.kind == Kind::Barrow { 1.2 } else { SIDE }
}
/// How far past the opening's sides a cliff cave's rock reaches, down to its floor (m): past the last sample the editor's carve
/// cuts.
const JAMB: f32 = 1.25;
/// Whether entrance `e`, how far (0 to 1) `cliff` its hill is a cliff, has jambs: a cave cut into a cliff's rock reaches [`JAMB`]
/// past its opening, its sides down to its floor ([`scenery`]), over the ground's walls up from its floor, which the height grid
/// leaves up to a sample past the opening, slanting (js/entrance.js `jambs`).
fn jambs(e: &Entrance, cliff: f32) -> bool {
    !e.kind.square() && !matches!(e.kind, Kind::Sinkhole | Kind::Waterfall) && cliff > 0.0
}
/// [`side`] of entrance `e`, `cliff` as [`jambs`]' (js/entrance.js `sideAt`).
fn side_at(e: &Entrance, cliff: f32) -> f32 {
    if jambs(e, cliff) { JAMB } else { side(e) }
}
/// The roof's least thickness.
const THICK: f32 = 0.7;
/// How far out beside and behind the opening the ground is read for the roof.
const READ_OUT: f32 = 1.2;
/// How far out beside and behind the opening a cave cut into a cliff reads the ground ([`reach_of`]).
const CLIFF_READ_OUT: f32 = 2.2;
/// How far below the ground the roof's top ends past its rock's sides and back, so the ground covers it where it is not cut.
const SINK: f32 = 0.08;
/// Over a cliff: over the ground instead, out to its edge, so it covers the ground beside the notch (lit as sloping down into it),
/// and higher over the cut (the ground's flat faces stood a few centimetres over the hill's curve at the cut's top edge).
const ON_CLIFF: f32 = 0.03;
const OVER_CUT: f32 = 0.08;
/// How far out from a cliff's face its roof stands over it (m).
const STAND_OUT: f32 = 0.25;
/// The carve's rock walls beside the floor (m), as js/entrance.js `WALL`.
const WALL: f32 = 1.2;

/// How far past its rock's sides and back the roof's top runs: out over the carve's cut faces to where it reads the ground, so it
/// ends on the hill. (Ending at the rock with the height read there, it stood the read's reach times the slope over a steep hill.)
/// None for a sinkhole's or a stair's, whose roof is the ground's level.
fn reach(e: &Entrance) -> f32 {
    if matches!(e.kind, Kind::Sinkhole | Kind::Stairwell) { 0.0 } else { READ_OUT }
}
/// [`reach`] of entrance `e`, how far (0 to 1) `cliff` its hill is a cliff: a cave cut into a cliff's a metre further, over the
/// ground beside the cut, which the ground draws lit as sloping down into the cut under the roof (a dark band round it)
/// (js/entrance.js `reachOf`).
fn reach_of(e: &Entrance, cliff: f32) -> f32 {
    if e.kind != Kind::Waterfall && reach(e) > 0.0 && cliff > 0.0 { CLIFF_READ_OUT } else { reach(e) }
}
/// The height every cave mouth had before kinds: its arch's numbers are as they were at this height.
const CAVE_HEIGHT: f32 = 2.9;
/// How far either side of its middle a mouth's grid has a column (m): where its roof's two sides meet, too narrow to draw.
const MIDDLE: f32 = 0.001;
/// How far past the floor inside its mouth a cliff cave's roof reads its own place (m): clear of the floor's dark, which the
/// shade's 1.25 m grid spreads about that far.
const OWN_FROM: f32 = 1.4;

fn seed(e: &Entrance) -> f32 {
    e.x * 0.37 + e.y * 0.61
}

/// u of the lip's edge at v: ragged; a square-cut opening's is straight, at its face.
pub fn lip(e: &Entrance, v: f32) -> f32 {
    if e.kind.square() {
        return FACE;
    }
    // (straight across from 0.4 m inside its sides out: a lip slanting where it meets the face shows the rock's paint turned)
    let (s, m) = (seed(e), (e.width / 2.0 - 0.4).max(0.0));
    let w = v.clamp(-m, m);
    LIP + 0.22 * (2.3 * w + s).sin() + 0.13 * (5.1 * w + 2.0 * s).sin()
}

/// The underside over the floor at (u, v). A cave's: walls to about a third of its height, an arch to its height in the middle
/// (1 m and 2.9 m as every cave had), a little rough, drooping at the lip. A square-cut opening's: flat at its height.
pub fn under(e: &Entrance, u: f32, v: f32) -> f32 {
    if e.kind.square() {
        return e.height;
    }
    let k = e.height / CAVE_HEIGHT;
    let t = (v / (e.width / 2.0)).clamp(-1.0, 1.0);
    let arch = k * (1.0 + 1.9 * (1.0 - t * t).max(0.0).sqrt());
    let rough = k * 0.12 * (3.7 * v + 1.3 * u + seed(e)).sin();
    let droop = k * 0.25 * ((0.4 - u) / 1.0).clamp(0.0, 1.0);
    arch + rough - droop
}

/// A gate's wing walls: how many blocks at most past each end of its face (out to where the hill behind is down to its floor), and
/// each one's width (m).
const WING_BLOCKS: usize = 10;
const WING_BLOCK: f32 = 0.5;

/// The top of a gate's carved face over the floor (m).
fn facade_top(e: &Entrance) -> f32 {
    e.height + 1.8
}

/// Metres between the samples an entrance's `was` counts in (the editor's grid).
const SAMPLE: f32 = 0.625;

/// The heights `j`'s `was` holds (base64 of 32-bit floats, five a sample: its column and row from the mouth's, its height, paint
/// and softness), by sample; empty without one, or for one that can't be read. The mouth is at (`x`, `y`).
pub fn was_heights(j: &serde_json::Value, x: f32, y: f32) -> HashMap<(i64, i64), f32> {
    use base64::Engine;
    let bytes = j["was"].as_str().and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok()).unwrap_or_default();
    // (rounded as the editor's Math.round)
    let (mi, mj) = ((x / SAMPLE + 0.5).floor() as i64, (y / SAMPLE + 0.5).floor() as i64);
    let list: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    list.as_chunks::<5>().0.iter().filter(|s| s[2].is_finite()).map(|s| ((mi + s[0] as i64, mj + s[1] as i64), s[2])).collect()
}

/// The hill `e` was cut into, as it was before, over its floor at (u, v).
fn hill(e: &Entrance, u: f32, v: f32, height: &dyn Fn(f32, f32) -> f32) -> f32 {
    let (x, y) = e.at(u, v);
    let (i, j) = ((x / SAMPLE).floor(), (y / SAMPLE).floor());
    let (fx, fy) = (x / SAMPLE - i, y / SAMPLE - j);
    let sample = |a: f32, b: f32| {
        let (i, j) = (i + a, j + b);
        e.was.get(&(i as i64, j as i64)).copied().unwrap_or_else(|| height(i * SAMPLE, j * SAMPLE))
    };
    let near = sample(0.0, 0.0) * (1.0 - fx) + sample(1.0, 0.0) * fx;
    let far = sample(0.0, 1.0) * (1.0 - fx) + sample(1.0, 1.0) * fx;
    near * (1.0 - fy) + far * fy - e.floor
}

/// How far (0 to 1) the hill `e` was cut into is a cliff standing over the whole mouth: 0 for a mound raised round it, a built
/// one, or one saved without its ground (js/entrance.js `hill`).
fn cliff(e: &Entrance, height: &dyn Fn(f32, f32) -> f32) -> f32 {
    if e.was.is_empty() || reach(e) == 0.0 || matches!(e.kind, Kind::Gate | Kind::Barrow) {
        return 0.0;
    }
    let over = [e.depth / 2.0, e.depth].into_iter().flat_map(|u| [-1.0, 0.0, 1.0].map(|k| (u, k * e.width / 2.0)));
    smoothstep(0.0, 1.5, over.map(|(u, v)| hill(e, u, v, height) - under(e, u, v) - THICK).fold(f32::MAX, f32::min))
}

/// The roof's top over the floor at (u, v), from the ground `height` (area metres to height) round the opening.
/// Past the rock's sides and back (out to [`reach_of`]) it runs on to the ground, a little under it.
pub fn top(e: &Entrance, u: f32, v: f32, height: &dyn Fn(f32, f32) -> f32) -> f32 {
    let k = cliff(e, height);
    let (vr, r) = (e.width / 2.0 + side_at(e, k), reach_of(e, k));
    let vo = vr + r;
    let (u0, u1) = (if e.kind.square() { FACE } else { LIP }, e.depth + r);
    let s = ((u - u0) / (u1 - u0)).clamp(0.0, 1.0);
    let t = ((v + vo) / (2.0 * vo)).clamp(0.0, 1.0);
    let ground = |u: f32, v: f32| {
        let (x, y) = e.at(u, v);
        height(x, y) - e.floor
    };
    let along = |s: f32| u0 + s * (u1 - u0);
    let across = |t: f32| -vo + t * 2.0 * vo;
    // (a cave lower than the old 2.9 m keeps their lip's top: a thicker lip, not a trough in the hill; a barrow's roof is the
    // mound over it: its front at the mound's height beside it)
    let thicker = if e.kind == Kind::Barrow { 0.0 } else { (CAVE_HEIGHT - e.height).max(0.0) };
    let mound = |t: f32| (1.0 - t) * ground(u0, -(vr + READ_OUT)) + t * ground(u0, vr + READ_OUT);
    let front = |t: f32| match e.kind {
        Kind::Gate => facade_top(e),
        Kind::Barrow => (under(e, u0, across(t)) + THICK).max(mound(t)),
        // (a sinkhole's lip is the ground's edge round the pit; a stair's roof the ground over its room, under its coping)
        Kind::Sinkhole | Kind::Stairwell => e.rise.max(under(e, u0, across(t)) + 0.3),
        _ => under(e, u0, across(t)) + THICK + thicker,
    };
    let back = |t: f32| ground(e.depth + READ_OUT, across(t));
    let left = |s: f32| ground(along(s), -(vr + READ_OUT));
    let right = |s: f32| ground(along(s), vr + READ_OUT);
    let (p00, p01) = ((front(0.0) + left(0.0)) / 2.0, (front(1.0) + right(0.0)) / 2.0);
    let (p10, p11) = ((back(0.0) + left(1.0)) / 2.0, (back(1.0) + right(1.0)) / 2.0);
    let coons = (1.0 - s) * front(t) + s * back(t) + (1.0 - t) * left(s) + t * right(s)
        - ((1.0 - s) * (1.0 - t) * p00 + (1.0 - s) * t * p01 + s * (1.0 - t) * p10 + s * t * p11);
    let rock = under(e, u.min(e.depth), v) + THICK;
    let blended = coons.max(rock);
    if r == 0.0 {
        return blended;
    }
    // (under the ground by the time it is a little past the rock, so the two never draw in the same place; and never over both the
    // ground there and where it ends: a blend across a hill higher on one side stood over the low side's ground, while over a cut the
    // hill where it ends is the higher, so it still covers the cut)
    let out = ((u - e.depth).max(v.abs() - vr) / r).clamp(0.0, 1.0);
    let w = (4.0 * out).min(1.0);
    let end = ground(if u > e.depth { u1 } else { u }, if v.abs() > vr { vo.copysign(v) } else { v });
    let cap = blended.min(ground(u, v).max(end));
    let roof = blended + (cap - blended) * w;
    if k == 0.0 {
        return roof - SINK * w;
    }
    // (a cliff's own face and top: the blend bulged over the bed of a stream on it, and stood out of the face half way down)
    // (or the face as the carve swelled it forward beside the notch, where that is higher, and over the notch the face swelled
    // either side of it blended across: the roof sat back behind it, a step down each side)
    // (beside the notch, read a little further in, so standing that much out from the face: a few centimetres over it, two grids'
    // triangles crossed and the ground's came through in slivers. Back behind it at its edges; over the notch, where there is no
    // face to stand out from, as it was: there it stood out past the lip, a crack behind. Nor at the lip, whose rock's front
    // stands up to it: it stood as a flat panel over the face)
    let (b, push, fall) = (e.width / 2.0 + WALL + 0.3, stand_out(e, u, v, out), e.kind == Kind::Waterfall);
    let pushed = |u: f32, v: f32| ground(u + push, v);
    let swelled = if fall {
        f32::NEG_INFINITY
    } else if v.abs() >= b {
        pushed(u, v)
    } else {
        pushed(u, -b) + (pushed(u, b) - pushed(u, -b)) * smoothstep(-b, b, v)
    };
    // (not the ground itself across the notch's walls: where the swell overtook it, a crease ran up from the arch)
    let face = hill(e, u + push, v, height).max(if fall || v.abs() >= b { pushed(u, v) } else { f32::NEG_INFINITY }).max(swelled);
    let own = face.max(rock) * (1.0 - w) + face * w;
    // (behind a fall, under the ground at its edges as before: the water runs over its top)
    if fall {
        return roof + (own - roof) * k - SINK * w;
    }
    // (its last quarter out going under the ground, whose faces came through it in patches; there the two are painted and lit alike)
    let lift = if out < 0.75 { OVER_CUT + (ON_CLIFF - OVER_CUT) * out / 0.75 } else { ON_CLIFF - (ON_CLIFF + SINK) * (out - 0.75) / 0.25 };
    let z = roof + (own - roof) * k + k * lift - SINK * (1.0 - k) * w;
    // (and past its rock's ends, whose front closes it, its front edge down under the ground: it hung over it, a line seen from
    // below)
    let l = lip(e, v);
    let down = smoothstep(vr, vr + 0.4, v.abs()) * (1.0 - smoothstep(l, l + 0.6, u));
    z + (ground(u, v) - SINK - z) * down
}

/// How far further in a cliff cave's roof at (u, v) reads the face, `out` (0 to 1) of the way to its edge: so standing that far
/// out from it ([`top`]; js/entrance.js `standOut`).
fn stand_out(e: &Entrance, u: f32, v: f32, out: f32) -> f32 {
    if e.kind == Kind::Waterfall {
        return 0.0;
    }
    let (hw, l) = (e.width / 2.0, lip(e, v));
    STAND_OUT * (1.0 - 2.0 * smoothstep(0.5, 1.0, out)) * smoothstep(hw + 0.3, hw + 0.7, v.abs()) * smoothstep(l, l + 0.5, u)
}

/// Which side of entrance `e`'s axis (1 or -1) its roof at area point (x, y) reads its ground from: its own side, the two meeting at
/// the grid's middle columns ([`MIDDLE`]) (js/entrance.js `roofSide`).
pub fn roof_side(e: &Entrance, x: f32, y: f32) -> f32 {
    if e.local(x, y).1 < 0.0 { -1.0 } else { 1.0 }
}

/// Where entrance `e`'s roof's top at area point (x, y) reads the ground it is drawn as, its paint and shade: a sinkhole's, the
/// ground a metre behind its mouth; a cave's, the ground at its roof's edge on `sign`'s side ([`roof_side`]) as far in (past the
/// notch, so lit and painted as the hill round it: over a cliff's face the face's rock, over its top the top's grass), inside the
/// mouth's tile (js/entrance.js `roofGround`).
pub fn roof_ground(e: &Entrance, x: f32, y: f32, sign: f32, height: &dyn Fn(f32, f32) -> f32) -> (f32, f32) {
    let (u, v) = e.local(x, y);
    if e.kind == Kind::Sinkhole {
        return e.at(e.depth + 1.0, v);
    }
    let ((tx, ty), hw, k) = (e.tile(), e.width / 2.0, cliff(e, height));
    let (lat, back) = (hw + OWN_FROM - v.abs(), e.depth + OWN_FROM - u);
    // (a cliff's: its own place, but over the floor inside the mouth, whose paint and shade are the cave's inside, the ground 1.4 m
    // past it beside it: a column further out was another part of a brink that curves. Not the top behind it where that is nearer:
    // a triangle reading one at a corner and the other at the next smeared the floor's dark across it)
    let (bx, by) = if e.kind == Kind::Waterfall || k == 0.0 {
        e.at(u, sign * (hw + side(e) + reach_of(e, k)))
    } else if lat <= 0.0 || back <= 0.0 {
        (x, y)
    } else {
        e.at(u, sign * (hw + OWN_FROM))
    };
    let inset = 0.2;
    let (tx, ty) = (tx as f32 * TILE, ty as f32 * TILE);
    (bx.clamp(tx + inset, tx + TILE - inset), by.clamp(ty + inset, ty + TILE - inset))
}

/// The normal of entrance `e`'s roof's top at area point (x, y), z up: a natural cave's is lit by its own shape, the hill as it
/// was, not the ground it reads its paint at; towards its edge, where it lies on the ground, turning to the ground's own, `ground`
/// (x, y) (its edge was a line where the two were lit apart) (js/entrance.js `roofNormal`).
pub fn roof_normal(e: &Entrance, x: f32, y: f32, height: &dyn Fn(f32, f32) -> f32, ground: &dyn Fn(f32, f32) -> [f32; 3]) -> [f32; 3] {
    let z = |x: f32, y: f32| {
        let (u, v) = e.local(x, y);
        top(e, u, v, height)
    };
    let d = 0.3;
    let (gx, gy) = ((z(x + d, y) - z(x - d, y)) / (2.0 * d), (z(x, y + d) - z(x, y - d)) / (2.0 * d));
    let l = (gx * gx + gy * gy + 1.0).sqrt();
    let own = [-gx / l, -gy / l, 1.0 / l];
    let (u, v) = e.local(x, y);
    let k = cliff(e, height);
    let (vr, r) = (e.width / 2.0 + side_at(e, k), reach_of(e, k));
    let out = if r > 0.0 { ((u - e.depth).max(v.abs() - vr) / r).clamp(0.0, 1.0) } else { 0.0 };
    // (and where it lies on the cliff as it was: the ground beside the notch is lit as that face too, [`hidden_cut`])
    let on = if k > 0.0 {
        k * (1.0 - smoothstep(0.15, 0.5, (top(e, u, v, height) - hill(e, u + stand_out(e, u, v, out), v, height)).abs()))
    } else {
        0.0
    };
    let t = smoothstep(0.5, 1.0, out).max(on);
    if t <= 0.0 {
        return own;
    }
    let g = ground(x, y);
    let n: [f32; 3] = std::array::from_fn(|c| own[c] * (1.0 - t) + g[c] * t);
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    n.map(|c| c / l)
}

/// Where a natural cave's rock at area point (x, y) reads its ground: its lip's face as the roof's top ([`roof_ground`]), the face
/// beside it; inside, its own (the mouth's dark, its cut rock's paint) (js/entrance.js `rockGround`).
pub fn rock_ground(e: &Entrance, x: f32, y: f32, sign: f32, height: &dyn Fn(f32, f32) -> f32) -> (f32, f32) {
    let (u, v) = e.local(x, y);
    if (u - lip(e, v)).abs() < 0.02 { roof_ground(e, x, y, sign, height) } else { (x, y) }
}

/// The samples natural caves' carving lowered under their roofs, each (column, row) to the height it had: the ground's normals read
/// them so, the face beside a notch lit as the face, not turned into the cut the roof hides (js/entrance.js `hiddenCut`). The
/// area is `size` samples each way, `sample` its height at one, `height` its ground.
pub fn hidden_cut(
    entrances: &[Entrance],
    size: [usize; 2],
    sample: &dyn Fn(i64, i64) -> f32,
    height: &dyn Fn(f32, f32) -> f32,
) -> HashMap<(i64, i64), f32> {
    let mut out = HashMap::new();
    for e in entrances.iter().filter(|e| !e.kind.square() && !matches!(e.kind, Kind::Waterfall | Kind::Sinkhole) && !e.was.is_empty()) {
        let k = cliff(e, height);
        if k == 0.0 {
            continue;
        }
        let (vr, r) = (e.width / 2.0 + side_at(e, k), reach_of(e, k));
        for (&(i, j), &h) in e.was.iter() {
            if i < 0 || j < 0 || i >= size[0] as i64 || j >= size[1] as i64 || sample(i, j) >= h - 1e-4 {
                continue;
            }
            let (u, v) = e.local(i as f32 * SAMPLE, j as f32 * SAMPLE);
            if v.abs() <= vr + r && u <= e.depth + r && u >= lip(e, v) {
                out.insert((i, j), h);
            }
        }
    }
    out
}

/// The top of an entrance's hood at (x, y), the highest where hoods overlap, or None where none is: rock falling water runs over
/// (falls.rs), so a fall drawn over a cave lands before its mouth, not inside it (js/entrance.js `hoodTop`). `height`: the ground.
pub fn hood_top(entrances: &[Entrance], x: f32, y: f32, height: &dyn Fn(f32, f32) -> f32) -> Option<f32> {
    entrances
        .iter()
        .filter_map(|e| {
            let (u, v) = e.local(x, y);
            let k = cliff(e, height);
            let (r, vr) = (reach_of(e, k), e.width / 2.0 + side_at(e, k));
            if u > e.depth + r || v.abs() > vr + r || u < lip(e, v) {
                return None;
            }
            let z = e.floor + top(e, u, v, height);
            // (past its rock it is the roof only over the cut's slanting edge, which it covers)
            ((u <= e.depth && v.abs() <= vr) || z > height(x, y)).then_some(z)
        })
        .reduce(f32::max)
}

/// The floor of the entrance whose rock, over its mouth or raised beside it, (x, y) is on, or None: what a fall thrown off the edge
/// above clears (js/entrance.js `mouthFloor`).
pub fn mouth_floor(entrances: &[Entrance], x: f32, y: f32) -> Option<f32> {
    let on = |e: &&Entrance| {
        let (u, v) = e.local(x, y);
        u >= -2.0 && u <= e.depth && v.abs() <= e.width / 2.0 + 2.0
    };
    entrances.iter().filter(on).map(|e| e.floor).reduce(f32::max)
}

/// Whether falling water covers `e`'s mouth, one of its `lines` (each its points from top to foot) after another past all of it: it
/// has then no water of its own (js/entrance.js `coverMouths`).
pub fn covered<'a>(e: &Entrance, lines: impl Iterator<Item = &'a [[f32; 3]]>) -> bool {
    let hw = e.width / 2.0;
    let mut past: Vec<f32> = lines
        // (where it is down before the mouth's middle height, out from its face)
        .filter_map(|pts| pts.iter().find(|p| p[2] < e.floor + e.height / 2.0))
        .map(|p| e.local(p[0], p[1]))
        .filter(|&(u, v)| u < FACE && u > -5.0 && v.abs() < hw + 1.0)
        .map(|(_, v)| v)
        .collect();
    past.sort_by(f32::total_cmp);
    past.len() > 1 && past[0] <= 0.3 - hw && past[past.len() - 1] >= hw - 0.3 && past.windows(2).all(|w| w[1] - w[0] < 1.1)
}

/// Whether (x, y), its ground at `z`, is the ground before or beside a cave behind falling water, not the rock over it: cut dry, in
/// the way of the fall it is behind, which lands on it as on the pool it was (js/entrance.js `fallLands`).
pub fn fall_lands(entrances: &[Entrance], x: f32, y: f32, z: f32) -> bool {
    entrances.iter().filter(|e| e.closure == Closure::Water && z <= e.floor + 1.0).any(|e| {
        let (u, v) = e.local(x, y);
        u >= -4.0 && u <= e.depth + 1.2 && v.abs() <= e.width / 2.0 + 4.0
    })
}

/// An entrance's scenery, in area metres (x, y, z): the roof's top (the hill's paint), its rock (underside and lip), the dark back,
/// and its kind's built parts, each in its own texture ([`PARTS`]).
pub struct Scenery {
    /// The roof's top, painted as the hill around it.
    pub top: Vec<[[f32; 3]; 3]>,
    /// The rock: the roof's underside and its lip, a square opening's jambs.
    pub rock: Vec<[[f32; 3]; 3]>,
    /// The dark back, which hides that the cave ends there.
    pub back: Vec<[[f32; 3]; 3]>,
    /// The built parts, by name ([`PARTS`]), in the order they are first made.
    pub parts: Vec<(&'static str, Vec<[[f32; 3]; 3]>)>,
}

impl Scenery {
    /// The triangles of part `name`.
    fn part(&mut self, name: &'static str) -> &mut Vec<[[f32; 3]; 3]> {
        let k = self.parts.iter().position(|(n, _)| *n == name).unwrap_or_else(|| {
            self.parts.push((name, Vec::new()));
            self.parts.len() - 1
        });
        &mut self.parts[k].1
    }
}

/// The parts an entrance is built of and each one's stock texture (None: the entrance's rock, the hill's). js/entrance.js
/// `PARTS` has the same, with the words its texture picker looks for.
pub const PARTS: [(&str, Option<&str>); 9] = [
    ("face", Some("trm02_wall01")),
    ("pillars", Some("tni02_stone01")),
    ("lintel", Some("tni02_stone01")),
    ("steps", Some("tni02_stone01")),
    ("timbers", Some("tcm02_wood01")),
    ("rails", Some("tcm02_wood01")),
    ("slabs", Some("tni02_stone01")),
    ("walls", Some("trm02_wall01")),
    ("vines", Some("tdr01_e_plt01")),
];

impl Entrance {
    /// The texture of its part `part`: its own (`textures`), else the part's stock one; None: its rock.
    pub fn texture(&self, part: &str) -> Option<String> {
        self.textures
            .iter()
            .find(|(p, _)| p == part)
            .map(|(_, t)| t.clone())
            .or_else(|| PARTS.iter().find(|(p, _)| *p == part).and_then(|(_, t)| t.map(str::to_string)))
    }

    /// Its floor's walkmesh surface (a surfacemat.2da row): its own, else its kind's (stone for a built one, dirt for a mine);
    /// None: the paint's, as a cave's.
    pub fn floor_surface(&self) -> Option<u32> {
        self.surface.or(match self.kind {
            Kind::Gate | Kind::Barrow | Kind::Stairwell => Some(4),
            Kind::Adit => Some(1),
            _ => None,
        })
    }

    /// Where its approach starts, in area metres: 2 m before the foot of its steps or the head of its stair, past a sinkhole's
    /// far rim, else on the ramp before its apron.
    pub fn outside(&self) -> (f32, f32) {
        let u = match self.approach {
            Approach::Steps => APRON - steps(self) as f32 * STEP_TREAD - 2.0,
            Approach::Down => APRON - steps(self) as f32 * STAIR_TREAD - 2.0,
            Approach::Spiral => sink_start(self) - 1.0,
            Approach::Level => APRON - 2.5,
        };
        self.at(u, 0.0)
    }

    /// A step before its door, in area metres: where a creature walking in stands to use it.
    pub fn before_door(&self) -> (f32, f32) {
        let ([x, y, _], _) = self.door();
        let (a, _) = self.axes();
        (x - a[0] * 0.8, y - a[1] * 0.8)
    }

    /// Whether (u, v) is on its floor: the notch, the apron and its steps or stair.
    pub fn on_floor(&self, u: f32, v: f32) -> bool {
        let flight = match self.approach {
            Approach::Steps => steps(self) as f32 * STEP_TREAD,
            Approach::Down => steps(self) as f32 * STAIR_TREAD,
            _ => 0.0,
        };
        v.abs() <= self.width / 2.0 + 0.3 && u >= APRON - flight && u <= self.depth
    }
}

/// The surface the floor of an entrance at (x, y) gives its walkmesh there, if one does: its own, else stone where the
/// texture `painted` there (a cave's rock) is not walked.
pub fn floor_surface(x: f32, y: f32, painted: u32) -> Option<u32> {
    let hm = heightmap::current()?;
    hm.entrances.iter().find_map(|e| {
        let (u, v) = e.local(x, y);
        if !e.on_floor(u, v) {
            return None;
        }
        e.floor_surface().or((painted == super::MAT_NONWALK).then_some(4))
    })
}

/// How far (m) under an entrance's floor the ground may lie for the walkmesh to keep the floor there: as far as the walkmesh may
/// stray from its ground anyway (plan.rs `WALK_ERROR`).
const FLOOR_GAP: f32 = 0.25;
/// The same for the way down a sinkhole's pit, one slope the carve cuts but never fills: on a hillside its head stands over the
/// lower ground there as it was carved, 0.35 m on ground falling 1 in 10.
const PIT_GAP: f32 = 0.5;
/// Over how much more depth (m) the walkmesh comes down from the floor to ground deeper than that: a bank as steep as 1 in 1
/// still walks in between.
const FLOOR_FADE: f32 = 2.0;

/// The walk surface in an entrance's mouth at (x, y), if (x, y) is in one: its height, and whether it is the entrance's floor. The
/// floor is level from side to side, so the walkmesh walks its whole width, not only what the ground's 1 m samples leave between
/// its walls. The apron before it is level too, and a sinkhole's pit (which reaches its lip) rises as the editor carves it.
/// Where the ground was dug away under the floor since (nwn-module#1843), it is that ground's instead.
pub fn floor_at(x: f32, y: f32) -> Option<(f32, bool)> {
    let hm = heightmap::current().filter(|h| !h.entrances.is_empty())?;
    hm.entrances.iter().find_map(|e| floor_over(e, hm.spacing, &super::terrain::walk_ground, x, y))
}

/// [`floor_at`] of entrance `e` over the walked ground `ground`, its samples `spacing` metres apart.
fn floor_over(e: &Entrance, spacing: f32, ground: &dyn Fn(f32, f32) -> f32, x: f32, y: f32) -> Option<(f32, bool)> {
    let floor = floor_of(e, x, y)?;
    let sunk = |f: f32, ground: f32| sunk(f - ground, if f > e.floor { PIT_GAP } else { FLOOR_GAP });
    // Judged at the ground's samples round it that are on the floor: between the last of them and lower ground beside it (a sea
    // cave's apron over the water) the ground falls away under a floor as it was carved.
    let (i, j) = ((x / spacing).floor(), (y / spacing).floor());
    let (tx, ty) = (x / spacing - i, y / spacing - j);
    let (mut sum, mut weight) = (0.0, 0.0);
    for (di, dj, w) in [(0.0, 0.0, (1.0 - tx) * (1.0 - ty)), (1.0, 0.0, tx * (1.0 - ty)), (0.0, 1.0, (1.0 - tx) * ty), (1.0, 1.0, tx * ty)]
    {
        let (px, py) = ((i + di) * spacing, (j + dj) * spacing);
        if let Some(f) = floor_of(e, px, py).filter(|_| w > 0.0) {
            sum += w * sunk(f, ground(px, py));
            weight += w;
        }
    }
    let down = if weight > 0.0 { sum / weight } else { sunk(floor, ground(x, y)) };
    Some((floor - down, down == 0.0))
}

/// How far under the floor the walk surface lies where the ground is `gap` metres under it, the floor kept up to `near`.
fn sunk(gap: f32, near: f32) -> f32 {
    if gap <= near { 0.0 } else { gap - (near * (1.0 - (gap - near) / FLOOR_FADE)).max(0.0) }
}

/// Where entrance `e`'s floor no longer matches the ground: the ground's sample in its mouth and on its apron furthest under the
/// floor, else the one in front of its mouth furthest over it ([x, y], how far under, less than 0 for over), if more than
/// [`FLOOR_GAP`]. (Beside and behind the mouth the carve's rock is over the floor. A sinkhole's pit is measured from its lowest.)
pub fn off_ground(e: &Entrance, spacing: f32, ground: &dyn Fn(f32, f32) -> f32) -> Option<([f32; 2], f32)> {
    let far = e.depth + e.width + 2.0 * sink_radius(e) - sink_start(e);
    let samples = |c: f32| ((c - far) / spacing).ceil() as i64..=((c + far) / spacing).floor() as i64;
    let mut gaps = Vec::new();
    for (i, j) in samples(e.y).flat_map(|j| samples(e.x).map(move |i| (i, j))) {
        let (x, y) = (i as f32 * spacing, j as f32 * spacing);
        let (u, v) = e.local(x, y);
        // (not a sample on the floor's edge itself: the carve may have left it out)
        if floor_of(e, x, y).is_some() && (v.abs() - e.width / 2.0).abs() > 1e-3 && (u - APRON).abs() > 1e-3 {
            gaps.push(([x, y], e.floor - ground(x, y), u < LIP && e.approach != Approach::Spiral));
        }
    }
    let under = gaps.iter().filter(|g| g.1 > FLOOR_GAP).max_by(|a, b| a.1.total_cmp(&b.1));
    let over = || gaps.iter().filter(|g| g.2 && g.1 < -FLOOR_GAP).min_by(|a, b| a.1.total_cmp(&b.1));
    under.or_else(over).map(|g| (g.0, g.1))
}

/// The floor of `e` at (x, y) as it was carved, if (x, y) is on it.
fn floor_of(e: &Entrance, x: f32, y: f32) -> Option<f32> {
    let (u, v) = e.local(x, y);
    if e.approach == Approach::Spiral && u < 0.0 {
        if let Some(s) = pit(e, u, v) {
            return Some(e.floor + s);
        }
        // (beside the pit its mouth's floor starts at the lip: the pit's wall runs into the mouth's sides)
        if u < LIP {
            return None;
        }
    }
    (v.abs() <= e.width / 2.0 && (APRON..=e.depth).contains(&u)).then_some(e.floor)
}

/// A sinkhole's pit's radius (m): 0.7 of its mouth's width, so a wider sinkhole has a wider pit (js/entrance.js `sinkRadius`).
fn sink_radius(e: &Entrance) -> f32 {
    (0.7 * e.width).clamp(1.2, 6.0)
}

/// The steepest a sinkhole's way down slopes (rise a metre): walkable.
const SINK_SLOPE: f32 = 0.95;

/// Where a sinkhole's way down starts (u): a cut through its far rim, so its wall drops upright all round, as far out as its
/// slope needs to stay walkable.
fn sink_start(e: &Entrance) -> f32 {
    APRON - (2.0 * sink_radius(e) - 1.0).max(e.rise / SINK_SLOPE)
}

/// Whether (u, v) is in the cut through a sinkhole's far rim where its way down starts.
fn sink_cut(e: &Entrance, u: f32, v: f32) -> bool {
    (sink_start(e)..-sink_radius(e)).contains(&u) && v.abs() <= 1.4 + 0.15 * (2.1 * u + seed(e)).sin()
}

/// A sinkhole's rim's radius at angle `a` round its middle (0: towards the mouth): ragged, and wider on the mouth's side, so the
/// pit's wall runs into the mouth's sides (js/entrance.js `sinkRim`, the same).
fn sink_rim(e: &Entrance, a: f32) -> f32 {
    let s = seed(e);
    let m = a.cos().max(0.0).powi(2);
    let ragged = 0.07 * (3.0 * a + s).sin() + 0.05 * (5.0 * a + 2.0 * s).sin() + 0.03 * (9.0 * a + 3.0 * s).sin();
    sink_radius(e) * (0.9 + ragged * (1.0 - m)) + 0.5 * m
}

/// How far (m) (u, v) in a sinkhole's pit is inside its rim.
fn pit_rim(e: &Entrance, u: f32, v: f32) -> f32 {
    let r = sink_radius(e);
    sink_rim(e, v.atan2(u + r)) - (u + r).hypot(v)
}

/// A sinkhole's pit at (u, v), if there: its floor's height over the mouth's, one slope from a cut through the far rim down to
/// the mouth, its wall upright all round (js/entrance.js `pit`, the same).
fn pit(e: &Entrance, u: f32, v: f32) -> Option<f32> {
    let cut = sink_cut(e, u, v);
    let inside = pit_rim(e, u, v) >= 0.0;
    // (not past the lip: under the roof the room is its own cut, no wider than the roof)
    (u <= LIP && (cut || inside)).then(|| e.rise * ((APRON - u) / (APRON - sink_start(e))).clamp(0.0, 1.0))
}

/// How far out from a sinkhole's rim its rock is shaded (m): the ring of rock paint round the rim, lit, was a pale line.
const RIM_SHADE: f32 = 0.9;

fn smoothstep(a: f32, b: f32, t: f32) -> f32 {
    let s = ((t - a) / (b - a)).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// How much darker the shadow map is at (u, v) (height `z`) round and in a sinkhole's pit: the slope down it darker the deeper it
/// is, and its wall shaded rock from the rim down into the dark (the sunlit wall read as a bright cliff), with its rim.
fn sink_darkness(e: &Entrance, u: f32, v: f32, z: Option<f32>) -> f32 {
    let depth = z.map_or(0.0, |z| ((e.floor + e.rise - z) / e.rise.max(1.0)).clamp(0.0, 1.0));
    let mut f = if pit(e, u, v).is_some() { 1.0 - 0.7 * depth.powf(0.7) } else { 1.0 };
    if !sink_cut(e, u, v) && u <= LIP {
        // (r: how far inside the rim; the wall stands within a sample of it, the floor at its foot takes some of its shade)
        // (the shadow map is read from above, so an upright wall's whole height takes the few texels inside the rim: shaded as a
        // wall in shadow, not by the height the ground there is read at)
        let r = pit_rim(e, u, v);
        let wall = smoothstep(-RIM_SHADE, 0.0, r) * (1.0 - smoothstep(0.7, 1.3, r));
        let shaded = 0.4 - 0.25 * depth.powf(0.6);
        f = f.min(1.0 - wall * (1.0 - shaded));
    }
    f
}

/// Triangles of a quad a, b, c, d, turned to face `up` (z) or else outward from the cave (-u).
fn quad(out: &mut Vec<[[f32; 3]; 3]>, q: [[f32; 3]; 4], facing: [f32; 3]) {
    for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
        let (a, b, c) = (t[0], t[1], t[2]);
        let n = [
            (b[1] - a[1]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[1] - a[1]),
            (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]),
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]),
        ];
        let dot = n[0] * facing[0] + n[1] * facing[1] + n[2] * facing[2];
        out.push(if dot < 0.0 { [a, c, b] } else { t });
    }
}

/// The scenery of entrance `e` on the ground `height` gives: the roof follows the slope it cuts into.
pub fn scenery(e: &Entrance, height: &dyn Fn(f32, f32) -> f32) -> Scenery {
    let k = cliff(e, height);
    let (nu, nv) = (((e.depth - LIP) / 0.5).ceil() as usize, ((e.width + 2.0 * side_at(e, k)) / 0.5).ceil() as usize);
    let (vr, hw) = (e.width / 2.0 + side_at(e, k), e.width / 2.0);
    let (a, _) = e.axes();
    let out = [-a[0], -a[1], 0.0];
    let world = |u: f32, v: f32, z: f32| {
        let (x, y) = e.at(u, v);
        [x, y, e.floor + z]
    };
    // The grid: v across, u from the ragged lip to the back. Its columns across, with two a hair either side of its middle: a roof
    // drawn as the ground reads each side's ground on its own side ([`roof_ground`]), so the two meet in a line there, not across a
    // triangle's width.
    let mut cols: Vec<f32> = (0..=nv).map(|j| -vr + j as f32 * 2.0 * vr / nv as f32).filter(|v| v.abs() > MIDDLE).collect();
    let mid = cols.iter().position(|&v| v > 0.0).unwrap_or(cols.len());
    cols.splice(mid..mid, [-MIDDLE, MIDDLE]);
    // (a cliff cave's sides, JAMB past its opening, down to its floor: columns at the opening's edges, the jambs' inner faces)
    let jamb = jambs(e, k);
    if jamb {
        for v in [-hw - 0.05, -hw, hw, hw + 0.05] {
            if !cols.iter().any(|c| (c - v).abs() < 0.02) {
                cols.push(v);
            }
        }
        cols.sort_by(f32::total_cmp);
    }
    let low = |u: f32, v: f32| if jamb && v.abs() > hw + 0.03 { -0.1 } else { under(e, u, v) };
    let nc = cols.len() - 1;
    let uv_at = |i: usize, j: usize| {
        let v = cols[j];
        let l = lip(e, v);
        (l + i as f32 * (e.depth - l) / nu as f32, v)
    };
    let mut sc = Scenery { top: Vec::new(), rock: Vec::new(), back: Vec::new(), parts: Vec::new() };
    let (_, b) = e.axes();
    for i in 0..nu {
        for j in 0..nc {
            let c = [uv_at(i, j), uv_at(i + 1, j), uv_at(i + 1, j + 1), uv_at(i, j + 1)];
            // (down, and a jamb's inner face in towards the opening)
            let s = -(cols[j] + cols[j + 1]).signum();
            quad(&mut sc.rock, c.map(|(u, v)| world(u, v, low(u, v))), [b[0] * s, b[1] * s, -1.0]);
        }
    }
    // The top: the rock's grid, and rows and columns on past its sides and back out to the hill ([`reach_of`]).
    let r = reach_of(e, cliff(e, height));
    let nr = (r / 0.5).ceil() as usize;
    let top_at = |i: usize, j: usize| {
        let v = if j < nr {
            -vr - r + j as f32 * r / nr as f32
        } else if j > nr + nc {
            vr + (j - nr - nc) as f32 * r / nr as f32
        } else {
            cols[j - nr]
        };
        let l = lip(e, v);
        (if i <= nu { l + i as f32 * (e.depth - l) / nu as f32 } else { e.depth + (i - nu) as f32 * r / nr as f32 }, v)
    };
    for i in 0..nu + nr {
        for j in 0..nc + 2 * nr {
            let c = [top_at(i, j), top_at(i + 1, j), top_at(i + 1, j + 1), top_at(i, j + 1)];
            quad(&mut sc.top, c.map(|(u, v)| world(u, v, top(e, u, v, height))), [0.0, 0.0, 1.0]);
        }
    }
    // The lip: from the underside up to the top, facing out.
    for j in 0..nc {
        let (u0, v0) = uv_at(0, j);
        let (u1, v1) = uv_at(0, j + 1);
        let q = [
            world(u0, v0, low(u0, v0)),
            world(u1, v1, low(u1, v1)),
            world(u1, v1, top(e, u1, v1, height)),
            world(u0, v0, top(e, u0, v0, height)),
        ];
        quad(&mut sc.rock, q, out);
    }
    // Its two ends, from its underside up to the top, facing out to the side: where its lip stands out past the face, the notch
    // showed through as a crack seen from the side.
    for i in 0..nu {
        for j in [0, nc] {
            let ((u0, v0), (u1, v1)) = (uv_at(i, j), uv_at(i + 1, j));
            let q = [
                world(u0, v0, low(u0, v0)),
                world(u1, v1, low(u1, v1)),
                world(u1, v1, top(e, u1, v1, height)),
                world(u0, v0, top(e, u0, v0, height)),
            ];
            // (the near end's quad taken from its other corner, so its diagonal runs as the editor's)
            let (q, s) = if j == 0 { ([q[1], q[0], q[3], q[2]], -1.0) } else { (q, 1.0) };
            quad(&mut sc.rock, q, [b[0] * s, b[1] * s, 0.0]);
        }
    }
    // The dark back: the arch's shape, at the back wall.
    let ub = e.depth - 0.05;
    for j in 0..nv {
        let (v0, v1) = (-hw + j as f32 * e.width / nv as f32, -hw + (j + 1) as f32 * e.width / nv as f32);
        let q = [world(ub, v0, -0.1), world(ub, v1, -0.1), world(ub, v1, under(e, ub, v1)), world(ub, v0, under(e, ub, v0))];
        quad(&mut sc.back, q, out);
    }
    frame(e, &mut sc, height);
    if e.closure == Closure::Water && !falls::covers(e) {
        water_lip(e, &mut sc.rock, height);
    }
    sc
}

/// A box from (u0, v0, z0) to (u1, v1, z1) in entrance `e`'s frame (z over its floor), its faces outward; no bottom.
fn cuboid(e: &Entrance, out: &mut Vec<[[f32; 3]; 3]>, [u0, v0, z0]: [f32; 3], [u1, v1, z1]: [f32; 3]) {
    let (a, b) = e.axes();
    let w = |u: f32, v: f32, z: f32| {
        let (x, y) = e.at(u, v);
        [x, y, e.floor + z]
    };
    let dir = |du: f32, dv: f32| [a[0] * du + b[0] * dv, a[1] * du + b[1] * dv, 0.0];
    quad(out, [w(u0, v0, z1), w(u1, v0, z1), w(u1, v1, z1), w(u0, v1, z1)], [0.0, 0.0, 1.0]);
    quad(out, [w(u0, v0, z0), w(u0, v1, z0), w(u0, v1, z1), w(u0, v0, z1)], dir(-1.0, 0.0));
    quad(out, [w(u1, v0, z0), w(u1, v1, z0), w(u1, v1, z1), w(u1, v0, z1)], dir(1.0, 0.0));
    quad(out, [w(u0, v0, z0), w(u1, v0, z0), w(u1, v0, z1), w(u0, v0, z1)], dir(0.0, -1.0));
    quad(out, [w(u0, v1, z0), w(u1, v1, z0), w(u1, v1, z1), w(u0, v1, z1)], dir(0.0, 1.0));
}

/// An upright quad in entrance `e`'s frame across v (at u), from v0 to v1 and z0 to z1, facing `facing` (u direction, -1 out).
fn across(e: &Entrance, out: &mut Vec<[[f32; 3]; 3]>, u: f32, [v0, v1]: [f32; 2], [z0, z1]: [f32; 2], facing: f32) {
    let (a, _) = e.axes();
    let w = |v: f32, z: f32| {
        let (x, y) = e.at(u, v);
        [x, y, e.floor + z]
    };
    quad(out, [w(v0, z0), w(v1, z0), w(v1, z1), w(v0, z1)], [a[0] * facing, a[1] * facing, 0.0]);
}

/// An upright quad along u (at v), from u0 to u1, from the heights `z0(u)` to `z1(u)`, facing `facing` (v direction).
fn along(e: &Entrance, out: &mut Vec<[[f32; 3]; 3]>, v: f32, [u0, u1]: [f32; 2], z: &dyn Fn(f32) -> [f32; 2], facing: f32) {
    let (_, b) = e.axes();
    let n = ((u1 - u0) / 0.6).ceil().max(1.0) as usize;
    for i in 0..n {
        let (ua, ub) = (u0 + (u1 - u0) * i as f32 / n as f32, u0 + (u1 - u0) * (i + 1) as f32 / n as f32);
        let w = |u: f32, z: f32| {
            let (x, y) = e.at(u, v);
            [x, y, e.floor + z]
        };
        let ([a0, a1], [b0, b1]) = (z(ua), z(ub));
        quad(out, [w(ua, a0), w(ub, b0), w(ub, b1), w(ua, a1)], [b[0] * facing, b[1] * facing, 0.0]);
    }
}

/// How many steps an entrance's flight has: its rise in steps of about [`STEP_RISE`].
pub fn steps(e: &Entrance) -> usize {
    (e.rise / STEP_RISE).round().max(1.0) as usize
}

/// The built frame of entrance `e`: a square opening's jambs, and its kind's facade, pillars, lintel, timber, slabs, steps and
/// stair walls.
fn frame(e: &Entrance, sc: &mut Scenery, height: &dyn Fn(f32, f32) -> f32) {
    let (hw, h) = (e.width / 2.0, e.height);
    if e.kind.square() {
        // The jambs: the opening's sides cut upright, over the carve's slope from floor to wall.
        across_jamb(e, &mut sc.rock, hw, h);
    }
    if e.kind == Kind::Gate {
        // The face cut flat and dressed across the whole rock (js/entrance.js carves the rock upright behind it), its top and
        // ends closed, under a cornice.
        let (fw, top) = (hw + 4.0, facade_top(e) + 0.6);
        let face = sc.part("face");
        across(e, face, FACE, [hw, fw], [-0.4, top], -1.0);
        across(e, face, FACE, [-fw, -hw], [-0.4, top], -1.0);
        across(e, face, FACE, [-hw, hw], [h, top], -1.0);
        cuboid(e, face, [FACE, -fw, top - 0.4], [FACE + 1.4, fw, top]);
        for s in [-1.0, 1.0] {
            along(e, face, s * fw, [FACE, FACE + 1.4], &|_| [-0.4, top], s);
        }
        cuboid(e, sc.part("lintel"), [FACE - 0.35, -fw - 0.2, top - 0.3], [FACE + 0.1, fw + 0.2, top + 0.1]);
        // Wing walls past its ends, blocks stepping down with the hill behind them to where it is down to the floor, so the
        // hill's slanted rock shows nowhere beside the face (js/entrance.js the same).
        let ground = |u: f32, v: f32| {
            let (x, y) = e.at(u, v);
            height(x, y) - e.floor
        };
        let cap = top - 0.4;
        for s in [-1.0f32, 1.0] {
            for k in 0..WING_BLOCKS {
                let (va, vb) = (s * (fw + k as f32 * WING_BLOCK), s * (fw + (k + 1) as f32 * WING_BLOCK));
                let hill = ground(FACE + 1.0, (va + vb) / 2.0);
                if hill < 0.3 {
                    continue;
                }
                cuboid(e, sc.part("face"), [FACE, va.min(vb), -0.4], [FACE + 1.4, va.max(vb), (hill + 0.5).min(cap)]);
            }
        }
    }
    if e.dressing.contains(&Dress::Pillars) || e.kind == Kind::Gate {
        // Square pillars either side, on bases and under capitals, carrying a lintel.
        let (u0, u1) = (FACE - 0.9, FACE - 0.1);
        for s in [-1.0f32, 1.0] {
            let (va, vb) = (s * (hw + 0.25), s * (hw + 1.05));
            let (v0, v1) = (va.min(vb), va.max(vb));
            let pillars = sc.part("pillars");
            cuboid(e, pillars, [u0 - 0.1, v0 - 0.1, -0.3], [u1 + 0.1, v1 + 0.1, 0.35]);
            cuboid(e, pillars, [u0, v0, 0.35], [u1, v1, h - 0.3]);
            cuboid(e, pillars, [u0 - 0.1, v0 - 0.1, h - 0.3], [u1 + 0.1, v1 + 0.1, h]);
        }
        cuboid(e, sc.part("lintel"), [u0 - 0.15, -(hw + 1.35), h], [u1 + 0.1, hw + 1.35, h + 0.8]);
    }
    if e.closure == Closure::Vines {
        // Strands hanging from the lip across the opening, ragged, some to the floor, both sides drawn (a leafy texture with
        // holes: drawn see-through).
        let mouth = if e.kind.square() { FACE } else { LIP };
        let n = (e.width / 0.22).ceil() as usize;
        let vines = sc.part("vines");
        for k in 0..n {
            let v = -hw + e.width * (k as f32 + 0.5) / n as f32;
            let top = under(e, mouth + 0.2, v) + 0.1;
            let len = top * (0.45 + 0.5 * (0.5 + 0.5 * (k as f32 * 2.17 + seed(e)).sin()));
            let u = mouth + 0.15 + 0.12 * (k as f32 * 1.3).sin();
            for (a, b) in [(-0.13f32, 0.13f32), (0.13, -0.13)] {
                let (x0, y0) = e.at(u, v + a);
                let (x1, y1) = e.at(u, v + b);
                let q = [[x0, y0, e.floor + top - len], [x1, y1, e.floor + top - len], [x1, y1, e.floor + top], [x0, y0, e.floor + top]];
                vines.push([q[0], q[1], q[2]]);
                vines.push([q[0], q[2], q[3]]);
            }
        }
    }
    if e.kind == Kind::Adit {
        // Timber sets: posts and a cap at the mouth and halfway in, lagging over the roof between them.
        let t = 0.26;
        for u in [FACE + 0.05, e.depth * 0.5] {
            for s in [-1.0f32, 1.0] {
                let v = s * (hw - t / 2.0);
                cuboid(e, sc.part("timbers"), [u, v - t / 2.0, -0.05], [u + t, v + t / 2.0, h - t]);
            }
            cuboid(e, sc.part("timbers"), [u - 0.05, -(hw + 0.15), h - t], [u + t + 0.05, hw + 0.15, h]);
        }
    }
    if e.dressing.contains(&Dress::Rails) {
        // Two rails on sleepers, from before the mouth into the dark.
        let (u0, u1) = (APRON - 1.0, e.depth - 0.2);
        let mut u = u0;
        while u < u1 {
            cuboid(e, sc.part("rails"), [u, -0.65, -0.02], [u + 0.18, 0.65, 0.06]);
            u += 0.6;
        }
        for s in [-1.0f32, 1.0] {
            cuboid(e, sc.part("rails"), [u0, s * 0.45 - 0.04, 0.06], [u1, s * 0.45 + 0.04, 0.14]);
        }
    }
    if e.kind == Kind::Barrow {
        // Two upright slabs and a capstone.
        for s in [-1.0f32, 1.0] {
            let (va, vb) = (s * hw, s * (hw + 0.55));
            cuboid(e, sc.part("slabs"), [FACE - 0.35, va.min(vb), -0.3], [FACE + 0.35, va.max(vb), h]);
        }
        cuboid(e, sc.part("slabs"), [FACE - 0.5, -(hw + 0.85), h], [FACE + 0.5, hw + 0.85, h + 0.55]);
    }
    match e.approach {
        Approach::Steps => {
            // A flight down from the apron to the ground: each step a block from below the ground to its tread.
            let n = steps(e);
            let r = e.rise / n as f32;
            let vw = hw + 0.4;
            let steps = sc.part("steps");
            cuboid(e, steps, [APRON, -vw, -e.rise - 0.3], [FACE - 0.05, vw, 0.02]);
            for k in 1..n {
                let u1 = APRON - (k - 1) as f32 * STEP_TREAD;
                cuboid(e, steps, [u1 - STEP_TREAD, -vw, -e.rise - 0.3], [u1, vw, 0.02 - k as f32 * r]);
            }
        }
        Approach::Down => {
            // A stair down from the ground to the apron between walls, a low wall round its top, a face over the opening.
            let n = steps(e);
            let r = e.rise / n as f32;
            let len = n as f32 * STAIR_TREAD;
            let start = APRON - len;
            for k in 0..n {
                let u0 = start + k as f32 * STAIR_TREAD;
                cuboid(e, sc.part("steps"), [u0, -hw - 0.05, -0.4], [u0 + STAIR_TREAD, hw + 0.05, e.rise - (k + 1) as f32 * r + 0.02]);
            }
            let wall = hw + 0.3;
            let top = e.rise + 0.15;
            for s in [-1.0f32, 1.0] {
                // (the stair side of each wall, from the treads' line up to a hand over the grass, and a coping stone along it)
                along(e, sc.part("walls"), s * wall, [start, FACE], &|u| [(e.rise * (APRON - u) / len).clamp(0.0, e.rise) - 0.7, top], -s);
                // (and its outer side, over the ground cut a sample past it)
                along(
                    e,
                    sc.part("walls"),
                    s * (wall + 0.55),
                    [start, FACE],
                    &|u| [(e.rise * (APRON - u) / len).clamp(0.0, e.rise) - 0.7, top],
                    s,
                );
                let (va, vb) = (s * (wall - 0.1), s * (wall + 0.55));
                cuboid(e, sc.part("walls"), [start, va.min(vb), top], [FACE + 0.3, va.max(vb), top + 0.18]);
            }
            let walls = sc.part("walls");
            cuboid(e, walls, [FACE - 0.1, -(wall + 0.55), top], [FACE + 0.3, wall + 0.55, top + 0.18]);
            across(e, walls, FACE, [-(wall + 0.45), -hw], [-0.4, top], -1.0);
            across(e, walls, FACE, [hw, wall + 0.45], [-0.4, top], -1.0);
            across(e, walls, FACE, [-hw, hw], [h, top], -1.0);
            // The copings carried on round the room's roof, and the roof stone (bare, it read as a dark slab over the door): within the
            // walls' line, so the ground beside stays as it is.
            let back = e.depth + 0.3;
            for s in [-1.0f32, 1.0] {
                let (va, vb) = (s * (wall - 0.1), s * (wall + 0.55));
                cuboid(e, walls, [FACE + 0.3, va.min(vb), e.rise - 0.3], [back, va.max(vb), top + 0.18]);
            }
            cuboid(e, walls, [back - 0.65, -(wall + 0.55), e.rise - 0.3], [back, wall + 0.55, top + 0.18]);
            // (and the roof between them stone, a little under them)
            cuboid(e, walls, [FACE + 0.3, -(wall - 0.1), e.rise - 0.3], [back - 0.65, wall - 0.1, top + 0.08]);
            // (a stock door is about 3 m tall: over a shallower stair its top came through the roof, so a stone head over it)
            if e.closure.door().is_some() && DOOR_TOP + 0.15 > top + 0.18 {
                cuboid(e, walls, [FACE - 0.1, -(wall + 0.55), e.rise - 0.3], [FACE + 0.75, wall + 0.55, DOOR_TOP + 0.15]);
            }
        }
        _ => {}
    }
}

/// The sheet of falling water in front of a mouth closed by water, drawn as a drawn fall is (falls.rs, its flow look): one sheet
/// from a spill back over its lip down to a little into the apron, wider than the mouth, its top ragged, its sides fading out
/// (the fringe), each corner's coordinates as a fall's (across and down the scrolling texture; metres from the brink and to the
/// landing, for the foam). Tile-centred by `origin`. (The stock fall's flipbook, in overlapping streams, read as stripes.)
pub fn curtain(e: &Entrance, height: &dyn Fn(f32, f32) -> f32, origin: [f32; 3]) -> falls::Curtain {
    let mut c = falls::Curtain::default();
    if e.closure != Closure::Water || falls::covers(e) {
        return c;
    }
    let (hw, n) = curtain_span(e);
    let u = drop_u(e);
    let t = spill_top(e, height);
    // Each line down the sheet, j of n across: its points and their distance along it, the brink its second.
    let line = |j: usize, out: f32| -> (Vec<[f32; 3]>, Vec<f32>) {
        let c = -hw + 2.0 * hw * j as f32 / n as f32;
        let tj = spill_at(e, t, hw, j);
        let at = |uu: f32, v: f32, z: f32| {
            let (x, y) = e.at(uu, v);
            [x, y, e.floor + z]
        };
        let v = c + out;
        let mut pts = vec![at(u + 0.8, v, tj + 0.35), at(u, v, tj)];
        for r in 1..=6 {
            let s = r as f32 / 6.0;
            // (bulging a little out as it falls)
            pts.push(at(u - 0.18 * (std::f32::consts::PI * s).sin() * (1.0 - 0.4 * s), v, tj + s * (-0.2 - tj)));
        }
        off_rock(e, height, &mut pts);
        let mut along = vec![0.0f32];
        for k in 1..pts.len() {
            let (p, q) = (pts[k - 1], pts[k]);
            along.push(along[k - 1] + ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) + (q[2] - p[2]).powi(2)).sqrt());
        }
        let brink = along[1];
        (pts, along.into_iter().map(|d| d - brink).collect())
    };
    let coords = |lateral: f32, along: &[f32], row: usize, fringe: Option<bool>| -> ([f32; 2], [f32; 2]) {
        let a = along[row];
        let land = along[along.len() - 1] - a;
        let down = -(a.max(0.0) + 0.25).sqrt() * falls::FLOW_DOWN;
        let lip = if a < 0.0 { falls::BACK + a } else { a };
        match fringe {
            None => ([lateral / falls::FLOW_ACROSS, down], [lip, land]),
            // (no foam on the fringe: stretched across it, the foam's noise drew sideways smears)
            Some(outer) => ([if outer { 0.02 } else { 0.98 }, down], [lip, land + 3.0]),
        }
    };
    let lines: Vec<_> = (0..=n).map(|j| line(j, 0.0)).collect();
    let lateral = |j: usize| -hw + 2.0 * hw * j as f32 / n as f32;
    for j in 0..n {
        let ((pa, la), (pb, lb)) = (&lines[j], &lines[j + 1]);
        falls::strip(
            &mut c.main,
            pa,
            pb,
            &|on_a, row| if on_a { coords(lateral(j), la, row, None) } else { coords(lateral(j + 1), lb, row, None) },
            origin,
            true,
        );
    }
    // Its sides: a fringe fading out, a little wider lower down.
    for (j, k) in [(0usize, -1.0f32), (n, 1.0)] {
        let (inner, along) = &lines[j];
        let (_, b) = e.axes();
        let outer: Vec<[f32; 3]> = inner
            .iter()
            .enumerate()
            .map(|(r, p)| {
                let w = k * falls::FRINGE * (0.7 + 0.45 * r as f32 / (inner.len() - 1) as f32);
                [p[0] + b[0] * w, p[1] + b[1] * w, p[2]]
            })
            .collect();
        let mut outer = outer;
        off_rock(e, height, &mut outer);
        let fuv = |is_outer: bool, row: usize| coords(0.0, along, row, Some(is_outer));
        if k > 0.0 {
            falls::strip(&mut c.fringe, inner, &outer, &|on_a, row| fuv(!on_a, row), origin, true);
        } else {
            falls::strip(&mut c.fringe, &outer, inner, &fuv, origin, true);
        }
    }
    c
}

/// How far the water over a mouth closed by it keeps off the rock (m): rock slants up between two of its points.
const WATER_OFF: f32 = 0.3;
/// How much further out (m) the water over a mouth may stand from one metre across to the next.
const SWELL: f32 = 0.5;
/// How near (m) to its side a line stands clear of rock as if it stood there: rock between two lines came through the sheet.
const NEAR: f32 = 0.4;

/// Moves a line of the water over a mouth (area points, top to bottom) out from the hill where the ground stands over it: the
/// rock raised beside the mouth stands out past the sheet, which ran down through it; now it runs down the rock's face. Never
/// further in lower down, so it doesn't turn back into the rock; its foot, under the apron, moves with the point over it.
fn off_rock(e: &Entrance, height: &dyn Fn(f32, f32) -> f32, pts: &mut [[f32; 3]]) {
    let (a, b) = e.axes();
    let (hw, n) = curtain_span(e);
    let step = 2.0 * hw / n as f32;
    let side = e.local(pts[0][0], pts[0][1]).1;
    let inside = |x: f32, y: f32, z: f32, d: f32| height(x - a[0] * d, y - a[1] * d) - e.floor + WATER_OFF > (z - e.floor).max(0.3);
    let (mut own, mut shifts) = (vec![0.0f32; pts.len()], vec![0.0f32; pts.len()]);
    // (each line by its neighbours' shifts too, less SWELL a metre between: a line alone stepped out metres past the next, tearing
    // the sheet's foot into rags)
    let most = 4 * (4.0 / (SWELL * step)).ceil() as i32;
    for k in -most..=most {
        let by = k as f32 * step / 4.0;
        if k != 0 && (side + by).abs() > hw + 1.0 {
            continue;
        }
        let mut shift = 0.0f32;
        for ((p, s), own) in pts.iter().zip(&mut shifts).zip(&mut own) {
            while shift < 4.0 && inside(p[0] + b[0] * by, p[1] + b[1] * by, p[2], shift) {
                shift += 0.05;
            }
            if k == 0 {
                *own = shift;
            }
            *s = s.max(shift - SWELL * (by.abs() - NEAR).max(0.0));
        }
    }
    // (its own where rock stands further out before it)
    for (p, (s, own)) in pts.iter_mut().zip(shifts.into_iter().zip(own)) {
        let d = if inside(p[0], p[1], p[2], s) { own } else { s };
        p[0] -= a[0] * d;
        p[1] -= a[1] * d;
    }
}

/// Where the water over a mouth closed by it falls (u).
fn drop_u(e: &Entrance) -> f32 {
    (if e.kind.square() { FACE } else { LIP }) - 0.6
}

/// The water's level top over the mouth's floor: over the highest of the lip's (water spilling off the hill, not the mouth's
/// outline).
fn spill_top(e: &Entrance, height: &dyn Fn(f32, f32) -> f32) -> f32 {
    let (hw, n) = curtain_span(e);
    let lip = (0..=n).map(|j| top(e, LIP, (-hw + 2.0 * hw * j as f32 / n as f32).clamp(-e.width / 2.0, e.width / 2.0), height));
    lip.fold(f32::MIN, f32::max) + 0.5
}

/// The water's top at line j of n across: lower to the sides, a ragged spill, not a ruled edge (js/entrance.js the same).
fn spill_at(e: &Entrance, t: f32, hw: f32, j: usize) -> f32 {
    let n = curtain_span(e).1;
    let c = -hw + 2.0 * hw * j as f32 / n as f32;
    let ef = c.abs() / hw;
    t - 0.8 * ef * ef + 0.1 * (2.3 * j as f32 + seed(e)).sin()
}

/// The rock lip the water pours over: a ragged ledge of blocks across the sheet, their tops 5 cm under its brink, standing out
/// from the hill over the mouth (js/entrance.js the same).
fn water_lip(e: &Entrance, rock: &mut Vec<[[f32; 3]; 3]>, height: &dyn Fn(f32, f32) -> f32) {
    let (hw, n) = curtain_span(e);
    let (u, t, s) = (drop_u(e), spill_top(e, height), seed(e));
    let (a, b) = e.axes();
    let ub = LIP + 0.4;
    for j in 0..n {
        let (v0, v1) = (-hw + 2.0 * hw * j as f32 / n as f32, -hw + 2.0 * hw * (j + 1) as f32 / n as f32);
        // (its top sloping with the water's from side to side, not stepped; its front and its depth ragged)
        let (za, zb) = (spill_at(e, t, hw, j) - 0.05, spill_at(e, t, hw, j + 1) - 0.05);
        let u0 = u + 0.1 + 0.12 * (2.7 * j as f32 + s).sin();
        let d = 0.55 + 0.25 * (1.9 * j as f32 + 2.0 * s).sin().abs();
        let w = |uu: f32, v: f32, z: f32| {
            let (x, y) = e.at(uu, v);
            [x, y, e.floor + z]
        };
        quad(rock, [w(u0, v0, za), w(ub, v0, za), w(ub, v1, zb), w(u0, v1, zb)], [0.0, 0.0, 1.0]);
        quad(rock, [w(u0, v0, za - d), w(u0, v1, zb - d), w(u0, v1, zb), w(u0, v0, za)], [-a[0], -a[1], 0.0]);
        quad(rock, [w(u0, v0, za - d), w(ub, v0, za - d), w(ub, v1, zb - d), w(u0, v1, zb - d)], [0.0, 0.0, -1.0]);
        quad(rock, [w(u0, v0, za - d), w(ub, v0, za - d), w(ub, v0, za), w(u0, v0, za)], [-b[0], -b[1], 0.0]);
        quad(rock, [w(u0, v1, zb - d), w(ub, v1, zb - d), w(ub, v1, zb), w(u0, v1, zb)], [b[0], b[1], 0.0]);
    }
}

/// Half the width of the water over a mouth closed by it, and how many streams across it less one.
fn curtain_span(e: &Entrance) -> (f32, usize) {
    let hw = e.width / 2.0 + 1.0;
    (hw, (2.0 * hw / 0.5).ceil() as usize)
}

/// Foam at the foot of the water over each mouth closed by it: (point, bearing), one every 1.5 m across.
pub fn spray() -> Vec<([f32; 3], f32)> {
    let Some(hm) = heightmap::current() else { return Vec::new() };
    let mut out = Vec::new();
    for e in hm.entrances.iter().filter(|e| e.closure == Closure::Water && !falls::covers(e)) {
        let (hw, _) = curtain_span(e);
        let u = (if e.kind.square() { FACE } else { LIP }) - 0.9;
        let n = (2.0 * hw / 1.5).ceil() as usize;
        for j in 0..=n {
            let (x, y) = e.at(u, -hw + 2.0 * hw * j as f32 / n as f32);
            // (at the foot of the rock beside the mouth, where the water runs down it)
            let mut p = [[x, y, e.floor]];
            off_rock(e, &|x, y| hm.at(x, y), &mut p);
            out.push((p[0], e.dir + std::f32::consts::PI));
        }
    }
    out
}

/// A square opening's jambs: from its face to the back, upright, the floor to its height.
fn across_jamb(e: &Entrance, out: &mut Vec<[[f32; 3]; 3]>, hw: f32, h: f32) {
    for s in [-1.0f32, 1.0] {
        along(e, out, s * hw, [FACE, e.depth], &|_| [-0.1, h], -s);
    }
}

/// The doortypes.2da row of the door.
pub const DOOR_TYPE: u32 = 57;
/// The door's blueprint: the stock one that has that row.
pub const DOOR_BLUEPRINT: &str = "nw_door_ttr_12";

impl Entrance {
    /// Unit vectors into the slope and across the mouth (to the left, looking in).
    pub fn axes(&self) -> ([f32; 2], [f32; 2]) {
        let (s, c) = self.dir.sin_cos();
        ([c, s], [-s, c])
    }

    /// Area point of (u, v).
    pub fn at(&self, u: f32, v: f32) -> (f32, f32) {
        let (a, b) = self.axes();
        (self.x + a[0] * u + b[0] * v, self.y + a[1] * u + b[1] * v)
    }

    /// (u, v) of an area point.
    pub fn local(&self, x: f32, y: f32) -> (f32, f32) {
        let (a, b) = self.axes();
        let (dx, dy) = (x - self.x, y - self.y);
        (dx * a[0] + dy * a[1], dx * b[0] + dy * b[1])
    }

    /// The tile the mouth is in (its hood and backdrop go in that tile's model).
    pub fn tile(&self) -> (usize, usize) {
        (((self.x / TILE).max(0.0) as usize).min(tiles_x() - 1), ((self.y / TILE).max(0.0) as usize).min(tiles_y() - 1))
    }

    /// Where its door stands and its bearing (the door's width across the notch, facing out of the cave), or where the toolset
    /// put it: an invisible door 0.15 m in front of the back wall, a visible one in the opening, 0.45 m inside its face (or a
    /// cave's lip). The game lands a creature coming through it 2 m in front of it: in the room, or before a visible door.
    pub fn door(&self) -> ([f32; 3], f32) {
        if let Some(d) = self.door {
            return d;
        }
        let u = if self.closure.door().is_some() { if self.kind.square() { FACE + 0.45 } else { 0.5 } } else { self.depth - 0.15 };
        let (x, y) = self.at(u, 0.0);
        ([x, y, self.floor], self.dir - std::f32::consts::FRAC_PI_2)
    }

    /// Where a creature coming through its door lands, in area metres: 2 m in front of it (the game's jump to a door, which its
    /// default transition script makes; seen in a game run). Facing into the cave, the door landed it 2 m behind the back
    /// wall, on the hill over the cave.
    pub fn arrival(&self) -> (f32, f32) {
        let ([x, y, _], _) = self.door();
        let (a, _) = self.axes();
        (x - 2.0 * a[0], y - 2.0 * a[1])
    }

    /// The options of the entrance in area-file object `j` (kind, height, closure, approach, rise, dressing), each its kind's
    /// default where `j` has none: an entrance saved before kinds is the cave it was. The rest of the entrance is left empty.
    pub fn options(j: &serde_json::Value) -> Entrance {
        let kind = j["kind"].as_str().and_then(Kind::parse).unwrap_or_default();
        let num = |k: &str| j[k].as_f64().map(|v| v as f32).filter(|v| v.is_finite());
        Entrance {
            id: 0,
            x: 0.0,
            y: 0.0,
            dir: 0.0,
            width: 0.0,
            depth: 0.0,
            floor: 0.0,
            rock: None,
            link: None,
            door: None,
            no_door: false,
            kind,
            height: num("height").filter(|h| *h > 0.3).unwrap_or(kind.height()),
            closure: j["closure"].as_str().and_then(Closure::parse).unwrap_or(kind.closure()),
            approach: j["approach"].as_str().and_then(Approach::parse).unwrap_or(kind.approach()),
            rise: num("rise").map_or(0.0, f32::abs).min(20.0),
            dressing: match j["dressing"].as_array() {
                Some(list) => list.iter().filter_map(|d| d.as_str().and_then(Dress::parse)).collect(),
                None => kind.dressing(),
            },
            // (a part's texture: a texture's name as the game's are; anything else is left to the kind's)
            textures: j["textures"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(p, _)| PARTS.iter().any(|(q, _)| q == p))
                .filter_map(|(p, t)| {
                    t.as_str()
                        .filter(|n| (1..=16).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
                        .map(|t| (p.clone(), t.to_ascii_lowercase()))
                })
                .collect(),
            surface: j["surface"].as_u64().filter(|s| *s <= heightmap::MAX_SURFACE).map(|s| s as u32),
            was: Default::default(),
        }
    }
}

/// A stock model placed by an entrance (u, v over its floor at z, facing `turn` radians from looking out of it, scaled `scale`),
/// solid or not.
struct Piece {
    model: &'static str,
    u: f32,
    v: f32,
    z: f32,
    turn: f32,
    scale: f32,
    solid: bool,
}

/// The stock models standing round entrance `e`, as baked objects in area metres: its closure's rubble or vines and its dressing.
/// Added after the area's own objects (objects.rs), as bridges are. js/entrance.js `dressing` gives the same.
pub fn dressing(e: &Entrance) -> Vec<Object> {
    // Each piece on the ground where it stands, the ground beside a ramp or steps being lower than the floor.
    let floor = at_floor(e);
    let rel: Vec<(f32, f32, f32)> = pieces(e).iter().map(|q| (q.u, q.v, q.z)).collect();
    floor
        .into_iter()
        .zip(rel)
        .map(|(mut o, (_, _, dz))| {
            if let Some(g) = heightmap::sample(o.x, o.y) {
                o.z = g + dz;
            }
            o
        })
        .collect()
}

/// [`dressing`] at the heights its kind gives over the floor, whatever the ground there (the editor's `dressing`, the same).
fn at_floor(e: &Entrance) -> Vec<Object> {
    pieces(e)
        .into_iter()
        .map(|q| {
            let (x, y) = e.at(q.u, q.v);
            let ground = match e.approach {
                // (before a raised floor the ground is the rise lower; the stair's top is the rise higher)
                Approach::Steps if q.u < APRON => -e.rise,
                Approach::Down | Approach::Spiral if q.u < APRON => e.rise,
                _ => 0.0,
            };
            Object {
                model: q.model.to_string(),
                x,
                y,
                z: e.floor + q.z + if q.z == 0.0 { ground } else { 0.0 },
                bearing: e.dir + std::f32::consts::PI + q.turn,
                tilt: [0.0; 2],
                age: None,
                scale: q.scale,
                solid: q.solid,
                baked: true,
                appearance: None,
                id: None,
                top: None,
            }
        })
        .collect()
}

/// The pieces dressing entrance `e`: its closure's (rubble) and its dressing's, in its frame.
fn pieces(e: &Entrance) -> Vec<Piece> {
    let hw = e.width / 2.0;
    let mut out: Vec<Piece> = Vec::new();
    let p = |model, u, v, z, turn, scale, solid| Piece { model, u, v, z, turn, scale, solid };
    let mouth = if e.kind.square() { FACE } else { LIP };
    if e.closure == Closure::Rubble {
        // Boulders either side of the mouth and low heaps across it, a gap in the middle to climb through.
        let s = (e.width / 4.0).clamp(0.5, 2.0);
        out.push(p("plc_c05", 0.3, hw * 0.7, -0.3, 0.3, s * 0.8, true));
        out.push(p("plc_c05", 0.1, -hw * 0.72, -0.3, 2.1, s * 0.7, true));
        out.push(p("plc_l02", 0.8, hw * 0.2, -0.05, 1.2, s * 1.2, false));
        out.push(p("plc_l02", -0.2, -hw * 0.35, -0.05, 4.0, s, false));
        out.push(p("plc_rock01", -0.6, hw * 0.45, 0.0, 0.7, 1.0, false));
        out.push(p("plc_rock03", -0.4, -hw * 0.15, 0.0, 2.5, 1.0, false));
    }
    for d in &e.dressing {
        match d {
            Dress::Statues => {
                for (s, m) in [(1.0, "plc_l09"), (-1.0, "plc_l10")] {
                    out.push(p(m, APRON + 0.25, s * (hw + 1.8), 0.0, 0.0, 1.0, true));
                }
            }
            Dress::Runes => {
                for (s, m) in [(1.0, "plc_x0_rs1"), (-1.0, "plc_x0_rs2")] {
                    out.push(p(m, mouth - 1.2, s * (hw + 1.0), 0.0, 0.0, 1.0, true));
                }
            }
            Dress::Stones => {
                for s in [1.0, -1.0] {
                    out.push(p("plc_c05", mouth - 2.5, s * (hw + 1.4), -0.2, s * 0.4, 0.9, true));
                }
            }
            Dress::Skulls => {
                out.push(p("plc_k05", mouth + 0.6, hw - 0.5, 0.0, 0.5, 1.0, false));
            }
            Dress::Cobwebs => {
                for s in [-1.0f32, 1.0] {
                    let v = s * (hw - 0.4);
                    out.push(p("px2_g02", mouth + 0.4, v, under(e, mouth + 0.4, v) - 0.9, 0.0, 1.0, false));
                }
            }
            Dress::Moss => {
                for (u, s) in [(1.0, 1.0), (2.2, -1.0), (0.2, -1.0)] {
                    out.push(p("plc_x0_mss", u, s * (hw - 0.3), 0.0, u, 1.0, false));
                }
            }
            Dress::Spoil => {
                out.push(p("plc_rock03", APRON - 1.5, hw + 1.6, -0.1, 0.7, 1.8, true));
                out.push(p("plc_rock01", APRON - 0.6, hw + 1.2, 0.0, 0.2, 1.3, false));
                out.push(p("plc_rock03", APRON - 0.9, -(hw + 1.3), 0.0, 1.3, 1.0, false));
            }
            Dress::Rope => {
                // (down the pit's wall beside the mouth, where it is deepest: the 6 m rope from the floor to the rim, 0.3 m in from it)
                let mut v = 2.0 * sink_radius(e);
                while v > 0.0 && pit_rim(e, APRON, v) < 0.3 {
                    v -= 0.05;
                }
                let rise = if e.rise > 0.0 { e.rise } else { 4.0 };
                out.push(p("px2_d03", APRON, v, 0.0, 0.0, (rise / 6.0).max(0.3), false));
            }
            Dress::Pillars | Dress::Rails => {}
        }
    }
    out
}

/// Whether (u) is under a stair's roof behind its door, which is solid: its room is out of sight.
fn roofed(e: &Entrance, u: f32) -> bool {
    e.approach == Approach::Down && u > FACE + 0.4 && matches!(e.closure, Closure::Wood | Closure::Iron | Closure::Stone | Closure::Double)
}

/// How much darker the shadow map is at (x, y) inside an entrance: the mouth already in shade, the back darker still. 1 outside.
pub fn darkness(x: f32, y: f32, z: Option<f32>) -> f32 {
    let Some(hm) = heightmap::current() else { return 1.0 };
    let z = z.or_else(|| heightmap::sample(x, y));
    let mut f = 1.0f32;
    for e in &hm.entrances {
        let (u, v) = e.local(x, y);
        if e.approach == Approach::Spiral && u < 0.0 {
            f = f.min(sink_darkness(e, u, v, z));
        }
        if u < -1.0 || u > e.depth + 1.5 || v.abs() > e.width / 2.0 + 1.5 {
            continue;
        }
        // (what stands over the roof, the hood's top and the ground of a mound or hill over it, is out in the light; and a stair's
        // roof behind its shut door, whose room under it is not seen: the map is read from above, so the roof took its dark)
        if z.is_some_and(|z| z > e.floor + under(e, u.max(0.0), v.clamp(-e.width / 2.0, e.width / 2.0)) + 0.35) || roofed(e, u) {
            continue;
        }
        let smooth = |a: f32, b: f32, t: f32| {
            let s = ((t - a) / (b - a)).clamp(0.0, 1.0);
            s * s * (3.0 - 2.0 * s)
        };
        // (falling off with depth to near the dark back's black, not a lit room ending at a black wall)
        let inside = 1.0 - 0.45 * smooth(-0.8, 0.4, u) - 0.45 * (u / e.depth).clamp(0.0, 1.0).powf(0.8);
        f = f.min(inside);
    }
    f
}

/// The local variable the engine puts on each entrance door it makes (an int: the entrance's id), so a later export can tell its
/// own doors from one a builder placed by hand with a tag like it, and take out the door of an entrance the area no longer has.
pub const DOOR_MARK: &str = "ls_entrance";

/// The entrance id a door carries in its [`DOOR_MARK`], if the engine made it.
pub fn door_mark(door: &mg_gff::Struct) -> Option<i64> {
    door.list("VarTable")?.iter().find(|v| v.string("Name") == Some(DOOR_MARK.as_bytes())).and_then(|v| v.integer("Value"))
}

/// The variable on a wall's gate's door that says so, as [`DOOR_MARK`] does an entrance's: an int, [`gate_number`].
pub const GATE_MARK: &str = "ls_gate";

/// Gate `gate` of wall `wall` as its door's [`GATE_MARK`] has it.
pub fn gate_number(wall: u32, gate: u32) -> i64 {
    i64::from(wall) * 1000 + i64::from(gate)
}

/// What an engine's door is of: its mark ([`DOOR_MARK`] or [`GATE_MARK`]) and the number there. None for a builder's own door.
pub fn engine_door(door: &mg_gff::Struct) -> Option<(&'static str, i64)> {
    let marks = door.list("VarTable")?;
    [DOOR_MARK, GATE_MARK].into_iter().find_map(|mark| {
        let var = marks.iter().find(|v| v.string("Name") == Some(mark.as_bytes()))?;
        Some((mark, var.integer("Value")?))
    })
}

/// The tag [`engine_door`]'s answer has in an area whose tags start with `prefix`: `<area>_ent<id>`, or a gate's `<area>_w<wall>g<gate>`.
pub fn engine_door_tag(prefix: &str, (mark, id): (&str, i64)) -> String {
    if mark == GATE_MARK { format!("{prefix}_w{}g{}", id / 1000, id % 1000) } else { format!("{prefix}_ent{id}") }
}

/// Blueprint `resref`'s door at `position`, turned `rotation`, with the look (doortypes.2da row, or 0 and genericdoors.2da's row).
fn placed_door(
    game: &mg_rules::GameData,
    resref: &str,
    position: [f32; 3],
    rotation: f32,
    (row, generic): (u32, u32),
) -> anyhow::Result<mg_gff::Struct> {
    use anyhow::Context;
    let key = mg_resman::ResKey { resref: mg_core::ResRef::from_str(resref)?, restype: mg_core::ResType::UTD };
    let blueprint = mg_gff::Gff::read(&game.resman.get(&key).with_context(|| format!("no {resref}.utd"))?)?;
    let placing = mg_module::instances::Placing { game, item: &|_| None };
    let at = mg_module::instances::Placement { position, rotation };
    let mut door = mg_module::instances::instance(&placing, mg_core::ResType::UTD, &blueprint.root, at, &[]).context("placing the door")?;
    // (Each in the field's own type.)
    for (field, v) in [("Appearance", row), ("GenericType_New", generic), ("GenericType", generic)] {
        let value = match door.get(field) {
            Some(mg_gff::Value::Byte(_)) => mg_gff::Value::Byte(v as u8),
            Some(mg_gff::Value::Int(_)) => mg_gff::Value::Int(v as i32),
            None if field == "GenericType" => continue,
            _ => mg_gff::Value::Dword(v),
        };
        door.set(field, value);
    }
    Ok(door)
}

/// The blueprint of the walls' gates' doors: the one doortypes.2da gives them.
const GATE_BLUEPRINT: &str = "nw_door_ttr_07";

/// The doors of the walls' gates, each tagged and marked by its wall's id and its own.
pub fn gates(game: &mg_rules::GameData) -> anyhow::Result<Vec<mg_gff::Struct>> {
    let Some(hm) = heightmap::current().filter(|h| !h.walls.is_empty()) else { return Ok(Vec::new()) };
    let ground = |x: f32, y: f32| (!hm.in_chasm(x, y)).then(|| hm.at(x, y));
    let (w, h) = (tiles_x() as f32 * TILE, tiles_y() as f32 * TILE);
    let mut out = Vec::new();
    for d in crate::wall::doors(&hm.walls, &ground) {
        // (Past the area's edge, on a canvas's piece: the neighbour has it.)
        if !(0.0..w).contains(&d.position[0]) || !(0.0..h).contains(&d.position[1]) {
            continue;
        }
        anyhow::ensure!(
            d.model != crate::wall::stockade::MODEL || crate::wall::stockade::row(game).is_some(),
            "wall {} has a stockade gate, and {}",
            d.wall,
            crate::wall::stockade::missing_row()
        );
        let mut door = placed_door(game, GATE_BLUEPRINT, d.position, d.bearing, (d.look, 0))?;
        if let Some((size, lean)) = d.lies() {
            door.set("VisTransformList", crate::objects::visual_transform(size, [0.0, 0.0, lean]));
        }
        let number = gate_number(d.wall, d.gate);
        door.set("Tag", mg_gff::Value::String(engine_door_tag(&crate::generator::tag_prefix(), (GATE_MARK, number)).into_bytes()));
        crate::things::add_var(&mut door, GATE_MARK, &serde_json::json!({ "type": "int", "value": number }));
        out.push(door);
    }
    Ok(out)
}

/// The tag of the door of the entrance whose id is `id` (`<area>_ent<id>`): how a re-export finds the doors it placed, and
/// what transitions and scripts name them by. From the entrance's id, not its place in the list, so taking one entrance out
/// leaves the others' tags as they were.
pub fn door_tag(id: u32) -> String {
    format!("{}_ent{id}", crate::generator::tag_prefix())
}

/// The doors of the entrances, made from DOOR_BLUEPRINT as the toolset
/// places doors, as the RuralCave transition, each tagged by door_tag.
pub fn doors(game: &mg_rules::GameData) -> anyhow::Result<Vec<mg_gff::Struct>> {
    let Some(hm) = heightmap::current().filter(|h| !h.entrances.is_empty()) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for e in hm.entrances.iter().filter(|e| !e.no_door) {
        let (position, rotation) = e.door();
        let look = e.closure.door().unwrap_or((DOOR_TYPE, 0));
        let mut door = placed_door(game, DOOR_BLUEPRINT, position, rotation, look)?;
        door.set("Tag", mg_gff::Value::String(door_tag(e.id).into_bytes()));
        crate::things::add_var(&mut door, DOOR_MARK, &serde_json::json!({ "type": "int", "value": e.id }));
        // Linked to another entrance's door (1: a door).
        if let Some(link) = &e.link {
            door.set("LinkedTo", mg_gff::Value::String(link.clone().into_bytes()));
            door.set("LinkedToFlags", mg_gff::Value::Byte(1));
        }
        out.push(door);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_door_is_tagged_by_its_entrances_id_not_its_place() {
        // Entrances 1 and 3 (2 taken out): the second in the list is still <area>_ent3.
        let list = serde_json::json!([
            { "id": 1, "x": 10, "y": 0, "dir": 0, "width": 4, "depth": 4, "floor": 0 },
            { "id": 3, "x": 20, "y": 0, "dir": 0, "width": 4, "depth": 4, "floor": 0 },
        ]);
        let tags: Vec<String> = heightmap::entrances_of(&list).unwrap().iter().map(|e| door_tag(e.id)).collect();
        assert!(tags[0].ends_with("_ent1") && tags[1].ends_with("_ent3"), "{tags:?}");
    }

    #[test]
    fn frame_round_trips_and_the_door_faces_across() {
        let e = Entrance {
            id: 1,
            x: 20.0,
            y: 30.0,
            dir: 0.7,
            width: 4.0,
            depth: 4.0,
            floor: 5.0,
            rock: None,
            link: None,
            door: None,
            no_door: false,
            ..Entrance::options(&serde_json::json!({}))
        };
        let (x, y) = e.at(2.0, -1.0);
        let (u, v) = e.local(x, y);
        assert!((u - 2.0).abs() < 1e-5 && (v + 1.0).abs() < 1e-5);
        let ([dx, dy, dz], bearing) = e.door();
        let (u, v) = e.local(dx, dy);
        assert!((u - 3.85).abs() < 1e-4 && v.abs() < 1e-4 && dz == 5.0);
        assert!((bearing - 0.7 + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }

    /// The cave of nwn-module#1843: its floor at 14.9, 8 m wide, facing east at (20, 20), samples 0.625 m apart.
    fn pool_cave() -> Entrance {
        read(serde_json::json!({ "x": 20, "y": 20, "dir": 0, "width": 8, "depth": 4, "floor": 14.9 }))
    }

    #[test]
    fn a_floor_over_dug_ground_comes_down_to_it() {
        // The ground before the mouth dug into a pool since, 1 in 1 from 1 m inside it to 4.8 m under the floor.
        let e = pool_cave();
        let ground = |x: f32, _y: f32| 14.9 - (21.0 - x).clamp(0.0, 4.8);
        let walk = |x: f32, y: f32| floor_over(&e, 0.625, &ground, x, y);
        assert_eq!(walk(21.25, 20.0), Some((14.9, true)), "inside, the floor as it was");
        let mut last = 14.9;
        for k in (30..34).rev() {
            let x = k as f32 * 0.625;
            let (z, _) = walk(x, 20.0).unwrap();
            assert!(z - ground(x, 20.0) <= FLOOR_GAP + 1e-3 && z >= ground(x, 20.0) - 1e-3, "at x {x}: {z} over {}", ground(x, 20.0));
            // (no step: nowhere steeper than a creature walks)
            assert!(last - z < 0.625 * 1.19 && last >= z, "at x {x}: {last} to {z}");
            last = z;
        }
        // Dug sheer to 4.8 m under it, the apron and all: the ground's height.
        let sheer = |x: f32, _y: f32| if x < 20.5 { 10.1 } else { 14.9 };
        let (z, floor) = floor_over(&e, 0.625, &sheer, 18.75, 20.0).unwrap();
        assert!((z - 10.1).abs() < 1e-3 && !floor, "{z}");
    }

    #[test]
    fn a_floor_as_it_was_carved_is_kept_to_its_edges() {
        // The mouth's rock 4.5 m high beside it, and ground 5 m lower a sample past the apron and its sides (a ledge over water).
        let e = pool_cave();
        let sample = |i: f32, j: f32| {
            let (u, v) = e.local(i * 0.625, j * 0.625);
            if v.abs() <= 4.0 && (APRON..=4.0).contains(&u) {
                14.9
            } else if u > LIP {
                19.4
            } else {
                9.9
            }
        };
        let ground = |x: f32, y: f32| {
            let (i, j) = ((x / 0.625).floor(), (y / 0.625).floor());
            let (tx, ty) = (x / 0.625 - i, y / 0.625 - j);
            (1.0 - ty) * ((1.0 - tx) * sample(i, j) + tx * sample(i + 1.0, j))
                + ty * ((1.0 - tx) * sample(i, j + 1.0) + tx * sample(i + 1.0, j + 1.0))
        };
        for k in 0..=55 {
            for l in 0..=80 {
                let (x, y) = (18.5 + k as f32 * 0.1, 16.0 + l as f32 * 0.1);
                if let Some(f) = floor_over(&e, 0.625, &ground, x, y) {
                    assert_eq!(f, (14.9, true), "at ({x}, {y}), the ground at {}", ground(x, y));
                }
            }
        }
        assert_eq!(off_ground(&e, 0.625, &ground), None);
    }

    #[test]
    fn a_sinkholes_way_down_is_kept_on_a_gentle_hillside_and_not_over_a_steep_one() {
        let e =
            read(serde_json::json!({ "x": 20, "y": 20, "dir": 0, "width": 2.5, "depth": 1.5, "floor": 0, "kind": "sinkhole", "rise": 3 }));
        // The ground falling away from the pit's middle, the pit cut into it.
        let head = |fall: f32| {
            let ground = |x: f32, y: f32| {
                let hill = 3.0 + fall * (x - 20.0 + sink_radius(&e));
                floor_of(&e, x, y).map_or(hill, |f| f.min(hill))
            };
            assert_eq!(off_ground(&e, 0.625, &ground), None);
            floor_over(&e, 0.625, &ground, 15.625, 20.0).unwrap()
        };
        let carved = floor_of(&e, 15.625, 20.0).unwrap();
        assert_eq!(head(0.1), (carved, true));
        assert!(!head(0.6).1 && head(0.6).0 < carved - 1.0, "{:?} under {carved}", head(0.6));
    }

    #[test]
    fn a_floor_off_its_ground_is_found_where_it_is_furthest() {
        let e = pool_cave();
        let off = |ground: &dyn Fn(f32, f32) -> f32| off_ground(&e, 0.625, ground);
        assert_eq!(off(&|_, _| 14.9), None);
        assert_eq!(off(&|x, _| if x > 19.0 { 14.7 } else { 14.9 }), None, "a hollow the walkmesh may miss anyway");
        let (at, gap) = off(&|x, y| if (x, y) == (18.75, 21.25) { 10.1 } else { 14.0 }).unwrap();
        assert!(at == [18.75, 21.25] && (gap - 4.8).abs() < 1e-3, "{at:?} {gap}");
        // Ground heaped before the mouth; over the floor inside it, it is the carve's rock.
        assert!((off(&|x, _| if x < 19.0 { 16.9 } else { 14.9 }).unwrap().1 + 2.0).abs() < 1e-3);
        assert_eq!(off(&|x, _| if x > 19.5 { 19.4 } else { 14.9 }), None);
    }

    #[test]
    fn the_roof_follows_the_hill_and_the_editor_agrees() {
        // A hill rising 1 m a metre east of x = 20; a cave facing into it.
        let e = Entrance {
            id: 1,
            x: 20.0,
            y: 30.0,
            dir: 0.0,
            width: 4.0,
            depth: 4.0,
            floor: 0.0,
            rock: None,
            link: None,
            door: None,
            no_door: false,
            ..Entrance::options(&serde_json::json!({}))
        };
        let h = |x: f32, _y: f32| (x - 20.0).max(0.0);
        let (under_mid, top_mid, top_back) = (under(&e, 2.0, 0.0), top(&e, 2.0, 0.0, &h), top(&e, 3.9, 0.0, &h));
        assert!(top_mid > under_mid + 0.69 && top_back > top_mid);
        // js/entrance.js gives the same: keep them in step.
        assert_eq!(format!("{:.4} {:.4} {:.4} {:.4}", lip(&e, 0.5), under_mid, top_mid, top_back), "-0.4495 2.8969 3.5969 4.4853");
    }

    #[test]
    fn the_roofs_top_runs_on_to_a_steep_hill_and_ends_under_it() {
        // A cave at the foot of a hill rising 2 m a metre east of x = 20, the carve's rock 4.5 m high round its mouth: the roof read
        // the hill 1.2 m behind and beside its rock and stood that high at the rock's edge, 2.4 m over the hill, with the carve's
        // cut open behind it. (js/entrance.js's test the same.)
        let e = Entrance { x: 20.0, y: 30.0, width: 4.0, depth: 4.0, floor: 0.0, ..Entrance::options(&serde_json::json!({})) };
        let h = |x: f32, _y: f32| (2.0 * (x - 20.0)).max(4.5);
        let (back, out) = (e.depth, e.depth + READ_OUT);
        for v in [0.0, 1.5, 2.3] {
            assert!((top(&e, out, v, &h) - (h(20.0 + out, 0.0) - SINK)).abs() < 1e-3, "past the rock at v {v}: under the hill");
            assert!(top(&e, back, v, &h) - h(20.0 + back, 0.0) < 0.6, "at the rock's back at v {v}: about the hill's height");
        }
        for u in [1.0, 2.0, 3.0, 4.0] {
            assert!(top(&e, u, 2.3 + READ_OUT, &h) <= h(20.0 + u, 0.0) - SINK + 1e-3, "beside the rock at u {u}: under the hill");
        }
        // (the top's mesh goes out there, the rock's does not)
        let sc = scenery(&e, &h);
        let far = |t: &[[[f32; 3]; 3]]| t.iter().flatten().map(|p| p[0]).fold(f32::MIN, f32::max);
        assert!((far(&sc.top) - (20.0 + out)).abs() < 1e-3 && far(&sc.rock) <= 20.0 + back + 1e-3);
    }

    #[test]
    fn the_roofs_top_past_its_rock_stands_over_no_ground_it_does_not_cover() {
        // A 4 m high cave, the carve's rock 5.6 m round it, the hill 6.7 m high behind it and on its left but ending 1.2 m short of
        // its right back corner: the top's blend from the hill behind ran on over the low ground there, 0.9 m over it. (js/entrance.js's
        // test the same.)
        let e = Entrance { x: 20.0, y: 30.0, width: 5.0, depth: 3.5, height: 4.0, floor: 0.0, ..Entrance::options(&serde_json::json!({})) };
        let h = |x: f32, y: f32| if (x >= 24.5 && y >= 26.5) || y > 33.0 { 6.7 } else { 5.3 };
        for u in [3.0, 3.5, 4.0, 4.5] {
            for v in [-3.1, -3.4, -3.7] {
                let (x, y) = e.at(u, v);
                assert!(top(&e, u, v, &h) <= h(x, y) - SINK + 1e-3, "beside the rock at u {u} v {v}: under the ground");
            }
        }
        // (over a cut behind its back, the hill it ends on higher, it still covers the cut, as it would the hill)
        let cut = |x: f32, y: f32| if (23.5..24.3).contains(&x) && (y - 30.0).abs() < 3.0 { 1.0 } else { h(x, y) };
        assert!((top(&e, 4.0, 0.0, &cut) - top(&e, 4.0, 0.0, &h)).abs() < 1e-3 && top(&e, 4.0, 0.0, &cut) > 5.5);
        let pins = [(3.0, -3.1), (4.0, -3.4), (4.5, 0.0), (2.0, 3.5), (1.0, 0.0)].map(|(u, v)| format!("{:.4}", top(&e, u, v, &h)));
        assert_eq!(pins.join(" "), "5.2200 5.2200 6.6103 5.3133 6.5200");
    }

    #[test]
    fn a_stairs_roof_behind_its_shut_door_is_out_of_its_rooms_dark() {
        // (js/entrance.js's darkness the same)
        let e = read(serde_json::json!({ "x": 10, "y": 10, "dir": 0, "width": 1.6, "depth": 1.5, "floor": 0, "kind": "stairwell" }));
        assert!(roofed(&e, 1.0) && !roofed(&e, -0.2));
        let bars = read(
            serde_json::json!({ "x": 10, "y": 10, "dir": 0, "width": 1.6, "depth": 1.5, "floor": 0, "kind": "stairwell", "closure": "bars" }),
        );
        assert!(!roofed(&bars, 1.0));
    }

    /// Entrance `j` (area-file JSON) as the engine reads it.
    fn read(j: serde_json::Value) -> Entrance {
        heightmap::entrances_of(&serde_json::json!([j])).unwrap().remove(0)
    }

    #[test]
    fn an_entrance_from_before_kinds_is_the_cave_it_was() {
        let e = read(serde_json::json!({ "x": 10, "y": 10, "dir": 0, "width": 4, "depth": 4, "floor": 0 }));
        assert_eq!((e.kind, e.closure, e.approach), (Kind::Cave, Closure::Open, Approach::Level));
        assert!(e.height == 2.9 && e.dressing.is_empty() && e.textures.is_empty() && e.floor_surface().is_none());
        // (its invisible door at the back, as before)
        let ([x, _, _], _) = e.door();
        assert!((x - 13.85).abs() < 1e-4);
    }

    #[test]
    fn a_gates_door_is_the_great_double_door_in_its_opening_and_its_floor_is_stone() {
        let e = read(serde_json::json!({ "x": 10, "y": 10, "dir": 0, "width": 4.4, "depth": 4, "floor": 0, "kind": "gate", "rise": 1.5 }));
        assert_eq!(e.closure.door(), Some((DOUBLE_DOOR, 0)));
        let ([x, _, _], _) = e.door();
        assert!((x - (10.0 + FACE + 0.45)).abs() < 1e-4);
        assert_eq!(e.floor_surface(), Some(4));
        // On its floor, its steps, not beside them.
        assert!(e.on_floor(-2.5, 0.0) && !e.on_floor(-2.5, 4.0));
        // A part's own texture is used; a name the game can't have is left to the kind's.
        let t = read(serde_json::json!({ "x": 10, "y": 10, "dir": 0, "width": 4, "depth": 4, "floor": 0, "kind": "gate",
            "textures": { "pillars": "tcm02_flrslabs01", "steps": "not a name!", "nopart": "x" } }));
        assert_eq!(t.texture("pillars").as_deref(), Some("tcm02_flrslabs01"));
        assert_eq!(t.texture("steps").as_deref(), Some("tni02_stone01"));
        assert_eq!(t.texture("face").as_deref(), Some("trm02_wall01"));
    }

    /// Its parts and their triangles, the rock's, the sum of every corner of them (to 10 m) and its dressing, as
    /// js/entrance.js's test prints them.
    fn signature(j: serde_json::Value) -> String {
        let e = read(j);
        let h = |x: f32, _y: f32| (x - 20.0).max(0.0);
        let sc = scenery(&e, &h);
        let parts: Vec<String> = sc.parts.iter().map(|(p, t)| format!("{p}:{}", t.len())).collect();
        let sum: f64 = sc.parts.iter().flat_map(|(_, t)| t.iter()).chain(sc.rock.iter()).flatten().flatten().map(|v| f64::from(*v)).sum();
        let d: Vec<String> = at_floor(&e).iter().map(|o| format!("{}@{:.2},{:.2},{:.2}", o.model, o.x, o.y, o.z)).collect();
        format!("{} rock:{} sum:{} | {}", parts.join(","), sc.rock.len(), (sum / 10.0).round() as i64 * 10, d.join(" "))
    }

    #[test]
    fn the_kinds_shapes_and_dressing_are_the_editors() {
        let base = |more: serde_json::Value| {
            let mut j = serde_json::json!({ "id": 1, "x": 20, "y": 30, "dir": 0, "width": 4, "depth": 4, "floor": 0 });
            j.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            j
        };
        // js/entrance.js gives the same (tests/entrance.test.js): keep them in step.
        assert_eq!(
            signature(base(serde_json::json!({ "kind": "gate", "width": 4.4, "rise": 1.5 }))),
            "face:228,lintel:20,pillars:60,steps:50 rock:314 sum:107230 | plc_l09@18.75,34.00,0.00 plc_l10@18.75,26.00,0.00"
        );
        assert_eq!(
            signature(base(serde_json::json!({ "kind": "adit", "width": 3 }))),
            "timbers:60,rails:130 rock:270 sum:73180 | plc_rock03@17.00,33.10,-0.10 plc_rock01@17.90,32.70,0.00 plc_rock03@17.60,27.20,0.00"
        );
        assert_eq!(
            signature(base(serde_json::json!({ "kind": "stairwell", "width": 2.4, "depth": 2.5, "rise": 3 }))),
            "steps:100,walls:156 rock:160 sum:63180 | "
        );
        // (a stair as a new one is, its stock door taller than its roof: a stone head over it)
        assert_eq!(
            signature(base(serde_json::json!({ "kind": "stairwell", "width": 1.6, "depth": 1.5, "rise": 2.4 }))),
            "steps:80,walls:150 rock:116 sum:52370 | "
        );
        assert_eq!(signature(base(serde_json::json!({ "kind": "choked", "closure": "vines" }))), "vines:76 rock:282 sum:57140 | ");
        // (a waterfall's rock lip, a sinkhole's rope inside its rim)
        assert_eq!(signature(base(serde_json::json!({ "kind": "waterfall" }))), " rock:402 sum:64390 | ");
        assert_eq!(
            signature(base(serde_json::json!({ "kind": "sinkhole", "width": 3, "depth": 1.5, "rise": 4, "dressing": ["rope"] }))),
            " rock:128 sum:19900 | px2_d03@18.50,31.45,0.00"
        );
    }

    #[test]
    fn a_caves_roof_in_a_cliff_stands_out_from_its_face_and_reads_the_ground_beside_it_as_the_editor_does() {
        // A cliff rising 5 m a metre from x = 19.5 to 8 m, a box cut into it round the notch down to the floor, the cliff as it was
        // kept in `was`. (js/entrance.js gives the same: keep them in step.)
        let o = |x: f32| ((x - 19.5) * 5.0).clamp(0.0, 8.0);
        let in_box = |x: f32, y: f32| (19.0..=25.2).contains(&x) && (y - 30.0).abs() <= 3.2;
        let h = |x: f32, y: f32| if in_box(x, y) { 0.0 } else { o(x) };
        let was = (0..80i64)
            .flat_map(|j| (0..80i64).map(move |i| (i, j)))
            .filter(|&(i, j)| in_box(i as f32 * SAMPLE, j as f32 * SAMPLE) && o(i as f32 * SAMPLE) > 0.0)
            .map(|(i, j)| ((i, j), o(i as f32 * SAMPLE)))
            .collect();
        let e = Entrance {
            was: std::sync::Arc::new(was),
            ..read(serde_json::json!({ "x": 20, "y": 30, "dir": 0, "width": 4, "depth": 4, "floor": 0 }))
        };
        // (-0 as 0, as JavaScript prints it)
        let f = |v: f32| format!("{:.4}", (v * 1e4).round() / 1e4 + 0.0);
        let pins = [(-0.5, 0.0), (1.0, 0.0), (3.0, 1.5), (4.5, 0.0), (2.0, 2.6), (2.0, 3.5), (0.0, 4.2), (-0.3, 2.5)];
        assert_eq!(pins.map(|(u, v)| f(top(&e, u, v, &h))).join(" "), "3.4451 7.5800 8.0800 8.0648 8.0800 8.0724 3.8012 1.8776");
        let pts = [(19.6, 30.0), (21.0, 31.5), (22.0, 27.5), (24.9, 30.0), (20.5, 33.6)];
        let read_at = pts.map(|(x, y)| {
            let (bx, by) = roof_ground(&e, x, y, roof_side(&e, x, y), &h);
            format!("{},{}", f(bx), f(by))
        });
        assert_eq!(read_at.join(" "), "20.2000,33.4000 21.0000,33.4000 22.0000,30.2000 24.9000,33.4000 20.5000,33.6000");
        let normals = pts.map(|(x, y)| roof_normal(&e, x, y, &h, &|_, _| [0.0, 0.0, 1.0]).map(f).join(","));
        assert_eq!(
            normals.join(" "),
            "-0.3212,-0.3191,0.8916 -0.9578,0.0000,0.2873 0.0000,0.0000,1.0000 0.0000,0.0000,1.0000 -0.1087,0.0007,0.9941"
        );
        let sc = scenery(&e, &h);
        let sum = |t: &[[[f32; 3]; 3]]| (t.iter().flatten().flatten().map(|v| f64::from(*v)).sum::<f64>() / 10.0).round() as i64 * 10;
        assert_eq!(
            format!("top:{} sum:{} rock:{} sum:{}", sc.top.len(), sum(&sc.top), sc.rock.len(), sum(&sc.rock)),
            "top:870 sum:156340 rock:458 sum:72950"
        );
        let hidden = hidden_cut(std::slice::from_ref(&e), [81, 81], &|i, j| h(i as f32 * SAMPLE, j as f32 * SAMPLE), &h);
        assert_eq!(hidden.len(), 99);
    }

    #[test]
    fn a_waterfalls_water_is_a_drawn_falls_sheet_with_its_sides_fading_out() {
        let e = read(serde_json::json!({ "id": 1, "x": 20, "y": 30, "dir": 0, "width": 4, "depth": 4, "floor": 0, "kind": "waterfall" }));
        let h = |x: f32, _y: f32| (x - 20.0).max(0.0);
        let c = curtain(&e, &h, [0.0; 3]);
        assert!(!c.main.corners.is_empty() && !c.fringe.corners.is_empty());
        for m in [&c.main, &c.fringe] {
            assert!(m.uvs.len() == m.corners.len() && m.uvs1.len() == m.corners.len() && m.normals.len() == m.corners.len());
        }
        // (the foam's distances: from before the brink, over the lip, to the landing at its foot)
        assert!(c.main.uvs1.iter().any(|t| t[0] < -19.0) && c.main.uvs1.iter().any(|t| t[1].abs() < 1e-4));
        // (its water falls in front of the rock lip it pours over)
        let lip = scenery(&e, &h).rock.iter().flatten().map(|p| p[0]).fold(f32::MAX, f32::min);
        let water = c.main.corners.iter().filter(|p| p[2] < 1.0).map(|p| p[0]).fold(f32::MAX, f32::min);
        assert!(water < lip, "the water at x {water}, the lip's front at {lip}");
    }

    #[test]
    fn a_waterfalls_water_runs_down_the_rock_beside_its_mouth_not_through_it() {
        // A cave cut at the foot of a cliff as the editor carves it: its floor and the apron level, and the rock raised beside the
        // mouth standing out 1.5 m past its lip, as high as the hood, its front sloping down (js/entrance.js `outcrop`).
        let e = read(serde_json::json!({ "id": 1, "x": 20, "y": 30, "dir": 0, "width": 4, "depth": 3.5, "floor": 0, "kind": "waterfall" }));
        let h = |x: f32, y: f32| {
            let (u, v) = e.local(x, y);
            if v.abs() <= 2.0 && (-1.5..=3.5).contains(&u) {
                return 0.0;
            }
            let rock = if v.abs() <= 3.4 && u >= -2.4 { (4.5 - 2.5 * (-0.75 - u).max(0.0)).max(0.0) } else { 0.0 };
            (4.0 * (x - 20.0)).clamp(0.0, 12.0).max(rock)
        };
        let c = curtain(&e, &h, [0.0; 3]);
        for p in c.main.corners.iter().chain(&c.fringe.corners).filter(|p| p[2] > 0.3) {
            let (u, v) = e.local(p[0], p[1]);
            assert!(p[2] > h(p[0], p[1]) + 0.05, "water at u {u:.2} v {v:.2} z {:.2} in the rock ({:.2})", p[2], h(p[0], p[1]));
        }
        // (and over the mouth itself it still falls where it did, in front of its lip)
        let mid = c.main.corners.iter().filter(|p| (p[1] - 30.0).abs() < 0.3 && p[2] > 0.3 && p[2] < 3.0);
        assert!(mid.clone().count() > 0 && mid.clone().all(|p| (p[0] - 20.0 - drop_u(&e)).abs() < 0.3));
        // Its foam stands clear of that rock too.
        let mut foam = [[20.0 + LIP - 0.9, 33.0, 0.0]];
        off_rock(&e, &h, &mut foam);
        assert!(h(foam[0][0], foam[0][1]) < 0.2, "foam on the rock at x {}", foam[0][0]);
    }

    #[test]
    fn a_waterfalls_water_has_no_rags_where_a_rock_stands_out_beside_it() {
        // A pillar 2.5 m proud of the lip, a metre wide, on one side of the mouth: the water swells round it, line by line.
        let e = read(serde_json::json!({ "id": 1, "x": 20, "y": 30, "dir": 0, "width": 4, "depth": 4, "floor": 0, "kind": "waterfall" }));
        let h = |x: f32, y: f32| {
            let (u, v) = e.local(x, y);
            if (1.6..=2.6).contains(&v) && u > -3.7 { 2.0 } else { (4.0 * u).clamp(0.0, 12.0) }
        };
        let c = curtain(&e, &h, [0.0; 3]);
        let foot: Vec<f32> = (0..=10)
            .filter_map(|j| {
                let y = 30.0 - 3.0 + 0.5 * j as f32 + 0.5;
                c.main
                    .corners
                    .iter()
                    .filter(|p| (p[1] - y).abs() < 0.01)
                    .map(|p| (p[2], p[0]))
                    .min_by(|p, q| p.0.total_cmp(&q.0))
                    .map(|p| p.1)
            })
            .collect();
        assert!(foot.len() > 8 && foot.iter().any(|&x| x < 17.0), "the water stands before the pillar: {foot:?}");
        assert!(foot.windows(2).all(|w| (w[1] - w[0]).abs() < 0.3), "its foot steps: {foot:?}");
    }
}
