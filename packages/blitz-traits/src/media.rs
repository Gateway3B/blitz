//! Playback for `<audio>` and `<video>` elements: their sound and a video's
//! pictures.
//!
//! The document keeps each element's state (its source, whether it is paused,
//! its events) and shows a video's current [`VideoFrame`]; a
//! [`MediaProvider`] decodes and plays. The shell supplies one that plays
//! through the system's audio output; a headless document has
//! [`DummyMediaProvider`], with which nothing loads.

use bytes::Bytes;
use std::sync::Arc;

/// Identifies one loaded source to the provider. The document gives each load
/// a new one, so a late answer about a source that was replaced is ignored.
pub type MediaId = u64;

/// Tells the document that a playing source moved on: called by the provider
/// from its own thread, about four times a second while anything plays, and
/// once more when a source runs out.
pub type MediaTick = Arc<dyn Fn() + Send + Sync>;

/// Where a loaded source is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MediaPosition {
    /// Seconds from the start
    pub seconds: f64,
    /// Played to the end (and stopped there)
    pub ended: bool,
}

/// Decodes and plays media for a document. Every call returns at once:
/// playback runs on the provider's own thread.
pub trait MediaProvider: Send + Sync {
    /// Decode `bytes` as source `id`, paused at its start. Returns its duration
    /// in seconds, when the stream says, or why it cannot be played. `tick` is
    /// called while it plays.
    fn load(&self, id: MediaId, bytes: Bytes, tick: MediaTick) -> Result<Option<f64>, String>;
    fn play(&self, id: MediaId);
    fn pause(&self, id: MediaId);
    /// Move to `seconds` from the start
    fn seek(&self, id: MediaId, seconds: f64);
    /// From 0 (silent) to 1 (as recorded)
    fn set_volume(&self, id: MediaId, volume: f32);
    /// Play at `rate` times the recorded speed (`playbackRate`), keeping the
    /// sound's pitch where the provider can
    fn set_rate(&self, _id: MediaId, _rate: f64) {}
    fn position(&self, id: MediaId) -> Option<MediaPosition>;
    /// Stop and forget source `id`
    fn unload(&self, id: MediaId);

    /// The size of source `id`'s pictures, once known: a `<video>`'s natural
    /// size before its first frame arrives. `None` for sound alone.
    fn video_size(&self, _id: MediaId) -> Option<(u32, u32)> {
        None
    }

    /// The picture source `id` shows at its current position, when it has
    /// pictures. The provider calls the load's `tick` when a new one is ready,
    /// and the document swaps it in if its `serial` changed.
    fn video_frame(&self, _id: MediaId) -> Option<VideoFrame> {
        None
    }
}

/// One decoded picture of a video.
#[derive(Clone, Debug)]
pub struct VideoFrame {
    /// Distinct for each picture of a source, so the document can tell a new
    /// one from the one it shows
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    /// RGBA8, `width * 4` bytes a row, every pixel opaque
    pub rgba: Arc<Vec<u8>>,
}

/// No playback: every load fails, so elements stay without media.
pub struct DummyMediaProvider;

impl MediaProvider for DummyMediaProvider {
    fn load(&self, _id: MediaId, _bytes: Bytes, _tick: MediaTick) -> Result<Option<f64>, String> {
        Err("this document has no audio output".to_string())
    }
    fn play(&self, _id: MediaId) {}
    fn pause(&self, _id: MediaId) {}
    fn seek(&self, _id: MediaId, _seconds: f64) {}
    fn set_volume(&self, _id: MediaId, _volume: f32) {}
    fn position(&self, _id: MediaId) -> Option<MediaPosition> {
        None
    }
    fn unload(&self, _id: MediaId) {}
}
