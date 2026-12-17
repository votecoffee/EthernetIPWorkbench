use crate::model::{Kind, Selection, Settings, Value};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const MAX_SAMPLES: usize = 32_768;

/// A time window over the selected numeric input of each accepted Class 1 packet.
#[derive(Clone, Copy, Debug)]
pub struct RollingInput {
    pub selection: Selection,
    pub window_ms: u32,
}

impl RollingInput {
    pub(crate) fn validate(self, settings: &Settings) -> Result<(), String> {
        if !(100..=10_000).contains(&self.window_ms) {
            return Err("Signal window must be 100–10,000 ms".into());
        }
        if self.selection.bit.is_some() || matches!(self.selection.kind, Kind::Bool | Kind::Utf8) {
            return Err("Signal statistics require a numeric field".into());
        }
        self.selection.validate(*settings.input_lengths()?.start())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SignalStats {
    pub samples: usize,
    pub mean: f64,
    pub peak_to_peak: Option<f64>,
    pub full_window: bool,
    pub capacity_limited: bool,
}

pub(super) struct Window {
    config: RollingInput,
    duration: Duration,
    samples: VecDeque<(Instant, f64)>,
    capacity: usize,
    first: Option<Instant>,
    last_eviction: Option<Instant>,
}

impl Window {
    pub(super) fn new(config: RollingInput, actual_rpi_us: u32) -> Self {
        let budget = (u64::from(config.window_ms) * 1000).div_ceil(u64::from(actual_rpi_us.max(1)));
        // Allow burst arrivals and faster input than the adapter's advertised interval.
        let capacity = (budget * 2 + 2).clamp(8, MAX_SAMPLES as u64) as usize;
        Self {
            config,
            duration: Duration::from_millis(config.window_ms.into()),
            samples: VecDeque::with_capacity(capacity),
            capacity,
            first: None,
            last_eviction: None,
        }
    }

    pub(super) fn record(&mut self, stamp: Instant, bytes: &[u8], gap: bool) {
        let value = match self.config.selection.decode(bytes) {
            Some(Value::Signed(value)) => value as f64,
            Some(Value::Unsigned(value)) => value as f64,
            Some(Value::Float32(value)) => f64::from(value),
            Some(Value::Float64(value)) => value,
            _ => f64::NAN,
        };
        if gap || !value.is_finite() {
            self.samples.clear();
            self.first = None;
            self.last_eviction = None;
        }
        if !value.is_finite() {
            return;
        }
        self.expire(stamp);
        if self.samples.is_empty() {
            self.first = Some(stamp);
            self.last_eviction = None;
        }
        if self.samples.len() == self.capacity {
            self.last_eviction = self.samples.pop_front().map(|(stamp, _)| stamp);
        }
        self.samples.push_back((stamp, value));
    }

    fn expire(&mut self, now: Instant) {
        while self
            .samples
            .front()
            .is_some_and(|(stamp, _)| now - *stamp >= self.duration)
        {
            self.samples.pop_front();
        }
    }

    /// Compute outside the per-packet branch at the ordinary diagnostics cadence.
    pub(super) fn snapshot(&mut self, now: Instant) -> Option<SignalStats> {
        self.expire(now);
        let samples = self.samples.len();
        if samples == 0 {
            return None;
        }
        let (min, max) = self
            .samples
            .iter()
            .map(|&(_, v)| v)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), v| {
                (min.min(v), max.max(v))
            });
        let scale = min.abs().max(max.abs());
        let mean = if scale == 0.0 {
            0.0
        } else {
            // Scaling preserves a finite mean even for full-range floating-point inputs.
            let sum: f64 = self.samples.iter().map(|&(_, v)| v / scale).sum();
            (sum / samples as f64 * scale).clamp(min, max)
        };
        let range = max - min;
        let capacity_limited = self
            .last_eviction
            .is_some_and(|stamp| now - stamp < self.duration);
        Some(SignalStats {
            samples,
            mean,
            peak_to_peak: (samples > 1 && range.is_finite()).then_some(range),
            full_window: !capacity_limited
                && self.first.is_some_and(|first| now - first >= self.duration),
            capacity_limited,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(actual_rpi: u32) -> Window {
        Window::new(
            RollingInput {
                selection: Selection {
                    kind: Kind::I16,
                    big_endian: true,
                    ..Selection::default()
                },
                window_ms: 100,
            },
            actual_rpi,
        )
    }

    #[test]
    fn counts_repeated_values_and_expires_by_packet_time() {
        let start = Instant::now();
        let mut history = window(8_000);
        for (ms, value) in [(0, 20_i16), (40, 10), (60, 10), (90, 16)] {
            history.record(
                start + Duration::from_millis(ms),
                &value.to_be_bytes(),
                false,
            );
        }
        let at = |ms| start + Duration::from_millis(ms);
        let warmup = history.snapshot(at(95)).unwrap();
        assert_eq!(warmup.samples, 4);
        assert!((warmup.mean - 14.0).abs() < 1e-12);
        assert_eq!(warmup.peak_to_peak, Some(10.0));
        assert!(!warmup.full_window);
        let stats = history.snapshot(at(100)).unwrap();
        assert_eq!(stats.samples, 3);
        assert!((stats.mean - 12.0).abs() < 1e-12);
        assert_eq!(stats.peak_to_peak, Some(6.0));
        assert!(stats.full_window);

        history.record(at(105), &(-12_i16).to_be_bytes(), true);
        let reset = history.snapshot(at(106)).unwrap();
        assert!(!reset.full_window);
        assert_eq!(
            (reset.samples, reset.mean, reset.peak_to_peak),
            (1, -12.0, None)
        );
        assert!(history.snapshot(at(205)).is_none());
    }

    #[test]
    fn marks_a_capacity_limited_time_window_and_recovers() {
        let start = Instant::now();
        let mut history = window(100_000);
        for ms in 0..=12 {
            history.record(
                start + Duration::from_millis(ms),
                &1_i16.to_be_bytes(),
                false,
            );
        }
        assert!(
            history
                .snapshot(start + Duration::from_millis(12))
                .unwrap()
                .capacity_limited
        );
        let now = start + Duration::from_millis(110);
        history.record(now, &1_i16.to_be_bytes(), false);
        let stats = history.snapshot(now).unwrap();
        assert!(stats.full_window);
        assert!(!stats.capacity_limited);
        assert_eq!(stats.peak_to_peak, Some(0.0));
    }
}
