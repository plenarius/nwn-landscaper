// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The captains and portals of a module: the creatures and placeables with numbered variables that name a waypoint each.

use std::collections::BTreeMap;

use mg_core::LocString;
use mg_gff::{Struct, Value};
use serde::{Deserialize, Serialize};

use super::exits::{NEAR, apart};
use super::file::{Travel, Who};

/// The GIT list each kind is in, and where its name and its place are.
pub(super) const LISTS: [(&str, &str, &[&str], [&str; 3]); 2] = [
    ("creature", "Creature List", &["FirstName", "LastName"], ["XPosition", "YPosition", "ZPosition"]),
    ("placeable", "Placeable List", &["LocName"], ["X", "Y", "Z"]),
];

/// A variable's value.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Var {
    /// A whole number.
    Int(i64),
    /// A text.
    Text(String),
}

/// Somebody or something with numbered variables, so perhaps a captain or a portal.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Folk {
    /// Its area.
    pub area: String,
    /// `creature` or `placeable`.
    pub kind: String,
    /// Its place in the area's list of its kind.
    pub n: usize,
    /// Its tag.
    pub tag: String,
    /// Where it is, in metres.
    pub at: [f64; 2],
    /// Its name.
    pub name: String,
    /// Its conversation, in lower case; empty when it has none.
    pub talk: String,
    /// Its variables.
    pub vars: BTreeMap<String, Var>,
}

/// The variables of `s` that are numbers or texts.
fn vars(s: &Struct) -> BTreeMap<String, Var> {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let mut out = BTreeMap::new();
    for v in s.list("VarTable").unwrap_or(&[]) {
        let value = match v.get("Value") {
            Some(Value::Int(n)) => Var::Int((*n).into()),
            Some(Value::String(b)) => Var::Text(text(b)),
            _ => continue,
        };
        if let Some(name) = v.string("Name") {
            out.insert(text(name), value);
        }
    }
    out
}

/// Those of area `area`, whose GIT is `git`; `words` gives a text the game's language.
pub fn read(area: &str, git: &Struct, words: &dyn Fn(&LocString) -> Option<String>) -> Vec<Folk> {
    let mut out = Vec::new();
    for (kind, list, names, place) in LISTS {
        for (n, s) in git.list(list).unwrap_or(&[]).iter().enumerate() {
            let vars = vars(s);
            let numbered =
                |(k, v): (&String, &Var)| k.ends_with(|c: char| c.is_ascii_digit()) && matches!(v, Var::Text(t) if !t.is_empty());
            if !vars.iter().any(numbered) {
                continue;
            }
            let tag = s.string("Tag").map_or_default(|t| String::from_utf8_lossy(t).into_owned());
            let name: Vec<String> = names.iter().filter_map(|l| words(s.locstring(l)?)).collect();
            let name = name.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
            let at = [0, 1].map(|i| (f64::from(s.float(place[i]).unwrap_or(0.0)) * 100.0).round() / 100.0);
            out.push(Folk {
                area: area.into(),
                kind: kind.into(),
                n,
                at,
                name: if name.is_empty() { tag.clone() } else { name },
                tag,
                talk: s.resref("Conversation").map_or_default(|r| r.to_string().to_ascii_lowercase()),
                vars,
            });
        }
    }
    out
}

impl Folk {
    /// The waypoint each of its numbers names, the way `how` says; none when it is no captain or portal.
    pub fn to(&self, how: &Travel) -> BTreeMap<u32, &str> {
        let number = |k: &str| {
            let d = k.strip_prefix(how.var.as_str())?;
            d.bytes().all(|b| b.is_ascii_digit()).then(|| d.parse().ok())?
        };
        self.vars
            .iter()
            .filter_map(|(k, v)| match v {
                Var::Text(t) if !t.is_empty() => Some((number(k)?, t.as_str())),
                _ => None,
            })
            .collect()
    }

    /// `ship` or `portal`.
    pub fn mode(&self) -> &'static str {
        if self.kind == "creature" { "ship" } else { "portal" }
    }

    /// Its price in gold.
    pub fn gold(&self, how: &Travel) -> i64 {
        match self.vars.get(&how.gold) {
            Some(Var::Int(n)) => *n,
            _ => 0,
        }
    }

    /// The tag of the item it takes.
    pub fn item(&self, how: &Travel) -> &str {
        match self.vars.get(&how.item) {
            Some(Var::Text(t)) => t,
            _ => "",
        }
    }

    /// It, as the world file names it.
    pub fn who(&self) -> Who {
        Who { kind: self.kind.clone(), n: self.n, tag: self.tag.clone(), at: self.at, name: self.name.clone() }
    }

    /// Whether it is `who` by its tag and place, wherever it is in the list.
    fn same(&self, who: &Who) -> bool {
        self.kind == who.kind && self.tag == who.tag && apart(self.at, who.at) < NEAR
    }
}

/// `who` of area `area` among `all`: the one in its place in the list, else the closest one like it.
pub fn find<'a>(all: &'a [Folk], area: &str, who: &Who) -> Option<&'a Folk> {
    let like = || all.iter().filter(|o| o.area == area && o.same(who));
    let close = |a: &&Folk, b: &&Folk| apart(a.at, who.at).total_cmp(&apart(b.at, who.at));
    like().find(|o| o.n == who.n).or_else(|| like().min_by(close))
}

/// Everybody of its kind who has the conversation of `one`, so what is added to it.
pub fn sharing<'a>(all: &'a [Folk], one: &'a Folk) -> Vec<&'a Folk> {
    if one.talk.is_empty() {
        return vec![one];
    }
    all.iter().filter(|o| o.kind == one.kind && o.talk == one.talk).collect()
}

/// Sets variable `name` of `s`.
pub(super) fn set(s: &mut Struct, name: &str, value: &Var) {
    let mut v = Struct::new(0);
    v.set("Name", Value::String(name.as_bytes().to_vec()));
    let (kind, value) = match value {
        Var::Int(n) => (1, Value::Int(i32::try_from(*n).unwrap_or(i32::MAX))),
        Var::Text(t) => (3, Value::String(t.as_bytes().to_vec())),
    };
    v.set("Type", Value::Dword(kind));
    v.set("Value", value);
    if s.list("VarTable").is_none() {
        s.set("VarTable", Value::List(Vec::new()));
    }
    let Some(list) = s.list_mut("VarTable") else { return };
    match list.iter_mut().find(|e| e.string("Name") == Some(name.as_bytes())) {
        Some(e) => *e = v,
        None => list.push(v),
    }
}
