// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! An area's own settings: what the toolset's Area Properties holds. Name, tag, the four area scripts,
//! PvP and rest, weather, music and ambient sound, load screen, spot and listen modifiers, sky box,
//! comments and local variables. (Light and fog are `atmosphere`; the kind of area is `kind`.)
//!
//! ```json
//! { "name": "Elm Wood", "tag": "elmwood",
//!   "scripts": { "OnEnter": "lay_area_onenter", "OnExit": "...", "OnHeartbeat": "", "OnUserDefined": "..." },
//!   "pvp": 3, "noRest": false,
//!   "weather": { "rain": 0, "snow": 0, "lightning": 0, "wind": 0 },
//!   "music": { "day": 37, "night": 10, "battle": 70, "delay": 90000 },
//!   "ambient": { "day": 62, "night": 62, "dayVol": 127, "nightVol": 127, "env": 0 },
//!   "loadScreen": 0, "spot": 0, "listen": 0, "skyBox": 0, "comments": "",
//!   "vars": [{ "name": "x", "type": "int", "value": 1 }] }
//! ```
//! Whatever is missing keeps what the area has (a new area's own defaults, an imported one's original).
//! The ARE gets the area's fields, the GIT's `AreaProperties` the music and ambient sound, and the GIT's `VarTable` the variables.

use anyhow::{Context, Result};
use mg_core::{Gender, Language, LocString};
use mg_gff::{Struct, Value};
use serde_json::Value as Json;

/// The template a new area starts with.
pub fn template() -> Json {
    crate::config::area_template()
}

/// `text` as an English localized string, as the toolset writes a name typed into it.
pub fn loc(text: &str) -> Value {
    Value::LocString(LocString::from_text(Language::ENGLISH, Gender::Male, text.as_bytes().to_vec()))
}

fn int(j: &Json, path: &[&str]) -> Option<i64> {
    let mut v = j;
    for p in path {
        v = v.get(*p)?;
    }
    v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64))
}

fn text<'a>(j: &'a Json, path: &[&str]) -> Option<&'a str> {
    let mut v = j;
    for p in path {
        v = v.get(*p)?;
    }
    v.as_str()
}

/// The choices behind the numbers: the game's music, ambient sound, reverb, load screen and sky box tables
/// (rows with a name), as `{ music: [{ row, name }], ... }`.
pub fn lists(game: &mg_rules::GameData) -> Json {
    let one = |table: &str, name_cols: &[&str], strref_col: Option<&str>| -> Vec<Json> {
        let Ok(t) = game.table(table) else { return Vec::new() };
        (0..t.len())
            .filter_map(|row| {
                let from_ref = strref_col
                    .and_then(|c| t.get(row, c))
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .and_then(|v| game.string(mg_core::StrRef(v)))
                    .filter(|s| !s.trim().is_empty());
                let name = from_ref.or_else(|| {
                    name_cols
                        .iter()
                        .filter_map(|c| t.get(row, c))
                        .map(str::trim)
                        .find(|v| !v.is_empty() && *v != "****")
                        .map(str::to_string)
                })?;
                Some(serde_json::json!({ "row": row, "name": name }))
            })
            .collect()
    };
    serde_json::json!({
        "music": one("ambientmusic", &["Resource"], Some("Description")),
        "ambient": one("ambientsound", &["Resource"], Some("Description")),
        "env": one("soundeax", &["Label"], Some("Description")),
        "loadScreen": one("loadscreens", &["Label", "ScriptingName"], Some("StrRef")),
        "skyBox": one("skyboxes", &["LABEL"], None),
        "traps": one("traps", &["Label"], Some("Name")),
    })
}

/// Row `row` of the area's music (`list` "music") or ambient sound ("ambient") table as a browser plays it, and its content type.
pub fn sound(game: &mg_rules::GameData, list: &str, row: usize) -> Result<(Vec<u8>, &'static str)> {
    use mg_core::ResType;
    let (table, types) = match list {
        "music" => ("ambientmusic", [ResType::BMU, ResType::WAV]),
        "ambient" => ("ambientsound", [ResType::WAV, ResType::BMU]),
        _ => anyhow::bail!("music or ambient, please"),
    };
    let t = game.table(table)?;
    let name = t
        .get(row, "Resource")
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "****")
        .with_context(|| format!("{table}.2da row {row} names no sound"))?;
    let data =
        types.iter().find_map(|&ty| game.resman.get_named(name, ty).ok()).with_context(|| format!("the game has no sound {name}"))?;
    playable(&data).with_context(|| format!("sound {name}"))
}

