// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Ship and portal routes (docs/DESIGN-world.md, "New ship and portal routes"). They wait in the world file under `routes` and
//! `people`; [`plan`] works out what each changes in the module as it is now, and [`route`] makes one.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use mg_core::StrRef;
use mg_gff::Gff;
use mg_module::dialog::{self, Kind};
use nwn_bake::module_info::Info;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::exits::apart;
use super::file::{Like, Person, Route, Travel, Way, World};
use super::folk::{Folk, find, sharing};
use super::landing::{self, Ground, Land, Named, tags};
use super::talk::lines;

/// How far from its captain or portal a route on the map may start and still be that one's, in metres.
const HERE: f64 = 1.0;
/// How far from the spot asked for a new captain or portal may stand, in metres.
const FAR: f64 = 6.0;
/// How far from the captain or portal somebody who comes back may arrive, in metres.
const FAR_BACK: f64 = 8.0;
/// A waypoint ships or portals lead to already is where the way back lands, this close to the captain or portal, in metres.
const PORT: f64 = 40.0;
/// The most a new one may cost, in gold (said in words where it is refused).
const MOST: i64 = 1_000_000;

/// A module's conversation by its name.
pub type Talk<'a> = &'a dyn Fn(&str) -> Result<Option<Gff>>;

/// A route waiting, as the page shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Trip {
    /// The route, as it is in the world file.
    #[serde(flatten)]
    pub route: Route,
    /// Who offers it.
    pub name: String,
    /// Where they are, in metres.
    pub at: [f64; 2],
    /// Their price in gold.
    pub cost: i64,
    /// The name of the item they take; empty for none.
    pub ticket: String,
    /// How many in the area offer it with them, themselves included.
    pub count: usize,
    /// The area a portal led to before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// Why it no longer fits the module, so it does nothing; None when it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<&'static str>,
    /// Whether its waypoint has still to be added.
    #[serde(skip)]
    pub made: bool,
}

/// A place in a list of an area: the area, the kind and the place.
pub type Key = (String, String, usize);

/// What the routes change in the module.
#[derive(Debug, Default)]
pub struct Plan {
    /// How the module makes its ships and portals.
    pub travel: Travel,
    /// The routes the module doesn't have yet, in the world file's order.
    pub waiting: Vec<Trip>,
    /// The variables to set on captains and portals that are there.
    pub sets: BTreeMap<Key, BTreeMap<String, String>>,
    /// The lines to add to conversations that are there.
    pub adds: BTreeMap<String, Vec<(u32, String)>>,
    /// The new captains and portals, and what each offers: the number, the waypoint and the line.
    pub people: Vec<(Person, Vec<(u32, String, String)>)>,
    /// The ways the map shows: the world file's, the module's own captains' and portals', and those waiting.
    pub ways: Vec<Way>,
}

fn ticket(how: &Travel, item: &str) -> String {
    how.tickets.get(item).cloned().unwrap_or_else(|| item.to_string())
}

