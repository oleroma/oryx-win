//! How busy the graphics card is with other apps, from Windows' own "GPU Engine" performance
//! counters (what Task Manager shows per app). A game loads the card's 3D engines whether it
//! runs full screen or in a window, so this tells better than looking at the window in front.

use oryx_win::ai;
use std::sync::Mutex;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{PCWSTR, PWSTR, w};

/// The app that keeps the graphics card busy now, by name, if any. Set by the watcher.
static BUSY: Mutex<Option<String>> = Mutex::new(None);

pub fn busy() -> Option<String> {
    BUSY.lock().unwrap().clone()
}

pub fn set_busy(by: Option<String>) {
    *BUSY.lock().unwrap() = by;
}

/// A graphics adapter as Windows lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub name: String,
    /// Its id, high and low part, as the performance counters name it.
    pub luid: (u32, u32),
}

/// The graphics adapters Windows has now. Cheap to ask, and it doesn't wake a sleeping
/// graphics card the way llama.cpp's device list does.
pub fn adapters() -> Vec<Adapter> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
    let mut found = Vec::new();
    // SAFETY: plain DXGI queries; the descriptions are read from the returned structs.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return found };
        let mut index = 0;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            index += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            found.push(Adapter {
                name: String::from_utf16_lossy(&desc.Description[..len]),
                luid: (desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart),
            });
        }
    }
    found
}

/// The graphics card among the adapters: the first that isn't built into the processor.
pub fn card(adapters: &[Adapter]) -> Option<&Adapter> {
    adapters.iter().find(|a| !ai::integrated_name(&a.name))
}

/// Reads the "GPU Engine" counters. Kept by the thread that samples.
pub struct Sampler {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Sampler {
    pub fn new() -> Option<Sampler> {
        let mut query = PDH_HQUERY::default();
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: the handles are written by the calls and closed in `drop`.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut sampler = Sampler { query, counter };
            if PdhAddEnglishCounterW(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut counter) != 0 {
                return None;
            }
            sampler.counter = counter;
            // The first reading only sets the base the next ones count from.
            _ = PdhCollectQueryData(query);
            Some(sampler)
        }
    }

    /// Every engine's load since the last call, in percent, by its instance name.
    pub fn sample(&self) -> Vec<(String, f64)> {
        let mut found = Vec::new();
        // SAFETY: the buffer is as big as the first call asked for and aligned for the items;
        // the names point into it and are copied before it goes.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return found;
            }
            let (mut size, mut count) = (0u32, 0u32);
            let status = PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            if status != PDH_MORE_DATA || size == 0 {
                return found;
            }
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
                return found;
            }
            for item in std::slice::from_raw_parts(items, count as usize) {
                // 0 and 1 are valid and new data.
                if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                    continue;
                }
                if let Ok(name) = item.szName.to_string() {
                    found.push((name, item.FmtValue.Anonymous.doubleValue));
                }
            }
        }
        found
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        // SAFETY: the query is ours and closed once.
        unsafe { _ = PdhCloseQuery(self.query) };
    }
}

/// A process's program name without ".exe", like "Discovery-d", when Windows tells.
pub fn process_name(pid: u32) -> Option<String> {
    // SAFETY: the handle is closed below; the buffer outlives the call.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size);
        _ = CloseHandle(process);
        read.ok()?;
        let path = String::from_utf16_lossy(&buf[..size as usize]);
        let file = path.rsplit(['\\', '/']).next()?;
        Some(file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file).to_string())
    }
}

/// The app that loads the card's 3D engines most, with its load in percent: not Oryx, its
/// model server, or the Windows desktop.
pub fn top_app(samples: &[(String, f64)], card: &Adapter) -> Option<(String, f64)> {
    const OURS: [&str; 3] = ["llama-server", "oryx-win", "dwm"];
    ai::gpu_loads(samples, card.luid).into_iter().find_map(|(pid, load)| {
        let name = process_name(pid);
        if name.as_deref().is_some_and(|name| OURS.iter().any(|ours| name.eq_ignore_ascii_case(ours))) {
            return None;
        }
        Some((name.unwrap_or_else(|| "another app".into()), load))
    })
}
