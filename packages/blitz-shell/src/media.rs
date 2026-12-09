//! A [`MediaProvider`] that plays through the system's default audio output
//! with rodio: MP3, AAC in MP4, Vorbis in Ogg, WAV and FLAC. With the `video`
//! feature, an MP4's H.264 track gives a `<video>` its pictures (`video.rs`).
//!
//! One thread owns the output and every source's player (an output is not
//! `Send` on every platform). Calls send it commands and return at once; it
//! records where each source is, and ticks the document while any plays.

use blitz_traits::media::{MediaId, MediaPosition, MediaProvider, MediaTick, VideoFrame};
use blitz_traits::net::Bytes;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(feature = "video")]
mod dash;
#[cfg(feature = "video")]
mod fetch;
#[cfg(feature = "video")]
mod fmp4;
#[cfg(feature = "video")]
mod sound;
#[cfg(feature = "video")]
mod stream;
#[cfg(feature = "video")]
mod stretch;
#[cfg(feature = "video")]
mod video;

/// How often a playing source reports its position.
const TICK: Duration = Duration::from_millis(250);

enum Command {
    Load {
        id: MediaId,
        bytes: Bytes,
        tick: MediaTick,
    },
    /// A source whose sound is still opening: hold what it is asked meanwhile
    #[cfg(feature = "video")]
    Expect(MediaId),
    /// That sound, opened
    #[cfg(feature = "video")]
    LoadStreamed {
        id: MediaId,
        sound: sound::StreamedSound,
        tick: MediaTick,
        /// Given the sound's clock once it plays
        clock: Arc<LateClock>,
    },
    Play(MediaId),
    Pause(MediaId),
    Seek(MediaId, f64),
    Volume(MediaId, f32),
    Rate(MediaId, f64),
    Unload(MediaId),
}

type Positions = Arc<Mutex<HashMap<MediaId, MediaPosition>>>;

/// Plays `<audio>` and `<video>` sound through the default output. The output
/// opens with the first source; without one, sources load but stay silent.
pub struct RodioMediaProvider {
    commands: Mutex<Sender<Command>>,
    /// Sources with sound, and where each is
    positions: Positions,
    /// Sources with pictures
    #[cfg(feature = "video")]
    videos: Mutex<HashMap<MediaId, video::VideoPlayer>>,
    /// Where streamed sources' segments come from
    #[cfg(feature = "video")]
    fetch: Arc<dyn fetch::Fetch>,
}

impl Default for RodioMediaProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl RodioMediaProvider {
    pub fn new() -> Self {
        let (commands, receiver) = channel();
        let positions = Positions::default();
        let shared = positions.clone();
        std::thread::Builder::new()
            .name("blitz-media".into())
            .spawn(move || run(receiver, shared))
            .expect("the media thread starts");
        Self {
            commands: Mutex::new(commands),
            positions,
            #[cfg(feature = "video")]
            videos: Mutex::default(),
            #[cfg(feature = "video")]
            fetch: Arc::new(fetch::HttpFetch),
        }
    }

    fn send(&self, command: Command) {
        let _ = self.commands.lock().unwrap().send(command);
    }
}

fn decoder(bytes: &Bytes) -> Result<Decoder<Cursor<Bytes>>, String> {
    Decoder::builder()
        .with_byte_len(bytes.len() as u64)
        .with_seekable(true)
        .with_data(Cursor::new(bytes.clone()))
        .build()
        .map_err(|error| error.to_string())
}

