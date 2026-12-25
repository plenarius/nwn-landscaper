// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Textures a builder adds from the editor (Paint, Add your own…): a hak's or the game's by name, or picture files sent up.
//!
//! - **Ids** are made here, never one the library, the starter set or an installed pack has. A texture added again from the same
//!   hak texture (or the same picture) takes the place of the one it made before, so a changed hak or a wrong category is
//!   put right by adding it again; anything else in the library is never written over.
//! - **Pictures** are brought to sides the game's textures have (powers of two, at most [`RENDER`]).
//! - **Taking one out** ([`remove`]) is refused while an area paints with it, as for a pack's. Only the library's own are:
//!   the starter set, packs and what areas brought in are not.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use mg_core::ResType;
use mg_image::Rgba;
use mg_rules::GameData;
use serde_json::{Value, json};

use super::{Library, MAX_ID, METRES, RENDER, STANDARD_METRES, Spec, folder_name, game_picture, opaque, surface_for, unit_normals};
use crate::paint;

/// The longest side of a picture file taken in.
const MAX_SIDE: u32 = 8192;
/// The category a texture gets when none is given.
pub const CATEGORY: &str = "My textures";

/// What a builder says of the textures being added.
#[derive(Debug, Clone, PartialEq)]
pub struct About {
    /// The palette group.
    pub category: String,
    /// The `surfacemat.2da` row it walks as; None: from its name and category ([`surface_for`]).
    pub surface: Option<u32>,
    /// Metres of ground one repeat covers.
    pub metres: f64,
    /// A regular pattern (tiles, bricks, planks): drawn as it is and with sharp edges, as laid surfaces are, whatever its category.
    pub pattern: bool,
}

impl About {
    /// The fields as the editor sends them, checked; an empty one takes its default.
    pub fn new(category: &str, surface: Option<u32>, metres: Option<f64>) -> Result<About> {
        let category = if category.trim().is_empty() { CATEGORY } else { category.trim() };
        ensure!(crate::packs::plain_text(category, 40), "a category is at most 40 characters");
        ensure!(surface.is_none_or(|s| s <= 255), "footsteps are a surfacemat.2da row, 0 to 255");
        let metres = metres.unwrap_or(STANDARD_METRES);
        ensure!(METRES.contains(&metres), "a repeat covers 1 to 64 metres, not {metres}");
        Ok(About { category: category.into(), surface, metres, pattern: false })
    }
}

/// How a texture went in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// A new one.
    Added,
    /// In place of the one the same source made before.
    Updated,
    /// The library had it (the starter set's, a pack's, one picked off the ground): left as it is.
    Kept,
}

/// One texture's outcome: its id and name in the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    /// Its id.
    pub id: String,
    /// Its name in the palette.
    pub name: String,
    /// What was done.
    pub how: How,
    /// Why its normal map was left out, if it was.
    pub note: Option<String>,
}

/// Adds the textures `wanted` (resref, and a name or an empty one) of `game` and its haks, a `<resref>_n` beside one as its
/// normal map. One that can't go in is in the second list, with why.
pub fn add_from_game(game: &GameData, wanted: &[(String, String)], about: &About) -> Result<(Vec<Added>, Vec<String>)> {
    let _one = super::lock();
    let mut library = Library::open(&paint::texture_dir())?;
    let (mut added, mut problems) = (Vec::new(), Vec::new());
    for (resref, name) in wanted {
        let resref = resref.to_ascii_lowercase();
        let Some(img) = game_picture(game, &resref) else {
            problems.push(format!("{resref}: neither the game nor the haks have a picture of that name that can be read"));
            continue;
        };
        let normal = game_picture(game, &format!("{resref}_n"));
        match put(&mut library, &resref, &format!("game:{resref}"), name, about, img, normal) {
            Ok(a) => added.push(a),
            Err(e) => problems.push(format!("{resref}: {e:#}")),
        }
    }
    if added.iter().any(|a| a.how != How::Kept) {
        library.save()?;
    }
    Ok((added, problems))
}

