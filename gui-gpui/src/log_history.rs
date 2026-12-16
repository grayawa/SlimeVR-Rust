//! Bounded records from the current process for the live log viewer.
use crate::log_level::LogLevel;
use serde_json::Value;
use std::{collections::VecDeque, sync::Arc};

const MAX_RECORDS: usize = 1000;
const MAX_BYTES: usize = 4 * 1024 * 1024;

pub struct Record {
    pub id: u64,
    pub time_ms: u64,
    pub level: LogLevel,
    pub source: String,
    pub message: String,
    line: Vec<u8>,
}

impl Record {
    pub fn raw_json(&self) -> &str {
        if self.message.trim_start().starts_with('{')
            && serde_json::from_str::<Value>(&self.message).is_ok()
        {
            &self.message
        } else {
            std::str::from_utf8(&self.line)
                .expect("JSON Lines are UTF-8")
                .trim_end()
        }
    }
    pub fn matches(&self, level: Option<LogLevel>, source: Option<&str>, query: &str) -> bool {
        level.is_none_or(|level| self.level == level)
            && source.is_none_or(|source| self.source == source)
            && (query.is_empty()
                || self.source.to_lowercase().contains(query)
                || self.level.as_str().contains(query)
                || self.message.to_lowercase().contains(query))
    }
}

#[derive(Default)]
pub(crate) struct History {
    records: VecDeque<Arc<Record>>,
    bytes: usize,
    revision: u64,
}

impl History {
    pub(crate) fn push(
        &mut self,
        time_ms: u64,
        level: LogLevel,
        source: &str,
        args: &[Value],
        line: Vec<u8>,
    ) {
        if line.len() > MAX_BYTES / 2 {
            return;
        }
        let message = args
            .iter()
            .map(|arg| match arg {
                Value::String(text) => std::borrow::Cow::Borrowed(text.as_str()),
                other => std::borrow::Cow::Owned(other.to_string()),
            })
            .collect::<Vec<_>>()
            .join(" ");
        let bytes = line.len() + message.len() + source.len();
        if bytes > MAX_BYTES {
            return;
        }
        while self.records.len() >= MAX_RECORDS || self.bytes + bytes > MAX_BYTES {
            let record = self
                .records
                .pop_front()
                .expect("history has a record to evict");
            self.bytes -= record.line.len() + record.message.len() + record.source.len();
        }
        self.bytes += bytes;
        self.revision = self.revision.wrapping_add(1);
        self.records.push_back(Arc::new(Record {
            id: self.revision,
            time_ms,
            level,
            source: source.into(),
            message,
            line,
        }));
    }

    pub(crate) fn after(&self, revision: u64) -> Option<(u64, Vec<Arc<Record>>)> {
        (self.revision != revision).then(|| (self.revision, self.records.iter().cloned().collect()))
    }
}

/// Serialize selected records in chronological order using the desktop log format.
pub fn export(records: &[Arc<Record>]) -> Vec<u8> {
    let mut data = Vec::new();
    for record in records {
        data.extend_from_slice(&record.line);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bounds_history_and_keeps_record_order_for_filter_and_export() {
        let mut history = History::default();
        for time in 0..MAX_RECORDS as u64 + 2 {
            history.push(
                time,
                LogLevel::Info,
                "backend",
                &[json!("Ready")],
                b"{}\n".to_vec(),
            );
        }
        history.push(
            2000,
            LogLevel::Warn,
            "solarxr",
            &[json!("Disconnected\n后端已断开")],
            b"{\"level\":\"warn\"}\n".to_vec(),
        );
        let (revision, records) = history.after(0).unwrap();
        assert_eq!(records.len(), MAX_RECORDS);
        assert_eq!(records[0].time_ms, 3);
        assert!(history.after(revision).is_none());
        let selected = records
            .into_iter()
            .filter(|r| r.matches(Some(LogLevel::Warn), Some("solarxr"), "后端"))
            .collect::<Vec<_>>();
        assert_eq!(export(&selected), b"{\"level\":\"warn\"}\n");
    }
}