/// What the routes of `world` change in the module `info`, whose captains and portals are among `folk`.
pub fn plan(info: &Info, folk: &[Folk], world: &World, talk: Talk<'_>) -> Result<Plan> {
    let how = world.travel();
    let known = |r: &str| info.areas.iter().find(|a| a.resref == r);
    let arrives = |r: &str, tag: &str| known(r).is_some_and(|a| a.ends.iter().any(|e| e.kind == "waypoint" && e.tag == tag));
    let mut plan = Plan { travel: how.clone(), ..Plan::default() };
    // The numbers each conversation has a line for, and those given out here.
    let mut said: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
    let mut given: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
    for route in &world.routes {
        let mut trip = Trip {
            route: route.clone(),
            name: String::new(),
            at: route.lands,
            cost: 0,
            ticket: String::new(),
            count: 1,
            was: None,
            stale: None,
            made: !arrives(&route.into, &route.to),
        };
        let person = route.person.as_ref().and_then(|id| world.people.iter().find(|p| p.id == *id));
        // (Put into the module since: from then on it is one of the module's own.)
        let one = match (&route.who, person) {
            (Some(who), _) => find(folk, &route.area, who),
            (None, Some(p)) => folk.iter().find(|o| o.area == p.area && o.tag == p.tag && !o.to(&how).is_empty()),
            (None, None) => None,
        };
        if let Some(who) = &route.who {
            (trip.name, trip.at) = (who.name.clone(), who.at);
        }
        if let Some(p) = person {
            (trip.name, trip.at, trip.cost, trip.ticket) = (p.name.clone(), p.stands.at, p.gold, ticket(&how, &p.item));
        }
        trip.stale = if known(&route.area).is_none() || known(&route.into).is_none() {
            Some("One of its areas is no longer in the module.")
        } else if trip.made && route.new.is_none() {
            Some("The waypoint it should lead to is gone.")
        } else if one.is_none() && person.is_none() {
            Some("Its captain or portal is gone, or has moved.")
        } else {
            None
        };
        if trip.stale.is_some() {
            plan.waiting.push(trip);
            continue;
        }
        let Some(one) = one else {
            let Some(p) = person else { continue };
            let at = plan.people.iter().position(|(q, _)| q.id == p.id).unwrap_or_else(|| {
                plan.people.push((p.clone(), Vec::new()));
                plan.people.len() - 1
            });
            let offers = &mut plan.people[at].1;
            offers.push((offers.len() as u32, route.to.clone(), route.says.clone()));
            plan.waiting.push(trip);
            continue;
        };
        (trip.name, trip.at, trip.cost, trip.ticket) = (one.name.clone(), one.at, one.gold(&how), ticket(&how, one.item(&how)));
        let key = |o: &Folk| (o.area.clone(), o.kind.clone(), o.n);
        let to = one.to(&how);
        if route.moves {
            let Some((&n, &old)) = to.first_key_value() else {
                trip.stale = Some("The portal doesn’t lead anywhere any more.");
                plan.waiting.push(trip);
                continue;
            };
            if old == route.to && !trip.made {
                continue; // (the module has it by now)
            }
            trip.was = info.areas.iter().find(|a| a.ends.iter().any(|e| e.kind == "waypoint" && e.tag == old)).map(|a| a.resref.clone());
            plan.sets.entry(key(one)).or_default().insert(format!("{}{n}", how.var), route.to.clone());
            plan.waiting.push(trip);
            continue;
        }
        let all = sharing(folk, one);
        if !said.contains_key(one.talk.as_str()) {
            let has = talk(&one.talk)?.map_or_default(|t| lines(&t, &how).iter().map(|l| l.n).collect());
            said.insert(&one.talk, has);
        }
        let (said, given) = (&said[one.talk.as_str()], given.entry(&one.talk).or_default());
        if said.is_empty() {
            trip.stale = Some("Its conversation doesn’t offer places any more.");
            plan.waiting.push(trip);
            continue;
        }
        let have = |n: &u32| all.iter().all(|o| o.to(&how).get(n) == Some(&route.to.as_str()));
        let there: Vec<u32> = to.keys().copied().filter(have).collect();
        if !trip.made && there.iter().any(|n| said.contains(n)) {
            continue; // (the module has it by now)
        }
        let taken = said.iter().chain(&*given).copied().chain(all.iter().flat_map(|o| o.to(&how).into_keys()));
        let next = taken.max().map_or(0, |n| n + 1);
        let n = there.into_iter().find(|n| !given.contains(n) && !said.contains(n)).unwrap_or(next);
        given.insert(n);
        plan.adds.entry(one.talk.clone()).or_default().push((n, route.says.clone()));
        for o in &all {
            plan.sets.entry(key(o)).or_default().insert(format!("{}{n}", how.var), route.to.clone());
        }
        trip.count = all.iter().filter(|o| o.area == one.area).count();
        plan.waiting.push(trip);
    }
    plan.ways = ways(info, folk, world, &plan);
    Ok(plan)
}

/// The world file's ways and the module's own captains' and portals', with the routes of `plan`.
fn ways(info: &Info, folk: &[Folk], world: &World, plan: &Plan) -> Vec<Way> {
    let how = &plan.travel;
    // (A tag in more than one area leads nobody can say where.)
    let mut homes: BTreeMap<&str, Option<(&str, [f64; 2])>> = BTreeMap::new();
    for a in &info.areas {
        for e in a.ends.iter().filter(|e| e.kind == "waypoint") {
            let here = Some((a.resref.as_str(), [f64::from(e.at[0]), f64::from(e.at[1])]));
            homes.entry(&e.tag).and_modify(|h| *h = None).or_insert(here);
        }
    }
    let row = |from: &str, to: &str, kind: &str, rest: Value| {
        let rest = if let Value::Object(o) = rest { o } else { Map::new() };
        Way { from: from.into(), to: to.into(), kind: Some(kind.into()), rest }
    };
    let single: Vec<(&Folk, Option<&str>)> = folk
        .iter()
        .filter(|o| o.kind == "placeable")
        .filter_map(|o| {
            let to = o.to(how);
            (to.len() == 1).then(|| (o, to.into_values().next().and_then(|t| Some((*homes.get(t)?)?.0))))
        })
        .collect();
    let at = |w: &Way| Some([w.rest.get("at")?.get(0)?.as_f64()?, w.rest.get("at")?.get(1)?.as_f64()?]);
    // A portal that was moved, or will be, has no way to where the file says it led.
    let moved = |w: &Way| {
        let Some(at) = at(w) else { return false };
        let waits = plan.waiting.iter().any(|t| t.route.moves && t.stale.is_none() && t.route.area == w.from && apart(t.at, at) < HERE);
        waits || single.iter().any(|(o, to)| o.area == w.from && apart(o.at, at) < HERE && to.is_some_and(|t| t != w.to))
    };
    let mut out: Vec<Way> = world.ways.iter().filter(|w| !moved(w)).cloned().collect();
    let told = out.len();
    for o in folk {
        for tag in o.to(how).into_values().collect::<BTreeSet<_>>() {
            let Some(Some((into, lands))) = homes.get(tag) else { continue };
            let new = row(
                &o.area,
                into,
                o.mode(),
                json!({ "by": "module", "who": o.name, "at": o.at, "lands": lands, "cost": o.gold(how), "ticket": ticket(how, o.item(how)) }),
            );
            let known = |w: &Way| w.from == new.from && w.to == new.to && w.kind == new.kind;
            // (The world file says it better, and those with one name in one area are shown once.)
            if *into == o.area || moved(&new) || out[..told].iter().any(known) {
                continue;
            }
            match out[told..].iter_mut().find(|w| known(w) && w.rest["who"] == new.rest["who"]) {
                Some(w) => w.rest["count"] = json!(w.rest.get("count").and_then(Value::as_u64).unwrap_or(1) + 1),
                None => out.push(Way {
                    rest: {
                        let mut r = new.rest;
                        r.insert("count".into(), 1.into());
                        r
                    },
                    ..new
                }),
            }
        }
    }
    out.extend(plan.waiting.iter().filter(|t| t.stale.is_none()).map(|t| {
        row(
            &t.route.area,
            &t.route.into,
            &t.route.mode,
            json!({
                "by": "route", "route": t.route.id, "who": t.name, "at": t.at, "lands": t.route.lands, "cost": t.cost, "ticket": t.ticket,
                "count": t.count,
            }),
        )
    }));
    out
}

