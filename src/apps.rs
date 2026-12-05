//! The app list: what the Start menu scan found, cleaned up, and the counts of launches.

use crate::search::{Kind, Searchable};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::{fs, io};

/// A launchable app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppEntry {
    /// Stable across scans; pins and launch counts refer to it.
    pub id: String,
    pub name: String,
    /// What the shell opens to launch it: `shell:AppsFolder\…` or a shortcut's path.
    pub open: String,
    /// The program it starts, when known, to pass it arguments and find its windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
}

/// One thing the scan found, before cleanup.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub name: String,
    pub id: String,
    pub open: String,
    /// Listed in `shell:AppsFolder`, which is preferred over a bare Start menu shortcut.
    pub apps_folder: bool,
    /// The program a shortcut points at, when known.
    pub target: Option<String>,
    /// False when the target is a local file that no longer exists.
    pub target_exists: bool,
}

/// Drops uninstallers, help and readme entries, broken shortcuts and Oryx itself, and keeps one
/// entry per name, preferring `shell:AppsFolder`. Sorted by name.
pub fn clean(found: Vec<Found>) -> Vec<AppEntry> {
    let mut found: Vec<Found> = found.into_iter().filter(|f| !skipped(f)).collect();
    // Stable sort: within a name, AppsFolder entries come first and win the dedup.
    found.sort_by_key(|f| (crate::search::fold(f.name.trim()), !f.apps_folder));
    let mut seen = HashSet::new();
    found
        .into_iter()
        .filter(|f| seen.insert(crate::search::fold(f.name.trim())))
        .map(|f| {
            let exe = f.target.filter(|t| t.to_ascii_lowercase().ends_with(".exe"));
            AppEntry { id: f.id, name: f.name.trim().to_string(), open: f.open, exe }
        })
        .collect()
}

fn skipped(found: &Found) -> bool {
    let name = crate::search::fold(&found.name);
    let target = found.target.as_deref().map(|t| t.to_lowercase()).unwrap_or_default();
    let file = target.rsplit(['\\', '/']).next().unwrap_or("");
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    name.trim().is_empty()
        || !found.target_exists
        || name.contains("uninstall")
        || file.starts_with("unins")
        || file.starts_with("uninst")
        || name.contains("readme")
        || name.contains("read me")
        || words.iter().any(|w| matches!(*w, "help" | "documentation" | "manual"))
        || file.ends_with(".chm")
        || file.ends_with(".txt")
        || name == "oryx"
        || file == "oryx-win.exe"
}

/// Whether the launcher knows the app list yet, from the cache or the first scan. Return waits
/// for it, so an app's name is never taken for a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListState {
    Loading,
    /// Return was pressed while loading: it goes once the list is in.
    LoadingThenSubmit,
    Loaded,
}

impl ListState {
    pub fn loaded(self) -> bool {
        self == ListState::Loaded
    }

    /// Return before the list is in waits for it: true when it can go now.
    pub fn ready_to_submit(&mut self) -> bool {
        if !self.loaded() {
            *self = ListState::LoadingThenSubmit;
        }
        self.loaded()
    }

    /// The list is in: true when Return was waiting for it.
    pub fn arrive(&mut self) -> bool {
        std::mem::replace(self, ListState::Loaded) == ListState::LoadingThenSubmit
    }

    /// The launcher hid: a Return that waited is dropped.
    pub fn forget_submit(&mut self) {
        if *self == ListState::LoadingThenSubmit {
            *self = ListState::Loading;
        }
    }
}

/// The app list and Settings pages with their search keys, ready for ranking. Search indexes
/// run over apps first, then pages.
#[derive(Default)]
pub struct Catalog {
    pub apps: Vec<AppEntry>,
    pub settings: Vec<AppEntry>,
    pub searchable: Vec<Searchable>,
}

impl Catalog {
    pub fn new(apps: Vec<AppEntry>) -> Catalog {
        Catalog::with_settings(apps, Vec::new())
    }

    pub fn with_settings(apps: Vec<AppEntry>, settings: Vec<AppEntry>) -> Catalog {
        let searchable = apps
            .iter()
            .map(|a| Searchable::new(Kind::App, &a.name))
            .chain(settings.iter().map(|s| Searchable::new(Kind::Setting, &s.name)))
            .collect();
        Catalog { apps, settings, searchable }
    }

    /// An app or Settings page by its search index.
    pub fn entry(&self, index: usize) -> Option<&AppEntry> {
        self.apps.get(index).or_else(|| self.settings.get(index.checked_sub(self.apps.len())?))
    }

    pub fn is_setting(&self, index: usize) -> bool {
        index >= self.apps.len()
    }

