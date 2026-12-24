// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Layonara skies, the sky pack every Landscaper gets (docs/LAYONARA-SKIES.md): the Layonara team's clear skies, made from their
//! hak's files (`skyboxes/` in a checkout of `nwn-haks`) under names of the pack's own, so a module that has the originals keeps
//! them. The pictures and the star catalogues go in byte for byte; the models draw with the pack's names; the night's material and
//! shaders are the pack's (`packs/layonara-skies/`), which draw the stars and nothing that needs a module's scripts.
//!
//! ```text
//! cargo run --release --example layonara-skies -- <nwn-haks>/skyboxes <folder>
//! landscaper skies pack <folder>/skies.json --out dist
//! ```

#![expect(clippy::disallowed_macros, reason = "a tool a person runs once by hand: what it prints is for them")]

#[path = "../src/skies/fog.rs"]
#[allow(dead_code, reason = "the scripts write ASCII models only")]
mod fog;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde_json::json;

/// What every file of the pack starts with.
const PREFIX: &str = "lcs";
/// The hak's domes: the time each shows (`lay_skd_<time>.mdl`), and whether it is a night, drawn with the pack's shaders.
const DOMES: [(&str, bool); 6] = [("dawn", false), ("dayn", false), ("days", false), ("dusk", false), ("nitn", true), ("nits", true)];
/// The pack's shaders, in this repository.
const SHADERS: [(&str, &str); 2] =
    [("lcs_v.shd", include_str!("../packs/layonara-skies/lcs_v.shd")), ("lcs_f.shd", include_str!("../packs/layonara-skies/lcs_f.shd"))];

/// The pack's skies: id, name, the preset it suits, and its models at dawn, by day, at dusk and by night. The low suns are the
/// Landscaper's own three (`src/skies/own.rs`), under the pack's night.
const SKIES: [(&str, &str, Option<&str>, [&str; 4]); 5] = [
    ("layonara-north", "Clear sky, north", Some("clear"), ["lcs_dawn", "lcs_dayn", "lcs_dusk", "lcs_nitn"]),
    ("layonara-south", "Clear sky, south", None, ["lcs_dawn", "lcs_days", "lcs_dusk", "lcs_nits"]),
    ("layonara-evening", "Evening, starry night", Some("dusk"), ["dskyda_001", "dskyda_001", "dskyd_001", "lcs_nitn"]),
    ("layonara-early", "Early morning, starry night", Some("dawn"), ["dskyda_001", "dskyda_001", "dskyda_001", "lcs_nitn"]),
    ("layonara-low-sun", "Low sun, starry night", Some("golden"), ["dskyda_001", "dskyda_001", "dskyd_001", "lcs_nitn"]),
];

/// Makes the Layonara skies pack's files and its list for `landscaper skies pack`, from the Layonara hak's `skyboxes` folder.
#[derive(Parser)]
#[command(name = "layonara-skies")]
struct Args {
    /// `skyboxes` in a checkout of layonara/nwn-haks
    input: PathBuf,
    /// The folder the files and `skies.json` go in
    output: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    std::fs::create_dir_all(&args.output).with_context(|| format!("making {}", args.output.display()))?;
    let files = build(&args.input)?;
    for (name, data) in &files {
        std::fs::write(args.output.join(name), data).with_context(|| format!("writing {name}"))?;
    }
    let list = args.output.join("skies.json");
    std::fs::write(&list, serde_json::to_string_pretty(&pack_list(&files))? + "\n")?;
    println!("wrote {} and {} files. Next: landscaper skies pack {} --out <folder>", list.display(), files.len(), list.display());
    Ok(())
}

/// The pack's files, by name.
fn build(hak: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let read = |name: String| std::fs::read(hak.join(&name)).with_context(|| format!("reading {name} in {}", hak.display()));
    let mut files: Vec<(String, Vec<u8>)> = SHADERS.iter().map(|(n, s)| ((*n).to_string(), s.as_bytes().to_vec())).collect();
    for (time, night) in DOMES {
        let model = String::from_utf8(read(format!("lay_skd_{time}.mdl"))?).with_context(|| format!("lay_skd_{time}.mdl isn't ASCII"))?;
        let name = format!("{PREFIX}_{time}");
        files.push((format!("{name}.mdl"), dome(&model, time, &name)?.into_bytes()));
        if night {
            files.push((format!("{name}_bg.tga"), read(format!("lay_sky_{time}_bg.tga"))?));
            // (Texel for texel: the shader reads the catalogue's cells.)
            files.push((format!("{name}_st.tga"), read(format!("lay_sky_{time}_st.tga"))?));
            files.push((format!("{name}_st.txi"), read(format!("lay_sky_{time}_st.txi"))?));
            files.push((format!("{name}.mtr"), material(&name).into_bytes()));
        } else {
            files.push((format!("{name}.dds"), read(format!("lay_sky_{time}.dds"))?));
        }
    }
    files.sort();
    Ok(files)
}

