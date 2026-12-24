// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! An area from a 3D model (docs/DESIGN-glb-import.md), from the outside, with no game and no model of anyone else's: a sample
//! area of this repository (`docs/assets/showcase/areas/lsvale.json`) made into a diorama GLB as an AI tool gives one (one mesh,
//! one colour picture with the light baked in, cut-away sides and a base below, trees as lumps in the same mesh, no scale), then
//! brought back with `landscaper import glb` and through the engine's route, and scored against the area it came from.
//!
//! - **Heights:** within 0.5 m (root mean square, the levels' offset aside) of the original's 23 m of relief; 0.39 m when this
//!   was written, most of it the 1% rim the import cuts off each side, which scales the rest 2% up.
//! - **Paint:** 90% of the samples painted with the right kind of ground (grass, bare ground or rock); 97.5% when this was
//!   written. The spike's colour groups got 88% with the library's own pictures, which are less even than the plain colours of
//!   our own each texture is drawn with here (`colour_of`); the import has no library to measure, so it suggests from its own
//!   few colours.
//! - **The route:** a model sent to `POST /api/import/glb` comes back as a preview and colour groups, and confirmed with a
//!   texture picked for one group, is saved in the workspace under its name (a second confirmation under that name is 409).

mod common;

use std::io::{BufRead, BufReader};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};

const SPACING: f32 = 0.625;

/// An area file's heights, palette ids by sample, tiles and trees `(x, y, z, scale)`.
struct Area {
    n: usize,
    heights: Vec<f32>,
    texture: Vec<String>,
    trees: Vec<[f32; 4]>,
}

fn load(path: &Path) -> Area {
    let a: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD;
    let n = a["tiles"].as_u64().unwrap() as usize * 16 + 1;
    let heights: Vec<f32> =
        b64.decode(a["heights"].as_str().unwrap()).unwrap().as_chunks::<4>().0.iter().map(|&b| f32::from_le_bytes(b)).collect();
    let palette: Vec<String> = a["palette"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect();
    let materials = b64.decode(a["materials"].as_str().unwrap()).unwrap();
    let texture = materials.iter().map(|&m| palette[usize::from(m)].clone()).collect();
    let trees = a["objects"].as_array().map_or_else(Vec::new, |o| {
        o.iter()
            .filter(|o| o["model"].as_str().is_some_and(|m| m.contains("tree")))
            .map(|o| ["x", "y", "z", "scale"].map(|k| o[k].as_f64().unwrap_or(1.0) as f32))
            .collect()
    });
    assert_eq!(heights.len(), n * n);
    Area { n, heights, texture, trees }
}

/// The kind of ground a texture id is: green, bare or rock (by its name, as the starter library names them).
fn kind(id: &str) -> &'static str {
    let id = id.to_ascii_lowercase();
    if id.starts_with("grass") {
        "green"
    } else if id.starts_with("rock") || id.starts_with("snow") || id.starts_with("canyon") || id.starts_with("winter") {
        "rock"
    } else {
        "bare"
    }
}

/// Our own colour for a texture of the sample area: what the model's picture shows where it is painted.
fn colour_of(id: &str) -> [f32; 3] {
    match id {
        "grassMeadow" => [96.0, 138.0, 60.0],
        "grassMedium" => [84.0, 120.0, 52.0],
        "grassForest" => [62.0, 92.0, 44.0],
        "rockMossy" => [104.0, 108.0, 96.0],
        "mudSwamp" => [92.0, 80.0, 58.0],
        "sandSilt" => [176.0, 160.0, 124.0],
        "gravelPebbles" => [138.0, 128.0, 112.0],
        _ => [124.0, 96.0, 66.0],
    }
}

