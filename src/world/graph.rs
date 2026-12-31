// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The graph worked out from a module's areas and its world file: every way with where it lands, the findings, and the layout.

use std::collections::{BTreeMap, BTreeSet};

use nwn_bake::module_info::{Area, Info, Link};
use serde::Serialize;
use serde_json::{Map, Value};

use super::file::{Meant, World};
use super::layout::{self, Layout};

/// Metres a tile.
const TILE: f64 = 10.0;

/// An area, as the page shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Node {
    /// Its name in the game, or its resref when it has none.
    pub name: String,
    /// Width and height in tiles.
    pub tiles: [i64; 2],
    /// Width and height in metres.
    pub size: [f64; 2],
    /// Its tileset.
    pub tileset: String,
    /// `surface`, `interior` or `underground`.
    pub kind: &'static str,
    /// Why it did not read; None when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What is wrong with an exit, so it is on no way.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Broken {
    /// Nothing has the tag.
    Unresolved,
    /// Things in more than one area have it.
    Ambiguous,
}

/// A way out of an area.
#[derive(Clone, Debug, Serialize)]
pub struct Way {
    /// The area it leaves.
    pub from: String,
    /// The area it leads to; None when it is broken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// `door` or `trigger`; for one of the world file's, what that says (`script` when it says nothing).
    pub kind: String,
    /// The exit's own: None for one of the world file's.
    #[serde(flatten)]
    pub exit: Option<Exit>,
    /// The world file's own keys, with `by`: `world`, `module` for a captain or portal of the module, `route` for a route waiting.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// A door or a transition with a destination.
#[derive(Clone, Debug, Serialize)]
pub struct Exit {
    /// Its place in the area's list of its kind.
    pub n: usize,
    /// Its tag.
    pub tag: String,
    /// Where it is, in metres.
    pub at: [f64; 2],
    /// The tag it leads to.
    pub linked_to: String,
    /// Where it lands, in the other area's metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lands: Option<[f64; 2]>,
    /// What is wrong with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broken: Option<Broken>,
    /// Whether the world file leads it somewhere the module doesn't yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub changed: bool,
    /// The areas it could mean, when there are several.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub maybe: Vec<String>,
}

/// What kind of thing a finding is about.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// No door or waypoint has the tag.
    Unresolved,
    /// Doors or waypoints in more than one area have it.
    Ambiguous,
    /// The tag is only there in other capitals.
    Case,
    /// It says it leads to a door and it is a waypoint, or the reverse.
    WrongKind,
    /// A way leads there and none leads back.
    OneWay,
    /// No way leads to the area from where the module starts.
    Unreachable,
    /// The world file lays it over another area.
    Overlap,
    /// The module's own list of areas leaves it out.
    Unlisted,
}

/// Something worth fixing or checking.
#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    /// What about.
    pub kind: Problem,
    /// Its area.
    pub area: String,
    /// The exit's place, in metres, when it is about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    /// The exit's tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// The other area it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// For a person to read.
    pub text: String,
    /// Often meant, so no fault by itself.
    pub note: bool,
    /// Whether the world file says it is meant.
    pub meant: bool,
}

/// A module's world.
#[derive(Clone, Debug, Serialize)]
pub struct Graph {
    /// The areas, by resref.
    pub areas: BTreeMap<String, Node>,
    /// Every way out of them.
    pub ways: Vec<Way>,
    /// What is worth fixing or checking.
    pub findings: Vec<Finding>,
    /// Where they lie.
    pub layout: Layout,
    /// The area the module starts in.
    pub start: Option<String>,
    /// The module's haks that were not found, so names and pictures may be short of something.
    pub missing_haks: Vec<String>,
    /// Areas the module lists that have no files.
    pub lost: Vec<String>,
    /// Areas the world file has and the module doesn't.
    pub gone: Vec<String>,
}

/// `v`'s east and north, to the centimetre.
fn flat(v: [f32; 3]) -> [f64; 2] {
    [v[0], v[1]].map(|n| (f64::from(n) * 100.0).round() / 100.0)
}

/// The exit `l` in words, to start a sentence.
fn what(l: &Link) -> String {
    let kind = if l.kind == "door" { "door" } else { "transition" };
    format!("The {kind} “{}”", if l.tag.is_empty() { "no tag" } else { &l.tag })
}

