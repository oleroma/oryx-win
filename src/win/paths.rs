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
    local_dir().join("logs")
}

/// `%LOCALAPPDATA%\Oryx`: caches and usage, which stay on this PC.
fn local_dir() -> PathBuf {
    known_dir("LOCALAPPDATA").join("Oryx")
}

pub fn apps_cache() -> PathBuf {
    local_dir().join("cache").join("apps.json")
}

pub fn icons_cache() -> PathBuf {
    local_dir().join("cache").join("icons.bin")
}

/// Website icons for Link items, one PNG per host.
pub fn site_icons_dir() -> PathBuf {
    local_dir().join("cache").join("sites")
}

/// The last exchange rates fetched, for currency conversion.
pub fn rates_cache() -> PathBuf {
    local_dir().join("cache").join("rates.json")
}

pub fn launches_file() -> PathBuf {
    local_dir().join("launches.json")
}

fn known_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}
