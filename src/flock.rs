// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A flock's flight for the Ambience tool's flock kinds: birds worked out once at export and baked into a tile as meshes keyed in
//! its `animloop01`, so the client plays it with no script or object (docs/DESIGN-ambience.md, "Flocks"). Four styles
//! ([`Style`]): a murmuration, a V of geese and a loose band crossing the sky, and a bird soaring in circles.
//!
//! A murmuration's birds heed its seven nearest (starlings do: what keeps a murmuration's edges sharp), keeps clear of its closest, and is
//! drawn back to the whole flock, which follows a figure that repeats every loop round the placement. A hawk dives through the
//! flock's middle three times a loop, from another side each time: the flock splits round it and joins again. Birds keep between a
//! floor and a ceiling over the ground under them: over the trees, and low enough for the game's camera, which looks no higher than
//! level. The last seconds ease every bird onto where it was before the loop began, so the loop has no seam.

use glam::Vec3;

/// How a flock flies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Hundreds wheeling round the placement, splitting round a hawk ([`fly`]).
    Murmuration,
    /// A V crossing the sky once a loop along the placement's bearing, out of sight the rest of it.
    Vee,
    /// A loose band crossing as a V does, each bird weaving on its own.
    Loose,
    /// Each bird circling over the placement, banked into its turn, its circle drifting.
    Soaring,
}

/// What the pack's `flock` sets for a kind.
#[derive(Clone, Debug, PartialEq)]
pub struct FlockLook {
    pub style: Style,
    /// How many birds.
    pub birds: usize,
    /// The loop (s).
    pub seconds: f32,
    /// A bird's wingspan (m).
    pub span: f32,
    /// How far the flock's goal wanders from the placement (m); a band's spread; a soaring bird's circle.
    pub radius: f32,
    /// How far a crossing flies each side of the placement (m): from out of sight to out of sight.
    pub reach: f32,
    /// A crossing or soaring bird's speed (m/s); a murmuration's birds keep their own.
    pub speed: f32,
    /// The height it flies at, and its floor and ceiling, over the ground (m).
    pub height: f32,
    pub floor: f32,
    pub ceiling: f32,
    /// The birds' texture.
    pub texture: String,
}

/// A flock's flight: key times, and each bird's positions and turns (axis and angle) at them.
#[derive(Clone, Debug, PartialEq)]
pub struct Flight {
    pub times: Vec<f32>,
    /// By key, then bird: positions in the placement's frame (area metres less the placement's point).
    pub positions: Vec<Vec<[f32; 3]>>,
    pub turns: Vec<Vec<[f32; 4]>>,
    /// By key, then bird: its scale, 0 while out of sight; empty when every bird shows all the loop.
    pub scales: Vec<Vec<f32>>,
}

/// Keys a second: a bird at its 14 m/s moves under 3 m between keys.
pub const KEYS_PER_SECOND: f32 = 5.0;
const DT: f32 = 0.05;
const WARM: f32 = 20.0;
const BLEND: f32 = 6.0;
const SPEED: (f32, f32) = (9.0, 14.0);
const NEAREST: usize = 7;
const SEPARATION: f32 = 2.2;
const FEAR: f32 = 9.0;

/// The flock of a placement at `origin` (area metres; its height is the ground's there), scaled by `scale`, seeded by `seed`;
/// `ground` is the ground's height at an area point.
/// `bearing` (radians anticlockwise from east) is the way a crossing flies.
pub fn fly(look: &FlockLook, origin: [f32; 3], scale: f32, bearing: f32, seed: u64, ground: &dyn Fn(f32, f32) -> f32) -> Flight {
    match look.style {
        Style::Murmuration => murmuration(look, origin, scale, seed, ground),
        Style::Vee | Style::Loose => crossing(look, origin, scale, bearing, seed, ground),
        Style::Soaring => soaring(look, origin, scale, seed, ground),
    }
}

