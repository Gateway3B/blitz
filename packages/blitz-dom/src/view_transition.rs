//! View transitions (<https://drafts.csswg.org/css-view-transitions-1/>):
//! the `::view-transition` pseudo-element tree a same-document transition
//! builds over the page, styled by the page's own rules.

use crate::BaseDocument;
use style::properties::ComputedValues;
use style::selector_parser::PseudoElement;
use style::servo_arc::Arc;
use style::shared_lock::StylesheetGuards;
use style::stylist::RuleInclusion;

use crate::stylo::BlitzNode;

impl BaseDocument {
    /// The computed style of a view transition pseudo-element, which hangs
    /// off the root element: `::view-transition`, or a named group, image
    /// pair, old or new image. A rule for `*` applies to every name.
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
}
