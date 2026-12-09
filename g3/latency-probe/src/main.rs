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
        let mut rows: Vec<String> = (0..300)
            .map(|i| format!("Row {i}, version {flips}"))
            .collect();
        if flips % 2 == 1 {
            rows.reverse();
        }
        rows
    });

    rsx! {
        document::Style { {STYLE} }
        AudioCheck {}
        VideoCheck {}
        button { class: "count", onclick: move |_| count += 1, "Tapped {count}" }
        button { class: "rows", onclick: move |_| flips += 1, "Rows, version {flips}" }
        for row in rows.read().iter() {
            div { class: "row", "{row}" }
        }
    }
}

/// With `media`: a second of tone that plays by itself, and the events it fired.
#[cfg(feature = "media")]
#[component]
fn AudioCheck() -> Element {
    let mut seen = use_signal(Vec::<String>::new);
    let src = use_hook(tone_data_url);
    let mut record = move |name: &str| {
        println!("media-probe: {name}");
        seen.write().push(name.to_string());
    };
    rsx! {
        audio {
            src,
            autoplay: true,
            // Plays through the output at volume 0: the events and the output's path,
            // without a sound in the room
            muted: true,
            onloadedmetadata: move |_| record("loadedmetadata"),
            onplay: move |_| record("play"),
            onplaying: move |_| record("playing"),
            ontimeupdate: move |_| record("timeupdate"),
            onended: move |_| record("ended"),
            onerror: move |_| record("error"),
        }
        div { class: "row", "audio: {seen.read().join(\" \")}" }
    }
}

#[cfg(not(feature = "media"))]
#[component]
fn AudioCheck() -> Element {
    rsx! {}
}

/// With `video`: a looping clip that plays by itself, and how many position
/// reports it has sent (about five a second while it plays).
#[cfg(feature = "video")]
#[component]
fn VideoCheck() -> Element {
    let mut updates = use_signal(|| 0);
    let src = use_hook(|| format!("data:video/mp4;base64,{}", base64(CLIP)));
    rsx! {
        video {
            src,
            autoplay: true,
            r#loop: true,
            muted: true,
            style: "display: block; width: 100%; background: black;",
            onloadedmetadata: move |_| println!("video-probe: loadedmetadata"),
            onplaying: move |_| println!("video-probe: playing"),
            ontimeupdate: move |_| updates += 1,
            onerror: move |_| println!("video-probe: error"),
        }
        div { class: "row", "video: {updates} time updates" }
    }
}

#[cfg(feature = "video")]
const CLIP: &[u8] = include_bytes!("../assets/clip.mp4");

#[cfg(not(feature = "video"))]
#[component]
fn VideoCheck() -> Element {
    rsx! {}
}

/// A second of a quiet 440 Hz tone as a WAV `data:` URL
#[cfg(feature = "media")]
fn tone_data_url() -> String {
    let rate = 8000u32;
    let mut wav = Vec::new();
    let samples = rate;
    let data_len = samples * 2;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for value in [16u32] {
        wav.extend_from_slice(&value.to_le_bytes());
    }
    for value in [1u16, 1] {
        wav.extend_from_slice(&value.to_le_bytes());
    }
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    for value in [2u16, 16] {
        wav.extend_from_slice(&value.to_le_bytes());
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..samples {
        let t = f64::from(i) / f64::from(rate);
        let sample = ((t * 440.0 * std::f64::consts::TAU).sin() * 2000.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    format!("data:audio/wav;base64,{}", base64(&wav))
}

#[cfg(feature = "media")]
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(TABLE[(n >> shift) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
