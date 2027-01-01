// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Baked ambience: the particle placements an area lists, written into the tiles that hold them.
//!
//! The area lists them as `"ambience": [{ "kind": "mist", "x": 22, "y": 20, "z": 10.3, "scale": 1, "seed": 7 }]` (area metres;
//! `bearing`, radians anticlockwise from east, turns the kinds that blow or lean along their model's +x; `lift`, metres, stands
//! its model that much over `z`: leaves start in their tree's crown). Each kind comes from the
//! particle pack (`packs/particles`, built into the program: its `pack.json` and one ASCII model a kind; [`Pack`]; another
//! with `LANDSCAPER_PARTICLES`). The export copies a kind's nodes
//! into the tile under its point, in the tile's coordinates, as docs/DESIGN-ambience.md's spike 0 found the client needs them:
//!
//! - every baked node of a tile hangs under one dummy named the tile model's name plus `a`, a child of the root; keyed emitters
//!   anywhere else keep their static birth rate;
//! - a value that differs by day and night (a night-only kind's birth rate, a darker night colour) is keyed in the tile's `day`
//!   and `night2day` (the day look) and `night` and `day2night` (the night look), and every animation lists the tile's whole
//!   node tree, as the base game's tiles do;
//! - a kind that `loops` (one a script may clear for a whole tile) has its birth rate 0, keyed on in `animloop01` and off in
//!   `tiledefault`: the `.are`'s `Tile_AnimLoop1` (the export sets it) starts it, and `SetTileAnimationLoops` switches it;
//! - always-on kinds need no keys.
//!
//! A kind whose pack entry has `sheets` (water mist, ground fog) is baked as mist sheets instead of its particles ([`crate::mist`]):
//! its model stays the placeable version.
//!
//! The client keeps only the meshes of the scenery beyond the area's edge, so a placement outside the area is skipped, with a
//! warning. So is a kind the pack doesn't have. Every other placement is baked, however many particles the area keeps alive: how
//! busy an area is, is the builder's call.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail, ensure};
use mg_mdl::{Classification, Controller, Model, Node, NodeKind, ctrl};

/// The most particles one placement of a kind may keep alive (the design's "under 60 a placement").
pub const PLACEMENT_LIVE_MAX: f32 = 60.0;

/// Another particle pack than the one built in: `LANDSCAPER_PARTICLES`, a folder holding its `pack.json`.
pub const PACK_ENV: &str = "LANDSCAPER_PARTICLES";

/// One placement of a kind, as the area lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// The pack's kind id (lower case).
    pub kind: String,
    /// Area metres; `z` is the height its model's root stands at (the list's `z` plus its `lift`).
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Its size: the kind's positions, particle sizes, speeds and spawn area, times this.
    pub scale: f32,
    /// Radians anticlockwise from east: the kind's +x turns this way.
    pub bearing: f32,
    /// The editor's, for its own drawing; the export doesn't use it (the client's particles are random anyway).
    pub seed: u64,
}

/// The placements in an area header's `ambience` list (none when it has no list).
pub fn placements_of(list: &serde_json::Value) -> Result<Vec<Placement>> {
    let Some(items) = list.as_array() else { return Ok(Vec::new()) };
    items
        .iter()
        .enumerate()
        .map(|(k, p)| {
            let num = |key: &str| p[key].as_f64().map(|v| v as f32);
            let kind = p["kind"].as_str().filter(|s| !s.is_empty()).with_context(|| format!("ambience {}: it has no kind", k + 1))?;
            let (Some(x), Some(y), Some(z)) = (num("x"), num("y"), num("z")) else {
                bail!("ambience {} ({kind}): its x, y and z must be numbers", k + 1);
            };
            let lift = num("lift").unwrap_or(0.0);
            ensure!(lift.is_finite() && lift.abs() <= 60.0, "ambience {} ({kind}): its lift is a height in metres", k + 1);
            Ok(Placement {
                kind: kind.to_ascii_lowercase(),
                x,
                y,
                z: z + lift,
                scale: num("scale").unwrap_or(1.0),
                bearing: num("bearing").unwrap_or(0.0),
                seed: p["seed"].as_u64().unwrap_or(0),
            })
        })
        .collect()
}

/// When a kind shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    Always,
    Day,
    Night,
}

/// One controller of a node with its day and night values (`name` as the pack spells it: `colorStart`).
#[derive(Clone, Debug, PartialEq)]
struct Keyed {
    name: String,
    day: Vec<f32>,
    night: Vec<f32>,
}

impl Keyed {
    fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }
}

/// A kind drawn as mist sheets when baked (its pack entry's `sheets`, [`crate::mist`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SheetLook {
    /// Metres of mist around each placement (times its scale), thinning over its outer part.
    pub reach: f32,
    /// The sheets' heights over the ground or water (m), lowest first.
    pub layers: Vec<f32>,
    /// By day and at night: the mist's colour, and one sheet's density seen from straight above (0 to 1).
    pub color: [[f32; 3]; 2],
    pub density: [f32; 2],
}

/// A particle kind of the pack.
#[derive(Debug)]
pub struct Kind {
    pub id: String,
    /// Keyed on in `animloop01`, so a script can switch it for a whole tile.
    pub loops: bool,
    /// The particles one placement keeps alive by day and at night: each emitter's birth rate times its particles' life.
    pub live: [f32; 2],
    /// Baked as mist sheets, not particles.
    pub sheets: Option<SheetLook>,
    /// Baked as a flock of birds keyed in the tile's `animloop01`, not particles ([`crate::flock`]).
    pub flock: Option<crate::flock::FlockLook>,
    model: Model,
    /// The day and night values, by node of `model`.
    looks: Vec<(usize, Vec<Keyed>)>,
}

impl Kind {
    /// The textures its nodes draw with (lower case).
    fn textures(&self) -> impl Iterator<Item = String> + '_ {
        self.model
            .nodes
            .iter()
            .filter_map(|n| match &n.kind {
                NodeKind::Emitter(e) => e.texture.as_deref().map(str::to_ascii_lowercase),
                NodeKind::Mesh(m) => m.textures[0].as_deref().map(str::to_ascii_lowercase),
                _ => None,
            })
            .chain(self.flock.as_ref().map(|f| f.texture.clone()))
    }
}

/// The particle pack: its kinds, and its own textures (resref, contents), which the area's hak carries for the kinds it uses.
#[derive(Debug)]
pub struct Pack {
    pub kinds: Vec<Kind>,
    textures: Vec<(String, Vec<u8>)>,
    /// Its `pack.json` as it is: the editor's Ambience palette (`/api/particles`).
    pub json: serde_json::Value,
}

/// The particle pack built into the program (`packs/particles`, by build.rs): each file's path in the pack and its contents.
mod built_in {
    include!(concat!(env!("OUT_DIR"), "/particles.rs"));
}

/// Emitter values that are lengths, speeds or an acceleration: a placement's scale multiplies them.
const SCALED: [&str; 12] = [
    "sizestart",
    "sizemid",
    "sizeend",
    "sizestart_y",
    "sizemid_y",
    "sizeend_y",
    "xsize",
    "ysize",
    "velocity",
    "randvel",
    "grav",
    "blurlength",
];

impl Pack {
    /// The pack in folder `dir` (its `pack.json`, `models/` and textures), checked as [`Pack::read`] checks it.
    pub fn load(dir: &Path) -> Result<Pack> {
        Pack::read(&|file| std::fs::read(dir.join(file)).with_context(|| format!("reading {}", dir.join(file).display())))
    }

    /// The pack built into the program (`packs/particles` when it was built).
    pub fn built_in() -> Result<Pack> {
        ensure!(!built_in::FILES.is_empty(), "this Landscaper was built without its particle pack (packs/particles)");
        Pack::read(&|file| {
            built_in::FILES.iter().find(|(f, _)| *f == file).map(|(_, data)| data.to_vec()).with_context(|| format!("no {file} in it"))
        })
    }

