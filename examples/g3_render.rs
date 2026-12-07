//! Renders HTML files to PNGs of exactly the viewport, for comparing Blitz
//! with a browser page by page (`g3/tools/parity.mjs`).
//!
//! ```sh
//! cargo run --release --example g3_render -- \
//!     --width 390 --height 844 --scale 2 --out out/ a.html b.html
//! ```
//!
//! Each `<name>.html` becomes `<out>/<name>.png`, `width * scale` pixels wide
//! and `height * scale` tall. `--dark` renders with the dark colour scheme.
//! `--time <seconds>` resolves the document at that time, so CSS animations
//! and transitions can be sampled part-way (default 0). `--rects` also writes
//! `<out>/<name>.rects.json`: one `[depth, tag, id, class, x, y, width,
//! height, font-size]` per element in document order, the border box relative
//! to the viewport, to compare with `getBoundingClientRect()` in a browser.
//! Inline `<svg>` is rendered natively from the DOM (so CSS applies to its
//! shapes); `--usvg` renders it as a static image instead.

use anyrender::{AntiAliasing, PaintScene as _, render_to_buffer};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BaseDocument, DocumentConfig, local_name, util::Color};
use blitz_html::HtmlDocument;
use blitz_net::Provider;
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};
use peniko::Fill;
use peniko::kurbo::Rect;
use std::{fs::File, path::PathBuf, sync::Arc, time::Instant};
use url::Url;

struct Options {
    width: u32,
    height: u32,
    scale: f32,
    time: f64,
    color_scheme: ColorScheme,
    rects: bool,
    usvg: bool,
    out: PathBuf,
    files: Vec<PathBuf>,
}

fn parse_args() -> Options {
    let mut options = Options {
        width: 1200,
        height: 800,
        scale: 2.0,
        time: 0.0,
        color_scheme: ColorScheme::Light,
        rects: false,
        usvg: false,
        out: PathBuf::from("."),
        files: Vec::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .unwrap_or_else(|| panic!("{name} needs a value"))
        };
        match arg.as_str() {
            "--width" => options.width = value("--width").parse().expect("--width"),
            "--height" => options.height = value("--height").parse().expect("--height"),
            "--scale" => options.scale = value("--scale").parse().expect("--scale"),
            "--time" => options.time = value("--time").parse().expect("--time"),
            "--out" => options.out = value("--out").into(),
            "--dark" => options.color_scheme = ColorScheme::Dark,
            "--rects" => options.rects = true,
            "--usvg" => options.usvg = true,
            _ => options.files.push(arg.into()),
        }
    }
    options
}

#[tokio::main]
async fn main() {
    let options = parse_args();
    std::fs::create_dir_all(&options.out).expect("create the output directory");
    let render_width = (options.width as f32 * options.scale) as u32;
    let render_height = (options.height as f32 * options.scale) as u32;

    for file in &options.files {
        let started = Instant::now();
        let path =
            std::fs::canonicalize(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let html = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        let base_url = Url::from_file_path(&path).expect("a file URL").to_string();

        let net = Arc::new(Provider::new(None));
        let mut document = HtmlDocument::from_html(
            &html,
            DocumentConfig {
                base_url: Some(base_url),
                net_provider: Some(Arc::clone(&net) as _),
                viewport: Some(Viewport::new(
                    render_width,
                    render_height,
                    options.scale,
                    options.color_scheme,
                )),
                native_svg: Some(!options.usvg),
                ..Default::default()
            },
        );
        loop {
            document.resolve(0.0);
            if net.is_empty() {
                break;
            }
        }
        document.as_mut().resolve(options.time);

        let buffer = render_to_buffer::<VelloCpuImageRenderer, _>(
            |scene| {
                scene.fill(
                    Fill::NonZero,
                    Default::default(),
                    Color::WHITE,
                    Default::default(),
                    &Rect::new(0.0, 0.0, render_width as f64, render_height as f64),
                    AntiAliasing::Enabled,
                );
                paint_scene(
                    scene,
                    document.as_mut(),
                    options.scale as f64,
                    render_width,
                    render_height,
                    0,
                    0,
                );
            },
            render_width,
            render_height,
        );

        let stem = path.file_stem().expect("a file name").to_string_lossy();
        if options.rects {
            let json = element_rects(document.as_ref());
            std::fs::write(options.out.join(format!("{stem}.rects.json")), json)
                .expect("write the rects");
        }
        let out_path = options.out.join(format!("{stem}.png"));
        let mut encoder = png::Encoder::new(
            File::create(&out_path).expect("create the PNG"),
            render_width,
            render_height,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&buffer).unwrap();
        writer.finish().unwrap();
        println!(
            "{} ({} ms)",
            out_path.display(),
            started.elapsed().as_millis()
        );
    }
}

/// Every element's border box as a JSON array, in document order.
fn element_rects(doc: &BaseDocument) -> String {
    fn quote(text: &str) -> String {
        let mut out = String::from("\"");
        for c in text.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                c if c.is_control() => out.push(' '),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    let mut rows = Vec::new();
    doc.visit(|node_id, node| {
        let Some(element) = node.element_data() else {
            return;
        };
        let mut depth = 0;
        let mut ancestor = node.parent;
        while let Some(id) = ancestor {
            let parent = doc.get_node(id).unwrap();
            depth += parent.element_data().is_some() as usize;
            ancestor = parent.parent;
        }
        let rect = doc.get_client_bounding_rect(node_id);
        let (x, y, width, height) =
            rect.map_or((0.0, 0.0, 0.0, 0.0), |r| (r.x, r.y, r.width, r.height));
        let font_size = node.primary_styles().map_or(0.0, |styles| {
            styles.slow_clone_font_size().computed_size().px()
        });
        rows.push(format!(
            "[{depth},{},{},{},{x:.2},{y:.2},{width:.2},{height:.2},{font_size:.2}]",
            quote(&element.name.local),
            quote(element.id.as_deref().unwrap_or("")),
            quote(element.attr(local_name!("class")).unwrap_or("")),
        ));
    });
    format!(
        "[
{}
]
",
        rows.join(
            ",
"
        )
    )
}
