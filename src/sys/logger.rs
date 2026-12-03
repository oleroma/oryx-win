//! A small file logger: `%LOCALAPPDATA%\Oryx\logs\oryx.log`, restarted when it grows past 1 MB.

use log::{LevelFilter, Log, Metadata, Record};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use windows::Win32::System::SystemInformation::GetLocalTime;

struct FileLogger {
    file: Mutex<File>,
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // GPUI and its widgets log a lot at info; only their warnings matter here.
        metadata.level() <= log::Level::Warn || metadata.target().starts_with("oryx")
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let t = unsafe { GetLocalTime() };
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {:5} {}\n",
            t.wYear,
            t.wMonth,
            t.wDay,
            t.wHour,
            t.wMinute,
            t.wSecond,
            t.wMilliseconds,
            record.level(),
            record.args()
        );
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(line.as_bytes());
        }
        #[cfg(debug_assertions)]
        eprint!("{line}");
    }

    fn flush(&self) {}
}

pub fn init(dir: &Path) {
    let path = dir.join("oryx.log");
    let _ = fs::create_dir_all(dir);
    if fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = fs::rename(&path, dir.join("oryx.old.log"));
    }
    // Should the shared log be unopenable (another program holding it), log to a file of our own.
    let open = |path: &Path| OpenOptions::new().create(true).append(true).open(path);
    let Ok(file) = open(&path).or_else(|_| open(&dir.join(format!("oryx-{}.log", std::process::id())))) else {
        return;
    };
    if log::set_boxed_logger(Box::new(FileLogger { file: Mutex::new(file) })).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    std::panic::set_hook(Box::new(|info| log::error!("panic: {info}")));
}
