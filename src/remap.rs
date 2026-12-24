//! Shortcut remaps, such as Alt+J → Down: the rules as the config writes them, and the engine
//! that the keyboard hook runs for every key. The engine is plain logic so it's tested on any OS;
//! `src/win/remapper.rs` feeds it keys and sends what it asks for.
//!
//! The engine is on the path of every keystroke, so a key that no remap uses costs a few
//! comparisons and nothing else: no allocation, no lock, no system call.

use crate::hotkey::Hotkey;
use serde::{Deserialize, Serialize};

/// One remap as written in the config. Either side may be empty or unreadable while it's being
/// set up; such a remap does nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemapEntry {
    #[serde(default)]
    pub from: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// Apps to open instead of sending keys: ids in the app list, or programs' paths. Older
    /// configs wrote one as "app".
    #[serde(default, alias = "app", deserialize_with = "one_or_many", skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<String>,
    /// Opens the app without taking the focus from the window in front.
    #[serde(default, skip_serializing_if = "is_false")]
    pub background: bool,
    /// What happens when the app is running already.
    #[serde(default, rename = "ifRunning", skip_serializing_if = "IfRunning::is_default")]
    pub if_running: IfRunning,
    /// With a restart: asks first.
    #[serde(default, rename = "askRestart", skip_serializing_if = "is_false")]
    pub ask_restart: bool,
}

/// What an app remap does when the app is running already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IfRunning {
    /// Bring its window forward.
    #[default]
    Focus,
    /// Open another copy.
    New,
    /// Close it and open it again.
    Restart,
}

impl IfRunning {
    fn is_default(&self) -> bool {
        *self == IfRunning::Focus
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Reads a list, or a single text as a list of one ("" as none).
fn one_or_many<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(deserializer)? {
        OneOrMany::One(one) if one.is_empty() => Vec::new(),
        OneOrMany::One(one) => vec![one],
        OneOrMany::Many(many) => many.into_iter().filter(|a| !a.is_empty()).collect(),
    })
}

impl RemapEntry {
    /// The remap when it reads: `from` needs a modifier, `to` may be a plain key. `index` is
    /// the entry's place in the list, which an app remap reports when it fires.
    pub fn parse(&self, index: usize) -> Option<Remap> {
        let from = Hotkey::parse(&self.from)?;
        if self.opens_app() {
            return Some(Remap { from, action: Action::Open(index) });
        }
        let to = Hotkey::parse_key(&self.to)?;
        (from != to).then_some(Remap { from, action: Action::Keys(to) })
    }

    pub fn opens_app(&self) -> bool {
        !self.apps.is_empty()
    }

