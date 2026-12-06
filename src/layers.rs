// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-FileCopyrightText: Copyright (C) 2026 Finux contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! An area's design layers (nwn-landscaper-web's `layers.js`, from ajh-finux's fork): Draw's curves and the underlay's pictures
//! sorted into named layers, `layers: [{ id, name, order, items: ["curve:3", "picture:main"], hidden?, locked? }]`, and the
//! pictures' places, `underlays: [{ id, order, x, y, w, h, angle, opacity, shown, name? }]`. The editor alone uses them; the
//! engine keeps them with the area (its save, a canvas's header, the export's header) and checks them where it takes them in,
//! never giving the game anything of them. A hidden layer is exported as any: hiding is the builder's organisation, not deletion.
//! An area without layers has no key.

use anyhow::{Result, bail, ensure};
use serde_json::Value;

/// The most layers an area keeps (the editor's `LAYERS_MAX`).
const LAYERS_MAX: usize = 64;
/// The longest name (`LAYER_NAME_MAX`), in characters.
const NAME_MAX: usize = 80;
/// The most items in one layer: an area's curves and pictures, and room.
const ITEMS_MAX: usize = 4096;

/// Whether `s` names a layer item: `curve:<id>` (a whole number over 0 without leading zeros) or `picture:<id>`.
fn item(s: &str) -> bool {
    s.strip_prefix("curve:").is_some_and(|n| (1..=9).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0'))
        || s.strip_prefix("picture:").is_some_and(crate::serve::picture_ok)
}

/// Checks `v`, an area's `layers`: a list of at most 64 `{ id, name, order, items, hidden?, locked? }`, each id 1 to 40 letters,
/// digits, `-` or `_` and used once, each name 1 to 80 characters on one line, `order` a whole number, and an item in one layer
/// at most.
pub fn check(v: &Value) -> Result<()> {
    let Some(list) = v.as_array() else { bail!("layers: a list") };
    ensure!(list.len() <= LAYERS_MAX, "layers: at most {LAYERS_MAX}");
    let (mut ids, mut taken) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    for l in list {
        let id = l["id"].as_str().unwrap_or("");
        ensure!(
            (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "layers: an id is 1 to 40 letters, digits, - or _, not {}",
            l["id"]
        );
        ensure!(ids.insert(id), "layers: id {id} is given twice");
        let name = l["name"].as_str().unwrap_or("");
        ensure!(
            !name.trim().is_empty() && name.chars().count() <= NAME_MAX && !name.contains(['\n', '\r']),
            "layers: layer {id}'s name is 1 to {NAME_MAX} characters on one line"
        );
        ensure!(l["order"].is_i64(), "layers: layer {id}'s order is a whole number");
        for k in ["hidden", "locked"] {
            ensure!(l.get(k).is_none_or(Value::is_boolean), "layers: layer {id}'s {k} is true or false");
        }
        let Some(items) = l["items"].as_array() else { bail!("layers: layer {id} has no items list") };
        ensure!(items.len() <= ITEMS_MAX, "layers: layer {id} holds at most {ITEMS_MAX} items");
        for m in items {
            let Some(m) = m.as_str().filter(|m| item(m)) else { bail!("layers: layer {id}'s items are curve: or picture: names") };
            ensure!(taken.insert(m), "layers: {m} is in two layers, or twice in one");
        }
    }
    Ok(())
}

/// Checks `v`, an area's `underlays`: at most 16 pictures, each `{ id, order, x, y, w, h, angle, opacity, shown }` with an id
/// used once and a size over 0.
pub fn check_pictures(v: &Value) -> Result<()> {
    let Some(list) = v.as_array() else { bail!("underlays: a list") };
    ensure!(list.len() <= crate::serve::PICTURES_MAX, "underlays: at most {} pictures", crate::serve::PICTURES_MAX);
    let mut ids = std::collections::HashSet::new();
    for u in list {
        let id = u["id"].as_str().filter(|id| crate::serve::picture_ok(id));
        let Some(id) = id else { bail!("underlays: a picture's id is 1 to 16 small letters or digits") };
        ensure!(ids.insert(id), "underlays: picture {id} is given twice");
        ensure!(u["order"].is_i64(), "underlays: picture {id}'s order is a whole number");
        for k in ["x", "y", "w", "h", "angle", "opacity"] {
            ensure!(u[k].as_f64().is_some_and(f64::is_finite), "underlays: picture {id}'s {k} is a number");
        }
        ensure!(u["w"].as_f64() > Some(0.0) && u["h"].as_f64() > Some(0.0), "underlays: picture {id}'s size is over 0");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn layers_are_checked_as_the_editor_makes_them() {
        let good = json!([
            { "id": "l1a2", "name": "Roads", "order": 0, "items": ["curve:3", "picture:main"] },
            { "id": "survey", "name": "Survey", "order": 1, "items": [], "hidden": true, "locked": true },
        ]);
        check(&good).unwrap();
        check(&json!([])).unwrap();
        for (bad, why) in [
            (json!({}), "a list"),
            (json!([{ "id": "a b", "name": "A", "order": 0, "items": [] }]), "an id"),
            (json!([{ "id": "a", "name": "A", "order": 0, "items": [] }, { "id": "a", "name": "B", "order": 1, "items": [] }]), "twice"),
            (json!([{ "id": "a", "name": " ", "order": 0, "items": [] }]), "name"),
            (json!([{ "id": "a", "name": "A", "order": 0.5, "items": [] }]), "order"),
            (json!([{ "id": "a", "name": "A", "order": 0, "items": [], "hidden": 1 }]), "hidden"),
            (json!([{ "id": "a", "name": "A", "order": 0, "items": ["curve:0"] }]), "curve: or picture:"),
            (json!([{ "id": "a", "name": "A", "order": 0, "items": ["object:1"] }]), "curve: or picture:"),
            (json!([{ "id": "a", "name": "A", "order": 0, "items": ["picture:../x"] }]), "curve: or picture:"),
            (
                json!([{ "id": "a", "name": "A", "order": 0, "items": ["curve:1"] }, { "id": "b", "name": "B", "order": 1, "items": ["curve:1"] }]),
                "two layers",
            ),
        ] {
            let e = check(&bad).unwrap_err().to_string();
            assert!(e.contains(why), "{bad}: {e}");
        }
    }

    #[test]
    fn pictures_are_checked_as_the_editor_keeps_them() {
        let p = |id: &str| json!({ "id": id, "order": 0, "x": 1, "y": 2, "w": 3, "h": 4, "angle": 0, "opacity": 0.5, "shown": true });
        check_pictures(&json!([p("main"), p("p1")])).unwrap();
        assert!(check_pictures(&json!([p("main"), p("main")])).unwrap_err().to_string().contains("twice"));
        assert!(check_pictures(&json!([p("A")])).is_err());
        let mut flat = p("p2");
        flat["w"] = json!(0);
        assert!(check_pictures(&json!([flat])).unwrap_err().to_string().contains("over 0"));
        assert!(check_pictures(&Value::Array((0..17).map(|k| p(&format!("p{k}"))).collect())).is_err());
    }
}
