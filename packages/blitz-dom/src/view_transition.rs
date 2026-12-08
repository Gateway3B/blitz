//! View transitions (<https://drafts.csswg.org/css-view-transitions-1/>):
//! same-document transitions, with the `::view-transition` pseudo-element
//! tree styled and animated by the page's own rules.
//!
//! There is no script, so the embedder drives the steps the API's promise
//! callbacks would: [`BaseDocument::start_view_transition`] asks for the old
//! state, which the next style and layout pass captures and the next paint
//! records as images ([`BaseDocument::view_transition_ready_for_update`] then
//! says so); the embedder updates the DOM; and
//! [`BaseDocument::view_transition_update_done`] asks for the new state, which
//! the next pass captures, building the pseudo-element tree over it. The tree
//! is torn down once its animations have finished.
//!
//! The pseudo-elements are anonymous element nodes appended to the root
//! element, each knowing which pseudo-element it is
//! (`SpecialElementData::ViewTransition`), so Stylo styles and animates them
//! like elements and Taffy lays them out. The painter draws old images from
//! the scenes it recorded and new images from the live elements.

use crate::BaseDocument;
use crate::node::SpecialElementData;
use crate::stylo::BlitzNode;
use markup5ever::{LocalName, QualName, ns};
use std::any::Any;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use style::Atom;
use style::properties::ComputedValues;
use style::selector_parser::PseudoElement;
use style::servo_arc::Arc;
use style::shared_lock::StylesheetGuards;
use style::stylesheets::{DocumentStyleSheet, Origin};
use style::stylist::RuleInclusion;
use style_traits::ToCss as _;

use blitz_traits::node_id::NodeId;

/// Where a captured element's border box is, in CSS pixels from the
/// viewport's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTransitionBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Which step a running view transition is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewTransitionPhase {
    /// The old state is being captured: the next paint records its images.
    /// Once it has ([`BaseDocument::view_transition_ready_for_update`]), the
    /// embedder may change the DOM; the painter keeps drawing the old images.
    Capturing,
    /// The pseudo-element tree is over the new state and animating.
    Animating,
}

/// One `view-transition-name` taking part in a transition.
#[derive(Debug)]
pub(crate) struct Capture {
    pub(crate) name: Atom,
    /// The element in the old state, and its box.
    pub(crate) old: Option<(NodeId, ViewTransitionBox)>,
    /// The element in the new state, and its box.
    pub(crate) new: Option<(NodeId, ViewTransitionBox)>,
}

/// A running view transition.
pub(crate) struct ViewTransition {
    pub(crate) phase: ViewTransitionPhase,
    pub(crate) captures: Vec<Capture>,
    /// The old images, by capture, recorded by the painter: opaque here, a
    /// renderer's recorded scene there.
    pub(crate) old_images: Mutex<Vec<Option<Box<dyn Any + Send + Sync>>>>,
    /// Set once the painter has recorded the old images.
    pub(crate) captured: AtomicBool,
    /// What the painter keeps of each new image between frames (a texture of it), by
    /// capture: opaque here.
    pub(crate) new_images: Mutex<Vec<Option<Box<dyn Any + Send + Sync>>>>,
    /// By capture, how many times something in the new element changed: an image made
    /// at an older count is out of date.
    pub(crate) new_changes: Vec<u64>,
    /// The renderer resources the painter made for this transition, freed with it.
    pub(crate) textures: Mutex<Vec<u64>>,
    /// Set by the painter once it has painted the pseudo-element tree.
    pub(crate) tree_painted: AtomicBool,
    /// Whether the tree's animations have been moved to start on the frame after it was
    /// first painted.
    pub(crate) clock_started: bool,
    /// The `::view-transition` node, while animating.
    pub(crate) root_pseudo: Option<NodeId>,
    /// Every node of the pseudo-element tree, while animating.
    pub(crate) pseudo_nodes: Vec<NodeId>,
    /// The generated styles: each group's size, place and keyframes.
    pub(crate) sheet: Option<DocumentStyleSheet>,
    /// Whether a style pass has run since the tree was built, so that its
    /// animations exist to be waited on.
    pub(crate) styled: bool,
    /// The old state is captured after the next style and layout pass.
    pub(crate) old_pending: bool,
    /// The new state is captured, and the tree built, after the next pass.
    pub(crate) new_pending: bool,
}