    /// The pack whose files `file` gives (by their path in the pack: `pack.json`, `models/lsp_mist.mdl`), checked: each kind's
    /// model has the nodes its looks name, a day-only kind keeps none alive at night (a night-only one none by day), a kind that
    /// loops shows always with one birth rate, every birth rate is 0 or 1 and more, and each kind stays within its budget and
    /// [`PLACEMENT_LIVE_MAX`].
    fn read(file: &dyn Fn(&str) -> Result<Vec<u8>>) -> Result<Pack> {
        let j: serde_json::Value = serde_json::from_slice(&file("pack.json")?).context("reading pack.json")?;
        ensure!(j["format"].as_u64() == Some(1), "pack.json: format {} (this Landscaper reads format 1)", j["format"]);
        let textures = j["textures"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                let name = t["name"].as_str().context("a texture without a name")?.to_ascii_lowercase();
                // (it goes in the area's hak under this name: refused here, not when an area using it is exported)
                ensure!(
                    mg_core::ResRef::from_str(&name).is_ok(),
                    "texture {name:?}: a texture's name is at most 16 characters (the game's limit); rename it in pack.json"
                );
                let data = file(t["file"].as_str().with_context(|| format!("texture {name}: no file"))?)
                    .with_context(|| format!("texture {name}"))?;
                Ok((name, data))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut kinds: Vec<Kind> = Vec::new();
        for k in j["kinds"].as_array().context("pack.json has no kinds")? {
            let kind = kind(file, k)?;
            ensure!(!kinds.iter().any(|o| o.id == kind.id), "two kinds have the id {}", kind.id);
            kinds.push(kind);
        }
        Ok(Pack { kinds, textures, json: j })
    }

    /// A kind by id.
    pub fn kind(&self, id: &str) -> Option<usize> {
        self.kinds.iter().position(|k| k.id.eq_ignore_ascii_case(id))
    }

    /// The pack's own textures the kinds `used` draw with: (resref, contents).
    pub fn textures_for(&self, used: &BTreeSet<usize>) -> Vec<(String, Vec<u8>)> {
        let names: BTreeSet<String> = used.iter().flat_map(|&k| self.kinds[k].textures()).collect();
        self.textures.iter().filter(|(n, _)| names.contains(n)).cloned().collect()
    }
}

/// Kind `k` of the pack whose files `file` gives, checked (see [`Pack::read`]).
fn kind(file: &dyn Fn(&str) -> Result<Vec<u8>>, k: &serde_json::Value) -> Result<Kind> {
    let id = k["id"].as_str().filter(|s| !s.is_empty()).context("a kind without an id")?.to_ascii_lowercase();
    let what = |s: &str| format!("kind {id}: {s}");
    let shows = match k["shows"].as_str() {
        Some("always") => Shows::Always,
        Some("day") => Shows::Day,
        Some("night") => Shows::Night,
        other => bail!(what(&format!("shows {other:?}, not always, day or night"))),
    };
    let loops = k["loops"].as_bool().unwrap_or(false);
    let budget = k["budget"].as_f64().with_context(|| what("no budget"))? as f32;
    let sheets = if k["sheets"].is_null() {
        None
    } else {
        Some(sheet_look(&k["sheets"]).map_err(|e| anyhow::anyhow!(what(&format!("sheets: {e:#}"))))?)
    };
    if !k["flock"].is_null() {
        let flock = flock_look(&k["flock"]).map_err(|e| anyhow::anyhow!(what(&format!("flock: {e:#}"))))?;
        ensure!(loops && shows == Shows::Always, "{}", what("a flock loops and shows always: its loop is its flight"));
        return Ok(Kind { id, loops, live: [0.0, 0.0], sheets: None, flock: Some(flock), model: Model::default(), looks: Vec::new() });
    }
    let name = k["model"].as_str().with_context(|| what("no model"))?;
    let data = file(&format!("models/{name}.mdl")).with_context(|| what("its model"))?;
    let model = Model::read(&data).map_err(|e| anyhow::anyhow!("{}: {e}", what("its model")))?;
    ensure!(model.nodes.len() > 1, "{}", what("its model has no nodes under its root"));
    let mut looks = Vec::new();
    for (section, emitter) in [("emitters", true), ("meshes", false)] {
        for (node, look) in k[section].as_object().into_iter().flatten() {
            let n = model.node(node).with_context(|| what(&format!("its model has no node {node}")))?;
            let flags = match (&model.nodes[n].kind, emitter) {
                (NodeKind::Emitter(_), true) => ctrl::flags::EMITTER,
                (NodeKind::Mesh(_), false) => ctrl::flags::MESH,
                _ => bail!(what(&format!("{node} is no {}", if emitter { "emitter" } else { "mesh" }))),
            };
            let (Some(day), Some(night)) = (look["day"].as_object(), look["night"].as_object()) else {
                bail!(what(&format!("{node} needs a day and a night look")));
            };
            ensure!(
                day.keys().collect::<BTreeSet<_>>() == night.keys().collect::<BTreeSet<_>>(),
                "{}",
                what(&format!("{node}'s day and night looks set different values"))
            );
            let mut keyed = Vec::new();
            for (c, v) in day {
                let columns = ctrl::columns(flags, &c.to_ascii_lowercase())
                    .filter(|&n| n > 0)
                    .with_context(|| what(&format!("{node}: {c} is no controller of it")))?;
                let values = |v: &serde_json::Value| -> Option<Vec<f32>> {
                    match v {
                        serde_json::Value::Array(a) => a.iter().map(|x| x.as_f64().map(|x| x as f32)).collect(),
                        x => x.as_f64().map(|x| vec![x as f32]),
                    }
                    .filter(|v: &Vec<f32>| v.len() == columns && v.iter().all(|x| x.is_finite()))
                };
                let (Some(d), Some(n)) = (values(v), values(&night[c])) else {
                    bail!(what(&format!("{node}: {c} takes {columns} number(s) by day and at night")));
                };
                keyed.push(Keyed { name: c.clone(), day: d, night: n });
            }
            looks.push((n, keyed));
        }
    }
    ensure!(!loops || shows == Shows::Always, "{}", what("a kind that loops shows always: its loop sets its birth rate"));
    // Live particles: each emitter's birth rate (its look's, else its own) times its particles' life.
    let mut live = [0.0f32; 2];
    for (i, n) in model.nodes.iter().enumerate().filter(|(_, n)| matches!(n.kind, NodeKind::Emitter(_))) {
        let life = n.value("lifeexp").map_or(0.0, |v| v[0]);
        let own = n.value("birthrate").map_or(0.0, |v| v[0]);
        let rate = looks.iter().find(|(m, _)| *m == i).and_then(|(_, l)| l.iter().find(|c| c.is("birthrate")));
        let (day, night) = (rate.map_or(own, |r| r.day[0]), rate.map_or(own, |r| r.night[0]));
        // (The client draws nothing from a birth rate under 1 a second.)
        ensure!(
            [own, day, night].iter().all(|&b| b == 0.0 || b >= 1.0),
            "{}",
            what(&format!("{}: a birth rate under 1 draws nothing (0, or 1 and more)", n.name))
        );
        live[0] += day * life;
        live[1] += night * life;
        if loops {
            ensure!(rate.is_none_or(|r| r.day == r.night), "{}", what("a kind that loops has one birth rate, day and night"));
        }
    }
    match shows {
        Shows::Day => ensure!(live[1] == 0.0, "{}", what("it shows by day, so its birth rates at night are 0")),
        Shows::Night => ensure!(live[0] == 0.0, "{}", what("it shows at night, so its birth rates by day are 0")),
        Shows::Always => {}
    }
    ensure!(budget <= PLACEMENT_LIVE_MAX, "{}", what(&format!("its budget {budget} is over {PLACEMENT_LIVE_MAX} a placement")));
    let most = live[0].max(live[1]);
    ensure!(most <= budget + 1e-3, "{}", what(&format!("it keeps {most} particles alive, over its budget of {budget}")));
    Ok(Kind { id, loops, live, sheets, flock: None, model, looks })
}

/// A kind's `flock`: `style` (`murmuration`, the default; `vee` or `loose`, crossing; `soaring`), `birds` (1 to 400), `seconds`
/// (its loop, 12 to 120), `span` (a bird's wingspan, 0.1 to 2 m), `radius` (how far a murmuration wanders, a band's spread, a
/// soaring bird's circle: 0 to 60 m), `reach` (how far a crossing flies each side, 40 to 300 m, default 150), `speed` (a crossing
/// or soaring bird's, 4 to 25 m/s, default 12), `height`, `floor` and `ceiling` over the ground (m, rising) and `texture`.
fn flock_look(f: &serde_json::Value) -> Result<crate::flock::FlockLook> {
    use crate::flock::Style;
    let num = |key: &str| f[key].as_f64().map(|v| v as f32).with_context(|| format!("no {key}"));
    let style = match f["style"].as_str().unwrap_or("murmuration") {
        "murmuration" => Style::Murmuration,
        "vee" => Style::Vee,
        "loose" => Style::Loose,
        "soaring" => Style::Soaring,
        other => anyhow::bail!("style {other:?} is not murmuration, vee, loose or soaring"),
    };
    let look = crate::flock::FlockLook {
        style,
        reach: if f["reach"].is_null() { 150.0 } else { num("reach")? },
        speed: if f["speed"].is_null() { 12.0 } else { num("speed")? },
        birds: f["birds"].as_u64().context("no birds")? as usize,
        seconds: num("seconds")?,
        span: num("span")?,
        radius: num("radius")?,
        height: num("height")?,
        floor: num("floor")?,
        ceiling: num("ceiling")?,
        texture: f["texture"].as_str().context("no texture")?.to_ascii_lowercase(),
    };
    ensure!((1..=400).contains(&look.birds), "birds {} is not 1 to 400", look.birds);
    ensure!((12.0..=120.0).contains(&look.seconds), "seconds {} is not 12 to 120", look.seconds);
    ensure!((0.1..=2.0).contains(&look.span), "span {} m is not 0.1 to 2", look.span);
    ensure!((0.0..=60.0).contains(&look.radius), "radius {} m is not 0 to 60", look.radius);
    ensure!((40.0..=300.0).contains(&look.reach), "reach {} m is not 40 to 300", look.reach);
    ensure!((4.0..=25.0).contains(&look.speed), "speed {} m/s is not 4 to 25", look.speed);
    ensure!(style != Style::Soaring || look.radius >= 5.0, "a soaring bird circles at least 5 m round");
    ensure!(
        !matches!(style, Style::Vee | Style::Loose) || 2.0 * look.reach / look.speed <= look.seconds - 2.0,
        "a crossing of {} m at {} m/s doesn't fit its {} s loop",
        2.0 * look.reach,
        look.speed,
        look.seconds
    );
    ensure!(
        0.0 <= look.floor && look.floor < look.height && look.height < look.ceiling,
        "floor {}, height {} and ceiling {} must rise from 0",
        look.floor,
        look.height,
        look.ceiling
    );
    Ok(look)
}

/// The most sheets a kind stacks, and how high the top one may be (m).
const SHEETS_MAX: usize = 8;
const SHEET_TOP: f32 = 6.0;

/// A kind's `sheets`: `reach` (m, 1 to 40), `layers` (up to 8 heights rising from 0 to 6 m), and a `day` and a `night` look, each a
/// `color` (three numbers 0 to 1) and a `density` (0 to 1).
fn sheet_look(s: &serde_json::Value) -> Result<SheetLook> {
    let reach = s["reach"].as_f64().context("no reach")? as f32;
    ensure!((1.0..=40.0).contains(&reach), "reach {reach} m is not 1 to 40");
    let layers: Vec<f32> = s["layers"]
        .as_array()
        .context("no layers")?
        .iter()
        .map(|v| v.as_f64().map(|v| v as f32))
        .collect::<Option<_>>()
        .context("layers are heights")?;
    ensure!((1..=SHEETS_MAX).contains(&layers.len()), "{} layers (1 to {SHEETS_MAX})", layers.len());
    ensure!(
        layers.windows(2).all(|w| w[0] < w[1]) && layers.iter().all(|h| (0.0..=SHEET_TOP).contains(h)),
        "layers rise from 0 to {SHEET_TOP} m, lowest first"
    );
    let mut color = [[0.0; 3]; 2];
    let mut density = [0.0; 2];
    for (n, t) in ["day", "night"].into_iter().enumerate() {
        let look = &s[t];
        let c: Vec<f32> = look["color"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_f64).map(|v| v as f32).collect();
        ensure!(c.len() == 3 && c.iter().all(|v| (0.0..=1.0).contains(v)), "{t}: a color is three numbers 0 to 1");
        color[n] = [c[0], c[1], c[2]];
        density[n] = look["density"].as_f64().with_context(|| format!("{t}: no density"))? as f32;
        ensure!((0.0..=1.0).contains(&density[n]), "{t}: density {} is not 0 to 1", density[n]);
    }
    Ok(SheetLook { reach, layers, color, density })
}

/// The particle pack the export uses, read once: the folder [`PACK_ENV`] names, else the one built into the program. An error
/// says why there is none.
pub fn installed() -> std::result::Result<&'static Pack, &'static str> {
    static PACK: OnceLock<std::result::Result<Pack, String>> = OnceLock::new();
    PACK.get_or_init(|| match crate::config::setting_os(PACK_ENV).filter(|d| !d.is_empty()) {
        Some(dir) => {
            let dir = Path::new(&dir);
            Pack::load(dir).map_err(|e| format!("the particle pack in {} ({PACK_ENV}): {e:#}", dir.display()))
        }
        None => Pack::built_in().map_err(|e| format!("{e:#}")),
    })
    .as_ref()
    .map_err(String::as_str)
}

/// A placement the export bakes, in its tile.
#[derive(Clone, Debug, PartialEq)]
pub struct Baked {
    /// Index of its kind in the pack.
    pub kind: usize,
    /// Its point in the tile's coordinates (the tile's middle, at its base height).
    pub at: [f32; 3],
    pub scale: f32,
    pub bearing: f32,
    /// The placement's seed: a flock's flight.
    pub seed: u64,
    /// A flock kind's flight, worked out once for the tile's nodes and keys ([`fly_flocks`]).
    pub flight: Option<std::sync::Arc<crate::flock::Flight>>,
}

/// A placement (or several alike) the export skipped, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Skipped {
    /// Area metres (the first one's, for several).
    pub at: [f32; 2],
    pub count: usize,
    pub why: String,
}

