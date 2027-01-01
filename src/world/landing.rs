// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where somebody arrives who takes a changed exit: a door or waypoint that is there, or a new waypoint on ground they can walk away
//! from. And the whole change: the exit, and the way back.

use std::collections::{BTreeMap, HashSet, VecDeque};

use anyhow::{Context, Result};
use nwn_bake::area::FloorFile;
use nwn_bake::area::floor::{FLOOR_UNIT, sample_metres};
use nwn_bake::module_info::Info;
use serde::{Deserialize, Serialize};

use super::exits::{Arrival, Change, apart};
use super::file::World;
use super::spots::Spot;

/// The samples (0.625 m apart) a landing must be joined to: about 47 square metres, so nobody arrives in a sealed corner.
const ROOM: usize = 120;
/// Metres a landing keeps from a transition's edge, so nobody arrives in it or beside it by a step.
const CLEAR: f64 = 1.2;
/// How far from the spot asked for a landing may go, in metres.
const FAR: f64 = 4.0;
/// How far from a transition the way back to it may land, in metres.
const FAR_BACK: f64 = 9.0;
/// A waypoint this close to a transition is where its way back lands, in metres.
const BESIDE: f64 = 12.0;
/// Within this of an area's edge one arrives facing away from it, in metres.
const EDGE: f64 = 15.0;
/// The room kept round a captain or portal, in metres.
const ELBOWS: f64 = 2.2;
/// The most letters of an area's name in a new tag: a tag has 32.
const TAG: usize = 24;

/// A door, waypoint or transition of an area, by its place in the list of its kind.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Named {
    /// `door`, `waypoint` or `trigger`.
    pub kind: String,
    /// Its place in the list.
    pub n: usize,
}

/// Where to arrive.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Land {
    /// At a door or a waypoint.
    There(Named),
    /// On the ground, in metres.
    Ground {
        /// Where.
        at: [f64; 2],
    },
}

/// What the page asks for.
#[derive(Clone, Debug, Deserialize)]
pub struct Lead {
    /// The area the exit is in.
    pub area: String,
    /// The exit.
    #[serde(flatten)]
    pub exit: Named,
    /// The area it should lead to.
    pub into: String,
    /// Where one arrives there.
    pub land: Land,
    /// The exit there that should lead back.
    pub back: Option<Named>,
}

/// An area, for [`lead`].
pub struct Ground {
    /// Its doors, waypoints and transitions.
    pub spots: Vec<Spot>,
    /// Its ground. Read only when a new waypoint is needed: it can take some seconds.
    pub floor: Box<dyn Fn() -> Result<FloorFile>>,
}

/// How often each tag is in the module (in lower case), with the waypoints `made`: the area and the tag of each.
pub fn tags(info: &Info, made: &[(String, String)]) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let mut have = HashSet::new();
    for a in &info.areas {
        for e in &a.ends {
            *out.entry(e.tag.to_ascii_lowercase()).or_default() += 1;
            have.insert((a.resref.as_str(), e.tag.as_str()));
        }
    }
    for (area, tag) in made {
        if have.insert((area, tag)) {
            *out.entry(tag.to_ascii_lowercase()).or_default() += 1;
        }
    }
    out
}

