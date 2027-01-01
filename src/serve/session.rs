// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared editing: several editors on one area at once (docs/DESIGN-shared-editing.md). The engine keeps each shared area's
//! edit commands in one ordered log and pushes them to every editor in the session; it never runs a command (they are the
//! editor's JavaScript, `commands.js`), so it checks only their shape and size. The editors apply the log in its order, and
//! one of them now and then uploads the area as it stands at a given place in the log, which is saved through the area's own
//! save ([`super::areas`]) and lets the log before it go.
//!
//! - `POST /api/session/join?area=` (`{ name }`): joins, answers `{ pid, session, head, saved, version, participants }`.
//! - `POST /api/session/leave?area=&pid=`.
//! - `POST /api/session/here?area=&pid=`: the editor is still there; one that has said so once and then not for [`AWAY`] is out.
//! - `POST /api/session/command?area=&pid=` (`{ op, cmd, if_last? }`): appends `cmd`, answers `{ seq }` (`duplicate` for an
//!   `op` already taken: a retry).
//! - `GET /api/session/events?area=&pid=&session=&after=` (`&fresh=1` after a reload): the session's events as Server-Sent
//!   Events, from command `after + 1` on.
//! - `POST /api/session/replace?area=&pid=` (a new area's JSON): saved in the place of the session's area, which everyone loads.
//! - `POST /api/session/report?area=&pid=` (`{ seq, fingerprint }`): answers `{ upload, resync, saved }`.
//! - `GET /api/session/snapshot?area=`: the area as last saved, with `X-Landscaper-Seq` and `X-Landscaper-Version`.
//! - `PUT /api/session/snapshot?area=&pid=&seq=&fingerprint=`: the area at command `seq`, to save.
//! - `GET /api/session?area=`: whether a session is open on the area (`{ active, participants, unsaved }`).
//! - `POST /api/session/chat?area=&pid=` (`{ text }`): a chat message to everyone in the session, answers `{ no }`.
//! - `POST /api/session/look?area=&pid=&view=` (the area as a save holds it), `GET /api/session/look?area=&job=`: the area drawn
//!   in game by nwn-bake ([`super::look`]).
//!
//! The log's commands since the last save are also in `areas/<name>.session.jsonl`, appended and flushed to the disk before
//! each is acknowledged, so neither a restart nor a power cut loses one.
//!
//! A save needs two editors' word when two or more are in the session: the engine asks for a snapshot only once two have
//! reported the same fingerprint at the head, and takes one only when the fingerprint it works out from the snapshot itself is
//! one at least that many reported there ([`fingerprint`]). One editor that differs, by a bug or by design, can't save its area
//! over the others'. The chat is the session's alone, in memory: never part of the log, the area or its undo.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::value::RawValue;
use tiny_http::{Header, Method};

use super::query::area_name_ok;
use super::{Answer, Ask, Reply, fail, json_response, read_body, refuse, response_header};
use crate::workspace::areas_dir;

/// The most one command may hold: a whole 32 by 32 area's heights (1.05 MB as f32, 1.4 MB as base64) with room to spare.
const COMMAND_MAX: usize = 2 << 20;
/// The most commands and bytes the log may hold since its last save; past either a command is refused (503) until a save.
const UNSAVED_MAX: usize = 20_000;
const UNSAVED_BYTES_MAX: usize = 64 << 20;
/// Commands kept in memory before the last save, for an editor that reconnects to carry on from where it was.
const RESUME_KEEP: usize = 512;
/// The most people in one session, sessions open at once, and event streams open at once (one thread each).
const PARTICIPANTS_MAX: usize = 16;
const SESSIONS_MAX: usize = 64;
const STREAMS_MAX: usize = 128;
/// Chat: the messages a session keeps for those who join or reconnect, the most the hello carries, the longest message
/// (characters), and how many one participant may send in [`CHAT_WINDOW`].
const CHAT_KEEP: usize = 200;
const CHAT_HELLO: usize = 50;
const CHAT_CHARS: usize = 2000;
const CHAT_BURST: usize = 10;
const CHAT_WINDOW: Duration = Duration::from_secs(10);
/// How often a quiet stream sends a ping: an editor that went without a word is found by the write that fails (the second after
/// it went), and the editor takes a stream quiet for twice this as dropped.
const HEARTBEAT: Duration = Duration::from_secs(5);
/// How long a participant whose stream closed stays in the session, for a reconnect.
const GRACE: Duration = Duration::from_secs(5);
/// How long one who joined has to open their first stream: they load the area and draw it first, which a busy machine takes
/// many seconds over.
const JOIN_GRACE: Duration = Duration::from_secs(60);
/// How long an editor that says it is there (`/api/session/here`, every 20 s) may go without a word: a computer asleep or off
/// the network keeps its stream open for many minutes. Long enough for a page in the background, whose timers a browser runs
/// once a minute, to miss one.
const AWAY: Duration = Duration::from_secs(150);
/// How long the engine waits for a snapshot it asked for before asking someone else.
const UPLOAD_WAIT: Duration = Duration::from_secs(20);
/// The shortest time between two saves of a session.
const SAVE_GAP: Duration = Duration::from_secs(1);
/// Presence and save notices kept for the streams, and the places in the log whose fingerprints are kept.
const NOTES_KEEP: usize = 256;
const REPORTS_KEEP: usize = 64;

/// One command in the log: `cmd` is its JSON as the editor sent it, byte for byte (re-encoding its numbers could change one).
#[derive(Clone, Debug)]
struct Entry {
    seq: u64,
    pid: String,
    by: String,
    op: String,
    cmd: String,
}

impl Entry {
    fn json(&self) -> String {
        format!(r#"{{"seq":{},"by":{},"pid":{},"op":{},"cmd":{}}}"#, self.seq, jstr(&self.by), jstr(&self.pid), jstr(&self.op), self.cmd)
    }

    fn size(&self) -> usize {
        self.cmd.len() + self.by.len() + self.op.len() + 64
    }
}

/// `s` as a JSON string.
fn jstr(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// Whether a participant is a person at an editor or an AI through the MCP server (landscaper-web's `mcp/`): the others see
/// which, and an AI's name is marked as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Human,
    Agent,
}

impl Kind {
    fn of(s: Option<&str>) -> Kind {
        if s == Some("agent") { Kind::Agent } else { Kind::Human }
    }

    fn as_str(self) -> &'static str {
        match self {
            Kind::Human => "human",
            Kind::Agent => "agent",
        }
    }
}

/// One chat message: `no` numbers them in the order the engine took them (from the session's start in Unix milliseconds, so a
/// session read back after a restart never gives a number twice), `at` when (Unix milliseconds).
#[derive(Clone, Debug)]
struct Chat {
    no: u64,
    at: u64,
    pid: String,
    by: String,
    kind: Kind,
    text: String,
}

impl Chat {
    fn json(&self) -> serde_json::Value {
        serde_json::json!({ "no": self.no, "at": self.at, "pid": self.pid, "by": self.by, "kind": self.kind.as_str(), "text": self.text })
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Someone in the session: `by` is how the others see them (the sign-in name on a team server, the name they gave on your own
/// machine), `user` who sent the join (the acting user), `base` the first command their undo history holds.
#[derive(Clone, Debug)]
struct Participant {
    pid: String,
    by: String,
    user: String,
    kind: Kind,
    base: u64,
    streams: usize,
    /// Whether they have opened a stream yet (the grace before their first is [`JOIN_GRACE`]).
    streamed: bool,
    since: Instant,
    /// When they last said they are there; `None` for an editor or MCP server from before it did.
    here: Option<Instant>,
    /// When they sent their last chat messages, for [`CHAT_BURST`].
    said: VecDeque<Instant>,
}

/// What a stream tells its editor besides the commands.
#[derive(Clone, Debug)]
enum Note {
    Presence,
    Saved {
        seq: u64,
        version: String,
        fingerprint: String,
    },
    Resync {
        pid: String,
    },
    /// The area's history has more steps (serve/history.rs).
    History,
}

/// A refusal: the HTTP status and the JSON body.
#[derive(Debug)]
struct Refused(u16, serde_json::Value);

fn refused(status: u16, why: &str) -> Refused {
    Refused(status, serde_json::json!({ "error": why }))
}

/// A new area in this one's place: the session goes on under a new id, and everyone in it joins again.
#[derive(Debug)]
struct Replaced {
    why: String,
    /// The session's id until then, and who was in it.
    before: String,
    pids: Vec<String>,
    /// The session stays open this long ([`JOIN_GRACE`]) with nobody in it, for them to come back to its chat.
    at: Instant,
}

impl Replaced {
    /// What an editor of the area that was replaced is told: it loads the new one, and drops the changes it had not sent.
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "why": self.why, "replaced": true })
    }
}

#[derive(Debug)]
struct State {
    /// The session's id: a session dropped and opened again numbers its log afresh, and an editor of the old one reloads.
    id: String,
    /// The last save: the command it holds the area at, its version (`areas::version`) and the fingerprint its uploader gave.
    saved_seq: u64,
    version: String,
    fingerprint: Option<String>,
    head: u64,
    /// The commands after `log[0].seq - 1`, in order and without gaps: those since the save and up to [`RESUME_KEEP`] before.
    log: VecDeque<Entry>,
    unsaved_bytes: usize,
    ops: HashMap<(String, String), u64>,
    participants: Vec<Participant>,
    notes: VecDeque<(u64, Note)>,
    note_no: u64,
    /// The snapshot asked for: of whom, at which command, since when.
    upload: Option<(String, u64, Instant)>,
    /// Since the last save, editors reported different fingerprints at one command and were all told to load the area again
    /// once: from then until the next save one editor's word is enough, as before, so a session whose editors keep differing
    /// still saves.
    disputed: bool,
    reports: BTreeMap<u64, Vec<(String, String)>>,
    last_save: Option<Instant>,
    /// Why the session ended under its editors (the area saved past it), who then reload.
    ended: Option<String>,
    /// The last time a new area took this one's place under its editors ([`State::replace`]).
    replaced: Option<Replaced>,
    /// Participants taken out of the session (an invite revoked or ended), with why: their streams say so and end.
    removed: VecDeque<(String, String)>,
    /// The last [`CHAT_KEEP`] chat messages, and the number the last one took.
    chat: VecDeque<Chat>,
    chat_no: u64,
}

