//! CSS color filters (`brightness()`, `contrast()`, `grayscale()`, `hue-rotate()`,
//! `invert()`, `saturate()`, `sepia()`) drawn by changing the colors painted rather than by
//! a filter layer, which Vello's renderers do not draw.
//!
//! Each of these is an affine map of a color that leaves its alpha alone. Source-over
//! compositing and antialiasing mix colors with weights that add up to one, and an affine
//! map commutes with such a mix, so filtering every color drawn inside an element gives
//! what filtering the element's composited pixels gives (up to clamping between draws).
//! Images are filtered pixel by pixel on the CPU, and the last few kept (by image and
//! matrix, the matrix rounded so that an animated filter reuses them).

use anyrender::{Glyph, NormalizedCoord, Paint, PaintRef, PaintScene, RenderContext, ResourceId};
use kurbo::{Affine, Shape, Stroke, Vec2};
use peniko::{
    BlendMode, Blob, Color, Fill, FontData, Gradient, ImageAlphaType, ImageBrush, ImageBrushRef,
    ImageData, ImageFormat, StyleRef,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use style::computed_values::filter::single_value::T as StyloFilter;

/// Rows red, green, blue, alpha; columns red, green, blue, alpha and an offset. Applied to
/// unpremultiplied sRGB components from 0 to 1.
pub(crate) type ColorMatrix = [[f32; 5]; 4];

const IDENTITY: ColorMatrix = [
    [1.0, 0.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 0.0, 1.0, 0.0],
];

fn rgb(m: [[f32; 3]; 3]) -> ColorMatrix {
    let mut out = IDENTITY;
    for i in 0..3 {
        out[i][..3].copy_from_slice(&m[i]);
    }
    out
}

fn linear(slope: f32, intercept: f32) -> ColorMatrix {
    let mut out = IDENTITY;
    for (i, row) in out.iter_mut().enumerate().take(3) {
        row[i] = slope;
        row[4] = intercept;
    }
    out
}

/// `outer` applied after `inner`.
fn then(inner: &ColorMatrix, outer: &ColorMatrix) -> ColorMatrix {
    let mut out = [[0.0; 5]; 4];
    for i in 0..4 {
        for j in 0..5 {
            let mut sum: f32 = (0..4).map(|k| outer[i][k] * inner[k][j]).sum();
            if j == 4 {
                sum += outer[i][4];
            }
            out[i][j] = sum;
        }
    }
    out
}

/// The matrix of one filter function, or `None` if it is not a color filter.
/// <https://drafts.fxtf.org/filter-effects-1/#supported-filter-functions>
pub(crate) fn matrix_of(filter: &StyloFilter) -> Option<ColorMatrix> {
    Some(match filter {
        StyloFilter::Brightness(amount) => linear(amount.0, 0.0),
        StyloFilter::Contrast(amount) => linear(amount.0, 0.5 - 0.5 * amount.0),
        StyloFilter::Invert(amount) => {
            let a = amount.0.min(1.0);
            linear(1.0 - 2.0 * a, a)
        }
        StyloFilter::Grayscale(amount) => {
            let b = 1.0 - amount.0.min(1.0);
            rgb([
                [
                    0.2126 + 0.7874 * b,
                    0.7152 - 0.7152 * b,
                    0.0722 - 0.0722 * b,
                ],
                [
                    0.2126 - 0.2126 * b,
                    0.7152 + 0.2848 * b,
                    0.0722 - 0.0722 * b,
                ],
                [
                    0.2126 - 0.2126 * b,
                    0.7152 - 0.7152 * b,
                    0.0722 + 0.9278 * b,
                ],
            ])
        }
        StyloFilter::Sepia(amount) => {
            let b = 1.0 - amount.0.min(1.0);
            rgb([
                [0.393 + 0.607 * b, 0.769 - 0.769 * b, 0.189 - 0.189 * b],
                [0.349 - 0.349 * b, 0.686 + 0.314 * b, 0.168 - 0.168 * b],
                [0.272 - 0.272 * b, 0.534 - 0.534 * b, 0.131 + 0.869 * b],
            ])
        }
        StyloFilter::Saturate(amount) => {
            let s = amount.0;
            rgb([
                [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
                [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
                [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
            ])
        }
        StyloFilter::HueRotate(angle) => {
            let (sin, cos) = angle.radians().sin_cos();
            rgb([
                [
                    0.213 + cos * 0.787 - sin * 0.213,
                    0.715 - cos * 0.715 - sin * 0.715,
                    0.072 - cos * 0.072 + sin * 0.928,
                ],
                [
                    0.213 - cos * 0.213 + sin * 0.143,
                    0.715 + cos * 0.285 + sin * 0.140,
                    0.072 - cos * 0.072 - sin * 0.283,
                ],
                [
                    0.213 - cos * 0.213 - sin * 0.787,
                    0.715 - cos * 0.715 + sin * 0.715,
                    0.072 + cos * 0.928 + sin * 0.072,
                ],
            ])
        }
        _ => return None,
    })
}

/// The color filters of a filter list composed in order, or `None` if it has none.
pub(crate) fn matrix_of_list(filters: &[StyloFilter]) -> Option<ColorMatrix> {
    filters
        .iter()
        .filter_map(matrix_of)
        .reduce(|inner, outer| then(&inner, &outer))
}

fn apply(m: &ColorMatrix, color: Color) -> Color {
    let c = color.components;
    let mut out = [0.0f32; 4];
    for (i, value) in out.iter_mut().enumerate() {
        let v = m[i][0] * c[0] + m[i][1] * c[1] + m[i][2] * c[2] + m[i][3] * c[3] + m[i][4];
        *value = v.clamp(0.0, 1.0);
    }
    Color::new(out)
}

/// The color filters in effect while painting, innermost last. Shared by every painter of
/// a frame (sub-documents included) and by the [`ColorFilterScene`] they paint into.
#[derive(Clone, Default)]
pub(crate) struct ColorFilters(Rc<RefCell<Vec<ColorMatrix>>>);

impl ColorFilters {
    /// Filter what is painted until the matching [`pop`](Self::pop) with `matrix`, after
    /// any filters already in effect.
    pub(crate) fn push(&self, matrix: ColorMatrix) {
        let mut stack = self.0.borrow_mut();
        let combined = match stack.last() {
            Some(outer) => then(&matrix, outer),
            None => matrix,
        };
        stack.push(combined);
    }

    pub(crate) fn pop(&self) {
        self.0.borrow_mut().pop();
    }

    fn current(&self) -> Option<ColorMatrix> {
        self.0.borrow().last().copied()
    }
}

/// A scene that draws every color through the [`ColorFilters`] in effect.
pub(crate) struct ColorFilterScene<'s, S> {
    inner: &'s mut S,
    filters: ColorFilters,
}

impl<'s, S: PaintScene> ColorFilterScene<'s, S> {
    pub(crate) fn new(inner: &'s mut S, filters: ColorFilters) -> Self {
        Self { inner, filters }
    }
}

/// `brush` through `matrix`; a gradient is rebuilt into `gradient`.
/// Filtered copies of images, most recently used last.
type FilteredImages = Vec<((u64, [i32; 20]), ImageData)>;

thread_local! {
    static FILTERED_IMAGES: RefCell<FilteredImages> = const { RefCell::new(Vec::new()) };
}

/// How many filtered images are kept.
const FILTERED_IMAGE_CACHE: usize = 24;

/// `image` drawn through `matrix`.
fn filtered_image(matrix: &ColorMatrix, image: &ImageData) -> ImageData {
    // Rounded to 1/256, so frames of an animated filter come out the same image.
    let mut rounded = [0i32; 20];
    for (i, value) in matrix.iter().flatten().enumerate() {
        rounded[i] = (value * 256.0).round() as i32;
    }
    let key = (image.data.id(), rounded);
    if let Some(found) = FILTERED_IMAGES.with_borrow_mut(|cache| {
        let index = cache.iter().position(|(k, _)| *k == key)?;
        let entry = cache.remove(index);
        let image = entry.1.clone();
        cache.push(entry);
        Some(image)
    }) {
        return found;
    }

    let mut m = [[0f32; 5]; 4];
    for (i, value) in rounded.iter().enumerate() {
        m[i / 5][i % 5] = *value as f32 / 256.0;
    }
    let (r, b) = match image.format {
        ImageFormat::Rgba8 => (0, 2),
        ImageFormat::Bgra8 => (2, 0),
        // A format added later: drawn as it is.
        _ => return image.clone(),
    };
    let premultiplied = image.alpha_type == ImageAlphaType::AlphaPremultiplied;
    let mut pixels = image.data.data().to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = pixel[3] as f32 / 255.0;
        let unpremultiply = if premultiplied && alpha > 0.0 {
            1.0 / alpha
        } else {
            1.0
        };
        let c = [
            pixel[r] as f32 / 255.0 * unpremultiply,
            pixel[1] as f32 / 255.0 * unpremultiply,
            pixel[b] as f32 / 255.0 * unpremultiply,
            alpha,
        ];
        let filtered = apply(&m, Color::new(c)).components;
        let premultiply = if premultiplied { filtered[3] } else { 1.0 };
        pixel[r] = (filtered[0] * premultiply * 255.0).round() as u8;
        pixel[1] = (filtered[1] * premultiply * 255.0).round() as u8;
        pixel[b] = (filtered[2] * premultiply * 255.0).round() as u8;
        pixel[3] = (filtered[3] * 255.0).round() as u8;
    }
    let filtered = ImageData {
        data: Blob::from(pixels),
        ..image.clone()
    };
    FILTERED_IMAGES.with_borrow_mut(|cache| {
        if cache.len() >= FILTERED_IMAGE_CACHE {
            cache.remove(0);
        }
        cache.push((key, filtered.clone()));
    });
    filtered
}

fn filter_brush<'a>(
    matrix: &ColorMatrix,
    brush: PaintRef<'a>,
    gradient: &'a mut Option<Gradient>,
    image: &'a mut Option<ImageData>,
) -> PaintRef<'a> {
    match brush {
        Paint::Solid(color) => Paint::Solid(apply(matrix, color)),
        Paint::Gradient(original) => {
            let mut filtered = original.clone();
            for stop in filtered.stops.iter_mut() {
                let color = stop.color.to_alpha_color::<::color::Srgb>();
                stop.color = ::color::DynamicColor::from_alpha_color(apply(matrix, color));
            }
            Paint::Gradient(gradient.insert(filtered))
        }
        Paint::Image(brush) => Paint::Image(ImageBrush {
            image: image.insert(filtered_image(matrix, brush.image)),
            sampler: brush.sampler,
        }),
        other => other,
    }
}

