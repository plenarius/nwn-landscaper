// SPDX-License-Identifier: MIT
//! Decode worker-fitted masonry into the same tile bake and collision path as solid scenery.
use crate::{heightmap::Object, models::Flat};
use anyhow::{Context, Result, ensure};
use base64::Engine as _;
use serde_json::Value;
use std::sync::Arc;

// Aggregate decoded triangle bytes per export, shared with the browser's dry-stone-native.js.
// Each triangle takes 45 bytes. Keep the independent HTTP, wall-count and baked-node guards.
const LIMIT: usize = 40 << 20;
const SEAT: f64 = 1.335;
// The existing browser Field packet test requires a clear +/-1.15 m strip.
// Permit seated end stones to interleave with the frame, but never cross this
// conservative strip, even if a packet's bounding box would allow it.
const CLEAR_HALF: f64 = 1.15;
const STILE_SEAT: f64 = 0.559;
const STILE_CLEAR_HALF: f64 = 0.187;

fn seat(feature: &Value) -> f64 {
    if feature["choice"] == "wall-squeeze" { STILE_SEAT } else { SEAT }
}

const MIN_FIT: f64 = 1.2;
pub(crate) const REVISION: u64 = 4;
#[path = "dry_stone_shape.rs"]
mod shape;
const TEX_SIDE: usize = 128;

#[derive(Default)]
pub(crate) struct Masonry {
    pub models: Vec<Arc<Flat>>,
    pub texture: String,
    pub(crate) framed_gates: Vec<(Point, Point)>,
    opening_centres: Vec<[f64; 2]>,
    seam_tips: Vec<[f64; 2]>,
    angled: Vec<TileBounds>,
    pub(crate) free_diagonal_tips: Vec<Point>,
    pub(crate) linked: bool,
}

/// Conservative render and collision bounds for one fitted masonry course.
#[derive(Clone, Copy)]
pub(crate) struct TileBounds {
    pub(crate) min: [f32; 2],
    pub(crate) max: [f32; 2],
}

impl TileBounds {
    pub(crate) fn overlaps(self, index: usize, width: usize) -> bool {
        let side = crate::generator::TILE;
        let x = (index % width) as f32 * side;
        let y = (index / width) as f32 * side;
        self.max[0] > x && self.min[0] < x + side && self.max[1] > y && self.min[1] < y + side
    }
}

impl Masonry {
    pub(crate) fn angled_tile(&self, tx: usize, ty: usize) -> bool {
        let x = tx as f32 * 10.0;
        let y = ty as f32 * 10.0;
        self.angled.iter().any(|b| {
            b.min[0] < x + 10.0 && b.max[0] > x && b.min[1] < y + 10.0 && b.max[1] > y
        })
    }

    pub(crate) fn opening_tile(&self, tx: usize, ty: usize) -> bool {
        let x = tx as f64 * 10.0;
        let y = ty as f64 * 10.0;
        self.opening_centres.iter().any(|p|
            (x-1.0..=x+11.0).contains(&p[0]) && (y-1.0..=y+11.0).contains(&p[1]))
    }

    /// A coarse grid can lose the approach to a passable door or the 0.374 m stile throat.
    /// Refine only tiles touching the opening or its approaches, including both
    /// sides of a tile seam. Terrain and all other obstacles still participate.
    pub(crate) fn walk_samples(&self, tx: usize, ty: usize, regular: usize) -> usize {
        let x = tx as f64 * 10.0;
        let y = ty as f64 * 10.0;
        if self.opening_tile(tx, ty) {
            regular.max(129)
        } else if self.seam_tips.iter().any(|p|
            (x-1.0..=x+11.0).contains(&p[0]) && (y-1.0..=y+11.0).contains(&p[1])) {
            // A raster step wider than the 0.60 m course can close the turn
            // around a free end at a tile border. Resolve both sides of the seam.
            regular.max(65)
        } else if self.angled_tile(tx, ty) {
            // Resolve the open side of a diagonal seat without changing the course itself.
            regular.max(33)
        } else {
            regular
        }
    }

    pub(crate) fn tile_bounds(&self) -> Vec<TileBounds> {
        self.models.iter().map(|model| {
            let mut bounds = TileBounds { min: [model.min[0], model.min[1]], max: [model.max[0], model.max[1]] };
            for point in model.footprint.iter().flatten() {
                for (i, &coord) in point.iter().enumerate() {
                    bounds.min[i] = bounds.min[i].min(coord);
                    bounds.max[i] = bounds.max[i].max(coord);
                }
            }
            bounds
        }).collect()
    }
}

pub(crate) fn authored(header: &Value) -> impl Iterator<Item = &Value> {
    header["paintCurves"].as_array().into_iter().flatten().filter(|c| c["profile"]["dryStone"].is_object())
}

// Linked walls carry the original centre lines, not a new collision primitive.
// Validate both seats independently of the UI before baking the fitted courses.
fn junction_segment(w: &Value) -> Result<([Point; 2], f64)> {
    let p = &w["profile"]["dryStone"];
    ensure!(
        w["shapePreset"] == "open-polyline" && (w["closed"].is_null() || w["closed"] == false)
            && w["anchors"].as_array().is_some_and(|a| a.len() == 2)
            && attached_features(w)?.is_empty() && p["terminations"].is_null(),
        "T junctions require straight open walls without fittings"
    );
    let points = authored_points(w)?;
    let (a, b) = (points[0], points[1]);
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    ensure!(length.is_finite() && length >= MIN_FIT, "T junctions need a full fitted segment");
    Ok(([a, b], length))
}

fn linked(w: &Value) -> bool {
    ["junctionStubOf", "junctionStation", "junctionTargetOf", "junctionTargetStation"]
        .iter().any(|&key| !w[key].is_null())
}

fn validate_junctions(walls: &[&Value]) -> Result<()> {
    if !walls.iter().any(|w| linked(w)) {
        return Ok(());
    }
    let mut by_id = std::collections::HashMap::new();
    for wall in walls {
        let id = wall["id"].as_str().context("T junctions need wall identities")?;
        ensure!(!id.is_empty() && by_id.insert(id, *wall).is_none(), "T junctions need unique wall identities");
    }
    let mut seats = std::collections::HashMap::<&str, Vec<f64>>::new();
    for arm in walls.iter().filter(|w| linked(w)) {
        let ([root, tip], arm_length) = junction_segment(arm)?;
        for (end, host_key, station_key) in [
            (root, "junctionStubOf", "junctionStation"),
            (tip, "junctionTargetOf", "junctionTargetStation"),
        ] {
            if host_key == "junctionTargetOf" {
                if arm[host_key].is_null() && arm[station_key].is_null() {
                    continue;
                }
                ensure!(arm[host_key] != arm["junctionStubOf"], "T junctions need different hosts at each end");
            }
            let id = arm[host_key].as_str().context("T junctions need a host for each linked end")?;
            let host = by_id.get(id).context("T junctions reference a missing host")?;
            ensure!(!linked(host), "T junctions cannot attach to another branch or themselves");
            let ([a, b], length) = junction_segment(host)?;
            let fraction = arm[station_key].as_f64().context("T junctions need an explicit station")?;
            let station = fraction * length;
            ensure!(station >= 0.55 && length - station >= 0.55, "T junctions need wall on both sides of the seat");
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let error = (end[0] - (a[0] + fraction * dx)).hypot(end[1] - (a[1] + fraction * dy));
            ensure!(error <= 0.001, "T junctions have a detached seat. Repair the join before export");
            let normal = (dx * (tip[1] - root[1]) - dy * (tip[0] - root[0])).abs() / (length * arm_length);
            ensure!(normal >= std::f64::consts::FRAC_1_SQRT_2 - 1e-9, "T junctions need an approach of at least 45 degrees");
            let prior = seats.entry(id).or_default();
            ensure!(prior.iter().all(|s| (s - station).abs() >= MIN_FIT), "T junctions overlap on the same host");
            prior.push(station);
        }
    }
    Ok(())
}

