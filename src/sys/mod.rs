//! Oryx's Windows parts that draw nothing: finding and starting apps, the AI server, Kiwix, the
//! page view, paths, power, timers and the rest. Shared by the GPUI Oryx (src/win) and Oryx (Rune).

pub mod ai;
pub mod answers;
pub mod audio;
pub mod autostart;
pub mod catalog;
pub mod command;
pub mod engine_file;
pub mod engine_update;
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

/// Which Oryx this process is, so two can run side by side: the GPUI Oryx by default; Oryx
/// (Rune) names its own shell window, instance lock, tray tip and start-at-login entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Identity {
    /// The name on the tray icon and in notes.
    pub name: &'static str,
    /// The shell window's class, which a second start finds.
    pub shell_class: &'static str,
    /// The lock held while it runs.
    pub instance: &'static str,
    /// Its entry under the user's `Run` key.
    pub run_value: &'static str,
}

/// The GPUI Oryx.
pub const GPUI: Identity =
    Identity { name: "Oryx", shell_class: "OryxWin.Shell", instance: "Local\\OryxWin.Instance", run_value: "Oryx" };

static IDENTITY: std::sync::OnceLock<Identity> = std::sync::OnceLock::new();

/// Names this process; call once, first thing at start.
pub fn set_identity(identity: Identity) {
    let _ = IDENTITY.set(identity);
}

pub fn identity() -> Identity {
    IDENTITY.get().copied().unwrap_or(GPUI)
}
