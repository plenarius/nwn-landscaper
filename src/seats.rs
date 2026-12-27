// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The placeables a player sits on, and the points of their walkmesh (`.pwk`) that say which way a sitter faces: from the seat's
//! centre towards the nearer point, turned with it, and east whichever way it is turned when it has none.
//!
//! What a seat is, in order: a placeable whose `OnUsed` script sits its user down (it calls `ActionSit`, in its source or
//! compiled); not one with a script that does something else; and, with no script or one that can't be read, a model
//! `placeables.2da` names for a seat ([`named_seat`]).

use mg_core::ResType;
use mg_resman::ResKey;
use mg_rules::{GameData, ObjectKind};

/// A seat, as the editor needs it to tell where a sitter faces.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Seat {
    /// Its model's use points ([`use_points`]).
    #[serde(rename = "use")]
    pub points: Vec<[f32; 2]>,
}

/// The seat a placeable of model `model` with the `OnUsed` script `script` (empty: none) is; None when nobody sits on it.
pub fn seat(game: &GameData, model: &str, script: &str) -> Option<Seat> {
    let on = match sits(game, script) {
        Sits::Yes { on } => on,
        Sits::No => return None,
        Sits::Unknown if named_seat(game, model) => None,
        Sits::InAnInclude if named_seat(game, model) && compiled(game, script).is_none_or(|c| c.sits) => None,
        Sits::Unknown | Sits::InAnInclude => return None,
    };
    let pwk = game.resman.get_named(on.as_deref().unwrap_or(model), ResType::PWK).ok();
    Some(Seat { points: pwk.map_or_else(Vec::new, |data| use_points(&data)) })
}

/// The points creatures use a placeable from, in the walkmesh `pwk`, by the server's own reading of the file: x and y in the
/// model's space (m), the first then the second. It reads line by line and takes a point's name by its place in the line, so a
/// name must be four characters, then `pwk_use01` or `pwk_use02` (or `pwk_dp_use_01`, `_02`); others are passed over. A dummy
/// node it passes over still gives its position to the point before it. With no first point the server uses neither.
pub fn use_points(pwk: &[u8]) -> Vec<[f32; 2]> {
    let mut points = [[0.0f32; 3]; 2];
    let (mut slot, mut mesh): (Option<usize>, bool) = (None, false);
    let mut lines = pwk.split(|&b| b == b'\n').map(<[u8]>::trim_ascii_start);
    while let Some(line) = lines.next() {
        let at = |from: usize, word: &[u8]| line.get(from..from + word.len()) == Some(word);
        if at(0, b"node") {
            mesh = at(4, b" trimesh ");
            if mesh {
                slot = None;
            } else if at(4, b" dummy ") {
                let number = if at(15, b"pwk_use") { Some(22) } else { at(15, b"pwk_dp_use_").then_some(26) };
                match number.and_then(|n| line.get(n..n + 2)) {
                    Some(b"01") => slot = Some(0),
                    Some(b"02") => slot = Some(1),
                    _ => {}
                }
            }
        } else if at(0, b"position") {
            if let Some(k) = slot {
                let text = String::from_utf8_lossy(&line[8..]);
                for (to, v) in
                    points[k].iter_mut().zip(text.split_whitespace().map_while(|v| v.parse().ok().filter(|v: &f32| v.is_finite())))
                {
                    *to = v;
                }
            }
        } else if mesh {
            if at(0, b"endnode") {
                (slot, mesh) = (None, false);
            } else if let Some(n) = [&b"verts"[..], b"vertices", b"faces"].iter().find_map(|w| line.strip_prefix(*w)) {
                // (The rows of a table are its own: none is read as a line of the file.)
                let n = String::from_utf8_lossy(n).split_whitespace().next().and_then(|n| n.parse::<usize>().ok());
                if let Some(last) = n.unwrap_or(0).checked_sub(1) {
                    lines.nth(last);
                }
            }
        }
    }
    points.iter().take_while(|p| **p != [0.0; 3]).map(|p| [p[0], p[1]]).collect()
}

/// What the script of a placeable does with its user.
#[derive(Debug, PartialEq)]
enum Sits {
    /// It sits them down: on the placeable itself, or on a seat it makes there, of model `on`.
    Yes {
        on: Option<String>,
    },
    /// Only a script it includes has a call that sits: compiled, it may or may not.
    InAnInclude,
    No,
    /// There is no script, or none that can be read (a module's own, with neither a checkout nor a service).
    Unknown,
}

fn sits(game: &GameData, script: &str) -> Sits {
    if script.is_empty() {
        return Sits::Unknown;
    }
    let Some(text) = crate::newscript::source(game, script).map(|t| code(&t)) else {
        return match game_compiled(game, script) {
            Some(c) if c.sits => Sits::Yes { on: made(game, &c) },
            Some(_) => Sits::No,
            None => Sits::Unknown,
        };
    };
    if calls(&text, "ActionSit") {
        let read = Script { sits: true, makes: calls(&text, "CreateObject"), strings: literals(&text) };
        return Sits::Yes { on: made(game, &read) };
    }
    let mut seen = std::collections::HashSet::new();
    let mut left = includes(&text);
    while let Some(name) = left.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(text) = crate::newscript::source(game, &name).map(|t| code(&t)) else { continue };
        if calls(&text, "ActionSit") {
            return Sits::InAnInclude;
        }
        left.extend(includes(&text));
    }
    Sits::No
}

