// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The hak every landscaper module shares: the whole texture library (`ls_<id>`), the cave entrance black and the tiles' shaders (made
//! from the game's own lit shaders, see [`shaders`]). An area's own hak keeps only what is its own (tiles, walkmeshes, baked textures,
//! minimaps, shadow maps); the shared one is listed after it.
//!
//! It lives beside the area haks in the NWN user `hak/` folder and is
//! rebuilt when the library changes (a stamp of its catalog and files, kept beside each hak).

use std::hash::{Hash, Hasher};
use std::path::Path;

use anyhow::{Context, Result};
use mg_core::{ResRef, ResType};
use mg_erf::ErfWriter;

use crate::paint;

/// The shared hak's name: the textures every generated area uses go in it once, not in each area's hak.
pub const HAK: &str = "ls_textures";
/// The cave entrance and void black.
pub const BLACK: &str = "ls_black";
/// A chasm wall's fade (an MTR's texture7, over the wall's own texture): white at its left, black from [`CHASM_DARK`] of the way
/// across. A wall's vertices take `u` from how far under the rim they are ([`chasm_fade_u`]).
pub const CHASM_FADE: &str = "ls_chasmfade";
/// How far down a chasm (a fraction of its depth) its walls are black: below this only the fog shows anything.
pub const CHASM_DARK: f32 = 0.65;
/// The fade texture's width (pixels).
const FADE_WIDTH: u32 = 64;

/// How bright a chasm wall is `t` of the way down (0 at the rim, 1 at the floor), as the game multiplies its colour: falling
/// fast near the rim, black from [`CHASM_DARK`] down. The editor's `chasmFade` (js/view.js) is the same curve.
pub fn chasm_fade(t: f32) -> f32 {
    (1.0 - t / CHASM_DARK).clamp(0.0, 1.0).powf(1.6)
}

/// The fade texture's `u` for a vertex `t` of the way down: on its pixels' centres, so neither end blends with the other. Above
/// the rim (`t` under 0, a cave's rock) it goes on left of the texture, which clamps white: the face is lit down to the rim.
pub fn chasm_fade_u(t: f32) -> f32 {
    (0.5 + t.clamp(-4.0, 1.0) * (FADE_WIDTH - 1) as f32) / FADE_WIDTH as f32
}

/// Builds `<hak_dir>/ls_textures.hak` unless it is up to date; whether it was built.
pub fn ensure(hak_dir: &Path) -> Result<bool> {
    let path = hak_dir.join(format!("{HAK}.hak"));
    let stamp = stamp()?;
    if current(hak_dir)? {
        return Ok(false);
    }
    let mut hak = ErfWriter::new(*b"HAK ");
    let mut owned: Vec<(ResRef, ResType, Vec<u8>)> = Vec::new();
    let ids = library_ids()?;
    // (Each texture read and compressed on its own thread: one after another took minutes for a big library.)
    let compressed = crate::generator::in_parallel(&ids.iter().collect::<Vec<_>>(), |id| -> Result<Vec<u8>> {
        let library = paint::load_library(std::slice::from_ref(id))?;
        Ok(paint::dds(&library[id].image))
    });
    if let Some((id, name)) = drawn_clash(ids.iter().map(String::as_str))? {
        anyhow::bail!(
            "library texture '{id}' would be {name} in the shared hak, a texture the Landscaper draws itself: give it another id"
        );
    }
    for (id, dds) in ids.iter().zip(compressed) {
        owned.push((ResRef::from_str(&paint::resref(id))?, ResType::DDS, dds?));
    }
    // The turned copies areas paint with ([`want_turns`]), each once for every area, of the textures still in the library.
    let turns: Vec<String> = turns_in_use().into_iter().filter(|t| ids.iter().any(|id| id == paint::turn_of(t).0)).collect();
    let compressed = crate::generator::in_parallel(&turns.iter().collect::<Vec<_>>(), |id| -> Result<Vec<u8>> {
        let library = paint::load_library(std::slice::from_ref(id))?;
        Ok(paint::dds(&library[id].image))
    });
    for (id, dds) in turns.iter().zip(compressed) {
        owned.push((ResRef::from_str(&paint::resref(id))?, ResType::DDS, dds?));
    }
    // The normal maps of those that have one (`ln_<id>`, DXT5nm: crate::normal_map::dds_normal), turned copies too.
    let all: Vec<&String> = ids.iter().chain(&turns).collect();
    let normals = crate::generator::in_parallel(&all, |id| -> Result<Option<Vec<u8>>> {
        Ok(paint::load_normal(id)?.map(|n| crate::normal_map::dds_normal(&n)))
    });
    let mut with_normal = 0;
    for (id, dds) in all.iter().zip(normals) {
        if let Some(dds) = dds? {
            owned.push((ResRef::from_str(&paint::normal_resref(id))?, ResType::DDS, dds));
            with_normal += 1;
        }
    }
    owned.extend(made()?);
    for (r, t, d) in &owned {
        hak.add(*r, *t, d.as_slice())?;
    }
    std::fs::create_dir_all(hak_dir)?;
    crate::atomic::write(&path, &hak.to_bytes()?)?;
    std::fs::write(stamp_path(hak_dir), &stamp)?;
    progress!("shared hak: {} ({} library textures, {} turned, {with_normal} normal maps)", path.display(), ids.len(), turns.len());
    Ok(true)
}

/// The file listing the turned textures ([`paint::turn_of`]) any export has painted with: the shared hak holds a copy of each.
fn turns_path() -> std::path::PathBuf {
    paint::data_dir().join(format!("{HAK}.turns"))
}

/// The turned textures the shared hak holds copies of ([`turns_path`]), one id a line.
fn turns_in_use() -> Vec<String> {
    let text = std::fs::read_to_string(turns_path()).unwrap_or_default();
    let mut out: Vec<String> = text.lines().map(str::trim).filter(|l| paint::turn_of(l).1 != 0).map(str::to_string).collect();
    out.sort();
    out.dedup();
    out
}

/// Adds the turned textures among `palette` (an area's) to those the shared hak holds, before [`current`] and [`ensure`]: a turn
/// no area had before builds the hak again with its copy, which every area painting that turn then shares.
pub fn want_turns(palette: &[String]) -> Result<()> {
    if !palette.iter().any(|id| paint::turn_of(id).1 != 0) {
        return Ok(());
    }
    std::fs::create_dir_all(paint::data_dir())?;
    // (Locked while read, added to and written, so an export beside the server can't drop the other's new turn.)
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(turns_path().with_extension("turns.lock"))?;
    // (WASI has no locks, and its page runs one engine.)
    if let Err(e) = lock.lock()
        && e.kind() != std::io::ErrorKind::Unsupported
    {
        return Err(e.into());
    }
    let mut turns = turns_in_use();
    let before = turns.len();
    turns.extend(palette.iter().filter(|id| paint::turn_of(id).1 != 0).cloned());
    turns.sort();
    turns.dedup();
    if turns.len() == before {
        return Ok(());
    }
    crate::atomic::write(&turns_path(), turns.iter().map(|t| format!("{t}\n")).collect::<String>().as_bytes())
}

/// The file that says which library `hak_dir`'s shared hak was built from, beside it: each workspace's `hak/` has its own.
pub fn stamp_path(hak_dir: &Path) -> std::path::PathBuf {
    hak_dir.join(format!("{HAK}.stamp"))
}

/// Whether `hak_dir`'s shared hak is the library as it is now: [`ensure`] would leave it as it is.
pub fn current(hak_dir: &Path) -> Result<bool> {
    Ok(built_from(hak_dir, &stamp()?))
}

/// Whether `hak_dir` holds a shared hak whose own stamp is `stamp` (one with no stamp of its own is not).
fn built_from(hak_dir: &Path, stamp: &str) -> bool {
    hak_dir.join(format!("{HAK}.hak")).exists() && std::fs::read_to_string(stamp_path(hak_dir)).is_ok_and(|s| s.trim() == stamp)
}

/// Every texture id in the library's catalog.
fn library_ids() -> Result<Vec<String>> {
    let catalog: serde_json::Value = serde_json::from_slice(&crate::atomic::read(&paint::texture_dir().join("catalog.json"))?)?;
    Ok(catalog["textures"]
        .as_array()
        .context("catalog.json: textures")?
        .iter()
        .filter_map(|t| t["id"].as_str().map(str::to_string))
        .collect())
}

/// The first of library texture `ids` whose hak name is a texture drawn here ([`pictures`]), which it would stand in for, and
/// that name.
pub fn drawn_clash<'a>(ids: impl IntoIterator<Item = &'a str>) -> Result<Option<(&'a str, String)>> {
    let drawn: Vec<String> = pictures(false)?.iter().map(|(r, _, _)| r.to_string().to_ascii_lowercase()).collect();
    Ok(ids.into_iter().map(|id| (id, paint::resref(id))).find(|(_, r)| drawn.contains(r)))
}

/// A resource of the shared hak: its name, type and bytes.
type Resource = (ResRef, ResType, Vec<u8>);

/// What the shared hak holds besides the library's textures: the shaders, and what is drawn here (black, the chasm's fade,
/// falling water's materials and textures), as the switches set now ask for them.
fn made() -> Result<Vec<Resource>> {
    use crate::generator::falls;
    let mut out = pictures(falls::debug_bar())?;
    for (name, text) in shaders()? {
        out.push((ResRef::from_str(name)?, ResType::SHD, text.into_bytes()));
    }
    out.push((ResRef::from_str(falls::FLOW_VS)?, ResType::SHD, flow_shader()?.into_bytes()));
    out.push((ResRef::from_str(falls::FLOW_FS)?, ResType::SHD, flow_fs()?.into_bytes()));
    // The walls' stockade gate, a door the Landscaper makes (wall/stockade.rs).
    let gate = ResRef::from_str(crate::wall::stockade::MODEL)?;
    let model = crate::wall::stockade::model();
    let compiled = mg_mdl::compile::compile(model.as_bytes(), &Default::default()).context("compiling the stockade gate")?;
    out.push((gate, ResType::MDL, compiled.binary));
    out.push((gate, ResType::DWK, crate::wall::stockade::walkmesh().replace('\n', "\r\n").into_bytes()));
    Ok(out)
}

/// The pictures and materials drawn here: black, the chasm's fade, falling water's (its texture a debug bar with `debug_bar`), and
/// the dark water looks' textures (water.rs).
fn pictures(debug_bar: bool) -> Result<Vec<Resource>> {
    use crate::generator::falls;
    let fade = paint::picture(FADE_WIDTH, 4, |x, _| [chasm_fade(x as f32 / (FADE_WIDTH - 1) as f32); 3]);
    let mut out = vec![
        (ResRef::from_str(BLACK)?, ResType::DDS, paint::dds(&paint::picture(4, 4, |_, _| [0.0, 0.0, 0.0]))),
        (ResRef::from_str(CHASM_FADE)?, ResType::DDS, paint::dds(&fade)),
        (ResRef::from_str(CHASM_FADE)?, ResType::TXI, b"clamp 3\r\n".to_vec()),
        (ResRef::from_str(falls::FLOW_MTR)?, ResType::MTR, falls::flow_mtr(falls::FLOW_TEXTURE).into_bytes()),
        (ResRef::from_str(falls::FLOW_TEXTURE)?, ResType::TGA, falls::flow_texture(false, debug_bar)),
        (ResRef::from_str(falls::FRINGE_MTR)?, ResType::MTR, falls::flow_mtr(falls::FRINGE_TEXTURE).into_bytes()),
        (ResRef::from_str(falls::FRINGE_TEXTURE)?, ResType::TGA, falls::flow_texture(true, debug_bar)),
    ];
    out.push((ResRef::from_str(crate::cover::TEXTURE)?, ResType::DDS, crate::cover::dds().to_vec()));
    for o in &crate::generator::water::OWN {
        out.push((ResRef::from_str(o.texture)?, ResType::TGA, crate::generator::water::texture(o)));
        out.push((ResRef::from_str(o.texture)?, ResType::TXI, crate::generator::water::TXI.as_bytes().to_vec()));
    }
    Ok(out)
}

