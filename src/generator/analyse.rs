// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The analysis an export or a check runs: the simulator's routes over the plan, coverage, the warnings and the report.

use anyhow::Result;

use super::{
    CROSSING_LIMIT, MAT_NONWALK, TILE, WALKABLE_NZ, area_plan, generate, hak_name, in_parallel, plan_digest, sim_area_of, simulate_clicks,
    tile_crossings_in, tile_mesh, tiles_x, tiles_y, walkmesh_raw,
};
use crate::{heightmap, objects, oracle, seams, sim};

/// The generated area as the server's planner sees it: each tile's walkmesh as its files carry it ([`carried_walks`]).
pub(crate) fn sim_area() -> sim::Area {
    checked_area().area
}

/// What the route check reads of the generated area: the planner's area ([`sim_area`]) and the digest its routes are kept by,
/// the ground the game won't walk for its surface ([`Unwalked`]), and when there is some, the same area with that ground walked
/// (and its digest), to tell the routes it stops from the rest.
struct Checked {
    area: sim::Area,
    digest: [u8; 20],
    unwalked: Unwalked,
    walked: Option<(sim::Area, [u8; 20])>,
    /// The tiles' walkmeshes `area` is of, as the export writes them ([`carried_walks`]).
    walks: Vec<super::Walk>,
}

fn checked_area() -> Checked {
    let plan = area_plan();
    let (walks, plain, unwalked) = carried_walks(&plan.0);
    let walked = (!unwalked.is_empty()).then(|| (sim_area_of(&plain, &plan.1), plan_digest(&plain, &plan.1)));
    Checked { area: sim_area_of(&walks, &plan.1), digest: plan_digest(&walks, &plan.1), unwalked, walked, walks }
}

/// Ground the plan walks but written with a surfacemat.2da row the game doesn't walk: its faces (area metres, flat), by row.
pub(super) type Unwalked = std::collections::BTreeMap<u32, Vec<[(f32, f32); 3]>>;

/// Each tile's walkmesh as the export writes it (`generate`: the game's surfaces, deck wood, then simplified where it is plain), the
/// walkable faces as the plan has them unless the game's surfacemat.2da doesn't walk their row. The game searches these, and a
/// simplified tile's larger faces change where its search goes, what it costs and where a line starting on one of their edges
/// stops (`LS_SIM_PLAN_WALKMESH`: the plan's, as before 0.15). Also the same walkmeshes with every row walked, and the faces that
/// differ ([`Unwalked`]).
pub(super) fn carried_walks(walks: &[super::Walk]) -> (Vec<super::Walk>, Vec<super::Walk>, Unwalked) {
    if std::env::var_os("LS_SIM_PLAN_WALKMESH").is_some() || std::env::var_os("LS_FULL_WALKMESH").is_some() {
        return (walks.to_vec(), walks.to_vec(), Unwalked::new());
    }
    let no_surfaces = std::env::var_os("LS_NO_SURFACES").is_some();
    let hm = heightmap::current();
    let painted = hm.as_ref().filter(|h| h.painted()).and_then(|h| crate::paint::library_surfaces(&h.palette).ok().map(|s| (h, s)));
    let ground = |x: f32, y: f32| {
        let row = painted
            .as_ref()
            .map_or(super::MAT_GRASS, |(h, s)| s[h.material((x / h.spacing).round() as i64, (y / h.spacing).round() as i64) as usize]);
        // (an entrance's floor as the export gives it: tile::surfaced)
        super::entrance::floor_surface(x, y, row).unwrap_or(row)
    };
    // The game walks a face only where surfacemat.2da says so: deep water left on row 17 in a module that doesn't walk it blocks.
    let unwalked = unwalked_rows();
    let tiles: Vec<usize> = (0..walks.len()).collect();
    let out = in_parallel(&tiles, |i| {
        let (tx, ty) = (i % tiles_x(), i / tiles_x());
        if crate::keep::kept(tx, ty).is_some() {
            return (walks[i].clone(), None, Unwalked::new());
        }
        let mut w = if no_surfaces {
            walks[i].clone()
        } else {
            super::stack::wooden(super::tile::surfaced_with(&walks[i], tx, ty, ground), tx, ty)
        };
        // Simplifying keeps each surface's faces apart; walkable or not goes along in the key, so a face keeps the plan's say.
        let mut keys: Vec<(u32, bool)> = Vec::new();
        for (f, (_, m)) in w.faces.iter_mut().enumerate() {
            let k = (*m, walks[i].faces[f].1 != MAT_NONWALK);
            *m = keys.iter().position(|&q| q == k).unwrap_or_else(|| {
                keys.push(k);
                keys.len() - 1
            }) as u32;
        }
        let mut s = w.simplified();
        let mut plain = s.clone();
        as_game_walks(&mut plain, &keys, &Default::default(), (0.0, 0.0));
        let origin = (tx as f32 * TILE + TILE / 2.0, ty as f32 * TILE + TILE / 2.0);
        let lost = as_game_walks(&mut s, &keys, &unwalked, origin);
        (s, Some(plain), lost)
    });
    let mut all = Unwalked::new();
    let (mut game, mut plain) = (Vec::new(), Vec::new());
    for (w, p, lost) in out {
        for (row, faces) in lost {
            all.entry(row).or_default().extend(faces);
        }
        plain.push(p.unwrap_or_else(|| w.clone()));
        game.push(w);
    }
    (game, plain, all)
}

/// Gives simplified walkmesh `s` its faces' rows back from `keys` (row, walkable in the plan), each walkable one made
/// non-walkable where the game's surfacemat.2da doesn't walk its row (`unwalked`); those, by row ([`Unwalked`]; `origin`: the
/// tile's middle, area metres).
fn as_game_walks(
    s: &mut super::Walk,
    keys: &[(u32, bool)],
    unwalked: &std::collections::HashMap<u32, String>,
    origin: (f32, f32),
) -> Unwalked {
    let mut lost = Unwalked::new();
    for (f, m) in &mut s.faces {
        let (row, walked) = keys[*m as usize];
        let blocked = walked && unwalked.contains_key(&row);
        *m = if walked && !blocked { row } else { MAT_NONWALK };
        if blocked {
            let c = f.map(|v| s.verts[v as usize]);
            lost.entry(row).or_default().push(c.map(|v| (v[0] + origin.0, v[1] + origin.1)));
        }
    }
    lost
}

/// A triangle's area (m², flat).
fn tri_area(t: &[(f32, f32); 3]) -> f32 {
    ((t[1].0 - t[0].0) * (t[2].1 - t[0].1) - (t[2].0 - t[0].0) * (t[1].1 - t[0].1)).abs() / 2.0
}

/// The side of the cells [`stretches`] joins faces by (m): faces whose bounds share or touch a cell are one stretch.
const STRETCH_CELL: f32 = 2.0;

/// One connected stretch of [`Unwalked`] ground: its area (m²), the middle of its largest face (where it is shown), and its cells.
#[derive(Debug)]
struct Stretch {
    size: f32,
    at: (f32, f32),
    cells: std::collections::HashSet<(i32, i32)>,
}

/// `faces` in connected stretches ([`STRETCH_CELL`] cells, corners touching), largest first.
fn stretches(faces: &[[(f32, f32); 3]]) -> Vec<Stretch> {
    let cell = |v: f32| (v / STRETCH_CELL).floor() as i32;
    let mut owner: std::collections::HashMap<(i32, i32), Vec<usize>> = Default::default();
    let bounds: Vec<_> = faces
        .iter()
        .map(|t| {
            let (x0, x1) = (t.iter().map(|p| p.0).fold(f32::MAX, f32::min), t.iter().map(|p| p.0).fold(f32::MIN, f32::max));
            let (y0, y1) = (t.iter().map(|p| p.1).fold(f32::MAX, f32::min), t.iter().map(|p| p.1).fold(f32::MIN, f32::max));
            (cell(x0), cell(x1), cell(y0), cell(y1))
        })
        .collect();
    for (k, &(i0, i1, j0, j1)) in bounds.iter().enumerate() {
        for j in j0..=j1 {
            for i in i0..=i1 {
                owner.entry((i, j)).or_default().push(k);
            }
        }
    }
    let mut seen = vec![false; faces.len()];
    let mut out = Vec::new();
    for start in 0..faces.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let (mut stack, mut st) = (vec![start], Stretch { size: 0.0, at: (0.0, 0.0), cells: Default::default() });
        let mut largest = -1.0;
        while let Some(k) = stack.pop() {
            let t = &faces[k];
            let size = tri_area(t);
            st.size += size;
            if size > largest {
                largest = size;
                st.at = ((t[0].0 + t[1].0 + t[2].0) / 3.0, (t[0].1 + t[1].1 + t[2].1) / 3.0);
            }
            let (i0, i1, j0, j1) = bounds[k];
            for j in j0 - 1..=j1 + 1 {
                for i in i0 - 1..=i1 + 1 {
                    if (i0..=i1).contains(&i) && (j0..=j1).contains(&j) {
                        st.cells.insert((i, j));
                    }
                    for &n in owner.get(&(i, j)).into_iter().flatten() {
                        if !seen[n] {
                            seen[n] = true;
                            stack.push(n);
                        }
                    }
                }
            }
        }
        out.push(st);
    }
    out.sort_by(|a, b| b.size.total_cmp(&a.size));
    out
}

