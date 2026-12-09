//! `<audio>` and `<video>`: a source is fetched and handed to the media provider,
//! `autoplay` starts it, and playback fires the HTMLMediaElement events in their
//! order. The provider here plays nothing: the test moves its clock.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use blitz_dom::{Document, EventDriver, EventHandler, LocalName, NodeId, QualName, ns};
use blitz_html::HtmlDocument;
use blitz_test_harness::{Harness, HarnessOptions};
use blitz_traits::events::{DomEvent, EventState};
use blitz_traits::media::{MediaId, MediaPosition, MediaProvider, MediaTick};
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};

/// Holds every request until `flush`, then serves `*.mp3` as audio and fails the rest.
#[derive(Default)]
struct Net(Mutex<Vec<(String, Box<dyn NetHandler>)>>);

impl Net {
    fn flush(&self) {
        for (url, handler) in std::mem::take(&mut *self.0.lock().unwrap()) {
            if url.ends_with(".mp3") {
                handler.bytes(url, b"sound".to_vec().into());
            } else if url.ends_with(".txt") {
                handler.bytes(url, b"not sound".to_vec().into());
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

/// Decodes `sound` as two seconds of audio and nothing else; records each call.
#[derive(Default)]
struct Media {
    calls: Mutex<Vec<String>>,
    positions: Mutex<HashMap<MediaId, MediaPosition>>,
}

impl Media {
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    /// Move every source to `seconds`, `ended` or not
    fn set_position(&self, seconds: f64, ended: bool) {
        for position in self.positions.lock().unwrap().values_mut() {
            *position = MediaPosition { seconds, ended };
        }
    }
}

impl MediaProvider for Media {
    fn load(&self, id: MediaId, bytes: Bytes, _tick: MediaTick) -> Result<Option<f64>, String> {
        if &bytes[..] != b"sound" {
            return Err("not audio".into());
        }
        self.calls.lock().unwrap().push("load".into());
        self.positions
            .lock()
            .unwrap()
            .insert(id, MediaPosition::default());
        Ok(Some(2.0))
    }
    fn play(&self, _id: MediaId) {
        self.calls.lock().unwrap().push("play".into());
    }
    fn pause(&self, _id: MediaId) {
        self.calls.lock().unwrap().push("pause".into());
    }
    fn seek(&self, id: MediaId, seconds: f64) {
        self.calls.lock().unwrap().push(format!("seek {seconds}"));
        self.positions.lock().unwrap().insert(
            id,
            MediaPosition {
                seconds,
                ended: false,
            },
        );
    }
    fn set_volume(&self, _id: MediaId, volume: f32) {
        self.calls.lock().unwrap().push(format!("volume {volume}"));
    }
    fn set_rate(&self, _id: MediaId, rate: f64) {
        self.calls.lock().unwrap().push(format!("rate {rate}"));
    }
    fn position(&self, id: MediaId) -> Option<MediaPosition> {
        self.positions.lock().unwrap().get(&id).copied()
    }
    fn unload(&self, _id: MediaId) {
        self.calls.lock().unwrap().push("unload".into());
    }
}

fn load(body: &str) -> (Harness<HtmlDocument>, Arc<Net>, Arc<Media>) {
    let net = Arc::new(Net::default());
    let media = Arc::new(Media::default());
    let html = format!("<html><body>{body}</body></html>");
    let options = HarnessOptions {
        base_url: Some("http://example.com/".to_string()),
        net_provider: Some(net.clone()),
        ..Default::default()
    };
    let mut harness = Harness::from_html_with(&html, options);
    harness.base_mut().set_media_provider(media.clone());
    (harness, net, media)
}

#[derive(Clone, Default)]
struct RecordingHandler(Rc<RefCell<Vec<String>>>);

impl EventHandler for RecordingHandler {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        _doc: &mut dyn Document,
        _event_state: &mut EventState,
    ) {
        assert_eq!(chain, [event.target], "{} does not bubble", event.name());
        assert!(!event.cancelable);
        self.0.borrow_mut().push(event.name().to_string());
    }
}

/// Resolve the document, which takes in what was delivered since, and return the
/// names of the events that queued.
fn events(harness: &mut Harness<HtmlDocument>) -> Vec<String> {
    let mut doc = harness.base_mut();
    doc.resolve(0.0);
    let handler = RecordingHandler::default();
    EventDriver::new(&mut *doc, handler.clone()).flush_pending_events();
    handler.0.take()
}

/// The provider's tick, as its thread would send it
fn tick(harness: &mut Harness<HtmlDocument>) -> Vec<String> {
    harness.base_mut().media_tick();
    events(harness)
}

#[test]
fn autoplay_loads_then_plays() {
    let (mut harness, net, media) = load(r#"<audio id="a" src="song.mp3" autoplay></audio>"#);
    let audio = harness.node("#a");
    // (The harness takes the events queued while parsing, `loadstart` among them)
    events(&mut harness);
    assert!(harness.base().media_state(audio).unwrap().paused);

    net.flush();
    assert_eq!(
        events(&mut harness),
        [
            "durationchange",
            "loadedmetadata",
            "canplay",
            "canplaythrough",
            "play",
            "playing"
        ]
    );
    assert_eq!(media.calls(), ["load", "volume 1", "play"]);
    let state = harness.base().media_state(audio).unwrap();
    assert!(!state.paused && state.ready);
    assert_eq!(state.duration, Some(2.0));
}

#[test]
fn playing_reports_its_time_then_ends() {
    let (mut harness, net, media) = load(r#"<audio id="a" src="song.mp3"></audio>"#);
    let audio = harness.node("#a");
    net.flush();
    events(&mut harness);
    media.calls();
    // Not playing: no ticks
    media.set_position(0.5, false);
    assert_eq!(tick(&mut harness), Vec::<String>::new());

    harness.base_mut().media_play(audio);
    assert_eq!(events(&mut harness), ["play", "playing"]);
    assert_eq!(tick(&mut harness), ["timeupdate"]);
    // Less than a step: nothing new
    media.set_position(0.6, false);
    assert_eq!(tick(&mut harness), Vec::<String>::new());

    media.set_position(2.0, true);
    assert_eq!(tick(&mut harness), ["timeupdate", "pause", "ended"]);
    let state = harness.base().media_state(audio).unwrap();
    assert!(state.paused && state.ended);
    assert_eq!(state.current_time, 2.0);

    // Playing again starts over
    harness.base_mut().media_play(audio);
    assert_eq!(events(&mut harness), ["play", "playing"]);
    assert_eq!(media.calls(), ["play", "seek 0", "play"]);
}

#[test]
fn pause_seek_and_volume_fire_their_events() {
    let (mut harness, net, media) = load(r#"<audio id="a" src="song.mp3" autoplay></audio>"#);
    let audio = harness.node("#a");
    net.flush();
    events(&mut harness);
    media.calls();

    media.set_position(1.0, false);
    harness.base_mut().media_pause(audio);
    assert_eq!(events(&mut harness), ["timeupdate", "pause"]);
    assert_eq!(harness.base().media_state(audio).unwrap().current_time, 1.0);
    // Pausing again does nothing
    harness.base_mut().media_pause(audio);
    assert_eq!(events(&mut harness), Vec::<String>::new());

    harness.base_mut().media_seek(audio, 5.0);
    assert_eq!(events(&mut harness), ["seeking", "timeupdate", "seeked"]);
    // Clamped to the duration
    assert_eq!(media.calls(), ["pause", "seek 2"]);

    harness.base_mut().media_set_volume(audio, 0.5, true);
    assert_eq!(events(&mut harness), ["volumechange"]);
    assert_eq!(media.calls(), ["volume 0"]);
}

#[test]
fn a_looping_source_starts_over_at_its_end() {
    let (mut harness, net, media) = load(r#"<audio id="a" src="song.mp3" autoplay loop></audio>"#);
    net.flush();
    events(&mut harness);
    media.calls();
    media.set_position(2.0, true);
    assert_eq!(tick(&mut harness), ["timeupdate"]);
    assert_eq!(media.calls(), ["seek 0", "play"]);
}

#[test]
fn a_new_source_empties_the_element_and_removal_unloads_it() {
    let (mut harness, net, media) =
        load(r#"<div id="box"><audio id="a" src="song.mp3"></audio></div>"#);
    let audio = harness.node("#a");
    net.flush();
    events(&mut harness);
    media.calls();

    let src = QualName::new(None, ns!(), LocalName::from("src"));
    harness
        .base_mut()
        .mutate()
        .set_attribute(audio, src, "other.mp3");
    assert_eq!(events(&mut harness), ["emptied", "loadstart"]);
    assert_eq!(media.calls(), ["unload"]);
    assert!(!harness.base().media_state(audio).unwrap().ready);

    // An answer for the old source is too late to matter
    net.flush();
    events(&mut harness);
    assert_eq!(media.calls(), ["load", "volume 1"]);

    harness.base_mut().mutate().remove_node(audio);
    assert_eq!(media.calls(), ["unload"]);
    assert_eq!(harness.base().media_state(audio), None);
}

#[test]
fn a_source_that_fails_fires_error() {
    let (mut harness, net, _media) =
        load(r#"<audio id="a" src="missing.ogg"></audio><audio id="b" src="a.txt"></audio>"#);
    events(&mut harness);
    net.flush();
    assert_eq!(events(&mut harness), ["error", "error"]);
}

#[test]
fn playback_rate_reaches_the_provider_once_it_loads() {
    let (mut harness, net, media) = load(r#"<audio id="v" src="song.mp3"></audio>"#);
    let video = harness.node("#v");
    // Set before the source arrives: kept, and given to the provider on load
    harness.base_mut().media_set_rate(video, 1.5);
    assert_eq!(events(&mut harness), ["ratechange"]);
    assert_eq!(media.calls(), Vec::<String>::new());
    net.flush();
    events(&mut harness);
    assert_eq!(media.calls(), ["load", "volume 1", "rate 1.5"]);
    assert_eq!(harness.base().media_state(video).unwrap().rate, 1.5);

    // The same rate again is no change; out of range is clamped
    harness.base_mut().media_set_rate(video, 1.5);
    assert_eq!(events(&mut harness), Vec::<String>::new());
    harness.base_mut().media_set_rate(video, 100.0);
    assert_eq!(events(&mut harness), ["ratechange"]);
    assert_eq!(media.calls(), ["rate 16"]);
}