/// A hash of resources `made` (names, types and bytes).
fn made_hash(made: &[Resource]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (r, t, d) in made {
        (r.to_string(), format!("{t:?}"), d).hash(&mut h);
    }
    h.finish()
}

/// What the shared hak is built from: the catalog, each texture file's size and time, and every other resource as the switches
/// set now make it (so a switch that changes one, such as `LS_FALL_DEBUG_BAR`, builds it again), and this format.
fn stamp() -> Result<String> {
    let dir = paint::texture_dir();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let catalog = crate::atomic::read(&dir.join("catalog.json"))
        .with_context(|| format!("no texture library in {} (run `landscaper textures init`)", dir.display()))?;
    catalog.hash(&mut h);
    let parsed: serde_json::Value = serde_json::from_slice(&catalog)?;
    for t in parsed["textures"].as_array().into_iter().flatten() {
        for file in [t["render"].as_str().or(t["file"].as_str()), t["normal"].as_str()].into_iter().flatten() {
            if let Ok(m) = std::fs::metadata(dir.join(file)) {
                m.len().hash(&mut h);
                m.modified().ok().hash(&mut h);
            }
        }
    }
    made_hash(&made()?).hash(&mut h);
    turns_in_use().hash(&mut h);
    // (2: the chasm fade joined the black; 3: the triplanar shader; 4: the edge scenery's fade; 5: the blended ground's; 6: baked
    // objects' lsNoBounce; 7: falling water; 8: normal maps; 9: aged buildings; 10: chasms keep out the fog)
    10u32.hash(&mut h);
    Ok(format!("{:016x}", h.finish()))
}

