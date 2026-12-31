// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What years do to a baked object, a building or a headstone: worn, mossy, grown over with ivy, and in one of three states: a
//! ruin, abandoned or burnt out. A new model is made of the object's own ([`aged`]), the same one for the editor
//! (`/api/model/<name>?age=`) and the export, so only a few numbers are saved ([`Age`]).
//!
//! A building's walls are a few big triangles. So stains, moss, soot and fallen plaster are drawn by the shader at each point
//! (shared.rs `patch_aged`), from numbers in the second and third texture coordinates ([`pack`]). Triangles go only where the shape
//! changes: a sagging roof, a broken edge, ivy, boards, fallen stones.

use std::collections::{BinaryHeap, HashMap};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, PoisonError};

use glam::{DVec2, DVec3, dvec2, dvec3};

use crate::models::Flat;
use crate::wall::fence::{Beam, beam};
use crate::wall::fit::{Key, key};
use crate::wall::ivy::{IVY, Spray, lay};
use crate::wall::rough::{Boulder, boulder};
use crate::wall::wear::{cloud, smooth};
use crate::wall::{REPEAT, Tri};

/// How a baked object has aged, as its `age` in the area says: `{"wear": 0.5, "moss": 0.3, "ivy": 0, "state": "ruined", "seed": 7}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Age {
    /// How worn it is, 0 to 1: stained and sagging, its plaster fallen; a headstone leans and sinks.
    pub wear: f32,
    /// How mossy, 0 to 1.
    pub moss: f32,
    /// How much ivy grows on it, 0 to 1.
    pub ivy: f32,
    pub state: State,
    /// Which of the ways it could have aged.
    pub seed: u32,
}

/// What state it is in, beyond worn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Standing,
    /// Its walls broken off, stones about it.
    Ruined,
    /// Holes in its roof, its windows boarded up.
    Abandoned,
    /// Most of its roof gone, soot over its windows.
    Burnt,
}

impl Age {
    /// The age `j` describes, None when it is as new or `j` describes none.
    pub fn read(j: &serde_json::Value) -> Option<Age> {
        let mut a: Age = serde_json::from_value(j.clone()).ok()?;
        for v in [&mut a.wear, &mut a.moss, &mut a.ivy] {
            *v = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        }
        (a.wear > 0.0 || a.moss > 0.0 || a.ivy > 0.0 || a.state != State::Standing).then_some(a)
    }

    fn key(self) -> (u32, u32, u32, u8, u32) {
        (self.wear.to_bits(), self.moss.to_bits(), self.ivy.to_bits(), self.state as u8, self.seed)
    }
}

/// [`Flat::tones`] of what the ageing shader draws ([`crate::shared::AGED_FS`]), not a brightness.
pub const AGED: i16 = i16::MAX;

/// Under fallen plaster.
pub const BRICKS: &str = "tcn01_brick03";
const BOARD: &str = "ttr01_wood03";
const RAFTER: &str = "tno01_wood011";

/// The most aged models kept: moving a slider makes one a step.
const KEPT: usize = 64;

/// Model `f` aged, kept for the next one that asks; `f` itself when it can't age (an import's fixed part).
pub fn aged(f: &Arc<Flat>, age: Age) -> Arc<Flat> {
    type Kept = ([u8; 20], (u32, u32, u32, u8, u32));
    static MADE: Mutex<Vec<(Kept, Arc<Flat>)>> = Mutex::new(Vec::new());
    if f.fixed || f.positions.is_empty() {
        return f.clone();
    }
    let key = (crate::objects::model_digest(f), age.key());
    let made = || MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, a)) = made().iter().find(|(k, _)| *k == key) {
        return a.clone();
    }
    let a = Arc::new(Work::new(f, age).run(f));
    let mut kept = made();
    if kept.len() >= KEPT {
        kept.remove(0);
    }
    kept.push((key, a.clone()));
    a
}

/// What the shader is told at a corner besides its moss: how worn, whether its plaster falls, which pattern, and its soot (0 to 1).
/// All but the soot are the same over a whole mesh, so the number between two corners is the soot between them.
fn pack(wear: f32, plaster: bool, seed: u32, soot: f64) -> f32 {
    let steps = (wear * 10.0).round() as u32 + 11 * u32::from(plaster) + 22 * (seed % 8);
    (f64::from(2 * steps) + 0.5 + (soot.clamp(0.0, 1.0) * 100.0).round() / 100.0) as f32
}

/// What a bridge ages by, in area metres, where an object has its own: it stands on no level ground, and is walked on.
pub struct Span<'a> {
    /// How long it is (m).
    pub long: f32,
    /// How high over the ground a place of it is (m).
    pub up: &'a dyn Fn([f32; 3]) -> f32,
    /// How much of its moss grows at a place that faces so, 0 to 1.
    pub moss: &'a dyn Fn([f32; 3], [f32; 3]) -> f32,
    /// Whether ivy grows at a place that faces so, and whether it may root there.
    pub grows: &'a dyn Fn([f32; 3], [f32; 3]) -> bool,
    pub roots: &'a dyn Fn([f32; 3]) -> bool,
}

/// Bridge model `f` (bridge.rs, with what its wear has broken) stained, mossy and grown over.
pub fn bridge(f: &Flat, age: Age, span: &Span<'_>) -> Flat {
    if f.positions.is_empty() {
        return f.clone();
    }
    let mut w = Work::new(f, age);
    w.high = f64::from(span.long) / 2.0 + 1.0;
    w.size = 0.75;
    w.span = Some(span);
    if age.ivy > 0.0 {
        w.ivy();
    }
    w.finish(f)
}

fn has(name: &str, any: &[&str]) -> bool {
    any.iter().any(|a| name.contains(a))
}

/// What a mesh is, as its texture's name tells.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Wall,
    Roof,
    /// Openings and what hangs or stands about: they wear, but nothing grows on them.
    Fitting,
    Window,
    /// Leaves, water, the dark of a doorway: left as it is.
    Plain,
}

fn kind(texture: &str) -> Kind {
    let t = texture.to_ascii_lowercase();
    if has(&t, &["leaded", "window", "halfwin", "elfwin", "winglass", "transwin", "shutter"]) {
        Kind::Window
    } else if has(
        &t,
        &[
            "black", "grad", "doorway", "glas", "water", "ivy", "vine", "leaf", "fern", "treefol", "grass", "roses", "flower", "splotch",
            "food",
        ],
    ) {
        Kind::Plain
    } else if has(&t, &["roof", "thatch", "slate", "shingle", "coping"]) {
        Kind::Roof
    } else if has(
        &t,
        &[
            "door", "cloth", "fabric", "rope", "barl", "barrel", "barel", "crate", "metal", "lattice", "spike", "dir", "sign", "banner",
            "tent", "hay", "lamp", "fence", "rail",
        ],
    ) {
        Kind::Fitting
    } else {
        Kind::Wall
    }
}

fn plastered(texture: &str) -> bool {
    has(&texture.to_ascii_lowercase(), &["stucco", "plstr", "plaster", "elfwall", "cblock", "m02_wall02"])
}

struct Mesh {
    texture: String,
    hint: u32,
    glow: [f32; 3],
    kind: Kind,
}

#[derive(Clone, Copy)]
struct Corner {
    p: DVec3,
    uv: DVec2,
    n: DVec3,
    soot: f64,
}

impl Corner {
    fn mid(self, o: Corner, t: f64) -> Corner {
        Corner {
            p: self.p.lerp(o.p, t),
            uv: self.uv.lerp(o.uv, t),
            n: self.n.lerp(o.n, t).normalize_or(self.n),
            soot: self.soot + (o.soot - self.soot) * t,
        }
    }
}

#[derive(Clone, Copy)]
struct Face {
    c: [Corner; 3],
    mesh: usize,
    /// One of the model's own outer faces, not a cut's inside or something added.
    outer: bool,
}

impl Face {
    /// Its way, as long as twice its area.
    fn cross(&self) -> DVec3 {
        (self.c[1].p - self.c[0].p).cross(self.c[2].p - self.c[0].p)
    }
    fn middle(&self) -> DVec3 {
        (self.c[0].p + self.c[1].p + self.c[2].p) / 3.0
    }
}

/// A place as a number to compare corners by: to the millimetre.
fn spot(p: DVec3) -> [i64; 3] {
    (p * 1e3).round().to_array().map(|v| v as i64)
}

/// A window: its middle on its outer face, the way along it, the way out, half its width and half its height.
struct Window {
    at: DVec3,
    wide: DVec3,
    out: DVec3,
    half: [f64; 2],
}

/// Which of `faces` hang together by their corners' places: a number for each face, the same for all of a piece.
fn joined(faces: &[&Face]) -> Vec<usize> {
    fn of(root: &mut [usize], mut k: usize) -> usize {
        while root[k] != k {
            root[k] = root[root[k]];
            k = root[k];
        }
        k
    }
    let mut root: Vec<usize> = (0..faces.len()).collect();
    let mut seen: HashMap<[i64; 3], usize> = HashMap::new();
    for (k, f) in faces.iter().enumerate() {
        for c in &f.c {
            let j = *seen.entry(spot(c.p)).or_insert(k);
            let (a, b) = (of(&mut root, j), of(&mut root, k));
            root[a.max(b)] = a.min(b);
        }
    }
    (0..faces.len()).map(|k| of(&mut root, k)).collect()
}

