//! Preconditioned, immutable environment probes.
use std::io::Read;
pub fn environment_resource_key(url: &str) -> String {
    format!("xrack:environment:{url}")
}

/// Linear RGB9E5 cubemap, mip-major and face-major, with nine convolved
/// spherical harmonic coefficients for diffuse irradiance divided by pi.
pub struct EnvironmentProbe {
    diffuse: [[f32; 3]; 9],
    upper_diffuse: [[f32; 3]; 9],
    texels: Box<[u8]>,
}

impl EnvironmentProbe {
    pub const FACE_SIZE: u32 = 128;
    pub const LEVELS: u32 = Self::FACE_SIZE.ilog2() + 1;
    pub const BYTE_LEN: usize = ((Self::FACE_SIZE * Self::FACE_SIZE * 4 - 1) / 3 * 6 * 4) as usize;

    #[doc(hidden)]
    pub fn new(
        diffuse: [[f32; 3]; 9],
        upper_diffuse: [[f32; 3]; 9],
        texels: Vec<u8>,
    ) -> Option<Self> {
        (texels.len() == Self::BYTE_LEN
            && diffuse
                .iter()
                .chain(&upper_diffuse)
                .flatten()
                .all(|value| value.is_finite()))
        .then(|| Self {
            diffuse,
            upper_diffuse,
            texels: texels.into_boxed_slice(),
        })
    }

    #[doc(hidden)]
    pub fn from_packed(
        diffuse: [[f32; 3]; 9],
        upper_diffuse: [[f32; 3]; 9],
        compressed: &[u8],
    ) -> Option<Self> {
        let mut texels = Vec::with_capacity(Self::BYTE_LEN);
        flate2::read::ZlibDecoder::new(compressed)
            .take(Self::BYTE_LEN as u64 + 1)
            .read_to_end(&mut texels)
            .ok()?;
        Self::new(diffuse, upper_diffuse, texels)
    }

    pub fn diffuse(&self) -> &[[f32; 3]; 9] {
        &self.diffuse
    }

    #[doc(hidden)]
    pub fn upper_diffuse(&self) -> &[[f32; 3]; 9] {
        &self.upper_diffuse
    }

    pub fn texels(&self) -> &[u8] {
        &self.texels
    }
}

impl std::fmt::Debug for EnvironmentProbe {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EnvironmentProbe")
            .field("face_size", &Self::FACE_SIZE)
            .finish()
    }
}

impl PartialEq for EnvironmentProbe {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