/// The tiles' shaders, `ls_lm_vs`, `ls_lm_fs` and `ls_tp_fs`, and the lighting they share, `ls_lighting`: the game's stock lit pair
/// (`vslit`, `fslit`) and its lighting (`inc_lighting`) read from the install and changed here, so no copy of Beamdog's shaders is in
/// this repository or in a release of it.
///
/// The tile's baked shadow map (MTR texture7) shades the area's own light only, its sun or moon (ambient and diffuse): local
/// lights (tile lights, placeables' lights, a spell's glow) and a mesh's self-illumination light shaded ground as they light any
/// other. Where nothing else lights the ground, this is the stock colour times the shadow map, as before.
///
/// - `ls_lighting`: inc_lighting with the area's ambient and diffuse colours multiplied by `lsAreaShade` (1 unless a shader sets
///   it), and steep ground given some of the sun or moon bounced off the ground ([`BOUNCE`]; not on a baked object's material,
///   whose `lsNoBounce` is 1: generator/object_shade.rs). Included before `inc_standard`, it
///   takes stock's place (same include guard).
/// - `ls_lm_vs`: vslit, passing the second texture coordinates (MDL tverts1) on to the fragment shader. Lit per vertex (the game's
///   "Minimal" shader setting), it lights each vertex a second time without the area's light, for the fragment shader to blend.
/// - `ls_lm_fs`: fslit, its area light shaded by the shadow map at those coordinates: lit per fragment, through `lsAreaShade`;
///   lit per vertex, by blending the vertex shader's two lights. Without a texture7 the surface is drawn as fslit draws it.
/// - `ls_tp_fs`: `ls_lm_fs` with its texture drawn from three sides by the slope ([`crate::triplanar`]), for library textures:
///   see [`patch_triplanar`]; [`FADED_TRIPLANAR_FS`] the same past the area's edge.
/// - [`MOSS_FS`]: `ls_lm_fs` with moss over its texture, for dry-stone walls: see [`patch_moss`]; [`FADED_MOSS_FS`] the
///   same past the area's edge.
/// - [`AGED_FS`]: `ls_lm_fs` for a baked object that has aged: see [`patch_aged`]; [`FADED_AGED_FS`] the same past the edge.
/// - `ls_fd_fs`: `ls_lm_fs` fading to the fog colour past the area's edge, for the edge scenery over a halo; `ls_fdt_fs` the same
///   for the top of a tree's cards, which also fades out when seen edge-on: see [`patch_fade`].
/// - `ls_bl_fs`, `ls_bl8_fs`: `ls_lm_fs` drawing a tile of up to four or eight library textures blended (an area's ground
///   "blended", atmosphere.rs); `ls_blf_fs`, `ls_blf8_fs` the same for the edge scenery, with its fade: see [`patch_blend`]. In
///   the shared hak whichever ground an area picks, so areas of both kinds share one.
///
/// An install without them (the dedicated server's download has no shaders) or with a different shape of them is an error that
/// says so: without them the area would draw wrong, not only without shadows.
pub fn shaders() -> Result<[(&'static str, String); 15]> {
    let game = crate::models::game()?;
    // The browser build with no game folder given: placeholders, so the rest of the export still downloads. It draws wrong in the
    // game until exported again with the folder (docs/DESIGN-web-demo.md, question 5).
    if cfg!(feature = "web") && game.resman.get_named("fslit", ResType::SHD).is_err() {
        return Ok([
            LIGHTING,
            "ls_lm_vs",
            "ls_tp_fs",
            FADED_TRIPLANAR_FS,
            "ls_lm_fs",
            "ls_fd_fs",
            "ls_fdt_fs",
            "ls_bl_fs",
            "ls_bl8_fs",
            "ls_blf_fs",
            "ls_blf8_fs",
            MOSS_FS,
            FADED_MOSS_FS,
            AGED_FS,
            FADED_AGED_FS,
        ]
        .map(|n| (n, STUB_SHADER.to_string())));
    }
    let stock = |name: &str| -> Result<String> {
        let data = game.resman.get_named(name, ResType::SHD).map_err(|e| {
            anyhow::anyhow!(
                "the game's {name}.shd is not in the install ({e}): the shared hak's tile shaders are made from it. Point NWN_ROOT \
                 (or --root) at the game itself; the dedicated server's download has no shaders"
            )
        })?;
        Ok(String::from_utf8_lossy(&data).into_owned())
    };
    let fs = patch_fslit(&stock("fslit")?)?;
    Ok([
        (LIGHTING, patch_lighting(&stock("inc_lighting")?)?),
        ("ls_lm_vs", patch_vslit(&stock("vslit")?)?),
        ("ls_tp_fs", patch_triplanar(&fs)?),
        (FADED_TRIPLANAR_FS, patch_fade(&patch_triplanar(&fs)?, false)?),
        ("ls_fd_fs", patch_fade(&fs, false)?),
        ("ls_fdt_fs", patch_fade(&fs, true)?),
        ("ls_bl_fs", patch_blend(&fs, 4)?),
        ("ls_bl8_fs", patch_blend(&fs, 8)?),
        ("ls_blf_fs", patch_fade(&patch_blend(&fs, 4)?, false)?),
        ("ls_blf8_fs", patch_fade(&patch_blend(&fs, 8)?, false)?),
        (MOSS_FS, patch_moss(&fs)?),
        (FADED_MOSS_FS, patch_fade(&patch_moss(&fs)?, false)?),
        (AGED_FS, patch_aged(&fs)?),
        (FADED_AGED_FS, patch_fade(&patch_aged(&fs)?, false)?),
        ("ls_lm_fs", fs),
    ])
}

/// `ls_tp_fs` past the area's edge, with its fade: a chasm's walls in the edge scenery.
pub const FADED_TRIPLANAR_FS: &str = "ls_tpf_fs";

/// The shader of a dry-stone wall's mossy stones: `ls_lm_fs` with moss grown over its texture ([`patch_moss`]).
pub const MOSS_FS: &str = "ls_ms_fs";
/// The same for a wall in the edge scenery, with its fade.
pub const FADED_MOSS_FS: &str = "ls_msf_fs";

/// `ls_lm_fs` with the game's moss (texture1) over its texture, as much as the second texture coordinates' v says (0 to 1;
/// wall/wear.rs), laid on by the place in the area, so it runs on from stone to stone. The moss's own light and dark, read fine and
/// blurred, breaks its edge up into tufts, and the stone beside it is damp. Under the moss, the soil splashed up its foot: the third
/// coordinates' u says how much, their v the height over the ground (wall/foot.rs). An iron fence has rust in moss's place, where
/// the second coordinates' v is less than 0 (wall/iron.rs). Under both, the texture as bright as the wall is set (`lsTone`, 0: as it is). The editor draws both alike (js/mossy.js).
fn patch_moss(ls_lm_fs: &str) -> Result<String> {
    let s = replace_line(
        ls_lm_fs,
        "fslit",
        "varying vec2 vShadowUV;",
        &[
            "varying vec2 vShadowUV;",
            "varying vec2 vLsBlend;",
            "uniform sampler2D texUnit1;",
            "uniform lowp int texture1Bound;",
            "uniform float lsTone;",
        ],
    )?;
    replace_line(
        &s,
        "fslit",
        "SetupStandardShaderInputs();",
        &[
            "SetupStandardShaderInputs();",
            "// The Landscaper's brighter or darker wall (its shared.rs, patch_moss): 0 leaves the texture as it is.",
            "FragmentColor.rgb *= ApplyColorSpace(vec3(1.0 + lsTone));",
            "// The Landscaper's soil and moss on a wall (its shared.rs, patch_moss).",
            "float lsSoil = vLsBlend.x * (1.0 - smoothstep(0.0, 0.14 + 0.34 * vLsBlend.x, vLsBlend.y));",
            "FragmentColor.rgb *= ApplyColorSpace(mix(vec3(1.0), vec3(0.52, 0.39, 0.27), clamp(lsSoil, 0.0, 1.0)));",
            "if (texture1Bound != 0 && vShadowUV.y != 0.0)",
            "{",
            "    highp vec3 lsP = (m_view_inv * vec4(vPosView, 1.0)).xyz;",
            "    vec3 lsW = pow(abs(normalize(mat3(m_view_inv) * vVertexNormal)), vec3(4.0));",
            "    lsW /= lsW.x + lsW.y + lsW.z;",
            "    vec3 lsMoss = texture2D(texUnit1, lsP.yz * 2.2).rgb * lsW.x + texture2D(texUnit1, lsP.xz * 2.2).rgb * lsW.y",
            "        + texture2D(texUnit1, lsP.xy * 2.2).rgb * lsW.z;",
            "    vec3 lsClump = texture2D(texUnit1, lsP.yz * 0.55, 2.0).rgb * lsW.x + texture2D(texUnit1, lsP.xz * 0.55, 2.0).rgb * lsW.y",
            "        + texture2D(texUnit1, lsP.xy * 0.55, 2.0).rgb * lsW.z;",
            "    const vec3 lsGrey = vec3(0.3, 0.59, 0.11);",
            "    float lsTuft = 0.5 + (dot(lsMoss, lsGrey) - 0.285) * 0.9 + (dot(lsClump, lsGrey) - 0.285) * 4.5;",
            "    float lsOver = abs(vShadowUV.y) * 1.35 - 0.15 - lsTuft;",
            "    // (Less than 0: rust, on iron, where the moss would be.)",
            "    vec3 lsGrown = vShadowUV.y > 0.0 ? lsMoss * vec3(0.92, 0.98, 0.85) : vec3(0.27, 0.178, 0.118) * (0.45 + 1.9 * dot(lsMoss, lsGrey));",
            "    FragmentColor.rgb *= ApplyColorSpace(vec3(1.0 - 0.35 * smoothstep(-0.25, 0.1, lsOver)));",
            "    // (a little rust stains what it has run down)",
            "    FragmentColor.rgb *= ApplyColorSpace(mix(vec3(1.0), vec3(0.74, 0.53, 0.37), clamp(-1.6 * vShadowUV.y, 0.0, 1.0)));",
            "    FragmentColor.rgb = mix(FragmentColor.rgb, ApplyColorSpace(lsGrown), smoothstep(-0.02, 0.14, lsOver));",
            "}",
        ],
    )
}

/// The shader of a baked object that has aged ([`patch_aged`]).
pub const AGED_FS: &str = "ls_ag_fs";
/// The same in the edge scenery, with its fade.
pub const FADED_AGED_FS: &str = "ls_agf_fs";

/// `ls_lm_fs` with what years do to a building (ageing.rs) over its texture: plaster fallen off its bricks (texture8), stains, moss
/// (texture1, as [`patch_moss`] draws it) and soot. Its walls are a few big triangles, so each is worked out here at every point, by
/// its place in the area. The second coordinates' v is how much moss may grow; the third's u the rest packed (`ageing::pack`), their
/// v the height over its foot. The editor draws the same (js/aged.js).
fn patch_aged(ls_lm_fs: &str) -> Result<String> {
    let s = replace_line(
        ls_lm_fs,
        "fslit",
        "varying vec2 vShadowUV;",
        &[
            "varying vec2 vShadowUV;",
            "varying vec2 vLsBlend;",
            "uniform sampler2D texUnit1;",
            "uniform sampler2D texUnit8;",
            "// A number from 0 to 1 that changes smoothly over a metre.",
            "highp float lsHash(highp vec3 p) { p = fract(p * 0.1031); p += dot(p, p.zyx + 31.32); return fract((p.x + p.y) * p.z); }",
            "float lsNoise(highp vec3 x)",
            "{",
            "    highp vec3 i = floor(x);",
            "    highp vec3 f = x - i;",
            "    f = f * f * (3.0 - 2.0 * f);",
            "    return mix(mix(mix(lsHash(i), lsHash(i + vec3(1.0, 0.0, 0.0)), f.x), mix(lsHash(i + vec3(0.0, 1.0, 0.0)), lsHash(i + vec3(1.0, 1.0, 0.0)), f.x), f.y),",
            "        mix(mix(lsHash(i + vec3(0.0, 0.0, 1.0)), lsHash(i + vec3(1.0, 0.0, 1.0)), f.x), mix(lsHash(i + vec3(0.0, 1.0, 1.0)), lsHash(i + vec3(1.0)), f.x), f.y), f.z);",
            "}",
        ],
    )?;
    replace_line(
        &s,
        "fslit",
        "SetupStandardShaderInputs();",
        &[
            "SetupStandardShaderInputs();",
            "// The Landscaper's aged building (its shared.rs, patch_aged).",
            "{",
            "    const vec3 lsGrey = vec3(0.3, 0.59, 0.11);",
            "    highp float lsCode = floor(vLsBlend.x * 0.5);",
            "    float lsSoot = clamp(vLsBlend.x - 2.0 * lsCode - 0.5, 0.0, 1.0);",
            "    float lsSeed = floor(lsCode / 22.0 + 0.01);",
            "    float lsRest = lsCode - 22.0 * lsSeed;",
            "    float lsPlaster = step(10.5, lsRest);",
            "    float lsWear = (lsRest - 11.0 * lsPlaster) / 10.0;",
            "    highp vec3 lsP = (m_view_inv * vec4(vPosView, 1.0)).xyz + lsSeed * vec3(17.3, 9.1, 0.0);",
            "    vec3 lsN = normalize(mat3(m_view_inv) * vVertexNormal);",
            "    vec3 lsW = pow(abs(lsN), vec3(4.0));",
            "    lsW /= lsW.x + lsW.y + lsW.z;",
            "    float lsHigh = vLsBlend.y;",
            "    if (lsPlaster > 0.5 && lsWear > 0.15)",
            "    {",
            "        float k = lsNoise(lsP * 0.8) * 0.5 + lsNoise(lsP * 2.1 + 7.0) * 0.32 + lsNoise(lsP * 7.0) * 0.18;",
            "        k += mix(-0.30, 0.03, lsWear) + 0.10 * (1.0 - smoothstep(0.0, 1.2, lsHigh));",
            "        // (its timbers, darker than the plaster between them, stay)",
            "        k -= 0.3 * (1.0 - smoothstep(0.30, 0.42, dot(FragmentColor.rgb, lsGrey) / max(dot(ApplyColorSpace(vec3(1.0)), lsGrey), 0.01)));",
            "        float lsLost = smoothstep(0.50, 0.515, k);",
            "        FragmentColor.rgb *= 1.0 + 0.3 * smoothstep(0.46, 0.50, k) * (1.0 - lsLost);",
            "        vec3 lsBrick = texture2D(texUnit8, (abs(lsN.x) > abs(lsN.y) ? lsP.yz : lsP.xz) * 0.55).rgb;",
            "        FragmentColor.rgb = mix(FragmentColor.rgb, ApplyColorSpace(lsBrick * (0.35 + 0.60 * smoothstep(0.505, 0.54, k))), lsLost);",
            "    }",
            "    if (lsWear > 0.0)",
            "    {",
            "        float lsBlot = lsNoise(lsP * 0.9) * 0.6 + lsNoise(lsP * 2.7) * 0.4;",
            "        float lsRun = lsNoise(vec3(lsP.xy * 7.0, lsP.z * 0.45)) * 0.65 + lsNoise(vec3(lsP.xy * 17.0, lsP.z * 0.9)) * 0.35;",
            "        float lsWall = 1.0 - smoothstep(0.3, 0.7, abs(lsN.z));",
            "        FragmentColor.rgb = mix(FragmentColor.rgb, dot(FragmentColor.rgb, lsGrey) * vec3(0.98, 0.95, 0.86), 0.45 * lsWear * smoothstep(0.3, 0.7, lsBlot));",
            "        vec3 lsDirt = vec3(1.0 - 0.34 * lsWear * smoothstep(0.42, 0.72, lsRun) * lsWall) * (1.0 - 0.26 * lsWear * smoothstep(0.45, 0.75, lsBlot));",
            "        lsDirt *= mix(vec3(1.0), vec3(0.74, 0.70, 0.62), lsWear * (1.0 - smoothstep(0.1, 1.1 + 0.8 * lsBlot, lsHigh)));",
            "        FragmentColor.rgb *= ApplyColorSpace(lsDirt);",
            "    }",
            "    if (vShadowUV.y > 0.0)",
            "    {",
            "        float lsLikes = 0.65 * lsNoise(lsP / 1.3) + 0.35 * lsNoise(lsP / 0.4) + 0.38 * lsN.z + 0.10 * lsN.y",
            "            + 0.30 * (1.0 - smoothstep(0.0, 0.7, lsHigh));",
            "        float lsGrows = clamp((lsLikes - 1.05 + 0.85 * vShadowUV.y) / 0.6, 0.0, 1.0);",
            "        vec3 lsMoss = texture2D(texUnit1, lsP.yz * 2.2).rgb * lsW.x + texture2D(texUnit1, lsP.xz * 2.2).rgb * lsW.y",
            "            + texture2D(texUnit1, lsP.xy * 2.2).rgb * lsW.z;",
            "        float lsTuft = 0.5 + (dot(lsMoss, lsGrey) - 0.285) * 0.9 + (lsNoise(lsP * 2.3) * 0.55 + lsNoise(lsP * 6.0) * 0.45 - 0.5) * 0.7;",
            "        float lsOver = lsGrows * 1.35 - 0.15 - lsTuft;",
            "        FragmentColor.rgb *= ApplyColorSpace(vec3(1.0 - 0.35 * smoothstep(-0.25, 0.1, lsOver)));",
            "        vec3 lsGrown = lsMoss * vec3(0.80, 0.82, 0.70) * (0.75 + 0.5 * lsNoise(lsP * 1.7));",
            "        FragmentColor.rgb = mix(FragmentColor.rgb, ApplyColorSpace(lsGrown), smoothstep(-0.02, 0.14, lsOver) * step(0.001, lsGrows));",
            "    }",
            "    lsSoot *= 0.65 + 0.7 * lsNoise(lsP * 2.2);",
            "    FragmentColor.rgb = mix(FragmentColor.rgb, ApplyColorSpace(vec3(0.075, 0.07, 0.066)), 0.96 * smoothstep(0.25, 0.85, lsSoot));",
            "}",
        ],
    )
}

/// What stands in for the tile shaders when the browser build has no game folder to make them from (see [`shaders`]).
const STUB_SHADER: &str = "// placeholder: the Landscaper makes this shader from the game's own when it can read the game's folder\n";

/// The tiles' lighting, `inc_lighting` changed (see [`shaders`]).
const LIGHTING: &str = "ls_lighting";

/// Replaces the one line of `text` that reads `anchor` (spaces around it aside) with `with` (its indent kept). A stock shader with
/// none or several is not the shape the change is written for: an error, not a guess.
fn replace_line(text: &str, name: &str, anchor: &str, with: &[&str]) -> Result<String> {
    let lines: Vec<&str> = text.lines().collect();
    let at: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.trim() == anchor).map(|(i, _)| i).collect();
    let [i] = at[..] else {
        anyhow::bail!(
            "the game's {name}.shd has {} lines `{anchor}`, not one: the Landscaper's shadow shader is made by changing that line. \
             A game update may have changed the shader; please report it with the game's version",
            at.len()
        );
    };
    let indent = &lines[i][..lines[i].len() - lines[i].trim_start().len()];
    let mut out: Vec<String> = lines[..i].iter().map(|l| (*l).to_string()).collect();
    out.extend(with.iter().map(|w| if w.is_empty() || w.starts_with('#') { (*w).to_string() } else { format!("{indent}{w}") }));
    out.extend(lines[i + 1..].iter().map(|l| (*l).to_string()));
    Ok(out.join("\n") + "\n")
}

/// The first line of a made shader: where it comes from.
fn made_from(stock: &str) -> String {
    format!("// Made by the Landscaper from the game's {stock}.shd at run time (shared.rs, `shaders`): Beamdog's shader, changed.\n")
}

/// inc_lighting, the area's ambient and diffuse light multiplied by `lsAreaShade` (see [`shaders`]).
fn patch_lighting(stock: &str) -> Result<String> {
    let name = "inc_lighting";
    let s = replace_line(
        stock,
        name,
        "uniform vec3 lightAreaDiffuseDirection;",
        &[
            "uniform vec3 lightAreaDiffuseDirection;",
            "// The Landscaper's baked shade on the area's sun or moon, set by its tile shaders.",
            "highp vec3 lsAreaShade = vec3(1.0);",
            "// 1 on a baked object's material (its MTR's parameter): no light bounced off the ground, so in full sun it is lit as stock.",
            "uniform float lsNoBounce;",
        ],
    )?;
    let bounce = format!(
        "AmbientLight = (lightAreaAmbient + lightAreaDiffuse * ({:.2} * (1.0 - lsNoBounce) * (1.0 - normalize(mat3(m_view_inv) * vNormalThis).z))) * lsAreaShade;",
        BOUNCE / 2.0
    );
    let s = replace_line(
        &s,
        name,
        "AmbientLight = lightAreaAmbient;",
        &[
            "// The area's ambient light, and the sun's or moon's bounced off the ground onto steep ground (the Landscaper's shared.rs).",
            &bounce,
        ],
    )?;
    let s = replace_line(
        &s,
        name,
        "ComputeDiffuseLighting(lightAreaDiffuse, lightAreaDiffuseDirection, vNormalThis, 1.0, false);",
        &["ComputeDiffuseLighting(lightAreaDiffuse * lsAreaShade, lightAreaDiffuseDirection, vNormalThis, 1.0, false);"],
    )?;
    Ok(made_from(name) + &s)
}