#[cfg(test)]
mod linked_seat_tests {
    use super::*;
    use serde_json::json;
    fn segment(id: &str, a: Point, b: Point) -> Value {
        json!({"id":id,"shapePreset":"open-polyline","profile":{"dryStone":{}},
            "anchors":[{"x":a[0],"y":a[1]},{"x":b[0],"y":b[1]}]})
    }
    #[test]
    fn single_and_paired_seats_are_direction_and_order_independent() {
        let host = segment("base",[14.,2.],[0.,2.]);
        let other = segment("far",[0.,7.],[14.,7.]);
        let mut arm = segment("arm",[7.,2.],[12.,7.]);
        arm["junctionStubOf"] = json!("base");
        arm["junctionStation"] = json!(0.5);
        validate_junctions(&[&arm,&host]).unwrap();
        arm["junctionTargetOf"] = json!("far");
        arm["junctionTargetStation"] = json!(12./14.);
        validate_junctions(&[&other,&arm,&host]).unwrap();
        for (k,v) in [("junctionTargetStation",json!(0.2)),("junctionStubOf",json!("arm")),
            ("junctionStation",Value::Null),("junctionTargetOf",json!("base")),("junctionTargetOf",Value::Null)] {
            let mut bad = arm.clone();
            bad[k] = v;
            assert!(validate_junctions(&[&other,&bad,&host]).is_err());
        }
    }
    #[test]
    fn reject_unqualified_seats_without_moving_the_guide() {
        let host = segment("base",[0.,2.],[14.,2.]);
        let mut arm = segment("arm",[7.,2.],[7.,8.]);
        arm["junctionStubOf"] = json!("base");
        arm["junctionStation"] = json!(0.5);
        let mut peer = arm.clone();
        peer["id"] = json!("other");
        assert!(validate_junctions(&[&host,&arm,&peer]).is_err());
        assert!(validate_junctions(&[&host,&arm,&host]).is_err());
        let mut far = segment("far", [10.5,2.], [10.5,-4.]);
        far["junctionStubOf"] = json!("base");
        far["junctionStation"] = json!(0.75);
        validate_junctions(&[&host,&far]).unwrap();
        validate_junctions(&[&host,&arm,&far]).unwrap();
        let shared = shared_hosts([&host, &arm, &far]);
        assert_eq!(shared_caps(&host, &shared), [true, true]);
        assert_eq!(shared_caps(&arm, &shared), [false, true]);
        assert_eq!(shared_caps(&far, &shared), [false, true]);
        assert_eq!(shared_caps(&host, &shared_hosts([&host, &arm])), [false, false]);
        let mut solid = vec![[7., 2.], [7., 8.]];
        protect_caps(&mut solid, shared_caps(&arm, &shared));
        assert_eq!(solid, [[7., 2.], [7., 8.3]]);
        for (a,b) in [([7.,2.],[14.,8.]),([7.,2.01],[7.,8.]),([0.4,2.],[0.4,8.]),([7.,2.],[7.,3.])] {
            let mut bad = segment("short",a,b);
            bad["junctionStubOf"] = json!("base");
            bad["junctionStation"] = json!(a[0]/14.);
            assert!(validate_junctions(&[&bad,&host]).is_err());
        }
        for (k,v) in [("closed",json!(true)),("shapePreset",json!("circle")),("junctionStation",json!(0.2))] {
            let mut bad = host.clone();
            bad[k] = v;
            assert!(validate_junctions(&[&arm,&bad]).is_err());
        }
    }
}


pub(crate) fn guard(header: &Value) -> Result<()> {
    let walls: Vec<_> = authored(header).collect();
    let incoming = &header["dryStoneNative"];
    if walls.is_empty() {
        ensure!(incoming.is_null(), "Masonry export contains no matching wall designs");
        return Ok(());
    }
    ensure!(walls.len() <= 128, "Too many fitted walls");
    validate_junctions(&walls)?;
    for w in &walls {
        ensure!(!w["profile"]["dryStone"]["terminations"].as_array().into_iter().flatten().any(|t| t["choice"] == "wall-end-post"),
            "End Posts need native collision qualification before export");
    }
    let revision = incoming["revision"].as_u64();
    let needs_multi = walls.iter().any(|w| !w["profile"]["dryStone"]["features"].is_null());
    let needs_shapes = walls.iter().any(|w| shape::required(w["shapePreset"].as_str(), w["anchors"].as_array().map_or(0, Vec::len)));
    let needs_tapers = walls.iter().any(|w| !w["profile"]["dryStone"]["terminations"].is_null());
    ensure!(
        if needs_tapers { revision == Some(REVISION) } else { revision == Some(3) || (!needs_shapes && (revision == Some(2) || (!needs_multi && revision == Some(1)))) },
        "Dry-stone walls need freshly fitted native masonry. Export the open area from a current editor."
    );
    let payload = incoming["walls"].as_array().context("No fitted walls in export")?;
    ensure!(payload.len() == walls.len() && payload.len() <= 128, "Fitted wall count does not match the saved designs");
    for (a, b) in walls.into_iter().zip(payload) {
        ensure!(a["id"].is_string() && a["id"] == b["id"] && a["version"] == b["version"], "Wall export does not match the saved revision");
        ensure!(a["closed"].as_bool().unwrap_or(false) == b["closed"].as_bool().unwrap_or(false), "Wall export has a different shape");
        validate_tapers(a,b)?;
        let features = attached_features(a)?;
        if !features.is_empty() || !a["profile"]["dryStone"]["features"].is_null() || !a["profile"]["dryStone"]["terminations"].is_null() {
            // Validate gaps and scope for the legacy single gate as well as collections.
            expected_courses(a)?;
        }
        for (id, gate) in features {
            let choice = gate["choice"].as_str().context("Missing native dry-stone gate choice")?;
            check_gate(header, a, id, gate, choice)?;
        }
    }
    Ok(())
}

