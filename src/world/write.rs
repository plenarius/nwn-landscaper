// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The changes waiting in a world file, made in a copy of the module: exits, arrival points, captains, portals, their conversations
//! and the scripts those run. Everything else in the copy is as the module has it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result};
use mg_core::{ResRef, ResType};
use mg_gff::{Gff, Struct, Value};
use mg_module::instances::{Placement, instance, walk_waypoint, with_placing};
use mg_module::{Module, ModuleLocation};
use mg_resman::ResKey;
use mg_rules::GameData;

use super::exits::{Arrival, Waiting};
use super::file::{Person, Travel};
use super::folk::{self, Folk, Var, find};
use super::routes::Plan;
use super::spots;
use super::talk::{CAN_PAY, add_line, new_talk, words};

/// The ready-made scripts.
const SCRIPTS: [(&str, &str); 2] = [("wb_travel", include_str!("scripts/wb_travel.nss")), (CAN_PAY, include_str!("scripts/wb_canpay.nss"))];
/// The game's own blueprints for a new captain and a new portal that look like nobody's.
const PLAIN: [(&str, ResType, &str); 2] = [("ship", ResType::UTC, "nw_commale"), ("portal", ResType::UTP, "plc_portal")];
/// The script that starts a placeable's conversation when somebody uses it: the game's own.
const TALKS: &str = "nw_g0_convplac";

/// What is waiting, and what it is made in.
pub struct Changes<'a> {
    /// The exits.
    pub exits: &'a [Waiting],
    /// The routes.
    pub plan: &'a Plan,
    /// The module's captains and portals.
    pub folk: &'a [Folk],
    /// Every area's name.
    pub names: &'a BTreeMap<String, String>,
    /// The game, for blueprints and to compile the scripts.
    pub game: &'a GameData,
}

fn key(name: &str, kind: ResType) -> Result<ResKey> {
    Ok(ResKey::new(ResRef::from_str(name).with_context(|| format!("{name:?} is no file's name"))?, kind))
}

/// The file `name` of `m`.
fn gff(m: &Module, name: &str, kind: ResType) -> Result<Gff> {
    let k = key(name, kind)?;
    m.gff(&k).with_context(|| format!("the module has no {k}"))?.with_context(|| k.to_string())
}

/// The list `label` of `s`, made when there is none.
fn list<'a>(s: &'a mut Struct, label: &str) -> Result<&'a mut Vec<Struct>> {
    if s.list(label).is_none() {
        s.set(label, Value::List(Vec::new()));
    }
    s.list_mut(label).context("a list")
}