/// A GLB of `area` as a diorama: the ground, trees as eight-sided cones, the sides and a base, Y up, fitted into 2 units.
fn diorama(area: &Area) -> Vec<u8> {
    let n = area.n;
    let side = (n - 1) as f32 * SPACING;
    // The picture: each sample's colour, lit from the north-west; two corners kept for trees and the earth of the sides.
    let px = 512usize;
    let mut img = vec![0u8; px * px * 3];
    let h = |i: usize, j: usize| area.heights[j.min(n - 1) * n + i.min(n - 1)];
    for py in 0..px {
        for qx in 0..px {
            let (i, j) = ((qx as f32 + 0.5) / px as f32 * (n - 1) as f32, (1.0 - (py as f32 + 0.5) / px as f32) * (n - 1) as f32);
            let (i, j) = (i.round() as usize, j.round() as usize);
            let gx = (h(i + 1, j) - h(i.saturating_sub(1), j)) / (2.0 * SPACING);
            let gy = (h(i, j + 1) - h(i, j.saturating_sub(1))) / (2.0 * SPACING);
            let nrm = [-gx, -gy, 1.0];
            let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + 1.0f32).sqrt();
            let shade = (0.55 + 0.6 * (-0.5 * nrm[0] + 0.5 * nrm[1] + 0.7 * nrm[2]) / len / 0.99f32).clamp(0.4, 1.2);
            let c = colour_of(&area.texture[j * n + i]);
            for k in 0..3 {
                img[(py * px + qx) * 3 + k] = (c[k] * shade).clamp(0.0, 255.0) as u8;
            }
        }
    }
    let corner = |img: &mut Vec<u8>, x: usize, rgb: [u8; 3]| {
        for y in px - 2..px {
            for x in x..x + 2 {
                img[(y * px + x) * 3..][..3].copy_from_slice(&rgb);
            }
        }
    };
    corner(&mut img, 0, [40, 66, 32]);
    corner(&mut img, 2, [95, 70, 50]);
    let (tree_uv, earth_uv) = ([0.5 / px as f32, 1.0 - 0.5 / px as f32], [2.5 / px as f32, 1.0 - 0.5 / px as f32]);

    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut uv: Vec<[f32; 2]> = Vec::new();
    let mut idx: Vec<u32> = Vec::new();
    for j in 0..n {
        for i in 0..n {
            pos.push([i as f32 * SPACING, j as f32 * SPACING, h(i, j)]);
            uv.push([i as f32 / (n - 1) as f32, 1.0 - j as f32 / (n - 1) as f32]);
        }
    }
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let q = (j * n + i) as u32;
            let n = n as u32;
            idx.extend([q, q + 1, q + n + 1, q, q + n + 1, q + n]);
        }
    }
    let mut rng = 3u32;
    let mut rand = move || {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (rng >> 8) as f32 / (1u32 << 24) as f32
    };
    for &[x, y, z, s] in &area.trees {
        let (r, top) = ((1.8 + rand()) * s, (4.0 + 3.0 * rand()) * s);
        let base = pos.len() as u32;
        for k in 0..8 {
            let t = k as f32 / 8.0 * std::f32::consts::TAU;
            pos.push([x + r * t.cos(), y + r * t.sin(), z + 1.0]);
            uv.push(tree_uv);
        }
        pos.push([x, y, z + top]);
        uv.push(tree_uv);
        for k in 0..8 {
            idx.extend([base + k, base + (k + 1) % 8, base + 8]);
        }
    }
    // The sides, down to a base 8 m under the lowest ground, and the base.
    let bottom = area.heights.iter().copied().fold(f32::INFINITY, f32::min) - 8.0;
    let ring: Vec<(usize, usize)> = (0..n - 1)
        .map(|i| (i, 0))
        .chain((0..n - 1).map(|j| (n - 1, j)))
        .chain((1..n).rev().map(|i| (i, n - 1)))
        .chain((1..n).rev().map(|j| (0, j)))
        .collect();
    for (k, &(i, j)) in ring.iter().enumerate() {
        let (i2, j2) = ring[(k + 1) % ring.len()];
        let b = pos.len() as u32;
        for (a, c, z) in [(i, j, h(i, j)), (i2, j2, h(i2, j2)), (i2, j2, bottom), (i, j, bottom)] {
            pos.push([a as f32 * SPACING, c as f32 * SPACING, z]);
            uv.push(earth_uv);
        }
        idx.extend([b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    let b = pos.len() as u32;
    for [x, y] in [[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]] {
        pos.push([x, y, bottom]);
        uv.push(earth_uv);
    }
    idx.extend([b, b + 2, b + 1, b, b + 3, b + 2]);

    // glTF: Y up, -Z north, fitted into 2 units about the middle.
    let k = 2.0 / side;
    let gl: Vec<[f32; 3]> = pos.iter().map(|p| [(p[0] - side / 2.0) * k, p[2] * k, -(p[1] - side / 2.0) * k]).collect();
    let mut picture = Vec::new();
    {
        let mut e = png::Encoder::new(&mut picture, px as u32, px as u32);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&img).unwrap();
    }
    glb(&gl, &uv, &idx, &picture)
}

/// A GLB of one textured mesh.
fn glb(pos: &[[f32; 3]], uv: &[[f32; 2]], idx: &[u32], png: &[u8]) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let view = |bin: &mut Vec<u8>, bytes: &[u8]| {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let at = bin.len();
        bin.extend_from_slice(bytes);
        json!({ "buffer": 0, "byteOffset": at, "byteLength": bytes.len() })
    };
    let (lo, hi) = pos.iter().fold(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
    });
    let views = vec![
        view(&mut bin, &pos.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()),
        view(&mut bin, &uv.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()),
        view(&mut bin, &idx.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()),
        view(&mut bin, png),
    ];
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let doc = json!({
        "asset": { "version": "2.0" },
        "scene": 0, "scenes": [{ "nodes": [0] }], "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "indices": 2, "material": 0, "mode": 4 }] }],
        "materials": [{ "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 }, "metallicFactor": 0 } }],
        "textures": [{ "source": 0 }], "images": [{ "bufferView": 3, "mimeType": "image/png" }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": pos.len(), "type": "VEC3", "min": lo, "max": hi },
            { "bufferView": 1, "componentType": 5126, "count": uv.len(), "type": "VEC2" },
            { "bufferView": 2, "componentType": 5125, "count": idx.len(), "type": "SCALAR" }
        ],
        "bufferViews": views, "buffers": [{ "byteLength": bin.len() }]
    });
    let mut json = serde_json::to_vec(&doc).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

fn scratch(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("glb_import-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["home", "nogame", "xdg", "out", "web"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    root
}

fn landscaper(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_landscaper"));
    cmd.env_clear()
        .env("LANDSCAPER_DEFAULT_SKIES", "off")
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("NWN_ROOT", root.join("nogame"))
        .env("NWN_HOME", root.join("nogame"));
    for (k, v) in std::env::vars_os() {
        if cfg!(windows) && ["SystemRoot", "SystemDrive", "TEMP", "TMP"].iter().any(|w| k.eq_ignore_ascii_case(w)) {
            cmd.env(k, v);
        }
    }
    cmd
}

fn sample() -> Area {
    load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/assets/showcase/areas/lsvale.json"))
}

#[test]
fn a_sample_area_made_into_a_diorama_comes_back_within_half_a_metre_and_mostly_the_right_ground() {
    let original = sample();
    let root = scratch("cli");
    std::fs::write(root.join("vale.glb"), diorama(&original)).unwrap();
    let out = landscaper(&root)
        .args(["import", "glb"])
        .arg(root.join("vale.glb"))
        .arg("vale")
        .arg(root.join("out"))
        .args(["--tiles", "16", "--smooth", "off"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let back = load(&root.join("out/vale.json"));
    assert_eq!(back.n, original.n);
    for f in ["vale.features.json", "vale.top.png", "vale.look1.png", "vale.look2.png"] {
        assert!(root.join("out").join(f).is_file(), "{f}");
    }

    // Heights: the import puts its lowest at 0, so the levels are compared about their means.
    let n = (original.n * original.n) as f64;
    let mean = |h: &[f32]| h.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
    let (mo, mb) = (mean(&original.heights), mean(&back.heights));
    let rmse = (original.heights.iter().zip(&back.heights).map(|(&o, &b)| (f64::from(b) - mb - (f64::from(o) - mo)).powi(2)).sum::<f64>()
        / n)
        .sqrt();
    let relief =
        original.heights.iter().copied().fold(f32::NEG_INFINITY, f32::max) - original.heights.iter().copied().fold(f32::INFINITY, f32::min);
    landscaper::progress!("heights: {rmse:.3} m root mean square over {relief:.1} m of relief");
    assert!(rmse < 0.5, "heights {rmse:.3} m off (root mean square)");

    // Paint: the kind of ground at each sample.
    let same = original.texture.iter().zip(&back.texture).filter(|(o, b)| kind(o) == kind(b)).count() as f64 / n;
    landscaper::progress!("paint: {:.1}% of the samples the right kind of ground", 100.0 * same);
    assert!(same > 0.9, "only {:.1}% of the samples the right kind of ground", 100.0 * same);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_same_model_gives_the_same_area_whatever_the_threads() {
    let root = scratch("same");
    std::fs::write(root.join("vale.glb"), diorama(&sample())).unwrap();
    let run = |jobs: &str| {
        let dir = root.join(format!("out{jobs}"));
        std::fs::create_dir_all(&dir).unwrap();
        let out = landscaper(&root)
            .env("LANDSCAPER_JOBS", jobs)
            .args(["import", "glb"])
            .arg(root.join("vale.glb"))
            .arg("vale")
            .arg(&dir)
            .args(["--tiles", "8"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        // (the summary's groups, less its time; the area less its random creation id)
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let line = text.lines().find(|l| l.contains("colour groups")).expect("the summary");
        let said = line.rsplit_once(", ").map_or(line, |(a, _)| a).to_string();
        let mut area: Value = serde_json::from_slice(&std::fs::read(dir.join("vale.json")).unwrap()).unwrap();
        area.as_object_mut().unwrap().remove("created");
        (said, area.to_string(), std::fs::read(dir.join("vale.features.json")).unwrap(), std::fs::read(dir.join("vale.top.png")).unwrap())
    };
    let (one, many, again) = (run("1"), run("4"), run("4"));
    assert_eq!(one.0, many.0);
    assert!(one == many && many == again, "the import gave different answers");
    let _ = std::fs::remove_dir_all(&root);
}

/// The local server's port, once it listens.
fn serve(root: &Path) -> (std::process::Child, u16) {
    std::fs::write(root.join("web/index.html"), "<!doctype html><title>t</title>").unwrap();
    let mut child = landscaper(root)
        .args(["serve", "--port", "0", "--web"])
        .arg(root.join("web"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let port = lines
        .by_ref()
        .map_while(Result::ok)
        .find_map(|line| {
            line.split_whitespace().find_map(|w| {
                let w = w.trim_start_matches("http://").trim_end_matches('/');
                w.rsplit_once(':').filter(|(h, _)| h.contains('.')).and_then(|(_, p)| p.parse::<u16>().ok())
            })
        })
        .expect("the server printed no address");
    std::thread::spawn(move || lines.for_each(drop));
    let started = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(started.elapsed() < Duration::from_secs(60), "the server didn't start");
        std::thread::sleep(Duration::from_millis(50));
    }
    (child, port)
}

/// A request to the local server: its status and JSON body.
fn ask(port: u16, method: &str, target: &str, body: &[u8]) -> (u16, Value) {
    let head = format!(
        "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Landscaper: 1\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let out = common::exchange(port, &head, body, Duration::from_secs(120));
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(out.len());
    let head = String::from_utf8_lossy(&out[..split]).to_ascii_lowercase();
    let status = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let mut b = out.get(split + 4..).unwrap_or_default().to_vec();
    if head.contains("transfer-encoding: chunked") {
        let mut rest = &b[..];
        let mut whole = Vec::new();
        while let Some(eol) = rest.windows(2).position(|w| w == b"\r\n") {
            let size = usize::from_str_radix(std::str::from_utf8(&rest[..eol]).unwrap_or("0").trim(), 16).unwrap_or(0);
            if size == 0 || rest.len() < eol + 2 + size {
                break;
            }
            whole.extend_from_slice(&rest[eol + 2..eol + 2 + size]);
            rest = rest.get(eol + 2 + size + 2..).unwrap_or_default();
        }
        b = whole;
    }
    (status, serde_json::from_slice(&b).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&b) })))
}

#[test]
fn the_route_previews_a_model_then_saves_it_with_the_textures_picked() {
    let root = scratch("route");
    let model = diorama(&sample());
    let (mut child, port) = serve(&root);
    let (st, me) = ask(port, "GET", "/api/me", b"");
    assert_eq!(st, 200);
    assert_eq!(me["import_glb"], true, "{me}");

    let (st, bad) = ask(port, "POST", "/api/import/glb?tiles=8", b"not a model");
    assert_eq!(st, 400, "{bad}");
    assert!(bad["error"].as_str().is_some_and(|e| e.contains("GLB")), "{bad}");

    let (st, r) = ask(port, "POST", "/api/import/glb?tiles=8&smooth=medium", &model);
    assert_eq!(st, 200, "{r}");
    let job = r["job"].as_str().unwrap().to_string();
    assert!(r["preview"]["top_png"].as_str().unwrap().starts_with("data:image/png;base64,"));
    assert!(r["preview"]["relief_m"].as_f64().unwrap() > 5.0, "{}", r["preview"]);
    let groups = r["groups"].as_array().unwrap();
    assert!((2..=10).contains(&groups.len()), "{} groups", groups.len());
    let share: f64 = groups.iter().map(|g| g["share"].as_f64().unwrap()).sum();
    assert!((share - 1.0).abs() < 1e-3, "{share}");

    let pick = json!({ "name": "vale", "textures": { "0": "sandFine" }, "roles": { "0": "earth" }, "features": { "trees": false } });
    let (st, done) = ask(port, "POST", &format!("/api/import/glb/confirm?job={job}"), pick.to_string().as_bytes());
    assert_eq!(st, 200, "{done}");
    assert_eq!(done["area"], "vale");
    assert_eq!(done["area_json"]["palette"][0], "sandFine");
    assert_eq!(done["features"]["format"], 1);
    let refs = done["references"].as_array().unwrap();
    assert_eq!(refs.len(), 3);
    assert_eq!(refs[0]["look"], false);
    let saved: Value = serde_json::from_slice(&std::fs::read(root.join("xdg/landscaper/areas/vale.json")).unwrap()).unwrap();
    assert_eq!(saved["tiles"], 8);
    assert!(saved["band"]["cm"].is_string(), "a grown band: {}", saved["band"]);

    // The job is gone once confirmed; a new one under a taken name is 409 and can be confirmed again under another name.
    let (st, _) = ask(port, "POST", &format!("/api/import/glb/confirm?job={job}"), pick.to_string().as_bytes());
    assert_eq!(st, 410);
    let (_, r) = ask(port, "POST", "/api/import/glb?tiles=4", &model);
    let job = r["job"].as_str().unwrap().to_string();
    let (st, taken) = ask(port, "POST", &format!("/api/import/glb/confirm?job={job}"), json!({ "name": "vale" }).to_string().as_bytes());
    assert_eq!(st, 409, "{taken}");
    let (st, _) = ask(port, "POST", &format!("/api/import/glb/confirm?job={job}"), json!({ "name": "vale2" }).to_string().as_bytes());
    assert_eq!(st, 200);
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&root);
}
