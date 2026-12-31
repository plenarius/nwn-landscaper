// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The conversations of captains and portals: the destinations one offers, a line for one more, and a new conversation.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use mg_core::{Codepage, Gender, Language, LocString, ResRef, ResType};
use mg_gff::{Gff, Struct, Value};
use mg_module::dialog::{self, Kind, Parent};
use mg_module::nasher::Package;
use mg_resman::ResKey;
use nwn_bake::module::{ModuleSource, read_gff};

use super::file::Travel;

/// Whether somebody can pay (`scripts/wb_canpay.nss`).
pub(super) const CAN_PAY: &str = "wb_canpay";

/// `text` as a localised text of the game's.
pub(super) fn words(text: &str) -> Value {
    Value::LocString(LocString::from_text(Language::ENGLISH, Gender::Male, Codepage::WINDOWS_1252.encode_lossy(text)))
}

/// The conversations of a module.
pub struct Talks<'a> {
    path: &'a Path,
    source: &'a ModuleSource,
    /// A nasher project's, by resref: listed when first asked for.
    files: OnceCell<BTreeMap<String, PathBuf>>,
}

impl<'a> Talks<'a> {
    /// Those of the module at `path`, opened as `source`.
    pub fn of(path: &'a Path, source: &'a ModuleSource) -> Talks<'a> {
        Talks { path, source, files: OnceCell::new() }
    }

    fn files(&self) -> &BTreeMap<String, PathBuf> {
        self.files.get_or_init(|| {
            let listed = Package::read(self.path).ok().and_then(|p| p.module_target()?.source_files(self.path).ok());
            let mut out = BTreeMap::new();
            for path in listed.unwrap_or_default() {
                let name = path.file_name().map_or_default(|n| n.to_string_lossy().to_ascii_lowercase());
                if let Some(resref) = name.strip_suffix(".json").unwrap_or(&name).strip_suffix(".dlg") {
                    out.entry(resref.to_string()).or_insert(path);
                }
            }
            out
        })
    }

    /// Whether there is one named `name`.
    pub fn has(&self, name: &str) -> bool {
        match (self.source.module(), ResRef::from_str(name)) {
            (Some(m), Ok(r)) => m.contains(&ResKey::new(r, ResType::DLG)),
            (None, Ok(_)) => self.files().contains_key(name),
            (_, Err(_)) => false,
        }
    }

    /// The one named `name`; None when the module has none.
    pub fn get(&self, name: &str) -> Result<Option<Gff>> {
        let Some(m) = self.source.module() else { return self.files().get(name).map(|p| read_gff(p)).transpose() };
        let Ok(r) = ResRef::from_str(name) else { return Ok(None) };
        m.gff(&ResKey::new(r, ResType::DLG)).transpose().with_context(|| format!("the conversation {name}"))
    }
}

/// A line that takes the player somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// The number of the destination.
    pub n: u32,
    /// The player's line.
    pub reply: u32,
    /// The speaker's line it answers.
    under: u32,
}

/// What `talk` offers the way `how` says, of what a player can get to.
pub fn lines(talk: &Gff, how: &Travel) -> Vec<Line> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([(Parent::Root, 0)]);
    while let Some((parent, over)) = queue.pop_front() {
        let kind = parent.child_kind();
        for l in dialog::links(talk, parent) {
            let i = dialog::link_index(l);
            let Some(node) = dialog::node(talk, kind, i).filter(|_| seen.insert((kind, i))) else { continue };
            if kind == Kind::Reply && node.resref("Script").is_some_and(|s| s.to_string().eq_ignore_ascii_case(&how.go)) {
                let given = dialog::params_in(node, "ActionParams", Codepage::WINDOWS_1252);
                let n = given.iter().find(|(k, _)| *k == how.param).and_then(|(_, v)| v.parse().ok());
                out.push(Line { n: n.unwrap_or(0), reply: i, under: over });
            }
            queue.push_back((Parent::Node(kind, i), i));
        }
    }
    out
}

/// Destination `n` in `talk`, said as `says`: after the others under the line that has most of them, so before "not today". Nothing
/// is added to a conversation that offers none.
pub fn add_line(talk: &mut Gff, how: &Travel, n: u32, says: &str) {
    let all = lines(talk, how);
    let among = |u: u32| all.iter().filter(|l| l.under == u).count();
    let Some(under) = all.iter().map(|l| l.under).max_by_key(|&u| (among(u), std::cmp::Reverse(u))) else { return };
    let parent = Parent::Node(Kind::Entry, under);
    let beside: Vec<u32> = all.iter().filter(|l| l.under == under).map(|l| l.reply).collect();
    let links = dialog::links(talk, parent);
    let free = |r: &&u32| links.iter().any(|l| dialog::link_index(l) == **r && l.resref("Active").is_none_or(|a| a.is_empty()));
    let last = links.iter().rposition(|l| beside.contains(&dialog::link_index(l))).unwrap_or(0);
    // (A copy of one of them, so it does whatever else the module's own do; one that is always there before one that isn't.)
    let model = *beside.iter().find(free).unwrap_or(&beside[0]);
    let Some(mut node) = dialog::node(talk, Kind::Reply, model).cloned() else { return };
    let mut given = dialog::params_in(&node, "ActionParams", Codepage::WINDOWS_1252);
    match given.iter_mut().find(|(k, _)| *k == how.param) {
        Some((_, v)) => *v = n.to_string(),
        None => given.push((how.param.clone(), n.to_string())),
    }
    node.set("ActionParams", dialog::params_value(&given));
    node.set("Text", words(says));
    // (What it leads to belongs to the line it was copied from.)
    if let Some(next) = node.list_mut("EntriesList") {
        for l in next {
            l.set("IsChild", Value::Byte(1));
            l.set("LinkComment", Value::String(Vec::new()));
        }
    }
    let new = dialog::add_node(talk, parent, says);
    if let Some(slot) = dialog::node_mut(talk, Kind::Reply, new) {
        node.id = slot.id;
        *slot = node;
    }
    let mut at = dialog::links(talk, parent).len() - 1;
    while at > last + 1 {
        match dialog::shift_link(talk, parent, at, true) {
            Some(p) => at = p,
            None => break,
        }
    }
    dialog::recount(talk);
}