#[cfg(feature = "video")]
impl RodioMediaProvider {
    /// A DASH manifest: its H.264 pictures and AAC sound, each fetched a
    /// segment at a time as it plays (see `dash`, `stream`)
    fn load_manifest(&self, id: MediaId, bytes: &Bytes, tick: MediaTick) -> Result<Option<f64>, String> {
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let manifest = dash::parse(text)?;
        let duration = manifest.duration.ok_or("a manifest without a duration")?;
        let pictures = manifest.pictures().cloned();
        let sounds = manifest.sound().cloned();
        if pictures.is_none() && sounds.is_none() {
            return Err("nothing in the manifest plays here (H.264 and AAC do)".into());
        }
        let fetch = self.fetch.clone();
        let clock = Arc::new(LateClock::default());
        let has_sound = sounds.is_some();
        if let Some(representation) = sounds {
            self.positions
                .lock()
                .unwrap()
                .insert(id, MediaPosition::default());
            self.send(Command::Expect(id));
            let (commands, positions, clock, fetch, tick) = (
                self.commands.lock().unwrap().clone(),
                self.positions.clone(),
                clock.clone(),
                fetch.clone(),
                tick.clone(),
            );
            let _ = std::thread::Builder::new()
                .name("blitz-sound-open".into())
                .spawn(move || {
                    match stream::Stream::open(fetch, &representation)
                        .and_then(sound::StreamedSound::start)
                    {
                        Ok(sound) => {
                            let _ = commands.send(Command::LoadStreamed {
                                id,
                                sound,
                                tick,
                                clock,
                            });
                        }
                        // The pictures keep their own time
                        Err(_) => {
                            positions.lock().unwrap().remove(&id);
                            clock.fail();
                        }
                    }
                });
        }
        if let Some(representation) = pictures {
            let size = (representation.width, representation.height);
            let open: video::OpenPictures = Box::new(move || {
                let stream = stream::Stream::open(fetch, &representation)?;
                Ok(Box::new(stream::StreamedPictures::new(stream)?)
                    as Box<dyn video::PictureSource>)
            });
            let player = video::VideoPlayer::start_streamed(
                open,
                size,
                duration,
                tick,
                has_sound.then_some(clock as Arc<dyn video::SoundClock>),
            )?;
            self.videos.lock().unwrap().insert(id, player);
        }
        Ok(Some(duration))
    }
}

/// The sound's clock, once its stream has opened and plays; until then the
/// pictures hold, and if it never can they keep their own time
#[cfg(feature = "video")]
#[derive(Default)]
struct LateClock {
    sound: std::sync::OnceLock<Arc<dyn video::SoundClock>>,
    failed: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "video")]
impl LateClock {
    fn fail(&self) {
        self.failed
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(feature = "video")]
impl video::SoundClock for LateClock {
    fn seconds(&self) -> Option<f64> {
        self.sound.get()?.seconds()
    }