fn node(a: &Area) -> Node {
    Node {
        name: a.name.clone().unwrap_or_else(|| a.resref.clone()),
        tiles: a.tiles,
        size: a.tiles.map(|t| t as f64 * TILE),
        tileset: a.tileset.clone(),
        kind: a.kind,
        error: a.error.clone(),
    }
}

/// An area's exits, and what is wrong with each.
fn exits(a: &Area, name: &dyn Fn(&str) -> String, ways: &mut Vec<Way>, findings: &mut Vec<Finding>) {
    for l in &a.links {
        let at = flat(l.at);
        let mut find = |kind, note, text| {
            let tag = Some(l.tag.clone()).filter(|t| !t.is_empty());
            findings.push(Finding { kind, area: a.resref.clone(), at: Some(at), tag, to: None, text, note, meant: false });
        };
        let (what, to) = (what(l), &l.linked_to);
        let mut exit =
            Exit { n: l.n, tag: l.tag.clone(), at, linked_to: to.clone(), lands: None, broken: None, changed: false, maybe: Vec::new() };
        if let Some(e) = &l.lands {
            if e.tag != *to {
                find(Problem::Case, true, format!("{what} leads to “{to}”, which is only there in other capitals: “{}”.", e.tag));
            }
            if l.also.is_empty() {
                exit.lands = Some(flat(e.at));
                if let Some(said) = l.to_kind.filter(|k| *k != e.kind) {
                    let text = format!("{what} says it leads to a {said}, but “{to}” is a {}. The game goes there all the same.", e.kind);
                    find(Problem::WrongKind, true, text);
                }
            } else {
                let homes: BTreeSet<&String> = l.also.iter().chain([&e.area]).collect();
                let named: Vec<String> = homes.iter().map(|h| name(h)).collect();
                let text = format!("{what} leads to “{to}”, and {} areas have something with that tag: {}.", homes.len(), named.join(", "));
                find(Problem::Ambiguous, false, text);
                exit.broken = Some(Broken::Ambiguous);
                exit.maybe = homes.into_iter().cloned().collect();
            }
        } else {
            find(Problem::Unresolved, false, format!("{what} leads to “{to}”, but nothing in the module has that tag."));
            exit.broken = Some(Broken::Unresolved);
        }
        let to = l.to_area.clone().filter(|_| exit.broken.is_none());
        ways.push(Way { from: a.resref.clone(), to, kind: l.kind.to_string(), exit: Some(exit), rest: Map::new() });
    }
}

/// The areas nothing leads to from `start`, over `go`.
fn unreachable(areas: &BTreeMap<String, Node>, start: &str, go: &BTreeMap<&str, BTreeSet<&str>>, findings: &mut Vec<Finding>) {
    let mut seen = BTreeSet::from([start]);
    let mut queue = vec![start];
    while let Some(a) = queue.pop() {
        for b in go.get(a).into_iter().flatten() {
            if seen.insert(b) {
                queue.push(b);
            }
        }
    }
    let note = |area: &str, text: String| Finding {
        kind: Problem::Unreachable,
        area: area.to_string(),
        at: None,
        tag: None,
        to: None,
        text,
        note: true,
        meant: false,
    };
    if seen.len() == 1 && areas.len() > 1 {
        let text = "The module starts here and no door or transition leads on, so scripts must. What they lead to can’t be checked until \
                    those ways are added.";
        findings.push(note(start, text.into()));
        return;
    }
    for r in areas.keys().filter(|r| !seen.contains(r.as_str())) {
        let text = format!("No door or transition leads here from {}, where the module starts. A script may.", areas[start].name);
        findings.push(note(r, text));
    }
}

/// The areas the world file lays over each other, in one place and on one level.
fn overlaps(areas: &BTreeMap<String, Node>, world: &World, findings: &mut Vec<Finding>) {
    let kept: Vec<_> = world.areas.iter().filter_map(|(r, s)| Some((r, s, s.at?, areas.get(r)?))).collect();
    for (i, (r, s, at, a)) in kept.iter().enumerate() {
        for (q, t, to, b) in &kept[i + 1..] {
            let over = (0..2).all(|n| at[n] < to[n] + b.size[n] && to[n] < at[n] + a.size[n]);
            if over && s.place == t.place && s.level == t.level {
                findings.push(Finding {
                    kind: Problem::Overlap,
                    area: (*r).clone(),
                    at: None,
                    tag: None,
                    to: Some((*q).clone()),
                    text: format!("Lies partly over {}.", b.name),
                    note: true,
                    meant: false,
                });
            }
        }
    }
}

