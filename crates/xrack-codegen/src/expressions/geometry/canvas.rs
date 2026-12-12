//! Generate canvas operations from typed geometry operands.

use crate::{
    Generator, GeometryFunction, OperationRef, TokenStream, Type, quote, scene_field, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn geometry_canvas(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (PathContains, [path, point, rule]) => {
                quote!(::xrack_runtime::canvas_path_contains(&(#path), #point, #rule))
            }
            (CanvasGradientEmpty, []) => quote!(::xrack_runtime::Brush::canvas_gradient()),
            (CanvasGradientStop, [gradient, offset, color]) => {
                quote!((#gradient).with_canvas_stop(#offset, #color))
            }
            (Matrix2D, [a, b, c, d, x, y]) => {
                quote!(::xrack_runtime::Transform2D::from_coefficients(
                    [#a, #b, #c, #d, (#x).0, (#y).0]
                ))
            }
            (TextureTransparent, [width, height]) => {
                quote!(::xrack_runtime::TextureData2D::transparent(#width, #height))
            }
            (CanvasPutImageRegion, [pixels, x, y, width, height]) => {
                quote!(::xrack_runtime::canvas_put_image_region(&(#pixels), [#x, #y, #width, #height]))
            }
            (CanvasImageUrl, [directory, source]) => {
                quote!(::xrack_runtime::canvas_image_url(&(#directory), &(#source)))
            }
            (CanvasFrameHandle, []) => quote!(::xrack_runtime::canvas_next_frame_handle()),
            (CanvasFrameTimestamp, []) => {
                quote!(::xrack_runtime::canvas_frame_timestamp_millis())
            }
            (CanvasFrameCutoff, []) => {
                quote!(::xrack_runtime::canvas_frame_delivery_cutoff())
            }
            (kind @ (CanvasPinSource | CanvasSourceItemSize), [source]) => {
                let Type::Record(record) = value_type(self.operand(op, 0)?)? else {
                    return Err("invalid Canvas snapshot source".into());
                };
                let (convert, _) = self.canvas_snapshot_readers(record)?;
                let function = match kind {
                    CanvasPinSource => quote!(::xrack_runtime::canvas_pin_source_viewport),
                    _ => quote!(::xrack_runtime::canvas_snapshot_source_item_size),
                };
                quote!(#function((#convert)(#source)))
            }
            (CanvasImageData, [source]) => {
                quote!(::xrack_runtime::canvas_image_data((#source).into()))
            }
            (
                kind @ (CanvasReadPixels | CanvasReadViewportPixels),
                [drawing, sources, x, y, width, height, extra @ ..],
            ) => {
                let (setup, capture, coordinates) = match (kind, extra) {
                    (CanvasReadPixels, [content]) => (
                        quote!(let __xr_content = #content;),
                        quote!(::xrack_runtime::canvas_read_pixels),
                        quote!(__xr_content,),
                    ),
                    (CanvasReadViewportPixels, []) => (
                        TokenStream::new(),
                        quote!(::xrack_runtime::canvas_read_viewport_pixels),
                        TokenStream::new(),
                    ),
                    _ => return Err("invalid Canvas pixel coordinates".into()),
                };
                let (drawing_source, secondary_source, read) = self.canvas_pixel_readers(op)?;
                quote!({
                    let __xr_drawing = #drawing;
                    let __xr_sources = #sources;
                    let __xr_rect = [#x, #y, #width, #height];
                    #setup
                    #capture(
                        (#drawing_source)(__xr_drawing), __xr_sources.snapshot().into_iter().map(#secondary_source),
                        __xr_rect, #coordinates #read
                    )
                })
            }
            (kind @ (CanvasDataUrl | CanvasSave), [drawing, sources, destination, extra @ ..]) => {
                let (drawing_source, secondary_source, read) = self.canvas_pixel_readers(op)?;
                let (target, result) = match (kind, extra) {
                    (CanvasDataUrl, []) => (
                        quote!(::xrack_runtime::CanvasExportTarget::DataUrl(
                            &__xr_destination
                        )),
                        quote!(unwrap_or_else(|| ::std::string::String::from("data:,"))),
                    ),
                    (CanvasSave, [width, height]) => (
                        quote!(::xrack_runtime::CanvasExportTarget::File {
                            path: &__xr_destination, size: [#width, #height],
                        }),
                        quote!(is_some()),
                    ),
                    _ => return Err("invalid Canvas export arguments".into()),
                };
                quote!({
                    let __xr_drawing = #drawing;
                    let __xr_sources = #sources;
                    let __xr_destination = #destination;
                    let __xr_target = #target;
                    ::xrack_runtime::canvas_export(
                        (#drawing_source)(__xr_drawing), __xr_sources.snapshot().into_iter().map(#secondary_source),
                        __xr_target, #read
                    ).#result
                })
            }
            (CanvasTextWidth, [text, font]) => {
                quote!(::xrack_runtime::canvas_text_width(&(#text), &(#font)))
            }
            (CanvasTextWidth, [text, font, small_caps]) => {
                quote!(::xrack_runtime::canvas_text_width_with_small_caps(&(#text), &(#font), #small_caps))
            }
            (CanvasTextWidth, [text, font, small_caps, oblique]) => {
                quote!(::xrack_runtime::canvas_text_width_styled(&(#text), &(#font), #small_caps, #oblique))
            }
            (CanvasTextOutline, [text, font]) => {
                quote!(::xrack_runtime::canvas_text_outline(&(#text), &(#font)))
            }
            (CanvasTextOutline, [text, font, small_caps]) => {
                quote!(::xrack_runtime::canvas_text_outline_with_small_caps(&(#text), &(#font), #small_caps))
            }
            (CanvasTextOutline, [text, font, small_caps, oblique]) => {
                quote!(::xrack_runtime::canvas_text_outline_styled(&(#text), &(#font), #small_caps, #oblique))
            }
            (PathTransform, [path, transform]) => {
                quote!(::xrack_runtime::canvas_transform_path(&(#path), #transform))
            }
            (PathTransform, [path, transform, continuation]) => {
                quote!({
                    let path = #path;
                    let transform = #transform;
                    if #continuation {
                        ::xrack_runtime::canvas_transform_path_continuation(&path, transform)
                    } else {
                        ::xrack_runtime::canvas_transform_path(&path, transform)
                    }
                })
            }
            (PathArc, [center, radius, start, end, clockwise, join]) => {
                quote!(::xrack_runtime::canvas_arc(#center, #radius, #start, #end, #clockwise, #join))
            }
            (PathTangentArc, [current, corner, next, radius]) => {
                quote!(::xrack_runtime::canvas_tangent_arc(#current, #corner, #next, #radius))
            }
            (PathLastPoint, [path]) => {
                quote!(::xrack_runtime::canvas_path_last_point(&(#path)))
            }

            _ => return Err("invalid geometry operands".into()),
        })
    }
    pub(super) fn geometry_values(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (TextureRgba8, [width, height, pixels]) => {
                quote!(::xrack_runtime::TextureData2D::from_model(#width, #height, &(#pixels)))
            }
            (TexturePixel, [texture, x, y]) => {
                quote!((#texture).pixel(#x, #y))
            }
            (TextureRgbaBytes, [texture]) => quote!((#texture).rgba_bytes()),
            (VolumeRgba8, [width, height, depth, voxels]) => {
                quote!(::xrack_runtime::TextureData3D::from_model(#width, #height, #depth, &(#voxels)))
            }
            (PrepareInstanceTable3D, [model]) => {
                let ty = value_type(self.operand(op, 0)?)?;
                let fields = self.scene_record_fields(&ty);
                let field = |name, default| scene_field(fields, name, "row", default);
                let pose = Self::instance_pose(fields);
                let color = field("color", quote!(defaults.color));
                let data =
                    ["data-x", "data-y", "data-z", "data-w"].map(|name| field(name, quote!(0.0)));
                quote! {
                    __XR_SCENE_PROJECTIONS.with(|cache| cache.instance_table(&(#model), |row| {
                        let defaults = ::xrack_runtime::scene3d::InstanceTableRow::default();
                        ::xrack_runtime::scene3d::InstanceTableRow {
                            #pose
                            color: #color,
                            data: [#(#data),*],
                        }
                    }))
                }
            }
            (Point, [x, y]) => quote!(::xrack_runtime::Point2D::new(#x, #y)),
            (Point3D, [x, y, z]) => quote!(::xrack_runtime::Point3D::new(#x, #y, #z)),
            (Vector3D, [x, y, z]) => quote!(::xrack_runtime::Vector3D::new(#x, #y, #z)),

            _ => return Err("invalid geometry operands".into()),
        })
    }
}
