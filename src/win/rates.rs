//! Exchange rates for currency conversion: kept in the cache folder so conversions work offline,
//! and fetched again in the background at most once a day, only while currency conversion is on.

use oryx_win::rates::{self, Rates};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

struct Kept {
    loaded: bool,
    rates: Option<Arc<Rates>>,
    fetched: u64,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { loaded: false, rates: None, fetched: 0 });
static FETCHING: AtomicBool = AtomicBool::new(false);

/// The rates per euro, or None before the first fetch.
pub fn current() -> Option<Arc<Rates>> {
    let mut kept = KEPT.lock().unwrap();
    load(&mut kept);
    kept.rates.clone()
}

/// Fetches new rates in the background when the kept ones are a day old, or missing.
pub fn refresh_if_stale() {
    {
        let mut kept = KEPT.lock().unwrap();
        load(&mut kept);
        if kept.rates.is_some() && now().saturating_sub(kept.fetched) < rates::MAX_AGE_SECS {
            return;
        }
    }
    if FETCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        match fetch() {
            Some(fresh) => {
                let fetched = now();
                let file = json!({ "fetched": fetched, "perEuro": fresh });
                let path = super::paths::rates_cache();
                _ = std::fs::create_dir_all(path.parent().expect("a cache folder"));
                if let Err(err) = std::fs::write(&path, file.to_string()) {
                    log::warn!("rates: couldn't keep them: {err}");
                }
                log::info!("rates: {} currencies", fresh.len());
                let mut kept = KEPT.lock().unwrap();
                kept.rates = Some(Arc::new(fresh));
                kept.fetched = fetched;
            }
            None => log::warn!("rates: no source answered"),
        }
        FETCHING.store(false, Ordering::SeqCst);
    });
}

fn fetch() -> Option<Rates> {
    rates::MIRRORS
        .iter()
        .find_map(|(host, path)| rates::from_currency_api(&super::suggest::get(host, path)?))
        .or_else(|| rates::from_ecb(&super::suggest::get(rates::ECB.0, rates::ECB.1)?))
}

/// Reads the kept rates once.
fn load(kept: &mut Kept) {
    if kept.loaded {
        return;
    }
    kept.loaded = true;
    let Ok(bytes) = std::fs::read(super::paths::rates_cache()) else { return };
    let Ok(file) = serde_json::from_slice::<Value>(&bytes) else { return };
    kept.fetched = file.get("fetched").and_then(Value::as_u64).unwrap_or(0);
    kept.rates = file
        .get("perEuro")
        .and_then(|rates| serde_json::from_value::<Rates>(rates.clone()).ok())
        .filter(|rates| !rates.is_empty())
        .map(Arc::new);
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
