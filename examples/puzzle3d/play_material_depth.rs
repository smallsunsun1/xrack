fn main() -> Result<(), String> {
    if std::env::args().any(|argument| argument == "--depth-sort") {
        return xrack_platform_winit::run(depth_sort_ui::DepthSortDemo::new());
    }
    xrack_platform_winit::run(material_depth_ui::MaterialDepthDemo::new())
}
