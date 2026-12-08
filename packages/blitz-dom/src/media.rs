//! `<audio>` and `<video>` elements' playback (their sound; a `<video>` shows
//! no frames yet).
//!
//! The document keeps each element's state as HTMLMediaElement describes it
//! (paused, ended, its position and duration) and fires its events; the
//! [`MediaProvider`] decodes and plays. A source is fetched whole, then
//! decoded. Script-free pages and apps drive playback through
//! [`BaseDocument::media_play`] and its siblings, and the `autoplay`, `loop`
//! and `muted` attributes.

use crate::document::DocumentEvent;
use crate::net::{Resource, ResourceHandler};
use crate::{BaseDocument, NodeId};
use blitz_traits::events::{BlitzMediaEvent, DomEventData, MediaEventKind};
use blitz_traits::media::{MediaId, MediaTick};
use blitz_traits::net::{Bytes, NetHandler};
use markup5ever::local_name;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// How far the position must move for a `timeupdate` while playing.
const TIME_UPDATE_STEP: f64 = 0.2;

/// What an `<audio>` or `<video>` element holds beyond its attributes.
#[derive(Debug, Default)]
pub(crate) struct MediaElement {
    /// The provider's id of the source being loaded or loaded; 0 for none
    id: MediaId,
    /// Decoded and ready to play
    ready: bool,
    duration: Option<f64>,
    paused: bool,
    ended: bool,
    /// The position last reported in a `timeupdate`
    current_time: f64,
    volume: f32,
    muted: bool,
}

/// An element's playback, as HTMLMediaElement reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MediaState {
    pub paused: bool,
    pub ended: bool,
    /// Seconds from the start
    pub current_time: f64,
    /// Seconds, once known
    pub duration: Option<f64>,
    /// Loaded and decoded, so it can play
    pub ready: bool,
    pub volume: f32,
    pub muted: bool,
}

fn next_media_id() -> MediaId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(crate) struct MediaHandler {
    id: MediaId,
}

impl NetHandler for ResourceHandler<MediaHandler> {
    fn error(self: Box<Self>, url: String, error: String) {
        let id = self.data.id;
        self.respond(url, Ok(Resource::Media(id, Err(error))));
    }

    fn bytes(self: Box<Self>, resolved_url: String, bytes: Bytes) {
        let id = self.data.id;
        self.respond(resolved_url, Ok(Resource::Media(id, Ok(bytes))));
    }
}

impl BaseDocument {
    pub(crate) fn is_media_element(&self, node_id: NodeId) -> bool {
        self.nodes
            .get(node_id)
            .and_then(|node| node.element_data())
            .is_some_and(|element| {
                matches!(
                    element.name.local,
                    local_name!("audio") | local_name!("video")
                )
            })
    }

    fn media_attr(&self, node_id: NodeId, name: markup5ever::LocalName) -> Option<&str> {
        self.nodes.get(node_id)?.element_data()?.attr(name)
    }

    fn queue_media_event(&mut self, node_id: NodeId, kind: MediaEventKind) {
        self.queue_ua_event(node_id, DomEventData::Media(BlitzMediaEvent { kind }));
    }

    /// The element's `src` changed (or it was created with one): drop what it
    /// had and fetch the new source.
    pub(crate) fn load_media(&mut self, node_id: NodeId) {
        if !self.is_media_element(node_id) {
            return;
        }
        let muted = self.media_attr(node_id, local_name!("muted")).is_some();
        let previous = self.media.remove(&node_id);
        if let Some(previous) = &previous
            && previous.id != 0
        {
            self.media_provider.unload(previous.id);
            self.queue_media_event(node_id, MediaEventKind::Emptied);
        }
        let mut element = MediaElement {
            paused: true,
            volume: previous.as_ref().map_or(1.0, |previous| previous.volume),
            muted,
            ..MediaElement::default()
        };
        let src = self
            .media_attr(node_id, local_name!("src"))
            .filter(|src| !src.is_empty())
            .and_then(|src| self.resolve_url(src));
        if let Some(src) = src {
            element.id = next_media_id();
            self.queue_media_event(node_id, MediaEventKind::LoadStart);
            let request = self.build_request(src);
            self.net_provider.fetch(
                self.id(),
                request,
                ResourceHandler::boxed(
                    self.tx.clone(),
                    self.id(),
                    Some(node_id),
                    self.shell_provider.clone(),
                    MediaHandler { id: element.id },
                ),
            );
        }
        self.media.insert(node_id, element);
        self.shell_provider.request_redraw();
    }

