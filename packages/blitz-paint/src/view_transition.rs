//! Painting a running view transition (see `blitz_dom`'s
//! `view_transition`): recording the old state's images, holding them on
//! screen while the DOM changes, and then drawing the `::view-transition`
//! tree, whose old images are those recordings and whose new images are the
//! live elements, which paint nowhere else meanwhile.
//!
//! Each image is drawn from a texture the renderer makes of it once (where it
//! can: `anyrender`'s `render_to_resource`), as browsers draw view-transition
//! snapshots, so a frame of the transition costs a few textured fills rather
//! than painting both pages again: onto a page of 1,500 glyphs that was 230 to
//! 400 ms a frame on an old tablet. A new image is made again when something
//! inside its element changes, and painted live if that keeps happening.

use crate::render::BlitzDomPainter;
use anyrender::recording::Scene as Recording;
use anyrender::{AntiAliasing, PaintRef, PaintScene, ResourceId};
use blitz_dom::{NodeId, ViewTransitionPhase};
use kurbo::{Affine, Rect, Vec2};
use peniko::{Fill, ImageBrush};
use std::any::Any;
use std::sync::Mutex;

/// How many times a new image is made again before its element is painted live instead:
/// one that changes every frame gains nothing from a texture.
const MAX_REMAKES: u32 = 3;

/// An image as kept between frames.
struct Snapshot {
    /// The element painted with what it paints at the recording's origin.
    recording: Recording,
    /// Where the recording's origin is from the image's, in device pixels.
    offset: Vec2,
    width: u32,
    height: u32,
    texture: Mutex<Texture>,
    /// For a new image, the count of changes in its element it was made at, and how many
    /// times it has been made.
    changes: u64,
    made: u32,
}

/// The renderer's texture of a snapshot.
#[derive(Clone, Copy)]
enum Texture {
    NotAsked,
    Made(ResourceId),
    /// The renderer makes none: the recording is replayed.
    Unavailable,
}