impl<S: PaintScene> RenderContext for ColorFilterScene<'_, S> {
    fn try_register_custom_resource(
        &mut self,
        resource: Box<dyn Any>,
    ) -> Result<ResourceId, anyrender::RegisterResourceError> {
        self.inner.try_register_custom_resource(resource)
    }

    fn unregister_resource(&mut self, resource_id: ResourceId) {
        self.inner.unregister_resource(resource_id)
    }

    fn renderer_specific_context(&self) -> Option<Box<dyn Any>> {
        self.inner.renderer_specific_context()
    }

    fn render_to_resource(
        &mut self,
        scene: &anyrender::recording::Scene,
        width: u32,
        height: u32,
    ) -> Option<ResourceId> {
        self.inner.render_to_resource(scene, width, height)
    }
}

impl<S: PaintScene> PaintScene for ColorFilterScene<'_, S> {
    fn reset(&mut self) {
        self.inner.reset()
    }

    fn push_layer(
        &mut self,
        fill: Fill,
        blend: impl Into<BlendMode>,
        alpha: f32,
        transform: Affine,
        clip: &impl Shape,
        filter: Option<Arc<anyrender::Filter>>,
        backdrop_filter: Option<Arc<anyrender::Filter>>,
    ) {
        self.inner
            .push_layer(fill, blend, alpha, transform, clip, filter, backdrop_filter)
    }

    fn push_clip_layer(&mut self, fill: Fill, transform: Affine, clip: &impl Shape) {
        self.inner.push_clip_layer(fill, transform, clip)
    }

    fn push_mask_layer(
        &mut self,
        fill: Fill,
        mode: anyrender::MaskMode,
        transform: Affine,
        clip: &impl Shape,
    ) {
        self.inner.push_mask_layer(fill, mode, transform, clip)
    }

    fn begin_layer_content(&mut self) {
        self.inner.begin_layer_content()
    }

    fn end_layer_content(&mut self) {
        self.inner.end_layer_content()
    }

    fn pop_layer(&mut self) {
        self.inner.pop_layer()
    }

    fn stroke<'a>(
        &mut self,
        style: &Stroke,
        transform: Affine,
        brush: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
        anti_aliasing: anyrender::AntiAliasing,
    ) {
        let brush = brush.into();
        match self.filters.current() {
            None => self.inner.stroke(
                style,
                transform,
                brush,
                brush_transform,
                shape,
                anti_aliasing,
            ),
            Some(matrix) => {
                let (mut gradient, mut image) = (None, None);
                let brush = filter_brush(&matrix, brush, &mut gradient, &mut image);
                self.inner.stroke(
                    style,
                    transform,
                    brush,
                    brush_transform,
                    shape,
                    anti_aliasing,
                )
            }
        }
    }

    fn fill<'a>(
        &mut self,
        style: Fill,
        transform: Affine,
        brush: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
        anti_aliasing: anyrender::AntiAliasing,
    ) {
        let brush = brush.into();
        match self.filters.current() {
            None => self.inner.fill(
                style,
                transform,
                brush,
                brush_transform,
                shape,
                anti_aliasing,
            ),
            Some(matrix) => {
                let (mut gradient, mut image) = (None, None);
                let brush = filter_brush(&matrix, brush, &mut gradient, &mut image);
                self.inner.fill(
                    style,
                    transform,
                    brush,
                    brush_transform,
                    shape,
                    anti_aliasing,
                )
            }
        }
    }

    fn draw_glyphs<'a, 's: 'a>(
        &'s mut self,
        font: &'a FontData,
        font_size: f32,
        hint: bool,
        normalized_coords: &'a [NormalizedCoord],
        embolden: Vec2,
        style: impl Into<StyleRef<'a>>,
        brush: impl Into<PaintRef<'a>>,
        brush_alpha: f32,
        transform: Affine,
        glyph_transform: Option<Affine>,
        glyphs: impl Iterator<Item = Glyph> + Clone,
        anti_aliasing: anyrender::AntiAliasing,
    ) {
        let brush = brush.into();
        let brush = match (self.filters.current(), brush) {
            (Some(matrix), Paint::Solid(color)) => Paint::Solid(apply(&matrix, color)),
            (_, brush) => brush,
        };
        self.inner.draw_glyphs(
            font,
            font_size,
            hint,
            normalized_coords,
            embolden,
            style,
            brush,
            brush_alpha,
            transform,
            glyph_transform,
            glyphs,
            anti_aliasing,
        )
    }

    fn draw_box_shadow(
        &mut self,
        transform: Affine,
        box_shape: &anyrender::NonUniformRoundedRect,
        offset: Vec2,
        spread: f64,
        std_dev: f64,
        color: Color,
        kind: anyrender::BoxShadowKind,
    ) {
        let color = match self.filters.current() {
            Some(matrix) => apply(&matrix, color),
            None => color,
        };
        self.inner
            .draw_box_shadow(transform, box_shape, offset, spread, std_dev, color, kind)
    }

    fn draw_image(&mut self, image: ImageBrushRef, transform: Affine) {
        match self.filters.current() {
            None => self.inner.draw_image(image, transform),
            Some(matrix) => {
                let filtered = filtered_image(&matrix, image.image);
                let brush = ImageBrush {
                    image: &filtered,
                    sampler: image.sampler,
                };
                self.inner.draw_image(brush, transform)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brightness_and_invert() {
        let half = linear(0.5, 0.0);
        let c = apply(&half, Color::new([1.0, 0.5, 0.0, 0.8]));
        assert_eq!(c.components, [0.5, 0.25, 0.0, 0.8]);
        let invert = linear(-1.0, 1.0);
        let c = apply(&then(&half, &invert), Color::new([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(c.components, [0.5, 1.0, 1.0, 1.0]);
    }
}
