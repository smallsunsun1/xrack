use survey_reel_ui::SurveyReel;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(SurveyReel::new())
}
