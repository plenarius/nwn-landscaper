// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the areas lie beside each other, as far as the world file and their exits say, and what is inside what.
//!
//! An outdoor exit within [`EDGE`] of an area's edge that lands within it of the opposite edge of the next says the two lie side by
//! side, and the two points say how far along. A spot in the world file always wins.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::file::World;
use super::graph::{Node, Way};

/// How near an edge an exit has to be to say its areas join there, in metres.
const EDGE: f64 = 15.0;
/// How far two exits may disagree about how far apart two areas are, in metres.
const AGREE: f64 = 20.0;

/// Areas that lie beside each other.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Group {
    /// The areas: first those the world file has.
    pub areas: Vec<String>,
    /// How many of them the world file has.
    pub kept: usize,
    /// The world file's place, when it is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

/// Where a module's areas lie.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Layout {
    /// The south-west corner of each placed area, in metres in its group.
    pub at: BTreeMap<String, [f64; 2]>,
    /// The groups.
    pub groups: Vec<Group>,
    /// The outdoor area each inside area belongs to.
    pub inside: BTreeMap<String, String>,
    /// The outdoor areas that could not be placed, and why.
    pub unplaced: BTreeMap<String, String>,
    /// The inside areas no door leads to from outdoors.
    pub adrift: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    West,
    East,
    South,
    North,
}

/// The edge of an area of `size` that `at` is near.
fn side(size: [f64; 2], at: [f64; 2]) -> Option<Side> {
    let all = [(at[0], Side::West), (size[0] - at[0], Side::East), (at[1], Side::South), (size[1] - at[1], Side::North)];
    let (d, s) = all.into_iter().reduce(|a, b| if b.0 < a.0 { b } else { a })?;
    (d <= EDGE).then_some(s)
}

/// Where area `b`'s corner is from `a`'s, by one exit from `at` in `a` to `lands` in `b`; to whole tiles.
fn beside(a: [f64; 2], b: [f64; 2], at: [f64; 2], lands: [f64; 2]) -> Option<[f64; 2]> {
    let o = match (side(a, at)?, side(b, lands)?) {
        (Side::East, Side::West) => [a[0], at[1] - lands[1]],
        (Side::West, Side::East) => [-b[0], at[1] - lands[1]],
        (Side::North, Side::South) => [at[0] - lands[0], a[1]],
        (Side::South, Side::North) => [at[0] - lands[0], -b[1]],
        _ => return None,
    };
    // (+ 0.0 makes a -0 a 0.)
    Some(o.map(|n| (n / 10.0).round_ties_even() * 10.0 + 0.0))
}

/// Which areas say they lie beside each, and how far off: what most of the exits between the two say.
type Beside<'a> = BTreeMap<&'a str, Vec<(&'a str, [f64; 2])>>;

/// The placing of areas, one group after another.
struct Placing<'a> {
    areas: &'a BTreeMap<String, Node>,
    beside: Beside<'a>,
    at: BTreeMap<String, [f64; 2]>,
    why: BTreeMap<String, String>,
}

impl Placing<'_> {
    /// The area of `group` that `b`, laid at `p`, would lie over.
    fn over<'g>(&self, group: &'g [String], b: &str, p: [f64; 2]) -> Option<&'g String> {
        let s = self.areas[b].size;
        group.iter().find(|c| {
            let (q, t) = (self.at[*c], self.areas[*c].size);
            (0..2).all(|n| p[n] < q[n] + t[n] && q[n] < p[n] + s[n])
        })
    }

    /// Adds to `group` every area that lies beside one of it, nearest first.
    fn grow(&mut self, group: &mut Vec<String>) {
        let mut next = 0;
        while next < group.len() {
            let a = group[next].clone();
            next += 1;
            let from = self.at[&a];
            for (b, o) in self.beside.get(a.as_str()).cloned().unwrap_or_default() {
                let p = [from[0] + o[0], from[1] + o[1]];
                if let Some(q) = self.at.get(b) {
                    let off = (q[0] - p[0]).abs().max((q[1] - p[1]).abs());
                    if off > AGREE && group.iter().any(|g| g == b) {
                        let text = format!("Its exits don’t agree with those of {} about how far apart they are.", self.areas[&a].name);
                        self.why.entry(b.to_string()).or_insert(text);
                    }
                } else if let Some(c) = self.over(group, b, p) {
                    let text = format!("Beside {} it would lie over {}.", self.areas[&a].name, self.areas[c].name);
                    self.why.insert(b.to_string(), text);
                } else {
                    self.at.insert(b.to_string(), p);
                    self.why.remove(b);
                    group.push(b.to_string());
                }
            }
        }
    }
}

