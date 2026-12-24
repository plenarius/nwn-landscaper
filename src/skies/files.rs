// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The files a sky pack holds and how an install checks them: models and DDS textures, and since format [`SHADER_FORMAT`] the
//! materials (`.mtr`) a model draws with, their shaders (`.shd`), and textures the game must have as they are (`.tga`, with a
//! `.txi` saying how it reads them).

use mg_image::{mtr::Mtr, txi::Txi};

use super::*;

/// The pack format with materials, shaders and TGA textures. A Landscaper that reads only format 1 refuses such a pack, asking to
/// be updated, and isn't offered it ([`crate::packs`]'s index).
pub const SHADER_FORMAT: u64 = 2;

/// A pack file's resref and type, from its name.
pub(super) fn file_key(path: &str) -> Option<(&str, ResType)> {
    let (stem, ext) = path.rsplit_once('.')?;
    let t = match ext {
        "mdl" => ResType::MDL,
        "dds" => ResType::DDS,
        "mtr" => ResType::MTR,
        "shd" => ResType::SHD,
        "tga" => ResType::TGA,
        "txi" => ResType::TXI,
        _ => return None,
    };
    valid_resref(stem).then_some((stem, t))
}

/// The first pack format that may hold files of type `t`.
pub(super) fn format_of(t: ResType) -> u64 {
    if matches!(t, ResType::MDL | ResType::DDS) { crate::packs::FORMAT } else { SHADER_FORMAT }
}

/// Whether the game has texture `name` in any format the client draws.
fn has_texture(has: &dyn Fn(&str, ResType) -> bool, name: &str) -> bool {
    [ResType::DDS, ResType::TGA, ResType::PLT].into_iter().any(|t| has(name, t))
}

/// The files shader `text` includes, by resref, lower case.
fn includes(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.trim_start().strip_prefix('#')?.trim_start().strip_prefix("include"))
        .filter_map(|l| l.trim().trim_start_matches('"').split('"').next().map(|n| n.trim().to_ascii_lowercase()))
        .collect()
}