/// The area's placements sorted into its tiles.
#[derive(Debug, Default)]
pub struct Plan {
    /// By tile (column, row): its placements, in the area's order.
    pub tiles: BTreeMap<(usize, usize), Vec<Baked>>,
    /// The placements of sheet kinds, drawn as mist sheets over every tile they reach ([`crate::mist`]).
    pub sheets: Vec<crate::mist::Spot>,
    pub skipped: Vec<Skipped>,
    /// The particles the baked placements keep alive together, by day and at night.
    pub live: [f32; 2],
    /// How many the area lists.
    pub placements: usize,
}

impl Plan {
    pub fn baked(&self) -> usize {
        self.tiles.values().map(Vec::len).sum::<usize>() + self.sheets.len()
    }

    /// The kinds it bakes as particles.
    pub fn kinds(&self) -> BTreeSet<usize> {
        self.tiles.values().flatten().map(|b| b.kind).collect()
    }

    /// How many sheets each sheet kind it bakes stacks (their materials, [`crate::mist::files`]).
    pub fn stacks(&self, pack: &Pack) -> BTreeSet<usize> {
        self.sheets.iter().filter_map(|s| pack.kinds[s.kind].sheets.as_ref()).map(|l| l.layers.len()).collect()
    }

    /// Works out each flock placement's flight (its tile at `base` height in the area, `ground` the ground's height at an area
    /// point), once: the tile's nodes and its keys both read it.
    pub fn fly_flocks(&mut self, pack: &Pack, base: impl Fn(usize, usize) -> f32, ground: &dyn Fn(f32, f32) -> f32) {
        for (&(tx, ty), baked) in &mut self.tiles {
            // (a tile has one animloop01: every flock in it flies the longest loop among them, or a shorter one would stand still
            // until the tile's loop came round)
            let longest = baked.iter().filter_map(|b| pack.kinds[b.kind].flock.as_ref()).map(|f| f.seconds).fold(0.0f32, f32::max);
            for b in baked.iter_mut() {
                let Some(look) = &pack.kinds[b.kind].flock else { continue };
                let look = crate::flock::FlockLook { seconds: longest, ..look.clone() };
                let origin = [(tx as f32 + 0.5) * TILE + b.at[0], (ty as f32 + 0.5) * TILE + b.at[1], base(tx, ty) + b.at[2]];
                b.flight = Some(std::sync::Arc::new(crate::flock::fly(&look, origin, b.scale, b.bearing, b.seed, ground)));
            }
        }
    }

    /// The live particle count, for the export's report (the editor shows it).
    pub fn report(&self) -> serde_json::Value {
        let round = |v: f32| (v * 10.0).round() / 10.0;
        serde_json::json!({
            "placements": self.placements,
            "baked": self.baked(),
            "tiles": self.tiles.len(),
            "sheets": self.sheets.len(),
            "live": { "day": round(self.live[0]), "night": round(self.live[1]) },
        })
    }

    /// The report's warnings for what was skipped.
    pub fn warnings(&self) -> impl Iterator<Item = serde_json::Value> + '_ {
        self.skipped.iter().map(|s| serde_json::json!({ "kind": "ambience_skipped", "at": s.at, "count": s.count, "why": s.why }))
    }

    /// One line for the export's output.
    pub fn summary(&self) -> String {
        let skipped: usize = self.skipped.iter().map(|s| s.count).sum();
        format!(
            "ambience: {} of {} placements baked ({} as mist sheets) into {} tiles, {:.0} particles alive by day and {:.0} at night{}",
            self.baked(),
            self.placements,
            self.sheets.len(),
            self.tiles.len(),
            self.live[0],
            self.live[1],
            if skipped > 0 { format!(", {skipped} skipped") } else { String::new() }
        )
    }
}