    fn opening(&self) -> bool {
        self.sound.get().is_none() && !self.failed.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl MediaProvider for RodioMediaProvider {
    fn load(&self, id: MediaId, bytes: Bytes, tick: MediaTick) -> Result<Option<f64>, String> {
        #[cfg(feature = "video")]
        if dash::is_manifest(&bytes) {
            return self.load_manifest(id, &bytes, tick);
        }
        // The sound of a video, alone (see `video::sound_alone`)
        #[cfg(feature = "video")]
        let sound_bytes = video::sound_alone(&bytes).unwrap_or_else(|| bytes.clone());
        #[cfg(not(feature = "video"))]
        let sound_bytes = bytes.clone();
        // Probed here, so an undecodable source fails its load
        let sound = decoder(&sound_bytes).map(|decoder| {
            decoder
                .total_duration()
                .map(|duration| duration.as_secs_f64())
        });
        #[cfg(feature = "video")]
        let pictures = video::VideoTrack::parse(&bytes)
            .and_then(|track| video::VideoPlayer::start(track, tick.clone()));
        #[cfg(not(feature = "video"))]
        let pictures: Result<(), String> = Err(String::new());

        let duration = match sound {
            Ok(duration) => {
                self.positions
                    .lock()
                    .unwrap()
                    .insert(id, MediaPosition::default());
                self.send(Command::Load {
                    id,
                    bytes: sound_bytes,
                    tick,
                });
                duration
            }
            // A source with pictures may have no sound
            Err(error) if pictures.is_err() => return Err(error),
            Err(_) => None,
        };
        #[cfg(feature = "video")]
        if let Ok(player) = pictures {
            // The picture track's: an AAC track's length in an MP4 is
            // rounded up to whole frames of 1024 samples
            let duration = Some(player.duration);
            self.videos.lock().unwrap().insert(id, player);
            return Ok(duration);
        }
        Ok(duration)
    }

    fn play(&self, id: MediaId) {
        self.send(Command::Play(id));
        #[cfg(feature = "video")]
        if let Some(player) = self.videos.lock().unwrap().get(&id) {
            player.play();
        }
    }

    fn pause(&self, id: MediaId) {
        self.send(Command::Pause(id));
        #[cfg(feature = "video")]
        if let Some(player) = self.videos.lock().unwrap().get(&id) {
            player.pause();
        }
    }

    fn seek(&self, id: MediaId, seconds: f64) {
        // Answered at once, before the thread gets to it
        if let Some(position) = self.positions.lock().unwrap().get_mut(&id) {
            *position = MediaPosition {
                seconds,
                ended: false,
            };
        }
        self.send(Command::Seek(id, seconds));
        #[cfg(feature = "video")]
        if let Some(player) = self.videos.lock().unwrap().get(&id) {
            player.seek(seconds);
        }
    }

    fn set_volume(&self, id: MediaId, volume: f32) {
        self.send(Command::Volume(id, volume));
    }

    fn set_rate(&self, id: MediaId, rate: f64) {
        self.send(Command::Rate(id, rate));
        #[cfg(feature = "video")]
        if let Some(player) = self.videos.lock().unwrap().get(&id) {
            player.set_rate(rate);
        }
    }

    fn position(&self, id: MediaId) -> Option<MediaPosition> {
        // The sound's clock when there is sound, else the pictures'
        let sound = self.positions.lock().unwrap().get(&id).copied();
        #[cfg(feature = "video")]
        let sound = sound.or_else(|| {
            self.videos
                .lock()
                .unwrap()
                .get(&id)
                .map(video::VideoPlayer::position)
        });
        sound
    }

    fn unload(&self, id: MediaId) {
        self.positions.lock().unwrap().remove(&id);
        self.send(Command::Unload(id));
        #[cfg(feature = "video")]
        self.videos.lock().unwrap().remove(&id);
    }

    fn video_size(&self, _id: MediaId) -> Option<(u32, u32)> {
        #[cfg(feature = "video")]
        return self
            .videos
            .lock()
            .unwrap()
            .get(&_id)
            .map(|player| player.size);
        #[cfg(not(feature = "video"))]
        None
    }

    fn video_frame(&self, _id: MediaId) -> Option<VideoFrame> {
        #[cfg(feature = "video")]
        return self.videos.lock().unwrap().get(&_id)?.frame();
        #[cfg(not(feature = "video"))]
        None
    }
}

/// What a track plays
enum Sound {
    /// A whole file
    Whole(Bytes),
    /// A stream fetched as it plays
    #[cfg(feature = "video")]
    Streamed(sound::StreamedSound),
}

/// A loaded source on the media thread
struct Track {
    player: Player,
    sound: Sound,
    tick: MediaTick,
    /// Asked to play (and not run out)
    playing: bool,
}

impl Track {
    /// Queue the source again after it ran out, at `seconds`
    fn requeue(&self, seconds: f64) {
        match &self.sound {
            Sound::Whole(bytes) => {
                if let Ok(decoder) = decoder(bytes) {
                    self.player.append(decoder);
                    let _ = self.player.try_seek(Duration::from_secs_f64(seconds));
                }
            }
            #[cfg(feature = "video")]
            Sound::Streamed(sound) => {
                sound.seek(seconds);
                self.player.append(sound.source());
            }
        }
    }

    fn seconds(&self) -> f64 {
        match &self.sound {
            Sound::Whole(_) => self.player.get_pos().as_secs_f64(),
            #[cfg(feature = "video")]
            Sound::Streamed(sound) => sound.seconds(),
        }
    }
}

/// What a source whose sound is still opening was asked meanwhile
#[derive(Default)]
struct Waiting {
    playing: bool,
    seek: Option<f64>,
    volume: Option<f32>,
    rate: Option<f64>,
}

fn run(commands: Receiver<Command>, positions: Positions) {
    let mut output: Option<MixerDeviceSink> = None;
    let mut tracks: HashMap<MediaId, Track> = HashMap::new();
    let mut waiting: HashMap<MediaId, Waiting> = HashMap::new();
    loop {
        let wait = if tracks.values().any(|track| track.playing) {
            TICK
        } else {
            Duration::from_secs(3600)
        };
        match commands.recv_timeout(wait) {
            Ok(command) => apply(command, &mut output, &mut tracks, &mut waiting, &positions),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let mut positions = positions.lock().unwrap();
        for (id, track) in &mut tracks {
            if !track.playing {
                continue;
            }
            let ended = track.player.empty();
            if ended {
                track.playing = false;
            }
            if let Some(position) = positions.get_mut(id) {
                *position = MediaPosition {
                    seconds: track.seconds(),
                    ended,
                };
            }
            (track.tick)();
        }
    }
}

fn open_output(output: &mut Option<MixerDeviceSink>) {
    if output.is_none() {
        *output = DeviceSinkBuilder::open_default_sink().ok().map(|mut sink| {
            sink.log_on_drop(false);
            sink
        });
    }
}

#[cfg_attr(not(feature = "video"), allow(unused_variables))]
fn apply(
    command: Command,
    output: &mut Option<MixerDeviceSink>,
    tracks: &mut HashMap<MediaId, Track>,
    waiting: &mut HashMap<MediaId, Waiting>,
    positions: &Positions,
) {
    // Held for a source whose sound has not opened yet
    if let Some(held) = match &command {
        Command::Play(id)
        | Command::Pause(id)
        | Command::Seek(id, _)
        | Command::Volume(id, _)
        | Command::Rate(id, _) => {
            waiting.get_mut(id)
        }
        _ => None,
    } {
        match command {
            Command::Play(_) => held.playing = true,
            Command::Pause(_) => held.playing = false,
            Command::Seek(_, seconds) => held.seek = Some(seconds),
            Command::Volume(_, volume) => held.volume = Some(volume),
            Command::Rate(_, rate) => held.rate = Some(rate),
            _ => {}
        }
        return;
    }
    match command {
        #[cfg(feature = "video")]
        Command::Expect(id) => {
            waiting.insert(id, Waiting::default());
        }
        #[cfg(feature = "video")]
        Command::LoadStreamed {
            id,
            sound,
            tick,
            clock,
        } => {
            // Unloaded while it opened
            let Some(held) = waiting.remove(&id) else { return };
            open_output(output);
            let Some(output) = output else {
                // No output: the pictures keep their own time
                positions.lock().unwrap().remove(&id);
                clock.fail();
                return;
            };
            let _ = clock.sound.set(sound.clock());
            let player = Player::connect_new(output.mixer());
            player.pause();
            if let Some(rate) = held.rate {
                sound.set_rate(rate);
            }
            if let Some(seconds) = held.seek {
                sound.seek(seconds);
            }
            player.append(sound.source());
            if let Some(volume) = held.volume {
                player.set_volume(volume);
            }
            if held.playing {
                player.play();
            }
            tracks.insert(
                id,
                Track {
                    player,
                    sound: Sound::Streamed(sound),
                    tick,
                    playing: held.playing,
                },
            );
        }
        Command::Load { id, bytes, tick } => {
            open_output(output);
            let Some(output) = output else { return };
            let player = Player::connect_new(output.mixer());
            player.pause();
            let Ok(decoder) = decoder(&bytes) else { return };
            player.append(decoder);
            tracks.insert(
                id,
                Track {
                    player,
                    sound: Sound::Whole(bytes),
                    tick,
                    playing: false,
                },
            );
        }
        Command::Play(id) => {
            if let Some(track) = tracks.get_mut(&id) {
                if track.player.empty() {
                    track.requeue(0.0);
                }
                track.player.play();
                track.playing = true;
            }
        }
        Command::Pause(id) => {
            if let Some(track) = tracks.get_mut(&id) {
                track.player.pause();
                track.playing = false;
            }
        }
        Command::Seek(id, seconds) => {
            if let Some(track) = tracks.get_mut(&id) {
                if track.player.empty() {
                    track.requeue(seconds);
                } else {
                    let _ = track.player.try_seek(Duration::from_secs_f64(seconds));
                }
            }
        }
        Command::Volume(id, volume) => {
            if let Some(track) = tracks.get_mut(&id) {
                track.player.set_volume(volume);
            }
        }
        Command::Rate(id, rate) => {
            if let Some(track) = tracks.get_mut(&id) {
                match &track.sound {
                    // rodio's speed resamples: a whole file's pitch follows
                    Sound::Whole(_) => track.player.set_speed(rate as f32),
                    #[cfg(feature = "video")]
                    Sound::Streamed(sound) => sound.set_rate(rate),
                }
            }
        }
        Command::Unload(id) => {
            waiting.remove(&id);
            if let Some(track) = tracks.remove(&id) {
                track.player.stop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// `seconds` of a quiet 440 Hz tone as a 16-bit mono WAV at 8 kHz
    fn wav(seconds: f64) -> Bytes {
        let rate = 8000u32;
        let samples: Vec<i16> = (0..(seconds * f64::from(rate)) as u32)
            .map(|i| {
                let t = f64::from(i) / f64::from(rate);
                ((t * 440.0 * std::f64::consts::TAU).sin() * 2000.0) as i16
            })
            .collect();
        let data_len = (samples.len() * 2) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for sample in samples {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out.into()
    }

    fn no_tick() -> MediaTick {
        Arc::new(|| {})
    }

    #[test]
    fn a_load_reports_the_duration_and_rejects_what_is_not_audio() {
        let provider = RodioMediaProvider::new();
        let duration = provider.load(1, wav(0.5), no_tick()).unwrap();
        assert!((duration.unwrap() - 0.5).abs() < 0.01, "{duration:?}");
        assert!(
            provider
                .load(2, Bytes::from_static(b"not audio"), no_tick())
                .is_err()
        );
        assert_eq!(provider.position(1), Some(MediaPosition::default()));
        provider.unload(1);
        assert_eq!(provider.position(1), None);
    }

    /// An MP4 with sound and pictures plays both; one without sound still
    /// loads, timed by its pictures.
    #[cfg(feature = "video")]
    #[test]
    fn a_video_loads_with_or_without_sound() {
        let read = |name: &str| -> Bytes {
            let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
            std::fs::read(path).unwrap().into()
        };
        let provider = RodioMediaProvider::new();
        let duration = provider.load(1, read("clip.mp4"), no_tick()).unwrap();
        assert!((duration.unwrap() - 2.0).abs() < 0.05, "{duration:?}");
        assert_eq!(provider.video_size(1), Some((160, 120)));
        let duration = provider.load(2, read("silent.mp4"), no_tick()).unwrap();
        assert!((duration.unwrap() - 1.0).abs() < 0.05, "{duration:?}");
        assert!(provider.positions.lock().unwrap().get(&2).is_none());
        assert_eq!(provider.position(2), Some(MediaPosition::default()));
        let start = std::time::Instant::now();
        while provider.video_frame(2).is_none() && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(provider.video_frame(2).is_some());
        provider.unload(2);
        assert_eq!(provider.video_frame(2).map(|frame| frame.serial), None);
    }

    /// The sound of an MP4 with pictures plays to its end (rodio alone gave
    /// up at the first video packet, 0.05 s in).
    #[cfg(feature = "video")]
    #[test]
    #[ignore = "needs an audio output device"]
    fn a_video_with_sound_plays_to_its_end() {
        let path = format!("{}/tests/data/clip.mp4", env!("CARGO_MANIFEST_DIR"));
        let provider = RodioMediaProvider::new();
        provider
            .load(1, std::fs::read(path).unwrap().into(), no_tick())
            .unwrap();
        provider.play(1);
        std::thread::sleep(Duration::from_millis(1500));
        let playing = provider.position(1).unwrap();
        assert!(playing.seconds > 1.2 && !playing.ended, "{playing:?}");
        std::thread::sleep(Duration::from_millis(1000));
        assert!(provider.position(1).unwrap().ended);
    }

    /// Plays a second of tone: the position moves, ticks arrive, and it ends.
    #[test]
    #[ignore = "needs an audio output device"]
    fn playing_moves_the_position_and_ticks_until_it_ends() {
        let provider = RodioMediaProvider::new();
        let ticks = Arc::new(AtomicUsize::new(0));
        let counted = ticks.clone();
        let tick: MediaTick = Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        provider.load(1, wav(1.0), tick).unwrap();
        provider.play(1);
        std::thread::sleep(Duration::from_millis(600));
        let halfway = provider.position(1).unwrap();
        assert!(halfway.seconds > 0.2 && !halfway.ended, "{halfway:?}");
        std::thread::sleep(Duration::from_millis(900));
        let end = provider.position(1).unwrap();
        assert!(end.ended, "{end:?}");
        assert!(ticks.load(Ordering::Relaxed) >= 3);

        // Played again after its end, it starts over
        provider.play(1);
        std::thread::sleep(Duration::from_millis(400));
        let again = provider.position(1).unwrap();
        assert!(!again.ended && again.seconds < 0.8, "{again:?}");
    }

    #[cfg(feature = "video")]
    #[test]
    fn a_manifest_streams_its_pictures() {
        use stream::tests::{SOUND, VIDEO, files};
        let manifest = format!(
            r#"<?xml version="1.0"?>
<MPD type="static" mediaPresentationDuration="PT4S"><Period>
  <AdaptationSet mimeType="video/mp4"><Representation codecs="avc1.4D400C" bandwidth="160000" width="160" height="120" frameRate="30">
    <BaseURL>{VIDEO}</BaseURL><SegmentBase indexRange="776-863"><Initialization range="0-775"/></SegmentBase>
  </Representation></AdaptationSet>
  <AdaptationSet mimeType="audio/mp4"><Representation codecs="mp4a.40.2" bandwidth="64000">
    <BaseURL>{SOUND}</BaseURL><SegmentBase indexRange="732-819"><Initialization range="0-731"/></SegmentBase>
  </Representation></AdaptationSet>
</Period></MPD>"#
        );
        let provider = RodioMediaProvider {
            fetch: files(),
            ..RodioMediaProvider::new()
        };
        let duration = provider
            .load(7, Bytes::from(manifest), no_tick())
            .unwrap();
        assert_eq!(duration, Some(4.0));
        assert_eq!(provider.video_size(7), Some((160, 120)));
        let started = std::time::Instant::now();
        while provider.video_frame(7).is_none() && started.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(provider.video_frame(7).is_some());
        provider.unload(7);
    }
}
