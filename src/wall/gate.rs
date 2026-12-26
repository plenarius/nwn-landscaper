// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The ways through a wall: gates hung between posts, or a plain gap. A gate's leaf is one of the game's own doors, which the
//! rural tilesets hang in their fences, so it opens, locks and leads somewhere as any door does and players download nothing for it.
//! The kinds are those of ajh's Dry Stone walls.
//!
//! In a wall's entry: `"gates": [{ "id": 1, "kind": "field", "at": 0.4 }]`: `at` is how far along the wall its middle is (0 to 1),
//! `id` numbers it on its wall (1 to 999; its door's tag is `<area>_w<wall>g<id>`), and `flip` opens it to the other side. The wall
//! ends either side of it, on [`fit`]'s end stones.

use anyhow::{Context, Result, bail, ensure};

use super::fit::{Line, P2};
use super::{BLOCKS, Ground, Looks, Part, REPEAT, STONES, Style, Wall, across, fence, stockade};
use crate::models::Flat;

/// The most gates a wall may have.
const MAX_GATES: usize = 32;
/// The least wall (m) there may be beside a gate: its end stones and a course between them.
const WALL_LEAST: f64 = 1.2;
/// How much shorter than the wall's line under it a gate's straight line may be: a bend of about 30 degrees.
const BEND: f64 = 0.985;
/// Between a leaf and its post (m).
const HINGE: f64 = 0.02;
/// How deep a post goes (m), so it stands in the ground on a slope.
const POST_FOOT: f64 = 0.6;
/// The most a gate is tipped to follow a slope (radians, 20 degrees).
const TILT_MOST: f64 = 0.349;

/// What hangs in a gate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GateKind {
    /// A pair of barred farm gates, wide enough for a cart.
    Field,
    /// A boarded gate with an arched top.
    Garden,
    /// A pair of iron gates, taller than the wall.
    Iron,
    /// A pair of leaves of sharpened logs, for a palisade ([`stockade`]).
    Stockade,
    /// Nothing: a way through.
    Gap,
}

/// A gate's door in the game and the posts it hangs between.
struct Look {
    /// Its doortypes.2da row (None: the module's row for the stockade gate) and that row's model.
    row: Option<u32>,
    model: &'static str,
    /// How wide the leaf is (m).
    wide: f64,
    /// How thick its posts are and how high they stand (m): a little over the leaf.
    post: [f64; 2],
}

impl GateKind {
    fn of(name: &str) -> Option<GateKind> {
        Some(match name {
            "field" => GateKind::Field,
            "garden" => GateKind::Garden,
            "iron" => GateKind::Iron,
            "stockade" => GateKind::Stockade,
            "gap" => GateKind::Gap,
            _ => return None,
        })
    }

    fn look(self) -> Option<Look> {
        let look = |row, model, wide, post| Some(Look { row, model, wide, post });
        match self {
            GateKind::Field => look(Some(5028), "trm_udoor_09", 3.69, [0.26, 1.62]),
            GateKind::Garden => look(Some(5029), "trm_udoor_10", 2.05, [0.28, 1.72]),
            GateKind::Iron => look(Some(5030), "trm_udoor_11", 2.04, [0.42, 2.30]),
            GateKind::Stockade => look(None, stockade::MODEL, stockade::WIDE, stockade::POST),
            GateKind::Gap => None,
        }
    }

    /// Half how much of the wall's line it takes (m), its posts with it. (A gap is as wide as the narrower gates.)
    fn half(self) -> f64 {
        self.look().map_or(1.0, |l| l.wide / 2.0 + HINGE + l.post[0])
    }
}

/// Whether doortypes.2da's `row` is a gate's look.
pub fn gate_look(row: Option<i64>) -> bool {
    let fixed = [GateKind::Field, GateKind::Garden, GateKind::Iron].iter().filter_map(|k| k.look()?.row);
    let stockade = crate::models::game().ok().and_then(stockade::row);
    fixed.chain(stockade).any(|r| Some(i64::from(r)) == row)
}

/// A gate as the area file has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    pub id: u32,
    pub kind: GateKind,
    pub at: f32,
    pub flip: bool,
}