/// Makes the changes in `m`; the areas changed.
pub fn put(m: &mut Module, c: &Changes<'_>) -> Result<Vec<String>> {
    let live: Vec<&Waiting> = c.exits.iter().filter(|w| w.stale.is_none()).collect();
    let trips: Vec<_> = c.plan.waiting.iter().filter(|t| t.stale.is_none()).collect();
    let mut arrivals: BTreeMap<(&str, &str), (Arrival, &str)> = BTreeMap::new();
    for w in live.iter().filter(|w| w.made) {
        if let Some(new) = w.change.new {
            arrivals.insert((&w.change.into, &w.change.to), (new, &w.change.area));
        }
    }
    for t in trips.iter().filter(|t| t.made) {
        if let Some(new) = t.route.new {
            arrivals.insert((&t.route.into, &t.route.to), (new, &t.route.area));
        }
    }
    let mut areas: BTreeSet<&str> = live.iter().map(|w| w.change.area.as_str()).collect();
    areas.extend(arrivals.keys().map(|(r, _)| *r));
    areas.extend(c.plan.sets.keys().map(|(r, _, _)| r.as_str()));
    areas.extend(c.plan.people.iter().map(|(p, _)| p.area.as_str()));
    // (Every one is made before the first is put in: a look is taken from the module as it was.)
    let mut done = Vec::new();
    for r in &areas {
        let mut git = gff(m, r, ResType::GIT)?;
        exits(&mut git.root, r, &live, c.names)?;
        for ((area, kind, n), vars) in &c.plan.sets {
            let label = folk::LISTS.iter().find(|l| l.0 == kind).filter(|_| area == r).map(|l| l.1);
            if let Some(one) = label.and_then(|l| git.root.list_mut(l)?.get_mut(*n)) {
                vars.iter().for_each(|(name, to)| folk::set(one, name, &Var::Text(to.clone())));
            }
        }
        let mut more = Vec::new();
        for (p, offers) in c.plan.people.iter().filter(|(p, _)| p.area == *r) {
            let one = person(p, offers, &c.plan.travel, look(m, c, p)?)?;
            let label = if p.mode == "ship" { "Creature List" } else { "Placeable List" };
            more.push((label, one.id));
            list(&mut git.root, label)?.push(one);
        }
        for ((_, tag), (at, from)) in arrivals.iter().filter(|((area, _), _)| area == r) {
            let one = waypoint(tag, at, c.names.get(*from).map_or(from, |n| n.as_str()))?;
            more.push(("WaypointList", one.id));
            list(&mut git.root, "WaypointList")?.push(one);
        }
        done.push((key(r, ResType::GIT)?, git));
        // (The toolset keeps a comment for each object in a file beside it, in the same order.)
        if let Some(Ok(mut notes)) = m.gff(&key(r, ResType::GIC)?).filter(|_| !more.is_empty()) {
            for (label, id) in more {
                let mut note = Struct::new(id);
                note.set("Comment", Value::String(Vec::new()));
                list(&mut notes.root, label)?.push(note);
            }
            done.push((key(r, ResType::GIC)?, notes));
        }
    }
    for (name, lines) in &c.plan.adds {
        let mut talk = gff(m, name, ResType::DLG)?;
        lines.iter().for_each(|(n, says)| add_line(&mut talk, &c.plan.travel, *n, says));
        done.push((key(name, ResType::DLG)?, talk));
    }
    let mut scripts = BTreeSet::new();
    for (p, offers) in &c.plan.people {
        done.push((key(&p.talk, ResType::DLG)?, conversation(p, offers, &c.plan.travel)?));
        scripts.insert(c.plan.travel.go.as_str());
        if p.gold > 0 || !p.item.is_empty() {
            scripts.insert(CAN_PAY);
        }
    }
    for (k, g) in &done {
        m.set_gff(*k, g).with_context(|| k.to_string())?;
    }
    for (name, text) in SCRIPTS.into_iter().filter(|(n, _)| scripts.contains(n)) {
        // (The module's own of that name is the builder's.)
        if m.contains(&key(name, ResType::NCS)?) {
            continue;
        }
        m.set(key(name, ResType::NSS)?, text.as_bytes().to_vec());
        m.set(key(name, ResType::NCS)?, compile(c.game, name, text)?);
    }
    Ok(areas.into_iter().map(str::to_string).collect())
}

/// A script of [`SCRIPTS`], compiled.
fn compile(game: &GameData, name: &str, text: &str) -> Result<Vec<u8>> {
    let mut compiler = mg_script::Compiler::new(|n: &str, t: ResType| {
        if n.eq_ignore_ascii_case(name) && t == ResType::NSS {
            return Some(text.as_bytes().to_vec());
        }
        game.resman.get(&ResKey::new(ResRef::from_str(n).ok()?, t)).ok().map(std::borrow::Cow::into_owned)
    });
    // (A conditional script has no `main`.)
    compiler.set_require_entry_point(false);
    Ok(compiler.compile(name).map_err(|e| anyhow::anyhow!("{name}: {e}"))?.ncs)
}

/// Leads the exits of area `r` where `live` says.
fn exits(git: &mut Struct, r: &str, live: &[&Waiting], names: &BTreeMap<String, String>) -> Result<()> {
    for w in live.iter().filter(|w| w.change.area == r) {
        let c = &w.change;
        let label = spots::LISTS.iter().find(|(k, _)| *k == c.kind).map(|(_, l)| *l).context("an exit is a door or a transition")?;
        let one = git.list_mut(label).and_then(|l| l.get_mut(w.now)).context("the exit is gone")?;
        one.set("LinkedTo", Value::String(c.to.as_bytes().to_vec()));
        one.set("LinkedToFlags", Value::Byte(if c.target == "door" { 1 } else { 2 }));
        if c.kind == "trigger" {
            one.set("Type", Value::Int(1));
        }
        // (The place it names, if it names one, would be the one before.)
        if one.locstring("TransitionDestin").is_some_and(|t| !t.is_empty()) {
            one.set("TransitionDestin", words(names.get(&c.into).unwrap_or(&c.into)));
        }
    }
    Ok(())
}