/// What somebody offers.
#[derive(Clone, Debug, Serialize)]
pub struct Offer {
    /// What the player says; None when no line of the conversation does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub says: Option<String>,
    /// The area it leads to; None when its waypoint is in none, or in several.
    pub into: Option<String>,
}

/// A captain or portal, and whether a route can be added.
#[derive(Clone, Debug, Serialize)]
pub struct Crew {
    /// `creature` or `placeable`; None for a new one.
    #[serde(flatten)]
    pub who: Option<Named>,
    /// A new one's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// Its name.
    pub name: String,
    /// Where it is, in metres.
    pub at: [f64; 2],
    /// `ship` or `portal`.
    pub mode: String,
    /// Its price in gold.
    pub cost: i64,
    /// The name of the item it takes; empty for none.
    pub ticket: String,
    /// `add` one more destination, or `move` its only one; None for neither.
    pub can: Option<&'static str>,
    /// Why neither.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// How many here have its conversation.
    pub count: usize,
    /// The names of those that are called something else.
    pub others: Vec<String>,
    /// What it offers.
    pub offers: Vec<Offer>,
}

/// Those in area `area` who can take a player somewhere, the new ones last. `strref` gives a text of the talk tables.
pub fn crew(
    info: &Info,
    folk: &[Folk],
    world: &World,
    area: &str,
    talk: Talk<'_>,
    strref: &dyn Fn(StrRef) -> Option<String>,
) -> Result<Vec<Crew>> {
    let how = world.travel();
    let home = |tag: &str| {
        let mut all = info.areas.iter().filter(|a| a.ends.iter().any(|e| e.kind == "waypoint" && e.tag == tag));
        all.next().filter(|_| all.next().is_none()).map(|a| a.resref.clone())
    };
    let called = |r: &str| info.areas.iter().find(|a| a.resref == r).and_then(|a| a.name.clone()).unwrap_or_else(|| r.to_string());
    let mut out: Vec<Crew> = Vec::new();
    let mut seen = BTreeSet::new();
    for o in folk.iter().filter(|o| o.area == area) {
        let to = o.to(&how);
        // (Several of one name with one conversation are one to the builder; two portals of one name lead to places of their own.)
        if to.is_empty() || (!o.talk.is_empty() && !seen.insert((&o.kind, &o.talk, &o.name))) {
            continue;
        }
        let words = if o.talk.is_empty() { None } else { talk(&o.talk)? };
        let lines = words.as_ref().map_or_default(|t| lines(t, &how));
        let says = |n: u32| {
            let l = lines.iter().find(|l| l.n == n)?;
            super::talk::said(dialog::node(words.as_ref()?, Kind::Reply, l.reply)?, strref)
        };
        let all = if lines.is_empty() { vec![o] } else { sharing(folk, o) };
        let far = all.iter().find(|x| x.area != area);
        let (can, why) = match far {
            None if !lines.is_empty() => (Some("add"), None),
            None if to.len() == 1 && o.kind == "placeable" => (Some("move"), None),
            Some(f) => (None, Some(format!("The same conversation is used in {}, so a new line would show there too.", called(&f.area)))),
            None => (None, Some("Its places are set by a script of its own.".into())),
        };
        let here: Vec<_> = all.iter().filter(|x| x.area == area).collect();
        out.push(Crew {
            who: Some(Named { kind: o.kind.clone(), n: o.n }),
            person: None,
            name: o.name.clone(),
            at: o.at,
            mode: o.mode().into(),
            cost: o.gold(&how),
            ticket: ticket(&how, o.item(&how)),
            can,
            why,
            count: here.len(),
            others: here.iter().filter(|x| x.name != o.name).map(|x| x.name.clone()).collect::<BTreeSet<_>>().into_iter().collect(),
            offers: to.iter().map(|(n, t)| Offer { says: says(*n), into: home(t) }).collect(),
        });
    }
    for p in world.people.iter().filter(|p| p.area == area && !folk.iter().any(|o| o.area == area && o.tag == p.tag)) {
        let mine: Vec<_> = world.routes.iter().filter(|r| r.person.as_ref() == Some(&p.id)).collect();
        if mine.is_empty() {
            continue;
        }
        out.push(Crew {
            who: None,
            person: Some(p.id.clone()),
            name: p.name.clone(),
            at: p.stands.at,
            mode: p.mode.clone(),
            cost: p.gold,
            ticket: ticket(&how, &p.item),
            can: Some("add"),
            why: None,
            count: 1,
            others: Vec::new(),
            offers: mine.iter().map(|r| Offer { says: Some(r.says.clone()), into: Some(r.into.clone()) }).collect(),
        });
    }
    Ok(out)
}

