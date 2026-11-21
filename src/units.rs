//! Converts typed amounts between units, offline: `5 km in mi`, `70f to c`, `2.5 cups in ml`,
//! `100 km/h mph`. Only text that is a number, a unit, an optional `in`/`to`/`as`/`=` and a
//! second unit of the same kind counts, so ordinary sentences never show an answer. US cups,
//! pints, quarts and gallons. KB, MB… are powers of 1000, KiB, MiB… powers of 1024.

/// What a unit measures. Only units of the same kind convert.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Length,
    Mass,
    Volume,
    Area,
    Speed,
    Time,
    Temperature,
    Data,
    Energy,
}

/// A unit: its kind, the name shown in answers, and how it maps to its kind's base unit
/// (`base = value * factor + offset`; only temperatures have an offset).
struct Unit {
    kind: Kind,
    shown: &'static str,
    factor: f64,
    offset: f64,
    names: &'static [&'static str],
}

const fn unit(kind: Kind, shown: &'static str, factor: f64, names: &'static [&'static str]) -> Unit {
    Unit { kind, shown, factor, offset: 0.0, names }
}

use Kind::*;

const UNITS: &[Unit] = &[
    // Length, in metres.
    unit(Length, "mm", 0.001, &["mm", "millimeter", "millimeters", "millimetre", "millimetres"]),
    unit(Length, "cm", 0.01, &["cm", "centimeter", "centimeters", "centimetre", "centimetres"]),
    unit(Length, "m", 1.0, &["m", "meter", "meters", "metre", "metres"]),
    unit(Length, "km", 1000.0, &["km", "kilometer", "kilometers", "kilometre", "kilometres"]),
    unit(Length, "in", 0.0254, &["in", "inch", "inches", "\""]),
    unit(Length, "ft", 0.3048, &["ft", "foot", "feet", "'"]),
    unit(Length, "yd", 0.9144, &["yd", "yard", "yards"]),
    unit(Length, "mi", 1609.344, &["mi", "mile", "miles"]),
    unit(Length, "nmi", 1852.0, &["nmi", "nautical mile", "nautical miles"]),
    // Mass, in kilograms.
    unit(Mass, "mg", 1e-6, &["mg", "milligram", "milligrams"]),
    unit(Mass, "g", 0.001, &["g", "gram", "grams", "gr"]),
    unit(Mass, "kg", 1.0, &["kg", "kilo", "kilos", "kilogram", "kilograms"]),
    unit(Mass, "t", 1000.0, &["t", "tonne", "tonnes", "ton", "tons"]),
    unit(Mass, "oz", 0.028349523125, &["oz", "ounce", "ounces"]),
    unit(Mass, "lb", 0.45359237, &["lb", "lbs", "pound", "pounds"]),
    unit(Mass, "st", 6.35029318, &["st", "stone", "stones"]),
    // Volume, in litres.
    unit(Volume, "ml", 0.001, &["ml", "milliliter", "milliliters", "millilitre", "millilitres"]),
    unit(Volume, "cl", 0.01, &["cl", "centiliter", "centiliters", "centilitre", "centilitres"]),
    unit(Volume, "dl", 0.1, &["dl", "deciliter", "deciliters", "decilitre", "decilitres"]),
    unit(Volume, "l", 1.0, &["l", "liter", "liters", "litre", "litres"]),
    unit(Volume, "m³", 1000.0, &["m3", "m³", "cubic meter", "cubic meters", "cubic metre", "cubic metres"]),
    unit(Volume, "tsp", 0.00492892159375, &["tsp", "teaspoon", "teaspoons"]),
    unit(Volume, "tbsp", 0.01478676478125, &["tbsp", "tablespoon", "tablespoons"]),
    unit(Volume, "fl oz", 0.0295735295625, &["fl oz", "floz", "fluid ounce", "fluid ounces"]),
    unit(Volume, "cups", 0.2365882365, &["cup", "cups"]),
    unit(Volume, "pt", 0.473176473, &["pt", "pint", "pints"]),
    unit(Volume, "qt", 0.946352946, &["qt", "quart", "quarts"]),
    unit(Volume, "gal", 3.785411784, &["gal", "gallon", "gallons"]),
    // Area, in square metres.
    unit(Area, "cm²", 1e-4, &["cm2", "cm²", "sq cm"]),
    unit(
        Area,
        "m²",
        1.0,
        &["m2", "m²", "sq m", "sqm", "square meter", "square meters", "square metre", "square metres"],
    ),
    unit(
        Area,
        "km²",
        1e6,
        &["km2", "km²", "sq km", "square kilometer", "square kilometers", "square kilometre", "square kilometres"],
    ),
    unit(Area, "ha", 1e4, &["ha", "hectare", "hectares"]),
    unit(Area, "acres", 4046.8564224, &["ac", "acre", "acres"]),
    unit(Area, "ft²", 0.09290304, &["ft2", "ft²", "sq ft", "sqft", "square foot", "square feet"]),
    unit(Area, "mi²", 2589988.110336, &["mi2", "mi²", "sq mi", "square mile", "square miles"]),
    // Speed, in metres per second.
    unit(Speed, "m/s", 1.0, &["m/s", "mps"]),
    unit(Speed, "km/h", 1.0 / 3.6, &["km/h", "kmh", "kph", "kmph"]),
    unit(Speed, "mph", 0.44704, &["mph", "mi/h"]),
    unit(Speed, "kn", 1852.0 / 3600.0, &["kn", "kt", "knot", "knots"]),
    // Time, in seconds.
    unit(Time, "ms", 0.001, &["ms", "millisecond", "milliseconds"]),
    unit(Time, "s", 1.0, &["s", "sec", "secs", "second", "seconds"]),
    unit(Time, "min", 60.0, &["min", "mins", "minute", "minutes"]),
    unit(Time, "h", 3600.0, &["h", "hr", "hrs", "hour", "hours"]),
    unit(Time, "days", 86400.0, &["d", "day", "days"]),
    unit(Time, "weeks", 604800.0, &["wk", "week", "weeks"]),
    unit(Time, "years", 31557600.0, &["yr", "yrs", "year", "years"]),
    // Temperature, in kelvin.
    Unit { kind: Temperature, shown: "°C", factor: 1.0, offset: 273.15, names: &["c", "°c", "celsius"] },
    Unit {
        kind: Temperature,
        shown: "°F",
        factor: 5.0 / 9.0,
        offset: 459.67 * 5.0 / 9.0,
        names: &["f", "°f", "fahrenheit"],
    },
    unit(Temperature, "K", 1.0, &["k", "kelvin"]),
    // Data, in bytes.
    unit(Data, "B", 1.0, &["b", "byte", "bytes"]),
    unit(Data, "KB", 1e3, &["kb", "kilobyte", "kilobytes"]),
    unit(Data, "MB", 1e6, &["mb", "megabyte", "megabytes"]),
    unit(Data, "GB", 1e9, &["gb", "gigabyte", "gigabytes"]),
    unit(Data, "TB", 1e12, &["tb", "terabyte", "terabytes"]),
    unit(Data, "KiB", 1024.0, &["kib"]),
    unit(Data, "MiB", 1048576.0, &["mib"]),
    unit(Data, "GiB", 1073741824.0, &["gib"]),
    unit(Data, "TiB", 1099511627776.0, &["tib"]),
    // Energy, in joules.
    unit(Energy, "J", 1.0, &["j", "joule", "joules"]),
    unit(Energy, "kJ", 1000.0, &["kj", "kilojoule", "kilojoules"]),
    unit(Energy, "cal", 4.184, &["cal", "calorie", "calories"]),
    unit(Energy, "kcal", 4184.0, &["kcal", "kilocalorie", "kilocalories"]),
    unit(Energy, "Wh", 3600.0, &["wh"]),
    unit(Energy, "kWh", 3.6e6, &["kwh"]),
];

/// Words between the two units, all optional.
const JOINS: &[&str] = &["in", "to", "as", "into", "=", "->", "→"];

/// A worked out conversion: `value` is what Return copies, `shown` what the launcher shows.
#[derive(Debug, PartialEq)]
pub struct Conversion {
    pub value: String,
    pub unit: &'static str,
}

impl Conversion {
    pub fn shown(&self) -> String {
        format!("{} {}", self.value, self.unit)
    }
}

/// The conversion `text` asks for, or None when it isn't one.
pub fn convert(text: &str) -> Option<Conversion> {
    let text = text.trim().trim_end_matches(['=', '?']).trim().to_lowercase();
    let (amount, rest) = split_number(&text)?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    // "5 in in cm": try each place the words could split into the two units.
    for at in 1..words.len() {
        let to_words = match words[at] {
            // "5 km in" while typing: "in" is the join here, not inches.
            join if JOINS.contains(&join) && at + 1 == words.len() => continue,
            join if JOINS.contains(&join) => &words[at + 1..],
            _ => &words[at..],
        };
        let (Some(from), Some(to)) = (find(&words[..at].join(" ")), find(&to_words.join(" "))) else { continue };
        if from.kind != to.kind {
            continue;
        }
        let base = amount * from.factor + from.offset;
        let value = (base - to.offset) / to.factor;
        if !value.is_finite() {
            return None;
        }
        return Some(Conversion { value: crate::calc::format(round(value)), unit: to.shown });
    }
    None
}

/// The number at the start of `text` (a comma works as the decimal point) and the text after it.
fn split_number(text: &str) -> Option<(f64, &str)> {
    let end = text
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || c == ',' || (i == 0 && c == '-')))
        .map_or(text.len(), |(i, _)| i);
    let amount = text[..end].replace(',', ".").parse().ok()?;
    Some((amount, &text[end..]))
}

