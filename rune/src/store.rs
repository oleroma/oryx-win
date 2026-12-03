//! Oryx's settings and its count of launches, as the GPUI Oryx keeps them: the same files, so the
//! two share them while they run side by side. A change made in one shows in the other the next
//! time it opens (the file's time says so).

use oryx_win::apps::Launches;
use oryx_win::config::Config;
use oryx_win::sys::paths;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct Store {
    pub config: Config,
    pub path: PathBuf,
    pub launches: Launches,
    seen: Option<SystemTime>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Store {
    pub fn load() -> Store {
        let path = paths::config_file();
        let config = Config::load(&path).config;
        Store { seen: modified(&path), launches: Launches::load(&paths::launches_file()), config, path }
    }

    /// Reads the file again when another window or the GPUI Oryx changed it. True when it did.
    pub fn reload_if_changed(&mut self) -> bool {
        let now = modified(&self.path);
        if now == self.seen {
            return false;
        }
        self.seen = now;
        let Ok(text) = std::fs::read_to_string(&self.path) else { return false };
        match Config::parse(&text) {
            Ok(config) if config != self.config => {
                self.config = config;
                true
            }
            Ok(_) => false,
            Err(err) => {
                log::warn!("config: {} doesn't read: {err}", self.path.display());
                false
            }
        }
    }

    /// Changes the settings and saves them at once.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut Config) -> R) -> R {
        let result = f(&mut self.config);
        if let Err(err) = self.config.save(&self.path) {
            log::warn!("config: couldn't save {}: {err}", self.path.display());
        }
        self.seen = modified(&self.path);
        result
    }

    pub fn record_launch(&mut self, id: &str) {
        self.launches.record(id);
        let launches = self.launches.clone();
        std::thread::spawn(move || {
            if let Err(err) = launches.save(&paths::launches_file()) {
                log::warn!("launches: couldn't save them: {err}");
            }
        });
    }
}
