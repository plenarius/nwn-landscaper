// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What an import found, to measure the area against since: its ground's heights, where each of its objects stood, and its fixed
//! parts' footprint ground. An import writes it ([`FILE`]); one made before that, or with tiles swapped since, finds it again by
//! importing its kept original once.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use anyhow::Result;
use base64::Engine as _;

use super::Imported;
use super::swap::{SWAPS, game_for, read_are};
use crate::paint;

/// The record's file in an import's folder.
pub const FILE: &str = "as-imported.json";

/// An import's area as it found it.
#[derive(Default)]
pub struct AsImported {
    /// Height samples across (tiles × 16 + 1).
    pub width: usize,
    /// The ground's heights, rows from the south.
    pub heights: Vec<f32>,
    /// Where each of its objects stood (x, y, z), by key (`<xx><yy>` or `<xx><yy>_<k>`).
    pub objects: HashMap<String, [f32; 3]>,
    /// Each fixed part's footprint corners' ground, by key and footprint triangle ([`tri_key`]); empty when read from [`FILE`]
    /// (its parts keep their own: [`crate::models::Flat::footprint_ground`]).
    pub fixed: FixedGround,
}

/// A fixed part's footprint corners' ground as imported: by tile key, then by footprint triangle ([`tri_key`]).
pub type FixedGround = BTreeMap<String, HashMap<[i32; 6], [f32; 3]>>;

/// Footprint triangle `t`, to the millimetre: how [`FixedGround`] finds a triangle again.
pub fn tri_key(t: &[[f32; 2]; 3]) -> [i32; 6] {
    let m = |v: f32| (v * 1000.0).round() as i32;
    [m(t[0][0]), m(t[0][1]), m(t[1][0]), m(t[1][1]), m(t[2][0]), m(t[2][1])]
}

/// The fixed parts' footprint ground among import objects `objects`.
fn fixed_of(objects: &[super::ImportedObject]) -> FixedGround {
    objects
        .iter()
        .filter(|o| o.flat.fixed)
        .map(|o| (o.key.clone(), o.flat.footprint.iter().map(tri_key).zip(o.flat.footprint_ground.iter().copied()).collect()))
        .collect()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Stored {
    width: usize,
    /// Base64 of the heights' f32 bytes.
    heights: String,
    objects: BTreeMap<String, [f32; 3]>,
}

impl AsImported {
    /// What import `imp` found.
    pub fn of(imp: &Imported) -> AsImported {
        AsImported {
            width: imp.width as usize * 16 + 1,
            heights: imp.heights.clone(),
            objects: imp.objects.iter().map(|o| (o.key.clone(), [o.x, o.y, o.z])).collect(),
            fixed: fixed_of(&imp.objects),
        }
    }

    /// The ground at area point (x, y) as imported.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        super::ground_at(&self.heights, self.width, x, y)
    }

    /// Writes it into import folder `dir` ([`FILE`]).
    pub fn write(&self, dir: &Path) -> Result<()> {
        let bytes: Vec<u8> = self.heights.iter().flat_map(|h| h.to_le_bytes()).collect();
        let stored = Stored {
            width: self.width,
            heights: base64::engine::general_purpose::STANDARD.encode(bytes),
            objects: self.objects.iter().map(|(k, v)| (k.clone(), *v)).collect(),
        };
        std::fs::write(dir.join(FILE), serde_json::to_vec(&stored)?)?;
        Ok(())
    }

    fn read(dir: &Path) -> Result<AsImported> {
        let s: Stored = serde_json::from_slice(&std::fs::read(dir.join(FILE))?)?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(s.heights)?;
        Ok(AsImported {
            width: s.width,
            heights: bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
            objects: s.objects.into_iter().collect(),
            fixed: FixedGround::new(),
        })
    }
}

/// Import `name`'s area as it found it: its [`FILE`], or, for an import made before it was kept or with tiles swapped since,
/// its kept original imported again (with its swaps), once a version of it. None when neither can be read (its tileset missing).
pub fn as_imported(name: &str) -> Option<Arc<AsImported>> {
    static CACHE: Cache<PathBuf, Vec<SystemTime>, Option<Arc<AsImported>>> = Mutex::new(VecDeque::new());
    let dir = paint::import_dir(name);
    let when = |f: &str| std::fs::metadata(dir.join(f)).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let version = vec![when("area.are"), when(SWAPS), when(FILE)];
    cached(&CACHE, dir.clone(), version, || {
        let found = if dir.join(FILE).is_file() && !dir.join(SWAPS).is_file() {
            AsImported::read(&dir)
        } else {
            (|| -> Result<AsImported> {
                let game = game_for(&dir)?;
                let rec = std::fs::read(dir.join("keep.json")).ok().and_then(|b| serde_json::from_slice::<crate::keep::Record>(&b).ok());
                let mouths = rec.is_some_and(|r| r.mouths);
                Ok(AsImported::of(&super::import_as(&game.data, &read_are(&dir)?.root, mouths)?))
            })()
        };
        found.map_err(|e| progress!("{name}: the area as imported can't be found again ({e:#})")).ok().map(Arc::new)
    })
}