    /// Ticks `app` when it isn't, unticks it when it is.
    pub fn toggle_app(&mut self, app: &str) {
        match self.apps.iter().position(|a| a == app) {
            Some(at) => {
                self.apps.remove(at);
            }
            None => {
                self.apps.push(app.to_string());
                self.to.clear();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Send these keys in place of the shortcut.
    Keys(Hotkey),
    /// Open the app of the config entry at this place in the list.
    Open(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Remap {
    pub from: Hotkey,
    pub action: Action,
}

/// Turns the config's entries into the remaps to run; unreadable ones are left out, and of two
/// with the same `from` the first wins.
pub fn table(entries: &[RemapEntry]) -> Vec<Remap> {
    let mut table: Vec<Remap> = Vec::new();
    for remap in entries.iter().enumerate().filter_map(|(i, e)| e.parse(i)) {
        if !table.iter().any(|r| r.from == remap.from) {
            table.push(remap);
        }
    }
    table
}

/// An unassigned key sent before a Win or Alt release that Windows would otherwise read as a
/// lone tap: that opens the Start menu or an app's menu bar. AutoHotkey uses the same key.
pub const MASK_KEY: u16 = 0xE8;

const VK_ESCAPE: u16 = 0x1B;

/// The modifier keys by side, as the keyboard hook reports them, in bit order.
const MODIFIERS: [(u16, Kind); 8] = [
    (0xA0, Kind::Shift), // left Shift
    (0xA1, Kind::Shift), // right Shift
    (0xA2, Kind::Ctrl),  // left Ctrl
    (0xA3, Kind::Ctrl),  // right Ctrl
    (0xA4, Kind::Alt),   // left Alt
    (0xA5, Kind::Alt),   // right Alt
    (0x5B, Kind::Win),   // left Win
    (0x5C, Kind::Win),   // right Win
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ctrl,
    Alt,
    Shift,
    Win,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Ctrl, Kind::Alt, Kind::Shift, Kind::Win];

    /// Both sides' bits.
    fn bits(self) -> u8 {
        match self {
            Kind::Shift => 0b0000_0011,
            Kind::Ctrl => 0b0000_1100,
            Kind::Alt => 0b0011_0000,
            Kind::Win => 0b1100_0000,
        }
    }

    /// The key sent to press this modifier: the left one.
    fn left_vk(self) -> u16 {
        match self {
            Kind::Shift => 0xA0,
            Kind::Ctrl => 0xA2,
            Kind::Alt => 0xA4,
            Kind::Win => 0x5B,
        }
    }

    fn wanted(self, hotkey: &Hotkey) -> bool {
        match self {
            Kind::Ctrl => hotkey.ctrl,
            Kind::Alt => hotkey.alt,
            Kind::Shift => hotkey.shift,
            Kind::Win => hotkey.win,
        }
    }
}

/// Alt and Win: a lone tap of these does something, so their sent releases are masked.
const TAP_SENSITIVE: u8 = 0b1111_0000;

fn modifier_bit(vk: u16) -> Option<u8> {
    MODIFIERS.iter().position(|&(m, _)| m == vk).map(|i| 1 << i)
}

/// Also takes the generic Shift, Ctrl and Alt codes, which some software sends.
fn generic_modifier_bit(vk: u16) -> Option<u8> {
    match vk {
        0x10 => Some(0b0000_0001),
        0x11 => Some(0b0000_0100),
        0x12 => Some(0b0001_0000),
        _ => modifier_bit(vk),
    }
}

/// Whether the hook lets a key through or eats it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Swallow,
}

/// One key the engine wants sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Send {
    pub vk: u16,
    pub down: bool,
}

/// The keys to send for one event, on the stack.
pub struct Out {
    keys: [Send; Out::CAPACITY],
    len: usize,
}

impl Out {
    /// The most one event can need: one remap ending (the key's release, 4 releases and 8
    /// presses back) as the next starts (a mask tap, 8 releases, 4 presses and the key).
    pub const CAPACITY: usize = 28;

    pub fn new() -> Out {
        Out { keys: [Send { vk: 0, down: false }; Out::CAPACITY], len: 0 }
    }

    fn push(&mut self, vk: u16, down: bool) {
        if self.len < Out::CAPACITY {
            self.keys[self.len] = Send { vk, down };
            self.len += 1;
        }
    }

    fn tap_mask(&mut self) {
        self.push(MASK_KEY, true);
        self.push(MASK_KEY, false);
    }

    pub fn keys(&self) -> &[Send] {
        &self.keys[..self.len]
    }
}

impl Default for Out {
    fn default() -> Out {
        Out::new()
    }
}

/// A remap whose key is held down.
#[derive(Clone, Copy, Debug)]
struct Active {
    /// The key that started it; its repeats and release belong to the remap.
    from_vk: u16,
    to_vk: u16,
    /// The held modifiers released for the target, by bit; pressed back when it ends.
    released: u8,
    /// The modifiers pressed for the target, by kind bits (left side).
    pressed: u8,
}

/// What the engine tells the app, besides keys to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// A shortcut pressed while settings was recording.
    Recorded(Hotkey),
    /// Escape alone while recording: stop recording.
    Cancelled,
    /// An app remap fired: open the app of the config entry at this place.
    Open(usize),
}

#[derive(Default)]
pub struct Engine {
    table: Vec<Remap>,
    /// The modifiers held on the keyboard, by bit.
    held: u8,
    active: Option<Active>,
    /// Modifiers whose next release gets a mask tap first, by bit.
    masked: u8,
    /// Settings is waiting for a shortcut: the next key is taken for it instead.
    recording: bool,
    /// A key taken for recording, whose release is eaten too.
    recorded_vk: Option<u16>,
}

impl Engine {
    pub fn set_table(&mut self, table: Vec<Remap>) {
        self.table = table;
    }

    pub fn has_remaps(&self) -> bool {
        !self.table.is_empty()
    }

    pub fn set_recording(&mut self, on: bool) {
        self.recording = on;
    }

    pub fn recording(&self) -> bool {
        self.recording
    }

    /// Whether a remap's key is held now, so the hook mustn't be removed yet.
    pub fn busy(&self) -> bool {
        self.active.is_some() || self.recorded_vk.is_some() || self.masked != 0
    }

