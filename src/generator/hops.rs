// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Routes too long for one click. NWN's tile route search gives up on a way about 20 tiles longer than the straight count of
//! tiles between its ends (a long descent's switchbacks, say), so the walker stops a few metres out, though shorter clicks
//! along the way get there. This finds out which a failed route is: clicks along its shortest walk, each a route the
//! simulator completes, or no way through.

use super::TILE;
use crate::{oracle, seams, sim};

/// How far along the walk each click is tried (m), farthest first.
const TRIES: [f32; 9] = [240.0, 200.0, 160.0, 120.0, 80.0, 40.0, 20.0, 10.0, 5.0];
/// Past this many clicks the route counts as having no way through.
const MAX_HOPS: usize = 24;
/// A click counts as done this close to its point (m), so a player clicks the next one from there, still walking.
const DONE: f32 = 1.5;

/// The point `d` m back from the end of the walk along `path` (its start when it is shorter).
fn back(path: &[(f32, f32)], d: f32) -> (f32, f32) {
    let mut left = d;
    for w in path.windows(2).rev() {
        let (a, b) = (w[0], w[1]);
        let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if l >= left {
            let t = left / l;
            return (b.0 + (a.0 - b.0) * t, b.1 + (a.1 - b.1) * t);
        }
        left -= l;
    }
    path.first().copied().unwrap_or_default()
}

/// The samples of the shortest walk over `ground` from sample `from` to sample `to` (four neighbours, `from` first), None when
/// `ground` doesn't join them.
pub(super) fn walk(ground: &oracle::Reach, from: usize, to: usize) -> Option<Vec<usize>> {
    let (w, h) = (ground.w, ground.h);
    let joined = |k: usize| ground.comp[k] >= 0 && ground.comp[k] == ground.comp[to];
    if !joined(from) {
        return None;
    }
    let next = |k: usize| {
        let (i, j) = (k % w, k / w);
        [(i > 0).then(|| k - 1), (i + 1 < w).then(|| k + 1), (j > 0).then(|| k - w), (j + 1 < h).then(|| k + w)].into_iter().flatten()
    };
    // Breadth first from the goal, so each sample's step towards it is to a neighbour one nearer.
    let mut dist = vec![u32::MAX; w * h];
    dist[to] = 0;
    let mut queue = std::collections::VecDeque::from([to]);
    while let Some(k) = queue.pop_front() {
        if k == from {
            break;
        }
        for q in next(k) {
            if dist[q] == u32::MAX && joined(q) {
                dist[q] = dist[k] + 1;
                queue.push_back(q);
            }
        }
    }
    let mut path = vec![from];
    let mut k = from;
    while k != to {
        k = next(k).find(|&q| dist[q] < dist[k])?;
        path.push(k);
    }
    Some(path)
}

/// The points to click to get from `from` to `to` (area metres), in order and `to` last, each a route the simulator completes;
/// None when none found does. The clicks follow the shortest walk over `ground`, each as far along it as one click gets
/// ([`TRIES`]); the points clicked are on the walkmesh's part that holds `to` and away from tile edges, as the route check's own
/// ends are.
pub(super) fn hops(
    area: &sim::Area,
    ground: &oracle::Reach,
    conn: &seams::Connectivity,
    from: (f32, f32),
    to: (f32, f32),
) -> Option<Vec<(f32, f32)>> {
    let sample = |(x, y): (f32, f32)| {
        let (i, j) = ((x / ground.step).round() as usize, (y / ground.step).round() as usize);
        (i < ground.w && j < ground.h).then(|| j * ground.w + i)
    };
    let path = walk(ground, sample(from)?, sample(to)?)?;
    let goal = conn.component(to.0, to.1)?;
    // The point `k` samples along the walk.
    let point = |k: usize| ((path[k] % ground.w) as f32 * ground.step, (path[k] / ground.w) as f32 * ground.step);
    let off_edge = |c: f32| (0.75..TILE - 0.75).contains(&(c % TILE));
    // Points a click can aim at: off tile edges and on the goal's walkmesh.
    let aim = |k: usize| {
        let (x, y) = point(k);
        off_edge(x) && off_edge(y) && conn.component(x, y) == Some(goal)
    };
    let arrives = |a: (f32, f32), b: (f32, f32)| {
        let r = sim::area::simulate(area, &sim::Query::player(a, b), false);
        (((r.end.0 - b.0).powi(2) + (r.end.1 - b.1).powi(2)).sqrt() < 1.5).then(|| vec![back(&r.waypoints, DONE), r.end])
    };
    clicks(path.len(), ground.step, from, to, point, aim, arrives)
}

/// The clicks along a walk of `samples` samples `step` m apart, from `from` (its first) to `to` (its last): `point` is a
/// sample's place, `aim` whether a click can aim at it, `arrives` where the next click may start after one from a place to
/// another, if it gets there: anywhere from [`DONE`] m short of the point clicked (a walk counts as there, and the player clicks
/// on, still walking) to where the walk ends. Among many placeables a search's cost swings with its start, so a click is kept
/// only if it gets there from each of those places.
fn clicks(
    samples: usize,
    step: f32,
    from: (f32, f32),
    to: (f32, f32),
    point: impl Fn(usize) -> (f32, f32),
    aim: impl Fn(usize) -> bool,
    arrives: impl Fn((f32, f32), (f32, f32)) -> Option<Vec<(f32, f32)>>,
) -> Option<Vec<(f32, f32)>> {
    let last = samples - 1;
    let (mut at, mut here, mut clicked) = (0usize, vec![from], Vec::new());
    while at < last {
        if clicked.len() == MAX_HOPS {
            return None;
        }
        let ahead = |m: f32| (at + (m / step) as usize).min(last);
        // The goal itself first when it is within the farthest try, then points along the walk, each moved back to one a
        // click can aim at.
        let mut tries: Vec<usize> = Vec::new();
        if ahead(TRIES[0]) == last {
            tries.push(last);
        }
        for m in TRIES {
            let mut k = ahead(m);
            while k > at && !aim(k) {
                k -= 1;
            }
            if k > at && k != last && !tries.contains(&k) {
                tries.push(k);
            }
        }
        let from_all = |p: (f32, f32)| {
            let mut next = None;
            for &h in &here {
                let n = arrives(h, p)?;
                next.get_or_insert(n);
            }
            next
        };
        let (k, p, next) =
            tries.into_iter().map(|k| (k, if k == last { to } else { point(k) })).find_map(|(k, p)| from_all(p).map(|n| (k, p, n)))?;
        (at, here) = (k, next);
        clicked.push(p);
    }
    Some(clicked)
}