/// What a new captain or portal can look like and cost.
#[derive(Clone, Debug, Serialize)]
pub struct Looks {
    /// Those it can look like: the ones in the area first.
    pub looks: Vec<Look>,
    /// The items it can take: a name for each tag.
    pub tickets: BTreeMap<String, String>,
    /// The price most of the module's have.
    pub gold: i64,
    /// The item most of them take.
    pub item: String,
}

/// One it can look like.
#[derive(Clone, Debug, Serialize)]
pub struct Look {
    /// Its area.
    pub area: String,
    /// It.
    #[serde(flatten)]
    pub who: Named,
    /// Its name.
    pub name: String,
}

/// What a new `mode` in area `area` can look like and cost.
pub fn looks(folk: &[Folk], how: &Travel, mode: &str, area: &str) -> Looks {
    let all: Vec<&Folk> = folk.iter().filter(|o| o.mode() == mode && !o.to(how).is_empty()).collect();
    let mut seen = BTreeSet::new();
    let mut looks: Vec<Look> = all
        .iter()
        .filter(|o| seen.insert((&o.area, &o.name)))
        .map(|o| Look { area: o.area.clone(), who: Named { kind: o.kind.clone(), n: o.n }, name: o.name.clone() })
        .collect();
    looks.sort_by_key(|l| (l.area != area, l.name.to_lowercase(), l.area.clone()));
    let mut fees: BTreeMap<(i64, &str), usize> = BTreeMap::new();
    for o in &all {
        *fees.entry((o.gold(how), o.item(how))).or_default() += 1;
    }
    let (gold, item) = fees.into_iter().max_by_key(|(_, n)| *n).map_or((0, ""), |(fee, _)| fee);
    let item = if how.tickets.contains_key(item) { item.to_string() } else { String::new() };
    Looks { looks, tickets: how.tickets.clone(), gold, item }
}

/// A new captain or portal, as the page asks for one. What is left out of the one that takes people back is as the first's.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Fresh {
    /// Where it should stand, in metres.
    at: Option<[f64; 2]>,
    /// Its name.
    #[serde(default)]
    name: String,
    /// Its price in gold.
    gold: Option<i64>,
    /// The tag of the item it takes; empty for none.
    item: Option<String>,
    /// Whose look it has.
    like: Option<Liked>,
}

/// The one a new captain or portal should look like.
#[derive(Clone, Debug, Deserialize)]
struct Liked {
    area: String,
    #[serde(flatten)]
    who: Named,
}

/// Who should offer a route.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum By {
    /// A new captain or portal.
    New {
        /// That one.
        new: Fresh,
    },
    /// One of the world file's `people`.
    Person {
        /// Its id.
        person: String,
    },
    /// One of the module.
    There(Named),
}

/// What the page asks for.
#[derive(Clone, Debug, Deserialize)]
pub struct Ask {
    /// The area the route leaves.
    pub area: String,
    /// The area it leads to.
    pub into: String,
    /// `ship` or `portal`.
    pub mode: String,
    /// Who offers it.
    pub by: By,
    /// Where one arrives.
    pub land: Land,
    /// What the player says to go there.
    #[serde(default)]
    pub says: String,
    /// The way back.
    pub back: Option<Back>,
}

/// The way back of a route.
#[derive(Clone, Debug, Deserialize)]
pub struct Back {
    /// Who offers it.
    #[serde(flatten)]
    pub by: By,
    /// What the player says to come back.
    #[serde(default)]
    pub says: String,
}

/// `text` on one line, refused when the game can't show it or it is longer than `most`.
fn line(text: &str, what: &str, most: usize) -> Result<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    anyhow::ensure!(mg_core::Codepage::WINDOWS_1252.encode(&text).is_some(), "the {what} has a character the game can’t show");
    // (The game reads what is between < and > as a token.)
    let plain = !text.is_empty() && text.chars().count() <= most && !text.contains(['<', '>']);
    anyhow::ensure!(plain, "the {what} has to be 1 to {most} letters, without < or >");
    Ok(text)
}

/// What [`route`] needs of the module.
pub struct Module<'a> {
    /// What its files say.
    pub info: &'a Info,
    /// Its captains and portals.
    pub folk: &'a [Folk],
    /// Its conversations.
    pub talk: Talk<'a>,
    /// Whether it has one of that name.
    pub talks: &'a dyn Fn(&str) -> bool,
    /// Each of the two areas.
    pub area: &'a dyn Fn(&str) -> Result<Ground>,
}

/// The world file's `routes` and `people` being changed.
struct Work<'a> {
    m: &'a Module<'a>,
    world: World,
    how: Travel,
    mode: &'a str,
}

/// Somebody who offers a route: one of the module, or a new one.
enum One<'a> {
    There(&'a Folk, Box<Crew>),
    New(Box<Person>),
}

impl One<'_> {
    fn at(&self) -> [f64; 2] {
        match self {
            One::There(o, _) => o.at,
            One::New(p) => p.stands.at,
        }
    }
}

