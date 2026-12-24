//! Settings that are one of a few choices, each kept in the config file as its text.

/// A setting picked from a few choices. The default is stored as no text at all, and text
/// this version doesn't know reads as the default.
pub trait Choice: Copy + Default + PartialEq + 'static {
    /// The setting's name in the config file.
    const NAME: &'static str;
    const ALL: &'static [Self];

    /// The choice's text, as the config file and the settings pages name it.
    fn key(self) -> &'static str;

    fn parse(text: &str) -> Self {
        Self::ALL.iter().copied().find(|choice| choice.key() == text).unwrap_or_default()
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Reads and writes a choice as its text, for serde's `with`.
pub mod as_text {
    use super::Choice;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<C: Choice, S: Serializer>(choice: &C, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(choice.key())
    }

    pub fn deserialize<'de, C: Choice, D: Deserializer<'de>>(deserializer: D) -> Result<C, D::Error> {
        Ok(C::parse(&String::deserialize(deserializer)?))
    }
}

/// Light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    /// Follows Windows.
    #[default]
    System,
    Light,
    Dark,
}

impl Choice for Theme {
    const NAME: &'static str = "theme";
    const ALL: &'static [Self] = &[Theme::System, Theme::Light, Theme::Dark];

    fn key(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }
}

/// Whether the launcher stays open when another window is clicked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StayOpen {
    /// It closes.
    #[default]
    Never,
    /// It stays when the click is on another display.
    OtherDisplay,
    /// It stays until Esc.
    Always,
    /// It stays until the hotkey: Esc closes only the popup.
    Hotkey,
}

impl Choice for StayOpen {
    const NAME: &'static str = "stayOpen";
    const ALL: &'static [Self] = &[StayOpen::Never, StayOpen::OtherDisplay, StayOpen::Always, StayOpen::Hotkey];

    fn key(self) -> &'static str {
        match self {
            StayOpen::Never => "",
            StayOpen::OtherDisplay => "display",
            StayOpen::Always => "always",
            StayOpen::Hotkey => "hotkey",
        }
    }
}

/// Which display the launcher opens on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShowOn {
    /// The one with the cursor.
    #[default]
    Cursor,
    /// Windows' main display.
    Main,
    /// The one with the window in use.
    Window,
}

impl Choice for ShowOn {
    const NAME: &'static str = "showOn";
    const ALL: &'static [Self] = &[ShowOn::Cursor, ShowOn::Main, ShowOn::Window];

    fn key(self) -> &'static str {
        match self {
            ShowOn::Cursor => "",
            ShowOn::Main => "main",
            ShowOn::Window => "window",
        }
    }
}

/// What tapping the hotkey quickly a few times does, its modifier held (Alt, tapping Space
/// for Alt+Space).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpaceTaps {
    /// Opens Settings.
    #[default]
    Settings,
    Off,
}

impl Choice for SpaceTaps {
    const NAME: &'static str = "spaceTaps";
    const ALL: &'static [Self] = &[SpaceTaps::Settings, SpaceTaps::Off];

    fn key(self) -> &'static str {
        match self {
            SpaceTaps::Settings => "settings",
            SpaceTaps::Off => "off",
        }
    }
}

/// What one press of Esc closes while the launcher shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EscCloses {
    /// The popup (a page, a card, an answer) first; with none, the launcher.
    #[default]
    Steps,
    /// The popup and the launcher together.
    All,
    /// Only the popup: the launcher stays until the hotkey or a click elsewhere.
    Popup,
}

impl Choice for EscCloses {
    const NAME: &'static str = "escCloses";
    const ALL: &'static [Self] = &[EscCloses::Steps, EscCloses::All, EscCloses::Popup];

    fn key(self) -> &'static str {
        match self {
            EscCloses::Steps => "steps",
            EscCloses::All => "all",
            EscCloses::Popup => "popup",
        }
    }
}

/// What a press of Esc does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscNow {
    Nothing,
    ClosePopup,
    Hide,
}