/// What matters here of a script: whether it calls `ActionSit` and `CreateObject`, and its texts.
struct Script {
    sits: bool,
    makes: bool,
    strings: Vec<String>,
}

/// The model of the seat a sitting script makes for its user: a bench for two makes an invisible placeable on each half of it, turned as
/// it is, and its user sits on one of those. None: it makes none.
fn made(game: &GameData, script: &Script) -> Option<String> {
    script.strings.iter().filter(|s| script.makes && crate::newbp::resref_ok(s)).find_map(|s| {
        let bp = crate::things::blueprint(game, ResType::UTP, s).ok()??;
        crate::things::struct_model(game, ObjectKind::Placeable, &bp)
    })
}

/// Script `script` as the game's or a hak's compiled one.
fn game_compiled(game: &GameData, script: &str) -> Option<Script> {
    let key = ResKey { resref: mg_core::ResRef::from_str(script).ok()?, restype: ResType::NCS };
    read_compiled(&game.resman.get(&key).ok()?)
}

/// Script `script` compiled from its source: only what it uses of its includes is in it.
fn compiled(game: &GameData, script: &str) -> Option<Script> {
    read_compiled(&crate::newscript::compile(game, script)?)
}

fn read_compiled(ncs: &[u8]) -> Option<Script> {
    /// `ActionSit` and `CreateObject`, by their places in nwscript.nss.
    const SIT: u16 = 194;
    const CREATE: u16 = 243;
    let code = mg_script::ncs::decode(ncs).ok()?;
    let calls = |id: u16| code.iter().any(|i| matches!(i.arg, mg_script::ncs::Arg::Action { routine, .. } if routine == id));
    let strings = mg_script::ncs::strings(&code).map(|s| String::from_utf8_lossy(s).to_ascii_lowercase()).collect();
    Some(Script { sits: calls(SIT), makes: calls(CREATE), strings })
}

/// NWScript source `text` without its comments.
fn code(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    let mut out = String::with_capacity(text.len());
    let mut rest = &*text;
    while let Some(c) = rest.chars().next() {
        let skip = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if let Some(comment) = rest.strip_prefix("/*") {
            out.push(' ');
            comment.find("*/").map_or(rest.len(), |n| n + 4)
        } else {
            // (A text may hold what looks like a comment.)
            let n = if c == '"' { rest[1..].find(['"', '\n']).map_or(rest.len(), |n| n + 2) } else { c.len_utf8() };
            out.push_str(&rest[..n]);
            n
        };
        rest = &rest[skip..];
    }
    out
}

/// Whether source `code` has `name` followed by a bracket: a call of it.
fn calls(code: &str, name: &str) -> bool {
    code.match_indices(name).any(|(at, _)| {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        !code[..at].ends_with(word) && code[at + name.len()..].trim_start().starts_with('(')
    })
}

/// The texts in source `code`, lower case.
fn literals(code: &str) -> Vec<String> {
    code.lines().flat_map(|l| l.split('"').skip(1).step_by(2)).map(str::to_ascii_lowercase).collect()
}

