//! Labels to pick from, told apart: a list that hands back the label picked can't tell two alike.

use std::collections::HashMap;

/// `choices` (value, label) with a number after each label that's there already.
pub fn distinct(choices: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let taken: Vec<String> = choices.iter().map(|(_, label)| label.clone()).collect();
    choices
        .into_iter()
        .map(|(value, label)| {
            let count = seen.entry(label.clone()).or_default();
            *count += 1;
            if *count == 1 {
                return (value, label);
            }
            let numbered = loop {
                let numbered = format!("{label} ({count})");
                if !taken.contains(&numbered) {
                    break numbered;
                }
                *count += 1;
            };
            (value, numbered)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_alike_get_told_apart() {
        let choices = [("a", "Notes"), ("b", "Notes"), ("c", "Notes (2)"), ("d", "Notes"), ("e", "Paint")];
        let labels: Vec<String> = distinct(choices.map(|(v, l)| (v.to_string(), l.to_string())).into())
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        assert_eq!(labels, ["Notes", "Notes (3)", "Notes (2)", "Notes (4)", "Paint"]);
    }
}
