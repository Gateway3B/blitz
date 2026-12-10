//! Paint damage: what part of the window a frame has to paint again.
//!
//! A renderer that keeps the last frame (see `anyrender`'s `WindowRenderer::render_damaged`)
//! only needs to paint again where something changed: a picker wheel turning, a toggle
//! sliding, a caret, a list row's pressed state. The document works out where, in device
//! pixels from the viewport's top left:
//!
//! - Every box records where it was painted (`LayoutData::paint_bounds`, written back by
//!   `blitz-paint`).
//! - A box whose style changed (any restyle damage, which includes animations and
//!   transitions), whose layout moved or resized, or that scrolled, is *dirty*. So is a text
//!   field being typed in, and the boxes of a subtree taken out of the document.
//! - Each dirty box damages where it was painted and where it is now. Both are its ink
//!   overflow (`LayoutData::ink_overflow`): its border box grown by what it paints outside
//!   it (shadows, outlines, filters, an outside list marker) and by what its descendants
//!   paint. A shape inside a natively rendered `<svg>` has no box: it damages where it was
//!   painted and where it paints now (a dashed stroke only its dashes).
//! - The damage is a few rectangles, not their union: changes spread over the window (pulses
//!   moving along a background's traces) repaint only around each. Rectangles that overlap,
//!   or whose union wastes little, are joined, and at most [`MAX_RECTS`] are kept. Rectangles
//!   whose bounding box is not much larger than they are together become that box: a renderer
//!   clips one rectangle for free, but several only as a path, and vello_gpu then masks
//!   everything painted under it.
//!
//! - An element with a `backdrop-filter` shows what is painted behind it, so damage that
//!   reaches its box (or the pixels its filter samples around it) damages the whole box
//!   and that margin: a damaged frame paints inside a clip to the damage, and the filter
//!   samples only what was painted there. Damage elsewhere leaves it alone.
//!
//! Anything not tracked this precisely damages the whole window: the first frame, device
//! and viewport changes, scrolling the viewport, text selection, open select lists,
//! devtools overlays, canvases, custom widgets and sub-documents.

use kurbo::{Insets, Rect};
use style::properties::ComputedValues;
use style::values::computed::{OutlineStyle, Overflow};
use stylo_taffy::CopyStyleGetters;

use crate::node::ListItemLayoutPosition;
use crate::{BaseDocument, Node, NodeId};

/// Device pixels added around the damage for rounding: paint uses the rounded layout and
/// the damage the unrounded one.
const SLACK: f64 = 2.0;

/// More damaged boxes than this in one frame paint everything.
const MAX_DAMAGED_NODES: usize = 4096;

/// The most rectangles a frame's damage is kept as: changes far apart (a spinner, a caret)
/// repaint only around each, but joining what is close is cheaper than many small ones.
const MAX_RECTS: usize = 8;

/// Several rectangles become their bounding box when it is no larger than this many times
/// their area together. Painting the damage clips to it: one rectangle on a renderer's fast
/// path, several as a path, under which vello_gpu masks every fill. Opening a bottom sheet
/// on a Galaxy Tab A took 24 ms of GPU a frame under a path clip and 15 under a rectangle.
const BOUNDING_BOX_WASTE: f64 = 1.5;

/// Two rectangles are joined when their union is no more than this much larger, in device
/// pixels, than the two together.
const JOIN_WASTE: f64 = 64.0 * 64.0;

/// What a frame has to paint again.
#[derive(Clone, Debug, PartialEq)]
pub enum PaintDamage {
    /// Nothing changed since the last frame.
    None,
    /// This rectangle, in device pixels from the viewport's top left.
    Rect(Rect),
    /// These rectangles (two to [`Self::MAX_RECTS`], which may overlap), in device pixels from the
    /// viewport's top left.
    Rects(Vec<Rect>),
    /// Everything.
    Full,
}

impl PaintDamage {
    /// The most rectangles [`PaintDamage::Rects`] holds.
    pub const MAX_RECTS: usize = MAX_RECTS;

    /// The rectangles to paint, or `None` for everything (and none for nothing).
    pub fn rects(&self) -> Option<&[Rect]> {
        match self {
            Self::None => Some(&[]),
            Self::Rect(rect) => Some(std::slice::from_ref(rect)),
            Self::Rects(rects) => Some(rects),
            Self::Full => None,
        }
    }