impl State {
    fn new(id: String, version: String) -> State {
        State {
            id,
            saved_seq: 0,
            version,
            fingerprint: None,
            head: 0,
            log: VecDeque::new(),
            unsaved_bytes: 0,
            ops: HashMap::new(),
            participants: Vec::new(),
            notes: VecDeque::new(),
            note_no: 0,
            upload: None,
            disputed: false,
            reports: BTreeMap::new(),
            last_save: None,
            ended: None,
            replaced: None,
            removed: VecDeque::new(),
            chat: VecDeque::new(),
            chat_no: now_ms(),
        }
    }

    /// Starts the session afresh on another area, saved as `version` in this one's place: a new id and an empty log, the chat
    /// as it was. Everyone in it has to join again, so no command made for the old area reaches the new one.
    fn replace(&mut self, version: String, why: String) {
        let old = std::mem::replace(self, State::new(new_id(), version));
        self.replaced =
            Some(Replaced { why, before: old.id, pids: old.participants.into_iter().map(|p| p.pid).collect(), at: Instant::now() });
        self.note_no = old.note_no;
        self.removed = old.removed;
        self.chat = old.chat;
        self.chat_no = old.chat_no;
    }

    fn unsaved(&self) -> usize {
        (self.head - self.saved_seq) as usize
    }

    fn note(&mut self, n: Note) {
        self.note_no += 1;
        self.notes.push_back((self.note_no, n));
        while self.notes.len() > NOTES_KEEP {
            self.notes.pop_front();
        }
    }

    fn participant(&self, pid: &str) -> Option<&Participant> {
        self.participants.iter().find(|p| p.pid == pid)
    }

    /// Where every participant's undo history reaches back to: an undo may take back only a command after it (one who joined
    /// later loaded the area as saved there, and has no undo step for the commands before).
    fn floor(&self) -> u64 {
        self.participants.iter().map(|p| p.base).max().unwrap_or(0)
    }

    fn presence(&self) -> serde_json::Value {
        let list: Vec<_> = self
            .participants
            .iter()
            .map(|p| serde_json::json!({ "pid": p.pid, "by": p.by, "kind": p.kind.as_str(), "base": p.base }))
            .collect();
        serde_json::json!({ "participants": list, "floor": self.floor() })
    }

    /// Adds participant `pid` (or finds them again after a restart, or a reconnect past [`GRACE`]).
    fn enter(&mut self, pid: &str, by: &str, user: &str, kind: Kind, base: u64) -> Result<(), Refused> {
        if let Some(p) = self.participants.iter_mut().find(|p| p.pid == pid) {
            if p.user != user {
                return Err(refused(403, "that participant is someone else's"));
            }
            return Ok(());
        }
        if self.participants.len() >= PARTICIPANTS_MAX {
            return Err(refused(503, &format!("this area's live session already has {PARTICIPANTS_MAX} people in it")));
        }
        self.participants.push(Participant {
            pid: pid.to_string(),
            by: by.to_string(),
            user: user.to_string(),
            kind,
            base,
            streams: 0,
            streamed: false,
            since: Instant::now(),
            here: None,
            said: VecDeque::new(),
        });
        self.note(Note::Presence);
        Ok(())
    }

    /// Takes out the participants whose streams have been closed for longer than [`GRACE`], those who joined and opened none
    /// within [`JOIN_GRACE`], and those not heard from for [`AWAY`].
    fn sweep(&mut self) {
        let before = self.participants.len();
        self.participants.retain(|p| {
            let away = p.here.is_some_and(|t| t.elapsed() >= AWAY);
            !away && (p.streams > 0 || p.since.elapsed() < if p.streamed { GRACE } else { JOIN_GRACE })
        });
        if self.participants.len() != before {
            self.note(Note::Presence);
        }
    }

    fn leave(&mut self, pid: &str) {
        let before = self.participants.len();
        self.participants.retain(|p| p.pid != pid);
        if self.participants.len() != before {
            self.note(Note::Presence);
        }
        if self.upload.as_ref().is_some_and(|u| u.0 == pid) {
            self.upload = None;
        }
    }

    /// Takes `user`'s participants out, with `why` for their streams to say. How many it took out.
    fn remove_user(&mut self, user: &str, why: &str) -> usize {
        let gone: Vec<String> = self.participants.iter().filter(|p| p.user == user).map(|p| p.pid.clone()).collect();
        for pid in &gone {
            self.leave(pid);
            self.removed.push_back((pid.clone(), why.to_string()));
        }
        while self.removed.len() > PARTICIPANTS_MAX * 4 {
            self.removed.pop_front();
        }
        gone.len()
    }

    /// Checks that `pid` is in the session and is `user`'s.
    fn member(&self, pid: &str, user: &str) -> Result<(), Refused> {
        match self.participant(pid) {
            None if self.replaced.as_ref().is_some_and(|r| r.pids.iter().any(|p| p == pid)) => {
                let why = self.replaced.as_ref().map_or("", |r| &r.why);
                Err(Refused(409, serde_json::json!({ "error": why, "rejoin": true, "replaced": true })))
            }
            None => Err(Refused(
                409,
                serde_json::json!({ "error": "not in this area's live session (it restarted, or you were away too long): join again", "rejoin": true }),
            )),
            Some(p) if p.user != user => Err(refused(403, "that participant is someone else's")),
            Some(_) => Ok(()),
        }
    }

    /// Participant `pid`'s chat message `text`: plain text, trimmed, [`CHAT_CHARS`] at most, its sender's name and kind from
    /// their place in the session (never from the message). Its number.
    fn say(&mut self, pid: &str, text: &str) -> Result<u64, Refused> {
        // (Line breaks and tabs stay; other control characters are dropped.)
        let text: String = text.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect();
        let text = text.trim();
        if text.is_empty() {
            return Err(refused(400, "a chat message has some text"));
        }
        if text.chars().count() > CHAT_CHARS {
            return Err(refused(400, &format!("a chat message is {CHAT_CHARS} characters at most")));
        }
        let p = self.participants.iter_mut().find(|p| p.pid == pid).ok_or_else(|| refused(409, "not in this area's live session"))?;
        while p.said.front().is_some_and(|t| t.elapsed() >= CHAT_WINDOW) {
            p.said.pop_front();
        }
        if p.said.len() >= CHAT_BURST {
            return Err(refused(429, &format!("at most {CHAT_BURST} chat messages in {} s: wait a moment", CHAT_WINDOW.as_secs())));
        }
        p.said.push_back(Instant::now());
        let (by, kind) = (p.by.clone(), p.kind);
        self.chat_no += 1;
        self.chat.push_back(Chat { no: self.chat_no, at: now_ms(), pid: pid.to_string(), by, kind, text: text.to_string() });
        while self.chat.len() > CHAT_KEEP {
            self.chat.pop_front();
        }
        Ok(self.chat_no)
    }

    /// The last [`CHAT_HELLO`] chat messages, oldest first: what a stream's hello and a join carry.
    fn chat_history(&self) -> Vec<serde_json::Value> {
        self.chat.iter().skip(self.chat.len().saturating_sub(CHAT_HELLO)).map(Chat::json).collect()
    }

    /// Appends `cmd` (its JSON) as `pid`'s command `op`: its place in the log, and whether it was there already (a retry).
    /// `if_last`: refused unless the log ends at that command (an undo or redo, which must follow what its sender saw).
    /// `persist` writes the entry to disk first; the command is taken only once it has.
    fn append(
        &mut self,
        pid: &str,
        op: &str,
        cmd: &str,
        if_last: Option<u64>,
        persist: impl FnOnce(&Entry) -> Result<()>,
    ) -> Result<(u64, bool), Refused> {
        if let Some(seq) = self.ops.get(&(pid.to_string(), op.to_string())) {
            return Ok((*seq, true));
        }
        if let Some(last) = if_last
            && last != self.head
        {
            return Err(Refused(
                409,
                serde_json::json!({ "error": "someone changed the area just before: nothing was undone or redone", "head": self.head }),
            ));
        }
        if self.unsaved() >= UNSAVED_MAX || self.unsaved_bytes >= UNSAVED_BYTES_MAX {
            return Err(Refused(
                503,
                serde_json::json!({ "error": "too many changes since the last save: waiting for a save, try again in a moment", "full": true }),
            ));
        }
        let by = self.participant(pid).map_or_default(|p| p.by.clone());
        let e = Entry { seq: self.head + 1, pid: pid.to_string(), by, op: op.to_string(), cmd: cmd.to_string() };
        persist(&e).map_err(|err| refused(500, &format!("the change couldn't be written to disk: {err:#}")))?;
        self.push(e);
        Ok((self.head, false))
    }

    fn push(&mut self, e: Entry) {
        self.head = e.seq;
        self.unsaved_bytes += e.size();
        self.ops.insert((e.pid.clone(), e.op.clone()), e.seq);
        self.log.push_back(e);
    }