/// How much of the area's sun or moon a vertical face takes back from the ground (half of it; none on flat ground). The game
/// lights ground turned from its fixed sun with the ambient light alone, a dim blue by day, so a cliff on that side came out near
/// black; real ones are lit by the sunlit ground below them.
pub const BOUNCE: f32 = 0.5;

/// Includes [`LIGHTING`] in place of the stock lighting, which `inc_standard` then skips.
fn include_lighting(text: &str, name: &str) -> Result<String> {
    let include = format!("#include \"{LIGHTING}\"");
    replace_line(text, name, "#include \"inc_standard\"", &[&include, "#include \"inc_standard\""])
}

/// Lit per vertex: `inc_standard` lights in the vertex shader and hands the fragment shader `VertexColor`.
const PER_VERTEX: &str = "#if LIGHTING == 1 && FRAGMENT_LIGHTING != 1 && FRAGMENT_NORMAL != 1";

/// vslit, passing the second texture coordinates on and, lit per vertex, the light without the area's (see [`shaders`]).
fn patch_vslit(stock: &str) -> Result<String> {
    let s = include_lighting(stock, "vslit")?;
    let s = replace_line(
        &s,
        "vslit",
        "#include \"inc_standard\"",
        &[
            "#include \"inc_standard\"",
            "",
            "attribute vec2 vTcIn1;",
            "attribute vec2 vTcIn2;",
            "varying vec2 vShadowUV;",
            "varying vec2 vLsBlend;",
            "varying vec3 vLsLocalLight;",
        ],
    )?;
    let s = replace_line(
        &s,
        "vslit",
        "ApplyStandardShader();",
        &[
            "ApplyStandardShader();",
            "vShadowUV = vTcIn1;",
            "vLsBlend = vTcIn2;",
            PER_VERTEX,
            "// The vertex lit again without the area's sun or moon: the fragment shader blends the two by the baked shade.",
            "vec4 lsLocal = COLOR_WHITE;",
            "lsAreaShade = vec3(0.0);",
            "ComputeLighting(lsLocal, vVertexNormal);",
            "vLsLocalLight = lsLocal.rgb;",
            "#else",
            "vLsLocalLight = vec3(0.0);",
            "#endif",
        ],
    )?;
    Ok(made_from("vslit") + &s)
}

/// fslit, its area light shaded by the baked shadow map (see [`shaders`]).
fn patch_fslit(stock: &str) -> Result<String> {
    let s = include_lighting(stock, "fslit")?;
    let s = replace_line(
        &s,
        "fslit",
        "#include \"inc_standard\"",
        &[
            "#include \"inc_standard\"",
            "",
            "uniform sampler2D texUnit7;",
            "uniform lowp int texture7Bound;",
            "varying vec2 vShadowUV;",
            "varying vec3 vLsLocalLight;",
            "uniform float lsChasm;",
        ],
    )?;
    let s = replace_line(
        &s,
        "fslit",
        "ApplyStandardShader();",
        &[
            "// The Landscaper's baked shade, on the area's sun or moon only (its shared.rs). In the light's colour space, so where",
            "// nothing else lights the ground the colour comes out the shadow map times the stock one.",
            "if (texture7Bound != 0)",
            "{",
            "    vec3 lsShade = ApplyColorSpace(texture2D(texUnit7, vShadowUV).rgb);",
            PER_VERTEX,
            "    // VertexColor is the light with the area's at full, vLsLocalLight without it; the second is never the brighter.",
            "    FragmentColor.rgb *= mix(vLsLocalLight, VertexColor.rgb, lsShade) / max(VertexColor.rgb, vec3(0.0001));",
            "#else",
            "    lsAreaShade = lsShade;",
            "#endif",
            "}",
            "ApplyStandardShader();",
            "#if FOG == 1",
            "// A chasm's depths (lsChasm: its walls, their fade in texture7, or its floor): the fog taken back off as they darken, so",
            "// they stay dark in a foggy area instead of filling with the fog's colour.",
            "if (lsChasm > 0.0)",
            "{",
            "    float lsDark = texture7Bound != 0 ? 1.0 - texture2D(texUnit7, vShadowUV).r : 1.0;",
            "    FragmentColor.rgb = max(FragmentColor.rgb - fogColor.rgb * GetFogAlpha(fFogFragCoord) * lsDark * lsChasm, vec3(0.0));",
            "}",
            "#endif",
        ],
    )?;
    Ok(made_from("fslit") + &s)
}

/// The tree placeables' shader, `ls_tr_fs` (generator/object_shade.rs): `ls_lm_fs` with its shade from the material parameter
/// `lsTreeShade` (the shade at a tree's foot and top, and their heights) by the height drawn, in place of the shadow map. Zero, as
/// the MTR leaves it, the tree is lit as stock. In the area's hak, as only an area with shaded trees uses it.
pub fn tree_shader() -> Result<String> {
    let fs = shaders()?.into_iter().find(|(n, _)| *n == "ls_lm_fs").map(|(_, t)| t).context("no ls_lm_fs")?;
    patch_tree(&fs)
}

/// `ls_lm_fs` (made by [`patch_fslit`]) as the tree shader (see [`tree_shader`]).
fn patch_tree(ls_lm_fs: &str) -> Result<String> {
    let s = replace_line(
        ls_lm_fs,
        "fslit",
        "uniform lowp int texture7Bound;",
        &["uniform lowp int texture7Bound;", "uniform vec4 lsTreeShade;"],
    )?;
    let s = replace_line(&s, "fslit", "if (texture7Bound != 0)", &["if (lsTreeShade.w > lsTreeShade.z)"])?;
    replace_line(
        &s,
        "fslit",
        "vec3 lsShade = ApplyColorSpace(texture2D(texUnit7, vShadowUV).rgb);",
        &[
            "// A tree placeable's shade, by the height drawn (area metres).",
            "highp float lsZ = (m_view_inv * vec4(vPosView, 1.0)).z;",
            "float lsT = clamp((lsZ - lsTreeShade.z) / (lsTreeShade.w - lsTreeShade.z), 0.0, 1.0);",
            "vec3 lsShade = ApplyColorSpace(vec3(mix(lsTreeShade.x, lsTreeShade.y, lsT)));",
        ],
    )
}

/// Lit per fragment: where a normal map can change the light. Lit per vertex (the game's Minimal setting) it can't, and isn't read.
const LIT_PER_FRAGMENT: &str = "#if LIGHTING == 1 && (FRAGMENT_LIGHTING == 1 || FRAGMENT_NORMAL == 1)";

/// The GLSL the tile shaders read normal maps with (after [`crate::triplanar::varied_glsl`]): `lsNmVaried`, `lsNmDecode` (a
/// DXT5nm texel, [`crate::normal_map::dds_normal`]: the tangent normal and 1 / its level's mean facing) and `lsTriNormal`: the ground's
/// world normal `n` tilted by normal map `t` drawn from three sides as colour `c` is (`q` the world position in repeats, `w` the
/// sides' weights; each side whiteout-blended, its x along the side's u and its y along its v), times 1 / the map's mean facing, so
/// the relief doesn't darken the ground (docs/DESIGN-normal-maps.md, the verdict). Left unnormalised after that, as the light
/// takes it.
fn normal_glsl() -> String {
    format!(
        "{}
vec4 lsNmDecode(vec4 t)
{{
    vec2 xy = vec2(t.a, t.g) * 2.0 - 1.0;
    return vec4(xy, sqrt(max(0.0, 1.0 - dot(xy, xy))), 1.0 / (1.0 - t.b / {:.1}));
}}
vec3 lsTriNormal(sampler2D c, sampler2D t, highp vec3 q, vec3 w, vec3 n, float cells)
{{
    vec3 o = vec3(0.0);
    float s = 0.0;
    vec4 d;
    if (w.x > 0.0)
    {{
        d = lsNmDecode(lsNmVaried(c, t, q.yz, cells));
        o += vec3(d.z * n.x, d.x + n.y, d.y + n.z) * w.x;
        s += d.w * w.x;
    }}
    if (w.y > 0.0)
    {{
        d = lsNmDecode(lsNmVaried(c, t, q.xz, cells));
        o += vec3(d.x + n.x, d.z * n.y, d.y + n.z) * w.y;
        s += d.w * w.y;
    }}
    if (w.z > 0.0)
    {{
        d = lsNmDecode(lsNmVaried(c, t, q.xy, cells));
        o += vec3(d.x + n.x, d.y + n.y, d.z * n.z) * w.z;
        s += d.w * w.z;
    }}
    return normalize(o) * s;
}}",
        crate::triplanar::varied_glsl_normal(),
        crate::normal_map::NORMAL_FACING_SCALE
    )
}

/// `ls_lm_fs` (made by [`patch_fslit`]) drawing its texture from three sides by the slope ([`crate::triplanar`]): after the stock
/// shader has read its inputs, the texture's colour is sampled again at the world position (from the view position and the
/// camera's inverse view matrix, as the game's own keyhole shader finds it) along x, along y and from above, weighted by the vertex
/// normal turned back into the world, and takes the place of the colour read at the mesh's texture coordinates. Lighting, the
/// shadow map and fog then go on as before. (The stock read is wasted; the specular light's colour, which the stock shader takes
/// from it, comes out of the same texture and differs only where the two readings do.)
fn patch_triplanar(ls_lm_fs: &str) -> Result<String> {
    use crate::triplanar::SHARPNESS;
    // (Metres a repeat: the material's lsMetres, the texture's own; paint::TEXTURE_METRES unless its catalog entry says more. Its
    // lsVary: hex cells to a repeat for a varied texture, 0 for a plain one; triplanar.rs, `varied`.)
    let pos = "highp vec3 lsP = lsWorld / lsMetres;";
    let weights = format!("vec3 lsW = pow(abs(lsN), vec3({:.1}));", f64::from(SHARPNESS));
    let varied = crate::triplanar::varied_glsl();
    let s = replace_line(
        ls_lm_fs,
        "fslit",
        "varying vec2 vShadowUV;",
        &[
            "varying vec2 vShadowUV;",
            "varying vec2 vLsBlend;",
            "uniform float lsMetres;",
            "uniform float lsVary;",
            "uniform sampler2D texUnit1;",
            "uniform lowp int texture1Bound;",
            &varied,
            &normal_glsl(),
        ],
    )?;
    let s = replace_line(
        &s,
        "fslit",
        "SetupStandardShaderInputs();",
        &[
            "SetupStandardShaderInputs();",
            "// The Landscaper's triplanar texture (its triplanar.rs): along x, along y and from above, by the slope.",
            "if (texture0Bound != 0)",
            "{",
            "    highp vec3 lsWorld = (m_view_inv * vec4(vPosView, 1.0)).xyz;",
            &format!("    {pos}"),
            "    // Blended by the ground's own slope from the mesh's tverts2 (each plus 2; triplanar::blend_normal), else the vertex normal.",
            "    vec3 lsN = normalize(mat3(m_view_inv) * vVertexNormal);",
            "    if (vLsBlend.x > 0.5)",
            "    {",
            "        vec2 lsB = vLsBlend - 2.0;",
            "        lsN = vec3(lsB, sqrt(max(0.0, 1.0 - dot(lsB, lsB))));",
            "    }",
            &format!("    {weights}"),
            "    lsW /= lsW.x + lsW.y + lsW.z;",
            "    vec4 lsTex = lsVaried(texUnit0, lsP.yz, lsVary) * lsW.x + lsVaried(texUnit0, lsP.xz, lsVary) * lsW.y",
            "        + lsVaried(texUnit0, lsP.xy, lsVary) * lsW.z;",
            "    if (lsVary > 0.0) lsTex.rgb *= lsVaryShade(lsWorld);",
            "    FragmentColor.rgb = ApplyColorSpace(lsTex.rgb);",
            LIT_PER_FRAGMENT,
            "    // Its normal map (texture1, the library's `ln_<id>`), drawn as the colour is.",
            "    if (texture1Bound != 0)",
            "        vFragmentNormal = lsTriNormal(texUnit0, texUnit1, lsP, lsW, normalize(mat3(m_view_inv) * vFragmentNormal), lsVary) * mat3(m_view_inv);",
            "#endif",
            "}",
        ],
    )?;
    Ok(s)
}