/// `list`'s placements sorted into the area's tiles (`tiles`: columns, rows, 10 m each), each at its point less the tile's middle
/// and `base` height. Skipped: a kind `pack` doesn't have (or every one, without a pack) and a point outside the area.
pub fn plan(list: &[Placement], pack: std::result::Result<&Pack, &str>, tiles: (usize, usize), base: impl Fn(usize, usize) -> f32) -> Plan {
    let mut plan = Plan { placements: list.len(), ..Plan::default() };
    let pack = match pack {
        Ok(p) => p,
        Err(why) => {
            if let Some(first) = list.first() {
                plan.skipped.push(Skipped { at: [first.x, first.y], count: list.len(), why: why.to_string() });
            }
            return plan;
        }
    };
    let (w, h) = (tiles.0 as f32 * TILE, tiles.1 as f32 * TILE);
    for p in list {
        let skip = |why: String| Skipped { at: [p.x, p.y], count: 1, why };
        let Some(k) = pack.kind(&p.kind) else {
            plan.skipped.push(skip(format!("the particle pack has no kind {}", p.kind)));
            continue;
        };
        if !(0.0..w).contains(&p.x) || !(0.0..h).contains(&p.y) {
            plan.skipped
                .push(skip(format!("{} is outside the area: the scenery beyond its edge keeps no particles (place it inside)", p.kind)));
            continue;
        }
        if pack.kinds[k].sheets.is_some() {
            plan.sheets.push(crate::mist::Spot { kind: k, x: p.x, y: p.y, scale: p.scale });
            continue;
        }
        let live = pack.kinds[k].live;
        plan.live = [plan.live[0] + live[0], plan.live[1] + live[1]];
        let (tx, ty) = ((p.x / TILE) as usize, (p.y / TILE) as usize);
        let at = [p.x - (tx as f32 + 0.5) * TILE, p.y - (ty as f32 + 0.5) * TILE, p.z - base(tx, ty)];
        plan.tiles.entry((tx, ty)).or_default().push(Baked { kind: k, at, scale: p.scale, bearing: p.bearing, seed: p.seed, flight: None });
    }
    plan
}

/// A tile's side (m).
const TILE: f32 = 10.0;

/// The dummy a tile's baked nodes hang under: the tile's name plus `a`, or the client won't play their keys.
pub fn dummy_name(tile: &str) -> String {
    format!("{tile}a")
}

/// The name of node `k` of placement `p`'s kind (`node`, its name in the kind's model) in tile `tile`: unique in the tile, and
/// within the 31 characters a node name has.
fn node_name(tile: &str, p: usize, k: usize, node: &str) -> String {
    let named = format!("{tile}a{p}_{node}");
    if named.len() <= 31 { named } else { format!("{tile}a{p}_{k}") }
}

/// Tile `tile`'s baked nodes, as ASCII model text to go among its root's children: the `<tile>a` dummy and each placement's nodes
/// under it, turned, scaled and moved to its point, their static values the day look (a kind that loops: its birth rate 0); then
/// its mist sheets.
pub fn tile_nodes(tile: &str, baked: &[Baked], sheets: &[crate::mist::Sheet], pack: &Pack) -> String {
    if baked.is_empty() && sheets.is_empty() {
        return String::new();
    }
    let mut m = Model { name: tile.to_string(), classification: Classification::Tile, animation_scale: 1.0, ..Model::default() };
    m.nodes.push(Node::new(tile, NodeKind::Dummy));
    let mut dummy = Node::new(&dummy_name(tile), NodeKind::Dummy);
    dummy.parent = Some(0);
    m.nodes.push(dummy);
    for (p, b) in baked.iter().enumerate() {
        let kind = &pack.kinds[b.kind];
        let first = m.nodes.len();
        let turn = glam::Quat::from_rotation_z(b.bearing);
        for (k, n) in kind.model.nodes.iter().enumerate().skip(1) {
            let mut c = n.clone();
            c.name = node_name(tile, p, k, &n.name);
            c.children.clear();
            c.part = None;
            let scaled = glam::Vec3::from(n.position) * b.scale;
            match n.parent {
                // Under the kind's root: at the placement's point, turned by its bearing.
                Some(0) | None => {
                    c.parent = Some(1);
                    c.position = (glam::Vec3::from(b.at) + turn * scaled).into();
                    c.orientation = (turn * glam::Quat::from_array(n.orientation)).normalize().to_array();
                }
                Some(q) => {
                    c.parent = Some(first + q - 1);
                    c.position = scaled.into();
                }
            }
            match &mut c.kind {
                NodeKind::Emitter(_) => {
                    for ctl in c.controllers.iter_mut().filter(|ctl| SCALED.contains(&ctl.name.as_str())) {
                        ctl.values.iter_mut().for_each(|v| *v *= b.scale);
                    }
                }
                NodeKind::Mesh(mesh) => mesh.vertices.iter_mut().for_each(|v| *v = v.map(|x| x * b.scale)),
                _ => {}
            }
            for keyed in kind.looks.iter().filter(|(i, _)| *i == k).flat_map(|(_, l)| l) {
                let value = if kind.loops && keyed.is("birthrate") { vec![0.0] } else { keyed.day.clone() };
                set_controller(&mut c, &keyed.name.to_ascii_lowercase(), &value);
            }
            m.nodes.push(c);
        }
    }
    for i in 1..m.nodes.len() {
        if let Some(parent) = m.nodes[i].parent {
            m.nodes[parent].children.push(i);
        }
    }
    let text = mg_mdl::ascii_write::to_ascii(&m, &mg_mdl::ascii_write::Options { normals: true, banner: false });
    // The geometry's nodes after the root's.
    let geometry = text.split_once(&format!("beginmodelgeom {tile}\n")).map_or("", |(_, g)| g);
    let geometry = geometry.split_once(&format!("endmodelgeom {tile}\n")).map_or(geometry, |(g, _)| g);
    let mut out = geometry.split_once("endnode\n").map_or_else(String::new, |(_, rest)| rest.to_string());
    for (p, b) in baked.iter().enumerate() {
        if let (Some(look), Some(flight)) = (&pack.kinds[b.kind].flock, &b.flight) {
            flock_nodes(&mut out, tile, p, b, look, flight);
        }
    }
    for s in sheets {
        let kind = &pack.kinds[s.kind];
        if let Some(look) = &kind.sheets {
            crate::mist::node_text(&mut out, tile, &dummy_name(tile), s, look, kind.loops);
        }
    }
    if !sheets.is_empty() {
        crate::mist::gate_text(&mut out, tile, &dummy_name(tile), sheets);
    }
    out
}

/// The name of bird `bird` of placement `p`'s flock in tile `tile`.
fn bird_name(tile: &str, p: usize, bird: usize) -> String {
    node_name(tile, p, bird, &format!("b{bird}"))
}

/// Placement `p`'s flock as ASCII nodes under the tile's dummy: a mesh a bird, where it is as the loop begins, scaled to nothing
/// until `animloop01` plays (as a looping kind's birth rate is 0 until then).
fn flock_nodes(out: &mut String, tile: &str, p: usize, b: &Baked, look: &crate::flock::FlockLook, flight: &crate::flock::Flight) {
    let (verts, faces) = crate::flock::bird(look.span * b.scale);
    let dummy = dummy_name(tile);
    for (i, (at, turn)) in flight.positions[0].iter().zip(&flight.turns[0]).enumerate() {
        let _ = writeln!(
            out,
            "node trimesh {}\n  parent {dummy}\n  position {} {} {}\n  orientation {} {} {} {}\n  ambient 1 1 1\n  diffuse 1 1 1\n  \
             specular 0 0 0\n  shininess 1\n  render 1\n  shadow 0\n  beaming 0\n  rotatetexture 0\n  tilefade 0\n  bitmap {}\n  \
             scale 0\n  verts {}",
            bird_name(tile, p, i),
            num(b.at[0] + at[0]),
            num(b.at[1] + at[1]),
            num(b.at[2] + at[2]),
            num(turn[0]),
            num(turn[1]),
            num(turn[2]),
            num(turn[3]),
            look.texture,
            verts.len()
        );
        for v in verts {
            let _ = writeln!(out, "    {} {} {}", num(v[0]), num(v[1]), num(v[2]));
        }
        let _ = writeln!(out, "  tverts 1\n    0.5 0.5 0\n  faces {}", faces.len());
        for [x, y, z] in faces {
            let _ = writeln!(out, "    {x} {y} {z} 1 0 0 0 0");
        }
        out.push_str("endnode\n");
    }
}

fn set_controller(n: &mut Node, name: &str, values: &[f32]) {
    match n.controllers.iter_mut().find(|c| c.name == name) {
        Some(c) => *c = Controller::constant(name, values),
        None => n.controllers.push(Controller::constant(name, values)),
    }
}

/// The tile animations baked ambience may need, in the base game's order: name, length and transition time (as the base game's
/// tiles have them).
const ANIMATIONS: [(&str, f32, f32); 6] = [
    ("animloop01", 0.033_333_3, 0.25),
    ("day", 0.3, 0.25),
    ("night", 0.3, 0.25),
    ("day2night", 0.033_333_3, 0.25),
    ("night2day", 0.033_333_3, 0.25),
    ("tiledefault", 0.0, 0.0),
];

/// A controller's keys: one value held over the whole animation, or values at times.
#[derive(Clone, Debug, PartialEq)]
enum Track {
    Held(Vec<f32>),
    Timed(Vec<(f32, Vec<f32>)>),
}

