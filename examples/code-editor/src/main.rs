#[cfg(not(xrack_bazel))]
xrack::include_modules!();
#[cfg(xrack_bazel)]
use editor_ui::Workspace;

fn register() -> Result<Vec<xrack::CustomItemRegistration>, String> {
    #[cfg(not(xrack_bazel))]
    {
        xrack::register_packages!()
    }
    #[cfg(xrack_bazel)]
    {
        Ok(vec![editor_kit::register()?])
    }
}
fn main() -> Result<(), String> {
    let _packages = register()?;
    let app = Workspace::new();
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|v| v == "--snapshot") {
        let mut view = xrack::offscreen_view(app, [1520, 860], 2.)?;
        return view
            .snapshot()?
            .save_png(args.next().ok_or("missing PNG path")?);
    }
    xrack::run(app)
}

#[cfg(test)]
mod tests;
