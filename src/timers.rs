//! Running timers as they're kept on disk, so they go on after Oryx restarts or the PC does.

use serde::{Deserialize, Serialize};

/// A running timer: what it's named (may be empty), how long it is in all, and when it ends, in
/// seconds since 1970.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub label: String,
    pub seconds: u32,
    pub ends: u64,
}

/// What a kept timer does once Oryx is back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    /// It goes on, with this many seconds left.
    Running(u32),
    /// It ended while Oryx was closed.
    Over,
}

impl Kept {
    /// What it does at `now`, in seconds since 1970. The clock set back never makes it longer.
    pub fn back(&self, now: u64) -> Back {
        match u32::try_from(self.ends.saturating_sub(now)).unwrap_or(u32::MAX).min(self.seconds) {
            0 => Back::Over,
            left => Back::Running(left),
        }
    }
}

pub fn parse(text: &str) -> Vec<Kept> {
    serde_json::from_str(text).unwrap_or_default()
}

pub fn to_json(timers: &[Kept]) -> String {
    serde_json::to_string_pretty(timers).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_goes_on_after_a_restart() {
        let tea = Kept { label: "Tea".into(), seconds: 300, ends: 1_000 };
        let kept = parse(&to_json(std::slice::from_ref(&tea)));
        assert_eq!(kept, std::slice::from_ref(&tea));
        assert_eq!(tea.back(900), Back::Running(100));
        assert_eq!(tea.back(1_000), Back::Over);
        assert_eq!(tea.back(5_000), Back::Over);
        assert_eq!(tea.back(10), Back::Running(300), "the clock went back");
        assert!(parse("").is_empty());
    }
}
