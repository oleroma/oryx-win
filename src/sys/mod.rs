//! Oryx's Windows parts that draw nothing: finding and starting apps, the AI server, Kiwix, the
//! page view, paths, power, timers and the rest. Shared by the GPUI Oryx (src/win) and Oryx (Rune).

pub mod ai;
pub mod answers;
pub mod audio;
pub mod autostart;
pub mod catalog;
pub mod command;
pub mod engine_file;
pub mod gpu_load;
pub mod handoff;
pub mod hold;
pub mod http;
pub mod instance;
pub mod kiwix;
pub mod launch;
pub mod logger;
pub mod meaning;
pub mod open_app;
pub mod page;
pub mod paths;
pub mod power;
pub mod rates;
pub mod remapper;
pub mod reveal;
pub mod scan;
pub mod shell;
pub mod suggest;
pub mod timers;
pub mod toasts;
pub mod update;
