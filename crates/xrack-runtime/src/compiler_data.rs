//! Private root for the Bazel code generator. Only input types, parsers
//! and offline geometry processing are reachable here. Public hosts use
//! lib.rs, which adds reactive bindings, input dispatch and scene execution.
//!
//! The shared modules have extra methods used only by the application.
#![allow(dead_code)]

pub use xrack_core::{Color, ImageFormat, Length, Percent, shader_uniforms};
pub use xrack_syntax::builtins::{
    CAPTURE_TEXTURE_PREFIX, ItemKind, SHADER_EFFECT_TEXTURE_LIMIT, WindowGeometryProperty,
};
pub use xrack_syntax::item_schema::{ControlBehavior, UpdatePlan};
pub use xrack_syntax::property::PropertyId;

mod data;
pub use data::*;

mod input {
    pub(crate) mod document {
        use super::styled_text::{StyledText, StyledTextError, TextStyle};
        use crate::ImageAsset;
        mod blocks;
        mod css;
        mod font_css;
        mod font_options;
        mod images;
        mod lists;
        mod markup;
        mod paragraphs;
        mod selectors;
        mod tables;
        mod typography;
        pub use blocks::*;
        pub use font_options::*;
        pub use images::*;
        pub use lists::*;
        pub use paragraphs::*;
        pub use tables::*;
        pub use typography::*;
    }
    mod style_runs;
    pub(crate) mod styled_text;
}
pub use input::{document::*, styled_text::*};

mod scene {
    pub(crate) mod canvas_path;
    mod canvas_path_number;
    pub(crate) mod scene_plan;
    pub(crate) mod visual_transform;
}
pub use scene::{canvas_path::*, scene_plan::*, visual_transform::*};

mod host {
    pub(crate) mod image_animation;
    pub(crate) mod image_asset;
}
pub use host::{image_animation::*, image_asset::*};

pub mod scene3d {
    mod assets;
    mod bounds;
    pub use bounds::SceneBounds3D as Bounds3D;
    pub mod material_shader;
    mod prepared;
    mod sky_textures;
    mod surface;
    mod hierarchy {
        mod placement;
        pub(crate) use placement::SceneTransform;
    }
    mod particles {
        pub(crate) mod points;
    }
    mod mesh {
        pub(crate) mod animation;
        pub(crate) mod basis;
        pub(crate) mod blocks;
        mod catalog;
        pub(crate) mod cubemap;
        pub(crate) mod data;
        pub(crate) mod indices;
        pub(crate) mod material;
        pub(crate) mod material_snapshot;
        pub(crate) mod morph;
        pub(crate) mod nodes;
        pub(crate) mod options;
        pub(crate) mod primitives;
        pub(crate) mod skin;
        pub(crate) mod texture_data;
    }
    pub use mesh::{
        animation::*, basis::*, blocks::*, cubemap::*, data::*, indices::*, material::*,
        material_snapshot::MeshMaterial3D, morph::*, nodes::*, options::*, skin::*,
        texture_data::*,
    };
    pub use particles::points::*;
    pub use prepared::{
        MAIN_LAYER, Vector3D,
        camera::{CAMERA_MATRIX_FIELDS, Point3D, SceneCameraSettings},
        effect,
        environment::*,
        instances::InstanceTableData,
        lighting::*,
        model_blend::*,
        rotation::Quaternion3D,
        sky::*,
    };
    use prepared::{camera, instances as instance_table, lighting, rotation};
    pub use sky_textures::*;
    pub use surface::*;

    /// No live row keys, paging or reactive subscriptions while compiling.
    pub type SceneAssets = assets::SceneAssets<InstanceTableData>;
}

pub use scene3d::{
    Bounds3D, Mesh3D, MeshMaterial3D, MeshNode3D, Point3D, Quaternion3D, TextureData2D, Vector3D,
    effect as scene_effect, material_shader,
};
