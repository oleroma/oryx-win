//! Windows Settings pages and Control Panel tools that search can find. Pages that only exist
//! on Windows 11 carry the first build that has them, so Windows 10 doesn't list dead links.

/// One Settings page or tool.
#[derive(Clone, Copy, Debug)]
pub struct SettingPage {
    pub name: &'static str,
    /// What the shell opens: an `ms-settings:` link, a `.msc`/`.cpl` file or a `shell:::` folder.
    pub open: &'static str,
    /// The first Windows build that has it; 0 for all supported builds.
    pub since: u32,
}

/// Windows 11's first build.
const W11: u32 = 22000;

const fn page(name: &'static str, open: &'static str) -> SettingPage {
    SettingPage { name, open, since: 0 }
}

const fn page11(name: &'static str, open: &'static str) -> SettingPage {
    SettingPage { name, open, since: W11 }
}

/// What Oryx's own settings entry opens; the launcher handles it itself.
pub const ORYX_SETTINGS: &str = "oryx:settings";

pub const PAGES: &[SettingPage] = &[
    page("Oryx settings", ORYX_SETTINGS),
    page("Settings", "ms-settings:"),
    // System
    page("Display", "ms-settings:display"),
    page("Night light", "ms-settings:nightlight"),
    page("Scale and layout", "ms-settings:display"),
    page("Graphics settings", "ms-settings:display-advancedgraphics"),
    page("Sound", "ms-settings:sound"),
    page("Sound devices", "ms-settings:sound-devices"),
    page("Volume mixer", "ms-settings:apps-volume"),
    page("Notifications", "ms-settings:notifications"),
    page("Focus assist", "ms-settings:quiethours"),
    page("Power and sleep", "ms-settings:powersleep"),
    page("Battery saver", "ms-settings:batterysaver"),
    page("Battery usage", "ms-settings:batterysaver-usagedetails"),
    page("Storage", "ms-settings:storagesense"),
    page("Storage Sense", "ms-settings:storagepolicies"),
    page("Multitasking", "ms-settings:multitasking"),
    page("Nearby sharing", "ms-settings:crossdevice"),
    page("Projecting to this PC", "ms-settings:project"),
    page("Remote Desktop", "ms-settings:remotedesktop"),
    page("Clipboard", "ms-settings:clipboard"),
    page("About this PC", "ms-settings:about"),
    page("Rename this PC", "ms-settings:about"),
    page("Activation", "ms-settings:activation"),
    page("Troubleshoot", "ms-settings:troubleshoot"),
    page("Recovery", "ms-settings:recovery"),
    page11("System components", "ms-settings:appsfeatures-app"),
    page("Optional features", "ms-settings:optionalfeatures"),
    page("For developers", "ms-settings:developers"),
    // Devices
    page("Bluetooth", "ms-settings:bluetooth"),
    page("Bluetooth and devices", "ms-settings:connecteddevices"),
    page("Printers and scanners", "ms-settings:printers"),
    page("Mouse", "ms-settings:mousetouchpad"),
    page("Touchpad", "ms-settings:devices-touchpad"),
    page("Pen and Windows Ink", "ms-settings:pen"),
    page("AutoPlay", "ms-settings:autoplay"),
    page("USB", "ms-settings:usb"),
    page("Typing", "ms-settings:typing"),
    page("Camera", "ms-settings:camera"),
    page("Phone Link", "ms-settings:mobile-devices"),
    // Network
    page("Network and internet", "ms-settings:network"),
    page("Network status", "ms-settings:network-status"),
    page("Wi-Fi", "ms-settings:network-wifi"),
    page("Known Wi-Fi networks", "ms-settings:network-wifisettings"),
    page("Ethernet", "ms-settings:network-ethernet"),
    page("VPN", "ms-settings:network-vpn"),
    page("Mobile hotspot", "ms-settings:network-mobilehotspot"),
    page("Airplane mode", "ms-settings:network-airplanemode"),
    page("Proxy", "ms-settings:network-proxy"),
    page("Data usage", "ms-settings:datausage"),
    page("Dial-up", "ms-settings:network-dialup"),
    page11("Advanced network settings", "ms-settings:network-advancedsettings"),
    // Personalization
    page("Personalization", "ms-settings:personalization"),
    page("Background", "ms-settings:personalization-background"),
    page("Wallpaper", "ms-settings:personalization-background"),
    page("Colors", "ms-settings:colors"),
    page("Dark mode", "ms-settings:colors"),
    page("Themes", "ms-settings:themes"),
    page("Lock screen", "ms-settings:lockscreen"),
    page("Start menu settings", "ms-settings:personalization-start"),
    page("Taskbar", "ms-settings:taskbar"),
    page("Fonts", "ms-settings:fonts"),
    page11("Dynamic Lighting", "ms-settings:personalization-lighting"),
    page11("Text input", "ms-settings:personalization-textinput"),
    // Apps
    page("Installed apps", "ms-settings:appsfeatures"),
    page("Uninstall apps", "ms-settings:appsfeatures"),
    page("Default apps", "ms-settings:defaultapps"),
    page("Startup apps", "ms-settings:startupapps"),
    page("Offline maps", "ms-settings:maps"),
    page("Apps for websites", "ms-settings:appsforwebsites"),
    page("Video playback", "ms-settings:videoplayback"),
    page11("Advanced app settings", "ms-settings:advanced-apps"),
    // Accounts
    page("Your info", "ms-settings:yourinfo"),
    page("Email and accounts", "ms-settings:emailandaccounts"),
    page("Sign-in options", "ms-settings:signinoptions"),
    page("Windows Hello", "ms-settings:signinoptions"),
    page("Password", "ms-settings:signinoptions"),
    page("Family and other users", "ms-settings:otherusers"),
    page("Access work or school", "ms-settings:workplace"),
    page("Windows backup", "ms-settings:backup"),
    // Time and language
    page("Date and time", "ms-settings:dateandtime"),
    page("Time zone", "ms-settings:dateandtime"),
    page("Language", "ms-settings:regionlanguage"),
    page("Region", "ms-settings:regionformatting"),
    page("Keyboard layout", "ms-settings:keyboard"),
    page("Speech", "ms-settings:speech"),
    // Gaming
    page("Game Bar", "ms-settings:gaming-gamebar"),
    page("Captures", "ms-settings:gaming-gamedvr"),
    page("Game Mode", "ms-settings:gaming-gamemode"),
    // Accessibility
    page("Accessibility", "ms-settings:easeofaccess"),
    page("Text size", "ms-settings:easeofaccess-display"),
    page("Mouse pointer", "ms-settings:easeofaccess-mousepointer"),
    page("Text cursor", "ms-settings:easeofaccess-cursor"),
    page("Magnifier", "ms-settings:easeofaccess-magnifier"),
    page("Color filters", "ms-settings:easeofaccess-colorfilter"),
    page("Contrast themes", "ms-settings:easeofaccess-highcontrast"),
    page("Narrator", "ms-settings:easeofaccess-narrator"),
    page("Captions", "ms-settings:easeofaccess-closedcaptioning"),
    page("Keyboard accessibility", "ms-settings:easeofaccess-keyboard"),
    page("Visual effects", "ms-settings:easeofaccess-visualeffects"),
    // Privacy and security
    page("Privacy and security", "ms-settings:privacy"),
    page("Windows Security", "windowsdefender:"),
    page("Find my device", "ms-settings:findmydevice"),
    page("Location", "ms-settings:privacy-location"),
    page("Camera permissions", "ms-settings:privacy-webcam"),
    page("Microphone permissions", "ms-settings:privacy-microphone"),
    page("App permissions", "ms-settings:privacy"),
    page("Diagnostics and feedback", "ms-settings:privacy-feedback"),
    page("Activity history", "ms-settings:privacy-activityhistory"),
    page("Search permissions", "ms-settings:search-permissions"),
    // Windows Update
    page("Windows Update", "ms-settings:windowsupdate"),
    page("Check for updates", "ms-settings:windowsupdate-action"),
    page("Update history", "ms-settings:windowsupdate-history"),
    page("Advanced update options", "ms-settings:windowsupdate-options"),
    page("Delivery Optimization", "ms-settings:delivery-optimization"),
    page("Windows Insider Program", "ms-settings:windowsinsider"),
    // Control Panel and tools
    page("Control Panel", "shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}"),
    page("Device Manager", "devmgmt.msc"),
    page("Disk Management", "diskmgmt.msc"),
    page("Computer Management", "compmgmt.msc"),
    page("Services", "services.msc"),
    page("Event Viewer", "eventvwr.msc"),
    page("Task Scheduler", "taskschd.msc"),
    page("Programs and Features", "appwiz.cpl"),
    page("Network Connections", "ncpa.cpl"),
    page("Sound Control Panel", "mmsys.cpl"),
    page("Power Options", "powercfg.cpl"),
    page("System Properties", "sysdm.cpl"),
    page("Environment variables", "sysdm.cpl"),
    page("Mouse Properties", "main.cpl"),
    page("Internet Options", "inetcpl.cpl"),
    page("Windows Defender Firewall", "firewall.cpl"),
    page("Date and Time Control Panel", "timedate.cpl"),
    page("Region Control Panel", "intl.cpl"),
    page("Devices and Printers", "shell:::{A8A91A66-3A7D-4424-8D24-04E180695C7A}"),
    page("Credential Manager", "shell:::{1206F5F1-0569-412C-8FEC-3204630DFB70}"),
    page("User Accounts", "netplwiz"),
    page("Fonts folder", "shell:fonts"),
    page("Startup folder", "shell:startup"),
];

