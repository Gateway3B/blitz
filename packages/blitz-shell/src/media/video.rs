//! A video's pictures: the H.264 track of an MP4, decoded on its own thread
//! and shown by a clock that runs while the source plays.
//!
//! The track is read with `mp4` (a whole, unfragmented file); the decoder is
//! the platform's where it has one (Android's MediaCodec, in hardware) and
//! OpenH264 built from source elsewhere.

use blitz_traits::media::{MediaPosition, MediaTick, VideoFrame};
use blitz_traits::net::Bytes;
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, channel, sync_channel,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[path = "yuv.rs"]
mod yuv;

#[cfg(not(target_os = "android"))]
#[path = "openh264.rs"]
mod decoder;
#[cfg(target_os = "android")]
#[path = "media_codec.rs"]
mod decoder;

/// How many decoded pictures to keep ahead of the clock
const AHEAD: usize = 4;

/// One coded picture of the track
#[derive(Clone, Copy, Debug)]
struct Sample {
    /// Seconds from the start, in presentation order
    pts: f64,
    sync: bool,
}

/// What a decoder is made from
#[derive(Clone, Debug)]
pub(super) struct PictureInfo {
    /// SPS and PPS, each in Annex B (with a start code)
    pub(super) parameter_sets: Vec<u8>,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// Coded pictures in decoding order, from wherever they come
pub(super) trait PictureSource: Send + 'static {
    fn info(&self) -> &PictureInfo;
    /// Go to the sync sample at or before `seconds`
    fn seek(&mut self, seconds: f64);
    /// The next coded picture: when it shows, and its data in Annex B.
    /// `None` at the end. May wait on the network.
    fn next(&mut self) -> Option<(f64, Vec<u8>)>;
}

/// The H.264 track of an MP4 and where its pictures fall in time.
pub(super) struct VideoTrack {
    reader: mp4::Mp4Reader<Cursor<Bytes>>,
    track_id: u32,
    /// In decoding order; `samples[i]` is the reader's sample `i + 1`
    samples: Vec<Sample>,
    info: PictureInfo,
    /// Bytes in each NAL unit's length prefix
    length_size: usize,
    pub(super) duration: f64,
    /// The sample `next` gives
    cursor: usize,
}

const START_CODE: [u8; 4] = [0, 0, 0, 1];

impl VideoTrack {
    /// The source's H.264 track, or why it has none to show.
    pub(super) fn parse(bytes: &Bytes) -> Result<Self, String> {
        let size = bytes.len() as u64;
        let reader = mp4::Mp4Reader::read_header(Cursor::new(bytes.clone()), size)
            .map_err(|error| error.to_string())?;
        if reader.is_fragmented() {
            return Err("fragmented MP4 is not supported yet".into());
        }
        let track = reader
            .tracks()
            .values()
            .find(|track| matches!(track.media_type(), Ok(mp4::MediaType::H264)))
            .ok_or("no H.264 track")?;
        let avcc = &track
            .trak
            .mdia
            .minf
            .stbl
            .stsd
            .avc1
            .as_ref()
            .ok_or("no avc1 sample entry")?
            .avcc;
        let mut parameter_sets = Vec::new();
        for nal in avcc
            .sequence_parameter_sets
            .iter()
            .chain(&avcc.picture_parameter_sets)
        {
            parameter_sets.extend_from_slice(&START_CODE);
            parameter_sets.extend_from_slice(&nal.bytes);
        }
        let samples = sample_times(track);
        let duration = samples.iter().map(|sample| sample.pts).fold(0.0, f64::max)
            + 1.0 / track.frame_rate().max(1.0);
        Ok(Self {
            track_id: track.track_id(),
            length_size: usize::from(avcc.length_size_minus_one & 3) + 1,
            info: PictureInfo {
                width: u32::from(track.width()),
                height: u32::from(track.height()),
                parameter_sets,
            },
            samples,
            duration,
            reader,
            cursor: 0,
        })
    }

    pub(super) fn size(&self) -> (u32, u32) {
        (self.info.width, self.info.height)
    }

