// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mist sheets: how the export draws the Ambience kinds whose pack entry has `sheets` (water mist and ground fog) in place of their
//! particles. Flat particles read as bright slabs from the player's camera, cut through rocks and glowed at night.
//!
//! - **Shape:** each tile under a painted spot gets a few faint meshes stacked from ankle to chest height (the kind's `layers`, metres
//!   over the ground or the water, whichever is higher), following that surface smoothed over a few metres. Each vertex carries how
//!   much of the spot covers it (its `u`): 1 within about half the kind's `reach` of a placement, 0 past it, and less where the
//!   ground climbs out of the placement's hollow or drops far below it, softened over a few metres, and none where the smoothed
//!   surface is in the air past a cliff's edge. Faces covered nowhere are left out.
//! - **Look:** the shader `ls_mist_fs` draws drifting wisps from a tiling noise texture, thicker seen at a slant (the eye looks
//!   through more mist) and again looking straight down, so a camera high over it sees drifting mist, not a tint; soft where a
//!   sheet meets the ground, rocks or bodies (the scene's depth, which the material's `sample_framebuffer 1` makes readable), and
//!   clear right at the camera.
//! - **Day and night:** the colour is the mesh's self-illumination colour and the density its alpha, keyed in the tile's `day` and
//!   `night` animations as the particles' looks are; a kind that `loops` is scaled to nothing until `animloop01` plays, so
//!   `SetTileAnimationLoops` still clears it for a tile.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use mg_core::ResType;

use crate::ambience::{Pack, SheetLook};

/// The sheets' vertex and fragment shaders and their noise texture (area hak).
pub const VS: &str = "ls_mist_vs";
pub const FS: &str = "ls_mist_fs";
pub const NOISE: &str = "ls_mistnoise";
/// The gate: a mesh a tile with sheets draws, seen nowhere, whose material samples the framebuffer. The sheets are additive (their
/// noise texture's TXI), and the game refreshes its copy of the picture and its depth only for a material that isn't: the gate makes
/// it copy this frame's scene before the sheets read it.
pub const GATE: &str = "ls_mistgate";
const GATE_FS: &str = "ls_mistgate_fs";

/// A tile's side and the sheets' grid step (m).
const TILE: f32 = 10.0;
const STEP: f32 = 1.25;
/// Cover falls from 1 at this share of a placement's reach to 0 at its reach.
const CORE: f32 = 0.5;
/// Ground this much higher than a placement's (m) starts to thin its mist, gone at `RISE_OUT`: fog stays in its hollow.
const RISE_IN: f32 = 0.5;
const RISE_OUT: f32 = 2.0;
/// Ground this much lower than a placement's (m) starts to thin its mist too, gone at `DROP_OUT`: fog on a ledge stays on it.
const DROP_IN: f32 = 3.0;
const DROP_OUT: f32 = 6.0;
/// The surface a sheet follows is the mean of the ground or water over this square's corners, centre and sides (m from the middle).
const SMOOTH: f32 = 1.5;
/// Cover is averaged over this square (m from the middle, in grid steps) and kept no higher than a vertex's own, so its edges soften
/// without the mist climbing a bank.
const BLUR: f32 = 2.5;
/// A sheet whose smoothed surface is this much above the ground there (m) starts to thin, gone at `HANG_OUT`: past a cliff's edge
/// it would hang in the air.
const HANG_IN: f32 = 0.3;
const HANG_OUT: f32 = 1.0;
/// Faces whose corners are all covered less than this are left out.
const BARE: f32 = 0.02;
/// The top sheet's share of the bottom one's density: mist thins upwards.
const TOP_SHARE: f32 = 0.45;

/// A placement of a sheet kind, in area metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub kind: usize,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

