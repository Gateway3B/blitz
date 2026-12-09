//! A `<video>` shows its poster until it is played or sought, then the media
//! provider's current frame, as its image: sized like an `<img>` with that
//! picture, and swapped when the provider has a new one.

use std::sync::{Arc, Mutex};

use blitz_dom::{LocalName, QualName, ns};
use blitz_html::HtmlDocument;
use blitz_test_harness::{Harness, HarnessOptions};
use blitz_traits::media::{MediaId, MediaPosition, MediaProvider, MediaTick, VideoFrame};
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};

/// A 1x1 opaque white PNG.
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9, 251, 3,
    253, 251, 94, 107, 43, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// Serves `*.png` as the PNG and `*.mp4` as a clip, when flushed.
#[derive(Default)]
struct Net(Mutex<Vec<(String, Box<dyn NetHandler>)>>);

impl Net {
    fn flush(&self) {
        for (url, handler) in std::mem::take(&mut *self.0.lock().unwrap()) {
            if url.ends_with(".png") {
                handler.bytes(url, PNG.to_vec().into());
            } else if url.ends_with(".mp4") {
                handler.bytes(url, b"clip".to_vec().into());
            } else {
                handler.error(url, "404".into());
            }
        }
    }
}

impl NetProvider for Net {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        self.0
            .lock()
            .unwrap()
            .push((request.url.to_string(), handler));
    }
}

/// A clip whose picture the test sets: one solid colour, `width` by `height`.
#[derive(Default)]
struct Media {
    frame: Mutex<Option<VideoFrame>>,
}

impl Media {
    fn show(&self, serial: u64, width: u32, height: u32, rgba: [u8; 4]) {
        let pixels = rgba.repeat((width * height) as usize);
        *self.frame.lock().unwrap() = Some(VideoFrame {
            serial,
            width,
            height,
            rgba: Arc::new(pixels),
        });
    }
}

impl MediaProvider for Media {
    fn load(&self, _id: MediaId, _bytes: Bytes, _tick: MediaTick) -> Result<Option<f64>, String> {
        Ok(Some(2.0))
    }
    fn play(&self, _id: MediaId) {}
    fn pause(&self, _id: MediaId) {}
    fn seek(&self, _id: MediaId, _seconds: f64) {}
    fn set_volume(&self, _id: MediaId, _volume: f32) {}
    fn position(&self, _id: MediaId) -> Option<MediaPosition> {
        Some(MediaPosition::default())
    }
    fn unload(&self, _id: MediaId) {}
    fn video_frame(&self, _id: MediaId) -> Option<VideoFrame> {
        self.frame.lock().unwrap().clone()
    }
}

fn load(body: &str) -> (Harness<HtmlDocument>, Arc<Net>, Arc<Media>) {
    let net = Arc::new(Net::default());
    let media = Arc::new(Media::default());
    let html = format!("<html><body style='margin:0'>{body}</body></html>");
    let options = HarnessOptions {
        base_url: Some("http://example.com/".to_string()),
        net_provider: Some(net.clone()),
        ..Default::default()
    };
    let mut harness = Harness::from_html_with(&html, options);
    harness.base_mut().set_media_provider(media.clone());
    (harness, net, media)
}

/// The size and first pixel of the picture the video shows, after a resolve
fn shown(harness: &mut Harness<HtmlDocument>) -> Option<(u32, u32, [u8; 4])> {
    harness.base_mut().resolve(0.0);
    let video = harness.node("video");
    let doc = harness.base();
    let image = doc.get_node(video)?.element_data()?.raster_image_data()?;
    let first = image.data.data()[..4].try_into().unwrap();
    Some((image.width, image.height, first))
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

#[test]
fn the_poster_shows_until_play_then_the_frames_do() {
    let (mut harness, net, media) = load(r#"<video src="clip.mp4" poster="still.png"></video>"#);
    media.show(1, 4, 2, RED);
    net.flush();
    // The poster, at its size, though a frame is decoded
    assert_eq!(shown(&mut harness), Some((1, 1, WHITE)));
    assert_eq!(harness.layout_rect("video").width, 1.0);

    let video = harness.node("video");
    harness.base_mut().media_play(video);
    assert_eq!(shown(&mut harness), Some((4, 2, RED)));
    let rect = harness.layout_rect("video");
    assert_eq!((rect.width, rect.height), (4.0, 2.0));

    // A new frame replaces it at the provider's tick, and not before
    media.show(2, 4, 2, GREEN);
    assert_eq!(shown(&mut harness), Some((4, 2, RED)));
    harness.base_mut().media_tick();
    assert_eq!(shown(&mut harness), Some((4, 2, GREEN)));
    let state = harness.base().media_state(video).unwrap();
    assert_eq!(state.video_size, Some((4, 2)));
}

#[test]
fn without_a_poster_the_first_frame_shows_while_paused() {
    let (mut harness, net, media) = load(r#"<video src="clip.mp4"></video>"#);
    // Nothing to show yet: the default object size
    assert_eq!(shown(&mut harness), None);
    assert_eq!(harness.layout_rect("video").width, 300.0);

    media.show(1, 8, 6, RED);
    net.flush();
    assert_eq!(shown(&mut harness), Some((8, 6, RED)));
    assert_eq!(harness.layout_rect("video").width, 8.0);

    // A new source drops the old one's picture
    let video = harness.node("video");
    let src = QualName::new(None, ns!(), LocalName::from("src"));
    harness
        .base_mut()
        .mutate()
        .set_attribute(video, src, "other.mp4");
    assert_eq!(shown(&mut harness), None);
}
