//! Running statistics for the show latency, reported in the log.

use std::time::Duration;

/// Keeps the most recent samples and summarises them.
#[derive(Default)]
pub struct LatencyStats {
    samples: Vec<Duration>,
}

impl LatencyStats {
    const KEEP: usize = 100;

    pub fn record(&mut self, sample: Duration) {
        if self.samples.len() == Self::KEEP {
            self.samples.remove(0);
        }
        self.samples.push(sample);
    }

    /// "n=12 median=8.1 ms p90=11.0 ms max=14.2 ms" over the kept samples.
    pub fn summary(&self) -> String {
        let mut sorted = self.samples.clone();
        sorted.sort();
        let Some(&max) = sorted.last() else {
            return "n=0".into();
        };
        let at = |q: f64| sorted[((sorted.len() - 1) as f64 * q).round() as usize];
        format!("n={} median={} p90={} max={}", sorted.len(), ms(at(0.5)), ms(at(0.9)), ms(max))
    }
}

pub fn ms(duration: Duration) -> String {
    format!("{:.1} ms", duration.as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarises_recent_samples() {
        let mut stats = LatencyStats::default();
        assert_eq!(stats.summary(), "n=0");
        for n in 1..=10 {
            stats.record(Duration::from_millis(n));
        }
        assert_eq!(stats.summary(), "n=10 median=6.0 ms p90=9.0 ms max=10.0 ms");
        for _ in 0..200 {
            stats.record(Duration::from_millis(2));
        }
        assert_eq!(stats.summary(), "n=100 median=2.0 ms p90=2.0 ms max=2.0 ms");
    }
}
