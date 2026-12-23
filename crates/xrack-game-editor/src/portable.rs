//! Native decoders run while packaging. The browser receives immutable
//! textures, meshes and PCM buffers and runs the ordinary fixed-step world.
pub mod assets {
    use std::{collections::BTreeMap, io};
    pub type Sounds = BTreeMap<String, xrack_game::audio::SoundClip>;
    pub type Images = BTreeMap<String, xrack_runtime::TextureData2D>;
    #[derive(Default, Clone)]
    pub struct Assets {
        pub sounds: Sounds,
        pub images: Images,
        pub meshes: BTreeMap<String, xrack_runtime::MeshAsset3D>,
    }
    pub fn validate_bank(bank: &Sounds) -> io::Result<()> {
        if bank
            .values()
            .fold(0usize, |n, c| n.saturating_add(c.bytes()))
            > 128 * 1024 * 1024
        {
            return Err(io::Error::other("Decoded sound library exceeds 128 MiB"));
        }
        Ok(())
    }
}