/// Works out the world of the module `info` with its world file.
pub fn solve(info: &Info, world: &World) -> Graph {
    let areas: BTreeMap<String, Node> = info.areas.iter().map(|a| (a.resref.clone(), node(a))).collect();
    let name = |r: &str| areas.get(r).map_or_else(|| r.to_string(), |n| n.name.clone());
    let (mut ways, mut findings) = (Vec::new(), Vec::new());
    for a in &info.areas {
        exits(a, &name, &mut ways, &mut findings);
    }

    // One way only.
    let pairs: BTreeSet<(&str, &str)> =
        ways.iter().filter_map(|w| Some((w.from.as_str(), w.to.as_deref()?))).filter(|(a, b)| a != b).collect();
    for (a, b) in pairs.iter().filter(|(a, b)| !pairs.contains(&(*b, *a))) {
        let exit = ways.iter().find(|w| w.from == *a && w.to.as_deref() == Some(b)).and_then(|w| w.exit.as_ref());
        findings.push(Finding {
            kind: Problem::OneWay,
            area: (*a).to_string(),
            at: exit.map(|e| e.at),
            tag: exit.map(|e| e.tag.clone()).filter(|t| !t.is_empty()),
            to: Some((*b).to_string()),
            text: format!("You can go from here to {}, but no exit leads back.", name(b)),
            note: true,
            meant: false,
        });
    }

    // Out of reach.
    let known: Vec<_> = world.ways.iter().filter(|w| areas.contains_key(&w.from) && areas.contains_key(&w.to)).collect();
    let mut go: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (a, b) in pairs.iter().copied().chain(known.iter().map(|w| (w.from.as_str(), w.to.as_str()))) {
        go.entry(a).or_default().insert(b);
    }
    let start = info.start.clone().filter(|s| areas.contains_key(s));
    if let Some(s) = &start {
        unreachable(&areas, s, &go, &mut findings);
    }
    overlaps(&areas, world, &mut findings);
    if !info.listed.is_empty() {
        let listed: BTreeSet<&String> = info.listed.iter().collect();
        findings.extend(areas.keys().filter(|r| !listed.contains(r)).map(|r| {
            Finding {
            kind: Problem::Unlisted,
            area: r.clone(),
            at: None,
            tag: None,
            to: None,
            text: "Its files are here, but the module’s own list of areas leaves it out. It is only there in the game if a script loads it."
                .into(),
            note: true,
            meant: false,
        }
        }));
    }
    for f in &mut findings {
        f.meant = world.meant.iter().any(|m| is(m, f));
    }

    let layout = layout::layout(&areas, &ways, world);
    ways.extend(known.into_iter().map(|w| {
        let mut rest = w.rest.clone();
        rest.entry("by").or_insert_with(|| "world".into());
        Way { from: w.from.clone(), to: Some(w.to.clone()), kind: w.kind.clone().unwrap_or_else(|| "script".into()), exit: None, rest }
    }));
    Graph {
        ways,
        findings,
        layout,
        start,
        missing_haks: info.haks.iter().filter(|h| !h.found).map(|h| h.name.clone()).collect(),
        lost: info.listed.iter().filter(|r| !areas.contains_key(*r)).cloned().collect(),
        gone: world.areas.keys().filter(|r| !areas.contains_key(*r)).cloned().collect(),
        areas,
    }
}

/// Whether `m` is about the finding `f`.
fn is(m: &Meant, f: &Finding) -> bool {
    serde_json::to_value(f.kind).is_ok_and(|k| k == m.kind.as_str())
        && m.area == f.area
        && m.tag.as_deref().filter(|t| !t.is_empty()) == f.tag.as_deref()
        && m.to == f.to
}

#[cfg(test)]
pub(super) mod tests {
    use nwn_bake::module_info::{End, join};
    use serde_json::json;

    use super::*;

