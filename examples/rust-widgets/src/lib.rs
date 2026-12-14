//! Rust-only application code. Each widget is created once and shared with
//! its callbacks through the same handle used to render its view.
#[cfg(xrack_bazel)]
pub use controls;
#[cfg(not(xrack_bazel))]
#[allow(non_snake_case)]
pub mod controls {
    xrack::include_widgets!();
}

use controls::{
    AdaptiveListDetail, ChartPoint, ChartSeries, DamageMode, GameHealth, GameRandom, LineChart,
};
use xrack::ui::*;

fn series(history: &[i64]) -> ChartSeries {
    ChartSeries {
        name: "Hull".into(),
        color: Color(0x37b197ff),
        points: history
            .iter()
            .enumerate()
            .map(|(i, n)| ChartPoint {
                x: i as f64,
                y: *n as f64,
                label: format!("{n}%"),
            })
            .collect::<Vec<_>>()
            .into(),
    }
}

pub fn dashboard() -> App {
    let mut panels = AdaptiveListDetail::builder()
        .viewport_width(px(820))
        .list_width(px(224))
        .build();
    panels.invoke_show_detail();
    let health = GameHealth::builder().hit_protection(0.).build();
    let rng = GameRandom::builder().stream(17).build();
    let history = State::new(vec![100_i64]);
    let chart_history = history.clone();
    let chart = LineChart::builder()
        .chart_width(px(534))
        .chart_height(px(234))
        .x_max(9.)
        .x_tick_count(10)
        .y_unit("%")
        .label_precision(0)
        .axis_color(Color(0x53697cff))
        .grid_color(Color(0xd6e1e6ff))
        .show_legend(false)
        .line_width(px(3))
        .marker_size(px(9))
        .bind_series(move || chart_history.read(|samples| vec![series(samples)]))
        .build();
    app(move || {
        let hp = health.get_state().health;
        let (damage, random, samples) = (health.clone(), rng.clone(), history.clone());
        let action = move || {
            let mut model = damage.clone();
            if model.get_alive() {
                let strength = 8 + random.clone().invoke_index(16);
                model.invoke_apply_damage(strength, DamageMode::ShieldFirst, "impact".into());
            } else {
                model.invoke_respawn();
            }
            let remaining = model.get_state().health;
            samples.update(|v| {
                if remaining == 100 {
                    v.clear();
                }
                v.push(remaining);
                if v.len() > 10 {
                    v.remove(0);
                }
            });
        };
        Window::new()
            .width(px(820))
            .height(px(360))
            .title("Flight telemetry")
            .background(Color(0xf2f6faff))
            .child(
                panels
                    .view()
                    .id("panels")
                    .width(px(820))
                    .height(px(360))
                    .list(
                        Rectangle::new()
                            .width(px(224))
                            .height(px(360))
                            .background(Color(0x10263cff))
                            .child(
                                Text::new()
                                    .x(px(24))
                                    .y(px(42))
                                    .width(px(180))
                                    .height(px(26))
                                    .text("FLIGHT    /    07")
                                    .color(Color(0x7ee3c6ff))
                                    .font_size(px(13)),
                            )
                            .child(
                                Text::new()
                                    .id("hull")
                                    .x(px(22))
                                    .y(px(90))
                                    .width(px(190))
                                    .height(px(76))
                                    .text(format!("{hp}%"))
                                    .font_size(px(52))
                                    .font_weight(650)
                                    .color(Color(0xffffffff)),
                            )
                            .child(
                                Text::new()
                                    .x(px(24))
                                    .y(px(166))
                                    .width(px(180))
                                    .height(px(26))
                                    .text("Hull integrity")
                                    .font_size(px(15))
                                    .color(Color(0xbfceddff)),
                            )
                            .child(
                                Rectangle::new()
                                    .x(px(24))
                                    .y(px(206))
                                    .width(px(176))
                                    .height(px(5))
                                    .border_radius(px(2))
                                    .background(Color(0x28425bff))
                                    .child(
                                        Rectangle::new()
                                            .width(px(hp as f64 * 1.76))
                                            .height(px(5))
                                            .border_radius(px(2))
                                            .background(Color(if hp < 25 {
                                                0xff988aff
                                            } else {
                                                0x7de4caff
                                            })),
                                    ),
                            )
                            .child(
                                Button::new()
                                    .id("impact")
                                    .x(px(22))
                                    .y(px(260))
                                    .width(px(178))
                                    .height(px(48))
                                    .text(if hp > 0 {
                                        "Simulate impact"
                                    } else {
                                        "Reset hull"
                                    })
                                    .on_clicked(action),
                            ),
                    )
                    .detail(
                        Text::new()
                            .x(px(38))
                            .y(px(26))
                            .width(px(360))
                            .height(px(30))
                            .font_size(px(21))
                            .font_weight(650)
                            .color(Color(0x112b40ff))
                            .text("Impact history"),
                    )
                    .detail(
                        Text::new()
                            .x(px(39))
                            .y(px(56))
                            .width(px(450))
                            .height(px(22))
                            .font_size(px(13))
                            .color(Color(0x496378ff))
                            .text("Hull remaining after each hit"),
                    )
                    .detail(chart.view().id("trend").x(px(14)).y(px(94))),
            )
    })
}
