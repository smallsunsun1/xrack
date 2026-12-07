fn main() -> Result<(), String> {
    xrack_platform_winit::run(beacon_survey_ui::BeaconSurvey::new())
}
