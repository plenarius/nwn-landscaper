// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The world file (docs/DESIGN-world.md, "The world file"): where a module's areas are, and the ways only its scripts make. Every
//! key it doesn't know is kept, so a newer program's or another tool's own survive a save.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha1::Digest;

use super::exits::{Arrival, Change};

/// The version this program reads and writes.
const VERSION: u64 = 1;

/// A spot on the world map: degrees on a planet, kilometres on a flat map.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Pin {
    /// On a planet.
    Degrees {
        /// North of the equator.
        lat: f64,
        /// East of the prime meridian.
        lon: f64,
    },
    /// On a flat map.
    Flat {
        /// East, in kilometres.
        x: f64,
        /// North, in kilometres.
        y: f64,
    },
}

/// Areas laid out together in metres.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Place {
    /// Its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where it is on the world map; None while it is on none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin: Option<Pin>,
    /// What this program doesn't know.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// What the file says of an area.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Spot {
    /// The place it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// Its south-west corner, in metres from the place's pin: x east, y north.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    /// 0 the surface, below 0 underground, above 0 over it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub level: i64,
    /// The area it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inside: Option<String>,
    /// Its region.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Its own spot on the world map, over its place's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin: Option<Pin>,
    /// What this program doesn't know.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes the field by reference")]
fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// A way only a script makes, such as a ship or a portal.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Way {
    /// The area it leaves.
    pub from: String,
    /// The area it leads to.
    pub to: String,
    /// `ship`, `portal`, `climb`, `passage`, `hidden`, or a word of the builder's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The rest (`at`, `lands`, `who`, `cost`, `ticket`, `note`...), handed on as it is.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// How the module makes its ships and portals. The default is the ready-made scripts ([`super::write`]).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Travel {
    /// The variables of a captain or portal that name the waypoints it goes to: this and a number.
    pub var: String,
    /// The script a conversation's line runs to go there.
    pub go: String,
    /// The parameter of that script that has the number.
    pub param: String,
    /// The variable with the price in gold.
    pub gold: String,
    /// The variable with the tag of the item it takes.
    pub item: String,
    /// The items it can take: a name for each tag.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tickets: BTreeMap<String, String>,
    /// The variables a new one keeps of the one it looks like.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keep: Vec<String>,
    /// What this program doesn't know.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Default for Travel {
    fn default() -> Travel {
        Travel {
            var: "wb_to_".into(),
            go: "wb_travel".into(),
            param: "n".into(),
            gold: "wb_gold".into(),
            item: "wb_item".into(),
            tickets: BTreeMap::new(),
            keep: Vec::new(),
            rest: Map::new(),
        }
    }
}

/// A captain or a portal of the module: found again by its place in the list, or by its tag close to where it was.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Who {
    /// `creature` or `placeable`.
    pub kind: String,
    /// Its place in the area's list of its kind.
    pub n: usize,
    /// Its tag.
    #[serde(default)]
    pub tag: String,
    /// Where it is, in metres.
    pub at: [f64; 2],
    /// Its name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// A new route by ship or portal.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Route {
    /// Its name in this file.
    pub id: String,
    /// The area it leaves.
    pub area: String,
    /// `ship` or `portal`.
    pub mode: String,
    /// The area it leads to.
    pub into: String,
    /// The tag of the waypoint one arrives at.
    pub to: String,
    /// Where that is, in metres.
    pub lands: [f64; 2],
    /// That waypoint, when it has to be added.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<Arrival>,
    /// The captain or portal of the module that offers it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub who: Option<Who>,
    /// The new one that does: its id in `people`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// What the player says to go there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub says: String,
    /// Whether it takes the place of the portal's only destination.
    #[serde(default, rename = "move", skip_serializing_if = "std::ops::Not::not")]
    pub moves: bool,
    /// What this program doesn't know.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Whose look a new captain or portal has.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Like {
    /// The area that one is in.
    pub area: String,
    /// That one.
    #[serde(flatten)]
    pub who: Who,
}

