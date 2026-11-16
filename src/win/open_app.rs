//! Opening an app from a remap's shortcut, with the remap's choices: in front or in the
//! background, and bringing a running copy forward, starting another, or restarting it.

use oryx_win::remap::IfRunning;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForInputIdle, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

/// What to open and how.
pub struct Request {
    /// What the shell opens: a `shell:AppsFolder\…` path, a shortcut or a program.
    pub target: String,
    /// The program it runs, when known, to find a running copy.
    pub exe: Option<String>,
    pub background: bool,
    pub if_running: IfRunning,
    /// Asks before a restart closes the app.
    pub ask_restart: bool,
}

/// How long a restart waits for the app to close itself before it's closed by force.
const CLOSE_WAIT_MS: u32 = 5000;

/// Opens it on its own thread: finding windows and starting programs can take a moment.
pub fn open(request: Request) {
    // Called right after the shortcut, while Windows still lets Oryx pick the window in front.
    unsafe {
        if request.background {
            // Keeps the app from taking the front while it starts; any click or Alt undoes it.
            _ = LockSetForegroundWindow(LSFW_LOCK);
        } else {
            _ = AllowSetForegroundWindow(ASFW_ANY);
        }
    }
    let spawned = std::thread::Builder::new().name("oryx-open-app".into()).spawn(move || run(request));
    if spawned.is_err() {
        log::warn!("open: couldn't start a thread to open the app");
        unsafe { _ = LockSetForegroundWindow(LSFW_UNLOCK) };
    }
}

fn run(request: Request) {
    super::scan::init_com();
    if let Some(exe) = &request.exe {
        match request.if_running {
            IfRunning::Focus => {
                if let Some(hwnd) = find_windows(exe, true).first() {
                    show_running(*hwnd, request.background);
                    log::info!("open: {exe} is running; brought its window forward");
                    unlock(request.background);
                    return;
                }
            }
            IfRunning::Restart => {
                if !processes_of(exe).is_empty() {
                    if request.ask_restart && !confirm_restart(exe) {
                        unlock(request.background);
                        return;
                    }
                    close(exe);
                }
            }
            IfRunning::New => {}
        }
    }
    let file = HSTRING::from(request.target.as_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: if request.background { SW_SHOWNOACTIVATE.0 } else { SW_SHOWNORMAL.0 },
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => log::info!("open: {}", request.target),
        Err(err) => log::warn!("open: {} failed: {err}", request.target),
    }
    if !info.hProcess.is_invalid() {
        unsafe {
            if request.background {
                // Holds the front until the app has drawn its first window.
                WaitForInputIdle(info.hProcess, 5000);
            }
            _ = CloseHandle(info.hProcess);
        }
    }
    if request.background {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    unlock(request.background);
}

fn unlock(background: bool) {
    if background {
        unsafe { _ = LockSetForegroundWindow(LSFW_UNLOCK) };
    }
}

fn show_running(hwnd: HWND, background: bool) {
    unsafe {
        if background {
            if IsIconic(hwnd).as_bool() {
                _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            return;
        }
        if IsIconic(hwnd).as_bool() {
            _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    super::reveal::bring_to_front(hwnd);
}

/// Asks whether to restart the app, in a box in front of everything.
fn confirm_restart(exe: &str) -> bool {
    let name = std::path::Path::new(exe).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let text = HSTRING::from(format!("Restart {name}? Anything unsaved in it may be lost."));
    let answer =
        unsafe { MessageBoxW(None, &text, w!("Oryx"), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND) };
    answer == IDYES
}

/// Closes every running copy of `exe`: asks its windows to close, then ends what's left.
fn close(exe: &str) {
    let processes: Vec<(u32, HANDLE)> = processes_of(exe)
        .into_iter()
        .filter_map(|pid| {
            let access = PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
            unsafe { OpenProcess(access, false, pid) }.ok().map(|handle| (pid, handle))
        })
        .collect();
    if processes.is_empty() {
        return;
    }
    for hwnd in find_windows(exe, false) {
        unsafe { _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    let started = std::time::Instant::now();
    for (pid, handle) in processes {
        let left = CLOSE_WAIT_MS.saturating_sub(started.elapsed().as_millis() as u32);
        unsafe {
            if WaitForSingleObject(handle, left) != WAIT_OBJECT_0 {
                log::info!("open: {exe} ({pid}) didn't close by itself; ending it");
                _ = TerminateProcess(handle, 1);
                WaitForSingleObject(handle, 2000);
            }
            _ = CloseHandle(handle);
        }
    }
    log::info!("open: closed {exe} to restart it");
}

/// The ids of the running processes of `exe`.
fn processes_of(exe: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return pids };
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let file_name = std::path::Path::new(exe).file_name().map(|n| n.to_string_lossy().to_lowercase());
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while more {
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
        // The name first, as it's cheap; then the full path, so another program's same-named exe is left alone.
        if Some(&name) == file_name.as_ref()
            && pid_path(entry.th32ProcessID).is_some_and(|p| p.eq_ignore_ascii_case(exe))
        {
            pids.push(entry.th32ProcessID);
        }
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    unsafe { _ = CloseHandle(snapshot) };
    pids
}

struct Search {
    exe: String,
    main_only: bool,
    found: Vec<HWND>,
}

/// The windows of running copies of `exe`; with `main_only`, only those that show in the taskbar.
fn find_windows(exe: &str, main_only: bool) -> Vec<HWND> {
    let mut search = Search { exe: exe.to_string(), main_only, found: Vec::new() };
    unsafe { _ = EnumWindows(Some(each_window), LPARAM(&mut search as *mut Search as isize)) };
    search.found
}

unsafe extern "system" fn each_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let search = unsafe { &mut *(lparam.0 as *mut Search) };
    let wanted = !search.main_only
        || unsafe {
            IsWindowVisible(hwnd).as_bool()
                && GetWindow(hwnd, GW_OWNER).is_err()
                && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
                && GetWindowTextLengthW(hwnd) > 0
        };
    if wanted && process_path(hwnd).is_some_and(|path| path.eq_ignore_ascii_case(&search.exe)) {
        search.found.push(hwnd);
    }
    BOOL(1)
}

fn process_path(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid_path(pid)
}

fn pid_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) };
    unsafe { _ = CloseHandle(process) };
    ok.ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}
