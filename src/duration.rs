//! Lengths typed for timers, like `10m tea`, `1h30m`, `90` or `1:30`. Ported from Android
//! Oryx's `PhoneActions.parseDuration`, with the same rules.

/// Reads a length from the start of `raw` and returns it in whole seconds with the words after
/// it. A bare number counts `bare_unit` seconds per unit; `a:b` is minutes and seconds, `a:b:c`
/// adds hours.
pub fn parse_duration(raw: &str, bare_unit: u32) -> Option<(u32, String)> {
    let (seconds, rest) = parse_seconds(raw, bare_unit)?;
    // Kotlin's roundToInt: halves round up.
    let rounded = (seconds + 0.5).floor();
    (rounded >= 0.0 && rounded <= u32::MAX as f64).then_some((rounded as u32, rest))
}

fn parse_seconds(raw: &str, bare_unit: u32) -> Option<(f64, String)> {
    let s = raw.trim();
    if let Some(found) = clock(s) {
        return Some(found);
    }
    let mut rest = s;
    let mut total = 0.0;
    let mut found = false;
    while let Some((value, unit, after)) = amount_with_unit(rest) {
        total += value * unit;
        rest = after.trim_start();
        found = true;
    }
    if found {
        return Some((total, rest.to_string()));
    }
    // A bare number, alone or followed by words after a space.
    let (number, after) = number(s)?;
    let words = if after.is_empty() {
        ""
    } else if after.starts_with(char::is_whitespace) {
        after.trim()
    } else {
        return None;
    };
    Some((number * f64::from(bare_unit), words.to_string()))
}

/// `a:b` or `a:b:c`, with at most five digits before the first colon, then words after a space.
fn clock(s: &str) -> Option<(f64, String)> {
    let (time, words) = match s.find(char::is_whitespace) {
        Some(at) => (&s[..at], s[at..].trim()),
        None => (s, ""),
    };
    let parts: Vec<&str> = time.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let digits = |p: &str, max: usize| (1..=max).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    if !digits(parts[0], 5) || !parts[1..].iter().all(|p| digits(p, 2)) {
        return None;
    }
    let n: Vec<u32> = parts.iter().map(|p| p.parse().unwrap_or(0)).collect();
    let seconds = if n.len() == 2 { n[0] * 60 + n[1] } else { n[0] * 3600 + n[1] * 60 + n[2] };
    Some((f64::from(seconds), words.to_string()))
}

/// A number with an optional decimal part (`.` or `,`) at the start of `s`, and what follows.
fn number(s: &str) -> Option<(f64, &str)> {
    let whole = s.bytes().take_while(u8::is_ascii_digit).count();
    if whole == 0 {
        return None;
    }
    let mut end = whole;
    let bytes = s.as_bytes();
    if end < bytes.len() && (bytes[end] == b'.' || bytes[end] == b',') {
        let fraction = s[end + 1..].bytes().take_while(u8::is_ascii_digit).count();
        if fraction > 0 {
            end += 1 + fraction;
        }
    }
    let value = s[..end].replace(',', ".").parse().ok()?;
    Some((value, &s[end..]))
}

/// `10m`, `1.5 h`, `30 seconds`: a number, optional spaces, then a unit word that ends there.
fn amount_with_unit(s: &str) -> Option<(f64, f64, &str)> {
    let (value, after) = number(s)?;
    let after = after.trim_start();
    let word_len = after.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    let word = after[..word_len].to_ascii_lowercase();
    let unit = match word.as_str() {
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
        "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
        "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
        _ => return None,
    };
    Some((value, unit, &after[word_len..]))
}

/// "9:05" or "1:02:03" for time left on a running timer.
pub fn clock_text(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(raw: &str) -> Option<(u32, String)> {
        parse_duration(raw, 60)
    }

    #[test]
    fn units_and_words() {
        assert_eq!(p("10m tea"), Some((600, "tea".into())));
        assert_eq!(p("1h30m"), Some((5400, String::new())));
        assert_eq!(p("1h 30m pasta"), Some((5400, "pasta".into())));
        assert_eq!(p("90s"), Some((90, String::new())));
        assert_eq!(p("1,5 hours"), Some((5400, String::new())));
        assert_eq!(p("2 mins eggs"), Some((120, "eggs".into())));
    }

    #[test]
    fn bare_numbers_and_clocks() {
        assert_eq!(p("5"), Some((300, String::new())));
        assert_eq!(p("5 call mum"), Some((300, "call mum".into())));
        assert_eq!(p("1:30"), Some((90, String::new())));
        assert_eq!(p("1:02:03 bread"), Some((3723, "bread".into())));
        assert_eq!(parse_duration("1.5", 1), Some((2, String::new())));
    }

    #[test]
    fn not_lengths() {
        assert_eq!(p("tea"), None);
        assert_eq!(p(""), None);
        assert_eq!(p("10mx"), None);
        assert_eq!(p("10x"), None);
    }

    #[test]
    fn clock_text_shows_hours_only_when_needed() {
        assert_eq!(clock_text(545), "9:05");
        assert_eq!(clock_text(3723), "1:02:03");
    }
}
