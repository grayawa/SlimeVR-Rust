use crate::Quaternion;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FilterType {
    None,
    Smoothing,
    #[default]
    Prediction,
    Hybrid,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FilterConfig {
    pub mode: FilterType,
    pub amount: f32,
}
impl Default for FilterConfig {
    fn default() -> Self {
        Self {
            mode: FilterType::Prediction,
            amount: 0.2,
        }
    }
}
impl FilterConfig {
    pub fn validate(self) -> Result<(), String> {
        if !self.amount.is_finite() || self.amount < 0.0 || self.amount > 100.0 {
            Err("filter amount must be finite and in 0..100".into())
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Debug)]
pub struct QuaternionFilter {
    config: FilterConfig,
    latest: Quaternion,
    smoothing_start: Quaternion,
    filtered: Quaternion,
    deltas: VecDeque<Quaternion>,
    since_update: f32,
    hybrid: Hybrid,
    pub impact: f32,
}
impl QuaternionFilter {
    pub fn new(config: FilterConfig, initial: Quaternion) -> Self {
        let mut filter = Self {
            config,
            latest: initial,
            smoothing_start: initial,
            filtered: initial,
            deltas: VecDeque::with_capacity(6),
            since_update: 0.0,
            hybrid: Hybrid::default(),
            impact: 0.0,
        };
        filter.reset(initial, initial);
        filter
    }
    pub fn output(&self) -> Quaternion {
        self.filtered
    }
    pub fn add(&mut self, q: Quaternion) {
        self.add_after(q, self.since_update);
    }
    pub(crate) fn add_after(&mut self, q: Quaternion, interval: f32) {
        let old = self.latest;
        let new = q.twin_nearest(old);
        self.latest = new;
        match self.config.mode {
            FilterType::None => self.filtered = new,
            FilterType::Hybrid => {
                self.since_update = 0.;
                let state = &mut self.hybrid;
                if self.config.amount == 0. || !(0.001..=0.05).contains(&interval) {
                    // Batched timestamps and session gaps start a fresh velocity estimate.
                    *state = Hybrid::default();
                    self.filtered = new;
                } else {
                    state.observe(old, new, interval, self.config.amount.min(1.));
                }
            }
            FilterType::Smoothing => {
                self.since_update = 0.0;
                self.smoothing_start = self.filtered;
            }
            FilterType::Prediction => {
                if self.deltas.len() == 6 {
                    self.deltas.pop_front();
                }
                self.deltas.push_back(old.inv() * new);
            }
        }
    }
    pub fn reset(&mut self, q: Quaternion, reference: Quaternion) {
        let q = q.twin_nearest(reference);
        self.deltas.clear();
        self.latest = q;
        self.filtered = q;
        self.add_after(q, 0.);
    }
    pub fn update(&mut self, dt: f32) {
        self.update_at(dt, None);
    }
    pub(crate) fn update_at(&mut self, dt: f32, age_ms: Option<u64>) {
        match self.config.mode {
            FilterType::None => {}
            FilterType::Hybrid => {
                self.since_update = age_ms.map_or(self.since_update + dt, |age| age as f32 * 0.001);
                let state = &self.hybrid;
                self.filtered = state.step(self.filtered, self.latest, self.since_update, dt);
            }
            FilterType::Smoothing => {
                self.since_update += dt;
                let mut factor = 42.0 * (1.0 - self.config.amount.min(1.0)) + 11.0;
                if self.config.amount > 1.0 {
                    factor /= self.config.amount;
                }
                self.filtered = self
                    .smoothing_start
                    .interp_q(self.latest, (factor * self.since_update).min(1.0));
            }
            FilterType::Prediction => {
                if !self.deltas.is_empty() {
                    let target = self.deltas.iter().fold(self.latest, |q, delta| q * *delta);
                    self.filtered = self
                        .filtered
                        .interp_q(target, ((15.0 * self.config.amount + 10.0) * dt).min(1.0));
                }
            }
        }
        self.impact = self.latest.angle_to_r(self.filtered);
    }
}

/// Local angular velocity drives a short lead during motion. Near rest, a
/// longer smoothing time attenuates small, alternating IMU corrections.
#[derive(Clone, Debug, Default)]
struct Hybrid {
    lead: Option<Quaternion>,
    interval: f32,
    smoothing: f32,
    horizon: f32,
}

impl Hybrid {
    fn observe(&mut self, previous: Quaternion, current: Quaternion, interval: f32, strength: f32) {
        let delta = previous.inv() * current;
        let angle = delta.angle_r();
        // Ramp from quiet motion to fast turns (30..150 degrees per second).
        let motion = ((angle.to_degrees() / interval - 30.) / 120.).clamp(0., 1.);
        self.interval = interval;
        self.smoothing = 0.050 * strength * (1. - motion) + 0.004 * motion;
        // Store the lead at the end of one sample period, including the
        // prediction horizon. Bound the combined rotation at high speeds.
        self.horizon = strength * 0.030;
        self.lead = (motion > 0.).then(|| {
            let ratio = motion * (self.horizon + interval) / interval;
            let lead = delta.pow(ratio.min(12_f32.to_radians() / angle));
            match self.lead {
                Some(last) if last.xyz().dot(lead.xyz()) > 0. => lead.interp_r(last, 0.25).unit(),
                _ => lead.unit(),
            }
        });
    }

    fn step(&self, from: Quaternion, latest: Quaternion, age: f32, dt: f32) -> Quaternion {
        if self.interval == 0. || age >= 0.080 || dt >= 0.050 {
            return latest;
        }
        let target = if let Some(lead) = self.lead {
            let fraction = if age < self.interval {
                (self.horizon + age) / (self.horizon + self.interval)
            } else {
                (2. - age / self.interval).max(0.)
            };
            latest * lead.pow(fraction)
        } else {
            latest
        };
        let weight = if self.smoothing > 0. {
            1. - (-dt / self.smoothing).exp()
        } else {
            1.
        };
        from.interp_r(target, weight).unit()
    }
}
