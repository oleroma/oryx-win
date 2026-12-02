//! Where Oryx keeps its files.

use std::path::PathBuf;

/// `%APPDATA%\Oryx`: the user's config, which roams with the profile.
pub fn config_dir() -> PathBuf {
    known_dir("APPDATA").join("Oryx")
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

/// `%APPDATA%\Oryx\tune.json`: live tuning of the engine's hidden numbers (engine `tune`), read
/// while Oryx runs. The engine writes the list of every knob next to it, as `tune-knobs.json`.
pub fn tune_file() -> PathBuf {
    config_dir().join("tune.json")
}

/// `%LOCALAPPDATA%\Oryx\logs`: logs stay on this PC.
pub fn log_dir() -> PathBuf {
    local_dir().join("logs")
}

/// `%LOCALAPPDATA%\Oryx`: caches and usage, which stay on this PC.
fn local_dir() -> PathBuf {
    known_dir("LOCALAPPDATA").join("Oryx")
}

/// `%LOCALAPPDATA%\Oryx\engine-frames.csv`: the goo's latest run of frames (see
/// `oryx_win::frame_gov::Recorder`), as swipely's engine-frames.csv on the phone.
pub fn engine_frames() -> PathBuf {
    local_dir().join("engine-frames.csv")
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

/// The page view's browser data (WebView2): cookies and cache of the pages it shows.
pub fn webview_dir() -> PathBuf {
    local_dir().join("webview")
}

/// The last exchange rates fetched, for currency conversion.
pub fn rates_cache() -> PathBuf {
    local_dir().join("cache").join("rates.json")
}

/// The vectors of apps and Settings pages for search by meaning.
pub fn meaning_cache() -> PathBuf {
    local_dir().join("cache").join("meaning.json")
}

/// Where Oryx keeps the llama.cpp it downloads, one folder per release.
pub fn llama_dir() -> PathBuf {
    local_dir().join("llama")
}

/// The default models folder: `D:\models` on a PC with a D: drive, else `models` in the user's folder.
pub fn default_models_dir() -> PathBuf {
    if std::path::Path::new("D:\\").is_dir() {
        PathBuf::from("D:\\models")
    } else {
        known_dir("USERPROFILE").join("models")
    }
}

pub fn launches_file() -> PathBuf {
    local_dir().join("launches.json")
}

fn known_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}