/// The `view-transition-name` of a styled element, unless it is `none`.
fn transition_name(style: &ComputedValues) -> Option<Atom> {
    let name = style.slow_clone_view_transition_name().to_css_string();
    (name != "none" && !name.is_empty()).then(|| Atom::from(name.as_str()))
}

impl BaseDocument {
    /// The computed style of a view transition pseudo-element, which hangs
    /// off the root element, inheriting from `parent` (by default the root
    /// element). A rule for `*` applies to every name.
    pub fn view_transition_pseudo_style(
        &self,
        pseudo: &PseudoElement,
    ) -> Option<Arc<ComputedValues>> {
        let root = self.try_root_element()?;
        let root_style = root.primary_styles()?.clone();
        let read_guard = self.guard.read();
        let guards = StylesheetGuards::same(&read_guard);
        let matches_name = |selector: &PseudoElement| pseudo.matches(selector);
        self.stylist.lazily_compute_pseudo_element_style(
            &guards,
            BlitzNode(root),
            pseudo,
            RuleInclusion::All,
            &root_style,
            false,
            Some(&matches_name),
        )
    }

    /// The elements with a `view-transition-name`, in tree order, with their
    /// boxes. The root's box is the viewport. `None` if two share a name,
    /// which skips the transition.
    fn named_elements(&self) -> Option<Vec<(Atom, NodeId, ViewTransitionBox)>> {
        let root = self.try_root_element()?.id;
        let scale = self.viewport().scale_f64();
        let (width, height) = self.viewport().window_size;
        let viewport = ViewTransitionBox {
            x: 0.0,
            y: 0.0,
            width: f64::from(width) / scale,
            height: f64::from(height) / scale,
        };
        let mut found: Vec<(Atom, NodeId, ViewTransitionBox)> = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let node = &self.nodes[id];
            let Some(element) = node.element_data() else {
                continue;
            };
            // Not the transition's own tree.
            if matches!(element.special_data, SpecialElementData::ViewTransition(_)) {
                continue;
            }
            let Some(style) = node.primary_styles() else {
                continue;
            };
            if style.get_box().display.is_none() {
                continue;
            }
            if let Some(name) = transition_name(&style) {
                if found.iter().any(|(other, ..)| *other == name) {
                    return None;
                }
                let bounds = if id == root {
                    viewport
                } else {
                    let Some(rect) = self.get_client_bounding_rect(id) else {
                        continue;
                    };
                    ViewTransitionBox {
                        x: rect.x,
                        y: rect.y,
                        width: rect.width,
                        height: rect.height,
                    }
                };
                found.push((name, id, bounds));
            }
            stack.extend(node.children.iter().rev().copied());
        }
        Some(found)
    }

    /// Start a view transition. The next style and layout pass captures the
    /// old state (two elements with one name skip it then), and the next
    /// paint records the captured elements' images; then the DOM can change
    /// ([`Self::view_transition_ready_for_update`]), and
    /// [`Self::view_transition_update_done`] animates to the new state. A
    /// transition already running is skipped first. Returns false, starting
    /// nothing, in a document without a root element.
    pub fn start_view_transition(&mut self) -> bool {
        self.skip_view_transition();
        if self.try_root_element().is_none() {
            return false;
        }
        self.view_transition = Some(ViewTransition {
            phase: ViewTransitionPhase::Capturing,
            captures: Vec::new(),
            old_images: Mutex::new(Vec::new()),
            captured: AtomicBool::new(false),
            new_images: Mutex::new(Vec::new()),
            new_changes: Vec::new(),
            textures: Mutex::new(Vec::new()),
            tree_painted: AtomicBool::new(false),
            clock_started: false,
            root_pseudo: None,
            pseudo_nodes: Vec::new(),
            sheet: None,
            styled: false,
            old_pending: true,
            new_pending: false,
        });
        self.damage_all();
        self.shell_provider.request_redraw();
        true
    }

    /// Capture the old state: the named elements as the last pass laid them
    /// out. Two with one name skip the transition.
    fn capture_old_state(&mut self) {
        let Some(named) = self.named_elements() else {
            self.skip_view_transition();
            return;
        };
        let Some(transition) = &mut self.view_transition else {
            return;
        };
        transition.captures = named
            .into_iter()
            .map(|(name, id, bounds)| Capture {
                name,
                old: Some((id, bounds)),
                new: None,
            })
            .collect();
        *transition.old_images.lock().unwrap() = transition.captures.iter().map(|_| None).collect();
        transition.old_pending = false;
        self.shell_provider.request_redraw();
    }

    /// After a style and layout pass: capture what a transition waits for,
    /// and note that a built tree now has its styles and animations.
    pub(crate) fn view_transition_after_layout(&mut self) {
        let Some(transition) = &mut self.view_transition else {
            return;
        };
        if transition.phase == ViewTransitionPhase::Animating {
            transition.styled = true;
            self.damage_all();
        }
        if self.view_transition.as_ref().is_some_and(|t| t.old_pending) {
            self.capture_old_state();
        }
        if self.view_transition.as_ref().is_some_and(|t| t.new_pending) {
            self.capture_new_state();
        }
    }

    /// Whether the painter should record the old images at this frame.
    pub fn view_transition_needs_old_images(&self) -> bool {
        self.view_transition.as_ref().is_some_and(|transition| {
            transition.phase == ViewTransitionPhase::Capturing
                && !transition.old_pending
                && !transition.captured.load(Ordering::Acquire)
        })
    }

    /// The phase of the running view transition, if there is one.
    pub fn view_transition_phase(&self) -> Option<ViewTransitionPhase> {
        self.view_transition
            .as_ref()
            .map(|transition| transition.phase)
    }

    /// Whether the old state's images have been recorded, so the DOM may now
    /// change for the new state.
    pub fn view_transition_ready_for_update(&self) -> bool {
        self.view_transition
            .as_ref()
            .is_some_and(|transition| transition.captured.load(Ordering::Acquire))
    }

    /// The elements whose old images the painter records, by capture index,
    /// with their boxes.
    pub fn view_transition_old_elements(&self) -> Vec<(usize, NodeId, ViewTransitionBox)> {
        let Some(transition) = &self.view_transition else {
            return Vec::new();
        };
        transition
            .captures
            .iter()
            .enumerate()
            .filter_map(|(index, capture)| capture.old.map(|(id, bounds)| (index, id, bounds)))
            .collect()
    }

    /// Store the painter's recordings of the old images, by capture index.
    pub fn set_view_transition_old_images(&self, images: Vec<(usize, Box<dyn Any + Send + Sync>)>) {
        let Some(transition) = &self.view_transition else {
            return;
        };
        let mut stored = transition.old_images.lock().unwrap();
        for (index, image) in images {
            if let Some(slot) = stored.get_mut(index) {
                *slot = Some(image);
            }
        }
        transition.captured.store(true, Ordering::Release);
        self.shell_provider.request_redraw();
    }

    /// Keep the new image of the capture at `index` between frames, or take it out:
    /// `keep` gets the slot, and the count of changes in the new element.
    pub fn with_view_transition_new_image<R>(
        &self,
        index: usize,
        keep: impl FnOnce(&mut Option<Box<dyn Any + Send + Sync>>, u64) -> R,
    ) -> Option<R> {
        let transition = self.view_transition.as_ref()?;
        let changes = *transition.new_changes.get(index)?;
        let mut images = transition.new_images.lock().unwrap();
        Some(keep(images.get_mut(index)?, changes))
    }

    /// Note a renderer resource made for the running transition's images, to be freed
    /// when it ends.
    pub fn keep_view_transition_texture(&self, id: u64) {
        match &self.view_transition {
            Some(transition) => transition.textures.lock().unwrap().push(id),
            None => self.released_textures.lock().unwrap().push(id),
        }
    }

    /// A resource [`Self::keep_view_transition_texture`] noted is no longer drawn.
    pub fn release_view_transition_texture(&self, id: u64) {
        if let Some(transition) = &self.view_transition {
            transition
                .textures
                .lock()
                .unwrap()
                .retain(|&kept| kept != id);
        }
        self.released_textures.lock().unwrap().push(id);
    }

    /// The renderer resources view transitions no longer draw, for the shell to free
    /// (`anyrender::ResourceId::from_ffi`).
    pub fn take_released_textures(&mut self) -> Vec<u64> {
        std::mem::take(self.released_textures.get_mut().unwrap())
    }

    /// `node` changed: if it is inside an element the running transition draws live, that
    /// element's kept image is out of date. The transition's own pseudo-elements change
    /// every frame and are not inside any.
    pub(crate) fn note_view_transition_change(&mut self, node: NodeId) {
        let Some(transition) = &mut self.view_transition else {
            return;
        };
        if transition.phase != ViewTransitionPhase::Animating {
            return;
        }
        let mut current = Some(node);
        while let Some(id) = current {
            if transition.pseudo_nodes.contains(&id) {
                return;
            }
            if let Some(index) = transition
                .captures
                .iter()
                .position(|capture| capture.new.is_some_and(|(new, _)| new == id))
            {
                if let Some(changes) = transition.new_changes.get_mut(index) {
                    *changes += 1;
                }
                return;
            }
            current = self.nodes.get(id).and_then(|node| node.parent);
        }
    }

    /// Run `paint` on the old image of the capture at `index`, if recorded.
    pub fn with_view_transition_old_image(&self, index: usize, paint: impl FnOnce(&dyn Any)) {
        if let Some(transition) = &self.view_transition {
            let images = transition.old_images.lock().unwrap();
            if let Some(Some(image)) = images.get(index) {
                paint(image.as_ref());
            }
        }
    }
}

