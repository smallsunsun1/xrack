use std::collections::BTreeMap;

use crate::{
    Color, ColorSpace, ErrorKind, ImageFlags, ImageId, ImageInfo, ImageSource, Renderer,
    color::{from_space_components, resolve_hue_arc, to_space_components},
    image::ImageStore,
    paint::{GradientStop, MultiStopGradient},
};

/// `GradientStore` holds image ids for multi-stop gradients. The actual image/textures
/// are contained by the Canvas's `ImageStore`.
//
// If many gradients are used in a frame, we could combine them into a single texture
// and update the texture immediately prior to giving the renderer the command list.
#[derive(Debug)]
pub struct GradientStore {
    this_frame: BTreeMap<MultiStopGradient, ImageId>,
    prev_frame: BTreeMap<MultiStopGradient, ImageId>,
}

impl GradientStore {
    /// Create a new empty gradient store
    pub fn new() -> Self {
        Self {
            this_frame: BTreeMap::new(),
            prev_frame: BTreeMap::new(),
        }
    }

    /// Lookup or add a multi-stop gradient in this gradient store.
    pub fn lookup_or_add<R: Renderer>(
        &mut self,
        colors: &MultiStopGradient,
        images: &mut ImageStore<R::Image>,
        renderer: &mut R,
    ) -> Result<ImageId, ErrorKind> {
        if let Some(gradient_image_id) = self.prev_frame.remove(colors) {
            // See if we already have this texture from the previous frame. If we find
            // it then we migrate it to the current frame so we don't release it and
            // return the texture id to the caller.
            self.this_frame.insert(colors.clone(), gradient_image_id);
            Ok(gradient_image_id)
        } else if let Some(gradient_image_id) = self.this_frame.get(colors) {
            // See if we already used this gradient in this frame, and return the texture
            // id if we do.
            Ok(*gradient_image_id)
        } else {
            // We need to allocate a texture and synthesize the gradient image.
            let info = ImageInfo::new(ImageFlags::REPEAT_Y, 256, 1, crate::PixelFormat::Rgba8);
            let gradient_image_id = images.alloc(renderer, info)?;
            let image = linear_gradient_stops(colors);
            images.update(
                renderer,
                gradient_image_id,
                ImageSource::Rgba(image.as_ref()),
                0,
                0,
            )?;

            self.this_frame.insert(colors.clone(), gradient_image_id);
            Ok(gradient_image_id)
        }
    }

    /// Release the textures that were not used in the most recently rendered frame. This
    /// method should be called when all the commands have been submitted.
    pub fn release_old_gradients<R: Renderer>(
        &mut self,
        images: &mut ImageStore<R::Image>,
        renderer: &mut R,
    ) {
        let mut prev_textures = BTreeMap::new();
        std::mem::swap(&mut prev_textures, &mut self.prev_frame);
        for (_, gradient_image_id) in prev_textures {
            images.remove(renderer, gradient_image_id);
        }
        // Move the "this_frame" textures to "prev_frame". "prev_frame" is already empty.
        std::mem::swap(&mut self.this_frame, &mut self.prev_frame);
    }
}