/// Checks the files of a pack read into `dir`: each texture reads and is at most [`MAX_SIDE`] a side, each model reads and is named
/// as its file, and what the models, materials, shaders and skies name is in the pack or the game. `has` is the game
/// ([`Module::has`]); without it, only what the pack holds is checked.
pub(super) fn check_files(m: &Manifest, dir: &Path, has: Option<&dyn Fn(&str, ResType) -> bool>) -> Result<()> {
    let ours: BTreeSet<(&str, ResType)> = m.files.iter().filter_map(|f| file_key(&f.path)).collect();
    // Whether the pack or the game has it (what only the game could say is let through without it).
    let there = |name: &str, t: ResType| ours.contains(&(name, t)) || has.is_none_or(|has| has(name, t));
    let texture = |name: &str| {
        ours.contains(&(name, ResType::DDS)) || ours.contains(&(name, ResType::TGA)) || has.is_none_or(|has| has_texture(has, name))
    };
    for f in &m.files {
        let Some((stem, t)) = file_key(&f.path) else { continue };
        let data = std::fs::read(dir.join(&f.path)).with_context(|| format!("reading {}", f.path))?;
        let text = || std::str::from_utf8(&data).with_context(|| format!("{}: not a text file", f.path));
        match t {
            ResType::DDS | ResType::TGA => {
                let tex = mg_image::read(t, &data).with_context(|| format!("{}: not a {t} the game reads", f.path))?;
                ensure!(
                    tex.width <= MAX_SIDE && tex.height <= MAX_SIDE,
                    "{}: {} x {} px; at most {MAX_SIDE} a side (older graphics cards draw nothing larger)",
                    f.path,
                    tex.width,
                    tex.height
                );
            }
            ResType::MTR => {
                let mtr = Mtr::parse(text()?.as_bytes());
                ensure!(mtr.textures[0].is_some() || mtr.shader_fs.is_some(), "{}: a material with neither a texture nor a shader", f.path);
                for s in [&mtr.shader_vs, &mtr.shader_fs, &mtr.shader_gs].into_iter().flatten() {
                    ensure!(there(s, ResType::SHD), "{}: it draws with the shader {s}, which neither the pack nor the game has", f.path);
                }
                for x in mtr.textures.iter().flatten() {
                    ensure!(texture(x), "{}: it draws with the texture {x}, which neither the pack nor the game has", f.path);
                }
            }
            ResType::SHD => {
                for i in includes(text()?) {
                    ensure!(there(&i, ResType::SHD), "{}: it includes {i}, which neither the pack nor the game has", f.path);
                }
            }
            ResType::TXI => {
                ensure!(
                    ours.contains(&(stem, ResType::TGA)) || ours.contains(&(stem, ResType::DDS)),
                    "{}: the pack has no texture {stem} for it",
                    f.path
                );
                let txi = Txi::parse(text()?.as_bytes());
                for x in [txi.envmap(), txi.bumpy_shiny()].into_iter().flatten().map(str::to_ascii_lowercase) {
                    ensure!(x == "default" || texture(&x), "{}: it names the texture {x}, which neither the pack nor the game has", f.path);
                }
            }
            _ => {
                let model = mg_mdl::Model::read(&data).map_err(|e| anyhow::anyhow!("{}: not a model ({e})", f.path))?;
                ensure!(
                    model.name.eq_ignore_ascii_case(stem),
                    "{}: the model inside is named {}; the game finds it by its file's name",
                    f.path,
                    model.name
                );
                for n in &model.nodes {
                    let Some(bitmap) = n.mesh().and_then(|mesh| mesh.textures[0].as_deref()) else { continue };
                    let b = bitmap.trim().to_ascii_lowercase();
                    // (The game draws a mesh with the material of its texture's name, when there is one.)
                    ensure!(
                        b.is_empty() || b == "null" || texture(&b) || there(&b, ResType::MTR),
                        "{}: it draws with the texture {b}, which neither the pack nor the game has",
                        f.path
                    );
                }
            }
        }
    }
    for s in &m.skies {
        for model in s.models.all() {
            ensure!(there(model, ResType::MDL), "{}: its model {model} is neither in the pack nor in the game", s.id);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shaders_includes_are_read() {
        let s = "// #include \"not_this\"\n#define A 1\n#include \"inc_standard\"\n  # include \"Ex_Stars\" // ours\n";
        assert_eq!(includes(s), ["inc_standard", "ex_stars"]);
    }

    /// A pack with a material: what it names must be in the pack or the game, and each file must be what its name says.
    #[test]
    fn materials_shaders_and_their_textures_are_checked() {
        let dir = std::env::temp_dir().join(format!("ls-sky-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let picture = mg_image::write_tga(&crate::paint::picture(8, 4, |_, _| [0.5; 3]));
        let good: [(&str, &[u8]); 6] = [
            (
                "ex_night.mdl",
                b"newmodel ex_night\nbeginmodelgeom ex_night\nnode trimesh dome\n  parent NULL\n  bitmap ex_night\n  verts 3\n    0 0 0\n    1 0 0\n    0 1 0\n  faces 1\n    0 1 2 1 0 1 2 1\nendnode\nendmodelgeom ex_night\ndonemodel ex_night\n",
            ),
            ("ex_night.mtr", b"customShaderVS ex_v\ncustomShaderFS vfx\ntexture0 ex_dark\ntexture1 ex_stars\n"),
            ("ex_v.shd", b"#include \"inc_standard\"\nvoid main() {}\n"),
            ("ex_dark.tga", &picture),
            ("ex_stars.tga", &picture),
            ("ex_stars.txi", b"mipmap 0\nfilter 0\n"),
        ];
        let game = |n: &str, t: ResType| t == ResType::SHD && ["vfx", "inc_standard"].contains(&n);
        let manifest = |without: &str| Manifest {
            format: SHADER_FORMAT,
            kind: "sky".into(),
            id: "ex".into(),
            version: "1".into(),
            name: "Ex".into(),
            description: String::new(),
            licence: "CC0-1.0".into(),
            licence_text: None,
            credits: vec![],
            homepage: None,
            prefix: "ex".into(),
            files: good
                .iter()
                .filter(|(n, _)| *n != without)
                .map(|(n, _)| PackFile { path: (*n).into(), sha256: "0".repeat(64) })
                .collect(),
            skies: vec![PackSky {
                id: "n".into(),
                name: "N".into(),
                preset: None,
                models: Models { dawn: "ex_night".into(), day: "ex_night".into(), dusk: "ex_night".into(), night: "ex_night".into() },
            }],
        };
        let write = |name: &str, data: &[u8]| std::fs::write(dir.join(name), data).unwrap();
        for (n, d) in good {
            write(n, d);
        }
        let check = |without: &str| check_files(&manifest(without), &dir, Some(&game)).map_err(|e| e.to_string());
        validate(&manifest("")).unwrap();
        assert_eq!(check(""), Ok(()));
        for (gone, says) in [
            ("ex_night.mtr", "the texture ex_night"),
            ("ex_v.shd", "the shader ex_v"),
            ("ex_stars.tga", "the texture ex_stars"),
            ("ex_night.mdl", "its model ex_night"),
        ] {
            let e = check(gone).unwrap_err();
            assert!(e.contains(says), "{gone}: {e}");
        }
        // Without the game, what only it could have is let through.
        assert!(check_files(&manifest("ex_v.shd"), &dir, None).is_ok());
        for (n, bad, says) in [
            ("ex_v.shd", &b"#include \"inc_gone\"\n"[..], "includes inc_gone"),
            ("ex_night.mtr", b"renderhint NormalTangents\n", "neither a texture nor a shader"),
            ("ex_dark.tga", b"not a picture", "not a tga"),
            ("ex_stars.txi", b"envmaptexture ex_env\n", "the texture ex_env"),
            ("ex_stars.txi", b"\xff\xfe", "not a text file"),
        ] {
            write(n, bad);
            let e = check("").unwrap_err();
            assert!(e.contains(says), "{n}: {e}");
            write(n, good.iter().find(|(g, _)| *g == n).unwrap().1);
        }

        // Format 1 has none of these files, and a later format is for a later Landscaper.
        let mut old = manifest("");
        old.format = 1;
        assert!(validate(&old).unwrap_err().to_string().contains("format 2"));
        old.format = 3;
        assert!(validate(&old).unwrap_err().to_string().contains("update the Landscaper"));
        // One texture under two types: the game would read one of them.
        let mut twice = manifest("");
        twice.files.push(PackFile { path: "ex_dark.dds".into(), sha256: "0".repeat(64) });
        assert!(validate(&twice).unwrap_err().to_string().contains("ex_dark"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
