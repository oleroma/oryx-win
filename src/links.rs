//! Links from places Oryx doesn't write itself: a web page's and a model's answer. Windows opens
//! anything it's handed, programs and settings too, so only web addresses go through.

/// `url` when it's a web address with a host; None for anything else, such as a file, a program
/// or a link to an app.
pub fn web(url: &str) -> Option<&str> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    if !["http", "https"].iter().any(|web| scheme.eq_ignore_ascii_case(web)) {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A written-out address has none of these: a browser started with it could take what follows
    // a quote for its own switches.
    let odd = |c: char| c.is_control() || c.is_whitespace() || "\"<>\\`".contains(c);
    (!host.is_empty() && !url.contains(odd)).then_some(url)
}

/// What Oryx's own script in a page says, without the `secret` it starts with: the page can send
/// messages too, but it can't know the secret.
pub fn own_message<'a>(secret: &str, message: &'a str) -> Option<&'a str> {
    message.strip_prefix(secret)?.strip_prefix(' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_go_through() {
        assert_eq!(web(" https://example.com/a?b#c "), Some("https://example.com/a?b#c"));
        assert_eq!(web("HTTP://example.com"), Some("HTTP://example.com"));
        for bad in [
            "",
            "calc.exe",
            r"C:\Windows\System32\calc.exe",
            r"\\evil\share\run.exe",
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:privacy",
            "shell:AppsFolder\\x",
            "javascript:alert(1)",
            "https:calc.exe",
            "https://",
            "https:///etc",
            "https://a\n.com",
            r#"https://x:p" --some-switch "y"#,
            r"https:\\x\y",
        ] {
            assert_eq!(web(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_page_cannot_speak_for_oryx() {
        assert_eq!(own_message("s3cret", "s3cret tab https://a.b"), Some("tab https://a.b"));
        assert_eq!(own_message("s3cret", "gesture"), None);
        assert_eq!(own_message("s3cret", "s3cretgesture"), None);
    }
}