/// A waypoint people from `from` arrive at.
fn waypoint(tag: &str, at: &Arrival, from: &str) -> Result<Struct> {
    let mut s = walk_waypoint(tag.as_bytes(), [at.at[0] as f32, at.at[1] as f32, at.z as f32]);
    let face = at.face.to_radians();
    s.set("TemplateResRef", Value::resref(ResRef::from_str("nw_waypoint001")?));
    s.set("LocalizedName", words(&format!("Arrival from {from}")));
    s.set("XOrientation", Value::Float(face.cos() as f32));
    s.set("YOrientation", Value::Float(face.sin() as f32));
    Ok(s)
}

/// What `p` looks like, as an object of an area: like the one of the module it names, or the game's own.
fn look(m: &Module, c: &Changes<'_>, p: &Person) -> Result<Struct> {
    let (_, kind, blueprint) = PLAIN.into_iter().find(|b| b.0 == p.mode).context("a captain or a portal")?;
    let like = p.like.as_ref().and_then(|l| find(c.folk, &l.area, &l.who));
    if let Some(o) = like {
        let label = folk::LISTS.iter().find(|l| l.0 == o.kind).map_or_default(|l| l.1);
        let git = gff(m, &o.area, ResType::GIT)?;
        return git.root.list(label).and_then(|l| l.get(o.n)).cloned().context("the one it looks like is gone");
    }
    let at = Placement { position: [0.0; 3], rotation: 0.0 };
    with_placing(c.game, Some(m), |placing, read| {
        let mut plain = read(key(blueprint, kind)?).with_context(|| format!("the game has no {blueprint}"))?;
        plain.set("TemplateResRef", Value::resref(ResRef::from_str(blueprint)?));
        instance(placing, kind, &plain, at, &[]).with_context(|| format!("placing {blueprint}"))
    })
}

/// `p` with the look `s`, offering `offers`.
fn person(p: &Person, offers: &[(u32, String, String)], how: &Travel, mut s: Struct) -> Result<Struct> {
    let ship = p.mode == "ship";
    let face = p.stands.face.to_radians();
    let float = |v: f64| Value::Float(v as f32);
    let [x, y, z] = folk::LISTS[usize::from(!ship)].3;
    for (label, v) in [(x, p.stands.at[0]), (y, p.stands.at[1]), (z, p.stands.z)] {
        s.set(label, float(v));
    }
    s.remove("UUID");
    s.set("Tag", Value::String(p.tag.as_bytes().to_vec()));
    s.set("Conversation", Value::resref(ResRef::from_str(&p.talk)?));
    s.set("Description", Value::LocString(mg_core::LocString::default()));
    s.set("Plot", Value::Byte(1));
    if ship {
        s.set("FirstName", words(&p.name));
        s.set("LastName", Value::LocString(mg_core::LocString::default()));
        s.set("XOrientation", float(face.cos()));
        s.set("YOrientation", float(face.sin()));
    } else {
        s.set("LocName", words(&p.name));
        s.set("Bearing", float(face));
        s.set("OnUsed", Value::resref(ResRef::from_str(TALKS)?));
        for (label, v) in [("Useable", 1), ("Static", 0), ("HasInventory", 0), ("Locked", 0)] {
            s.set(label, Value::Byte(v));
        }
    }
    let kept = |v: &Struct| v.string("Name").is_some_and(|n| how.keep.iter().any(|k| k.as_bytes() == n));
    let vars = s.list("VarTable").unwrap_or(&[]).iter().filter(|v| kept(v)).cloned().collect();
    s.set("VarTable", Value::List(vars));
    for (n, to, _) in offers {
        folk::set(&mut s, &format!("{}{n}", how.var), &Var::Text(to.clone()));
    }
    if p.gold > 0 {
        folk::set(&mut s, &how.gold, &Var::Int(p.gold));
    }
    if !p.item.is_empty() {
        folk::set(&mut s, &how.item, &Var::Text(p.item.clone()));
    }
    Ok(s)
}