#[allow(clippy::many_single_char_names)]
// Gradient filling, adapted from https://github.com/lieff/lvg/blob/master/render/common.c#L147
fn gradient_span(
    dest: &mut [rgb::RGBA8; 256],
    color0: Color,
    color1: Color,
    offset0: f32,
    offset1: f32,
    space: ColorSpace,
    premultiplied: bool,
) {
    let s0o = offset0.clamp(0.0, 1.0);
    let s1o = offset1.clamp(0.0, 1.0);

    // Empty, reversed and NaN spans all take this exit.
    if s1o.partial_cmp(&s0o) != Some(std::cmp::Ordering::Greater) {
        return;
    }

    // Texel `i` holds the color at `i / 255`, so the shaders' `d = 0` and
    // `d = 1` land on the centres of the end texels and the pads come out
    // exact. A span takes the texels in [offset0, offset1); the last one
    // also takes texel 255.
    let s = (s0o * 255.0).ceil() as usize;
    let e = if s1o >= 1.0 {
        256
    } else {
        (s1o * 255.0).ceil() as usize
    };

    let (c0, c1) = resolve_hue_arc(
        to_space_components(color0, space),
        to_space_components(color1, space),
        space,
    );

    // CSS Color 4 premultiplies every component but the hue, in the interpolation space.
    let hue = space.hue_layout().map(|(hue, _)| hue);
    let scale = |mut c: [f32; 3], factor: f32| {
        for (i, component) in c.iter_mut().enumerate() {
            if Some(i) != hue {
                *component *= factor;
            }
        }
        c
    };
    let (c0, c1) = if premultiplied {
        (scale(c0, color0.a), scale(c1, color1.a))
    } else {
        (c0, c1)
    };

    let len = s1o - s0o;
    #[allow(clippy::needless_range_loop)]
    for i in s..e {
        let t = ((i as f32 / 255.0 - s0o) / len).clamp(0.0, 1.0);
        let c = [0, 1, 2].map(|k| c0[k] + (c1[k] - c0[k]) * t);
        let a = color0.a + (color1.a - color0.a) * t;

        // The output must be premultiplied. Straight interpolation doesn't premultiply until
        // this point, so that a gradient from a fully transparent red stop to opaque blue
        // shows some red, as Canvas 2D and SVG require. Premultiplied interpolation (CSS)
        // has already multiplied the red to zero, so the same gradient only fades in blue.
        let straight = if premultiplied && a > 0.0 {
            scale(c, 1.0 / a)
        } else {
            c
        };
        let [cr, cg, cb] = from_space_components(straight, space);
        let to_u8 = |x: f32| (x * 255.0).round() as u8;
        dest[i] = rgb::RGBA8::new(to_u8(cr * a), to_u8(cg * a), to_u8(cb * a), to_u8(a));
    }
}
fn linear_gradient_stops(gradient: &MultiStopGradient) -> imgref::Img<Vec<rgb::RGBA8>> {
    let space = gradient.space();
    let premultiplied = gradient.premultiplied();
    let mut dest = [rgb::RGBA8::new(0, 0, 0, 0); 256];

    // Fill the gradient up to the first stop.
    let first_stop = gradient.get(0);
    if first_stop.0 > 0.0 {
        let s0 = first_stop.0;
        let color0 = first_stop.1;
        gradient_span(&mut dest, color0, color0, 0.0, s0, space, premultiplied);
    }

    // Iterate over the stops in overlapping pairs and fill out the rest of the
    // gradient. If the stop position is > 1.0 then we have exhausted the stops
    // and should break. As a special case, if the second stop is > 1.0 then we
    // fill the current color to the end of the gradient.
    for [GradientStop(s0, color0), GradientStop(s1, color1)] in gradient.pairs() {
        // Catch the case where the last stop doesn't go all the way to 1.0 and
        // pad it.
        if s0 < 1.0 && s1 > 1.0 {
            gradient_span(&mut dest, color0, color0, s0, 1.0, space, premultiplied);
        } else {
            gradient_span(&mut dest, color0, color1, s0, s1, space, premultiplied);
        }

        // If the first stop is >1.0 then we're done.
        if s0 > 1.0 {
            break;
        }
    }

    // Pad from the last stop to the end of the ramp, mirroring the head pad
    // above: SVG `spreadMethod="pad"` and Canvas gradients clamp to the last
    // stop's color. Without this the texels past a last stop below 1.0 were
    // never written - transparent on a fresh texture, stale on a recycled one.
    let last_stop = gradient.get(gradient.len() - 1);
    if last_stop.0 < 1.0 {
        gradient_span(
            &mut dest,
            last_stop.1,
            last_stop.1,
            last_stop.0,
            1.0,
            space,
            premultiplied,
        );
    }
    imgref::Img::new(dest.to_vec(), 256, 1)
}