/// A new captain or portal. One without a route is left out of the module.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Person {
    /// Its name in this file.
    pub id: String,
    /// The area it stands in.
    pub area: String,
    /// `ship` or `portal`.
    pub mode: String,
    /// Its name.
    pub name: String,
    /// Its tag.
    pub tag: String,
    /// Its conversation.
    pub talk: String,
    /// Where it stands and the way it faces.
    #[serde(flatten)]
    pub stands: Arrival,
    /// Its price in gold.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gold: i64,
    /// The tag of the item it takes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub item: String,
    /// Whose look it has; the game's own commoner or portal when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub like: Option<Like>,
    /// What this program doesn't know.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// A finding somebody looked at and left on purpose.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Meant {
    /// The finding's kind.
    pub kind: String,
    /// Its area.
    pub area: String,
    /// The tag of the exit it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// The other area it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// A world file.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct World {
    /// `nwn-world`.
    pub format: String,
    /// [`VERSION`].
    pub version: u64,
    /// The places, by id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub places: BTreeMap<String, Place>,
    /// The areas, by resref in lower case.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub areas: BTreeMap<String, Spot>,
    /// The ways only scripts make.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ways: Vec<Way>,
    /// The exits led elsewhere that the module doesn't have yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exits: Vec<Change>,
    /// How the module makes its ships and portals; None for the ready-made scripts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub travel: Option<Travel>,
    /// The routes by ship and portal that the module doesn't have yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<Route>,
    /// The captains and portals they need.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Person>,
    /// The findings left on purpose.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meant: Vec<Meant>,
    /// What this program doesn't know, and `name`, `planet`, `map` and `regions`, which only the page reads.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Default for World {
    fn default() -> World {
        World {
            format: "nwn-world".into(),
            version: VERSION,
            places: BTreeMap::new(),
            areas: BTreeMap::new(),
            ways: Vec::new(),
            exits: Vec::new(),
            travel: None,
            routes: Vec::new(),
            people: Vec::new(),
            meant: Vec::new(),
            rest: Map::new(),
        }
    }
}

impl World {
    /// How the module makes its ships and portals.
    pub fn travel(&self) -> Travel {
        self.travel.clone().unwrap_or_default()
    }

    /// The waypoints that the changes waiting add: the area and the tag of each.
    pub fn made(&self) -> Vec<(String, String)> {
        let exits = self.exits.iter().filter(|c| c.new.is_some()).map(|c| (c.into.clone(), c.to.clone()));
        exits.chain(self.routes.iter().filter(|r| r.new.is_some()).map(|r| (r.into.clone(), r.to.clone()))).collect()
    }

    /// Where the new captains and portals of area `r` stand.
    pub fn people_in(&self, r: &str) -> impl Iterator<Item = [f64; 2]> {
        self.people.iter().filter(move |p| p.area == r).map(|p| p.stands.at)
    }

    /// Reads a world file's text. A file of another format or a newer version is refused, never guessed at.
    pub fn parse(text: &str) -> Result<World> {
        let v: Value = serde_json::from_str(text).context("the world file is not JSON")?;
        anyhow::ensure!(v["format"] == "nwn-world", "this is not a world file (its format is not nwn-world)");
        let version = v["version"].as_u64().context("the world file has no version")?;
        anyhow::ensure!(version <= VERSION, "the world file is version {version}, and this Landscaper reads up to {VERSION}: update it");
        serde_json::from_value(v).context("the world file can't be read")
    }

    /// The world file at `path` and its version, which a save names ([`World::save`]); none and an empty version when there is none.
    pub fn open(path: &Path) -> Result<(Option<World>, String)> {
        let Some(text) = read(path)? else { return Ok((None, String::new())) };
        Ok((Some(World::parse(&text).with_context(|| path.display().to_string())?), version_of(&text)))
    }