fn find(name: &str) -> Option<&'static Unit> {
    let name = name.trim();
    UNITS.iter().find(|unit| unit.names.contains(&name))
}

/// Six significant digits, plenty for a conversion and free of float noise.
fn round(value: f64) -> f64 {
    if value == 0.0 {
        return 0.0;
    }
    let scale = 10f64.powi(5 - value.abs().log10().floor() as i32);
    (value * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::convert;

    fn shown(text: &str) -> Option<String> {
        convert(text).map(|c| c.shown())
    }

    #[test]
    fn converts() {
        assert_eq!(shown("5 km in mi").as_deref(), Some("3.10686 mi"));
        assert_eq!(shown("5km to mi").as_deref(), Some("3.10686 mi"));
        assert_eq!(shown("1 mi km").as_deref(), Some("1.60934 km"));
        assert_eq!(shown("70f in c").as_deref(), Some("21.1111 °C"));
        assert_eq!(shown("100 °C to °F").as_deref(), Some("212 °F"));
        assert_eq!(shown("0 k in c").as_deref(), Some("-273.15 °C"));
        assert_eq!(shown("-40 c to f").as_deref(), Some("-40 °F"));
        assert_eq!(shown("2,5 cups in ml").as_deref(), Some("591.471 ml"));
        assert_eq!(shown("100 km/h in mph").as_deref(), Some("62.1371 mph"));
        assert_eq!(shown("6 ft in cm").as_deref(), Some("182.88 cm"));
        assert_eq!(shown("5 in in cm").as_deref(), Some("12.7 cm"));
        assert_eq!(shown("1 fl oz to ml").as_deref(), Some("29.5735 ml"));
        assert_eq!(shown("90 min in h").as_deref(), Some("1.5 h"));
        assert_eq!(shown("1 GiB in MB").as_deref(), Some("1073.74 MB"));
        assert_eq!(shown("150 lbs in kg").as_deref(), Some("68.0389 kg"));
        assert_eq!(shown("1 acre in m2").as_deref(), Some("4046.86 m²"));
        assert_eq!(shown("500 kcal in kJ=").as_deref(), Some("2092 kJ"));
        assert_eq!(shown("1000 m in km").as_deref(), Some("1 km"));
        assert_eq!(shown("0.001 mm in m").as_deref(), Some("0.000001 m"));
    }

    #[test]
    fn copies_the_number_only() {
        assert_eq!(convert("1 km in m").unwrap().value, "1000");
    }

    #[test]
    fn not_conversions() {
        for text in [
            "",
            "5",
            "5 km",
            "5 km in",
            "km in mi",
            "5 kg in km",
            "5 in a row",
            "1 in 10",
            "2 m to go",
            "chrome",
            "3 days",
        ] {
            assert_eq!(shown(text), None, "{text}");
        }
    }
}