/// What is kept of a new image.
enum NewImage {
    Kept(Snapshot),
    /// Changed too often: painted from the live element each frame.
    Live,
}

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

    /// Paint `element` alone, its border box at the origin of `at`, culled to `clip`.
    fn paint_alone(&self, scene: &mut impl PaintScene, element: NodeId, at: Affine, clip: Rect) {
        // A captured element can leave the document while the transition
        // runs (a page whose data arrives meanwhile); it has nothing to paint
        if self.dom.get_node(element).is_none() {
            return;
        }
        let previous = self.painting_image_of.replace(Some(element));
        self.render_element(scene, element, self.image_origin(element, at), clip);
        self.painting_image_of.set(previous);
    }

    /// What an image of `element` covers, in whole device pixels from the image's origin:
    /// the viewport for the root element, otherwise what the element paints (its ink and
    /// what is hoisted into it), at most a window's size beyond its box.
    fn image_extent(&self, element: NodeId) -> Rect {
        let window = Rect::new(0.0, 0.0, f64::from(self.width), f64::from(self.height));
        if self.root_element_id == Some(element) {
            return window;
        }
        let Some(node) = self.dom.get_node(element) else {
            return window;
        };
        let size = node.final_layout().size;
        let limit = Rect::new(
            -window.x1,
            -window.y1,
            f64::from(size.width) * self.scale + window.x1,
            f64::from(size.height) * self.scale + window.y1,
        );
        node.painted_extent(self.scale).intersect(limit).expand()
    }

    /// Record `element` as an image.
    fn snapshot(&self, element: NodeId, changes: u64, made: u32) -> Snapshot {
        let extent = self.image_extent(element);
        let offset = extent.origin().to_vec2();
        let (width, height) = (extent.width().max(0.0), extent.height().max(0.0));
        let mut recording = Recording::new();
        self.paint_alone(
            &mut recording,
            element,
            Affine::translate(-offset),
            Rect::new(0.0, 0.0, width, height),
        );
        Snapshot {
            recording,
            offset,
            width: width as u32,
            height: height as u32,
            texture: Mutex::new(Texture::NotAsked),
            changes,
            made,
        }
    }

    /// Draw `snapshot` with the image's origin at `at`: from its texture, made the first
    /// time, or by replaying it where the renderer makes none.
    fn draw_snapshot(&self, scene: &mut impl PaintScene, snapshot: &Snapshot, at: Affine) {
        let at = at * Affine::translate(snapshot.offset);
        let mut texture = snapshot.texture.lock().unwrap();
        if matches!(*texture, Texture::NotAsked) {
            *texture = match scene.render_to_resource(
                &snapshot.recording,
                snapshot.width,
                snapshot.height,
            ) {
                Some(id) => {
                    self.dom.keep_view_transition_texture(id.into_ffi());
                    Texture::Made(id)
                }
                None => Texture::Unavailable,
            };
        }
        match *texture {
            Texture::Made(id) => scene.fill(
                Fill::NonZero,
                at,
                PaintRef::Resource(ImageBrush {
                    image: id,
                    sampler: Default::default(),
                }),
                None,
                &Rect::new(
                    0.0,
                    0.0,
                    f64::from(snapshot.width),
                    f64::from(snapshot.height),
                ),
                AntiAliasing::Enabled,
            ),
            Texture::NotAsked | Texture::Unavailable => snapshot.recording.replay(scene, at),
        }
    }

    /// Draw the old image of the capture at `index` with its origin at `at`.
    fn draw_old_image(&self, scene: &mut impl PaintScene, index: usize, at: Affine) {
        self.dom.with_view_transition_old_image(index, |image| {
            if let Some(snapshot) = image.downcast_ref::<Snapshot>() {
                self.draw_snapshot(scene, snapshot, at);
            }
        });
    }

    /// Draw the new image of the capture at `index`, the live `element`, with its origin
    /// at `at`: from a snapshot while the element does not change.
    fn draw_new_image(
        &self,
        scene: &mut impl PaintScene,
        index: usize,
        element: NodeId,
        at: Affine,
    ) {
        // Whether the kept image is current, and if not, the change count and how many
        // times it has been made.
        let state = self
            .dom
            .with_view_transition_new_image(index, |slot, changes| {
                match slot
                    .as_ref()
                    .and_then(|image| image.downcast_ref::<NewImage>())
                {
                    Some(NewImage::Live) => None,
                    Some(NewImage::Kept(snapshot)) if snapshot.changes == changes => Some(Ok(())),
                    Some(NewImage::Kept(snapshot)) => Some(Err((changes, snapshot.made))),
                    None => Some(Err((changes, 0))),
                }
            });
        let Some(Some(state)) = state else {
            let clip = Rect::new(0.0, 0.0, f64::from(self.width), f64::from(self.height));
            self.paint_alone(scene, element, at, clip);
            return;
        };
        if let Err((changes, made)) = state {
            let image = if made >= MAX_REMAKES {
                NewImage::Live
            } else {
                NewImage::Kept(self.snapshot(element, changes, made + 1))
            };
            let previous = self
                .dom
                .with_view_transition_new_image(index, |slot, _| {
                    slot.replace(Box::new(image) as Box<dyn Any + Send + Sync>)
                })
                .flatten();
            if let Some(NewImage::Kept(previous)) = previous
                .as_ref()
                .and_then(|image| image.downcast_ref::<NewImage>())
                && let Texture::Made(id) = *previous.texture.lock().unwrap()
            {
                self.dom.release_view_transition_texture(id.into_ffi());
            }
        }
        let mut live = false;
        self.dom.with_view_transition_new_image(index, |slot, _| {
            match slot
                .as_ref()
                .and_then(|image| image.downcast_ref::<NewImage>())
            {
                Some(NewImage::Kept(snapshot)) => self.draw_snapshot(scene, snapshot, at),
                _ => live = true,
            }
        });
        if live {
            let clip = Rect::new(0.0, 0.0, f64::from(self.width), f64::from(self.height));
            self.paint_alone(scene, element, at, clip);
        }
    }

    /// While capturing, before the old images exist: record them.
    pub(crate) fn record_view_transition_old_images(&self) {
        let images = self
            .dom
            .view_transition_old_elements()
            .into_iter()
            .map(|(index, element, _)| {
                let snapshot = self.snapshot(element, 0, 0);
                (index, Box::new(snapshot) as Box<dyn Any + Send + Sync>)
            })
            .collect();
        self.dom.set_view_transition_old_images(images);
    }

    /// While the DOM changes: the old state, from its images.
    pub(crate) fn paint_view_transition_old_state(&self, scene: &mut impl PaintScene) {
        let initial = Vec2::new(self.initial_x, self.initial_y);
        for (index, _, bounds) in self.dom.view_transition_old_elements() {
            let at = Affine::translate(initial + Vec2::new(bounds.x, bounds.y) * self.scale);
            self.draw_old_image(scene, index, at);
        }
    }

    /// While animating: the `::view-transition` tree, at the viewport.
    pub(crate) fn paint_view_transition_tree(&self, scene: &mut impl PaintScene, tree: NodeId) {
        if self.dom.get_node(tree).is_none() {
            return;
        }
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
            None => self.draw_old_image(scene, index, at),
            Some(element) => self.draw_new_image(scene, index, element, at),
        }
    }
}