    /// Writes the file at `path`, whose version was `base` when it was read; the file before it is kept as `.bak`. [`Stale`] when it
    /// has changed since.
    pub fn save(&self, path: &Path, base: &str) -> Result<()> {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        self.check()?;
        let old = read(path)?;
        if old.as_deref().map_or_default(version_of) != base {
            return Err(Stale.into());
        }
        let text = self.text()?;
        if let Some(old) = old {
            // (Read back first: a file this program can't read is never written over.)
            World::parse(&old)?;
            if old == text {
                return Ok(());
            }
            crate::atomic::write(&path.with_extension("json.bak"), old.as_bytes())?;
        }
        crate::atomic::write(path, text.as_bytes())
    }

    /// Refuses names that can't be an area's or a place's: they reach paths and other programs.
    fn check(&self) -> Result<()> {
        let plain = |s: &str| {
            !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        };
        for k in self.areas.keys().chain(self.places.keys()) {
            anyhow::ensure!(plain(k), "{k:?} can't be an area or a place: lower case letters, digits, _ and - only");
        }
        for c in &self.exits {
            let tag = !c.to.is_empty() && c.to.len() <= 32 && !c.to.contains(char::is_whitespace);
            let known = ["door", "trigger"].contains(&c.kind.as_str()) && ["door", "waypoint"].contains(&c.target.as_str());
            anyhow::ensure!(tag && known, "the change to an exit of {:?} can't be kept: it leads to {:?}", c.area, c.to);
        }
        // (These become files and variables of the module.)
        let resref = |s: &str| plain(s) && s.len() <= 16 && !s.contains('-');
        let mode = |s: &str| ["ship", "portal"].contains(&s);
        for r in &self.routes {
            let tag = !r.to.is_empty() && r.to.len() <= 32 && !r.to.contains(char::is_whitespace);
            anyhow::ensure!(tag && mode(&r.mode), "the route {:?} can't be kept: it leads to {:?}", r.id, r.to);
            anyhow::ensure!(r.who.is_some() != r.person.is_some(), "the route {:?} has to be offered by one captain or portal", r.id);
        }
        for p in &self.people {
            anyhow::ensure!(resref(&p.talk) && resref(&p.tag) && mode(&p.mode), "{:?} can't be kept: its tag is {:?}", p.name, p.tag);
        }
        if let Some(t) = &self.travel {
            anyhow::ensure!(resref(&t.go) && !t.var.is_empty() && !t.param.is_empty(), "travel names no script, variable or parameter");
        }
        Ok(())
    }

    /// The file's text: an area, a place, a way, an exit, a route or a finding a line, always in the same order, so one change is a difference of one line.
    fn text(&self) -> Result<String> {
        const FIRST: [&str; 14] = [
            "format", "version", "name", "planet", "map", "regions", "places", "areas", "ways", "exits", "people", "routes", "travel",
            "meant",
        ];
        let Value::Object(all) = serde_json::to_value(self)? else { anyhow::bail!("a world file is an object") };
        let mut keys: Vec<&String> = all.keys().collect();
        keys.sort_by_key(|k| (FIRST.iter().position(|f| f == k).unwrap_or(FIRST.len()), *k));
        let mut out = Vec::new();
        for k in keys {
            let lines: Vec<String> = match &all[k] {
                Value::Object(o) if ["regions", "places", "areas"].contains(&k.as_str()) => {
                    o.iter().map(|(name, v)| format!("    {}: {v}", Value::from(name.as_str()))).collect()
                }
                Value::Array(l) => l.iter().map(|v| format!("    {v}")).collect(),
                v => {
                    out.push(format!("  {}: {v}", Value::from(k.as_str())));
                    continue;
                }
            };
            let (open, close) = if all[k].is_array() { ('[', ']') } else { ('{', '}') };
            let inside = if lines.is_empty() { String::new() } else { format!("\n{}\n  ", lines.join(",\n")) };
            out.push(format!("  {}: {open}{inside}{close}", Value::from(k.as_str())));
        }
        Ok(format!("{{\n{}\n}}\n", out.join(",\n")))
    }
}

