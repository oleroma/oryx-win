//! Daily exchange rates for currency conversion, as Android Oryx gets them: about 300 currencies,
//! crypto included, from the free currency-api (github.com/fawazahmed0/exchange-api) on either of
//! its two mirrors, else the European Central Bank's 30. Fetching and keeping them is in
//! `win/rates.rs`; this reads what the sources answer.

use std::collections::HashMap;

/// Rates per euro by uppercase ISO code. EUR itself isn't listed: it is 1.
pub type Rates = HashMap<String, f64>;

/// The currency-api's two mirrors, tried in order, as (host, path).
pub const MIRRORS: &[(&str, &str)] = &[
    ("cdn.jsdelivr.net", "/npm/@fawazahmed0/currency-api@latest/v1/currencies/eur.min.json"),
    ("latest.currency-api.pages.dev", "/v1/currencies/eur.min.json"),
];

/// The ECB's daily reference rates, when both mirrors fail.
pub const ECB: (&str, &str) = ("www.ecb.europa.eu", "/stats/eurofxref/eurofxref-daily.xml");

/// Rates are fetched again once they are this old.
pub const MAX_AGE_SECS: u64 = 24 * 60 * 60;

/// `{"date": "...", "eur": {"usd": 1.08, "btc": 0.0000112, ...}}`; three-letter codes only.
/// None unless it lists enough currencies to be the real thing.
pub fn from_currency_api(body: &[u8]) -> Option<Rates> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let rates: Rates = value
        .get("eur")?
        .as_object()?
        .iter()
        .filter(|(code, _)| code.len() == 3 && code.bytes().all(|b| b.is_ascii_lowercase()))
        .filter_map(|(code, rate)| Some((code.to_uppercase(), rate.as_f64().filter(|r| r.is_finite() && *r > 0.0)?)))
        .collect();
    (rates.len() > 50).then_some(rates)
}

/// `<Cube currency='USD' rate='1.0812'/>` lines from the ECB's XML.
pub fn from_ecb(body: &[u8]) -> Option<Rates> {
    let text = std::str::from_utf8(body).ok()?;
    let rates: Rates = text
        .split("currency=")
        .skip(1)
        .filter_map(|part| {
            let code = part.get(1..4)?;
            let rate = part.split("rate=").nth(1)?;
            let rate: f64 = rate.get(1..)?.split(['\'', '"']).next()?.parse().ok()?;
            (code.bytes().all(|b| b.is_ascii_uppercase()) && rate.is_finite() && rate > 0.0)
                .then(|| (code.to_string(), rate))
        })
        .collect();
    (!rates.is_empty()).then_some(rates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_currency_api() {
        // 78 made-up codes "aax" … "czx", enough to count as a real list.
        let eur: Vec<String> = (b'a'..=b'c')
            .flat_map(|a| (b'a'..=b'z').map(move |b| format!("\"{}{}x\": 2.0", a as char, b as char)))
            .collect();
        let body = format!(
            "{{\"date\":\"2026-11-23\",\"eur\":{{\"usd\":1.08,\"btc\":0.0000112,\"1inch\":4.0,{}}}}}",
            eur.join(",")
        );
        let rates = from_currency_api(body.as_bytes()).unwrap();
        assert_eq!(rates["USD"], 1.08);
        assert_eq!(rates["BTC"], 0.0000112);
        assert!(!rates.contains_key("1INCH"));
        assert_eq!(from_currency_api(br#"{"eur":{"usd":1.08}}"#), None);
        assert_eq!(from_currency_api(b"<html>"), None);
    }

    #[test]
    fn reads_the_ecb() {
        let body = br#"<Cube time='2026-11-21'>
            <Cube currency='USD' rate='1.0812'/>
            <Cube currency="JPY" rate="163.5"/>
        </Cube>"#;
        let rates = from_ecb(body).unwrap();
        assert_eq!(rates.len(), 2);
        assert_eq!(rates["USD"], 1.0812);
        assert_eq!(rates["JPY"], 163.5);
        assert_eq!(from_ecb(b"nothing"), None);
    }
}