/// `world`'s exits with the one `ask` names made to lead where it says, and the way back with it when it asks for one. `area` gives each
/// of the two areas.
pub fn lead(info: &Info, world: &World, ask: &Lead, area: &dyn Fn(&str) -> Result<Ground>) -> Result<Vec<Change>> {
    let size = |r: &str| {
        let a = info.areas.iter().find(|a| a.resref == r).context("that area is not in the module")?;
        Ok::<_, anyhow::Error>(a.tiles.map(|t| t as f64 * 10.0))
    };
    let (here, there) = (size(&ask.area)?, size(&ask.into)?);
    let (from, into) = (area(&ask.area)?, area(&ask.into)?);
    let exit = |g: &Ground, e: &Named| {
        let found = g.spots.iter().find(|s| s.kind == e.kind && s.n == e.n && s.kind != "waypoint").cloned();
        found.context("that exit is not there any more")
    };
    let stand = |r: &str| world.people_in(r).collect::<Vec<_>>();
    let mut world = world.clone();
    let mut add = |r: &str, s: &Spot, to: &str, land: &dyn Fn(&BTreeMap<String, usize>) -> Result<Landing>| {
        world.exits.retain(|c| !(c.area == r && c.kind == s.kind && c.n == s.n));
        let l = land(&tags(info, &world.made()))?;
        world.exits.push(Change {
            area: r.into(),
            kind: s.kind.into(),
            n: s.n,
            tag: s.tag.clone(),
            at: s.at,
            into: to.into(),
            to: l.to,
            target: l.target.into(),
            lands: l.lands,
            new: l.new,
            rest: serde_json::Map::new(),
        });
        anyhow::Ok(())
    };
    let src = exit(&from, &ask.exit)?;
    add(&ask.area, &src, &ask.into, &|used| landing(&ask.into, there, &into, &ask.land, FAR, used, &stand(&ask.into)))?;
    if let Some(back) = &ask.back {
        let s = exit(&into, back)?;
        add(&ask.into, &s, &ask.area, &|used| {
            let away = |o: &Spot| (o.at[0] - src.at[0]).hypot(o.at[1] - src.at[1]);
            let beside = from.spots.iter().filter(|o| o.kind == "waypoint" && alone(used, &o.tag) && away(o) < BESIDE);
            let land = if src.kind == "door" {
                Land::There(Named { kind: "door".into(), n: src.n })
            } else if let Some(w) = beside.min_by(|a, b| away(a).total_cmp(&away(b))) {
                Land::There(Named { kind: "waypoint".into(), n: w.n })
            } else {
                Land::Ground { at: src.at }
            };
            landing(&ask.area, here, &from, &land, FAR_BACK, used, &stand(&ask.area)).context("the way back")
        })?;
    }
    Ok(world.exits)
}

/// Whether one thing has the tag `tag`, and so an exit can lead to it.
pub fn alone(used: &BTreeMap<String, usize>, tag: &str) -> bool {
    !tag.is_empty() && used.get(&tag.to_ascii_lowercase()) == Some(&1)
}

/// Where one arrives.
pub struct Landing {
    /// The tag it has.
    pub to: String,
    /// What has it: `door` or `waypoint`.
    pub target: &'static str,
    /// Where, in metres.
    pub lands: [f64; 2],
    /// The waypoint to add, when there is none that will do.
    pub new: Option<Arrival>,
}

/// Where one arrives in area `r`: at the door or waypoint `land` names when its tag is its own, else at a new waypoint there, off
/// everything `beside`.
fn landing(
    r: &str,
    size: [f64; 2],
    g: &Ground,
    land: &Land,
    far: f64,
    used: &BTreeMap<String, usize>,
    beside: &[[f64; 2]],
) -> Result<Landing> {
    let (at, door) = match named(g, land)? {
        Ok(s) if alone(used, &s.tag) => return Ok(Landing { to: s.tag.clone(), target: s.kind, lands: s.at, new: None }),
        Ok(s) => (s.at, Some(s).filter(|s| s.kind == "door")),
        Err(at) => (at, None),
    };
    fresh(r, size, g, at, door, far, used, beside)
}

/// [`landing`] for a script, which sends people to a waypoint: in front of a door, a new one. It keeps clear of everything `beside`.
pub fn waypoint(
    r: &str,
    size: [f64; 2],
    g: &Ground,
    land: &Land,
    far: f64,
    used: &BTreeMap<String, usize>,
    beside: &[[f64; 2]],
) -> Result<Landing> {
    let (at, door) = match named(g, land)? {
        Ok(s) if s.kind == "waypoint" && alone(used, &s.tag) => {
            return Ok(Landing { to: s.tag.clone(), target: s.kind, lands: s.at, new: None });
        }
        Ok(s) => (s.at, Some(s).filter(|s| s.kind == "door")),
        Err(at) => (at, None),
    };
    fresh(r, size, g, at, door, far, used, beside)
}