    /// Sample `index` (from 0, decoding order) as Annex B: length prefixes
    /// replaced by start codes, as both decoders take it.
    fn annex_b(&mut self, index: usize) -> Option<Vec<u8>> {
        let sample = self
            .reader
            .read_sample(self.track_id, index as u32 + 1)
            .ok()??;
        Some(annex_b(&sample.bytes, self.length_size))
    }

    /// The last sync sample at or before `seconds`, where decoding for it starts
    fn sync_before(&self, seconds: f64) -> usize {
        self.samples
            .iter()
            .rposition(|sample| sample.sync && sample.pts <= seconds + 1e-6)
            .unwrap_or(0)
    }
}

impl PictureSource for VideoTrack {
    fn info(&self) -> &PictureInfo {
        &self.info
    }

    fn seek(&mut self, seconds: f64) {
        self.cursor = self.sync_before(seconds);
    }

    fn next(&mut self) -> Option<(f64, Vec<u8>)> {
        while self.cursor < self.samples.len() {
            let index = self.cursor;
            self.cursor += 1;
            // A sample that cannot be read is skipped; the next sync sample
            // recovers
            if let Some(data) = self.annex_b(index) {
                return Some((self.samples[index].pts, data));
            }
        }
        None
    }
}

/// An AVC sample (NAL units with length prefixes of `length_size` bytes) as
/// Annex B (with start codes), as both decoders take it
pub(super) fn annex_b(data: &[u8], length_size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    let mut at = 0;
    while at + length_size <= data.len() {
        let len = data[at..at + length_size]
            .iter()
            .fold(0usize, |len, byte| (len << 8) | usize::from(*byte));
        at += length_size;
        let end = (at + len).min(data.len());
        out.extend_from_slice(&START_CODE);
        out.extend_from_slice(&data[at..end]);
        at = end;
    }
    out
}

/// The AAC track of an MP4 that also has pictures, as an MP4 of its own.
///
/// rodio decodes every track's packets with the sound's decoder, so the first
/// video packet ends the sound: an MP4 with both played 0.05 s of sound and
/// then reported its end. Given the sound alone, it plays it whole.
pub(super) fn sound_alone(bytes: &Bytes) -> Option<Bytes> {
    let mut reader =
        mp4::Mp4Reader::read_header(Cursor::new(bytes.clone()), bytes.len() as u64).ok()?;
    if reader.tracks().len() < 2 {
        return None;
    }
    let track = reader
        .tracks()
        .values()
        .find(|track| matches!(track.media_type(), Ok(mp4::MediaType::AAC)))?;
    let (track_id, timescale) = (track.track_id(), track.timescale());
    let config = mp4::TrackConfig {
        track_type: mp4::TrackType::Audio,
        timescale,
        language: track.language().to_string(),
        media_conf: mp4::MediaConfig::AacConfig(mp4::AacConfig {
            bitrate: track.bitrate(),
            profile: track.audio_profile().ok()?,
            freq_index: track.sample_freq_index().ok()?,
            chan_conf: track.channel_config().ok()?,
        }),
    };
    let samples = reader.sample_count(track_id).ok()?;
    let mut writer = mp4::Mp4Writer::write_start(
        Cursor::new(Vec::with_capacity(bytes.len() / 8)),
        &mp4::Mp4Config {
            major_brand: str::parse("isom").ok()?,
            minor_version: 512,
            compatible_brands: vec![str::parse("isom").ok()?, str::parse("mp41").ok()?],
            timescale,
        },
    )
    .ok()?;
    writer.add_track(&config).ok()?;
    for number in 1..=samples {
        let sample = reader.read_sample(track_id, number).ok()??;
        writer.write_sample(1, &sample).ok()?;
    }
    writer.write_end().ok()?;
    Some(writer.into_writer().into_inner().into())
}

