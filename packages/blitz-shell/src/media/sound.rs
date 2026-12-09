//! A fragmented AAC track played while it downloads. A thread fetches and
//! decodes a few seconds ahead into a queue; the output pulls from the queue
//! and plays silence when it runs dry, without counting it, so the clock
//! the pictures follow waits for the data too.

use super::fmp4::Media;
use super::stream::{Samples, Stream};
use super::stretch::Stretch;
use super::video::SoundClock;
use rodio::Source;
use rodio::source::SeekError;
use std::collections::VecDeque;
use std::num::NonZero;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_AAC, CodecParameters, DecoderOptions};
use symphonia::core::formats::Packet;

/// Seconds of decoded sound held ahead of the output
const QUEUED_SECONDS: f64 = 4.0;
/// Samples moved from the queue to the output at a time
const CHUNK: usize = 2048;

struct Queue {
    samples: VecDeque<f32>,
    /// The seek these samples follow
    generation: u64,
    /// Every sample of that seek is queued
    finished: bool,
    /// Asked for: a seek to this, with this generation
    wanted: (u64, f64),
    stopped: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
    sample_rate: u32,
    channels: u16,
    /// Where the latest seek went, as `f64` bits
    base: AtomicU64,
    /// Frames played since it, up to the chunk the output is playing
    played: AtomicU64,
    /// That chunk: its frames (none for silence), and when the output took
    /// it, in nanoseconds from `epoch`. The clock moves through it smoothly
    /// rather than a chunk at a time, which made pictures come due in pairs.
    chunk_frames: AtomicU64,
    chunk_taken: AtomicU64,
    epoch: std::time::Instant,
    /// `playbackRate`, as `f64` bits: media seconds per second played
    rate: AtomicU64,
}

impl Shared {
    fn rate(&self) -> f64 {
        f64::from_bits(self.rate.load(Ordering::Relaxed))
    }

    fn seek(&self, seconds: f64) {
        let mut queue = self.queue.lock().unwrap();
        queue.wanted = (queue.wanted.0 + 1, seconds.max(0.0));
        self.base.store(seconds.max(0.0).to_bits(), Ordering::Relaxed);
        self.played.store(0, Ordering::Relaxed);
        self.chunk_frames.store(0, Ordering::Relaxed);
        self.changed.notify_all();
    }
}

/// The sound of a stream, decoding on its own thread until dropped
pub(super) struct StreamedSound {
    shared: Arc<Shared>,
}

impl Drop for StreamedSound {
    fn drop(&mut self) {
        self.shared.queue.lock().unwrap().stopped = true;
        self.shared.changed.notify_all();
    }
}

impl SoundClock for Shared {
    fn seconds(&self) -> Option<f64> {
        let base = f64::from_bits(self.base.load(Ordering::Relaxed));
        let played = self.played.load(Ordering::Relaxed) as f64;
        let rate = f64::from(self.sample_rate);
        // Into the chunk being played: by the time since it was taken, at
        // most its length (a paused output stops at its end)
        let chunk = self.chunk_frames.load(Ordering::Relaxed) as f64;
        let taken = Duration::from_nanos(self.chunk_taken.load(Ordering::Relaxed));
        let into = (self.epoch.elapsed().saturating_sub(taken).as_secs_f64() * rate).min(chunk);
        Some(base + (played + into) * self.rate() / rate)
    }
}