/// A conversation of its own: `greet`, a line for each of `offers`, and `no`. With `refuse`, that is said to somebody who can't pay.
pub fn new_talk(how: &Travel, greet: &str, refuse: Option<&str>, offers: &[(u32, String)], no: &str) -> Result<Gff> {
    let mut talk = dialog::new_dialog();
    let hello = dialog::add_node(&mut talk, Parent::Root, greet);
    for (n, says) in offers {
        let i = dialog::add_node(&mut talk, Parent::Node(Kind::Entry, hello), says);
        let line = dialog::node_mut(&mut talk, Kind::Reply, i).context("a line")?;
        line.set("Script", Value::resref(ResRef::from_str(&how.go)?));
        line.set("ActionParams", dialog::params_value(&[(how.param.clone(), n.to_string())]));
    }
    dialog::add_node(&mut talk, Parent::Node(Kind::Entry, hello), no);
    if let Some(refuse) = refuse {
        dialog::set_condition(&mut talk, Parent::Root, 0, CAN_PAY);
        let asks = dialog::params_value(&[("gold".into(), how.gold.clone()), ("item".into(), how.item.clone())]);
        if let Some(l) = talk.root.list_mut("StartingList").and_then(|l| l.first_mut()) {
            l.set("ConditionParams", asks);
        }
        let sorry = dialog::add_node(&mut talk, Parent::Root, refuse);
        dialog::add_node(&mut talk, Parent::Node(Kind::Entry, sorry), no);
    }
    dialog::recount(&mut talk);
    Ok(talk)
}

/// What a line says, `strref` giving a text the talk table has.
pub fn said(line: &Struct, strref: &dyn Fn(mg_core::StrRef) -> Option<String>) -> Option<String> {
    let own = dialog::text(line);
    if own.trim().is_empty() { line.locstring("Text").and_then(|t| strref(t.strref)) } else { Some(own) }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A captain's conversation with two places and "Not today."
    pub(in crate::world) fn talk() -> Gff {
        let offers = [(0, "To the isle.".to_string()), (1, "To the cape.".to_string())];
        new_talk(&Travel::default(), "Where to?", Some("You can't pay."), &offers, "Not today.").unwrap()
    }

    fn said_under(t: &Gff, entry: u32) -> Vec<String> {
        let links = dialog::links(t, Parent::Node(Kind::Entry, entry));
        links.iter().map(|l| dialog::text(dialog::node(t, Kind::Reply, dialog::link_index(l)).unwrap())).collect()
    }

    #[test]
    fn a_new_conversation_offers_each_place_and_refuses_somebody_who_cannot_pay() {
        let t = talk();
        let how = Travel::default();
        assert_eq!(lines(&t, &how).iter().map(|l| l.n).collect::<Vec<_>>(), [0, 1]);
        let start = dialog::links(&t, Parent::Root);
        assert_eq!(start[0].resref("Active").unwrap().to_string(), CAN_PAY);
        assert_eq!(dialog::params_in(&start[0], "ConditionParams", Codepage::WINDOWS_1252)[0], ("gold".into(), "wb_gold".into()));
        assert!(start[1].resref("Active").unwrap().is_empty());
        assert_eq!(said_under(&t, 1), ["Not today."]);
        assert!(Gff::read(&t.to_bytes().unwrap()).is_ok());
    }

    #[test]
    fn one_more_place_goes_before_not_today_and_does_what_the_others_do() {
        let mut t = talk();
        dialog::node_mut(&mut t, Kind::Reply, 0).unwrap().set("Quest", Value::String(b"sailed".to_vec()));
        add_line(&mut t, &Travel::default(), 7, "To \u{c9}ire.");
        assert_eq!(said_under(&t, 0), ["To the isle.", "To the cape.", "To \u{c9}ire.", "Not today."]);
        let l = lines(&t, &Travel::default());
        assert_eq!(l.iter().map(|l| l.n).collect::<Vec<_>>(), [0, 1, 7]);
        let node = dialog::node(&t, Kind::Reply, l[2].reply).unwrap();
        assert_eq!(node.string("Quest"), Some(&b"sailed"[..]));
        // One that offers nothing the module's way is left as it is.
        let mut other = talk();
        add_line(&mut other, &Travel { go: "own_script".into(), ..Travel::default() }, 7, "Off.");
        assert_eq!(dialog::outline(&other), dialog::outline(&talk()));
    }
}