// Legacy gate has the original group identity; collections preserve that
// identity when a second feature is added. Feature IDs are wall-local.
fn attached_features(wall: &Value) -> Result<Vec<(&str, &Value)>> {
    let p = &wall["profile"]["dryStone"];
    if p["features"].is_null() {
        return Ok(if p["gate"].is_null() { vec![] } else { vec![("legacy", &p["gate"])] });
    }
    ensure!(p["gate"].is_null(), "Ambiguous wall feature representation");
    let entries = p["features"].as_array().context("Invalid wall feature collection")?;
    let mut ids = std::collections::HashSet::new();
    let mut features = Vec::with_capacity(entries.len());
    for feature in entries {
        let id = feature["id"].as_str().context("Missing feature identity")?;
        ensure!((1..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') && ids.insert(id), "Invalid or duplicated wall feature identity");
        features.push((id, feature));
    }
    Ok(features)
}

fn check_gate(header: &Value, wall: &Value, feature_id: &str, gate: &Value, choice: &str) -> Result<()> {
    let profile = &wall["profile"]["dryStone"];
    ensure!(profile.get("exposedHeightFt").is_none_or(|v| v.as_f64() == Some(4.0)), "Non-stock gate heights require native transition qualification");
    let refs: &[&str] = match choice {
        "wall-field" => &["fx_dwga_jambs", "fx_dwga_oak"],
        "wall-garden" => &["fx_dwga_jambs", "fx_dwga_slats"],
        "wall-iron" => &["fx_dwga_piers", "fx_dwga_iron"],
        "wall-arch-timber" => &["fx_dwga_arch", "fx_dwga_ad"],
        "wall-arch-iron" => &["fx_dwga_arch", "fx_dwga_ai"],
        "wall-squeeze" => &["fx_dst_squeeze"],
        "wall-open-arch" => &["fx_dwga_arch"],
        _ => anyhow::bail!("Unknown native dry-stone gate"),
    };
    let prefix = if refs.len() == 1 { "dry-stone-fitting" } else { "dry-stone-gate" };
    let mut id = format!("{prefix}-{}", wall["id"].as_str().context("Missing wall identity")?);
    if feature_id != "legacy" { id.push('-'); id.push_str(feature_id); }
    crate::groups::check(&header["groups"])?;
    let group = header["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|g| g["id"].as_str() == Some(&id))
        .context("The wall's attached gate group is missing")?;
    let members = group["members"].as_array().context("The attached gate group has no members")?;
    ensure!(members.len() == refs.len(), "The attached wall feature has the wrong member count");
    let things = header["things"].as_array().context("The attached gate cannot be exported without its frame and leaf")?;
    let guide = StationGuide::from_wall(wall)?;
    let (centre, axis, _) = guide.seat(gate)?;
    let [x, y] = centre;
    // Rotate the entire assembly around its seat, never the wall or its cut.
    let turn = match gate.get("flipSwing") {
        None => 0.,
        Some(v) if matches!(choice, "wall-field" | "wall-garden") => {
            if v.as_bool().context("Invalid gate swing")? { std::f64::consts::PI } else { 0. }
        }
        _ => anyhow::bail!("Unsupported gate swing"),
    };
    let bearing = axis[1].atan2(axis[0]) + turn;
    for (kind, r) in ["placeable", "door"].into_iter().zip(refs.iter().copied()) {
        let matches = things
            .iter()
            .filter(|p| {
                p["blueprint"].as_str() == Some(r)
                    && p["kind"].as_str() == Some(kind)
                    && p["id"].as_u64().is_some_and(|n| members.iter().any(|m| m.as_str() == Some(&format!("thing:{n}"))))
                    && p["x"].as_f64().is_some_and(|v| (v - x).abs() <= 0.001)
                    && p["y"].as_f64().is_some_and(|v| (v - y).abs() <= 0.001)
                    && p["bearing"].as_f64().is_some_and(|v| (v - bearing).cos() > 0.999999)
                    && p.get("zOffset").is_none_or(|v| v.as_f64() == Some(0.0))
                    && p.get("z").is_none()
            })
            .count();
        ensure!(matches == 1, "The wall's attached gate {kind} is missing or out of position");
    }
    Ok(())
}

fn authored_points(wall: &Value) -> Result<Vec<[f64; 2]>> {
    let anchors = wall["anchors"].as_array().context("Missing dry-stone wall anchors")?;
    ensure!((2..=20).contains(&anchors.len()), "Invalid dry-stone wall anchor count");
    anchors.iter().map(|p| Ok([p["x"].as_f64().context("Missing wall x")?, p["y"].as_f64().context("Missing wall y")?])).collect()
}

type Point = [f64; 2];

// Preset handles are offsets from their anchors. Match the editor's cubic
// derivative bound and omit the repeated closing point from the native packet.
fn authored_guide(wall: &Value, points: &[Point], closed: bool, radius: f64) -> Result<Option<Vec<Point>>> {
    if wall["shapePreset"] != "squircle" {
        return shape::guide(points, closed, wall["shapePreset"].as_str(), radius);
    }
    ensure!(closed && (4..=20).contains(&points.len()), "Invalid Squircle anchors");
    let handle = |i:usize, key:&str| -> Result<Point> {
        let h=&wall["anchors"][i][key];
        Ok([points[i][0]+h["x"].as_f64().context("Missing Squircle handle x")?,
            points[i][1]+h["y"].as_f64().context("Missing Squircle handle y")?])
    };
    let mut out=vec![points[0]];
    for i in 0..points.len() {
        let j=(i+1)%points.len();
        let controls=[points[i],handle(i,"outgoing")?,handle(j,"incoming")?,points[j]];
        let longest=controls.windows(2).map(|p|(p[1][0]-p[0][0]).hypot(p[1][1]-p[0][1])).fold(0.,f64::max);
        let steps=(3.*longest/0.1).ceil().max(1.) as usize;
        ensure!(steps<=16000-out.len(), "Squircle station budget exceeded");
        for k in 1..=steps {
            let t=k as f64/steps as f64; let u=1.-t;
            out.push(std::array::from_fn(|d|u*u*u*controls[0][d]+3.*u*u*t*controls[1][d]+3.*u*t*t*controls[2][d]+t*t*t*controls[3][d]));
        }
    }
    out.pop();
    Ok(Some(out))
}

struct StationGuide {
    points: Vec<Point>,
    stations: Vec<f64>,
    length: f64,
    closed: bool,
}

fn along(p: Point, axis: Point, distance: f64) -> Point {
    [p[0] + axis[0] * distance, p[1] + axis[1] * distance]
}

impl StationGuide {
    fn from_wall(wall: &Value) -> Result<Self> {
        let anchors = authored_points(wall)?;
        let closed = wall["closed"].as_bool().unwrap_or(false);
        let radius = wall["profile"]["dryStone"]["cornerRadius"].as_f64().unwrap_or(1.5);
        let mut points = if let Some(p) = authored_guide(wall, &anchors, closed, radius)? { p } else {
            ensure!(anchors.len() == 2 && !closed, "Unsupported native attachment guide");
            anchors
        };
        if closed { points.push(points[0]); }
        let mut stations = vec![0.];
        let mut length = 0.;
        for pair in points.windows(2) {
            let span = (pair[1][0]-pair[0][0]).hypot(pair[1][1]-pair[0][1]);
            ensure!(span.is_finite() && span > 0., "Invalid wall station");
            length += span;
            stations.push(length);
        }
        Ok(Self { points, stations, length, closed })
    }

    fn at(&self, s: f64) -> Point {
        let s = if self.closed { s.rem_euclid(self.length) } else { s.clamp(0.,self.length) };
        let j = self.stations.partition_point(|&v| v <= s).clamp(1,self.points.len()-1);
        let a = self.points[j-1];
        let b = self.points[j];
        along(a,[b[0]-a[0], b[1]-a[1]],(s-self.stations[j-1])/(self.stations[j]-self.stations[j-1]))
    }

    fn seat(&self, feature: &Value) -> Result<(Point,Point,f64)> {
        let fraction = feature["fraction"].as_f64().context("Missing gate fraction")?;
        ensure!(fraction.is_finite() && fraction > 0. && fraction < 1., "Invalid gate station");
        let station = fraction*self.length;
        let half = seat(feature);
        ensure!(station-half >= MIN_FIT-1e-9 && self.length-station-half >= MIN_FIT-1e-9,
            "Gate openings overlap or do not fit the wall");
        let a = self.at(station-half);
        let b = self.at(station+half);
        let dx=b[0]-a[0]; let dy=b[1]-a[1]; let length=dx.hypot(dy);
        ensure!(length>0. && self.length>=2.*half+MIN_FIT, "Invalid gate seat");
        let centre=self.at(station); let axis=[dx/length,dy/length];
        for i in 0..=16 {
            let d=half*(i as f64/8.-1.);
            let p=self.at(station+d); let q=along(centre,axis,d);
            ensure!((p[0]-q[0]).hypot(p[1]-q[1])<=0.04, "Gate requires a straighter seat");
        }
        Ok((centre,axis,station))
    }
}

// A taper lowers only the rendered masonry in the terminal 1.56 m band.
// Its plan footprint deliberately remains solid/nonwalkable (not a ramp).
fn validate_tapers(wall: &Value, packet: &Value) -> Result<()> {
    let profile=&wall["profile"]["dryStone"];
    let terms=&profile["terminations"];
    ensure!(terms==&packet["terminations"], "Native tapered ends differ from the saved wall");
    if terms.is_null() { return Ok(()); }
    let list=terms.as_array().context("Invalid dry-stone terminations")?;
    ensure!((1..=2).contains(&list.len()), "Invalid dry-stone terminations");
    let points=authored_points(wall)?;
    ensure!(wall["closed"]!=true && (points.len()==2 || profile["cornerRadius"].as_f64()==Some(0.)) &&
        (wall["shapePreset"]=="open-polyline" || (points.len()==2 && (wall["shapePreset"].is_null() || wall["shapePreset"]=="road"))), "Tapered ends require a sharp open wall");
    let distance=|a:Point,b:Point|(b[0]-a[0]).hypot(b[1]-a[1]);
    let lengths:Vec<_>=points.windows(2).map(|p|distance(p[0],p[1])).collect();
    ensure!(lengths.iter().all(|l|l.is_finite() && *l>=0.04), "Invalid tapered wall guide");
    let total:f64=lengths.iter().sum();
    ensure!(total>=list.len() as f64*1.56+MIN_FIT-1e-7, "Tapered ends need full-height masonry between them");
    let gates=attached_features(wall)?;
    let mut ids=std::collections::HashSet::new();
    let mut ends=std::collections::HashSet::new();
    for t in list {
        let id=t["id"].as_str().context("Missing taper identity")?;
        let end=t["end"].as_str().context("Missing taper endpoint")?;
        ensure!(t.as_object().is_some_and(|o|o.len()==3) && t["choice"]=="wall-taper" &&
            (1..=16).contains(&id.len()) && id.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_') &&
            ids.insert(id) && ["start","end"].contains(&end) && ends.insert(end) && !gates.iter().any(|(g,_)|*g==id), "Invalid or duplicated dry-stone termination");
        let start=end=="start";
        let leg=if start {0} else {lengths.len()-1};
        ensure!(lengths[leg]>=1.56+MIN_FIT-1e-7,"Tapered end needs a straight full-height seat");
        for (_,g) in &gates {
            let f=g["fraction"].as_f64().context("Missing gate fraction")?;
            let s=(if start {f} else {1.-f})*total;
            ensure!(s-seat(g)>=1.56+MIN_FIT-1e-7,"Tapered end overlaps an attached opening");
        }
        let tip=points[if start {0} else {points.len()-1}];
        let inner=points[if start {1} else {points.len()-2}];
        let root=along(tip,[(inner[0]-tip[0])/lengths[leg],(inner[1]-tip[1])/lengths[leg]],1.56);
        let point_seg=|p:Point,a:Point,b:Point| {
            let d=[b[0]-a[0],b[1]-a[1]];
            let l=d[0]*d[0]+d[1]*d[1];
            let s=if l>0. {((p[0]-a[0])*d[0]+(p[1]-a[1])*d[1])/l} else {0.};
            distance(p,along(a,d,s.clamp(0.,1.)))
        };
        let cross=|a:Point,b:Point,c:Point|(b[0]-a[0])*(c[1]-a[1])-(b[1]-a[1])*(c[0]-a[0]);
        for (i,p) in points.windows(2).enumerate() {
            if i==leg {continue;}
            let (a,b)=(p[0],p[1]);
            let intersects=cross(tip,root,a)*cross(tip,root,b)<0. && cross(a,b,tip)*cross(a,b,root)<0.;
            let separation=point_seg(tip,a,b).min(point_seg(root,a,b)).min(point_seg(a,tip,root)).min(point_seg(b,tip,root));
            ensure!(!intersects && separation>=1.6-1e-7,"Tapered end is too close to another wall leg");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tapered_end_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn taper_packet_requires_revision_four_and_exact_endpoint_records() {
        let terms=json!([{ "id":"start-a", "choice":"wall-taper", "end":"start" },
            { "id":"end-b", "choice":"wall-taper", "end":"end" }]);
        let wall=json!({"id":"wall","version":"v1","closed":false,"shapePreset":"open-polyline",
            "anchors":[{"x":10.,"y":20.},{"x":25.,"y":20.}],
            "profile":{"dryStone":{"version":"finux-wall-e04.1","cornerRadius":0,"terminations":terms.clone()}}});
        let packet=json!({"id":"wall","version":"v1","closed":false,"terminations":terms});
        let mut h=json!({"paintCurves":[wall],"dryStoneNative":{"revision":3,"walls":[packet]}});
        assert!(guard(&h).is_err());
        h["dryStoneNative"]["revision"]=json!(4);
        assert!(guard(&h).is_ok());
        let mut bad=h.clone();
        bad["dryStoneNative"]["walls"][0]["terminations"][0]["id"]=json!("stale");
        assert!(guard(&bad).is_err());
        let mut bad=h.clone();
        bad["paintCurves"][0]["anchors"][1]["x"]=json!(13.);
        assert!(guard(&bad).is_err());
        let mut bad=h.clone();
        bad["paintCurves"][0]["profile"]["dryStone"]["gate"]=json!({"choice":"wall-field","fraction":0.1});
        assert!(guard(&bad).is_err());
    }
}

fn expected_courses(wall: &Value) -> Result<Vec<Vec<[f64; 2]>>> {
    let points = authored_points(wall)?;
    let profile = &wall["profile"]["dryStone"];
    ensure!(profile["version"].as_str() == Some("finux-wall-e04.1"), "Unsupported native dry-stone solver revision");
    ensure!(
        profile["overgrowth"].as_f64().unwrap_or(0.) == 0. && profile["deterioration"].as_f64().unwrap_or(0.) == 0.,
        "Dry-stone weathering and overgrowth do not yet export"
    );
    let split = |[a, b]: [[f64; 2]; 2]| vec![a, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], b];
    let features = attached_features(wall)?;
    if features.is_empty() {
        let closed = wall["closed"].as_bool().unwrap_or(false);
        if let Some(guide) = authored_guide(wall, &points, closed, profile["cornerRadius"].as_f64().unwrap_or(1.5))? {
            return Ok(vec![guide]);
        }
        return Ok(vec![if points.len() == 2 { split([points[0], points[1]]) } else { points }]);
    }
    if points.len()!=2 || wall["closed"]==true {
        ensure!(wall["closed"]!=true && wall["shapePreset"]=="open-polyline"
            && points.len()>2 && profile["cornerRadius"].as_f64()==Some(0.)
            && features.iter().all(|(_,f)|f["choice"]=="wall-field"),
            "Unsupported shaped wall attachment");
    }
    let guide=StationGuide::from_wall(wall)?;
    let mut gaps=Vec::new();
    for (_, f) in features {
        let (centre,axis,station)=guide.seat(f)?;
        let half=seat(f);
        gaps.push((station,half,along(centre,axis,-half),along(centre,axis,half),axis));
    }
    gaps.sort_by(|a,b| a.0.total_cmp(&b.0));
    let mut courses=Vec::new();
    let mut course=|from:f64,to:f64,left:Option<usize>,right:Option<usize>| -> Result<()> {
        ensure!(to-from>=MIN_FIT-1e-9, "Gate openings overlap or do not fit the wall");
        let a=left.map_or_else(||guide.at(from),|i| gaps[i].3);
        let b=right.map_or_else(||guide.at(to),|i| gaps[i].2);
        if guide.points.len()==2 { courses.push(split([a,b])); return Ok(()); }
        let mut pts=vec![a];
        for cycle in (from/guide.length).floor() as i32..=(to/guide.length).floor() as i32 {
            for (i,&p) in guide.points.iter().enumerate().take(guide.points.len()-usize::from(guide.closed)) {
                let s=guide.stations[i]+f64::from(cycle)*guide.length;
                if s>from+1e-7 && s<to-1e-7 {pts.push(p);}
            }
        }
        pts.push(b);
        if let Some(i)=left {
            let u=gaps[i].4;
            while pts.len()>2 && (pts[1][0]-a[0])*u[0]+(pts[1][1]-a[1])*u[1]<=0.08 {pts.remove(1);}
        }
        if let Some(i)=right {
            let u=gaps[i].4;
            while pts.len()>2 {
                let j=pts.len()-2;
                if (b[0]-pts[j][0])*u[0]+(b[1]-pts[j][1])*u[1]>0.08 {break;}
                pts.remove(j);
            }
        }
        courses.push(pts);
        Ok(())
    };
    if guide.closed {
        for i in 0..gaps.len() {
            let j=(i+1)%gaps.len();
            course(gaps[i].0+gaps[i].1,gaps[j].0-gaps[j].1+if j==0 {guide.length} else {0.},Some(i),Some(j))?;
        }
    } else {
        let mut from=0.;
        for (i,g) in gaps.iter().enumerate() {
            course(from,g.0-g.1,i.checked_sub(1),Some(i))?;
            from=g.0+g.1;
        }
        course(from,guide.length,Some(gaps.len()-1),None)?;
    }
    Ok(courses)
}

// Projection along the authored wall, rather than its axis-aligned bounds.
// Each triangle belongs to one course: testing all three vertices also
// excludes triangles crossing the protected strip (a convex half-plane).
fn gate_clear(path: &[[f64; 2]], side: usize, p: [f32; 3]) -> bool {
    let a = path[0];
    let b = path[path.len() - 1];
    let d = [b[0] - a[0], b[1] - a[1]];
    let length = d[0].hypot(d[1]);
    let end = if side == 0 { b } else { a };
    let u = ((f64::from(p[0]) - end[0]) * d[0] + (f64::from(p[1]) - end[1]) * d[1]) / length;
    let inward = if side == 0 { u } else { -u };
    inward <= SEAT - CLEAR_HALF + 0.001
}

// Separating axis test in the opening's frame. Check entire triangles,
 // including ones that bridge a gap while all three vertices lie outside.
fn crosses_opening(tri: &[u8], centre: Point, axis: Point, half: f64, back:f64, front:f64) -> bool {
    let mut pts=[[0.;2];3];
    for (dst,v) in pts.iter_mut().zip(tri.chunks_exact(15)) {
        let read=|i|f64::from(f32::from_le_bytes(v[i..i+4].try_into().unwrap()));
        *dst=[read(0),read(4)];
    }
    triangle_crosses_opening(pts,centre,axis,half,back,front)
}

fn triangle_crosses_opening(tri: [Point;3], centre: Point, axis: Point, half: f64, back:f64, front:f64) -> bool {
    let pts=tri.map(|p| {
        let (x,y)=(p[0]-centre[0],p[1]-centre[1]);
        [x*axis[0]+y*axis[1],y*axis[0]-x*axis[1]]
    });
    let separated=|a:Point| {
        let projection=pts.map(|p|p[0]*a[0]+p[1]*a[1]);
        let radius=(half-0.001)*a[0].abs()+(front-back)*0.5*a[1].abs();
        let mid=(front+back)*0.5*a[1];
        projection.iter().all(|&u|u>=mid+radius) || projection.iter().all(|&u|u<=mid-radius)
    };
    !separated([1.,0.]) && !separated([0.,1.]) && !(0..3).any(|i|{
        let j=(i+1)%3;
        let normal=[pts[j][1]-pts[i][1],pts[i][0]-pts[j][0]];
        normal!=[0.,0.] && separated(normal)
    })
}

const WALL_HALF_WIDTH: f64 = 0.30;

fn footprint(points: &[[f64; 2]], closed: bool) -> Result<Vec<[[f32; 2]; 3]>> {
    let mut out = Vec::new();
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)).take(points.len() - usize::from(!closed)) {
        let d = [b[0] - a[0], b[1] - a[1]];
        let distance = d[0].hypot(d[1]);
        ensure!(distance > 0.001, "A wall course has duplicate stations");
        let n = [-WALL_HALF_WIDTH * d[1] / distance, WALL_HALF_WIDTH * d[0] / distance];
        let p = |i: &[f64; 2], sign: f64| [(i[0] + sign * n[0]) as f32, (i[1] + sign * n[1]) as f32];
        let [l, r, s, t] = [p(a, 1.), p(a, -1.), p(b, 1.), p(b, -1.)];
        out.extend([[l, r, t], [l, t, s]]);
    }
    Ok(out)
}

fn decode_course(text: &str, remaining: &mut usize) -> Result<Vec<u8>> {
    ensure!(text.len() <= remaining.div_ceil(3) * 4, "Dry-stone native mesh exceeds the request budget");
    let bytes = base64::engine::general_purpose::STANDARD.decode(text).context("Invalid dry-stone mesh encoding")?;
    ensure!(bytes.len() <= *remaining, "Dry-stone native mesh exceeds the request budget");
    ensure!(!bytes.is_empty() && bytes.len() % 45 == 0, "Invalid dry-stone triangle buffer");
    *remaining -= bytes.len();
    Ok(bytes)
}

// On hosts with several seats, routes detouring around the network can graze
// the exposed caps. End the collision strip a half-width beyond the station,
// leaving render vertices, linked seats, openings and authored points untouched.
fn shared_hosts<'a>(walls: impl IntoIterator<Item = &'a Value>) -> std::collections::HashSet<&'a str> {
    let mut seen = std::collections::HashSet::new();
    let mut shared = std::collections::HashSet::new();
    for wall in walls {
        for id in ["junctionStubOf", "junctionTargetOf"].iter().filter_map(|&key| wall[key].as_str()) {
            if !seen.insert(id) {
                shared.insert(id);
            }
        }
    }
    shared
}