/// What `p` says.
fn conversation(p: &Person, offers: &[(u32, String, String)], how: &Travel) -> Result<Gff> {
    let gold = (p.gold > 0).then(|| format!("{} gold", p.gold));
    let item = (!p.item.is_empty()).then(|| how.tickets.get(&p.item).unwrap_or(&p.item).clone());
    let price = [gold, item].into_iter().flatten().collect::<Vec<_>>().join(" and ");
    let ship = p.mode == "ship";
    let mut greet = if ship { "Where would you like to sail?" } else { "The portal shimmers." }.to_string();
    if !price.is_empty() {
        greet += &format!(" {} {price}.", if ship { "The fare is" } else { "It asks for" });
    }
    let refuse = format!("You need {price} to {}.", if ship { "sail with me" } else { "step through" });
    let offers: Vec<(u32, String)> = offers.iter().map(|(n, _, says)| (*n, says.clone())).collect();
    new_talk(how, &greet, (!price.is_empty()).then_some(&refuse), &offers, if ship { "Not today." } else { "Step away." })
}

/// Writes the module file at `path` with the changes to `out`; the areas changed.
pub fn copy(path: &Path, out: &Path, c: &Changes<'_>) -> Result<Vec<String>> {
    anyhow::ensure!(path.is_file(), "{} is a folder: only a module file can be copied yet", path.display());
    let same = std::fs::canonicalize(out).is_ok_and(|o| std::fs::canonicalize(path).is_ok_and(|p| p == o));
    anyhow::ensure!(!same, "the copy can't take the place of the module");
    let mut m = Module::open(path).map_err(|e| anyhow::anyhow!("opening {}: {e}", path.display()))?;
    let areas = put(&mut m, c)?;
    m.save_as(&ModuleLocation::Archive(out.to_path_buf())).map_err(|e| anyhow::anyhow!("writing {}: {e}", out.display()))?;
    Ok(areas)
}

#[cfg(test)]
mod tests {
    use mg_module::dialog;

    use super::super::exits::tests::change;
    use super::super::file::{Like, Route, World};
    use super::super::graph::tests::{area, module};
    use super::super::routes::plan;
    use super::super::talk::{lines, tests::talk};
    use super::*;

    fn set(m: &mut Module, name: &str, kind: ResType, root: Struct) {
        let mut g = Gff::new(*b"GIT ");
        g.root = root;
        m.set_gff(key(name, kind).unwrap(), &g).unwrap();
    }

    fn captain(at: f32) -> Struct {
        let mut s = Struct::new(4);
        for (l, v) in [("XPosition", at), ("YPosition", 10.0), ("ZPosition", 1.0)] {
            s.set(l, Value::Float(v));
        }
        s.set("Tag", Value::String(b"ada".to_vec()));
        s.set("FirstName", words("Ada"));
        s.set("Conversation", Value::resref(ResRef::from_str("sail").unwrap()));
        s.set("Appearance_Type", Value::Word(17));
        for (k, v) in [("wb_to_0", "at_c"), ("wb_to_1", "at_c"), ("SHIP", "x"), ("KEEP", "y")] {
            folk::set(&mut s, k, &Var::Text(v.into()));
        }
        s
    }