/// Lays out `areas`. `ways`: the exits the module's files have.
pub fn layout(areas: &BTreeMap<String, Node>, ways: &[Way], world: &World) -> Layout {
    let kept: Vec<(&String, [f64; 2], &str)> = world
        .areas
        .iter()
        .filter(|(r, _)| areas.contains_key(*r))
        .filter_map(|(r, s)| Some((r, s.at?, s.place.as_deref().unwrap_or_default())))
        .collect();
    let indoor = |r: &str| areas[r].kind == "interior" && !kept.iter().any(|(k, ..)| *k == r);

    // What each exit says, by the two areas it joins, in the order the exits come.
    let mut votes: Vec<((&str, &str), Vec<[f64; 2]>)> = Vec::new();
    let mut place_of: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut near: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for w in ways {
        let (Some(b), Some(e)) = (w.to.as_deref(), &w.exit) else { continue };
        let a = w.from.as_str();
        if a == b {
            continue;
        }
        near.entry(a).or_default().insert(b);
        near.entry(b).or_default().insert(a);
        if indoor(a) || indoor(b) {
            continue;
        }
        if let Some(o) = e.lands.and_then(|l| beside(areas[a].size, areas[b].size, e.at, l)) {
            let i = *place_of.entry((a, b)).or_insert_with(|| {
                votes.push(((a, b), Vec::new()));
                votes.len() - 1
            });
            votes[i].1.push(o);
        }
    }
    let mut beside: Beside<'_> = BTreeMap::new();
    for ((a, b), said) in &votes {
        let count = |o: &[f64; 2]| said.iter().filter(|x| *x == o).count();
        // (Of two said as often, the first.)
        let Some(o) = said.iter().copied().reduce(|x, y| if count(&y) > count(&x) { y } else { x }) else { continue };
        for (p, q, o) in [(*a, *b, o), (*b, *a, [0.0 - o[0], 0.0 - o[1]])] {
            let list = beside.entry(p).or_default();
            if !list.iter().any(|(r, _)| *r == q) {
                list.push((q, o));
            }
        }
    }

    // The world file's places first, then a group from each area with the most neighbours.
    let mut order: Vec<&str> = beside.keys().copied().collect();
    order.sort_by_key(|r| std::cmp::Reverse(beside[r].len()));
    let mut p = Placing { areas, beside, at: BTreeMap::new(), why: BTreeMap::new() };
    let mut groups: Vec<Group> = Vec::new();
    for (r, at, place) in &kept {
        p.at.insert((*r).clone(), *at);
        if let Some(g) = groups.iter_mut().find(|g| g.place.as_deref() == Some(place)) {
            g.areas.push((*r).clone());
            g.kept += 1;
        } else {
            groups.push(Group { areas: vec![(*r).clone()], kept: 1, place: Some((*place).to_string()) });
        }
    }
    for g in &mut groups {
        p.grow(&mut g.areas);
    }
    for s in order {
        if p.at.contains_key(s) {
            continue;
        }
        p.at.insert(s.to_string(), [0.0, 0.0]);
        let mut g = vec![s.to_string()];
        p.grow(&mut g);
        if g.len() > 1 {
            groups.push(Group { areas: g, kept: 0, place: None });
        } else {
            p.at.remove(s);
        }
    }

    let inside = inside(areas, world, &near, &indoor);
    let unplaced = areas
        .keys()
        .filter(|r| !indoor(r) && !p.at.contains_key(*r))
        .map(|r| (r.clone(), p.why.get(r).cloned().unwrap_or_else(|| "Its exits don’t say where it lies.".into())))
        .collect();
    let adrift = areas.keys().filter(|r| indoor(r) && !inside.contains_key(*r)).cloned().collect();
    Layout { at: p.at, groups, inside, unplaced, adrift }
}

/// The outdoor area each inside one belongs to: the world file's, else the one the fewest doors away.
fn inside(
    areas: &BTreeMap<String, Node>,
    world: &World,
    near: &BTreeMap<&str, BTreeSet<&str>>,
    indoor: &dyn Fn(&str) -> bool,
) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = world
        .areas
        .iter()
        .filter(|(r, _)| areas.contains_key(*r))
        .filter_map(|(r, s)| Some((r.clone(), s.inside.clone().filter(|h| areas.contains_key(h))?)))
        .collect();
    let mut home: BTreeMap<&str, &str> = areas.keys().filter(|r| !indoor(r)).map(|r| (r.as_str(), r.as_str())).collect();
    let mut edge: Vec<&str> = home.keys().copied().collect();
    while !edge.is_empty() {
        let mut next = Vec::new();
        for a in edge {
            for b in near.get(a).into_iter().flatten() {
                if indoor(b) && !home.contains_key(b) {
                    home.insert(b, home[a]);
                    next.push(*b);
                }
            }
        }
        edge = next;
    }
    for (r, h) in home.into_iter().filter(|(r, h)| r != h) {
        out.entry(r.to_string()).or_insert_with(|| h.to_string());
    }
    out
}
