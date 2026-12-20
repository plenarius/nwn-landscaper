// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! `landscaper check --json` writes only its report on standard output, so a script can parse it as it comes; the check's log
//! goes to standard error.

use std::path::Path;
use std::process::Command;

#[test]
fn check_json_stdout_is_only_the_report() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("check-json-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("xdg")).unwrap();
    let (tiles, n) = (4, 4 * 16 + 1);
    std::fs::write(root.join("flat.f32"), (0..n * n).flat_map(|_| 5f32.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
    std::fs::write(root.join("flat.materials"), vec![0u8; n * n]).unwrap();
    let area = serde_json::json!({
        "name": "flat", "tiles": tiles, "tilesY": tiles, "spacing": 0.625, "width": n, "height": n, "data": "flat.f32",
        "materials": "flat.materials", "palette": ["grassMedium"],
    });
    let file = root.join("flat.json");
    std::fs::write(&file, area.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_landscaper"))
        .args(["check", "--json", file.to_str().unwrap()])
        .env("XDG_DATA_HOME", root.join("xdg"))
        .env("HOME", &root)
        .env_remove("NWN_ROOT")
        .env_remove("LANDSCAPER_MODULE_REPO")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}{}", String::from_utf8_lossy(&out.stderr));
    let report: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("stdout isn't only the report ({e}):\n{stdout}"));
    assert_eq!(report["name"], "flat");
    let _ = std::fs::remove_dir_all(&root);
}
