//! A [`MediaProvider`] that plays through the system's default audio output
//! with rodio: MP3, AAC in MP4, Vorbis in Ogg, WAV and FLAC.
//!
//! One thread owns the output and every source's player (an output is not
//! `Send` on every platform). Calls send it commands and return at once; it
//! records where each source is, and ticks the document while any plays.

use blitz_traits::media::{MediaId, MediaPosition, MediaProvider, MediaTick};
use blitz_traits::net::Bytes;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often a playing source reports its position.
const TICK: Duration = Duration::from_millis(250);

enum Command {
    Load {
        id: MediaId,
        bytes: Bytes,
        tick: MediaTick,
    },
    Play(MediaId),
    Pause(MediaId),
    Seek(MediaId, f64),
    Volume(MediaId, f32),
    Unload(MediaId),
}

type Positions = Arc<Mutex<HashMap<MediaId, MediaPosition>>>;

/// Plays `<audio>` and `<video>` sound through the default output. The output
/// opens with the first source; without one, sources load but stay silent.
pub struct RodioMediaProvider {
    commands: Mutex<Sender<Command>>,
    positions: Positions,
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

impl MediaProvider for RodioMediaProvider {
    fn load(&self, id: MediaId, bytes: Bytes, tick: MediaTick) -> Result<Option<f64>, String> {
        // Probed here, so an undecodable source fails its load
        let duration = decoder(&bytes)?
            .total_duration()
            .map(|duration| duration.as_secs_f64());
        self.positions
            .lock()
            .unwrap()
            .insert(id, MediaPosition::default());
        self.send(Command::Load { id, bytes, tick });
        Ok(duration)
    }

    fn play(&self, id: MediaId) {
        self.send(Command::Play(id));
    }

    fn pause(&self, id: MediaId) {
        self.send(Command::Pause(id));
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
    }

    fn set_volume(&self, id: MediaId, volume: f32) {
        self.send(Command::Volume(id, volume));
    }

    fn position(&self, id: MediaId) -> Option<MediaPosition> {
        self.positions.lock().unwrap().get(&id).copied()
    }

    fn unload(&self, id: MediaId) {
        self.positions.lock().unwrap().remove(&id);
        self.send(Command::Unload(id));
    }
}

/// A loaded source on the media thread
struct Track {
    player: Player,
    bytes: Bytes,
    tick: MediaTick,
    /// Asked to play (and not run out)
    playing: bool,
}

impl Track {
    /// Queue the source again after it ran out, at `seconds`
    fn requeue(&self, seconds: f64) {
        if let Ok(decoder) = decoder(&self.bytes) {
            self.player.append(decoder);
            let _ = self.player.try_seek(Duration::from_secs_f64(seconds));
        }
    }
}

fn run(commands: Receiver<Command>, positions: Positions) {
    let mut output: Option<MixerDeviceSink> = None;
    let mut tracks: HashMap<MediaId, Track> = HashMap::new();
    loop {
        let wait = if tracks.values().any(|track| track.playing) {
            TICK
        } else {
            Duration::from_secs(3600)
        };
        match commands.recv_timeout(wait) {
            Ok(command) => apply(command, &mut output, &mut tracks),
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
                    seconds: track.player.get_pos().as_secs_f64(),
                    ended,
                };
            }
            (track.tick)();
        }
    }
}

fn apply(
    command: Command,
    output: &mut Option<MixerDeviceSink>,
    tracks: &mut HashMap<MediaId, Track>,
) {
    match command {
        Command::Load { id, bytes, tick } => {
            if output.is_none() {
                *output = DeviceSinkBuilder::open_default_sink().ok().map(|mut sink| {
                    sink.log_on_drop(false);
                    sink
                });
            }
            let Some(output) = output else { return };
            let player = Player::connect_new(output.mixer());
            player.pause();
            let Ok(decoder) = decoder(&bytes) else { return };
            player.append(decoder);
            tracks.insert(
                id,
                Track {
                    player,
                    bytes,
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
        Command::Unload(id) => {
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
        assert!(provider.load(2, Bytes::from_static(b"not audio"), no_tick()).is_err());
        assert_eq!(provider.position(1), Some(MediaPosition::default()));
        provider.unload(1);
        assert_eq!(provider.position(1), None);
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
}
