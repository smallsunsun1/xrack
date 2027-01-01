use crate::Color;
use nalgebra::{UnitQuaternion, Vector3};
pub const MAX_SCENE_LIGHTS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneLight {
    pub source: SceneLightSource,
    pub radiance: [f32; 3],
    pub ambient: [f32; 3],
    pub falloff: LightFalloff,
    pub casts_shadow: bool,
    pub shadow: ShadowSampling,
    pub shadow_projection: ShadowProjectionSettings,
    pub bake_mode: LightBakeMode,
    pub layers: u64,
    pub scope: SceneLightScope,
    /// Prepared scene rank of the owning node. Zero denotes a world light.
    #[doc(hidden)]
    pub node_rank: u16,
}

/// Coefficients of the punctual-light denominator in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightFalloff([f32; 3]);

impl Default for LightFalloff {
    fn default() -> Self {
        Self([0.0, 0.0, 1.0])
    }
}

impl LightFalloff {
    pub fn with_coefficients(self, coefficients: [Option<f64>; 3]) -> Self {
        let updated = std::array::from_fn(|axis| {
            coefficients[axis]
                .map(|value| value as f32)
                .filter(|value| value.is_finite())
                .map_or(self.0[axis], |value| value.max(0.0))
        });
        if updated == [0.0; 3] {
            Self([1.0, 0.0, 0.0])
        } else {
            Self(updated)
        }
    }

    pub fn coefficients(self) -> [f32; 3] {
        self.0
    }

    pub fn denominator(self, distance: f32, distance_squared: f32) -> f32 {
        let [constant, linear, quadratic] = self.0;
        (constant + linear * distance + quadratic * distance_squared).max(0.0001)
    }
}

/// Inclusive preorder interval in a prepared scene. Zero matches the whole scene.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneLightScope(u32);

impl SceneLightScope {
    pub(crate) fn subtree(first: u16, last: u16) -> Self {
        Self(u32::from(first) | (u32::from(last) << 16))
    }

    pub(in crate::scene3d) fn shifted(self, offset: u16) -> Self {
        if self.0 == 0 {
            self
        } else {
            let first = (self.0 & 0xffff) as u16;
            let last = (self.0 >> 16) as u16;
            Self::subtree(first + offset, last + offset)
        }
    }

    pub fn packed(self) -> u32 {
        self.0
    }