fn murmuration(look: &FlockLook, origin: [f32; 3], scale: f32, seed: u64, ground: &dyn Fn(f32, f32) -> f32) -> Flight {
    let n = look.birds.max(1);
    let loop_s = look.seconds.max(BLEND * 2.0);
    let radius = look.radius * scale;
    let mut rng = fastrand::Rng::with_seed(seed);
    let mut normal = || {
        // Box–Muller.
        let (u, v) = (rng.f32().max(1e-6), rng.f32());
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    };
    let origin = Vec3::from(origin);
    let height = look.height;
    let target = |t: f32| {
        let w = std::f32::consts::TAU * t / loop_s;
        Vec3::new(radius * w.sin(), 0.6 * radius * (2.0 * w + 0.7).sin(), height + 5.0 * (3.0 * w + 1.3).sin())
    };
    let hawk = |t: f32, mid: Vec3| {
        let w = std::f32::consts::TAU * t / loop_s;
        mid + Vec3::new((1.7 * w).cos(), (1.7 * w).sin(), 0.3) * 30.0 * (3.0 * w).cos().powi(3)
    };
    let floor = |p: Vec3| ground(origin.x + p.x, origin.y + p.y) - origin.z;

    let mut pos: Vec<Vec3> = (0..n).map(|_| target(-WARM) + Vec3::new(normal() * 4.0, normal() * 4.0, normal() * 2.0)).collect();
    let mut vel: Vec<Vec3> = (0..n).map(|_| Vec3::new(10.0 + normal(), normal(), normal() * 0.3)).collect();
    let steps = ((WARM + loop_s) / DT).round() as usize;
    let every = (1.0 / (KEYS_PER_SECOND * DT)).round() as usize;
    // Recorded from BLEND seconds before the loop: where the loop's end eases back to.
    let mut record: Vec<(f32, Vec<Vec3>, Vec<Vec3>)> = Vec::new();
    let mut dist = vec![0.0f32; n];
    let mut order: Vec<usize> = (0..n).collect();
    for s in 0..=steps {
        let t = s as f32 * DT - WARM;
        if t >= -BLEND - 1e-4 && s % every == 0 {
            record.push((t, pos.clone(), vel.clone()));
        }
        let mid = pos.iter().copied().sum::<Vec3>() / n as f32;
        let goal = target(t) - mid;
        let goal_pull = goal / goal.length().max(1.0) * goal.length().min(20.0);
        let predator = hawk(t, mid);
        let mut acc = vec![Vec3::ZERO; n];
        for i in 0..n {
            for (j, d) in dist.iter_mut().enumerate() {
                *d = if i == j { f32::MAX } else { pos[i].distance_squared(pos[j]) };
            }
            let k = NEAREST.min(n - 1);
            let (mut sep, mut ali, mut coh) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
            if k > 0 {
                order.sort_unstable_by(|&a, &b| dist[a].total_cmp(&dist[b]));
                for &j in &order[..k] {
                    ali += vel[j];
                    coh += pos[j];
                }
                ali = ali / k as f32 - vel[i];
                coh = coh / k as f32 - pos[i];
                coh.z *= 0.4; // flatter than a ball: the flock spreads into sheets
                for &j in order.iter().take_while(|&&j| dist[j] < SEPARATION * SEPARATION) {
                    let d = pos[j] - pos[i];
                    sep -= d / d.length_squared().max(0.01);
                }
            }
            let away = pos[i] - predator;
            let flee = away / away.length().max(0.1) * (FEAR - away.length()).max(0.0) * 2.5;
            let whole = mid - pos[i];
            let whole = whole / whole.length().max(1.0) * (whole.length() - 6.0).max(0.0);
            let mut a = 5.0 * sep + 2.2 * ali + 0.6 * coh + 0.35 * goal_pull + flee + 0.5 * whole;
            a.z += 0.6 * (target(t).z - pos[i].z);
            a.z *= 0.6; // birds climb less readily than they turn
            let over = pos[i].z - floor(pos[i]);
            a.z += 8.0 * (look.floor - over).max(0.0) - 8.0 * (over - look.ceiling).max(0.0);
            acc[i] = a;
        }
        for i in 0..n {
            let v = vel[i] + acc[i] * DT;
            let speed = v.length().max(1e-3);
            vel[i] = v * speed.clamp(SPEED.0, SPEED.1) / speed;
            pos[i] += vel[i] * DT;
        }
    }

    // The loop from 0 to its length; over its last BLEND seconds each bird eases onto where it was BLEND seconds before it began.
    let at = |t: f32| record.iter().min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs())).expect("recorded");
    let mut flight = Flight { times: Vec::new(), positions: Vec::new(), turns: Vec::new(), scales: Vec::new() };
    for (t, p, v) in record.iter().filter(|r| r.0 >= -1e-4 && r.0 <= loop_s + 1e-4) {
        let (mut p, mut v) = (p.clone(), v.clone());
        if *t > loop_s - BLEND {
            let w = (t - (loop_s - BLEND)) / BLEND;
            let w = w * w * (3.0 - 2.0 * w);
            let (_, p0, v0) = at(t - loop_s);
            for i in 0..n {
                p[i] = p[i].lerp(p0[i], w);
                v[i] = v[i].lerp(v0[i], w);
            }
        }
        flight.times.push(t.max(0.0));
        flight.positions.push(p.iter().map(|&q| q.to_array()).collect());
        flight.turns.push(v.iter().map(|&q| turn(q, 0.0)).collect());
    }
    if let (Some(first_p), Some(first_t)) = (flight.positions.first().cloned(), flight.turns.first().cloned()) {
        *flight.positions.last_mut().expect("keys") = first_p;
        *flight.turns.last_mut().expect("keys") = first_t;
        *flight.times.last_mut().expect("keys") = loop_s;
    }
    flight
}