/// The stretch of `unwalked` (its row, and its place among the row's) nearest point `p`, by its cells; None when there is none.
fn nearest_stretch(unwalked: &[(u32, Vec<Stretch>)], p: (f32, f32)) -> Option<(u32, usize)> {
    let d = |c: &(i32, i32)| ((c.0 as f32 + 0.5) * STRETCH_CELL - p.0).powi(2) + ((c.1 as f32 + 0.5) * STRETCH_CELL - p.1).powi(2);
    unwalked
        .iter()
        .flat_map(|(row, parts)| parts.iter().enumerate().map(move |(i, s)| (*row, i, s)))
        .map(|(row, i, s)| (s.cells.iter().map(d).fold(f32::MAX, f32::min), row, i))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, row, i)| (row, i))
}

/// One row of surfacemat.2da: its number, label, whether the game walks it, and whether it looks like water (`IsWater`, a
/// water sound or a label saying so).
#[derive(Clone, Debug)]
pub(crate) struct SurfaceRow {
    pub(crate) row: u32,
    pub(crate) label: String,
    pub(crate) walk: bool,
    pub(crate) water: bool,
}

/// surfacemat.2da's rows, from the module's haks or the game's own table; none without the game.
pub(crate) fn surface_rows() -> Vec<SurfaceRow> {
    let Some(table) = crate::models::game().ok().and_then(|g| g.table("surfacemat").ok()) else { return Vec::new() };
    let cell = |r: usize, c: &str| table.get(r, c).map(|v| v.trim().to_string()).filter(|v| v != "****");
    (0..table.rows.len())
        .map(|r| {
            let label = cell(r, "Label").unwrap_or_else(|| format!("row {r}"));
            let named = label.to_ascii_lowercase();
            SurfaceRow {
                row: r as u32,
                walk: cell(r, "Walk").as_deref() == Some("1"),
                water: cell(r, "IsWater").as_deref() == Some("1")
                    || cell(r, "Sound").as_deref() == Some("WT")
                    || named.contains("water")
                    || named.contains("swim"),
                label,
            }
        })
        .collect()
}

/// The rows the game walks that look like water, the likeliest for walked deep water first: one named for swimming, then deep,
/// then plain water, then any other.
fn walked_water_rows(rows: &[SurfaceRow]) -> Vec<&SurfaceRow> {
    let rank = |r: &SurfaceRow| {
        let l = r.label.to_ascii_lowercase();
        if l.contains("swim") {
            0
        } else if l.contains("deep") {
            1
        } else if l == "water" {
            2
        } else if l.contains("water") {
            3
        } else {
            4
        }
    };
    let mut out: Vec<&SurfaceRow> = rows.iter().filter(|r| r.walk && r.water).collect();
    out.sort_by_key(|r| (rank(r), r.row));
    out
}

/// One warning per connected stretch of ground on a surfacemat.2da row the plan walks but the game doesn't, with how many of the
/// stopped routes it stops (`stopped`: each stretch's, by row, as [`stretches`] orders them). For walked deep water, the rows
/// the module walks that look like water, the likeliest first (`rows`, `suggest`).
fn unwalked_warnings(
    hm: &heightmap::Heightmap,
    unwalked: &[(u32, Vec<Stretch>)],
    stopped: &std::collections::HashMap<(u32, usize), usize>,
) -> Vec<serde_json::Value> {
    let rows = surface_rows();
    let label = |row: u32| rows.get(row as usize).map_or_else(|| format!("row {row}"), |r| r.label.clone());
    let deep_row = heightmap::walks_deep_water().then(|| hm.export_settings().deep_water_surface);
    let short_row = heightmap::walks_deep_water().then(|| hm.export_settings().deep_water_short_surface).flatten();
    let water = walked_water_rows(&rows);
    let mut out = Vec::new();
    for (row, parts) in unwalked {
        let row = *row;
        let total: f32 = parts.iter().map(|p| p.size).sum();
        let named = label(row);
        for (k, part) in parts.iter().enumerate().filter(|(_, p)| p.size >= 1.0) {
            let routes = stopped.get(&(row, k)).copied().unwrap_or(0);
            let mut w = if deep_row == Some(row) {
                let fix = match water.first() {
                    Some(r) => format!(
                        "set Export's Surface row to {} ({}), a water row the module walks{}",
                        r.row,
                        r.label,
                        if water.len() > 1 {
                            format!(
                                " (others: {})",
                                water[1..].iter().map(|r| format!("{} {}", r.row, r.label)).collect::<Vec<_>>().join(", ")
                            )
                        } else {
                            String::new()
                        }
                    ),
                    None => format!("the module's surfacemat.2da walks no water row: set Walk to 1 on row {row} there"),
                };
                serde_json::json!({
                    "why": format!(
                        "deep water is exported as walked ground on surfacemat.2da row {row} ({named}), but the module's \
                         surfacemat.2da doesn't walk that row (Walk 0): creatures can't enter about {total:.0} m² of water, and \
                         routes the path nodes send across it stop. To fix it, {fix}; or set Deep water to Blocked"
                    ),
                    "rows": water.iter().map(|r| serde_json::json!({ "row": r.row, "label": r.label })).collect::<Vec<_>>(),
                    "suggest": water.first().map(|r| r.row),
                })
            } else if short_row == Some(row) {
                // (no row to suggest: the short swimmers' must be one the module's swimming tells from the deep one)
                serde_json::json!({
                    "why": format!(
                        "the water only short creatures swim is exported as walked ground on surfacemat.2da row {row} \
                         ({named}), but the module's surfacemat.2da doesn't walk that row (Walk 0): creatures can't enter about \
                         {total:.0} m² of water, and routes the path nodes send across it stop. To fix it, set Walk to 1 on row \
                         {row} in the module's surfacemat.2da, or clear Export's short swimmers' row"
                    ),
                    "short": true,
                })
            } else {
                serde_json::json!({
                    "why": format!(
                        "about {total:.0} m² of walkable ground is written with surfacemat.2da row {row} ({named}), which the \
                         game doesn't walk (Walk 0): creatures can't stand there. Paint it with a texture whose surface the game walks"
                    ),
                })
            };
            for (key, v) in [
                ("kind", serde_json::json!("unwalked_surface")),
                ("surface", row.into()),
                ("label", named.clone().into()),
                ("stretch", k.into()),
                ("area", part.size.into()),
                ("at", serde_json::json!([part.at.0, part.at.1])),
                ("routes", routes.into()),
            ] {
                w[key] = v;
            }
            out.push(w);
        }
    }
    out
}

/// The surfacemat.2da rows the game doesn't walk (`Walk` not 1) and their labels, from the module's haks or the game's own table;
/// none without the game.
pub(crate) fn unwalked_rows() -> std::collections::HashMap<u32, String> {
    surface_rows().into_iter().filter(|r| !r.walk).map(|r| (r.row, r.label)).collect()
}

/// A simulated route's outcome in a few words, for the route check's report and `sim-check`.
pub(crate) fn describe(r: &sim::SimResult) -> String {
    match &r.outcome {
        sim::Outcome::Direct => "direct line".into(),
        sim::Outcome::Complete => format!("complete, {} waypoints", r.waypoints.len()),
        sim::Outcome::Partial { why } => format!("partial line ({why})"),
        sim::Outcome::Failed { why } => format!("FAILED ({why})"),
        sim::Outcome::Grid => format!("grid path, {} waypoints", r.waypoints.len()),
    }
}

/// Where the module starts players: the built-in test terrain's spot, or for painted terrain the open ground nearest the area's
/// centre, on the largest piece of it that walks as one.
pub(super) fn start_point() -> [f32; 3] {
    if heightmap::current().is_none() {
        return [6.0, 20.0, 0.0];
    }
    let checked = checked_area();
    let kept: Vec<bool> = super::plan::original_walks().iter().map(Option::is_some).collect();
    let meshes: Vec<seams::TileMesh> = checked.walks.iter().enumerate().map(|(i, w)| tile_mesh(i, w)).collect();
    let conn = seams::Connectivity::with_loose(&meshes, TILE, &kept);
    let (w, h) = (tiles_x() as f32 * TILE, tiles_y() as f32 * TILE);
    let (x, y) = open_ground(&checked.area, &conn, w, h).unwrap_or((w / 2.0, h / 2.0));
    [x, y, super::walk_ground(x, y)]
}

