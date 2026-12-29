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
    // A cache directory controls persistence only. Live automatic renderers
    // learn in memory on a cold start and can fill a partially warmed cache.
    let automatic = live && mode == Auto && crate::rdg::adaptive();
    let replay =
        automatic && std::env::var_os("XRACK_XRG_PROFILE_CACHE").is_some_and(|v| !v.is_empty());
    let value = match (name, mode) {
        ("XRACK_XRG_VIEW", Auto) if replay => "auto",
        ("XRACK_XRG_VIEW" | "XRACK_XRG_AO" | "XRACK_XRG_BLOOM", Auto) if automatic => "tune",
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

#[cfg(all(xrg_experiment, xrg_live))]
pub(crate) fn view_mlir() -> bool {
    match setting("XRACK_XRG_VIEW").as_deref() {
        Ok("off" | "rust") => false,
        Ok("order" | "receiver" | "joint" | "prepared" | "auto" | "tune" | "mlir") => true,
        _ => setting("XRACK_XRG").as_deref() == Ok("live-mlir"),
    }
}

#[cfg(xrg_experiment)]
pub(crate) fn world_backend() -> Option<xrg_plans::graph::Backend> {
    use xrg_plans::graph::Backend;
    static BACKEND: std::sync::OnceLock<Option<Backend>> = std::sync::OnceLock::new();
    // Use exactly the same backend for the command graph, shader kernels
    // and scratch allocation. An explicit standalone pipeline owns all three.
    *BACKEND.get_or_init(|| {
        let selected = setting("XRACK_XRG").ok().and_then(|s| Backend::parse(&s));
        #[cfg(xrg_live)]
        if selected.is_none() && std::env::var_os("XRACK_XRG").is_none() && view_mlir() {
            return Some(Backend::Mlir);
        }
        selected
    })
}
