//! `!cmd`: commands typed after `!` and run hidden in the user's shell.

/// The shells a command can run in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Pwsh,
    PowerShell,
    Cmd,
    Wsl,
}

impl Shell {
    /// The shell named in the config (`pwsh`, `powershell`, `cmd`, `wsl`); None for the default.
    pub fn parse(name: &str) -> Option<Shell> {
        match name.trim().to_ascii_lowercase().as_str() {
            "pwsh" | "powershell 7" => Some(Shell::Pwsh),
            "powershell" | "windows powershell" => Some(Shell::PowerShell),
            "cmd" | "command prompt" => Some(Shell::Cmd),
            "wsl" | "bash" => Some(Shell::Wsl),
            _ => None,
        }
    }

    /// The name the config keeps.
    pub fn key(self) -> &'static str {
        match self {
            Shell::Pwsh => "pwsh",
            Shell::PowerShell => "powershell",
            Shell::Cmd => "cmd",
            Shell::Wsl => "wsl",
        }
    }

    pub const ALL: [Shell; 4] = [Shell::Pwsh, Shell::PowerShell, Shell::Cmd, Shell::Wsl];

    /// The name the hint and notifications use.
    pub fn label(self) -> &'static str {
        match self {
            Shell::Pwsh => "PowerShell 7",
            Shell::PowerShell => "Windows PowerShell",
            Shell::Cmd => "Command Prompt",
            Shell::Wsl => "WSL",
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            Shell::Pwsh => "pwsh.exe",
            Shell::PowerShell => "powershell.exe",
            Shell::Cmd => "cmd.exe",
            Shell::Wsl => "wsl.exe",
        }
    }

    /// The command line after the program, written out whole: cmd.exe and PowerShell parse
    /// their own command lines, so the command goes in as typed.
    pub fn arguments(self, command: &str) -> String {
        match self {
            // Output as UTF-8, so non-English text survives the pipe.
            Shell::Pwsh | Shell::PowerShell => {
                let script = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; {command}");
                format!("-NoLogo -NonInteractive -Command {}", crate::deck::quote_arg(&script))
            }
            Shell::Cmd => format!("/d /s /c \"chcp 65001 >nul & {command}\""),
            Shell::Wsl => format!("-e bash -lc {}", crate::deck::quote_arg(command)),
        }
    }
}

impl Shell {
    /// The command line for a visible session that runs `command` and stays open; an empty
    /// command just opens the shell.
    pub fn interactive_arguments(self, command: &str) -> String {
        if command.trim().is_empty() {
            return match self {
                Shell::Pwsh | Shell::PowerShell => "-NoLogo".into(),
                Shell::Cmd | Shell::Wsl => String::new(),
            };
        }
        match self {
            Shell::Pwsh | Shell::PowerShell => format!("-NoLogo -NoExit -Command {}", crate::deck::quote_arg(command)),
            Shell::Cmd => format!("/k {command}"),
            Shell::Wsl => format!("-e bash -c {}", crate::deck::quote_arg(&format!("{command}; exec bash"))),
        }
    }
}

/// The command a Terminal item runs, as Android's `termuxCommand`: a saved command takes the
/// typed text where `{q}` is, or at its end when it has none, so `git commit -m` with "fix typo"
/// typed runs `git commit -m fix typo`.
pub fn terminal_command(template: &str, text: &str) -> String {
    let (template, text) = (template.trim(), text.trim());
    if template.is_empty() {
        text.to_string()
    } else if template.contains("{q}") {
        template.replace("{q}", text)
    } else if text.is_empty() {
        template.to_string()
    } else {
        format!("{template} {text}")
    }
}

/// The command in typed text that starts with `!`: Some("") for `!` alone, which runs nothing.
pub fn bang(text: &str) -> Option<&str> {
    text.trim_start().strip_prefix('!').map(str::trim)
}

/// The notification for a finished command: a title with the outcome and the last three lines
/// of output.
pub fn summary(command: &str, code: Option<i32>, output: &str) -> (String, String) {
    let short: String = command.chars().take(40).collect();
    let title = match code {
        Some(0) => format!("✓ {short}"),
        Some(code) => format!("✗ {short} (exit code {code})"),
        None => format!("✗ {short} (stopped)"),
    };
    let lines: Vec<&str> = output.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    let text =
        if lines.is_empty() { "No output".to_string() } else { lines[lines.len().saturating_sub(3)..].join("\n") };
    (title, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_command() {
        assert_eq!(bang("!echo hi"), Some("echo hi"));
        assert_eq!(bang("  ! dir "), Some("dir"));
        assert_eq!(bang("!"), Some(""));
        assert_eq!(bang("echo !hi"), None);
    }

    #[test]
    fn summarises_the_last_three_lines() {
        let (title, text) = summary("echo hi", Some(0), "hi\r\n");
        assert_eq!((title.as_str(), text.as_str()), ("✓ echo hi", "hi"));
        let (title, text) = summary("x", Some(1), "a\nb\n\nc\nd\n");
        assert_eq!(title, "✗ x (exit code 1)");
        assert_eq!(text, "b\nc\nd");
        assert_eq!(summary("x", Some(0), "").1, "No output");
    }

    #[test]
    fn terminal_commands_follow_termux_rules() {
        assert_eq!(terminal_command("git commit -m", "fix typo"), "git commit -m fix typo");
        assert_eq!(terminal_command("echo {q}!", "hi"), "echo hi!");
        assert_eq!(terminal_command("", "ls"), "ls");
        assert_eq!(terminal_command("htop", ""), "htop");
        assert_eq!(Shell::Cmd.interactive_arguments("dir"), "/k dir");
        assert_eq!(Shell::Pwsh.interactive_arguments(""), "-NoLogo");
    }

    #[test]
    fn builds_command_lines() {
        assert_eq!(Shell::parse("PWSH"), Some(Shell::Pwsh));
        assert_eq!(Shell::Cmd.arguments("dir"), "/d /s /c \"chcp 65001 >nul & dir\"");
        assert!(Shell::Pwsh.arguments("echo \"hi\"").ends_with("echo \\\"hi\\\"\""));
        // A path's last backslash doesn't take the quote after it.
        assert!(Shell::Pwsh.arguments(r#"dir "C:\my dir\""#).ends_with(r#"dir \"C:\my dir\\\"""#));
        assert_eq!(Shell::Pwsh.interactive_arguments(r"dir C:\"), r#"-NoLogo -NoExit -Command "dir C:\\""#);
        assert_eq!(Shell::Wsl.arguments("ls -la"), "-e bash -lc \"ls -la\"");
    }
}