impl EscNow {
    /// What Esc does with the launcher kept open as `stay` says, closing `closes`, while its item
    /// is `pinned` or not and a `popup` shows or not. A pinned item keeps its popup.
    pub fn of(stay: StayOpen, closes: EscCloses, pinned: bool, popup: bool) -> EscNow {
        // Closing only on the hotkey, Esc closes only the popup.
        let closes = if stay == StayOpen::Hotkey { EscCloses::Popup } else { closes };
        match closes {
            EscCloses::Steps | EscCloses::Popup if popup && !pinned => EscNow::ClosePopup,
            EscCloses::Steps | EscCloses::All => EscNow::Hide,
            EscCloses::Popup => EscNow::Nothing,
        }
    }
}

/// What double-clicking the tray icon opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrayDoubleClick {
    #[default]
    Settings,
    Launcher,
}

impl Choice for TrayDoubleClick {
    const NAME: &'static str = "trayDoubleClick";
    const ALL: &'static [Self] = &[TrayDoubleClick::Settings, TrayDoubleClick::Launcher];

    fn key(self) -> &'static str {
        match self {
            TrayDoubleClick::Settings => "settings",
            TrayDoubleClick::Launcher => "launcher",
        }
    }
}

/// When the model loads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiLoad {
    /// With the first question.
    #[default]
    Ask,
    /// When the launcher opens.
    Show,
    /// When Oryx starts.
    Start,
}

impl Choice for AiLoad {
    const NAME: &'static str = "aiLoad";
    const ALL: &'static [Self] = &[AiLoad::Ask, AiLoad::Show, AiLoad::Start];

    fn key(self) -> &'static str {
        match self {
            AiLoad::Ask => "ask",
            AiLoad::Show => "show",
            AiLoad::Start => "start",
        }
    }
}

/// What shows under the launcher while a question is typed. The old "memory" reads as Answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AsYouType {
    /// A short answer from the model.
    #[default]
    Answer,
    /// Passages from the sources, then a short answer only from them.
    Cited,
    /// Passages only.
    Sources,
    Off,
}

impl AsYouType {
    /// Whether the model answers, so it has to be loaded.
    pub fn answers(self) -> bool {
        match self {
            AsYouType::Answer | AsYouType::Cited => true,
            AsYouType::Sources | AsYouType::Off => false,
        }
    }
}

impl Choice for AsYouType {
    const NAME: &'static str = "aiAsYouType";
    const ALL: &'static [Self] = &[AsYouType::Answer, AsYouType::Cited, AsYouType::Sources, AsYouType::Off];

    fn key(self) -> &'static str {
        match self {
            AsYouType::Answer => "answer",
            AsYouType::Cited => "cited",
            AsYouType::Sources => "sources",
            AsYouType::Off => "off",
        }
    }
}

/// Where every model runs, over each one's own place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiGpus {
    /// Each where it's placed.
    #[default]
    Placed,
    /// All on the graphics card; the processor's stay.
    Card,
    /// All on the integrated graphics, so the card stays free.
    Chip,
}

impl Choice for AiGpus {
    const NAME: &'static str = "aiGpus";
    const ALL: &'static [Self] = &[AiGpus::Placed, AiGpus::Card, AiGpus::Chip];

    fn key(self) -> &'static str {
        match self {
            AiGpus::Placed => "",
            AiGpus::Card => "gpu",
            AiGpus::Chip => "igpu",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trips<C: Choice + std::fmt::Debug>() {
        for &choice in C::ALL {
            assert_eq!(C::parse(choice.key()), choice, "{}", C::NAME);
        }
        assert_eq!(C::parse("nonsense"), C::default(), "{}", C::NAME);
    }

    #[test]
    fn every_choice_reads_back_from_its_text() {
        round_trips::<Theme>();
        round_trips::<StayOpen>();
        round_trips::<ShowOn>();
        round_trips::<SpaceTaps>();
        round_trips::<EscCloses>();
        round_trips::<TrayDoubleClick>();
        round_trips::<AiLoad>();
        round_trips::<AsYouType>();
        round_trips::<AiGpus>();
    }

    #[test]
    fn old_texts_read_as_before() {
        assert_eq!(AsYouType::parse("memory"), AsYouType::Answer);
        assert_eq!(StayOpen::parse("display"), StayOpen::OtherDisplay);
        assert_eq!(AiGpus::parse("igpu"), AiGpus::Chip);
    }
}
