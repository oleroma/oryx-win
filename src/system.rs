//! System items: buttons Windows has, named in the item's template.

/// The start of what shortcut search entries open.
pub const SHORTCUT_PREFIX: &str = "oryx:shortcut:";

/// One system action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemAction {
    Lock,
    Sleep,
    ShowDesktop,
    TaskView,
    ActionCenter,
    Notifications,
    VolumeUp,
    VolumeDown,
    Mute,
    PlayPause,
    NextTrack,
    PreviousTrack,
}

impl SystemAction {
    pub const ALL: [SystemAction; 12] = [
        SystemAction::Lock,
        SystemAction::Sleep,
        SystemAction::ShowDesktop,
        SystemAction::TaskView,
        SystemAction::ActionCenter,
        SystemAction::Notifications,
        SystemAction::VolumeUp,
        SystemAction::VolumeDown,
        SystemAction::Mute,
        SystemAction::PlayPause,
        SystemAction::NextTrack,
        SystemAction::PreviousTrack,
    ];

    /// The name kept in the item's template.
    pub fn name(self) -> &'static str {
        match self {
            SystemAction::Lock => "lock",
            SystemAction::Sleep => "sleep",
            SystemAction::ShowDesktop => "desktop",
            SystemAction::TaskView => "taskview",
            SystemAction::ActionCenter => "quicksettings",
            SystemAction::Notifications => "notifications",
            SystemAction::VolumeUp => "volumeup",
            SystemAction::VolumeDown => "volumedown",
            SystemAction::Mute => "mute",
            SystemAction::PlayPause => "playpause",
            SystemAction::NextTrack => "next",
            SystemAction::PreviousTrack => "previous",
        }
    }

    /// The name search shows.
    pub fn label(self) -> &'static str {
        match self {
            SystemAction::Lock => "Lock",
            SystemAction::Sleep => "Sleep",
            SystemAction::ShowDesktop => "Show desktop",
            SystemAction::TaskView => "Task View",
            SystemAction::ActionCenter => "Quick settings",
            SystemAction::Notifications => "Notification center",
            SystemAction::VolumeUp => "Volume up",
            SystemAction::VolumeDown => "Volume down",
            SystemAction::Mute => "Mute",
            SystemAction::PlayPause => "Play/Pause",
            SystemAction::NextTrack => "Next track",
            SystemAction::PreviousTrack => "Previous track",
        }
    }

    /// What a search entry for this action opens; the launcher runs it itself.
    pub fn open(self) -> String {
        format!("{SHORTCUT_PREFIX}{}", self.name())
    }

    /// The action a search entry opens, if it is one.
    pub fn from_open(open: &str) -> Option<SystemAction> {
        SystemAction::parse(open.strip_prefix(SHORTCUT_PREFIX)?)
    }

    /// Reads a template loosely: case, spaces, dashes and a few other words don't matter.
    pub fn parse(template: &str) -> Option<SystemAction> {
        let key: String =
            template.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let alias = match key.as_str() {
            "showdesktop" | "home" => "desktop",
            "actioncenter" | "controlcenter" => "quicksettings",
            "notificationcenter" => "notifications",
            "play" | "pause" | "media" => "playpause",
            "nexttrack" | "skip" => "next",
            "previoustrack" | "prev" | "back" => "previous",
            "volup" => "volumeup",
            "voldown" => "volumedown",
            "recents" | "tasks" => "taskview",
            other => other,
        };
        SystemAction::ALL.into_iter().find(|a| a.name() == alias)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_entries_round_trip() {
        for action in SystemAction::ALL {
            assert_eq!(SystemAction::from_open(&action.open()), Some(action));
        }
        assert_eq!(SystemAction::from_open("ms-settings:"), None);
    }

    #[test]
    fn parses_names_and_android_words() {
        assert_eq!(SystemAction::parse("Lock"), Some(SystemAction::Lock));
        assert_eq!(SystemAction::parse("show desktop"), Some(SystemAction::ShowDesktop));
        assert_eq!(SystemAction::parse("home"), Some(SystemAction::ShowDesktop));
        assert_eq!(SystemAction::parse("volume-up"), Some(SystemAction::VolumeUp));
        assert_eq!(SystemAction::parse("recents"), Some(SystemAction::TaskView));
        assert_eq!(SystemAction::parse("flashlight"), None);
        for action in SystemAction::ALL {
            assert_eq!(SystemAction::parse(action.name()), Some(action));
        }
    }
}
