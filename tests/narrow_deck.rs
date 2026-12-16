// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bridges over a deep canyon that the path check once couldn't cross, and the game neither.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    root: PathBuf,
}

impl Drop for Run {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// An 8 by 8 tile area of heights `z` (by y, metres) with `bridge` over it, through `landscaper check`: whether the bridge is crossed.
fn crossed(tag: &str, z: impl Fn(f32) -> f32, bridge: serde_json::Value) -> bool {
    check(tag, z, bridge)["bridges"][0]["crossed"] == true
}

/// [`crossed`]'s area through `landscaper check`: its report.
fn check(tag: &str, z: impl Fn(f32) -> f32, bridge: serde_json::Value) -> serde_json::Value {
    let run = Run { root: Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{tag}-{}", std::process::id())) };
    let _ = std::fs::remove_dir_all(&run.root);
    std::fs::create_dir_all(run.root.join("xdg")).unwrap();
    let (tiles, n) = (8, 8 * 16 + 1);
    let heights: Vec<u8> = (0..n * n).flat_map(|k| z((k / n) as f32 * 0.625).to_le_bytes()).collect();
    std::fs::write(run.root.join("cny.f32"), heights).unwrap();
    std::fs::write(run.root.join("cny.materials"), vec![0u8; n * n]).unwrap();
    let area = serde_json::json!({
        "name": "cny", "tiles": tiles, "tilesY": tiles, "spacing": 0.625, "width": n, "height": n, "data": "cny.f32",
        "materials": "cny.materials", "palette": ["grassMedium"], "bridges": [bridge],
    });
    let file = run.root.join("cny.json");
    std::fs::write(&file, area.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
        .args(["check", "--json", file.to_str().unwrap()])
        .env("XDG_DATA_HOME", run.root.join("xdg"))
        .env("HOME", &run.root)
        .env_remove("NWN_ROOT")
        .env_remove("LANDSCAPER_MODULE_REPO")
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{said}");
    let report: serde_json::Value = serde_json::Deserializer::from_str(&said[said.find("\n{").map_or(0, |k| k + 1)..])
        .into_iter()
        .next()
        .and_then(Result::ok)
        .unwrap_or_else(|| panic!("no report in: {said}"));
    eprintln!("{tag}: {}", report["warnings"]);
    report
}

/// A canyon floor at 6 m from y 32 to 48 between a bank at `south` m and one at `north` m, its walls 4 m across.
fn canyon(south: f32, north: f32) -> impl Fn(f32) -> f32 {
    move |y| match y {
        y if (32.0..=48.0).contains(&y) => 6.0,
        y if y < 28.0 => south,
        y if y < 32.0 => 6.0 + (south - 6.0) * (32.0 - y) / 4.0,
        y if y <= 52.0 => 6.0 + (north - 6.0) * (y - 48.0) / 4.0,
        _ => north,
    }
}

/// A 3 m rope bridge, off its tiles' middle lines. Its deck's sides drop 19 m, which once took a walkmesh sample off each side
/// and left too little for a tile's path node, and the bank tile it leaves had no exit towards it: the game's exits are at fixed
/// points, and the deck met the bank's edge between them.
#[test]
fn a_narrow_rope_bridge_off_its_tiles_middle_is_crossed() {
    // Its middle 2.4 m into its tiles: the north-south exits are at 5 m (or 2.5 and 7.5 m together).
    let bridge = serde_json::json!({ "from": [42.4, 22.0], "to": [42.4, 58.0], "width": 3, "style": "rope" });
    assert!(crossed("narrow-deck", canyon(25.0, 25.0), bridge));
}

/// A deck whose far end ramps down to a bank lower than the rim it passes over: the ramp's end, and the ground beyond it, were
/// under its tiles' split between the deck and the ground under it, and shut, so the deck led nowhere.
#[test]
fn a_deck_ramping_down_to_a_lower_bank_is_crossed() {
    // The north rim 0.5 m under the deck, falling from y 56 to 62 to a bank 3 m under it.
    let rim = canyon(26.8, 26.5);
    let z = move |y: f32| if y <= 56.0 { rim(y) } else { 26.5 - 2.5 * ((y - 56.0) / 6.0).min(1.0) };
    let bridge = serde_json::json!({ "from": [42.4, 22.0], "to": [42.4, 70.0], "width": 4, "style": "planks", "deck": 27.0 });
    assert!(crossed("ramp-deck", z, bridge));
}

/// A deck over a deep canyon whose ends lie a metre over flat banks, inside their tiles: too low to walk under, yet over the
/// ground enough that those tiles were stacked, and the bank past each end, under their split, was shut from the deck.
#[test]
fn a_deck_a_metre_over_its_banks_is_crossed() {
    let bridge = serde_json::json!({ "from": [45.0, 24.0], "to": [45.0, 56.0], "width": 4, "style": "planks", "deck": 27.0 });
    assert!(crossed("low-ends", canyon(26.0, 26.0), bridge));
}

/// A deck whose end lies a metre over its bank, with the canyon's rim in the end's tile: the deck's sides walled the bank beside it
/// into pockets the tile joined only round the deck's end, too winding for the game's in-tile search.
#[test]
fn a_deck_end_low_over_a_bank_by_the_rim_leaves_no_winding_tile() {
    let bridge = serde_json::json!({ "from": [45.0, 21.5], "to": [45.0, 56.0], "width": 4, "style": "planks", "deck": 27.0 });
    let report = check("low-end-rim", canyon(26.0, 26.0), bridge);
    assert_eq!(report["bridges"][0]["crossed"], true);
    let winding: Vec<_> = report["warnings"].as_array().unwrap().iter().filter(|w| w["kind"] == "expensive_crossing").collect();
    assert!(winding.is_empty(), "{winding:?}");
}

/// A deck whose end lies under a metre over a bank that falls away toward the rim in the end's tile, so there is room under the
/// deck by the rim: that room set the height between the layers, over the bank by the end, which was then shut under the deck
/// in both layers and left a block the tile's routes wound round.
#[test]
fn a_deck_end_over_a_bank_falling_to_the_rim_leaves_no_winding_tile() {
    // Level with the deck less 0.6 m at y 20, sinking 0.1 m a metre to y 26 and 0.7 m a metre from there to the rim at y 30.
    let bank = |y: f32| 26.4 - 0.1 * (y.min(26.0) - 20.0) - 0.7 * (y - 26.0).max(0.0);
    let z = move |y: f32| match y {
        y if y < 20.0 => 26.4,
        y if y < 30.0 => bank(y),
        y if y < 32.0 => bank(30.0) + (6.0 - bank(30.0)) * (y - 30.0) / 2.0,
        y => canyon(26.0, 26.0)(y),
    };
    let bridge = serde_json::json!({ "from": [46.0, 20.5], "to": [46.0, 56.0], "width": 4.2, "style": "planks", "deck": 27.0 });
    let report = check("falling-bank", z, bridge);
    assert_eq!(report["bridges"][0]["crossed"], true);
    let winding: Vec<_> = report["warnings"].as_array().unwrap().iter().filter(|w| w["kind"] == "expensive_crossing").collect();
    assert!(winding.is_empty(), "{winding:?}");
}
