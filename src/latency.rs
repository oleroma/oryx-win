//! How long things took, as the log writes it.

use std::time::Duration;

pub fn ms(duration: Duration) -> String {
    format!("{:.1} ms", duration.as_secs_f64() * 1000.0)
}