#[cfg(test)]
mod tests {
    use super::{back, clicks, walk};
    use crate::oracle::Reach;

    /// A U: two 10 m halls joined at their east end by a 4 m passage, a wall between them.
    fn u_bend() -> Reach {
        Reach::new(20.0, 10.0, 0.5, 1.0, |_, _| 0.0, |x, y| (3.0..7.0).contains(&y) && x < 16.0)
    }

    #[test]
    fn the_walk_goes_round_a_wall_and_stays_on_the_ground() {
        let r = u_bend();
        let at = |x: f32, y: f32| (y / 0.5) as usize * r.w + (x / 0.5) as usize;
        let path = walk(&r, at(2.0, 1.0), at(2.0, 9.0)).unwrap();
        assert_eq!((path[0], *path.last().unwrap()), (at(2.0, 1.0), at(2.0, 9.0)));
        assert!(path.iter().all(|&k| r.comp[k] >= 0));
        // Round the end of the wall at x 16 and back: well over the 8 m straight across.
        assert!(path.iter().any(|&k| (k % r.w) as f32 * 0.5 >= 16.0));
        assert!(path.len() as f32 * 0.5 > 30.0);
        // Each step is to a neighbour.
        assert!(path.windows(2).all(|s| s[0].abs_diff(s[1]) == 1 || s[0].abs_diff(s[1]) == r.w));
    }

    #[test]
    fn ground_apart_has_no_walk() {
        let r = Reach::new(20.0, 10.0, 0.5, 1.0, |_, _| 0.0, |_, y| (3.0..7.0).contains(&y));
        let at = |x: f32, y: f32| (y / 0.5) as usize * r.w + (x / 0.5) as usize;
        assert!(walk(&r, at(2.0, 1.0), at(2.0, 9.0)).is_none());
        assert_eq!(walk(&r, at(2.0, 1.0), at(12.0, 2.0)).map(|p| p.len() > 1), Some(true));
    }

    /// A straight 100 m walk in 1 m samples where one click gets 50 m at most: two clicks, the first as far along as a try gets
    /// (40 m, the farthest within reach), the goal last.
    #[test]
    fn the_clicks_are_listed_in_order_with_the_goal_last() {
        let point = |k: usize| (k as f32, 0.0);
        let arrives = |a: (f32, f32), b: (f32, f32)| ((b.0 - a.0).abs() <= 50.0).then(|| vec![b]);
        let got = clicks(101, 1.0, (0.0, 0.0), (100.0, 0.0), point, |_| true, arrives).unwrap();
        assert_eq!(got, vec![(40.0, 0.0), (80.0, 0.0), (100.0, 0.0)]);
        // A point a click can't aim at moves the click back to the nearest one before it.
        let got = clicks(101, 1.0, (0.0, 0.0), (100.0, 0.0), point, |k| k != 40, arrives).unwrap();
        assert_eq!(got[0], (39.0, 0.0));
        // No click gets anywhere: no way through.
        assert_eq!(clicks(101, 1.0, (0.0, 0.0), (100.0, 0.0), point, |_| true, |_, _| None), None);
    }

    /// The next click must get there from anywhere a player clicking on stands: 1.5 m short of the last point, or on it.
    #[test]
    fn the_next_click_gets_there_from_short_of_the_last_point_and_from_it() {
        let point = |k: usize| (k as f32, 0.0);
        let starts = std::cell::RefCell::new(Vec::new());
        let arrives = |a: (f32, f32), b: (f32, f32)| {
            starts.borrow_mut().push(a);
            ((b.0 - a.0).abs() <= 50.0).then(|| vec![(b.0 - 1.5, 0.0), b])
        };
        clicks(101, 1.0, (0.0, 0.0), (100.0, 0.0), point, |_| true, arrives).unwrap();
        // From both places the next click may start: 1.5 m short of the last point and the point itself.
        assert!(starts.borrow().contains(&(38.5, 0.0)) && starts.borrow().contains(&(40.0, 0.0)));
    }

    #[test]
    fn the_next_click_starts_short_of_the_last_point_along_its_walk() {
        // 1.5 m back along the last leg, round a corner, or the start of a walk shorter than that.
        assert_eq!(back(&[(0.0, 0.0), (10.0, 0.0)], 1.5), (8.5, 0.0));
        let p = back(&[(0.0, 0.0), (5.0, 0.0), (5.0, 1.0)], 1.5);
        assert!((p.0 - 4.5).abs() < 1e-6 && p.1.abs() < 1e-6, "{p:?}");
        assert_eq!(back(&[(0.0, 0.0), (1.0, 0.0)], 1.5), (0.0, 0.0));
        assert_eq!(back(&[], 1.5), (0.0, 0.0));
    }
}