/// The sounds a sound blueprint plays (its Sounds list), in order.
pub fn blueprint_sounds(bp: &Struct) -> Vec<String> {
    bp.list("Sounds")
        .map_or_default(|l| l.iter().filter_map(|s| s.resref("Sound").map(|r| r.to_string())).filter(|r| !r.is_empty()).collect())
}

/// Sound `n` of sound blueprint `resref` as browsers play it, for Play beside a placed sound in Things.
pub fn blueprint_sound(game: &mg_rules::GameData, resref: &str, n: usize) -> Result<(Vec<u8>, &'static str)> {
    use mg_core::ResType;
    let bp = crate::things::blueprint(game, ResType::UTS, resref)?.with_context(|| format!("no sound blueprint {resref}"))?;
    let sounds = blueprint_sounds(&bp);
    let name = sounds.get(n).with_context(|| format!("sound blueprint {resref} has {} sounds, not {}", sounds.len(), n + 1))?;
    let data = [ResType::WAV, ResType::BMU]
        .iter()
        .find_map(|&ty| game.resman.get_named(name, ty).ok())
        .with_context(|| format!("the game has no sound {name}"))?;
    playable(&data).with_context(|| format!("sound {name}"))
}

/// A game sound as browsers play it: an MP3 without the game's BMU header, or a PCM WAVE. Most of the game's WAVEs are IMA ADPCM,
/// which no browser decodes, so those are decoded here; a WAVE holding MP3 is given as its MP3.
pub fn playable(data: &[u8]) -> Result<(Vec<u8>, &'static str)> {
    // (a BMU header over a WAVE, which haks can carry: the WAVE)
    if let Some(rest) = data.strip_prefix(mg_audio::BMU_HEADER).filter(|r| r.starts_with(b"RIFF")) {
        return playable(rest);
    }
    match mg_audio::container(data) {
        Some((mg_audio::Container::Mp3, start)) => Ok((data[start..].to_vec(), "audio/mpeg")),
        Some((mg_audio::Container::Wave, _)) => match wave_format(data) {
            Some(1) => Ok((data.to_vec(), "audio/wav")),
            Some(0x55) => Ok((wave_chunk(data, b"data").context("a WAVE of MP3 with no data")?.to_vec(), "audio/mpeg")),
            _ => Ok((pcm_wave(&mg_audio::decode(data)?), "audio/wav")),
        },
        None => anyhow::bail!("not a sound the game plays"),
    }
}

/// A RIFF WAVE's chunk `id` (its bytes, cut to the file's end).
fn wave_chunk<'a>(data: &'a [u8], id: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 12;
    while at + 8 <= data.len() {
        let size = u32::from_le_bytes(data[at + 4..at + 8].try_into().ok()?) as usize;
        if &data[at..at + 4] == id {
            return Some(&data[at + 8..data.len().min(at + 8 + size)]);
        }
        at = at.checked_add(8 + size + size % 2)?;
    }
    None
}

/// A RIFF WAVE's format tag (1: PCM, 0x55: MP3).
fn wave_format(data: &[u8]) -> Option<u16> {
    wave_chunk(data, b"fmt ").and_then(|f| f.get(..2)).map(|f| u16::from_le_bytes([f[0], f[1]]))
}