/// Each sample's presentation time, from the decoding times (`stts`), their
/// offsets (`ctts`) and the edit list's start, which an encoder sets to hide
/// the delay B-frames add.
fn sample_times(track: &mp4::Mp4Track) -> Vec<Sample> {
    let trak = &track.trak;
    let stbl = &trak.mdia.minf.stbl;
    let timescale = f64::from(trak.mdia.mdhd.timescale.max(1));
    let mut offsets = stbl
        .ctts
        .iter()
        .flat_map(|ctts| &ctts.entries)
        .flat_map(|entry| std::iter::repeat_n(entry.sample_offset, entry.sample_count as usize));
    let start = trak
        .edts
        .as_ref()
        .and_then(|edts| edts.elst.as_ref())
        .and_then(|elst| {
            elst.entries
                .iter()
                .find(|entry| entry.media_time != u64::MAX)
        })
        .map_or(0, |entry| entry.media_time as i64);
    let sync: Option<std::collections::HashSet<u32>> = stbl
        .stss
        .as_ref()
        .map(|stss| stss.entries.iter().copied().collect());
    let mut samples = Vec::new();
    let mut dts: i64 = 0;
    for entry in &stbl.stts.entries {
        for _ in 0..entry.sample_count {
            let number = samples.len() as u32 + 1;
            let offset = i64::from(offsets.next().unwrap_or(0));
            samples.push(Sample {
                pts: ((dts + offset - start) as f64 / timescale).max(0.0),
                sync: sync.as_ref().is_none_or(|sync| sync.contains(&number)),
            });
            dts += i64::from(entry.sample_delta);
        }
    }
    samples
}

/// A decoded picture, in presentation order
pub(super) struct Picture {
    pub(super) pts: f64,
    pub(super) width: u32,
    pub(super) height: u32,
    /// RGBA8, `width * 4` bytes a row
    pub(super) rgba: Vec<u8>,
}

enum Command {
    Play,
    Pause,
    Seek(f64),
    Rate(f64),
}

/// What the player thread tells the provider
#[derive(Default)]
struct Shared {
    frame: Option<VideoFrame>,
    position: MediaPosition,
}

/// Plays one source's pictures on its own thread. Dropping it stops the thread.
pub(super) struct VideoPlayer {
    commands: Mutex<Sender<Command>>,
    shared: Arc<Mutex<Shared>>,
    pub(super) size: (u32, u32),
    pub(super) duration: f64,
}

/// Where a source's sound is, which its pictures follow when it has sound
/// that plays while it downloads: the sound waits for data, and the pictures
/// wait with it.
pub(super) trait SoundClock: Send + Sync {
    /// Seconds of sound played; `None` when there is none to follow
    fn seconds(&self) -> Option<f64>;
    /// The sound is still opening: hold the pictures where they are
    fn opening(&self) -> bool {
        false
    }
}

/// Makes a picture source on the decoder's thread
pub(super) type OpenPictures = Box<dyn FnOnce() -> Result<Box<dyn PictureSource>, String> + Send>;

impl VideoPlayer {
    /// Start decoding `track`: its first picture is shown paused, at once.
    pub(super) fn start(track: VideoTrack, tick: MediaTick) -> Result<Self, String> {
        let size = track.size();
        let duration = track.duration;
        Self::spawn(
            Box::new(move || Ok(Box::new(track) as Box<dyn PictureSource>)),
            size,
            duration,
            tick,
            None,
            true,
        )
    }

    /// Start decoding a source opened on the decoder's thread (it may fetch
    /// before it has a picture). Returns at once; a source that cannot be
    /// opened shows nothing.
    pub(super) fn start_streamed(
        open: OpenPictures,
        size: (u32, u32),
        duration: f64,
        tick: MediaTick,
        sound: Option<Arc<dyn SoundClock>>,
    ) -> Result<Self, String> {
        Self::spawn(open, size, duration, tick, sound, false)
    }

