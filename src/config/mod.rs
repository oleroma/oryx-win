//! The user config: one hand-editable JSON file. Fields Oryx doesn't know are kept as they are.

use crate::deck::{DEFAULT_ROWS, Deck, DeckItem, MAX_ROWS};
use crate::hotkey::{Hotkey, HotkeyFor};
use engine::link::tools::Values;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::{fs, io};

mod choices;
pub use choices::*;

/// The widest gap between the panel and the parts beside it, in DIPs; a part's own gap above
/// it means it takes the common one.
pub const GAP_MAX: u64 = 40;

/// Each Performance level's Cell size setting, by Power's value (0, Follow system: Balanced's).
const LEVEL_CELLS: [&str; 6] = ["detail", "saver_detail", "detail", "smooth_detail", "light_detail", "ultra_detail"];

/// The old liquid's own settings, which the engine's replaced: only cleared by a reset.
const OLD_LIQUID: [&str; 35] = [
    "gooDensity", "gooViscosity", "gooFlowIndex", "gooCompress", "gooTemperature", "gooSeeThrough",
    "gooEdgeSoftness", "gooRipple", "gooSlip", "gooLiquidEddies", "gooShake", "gooCarry", "gooMoveSwirls",
    "gooTyping", "gooShallow", "gooShallowDrag", "gooShallowSoftness", "gooShallowRise", "gooShallowBlend",
    "gooShallowSize", "gooSparkles", "gooSparkleNumber", "gooSparkleSize", "gooTwinkle", "gooGlint", "gooInkPour",
    "gooInkSpread", "gooInkSaturation", "gooLiquidCells", "gooRate", "gooFps", "gooSaverFps", "gooSaverCells",
    "gooSaverRate", "gooFullDetailUpTo",
];

/// The tab's gel body as Oryx kept it before the engine's Gel body group (#25 Single entry point):
/// each old key and the engine setting it is now, read from the old key until that setting is
/// saved anew.
/// Each was kept in %, as the group's are, but Skin › Tightness is 0 to 1.
const OLD_GEL: [(&str, &str, f64); 7] = [
    ("gooOvershoot", "gel_elasticity", 1.0),
    ("gooSquash", "gel_softness", 1.0),
    ("gooStiffness", "gel_stiffness", 1.0),
    ("gooDamping", "gel_damping", 1.0),
    ("gooTension", "gel_tension", 1.0),
    ("gooSkinTight", "skin_tight", 0.01),
    ("gooLiquidPush", "gel_liquid_rim", 1.0),
];

/// The smallest corner radius the launcher's panels take, in DIPs: still easy to grab.
pub const PANEL_RADIUS_MIN: u64 = 8;

/// How long typing pauses, in milliseconds, before a website page in the popup loads it, unless set.
pub const PAGE_DELAY_MS: u64 = 300;

/// The longest any of the launcher's waits can be set to, in milliseconds.
pub const MAX_WAIT_MS: u64 = 3000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    /// The whole file, so saving never drops a field this version doesn't know.
    root: Map<String, Value>,
}

/// A settings file's text, whichever way an editor encoded it.
fn text_of(bytes: &[u8]) -> Result<String, String> {
    let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair)).collect();
        String::from_utf16(&units).map_err(|err| err.to_string())
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] | rest => String::from_utf8(rest.to_vec()).map_err(|err| err.to_string()),
    }
}