/// The texture units of a blended tile's paints, in order: 7 is the shadow map, 8 and 9 the score maps.
pub const BLEND_UNITS: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, 10];

/// The texture units a blended tile's normal maps go in, its relief slots: the units a material may bind (0 to 10: nwn-mdl-spec
/// engine/behaviour.md, E66; 11 to 15 are the game's own) that the shader of `n` paints (4 or 8) leaves free. Four for a tile of
/// up to 4 paints, all its paints'. In the 8-paint shader only the last two paints' units, free when the tile has fewer: 10 up to 7
/// paints, 6 up to 6 ([`relief_slots`] picks the paints).
pub fn relief_units(n: usize) -> &'static [usize] {
    if n > 4 { &[10, 6] } else { &[4, 5, 6, 9] }
}

/// Which of a blended tile's `paints` (most cover first) carry their normal map: (relief slot, paint) for those that have one
/// (`has`). Up to 4 paints, paint k's is in slot k. Past 4, the paints most cover first, as many as the free slots
/// ([`relief_units`]); a paint left out draws flat in that tile.
pub fn relief_slots(paints: usize, has: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    if paints <= 4 {
        return (0..paints).filter(|&k| has(k)).map(|k| (k, k)).collect();
    }
    (0..paints).filter(|&k| has(k)).take(8usize.saturating_sub(paints).min(2)).enumerate().collect()
}

/// Mip levels blurrier than its colour a paint's light and dark is read at, where they move a broken edge's scores: at full
/// detail the edge picked single bright texels (grass tips) and scattered them as flecks over its partner, where the bake's
/// 2 cm pixels averaged them away; two levels (texels 4 times as big) pick clumps and stones, drawn at full detail.
pub const BLEND_LUM_BIAS: f32 = 2.0;

/// A paint scoring this far under a point's best is taken as not showing there, and isn't read.
pub const BLEND_CUT: f32 = 0.6;

/// Taken off each side's weight (triplanar, of 1) before the three are summed back to 1: ground gentler than about 20 degrees
/// is read from above alone, a third of the reads, and steeper ground blends within a few per cent of `ls_tp_fs`.
pub const BLEND_SIDE_FLOOR: f32 = 0.02;

/// Sets a surface's shine from its colour, as `inc_standard` does once it has read texture0.
const BLEND_SHINE: &str = "    SetupSpecularity(FragmentColor.rgb * materialFrontDiffuse.rgb);";

/// `ls_lm_fs` drawing a tile of `n` paints (4 or 8): each paint's library texture triplanar and varied as `ls_tp_fs` draws one
/// ([`crate::triplanar`]), weighed as the bake's soft paint (soft.rs, `colour`) from the scores in the score maps (texture8,
/// texture9; the weight and, on a broken edge, its noise), the paint's own light and dark added on a broken edge. Its shine is
/// the blend's too, so it doesn't change where a tile's first paint does.
fn patch_blend(ls_lm_fs: &str, n: usize) -> Result<String> {
    use crate::generator::{SCORE_RANGE, TILE_METRES};
    use crate::triplanar::SHARPNESS;
    let varied = crate::triplanar::varied_glsl();
    let mut decl = vec![
        "varying vec2 vShadowUV;".to_string(),
        "varying vec2 vLsBlend;".to_string(),
        "uniform sampler2D texUnit8;".to_string(),
        "uniform sampler2D texUnit9;".to_string(),
        "uniform float lsTileX;".to_string(),
        "uniform float lsTileY;".to_string(),
        "uniform float lsMapN;".to_string(),
        "uniform float lsCount;".to_string(),
        "uniform float lsSoft;".to_string(),
        "uniform float lsTau;".to_string(),
        "uniform float lsLum;".to_string(),
    ];
    for &u in &BLEND_UNITS[1..n] {
        if u != 0 {
            decl.push(format!("uniform sampler2D texUnit{u};"));
        }
    }
    let relief = relief_units(n);
    for (j, &u) in relief.iter().enumerate() {
        if !BLEND_UNITS[..n].contains(&u) && u != 8 && u != 9 {
            decl.push(format!("uniform sampler2D texUnit{u};"));
        }
        // (The paint whose normal map the slot holds, plus 1: 0, as a material leaves it, is none.)
        decl.push(format!("uniform float lsR{j};"));
    }
    for k in 0..n {
        decl.push(format!("uniform float lsM{k};"));
        decl.push(format!("uniform float lsV{k};"));
        decl.push(format!("uniform float lsL{k};"));
    }
    decl.push(varied);
    decl.push(crate::triplanar::varied_glsl_lum(BLEND_LUM_BIAS));
    decl.push(normal_glsl());
    decl.push(format!(
        "// A paint's colour from the sides its weights name, and when `lum` its luminance {BLEND_LUM_BIAS} mip levels blurrier from the
// side it is drawn from most: what its light and dark weigh by. A side of weight 0 isn't read.
vec3 lsPaint(sampler2D t, highp vec3 p, vec3 w, float metres, float vary, bool lum, out float y)
{{
    highp vec3 q = p / metres;
    bool bz = lum && w.z >= max(w.x, w.y);
    bool bx = lum && !bz && w.x >= w.y;
    bool by = lum && !bz && !bx;
    float yx = 0.0, yy = 0.0, yz = 0.0;
    vec3 c = vec3(0.0);
    if (w.x > 0.0) c += lsVariedL(t, q.yz, vary, bx, yx) * w.x;
    if (w.y > 0.0) c += lsVariedL(t, q.xz, vary, by, yy) * w.y;
    if (w.z > 0.0) c += lsVariedL(t, q.xy, vary, bz, yz) * w.z;
    y = bz ? yz : (bx ? yx : yy);
    if (vary > 0.0)
    {{
        float sh = lsVaryShade(p);
        c *= sh;
        y *= sh;
    }}
    return c;
}}"
    ));
    let decl: Vec<&str> = decl.iter().map(String::as_str).collect();
    let s = replace_line(ls_lm_fs, "fslit", "varying vec2 vShadowUV;", &decl)?;
    let [lo, hi] = SCORE_RANGE;
    let mut body = vec![
        "SetupStandardShaderInputs();".to_string(),
        "// The Landscaper's blended ground (an area's `ground`: blended): its paints' library textures, weighed by the score maps.".into(),
        "if (texture0Bound != 0)".into(),
        "{".into(),
        "    highp vec3 lsWorld = (m_view_inv * vec4(vPosView, 1.0)).xyz;".into(),
        "    vec3 lsN = normalize(mat3(m_view_inv) * vVertexNormal);".into(),
        "    if (vLsBlend.x > 0.5)".into(),
        "    {".into(),
        "        vec2 lsB = vLsBlend - 2.0;".into(),
        "        lsN = vec3(lsB, sqrt(max(0.0, 1.0 - dot(lsB, lsB))));".into(),
        "    }".into(),
        format!("    vec3 lsW = pow(abs(lsN), vec3({:.1}));", f64::from(SHARPNESS)),
        "    lsW /= lsW.x + lsW.y + lsW.z;".into(),
        format!("    lsW = max(lsW - {BLEND_SIDE_FLOOR:.2}, 0.0);"),
        "    lsW /= lsW.x + lsW.y + lsW.z;".into(),
        format!(
            "    highp vec2 lsUV = (lsWorld.xy - vec2(lsTileX, lsTileY)) / {TILE_METRES:.1} * ((lsMapN - 1.0) / lsMapN) + 0.5 / lsMapN;"
        ),
        format!("    vec4 lsSa = texture2D(texUnit8, lsUV) * {:.4} + {:.4};", hi - lo, lo),
        "    // The ground's normal, and the paints' normals weighed in as their colours are (each paint's tilted by its normal map".into(),
        "    // when a relief slot holds it: relief_units).".into(),
        "    vec3 lsNw = normalize(mat3(m_view_inv) * vFragmentNormal);".into(),
        "    vec3 lsNo = vec3(0.0);".into(),
        format!("    bool lsRelief = {};", (0..relief.len()).map(|j| format!("lsR{j} > 0.5")).collect::<Vec<_>>().join(" || ")),
    ];
    if n > 4 {
        body.push(format!("    vec4 lsSb = texture2D(texUnit9, lsUV) * {:.4} + {:.4};", hi - lo, lo));
    }
    // The scores: an array the loops below index.
    body.push(format!("    float lsS[{n}];"));
    let ch = ["x", "y", "z", "w"];
    for k in 0..n {
        let v = if k < 4 { "lsSa" } else { "lsSb" };
        body.push(format!("    lsS[{k}] = {k}.0 < lsCount ? {v}.{} : -10.0;", ch[k % 4]));
    }
    body.extend(
        [
            "    // Partners: the heaviest's is the second, everyone else's the heaviest; their light and dark move a broken edge's score.",
            "    float lsS1 = -20.0, lsS2 = -20.0, lsMf = 0.0, lsMs = 0.0, lsFirst = -1.0;",
        ]
        .map(str::to_string),
    );
    for k in 0..n {
        body.push(format!("    if (lsS[{k}] > lsS1) {{ lsS2 = lsS1; lsMs = lsMf; lsS1 = lsS[{k}]; lsMf = lsL{k}; lsFirst = {k}.0; }}"));
        body.push(format!("    else if (lsS[{k}] > lsS2) {{ lsS2 = lsS[{k}]; lsMs = lsL{k}; }}"));
    }
    // (A paint that can't show isn't read: on a soft edge one weighing nothing, else one far under the best. Where only one paint
    // can show, light and dark change nothing.)
    let read = |s: &str| format!("(lsSoft > 0.5 ? {s} > 0.0 : {s} > lsS1 - {BLEND_CUT:.2})");
    body.push("    float lsNear = 0.0;".into());
    body.push(format!("    for (int i = 0; i < {n}; i++) lsNear += {} ? 1.0 : 0.0;", read("lsS[i]")));
    body.push("    bool lsWant = lsLum > 0.0 && lsNear > 1.5;".into());
    // Each paint read is weighed in at once (on a broken or crisp edge a running softmax: the colours seen so far rescaled
    // whenever a higher score comes), so no paint's colour is kept: a smaller shader.
    body.extend(["    vec3 lsOut = vec3(0.0);", "    float lsTotal = 0.0, lsTop = -10000.0, lsY = 0.0;"].map(str::to_string));
    for (k, u) in BLEND_UNITS[..n].iter().enumerate() {
        body.extend([
            format!("    if {}", read(&format!("lsS[{k}]"))),
            "    {".into(),
            format!("        vec3 c = lsPaint(texUnit{u}, lsWorld, lsW, lsM{k}, lsV{k}, lsWant, lsY);"),
            "        vec3 nm = lsNw;".into(),
            LIT_PER_FRAGMENT.into(),
            "        if (lsRelief)".into(),
            "        {".into(),
        ]);
        // (Up to 4 paints, paint k's normal map is in slot k: one read to choose from, not four.)
        // (Past 4 paints a slot is the unit of a later paint, so it can't hold paint k's when paint k's own unit is that or later.)
        for (j, &r) in relief.iter().enumerate().filter(|&(j, r)| if n > 4 { !BLEND_UNITS[..=k].contains(r) } else { j == k }) {
            body.push(format!(
                "            {}if (abs(lsR{j} - {}.0) < 0.5) nm = lsTriNormal(texUnit{u}, texUnit{r}, lsWorld / lsM{k}, lsW, lsNw, lsV{k});",
                if j == 0 || n <= 4 { "" } else { "else " },
                k + 1
            ));
        }
        body.extend([
            "        }".into(),
            "#endif".into(),
            format!("        float t = lsS[{k}];"),
            "        if (lsSoft > 0.5)".into(),
            "        {".into(),
            "            lsOut += c * t;".into(),
            "            lsNo += nm * t;".into(),
            "            lsTotal += t;".into(),
            "        }".into(),
            "        else".into(),
            "        {".into(),
            "            if (lsWant)".into(),
            "            {".into(),
            format!("                float other = lsFirst == {k}.0 ? lsMs : lsMf;"),
            format!(
                "                t += lsLum * (lsY - lsL{k}) * clamp((other - lsL{k}) / {:.4}, -1.0, 1.0);",
                crate::generator::LUM_CONTRAST
            ),
            "            }".into(),
            "            float top = max(lsTop, t);".into(),
            "            float r = exp((lsTop - top) / lsTau);".into(),
            "            float e = exp((t - top) / lsTau);".into(),
            "            lsOut = lsOut * r + c * e;".into(),
            "            lsNo = lsNo * r + nm * e;".into(),
            "            lsTotal = lsTotal * r + e;".into(),
            "            lsTop = top;".into(),
            "        }".into(),
            "    }".into(),
        ]);
    }
    body.extend(
        [
            "    FragmentColor.rgb = ApplyColorSpace(lsOut / max(lsTotal, 1e-6));",
            LIT_PER_FRAGMENT,
            "    // Its shine again, from the blend: the stock read took it from texture0 alone, another paint on the next tile, and the",
            "    // tiles' sides showed as straight lines at a slant.",
            BLEND_SHINE,
            "    if (lsRelief) vFragmentNormal = (lsNo / max(lsTotal, 1e-6)) * mat3(m_view_inv);",
            "#endif",
            "}",
        ]
        .map(str::to_string),
    );
    let body: Vec<&str> = body.iter().map(String::as_str).collect();
    let s = replace_line(&s, "fslit", "SetupStandardShaderInputs();", &body)?;
    Ok(s)
}