/// How far the first of `faces` (a corner and two edges) is from `o` along `d`, either side of it.
fn hit(faces: &[[DVec3; 3]], o: DVec3, d: DVec3) -> Option<f64> {
    let far = faces.iter().filter_map(|[a, e1, e2]| {
        let h = d.cross(*e2);
        let det = e1.dot(h);
        if det.abs() < 1e-9 {
            return None;
        }
        let s = o - *a;
        let c = s.cross(*e1);
        let (u, v, w) = (s.dot(h) / det, d.dot(c) / det, e2.dot(c) / det);
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && w > 0.0).then_some(w)
    });
    far.min_by(f64::total_cmp)
}

struct Work<'a> {
    /// A bridge's, None an object's.
    span: Option<&'a Span<'a>>,
    age: Age,
    seed: u32,
    id: Key,
    meshes: Vec<Mesh>,
    faces: Vec<Face>,
    /// How high it is (m), and half how wide where it is widest.
    high: f64,
    half: f64,
    /// How big what grows on it or falls off it is: 1 on a house, less on a headstone.
    size: f64,
    /// How much coarser than others it is cut: a model of many faces needs less.
    coarse: f64,
}

/// Below this (m) a model leans and sinks as one; higher, or wider than [`STURDY`], it sags.
const LEANS: f64 = 6.0;
const STURDY: f64 = 1.6;

