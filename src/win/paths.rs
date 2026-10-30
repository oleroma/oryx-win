//! Where Oryx keeps its files.

use std::path::PathBuf;

/// `%APPDATA%\Oryx`: the user's config, which roams with the profile.
pub fn config_dir() -> PathBuf {
    known_dir("APPDATA").join("Oryx")
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

/// `%LOCALAPPDATA%\Oryx\logs`: logs stay on this PC.
pub fn log_dir() -> PathBuf {
    known_dir("LOCALAPPDATA").join("Oryx").join("logs")
}

fn known_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}