    /// The source `id` of `node_id` arrived (or could not be fetched).
    pub(crate) fn media_fetched(
        &mut self,
        node_id: NodeId,
        id: MediaId,
        bytes: Result<Bytes, String>,
    ) {
        // A source that was replaced, or an element that is gone
        if self
            .media
            .get(&node_id)
            .is_none_or(|element| element.id != id)
        {
            return;
        }
        let tx = self.tx.clone();
        let shell = self.shell_provider.clone();
        let tick: MediaTick = Arc::new(move || {
            let _ = tx.send(DocumentEvent::MediaTick);
            shell.request_redraw();
        });
        let loaded = bytes.and_then(|bytes| self.media_provider.load(id, bytes, tick));
        let duration = match loaded {
            Ok(duration) => duration,
            Err(_error) => {
                #[cfg(feature = "tracing")]
                tracing::warn!(error = _error.as_str(), "Media could not be loaded");
                self.queue_ua_event(
                    node_id,
                    DomEventData::Error(blitz_traits::events::BlitzLoadEvent),
                );
                return;
            }
        };
        let autoplay = self.media_attr(node_id, local_name!("autoplay")).is_some();
        let Some(element) = self.media.get_mut(&node_id) else {
            return;
        };
        element.ready = true;
        element.duration = duration;
        let volume = if element.muted { 0.0 } else { element.volume };
        let play = !element.paused || autoplay;
        self.media_provider.set_volume(id, volume);
        for kind in [
            MediaEventKind::DurationChange,
            MediaEventKind::LoadedMetadata,
            MediaEventKind::CanPlay,
            MediaEventKind::CanPlayThrough,
        ] {
            self.queue_media_event(node_id, kind);
        }
        if play {
            self.media_play(node_id);
        }
    }

    /// A provider's tick: report how far each playing element has got, and
    /// which ran out.
    pub fn media_tick(&mut self) {
        let playing: Vec<(NodeId, MediaId)> = self
            .media
            .iter()
            .filter(|(_, element)| element.ready && !element.paused)
            .map(|(node_id, element)| (*node_id, element.id))
            .collect();
        for (node_id, id) in playing {
            let Some(position) = self.media_provider.position(id) else {
                continue;
            };
            let looping = self.media_attr(node_id, local_name!("loop")).is_some();
            let Some(element) = self.media.get_mut(&node_id) else {
                continue;
            };
            if position.ended && looping {
                self.media_provider.seek(id, 0.0);
                self.media_provider.play(id);
                element.current_time = 0.0;
                self.queue_media_event(node_id, MediaEventKind::TimeUpdate);
            } else if position.ended {
                element.current_time = element.duration.unwrap_or(position.seconds);
                element.paused = true;
                element.ended = true;
                self.queue_media_event(node_id, MediaEventKind::TimeUpdate);
                self.queue_media_event(node_id, MediaEventKind::Pause);
                self.queue_media_event(node_id, MediaEventKind::Ended);
            } else if (position.seconds - element.current_time).abs() >= TIME_UPDATE_STEP {
                element.current_time = position.seconds;
                self.queue_media_event(node_id, MediaEventKind::TimeUpdate);
            }
        }
    }

    /// Stop an element's playback for good: it left the document.
    pub(crate) fn media_removed(&mut self, node_id: NodeId) {
        if let Some(element) = self.media.remove(&node_id)
            && element.id != 0
        {
            self.media_provider.unload(element.id);
        }
    }