    /// The commands after `after`, or why the editor must load the area again: the session's commands from before that are
    /// gone (saved, and past [`RESUME_KEEP`]), or it is ahead of the log (another session's place).
    fn after(&self, after: u64) -> Result<Vec<Entry>, &'static str> {
        if after > self.head {
            return Err("the live session's log is behind where this editor was: load the area again");
        }
        let first = self.log.front().map_or(self.head + 1, |e| e.seq);
        if after + 1 < first {
            return Err("this editor is too far behind the live session: load the area again");
        }
        Ok(self.log.iter().skip((after + 1 - first) as usize).cloned().collect())
    }

    /// How many editors must report a fingerprint at a command before the area is saved there: two once two are in the
    /// session, unless they differed since the last save ([`State::disputed`]).
    fn needed(&self) -> usize {
        if self.disputed { 1 } else { self.participants.len().clamp(1, 2) }
    }

    /// How many participants reported `fingerprint` at command `seq`, `pid` counted whether it reported or not.
    fn votes(&self, seq: u64, fingerprint: &str, pid: &str) -> usize {
        let others = self.reports.get(&seq).into_iter().flatten().filter(|(p, f)| p != pid && f == fingerprint).count();
        others + 1
    }

    /// A participant's report of the area's fingerprint at command `seq`: whether to upload a snapshot, and whether it must
    /// load the area again (its fingerprint differs from the save's at that command, or everyone in the session reported there
    /// and too few agree to save).
    fn report(&mut self, pid: &str, seq: u64, fingerprint: &str) -> (bool, bool) {
        if seq == self.saved_seq && self.fingerprint.as_deref().is_some_and(|f| f != fingerprint) {
            return (false, true);
        }
        if seq > self.saved_seq && seq <= self.head {
            let at = self.reports.entry(seq).or_default();
            at.retain(|(p, _)| p != pid);
            at.push((pid.to_string(), fingerprint.to_string()));
            while self.reports.len() > REPORTS_KEEP {
                self.reports.pop_first();
            }
        }
        let agreed = self.votes(seq, fingerprint, pid) >= self.needed();
        if seq == self.head && self.head > self.saved_seq && !agreed && self.everyone_differs(seq) {
            // Everyone here said where they are and no two agree: they all load the area again and apply the log afresh.
            self.disputed = true;
            self.reports.remove(&seq);
            let all: Vec<String> = self.participants.iter().map(|p| p.pid.clone()).collect();
            for p in all.into_iter().filter(|p| p != pid) {
                self.note(Note::Resync { pid: p });
            }
            return (false, true);
        }
        let asked = self.upload.as_ref().is_some_and(|u| u.2.elapsed() < UPLOAD_WAIT);
        let rested = self.last_save.is_none_or(|t| t.elapsed() >= SAVE_GAP);
        let upload = seq == self.head && self.head > self.saved_seq && !asked && rested && agreed;
        if upload {
            self.upload = Some((pid.to_string(), seq, Instant::now()));
        }
        (upload, false)
    }

    /// Whether every participant reported at command `seq` and fewer than [`State::needed`] of them agree on any fingerprint.
    fn everyone_differs(&self, seq: u64) -> bool {
        let Some(at) = self.reports.get(&seq) else { return false };
        let all_in = self.participants.len() >= 2 && self.participants.iter().all(|p| at.iter().any(|(q, _)| *q == p.pid));
        all_in && at.iter().all(|(p, f)| self.votes(seq, f, p) < self.needed())
    }

    /// Checks a snapshot `pid` sends for command `seq` before it is written: `fingerprint` is the one worked out from the
    /// snapshot itself, which as many participants as [`State::needed`] must have reported there (the sender counts).
    fn snapshot_ok(&self, pid: &str, seq: u64, fingerprint: &str) -> Result<(), Refused> {
        if seq <= self.saved_seq || seq > self.head {
            return Err(Refused(
                409,
                serde_json::json!({ "error": "the session was saved at a later change meanwhile", "stale": true, "saved": self.saved_seq }),
            ));
        }
        if self.votes(seq, fingerprint, pid) < self.needed() {
            return Err(Refused(
                409,
                serde_json::json!({ "error": "the others in the session haven't reported this area at that change: not saved", "unconfirmed": true }),
            ));
        }
        Ok(())
    }

    /// A snapshot at command `seq` saved as `version`: the log before it goes (but [`RESUME_KEEP`] in memory), and whoever
    /// reported another fingerprint there is told to load the area again. Returns the commands since, for the file on disk.
    fn saved(&mut self, seq: u64, version: String, fingerprint: &str) -> Vec<Entry> {
        self.saved_seq = seq;
        self.version = version.clone();
        self.fingerprint = Some(fingerprint.to_string());
        self.last_save = Some(Instant::now());
        self.upload = None;
        self.disputed = false;
        self.unsaved_bytes = self.log.iter().filter(|e| e.seq > seq).map(Entry::size).sum();
        let keep_from = seq.saturating_sub(RESUME_KEEP as u64);
        while self.log.front().is_some_and(|e| e.seq <= keep_from) {
            if let Some(e) = self.log.pop_front() {
                self.ops.remove(&(e.pid, e.op));
            }
        }
        let differ: Vec<String> =
            self.reports.get(&seq).into_iter().flatten().filter(|(_, f)| f != fingerprint).map(|(p, _)| p.clone()).collect();
        self.reports.retain(|k, _| *k > seq);
        for pid in differ {
            self.note(Note::Resync { pid });
        }
        self.note(Note::Saved { seq, version, fingerprint: fingerprint.to_string() });
        self.log.iter().filter(|e| e.seq > seq).cloned().collect()
    }
}

/// One shared area.
#[derive(Debug)]
struct Session {
    name: String,
    /// The workspace's `areas/` folder, kept here: the streams run on threads of their own, outside any request.
    dir: PathBuf,
    state: Mutex<State>,
    wake: Condvar,
}

impl Session {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn log_path(&self) -> PathBuf {
        log_path(&self.dir, &self.name)
    }

    /// Appends `e` to the log on disk.
    fn persist(&self, e: &Entry) -> Result<()> {
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(self.log_path())?;
        f.write_all(format!("{}\n", e.json()).as_bytes())?;
        // On the disk before the command is acknowledged: a power cut must not lose a change its editor was told was taken.
        f.sync_data()?;
        Ok(())
    }

    /// Writes the log on disk afresh: its header (the save it follows) and `tail`, the commands since.
    fn rewrite(&self, st: &State, tail: &[Entry]) -> Result<()> {
        let mut text = header(st);
        for e in tail {
            text.push_str(&e.json());
            text.push('\n');
        }
        crate::atomic::write(&self.log_path(), text.as_bytes())
    }
}

fn header(st: &State) -> String {
    format!(
        "{}\n",
        serde_json::json!({ "landscaper_session": 1, "id": st.id, "saved_seq": st.saved_seq, "version": st.version, "fingerprint": st.fingerprint })
    )
}

fn log_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.session.jsonl"))
}

/// The log a session left on disk, read back: its state, or None when there is none or it follows another save of the area
/// than the one on disk now (`version`: then it is set aside, as its commands can't be applied to that area).
fn read_log(path: &Path, version: &str) -> Option<State> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let head: serde_json::Value = serde_json::from_str(lines.next()?).ok()?;
    if head["version"].as_str() != Some(version) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let aside = path.with_extension(format!("jsonl.stale-{now}"));
        progress!("{}: it follows another save of the area: set aside as {}", path.display(), aside.display());
        let _ = std::fs::rename(path, aside);
        return None;
    }
    let mut st = State::new(head["id"].as_str().map_or_else(new_id, str::to_string), version.to_string());
    st.saved_seq = head["saved_seq"].as_u64().unwrap_or(0);
    st.head = st.saved_seq;
    st.fingerprint = head["fingerprint"].as_str().map(str::to_string);
    #[derive(serde::Deserialize)]
    struct Line<'a> {
        seq: u64,
        by: String,
        pid: String,
        op: String,
        #[serde(borrow)]
        cmd: &'a RawValue,
    }
    for line in lines {
        // (A line cut short by a crash is the last one, and was never acknowledged.)
        let Ok(l) = serde_json::from_str::<Line<'_>>(line) else { break };
        if l.seq != st.head + 1 {
            break;
        }
        st.push(Entry { seq: l.seq, pid: l.pid, by: l.by, op: l.op, cmd: l.cmd.get().to_string() });
    }
    Some(st)
}

fn new_id() -> String {
    format!("{:016x}", fastrand::u64(..))
}

fn sessions() -> MutexGuard<'static, HashMap<PathBuf, Arc<Session>>> {
    static ALL: std::sync::LazyLock<Mutex<HashMap<PathBuf, Arc<Session>>>> = std::sync::LazyLock::new(Default::default);
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

static STREAMS: AtomicUsize = AtomicUsize::new(0);

/// The session on area `name` of this request's workspace: the open one, the one its log on disk left (a restart), or with
/// `open` a new one. None when there is none and `open` is false.
fn find(name: &str, open: bool) -> Result<Option<Arc<Session>>, Refused> {
    let dir = areas_dir();
    let key = dir.join(name);
    let mut all = sessions();
    if let Some(s) = all.get(&key) {
        return Ok(Some(s.clone()));
    }
    let log = log_path(&dir, name);
    if !open && !log.exists() {
        return Ok(None);
    }
    if all.len() >= SESSIONS_MAX {
        return Err(refused(503, &format!("{SESSIONS_MAX} live sessions are open on this server: try again later")));
    }
    let saved = match super::areas::saved_copy(&dir.join(format!("{name}.json")), name) {
        Ok(s) => s,
        Err(e) => return Err(refused(500, &format!("{e:#}"))),
    };
    let version = super::areas::version(saved.as_deref());
    let st = match read_log(&log, &version) {
        Some(st) => st,
        None if open => {
            let st = State::new(new_id(), version);
            if let Err(e) = crate::atomic::write(&log, header(&st).as_bytes()) {
                return Err(refused(500, &format!("{e:#}")));
            }
            st
        }
        None => return Ok(None),
    };
    let s = Arc::new(Session { name: name.to_string(), dir, state: Mutex::new(st), wake: Condvar::new() });
    all.insert(key, s.clone());
    Ok(Some(s))
}

/// Drops session `s` when nobody is in it and its log holds nothing unsaved: its log on disk goes too.
fn close_if_idle(s: &Arc<Session>) {
    let mut all = sessions();
    let st = s.lock();
    if !st.participants.is_empty() || st.unsaved() > 0 || st.replaced.as_ref().is_some_and(|r| r.at.elapsed() < JOIN_GRACE) {
        return;
    }
    drop(st);
    let key = s.dir.join(&s.name);
    if all.get(&key).is_some_and(|x| Arc::ptr_eq(x, s)) {
        all.remove(&key);
        let _ = std::fs::remove_file(s.log_path());
    }
}

