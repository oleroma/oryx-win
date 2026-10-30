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

#[cfg(test)]
mod tests {
    use super::*;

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
