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

    /// Changes the settings and saves them at once, on top of what another window saved since
    /// this one last read them: a change from a stale copy would write those back over (the
    /// launcher saving a pin undid the Settings window's engine settings).
    pub fn update<R>(&mut self, f: impl FnOnce(&mut Config) -> R) -> R {
        self.reload_if_changed();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &Path) -> Store {
        let config = Config::load(path).config;
        Store { seen: modified(path), launches: Launches::default(), config, path: path.to_path_buf() }
    }

    /// Olex 2026-12-15: "margins and all other settings ... dont seem to work". The launcher kept
    /// the settings it read when it opened, and saving a pin wrote them back over what the
    /// Settings window had saved since: the engine settings were never kept.
    #[test]
    fn a_change_from_one_window_keeps_what_another_saved() {
        let dir = std::env::temp_dir().join(format!("oryx-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, "{}\n").unwrap();
        let (mut launcher, mut settings) = (at(&path), at(&path));
        std::thread::sleep(std::time::Duration::from_millis(20));
        settings.update(|c| c.set_engine("shallow_margin", 12.0));
        std::thread::sleep(std::time::Duration::from_millis(20));
        launcher.update(|c| c.set_pinned_chips(&[]));
        let saved = Config::load(&path).config;
        let margin = saved.engine_vals()[engine::host::settings::S::SHALLOW_MARGIN as usize];
        assert_eq!(margin, 12.0, "the Settings window's change was written over");
        _ = std::fs::remove_dir_all(&dir);
    }
}