fn shared_caps(wall: &Value, shared: &std::collections::HashSet<&str>) -> [bool; 2] {
    let host = wall["id"].as_str().is_some_and(|id| shared.contains(id));
    let arm = wall["junctionStubOf"].as_str().is_some_and(|id| shared.contains(id));
    [host, host || (arm && wall["junctionTargetOf"].is_null())]
}

fn protect_caps(points: &mut [Point], ends: [bool; 2]) {
    let last = points.len() - 1;
    for (extend, index, inner) in [(ends[0], 0, 1), (ends[1], last, last - 1)] {
        if extend {
            let [x, y] = points[index];
            let (dx, dy) = (x - points[inner][0], y - points[inner][1]);
            let scale = WALL_HALF_WIDTH / dx.hypot(dy);
            points[index] = [x + dx * scale, y + dy * scale];
        }
    }
}

// The Field and Garden gate use the same fixed fx_dwga_jambs PWK.
// Include its two static feet in the floor so the local path search routes
// to the real doorway. The moving DWK stays entirely under game control.
fn frame_feet(centre: Point, axis: Point) -> impl Iterator<Item = [[f32; 2]; 3]> {
    [-1., 1.].into_iter().flat_map(move |side| {
        let at = |u: f64, v: f64| {
            let p = along(centre, axis, side * u);
            [(p[0] - axis[1] * v) as f32, (p[1] + axis[0] * v) as f32]
        };
        let [a, b, c, d] = [at(0.8382, -0.32), at(1.408, -0.32), at(1.408, 0.32), at(0.8382, 0.32)];
        [[a, b, c], [a, c, d]]
    })
}

