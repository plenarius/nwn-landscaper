// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What an exit can start at or lead to in one area: its doors, waypoints and transitions, read from its own file.

use std::path::Path;

use anyhow::Result;
use mg_gff::Struct;
use nwn_bake::module::ModuleSource;
use serde::Serialize;

/// The game's own transition script: it goes where the exit says.
const PLAIN: &str = "nw_g0_transition";

/// The GIT list each kind is in.
pub(super) const LISTS: [(&str, &str); 3] = [("door", "Door List"), ("waypoint", "WaypointList"), ("trigger", "TriggerList")];

/// A door, a waypoint or a transition.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Spot {
    /// `door`, `waypoint` or `trigger`.
    pub kind: &'static str,
    /// Its place in the area's list of its kind.
    pub n: usize,
    /// Its tag.
    pub tag: String,
    /// Its name, when its file has one written out.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Where it is, in metres: a transition's middle.
    pub at: [f64; 2],
    /// Its height, in metres.
    pub z: f64,
    /// The way a door faces, in radians.
    #[serde(skip)]
    pub bearing: f64,
    /// A transition's outline, in metres.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shape: Vec<[f64; 2]>,
    /// The tag it leads to; empty when to none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// A script of its own that runs when somebody uses it, which may send them elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// Whether it names the place it leads to.
    #[serde(skip)]
    pub says: bool,
    /// Whether nothing else in the module has its tag, so an exit can lead to it.
    pub own: bool,
    /// The ways of travel that lead to a waypoint: `ship`, `portal`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<&'static str>,
}

fn hundredth(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The doors, waypoints and transitions of the area whose GIT is `git`. ([`Spot::own`] is for the caller to say.)
pub fn read(git: &Struct) -> Vec<Spot> {
    let mut out = Vec::new();
    for (kind, list) in LISTS {
        for (n, s) in git.list(list).unwrap_or(&[]).iter().enumerate() {
            let f = |l: &str| f64::from(s.float(l).unwrap_or(0.0));
            let text = |l: &str| s.string(l).map_or_default(|b| String::from_utf8_lossy(b).into_owned());
            let words = |l: &str| {
                s.locstring(l)
                    .and_then(|t| t.text(mg_core::Language::ENGLISH, mg_core::Gender::Male).map(|t| t.trim().to_string()))
                    .unwrap_or_default()
            };
            let to = text("LinkedTo");
            if kind == "trigger" && to.is_empty() && s.integer("Type") != Some(1) {
                continue;
            }
            let [mut x, mut y, z] =
                if kind == "door" { [f("X"), f("Y"), f("Z")] } else { [f("XPosition"), f("YPosition"), f("ZPosition")] };
            let mut spot = Spot { kind, n, tag: text("Tag"), ..Spot::default() };
            if kind == "trigger" {
                let at = |p: &Struct, l: &str| f64::from(p.float(l).unwrap_or(0.0));
                let points = s.list("Geometry").unwrap_or(&[]);
                spot.shape = points.iter().map(|p| [hundredth(x + at(p, "PointX")), hundredth(y + at(p, "PointY"))]).collect();
                if !points.is_empty() {
                    let n = points.len() as f64;
                    x += points.iter().map(|p| at(p, "PointX")).sum::<f64>() / n;
                    y += points.iter().map(|p| at(p, "PointY")).sum::<f64>() / n;
                }
            }
            if kind != "waypoint" {
                let own = ["OnClick", "ScriptOnEnter"].iter().filter_map(|l| s.resref(l)).map(|r| r.to_string());
                spot.script = own.into_iter().find(|r| !r.is_empty() && !r.eq_ignore_ascii_case(PLAIN));
                spot.says = s.locstring("TransitionDestin").is_some_and(|t| !t.strref.is_none()) || !words("TransitionDestin").is_empty();
                spot.to = to;
            }
            spot.bearing = f("Bearing");
            spot.name = words(if kind == "door" { "LocName" } else { "LocalizedName" });
            spot.at = [hundredth(x), hundredth(y)];
            spot.z = hundredth(z);
            out.push(spot);
        }
    }
    out
}

/// [`read`] of area `area` of the module at `path`.
pub fn of(path: &Path, area: &str) -> Result<Vec<Spot>> {
    Ok(ModuleSource::open(path)?.area(area)?.git.map_or_default(|g| read(&g.root)))
}

#[cfg(test)]
mod tests {
    use mg_gff::Value;

    use super::*;

    #[test]
    fn a_transition_is_at_its_middle_and_a_trigger_that_is_none_is_left_out() {
        let trigger = |kind: i32, script: &str| {
            let mut s = Struct::new(1);
            s.set("Tag", Value::String(b"gate".to_vec()));
            s.set("Type", Value::Int(kind));
            s.set("XPosition", Value::Float(10.0));
            s.set("YPosition", Value::Float(20.0));
            s.set("ScriptOnEnter", Value::resref(script.parse().unwrap()));
            let points = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]].map(|[x, y]| {
                let mut p = Struct::new(3);
                p.set("PointX", Value::Float(x));
                p.set("PointY", Value::Float(y));
                p
            });
            s.set("Geometry", Value::List(points.to_vec()));
            s
        };
        let mut git = Struct::new(0);
        git.set("TriggerList", Value::List(vec![trigger(0, ""), trigger(1, "NW_G0_Transition"), trigger(1, "toll")]));
        let all = read(&git);
        assert_eq!(
            all.iter().map(|s| (s.n, s.at, s.script.as_deref())).collect::<Vec<_>>(),
            [(1, [12.0, 21.0], None), (2, [12.0, 21.0], Some("toll"))]
        );
        assert_eq!(all[0].shape[2], [14.0, 22.0]);
    }
}