/// One sheet of a tile, in the tile's coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub kind: usize,
    pub layer: usize,
    /// How many sheets its kind stacks (names its material).
    pub layers: usize,
    pub verts: Vec<[f32; 3]>,
    /// Each vertex's cover, 0 to 1.
    pub cover: Vec<f32>,
    pub faces: Vec<[u32; 3]>,
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The sheets of the tile whose (0, 0, 0) is area point `origin`, from `spots` (every sheet placement of the area: a spot in the next
/// tile covers this one too). `surface`: the ground or water's height at an area point, whichever is higher.
pub fn tile_sheets(origin: [f32; 3], spots: &[Spot], pack: &Pack, surface: &dyn Fn(f32, f32) -> f32) -> Vec<Sheet> {
    let smoothed = |x: f32, y: f32| {
        let mut sum = 0.0;
        for dy in [-SMOOTH, 0.0, SMOOTH] {
            for dx in [-SMOOTH, 0.0, SMOOTH] {
                sum += surface(x + dx, y + dy);
            }
        }
        sum / 9.0
    };
    let n = (TILE / STEP).round() as usize + 1;
    let mut out = Vec::new();
    let kinds: BTreeSet<usize> = spots.iter().map(|s| s.kind).collect();
    for kind in kinds {
        let Some(look) = pack.kinds[kind].sheets.as_ref() else { continue };
        // The placements that reach this tile, each with its own surface height.
        let near: Vec<(&Spot, f32)> = spots
            .iter()
            .filter(|s| s.kind == kind)
            .filter(|s| {
                let r = look.reach * s.scale;
                let m = TILE / 2.0 + r + BLUR;
                (s.x - origin[0]).abs() < m && (s.y - origin[1]).abs() < m
            })
            .map(|s| (s, smoothed(s.x, s.y)))
            .collect();
        if near.is_empty() {
            continue;
        }
        // Several placements together: each leaves part of what the others leave uncovered.
        let raw = |x: f32, y: f32| {
            let z = smoothed(x, y);
            let open: f32 = near
                .iter()
                .map(|(s, sz)| {
                    let d = ((x - s.x).powi(2) + (y - s.y).powi(2)).sqrt() / (look.reach * s.scale);
                    1.0 - (1.0 - smoothstep(CORE, 1.0, d))
                        * (1.0 - smoothstep(RISE_IN, RISE_OUT, z - sz))
                        * (1.0 - smoothstep(DROP_IN, DROP_OUT, sz - z))
                })
                .product();
            1.0 - open
        };
        let mut base = Vec::with_capacity(n * n);
        let mut cover = Vec::with_capacity(n * n);
        for j in 0..n {
            for i in 0..n {
                let (lx, ly) = (i as f32 * STEP - TILE / 2.0, j as f32 * STEP - TILE / 2.0);
                let (x, y) = (origin[0] + lx, origin[1] + ly);
                let z = smoothed(x, y);
                base.push([lx, ly, z - origin[2]]);
                let k = (BLUR / STEP).round() as i32;
                let mut sum = 0.0;
                for by in -k..=k {
                    for bx in -k..=k {
                        sum += raw(x + bx as f32 * STEP, y + by as f32 * STEP);
                    }
                }
                let blurred = sum / ((2 * k + 1) * (2 * k + 1)) as f32;
                cover.push(blurred.min(raw(x, y)) * (1.0 - smoothstep(HANG_IN, HANG_OUT, z - surface(x, y))));
            }
        }
        let mut faces = Vec::new();
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                let a = (j * n + i) as u32;
                let (b, c, d) = (a + 1, a + n as u32, a + n as u32 + 1);
                for t in [[a, b, d], [a, d, c]] {
                    if t.iter().any(|&v| cover[v as usize] >= BARE) {
                        faces.push(t);
                    }
                }
            }
        }
        if faces.is_empty() {
            continue;
        }
        for (layer, h) in look.layers.iter().enumerate() {
            let verts = base.iter().map(|v| [v[0], v[1], v[2] + h]).collect();
            out.push(Sheet { kind, layer, layers: look.layers.len(), verts, cover: cover.clone(), faces: faces.clone() });
        }
    }
    out
}

/// The node name of sheet `s` in tile `tile`: unique in the tile (the particles' are `<tile>a<n>_...`).
pub fn node_name(tile: &str, s: &Sheet) -> String {
    format!("{tile}m{}_{}", s.kind, s.layer)
}

/// The material of layer `layer` of a kind stacking `layers` sheets.
pub fn material(layers: usize, layer: usize) -> String {
    format!("ls_mist{layers}_{layer}")
}