/// A picture file sent up: its name (which says what it is) and its bytes.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    /// The file's name.
    pub name: &'a str,
    /// Its bytes.
    pub data: &'a [u8],
}

/// Adds picture file `file` as `name` (empty: from the file's name), with `normal` as its normal map (green up).
pub fn add_picture(file: File<'_>, normal: Option<File<'_>>, name: &str, about: &About) -> Result<Added> {
    add_picture_to(&paint::texture_dir(), file, normal, name, about)
}

fn add_picture_to(dir: &Path, file: File<'_>, normal: Option<File<'_>>, name: &str, about: &About) -> Result<Added> {
    let stem = Path::new(file.name).file_stem().map_or_default(|s| s.to_string_lossy().into_owned());
    let img = read(file)?;
    // (As `textures build` reads a pair: a TGA drawn the other way up from its colour is turned over.)
    let normal = match normal {
        Some(n) => Some(read(n).map(|i| if top_first(n) == top_first(file) { i } else { i.top_down() })?),
        None => None,
    };
    let _one = super::lock();
    let mut library = Library::open(dir)?;
    let a = put(&mut library, &stem, &format!("file:{}", file.name), name, about, img, normal)?;
    if a.how != How::Kept {
        library.save()?;
    }
    Ok(a)
}

/// Puts a picture from `original` in the library (`stem`: what its id and name are made from), and its normal map.
fn put(library: &mut Library, stem: &str, original: &str, name: &str, about: &About, img: Rgba, normal: Option<Rgba>) -> Result<Added> {
    let img = conformed(opaque(img));
    let from_file = original.starts_with("file:");
    let mut mine = None;
    for e in &library.entries {
        let (Some(id), true) = (e["id"].as_str(), e["original"] == original) else { continue };
        let same = library.same_picture(id, &img, library.metres_of(id));
        // (Two files of one name are two textures, unless they are the same picture; a resref is one texture.)
        if e.get("own").is_some() && (same || !from_file) {
            mine = Some(id.to_string());
            break;
        }
        if same && e.get("own").is_none() {
            return Ok(Added { id: id.into(), name: e["name"].as_str().unwrap_or(id).into(), how: How::Kept, note: None });
        }
    }
    let how = if mine.is_some() { How::Updated } else { How::Added };
    let id = match mine {
        Some(id) => id,
        None => new_id(library, stem)?,
    };
    let name = if name.trim().is_empty() { folder_name(stem) } else { name.trim().to_string() };
    let name = if name.is_empty() { id.clone() } else { name };
    ensure!(crate::packs::plain_text(&name, 60), "a texture's name is at most 60 characters");
    let spec = Spec {
        id: id.clone(),
        name: name.clone(),
        category: about.category.clone(),
        surface: about.surface.unwrap_or_else(|| surface_for(&format!("{name} {}", about.category))),
        resref: String::new(),
        repeats: 1,
        foot: 0.0,
        metres: about.metres,
        normal: None,
    };
    let (w, h) = (img.width, img.height);
    library.put(&spec, if from_file { "Your pictures" } else { "Your haks" }, original, img)?;
    if let Some(e) = library.entries.iter_mut().find(|e| e["id"] == id.as_str()) {
        e["own"] = json!({ "by": crate::workspace::acting_user(), "at": crate::assignments::now() });
        if about.pattern {
            e["edge"] = paint::Edge::Crisp.name().into();
        }
    }
    let note = normal.and_then(|n| {
        let n = unit_normals(resampled(&opaque(n), w, h));
        library.set_normal(&id, n, false).err().map(|e| format!("its normal map was left out: {e:#}"))
    });
    Ok(Added { id, name, how, note })
}

/// A free id for a texture called `stem`.
fn new_id(library: &Library, stem: &str) -> Result<String> {
    let base: String = stem.chars().filter(char::is_ascii_alphanumeric).take(MAX_ID).collect();
    let base = if base.is_empty() { "texture".to_string() } else { base };
    let starter = super::starter_ids();
    let taken = |id: &str| -> Result<bool> { Ok(!library.free_for(id, &starter) || crate::shared::drawn_clash([id])?.is_some()) };
    if !taken(&base)? {
        return Ok(base);
    }
    for n in 2..10_000u32 {
        let tail = n.to_string();
        let id = format!("{}{tail}", base.chars().take(MAX_ID - tail.len()).collect::<String>());
        if !taken(&id)? {
            return Ok(id);
        }
    }
    // (An installed pack's prefix can hold every id that starts as this one does.)
    bail!("no id is free for {stem}: rename it")
}

