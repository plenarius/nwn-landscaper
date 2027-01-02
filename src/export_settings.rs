// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The area's export settings, from the editor's Export dialog: what the export builds, apart from how the area looks.
//!
//! ```json
//! "export": { "ground": "blended", "download": "smaller", "edge": "none", "tiles": "rebuild", "picture": 1024, "trees": "placeables",
//!             "deep_water": "swim", "ceiling": false, "ceiling_relief": 1.5, "ceiling_textures": ["rockCave", "rockSlate"],
//!             "sun_shadows": false, "edge_fade": { "north": [43, 50] } }
//! ```
//! Each key is optional; a missing one is the default: ground blended, the usual download, the scenery past the edge built, an
//! import's untouched tiles kept as the original tileset's own, each baked tile's ground picture 512 px a side, trees as
//! placeables, deep water closed (`walkable`: walked on its bed; `swim`: at swimming depth; `dive`: on a diving floor), and a cave's ceiling built
//! (generator/ceiling.rs) with [`CEILING_RELIEF`] of relief, in the walls' rock and rocks like it, the sun's shadows in the shade maps,
//! and the edge scenery fading from 25 to 50 m past each side. An area saved before the dialog keeps its ground and download in `atmosphere` (`"ground": "blended"`,
//! `"download": "smaller"`), read when `export` doesn't say. A canvas's `export` applies to every piece (crate::cut). The debugging
//! switches LS_BLEND_GROUND, LS_RDO, LS_NO_EDGE, LS_REBUILD_ALL, LS_BAKE, LS_TREE_PLACEABLES and LS_WALK_DEEP_WATER override the area's choices; the
//! export's report says what each was.

use serde_json::{Value as Json, json};

use crate::atmosphere::Ground;

/// How an area's deep water (deeper than wading) is walked. Walked either way, it keeps the game's deep-water surface, for
/// modules that script swimming by surface and make surfacemat.2da's deep water walkable themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeepWater {
    /// Not walked (the default).
    Blocked,
    /// Walked on its bed.
    Walkable,
    /// Walked at swimming depth under the surface (crate::heightmap::SWIM_DEPTH), on the bed where that is higher.
    Swim,
    /// As [`DeepWater::Swim`] by the shore, then on a smooth floor going down to the bed's depth, whatever the bed does (crate::dive).
    Dive,
}

impl DeepWater {
    /// The word in the area's `export` and the report.
    pub fn name(self) -> &'static str {
        match self {
            DeepWater::Blocked => "blocked",
            DeepWater::Walkable => "walkable",
            DeepWater::Swim => "swim",
            DeepWater::Dive => "dive",
        }
    }
}

/// surfacemat.2da's deep water: walked deep water's surface when neither the area nor the project
/// (`LANDSCAPER_DEEP_WATER_SURFACE`) chooses one.
pub const DEEP_WATER_SURFACE: u32 = 17;

/// The bed depths (m) between which walked deep water takes the short swimmers' row when an area sets one and doesn't say
/// others: shallower, wading; deeper, the deep-water row.
pub const SHORT_SWIM_DEPTHS: [f32; 2] = [0.6, 1.2];

/// Two bed depths written as text, `0.6,1.35`: the project's [`Settings::short_swim_depths`] (`LANDSCAPER_SHORT_SWIM_DEPTHS`).
pub fn short_depths(text: Option<&str>) -> Option<[f32; 2]> {
    let (a, b) = text?.split_once(',')?;
    Some([a.trim().parse().ok()?, b.trim().parse().ok()?])
}

/// A surfacemat.2da row written as text: a whole number from 0 to 255, else None.
pub fn surface_row(text: Option<&str>) -> Option<u32> {
    text.and_then(|t| t.trim().parse::<u32>().ok()).filter(|r| *r <= 255)
}

/// How deep (m) a cave's ceiling's domes and hollows go when the area doesn't say, and the most it may say.
pub const CEILING_RELIEF: f32 = 2.0;
pub const CEILING_RELIEF_MOST: f32 = 4.0;
/// How many textures a cave's ceiling blends at most.
pub const CEILING_TEXTURES: usize = 3;

/// The ground picture size when the area doesn't choose one (pixels a side).
pub const PICTURE: u32 = 512;