/// The world file's routes and people with the route `ask` in it, and the way back when it asks for one. Nothing is kept.
pub fn route<'a>(m: &'a Module<'a>, world: &World, ask: &'a Ask) -> Result<(Vec<Route>, Vec<Person>)> {
    anyhow::ensure!(["ship", "portal"].contains(&ask.mode.as_str()), "a route is by ship or by portal");
    anyhow::ensure!(ask.area != ask.into, "that is the same area");
    let mut w = Work { m, world: world.clone(), how: world.travel(), mode: &ask.mode };
    let one = w.by(&ask.area, &ask.by, &Fresh::default(), None)?;
    let lands = w.add(&ask.area, &ask.into, &one, &ask.land, FAR, &ask.says)?;
    if let Some(back) = &ask.back {
        let (gold, item, like) = match &one {
            One::New(p) => (p.gold, p.item.clone(), p.like.clone()),
            One::There(o, _) => (o.gold(&w.how), o.item(&w.how).to_string(), Some(Like { area: o.area.clone(), who: o.who() })),
        };
        let as_first = Fresh {
            at: Some(lands),
            name: String::new(),
            gold: Some(gold),
            item: Some(item).filter(|i| w.how.tickets.contains_key(i)),
            like: like.map(|l| Liked { area: l.area, who: Named { kind: l.who.kind, n: l.who.n } }),
        };
        let other = w.by(&ask.into, &back.by, &as_first, Some(lands)).context("the way back")?;
        let here = (m.area)(&ask.area)?;
        let used = tags(m.info, &w.world.made());
        let ports = ports(m.folk, &w.how);
        let port = here.spots.iter().find(|s| {
            let leads = ports.get(s.tag.as_str()).is_some_and(|p| p.contains(ask.mode.as_str()));
            s.kind == "waypoint" && leads && landing::alone(&used, &s.tag) && apart(s.at, one.at()) < PORT
        });
        let land = match port {
            Some(s) => Land::There(Named { kind: "waypoint".into(), n: s.n }),
            None => Land::Ground { at: one.at() },
        };
        w.add(&ask.into, &ask.area, &other, &land, FAR_BACK, &back.says).context("the way back")?;
    }
    let World { routes, mut people, .. } = w.world;
    people.retain(|p| routes.iter().any(|r| r.person.as_ref() == Some(&p.id)));
    Ok((routes, people))
}

/// The ways of travel that lead to each waypoint, by its tag.
pub fn ports<'a>(folk: &'a [Folk], how: &Travel) -> BTreeMap<&'a str, BTreeSet<&'static str>> {
    let mut out: BTreeMap<&str, BTreeSet<&'static str>> = BTreeMap::new();
    for o in folk {
        for tag in o.to(how).into_values() {
            out.entry(tag).or_default().insert(o.mode());
        }
    }
    out
}

impl<'a> Work<'a> {
    fn size(&self, r: &str) -> Result<[f64; 2]> {
        let a = self.m.info.areas.iter().find(|a| a.resref == r).context("that area is not in the module")?;
        Ok(a.tiles.map(|t| t as f64 * 10.0))
    }

    /// A free id that starts with `c`.
    fn id(&self, c: char) -> String {
        let taken: BTreeSet<&str> = self.world.routes.iter().map(|r| &*r.id).chain(self.world.people.iter().map(|p| &*p.id)).collect();
        (1..).map(|i| format!("{c}{i}")).find(|i| !taken.contains(i.as_str())).unwrap_or_default()
    }