/// The door or waypoint `land` names, or the spot it is.
fn named<'a>(g: &'a Ground, land: &Land) -> Result<Result<&'a Spot, [f64; 2]>> {
    match land {
        Land::There(e) => {
            let s = g.spots.iter().find(|s| s.kind == e.kind && s.n == e.n && s.kind != "trigger");
            Ok(Ok(s.context("that door or waypoint is not there any more")?))
        }
        Land::Ground { at } => Ok(Err(*at)),
    }
}

/// A new waypoint at `at`, or in front of `door`.
#[expect(clippy::too_many_arguments, reason = "what landing and waypoint have in common")]
fn fresh(
    r: &str,
    size: [f64; 2],
    g: &Ground,
    at: [f64; 2],
    door: Option<&Spot>,
    far: f64,
    used: &BTreeMap<String, usize>,
    beside: &[[f64; 2]],
) -> Result<Landing> {
    let new = arrive(size, g, at, door, far, beside)?;
    let start: String = format!("WP_{r}").chars().take(TAG).collect();
    let tag = (1..).map(|i| format!("{start}_{i}")).find(|t| !used.contains_key(&t.to_ascii_lowercase())).context("no free tag")?;
    Ok(Landing { to: tag, target: "waypoint", lands: new.at, new: Some(new) })
}

/// Where somebody can stand at `at`, or in front of `door`, and which way they face there: into the area.
pub fn arrive(size: [f64; 2], g: &Ground, at: [f64; 2], door: Option<&Spot>, far: f64, beside: &[[f64; 2]]) -> Result<Arrival> {
    anyhow::ensure!((0..2).all(|i| (0.0..=size[i]).contains(&at[i])), "that is outside the area");
    let floor = (g.floor)()?;
    let shapes: Vec<&[[f64; 2]]> = g.spots.iter().filter(|s| s.shape.len() > 2).map(|s| &s.shape[..]).collect();
    let clear = |p: [f64; 2]| shapes.iter().all(|s| off(s, p) >= CLEAR) && beside.iter().all(|q| apart(p, *q) >= ELBOWS);
    let near = |p: [f64; 2], far: f64| stand(&floor, p, far, &clear);
    let found = match door {
        // In front of it, on the side towards the middle of the area when both have ground.
        Some(d) => {
            let middle = |p: &([f64; 2], f64)| (p.0[0] - size[0] / 2.0).hypot(p.0[1] - size[1] / 2.0);
            let sides = [2.0, -2.0].map(|k| near([at[0] + k * d.bearing.sin(), at[1] - k * d.bearing.cos()], 1.5));
            sides.into_iter().flatten().min_by(|a, b| middle(a).total_cmp(&middle(b))).or_else(|| near(at, 5.0))
        }
        None => near(at, far),
    };
    let (at, z) = found.context("nobody can stand there: choose ground that can be walked on, away from walls and transitions")?;
    // (From an edge into the area, else towards its middle.)
    let edges = [(at[0], 0.0), (size[0] - at[0], 180.0), (at[1], 90.0), (size[1] - at[1], 270.0)];
    let (off, inward) = edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).context("an area has edges")?;
    let middle = (size[1] / 2.0 - at[1]).atan2(size[0] / 2.0 - at[0]).to_degrees().round().rem_euclid(360.0);
    Ok(Arrival { at, z, face: if off <= EDGE { inward } else { middle } })
}

