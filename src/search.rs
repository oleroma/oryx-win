//! Finding apps (and later Settings pages) by name, ranked as the Android app does, plus initials.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Most results ever shown.
pub const MAX_RESULTS: usize = 30;

/// Text as search compares it: accents dropped, lowercase. "Café" and "cafe" match.
pub fn fold(text: &str) -> String {
    text.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

/// What kind of thing a result is. Apps rank before Settings pages that match as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    App,
    Setting,
}

/// Something search can find, with its name prepared once for fast matching.
#[derive(Clone, Debug)]
pub struct Searchable {
    pub kind: Kind,
    pub name: String,
    key: String,
    words: Vec<String>,
    initials: String,
}

impl Searchable {
    pub fn new(kind: Kind, name: &str) -> Searchable {
        let key = fold(name.trim());
        let words: Vec<String> = key.split([' ', '-', '.', '_']).filter(|w| !w.is_empty()).map(String::from).collect();
        let initials = words.iter().filter_map(|w| w.chars().next()).collect();
        Searchable { kind, name: name.to_string(), key, words, initials }
    }

    /// How well `query` (already folded and trimmed) matches: lower is better, None is no match.
    /// Exact name, name prefix, word prefix, initials ("vsc" for Visual Studio Code), substring.
    pub fn score(&self, query: &str) -> Option<u8> {
        if query.is_empty() {
            None
        } else if self.key == query {
            Some(0)
        } else if self.key.starts_with(query) {
            Some(1)
        } else if self.words.iter().any(|w| w.starts_with(query)) {
            Some(2)
        } else if query.chars().count() >= 2 && self.initials.starts_with(query) {
            Some(3)
        } else if self.key.contains(query) {
            Some(4)
        } else {
            None
        }
    }
}

/// Ranks `items` against `raw` and returns the indexes of the best matches, best first. Ties go
/// to apps before Settings pages, then the more launched, then the shorter name.
pub fn rank<'a>(
    raw: &str,
    items: impl IntoIterator<Item = &'a Searchable>,
    launches: impl Fn(usize) -> u32,
) -> Vec<usize> {
    let query = fold(raw.trim());
    let mut found: Vec<(SortKey<'a>, usize)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let score = item.score(&query)?;
            Some(((score, item.kind, std::cmp::Reverse(launches(i)), item.name.chars().count(), item.key.as_str()), i))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().take(MAX_RESULTS).map(|found| found.1).collect()
}

/// Score, kind, most launched, shortest name, then alphabetical so the order is stable.
type SortKey<'a> = (u8, Kind, std::cmp::Reverse<u32>, usize, &'a str);

#[cfg(test)]
mod tests {
    use super::*;

    fn names(items: &[Searchable], query: &str, launches: &[u32]) -> Vec<String> {
        rank(query, items, |i| launches.get(i).copied().unwrap_or(0))
            .into_iter()
            .map(|i| items[i].name.clone())
            .collect()
    }

    fn apps(names: &[&str]) -> Vec<Searchable> {
        names.iter().map(|n| Searchable::new(Kind::App, n)).collect()
    }

    #[test]
    fn folds_accents_and_case() {
        assert_eq!(fold("Café Ünïcode"), "cafe unicode");
    }

    #[test]
    fn ranks_exact_prefix_word_initials_substring() {
        let items =
            apps(&["Notepad++", "Visual Studio Code", "Code", "Codex Tools", "Xcode Viewer", "VS Code Insiders"]);
        assert_eq!(
            names(&items, "code", &[]),
            ["Code", "Codex Tools", "VS Code Insiders", "Visual Studio Code", "Xcode Viewer"]
        );
        assert_eq!(names(&items, "vsc", &[])[0], "Visual Studio Code");
        assert_eq!(names(&items, "  NOTE ", &[]), ["Notepad++"]);
    }

    #[test]
    fn words_split_on_punctuation() {
        let items = apps(&["git-bash", "my_app.exe"]);
        assert_eq!(names(&items, "bash", &[]), ["git-bash"]);
        assert_eq!(names(&items, "exe", &[]), ["my_app.exe"]);
    }

    #[test]
    fn single_letter_doesnt_match_initials() {
        let items = apps(&["Alpha Beta"]);
        assert!(names(&items, "ab", &[]).len() == 1);
        // "b" is a word prefix, not initials; "x" is nothing.
        assert_eq!(names(&items, "b", &[]), ["Alpha Beta"]);
        assert!(names(&items, "x", &[]).is_empty());
    }

    #[test]
    fn ties_prefer_apps_then_launches_then_shorter() {
        let mut items = apps(&["Bluetooth Tool", "Bluetooth", "Blue"]);
        items.push(Searchable::new(Kind::Setting, "Bluetooth"));
        assert_eq!(names(&items, "bluetooth", &[]), ["Bluetooth", "Bluetooth", "Bluetooth Tool"]);
        let found = rank("bluetooth", &items, |_| 0);
        assert_eq!(items[found[0]].kind, Kind::App);
        assert_eq!(items[found[1]].kind, Kind::Setting);
        // Launches break ties within a score.
        // The Settings page stays after every app with the same score.
        assert_eq!(names(&items, "blu", &[0, 0, 0]), ["Blue", "Bluetooth", "Bluetooth Tool", "Bluetooth"]);
        assert_eq!(names(&items, "blu", &[5, 0, 0]), ["Bluetooth Tool", "Blue", "Bluetooth", "Bluetooth"]);
    }

    #[test]
    fn caps_results_and_ignores_empty() {
        let items: Vec<Searchable> = (0..50).map(|i| Searchable::new(Kind::App, &format!("App {i}"))).collect();
        assert_eq!(rank("app", &items, |_| 0).len(), MAX_RESULTS);
        assert!(rank("   ", &items, |_| 0).is_empty());
    }
}
