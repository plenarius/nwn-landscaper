// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The doorways in an import's tiles: where its tileset puts a door on each (`[TILE<n>DOOR<d>]`), as placed in the area. The
//! editor shows them while a door is placed, and hangs it in one.

use std::cell::OnceCell;
use std::path::Path;

use anyhow::Result;
use mg_rules::GameData;

use super::swap::{choice_at, read_are, size_of, tileset_of};

/// A tile's side, metres.
const SIDE: f32 = 10.0;

/// A doorway: its place in the area (metres), the bearing its door hangs at (radians) and the `doortypes.2da` row its tileset
/// names for it (0: any generic door).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Doorway {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub bearing: f32,
    #[serde(rename = "type")]
    pub kind: i32,
}

/// Every doorway of the import in `dir`, its swapped tiles' as they are now.
pub fn doorways(game: &GameData, dir: &Path) -> Result<Vec<Doorway>> {
    let are = read_are(dir)?.root;
    Ok(of(&tileset_of(game, &are)?, &are))
}

/// How near a doorway's place a door stands to hang in it, metres (the editor puts it there to the centimetre).
const IN_IT: f32 = 0.05;

/// An import's doorways as the export needs them: read once a door is placed or moved.
pub struct Sills {
    import: Option<String>,
    doorways: OnceCell<Vec<Doorway>>,
}

impl Sills {
    /// Those of import `name` (None: an area that wasn't imported, which has none).
    pub fn new(name: Option<&str>) -> Self {
        Self { import: name.map(str::to_string), doorways: OnceCell::new() }
    }

    /// Door `s` (an instance of `list`) `raise` above the height of the doorway it stands in: the ground sampled there can be 20 cm
    /// off it.
    pub fn hang(&self, list: &str, s: &mut mg_gff::Struct, raise: f32) {
        if list != "Door List" {
            return;
        }
        let (Some(x), Some(y)) = (s.float("X"), s.float("Y")) else { return };
        if let Some(z) = self.height(x, y) {
            s.set("Z", mg_gff::Value::Float(z + raise));
        }
    }

    /// The height of the doorway a door at (x, y) hangs in; None when it stands in none.
    pub fn height(&self, x: f32, y: f32) -> Option<f32> {
        let all = self.doorways.get_or_init(|| {
            let read = |name: &String| {
                let dir = crate::paint::import_dir(name);
                let game = super::game_for(&dir)?;
                doorways(&game, &dir)
            };
            self.import.as_ref().map(read).and_then(Result::ok).unwrap_or_default()
        });
        all.iter().find(|d| (d.x - x).abs() <= IN_IT && (d.y - y).abs() <= IN_IT).map(|d| d.z)
    }
}

fn of(ts: &mg_set::Tileset, are: &mg_gff::Struct) -> Vec<Doorway> {
    let (w, h) = size_of(are);
    (0..w * h)
        .filter_map(|i| choice_at(are, i).map(|c| (i, c)))
        .flat_map(|(i, c)| {
            let middle = |k: usize| (k as f32 + 0.5) * SIDE;
            let (cx, cy, lift) = (middle(i % w), middle(i / w), c.height as f32 * ts.general.transition);
            let turn = f32::from(c.orientation) * std::f32::consts::FRAC_PI_2;
            ts.tiles.get(c.id as usize).map_or(&[][..], |t| &t.doors).iter().map(move |d| {
                let [x, y, z] = d.position;
                let (sin, cos) = turn.sin_cos();
                let bearing = (d.orientation.to_radians() + turn).rem_euclid(std::f32::consts::TAU);
                Doorway { x: cx + x * cos - y * sin, y: cy + x * sin + y * cos, z: lift + z, bearing, kind: d.door_type }
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doorway_turns_and_rises_with_its_tile() {
        // A door in the tile's south side, facing along it.
        let door = mg_set::TileDoor { door_type: 7, position: [2.0, -5.0, 0.5], orientation: 0.0 };
        let ts = mg_set::Tileset {
            tiles: vec![mg_set::Tile::default(), mg_set::Tile { doors: vec![door], ..Default::default() }],
            groups: Vec::new(),
            general: mg_set::General { transition: 5.0, ..Default::default() },
            grass: Default::default(),
            terrains: Vec::new(),
            crossers: Vec::new(),
            primary_rules: Vec::new(),
            secondary_rules: Vec::new(),
            ini: Default::default(),
            warnings: Vec::new(),
            missing_sections: Vec::new(),
        };
        let mut are = mg_gff::Gff::new(*b"ARE ");
        are.root.set("Width", mg_gff::Value::Int(2));
        are.root.set("Height", mg_gff::Value::Int(2));
        // (no door, then one as it is, one turned a quarter and a step up, and a tile the tileset hasn't)
        let tiles = [(0, 0, 0), (1, 0, 0), (1, 1, 1), (9, 0, 0)].map(|(id, turn, height)| {
            let mut t = mg_gff::Struct::new(1);
            t.set("Tile_ID", mg_gff::Value::Int(id));
            t.set("Tile_Orientation", mg_gff::Value::Int(turn));
            t.set("Tile_Height", mg_gff::Value::Int(height));
            t
        });
        are.root.set("Tile_List", mg_gff::Value::List(tiles.to_vec()));
        let doors = of(&ts, &are.root);
        assert_eq!(doors.len(), 2);
        assert_eq!(doors[0], Doorway { x: 17.0, y: 0.0, z: 0.5, bearing: 0.0, kind: 7 });
        let d = &doors[1];
        assert!((d.x - 10.0).abs() < 1e-4 && (d.y - 17.0).abs() < 1e-4 && d.z == 5.5, "{d:?}");
        assert!((d.bearing - std::f32::consts::FRAC_PI_2).abs() < 1e-5);

        // A door in it stands at its height; one beside it, or a placeable, keeps its own.
        let sills = Sills { import: None, doorways: OnceCell::from(doors) };
        let height = |list: &str, x: f32, y: f32, raise: f32| {
            let mut s = mg_gff::Struct::new(8);
            for (l, v) in [("X", x), ("Y", y), ("Z", 1.0)] {
                s.set(l, mg_gff::Value::Float(v));
            }
            sills.hang(list, &mut s, raise);
            s.float("Z")
        };
        assert_eq!(height("Door List", 10.0, 17.004, 0.0), Some(5.5));
        assert_eq!(height("Door List", 10.5, 17.0, 0.0), Some(1.0));
        assert_eq!(height("Placeable List", 10.0, 17.0, 0.0), Some(1.0));
        // Raised over its sill, or under it.
        assert_eq!((height("Door List", 10.0, 17.0, 3.25), height("Door List", 10.0, 17.0, -1.5)), (Some(8.75), Some(4.0)));
    }
}
