// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The changed exits in a builder's own Landscaper copy of an area. They go in as the editor's own edits of the exits it imported, and
//! as waypoints placed there; everything else in the copy stays. What was put in is noted in the copy's import folder ([`Book`]), so a
//! change taken back on the map comes out again, and one the builder made over it in the editor stays.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::exits::{Arrival, NEAR, Waiting};
use super::routes::Trip;
use super::spots::{self, LISTS, Spot};

/// The note's file, in the copy's import folder.
const NOTE: &str = "world.json";

/// What this put into a copy.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Book {
    /// The exits changed, by kind and place in the module's list (`door:3`).
    #[serde(default)]
    exits: BTreeMap<String, Put>,
    /// The waypoints added, by tag.
    #[serde(default)]
    new: BTreeMap<String, Arrival>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct Put {
    #[serde(flatten)]
    exit: Exit,
    /// The settings this set.
    set: Map<String, Value>,
    /// Those the copy had of them before.
    had: Map<String, Value>,
}

/// An exit, and where it is made to lead.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct Exit {
    kind: String,
    tag: String,
    at: [f64; 2],
    to: String,
    target: String,
    into: String,
}

/// What a copy of an area should have of the changes waiting.
#[derive(Debug, Default, PartialEq)]
pub struct Wanted {
    exits: BTreeMap<String, Exit>,
    new: BTreeMap<String, (Arrival, String)>,
    /// The areas at the other end of them.
    pub others: Vec<String>,
    /// The captains and portals of the area that a route changes or adds. A copy can't have them.
    pub crew: Vec<String>,
}

/// What `waiting` and the routes `trips` change in `area`.
pub fn wanted(area: &str, waiting: &[Waiting], trips: &[Trip]) -> Wanted {
    let mut out = Wanted::default();
    for w in waiting.iter().filter(|w| w.stale.is_none()) {
        let c = &w.change;
        if c.area == area {
            let exit = Exit {
                kind: c.kind.clone(),
                tag: c.tag.clone(),
                at: c.at,
                to: c.to.clone(),
                target: c.target.clone(),
                into: c.into.clone(),
            };
            out.exits.insert(format!("{}:{}", c.kind, w.now), exit);
            out.others.push(c.into.clone());
        }
        if c.into == area {
            if let Some(new) = c.new.filter(|_| w.made) {
                out.new.insert(c.to.clone(), (new, c.area.clone()));
            }
            out.others.push(c.area.clone());
        }
    }
    for t in trips.iter().filter(|t| t.stale.is_none()) {
        let r = &t.route;
        if r.area == area {
            out.crew.push(t.name.clone());
        }
        if let Some(new) = r.new.filter(|_| t.made && r.into == area) {
            out.new.insert(r.to.clone(), (new, r.area.clone()));
        }
    }
    out.crew.sort();
    out.crew.dedup();
    out.others.sort();
    out.others.dedup();
    out.others.retain(|r| r != area);
    out
}

