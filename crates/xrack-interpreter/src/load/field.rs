//! Resolve the checked member once at load time. The hot path stores only
//! its typed read operation and never searches by the source spelling.
use crate::Value;
use xrack_mlir::OperationRef;
use xrack_syntax::ast::Type;

#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldReader(fn(Value) -> Option<Value>);

impl FieldReader {
    pub(super) fn from_operation(op: OperationRef<'_>) -> Result<Self, String> {
        let field = op.builtin_field()?;
        reader(field.owner, field.name).ok_or_else(|| format!("missing reader for {}", field.name))
    }

    pub(crate) fn read(self, value: Value) -> Option<Value> {
        (self.0)(value)
    }
}

macro_rules! read_member {
    (MeshNode3D, $input:ident, name) => {
        $input.name.clone()
    };
    (MeshNode3D, $input:ident, path) => {
        $input.path.clone()
    };
    (Transform3D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (Bounds2D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (Bounds3D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (MeshNode3D, $input:ident, valid) => {
        $input.valid()
    };
    (MeshAsset3D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (MeshMaterial3D, $input:ident, slot) => {
        $input.slot.clone()
    };
    (MeshMaterial3D, $input:ident, name) => {
        $input.name.clone()
    };
    (MeshMaterial3D, $input:ident, workflow) => {
        $input.workflow.clone()
    };
    (MeshMaterial3D, $input:ident, base_color_map) => {
        $input.base_color_map.clone()
    };
    (MeshMaterial3D, $input:ident, alpha_mode) => {
        $input.alpha_mode.clone()
    };
    (MeshMaterial3D, $input:ident, valid) => {
        $input.valid
    };
    (MeshMaterial3D, $input:ident, source_index) => {
        $input.source_index
    };
    (MeshMaterial3D, $input:ident, base_color) => {
        $input.base_color
    };
    (MeshMaterial3D, $input:ident, opacity) => {
        $input.opacity
    };
    (MeshMaterial3D, $input:ident, alpha_cutoff) => {
        $input.alpha_cutoff
    };
    (MeshMaterial3D, $input:ident, metalness) => {
        $input.metalness
    };
    (MeshMaterial3D, $input:ident, roughness) => {
        $input.roughness
    };
    (MeshMaterial3D, $input:ident, glossiness) => {
        $input.glossiness
    };
    (MeshMaterial3D, $input:ident, emissive_factor) => {
        $input.emissive_factor
    };
    (MeshMaterial3D, $input:ident, double_sided) => {
        $input.double_sided
    };
    (MeshMaterial3D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (RotationTrack3D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (Quaternion3D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (WalkResult3D, $input:ident, contacts) => {
        $input.contacts()
    };
    (TextureData3D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (TextureData2D, $input:ident, $member:ident) => {
        $input.$member()
    };
    (InstanceTable3D, $input:ident, count) => {
        $input.count()
    };
    (InstanceTable3D, $input:ident, loaded) => {
        $input.is_loaded()
    };
    (Instance3D, $input:ident, object_id) => {
        $input.object_id.clone()
    };
    (Instance3D, $input:ident, decomposable) => {
        $input.decomposable()
    };
    (Instance3D, $input:ident, orientation) => {
        $input.orientation()
    };
    (Instance3D, $input:ident, scale) => {
        $input.scale()
    };
    (RenderStats3D, $input:ident, work) => {
        $input.work.clone()
    };
    (RenderStats3D, $input:ident, graphics_backend) => {
        $input.graphics_backend.clone()
    };
    (Hit3D, $input:ident, object_id) => {
        $input.object_id.clone()
    };
    (Hit3D, $input:ident, hit_kind) => {
        $input.hit_kind().to_owned()
    };
    (Hit3D, $input:ident, item_source) => {
        $input.item_source().to_owned()
    };
    (Hit3D, $input:ident, item_position) => {
        $input.item_position()
    };
    (Hit3D, $input:ident, item_input) => {
        $input.item_input()
    };
    (Hit3D, $input:ident, item_child_id) => {
        $input.item_child_id().to_owned()
    };
    (Hit3D, $input:ident, item_child_kind) => {
        $input.item_child_kind().to_owned()
    };
    (Hit3D, $input:ident, item_child_position) => {
        $input.item_child_position()
    };
    ($owner:ident, $input:ident, $member:ident) => {
        $input.$member
    };
}

macro_rules! field_access {
    ($($owner:ident, $op:literal { $($name:literal => $member:ident: $result:ident,)* })*) => {
        fn reader(owner: Type, name: &str) -> Option<FieldReader> {
            match (owner, name) {
                $($((Type::$owner, $name) => Some(FieldReader(|value| match value {
                    Value::$owner(input) => Some(Value::$result(read_member!($owner, input, $member))),
                    _ => None,
                })),)*)*
                _ => None,
            }
        }
    };
}

xrack_syntax::builtin_value_fields!(field_access);
