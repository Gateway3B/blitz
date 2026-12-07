//! `<input type=range>`: its value, where its track, fill and thumb are, and
//! changing it with a pointer or the keyboard.
//!
//! The parts are styled as browsers let pages style them: `::slider-track`,
//! `::slider-fill` and `::slider-thumb`, which Stylo also parses under their
//! WebKit and Gecko names (`::-webkit-slider-thumb`, `::-moz-range-progress`).
//! As in Gecko the track spans the input, the fill runs from its start to the
//! thumb's center, and the thumb travels within the track's length.

use blitz_traits::events::{BlitzInputEvent, DomEventData};
use blitz_traits::node_id::NodeId;
use keyboard_types::{Key, NamedKey};
use markup5ever::{QualName, local_name, ns};
use style::properties::ComputedValues;
use style::selector_parser::PseudoElement;
use style::servo_arc::Arc;
use style::shared_lock::StylesheetGuards;
use style::stylist::RuleInclusion;
use style::values::computed::Size;
use style::values::specified::Appearance;

use crate::{BaseDocument, Node, stylo::BlitzNode};

/// A thumb's size where nothing sets it, in CSS pixels.
const THUMB_SIZE: f32 = 16.0;
/// A track's height where nothing sets it, in CSS pixels.
const TRACK_HEIGHT: f32 = 4.0;

/// A range input's `min`, `max`, `step` and value, as the HTML spec reads them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeValue {
    pub min: f64,
    pub max: f64,
    /// `None` for `step="any"`.
    pub step: Option<f64>,
    pub value: f64,
}

impl RangeValue {
    fn of(node: &Node) -> Self {
        let number = |name| {
            node.attr(name)
                .and_then(|value: &str| value.trim().parse::<f64>().ok())
                .filter(|value| value.is_finite())
        };
        let min = number(local_name!("min")).unwrap_or(0.0);
        let max = number(local_name!("max")).unwrap_or(100.0).max(min);
        let step = match node.attr(local_name!("step")) {
            Some(step) if step.trim().eq_ignore_ascii_case("any") => None,
            _ => Some(
                number(local_name!("step"))
                    .filter(|step| *step > 0.0)
                    .unwrap_or(1.0),
            ),
        };
        let mut range = Self {
            min,
            max,
            step,
            value: 0.0,
        };
        range.value =
            range.sanitize(number(local_name!("value")).unwrap_or(min + (max - min) / 2.0));
        range
    }

    /// `value` clamped to the range and on a step from `min`.
    fn sanitize(&self, value: f64) -> f64 {
        let value = value.clamp(self.min, self.max);
        match self.step {
            Some(step) => {
                let stepped = self.min + ((value - self.min) / step).round() * step;
                if stepped > self.max {
                    stepped - step
                } else {
                    stepped
                }
            }
            None => value,
        }
    }

    /// How far along the range the value is, from 0 to 1.
    pub fn fraction(&self) -> f64 {
        if self.max > self.min {
            (self.value - self.min) / (self.max - self.min)
        } else {
            0.0
        }
    }

    /// The value as an input's value: no trailing zeros.
    fn to_value_string(value: f64) -> String {
        let text = format!("{:.10}", value);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" {
            "0".into()
        } else {
            text.into()
        }
    }
}

/// A part of a range input, in CSS pixels from the input's border box origin.
#[derive(Debug, Clone)]
pub struct RangePart {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub style: Arc<ComputedValues>,
}

/// Where a range input's parts are, and how they are styled.
#[derive(Debug, Clone)]
pub struct RangeLayout {
    pub value: RangeValue,
    pub track: RangePart,
    pub fill: RangePart,
    pub thumb: RangePart,
    /// Whether the input has its native appearance (`appearance: auto`), which a page does
    /// not style: the parts are drawn in the accent color, and their pseudo-element styles
    /// are not used.
    pub native: bool,
}

/// The used length of a width or height, or `None` for `auto` and the like.
fn length(size: &Size, basis: f32) -> Option<f32> {
    match size {
        Size::LengthPercentage(length) => Some(
            length
                .0
                .resolve(style::values::computed::CSSPixelLength::new(basis))
                .px(),
        ),
        _ => None,
    }
}

impl BaseDocument {
    /// Whether `node_id` is an `<input type=range>`.
    pub fn is_range_input(&self, node_id: NodeId) -> bool {
        self.nodes[node_id].element_data().is_some_and(|element| {
            element.name.local == local_name!("input") && element.input_type() == Some("range")
        })
    }

    /// A range input's value.
    pub fn range_value(&self, node_id: NodeId) -> Option<RangeValue> {
        self.is_range_input(node_id)
            .then(|| RangeValue::of(&self.nodes[node_id]))
    }

    /// The style of one of a range input's parts, cascaded on demand as `::placeholder` is.
    fn range_part_style(&self, node: &Node, pseudo: &PseudoElement) -> Option<Arc<ComputedValues>> {
        let input_style = node.primary_styles()?.clone();
        let read_guard = self.guard.read();
        let guards = StylesheetGuards::same(&read_guard);
        let style = self
            .stylist
            .lazily_compute_pseudo_element_style(
                &guards,
                BlitzNode(node),
                pseudo,
                RuleInclusion::All,
                &input_style,
                false,
                None,
            )
            .unwrap_or(input_style);
        Some(style)
    }

