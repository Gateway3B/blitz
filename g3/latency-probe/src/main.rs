//! Two buttons on a still screen. Each click runs a Rust handler that changes
//! what is shown: the first a counter (the smallest change), the second the
//! order and text of 300 rows (a large one). Nothing animates and nothing has
//! a pressed style, so every frame the app presents after a tap is its answer.

use dioxus::prelude::*;

const STYLE: &str = "
    html, body { margin: 0; background: #10202a; color: #f0f4f8; font-family: sans-serif; }
    * { -webkit-tap-highlight-color: transparent; }
    button { display: block; width: 100%; height: 160px; margin: 0 0 12px; border: none;
             border-radius: 0; font-size: 40px; color: #ffffff; outline: none; }
    .count { background: #2a5a7a; }
    .rows { background: #5a3a7a; }
    .row { height: 22px; font-size: 16px; padding: 0 12px; }
";

fn main() {
    #[cfg(feature = "native")]
    dioxus_native::launch_cfg(App, vec![], vec![Box::new(dioxus_native::Config::new())]);
    #[cfg(not(feature = "native"))]
    dioxus::launch(App);
}

#[cfg(all(feature = "native", target_os = "android"))]
#[unsafe(no_mangle)]
pub fn android_main(android_app: dioxus_native::AndroidApp) {
    dioxus_native::set_android_app(android_app);
    main();
}

#[component]
fn App() -> Element {
    let mut count = use_signal(|| 0);
    let mut flips = use_signal(|| 0);
    let rows = use_memo(move || {
        let flips = flips();
        let mut rows: Vec<String> = (0..300).map(|i| format!("Row {i}, version {flips}")).collect();
        if flips % 2 == 1 {
            rows.reverse();
        }
        rows
    });

    rsx! {
        document::Style { {STYLE} }
        button { class: "count", onclick: move |_| count += 1, "Tapped {count}" }
        button { class: "rows", onclick: move |_| flips += 1, "Rows, version {flips}" }
        for row in rows.read().iter() {
            div { class: "row", "{row}" }
        }
    }
}
