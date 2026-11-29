//! The phone user agent a narrow page popup asks for, so sites send their mobile pages.

/// The browser's own user agent as a phone's: Android instead of Windows, a mobile Safari
/// token, and Edge's Android name, keeping the browser's versions.
pub fn mobile(desktop: &str) -> String {
    let mut agent = match (desktop.find('('), desktop.find(')')) {
        (Some(open), Some(close)) if open < close => {
            format!("{}(Linux; Android 10; K){}", &desktop[..open], &desktop[close + 1..])
        }
        _ => desktop.to_string(),
    };
    if !agent.contains("Mobile") {
        agent = agent.replacen(" Safari/", " Mobile Safari/", 1);
    }
    agent.replacen(" Edg/", " EdgA/", 1)
}

/// Whether a page `width` wide shows the mobile site, now showing it or not: below `below`
/// it turns mobile, and it turns back only past `below + slack`, so a width dragged round the
/// line doesn't reload the page back and forth. A `below` of 0 never does.
pub fn wants_mobile(width: f32, below: f32, slack: f32, now: bool) -> bool {
    if below <= 0.0 {
        return false;
    }
    if now { width < below + slack } else { width < below }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_the_desktop_agent_into_a_phone() {
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                    Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";
        assert_eq!(
            mobile(edge),
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/131.0.0.0 Mobile Safari/537.36 EdgA/131.0.0.0"
        );
        assert_eq!(mobile("plain"), "plain");
    }

    #[test]
    fn switches_with_some_slack() {
        assert!(!wants_mobile(500.0, 0.0, 24.0, false));
        assert!(wants_mobile(500.0, 560.0, 24.0, false));
        assert!(!wants_mobile(570.0, 560.0, 24.0, false));
        assert!(wants_mobile(570.0, 560.0, 24.0, true));
        assert!(!wants_mobile(590.0, 560.0, 24.0, true));
    }
}
