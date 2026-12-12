// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Skies say `ignorefog 1`, as every stock sky does. The game's client draws skies with fog off whatever the model says (its sky
//! pass turns fog off), so the line changes nothing seen there; it keeps the models as the game's own, and as a module that
//! fixed its copies has them. Shared with the pack scripts (`scripts/preset-skies.rs`, `scripts/real-skies.rs`), so it needs
//! nothing but std.

/// An ASCII model with `ignorefog 1` on the line after its `classification` (after `newmodel` without one), as the stock skies
/// have it; an `ignorefog 0` becomes 1. Everything else, line endings included, is kept, and a model that already ignores fog
/// comes back as it is.
pub fn ignore_fog(model: &str) -> String {
    let word = |l: &str, w: &str| l.split_whitespace().next().is_some_and(|f| f.eq_ignore_ascii_case(w));
    let mut lines: Vec<&str> = model.split_inclusive('\n').collect();
    let eol = if model.contains("\r\n") { "\r\n" } else { "\n" };
    if let Some(i) = lines.iter().position(|l| word(l, "ignorefog")) {
        if lines[i].split_whitespace().nth(1).is_some_and(|v| v != "0") {
            return model.to_string();
        }
        let indent = &lines[i][..lines[i].len() - lines[i].trim_start().len()];
        let line = format!("{indent}ignorefog 1{eol}");
        return lines[..i].concat() + &line + &lines[i + 1..].concat();
    }
    let Some(at) = lines.iter().position(|l| word(l, "classification")).or_else(|| lines.iter().position(|l| word(l, "newmodel"))) else {
        return model.to_string();
    };
    let indent = &lines[at][..lines[at].len() - lines[at].trim_start().len()];
    if !lines[at].ends_with('\n') {
        // The last line: no line ending after it, so none after ours.
        return format!("{model}{eol}{indent}ignorefog 1");
    }
    let line = format!("{indent}ignorefog 1{eol}");
    lines.insert(at + 1, &line);
    lines.concat()
}

/// [`ignore_fog`] for a model's bytes, ASCII or compiled: a compiled model's header has the flag at 0x73 past its 12-byte file
/// header, 0 for ignoring fog. `None` when the model already ignores fog (or isn't one).
pub fn ignore_fog_bytes(data: &[u8]) -> Option<Vec<u8>> {
    const FLAG: usize = 12 + 0x73;
    if data.len() >= 12 && data[0] == 0 {
        let mut out = data.to_vec();
        let b = out.get_mut(FLAG)?;
        if *b == 0 {
            return None;
        }
        *b = 0;
        return Some(out);
    }
    let text = std::str::from_utf8(data).ok()?;
    let out = ignore_fog(text);
    (out != text).then(|| out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_goes_after_classification_as_in_the_stock_skies() {
        let m = "newmodel psk_a\nsetsupermodel psk_a NULL\nclassification EFFECT\nsetanimationscale 1.0\n";
        assert_eq!(ignore_fog(m), "newmodel psk_a\nsetsupermodel psk_a NULL\nclassification EFFECT\nignorefog 1\nsetanimationscale 1.0\n");
        assert_eq!(ignore_fog(&ignore_fog(m)), ignore_fog(m), "once only");
        let indented = "newmodel a\n        classification Effect\r\n";
        assert_eq!(ignore_fog(indented), "newmodel a\n        classification Effect\r\n        ignorefog 1\r\n");
        assert_eq!(ignore_fog("newmodel a\nignorefog 0\nclassification effect\n"), "newmodel a\nignorefog 1\nclassification effect\n");
        assert_eq!(ignore_fog("newmodel a\nbeginmodelgeom a\n"), "newmodel a\nignorefog 1\nbeginmodelgeom a\n");
        assert_eq!(ignore_fog("newmodel a\nclassification effect"), "newmodel a\nclassification effect\nignorefog 1");
    }

    #[test]
    fn a_compiled_model_has_its_flag_cleared() {
        let mut m = vec![0u8; 200];
        m[12 + 0x73] = 1;
        let out = ignore_fog_bytes(&m).expect("changed");
        assert_eq!(out[12 + 0x73], 0);
        assert!(ignore_fog_bytes(&out).is_none());
        assert!(ignore_fog_bytes(b"newmodel a\nclassification effect\nignorefog 1\n").is_none());
    }
}
