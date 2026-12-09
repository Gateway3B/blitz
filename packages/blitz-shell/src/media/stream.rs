//! A fragmented MP4 track played while it downloads: segments are fetched a
//! little ahead of the one being decoded, each on its own short thread, and
//! dropped once passed.

use super::dash::Representation;
use super::fetch::Fetch;
use super::fmp4::{Index, Segment};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Segments fetched beyond the one in use (YouTube's are about five seconds)
const AHEAD: usize = 2;
/// How long to wait for one segment before calling the stream broken
const SEGMENT_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Cache {
    ready: HashMap<usize, Result<Arc<Segment>, String>>,
    pending: HashSet<usize>,
}

/// One representation of a manifest, opened
#[derive(Clone)]
pub(super) struct Stream {
    pub(super) index: Arc<Index>,
    url: Arc<str>,
    fetch: Arc<dyn Fetch>,
    cache: Arc<(Mutex<Cache>, Condvar)>,
}

impl Stream {
    /// Fetch the representation's index. Blocks: call it off the page's thread.
    pub(super) fn open(fetch: Arc<dyn Fetch>, representation: &Representation) -> Result<Self, String> {
        let index = Index::open(
            fetch.as_ref(),
            &representation.url,
            representation.init,
            representation.index,
        )?;
        Ok(Self {
            index: Arc::new(index),
            url: representation.url.as_str().into(),
            fetch,
            cache: Arc::default(),
        })
    }

    /// Segment `number`, waiting for it, with the next few on their way
    pub(super) fn segment(&self, number: usize) -> Result<Arc<Segment>, String> {
        for ahead in number..=number + AHEAD {
            self.prefetch(ahead);
        }
        let (lock, changed) = &*self.cache;
        let mut cache = lock.lock().unwrap();
        // What is behind, or far ahead after a seek back, is not needed
        let keep = number.saturating_sub(1)..=number + AHEAD;
        cache.ready.retain(|held, _| keep.contains(held));
        loop {
            if let Some(result) = cache.ready.get(&number) {
                let result = result.clone();
                if result.is_err() {
                    // Asked again later, it is fetched again
                    cache.ready.remove(&number);
                }
                return result;
            }
            if !cache.pending.contains(&number) {
                return Err("the segment was dropped".into());
            }
            let (next, timeout) = changed.wait_timeout(cache, SEGMENT_TIMEOUT).unwrap();
            cache = next;
            if timeout.timed_out() {
                return Err("a segment took too long".into());
            }
        }
    }

    fn prefetch(&self, number: usize) {
        if number >= self.index.segments.len() {
            return;
        }
        {
            let mut cache = self.cache.0.lock().unwrap();
            if cache.ready.contains_key(&number) || !cache.pending.insert(number) {
                return;
            }
        }
        let stream = self.clone();
        let spawned = std::thread::Builder::new()
            .name("blitz-media-fetch".into())
            .spawn(move || {
                let result = stream
                    .index
                    .fetch_segment(stream.fetch.as_ref(), &stream.url, number)
                    .map(Arc::new);
                let (lock, changed) = &*stream.cache;
                let mut cache = lock.lock().unwrap();
                cache.pending.remove(&number);
                cache.ready.insert(number, result);
                changed.notify_all();
            });
        if spawned.is_err() {
            self.cache.0.lock().unwrap().pending.remove(&number);
        }
    }
}

/// Walks a stream's samples in decoding order
pub(super) struct Samples {
    pub(super) stream: Stream,
    segment: usize,
    sample: usize,
    current: Option<Arc<Segment>>,
    /// Skip to a sync sample: decoding starts again there after a seek
    want_sync: bool,
}

impl Samples {
    pub(super) fn new(stream: Stream) -> Self {
        Self {
            stream,
            segment: 0,
            sample: 0,
            current: None,
            want_sync: true,
        }
    }

    /// Start again at the segment holding `seconds`, from its first sync
    /// sample (an on-demand stream's segments start with one)
    pub(super) fn seek(&mut self, seconds: f64) {
        self.segment = self.stream.index.segment_at(seconds);
        self.sample = 0;
        self.current = None;
        self.want_sync = true;
    }

    /// The next sample: its segment and number there. `None` at the end, or
    /// when a segment cannot be had.
    pub(super) fn next(&mut self) -> Option<(Arc<Segment>, usize)> {
        loop {
            if self.segment >= self.stream.index.segments.len() {
                return None;
            }
            let segment = match &self.current {
                Some(segment) => segment.clone(),
                None => match self.stream.segment(self.segment) {
                    Ok(segment) => {
                        self.current = Some(segment.clone());
                        segment
                    }
                    Err(_) => return None,
                },
            };
            if self.sample < segment.samples.len() {
                self.sample += 1;
                if self.want_sync && !segment.samples[self.sample - 1].sync {
                    continue;
                }
                self.want_sync = false;
                return Some((segment, self.sample - 1));
            }
            self.segment += 1;
            self.sample = 0;
            self.current = None;
        }
    }
}

/// The H.264 pictures of a stream, for the video's decoder
pub(super) struct StreamedPictures {
    samples: Samples,
    info: super::video::PictureInfo,
    length_size: usize,
}

impl StreamedPictures {
    pub(super) fn new(stream: Stream) -> Result<Self, String> {
        let super::fmp4::Media::Pictures {
            width,
            height,
            parameter_sets,
            length_size,
        } = stream.index.media.clone()
        else {
            return Err("not an H.264 track".into());
        };
        Ok(Self {
            samples: Samples::new(stream),
            info: super::video::PictureInfo {
                parameter_sets,
                width,
                height,
            },
            length_size,
        })
    }
}

impl super::video::PictureSource for StreamedPictures {
    fn info(&self) -> &super::video::PictureInfo {
        &self.info
    }

    fn seek(&mut self, seconds: f64) {
        self.samples.seek(seconds);
    }

    fn next(&mut self) -> Option<(f64, Vec<u8>)> {
        let (segment, number) = self.samples.next()?;
        Some((
            segment.samples[number].pts,
            super::video::annex_b(segment.data(number), self.length_size),
        ))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::media::dash::Representation;
    use crate::media::fetch::memory::MemoryFetch;
    use crate::media::fmp4::Media;
    use crate::media::video::PictureSource;

    pub(in crate::media) const VIDEO: &str = "https://media.example/dash-video.mp4";
    pub(in crate::media) const SOUND: &str = "https://media.example/dash-sound.m4a";

    /// Four seconds of ffmpeg's `testsrc2` at 160x120 and 30 fps (H.264 Main,
    /// B-frames, a key frame a second) and of a 440 Hz tone (AAC-LC, mono),
    /// each fragmented a second at a time with a `sidx` (`-movflags
    /// +dash+global_sidx`)
    pub(in crate::media) fn files() -> Arc<MemoryFetch> {
        let mut fetch = MemoryFetch::default();
        for (url, name) in [(VIDEO, "dash-video.mp4"), (SOUND, "dash-sound.m4a")] {
            let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
            fetch
                .files
                .insert(url.to_string(), std::fs::read(path).unwrap().into());
        }
        Arc::new(fetch)
    }

    pub(in crate::media) fn representation(url: &str, init: (u64, u64), index: (u64, u64)) -> Representation {
        Representation {
            url: url.to_string(),
            mime: String::new(),
            codecs: String::new(),
            bandwidth: 0,
            width: 0,
            height: 0,
            frame_rate: 0.0,
            init: Some(init),
            index,
        }
    }

    pub(in crate::media) fn video_stream(fetch: Arc<MemoryFetch>) -> Stream {
        Stream::open(fetch, &representation(VIDEO, (0, 775), (776, 863))).unwrap()
    }

    #[test]
    fn the_index_lists_one_second_segments() {
        let fetch = files();
        let stream = video_stream(fetch.clone());
        let index = &stream.index;
        assert!(matches!(index.media, Media::Pictures { width: 160, height: 120, .. }));
        assert_eq!(index.segments.len(), 4);
        for (number, segment) in index.segments.iter().enumerate() {
            assert!((segment.start - number as f64).abs() < 0.01, "{segment:?}");
        }
        assert!((index.duration() - 4.0).abs() < 0.05);
        assert_eq!(index.segment_at(2.5), 2);
        // The moov and sidx came in one request
        assert_eq!(fetch.requests.lock().unwrap().len(), 1);

        let first = stream.segment(0).unwrap();
        assert_eq!(first.samples.len(), 30);
        assert!(first.samples[0].sync);
        assert_eq!(first.samples.iter().filter(|sample| sample.sync).count(), 1);
        let mut times: Vec<f64> = first.samples.iter().map(|sample| sample.pts).collect();
        times.sort_by(f64::total_cmp);
        for (frame, pts) in times.iter().enumerate() {
            assert!((pts - frame as f64 / 30.0).abs() < 0.002, "{frame}: {pts}");
        }
        // The next segments were fetched ahead
        let requested = fetch.requests.lock().unwrap().len();
        assert!(requested >= 2, "{requested}");
    }

    #[test]
    fn samples_walk_every_segment_and_seek_to_a_segments_start() {
        let mut pictures = StreamedPictures::new(video_stream(files())).unwrap();
        assert_eq!(pictures.info().width, 160);
        let mut count = 0;
        while let Some((_, data)) = pictures.next() {
            assert_eq!(&data[..4], &[0, 0, 0, 1]);
            count += 1;
        }
        assert_eq!(count, 120);
        pictures.seek(2.4);
        let (pts, _) = pictures.next().unwrap();
        assert!((pts - 2.0).abs() < 0.002, "{pts}");
    }
}
