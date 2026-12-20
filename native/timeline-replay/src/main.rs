#![forbid(unsafe_code)]

use rune::{AppSpec, Cx, El, GrowthSpec, ScrollSpec, TextStyle, col, row, text, tok};
use serde::Deserialize;

#[derive(Deserialize)]
struct Message {
    role: String,
    text: String,
}

struct Timeline(Vec<Message>);

impl Timeline {
    fn load() -> Self {
        let Some(path) = std::env::var_os("TIMELINE_REPLAY_JSONL") else {
            return Self(
                (0..2000)
                    .map(|i| Message {
                        role: ["user", "assistant", "tool"][i % 3].into(),
                        text: format!("Event {}   ·   Read-only replay   ·   只读会话回放", i + 1),
                    })
                    .collect(),
            );
        };
        let data = std::fs::read_to_string(path).expect("read local JSONL replay");
        Self(
            data.lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| serde_json::from_str(line).expect("expected role and text"))
                .collect(),
        )
    }
}

fn view(s: &Timeline, _: &mut Cx<Timeline>) -> El {
    let theme = tok::theme(true);
    col()
        .w_full()
        .h_full()
        .fill(theme.bg)
        .child(
            row()
                .w_full()
                .px(24.0)
                .py(20.0)
                .gap(18.0)
                .fill(theme.control_track)
                .child(
                    text("Timeline")
                        .font(TextStyle::new(18.0, 650.0))
                        .color(theme.text),
                )
                .child(
                    text(format!("Read only    /    {} messages", s.0.len()))
                        .font(TextStyle::new(14.0, 450.0))
                        .color(theme.text_secondary),
                ),
        )
        .child(
            col()
                .key("viewport")
                .grow(1.0)
                .w_full()
                .scroll(ScrollSpec { stick_bottom: true })
                .child(
                    col()
                        .key("events")
                        .w_full()
                        .growth(GrowthSpec::default())
                        .virtual_rows(
                            s.0.len(),
                            48.0,
                            |_: &Timeline, i| format!("event-{i}").into(),
                            |s: &Timeline, i| {
                                let message = &s.0[i];
                                let preview: String = message
                                    .text
                                    .lines()
                                    .next()
                                    .unwrap_or_default()
                                    .chars()
                                    .take(80)
                                    .collect();
                                let t = tok::theme(true);
                                let color = match message.role.as_str() {
                                    "user" => tok::accent(0, true),
                                    "assistant" => tok::accent(3, true),
                                    _ => t.text_secondary,
                                };
                                row()
                                    .w_full()
                                    .px(24.0)
                                    .py(12.0)
                                    .h(48.0)
                                    .child(
                                        text(format!("{:04}", i + 1))
                                            .w(64.0)
                                            .font(TextStyle::new(13.0, 400.0))
                                            .color(t.text_secondary),
                                    )
                                    .child(
                                        text(message.role.clone())
                                            .w(110.0)
                                            .font(TextStyle::new(14.0, 600.0))
                                            .color(color),
                                    )
                                    .child(
                                        text(preview)
                                            .grow(1.0)
                                            .font(TextStyle::new(14.0, 450.0))
                                            .color(t.text),
                                    )
                            },
                        ),
                ),
        )
}

fn main() {
    rune::run(AppSpec::new(
        "Timeline replay",
        (960.0, 740.0),
        Timeline::load,
        view,
    ));
}