impl Book {
    /// What was put into the copy `name`.
    pub fn open(name: &str) -> Book {
        let note = crate::atomic::read(&crate::paint::import_dir(name).join(NOTE)).ok();
        note.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Notes it.
    pub fn save(&self, name: &str) -> Result<()> {
        crate::atomic::write(&crate::paint::import_dir(name).join(NOTE), &serde_json::to_vec(self)?)
    }

    /// Whether the copy has all of `wanted`, and nothing taken back since.
    pub fn has(&self, wanted: &Wanted) -> bool {
        self.exits.len() == wanted.exits.len()
            && self.new.len() == wanted.new.len()
            && wanted.exits.iter().all(|(k, e)| self.exits.get(k).is_some_and(|p| p.exit == *e))
            && wanted.new.iter().all(|(t, (a, _))| self.new.get(t) == Some(a))
    }
}

/// An exit of a copy: an original (its key), or a thing placed in the editor (its place in the list).
enum Found {
    Original(String),
    Thing(usize),
}

/// Brings the copy `area` (the editor's JSON) up to `wanted`. `original`: the exits of the area as it was imported; `module`: as the
/// module has them now; `name` gives an area's name. Returns the tags of exits the copy doesn't have any more.
pub fn fit(
    area: &mut Value,
    book: &mut Book,
    wanted: &Wanted,
    original: &[Spot],
    module: &[Spot],
    name: &dyn Fn(&str) -> String,
) -> Result<Vec<String>> {
    let mut lost = Vec::new();
    // What was taken back first: an exit moved in the module's list comes back under another key.
    let gone: Vec<String> = book.exits.iter().filter(|(k, p)| wanted.exits.get(*k) != Some(&p.exit)).map(|(k, _)| k.clone()).collect();
    for k in gone {
        let Some(put) = book.exits.remove(&k) else { continue };
        let done = module.iter().any(|s| s.kind == put.exit.kind && s.tag == put.exit.tag && s.to == put.exit.to);
        // (The module has it by now, or the builder set it to something else since: it stays.)
        if done && !wanted.exits.contains_key(&k) {
            continue;
        }
        if let Some(found) = find(area, original, &put.exit) {
            let fields = fields_of(area, &found)?;
            if put.set.iter().all(|(l, v)| fields.get(l) == Some(v)) {
                for l in put.set.keys() {
                    fields.remove(l);
                }
                fields.extend(put.had);
            }
            tidy(area, &found);
        }
    }
    for (k, exit) in &wanted.exits {
        if book.exits.contains_key(k) {
            continue;
        }
        let Some(found) = find(area, original, exit) else {
            lost.push(if exit.tag.is_empty() { exit.kind.clone() } else { exit.tag.clone() });
            continue;
        };
        let mut set = Map::new();
        set.insert("LinkedTo".into(), exit.to.as_str().into());
        set.insert("LinkedToFlags".into(), if exit.target == "door" { 1 } else { 2 }.into());
        if exit.kind == "trigger" {
            set.insert("Type".into(), 1.into());
        }
        // (The place it names, if it names one, would be the one before.)
        if module.iter().any(|s| s.says && s.kind == exit.kind && s.tag == exit.tag && away(s.at, exit.at) < NEAR) {
            set.insert("TransitionDestin".into(), name(&exit.into).into());
        }
        let fields = fields_of(area, &found)?;
        let same = set.iter().all(|(l, v)| fields.get(l) == Some(v));
        let had = if same { Map::new() } else { set.keys().filter_map(|l| Some((l.clone(), fields.get(l)?.clone()))).collect() };
        fields.extend(set.clone());
        book.exits.insert(k.clone(), Put { exit: exit.clone(), set, had });
    }
    let gone: Vec<String> = book.new.iter().filter(|(t, a)| wanted.new.get(*t).map(|w| &w.0) != Some(a)).map(|(t, _)| t.clone()).collect();
    for tag in gone {
        book.new.remove(&tag);
        if module.iter().any(|s| s.kind == "waypoint" && s.tag == tag) {
            continue;
        }
        if let Some(things) = area["things"].as_array_mut() {
            things.retain(|t| t["kind"] != "waypoint" || t["tag"] != tag.as_str());
        }
    }
    for (tag, (at, from)) in &wanted.new {
        if book.new.contains_key(tag) {
            continue;
        }
        if !area["things"].is_array() {
            area["things"] = json!([]);
        }
        let next = area["nextThingId"].as_u64().unwrap_or(1);
        let things = area["things"].as_array_mut().context("things")?;
        let here = things.iter().any(|t| t["kind"] == "waypoint" && t["tag"] == tag.as_str());
        if !here {
            let id = things.iter().filter_map(|t| t["id"].as_u64()).map(|n| n + 1).chain([next, 1]).max().unwrap_or(1);
            things.push(json!({
                "id": id, "kind": "waypoint", "blueprint": "nw_waypoint001", "x": at.at[0], "y": at.at[1],
                "bearing": at.face.to_radians(), "outline": null, "tag": tag, "name": format!("Arrival from {}", name(from)),
                "vars": [], "fields": {},
            }));
            area["nextThingId"] = (id + 1).into();
        }
        book.new.insert(tag.clone(), *at);
    }
    Ok(lost)
}

fn away(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Exit `exit` in the copy `area`: the only one of its kind with its tag, else the closest within [`NEAR`].
fn find(area: &Value, original: &[Spot], exit: &Exit) -> Option<Found> {
    let removed = |k: &str| area["originals"]["removed"].as_array().is_some_and(|l| l.iter().any(|r| r == k));
    let list = LISTS.iter().find(|(k, _)| *k == exit.kind)?.1;
    let mut all: Vec<(f64, Found)> = original
        .iter()
        .filter(|s| s.kind == exit.kind && s.tag == exit.tag)
        .map(|s| (away(s.at, exit.at), crate::things::orig_key(list, s.n, &s.tag)))
        .filter(|(_, k)| !removed(k))
        .map(|(d, k)| (d, Found::Original(k)))
        .collect();
    for (i, t) in area["things"].as_array().into_iter().flatten().enumerate() {
        if t["kind"] != exit.kind.as_str() || t["tag"].as_str().unwrap_or_default() != exit.tag {
            continue;
        }
        let mut at = [&t["x"], &t["y"]].map(|v| v.as_f64().unwrap_or(f64::MAX));
        let outline: Vec<[f64; 2]> =
            t["outline"].as_array().into_iter().flatten().filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?])).collect();
        if !outline.is_empty() {
            at = [0, 1].map(|i| outline.iter().map(|p| p[i]).sum::<f64>() / outline.len() as f64);
        }
        all.push((away(at, exit.at), Found::Thing(i)));
    }
    if all.len() > 1 {
        all.retain(|(d, _)| *d < NEAR);
    }
    all.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, f)| f)
}

