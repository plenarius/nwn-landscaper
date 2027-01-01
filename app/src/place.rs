// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where things go: the engine's port, which addresses stay in the window, where a download or a saved file is written, how big
//! the window is.

use std::path::{Path, PathBuf};

use tauri::Url;

/// The app's ports, first choice first: 8766 is its own (a double-click's engine takes 8765), so the app and a browser session
/// keep separate storage. The editor's settings belong to the port, so any other one starts them empty.
pub const PORTS: std::ops::Range<u16> = 8766..8786;

/// The first of [`PORTS`] nothing listens on (8766 when all are taken: the engine then says it can't listen).
pub fn free_port() -> u16 {
    PORTS.into_iter().find(|&p| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok()).unwrap_or(PORTS.start)
}

/// The editor's address in the app: `?app` tells the editor it is inside the app (its Help menu, no "start the engine" link).
pub fn engine_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/?app")
}

/// The app's own page, as each webview serves it: `http://tauri.localhost` on Windows (WebView2 takes no custom schemes),
/// `tauri://localhost` elsewhere.
pub fn home() -> Url {
    let base = if cfg!(windows) { "http://tauri.localhost/index.html" } else { "tauri://localhost/index.html" };
    Url::parse(base).expect("a fixed address")
}

/// Whether the window may go to `url`: the engine's editor, or the app's own page. Anything else opens in the default browser.
pub fn stays_inside(url: &Url, port: u16) -> bool {
    match url.scheme() {
        // The app's own page: tauri://localhost on macOS and Linux, http://tauri.localhost on Windows.
        "tauri" => true,
        "http" => {
            let host = url.host_str().unwrap_or("");
            (host == "127.0.0.1" && url.port() == Some(port)) || host == "tauri.localhost"
        }
        "about" | "blob" | "data" => true,
        _ => false,
    }
}

/// Whether `url` is the engine's World map.
pub fn is_world(url: &Url, port: u16) -> bool {
    url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port() == Some(port) && url.path() == "/world.html"
}