    /// The rectangle around everything to paint, or `None` for everything or nothing.
    pub fn bounds(&self) -> Option<Rect> {
        self.rects()?.iter().copied().reduce(|a, b| a.union(b))
    }
}

/// Join rectangles whose union wastes little (most that overlap), then the pairs whose union adds least until
/// at most [`MAX_RECTS`] are left.
fn join_rects(mut rects: Vec<Rect>) -> Vec<Rect> {
    // Many small changes (a list re-rendered) are cheaper as one rectangle than as a long
    // search for the best few.
    if rects.len() > 64 {
        return rects
            .into_iter()
            .reduce(|a, b| a.union(b))
            .into_iter()
            .collect();
    }
    let waste = |a: Rect, b: Rect| a.union(b).area() - a.area() - b.area();
    loop {
        let mut joined = false;
        'search: for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                // Overlapping is no reason by itself: a scroll's uncovered strip and its
                // scrollbar's cross, and their union is the whole scroller.
                if waste(rects[i], rects[j]) <= JOIN_WASTE {
                    rects[i] = rects[i].union(rects[j]);
                    rects.swap_remove(j);
                    joined = true;
                    break 'search;
                }
            }
        }
        if !joined {
            break;
        }
    }
    while rects.len() > MAX_RECTS {
        let mut best = (0, 1, f64::INFINITY);
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let cost = waste(rects[i], rects[j]);
                if cost < best.2 {
                    best = (i, j, cost);
                }
            }
        }
        let (i, j, _) = best;
        rects[i] = rects[i].union(rects[j]);
        rects.swap_remove(j);
    }
    if rects.len() > 1 {
        let bounds = rects.iter().copied().reduce(|a, b| a.union(b)).unwrap();
        let area: f64 = rects.iter().map(Rect::area).sum();
        if bounds.area() <= area * BOUNDING_BOX_WASTE {
            return vec![bounds];
        }
    }
    rects
}

/// The damage collected since the last frame was painted.
#[derive(Debug)]
pub(crate) struct PaintDamageState {
    pub(crate) full: bool,
    nodes: Vec<NodeId>,
    rect: Option<Rect>,
    /// Elements with a `backdrop-filter`.
    backdrop_nodes: Vec<NodeId>,
    /// Whether the renderer draws backdrop filters (one that does not needs nothing more
    /// painted behind them).
    pub(crate) backdrops_drawn: bool,
    /// Where elements without a box of their own (inside a natively rendered `<svg>`) were
    /// last painted, as `blitz-paint` records it.
    svg_painted: std::collections::HashMap<NodeId, Rect>,
    /// The text selection last painted.
    selection: crate::selection::TextSelection,
    /// Scrollers that scrolled since the last frame, with their offsets then (see
    /// `scroll_shift.rs`).
    pub(crate) scrolled: Vec<(NodeId, crate::Point<f64>)>,
    /// The move the next frame makes for a scroll, once worked out.
    pub(crate) shift: Option<crate::ScrollShift>,
    /// How each scroller's overlay scrollbars looked when the last frame was worked out:
    /// their opacity, and whether one is hovered or dragged. While that stays the same (a
    /// scrollbar shown while its scroller scrolls), they need nothing painted for it.
    scrollbar_looks: std::collections::HashMap<NodeId, (f32, bool, bool)>,
    /// Where each scroll container last painted clipped its content, on whole device
    /// pixels (see `record_scrollports`).
    pub(crate) scrollports: std::collections::HashMap<NodeId, Rect>,
    /// The scroller whose content is drawn in a layer of its own (`scroll_layer.rs`)
    pub(crate) layers: crate::scroll_layer::ScrollLayerState,
}

impl PaintDamageState {
    pub(crate) fn new() -> Self {
        Self {
            full: true,
            nodes: Vec::new(),
            rect: None,
            backdrop_nodes: Vec::new(),
            backdrops_drawn: true,
            svg_painted: Default::default(),
            selection: Default::default(),
            scrollbar_looks: Default::default(),
            scrollports: Default::default(),
            scrolled: Vec::new(),
            shift: None,
            layers: Default::default(),
        }
    }
}

fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

