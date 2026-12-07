//! A text field taking focus tells the shell what it is for, so that the
//! on-screen keyboard suits it: its `inputmode`, or else its `type`, as
//! browsers choose. A password stays a password whatever its mode says.

use blitz_dom::{DocumentConfig, NodeId};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, ShellProvider, TextInputKind, Viewport};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct RecordingShell {
    kinds: Mutex<Vec<TextInputKind>>,
}
impl ShellProvider for RecordingShell {
    fn set_text_input_kind(&self, kind: TextInputKind) {
        self.kinds.lock().unwrap().push(kind);
    }
}

#[test]
fn a_focused_field_reports_the_keyboard_it_wants() {
    let shell = Arc::new(RecordingShell::default());
    let mut doc = HtmlDocument::from_html(
        r#"<html><body>
            <input id=text>
            <input id=email type=email>
            <input id=number type=number>
            <input id=tel type=tel>
            <input id=url type=url>
            <input id=search type=search>
            <input id=password type=password inputmode=numeric>
            <input id=pin inputmode=numeric>
            <input id=none inputmode=none>
            <textarea id=notes></textarea>
        </body></html>"#,
        DocumentConfig {
            viewport: Some(Viewport::new(400, 600, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            shell_provider: Some(shell.clone() as _),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    let expected = [
        ("#text", TextInputKind::Text),
        ("#email", TextInputKind::Email),
        ("#number", TextInputKind::Decimal),
        ("#tel", TextInputKind::Tel),
        ("#url", TextInputKind::Url),
        ("#search", TextInputKind::Search),
        ("#password", TextInputKind::Password),
        ("#pin", TextInputKind::Numeric),
        ("#none", TextInputKind::None),
        ("#notes", TextInputKind::Multiline),
    ];
    for (selector, kind) in expected {
        let node: NodeId = doc.query_selector(selector).unwrap().unwrap();
        doc.set_focus_to(node);
        assert_eq!(
            shell.kinds.lock().unwrap().last(),
            Some(&kind),
            "{selector}"
        );
    }
}