impl StreamedSound {
    /// Start decoding `stream` (an AAC track) from its start, paused
    pub(super) fn start(stream: Stream) -> Result<Self, String> {
        let Media::Sound {
            sample_rate,
            channels,
            config,
        } = stream.index.media.clone()
        else {
            return Err("not a sound track".into());
        };
        let mut parameters = CodecParameters::new();
        parameters
            .for_codec(CODEC_TYPE_AAC)
            .with_sample_rate(sample_rate)
            .with_extra_data(config.into_boxed_slice());
        let decoder = symphonia::default::get_codecs()
            .make(&parameters, &DecoderOptions::default())
            .map_err(|error| error.to_string())?;
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                samples: VecDeque::new(),
                generation: 0,
                finished: false,
                wanted: (1, 0.0),
                stopped: false,
            }),
            changed: Condvar::new(),
            sample_rate,
            channels,
            base: AtomicU64::new(0f64.to_bits()),
            played: AtomicU64::new(0),
            chunk_frames: AtomicU64::new(0),
            chunk_taken: AtomicU64::new(0),
            epoch: std::time::Instant::now(),
            rate: AtomicU64::new(1f64.to_bits()),
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("blitz-sound-decode".into())
            .spawn(move || decode(Samples::new(stream), decoder, &worker))
            .map_err(|error| error.to_string())?;
        Ok(Self { shared })
    }

    /// What the output plays: call again to play it after it ran out
    pub(super) fn source(&self) -> StreamSource {
        StreamSource {
            shared: self.shared.clone(),
            chunk: Vec::with_capacity(CHUNK),
            at: 0,
            counted: false,
        }
    }

    pub(super) fn clock(&self) -> Arc<dyn SoundClock> {
        self.shared.clone()
    }

    pub(super) fn seek(&self, seconds: f64) {
        self.shared.seek(seconds);
    }

    /// Play at `rate` times the recorded speed, keeping the pitch. Sound
    /// already decoded was stretched for the old rate, so decoding starts
    /// again from where it is.
    pub(super) fn set_rate(&self, rate: f64) {
        if self.shared.rate() == rate {
            return;
        }
        let now = self.seconds();
        self.shared.rate.store(rate.to_bits(), Ordering::Relaxed);
        self.shared.seek(now);
    }

    pub(super) fn seconds(&self) -> f64 {
        self.shared.seconds().unwrap_or(0.0)
    }
}

/// The decoding thread: fills the queue from wherever the latest seek went
fn decode(
    mut samples: Samples,
    mut decoder: Box<dyn symphonia::core::codecs::Decoder>,
    shared: &Shared,
) {
    let limit = (QUEUED_SECONDS * f64::from(shared.sample_rate) * f64::from(shared.channels))
        as usize;
    let timescale = f64::from(samples.stream.index.timescale);
    let mut generation = 0;
    // Decoded sound before this is dropped: a seek lands inside a segment
    let mut from = 0.0;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    let mut stretch = Stretch::new(shared.sample_rate, usize::from(shared.channels), 1.0);
    let mut pcm = Vec::new();
    let mut stretched = Vec::new();
    loop {
        {
            let mut queue = shared.queue.lock().unwrap();
            loop {
                if queue.stopped {
                    return;
                }
                if queue.wanted.0 != generation {
                    (generation, from) = queue.wanted;
                    queue.samples.clear();
                    queue.generation = generation;
                    queue.finished = false;
                    samples.seek(from);
                    decoder.reset();
                    stretch = Stretch::new(
                        shared.sample_rate,
                        usize::from(shared.channels),
                        shared.rate(),
                    );
                    break;
                }
                if !queue.finished && queue.samples.len() < limit {
                    break;
                }
                queue = shared.changed.wait(queue).unwrap();
            }
        }
        let Some((segment, number)) = samples.next() else {
            let mut queue = shared.queue.lock().unwrap();
            if queue.generation == generation {
                queue.finished = true;
            }
            shared.changed.notify_all();
            continue;
        };
        let sample = &segment.samples[number];
        let packet = Packet::new_from_slice(0, (sample.pts * timescale) as u64, 0, segment.data(number));
        let Ok(decoded) = decoder.decode(&packet) else {
            continue;
        };
        let spec = *decoded.spec();
        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }
        let buffer = match &mut buffer {
            Some(buffer) if buffer.capacity() >= decoded.capacity() => buffer,
            _ => buffer.insert(SampleBuffer::new(decoded.capacity() as u64, spec)),
        };
        buffer.copy_interleaved_ref(decoded);
        let channels = usize::from(shared.channels);
        let decoded_channels = spec.channels.count().max(1);
        // Frames of this packet that come before the seek's target
        let skip = ((from - sample.pts) * f64::from(shared.sample_rate)).max(0.0) as usize;
        pcm.clear();
        for frame in buffer.samples().chunks_exact(decoded_channels).skip(skip) {
            // Mono doubled, or extra channels dropped, to the output's count
            for channel in 0..channels {
                pcm.push(frame[channel.min(decoded_channels - 1)]);
            }
        }
        stretched.clear();
        stretch.push(&pcm, &mut stretched);
        let mut queue = shared.queue.lock().unwrap();
        if queue.generation != generation || queue.wanted.0 != generation {
            continue;
        }
        queue.samples.extend(stretched.iter().copied());
    }
}

/// The output's side: a rodio source that never runs dry until the stream
/// has ended
pub(super) struct StreamSource {
    shared: Arc<Shared>,
    chunk: Vec<f32>,
    at: usize,
    /// The chunk is sound (counted as played), not silence
    counted: bool,
}