impl<'a> Work<'a> {
    fn new(f: &Flat, age: Age) -> Work<'a> {
        let seed = Key::of("aged|").and(&age.seed.to_string());
        // (Meshes that draw alike are one: a building's tiles gave it dozens.)
        let mut meshes: Vec<Mesh> = Vec::new();
        let mut faces = Vec::with_capacity(f.positions.len() / 3);
        for (k, (texture, first, count)) in f.groups.iter().enumerate() {
            let hint = f.transparency.get(k).copied().unwrap_or(0);
            let glow = f.glow.get(k).copied().unwrap_or_default();
            let mesh = meshes.iter().position(|m| m.texture == *texture && m.hint == hint && m.glow == glow).unwrap_or_else(|| {
                let kind = if glow == [0.0; 3] { kind(texture) } else { Kind::Plain };
                meshes.push(Mesh { texture: texture.clone(), hint, glow, kind });
                meshes.len() - 1
            });
            for t in *first..first + count {
                let v = |k: usize| DVec3::from_array(f.positions[3 * t + k].map(f64::from));
                let n = (v(1) - v(0)).cross(v(2) - v(0)).normalize_or_zero();
                let c = [0, 1, 2].map(|k| Corner {
                    p: v(k),
                    uv: DVec2::from_array(f.uvs[3 * t + k].map(f64::from)),
                    n: f.normals.get(3 * t + k).map_or(n, |n| DVec3::from_array(n.map(f64::from))),
                    soot: 0.0,
                });
                faces.push(Face { c, mesh, outer: true });
            }
        }
        let high = f64::from(f.max[2]).max(0.1);
        let half = (0..2).map(|k| f64::from(f.max[k] - f.min[k]) / 2.0).fold(0.0, f64::max);
        let id = seed;
        let coarse = (faces.len() as f64 / 2500.0).sqrt().clamp(1.0, 2.0);
        let size = (high.max(half) / 4.0).clamp(0.4, 1.0);
        Work { span: None, age, seed: (seed.random() * 1e6) as u32, id, meshes, faces, high, half, size, coarse }
    }

    fn run(mut self, f: &Flat) -> Flat {
        let state = self.age.state;
        if self.age.wear > 0.0 {
            self.bend();
        }
        let windows = self.windows();
        match state {
            State::Standing => {}
            State::Ruined => self.ruin(),
            State::Abandoned => {
                self.holes(0.20);
                self.board(&windows);
                self.rubble(&self.feet(), if self.solid() { 0 } else { 16 }, false);
            }
            State::Burnt => {
                self.holes(0.55);
                self.soot(&windows);
                self.rubble(&self.feet(), if self.solid() { 0 } else { 10 }, false);
            }
        }
        if self.age.ivy > 0.0 {
            self.ivy();
        }
        self.finish(f)
    }

    /// How high `p` is over the ground it stands on.
    fn up(&self, p: DVec3) -> f64 {
        self.span.map_or(p.z, |s| f64::from((s.up)(p.as_vec3().to_array())))
    }

    fn mesh(&mut self, texture: &str, kind: Kind) -> usize {
        let hint = u32::from(kind == Kind::Plain);
        self.meshes.iter().position(|m| m.texture == texture && m.kind == kind && m.hint == hint).unwrap_or_else(|| {
            self.meshes.push(Mesh { texture: texture.into(), hint, glow: [0.0; 3], kind });
            self.meshes.len() - 1
        })
    }

    fn add(&mut self, mesh: usize, (p, uv, n): Tri, soot: f64) {
        let c = [0, 1, 2].map(|k| Corner {
            p: DVec3::from_array(p[k]),
            uv: DVec2::from_array(uv[k]) / REPEAT,
            n: DVec3::from_array(n[k]).normalize_or_zero(),
            soot,
        });
        self.faces.push(Face { c, mesh, outer: false });
    }

    /// Halves every edge `split` says to, and those it leaves, until none is left. An edge is judged by its ends alone, so two faces
    /// that share one split it alike and no gap opens.
    fn refine(&mut self, split: impl Fn(&Work<'_>, usize, DVec3, DVec3) -> bool) {
        let mut todo = std::mem::take(&mut self.faces);
        let mut done = Vec::with_capacity(todo.len());
        for _ in 0..7 {
            let mut next = Vec::new();
            for f in todo {
                let s = [0, 1, 2].map(|k| {
                    let (a, b) = (f.c[k].p, f.c[(k + 1) % 3].p);
                    // (The same way round from either side.)
                    let (a, b) = if a.to_array() < b.to_array() { (a, b) } else { (b, a) };
                    f.outer && split(self, f.mesh, a, b)
                });
                let m = [0, 1, 2].map(|k| f.c[k].mid(f.c[(k + 1) % 3], 0.5));
                let mut push = |c: [Corner; 3]| next.push(Face { c, ..f });
                match s.iter().filter(|v| **v).count() {
                    0 => done.push(f),
                    3 => {
                        push([f.c[0], m[0], m[2]]);
                        push([m[0], f.c[1], m[1]]);
                        push([m[2], m[1], f.c[2]]);
                        push(m);
                    }
                    1 => {
                        let j = s.iter().position(|v| *v).unwrap_or(0);
                        let k = (j + 2) % 3;
                        push([f.c[j], m[j], f.c[k]]);
                        push([m[j], f.c[(j + 1) % 3], f.c[k]]);
                    }
                    _ => {
                        let j = (s.iter().position(|v| !v).unwrap_or(0) + 1) % 3;
                        let (b, e) = ((j + 1) % 3, (j + 2) % 3);
                        push([f.c[j], m[j], f.c[e]]);
                        push([m[j], f.c[b], m[b]]);
                        push([m[j], m[b], f.c[e]]);
                    }
                }
            }
            todo = next;
            if todo.is_empty() {
                break;
            }
        }
        done.append(&mut todo);
        self.faces = done;
    }

    /// Worn, it leans and has sunk a little (a headstone) or sags (a house): by place alone, so what is on it goes with it.
    fn bend(&mut self) {
        let (wear, high, seed) = (f64::from(self.age.wear), self.high, self.seed);
        let id = self.id;
        let r = |of: &str| id.and(of).random();
        if self.half < STURDY && high < LEANS {
            let by = wear * (0.05 + 0.10 * r("lean")) * (1.0 / self.half.max(0.5)).min(1.2);
            let way = r("way") * std::f64::consts::TAU;
            let axis = dvec3(way.cos(), way.sin(), 0.0);
            let turn = glam::DQuat::from_axis_angle(axis, by) * glam::DQuat::from_rotation_z(wear * (r("turn") - 0.5) * 0.12);
            // (Its raised edge stays in the ground.)
            let sunk = self.half * by.sin() * 0.8 + wear * 0.05 * high * r("sunk");
            for c in self.faces.iter_mut().flat_map(|f| &mut f.c) {
                c.p = turn * c.p - DVec3::Z * sunk;
                c.n = turn * c.n;
            }
            return;
        }
        self.refine(|w, _, a, b| a.distance(b) > 2.4 * w.coarse && a.z.max(b.z) > 0.3 * w.high);
        let lean = 0.018 * wear * dvec2(r("x") - 0.5, r("y") - 0.5) * 2.0;
        for c in self.faces.iter_mut().flat_map(|f| &mut f.c) {
            let k = smooth(0.15 * high, high, c.p.z) * wear;
            let q = c.p.to_array();
            let wave = |s: u32| cloud(seed ^ s, 4.2, q) - 0.5;
            let up = c.p.z.max(0.0);
            c.p += dvec3(0.45 * wave(50) * k + lean.x * up, 0.45 * wave(51) * k + lean.y * up, k * (0.75 * wave(52) - 0.18));
        }
    }

    /// Whether it is one piece with no inside: a headstone, a statue.
    fn solid(&self) -> bool {
        self.half < STURDY
    }

    fn windows(&self) -> Vec<Window> {
        let list: Vec<&Face> =
            self.faces.iter().filter(|f| self.meshes[f.mesh].kind == Kind::Window && f.cross().length() > 1e-6).collect();
        let mut parts: std::collections::BTreeMap<usize, Vec<&Face>> = Default::default();
        for (f, part) in list.iter().zip(joined(&list)) {
            parts.entry(part).or_default().push(f);
        }
        let mut out: Vec<Window> = Vec::new();
        for part in parts.values() {
            let way = part.iter().map(|f| f.cross()).sum::<DVec3>().normalize_or_zero();
            if way.z.abs() > 0.45 || way == DVec3::ZERO {
                continue;
            }
            let wide = DVec3::Z.cross(way).normalize_or_zero();
            let span = |axis: DVec3| {
                let v = part.iter().flat_map(|f| f.c.map(|c| c.p.dot(axis)));
                v.fold([f64::MAX, f64::MIN], |[a, b], v| [a.min(v), b.max(v)])
            };
            let ([x0, x1], [z0, z1], [_, d]) = (span(wide), span(DVec3::Z), span(way));
            let half = [(x1 - x0) / 2.0, (z1 - z0) / 2.0];
            if half[0] < 0.15 || half[1] < 0.2 || half[0] > 2.5 {
                continue;
            }
            let flat = dvec3(way.x, way.y, 0.0).normalize_or_zero();
            let on = d / way.dot(flat).max(0.5);
            let at = wide * (x0 + x1) / 2.0 + flat * on + DVec3::Z * (z0 + z1) / 2.0;
            // (A frame and its panes are one window.)
            if !out.iter().any(|w| w.at.distance(at) < 0.5 * half[0].max(half[1]) && w.out.dot(flat) > 0.8) {
                out.push(Window { at, wide, out: flat, half });
            }
        }
        out
    }

    /// Takes away what of the model's faces `take` picks where `field` (at a corner) is less than 0, and gives what is left there a
    /// thickness (m) and an inside of `inner`. What was taken away.
    fn cut(
        &mut self,
        take: impl Fn(&Work<'_>, &Face) -> bool,
        field: impl Fn(DVec3) -> f64,
        thick: impl Fn(&Work<'_>, &Face) -> (f64, usize),
    ) -> Vec<Face> {
        // Which way each place looks, over all the faces that meet there.
        let mut looks: HashMap<[i64; 3], DVec3> = HashMap::new();
        for f in self.faces.iter().filter(|f| f.outer) {
            let n = f.cross();
            for c in &f.c {
                *looks.entry(spot(c.p)).or_default() += n;
            }
        }
        let (mut kept, mut gone) = (Vec::with_capacity(self.faces.len()), Vec::new());
        for f in std::mem::take(&mut self.faces) {
            if !f.outer || !take(self, &f) {
                kept.push(f);
                continue;
            }
            let v = f.c.map(|c| field(c.p));
            let (depth, inner) = thick(self, &f);
            // Each side of the line as a fan of (corner, the way it looks).
            let upright = self.meshes[f.mesh].kind == Kind::Wall && f.cross().normalize_or_zero().z.abs() < 0.5;
            let look = f.c.map(|c| {
                let l = looks.get(&spot(c.p)).copied().unwrap_or(c.n).normalize_or(c.n);
                // (A wall's inside goes straight in: over a ledge it would be lifted off it.)
                if upright { l.with_z(0.0).normalize_or(l) } else { l }
            });
            let side = |keep: bool| {
                let (mut poly, mut seam) = (Vec::with_capacity(4), Vec::with_capacity(2));
                for k in 0..3 {
                    let j = (k + 1) % 3;
                    let on = |v: f64| (v >= 0.0) == keep;
                    if on(v[k]) {
                        poly.push((f.c[k], look[k]));
                    }
                    if on(v[k]) != on(v[j]) {
                        let t = v[k] / (v[k] - v[j]);
                        let c = (f.c[k].mid(f.c[j], t), look[k].lerp(look[j], t).normalize_or(look[k]));
                        poly.push(c);
                        seam.push(c);
                    }
                }
                (poly, seam)
            };
            let fan = |p: &[(Corner, DVec3)]| (2..p.len()).map(|k| [p[0].0, p[k - 1].0, p[k].0]).collect::<Vec<_>>();
            let (poly, seam) = side(true);
            kept.extend(fan(&poly).into_iter().map(|c| Face { c, ..f }));
            gone.extend(fan(&side(false).0).into_iter().map(|c| Face { c, ..f }));
            if depth > 0.0 {
                let inside: Vec<(Corner, DVec3)> = poly.iter().map(|(c, l)| (Corner { p: c.p - *l * depth, n: -*l, ..*c }, *l)).collect();
                kept.extend(fan(&inside).into_iter().map(|[a, b, c]| Face { c: [a, c, b], mesh: inner, outer: false }));
                if let [(a, la), (b, lb)] = seam[..] {
                    let middle = poly.iter().map(|c| c.0.p).sum::<DVec3>() / poly.len() as f64;
                    let (a1, b1) = (a.p - la * depth, b.p - lb * depth);
                    let wide = a.p.distance(b.p);
                    let mut n = (b.p - a.p).cross(la).normalize_or_zero();
                    let out = (a.p + b.p) / 2.0 - middle;
                    if n.dot(out) < 0.0 {
                        n = -n;
                    }
                    let at = |p: DVec3, u: f64, v: f64| Corner { p, uv: dvec2(u, v) / REPEAT, n, soot: a.soot };
                    let q = [at(a.p, 0.0, 0.0), at(b.p, wide, 0.0), at(b1, wide, depth), at(a1, 0.0, depth)];
                    for t in [[0, 1, 2], [0, 2, 3]] {
                        let mut c = t.map(|k| q[k]);
                        if (c[1].p - c[0].p).cross(c[2].p - c[0].p).dot(n) < 0.0 {
                            c.swap(1, 2);
                        }
                        kept.push(Face { c, mesh: inner, outer: false });
                    }
                }
            }
        }
        self.faces = kept;
        gone
    }

    /// The mesh most of its walls are, for the stones that fall off it; bricks where that is plaster or wood.
    fn stone(&mut self) -> usize {
        let mut area = vec![0.0; self.meshes.len()];
        for f in self.faces.iter().filter(|f| f.outer) {
            area[f.mesh] += f.cross().length();
        }
        let stony = |m: &Mesh| {
            let t = m.texture.to_ascii_lowercase();
            m.kind == Kind::Wall
                && !plastered(&t)
                && !has(&t, &["wood", "plank", "hrdwd", "bark", "colprt", "column", "bridge", "wdwhl", "caravan", "crvn", "tusk", "panel"])
        };
        let all: f64 = area.iter().sum();
        let best = (0..area.len()).filter(|k| stony(&self.meshes[*k])).max_by(|a, b| area[*a].total_cmp(&area[*b]));
        let best = if self.solid() { (0..area.len()).max_by(|a, b| area[*a].total_cmp(&area[*b])) } else { best };
        best.filter(|k| area[*k] > 0.04 * all).unwrap_or_else(|| self.mesh(BRICKS, Kind::Wall))
    }

    fn ruin(&mut self) {
        let (high, seed, size) = (self.high, self.seed, self.size);
        let tall = 0.26 + 0.10 * self.id.and("tall").random();
        // How far under the broken edge a place is: uneven, but nowhere near its top (from 0.55 of its height a ruin's end could
        // keep most of its roof).
        let under = move |p: DVec3| {
            let wide = cloud(seed ^ 80, 5.0 * size, [p.x, p.y, 0.0]);
            let fine = cloud(seed ^ 81, 0.9 * size, p.to_array()) - 0.5;
            high * (tall + 0.30 * (wide - 0.12)) + 1.5 * size * fine - p.z
        };
        let edge = 0.75 * size * self.coarse;
        self.refine(move |_, _, a, b| {
            let near = [a, (a + b) / 2.0, b].map(under);
            a.distance(b) > edge && (near.iter().any(|v| v.abs() < 0.3 * size) || near.iter().any(|v| v.signum() != near[0].signum()))
        });
        let stone = self.stone();
        let wood = self.mesh(RAFTER, Kind::Wall);
        let mut area = vec![0.0; self.meshes.len()];
        for f in &self.faces {
            area[f.mesh] += f.cross().length();
        }
        let all: f64 = area.iter().sum();
        // (A headstone has no inside: its broken top closes over.)
        let solid = self.solid();
        let gone = self.cut(
            |_, _| true,
            under,
            move |w, f| match w.meshes[f.mesh].kind {
                _ if solid => (0.0, stone),
                // (A floor or a ledge that juts out: thin, or it would stand out inside, but not left out, as one looks in from above.)
                _ if f.cross().normalize_or_zero().z < -0.5 => (0.03, stone),
                Kind::Roof => (0.12, wood),
                Kind::Wall if area[f.mesh] > 0.015 * all => (0.35, stone),
                // (A band or a sill: nothing else may stand behind it.)
                Kind::Wall => (0.03, stone),
                _ => (0.0, stone),
            },
        );
        if solid {
            self.close(&gone);
        }
        self.drop_loose();
        // (Where its walls stand, before the stones lie about them: a beam laid from a stone's foot lay outside its walls.)
        let feet = self.feet();
        self.rubble(&feet, if solid { 9 } else { 70 }, true);
        if self.meshes.iter().any(|m| m.kind == Kind::Roof) && !solid {
            self.beams(&feet, wood, 7);
        }
    }

    /// Takes away the pieces that nothing holds up: none of the rest, down to the ground, comes near them. A scrap of roof is held
    /// only by what it is joined to: one that only comes near a broken wall top was left floating over it.
    fn drop_loose(&mut self) {
        const NEAR: f64 = 0.12;
        let all: Vec<&Face> = self.faces.iter().collect();
        let part = joined(&all);
        let roofs: std::collections::HashSet<usize> =
            all.iter().zip(&part).filter(|(f, _)| self.meshes[f.mesh].kind == Kind::Roof).map(|(_, p)| *p).collect();
        let cell = |p: DVec3| (p / NEAR).floor().to_array().map(|v| v as i64);
        let mut cells: HashMap<[i64; 3], std::collections::BTreeSet<usize>> = HashMap::new();
        let mut held = std::collections::BTreeSet::new();
        for (f, part) in all.iter().zip(&part) {
            let [a, b, c] = f.c.map(|c| c.p);
            let n = (a.distance(b).max(b.distance(c)).max(c.distance(a)) / NEAR).ceil().clamp(1.0, 90.0) as usize;
            for i in 0..=n {
                for j in 0..=n - i {
                    let p = a + (b - a) * (i as f64 / n as f64) + (c - a) * (j as f64 / n as f64);
                    cells.entry(cell(p)).or_default().insert(*part);
                }
            }
            if a.z.min(b.z).min(c.z) < 0.1 * self.high {
                held.insert(*part);
            }
        }
        // Which pieces touch, then what the ground holds through them.
        let mut touch: HashMap<usize, std::collections::BTreeSet<usize>> = HashMap::new();
        for (c, here) in &cells {
            for d in 0..27 {
                let Some(there) = cells.get(&[c[0] + d % 3 - 1, c[1] + d / 3 % 3 - 1, c[2] + d / 9 - 1]) else { continue };
                for a in here {
                    touch.entry(*a).or_default().extend(there);
                }
            }
        }
        let mut next: Vec<usize> = held.iter().copied().collect();
        while let Some(a) = next.pop() {
            next.extend(touch.get(&a).into_iter().flatten().copied().filter(|b| !roofs.contains(b) && held.insert(*b)));
        }
        let mut keep = part.iter().map(|p| held.contains(p));
        self.faces.retain(|_| keep.next().unwrap_or(true));
    }

    /// Closes the top of what lost `gone`: a fan over each edge that opened, its texture going on from the face at the edge as if
    /// folded over (elsewhere in the picture may be another thing).
    fn close(&mut self, gone: &[Face]) {
        let cut: std::collections::HashSet<[i64; 3]> = gone.iter().flat_map(|f| f.c.map(|c| spot(c.p))).collect();
        let mut edges: HashMap<([i64; 3], [i64; 3]), (Face, usize)> = HashMap::new();
        for f in self.faces.iter().filter(|f| f.outer) {
            for k in 0..3 {
                let (a, b) = (spot(f.c[k].p), spot(f.c[(k + 1) % 3].p));
                if edges.remove(&(b, a)).is_none() {
                    edges.insert((a, b), (*f, k));
                }
            }
        }
        let mut open: Vec<_> = edges.into_iter().filter(|((a, b), _)| a != b && cut.contains(a) && cut.contains(b)).collect();
        open.sort_by_key(|e| e.0);
        if open.is_empty() {
            return;
        }
        let middle = open.iter().map(|(_, (f, k))| (f.c[*k].p + f.c[(k + 1) % 3].p) / 2.0).sum::<DVec3>() / open.len() as f64;
        for (_, (f, k)) in open {
            let [a, b, c] = [f.c[k], f.c[(k + 1) % 3], f.c[(k + 2) % 3]];
            // The middle in the face's plane, as far from the edge: along it, then into the face.
            let (ab, ac) = (b.p - a.p, c.p - a.p);
            let along = ab.normalize_or_zero();
            let deep = (ac - along * ac.dot(along)).length().max(1e-4);
            let to = middle - a.p;
            let v = (to - along * to.dot(along)).length() / deep;
            let u = (to.dot(along) - v * ac.dot(along)) / ab.length().max(1e-4);
            let uv = a.uv + (b.uv - a.uv) * u + (c.uv - a.uv) * v;
            let n = (a.p - b.p).cross(middle - b.p).normalize_or(DVec3::Z);
            let at = |p: DVec3, uv: DVec2| Corner { p, uv, n: (n + DVec3::Z).normalize_or(DVec3::Z), soot: 0.0 };
            self.faces.push(Face { c: [at(b.p, b.uv), at(a.p, a.uv), at(middle, uv)], mesh: f.mesh, outer: false });
        }
    }

    /// Holes in `share` of its roof, its rafters and laths showing over a dark inside.
    fn holes(&mut self, share: f64) {
        if self.solid() {
            return;
        }
        let named = self.meshes.iter().any(|m| m.kind == Kind::Roof);
        let high = self.high;
        // (No roof by its name: what slopes, high up.)
        let roof = move |w: &Work<'_>, f: &Face| {
            let n = f.cross().normalize_or_zero();
            let kind = w.meshes[f.mesh].kind;
            n.z > 0.2 && f.outer && if named { kind == Kind::Roof } else { kind == Kind::Wall && n.z < 0.97 && f.middle().z > 0.45 * high }
        };
        // Its rims, where nothing falls through.
        let mut rims: HashMap<([i64; 3], [i64; 3]), (DVec3, DVec3)> = HashMap::new();
        for f in self.faces.iter().filter(|f| roof(self, f)) {
            for k in 0..3 {
                let (a, b) = (f.c[k].p, f.c[(k + 1) % 3].p);
                if rims.remove(&(spot(b), spot(a))).is_none() {
                    rims.insert((spot(a), spot(b)), (a, b));
                }
            }
        }
        let mut rims: Vec<(DVec3, DVec3)> = rims.into_values().filter(|(a, b)| a.distance(*b) > 0.02).collect();
        rims.sort_by_key(|(a, b)| (spot(*a), spot(*b)));
        let seed = self.seed;
        let raw = move |p: DVec3| {
            let rim = rims.iter().map(|(a, b)| {
                let along = *b - *a;
                (p - *a - along * ((p - *a).dot(along) / along.length_squared()).clamp(0.0, 1.0)).length_squared()
            });
            let rim = rim.fold(f64::MAX, f64::min).sqrt();
            let q = p.to_array();
            0.72 * cloud(seed ^ 70, 2.6, q) + 0.28 * cloud(seed ^ 71, 0.7, q) + 0.7 * (1.0 - smooth(0.15, 0.85, rim))
        };
        self.refine(|w, m, a, b| a.distance(b) > 1.4 * w.coarse && (!named || w.meshes[m].kind == Kind::Roof) && a.z.min(b.z) > 0.2 * high);
        // Where the line lies that leaves `share` of it open.
        let mut at: Vec<(f64, f64)> = self.faces.iter().filter(|f| roof(self, f)).map(|f| (raw(f.middle()), f.cross().length())).collect();
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        let all: f64 = at.iter().map(|v| v.1).sum();
        let mut sum = 0.0;
        let line = at.iter().find(|v| {
            sum += v.1;
            sum >= share * all
        });
        let Some(line) = line.map(|v| v.0.min(0.85)) else { return };
        let field = |p: DVec3| raw(p) - line;
        self.refine(|w, m, a, b| {
            a.distance(b) > 0.7 * w.coarse
                && (!named || w.meshes[m].kind == Kind::Roof)
                && a.z.min(b.z) > 0.2 * high
                && [a, (a + b) / 2.0, b].map(field).iter().fold(f64::MAX, |x, v| x.min(v.abs())) < 0.07
        });
        let burnt = self.age.state == State::Burnt;
        let wood = self.mesh(RAFTER, Kind::Wall);
        // (The dark reaches in under the edge, so no one looks past it.)
        let mut dark = Vec::new();
        for f in self.faces.iter().filter(|f| roof(self, f) && f.c.iter().any(|c| field(c.p) < 0.16)) {
            dark.push(Face { c: f.c.map(|c| Corner { p: c.p - DVec3::Z * 0.6, soot: 1.0, ..c }), mesh: wood, outer: false });
        }
        let gone = self.cut(roof, field, |_, _| (0.10, wood));
        self.faces.append(&mut dark);
        self.rafters(&gone, wood, if burnt { 0.9 } else { 0.0 });
    }

    /// The rafters and laths under the holes `gone` left.
    fn rafters(&mut self, gone: &[Face], wood: usize, soot: f64) {
        // Each slope of each hole on its own: two roofs side by side have no rafters in common.
        let gone: Vec<&Face> = gone.iter().filter(|f| f.cross().length() > 1e-4).collect();
        let mut slopes: std::collections::BTreeMap<(usize, [i32; 3]), Vec<&Face>> = Default::default();
        for (f, hole) in gone.iter().zip(joined(&gone)) {
            slopes.entry((hole, (f.cross().normalize_or_zero() * 3.0).round().to_array().map(|v| v as i32))).or_default().push(f);
        }
        let wide = self.coarse;
        let mut wooden = Vec::new();
        for (key, slope) in slopes {
            let out = slope.iter().map(|f| f.cross()).sum::<DVec3>().normalize_or_zero();
            let along = DVec3::Z.cross(out);
            if along.length() < 0.25 {
                continue;
            }
            let along = along.normalize();
            let down = along.cross(out);
            let points: Vec<DVec3> = slope.iter().flat_map(|f| [f.c[0].p, f.c[1].p, f.c[2].p, f.middle()]).collect();
            // One way, then the other: the lanes, each a length of wood from the first to the last of the hole in it.
            for (lanes, run, every, near, size, under) in
                [(along, down, 0.62 * wide, 0.32 * wide, [0.11, 0.15], 0.20), (down, along, 0.42 * wide, 0.22 * wide, [0.07, 0.03], 0.11)]
            {
                let id = key!(self.id, "{key:?}{every}|");
                let mut by: std::collections::BTreeMap<i64, Vec<DVec3>> = Default::default();
                for p in &points {
                    let lane = (p.dot(lanes) / every).round();
                    if (p.dot(lanes) - lane * every).abs() < near {
                        by.entry(lane as i64).or_default().push(*p);
                    }
                }
                for (lane, mut on) in by {
                    let id = key!(id, "{lane}");
                    on.sort_by(|a, b| a.dot(run).total_cmp(&b.dot(run)));
                    let (Some(a), Some(b)) = (on.first(), on.last()) else { continue };
                    let long = b.dot(run) - a.dot(run);
                    if long < 0.25 || id.and("there").random() < if size[1] < 0.1 { 0.25 + 0.4 * soot } else { 0.25 * soot } {
                        continue;
                    }
                    // (Some have broken off short.)
                    let broken = if id.and("broken").random() < 0.3 { 0.3 + 0.5 * id.and("at").random() } else { 1.0 };
                    let place = |p: DVec3, x: f64| lanes * (lane as f64 * every) + run * x + out * (p.dot(out) - under);
                    let (x0, x1) = (a.dot(run) - 0.25, b.dot(run) + 0.25);
                    let (from, to) = (place(*a, x0), place(*b, x1));
                    let to = from.lerp(to, broken);
                    let b = Beam {
                        ends: [from.to_array(), to.to_array()],
                        l: lanes.to_array(),
                        size: [size; 2],
                        sides: 4,
                        capped: [false, broken < 1.0],
                    };
                    beam(id, &b, &mut |t| wooden.push(t));
                }
            }
        }
        for t in wooden {
            self.add(wood, t, soot);
        }
    }

    /// Its own faces, for [`hit`].
    fn solids(&self) -> Vec<[DVec3; 3]> {
        self.faces.iter().filter(|f| f.outer).map(|f| [f.c[0].p, f.c[1].p - f.c[0].p, f.c[2].p - f.c[0].p]).collect()
    }

    fn board(&mut self, windows: &[Window]) {
        let whole = self.solids();
        let mesh = self.mesh(BOARD, Kind::Fitting);
        for (k, w) in windows.iter().enumerate() {
            let id = key!(self.id, "board{k}|");
            if id.and("open").random() < 0.12 {
                continue;
            }
            // (Nailed over the wall round it, which may stand out before the glass.)
            let proud = [(-1.0, 0.0), (1.0, 0.0), (-1.0, 0.6), (1.0, 0.6), (-1.0, -0.6), (1.0, -0.6), (0.0, 0.0)].into_iter().filter_map(
                |(x, z)| {
                    let from = w.at + w.wide * x * (w.half[0] + 0.1) + DVec3::Z * z * w.half[1] + w.out * 0.7;
                    hit(&whole, from, -w.out).map(|d| 0.7 - d)
                },
            );
            let proud = proud.fold(0.0, f64::max);
            let mut up = -w.half[1] + 0.12;
            for j in 0.. {
                if up > w.half[1] {
                    break;
                }
                let id = key!(id, "{j}");
                let high = 0.15 + 0.08 * id.and("high").random();
                if id.and("there").random() < 0.85 {
                    let tilt = id.and("tilt").jitter(if id.and("slipped").random() < 0.2 { 0.4 } else { 0.10 });
                    let way = w.wide * tilt.cos() + DVec3::Z * tilt.sin();
                    let at = w.at + DVec3::Z * up + w.wide * id.and("x").jitter(0.08) + w.out * (proud + 0.05 + 0.03 * f64::from(j % 2));
                    let half = w.half[0] + 0.08 + 0.12 * id.and("long").random();
                    let b = Beam {
                        ends: [(at - way * half).to_array(), (at + way * half).to_array()],
                        l: DVec3::Z.to_array(),
                        size: [[high, 0.035]; 2],
                        sides: 4,
                        capped: [true; 2],
                    };
                    let mut tris = Vec::new();
                    beam(id, &b, &mut |t| tris.push(t));
                    for t in tris {
                        self.add(mesh, t, 0.0);
                    }
                }
                up += high + 0.05 + 0.20 * id.and("gap").random();
            }
        }
    }

    /// Soot licked up from its windows, and over its roof and the top of its walls; in patches over a headstone or a statue.
    fn soot(&mut self, windows: &[Window]) {
        let (high, solid, seed) = (self.high, self.solid(), self.seed);
        let by = |p: DVec3| {
            if solid {
                return 0.8 * smooth(0.25, 0.7, cloud(seed ^ 90, 0.5, p.to_array()));
            }
            let over = windows.iter().map(|w| {
                let d = p - w.at;
                let (x, z, off) = (d.dot(w.wide).abs(), d.z - 0.4 * w.half[1], d.dot(w.out).abs());
                if off > 0.8 {
                    return 0.0;
                }
                1.25 - z.max(0.0) / 2.4 - (-z).max(0.0) / 0.5 - (x - 0.8 * w.half[0]).max(0.0) / (0.35 + 0.2 * z.max(0.0))
            });
            over.fold(0.0, f64::max).max(0.72 * smooth(0.55 * high, 0.9 * high, p.z)).clamp(0.0, 1.0)
        };
        self.refine(|w, m, a, b| {
            a.distance(b) > if solid { 0.25 } else { 0.8 } && (solid || w.meshes[m].kind == Kind::Wall) && {
                let s = [a, (a + b) / 2.0, b].map(by);
                (s[1] - (s[0] + s[2]) / 2.0).abs() > 0.15
            }
        });
        let kinds: Vec<Kind> = self.meshes.iter().map(|m| m.kind).collect();
        for f in &mut self.faces {
            for c in &mut f.c {
                let own = match kinds[f.mesh] {
                    Kind::Roof => 0.75,
                    Kind::Window => 1.0,
                    _ => 0.0,
                };
                c.soot = c.soot.max(own).max(by(c.p));
            }
        }
    }

    /// The feet of its walls: each stretch's ends and how long it is.
    fn feet(&self) -> Vec<(DVec3, DVec3, f64)> {
        let mut out = Vec::new();
        for f in self.faces.iter().filter(|f| f.outer && self.meshes[f.mesh].kind != Kind::Plain) {
            let n = f.cross().normalize_or_zero();
            if n.z.abs() > 0.45 {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (f.c[k].p, f.c[(k + 1) % 3].p);
                let long = a.distance(b);
                if a.z < 0.35 * self.size && b.z < 0.35 * self.size && long > 0.05 {
                    out.push((a, b, long));
                }
            }
        }
        out
    }

    /// Somewhere along those feet, by a number from 0 to 1, and the way out from its middle there (a face's edge alone doesn't
    /// say which way is out: a beam laid inwards by it lay outside, over the ground falling away from a levelled pad).
    fn foot(feet: &[(DVec3, DVec3, f64)], r: f64) -> Option<(DVec3, DVec3)> {
        let (lo, hi) = feet.iter().fold((DVec3::MAX, DVec3::MIN), |(lo, hi), (a, b, _)| (lo.min(a.min(*b)), hi.max(a.max(*b))));
        let middle = (lo + hi) / 2.0;
        let mut left = r * feet.iter().map(|f| f.2).sum::<f64>();
        for (a, b, long) in feet {
            if left <= *long {
                let at = a.lerp(*b, left / long);
                let out = (*b - *a).cross(DVec3::Z).normalize_or_zero();
                return Some((at, if out.dot(at - middle) < 0.0 { -out } else { out }));
            }
            left -= long;
        }
        None
    }

    /// `n` stones off its walls, lying about their feet; `within`: inside them too.
    fn rubble(&mut self, feet: &[(DVec3, DVec3, f64)], n: usize, within: bool) {
        let mesh = self.stone();
        let size = self.size;
        let mut tris = Vec::new();
        for k in 0..n {
            let id = key!(self.id, "stone{k}|");
            let Some((at, out)) = Self::foot(feet, id.and("s").random()) else { return };
            let side = if within && id.and("in").random() < 0.45 { -1.0 } else { 1.0 };
            let off = 0.12 + 1.5 * id.and("off").random().powi(2) + if side < 0.0 { 0.35 } else { 0.0 };
            let at = at + out * side * off * size;
            let turn = id.and("turn").random() * std::f64::consts::TAU;
            let big = size * (0.24 + 0.30 * id.and("size").random()) * (1.15 - 0.3 * off).max(0.6);
            let b = Boulder {
                at: [at.x, at.y],
                t: [turn.cos(), turn.sin()],
                foot: -0.09 - 0.15 * big,
                long: big * (1.0 + 0.5 * id.and("long").random()),
                deep: big * 0.42,
                high: big * (0.45 + 0.35 * id.and("high").random()),
                lean: [id.and("tip").jitter(0.3), id.and("lean").jitter(0.3)],
                sides: 5,
            };
            boulder(id, &b, &mut |_, t| tris.push(t));
        }
        for t in tris {
            self.add(mesh, t, 0.0);
        }
    }

    /// Roof beams that came down, one end on the ground within its walls.
    fn beams(&mut self, feet: &[(DVec3, DVec3, f64)], wood: usize, n: usize) {
        // (Turned, one from near a corner ran out through the next wall: both ends within its walls.)
        let (lo, hi) = feet.iter().fold((DVec3::MAX, DVec3::MIN), |(lo, hi), (a, b, _)| (lo.min(a.min(*b)), hi.max(a.max(*b))));
        let inside = |v: f64, lo: f64, hi: f64| if hi - lo > 0.6 { v.clamp(lo + 0.3, hi - 0.3) } else { v };
        let room = |o: f64, w: f64, lo: f64, hi: f64| {
            if w > 1e-6 {
                (hi - 0.3 - o) / w
            } else if w < -1e-6 {
                (lo + 0.3 - o) / w
            } else {
                f64::MAX
            }
        };
        let mut tris = Vec::new();
        for k in 0..n {
            let id = key!(self.id, "beam{k}|");
            let Some((at, out)) = Self::foot(feet, id.and("s").random()) else { return };
            let long = (0.5 + 0.4 * id.and("long").random()) * self.half.min(5.0);
            let turn = id.and("turn").jitter(0.9);
            let way = glam::DQuat::from_rotation_z(turn) * -out;
            let from = at + way * 0.5 + DVec3::Z * (0.08 + 0.3 * id.and("up").random());
            let from = dvec3(inside(from.x, lo.x, hi.x), inside(from.y, lo.y, hi.y), from.z);
            // (Turned towards a wall close by, it lies the other way along it.)
            let way = dvec3(
                if room(from.x, way.x, lo.x, hi.x) < long / 2.0 { -way.x } else { way.x },
                if room(from.y, way.y, lo.y, hi.y) < long / 2.0 { -way.y } else { way.y },
                0.0,
            );
            let long = long.min(room(from.x, way.x, lo.x, hi.x)).min(room(from.y, way.y, lo.y, hi.y)).max(0.3);
            let to = dvec3(from.x + way.x * long, from.y + way.y * long, 0.05);
            let b = Beam {
                ends: [from.to_array(), to.to_array()],
                l: way.cross(DVec3::Z).to_array(),
                size: [[0.16, 0.18]; 2],
                sides: 4,
                capped: [true; 2],
            };
            beam(id, &b, &mut |t| tris.push(t));
        }
        for t in tris {
            self.add(wood, t, 0.0);
        }
    }

    /// Ivy, rooted here and there at its feet and grown up over it, round its windows and doors.
    fn ivy(&mut self) {
        let (amount, size, seed) = (f64::from(self.age.ivy), self.size, self.seed);
        let every = 0.27 * size;
        // Places on its outer faces, about `every` apart.
        let (mut at, mut grid): (Vec<(DVec3, DVec3)>, HashMap<[i64; 3], Vec<usize>>) = Default::default();
        let cell = |p: DVec3, by: f64| (p / by).floor().to_array().map(|v| v as i64);
        let around = |c: [i64; 3]| (0..27).map(move |k| [c[0] + k % 3 - 1, c[1] + k / 3 % 3 - 1, c[2] + k / 9 - 1]);
        let growable: Vec<Face> =
            self.faces.iter().filter(|f| f.outer && matches!(self.meshes[f.mesh].kind, Kind::Wall | Kind::Roof)).copied().collect();
        let shut: Vec<Face> = self
            .faces
            .iter()
            .filter(|f| {
                f.outer && (self.meshes[f.mesh].kind == Kind::Window || has(&self.meshes[f.mesh].texture, &["door", "black", "grad"]))
            })
            .copied()
            .collect();
        let mut owed = 0.0;
        for (k, f) in growable.iter().enumerate() {
            let n = f.cross();
            let area = n.length() / 2.0;
            let n = n.normalize_or_zero();
            if n.z < -0.9 {
                continue;
            }
            owed += area / (every * every) * 3.0;
            let mut j = 0;
            while owed >= 1.0 {
                owed -= 1.0;
                j += 1;
                let id = key!(self.id, "leaf{k}|{j}");
                let (r, t) = (id.and("r").random().sqrt(), id.and("t").random());
                let p = f.c[0].p * (1.0 - r) + f.c[1].p * (r * (1.0 - t)) + f.c[2].p * (r * t);
                let c = cell(p, every);
                if self.up(p) < -0.1
                    || self.span.is_some_and(|s| !(s.grows)(p.as_vec3().to_array(), n.as_vec3().to_array()))
                    || around(c).filter_map(|c| grid.get(&c)).flatten().any(|o| at[*o].0.distance_squared(p) < every * every)
                {
                    continue;
                }
                grid.entry(c).or_default().push(at.len());
                at.push((p, n));
            }
        }
        // Not over a window or a doorway, nor inside: nothing stands close before it.
        let apart = |p: DVec3, f: &Face| {
            // (A face's nearest place, near enough: it is small, or flat and square.)
            let n = f.cross().normalize_or_zero();
            let q = p - n * (p - f.c[0].p).dot(n);
            let inside = (0..3).all(|k| (f.c[(k + 1) % 3].p - f.c[k].p).cross(q - f.c[k].p).dot(n) >= 0.0);
            if inside {
                return p.distance(q);
            }
            let edge = |k: usize| {
                let (a, d) = (f.c[k].p, f.c[(k + 1) % 3].p - f.c[k].p);
                (p - a - d * ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0)).length()
            };
            (0..3).map(edge).fold(f64::MAX, f64::min)
        };
        let whole = self.solids();
        let covered = |p: DVec3, d: DVec3| hit(&whole, p + d * 0.03, d).is_some_and(|w| w < 0.6);
        let open: Vec<bool> = at.iter().map(|(p, n)| !shut.iter().any(|f| apart(*p, f) < 0.20 * size) && !covered(*p, *n)).collect();
        // How far it has to grow to each: slow in places, so it climbs in tongues with bare wall between.
        let slow: Vec<f64> = at
            .iter()
            .map(|(p, _)| {
                0.35 + 16.0 * cloud(seed ^ 91, 1.7 * size, p.to_array()).powi(4) + 1.2 * cloud(seed ^ 92, 0.5 * size, p.to_array())
            })
            .collect();
        let mut far = vec![f64::MAX; at.len()];
        let mut next = BinaryHeap::new();
        // (By a whole number: f64 has no order of its own.)
        let step = |d: f64| std::cmp::Reverse((d * 1e4) as u64);
        for (k, (p, _)) in at.iter().enumerate() {
            let root = self.span.map_or(p.z < 0.45 * size, |s| (s.roots)(p.as_vec3().to_array()));
            if open[k] && root && cloud(seed ^ 93, 1.9 * size, [p.x, p.y, 0.0]) > 0.74 - 0.42 * amount {
                far[k] = 0.0;
                next.push((step(0.0), k));
            }
        }
        let reach = amount * (self.high * 1.1 + 0.5);
        let link = every * 2.1;
        let mut near: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
        for (k, (p, _)) in at.iter().enumerate().filter(|(k, _)| open[*k]) {
            near.entry(cell(*p, link)).or_default().push(k);
        }
        while let Some((d, k)) = next.pop() {
            if d != step(far[k]) || far[k] > reach {
                continue;
            }
            for j in around(cell(at[k].0, link)).filter_map(|c| near.get(&c)).flatten().copied() {
                let d = at[j].0 - at[k].0;
                let long = d.length();
                if long > link || long == 0.0 {
                    continue;
                }
                let to = far[k] + long * slow[j] * (1.35 - 0.45 * d.z / long) * if at[j].1.z > 0.4 { 1.6 } else { 1.0 };
                if to < far[j] {
                    far[j] = to;
                    next.push((step(to), j));
                }
            }
        }
        let leaves = IVY.map(|(t, _)| t).map(|t| self.mesh(t, Kind::Plain));
        let mut tris = Vec::new();
        for (k, (p, n)) in at.iter().enumerate().filter(|(k, _)| far[*k] < reach) {
            let id = key!(self.id, "spray{k}|");
            let old = smooth(0.0, 1.6 * size, reach - far[k]);
            // (Never a carpet: the wall shows through where it grows thin.)
            let thin = 0.7 * cloud(seed ^ 94, 0.9 * size, p.to_array()) + 0.3 * id.and("thin").random();
            if thin > 0.44 + 0.30 * amount * old + 0.12 * amount {
                continue;
            }
            let out = (*n + DVec3::Z * 0.1).normalize();
            let wide = DVec3::Z.cross(out).normalize_or(DVec3::X);
            let spray = Spray {
                at: (*p + out * (0.03 + 0.07 * id.and("off").random()) * size).to_array(),
                out: out.to_array(),
                wide: wide.to_array(),
                half: size * (0.17 + 0.09 * old) * (1.0 + id.and("size").jitter(0.2)),
                strand: id.and("strand").random() < 0.75 - 0.65 * old,
                back: false,
            };
            lay(id, &spray, &mut |t, tri| tris.push((leaves[t], tri)));
        }
        for (mesh, t) in tris {
            self.add(mesh, t, 0.0);
        }
    }

    /// The model `f` with the faces it has now, sorted by mesh, and what the shader draws them by.
    fn finish(self, f: &Flat) -> Flat {
        let mut out = Flat { decal: f.decal.clone(), effects: f.effects.clone(), ..Flat::default() };
        out.mesh.footprint.clone_from(&f.mesh.footprint);
        (out.mesh.min, out.mesh.max) = ([f32::MAX; 3], [f32::MIN; 3]);
        if self.age.state != State::Standing {
            out.effects.clear();
        }
        let glows = self.meshes.iter().any(|m| m.glow != [0.0; 3]);
        let mut by: Vec<Vec<&Face>> = vec![Vec::new(); self.meshes.len()];
        for f in &self.faces {
            by[f.mesh].push(f);
        }
        let mm = |v: f64| ((v * 1e3).round() / 1e3) as f32 + 0.0;
        for (m, faces) in self.meshes.iter().zip(by).filter(|(_, f)| !f.is_empty()) {
            let burnt = self.age.state == State::Burnt && m.kind == Kind::Window;
            let drawn = m.kind != Kind::Plain && (m.kind != Kind::Window || self.age.wear > 0.0 || burnt);
            let moss = if matches!(m.kind, Kind::Wall | Kind::Roof) { self.age.moss } else { 0.0 };
            let plaster = plastered(&m.texture) && m.texture != BRICKS;
            out.mesh.groups.push((m.texture.clone(), out.mesh.positions.len() / 3, faces.len()));
            out.mesh.transparency.push(m.hint);
            out.tones.push(if drawn { AGED } else { 0 });
            if glows {
                out.glow.push(m.glow);
            }
            for c in faces.iter().flat_map(|f| &f.c) {
                let p = c.p.to_array().map(mm);
                for k in 0..3 {
                    out.mesh.min[k] = out.mesh.min[k].min(p[k]);
                    out.mesh.max[k] = out.mesh.max[k].max(p[k]);
                }
                out.mesh.positions.push(p);
                out.mesh.uvs.push([mm(c.uv.x), mm(c.uv.y)]);
                out.normals.push(c.n.to_array().map(mm));
                let less = self.span.map_or(1.0, |s| (s.moss)(p, c.n.as_vec3().to_array()));
                out.moss.push(if drawn { moss * less } else { 0.0 });
                out.soil.push(if drawn { [pack(self.age.wear, plaster, self.seed, c.soot), mm(self.up(c.p))] } else { [0.0; 2] });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A house 6 by 8 m and 7 m high: plaster walls, a window in the south one, a pitched roof.
    fn house() -> Arc<Flat> {
        let mut f = Flat::default();
        let (w, d, h, r) = (3.0, 4.0, 4.0, 7.0);
        let mut group = |texture: &str, tris: &[[[f32; 3]; 3]]| {
            f.mesh.groups.push((texture.into(), f.mesh.positions.len() / 3, tris.len()));
            f.mesh.transparency.push(0);
            for t in tris {
                f.mesh.positions.extend(t);
                f.mesh.uvs.extend(t.map(|p| [p[0] + p[1], p[2]]));
            }
        };
        let quad = |a: [f32; 3], b, c, e| [[a, b, c], [a, c, e]];
        let walls = [
            quad([-w, -d, 0.0], [w, -d, 0.0], [w, -d, h], [-w, -d, h]),
            quad([w, -d, 0.0], [w, d, 0.0], [w, d, h], [w, -d, h]),
            quad([w, d, 0.0], [-w, d, 0.0], [-w, d, h], [w, d, h]),
            quad([-w, d, 0.0], [-w, -d, 0.0], [-w, -d, h], [-w, d, h]),
        ];
        let gables = [[[-w, -d, h], [w, -d, h], [0.0, -d, r]], [[w, d, h], [-w, d, h], [0.0, d, r]]];
        group("tno01_stucco1", &[walls.concat(), gables.to_vec()].concat());
        let y = -d - 0.02;
        group("tno01_window01", &quad([-0.6, y, 1.2], [0.6, y, 1.2], [0.6, y, 2.6], [-0.6, y, 2.6]));
        let slopes = [quad([w, -d, h], [w, d, h], [0.0, d, r], [0.0, -d, r]), quad([-w, d, h], [-w, -d, h], [0.0, -d, r], [0.0, d, r])];
        group("tno01_roof7", &slopes.concat());
        (f.mesh.min, f.mesh.max) = ([-w, y, 0.0], [w, d, r]);
        Arc::new(f)
    }

    fn of(j: &serde_json::Value) -> Age {
        Age::read(j).unwrap()
    }
    fn count(f: &Flat, texture: &str) -> usize {
        f.groups.iter().filter(|g| g.0 == texture).map(|g| g.2).sum()
    }

    #[test]
    fn as_new_is_no_age_and_a_wrong_one_is_kept_in_bounds() {
        for j in [serde_json::Value::Null, serde_json::json!({}), serde_json::json!({ "seed": 4 }), serde_json::json!({ "state": "eaten" })]
        {
            assert_eq!(Age::read(&j), None, "{j}");
        }
        let a = of(&serde_json::json!({ "wear": 7, "moss": -1, "state": "burnt" }));
        assert_eq!((a.wear, a.moss, a.state), (1.0, 0.0, State::Burnt));
    }

    #[test]
    fn every_age_is_a_whole_model_the_same_each_time() {
        let house = house();
        for state in ["standing", "ruined", "abandoned", "burnt"] {
            let age = of(&serde_json::json!({ "wear": 0.8, "moss": 0.5, "ivy": 0.7, "state": state, "seed": 11 }));
            let f = Work::new(&house, age).run(&house);
            let n = f.positions.len();
            assert!(n > house.positions.len() && n < 3 * 9000, "{state}: {} triangles", n / 3);
            assert_eq!([f.uvs.len(), f.normals.len(), f.moss.len(), f.soil.len()], [n; 4]);
            assert_eq!(f.groups.iter().map(|g| 3 * g.2).sum::<usize>(), n);
            assert!(f.tones.len() == f.groups.len() && f.transparency.len() == f.groups.len());
            assert!(f.positions.iter().chain(&f.normals).flatten().chain(f.uvs.iter().flatten()).all(|v| v.is_finite()));
            // It stays about where it stood, and blocks what it did.
            assert!(f.min[0] > -6.0 && f.max[0] < 6.0 && f.max[2] < 8.5 && f.min[2] > -0.6, "{state}: {:?} {:?}", f.min, f.max);
            assert_eq!(f.footprint, house.footprint);
            assert!(count(&f, IVY[0].0) > 40, "{state} has ivy");
            let again = Work::new(&house, age).run(&house);
            assert_eq!(f.positions, again.positions);
        }
    }

    #[test]
    fn a_ruin_has_lost_its_top_and_an_abandoned_house_some_roof() {
        let house = house();
        let make = |state: &str| Work::new(&house, of(&serde_json::json!({ "state": state, "seed": 5 }))).run(&house);
        let area = |f: &Flat, high: f32| {
            let t = f.positions.as_chunks::<3>().0;
            t.iter().filter(|t| t.iter().all(|p| p[2] > high)).count()
        };
        assert_eq!(area(&make("ruined"), 6.6), 0, "no ridge left");
        let abandoned = make("abandoned");
        assert!(count(&abandoned, BOARD) >= 24, "boards over its window");
        assert!(count(&abandoned, RAFTER) > 0, "rafters in its holes");
        // Soot over the window, none on the wall's far foot.
        let burnt = make("burnt");
        let soot = |f: &Flat, near: [f32; 3]| {
            let far = |p: &[f32; 3]| (0..3).map(|k| (p[k] - near[k]).powi(2)).sum::<f32>();
            let k = (0..f.positions.len()).min_by(|a, b| far(&f.positions[*a]).total_cmp(&far(&f.positions[*b]))).unwrap();
            f.soil[k][0] % 2.0 - 0.5
        };
        assert!(soot(&burnt, [0.0, -4.0, 3.0]) > 0.4 && soot(&burnt, [3.0, 4.0, 0.0]) < 0.05);
    }

    /// A ruin is looked into from above: a ledge seen from below only would leave a hole there.
    #[test]
    fn a_ledge_has_an_inside_in_a_ruin() {
        let mut f = (*house()).clone();
        let (a, b, c, d) = ([3.0, -4.0, 1.0], [3.0, 4.0, 1.0], [3.6, 4.0, 1.0], [3.6, -4.0, 1.0]);
        f.mesh.groups.push(("tcn01_brick03".into(), f.mesh.positions.len() / 3, 2));
        f.mesh.transparency.push(0);
        for t in [[a, b, c], [a, c, d]] {
            f.mesh.positions.extend(t);
            f.mesh.uvs.extend(t.map(|p| [p[0], p[1]]));
        }
        let made = Work::new(&f, of(&serde_json::json!({ "state": "ruined", "seed": 5 }))).run(&f);
        let up = |t: &[[f32; 3]; 3]| {
            let [a, b, c] = t.map(|p| DVec3::from(p.map(f64::from)));
            let flat = t.iter().all(|p| p[0] > 2.9 && (p[2] - 1.0).abs() < 0.1);
            if flat { (b - a).cross(c - a).z.max(0.0) / 2.0 } else { 0.0 }
        };
        let area: f64 = made.positions.as_chunks::<3>().0.iter().map(up).sum();
        assert!(area > 4.0, "{area} m² of the ledge's 4.8 faces up");
    }

    #[test]
    fn no_edge_opens_where_a_wall_is_split_and_sags() {
        let house = house();
        let f = Work::new(&house, of(&serde_json::json!({ "wear": 1, "seed": 2 }))).run(&house);
        // Every edge under the eaves' corners is shared: each has its other way round, but the foot's and the open eaves'.
        let at = |p: [f32; 3]| p.map(|v| (v * 100.0).round() as i32);
        let mut edges: HashMap<([i32; 3], [i32; 3]), i32> = HashMap::new();
        for t in f.positions.as_chunks::<3>().0 {
            for k in 0..3 {
                *edges.entry((at(t[k]), at(t[(k + 1) % 3]))).or_default() += 1;
            }
        }
        let open =
            edges.keys().filter(|(a, b)| !edges.contains_key(&(*b, *a)) && a[2] > 5 && b[2] > 5 && a[1] > -398 && b[1] > -398).count();
        assert_eq!(open, 0);
    }

    #[test]
    fn a_headstone_leans_and_stays_in_the_ground() {
        let mut f = Flat::default();
        let (w, d, h) = (0.4f32, 0.1, 1.2);
        let ring = [[-w, -d], [w, -d], [w, d], [-w, d]];
        for k in 0..4 {
            let ([a, b], [c, e]) = (ring[k], ring[(k + 1) % 4]);
            f.mesh.positions.extend([[a, b, 0.0], [c, e, 0.0], [c, e, h], [a, b, 0.0], [c, e, h], [a, b, h]]);
        }
        f.mesh.positions.extend([[-w, -d, h], [w, -d, h], [w, d, h], [-w, -d, h], [w, d, h], [-w, d, h]]);
        f.mesh.uvs = vec![[0.0; 2]; f.mesh.positions.len()];
        f.mesh.groups = vec![("stone".into(), 0, f.mesh.positions.len() / 3)];
        f.mesh.transparency = vec![0];
        (f.mesh.min, f.mesh.max) = ([-w, -d, 0.0], [w, d, h]);
        let f = Arc::new(f);
        let mut leaned = 0;
        for seed in 0..12 {
            let a = Work::new(&f, of(&serde_json::json!({ "wear": 1, "seed": seed }))).run(&f);
            assert_eq!(a.positions.len(), f.positions.len());
            let foot = f.positions.iter().zip(&a.positions).filter(|(p, _)| p[2] == 0.0).map(|(_, q)| q[2]).fold(f32::MIN, f32::max);
            assert!(foot < 0.03, "seed {seed}: its foot is {foot} m up");
            leaned += usize::from(a.max[0] > w + 0.02 || a.min[0] < -w - 0.02 || a.max[1] > d + 0.02 || a.min[1] < -d - 0.02);
            // Broken, its top is closed.
            let r = Work::new(&f, of(&serde_json::json!({ "state": "ruined", "seed": seed }))).run(&f);
            assert!(r.max[2] < h && r.max[2] > 0.1, "seed {seed}: {}", r.max[2]);
            let mut open = std::collections::HashSet::new();
            for t in r.positions.as_chunks::<3>().0 {
                let t = t.map(|p| spot(DVec3::from(p.map(f64::from))));
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    if a != b && !open.remove(&(b, a)) {
                        open.insert((a, b));
                    }
                }
            }
            // (a millimetre is rounding)
            open.retain(|(a, b)| a[2].min(b[2]) > 150 && (0..3).any(|k| (a[k] - b[k]).abs() > 1));
            assert!(open.is_empty(), "seed {seed}: nothing beside {open:?}");
        }
        assert!(leaned > 6, "{leaned} of 12 lean");
    }

    #[test]
    fn the_shader_reads_back_what_is_packed() {
        for (wear, plaster, seed, soot) in [(0.0, false, 0, 0.0), (1.0, true, 7, 1.0), (0.3, true, 12, 0.42)] {
            let v = pack(wear, plaster, seed, soot);
            let code = (v * 0.5).floor();
            let rest = code - 22.0 * (code / 22.0).floor();
            assert!((f64::from(v - 2.0 * code) - 0.5 - soot).abs() < 0.011);
            assert_eq!((rest >= 11.0, (code / 22.0).floor() as u32), (plaster, seed % 8));
            assert!((rest - if plaster { 11.0 } else { 0.0 } - wear * 10.0).abs() < 0.01);
        }
    }

    #[test]
    fn what_it_adds_is_in_the_game() {
        let Ok(game) = crate::models::game() else { return };
        // (a test machine's stand-in game has no textures)
        if game.resman.get_named(crate::wall::MOSS, mg_core::ResType::DDS).is_err()
            && game.resman.get_named(crate::wall::MOSS, mg_core::ResType::TGA).is_err()
        {
            return;
        }
        for t in [BRICKS, BOARD, RAFTER, crate::wall::MOSS] {
            assert!(crate::generator::shadeable(game, t), "{t}");
        }
    }

    /// A roof lying on its walls but not joined to them (a building cut from tiles: each its own mesh) is held by nothing once its
    /// walls are broken under it: no scrap of it is left floating over their tops.
    #[test]
    fn a_ruin_leaves_no_roof_floating_over_its_walls() {
        let mut f = (*house()).clone();
        let roof = f.mesh.groups.iter().find(|g| g.0 == "tno01_roof7").map(|g| (g.1, g.2)).unwrap();
        for p in &mut f.mesh.positions[3 * roof.0..3 * (roof.0 + roof.1)] {
            p[2] += 0.05;
        }
        let f = Arc::new(f);
        for seed in 0..12 {
            let made = Work::new(&f, of(&serde_json::json!({ "state": "ruined", "seed": seed }))).run(&f);
            assert_eq!(count(&made, "tno01_roof7"), 0, "seed {seed}");
        }
    }

    /// The beams that came down lie within its walls, not out over the ground beyond them.
    #[test]
    fn fallen_beams_lie_within_the_walls() {
        let f = house();
        for seed in 0..12 {
            let made = Work::new(&f, of(&serde_json::json!({ "state": "ruined", "seed": seed }))).run(&f);
            let g = made.mesh.groups.iter().find(|g| g.0 == RAFTER).unwrap();
            for p in &made.mesh.positions[3 * g.1..3 * (g.1 + g.2)] {
                if p[2] < 0.3 {
                    assert!(p[0].abs() < 3.1 && p[1].abs() < 4.1, "seed {seed}: {p:?}");
                }
            }
        }
    }
}
