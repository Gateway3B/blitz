//! Painting a running view transition (see `blitz_dom`'s
//! `view_transition`): recording the old state's images, holding them on
//! screen while the DOM changes, and then drawing the `::view-transition`
//! tree, whose old images replay those recordings and whose new images paint
//! the live elements, which paint nowhere else meanwhile.

use crate::render::BlitzDomPainter;
use anyrender::PaintScene;
use anyrender::recording::Scene as Recording;
use blitz_dom::{NodeId, ViewTransitionPhase};
use kurbo::{Affine, Rect, Vec2};
use std::any::Any;

impl BlitzDomPainter<'_, '_> {
    /// Whether `node` is left out of what is being painted: a captured
    /// element, or the transition's own tree, inside another element's image.
    pub(crate) fn skipped_by_view_transition(&self, node: NodeId) -> bool {
        let Some(image_of) = self.painting_image_of.get() else {
            return false;
        };
        node != image_of
            && (self.dom.view_transition_tree() == Some(node)
                || self.dom.is_view_transition_capture(node))
    }

    /// The transform that puts `element`'s border box at the origin of
    /// `at`, or, for the root element, the viewport's top left corner.
    fn image_origin(&self, element: NodeId, at: Affine) -> Affine {
        let is_root = self.root_element_id == Some(element);
        let offset = if is_root {
            let scroll = self.dom.viewport_scroll();
            Vec2::new(scroll.x, scroll.y)
        } else {
            let location = self
                .dom
                .get_node(element)
                .map(|node| node.final_layout().location);
            location.map_or(Vec2::ZERO, |location| {
                Vec2::new(f64::from(location.x), f64::from(location.y))
            })
        };
        at * Affine::translate(-offset * self.scale)
    }

    /// Paint `element` alone, its border box at the origin of `at`.
    fn paint_alone(&self, scene: &mut impl PaintScene, element: NodeId, at: Affine) {
        let previous = self.painting_image_of.replace(Some(element));
        let clip = Rect::new(0.0, 0.0, f64::from(self.width), f64::from(self.height));
        self.render_element(scene, element, self.image_origin(element, at), clip);
        self.painting_image_of.set(previous);
    }

    /// While capturing, before the old images exist: record them.
    pub(crate) fn record_view_transition_old_images(&self) {
        let images = self
            .dom
            .view_transition_old_elements()
            .into_iter()
            .map(|(index, element, _)| {
                let mut recording = Recording::new();
                self.paint_alone(&mut recording, element, Affine::IDENTITY);
                (index, Box::new(recording) as Box<dyn Any + Send + Sync>)
            })
            .collect();
        self.dom.set_view_transition_old_images(images);
    }

    /// While the DOM changes: the old state, from its images.
    pub(crate) fn paint_view_transition_old_state(&self, scene: &mut impl PaintScene) {
        let initial = Vec2::new(self.initial_x, self.initial_y);
        for (index, _, bounds) in self.dom.view_transition_old_elements() {
            let at = Affine::translate(initial + Vec2::new(bounds.x, bounds.y) * self.scale);
            self.dom.with_view_transition_old_image(index, |image| {
                if let Some(recording) = image.downcast_ref::<Recording>() {
                    recording.replay(scene, at);
                }
            });
        }
    }

    /// While animating: the `::view-transition` tree, at the viewport.
    pub(crate) fn paint_view_transition_tree(&self, scene: &mut impl PaintScene, tree: NodeId) {
        let location = self
            .dom
            .get_node(tree)
            .map(|node| node.final_layout().location);
        let location = location.map_or(Vec2::ZERO, |location| {
            Vec2::new(f64::from(location.x), f64::from(location.y))
        });
        let at =
            Affine::translate(Vec2::new(self.initial_x, self.initial_y) - location * self.scale);
        let clip = Rect::new(0.0, 0.0, f64::from(self.width), f64::from(self.height));
        self.render_element(scene, tree, at, clip);
    }

    /// The image of an old or new image node, scaled to its box (as wide as
    /// its group): a replayed recording, or the live element.
    pub(crate) fn draw_view_transition_image(
        &self,
        scene: &mut impl PaintScene,
        node: NodeId,
        transform: Affine,
    ) {
        if self.dom.view_transition_phase() != Some(ViewTransitionPhase::Animating) {
            return;
        }
        let Some((index, element, bounds)) = self.dom.view_transition_image(node) else {
            return;
        };
        let Some(width) = self
            .dom
            .get_node(node)
            .map(|node| node.final_layout().size.width)
        else {
            return;
        };
        if bounds.width <= 0.0 {
            return;
        }
        let at = transform * Affine::scale(f64::from(width) / bounds.width);
        match element {
            None => self.dom.with_view_transition_old_image(index, |image| {
                if let Some(recording) = image.downcast_ref::<Recording>() {
                    recording.replay(scene, at);
                }
            }),
            Some(element) => self.paint_alone(scene, element, at),
        }
    }
}
