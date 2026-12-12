use prism_link_ui::PrismLink;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(PrismLink::new())
}