/// How far, in CSS pixels, a `backdrop-filter` reads the backdrop beyond the pixel it
/// draws: three standard deviations of each blur (a blur's kernel is negligible past that),
/// and a drop shadow's offset, added up over the filter list.
fn backdrop_reach(style: &ComputedValues) -> f64 {
    use style::computed_values::filter::single_value::T as Filter;
    style
        .get_effects()
        .backdrop_filter
        .0
        .iter()
        .map(|filter| match filter {
            Filter::Blur(radius) => 3.0 * radius.px() as f64,
            Filter::DropShadow(shadow) => {
                (shadow.horizontal.px().abs().max(shadow.vertical.px().abs())
                    + 3.0 * shadow.blur.px()) as f64
            }
            _ => 0.0,
        })
        .sum()
}

/// How far, in CSS pixels, what an element paints itself can reach beyond its border box:
/// its outer box shadows, outline, text shadows and blur and drop-shadow filters.
fn style_ink_outset(style: &ComputedValues) -> f64 {
    let mut outset: f64 = 0.0;
    let effects = style.get_effects();
    for shadow in effects.box_shadow.0.iter().filter(|shadow| !shadow.inset) {
        let offset = shadow
            .base
            .horizontal
            .px()
            .abs()
            .max(shadow.base.vertical.px().abs());
        outset = outset.max((offset + shadow.base.blur.px() + shadow.spread.px().max(0.0)) as f64);
    }
    for shadow in style.get_inherited_text().text_shadow.0.iter() {
        let offset = shadow.horizontal.px().abs().max(shadow.vertical.px().abs());
        outset = outset.max((offset + shadow.blur.px()) as f64);
    }
    let mut filter_outset: f64 = 0.0;
    for filter in effects.filter.0.iter() {
        use style::computed_values::filter::single_value::T as Filter;
        filter_outset += match filter {
            // A Gaussian blur's standard deviation is the radius: 3 of them is all of it.
            Filter::Blur(radius) => 3.0 * radius.px() as f64,
            Filter::DropShadow(shadow) => {
                let offset = shadow.horizontal.px().abs().max(shadow.vertical.px().abs());
                (offset + 3.0 * shadow.blur.px()) as f64
            }
            _ => 0.0,
        };
    }
    outset = outset.max(filter_outset);
    let outline = style.get_outline();
    if let OutlineStyle::BorderStyle(border_style) = outline.outline_style
        && !border_style.none_or_hidden()
    {
        let width = outline.outline_width.0.to_f64_px();
        let offset = outline.outline_offset.to_f64_px();
        outset = outset.max(width + offset.max(0.0));
    }
    outset
}

/// How far, in CSS pixels, what `node` paints itself can reach beyond its border box on each
/// side: its shadows, outline and filters, an outside list marker, and the glyphs of its
/// text, which can reach past their line boxes.
pub(crate) fn ink_insets(node: &Node) -> Insets {
    let Some(style) = node.primary_styles() else {
        return Insets::ZERO;
    };
    let mut insets = Insets::uniform(style_ink_outset(&style));
    let Some(element) = node.element_data() else {
        return insets;
    };
    if element.inline_layout_data.is_some() {
        let glyphs = 0.5 * style.get_font().font_size.computed_size().px() as f64;
        insets = Insets::uniform(insets.x0.max(glyphs));
    }
    if let Some(item) = &element.list_item_data
        && let ListItemLayoutPosition::Outside(marker) = &item.position
    {
        // Drawn before the content box: see blitz-paint's `draw_marker` (its 8px padding).
        let layout = node.final_layout();
        let width = (marker.full_width() / marker.scale()) as f64
            + 8.0
            + (layout.padding.left + layout.border.left) as f64;
        insets.x0 = insets.x0.max(width);
    }
    insets
}

/// Whether `node` clips what overflows it, horizontally and vertically.
pub(crate) fn clipped_axes(node: &Node) -> (bool, bool) {
    let Some(style) = node.primary_styles() else {
        return (false, false);
    };
    let clips = |overflow| !matches!(overflow, Overflow::Visible);
    (
        clips(style.clone_overflow_x()),
        clips(style.clone_overflow_y()),
    )
}

/// Whether `style` filters what is behind its box.
pub(crate) fn has_backdrop_filter(style: &ComputedValues) -> bool {
    !style.get_effects().backdrop_filter.0.is_empty()
}