/// Keys by animation, then by node: (controller, keys).
type Keys = BTreeMap<&'static str, HashMap<String, Vec<(String, Track)>>>;

/// The keys of tile `tile`'s baked placements: what differs by day and night in `day`, `night2day` (the day look), `night` and
/// `day2night` (the night look); a looping kind's birth rate on in `animloop01` and off in `tiledefault` (a sheet's scale).
fn keys(tile: &str, baked: &[Baked], sheets: &[crate::mist::Sheet], pack: &Pack) -> Keys {
    let mut keys = Keys::new();
    for s in sheets {
        let kind = &pack.kinds[s.kind];
        let Some(look) = &kind.sheets else { continue };
        let node = crate::mist::node_name(tile, s);
        let mut put = |anim: &'static str, c: &str, v: &[f32]| {
            keys.entry(anim).or_default().entry(node.clone()).or_default().push((c.to_string(), Track::Held(v.to_vec())));
        };
        for (c, day, night) in crate::mist::looks(look) {
            if day != night {
                put("day", c, &day);
                put("night2day", c, &day);
                put("night", c, &night);
                put("day2night", c, &night);
            }
        }
        if kind.loops {
            put("animloop01", "scale", &[1.0]);
            put("tiledefault", "scale", &[0.0]);
        }
    }
    for (p, b) in baked.iter().enumerate() {
        let kind = &pack.kinds[b.kind];
        for (k, looks) in &kind.looks {
            let node = node_name(tile, p, *k, &kind.model.nodes[*k].name);
            for keyed in looks {
                let mut put = |anim: &'static str, v: &[f32]| {
                    keys.entry(anim).or_default().entry(node.clone()).or_default().push((keyed.name.clone(), Track::Held(v.to_vec())));
                };
                if kind.loops && keyed.is("birthrate") {
                    put("animloop01", &keyed.day);
                    put("tiledefault", &[0.0]);
                } else if keyed.day != keyed.night {
                    put("day", &keyed.day);
                    put("night2day", &keyed.day);
                    put("night", &keyed.night);
                    put("day2night", &keyed.night);
                }
            }
        }
    }
    // A flock: each bird's flight in `animloop01`, shown while it plays and hidden in `tiledefault`.
    for (p, b) in baked.iter().enumerate() {
        let Some(flight) = &b.flight else { continue };
        for bird in 0..flight.positions[0].len() {
            let node = bird_name(tile, p, bird);
            let positions = flight
                .times
                .iter()
                .zip(&flight.positions)
                .map(|(&t, at)| (t, vec![b.at[0] + at[bird][0], b.at[1] + at[bird][1], b.at[2] + at[bird][2]]))
                .collect();
            let turns = flight.times.iter().zip(&flight.turns).map(|(&t, turn)| (t, turn[bird].to_vec())).collect();
            let looped = keys.entry("animloop01").or_default().entry(node.clone()).or_default();
            looped.push(("position".into(), Track::Timed(positions)));
            looped.push(("orientation".into(), Track::Timed(turns)));
            looped.push((
                "scale".into(),
                if flight.scales.is_empty() {
                    Track::Held(vec![1.0])
                } else {
                    Track::Timed(flight.times.iter().zip(&flight.scales).map(|(&t, s)| (t, vec![s[bird]])).collect())
                },
            ));
            keys.entry("tiledefault").or_default().entry(node).or_default().push(("scale".into(), Track::Held(vec![0.0])));
        }
    }
    keys
}

/// The animations of tile `tile` for its baked placements, as ASCII model text to follow its geometry (`model`, its text so far).
/// Each animation lists the nodes up to the last that isn't a mesh or is keyed: the tile's own meshes, which nothing keys, follow
/// the particles' nodes, and would each carry their 512-byte header in every animation. The game binds an animation's nodes by
/// part number (their place in the geometry) and drops the keys of a node numbered past the animation's count, so a list with
/// gaps fails: with the particles after the meshes, the light shafts stayed on at night (in game, 2026-11-28). None are needed
/// when nothing is keyed.
pub fn tile_animations(tile: &str, model: &str, baked: &[Baked], sheets: &[crate::mist::Sheet], pack: &Pack) -> String {
    let keys = keys(tile, baked, sheets, pack);
    if keys.is_empty() {
        return String::new();
    }
    // Every node of the geometry, with its parent.
    let mut nodes = Vec::new();
    let mut lines = model.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix("node ") {
            let mut words = rest.split_whitespace();
            let (Some(kind), Some(name)) = (words.next(), words.next()) else { continue };
            let parent = lines.next().and_then(|l| l.strip_prefix("parent ")).unwrap_or("NULL");
            nodes.push((kind.to_string(), name.to_string(), parent.trim().to_string()));
        }
    }
    // The nodes up to the last that isn't a mesh or is keyed (a light shaft's quads are).
    let mesh = |kind: &str| ["trimesh", "danglymesh", "animmesh", "skin", "aabb"].iter().any(|k| kind.eq_ignore_ascii_case(k));
    let keyed = |name: &str| keys.values().any(|by_node| by_node.contains_key(name));
    if let Some(last) = nodes.iter().rposition(|(kind, name, _)| !mesh(kind) || keyed(name)) {
        nodes.truncate(last + 1);
    }
    let mut s = String::new();
    // `animloop01` lasts a flock's loop when the tile has one (its other keys hold over it).
    let flight_s = baked.iter().filter_map(|b| b.flight.as_ref().and_then(|f| f.times.last().copied())).fold(0.0f32, f32::max);
    for (anim, length, transtime) in ANIMATIONS {
        let Some(by_node) = keys.get(anim) else { continue };
        let length = if anim == "animloop01" { length.max(flight_s) } else { length };
        let _ = writeln!(s, "newanim {anim} {tile}\n  length {}\n  transtime {}\n  animroot {tile}", num(length), num(transtime));
        for (kind, name, parent) in &nodes {
            let _ = writeln!(s, "  node {kind} {name}\n    parent {parent}");
            for (c, track) in by_node.get(name).into_iter().flatten() {
                let row = |v: &[f32]| v.iter().map(|x| num(*x)).collect::<Vec<_>>().join(" ");
                let held;
                let rows: &[(f32, Vec<f32>)] = match track {
                    Track::Held(v) => {
                        held = if length > 0.0 { vec![(0.0, v.clone()), (length, v.clone())] } else { vec![(0.0, v.clone())] };
                        &held
                    }
                    Track::Timed(rows) => rows,
                };
                let _ = writeln!(s, "    {c}key {}", rows.len());
                for (t, v) in rows {
                    let _ = writeln!(s, "      {} {}", num(*t), row(v));
                }
                s.push_str("    endlist\n");
            }
            s.push_str("  endnode\n");
        }
        let _ = writeln!(s, "doneanim {anim} {tile}");
    }
    s
}