/// Whether area `name` of this request's workspace is shared now, or has changes from a session not saved yet: its own save
/// and delete are refused meanwhile, which would go past the session's log.
pub(super) fn busy(name: &str) -> bool {
    let Ok(Some(s)) = find(name, false) else { return false };
    let busy = {
        let mut st = s.lock();
        st.sweep();
        !st.participants.is_empty() || st.unsaved() > 0
    };
    if !busy {
        close_if_idle(&s);
    }
    busy
}

/// Tells the editors in area `name`'s session, if one is open, that its history has more steps.
pub(super) fn history_grew(name: &str) {
    let s = sessions().get(&areas_dir().join(name)).cloned();
    if let Some(s) = s {
        s.lock().note(Note::History);
        s.wake.notify_all();
    }
}

/// The session of `owner`'s area `area`, if one is open (team server; a session's key is its workspace's `areas/` path).
fn open_in(owner: &str, area: &str) -> Option<Arc<Session>> {
    let key = crate::workspace::workspaces_dir().join(owner).join("areas").join(area);
    sessions().get(&key).cloned()
}

/// Takes team user `user` out of the live session of `owner`'s area `area` at once, if they are in it: their streams end with
/// `why`, and their next command is refused (their invite is checked first, serve/invites.rs). How many editors it took out.
pub(super) fn remove_user(owner: &str, area: &str, user: &str, why: &str) -> usize {
    let Some(s) = open_in(owner, area) else { return 0 };
    let n = s.lock().remove_user(user, why);
    s.wake.notify_all();
    n
}

/// [`remove_user`] after `end` (which ends their invite) runs with the session held: else their stream could see the invite
/// lapse first and take them out itself, and the count would say none were removed. `end`'s answer, and how many it took out.
pub(super) fn end_and_remove<T>(owner: &str, area: &str, user: &str, why: &str, end: impl FnOnce() -> Result<T>) -> Result<(T, usize)> {
    let Some(s) = open_in(owner, area) else { return Ok((end()?, 0)) };
    let mut st = s.lock();
    let ended = end()?;
    let n = st.remove_user(user, why);
    drop(st);
    s.wake.notify_all();
    Ok((ended, n))
}

/// Checks that `pid` is in the live session of area `name` and is `user`'s: the refusal to answer when not.
pub(super) fn member_of(name: &str, pid: &str, user: &str) -> Result<(), Answer> {
    let s = find(name, false).map_err(|r| answer(Err(r)))?.ok_or_else(|| {
        answer(Err(Refused(409, serde_json::json!({ "error": "no live session on this area: join it first", "rejoin": true }))))
    })?;
    let st = s.lock();
    st.member(pid, user).map_err(|r| answer(Err(r)))
}

/// Whether `owner`'s area `area` is being edited live now ("Shared with me" says so).
pub(super) fn live_in(owner: &str, area: &str) -> bool {
    open_in(owner, area).is_some_and(|s| !s.lock().participants.is_empty())
}

fn answer(r: Result<serde_json::Value, Refused>) -> Answer {
    match r {
        Ok(v) => json_response(200, &v),
        Err(Refused(status, mut body)) => {
            if let Some(e) = body["error"].as_str() {
                body["error"] = crate::workspace::scrub(e).into();
            }
            json_response(status, &body)
        }
    }
}

/// A participant's id: `p` and 16 hex digits.
fn pid_ok(pid: &str) -> bool {
    pid.len() == 17 && pid.starts_with('p') && pid[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// A command's id, which the editor makes: 1-64 letters, digits, `-`, `_`, `.` or `:`.
fn op_ok(op: &str) -> bool {
    !op.is_empty() && op.len() <= 64 && op.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

/// A name a participant gave (your own machine): trimmed, without control characters, at most 40 characters.
fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(40).collect();
    if n.is_empty() { "Builder".to_string() } else { n }
}

/// Answers the session routes; `None` for any other request. (The event stream is [`events`].)
pub(super) fn route(cx: &mut Ask<'_>) -> Option<Answer> {
    if cx.path != "/api/session" && !cx.path.starts_with("/api/session/") {
        return None;
    }
    let name = cx.query.text("area");
    if !area_name_ok(&name) {
        return Some(refuse(400, &format!("bad area name {name:?}")));
    }
    if let Err(e) = super::areas::guard_assignment(&name, &[]) {
        return Some(fail(403, &e));
    }
    let user = cx.me.user.clone();
    let pid = cx.query.text("pid");
    Some(match (&cx.method, cx.path) {
        (Method::Get, "/api/session") => answer(status(&name)),
        (Method::Post, "/api/session/join") => {
            let body = match read_body(cx.req, 4096) {
                Ok(b) => b,
                Err(refused) => return Some(refused),
            };
            let asked = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let given = asked["name"].as_str().map(clean_name);
            let kind = Kind::of(asked["kind"].as_str());
            let by = if crate::workspace::team() { cx.me.name.clone() } else { given.unwrap_or_else(|| clean_name("")) };
            let joined = join(&name, &by, &user, kind);
            let whose = crate::workspace::guest_of().map_or_else(|| "their own".to_string(), |o| format!("{o}'s, by invite"));
            let through = if kind == Kind::Agent { " (an AI, through MCP)" } else { "" };
            crate::audit::log("join", Some(&name), joined.is_ok(), &format!("the live session of {whose} {name}{through}"));
            answer(joined)
        }
        (Method::Post, "/api/session/leave") => answer(leave(&name, &pid, &user)),
        (Method::Post, "/api/session/here") => answer(here(&name, &pid, &user)),
        (Method::Post, "/api/session/command") => match read_body(cx.req, COMMAND_MAX) {
            Ok(body) => answer(command(&name, &pid, &user, &body)),
            Err(refused) => refused,
        },
        (Method::Post, "/api/session/report") => match read_body(cx.req, 4096) {
            Ok(body) => answer(report(&name, &pid, &user, &body)),
            Err(refused) => refused,
        },
        (Method::Post, "/api/session/chat") => match read_body(cx.req, 16 << 10) {
            Ok(body) => answer(chat(&name, &pid, &user, &body)),
            Err(refused) => refused,
        },
        (_, "/api/session/look") => super::look::route(cx, &name),
        (Method::Get, "/api/session/snapshot") => snapshot_get(&name),
        (Method::Put, "/api/session/snapshot") => {
            let seq = cx.query.number::<u64>("seq").unwrap_or(0);
            let fingerprint = cx.query.text("fingerprint");
            match super::read_large_body(cx.req, super::body_max::BEDS) {
                Ok((body, _turn)) => answer(snapshot_put(&name, &pid, &user, seq, &fingerprint, &body)),
                Err(refused) => refused,
            }
        }
        (Method::Post, "/api/session/replace") => match super::read_large_body(cx.req, super::body_max::BEDS) {
            Ok((body, _turn)) => {
                let done = replace(&name, &pid, &user, &body);
                crate::audit::log("replace", Some(&name), done.is_ok(), &format!("a new area in the place of {name}, open live"));
                answer(done)
            }
            Err(refused) => refused,
        },
        _ => refuse(405, "not a route of the live session"),
    })
}

fn status(name: &str) -> Result<serde_json::Value, Refused> {
    let Some(s) = find(name, false)? else {
        return Ok(serde_json::json!({ "active": false, "participants": [], "unsaved": 0 }));
    };
    let mut st = s.lock();
    st.sweep();
    let v = serde_json::json!({
        "active": !st.participants.is_empty() || st.unsaved() > 0,
        "participants": st.presence()["participants"],
        "unsaved": st.unsaved(),
    });
    drop(st);
    close_if_idle(&s);
    Ok(v)
}

fn join(name: &str, by: &str, user: &str, kind: Kind) -> Result<serde_json::Value, Refused> {
    if super::canvases::canvas_exists(name) {
        return Err(refused(400, "a canvas can't be shared live (only a single area can)"));
    }
    if !super::areas::area_exists(name) {
        return Err(refused(404, &format!("there is no area called {name}: save it first")));
    }
    let s = find(name, true)?.context("").map_err(|_| refused(500, "the session couldn't open"))?;
    let pid = format!("p{:016x}", fastrand::u64(..));
    let mut st = s.lock();
    st.sweep();
    let base = st.saved_seq;
    st.enter(&pid, by, user, kind, base)?;
    s.wake.notify_all();
    Ok(serde_json::json!({
        "pid": pid, "by": by, "kind": kind.as_str(), "session": st.id, "head": st.head, "saved": st.saved_seq,
        "version": st.version, "presence": st.presence(), "chat": st.chat_history(),
    }))
}

fn leave(name: &str, pid: &str, user: &str) -> Result<serde_json::Value, Refused> {
    if let Some(s) = find(name, false)? {
        let mut st = s.lock();
        st.member(pid, user)?;
        st.leave(pid);
        s.wake.notify_all();
        drop(st);
        close_if_idle(&s);
    }
    Ok(serde_json::json!({ "left": true }))
}

/// Notes that participant `pid` is still there ([`AWAY`]).
fn here(name: &str, pid: &str, user: &str) -> Result<serde_json::Value, Refused> {
    let gone = || Refused(409, serde_json::json!({ "error": "no live session on this area: join it first", "rejoin": true }));
    let s = find(name, false)?.ok_or_else(gone)?;
    let mut st = s.lock();
    st.member(pid, user)?;
    if let Some(p) = st.participants.iter_mut().find(|p| p.pid == pid) {
        p.here = Some(Instant::now());
    }
    Ok(serde_json::json!({ "here": true }))
}

fn command(name: &str, pid: &str, user: &str, body: &[u8]) -> Result<serde_json::Value, Refused> {
    #[derive(serde::Deserialize)]
    struct Body<'a> {
        op: String,
        #[serde(borrow)]
        cmd: &'a RawValue,
        if_last: Option<u64>,
    }
    #[derive(serde::Deserialize)]
    struct Type {
        #[serde(rename = "type")]
        kind: String,
    }
    let b: Body<'_> = serde_json::from_slice(body).map_err(|e| refused(400, &format!("not a command: {e}")))?;
    if !op_ok(&b.op) {
        return Err(refused(400, "a command's op is 1-64 letters, digits, -, _, . or :"));
    }
    let raw = b.cmd.get();
    let t: Type = serde_json::from_str(raw).map_err(|_| refused(400, "a command is a JSON object with a type"))?;
    if t.kind.is_empty() || t.kind.len() > 32 || !t.kind.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(refused(400, "a command's type is 1-32 letters or digits"));
    }
    // (Between a JSON document's tokens, a line break is only spacing: none may reach a stream's one-line event.)
    let cmd = if raw.contains(['\n', '\r']) { raw.replace(['\n', '\r'], " ") } else { raw.to_string() };
    let s = find(name, false)?
        .ok_or_else(|| Refused(409, serde_json::json!({ "error": "no live session on this area: join it first", "rejoin": true })))?;
    let mut st = s.lock();
    st.member(pid, user)?;
    let (seq, duplicate) = st.append(pid, &b.op, &cmd, b.if_last, |e| s.persist(e))?;
    s.wake.notify_all();
    Ok(serde_json::json!({ "seq": seq, "duplicate": duplicate }))
}

