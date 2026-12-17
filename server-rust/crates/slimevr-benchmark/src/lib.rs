//! Offline comparison on the receiver journal and a motion with known ground truth.
use serde_json::{json, Value};
use slimevr_core::{
    filtering::{FilterConfig, FilterType},
    legs::FootState,
    pose::{PoseConfig, PoseEngine, PoseSnapshot, SceneInput, TrackerBinding},
    skeleton::{BodyPosition as B, HeadPose},
    Quaternion as Q, TrackerSample, Vector3 as V,
};
use slimevr_server::{
    recording::{self, ReplayInput},
    runtime::Histogram,
    solve,
};
use std::{error::Error, io, path::Path, time::Instant};

const MODES: [FilterType; 4] = [
    FilterType::None,
    FilterType::Smoothing,
    FilterType::Prediction,
    FilterType::Hybrid,
];

#[derive(Default)]
struct Rms {
    squared: f64,
    count: u64,
}
impl Rms {
    fn add(&mut self, value: f32) {
        self.squared += f64::from(value).powi(2);
        self.count += 1;
    }
    fn value(&self) -> Option<f64> {
        (self.count > 0).then(|| (self.squared / self.count as f64).sqrt())
    }
}

struct Stats {
    timing: Histogram,
    samples: Histogram,
    last_reset: u64,
    ticks: u64,
    impact: Rms,
    locked: [Option<V>; 2],
    locked_segments: [u64; 2],
    travel: [f64; 2],
}
impl Stats {
    fn new() -> Self {
        Self {
            timing: Histogram::default(),
            samples: Histogram::default(),
            last_reset: 0,
            ticks: 0,
            impact: Default::default(),
            locked: [None; 2],
            locked_segments: [0; 2],
            travel: [0.; 2],
        }
    }
    fn sample(&mut self, engine: &mut PoseEngine, sample: &TrackerSample) -> Result<(), String> {
        let start = Instant::now();
        engine.sample(sample)?;
        self.samples.record(start.elapsed());
        Ok(())
    }
    fn tick<'a>(
        &mut self,
        engine: &'a mut PoseEngine,
        at: u64,
    ) -> Result<&'a PoseSnapshot, String> {
        let start = Instant::now();
        let pose = engine.tick(at)?;
        self.timing.record(start.elapsed());
        self.ticks += 1;
        if pose.reset_count != self.last_reset {
            self.locked = [None; 2];
            self.last_reset = pose.reset_count;
        }
        if pose.paused {
            self.locked = [None; 2];
            return Ok(pose);
        }
        for t in &pose.trackers {
            if t.selected && t.filtered.is_some() && t.capabilities.allow_filter {
                self.impact.add(t.filter_impact_radians.to_degrees());
            }
        }
        for i in 0..2 {
            let foot = pose
                .leg_frame
                .as_ref()
                .filter(|f| f.at_ms == at && f.state[i] == FootState::Locked)
                .map(|f| f.corrected_feet[i]);
            if let (Some(a), Some(b)) = (self.locked[i], foot) {
                self.travel[i] += f64::from((a.x - b.x).hypot(a.z - b.z));
                self.locked_segments[i] += 1;
            }
            self.locked[i] = foot;
        }
        Ok(pose)
    }
    fn report(&self, mode: FilterType) -> Value {
        let travel = [0, 1].map(|i| (self.locked_segments[i] > 0).then_some(self.travel[i]));
        json!({
            "mode": mode,
            "ticks": self.ticks,
            "solve_ms": self.timing.percentiles(),
            "sample_ms": self.samples.percentiles(),
            "rotation_observations": self.impact.count,
            "filter_impact_rms_deg": self.impact.value(),
            "locked_foot_intervals": self.locked_segments,
            "locked_foot_travel_m": travel,
        })
    }
}

pub fn compare(
    file: Option<&Path>,
    config: Option<&Path>,
    amount: f32,
) -> Result<Value, Box<dyn Error>> {
    if !(0.0..=1.0).contains(&amount) {
        return Err("amount must be in 0..=1".into());
    }
    let runs = if let Some(path) = file {
        let base = config
            .map(solve::load_config)
            .transpose()?
            .unwrap_or_default();
        journal(path, base, amount)?
    } else {
        MODES
            .into_iter()
            .map(|mode| synthetic(FilterConfig { mode, amount }))
            .collect::<Result<Vec<_>, _>>()
            .map_err(io::Error::other)?
    };
    Ok(json!({
        "type": "filter_benchmark",
        "source": if file.is_some() {"journal"} else {"synthetic_v1"},
        "amount": amount,
        "runs": runs,
    }))
}

