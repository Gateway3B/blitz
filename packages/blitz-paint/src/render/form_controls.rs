use super::{ElementCx, create_css_rect};
use crate::color::{Color, ToColorColor as _};
use anyrender::{AntiAliasing, PaintScene};
use blitz_dom::local_name;
use blitz_dom::{CopyStyleGetters, RangePart};
use kurbo::{Affine, BezPath, Cap, Circle, Join, Point, Rect, RoundedRect, Stroke, Vec2};
use peniko::Fill;
use std::cell::OnceCell;
use style::values::computed::ColorOrAuto;

/// The accent color where the page sets none: Chrome's.
const DEFAULT_ACCENT: Color = Color::from_rgba8(0x00, 0x75, 0xff, 0xff);

impl ElementCx<'_, '_> {
    pub(super) fn draw_input(&self, scene: &mut impl PaintScene) {
        if matches!(
            self.element.special_data,
            blitz_dom::node::SpecialElementData::Select(_)
        ) {
            self.draw_select_arrow(scene);
            return;
        }
        if self.element.name.local != local_name!("input") {
            return;
        }
        if self.element.input_type() == Some("range") {
            self.draw_range(scene);
            return;
        }
        let Some(checked) = self.element.checkbox_input_checked() else {
            return;
        };

        let type_attr = self.element.input_type();
        let disabled = self.node.attr(local_name!("disabled")).is_some();

        let accent_color = if disabled {
            Color::from_rgba8(209, 209, 209, 255)
        } else {
            self.style.clone_color().as_srgb_color()
        };

        let width = self.frame.border_box.width();
        let height = self.frame.border_box.height();
        let min_dimension = width.min(height);
        // The shapes below are drawn for a 20px box.
        let scale = min_dimension / 20.0;

        let frame = self.frame.border_box.to_rounded_rect(scale * 2.0);

        match type_attr {
            Some("checkbox") => {
                draw_checkbox(scene, checked, frame, self.transform, accent_color, scale);
            }
            Some("radio") => {
                let center = frame.center();
                draw_radio_button(scene, checked, center, self.transform, accent_color, scale);
            }
            _ => {}
        }
    }
}

impl ElementCx<'_, '_> {
    /// The control's `accent-color`, grayed when it is disabled.
    fn accent_color(&self) -> Color {
        if self.node.attr(local_name!("disabled")).is_some() {
            return Color::from_rgba8(209, 209, 209, 255);
        }
        match &self.style.get_inherited_ui().accent_color {
            ColorOrAuto::Auto => DEFAULT_ACCENT,
            ColorOrAuto::Color(color) => color
                .resolve_to_absolute(&self.style.get_inherited_text().color)
                .as_srgb_color(),
        }
    }

    /// A range input: its track, the fill up to the thumb, and the thumb. With its native
    /// appearance they are drawn in the accent color; with `appearance: none` each is drawn
    /// as a box in its pseudo-element's style (`::slider-track`, `::slider-fill`,
    /// `::slider-thumb`, or their WebKit and Gecko names).
    fn draw_range(&self, scene: &mut impl PaintScene) {
        let Some(range) = self.context.dom.range_layout(self.node.id) else {
            return;
        };
        if !range.native {
            for part in [&range.track, &range.fill, &range.thumb] {
                self.draw_range_part(scene, part);
            }
            return;
        }
        let accent = self.accent_color();
        let rect = |part: &RangePart| {
            Rect::new(
                part.x as f64,
                part.y as f64,
                (part.x + part.width) as f64,
                (part.y + part.height) as f64,
            )
            .scale_from_origin(self.scale)
        };
        let pill = |part: &RangePart| {
            let rect = rect(part);
            rect.to_rounded_rect(rect.height().min(rect.width()) / 2.0)
        };
        let (track, filled) = (pill(&range.track), pill(&range.fill));
        let track_color = accent.multiply_alpha(0.25);
        for (shape, color) in [(&track, track_color), (&filled, accent)] {
            scene.fill(
                Fill::NonZero,
                self.transform,
                color,
                None,
                shape,
                AntiAliasing::Enabled,
            );
        }
        let thumb = rect(&range.thumb);
        let radius = thumb.width().min(thumb.height()) / 2.0;
        let knob = Circle::new(thumb.center(), radius);
        scene.fill(
            Fill::NonZero,
            self.transform,
            accent,
            None,
            &knob,
            AntiAliasing::Enabled,
        );
    }