/// How far past the area's edge (m) its edge scenery starts and ends fading to the fog colour, on a side that doesn't say.
pub const EDGE_FADE: [f32; 2] = [25.0, 50.0];
/// The farthest a fade may end: the edge scenery reaches no farther.
pub const EDGE_FADE_MOST: f32 = 50.0;
/// The sides in [`Settings::edge_fade`]'s order.
pub const SIDES: [&str; 4] = ["west", "east", "south", "north"];

/// One area's export settings, the switches' overrides applied.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// How tiles of several textures are drawn.
    pub ground: Ground,
    /// Baked pictures encoded so they compress better (crate::dds::dds_with).
    pub smaller_download: bool,
    /// The scenery past the area's edge is built (a cave has none whatever this says).
    pub edge: bool,
    /// An import shows its original tileset's own border past its kept edge tiles (`"edge": "original"`, an import's default)
    /// rather than the Landscaper's scenery (`"build"`). It needs an import that recorded its border (crate::keep::border).
    pub original_border: bool,
    /// An import's every tile rebuilt, the untouched ones too (crate::keep).
    pub rebuild_all: bool,
    /// Pixels a side of each baked tile's ground picture.
    pub picture: u32,
    /// The area's trees (crate::objects::is_tree) written as placeables, the game drawing their models, rather than copied into
    /// every tile they stand over; they still cast the baked shadows and block walking.
    pub tree_placeables: bool,
    /// How deep water is walked: not at all, on its bed, at swimming depth, or on a diving floor.
    pub deep_water: DeepWater,
    /// The surfacemat.2da row walked deep water's walkmesh faces take: deep water's own (17) unless the area chooses another, as a
    /// module whose row 17 also marks chasms or lava makes a row of its own walkable instead.
    pub deep_water_surface: u32,
    /// The surfacemat.2da row walked deep water takes where its bed is [`Self::short_swim_depths`] deep, so a module's swimming
    /// lets tall creatures wade there while short ones swim; None (the default) keeps the band on the deep-water row.
    pub deep_water_short_surface: Option<u32>,
    /// The bed depths (m) the short swimmers' row lies between: shallower, the wading row; as deep or deeper, the deep-water row.
    /// At swim depth with that row, the walkmesh follows the bed down to the second, so tall creatures wade deeper than they swim.
    pub short_swim_depths: [f32; 2],
    /// Each waterfall gets the stock waterfall sound at its foot (generator/falls.rs), unless the area says `"fall_sounds": false`.
    pub fall_sounds: bool,
    /// A cave with a roof gets a ceiling over its open floor (generator/ceiling.rs), unless the area says `"ceiling": false`.
    pub ceiling: bool,
    /// How deep (m) the ceiling's domes and hollows go: 0 to [`CEILING_RELIEF_MOST`]; 0 lays it flat under the roof.
    pub ceiling_relief: f32,
    /// The library textures the ceiling blends (ids, [`CEILING_TEXTURES`] at most); empty: the walls' rock and rocks like it.
    pub ceiling_textures: Vec<String>,
    /// The shade maps carry the sun's shadows, unless the area says `"sun_shadows": false`: then only the sky's shade (hollows,
    /// corners, under things), as underground, for a module that draws shadows of its own that follow a moving sun.
    pub sun_shadows: bool,
    /// Where the edge scenery fades on each side ([`SIDES`]): from, to (m past the edge), [`EDGE_FADE`] unless the area's
    /// `"edge_fade": { "north": [43, 50] }` says otherwise.
    pub edge_fade: [[f32; 2]; 4],
    /// The debugging switches that overrode the area's choices.
    pub switched: Vec<&'static str>,
}

impl Settings {
    /// The settings in an area's `export` and `atmosphere`, with the debugging switches set in this process.
    pub fn of(export: Option<&Json>, atmosphere: Option<&Json>) -> Settings {
        // (the project's settings may also be in the settings file; the debugging switches are in the environment only)
        choose(export, atmosphere, &|k| if k.starts_with("LANDSCAPER_") { crate::config::setting(k) } else { std::env::var(k).ok() })
    }