/// What loading found, so the app can tell the user about a broken file.
#[derive(Debug)]
pub struct Loaded {
    pub config: Config,
    /// Where an unreadable file was copied before falling back to defaults.
    pub broken_copy: Option<PathBuf>,
    pub error: Option<String>,
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(root)) => Ok(Config { root }),
            Ok(_) => Err("the file isn't a JSON object".into()),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Reads the file; none at all is the defaults. Notepad and PowerShell can save it with a
    /// byte order mark or in UTF-16, which read as well.
    pub fn read(path: &Path) -> Result<Config, String> {
        // A backup or a virus scanner may hold it for a moment.
        const TRIES: usize = 4;
        const BETWEEN: std::time::Duration = std::time::Duration::from_millis(30);
        let mut tries = 1;
        loop {
            match fs::read(path) {
                Ok(bytes) => return Config::parse(&text_of(&bytes)?),
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
                Err(err) if tries == TRIES => return Err(err.to_string()),
                Err(_) => tries += 1,
            }
            std::thread::sleep(BETWEEN);
        }
    }

    /// Reads the file, or starts from defaults when there's none. A broken file is copied next to
    /// itself first, so the user's edits are never lost.
    pub fn load(path: &Path) -> Loaded {
        match Config::read(path) {
            Ok(config) => Loaded { config, broken_copy: None, error: None },
            Err(error) => {
                let copy = path.with_extension("broken.json");
                let broken_copy = fs::copy(path, &copy).is_ok().then_some(copy);
                Loaded { config: Config::default(), broken_copy, error: Some(error) }
            }
        }
    }

    /// Writes the file atomically, so a crash mid-save can't leave half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut text = serde_json::to_string_pretty(&self.root)?;
        text.push('\n');
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, text)?;
        fs::rename(&temp, path)
    }

    /// The launcher hotkey of one Oryx as written, its default when unset.
    pub fn hotkey_text(&self, of: HotkeyFor) -> String {
        self.root.get(of.key()).and_then(Value::as_str).unwrap_or(of.default_text()).to_string()
    }

    /// The launcher hotkey of one Oryx; its default when the written one doesn't parse.
    pub fn hotkey(&self, of: HotkeyFor) -> Hotkey {
        Hotkey::parse(&self.hotkey_text(of)).unwrap_or_else(|| Hotkey::parse(of.default_text()).unwrap())
    }

    pub fn set_hotkey_text(&mut self, of: HotkeyFor, text: &str) {
        self.root.insert(of.key().into(), Value::from(text.trim()));
    }

    /// Sets a true/false setting such as "suggestions" or "shortcuts".
    pub fn set_flag(&mut self, key: &str, on: bool) {
        self.root.insert(key.into(), Value::Bool(on));
    }

    /// Sets a text setting such as "shell" or "amazon"; empty removes it, so the default applies.
    pub fn set_text(&mut self, key: &str, value: &str) {
        if value.trim().is_empty() {
            self.root.remove(key);
        } else {
            self.root.insert(key.into(), Value::from(value.trim()));
        }
    }

    /// A setting picked from a few choices; text this version doesn't know reads as the default.
    pub fn choice<C: Choice>(&self) -> C {
        self.root.get(C::NAME).and_then(Value::as_str).map(C::parse).unwrap_or_default()
    }

    /// Saves a choice as its text; the default as none.
    pub fn set_choice<C: Choice>(&mut self, choice: C) {
        let text = if choice == C::default() { "" } else { choice.key() };
        self.set_text(C::NAME, text);
    }

    /// Whether the launcher stays open when another window is clicked.
    pub fn stay_open(&self) -> StayOpen {
        self.choice()
    }

    /// Which display the launcher opens on.
    pub fn show_on(&self) -> ShowOn {
        self.choice()
    }

    /// Whether dragging the answer's handle sideways moves the launcher.
    pub fn side_drag(&self) -> bool {
        self.root.get("sideDrag").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether the mouse wheel steps through the deck's items and the results one notch at a
    /// time, as Tab and the arrow keys do, instead of scrolling them.
    pub fn wheel_steps(&self) -> bool {
        self.root.get("wheelSteps").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether the launcher shows the engine's debug line (the frame-time governor and the
    /// frame record) under the input. Off unless turned on.
    pub fn engine_debug(&self) -> bool {
        self.root.get("engineDebug").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Whether a long prompt wraps onto more lines at the panel's width, growing upward,
    /// instead of running on along one line.
    pub fn wrap_prompts(&self) -> bool {
        self.root.get("wrapPrompts").and_then(Value::as_bool).unwrap_or(true)
    }

    /// How far the esc button sticks out from the panel's side, in DIPs: 44 unless set.
    pub fn esc_stick_out(&self) -> f32 {
        self.root.get("escStickOut").and_then(Value::as_u64).map_or(44, |stick| stick.clamp(20, 160)) as f32
    }

    /// Whether the popup's length the top handle squeezes at the bottom margin is kept, so
    /// moving back up moves the shorter popup; otherwise it grows back to the length its own
    /// handle set.
    pub fn move_sets_height(&self) -> bool {
        self.root.get("moveSetsHeight").and_then(Value::as_bool).unwrap_or(false)
    }

    /// The launcher's panel width in DIPs, dragged by its sides: 680 unless set.
    pub fn panel_width(&self) -> f32 {
        self.root.get("panelWidth").and_then(Value::as_u64).map_or(680, |width| width.clamp(420, 4000)) as f32
    }

    /// How the corners of buttons blend into their sides, 0 (plain round corners) to 1 (the
    /// smoothest blend): "cornerSmoothing" in percent, 0 unless set: plain circular corners,
    /// with the blend to opt into.
    pub fn corner_smoothing(&self) -> f32 {
        self.root.get("cornerSmoothing").and_then(Value::as_u64).map_or(0, |percent| percent.min(100)) as f32 / 100.0
    }

    /// Whether the panel's corners are rounded by hand ("panelRadius", and dragging a corner):
    /// "bevelCorners", off unless set. Off, they're as round as nests the chosen tab in them.
    pub fn bevel_corners(&self) -> bool {
        self.root.get("bevelCorners").and_then(Value::as_bool).unwrap_or(false)
    }

    /// How round the launcher's and the popup's corners are, in DIPs: "panelRadius", 12 unless
    /// set. Never so small a corner is hard to grab, nor more than half the screen.
    pub fn panel_radius(&self) -> f32 {
        self.root.get("panelRadius").and_then(Value::as_u64).map_or(12, |radius| radius.clamp(PANEL_RADIUS_MIN, 2000))
            as f32
    }

    /// How the launcher's and the popup's corners blend into their sides, 0 to 1:
    /// "panelSmoothing" in percent, 0 (plain circular corners) unless set.
    pub fn panel_smoothing(&self) -> f32 {
        self.root.get("panelSmoothing").and_then(Value::as_u64).map_or(0, |percent| percent.min(100)) as f32 / 100.0
    }

    /// How dark the shadow along the panels' inside edge is, 0 to 1: "edgeShadow" in
    /// percent, 35 unless set. Deck items going near the edge fade into it.
    pub fn edge_shadow(&self) -> f32 {
        self.root.get("edgeShadow").and_then(Value::as_u64).map_or(35, |percent| percent.min(100)) as f32 / 100.0
    }

    /// How far in from the edge that shadow reaches, in DIPs: "edgeShadowDepth", 14 unless set.
    pub fn edge_shadow_depth(&self) -> f32 {
        self.root.get("edgeShadowDepth").and_then(Value::as_u64).map_or(14, |n| n.clamp(2, 60)) as f32
    }

    /// How round the outer corners of the side buttons (esc, open) are, in DIPs:
    /// "sideButtonRadius", 40 unless set; half the button's height or more is a half pill.
    pub fn side_button_radius(&self) -> f32 {
        self.root.get("sideButtonRadius").and_then(Value::as_u64).map_or(40, |radius| radius.min(200)) as f32
    }

    /// Whether the handles above the launcher and under the popup sit on half-pill plates, like
    /// the side buttons: "handlePlates", on unless set.
    pub fn handle_plates(&self) -> bool {
        self.root.get("handlePlates").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether Esc closes the popup, then the launcher, even while another app is in front, so
    /// that app never gets it: "escAnywhere", on unless set.
    pub fn esc_anywhere(&self) -> bool {
        self.root.get("escAnywhere").and_then(Value::as_bool).unwrap_or(true)
    }

    /// What one press of Esc closes while the launcher shows.
    pub fn esc_closes(&self) -> EscCloses {
        self.choice()
    }

    /// The room between the panel and what sits beside it (the side buttons, the handles'
    /// plates, the popup), in DIPs: "gap", 0 (joined to the panel) unless set.
    pub fn gap(&self) -> f32 {
        self.root.get("gap").and_then(Value::as_u64).map_or(0, |gap| gap.min(GAP_MAX)) as f32
    }

    /// The room for one kind of part (`key` "buttonGap" or "handleGap"), or the
    /// common gap when it has none of its own.
    pub fn gap_for(&self, key: &str) -> f32 {
        self.root
            .get(key)
            .and_then(Value::as_u64)
            .filter(|&gap| gap <= GAP_MAX)
            .map_or_else(|| self.gap(), |gap| gap as f32)
    }

    /// Whether the panel's corners next to a part with room between them are square, as they
    /// always are where a part is joined: "squareJoins", on unless set.
    pub fn square_joins(&self) -> bool {
        self.root.get("squareJoins").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether a round button outside the input row opens the page in the browser, or the
    /// answer in the answer window, while one shows.
    pub fn open_button(&self) -> bool {
        self.root.get("openButton").and_then(Value::as_bool).unwrap_or(true)
    }

    /// How far the launcher was dragged sideways from the middle of its display, in DIPs.
    pub fn side_shift(&self) -> f32 {
        self.shift("sideShift")
    }

    /// How far the launcher was dragged down from its place, in DIPs; up is less than 0.
    pub fn top_shift(&self) -> f32 {
        self.shift("topShift")
    }

    fn shift(&self, key: &str) -> f32 {
        self.root.get(key).and_then(Value::as_f64).map_or(0.0, |shift| shift.clamp(-10_000.0, 10_000.0) as f32)
    }

    /// The pinned chip, kept between launches: its deck item's id and the text typed for it
    /// ("pinnedChip").
    pub fn pinned_chip(&self) -> Option<(String, String)> {
        let pin = self.root.get("pinnedChip")?.as_object()?;
        let id = pin.get("id")?.as_str()?.to_string();
        let text = pin.get("text").and_then(Value::as_str).unwrap_or_default().to_string();
        Some((id, text))
    }

    /// Every pinned item with the text typed for it, by id ("pinnedChips").
    pub fn pinned_chips(&self) -> Vec<(String, String)> {
        let Some(pins) = self.root.get("pinnedChips").and_then(Value::as_object) else { return Vec::new() };
        let mut pins: Vec<(String, String)> =
            pins.iter().map(|(id, text)| (id.clone(), text.as_str().unwrap_or_default().to_string())).collect();
        pins.sort();
        pins
    }

    pub fn set_pinned_chips(&mut self, pins: &[(String, String)]) {
        if pins.is_empty() {
            self.root.remove("pinnedChips");
        } else {
            let map: Map<String, Value> =
                pins.iter().map(|(id, text)| (id.clone(), Value::from(text.as_str()))).collect();
            self.root.insert("pinnedChips".into(), Value::Object(map));
        }
    }

    pub fn set_pinned_chip(&mut self, pin: Option<(&str, &str)>) {
        match pin {
            Some((id, text)) => {
                let mut map = Map::new();
                map.insert("id".into(), Value::from(id));
                map.insert("text".into(), Value::from(text));
                self.root.insert("pinnedChip".into(), Value::Object(map));
            }
            None => {
                self.root.remove("pinnedChip");
            }
        }
    }

    pub fn set_side_shift(&mut self, shift: f32) {
        self.set_shift("sideShift", shift);
    }

    pub fn set_top_shift(&mut self, shift: f32) {
        self.set_shift("topShift", shift);
    }

    fn set_shift(&mut self, key: &str, shift: f32) {
        if shift.abs() < 0.5 {
            self.root.remove(key);
        } else {
            self.root.insert(key.into(), Value::from(i64::from(shift.round() as i32)));
        }
    }

    /// How round the deck's icon tiles are, as a share of their side, 0 to 0.5 (a circle):
    /// "tileRadius" in percent, 25 unless set.
    pub fn tile_radius(&self) -> f32 {
        self.root.get("tileRadius").and_then(Value::as_u64).map_or(25, |percent| percent.min(50)) as f32 / 100.0
    }

    /// How the icon tiles' corners blend into their sides, 0 to 1: "tileSmoothing" in percent, 0
    /// (plain circular corners) unless set.
    pub fn tile_smoothing(&self) -> f32 {
        self.root.get("tileSmoothing").and_then(Value::as_u64).map_or(0, |percent| percent.min(100)) as f32 / 100.0
    }

    /// The deck's icon tiles' side, in DIPs: "tileSize", 30 unless set.
    pub fn tile_size(&self) -> f32 {
        self.root.get("tileSize").and_then(Value::as_u64).map_or(30, |size| size.clamp(20, 64)) as f32
    }

    /// The room around each icon tile inside its deck cell, where the chosen item's highlight
    /// shows, in DIPs: "tileRoom", 7 unless set.
    pub fn tile_room(&self) -> f32 {
        self.root.get("tileRoom").and_then(Value::as_u64).map_or(7, |room| room.min(24)) as f32
    }

    /// Whether the chosen item's chip in the input shows its name beside its icon: "chipLabel",
    /// on unless set.
    pub fn chip_label(&self) -> bool {
        self.root.get("chipLabel").and_then(Value::as_bool).unwrap_or(true)
    }

    pub fn deck_labels(&self) -> bool {
        self.root.get("deckLabels").and_then(Value::as_bool).unwrap_or(true)
    }

    /// How the popup's inner glow looks: "glowBrightness", "glowShimmer", "glowBurn" and "glowFlicker" in
    /// percent, "glowDepth" in DIPs; the defaults are a slight neon light, crisp and smooth.
    pub fn glow_style(&self) -> crate::glow::Style {
        let default = crate::glow::Style::default();
        let percent = |key: &str, or: f32| self.root.get(key).and_then(Value::as_u64).map_or(or, |n| n as f32 / 100.0);
        crate::glow::Style {
            brightness: percent("glowBrightness", default.brightness),
            depth: self.root.get("glowDepth").and_then(Value::as_u64).map_or(default.depth, |n| n as f32),
            shimmer: percent("glowShimmer", default.shimmer),
            burn: percent("glowBurn", default.burn),
            flicker: percent("glowFlicker", default.flicker),
        }
        .clamped()
    }

    /// The engine's settings (Settings → Animation, as Goo lab's), by name: the Oryx profile of
    /// the engine in use, each one saved under "engine" instead, held to its range. Unsaved ones
    /// take the profile, so a new engine moves them.
    pub fn engine_values(&self) -> Values {
        let mut vals = self.engine_saved();
        // Gravity, saved before Wave speed replaced it (engine 0.48.0, one fluid model): the
        // waves it gave at the Layer depth, until Wave speed is saved anew.
        if let (Some(gravity), None) = (self.saved_engine("gravity"), self.saved_engine("wave")) {
            let depth = vals.get("depth").unwrap_or_default();
            vals.set("wave", engine::material::Layer::wave_of(gravity, depth));
        }
        for (name, v) in self.feature_carried(&vals) {
            vals.set(name, v);
        }
        vals
    }

    /// What a saved Feature size set (until engine 0.54.0 split it), as the settings that do its
    /// work now, so the liquid stays as it was: at the Cell size of the level Power picks
    /// (Balanced's when it follows Windows) in `vals`, the saved settings. None once
    /// [`Config::set_engine`] has saved them.
    fn feature_carried(&self, vals: &Values) -> Vec<(&'static str, f32)> {
        use engine::host::settings::{FeatureSize, S, SETTINGS};
        let saved = |name: &str| self.saved_engine(name);
        let Some(size) = FeatureSize::saved(saved) else { return Vec::new() };
        let level = vals.get("power").unwrap_or_default().round() as usize;
        let cell = vals.get(LEVEL_CELLS.get(level).unwrap_or(&"detail")).unwrap_or(1.0);
        let mut all: Vec<f32> = SETTINGS.iter().map(|d| vals.get(d.name).unwrap_or(d.default)).collect();
        size.carry(saved, cell, true, &mut all);
        [S::FINGER_WIDTH, S::POUR_WIDTH, S::SPARKLE_SIZE].map(|s| (SETTINGS[s as usize].name, all[s as usize])).to_vec()
    }

    /// The Oryx profile with the settings as they are saved, none of an older engine's carried over.
    fn engine_saved(&self) -> Values {
        let mut vals = Values::of("oryx-win");
        for s in vals.settings() {
            if let Some(v) = self.saved_engine(&s.name) {
                vals.set(&s.name, v);
            }
        }
        vals
    }

    /// Engine setting `name` as saved: under "engine", else as the tab's own gel body had it.
    fn saved_engine(&self, name: &str) -> Option<f32> {
        let now = self.root.get("engine").and_then(|saved| saved.get(name)).and_then(Value::as_f64);
        let old = || {
            let (key, _, unit) = OLD_GEL.iter().find(|(_, new, _)| *new == name)?;
            Some(self.root.get(*key)?.as_f64()? * unit)
        };
        now.or_else(old).map(|v| v as f32)
    }

    /// [`Config::engine_values`] in the order of the engine built into Oryx.
    #[cfg(test)]
    fn engine_vals(&self) -> Vec<f32> {
        let vals = self.engine_values();
        engine::host::settings::SETTINGS.iter().map(|d| vals.get(d.name).unwrap_or(d.default)).collect()
    }

    /// Saves engine setting `name` (see [`Config::engine_values`]). A Feature size saved before is
    /// saved as the settings it became first: it would multiply a new Sparkles › Size otherwise,
    /// and change with a new Cell size.
    pub fn set_engine(&mut self, name: &str, value: f32) {
        let carried = self.feature_carried(&self.engine_saved());
        for (name, v) in carried {
            self.save_engine(name, v);
        }
        if let Some(saved) = self.root.get_mut("engine").and_then(Value::as_object_mut) {
            saved.remove("feature");
            saved.remove("feature_cells");
        }
        self.save_engine(name, value);
    }

    fn save_engine(&mut self, name: &str, value: f32) {
        let saved = self.root.entry("engine").or_insert_with(|| Value::Object(Default::default()));
        if !saved.is_object() {
            *saved = Value::Object(Default::default());
        }
        if let Some(saved) = saved.as_object_mut()
            && let Some(n) = serde_json::Number::from_f64(value as f64)
        {
            saved.insert(name.into(), Value::Number(n));
        }
    }

    /// Puts the liquid back to its defaults: the engine's settings and Oryx's own.
    pub fn reset_goo(&mut self) {
        self.root.remove("engine");
        for key in OLD_LIQUID {
            self.root.remove(key);
        }
        for (key, _, _) in OLD_GEL {
            self.root.remove(key);
        }
    }

    /// Puts the glow back to its defaults.
    pub fn reset_glow(&mut self) {
        for key in ["glowBrightness", "glowDepth", "glowShimmer", "glowBurn", "glowFlicker"] {
            self.root.remove(key);
        }
    }

    /// Light or dark.
    pub fn theme(&self) -> Theme {
        self.choice()
    }

    /// What tapping the hotkey quickly a few times does.
    pub fn space_taps(&self) -> SpaceTaps {
        self.choice()
    }

    /// How many taps it takes, from 3 to 6; 4 unless set.
    pub fn space_tap_count(&self) -> u32 {
        self.root
            .get("spaceTapCount")
            .and_then(Value::as_u64)
            .map_or(4, |n| (n as u32).clamp(crate::taps::FEWEST, crate::taps::MOST))
    }

    /// How soon each tap must follow the one before, in milliseconds; 250 unless set.
    pub fn space_tap_gap(&self) -> u32 {
        self.root.get("spaceTapGap").and_then(Value::as_u64).map_or(250, |n| (n as u32).clamp(100, 800))
    }

    /// What double-clicking the tray icon opens.
    pub fn tray_double_click(&self) -> TrayDoubleClick {
        self.choice()
    }

    /// Whether Oryx starts hidden at login. On by default.
    pub fn autostart(&self) -> bool {
        self.root.get("autostart").and_then(Value::as_bool).unwrap_or(true)
    }

    pub fn set_autostart(&mut self, on: bool) {
        self.root.insert("autostart".into(), Value::Bool(on));
    }

    /// Pinned app and Settings page ids, in the order they show with nothing typed.
    pub fn pins(&self) -> Vec<String> {
        let pins = self.root.get("pins").and_then(Value::as_array);
        pins.map(|p| p.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default()
    }

    /// Pins `id`, or unpins it when pinned. Returns whether it's pinned now.
    pub fn toggle_pin(&mut self, id: &str) -> bool {
        let mut pins = self.pins();
        let pinned = if let Some(at) = pins.iter().position(|p| p == id) {
            pins.remove(at);
            false
        } else {
            pins.push(id.to_string());
            true
        };
        self.root.insert("pins".into(), Value::Array(pins.into_iter().map(Value::String).collect()));
        pinned
    }

    /// The deck, or None when the file has none yet (a new config gets the default deck).
    /// Items that don't parse are left out here but stay in the file until the deck is saved.
    pub fn deck(&self) -> Option<Deck> {
        let items = self.root.get("deck")?.as_array()?;
        let items = items.iter().filter_map(|item| serde_json::from_value::<DeckItem>(item.clone()).ok()).collect();
        let rows = self.root.get("rows").and_then(Value::as_u64).map_or(DEFAULT_ROWS, |r| r as usize);
        Some(Deck { rows: rows.clamp(1, MAX_ROWS), items })
    }

    pub fn set_deck(&mut self, deck: &Deck) {
        let items = deck.items.iter().filter_map(|item| serde_json::to_value(item).ok()).collect();
        self.root.insert("deck".into(), Value::Array(items));
        self.root.insert("rows".into(), Value::from(deck.rows.clamp(1, MAX_ROWS)));
    }

    /// The shell `!cmd` runs in, when one is picked; None tries PowerShell 7, then Windows PowerShell.
    pub fn shell(&self) -> Option<crate::shellcmd::Shell> {
        self.root.get("shell").and_then(Value::as_str).and_then(crate::shellcmd::Shell::parse)
    }

    /// Google's search suggestions under the matches. Off unless turned on, since it sends what is typed.
    pub fn suggestions(&self) -> bool {
        self.root.get("suggestions").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Suggestions show only when no app or Settings page matches.
    pub fn suggestions_when_no_match(&self) -> bool {
        self.root.get("suggestionsWhenNoMatch").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Currencies in conversions, with rates fetched once a day. Off unless turned on, since it
    /// goes online.
    pub fn currency_conversion(&self) -> bool {
        self.root.get("currencyConversion").and_then(Value::as_bool).unwrap_or(false)
    }

    /// The row that hands the text to the Settings app's own search. Off by default: the
    /// Settings pages Oryx finds itself cover most needs.
    pub fn settings_search_row(&self) -> bool {
        self.root.get("settingsSearchRow").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Lock, Sleep, Play/Pause and the other Windows buttons as search matches. On unless
    /// turned off.
    pub fn shortcuts(&self) -> bool {
        self.root.get("shortcuts").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Shortcut remaps, in the order written; incomplete ones too, for the settings page.
    pub fn remaps(&self) -> Vec<crate::remap::RemapEntry> {
        let entries = self.root.get("remaps").and_then(Value::as_array);
        let entries = entries.into_iter().flatten();
        entries.filter_map(|entry| serde_json::from_value(entry.clone()).ok()).collect()
    }

    pub fn set_remaps(&mut self, entries: &[crate::remap::RemapEntry]) {
        let entries = entries.iter().filter_map(|entry| serde_json::to_value(entry).ok()).collect();
        self.root.insert("remaps".into(), Value::Array(entries));
    }

    /// Programs added by their file for remaps to open, offered in every remap's app list.
    pub fn remap_programs(&self) -> Vec<String> {
        let programs = self.root.get("remapPrograms").and_then(Value::as_array);
        programs.map(|p| p.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default()
    }

    /// Adds a program to that list, once.
    pub fn add_remap_program(&mut self, path: &str) {
        let mut programs = self.remap_programs();
        if !programs.iter().any(|p| p.eq_ignore_ascii_case(path)) {
            programs.push(path.to_string());
        }
        self.root.insert("remapPrograms".into(), Value::Array(programs.into_iter().map(Value::String).collect()));
    }

    /// The remaps' on/off switch. On unless turned off.
    pub fn remaps_on(&self) -> bool {
        self.root.get("remapsOn").and_then(Value::as_bool).unwrap_or(true)
    }

    /// The remaps to run now: none when switched off.
    pub fn active_remaps(&self) -> Vec<crate::remap::RemapEntry> {
        if self.remaps_on() { self.remaps() } else { Vec::new() }
    }

    pub fn remap_table(&self) -> Vec<crate::remap::Remap> {
        crate::remap::table(&self.active_remaps())
    }

    /// The model server's address: llama-server's unless set, which Zed and other apps can use too.
    pub fn ai_server(&self) -> String {
        let text = self.root.get("aiServer").and_then(Value::as_str).unwrap_or("").trim();
        if text.is_empty() { crate::ai::DEFAULT_SERVER.to_string() } else { text.to_string() }
    }

    /// The model questions go to, by the server's name for it; None takes the one loaded or the first.
    pub fn ai_model(&self) -> Option<String> {
        let name = self.root.get("aiModel").and_then(Value::as_str)?.trim();
        (!name.is_empty()).then(|| name.to_string())
    }

    /// The folder models are downloaded to and served from, when one is picked.
    pub fn ai_models_dir(&self) -> Option<String> {
        let dir = self.root.get("aiModelsDir").and_then(Value::as_str)?.trim();
        (!dir.is_empty()).then(|| dir.to_string())
    }

    /// Whether Oryx starts llama-server when nothing answers at a local address. On unless turned off.
    pub fn ai_run_server(&self) -> bool {
        self.root.get("aiRunServer").and_then(Value::as_bool).unwrap_or(true)
    }

    /// When the model loads.
    pub fn ai_load(&self) -> AiLoad {
        self.choice()
    }

    /// The offline sources (ZIM files) in priority order, each on or off.
    pub fn sources(&self) -> Vec<crate::kiwix::Source> {
        let entries = self.root.get("sources").and_then(Value::as_array).into_iter().flatten();
        entries.filter_map(|entry| serde_json::from_value(entry.clone()).ok()).collect()
    }

    pub fn set_sources(&mut self, sources: &[crate::kiwix::Source]) {
        let entries = sources.iter().filter_map(|s| serde_json::to_value(s).ok()).collect();
        self.root.insert("sources".into(), Value::Array(entries));
    }

    /// The folder sources are downloaded to, when one is picked.
    pub fn sources_dir(&self) -> Option<String> {
        let dir = self.root.get("sourcesDir").and_then(Value::as_str)?.trim();
        (!dir.is_empty()).then(|| dir.to_string())
    }

    /// What shows under the launcher while a question is typed.
    pub fn ai_as_you_type(&self) -> AsYouType {
        self.choice()
    }

    /// Whether answers search the sources first and cite them. On unless turned off; it only
    /// matters once there are sources. Each Ask item can change it.
    pub fn ai_use_sources(&self) -> bool {
        self.root.get("aiUseSources").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether the model may answer from its own knowledge when the sources don't have it.
    /// On unless turned off ("Only answer from sources").
    pub fn ai_from_memory(&self) -> bool {
        self.root.get("aiFromMemory").and_then(Value::as_bool).unwrap_or(true)
    }

    /// How many words typed text needs before it's answered as you type: 2 unless set, 1 to 8.
    pub fn ai_min_words(&self) -> usize {
        self.root.get("aiMinWords").and_then(Value::as_u64).map_or(2, |n| n.clamp(1, 8) as usize)
    }

    pub fn set_ai_min_words(&mut self, words: usize) {
        self.root.insert("aiMinWords".into(), Value::from(words.clamp(1, 8) as u64));
    }

    /// How many models the server keeps loaded at once: 2 unless set, 1 to 4.
    pub fn ai_models_max(&self) -> u64 {
        self.root.get("aiModelsMax").and_then(Value::as_u64).map_or(2, |n| n.clamp(1, 4))
    }

    /// MiB of graphics memory kept free when a model loads, for the desktop and games: models
    /// used least lately are unloaded to keep it. 2048 unless set, 512 to 6144.
    pub fn ai_memory_margin(&self) -> u64 {
        self.root.get("aiMemoryMargin").and_then(Value::as_u64).map_or(2048, |n| n.clamp(512, 6144))
    }

    /// Minutes unused after which a model is put to sleep, giving back its memory: 15 unless
    /// set, 0 for never.
    pub fn ai_sleep_minutes(&self) -> u64 {
        self.root.get("aiSleepMinutes").and_then(Value::as_u64).map_or(15, |n| n.min(24 * 60))
    }

    /// A whole number setting as it's stored, if it is.
    pub fn number_of(&self, key: &str) -> Option<u64> {
        self.root.get(key).and_then(Value::as_u64)
    }

    pub fn set_number(&mut self, key: &str, value: u64) {
        self.root.insert(key.into(), Value::from(value));
    }

    /// Where each model runs, for those not on the graphics card.
    pub fn ai_places(&self) -> Vec<(String, crate::ai::Place)> {
        let Some(places) = self.root.get("aiPlaces").and_then(Value::as_object) else { return Vec::new() };
        let mut list: Vec<_> = places
            .iter()
            .filter_map(|(model, place)| Some((model.clone(), crate::ai::Place::parse(place.as_str()?))))
            .filter(|(_, place)| *place != crate::ai::Place::Card)
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list
    }

    /// Where every model runs, over each one's place.
    pub fn ai_gpus(&self) -> AiGpus {
        self.choice()
    }

    /// How much one other app must load the graphics card, in percent, for the card to count
    /// as busy, so answers go to the integrated graphics; 0 never does.
    pub fn ai_busy_load(&self) -> u64 {
        self.root.get("aiBusyLoad").and_then(Value::as_u64).unwrap_or(30).min(100)
    }

    pub fn ai_place(&self, model: &str) -> crate::ai::Place {
        self.ai_places().into_iter().find(|(m, _)| m == model).map(|(_, p)| p).unwrap_or_default()
    }

    pub fn set_ai_place(&mut self, model: &str, place: crate::ai::Place) {
        let places = self.root.entry("aiPlaces").or_insert_with(|| Value::Object(Default::default()));
        if !places.is_object() {
            *places = Value::Object(Default::default());
        }
        let places = places.as_object_mut().expect("an object");
        if place == crate::ai::Place::Card {
            places.remove(model);
        } else {
            places.insert(model.into(), Value::from(place.key()));
        }
    }

    /// The model that answers as you type, when it isn't the one picked for questions.
    pub fn ai_quick_model(&self) -> Option<String> {
        let name = self.root.get("aiQuickModel").and_then(Value::as_str)?.trim();
        (!name.is_empty()).then(|| name.to_string())
    }

    /// Whether asking another model the same thing passes on what the first one answered, for
    /// it to check and build on. On unless turned off.
    pub fn ai_pass_answer(&self) -> bool {
        self.root.get("aiPassAnswer").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether website items open in the answer popup first, unless an item says otherwise.
    /// Off unless turned on.
    pub fn page_popup(&self) -> bool {
        self.root.get("pagePopup").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Below how wide, in DIPs, the page popup asks sites for their phone pages; 0 never does.
    /// 560 unless set.
    pub fn mobile_below(&self) -> u64 {
        self.root.get("mobileBelow").and_then(Value::as_u64).map_or(560, |n| n.min(2000))
    }

    /// How long, in milliseconds, typing must pause before a website page in the popup loads
    /// the new text, so each key doesn't reload it. 300 unless set.
    pub fn page_delay(&self) -> u64 {
        self.root.get("pageDelay").and_then(Value::as_u64).map_or(PAGE_DELAY_MS, |n| n.min(MAX_WAIT_MS))
    }

    /// How long Tab waits on an assistant before it starts answering, in milliseconds, so
    /// passing through the deck doesn't run every model. 400 unless set. Website pages show at
    /// once: they're cheap to start and stop.
    pub fn ask_delay(&self) -> u64 {
        self.root.get("askDelay").and_then(Value::as_u64).map_or(400, |n| n.min(MAX_WAIT_MS))
    }

    /// The answer popup's height, dragged by its handle, in DIPs; 0 fits it to the text.
    /// How near the screen's bottom, in percent of the screen's height, dragging the answer's
    /// handle starts pushing the whole launcher up; 0 never does. About 2 cm on a 27" screen.
    pub fn push_zone(&self) -> u64 {
        self.root.get("pushZone").and_then(Value::as_u64).unwrap_or(6).min(30)
    }

    pub fn answer_height(&self) -> u64 {
        self.root.get("answerHeight").and_then(Value::as_u64).unwrap_or(0).min(4000)
    }

    /// Search by meaning's embedding model, which finds by what's meant rather than the words.
    pub fn meaning_model(&self) -> String {
        self.root
            .get("meaningModel")
            .and_then(Value::as_str)
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(crate::meaning::MODEL)
            .to_string()
    }

    /// Where the embedding model runs: the integrated graphics unless placed elsewhere.
    pub fn meaning_place(&self) -> crate::ai::Place {
        match self.root.get("meaningPlace").and_then(Value::as_str) {
            Some("gpu") => crate::ai::Place::Card,
            Some("cpu") => crate::ai::Place::Processor,
            _ => crate::ai::Place::Chip,
        }
    }

    /// Whether the passages from the offline sources are picked by meaning. On unless turned
    /// off; it works once the model is downloaded.
    pub fn meaning_sources(&self) -> bool {
        self.root.get("meaningSources").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether apps and Settings pages are found by meaning too. Off unless turned on.
    pub fn meaning_apps(&self) -> bool {
        self.root.get("meaningApps").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Whether answers as you type wait for text that matches no program. On unless turned off.
    pub fn ai_only_without_matches(&self) -> bool {
        self.root.get("aiOnlyWithoutMatches").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether an Ask item's chip names the model's version too ("Ask Alibaba Qwen 3.5"). On
    /// unless turned off.
    pub fn ai_show_version(&self) -> bool {
        self.root.get("aiShowVersion").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Whether the instruction goes with questions. On unless turned off.
    pub fn ai_instruction_on(&self) -> bool {
        self.root.get("aiInstructionOn").and_then(Value::as_bool).unwrap_or(true)
    }

    /// What the model is told before each question; the default unless written, and nothing
    /// when switched off.
    pub fn ai_instruction(&self) -> String {
        if !self.ai_instruction_on() {
            return String::new();
        }
        self.ai_instruction_text()
    }

    /// The instruction as written, or the default.
    pub fn ai_instruction_text(&self) -> String {
        let text = self.root.get("aiInstruction").and_then(Value::as_str).unwrap_or("");
        if text.trim().is_empty() { crate::ai::DEFAULT_INSTRUCTION.to_string() } else { text.to_string() }
    }

    /// The Amazon store domain the user picked, like "it"; None follows the Windows region.
    pub fn amazon(&self) -> Option<String> {
        let domain = self.root.get("amazon").and_then(Value::as_str)?.trim().trim_start_matches("amazon.");
        (!domain.is_empty()).then(|| domain.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oryx-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_what_other_editors_save() {
        let path = temp_dir("encodings").join("config.json");
        let text = r#"{"theme": "dark"}"#;
        let utf16 = |mark: [u8; 2], unit: fn(u16) -> [u8; 2]| {
            [mark.to_vec(), text.encode_utf16().flat_map(unit).collect()].concat()
        };
        let marked = [vec![0xEF, 0xBB, 0xBF], text.as_bytes().to_vec()].concat();
        let files = [text.into(), marked, utf16([0xFF, 0xFE], u16::to_le_bytes), utf16([0xFE, 0xFF], u16::to_be_bytes)];
        for bytes in files {
            fs::write(&path, bytes).unwrap();
            assert_eq!(Config::read(&path).unwrap().theme(), Theme::Dark);
        }
        fs::write(&path, r#"{"theme": "dark""#).unwrap();
        assert!(Config::read(&path).is_err(), "a slip in the file isn't no settings");
        assert_eq!(Config::read(&path.with_file_name("none.json")), Ok(Config::default()));
    }

    #[test]
    fn esc_does_nothing_where_nothing_would_close() {
        let now = |stay, closes, pinned, popup| EscNow::of(stay, closes, pinned, popup);
        use EscCloses::{All, Popup, Steps};
        use StayOpen::{Hotkey, Never};
        assert_eq!(now(Never, Steps, false, true), EscNow::ClosePopup);
        assert_eq!(now(Never, Steps, false, false), EscNow::Hide);
        assert_eq!(now(Never, Steps, true, true), EscNow::Hide, "a pinned item keeps its popup");
        assert_eq!(now(Never, All, false, true), EscNow::Hide);
        assert_eq!(now(Never, Popup, false, true), EscNow::ClosePopup);
        for (stay, closes, pinned, popup) in [
            (Never, Popup, false, false),
            (Never, Popup, true, true),
            (Hotkey, Steps, false, false),
            (Hotkey, All, true, true),
        ] {
            assert_eq!(now(stay, closes, pinned, popup), EscNow::Nothing, "{closes:?}: another app's Esc is its own");
        }
    }

    #[test]
    fn defaults_when_empty() {
        let config = Config::parse("{}").unwrap();
        assert_eq!(config.hotkey_text(HotkeyFor::Gpui), "Alt+Space");
        assert_eq!(config.hotkey_text(HotkeyFor::Rune), "Ctrl+Alt+Space");
        assert!(config.autostart());
        assert!(!config.suggestions() && !config.suggestions_when_no_match() && !config.settings_search_row());
        assert!(!config.currency_conversion());
        assert_eq!(config.shell(), None);
        assert_eq!(config.ai_server(), "http://127.0.0.1:8080");
        assert_eq!((config.ai_model(), config.ai_models_dir()), (None, None));
        assert!(config.ai_run_server());
        assert_eq!(config.ai_load(), AiLoad::Ask);
        assert_eq!(config.ai_instruction(), crate::ai::DEFAULT_INSTRUCTION);
    }

    #[test]
    fn page_delay_defaults_and_caps() {
        assert_eq!(Config::parse("{}").unwrap().page_delay(), PAGE_DELAY_MS);
        assert_eq!(Config::parse(r#"{"pageDelay": 1000}"#).unwrap().page_delay(), 1000);
        assert_eq!(Config::parse(r#"{"pageDelay": 99999}"#).unwrap().page_delay(), MAX_WAIT_MS);
    }

    #[test]
    fn the_tabs_old_gel_body_settings_are_the_engines_gel_body_group_until_saved_anew() {
        use engine::host::settings::S;
        let mut config = Config::parse(r#"{"gooSquash": 70, "gooSkinTight": 20, "gooStiffness": 900}"#).unwrap();
        let vals = config.engine_vals();
        assert_eq!(vals[S::GEL_SOFTNESS as usize], 70.0);
        assert!((vals[S::SKIN_TIGHT as usize] - 0.2).abs() < 1e-6, "Tightness is 0 to 1");
        assert_eq!(vals[S::GEL_STIFFNESS as usize], 400.0, "held to the group's range");
        config.set_engine("gel_softness", 10.0);
        assert_eq!(config.engine_vals()[S::GEL_SOFTNESS as usize], 10.0, "the saved one wins");
        config.reset_goo();
        assert_eq!(config.engine_vals(), Config::default().engine_vals());
    }

    #[test]
    fn a_saved_gravity_is_the_wave_speed_it_gave_until_wave_speed_is_saved() {
        // Olex 2026-12-18 (Oryx 303): the liquid went soft; his saved Gravity was dropped when
        // Wave speed replaced it.
        use engine::host::settings::S;
        let mut config = Config::parse(r#"{"engine": {"gravity": 0.0224, "depth": 1.5}}"#).unwrap();
        let wave = config.engine_vals()[S::WAVE as usize];
        assert!((wave - (9810.0f32 * 0.0224 * 1.5).sqrt()).abs() < 0.01, "{wave}");
        config.set_engine("wave", 30.0);
        assert_eq!(config.engine_vals()[S::WAVE as usize], 30.0, "the saved one wins");
    }

    #[test]
    fn a_saved_feature_size_goes_on_as_the_settings_it_became() {
        // Engine 0.54 split Feature size: Finger width and Pour width (in cells), and the sparkles' Size.
        let widths =
            |c: &Config| ["finger_width", "pour_width", "sparkle_size"].map(|n| c.engine_values().get(n).unwrap());
        let config = Config::parse(r#"{"engine": {"feature": 28.0, "detail": 2.0, "sparkle_size": 0.5}}"#).unwrap();
        assert_eq!(widths(&config), [14.0, 14.0, 1.0], "px, as saved before 0.53");
        let text = r#"{"engine": {"feature_cells": 14.0, "power": 5.0, "ultra_detail": 2.0, "sparkle_size": 0.5, "pour_width": 5.0}}"#;
        let mut config = Config::parse(text).unwrap();
        assert_eq!(widths(&config), [14.0, 5.0, 1.0], "cells, of Ultra's; the saved Pour width wins");
        // From then on each is a setting of its own.
        config.set_engine("ultra_detail", 0.8);
        assert_eq!(widths(&config), [14.0, 5.0, 1.0], "a new Cell size changes none of them");
        config.set_engine("sparkle_size", 0.7);
        assert_eq!(widths(&config), [14.0, 5.0, 0.7], "the saved one is what's shown");
        assert_eq!(config.saved_engine("feature_cells"), None);
    }

    #[test]
    fn ai_instruction_can_be_rewritten_or_switched_off() {
        let mut config = Config::parse(r#"{"aiInstruction": "Talk like a pirate.", "aiLoad": "nonsense"}"#).unwrap();
        assert_eq!(config.ai_instruction(), "Talk like a pirate.");
        assert_eq!(config.ai_load(), AiLoad::Ask);
        config.set_flag("aiInstructionOn", false);
        assert_eq!(config.ai_instruction(), "");
        assert_eq!(config.ai_instruction_text(), "Talk like a pirate.");
    }

    #[test]
    fn toggles_pins_in_order() {
        let mut config = Config::default();
        assert!(config.toggle_pin("a"));
        assert!(config.toggle_pin("b"));
        assert_eq!(config.pins(), ["a", "b"]);
        assert!(!config.toggle_pin("a"));
        assert_eq!(config.pins(), ["b"]);
    }

    #[test]
    fn deck_round_trips_and_clamps_rows() {
        let mut config = Config::parse(r#"{"rows": 9, "amazon": "amazon.it"}"#).unwrap();
        assert_eq!(config.deck(), None);
        assert_eq!(config.amazon().as_deref(), Some("it"));
        let deck = crate::deck::default_deck(|_| None);
        config.set_deck(&deck);
        let back = config.deck().unwrap();
        assert_eq!(back.items, deck.items);
        assert_eq!(back.rows, 2);
        let wide = Config::parse(r#"{"rows": 9, "deck": [{"kind": "app", "label": "A"}, 5]}"#).unwrap();
        let wide = wide.deck().unwrap();
        assert_eq!((wide.rows, wide.items.len()), (6, 1));
    }

    #[test]
    fn remaps_round_trip_and_switch_off() {
        use crate::remap::RemapEntry;
        let mut config = Config::default();
        assert!(config.remaps().is_empty() && config.remap_table().is_empty());
        let entries = vec![
            RemapEntry { from: "Alt+J".into(), to: "Down".into(), ..Default::default() },
            RemapEntry { from: "Alt+K".into(), ..Default::default() },
        ];
        config.set_remaps(&entries);
        assert_eq!(config.remaps(), entries);
        assert_eq!(config.remap_table().len(), 1);
        config.set_flag("remapsOn", false);
        assert!(config.remap_table().is_empty());
    }

    #[test]
    fn falls_back_to_the_default_hotkey_when_unparsable() {
        let config = Config::parse(r#"{"hotkey": "Nonsense", "runeHotkey": "Nonsense"}"#).unwrap();
        assert_eq!(config.hotkey_text(HotkeyFor::Gpui), "Nonsense");
        assert_eq!(config.hotkey(HotkeyFor::Gpui).to_string(), "Alt+Space");
        assert_eq!(config.hotkey(HotkeyFor::Rune).to_string(), "Ctrl+Alt+Space");
    }

    #[test]
    fn each_oryx_keeps_its_own_hotkey() {
        let mut config = Config::parse("{}").unwrap();
        config.set_hotkey_text(HotkeyFor::Rune, "Alt+Shift+K");
        assert_eq!(config.hotkey_text(HotkeyFor::Rune), "Alt+Shift+K");
        assert_eq!(config.hotkey_text(HotkeyFor::Gpui), "Alt+Space");
    }

    #[test]
    fn keeps_unknown_fields() {
        let dir = temp_dir("unknown");
        let path = dir.join("config.json");
        fs::write(&path, r#"{"future": {"a": [1, 2]}, "autostart": true}"#).unwrap();
        let mut loaded = Config::load(&path);
        assert!(loaded.error.is_none());
        loaded.config.set_autostart(false);
        loaded.config.save(&path).unwrap();
        let saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["future"]["a"][1], 2);
        assert_eq!(saved["autostart"], false);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn survives_a_broken_file() {
        let dir = temp_dir("broken");
        let path = dir.join("config.json");
        fs::write(&path, "{ not json").unwrap();
        let loaded = Config::load(&path);
        assert!(loaded.error.is_some());
        assert_eq!(loaded.config, Config::default());
        let copy = loaded.broken_copy.unwrap();
        assert_eq!(fs::read_to_string(copy).unwrap(), "{ not json");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let dir = temp_dir("missing");
        let loaded = Config::load(&dir.join("config.json"));
        assert!(loaded.error.is_none() && loaded.broken_copy.is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keeps_sources_in_order() {
        let mut config = Config::default();
        assert!(config.sources().is_empty());
        assert!(config.ai_from_memory());
        assert!(config.ai_use_sources());
        assert_eq!(config.ai_as_you_type(), AsYouType::Answer);
        assert_eq!(config.ai_min_words(), 2);
        config.set_ai_min_words(30);
        assert_eq!(config.ai_min_words(), 8);
        assert_eq!((config.ai_models_max(), config.ai_memory_margin(), config.ai_sleep_minutes()), (2, 2048, 15));
        config.set_ai_place("b/Two", crate::ai::Place::Processor);
        config.set_ai_place("a/One", crate::ai::Place::Chip);
        assert_eq!(config.ai_place("a/One"), crate::ai::Place::Chip);
        config.set_ai_place("b/Two", crate::ai::Place::Card);
        assert_eq!(config.ai_places(), [("a/One".to_string(), crate::ai::Place::Chip)]);
        assert!(config.ai_pass_answer());
        let sources = vec![
            crate::kiwix::Source { file: r"D:\kiwix\a.zim".into(), on: true, url: "https://x/a.zim".into(), size: 5 },
            crate::kiwix::Source { file: r"D:\kiwix\b.zim".into(), on: false, url: String::new(), size: 0 },
        ];
        config.set_sources(&sources);
        assert_eq!(config.sources(), sources);
    }
}