    /// Where a range input's track, fill and thumb are, for its current value.
    pub fn range_layout(&self, node_id: NodeId) -> Option<RangeLayout> {
        if !self.is_range_input(node_id) {
            return None;
        }
        let node = &self.nodes[node_id];
        let style = node.primary_styles()?;
        let native = style.slow_clone_appearance() != Appearance::None;
        let value = RangeValue::of(node);
        let layout = node.final_layout();
        let (x, y) = (layout.content_box_x(), layout.content_box_y());
        let (width, height) = (layout.content_box_width(), layout.content_box_height());

        let track_style = self.range_part_style(node, &PseudoElement::SliderTrack)?;
        let fill_style = self.range_part_style(node, &PseudoElement::SliderFill)?;
        let thumb_style = self.range_part_style(node, &PseudoElement::SliderThumb)?;
        let part_size = |style: &ComputedValues, default: (f32, f32)| {
            if native {
                return default;
            }
            let position = style.get_position();
            (
                length(&position.width, width).unwrap_or(default.0),
                length(&position.height, height).unwrap_or(default.1),
            )
        };
        let (thumb_width, thumb_height) = part_size(&thumb_style, (THUMB_SIZE, THUMB_SIZE));
        let (_, track_height) = part_size(&track_style, (width, TRACK_HEIGHT));
        let (_, fill_height) = part_size(&fill_style, (0.0, track_height));

        let ltr = style.writing_mode.is_bidi_ltr();
        let fraction = value.fraction() as f32;
        let along = if ltr { fraction } else { 1.0 - fraction };
        let travel = (width - thumb_width).max(0.0);
        let thumb_x = x + along * travel;
        let thumb_center = thumb_x + thumb_width / 2.0;
        let (fill_x, fill_width) = if ltr {
            (x, thumb_center - x)
        } else {
            (thumb_center, x + width - thumb_center)
        };
        let centered = |part_height: f32| y + (height - part_height) / 2.0;

        Some(RangeLayout {
            value,
            native,
            track: RangePart {
                x,
                y: centered(track_height),
                width,
                height: track_height,
                style: track_style,
            },
            fill: RangePart {
                x: fill_x,
                y: centered(fill_height),
                width: fill_width.max(0.0),
                height: fill_height,
                style: fill_style,
            },
            thumb: RangePart {
                x: thumb_x,
                y: centered(thumb_height),
                width: thumb_width,
                height: thumb_height,
                style: thumb_style,
            },
        })
    }

    /// Sets a range input's value and queues its `input` event, if the value changed.
    fn set_range_value(&mut self, node_id: NodeId, value: f64) -> bool {
        self.damage_node(node_id);
        let Some(range) = self.range_value(node_id) else {
            return false;
        };
        let value = range.sanitize(value);
        if value == range.value && self.nodes[node_id].attr(local_name!("value")).is_some() {
            return false;
        }
        let text = RangeValue::to_value_string(value);
        self.mutate().set_attribute(
            node_id,
            QualName::new(None, ns!(), local_name!("value")),
            &text,
        );
        self.queue_ua_event(
            node_id,
            DomEventData::Input(BlitzInputEvent { value: text }),
        );
        self.shell_provider.request_redraw();
        true
    }

    /// Moves a range input's thumb under the pointer at `page_x`, as a press or drag on it
    /// does. Returns whether the value changed.
    pub(crate) fn set_range_value_from_point(&mut self, node_id: NodeId, page_x: f32) -> bool {
        let Some(layout) = self.range_layout(node_id) else {
            return false;
        };
        let origin = self.nodes[node_id].absolute_position(0.0, 0.0);
        let travel = (layout.track.width - layout.thumb.width).max(0.0);
        let along = if travel > 0.0 {
            ((page_x - origin.x - layout.track.x - layout.thumb.width / 2.0) / travel)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        let ltr = self.nodes[node_id]
            .primary_styles()
            .is_none_or(|style| style.writing_mode.is_bidi_ltr());
        let fraction = if ltr { along } else { 1.0 - along } as f64;
        let range = layout.value;
        self.set_range_value(node_id, range.min + fraction * (range.max - range.min))
    }

    /// Queues the `change` event that ends a drag of a range input or a key press on it.
    pub(crate) fn commit_range_value(&mut self, node_id: NodeId) {
        if let Some(range) = self.range_value(node_id) {
            let value = RangeValue::to_value_string(range.value);
            self.queue_ua_event(node_id, DomEventData::Change(BlitzInputEvent { value }));
        }
    }

    /// Steps a focused range input with the arrow, page and home/end keys, as browsers do.
    /// Returns whether the key was one of those.
    pub(crate) fn step_range_with_key(&mut self, node_id: NodeId, key: &Key) -> bool {
        let Some(range) = self.range_value(node_id) else {
            return false;
        };
        let step = range.step.unwrap_or((range.max - range.min) / 100.0);
        let ltr = self.nodes[node_id]
            .primary_styles()
            .is_none_or(|style| style.writing_mode.is_bidi_ltr());
        let forward = if ltr { 1.0 } else { -1.0 };
        let page = ((range.max - range.min) / 10.0).max(step);
        let value = match key {
            Key::Named(NamedKey::ArrowRight) => range.value + step * forward,
            Key::Named(NamedKey::ArrowLeft) => range.value - step * forward,
            Key::Named(NamedKey::ArrowUp) => range.value + step,
            Key::Named(NamedKey::ArrowDown) => range.value - step,
            Key::Named(NamedKey::PageUp) => range.value + page,
            Key::Named(NamedKey::PageDown) => range.value - page,
            Key::Named(NamedKey::Home) => range.min,
            Key::Named(NamedKey::End) => range.max,
            _ => return false,
        };
        if self.set_range_value(node_id, value) {
            self.commit_range_value(node_id);
        }
        true
    }
}
