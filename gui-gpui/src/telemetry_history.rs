//! Sample the selected tracker's feed at its arrival time and keep a rolling history.
use crate::protocol::Tracker;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

pub const WINDOW: Duration = Duration::from_secs(30);
const MIN_INTERVAL: Duration = Duration::from_millis(100);
pub const MAX_SEGMENT_GAP: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Metric {
    #[default]
    Rotation,
    RawRotation,
    Acceleration,
    LinearAcceleration,
    Signal,
    PacketLoss,
}

impl Metric {
    pub const ALL: [Self; 6] = [
        Self::Rotation,
        Self::RawRotation,
        Self::Acceleration,
        Self::LinearAcceleration,
        Self::Signal,
        Self::PacketLoss,
    ];

    pub fn axes(self) -> &'static [&'static str] {
        match self {
            Self::Signal | Self::PacketLoss => &[""],
            _ => &["X", "Y", "Z"],
        }
    }

    pub fn angular(self) -> bool {
        matches!(self, Self::Rotation | Self::RawRotation)
    }

    pub fn bounds(self, samples: &[Sample]) -> (f32, f32) {
        let initial = match self {
            Self::Rotation | Self::RawRotation => return (-180., 180.),
            Self::Signal => (-100_f32, -30_f32),
            Self::PacketLoss => (0., 5.),
            _ => (-2., 2.),
        };
        samples
            .iter()
            .filter_map(|s| s.values(self))
            .flat_map(|v| v.into_iter().take(self.axes().len()))
            .fold(initial, |(low, high), v| {
                (low.min(v.floor()), high.max(v.ceil()))
            })
    }
}

#[derive(Clone, Copy)]
pub struct Sample {
    pub at: Instant,
    rotation: Option<[f32; 3]>,
    raw_rotation: Option<[f32; 3]>,
    acceleration: Option<[f32; 3]>,
    linear_acceleration: Option<[f32; 3]>,
    signal: Option<f32>,
    loss: Option<f32>,
}

impl Sample {
    pub fn values(&self, metric: Metric) -> Option<[f32; 3]> {
        match metric {
            Metric::Rotation => self.rotation,
            Metric::RawRotation => self.raw_rotation,
            Metric::Acceleration => self.acceleration,
            Metric::LinearAcceleration => self.linear_acceleration,
            Metric::Signal => self.signal.map(|v| [v, 0., 0.]),
            Metric::PacketLoss => self.loss.map(|v| [v, 0., 0.]),
        }
    }
}

#[derive(Default)]
pub struct History {
    samples: VecDeque<Sample>,
    session: Option<u64>,
    last_seen: Option<Instant>,
}

impl History {
    pub fn observe(&mut self, session: u64, at: Instant, tracker: Option<&Tracker>) {
        if self.session != Some(session) {
            self.samples.clear();
            self.last_seen = None;
            self.session = Some(session);
        }
        if self.last_seen.is_some_and(|last| at <= last) {
            return;
        }
        self.last_seen = Some(at);
        while self
            .samples
            .front()
            .is_some_and(|sample| at.duration_since(sample.at) > WINDOW)
        {
            self.samples.pop_front();
        }
        // A missing tracker breaks the graph immediately, including between regular samples.
        let tracker =
            tracker.filter(|t| t.status == solarxr_protocol::datatypes::TrackerStatus::OK.0);
        if tracker.is_some()
            && self
                .samples
                .back()
                .is_some_and(|last| at.duration_since(last.at) < MIN_INTERVAL)
        {
            return;
        }
        if tracker.is_none()
            && self
                .samples
                .back()
                .is_none_or(|last| Metric::ALL.iter().all(|m| last.values(*m).is_none()))
        {
            return;
        }
        let vector = |v: [f32; 3]| v.iter().all(|n| n.is_finite()).then_some(v);
        self.samples.push_back(Sample {
            at,
            rotation: tracker
                .and_then(|t| t.reference_rotation.or(t.rotation))
                .and_then(euler_yzx),
            raw_rotation: tracker.and_then(|t| t.raw_rotation).and_then(euler_yzx),
            acceleration: tracker.and_then(|t| t.acceleration).and_then(vector),
            linear_acceleration: tracker.and_then(|t| t.linear_acceleration).and_then(vector),
            signal: tracker.and_then(|t| t.rssi).map(f32::from),
            loss: tracker
                .and_then(|t| t.packet_loss)
                .filter(|v| (0. ..=1.).contains(v))
                .map(|v| v * 100.),
        });
    }

    pub fn window(&self, now: Instant) -> impl Iterator<Item = Sample> + '_ {
        self.samples
            .iter()
            .copied()
            .filter(move |s| now.saturating_duration_since(s.at) <= WINDOW)
    }
}

fn euler_yzx(q: [f32; 4]) -> Option<[f32; 3]> {
    let norm = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !norm.is_finite() || norm < 1e-6 {
        return None;
    }
    let [x, y, z, w] = q.map(|v| v / norm);
    let m21 = 2. * (x * y + z * w);
    let roll = m21.clamp(-1., 1.).asin();
    let (pitch, yaw) = if m21.abs() < 0.9999999 {
        (
            (-2. * (y * z - x * w)).atan2(1. - 2. * (x * x + z * z)),
            (-2. * (x * z - y * w)).atan2(1. - 2. * (y * y + z * z)),
        )
    } else {
        (0., (2. * (x * z + y * w)).atan2(1. - 2. * (x * x + y * y)))
    };
    Some([pitch, yaw, roll].map(f32::to_degrees))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_use_feed_time_and_break_across_disconnect_and_sessions() {
        let mut history = History::default();
        let start = Instant::now();
        let tracker = Tracker {
            status: 2,
            rotation: Some([
                0.,
                std::f32::consts::FRAC_1_SQRT_2,
                0.,
                std::f32::consts::FRAC_1_SQRT_2,
            ]),
            acceleration: Some([1., 2., 3.]),
            packet_loss: Some(0.2),
            ..Default::default()
        };
        history.observe(1, start, Some(&tracker));
        history.observe(1, start + Duration::from_millis(50), Some(&tracker));
        let end = start + Duration::from_millis(60);
        history.observe(1, end, None);
        let samples = history.window(end).collect::<Vec<_>>();
        assert_eq!(samples.len(), 2);
        assert!((samples[0].values(Metric::Rotation).unwrap()[1] - 90.).abs() < 0.01);
        assert_eq!(samples[0].values(Metric::PacketLoss).unwrap()[0], 20.);
        assert!(samples[0].values(Metric::Signal).is_none());
        assert!(samples[1].values(Metric::Rotation).is_none());
        history.observe(2, end, Some(&tracker));
        assert_eq!(history.window(end).count(), 1);
        assert_eq!(history.window(end + WINDOW + MIN_INTERVAL).count(), 0);
    }
}