/// Picture file `f`, read, its size checked first: a small file can say it is any size.
fn read(f: File<'_>) -> Result<Rgba> {
    let ext = Path::new(f.name).extension().map_or_default(|e| e.to_string_lossy().to_ascii_lowercase());
    let (w, h) = size_said(&ext, f.data).with_context(|| format!("{} is not a PNG, TGA or DDS picture", f.name))?;
    ensure!(w > 0 && h > 0, "{} is empty", f.name);
    ensure!(w <= MAX_SIDE && h <= MAX_SIDE, "{} is {w} x {h} px: at most {MAX_SIDE} a side", f.name);
    match ext.as_str() {
        "png" => paint::decode_png(f.data, f.name),
        "tga" => mg_image::read(ResType::TGA, f.data).map(|i| i.to_rgba()).with_context(|| format!("reading {}", f.name)),
        _ => mg_image::read(ResType::DDS, f.data).map(|i| i.to_rgba()).with_context(|| format!("reading {}", f.name)),
    }
}

/// The size the header of a picture of extension `ext` says; None when it isn't one.
fn size_said(ext: &str, d: &[u8]) -> Option<(u32, u32)> {
    let word = |at: usize| d.get(at..at + 4).and_then(|b| b.try_into().ok());
    let short = |at: usize| d.get(at..at + 2).and_then(|b| b.try_into().ok()).map(u16::from_le_bytes).map(u32::from);
    match ext {
        "png" if d.starts_with(b"\x89PNG\r\n\x1a\n") => Some((u32::from_be_bytes(word(16)?), u32::from_be_bytes(word(20)?))),
        "tga" => Some((short(12)?, short(14)?)),
        "dds" if d.starts_with(b"DDS ") => Some((u32::from_le_bytes(word(16)?), u32::from_le_bytes(word(12)?))),
        // (The game's own DDS: its width and height first.)
        "dds" => Some((u32::from_le_bytes(word(0)?), u32::from_le_bytes(word(4)?))),
        _ => None,
    }
}

/// Whether `f` is a TGA whose rows run top first ([`super::tga_top_first`]).
fn top_first(f: File<'_>) -> bool {
    f.name.to_ascii_lowercase().ends_with(".tga") && f.data.get(17).is_some_and(|d| d & 0x20 != 0)
}

/// `img` at sides that are powers of two, at most [`RENDER`], each the nearest not above its own.
fn conformed(img: Rgba) -> Rgba {
    let side = |n: u32| 1u32 << n.clamp(1, RENDER).ilog2();
    let (w, h) = (side(img.width), side(img.height));
    if (w, h) == (img.width, img.height) { img } else { resampled(&img, w, h) }
}

