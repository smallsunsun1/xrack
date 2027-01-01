use crate::ast::Type;

/// Fields of built-in values, including their MLIR operation and Rust member.
#[doc(hidden)]
#[macro_export]
macro_rules! builtin_value_fields {
    ($declare:ident) => {
        $declare! {
            KeyEvent, "key_field" {
                "key" => key: String,
                "text" => text: String,
                "repeat" => repeat: Bool,
                "modifiers" => modifiers: KeyModifiers,
            }
            KeyModifiers, "key_field" {
                "control" => control: Bool,
                "shift" => shift: Bool,
                "alt" => alt: Bool,
                "meta" => meta: Bool,
                "primary" => primary: Bool,
            }
            WheelEvent, "wheel_field" {
                "x" => x: Length,
                "y" => y: Length,
                "delta-x" => delta_x: Length,
                "delta-y" => delta_y: Length,
                "lines-x" => lines_x: Float,
                "lines-y" => lines_y: Float,
                "is-line" => is_line: Bool,
                "modifiers" => modifiers: KeyModifiers,
            }
            PointerEvent, "pointer_field" {
                "kind" => kind: PointerEventKind,
                "button" => button: PointerButton,
                "x" => x: Length,
                "y" => y: Length,
                "inside" => inside: Bool,
                "is-touch" => is_touch: Bool,
                "touch-finger-id" => touch_finger_id: Int,
                "modifiers" => modifiers: KeyModifiers,
            }
            TouchPoint, "touch_point_field" {
                "id" => id: Int,
                "x" => x: Length,
                "y" => y: Length,
                "start-x" => start_x: Length,
                "start-y" => start_y: Length,
                "inside" => inside: Bool,
            }
            Point2D, "point2d_field" {
                "x" => x: Length,
                "y" => y: Length,
            }
            Point3D, "point3d_field" {
                "x" => x: Float,
                "y" => y: Float,
                "z" => z: Float,
            }
            Transform3D, "transform3d_field" {
                "origin" => origin: Point3D,
                "basis-x" => basis_x: Vector3D,
                "basis-y" => basis_y: Vector3D,
                "basis-z" => basis_z: Vector3D,
            }
            Vector3D, "vector3d_field" {
                "x" => x: Float,
                "y" => y: Float,
                "z" => z: Float,
            }
            Hit3D, "hit3d_field" {
                "valid" => valid: Bool,
                "hit-kind" => hit_kind: String,
                "entering" => entering: Bool,
                "object-id" => object_id: String,
                "row-index" => row_index: Int,
                "mesh-node-index" => mesh_node_index: Int,
                "instance-index" => instance_index: Int,
                "section-plane-index" => section_plane_index: Int,
                "distance" => distance: Float,
                "position" => position: Point3D,
                "normal" => normal: Vector3D,
                "local-position" => local_position: Point3D,
                "local-normal" => local_normal: Vector3D,
                "item-source" => item_source: String,
                "item-position" => item_position: Point2D,
                "item-input" => item_input: Bool,
                "item-child-id" => item_child_id: String,
                "item-child-kind" => item_child_kind: String,
                "item-child-position" => item_child_position: Point2D,
                "u" => u: Float,
                "v" => v: Float,
            }
            PhysicsContact3D, "physics_contact3d_field" {
                "body" => body: Int,
                "position" => position: Point3D,
                "normal" => normal: Vector3D,
                "impulse" => impulse: Vector3D,
                "normal-impulse" => normal_impulse: Float,
            }
            PhysicsHit3D, "physics_hit3d_field" {
                "body" => body: Int,
                "distance" => distance: Float,
                "position" => position: Point3D,
                "normal" => normal: Vector3D,
                "sensor" => sensor: Bool,
            }
            WalkResult3D, "walk_result3d_field" {
                "position" => position: Point3D,
                "crossings" => crossings: Hit3DList,
                "contacts" => contacts: Hit3DList,
                "support" => support: Hit3D,
                "grounded" => grounded: Bool,
                "hit-wall" => hit_wall: Bool,
                "hit-ceiling" => hit_ceiling: Bool,
            }
            TextureData2D, "texture_data2d_field" {
                "valid" => is_valid: Bool,
                "width" => width: Int,
                "height" => height: Int,
                "wrap-u" => wrap_u: String,
                "wrap-v" => wrap_v: String,
                "min-filter" => min_filter: String,
                "mag-filter" => mag_filter: String,
                "mip-filter" => mip_filter: String,
                "max-anisotropy" => max_anisotropy: Int,
                "uv-set" => uv_set: Int,
                "uv-transform" => uv_transform: Transform2D,
            }
            TextureData3D, "texture_data3d_field" {
                "valid" => is_valid: Bool,
                "width" => width: Int,
                "height" => height: Int,
                "depth" => depth: Int,
            }
            InstanceTable3D, "instance_table3d_field" {
                "count" => count: Int,
                "loaded" => loaded: Bool,
            }
            RotationTrack3D, "rotation_track3d_field" {
                "valid" => valid: Bool,
                "count" => count: Int,
                "duration" => duration: Float,
            }
            Quaternion3D, "quaternion3d_field" {
                "x" => x: Float,
                "y" => y: Float,
                "z" => z: Float,
                "w" => w: Float,
            }
            Instance3D, "instance3d_field" {
                "valid" => valid: Bool,
                "object-id" => object_id: String,
                "row-index" => row_index: Int,
                "mesh-node-index" => mesh_node_index: Int,
                "instance-index" => instance_index: Int,
                "color" => color: Color,
                "origin" => origin: Point3D,
                "decomposable" => decomposable: Bool,
                "orientation" => orientation: Quaternion3D,
                "scale" => scale: Vector3D,
                "axis-x" => axis_x: Vector3D,
                "axis-y" => axis_y: Vector3D,
                "axis-z" => axis_z: Vector3D,
                "data-x" => data_x: Float,
                "data-y" => data_y: Float,
                "data-z" => data_z: Float,
                "data-w" => data_w: Float,
            }
            Bounds3D, "bounds3d_field" {
                "valid" => valid: Bool,
                "min" => min: Point3D,
                "max" => max: Point3D,
                "center" => center: Point3D,
                "size" => size: Vector3D,
            }
            MeshNode3D, "mesh_node3d_field" {
                "valid" => valid: Bool,
                "source-index" => source_index: Int,
                "parent-index" => parent_index: Int,
                "name" => name: String,
                "path" => path: String,
                "origin" => origin: Point3D,
                "axis-x" => axis_x: Vector3D,
                "axis-y" => axis_y: Vector3D,
                "axis-z" => axis_z: Vector3D,
                "has-mesh" => has_mesh: Bool,
                "has-camera" => has_camera: Bool,
                "has-light" => has_light: Bool,
            }
            MeshMaterial3D, "mesh_material3d_field" {
                "valid" => valid: Bool,
                "source-index" => source_index: Int,
                "slot" => slot: String,
                "name" => name: String,
                "workflow" => workflow: String,
                "base-color" => base_color: Color,
                "base-color-map" => base_color_map: TextureData2D,
                "opacity" => opacity: Float,
                "alpha-mode" => alpha_mode: String,
                "alpha-cutoff" => alpha_cutoff: Float,
                "metalness" => metalness: Float,
                "roughness" => roughness: Float,
                "glossiness" => glossiness: Float,
                "emissive-factor" => emissive_factor: Vector3D,
                "double-sided" => double_sided: Bool,
                "normal-strength" => normal_strength: Float,
                "clearcoat-normal-strength" => clearcoat_normal_strength: Float,
                "occlusion-amount" => occlusion_amount: Float,
                "specular-amount" => specular_amount: Float,
                "specular-tint" => specular_tint: Float,
                "specular-color" => specular_color: Color,
                "clearcoat" => clearcoat: Float,
                "clearcoat-roughness" => clearcoat_roughness: Float,
                "transmission" => transmission: Float,
                "index-of-refraction" => index_of_refraction: Float,
                "thickness" => thickness: Float,
                "attenuation-distance" => attenuation_distance: Float,
                "attenuation-color" => attenuation_color: Color,
                "dispersion" => dispersion: Float,
                "anisotropy-strength" => anisotropy_strength: Float,
                "anisotropy-rotation" => anisotropy_rotation: Float,
                "sheen-color" => sheen_color: Color,
                "sheen-roughness" => sheen_roughness: Float,
                "subsurface" => subsurface: Float,
                "subsurface-radius" => subsurface_radius: Float,
                "hair-strength" => hair_strength: Float,
                "hair-tangent" => hair_tangent: Vector3D,
                "diffuse-transmission" => diffuse_transmission: Float,
                "diffuse-transmission-color" => diffuse_transmission_color: Color,
                "iridescence-factor" => iridescence_factor: Float,
                "iridescence-index-of-refraction" => iridescence_index_of_refraction: Float,
                "iridescence-thickness-minimum" => iridescence_thickness_minimum: Float,
                "iridescence-thickness-maximum" => iridescence_thickness_maximum: Float,
            }
            MeshAsset3D, "mesh_asset3d_field" {
                "loaded" => is_loaded: Bool,
                "bounds" => bounds: Bounds3D,
            }
            Bounds2D, "bounds2d_field" {
                "valid" => valid: Bool,
                "min" => min: Point2D,
                "max" => max: Point2D,
                "width" => width: Length,
                "height" => height: Length,
            }
            ViewRay3D, "viewray3d_field" {
                "origin" => origin: Point3D,
                "direction" => direction: Vector3D,
                "near-distance" => near_distance: Float,
                "far-distance" => far_distance: Float,
                "valid" => valid: Bool,
            }
            ProjectedPoint3D, "projected_point3d_field" {
                "point" => point: Point2D,
                "depth" => depth: Float,
                "valid" => valid: Bool,
                "inside" => inside: Bool,
            }
            SurfaceAnchor3D, "surface_anchor3d_field" {
                "position" => position: Point3D,
                "valid" => valid: Bool,
            }
            RenderStats3D, "render_stats3d_field" {
                "valid" => valid: Bool,
                "revision" => revision: Int,
                "frame" => frame: Int,
                "work" => work: String,
                "output-width" => output_width: Int,
                "output-height" => output_height: Int,
                "raster-width" => raster_width: Int,
                "raster-height" => raster_height: Int,
                "samples" => samples: Int,
                "cpu-micros" => cpu_micros: Int,
                "commands-complete" => commands_complete: Bool,
                "render-passes" => render_passes: Int,
                "compute-passes" => compute_passes: Int,
                "compute-dispatches" => compute_dispatches: Int,
                "draw-calls" => draw_calls: Int,
                "draw-vertex-references" => draw_vertex_references: Int,
                "mesh-draws" => mesh_draws: Int,
                "mesh-vertices" => mesh_vertices: Int,
                "sprite-draws" => sprite_draws: Int,
                "sprites" => sprites: Int,
                "particle-budget" => particle_budget: Int,
                "particle-candidates" => particle_candidates: Int,
                "particle-submitted" => particle_submitted: Int,
                "particle-prepare-micros" => particle_prepare_micros: Int,
                "shadow-passes" => shadow_passes: Int,
                "reflection-faces" => reflection_faces: Int,
                "capture-passes" => capture_passes: Int,
                "depth-prepass-draws" => depth_prepass_draws: Int,
                "mesh-upload-bytes" => mesh_upload_bytes: Int,
                "frame-timing-valid" => frame_timing_valid: Bool,
                "frame-interval-micros" => frame_interval_micros: Int,
                "max-frame-interval-micros" => max_frame_interval_micros: Int,
                "frames-per-second" => frames_per_second: Int,
                "frame-timing-truncated" => frame_timing_truncated: Bool,
                "presentation-frame" => presentation_frame: Int,
                "presentation-timing-valid" => presentation_timing_valid: Bool,
                "presentation-interval-micros" => presentation_interval_micros: Int,
                "max-presentation-interval-micros" => max_presentation_interval_micros: Int,
                "presentations-per-second" => presentations_per_second: Int,
                "presentation-timing-truncated" => presentation_timing_truncated: Bool,
                "resource-frame" => resource_frame: Int,
                "graphics-backend" => graphics_backend: String,
                "cached-mesh-buffers" => cached_mesh_buffers: Int,
                "cached-mesh-bytes" => cached_mesh_bytes: Int,
                "cached-textures" => cached_textures: Int,
                "cached-texture-bytes" => cached_texture_bytes: Int,
                "packed-texture-bytes" => packed_texture_bytes: Int,
                "viewport-cache-bytes" => viewport_cache_bytes: Int,
                "scene-draw-pipelines" => scene_draw_pipelines: Int,
                "effect-pipelines" => effect_pipelines: Int,
                "sky-compute-pipelines" => sky_compute_pipelines: Int,
                "allocator-available" => allocator_available: Bool,
                "device-allocations" => device_allocations: Int,
                "device-allocated-bytes" => device_allocated_bytes: Int,
                "device-reserved-bytes" => device_reserved_bytes: Int,
                "gpu-supported" => gpu_supported: Bool,
                "gpu-valid" => gpu_valid: Bool,
                "gpu-nanos" => gpu_nanos: Int,
                "gpu-passes" => gpu_passes: Int,
                "gpu-truncated" => gpu_truncated: Bool,
            }
            Vector2D, "vector2d_field" {
                "x" => x: Length,
                "y" => y: Length,
            }
            Date, "date_field" {
                "year" => year: Int,
                "month" => month: Int,
                "day" => day: Int,
            }
            Time, "time_field" {
                "hour" => hour: Int,
                "minute" => minute: Int,
                "second" => second: Int,
            }
            Font, "font_field" {
                "family" => family: String,
                "size" => size: Length,
                "weight" => weight: Int,
                "italic" => italic: Bool,
            }
        }
    };
}

/// Checked identity of one built-in field. The schema owns the source name,
/// MLIR operation, Rust access path, and result type. Actual reads belong to
/// the execution backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinField {
    pub owner: Type,
    pub name: &'static str,
    pub operation: &'static str,
    pub member: &'static str,
    pub ty: Type,
}

macro_rules! field_type {
    ($($owner:ident, $op:literal { $($name:literal => $member:ident: $result:ident,)* })*) => {
        impl Type {
            pub fn builtin_fields(&self) -> &'static [&'static str] {
                match self {
                    $(Self::$owner => &[$($name),*],)*
                    _ => &[],
                }
            }

            pub fn builtin_field(&self, name: &str) -> Option<BuiltinField> {
                match (self, name) {
                    $($((Self::$owner, $name) => Some(BuiltinField {
                        owner: Self::$owner,
                        name: $name,
                        operation: $op,
                        member: stringify!($member),
                        ty: Self::$result,
                    }),)*)*
                    _ => None,
                }
            }
        }
    };
}

builtin_value_fields!(field_type);