    /// Who `by` means in area `r`, made when it is a new one: `first` says what it doesn't, and it keeps clear of `clear`.
    fn by(&mut self, r: &str, by: &By, first: &Fresh, clear: Option<[f64; 2]>) -> Result<One<'a>> {
        let m = self.m;
        match by {
            By::Person { person } => {
                let p = self.world.people.iter().find(|p| p.id == *person && p.area == r && p.mode == self.mode);
                Ok(One::New(Box::new(p.context("that captain or portal is not there any more")?.clone())))
            }
            By::There(n) => {
                let same = |o: &&Folk| o.area == r && o.kind == n.kind && o.n == n.n && o.mode() == self.mode;
                let one = m.folk.iter().find(same).context("that captain or portal is not there any more")?;
                let all = crew(m.info, m.folk, &self.world, r, m.talk, &|_| None)?;
                let mut its = all.into_iter().filter(|c| c.who.as_ref().is_some_and(|w| w.kind == n.kind && w.n == n.n));
                let c = its.next().context("that captain or portal is not there any more")?;
                anyhow::ensure!(c.can.is_some(), "{}", c.why.as_deref().unwrap_or_default());
                Ok(One::There(one, Box::new(c)))
            }
            By::New { new } => {
                let at = new.at.or(first.at).context("where should it stand?")?;
                let plain = if self.mode == "ship" { "Ship Captain" } else { "Portal" };
                let name = line(if new.name.trim().is_empty() { plain } else { &new.name }, "name", 60)?;
                let gold = new.gold.or(first.gold).unwrap_or(0);
                anyhow::ensure!((0..=MOST).contains(&gold), "the price has to be from 0 to 1,000,000 gold");
                let item = new.item.clone().or_else(|| first.item.clone()).unwrap_or_default();
                anyhow::ensure!(item.is_empty() || self.how.tickets.contains_key(&item), "that ticket is not one of this module’s");
                let like = match new.like.as_ref().or(first.like.as_ref()) {
                    Some(l) => {
                        let o = m.folk.iter().find(|o| o.area == l.area && o.kind == l.who.kind && o.n == l.who.n && o.mode() == self.mode);
                        let o = o.context("the one it should look like is not there any more")?;
                        Some(Like { area: o.area.clone(), who: o.who() })
                    }
                    None => None,
                };
                // (Off every spot people arrive at, so nobody lands in it.)
                let exits = self.world.exits.iter().filter(|c| c.into == r).map(|c| c.lands);
                let lands = self.world.routes.iter().filter(|x| x.into == r).map(|x| x.lands);
                let beside: Vec<[f64; 2]> = exits.chain(lands).chain(clear).collect();
                let stands = landing::arrive(self.size(r)?, &(m.area)(r)?, at, None, FAR, &beside)?;
                let taken = |t: &str| self.world.people.iter().any(|p| p.talk == t) || (m.talks)(t);
                let free = (1..).map(|n| format!("wb_{}_{n}", self.mode)).find(|t| !taken(t)).unwrap_or_default();
                let p = Person {
                    id: self.id('p'),
                    area: r.into(),
                    mode: self.mode.into(),
                    name,
                    tag: free.clone(),
                    talk: free,
                    stands,
                    gold,
                    item,
                    like,
                    rest: Map::new(),
                };
                self.world.people.push(p.clone());
                Ok(One::New(Box::new(p)))
            }
        }
    }

    /// Adds the route from area `r` to `into` that `one` offers; where it lands.
    fn add(&mut self, r: &str, into: &str, one: &One<'_>, land: &Land, far: f64, says: &str) -> Result<[f64; 2]> {
        let moves = matches!(one, One::There(_, c) if c.can == Some("move"));
        let its = |x: &Route| match one {
            One::New(p) => x.person.as_ref() == Some(&p.id),
            // (What one offers, everybody with that conversation does.)
            One::There(o, _) => {
                let same = |q: &Folk| q.kind == o.kind && (q.n == o.n || (!moves && q.talk == o.talk));
                x.area == r && x.who.as_ref().and_then(|w| find(self.m.folk, r, w)).is_some_and(same)
            }
        };
        let before = self.world.routes.len();
        if moves {
            self.world.routes.retain(|x| !its(x));
        }
        let ground = (self.m.area)(into)?;
        let used = tags(self.m.info, &self.world.made());
        // (Nor in somebody who stands there.)
        let folk = self.m.folk.iter().filter(|o| o.area == into && !o.to(&self.how).is_empty()).map(|o| o.at);
        let beside: Vec<[f64; 2]> = folk.chain(self.world.people_in(into)).collect();
        let l = landing::waypoint(into, self.size(into)?, &ground, land, far, &used, &beside)?;
        let name = match one {
            One::New(p) => &p.name,
            One::There(o, _) => &o.name,
        };
        if let One::There(o, c) = one {
            let there = o.to(&self.how).into_values().any(|t| t == l.to);
            if moves && there {
                anyhow::ensure!(before > self.world.routes.len(), "{name} already goes there");
                return Ok(l.lands); // (back as the module has it)
            }
            let said = there && c.offers.iter().any(|f| f.says.is_some() && f.into.as_deref() == Some(into));
            anyhow::ensure!(!said, "{name} already goes there");
        }
        anyhow::ensure!(!self.world.routes.iter().any(|x| its(x) && x.to == l.to), "{name} already goes there");
        let (who, person) = match one {
            One::New(p) => (None, Some(p.id.clone())),
            One::There(o, _) => (Some(o.who()), None),
        };
        self.world.routes.push(Route {
            id: self.id('r'),
            area: r.into(),
            mode: self.mode.into(),
            into: into.into(),
            to: l.to,
            lands: l.lands,
            new: l.new,
            who,
            person,
            says: if moves { String::new() } else { line(says, "line", 200)? },
            moves,
            rest: Map::new(),
        });
        Ok(l.lands)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use nwn_bake::area::FloorFile;

    use super::super::folk::Var;
    use super::super::graph::solve;
    use super::super::graph::tests::{area, module};
    use super::super::spots::Spot;
    use super::super::talk::tests::talk;
    use super::*;

    /// Somebody in area `r` with the conversation `talk` who goes to `to`.
    pub(in crate::world) fn one(r: &str, kind: &str, n: usize, name: &str, talk: &str, to: &[&str]) -> Folk {
        let vars = to.iter().enumerate().map(|(i, t)| (format!("wb_to_{i}"), Var::Text((*t).into()))).collect();
        let at = [10.0 + 5.0 * n as f64, 10.0];
        Folk { area: r.into(), kind: kind.into(), n, tag: format!("{talk}_{n}"), at, name: name.into(), talk: talk.into(), vars }
    }

    /// A harbour with two captains who share a conversation, an isle, a cape with a portal, and a moor.
    fn isles() -> (Info, Vec<Folk>) {
        let areas = ["harbour", "isle", "cape", "moor"].map(|r| area(r, &[(&format!("at_{r}"), [30.0, 30.0])], &[]));
        let folk = vec![
            one("harbour", "creature", 0, "Ada", "sail", &["at_isle", "at_cape"]),
            one("harbour", "creature", 1, "Bo", "sail", &["at_isle", "at_cape"]),
            one("cape", "placeable", 0, "Arch", "", &["at_isle"]),
        ];
        (module(areas.into()), folk)
    }

    fn talks(name: &str) -> Result<Option<Gff>> {
        Ok((name == "sail").then(talk))
    }

    /// `ask` in the module, on open ground.
    fn made(m: &(Info, Vec<Folk>), world: &World, ask: Value) -> Result<World> {
        let floor = FloorFile { per_tile: 16, nx: 65, ny: 65, heights: vec![0; 65 * 65], flags: vec![1; 65 * 65] };
        let ground = |r: &str| {
            let at = Spot { kind: "waypoint", tag: format!("at_{r}"), at: [30.0, 30.0], ..Spot::default() };
            let floor = floor.clone();
            Ok(Ground { spots: vec![at], floor: Box::new(move || Ok(floor.clone())) })
        };
        let m = Module { info: &m.0, folk: &m.1, talk: &talks, talks: &|n| n == "wb_ship_1", area: &ground };
        let ask = serde_json::from_value(ask).unwrap();
        let (routes, people) = route(&m, world, &ask)?;
        let world = World { routes, people, ..world.clone() };
        // (What is made can be kept, and reads back the same.)
        let text = serde_json::to_string(&world)?;
        assert_eq!(serde_json::to_value(World::parse(&text)?)?, serde_json::to_value(&world)?);
        Ok(world)
    }

    fn planned(m: &(Info, Vec<Folk>), world: &World) -> Plan {
        plan(&m.0, &m.1, world, &talks).unwrap()
    }

    fn shown(p: &Plan) -> Vec<(&str, &str, &str)> {
        p.ways.iter().map(|w| (w.from.as_str(), w.to.as_str(), w.rest.get("by").and_then(Value::as_str).unwrap_or("world"))).collect()
    }

    #[test]
    fn everybody_with_the_conversation_gets_a_new_place_and_the_module_having_it_ends_the_wait() {
        let mut m = isles();
        let ask = json!({ "area": "harbour", "into": "moor", "mode": "ship", "by": { "kind": "creature", "n": 0 },
            "land": { "kind": "waypoint", "n": 0 }, "says": "To  the moor." });
        let w = made(&m, &World::default(), ask.clone()).unwrap();
        assert_eq!((&w.routes[0].to[..], &w.routes[0].says[..], w.routes[0].new), ("at_moor", "To the moor.", None));
        let p = planned(&m, &w);
        assert_eq!(p.adds["sail"], [(2, "To the moor.".to_string())]);
        let set = BTreeMap::from([("wb_to_2".to_string(), "at_moor".to_string())]);
        assert!(p.sets.len() == 2 && p.sets.values().all(|s| *s == set), "{:?}", p.sets);
        assert_eq!(p.waiting[0].count, 2);
        // The two captains' ways are shown once for each name, and the new one with them.
        assert!(shown(&p).contains(&("harbour", "moor", "route")) && shown(&p).contains(&("harbour", "isle", "module")));
        assert!(solve(&m.0, &World { ways: p.ways, ..w.clone() }).findings.iter().all(|f| f.area != "moor"), "still out of reach");
        // The other captain has the same conversation, so offers it already.
        let again = json!({ "area": "harbour", "into": "moor", "mode": "ship", "by": { "kind": "creature", "n": 1 },
            "land": { "kind": "waypoint", "n": 0 }, "says": "Off." });
        assert!(made(&m, &w, again).unwrap_err().to_string().contains("already goes there"));
        // In the module now: the variable on both, and the line.
        for o in &mut m.1[..2] {
            o.vars.insert("wb_to_2".into(), Var::Text("at_moor".into()));
        }
        let with_line = |_: &str| {
            let mut t = talk();
            super::super::talk::add_line(&mut t, &Travel::default(), 2, "To the moor.");
            Ok(Some(t))
        };
        let p = plan(&m.0, &m.1, &w, &with_line).unwrap();
        assert!(p.waiting.is_empty() && p.sets.is_empty() && p.adds.is_empty());
        assert!(shown(&p).contains(&("harbour", "moor", "module")));
        // Only the variable: the line is still to come, with that number.
        assert_eq!(planned(&m, &w).adds["sail"][0].0, 2);
    }

    #[test]
    fn a_conversation_somebody_elsewhere_has_too_is_refused() {
        let mut m = isles();
        m.1.push(one("moor", "creature", 0, "Cy", "sail", &["at_isle"]));
        let all = crew(&m.0, &m.1, &World::default(), "harbour", &talks, &|_| None).unwrap();
        assert_eq!((all[0].can, all[0].why.as_deref().map(|w| w.contains("MOOR"))), (None, Some(true)));
        assert_eq!(all[0].offers[1].says.as_deref(), Some("To the cape."));
        let ask = json!({ "area": "harbour", "into": "moor", "mode": "ship", "by": { "kind": "creature", "n": 0 },
            "land": { "at": [20, 20] }, "says": "Off." });
        assert!(made(&m, &World::default(), ask).unwrap_err().to_string().contains("MOOR"));
    }

    #[test]
    fn a_portal_with_one_place_is_moved_and_put_back() {
        let m = isles();
        let ask = |into: &str| {
            json!({ "area": "cape", "into": into, "mode": "portal", "by": { "kind": "placeable", "n": 0 },
            "land": { "kind": "waypoint", "n": 0 } })
        };
        // The world file knows where it led.
        let mut old = World::default();
        let at = json!({ "at": [10, 10] }).as_object().unwrap().clone();
        old.ways.push(Way { from: "cape".into(), to: "isle".into(), kind: Some("portal".into()), rest: at });
        assert!(shown(&planned(&m, &old)).contains(&("cape", "isle", "world")));
        let w = made(&m, &old, ask("moor")).unwrap();
        let p = planned(&m, &w);
        assert_eq!((p.waiting[0].was.as_deref(), p.waiting[0].route.moves), (Some("isle"), true));
        assert_eq!(p.sets.into_values().next().unwrap()["wb_to_0"], "at_moor");
        let from_cape: Vec<_> = p.ways.iter().filter(|w| w.from == "cape").map(|w| w.to.as_str()).collect();
        assert_eq!(from_cape, ["moor"]);
        assert!(made(&m, &w, ask("isle")).unwrap().routes.is_empty(), "back as it was is no change");
        assert!(made(&m, &old, ask("isle")).is_err());
    }

    #[test]
    fn a_new_captain_and_one_for_the_way_back_are_made_with_their_routes() {
        let m = isles();
        let ask = json!({ "area": "isle", "into": "moor", "mode": "ship", "by": { "new": { "at": [20, 20], "name": "Di", "gold": 50 } },
            "land": { "at": [12, 12] }, "says": "To the moor.", "back": { "new": { "name": "Ed" }, "says": "Back." } });
        let w = made(&m, &World::default(), ask).unwrap();
        let [di, ed] = &w.people[..] else { panic!("{:?}", w.people) };
        // (The module has a wb_ship_1.)
        assert_eq!((&di.talk[..], &ed.talk[..], ed.gold, &ed.area[..]), ("wb_ship_2", "wb_ship_3", 50, "moor"));
        assert!(apart(ed.stands.at, w.routes[0].lands) >= 2.2 && apart(di.stands.at, w.routes[1].lands) >= 2.2);
        // Neither a portal put where people arrive nor people sent to where a captain stands end up in each other.
        let ask = json!({ "area": "moor", "into": "isle", "mode": "portal", "by": { "new": { "at": w.routes[0].lands } },
            "land": { "at": di.stands.at }, "says": "Through." });
        let more = made(&m, &w, ask).unwrap();
        assert!(apart(more.people[2].stands.at, w.routes[0].lands) >= 2.2 && apart(more.routes[2].lands, di.stands.at) >= 2.2);
        // (Ships land at at_isle already, so the way back does.)
        assert_eq!((&w.routes[0].to[..], &w.routes[1].to[..], &w.routes[1].area[..]), ("WP_moor_1", "at_isle", "moor"));
        // One more place by the same captain, who then offers two.
        let more = json!({ "area": "isle", "into": "cape", "mode": "ship", "by": { "person": di.id }, "land": { "kind": "waypoint", "n": 0 },
            "says": "To the cape." });
        let w = made(&m, &w, more).unwrap();
        let p = planned(&m, &w);
        assert_eq!(p.people[0].1.iter().map(|o| (o.0, o.1.as_str())).collect::<Vec<_>>(), [(0, "WP_moor_1"), (1, "at_cape")]);
        let all = crew(&m.0, &m.1, &w, "isle", &talks, &|_| None).unwrap();
        assert_eq!((all[0].person.as_deref(), all[0].offers.len()), (Some(&di.id[..]), 2));
    }

    #[test]
    fn what_no_longer_fits_is_told_and_does_nothing() {
        let mut m = isles();
        let ask = json!({ "area": "harbour", "into": "moor", "mode": "ship", "by": { "kind": "creature", "n": 0 },
            "land": { "kind": "waypoint", "n": 0 }, "says": "Off." });
        let w = made(&m, &World::default(), ask).unwrap();
        let gone = isles();
        m.1.clear();
        let p = planned(&m, &w);
        assert!(p.waiting[0].stale.is_some() && p.sets.is_empty() && p.ways.is_empty());
        let mut m = gone;
        m.0.areas[3].ends.clear();
        assert!(planned(&m, &w).waiting[0].stale.is_some_and(|s| s.contains("waypoint")));
    }

    #[test]
    fn what_the_game_cannot_show_or_a_price_nobody_pays_is_refused() {
        let m = isles();
        let ask = |says: &str, new: Value| json!({ "area": "isle", "into": "moor", "mode": "ship", "by": { "new": new }, "land": { "at": [12, 12] }, "says": says });
        let at = json!({ "at": [20, 20] });
        assert!(made(&m, &World::default(), ask("Go.", at.clone())).is_ok());
        for (says, new) in [
            ("Go <now>.", at.clone()),
            ("", at.clone()),
            ("\u{4e2d}", at),
            ("Go.", json!({ "at": [20, 20], "gold": -5 })),
            ("Go.", json!({ "at": [20, 20], "item": "coin" })),
            ("Go.", json!({ "at": [-5, 20] })),
        ] {
            assert!(made(&m, &World::default(), ask(says, new.clone())).is_err(), "{says:?} {new}");
        }
    }
}