/// `img` at `w` by `h`: each texel the mean of what it covers (the texel under it where `img` is the smaller).
fn resampled(img: &Rgba, w: u32, h: u32) -> Rgba {
    // The span of old texels under new texel `i` of `n`, each with how much of it is covered.
    let spans = |n: u32, old: u32| -> Vec<Vec<(usize, f32)>> {
        let step = f64::from(old) / f64::from(n);
        (0..n)
            .map(|i| {
                let (a, b) = (f64::from(i) * step, f64::from(i + 1) * step);
                (a.floor() as u32..(b.ceil() as u32).min(old))
                    .map(|k| (k as usize, ((b.min(f64::from(k + 1)) - a.max(f64::from(k))) / step) as f32))
                    .filter(|(_, share)| *share > 0.0)
                    .collect()
            })
            .collect()
    };
    let (cols, rows) = (spans(w, img.width), spans(h, img.height));
    let mut out = Rgba::new(w, h);
    for (y, row) in rows.iter().enumerate() {
        for (x, col) in cols.iter().enumerate() {
            let mut sum = [0f32; 4];
            for (oy, sy) in row {
                for (ox, sx) in col {
                    let at = (oy * img.width as usize + ox) * 4;
                    for (s, v) in sum.iter_mut().zip(&img.data[at..at + 4]) {
                        *s += f32::from(*v) * sx * sy;
                    }
                }
            }
            let at = (y * w as usize + x) * 4;
            for (o, s) in out.data[at..at + 4].iter_mut().zip(sum) {
                *o = s.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Whether catalog entry `e` is the library's own, which [`remove`] may take out.
fn is_own(e: &Value, starter: &[String]) -> bool {
    e.get("pack").is_none()
        && e.get("brought").is_none()
        && e["id"].as_str().is_some_and(|id| !starter.iter().any(|s| s.eq_ignore_ascii_case(id)))
}

/// The library's own textures, as the catalog has them: added here, with `landscaper textures`, or picked off an import's ground.
pub fn list() -> Result<Vec<Value>> {
    let starter = super::starter_ids();
    Ok(Library::open(&paint::texture_dir())?.entries.into_iter().filter(|e| is_own(e, &starter)).collect())
}

/// Takes the library's own texture `id` out: refused ([`super::brought::InUse`]) while an area paints with it.
pub fn remove(id: &str) -> Result<Value> {
    remove_from(&paint::texture_dir(), id, &super::packs::areas_using)
}

fn remove_from(dir: &Path, id: &str, used: &dyn Fn(&[String]) -> Vec<String>) -> Result<Value> {
    let starter = super::starter_ids();
    super::brought::take_out(dir, id, used, &|e| {
        ensure!(is_own(e, &starter), "{id} is the starter set's, a pack's or an area's: only textures you added are taken out here");
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ls-own-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn png(dir: &Path, w: u32, h: u32, c: [f32; 3]) -> Vec<u8> {
        let p = dir.join(format!("src{w}x{h}.png"));
        paint::write_png(&p, &paint::picture(w, h, |_, _| c)).unwrap();
        std::fs::read(p).unwrap()
    }

    fn about(category: &str) -> About {
        About::new(category, None, None).unwrap()
    }

    #[test]
    fn a_picture_goes_in_at_the_games_sizes_and_the_same_one_again_takes_its_place() {
        let dir = scratch("add");
        let lib = dir.join("lib");
        let moss = png(&dir, 100, 70, [0.0, 0.5, 0.0]);
        let file = File { name: "Wet moss-rock.png", data: &moss };
        let a = add_picture_to(&lib, file, None, "", &about("")).unwrap();
        assert_eq!((a.id.as_str(), a.name.as_str(), a.how), ("Wetmossrock", "Wet moss rock", How::Added));
        let e = Library::open(&lib).unwrap().entries[0].clone();
        assert_eq!((e["size"].clone(), e["category"].as_str(), e["surface"].as_u64()), (json!([64, 64]), Some(CATEGORY), Some(4)));
        // Again, in another category and at another size on the ground: the same texture, changed.
        let again = About::new("Moss", Some(3), Some(8.0)).unwrap();
        let b = add_picture_to(&lib, file, None, "Moss", &again).unwrap();
        assert_eq!((b.id.as_str(), b.how), ("Wetmossrock", How::Updated));
        // Another picture of the same file name is another texture.
        let red = png(&dir, 64, 64, [0.5, 0.0, 0.0]);
        let c = add_picture_to(&lib, File { data: &red, ..file }, None, "", &about("")).unwrap();
        assert_eq!((c.id.as_str(), c.how), ("Wetmossrock2", How::Added));
        let l = Library::open(&lib).unwrap();
        assert_eq!(l.entries.len(), 2);
        assert_eq!((l.metres_of("Wetmossrock"), l.entries[0]["category"].as_str()), (8.0, Some("Moss")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_regular_pattern_is_drawn_as_it_is_in_any_category() {
        let dir = scratch("pattern");
        let lib = dir.join("lib");
        let tiles = png(&dir, 64, 64, [0.6; 3]);
        let file = File { name: "tiles.png", data: &tiles };
        for pattern in [false, true] {
            add_picture_to(&lib, file, None, "", &About { pattern, ..about("") }).unwrap();
            let l = Library::open(&lib).unwrap();
            assert_eq!((l.entries.len(), paint::vary_of(&l.entries[0])), (1, !pattern));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_never_takes_a_starter_textures_id_and_keeps_its_normal_map() {
        let dir = scratch("normal");
        let lib = dir.join("lib");
        let (rock, up) = (png(&dir, 32, 32, [0.4; 3]), png(&dir, 48, 48, [0.5, 0.5, 1.0]));
        let a =
            add_picture_to(&lib, File { name: "rock.png", data: &rock }, Some(File { name: "rock_n.png", data: &up }), "", &about("Rock"))
                .unwrap();
        assert_eq!((a.id.as_str(), a.note), ("rock2", None));
        let e = Library::open(&lib).unwrap().entries[0].clone();
        assert_eq!(e["normal"], "rock2_n.png");
        assert_eq!(paint::read_png(&lib.join("rock2_n.png")).unwrap().width, 32);
        // Taken out: refused while an area paints with it, then with all its pictures.
        let used = remove_from(&lib, "rock2", &|_| vec!["cave".into()]).unwrap_err();
        assert!(used.downcast_ref::<crate::textures::brought::InUse>().is_some());
        remove_from(&lib, "rock2", &|_| Vec::new()).unwrap();
        assert!(Library::open(&lib).unwrap().entries.is_empty());
        assert!(!lib.join("rock2.png").exists() && !lib.join("rock2_n.png").exists() && !lib.join("rock2_128.png").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_what_the_library_has_of_its_own_is_taken_out() {
        let dir = scratch("own");
        let list = json!({ "textures": [
            { "id": "rock", "name": "Rock", "category": "Rock" },
            { "id": "packMoss", "name": "Moss", "category": "Moss", "pack": "mosses" },
            { "id": "bay", "name": "Bay", "category": "Brought in", "brought": { "by": "a" } },
            { "id": "tcn01grass", "name": "tcn01_grass", "category": "Tileset" },
        ] });
        std::fs::write(dir.join("catalog.json"), list.to_string()).unwrap();
        for id in ["rock", "packMoss", "bay", "nosuch"] {
            assert!(remove_from(&dir, id, &|_| Vec::new()).is_err(), "{id}");
        }
        remove_from(&dir, "tcn01grass", &|_| Vec::new()).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_isnt_a_picture_or_says_it_is_huge_is_refused() {
        let mut huge = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        huge.extend(60_000u32.to_be_bytes());
        huge.extend(60_000u32.to_be_bytes());
        assert!(read(File { name: "a.png", data: &huge }).unwrap_err().to_string().contains("at most 8192"));
        for (name, data) in [("a.png", &b"GIF89a"[..]), ("a.jpg", b"xx"), ("a.tga", b"short"), ("a.dds", b""), ("a", b"DDS ")] {
            assert!(read(File { name, data }).is_err(), "{name}");
        }
    }

    #[test]
    fn a_resampled_picture_keeps_its_mean() {
        let img = paint::picture(6, 3, |x, _| [if x < 3 { 1.0 } else { 0.0 }; 3]);
        let out = conformed(img);
        assert_eq!((out.width, out.height), (4, 2));
        assert_eq!([out.data[0], out.data[4], out.data[8], out.data[12]], [255, 255, 0, 0]);
        assert_eq!(resampled(&out, 8, 2).data[0..12], [255; 12]);
    }

    #[test]
    fn what_is_said_of_a_texture_is_checked() {
        assert_eq!(About::new(" ", None, None).unwrap(), About { category: CATEGORY.into(), surface: None, metres: 4.0, pattern: false });
        assert!(About::new("a\nb", None, None).is_err());
        assert!(About::new("", Some(256), None).is_err());
        assert!(About::new("", None, Some(f64::NAN)).is_err() && About::new("", None, Some(65.0)).is_err());
    }
}