    #[test]
    fn a_copy_has_the_exits_the_routes_and_the_new_captain_and_nothing_else_is_changed() {
        let mut gate = Struct::new(1);
        gate.set("Tag", Value::String(b"gate".to_vec()));
        gate.set("TransitionDestin", words("B"));
        let mut git = Struct::new(0);
        git.set("Creature List", Value::List(vec![captain(10.0)]));
        git.set("TriggerList", Value::List(vec![gate]));
        let mut m = Module::new();
        set(&mut m, "a", ResType::GIT, git.clone());
        set(&mut m, "c", ResType::GIT, Struct::new(0));
        let mut notes = Struct::new(0);
        notes.set("WaypointList", Value::List(vec![]));
        set(&mut m, "c", ResType::GIC, notes);
        m.set_gff(key("sail", ResType::DLG).unwrap(), &talk()).unwrap();

        let info = module(vec![area("a", &[], &[]), area("c", &[("at_c", [30.0, 30.0])], &[])]);
        let folk = folk::read("a", &git, &|t| t.text(mg_core::Language::ENGLISH, mg_core::Gender::Male).map(std::borrow::Cow::into_owned));
        assert_eq!((folk.len(), &folk[0].name[..], &folk[0].talk[..]), (1, "Ada", "sail"));
        let at = Arrival { at: [20.0, 12.0], z: 2.0, face: 90.0 };
        let route = |id: &str| Route {
            id: id.into(),
            area: "a".into(),
            mode: "ship".into(),
            into: "c".into(),
            to: "WP_c_1".into(),
            lands: at.at,
            new: Some(at),
            who: None,
            person: None,
            says: "Off.".into(),
            moves: false,
            rest: serde_json::Map::new(),
        };
        let world = World {
            travel: Some(Travel { go: "wb_travel".into(), keep: vec!["KEEP".into()], ..Travel::default() }),
            routes: vec![Route { who: Some(folk[0].who()), ..route("r1") }, Route { person: Some("p1".into()), ..route("r2") }],
            people: vec![Person {
                id: "p1".into(),
                area: "c".into(),
                mode: "ship".into(),
                name: "Di".into(),
                tag: "wb_ship_1".into(),
                talk: "wb_ship_1".into(),
                stands: Arrival { at: [5.0, 6.0], z: 3.0, face: 0.0 },
                gold: 0,
                item: String::new(),
                like: Some(Like { area: "a".into(), who: folk[0].who() }),
                rest: serde_json::Map::new(),
            }],
            ..World::default()
        };
        m.set(key("wb_travel", ResType::NCS).unwrap(), b"own".to_vec());
        let plan = plan(&info, &folk, &world, &|_| Ok(Some(talk()))).unwrap();
        let mut c = change("gate", "c", "at_c", false);
        c.area = "a".into();
        let exits = [Waiting { change: c, was: String::new(), had: Vec::new(), stale: None, now: 0, made: false }];
        let game = GameData::new(mg_resman::ResMan::new(), mg_tlk::Tlk::new(mg_core::Language::ENGLISH));
        let names = BTreeMap::from([("a".to_string(), "Harbour".to_string()), ("c".to_string(), "Isle".to_string())]);
        let changes = Changes { exits: &exits, plan: &plan, folk: &folk, names: &names, game: &game };
        assert_eq!(put(&mut m, &changes).unwrap(), ["a", "c"]);

        let a = gff(&m, "a", ResType::GIT).unwrap().root;
        let gate = &a.list("TriggerList").unwrap()[0];
        assert_eq!((gate.string("LinkedTo"), gate.integer("Type"), gate.byte("LinkedToFlags")), (Some(&b"at_c"[..]), Some(1), Some(2)));
        assert_eq!(gate.get("TransitionDestin"), Some(&words("Isle")));
        let ada = folk::read("a", &a, &|_| None);
        assert_eq!(ada[0].to(&plan.travel).into_values().collect::<Vec<_>>(), ["at_c", "at_c", "WP_c_1"]);
        let sail = gff(&m, "sail", ResType::DLG).unwrap();
        assert_eq!(lines(&sail, &plan.travel).iter().map(|l| l.n).collect::<Vec<_>>(), [0, 1, 2]);

        let c = gff(&m, "c", ResType::GIT).unwrap().root;
        let new = &c.list("WaypointList").unwrap()[0];
        assert_eq!((new.string("Tag"), new.float("ZPosition")), (Some(&b"WP_c_1"[..]), Some(2.0)));
        assert_eq!(new.get("LocalizedName"), Some(&words("Arrival from Harbour")));
        // Di looks like Ada, stands where asked, and goes only where Di's own route does.
        let di = &c.list("Creature List").unwrap()[0];
        assert_eq!((di.word("Appearance_Type"), di.float("XPosition"), di.float("XOrientation")), (Some(17), Some(5.0), Some(1.0)));
        let of_di = &folk::read("c", &c, &|_| None)[0];
        assert_eq!(of_di.vars.keys().collect::<Vec<_>>(), ["KEEP", "wb_to_0"]);
        let own = gff(&m, "wb_ship_1", ResType::DLG).unwrap();
        assert_eq!(dialog::nodes(&own, dialog::Kind::Entry).len(), 1, "nothing to pay, so nobody is refused");
        // One comment for each object added, and the module's own script stays.
        let notes = gff(&m, "c", ResType::GIC).unwrap().root;
        assert_eq!((notes.list("WaypointList").unwrap().len(), notes.list("Creature List").unwrap().len()), (1, 1));
        assert_eq!(m.get(&key("wb_travel", ResType::NCS).unwrap()), Some(&b"own"[..]));
        // Read again, the module has it all.
        let after = [folk::read("a", &a, &|_| None), folk::read("c", &c, &|_| None)].concat();
        let info = module(vec![area("a", &[], &[]), area("c", &[("at_c", [30.0, 30.0]), ("WP_c_1", [20.0, 12.0])], &[])]);
        assert!(super::super::routes::plan(&info, &after, &world, &|n| gff(&m, n, ResType::DLG).map(Some)).unwrap().waiting.is_empty());
    }
}