    /// How deep the bed is walked at swim depth when the area has a short swimmers' row: its band's deepest bed, if deeper than
    /// swim depth (crate::heightmap::swim_z). None: down to swim depth only.
    pub fn wade_to(&self) -> Option<f32> {
        self.deep_water_short_surface.map(|_| self.short_swim_depths[1]).filter(|to| *to > crate::heightmap::SWIM_DEPTH)
    }

    /// The bed depth (m) from which water takes the deep-water row, where the area has a short swimmers' row; None: it goes by the
    /// walkmesh's depth alone.
    pub fn deep_from(&self) -> Option<f32> {
        self.deep_water_short_surface.map(|_| self.short_swim_depths[1])
    }

    /// What the export's report says of them.
    pub fn report(&self) -> Json {
        let mut out = json!({
            "ground": self.ground.name(),
            "download": if self.smaller_download { "smaller" } else { "standard" },
            "edge": if self.edge { "built" } else { "none" },
            "border": if self.original_border { "original" } else { "rebuilt" },
            "tiles": if self.rebuild_all { "rebuild" } else { "keep" },
            "picture": self.picture,
            "trees": if self.tree_placeables { "placeables" } else { "baked" },
            "deep_water": self.deep_water.name(),
            "deep_water_surface": self.deep_water_surface,
            "fall_sounds": self.fall_sounds,
            "ceiling": self.ceiling,
            "ceiling_relief": self.ceiling_relief,
            "sun_shadows": self.sun_shadows,
            "switches": self.switched,
        });
        if self.edge_fade != [EDGE_FADE; 4] {
            out["edge_fade"] = SIDES.iter().zip(self.edge_fade).map(|(k, v)| (k.to_string(), json!(v))).collect();
        }
        if !self.ceiling_textures.is_empty() {
            out["ceiling_textures"] = json!(self.ceiling_textures);
        }
        if let Some(row) = self.deep_water_short_surface {
            out["deep_water_short_surface"] = row.into();
            out["short_swim_depths"] = json!(self.short_swim_depths);
        }
        out
    }
}

/// The area's choice of `key`: `export`'s, else (`old`) the one an area saved before the dialog kept in `atmosphere`.
fn word<'a>(export: Option<&'a Json>, atmosphere: Option<&'a Json>, key: &str, old: bool) -> Option<&'a str> {
    export.and_then(|e| e[key].as_str()).or_else(|| if old { atmosphere.and_then(|a| a[key].as_str()) } else { None })
}