/// `translate(x, y)` for a box's place.
fn place(bounds: ViewTransitionBox) -> String {
    format!("translate({}px, {}px)", bounds.x, bounds.y)
}

/// A name as a CSS identifier.
fn ident(name: &Atom) -> String {
    let mut out = String::new();
    cssparser::serialize_identifier(name, &mut out).unwrap();
    out
}

/// The generated styles: each group's size and place in the new state, its
/// keyframes from the old one, and each image's aspect ratio (the images
/// are as wide as their group, and as tall as their captured box's ratio).
fn generated_css(captures: &[Capture]) -> String {
    let mut css = String::new();
    for capture in captures {
        let name = ident(&capture.name);
        let Some(end) = capture.new.or(capture.old).map(|(_, bounds)| bounds) else {
            continue;
        };
        css.push_str(&format!(
            ":root::view-transition-group({name}) {{ width: {}px; height: {}px; transform: {}; }}\n",
            end.width,
            end.height,
            place(end),
        ));
        if let (Some((_, from)), Some(_)) = (capture.old, capture.new) {
            let keyframes = format!("-ua-view-transition-group-anim-{name}");
            css.push_str(&format!(
                "@keyframes {keyframes} {{ from {{ width: {}px; height: {}px; transform: {}; }} }}\n\
                 :root::view-transition-group({name}) {{ animation-name: {keyframes}; }}\n",
                from.width,
                from.height,
                place(from),
            ));
        }
        for (part, bounds) in [("old", capture.old), ("new", capture.new)] {
            if let Some((_, bounds)) = bounds
                && bounds.width > 0.0
                && bounds.height > 0.0
            {
                css.push_str(&format!(
                    ":root::view-transition-{part}({name}) {{ aspect-ratio: {} / {}; }}\n",
                    bounds.width, bounds.height,
                ));
            }
        }
    }
    css
}

