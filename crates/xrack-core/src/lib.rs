//! Shared value types and shader interfaces. No component state, rendering or physics.
#[doc(hidden)]
pub mod forward_view;
#[doc(hidden)]
pub mod sampling;
pub mod scene_effect;
pub mod shader_uniforms;

/// RGBA8 payload limits shared by MLIR validation and runtime constructors.
pub mod texture_limits {
    pub const IMAGE_PIXELS: u32 = i32::MAX as u32 / 4;
    pub const VOLUME_SIDE: u32 = 256;
    pub const VOLUME_BYTES: usize = 16 * 1024 * 1024;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Length(pub f64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Percent(pub f64);

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    #[doc(hidden)]
    pub fn normalized_rgba(self) -> [f64; 4] {
        self.0.to_be_bytes().map(|byte| f64::from(byte) / 255.0)
    }

    /// Determine the hue sector of a chromatic RGB sample.
    #[doc(hidden)]
    pub fn hue_sector([red, green, blue]: [f64; 3], high: f64, chroma: f64) -> f64 {
        let sector = if high == red {
            (green - blue) / chroma
        } else if high == green {
            (blue - red) / chroma + 2.0
        } else {
            (red - green) / chroma + 4.0
        };
        sector.rem_euclid(6.0)
    }

    #[doc(hidden)]
    pub fn chromatic_rgb(sector: f64, chroma: f64) -> [f64; 3] {
        let middle = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
        match sector as u8 {
            0 => [chroma, middle, 0.0],
            1 => [middle, chroma, 0.0],
            2 => [0.0, chroma, middle],
            3 => [0.0, middle, chroma],
            4 => [middle, 0.0, chroma],
            _ => [chroma, 0.0, middle],
        }
    }

    #[doc(hidden)]
    pub fn from_rgba(red: i64, green: i64, blue: i64, alpha: f64) -> Self {
        let channel = |value: i64| value.clamp(0, 255) as u32;
        let rgb = (channel(red) << 24) | (channel(green) << 16) | (channel(blue) << 8);
        Self(rgb).with_alpha(alpha)
    }

    #[doc(hidden)]
    pub fn with_alpha(self, alpha: f64) -> Self {
        let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
        Self((self.0 & 0xffff_ff00) | alpha)
    }

    #[doc(hidden)]
    pub fn mix(self, other: Self, amount: f64) -> Self {
        let amount = if amount.is_nan() {
            0.0
        } else {
            amount.clamp(0.0, 1.0)
        };
        mix_color(self, other, amount)
    }

    /// Decode the RGB and RGBA spellings accepted by the XR dialect.
    #[doc(hidden)]
    pub fn parse_hex_literal(spelling: &str) -> Option<Self> {
        let digits = spelling.strip_prefix('#')?;
        if !matches!(digits.len(), 3 | 4 | 6 | 8)
            || !digits.bytes().all(|digit| digit.is_ascii_hexdigit())
        {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        let rgba = match digits.len() {
            3 | 4 => {
                let expanded = (0..digits.len()).rev().fold(0, |rgba, index| {
                    let digit = (value >> (index * 4)) & 0xf;
                    (rgba << 8) | (digit * 17)
                });
                if digits.len() == 3 {
                    (expanded << 8) | 0xff
                } else {
                    expanded
                }
            }
            6 => (value << 8) | 0xff,
            _ => value,
        };
        Some(Self(rgba))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

/// Display transform for scene-linear HDR radiance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SceneToneMap {
    None = 0,
    Linear = 1,
    #[default]
    Reinhard = 2,
    Aces = 3,
    HejlDawson = 4,
    Filmic = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    Png,
    Svg,
    /// Tightly packed row-major RGBA8, with straight alpha.
    Rgba8,
}

#[doc(hidden)]
pub fn mix_color(a: Color, b: Color, amount: f64) -> Color {
    let mix = |a: f64, b: f64, amount: f64| a * (1.0 - amount) + b * amount;
    let channels = [24, 16, 8, 0].map(|shift| {
        mix(
            f64::from((a.0 >> shift) & 255),
            f64::from((b.0 >> shift) & 255),
            amount,
        )
        .round()
        .clamp(0.0, 255.0) as u32
    });
    let [r, g, b, a] = channels;
    Color((r << 24) | (g << 16) | (b << 8) | a)
}

/// Geometry supplied by the host in window-local logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowGeometry {
    /// Width and height of the drawable area.
    pub size: [f64; 2],
    /// Native safe area in left, top, right, bottom order.
    pub safe_area: [f64; 4],
    /// Insets applied to the content, including any docked keyboard.
    pub content_insets: [f64; 4],
    /// The input area overlapping this view, in x, y, width, height order.
    pub keyboard: Option<[f64; 4]>,
}

impl WindowGeometry {
    pub fn content_size(self) -> [f64; 2] {
        let [left, top, right, bottom] = self.content_insets;
        [
            (self.size[0] - left - right).max(0.0),
            (self.size[1] - top - bottom).max(0.0),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::shader_uniforms::*;
    use super::*;

    #[test]
    fn geometry_and_color_conversions_keep_the_runtime_contract() {
        let geometry = WindowGeometry {
            size: [120.0, 20.0],
            content_insets: [10.0, 12.0, 5.0, 12.0],
            ..Default::default()
        };
        assert_eq!(geometry.content_size(), [105.0, 0.0]);
        let color = Color::parse_hex_literal("#f00").unwrap();
        assert_eq!(color, Color(0xff0000ff));
        assert_eq!(color.mix(Color(0), f64::NAN), color);
        assert_eq!(color.mix(Color(0), 0.5), Color(0x80000080));
    }

    #[test]
    fn effect_and_editor_share_uniform_slot_limits() {
        let fields = [ShaderUniformField {
            name: "matrix".into(),
            kind: ShaderUniformType::Mat3,
        }];
        let mut header = String::new();
        write_uniform_schema(&mut header, &fields);
        assert_eq!(read_uniform_schema(&header, 3), fields);
        assert!(read_uniform_schema(&header, 2).is_empty());
        let mut effect = String::new();
        scene_effect::write_effect_uniforms_header(&mut effect, &fields);
        assert_eq!(scene_effect::effect_uniform_fields(&effect), fields);
    }
}
