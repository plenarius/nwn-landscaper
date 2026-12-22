// SPDX-License-Identifier: MIT
//! Independently verify only the fitted E04 centreline. The web editor is
//! authoritative for the presets and their editable anchors. Do not trust a
//! client-supplied alternative collision curve for a saved wall.
use anyhow::{Result, ensure};

type Pt = [f64; 2];
const RADIUS: f64 = 1.5;
const STEP: f64 = 0.025;
const MAX_STATIONS: usize = 16_000;

fn add(a: Pt, b: Pt) -> Pt { [a[0] + b[0], a[1] + b[1]] }
fn sub(a: Pt, b: Pt) -> Pt { [a[0] - b[0], a[1] - b[1]] }
fn mul(a: Pt, n: f64) -> Pt { [a[0] * n, a[1] * n] }
fn norm(a: Pt) -> f64 { a[0].hypot(a[1]) }
fn distance(a: Pt, b: Pt) -> f64 { norm(sub(a, b)) }
fn angle(a: Pt) -> f64 { a[1].atan2(a[0]) }
fn polar(a: f64) -> Pt { [a.cos(), a.sin()] }
fn steps(length: f64) -> usize { (length / STEP - 1e-9).ceil() as usize }

pub(super) fn required(shape: Option<&str>, count: usize) -> bool {
    match shape {
        Some("open-polyline") => count != 2,
        Some("squircle" | "circle" | "open-rectangle" | "rectangle" | "square" | "triangle" | "pentagon" | "hexagon" | "octagon" | "open-zigzag") => true,
        _ => false,
    }
}

struct Corner { start: Pt, end: Pt, trim: f64, centre: Pt, turn: f64 }

pub(super) fn guide(points: &[Pt], closed: bool, shape: Option<&str>, radius: f64) -> Result<Option<Vec<Pt>>> {
    if !required(shape, points.len()) { return Ok(None); }
    ensure!(points.len() >= if closed { 3 } else { 2 }, "Incomplete dry-stone shape");
    ensure!(points.iter().flatten().all(|n| n.is_finite()), "Invalid dry-stone anchor");
    ensure!(radius.is_finite() && radius >= 0., "Invalid dry-stone corner radius");
    let mut out = Vec::new();
    if shape == Some("circle") {
        ensure!(closed && points.len() >= 4, "A dry-stone circle needs four or more points");
        let u = sub(points[1], points[0]);
        let v = sub(points[2], points[0]);
        let det = 2. * (u[0] * v[1] - u[1] * v[0]);
        ensure!(det.abs() >= 1e-9, "The dry-stone circle needs non-collinear anchors");
        let uu = u[0] * u[0] + u[1] * u[1];
        let vv = v[0] * v[0] + v[1] * v[1];
        let c = add(points[0], [(uu * v[1] - vv * u[1]) / det, (u[0] * vv - v[0] * uu) / det]);
        let r = distance(points[0], c);
        ensure!(r >= RADIUS && points.iter().all(|&p| (distance(p, c) - r).abs() <= 1e-5), "Invalid dry-stone circle");
        let a = angle(sub(points[0], c));
        let n = steps(std::f64::consts::TAU * r);
        ensure!(n < MAX_STATIONS, "Dry-stone fit exceeds the station budget");
        for i in 0..n {
            out.push(add(c, mul(polar(a + std::f64::consts::TAU * i as f64 / n as f64), r)));
        }
        return Ok(Some(out));
    }
    let n = points.len();
    let minimum = match shape {
        Some("square" | "rectangle") => 4,
        Some("triangle") => 3, Some("pentagon") => 5, Some("hexagon") => 6, Some("octagon") => 8,
        _ => 0,
    };
    ensure!(minimum == 0 || (closed && n >= minimum), "Incomplete closed dry-stone wall");
    ensure!(shape != Some("open-rectangle") || (!closed && n == 4), "Invalid open dry-stone rectangle");
    ensure!(shape != Some("open-zigzag") || (!closed && n >= 3), "Incomplete angled dry-stone wall");
    let mut corners = Vec::with_capacity(n);
    for (i, &p) in points.iter().enumerate() {
        let flat = || Corner { start: p, end: p, trim: 0., centre: p, turn: 0. };
        if !closed && (i == 0 || i + 1 == n) {
            corners.push(flat());
            continue;
        }
        let v = sub(p, points[(i + n - 1) % n]);
        let w = sub(points[(i + 1) % n], p);
        ensure!(norm(v) >= 0.04 && norm(w) >= 0.04, "Coincident dry-stone anchors");
        let v = mul(v, 1. / norm(v));
        let w = mul(w, 1. / norm(w));
        let turn = (v[0] * w[1] - v[1] * w[0]).atan2(v[0] * w[0] + v[1] * w[1]);
        if turn.abs() < 1e-8 {
            corners.push(flat());
            continue;
        }
        ensure!(turn.abs() < std::f64::consts::PI - 1e-6, "A wall corner reverses onto itself");
        if radius == 0. { corners.push(flat()); continue; }
        let trim = radius * (turn.abs() / 2.).tan();
        let start = sub(p, mul(v, trim));
        corners.push(Corner { start, end: add(p, mul(w, trim)), trim,
            centre: add(start, mul([-v[1], v[0]], turn.signum() * radius)), turn });
    }
    let count = if closed { n } else { n - 1 };
    let add_arc = |c: &Corner, out: &mut Vec<Pt>| {
        out.push(c.start);
        if c.turn != 0. {
            let a = angle(sub(c.start, c.centre));
            let n = steps(c.turn.abs() * radius).max(2);
            for i in 1..n {
                out.push(add(c.centre, mul(polar(a + c.turn * i as f64 / n as f64), radius)));
            }
            out.push(c.end);
        }
    };
    add_arc(&corners[0], &mut out);
    for i in 0..count {
        let k = (i + 1) % n;
        let a = &corners[i];
        let b = &corners[k];
        ensure!(distance(points[i], points[k]) - a.trim - b.trim >= 0.04, "Dry-stone legs are too short for the fitted corners");
        let n = steps(distance(a.end, b.start));
        ensure!(n < MAX_STATIONS && out.len() + n < MAX_STATIONS, "Dry-stone fit exceeds the station budget");
        for j in 1..n {
            out.push(add(a.end, mul(sub(b.start, a.end), j as f64 / n as f64)));
        }
        // The web worker strips the terminal repeat before transmission.
        if k != 0 { add_arc(b, &mut out); }
        ensure!(out.len() < MAX_STATIONS, "Dry-stone fit exceeds the station budget");
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angled_run_uses_actual_fitted_collision_curve() {
        let p = [[10., 10.], [24., 10.], [24., 24.]];
        let g = guide(&p, false, Some("open-polyline"), RADIUS).unwrap().unwrap();
        assert_eq!(g.len(), 1096, "cross-language corner fixture");
        assert_eq!(g.first(), p.first());
        assert_eq!(g.last(), p.last());
        assert!(!g.contains(&p[1]));
        assert!(g.iter().any(|p| p[0] > 23.5 && p[1] > 10.25 && p[1] < 11.0));
        assert!(guide(&[[10.,10.], [11.,10.], [11.,11.]], false, Some("open-polyline"), RADIUS).is_err());
        assert!(guide(&p[..2], false, Some("open-polyline"), RADIUS).unwrap().is_none());
    }
}
