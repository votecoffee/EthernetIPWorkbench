use crate::model::{Kind, Selection, Settings, Value};
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    time::{Duration, Instant},
};

const MAX_SAMPLES: usize = 32_768;
pub const MIN_SIGNAL_WINDOW_MS: u32 = 100;
pub const MAX_SIGNAL_WINDOW_MS: u32 = 10_000;

fn validate_window(window_ms: u32) -> Result<(), String> {
    if (MIN_SIGNAL_WINDOW_MS..=MAX_SIGNAL_WINDOW_MS).contains(&window_ms) {
        Ok(())
    } else {
        Err("Signal window must be 100–10,000 ms".into())
    }
}

/// A time window over the selected numeric input of each accepted Class 1 packet.
#[derive(Clone, Copy, Debug)]
pub struct RollingInput {
    pub selection: Selection,
    pub window_ms: u32,
}

impl RollingInput {
    pub(crate) fn validate(self, settings: &Settings) -> Result<(), String> {
        validate_window(self.window_ms)?;
        if self.selection.bit.is_some() || matches!(self.selection.kind, Kind::Bool | Kind::Utf8) {
            return Err("Signal statistics require a numeric field".into());
        }
        self.selection.validate(*settings.input_lengths()?.start())
    }
}

pub(super) struct Control {
    pub(super) selection: Selection,
    window_ms: AtomicU32,
}

impl Control {
    pub(super) fn new(input: RollingInput) -> Self {
        Self {
            selection: input.selection,
            window_ms: AtomicU32::new(input.window_ms),
        }
    }

    pub(super) fn window_ms(&self) -> u32 {
        self.window_ms.load(Relaxed)
    }

    pub(super) fn set_window_ms(&self, window_ms: u32) -> Result<(), String> {
        validate_window(window_ms)?;
        self.window_ms.store(window_ms, Relaxed);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SignalStats {
    pub window_ms: u32,
    pub samples: usize,
    pub mean: f64,
    pub peak_to_peak: Option<f64>,
    pub full_window: bool,
    pub capacity_limited: bool,
}

pub(super) struct Window {
    selection: Selection,
    samples: VecDeque<(Instant, f64)>,
    capacity: usize,
    first: Option<Instant>,
    last_eviction: Option<Instant>,
}

impl Window {
    pub(super) fn new(selection: Selection, actual_rpi_us: u32) -> Self {
        let budget =
            (u64::from(MAX_SIGNAL_WINDOW_MS) * 1000).div_ceil(u64::from(actual_rpi_us.max(1)));
        // Allow burst arrivals and faster input than the adapter's advertised interval.
        let capacity = (budget * 2 + 2).clamp(8, MAX_SAMPLES as u64) as usize;
        Self {
            selection,
            samples: VecDeque::with_capacity(capacity),
            capacity,
            first: None,
            last_eviction: None,
        }
    }

    pub(super) fn record(&mut self, stamp: Instant, bytes: &[u8], gap: bool) {
        let value = match self.selection.decode(bytes) {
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
        while self.samples.front().is_some_and(|(stamp, _)| {
            now - *stamp >= Duration::from_millis(MAX_SIGNAL_WINDOW_MS.into())
        }) {
            self.samples.pop_front();
        }
    }

    /// Compute outside the per-packet branch at the ordinary diagnostics cadence.
    pub(super) fn snapshot(&self, now: Instant, window_ms: u32) -> Option<SignalStats> {
        let duration = Duration::from_millis(window_ms.into());
        let values = self
            .samples
            .iter()
            .rev()
            .take_while(|(stamp, _)| now - *stamp < duration)
            .map(|&(_, value)| value);
        let (samples, min, max) = values.clone().fold(
            (0, f64::INFINITY, f64::NEG_INFINITY),
            |(count, min, max), value| (count + 1, min.min(value), max.max(value)),
        );
        if samples == 0 {
            return None;
        }
        let scale = min.abs().max(max.abs());
        let mean = if scale == 0.0 {
            0.0
        } else {
            // Scaling preserves a finite mean even for full-range floating-point inputs.
            let sum: f64 = values.map(|value| value / scale).sum();
            (sum / samples as f64 * scale).clamp(min, max)
        };
        let range = max - min;
        let capacity_limited = self
            .last_eviction
            .is_some_and(|stamp| now - stamp < duration);
        Some(SignalStats {
            window_ms,
            samples,
            mean,
            peak_to_peak: (samples > 1 && range.is_finite()).then_some(range),
            full_window: !capacity_limited
                && self.first.is_some_and(|first| now - first >= duration),
            capacity_limited,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(actual_rpi: u32) -> Window {
        Window::new(
            Selection {
                kind: Kind::I16,
                big_endian: true,
                ..Selection::default()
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
        let warmup = history.snapshot(at(95), 100).unwrap();
        assert_eq!(warmup.samples, 4);
        assert!((warmup.mean - 14.0).abs() < 1e-12);
        assert_eq!(warmup.peak_to_peak, Some(10.0));
        assert!(!warmup.full_window);
        let stats = history.snapshot(at(100), 100).unwrap();
        assert_eq!(stats.samples, 3);
        assert!((stats.mean - 12.0).abs() < 1e-12);
        assert_eq!(stats.peak_to_peak, Some(6.0));
        assert!(stats.full_window);
        let expanded = history.snapshot(at(100), 200).unwrap();
        assert_eq!(expanded.window_ms, 200);
        assert_eq!(expanded.samples, 4);
        assert_eq!(expanded.peak_to_peak, Some(10.0));
        assert!(!expanded.full_window);
        assert_eq!(history.snapshot(at(100), 100).unwrap().samples, 3);

        history.record(at(105), &(-12_i16).to_be_bytes(), true);
        let reset = history.snapshot(at(106), 100).unwrap();
        assert!(!reset.full_window);
        assert_eq!(
            (reset.samples, reset.mean, reset.peak_to_peak),
            (1, -12.0, None)
        );
        assert!(history.snapshot(at(205), 100).is_none());
    }

    #[test]
    fn marks_a_capacity_limited_time_window_and_recovers() {
        let start = Instant::now();
        let mut history = window(100_000);
        history.capacity = 8;
        for ms in 0..=12 {
            history.record(
                start + Duration::from_millis(ms),
                &1_i16.to_be_bytes(),
                false,
            );
        }
        assert!(
            history
                .snapshot(start + Duration::from_millis(12), 100)
                .unwrap()
                .capacity_limited
        );
        let now = start + Duration::from_millis(110);
        history.record(now, &1_i16.to_be_bytes(), false);
        let stats = history.snapshot(now, 100).unwrap();
        assert!(stats.full_window);
        assert!(!stats.capacity_limited);
        assert_eq!(stats.peak_to_peak, Some(0.0));
    }
}
