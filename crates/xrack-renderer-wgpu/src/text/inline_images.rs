//! Inline pictures share the image renderer, frame ownership and texture
//! cache of ordinary Image items, including vector rasterization at scale.
use super::TextSystem;
use xrack_layout::{ImagePresentation, Point, Rect};
use xrack_painter::{Canvas, Color, Paint, Path, renderer::WGPURenderer};
use xrack_runtime::{ImageAsset, ImageFit, InlineImage};

pub(crate) struct InlinePainter<'a> {
    pub text: &'a TextSystem,
    pub images: &'a mut crate::image::Images,
    pub scale: f32,
}

impl InlinePainter<'_> {
    pub(crate) fn draw_image(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        image: &InlineImage,
        baseline: Point,
        selected: Option<Color>,
    ) -> Result<(), String> {
        let bounds = Rect::new(
            baseline.x,
            baseline.y - image.height(),
            image.width(),
            image.height(),
        );
        let asset = ImageAsset::from(image.source().clone());
        self.images.draw(
            canvas,
            &asset,
            bounds,
            self.scale,
            ImagePresentation::whole(asset.size(), ImageFit::Fill),
            crate::image::Colorize::Original,
        )?;
        if let Some(mut tint) = selected {
            tint.a *= 0.42;
            let mut rect = Path::new();
            rect.rect(bounds.x, bounds.y, bounds.width, bounds.height);
            canvas.fill_path(&rect, &Paint::color(tint));
        }
        Ok(())
    }
}