/// The closest spot to `p`, at most `far` metres off, that somebody can stand on and walk away from: where, and its height.
fn stand(floor: &FloorFile, p: [f64; 2], far: f64, clear: &dyn Fn([f64; 2]) -> bool) -> Option<([f64; 2], f64)> {
    let (nx, ny) = (floor.nx as i64, floor.ny as i64);
    let open = |i: i64, j: i64| (0..nx).contains(&i) && (0..ny).contains(&j) && floor.open(i as usize, j as usize);
    let metres = |i: i64, j: i64| [f64::from(sample_metres(i as usize, floor.nx)), f64::from(sample_metres(j as usize, floor.ny))];
    let mut close: Vec<(f64, i64, i64)> = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let m = metres(i, j);
            let away = (m[0] - p[0]).hypot(m[1] - p[1]);
            if away <= far && open(i, j) {
                close.push((away, i, j));
            }
        }
    }
    close.sort_by(|a, b| a.0.total_cmp(&b.0));
    let beside = |i: i64, j: i64| [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)];
    let roomy = |i: i64, j: i64| {
        let mut seen = HashSet::from([(i, j)]);
        let mut queue = VecDeque::from([(i, j)]);
        while let Some((i, j)) = queue.pop_front() {
            for (a, b) in beside(i, j) {
                if open(a, b) && seen.insert((a, b)) {
                    queue.push_back((a, b));
                }
            }
            if seen.len() >= ROOM {
                return true;
            }
        }
        false
    };
    let (_, i, j) =
        close.into_iter().find(|&(_, i, j)| beside(i, j).iter().all(|&(a, b)| open(a, b)) && clear(metres(i, j)) && roomy(i, j))?;
    let z = f64::from(floor.heights[floor.index(i as usize, j as usize)]) * f64::from(FLOOR_UNIT);
    Some((metres(i, j).map(|v| (v * 100.0).round() / 100.0), (z * 100.0).round() / 100.0))
}

