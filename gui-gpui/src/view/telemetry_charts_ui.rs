use super::*;
use slimevr_gpui::{
    protocol::TrackerKey,
    telemetry_history::{MAX_SEGMENT_GAP, Metric, WINDOW},
};
use std::time::Instant;

impl SlimeView {
    pub(super) fn observe_telemetry(&mut self, key: TrackerKey, snapshot: &Snapshot, now: Instant) {
        let tracker = snapshot
            .feed
            .as_ref()
            .and_then(|feed| feed.trackers.iter().find(|tracker| tracker.key == key));
        if snapshot.connection == Connection::Connected {
            if let Some(at) = snapshot.feed_received {
                self.telemetry_history
                    .observe(snapshot.session, at, tracker);
            }
        } else {
            self.telemetry_history.observe(snapshot.session, now, None);
        }
    }

    pub(super) fn telemetry_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let metric = self.telemetry_metric;
        let now = Instant::now();
        let samples = self.telemetry_history.window(now).collect::<Vec<_>>();
        let labels = [
            (Metric::Rotation, "native-telemetry-rotation", "°"),
            (Metric::RawRotation, "native-telemetry-raw-rotation", "°"),
            (
                Metric::Acceleration,
                "native-telemetry-acceleration",
                "m/s²",
            ),
            (
                Metric::LinearAcceleration,
                "native-telemetry-linear-acceleration",
                "m/s²",
            ),
            (Metric::Signal, "native-telemetry-signal", "dBm"),
            (Metric::PacketLoss, "native-telemetry-loss", "%"),
        ];
        let mut options = div().h_flex().flex_wrap().gap_2();
        let mut unit = "";
        for (choice, label, units) in labels {
            if choice == metric {
                unit = units;
            }
            options = options.child(
                Button::new(label)
                    .small()
                    .selected(metric == choice)
                    .when(metric == choice, |b| b.primary())
                    .label(self.text(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.telemetry_metric = choice;
                        cx.notify();
                    })),
            );
        }
        let mut panel = div()
            .v_flex()
            .gap_2()
            .mt_3()
            .child(
                div()
                    .text_lg()
                    .font_bold()
                    .child(self.text("native-telemetry-charts")),
            )
            .child(options);
        if !samples.iter().any(|sample| sample.values(metric).is_some()) {
            return panel
                .child(
                    div()
                        .p_3()
                        .rounded_lg()
                        .bg(cx.theme().popover)
                        .text_color(cx.theme().muted_foreground)
                        .child(self.text("native-telemetry-empty")),
                )
                .into_any_element();
        }

        let foreground = cx.theme().muted_foreground;
        let grid_color = cx.theme().border;
        let colors = [rgb(0xe16f73), rgb(0x4aa575), rgb(0x6a9cf8)];
        let (low, high) = metric.bounds(&samples);
        let mut legend = div().h_flex().flex_wrap().gap_3();
        let latest = samples.last().and_then(|s| s.values(metric));
        for (index, axis) in metric.axes().iter().enumerate() {
            let value = latest
                .map(|v| format!("{:.1} {unit}", v[index]))
                .unwrap_or_else(|| "—".into());
            legend = legend.child(
                div()
                    .h_flex()
                    .gap_1()
                    .items_center()
                    .child(div().size(px(8.)).rounded_full().bg(colors[index]))
                    .when(!axis.is_empty(), |d| d.child(*axis))
                    .child(value),
            );
        }

        let plot = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let border = px(3.);
                let width = (bounds.size.width - border * 2.).max(px(1.));
                let height = (bounds.size.height - border * 2.).max(px(1.));
                let left = bounds.origin.x + border;
                let top = bounds.origin.y + border;
                let mut grid = PathBuilder::stroke(px(1.));
                for tick in 0..=4 {
                    let x = left + width * (tick as f32 / 4.);
                    grid.move_to(point(x, top));
                    grid.line_to(point(x, top + height));
                }
                for tick in 0..=2 {
                    let y = top + height * (tick as f32 / 2.);
                    grid.move_to(point(left, y));
                    grid.line_to(point(left + width, y));
                }
                if let Ok(grid) = grid.build() {
                    window.paint_path(grid, grid_color);
                }
                for (axis, color) in colors.into_iter().enumerate().take(metric.axes().len()) {
                    let mut stroke = PathBuilder::stroke(px(1.5));
                    let mut previous: Option<(Instant, f32)> = None;
                    for sample in &samples {
                        let Some(values) = sample.values(metric) else {
                            previous = None;
                            continue;
                        };
                        let value = values[axis];
                        let fraction = now.saturating_duration_since(sample.at).as_secs_f32()
                            / WINDOW.as_secs_f32();
                        let location = point(
                            left + width * (1. - fraction),
                            top + height * ((high - value) / (high - low)),
                        );
                        if previous.is_some_and(|(at, last)| {
                            sample.at.duration_since(at) <= MAX_SEGMENT_GAP
                                && (!metric.angular() || (value - last).abs() <= 180.)
                        }) {
                            stroke.line_to(location);
                        } else {
                            stroke.move_to(point(location.x - px(1.), location.y));
                            stroke.line_to(location);
                        }
                        previous = Some((sample.at, value));
                    }
                    if let Ok(stroke) = stroke.build() {
                        window.paint_path(stroke, color);
                    }
                }
            },
        )
        .size_full();

        panel = panel.child(
            div()
                .v_flex()
                .gap_2()
                .p_3()
                .rounded_lg()
                .bg(cx.theme().popover)
                .child(legend)
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .h(px(140.))
                        .child(
                            div()
                                .v_flex()
                                .h_full()
                                .justify_between()
                                .text_xs()
                                .text_color(foreground)
                                .text_right()
                                .child(format!("{high:.0}"))
                                .child(format!("{:.0}", (low + high) / 2.))
                                .child(format!("{low:.0}")),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_hidden()
                                .child(plot),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .justify_between()
                        .text_xs()
                        .text_color(foreground)
                        .child(self.text("native-telemetry-past"))
                        .child(self.text("native-telemetry-now")),
                ),
        );
        panel.into_any_element()
    }
}