    /// The search index of an app or page by id, for pins.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.apps.iter().chain(&self.settings).position(|e| e.id == id)
    }

    pub fn by_id(&self, id: &str) -> Option<&AppEntry> {
        self.apps.iter().find(|a| a.id == id)
    }

    /// An app by its name, compared as search does.
    pub fn by_name(&self, name: &str) -> Option<&AppEntry> {
        let name = crate::search::fold(name.trim());
        self.apps.iter().find(|a| crate::search::fold(&a.name) == name)
    }

    /// The cached list from the last scan, so search works before the first scan finishes.
    pub fn load(path: &Path) -> Option<Vec<AppEntry>> {
        let text = fs::read_to_string(path).ok()?;
        let cache: CacheFile = serde_json::from_str(&text).ok()?;
        (cache.version == CACHE_VERSION).then_some(cache.apps)
    }

    pub fn save(apps: &[AppEntry], path: &Path) -> io::Result<()> {
        let text = serde_json::to_string(&CacheFile { version: CACHE_VERSION, apps: apps.to_vec() })?;
        write_atomically(path, &text)
    }
}

const CACHE_VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    apps: Vec<AppEntry>,
}

/// How often each app was launched from Oryx, for ranking ties. Kept outside the config, since
/// it's usage rather than settings.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Launches(HashMap<String, u32>);

impl Launches {
    pub fn load(path: &Path) -> Launches {
        fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomically(path, &serde_json::to_string(&self.0)?)
    }

    pub fn get(&self, id: &str) -> u32 {
        self.0.get(id).copied().unwrap_or(0)
    }

    pub fn record(&mut self, id: &str) {
        *self.0.entry(id.to_string()).or_default() += 1;
    }
}

pub(crate) fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_waits_for_the_app_list() {
        let mut list = ListState::Loading;
        assert!(!list.ready_to_submit());
        list.forget_submit();
        assert!(!list.arrive());
        let mut list = ListState::Loading;
        assert!(!list.ready_to_submit());
        assert!(list.arrive());
        assert!(list.ready_to_submit() && list.loaded());
    }

    fn found(name: &str, apps_folder: bool, target: Option<&str>) -> Found {
        Found {
            name: name.into(),
            id: format!("{name}-{apps_folder}"),
            open: String::new(),
            apps_folder,
            target: target.map(String::from),
            target_exists: true,
        }
    }

    #[test]
    fn skips_uninstallers_help_broken_and_oryx() {
        let mut broken = found("Old Tool", false, Some("C:\\gone.exe"));
        broken.target_exists = false;
        let all = vec![
            found("Uninstall Foo", false, None),
            found("Foo", false, Some("C:\\Foo\\unins000.exe")),
            found("Foo Help", false, None),
            found("README", false, None),
            found("Foo Manual", false, Some("C:\\Foo\\manual.chm")),
            found("Oryx", true, None),
            broken,
            found("Helper Studio", false, None),
            found("Paint", true, None),
        ];
        let names: Vec<String> = clean(all).into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["Helper Studio", "Paint"]);
    }

    #[test]
    fn indexes_run_over_apps_then_pages() {
        let entry = |id: &str| AppEntry { id: id.into(), name: id.into(), open: id.into(), exe: None };
        let catalog = Catalog::with_settings(vec![entry("a")], vec![entry("s1"), entry("s2")]);
        assert_eq!(catalog.entry(2).unwrap().id, "s2");
        assert!(catalog.entry(3).is_none());
        assert!(catalog.is_setting(1) && !catalog.is_setting(0));
        assert_eq!(catalog.index_of("s1"), Some(1));
        assert_eq!(catalog.searchable[1].kind, Kind::Setting);
    }

    #[test]
    fn dedups_by_name_preferring_apps_folder() {
        let all = vec![found("Firefox", false, None), found("firefox ", true, None), found("Code", false, None)];
        let apps = clean(all);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[1].id, "firefox -true");
        assert_eq!(apps[1].name, "firefox");
    }

    #[test]
    fn caches_round_trip() {
        let dir = std::env::temp_dir().join(format!("oryx-test-cache-{}", std::process::id()));
        let path = dir.join("apps.json");
        let apps = vec![AppEntry { id: "a".into(), name: "A".into(), open: "shell:AppsFolder\\a".into(), exe: None }];
        Catalog::save(&apps, &path).unwrap();
        assert_eq!(Catalog::load(&path).unwrap(), apps);
        let mut launches = Launches::default();
        launches.record("a");
        launches.record("a");
        launches.save(&dir.join("launches.json")).unwrap();
        assert_eq!(Launches::load(&dir.join("launches.json")).get("a"), 2);
        assert_eq!(Launches::load(&dir.join("missing.json")).get("a"), 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