/// How far `p` is outside the outline `shape`; 0 inside it.
fn off(shape: &[[f64; 2]], [x, y]: [f64; 2]) -> f64 {
    let mut inside = false;
    let mut least = f64::MAX;
    for (i, a) in shape.iter().enumerate() {
        let b = shape[(i + 1) % shape.len()];
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        let long = (b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2);
        let t = if long > 0.0 { (((x - a[0]) * (b[0] - a[0]) + (y - a[1]) * (b[1] - a[1])) / long).clamp(0.0, 1.0) } else { 0.0 };
        least = least.min((a[0] + t * (b[0] - a[0]) - x).hypot(a[1] + t * (b[1] - a[1]) - y));
    }
    if inside { 0.0 } else { least }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::graph::tests::{area, module, pair};

    /// 4 x 4 tiles of open ground at 1.5 m, but for the samples `shut` says.
    fn floor(shut: &dyn Fn(usize, usize) -> bool) -> FloorFile {
        let n = 65;
        let flags = (0..n * n).map(|k| u8::from(!shut(k % n, k / n))).collect();
        FloorFile { per_tile: 16, nx: n, ny: n, heights: vec![150; n * n], flags }
    }

    fn door(n: usize, tag: &str, at: [f64; 2]) -> Spot {
        Spot { kind: "door", n, tag: tag.into(), at, ..Spot::default() }
    }

    fn trigger(n: usize, tag: &str, [x, y]: [f64; 2]) -> Spot {
        let shape = vec![[x - 1.0, y - 5.0], [x + 1.0, y - 5.0], [x + 1.0, y + 5.0], [x - 1.0, y + 5.0]];
        Spot { kind: "trigger", n, tag: tag.into(), at: [x, y], shape, ..Spot::default() }
    }

    fn ask(land: &str, back: bool) -> Lead {
        let back = if back { r#","back":{"kind":"trigger","n":0}"# } else { "" };
        serde_json::from_str(&format!(r#"{{"area":"a","kind":"trigger","n":0,"into":"c","land":{land}{back}}}"#)).unwrap()
    }

    /// a, b and c, where a and b are joined; `spots` of a and of c.
    fn run(ask: &Lead, of_a: Vec<Spot>, of_c: Vec<Spot>, shut: &dyn Fn(usize, usize) -> bool) -> Result<Vec<Change>> {
        let mut areas = pair();
        areas.push(area("c", &[("in_c", [30.0, 30.0]), ("twice", [10.0, 10.0]), ("twice", [12.0, 10.0])], &[]));
        let floor = floor(shut);
        lead(&module(areas), &World::default(), ask, &|r| {
            let floor = floor.clone();
            Ok(Ground { spots: if r == "a" { of_a.clone() } else { of_c.clone() }, floor: Box::new(move || Ok(floor.clone())) })
        })
    }

    fn waypoint(n: usize, tag: &str, at: [f64; 2]) -> Spot {
        Spot { kind: "waypoint", n, tag: tag.into(), at, ..Spot::default() }
    }

    fn of_a() -> Vec<Spot> {
        vec![trigger(0, "to_in_b", [39.0, 20.0])]
    }

    #[test]
    fn a_waypoint_with_a_tag_of_its_own_is_used_and_a_shared_one_gets_a_new_one_beside_it() {
        let of_c = vec![waypoint(0, "in_c", [30.0, 30.0]), waypoint(1, "twice", [10.0, 10.0])];
        let own = run(&ask(r#"{"kind":"waypoint","n":0}"#, false), of_a(), of_c.clone(), &|_, _| false).unwrap();
        assert_eq!((&own[0].to[..], &own[0].target[..], own[0].lands, own[0].new), ("in_c", "waypoint", [30.0, 30.0], None));
        let shared = run(&ask(r#"{"kind":"waypoint","n":1}"#, false), of_a(), of_c, &|_, _| false).unwrap();
        let new = shared[0].new.unwrap();
        assert_eq!((&shared[0].to[..], new.z, new.face), ("WP_c_1", 1.5, 0.0));
        assert!((new.at[0] - 10.0).hypot(new.at[1] - 10.0) < 1.0, "{new:?}");
    }

    #[test]
    fn a_new_arrival_point_keeps_off_transitions_and_ground_nobody_can_leave() {
        let of_c = vec![trigger(0, "out", [2.0, 20.0])];
        let c = run(&ask(r#"{"at":[2,20]}"#, false), of_a(), of_c.clone(), &|_, _| false).unwrap();
        assert!(off(&of_c[0].shape, c[0].lands) >= CLEAR, "{c:?}");
        // A walled-in corner of 5 x 5 samples, and nothing else near.
        let walled = |i: usize, j: usize| i.max(j) == 6 || (i.max(j) > 6 && i.max(j) < 20);
        assert!(run(&ask(r#"{"at":[1.5,1.5]}"#, false), of_a(), vec![], &walled).unwrap_err().to_string().contains("nobody can stand"));
        assert!(run(&ask(r#"{"at":[41,5]}"#, false), of_a(), vec![], &|_, _| false).is_err());
    }

    #[test]
    fn the_way_back_lands_at_the_exit_it_belongs_to() {
        let of_c = vec![trigger(0, "out", [2.0, 20.0])];
        // Its own waypoint beside the transition, where b's exit lands already.
        let near = [of_a(), vec![waypoint(0, "in_a", [37.0, 20.0])]].concat();
        let both = run(&ask(r#"{"at":[6,20]}"#, true), near, of_c.clone(), &|_, _| false).unwrap();
        assert_eq!((both.len(), &both[1].area[..], &both[1].into[..], &both[1].to[..]), (2, "c", "a", "in_a"));
        // None there: a new one, clear of the transition.
        let both = run(&ask(r#"{"at":[6,20]}"#, true), of_a(), of_c, &|_, _| false).unwrap();
        assert_eq!((&both[1].to[..], both[1].new.unwrap().face), ("WP_a_1", 180.0));
        assert!(off(&of_a()[0].shape, both[1].lands) >= CLEAR);
    }

    #[test]
    fn one_arrives_in_front_of_a_door_whose_tag_is_not_its_own() {
        // Its wall runs along y = 30, ground only south of it.
        let c = run(&ask(r#"{"kind":"door","n":0}"#, false), of_a(), vec![door(0, "twice", [20.0, 30.0])], &|_, j| j >= 47).unwrap();
        let at = c[0].lands;
        assert!(at[1] < 29.0 && at[1] > 26.0 && (at[0] - 20.0).abs() < 1.6, "{at:?}");
    }
}