#[test]
fn static_frame_leaves_a_rotated_gate_centre_clear() {
    let feet: Vec<_> = frame_feet([20., 12.], [0., 1.]).collect();
    assert_eq!(feet.len(), 4);
    for tri in feet {
        assert!(tri.iter().all(|p| (p[0] - 20.).abs() <= 0.321));
        assert!(tri.iter().all(|p| p[1] < 11.162) || tri.iter().all(|p| p[1] > 12.838));
    }
}

impl Masonry {
    pub(crate) fn from_header(header: &Value, name: &str, size: [f32; 2]) -> Result<Self> {
        if header["dryStoneNative"].is_null() {
            return Ok(Self::default());
        }
        guard(header)?;
        let mut this = Self {
            texture: format!("{name}dsc"),
            linked: authored(header).any(|wall| !wall["junctionStubOf"].is_null()),
            ..Self::default()
        };
        let shared = shared_hosts(authored(header));
        let mut remaining = LIMIT;
        let walls = header["dryStoneNative"]["walls"].as_array().context("Missing native wall courses")?;
        for (wall, packet) in authored(header).zip(walls) {
            let expected = expected_courses(wall)?;
            let courses = packet["courses"].as_array().context("Invalid native wall courses")?;
            ensure!(courses.len() == expected.len(), "The native courses omit or cross the gate opening");
            let course_count = expected.len();
            let mut features = attached_features(wall)?;
            features.sort_by(|(_, a), (_, b)| a["fraction"].as_f64().unwrap().total_cmp(&b["fraction"].as_f64().unwrap()));
            let attached = !features.is_empty();
            let shaped=attached && authored_points(wall)?.len()>2;
            let mut openings=Vec::new();
            let mut feet = Vec::new();
            for (_, feature) in &features {
                let (centre,axis,_)=StationGuide::from_wall(wall)?.seat(feature)?;
                this.opening_centres.push(centre);
                if matches!(feature["choice"].as_str(), Some("wall-field" | "wall-garden")) {
                    this.framed_gates.push((centre, axis));
                    feet.extend(frame_feet(centre, axis));
                }
                if shaped {
                    openings.push((centre,axis,if feature["choice"]=="wall-squeeze"{(STILE_CLEAR_HALF,-0.46,0.46)}else{(CLEAR_HALF,-0.45,1.795)}));
                }
            }
            for (side, (part, path)) in courses.iter().zip(expected).enumerate() {
                let given: Vec<[f64; 2]> = serde_json::from_value(part["points"].clone()).context("Invalid course stations")?;
                ensure!(
                    given.len() == path.len()
                        && given.iter().zip(&path).all(|(a, b)| (a[0] - b[0]).abs() <= 0.001 && (a[1] - b[1]).abs() <= 0.001),
                    "Native course stations do not match the authored wall"
                );
                let text = part["vertices"].as_str().context("Native mesh not encoded")?;
                let bytes = decode_course(text, &mut remaining)?;
                for tri in bytes.chunks_exact(45) {
                    ensure!(!openings.iter().any(|&(c,a,(h,b,f))|crosses_opening(tri,c,a,h,b,f)), "Masonry crosses an attached opening");
                }
                let bounds = |axis: usize| {
                    path.iter().map(|p| p[axis]).fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], v| [lo.min(v), hi.max(v)])
                };
                let [x, y] = [bounds(0), bounds(1)];
                let mut mesh = nwn_bake::Flat::default();
                // One position and UV per 15-byte corner, without geometric Vec growth.
                mesh.positions = Vec::with_capacity(bytes.len() / 15);
                mesh.uvs = Vec::with_capacity(bytes.len() / 15);
                mesh.min = [f32::INFINITY; 3];
                mesh.max = [f32::NEG_INFINITY; 3];
                for (vi, v) in bytes.chunks_exact(15).enumerate() {
                    let z = |i: usize| f32::from_le_bytes(v[i..i + 4].try_into().expect("fixed component"));
                    let p = [z(0), z(4), z(8)];
                    ensure!(
                        p.iter().all(|x| x.is_finite())
                            && p[2].abs() < 10000.
                            && p[0] >= 0.
                            && p[1] >= 0.
                            && p[0] <= size[0]
                            && p[1] <= size[1]
                            && (x[0] - 1.0..=x[1] + 1.0).contains(&f64::from(p[0]))
                            && (y[0] - 1.0..=y[1] + 1.0).contains(&f64::from(p[1])),
                        "Dry-stone geometry leaves its area or fitted course"
                    );
                    // Every intermediate course borders two protected openings.
                    ensure!(!attached || shaped || ((side == 0 || gate_clear(&path, 1, p))
                        && (side + 1 == course_count || gate_clear(&path, 0, p))),
                        "Dry-stone masonry intrudes into the gate opening");
                    for (i, &coord) in p.iter().enumerate() {
                        mesh.min[i] = mesh.min[i].min(coord);
                        mesh.max[i] = mesh.max[i].max(coord);
                    }
                    mesh.positions.push(p);
                    // A triangle stays in a single swatch; interpolating
                    // between atlas cells would sample unrelated colours.
                    let triangle = &bytes[(vi / 3) * 45..][..45];
                    let c = |j: usize| (usize::from(triangle[12 + j]) + usize::from(triangle[27 + j]) + usize::from(triangle[42 + j])) / 48;
                    let swatch = (c(0) << 8) | (c(1) << 4) | c(2);
                    mesh.uvs.push([((swatch % 64) * 2 + 1) as f32 / TEX_SIDE as f32, ((swatch / 64) * 2 + 1) as f32 / TEX_SIDE as f32]);
                }
                mesh.groups.push((this.texture.clone(), 0, mesh.positions.len() / 3));
                mesh.transparency.push(0);
                // The stile asset has no PWK. Extend only the two adjacent solid
                // course footprints to its measured inner faces, leaving the aperture open.
                if !wall["junctionStubOf"].is_null() {
                    for pair in path.windows(2) {
                        let (a, b) = (pair[0], pair[1]);
                        if (a[0] - b[0]).abs() > 1e-5 && (a[1] - b[1]).abs() > 1e-5 {
                            if wall["junctionTargetOf"].is_null() {
                                this.free_diagonal_tips.push(b);
                            }
                            this.angled.push(TileBounds {
                                min: [a[0].min(b[0]) as f32, a[1].min(b[1]) as f32],
                                max: [a[0].max(b[0]) as f32, a[1].max(b[1]) as f32],
                            });
                        }
                    }
                }
                let mut solid = path.clone();
                for (index, neighbour) in [(0, side.checked_sub(1)), (path.len()-1, Some(side))] {
                    if neighbour.and_then(|i| features.get(i)).is_some_and(|(_, f)| f["choice"] == "wall-squeeze") {
                        let end = path[index];
                        let inner = path[if index == 0 {1} else {index-1}];
                        let dx = end[0] - inner[0];
                        let dy = end[1] - inner[1];
                        let extension = (STILE_SEAT - STILE_CLEAR_HALF) / dx.hypot(dy);
                        solid[index] = [end[0] + dx * extension, end[1] + dy * extension];
                    }
                }
                if !packet["closed"].as_bool().unwrap_or(false) {
                    for tip in [solid[0], solid[solid.len()-1]] {
                        if tip.iter().any(|c| (c - 10.0 * (c / 10.0).round()).abs() <= 0.30) {
                            this.seam_tips.push(tip);
                        }
                    }
                }
                if !shared.is_empty() && !attached && !packet["closed"].as_bool().unwrap_or(false) {
                    protect_caps(&mut solid, shared_caps(wall, &shared));
                }
                mesh.footprint = footprint(&solid, !attached && packet["closed"].as_bool().unwrap_or(false))?;
                // A separate course may loop back across an opening. The rendered
                // mesh passing the SAT check does not prove its collision is clear.
                for tri in &mesh.footprint {
                    let points=tri.map(|p|p.map(f64::from));
                    ensure!(!openings.iter().any(|&(c,a,(h,b,f))|
                        triangle_crosses_opening(points,c,a,h,b,f)),
                        "Masonry collision crosses an attached opening");
                }
                // The clearance test above applies to the fitted masonry, excluding the frame.
                mesh.footprint.append(&mut feet);
                this.models.push(Arc::new(Flat::from(mesh)));
            }
        }
        Ok(this)
    }

    pub(crate) fn object(i: usize) -> Object {
        Object {
            model: format!("@dry-stone:{i}"),
            x: 0.,
            y: 0.,
            z: 0.,
            bearing: 0.,
            scale: 1.,
            solid: true,
            baked: true,
            appearance: None,
            id: None,
            top: None,
        }
    }

    // Small area-private texture, avoiding an extra mutable placeables.2da.
    pub(crate) fn atlas() -> Vec<u8> {
        let mut out = vec![0; 18 + TEX_SIDE * TEX_SIDE * 3];
        out[2] = 2;
        out[12..14].copy_from_slice(&(TEX_SIDE as u16).to_le_bytes());
        out[14..16].copy_from_slice(&(TEX_SIDE as u16).to_le_bytes());
        out[16] = 24;
        for y in 0..TEX_SIDE {
            for x in 0..TEX_SIDE {
                let c = (y / 2) * 64 + x / 2;
                let to = 18 + (y * TEX_SIDE + x) * 3;
                out[to..to + 3].copy_from_slice(&[((c & 15) * 17) as u8, (((c >> 4) & 15) * 17) as u8, (((c >> 8) & 15) * 17) as u8]);
            }
        }
        out
    }
}