// Replay once and apply the same verified receiver events to each engine.
// Recorded changes to body assignments and calibration apply to every mode.
fn journal(path: &Path, base: PoseConfig, amount: f32) -> Result<Vec<Value>, Box<dyn Error>> {
    let mut runs = Vec::new();
    for mode in MODES {
        let mut config = base.clone();
        config.filter = FilterConfig { mode, amount };
        runs.push((
            config.filter,
            PoseEngine::new(config).map_err(io::Error::other)?,
            Stats::new(),
        ));
    }
    let replay = recording::replay_observed(path, |input| {
        for (filter, engine, stats) in &mut runs {
            match input {
                ReplayInput::PoseSetup(config) => {
                    let mut config = config.clone();
                    config.filter = *filter;
                    *engine = PoseEngine::new(config)?;
                    stats.locked = [None; 2];
                }
                ReplayInput::Event(event) => {
                    let start = Instant::now();
                    engine.ingest(event)?;
                    if matches!(event.kind, slimevr_core::EventKind::Sample { .. }) {
                        stats.samples.record(start.elapsed());
                    }
                }
                ReplayInput::Control(SceneInput::Sample { sample }) => {
                    stats.sample(engine, sample)?
                }
                ReplayInput::Tick(at) => {
                    stats.tick(engine, at)?;
                }
                ReplayInput::Control(SceneInput::Tick { at_ms }) => {
                    stats.tick(engine, *at_ms)?;
                }
                ReplayInput::Control(control) => {
                    let mut control = control.clone();
                    if let SceneInput::Configure { config, .. } = &mut control {
                        config.filter = *filter;
                    }
                    engine.scene_input(control)?;
                }
            }
        }
        Ok(())
    })?;
    if runs[0].2.impact.count == 0 {
        return Err("journal needs solve ticks and assigned rotation samples; capture with --pose-config or supply --config".into());
    }
    Ok(runs
        .into_iter()
        .map(|(filter, _, stats)| {
            let mut report = stats.report(filter.mode);
            report["verified_replies"] = json!(replay.verified_replies);
            report
        })
        .collect())
}

// Three half-second sweeps at 180 degrees/s. The second loses samples for
// 60 ms. The third suspends both sampling and solving for 100 ms.
fn target(at: u64) -> f32 {
    let ramp = |start| at.saturating_sub(start).min(500) as f32 * 0.18;
    ramp(1000) - ramp(2000) + ramp(3000)
}

#[derive(Default)]
struct Recovery {
    streak: u32,
    elapsed: Option<u64>,
    peak: f32,
}
impl Recovery {
    fn observe(&mut self, elapsed: u64, error: f32) {
        self.peak = self.peak.max(error);
        self.streak = if error <= 1. { self.streak + 1 } else { 0 };
        if self.streak == 5 && self.elapsed.is_none() {
            self.elapsed = Some(elapsed - 16);
        }
    }
    fn report(&self) -> Value {
        json!({"recovery_ms":self.elapsed,"peak_error_deg":self.peak})
    }
}

fn synthetic(filter: FilterConfig) -> Result<Value, String> {
    let bodies = [
        B::Chest,
        B::Hip,
        B::LeftUpperLeg,
        B::RightUpperLeg,
        B::LeftLowerLeg,
        B::RightLowerLeg,
    ];
    let bindings = bodies
        .into_iter()
        .enumerate()
        .map(|(id, body)| TrackerBinding {
            device_key: id.to_string(),
            sensor_id: 0,
            body,
            mounting: Q::IDENTITY,
        })
        .collect();
    let mut engine = PoseEngine::new(PoseConfig {
        bindings,
        filter,
        ..Default::default()
    })?;
    let mut stats = Stats::new();
    let mut jitter = Rms::default();
    let mut crossing = None;
    let mut overshoot = 0_f32;
    let mut loss = Recovery::default();
    let mut stall = Recovery::default();
    for at in (0..5000_u64).step_by(4) {
        if (3200..3300).contains(&at) {
            continue;
        }
        let angle = target(at);
        if at % 8 == 0 && !(2200..2260).contains(&at) {
            let noise = if at > 0 && at < 1000 {
                if at % 16 == 0 {
                    0.1
                } else {
                    -0.1
                }
            } else {
                0.
            };
            for i in 0..6 {
                let yaw = if i == 0 { angle + noise } else { 0. };
                stats.sample(
                    &mut engine,
                    &TrackerSample {
                        source: "synthetic".into(),
                        device_key: i.to_string(),
                        sensor_id: 0,
                        session: 1,
                        packet_sequence: at as i64,
                        received_at_ms: at,
                        socket_received_at_ms: None,
                        sensor_timestamp_us: None,
                        packet_rotation: None,
                        server_rotation: Some(Q::rotation_y(yaw.to_radians())),
                        packet_acceleration: None,
                        server_acceleration: None,
                        position: None,
                        compatibility_fallback: false,
                    },
                )?;
            }
        }
        engine.set_head(
            at,
            HeadPose {
                rotation: Q::IDENTITY,
                position: Some(V::new(0., 1.7, 0.)),
            },
        )?;
        if at == 0 {
            engine.reset(at, slimevr_core::calibration::ResetKind::Full)?;
        }
        let pose = stats.tick(&mut engine, at)?;
        let q = pose
            .trackers
            .iter()
            .find(|t| t.body == B::Chest)
            .and_then(|t| t.filtered)
            .ok_or("missing chest rotation")?;
        let yaw = 2. * q.y.atan2(q.w).to_degrees();
        match at {
            200..1000 => jitter.add(yaw),
            1000..1500 if yaw >= 45. && crossing.is_none() => crossing = Some(at as i64 - 1250),
            1500..2000 => overshoot = overshoot.max(yaw - 90.),
            2260..2600 => loss.observe(at - 2260, (yaw - angle).abs()),
            3300..3600 => stall.observe(at - 3300, (yaw - angle).abs()),
            _ => {}
        }
    }
    let mut report = stats.report(filter.mode);
    report["motion"] = json!({
        "static_rms_deg": jitter.value(),
        "crossing_lag_ms": crossing,
        "overshoot_deg": overshoot,
        "loss": loss.report(),
        "stall": stall.report(),
    });
    Ok(report)
}
