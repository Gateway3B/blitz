//! The Stylo preferences Blitz enables.

use std::sync::Once;

pub(crate) fn init_stylo_prefs() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        style_config::set_pref!("layout.css.flexbox-balance.enabled", true);
        style_config::set_pref!("layout.css.background-clip.text.enabled", true);
        style_config::set_pref!("layout.css.webkit-text-fill-color.enabled", true);
        style_config::set_pref!("layout.css.columns.enabled", true);
        style_config::set_pref!("layout.css.container-queries.enabled", true);
        style_config::set_pref!("layout.css.basic-shape-shape.enabled", true);
        style_config::set_pref!("layout.css.tree-counting-functions.enabled", true);
        style_config::set_pref!("layout.css.progress-function.enabled", true);
        style_config::set_pref!("layout.css.has-selector.enabled", true);
        style_config::set_pref!("layout.css.nth-child-of.enabled", true);
        style_config::set_pref!("layout.css.font-variations.enabled", true);
        style_config::set_pref!("layout.css.text-indent-keywords.enabled", true);
        style_config::set_pref!("layout.css.word-break.break-word.enabled", true);
        style_config::set_pref!("layout.css.svg-properties.enabled", true);
        // `fill-box`, `view-box` and `border-box` (Servo builds of Stylo do
        // not parse `content-box` or `stroke-box`).
        style_config::set_pref!("layout.css.transform-box.enabled", true);
        // `view-transition-name` and the `::view-transition*` pseudo-elements.
        style_config::set_pref!("layout.css.view-transitions.enabled", true);
        // `display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: N`
        style_config::set_pref!("layout.css.display-webkit-box.enabled", true);
        style_config::set_pref!("layout.css.webkit-line-clamp.enabled", true);
        // The unprefixed longhand that `-webkit-line-clamp` sets. Without it, `line-clamp`
        // in a stylesheet is dropped and a `-webkit-box` lays out as a legacy flexbox.
        style_config::set_pref!("layout.css.line-clamp.enabled", true);
        // `@property`: registered custom properties with an initial value. Tailwind v4
        // gives every `--tw-*` variable its initial value this way, and without it the
        // utilities combining them (shadows, rings, transforms) compute to nothing.
        style_config::set_pref!("layout.css.properties-and-values.enabled", true);
        // `@scope`
        style_config::set_pref!("layout.css.at-scope.enabled", true);
        // `font-family: system-ui`, first in Tailwind's font stack.
        style_config::set_pref!("layout.css.system-ui.enabled", true);
        // Values computed by Stylo alone.
        style_config::set_pref!("layout.css.alpha-color-function.enabled", true);
        style_config::set_pref!("layout.css.color-mix-multi-color.enabled", true);
        style_config::set_pref!("layout.css.custom-media.enabled", true);
        style_config::set_pref!("layout.css.revert-rule.enabled", true);
        // Parsed so that they cascade as in browsers; laid out as their initial value.
        style_config::set_pref!("layout.css.hyphens.enabled", true);
        style_config::set_pref!("layout.css.font-synthesis.enabled", true);
        style_config::set_pref!("layout.css.text-wrap-style.balance.enabled", true);
        style_config::set_pref!("layout.css.text-wrap-style.pretty.enabled", true);
        #[cfg(feature = "writing-mode")]
        {
            style_config::set_pref!("layout.css.writing-mode.enabled", true);
            style_config::set_pref!("layout.css.writing-mode.sideways.enabled", true);
        }

        // Properties that were previously enabled by the `layout.unimplemented` pref
        style_config::set_pref!("layout.css.appearance.enabled", true);
        style_config::set_pref!("layout.css.backdrop-filter.enabled", true);
        style_config::set_pref!("layout.css.contain.enabled", true);
        style_config::set_pref!("layout.css.content.alt-text.enabled", true);
        style_config::set_pref!("layout.css.corner-shape.enabled", true);
        style_config::set_pref!("layout.css.counters.enabled", true);
        style_config::set_pref!("layout.css.font-size-adjust.enabled", true);
        style_config::set_pref!("layout.css.forced-color-adjust.enabled", true);
        style_config::set_pref!("layout.css.masking.enabled", true);
        style_config::set_pref!("layout.css.math-properties.enabled", true);
        style_config::set_pref!("layout.css.motion-path.enabled", true);
        style_config::set_pref!("layout.css.overscroll-behavior.enabled", true);
        style_config::set_pref!("layout.css.scroll-driven-animations.enabled", true);
        style_config::set_pref!("layout.css.scroll-behavior.enabled", true);
        style_config::set_pref!("layout.css.scrollbar-styling.enabled", true);
        style_config::set_pref!("layout.css.text-decoration-inset.enabled", true);
        style_config::set_pref!("layout.css.text-overflow.enabled", true);
        style_config::set_pref!("layout.css.text-underline-position.enabled", true);
        style_config::set_pref!("layout.css.view-transitions.enabled", true);
        style_config::set_pref!("layout.css.writing-mode.text-orientation.enabled", true);
        style_config::set_pref!("layout.css.zoom.enabled", true);
        style_config::set_pref!("layout.threads", -1);
    });
}