/// The fade past the area's edge (m): from, to, where the area doesn't choose its own (crate::export_settings::EDGE_FADE). The
/// edge scenery reaches 50 m, as far as the client's scene covers.
pub const FADE: [f32; 2] = crate::export_settings::EDGE_FADE;

/// The fade material's parameters for an area `w` by `h` m whose sides (west, east, south, north) fade over `sides`: its size,
/// and each side's from and to ([`patch_fade`]).
pub fn fade_params([w, h]: [f32; 2], sides: [[f32; 2]; 4]) -> String {
    let four = |k: usize| sides.map(|s| format!("{:.1}", s[k])).join(" ");
    format!(
        "parameter float lsAreaW {w:.1}\nparameter float lsAreaH {h:.1}\nparameter float lsFadeFrom {}\nparameter float lsFadeTo {}\n",
        four(0),
        four(1)
    )
}

/// `ls_lm_fs` (made by [`patch_fslit`]) fading to the fog colour past the area's edge, from each side's first distance to its
/// second (`lsFadeFrom`, `lsFadeTo`: west, east, south, north), measured from the nearest point of the area (its size from the
/// material's `lsAreaW` and `lsAreaH`): the edge scenery's end meets the background instead of stopping. Each side's distance
/// is put on [`FADE`]'s scale, so beyond a corner the two sides' fades blend. `top`: also fading out when seen edge-on (a tree card lying flat over
/// the crown, which from the side reads as a brim).
fn patch_fade(ls_lm_fs: &str, top: bool) -> Result<String> {
    let s = replace_line(
        ls_lm_fs,
        "fslit",
        "varying vec3 vLsLocalLight;",
        &[
            "varying vec3 vLsLocalLight;",
            "uniform float lsAreaW;",
            "uniform float lsAreaH;",
            "uniform vec4 lsFadeFrom;",
            "uniform vec4 lsFadeTo;",
        ],
    )?;
    let [from, to] = FADE;
    let mut with = vec![
        "// The Landscaper's edge scenery (its overhang.rs): towards the fog colour past the area's edge.".to_string(),
        "{".to_string(),
        "    highp vec3 lsWP = (m_view_inv * vec4(vPosView, 1.0)).xyz;".to_string(),
        "    highp vec4 lsD = max(vec4(-lsWP.x, lsWP.x - lsAreaW, -lsWP.y, lsWP.y - lsAreaH), vec4(0.0));".to_string(),
        "    highp vec4 lsF = max(lsFadeFrom, vec4(0.1));".to_string(),
        "    highp vec4 lsT = max(lsFadeTo, lsF + vec4(0.1));".to_string(),
        format!(
            "    highp vec4 lsK = mix(lsD * {from:.1} / lsF, {from:.1} + (lsD - lsF) * {:.1} / (lsT - lsF), step(lsF, lsD));",
            to - from
        ),
        "    highp vec2 lsOut = vec2(max(lsK.x, lsK.y), max(lsK.z, lsK.w));".to_string(),
        format!("    FragmentColor.rgb = mix(FragmentColor.rgb, fogColor.rgb, smoothstep({from:.1}, {to:.1}, length(lsOut)));"),
        "}".to_string(),
    ];
    if top {
        with.extend(
            [
                "// Seen from the side, the top card shows only from about 25 degrees down, fully from 45.",
                "FragmentColor.a *= smoothstep(0.42, 0.70, abs(dot(normalize(vVertexNormal), normalize(-vPosView))));",
                "if (FragmentColor.a < 0.04) discard;",
            ]
            .map(str::to_string),
        );
    }
    with.push("gl_FragColor = FragmentColor;".to_string());
    let with: Vec<&str> = with.iter().map(String::as_str).collect();
    replace_line(&s, "fslit", "gl_FragColor = FragmentColor;", &with)
}

/// Falling water's vertex shader, `ls_fl_vs`: `ls_lm_vs` with its texture coordinates moved down by the game's clock, at the
/// material's `lsFlow` repeats a second. The clock is the time of day in milliseconds, taken a minute at a time, so a float keeps
/// its precision all day.
pub fn flow_shader() -> Result<String> {
    let game = crate::models::game()?;
    let stock = game.resman.get_named("vslit", ResType::SHD).map_err(|e| anyhow::anyhow!("the game's vslit.shd: {e}"))?;
    let s = patch_vslit(&String::from_utf8_lossy(&stock))?;
    let s = replace_line(&s, "vslit", "attribute vec2 vTcIn2;", &["attribute vec2 vTcIn2;", "uniform float lsFlow;"])?;
    replace_line(
        &s,
        "vslit",
        "vLsBlend = vTcIn2;",
        &[
            "vLsBlend = vTcIn2;",
            "// The Landscaper's falling water (its generator/falls.rs): the texture runs down.",
            "{",
            "    int lsMs = worldtimerTimeOfDay - (worldtimerTimeOfDay / 60000) * 60000;",
            "    vVertexTexCoords.y += float(lsMs) * 0.001 * lsFlow;",
            "}",
        ],
    )
}

/// Smooth value noise (one line: a macro can't run on in every GLSL).
const LS_NOISE: &str = "#define LS_N(p) mix(mix(LS_H(floor(p)), LS_H(floor(p) + vec2(1.0, 0.0)), smoothstep(0.0, 1.0, fract(p).x)), \
    mix(LS_H(floor(p) + vec2(0.0, 1.0)), LS_H(floor(p) + vec2(1.0, 1.0)), smoothstep(0.0, 1.0, fract(p).x)), smoothstep(0.0, 1.0, fract(p).y))";

/// Falling water's fragment shader, `ls_flf_fs`: `ls_lm_fs` with foam where the water leaves an edge and where it lands, on a
/// ledge or the water below (the mesh's second texture coordinates: metres from the nearest edge it leaves, -20 and less over
/// the upper water, and to the nearest landing; generator/falls.rs). The foam is noise moving with the texture (two layers,
/// one against the other, so it churns), more of it near a landing.
pub fn flow_fs() -> Result<String> {
    let game = crate::models::game()?;
    let stock = game.resman.get_named("fslit", ResType::SHD).map_err(|e| anyhow::anyhow!("the game's fslit.shd: {e}"))?;
    let fs = patch_fslit(&String::from_utf8_lossy(&stock))?;
    replace_line(
        &fs,
        "fslit",
        "gl_FragColor = FragmentColor;",
        &[
            "// The Landscaper's falling water (its generator/falls.rs): churning foam at its edges and landings.",
            "#define LS_H(p) fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453)",
            LS_NOISE,
            "{",
            "    highp vec2 lsT = vVertexTexCoords;",
            "    float lsNoise = 0.6 * LS_N(vec2(lsT.x * 24.0, lsT.y * 7.0)) + 0.4 * LS_N(vec2(lsT.x * 45.0 + 5.3, 3.1 - lsT.y * 5.0));",
            "    float lsLip = smoothstep(-0.5, 0.05, vShadowUV.x) * (1.0 - smoothstep(0.2, 1.3, vShadowUV.x));",
            "    // (how high the foam climbs varies across the fall, so its top is no even line)",
            "    float lsReach = 0.45 + 1.1 * LS_N(vec2(lsT.x * 7.0, 1.7));",
            "    float lsFoot = 1.0 - smoothstep(0.0, 1.6 * lsReach, abs(vShadowUV.y));",
            "    float lsCover = max(lsLip * 0.12, lsFoot * 0.9);",
            "    float lsFoam = smoothstep(0.75 - lsCover, 1.3 - lsCover, lsNoise);",
            "    float lsBright = max(max(FragmentColor.r, FragmentColor.g), FragmentColor.b);",
            "    FragmentColor.rgb = mix(FragmentColor.rgb, vec3(min(1.0, lsBright * 1.25)), lsFoam * 0.9);",
            "    // (thinner seen edge on, and from afar, where the streaks blur into one pale sheet)",
            "    float lsFace = abs(dot(normalize(vVertexNormal), normalize(-vPosView)));",
            "    float lsFar = mix(1.0, 0.85, smoothstep(10.0, 30.0, length(vPosView)));",
            "    FragmentColor.a = min(1.0, FragmentColor.a * lsFar * mix(0.55, 0.95, smoothstep(0.15, 0.7, lsFace)) + lsFoam * 0.45 * smoothstep(0.05, 0.4, FragmentColor.a));",
            "    // (none over the upper water and the shelf: it comes in over the brink raggedly, glassy at first, so its top is no",
            "    // straight edge and no flat bar)",
            "    float lsTop = smoothstep(-0.3 - 0.3 * LS_N(vec2(lsT.x * 13.0, 3.7)), 0.2 + 0.4 * LS_N(vec2(lsT.x * 5.0, 8.3)) + 0.6 * LS_N(vec2(lsT.x * 1.5, 6.1)), vShadowUV.x);",
            "    // (glassy where it curls over the brink, a little brighter there as it catches the light)",
            "    float lsCurl = (1.0 - smoothstep(0.0, 0.6, abs(vShadowUV.x - 0.1))) * lsTop;",
            "    FragmentColor.rgb = mix(FragmentColor.rgb, vec3(min(1.0, lsBright * 1.12)), lsCurl * 0.35);",
            "    FragmentColor.a *= lsTop * (0.6 + 0.4 * smoothstep(0.2, 1.4, vShadowUV.x));",
            "    // (and it thins out raggedly into the splash where it lands, so its foot is no straight line)",
            "    // (to nothing: any edge left there showed as a pale strip on the ground)",
            "    FragmentColor.a *= smoothstep(0.0, 0.25 + 0.5 * LS_N(vec2(lsT.x * 9.0, 5.1)), vShadowUV.y);",
            "    if (FragmentColor.a < 0.01) discard;",
            "}",
            "gl_FragColor = FragmentColor;",
        ],
    )
}

