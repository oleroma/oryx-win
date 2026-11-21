//! Works out typed math like `12*3+4`, `(2+3)^2`, `200*15%`, `√16` or `7÷2=`. Ported from
//! Android Oryx's `Calculator.kt`. Only text that is math and nothing else counts, with at least
//! one operation, so a plain number or an app name never shows an answer. `x`, `×` and `·`
//! multiply, `÷` and `:` divide, and a comma works as the decimal point.

const SQRT: char = '√';
const PI: char = 'π';

/// The answer as it is shown and copied, or None when `text` isn't math.
pub fn answer(text: &str) -> Option<String> {
    let tokens = tokenize(text)?;
    let mut parser = Parser { t: &tokens, pos: 0, operations: 0 };
    let value = parser.expression()?;
    if parser.pos != tokens.len() || parser.operations == 0 || !value.is_finite() {
        return None;
    }
    Some(format(value))
}

fn tokenize(raw: &str) -> Option<Vec<char>> {
    let text = raw.trim();
    let text = text.strip_suffix('=').unwrap_or(text).trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    let text = text.replace("sqrt", "√").replace("pi", "π");
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match c {
            ' ' => {}
            '0'..='9' | '.' | '+' | '-' | '*' | '/' | '^' | '%' | '(' | ')' | SQRT | PI => out.push(c),
            ',' => out.push('.'),
            'x' | '×' | '·' => out.push('*'),
            '÷' | ':' => out.push('/'),
            '−' => out.push('-'),
            _ => return None,
        }
    }
    Some(out)
}

struct Parser<'a> {
    t: &'a [char],
    pos: usize,
    operations: u32,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.t.get(self.pos).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.pos += 1;
        }
        found
    }

    fn expression(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        loop {
            v = if self.eat('+') {
                v + self.term()?
            } else if self.eat('-') {
                v - self.term()?
            } else {
                return Some(v);
            };
            self.operations += 1;
        }
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            v = if self.eat('*') {
                v * self.unary()?
            } else if self.eat('/') {
                v / self.unary()?
            } else if matches!(self.peek(), Some('(' | PI | SQRT)) {
                // "2(3+4)" and "2π" multiply.
                v * self.unary()?
            } else {
                return Some(v);
            };
            self.operations += 1;
        }
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            Some(-self.unary()?)
        } else if self.eat('+') {
            self.unary()
        } else {
            self.power()
        }
    }

    /// Right-associative, so 2^3^2 is 2^9; binds tighter than a leading minus, so -2^2 is -4.
    fn power(&mut self) -> Option<f64> {
        let base = self.postfix()?;
        if !self.eat('^') {
            return Some(base);
        }
        self.operations += 1;
        Some(base.powf(self.unary()?))
    }

    fn postfix(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        while self.eat('%') {
            v /= 100.0;
            self.operations += 1;
        }
        Some(v)
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let v = self.expression()?;
            self.eat(')'); // A missing closing bracket at the end is fine while typing.
            return Some(v);
        }
        if self.eat(SQRT) {
            self.operations += 1;
            return Some(self.unary()?.sqrt());
        }
        if self.eat(PI) {
            return Some(std::f64::consts::PI);
        }
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.pos += 1;
        }
        let number: String = self.t[start..self.pos].iter().collect();
        // Kotlin's toDoubleOrNull refuses "", "." and "1.2.3", as Rust's parse does.
        number.parse().ok()
    }
}

/// At most 12 significant digits, without trailing zeros or exponent notation for everyday sizes.
pub(crate) fn format(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    // "d.ddddddddddde±x": 12 significant digits, rounded.
    let sci = format!("{value:.11e}");
    let (mantissa, exp) = sci.split_once('e').expect("exponent notation");
    let exp: i32 = exp.parse().expect("an exponent");
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let sign = if negative { "-" } else { "" };
    if !(-6..15).contains(&exp) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { String::new() } else { format!(".{rest}") };
        return format!("{sign}{first}{rest}e{exp}");
    }
    let point = exp + 1; // digits before the decimal point
    let plain = if point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else if point as usize >= digits.len() {
        format!("{digits}{}", "0".repeat(point as usize - digits.len()))
    } else {
        format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
    };
    format!("{sign}{plain}")
}

#[cfg(test)]
mod tests {
    use super::answer;

    #[test]
    fn math() {
        assert_eq!(answer("12+4").as_deref(), Some("16"));
        assert_eq!(answer("2+3*4").as_deref(), Some("14"));
        assert_eq!(answer("(2+3)^2").as_deref(), Some("25"));
        assert_eq!(answer("2^3^2").as_deref(), Some("512"));
        assert_eq!(answer("-2^2").as_deref(), Some("-4"));
        assert_eq!(answer("7÷2=").as_deref(), Some("3.5"));
        assert_eq!(answer("3x4").as_deref(), Some("12"));
        assert_eq!(answer("0.1+0.2").as_deref(), Some("0.3"));
        assert_eq!(answer("2,5 * 1,5").as_deref(), Some("3.75"));
        assert_eq!(answer("200*15%").as_deref(), Some("30"));
        assert_eq!(answer("√16").as_deref(), Some("4"));
        assert_eq!(answer("sqrt(9)*2").as_deref(), Some("6"));
        assert_eq!(answer("2(3+4)").as_deref(), Some("14"));
        assert_eq!(answer("(2+3").as_deref(), Some("5"));
        assert_eq!(answer("12*7").as_deref(), Some("84"));
    }

    #[test]
    fn not_math() {
        for text in ["", "42", "-5", "youtube", "how to cook 2+2", "2+", "1/0", "1.2.3+1", "x"] {
            assert_eq!(answer(text), None, "{text}");
        }
    }

    #[test]
    fn formats_like_android() {
        assert_eq!(answer("1/3").as_deref(), Some("0.333333333333"));
        assert_eq!(answer("10^15*1.5").as_deref(), Some("1.5e15"));
        assert_eq!(answer("10^14*2").as_deref(), Some("200000000000000"));
        assert_eq!(answer("1/10^7").as_deref(), Some("1e-7"));
        assert_eq!(answer("1/10^6").as_deref(), Some("0.000001"));
        assert_eq!(answer("2-5").as_deref(), Some("-3"));
        assert_eq!(answer("2*pi").as_deref(), Some("6.28318530718"));
    }
}