/// The world file changed after it was read.
#[derive(Debug)]
pub struct Stale;

impl std::fmt::Display for Stale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the world file was changed since this page read it")
    }
}

impl std::error::Error for Stale {}

/// The text at `path`; None when there is none.
fn read(path: &Path) -> Result<Option<String>> {
    match crate::atomic::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// A file's version: a digest of its text.
fn version_of(text: &str) -> String {
    sha1::Sha1::digest(text).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_file_keeps_what_it_does_not_know() {
        let text = r#"{ "format": "nwn-world", "version": 1, "name": "Isles", "x-tool": { "a": 1 },
            "places": { "coast": { "name": "Coast", "pin": { "lat": 54.2, "lon": -12.5 }, "elevation": 12 } },
            "areas": { "harbour": { "place": "coast", "at": [0, -40.5], "z": 5 }, "tavern": { "inside": "harbour" } },
            "ways": [{ "from": "harbour", "to": "isle", "kind": "ship", "who": "the captain", "x-from": "script" }],
            "meant": [{ "kind": "one_way", "area": "harbour", "to": "isle" }] }"#;
        let w = World::parse(text).unwrap();
        assert_eq!(w.places["coast"].pin, Some(Pin::Degrees { lat: 54.2, lon: -12.5 }));
        assert_eq!((w.areas["harbour"].at, w.areas["tavern"].inside.as_deref()), (Some([0.0, -40.5]), Some("harbour")));
        // (0 and 0.0 are the same number written two ways.)
        let numbers = text.replace("[0, -40.5]", "[0.0, -40.5]");
        assert_eq!(serde_json::to_value(&w).unwrap(), serde_json::from_str::<Value>(&numbers).unwrap());
    }

    #[test]
    fn another_format_or_a_newer_version_is_refused() {
        for (text, why) in [
            ("[]", "not a world file"),
            (r#"{ "format": "nwn-world" }"#, "no version"),
            (r#"{ "format": "nwn-world", "version": 2 }"#, "version 2"),
            ("{", "not JSON"),
        ] {
            let e = format!("{:#}", World::parse(text).unwrap_err());
            assert!(e.contains(why), "{text}: {e}");
        }
    }

    #[test]
    fn no_file_is_no_world() {
        let (w, version) = World::open(Path::new("/nowhere/world.json")).unwrap();
        assert!(w.is_none() && version.is_empty());
    }

    #[test]
    fn a_save_keeps_the_file_before_it_and_refuses_an_older_one() {
        let dir = std::env::temp_dir().join(format!("ls-world-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("isles.json");
        let mut w = World::default();
        w.areas.insert("harbour".into(), Spot { place: Some("coast".into()), at: Some([0.0, 160.0]), ..Spot::default() });
        w.rest.insert("x-tool".into(), 7.into());
        w.save(&path, "").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\n    \"harbour\": {\"place\":\"coast\",\"at\":[0.0,160.0]}\n"), "{text}");
        assert!(text.ends_with("  \"x-tool\": 7\n}\n"), "{text}");
        let (read, version) = World::open(&path).unwrap();
        assert_eq!(serde_json::to_value(read.unwrap()).unwrap(), serde_json::to_value(&w).unwrap());
        w.areas.clear();
        // From before the first save, and from another version: refused, and the file is as it was.
        for old in ["", "0123"] {
            assert!(w.save(&path, old).unwrap_err().is::<Stale>());
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        w.save(&path, &version).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("isles.json.bak")).unwrap(), text);
        // A name that would leave the folder, and a file this program can't read, which is never written over.
        w.areas.insert("../up".into(), Spot::default());
        let (_, version) = World::open(&path).unwrap();
        assert!(w.save(&path, &version).is_err());
        std::fs::write(&path, r#"{ "format": "nwn-world", "version": 9 }"#).unwrap();
        assert!(World::open(&path).is_err());
        assert!(World::default().save(&path, &version_of(r#"{ "format": "nwn-world", "version": 9 }"#)).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