/// The hak's model of `time` as the pack's `name`, drawing with the texture (by night the material) of that name.
fn dome(model: &str, time: &str, name: &str) -> Result<String> {
    let (old, picture) = (format!("lay_skd_{time}"), format!("lay_sky_{time}"));
    let mut out = String::with_capacity(model.len());
    for line in model.lines() {
        let indent = &line[..line.len() - line.trim_start().len()];
        let words = line.split_whitespace().map(|w| if w == old || w == picture { name } else { w });
        out += indent;
        out += &words.collect::<Vec<_>>().join(" ");
        out.push('\n');
    }
    ensure!(!out.contains("lay_"), "lay_skd_{time}.mdl names more than its texture {picture}");
    Ok(fog::ignore_fog(&out))
}

/// The night dome `name`'s material.
fn material(name: &str) -> String {
    format!("customShaderVS lcs_v\ncustomShaderFS lcs_f\ntexture0 {name}_bg\ntexture1 {name}_st\n")
}

/// The list `landscaper skies pack` takes (docs/SKY-PACKS.md, "Making a pack").
fn pack_list(files: &[(String, Vec<u8>)]) -> serde_json::Value {
    let skies: Vec<_> = SKIES
        .iter()
        .map(|(id, name, preset, m)| {
            json!({ "id": id, "name": name, "preset": preset, "models": { "dawn": m[0], "day": m[1], "dusk": m[2], "night": m[3] } })
        })
        .collect();
    json!({
        "id": "layonara-skies",
        "version": "1.0.0",
        "name": "Layonara skies",
        "description": "A clear sky from dawn to dusk, and a night of real stars drawn sharp on any screen, for the north and for \
            the south: the Layonara team's, from Polyhaven's pictures and their own star chart.",
        "licence": "Pictures: CC0-1.0 (Polyhaven). Star chart, night sky and shaders: CC-BY-4.0 (Layonara)",
        "credits": [
            "Polyhaven, kloppenheim_05_puresky and kloppenheim_06_puresky: photography Greg Zaal, processing Jarod Guest",
            "Polyhaven, belfast_sunset_puresky: photography Dimitrios Savva, processing Greg Zaal, sky edits Jarod Guest",
            "The Layonara team: the star chart, the night sky, the shaders and the pictures' grading",
            "Txpple: the dome's mesh, from NWN HDRI Skydomes v2",
        ],
        "homepage": "https://landscaper.layonara.com/LAYONARA-SKIES/",
        "prefix": PREFIX,
        "keep_tga": true,
        "files": files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        "skies": skies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hak folder with small stand-ins for the files the script reads.
    fn hak() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ls-layonara-skies-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (t, night) in DOMES {
            let model = format!(
                "newmodel lay_skd_{t}\nsetsupermodel lay_skd_{t} null\nclassification CHARACTER\nbeginmodelgeom lay_skd_{t}\n\
                 node trimesh dome\n  parent lay_skd_{t}\n  bitmap lay_sky_{t}\nendnode\nendmodelgeom lay_skd_{t}\ndonemodel lay_skd_{t}\n"
            );
            std::fs::write(dir.join(format!("lay_skd_{t}.mdl")), model).unwrap();
            let pictures: &[&str] = if night { &["_bg.tga", "_st.tga", "_st.txi"] } else { &[".dds"] };
            for p in pictures {
                std::fs::write(dir.join(format!("lay_sky_{t}{p}")), format!("{t}{p}")).unwrap();
            }
        }
        dir
    }

    #[test]
    fn the_packs_files_have_its_own_names_and_the_haks_pictures() {
        let dir = hak();
        let files = build(&dir).unwrap();
        let get = |n: &str| files.iter().find(|(f, _)| f == n).map(|(_, d)| String::from_utf8(d.clone()).unwrap()).unwrap();
        for (n, d) in &files {
            let stem = n.split('.').next().unwrap();
            assert!(n.starts_with("lcs_") && stem.len() <= 16, "{n}");
            assert!(!String::from_utf8_lossy(d).contains("lay_"), "{n} names a file of the hak");
        }
        assert_eq!((get("lcs_dayn.dds"), get("lcs_nits_st.tga")), ("dayn.dds".into(), "nits_st.tga".into()), "byte for byte");
        let night = get("lcs_nitn.mdl");
        assert!(night.contains("newmodel lcs_nitn\n") && night.contains("  bitmap lcs_nitn\n") && night.contains("\nignorefog 1\n"));
        assert_eq!(get("lcs_nitn.mtr").lines().last(), Some("texture1 lcs_nitn_st"));
        // Every model a sky names is the pack's or the game's.
        for m in SKIES.iter().flat_map(|s| s.3) {
            assert!(m.starts_with("dsky") || files.iter().any(|(n, _)| *n == format!("{m}.mdl")), "{m}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The pack is public and works in any module: its shaders read nothing a module's scripts set.
    #[test]
    fn the_shaders_need_no_script() {
        for (name, text) in SHADERS {
            assert!(!text.to_ascii_lowercase().contains("scriptable"), "{name}");
            assert!(!text.contains("module"), "{name}");
        }
    }
}