    fn spawn(
        open: OpenPictures,
        size: (u32, u32),
        duration: f64,
        tick: MediaTick,
        sound: Option<Arc<dyn SoundClock>>,
        wait: bool,
    ) -> Result<Self, String> {
        let (commands, receiver) = channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (control, decode_commands) = channel();
        let (decoded, pictures) = sync_channel(DECODED_IN_FLIGHT);
        // The decoder is made on its thread (Android's codec cannot move
        // between threads), which says whether it could be
        let (ready, started) = sync_channel(1);
        std::thread::Builder::new()
            .name("blitz-video-decode".into())
            .spawn(move || {
                let opened = open().and_then(|source| {
                    decoder::Decoder::new(source.info()).map(|decoder| (source, decoder))
                });
                match opened {
                    Ok((source, decoder)) => {
                        let _ = ready.send(Ok(()));
                        decode(source, decoder, decode_commands, decoded);
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        if wait {
            started
                .recv()
                .map_err(|_| "the video thread stopped".to_string())??;
        }
        let player = Player {
            #[cfg(feature = "log-video")]
            stats: Stats::default(),
            sound,
            pictures,
            control,
            generation: 0,
            drained: false,
            duration,
            queue: VecDeque::new(),
            clock: Clock::default(),
            serial: 0,
            shared: shared.clone(),
            tick,
        };
        std::thread::Builder::new()
            .name("blitz-video".into())
            .spawn(move || player.run(receiver))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            commands: Mutex::new(commands),
            shared,
            size,
            duration,
        })
    }

    fn send(&self, command: Command) {
        let _ = self.commands.lock().unwrap().send(command);
    }

    pub(super) fn play(&self) {
        self.send(Command::Play);
    }

    pub(super) fn pause(&self) {
        self.send(Command::Pause);
    }

    pub(super) fn seek(&self, seconds: f64) {
        self.shared.lock().unwrap().position = MediaPosition {
            seconds,
            ended: false,
        };
        self.send(Command::Seek(seconds));
    }

    pub(super) fn set_rate(&self, rate: f64) {
        self.send(Command::Rate(rate));
    }

    pub(super) fn position(&self) -> MediaPosition {
        self.shared.lock().unwrap().position
    }

    pub(super) fn frame(&self) -> Option<VideoFrame> {
        self.shared.lock().unwrap().frame.clone()
    }
}

/// How playback went, printed every few seconds of it (`log-video`): the
/// pictures shown, those passed over because a later one was already due,
/// and those shown more than a frame (at 30 a second) after their time
#[cfg(feature = "log-video")]
#[derive(Default)]
struct Stats {
    shown: u32,
    skipped: u32,
    late: u32,
    worst: f64,
    since: Option<f64>,
}

#[cfg(feature = "log-video")]
impl Stats {
    const EVERY: f64 = 5.0;

    fn shown(&mut self, lateness: f64, now: f64) {
        self.shown += 1;
        if lateness > 1.0 / 30.0 {
            self.late += 1;
        }
        self.worst = self.worst.max(lateness);
        let since = *self.since.get_or_insert(now);
        if now - since >= Self::EVERY || now < since {
            println!(
                "video: {:.1}s to {now:.1}s: shown {} ({:.1}/s), skipped {}, late {}, worst {:.0} ms",
                since,
                self.shown,
                f64::from(self.shown) / (now - since).max(1e-3),
                self.skipped,
                self.late,
                self.worst * 1000.0
            );
            *self = Self {
                since: Some(now),
                ..Self::default()
            };
        }
    }
}

/// Media time that runs while playing, at `rate` media seconds a second
struct Clock {
    /// Seconds at `since`, or where it stopped
    base: f64,
    rate: f64,
    since: Option<Instant>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            base: 0.0,
            rate: 1.0,
            since: None,
        }
    }
}

impl Clock {
    fn now(&self) -> f64 {
        self.base
            + self
                .since
                .map_or(0.0, |since| since.elapsed().as_secs_f64() * self.rate)
    }

    fn set_rate(&mut self, rate: f64) {
        self.base = self.now();
        if self.since.is_some() {
            self.since = Some(Instant::now());
        }
        self.rate = rate;
    }

    fn run(&mut self) {
        if self.since.is_none() {
            self.since = Some(Instant::now());
        }
    }

    fn stop(&mut self) {
        self.base = self.now();
        self.since = None;
    }

    fn set(&mut self, seconds: f64) {
        self.base = seconds;
        if self.since.is_some() {
            self.since = Some(Instant::now());
        }
    }
}

/// What the decoder thread is asked
enum Decode {
    /// Decode from the sync sample before `to`, tagging pictures `generation`
    Seek { to: f64, generation: u64 },
}

/// What the decoder thread gives back, tagged with the seek it follows
enum Decoded {
    Picture(u64, Picture),
    /// Every picture after that seek has been given
    End(u64),
}

/// Decoded pictures that wait between the two threads, beyond the player's
/// own queue
const DECODED_IN_FLIGHT: usize = 2;