    /// Forgets modifiers that aren't `down` any more: Windows keeps keys from the hook while the
    /// PC is locked, so a Win let go after Win+L would count as held for good. While a remap runs,
    /// the ones it let go read as up, so they're left alone.
    pub fn forget_released(&mut self, down: impl Fn(u16) -> bool) {
        if self.held == 0 || self.active.is_some() {
            return;
        }
        for (i, &(vk, _)) in MODIFIERS.iter().enumerate() {
            if self.held & (1 << i) != 0 && !down(vk) {
                self.held &= !(1 << i);
            }
        }
        self.masked &= self.held;
    }

    fn mods(&self) -> Hotkey {
        let has = |kind: Kind| self.held & kind.bits() != 0;
        Hotkey { ctrl: has(Kind::Ctrl), alt: has(Kind::Alt), shift: has(Kind::Shift), win: has(Kind::Win), vk: 0 }
    }

    /// One key event from the keyboard (not one this engine sent). Fills `out` with keys to
    /// send in its place and says whether the event itself goes on. `signal` gets a shortcut
    /// taken for settings, or an app to open.
    pub fn on_key(&mut self, vk: u16, down: bool, out: &mut Out, signal: &mut Option<Signal>) -> Verdict {
        if let Some(bit) = generic_modifier_bit(vk) {
            return self.on_modifier(vk, bit, down, out);
        }
        if let Some(active) = self.active
            && vk == active.from_vk
        {
            if down {
                // The key repeating while held.
                if active.to_vk != 0 {
                    out.push(active.to_vk, true);
                }
            } else {
                self.finish(active, out);
            }
            return Verdict::Swallow;
        }
        if self.recorded_vk == Some(vk) {
            if !down {
                self.recorded_vk = None;
            }
            return Verdict::Swallow;
        }
        if !down {
            return Verdict::Pass;
        }
        if self.recording {
            let keys = Hotkey { vk, ..self.mods() };
            let plain = !(keys.ctrl || keys.alt || keys.shift || keys.win);
            *signal = Some(if plain && vk == VK_ESCAPE { Signal::Cancelled } else { Signal::Recorded(keys) });
            self.recording = false;
            self.recorded_vk = Some(vk);
            // The shortcut never reaches Windows, so Win or Alt held for it would read as a tap.
            self.masked |= self.held & TAP_SENSITIVE;
            return Verdict::Swallow;
        }
        let mods = self.mods();
        let Some(remap) = self.table.iter().find(|r| r.from.vk == vk && Hotkey { vk, ..mods } == r.from).copied()
        else {
            return Verdict::Pass;
        };
        // The next shortcut pressed before the last one's key was let go: that one ends first, or
        // what it pressed would stay down.
        if let Some(active) = self.active {
            self.finish(active, out);
        }
        match remap.action {
            Action::Keys(to) => self.start(vk, to, out),
            Action::Open(index) => {
                *signal = Some(Signal::Open(index));
                // Nothing reaches Windows, so held Win or Alt would read as a tap.
                self.masked |= self.held & TAP_SENSITIVE;
                self.active = Some(Active { from_vk: vk, to_vk: 0, released: 0, pressed: 0 });
            }
        }
        Verdict::Swallow
    }

    fn on_modifier(&mut self, vk: u16, bit: u8, down: bool, out: &mut Out) -> Verdict {
        if down {
            self.held |= bit;
            return Verdict::Pass;
        }
        self.held &= !bit;
        if self.masked & bit != 0 {
            self.masked &= !bit;
            // A modifier released for a remap is already up as far as Windows knows.
            let released = self.active.is_some_and(|a| a.released & bit != 0);
            if let Some(active) = &mut self.active {
                active.released &= !bit;
            }
            if released {
                return Verdict::Swallow;
            }
            out.tap_mask();
            out.push(vk, false);
            return Verdict::Swallow;
        }
        if let Some(active) = &mut self.active
            && active.released & bit != 0
        {
            // Already released when the remap started: nothing to pass, nothing to press back.
            active.released &= !bit;
            return Verdict::Swallow;
        }
        Verdict::Pass
    }

