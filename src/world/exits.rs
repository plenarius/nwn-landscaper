// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Changes to where an exit leads (docs/DESIGN-world.md, "Changing how areas join"). They wait in the world file under `exits`; the
//! module is never written. [`apply`] makes them in what the module's files say, so the map shows the module as it will be.

use std::collections::BTreeSet;

use anyhow::Result;
use nwn_bake::module_info::{End, Info, Link, join};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::graph::Graph;
use super::spots::Spot;

/// How far an exit may have moved and still be the same one, in metres, when its place in the list has changed.
pub(super) const NEAR: f64 = 3.0;

/// One exit made to lead somewhere else.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Change {
    /// The area the exit is in.
    pub area: String,
    /// `door` or `trigger`.
    pub kind: String,
    /// Its place in the area's list of its kind when the change was made.
    pub n: usize,
    /// Its tag.
    #[serde(default)]
    pub tag: String,
    /// Where it was, in metres.
    pub at: [f64; 2],
    /// The area it leads to now.
    pub into: String,
    /// The tag it leads to there.
    pub to: String,
    /// What has that tag: `door` or `waypoint`.
    pub target: String,
    /// Where one arrives, in the other area's metres.
    pub lands: [f64; 2],
    /// The waypoint to add there, when the module has none that will do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<Arrival>,
    /// What this program doesn't know.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// A waypoint to add, for people to arrive at.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub struct Arrival {
    /// Where, in metres.
    pub at: [f64; 2],
    /// Its height, in metres.
    pub z: f64,
    /// The way one faces, in degrees anticlockwise from east.
    pub face: f64,
}

/// A change with what came of it, as the page shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Waiting {
    /// The change, as it is in the world file.
    #[serde(flatten)]
    pub change: Change,
    /// The tag the exit leads to in the module; empty when to none.
    pub was: String,
    /// The areas that tag is in.
    pub had: Vec<String>,
    /// Why it no longer fits the module, so it does nothing; None when it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<&'static str>,
    /// The exit's place in the list now.
    #[serde(skip)]
    pub now: usize,
    /// Whether its waypoint has still to be added.
    #[serde(skip)]
    pub made: bool,
}

/// A module with the changes made.
pub struct Applied {
    /// What its files say, and the changes in it.
    pub info: Info,
    /// The changes the module doesn't have yet, in the world file's order.
    pub waiting: Vec<Waiting>,
}

pub(super) fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn flat(v: [f32; 3]) -> [f64; 2] {
    [f64::from(v[0]), f64::from(v[1])]
}

/// Makes `changes` in `info`. `spots` gives an area's doors, waypoints and transitions from its own file: it is asked only for an exit
/// that `info` doesn't have, which is a transition that leads nowhere yet.
pub fn apply(info: &Info, changes: &[Change], spots: &dyn Fn(&str) -> Result<Vec<Spot>>) -> Result<Applied> {
    let mut info = info.clone();
    let mut waiting = Vec::new();
    for c in changes {
        let place = |r: &str| info.areas.iter().position(|a| a.resref == r);
        let mut w = Waiting { change: c.clone(), was: String::new(), had: Vec::new(), stale: None, now: c.n, made: false };
        let (Some(from), Some(into)) = (place(&c.area), place(&c.into)) else {
            w.stale = Some("One of its areas is no longer in the module.");
            waiting.push(w);
            continue;
        };
        let Some(link) = find(&info, from, c, spots)? else {
            w.stale = Some("The exit is gone, or has moved.");
            waiting.push(w);
            continue;
        };
        let arrives = info.areas[into].ends.iter().any(|e| e.tag == c.to);
        if !arrives && c.new.is_none() {
            w.stale = Some("The door or waypoint it should lead to is gone.");
            waiting.push(w);
            continue;
        }
        let target = if c.target == "door" { "door" } else { "waypoint" };
        if arrives && link.linked_to == c.to && link.to_kind == Some(target) {
            continue; // (the module has it by now)
        }
        w.was.clone_from(&link.linked_to);
        w.now = link.n;
        w.made = !arrives;
        if !w.was.is_empty() {
            let homes = info.areas.iter().filter(|a| a.ends.iter().any(|e| e.tag == w.was));
            w.had = homes.map(|a| a.resref.clone()).collect();
        }
        if let Some(new) = c.new.filter(|_| !arrives) {
            let n = info.areas[into].ends.iter().filter(|e| e.kind == "waypoint").count();
            let at = [new.at[0] as f32, new.at[1] as f32, new.z as f32];
            info.areas[into].ends.push(End { kind: "waypoint", n, tag: c.to.clone(), at });
        }
        let links = &mut info.areas[from].links;
        let link = Link { linked_to: c.to.clone(), to_kind: Some(target), ..link };
        match links.iter_mut().find(|l| l.kind == link.kind && l.n == link.n) {
            Some(l) => *l = link,
            None => links.push(link),
        }
        waiting.push(w);
    }
    if !waiting.is_empty() {
        join(&mut info.areas);
    }
    Ok(Applied { info, waiting })
}

