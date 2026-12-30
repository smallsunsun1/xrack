//! Renderer policy shared by application hosts, forward views and XRG kernels.
//! Process-wide choices are fixed before creating the first renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderOptimizer {
    /// Disable graph rewrites for a diagnostic comparison.
    Native,
    /// Use MLIR and let the GPU select among legal plans when measurable.
    Auto,
    /// Use MLIR with static choices for the XRG pipelines.
    Mlir,
    /// Request calibration for pipelines that expose GPU alternatives.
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
        cfg!(xrg_live)
    }

    /// Whether the renderer includes the resident-world XRG/XRS library.
    /// The portable stage and device policy tables are available everywhere.
    pub const fn world_plans_available() -> bool {
        cfg!(xrg_bindings)
    }
}

pub(crate) fn setting(name: &str) -> Result<String, std::env::VarError> {
    use RenderOptimizer::*;
    let mode = RenderOptimizer::configured();
    if mode == Native {
        return Ok(match name {
            "XRACK_XRG_VIEW" => "off",
            "XRACK_XRG" => "baseline",
            _ => "off",
        }
        .into());
    }
    if let Ok(value) = std::env::var(name) {
        return Ok(value);
    }
    let world = RenderOptimizer::world_plans_available();
    let live = RenderOptimizer::live_available();
    // A cache directory controls persistence only. Live automatic renderers
    // learn in memory on a cold start and can fill a partially warmed cache.
    let adaptive = live && matches!(mode, Auto | Profile) && crate::rdg::adaptive();
    let replay = adaptive
        && mode == Auto
        && std::env::var_os("XRACK_XRG_PROFILE_CACHE").is_some_and(|v| !v.is_empty());
    let value = match name {
        "XRACK_XRG" if live => "live-mlir",
        "XRACK_XRG_MATERIAL" | "XRACK_XRG_POST" if live => "mlir",
        "XRACK_XRG" if world => "mlir-auto",
        "XRACK_XRG_VIEW" if replay => "auto",
        "XRACK_XRG_VIEW" | "XRACK_XRG_AO" | "XRACK_XRG_BLOOM" | "XRACK_XRG_EFFECTS" if adaptive => {
            "tune"
        }
        "XRACK_XRG_VIEW" if live => "mlir",
        "XRACK_XRG_EFFECTS" | "XRACK_XRG_BLOOM" if live => "auto",
        "XRACK_XRG_AO" if live => "predicate",
        _ => return Err(std::env::VarError::NotPresent),
    };
    Ok(value.into())
}

#[cfg(xrg_live)]
pub(crate) fn view_mlir() -> bool {
    match setting("XRACK_XRG_VIEW").as_deref() {
        Ok("off" | "offline") => false,
        Ok("order" | "receiver" | "joint" | "prepared" | "auto" | "tune" | "mlir") => true,
        _ => setting("XRACK_XRG").as_deref() == Ok("live-mlir"),
    }
}

#[cfg(xrg_bindings)]
pub(crate) fn world_live() -> bool {
    static LIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LIVE.get_or_init(|| {
        RenderOptimizer::live_available() && setting("XRACK_XRG").as_deref() == Ok("live-mlir")
    })
}

#[cfg(test)]
#[test]
fn render_feature_compiler_selection_matches_the_artifacts() {
    #[cfg(xrg_bindings)]
    assert_eq!(
        RenderOptimizer::live_available(),
        xrg_plans::graph::live_available()
    );
    if std::env::var_os("XRACK_RENDER_OPTIMIZER").is_none() {
        assert_eq!(RenderOptimizer::configured(), RenderOptimizer::Auto);
        if RenderOptimizer::live_available() {
            for key in ["XRACK_XRG_MATERIAL", "XRACK_XRG_POST"] {
                if std::env::var_os(key).is_none() {
                    assert_eq!(setting(key).as_deref(), Ok("mlir"));
                }
            }
            for (key, static_choice) in [
                ("XRACK_XRG_VIEW", "mlir"),
                ("XRACK_XRG_AO", "predicate"),
                ("XRACK_XRG_BLOOM", "auto"),
                ("XRACK_XRG_EFFECTS", "auto"),
            ] {
                if std::env::var_os(key).is_none() {
                    let selection = setting(key).expect("missing default MLIR policy");
                    if crate::rdg::adaptive() {
                        assert!(
                            selection == "tune" || (key == "XRACK_XRG_VIEW" && selection == "auto")
                        );
                    } else {
                        assert_eq!(selection, static_choice);
                    }
                }
            }
        }
        if std::env::var_os("XRACK_XRG").is_none() {
            let selected = setting("XRACK_XRG").ok();
            let expected = if RenderOptimizer::live_available() {
                Some("live-mlir")
            } else if RenderOptimizer::world_plans_available() {
                Some("mlir-auto")
            } else {
                None
            };
            assert_eq!(selected.as_deref(), expected);
            #[cfg(xrg_live)]
            if std::env::var_os("XRACK_XRG_VIEW").is_none() {
                assert!(view_mlir());
            }
        }
    }
}