fn chat(name: &str, pid: &str, user: &str, body: &[u8]) -> Result<serde_json::Value, Refused> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| refused(400, "a chat message is { text }"))?;
    let text = v["text"].as_str().ok_or_else(|| refused(400, "a chat message is { text }"))?;
    let s =
        find(name, false)?.ok_or_else(|| Refused(409, serde_json::json!({ "error": "no live session on this area", "rejoin": true })))?;
    let mut st = s.lock();
    st.member(pid, user)?;
    let no = st.say(pid, text)?;
    s.wake.notify_all();
    Ok(serde_json::json!({ "no": no }))
}

fn report(name: &str, pid: &str, user: &str, body: &[u8]) -> Result<serde_json::Value, Refused> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| refused(400, "a report is { seq, fingerprint }"))?;
    let (Some(seq), Some(fingerprint)) = (v["seq"].as_u64(), v["fingerprint"].as_str()) else {
        return Err(refused(400, "a report is { seq, fingerprint }"));
    };
    if !fingerprint_ok(fingerprint) {
        return Err(refused(400, "a fingerprint is 1-64 letters or digits"));
    }
    let s =
        find(name, false)?.ok_or_else(|| Refused(409, serde_json::json!({ "error": "no live session on this area", "rejoin": true })))?;
    let mut st = s.lock();
    st.member(pid, user)?;
    let (upload, resync) = st.report(pid, seq, fingerprint);
    Ok(serde_json::json!({ "upload": upload, "resync": resync, "saved": st.saved_seq }))
}

/// An area's fingerprint from its JSON, as the editor works it out (landscaper-web's `js/share.js`, `fingerprint`): two 32-bit
/// FNV-1a hashes, as 16 hex digits, of the area's JSON written again with every object's keys sorted (`js/revert.js`,
/// `canonical`), without the top level's `export` and `lastExport`. The editor hashes UTF-16 code units, sorts keys by them and
/// writes strings as `JSON.stringify` does; numbers are kept as the snapshot wrote them, which the editor's `JSON.stringify` did.
fn fingerprint(body: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(body).context("not UTF-8")?;
    let mut out = String::with_capacity(text.len());
    canonical(serde_json::from_str::<&RawValue>(text)?, &mut out, true)?;
    let (mut a, mut b) = (0x811c_9dc5_u32, 0x050c_5d1f_u32);
    for c in out.encode_utf16() {
        let c = u32::from(c);
        a = (a ^ c).wrapping_mul(0x0100_0193);
        b = (b ^ c).wrapping_mul(0x0100_0193) ^ (b >> 15);
    }
    Ok(format!("{a:08x}{b:08x}"))
}

/// Writes `v` to `out` as `canonical` in `js/revert.js` would: keys sorted by UTF-16 code units, no spaces.
fn canonical(v: &RawValue, out: &mut String, top: bool) -> Result<()> {
    let raw = v.get();
    match raw.as_bytes().first() {
        Some(b'{') => {
            let map: Vec<(String, &RawValue)> = serde_json::from_str::<Pairs<'_>>(raw)?.0;
            let mut keys: Vec<((Option<u32>, Vec<u16>), &str, &RawValue)> = Vec::with_capacity(map.len());
            for (k, val) in &map {
                if top && (k == "export" || k == "lastExport") {
                    continue;
                }
                // (JSON.parse keeps the last of keys written twice, and the editor's area has each once.)
                keys.retain(|(_, q, _)| q != k);
                keys.push(((array_index(k), k.encode_utf16().collect()), k, val));
            }
            // A JavaScript object lists its array-index keys first, smallest first, then the others in the order they were
            // added: `canonical` adds them sorted.
            keys.sort_by(|x, y| match (x.0.0, y.0.0) {
                (Some(a), Some(b)) => a.cmp(&b),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => x.0.1.cmp(&y.0.1),
            });
            out.push('{');
            for (n, (_, k, val)) in keys.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                js_string(k, out);
                out.push(':');
                canonical(val, out, false)?;
            }
            out.push('}');
        }
        Some(b'[') => {
            out.push('[');
            for (n, val) in serde_json::from_str::<Vec<&RawValue>>(raw)?.into_iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                canonical(val, out, false)?;
            }
            out.push(']');
        }
        Some(b'"') => js_string(&serde_json::from_str::<String>(raw)?, out),
        _ => out.push_str(raw),
    }
    Ok(())
}

/// `k` as an array index, as JavaScript reads a key: "0", or digits not starting with 0, below 2^32 - 1.
fn array_index(k: &str) -> Option<u32> {
    if k.is_empty() || !k.bytes().all(|b| b.is_ascii_digit()) || (k.len() > 1 && k.starts_with('0')) {
        return None;
    }
    k.parse::<u32>().ok().filter(|&n| n < u32::MAX)
}

/// An object's members in the order written (serde_json's maps would sort or drop them).
struct Pairs<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> serde::Deserialize<'de> for Pairs<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct V<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de: 'a, 'a> serde::de::Visitor<'de> for V<'a> {
            type Value = Pairs<'a>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(self, mut m: M) -> std::result::Result<Pairs<'a>, M::Error> {
                let mut v = Vec::new();
                while let Some((k, val)) = m.next_entry::<String, &'de RawValue>()? {
                    v.push((k, val));
                }
                Ok(Pairs(v))
            }
        }
        d.deserialize_map(V(std::marker::PhantomData))
    }
}