/// The gates in `j`, a wall's `gates`.
pub(super) fn gates_of(j: &serde_json::Value) -> Result<Vec<Gate>> {
    let Some(list) = j.as_array() else {
        ensure!(j.is_null(), "gates is a list");
        return Ok(Vec::new());
    };
    ensure!(list.len() <= MAX_GATES, "it has {} gates, more than {MAX_GATES}", list.len());
    let mut out: Vec<Gate> = Vec::new();
    for g in list {
        let id = g["id"].as_u64().filter(|v| (1..1000).contains(v)).context("a gate's id is a number from 1 to 999")? as u32;
        ensure!(out.iter().all(|o| o.id != id), "two of its gates are gate {id}");
        let kind = g["kind"].as_str().and_then(GateKind::of);
        let kind = kind.with_context(|| format!("gate {id}: kind is {}, not field, garden, iron, stockade or gap", g["kind"]))?;
        let at = g["at"].as_f64().filter(|v| (0.0..=1.0).contains(v));
        let at = at.with_context(|| format!("gate {id}: at is {}, not 0 to 1", g["at"]))? as f32;
        let flip = match &g["flip"] {
            serde_json::Value::Null => false,
            v => v.as_bool().with_context(|| format!("gate {id}: flip is {v}, not true or false"))?,
        };
        out.push(Gate { id, kind, at, flip });
    }
    Ok(out)
}

/// Where a gate stands on its wall's line: its middle, half way between the ends of the wall either side, and the way it runs.
#[derive(Clone, Debug)]
pub(super) struct Seat {
    gate: Gate,
    middle: P2,
    way: P2,
}

/// The stretches of `line` left between `gates`, in order along it, and the gates' places. A ring's first stretch is the one after
/// its first gate.
pub(super) fn cut(line: &Line, gates: &[Gate]) -> Result<(Vec<Line>, Vec<Seat>)> {
    if gates.is_empty() {
        return Ok((vec![line.clone()], Vec::new()));
    }
    let mut gates = gates.to_vec();
    gates.sort_by(|a, b| a.at.total_cmp(&b.at));
    // Where each starts and stops along the line.
    let spans: Vec<[f64; 2]> = gates.iter().map(|g| [-1.0, 1.0].map(|s| f64::from(g.at) * line.len + s * g.kind.half())).collect();
    let n = spans.len();
    let mut free: Vec<[f64; 2]> = spans.windows(2).map(|w| [w[0][1], w[1][0]]).collect();
    if line.closed {
        free.push([spans[n - 1][1], spans[0][0] + line.len]);
    } else {
        free.insert(0, [0.0, spans[0][0]]);
        free.push([spans[n - 1][1], line.len]);
    }
    ensure!(
        free.iter().all(|[a, b]| b - a >= WALL_LEAST),
        "a gate needs {WALL_LEAST} m of wall on each side: move it away from the wall's end or the next gate, or make the wall longer"
    );
    let mut seats = Vec::new();
    for (gate, [from, to]) in gates.into_iter().zip(&spans) {
        let under = line.slice(*from, *to);
        let (a, b) = (under.points[0], under.points[under.points.len() - 1]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = d[0].hypot(d[1]);
        if long < BEND * (to - from) {
            bail!("gate {} is on a bend: move it to a straighter stretch of the wall", gate.id);
        }
        seats.push(Seat { gate, middle: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], way: [d[0] / long, d[1] / long] });
    }
    Ok((free.iter().map(|[a, b]| line.slice(*a, *b)).collect(), seats))
}

impl Seat {
    /// The point `along` the gate and `across` it from its middle.
    fn point(&self, along: f64, across: f64) -> P2 {
        let ([x, y], [c, s]) = (self.middle, self.way);
        [x + c * along - s * across, y + s * along + c * across]
    }

    /// Its posts' middles along it.
    fn posts_at(look: &Look) -> [f64; 2] {
        [-1.0, 1.0].map(|side| side * (look.wide / 2.0 + HINGE + look.post[0] / 2.0))
    }

    /// Whether one of its posts ends the stretch of wall that ends at `p`.
    pub(super) fn has_post_by(&self, p: P2) -> bool {
        let Some(look) = self.gate.kind.look() else { return false };
        Seat::posts_at(&look).into_iter().any(|x| {
            let q = self.point(x, 0.0);
            (q[0] - p[0]).hypot(q[1] - p[1]) < look.post[0] + 0.1
        })
    }

