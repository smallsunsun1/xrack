//! Host-level 3D rendering policy. The UI and output texture keep their
//! requested dimensions. Does not change the fixed-step simulation clock.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum RenderQuality {
    #[default]
    Native,
    Quality,
    Balanced,
    Performance,
    Auto,
    /// Legacy fixed percentage with camera-only reprojection.
    Scale(u8),
}
impl RenderQuality {
    pub(crate) fn environment() -> Self {
        std::env::var("XRACK_RENDER_QUALITY")
            .or_else(|_| std::env::var("XRACK_RENDER_SCALE"))
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or_default()
    }
    /// Initial per-axis scale, as a percentage of requested 3D size.
    pub fn initial_percent(self) -> u32 {
        match self {
            Self::Native | Self::Auto => 100,
            Self::Quality => 85,
            Self::Balanced => 75,
            Self::Performance => 60,
            Self::Scale(n) => u32::from(n.clamp(50, 100)),
        }
    }
    pub(crate) fn motion(self) -> bool {
        matches!(self, Self::Quality | Self::Balanced)
    }
}
impl std::str::FromStr for RenderQuality {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "native" | "100" => Ok(Self::Native),
            "quality" => Ok(Self::Quality),
            "balanced" => Ok(Self::Balanced),
            "performance" => Ok(Self::Performance),
            "auto" => Ok(Self::Auto),
            _ => s
                .parse::<u8>()
                .ok()
                .filter(|n| (50..100).contains(n))
                .map(Self::Scale)
                .ok_or_else(|| {
                    "expected native, quality, balanced, performance, auto, or 50–100".to_owned()
                }),
        }
    }
}
impl crate::Renderer {
    /// Set a per-renderer quality policy. Changing it invalidates previous
    /// reconstruction samples, including outstanding resolution feedback.
    pub fn set_render_quality(&mut self, quality: RenderQuality) {
        self.scene3d.reconstruction.set_quality(quality);
    }
    pub fn render_quality(&self) -> RenderQuality {
        self.scene3d.reconstruction.quality()
    }
}

#[cfg(test)]
mod tests {
    use super::RenderQuality as Q;
    #[test]
    fn names_numbers_and_invalid_input() {
        for (name, scale, motion) in [
            ("native", 100, false),
            ("quality", 85, true),
            ("balanced", 75, true),
            ("performance", 60, false),
            ("75", 75, false),
            ("auto", 100, false),
        ] {
            let q = name.parse::<Q>().unwrap();
            assert_eq!(q.initial_percent(), scale);
            assert_eq!(q.motion(), motion);
        }
        for bad in ["", "0", "49", "101", "75.5", "abc"] {
            assert!(bad.parse::<Q>().is_err());
        }
    }
}
