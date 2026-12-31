// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The world file (docs/DESIGN-world.md, "The world file"): where a module's areas are, and the ways only its scripts make. Every
//! key it doesn't know is kept, so a newer program's or another tool's own survive a save.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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
            meant: Vec::new(),
            rest: Map::new(),
        }
    }
}

impl World {
    /// Reads a world file's text. A file of another format or a newer version is refused, never guessed at.
    pub fn parse(text: &str) -> Result<World> {
        let v: Value = serde_json::from_str(text).context("the world file is not JSON")?;
        anyhow::ensure!(v["format"] == "nwn-world", "this is not a world file (its format is not nwn-world)");
        let version = v["version"].as_u64().context("the world file has no version")?;
        anyhow::ensure!(version <= VERSION, "the world file is version {version}, and this Landscaper reads up to {VERSION}: update it");
        serde_json::from_value(v).context("the world file can't be read")
    }

    /// The world file at `path`; None when there is none.
    pub fn open(path: &Path) -> Result<Option<World>> {
        match crate::atomic::read_to_string(path) {
            Ok(text) => World::parse(&text).with_context(|| path.display().to_string()).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }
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
        assert!(World::open(Path::new("/nowhere/world.json")).unwrap().is_none());
    }
}