/// Where a download goes: the Downloads folder, under the name the page gave it (the webview's suggestion), else the address's
/// last part, numbered when a file of that name is there already. (An editor older than the app's Save dialog downloads.)
pub fn download_path(dir: &Path, suggested: &Path, url: &Url) -> PathBuf {
    let name = suggested
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
        .or_else(|| url.path_segments().and_then(|mut s| s.next_back()).filter(|s| !s.is_empty()).map(str::to_string))
        .unwrap_or_else(|| "download".to_string());
    let name = file_name(&name);
    let first = dir.join(&name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (2..1000).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// The last part of the name the page gave a file, or `download`: a name is never a path, so the page can't suggest a file
/// outside the folder.
pub fn file_name(name: &str) -> String {
    // (Both separators on every system: a name from Windows still means a name on Linux.)
    let last = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if last.is_empty() || last == "." || last == ".." { "download".to_string() } else { last.to_string() }
}

/// Where the Save dialog starts: the Downloads folder the system names, else `Downloads` in the home folder, else the home
/// folder. (A Linux desktop without `user-dirs.dirs` names none, and the dialog then started in the working folder.)
pub fn save_folder(downloads: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    downloads.filter(|d| d.is_dir()).or_else(|| home.map(|h| Some(h.join("Downloads")).filter(|d| d.is_dir()).unwrap_or(h)))
}

/// The Save dialog's file type for `name`, by its extension: its label and the extension; None for any other.
pub fn file_type(name: &str) -> Option<(&'static str, &'static str)> {
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "lsarea" => Some(("Landscaper area file", "lsarea")),
        "zip" => Some(("Zip file", "zip")),
        _ => None,
    }
}

/// The file the Save dialog's choice writes: `chosen`, with the extension of `name` (the name the page gave it) when the person
/// typed none and no file has that name yet. (Windows and macOS add it themselves; GTK's dialog doesn't.)
pub fn chosen_path(chosen: PathBuf, name: &str) -> PathBuf {
    let Some((_, ext)) = file_type(name) else { return chosen };
    if chosen.extension().is_some() {
        return chosen;
    }
    let mut with = chosen.clone().into_os_string();
    with.push(format!(".{ext}"));
    let with = PathBuf::from(with);
    if with.exists() { chosen } else { with }
}

/// Writes `bytes` to `path` through a file beside it, so a failed write (a full disk) leaves an older file of that name whole.
pub fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().ok_or_else(|| std::io::Error::other("no file name"))?;
    let mut part = std::ffi::OsString::from(".");
    part.push(name);
    part.push(".part");
    let part = path.with_file_name(part);
    let written = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// The window's size: 1440 by 900, or nine tenths of a smaller screen (logical pixels).
pub fn window_size(screen: Option<(f64, f64)>) -> (f64, f64) {
    let Some((w, h)) = screen else { return (1440.0, 900.0) };
    (1440.0_f64.min((w * 0.9).round()).max(960.0), 900.0_f64.min((h * 0.9).round()).max(600.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_engine_and_the_apps_page_stay_in_the_window() {
        let url = |s: &str| Url::parse(s).unwrap();
        assert!(stays_inside(&url("http://127.0.0.1:8766/js/app.js"), 8766));
        assert!(stays_inside(&url(&engine_url(8766)), 8766));
        assert!(stays_inside(&home(), 8766));
        assert_eq!(engine_url(8767), "http://127.0.0.1:8767/?app");
        assert!(stays_inside(&url("tauri://localhost/index.html"), 8766));
        assert!(stays_inside(&url("http://tauri.localhost/index.html"), 8766));
        assert!(!stays_inside(&url("http://127.0.0.1:8765/"), 8766), "another engine's port");
        assert!(!stays_inside(&url("https://github.com/plenarius/nwn-landscaper/releases"), 8766));
        assert!(!stays_inside(&url("http://localhost:8766/"), 8766), "the engine's Host check wants 127.0.0.1");
        assert!(!stays_inside(&url("mailto:someone@example.com"), 8766));
        assert!(is_world(&url("http://127.0.0.1:8766/world.html?app#m.mod"), 8766));
        assert!(!is_world(&url("http://127.0.0.1:8766/?app&area=lake"), 8766));
        assert!(!is_world(&url("https://example.com/world.html"), 8766));
    }

    #[test]
    fn a_download_takes_its_own_name_in_the_downloads_folder_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("ls-downloads-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let url = Url::parse("http://127.0.0.1:8766/api/package-download?name=lake").unwrap();
        let p = download_path(&dir, Path::new("/tmp/elsewhere/lake.zip"), &url);
        assert_eq!(p, dir.join("lake.zip"));
        std::fs::write(&p, "x").unwrap();
        assert_eq!(download_path(&dir, Path::new("lake.zip"), &url), dir.join("lake (2).zip"));
        assert_eq!(download_path(&dir, Path::new(""), &url), dir.join("package-download"));
        assert_eq!(download_path(&dir, Path::new("../../evil"), &url), dir.join("evil"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_saved_file_keeps_its_name_and_type_and_writes_whole() {
        assert_eq!(file_name("lake.lsarea"), "lake.lsarea");
        assert_eq!(file_name("../../evil.lsarea"), "evil.lsarea");
        assert_eq!(file_name("C:\\Users\\me\\lake.zip"), "lake.zip");
        assert_eq!(file_name(".."), "download");
        assert_eq!(file_name(""), "download");
        assert_eq!(file_type("lake.lsarea"), Some(("Landscaper area file", "lsarea")));
        assert_eq!(file_type("lake-package.ZIP"), Some(("Zip file", "zip")));
        assert_eq!(file_type("lake"), None);
        assert_eq!(file_type("notes.txt"), None);

        let dir = std::env::temp_dir().join(format!("ls-saves-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(chosen_path(dir.join("mine"), "lake.lsarea"), dir.join("mine.lsarea"));
        assert_eq!(chosen_path(dir.join("mine.bak"), "lake.lsarea"), dir.join("mine.bak"), "the person's own extension");
        assert_eq!(chosen_path(dir.join("mine"), "lake"), dir.join("mine"), "no type to add");
        std::fs::write(dir.join("mine.lsarea"), "x").unwrap();
        assert_eq!(chosen_path(dir.join("mine"), "lake.lsarea"), dir.join("mine"), "the dialog asked about mine, not mine.lsarea");

        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        assert_eq!(save_folder(Some(dir.clone()), Some(home.clone())), Some(dir.clone()));
        assert_eq!(save_folder(Some(dir.join("gone")), Some(home.clone())), Some(home.clone()), "no Downloads: the home folder");
        std::fs::create_dir_all(home.join("Downloads")).unwrap();
        assert_eq!(save_folder(None, Some(home.clone())), Some(home.join("Downloads")));
        assert_eq!(save_folder(None, None), None);

        let path = dir.join("lake (2).lsarea");
        write_file(&path, b"first").unwrap();
        write_file(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert!(!dir.join(".lake (2).lsarea.part").exists());
        assert!(write_file(&dir.join("no folder").join("lake.lsarea"), b"x").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_window_fits_the_screen() {
        assert_eq!(window_size(None), (1440.0, 900.0));
        assert_eq!(window_size(Some((2560.0, 1440.0))), (1440.0, 900.0));
        assert_eq!(window_size(Some((1280.0, 800.0))), (1152.0, 720.0));
        assert_eq!(window_size(Some((800.0, 600.0))), (960.0, 600.0));
    }
}
