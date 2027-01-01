//! Estimate IMU mounting yaw from a straight walk between two stationary poses.
use super::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkAction {
    Start,
    Cancel,
    Apply,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkStatus {
    #[default]
    Idle,
    Waiting,
    Recording,
    Ready,
    Done,
    Timeout,
    Head,
    Sensors,
    Reset,
    Distance,
}
use WalkStatus::*;

#[derive(Default)]
pub(super) struct Walk {
    pub(super) status: WalkStatus,
    start: u64,
    revision: u64,
    origin: V,
    tracks: Vec<Track>,
    moving: bool,
    head_distance: Option<f32>,
}

struct Track {
    key: (String, u8),
    session: u64,
    body: BodyPosition,
    low: V,
    rate: V,
    residual: f32,
    previous: V,
    last_ms: u64,
    duration: f32,
    samples: u32,
    max_gap_ms: u64,
    distance: Option<f32>,
    velocity: V,
    offset: V,
    correction: Q,
}

impl Walk {
    // Each acceleration observation uses the orientation available at its arrival.
    pub(super) fn observe(&mut self, s: &TrackerState, sample: &TrackerSample, a: V) {
        if !matches!(self.status, Waiting | Recording) {
            return;
        }
        let Some(t) = self
            .tracks
            .iter_mut()
            .find(|t| t.key.1 == sample.sensor_id && t.key.0 == sample.device_key)
        else {
            return;
        };
        let Some(raw) = &s.raw else {
            return;
        };
        let now = sample
            .socket_received_at_ms
            .unwrap_or(sample.received_at_ms);
        if now < t.last_ms {
            return;
        }
        let gap = now - t.last_ms;
        if gap > 200 || sample.received_at_ms.saturating_sub(now) > 200 {
            self.status = Sensors;
            return;
        }
        let a = world_accel(&s.calibration, raw.value.rotate(a));
        if gap > 0 {
            let dt = gap as f32 * 0.001;
            t.detect(a, dt);
            self.moving |= t.residual >= 0.4;
            if self.status == Recording || self.moving {
                t.integrate((t.previous + a) * 0.5, dt);
                t.samples += 1;
                t.max_gap_ms = t.max_gap_ms.max(gap);
            }
        }
        t.previous = a;
        t.last_ms = now;
    }
}

fn world_accel(c: &Calibration, a: V) -> V {
    (c.yaw_fix * c.mount_rot_fix.inv() * c.gyro_fix).rotate(a)
}

impl Track {
    // Exact response of a second-order Butterworth filter to a constant input
    // over this sample interval. The rate state is scaled by tau = 1.3 seconds.
    fn detect(&mut self, a: V, dt: f32) {
        let h = dt / 1.3;
        let (sin, cos) = h.sin_cos();
        let decay = (-h).exp();
        let error = self.low - a;
        self.low = a + (error * (cos + sin) + self.rate * sin) * decay;
        self.rate = (self.rate * (cos - sin) - error * (2. * sin)) * decay;
        self.residual = (a - self.low).len();
    }
    fn integrate(&mut self, a: V, dt: f32) {
        self.offset = self.offset + (self.velocity + a * (dt * 0.5)) * dt;
        self.velocity = self.velocity + a * dt;
        self.duration += dt;
    }
    fn solve(&mut self, head: V) -> Result<(), WalkStatus> {
        // At rest the final velocity measures the integrated acceleration bias.
        let d = (self.offset - self.velocity * (self.duration * 0.5)).horizontal();
        self.distance = Some(d.len());
        if !d.is_finite()
            || d.len() < 0.3
            || head.len() < 0.3
            || (d.len() - head.len()).abs() >= 0.4
        {
            return Err(Distance);
        }
        self.correction = Q::rotation_y(d.x.atan2(d.z) - head.x.atan2(head.z));
        Ok(())
    }
}

fn eligible(p: &TrackerPose) -> bool {
    p.selected
        && p.capabilities.is_imu
        && p.capabilities.allow_mounting
        && p.position.is_none()
        && p.body != BodyPosition::Head
}
fn acceleration(p: &TrackerPose, at: u64) -> Result<V, WalkStatus> {
    let a = p.acceleration_world.as_ref().ok_or(Sensors)?;
    if p.status != SensorStatus::Ok
        || at.saturating_sub(a.received_at_ms) > 200
        || p.pose_age_ms.is_none_or(|age| age > 200)
        || !a.value.is_finite()
    {
        return Err(Sensors);
    }
    let c = &p.calibration;
    if !c.full_reset_done {
        return Err(Reset);
    }
    Ok(world_accel(c, a.value))
}

#[derive(Serialize)]
pub struct WalkMeasurement {
    body: BodyPosition,
    sensor_id: u8,
    samples: u32,
    max_gap_ms: u64,
    distance_m: Option<f32>,
    error_m: Option<f32>,
}

impl PoseEngine {
    pub fn walk_status(&self) -> WalkStatus {
        self.walk.status
    }
    pub fn walk_head_distance(&self) -> Option<f32> {
        self.walk.head_distance
    }
    /// Per-sensor measurements for calibration status events.
    pub fn walk_measurements(&self) -> impl Iterator<Item = (&str, WalkMeasurement)> {
        self.walk.tracks.iter().map(|t| {
            (
                t.key.0.as_str(),
                WalkMeasurement {
                    body: t.body,
                    sensor_id: t.key.1,
                    samples: t.samples,
                    max_gap_ms: t.max_gap_ms,
                    distance_m: t.distance,
                    error_m: t
                        .distance
                        .zip(self.walk.head_distance)
                        .map(|(a, b)| (a - b).abs()),
                },
            )
        })
    }
    fn walk_head(&self, at: u64) -> Result<V, WalkStatus> {
        if self.head.is_some() && at.saturating_sub(self.head_at) > 200 {
            return Err(Head);
        }
        if self.head.is_none()
            && !self.snapshot().trackers.iter().any(|p| {
                p.selected
                    && p.body == BodyPosition::Head
                    && p.status == SensorStatus::Ok
                    && p.pose_age_ms.is_some_and(|age| age <= 200)
            })
        {
            return Err(Head);
        }
        self.calibrated_head().and_then(|h| h.position).ok_or(Head)
    }
    fn begin_walk(&self, at: u64) -> Result<Walk, WalkStatus> {
        let origin = self.walk_head(at)?;
        let mut tracks = Vec::new();
        for p in self.snapshot().trackers.iter().filter(|p| eligible(p)) {
            let a = acceleration(p, at)?;
            let key = (p.device_key.clone(), p.sensor_id);
            let last_ms = self
                .trackers
                .get(&key)
                .ok_or(Sensors)?
                .acceleration_socket_ms
                .or_else(|| p.acceleration_world.as_ref().map(|a| a.received_at_ms))
                .ok_or(Sensors)?;
            if at.saturating_sub(last_ms) > 200 {
                return Err(Sensors);
            }
            tracks.push(Track {
                key,
                session: p.session,
                body: p.body,
                low: a,
                rate: V::ZERO,
                residual: 0.,
                previous: a,
                last_ms,
                duration: 0.,
                samples: 0,
                max_gap_ms: 0,
                distance: None,
                velocity: V::ZERO,
                offset: V::ZERO,
                correction: Q::IDENTITY,
            });
        }
        if tracks.is_empty() || self.paused {
            return Err(Sensors);
        }
        Ok(Walk {
            status: Waiting,
            start: at,
            revision: self.config_revision,
            origin,
            tracks,
            moving: false,
            head_distance: None,
        })
    }
    pub(super) fn update_walk(&mut self, at: u64, dt: f32) {
        if matches!(self.walk.status, Waiting | Recording | Ready) {
            self.walk.status = self.sample_walk(at, dt).unwrap_or_else(|error| error);
        }
    }
    fn sample_walk(&mut self, at: u64, dt: f32) -> Result<WalkStatus, WalkStatus> {
        let head = self.walk_head(at)?;
        let w = &mut self.walk;
        if self.paused || self.config_revision != w.revision || dt > 0.2 {
            return Err(Sensors);
        }
        let elapsed = at - w.start;
        let limit = match w.status {
            Waiting => 10000,
            Recording => 8000,
            _ => 60000,
        };
        if elapsed >= limit {
            return Err(Timeout);
        }
        let mut movement = 0.0_f32;
        let mut poses = self.last_snapshot.trackers.iter().filter(|p| eligible(p));
        for t in &mut w.tracks {
            let p = poses.next().ok_or(Sensors)?;
            if t.key.0 != p.device_key || t.key.1 != p.sensor_id || t.session != p.session {
                return Err(Sensors);
            }
            acceleration(p, at)?;
            if w.status != Ready && at.saturating_sub(t.last_ms) > 200 {
                return Err(Sensors);
            }
            movement = movement.max(t.residual);
        }
        if poses.next().is_some() {
            return Err(Sensors);
        }
        match w.status {
            Waiting if w.moving => {
                w.start = at;
                w.origin = head;
                Ok(Recording)
            }
            Recording if elapsed >= 3000 && movement < 0.3 && dt > 0. => {
                let offset = (head - w.origin).horizontal();
                w.head_distance = Some(offset.len());
                let mut result = Ok(());
                for t in &mut w.tracks {
                    result = result.and(t.solve(offset));
                }
                result?;
                w.start = at;
                Ok(Ready)
            }
            status => Ok(status),
        }
    }
    pub(super) fn walk_command(&mut self, at: u64, action: WalkAction) {
        match action {
            WalkAction::Cancel => self.walk = Walk::default(),
            WalkAction::Start => {
                self.walk = self.begin_walk(at).unwrap_or_else(|status| Walk {
                    status,
                    ..Default::default()
                })
            }
            WalkAction::Apply if self.walk.status == Ready => {
                self.update_walk(at, 0.);
                if self.walk.status != Ready {
                    return;
                }
                if self.walk.tracks.iter().any(|t| {
                    self.trackers.get(&t.key).is_none_or(|s| {
                        s.session != t.session || s.status != SensorStatus::Ok || s.raw.is_none()
                    })
                }) {
                    self.walk.status = Sensors;
                    return;
                }
                let reference = self.reference();
                for t in &self.walk.tracks {
                    let s = self.trackers.get_mut(&t.key).unwrap();
                    let c = &mut s.calibration;
                    c.mount_rot_fix = (c.mount_rot_fix * t.correction).unit();
                    c.mounting_reset_done = true;
                    if self.config.save_mounting_reset {
                        self.config.remember_mounting(s);
                    }
                    s.filter
                        .reset(s.adjusted(s.raw.as_ref().unwrap().value), reference);
                    if matches!(
                        s.binding.body,
                        BodyPosition::LeftFoot | BodyPosition::RightFoot
                    ) {
                        self.feet_mounting_completed = true;
                    } else {
                        self.mounting_completed = true;
                    }
                }
                for tap in &mut self.taps {
                    tap.reset();
                }
                self.alignment.reset();
                self.legs.reset_at(at, false);
                self.localizer.reset();
                self.velocities.clear();
                self.reset_count += 1;
                self.config_revision = self.config_revision.wrapping_add(1);
                self.walk.status = Done;
            }
            WalkAction::Apply => (),
        }
    }
}