    /// One part of a range input, drawn as a box: shadow, background, border.
    fn draw_range_part(&self, scene: &mut impl PaintScene, part: &RangePart) {
        let border = part.style.get_border();
        let width = |width: &style::values::computed::BorderSideWidth,
                     style: style::values::computed::BorderStyle| {
            if style.none_or_hidden() {
                0.0
            } else {
                width.0.to_f32_px()
            }
        };
        let mut layout = taffy::Layout::new();
        layout.size = taffy::Size {
            width: part.width,
            height: part.height,
        };
        layout.border = taffy::Rect {
            top: width(&border.border_top_width, border.border_top_style),
            right: width(&border.border_right_width, border.border_right_style),
            bottom: width(&border.border_bottom_width, border.border_bottom_style),
            left: width(&border.border_left_width, border.border_left_style),
        };
        let part_cx = ElementCx {
            context: self.context,
            frame: create_css_rect(&part.style, &layout, self.scale),
            style: part.style.clone(),
            scale: self.scale,
            node: self.node,
            element: self.element,
            transform: self.transform
                * Affine::translate((part.x as f64 * self.scale, part.y as f64 * self.scale)),
            #[cfg(feature = "svg-usvg")]
            svg: None,
            text_input: None,
            list_item: None,
            devtools: self.devtools,
            custom_widget_scene: None,
            text_overflow_cuts: OnceCell::new(),
            background_alpha: 1.0,
        };
        part_cx.draw_outset_box_shadow(scene);
        part_cx.draw_background(scene);
        part_cx.draw_inset_box_shadow(scene);
        part_cx.draw_border(scene);
    }

    /// The arrow at the end of a `<select>` with a native appearance.
    fn draw_select_arrow(&self, scene: &mut impl PaintScene) {
        if self.style.slow_clone_appearance() == style::values::specified::Appearance::None {
            return;
        }
        let frame = self.frame.border_box;
        let font_size = self
            .style
            .get_font()
            .slow_clone_font_size()
            .used_size()
            .px() as f64;
        let width = font_size * self.scale * 0.6;
        let x = frame.x1 - 12.0 * self.scale;
        let y = frame.center().y;
        let mut path = BezPath::new();
        path.move_to((x - width / 2.0, y - width / 4.0));
        path.line_to((x, y + width / 4.0));
        path.line_to((x + width / 2.0, y - width / 4.0));
        scene.stroke(
            &Stroke::new(font_size * self.scale * 0.1),
            self.transform,
            self.style.clone_color().as_srgb_color(),
            None,
            &path,
            AntiAliasing::Enabled,
        );
    }
}

fn draw_checkbox(
    scene: &mut impl PaintScene,
    checked: bool,
    frame: RoundedRect,
    transform: Affine,
    accent_color: Color,
    scale: f64,
) {
    if checked {
        scene.fill(
            Fill::NonZero,
            transform,
            accent_color,
            None,
            &frame,
            AntiAliasing::Enabled,
        );
        //Tick code derived from masonry
        let mut path = BezPath::new();
        path.move_to((2.0, 9.0));
        path.line_to((6.0, 13.0));
        path.line_to((14.0, 2.0));

        path.apply_affine(Affine::translate(Vec2 { x: 2.0, y: 1.0 }).then_scale(scale));

        let style = Stroke {
            width: 2.0 * scale,
            join: Join::Round,
            miter_limit: 10.0,
            start_cap: Cap::Round,
            end_cap: Cap::Round,
            dash_pattern: Default::default(),
            dash_offset: 0.0,
        };

        scene.stroke(
            &style,
            transform,
            Color::WHITE,
            None,
            &path,
            AntiAliasing::Enabled,
        );
    } else {
        scene.fill(
            Fill::NonZero,
            transform,
            Color::WHITE,
            None,
            &frame,
            AntiAliasing::Enabled,
        );
        scene.stroke(
            &Stroke::default(),
            transform,
            accent_color,
            None,
            &frame,
            AntiAliasing::Enabled,
        );
    }
}

fn draw_radio_button(
    scene: &mut impl PaintScene,
    checked: bool,
    center: Point,
    transform: Affine,
    accent_color: Color,
    scale: f64,
) {
    let outer_ring = Circle::new(center, 8.0 * scale);
    let gap = Circle::new(center, 6.0 * scale);
    let inner_circle = Circle::new(center, 4.0 * scale);
    if checked {
        scene.fill(
            Fill::NonZero,
            transform,
            accent_color,
            None,
            &outer_ring,
            AntiAliasing::Enabled,
        );
        scene.fill(
            Fill::NonZero,
            transform,
            Color::WHITE,
            None,
            &gap,
            AntiAliasing::Enabled,
        );
        scene.fill(
            Fill::NonZero,
            transform,
            accent_color,
            None,
            &inner_circle,
            AntiAliasing::Enabled,
        );
    } else {
        const GRAY: Color = color::palette::css::GRAY;
        scene.fill(
            Fill::NonZero,
            transform,
            GRAY,
            None,
            &outer_ring,
            AntiAliasing::Enabled,
        );
        scene.fill(
            Fill::NonZero,
            transform,
            Color::WHITE,
            None,
            &gap,
            AntiAliasing::Enabled,
        );
    }
}