/// `s` quoted as JavaScript's `JSON.stringify` quotes a string.
fn js_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn fingerprint_ok(f: &str) -> bool {
    !f.is_empty() && f.len() <= 64 && f.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The area as the session last saved it, with the command it holds the area at: what an editor loads to join or resync, then
/// applies the log after.
fn snapshot_get(name: &str) -> Answer {
    let s = match find(name, false) {
        Ok(Some(s)) => s,
        Ok(None) => return refuse(409, "no live session on this area"),
        Err(Refused(status, body)) => return json_response(status, &body),
    };
    let st = s.lock();
    match super::areas::load_area(name) {
        Ok((bytes, version)) => tiny_http::Response::from_data(bytes)
            .with_header(response_header("Content-Type", "application/json"))
            .with_header(response_header("X-Landscaper-Version", version.as_str()))
            .with_header(response_header("X-Landscaper-Seq", st.saved_seq.to_string()))
            .with_header(response_header("X-Landscaper-Session", st.id.as_str())),
        Err(e) => fail(404, &e),
    }
}

fn snapshot_put(name: &str, pid: &str, user: &str, seq: u64, fingerprint: &str, body: &[u8]) -> Result<serde_json::Value, Refused> {
    if !fingerprint_ok(fingerprint) {
        return Err(refused(400, "a fingerprint is 1-64 letters or digits"));
    }
    let s =
        find(name, false)?.ok_or_else(|| Refused(409, serde_json::json!({ "error": "no live session on this area", "rejoin": true })))?;
    // What the snapshot holds, not what its sender says it holds.
    let worked_out = self::fingerprint(body).map_err(|e| refused(400, &format!("the snapshot isn't an area's JSON: {e:#}")))?;
    let mut st = s.lock();
    st.member(pid, user)?;
    if worked_out != fingerprint {
        st.note(Note::Resync { pid: pid.to_string() });
        s.wake.notify_all();
        return Err(Refused(
            409,
            serde_json::json!({ "error": "the snapshot doesn't hold the area its fingerprint says: not saved", "resync": true }),
        ));
    }
    st.snapshot_ok(pid, seq, &worked_out)?;
    // Through the area's own save: its lock, its `.bak`, and its check that the copy on disk is still the session's.
    let base = st.version.clone();
    let version = match super::areas::save_area(name, body, false, false, Some(&base)) {
        Ok((_, version)) => version,
        Err(e) if e.downcast_ref::<super::areas::Moved>().is_some() => {
            st.ended = Some("the area was saved outside the live session: load it again".into());
            s.wake.notify_all();
            return Err(refused(409, &format!("{e:#}")));
        }
        Err(e) => return Err(refused(if e.downcast_ref::<crate::quota::Full>().is_some() { 413 } else { 400 }, &format!("{e:#}"))),
    };
    let tail = st.saved(seq, version.clone(), fingerprint);
    if let Err(e) = s.rewrite(&st, &tail) {
        // (The area is saved; the log on disk still holds the commands before it, which a restart would set aside.)
        progress!("{}: {e:#}", s.log_path().display());
    }
    s.wake.notify_all();
    let unsaved = st.unsaved();
    drop(st);
    close_if_idle(&s);
    Ok(serde_json::json!({ "saved": seq, "version": version, "unsaved": unsaved }))
}

/// Saves `body`, a new area, in the place of the live session's, whose people then load it ([`State::replace`]). The old one is
/// kept beside it (`areas/<name>.json.replaced-<Unix seconds>`), so it is refused while the session has changes not saved yet.
fn replace(name: &str, pid: &str, user: &str, body: &[u8]) -> Result<serde_json::Value, Refused> {
    let s = find(name, false)?
        .ok_or_else(|| Refused(409, serde_json::json!({ "error": "no live session on this area: join it first", "rejoin": true })))?;
    let mut st = s.lock();
    st.member(pid, user)?;
    if crate::workspace::guest_of().is_some() {
        return Err(refused(403, "only the area's owner can replace it"));
    }
    if st.unsaved() > 0 {
        return Err(Refused(409, serde_json::json!({ "error": "the area has changes not saved yet: save them first", "unsaved": true })));
    }
    let by = st.participant(pid).map_or_default(|p| p.by.clone());
    let (_, version) = super::areas::replace_live(name, body)
        .map_err(|e| refused(if e.downcast_ref::<crate::quota::Full>().is_some() { 413 } else { 400 }, &format!("{e:#}")))?;
    st.replace(version.clone(), format!("{by} put a new area in the place of this one"));
    if let Err(e) = s.rewrite(&st, &[]) {
        progress!("{}: {e:#}", s.log_path().display());
    }
    s.wake.notify_all();
    Ok(serde_json::json!({ "replaced": name, "version": version }))
}

/// An event stream, once the request is checked: run on a thread of its own ([`EventStream::run`]).
pub(super) struct EventStream {
    session: Arc<Session>,
    pid: String,
    after: u64,
    /// The session id the editor had (empty for a new one): another means the session it knew is gone.
    wanted: String,
    headers: Vec<Header>,
    /// An invitee's stream: (owner, user), whose invite to the area is checked again at every ping, so one that ends lets
    /// them go within one ping even with nobody revoking it.
    guest: Option<Box<(String, String)>>,
}

/// Opens participant `pid`'s event stream (`GET /api/session/events`). A stream keeps a thread of its own, not one of the
/// server's: on your own machine the server answers one request at a time, and a team server's 32 would be taken by 32
/// open editors. The thread mostly sleeps on the session's [`Condvar`], and its stack is small.
pub(super) fn events(cx: &mut Ask<'_>) -> Reply {
    let name = cx.query.text("area");
    if !area_name_ok(&name) {
        return refuse(400, &format!("bad area name {name:?}")).into();
    }
    if *cx.req.method() != Method::Get {
        return refuse(405, "GET /api/session/events").into();
    }
    if let Err(e) = super::areas::guard_assignment(&name, &[]) {
        return fail(403, &e).into();
    }
    let pid = cx.query.text("pid");
    if !pid_ok(&pid) {
        return refuse(400, "no participant: join first").into();
    }
    let s = match find(&name, false) {
        Ok(Some(s)) => s,
        Ok(None) => return json_response(409, &serde_json::json!({ "error": "no live session on this area", "rejoin": true })).into(),
        Err(Refused(status, body)) => return json_response(status, &body).into(),
    };
    let after = cx.query.number::<u64>("after").unwrap_or(0);
    let fresh = cx.query.one("fresh");
    let by = if crate::workspace::team() { cx.me.name.clone() } else { clean_name(&cx.query.text("name")) };
    let kind = Kind::of(cx.query.get("kind").as_deref());
    let user = cx.me.user.clone();
    {
        let mut st = s.lock();
        st.sweep();
        // (An editor of an area another has replaced doesn't take its place again: it joins afresh.)
        if st.replaced.as_ref().is_some_and(|r| r.pids.contains(&pid))
            && let Err(Refused(status, body)) = st.member(&pid, &user)
        {
            return json_response(status, &body).into();
        }
        // (After a restart nobody is in the session: an editor coming back takes its place again.)
        if let Err(Refused(status, body)) = st.enter(&pid, &by, &user, kind, after) {
            return json_response(status, &body).into();
        }
        if STREAMS.fetch_add(1, Ordering::SeqCst) >= STREAMS_MAX {
            STREAMS.fetch_sub(1, Ordering::SeqCst);
            return refuse(503, &format!("{STREAMS_MAX} live editors are connected to this server: try again later")).into();
        }
        if let Some(p) = st.participants.iter_mut().find(|p| p.pid == pid) {
            p.streams += 1;
            p.streamed = true;
            if fresh {
                p.base = after;
            }
        }
        s.wake.notify_all();
    }
    let guest = crate::workspace::guest_of().map(|owner| Box::new((owner, cx.me.user.clone())));
    Reply::Events(EventStream { session: s, pid, after, wanted: cx.query.text("session"), headers: Vec::new(), guest })
}

impl EventStream {
    pub(super) fn with_headers(mut self, headers: Vec<Header>) -> Self {
        self.headers.extend(headers);
        self
    }

    /// Starts the stream's thread, which answers `req`; when no thread can start, the request is dropped with the connection.
    pub(super) fn spawn(self, req: tiny_http::Request) {
        let started = std::thread::Builder::new().name("live-session".into()).stack_size(256 << 10).spawn(move || {
            let w = req.into_writer();
            self.run(w);
        });
        if let Err(e) = started {
            progress!("a live session's event stream couldn't start a thread: {e}");
            STREAMS.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Writes the stream's answer and its events until the editor goes, or must reload.
    fn run(self, mut w: Box<dyn Write + Send>) {
        let _ = self.write_events(&mut w);
        drop(w);
        let s = &self.session;
        {
            let mut st = s.lock();
            if let Some(p) = st.participants.iter_mut().find(|p| p.pid == self.pid) {
                p.streams = p.streams.saturating_sub(1);
                p.since = Instant::now();
            }
        }
        STREAMS.fetch_sub(1, Ordering::SeqCst);
        // A reconnect within the grace keeps the participant; after it they leave, and an idle session closes.
        std::thread::sleep(GRACE + Duration::from_millis(100));
        {
            let mut st = s.lock();
            st.sweep();
        }
        s.wake.notify_all();
        close_if_idle(s);
    }

    fn write_events(&self, w: &mut Box<dyn Write + Send>) -> std::io::Result<()> {
        let mut head = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nX-Accel-Buffering: no\r\n",
        );
        for h in &self.headers {
            head.push_str(&format!("{}: {}\r\n", h.field, h.value));
        }
        head.push_str("\r\n");
        w.write_all(head.as_bytes())?;
        let s = &self.session;
        let (mut sent, mut note_no, mut chat_no) = (self.after, 0, 0);
        let mut first = true;
        // (the session's id as this stream began: another since means a new area took this one's place)
        let mut id = String::new();
        loop {
            let mut out = String::new();
            let mut end = false;
            // (Read before the session's lock is taken: the records are a file.)
            let lapsed = self.guest.as_deref().and_then(|(owner, user)| crate::invites::lapsed(owner, &s.name, user));
            {
                let mut st = s.lock();
                if let Some(why) = lapsed {
                    st.leave(&self.pid);
                    s.wake.notify_all();
                    event(&mut out, "removed", &serde_json::json!({ "why": why }));
                    drop(st);
                    w.write_all(out.as_bytes())?;
                    return w.flush();
                }
                let waited = Instant::now();
                loop {
                    st.sweep();
                    if first {
                        first = false;
                        note_no = st.note_no;
                        id.clone_from(&st.id);
                        if !self.wanted.is_empty() && self.wanted != st.id {
                            let told = st.replaced.as_ref().filter(|r| r.before == self.wanted).map(Replaced::told);
                            let afresh = || serde_json::json!({ "why": "the live session restarted afresh: load the area again" });
                            event(&mut out, "reload", &told.unwrap_or_else(afresh));
                            end = true;
                            break;
                        }
                        let mut hello =
                            serde_json::json!({ "session": st.id, "head": st.head, "saved": st.saved_seq, "version": st.version });
                        hello["presence"] = st.presence();
                        hello["chat"] = st.chat_history().into();
                        chat_no = st.chat_no;
                        event(&mut out, "hello", &hello);
                    }
                    if id != st.id {
                        event(&mut out, "reload", &st.replaced.as_ref().map_or_default(Replaced::told));
                        end = true;
                        break;
                    }
                    if let Some(why) = &st.ended {
                        event(&mut out, "reload", &serde_json::json!({ "why": why }));
                        end = true;
                        break;
                    }
                    if let Some((_, why)) = st.removed.iter().find(|(p, _)| *p == self.pid) {
                        event(&mut out, "removed", &serde_json::json!({ "why": why }));
                        end = true;
                        break;
                    }
                    match st.after(sent) {
                        Ok(entries) => {
                            for e in entries {
                                out.push_str(&format!("id: {}\nevent: command\ndata: {}\n\n", e.seq, e.json()));
                                sent = e.seq;
                            }
                        }
                        Err(why) => {
                            event(&mut out, "reload", &serde_json::json!({ "why": why }));
                            end = true;
                            break;
                        }
                    }
                    let (mut presence, mut history) = (false, false);
                    let seen = note_no;
                    for (no, n) in st.notes.iter().filter(|(no, _)| *no > seen) {
                        note_no = *no;
                        match n {
                            Note::Presence => presence = true,
                            Note::Saved { seq, version, fingerprint } => {
                                event(
                                    &mut out,
                                    "saved",
                                    &serde_json::json!({ "seq": seq, "version": version, "fingerprint": fingerprint }),
                                );
                            }
                            Note::Resync { pid } if *pid == self.pid => event(
                                &mut out,
                                "resync",
                                &serde_json::json!({ "why": "this editor's area differs from the one the session saved" }),
                            ),
                            Note::Resync { .. } => {}
                            Note::History => history = true,
                        }
                    }
                    if presence {
                        event(&mut out, "presence", &st.presence());
                    }
                    if history {
                        event(&mut out, "history", &serde_json::json!({}));
                    }
                    let said = chat_no;
                    for c in st.chat.iter().filter(|c| c.no > said) {
                        event(&mut out, "chat", &c.json());
                        chat_no = c.no;
                    }
                    if !out.is_empty() {
                        break;
                    }
                    let left = HEARTBEAT.saturating_sub(waited.elapsed());
                    if left.is_zero() {
                        event(&mut out, "ping", &serde_json::json!({ "head": st.head }));
                        break;
                    }
                    // (Waking at least every GRACE: a participant who left without a word is swept and the others told.)
                    st = s.wake.wait_timeout(st, left.min(GRACE)).unwrap_or_else(PoisonError::into_inner).0;
                    if id == st.id && !st.participants.iter().any(|p| p.pid == self.pid) && !st.removed.iter().any(|(p, _)| *p == self.pid)
                    {
                        // (They left, or were swept as away: the stream ends, and an editor awake again opens another.)
                        end = true;
                        break;
                    }
                }
            }
            w.write_all(out.as_bytes())?;
            w.flush()?;
            if end {
                return Ok(());
            }
        }
    }
}

/// Adds Server-Sent Event `name` with `data` (one line of JSON) to `out`.
fn event(out: &mut String, name: &str, data: &serde_json::Value) {
    out.push_str(&format!("event: {name}\ndata: {data}\n\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> State {
        let mut st = State::new("s1".into(), "v0".into());
        st.enter("pa", "Ann", "local", Kind::Human, 0).unwrap();
        st.enter("pb", "Bob", "local", Kind::Human, 0).unwrap();
        st
    }

    fn add(st: &mut State, pid: &str, op: &str) -> Result<(u64, bool), Refused> {
        st.append(pid, op, r#"{"type":"stroke","points":[{"x":0.1,"y":2.0000000000000004}]}"#, None, |_| Ok(()))
    }

    #[test]
    fn commands_are_numbered_in_the_order_they_come_and_kept_byte_for_byte() {
        let mut st = session();
        assert_eq!(add(&mut st, "pa", "a1").unwrap(), (1, false));
        assert_eq!(add(&mut st, "pb", "b1").unwrap(), (2, false));
        assert_eq!(add(&mut st, "pa", "a2").unwrap(), (3, false));
        let all = st.after(0).unwrap();
        assert_eq!(all.iter().map(|e| (e.seq, e.by.as_str())).collect::<Vec<_>>(), [(1, "Ann"), (2, "Bob"), (3, "Ann")]);
        assert!(all[0].json().contains(r#""y":2.0000000000000004"#), "{}", all[0].json());
        assert_eq!(st.after(2).unwrap().len(), 1);
        assert!(st.after(3).unwrap().is_empty());
    }

    #[test]
    fn a_retried_command_keeps_its_first_place_and_is_logged_once() {
        let mut st = session();
        add(&mut st, "pa", "a1").unwrap();
        add(&mut st, "pb", "b1").unwrap();
        assert_eq!(add(&mut st, "pa", "a1").unwrap(), (1, true));
        // (Another participant's op of the same name is another command.)
        assert_eq!(add(&mut st, "pb", "a1").unwrap(), (3, false));
        assert_eq!(st.head, 3);
    }

    #[test]
    fn a_command_that_cant_be_written_to_disk_is_not_taken() {
        let mut st = session();
        let r = st.append("pa", "a1", r#"{"type":"x"}"#, None, |_| anyhow::bail!("disk full"));
        assert!(matches!(r, Err(Refused(500, _))));
        assert_eq!(st.head, 0);
        assert_eq!(add(&mut st, "pa", "a1").unwrap(), (1, false), "the retry is a new command");
    }

    #[test]
    fn an_undo_is_refused_when_the_log_moved_on_since_its_sender_looked() {
        let mut st = session();
        add(&mut st, "pa", "a1").unwrap();
        add(&mut st, "pb", "b1").unwrap();
        let r = st.append("pa", "u1", r#"{"type":"undo"}"#, Some(1), |_| Ok(()));
        assert!(matches!(r, Err(Refused(409, ref b)) if b["head"] == 2));
        assert_eq!(st.append("pa", "u2", r#"{"type":"undo"}"#, Some(2), |_| Ok(())).unwrap(), (3, false));
    }

    #[test]
    fn the_log_is_bounded_until_a_save() {
        let mut st = session();
        for k in 0..UNSAVED_MAX {
            st.push(Entry { seq: k as u64 + 1, pid: "pa".into(), by: "Ann".into(), op: format!("o{k}"), cmd: "{}".into() });
        }
        let r = add(&mut st, "pa", "one-more");
        assert!(matches!(r, Err(Refused(503, ref b)) if b["full"] == true));
        st.saved(st.head, "v1".into(), "f");
        assert!(add(&mut st, "pa", "one-more").is_ok());
        let mut big = session();
        big.unsaved_bytes = UNSAVED_BYTES_MAX;
        big.head = 1;
        assert!(matches!(add(&mut big, "pa", "x"), Err(Refused(503, _))));
    }

    #[test]
    fn one_editor_saves_alone_and_two_that_differ_both_load_again_then_one_is_enough() {
        let mut alone = State::new("s".into(), "v".into());
        alone.enter("pa", "Ann", "local", Kind::Human, 0).unwrap();
        add(&mut alone, "pa", "a0").unwrap();
        assert_eq!(alone.report("pa", 1, "aaa"), (true, false), "alone, Ann's word is enough");

        let mut st = session();
        add(&mut st, "pa", "a0").unwrap();
        assert_eq!(st.report("pa", 1, "aaa"), (false, false));
        // Everyone reported and no two agree: both load the area again (Bob by his answer, Ann by a notice).
        assert_eq!(st.report("pb", 1, "bbb"), (false, true));
        assert!(st.notes.iter().any(|(_, n)| matches!(n, Note::Resync { pid } if pid == "pa")));
        // If they still differ, one's word is enough until the next save, so the session still saves.
        assert_eq!(st.report("pa", 1, "aaa"), (true, false));
        st.saved(1, "v1".into(), "aaa");
        add(&mut st, "pb", "b0").unwrap();
        assert_eq!(st.report("pb", 2, "ccc"), (false, false), "two needed again after the save");
    }

    #[test]
    fn the_fingerprint_is_the_editors() {
        // The editor's own fingerprint of this area (js/share.js `fingerprint`, run in Node 24): sorted keys by UTF-16 code
        // units, JSON.stringify's strings, numbers as written, the top level's export and lastExport left out.
        let area = r#"{"name":"town","nx":3,"export":{"hak":"x"},"lastExport":5,"heights":{"0":0.10000000149011612,"1":0,"2":1.0000000116860974e-7,"3":2.499999944549077e+21},"Zeta":1,"éa":"naïve \"q\" \\ \n\t\u0001 €𝄞","Ω":[true,null,{"9":1,"10":0,"b":2,"a":[1.5,"x"]}],"aa":0.30000000000000004,"odd":{"1":5,"4294967294":3,"01":1,"4294967295":2,"b":4},"big":{"0":0,"1":0.3333333432674408,"2":0.6666666865348816,"3":1,"4":1.3333333730697632,"5":1.6666666269302368,"6":2,"7":2.3333332538604736,"8":2.6666667461395264,"9":3,"10":3.3333332538604736,"11":3.6666667461395264}}"#;
        assert_eq!(fingerprint(area.as_bytes()).unwrap(), "7521f12259558475");
        // Spaces and key order don't matter; a changed number does, as does a nested export.
        let spaced = area.replace("\"nx\":3", "\"nx\" : 3").replace(r#""name":"town","#, "") + "";
        let moved = spaced.replacen('{', r#"{"name":"town","#, 1);
        assert_eq!(fingerprint(moved.as_bytes()).unwrap(), "7521f12259558475");
        assert_ne!(fingerprint(area.replace("1.5", "1.50").as_bytes()).unwrap(), "7521f12259558475");
        assert_ne!(fingerprint(area.replace(r#""b":2"#, r#""b":2,"export":1"#).as_bytes()).unwrap(), "7521f12259558475");
        assert!(fingerprint(b"{\"a\":").is_err());
        // Array-index keys come first, smallest first; "01" and 2^32 - 1 are not indices.
        assert_eq!(
            (array_index("10"), array_index("01"), array_index("4294967295"), array_index("4294967294")),
            (Some(10), None, None, Some(4_294_967_294))
        );
    }

    #[test]
    fn participants_are_bounded_and_belong_to_who_joined() {
        let mut st = State::new("s".into(), "v".into());
        for k in 0..PARTICIPANTS_MAX {
            st.enter(&format!("p{k}"), "x", "local", Kind::Human, 0).unwrap();
        }
        assert!(matches!(st.enter("one-more", "x", "local", Kind::Human, 0), Err(Refused(503, _))));
        assert!(st.enter("p0", "x", "local", Kind::Human, 0).is_ok(), "already in");
        assert!(matches!(st.enter("p0", "x", "mallory", Kind::Human, 0), Err(Refused(403, _))));
        assert!(matches!(st.member("p1", "mallory"), Err(Refused(403, _))));
        assert!(matches!(st.member("nobody", "local"), Err(Refused(409, ref b)) if b["rejoin"] == true));
    }

    #[test]
    fn a_snapshot_lets_the_log_before_it_go_and_an_editor_that_differs_is_told_to_resync() {
        let mut st = session();
        for k in 0..5 {
            add(&mut st, "pa", &format!("a{k}")).unwrap();
        }
        // Two in the session: one report is not enough. Carl joins and agrees with Ann, who is then asked, once.
        st.enter("pc", "Carl", "local", Kind::Human, 0).unwrap();
        assert_eq!(st.report("pb", 4, "bbb"), (false, false));
        assert_eq!(st.report("pa", 5, "aaa"), (false, false), "Ann alone");
        assert!(matches!(st.snapshot_ok("pa", 5, "aaa"), Err(Refused(409, ref b)) if b["unconfirmed"] == true));
        assert_eq!(st.report("pb", 5, "bbb"), (false, false), "Bob differs");
        assert_eq!(st.report("pc", 5, "aaa"), (true, false), "Carl agrees with Ann");
        assert_eq!(st.report("pa", 5, "aaa"), (false, false), "Carl's upload is awaited");
        assert!(st.snapshot_ok("pc", 5, "aaa").is_ok());
        assert!(matches!(st.snapshot_ok("pb", 5, "bbb"), Err(Refused(409, _))), "nobody agrees with Bob");
        assert!(matches!(st.snapshot_ok("pc", 6, "aaa"), Err(Refused(409, _))), "past the head");
        let tail = st.saved(5, "v1".into(), "aaa");
        assert!(tail.is_empty());
        assert_eq!((st.saved_seq, st.unsaved(), st.unsaved_bytes), (5, 0, 0));
        assert!(st.notes.iter().any(|(_, n)| matches!(n, Note::Resync { pid } if pid == "pb")), "Bob's 5 differed");
        assert!(st.notes.iter().any(|(_, n)| matches!(n, Note::Saved { seq: 5, .. })));
        assert!(matches!(st.snapshot_ok("pa", 5, "aaa"), Err(Refused(409, ref b)) if b["stale"] == true), "a second one for 5 is stale");
        // A report at the save that differs is told to resync; one that matches is not.
        assert_eq!(st.report("pb", 5, "bbb"), (false, true));
        assert_eq!(st.report("pa", 5, "aaa"), (false, false));
        // The commands before the save are still there to resume from (RESUME_KEEP), and the next one carries on.
        assert_eq!(st.after(2).unwrap().len(), 3);
        assert_eq!(add(&mut st, "pb", "b1").unwrap(), (6, false));
    }

    #[test]
    fn an_editor_too_far_behind_or_ahead_is_told_to_reload() {
        let mut st = session();
        let n = RESUME_KEEP as u64 + 20;
        for k in 0..n {
            add(&mut st, "pa", &format!("a{k}")).unwrap();
        }
        st.saved(n, "v1".into(), "f");
        assert!(st.after(n - RESUME_KEEP as u64).is_ok(), "within what is kept");
        assert!(st.after(5).is_err(), "before it");
        assert!(st.after(n + 1).is_err(), "ahead of the log");
        // The dedupe goes with the commands let go.
        assert_eq!(add(&mut st, "pa", "a0").unwrap(), (n + 1, false));
    }

    #[test]
    fn the_floor_is_where_every_participants_undo_history_reaches_back_to() {
        let mut st = State::new("s".into(), "v".into());
        st.head = 9;
        st.enter("pa", "Ann", "local", Kind::Human, 2).unwrap();
        st.enter("pb", "Bob", "local", Kind::Human, 7).unwrap();
        assert_eq!(st.floor(), 7, "Bob has no undo step for 3 to 7");
        st.leave("pb");
        assert_eq!(st.floor(), 2);
    }

    #[test]
    fn a_participant_whose_stream_closed_leaves_after_the_grace() {
        let mut st = session();
        st.participants[0].streams = 1;
        st.participants[1].streamed = true;
        st.participants[1].since = Instant::now() - GRACE * 2;
        st.sweep();
        assert_eq!(st.participants.iter().map(|p| p.pid.as_str()).collect::<Vec<_>>(), ["pa"]);
        assert!(matches!(st.notes.back(), Some((_, Note::Presence))));
    }

    #[test]
    fn an_editor_that_says_it_is_there_is_out_once_it_has_been_quiet_too_long() {
        // (Ann's computer went to sleep, her stream still open as far as the engine can tell; Bob's editor never says.)
        let mut st = session();
        st.participants.iter_mut().for_each(|p| p.streams = 1);
        st.participants[0].here = Some(Instant::now() - AWAY / 2);
        st.sweep();
        assert_eq!(st.participants.len(), 2, "a beat or two missed");
        st.participants[0].here = Some(Instant::now() - AWAY);
        st.sweep();
        assert_eq!(st.participants.iter().map(|p| p.pid.as_str()).collect::<Vec<_>>(), ["pb"]);
        assert!(matches!(st.notes.back(), Some((_, Note::Presence))), "the others are told");
        // Awake again, their next stream takes them back under the same id.
        st.enter("pa", "Ann", "local", Kind::Human, 0).unwrap();
        st.sweep();
        assert_eq!(st.participants.len(), 2);
    }

    #[test]
    fn one_who_joined_has_longer_to_open_their_first_stream() {
        // (A busy editor loads and draws the area before it asks for its stream: it isn't swept as one who left.)
        let mut st = session();
        st.participants[0].streams = 1;
        st.participants[1].since = Instant::now() - GRACE * 2;
        st.sweep();
        assert_eq!(st.participants.len(), 2);
        st.participants[1].since = Instant::now() - JOIN_GRACE - GRACE;
        st.sweep();
        assert_eq!(st.participants.iter().map(|p| p.pid.as_str()).collect::<Vec<_>>(), ["pa"]);
    }

    #[test]
    fn the_log_on_disk_reads_back_whole_and_one_after_another_save_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("landscaper-session-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Session { name: "cave".into(), dir: dir.clone(), state: Mutex::new(session()), wake: Condvar::new() };
        {
            let mut st = s.lock();
            s.rewrite(&st, &[]).unwrap();
            for k in 0..3 {
                st.append("pa", &format!("a{k}"), r#"{"type":"stroke","n":1.5}"#, None, |e| s.persist(e)).unwrap();
            }
        }
        // A line cut short by a crash is dropped, with nothing after it.
        let path = s.log_path();
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(br#"{"seq":4,"by":"Ann","pid":"pa","op":"a3","cmd":{"ty"#).unwrap();
        drop(f);
        let back = read_log(&path, "v0").unwrap();
        assert_eq!((back.id.as_str(), back.saved_seq, back.head), ("s1", 0, 3));
        assert_eq!(back.after(0).unwrap()[2].cmd, r#"{"type":"stroke","n":1.5}"#);
        assert_eq!(back.ops.get(&("pa".to_string(), "a1".to_string())), Some(&2), "a retry after a restart is still known");
        // After a save, the file holds the header and the commands since.
        {
            let mut st = s.lock();
            let tail = st.saved(2, "v1".into(), "f");
            s.rewrite(&st, &tail).unwrap();
        }
        let back = read_log(&path, "v1").unwrap();
        assert_eq!((back.saved_seq, back.head, back.log.len()), (2, 3, 1));
        // The area saved some other way since: the log can't follow it, and is set aside.
        assert!(read_log(&path, "v-other").is_none());
        assert!(!path.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "the stale log is kept beside");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_is_numbered_in_order_and_says_who_from_their_place_in_the_session() {
        let mut st = session();
        st.enter("pc", "Claude", "local", Kind::Agent, 0).unwrap();
        let a = st.say("pa", "  raise a hill?  ").unwrap();
        let c = st.say("pc", "on it").unwrap();
        assert!(c == a + 1, "{a} then {c}");
        let h = st.chat_history();
        assert_eq!(
            (h[0]["by"].as_str(), h[0]["kind"].as_str(), h[0]["text"].as_str()),
            (Some("Ann"), Some("human"), Some("raise a hill?"))
        );
        assert_eq!((h[1]["by"].as_str(), h[1]["kind"].as_str(), h[1]["pid"].as_str()), (Some("Claude"), Some("agent"), Some("pc")));
        // The presence says which participant is an AI.
        let p = st.presence();
        assert_eq!(p["participants"][2]["kind"], "agent");
        assert_eq!(p["participants"][0]["kind"], "human");
        // Never part of the log, so never of the area, its fingerprint or undo.
        assert_eq!((st.head, st.log.len()), (0, 0));
    }

    #[test]
    fn chat_is_bounded_plain_text_from_someone_in_the_session() {
        let mut st = session();
        assert!(matches!(st.say("pa", " \n\t "), Err(Refused(400, _))), "empty");
        assert!(matches!(st.say("pa", &"x".repeat(CHAT_CHARS + 1)), Err(Refused(400, _))), "too long");
        assert!(st.say("pa", &"é".repeat(CHAT_CHARS)).is_ok(), "characters, not bytes");
        assert!(matches!(st.say("nobody", "hi"), Err(Refused(409, _))));
        st.say("pb", "a\u{7}b\nc").unwrap();
        assert_eq!(st.chat.back().unwrap().text, "ab\nc", "control characters dropped, line breaks kept");
        // A burst is bounded per participant; the others can still talk.
        for k in 0..CHAT_BURST - 1 {
            st.say("pb", &format!("m{k}")).unwrap();
        }
        assert!(matches!(st.say("pb", "one more"), Err(Refused(429, _))));
        assert!(st.say("pa", "still me").is_ok());
        st.participants.iter_mut().find(|p| p.pid == "pb").unwrap().said.iter_mut().for_each(|t| *t -= CHAT_WINDOW);
        assert!(st.say("pb", "later").is_ok(), "after the window");
    }

    #[test]
    fn the_hello_carries_the_last_messages_and_the_session_keeps_a_bounded_history() {
        let mut st = session();
        for k in 0..CHAT_KEEP + 7 {
            let pid = if k % 2 == 0 { "pa" } else { "pb" };
            st.participants.iter_mut().for_each(|p| p.said.clear());
            st.say(pid, &format!("m{k}")).unwrap();
        }
        assert_eq!(st.chat.len(), CHAT_KEEP);
        let h = st.chat_history();
        assert_eq!(h.len(), CHAT_HELLO);
        assert_eq!(h[0]["text"], format!("m{}", CHAT_KEEP + 7 - CHAT_HELLO));
        assert_eq!(h[CHAT_HELLO - 1]["text"], format!("m{}", CHAT_KEEP + 6));
        let nos: Vec<u64> = h.iter().map(|m| m["no"].as_u64().unwrap()).collect();
        assert!(nos.windows(2).all(|w| w[1] == w[0] + 1), "oldest first, in order");
    }

    #[test]
    fn ids_and_names_are_checked() {
        assert!(pid_ok("p0123456789abcdef") && !pid_ok("p0123") && !pid_ok("../../etc/passwd!"));
        assert!(op_ok("a-1_2.3:4") && !op_ok("") && !op_ok(&"x".repeat(65)) && !op_ok("a b"));
        assert_eq!(clean_name("  Ann\u{7}  "), "Ann");
        assert_eq!(clean_name(""), "Builder");
        assert_eq!(clean_name(&"y".repeat(99)).len(), 40);
        assert!(fingerprint_ok("abc123") && !fingerprint_ok("a/b"));
    }
}
