// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The sky pack every Landscaper has: Layonara skies ([`PACK`], docs/LAYONARA-SKIES.md), a clear day and a starry night. At 12 MB
//! to download it isn't in the program: the server gets it in the background from the list of packs, once, when it starts, and
//! until it is there (or with no network) the looks pick the game's skies as before. Removed by hand, it stays removed.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::*;

/// The pack's id in the index.
pub const PACK: &str = "layonara-skies";
/// `off` (or `0`) never fetches it by itself; `skies get` still does.
const SETTING: &str = "LANDSCAPER_DEFAULT_SKIES";
/// How long after a try that failed the next one may start (the editor's asking for the skies starts it).
const AGAIN: Duration = Duration::from_secs(600);
/// How long a team server's review service may take to say the module's haks, which decide a sky's row.
const HAKS_WITHIN: Duration = Duration::from_secs(900);

#[derive(Default)]
struct State {
    running: bool,
    tried: Option<Instant>,
    /// Bytes fetched, of how many (0 until the download says).
    done: u64,
    total: u64,
}

static STATE: Mutex<State> = Mutex::new(State { running: false, tried: None, done: 0, total: 0 });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the sky library in `dir` still wants the pack: it isn't there and nobody removed it.
fn wanted(dir: &Path) -> Result<bool> {
    let l = Library::open(dir)?;
    Ok(l.pack(PACK).is_none() && !l.declined.iter().any(|d| d == PACK))
}

/// Gets the pack in the background, unless the library has it, it was removed, the setting says not to, or a try is under way or
/// failed a moment ago. (The browser's engine has neither threads nor a network: its page installs its packs.)
pub fn fetch() {
    let off = || crate::config::setting(SETTING).is_some_and(|v| ["off", "0", "no", "false"].contains(&v.trim()));
    if cfg!(target_family = "wasm") || off() || !wanted(&sky_dir()).unwrap_or(false) {
        return;
    }
    let first = {
        let mut s = state();
        if s.running || s.tried.is_some_and(|t| t.elapsed() < AGAIN) {
            return;
        }
        let first = s.tried.is_none();
        *s = State { running: true, tried: Some(Instant::now()), ..State::default() };
        first
    };
    let started = std::thread::Builder::new().name("default-skies".into()).spawn(move || {
        // (its end is recorded even if it panics, or the panel would wait for it for ever)
        struct Ended;
        impl Drop for Ended {
            fn drop(&mut self) {
                let mut s = state();
                s.running = false;
                s.tried = Some(Instant::now());
            }
        }
        let _ended = Ended;
        match get() {
            Ok(Some(r)) => progress!("skies: installed {} {}, the skies of Clear day and Dark night", r.name, r.version),
            Ok(None) => {}
            // (said once: a computer that is offline stays so for a while)
            Err(e) if first => progress!("The default skies could not be fetched, so the looks use the game's for now: {e:#}"),
            Err(_) => {}
        }
    });
    if started.is_err() {
        state().running = false;
    }
}

/// Downloads and installs the pack; `None` when there is no game to add skies to, or the index doesn't list it.
fn get() -> Result<Option<Installed>> {
    let started = Instant::now();
    while !crate::models::editor_haks().settled {
        ensure!(started.elapsed() < HAKS_WITHIN, "the review service hasn't given the module's haks");
        std::thread::sleep(Duration::from_secs(5));
    }
    if module_game().and_then(module_table).is_err() {
        return Ok(None);
    }
    let index = crate::packs::fetch_index(&crate::packs::index_url(), Kind::Sky)?;
    let Ok((source, expect)) = crate::packs::find_in_index(&index, PACK) else { return Ok(None) };
    let progress = |step: &'static str, done: u64, total: u64| {
        if step == "downloading" {
            let mut s = state();
            (s.done, s.total) = (done, total);
        }
    };
    install(&source, &expect, &progress).map(Some)
}

/// What the Sky & fog panel says while the pack is on its way (`{ pack, done, total }`, bytes), else null.
pub(super) fn fetching() -> Value {
    let s = state();
    if s.running { json!({ "pack": PACK, "done": s.done, "total": s.total }) } else { Value::Null }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_wanted_until_it_is_installed_or_removed() {
        let dir = std::env::temp_dir().join(format!("ls-default-skies-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(wanted(&dir).unwrap(), "a new library");
        std::fs::create_dir_all(&dir).unwrap();
        let catalog = |text: &str| std::fs::write(dir.join("catalog.json"), text).unwrap();
        catalog(r#"{"skies":[],"packs":[{"id":"layonara-skies","name":"L","files":[]}]}"#);
        assert!(!wanted(&dir).unwrap());
        remove_from(&dir, PACK, false, &|_: &[String]| Vec::new()).unwrap();
        assert!(!wanted(&dir).unwrap(), "removed by hand: not fetched again");
        catalog(r#"{"skies":[],"packs":[{"id":"other","name":"O","files":[]}]}"#);
        remove_from(&dir, "other", false, &|_: &[String]| Vec::new()).unwrap();
        assert!(wanted(&dir).unwrap(), "removing another pack says nothing about this one");
        catalog("{");
        assert!(wanted(&dir).is_err(), "a damaged library is left alone");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