/// [`Settings::of`] with the switches read from `env`.
fn choose(export: Option<&Json>, atmosphere: Option<&Json>, env: &dyn Fn(&str) -> Option<String>) -> Settings {
    let export = export.filter(|e| e.is_object());
    let mut switched = Vec::new();
    // A `1` or `0` switch: Some(on) when set to one of them.
    let mut flag = |name: &'static str| {
        let v = match env(name).as_deref() {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None,
        };
        if v.is_some() {
            switched.push(name);
        }
        v
    };
    let ground = match flag("LS_BLEND_GROUND") {
        Some(true) => Ground::Blended,
        Some(false) => Ground::Baked,
        None if word(export, atmosphere, "ground", true) == Some("baked") => Ground::Baked,
        None => Ground::Blended,
    };
    let smaller_download = flag("LS_RDO").unwrap_or_else(|| word(export, atmosphere, "download", true) == Some("smaller"));
    let tree_placeables = flag("LS_TREE_PLACEABLES").unwrap_or_else(|| word(export, atmosphere, "trees", false) != Some("baked"));
    let deep_water = match env("LS_WALK_DEEP_WATER").as_deref() {
        Some(v @ ("1" | "0" | "swim" | "dive")) => {
            switched.push("LS_WALK_DEEP_WATER");
            match v {
                "1" => DeepWater::Walkable,
                "0" => DeepWater::Blocked,
                "dive" => DeepWater::Dive,
                _ => DeepWater::Swim,
            }
        }
        _ => match word(export, atmosphere, "deep_water", false) {
            Some("walkable") => DeepWater::Walkable,
            Some("swim") => DeepWater::Swim,
            Some("dive") => DeepWater::Dive,
            _ => DeepWater::Blocked,
        },
    };
    let mut set = |name: &'static str| {
        let on = env(name).is_some();
        if on {
            switched.push(name);
        }
        on
    };
    let edge_word = word(export, atmosphere, "edge", false);
    let edge = !set("LS_NO_EDGE") && edge_word != Some("none");
    let original_border = !matches!(edge_word, Some("build" | "built"));
    let rebuild_all = set("LS_REBUILD_ALL") || word(export, atmosphere, "tiles", false) == Some("rebuild");
    let picture = match env("LS_BAKE").and_then(|v| v.parse::<u32>().ok()).filter(|v| v.is_power_of_two()) {
        Some(px) => {
            switched.push("LS_BAKE");
            px
        }
        None => export
            .and_then(|e| e["picture"].as_u64())
            .and_then(|px| u32::try_from(px).ok())
            .filter(|px| px.is_power_of_two() && (128..=2048).contains(px))
            .unwrap_or(PICTURE),
    };
    let deep_water_surface = export
        .and_then(|e| e["deep_water_surface"].as_u64())
        .and_then(|r| u32::try_from(r).ok())
        .filter(|r| *r <= 255)
        .or_else(|| surface_row(env("LANDSCAPER_DEEP_WATER_SURFACE").as_deref()))
        .unwrap_or(DEEP_WATER_SURFACE);
    let deep_water_short_surface = export
        .and_then(|e| e["deep_water_short_surface"].as_u64())
        .and_then(|r| u32::try_from(r).ok())
        .filter(|r| *r <= 255)
        .or_else(|| surface_row(env("LANDSCAPER_DEEP_WATER_SHORT_SURFACE").as_deref()));
    let depths_ok = |[a, b]: &[f32; 2]| a.is_finite() && b.is_finite() && *a >= 0.0 && a < b && *b <= 100.0;
    let short_swim_depths = export
        .and_then(|e| e["short_swim_depths"].as_array())
        .and_then(|d| match d.as_slice() {
            [a, b] => Some([a.as_f64()? as f32, b.as_f64()? as f32]),
            _ => None,
        })
        .filter(depths_ok)
        .or_else(|| short_depths(env("LANDSCAPER_SHORT_SWIM_DEPTHS").as_deref()).filter(depths_ok))
        .unwrap_or(SHORT_SWIM_DEPTHS);
    let fall_sounds = export.and_then(|e| e["fall_sounds"].as_bool()).unwrap_or(true);
    let ceiling = export.and_then(|e| e["ceiling"].as_bool()).unwrap_or(true);
    let ceiling_relief = export
        .and_then(|e| e["ceiling_relief"].as_f64())
        .filter(|r| r.is_finite())
        .map_or(CEILING_RELIEF, |r| (r as f32).clamp(0.0, CEILING_RELIEF_MOST));
    let mut ceiling_textures: Vec<String> = Vec::new();
    for id in export.and_then(|e| e["ceiling_textures"].as_array()).into_iter().flatten().filter_map(Json::as_str).map(str::trim) {
        if !id.is_empty() && !id.starts_with(crate::paint::IMPORT) && !ceiling_textures.iter().any(|t| t == id) {
            ceiling_textures.push(id.to_string());
        }
    }
    ceiling_textures.truncate(CEILING_TEXTURES);
    let sun_shadows = export.and_then(|e| e["sun_shadows"].as_bool()).unwrap_or(true);
    let edge_fade = SIDES.map(|side| {
        export
            .and_then(|e| match e["edge_fade"][side].as_array()?.as_slice() {
                [a, b] => Some([a.as_f64()? as f32, b.as_f64()? as f32]),
                _ => None,
            })
            .filter(|[a, b]| a.is_finite() && b.is_finite() && *a >= 0.0 && a < b && *b <= EDGE_FADE_MOST)
            .unwrap_or(EDGE_FADE)
    });
    Settings {
        ground,
        smaller_download,
        edge,
        original_border,
        rebuild_all,
        picture,
        tree_placeables,
        deep_water,
        deep_water_surface,
        deep_water_short_surface,
        short_swim_depths,
        fall_sounds,
        ceiling,
        ceiling_relief,
        ceiling_textures,
        sun_shadows,
        edge_fade,
        switched,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn an_area_without_settings_blends_its_ground() {
        let s = choose(None, None, &none);
        assert_eq!(
            s,
            Settings {
                ground: Ground::Blended,
                smaller_download: false,
                edge: true,
                original_border: true,
                rebuild_all: false,
                picture: 512,
                tree_placeables: true,
                deep_water: DeepWater::Blocked,
                deep_water_surface: 17,
                deep_water_short_surface: None,
                short_swim_depths: [0.6, 1.2],
                fall_sounds: true,
                ceiling: true,
                ceiling_relief: 2.0,
                ceiling_textures: vec![],
                sun_shadows: true,
                edge_fade: [[25.0, 50.0]; 4],
                switched: vec![]
            }
        );
        assert_eq!(
            s.report(),
            json!({
                "ground": "blended", "download": "standard", "edge": "built", "border": "original", "tiles": "keep", "picture": 512,
                "trees": "placeables", "deep_water": "blocked", "deep_water_surface": 17, "fall_sounds": true, "ceiling": true,
                "ceiling_relief": 2.0, "sun_shadows": true, "switches": []
            })
        );
    }

    #[test]
    fn each_setting_is_read_from_the_area() {
        let e = json!({ "ground": "blended", "download": "smaller", "edge": "none", "tiles": "rebuild", "picture": 1024, "trees": "placeables" });
        let s = choose(Some(&e), None, &none);
        assert_eq!((s.ground, s.smaller_download, s.edge, s.rebuild_all, s.picture), (Ground::Blended, true, false, true, 1024));
        assert!(s.tree_placeables);
        assert_eq!(s.report()["trees"], "placeables");
        assert_eq!(s.report()["edge"], "none");
        assert_eq!(s.report()["tiles"], "rebuild");
        // Only the words turn them on; a size that isn't a power of two from 128 to 2048 is the default.
        let e = json!({ "ground": true, "download": 1, "edge": false, "tiles": "all", "picture": 700, "trees": true });
        assert_eq!(choose(Some(&e), None, &none), choose(None, None, &none));
        assert!(!choose(Some(&json!({ "trees": "baked" })), None, &none).tree_placeables);
        assert_eq!(choose(Some(&json!({ "picture": 4096 })), None, &none).picture, 512);
        assert_eq!(choose(Some(&json!({ "picture": 256 })), None, &none).picture, 256);
        let s = choose(Some(&json!({ "deep_water": "walkable" })), None, &none);
        assert_eq!(s.deep_water, DeepWater::Walkable);
        assert_eq!(s.report()["deep_water"], "walkable");
        let s = choose(Some(&json!({ "deep_water": "swim" })), None, &none);
        assert_eq!((s.deep_water, s.report()["deep_water"].as_str()), (DeepWater::Swim, Some("swim")));
        let s = choose(Some(&json!({ "deep_water": "dive" })), None, &none);
        assert_eq!((s.deep_water, s.report()["deep_water"].as_str()), (DeepWater::Dive, Some("dive")));
        let switch = |k: &str| (k == "LS_WALK_DEEP_WATER").then(|| "dive".to_string());
        assert_eq!(choose(None, None, &switch).deep_water, DeepWater::Dive);
        assert_eq!(choose(Some(&json!({ "deep_water": true })), None, &none).deep_water, DeepWater::Blocked);
        // Walked deep water's surface: a whole number from 0 to 255, else deep water's own row.
        let row = |v: Json| choose(Some(&json!({ "deep_water_surface": v })), None, &none).deep_water_surface;
        assert_eq!((row(json!(24)), row(json!(0)), row(json!(255))), (24, 0, 255));
        assert_eq!((row(json!(256)), row(json!(-1)), row(json!(2.5)), row(json!("24"))), (17, 17, 17, 17));
        // A cave's ceiling: on unless turned off.
        let s = choose(Some(&json!({ "ceiling": false })), None, &none);
        assert_eq!((s.ceiling, s.report()["ceiling"].as_bool()), (false, Some(false)));
        assert!(choose(Some(&json!({ "ceiling": "no" })), None, &none).ceiling);
        // Its relief: metres from 0 to the most, else the default; its textures: up to three ids, each once.
        let relief = |v: Json| choose(Some(&json!({ "ceiling_relief": v })), None, &none).ceiling_relief;
        assert_eq!((relief(json!(0)), relief(json!(1.5)), relief(json!(9)), relief(json!(-1))), (0.0, 1.5, 4.0, 0.0));
        assert_eq!((relief(json!("1")), relief(json!(null))), (2.0, 2.0));
        let s = choose(
            Some(&json!({ "ceiling_textures": ["rockCave", " rockSlate", "rockCave", "", 3, "@import:x", "rockRed", "rock"] })),
            None,
            &none,
        );
        assert_eq!(s.ceiling_textures, ["rockCave", "rockSlate", "rockRed"]);
        assert_eq!(s.report()["ceiling_textures"], json!(["rockCave", "rockSlate", "rockRed"]));
        assert!(choose(None, None, &none).report().get("ceiling_textures").is_none());
        // Sun shadows: on unless turned off.
        let s = choose(Some(&json!({ "sun_shadows": false })), None, &none);
        assert_eq!((s.sun_shadows, s.report()["sun_shadows"].as_bool()), (false, Some(false)));
        assert!(choose(Some(&json!({ "sun_shadows": "no" })), None, &none).sun_shadows);
        // The edge's fade: each side its own, from before to and no farther than the scenery reaches, else the default.
        let s =
            choose(Some(&json!({ "edge_fade": { "north": [43, 50], "east": [30, 20], "south": [10, 60], "west": "far" } })), None, &none);
        assert_eq!(s.edge_fade, [[25.0, 50.0], [25.0, 50.0], [25.0, 50.0], [43.0, 50.0]]);
        assert_eq!(s.report()["edge_fade"]["north"], json!([43.0, 50.0]));
        assert!(choose(None, None, &none).report().get("edge_fade").is_none());
    }

    #[test]
    fn the_project_chooses_walked_deep_waters_row_where_the_area_does_not() {
        let project = |k: &str| (k == "LANDSCAPER_DEEP_WATER_SURFACE").then(|| " 24 ".to_string());
        let s = choose(None, None, &project);
        assert_eq!((s.deep_water_surface, s.switched.len()), (24, 0));
        assert_eq!(choose(Some(&json!({ "deep_water_surface": 30 })), None, &project).deep_water_surface, 30);
        assert_eq!(choose(Some(&json!({ "deep_water_surface": 17 })), None, &project).deep_water_surface, 17);
        let bad = |k: &str| (k == "LANDSCAPER_DEEP_WATER_SURFACE").then(|| "256".to_string());
        assert_eq!(choose(None, None, &bad).deep_water_surface, 17);
        let rows = [Some("0"), Some("-1"), Some("x"), None].map(surface_row);
        assert_eq!(rows, [Some(0), None, None, None]);
    }

    #[test]
    fn the_short_swimmers_row_is_off_unless_the_area_or_the_project_sets_one() {
        let s = choose(Some(&json!({ "deep_water": "swim" })), None, &none);
        assert_eq!((s.deep_water_short_surface, s.short_swim_depths), (None, SHORT_SWIM_DEPTHS));
        assert!(s.report().get("deep_water_short_surface").is_none() && s.report().get("short_swim_depths").is_none());
        let s = choose(Some(&json!({ "deep_water_short_surface": 25 })), None, &none);
        assert_eq!((s.deep_water_short_surface, s.report()["deep_water_short_surface"].as_u64()), (Some(25), Some(25)));
        assert_eq!(s.report()["short_swim_depths"], json!([0.6f32, 1.2f32]));
        let short = |v: Json| choose(Some(&json!({ "deep_water_short_surface": v })), None, &none).deep_water_short_surface;
        assert_eq!((short(json!(256)), short(json!(-1)), short(json!("25")), short(json!(0))), (None, None, None, Some(0)));
        let project = |k: &str| (k == "LANDSCAPER_DEEP_WATER_SHORT_SURFACE").then(|| "25".to_string());
        assert_eq!(choose(None, None, &project).deep_water_short_surface, Some(25));
        assert_eq!(choose(Some(&json!({ "deep_water_short_surface": 30 })), None, &project).deep_water_short_surface, Some(30));
        // Its depths: two, the first shallower, else the defaults.
        let depths = |v: Json| choose(Some(&json!({ "short_swim_depths": v })), None, &none).short_swim_depths;
        assert_eq!(depths(json!([0.5, 1.5])), [0.5, 1.5]);
        for bad in [json!([1.2, 0.6]), json!([0.6]), json!([-0.1, 1.0]), json!([0.6, 1.2, 2.0]), json!("0.6,1.2"), json!([0.6, 0.6])] {
            assert_eq!(depths(bad.clone()), SHORT_SWIM_DEPTHS, "{bad}");
        }
        // The project's depths where the area says none; the area's win.
        let project = |k: &str| (k == "LANDSCAPER_SHORT_SWIM_DEPTHS").then(|| "0.6, 1.35".to_string());
        assert_eq!(choose(None, None, &project).short_swim_depths, [0.6, 1.35]);
        assert_eq!(choose(Some(&json!({ "short_swim_depths": [0.5, 1.0] })), None, &project).short_swim_depths, [0.5, 1.0]);
        for bad in ["1.35,0.6", "0.6", "x,1", "0.6,1.35,2"] {
            let project = |k: &str| (k == "LANDSCAPER_SHORT_SWIM_DEPTHS").then(|| bad.to_string());
            assert_eq!(choose(None, None, &project).short_swim_depths, SHORT_SWIM_DEPTHS, "{bad}");
        }
    }

    #[test]
    fn an_import_keeps_its_original_border_unless_the_edge_scenery_is_rebuilt() {
        assert!(choose(None, None, &none).original_border);
        assert!(choose(Some(&json!({ "edge": "original" })), None, &none).original_border);
        let s = choose(Some(&json!({ "edge": "build" })), None, &none);
        assert!(s.edge && !s.original_border);
        assert_eq!(s.report()["border"], "rebuilt");
        assert!(!choose(Some(&json!({ "edge": "none" })), None, &none).edge);
    }

    #[test]
    fn an_area_saved_before_the_dialog_keeps_its_ground_and_download() {
        let a = json!({ "ground": "blended", "download": "smaller", "edge": "none", "tiles": "rebuild" });
        let s = choose(None, Some(&a), &none);
        assert_eq!((s.ground, s.smaller_download), (Ground::Blended, true));
        // (the new settings were never in atmosphere)
        assert!(s.edge && !s.rebuild_all);
        // The dialog's choice wins over the old one.
        let e = json!({ "ground": "baked", "download": "standard" });
        let s = choose(Some(&e), Some(&a), &none);
        assert_eq!((s.ground, s.smaller_download), (Ground::Baked, false));
    }

    #[test]
    fn the_debugging_switches_override_the_area() {
        let e = json!({ "ground": "baked", "download": "smaller", "edge": "built", "tiles": "keep", "picture": 1024 });
        let env = |k: &str| match k {
            "LS_BLEND_GROUND" => Some("1".to_string()),
            "LS_RDO" => Some("0".to_string()),
            "LS_NO_EDGE" | "LS_REBUILD_ALL" => Some(String::new()),
            "LS_BAKE" => Some("256".to_string()),
            "LS_TREE_PLACEABLES" | "LS_WALK_DEEP_WATER" => Some("1".to_string()),
            _ => None,
        };
        let s = choose(Some(&e), None, &env);
        assert_eq!((s.ground, s.smaller_download, s.edge, s.rebuild_all, s.picture), (Ground::Blended, false, false, true, 256));
        assert!(s.tree_placeables && s.deep_water == DeepWater::Walkable);
        assert_eq!(
            s.switched,
            ["LS_BLEND_GROUND", "LS_RDO", "LS_TREE_PLACEABLES", "LS_WALK_DEEP_WATER", "LS_NO_EDGE", "LS_REBUILD_ALL", "LS_BAKE"]
        );
        // A switch set to something it doesn't take leaves the area's choice.
        let odd = |k: &str| (k == "LS_BLEND_GROUND" || k == "LS_BAKE").then(|| "yes".to_string());
        let s = choose(Some(&e), None, &odd);
        assert_eq!((s.ground, s.picture), (Ground::Baked, 1024));
        assert!(s.switched.is_empty());
    }
}
