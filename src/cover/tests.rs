// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

use base64::Engine;

fn b64(v: &[u8]) -> serde_json::Value {
    base64::engine::general_purpose::STANDARD.encode(v).into()
}

const GRASS: u8 = 2 << 5;

#[test]
fn samples_read() {
    assert_eq!(read(0), None);
    assert_eq!(read(GRASS), None, "none of it");
    assert_eq!(read(GRASS | 31), Some((Kind::Grass, 1.0)));
    assert_eq!(read(5 << 5 | 31).map(|k| k.0), Some(Kind::Mixed));
    assert_eq!(read(6 << 5 | 31).map(|k| k.0), Some(Kind::Dandelions));
    assert_eq!(read(7 << 5 | 31), None);
}

#[test]
fn an_areas_cover_thins_past_its_edge() {
    let own = vec![GRASS | 31; 9];
    let c = of(&b64(&own), 3, 3, 20, 0.625).unwrap();
    assert_eq!(c.len(), 43 * 43);
    let at = |i: usize| c[21 * 43 + i] & FULL;
    assert_eq!((at(20), at(22)), (31, 31));
    assert!(at(15) < 31 && at(15) > at(10), "{} {}", at(15), at(10));
    assert_eq!(at(0), 0);
    assert_eq!(of(&b64(&c), 3, 3, 20, 0.625).unwrap(), c, "one over the whole grid is taken as it is");
    assert!(of(&serde_json::Value::Null, 3, 3, 20, 0.625).unwrap().is_empty());
    assert!(of(&b64(&[0; 9]), 3, 3, 20, 0.625).unwrap().is_empty());
    assert!(of(&b64(&[1; 8]), 3, 3, 0, 0.625).is_err(), "too few");
    assert!(of(&b64(&[7 << 5 | 1; 9]), 3, 3, 0, 0.625).is_err(), "no such kind");
}

#[test]
fn a_road_keeps_its_ground_clear() {
    let mut c = vec![GRASS | 9; 10];
    clear_curves(&mut c, &serde_json::json!([{ "runs": [[2, 3], [9, 40], [80, 2]] }, {}]));
    assert_eq!(c.iter().map(|v| u8::from(*v > 0)).collect::<Vec<_>>(), [1, 1, 0, 0, 0, 1, 1, 1, 1, 0]);
}

/// The editor grows the same plants (its tests/cover.test.js holds the same numbers).
#[test]
fn the_same_plants_as_the_editor() {
    let grown = |v: u8| {
        let mut out = Vec::new();
        for j in -2..6 {
            for i in -2..6 {
                out.extend(spot(i, j, &|_, _| v).map(|s| {
                    let mm = |x: f64| (x * 1000.0).round() as i64;
                    (i, j, mm(s.x), mm(s.y), s.kind as i64, mm(s.size))
                }));
            }
        }
        out
    };
    assert_eq!(
        grown(GRASS | 8),
        [
            (4, -2, 2127, -914, 1, 889),
            (5, -2, 2696, -716, 1, 601),
            (1, -1, 786, -378, 1, 45),
            (3, -1, 1659, -120, 1, 791),
            (4, 0, 2047, 446, 1, 6),
            (5, 1, 2921, 725, 1, 512),
            (5, 2, 2537, 1273, 1, 446),
            (3, 3, 1822, 1620, 1, 930),
            (2, 4, 1201, 2094, 1, 751)
        ]
    );
    let mixed = grown(5 << 5 | 31);
    assert_eq!(mixed.len(), 43);
    assert_eq!(
        mixed[..6],
        [
            (2, -2, 1089, -794, 0, 761),
            (3, -2, 1717, -859, 0, 494),
            (4, -2, 2127, -914, 2, 889),
            (5, -2, 2696, -716, 1, 601),
            (1, -1, 786, -378, 1, 45),
            (2, -1, 1394, -186, 3, 107)
        ]
    );
    // Each kind's first eight plants on level ground: triangles, and the sums of their corners' places, colours and normals.
    let sums = [1u8, 2, 3, 4, 6].map(|kind| {
        let mut m = Mesh::default();
        let mut n = 0;
        for i in 0.. {
            if let Some(s) = spot(i, -3, &|_, _| kind << 5 | 31) {
                grow(&s, [i, -3], [0.0, 0.0, 1.0], &|_, _| 2.0, &mut m);
                n += 1;
                if n == 8 {
                    break;
                }
            }
        }
        let sum = |v: Vec<f32>| (v.iter().map(|c| f64::from(*c)).sum::<f64>() * 100.0).round() / 100.0;
        (
            m.positions.len() / 3,
            sum(m.positions.iter().flatten().copied().collect()),
            sum(m.uvs.iter().flatten().copied().collect()),
            sum(m.normals.iter().flatten().copied().collect()),
        )
    });
    let expected = [
        (105, 1179.91, 446.16, 201.86),
        (256, 2932.68, 400.61, 718.09),
        (342, 3910.25, 770.47, 968.48),
        (344, 4006.79, 1090.35, 1021.85),
        (444, 5034.32, 883.22, 1007.78),
    ];
    assert_eq!(sums, expected);
}

/// The first sixteen columns keep the middles they had on a sheet of sixteen, so tiles exported before more were added still
/// find their colours (the editor's tests/cover.test.js checks the same pixels).
#[test]
fn the_sheet_keeps_its_first_columns_where_they_were() {
    let s = sheet();
    assert_eq!((s.width, s.height), (512, 64));
    let px = |x: u32, y: u32| &s.data[((y * s.width + x) * 4) as usize..][..3];
    for c in 0..16u32 {
        let x = ((f64::from(c) + 0.5) / 16.0 * 512.0) as u32;
        assert_eq!(u_of(c), (f64::from(c) + 0.5) / 16.0);
        for y in [0, 31, 63] {
            assert_eq!(px(x - 1, y), px(x, y), "column {c}");
        }
    }
    assert_eq!(px(304, 31), [235, 195, 44], "the buttercup's yellow");
    assert_eq!(px(128, 31), [246, 197, 28], "the dandelion's head, between");
}

/// A dandelion: a few toothed leaves and one to five stems, each with a seven-rayed head or a bud.
#[test]
fn dandelions_grow_heads_on_stems() {
    let mut kinds = std::collections::BTreeSet::new();
    for i in 0..400 {
        let Some(s) = spot(i, 7, &|_, _| 6 << 5 | 31) else { continue };
        assert_eq!(s.kind, Kind::Dandelions);
        let mut m = Mesh::default();
        grow(&s, [i, 7], [0.0, 0.0, 1.0], &|_, _| 0.0, &mut m);
        let high = m.positions.iter().map(|p| p[2]).fold(0.0, f32::max);
        assert!(high > 0.05 && high < 0.42, "{high} m high");
        let heads = m.uvs.chunks(3).filter(|t| (f64::from(t[0][0]) - u_of(DHEAD)).abs() < 1e-6).count();
        assert_eq!(heads % 7, 0);
        assert!(heads <= 35);
        kinds.insert(m.positions.len() / 3);
    }
    assert!(kinds.len() > 10, "no two alike");
}
