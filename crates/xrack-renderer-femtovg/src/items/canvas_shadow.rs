use xrack_layout::Rect;

pub(super) fn box_shadow(
    bounds: Rect,
    [x, y]: [f32; 2],
    blur: f32,
    mut sample_alpha: impl FnMut(f32, f32) -> u8,
) -> Option<(Rect, Vec<u8>)> {
    if !(blur.is_finite() && 0.0 < blur && blur <= 512.0)
        || bounds.width <= 0.0
        || bounds.height <= 0.0
        || ![bounds.x, bounds.y, bounds.width, bounds.height, x, y]
            .into_iter()
            .all(f32::is_finite)
    {
        return None;
    }
    let shape = Rect::new(bounds.x + x, bounds.y + y, bounds.width, bounds.height);
    let margin = blur * 2.0;
    let left = (shape.x - margin).floor();
    let top = (shape.y - margin).floor();
    let width = ((shape.x + shape.width + margin).ceil() - left) as usize;
    let height = ((shape.y + shape.height + margin).ceil() - top) as usize;
    // Use the hardware shadow for masks that are too large to prepare on the UI thread.
    let pixels = width
        .checked_mul(height)
        .filter(|count| *count <= 1_048_576)?;
    if width == 0 || height == 0 {
        return None;
    }
    let extent = |begin: f32, length: f32, index: f32| {
        ((begin + length).min(index + 1.0) - begin.max(index)).clamp(0.0, 1.0)
    };
    let mut mask = Vec::with_capacity(pixels);
    for y in 0..height {
        let coverage_y = extent(shape.y, shape.height, top + y as f32);
        for x in 0..width {
            let coverage_x = extent(shape.x, shape.width, left + x as f32);
            let alpha = sample_alpha(
                left + x as f32 + 0.5 - shape.x,
                top + y as f32 + 0.5 - shape.y,
            );
            mask.push((coverage_x * coverage_y * f32::from(alpha)).round() as u8);
        }
    }

    let radius = (blur * 0.5).round().max(1.0) as usize;
    let area = ((2 * radius + 1) * (2 * radius + 1)) as u32;
    let mut rows = vec![0_u32; pixels];
    for _ in 0..3 {
        for (row, output) in mask.chunks_exact(width).zip(rows.chunks_exact_mut(width)) {
            let mut sum: u32 = row.iter().take(radius + 1).map(|a| u32::from(*a)).sum();
            for (x, value) in output.iter_mut().enumerate() {
                *value = sum;
                if let Some(leaving) = x.checked_sub(radius) {
                    sum -= u32::from(row[leaving]);
                }
                if let Some(entering) = row.get(x + radius + 1) {
                    sum += u32::from(*entering);
                }
            }
        }
        for x in 0..width {
            let mut sum: u32 = rows[x..].iter().step_by(width).take(radius + 1).sum();
            for y in 0..height {
                mask[y * width + x] = ((sum + area / 2) / area) as u8;
                if let Some(leaving) = y.checked_sub(radius) {
                    sum -= rows[leaving * width + x];
                }
                let entering = y + radius + 1;
                if entering < height {
                    sum += rows[entering * width + x];
                }
            }
        }
    }
    let rgba = mask.into_iter().flat_map(|a| [255, 255, 255, a]).collect();
    Some((Rect::new(left, top, width as f32, height as f32), rgba))
}

// An unscaled bitmap occupies one logical pixel per texel. Trim transparent
// borders before blurring so a sparse, very wide image still fits one mask.
pub(super) fn image_box_shadow(
    placement: Rect,
    pixels: &xrack_runtime::scene3d::MeshImage,
    [x, y]: [f32; 2],
    blur: f32,
) -> Option<(Rect, Vec<u8>)> {
    let [width, height] = pixels.size();
    if placement.width != width as f32
        || placement.height != height as f32
        || [placement.x + x, placement.y + y]
            .into_iter()
            .any(|edge| edge.fract() != 0.0)
    {
        return None;
    }
    let width = width as usize;
    let mut min = [width, height as usize];
    let mut max = [0; 2];
    for (index, pixel) in pixels.rgba().chunks_exact(4).enumerate() {
        if pixel[3] != 0 {
            let [x, y] = [index % width, index / width];
            min[0] = min[0].min(x);
            min[1] = min[1].min(y);
            max[0] = max[0].max(x + 1);
            max[1] = max[1].max(y + 1);
        }
    }
    if min[0] >= max[0] || min[1] >= max[1] {
        return None;
    }
    let size = [max[0] - min[0], max[1] - min[1]];
    let bounds = Rect::new(
        placement.x + min[0] as f32,
        placement.y + min[1] as f32,
        size[0] as f32,
        size[1] as f32,
    );
    box_shadow(bounds, [x, y], blur, |x, y| {
        if x < 0.0 || y < 0.0 || x >= bounds.width || y >= bounds.height {
            return 0;
        }
        let index = (min[1] + y as usize) * width + min[0] + x as usize;
        pixels.rgba()[4 * index + 3]
    })
}
