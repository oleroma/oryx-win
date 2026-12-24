//! Oryx's settings and its count of launches, as the GPUI Oryx keeps them: the same files, so the
//! two share them while they run side by side. A change made in one shows in the other the next
//! time it opens (the file's time says so).

use oryx_win::apps::Launches;
use oryx_win::config::Config;
use oryx_win::sys::paths;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// How long apart it says that settings aren't being saved.
const TELL_AGAIN: Duration = Duration::from_secs(30);

/// The settings as they last read, for a window opened while the file doesn't.
static LAST_GOOD: Mutex<Option<Config>> = Mutex::new(None);
/// When it last said that the file doesn't read.
static TOLD: Mutex<Option<Instant>> = Mutex::new(None);

pub struct Store {
    pub config: Config,
    pub path: PathBuf,
    pub launches: Launches,
    seen: Option<SystemTime>,
    /// The file is there but doesn't read: changes are kept here only, never written over it, so
    /// a slip while editing it by hand loses nothing.
    unreadable: bool,
}

/// Reads the settings file, remembering what it says for `LAST_GOOD`.
fn read(path: &Path) -> Result<Config, String> {
    let config = Config::read(path)?;
    *LAST_GOOD.lock().unwrap() = Some(config.clone());
    *TOLD.lock().unwrap() = None;
    Ok(config)
}

/// Says that the settings file doesn't read, now and then.
fn tell_unreadable(path: &Path, err: &str) {
    if TOLD.lock().unwrap().is_some_and(|at| at.elapsed() < TELL_AGAIN) {
        return;
    }
    *TOLD.lock().unwrap() = Some(Instant::now());
    log::warn!("config: {} doesn't read, so nothing is saved to it: {err}", path.display());
    let text = format!("config.json doesn't read, so changes aren't saved until it's fixed: {err}");
    oryx_win::sys::shell::notify_titled("Oryx settings", &text, true);
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Store {
    pub fn load() -> Store {
        Store::at(paths::config_file(), Launches::load(&paths::launches_file()))
    }

    fn at(path: PathBuf, launches: Launches) -> Store {
        let seen = modified(&path);
        match read(&path) {
            Ok(config) => Store { config, path, launches, seen, unreadable: false },
            Err(err) => {
                tell_unreadable(&path, &err);
                let config = LAST_GOOD.lock().unwrap().clone().unwrap_or_default();
                Store { config, path, launches, seen: None, unreadable: true }
            }
        }
    }

    /// Whether the settings are the file's own, not stand-ins for one that doesn't read.
    pub fn readable(&self) -> bool {
        !self.unreadable
    }

    /// Reads the file again when another window or the GPUI Oryx changed it. True when it did.
    pub fn reload_if_changed(&mut self) -> bool {
        let now = modified(&self.path);
        if now == self.seen && !self.unreadable {
            return false;
        }
        if now.is_none() {
            // Gone altogether: the next change writes it again.
            (self.seen, self.unreadable) = (None, false);
            return false;
        }
        match read(&self.path) {
            Ok(config) => {
                (self.seen, self.unreadable) = (now, false);
                let changed = config != self.config;
                self.config = config;
                changed
            }
            Err(err) => {
                if !std::mem::replace(&mut self.unreadable, true) {
                    tell_unreadable(&self.path, &err);
                }
                false
            }
        }
    }

    /// Changes the settings and saves them at once, on top of what another window saved since
    /// this one last read them: a change from a stale copy would write those back over (the
    /// launcher saving a pin undid the Settings window's engine settings). A file that doesn't
    /// read stays as it is, for its owner to fix.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut Config) -> R) -> R {
        self.reload_if_changed();
        let result = f(&mut self.config);
        if self.unreadable {
            tell_unreadable(&self.path, "fix it or delete it");
            return result;
        }
        if let Err(err) = self.config.save(&self.path) {
            log::warn!("config: couldn't save {}: {err}", self.path.display());
        }
        self.seen = modified(&self.path);
        *LAST_GOOD.lock().unwrap() = Some(self.config.clone());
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
        Store::at(path.to_path_buf(), Launches::default())
    }

    /// A comma forgotten while editing config.json by hand turned every setting into its default,
    /// and the next change saved those defaults over the file.
    #[test]
    fn a_file_that_does_not_read_is_never_written_over() {
        let dir = std::env::temp_dir().join(format!("oryx-broken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"panelWidth": 700}"#).unwrap();
        let mut store = at(&path);
        let broken = r#"{"panelWidth": 700 "theme": "dark"}"#;
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&path, broken).unwrap();
        assert!(!store.reload_if_changed());
        assert_eq!(store.config.panel_width(), 700.0, "it keeps the settings it had");
        store.update(|c| c.set_number("panelWidth", 800));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        assert!(!at(&path).readable());
        std::fs::write(&path, r#"{"panelWidth": 900}"#).unwrap();
        store.update(|c| c.set_side_shift(5.0));
        assert_eq!(Config::read(&path).unwrap().panel_width(), 900.0, "fixed, it saves again");
        _ = std::fs::remove_dir_all(&dir);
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