/// `pcm` as a 16-bit PCM WAVE.
fn pcm_wave(pcm: &mg_audio::Pcm) -> Vec<u8> {
    let channels = pcm.channels.max(1);
    let bytes = (pcm.samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(pcm.rate.to_le_bytes());
    out.extend((pcm.rate * u32::from(channels) * 2).to_le_bytes());
    out.extend((channels * 2).to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for s in &pcm.samples {
        out.extend(((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

/// Local variables (`[{name, type: int|float|string, value}]`) as a GFF `VarTable`.
pub fn var_table(vars: &[Json]) -> Option<Value> {
    let list: Vec<Struct> = vars
        .iter()
        .filter_map(|v| {
            let name = v["name"].as_str().filter(|n| !n.is_empty() && n.len() <= 32)?;
            let mut s = Struct::new(0);
            s.set("Name", Value::String(name.as_bytes().to_vec()));
            match v["type"].as_str().unwrap_or("int") {
                "float" => {
                    s.set("Type", Value::Dword(2));
                    s.set("Value", Value::Float(v["value"].as_f64()? as f32));
                }
                "string" => {
                    s.set("Type", Value::Dword(3));
                    s.set("Value", Value::String(v["value"].as_str().unwrap_or("").as_bytes().to_vec()));
                }
                _ => {
                    s.set("Type", Value::Dword(1));
                    s.set("Value", Value::Int(v["value"].as_i64()? as i32));
                }
            }
            Some(s)
        })
        .collect();
    (!list.is_empty()).then_some(Value::List(list))
}

/// The area variable (float) holding the water's surface height, for a swim script to tell how deep a creature stands:
/// written where the area has a short swimmers' row and one water level ([`crate::heightmap::Heightmap::water_z`]).
pub const WATER_Z_VAR: &str = "ls_water_z";

// An area's local variables live in its GIT's top-level `VarTable`, as the toolset saves them: the server loads them from there
// (`CNWSArea::LoadGIT` calls `CNWSScriptVarTable::LoadVarTable` on the GIT's root) and never reads one from the ARE.

/// Moves the variables an older export left in the ARE's `VarTable` into the GIT's (one the GIT already has by that name wins).
pub fn area_vars_to_git(are: &mut Struct, git: &mut Struct) {
    let Some(Value::List(old)) = are.remove("VarTable") else { return };
    let mut list = git.list("VarTable").map_or_default(<[_]>::to_vec);
    for v in old {
        if !list.iter().any(|e| e.string("Name") == v.string("Name")) {
            list.push(v);
        }
    }
    set_vars(git, list);
}

/// Sets the GIT's `VarTable` to `list`, or takes it out when empty.
fn set_vars(git: &mut Struct, list: Vec<Struct>) {
    if list.is_empty() {
        git.remove("VarTable");
    } else {
        git.set("VarTable", Value::List(list));
    }
}

/// The area variables a diving script reads, written where deep water is dived in ([`crate::heightmap::Heightmap::script_vars`]):
/// that it is an area to dive in, its surface's height, and its bed as a grid, a string a row from the south.
const DIVE_VARS: [&str; 5] = ["dive_area", "dive_surface", "dive_cols", "dive_rows", "dive_cell"];
const DIVE_BED: &str = "dive_bed_";
/// Says those are the Landscaper's: without it they are the builder's own, and stay.
const DIVE_MARK: &str = "ls_dive";

/// Whether variable `v` is one the export wrote for a script; `dives`: its area's diving variables are the Landscaper's.
fn for_scripts(v: &Struct, dives: bool) -> bool {
    let name = String::from_utf8_lossy(v.string("Name").unwrap_or_default());
    name == WATER_Z_VAR || name == DIVE_MARK || dives && (DIVE_VARS.contains(&&*name) || name.starts_with(DIVE_BED))
}

fn marked(list: &[Struct]) -> bool {
    list.iter().any(|v| v.string("Name") == Some(DIVE_MARK.as_bytes()))
}

/// The variables of an area to dive in: its water's surface `z`, and its bed in cells of `cell` metres, `cols` a row (NaN: land).
pub fn dive_vars(z: f32, cell: f32, cols: usize, bed: &[f32]) -> Vec<Json> {
    let var = |name: &str, ty: &str, value: Json| serde_json::json!({ "name": name, "type": ty, "value": value });
    let mut out = vec![
        var(DIVE_MARK, "int", 1.into()),
        var("dive_area", "int", 1.into()),
        var("dive_surface", "float", z.into()),
        var("dive_cols", "int", cols.into()),
        var("dive_rows", "int", (bed.len() / cols).into()),
        var("dive_cell", "float", cell.into()),
    ];
    for (j, row) in bed.chunks(cols).enumerate() {
        // (four characters a cell: tenths of a metre, 99 m for land)
        let cell = |b: &f32| format!("{:4}", if b.is_nan() { 990 } else { (b * 10.0).round().clamp(-999.0, 990.0) as i32 });
        out.push(var(&format!("{DIVE_BED}{j}"), "string", row.iter().map(cell).collect::<String>().into()));
    }
    out
}

/// Sets the variables the export writes for a module's scripts (in the area's GIT) to `vars`, in place of an earlier export's.
pub fn set_script_vars(git: &mut Struct, vars: &[Struct]) {
    let mut list = git.list("VarTable").map_or_default(<[_]>::to_vec);
    let dives = marked(&list);
    list.retain(|v| !for_scripts(v, dives) && !vars.iter().any(|n| n.string("Name") == v.string("Name")));
    list.extend_from_slice(vars);
    set_vars(git, list);
}

/// The variables an export wrote for a module's scripts (in the area's GIT, or its ARE as an older one left them).
pub fn script_vars(are: &Struct, git: &Struct) -> Vec<Struct> {
    let of = |s: &Struct| {
        let list = s.list("VarTable").unwrap_or(&[]);
        let dives = marked(list);
        list.iter().filter(|v| for_scripts(v, dives)).cloned().collect::<Vec<_>>()
    };
    let own = of(git);
    if own.is_empty() { of(are) } else { own }
}

/// Adds the names of `old`'s variables to `s`'s `gitVars`, so one taken out since `old` was exported goes from the area too.
pub fn remember_vars(s: &mut Json, old: &Json) {
    let mut names: Vec<Json> = s["gitVars"].as_array().cloned().unwrap_or_default();
    for v in old["vars"].as_array().into_iter().flatten() {
        if v["name"].is_string() && !names.contains(&v["name"]) {
            names.push(v["name"].clone());
        }
    }
    if let Some(o) = s.as_object_mut() {
        o.insert("gitVars".into(), Json::Array(names));
    }
}

/// Writes `s` into the area's ARE and GIT root.
pub fn apply(are: &mut Struct, git: &mut Struct, s: &Json) -> Result<()> {
    if let Some(n) = text(s, &["name"]).map(str::trim).filter(|n| !n.is_empty()) {
        are.set("Name", loc(n));
    }
    if let Some(t) = text(s, &["tag"]).map(str::trim).filter(|t| !t.is_empty()) {
        anyhow::ensure!(t.len() <= 32 && !t.contains(char::is_whitespace), "the area's tag is up to 32 characters, no spaces");
        are.set("Tag", Value::String(t.as_bytes().to_vec()));
    }
    for (key, label) in [("OnEnter", "OnEnter"), ("OnExit", "OnExit"), ("OnHeartbeat", "OnHeartbeat"), ("OnUserDefined", "OnUserDefined")] {
        if let Some(r) = text(s, &["scripts", key]) {
            // (Empty: no script. The game's resrefs are lower case; an imported area's `Lay_Enter` is the same script.)
            let r = r.to_ascii_lowercase();
            anyhow::ensure!(
                r.is_empty() || crate::newbp::resref_ok(&r),
                "{key}: '{r}' isn't a script name (up to 16 letters, digits or _)"
            );
            are.set(label, Value::resref(mg_core::ResRef::from_str(&r).with_context(|| format!("{key} {r}"))?));
        }
    }
    let clamp = |v: i64, lo: i64, hi: i64| v.clamp(lo, hi);
    if let Some(v) = int(s, &["pvp"]) {
        are.set("PlayerVsPlayer", Value::Byte(clamp(v, 0, 3) as u8));
    }
    if let Some(v) = s.get("noRest").and_then(Json::as_bool) {
        are.set("NoRest", Value::Byte(u8::from(v)));
    }
    for (key, label, hi) in
        [("rain", "ChanceRain", 100), ("snow", "ChanceSnow", 100), ("lightning", "ChanceLightning", 100), ("wind", "WindPower", 2)]
    {
        if let Some(v) = int(s, &["weather", key]) {
            are.set(label, Value::Int(clamp(v, 0, hi) as i32));
        }
    }
    if let Some(v) = int(s, &["loadScreen"]) {
        are.set("LoadScreenID", Value::Word(clamp(v, 0, 65535) as u16));
    }
    for (key, label) in [("spot", "ModSpotCheck"), ("listen", "ModListenCheck")] {
        if let Some(v) = int(s, &[key]) {
            are.set(label, Value::Int(clamp(v, -127, 127) as i32));
        }
    }
    if let Some(v) = int(s, &["skyBox"]) {
        are.set("SkyBox", Value::Byte(clamp(v, 0, 255) as u8));
    }
    if let Some(c) = text(s, &["comments"]) {
        are.set("Comments", Value::String(c.as_bytes().to_vec()));
    }
    area_vars_to_git(are, git);
    if let Some(vars) = s.get("vars").and_then(Json::as_array) {
        let ours = match var_table(vars) {
            Some(Value::List(l)) => l,
            _ => Vec::new(),
        };
        // The GIT's others stay (an import's original's, the toolset's), but for those the editor showed (`gitVars`, as `read`
        // gave them) and no longer lists: the builder took those out.
        let shown: Vec<&str> = s["gitVars"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
        let mut list = git.list("VarTable").map_or_default(<[_]>::to_vec);
        list.retain(|e| {
            let name = e.string("Name").unwrap_or_default();
            !ours.iter().any(|o| o.string("Name") == Some(name)) && !shown.iter().any(|n| n.as_bytes() == name)
        });
        list.extend(ours);
        set_vars(git, list);
    }
    // Music and ambient sound live in the GIT's AreaProperties.
    let mut props = git.child("AreaProperties").cloned().unwrap_or_else(|| Struct::new(100));
    for (path, label, hi) in [
        (["music", "day"], "MusicDay", 1000),
        (["music", "night"], "MusicNight", 1000),
        (["music", "battle"], "MusicBattle", 1000),
        (["music", "delay"], "MusicDelay", 1_000_000),
        (["ambient", "day"], "AmbientSndDay", 1000),
        (["ambient", "night"], "AmbientSndNight", 1000),
        (["ambient", "dayVol"], "AmbientSndDayVol", 127),
        (["ambient", "nightVol"], "AmbientSndNitVol", 127),
        (["ambient", "env"], "EnvAudio", 1000),
    ] {
        if let Some(v) = int(s, &path) {
            props.set(label, Value::Int(clamp(v, 0, hi) as i32));
        }
    }
    git.set("AreaProperties", Value::Struct(props));
    Ok(())
}

/// An area's settings as `apply` takes them (for an imported area, so the editor shows what it has).
/// `name_text` is the area's name read as text (a talk table name is not rewritten unless changed).
pub fn read(are: &Struct, git: &Struct, name_text: Option<String>) -> Json {
    let i = |l: &str| are.integer(l).unwrap_or(0);
    let s = |l: &str| are.string(l).map_or_default(|b| String::from_utf8_lossy(b).into_owned());
    let r = |l: &str| are.resref(l).map_or_default(|r| r.to_string());
    let p = |l: &str| git.child("AreaProperties").and_then(|p| p.integer(l)).unwrap_or(0);
    // (The GIT's, then any an older export left in the ARE; those the export writes for scripts aren't the builder's.)
    let table: Vec<&Struct> = {
        let mut t: Vec<&Struct> = git.list("VarTable").unwrap_or(&[]).iter().collect();
        for v in are.list("VarTable").unwrap_or(&[]) {
            if !t.iter().any(|e| e.string("Name") == v.string("Name")) {
                t.push(v);
            }
        }
        let dives = t.iter().any(|v| v.string("Name") == Some(DIVE_MARK.as_bytes()));
        t.retain(|v| !for_scripts(v, dives));
        t
    };
    let vars: Vec<Json> = table
        .iter()
        .filter_map(|v| {
            let name = String::from_utf8_lossy(v.string("Name")?).into_owned();
            let (ty, value) = match v.integer("Type")? {
                1 => ("int", serde_json::json!(v.integer("Value")?)),
                2 => ("float", serde_json::json!(v.float("Value")?)),
                3 => ("string", serde_json::json!(String::from_utf8_lossy(v.string("Value")?))),
                _ => return None,
            };
            Some(serde_json::json!({ "name": name, "type": ty, "value": value }))
        })
        .collect();
    // Variables of kinds the editor can't hold (objects, locations) stay as they are: say nothing about them.
    let all_vars = table.iter().all(|v| matches!(v.integer("Type"), Some(1..=3)));
    let mut out = serde_json::json!({
        "tag": s("Tag"),
        "nameText": name_text,
        "scripts": { "OnEnter": r("OnEnter"), "OnExit": r("OnExit"), "OnHeartbeat": r("OnHeartbeat"), "OnUserDefined": r("OnUserDefined") },
        "pvp": i("PlayerVsPlayer"), "noRest": i("NoRest") != 0,
        "weather": { "rain": i("ChanceRain"), "snow": i("ChanceSnow"), "lightning": i("ChanceLightning"), "wind": i("WindPower") },
        "music": { "day": p("MusicDay"), "night": p("MusicNight"), "battle": p("MusicBattle"), "delay": p("MusicDelay") },
        "ambient": {
            "day": p("AmbientSndDay"), "night": p("AmbientSndNight"), "dayVol": p("AmbientSndDayVol"), "nightVol": p("AmbientSndNitVol"),
            "env": p("EnvAudio"),
        },
        "loadScreen": i("LoadScreenID"), "spot": i("ModSpotCheck"), "listen": i("ModListenCheck"), "skyBox": i("SkyBox"),
        "comments": s("Comments"),
    });
    if all_vars {
        // (what the editor showed, so `apply` takes out the ones it no longer lists)
        out["gitVars"] = vars.iter().map(|v| v["name"].clone()).collect();
        out["vars"] = Json::Array(vars);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_blueprint_lists_its_sounds_in_order_and_skips_blanks() {
        use mg_core::ResRef;
        let sound = |r: &str| {
            let mut s = Struct::new(0);
            s.set("Sound", Value::resref(ResRef::from_str(r).unwrap()));
            s
        };
        let mut bp = Struct::new(0);
        bp.set("Sounds", Value::List(vec![sound("as_an_crow1"), sound(""), sound("as_an_crow2")]));
        assert_eq!(blueprint_sounds(&bp), ["as_an_crow1", "as_an_crow2"]);
        assert!(blueprint_sounds(&Struct::new(0)).is_empty());
    }

    #[test]
    fn game_sounds_are_given_as_browsers_play_them() {
        // Music: the MP3 behind the BMU header.
        let (mp3, kind) = playable(b"BMU V1.0ID3\x03rest").unwrap();
        assert_eq!((&mp3[..], kind), (&b"ID3\x03rest"[..], "audio/mpeg"));
        // An IMA ADPCM WAVE (one silent mono block of 65 samples) becomes 16-bit PCM; a PCM one is given as it is.
        let mut adpcm = b"RIFF".to_vec();
        adpcm.extend(88u32.to_le_bytes());
        adpcm.extend(b"WAVEfmt ");
        for v in [20u32.to_le_bytes().to_vec(), 0x11u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec()] {
            adpcm.extend(v);
        }
        adpcm.extend(22050u32.to_le_bytes());
        adpcm.extend(11025u32.to_le_bytes());
        for v in [36u16, 4, 2, 65] {
            adpcm.extend(v.to_le_bytes());
        }
        adpcm.extend(b"fact");
        adpcm.extend(4u32.to_le_bytes());
        adpcm.extend(65u32.to_le_bytes());
        adpcm.extend(b"data");
        adpcm.extend(36u32.to_le_bytes());
        adpcm.extend([0u8; 36]);
        assert_eq!(wave_format(&adpcm), Some(0x11));
        let (pcm, kind) = playable(&adpcm).unwrap();
        assert_eq!((kind, wave_format(&pcm), pcm.len()), ("audio/wav", Some(1), 44 + 65 * 2));
        assert_eq!(u32::from_le_bytes(pcm[24..28].try_into().unwrap()), 22050);
        assert_eq!(playable(&pcm).unwrap().0, pcm);
        assert!(playable(b"nothing").is_err());
    }

    /// A RIFF WAVE of format `tag` with `fmt` after the tag and `data`.
    fn riff(tag: u16, fmt: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = b"RIFF".to_vec();
        out.extend((4 + 8 + 2 + fmt.len() as u32 + 8 + data.len() as u32).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend((2 + fmt.len() as u32).to_le_bytes());
        out.extend(tag.to_le_bytes());
        out.extend(fmt);
        out.extend(b"data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    /// The fmt fields after the tag: channels, rate, bytes a second, block align, bits.
    fn fmt(channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let align = channels * bits / 8;
        [
            &channels.to_le_bytes()[..],
            &rate.to_le_bytes(),
            &(rate * u32::from(align)).to_le_bytes(),
            &align.to_le_bytes(),
            &bits.to_le_bytes(),
        ]
        .concat()
    }

    #[test]
    fn sounds_in_haks_other_shapes_are_given_as_browsers_play_them() {
        // A WAVE of MP3 (format 0x55): its MP3 (here one silent MPEG-1 layer III frame, 128 kb/s at 44.1 kHz).
        let mut frame = vec![0u8; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        let (mp3, kind) = playable(&riff(0x55, &fmt(2, 44100, 0), &frame)).unwrap();
        assert_eq!((kind, mp3), ("audio/mpeg", frame.clone()));
        // A BMU header over a PCM WAVE: the WAVE, as WAVE.
        let pcm = riff(1, &fmt(1, 11025, 16), &[0, 0, 0x10, 0, 0, 0xf0]);
        let (back, kind) = playable(&[&mg_audio::BMU_HEADER[..], &pcm].concat()).unwrap();
        assert_eq!((kind, back), ("audio/wav", pcm.clone()));
        // Float samples (format 3), mono at 48 kHz: 16-bit PCM at the same rate.
        let float = riff(3, &fmt(1, 48000, 32), &[0.5f32, -0.5].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>());
        let (out, kind) = playable(&float).unwrap();
        assert_eq!((kind, wave_format(&out), out.len()), ("audio/wav", Some(1), 44 + 4));
        assert_eq!(u32::from_le_bytes(out[24..28].try_into().unwrap()), 48000);
        assert_eq!(i16::from_le_bytes([out[44], out[45]]), 16384);
        // A data chunk that claims more than the file has is cut to the file.
        let mut short = riff(0x55, &fmt(1, 22050, 0), &frame[..100]);
        short.truncate(short.len() - 40);
        assert_eq!(playable(&short).unwrap().0.len(), 60);
    }

    #[test]
    fn settings_go_into_the_area_and_come_back() {
        let (mut are, mut git) = (Struct::new(0), Struct::new(0));
        let s = serde_json::json!({
            "name": "Elm Wood", "tag": "elmwood",
            "scripts": { "OnEnter": "area_enter", "OnExit": "area_exit", "OnHeartbeat": "", "OnUserDefined": "area_user" },
            "pvp": 3, "noRest": true, "weather": { "rain": 40, "snow": 0, "lightning": 5, "wind": 2 },
            "music": { "day": 37, "night": 10, "battle": 70, "delay": 90000 },
            "ambient": { "day": 62, "night": 63, "dayVol": 127, "nightVol": 90, "env": 8 },
            "loadScreen": 63, "spot": -4, "listen": 5, "skyBox": 11, "comments": "hi",
            "vars": [{ "name": "ZONE", "type": "int", "value": 1 }, { "name": "S", "type": "string", "value": "a" }],
        });
        apply(&mut are, &mut git, &s).unwrap();
        assert_eq!(are.string("Tag"), Some(&b"elmwood"[..]));
        assert_eq!(
            (are.integer("PlayerVsPlayer"), are.integer("NoRest"), are.integer("ChanceRain"), are.integer("WindPower")),
            (Some(3), Some(1), Some(40), Some(2))
        );
        assert_eq!((are.integer("ModSpotCheck"), are.integer("LoadScreenID"), are.integer("SkyBox")), (Some(-4), Some(63), Some(11)));
        let back = read(&are, &git, None);
        for k in
            ["tag", "scripts", "pvp", "noRest", "weather", "music", "ambient", "loadScreen", "spot", "listen", "skyBox", "comments", "vars"]
        {
            assert_eq!(back[k], s[k], "{k}");
        }
    }

    fn names(vars: &[Struct]) -> Vec<String> {
        vars.iter().map(|v| String::from_utf8_lossy(v.string("Name").unwrap()).into_owned()).collect()
    }

    fn var_names(s: &Struct) -> Vec<String> {
        names(s.list("VarTable").unwrap_or(&[]))
    }

    fn structs(vars: &[Json]) -> Vec<Struct> {
        let Some(Value::List(list)) = var_table(vars) else { panic!("no variables") };
        list
    }

    fn water(z: f32) -> Struct {
        structs(&[serde_json::json!({ "name": WATER_Z_VAR, "type": "float", "value": z })]).remove(0)
    }

    #[test]
    fn diving_variables_go_when_diving_does_but_a_builders_own_stay() {
        let mut git = Struct::new(0);
        crate::things::add_var(&mut git, "dive_area", &serde_json::json!({ "type": "int", "value": 1 }));
        crate::things::add_var(&mut git, "dive_max", &serde_json::json!({ "type": "int", "value": 6 }));
        set_script_vars(&mut git, &[]);
        assert_eq!(var_names(&git), ["dive_area", "dive_max"], "set by hand: not the Landscaper's to take out");
        let dive = structs(&dive_vars(4.5, 1.0, 2, &[f32::NAN, -12.34, 1.0, 2.0]));
        set_script_vars(&mut git, &dive);
        set_script_vars(&mut git, &dive);
        let all = ["ls_dive", "dive_area", "dive_surface", "dive_cols", "dive_rows", "dive_cell", "dive_bed_0", "dive_bed_1"];
        assert_eq!(var_names(&git), [&["dive_max"], &all[..]].concat(), "once each, in place of the one set by hand");
        assert_eq!(git.list("VarTable").unwrap()[7].string("Value"), Some(b" 990-123".as_slice()));
        assert_eq!(read(&Struct::new(0), &git, None)["gitVars"], serde_json::json!(["dive_max"]), "the builder's list shows their own");
        set_script_vars(&mut git, &[]);
        assert_eq!(var_names(&git), ["dive_max"]);
    }

    #[test]
    fn the_areas_variables_go_into_its_git_where_the_game_reads_them() {
        let (mut are, mut git) = (Struct::new(0), Struct::new(0));
        // An older export's, in the ARE; the import's original's, in the GIT.
        crate::things::add_var(&mut are, "old", &serde_json::json!({ "type": "int", "value": 1 }));
        crate::things::add_var(&mut are, "both", &serde_json::json!({ "type": "int", "value": 1 }));
        crate::things::add_var(&mut are, WATER_Z_VAR, &serde_json::json!({ "type": "float", "value": 1.0 }));
        crate::things::add_var(&mut git, "zone", &serde_json::json!({ "type": "int", "value": 3 }));
        crate::things::add_var(&mut git, "both", &serde_json::json!({ "type": "int", "value": 2 }));
        assert_eq!(names(&script_vars(&are, &git)), [WATER_Z_VAR], "an older export's");
        let s = serde_json::json!({ "vars": [{ "name": "auto_explore", "type": "int", "value": 1 }] });
        apply(&mut are, &mut git, &s).unwrap();
        set_script_vars(&mut git, &[water(2.5)]);
        assert!(are.list("VarTable").is_none(), "nothing left in the ARE");
        assert_eq!(var_names(&git), ["zone", "both", "old", "auto_explore", WATER_Z_VAR], "merged, each once");
        assert_eq!(git.list("VarTable").unwrap()[1].integer("Value"), Some(2), "the GIT's wins");
        assert_eq!(script_vars(&are, &git)[0].float("Value"), Some(2.5));
        set_script_vars(&mut git, &[]);
        assert!(script_vars(&are, &git).is_empty());
        // The editor shows them all (not the water height) and gets back what it took out.
        let back = read(&are, &git, None);
        assert_eq!(back["gitVars"], serde_json::json!(["zone", "both", "old", "auto_explore"]));
        let mut s = back.clone();
        s["vars"].as_array_mut().unwrap().retain(|v| v["name"] != "zone");
        apply(&mut are, &mut git, &s).unwrap();
        assert_eq!(var_names(&git), ["both", "old", "auto_explore"]);
        // One the last export wrote and the builder has since taken out goes too.
        let mut s = serde_json::json!({ "vars": [{ "name": "old", "type": "int", "value": 1 }] });
        remember_vars(&mut s, &serde_json::json!({ "vars": [{ "name": "both" }, { "name": "old" }] }));
        apply(&mut are, &mut git, &s).unwrap();
        assert_eq!(var_names(&git), ["auto_explore", "old"]);
    }

    #[test]
    fn what_is_missing_keeps_what_the_area_has() {
        let (mut are, mut git) = (Struct::new(0), Struct::new(0));
        are.set("ChanceRain", Value::Int(77));
        are.set("OnEnter", Value::resref(mg_core::ResRef::from_str("keep").unwrap()));
        apply(&mut are, &mut git, &serde_json::json!({ "pvp": 1 })).unwrap();
        assert_eq!((are.integer("ChanceRain"), are.integer("PlayerVsPlayer")), (Some(77), Some(1)));
        assert_eq!(are.resref("OnEnter").map(|r| r.to_string()), Some("keep".into()));
    }

    #[test]
    fn bad_scripts_and_tags_are_refused() {
        let (mut are, mut git) = (Struct::new(0), Struct::new(0));
        assert!(apply(&mut are, &mut git, &serde_json::json!({ "scripts": { "OnEnter": "this_is_far_too_long_for_a_resref" } })).is_err());
        assert!(apply(&mut are, &mut git, &serde_json::json!({ "tag": "has space" })).is_err());
    }

    #[test]
    fn a_project_template_file_is_a_template() {
        // A whole file, as a project's LANDSCAPER_AREA_TEMPLATE would hold it.
        const FILE: &str = r#"{
  "_note": "What a new area of this project starts with.",
  "scripts": { "OnEnter": "my_area_enter", "OnExit": "my_area_exit", "OnHeartbeat": "", "OnUserDefined": "my_area_user" },
  "pvp": 3,
  "noRest": false,
  "weather": { "rain": 0, "snow": 0, "lightning": 0, "wind": 0 },
  "music": { "day": 0, "night": 0, "battle": 0, "delay": 0 },
  "ambient": { "day": 0, "night": 0, "dayVol": 127, "nightVol": 127, "env": 0 },
  "loadScreen": 0, "spot": 0, "listen": 0, "skyBox": 0, "comments": "", "vars": []
}"#;
        let t = crate::config::template_from(Some(FILE));
        assert_eq!(t["scripts"]["OnEnter"], "my_area_enter");
        assert_eq!(t["pvp"], 3);
        let (mut are, mut git) = (Struct::new(0), Struct::new(0));
        apply(&mut are, &mut git, &t).unwrap();
        assert_eq!(are.resref("OnEnter").map(|r| r.to_string()), Some("my_area_enter".into()));
    }
}
