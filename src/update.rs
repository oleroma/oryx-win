//! Self-update, the file side. The install hook never touches a running Oryx: it puts the new
//! build next to the installed exe as `oryx-win.exe.new`. The running Oryx notices it, moves
//! itself aside to `oryx-win.exe.old` (Windows lets a running exe be renamed, just not
//! replaced), moves the new build into place and starts it. The `.old` file goes once the old
//! process has exited.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Where a new build waits: `<exe>.new`.
pub fn new_path(exe: &Path) -> PathBuf {
    with_suffix(exe, ".new")
}

/// Where the replaced build goes: `<exe>.old`.
pub fn old_path(exe: &Path) -> PathBuf {
    with_suffix(exe, ".old")
}

fn with_suffix(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(exe.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

/// Tells one waiting build from another, so a build whose update failed isn't tried again until
/// it's installed again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

/// The build waiting next to `exe`, if there is one. The hook writes it under another name and
/// renames it, so a file that's there is complete; an empty one is ignored.
pub fn waiting(exe: &Path) -> Option<Stamp> {
    let meta = fs::metadata(new_path(exe)).ok()?;
    (meta.is_file() && meta.len() > 0).then(|| Stamp { len: meta.len(), modified: meta.modified().ok() })
}

/// Moves `exe` aside and the waiting build into its place, and returns where `exe` went (None
/// when there was no `exe`). On failure everything is as before.
pub fn swap(exe: &Path) -> io::Result<Option<PathBuf>> {
    let new = new_path(exe);
    let old = free_old_path(exe);
    let had_exe = exe.exists();
    if had_exe {
        fs::rename(exe, &old)?;
    }
    if let Err(err) = fs::rename(&new, exe) {
        if had_exe {
            let _ = fs::rename(&old, exe);
        }
        return Err(err);
    }
    Ok(had_exe.then_some(old))
}

/// Puts the replaced build (at `old`, from [`swap`]) back after the new one couldn't be started,
/// keeping the new one waiting as `.new`.
pub fn undo_swap(exe: &Path, old: &Path) -> io::Result<()> {
    fs::rename(exe, new_path(exe))?;
    fs::rename(old, exe)
}

/// Removes the `.old` files of earlier updates. One whose process still runs stays until next time.
pub fn remove_old(exe: &Path) {
    for path in old_files(exe) {
        let _ = fs::remove_file(path);
    }
}

/// `<exe>.old` once it's gone, else `<exe>.<n>.old`: an old process may still hold the first.
fn free_old_path(exe: &Path) -> PathBuf {
    remove_old(exe);
    let first = old_path(exe);
    if !first.exists() {
        return first;
    }
    (1..).map(|n| with_suffix(exe, &format!(".{n}.old"))).find(|p| !p.exists()).expect("a free name")
}

/// `<exe>.old` and `<exe>.<n>.old`.
fn old_files(exe: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|n| n.to_str())) else {
        return Vec::new();
    };
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let prefix = format!("{name}.");
    entries
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name().to_str().is_some_and(|f| {
                f.strip_prefix(&prefix)
                    .and_then(|rest| rest.strip_suffix("old"))
                    .is_some_and(|mid| mid.is_empty() || mid.strip_suffix('.').is_some_and(is_number))
            })
        })
        .map(|e| e.path())
        .collect()
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("oryx-update-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        fn exe(&self) -> PathBuf {
            self.0.join("oryx-win.exe")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn paths() {
        let exe = Path::new("dir/oryx-win.exe");
        assert_eq!(new_path(exe), Path::new("dir/oryx-win.exe.new"));
        assert_eq!(old_path(exe), Path::new("dir/oryx-win.exe.old"));
    }

    #[test]
    fn nothing_waiting() {
        let dir = Dir::new("none");
        fs::write(dir.exe(), "v1").unwrap();
        assert_eq!(waiting(&dir.exe()), None);
        fs::write(new_path(&dir.exe()), "").unwrap();
        assert_eq!(waiting(&dir.exe()), None, "an empty file isn't a build");
    }

    #[test]
    fn swaps_in_the_waiting_build() {
        let dir = Dir::new("swap");
        let exe = dir.exe();
        fs::write(&exe, "v1").unwrap();
        fs::write(new_path(&exe), "v2").unwrap();
        assert!(waiting(&exe).is_some());
        assert_eq!(swap(&exe).unwrap(), Some(old_path(&exe)));
        assert_eq!(read(&exe), "v2");
        assert_eq!(read(&old_path(&exe)), "v1");
        assert!(!new_path(&exe).exists());
        assert_eq!(waiting(&exe), None);
        remove_old(&exe);
        assert!(!old_path(&exe).exists());
        assert_eq!(read(&exe), "v2");
    }

    #[test]
    fn swap_without_waiting_build_changes_nothing() {
        let dir = Dir::new("missing");
        let exe = dir.exe();
        fs::write(&exe, "v1").unwrap();
        assert!(swap(&exe).is_err());
        assert_eq!(read(&exe), "v1");
        assert!(!old_path(&exe).exists());
    }

    #[test]
    fn undo_puts_the_old_build_back() {
        let dir = Dir::new("undo");
        let exe = dir.exe();
        fs::write(&exe, "v1").unwrap();
        fs::write(new_path(&exe), "v2").unwrap();
        let old = swap(&exe).unwrap().unwrap();
        undo_swap(&exe, &old).unwrap();
        assert_eq!(read(&exe), "v1");
        assert_eq!(read(&new_path(&exe)), "v2");
        assert!(old_files(&exe).is_empty());
    }

    #[test]
    fn swap_without_exe_just_moves_the_build_in() {
        let dir = Dir::new("fresh");
        let exe = dir.exe();
        fs::write(new_path(&exe), "v2").unwrap();
        assert_eq!(swap(&exe).unwrap(), None);
        assert_eq!(read(&exe), "v2");
    }

    #[test]
    fn finds_only_its_own_old_files() {
        let dir = Dir::new("olds");
        let exe = dir.exe();
        for name in
            ["oryx-win.exe.old", "oryx-win.exe.3.old", "oryx-win.exe.new", "oryx-win.exe.x.old", "other.exe.old"]
        {
            fs::write(dir.0.join(name), "x").unwrap();
        }
        let mut found: Vec<_> = old_files(&exe).into_iter().map(|p| p.file_name().unwrap().to_owned()).collect();
        found.sort();
        assert_eq!(found, ["oryx-win.exe.3.old", "oryx-win.exe.old"]);
    }

    #[test]
    fn a_new_copy_of_the_same_build_is_a_new_stamp() {
        let dir = Dir::new("stamp");
        let exe = dir.exe();
        fs::write(new_path(&exe), "v2").unwrap();
        let first = waiting(&exe).unwrap();
        fs::write(new_path(&exe), "v2 again").unwrap();
        assert_ne!(waiting(&exe).unwrap(), first);
    }
}