// Use the actual fitted-course footprint generator in walkmesh tests. The
// visual mesh is irrelevant to this collision path, so no NWN assets are needed.
#[cfg(test)]
pub(crate) fn collision_test_models(wall: &Value) -> Vec<Arc<Flat>> {
    expected_courses(wall).unwrap().iter().map(|path| {
        let mesh = nwn_bake::Flat { footprint: footprint(path, wall["closed"].as_bool().unwrap_or(false)).unwrap(), ..Default::default() };
        Arc::new(Flat::from(mesh))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sharp_gate_wall() -> Value {
        json!({"id":"wall","version":"v1","shapePreset":"open-polyline","closed":false,
            "anchors":[{"x":15.,"y":22.},{"x":25.,"y":22.},{"x":25.,"y":34.},{"x":40.,"y":34.}],
            "profile":{"dryStone":{"version":"finux-wall-e04.1","cornerRadius":0.,"exposedHeightFt":4.,
                "gate":{"choice":"wall-field","fraction":29.5/37.}}}})
    }

    #[test]
    fn sharp_field_gate_retains_both_corners_and_rejects_bad_seats() {
        let wall=sharp_gate_wall();
        let courses=expected_courses(&wall).unwrap();
        assert_eq!(courses.len(),2);
        for corner in [[25.,22.],[25.,34.]] {
            assert!(courses[0].iter().any(|p|(p[0]-corner[0]).hypot(p[1]-corner[1])<1e-6));
        }
        assert!((courses[0].last().unwrap()[0]-31.165).abs()<1e-6);
        assert!((courses[1][0][0]-33.835).abs()<1e-6);
        let guide=StationGuide::from_wall(&wall).unwrap();
        let (centre,axis,_)=guide.seat(&wall["profile"]["dryStone"]["gate"]).unwrap();
        assert!((centre[0]-32.5).abs()<1e-6 && (centre[1]-34.).abs()<1e-6);
        for path in &courses {
            for tri in footprint(path,false).unwrap() {
                assert!(!triangle_crosses_opening(tri.map(|p|p.map(f64::from)),centre,axis,CLEAR_HALF,-0.45,1.795));
            }
        }
        for fraction in [0.,10./37.,22./37.,0.99,1.] {
            let mut bad=wall.clone();
            bad["profile"]["dryStone"]["gate"]["fraction"]=json!(fraction);
            assert!(expected_courses(&bad).is_err(),"bad station {fraction}");
        }
        for (key,value) in [("cornerRadius",json!(1.5)),("gate",json!({"choice":"wall-squeeze","fraction":29.5/37.}))] {
            let mut bad=wall.clone();
            bad["profile"]["dryStone"][key]=value;
            assert!(expected_courses(&bad).is_err());
        }
    }

    #[test]
    fn opening_sat_rejects_triangle_with_all_vertices_outside() {
        let c=[32.5,34.]; let a=[1.,0.];
        assert!(triangle_crosses_opening([[30.,34.],[35.,34.],[35.,36.]],c,a,CLEAR_HALF,-0.45,1.795));
        assert!(!triangle_crosses_opening([[30.,34.],[31.,34.],[31.,35.]],c,a,CLEAR_HALF,-0.45,1.795));
    }

    #[test]
    #[ignore = "requires FINUX_DRY_STONE_SHARP_GATE_HEADER from the real web worker"]
    fn validates_browser_sharp_field_gate_packet() {
        let file=std::env::var("FINUX_DRY_STONE_SHARP_GATE_HEADER").unwrap();
        let header:Value=serde_json::from_reader(std::fs::File::open(file).unwrap()).unwrap();
        let masonry=Masonry::from_header(&header,"jointqa",[60.,60.]).unwrap();
        assert_eq!(masonry.models.len(),2);
        assert!(masonry.models.iter().all(|m|!m.footprint.is_empty()));
        let mut bad=header.clone();
        bad["dryStoneNative"]["walls"][0]["courses"][1]["points"][0][0]=json!(33.935);
        assert!(Masonry::from_header(&bad,"jointqa",[60.,60.]).is_err());
        let mut bad=header.clone();
        bad["things"][1]["x"]=json!(32.6);
        assert!(Masonry::from_header(&bad,"jointqa",[60.,60.]).is_err());
    }

    #[test]
    fn shaped_wall_rejects_an_old_protocol_or_changed_stations() {
        let wall = json!({"id":"wall","version":"v1","shapePreset":"open-polyline",
            "anchors":[{"x":10.,"y":10.},{"x":24.,"y":10.},{"x":24.,"y":24.}],
            "profile":{"dryStone":{"version":"finux-wall-e04.1"}}});
        let mut h = json!({"paintCurves":[wall],"dryStoneNative":{"revision":2,"walls":[{"id":"wall","version":"v1",
            "courses":[{"points":[[10.,10.],[24.,10.],[24.,24.]],"vertices":""}]}]}});
        assert!(guard(&h).is_err());
        h["dryStoneNative"]["revision"] = json!(3);
        let error = Masonry::from_header(&h, "shp", [40.,40.]).err().expect("wrong fitted stations");
        assert!(error.to_string().contains("stations do not match"));
    }

    // Optional release acceptance uses packets emitted by the real browser
    // worker, not synthetic Rust-only approximations of those meshes.
    #[test]
    #[ignore = "requires FINUX_DRY_STONE_SHAPE_HEADERS from the companion web test"]
    fn validates_all_browser_fitted_shape_packets() {
        let dir = std::env::var("FINUX_DRY_STONE_SHAPE_HEADERS").expect("shape packet directory");
        for shape in ["road", "freeform", "open-polyline", "open-rectangle", "rectangle", "square", "circle",
                      "triangle", "pentagon", "hexagon", "octagon", "open-zigzag"] {
            let file = std::path::Path::new(&dir).join(format!("{shape}.json"));
            let mut h: Value = serde_json::from_reader(std::fs::File::open(file).unwrap()).unwrap();
            let masonry = Masonry::from_header(&h, "shp", [40.,40.]).unwrap_or_else(|err| panic!("{shape}: {err}"));
            assert_eq!(masonry.models.len(), 1, "{shape}");
            let fitted = &masonry.models[0];
            assert!(!fitted.footprint.is_empty(), "{shape}");
            assert!(fitted.footprint.iter().flatten().flatten().all(|v| v.is_finite()), "{shape}");
            let stations = &mut h["dryStoneNative"]["walls"][0]["courses"][0]["points"];
            stations[1][0] = json!(-123.);
            assert!(Masonry::from_header(&h, "shp", [40.,40.]).is_err(), "{shape}");
            println!("{shape}: fitted mesh and collision loaded, altered station rejected");
        }
    }

    #[test]
    fn aggregate_triangle_budget_refuses_the_next_course() {
        assert_eq!(LIMIT, 40 << 20);
        // Simulate the remaining budget after earlier courses without allocating 40 MiB.
        let mut remaining = LIMIT % 45 + 90;
        let triangle = base64::engine::general_purpose::STANDARD.encode([0u8; 45]);
        assert_eq!(decode_course(&triangle, &mut remaining).unwrap().len(), 45);
        assert_eq!(decode_course(&triangle, &mut remaining).unwrap().len(), 45);
        assert_eq!(remaining, LIMIT % 45);
        let error = decode_course(&triangle, &mut remaining).unwrap_err();
        assert!(error.to_string().contains("exceeds the request budget"));
        assert_eq!(remaining, LIMIT % 45);
        let mut budget = LIMIT;
        assert!(decode_course("AAAA", &mut budget).is_err());
        assert_eq!(budget, LIMIT);
    }

    #[test]
    fn attachments_need_two_independent_courses_and_keep_opening_clear() {
        let wall = json!({"anchors":[{"x":8.,"y":20.},{"x":20.27,"y":20.}],
            "profile":{"dryStone":{"version":"finux-wall-e04.1","gate":{"fraction":0.5}}}});
        let parts = expected_courses(&wall).unwrap();
        assert_eq!(parts.len(), 2);
        assert!((parts[0][2][0] - 12.8).abs() < 1e-12);
        assert!((parts[1][0][0] - 15.47).abs() < 1e-12);
        for p in parts {
            assert!(footprint(&p, false).unwrap().iter().flatten().all(|v| v[0] < 12.81 || v[0] > 15.46));
        }
    }

    #[test]
    fn long_diagonal_gate_courses_protect_aperture() {
        let wall = json!({"anchors":[{"x":5.,"y":5.},{"x":29.,"y":29.}],
            "profile":{"dryStone":{"version":"finux-wall-e04.1","gate":{"fraction":0.5}}}});
        let paths = expected_courses(&wall).unwrap();
        for (side, path) in paths.iter().enumerate() {
            let end = if side == 0 { path[2] } else { path[0] };
            assert!(gate_clear(path, side, [end[0] as f32, end[1] as f32, 5.]));
            assert!(!gate_clear(path, side, [17.,17.,5.]));
            let sign = if side == 0 { 1. } else { -1. };
            // Actual fitted Field end protrusion is about 24 mm, allowed.
            let p = [(end[0] + sign * 0.024 / 2_f64.sqrt()) as f32,
                (end[1] + sign * 0.024 / 2_f64.sqrt()) as f32, 5.];
            assert!(gate_clear(path, side, p));
        }
        let mut short = wall;
        short["profile"]["dryStone"]["gate"]["fraction"] = json!(0.05);
        assert!(expected_courses(&short).is_err());
    }

    #[test]
    fn native_gate_parts_must_share_grade_root_and_owned_members() {
        for (choice, frame, leaf) in [
            ("wall-field", "fx_dwga_jambs", "fx_dwga_oak"),
            ("wall-garden", "fx_dwga_jambs", "fx_dwga_slats"),
            ("wall-iron", "fx_dwga_piers", "fx_dwga_iron"),
            ("wall-arch-timber", "fx_dwga_arch", "fx_dwga_ad"),
            ("wall-arch-iron", "fx_dwga_arch", "fx_dwga_ai"),
        ] {
            let wall = json!({"id":"wall","version":"v1","anchors":[{"x":10.,"y":20.},{"x":34.,"y":20.}],
                "profile":{"dryStone":{"version":"finux-wall-e04.1","gate":{"choice":choice,"fraction":0.5}}}});
            let header = json!({"paintCurves":[wall],"dryStoneNative":{"revision":1,"walls":[{"id":"wall","version":"v1"}]},
                "groups":[{"id":"dry-stone-gate-wall","name":"Gate","members":["thing:1","thing:2"]}],
                "things":[{"id":1,"kind":"placeable","blueprint":frame,"x":22.,"y":20.,"bearing":0.},
                {"id":2,"kind":"door","blueprint":leaf,"x":22.,"y":20.,"bearing":0.}]});
            assert!(guard(&header).is_ok(), "{choice}");
            let mut flipped = header.clone();
            flipped["paintCurves"][0]["profile"]["dryStone"]["gate"]["flipSwing"] = json!(true);
            assert!(guard(&flipped).is_err());
            flipped["things"][1]["bearing"] = json!(std::f64::consts::PI);
            assert!(guard(&flipped).is_err());
            flipped["things"][0]["bearing"] = json!(-std::f64::consts::PI);
            assert_eq!(guard(&flipped).is_ok(), matches!(choice, "wall-field" | "wall-garden"));
            flipped["paintCurves"][0]["profile"]["dryStone"]["gate"]["flipSwing"] = json!("true");
            assert!(guard(&flipped).is_err());
            let mut nonstock = header.clone();
            nonstock["paintCurves"][0]["profile"]["dryStone"]["exposedHeightFt"] = json!(6.0);
            assert!(guard(&nonstock).is_err());
            let mut bad = header.clone();
            bad["things"][0]["zOffset"] = json!(-0.3);
            assert!(guard(&bad).is_err());
            let mut bad = header.clone();
            bad["groups"][0]["members"][1] = json!("thing:1");
            assert!(guard(&bad).is_err());
            let mut bad = header.clone();
            bad["paintCurves"][0]["profile"]["dryStone"]["gate"]["choice"] = Value::Null;
            assert!(guard(&bad).is_err());
        }
    }

    #[test]
    fn repeated_gates_split_sorted_courses_and_require_v2() {
        let wall = json!({"id":"w","version":"v1","anchors":[{"x":5.,"y":20.},{"x":35.,"y":20.}],
            "profile":{"dryStone":{"version":"finux-wall-e04.1","features":[
                {"id":"b","choice":"wall-field","fraction":0.75},
                {"id":"legacy","choice":"wall-field","fraction":0.25},
                {"id":"c","choice":"wall-iron","fraction":0.5}]}}});
        let parts = expected_courses(&wall).unwrap();
        assert_eq!(parts.len(), 4);
        assert!((parts[0][2][0] - 11.165).abs() < 1e-9);
        assert!((parts[1][0][0] - 13.835).abs() < 1e-9);
        let mut bad = wall.clone();
        bad["profile"]["dryStone"]["features"][0]["fraction"] = json!(0.51);
        assert!(expected_courses(&bad).is_err());
        let mut bad = wall.clone();
        bad["profile"]["dryStone"]["features"][0]["id"] = json!("legacy");
        assert!(expected_courses(&bad).is_err());
        assert!(guard(&json!({"paintCurves":[wall],"dryStoneNative":{"revision":1,"walls":[{"id":"w","version":"v1"}]}})).is_err());
        // Check both protected ends of an interior course.
        let path = &parts[1];
        assert!(gate_clear(path, 1, [14.,20.,0.]) && gate_clear(path, 0, [14.,20.,0.]));
        assert!(!gate_clear(path, 1, [12.5,20.,0.]));
        assert!(!gate_clear(path, 0, [20.,20.,0.]));
    }

    #[test]
    fn missing_or_mismatched_payload_refuses_export() {
        let authored = json!({"id":"wall","version":"12","profile":{"dryStone":{}}});
        assert!(guard(&json!({})).is_ok());
        assert!(guard(&json!({"paintCurves":[authored.clone()]})).is_err());
        assert!(
            guard(&json!({"paintCurves":[authored.clone()],"dryStoneNative":{"revision":1,"walls":[{"id":"wall","version":"11"}]}}))
                .is_err()
        );
        assert!(guard(&json!({"paintCurves":[authored],"dryStoneNative":{"revision":1,"walls":[{"id":"wall","version":"12"}]}})).is_ok());
    }
}

#[test]
fn refuses_unqualified_junctions_even_with_matching_native_ids() {
    for key in ["junctionStubOf", "junctionTargetOf"] {
        let mut h = serde_json::json!({"paintCurves":[{"id":"wall","version":"12","profile":{"dryStone":{}}}],
            "dryStoneNative":{"revision":1,"walls":[{"id":"wall","version":"12"}]}});
        guard(&h).unwrap();
        h["paintCurves"][0][key] = "other".into();
        assert!(guard(&h).unwrap_err().to_string().contains("T junctions"));
    }
}

#[test]
fn wall_tip_refines_only_adjacent_tiles_and_never_coarsens_openings() {
    let m = Masonry { seam_tips: vec![[10., 27.]], opening_centres: vec![[18., 25.]], ..Default::default() };
    assert_eq!(m.walk_samples(0, 2, 17), 65);
    assert_eq!(m.walk_samples(1, 2, 17), 129);
    assert_eq!(m.walk_samples(0, 2, 129), 129);
    assert_eq!(m.walk_samples(2, 2, 17), 17);
    assert_eq!(m.walk_samples(0, 3, 17), 17);
}
