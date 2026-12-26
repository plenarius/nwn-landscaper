// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The stockade gate: a pair of leaves of sharpened logs on two boards and a brace, for a palisade. The game's own gates are a
//! farm's, too low for one, so the Landscaper makes this door itself: its model ([`model`]) and walkmesh ([`walkmesh`]) go in the
//! shared hak. Its row is the module's own: the one of `doortypes.2da` whose `Model` is [`MODEL`] ([`row`]). A module without
//! one can't have the gate: the export says what to add.
//!
//! It is as wide as the game's field gate. A leaf turns 80 degrees about its hinge, to the front (`opening1`) or the back
//! (`opening2`), as that gate's do, and falls flat when it is broken.

use std::fmt::Write as _;

use super::fence::{Beam, WOOD, beam};
use super::fit::{Key, key};
use super::{Part, REPEAT, Tri};
use crate::models::Flat;

/// The door's model. The game finds its walkmesh's parts by the model's last two letters.
pub const MODEL: &str = "ls_palgate_01";
/// How wide (m) its two leaves are together, and how high they stand.
pub(super) const WIDE: f64 = 3.69;
pub(super) const TOP: f64 = 2.4;
/// How thick its posts are and how high they stand (m): over its leaves.
pub(super) const POST: [f64; 2] = [0.30, 2.55];
/// Between its leaves, and between them and the ground (m).
const MIDDLE: f64 = 0.01;
const SILL: f64 = 0.05;
/// How many logs a leaf has.
const LOGS: usize = 9;
/// How far a leaf turns (radians) and how long it takes (s): as the game's field gate.
const SWING: f64 = 1.396_26;
const TAKES: f64 = 1.333_33;
/// How far a broken leaf falls (radians): flat.
const FLAT: f64 = std::f64::consts::FRAC_PI_2;
/// A board's thickness and height (m).
const BOARD: [f64; 2] = [0.05, 0.15];

/// A leaf's texture: its logs, then its boards.
const LOOKS: [&str; 2] = [WOOD[2].0, WOOD[0].0];

/// The row of `doortypes.2da` in `game` whose model is [`MODEL`].
pub fn row(game: &mg_rules::GameData) -> Option<u32> {
    let t = game.table("doortypes").ok()?;
    (0..t.len()).find(|r| t.get(*r, "Model").is_some_and(|m| m.trim().eq_ignore_ascii_case(MODEL))).and_then(|r| u32::try_from(r).ok())
}

/// What a module without the gate's row must add to its `doortypes.2da`.
pub fn missing_row() -> String {
    format!(
        "the module's doortypes.2da has no row whose Model is {MODEL}, the stockade gate's: add one (Label LS_StockadeGate, Model \
         {MODEL}, TemplateResRef nw_door_ttr_07, StringRefGame 5349, BlockSight 0, VisibleModel 1, SoundAppType 0, the rest ****), \
         or pick another gate"
    )
}

/// One leaf, its hinge at the origin and running along +x: each triangle with its texture ([`LOOKS`]) and smoothing group.
fn leaf() -> Vec<(usize, u32, Tri)> {
    let mut out = Vec::new();
    let long = WIDE / 2.0 - MIDDLE / 2.0;
    let every = long / LOGS as f64;
    let id = Key::of("stockade|");
    for j in 0..LOGS {
        let id = key!(id, "log{j}");
        let x = (j as f64 + 0.5) * every;
        let thick = every * (1.0 + id.and("thick").jitter(0.04));
        let high = TOP - 0.04 + id.and("high").jitter(0.04);
        let neck = high - every * 1.2;
        let at = |z: f64| [x, 0.0, z];
        let turned = {
            let (s, c) = id.and("turn").jitter(std::f64::consts::PI).sin_cos();
            [c, s, 0.0]
        };
        let shaft = Beam { ends: [at(SILL), at(neck)], l: turned, size: [[thick; 2]; 2], sides: 6, capped: [true, false] };
        beam(id, &shaft, &mut |t| out.push((0, 1, t)));
        let tip = Beam { ends: [at(neck), at(high)], l: turned, size: [[thick; 2], [0.012; 2]], sides: 6, capped: [false; 2] };
        beam(id, &tip, &mut |t| out.push((0, 2, t)));
    }
    // Two boards and a brace on its back, which the line's left looks at: up from the hinge's foot to the far top.
    let back = -(every / 2.0 + BOARD[0] / 2.0);
    let side = [0.0, 1.0, 0.0];
    let boards = [[[0.04, 0.5], [long - 0.04, 0.5]], [[0.04, 1.9], [long - 0.04, 1.9]], [[0.22, 0.62], [long - 0.22, 1.78]]];
    for (k, [a, b]) in boards.into_iter().enumerate() {
        let b = Beam { ends: [[a[0], back, a[1]], [b[0], back, b[1]]], l: side, size: [BOARD; 2], sides: 4, capped: [true; 2] };
        // (Each face its own group: a board is flat.)
        let mut n = 0;
        beam(key!(id, "board{k}"), &b, &mut |t| {
            out.push((1, 4 << (n / 2), t));
            n += 1;
        });
    }
    out.into_iter().map(|(look, group, (p, uv, n))| (look, group, (p, uv.map(|c| c.map(|v| v / REPEAT)), n))).collect()
}

