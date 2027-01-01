//! Import options and content keys shared with the compiler.
/// Import-time preparation for a mesh file. Both options default to false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshImportOptions {
    pub automatic_lod: bool,
    pub lightmap_uv: bool,
}

impl MeshImportOptions {
    pub fn from_operation(name: &str) -> Option<Self> {
        Self::from_operation_kind(xrack_syntax::operation::OperationKind::parse(name))
    }

    pub fn from_operation_kind(name: xrack_syntax::operation::OperationKind) -> Option<Self> {
        use xrack_syntax::operation::OperationKind;
        let [automatic_lod, lightmap_uv] = match name {
            OperationKind::MeshUrl => [false, false],
            OperationKind::MeshLodUrl => [true, false],
            OperationKind::MeshLightmapUrl => [false, true],
            OperationKind::MeshLodLightmapUrl => [true, true],
            _ => return None,
        };
        Some(Self {
            automatic_lod,
            lightmap_uv,
        })
    }
}
pub fn mesh_resource_key(path: &str, options: MeshImportOptions) -> String {
    let prefix = match (options.automatic_lod, options.lightmap_uv) {
        (false, false) => "asset",
        (true, false) => "asset-lod",
        (false, true) => "asset-lightmap",
        (true, true) => "asset-lod-lightmap",
    };
    format!("{prefix}:{path}")
}
