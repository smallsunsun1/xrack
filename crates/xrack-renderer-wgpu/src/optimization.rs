//! Renderer policy shared by application hosts, forward views and XRG kernels.
//! Process-wide choices are fixed before creating the first renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderOptimizer {
    Native,
    Auto,
    Mlir,
    Profile,
}

impl RenderOptimizer {
    pub fn configured() -> Self {
        static POLICY: std::sync::OnceLock<RenderOptimizer> = std::sync::OnceLock::new();
        *POLICY.get_or_init(
            || match std::env::var("XRACK_RENDER_OPTIMIZER").as_deref() {
                Ok("native") => Self::Native,
                Ok("mlir") => Self::Mlir,
                Ok("profile") => Self::Profile,
                _ => Self::Auto,
            },
        )
    }

    pub const fn live_available() -> bool {
        cfg!(all(xrg_experiment, xrg_live))
    }

    pub const fn offline_plans_available() -> bool {
        cfg!(xrg_experiment)
    }
}

pub(crate) fn setting(name: &str) -> Result<String, std::env::VarError> {
    use RenderOptimizer::*;
    let mode = RenderOptimizer::configured();
    if mode == Native {
        return Ok(match name {
            "XRACK_XRG_VIEW" => "rust",
            "XRACK_XRG" => "baseline",
            _ => "off",
        }
        .into());
    }
    if let Ok(value) = std::env::var(name) {
        return Ok(value);
    }
    let application = option_env!("XRACK_RENDER_APPLICATION").is_some();
    let live = RenderOptimizer::live_available();
    let value = match (name, mode) {
        ("XRACK_XRG", _) if !live && application => "mlir-auto",
        ("XRACK_XRG", Mlir | Profile) if live => "live-mlir",
        ("XRACK_XRG", Auto) if live && application => "mlir-auto",
        ("XRACK_XRG_VIEW", Profile) if live => "tune",
        ("XRACK_XRG_VIEW", Mlir) if live => "mlir",
        ("XRACK_XRG_EFFECTS" | "XRACK_XRG_BLOOM" | "XRACK_XRG_AO", Profile) if live => "tune",
        ("XRACK_XRG_EFFECTS" | "XRACK_XRG_BLOOM", Mlir) if live => "auto",
        ("XRACK_XRG_AO", Mlir) if live => "predicate",
        _ => return Err(std::env::VarError::NotPresent),
    };
    Ok(value.into())
}

#[cfg(xrg_experiment)]
pub(crate) fn world_backend() -> Option<xrg_plans::graph::Backend> {
    use xrg_plans::graph::Backend;
    static BACKEND: std::sync::OnceLock<Option<Backend>> = std::sync::OnceLock::new();
    *BACKEND.get_or_init(|| setting("XRACK_XRG").ok().and_then(|s| Backend::parse(&s)))
}
