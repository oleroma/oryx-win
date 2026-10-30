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
                format!("-NoLogo -NonInteractive -Command \"{}\"", script.replace('"', "\\\""))
            }
            Shell::Cmd => format!("/d /s /c \"chcp 65001 >nul & {command}\""),
            Shell::Wsl => format!("-e bash -lc {}", crate::deck::quote_arg(command)),
        }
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
    fn builds_command_lines() {
        assert_eq!(Shell::parse("PWSH"), Some(Shell::Pwsh));
        assert_eq!(Shell::Cmd.arguments("dir"), "/d /s /c \"chcp 65001 >nul & dir\"");
        assert!(Shell::Pwsh.arguments("echo \"hi\"").ends_with("echo \\\"hi\\\"\""));
        assert_eq!(Shell::Wsl.arguments("ls -la"), "-e bash -lc \"ls -la\"");
    }
}