impl BaseDocument {
    /// Tell the document whether the renderer draws `backdrop-filter`s (`anyrender`'s
    /// `WindowRenderer::draws_backdrop_filters`). Until told, it assumes it does.
    pub fn set_backdrop_filters_drawn(&mut self, drawn: bool) {
        self.paint_damage.backdrops_drawn = drawn;
    }

    /// Paint the whole window next frame.
    pub fn damage_all(&mut self) {
        self.paint_damage.full = true;
    }

    /// Paint `node_id` again next frame: where it was painted and where it is now.
    pub fn damage_node(&mut self, node_id: NodeId) {
        self.note_view_transition_change(node_id);
        let state = &mut self.paint_damage;
        if state.full {
            return;
        }
        // A document resolved many times without being painted (or one that changed
        // almost everything) paints everything rather than keep a list this long.
        if state.nodes.len() >= MAX_DAMAGED_NODES {
            state.nodes.clear();
            state.full = true;
            return;
        }
        state.nodes.push(node_id);
    }

    /// Paint where `node_id` and its subtree were painted again next frame: they are
    /// leaving the document.
    pub(crate) fn damage_painted_subtree(&mut self, node_id: NodeId) {
        if self.paint_damage.full {
            return;
        }
        let mut rect = None;
        let mut stack = vec![node_id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            rect = union(
                rect,
                node.try_layout_data().and_then(|data| data.paint_bounds),
            );
            stack.extend(node.children.iter().copied());
            stack.extend(node.anonymous_blocks.iter().copied());
            stack.extend(node.before());
            stack.extend(node.after());
        }
        self.paint_damage.rect = union(self.paint_damage.rect, rect);
    }

    /// Where `node_id` and what it contains will be painted, in device pixels from the
    /// viewport's top left (before ancestors clip it): its ink overflow through its own and
    /// its ancestors' transforms.
    pub(crate) fn paint_extent(&self, node_id: NodeId) -> Option<Rect> {
        let node = self.get_node(node_id)?;
        let layout = node.try_layout_data()?;
        let scale = self.viewport.scale_f64();
        let (mut pos, _) = self.physical_unrounded_geometry(node_id);
        pos.x += node.scroll_offset().x as f32;
        pos.y += node.scroll_offset().y as f32;
        // Kept in device pixels from the border box's corner.
        let _ = layout;
        let local = node.painted_extent(scale);
        let local = Rect::new(
            pos.x as f64 + local.x0 / scale,
            pos.y as f64 + local.y0 / scale,
            pos.x as f64 + local.x1 / scale,
            pos.y as f64 + local.y1 / scale,
        );
        let rect = self
            .css_transform_to_page(node_id)
            .transform_rect_bbox(local);
        let scroll = self.client_scroll_offset(node);
        let rect = Rect::new(
            (rect.x0 - scroll.x) * scale,
            (rect.y0 - scroll.y) * scale,
            (rect.x1 - scroll.x) * scale,
            (rect.y1 - scroll.y) * scale,
        );
        rect.is_finite().then_some(rect)
    }

    /// Keep the list of elements with a `backdrop-filter` in step with `node_id`, which was
    /// just restyled or inserted.
    pub(crate) fn note_backdrop(&mut self, node_id: NodeId, has_backdrop: bool) {
        let nodes = &mut self.paint_damage.backdrop_nodes;
        let listed = nodes.contains(&node_id);
        if has_backdrop && !listed {
            nodes.push(node_id);
        } else if !has_backdrop && listed {
            nodes.retain(|&id| id != node_id);
        }
    }