/// Sheet `s` as an ASCII trimesh under `parent` (the tile's `<tile>a` dummy), its static values the day look; scaled to nothing
/// when its kind `loops` (`animloop01` scales it back).
pub fn node_text(out: &mut String, tile: &str, parent: &str, s: &Sheet, look: &SheetLook, loops: bool) {
    let num = mg_mdl::ascii_write::num;
    let [r, g, b] = look.color[0];
    let _ = writeln!(
        out,
        "node trimesh {}\n  parent {parent}\n  ambient 1 1 1\n  diffuse 1 1 1\n  specular 0 0 0\n  shininess 1\n  render 1\n  \
         shadow 0\n  beaming 0\n  rotatetexture 0\n  tilefade 0\n  transparencyhint 1\n  bitmap {NOISE}\n  materialname {}\n  \
         selfillumcolor {} {} {}\n  alpha {}",
        node_name(tile, s),
        material(s.layers, s.layer),
        num(r),
        num(g),
        num(b),
        num(look.density[0])
    );
    if loops {
        out.push_str("  scale 0\n");
    }
    let _ = writeln!(out, "  verts {}", s.verts.len());
    for v in &s.verts {
        let _ = writeln!(out, "    {} {} {}", num(v[0]), num(v[1]), num(v[2]));
    }
    let _ = writeln!(out, "  tverts {}", s.cover.len());
    for c in &s.cover {
        let _ = writeln!(out, "    {} 0 0", num(*c));
    }
    let _ = writeln!(out, "  faces {}", s.faces.len());
    for [a, b, c] in &s.faces {
        let _ = writeln!(out, "    {a} {b} {c} 1 {a} {b} {c} 0");
    }
    out.push_str("endnode\n");
}

/// The tile's gate ([`GATE`]): a square under its sheets, under `parent`.
pub fn gate_text(out: &mut String, tile: &str, parent: &str, sheets: &[Sheet]) {
    let num = mg_mdl::ascii_write::num;
    let z = sheets.iter().flat_map(|s| s.verts.iter().map(|v| v[2])).fold(f32::INFINITY, f32::min);
    let h = TILE / 2.0;
    let _ = writeln!(
        out,
        "node trimesh {tile}mg\n  parent {parent}\n  ambient 1 1 1\n  diffuse 1 1 1\n  specular 0 0 0\n  shininess 1\n  render 1\n  \
         shadow 0\n  beaming 0\n  rotatetexture 0\n  tilefade 0\n  bitmap {GATE}\n  materialname {GATE}\n  verts 4"
    );
    for (x, y) in [(-h, -h), (h, -h), (h, h), (-h, h)] {
        let _ = writeln!(out, "    {} {} {}", num(x), num(y), num(z));
    }
    out.push_str("  tverts 4\n    0 0 0\n    1 0 0\n    1 1 0\n    0 1 0\n  faces 2\n    0 1 2 1 0 1 2 0\n    0 2 3 1 0 2 3 0\nendnode\n");
}

