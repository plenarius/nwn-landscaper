// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! An area's saved groups (nwn-landscaper-web's `groups.js`, from ajh-finux's fork): selections the builder kept under a name,
//! `groups: [{ id, name, members: ["object:3", "thing:7", "original:Door List:2"] }]`, the first member what the group turns
//! round. The editor alone uses them; the engine keeps them with the area's objects (the export's header, a canvas's pieces)
//! and checks them where it takes them in, never giving the game anything of them. An area without groups has no key.

use anyhow::{Result, bail, ensure};
use serde_json::Value;

/// The most members a group holds (the editor's `GROUP_MAX`).
const MEMBERS_MAX: usize = 1024;
/// The longest name (`GROUP_NAME_MAX`), in characters.
const NAME_MAX: usize = 80;

/// Whether `s` names a member: `object:<id>`, `thing:<id>` (a whole number without leading zeros) or `original:<key>`.
fn identity(s: &str) -> bool {
    let whole = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'));
    s.len() <= 300
        && (s.strip_prefix("object:").is_some_and(whole)
            || s.strip_prefix("thing:").is_some_and(whole)
            || s.strip_prefix("original:").is_some_and(|k| !k.is_empty()))
}

/// Checks `v`, an area's `groups`: a list of `{ id, name, members }`, each id 1 to 40 letters, digits, `-` or `_` and used once,
/// each name 1 to 80 characters on one line, each group 2 to 1024 members, and a member in one group at most.
pub fn check(v: &Value) -> Result<()> {
    let Some(list) = v.as_array() else { bail!("groups: a list") };
    let (mut ids, mut taken) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    for g in list {
        let id = g["id"].as_str().unwrap_or("");
        ensure!(
            (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "groups: an id is 1 to 40 letters, digits, - or _, not {}",
            g["id"]
        );
        ensure!(ids.insert(id), "groups: id {id} is given twice");
        let name = g["name"].as_str().unwrap_or("");
        ensure!(
            !name.trim().is_empty() && name.chars().count() <= NAME_MAX && !name.contains(['\n', '\r']),
            "groups: group {id}'s name is 1 to {NAME_MAX} characters on one line"
        );
        let Some(members) = g["members"].as_array() else { bail!("groups: group {id} has no members") };
        ensure!((2..=MEMBERS_MAX).contains(&members.len()), "groups: group {id} has 2 to {MEMBERS_MAX} members");
        for m in members {
            let m = m.as_str().filter(|m| identity(m));
            let Some(m) = m else { bail!("groups: group {id}'s members are object:, thing: or original: names") };
            ensure!(taken.insert(m), "groups: {m} is in two groups, or twice in one");
        }
    }
    Ok(())
}

/// `groups` (checked) cut down to the members `keep` keeps, as a canvas's piece takes them: those it holds. A group left with
/// fewer than two is none, as in the editor (`groups.js` tidy). None when no group is left.
pub fn kept(groups: &Value, keep: impl Fn(&str) -> bool) -> Option<Value> {
    let out: Vec<Value> = groups
        .as_array()?
        .iter()
        .filter_map(|g| {
            let members: Vec<Value> = g["members"].as_array()?.iter().filter(|m| m.as_str().is_some_and(&keep)).cloned().collect();
            (members.len() >= 2).then(|| {
                let mut g = g.clone();
                g["members"] = Value::Array(members);
                g
            })
        })
        .collect();
    (!out.is_empty()).then_some(Value::Array(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn groups_are_checked_as_the_editor_makes_them() {
        let good = json!([
            { "id": "g1a2", "name": "Inn", "members": ["object:2", "thing:1", "original:Door List:4"] },
            { "id": "rocks-2", "name": "Rocks by the well", "members": ["object:0", "object:10"] },
        ]);
        check(&good).unwrap();
        check(&json!([])).unwrap();
        for (bad, why) in [
            (json!({}), "a list"),
            (json!([{ "id": "a b", "name": "A", "members": ["object:1", "object:2"] }]), "an id"),
            (
                json!([{ "id": "a", "name": "A", "members": ["object:1", "object:2"] }, { "id": "a", "name": "B", "members": ["thing:1", "thing:2"] }]),
                "twice",
            ),
            (json!([{ "id": "a", "name": " ", "members": ["object:1", "object:2"] }]), "name"),
            (json!([{ "id": "a", "name": "A\nB", "members": ["object:1", "object:2"] }]), "name"),
            (json!([{ "id": "a", "name": "A", "members": ["object:1"] }]), "2 to"),
            (json!([{ "id": "a", "name": "A", "members": ["object:1", "object:01"] }]), "object:, thing:"),
            (json!([{ "id": "a", "name": "A", "members": ["object:1", "tree"] }]), "object:, thing:"),
            (json!([{ "id": "a", "name": "A", "members": ["object:1", "original:"] }]), "object:, thing:"),
            (json!([{ "id": "a", "name": "A", "members": ["object:1", "object:1"] }]), "two groups"),
            (
                json!([{ "id": "a", "name": "A", "members": ["object:1", "thing:1"] }, { "id": "b", "name": "B", "members": ["thing:1", "thing:2"] }]),
                "two groups",
            ),
        ] {
            let e = check(&bad).unwrap_err().to_string();
            assert!(e.contains(why), "{bad}: {e}");
        }
    }

    #[test]
    fn a_piece_keeps_the_members_it_holds_and_a_group_of_one_is_none() {
        let groups = json!([
            { "id": "inn", "name": "Inn", "members": ["object:2", "object:1", "thing:1"] },
            { "id": "pair", "name": "Pair", "members": ["object:5", "thing:9"] },
        ]);
        let here = |m: &str| ["object:1", "object:2", "thing:9"].contains(&m);
        assert_eq!(kept(&groups, here), Some(json!([{ "id": "inn", "name": "Inn", "members": ["object:2", "object:1"] }])));
        assert_eq!(kept(&groups, |_| false), None);
        assert_eq!(kept(&json!(null), |_| true), None);
    }
}