    /// The triangles its posts block walking with, as wide as the wall beside them.
    pub(super) fn blocks(&self) -> Vec<[P2; 3]> {
        let Some(look) = self.gate.kind.look() else { return Vec::new() };
        let half = look.post[0] / 2.0;
        Seat::posts_at(&look)
            .into_iter()
            .flat_map(|x| {
                let [a, b, c, d] =
                    [[x - half, -BLOCKS], [x + half, -BLOCKS], [x + half, BLOCKS], [x - half, BLOCKS]].map(|[u, v]| self.point(u, v));
                [[a, b, c], [a, c, d]]
            })
            .collect()
    }

    /// How it follows the ground from one end of its opening to the other.
    fn lie(&self, w: &Wall, ground: &Ground<'_>) -> Option<Lie> {
        let look = self.gate.kind.look()?;
        let at = |x: f64| {
            let [x, y] = w.in_area(self.point(x, 0.0));
            ground(x, y).map(f64::from)
        };
        let half = look.wide / 2.0 + HINGE;
        let (a, m, b) = (at(-half)?, at(0.0)?, at(half)?);
        let tilt = (b - a).atan2(2.0 * half).clamp(-TILT_MOST, TILT_MOST);
        // (Between the ground at its middle and at its ends: over a hump or a hollow it is off both by half.)
        Some(Lie { z: f64::midpoint(m, f64::midpoint(a, b)), tilt })
    }

    /// Its two posts, single stones dressed square with a weathered top, or timber in a fence or hedge (iron gates hang on stone, and so do all of an iron fence's); None for a gap, or where there is no ground.
    pub(super) fn posts(&self, w: &Wall, own: &Looks<'_>, ground: &Ground<'_>) -> Option<Flat> {
        let look = self.gate.kind.look()?;
        let lie = self.lie(w, ground)?;
        let g = lie.z;
        let looks = match w.style {
            Style::Coursed | Style::Rough => own,
            _ if self.gate.kind == GateKind::Iron || w.style == Style::Iron => &STONES,
            Style::Hedge => &fence::WOOD,
            _ => own,
        };
        let mut part = Part::default();
        for (post, x) in Seat::posts_at(&look).into_iter().enumerate() {
            let [side, tall] = look.post;
            // (A palisade's stand as tall as its logs.)
            let tall = if w.style == Style::Palisade { tall.max(f64::from(w.height) + 0.1) } else { tall };
            // Its section from the foot up: how high, and half how wide.
            let up = [(-POST_FOOT, side / 2.0), (tall - 0.07, side / 2.0 * 0.94), (tall, side / 2.0 * 0.66)];
            let ring = |(z, r): (f64, f64)| {
                [[-r, -r], [r, -r], [r, r], [-r, r]].map(|[u, v]| {
                    let p = w.in_area(self.point(x + u, v));
                    [f64::from(p[0]), f64::from(p[1]), g + x * lie.tilt.tan() + z]
                })
            };
            let rings = up.map(ring);
            let mut quad = |q: [[f64; 3]; 4], uv: [P2; 4]| {
                let n = [across([q[0], q[1], q[2]]); 3];
                // (Each post from its own piece of the texture.)
                let uv = uv.map(|c| [(c[0] + post as f64 * 0.7) / REPEAT, c[1] / REPEAT]);
                part.0[0].push(([q[0], q[1], q[2]], [uv[0], uv[1], uv[2]], n));
                part.0[0].push(([q[0], q[2], q[3]], [uv[0], uv[2], uv[3]], n));
            };
            for (lo, hi) in rings.iter().zip(&rings[1..]) {
                for k in 0..4 {
                    let j = (k + 1) % 4;
                    let u = k as f64 * side;
                    let v = |p: [f64; 3]| p[2] - g - x * lie.tilt.tan();
                    quad([lo[k], lo[j], hi[j], hi[k]], [[u, v(lo[k])], [u + side, v(lo[j])], [u + side, v(hi[j])], [u, v(hi[k])]]);
                }
            }
            quad(rings[2], [[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]]);
        }
        if self.gate.kind == GateKind::Stockade && w.style == Style::Palisade {
            self.lintel(w, &look, &lie, &mut part);
        }
        Some(part.flat(looks))
    }