/// `leaf()` mirrored, for the right one, its hinge at the origin and running along -x.
fn mirrored() -> Vec<(usize, u32, Tri)> {
    let flip = |v: [f64; 3]| [-v[0], v[1], v[2]];
    leaf()
        .into_iter()
        .map(|(look, group, (p, uv, n))| {
            (look, group, ([flip(p[0]), flip(p[2]), flip(p[1])], [uv[0], uv[2], uv[1]], [flip(n[0]), flip(n[2]), flip(n[1])]))
        })
        .collect()
}

/// Both leaves shut, in the door's own metres (its middle at the origin, along +x): what the editor shows.
pub(super) fn shut() -> Flat {
    let mut part = Part::default();
    for (leaf, x) in [(leaf(), -WIDE / 2.0), (mirrored(), WIDE / 2.0)] {
        for (look, _, (p, uv, n)) in leaf {
            part.0[look].push((p.map(|c| [c[0] + x, c[1], c[2]]), uv, n));
        }
    }
    part.flat(&[(LOOKS[0], 1.0), (LOOKS[1], 0.0), (LOOKS[1], 0.0)])
}

fn num(v: f64) -> String {
    let v = (v * 1e5).round() / 1e5;
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

/// A trimesh node of `tris` under `parent`, drawn with `bitmap`. Corners of the same place and smoothing group are one vertex.
fn trimesh(out: &mut String, name: &str, parent: &str, bitmap: &str, tris: &[(u32, Tri)]) {
    let mut verts: Vec<([i64; 3], u32)> = Vec::new();
    let mut at: std::collections::HashMap<([i64; 3], u32), usize> = std::collections::HashMap::new();
    let mut faces = String::new();
    let mut tverts = String::new();
    for (k, (group, (p, uv, _))) in tris.iter().enumerate() {
        let mut v = [0; 3];
        for c in 0..3 {
            let place = p[c].map(|x| (x * 1e5).round() as i64);
            v[c] = *at.entry((place, *group)).or_insert_with(|| {
                verts.push((place, *group));
                verts.len() - 1
            });
            let _ = writeln!(tverts, "    {} {} 0", num(uv[c][0]), num(uv[c][1]));
        }
        let t = 3 * k;
        let _ = writeln!(faces, "    {} {} {} {group} {} {} {} 1", v[0], v[1], v[2], t, t + 1, t + 2);
    }
    let _ = writeln!(out, "node trimesh {name}\n  parent {parent}\n  position 0 0 0\n  orientation 1 0 0 0");
    let _ = writeln!(out, "  ambient 1 1 1\n  diffuse 1 1 1\n  specular 0 0 0\n  shininess 1\n  shadow 1\n  render 1\n  bitmap {bitmap}");
    let _ = writeln!(out, "  verts {}", verts.len());
    for (p, _) in &verts {
        let _ = writeln!(out, "    {} {} {}", num(p[0] as f64 / 1e5), num(p[1] as f64 / 1e5), num(p[2] as f64 / 1e5));
    }
    let _ = write!(out, "  faces {}\n{faces}  tverts {}\n{tverts}endnode\n", tris.len(), 3 * tris.len());
}

/// What turns each leaf in an animation: the time and, for the left leaf, its turn about the upright (radians); the right turns
/// the other way. A broken door's leaves fall flat and sink.
struct Anim {
    name: &'static str,
    length: f64,
    turns: &'static [(f64, f64)],
    falls: bool,
}

const ANIMS: [Anim; 10] = [
    Anim { name: "closed", length: 0.033_333, turns: &[(0.0, 0.0)], falls: false },
    Anim { name: "opening1", length: TAKES, turns: &[(0.0, 0.0), (TAKES, -SWING)], falls: false },
    Anim { name: "opened1", length: 0.033_333, turns: &[(0.0, -SWING)], falls: false },
    Anim { name: "closing1", length: TAKES, turns: &[(0.0, -SWING), (TAKES, 0.0)], falls: false },
    Anim { name: "opening2", length: TAKES, turns: &[(0.0, 0.0), (TAKES, SWING)], falls: false },
    Anim { name: "opened2", length: 0.033_333, turns: &[(0.0, SWING)], falls: false },
    Anim { name: "closing2", length: TAKES, turns: &[(0.0, SWING), (TAKES, 0.0)], falls: false },
    Anim { name: "die", length: 1.0, turns: &[], falls: true },
    Anim { name: "dead", length: 0.033_333, turns: &[], falls: true },
    Anim { name: "trans", length: 0.033_333, turns: &[(0.0, 0.0)], falls: false },
];

/// The door's model, as text.
pub fn model() -> String {
    let m = MODEL;
    let half = WIDE / 2.0;
    let mut out =
        format!("# The Landscaper's stockade gate (its wall/stockade.rs)\nnewmodel {m}\nsetsupermodel {m} NULL\nclassification door\n");
    let _ = writeln!(out, "setanimationscale 1\nbeginmodelgeom {m}\nnode dummy {m}\n  parent NULL\nendnode");
    for (hook, z) in [("grnd", 0.0), ("impc", 1.0), ("hhit", 1.6), ("head", 2.1)] {
        let _ = writeln!(out, "node dummy {m}{hook}\n  parent {m}\n  position 0 0 {}\n  orientation 1 0 0 0\nendnode", num(z));
    }
    for (side, x, tris) in [("l", -half, leaf()), ("r", half, mirrored())] {
        let _ = writeln!(out, "node dummy a_{side}\n  parent {m}\n  position {} 0 0\n  orientation 1 0 0 0\nendnode", num(x));
        for (look, bitmap) in LOOKS.iter().enumerate() {
            let mine: Vec<(u32, Tri)> = tris.iter().filter(|t| t.0 == look).map(|t| (t.1, t.2)).collect();
            trimesh(&mut out, &format!("{side}_door{look}"), &format!("a_{side}"), bitmap, &mine);
        }
    }
    // (Its picking surface: not drawn.)
    let h = num(half);
    let _ = write!(
        out,
        "node trimesh SAM\n  parent {m}\n  position 0 0 0\n  orientation 1 0 0 0\n  render 0\n  shadow 0\n  bitmap NULL\n  verts 4\n    -{h} 0 0\n    {h} 0 0\n    {h} 0 {t}\n    -{h} 0 {t}\n  faces 2\n    0 1 2 1 0 1 2 1\n    0 2 3 1 0 2 3 1\n  tverts 4\n    0 0 0\n    1 0 0\n    1 1 0\n    0 1 0\nendnode\nendmodelgeom {m}\n",
        t = num(TOP)
    );
    for a in &ANIMS {
        let _ = writeln!(out, "newanim {} {m}\n  length {}\n  transtime 0.25\n  animroot {m}", a.name, num(a.length));
        if a.name == "die" {
            out.push_str("  event 0 detonate\n");
        }
        let _ = writeln!(out, "node dummy {m}\n  parent NULL\nendnode");
        for (side, x, way) in [("l", -half, 1.0), ("r", half, -1.0)] {
            let _ = writeln!(out, "node dummy a_{side}\n  parent {m}");
            if a.falls {
                // (Forward, flat on the ground, then under it: as the game's gates.)
                let keys: &[(f64, f64, f64)] =
                    if a.name == "die" { &[(0.0, 0.0, 0.0), (0.6, -FLAT, 0.0), (1.0, -FLAT, -1.2)] } else { &[(0.0, -FLAT, -1.2)] };
                out.push_str("  positionkey\n");
                for (t, _, z) in keys {
                    let _ = writeln!(out, "    {} {} 0 {}", num(*t), num(x), num(*z));
                }
                out.push_str("  endlist\n  orientationkey\n");
                for (t, turn, _) in keys {
                    let _ = writeln!(out, "    {} 1 0 0 {}", num(*t), num(*turn));
                }
                out.push_str("  endlist\n");
            } else {
                let _ = writeln!(out, "  positionkey\n    0 {} 0 0\n  endlist\n  orientationkey", num(x));
                for (t, turn) in a.turns {
                    let _ = writeln!(out, "    {} 0 0 1 {}", num(*t), num(turn * way));
                }
                out.push_str("  endlist\n");
            }
            out.push_str("endnode\n");
            for look in 0..LOOKS.len() {
                let _ = writeln!(out, "node trimesh {side}_door{look}\n  parent a_{side}\nendnode");
            }
        }
        let _ = writeln!(out, "doneanim {} {m}", a.name);
    }
    out.push_str("donemodel ");
    out.push_str(m);
    out.push('\n');
    out
}

/// A box round the line from `a` to `b` on the ground, `half` across and [`TOP`] high: 8 corners and 12 faces, numbered from `first`.
fn walk_box(a: [f64; 2], b: [f64; 2], half: f64, first: usize, verts: &mut String, faces: &mut String) {
    let d = [b[0] - a[0], b[1] - a[1]];
    let long = d[0].hypot(d[1]).max(1e-9);
    let n = [-d[1] / long * half, d[0] / long * half];
    let low = [[a[0] - n[0], a[1] - n[1]], [b[0] - n[0], b[1] - n[1]], [a[0] + n[0], a[1] + n[1]], [b[0] + n[0], b[1] + n[1]]];
    for z in [0.0, TOP] {
        for p in low {
            let _ = writeln!(verts, "    {} {} {}", num(p[0]), num(p[1]), num(z));
        }
    }
    // (Material 7: not walked on.)
    for (k, f) in
        [[0, 2, 3], [3, 1, 0], [4, 5, 7], [7, 6, 4], [0, 1, 5], [5, 4, 0], [1, 3, 7], [7, 5, 1], [3, 2, 6], [6, 7, 3], [2, 0, 4], [4, 6, 2]]
            .iter()
            .enumerate()
    {
        let _ = writeln!(faces, "    {} {} {} {} 0 0 0 7", f[0] + first, f[1] + first, f[2] + first, 1 << (k / 2));
    }
}

/// The door's walkmesh, as text: what it blocks shut and open each way, and where one stands to open it from each side.
pub fn walkmesh() -> String {
    let m = MODEL;
    let tag = &m[m.len() - 2..];
    let half = WIDE / 2.0;
    let mut out = String::from("# The Landscaper's stockade gate's walkmesh (its wall/stockade.rs)\n");
    let mesh = |out: &mut String, name: &str, spans: &[[[f64; 2]; 2]]| {
        let (mut verts, mut faces) = (String::new(), String::new());
        for (k, [a, b]) in spans.iter().enumerate() {
            walk_box(*a, *b, 0.2, 8 * k, &mut verts, &mut faces);
        }
        let _ = write!(
            out,
            "node trimesh {tag}_DWK_wg_{name}\n  parent {m}_DWK\n  position 0 0 0\n  orientation 1 0 0 0\n  bitmap NULL\n  verts {}\n{verts}  faces {}\n{faces}endnode\n",
            8 * spans.len(),
            12 * spans.len()
        );
    };
    mesh(&mut out, "closed", &[[[-half, 0.0], [half, 0.0]]]);
    let long = half - MIDDLE / 2.0;
    for (name, turn) in [("open1", -SWING), ("open2", SWING)] {
        let (s, c) = turn.sin_cos();
        mesh(&mut out, name, &[[[-half, 0.0], [-half + c * long, s * long]], [[half, 0.0], [half - c * long, s * long]]]);
    }
    for (name, y) in [("open1_01", 1.0), ("open2_01", -1.0), ("closed_01", 1.0), ("closed_02", -1.0)] {
        let _ =
            writeln!(out, "node dummy {tag}_DWK_dp_{name}\n  parent {m}_DWK\n  position 0 {} 0\n  orientation 1 0 0 0\nendnode", num(y));
    }
    out
}
