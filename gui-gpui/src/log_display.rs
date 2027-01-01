//! Localized presentation for the desktop log viewer.
use crate::{i18n::Localizer, log_level::LogLevel};
use fluent_bundle::FluentArgs;
use serde_json::Value;

pub struct DisplayLog {
    pub summary: String,
    pub level: LogLevel,
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.chars().take(240).collect(),
        Value::Number(_) | Value::Bool(_) => v.to_string(),
        _ => "—".into(),
    }
}

fn ms(v: &Value) -> String {
    v.as_f64()
        .map_or_else(|| "—".into(), |n| format!("{n:.2} ms"))
}

fn format_message(l: &Localizer, key: &str, values: &[(&str, String)]) -> String {
    let mut args = FluentArgs::new();
    for (name, value) in values {
        args.set(*name, value.as_str());
    }
    l.format(&format!("native-log-{key}"), &args)
}

pub fn describe(l: &Localizer, source: &str, message: &str, mut level: LogLevel) -> DisplayLog {
    let summary = if source == "audio" && message == "No audio output device is available" {
        l.text("native-log-audio")
    } else if source == "solarxr" && message.starts_with("IO error: Connection refused") {
        l.text("native-log-connection-refused")
    } else if source == "solarxr"
        && let Some(url) = message.strip_prefix("Connected to ")
    {
        format_message(l, "connected", &[("url", url.into())])
    } else if source == "startup"
        && let Some(version) = message
            .strip_prefix("SlimeVR-Rust GPUI ")
            .and_then(|s| s.split_whitespace().next())
    {
        format_message(l, "startup", &[("version", version.into())])
    } else if message.trim_start().starts_with('{')
        && let Ok(v) = serde_json::from_str::<Value>(message)
    {
        let kind = v["type"].as_str().unwrap_or("");
        if matches!(source, "backend" | "backend-stderr") {
            level = match kind {
                "config_save_timing" if v["outcome"] == "error" => LogLevel::Error,
                "backend_fatal_error" => LogLevel::Error,
                "config_save_timing" | "runtime_timing" if level == LogLevel::Info => {
                    LogLevel::Debug
                }
                _ => level,
            };
        }
        event(l, kind, &v)
    } else {
        message.chars().take(500).collect()
    };
    DisplayLog { summary, level }
}

/// Compare the head with the tracker showing the greatest absolute distance error.
pub fn walk_distances(l: &Localizer, value: &Value) -> Option<String> {
    let head = value["head_distance_m"].as_f64()?;
    let (body, distance, _) = value["trackers"]
        .as_array()?
        .iter()
        .filter_map(|t| {
            Some((
                t["body"].as_str()?,
                t["distance_m"].as_f64()?,
                t["error_m"].as_f64()?,
            ))
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))?;
    let body = l.text(&format!("body_part-{}", body.to_ascii_uppercase()));
    Some(format_message(
        l,
        "walk-distances",
        &[
            ("head", format!("{head:.2}")),
            ("body", body),
            ("distance", format!("{distance:.2}")),
        ],
    ))
}