    /// Over a stockade gate in a palisade higher than its leaves, a beam from post to post and sharpened logs on it up to the
    /// palisade's height, in `part`.
    fn lintel(&self, w: &Wall, look: &Look, lie: &Lie, part: &mut Part) {
        let height = f64::from(w.height);
        let beam_at = stockade::TOP + 0.12;
        if height < beam_at + 0.3 {
            return;
        }
        let at = |x: f64, z: f64| {
            let p = w.in_area(self.point(x, 0.0));
            [f64::from(p[0]), f64::from(p[1]), lie.z + x * lie.tilt.tan() + z]
        };
        let reach = look.wide / 2.0 + HINGE + look.post[0] / 2.0;
        let l = [-self.way[1], self.way[0], 0.0];
        let mut add = |t: super::Tri| {
            let (p, uv, n) = t;
            part.0[0].push((p, uv.map(|c| c.map(|v| v / REPEAT)), n));
        };
        let id = super::fit::Key::of("lintel|").and(&format!("{}|{}", w.seed, self.gate.id));
        let b = fence::Beam { ends: [at(-reach, beam_at), at(reach, beam_at)], l, size: [[0.20, 0.22]; 2], sides: 6, capped: [true; 2] };
        fence::beam(id, &b, &mut add);
        let n = (2.0 * reach / 0.25).round().max(1.0) as usize;
        for j in 0..n {
            let id = id.and(&format!("log{j}"));
            let x = -reach + 2.0 * reach * (j as f64 + 0.5) / n as f64;
            let thick = 0.24 * (1.0 + id.and("thick").jitter(0.12));
            let top = height + id.and("high").jitter(0.04);
            let neck = top - thick * 1.3;
            let (s, c) = id.and("turn").jitter(std::f64::consts::PI).sin_cos();
            let turned = [l[0] * c - l[1] * s, l[0] * s + l[1] * c, 0.0];
            let bottom = beam_at + 0.08;
            if neck <= bottom {
                continue;
            }
            fence::beam(
                id,
                &fence::Beam { ends: [at(x, bottom), at(x, neck)], l: turned, size: [[thick; 2]; 2], sides: 7, capped: [true, false] },
                &mut add,
            );
            fence::beam(
                id,
                &fence::Beam { ends: [at(x, neck), at(x, top)], l: turned, size: [[thick; 2], [0.012; 2]], sides: 7, capped: [false; 2] },
                &mut add,
            );
        }
    }

    /// Its door, along the ground from post to post.
    fn door(&self, w: &Wall, ground: &Ground<'_>) -> Option<GateDoor> {
        let look = self.gate.kind.look()?;
        let lie = self.lie(w, ground)?;
        // (Tipped about half its height, so its corners go into both upright posts alike and none comes out of one.)
        let on = look.post[1] / 2.0 * lie.tilt.tan();
        let [x, y] = w.in_area(self.point(on, 0.0));
        let turn = if self.gate.flip { std::f64::consts::PI } else { 0.0 };
        let bearing = self.way[1].atan2(self.way[0]) + turn;
        // (-pi to pi, as the toolset writes it)
        let bearing = bearing.sin().atan2(bearing.cos()) as f32;
        let tilt = if self.gate.flip { -lie.tilt } else { lie.tilt };
        Some(GateDoor {
            wall: w.id,
            gate: self.gate.id,
            position: [x, y, (lie.z + on * lie.tilt.tan()) as f32],
            bearing,
            tilt: tilt as f32,
            // (0 for a stockade gate the module has no row for: the export refuses it.)
            look: look.row.or_else(|| crate::models::game().ok().and_then(stockade::row)).unwrap_or(0),
            model: look.model,
        })
    }
}

/// How a gate lies on a slope: how high the ground at its middle is, and how far it is tipped up along it (radians).
struct Lie {
    z: f64,
    tilt: f64,
}

/// A gate's door as the game places it.
#[derive(Clone, Debug, PartialEq)]
pub struct GateDoor {
    pub wall: u32,
    pub gate: u32,
    pub position: [f32; 3],
    /// Which way the leaf's width runs from its hinge (radians from east).
    pub bearing: f32,
    /// How far it is tipped up that way, to lie along a slope (radians).
    pub tilt: f32,
    /// Its doortypes.2da row.
    pub look: u32,
    pub model: &'static str,
}