    pub fn contains(self, index: u16) -> bool {
        let index = u32::from(index);
        self.0 == 0 || index >= (self.0 & 0xffff) && index <= (self.0 >> 16)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightBakeMode {
    #[default]
    Disabled,
    Indirect,
    All,
}

impl LightBakeMode {
    pub(in crate::scene3d) fn from_name(name: &str) -> Self {
        match name {
            "indirect" => Self::Indirect,
            "all" => Self::All,
            _ => Self::Disabled,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ShadowFilter {
    Hard,
    #[default]
    Bilinear,
    Pcf4,
    Pcf8,
    Pcf16,
    Pcf32,
    Pcf64,
    Pcss,
}

impl ShadowFilter {
    pub fn taps(self) -> u32 {
        match self {
            Self::Hard => 0,
            Self::Bilinear => 1,
            Self::Pcf4 => 4,
            Self::Pcf8 => 8,
            Self::Pcf16 | Self::Pcss => 16,
            Self::Pcf32 => 32,
            Self::Pcf64 => 64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShadowRadius {
    Texels(f32),
    World(f32),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ShadowSamplePattern {
    #[default]
    Fixed,
    BlueNoise,
}

/// Receiver-side settings. Shadow map projection and depth caching are independent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSampling {
    pub filter: ShadowFilter,
    pub pattern: ShadowSamplePattern,
    pub strength: f32,
    pub radius: ShadowRadius,
    pub bias: Option<f32>,
}

impl Default for ShadowSampling {
    fn default() -> Self {
        Self {
            filter: ShadowFilter::Bilinear,
            pattern: ShadowSamplePattern::Fixed,
            strength: Self::DEFAULT_STRENGTH as f32,
            radius: ShadowRadius::Texels(Self::DEFAULT_RADIUS as f32),
            bias: None,
        }
    }
}

impl ShadowSampling {
    pub const DEFAULT_STRENGTH: f64 = 1.0;
    pub const DEFAULT_RADIUS: f64 = 2.0;

    pub(in crate::scene3d) fn prepare(
        filter: &str,
        pattern: &str,
        strength: f64,
        radius: f64,
        world_radius: Option<f64>,
        bias: Option<f64>,
    ) -> Self {
        let default = Self::default();
        let bounded =
            |value: f64, maximum: f64| value.is_finite().then(|| value.clamp(0.0, maximum) as f32);
        Self {
            filter: match filter {
                "hard" => ShadowFilter::Hard,
                "pcf4" => ShadowFilter::Pcf4,
                "pcf8" => ShadowFilter::Pcf8,
                "pcf16" => ShadowFilter::Pcf16,
                "pcf32" => ShadowFilter::Pcf32,
                "pcf64" => ShadowFilter::Pcf64,
                "pcss" => ShadowFilter::Pcss,
                _ => default.filter,
            },
            pattern: match pattern {
                "blue-noise" => ShadowSamplePattern::BlueNoise,
                _ => default.pattern,
            },
            strength: bounded(strength, 1.0).unwrap_or(default.strength),
            radius: world_radius
                .filter(|value| *value >= 0.0)
                .map(|value| value as f32)
                .filter(|value| value.is_finite())
                .map(ShadowRadius::World)
                .or_else(|| bounded(radius, 16.0).map(ShadowRadius::Texels))
                .unwrap_or(default.radius),
            bias: bias.and_then(|value| bounded(value, 0.05)),
        }
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ShadowMapPrecision {
    #[default]
    Depth32,
    Depth16,
}

impl ShadowMapPrecision {
    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "depth16" => Some(Self::Depth16),
            "depth32" => Some(Self::Depth32),
            _ => None,
        }
    }

    pub fn bytes(self) -> u32 {
        match self {
            Self::Depth32 => 4,
            Self::Depth16 => 2,
        }
    }
}

/// Per-light projection overrides. Receiver sampling is configured independently.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShadowProjectionSettings {
    pub far: Option<f32>,
    pub resolution: Option<u32>,
    pub precision: Option<ShadowMapPrecision>,
    pub cascades: Option<u8>,
    pub splits: [Option<f32>; 3],
    pub blend: Option<f32>,
    pub balance: Option<f32>,
    pub lock_texels: Option<bool>,
}

impl ShadowProjectionSettings {
    pub fn new(
        far: Option<f64>,
        resolution: Option<i64>,
        precision: &str,
        cascades: Option<i64>,
        splits: [Option<f64>; 3],
        blend: Option<f64>,
        balance: Option<f64>,
        lock_texels: Option<bool>,
    ) -> Self {
        let finite = |value: Option<f64>| value.map(|value| value as f32).filter(|v| v.is_finite());
        Self {
            far: finite(far).filter(|value| *value > 0.0),
            resolution: resolution
                .filter(|v| *v > 0)
                .map(|v| v.clamp(128, 4096) as u32),
            precision: ShadowMapPrecision::from_name(precision),
            cascades: cascades.map(|value| value.clamp(1, 4) as u8),
            splits: splits.map(|value| finite(value).filter(|v| *v > 0.0 && *v < 1.0)),
            blend: finite(blend).map(|value| value.clamp(0.0, 1.0)),
            balance: finite(balance).map(|value| value.clamp(0.0, 1.0)),
            lock_texels,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SceneLightSource {
    Directional {
        toward_light: [f32; 3],
    },
    Point {
        position: [f32; 3],
        inverse_range_squared: f32,
    },
    Spot {
        position: [f32; 3],
        inverse_range_squared: f32,
        toward_light: [f32; 3],
        cone_scale: f32,
        cone_offset: f32,
        outer_cos: f32,
    },
}

/// A per-model edit to a glTF light, addressed using its source node.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedLightOverride {
    pub node: String,
    pub enabled: bool,
    pub intensity_multiplier: f64,
    pub tint: Color,
    pub casts_shadow: Option<bool>,
    pub falloff: [Option<f64>; 3],
}

impl ImportedLightOverride {
    pub(crate) fn apply(&self, mut light: SceneLight) -> Option<SceneLight> {
        if !self.enabled {
            return None;
        }
        let multiplier = self.intensity_multiplier as f32;
        let multiplier = if multiplier.is_finite() {
            multiplier.max(0.0)
        } else {
            1.0
        };
        let tint = linear_color(self.tint);
        light.radiance = std::array::from_fn(|axis| light.radiance[axis] * tint[axis] * multiplier);
        light.casts_shadow = self.casts_shadow.unwrap_or(light.casts_shadow);
        if !matches!(light.source, SceneLightSource::Directional { .. }) {
            light.falloff = light.falloff.with_coefficients(self.falloff);
        }
        (light.radiance != [0.0; 3] && light.radiance.into_iter().all(f32::is_finite))
            .then_some(light)
    }
}
/// Convert the RGB portion of an XRack color to linear light.
pub fn linear_color(color: Color) -> [f32; 3] {
    let [r, g, b, _] = color.0.to_be_bytes();
    [r, g, b].map(|encoded| linear_srgb_channel(f32::from(encoded) / 255.0))
}

pub(crate) fn linear_srgb_channel(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

impl SceneLight {
    pub(crate) fn placed(
        self,
        origin: Vector3<f32>,
        rotation: UnitQuaternion<f32>,
    ) -> Option<Self> {
        if !origin.iter().all(|value| value.is_finite()) {
            return None;
        }
        self.transformed(
            |local| Some((origin + rotation * Vector3::from(local)).into()),
            |local| {
                rotation
                    .transform_vector(&Vector3::from(local))
                    .normalize()
                    .into()
            },
        )
    }
    pub(crate) fn is_valid(self) -> bool {
        self.radiance
            .into_iter()
            .chain(self.ambient)
            .all(|value| value.is_finite() && value >= 0.0)
            && match self.source {
                SceneLightSource::Directional { toward_light } => {
                    toward_light.into_iter().all(f32::is_finite) && toward_light != [0.0; 3]
                }
                SceneLightSource::Point {
                    position,
                    inverse_range_squared,
                } => {
                    position.into_iter().all(f32::is_finite)
                        && inverse_range_squared.is_finite()
                        && inverse_range_squared >= 0.0
                }
                SceneLightSource::Spot {
                    position,
                    inverse_range_squared,
                    toward_light,
                    cone_scale,
                    cone_offset,
                    outer_cos,
                } => {
                    position
                        .into_iter()
                        .chain(toward_light)
                        .chain([inverse_range_squared, cone_scale, cone_offset, outer_cos])
                        .all(f32::is_finite)
                        && inverse_range_squared >= 0.0
                        && toward_light != [0.0; 3]
                        && cone_scale > 0.0
                        && (0.0..=1.0).contains(&outer_cos)
                }
            }
    }

    pub(in crate::scene3d) fn transformed(
        self,
        position: impl Fn([f32; 3]) -> Option<[f32; 3]>,
        direction: impl Fn([f32; 3]) -> [f32; 3],
    ) -> Option<Self> {
        let source = match self.source {
            SceneLightSource::Point {
                position: local,
                inverse_range_squared,
            } => SceneLightSource::Point {
                position: position(local)?,
                inverse_range_squared,
            },
            SceneLightSource::Directional { toward_light } => SceneLightSource::Directional {
                toward_light: direction(toward_light),
            },
            SceneLightSource::Spot {
                position: local,
                inverse_range_squared,
                toward_light,
                cone_scale,
                cone_offset,
                outer_cos,
            } => SceneLightSource::Spot {
                position: position(local)?,
                inverse_range_squared,
                toward_light: direction(toward_light),
                cone_scale,
                cone_offset,
                outer_cos,
            },
        };
        Some(Self { source, ..self })
    }
}
