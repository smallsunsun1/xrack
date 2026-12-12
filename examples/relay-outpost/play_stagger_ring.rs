fn main() -> Result<(), String> {
    xrack_platform_winit::run(stagger_ring_ui::StaggerRing::new())
}
