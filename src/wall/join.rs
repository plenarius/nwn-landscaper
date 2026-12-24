// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where walls meet: one that ends in another's side, or crosses it, is cut off at the other's face, so its courses run up to that
//! wall and no stone of one sticks out of the other. Nothing in the area file says so: it is where their lines are that does.

use super::fit::{self, Line, P2, sub};
use super::{Ground, Style, Tri, Wall, dead, fence, gate, hedge, iron, plinth};

/// How far (m) from the other's middle a wall's end is in it.
const IN: f64 = 0.36;
/// How far (m) from a stretch's end a wall that meets it must be: with less its side would stick out past that end.
const FROM_END: f64 = 0.42;
/// How far (m) behind the other's face the cut is: hidden by its stones.
const BEHIND: f64 = 0.03;
/// How far (m) over the other's height its stones may still reach: what stands higher rests on it, whole.
const OVER: f64 = 0.06;

/// How far (m) the faces of wall `w` are from its middle `up` metres over the ground.
pub(super) fn face_at(w: &Wall, up: f64) -> f64 {
    face(w.style, w.base && up < plinth::HIGH, f64::from(w.height), up)
}

fn face(style: Style, base: bool, height: f64, up: f64) -> f64 {
    match style {
        Style::Iron if base => plinth::face_at(up),
        Style::Rough => super::rough::face_at(up),
        Style::Coursed => {
            let z = (up + fit::CROWN - height).max(0.0);
            if z > fit::BED { fit::BED_THICK / 2.0 } else { fit::FOOT_THICK / 2.0 - fit::LEAN * z }
        }
        Style::Hedge => hedge::face_at(up),
        Style::DeadHedge => dead::HALF,
        Style::Iron => iron::HALF,
        _ => fence::HALF,
    }
}

/// A wall another is cut off by: its stretches between gates (area metres), its height and its style. Of an iron fence
/// on a low wall it is that wall: the fence is left whole, as any other's is.
pub(super) struct Body {
    runs: Vec<Line>,
    height: f64,
    style: Style,
    base: bool,
}

impl Body {
    /// None for a wall that can't be built.
    fn of(w: &Wall) -> Option<Body> {
        let line = w.line();
        if fit::refusal(&line).is_some() {
            return None;
        }
        let (mut runs, _) = gate::cut(&line, &w.gates).ok()?;
        let o = w.points[0].map(f64::from);
        runs.iter_mut().flat_map(|r| &mut r.points).for_each(|p| *p = fit::add(*p, o));
        Some(Body { runs, height: if w.base { plinth::HIGH } else { f64::from(w.height) }, style: w.style, base: w.base })
    }

    /// How far `p` is from its middle; None past its stretches' ends, or within `least` metres of one.
    fn off(&self, p: P2, least: f64) -> Option<f64> {
        let near = |r: &Line| {
            let mut best = (f64::MAX, 0.0);
            for (k, w) in r.points.windows(2).enumerate() {
                let (d, q) = (sub(w[1], w[0]), sub(p, w[0]));
                let t = (q[0] * d[0] + q[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-12);
                let past = !r.closed && ((k == 0 && t < 0.0) || (k + 2 == r.points.len() && t > 1.0));
                let t = t.clamp(0.0, 1.0);
                let far = (q[0] - d[0] * t).hypot(q[1] - d[1] * t);
                if far < best.0 {
                    best = (far, if past { -1.0 } else { r.along[k] + t * (r.along[k + 1] - r.along[k]) });
                }
            }
            (r.closed || (best.1 >= least && r.len - best.1 >= least)).then_some(best.0)
        };
        self.runs.iter().filter_map(near).min_by(f64::total_cmp)
    }

    /// Whether `other`, a wall whose middle runs through `points`, crosses it.
    fn crossed(&self, points: &[P2]) -> bool {
        points.windows(2).any(|w| {
            self.runs.iter().flat_map(|r| r.points.windows(2)).any(|v| {
                let side = |a: P2, b: P2, p: P2| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
                let meet = side(w[0], w[1], v[0]) * side(w[0], w[1], v[1]) <= 0.0 && side(v[0], v[1], w[0]) * side(v[0], v[1], w[1]) <= 0.0;
                meet && self.off(w[0], FROM_END).is_some()
            })
        })
    }

    /// How far inside its faces `p`, `up` metres over the ground, is; less than 0 outside.
    fn inside(&self, p: P2, up: f64) -> f64 {
        // (Leaves hide more of what goes into them.)
        let half = face(self.style, self.base, self.height, up)
            - match self.style {
                Style::Hedge => 0.10,
                Style::DeadHedge => 0.06,
                _ => 0.0,
            };
        self.off(p, 0.0).map_or(-1.0, |far| half - BEHIND - far)
    }

    /// Whether a loose rock with its middle at `p`, `up` metres over the ground, lies in it.
    fn holds(&self, p: P2, up: f64) -> bool {
        up < self.height + OVER && self.inside(p, up.min(self.height)) > -0.10
    }
}

/// `w`'s own ends and whether one of them is in `b`.
fn ends_in(w: &Wall, b: &Body) -> bool {
    let line = w.line();
    let o = w.points[0].map(f64::from);
    !w.closed
        && [line.points[0], line.points[line.points.len() - 1]].iter().any(|p| b.off(fit::add(*p, o), FROM_END).is_some_and(|d| d < IN))
}

/// The walls that `w` is cut off by, of `others` (each with whether it comes after `w` in the area's list): those it ends in, and
/// the earlier ones it crosses. Two that end in each other are cut once, the later by the earlier. Where they are of different
/// stuff the softer gives way: a fence to a hedge, both to stone. Fences leave each other whole: their rails
/// meet. An iron one's low wall is harder than a fence.
pub(super) fn cutters<'a>(w: &Wall, others: impl Iterator<Item = (&'a Wall, bool)>) -> Vec<Body> {
    let reach = |w: &Wall| {
        let line = w.line();
        [0, 1].map(|k| {
            line.points.iter().map(|p| p[k] + f64::from(w.points[0][k])).fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
        })
    };
    let ours = reach(w);
    let near = |o: &Wall| reach(o).iter().zip(&ours).all(|(a, b)| a.0 < b.1 + 1.0 && b.0 < a.1 + 1.0);
    let mut own: Option<Option<Body>> = None;
    others
        .filter(|(o, _)| near(o))
        .filter_map(|(o, later)| {
            let theirs = Body::of(o)?;
            let mine = own.get_or_insert_with(|| Body::of(w)).as_ref()?;
            let (a, b) = (ends_in(w, &theirs), ends_in(o, mine));
            let hard = |w: &Wall| {
                if w.style.fence() { u8::from(w.base) } else { 2 + u8::from(!matches!(w.style, Style::Hedge | Style::DeadHedge)) }
            };
            let crossed = || mine.runs.iter().any(|r| theirs.crossed(&r.points));
            let cut = if hard(o) != hard(w) {
                hard(o) > hard(w) && (a || b || crossed())
            } else if w.style.fence() && !w.base {
                false
            } else if a || b {
                a && !(b && later)
            } else {
                !later && crossed()
            };
            cut.then_some(theirs)
        })
        .collect()
}