    /// The playback of an `<audio>` or `<video>` element; `None` for any other node.
    pub fn media_state(&self, node_id: NodeId) -> Option<MediaState> {
        let element = self.media.get(&node_id)?;
        let current_time = if element.ready && !element.paused {
            self.media_provider
                .position(element.id)
                .map_or(element.current_time, |position| position.seconds)
        } else {
            element.current_time
        };
        Some(MediaState {
            paused: element.paused,
            ended: element.ended,
            current_time,
            duration: element.duration,
            ready: element.ready,
            volume: element.volume,
            muted: element.muted,
        })
    }

    /// `play()`: start or resume. One that has not loaded yet starts once it has;
    /// one that ended starts over.
    pub fn media_play(&mut self, node_id: NodeId) {
        let Some(element) = self.media.get_mut(&node_id) else {
            return;
        };
        let id = element.id;
        let was_paused = std::mem::replace(&mut element.paused, false);
        let restart = std::mem::take(&mut element.ended);
        let ready = element.ready;
        if restart {
            element.current_time = 0.0;
        }
        if was_paused {
            self.queue_media_event(node_id, MediaEventKind::Play);
        }
        if ready {
            if restart {
                self.media_provider.seek(id, 0.0);
            }
            self.media_provider.play(id);
            if was_paused {
                self.queue_media_event(node_id, MediaEventKind::Playing);
            }
        }
        self.shell_provider.request_redraw();
    }

    /// `pause()`
    pub fn media_pause(&mut self, node_id: NodeId) {
        let position = self.media_state(node_id).map(|state| state.current_time);
        let Some(element) = self.media.get_mut(&node_id) else {
            return;
        };
        if std::mem::replace(&mut element.paused, true) {
            return;
        }
        element.current_time = position.unwrap_or(element.current_time);
        let id = element.id;
        self.media_provider.pause(id);
        self.queue_media_event(node_id, MediaEventKind::TimeUpdate);
        self.queue_media_event(node_id, MediaEventKind::Pause);
        self.shell_provider.request_redraw();
    }

    /// Setting `currentTime`: move to `seconds` from the start (clamped to the media)
    pub fn media_seek(&mut self, node_id: NodeId, seconds: f64) {
        let Some(element) = self.media.get_mut(&node_id) else {
            return;
        };
        let end = element.duration.unwrap_or(f64::MAX);
        let seconds = seconds.clamp(0.0, end);
        element.current_time = seconds;
        element.ended = false;
        let (id, ready) = (element.id, element.ready);
        self.queue_media_event(node_id, MediaEventKind::Seeking);
        if ready {
            self.media_provider.seek(id, seconds);
        }
        self.queue_media_event(node_id, MediaEventKind::TimeUpdate);
        self.queue_media_event(node_id, MediaEventKind::Seeked);
        self.shell_provider.request_redraw();
    }

    /// Setting `volume` (0 to 1) and `muted`
    pub fn media_set_volume(&mut self, node_id: NodeId, volume: f32, muted: bool) {
        let Some(element) = self.media.get_mut(&node_id) else {
            return;
        };
        let volume = volume.clamp(0.0, 1.0);
        if element.volume == volume && element.muted == muted {
            return;
        }
        element.volume = volume;
        element.muted = muted;
        let id = element.id;
        self.media_provider
            .set_volume(id, if muted { 0.0 } else { volume });
        self.queue_media_event(node_id, MediaEventKind::VolumeChange);
        self.shell_provider.request_redraw();
    }
}

impl BaseDocument {
    /// The `muted` attribute was set or removed
    pub(crate) fn media_attr_muted(&mut self, node_id: NodeId, muted: bool) {
        let Some(volume) = self.media.get(&node_id).map(|element| element.volume) else {
            return;
        };
        self.media_set_volume(node_id, volume, muted);
    }
}
