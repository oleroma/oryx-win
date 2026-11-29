//! Search by meaning on this PC: asks the embedding model in llama-server for vectors and
//! keeps those of apps and Settings pages on disk. See `oryx_win::meaning`.

use super::ai::{self, Setup};
use super::http::{self, SLOW};
use super::paths;
use oryx_win::meaning::{self, Store};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static STORE: Mutex<Option<Store>> = Mutex::new(None);
static PREPARING: AtomicBool = AtomicBool::new(false);

fn cache_file() -> std::path::PathBuf {
    paths::meaning_cache()
}

/// The kept vectors of `model`'s; another model's are dropped.
fn with_store<T>(model: &str, f: impl FnOnce(&mut Store) -> T) -> T {
    let mut store = STORE.lock().unwrap();
    if store.as_ref().is_none_or(|s| s.model != model) {
        *store = Some(Store::parse(&std::fs::read_to_string(cache_file()).unwrap_or_default(), model));
    }
    f(store.as_mut().expect("just made"))
}

/// The embedding model, when search by meaning is on and its model downloaded.
fn model(setup: &Setup) -> Option<&str> {
    let meaning = setup.keep.meaning.as_ref()?;
    ai::has_model(&meaning.model).then_some(meaning.model.as_str())
}

/// The setup, when the passages from the sources are to be picked by meaning.
pub fn for_sources(setup: &Setup) -> Option<&Setup> {
    (model(setup).is_some() && setup.keep.meaning.as_ref().is_some_and(|m| m.sources)).then_some(setup)
}

/// The model, when apps and Settings pages are to be found by meaning.
pub fn for_apps(setup: &Setup) -> Option<String> {
    // Not after "Stop AI server": typing a search shouldn't start it again.
    model(setup).filter(|_| !ai::stopped() && setup.keep.meaning.as_ref().is_some_and(|m| m.apps)).map(String::from)
}

/// How a thing to find is put to the setup's model.
pub fn document_text(setup: &Setup, title: &str, text: &str) -> String {
    let model = setup.keep.meaning.as_ref().map_or(meaning::MODEL, |m| m.model.as_str());
    meaning::document_text(model, title, text)
}

/// Vectors for `texts`, as they are (already put with `query_text` or `document_text`).
fn embed(setup: &Setup, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
    let model = model(setup).ok_or("search by meaning is off")?;
    let endpoint = ai::server(setup, || log::info!("meaning: starting the model server"))?;
    let mut all = Vec::with_capacity(texts.len());
    for batch in texts.chunks(16) {
        let body = meaning::request_body(model, batch);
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
    let Some(model) = for_apps(&setup) else { return };
    if PREPARING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let missing: Vec<String> =
            with_store(&model, |store| documents.into_iter().filter(|d| !store.vectors.contains_key(d)).collect());
        if !missing.is_empty() {
            let started = std::time::Instant::now();
            match embed(&setup, &missing) {
                Ok(vectors) => {
                    let json = with_store(&model, |store| {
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
    let model = model(setup).ok_or("search by meaning is off")?.to_string();
    let query = embed(setup, &[meaning::query_text(&model, query)])?.pop().ok_or("no vector")?;
    Ok(with_store(&model, |store| {
        let items = documents.iter().enumerate().filter_map(|(i, d)| Some((i, store.vectors.get(d)?.as_slice())));
        let best = items.clone().map(|(_, v)| meaning::similarity(&query, v)).fold(f32::MIN, f32::max);
        log::info!("meaning: best {best:.2} of {} kept", store.vectors.len());
        meaning::nearest(&query, items, count)
    }))
}

/// How near each of `documents` is to `query`, made now and not kept: for passages found
/// once, such as the hits of a search in the offline books.
pub fn scores(setup: &Setup, query: &str, documents: &[String]) -> Result<Vec<f32>, String> {
    let model = model(setup).ok_or("search by meaning is off")?;
    let mut texts = vec![meaning::query_text(model, query)];
    texts.extend(documents.iter().cloned());
    let vectors = embed(setup, &texts)?;
    let (query, rest) = vectors.split_first().ok_or("no vector")?;
    Ok(rest.iter().map(|v| meaning::similarity(query, v)).collect())
}
