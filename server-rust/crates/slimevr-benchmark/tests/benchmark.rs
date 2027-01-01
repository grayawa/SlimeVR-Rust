use slimevr_benchmark::compare;
use slimevr_core::{
    filtering::FilterType,
    pose::{PoseConfig, SceneInput, TrackerBinding},
    skeleton::BodyPosition,
    Quaternion, TrackerSample,
};
use slimevr_server::{
    config,
    recording::{Record, Recorder},
};

#[test]
fn hybrid_yaml_and_defaults() {
    let empty = config::from_yaml(serde_yaml_ng::from_str("version: '15'").unwrap()).unwrap();
    assert_eq!(empty.pose.filter.mode, FilterType::Prediction);
    let cfg = config::from_yaml(
        serde_yaml_ng::from_str("version: '15'\nfilters: {type: hybrid, amount: 0.65}").unwrap(),
    )
    .unwrap();
    assert_eq!(cfg.pose.filter.mode, FilterType::Hybrid);
    let saved = config::to_yaml(&cfg).unwrap();
    assert_eq!(saved["filters"]["type"], "hybrid");
    assert_eq!(
        config::from_yaml(saved).unwrap().pose.filter,
        cfg.pose.filter
    );
}

#[test]
fn journal_replays_each_mode_through_recorded_configuration_changes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("capture.jsonl");
    let mut writer = Recorder::create_version(&file, &Default::default(), 4).unwrap();
    let config = PoseConfig {
        bindings: vec![TrackerBinding {
            device_key: "test".into(),
            sensor_id: 0,
            body: BodyPosition::Chest,
            mounting: Quaternion::IDENTITY,
        }],
        ..Default::default()
    };
    writer
        .write(&Record::PoseSetup {
            at_ms: 0,
            config: Box::new(config.clone()),
        })
        .unwrap();
    for at_ms in [0, 8, 16, 24] {
        if at_ms == 8 {
            writer
                .write(&Record::Control {
                    at_ms,
                    input: SceneInput::Configure {
                        at_ms,
                        config: Box::new(config.clone()),
                    },
                })
                .unwrap();
        }
        writer
            .write(&Record::Control {
                at_ms,
                input: SceneInput::Sample {
                    sample: TrackerSample {
                        source: "test".into(),
                        device_key: "test".into(),
                        sensor_id: 0,
                        session: 1,
                        packet_sequence: at_ms as i64,
                        received_at_ms: at_ms,
                        socket_received_at_ms: None,
                        sensor_timestamp_us: None,
                        packet_rotation: None,
                        server_rotation: Some(Quaternion::rotation_y(at_ms as f32 * 0.005)),
                        packet_acceleration: None,
                        server_acceleration: None,
                        position: None,
                        compatibility_fallback: false,
                    },
                },
            })
            .unwrap();
        writer.write(&Record::Tick { at_ms }).unwrap();
    }
    writer.finish(24).unwrap();
    let result = compare(Some(&file), None, 0.2).unwrap();
    let runs = result["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 4);
    for r in runs {
        assert_eq!(r["ticks"], 4);
        assert_eq!(r["rotation_observations"], 4);
        assert!(r["motion"].is_null());
        assert!(r["solve_ms"]["p999"].is_number());
        assert!(r["sample_ms"]["p50"].is_number());
    }
    assert!(runs[0]["filter_impact_rms_deg"].as_f64().unwrap() < 0.0001);
    assert!(runs[3]["filter_impact_rms_deg"].as_f64().unwrap() > 0.01);
    assert!(compare(Some(&file), None, f32::NAN).is_err());
}

#[test]
fn synthetic_fixture_measures_jitter_delay_stop_and_recovery() {
    let report = compare(None, None, 0.2).unwrap();
    let runs = &report["runs"];
    let hybrid = &runs[3];
    assert_eq!(hybrid["mode"], "hybrid");
    assert_eq!(hybrid["ticks"], 1225);
    assert!(hybrid["locked_foot_intervals"][0].as_u64().unwrap() > 1000);
    let motion = &hybrid["motion"];
    assert!(
        motion["static_rms_deg"].as_f64().unwrap()
            < runs[0]["motion"]["static_rms_deg"].as_f64().unwrap()
    );
    assert!(motion["crossing_lag_ms"].as_i64().unwrap().abs() <= 8);
    assert!(motion["overshoot_deg"].as_f64().unwrap() < 2.);
    for k in ["loss", "stall"] {
        assert!(motion[k]["recovery_ms"].as_u64().unwrap() < 50);
    }
}
