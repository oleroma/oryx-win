//! Rapid taps of the launcher hotkey's key as a shortcut: with its modifier held (Alt for
//! Alt+Space), a few taps of the key in a row, each soon after the one before, such as four to
//! open settings. Any other key in between starts the count again, and a key held down only
//! counts once. Modifier keys themselves don't count either way.

/// The fewest and most taps the shortcut can take.
pub const FEWEST: u32 = 3;
pub const MOST: u32 = 6;

/// Counts the taps. Times are in milliseconds, as the keyboard hook gives them.
#[derive(Default, Debug)]
pub struct Taps {
    count: u32,
    last: u32,
    held: bool,
}

/// Which key a key event is, as the taps see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapKey {
    /// The hotkey's key, its modifier held.
    Ours,
    /// A modifier key: it neither counts nor starts the count over.
    Modifier,
    /// Any other key: pressing it starts the count over.
    Other,
}

impl Taps {
    /// Takes one key event, up or `down`: true when it makes `needed` taps, each within `gap`
    /// of the last.
    pub fn on_key(&mut self, key: TapKey, down: bool, time: u32, needed: u32, gap: u32) -> bool {
        match key {
            TapKey::Modifier => return false,
            TapKey::Other => {
                if down {
                    self.count = 0;
                }
                return false;
            }
            TapKey::Ours => {}
        }
        if !down {
            self.held = false;
            return false;
        }
        if self.held {
            // Held down: the key repeats, which isn't a tap.
            return false;
        }
        self.held = true;
        self.count = if self.count > 0 && time.wrapping_sub(self.last) <= gap { self.count + 1 } else { 1 };
        self.last = time;
        if self.count >= needed.clamp(FEWEST, MOST) {
            self.count = 0;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(taps: &mut Taps, time: u32) -> bool {
        let fired = taps.on_key(TapKey::Ours, true, time, 4, 250);
        taps.on_key(TapKey::Ours, false, time + 40, 4, 250);
        fired
    }

    #[test]
    fn fires_on_quick_taps() {
        let mut taps = Taps::default();
        assert!(!tap(&mut taps, 1000));
        assert!(!tap(&mut taps, 1200));
        assert!(!tap(&mut taps, 1400));
        assert!(tap(&mut taps, 1600));
        // Counting starts over after firing.
        assert!(!tap(&mut taps, 1800));
    }

    #[test]
    fn a_slow_tap_starts_over() {
        let mut taps = Taps::default();
        for time in [0, 200, 400] {
            assert!(!tap(&mut taps, time));
        }
        assert!(!tap(&mut taps, 900));
        for time in [1100, 1300] {
            assert!(!tap(&mut taps, time));
        }
        assert!(tap(&mut taps, 1500));
    }

    #[test]
    fn another_key_or_holding_starts_over() {
        let mut taps = Taps::default();
        for time in [0, 100, 200] {
            assert!(!tap(&mut taps, time));
        }
        assert!(!taps.on_key(TapKey::Other, true, 250, 4, 250));
        assert!(!tap(&mut taps, 300));
        // The modifier repeating while held doesn't break the count.
        let mut alt = Taps::default();
        for time in [0, 100, 200] {
            assert!(!alt.on_key(TapKey::Modifier, true, time + 50, 4, 250));
            assert!(!tap(&mut alt, time));
        }
        assert!(tap(&mut alt, 300));
        // Held: repeats don't count.
        let mut held = Taps::default();
        for time in [0, 30, 60, 90, 120] {
            assert!(!held.on_key(TapKey::Ours, true, time, 4, 250));
        }
    }
}
