use super::*;
use slimevr_gpui::{
    log_history::{self, Record},
    log_level::LogLevel,
    logging,
};
use std::{collections::BTreeSet, sync::Arc, time::Instant};

#[derive(Default)]
pub(super) struct LogView {
    revision: u64,
    records: Vec<Arc<Record>>,
    refresh_at: Option<Instant>,
    paused: bool,
    level: Option<LogLevel>,
    source: Option<String>,
    detail: Option<Arc<Record>>,
    scroll: UniformListScrollHandle,
}

impl SlimeView {
    pub(super) fn refresh_logs(&mut self, now: Instant, cx: &mut Context<Self>) {
        let logs = &mut self.live_logs;
        if logs.paused || logs.refresh_at.is_some_and(|refresh| now < refresh) {
            return;
        }
        logs.refresh_at = Some(now + Duration::from_millis(250));
        if let Some((revision, records)) = logging::recent_after(logs.revision) {
            logs.revision = revision;
            logs.records = records;
            cx.notify();
        }
    }

    pub(super) fn live_log_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search = self.local_input("log-search", "", false, window, cx);
        let query = self.form_value("log-search", "").trim().to_lowercase();
        let logs = &self.live_logs;
        let source_choices = logs
            .records
            .iter()
            .map(|r| r.source.clone())
            .chain(logs.source.clone())
            .collect::<BTreeSet<_>>();
        let filtered: Vec<_> = logs
            .records
            .iter()
            .filter(|r| r.matches(logs.level, logs.source.as_deref(), &query))
            .cloned()
            .collect();

        let levels = [
            (None, "native-logs-all-levels"),
            (Some(LogLevel::Error), "native-logs-level-error"),
            (Some(LogLevel::Warn), "native-logs-level-warn"),
            (Some(LogLevel::Info), "native-logs-level-info"),
            (Some(LogLevel::Debug), "native-logs-level-debug"),
            (Some(LogLevel::Trace), "native-logs-level-trace"),
        ]
        .map(|(value, label)| (value, self.text(label)));
        let level_label = levels
            .iter()
            .find(|(level, _)| *level == logs.level)
            .unwrap()
            .1
            .clone();
        let view = cx.entity().downgrade();
        let level_button =
            Button::new("logs-level")
                .label(level_label)
                .dropdown_menu(move |mut menu, _, _| {
                    for (level, label) in &levels {
                        let level = *level;
                        let view = view.clone();
                        menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                            move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.live_logs.level = level;
                                    this.live_logs
                                        .scroll
                                        .scroll_to_item_strict(0, ScrollStrategy::Top);
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    menu
                });

        let all_sources = self.text("native-logs-all-sources");
        let source_label = logs.source.clone().unwrap_or_else(|| all_sources.clone());
        let choices: Vec<_> = std::iter::once((None, all_sources))
            .chain(source_choices.into_iter().map(|s| (Some(s.clone()), s)))
            .collect();
        let view = cx.entity().downgrade();
        let source_button = Button::new("logs-source")
            .label(source_label)
            .dropdown_menu(move |mut menu, _, _| {
                for (source, label) in &choices {
                    let source = source.clone();
                    let view = view.clone();
                    menu =
                        menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.live_logs.source = source.clone();
                                this.live_logs
                                    .scroll
                                    .scroll_to_item_strict(0, ScrollStrategy::Top);
                                cx.notify();
                            });
                        }));
                }
                menu
            });

        let export_records = filtered.clone();
        let toolbar = div()
            .h_flex()
            .flex_wrap()
            .gap_2()
            .child(search)
            .child(level_button)
            .child(source_button)
            .child(
                Button::new("logs-pause")
                    .label(self.text(if logs.paused {
                        "native-logs-resume"
                    } else {
                        "native-logs-pause"
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.live_logs.paused = !this.live_logs.paused;
                        if !this.live_logs.paused {
                            this.live_logs.refresh_at = None;
                            this.refresh_logs(Instant::now(), cx);
                            this.live_logs
                                .scroll
                                .scroll_to_item_strict(0, ScrollStrategy::Top);
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("logs-export")
                    .primary()
                    .label(self.text("native-logs-export"))
                    .disabled(export_records.is_empty())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.save_bytes(
                            "slimevr-log-export.jsonl".into(),
                            log_history::export(&export_records),
                            cx,
                        );
                    })),
            );

        let detail = logs
            .detail
            .as_ref()
            .filter(|r| r.matches(logs.level, logs.source.as_deref(), &query))
            .cloned();
        let available_height =
            f32::from(window.viewport_size().height) - if detail.is_some() { 390. } else { 230. };
        let mut page = div()
            .v_flex()
            .gap_3()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.text("native-logs-session")),
            )
            .child(toolbar);
        if filtered.is_empty() {
            return page
                .child(div().p_4().child(self.text("native-logs-empty")))
                .into_any_element();
        }

        let view = cx.entity().downgrade();
        let items = uniform_list("live-log-entries", filtered.len(), move |range, _, cx| {
            range
                .map(|index| {
                    let record = filtered[filtered.len() - index - 1].clone();
                    let date = i64::try_from(record.time_ms)
                        .ok()
                        .and_then(chrono::DateTime::from_timestamp_millis)
                        .map(|dt| {
                            dt.with_timezone(&chrono::Local)
                                .format("%H:%M:%S%.3f")
                                .to_string()
                        })
                        .unwrap_or_default();
                    let message = record
                        .message
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(500)
                        .collect::<String>();
                    let level_color = match record.level {
                        LogLevel::Error => cx.theme().danger,
                        LogLevel::Warn => cx.theme().warning,
                        LogLevel::Info => cx.theme().foreground,
                        _ => cx.theme().muted_foreground,
                    };
                    let view = view.clone();
                    div()
                        .id(("log", record.id as usize))
                        .h_flex()
                        .w_full()
                        .h(px(29.))
                        .items_center()
                        .gap_2()
                        .px_2()
                        .cursor_pointer()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .hover(|d| d.bg(cx.theme().secondary))
                        .child(
                            div()
                                .w(px(96.))
                                .flex_shrink_0()
                                .text_color(cx.theme().muted_foreground)
                                .child(date),
                        )
                        .child(
                            div()
                                .w(px(48.))
                                .flex_shrink_0()
                                .text_color(level_color)
                                .child(record.level.as_str()),
                        )
                        .child(
                            div()
                                .w(px(105.))
                                .flex_shrink_0()
                                .truncate()
                                .child(record.source.clone()),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(message))
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.live_logs.detail = Some(record.clone());
                                cx.notify();
                            });
                        })
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&logs.scroll)
        .w_full()
        .h(px(available_height.max(145.)))
        .bg(cx.theme().popover)
        .rounded_lg();
        page = page.child(items);
        if let Some(record) = detail {
            let message = record.message.clone();
            page = page.child(
                div()
                    .v_flex()
                    .gap_2()
                    .p_2()
                    .rounded_lg()
                    .bg(cx.theme().popover)
                    .child(
                        div()
                            .h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("logs-copy")
                                    .small()
                                    .label(self.text("native-logs-copy"))
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            message.clone(),
                                        ))
                                    }),
                            )
                            .child(
                                Button::new("logs-close-detail")
                                    .small()
                                    .label(self.text("native-close"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.live_logs.detail = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("log-message")
                            .max_h(px(105.))
                            .overflow_y_scroll()
                            .child(record.message.clone()),
                    ),
            );
        }
        page.into_any_element()
    }
}