/// `v` as an object, made one when it is none.
fn object(v: &mut Value) -> Result<&mut Map<String, Value>> {
    if !v.is_object() {
        *v = json!({});
    }
    v.as_object_mut().context("an object")
}

/// The settings the editor changes on `found`.
fn fields_of<'a>(area: &'a mut Value, found: &Found) -> Result<&'a mut Map<String, Value>> {
    match found {
        Found::Thing(i) => object(&mut area["things"][*i]["fields"]),
        Found::Original(key) => {
            if !area["originals"].is_object() {
                area["originals"] = json!({ "removed": [], "moved": {}, "edited": {} });
            }
            let edited = object(&mut area["originals"]["edited"])?;
            let edit = object(edited.entry(key.clone()).or_insert(Value::Null))?;
            object(edit.entry("fields").or_insert(Value::Null))
        }
    }
}

/// Takes out an edit with nothing left in it: the editor would show the object as changed.
fn tidy(area: &mut Value, found: &Found) {
    let Found::Original(key) = found else { return };
    let Some(edited) = area["originals"]["edited"].as_object_mut() else { return };
    let Some(e) = edited.get_mut(key).and_then(Value::as_object_mut) else { return };
    if e.get("fields").and_then(Value::as_object).is_some_and(Map::is_empty) {
        e.remove("fields");
    }
    if e.is_empty() {
        edited.remove(key);
    }
}

/// The exits of the copy `name` as they were imported.
pub fn original(name: &str) -> Vec<Spot> {
    crate::import::original(name).and_then(|o| o.git).map_or_default(|g| spots::read(&g))
}

#[cfg(test)]
mod tests {
    use super::super::exits::tests::change;
    use super::*;

    const KEY: &str = "TriggerList:0:gate";

    fn waiting(to: &str, new: bool) -> Waiting {
        Waiting { change: change("gate", "c", to, new), was: String::new(), had: Vec::new(), stale: None, now: 0, made: new }
    }

    fn gate(to: &str) -> Vec<Spot> {
        vec![Spot { kind: "trigger", n: 0, tag: "gate".into(), at: [39.0, 20.0], to: to.into(), says: true, ..Spot::default() }]
    }