/// The controllers keyed by day and night for sheet kind `look`: (name, by day, at night).
pub fn looks(look: &SheetLook) -> [(&'static str, Vec<f32>, Vec<f32>); 2] {
    [("selfillumcolor", look.color[0].to_vec(), look.color[1].to_vec()), ("alpha", vec![look.density[0]], vec![look.density[1]])]
}

/// The files sheets drawn by kinds stacking `stacks` sheets need (the area's hak): the shaders, the noise and a material a layer.
pub fn files(stacks: &BTreeSet<usize>) -> Vec<(String, ResType, Vec<u8>)> {
    let mut out = vec![
        (VS.to_string(), ResType::SHD, VS_TEXT.as_bytes().to_vec()),
        (FS.to_string(), ResType::SHD, FS_TEXT.as_bytes().to_vec()),
        (NOISE.to_string(), ResType::TGA, noise_tga()),
        // Added to what is behind, which the game draws last and without laying its depth: no sheet hides another.
        (NOISE.to_string(), ResType::TXI, b"blending additive\n".to_vec()),
        (GATE.to_string(), ResType::TGA, gate_tga()),
        (
            GATE.to_string(),
            ResType::MTR,
            format!("// Landscaper mist gate\ncustomshadervs {VS}\ncustomshaderfs {GATE_FS}\ntexture0 {GATE}\ntransparency 1\nsample_framebuffer 1\n")
                .into_bytes(),
        ),
        (GATE_FS.to_string(), ResType::SHD, GATE_FS_TEXT.as_bytes().to_vec()),
    ];
    for &n in stacks {
        for layer in 0..n {
            out.push((material(n, layer), ResType::MTR, mtr(n, layer).into_bytes()));
        }
    }
    out
}

/// Layer `layer` of `layers`' material: its share of the density (thinning upwards) and a seed that sets its wisps apart.
fn mtr(layers: usize, layer: usize) -> String {
    let num = mg_mdl::ascii_write::num;
    let up = if layers > 1 { layer as f32 / (layers - 1) as f32 } else { 0.0 };
    format!(
        "// Landscaper mist sheet {layer} of {layers}\ncustomshadervs {VS}\ncustomshaderfs {FS}\ntexture0 {NOISE}\ntransparency 1\n\
         sample_framebuffer 1\nparameter float lsMistLayer {}\nparameter float lsMistSeed {}\nparameter float lsMistLayers {layers}\n",
        num(1.0 - (1.0 - TOP_SHARE) * up),
        num(layer as f32 * 1.7)
    )
}

const VS_TEXT: &str =
    "// The Landscaper's mist sheets (its src/mist.rs): the stock transform, and the world position for the fragment shader.
#define SHADER_TYPE 1
#define LIGHTING 0
#define FOG 1
#define KEYHOLING 0
#define NORMAL_MAP 0
#define ENVIRONMENT_MAP 0
#define POSITION_WORLD 1
#include \"inc_uniforms\"
#include \"inc_standard\"

void main ()
{
    ApplyStandardShader();
}
";

const FS_TEXT: &str =
    "// The Landscaper's mist sheets (its src/mist.rs): drifting wisps, thicker at a slant and from high above, soft where a
// sheet meets the scene, clear at the camera.
#define SHADER_TYPE 2
#define LIGHTING 0
#define FOG 1
#define KEYHOLING 0
#define NORMAL_MAP 0
#define SPECULAR_MAP 0
#define ROUGHNESS_MAP 0
#define HEIGHT_MAP 0
#define SELF_ILLUMINATION_MAP 0
#define ENVIRONMENT_MAP 0
#define POSITION_WORLD 1
#include \"inc_uniforms\"
#include \"inc_framebuffer\"
#include \"inc_standard\"
#include \"inc_scriptable\"

// The tile's day and night animations key the mesh's self-illumination colour (the mist's colour) and alpha (its density).
uniform mediump vec4 materialFrontDiffuse;
uniform mediump vec4 materialFrontEmissive;
// This sheet's share of the density, and a seed that sets its wisps apart from the sheets above and below.
uniform float lsMistLayer;
uniform float lsMistSeed;
// How many sheets its kind stacks.
uniform float lsMistLayers;

void main ()
{
    float t = float(worldtimerTimeOfDay) * 0.001;
    vec2 p = vPosWorld.xy + lsMistSeed * 17.0;
    float n1 = texture2D(texUnit0, p * 0.031 + vec2(t * 0.0045, t * 0.0017)).a;
    float n2 = texture2D(texUnit0, p * 0.083 - vec2(t * 0.0031, -t * 0.0052)).a;
    float n3 = texture2D(texUnit0, p * 0.19 + vec2(t * 0.009, t * 0.004)).a;
    float n = 0.55 * n1 + 0.30 * n2 + 0.15 * n3;
    // The painted spot's cover (the vertices' u), its edge frayed by the same noise.
    float cover = clamp(vVertexTexCoords.x * 1.8 - (1.0 - n) * 0.9, 0.0, 1.0);
    float wisp = smoothstep(0.25, 0.75, n) * cover;

    // One sheet's opacity seen from straight above; at a slant the eye crosses more mist between sheets.
    vec3 toEye = cameraPosition - vPosWorld;
    float dist = length(toEye);
    float facing = abs(toEye.z) / max(dist, 0.001);
    // Seen from high above, a camera waiting over the mist, it would read as a faint tint: thicker there, little changed at eye level.
    float down = facing * facing * facing * facing;
    float a1 = clamp(materialFrontDiffuse.a * lsMistLayer * wisp * (1.0 + 3.0 * down), 0.0, 0.95);
    float a = min(1.0 - pow(1.0 - a1, 1.0 / max(facing, 0.15)), 0.3);
    // A sheet level with the eye would show as a line: it fades as the eye nears its height, the others fill in.
    a *= smoothstep(0.01, 0.06, facing) * smoothstep(0.15, 0.8, abs(toEye.z));

    // Soft where the sheet meets ground, rocks and bodies: the scene's depth behind this fragment.
    float scene = GetDepth(gl_FragCoord.xy * vPixelSize);
    a *= clamp((scene + GetFragmentViewZ()) / 1.2, 0.0, 1.0);
    a *= smoothstep(0.3, 2.0, dist);
    // Nothing at all near a sheet's cut edge (`BARE`), so no stepped outline.
    a *= smoothstep(0.02, 0.05, vVertexTexCoords.x);
    if (a < 0.004) discard;

    // Added, not blended: what alpha blending would add over the scene behind (the gate's copy of it, without the mist), each sheet
    // its share of what the stack would hide, so the mist never outshines its colour nor brightens what is brighter than it.
    a = (1.0 - pow(1.0 - a, lsMistLayers)) / lsMistLayers;
    // No area light dims the mist, so a module's script can: scriptableVec13.x is the share of its light taken away (0: none).
    vec3 c = materialFrontEmissive.rgb * (1.0 - clamp(scriptableVec13.x, 0.0, 1.0));
    ApplyFog(c);
    vec3 behind = texture2D(texFBColor, gl_FragCoord.xy * vPixelSize).rgb;
    gl_FragColor = vec4(max(c - behind, vec3(0.0)), a);
}
";

const GATE_FS_TEXT: &str =
    "// The Landscaper's mist gate (its src/mist.rs): draws nothing; its material makes the game copy the frame first.
#define SHADER_TYPE 2
#define LIGHTING 0
#define FOG 1
#define KEYHOLING 0
#define NORMAL_MAP 0
#define SPECULAR_MAP 0
#define ROUGHNESS_MAP 0
#define HEIGHT_MAP 0
#define SELF_ILLUMINATION_MAP 0
#define ENVIRONMENT_MAP 0
#define POSITION_WORLD 1
#include \"inc_uniforms\"
#include \"inc_standard\"

void main ()
{
    discard;
}
";

/// The gate's texture: 2 px white (its own, so it isn't additive).
fn gate_tga() -> Vec<u8> {
    let mut out = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 32, 8];
    out.extend_from_slice(&[255; 8]);
    out
}