    /// A 4 x 4 tile surface area with a waypoint for each of `ends` and a transition for each of `links`: (tag, where), (to, where).
    pub(in crate::world) fn area(resref: &str, ends: &[(&str, [f32; 2])], links: &[(&str, [f32; 2])]) -> Area {
        let mut a: Area = serde_json::from_value(json!({
            "resref": resref, "name": resref.to_uppercase(), "tileset": "ttr01", "tiles": [4, 4], "kind": "surface", "links": [],
            "error": null
        }))
        .unwrap();
        a.ends = ends.iter().enumerate().map(|(n, (t, [x, y]))| End { kind: "waypoint", n, tag: (*t).into(), at: [*x, *y, 0.0] }).collect();
        a.links = links
            .iter()
            .enumerate()
            .map(|(n, (to, [x, y]))| Link {
                kind: "trigger",
                n,
                tag: format!("to_{to}"),
                name: None,
                at: [*x, *y, 0.0],
                linked_to: (*to).into(),
                to_kind: Some("waypoint"),
                to_area: None,
                lands: None,
                also: Vec::new(),
            })
            .collect();
        a
    }

    pub(in crate::world) fn module(mut areas: Vec<Area>) -> Info {
        join(&mut areas);
        let listed: Vec<String> = areas.iter().map(|a| a.resref.clone()).collect();
        let mut info: Info = serde_json::from_value(json!({
            "path": "", "haks": [], "tlk": null, "tlk_path": null, "start": areas[0].resref, "listed": listed, "areas": [], "warnings": []
        }))
        .unwrap();
        info.areas = areas;
        info
    }

    fn world(v: Value) -> World {
        let mut all = json!({ "format": "nwn-world", "version": 1 });
        all.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        World::parse(&all.to_string()).unwrap()
    }

    /// Two areas side by side, `a`'s east edge on `b`'s west, joined both ways.
    pub(in crate::world) fn pair() -> Vec<Area> {
        vec![area("a", &[("in_a", [37.0, 20.0])], &[("in_b", [39.0, 20.0])]), area("b", &[("in_b", [3.0, 10.0])], &[("in_a", [1.0, 10.0])])]
    }

    fn found(g: &Graph) -> Vec<(Problem, &str)> {
        g.findings.iter().map(|f| (f.kind, f.area.as_str())).collect()
    }

    #[test]
    fn a_sound_module_has_no_findings_and_its_areas_side_by_side() {
        let g = solve(&module(pair()), &World::default());
        assert_eq!(found(&g), []);
        assert_eq!(g.ways[0].to.as_deref(), Some("b"));
        assert_eq!(g.ways[0].exit.as_ref().unwrap().lands, Some([3.0, 10.0]));
        assert_eq!((g.layout.at["a"], g.layout.at["b"]), ([0.0, 0.0], [40.0, 10.0]));
    }

    #[test]
    fn an_exit_to_a_tag_nothing_has_is_unresolved() {
        let mut m = pair();
        m[0].links.push(area("x", &[], &[("old_gate", [5.0, 5.0])]).links.remove(0));
        let g = solve(&module(m), &World::default());
        assert_eq!(found(&g), [(Problem::Unresolved, "a")]);
        assert_eq!((g.ways[1].to.as_deref(), g.ways[1].exit.as_ref().unwrap().broken), (None, Some(Broken::Unresolved)));
    }

    #[test]
    fn a_tag_in_two_areas_is_ambiguous_and_leads_nowhere() {
        let mut m = pair();
        m.push(area("c", &[("in_b", [3.0, 3.0])], &[("in_a", [1.0, 1.0])]));
        let g = solve(&module(m), &World::default());
        assert!(found(&g).contains(&(Problem::Ambiguous, "a")));
        assert_eq!((g.ways[0].to.as_deref(), &g.ways[0].exit.as_ref().unwrap().maybe[..]), (None, &["b".to_string(), "c".into()][..]));
    }

    #[test]
    fn other_capitals_and_the_wrong_kind_are_notes_and_still_lead_there() {
        let mut m = pair();
        m[0].links[0].linked_to = "IN_B".into();
        m[1].links[0].to_kind = Some("door");
        let g = solve(&module(m), &World::default());
        assert_eq!(found(&g), [(Problem::Case, "a"), (Problem::WrongKind, "b")]);
        assert!(g.findings.iter().all(|f| f.note) && g.ways.iter().all(|w| w.to.is_some()));
    }