/// Where `others` meet `w`, by ending in it or crossing it, in its line's own metres.
pub(super) fn joints<'a>(w: &Wall, others: impl Iterator<Item = &'a Wall>) -> Vec<P2> {
    let line = w.line();
    let o = w.points[0].map(f64::from);
    let mut out = Vec::new();
    for other in others {
        let theirs = other.line();
        let by = [0, 1].map(|k| f64::from(other.points[0][k]) - o[k]);
        let points: Vec<P2> = theirs.points.iter().map(|p| fit::add(*p, by)).collect();
        if !theirs.closed {
            let near = |p: &P2| line.points.iter().any(|q| (p[0] - q[0]).hypot(p[1] - q[1]) < IN + 0.1);
            out.extend([points[0], points[points.len() - 1]].iter().filter(|p| near(p)));
        }
        let mid = |a: P2, b: P2| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        for v in points.windows(2) {
            let m = mid(v[0], v[1]);
            let reach = (v[1][0] - v[0][0]).hypot(v[1][1] - v[0][1]);
            // (Lines this finely cut cross where two of their pieces are nearer than they are long.)
            if line.points.windows(2).any(|u| {
                let n = mid(u[0], u[1]);
                (m[0] - n[0]).hypot(m[1] - n[1]) < (reach + (u[1][0] - u[0][0]).hypot(u[1][1] - u[0][1])) / 2.0 + 1e-6
            }) {
                out.push(m);
            }
        }
    }
    out
}

/// What of triangle `t` (area metres) is outside `bodies`: given to `keep`.
pub(super) fn trim(t: Tri, bodies: &[Body], ground: &Ground<'_>, keep: &mut dyn FnMut(Tri)) {
    let Some((b, rest)) = bodies.split_first() else { return keep(t) };
    let up = t.0.map(|c| ground(c[0] as f32, c[1] as f32).map(|g| c[2] - f64::from(g)));
    let [Some(x), Some(y), Some(z)] = up else { return trim(t, rest, ground, keep) };
    // (A stone that reaches over it stays whole: what of it is inside doesn't show.)
    if [x, y, z].iter().any(|v| *v > b.height + OVER) {
        return trim(t, rest, ground, keep);
    }
    let deep = [(0, x), (1, y), (2, z)].map(|(k, up)| b.inside([t.0[k][0], t.0[k][1]], up));
    if deep.iter().all(|d| *d <= 0.0) {
        return trim(t, rest, ground, keep);
    }
    // Its outline cut where it goes in.
    let mix = |a: usize, b: usize, q: f64| {
        let at = |a: f64, b: f64| a + (b - a) * q;
        ([0, 1, 2].map(|k| at(t.0[a][k], t.0[b][k])), [0, 1].map(|k| at(t.1[a][k], t.1[b][k])), [0, 1, 2].map(|k| at(t.2[a][k], t.2[b][k])))
    };
    let mut left = Vec::new();
    for k in 0..3 {
        let j = (k + 1) % 3;
        if deep[k] <= 0.0 {
            left.push((t.0[k], t.1[k], t.2[k]));
        }
        if (deep[k] <= 0.0) != (deep[j] <= 0.0) {
            left.push(mix(k, j, deep[k] / (deep[k] - deep[j])));
        }
    }
    for k in 1..left.len().saturating_sub(1) {
        let c = [left[0], left[k], left[k + 1]];
        trim((c.map(|c| c.0), c.map(|c| c.1), c.map(|c| c.2)), rest, ground, keep);
    }
}

/// Whether one of `bodies` holds a loose rock at `p`, `up` metres over the ground.
pub(super) fn held(bodies: &[Body], p: P2, up: f64) -> bool {
    bodies.iter().any(|b| b.holds(p, up))
}