/// The last few values asked for, each by key and version; each worked out once, outside the lock.
type Cache<K, V, T> = Mutex<VecDeque<(K, V, Arc<OnceLock<T>>)>>;

/// How many imports [`as_imported`] keeps.
const KEPT: usize = 4;

/// `cache`'s value for `key` at `version`, worked out by `load` when it has none. The lock is held only to find or add the entry:
/// one load waits only for another load of the same key and version. Keeps the [`KEPT`] last asked for.
fn cached<K: PartialEq + Clone, V: PartialEq, T: Clone>(cache: &Cache<K, V, T>, key: K, version: V, load: impl FnOnce() -> T) -> T {
    let cell = {
        let mut c = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let i = c.iter().position(|(k, v, _)| *k == key && *v == version);
        let entry = match i {
            Some(i) => c.remove(i).expect("found"),
            None => {
                c.retain(|(k, ..)| *k != key);
                (key, version, Arc::new(OnceLock::new()))
            }
        };
        let cell = entry.2.clone();
        c.push_back(entry);
        while c.len() > KEPT {
            c.pop_front();
        }
        cell
    };
    cell.get_or_init(load).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slow load of one import doesn't hold up another's, a version loads once, and only the last few are kept.
    #[test]
    fn imports_load_each_once_apart_and_few_are_kept() {
        let cache: Cache<u32, u32, u32> = Mutex::new(VecDeque::new());
        let loads = std::sync::atomic::AtomicU32::new(0);
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        std::thread::scope(|s| {
            let slow = s.spawn(|| {
                cached(&cache, 1, 0, || {
                    wait.lock().unwrap().recv().unwrap();
                    10
                })
            });
            // (Another import while the first still loads.)
            while cache.lock().unwrap().is_empty() {
                std::thread::yield_now();
            }
            assert_eq!(cached(&cache, 2, 0, || 20), 20);
            go.send(()).unwrap();
            assert_eq!(slow.join().unwrap(), 10);
        });
        let count = |v| {
            loads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            v
        };
        assert_eq!(cached(&cache, 3, 0, || count(30)), 30);
        assert_eq!(cached(&cache, 3, 0, || count(31)), 30, "one load a version");
        assert_eq!(cached(&cache, 3, 1, || count(32)), 32, "a new version loads again");
        for k in 4..10 {
            cached(&cache, k, 0, || k);
        }
        assert_eq!(cache.lock().unwrap().len(), KEPT);
        assert_eq!(loads.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    /// An older import's fixed part, its file keeping no ground, finds it again from its original imported again: each footprint
    /// triangle by where it is, whatever their order; one the original hasn't, and another tile's part, none.
    #[test]
    fn an_older_imports_parts_find_their_ground_again() {
        let tri = |x: f32| [[x, 0.0], [x + 1.0, 0.0], [x, 1.0]];
        let object = |key: &str, fixed: bool| {
            let mut flat = crate::models::Flat::default();
            flat.mesh.footprint = vec![tri(0.0), tri(2.0), tri(4.0)];
            flat.footprint_ground = vec![[1.0, 1.5, 2.0], [3.0; 3], [4.0, 4.25, 4.5]];
            flat.fixed = fixed;
            super::super::ImportedObject { key: key.into(), x: 5.0, y: 5.0, z: 0.0, flat, decal: None }
        };
        let fixed = fixed_of(&[object("0000", true), object("0000_1", false)]);
        assert_eq!(fixed.keys().collect::<Vec<_>>(), ["0000"], "only the fixed part's");
        let mut old = crate::models::Flat::default();
        old.mesh.footprint = vec![tri(4.0), tri(0.0), tri(9.0)];
        old.fixed = true;
        let old = Arc::new(old);
        let found = crate::objects::with_ground_from(old.clone(), "0000", &fixed);
        assert_eq!(found.footprint_ground[..2], [[4.0, 4.25, 4.5], [1.0, 1.5, 2.0]]);
        assert!(found.footprint_ground[2].iter().all(|z| z.is_nan()), "not in the original");
        let other = crate::objects::with_ground_from(old, "0100", &fixed);
        assert!(other.footprint_ground.iter().flatten().all(|z| z.is_nan()), "another tile's part");
    }

    /// An import's record reads back as written.
    #[test]
    fn an_imports_record_reads_back() {
        let dir = std::env::temp_dir().join(format!("ls-as-imported-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = AsImported {
            width: 3,
            heights: vec![1.0, 2.5, -3.0, 0.0, 0.0, 0.0, 7.0, 8.0, 9.0],
            objects: [("0000".to_string(), [5.0, 5.0, 0.25])].into(),
            fixed: FixedGround::new(),
        };
        a.write(&dir).unwrap();
        let b = AsImported::read(&dir).unwrap();
        assert_eq!((b.width, &b.heights, &b.objects), (a.width, &a.heights, &a.objects));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
