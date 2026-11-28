//! Search by meaning on this PC: asks the embedding model in llama-server for vectors and
//! keeps those of apps and Settings pages on disk. See `oryx_win::meaning`.

use super::ai::{self, Setup};
use super::http::{self, SLOW};
use super::paths;
use oryx_win::meaning::{self, MODEL, Store};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static STORE: Mutex<Option<Store>> = Mutex::new(None);
static PREPARING: AtomicBool = AtomicBool::new(false);

fn cache_file() -> std::path::PathBuf {
    paths::meaning_cache()
}

fn with_store<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    let mut store = STORE.lock().unwrap();
    let store =
        store.get_or_insert_with(|| Store::parse(&std::fs::read_to_string(cache_file()).unwrap_or_default(), MODEL));
    f(store)
}

/// Whether search by meaning can run: on, and its model downloaded.
pub fn ready(setup: &Setup) -> bool {
    setup.keep.meaning && ai::has_model(MODEL)
}

/// Vectors for `texts`, as they are (already put with `query_text` or `document_text`).
fn embed(setup: &Setup, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
    let endpoint = ai::server(setup, || log::info!("meaning: starting the model server"))?;
    let mut all = Vec::with_capacity(texts.len());
    for batch in texts.chunks(16) {
        let body = meaning::request_body(MODEL, batch);
        let (status, answer) = http::post(&endpoint, &endpoint.path("/v1/embeddings"), &body, SLOW)?;
        if status != 200 {
            let message =
                oryx_win::ai::error_message(&answer).unwrap_or_else(|| format!("the server answered {status}"));
            return Err(message);
        }
        all.extend(meaning::parse_response(&answer, batch.len()).ok_or("the embeddings don't read")?);
    }
    Ok(all)
}

/// Makes the vectors of `documents` that aren't kept yet, in the background.
pub fn prepare(setup: Setup, documents: Vec<String>) {
    if !ready(&setup) || PREPARING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let missing: Vec<String> =
            with_store(|store| documents.into_iter().filter(|d| !store.vectors.contains_key(d)).collect());
        if !missing.is_empty() {
            let started = std::time::Instant::now();
            match embed(&setup, &missing) {
                Ok(vectors) => {
                    let json = with_store(|store| {
                        store.vectors.extend(missing.iter().cloned().zip(vectors));
                        store.to_json()
                    });
                    if let Some(dir) = cache_file().parent() {
                        _ = std::fs::create_dir_all(dir);
                    }
                    _ = std::fs::write(cache_file(), json);
                    log::info!("meaning: {} new in {:.1}s", missing.len(), started.elapsed().as_secs_f32());
                }
                Err(err) => log::warn!("meaning: couldn't prepare: {err}"),
            }
        }
        PREPARING.store(false, Ordering::SeqCst);
    });
}

/// The kept documents nearest to `query`, by their position in `documents`, best first.
/// Blocks while the query is embedded; documents not prepared yet are left out.
pub fn nearest(setup: &Setup, query: &str, documents: &[String], count: usize) -> Result<Vec<(usize, f32)>, String> {
    let query = embed(setup, &[meaning::query_text(query)])?.pop().ok_or("no vector")?;
    Ok(with_store(|store| {
        let items = documents.iter().enumerate().filter_map(|(i, d)| Some((i, store.vectors.get(d)?.as_slice())));
        let best = items.clone().map(|(_, v)| meaning::similarity(&query, v)).fold(f32::MIN, f32::max);
        log::info!("meaning: best {best:.2} of {} kept", store.vectors.len());
        meaning::nearest(&query, items, count)
    }))
}

/// How near each of `documents` is to `query`, made now and not kept: for passages found
/// once, such as the hits of a search in the offline books.
pub fn scores(setup: &Setup, query: &str, documents: &[String]) -> Result<Vec<f32>, String> {
    let mut texts = vec![meaning::query_text(query)];
    texts.extend(documents.iter().cloned());
    let vectors = embed(setup, &texts)?;
    let (query, rest) = vectors.split_first().ok_or("no vector")?;
    Ok(rest.iter().map(|v| meaning::similarity(query, v)).collect())
}