fn event(l: &Localizer, kind: &str, v: &Value) -> String {
    let text = |key: &str| l.text(&format!("native-log-{key}"));
    let fmt = |key: &str, values: &[(&str, String)]| format_message(l, key, values);
    let device = || {
        ["device_key", "mac", "address"]
            .iter()
            .find_map(|k| v[k].as_str())
            .unwrap_or("—")
            .to_string()
    };
    let status = &v["status"];
    match kind {
        "listening" if v["accept_new_devices"] == true => text("listening-open"),
        "listening" if v["allowed_macs"].is_array() => fmt(
            "listening",
            &[(
                "count",
                v["allowed_macs"].as_array().unwrap().len().to_string(),
            )],
        ),
        "api_connected" | "api_disconnected" => fmt(
            if kind == "api_connected" {
                "api-in"
            } else {
                "api-out"
            },
            &[("id", scalar(&v["client_id"]))],
        ),
        "device_connected" | "device_pending" | "device_disconnected" | "transport_state" => {
            let key = match kind {
                "device_pending" => "pending",
                "device_disconnected" => "disconnected",
                "transport_state" if v["timed_out"] == true => "timeout",
                "transport_state" => "restored",
                _ => "device",
            };
            fmt(key, &[("device", device())])
        }
        "sensor_registered" | "sensor_metadata" | "sensor_state" => {
            let key = match kind {
                "sensor_registered" => "registered",
                "sensor_metadata" => "metadata",
                _ => "sensor",
            };
            fmt(
                key,
                &[
                    ("device", device()),
                    ("id", scalar(&v["sensor_id"])),
                    ("status", scalar(status)),
                ],
            )
        }
        "config_save_timing" => {
            let key = match v["outcome"].as_str() {
                Some("unchanged") => "unchanged",
                Some("saved") => "saved",
                Some("error") => "failed",
                _ => "save",
            };
            fmt(key, &[("time", ms(&v["total_ms"]))])
        }
        "runtime_timing" => fmt(
            "runtime",
            &[
                ("ticks", scalar(&v["ticks"])),
                ("p99", ms(&v["tick_jitter_ms"]["p99"])),
                ("max", ms(&v["tick_jitter_ms"]["max"])),
            ],
        ),
        "steamvr_driver_status" => text(if status["registration_error"].is_string() {
            "driver-error"
        } else if status["blocked"] == true {
            "driver-blocked"
        } else if status["known"] != true {
            "driver-unknown"
        } else if status["installed"] != true {
            "driver-missing"
        } else if status["enabled"] == true {
            "driver-on"
        } else {
            "driver-off"
        }),
        "steamvr_status" => text(if status["connected"] == true {
            "steam-in"
        } else {
            "steam-out"
        }),
        "step_mounting" => {
            let title = l.text("onboarding-choose_mounting-step_mounting");
            let phase = match status.as_str() {
                Some("idle") => text("walk-cancel"),
                Some("distance") => text("walk-distance"),
                Some(s) => l.text(&format!("walk-{s}")),
                None => return title,
            };
            let mut line = format!("{title} · {phase}");
            if let Some(detail) = walk_distances(l, v) {
                line.push_str(" · ");
                line.push_str(&detail);
            }
            line
        }
        "reset_complete" => text(match v["kind"].as_str() {
            Some("Yaw") => "yaw",
            Some("Mounting") => "mount",
            Some("Full") => "full",
            _ => "reset",
        }),
        "stopped" => text("stopped"),
        "udp_ingress_backpressure" => text("udp"),
        "bvh_started" | "bvh_saved" => fmt(
            if kind == "bvh_saved" {
                "bvh-saved"
            } else {
                "bvh-started"
            },
            &[("path", scalar(&v["path"]))],
        ),
        _ => {
            let mut parts = vec![if kind.is_empty() {
                text("event")
            } else {
                kind.chars().take(100).collect()
            }];
            if let Some(map) = v.as_object() {
                for key in [
                    "message",
                    "error",
                    "reason",
                    "name",
                    "device_key",
                    "address",
                ]
                .into_iter()
                .chain(map.keys().map(String::as_str))
                {
                    if matches!(key, "type" | "level" | "at_ms")
                        || !matches!(v[key], Value::String(_) | Value::Number(_) | Value::Bool(_))
                    {
                        continue;
                    }
                    let field = format!("{key}={}", scalar(&v[key]));
                    if !parts.contains(&field) {
                        parts.push(field);
                    }
                    if parts.len() == 3 {
                        break;
                    }
                }
            }
            parts.join(" · ")
        }
    }
}

