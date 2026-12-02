use canvas_playground_ui::CanvasPlayground;
use charts_ui::{ChartsDemo, ExpandedChartsDemo};
use dashboard_ui::ChartsDashboard;

fn main() -> Result<(), String> {
    let mode = std::env::args().nth(1);
    match mode.as_deref() {
        Some("--canvas") => xrack_platform_winit::run(CanvasPlayground::new()),
        Some("--dashboard") => xrack_platform_winit::run(ChartsDashboard::new()),
        Some("--expanded") => xrack_platform_winit::run(ExpandedChartsDemo::new()),
        _ => xrack_platform_winit::run(ChartsDemo::new()),
    }
}
