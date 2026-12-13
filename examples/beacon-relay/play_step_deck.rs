use step_deck_ui::StepDeck;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(StepDeck::new())
}
