//! The user's settings and usage, shared by the windows of the app.

use super::paths;
use gpui::{App, Global};
use oryx_win::apps::Launches;
use oryx_win::config::Config;
use std::path::PathBuf;

pub struct Store {
    pub config: Config,
    pub config_path: PathBuf,
    pub launches: Launches,
}

impl Global for Store {}

impl Store {
    pub fn new(config: Config, config_path: PathBuf) -> Store {
        Store { config, config_path, launches: Launches::load(&paths::launches_file()) }
    }

    pub fn get(cx: &App) -> &Store {
        cx.global::<Store>()
    }

    /// Changes the config and saves it at once, off the UI thread.
    pub fn update_config<R>(cx: &mut App, f: impl FnOnce(&mut Config) -> R) -> R {
        let store = cx.global_mut::<Store>();
        let result = f(&mut store.config);
        let (config, path) = (store.config.clone(), store.config_path.clone());
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = config.save(&path) {
                    log::warn!("config: couldn't save {}: {err}", path.display());
                }
            })
            .detach();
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