impl BaseDocument {
    /// The DOM now shows the new state: it is captured after the next style
    /// and layout pass, and the transition animates to it.
    pub fn view_transition_update_done(&mut self) {
        if let Some(transition) = &mut self.view_transition
            && transition.phase == ViewTransitionPhase::Capturing
        {
            transition.new_pending = true;
            self.shell_provider.request_redraw();
        }
    }

    /// Capture the new state and build the pseudo-element tree over it.
    fn capture_new_state(&mut self) {
        let Some(mut transition) = self.view_transition.take() else {
            return;
        };
        transition.new_pending = false;
        let Some(named) = self.named_elements() else {
            // Two new elements share a name: skip, showing the new state.
            self.view_transition = Some(transition);
            self.skip_view_transition();
            return;
        };
        for (name, id, bounds) in named {
            match transition
                .captures
                .iter_mut()
                .find(|capture| capture.name == name)
            {
                Some(capture) => capture.new = Some((id, bounds)),
                None => transition.captures.push(Capture {
                    name,
                    old: None,
                    new: Some((id, bounds)),
                }),
            }
        }
        transition
            .old_images
            .lock()
            .unwrap()
            .resize_with(transition.captures.len(), || None);
        transition
            .new_images
            .lock()
            .unwrap()
            .resize_with(transition.captures.len(), || None);
        transition.new_changes = vec![0; transition.captures.len()];

        let Some(root) = self.try_root_element().map(|root| root.id) else {
            return;
        };
        let element = |document: &mut BaseDocument, pseudo: PseudoElement| {
            let name = QualName::new(None, ns!(html), LocalName::from("view-transition"));
            let id = document.mutate().create_element(name, Vec::new());
            if let Some(element) = document.nodes[id].element_data_mut() {
                element.special_data = SpecialElementData::ViewTransition(pseudo);
            }
            id
        };
        let tree = element(self, PseudoElement::ViewTransition);
        let mut nodes = vec![tree];
        for capture in &transition.captures {
            let name = capture.name.clone();
            let group = element(self, PseudoElement::ViewTransitionGroup(name.clone()));
            let pair = element(self, PseudoElement::ViewTransitionImagePair(name.clone()));
            let mut images = Vec::new();
            if capture.old.is_some() {
                images.push(element(
                    self,
                    PseudoElement::ViewTransitionOld(name.clone()),
                ));
            }
            if capture.new.is_some() {
                images.push(element(self, PseudoElement::ViewTransitionNew(name)));
            }
            let mut mutator = self.mutate();
            mutator.append_children(pair, &images);
            mutator.append_children(group, &[pair]);
            mutator.append_children(tree, &[group]);
            drop(mutator);
            nodes.extend([group, pair]);
            nodes.extend(images);
        }
        self.mutate().append_children(root, &[tree]);

        let sheet = self.make_stylesheet(generated_css(&transition.captures), Origin::UserAgent);
        self.stylist
            .append_stylesheet(sheet.clone(), &self.guard.read());
        self.stylesheet_generation += 1;

        transition.phase = ViewTransitionPhase::Animating;
        transition.tree_painted.store(false, Ordering::Release);
        transition.clock_started = false;
        transition.root_pseudo = Some(tree);
        transition.pseudo_nodes = nodes;
        transition.sheet = Some(sheet);
        transition.styled = false;
        self.view_transition = Some(transition);
        self.damage_all();
        self.shell_provider.request_redraw();
    }