/// The point nearest the middle of a `w` by `h` m area on its largest walkable piece, with a metre of walkable ground round it: a
/// sliver of shore or of a cave's rock has no room to stand. Failing that where a creature has room, then any walkable ground.
fn open_ground(area: &sim::Area, conn: &seams::Connectivity, w: f32, h: f32) -> Option<(f32, f32)> {
    let mut size = std::collections::HashMap::<usize, usize>::new();
    let mut on = Vec::new();
    for j in 0..(h * 2.0) as usize {
        for i in 0..(w * 2.0) as usize {
            let (x, y) = (i as f32 * 0.5 + 0.25, j as f32 * 0.5 + 0.25);
            if let Some(c) = conn.component(x, y) {
                *size.entry(c).or_default() += 1;
                on.push((x, y, c));
            }
        }
    }
    let largest = size.into_iter().max_by_key(|&(c, n)| (n, std::cmp::Reverse(c)))?.0;
    let far = |q: &(f32, f32, usize)| (q.0 - w / 2.0).hypot(q.1 - h / 2.0);
    on.sort_by(|a, b| (a.2 != largest).cmp(&(b.2 != largest)).then(far(a).total_cmp(&far(b))));
    let clear = |q: &&(f32, f32, usize)| {
        (0..8).all(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            conn.component(q.0 + a.cos(), q.1 + a.sin()) == Some(q.2)
        })
    };
    let room = |q: &&(f32, f32, usize)| sim::spawn::standing_spot(area, (q.0, q.1), 0.0, (0.0, 0.0, w, h)).is_some();
    let of_largest = on.iter().take_while(|q| q.2 == largest);
    of_largest
        .clone()
        .filter(clear)
        .find(room)
        .or_else(|| of_largest.clone().find(room))
        .or_else(|| on.iter().find(room))
        .or_else(|| on.first())
        .map(|q| (q.0, q.1))
}

/// What a tile's worst crossing costs the server in full, for the warning: what makes it costly.
struct CrossingCost {
    /// The search's work units, line tests and the planning calls they take (a creature's walk gets 100).
    units: i64,
    line_tests: u64,
    calls: i32,
    /// The tile's walkable walkmesh faces, and all of them.
    walkable: usize,
    faces: usize,
    /// How the walk ends ([`describe`]).
    outcome: String,
    /// Whether a creature has room to stand at each end.
    room: (bool, bool),
}

impl CrossingCost {
    fn why(&self) -> String {
        let ends = match self.room {
            (true, true) => String::new(),
            (false, false) => " Neither end has room for a creature to stand (each lies against non-walkable ground).".into(),
            (false, true) => " Its start has no room for a creature to stand (it lies against non-walkable ground).".into(),
            (true, false) => " Its end has no room for a creature to stand (it lies against non-walkable ground).".into(),
        };
        format!(
            "(The worst costs {} units in full: {} line tests, about {} of the 100 planning calls a walk gets; {}. The tile has {} \
             walkable faces of {}, each split in 16 for the search.){ends}",
            thousands(self.units),
            thousands(self.line_tests as i64),
            self.calls,
            self.outcome,
            self.walkable,
            self.faces
        )
    }
}

/// The export warning's words for a tile with `count` crossings over [`CROSSING_LIMIT`], `things` standing in it ([`standing_in`]):
/// on open ground it is those the search winds round, a tree or two being enough.
fn crossing_why(count: usize, things: &[String]) -> String {
    let which = if count == 1 { "one way across it costs".to_string() } else { format!("{count} ways across it each cost") };
    let cost = format!("{which} the search over {} units of work, more than it allows", thousands(CROSSING_LIMIT));
    if things.is_empty() {
        return format!(
            "the walkable ground inside this tile is too winding for NWN's in-tile search (a U-shaped or narrow passage): {cost}; \
             straighten or widen it"
        );
    }
    let mut kinds: Vec<&str> = things.iter().map(String::as_str).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let more = if kinds.len() > 4 { ", ..." } else { "" };
    let (what, end) = if things.len() == 1 {
        ("one thing stands".to_string(), "move it or take it away")
    } else {
        (format!("{} things stand", things.len()), "move or take away one")
    };
    format!(
        "NWN's in-tile search has too much to wind round inside this tile, where {what} in the way ({}{more}): {cost}; {end}, or widen \
         the way past",
        kinds[..kinds.len().min(4)].join(", ")
    )
}

/// The models of the objects that block the way in tile `t`, by its south-west corner (`tx`, `ty`), as they were placed.
fn standing_in(hm: &heightmap::Heightmap, scene: Option<&objects::Scene>, tx: f32, ty: f32) -> Vec<String> {
    let Some(scene) = scene else { return Vec::new() };
    let within =
        |t: &[[f32; 2]; 3]| [(0, tx), (1, ty)].into_iter().all(|(c, lo)| t.iter().any(|p| p[c] > lo) && t.iter().any(|p| p[c] < lo + TILE));
    // (the scene has the area's own objects first, in order)
    hm.objects
        .iter()
        .zip(&scene.objects)
        .filter(|(o, p)| (o.solid || p.placeable) && !p.halo && p.footprint.iter().any(within))
        .map(|(o, _)| o.model.clone())
        .collect()
}

/// What the one-line summaries add for `n` routes too long for one click ("" for none).
pub(crate) fn long_note(n: usize) -> String {
    if n == 0 { String::new() } else { format!(" (and {n} in shorter clicks)") }
}

/// A report's routes as the editor counts them: one that shorter clicks complete works ("400 of 400 routes work (68 of them in
/// shorter clicks)").
pub(crate) fn routes_work(report: &serde_json::Value) -> String {
    let n = |k: &str| report["routes"][k].as_u64().unwrap_or(0);
    let (ok, long, total) = (n("ok"), n("long"), n("total"));
    let clicks = if long == 0 { String::new() } else { format!(" ({long} of them in shorter clicks)") };
    format!("{} of {total} routes work{clicks}", ok + long)
}