/// The pages that exist on Windows `build`.
pub fn pages_for(build: u32) -> impl Iterator<Item = &'static SettingPage> {
    PAGES.iter().filter(move |p| build >= p.since)
}

/// What a page is for, in the words people search with, for search by meaning: "Display" is
/// where the screen resolution is. Empty for pages whose name says it all.
pub fn hints(name: &str) -> &'static str {
    HINTS.iter().find(|(page, _)| *page == name).map_or("", |(_, hint)| hint)
}

/// Each page's hint for `hints`, by its name.
const HINTS: &[(&str, &str)] = &[
    ("Display", "screen resolution, brightness, orientation, refresh rate, HDR, multiple monitors, second screen"),
    ("Night light", "blue light, warm screen colours at night, eye strain"),
    ("Scale and layout", "make text and apps bigger or smaller, zoom, DPI scaling, screen resolution"),
    (
        "Graphics settings",
        "GPU preference per app, high performance graphics card, hardware-accelerated GPU scheduling",
    ),
    ("Sound", "volume, speakers, headphones, microphone, audio output and input"),
    ("Sound devices", "enable or disable audio devices, speakers, microphones"),
    ("Volume mixer", "volume per app, app sound levels"),
    ("Notifications", "alerts, banners, notification sounds, do not disturb"),
    ("Focus assist", "do not disturb, quiet hours, focus sessions"),
    ("Power and sleep", "screen timeout, sleep after, turn off display, power mode"),
    ("Battery saver", "save battery, low power mode"),
    ("Battery usage", "which apps use battery"),
    ("Storage", "disk space, free up space, drive full, delete temporary files"),
    ("Storage Sense", "clean up files automatically, empty recycle bin"),
    ("Multitasking", "snap windows, virtual desktops, Alt+Tab, window layouts"),
    ("Nearby sharing", "share files with nearby PCs"),
    ("Projecting to this PC", "wireless display, cast to this PC, Miracast"),
    ("Remote Desktop", "remote access, connect to this PC from another"),
    ("Clipboard", "clipboard history, copy paste, Win+V"),
    ("About this PC", "computer specs, processor, RAM, Windows version, device name"),
    ("Rename this PC", "change computer name"),
    ("Activation", "Windows product key, license"),
    ("Troubleshoot", "fix problems, troubleshooters"),
    ("Recovery", "reset this PC, reinstall Windows, go back, advanced startup"),
    ("Optional features", "add Windows features"),
    ("For developers", "developer mode, file explorer options, show file extensions"),
    ("Bluetooth", "pair headphones, connect devices wirelessly"),
    ("Bluetooth and devices", "pair headphones, mouse, keyboard, connected devices"),
    ("Printers and scanners", "add a printer, print, scan"),
    ("Mouse", "pointer speed, scrolling, mouse buttons, primary button"),
    ("Touchpad", "trackpad gestures, tap to click, scrolling"),
    ("Typing", "autocorrect, spelling, touch keyboard, text suggestions"),
    ("Camera", "webcam settings"),
    ("Network and internet", "internet connection, Wi-Fi, ethernet, network"),
    ("Wi-Fi", "wireless network, connect to wifi"),
    ("Known Wi-Fi networks", "saved wifi networks, forget a network"),
    ("VPN", "virtual private network, add VPN connection"),
    ("Mobile hotspot", "share internet connection, tethering"),
    ("Proxy", "proxy server settings"),
    ("Personalization", "wallpaper, colours, themes, look of Windows"),
    ("Background", "wallpaper, desktop picture, slideshow"),
    ("Wallpaper", "desktop background picture"),
    ("Colors", "accent colour, dark or light mode, transparency"),
    ("Dark mode", "dark theme, light mode, app mode"),
    ("Themes", "change theme, desktop icons, mouse cursor, sounds"),
    ("Lock screen", "lock screen picture, screen saver, sign-in screen"),
    ("Start menu settings", "Start menu layout, recent apps, pinned"),
    ("Taskbar", "taskbar icons, alignment, hide taskbar, system tray"),
    ("Fonts", "install fonts, typefaces"),
    ("Installed apps", "uninstall programs, remove apps, app list"),
    ("Uninstall apps", "remove programs, uninstall software"),
    ("Default apps", "default browser, open files with, file associations"),
    ("Startup apps", "programs that start with Windows, autostart"),
    ("Your info", "Microsoft account, profile picture"),
    ("Email and accounts", "add email account, Microsoft account"),
    ("Sign-in options", "PIN, password, fingerprint, face, Windows Hello, change password"),
    ("Windows Hello", "face recognition, fingerprint sign in"),
    ("Password", "change password"),
    ("Family and other users", "add a user, other accounts, family"),
    ("Date and time", "set time, change clock, time zone, sync time"),
    ("Time zone", "change time zone"),
    ("Language", "display language, add a language, keyboard language"),
    ("Region", "country, date format, number format"),
    ("Keyboard layout", "input language, change keyboard, switch layout"),
    ("Speech", "voice typing, speech recognition"),
    ("Game Bar", "Xbox game bar, screen recording, Win+G"),
    ("Captures", "screen recording, game clips, screenshots"),
    ("Game Mode", "gaming performance"),
    ("Accessibility", "ease of access, vision, hearing"),
    ("Text size", "make text bigger, font size"),
    ("Mouse pointer", "cursor size and colour"),
    ("Magnifier", "zoom in on the screen"),
    ("Color filters", "colour blindness, grayscale"),
    ("Contrast themes", "high contrast"),
    ("Narrator", "screen reader, read aloud"),
    ("Captions", "subtitles, live captions"),
    ("Visual effects", "animations, transparency, scrollbars"),
    ("Privacy and security", "permissions, tracking"),
    ("Windows Security", "antivirus, virus scan, firewall, defender"),
    ("Find my device", "locate lost laptop"),
    ("Location", "GPS, location services"),
    ("Camera permissions", "which apps can use the webcam"),
    ("Microphone permissions", "which apps can use the microphone"),
    ("Windows Update", "update Windows, install updates, patches"),
    ("Check for updates", "update Windows now"),
    ("Update history", "installed updates, uninstall an update"),
    ("Control Panel", "classic settings"),
    ("Device Manager", "drivers, hardware, update driver"),
    ("Disk Management", "partitions, format drive, drive letters"),
    ("Services", "Windows services, start or stop a service"),
    ("Event Viewer", "system logs, errors, crashes"),
    ("Task Scheduler", "scheduled tasks, run automatically"),
    ("Programs and Features", "uninstall programs, classic"),
    ("Network Connections", "network adapters, change adapter options"),
    ("Power Options", "power plan, high performance, what the power button does"),
    ("System Properties", "advanced system settings, performance, virtual memory, computer name"),
    ("Environment variables", "PATH, system variables"),
    ("Internet Options", "proxy, browser settings, certificates"),
    ("Windows Defender Firewall", "allow app through firewall, ports"),
    ("Credential Manager", "saved passwords, Windows credentials"),
    ("User Accounts", "change account type, administrator"),
    ("Startup folder", "programs that start at login"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_name_real_pages_once() {
        for (i, (name, hint)) in HINTS.iter().enumerate() {
            assert!(PAGES.iter().any(|p| p.name == *name), "{name} has a hint but no page");
            assert!(!hint.is_empty(), "{name}'s hint is empty");
            assert!(HINTS[..i].iter().all(|(other, _)| other != name), "{name} has two hints");
        }
    }

    #[test]
    fn hints_find_a_page_by_name() {
        assert!(hints("Display").contains("screen resolution"));
        assert!(hints("Startup folder").contains("start at login"));
        assert_eq!(hints("No such page"), "");
    }

    #[test]
    fn windows_10_skips_windows_11_pages() {
        let w10 = pages_for(19045).count();
        let w11 = pages_for(26100).count();
        assert!(w11 > w10);
        assert!(pages_for(19045).all(|p| p.since == 0));
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<&str> = PAGES.iter().map(|p| p.name).collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before);
    }
}