fn num(f: f32) -> String {
    mg_mdl::ascii_write::num(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test pack: three kinds in the particle pack's shape (`tests/ambience-pack`).
    fn test_pack() -> Pack {
        Pack::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ambience-pack")).unwrap()
    }

    fn at(kind: &str, x: f32, y: f32, z: f32) -> Placement {
        Placement { kind: kind.into(), x, y, z, scale: 1.0, bearing: 0.0, seed: 0 }
    }

    #[test]
    fn an_areas_list_reads_with_its_defaults_and_a_bad_entry_is_refused() {
        let list = serde_json::json!([
            { "kind": "Mist", "x": 22, "y": 20, "z": 10.3, "scale": 1, "seed": 7 },
            { "kind": "motes", "x": 1.5, "y": 2, "z": 0, "bearing": 1.57 },
            { "kind": "leaves", "x": 3, "y": 4, "z": 5, "lift": 3.5 }
        ]);
        let got = placements_of(&list).unwrap();
        assert_eq!(got[0], Placement { kind: "mist".into(), x: 22.0, y: 20.0, z: 10.3, scale: 1.0, bearing: 0.0, seed: 7 });
        assert_eq!((got[1].scale, got[1].bearing, got[1].seed), (1.0, 1.57, 0));
        // (a lift stands the model over its z: leaves start in their tree's crown)
        assert_eq!(got[2].z, 8.5);
        assert!(placements_of(&serde_json::json!([{ "kind": "leaves", "x": 1, "y": 2, "z": 0, "lift": 1e6 }])).is_err());
        assert!(placements_of(&serde_json::Value::Null).unwrap().is_empty());
        let err = placements_of(&serde_json::json!([{ "kind": "mist", "x": 1, "y": 2 }])).unwrap_err().to_string();
        assert!(err.contains("ambience 1 (mist): its x, y and z must be numbers"), "{err}");
        assert!(placements_of(&serde_json::json!([{ "x": 1, "y": 2, "z": 0 }])).is_err());
    }

    #[test]
    fn the_test_pack_reads_with_its_live_counts() {
        let pack = test_pack();
        let kind = |id: &str| &pack.kinds[pack.kind(id).unwrap()];
        assert_eq!((kind("mist").loops, kind("mist").live), (true, [18.0, 18.0]));
        assert_eq!((kind("fireflies").loops, kind("fireflies").live), (false, [0.0, 18.0]));
        assert_eq!((kind("motes").loops, kind("motes").live), (false, [30.0, 0.0]));
        let used = BTreeSet::from([pack.kind("fireflies").unwrap()]);
        let tex: Vec<String> = pack.textures_for(&used).into_iter().map(|(n, _)| n).collect();
        assert_eq!(tex, ["lspt_firefly"]);
    }

    /// The particle pack is built into the program: it passes the checks, matches packs/particles file for file, and bakes with no
    /// pack folder to read (what the export uses when `LANDSCAPER_PARTICLES` isn't set).
    #[test]
    fn the_built_in_particle_pack_bakes_with_no_folder() {
        let pack = Pack::built_in().unwrap_or_else(|e| panic!("{e:#}"));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/particles");
        for (file, data) in built_in::FILES {
            assert_eq!(std::fs::read(dir.join(file)).unwrap(), *data, "{file}");
        }
        assert!(built_in::FILES.iter().any(|(f, _)| *f == "pack.json") && pack.kinds.len() >= 3);
        assert!(pack.kinds.iter().all(|k| k.live[0].max(k.live[1]) <= PLACEMENT_LIVE_MAX));
        if crate::config::setting_os(PACK_ENV).is_none() {
            assert_eq!(installed().map(|p| p.kinds.len()), Ok(pack.kinds.len()));
        }
        let list = [at("mist", 15.0, 15.0, 1.0), at("fireflies", 5.0, 5.0, 1.0), at("motes", 25.0, 5.0, 1.0)];
        let plan = plan(&list, Ok(&pack), (3, 3), |_, _| 0.0);
        assert_eq!((plan.baked(), plan.skipped.len()), (3, 0));
        let flies = &plan.tiles[&(0, 0)];
        let m = compiled(&tile_text("amb_0000", flies, &pack));
        assert_eq!(m.nodes[m.node("amb_0000a0_flies").unwrap()].parent, m.node("amb_0000a"));
        assert!(m.animation("night").is_some());
        let tex: Vec<String> = pack.textures_for(&plan.kinds()).into_iter().map(|(n, _)| n).collect();
        assert!(tex.contains(&"lspt_firefly".to_string()), "{tex:?}");
    }

    /// A pack in a scratch folder: the test pack with `pack.json` changed by `edit`.
    fn edited(name: &str, edit: impl Fn(&mut serde_json::Value)) -> Result<Pack> {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ambience-pack");
        let dir = std::env::temp_dir().join(format!("ls-ambience-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("models")).unwrap();
        for sub in ["models", "textures"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
            for e in std::fs::read_dir(from.join(sub)).unwrap().flatten() {
                std::fs::copy(e.path(), dir.join(sub).join(e.file_name())).unwrap();
            }
        }
        let mut j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(from.join("pack.json")).unwrap()).unwrap();
        edit(&mut j);
        std::fs::write(dir.join("pack.json"), j.to_string()).unwrap();
        let pack = Pack::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        pack
    }

    #[test]
    fn a_pack_breaking_the_rules_is_refused() {
        let err = |name: &str, edit: &dyn Fn(&mut serde_json::Value)| format!("{:#}", edited(name, edit).unwrap_err());
        // Over its budget.
        assert!(err("budget", &|j| j["kinds"][0]["budget"] = 10.into()).contains("over its budget of 10"));
        // Over 60 a placement.
        assert!(err("sixty", &|j| j["kinds"][0]["budget"] = 61.into()).contains("over 60 a placement"));
        // A night-only kind alive by day.
        assert!(
            err("night", &|j| j["kinds"][1]["emitters"]["flies"]["day"]["birthrate"] = 1.into()).contains("its birth rates by day are 0")
        );
        // A looping kind with two birth rates, or one that isn't always on.
        assert!(err("loopday", &|j| j["kinds"][0]["emitters"]["mist"]["night"]["birthrate"] = 1.into()).contains("one birth rate"));
        assert!(err("loopshows", &|j| j["kinds"][2]["loops"] = true.into()).contains("shows always"));
        // A look naming what the model hasn't, or giving a colour one number.
        assert!(err("node", &|j| j["kinds"][0]["emitters"]["fog"] = j["kinds"][0]["emitters"]["mist"].clone()).contains("no node fog"));
        assert!(err("columns", &|j| j["kinds"][0]["emitters"]["mist"]["day"]["colorStart"] = 1.into()).contains("takes 3 number(s)"));
        // A birth rate the client wouldn't draw.
        assert!(err("under1", &|j| j["kinds"][2]["emitters"]["motes"]["day"]["birthrate"] = 0.5.into()).contains("under 1 draws nothing"));
        // A texture name the hak can't hold: refused when the pack is read, not when an area using it is exported.
        assert!(
            err("longtex", &|j| j["textures"] = serde_json::json!([{ "name": "lsp_seventeen_chr", "file": "pack.json" }]))
                .contains("texture \"lsp_seventeen_chr\": a texture's name is at most 16 characters")
        );
        assert!(edited("fine", |_: &mut serde_json::Value| {}).is_ok());
    }

    #[test]
    fn placements_go_to_the_tile_holding_their_point_in_its_coordinates() {
        let pack = test_pack();
        let list = [at("mist", 22.0, 20.5, 10.3), at("fireflies", 29.99, 0.0, 1.0), at("motes", 0.5, 5.0, 2.0)];
        let plan = plan(&list, Ok(&pack), (3, 3), |tx, ty| (tx * 10 + ty) as f32);
        let mist = &plan.tiles[&(2, 2)][0];
        assert_eq!(mist.kind, pack.kind("mist").unwrap());
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
        assert!(close(mist.at, [-3.0, -4.5, 10.3 - 22.0]), "{:?}", mist.at);
        assert!(close(plan.tiles[&(2, 0)][0].at, [4.99, -5.0, 1.0 - 20.0]));
        assert!(close(plan.tiles[&(0, 0)][0].at, [-4.5, 0.0, 2.0]));
        assert_eq!((plan.baked(), plan.live, plan.skipped.len()), (3, [48.0, 36.0], 0));
        assert_eq!(plan.report()["live"], serde_json::json!({ "day": 48.0, "night": 36.0 }));
    }

    #[test]
    fn outside_the_area_and_an_unknown_kind_are_skipped_with_a_warning() {
        let pack = test_pack();
        let mut list = vec![at("mist", -0.5, 5.0, 0.0), at("mist", 5.0, 30.0, 0.0), at("rain", 5.0, 5.0, 0.0)];
        list.extend((0..10).map(|i| at("mist", 0.1 + i as f32 * 0.3, 5.0, 0.0)));
        let plan = plan(&list, Ok(&pack), (3, 3), |_, _| 0.0);
        assert_eq!(plan.baked(), 10);
        let whys: Vec<(usize, &str)> = plan.skipped.iter().map(|s| (s.count, s.why.as_str())).collect();
        assert_eq!(whys.len(), 3, "{whys:?}");
        assert!(whys[0].1.contains("outside the area") && whys[1].1.contains("outside the area"));
        assert!(whys[2].1.contains("no kind rain"));
        assert_eq!(plan.warnings().count(), 3);
        // No pack: every placement is skipped, in one warning that says why.
        let none = super::plan(&list, Err("no particle pack"), (3, 3), |_, _| 0.0);
        assert_eq!((none.baked(), none.skipped.len(), none.skipped[0].count), (0, 1, list.len()));
    }

    #[test]
    fn an_area_past_1500_particles_bakes_every_placement() {
        let pack = test_pack();
        // 200 mists keep 3,600 particles alive, over what the design calls heavy: every one is baked and counted.
        let list: Vec<Placement> =
            (0..200).map(|i| at("mist", 0.1 + (i % 100) as f32 * 0.29, 5.0 + (i / 100) as f32 * 10.0, 0.0)).collect();
        let plan = plan(&list, Ok(&pack), (3, 3), |_, _| 0.0);
        assert_eq!((plan.baked(), plan.skipped.len(), plan.live), (200, 0, [3600.0; 2]));
        let report = plan.report();
        assert_eq!((report["baked"].clone(), report["live"]["day"].clone()), (200.into(), 3600.0.into()));
        assert!(report.get("cap").is_none());
        assert!(plan.summary().starts_with("ambience: 200 of 200 placements baked"), "{}", plan.summary());
    }

    /// The text of a small tile model with `baked`'s nodes and animations, as tile.rs writes it.
    fn tile_text(tile: &str, baked: &[Baked], pack: &Pack) -> String {
        tile_text_with(tile, baked, pack, false)
    }

    /// [`tile_text`], with the ground mesh before the particles' nodes when `mesh_first`.
    fn tile_text_with(tile: &str, baked: &[Baked], pack: &Pack, mesh_first: bool) -> String {
        tile_text_sheets(tile, baked, &[], pack, mesh_first)
    }

    /// [`tile_text_with`], with mist sheets.
    fn tile_text_sheets(tile: &str, baked: &[Baked], sheets: &[crate::mist::Sheet], pack: &Pack, mesh_first: bool) -> String {
        let mut s = format!(
            "newmodel {tile}\nsetsupermodel {tile} NULL\nclassification tile\nsetanimationscale 1\nbeginmodelgeom {tile}\n\
             node dummy {tile}\n  parent NULL\nendnode\nnode light {tile}ml1\n  parent {tile}\n  position 0 0 5\n  radius 14\n  \
             color 0 0 0\nendnode\n"
        );
        let ground = format!(
            "node trimesh {tile}_gnd\n  parent {tile}\n  bitmap grass\n  verts 3\n    -5 -5 0\n    5 -5 0\n    5 5 0\n  tverts 3\n    \
             0 0 0\n    1 0 0\n    1 1 0\n  faces 1\n    0 1 2 1 0 1 2 1\nendnode\n"
        );
        let nodes = tile_nodes(tile, baked, sheets, pack);
        s += &if mesh_first { ground.clone() + &nodes } else { nodes + &ground };
        s += &format!("endmodelgeom {tile}\n");
        let anims = tile_animations(tile, &s, baked, sheets, pack);
        s + &anims + &format!("donemodel {tile}\n")
    }

    fn baked(pack: &Pack, kind: &str, at: [f32; 3]) -> Baked {
        Baked { kind: pack.kind(kind).unwrap(), at, scale: 1.0, bearing: 0.0, seed: 0, flight: None }
    }

    /// The compiled tile, read back.
    fn compiled(text: &str) -> Model {
        let c = mg_mdl::compile::compile(text.as_bytes(), &Default::default()).unwrap();
        Model::read(&c.binary).unwrap()
    }

    fn key(m: &Model, anim: &str, node: &str, ctl: &str) -> Option<Vec<f32>> {
        let a = m.animation(anim)?;
        let n = a.nodes.iter().find(|n| n.name.eq_ignore_ascii_case(node))?;
        n.controllers.iter().find(|c| c.name == ctl).map(|c| c.row(0).to_vec())
    }

    #[test]
    fn a_flock_bakes_as_birds_keyed_over_its_loop_and_hidden_until_it_plays() {
        let mut pack = Pack::built_in().unwrap();
        let k = pack.kind("murmuration").expect("the built-in pack's flock");
        let look = pack.kinds[k].flock.as_mut().unwrap();
        (look.birds, look.seconds) = (12, 12.0);
        let list = [at("murmuration", 15.0, 15.0, 2.0), at("fireflies", 14.0, 14.0, 2.0)];
        let mut plan = plan(&list, Ok(&pack), (3, 3), |_, _| 0.0);
        plan.fly_flocks(&pack, |_, _| 0.0, &|_, _| 2.0);
        let baked = &plan.tiles[&(1, 1)];
        assert_eq!(plan.live[0], 0.0, "birds aren't particles");
        let m = compiled(&tile_text("amb_0101", baked, &pack));
        let dummy = m.node("amb_0101a").unwrap();
        for b in 0..12 {
            let bird = m.node(&format!("amb_0101a0_b{b}")).unwrap_or_else(|| panic!("bird {b}"));
            assert_eq!(m.nodes[bird].parent, Some(dummy));
            assert_eq!(m.nodes[bird].scale, 0.0, "hidden until animloop01 plays");
        }
        let looped = m.animation("animloop01").unwrap();
        assert!((looped.length - 12.0).abs() < 1e-4, "the loop's length: {}", looped.length);
        let bird = looped.nodes.iter().find(|n| n.name == "amb_0101a0_b3").unwrap();
        let position = bird.controllers.iter().find(|c| c.name == "position").unwrap();
        assert_eq!(position.times.len(), 61);
        // From over the placement's point (the tile's middle, 2 m up), flying at its height over the ground there.
        assert!(position.row(0)[2] > 2.0 + 14.0 - 6.0, "{:?}", position.row(0));
        assert!(bird.controllers.iter().any(|c| c.name == "orientation" && c.times.len() == 61));
        assert_eq!(key(&m, "animloop01", "amb_0101a0_b3", "scale"), Some(vec![1.0]));
        assert_eq!(key(&m, "tiledefault", "amb_0101a0_b3", "scale"), Some(vec![0.0]));
        // The fireflies keep their keys, held over the longer loop.
        assert!(key(&m, "night", "amb_0101a1_flies", "birthrate").is_some());
        let textures: Vec<String> = pack.textures_for(&plan.kinds()).into_iter().map(|(n, _)| n).collect();
        assert!(textures.contains(&"lspt_bird".to_string()), "{textures:?}");
    }

    #[test]
    fn flocks_sharing_a_tile_fly_its_longest_loop_and_a_crossing_keys_its_scale() {
        let mut pack = Pack::built_in().unwrap();
        let m = pack.kind("murmuration").unwrap();
        let look = pack.kinds[m].flock.as_mut().unwrap();
        (look.birds, look.seconds) = (8, 12.0);
        let list = [at("murmuration", 15.0, 15.0, 2.0), at("skein", 14.0, 14.0, 2.0)];
        let mut plan = plan(&list, Ok(&pack), (3, 3), |_, _| 0.0);
        plan.fly_flocks(&pack, |_, _| 0.0, &|_, _| 2.0);
        let baked = &plan.tiles[&(1, 1)];
        let ends: Vec<f32> = baked.iter().map(|b| *b.flight.as_ref().unwrap().times.last().unwrap()).collect();
        assert_eq!(ends, vec![40.0, 40.0], "the murmuration flies the V's 40 s, not its own 12");
        let m = compiled(&tile_text("amb_0101", baked, &pack));
        let looped = m.animation("animloop01").unwrap();
        let goose = looped.nodes.iter().find(|n| n.name == "amb_0101a1_b0").unwrap();
        let scale = goose.controllers.iter().find(|c| c.name == "scale").unwrap();
        assert_eq!(scale.times.len(), 201, "keyed, shown only while it crosses");
        let shown = (0..201).filter(|&k| scale.row(k)[0] > 0.0).count();
        assert!((95..=105).contains(&shown), "{shown} keys shown");
        assert_eq!(key(&m, "tiledefault", "amb_0101a1_b0", "scale"), Some(vec![0.0]));
    }

    #[test]
    fn a_tile_s_placements_hang_under_its_a_dummy_keyed_day_and_night() {
        let pack = test_pack();
        let tile = "amb_0202";
        let list = [baked(&pack, "fireflies", [1.0, 2.0, 0.5]), baked(&pack, "motes", [-1.0, 0.0, 3.0])];
        let m = compiled(&tile_text(tile, &list, &pack));
        let dummy = m.node("amb_0202a").expect("the <tile>a dummy");
        assert_eq!(m.nodes[dummy].parent, Some(0));
        let flies = m.node("amb_0202a0_flies").unwrap();
        let motes = m.node("amb_0202a1_motes").unwrap();
        assert_eq!((m.nodes[flies].parent, m.nodes[motes].parent), (Some(dummy), Some(dummy)));
        // At the placement's point plus the emitter's own offset in its kind (0.8 m up).
        let p = m.nodes[flies].position;
        assert!((p[0] - 1.0).abs() < 1e-5 && (p[1] - 2.0).abs() < 1e-5 && (p[2] - 1.3).abs() < 1e-5, "{p:?}");
        // Night-only: off as it stands, on at night and at dusk, off by day and at dawn. Day-only: the reverse.
        assert_eq!(m.nodes[flies].value("birthrate"), Some(&[0.0][..]));
        assert_eq!(m.nodes[motes].value("birthrate"), Some(&[3.0][..]));
        for (anim, flies_rate, motes_rate) in [("day", 0.0, 3.0), ("night2day", 0.0, 3.0), ("night", 3.0, 0.0), ("day2night", 3.0, 0.0)] {
            assert_eq!(key(&m, anim, "amb_0202a0_flies", "birthrate"), Some(vec![flies_rate]), "{anim}");
            assert_eq!(key(&m, anim, "amb_0202a1_motes", "birthrate"), Some(vec![motes_rate]), "{anim}");
            // Every animation lists the tree but the ground mesh, the model's last node.
            let listed = &m.animation(anim).unwrap().nodes;
            assert_eq!(listed.len(), m.nodes.len() - 1, "{anim}");
            assert!(!listed.iter().any(|n| n.name.eq_ignore_ascii_case("amb_0202_gnd")), "{anim}");
        }
        // A mesh before the particles: the whole tree, so each node's part number stays within the animation's count.
        let m = compiled(&tile_text_with(tile, &list, &pack, true));
        for anim in ["day", "night", "day2night", "night2day"] {
            assert_eq!(m.animation(anim).unwrap().nodes.len(), m.nodes.len(), "{anim}");
        }
        // Nothing loops here.
        assert!(m.animation("animloop01").is_none() && m.animation("tiledefault").is_none());
        // Both ride with the stock animations' lengths.
        assert!((m.animation("day").unwrap().length - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_looping_kind_is_off_until_animloop01_and_its_night_colour_is_keyed() {
        let pack = test_pack();
        let tile = "amb_0101";
        let m = compiled(&tile_text(tile, &[baked(&pack, "mist", [0.0, 0.0, 0.3])], &pack));
        let mist = m.node("amb_0101a0_mist").unwrap();
        assert_eq!(m.nodes[mist].value("birthrate"), Some(&[0.0][..]));
        assert_eq!(key(&m, "animloop01", "amb_0101a0_mist", "birthrate"), Some(vec![2.0]));
        assert_eq!(key(&m, "tiledefault", "amb_0101a0_mist", "birthrate"), Some(vec![0.0]));
        assert_eq!(key(&m, "night", "amb_0101a0_mist", "birthrate"), None);
        assert_eq!(key(&m, "night", "amb_0101a0_mist", "colorstart"), Some(vec![0.3, 0.34, 0.43]));
        assert_eq!(key(&m, "day", "amb_0101a0_mist", "colorstart"), Some(vec![0.92, 0.94, 0.96]));
        assert_eq!(m.nodes[mist].value("colorstart"), Some(&[0.92, 0.94, 0.96][..]));
    }

    #[test]
    fn an_always_on_kind_with_one_look_needs_no_animations() {
        let pack = test_pack();
        // The motes' look by day as an always-on kind's only look: nothing to key.
        let text = tile_text("amb_0000", &[], &pack);
        assert!(!text.contains("newanim"));
        let mut kinds = test_pack();
        let k = kinds.kind("mist").unwrap();
        kinds.kinds[k].loops = false;
        for (_, looks) in &mut kinds.kinds[k].looks {
            looks.iter_mut().for_each(|l| l.night = l.day.clone());
        }
        let text = tile_text("amb_0000", &[baked(&kinds, "mist", [0.0; 3])], &kinds);
        assert!(text.contains("node dummy amb_0000a") && !text.contains("newanim"), "{text}");
        let m = compiled(&text);
        assert_eq!(m.nodes[m.node("amb_0000a0_mist").unwrap()].value("birthrate"), Some(&[2.0][..]));
    }

    #[test]
    fn a_placement_s_bearing_and_scale_turn_and_size_its_nodes() {
        let pack = test_pack();
        let mut b = baked(&pack, "motes", [2.0, 0.0, 1.0]);
        (b.bearing, b.scale) = (std::f32::consts::FRAC_PI_2, 2.0);
        let m = compiled(&tile_text("amb_0303", &[b], &pack));
        let n = &m.nodes[m.node("amb_0303a0_motes").unwrap()];
        // The motes sit 1 m along the kind's +x and 1.5 m up: turned north and doubled.
        let p = n.position;
        assert!((p[0] - 2.0).abs() < 1e-4 && (p[1] - 2.0).abs() < 1e-4 && (p[2] - 4.0).abs() < 1e-4, "{p:?}");
        // Its +x turned north; its up still up, so flat kinds (`Billboard_to_Local_Z`) stay flat.
        let turn = glam::Quat::from_array(n.orientation);
        assert!((turn * glam::Vec3::X - glam::Vec3::Y).length() < 1e-4, "{turn:?}");
        assert!((turn * glam::Vec3::Z - glam::Vec3::Z).length() < 1e-4, "{turn:?}");
        assert_eq!(n.value("sizestart"), Some(&[0.7][..]));
        assert_eq!(n.value("xsize"), Some(&[500.0][..]));
        // Its life and birth rate (so its live count) stay.
        assert_eq!((n.value("lifeexp"), n.value("birthrate")), (Some(&[10.0][..]), Some(&[3.0][..])));
    }

    #[test]
    fn mist_and_ground_fog_are_planned_as_sheets_with_no_particles() {
        let pack = Pack::built_in().unwrap();
        let list = [at("groundfog", 15.0, 15.0, 1.0), at("mist", 5.0, 5.0, 0.0), at("motes", 25.0, 5.0, 1.0)];
        let plan = plan(&list, Ok(&pack), (3, 3), |_, _| 0.0);
        let kinds: Vec<&str> = plan.sheets.iter().map(|s| pack.kinds[s.kind].id.as_str()).collect();
        assert_eq!(kinds, ["groundfog", "mist"]);
        assert_eq!((plan.baked(), plan.tiles.len()), (3, 1));
        // Only the motes keep particles alive.
        assert_eq!(plan.live, pack.kinds[pack.kind("motes").unwrap()].live);
        assert_eq!(plan.stacks(&pack), BTreeSet::from([5, 7]));
        assert!(plan.summary().contains("(2 as mist sheets)"), "{}", plan.summary());
    }

    /// The built-in ground fog's sheets over a flat tile with a placement in its middle.
    fn fog_sheets(pack: &Pack) -> Vec<crate::mist::Sheet> {
        let k = pack.kind("groundfog").unwrap();
        crate::mist::tile_sheets([5.0, 5.0, 0.0], &[crate::mist::Spot { kind: k, x: 5.0, y: 5.0, scale: 1.0 }], pack, &|_, _| 0.0)
    }

    #[test]
    fn a_tile_s_mist_sheets_hang_under_its_a_dummy_keyed_day_night_and_loop() {
        let pack = Pack::built_in().unwrap();
        let tile = "amb_0000";
        let sheets = fog_sheets(&pack);
        let look = pack.kinds[pack.kind("groundfog").unwrap()].sheets.clone().unwrap();
        assert_eq!(sheets.len(), look.layers.len());
        let m = compiled(&tile_text_sheets(tile, &[], &sheets, &pack, false));
        let dummy = m.node("amb_0000a").unwrap();
        let name = crate::mist::node_name(tile, &sheets[0]);
        let n = &m.nodes[m.node(&name).unwrap()];
        assert_eq!(n.parent, Some(dummy));
        // The day look as it stands; scaled to nothing until animloop01 plays (the kind loops).
        assert_eq!(n.value("alpha"), Some(&[look.density[0]][..]));
        assert_eq!(n.value("selfillumcolor"), Some(&look.color[0][..]));
        assert_eq!(n.scale, 0.0);
        assert_eq!(key(&m, "animloop01", &name, "scale"), Some(vec![1.0]));
        assert_eq!(key(&m, "tiledefault", &name, "scale"), Some(vec![0.0]));
        for (anim, t) in [("day", 0), ("night2day", 0), ("night", 1), ("day2night", 1)] {
            assert_eq!(key(&m, anim, &name, "alpha"), Some(vec![look.density[t]]), "{anim}");
            assert_eq!(key(&m, anim, &name, "selfillumcolor"), Some(look.color[t].to_vec()), "{anim}");
            // Every sheet is listed; the gate and the ground mesh after them aren't.
            let listed = &m.animation(anim).unwrap().nodes;
            assert_eq!(listed.len(), m.nodes.len() - 2, "{anim}");
        }
        // One gate a tile, under the dummy too.
        assert_eq!(m.nodes[m.node("amb_0000mg").unwrap()].parent, Some(dummy));
    }

    #[test]
    fn sheets_that_break_the_rules_are_refused() {
        let err = |name: &str, sheets: serde_json::Value| {
            format!("{:#}", edited(name, |j: &mut serde_json::Value| j["kinds"][0]["sheets"] = sheets.clone()).unwrap_err())
        };
        let look = serde_json::json!({ "color": [0.8, 0.8, 0.8], "density": 0.1 });
        let good = serde_json::json!({ "reach": 8, "layers": [0.2, 0.6], "day": look, "night": look });
        assert!(edited("sheets", |j: &mut serde_json::Value| j["kinds"][0]["sheets"] = good.clone()).unwrap().kinds[0].sheets.is_some());
        let with = |k: &str, v: serde_json::Value| {
            let mut s = good.clone();
            s[k] = v;
            s
        };
        assert!(err("reach", with("reach", 0.5.into())).contains("reach 0.5 m is not 1 to 40"));
        assert!(err("order", with("layers", serde_json::json!([0.6, 0.2]))).contains("lowest first"));
        assert!(err("many", with("layers", serde_json::json!([0, 1, 2, 3, 4, 5, 5.5, 5.8, 6]))).contains("9 layers"));
        assert!(err("colour", with("night", serde_json::json!({ "color": [2, 0, 0], "density": 0.1 }))).contains("night: a color"));
        assert!(err("dense", with("day", serde_json::json!({ "color": [1, 1, 1], "density": 1.5 }))).contains("day: density 1.5"));
    }
}