    fn name(r: &str) -> String {
        r.to_uppercase()
    }

    #[test]
    fn a_change_goes_into_a_copy_as_an_edit_and_comes_out_again() {
        let before = json!({ "name": "mine", "originals": { "removed": [], "moved": {}, "edited": { KEY: { "tag": "gate" } } } });
        let (mut copy, mut book, original) = (before.clone(), Book::default(), gate("in_b"));
        let a = wanted("a", &[waiting("in_c", false)], &[]);
        assert!(!book.has(&a) && a.others == ["c"]);
        assert!(fit(&mut copy, &mut book, &a, &original, &gate("in_b"), &name).unwrap().is_empty());
        assert_eq!(
            copy["originals"]["edited"][KEY]["fields"],
            json!({ "LinkedTo": "in_c", "LinkedToFlags": 2, "Type": 1, "TransitionDestin": "C" })
        );
        assert!(book.has(&a));
        fit(&mut copy, &mut book, &Wanted::default(), &original, &gate("in_b"), &name).unwrap();
        assert_eq!((copy, book), (before, Book::default()));
    }

    #[test]
    fn what_the_builder_set_since_stays_and_so_does_what_the_module_has_by_now() {
        let (original, a) = (gate("in_b"), wanted("a", &[waiting("in_c", false)], &[]));
        let made = || {
            let (mut copy, mut book) = (json!({}), Book::default());
            fit(&mut copy, &mut book, &a, &original, &gate("in_b"), &name).unwrap();
            (copy, book)
        };
        let (mut copy, mut book) = made();
        copy["originals"]["edited"][KEY]["fields"]["LinkedTo"] = "elsewhere".into();
        fit(&mut copy, &mut book, &Wanted::default(), &original, &gate("in_b"), &name).unwrap();
        assert_eq!(copy["originals"]["edited"][KEY]["fields"]["LinkedTo"], "elsewhere");
        let (mut copy, mut book) = made();
        fit(&mut copy, &mut book, &Wanted::default(), &original, &gate("in_c"), &name).unwrap();
        assert_eq!((copy["originals"]["edited"][KEY]["fields"]["LinkedTo"].as_str(), book), (Some("in_c"), Book::default()));
    }

    #[test]
    fn a_new_arrival_point_is_placed_once_and_taken_out_with_its_change() {
        let mut copy = json!({ "things": [{ "id": 4, "kind": "waypoint", "tag": "mine" }], "nextThingId": 5 });
        let (mut book, before) = (Book::default(), copy["things"].clone());
        let c = wanted("c", &[waiting("WP_c_1", true)], &[]);
        for _ in 0..2 {
            fit(&mut copy, &mut book, &c, &[], &[], &name).unwrap();
        }
        let things = copy["things"].as_array().unwrap();
        assert_eq!((things.len(), &things[1]["id"], &things[1]["name"]), (2, &json!(5), &json!("Arrival from A")));
        assert!((things[1]["bearing"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert!(crate::things::Thing::parse(&things[1]).is_ok());
        fit(&mut copy, &mut book, &Wanted::default(), &[], &[], &name).unwrap();
        assert_eq!(copy["things"], before);
    }

    #[test]
    fn an_exit_placed_in_the_editor_is_changed_there_and_one_taken_out_is_told() {
        let a = wanted("a", &[waiting("in_c", false)], &[]);
        let mut copy = json!({ "things": [{ "id": 1, "kind": "trigger", "tag": "gate", "x": 0, "y": 0,
            "outline": [[38, 19], [40, 19], [40, 21], [38, 21]] }] });
        fit(&mut copy, &mut Book::default(), &a, &[], &[], &name).unwrap();
        assert_eq!(copy["things"][0]["fields"]["LinkedTo"], "in_c");
        let mut copy = json!({ "originals": { "removed": [KEY] } });
        let mut book = Book::default();
        assert_eq!(fit(&mut copy, &mut book, &a, &gate("in_b"), &[], &name).unwrap(), ["gate"]);
        assert!(!book.has(&a));
    }
}