    /// What has to be painted again since the last call, and forget it.
    pub fn take_paint_damage(&mut self) -> PaintDamage {
        let state = &mut self.paint_damage;
        let nodes = std::mem::take(&mut state.nodes);
        let rect = state.rect.take();
        let scrolled = std::mem::take(&mut state.scrolled);
        state.shift = None;
        state.layers.frame = None;
        let mut full = std::mem::replace(&mut state.full, false);
        // A selection that selects nothing paints nothing: a press anywhere moves its
        // anchor, and repainting the window for that delayed the frame that answers it.
        if state.selection != self.text_selection {
            full |= state.selection.is_active() || self.text_selection.is_active();
            state.selection = self.text_selection.clone();
        }

        #[cfg(feature = "custom-widget")]
        let custom_widgets = !self.custom_widget_nodes.is_empty();
        #[cfg(not(feature = "custom-widget"))]
        let custom_widgets = false;
        // Elements removed since they were listed no longer filter anything.
        let nodes_ref = &self.nodes;
        self.paint_damage.backdrop_nodes.retain(|&id| {
            nodes_ref.get(id).is_some_and(|node| {
                node.flags.is_in_document()
                    && node
                        .primary_styles()
                        .is_some_and(|style| has_backdrop_filter(&style))
            })
        });
        if full
            || self.has_canvas
            || custom_widgets
            || !self.sub_document_nodes.is_empty()
            || self.open_select.is_some()
            || self.devtools().highlight_hover
            || self.devtools().highlight_node.is_some()
        {
            self.layer_after_full();
            return PaintDamage::Full;
        }

        let mut rects: Vec<Rect> = rect.into_iter().collect();
        let mut nodes = nodes;
        // A scroll moves the last frame's pixels where it can; where it cannot, the
        // scroller is painted again whole.
        let removed_inside = rect;
        // The last scroller that scrolled and can have its content in a layer has it (see
        // `scroll_layer.rs`): its move is the layer's, not the window's
        let mut layer_moved = (0, 0);
        let mut layer_reset = false;
        if let Some(&(scroller, _)) = scrolled
            .iter()
            .rev()
            .find(|(scroller, _)| self.scroll_layer_allowed(*scroller))
            && self.scroll_layer_node() != Some(scroller)
        {
            self.paint_damage.layers.active = Some((scroller, Rect::ZERO));
            layer_reset = true;
        }
        let layered = self.scroll_layer_node();
        for (scroller, old) in scrolled {
            if Some(scroller) == layered {
                let (dx, dy) = self.scroll_move(scroller, old);
                layer_moved = (layer_moved.0 + dx, layer_moved.1 + dy);
                continue;
            }
            // While a layer is drawn, the window's pixels are not all the window's own: a
            // scroll paints its scroller again
            let blocked = removed_inside.is_some() || layered.is_some();
            if blocked || !self.plan_scroll_shift(scroller, old, &nodes, &mut rects) {
                nodes.push(scroller);
            }
        }
        // Scrollbars fading out are drawn on their scroller: only their strips change, and
        // only when their opacity does.
        let fading = self.scrollbars_fading();
        let mut looks = std::collections::HashMap::with_capacity(fading.len());
        for scroller in fading {
            let on = |scrollbar: Option<crate::node::ScrollbarRef>| {
                scrollbar.is_some_and(|scrollbar| scrollbar.node_id == scroller)
            };
            let look = (
                self.scrollbar_opacity(scroller),
                on(self.hovered_scrollbar),
                on(self.scrollbar_drag_target()),
            );
            looks.insert(scroller, look);
            if self.paint_damage.scrollbar_looks.get(&scroller) == Some(&look) {
                continue;
            }
            match self.scrollport_on_screen(scroller) {
                Some(port) if !nodes.contains(&scroller) => {
                    rects.extend(self.scrollbar_strips(scroller, port.expand()));
                }
                _ => nodes.push(scroller),
            }
        }
        self.paint_damage.scrollbar_looks = looks;
        nodes.sort_unstable();
        nodes.dedup();
        for id in nodes {
            // A shape inside an `<svg>` damages where it was painted and where it will be:
            // not the whole `<svg>`, which can be the size of the window.
            #[cfg(feature = "svg-native")]
            if let Some(&painted) = self.paint_damage.svg_painted.get(&id)
                && let Some(now) = self.svg_shape_paint_extent(id)
            {
                // Where it was and where it is, each on its own: a dash moving round a
                // corner damages two small places, not the box around both.
                rects.push(painted);
                rects.extend(now);
                continue;
            }
            // A box without its own layout (an inline element, a text node) is painted by
            // the nearest ancestor that has one.
            let mut current = Some(id);
            let target = loop {
                let Some(node) = current.and_then(|id| self.get_node(id)) else {
                    break None;
                };
                if node.try_layout_data().is_some() {
                    break Some(node.id);
                }
                current = node.parent;
            };
            let Some(target) = target else {
                continue;
            };
            let node = &self.nodes[target];
            let painted = node.try_layout_data().and_then(|data| data.paint_bounds);
            rects.extend(union(painted, self.paint_extent(target)));
        }

        if rects.is_empty() && layered.is_none() {
            return PaintDamage::None;
        }

        // A backdrop filter samples what is painted behind it: damage that reaches it
        // repaints it whole, with the margin its filter reads, and that can reach another.
        let scale = self.viewport.scale_f64();
        let backdrops: Vec<(Rect, Rect)> = self
            .paint_damage
            .backdrop_nodes
            .iter()
            .filter_map(|&id| {
                let node = self.get_node(id)?;
                let reach = node
                    .primary_styles()
                    .map(|style| backdrop_reach(&style))
                    .unwrap_or(0.0)
                    * scale
                    + SLACK;
                let painted = node.try_layout_data().and_then(|data| data.paint_bounds);
                let bounds = union(painted, self.paint_extent(id))?;
                Some((bounds.inflate(reach, reach), bounds))
            })
            .collect();
        let mut repainted = vec![!self.paint_damage.backdrops_drawn; backdrops.len()];
        loop {
            let mut grew = false;
            for (index, (sampled, _)) in backdrops.iter().enumerate() {
                if !repainted[index] && rects.iter().any(|rect| rect.overlaps(*sampled)) {
                    repainted[index] = true;
                    rects.push(*sampled);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }

        let (width, height) = self.viewport.window_size;
        let viewport = Rect::new(0.0, 0.0, width as f64, height as f64);
        let rects: Vec<Rect> = rects
            .into_iter()
            .map(|rect| rect.inflate(SLACK, SLACK).intersect(viewport))
            .filter(|rect| rect.width() > 0.0 && rect.height() > 0.0)
            .collect();
        // Whole pixels, so that the edge of the damage is not drawn antialiased.
        let rects: Vec<Rect> = join_rects(rects)
            .into_iter()
            .map(|rect| rect.expand())
            .collect();
        let Some(mut rects) = self.plan_layer_frame(rects, layer_moved, layer_reset) else {
            return PaintDamage::Full;
        };
        match rects.len() {
            0 => PaintDamage::None,
            1 => PaintDamage::Rect(rects.pop().unwrap()),
            _ => PaintDamage::Rects(rects),
        }
    }

    /// Record where the boxes painted in a frame were painted (`None` for a box that was
    /// visited but drew nothing visible). `full` is whether the frame painted everything.
    /// Where the scroll containers painted clipped their content: on whole device pixels,
    /// in device pixels from the viewport's top left. A scroll moves the pixels inside
    /// (`scroll_shift.rs`). `full` when everything was painted (containers not listed are
    /// gone); otherwise containers away from the damage keep their last place.
    pub fn record_scrollports(
        &mut self,
        scrollports: impl IntoIterator<Item = (NodeId, Rect)>,
        full: bool,
    ) {
        let recorded = &mut self.paint_damage.scrollports;
        if full {
            recorded.clear();
        }
        recorded.extend(scrollports);
    }

    pub fn record_paint(
        &mut self,
        bounds: impl IntoIterator<Item = (NodeId, Option<Rect>)>,
        full: bool,
    ) {
        if full {
            self.paint_damage.svg_painted.clear();
        }
        for (order, (id, rect)) in bounds.into_iter().enumerate() {
            let Some(node) = self.nodes.get_mut(id) else {
                continue;
            };
            if let Some(data) = node.try_layout_data_mut() {
                data.paint_bounds = rect;
                // Boxes are listed as painting reaches them, in painting order. Only a whole
                // frame reaches them all, so only its order is comparable box to box.
                if full {
                    data.paint_order = Some(order as u32);
                }
            } else {
                match rect {
                    Some(rect) => self.paint_damage.svg_painted.insert(id, rect),
                    None => self.paint_damage.svg_painted.remove(&id),
                };
            }
        }
        let state = &mut self.paint_damage;
        if full {
            // Everything was painted: nothing earlier is left to paint (a document painted
            // whole, without taking its damage, does not collect it forever).
            state.nodes.clear();
            state.rect = None;
            state.full = false;
        }
    }
}