/// The decoder thread: decodes ahead of the player, as far as the channel
/// lets it, from wherever the last seek put it. A hardware decoder gives
/// pictures in bursts after a delay; on this thread those bursts and their
/// conversions no longer hold back the pictures already due (on a Galaxy Tab
/// A they left 50 to 90 ms holes in playback).
fn decode(
    mut track: Box<dyn PictureSource>,
    mut decoder: decoder::Decoder,
    commands: Receiver<Decode>,
    out: SyncSender<Decoded>,
) {
    let mut generation = 0;
    // Nothing to do until the player's first seek
    let mut drained = true;
    loop {
        let command = if drained {
            match commands.recv() {
                Ok(command) => Some(command),
                Err(_) => return,
            }
        } else {
            match commands.try_recv() {
                Ok(command) => Some(command),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };
        if let Some(mut command) = command {
            // Only the latest seek matters
            while let Ok(later) = commands.try_recv() {
                command = later;
            }
            let Decode::Seek {
                to,
                generation: new,
            } = command;
            generation = new;
            track.seek(to);
            drained = decoder.reset(track.info()).is_err();
            if drained && out.send(Decoded::End(generation)).is_err() {
                return;
            }
            continue;
        }
        let pictures = match track.next() {
            None => {
                drained = true;
                decoder.finish()
            }
            Some((pts, data)) => {
                let mut pictures = decoder.poll();
                // A picture that fails to decode is skipped; the next sync
                // sample recovers
                if let Ok(more) = decoder.decode(&data, pts) {
                    pictures.extend(more);
                }
                pictures
            }
        };
        for picture in pictures {
            if out.send(Decoded::Picture(generation, picture)).is_err() {
                return;
            }
        }
        if drained && out.send(Decoded::End(generation)).is_err() {
            return;
        }
    }
}

/// The player thread: shows each picture when the clock reaches it.
struct Player {
    #[cfg(feature = "log-video")]
    stats: Stats,
    /// The sound the pictures follow, if any
    sound: Option<Arc<dyn SoundClock>>,
    pictures: Receiver<Decoded>,
    control: Sender<Decode>,
    /// The latest seek's; pictures of earlier ones are dropped
    generation: u64,
    /// Every picture of this generation received
    drained: bool,
    duration: f64,
    /// Decoded pictures not shown yet, by time
    queue: VecDeque<Picture>,
    clock: Clock,
    serial: u64,
    shared: Arc<Mutex<Shared>>,
    tick: MediaTick,
}

impl Player {
    fn run(mut self, commands: Receiver<Command>) {
        self.seek_to(0.0);
        loop {
            let wait = if self.clock.since.is_some() {
                self.until_next()
            } else {
                Duration::from_secs(3600)
            };
            match commands.recv_timeout(wait) {
                Ok(Command::Play) => {
                    if self.shared.lock().unwrap().position.ended {
                        self.seek_to(0.0);
                    }
                    self.clock.run();
                }
                Ok(Command::Pause) => self.clock.stop(),
                Ok(Command::Seek(seconds)) => self.seek_to(seconds),
                Ok(Command::Rate(rate)) => self.clock.set_rate(rate),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.clock.since.is_some() {
                self.advance();
            }
        }
    }

    /// Take what the decoder has ready, up to a few pictures ahead
    fn receive(&mut self) {
        while self.queue.len() < AHEAD && !self.drained {
            match self.pictures.try_recv() {
                Ok(decoded) => self.take(decoded),
                Err(_) => break,
            }
        }
    }

    fn take(&mut self, decoded: Decoded) {
        match decoded {
            Decoded::Picture(generation, picture) if generation == self.generation => {
                let at = self
                    .queue
                    .iter()
                    .position(|queued| queued.pts > picture.pts)
                    .unwrap_or(self.queue.len());
                self.queue.insert(at, picture);
            }
            Decoded::End(generation) if generation == self.generation => self.drained = true,
            // From before the latest seek
            _ => {}
        }
    }

    /// Show the latest picture due by the clock (dropping any it passed) and
    /// report the position.
    /// Media time: the sound's while it plays, else the clock's
    fn now(&self) -> f64 {
        match &self.sound {
            Some(sound) if self.clock.since.is_some() => {
                if sound.opening() {
                    return self.clock.base;
                }
                sound.seconds().unwrap_or_else(|| self.clock.now())
            }
            _ => self.clock.now(),
        }
    }

    fn advance(&mut self) {
        let now = self.now();
        let mut due = None;
        loop {
            self.receive();
            match self.queue.front() {
                Some(picture) if picture.pts <= now => {
                    #[cfg(feature = "log-video")]
                    if due.is_some() {
                        self.stats.skipped += 1;
                    }
                    due = self.queue.pop_front();
                }
                _ => break,
            }
        }
        #[cfg(feature = "log-video")]
        if let Some(picture) = &due {
            self.stats.shown(now - picture.pts, now);
        }
        let ended = self.drained && self.queue.is_empty() && now >= self.duration;
        if ended {
            self.clock.stop();
            self.clock.set(self.duration);
        }
        let changed = due.is_some() || ended;
        if let Some(picture) = due {
            self.show(picture);
        }
        self.shared.lock().unwrap().position = MediaPosition {
            seconds: now.min(self.duration),
            ended,
        };
        if changed {
            (self.tick)();
        }
    }

    /// How long until the next picture is due. With none decoded yet, soon:
    /// the decoder may be about to give one.
    fn until_next(&self) -> Duration {
        let now = self.now();
        let next = match self.queue.front() {
            Some(picture) => picture.pts,
            None if self.drained => self.duration,
            None => now + 0.004,
        };
        Duration::from_secs_f64(((next - now) / self.clock.rate).clamp(0.001, 1.0))
    }

    /// Have the decoder start again from the sync sample before `seconds`,
    /// and show the picture there once it comes.
    fn seek_to(&mut self, seconds: f64) {
        self.generation += 1;
        let generation = self.generation;
        let _ = self.control.send(Decode::Seek {
            to: seconds,
            generation,
        });
        self.queue.clear();
        self.drained = false;
        self.clock.set(seconds);
        let mut shown = None;
        // Pictures from before the seek are dropped as they come; waiting on
        // the channel also frees a decoder blocked on it
        while let Ok(decoded) = self.pictures.recv_timeout(Duration::from_secs(2)) {
            match decoded {
                Decoded::Picture(g, picture) if g == generation => {
                    if picture.pts <= seconds + 1e-3 {
                        shown = Some(picture);
                    } else {
                        self.queue.push_back(picture);
                        break;
                    }
                }
                Decoded::End(g) if g == generation => {
                    self.drained = true;
                    break;
                }
                _ => {}
            }
        }
        if let Some(picture) = shown.or_else(|| self.queue.pop_front()) {
            self.show(picture);
        }
        self.shared.lock().unwrap().position = MediaPosition {
            seconds,
            ended: false,
        };
        (self.tick)();
    }

    fn show(&mut self, picture: Picture) {
        self.serial += 1;
        self.shared.lock().unwrap().frame = Some(VideoFrame {
            serial: self.serial,
            width: picture.width,
            height: picture.height,
            rgba: Arc::new(picture.rgba),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Two seconds of ffmpeg's `testsrc2` at 160x120 and 30 fps, H.264 High
    /// with B-frames, and a tone (`clip.mp4`); one second without sound
    /// (`silent.mp4`).
    fn clip(name: &str) -> Bytes {
        let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(path).unwrap().into()
    }

    fn counting() -> (MediaTick, Arc<AtomicUsize>) {
        let ticks = Arc::new(AtomicUsize::new(0));
        let counted = ticks.clone();
        let tick: MediaTick = Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        (tick, ticks)
    }

    /// Wait up to two seconds for `done`
    fn wait_for(mut done: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn the_track_has_its_pictures_in_presentation_order() {
        let track = VideoTrack::parse(&clip("clip.mp4")).unwrap();
        assert_eq!(track.size(), (160, 120));
        assert_eq!(track.samples.len(), 60);
        assert!((track.duration - 2.0).abs() < 0.01, "{}", track.duration);
        let mut times: Vec<f64> = track.samples.iter().map(|sample| sample.pts).collect();
        // B-frames: decoding order is not presentation order...
        assert!(times.windows(2).any(|pair| pair[1] < pair[0]));
        // ...and the edit list puts the first picture at 0
        times.sort_by(f64::total_cmp);
        assert!(times[0].abs() < 1e-9 && (times[1] - 1.0 / 30.0).abs() < 1e-6);
        assert!(track.samples[0].sync && track.samples[30].sync);
        assert_eq!(track.sync_before(1.5), 30);
        assert!(VideoTrack::parse(&Bytes::from_static(b"not a video")).is_err());
    }

    /// The first picture matches ffmpeg's decoding of it at a few points
    /// (within rounding: the colour conversions differ slightly)
    fn looks_decoded(frame: &VideoFrame) -> bool {
        let reference = [
            ((0, 0), [130, 0, 255]),
            ((80, 60), [9, 0, 255]),
            ((10, 100), [253, 0, 0]),
            ((150, 20), [0, 255, 255]),
        ];
        frame.rgba.len() == (frame.width * frame.height * 4) as usize
            && reference.iter().all(|((x, y), rgb)| {
                let at = ((y * frame.width + x) * 4) as usize;
                frame.rgba[at..at + 3]
                    .iter()
                    .zip(rgb)
                    .all(|(got, want)| got.abs_diff(*want) <= 12)
            })
    }

    #[test]
    fn the_first_picture_shows_paused_and_seeking_shows_another() {
        let (tick, ticks) = counting();
        let track = VideoTrack::parse(&clip("clip.mp4")).unwrap();
        let player = VideoPlayer::start(track, tick).unwrap();
        assert!(wait_for(|| player.frame().is_some()));
        let first = player.frame().unwrap();
        assert_eq!((first.width, first.height), (160, 120));
        assert!(looks_decoded(&first), "{:?}", &first.rgba[..8]);
        assert!(ticks.load(Ordering::Relaxed) >= 1);

        player.seek(1.0);
        assert!(wait_for(|| player.frame().unwrap().serial > first.serial));
        let sought = player.frame().unwrap();
        // The picture at one second (the 31st), not one beside it: these
        // points change from each picture to the next
        for ((x, y), rgb) in [((90, 8), [255, 147, 2]), ((92, 10), [235, 130, 0])] {
            let at = ((y * sought.width + x) * 4) as usize;
            let got = &sought.rgba[at..at + 3];
            let off: u32 = got
                .iter()
                .zip(rgb)
                .map(|(a, b)| u32::from(a.abs_diff(b)))
                .sum();
            assert!(off < 40, "at {x},{y}: {got:?}, ffmpeg {rgb:?}");
        }
        assert_eq!(player.position().seconds, 1.0);
    }

    #[test]
    fn playing_shows_each_picture_in_time_then_ends() {
        let (tick, _ticks) = counting();
        let track = VideoTrack::parse(&clip("silent.mp4")).unwrap();
        let player = VideoPlayer::start(track, tick).unwrap();
        assert!(wait_for(|| player.frame().is_some()));
        let start = Instant::now();
        player.play();
        std::thread::sleep(Duration::from_millis(500));
        let halfway = player.position();
        assert!(halfway.seconds > 0.3 && !halfway.ended, "{halfway:?}");
        assert!(player.frame().unwrap().serial >= 10);
        assert!(wait_for(|| player.position().ended));
        let took = start.elapsed().as_secs_f64();
        assert!(
            (0.9..1.4).contains(&took),
            "one second of video took {took}s"
        );
        assert!(player.frame().unwrap().serial >= 28);
    }

    #[test]
    fn a_streamed_source_shows_its_first_picture_and_plays() {
        use crate::media::stream::{StreamedPictures, tests};
        let fetch = tests::files();
        let open: OpenPictures = Box::new(move || {
            let pictures = StreamedPictures::new(tests::video_stream(fetch))?;
            Ok(Box::new(pictures) as Box<dyn PictureSource>)
        });
        let (tick, _) = counting();
        let player = VideoPlayer::start_streamed(open, (160, 120), 4.0, tick, None).unwrap();
        assert!(wait_for(|| player.frame().is_some()));
        let frame = player.frame().unwrap();
        assert_eq!((frame.width, frame.height), (160, 120));
        assert!(looks_decoded(&frame));
        player.play();
        assert!(wait_for(|| player.position().seconds > 0.3));
        player.seek(3.0);
        assert!(wait_for(|| player.position().ended));
    }
}