/// `landscaper shaders <out>`: writes the shared hak's shaders as [`shaders`] and the flow shaders make them, to compare them with what a release had.
#[expect(clippy::disallowed_macros, reason = "the command's output: the files it wrote")]
pub fn write_shaders(out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let flow = [(crate::generator::falls::FLOW_VS, flow_shader()?), (crate::generator::falls::FLOW_FS, flow_fs()?)];
    for (name, text) in shaders()?.into_iter().chain(flow) {
        let path = out.join(format!("{name}.shd"));
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        println!("{}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_texture_named_as_one_drawn_here_is_caught() {
        for id in ["wMurky", "wstagnant", "wdark", "black", "chasmFade", "fallw"] {
            assert!(drawn_clash([id]).unwrap().is_some(), "{id}");
        }
        assert!(drawn_clash(["grassMedium", "wdarker", "murky"]).unwrap().is_none());
        let starter: serde_json::Value = serde_json::from_str(include_str!("starter_textures.json")).unwrap();
        let ids = starter["textures"].as_array().unwrap().iter().filter_map(|t| t["id"].as_str());
        assert_eq!(drawn_clash(ids).unwrap(), None);
    }

    #[test]
    fn each_hak_folder_is_current_by_its_own_stamp() {
        let root = std::env::temp_dir().join(format!("landscaper-shared-stamp-{}", std::process::id()));
        let (a, b, old) = (root.join("a"), root.join("b"), root.join("old"));
        for d in [&a, &b, &old] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join(format!("{HAK}.hak")), b"HAK ").unwrap();
        }
        std::fs::write(stamp_path(&a), "1").unwrap();
        std::fs::write(stamp_path(&b), "1").unwrap();
        // (The library changed and only `a` was built again: `b` is behind.)
        std::fs::write(stamp_path(&a), "2").unwrap();
        assert!(built_from(&a, "2"));
        assert!(!built_from(&b, "2"), "another folder's build doesn't make this one current");
        // (An install from before stamps were per hak: the hak, no stamp beside it.)
        assert!(!built_from(&old, "2"));
        assert!(!built_from(&root.join("none"), "2"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_switch_that_changes_what_the_hak_holds_changes_its_stamp() {
        // (LS_FALL_DEBUG_BAR draws falling water's texture as a bar: the hak must be built again for it, and again without it)
        let (plain, bar) = (made_hash(&pictures(false).unwrap()), made_hash(&pictures(true).unwrap()));
        assert_ne!(plain, bar);
        assert_eq!(plain, made_hash(&pictures(false).unwrap()), "the same switches, the same stamp");
    }

    /// The code lines of a shader: no comments or blank lines, spaces at the ends trimmed.
    fn code(text: &str) -> Vec<String> {
        text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).map(str::to_string).collect()
    }

    /// Made-up stand-ins for the stock shaders: other lines around the ones the patches look for (the `inc_standard` include,
    /// `SetupStandardShaderInputs();`, `ApplyStandardShader();`, the area's light in the lighting), indented as the game's are.
    const VSLIT: &str = "#define MADE_UP 1\n#include \"inc_standard\"\n\nvoid main ()\n{\n    Before();\n    ApplyStandardShader();\n}\n";
    const FSLIT: &str = "#define MADE_UP 2\n#define FOG 1\n#include \"inc_standard\"\n\nvoid main ()\n{\n    Before();\n    \
        SetupStandardShaderInputs();\n    ApplyStandardShader();\n    gl_FragColor = FragmentColor;\n}\n";
    const LIGHTING_STOCK: &str = "#ifndef INC_LIGHTING\nuniform vec3 lightAreaAmbient;\nuniform vec3 lightAreaDiffuse;\n\
        uniform vec3 lightAreaDiffuseDirection;\nvoid ComputeLighting(inout vec4 ColorIO, vec3 vNormalThis)\n{\n    \
        AmbientLight = lightAreaAmbient;\n\tComputeDiffuseLighting(lightAreaDiffuse, lightAreaDiffuseDirection, vNormalThis, 1.0, \
        false);\n    for (int i = 0; i < numLights; i++) {}\n}\n";

    #[test]
    fn the_lighting_shades_the_area_s_light_and_not_the_others() {
        let lighting = patch_lighting(LIGHTING_STOCK).unwrap();
        let want = [
            "#ifndef INC_LIGHTING",
            "uniform vec3 lightAreaAmbient;",
            "uniform vec3 lightAreaDiffuse;",
            "uniform vec3 lightAreaDiffuseDirection;",
            "highp vec3 lsAreaShade = vec3(1.0);",
            "uniform float lsNoBounce;",
            "void ComputeLighting(inout vec4 ColorIO, vec3 vNormalThis)",
            "{",
            "AmbientLight = (lightAreaAmbient + lightAreaDiffuse * (0.25 * (1.0 - lsNoBounce) * (1.0 - normalize(mat3(m_view_inv) * vNormalThis).z))) \
             * lsAreaShade;",
            "ComputeDiffuseLighting(lightAreaDiffuse * lsAreaShade, lightAreaDiffuseDirection, vNormalThis, 1.0, false);",
            "for (int i = 0; i < numLights; i++) {}",
            "}",
        ];
        assert_eq!(code(&lighting), want);
        assert!(lighting.contains("\n\tComputeDiffuseLighting(lightAreaDiffuse * lsAreaShade,"), "the indent is kept");
    }

    #[test]
    fn the_shadow_shaders_shade_the_area_light_and_keep_the_rest() {
        let vs = [
            "#define MADE_UP 1",
            "#include \"ls_lighting\"",
            "#include \"inc_standard\"",
            "attribute vec2 vTcIn1;",
            "attribute vec2 vTcIn2;",
            "varying vec2 vShadowUV;",
            "varying vec2 vLsBlend;",
            "varying vec3 vLsLocalLight;",
            "void main ()",
            "{",
            "Before();",
            "ApplyStandardShader();",
            "vShadowUV = vTcIn1;",
            "vLsBlend = vTcIn2;",
            PER_VERTEX,
            "vec4 lsLocal = COLOR_WHITE;",
            "lsAreaShade = vec3(0.0);",
            "ComputeLighting(lsLocal, vVertexNormal);",
            "vLsLocalLight = lsLocal.rgb;",
            "#else",
            "vLsLocalLight = vec3(0.0);",
            "#endif",
            "}",
        ];
        assert_eq!(code(&patch_vslit(VSLIT).unwrap()), vs);
        let fs = [
            "#define MADE_UP 2",
            "#define FOG 1",
            "#include \"ls_lighting\"",
            "#include \"inc_standard\"",
            "uniform sampler2D texUnit7;",
            "uniform lowp int texture7Bound;",
            "varying vec2 vShadowUV;",
            "varying vec3 vLsLocalLight;",
            "uniform float lsChasm;",
            "void main ()",
            "{",
            "Before();",
            "SetupStandardShaderInputs();",
            "if (texture7Bound != 0)",
            "{",
            "vec3 lsShade = ApplyColorSpace(texture2D(texUnit7, vShadowUV).rgb);",
            PER_VERTEX,
            "FragmentColor.rgb *= mix(vLsLocalLight, VertexColor.rgb, lsShade) / max(VertexColor.rgb, vec3(0.0001));",
            "#else",
            "lsAreaShade = lsShade;",
            "#endif",
            "}",
            "ApplyStandardShader();",
            "#if FOG == 1",
            "if (lsChasm > 0.0)",
            "{",
            "float lsDark = texture7Bound != 0 ? 1.0 - texture2D(texUnit7, vShadowUV).r : 1.0;",
            "FragmentColor.rgb = max(FragmentColor.rgb - fogColor.rgb * GetFogAlpha(fFogFragCoord) * lsDark * lsChasm, vec3(0.0));",
            "}",
            "#endif",
            "gl_FragColor = FragmentColor;",
            "}",
        ];
        assert_eq!(code(&patch_fslit(FSLIT).unwrap()), fs);
        assert!(patch_fslit(FSLIT).unwrap().contains("\n    ApplyStandardShader();\n"), "the indent is kept");
        assert!(patch_fslit(FSLIT).unwrap().contains("\n#else\n"), "preprocessor lines are not indented");
    }

    #[test]
    fn the_triplanar_shader_replaces_the_texture_after_the_stock_read_and_before_the_light() {
        let tp = patch_triplanar(&patch_fslit(FSLIT).unwrap()).unwrap();
        let lines = code(&tp);
        let at = |l: &str| lines.iter().position(|x| x == l).unwrap_or_else(|| panic!("no `{l}` in\n{tp}"));
        let read = at("SetupStandardShaderInputs();");
        let replaced = at("FragmentColor.rgb = ApplyColorSpace(lsTex.rgb);");
        assert!(read < replaced && replaced < at("lsAreaShade = lsShade;") && replaced < at("ApplyStandardShader();"));
        // The projections and weights triplanar.rs has: a repeat every lsMetres (the material's, the texture's own metres), along
        // x (y, z), along y (x, z), from above (x, y), power 4.
        assert!(tp.contains("uniform float lsMetres;") && tp.contains("lsWorld / lsMetres;") && tp.contains("vec3(4.0)"), "{tp}");
        assert!(tp.contains("texUnit0, lsP.yz, lsVary) * lsW.x") && tp.contains("texUnit0, lsP.xz, lsVary) * lsW.y"));
        assert!(tp.contains("lsP.xy, lsVary) * lsW.z") && tp.contains("lsTex.rgb *= lsVaryShade(lsWorld);"), "{tp}");
        // A varied texture's cells and shade, as triplanar.rs has them (the bake's).
        assert!(tp.contains("uniform float lsVary;") && tp.contains(&crate::triplanar::varied_glsl()), "{tp}");
        // Blended by the mesh's tverts2 where it has them, else by the vertex normal.
        assert!(lines.contains(&"varying vec2 vLsBlend;".to_string()) && tp.contains("if (vLsBlend.x > 0.5)"), "{tp}");
    }

    #[test]
    fn the_moss_shader_lays_moss_over_the_texture_before_the_light() {
        let ms = patch_moss(&patch_fslit(FSLIT).unwrap()).unwrap();
        let lines = code(&ms);
        let at = |l: &str| lines.iter().position(|x| x == l).unwrap_or_else(|| panic!("no `{l}` in\n{ms}"));
        // (Less than 0 is an iron fence's rust.)
        let grown = at("if (texture1Bound != 0 && vShadowUV.y != 0.0)");
        assert!(ms.contains("vShadowUV.y > 0.0 ? lsMoss"), "{ms}");
        assert!(at("SetupStandardShaderInputs();") < grown && grown < at("ApplyStandardShader();"));
        // As bright as the wall is set, then the soil on the stone, then the moss.
        let tone = at("FragmentColor.rgb *= ApplyColorSpace(vec3(1.0 + lsTone));");
        let soil = at("FragmentColor.rgb *= ApplyColorSpace(mix(vec3(1.0), vec3(0.52, 0.39, 0.27), clamp(lsSoil, 0.0, 1.0)));");
        assert!(at("SetupStandardShaderInputs();") < tone && tone < soil && soil < grown);
        assert_eq!(ms.matches("uniform sampler2D texUnit1;").count(), 1);
    }

    #[test]
    fn the_blend_shader_weighs_light_and_dark_from_the_blurred_texture() {
        let fs = patch_fslit(FSLIT).unwrap();
        for n in [4, 8] {
            let bl = patch_blend(&fs, n).unwrap();
            let lines = code(&bl);
            let at = |l: &str| lines.iter().position(|x| x == l).unwrap_or_else(|| panic!("no `{l}` in\n{bl}"));
            assert!(at("SetupStandardShaderInputs();") < at("FragmentColor.rgb = ApplyColorSpace(lsOut / max(lsTotal, 1e-6));"));
            // Each paint drawn sharp, its light and dark read two levels blurrier in the same pass, the same cells (triplanar.rs).
            assert!(bl.contains(&crate::triplanar::varied_glsl()) && bl.contains(&crate::triplanar::varied_glsl_lum(BLEND_LUM_BIAS)));
            for (k, u) in BLEND_UNITS[..n].iter().enumerate() {
                assert!(bl.contains(&format!("vec3 c = lsPaint(texUnit{u}, lsWorld, lsW, lsM{k}, lsV{k}, lsWant, lsY);")), "{bl}");
                assert!(bl.contains(&format!("if (lsSoft > 0.5 ? lsS[{k}] > 0.0 : lsS[{k}] > lsS1 - {BLEND_CUT:.2})")), "{bl}");
            }
            // Light and dark are read only where two paints or more can show; a side of weight 0 isn't read.
            assert!(bl.contains("bool lsWant = lsLum > 0.0 && lsNear > 1.5;") && bl.contains("if (w.z > 0.0) c += lsVariedL("), "{bl}");
            assert!(bl.contains("t += lsLum * (lsY - lsL0) * clamp((other - lsL0) / "), "{bl}");
            assert!(!bl.contains("dot(c, vec3(0.3, 0.59, 0.11)) / "), "never the sharp colour's luminance: it picks single texels");
            // Units: 0 is stock's; 7 the shadow map; 8 and 9 the score maps; the eighth paint in 10.
            assert_eq!(bl.contains("uniform sampler2D texUnit10;"), n == 8);
            assert!(
                !bl.contains("uniform sampler2D texUnit0;") && !bl.contains("uniform sampler2D texUnit7;\nuniform sampler2D texUnit7;")
            );
        }
    }

    #[test]
    fn each_side_of_the_edge_fades_over_its_own_distances() {
        assert_eq!(
            fade_params([130.0, 120.0], [[25.0, 50.0], [25.0, 50.0], [25.0, 50.0], [43.0, 50.0]]),
            "parameter float lsAreaW 130.0\nparameter float lsAreaH 120.0\nparameter float lsFadeFrom 25.0 25.0 25.0 43.0\n\
             parameter float lsFadeTo 50.0 50.0 50.0 50.0\n"
        );
        let fd = patch_fade(&patch_fslit(FSLIT).unwrap(), false).unwrap();
        assert!(fd.contains("uniform vec4 lsFadeFrom;") && fd.contains("uniform vec4 lsFadeTo;"), "{fd}");
        // The shader's sum on the CPU: a side's distance on the default's scale, so 25 to 50 leaves it as it was.
        let scaled = |d: f32, [f, t]: [f32; 2]| if d < f { d * 25.0 / f } else { 25.0 + (d - f) * 25.0 / (t - f) };
        assert_eq!([0.0, 10.0, 25.0, 40.0, 50.0].map(|d| scaled(d, [25.0, 50.0])), [0.0, 10.0, 25.0, 40.0, 50.0]);
        assert_eq!([43.0, 46.5, 50.0].map(|d| scaled(d, [43.0, 50.0])), [25.0, 37.5, 50.0]);
        assert!(fd.contains("highp vec4 lsK = mix(lsD * 25.0 / lsF, 25.0 + (lsD - lsF) * 25.0 / (lsT - lsF), step(lsF, lsD));"), "{fd}");
    }

    #[test]
    fn a_blended_tile_shines_by_the_ground_it_draws_not_by_its_first_paint() {
        let fs = patch_fslit(FSLIT).unwrap();
        for n in [4, 8] {
            let blend = patch_blend(&fs, n).unwrap();
            for s in [patch_fade(&blend, false).unwrap(), blend] {
                let lines = code(&s);
                let at = |l: &str| lines.iter().position(|x| x == l).unwrap_or_else(|| panic!("no `{l}` in\n{s}"));
                let shine = at("SetupSpecularity(FragmentColor.rgb * materialFrontDiffuse.rgb);");
                assert!(at("FragmentColor.rgb = ApplyColorSpace(lsOut / max(lsTotal, 1e-6));") < shine, "{s}");
                assert!(shine < at("ApplyStandardShader();"), "{s}");
                // Lit per vertex, the game has no shine to set.
                assert_eq!(lines[shine - 1], LIT_PER_FRAGMENT);
            }
        }
    }

    #[test]
    #[ignore = "needs the game's files: NWN_ROOT=<the game> cargo test -- --ignored"]
    fn the_game_sets_a_surface_s_shine_as_the_blended_ground_sets_it_again() {
        let game = crate::models::game().unwrap();
        let stock = game.resman.get_named("inc_standard", ResType::SHD).unwrap();
        assert_eq!(String::from_utf8_lossy(&stock).matches(BLEND_SHINE.trim()).count(), 1);
    }

    #[test]
    fn the_tile_shaders_read_normal_maps_lit_per_fragment_only_and_keep_the_ground_as_bright() {
        let fs = patch_fslit(FSLIT).unwrap();
        // A library texture alone: its normal map in texture1, read once the colour is, only where a material binds one.
        let tp = patch_triplanar(&fs).unwrap();
        let lines = code(&tp);
        let at = |l: &str| lines.iter().position(|x| x == l).unwrap_or_else(|| panic!("no `{l}` in\n{tp}"));
        let read = at(
            "vFragmentNormal = lsTriNormal(texUnit0, texUnit1, lsP, lsW, normalize(mat3(m_view_inv) * vFragmentNormal), lsVary) * mat3(m_view_inv);",
        );
        assert_eq!(lines[read - 2..read], [LIT_PER_FRAGMENT, "if (texture1Bound != 0)"]);
        assert!(
            lines[read + 1] == "#endif"
                && at("FragmentColor.rgb = ApplyColorSpace(lsTex.rgb);") < read
                && read < at("ApplyStandardShader();")
        );
        // DXT5nm: x in alpha, y in green, and 1 / the level's mean facing from blue, so tilting it doesn't darken.
        assert!(tp.contains("vec2(t.a, t.g) * 2.0 - 1.0") && tp.contains("1.0 / (1.0 - t.b / 4.0)") && tp.contains("normalize(o) * s;"));
        for n in [4, 8] {
            let bl = patch_blend(&fs, n).unwrap();
            let units = relief_units(n);
            for (k, u) in BLEND_UNITS[..n].iter().enumerate() {
                let reads: Vec<usize> = (0..units.len())
                    .filter(|j| {
                        bl.contains(&format!(
                            "if (abs(lsR{j} - {}.0) < 0.5) nm = lsTriNormal(texUnit{u}, texUnit{}, lsWorld / lsM{k}, lsW, lsNw, lsV{k});",
                            k + 1,
                            units[*j]
                        ))
                    })
                    .collect();
                // Up to 4 paints, paint k's in slot k; of 8, slot 0 (unit 10) for the first seven, slot 1 (unit 6) the first six.
                let want: Vec<usize> = if n == 4 { vec![k] } else { (0..2).filter(|&j| k < 7 - j).collect() };
                assert_eq!(reads, want, "paint {k} of {n}:\n{bl}");
            }
            let lines = code(&bl);
            let set = lines
                .iter()
                .position(|l| l == "if (lsRelief) vFragmentNormal = (lsNo / max(lsTotal, 1e-6)) * mat3(m_view_inv);")
                .expect(&bl);
            // (The line between sets the blend's shine.)
            assert_eq!((lines[set - 2].as_str(), lines[set + 1].as_str()), (LIT_PER_FRAGMENT, "#endif"));
            assert_eq!(bl.matches("uniform sampler2D texUnit10;").count(), usize::from(n == 8), "declared once");
        }
    }

    #[test]
    fn a_tile_s_relief_slots_go_to_its_paints_with_normal_maps_most_cover_first() {
        fn with(has: &[usize]) -> impl Fn(usize) -> bool + '_ {
            move |k| has.contains(&k)
        }
        assert_eq!(relief_slots(3, with(&[0, 2])), [(0, 0), (2, 2)], "up to 4 paints, paint k's in slot k");
        assert_eq!(relief_slots(4, with(&[0, 1, 2, 3])), [(0, 0), (1, 1), (2, 2), (3, 3)]);
        assert_eq!(relief_slots(5, with(&[1, 3, 4])), [(0, 1), (1, 3)], "past 4, two slots, the paints most cover first");
        assert_eq!(relief_slots(6, with(&[0, 1, 2, 3, 4, 5])), [(0, 0), (1, 1)]);
        assert_eq!(relief_slots(7, with(&[2, 5])), [(0, 2)], "7 paints leave one unit");
        assert!(relief_slots(8, with(&[0, 1])).is_empty(), "8 leave none: all flat");
        assert_eq!((relief_units(4), relief_units(8)), (&[4, 5, 6, 9][..], &[10, 6][..]));
    }

    #[test]
    fn a_stock_shader_of_another_shape_is_an_error() {
        let e = patch_fslit(&FSLIT.replace("    ApplyStandardShader();\n", "")).unwrap_err().to_string();
        assert!(e.contains("fslit.shd has 0 lines `ApplyStandardShader();`"), "{e}");
        let e = patch_lighting(&LIGHTING_STOCK.replace("lightAreaAmbient;\n\t", "lightAreaAmbient * 2.0;\n\t")).unwrap_err().to_string();
        assert!(e.contains("inc_lighting.shd has 0 lines `AmbientLight = lightAreaAmbient;`"), "{e}");
        let twice = VSLIT.replace("ApplyStandardShader();", "ApplyStandardShader();\n    ApplyStandardShader();");
        assert!(patch_vslit(&twice).unwrap_err().to_string().contains("has 2 lines"));
    }
}
