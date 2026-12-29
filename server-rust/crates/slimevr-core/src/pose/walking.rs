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
}

struct Track {
    key: (String, u8),
    session: u64,
    low: [V; 2],
    input: [V; 2],
    velocity: V,
    offset: V,
    correction: Q,
}

impl Track {
    // Second-order Butterworth low pass with a 1.3 s time constant.
    fn movement(&mut self, a: V, dt: f32) -> f32 {
        let c = (dt / (1.3 * std::f32::consts::SQRT_2)).tan();
        let k = std::f32::consts::SQRT_2 * c;
        let y = ((a + self.input[0] * 2. + self.input[1]) * (c * c)
            - self.low[0] * (2. * (c * c - 1.))
            - self.low[1] * (1. - k + c * c))
            / (1. + k + c * c);
        self.low = [y, self.low[0]];
        self.input = [a, self.input[0]];
        (a - y).len()
    }
    fn integrate(&mut self, a: V, dt: f32) {
        self.offset = self.offset + (self.velocity + a * (dt * 0.5)) * dt;
        self.velocity = self.velocity + a * dt;
    }
    fn solve(&mut self, head: V, duration: f32) -> Result<(), WalkStatus> {
        // The final velocity measures accumulated bias because the walk ends at rest.
        let d = (self.offset - self.velocity * (duration * 0.5)).horizontal();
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
    Ok((c.yaw_fix * c.mount_rot_fix.inv() * c.gyro_fix).rotate(a.value))
}

impl PoseEngine {
    pub fn walk_status(&self) -> WalkStatus {
        self.walk.status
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
            tracks.push(Track {
                key: (p.device_key.clone(), p.sensor_id),
                session: p.session,
                low: [a; 2],
                input: [a; 2],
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
            let a = acceleration(p, at)?;
            if dt > 0. && w.status != Ready {
                movement = movement.max(t.movement(a, dt));
                if w.status == Recording {
                    t.integrate(a, dt);
                }
            }
        }
        if poses.next().is_some() {
            return Err(Sensors);
        }
        match w.status {
            Waiting if movement >= 0.4 => {
                w.start = at;
                w.origin = head;
                Ok(Recording)
            }
            Recording if elapsed >= 3000 && movement < 0.3 && dt > 0. => {
                for t in &mut w.tracks {
                    t.solve((head - w.origin).horizontal(), elapsed as f32 / 1000.)?;
                }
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