/// The keys' times over a loop of `loop_s` seconds.
fn key_times(loop_s: f32) -> Vec<f32> {
    let n = (loop_s * KEYS_PER_SECOND).round() as usize;
    (0..=n).map(|k| k as f32 * loop_s / n as f32).collect()
}

/// Height over the placement's ground for a bird at `p` (placement frame): `height`, kept between the floor and the ceiling over
/// the ground under it.
fn kept(look: &FlockLook, origin: Vec3, p: Vec3, ground: &dyn Fn(f32, f32) -> f32) -> f32 {
    let under = ground(origin.x + p.x, origin.y + p.y) - origin.z;
    look.height.clamp(under + look.floor, under + look.ceiling)
}

/// Each row's heights eased over its neighbours `across` keys each way, so a crossing rides over the ground's rises smoothly.
fn ease_heights(rows: &mut [Vec<Vec3>], across: usize) {
    let Some(n) = rows.first().map(Vec::len) else { return };
    for b in 0..n {
        let zs: Vec<f32> = rows.iter().map(|r| r[b].z).collect();
        for (k, row) in rows.iter_mut().enumerate() {
            let (lo, hi) = (k.saturating_sub(across), (k + across).min(zs.len() - 1));
            // (never below the ground's floor there: the highest of the window, eased)
            let top = zs[lo..=hi].iter().copied().fold(f32::MIN, f32::max);
            let mean = zs[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
            row[b].z = mean.max(zs[k]).max(0.5 * (mean + top));
        }
    }
}

/// A V or a loose band flying once a loop from `reach` behind the placement to `reach` past it along `bearing`, shown only while it
/// crosses: out of sight it jumps back to its start, scaled to nothing.
fn crossing(look: &FlockLook, origin: [f32; 3], scale: f32, bearing: f32, seed: u64, ground: &dyn Fn(f32, f32) -> f32) -> Flight {
    let n = look.birds.max(1);
    let loop_s = look.seconds;
    let origin = Vec3::from(origin);
    let mut rng = fastrand::Rng::with_seed(seed);
    let (reach, spread) = (look.reach * scale, look.radius * scale);
    let along = Vec3::new(bearing.cos(), bearing.sin(), 0.0);
    let side = Vec3::new(-along.y, along.x, 0.0);
    // (the pass a little to one side of the placement, and when in the loop it starts)
    let offset = side * (rng.f32() - 0.5) * 20.0 * scale;
    let cross_s = (2.0 * reach / look.speed).min(loop_s - 2.0);
    let start = rng.f32() * (loop_s - cross_s - 1.0) + 0.5;
    // Each bird's place in the flock (behind the leader, beside it) and its weave: amplitude and phase on three axes.
    let place: Vec<Vec3> = (0..n)
        .map(|i| match look.style {
            Style::Vee => {
                let rank = i.div_ceil(2) as f32;
                let gap = look.span * 1.6;
                let sign = if i % 2 == 1 { 1.0 } else { -1.0 };
                // (the arms a little uneven, as geese fly them)
                along * (-rank * gap * 0.8) + side * (sign * rank * gap * (0.55 + 0.1 * rng.f32())) + Vec3::Z * rank * 0.15
            }
            _ => Vec3::new(rng.f32() - 0.5, rng.f32() - 0.5, (rng.f32() - 0.5) * 0.4) * spread * 2.0,
        })
        .collect();
    let weave: Vec<[f32; 6]> = (0..n)
        .map(|_| {
            let amp = if look.style == Style::Vee { 0.25 } else { spread * 0.35 };
            [amp, amp * 0.5, rng.f32() * 6.3, rng.f32() * 6.3, 0.3 + rng.f32() * 0.4, 0.2 + rng.f32() * 0.3]
        })
        .collect();
    let times = key_times(loop_s);
    let at = |t: f32, i: usize| {
        let u = ((t - start) / cross_s).clamp(0.0, 1.0);
        let lead = offset + along * (-reach + 2.0 * reach * u);
        let [a, az, ph, pz, f, fz] = weave[i];
        let w = std::f32::consts::TAU * t;
        lead + place[i] + side * a * (f * w * 0.2 + ph).sin() + Vec3::Z * az * (fz * w * 0.2 + pz).sin()
    };
    let mut rows: Vec<Vec<Vec3>> = times
        .iter()
        .map(|&t| {
            (0..n)
                .map(|i| {
                    let p = at(t, i);
                    Vec3::new(p.x, p.y, kept(look, origin, p, ground) + p.z)
                })
                .collect()
        })
        .collect();
    ease_heights(&mut rows, (2.0 * KEYS_PER_SECOND) as usize);
    let shown = |t: f32| t >= start - 1e-4 && t <= start + cross_s + 1e-4;
    let mut flight = Flight { times: times.clone(), positions: Vec::new(), turns: Vec::new(), scales: Vec::new() };
    let end = start + cross_s;
    for (k, &t) in times.iter().enumerate() {
        // (a key past the end holds where the pass ended while the birds shrink away; after that, out of sight, back at the start,
        // so the loop's last key is its first)
        let row = if t > end + 1.5 / KEYS_PER_SECOND { &rows[0] } else { &rows[k] };
        flight.positions.push(row.iter().map(Vec3::to_array).collect());
        flight.turns.push((0..n).map(|i| turn((at(t + 0.1, i) - at(t, i)) * 10.0 + along * 1e-3, 0.0)).collect());
        flight.scales.push(vec![if shown(t) { 1.0 } else { 0.0 }; n]);
    }
    flight
}

/// Each bird circling a centre that drifts round the placement, a whole number of turns a loop, rising and sinking a little, banked
/// as a bird gliding in a turn is.
fn soaring(look: &FlockLook, origin: [f32; 3], scale: f32, seed: u64, ground: &dyn Fn(f32, f32) -> f32) -> Flight {
    let n = look.birds.max(1);
    let loop_s = look.seconds;
    let origin = Vec3::from(origin);
    let mut rng = fastrand::Rng::with_seed(seed);
    let tau = std::f32::consts::TAU;
    let birds: Vec<(f32, f32, f32, Vec3, f32)> = (0..n)
        .map(|i| {
            let r = look.radius * scale * (0.8 + 0.4 * rng.f32());
            let turns = (look.speed * loop_s / (tau * r)).round().max(1.0);
            let dir = if rng.bool() { 1.0 } else { -1.0 };
            let centre = if i == 0 { Vec3::ZERO } else { Vec3::new(rng.f32() - 0.5, rng.f32() - 0.5, 0.0) * 30.0 * scale };
            (r, turns * dir, rng.f32() * tau, centre, (rng.f32() - 0.5) * 6.0)
        })
        .collect();
    let at = |t: f32, (r, turns, phase, centre, lift): (f32, f32, f32, Vec3, f32)| {
        let w = tau * t / loop_s;
        let drift = Vec3::new(w.cos(), (2.0 * w).sin() * 0.5, 0.0) * r * 0.4;
        let a = turns * w + phase;
        let p = centre + drift + Vec3::new(a.cos(), a.sin(), 0.0) * r;
        (p, lift + 2.5 * (w + phase).sin())
    };
    let times = key_times(loop_s);
    let mut flight = Flight { times: times.clone(), positions: Vec::new(), turns: Vec::new(), scales: Vec::new() };
    for &t in &times {
        let mut row = Vec::new();
        let mut turns = Vec::new();
        for &b in &birds {
            let (p, lift) = at(t, b);
            let z = kept(look, origin, p, ground) + lift;
            row.push([p.x, p.y, z]);
            let (q, ql) = at(t + 0.1, b);
            let v = Vec3::new(q.x - p.x, q.y - p.y, ql - lift) * 10.0;
            let speed = v.length();
            // (banked: tan(bank) = v^2 / (r g), into the turn)
            let bank = (speed * speed / (b.0 * 9.81)).atan() * b.1.signum();
            turns.push(turn(v, bank));
        }
        flight.positions.push(row);
        flight.turns.push(turns);
    }
    flight
}

/// A bird's turn for flying along `v`: its nose (+x) along it, nose up as it climbs, rolled by `bank` (radians, positive lowering its
/// left wing) (axis and angle).
fn turn(v: Vec3, bank: f32) -> [f32; 4] {
    let yaw = v.y.atan2(v.x);
    let pitch = v.z.atan2(v.x.hypot(v.y));
    let q = glam::Quat::from_rotation_z(yaw) * glam::Quat::from_rotation_y(-pitch) * glam::Quat::from_rotation_x(-bank);
    let (axis, angle) = q.normalize().to_axis_angle();
    if angle.abs() < 1e-6 { [0.0, 0.0, 1.0, 0.0] } else { [axis.x, axis.y, axis.z, angle] }
}

/// A bird's mesh with wingspan `span`: wings in a shallow V, drawn from both sides (the client culls back faces). Vertices and
/// faces (three corners each).
pub fn bird(span: f32) -> ([[f32; 3]; 4], [[u32; 3]; 4]) {
    let h = span / 2.0;
    ([[0.12, 0.0, 0.0], [-0.12, 0.0, 0.0], [-0.02, h, 0.05], [-0.02, -h, 0.05]], [[0, 2, 1], [0, 1, 3], [0, 1, 2], [0, 3, 1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> FlockLook {
        FlockLook {
            style: Style::Murmuration,
            reach: 150.0,
            speed: 12.0,
            birds: 60,
            seconds: 20.0,
            span: 0.5,
            radius: 12.0,
            height: 22.0,
            floor: 14.0,
            ceiling: 30.0,
            texture: "lspt_bird".into(),
        }
    }

    #[test]
    fn a_flock_loops_without_a_seam_and_the_same_seed_flies_the_same() {
        let flat = |_: f32, _: f32| 0.0;
        let a = fly(&look(), [50.0, 50.0, 0.0], 1.0, 0.0, 7, &flat);
        assert_eq!(a.times.len(), 101);
        assert_eq!((a.times[0], *a.times.last().unwrap()), (0.0, 20.0));
        assert_eq!(a.positions[0], *a.positions.last().unwrap());
        // No bird jumps between keys: at most its top speed for a key's time, with room for the eased last seconds.
        for k in 1..a.times.len() {
            let dt = a.times[k] - a.times[k - 1];
            for b in 0..60 {
                let d = Vec3::from(a.positions[k][b]).distance(Vec3::from(a.positions[k - 1][b]));
                assert!(d <= SPEED.1 * dt * 1.6, "bird {b} moved {d} m in {dt} s at key {k}");
            }
        }
        assert_eq!(a, fly(&look(), [50.0, 50.0, 0.0], 1.0, 0.0, 7, &flat));
        assert_ne!(a.positions[10], fly(&look(), [50.0, 50.0, 0.0], 1.0, 0.0, 8, &flat).positions[10]);
    }

    #[test]
    fn a_flock_keeps_over_rising_ground() {
        // Ground rising 1 m in 5 east of the placement: the birds keep near their floor over it, never into it.
        let hill = |x: f32, _: f32| ((x - 50.0) * 0.2).max(0.0);
        let f = fly(&look(), [50.0, 50.0, 0.0], 1.0, 0.0, 3, &hill);
        let lowest = f.positions.iter().flatten().map(|p| p[2] - hill(50.0 + p[0], 50.0 + p[1])).fold(f32::MAX, f32::min);
        assert!(lowest > 5.0, "a bird came within {lowest} m of the ground");
    }

    #[test]
    fn a_birds_turn_points_its_nose_along_its_flight() {
        let [x, y, z, a] = turn(Vec3::new(0.0, 10.0, 0.0), 0.0);
        let q = glam::Quat::from_axis_angle(Vec3::new(x, y, z), a);
        assert!((q * Vec3::X).distance(Vec3::Y) < 1e-4);
        let [x, y, z, a] = turn(Vec3::new(10.0, 0.0, 10.0), 0.0);
        let nose = glam::Quat::from_axis_angle(Vec3::new(x, y, z), a) * Vec3::X;
        assert!(nose.distance(Vec3::new(1.0, 0.0, 1.0).normalize()) < 1e-4, "{nose}");
    }

    #[test]
    fn a_vee_crosses_along_its_bearing_once_a_loop_shown_only_while_it_crosses() {
        let vee = FlockLook { style: Style::Vee, birds: 11, seconds: 40.0, span: 1.5, radius: 0.0, speed: 15.0, ..look() };
        let flat = |_: f32, _: f32| 0.0;
        let north = std::f32::consts::FRAC_PI_2;
        let f = fly(&vee, [50.0, 50.0, 0.0], 1.0, north, 4, &flat);
        assert_eq!(f.positions[0], *f.positions.last().unwrap(), "the loop closes");
        let shown: Vec<usize> = (0..f.times.len()).filter(|&k| f.scales[k][0] > 0.0).collect();
        let (first, last) = (shown[0], *shown.last().unwrap());
        assert_eq!(shown.len(), last - first + 1, "one pass");
        // 300 m at 15 m/s: 20 s shown, the rest hidden.
        assert!((f.times[last] - f.times[first] - 20.0).abs() < 0.5, "{} s", f.times[last] - f.times[first]);
        // Flying north from out of sight to out of sight, the leader ahead, the others behind it on both sides.
        let lead = |k: usize| Vec3::from(f.positions[k][0]);
        assert!(lead(first).y < -140.0 && lead(last).y > 140.0, "{} to {}", lead(first), lead(last));
        let mid = (first + last) / 2;
        let behind = (1..11).all(|b| f.positions[mid][b][1] < f.positions[mid][0][1]);
        let (left, right) = (1..11).partition::<Vec<_>, _>(|&b| f.positions[mid][b][0] < f.positions[mid][0][0]);
        assert!(behind && left.len() == 5 && right.len() == 5, "{left:?} {right:?}");
        // Shown, no bird jumps; the jump back to the start is hidden at both ends of it.
        for k in first + 1..=last {
            for b in 0..11 {
                let d = Vec3::from(f.positions[k][b]).distance(Vec3::from(f.positions[k - 1][b]));
                assert!(d < 15.0 * 0.2 * 1.5, "bird {b} moved {d} m at key {k}");
            }
        }
        for k in 1..f.times.len() {
            let jump = Vec3::from(f.positions[k][0]).distance(Vec3::from(f.positions[k - 1][0])) > 10.0;
            assert!(!jump || (f.scales[k][0] == 0.0 && f.scales[k - 1][0] == 0.0), "a jump shown at key {k}");
        }
        // Nose along the bearing.
        let [x, y, z, a] = f.turns[mid][0];
        let nose = glam::Quat::from_axis_angle(Vec3::new(x, y, z), a) * Vec3::X;
        assert!(nose.y > 0.95, "{nose}");
    }

    #[test]
    fn a_loose_band_keeps_over_the_ground_it_crosses() {
        let band = FlockLook {
            style: Style::Loose,
            birds: 6,
            seconds: 40.0,
            radius: 6.0,
            reach: 120.0,
            speed: 11.0,
            height: 16.0,
            floor: 10.0,
            ceiling: 26.0,
            ..look()
        };
        // A ridge 20 m high across its path.
        let ridge = |x: f32, _: f32| (20.0 - (x - 80.0).abs() * 0.5).max(0.0);
        let f = fly(&band, [50.0, 50.0, 0.0], 1.0, 0.0, 9, &ridge);
        for (k, row) in f.positions.iter().enumerate() {
            for (b, p) in row.iter().enumerate() {
                if f.scales[k][b] > 0.0 {
                    let over = p[2] - ridge(50.0 + p[0], 50.0 + p[1]);
                    assert!(over > 6.0, "bird {b} {over} m over the ground at key {k}");
                }
            }
        }
    }

    #[test]
    fn a_soaring_bird_circles_banked_into_its_turn_and_its_loop_closes() {
        let hawk = FlockLook {
            style: Style::Soaring,
            birds: 1,
            seconds: 40.0,
            span: 1.3,
            radius: 16.0,
            speed: 9.0,
            height: 24.0,
            floor: 16.0,
            ceiling: 34.0,
            ..look()
        };
        let flat = |_: f32, _: f32| 0.0;
        let f = fly(&hawk, [50.0, 50.0, 0.0], 1.0, 0.0, 2, &flat);
        assert!(f.scales.is_empty(), "shown all the loop");
        let (a, b) = (Vec3::from(f.positions[0][0]), Vec3::from(*f.positions.last().unwrap().first().unwrap()));
        assert!(a.distance(b) < 0.01, "{a} {b}");
        for row in &f.positions {
            let p = Vec3::from(row[0]);
            assert!(p.truncate().length() < 16.0 * 1.2 * 1.4 + 1.0 && (16.0..=34.0).contains(&(p.z + 3.0)), "{p}");
        }
        // Its inner wing low: the wing on the side of the circle's centre points down.
        for k in [10, 50, 120] {
            let [x, y, z, ang] = f.turns[k][0];
            let q = glam::Quat::from_axis_angle(Vec3::new(x, y, z), ang);
            let (p, next) = (Vec3::from(f.positions[k][0]), Vec3::from(f.positions[k + 1][0]));
            let (prev, v) = (Vec3::from(f.positions[k - 1][0]), next - p);
            let inward = (next - p) - (p - prev); // towards the turn's centre
            let left = q * Vec3::Y;
            let inner = if left.truncate().dot(inward.truncate()) > 0.0 { left } else { -left };
            assert!(inner.z < -0.1, "key {k}: inner wing {inner}, flying {v}");
        }
    }
}