pub fn fields(l: &Localizer, message: &str) -> Vec<(String, String)> {
    let Ok(Value::Object(map)) = serde_json::from_str(message) else {
        return vec![];
    };
    let mut result = Vec::new();
    for (key, value) in map {
        if value.is_null() || matches!(key.as_str(), "level" | "type") {
            continue;
        }
        let id = format!("native-log-field-{}", key.replace('_', "-"));
        let title = l.text(&id);
        let label = if title == id { key.clone() } else { title };
        let display = if key == "outcome"
            && matches!(value.as_str(), Some("saved" | "unchanged" | "error"))
        {
            l.text(&format!("native-log-result-{}", scalar(&value)))
        } else if key.ends_with("_ms") && value.is_number() {
            ms(&value)
        } else if let Some(items) = value.as_array() {
            format_message(l, "count", &[("count", items.len().to_string())])
        } else if let Some(obj) = value.as_object() {
            obj.iter()
                .filter(|(_, v)| !v.is_null())
                .take(10)
                .map(|(k, v)| {
                    format!(
                        "{k}={}",
                        if key.ends_with("_ms") {
                            ms(v)
                        } else {
                            scalar(v)
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ")
        } else {
            scalar(&value)
        };
        result.push((label, display));
    }
    result
}

impl DisplayLog {
    pub fn matches(
        &self,
        r: &crate::log_history::Record,
        level: Option<LogLevel>,
        source: Option<&str>,
        query: &str,
    ) -> bool {
        level.is_none_or(|selected| selected == self.level)
            && source.is_none_or(|s| s == r.source)
            && (query.is_empty()
                || self.summary.to_lowercase().contains(query)
                || self.level.as_str().contains(query)
                || r.matches(None, None, query))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log_history::{self, History};
    use LogLevel::*;
    use serde_json::json;

    #[test]
    fn summary_and_raw_search_export_the_same_record() {
        let l = Localizer::new("zh-Hans").unwrap();
        let raw = r#"{"type":"config_save_timing","level":"info","outcome":"unchanged","total_ms":1.117,"files_written":0}"#;
        let line = format!(
            "{}\n",
            json!({"level":"info","source":"backend","args":[raw]})
        );
        let mut history = History::default();
        history.push(0, Info, "backend", &[json!(raw)], line.as_bytes().to_vec());
        let (_, records) = history.after(0).unwrap();
        let record = &records[0];
        let display = describe(&l, &record.source, &record.message, record.level);
        assert_eq!(display.summary, "配置无变化 · 1.12 ms");
        for query in ["配置无变化", "config_save_timing", "files_written"] {
            assert!(display.matches(record, Some(Debug), Some("backend"), query));
        }
        assert!(!display.matches(record, Some(Info), None, ""));
        assert!(!display.matches(record, None, Some("startup"), ""));
        assert!(fields(&l, raw).contains(&("写入文件数".into(), "0".into())));
        assert!(fields(&l, raw).contains(&("保存结果".into(), "无变化".into())));
        assert_eq!(record.raw_json(), raw);
        assert_eq!(log_history::export(&records), line.as_bytes());
    }

    #[test]
    fn timing_warnings_and_failures_remain_visible() {
        let l = Localizer::new("en").unwrap();
        let d = |raw| describe(&l, "backend-stderr", raw, Warn);
        assert_eq!(
            d(r#"{"type":"config_save_timing","outcome":"saved"}"#).level,
            Warn
        );
        assert_eq!(
            d(r#"{"type":"config_save_timing","outcome":"error"}"#).level,
            Error
        );
        let runtime = describe(
            &l,
            "backend",
            r#"{"type":"runtime_timing","ticks":2500,"tick_jitter_ms":{"p99":4.65,"max":25.1}}"#,
            Info,
        );
        assert_eq!(runtime.level, Debug);
        assert!(runtime.summary.contains("p99 4.65 ms"));
        assert!(runtime.summary.contains("25.10 ms"));
    }

    #[test]
    fn localized_events_and_fallbacks() {
        let l = Localizer::new("zh-Hans").unwrap();
        let summary = |raw| describe(&l, "backend", raw, Info).summary;
        let report = summary(
            r#"{"type":"step_mounting","status":"distance","head_distance_m":1.25,"trackers":[{"body":"chest","distance_m":1.2,"error_m":0.05},{"body":"left_lower_leg","distance_m":0.5,"error_m":0.75}]}"#,
        );
        assert!(
            report.contains("左小腿") && report.contains("1.25") && report.contains("0.50"),
            "{report}"
        );
        assert_eq!(
            summary(r#"{"type":"transport_state","timed_out":true,"device_key":"abc"}"#),
            "追踪器连接超时 · abc"
        );
        assert_eq!(
            summary(
                r#"{"type":"steamvr_driver_status","status":{"known":false,"installed":false}}"#
            ),
            "SteamVR 驱动状态待确认"
        );
        assert_eq!(
            summary(r#"{"type":"api_connected","client_id":0}"#),
            "API 客户端 #0 已连接"
        );
        assert_eq!(
            summary(r#"{"type":"new_kind","message":"ok","more":[1,2]}"#),
            "new_kind · message=ok"
        );
        assert_eq!(summary("{broken"), "{broken");
        assert_eq!(summary("plain"), "plain");
    }
}