/// The noise the wisps are drawn from: 256 px of smooth value noise in five octaves that repeats at its edges, in the alpha of a
/// white 32-bit TGA.
fn noise_tga() -> Vec<u8> {
    const N: usize = 256;
    let lattice = |o: u32, i: usize, j: usize| {
        let mut h = (i as u32).wrapping_mul(0x8da6_b343) ^ (j as u32).wrapping_mul(0xd816_3841) ^ o.wrapping_mul(0xcb1a_b31f) ^ 11;
        h ^= h >> 13;
        h = h.wrapping_mul(0x5bd1_e995);
        h ^= h >> 15;
        (h & 0xffff) as f32 / 65535.0
    };
    let mut v = vec![0.0f32; N * N];
    let mut amp = 1.0;
    for o in 0..5u32 {
        let c = 4usize << o;
        for y in 0..N {
            let fy = (y * c) as f32 / N as f32;
            let (j, ty) = (fy as usize, fy.fract());
            let ty = ty * ty * (3.0 - 2.0 * ty);
            for x in 0..N {
                let fx = (x * c) as f32 / N as f32;
                let (i, tx) = (fx as usize, fx.fract());
                let tx = tx * tx * (3.0 - 2.0 * tx);
                let at = |di: usize, dj: usize| lattice(o, (i + di) % c, (j + dj) % c);
                let top = at(0, 0) + (at(1, 0) - at(0, 0)) * tx;
                let bottom = at(0, 1) + (at(1, 1) - at(0, 1)) * tx;
                v[y * N + x] += amp * (top + (bottom - top) * ty);
            }
        }
        amp *= 0.5;
    }
    let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    let mut out = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    out.extend_from_slice(&(N as u16).to_le_bytes());
    out.extend_from_slice(&(N as u16).to_le_bytes());
    out.extend_from_slice(&[32, 8]);
    for x in v {
        out.extend_from_slice(&[255, 255, 255, ((x - lo) / (hi - lo) * 255.0).round() as u8]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_is_a_256_px_tga_with_its_alpha_spread_out_and_repeating() {
        let t = noise_tga();
        assert_eq!(t.len(), 18 + 256 * 256 * 4);
        let img = mg_image::read(ResType::TGA, &t).unwrap().to_rgba();
        assert_eq!((img.width, img.height), (256, 256));
        let a = |x: usize, y: usize| i32::from(img.data[(y * 256 + x) * 4 + 3]);
        let (lo, hi) = (0..256 * 256).map(|k| a(k % 256, k / 256)).fold((255, 0), |(l, h), v| (l.min(v), h.max(v)));
        assert_eq!((lo, hi), (0, 255));
        // Its edges meet: the last column is close to the first.
        let seam: i32 = (0..256).map(|y| (a(255, y) - a(0, y)).abs()).max().unwrap();
        assert!(seam < 24, "{seam}");
    }

    #[test]
    fn each_layer_has_a_material_thinning_upwards() {
        let f = files(&BTreeSet::from([3]));
        let names: Vec<&str> = f.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "ls_mist_vs",
                "ls_mist_fs",
                "ls_mistnoise",
                "ls_mistnoise",
                "ls_mistgate",
                "ls_mistgate",
                "ls_mistgate_fs",
                "ls_mist3_0",
                "ls_mist3_1",
                "ls_mist3_2"
            ]
        );
        let text = |k: usize| String::from_utf8(f[k].2.clone()).unwrap();
        // The sheets are additive (their texture's TXI); the gate's own texture isn't, and its material samples the frame.
        assert_eq!((f[3].1, text(3).as_str()), (ResType::TXI, "blending additive\n"));
        assert!(f[5].1 == ResType::MTR && text(5).contains("sample_framebuffer 1") && text(5).contains("customshaderfs ls_mistgate_fs"));
        assert!(text(7).contains("parameter float lsMistLayer 1\n") && text(9).contains("parameter float lsMistLayer 0.45\n"));
        assert!(text(8).contains("parameter float lsMistLayers 3\n"));
        assert!(
            text(8).contains("sample_framebuffer 1") && text(8).contains("transparency 1") && text(8).contains("texture0 ls_mistnoise")
        );
        assert!(names.iter().all(|n| n.len() <= 16));
        // nwn-bake knows each of them for mist, so its pictures leave the sheets out.
        let mist = |k: usize| nwn_bake::blend::is_mist(&mg_image::mtr::Mtr::parse(&f[k].2));
        assert!([5, 7, 8, 9].into_iter().all(mist));
    }

    fn pack() -> Pack {
        Pack::built_in().unwrap()
    }

    fn spot(pack: &Pack, kind: &str, x: f32, y: f32) -> Spot {
        Spot { kind: pack.kind(kind).unwrap(), x, y, scale: 1.0 }
    }

    #[test]
    fn sheets_cover_a_placement_s_reach_softly_and_stack_its_layers_over_the_surface() {
        let pack = pack();
        let look = pack.kinds[pack.kind("groundfog").unwrap()].sheets.clone().unwrap();
        // Ground sloping up eastwards at 0.1, the tile's base at 2 m.
        let surface = |x: f32, _y: f32| 2.0 + 0.1 * x;
        let sheets = tile_sheets([15.0, 5.0, 2.0], &[spot(&pack, "groundfog", 15.0, 5.0)], &pack, &surface);
        assert_eq!(sheets.len(), look.layers.len());
        let s = &sheets[0];
        let at = |x: f32, y: f32| s.verts.iter().position(|v| (v[0] - x).abs() < 1e-4 && (v[1] - y).abs() < 1e-4).unwrap();
        // Fully covered in the middle, the tile's whole square within its reach.
        assert!((s.cover[at(0.0, 0.0)] - 1.0).abs() < 1e-5 && s.faces.len() == 8 * 8 * 2);
        // The lowest sheet its height over the ground there (the smoothing keeps a straight slope as it is).
        let v = s.verts[at(5.0, 0.0)];
        assert!((v[2] - (0.1 * 20.0 + look.layers[0])).abs() < 1e-4, "{v:?}");
        assert!((sheets[2].verts[at(5.0, 0.0)][2] - (2.0 + look.layers[2])).abs() < 1e-4);
        assert!(sheets.iter().all(|t| t.faces == s.faces && t.cover == s.cover));
    }

    #[test]
    fn a_placement_reaches_the_next_tile_and_its_cover_fades_to_nothing() {
        let pack = pack();
        let flat = |_: f32, _: f32| 0.0;
        // Mist 3 m past this tile's east edge: its reach (7 m, softened over a few) covers the eastern part, the western faces are left
        // out.
        let sheets = tile_sheets([5.0, 5.0, 0.0], &[spot(&pack, "mist", 13.0, 5.0)], &pack, &flat);
        let s = &sheets[0];
        let cover = |x: f32| s.cover[s.verts.iter().position(|v| (v[0] - x).abs() < 1e-4 && v[1] == 0.0).unwrap()];
        assert!(cover(5.0) > 0.75 && cover(0.0) < 0.1 && cover(-5.0) == 0.0, "{} {} {}", cover(5.0), cover(0.0), cover(-5.0));
        assert!(!s.faces.is_empty() && s.faces.len() < 8 * 8 * 2);
        // Out of its reach: no sheets.
        assert!(tile_sheets([5.0, 5.0, 0.0], &[spot(&pack, "mist", 25.0, 5.0)], &pack, &flat).is_empty());
    }

    #[test]
    fn fog_on_a_ledge_does_not_hang_past_its_edge() {
        let pack = pack();
        // A ledge at 0 m dropping 10 m from x 0 on, fog on the ledge 3 m from its edge.
        let ledge = |x: f32, _y: f32| if x < 0.0 { 0.0 } else { -10.0 };
        let sheets = tile_sheets([0.0, 0.0, 0.0], &[spot(&pack, "groundfog", -3.0, 0.0)], &pack, &ledge);
        let s = &sheets[0];
        let cover = |x: f32| s.cover[s.verts.iter().position(|v| (v[0] - x).abs() < 1e-4 && v[1] == 0.0).unwrap()];
        // Covered on the ledge; nothing over its edge, where the smoothed surface is in the air, nor 10 m down at its foot.
        assert!(cover(-3.75) > 0.5 && cover(1.25) == 0.0 && cover(2.5) == 0.0, "{} {} {}", cover(-3.75), cover(1.25), cover(2.5));
    }

    #[test]
    fn ground_climbing_out_of_the_hollow_thins_the_fog() {
        let pack = pack();
        // A hollow at x 0, a bank 4 m high from x 4 on.
        let bank = |x: f32, _: f32| if x > 4.0 { 4.0 } else { 0.0 };
        let sheets = tile_sheets([5.0, 5.0, 0.0], &[spot(&pack, "groundfog", 0.5, 5.0)], &pack, &bank);
        let s = &sheets[0];
        let cover = |x: f32| s.cover[s.verts.iter().position(|v| (v[0] - x).abs() < 1e-4 && v[1] == 0.0).unwrap()];
        assert!(cover(-5.0) > 0.99 && cover(5.0) < 0.01, "{} {}", cover(-5.0), cover(5.0));
    }

    #[test]
    fn sheets_are_named_after_their_tile_kind_and_layer_with_a_material_a_layer() {
        let pack = pack();
        let sheets = tile_sheets([5.0, 5.0, 0.0], &[spot(&pack, "mist", 5.0, 5.0)], &pack, &|_, _| 0.0);
        let names: Vec<String> = sheets.iter().map(|s| node_name("amb_0000", s)).collect();
        let k = pack.kind("mist").unwrap();
        assert_eq!(names[4], format!("amb_0000m{k}_4"));
        let mut text = String::new();
        let look = pack.kinds[k].sheets.clone().unwrap();
        node_text(&mut text, "amb_0000", "amb_0000a", &sheets[1], &look, false);
        assert!(text.contains("  materialname ls_mist5_1\n") && text.contains("  parent amb_0000a\n") && !text.contains("scale"));
    }
}
