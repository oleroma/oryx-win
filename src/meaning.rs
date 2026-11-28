//! Search by meaning: a small embedding model turns text into vectors, and things whose
//! vectors point the same way as the query's mean about the same. Finds "change my wallpaper"
//! in Personalization's Background page, and offline articles that use other words than the
//! question. `win/meaning.rs` runs the model; this part does the sums and the wire format.

use serde_json::{Value, json};
use std::collections::HashMap;

/// The model that does it: Google's EmbeddingGemma, 300M parameters, about 330 MB, quick on
/// integrated graphics.
pub const MODEL: &str = "ggml-org/embeddinggemma-300M-GGUF:Q8_0";
/// Its download size, for the button.
pub const SIZE: &str = "330 MB";

/// How a query is put to EmbeddingGemma, which was trained with these prompts.
pub fn query_text(query: &str) -> String {
    format!("task: search result | query: {}", query.trim())
}

/// How a thing to find is put to it.
pub fn document_text(title: &str, text: &str) -> String {
    let title = if title.trim().is_empty() { "none" } else { title.trim() };
    format!("title: {title} | text: {}", text.trim())
}

/// The OpenAI-style embeddings request.
pub fn request_body(model: &str, texts: &[String]) -> String {
    json!({ "model": model, "input": texts }).to_string()
}

/// Reads the embeddings answer: one vector per text, in order.
pub fn parse_response(body: &[u8], count: usize) -> Option<Vec<Vec<f32>>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let mut list: Vec<(usize, Vec<f32>)> = value
        .get("data")?
        .as_array()?
        .iter()
        .enumerate()
        .filter_map(|(at, item)| {
            let index = item.get("index").and_then(Value::as_u64).map_or(at, |i| i as usize);
            let vector = item.get("embedding")?.as_array()?.iter().map(|n| n.as_f64().unwrap_or(0.0) as f32).collect();
            Some((index, vector))
        })
        .collect();
    list.sort_by_key(|(index, _)| *index);
    (list.len() == count).then(|| list.into_iter().map(|(_, v)| normalized(v)).collect())
}

fn normalized(mut vector: Vec<f32>) -> Vec<f32> {
    let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    if length > 0.0 {
        vector.iter_mut().for_each(|x| *x /= length);
    }
    vector
}

/// How alike two unit vectors are, from -1 to 1.
pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// What a match needs at least: below this, the meaning is too far off.
pub const SHOW_FROM: f32 = 0.2;
/// How far a match must stand out from all the rest, in standard deviations: how alike two
/// texts come out depends on the model and the texts, so a match is one far above the others.
pub const STANDS_OUT: f32 = 3.0;
/// How far below the best match others may be and still show.
pub const NEAR_BEST: f32 = 0.05;

/// The best `count` of `items` for the query vector, with how alike they are, best first:
/// those that stand out from the rest (see `STANDS_OUT`), above `SHOW_FROM`.
pub fn nearest<'a, K: Copy>(
    query: &[f32],
    items: impl IntoIterator<Item = (K, &'a [f32])>,
    count: usize,
) -> Vec<(K, f32)> {
    let all: Vec<(K, f32)> = items.into_iter().map(|(key, vector)| (key, similarity(query, vector))).collect();
    let n = all.len().max(1) as f32;
    let mean = all.iter().map(|f| f.1).sum::<f32>() / n;
    let spread = (all.iter().map(|f| (f.1 - mean).powi(2)).sum::<f32>() / n).sqrt();
    let bar = SHOW_FROM.max(mean + STANDS_OUT * spread);
    let mut found: Vec<(K, f32)> = all.into_iter().filter(|(_, score)| *score >= bar).collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    if let Some(best) = found.first().map(|f| f.1) {
        found.retain(|f| f.1 >= best - NEAR_BEST);
    }
    found.truncate(count);
    found
}

/// Vectors already made, by the text they were made from, for one model. Kept on disk so
/// apps and Settings pages are embedded once, not at every start.
#[derive(Default, Debug)]
pub struct Store {
    pub model: String,
    pub vectors: HashMap<String, Vec<f32>>,
}

impl Store {
    pub fn parse(text: &str, model: &str) -> Store {
        let value: Value = serde_json::from_str(text).unwrap_or_default();
        if value.get("model").and_then(Value::as_str) != Some(model) {
            return Store { model: model.to_string(), vectors: HashMap::new() };
        }
        let vectors = value
            .get("vectors")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(text, vector)| {
                let vector = vector.as_array()?.iter().map(|n| n.as_f64().unwrap_or(0.0) as f32).collect();
                Some((text.clone(), vector))
            })
            .collect();
        Store { model: model.to_string(), vectors }
    }

    pub fn to_json(&self) -> String {
        // Four decimals are plenty for comparing, and keep the file small.
        let vectors: serde_json::Map<String, Value> = self
            .vectors
            .iter()
            .map(|(text, vector)| {
                (text.clone(), Value::from(vector.iter().map(|x| (x * 1e4).round() / 1e4).collect::<Vec<f32>>()))
            })
            .collect();
        json!({ "model": self.model, "vectors": vectors }).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_embeddings_in_order_as_unit_vectors() {
        let body = br#"{"data":[{"index":1,"embedding":[0,2]},{"index":0,"embedding":[3,4]}]}"#;
        let vectors = parse_response(body, 2).unwrap();
        assert_eq!(vectors[0], [0.6, 0.8]);
        assert_eq!(vectors[1], [0.0, 1.0]);
        assert_eq!(parse_response(body, 3), None);
        assert!(request_body(MODEL, &["a".into()]).contains(r#""input":["a"]"#));
    }

    #[test]
    fn finds_what_stands_out() {
        let query = [1.0f32, 0.0];
        let unit = |x: f32| [x, (1.0 - x * x).sqrt()];
        // Forty things at about 0.1 alike, and two at 0.3 and 0.28.
        let mut items: Vec<[f32; 2]> = (0..40).map(|i| unit(0.08 + (i % 5) as f32 * 0.01)).collect();
        items.push(unit(0.3));
        items.push(unit(0.28));
        let found = nearest(&query, items.iter().enumerate().map(|(i, v)| (i, &v[..])), 5);
        assert_eq!(found.iter().map(|f| f.0).collect::<Vec<_>>(), [40, 41]);
        // Nothing stands out: nothing found.
        let flat: Vec<[f32; 2]> = (0..40).map(|i| unit(0.2 + (i % 5) as f32 * 0.02)).collect();
        assert!(nearest(&query, flat.iter().enumerate().map(|(i, v)| (i, &v[..])), 5).is_empty());
    }

    #[test]
    fn keeps_vectors_per_model() {
        let mut store = Store { model: "m".into(), ..Default::default() };
        store.vectors.insert("Display".into(), vec![0.123456, 1.0]);
        let back = Store::parse(&store.to_json(), "m");
        assert_eq!(back.vectors["Display"], [0.1235, 1.0]);
        assert!(Store::parse(&store.to_json(), "other").vectors.is_empty());
        assert_eq!(query_text(" wallpaper "), "task: search result | query: wallpaper");
        assert_eq!(document_text("", "Display"), "title: none | text: Display");
    }
}
