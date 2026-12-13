use super::*;

pub(super) fn geometry_function(
    kind: xrack_syntax::builtins::GeometryFunction,
    inputs: &[Value],
    program: &Program,
    lifetime: &xrack_runtime::ComponentLifetime,
) -> Result<Value> {
    use xrack_runtime::{Point2D, Quaternion3D, Transform2D, Transform3D, Vector2D, scene3d};
    use xrack_syntax::builtins::GeometryFunction::*;
    fn tile_cells(value: &Value) -> Result<xrack_runtime::TileCells<'_>> {
        match value {
            Value::IntList(cells) => Ok(xrack_runtime::TileCells::Slice(cells)),
            Value::IntModel(cells) => Ok(xrack_runtime::TileCells::Model(cells)),
            _ => Err(evaluation("expected a tile index list")),
        }
    }
    fn tile_path_options(inputs: &[Value]) -> Result<(bool, xrack_runtime::TileCells<'_>)> {
        match inputs {
            [] => Ok((false, xrack_runtime::TileCells::Slice(&[]))),
            [Value::Bool(diagonal)] => Ok((*diagonal, xrack_runtime::TileCells::Slice(&[]))),
            [Value::Bool(diagonal), costs] => Ok((*diagonal, tile_cells(costs)?)),
            _ => Err(evaluation(
                "expected an optional diagonal flag and traversal costs",
            )),
        }
    }
    let look_up = |tail: &[Value]| match tail {
        [] => Ok(xrack_runtime::Vector3D::new(0.0, 1.0, 0.0)),
        [Value::Vector3D(up)] => Ok(*up),
        _ => Err(evaluation("invalid up vector for target orientation")),
    };
    let optional_layers = |tail: &[Value]| match tail {
        [] => Ok(None),
        [Value::Int(mask)] => Ok(Some(*mask)),
        _ => Err(evaluation("invalid scene layer mask")),
    };
    fn query_rows(value: &Value) -> Result<std::borrow::Cow<'_, [i64]>> {
        match value {
            Value::IntList(rows) => Ok(std::borrow::Cow::Borrowed(rows)),
            Value::IntModel(rows) => Ok(std::borrow::Cow::Owned(rows.snapshot())),
            _ => Err(evaluation("invalid scene row list")),
        }
    }
    let query_row = |value: &Value| match value {
        Value::Int(row) => Ok(*row),
        _ => Err(evaluation("invalid scene row index")),
    };
    let query_model = |value: &Value, renderables| match value {
        Value::RecordList(records) => Ok(program.prepare_scene(records, renderables)),
        Value::SceneObjects(scene) => Ok(scene.clone()),
        _ => Err(evaluation(
            "expected scene object records or a prepared scene model",
        )),
    };
    if kind.world_layouts().is_some() {
        return xrack_runtime::world::bridge::evaluate(
            kind,
            inputs,
            &|parent, name| {
                let field = program
                    .records
                    .get(parent)?
                    .fields
                    .iter()
                    .find(|f| f.name == name)?;
                match &field.ty {
                    ValueType::Record(child) | ValueType::RecordList(child) => {
                        Some(child.to_string())
                    }
                    _ => None,
                }
            },
            lifetime,
        )
        .ok_or_else(|| evaluation("invalid world operation or frame"));
    }
    Ok(match (kind, inputs) {
        (QuaternionIdentity, []) => Quaternion3D::IDENTITY.into(),
        (
            QuaternionNew,
            [
                Value::Float(x),
                Value::Float(y),
                Value::Float(z),
                Value::Float(w),
            ],
        ) => Quaternion3D::new(*x, *y, *z, *w).into(),
        (QuaternionAxisAngle, [Value::Vector3D(axis), Value::Float(degrees)]) => {
            Quaternion3D::from_axis_angle(*axis, *degrees).into()
        }
        (QuaternionEuler, [Value::Vector3D(angles)]) => Quaternion3D::from_euler(*angles).into(),
        (QuaternionLookRotation, [Value::Vector3D(forward), up @ ..]) => {
            Quaternion3D::look_rotation(*forward, look_up(up)?).into()
        }
        (QuaternionLookAt, [Value::Point3D(from), Value::Point3D(target), up @ ..]) => {
            Quaternion3D::look_at(*from, *target, look_up(up)?).into()
        }
        (QuaternionCompose, [Value::Quaternion3D(first), Value::Quaternion3D(next)]) => {
            first.then(*next).into()
        }
        (QuaternionInverse, [Value::Quaternion3D(rotation)]) => rotation.inverse().into(),
        (
            QuaternionSlerp,
            [
                Value::Quaternion3D(from),
                Value::Quaternion3D(to),
                Value::Float(progress),
            ],
        ) => from.slerp(*to, *progress).into(),
        (QuaternionRotate, [Value::Quaternion3D(rotation), Value::Vector3D(vector)]) => {
            rotation.rotate(*vector).into()
        }
        (MaterialMapNames3D, [Value::MeshMaterial3D(material)]) => {
            Value::StringModel(material.map_names())
        }
        (MaterialMap3D, [Value::MeshMaterial3D(material), Value::String(role)]) => {
            material.map(role).into()
        }
        (
            MaterialWithMap3D,
            [
                Value::MeshMaterial3D(material),
                Value::String(role),
                Value::TextureData2D(map),
            ],
        ) => material.with_map(role, map).into(),
        (MaterialWithoutMap3D, [Value::MeshMaterial3D(material), Value::String(role)]) => {
            material.without_map(role).into()
        }
        (CreateMaterial3D, [properties @ Value::Record(_)]) => {
            xrack_runtime::MeshMaterial3D::from_style(program.material_style(properties)).into()
        }
        (
            MaterialWithProperties3D,
            [
                Value::MeshMaterial3D(material),
                properties @ Value::Record(_),
            ],
        ) => material
            .with_style(program.material_style(properties))
            .into(),
        (kind, [asset, args @ ..]) if kind.uses_mesh_asset() => {
            let asset = match asset {
                Value::String(key) => program.scene_assets.meshes.get(key),
                Value::MeshAsset3D(asset) => asset.asset(),
                _ => return Err(evaluation("invalid mesh asset query")),
            };
            match (kind, args) {
                (MeshNode3D, [Value::String(selector)]) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.node(selector)
                    })
                    .into(),
                (MeshNode3D, [Value::Int(index)]) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.node_at(*index)
                    })
                    .into(),
                (MeshNodeIndices3D, []) => Value::IntModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.node_indices("all")
                    }),
                ),
                (MeshNodeIndices3D, [Value::String(kind)]) => Value::IntModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.node_indices(kind)
                    }),
                ),
                (MeshMaterial3D, [Value::String(slot)]) => asset
                    .map_or_else(xrack_runtime::MeshMaterial3D::default, |asset| {
                        asset.material(slot, "")
                    })
                    .into(),
                (MeshMaterial3D, [Value::String(slot), Value::String(variant)]) => asset
                    .map_or_else(xrack_runtime::MeshMaterial3D::default, |asset| {
                        asset.material(slot, variant)
                    })
                    .into(),
                (MeshMaterialSlots3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_slot_selectors("")
                    }),
                ),
                (MeshMaterialSlots3D, [Value::String(variant)]) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_slot_selectors(variant)
                    }),
                ),
                (MeshMaterialVariants3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_variant_selectors()
                    }),
                ),
                (MeshAnimationClips3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.animation_clip_selectors()
                    }),
                ),
                (MeshTextureSelectors3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.texture_selectors()
                    }),
                ),
                (MeshTexture3D, [Value::String(selector)]) => asset
                    .map_or_else(xrack_runtime::TextureData2D::default, |asset| {
                        asset.texture(selector)
                    })
                    .into(),
                (MeshAnimationDuration3D, [Value::String(clip)]) => asset
                    .map_or(0.0, |asset| asset.animation_duration(clip))
                    .into(),
                (
                    MeshAnimationNode3D,
                    [
                        Value::String(clip),
                        Value::Float(time),
                        Value::String(selector),
                    ],
                ) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.animation_node(clip, *time, selector)
                    })
                    .into(),
                _ => return Err(evaluation("invalid mesh asset query arguments")),
            }
        }
        (SceneNode3D, [model, Value::String(object), Value::String(selector)]) => {
            query_model(model, true)?
                .scene_node(object, selector)
                .into()
        }
        (SceneNode3D, [model, Value::String(object), Value::Int(index)]) => {
            query_model(model, true)?
                .scene_node_at(object, *index)
                .into()
        }
        (GeometryStatus3D, [Value::SceneObjects(model), Value::String(object)]) => {
            model.geometry_status(object).to_owned().into()
        }
        (GeometryError3D, [Value::SceneObjects(model), Value::String(object)]) => {
            model.geometry_error(object).to_owned().into()
        }
        (Bounds3D, [model, layers @ ..]) => query_model(model, true)?
            .bounds(optional_layers(layers)?)
            .into(),
        (VectorDot3D, [Value::Vector3D(left), Value::Vector3D(right)]) => left.dot(*right).into(),
        (VectorAngle3D, [Value::Vector3D(left), Value::Vector3D(right)]) => {
            left.angle_between(*right).into()
        }
        (VectorCross3D, [Value::Vector3D(left), Value::Vector3D(right)]) => {
            left.cross(*right).into()
        }
        (VectorNormalized3D, [Value::Vector3D(vector)]) => vector.normalized().into(),
        (
            PlaneHit3D,
            [
                Value::ViewRay3D(ray),
                Value::Point3D(point),
                Value::Vector3D(normal),
            ],
        ) => ray.plane_hit(*point, *normal).into(),
        (SubtreeBounds3D, [model, Value::String(target), layers @ ..]) => query_model(model, true)?
            .subtree_bounds(target, optional_layers(layers)?)
            .into(),
        (Combine3D, [Value::SceneObjects(shared), Value::SceneObjects(local)]) => {
            Value::SceneObjects(program.scene_projections.combine_scenes(shared, local))
        }
        (NodeReference3D, [Value::SceneObjects(model), Value::Int(row)]) => {
            model.node_reference(*row).into()
        }
        (ResolveSurfaceAnchor3D, [Value::SceneObjects(model), Value::SurfaceAnchor3D(anchor)]) => {
            xrack_runtime::scene3d::resolve_surface_anchor(model, anchor.clone()).into()
        }
        (ResolveNode3D, [Value::SceneObjects(model), Value::String(reference)]) => {
            model.resolve_node(reference).into()
        }
        (Fragment3D, [Value::RecordList(records)]) => {
            Value::SceneObjects(program.prepare_scene_variant(
                records,
                true,
                xrack_runtime::scene3d::ScenePreparation::Fragment,
            ))
        }
        (
            Mount3D,
            [
                Value::SceneObjects(fragment),
                Value::String(key),
                Value::Point3D(position),
                options @ ..,
            ],
        ) => {
            let active = matches!(options.first(), None | Some(Value::Bool(true)));
            let orientation = match options.get(1) {
                Some(Value::Quaternion3D(value)) => *value,
                _ => xrack_runtime::Quaternion3D::IDENTITY,
            };
            let scale = match options.get(2) {
                Some(Value::Vector3D(value)) => *value,
                _ => xrack_runtime::Vector3D::new(1.0, 1.0, 1.0),
            };
            Value::SceneObjects(fragment.mount_fragment(key, *position, orientation, scale, active))
        }
        (
            Attach3D,
            [
                Value::SceneObjects(scene),
                Value::String(parent),
                Value::SceneObjects(child),
                Value::String(key),
                options @ ..,
            ],
        ) => {
            let active = matches!(options.first(), None | Some(Value::Bool(true)));
            Value::SceneObjects(
                program
                    .scene_projections
                    .attach_scene(scene, parent, child, key, active),
            )
        }
        (
            Repeat3D,
            [
                Value::SceneObjects(fragment),
                keys,
                Value::InstanceTable3D(placements),
            ],
        ) => {
            let keys = match keys {
                Value::StringModel(keys) => std::borrow::Cow::Owned(keys.snapshot()),
                Value::StringList(keys) => std::borrow::Cow::Borrowed(keys.as_slice()),
                _ => return Err(evaluation("expected string keys for the repeated scene")),
            };
            Value::SceneObjects(fragment.repeat_fragment(&keys, placements))
        }
        (RepeatRows3D, [Value::SceneObjects(fragment), Value::RecordList(rows)]) => {
            Value::SceneObjects(program.scene_projections.repeat_record_rows(fragment, rows))
        }
        (GridIndices3D, [Value::Int(columns), Value::Int(count)]) => {
            Value::IntModel(xrack_runtime::scene3d::grid_indices(*columns, *count))
        }
        (Prepare3D, [Value::RecordList(records)]) => {
            Value::SceneObjects(program.prepare_scene_variant(
                records,
                true,
                xrack_runtime::scene3d::ScenePreparation::Mountable,
            ))
        }
        (Prepare3D, [Value::RecordList(records), Value::PhysicsWorld3D(world)]) => {
            Value::SceneObjects(
                program
                    .prepare_scene_variant(
                        records,
                        true,
                        xrack_runtime::scene3d::ScenePreparation::Mountable,
                    )
                    .resolve_physics(world),
            )
        }
        (QuaternionTrack, [Value::RecordList(keys)]) => {
            program.scene_projections.record_rotation_track(keys).into()
        }
        (QuaternionTrackKeys, keys) => {
            let (pairs, remainder) = keys.as_chunks::<2>();
            if pairs.is_empty() || !remainder.is_empty() {
                return Err(evaluation("invalid rotation track key pairs"));
            }
            let keys = pairs
                .iter()
                .map(|pair| match pair {
                    [Value::Float(time), Value::Quaternion3D(orientation)] => {
                        Ok((*time, *orientation))
                    }
                    _ => Err(evaluation("invalid rotation track key")),
                })
                .collect::<Result<_>>()?;
            xrack_runtime::RotationTrack3D::new(keys).into()
        }
        (QuaternionSample, [Value::RotationTrack3D(track), Value::Float(time)]) => {
            track.sample(*time).into()
        }
        (
            PathContains,
            [
                Value::String(path),
                Value::Point2D(point),
                Value::Bool(rule),
            ],
        ) => xrack_runtime::canvas_path_contains(path, *point, *rule).into(),
        (
            kind @ (CanvasReadPixels | CanvasReadViewportPixels),
            [
                Value::Record(drawing),
                Value::RecordList(sources),
                Value::Int(x),
                Value::Int(y),
                Value::Int(width),
                Value::Int(height),
                extra @ ..,
            ],
        ) => {
            let drawing = read_canvas_source(drawing)
                .ok_or_else(|| evaluation("invalid Canvas pixel source"))?;
            let sources = sources
                .model()
                .snapshot()
                .iter()
                .map(read_canvas_source)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid Canvas pixel source model"))?;
            let region = [*x, *y, *width, *height];
            match (kind, extra) {
                (CanvasReadPixels, [Value::Bool(content)]) => xrack_runtime::canvas_read_pixels(
                    drawing,
                    sources,
                    region,
                    *content,
                    read_canvas_command,
                ),
                (CanvasReadViewportPixels, []) => xrack_runtime::canvas_read_viewport_pixels(
                    drawing,
                    sources,
                    region,
                    read_canvas_command,
                ),
                _ => return Err(evaluation("invalid Canvas pixel coordinates")),
            }
            .into()
        }
        (
            kind @ (CanvasDataUrl | CanvasSave),
            [
                Value::Record(drawing),
                Value::RecordList(sources),
                Value::String(destination),
                extra @ ..,
            ],
        ) => {
            let drawing = read_canvas_source(drawing)
                .ok_or_else(|| evaluation("invalid Canvas export source"))?;
            let sources = sources
                .model()
                .snapshot()
                .iter()
                .map(read_canvas_source)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid Canvas export source model"))?;
            let target = match (kind, extra) {
                (CanvasDataUrl, []) => xrack_runtime::CanvasExportTarget::DataUrl(destination),
                (CanvasSave, [Value::Int(width), Value::Int(height)]) => {
                    xrack_runtime::CanvasExportTarget::File {
                        path: destination,
                        size: [*width, *height],
                    }
                }
                _ => return Err(evaluation("invalid Canvas export arguments")),
            };
            let result =
                xrack_runtime::canvas_export(drawing, sources, target, read_canvas_command);
            if kind == CanvasSave {
                result.is_some().into()
            } else {
                result.unwrap_or_else(|| "data:,".into()).into()
            }
        }
        (CanvasGradientEmpty, []) => Brush::canvas_gradient().into(),
        (
            CanvasGradientStop,
            [
                Value::Brush(gradient),
                Value::Float(offset),
                Value::Color(color),
            ],
        ) => gradient.clone().with_canvas_stop(*offset, *color).into(),
        (
            Matrix2D,
            [
                Value::Float(a),
                Value::Float(b),
                Value::Float(c),
                Value::Float(d),
                Value::Length(x),
                Value::Length(y),
            ],
        ) => xrack_runtime::Transform2D::from_coefficients([*a, *b, *c, *d, x.0, y.0]).into(),
        (TextureTransparent, [Value::Int(width), Value::Int(height)]) => {
            xrack_runtime::TextureData2D::transparent(*width, *height).into()
        }
        (
            CanvasPutImageRegion,
            [
                Value::TextureData2D(pixels),
                Value::Float(x),
                Value::Float(y),
                Value::Float(width),
                Value::Float(height),
            ],
        ) => xrack_runtime::canvas_put_image_region(pixels, [*x, *y, *width, *height]).into(),
        (CanvasImageUrl, [Value::String(directory), Value::String(source)]) => {
            xrack_runtime::canvas_image_url(directory, source).into()
        }
        (CanvasFrameHandle, []) => xrack_runtime::canvas_next_frame_handle().into(),
        (CanvasFrameTimestamp, []) => xrack_runtime::canvas_frame_timestamp_millis().into(),
        (CanvasFrameCutoff, []) => xrack_runtime::canvas_frame_delivery_cutoff().into(),
        (CanvasSourceItemSize, [Value::Record(source)]) => read_canvas_source(source)
            .map(xrack_runtime::canvas_snapshot_source_item_size)
            .unwrap_or_default()
            .into(),
        (CanvasPinSource, [Value::Record(source)]) => read_canvas_source(source)
            .is_some_and(xrack_runtime::canvas_pin_source_viewport)
            .into(),
        (CanvasImageData, [Value::Image(image)]) => {
            xrack_runtime::canvas_image_data(image.clone().into()).into()
        }
        (CanvasImageData, [Value::ImageAsset(image)]) => {
            xrack_runtime::canvas_image_data(image.clone()).into()
        }
        (CanvasTextWidth, [Value::String(text), Value::Font(font)]) => {
            xrack_runtime::canvas_text_width(text, font).into()
        }
        (
            CanvasTextWidth,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
            ],
        ) => xrack_runtime::canvas_text_width_with_small_caps(text, font, *small_caps).into(),
        (
            CanvasTextWidth,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
                Value::Bool(oblique),
            ],
        ) => xrack_runtime::canvas_text_width_styled(text, font, *small_caps, *oblique).into(),
        (CanvasTextOutline, [Value::String(text), Value::Font(font)]) => {
            xrack_runtime::canvas_text_outline(text, font).into()
        }
        (
            CanvasTextOutline,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
            ],
        ) => xrack_runtime::canvas_text_outline_with_small_caps(text, font, *small_caps).into(),
        (
            CanvasTextOutline,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
                Value::Bool(oblique),
            ],
        ) => xrack_runtime::canvas_text_outline_styled(text, font, *small_caps, *oblique).into(),
        (PathTransform, [Value::String(path), Value::Transform2D(transform)])
        | (
            PathTransform,
            [
                Value::String(path),
                Value::Transform2D(transform),
                Value::Bool(false),
            ],
        ) => xrack_runtime::canvas_transform_path(path, *transform).into(),
        (
            PathTransform,
            [
                Value::String(path),
                Value::Transform2D(transform),
                Value::Bool(true),
            ],
        ) => xrack_runtime::canvas_transform_path_continuation(path, *transform).into(),
        (
            PathArc,
            [
                Value::Point2D(center),
                Value::Length(radius),
                Value::Float(start),
                Value::Float(end),
                Value::Bool(clockwise),
                Value::Bool(join),
            ],
        ) => xrack_runtime::canvas_arc(*center, *radius, *start, *end, *clockwise, *join).into(),
        (
            PathTangentArc,
            [
                Value::Point2D(current),
                Value::Point2D(corner),
                Value::Point2D(next),
                Value::Length(radius),
            ],
        ) => xrack_runtime::canvas_tangent_arc(*current, *corner, *next, *radius).into(),
        (PathLastPoint, [Value::String(path)]) => {
            xrack_runtime::canvas_path_last_point(path).into()
        }
        (TextureRgbaBytes, [Value::TextureData2D(data)]) => Value::IntModel(data.rgba_bytes()),
        (
            TileCell,
            [
                cells,
                Value::Int(columns),
                Value::Int(column),
                Value::Int(row),
            ],
        ) => xrack_runtime::tile_cell(tile_cells(cells)?, *columns, *column, *row).into(),
        (
            TileCellIndex,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(point),
            ],
        ) => {
            xrack_runtime::tile_cell_index(tile_cells(cells)?, *columns, [*width, *height], *point)
                .into()
        }
        (
            kind @ (TileVisibilityPath | TileVisibleCells),
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(source),
                Value::Length(radius),
                blocking,
            ],
        ) => {
            let tiles = tile_cells(cells)?;
            let blocking = tile_cells(blocking)?;
            if kind == TileVisibilityPath {
                xrack_runtime::tile_visibility_path(
                    tiles,
                    *columns,
                    [*width, *height],
                    *source,
                    *radius,
                    blocking,
                )
                .into()
            } else {
                Value::IntModel(xrack_runtime::tile_visible_cells(
                    tiles,
                    *columns,
                    [*width, *height],
                    *source,
                    *radius,
                    blocking,
                ))
            }
        }
        (
            TileFogTexture,
            [
                states,
                Value::Int(columns),
                Value::Color(hidden),
                Value::Color(remembered),
            ],
        ) => xrack_runtime::tile_fog_texture(tile_cells(states)?, *columns, *hidden, *remembered)
            .into(),
        (
            TileLineOfSight,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(source),
                Value::Point2D(target),
                blocking,
            ],
        ) => xrack_runtime::tile_line_of_sight(
            tile_cells(cells)?,
            *columns,
            [*width, *height],
            *source,
            *target,
            tile_cells(blocking)?,
        )
        .into(),
        (
            TileFindPath,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                blocking,
                optional @ ..,
            ],
        ) => {
            let (diagonal, costs) = tile_path_options(optional)?;
            Value::IntModel(xrack_runtime::find_tile_path_with_costs(
                tile_cells(cells)?,
                *columns,
                *start,
                *goal,
                tile_cells(blocking)?,
                diagonal,
                costs,
            ))
        }
        (
            TileFindLinkedPath,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                blocking,
                links,
                optional @ ..,
            ],
        ) if optional.len() <= 2 => {
            let costs = optional
                .first()
                .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)?;
            let enter_goal = optional
                .get(1)
                .is_some_and(|value| matches!(value, Value::Bool(true)));
            Value::IntModel(xrack_runtime::find_linked_tile_path(
                tile_cells(cells)?,
                *columns,
                [*start, *goal],
                tile_cells(blocking)?,
                tile_cells(links)?,
                costs,
                enter_goal,
            ))
        }
        (
            kind @ (TileCheckStageRoute | TileFindStageRoute),
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                links,
                doors,
                switches,
            ],
        ) => {
            let cells = tile_cells(cells)?;
            let endpoints = [*start, *goal];
            let links = tile_cells(links)?;
            let doors = tile_cells(doors)?;
            let switches = tile_cells(switches)?;
            if kind == TileCheckStageRoute {
                xrack_runtime::check_stage_route(cells, *columns, endpoints, links, doors, switches)
                    .into()
            } else {
                Value::IntModel(xrack_runtime::find_stage_route(
                    cells, *columns, endpoints, links, doors, switches,
                ))
            }
        }
        (TileFlowField, [cells, Value::Int(columns), goals, blocking, optional @ ..]) => {
            let (diagonal, costs) = tile_path_options(optional)?;
            Value::IntModel(xrack_runtime::tile_flow_field(
                tile_cells(cells)?,
                *columns,
                tile_cells(goals)?,
                tile_cells(blocking)?,
                diagonal,
                costs,
            ))
        }
        (
            TilePlanTraffic,
            [
                cells,
                Value::Int(columns),
                starts,
                goals,
                blocking,
                Value::Int(horizon),
                optional @ ..,
            ],
        ) if optional.len() <= 1 => {
            let budget = match optional {
                [] => xrack_runtime::DEFAULT_TRAFFIC_BUDGET,
                [Value::Int(budget)] => *budget,
                _ => return Err(evaluation("expected an optional traffic search budget")),
            };
            Value::IntModel(xrack_runtime::plan_tile_traffic(
                tile_cells(cells)?,
                *columns,
                tile_cells(starts)?,
                tile_cells(goals)?,
                tile_cells(blocking)?,
                [*horizon, budget],
            ))
        }
        (
            TileReachCosts,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(budget),
                blocking,
                optional @ ..,
            ],
        ) if optional.len() <= 2 => {
            let model = |index| {
                optional
                    .get(index)
                    .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)
            };
            Value::IntModel(xrack_runtime::tile_reach_costs(
                tile_cells(cells)?,
                *columns,
                *start,
                *budget,
                tile_cells(blocking)?,
                model(0)?,
                model(1)?,
            ))
        }
        (
            kind @ (FindNavigationPath3D | PlanNavigationTraffic3D | NearestReachableWaypoint3D),
            [
                Value::RecordList(points),
                Value::RecordList(links),
                target @ ..,
            ],
        ) => {
            let points =
                points
                    .model()
                    .snapshot()
                    .into_iter()
                    .map(|row| match row.field("position") {
                        Some(Value::Point3D(point)) => Some(*point),
                        _ => None,
                    });
            let links = links.model().snapshot().into_iter().filter_map(|row| {
                let (Some(Value::Int(from)), Some(Value::Int(to))) =
                    (row.field("from-node"), row.field("to-node"))
                else {
                    return None;
                };
                let penalty = match row.field("penalty") {
                    Some(Value::Float(value)) => *value,
                    _ => 0.0,
                };
                Some(xrack_runtime::scene3d::NavigationEdge3D {
                    from: *from,
                    to: *to,
                    enabled: row.field("enabled") != Some(&Value::Bool(false)),
                    two_way: row.field("two-way") != Some(&Value::Bool(false)),
                    penalty,
                })
            });
            match (kind, target) {
                (
                    PlanNavigationTraffic3D,
                    [
                        starts,
                        goals,
                        Value::Int(horizon),
                        Value::Float(spacing),
                        optional @ ..,
                    ],
                ) => {
                    let budget = match optional {
                        [] => xrack_runtime::DEFAULT_TRAFFIC_BUDGET,
                        [Value::Int(budget)] => *budget,
                        _ => return Err(evaluation("expected an optional traffic search budget")),
                    };
                    Value::IntModel(scene3d::plan_navigation_traffic(
                        points,
                        links,
                        &query_rows(starts)?,
                        &query_rows(goals)?,
                        *spacing,
                        [*horizon, budget],
                    ))
                }
                (FindNavigationPath3D, [Value::Int(start), Value::Int(goal)]) => Value::IntModel(
                    xrack_runtime::scene3d::find_navigation_path(points, links, *start, *goal),
                ),
                (
                    NearestReachableWaypoint3D,
                    [
                        Value::Int(start),
                        Value::Point3D(position),
                        Value::Float(distance),
                    ],
                ) => Value::Int(xrack_runtime::scene3d::nearest_reachable_navigation_point(
                    points, links, *start, *position, *distance,
                )),
                _ => return Err(evaluation("invalid navigation query arguments")),
            }
        }
        (
            kind @ (TileMoveBox | TileContactCell),
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(center),
                Value::Vector2D(half),
                Value::Vector2D(motion),
                blocking,
                options @ ..,
            ],
        ) if options.len() <= 4 => {
            let cells = tile_cells(cells)?;
            let list = |index| {
                options
                    .get(index)
                    .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)
            };
            let ignored_platform_row = match options.get(1) {
                Some(Value::Int(row)) => *row,
                None => -1,
                _ => return Err(evaluation("expected an ignored platform row index")),
            };
            let terrain = xrack_runtime::TileTerrain {
                surfaces: xrack_runtime::TileSurfaces {
                    blocking: tile_cells(blocking)?,
                    one_way: list(0)?,
                    ignored_platform_row,
                },
                rise_right: list(2)?,
                rise_left: list(3)?,
            };
            let tile_size = [*width, *height];
            if kind == TileContactCell {
                xrack_runtime::tile_terrain_contact_cell(
                    cells, *columns, tile_size, *center, *half, *motion, terrain,
                )
                .into()
            } else {
                xrack_runtime::move_tile_terrain_box(
                    cells, *columns, tile_size, *center, *half, *motion, terrain,
                )
                .into()
            }
        }
        (
            TileBoxClear,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(center),
                Value::Vector2D(half),
                blocking,
                slopes @ ..,
            ],
        ) if slopes.len() <= 2 => {
            let empty = xrack_runtime::TileCells::Slice(&[]);
            let list = |index| slopes.get(index).map_or(Ok(empty), tile_cells);
            xrack_runtime::tile_box_clear(
                tile_cells(cells)?,
                *columns,
                [*width, *height],
                *center,
                *half,
                xrack_runtime::TileTerrain {
                    surfaces: xrack_runtime::TileSurfaces {
                        blocking: tile_cells(blocking)?,
                        one_way: empty,
                        ignored_platform_row: -1,
                    },
                    rise_right: list(0)?,
                    rise_left: list(1)?,
                },
            )
            .into()
        }
        (TexturePixel, [Value::TextureData2D(data), Value::Int(x), Value::Int(y)]) => {
            data.pixel(*x, *y).into()
        }
        (
            TextureRgba8,
            [
                Value::Int(width),
                Value::Int(height),
                Value::IntModel(pixels),
            ],
        ) => xrack_runtime::TextureData2D::from_model(*width, *height, pixels).into(),
        (
            TextureRgba8,
            [
                Value::Int(width),
                Value::Int(height),
                Value::IntList(pixels),
            ],
        ) => xrack_runtime::TextureData2D::from_ints(*width, *height, pixels).into(),
        (
            VolumeRgba8,
            [
                Value::Int(w),
                Value::Int(h),
                Value::Int(d),
                Value::IntModel(voxels),
            ],
        ) => xrack_runtime::TextureData3D::from_model(*w, *h, *d, voxels).into(),
        (
            VolumeRgba8,
            [
                Value::Int(w),
                Value::Int(h),
                Value::Int(d),
                Value::IntList(voxels),
            ],
        ) => xrack_runtime::TextureData3D::from_ints(*w, *h, *d, voxels).into(),
        (PrepareInstanceTable3D, [Value::RecordList(rows)]) => {
            program.scene_projections.record_instance_table(rows).into()
        }
        (
            SliceInstanceTable3D,
            [
                Value::InstanceTable3D(table),
                Value::Int(start),
                Value::Int(count),
            ],
        ) => table.slice(*start, *count).into(),
        (TableInstance3D, [Value::InstanceTable3D(table), Value::Int(index)]) => {
            table.instance(*index).into()
        }
        (RandomInstanceTable3D, [Value::Record(settings)]) => {
            xrack_runtime::InstanceTable3D::from_random(scene3d::SceneRandomInstances::from_record(
                settings,
            ))
            .into()
        }
        (Point, [Value::Length(x), Value::Length(y)]) => Point2D::new(*x, *y).into(),
        (Vector, [Value::Length(x), Value::Length(y)]) => Vector2D::new(*x, *y).into(),
        (IdentityTransform3D, []) => Transform3D::IDENTITY.into(),
        (
            BasisTransform3D,
            [
                Value::Point3D(origin),
                Value::Vector3D(x),
                Value::Vector3D(y),
                Value::Vector3D(z),
            ],
        ) => Transform3D::from_basis(*origin, *x, *y, *z).into(),
        (
            TrsTransform3D,
            [
                Value::Point3D(position),
                Value::Quaternion3D(orientation),
                Value::Vector3D(scale),
            ],
        ) => Transform3D::from_trs(*position, *orientation, *scale).into(),
        (ComposeTransform3D, [Value::Transform3D(a), Value::Transform3D(b)]) => a.then(**b).into(),
        (InverseTransform3D, [Value::Transform3D(transform), Value::Transform3D(fallback)]) => {
            transform
                .inverse()
                .map(Value::from)
                .unwrap_or_else(|| Value::Transform3D(fallback.clone()))
        }
        (InvertibleTransform3D, [Value::Transform3D(transform)]) => {
            transform.is_invertible().into()
        }
        (DeterminantTransform3D, [Value::Transform3D(transform)]) => transform.determinant().into(),
        (MapPointTransform3D, [Value::Transform3D(transform), Value::Point3D(point)]) => {
            transform.map_point(*point).into()
        }
        (MapVectorTransform3D, [Value::Transform3D(transform), Value::Vector3D(vector)]) => {
            transform.map_vector(*vector).into()
        }
        (
            MapNormalTransform3D,
            [
                Value::Transform3D(transform),
                Value::Vector3D(normal),
                Value::Vector3D(fallback),
            ],
        ) => transform.map_normal(*normal).unwrap_or(*fallback).into(),
        (Identity, []) => Transform2D::IDENTITY.into(),
        (Translation, [Value::Length(x), Value::Length(y)]) => {
            Transform2D::translation(*x, *y).into()
        }
        (Rotation, [Value::Float(degrees)]) => Transform2D::rotation(*degrees).into(),
        (Scale, [Value::Float(x), Value::Float(y)]) => Transform2D::scale(*x, *y).into(),
        (Compose, [Value::Transform2D(a), Value::Transform2D(b)]) => a.then(*b).into(),
        (Around, [Value::Transform2D(transform), Value::Point2D(point)]) => {
            transform.around(*point).into()
        }
        (MapPoint, [Value::Transform2D(transform), Value::Point2D(point)]) => {
            transform.map_point(*point).into()
        }
        (Inverse2D, [Value::Transform2D(transform)]) => {
            transform.inverse().unwrap_or_default().into()
        }
        (IsInvertible2D, [Value::Transform2D(transform)]) => transform.inverse().is_some().into(),
        (IsNonsingular2D, [Value::Transform2D(transform)]) => transform.is_nonsingular().into(),
        (MapVector, [Value::Transform2D(transform), Value::Vector2D(vector)]) => {
            transform.map_vector(*vector).into()
        }
        (UnmapDirection2D, [Value::Transform2D(transform), Value::Vector2D(vector)]) => {
            transform.unmap_direction(*vector).into()
        }
        (Point3D, [Value::Float(x), Value::Float(y), Value::Float(z)]) => {
            xrack_runtime::Point3D::new(*x, *y, *z).into()
        }
        (Vector3D, [Value::Float(x), Value::Float(y), Value::Float(z)]) => {
            xrack_runtime::Vector3D::new(*x, *y, *z).into()
        }
        (
            Hit3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_model(
            query_model(model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            RayHit3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_model(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitAll3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_all_objects(
            query_model(model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitAllCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_all_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitInstance3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::hit_instance(
            query_model(model, true)?.as_ref(),
            [*yaw, *pitch, *distance],
            *viewport,
            *pointer,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        (
            HitInstanceCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::hit_instance_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        (
            RayHitInstance3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_instance(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        (
            HitRow3D | HitSubset3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(model, true)?;
            let orbit = [*yaw, *pitch, *distance];
            let layers = optional_layers(layers)?;
            if kind == HitRow3D {
                scene3d::hit_row(&scene, orbit, *viewport, *pointer, query_row(rows)?, layers)
                    .into()
            } else {
                scene3d::hit_subset(
                    &scene,
                    orbit,
                    *viewport,
                    *pointer,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        (
            HitRowCamera3D | HitSubsetCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(model, true)?;
            let layers = optional_layers(layers)?;
            if kind == HitRowCamera3D {
                scene3d::hit_row_camera(
                    &scene,
                    camera,
                    *viewport,
                    *pointer,
                    query_row(rows)?,
                    layers,
                )
                .into()
            } else {
                scene3d::hit_subset_camera(
                    &scene,
                    camera,
                    *viewport,
                    *pointer,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        (
            RayHitRow3D | RayHitSubset3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(model, true)?;
            let layers = optional_layers(layers)?;
            if kind == RayHitRow3D {
                scene3d::ray_hit_row(
                    &scene,
                    *origin,
                    *direction,
                    *distance,
                    query_row(rows)?,
                    layers,
                )
                .into()
            } else {
                scene3d::ray_hit_subset(
                    &scene,
                    *origin,
                    *direction,
                    *distance,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        (
            PickInRect3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(start),
                Value::Point2D(end),
                layers @ ..,
            ],
        ) => scene3d::pick_in_rect(
            query_model(model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            [*start, *end],
            optional_layers(layers)?,
        )
        .into(),
        (
            PickInRectCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(start),
                Value::Point2D(end),
                layers @ ..,
            ],
        ) => scene3d::pick_in_rect_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            [*start, *end],
            optional_layers(layers)?,
        )
        .into(),
        (
            ClosestPoint3D,
            [
                model,
                Value::Point3D(origin),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::closest_point(
            query_model(model, true)?.as_ref(),
            *origin,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            ClosestPointOn3D,
            [
                model,
                Value::String(object_id),
                Value::Point3D(origin),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::closest_point_on(
            query_model(model, true)?.as_ref(),
            object_id,
            *origin,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereCast3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_cast(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_overlap(
            query_model(model, true)?.as_ref(),
            *center,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereSlide3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_slide(
            query_model(model, true)?.as_ref(),
            *origin,
            *displacement,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereWalk3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(step),
                Value::Float(snap),
                Value::Float(slope),
                layers @ ..,
            ],
        ) => scene3d::sphere_walk(
            query_model(model, true)?.as_ref(),
            *origin,
            *displacement,
            scene3d::WalkOptions {
                radius: *radius,
                step_height: *step,
                snap_distance: *snap,
                max_slope: *slope,
            },
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleCast3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_cast(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleSupports3D,
            [
                model,
                Value::Point3D(origin),
                Value::Float(depth),
                Value::Float(radius),
                Value::Float(height),
                Value::Float(slope),
                Value::Int(limit),
                layers @ ..,
            ],
        ) => scene3d::capsule_supports(
            query_model(model, true)?.as_ref(),
            *origin,
            scene3d::CapsuleSupportOptions {
                depth: *depth,
                radius: *radius,
                segment_height: *height,
                max_slope: *slope,
                limit: *limit,
            },
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_overlap(
            query_model(model, true)?.as_ref(),
            *center,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleTriggerOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_trigger_overlap(
            query_model(model, true)?.as_ref(),
            *center,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleTriggerCrossings3D,
            [
                model,
                Value::Point3D(from),
                Value::Point3D(to),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_trigger_crossings(
            query_model(model, true)?.as_ref(),
            *from,
            *to,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleSlide3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_slide(
            query_model(model, true)?.as_ref(),
            *origin,
            *displacement,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            kind @ (CapsuleWalk3D | CapsuleWalkResult3D | CapsuleWalkWithContacts3D),
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(height),
                Value::Float(step),
                Value::Float(snap),
                Value::Float(slope),
                layers @ ..,
            ],
        ) => {
            let objects = query_model(model, true)?;
            let layers = optional_layers(layers)?;
            let options = scene3d::WalkOptions {
                radius: *radius,
                step_height: *step,
                snap_distance: *snap,
                max_slope: *slope,
            };
            if kind == CapsuleWalk3D {
                scene3d::capsule_walk(&objects, *origin, *displacement, *height, options, layers)
                    .into()
            } else {
                let walk = if kind == CapsuleWalkWithContacts3D {
                    scene3d::capsule_walk_with_contacts
                } else {
                    scene3d::capsule_walk_result
                };
                walk(&objects, *origin, *displacement, *height, options, layers).into()
            }
        }
        (
            RayHitAll3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_all(
            query_model(model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            optional_layers(layers)?,
        )
        .into(),
        (
            Project3D,
            [
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point3D(point),
            ],
        ) => scene3d::project(*yaw, *pitch, *distance, *viewport, *point).into(),
        (
            Unproject3D,
            [
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(point),
                Value::Float(depth),
                Value::Point3D(fallback),
            ],
        ) => scene3d::unproject(
            *yaw, *pitch, *distance, *viewport, *point, *depth, *fallback,
        )
        .into(),
        (
            ProjectCamera3D,
            [
                model,
                Value::String(id),
                Value::Point2D(viewport),
                Value::Point3D(point),
            ],
        ) => scene3d::project_camera(query_model(model, false)?.as_ref(), id, *viewport, *point)
            .into(),
        (
            UnprojectCamera3D,
            [
                model,
                Value::String(id),
                Value::Point2D(viewport),
                Value::Point2D(point),
                Value::Float(depth),
                Value::Point3D(fallback),
            ],
        ) => scene3d::unproject_camera(
            query_model(model, false)?.as_ref(),
            id,
            *viewport,
            *point,
            *depth,
            *fallback,
        )
        .into(),
        (
            SceneInstance3D,
            [
                model,
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(model, true)?
            .instance([*row, *node, *instance])
            .into(),
        (
            SceneInstanceCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(model, true)?
            .instance_camera(camera, *viewport, [*row, *node, *instance])
            .into(),
        (
            SceneInstanceOrbit3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(model, true)?
            .instance_orbit(
                [*yaw, *pitch, *distance],
                *viewport,
                [*row, *node, *instance],
            )
            .into(),
        (PathLength3D, [Value::SceneObjects(model), Value::String(path)]) => {
            Value::Float(model.path_length(path))
        }
        (
            PathPosition3D,
            [
                Value::SceneObjects(model),
                Value::String(path),
                Value::Float(progress),
                Value::Point3D(fallback),
            ],
        ) => model
            .path_position(path, *progress)
            .unwrap_or(*fallback)
            .into(),
        (
            PathTangent3D,
            [
                Value::SceneObjects(model),
                Value::String(path),
                Value::Float(progress),
                Value::Vector3D(fallback),
            ],
        ) => model
            .path_tangent(path, *progress)
            .unwrap_or(*fallback)
            .into(),
        (
            MapPosition3D,
            [
                model,
                Value::String(from),
                Value::String(to),
                Value::Point3D(position),
                Value::Point3D(fallback),
            ],
        ) => query_model(model, false)?
            .map_position(from, to, *position)
            .unwrap_or(*fallback)
            .into(),
        (
            kind @ (MapDirection3D | MapVector3D),
            [
                model,
                Value::String(from),
                Value::String(to),
                Value::Vector3D(direction),
                Value::Vector3D(fallback),
            ],
        ) => {
            let model = query_model(model, false)?;
            let mapped = if kind == MapDirection3D {
                model.map_direction(from, to, *direction)
            } else {
                model.map_vector(from, to, *direction)
            };
            mapped.unwrap_or(*fallback).into()
        }
        (NodePosition3D, [model, Value::String(node), Value::Point3D(fallback)]) => {
            query_model(model, false)?
                .node_position(node)
                .unwrap_or(*fallback)
                .into()
        }
        (NodeOrientation3D, [model, Value::String(node), Value::Quaternion3D(fallback)]) => {
            query_model(model, false)?
                .node_orientation(node)
                .unwrap_or(*fallback)
                .into()
        }
        (NodeTransform3D, [model, Value::String(node), Value::Transform3D(fallback)]) => {
            query_model(model, false)?
                .node_transform(node)
                .map(Value::from)
                .unwrap_or_else(|| Value::Transform3D(fallback.clone()))
        }
        (NodeScale3D, [model, Value::String(node), Value::Vector3D(fallback)]) => {
            query_model(model, false)?
                .node_scale(node)
                .unwrap_or(*fallback)
                .into()
        }
        (
            PickCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::pick_camera(
            query_model(model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            Pick3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::pick_model(
            query_model(model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(evaluation("invalid geometry operands")),
    })
}