impl StreamSource {
    fn refill(&mut self) -> bool {
        let channels = usize::from(self.shared.channels);
        if self.counted {
            let frames = (self.chunk.len() / channels) as u64;
            self.shared.played.fetch_add(frames, Ordering::Relaxed);
        }
        self.chunk.clear();
        self.at = 0;
        let mut queue = self.shared.queue.lock().unwrap();
        let current = queue.generation == queue.wanted.0;
        if current && !queue.samples.is_empty() {
            let take = queue.samples.len().min(CHUNK) / channels * channels;
            self.chunk.extend(queue.samples.drain(..take.max(channels)));
            self.counted = true;
            let taken = self.shared.epoch.elapsed().as_nanos() as u64;
            self.shared
                .chunk_frames
                .store((self.chunk.len() / channels) as u64, Ordering::Relaxed);
            self.shared.chunk_taken.store(taken, Ordering::Relaxed);
            self.shared.changed.notify_all();
            return true;
        }
        if current && queue.finished {
            return false;
        }
        // Waiting for data: a little silence, not counted
        self.chunk.resize(channels * 256, 0.0);
        self.counted = false;
        self.shared.chunk_frames.store(0, Ordering::Relaxed);
        true
    }
}

impl Iterator for StreamSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.at >= self.chunk.len() && !self.refill() {
            return None;
        }
        self.at += 1;
        Some(self.chunk[self.at - 1])
    }
}

impl Source for StreamSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> rodio::ChannelCount {
        NonZero::new(self.shared.channels).unwrap_or(NonZero::<u16>::MIN)
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        NonZero::new(self.shared.sample_rate).unwrap_or(NonZero::<u32>::MIN)
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }

    fn try_seek(&mut self, position: Duration) -> Result<(), SeekError> {
        self.chunk.clear();
        self.shared.chunk_frames.store(0, Ordering::Relaxed);
        self.at = 0;
        self.counted = false;
        self.shared.seek(position.as_secs_f64());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::stream::tests::{SOUND, files, representation};

    fn sound() -> StreamedSound {
        let stream = Stream::open(files(), &representation(SOUND, (0, 731), (732, 819))).unwrap();
        StreamedSound::start(stream).unwrap()
    }

    /// Pull `seconds` of sound, as the output would, skipping the silence
    /// played while the queue fills
    fn pull(source: &mut StreamSource, seconds: f64) -> Vec<f32> {
        let wanted = (seconds * 44_100.0) as usize;
        let mut out = Vec::new();
        let started = std::time::Instant::now();
        while out.len() < wanted && started.elapsed() < Duration::from_secs(10) {
            let Some(sample) = source.next() else { break };
            if source.counted {
                out.push(sample);
            }
        }
        out
    }

    #[test]
    fn plays_the_tone_counts_only_sound_and_seeks() {
        let sound = sound();
        let mut source = sound.source();
        assert_eq!(source.sample_rate().get(), 44_100);
        assert_eq!(source.channels().get(), 1);
        assert_eq!(sound.seconds(), 0.0);

        let tone = pull(&mut source, 1.0);
        assert_eq!(tone.len(), 44_100);
        // 440 Hz: about 880 sign changes a second, past the encoder's start
        let crossings = tone[4410..]
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count() as f64
            / 0.9;
        assert!((crossings - 880.0).abs() < 20.0, "{crossings}");
        // ffmpeg's `sine` is an eighth of full scale
        assert!(tone[4410..].iter().any(|sample| sample.abs() > 0.1));
        // Counted as each chunk is passed, so within a chunk of what was taken
        assert!((sound.seconds() - 1.0).abs() < 0.05, "{}", sound.seconds());

        source.try_seek(Duration::from_secs_f64(2.5)).unwrap();
        assert_eq!(sound.seconds(), 2.5);
        let rest = pull(&mut source, 10.0);
        // To the end, and no further
        assert!((rest.len() as f64 / 44_100.0 - 1.5).abs() < 0.05, "{}", rest.len());
        assert!(source.next().is_none());
    }

    #[test]
    fn twice_as_fast_keeps_the_tone_and_doubles_the_clock() {
        let sound = sound();
        sound.set_rate(2.0);
        let mut source = sound.source();
        let played = pull(&mut source, 1.0);
        assert_eq!(played.len(), 44_100);
        // A second of output is two of the stream
        assert!((sound.seconds() - 2.0).abs() < 0.1, "{}", sound.seconds());
        let crossings = played[4410..]
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count() as f64
            / 0.9;
        assert!((crossings - 880.0).abs() < 30.0, "{crossings}");
    }
}
