//! `!cmd`: runs a typed command hidden in the user's shell, from the home folder, and tells the
//! user how it went. The full output goes to `commands.log` next to Oryx's log.

use super::{paths, shell};
use oryx_win::shellcmd::{self, Shell};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The shell commands run in: the picked one, else PowerShell 7 when installed, else Windows PowerShell.
pub fn shell_for(picked: Option<Shell>) -> Shell {
    picked.unwrap_or_else(|| if pwsh_installed() { Shell::Pwsh } else { Shell::PowerShell })
}

fn pwsh_installed() -> bool {
    use std::sync::OnceLock;
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("pwsh.exe").is_file()))
    })
}

/// Runs `command` on its own thread; a notification reports the result.
pub fn run(command: String, picked: Option<Shell>) {
    let shell = shell_for(picked);
    std::thread::Builder::new()
        .name("oryx-command".into())
        .spawn(move || {
            let home = std::env::var_os("USERPROFILE").unwrap_or_else(|| "C:\\".into());
            log::info!("command: {} characters in {}", command.chars().count(), shell.label());
            let result = Command::new(shell.program())
                .raw_arg(shell.arguments(&command))
                .current_dir(home)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output();
            match result {
                Ok(output) => {
                    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
                    let errors = String::from_utf8_lossy(&output.stderr);
                    if !errors.trim().is_empty() {
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        text.push_str(&errors);
                    }
                    save_output(&command, shell, output.status.code(), &text);
                    let (title, body) = shellcmd::summary(&command, output.status.code(), &text);
                    shell::notify_titled(&title, &body, output.status.code() != Some(0));
                }
                Err(err) => {
                    log::warn!("command: couldn't start {}: {err}", shell.program());
                    shell::notify_titled(&format!("Couldn't start {}", shell.label()), &err.to_string(), true);
                }
            }
        })
        .expect("couldn't start the command thread");
}

fn save_output(command: &str, shell: Shell, code: Option<i32>, output: &str) {
    let path = paths::log_dir().join("commands.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::rename(&path, paths::log_dir().join("commands.old.log"));
    }
    let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else { return };
    let code = code.map_or("stopped".to_string(), |c| c.to_string());
    let _ = writeln!(file, "=== {} > {command}  (exit {code})\n{output}", shell.label());
}
