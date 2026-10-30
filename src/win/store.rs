//! The user's settings and usage, shared by the windows of the app.

use super::paths;
use gpui::{App, Global};
use oryx_win::apps::Launches;
use oryx_win::config::Config;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct Store {
    pub config: Config,
    pub config_path: PathBuf,
    pub launches: Launches,
    /// The file's time when it was last read or written, to notice edits made by hand.
    seen: Option<SystemTime>,
}

impl Global for Store {}

impl Store {
    pub fn new(config: Config, config_path: PathBuf) -> Store {
        let seen = modified(&config_path);
        Store { config, config_path, launches: Launches::load(&paths::launches_file()), seen }
    }

    /// Reloads the config when the file changed since Oryx last read or wrote it. Returns an
    /// error to show when the edited file doesn't parse; the last good config stays.
    pub fn reload_if_changed(cx: &mut App) -> Result<bool, String> {
        let store = cx.global_mut::<Store>();
        let now = modified(&store.config_path);
        if now == store.seen {
            return Ok(false);
        }
        store.seen = now;
        let text = std::fs::read_to_string(&store.config_path).map_err(|e| e.to_string())?;
        let config = Config::parse(&text)?;
        let changed = config != store.config;
        store.config = config;
        if changed {
            log::info!("config: reloaded {}", store.config_path.display());
        }
        Ok(changed)
    }

    pub fn get(cx: &App) -> &Store {
        cx.global::<Store>()
    }

    /// Changes the config and saves it at once. The file is small and changes are rare (a pin,
    /// a deck edit), so it's written right here, which also keeps hand edits from racing it.
    pub fn update_config<R>(cx: &mut App, f: impl FnOnce(&mut Config) -> R) -> R {
        let store = cx.global_mut::<Store>();
        let result = f(&mut store.config);
        if let Err(err) = store.config.save(&store.config_path) {
            log::warn!("config: couldn't save {}: {err}", store.config_path.display());
        }
        store.seen = modified(&store.config_path);
        result
    }

    pub fn record_launch(cx: &mut App, id: &str) {
        let store = cx.global_mut::<Store>();
        store.launches.record(id);
        let launches = store.launches.clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = launches.save(&paths::launches_file()) {
                    log::warn!("launches: couldn't save them: {err}");
                }
            })
            .detach();
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}