    #[test]
    fn a_way_with_none_back_is_one_way_until_it_is_meant() {
        let mut m = pair();
        m[1].links.clear();
        let info = module(m);
        let g = solve(&info, &World::default());
        assert_eq!((found(&g), g.findings[0].meant), (vec![(Problem::OneWay, "a")], false));
        let w = world(json!({ "meant": [{ "kind": "one_way", "area": "a", "tag": "to_in_b", "to": "b" }] }));
        assert!(solve(&info, &w).findings[0].meant);
    }

    #[test]
    fn an_area_no_way_leads_to_is_unreachable_until_the_world_file_has_one() {
        let mut m = pair();
        m.push(area("isle", &[], &[]));
        let info = module(m);
        assert_eq!(found(&solve(&info, &World::default())), [(Problem::Unreachable, "isle")]);
        let g = solve(&info, &world(json!({ "ways": [{ "from": "b", "to": "isle", "kind": "ship", "who": "the captain" }] })));
        assert_eq!(found(&g), []);
        let ship = serde_json::to_value(g.ways.last().unwrap()).unwrap();
        assert_eq!(ship, json!({ "from": "b", "to": "isle", "kind": "ship", "who": "the captain", "by": "world" }));
    }

    #[test]
    fn a_start_with_no_way_out_is_one_finding_not_one_an_area() {
        let g = solve(&module(vec![area("void", &[], &[]), area("b", &[], &[]), area("c", &[], &[])]), &World::default());
        assert_eq!(found(&g), [(Problem::Unreachable, "void")]);
    }

    #[test]
    fn kept_spots_win_and_an_overlap_is_said() {
        let w = json!({ "areas": { "a": { "place": "p", "at": [100, 0] }, "b": { "place": "p", "at": [120, 0] }, "lost": {} } });
        let g = solve(&module(pair()), &world(w));
        assert_eq!((g.layout.at["a"], g.layout.at["b"]), ([100.0, 0.0], [120.0, 0.0]));
        assert_eq!(found(&g), [(Problem::Overlap, "a")]);
        assert_eq!(g.gone, ["lost"]);
        // One over the other on another level is a cellar, no overlap.
        let w = json!({ "areas": { "a": { "at": [0, 0] }, "b": { "at": [0, 0], "level": -1 } } });
        assert_eq!(found(&solve(&module(pair()), &world(w))), []);
    }

    #[test]
    fn an_area_the_module_does_not_list_and_one_without_files_are_said() {
        let mut info = module(pair());
        info.listed = vec!["a".into(), "ghost".into()];
        let g = solve(&info, &World::default());
        assert_eq!((found(&g), &g.lost[..]), (vec![(Problem::Unlisted, "b")], &["ghost".to_string()][..]));
    }

    #[test]
    fn inside_areas_go_to_the_outdoor_one_the_fewest_doors_away() {
        let mut m = pair();
        m[1].ends.push(area("x", &[("in_b2", [20.0, 20.0])], &[]).ends.remove(0));
        m.push(area("hall", &[("in_hall", [5.0, 5.0])], &[("in_b2", [5.0, 1.0])]));
        m.push(area("cellar", &[], &[("in_hall", [5.0, 1.0])]));
        m.push(area("vault", &[], &[]));
        for a in &mut m[2..] {
            a.kind = "interior";
        }
        let g = solve(&module(m), &World::default());
        assert_eq!((g.layout.inside["hall"].as_str(), g.layout.inside["cellar"].as_str()), ("b", "b"));
        assert_eq!((&g.layout.adrift[..], g.layout.at.len()), (&["vault".to_string()][..], 2));
    }

    #[test]
    fn an_area_that_would_lie_over_another_is_unplaced_and_says_why() {
        // (Both a and d are west of b, at the same height.)
        let mut m = pair();
        m[1].links.push(area("x", &[], &[("in_c", [39.0, 20.0])]).links.remove(0));
        m.push(area("c", &[("in_c", [2.0, 20.0])], &[]));
        m.push(area("d", &[("in_d", [38.0, 20.0])], &[("in_b", [39.0, 20.0])]));
        let g = solve(&module(m), &World::default());
        assert_eq!(g.layout.at["c"], [40.0, 0.0]);
        assert!(g.layout.unplaced["d"].contains("would lie over"), "{:?}", g.layout.unplaced);
    }
}
