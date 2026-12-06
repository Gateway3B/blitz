//! `BaseDocument::click`, the script-free `HTMLElement.click()`.

use blitz_test_harness::Harness;

#[test]
fn click_runs_the_default_action_of_the_element() {
    let mut page = Harness::from_html(
        r#"<!DOCTYPE html><html><body>
            <input id="box" type="checkbox">
            <input id="off" type="checkbox" disabled>
            <button id="show" popovertarget="tip">Show</button>
            <div id="tip" popover>Tip</div>
        </body></html>"#,
    );
    let checked = |page: &Harness<_>, selector: &str| {
        let node = page.node(selector);
        page.base()
            .get_node(node)
            .and_then(|node| node.element_data())
            .and_then(|element| element.checkbox_input_checked())
    };

    let checkbox = page.node("#box");
    assert!(page.base_mut().click(checkbox));
    // Queued: it happens when events are next dispatched.
    assert_eq!(checked(&page, "#box"), Some(false));
    page.pump();
    assert_eq!(checked(&page, "#box"), Some(true));

    // A button's activation behaviour runs too.
    let (show, tip) = (page.node("#show"), page.node("#tip"));
    assert!(page.base_mut().click(show));
    page.pump();
    assert!(page.base().is_popover_open(tip));

    // A disabled control is not clicked.
    let off = page.node("#off");
    assert!(!page.base_mut().click(off));
    page.pump();
    assert_eq!(checked(&page, "#off"), Some(false));
}