/// `n` with commas between thousands.
fn thousands(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Where planning closed a passage (see `export`): places where ground joined before path nodes were fitted is apart after. Either the
/// ground between was made unwalkable (a patch bordering two now-separate pieces), or both sides are still walkable but no longer
/// joined across a tile edge. One point a place (cuts within 3 m merged).
fn closed_passages(before: &seams::Connectivity, conn: &seams::Connectivity, aw: f32, ah: f32) -> Vec<(f32, f32)> {
    let step = 0.5;
    let (w, h) = ((aw / step) as usize, (ah / step) as usize);
    let at = |i: usize, j: usize| (((i as f32 + 0.5) * step).min(aw - 0.01), ((j as f32 + 0.5) * step).min(ah - 0.01));
    let was: Vec<Option<usize>> = (0..w * h)
        .map(|k| {
            let (x, y) = at(k % w, k / w);
            before.component(x, y)
        })
        .collect();
    let now: Vec<Option<usize>> = (0..w * h)
        .map(|k| {
            let (x, y) = at(k % w, k / w);
            conn.component(x, y)
        })
        .collect();
    let mut cuts: Vec<(f32, f32)> = Vec::new();
    // Neighbours still walkable, joined before, apart now.
    for k in 0..w * h {
        let (i, j) = (k % w, k / w);
        for q in [(i + 1 < w).then(|| k + 1), (j + 1 < h).then(|| k + w)].into_iter().flatten() {
            if let (Some(a), Some(b), Some(c), Some(d)) = (was[k], was[q], now[k], now[q])
                && a == b
                && c != d
            {
                let ((x0, y0), (x1, y1)) = (at(i, j), at(q % w, q / w));
                cuts.push(((x0 + x1) / 2.0, (y0 + y1) / 2.0));
            }
        }
    }
    // Patches made unwalkable between two pieces now apart.
    let removed: Vec<bool> = (0..w * h).map(|k| was[k].is_some() && now[k].is_none()).collect();
    let mut seen = vec![false; w * h];
    for start in 0..w * h {
        if !removed[start] || seen[start] {
            continue;
        }
        let (mut patch, mut stack, mut beside) = (Vec::new(), vec![start], std::collections::BTreeSet::new());
        seen[start] = true;
        while let Some(k) = stack.pop() {
            patch.push(k);
            let (i, j) = (k % w, k / w);
            let around = [(i > 0).then(|| k - 1), (i + 1 < w).then(|| k + 1), (j > 0).then(|| k - w), (j + 1 < h).then(|| k + w)];
            for q in around.into_iter().flatten() {
                if removed[q] {
                    if !seen[q] {
                        seen[q] = true;
                        stack.push(q);
                    }
                } else if let (Some(c), Some(r)) = (now[q], was[q]) {
                    beside.insert((r, c));
                }
            }
        }
        let parts: Vec<&(usize, usize)> = beside.iter().collect();
        if patch.len() >= 4 && parts.iter().any(|a| parts.iter().any(|b| a.0 == b.0 && a.1 != b.1)) {
            let (sx, sy) = patch.iter().fold((0.0, 0.0), |(sx, sy), &k| {
                let (x, y) = at(k % w, k / w);
                (sx + x, sy + y)
            });
            cuts.push((sx / patch.len() as f32, sy / patch.len() as f32));
        }
    }
    // One point a place.
    let mut places: Vec<(f32, f32, usize)> = Vec::new();
    for (x, y) in cuts {
        match places.iter_mut().find(|p| ((p.0 / p.2 as f32 - x).powi(2) + (p.1 / p.2 as f32 - y).powi(2)).sqrt() < 3.0) {
            Some(p) => {
                p.0 += x;
                p.1 += y;
                p.2 += 1;
            }
            None => places.push((x, y, 1)),
        }
    }
    places.into_iter().map(|(x, y, c)| (x / c as f32, y / c as f32)).collect()
}

/// Generates a painted terrain's hak and module (in its build folder, [`Work`]) and checks it with the simulator, writing
/// report.json: how many random routes the engine completes, walkable coverage, and warnings with area coordinates (routes the engine
/// fails, in-tile crossings too expensive for it). Then installs the module in the user folder's `modules/` (see [`super::install`]);
/// the report says where.
pub(crate) fn export(json: &std::path::Path, before: &super::install::Before) -> Result<serde_json::Value> {
    /// Ends the progress as failed unless the export got through (an error or a panic).
    struct Ends(bool);
    impl Drop for Ends {
        fn drop(&mut self) {
            super::progress::end(self.0);
        }
    }
    super::progress::begin();
    let clock = std::time::Instant::now();
    let mut ends = Ends(false);
    let work = Work::new(json)?;
    let mut report = super::plan::as_export(|| analyse(json, Some(&work.dir)))?;
    // (The last point it can stop at: installing replaces the module.)
    super::progress::step("installing")?;
    super::install::install(json, before, &mut report, &work.dir)?;
    // How long it took, for the editor's Export dialog beside its estimate.
    report["seconds"] = ((clock.elapsed().as_secs_f64() * 10.0).round() / 10.0).into();
    ends.0 = true;
    if let Some(m) = report["installed_module"].as_str() {
        progress!("  installed {m}");
    }
    Ok(report)
}

/// The export's analysis alone (the editor's Check paths): the same planning, route simulation and warnings, no files built.
pub(crate) fn check(json: &std::path::Path) -> Result<serde_json::Value> {
    analyse(json, None)
}

/// Where [`export`] builds (`--work-dir`; None: a folder of its own for each export, removed after). Set by the command line.
static WORK_DIR: std::sync::RwLock<Option<std::path::PathBuf>> = std::sync::RwLock::new(None);

/// Has every export build its hak and module in `dir`, kept after, rather than in a folder of its own removed after.
pub(crate) fn set_work_dir(dir: Option<std::path::PathBuf>) {
    *WORK_DIR.write().unwrap_or_else(std::sync::PoisonError::into_inner) = dir;
}

/// An export's build folder: `--work-dir`'s, or one of its own beside its header (`.work/<name>-<process>-<n>`), so two exports
/// of the same area at once don't build over each other. Its own is removed when dropped, unless the module is only there (no
/// user folder to install it in: the browser build hands it out from there).
struct Work {
    dir: std::path::PathBuf,
    remove: bool,
}

impl Work {
    fn new(json: &std::path::Path) -> Result<Work> {
        if let Some(dir) = WORK_DIR.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            std::fs::create_dir_all(&dir)?;
            return Ok(Work { dir, remove: false });
        }
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stem = json.file_stem().map_or_default(|s| s.to_string_lossy().into_owned());
        let root = json.parent().unwrap_or(std::path::Path::new(".")).join(".work");
        std::fs::create_dir_all(&root)?;
        loop {
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = root.join(format!("{stem}-{}-{n}", crate::pid()));
            // (create_dir fails on one that is there: a folder left by an earlier process with this id isn't shared)
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Work { dir, remove: crate::workspace::nwn_user_dir().is_some() }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if self.remove {
            let _ = std::fs::remove_dir_all(&self.dir);
            if let Some(root) = self.dir.parent() {
                // (only when empty: another export may be building beside it)
                let _ = std::fs::remove_dir(root);
            }
        }
    }
}

/// Loads a painted terrain, builds its hak and module when `build`, and
/// analyses its pathing: the report (also written as report.json when built).
fn analyse(json: &std::path::Path, work: Option<&std::path::Path>) -> Result<serde_json::Value> {
    let build = work.is_some();
    let clock = std::time::Instant::now();
    let lap = |what: &str| {
        if std::env::var_os("LS_TIMING").is_some() {
            progress!("{:>7.2}s {what}", clock.elapsed().as_secs_f32());
        }
    };
    let hm = heightmap::load(json)?;
    // (Its import, if it was made by one, may be beside it rather than in the exports folder: `paint::import_dir`.)
    crate::paint::set_area_folder(json.parent().map(std::path::Path::to_path_buf));
    lap("load");
    // Models this install lacks (an area from another, or the web demo): those objects block nothing and aren't baked.
    let missing_models = objects::missing();
    let out = work
        .map_or_else(|| json.parent().unwrap_or(std::path::Path::new(".")).join(format!("{}_nwn", hm.name)), std::path::Path::to_path_buf);
    if build {
        std::fs::create_dir_all(&out)?;
        generate(&out, Some(""))?;
        super::progress::step("routes")?;
    }
    let (aw, ah) = (tiles_x() as f32 * TILE, tiles_y() as f32 * TILE);
    let Checked { area, digest, unwalked, walked, walks } = checked_area();
    let unwalked: Vec<(u32, Vec<Stretch>)> = unwalked.iter().map(|(&row, faces)| (row, stretches(faces))).collect();
    lap("setup");
    if let Some(clicks) = std::env::var_os("LS_SIM_CLICKS") {
        crate::research::sim_clicks(&area, std::path::Path::new(&clicks))?;
        return Ok(serde_json::json!({}));
    }
    let plan = area_plan();
    lap("plan");
    // Truth: the walkmesh's own connectivity (what a creature could walk).
    let meshes: Vec<seams::TileMesh> = plan.0.iter().enumerate().map(|(i, w)| tile_mesh(i, w)).collect();
    // (An import's original tiles kept as they were: their own walkmeshes, before and after.)
    // (And a rebuilt tile walking as its original does, on the original's walkmesh: `plan::original_walks`.)
    let kept: Vec<bool> = super::plan::original_walks().iter().map(Option::is_some).collect();
    let conn = seams::Connectivity::with_loose(&meshes, TILE, &kept);
    // And before path nodes were fitted: what the builder drew.
    let raw: Vec<seams::TileMesh> = (0..tiles_x() * tiles_y())
        .map(|i| if kept[i] { tile_mesh(i, &plan.0[i]) } else { tile_mesh(i, &walkmesh_raw(i % tiles_x(), i / tiles_x())) })
        .collect();
    let before = seams::Connectivity::with_loose(&raw, TILE, &kept);
    lap("connectivity");
    let max_slope = (1.0 - WALKABLE_NZ * WALKABLE_NZ).sqrt() / WALKABLE_NZ;
    // (Walkable tops as the walkmesh has them.)
    let ground: Vec<(f32, bool)> = {
        let (w, h) = ((aw / 0.5) as usize + 1, (ah / 0.5) as usize + 1);
        in_parallel(&(0..w * h).collect::<Vec<_>>(), |i| super::terrain::walk_point((i % w) as f32 * 0.5, (i / w) as f32 * 0.5, 0.5))
    };
    let at = |x: f32, y: f32| ground[(y / 0.5).round() as usize * ((aw / 0.5) as usize + 1) + (x / 0.5).round() as usize];
    let reach = oracle::Reach::new(aw, ah, 0.5, max_slope, |x, y| at(x, y).0, |x, y| at(x, y).1);
    let (mut truly, mut covered) = (0usize, 0usize);
    for j in 0..reach.h {
        for i in 0..reach.w {
            if reach.comp[j * reach.w + i] >= 0 {
                truly += 1;
                let (x, y) = ((i as f32 * reach.step).clamp(0.01, aw - 0.01), (j as f32 * reach.step).clamp(0.01, ah - 0.01));
                covered += usize::from(conn.component(x, y).is_some());
            }
        }
    }
    lap("reach");
    let mut warnings = Vec::new();
    let (mut ok, mut total) = (0, 0);
    let pairs_n = (tiles_x() * tiles_y() * 4).clamp(40, 400);
    let wide = reach.wide(1);
    if let Ok(v) = std::env::var("LS_CHECK_MAP") {
        // "x0,y0,x1,y1": the ground there, every 0.5 m (rows north first): '#' not walkable, '.' walkable and joined in the walkmesh,
        // 'o' walkable but not in it (lost by the generator).
        let q: Vec<f32> = v.split(',').filter_map(|t| t.trim().parse().ok()).collect();
        if q.len() == 4 {
            let mut y = q[3];
            while y >= q[1] {
                let mut row = format!("{y:6.1} ");
                let mut x = q[0];
                while x <= q[2] {
                    row.push(if reach.at(x, y) < 0 {
                        '#'
                    } else if before.component(x, y).is_some() {
                        '.'
                    } else {
                        'o'
                    });
                    x += 0.5;
                }
                progress!("{row}");
                y -= 0.5;
            }
        }
    }
    if let Ok(v) = std::env::var("LS_CHECK_PAIR") {
        // "x0,y0,x1,y1": which of the pairing rules join the two points.
        let q: Vec<f32> = v.split(',').filter_map(|t| t.trim().parse().ok()).collect();
        if q.len() == 4 {
            progress!(
                "pair: reach {} {} | before {:?} {:?} | wide {} {} | after {:?} {:?}",
                reach.at(q[0], q[1]),
                reach.at(q[2], q[3]),
                before.component(q[0], q[1]),
                before.component(q[2], q[3]),
                wide.at(q[0], q[1]),
                wide.at(q[2], q[3]),
                conn.component(q[0], q[1]),
                conn.component(q[2], q[3])
            );
        }
    }
    let pairs: Vec<_> = oracle::pairs(&reach, aw, ah, TILE, pairs_n, 1)
        .into_iter()
        // Ground the builder joined (by its slopes and what blocks it, through a passage a creature fits, not a sliver along a wall or
        // the area's edge), however the tiles came out: a room the walkmesh or the planning cut off fails here, as in the game.
        .filter(|p| {
            let (a, b) = (wide.at(p.from.0, p.from.1), wide.at(p.to.0, p.to.1));
            a >= 0 && a == b
        })
        .filter(|p| conn.component(p.from.0, p.from.1).is_some() && conn.component(p.to.0, p.to.1).is_some())
        .collect();
    let routes = if std::env::var_os("LS_DEBUG_ROUTES").is_some() {
        in_parallel(&pairs.iter().collect::<Vec<_>>(), |p| {
            progress!("route ({:.2},{:.2}) -> ({:.2},{:.2})", p.from.0, p.from.1, p.to.0, p.to.1);
            let r = sim::area::simulate(&area, &sim::Query::player(p.from, p.to), false);
            progress!("done  ({:.2},{:.2}) -> ({:.2},{:.2})", p.from.0, p.from.1, p.to.0, p.to.1);
            r
        })
    } else {
        let ends: Vec<_> = pairs.iter().map(|p| (p.from, p.to)).collect();
        simulate_clicks(&area, digest, &ends)
    };
    let mut failed = Vec::new();
    // Every route checked, with its ends and where the simulator stops it: an outside run (a robot walking them in the game) compares
    // each one, not only the failures.
    let mut checked = Vec::new();
    for (p, r) in pairs.iter().zip(routes) {
        total += 1;
        let arrived = ((r.end.0 - p.to.0).powi(2) + (r.end.1 - p.to.1).powi(2)).sqrt() < 1.5;
        checked.push(serde_json::json!({
            "from": [p.from.0, p.from.1], "to": [p.to.0, p.to.1], "end": [r.end.0, r.end.1], "arrived": arrived,
            "outcome": describe(&r),
        }));
        if arrived {
            ok += 1;
        } else {
            failed.push((checked.len() - 1, p, r));
        }
    }
    lap("routes");
    // A failed route that shorter clicks along the way complete is too long for one click, not blocked: its own list, apart from
    // the warnings, with how many clicks.
    let clicks = in_parallel(&failed.iter().map(|(_, p, _)| (p.from, p.to)).collect::<Vec<_>>(), |(from, to)| {
        super::hops::hops(&area, &wide, &conn, from, to)
    });
    // The stopped routes that arrive with every surface row walked stop at ground the game doesn't walk: each is put with the
    // stretch of it nearest where it stops, so the editor can show one marker for the stretch rather than one for each route.
    let blocked: Vec<usize> = (0..failed.len()).filter(|&k| clicks[k].is_none()).collect();
    let mut cause: std::collections::HashMap<usize, (u32, usize)> = Default::default();
    if let Some((plain, plain_digest)) = &walked {
        let ends: Vec<_> = blocked.iter().map(|&k| (failed[k].1.from, failed[k].1.to)).collect();
        for (&k, r) in blocked.iter().zip(simulate_clicks(plain, *plain_digest, &ends)) {
            let to = failed[k].1.to;
            if (r.end.0 - to.0).hypot(r.end.1 - to.1) >= 1.5 {
                continue;
            }
            let near = nearest_stretch(&unwalked, failed[k].2.end);
            if let Some(near) = near {
                cause.insert(k, near);
            }
        }
    }
    let mut stopped: std::collections::HashMap<(u32, usize), usize> = Default::default();
    for near in cause.values() {
        *stopped.entry(*near).or_default() += 1;
    }
    let mut long_routes = Vec::new();
    for (k, ((at, p, r), clicks)) in failed.into_iter().zip(clicks).enumerate() {
        let mut route = serde_json::json!({
            "kind": "failed_route", "from": [p.from.0, p.from.1], "to": [p.to.0, p.to.1],
            "stops_at": [r.end.0, r.end.1], "why": describe(&r),
        });
        match clicks {
            Some(points) => {
                let n = points.len();
                // The points to click, in order (the goal last), so an outside run can walk the route as the check did.
                checked[at]["waypoints"] = points.iter().map(|p| serde_json::json!([p.0, p.1])).collect::<Vec<_>>().into();
                route["kind"] = "long_route".into();
                route["clicks"] = n.into();
                route["why"] = format!(
                    "too long for one click ({}): NWN's route search gives up when the way is about 20 tiles longer than going \
                     straight there, so one click stops here; {n} shorter clicks get there",
                    describe(&r)
                )
                .into();
                long_routes.push(route);
            }
            None => {
                if let Some(&(row, stretch)) = cause.get(&k) {
                    route["cause"] = "unwalked_surface".into();
                    route["surface"] = row.into();
                    route["stretch"] = stretch.into();
                }
                warnings.push(route);
            }
        }
    }
    warnings.splice(0..0, unwalked_warnings(&hm, &unwalked, &stopped));
    // (not of a puddle)
    for (at, size) in hm.shoreless().into_iter().filter(|w| w.1 >= 10.0) {
        warnings.push(serde_json::json!({
            "kind": "water_without_shore", "at": at, "area": size,
            "why": format!(
                "about {size:.0} m² of water to dive in has no shore a creature can walk in from, so its diving floor lies at full \
                 depth everywhere: slope a bank down into it, or bring players in by a door or a script"
            ),
        }));
    }
    lap("long routes");
    // Each bridge walked end to end, from 3 m before one end to 3 m past the other: on its deck layer where it has stacked tiles
    // (stack.rs), else on the area's own walkmesh, its deck pressed into it.
    let bridges: Vec<serde_json::Value> = {
        let ends: Vec<((f32, f32), (f32, f32))> = hm.bridges.iter().map(|b| b.walk_ends(3.0)).collect();
        let crossed: Vec<bool> = match super::stack::layers() {
            Some(l) => l.crossed.clone(),
            None => simulate_clicks(&area, digest, &ends)
                .iter()
                .zip(&ends)
                .map(|(r, (_, to))| (r.end.0 - to.0).hypot(r.end.1 - to.1) < 1.5)
                .collect(),
        };
        ends.iter()
            .zip(crossed)
            .enumerate()
            .map(|(k, ((from, to), crossed))| {
                if !crossed {
                    // A deck left to slope from bank to bank, steeper than the walkmesh's slope limit, has no walkable faces.
                    let b = &hm.bridges[k];
                    let why = if b.deck.is_none() && (b.z[1] - b.z[0]).abs() > max_slope * b.length() {
                        format!(
                            "this bridge slopes {:.0} degrees from bank to bank, steeper than the {:.0} creatures walk: give it \
                             a Deck height, or move its ends onto banks nearer the same height",
                            ((b.z[1] - b.z[0]).abs() / b.length()).atan().to_degrees(),
                            max_slope.atan().to_degrees()
                        )
                    } else {
                        "the game's pathfinding can't walk this bridge from one bank to the other: move its ends onto ground \
                         creatures stand on, widen it, or lower its deck nearer the banks"
                            .to_string()
                    };
                    warnings.push(serde_json::json!({
                        "kind": "bridge_not_crossed", "bridge": k, "from": [from.0, from.1], "to": [to.0, to.1], "why": why,
                    }));
                }
                serde_json::json!({ "from": [from.0, from.1], "to": [to.0, to.1], "crossed": crossed })
            })
            .collect()
    };
    // (the players' clients refuse the click: the walks above, the server's, don't see it)
    for &i in super::stack::layers().iter().flat_map(|l| &l.cut) {
        let at = [(i % tiles_x()) as f32 * TILE + TILE / 2.0, (i / tiles_x()) as f32 * TILE + TILE / 2.0];
        warnings.push(serde_json::json!({
            "kind": "bridge_clicks", "tile": [i % tiles_x(), i / tiles_x()], "at": at,
            "why": format!(
                "players' clicks onto or under the bridge near ({:.0}, {:.0}) may be refused from some sides: no path node the game \
                 has joins every way on and off it there. Move the bridge a few metres or turn it a little, and check the paths again",
                at[0], at[1]
            ),
        }));
    }
    // Entrances whose ground was changed since they were carved: the walkmesh keeps a floor only where the ground is near it.
    for e in &hm.entrances {
        let Some((at, gap)) = super::entrance::off_ground(e, hm.spacing, &|x, y| hm.at(x, y)) else { continue };
        let (how, then) = if gap > 0.0 {
            ("under", "creatures walk on the ground there, not on the floor. Raise the ground back to the floor")
        } else {
            ("over", "creatures walk under the ground there, on the floor. Lower the ground back to the floor")
        };
        warnings.push(serde_json::json!({
            "kind": "entrance_floor_off_ground", "entrance": e.id, "at": at, "floor": e.floor, "gap": gap,
            "why": format!(
                "entrance {}'s floor, at {:.1} m, no longer matches the ground: at ({:.1}, {:.1}) the ground is {:.1} m {how} it, so \
                 {then}, or take the entrance out and carve it again",
                e.id, e.floor, at[0], at[1], gap.abs()
            ),
        }));
    }
    // Each entrance walked from where its approach starts (the foot of its steps, the head of its stair, a sinkhole's
    // rim) to 0.8 m before its door.
    let entrances: Vec<serde_json::Value> = {
        let ends: Vec<((f32, f32), (f32, f32))> = hm.entrances.iter().map(|e| (e.outside(), e.before_door())).collect();
        let walked = simulate_clicks(&area, digest, &ends);
        hm.entrances
            .iter()
            .zip(ends.iter().zip(walked))
            .map(|(e, ((from, to), r))| {
                let short = (r.end.0 - to.0).hypot(r.end.1 - to.1);
                let reached = short < 1.5;
                if !reached {
                    let why = format!(
                        "the game's pathfinding can't walk from outside entrance {} to its door: it stops {short:.1} m short, at \
                         ({:.1}, {:.1}). Clear what stands in its mouth, make it wider, or give it a gentler approach",
                        e.id, r.end.0, r.end.1
                    );
                    warnings.push(serde_json::json!({
                        "kind": "entrance_not_reached", "entrance": e.id, "from": [from.0, from.1], "to": [to.0, to.1],
                        "stops_at": [r.end.0, r.end.1], "why": why,
                    }));
                }
                serde_json::json!({ "id": e.id, "from": [from.0, from.1], "to": [to.0, to.1], "reached": reached })
            })
            .collect()
    };
    let gates = gate_walks(&hm, &area, digest, &wide, &conn);
    warnings.extend(gates.iter().filter(|g| g["why"].is_string()).cloned());
    lap("gates");
    let fixed = fixed_routes(&hm, &area, digest, &wide, &conn, aw, ah);
    lap("fixed places");
    let apart = apart_ground(&hm, &area, digest, &wide, &conn, aw, ah);
    lap("ground apart");
    // One warning per tile with crossings over the limit: its worst, how many, and what that one costs the server in full.
    let all: Vec<usize> = (0..tiles_x() * tiles_y()).collect();
    let mut per_tile: std::collections::BTreeMap<usize, ((f32, f32), (f32, f32), usize)> = Default::default();
    // (On the walkmeshes the game searches, as the full cost below is.)
    for (units, t, from, to) in tile_crossings_in(&area, digest, &plan.1, &all, CROSSING_LIMIT) {
        if units > CROSSING_LIMIT {
            per_tile.entry(t).or_insert((from, to, 0)).2 += 1;
        }
    }
    let worst: Vec<_> = per_tile.iter().map(|(_, &(from, to, _))| (from, to)).collect();
    let full = in_parallel(&worst, |(from, to)| sim::area::simulate(&area, &sim::Query::new(from, to), false));
    let scene = objects::scene();
    for ((t, (from, to, count)), r) in per_tile.into_iter().zip(full) {
        let w = &walks[t];
        let walkable = w.faces.iter().filter(|(_, m)| *m != MAT_NONWALK).count();
        let (tx, ty) = ((t % tiles_x()) as f32 * TILE, (t / tiles_x()) as f32 * TILE);
        let things = standing_in(&hm, scene.as_deref(), tx, ty);
        let room = |p: (f32, f32)| sim::spawn::standing_spot(&area, p, 0.0, (tx, ty, tx + TILE, ty + TILE)).is_some();
        let cost = CrossingCost {
            units: r.stats.intra_used,
            line_tests: r.stats.intra_lines,
            calls: r.stats.calls,
            walkable,
            faces: w.faces.len(),
            outcome: describe(&r),
            room: (room(from), room(to)),
        };
        warnings.push(serde_json::json!({
            "kind": "expensive_crossing", "tile": [t % tiles_x(), t / tiles_x()],
            "from": [from.0, from.1], "to": [to.0, to.1], "over": CROSSING_LIMIT, "crossings": count,
            "units": cost.units, "line_tests": cost.line_tests, "calls": cost.calls, "walkable_faces": cost.walkable,
            "faces": cost.faces, "outcome": cost.outcome, "room": [cost.room.0, cost.room.1],
            "why": format!("{} {}", crossing_why(count, &things), cost.why()),
        }));
    }
    lap("crossings");
    // Passages planning closed: ground walkable before path nodes were fitted, made unwalkable by them, that alone joined ground on
    // either side (a gap between obstacles at a tile corner, say). The routes above can't show it: they only pair points the final
    // ground joins.
    for at in closed_passages(&before, &conn, aw, ah) {
        warnings.push(serde_json::json!({
            "kind": "closed_passage", "at": [at.0, at.1],
            "why": "the game's tile pathfinding has no way through here, so the export made it unwalkable: this gap is closed (move \
                    or widen it, away from tile corners and edges)",
        }));
    }
    lap("closed passages");
    // The particle placements: what was skipped, and the live particle count the editor shows.
    let ambience = super::ambience_plan(false);
    warnings.extend(ambience.warnings());
    let faces_max = plan.0.iter().map(|w| w.faces.len()).max().unwrap_or(0);
    let report = serde_json::json!({
        "name": hm.name,
        "hak": format!("{}.hak", hak_name()),
        "module": out.join(format!("{}.mod", hak_name())),
        "tiles": tiles_x(),
        "tilesY": tiles_y(),
        "faces_max": faces_max,
        "coverage": covered as f32 / truly.max(1) as f32,
        "routes": { "ok": ok, "total": total, "long": long_routes.len() },
        "long_routes": long_routes,
        "checked_routes": checked,
        "bridges": bridges,
        "entrances": entrances,
        "gates": gates,
        "fixed": fixed,
        "apart": apart,
        "start": start_point(),
        "warnings": warnings,
        "ambience": ambience.report(),
        "missing_models": missing_models,
        "ground": super::ground_report(&hm, build),
        // What the area's export settings were, the debugging switches applied (crate::export_settings).
        "export_settings": hm.export_settings().report(),
        // An import's original tiles: how many stay the original tileset's own, and why not more.
        "original": crate::keep::plan().map(|k| serde_json::json!({
            "tileset": k.tileset, "kept": k.count(), "rebuilt": tiles_x() * tiles_y() - k.count(), "notes": k.notes,
            "unread": k.unread.as_ref().map(|u| serde_json::json!({ "tiles": u.tiles, "haks": u.haks, "line": u.line(&k.tileset) })),
        })),
    });
    if !build {
        return Ok(report);
    }
    std::fs::write(out.join("report.json"), serde_json::to_string_pretty(&report)?)?;
    progress!(
        "export {}: {}x{} tiles, routes {ok}/{total}{}, coverage {:.1}%, {} warnings -> {}",
        hm.name,
        tiles_x(),
        tiles_y(),
        long_note(long_routes.len()),
        100.0 * covered as f32 / truly.max(1) as f32,
        report["warnings"].as_array().map_or(0, Vec::len),
        out.join("report.json").display()
    );
    if let Some(line) = crate::keep::unread_line(&report) {
        progress!("  {line}");
    }
    Ok(report)
}

/// Each wall's gate walked to and from both its sides, from [`GATE_FROM`] m off all round, and a ring's middle to and from the
/// ground all round the ring. Tiles join only at fixed points along their edges, so a gate that opens beside one can be passed by
/// the ground and missed by the game, and the random routes seldom pair points either side of it. A gate many walks miss gets the
/// warning `gate_not_reached` (its `why`).
fn gate_walks(
    hm: &heightmap::Heightmap,
    area: &sim::Area,
    digest: [u8; 20],
    wide: &oracle::Reach,
    conn: &seams::Connectivity,
) -> Vec<serde_json::Value> {
    type At = (f32, f32);
    let piece = |(x, y): At| conn.component(x, y).map(|_| wide.at(x, y)).filter(|p| *p >= 0);
    // `goals` to and from the ground `far` m round `middle`.
    let round = |goals: &[At], middle: At, far: f32| -> Vec<(At, At)> {
        (0..GATE_ROUND)
            .map(|k| ((k as f32 + 0.5) * std::f32::consts::TAU / GATE_ROUND as f32).sin_cos())
            .map(|(s, c)| (middle.0 + far * c, middle.1 + far * s))
            .flat_map(|from| goals.iter().map(move |g| (from, *g)))
            .filter(|(from, goal)| piece(*from).is_some() && piece(*from) == piece(*goal))
            .flat_map(|(a, b)| [(a, b), (b, a)])
            .collect()
    };
    let short = |ends: &[(At, At)]| {
        let walked = simulate_clicks(area, digest, ends);
        walked.iter().zip(ends).filter(|(r, (_, to))| (r.end.0 - to.0).hypot(r.end.1 - to.1) >= 1.5).count()
    };
    let mut out = Vec::new();
    for w in hm.walls.iter().filter(|w| !w.gates.is_empty()) {
        // (Those past the area's edge, on a canvas's piece, are the neighbour's to check.)
        let [aw, ah] = hm.size();
        let mut gates = crate::wall::doorsteps(w);
        gates.retain(|(_, steps)| steps.iter().all(|p| (0.0..aw).contains(&p.0) && (0.0..ah).contains(&p.1)));
        let inside = crate::wall::ring(w).map(|(middle, far)| round(&[middle], middle, far + GATE_FROM / 2.0));
        let inside = inside.map_or((0, 0), |ends| (short(&ends), ends.len()));
        // (Its middle ground the builder joined to the gate, but the tiles don't: no walk to it to try.)
        let shut = crate::wall::ring(w).is_some_and(|(m, _)| {
            wide.at(m.0, m.1) >= 0
                && conn.component(m.0, m.1).is_none()
                && gates.iter().any(|(_, [a, b])| [a, b].iter().any(|p| wide.at(p.0, p.1) == wide.at(m.0, m.1)))
        });
        for (gate, [a, b]) in &gates {
            let (a, b) = (*a, *b);
            let at = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let named = if w.id > 0 { format!("gate {gate} of wall {}", w.id) } else { format!("a wall's gate {gate}") };
            let open = piece(a).is_some() && piece(a) == piece(b);
            let mut ends = vec![(a, b), (b, a)];
            ends.extend(round(&[a, b], at, GATE_FROM));
            let (missed, walks) = if open { (short(&ends), ends.len()) } else { (ends.len(), ends.len()) };
            let many = |(missed, walks): (usize, usize)| missed * GATE_MISSES > walks;
            let slide =
                "the game's tiles join only at fixed points along their edges. Slide it a metre or two along the wall and check again";
            let why = if !open {
                Some(format!("nothing can walk through {named}: clear what stands in it, or move it along the wall"))
            } else if shut {
                Some(format!(
                    "the ground inside the ring is cut off from {named}: the game's tiles can't join both it and the ground outside there. \
                     Move the ring a metre or two and check again"
                ))
            } else if many((missed, walks)) {
                Some(format!("{missed} of {walks} walks to and from {named} stop short: {slide}"))
            } else if many(inside) {
                let ring = if gates.len() > 1 { "one of the ring's gates" } else { "it" };
                Some(format!(
                    "{} of {} walks in and out by {named} stop short: {}",
                    inside.0,
                    inside.1,
                    slide.replacen("Slide it", &format!("Slide {ring}"), 1)
                ))
            } else {
                None
            };
            let mut j = serde_json::json!({
                "wall": w.id, "gate": gate, "at": [at.0, at.1],
                "walks": walks + inside.1, "arrived": walks + inside.1 - missed - inside.0,
            });
            if let Some(why) = why {
                j["kind"] = "gate_not_reached".into();
                j["why"] = why.into();
            }
            out.push(j);
        }
    }
    out
}

/// How far (m) from a gate its walks start, and in how many directions.
const GATE_FROM: f32 = 10.0;
const GATE_ROUND: usize = 8;
/// A gate that more than one walk in this many misses is warned of.
const GATE_MISSES: usize = 8;

/// The places a player comes in and goes out by: waypoints, transition triggers (a canvas's crossings), cave entrances' mouths
/// and the start point, by tag. A trigger is taken 2 m in from the area's edge at most, where a route to it ends.
fn fixed_places(hm: &heightmap::Heightmap, aw: f32, ah: f32) -> Vec<(String, (f32, f32))> {
    let mut out = Vec::new();
    for t in &hm.things {
        let tag = t.tag.clone().unwrap_or_else(|| format!("thing {}", t.id));
        match t.kind {
            mg_rules::ObjectKind::Waypoint => out.push((tag, (t.x, t.y))),
            mg_rules::ObjectKind::Trigger
                if !t.outline.is_empty() && t.fields.iter().any(|(k, v)| k == "Type" && v.as_i64() == Some(1)) =>
            {
                let n = t.outline.len() as f32;
                let (x, y) = (t.outline.iter().map(|q| q[0]).sum::<f32>() / n, t.outline.iter().map(|q| q[1]).sum::<f32>() / n);
                out.push((tag, (x.clamp(2.0, aw - 2.0), y.clamp(2.0, ah - 2.0))));
            }
            _ => {}
        }
    }
    for e in &hm.entrances {
        out.push((super::entrance::door_tag(e.id), e.arrival()));
    }
    // (Where the module starts, if this is its first area: a canvas's check walks from there.)
    let s = start_point();
    out.push((START.to_string(), (s[0], s[1])));
    out
}

/// The name [`fixed_places`] gives the area's start point.
pub(crate) const START: &str = "start";

/// The least walkable ground (m²) worth naming when nothing leads to it: a ledge or the top of a rock is not.
const APART_MIN: usize = 60;
/// How many of them the report names, the largest first.
const APART_MAX: usize = 12;

/// The walkable ground no player gets to: each piece of the walkmesh, `APART_MIN` m² or more, that holds none of the
/// [`fixed_places`] a player comes in by (a waypoint may be a bird's perch) and that no walk from the nearest of them reaches.
/// The routes don't say it: they pair points on joined ground only. Each with its size, the box round it and a point on it near
/// its middle.
fn apart_ground(
    hm: &heightmap::Heightmap,
    area: &sim::Area,
    digest: [u8; 20],
    wide: &oracle::Reach,
    conn: &seams::Connectivity,
    aw: f32,
    ah: f32,
) -> Vec<serde_json::Value> {
    type At = (f32, f32);
    let waypoints: std::collections::BTreeSet<&str> =
        hm.things.iter().filter(|t| t.kind == mg_rules::ObjectKind::Waypoint).filter_map(|t| t.tag.as_deref()).collect();
    let (from, reached): (Vec<At>, std::collections::BTreeSet<usize>) = fixed_places(hm, aw, ah)
        .iter()
        .filter(|(tag, _)| !waypoints.contains(tag.as_str()))
        .filter_map(|(_, p)| conn.component(p.0, p.1).map(|c| (*p, c)))
        .unzip();
    let mut pieces: std::collections::BTreeMap<usize, Vec<At>> = Default::default();
    for j in 0..ah as usize {
        for i in 0..aw as usize {
            let (x, y) = (i as f32 + 0.5, j as f32 + 0.5);
            if let Some(c) = conn.component(x, y).filter(|c| !reached.contains(c)) {
                pieces.entry(c).or_default().push((x, y));
            }
        }
    }
    let far = |a: &At, b: &At| (a.0 - b.0).hypot(a.1 - b.1);
    let mut pieces: Vec<Vec<At>> = pieces.into_values().filter(|p| p.len() >= APART_MIN).collect();
    pieces.sort_by_key(|p| std::cmp::Reverse(p.len()));
    pieces.truncate(APART_MAX);
    in_parallel(&pieces.iter().collect::<Vec<_>>(), |p| {
        let n = p.len() as f32;
        let middle = (p.iter().map(|q| q.0).sum::<f32>() / n, p.iter().map(|q| q.1).sum::<f32>() / n);
        // (where a creature has room to stand, if anywhere)
        let roomy = |q: &&At| wide.at(q.0, q.1) >= 0;
        let near = |a: &&At, b: &&At| far(a, &middle).total_cmp(&far(b, &middle));
        let at = *p.iter().filter(roomy).min_by(near).or_else(|| p.iter().min_by(near))?;
        // (the walkmesh's pieces can be apart where the game still walks between them)
        if let Some(start) = from.iter().min_by(|a, b| far(a, &at).total_cmp(&far(b, &at)))
            && (simulate_clicks(area, digest, &[(*start, at)]).iter().any(|r| far(&(r.end.0, r.end.1), &at) < 1.5)
                || super::hops::hops(area, wide, conn, *start, at).is_some())
        {
            return None;
        }
        let x = p.iter().map(|q| q.0).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
        let y = p.iter().map(|q| q.1).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
        Some(serde_json::json!({ "m2": p.len(), "at": [at.0, at.1], "box": [x.0 - 0.5, y.0 - 0.5, x.1 + 0.5, y.1 + 0.5] }))
    })
    .into_iter()
    .flatten()
    .collect()
}

/// Which of the [`fixed_places`] a player can walk between (a canvas's per-piece check, docs/DESIGN-canvas-cut.md question 5):
/// each place, whether it is on the walkmesh, and routes that join them, in one click or in shorter ones. Walking joins are
/// transitive, so this routes in rounds, each place to its nearest one not joined to it yet, and lists the routes that worked:
/// a forest whose trees are the places a player can walk between. A 32-tile piece open on every side has over a hundred places,
/// whose every pair would be thousands of routes.
fn fixed_routes(
    hm: &heightmap::Heightmap,
    area: &sim::Area,
    digest: [u8; 20],
    wide: &oracle::Reach,
    conn: &seams::Connectivity,
    aw: f32,
    ah: f32,
) -> serde_json::Value {
    let places = fixed_places(hm, aw, ah);
    let at = |k: usize| places[k].1;
    let on: Vec<bool> = places.iter().map(|(_, (x, y))| conn.component(*x, *y).is_some() && wide.at(*x, *y) >= 0).collect();
    let mut set: Vec<usize> = (0..places.len()).collect();
    fn root(set: &mut [usize], k: usize) -> usize {
        let mut r = k;
        while set[r] != r {
            r = set[r];
        }
        set[k] = r;
        r
    }
    let mut tried = std::collections::BTreeSet::new();
    let mut joined = Vec::new();
    loop {
        let mut batch: Vec<(usize, usize)> = Vec::new();
        for a in (0..places.len()).filter(|&a| on[a]) {
            let near = (0..places.len())
                .filter(|&b| b != a && on[b] && wide.at(at(a).0, at(a).1) == wide.at(at(b).0, at(b).1))
                .filter(|&b| !tried.contains(&(a.min(b), a.max(b))) && root(&mut set, a) != root(&mut set, b))
                .min_by(|&b, &c| {
                    let d = |q: usize| (at(q).0 - at(a).0).hypot(at(q).1 - at(a).1);
                    d(b).total_cmp(&d(c))
                });
            if let Some(b) = near
                && tried.insert((a.min(b), a.max(b)))
            {
                batch.push((a, b));
            }
        }
        if batch.is_empty() {
            break;
        }
        let ends: Vec<_> = batch.iter().map(|&(a, b)| (at(a), at(b))).collect();
        let routes = simulate_clicks(area, digest, &ends);
        let missed: Vec<usize> =
            (0..batch.len()).filter(|&k| (routes[k].end.0 - ends[k].1.0).hypot(routes[k].end.1 - ends[k].1.1) >= 1.5).collect();
        let clicks =
            in_parallel(&missed.iter().map(|&k| ends[k]).collect::<Vec<_>>(), |(from, to)| super::hops::hops(area, wide, conn, from, to));
        let failed: std::collections::BTreeSet<usize> = missed.iter().zip(clicks).filter(|(_, c)| c.is_none()).map(|(k, _)| *k).collect();
        for (k, &(a, b)) in batch.iter().enumerate() {
            let (ra, rb) = (root(&mut set, a), root(&mut set, b));
            if !failed.contains(&k) && ra != rb {
                set[ra] = rb;
                joined.push(serde_json::json!([places[a].0, places[b].0]));
            }
        }
    }
    serde_json::json!({
        "points": places.iter().zip(&on).map(|((tag, (x, y)), on)| serde_json::json!({ "tag": tag, "at": [x, y], "walkmesh": on })).collect::<Vec<_>>(),
        "joined": joined,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        MAT_NONWALK, SurfaceRow, Work, as_game_walks, crossing_why, nearest_stretch, routes_work, stretches, thousands, walked_water_rows,
    };

    #[test]
    fn two_exports_of_one_area_build_in_folders_of_their_own_removed_after() {
        let exports = std::env::temp_dir().join(format!("ls-work-{}", std::process::id()));
        let json = exports.join("cave.json");
        let (mut a, mut b) = (Work::new(&json).unwrap(), Work::new(&json).unwrap());
        assert_ne!(a.dir, b.dir);
        assert!(a.dir.is_dir() && b.dir.is_dir() && a.dir.starts_with(exports.join(".work")), "{}", a.dir.display());
        (a.remove, b.remove) = (true, true);
        std::fs::write(a.dir.join("cave.mod"), b"mod").unwrap();
        let (da, db) = (a.dir.clone(), b.dir.clone());
        drop(a);
        assert!(!da.exists() && db.is_dir(), "the other's stays while it builds");
        drop(b);
        assert!(!db.exists() && !exports.join(".work").exists());
        let _ = std::fs::remove_dir_all(&exports);
    }

    #[test]
    fn the_crossing_warning_names_the_limit() {
        assert_eq!(thousands(200_000), "200,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(999), "999");
        assert!(crossing_why(1, &[]).contains(": one way across it costs the search over 200,000 units of work, more than"));
        assert!(crossing_why(3, &[]).contains(": 3 ways across it each cost the search over 200,000 units of work, more than"));
    }

    /// Two trees on open ground can cost the search as much as a winding passage: the warning names them, not the ground.
    #[test]
    fn the_crossing_warning_names_what_stands_in_the_way() {
        let named = |names: &[&str]| crossing_why(1, &names.iter().map(ToString::to_string).collect::<Vec<_>>());
        let two = named(&["tree_b", "tree_a"]);
        assert!(
            two.contains("where 2 things stand in the way (tree_a, tree_b): one way across it costs") && !two.contains("winding"),
            "{two}"
        );
        assert!(named(&["tree_a"]).contains("where one thing stands in the way (tree_a)"));
        assert!(named(&["tree_a", "tree_a"]).contains("2 things stand in the way (tree_a)"));
        assert!(named(&["a", "b", "c", "d", "e"]).contains("5 things stand in the way (a, b, c, d, ...)"));
        assert!(crossing_why(1, &[]).contains("the walkable ground inside this tile is too winding"));
    }

    #[test]
    fn routes_too_long_for_one_click_work() {
        let r = |v: serde_json::Value| routes_work(&serde_json::json!({ "routes": v }));
        assert_eq!(r(serde_json::json!({ "ok": 332, "total": 400, "long": 68 })), "400 of 400 routes work (68 of them in shorter clicks)");
        assert_eq!(r(serde_json::json!({ "ok": 390, "total": 400, "long": 0 })), "390 of 400 routes work");
        assert_eq!(r(serde_json::json!({ "ok": 40, "total": 40 })), "40 of 40 routes work");
    }
    #[test]
    fn ground_on_a_row_the_game_does_not_walk_is_not_walked() {
        // Three faces of a tile centred on (15, 25): the plan walks deep water (row 17) and wading water (row 6), and has a
        // steep bank on 17 that it doesn't walk. The module's surfacemat.2da walks 6, not 17.
        let mut w = super::super::Walk::new(
            vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [2.0, 2.0, 0.0], [-1.0, 0.0, 0.0]],
            vec![([0, 1, 2], 0), ([1, 3, 2], 1), ([4, 0, 2], 2)],
        );
        let keys = [(17, true), (6, true), (17, false)];
        let unwalked = std::collections::HashMap::from([(17, "DeepWater".to_string()), (7, "Nonwalk".to_string())]);
        let lost = as_game_walks(&mut w, &keys, &unwalked, (15.0, 25.0));
        assert_eq!(w.faces.iter().map(|f| f.1).collect::<Vec<_>>(), [MAT_NONWALK, 6, MAT_NONWALK]);
        // Only the walked face counts, in area metres.
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[&17], vec![[(15.0, 25.0), (17.0, 25.0), (15.0, 27.0)]]);
        // Without the game's table every row the plan walks stays walked.
        let mut w = super::super::Walk::new(vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]], vec![([0, 1, 2], 0)]);
        assert!(as_game_walks(&mut w, &keys, &Default::default(), (0.0, 0.0)).is_empty());
        assert_eq!(w.faces[0].1, 17);
    }

    #[test]
    fn unwalked_ground_is_shown_one_stretch_at_a_time_and_a_stop_goes_with_the_nearest() {
        // A lake of two faces sharing an edge, and a pool 30 m east: two stretches, the larger first.
        let lake = [[(0.0, 0.0), (6.0, 0.0), (0.0, 6.0)], [(6.0, 0.0), (6.0, 6.0), (0.0, 6.0)]];
        let pool = [(30.0, 0.0), (32.0, 0.0), (30.0, 2.0)];
        let parts = stretches(&[lake[0], pool, lake[1]]);
        assert_eq!(parts.len(), 2);
        assert!((parts[0].size - 36.0).abs() < 1e-4 && (parts[1].size - 2.0).abs() < 1e-4, "{parts:?}");
        assert_eq!(parts[1].at, (30.0 + 2.0 / 3.0, 2.0 / 3.0));
        let unwalked = vec![(17, parts)];
        assert_eq!(nearest_stretch(&unwalked, (8.0, 3.0)), Some((17, 0)), "a stop on the lake's bank");
        assert_eq!(nearest_stretch(&unwalked, (34.0, 1.0)), Some((17, 1)), "by the pool");
        assert_eq!(nearest_stretch(&[], (0.0, 0.0)), None);
    }

    #[test]
    fn the_water_rows_the_game_walks_are_offered_swimming_first() {
        let row = |row, label: &str, walk, water| SurfaceRow { row, label: label.into(), walk, water };
        let rows = [
            row(3, "Grass", true, false),
            row(6, "Water", true, true),
            row(11, "Puddles", true, true),
            row(17, "DeepWater", false, true),
            row(24, "SwimWater", true, true),
        ];
        assert_eq!(walked_water_rows(&rows).iter().map(|r| r.row).collect::<Vec<_>>(), [24, 6, 11]);
        assert!(walked_water_rows(&rows[..1]).is_empty());
    }
}