/// The exit `c` is about: the one in its place with its tag, else one with its tag close to where it was.
fn find(info: &Info, area: usize, c: &Change, spots: &dyn Fn(&str) -> Result<Vec<Spot>>) -> Result<Option<Link>> {
    let a = &info.areas[area];
    let loose = |kind, n, tag: &str, at| Link {
        kind,
        n,
        tag: tag.to_string(),
        name: None,
        at,
        linked_to: String::new(),
        to_kind: None,
        to_area: None,
        lands: None,
        also: Vec::new(),
    };
    let same = |l: &Link| l.kind == c.kind && l.tag == c.tag;
    let mut all: Vec<Link> = a.links.iter().filter(|l| same(l)).cloned().collect();
    let doors = a.ends.iter().filter(|e| e.kind == "door").map(|e| loose("door", e.n, &e.tag, e.at));
    all.extend(doors.filter(|l| same(l) && !a.links.iter().any(|k| k.kind == l.kind && k.n == l.n)));
    if all.is_empty() && c.kind == "trigger" {
        let own = spots(&a.resref)?.into_iter().filter(|s| s.kind == "trigger");
        all.extend(own.map(|s| loose("trigger", s.n, &s.tag, [s.at[0] as f32, s.at[1] as f32, s.z as f32])).filter(same));
    }
    let close = |l: &&Link| apart(flat(l.at), c.at) < NEAR;
    let nearest = || all.iter().filter(close).min_by(|a, b| apart(flat(a.at), c.at).total_cmp(&apart(flat(b.at), c.at)));
    Ok(all.iter().find(|l| l.n == c.n).or_else(nearest).cloned())
}

impl Applied {
    /// Marks the ways of `graph` that wait to be changed.
    pub fn mark(&self, graph: &mut Graph) {
        let live: BTreeSet<(&str, &str, usize)> =
            self.waiting.iter().filter(|w| w.stale.is_none()).map(|w| (w.change.area.as_str(), w.change.kind.as_str(), w.now)).collect();
        for w in &mut graph.ways {
            if let Some(e) = w.exit.as_mut() {
                e.changed = live.contains(&(w.from.as_str(), w.kind.as_str(), e.n));
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::json;

    use super::*;
    use crate::world::graph::solve;
    use crate::world::graph::tests::{area, module, pair};

    /// Trigger 0 of area `a`, tagged `tag`, led to tag `to` in `into`; to a new waypoint there when `new`.
    pub(in crate::world) fn change(tag: &str, into: &str, to: &str, new: bool) -> Change {
        let mut v = json!({ "area": "a", "kind": "trigger", "n": 0, "tag": tag, "at": [39.0, 20.0], "into": into, "to": to,
            "target": "waypoint", "lands": [5.0, 6.0] });
        if new {
            v["new"] = json!({ "at": [5.0, 6.0], "z": 1.5, "face": 90.0 });
        }
        serde_json::from_value(v).unwrap()
    }

    fn none(_: &str) -> Result<Vec<Spot>> {
        Ok(Vec::new())
    }

    #[test]
    fn a_changed_exit_leads_there_on_the_map_and_the_module_is_as_it_was() {
        let mut areas = pair();
        areas.push(area("c", &[("in_c", [3.0, 3.0])], &[]));
        let m = module(areas);
        for c in [change("to_in_b", "c", "in_c", false), change("to_in_b", "c", "wp_c_1", true)] {
            let made = apply(&m, &[c], &none).unwrap();
            let mut g = solve(&made.info, &crate::world::World::default());
            made.mark(&mut g);
            let e = g.ways[0].exit.as_ref().unwrap();
            assert_eq!((g.ways[0].to.as_deref(), e.changed, e.broken), (Some("c"), true, None));
            assert!(!g.ways[1].exit.as_ref().unwrap().changed);
            assert_eq!((&made.waiting[0].was[..], &made.waiting[0].had[..]), ("in_b", &["b".to_string()][..]));
        }
        assert_eq!(m.areas[0].links[0].linked_to, "in_b");
    }

    #[test]
    fn a_change_the_module_has_is_no_change_and_one_that_no_longer_fits_says_why() {
        let m = module(pair());
        assert!(apply(&m, &[change("to_in_b", "b", "in_b", false)], &none).unwrap().waiting.is_empty());
        for (c, why) in [
            (change("to_in_b", "gone", "x", true), "no longer in the module"),
            (change("other", "b", "x", true), "The exit is gone"),
            (change("to_in_b", "b", "x", false), "should lead to is gone"),
        ] {
            let made = apply(&m, &[c], &none).unwrap();
            assert!(made.waiting[0].stale.unwrap().contains(why), "{:?}", made.waiting);
            assert_eq!(made.info.areas[0].links[0].linked_to, "in_b");
        }
    }

    #[test]
    fn an_exit_is_found_again_when_its_place_in_the_list_moved() {
        let mut areas = pair();
        areas[0].links.insert(0, area("x", &[], &[("in_b", [2.0, 2.0])]).links.remove(0));
        areas[0].links[0].tag = "another".into();
        areas[0].links[1].n = 1;
        let made = apply(&module(areas), &[change("to_in_b", "b", "wp_b_1", true)], &none).unwrap();
        assert_eq!((made.waiting[0].now, &made.info.areas[0].links[1].linked_to[..]), (1, "wp_b_1"));
    }

    #[test]
    fn a_transition_that_led_nowhere_is_read_from_its_area() {
        let mut areas = pair();
        areas[0].links.clear();
        let loose = |_: &str| Ok(vec![Spot { kind: "trigger", n: 0, tag: "to_in_b".into(), at: [39.0, 20.0], ..Spot::default() }]);
        let made = apply(&module(areas), &[change("to_in_b", "b", "in_b", false)], &loose).unwrap();
        assert_eq!((made.info.areas[0].links[0].to_area.as_deref(), &made.waiting[0].was[..]), (Some("b"), ""));
    }
}
