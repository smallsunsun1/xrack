//! Workspace development components use the compiler already linked by Bazel.

use xrack_interpreter::live::{imported_sources, source_text};

#[doc(hidden)]
pub use xrack_interpreter::live::{
    __xr_forward_component_methods, LiveComponent, LiveUi, ReloadableInstance,
};

#[doc(hidden)]
pub fn open_live<T: LiveUi>(filename: &str, name: &str) -> Result<LiveComponent<T>, String> {
    let project = std::env::var_os("XRACK_LIVE_PROJECT").map(std::path::PathBuf::from);
    let mut compiler = xrack_compiler::PreviewCompiler::default();
    LiveComponent::open_prepared(filename, name, project.as_deref(), move |source, saved| {
        let filename = source.to_str().ok_or("the .xr path must be valid UTF-8")?;
        let prepared = compiler
            .prepare(
                source_text(source, saved)?,
                filename,
                imported_sources(source, saved),
            )
            .map_err(|error| error.to_string())?;
        Ok((prepared.module.prepare_transfer()?, prepared.inputs))
    })
}