    /// End the running view transition at once, showing the current state.
    pub fn skip_view_transition(&mut self) {
        let Some(transition) = self.view_transition.take() else {
            return;
        };
        self.released_textures
            .lock()
            .unwrap()
            .append(&mut transition.textures.lock().unwrap());
        if let Some(tree) = transition.root_pseudo {
            self.mutate().remove_and_drop_node(tree);
        }
        if let Some(sheet) = transition.sheet {
            self.stylist.remove_stylesheet(sheet, &self.guard.read());
            self.stylesheet_generation += 1;
        }
        self.damage_all();
        self.shell_provider.request_redraw();
    }

    /// The painter has painted the pseudo-element tree.
    pub fn note_view_transition_painted(&self) {
        if let Some(transition) = &self.view_transition
            && transition.phase == ViewTransitionPhase::Animating
            && !transition.tree_painted.swap(true, Ordering::AcqRel)
        {
            self.shell_provider.request_redraw();
        }
    }

    /// Before a style pass: once the tree has been painted, start its animations now,
    /// on the frame after that first paint, as a browser starts a view transition's
    /// animations once its first frame is ready. Their clock began at the style pass
    /// that made them, before the first paint of the new page, which on a slow device
    /// took longer than the whole animation: it then ran unseen and the frame shown
    /// landed mid fade, with neither page on screen.
    pub(crate) fn start_view_transition_clock(&mut self, now: f64) {
        let Some(transition) = &mut self.view_transition else {
            return;
        };
        if transition.phase != ViewTransitionPhase::Animating
            || transition.clock_started
            || !transition.styled
            || !transition.tree_painted.load(Ordering::Acquire)
        {
            return;
        }
        transition.clock_started = true;
        let mut sets = self.animations.sets.write();
        let mut animations: Vec<_> = sets
            .iter_mut()
            .filter(|(key, _)| {
                self.nodes
                    .id_of_opaque(key.node)
                    .is_some_and(|id| transition.pseudo_nodes.contains(&id))
            })
            .flat_map(|(_, set)| set.animations.iter_mut())
            .collect();
        let Some(created) = animations
            .iter()
            .map(|animation| animation.started_at)
            .min_by(f64::total_cmp)
        else {
            return;
        };
        let shift = (now - created).max(0.0);
        for animation in &mut animations {
            animation.started_at += shift;
        }
    }