impl GateDoor {
    /// Its size and lean (degrees) in the game, or None when it hangs level. (Larger by as much as tipping shortens it, so it spans its
    /// opening. The game leans a model about its Y, so up along its width is less than none.)
    pub fn lies(&self) -> Option<(f32, f32)> {
        (self.tilt.abs() > 0.005).then(|| (1.0 / self.tilt.cos(), -self.tilt.to_degrees()))
    }
}

/// Each of `w`'s gates: its number, and where who goes through it stands on each side, a step off the wall's line.
pub fn doorsteps(w: &Wall) -> Vec<(u32, [(f32, f32); 2])> {
    const STEP: f64 = 1.0;
    let Ok((_, seats)) = cut(&w.line(), &w.gates) else { return Vec::new() };
    seats.iter().map(|s| (s.gate.id, [-STEP, STEP].map(|across| w.in_area(s.point(0.0, across)).into()))).collect()
}

/// The middle of ring `w` and how far its line goes from there at most; None for a wall that isn't one.
pub fn ring(w: &Wall) -> Option<((f32, f32), f32)> {
    let line = w.closed.then(|| w.line())?;
    let n = line.points.len() as f64;
    let mid = [0, 1].map(|k| line.points.iter().map(|p| p[k]).sum::<f64>() / n);
    let far = line.points.iter().map(|p| (p[0] - mid[0]).hypot(p[1] - mid[1])).fold(0.0, f64::max);
    Some((w.in_area(mid).into(), far as f32))
}

/// Ring `w`'s line in the area, when gates let into it.
pub fn gated_ring(w: &Wall) -> Option<Vec<(f32, f32)>> {
    (w.closed && !w.gates.is_empty()).then(|| w.line().points.iter().map(|p| w.in_area(*p).into()).collect())
}

/// The doors of `walls`' gates on `ground`. A wall that can't be built has none.
pub fn doors(walls: &[Wall], ground: &Ground<'_>) -> Vec<GateDoor> {
    walls.iter().filter(|w| !w.gates.is_empty()).filter_map(|w| of(w, ground).ok()).flatten().collect()
}

fn of(w: &Wall, ground: &Ground<'_>) -> Result<Vec<GateDoor>> {
    let laid = super::laid(w)?;
    // (Its seats are kept with its stones, by their place: the numbers and which way they open are this wall's own.)
    let gate = |s: &Seat| w.gates.iter().find(|g| g.at == s.gate.at && g.kind == s.gate.kind).cloned();
    Ok(laid.1.iter().filter_map(|s| Seat { gate: gate(s)?, ..s.clone() }.door(w, ground)).collect())
}

/// The leaves of `w`'s gates, shut, as the editor shows them: the game's models. None without the game.
pub(super) fn hung(w: &Wall, ground: &Ground<'_>) -> Result<Vec<Flat>> {
    if w.gates.is_empty() {
        return Ok(Vec::new());
    }
    let Ok(game) = crate::models::game() else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for d in of(w, ground)? {
        // (The stockade gate is the Landscaper's own: drawn as it makes it.)
        let mut f = if d.model == stockade::MODEL { stockade::shut() } else { (*crate::models::flat(game, d.model)?).clone() };
        let (s, c) = d.bearing.sin_cos();
        // (As the game draws it: GateDoor::lies.)
        let (up, on) = d.tilt.sin_cos();
        let turn = |p: [f32; 3]| {
            let p = [on * p[0] - up * p[2], p[1], up * p[0] + on * p[2]];
            [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]]
        };
        if f.normals.len() != f.mesh.positions.len() {
            f.normals = f
                .mesh
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|t| {
                    let n = across(t.map(|p| p.map(f64::from)));
                    let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
                    [n.map(|v| (v / long) as f32); 3]
                })
                .collect();
        }
        f.normals.iter_mut().for_each(|n| *n = turn(*n));
        f.mesh.positions.iter_mut().for_each(|p| {
            let q = turn(p.map(|v| v / on));
            *p = [0, 1, 2].map(|k| q[k] + d.position[k]);
        });
        (f.mesh.min, f.mesh.max) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &f.mesh.positions {
            for k in 0..3 {
                f.mesh.min[k] = f.mesh.min[k].min(p[k]);
                f.mesh.max[k] = f.mesh.max[k].max(p[k]);
            }
        }
        out.push(f);
    }
    Ok(out)
}