/// The scripts source `code` includes.
fn includes(code: &str) -> Vec<String> {
    code.lines()
        .filter_map(|l| l.trim_start().strip_prefix("#include"))
        .filter_map(|l| l.split('"').nth(1))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Whether a row of `placeables.2da` with model `model` is named for a seat, by its label or its name.
fn named_seat(game: &GameData, model: &str) -> bool {
    crate::models::placeables(game)
        .is_ok_and(|list| list.iter().any(|p| p.model.eq_ignore_ascii_case(model) && (seat_name(&p.label) || seat_name(&p.name))))
}

/// Whether a placeable's name or label (`Bench, large`, `ThroneGood`, `Furniture - Stool`) is a seat's: not one lying on its side or
/// broken, nor something else with a seat in it ("Painting, old chair", "Table with chairs").
fn seat_name(name: &str) -> bool {
    const SEATS: &str = "chair armchair bench stool footstool ottoman throne couch sofa settee pew seat";
    const NOT: &str = "broken upended overturned overthrown toppled tipped table desk";
    let words = words(name);
    let has = |list: &str, w: &String| list.split(' ').any(|s| w == s || w.strip_suffix("es") == Some(s) || w.strip_suffix('s') == Some(s));
    // (What it is comes before what it has or stands on, and before a comma.)
    let head = self::words(name.split(',').next().unwrap_or(name));
    let is = head.iter().take_while(|w| !matches!(w.as_str(), "with" | "on" | "for" | "and")).any(|w| has(SEATS, w));
    is && !words.iter().any(|w| has(NOT, w))
}

/// The words of a name, lower case; `DwarfBench` is two.
fn words(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut before = ' ';
    for c in name.chars() {
        if !c.is_alphabetic() || (c.is_uppercase() && before.is_lowercase()) {
            out.push(String::new());
        }
        if c.is_alphabetic() {
            out.last_mut().expect("never empty").extend(c.to_lowercase());
        }
        before = c;
    }
    out.retain(|w| !w.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pwk(nodes: &[(&str, &str)]) -> Vec<u8> {
        let dummies: String = nodes.iter().map(|(n, p)| format!("node dummy {n}\n  parent x\n  position {p}\nendnode\n")).collect();
        format!("beginwalkmeshgeom x\n{dummies}endwalkmeshgeom x\n").into_bytes()
    }

    #[test]
    fn a_use_point_is_read_only_by_the_name_the_server_takes() {
        assert_eq!(use_points(&pwk(&[("X02_pwk_use01", "0 -0.35 0")])), [[0.0, -0.35]]);
        assert_eq!(use_points(&pwk(&[("ab__pwk_dp_use_01", "1 0 0"), ("ab__pwk_use02", "0 2 0")])), [[1.0, 0.0], [0.0, 2.0]]);
        for name in ["pwk_use01", "plc_x02_pwk_use01", "X02_PWK_use01", "X02_pwk_use03"] {
            assert!(use_points(&pwk(&[(name, "0 -0.35 0")])).is_empty(), "{name}");
        }
        // (without a first point the second isn't used)
        assert!(use_points(&pwk(&[("Can_pwk_use02", "0 -0.9 0")])).is_empty());
        assert!(use_points(&pwk(&[("X02_pwk_use01", "0 0 0"), ("X02_pwk_use02", "0 -0.9 0")])).is_empty());
    }

    #[test]
    fn a_dummy_passed_over_moves_the_point_before_it_and_a_mesh_ends_it() {
        assert_eq!(use_points(&pwk(&[("a01_pwk_use01", "0 1 0"), ("a01_pwk_use03", "0 3 0")])), [[0.0, 3.0]]);
        let mut both = pwk(&[("a01_pwk_use01", "0 1 0")]);
        both.extend(
            b"node trimesh a01_wg\r\n  position 5 5 5\r\n  verts 2\r\nposition 1 1 1\r\nposition 2 2 2\r\n  faces 0\r\nendnode\r\n",
        );
        assert_eq!(use_points(&both), [[0.0, 1.0]]);
    }

    #[test]
    fn a_name_is_a_seats_when_it_says_what_the_thing_is() {
        for name in [
            "Chair",
            "Bench, large",
            "ThroneGood",
            "ChairSea",
            "new:Bench A",
            "Furniture - Stool, Two-Shaded Wood",
            "X-frame chair, mauve cushion (5)",
            "Stone bench with cloth",
            "Armchair, tan (B)",
            "Benches",
        ] {
            assert!(seat_name(name), "{name}");
        }
        for name in [
            "BrokenChair1",
            "new:Bench, overthrown",
            "Upended stool 2",
            "Painting, old chair",
            "Table with chairs",
            "Table and chair",
            "Toadstool",
            "Workbench",
            "Post, Wood",
            "Statue on throne",
            "",
            "****",
        ] {
            assert!(!seat_name(name), "{name}");
        }
    }

    #[test]
    fn a_script_sits_its_user_by_what_it_calls_not_by_what_its_comments_say() {
        let sits = |text: &str| calls(&code(text.as_bytes()), "ActionSit");
        assert!(sits("void main() { AssignCommand(GetLastUsedBy(), ActionSit (OBJECT_SELF)); }"));
        assert!(!sits("// ActionSit(oChair)\nvoid main() { /* ActionSit(o) */ MyActionSit(1); }"));
        assert!(sits("string s = \"// no comment\"; void main() { ActionSit(o); }"));
        let two = code(b"#include \"MY_lib\" // the library\nvoid main() { CreateObject(1, \"plc_InvisObj\", l); }");
        assert_eq!((includes(&two), literals(&two)), (vec!["my_lib".to_string()], vec!["my_lib".to_string(), "plc_invisobj".to_string()]));
    }

    #[test]
    #[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test -- --ignored"]
    fn the_games_seats_are_told_from_its_other_placeables() {
        let game = crate::models::game().expect("this test needs the game's files (NWN_ROOT)");
        let chair = seat(game, "plc_x02", "").expect("a chair is a seat");
        assert!(chair.points.len() == 1 && chair.points[0][1] < -0.3, "{chair:?}");
        assert!(seat(game, "plc_x02", "nw_o2_classlow").is_none(), "a script that does something else");
        assert!(seat(game, "plc_x02", "no_such_script").is_some());
        assert!(seat(game, "plc_c05", "").is_none(), "a boulder");
        assert!(seat(game, "plc_c05", "x2_plc_used_sit").is_some(), "a boulder that sits people");
        assert!(seat(game, "plc_x0_ott", "").unwrap().points.is_empty(), "the ottoman has no point");
        assert!(read_compiled(&game.resman.get_named("x2_plc_used_sit", ResType::NCS).unwrap()).unwrap().sits);
    }
}