    /// Before a style pass: end an animating transition once none of its
    /// pseudo-elements' animations is still running.
    pub(crate) fn end_finished_view_transition(&mut self) {
        let Some(transition) = &self.view_transition else {
            return;
        };
        if transition.phase != ViewTransitionPhase::Animating || !transition.styled {
            return;
        }
        let running = {
            let sets = self.animations.sets.read();
            sets.iter().any(|(key, set)| {
                self.nodes
                    .id_of_opaque(key.node)
                    .is_some_and(|id| transition.pseudo_nodes.contains(&id))
                    && set.animations.iter().any(|animation| {
                        !matches!(
                            animation.state,
                            style::animation::AnimationState::Finished
                                | style::animation::AnimationState::Canceled
                        )
                    })
            })
        };
        if !running {
            self.skip_view_transition();
        }
    }

    /// The `::view-transition` node of an animating transition.
    pub fn view_transition_tree(&self) -> Option<NodeId> {
        self.view_transition.as_ref()?.root_pseudo
    }

    /// The `::view-transition` node, once a pass has styled and laid it out
    /// so that it can be painted.
    pub fn view_transition_tree_ready(&self) -> Option<NodeId> {
        let transition = self.view_transition.as_ref()?;
        transition
            .styled
            .then_some(transition.root_pseudo)
            .flatten()
    }

    /// Whether `node` is a captured element of the running transition: an
    /// old element while capturing, a new one while animating. A captured
    /// element is painted only as its own image, not inside another's.
    pub fn is_view_transition_capture(&self, node: NodeId) -> bool {
        self.view_transition.as_ref().is_some_and(|transition| {
            transition.captures.iter().any(|capture| {
                let element = match transition.phase {
                    ViewTransitionPhase::Capturing => capture.old,
                    ViewTransitionPhase::Animating => capture.new,
                };
                element.is_some_and(|(id, _)| id == node)
            })
        })
    }

    /// For an old or new image node: its capture index, the element whose
    /// live rendering a new image shows, and the captured box.
    pub fn view_transition_image(
        &self,
        node: NodeId,
    ) -> Option<(usize, Option<NodeId>, ViewTransitionBox)> {
        let transition = self.view_transition.as_ref()?;
        let SpecialElementData::ViewTransition(pseudo) =
            &self.nodes[node].element_data()?.special_data
        else {
            return None;
        };
        let (name, old) = match pseudo {
            PseudoElement::ViewTransitionOld(name) => (name, true),
            PseudoElement::ViewTransitionNew(name) => (name, false),
            _ => return None,
        };
        let index = transition
            .captures
            .iter()
            .position(|capture| capture.name == *name)?;
        let capture = &transition.captures[index];
        if old {
            capture.old.map(|(_, bounds)| (index, None, bounds))
        } else {
            capture.new.map(|(id, bounds)| (index, Some(id), bounds))
        }
    }
}