    /// Swaps the held modifiers for the target's and presses its key.
    fn start(&mut self, from_vk: u16, to: Hotkey, out: &mut Out) {
        let mut released = 0u8;
        for (i, &(_, kind)) in MODIFIERS.iter().enumerate() {
            let bit = 1 << i;
            if self.held & bit != 0 && !kind.wanted(&to) {
                released |= bit;
            }
        }
        if released & TAP_SENSITIVE != 0 {
            out.tap_mask();
        }
        for (i, &(vk, _)) in MODIFIERS.iter().enumerate() {
            if released & (1 << i) != 0 {
                out.push(vk, false);
            }
        }
        let mut pressed = 0u8;
        for kind in Kind::ALL {
            if kind.wanted(&to) && self.held & kind.bits() == 0 {
                pressed |= kind.bits();
                out.push(kind.left_vk(), true);
            }
        }
        out.push(to.vk, true);
        self.active = Some(Active { from_vk, to_vk: to.vk, released, pressed });
    }

    /// Releases the target and puts back the modifiers still held.
    fn finish(&mut self, active: Active, out: &mut Out) {
        if active.to_vk != 0 {
            out.push(active.to_vk, false);
        }
        for kind in Kind::ALL {
            if active.pressed & kind.bits() != 0 {
                out.push(kind.left_vk(), false);
            }
        }
        for (i, &(vk, _)) in MODIFIERS.iter().enumerate() {
            let bit = 1 << i;
            if active.released & bit != 0 && self.held & bit != 0 {
                out.push(vk, true);
                // Pressed back with nothing after it, a later release would read as a tap.
                self.masked |= bit & TAP_SENSITIVE;
            }
        }
        self.active = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: u16 = 0xA4;
    const CTRL: u16 = 0xA2;
    const WIN: u16 = 0x5B;
    const SHIFT: u16 = 0xA0;
    const J: u16 = 0x4A;
    const K: u16 = 0x4B;
    const C: u16 = 0x43;
    const DOWN: u16 = 0x28;

    fn engine(remaps: &[(&str, &str)]) -> Engine {
        let entries: Vec<RemapEntry> = remaps
            .iter()
            .map(|(f, t)| match t.strip_prefix("app:") {
                Some(app) => RemapEntry { from: f.to_string(), apps: vec![app.to_string()], ..Default::default() },
                None => RemapEntry { from: f.to_string(), to: t.to_string(), ..Default::default() },
            })
            .collect();
        let mut engine = Engine::default();
        engine.set_table(table(&entries));
        engine
    }

    /// Feeds a key and returns the verdict and the keys sent, as "+vk"/"-vk" pairs.
    fn key(engine: &mut Engine, vk: u16, down: bool) -> (Verdict, Vec<(u16, bool)>) {
        let mut out = Out::new();
        let mut signal = None;
        let verdict = engine.on_key(vk, down, &mut out, &mut signal);
        (verdict, out.keys().iter().map(|s| (s.vk, s.down)).collect())
    }

    #[test]
    fn unrelated_keys_pass_untouched() {
        let mut e = engine(&[("Alt+J", "Down")]);
        assert_eq!(key(&mut e, J, true), (Verdict::Pass, vec![]));
        assert_eq!(key(&mut e, J, false), (Verdict::Pass, vec![]));
        assert_eq!(key(&mut e, ALT, true), (Verdict::Pass, vec![]));
        assert_eq!(key(&mut e, K, true), (Verdict::Pass, vec![]));
        assert_eq!(key(&mut e, K, false), (Verdict::Pass, vec![]));
        assert_eq!(key(&mut e, ALT, false), (Verdict::Pass, vec![]));
        assert!(!e.busy());
    }

    #[test]
    fn modifiers_must_match_exactly() {
        let mut e = engine(&[("Alt+J", "Down")]);
        key(&mut e, ALT, true);
        key(&mut e, SHIFT, true);
        assert_eq!(key(&mut e, J, true), (Verdict::Pass, vec![]));
    }

    #[test]
    fn alt_j_to_down_with_repeat_and_alt_still_held() {
        let mut e = engine(&[("Alt+J", "Down")]);
        key(&mut e, ALT, true);
        // Alt is released (masked, so no menu bar), then Down goes down.
        assert_eq!(
            key(&mut e, J, true),
            (Verdict::Swallow, vec![(MASK_KEY, true), (MASK_KEY, false), (ALT, false), (DOWN, true)])
        );
        assert_eq!(key(&mut e, J, true), (Verdict::Swallow, vec![(DOWN, true)]));
        // Down comes up and Alt, still held, goes back down.
        assert_eq!(key(&mut e, J, false), (Verdict::Swallow, vec![(DOWN, false), (ALT, true)]));
        // Pressing J again works the same.
        assert_eq!(key(&mut e, J, true).1.last(), Some(&(DOWN, true)));
        key(&mut e, J, false);
        // Alt's release gets a mask tap, so it doesn't open the menu bar.
        assert_eq!(
            key(&mut e, ALT, false),
            (Verdict::Swallow, vec![(MASK_KEY, true), (MASK_KEY, false), (ALT, false)])
        );
        assert!(!e.busy());
    }

    #[test]
    fn alt_released_first_is_not_pressed_back() {
        let mut e = engine(&[("Alt+J", "Down")]);
        key(&mut e, ALT, true);
        key(&mut e, J, true);
        // Windows already saw Alt go up.
        assert_eq!(key(&mut e, ALT, false), (Verdict::Swallow, vec![]));
        assert_eq!(key(&mut e, J, false), (Verdict::Swallow, vec![(DOWN, false)]));
        assert!(!e.busy());
    }

    #[test]
    fn to_a_shortcut_with_other_modifiers() {
        let mut e = engine(&[("Win+K", "Ctrl+C")]);
        key(&mut e, WIN, true);
        assert_eq!(
            key(&mut e, K, true),
            (Verdict::Swallow, vec![(MASK_KEY, true), (MASK_KEY, false), (WIN, false), (CTRL, true), (C, true)])
        );
        assert_eq!(key(&mut e, K, false), (Verdict::Swallow, vec![(C, false), (CTRL, false), (WIN, true)]));
        // Win's release is masked, so the Start menu stays shut.
        assert_eq!(key(&mut e, WIN, false).1, vec![(MASK_KEY, true), (MASK_KEY, false), (WIN, false)]);
    }

    #[test]
    fn a_second_remap_ends_the_first() {
        let mut e = engine(&[("Alt+C", "Ctrl+C"), ("Alt+J", "Down"), ("Alt+K", "app:notes")]);
        key(&mut e, ALT, true);
        key(&mut e, C, true);
        // Rolled into the next one: C and Ctrl come up before Down goes down.
        let (verdict, sent) = key(&mut e, J, true);
        assert_eq!(verdict, Verdict::Swallow);
        assert_eq!(sent[..2], [(C, false), (CTRL, false)]);
        assert_eq!(sent.last(), Some(&(DOWN, true)));
        // An app's shortcut ends it too.
        assert_eq!(key(&mut e, K, true).1, vec![(DOWN, false), (ALT, true)]);
        key(&mut e, K, false);
        key(&mut e, ALT, false);
        assert!(!e.busy());
    }

    #[test]
    fn a_remap_after_another_fits_what_is_sent() {
        let mut e = engine(&[("Ctrl+Alt+Shift+Win+J", "Down"), ("Ctrl+Alt+Shift+Win+K", "C")]);
        for (vk, _) in MODIFIERS {
            key(&mut e, vk, true);
        }
        key(&mut e, J, true);
        assert_eq!(key(&mut e, K, true).1.last(), Some(&(C, true)));
    }

    #[test]
    fn a_modifier_let_go_unseen_is_forgotten() {
        let mut e = engine(&[("Win+K", "Down")]);
        key(&mut e, WIN, true);
        // Win+L: the release never reached the hook.
        e.forget_released(|_| false);
        assert_eq!(key(&mut e, K, true), (Verdict::Pass, vec![]));
        key(&mut e, WIN, true);
        e.forget_released(|vk| vk == WIN);
        assert_eq!(key(&mut e, K, true).0, Verdict::Swallow);
        // Let go for the remap, so Windows has it up: it still counts.
        e.forget_released(|_| false);
        assert_eq!(key(&mut e, K, false), (Verdict::Swallow, vec![(DOWN, false), (WIN, true)]));
    }

    #[test]
    fn shared_modifiers_stay_held() {
        let mut e = engine(&[("Ctrl+J", "Ctrl+Down")]);
        key(&mut e, CTRL, true);
        assert_eq!(key(&mut e, J, true), (Verdict::Swallow, vec![(DOWN, true)]));
        assert_eq!(key(&mut e, J, false), (Verdict::Swallow, vec![(DOWN, false)]));
        assert_eq!(key(&mut e, CTRL, false), (Verdict::Pass, vec![]));
    }

    #[test]
    fn shift_and_ctrl_releases_are_not_masked() {
        let mut e = engine(&[("Ctrl+Shift+J", "Down")]);
        key(&mut e, CTRL, true);
        key(&mut e, SHIFT, true);
        assert_eq!(key(&mut e, J, true), (Verdict::Swallow, vec![(SHIFT, false), (CTRL, false), (DOWN, true)]));
        assert_eq!(key(&mut e, J, false), (Verdict::Swallow, vec![(DOWN, false), (SHIFT, true), (CTRL, true)]));
        assert_eq!(key(&mut e, SHIFT, false), (Verdict::Pass, vec![]));
        assert_eq!(key(&mut e, CTRL, false), (Verdict::Pass, vec![]));
    }

    #[test]
    fn records_a_shortcut_and_eats_it() {
        let mut e = engine(&[]);
        e.set_recording(true);
        key(&mut e, WIN, true);
        let mut out = Out::new();
        let mut signal = None;
        assert_eq!(e.on_key(J, true, &mut out, &mut signal), Verdict::Swallow);
        assert_eq!(signal, Some(Signal::Recorded(Hotkey::parse("Win+J").unwrap())));
        assert!(!e.recording());
        assert_eq!(key(&mut e, J, false).0, Verdict::Swallow);
        assert_eq!(key(&mut e, WIN, false).1, vec![(MASK_KEY, true), (MASK_KEY, false), (WIN, false)]);
        assert!(!e.busy());
    }

    #[test]
    fn escape_alone_cancels_recording() {
        let mut e = engine(&[]);
        e.set_recording(true);
        let mut signal = None;
        e.on_key(0x1B, true, &mut Out::new(), &mut signal);
        assert_eq!(signal, Some(Signal::Cancelled));
    }

    #[test]
    fn opens_an_app_and_eats_the_shortcut() {
        let mut e = engine(&[("Alt+J", "Down"), ("Win+K", "app:notepad")]);
        key(&mut e, WIN, true);
        let mut signal = None;
        let mut out = Out::new();
        assert_eq!(e.on_key(K, true, &mut out, &mut signal), Verdict::Swallow);
        assert_eq!(signal, Some(Signal::Open(1)));
        assert!(out.keys().is_empty());
        // Holding it doesn't open it again.
        let mut again = None;
        e.on_key(K, true, &mut Out::new(), &mut again);
        assert_eq!(again, None);
        assert_eq!(key(&mut e, K, false), (Verdict::Swallow, vec![]));
        // The Start menu stays shut.
        assert_eq!(key(&mut e, WIN, false).1, vec![(MASK_KEY, true), (MASK_KEY, false), (WIN, false)]);
        assert!(!e.busy());
    }

    #[test]
    fn app_options_round_trip_and_stay_out_when_off() {
        let entry = RemapEntry {
            from: "Win+N".into(),
            apps: vec!["notepad".into()],
            if_running: IfRunning::Restart,
            ..Default::default()
        };
        let json = serde_json::to_string(&entry).unwrap();
        assert_eq!(json, r#"{"from":"Win+N","apps":["notepad"],"ifRunning":"restart"}"#);
        assert_eq!(serde_json::from_str::<RemapEntry>(&json).unwrap(), entry);
    }

    #[test]
    fn reads_the_old_single_app_and_toggles_apps() {
        let mut entry: RemapEntry = serde_json::from_str(r#"{"from":"Win+N","app":"notepad"}"#).unwrap();
        assert_eq!(entry.apps, ["notepad"]);
        let none: RemapEntry = serde_json::from_str(r#"{"from":"Win+N","app":""}"#).unwrap();
        assert!(!none.opens_app());
        entry.to = "Down".into();
        entry.toggle_app("chrome");
        assert_eq!(entry.apps, ["notepad", "chrome"]);
        assert!(entry.to.is_empty());
        entry.toggle_app("notepad");
        entry.toggle_app("chrome");
        assert!(!entry.opens_app());
    }

    #[test]
    fn table_skips_bad_and_duplicate_entries() {
        let entries = [
            RemapEntry { from: "Alt+J".into(), to: "Down".into(), ..Default::default() },
            RemapEntry { from: "J".into(), to: "Down".into(), ..Default::default() },
            RemapEntry { from: "Alt+K".into(), ..Default::default() },
            RemapEntry { from: "Alt+J".into(), to: "Up".into(), ..Default::default() },
            RemapEntry { from: "Alt+L".into(), to: "Alt+L".into(), ..Default::default() },
        ];
        let table = table(&entries);
        assert_eq!(table.len(), 1);
        assert_eq!(table[0].action, Action::Keys(Hotkey::parse_key("Down").unwrap()));
    }
}
