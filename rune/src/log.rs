//! The test build's log: one line a finding, kept in `%LOCALAPPDATA%\Oryx (Rune)\oryx-rune.log`
//! (`build/` beside the crate elsewhere), so the timings can be read after Olex has tried it.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn path() -> PathBuf {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Oryx (Rune)"))
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../build/oryx-rune"));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("oryx-rune.log")
}

pub fn line(text: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path()) {
        let _ = writeln!(f, "{secs} {text}");
    }
}

/// Where Oryx (Rune) keeps its logs.
pub fn dir() -> PathBuf {
    path().parent().map(PathBuf::from).unwrap_or_default()
}
