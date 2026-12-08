use seed_labyrinth_ui::SeedLabyrinth;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(SeedLabyrinth::new())
}
