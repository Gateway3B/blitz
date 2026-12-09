//! Fragmented MP4 files read a segment at a time: the `moov` and `sidx` at
//! the start, then each segment's `moof` and `mdat` when it is due.

use super::fetch::Fetch;
use blitz_traits::net::Bytes;
use std::io::Cursor;
use std::ops::Range;

/// The `sample_is_non_sync_sample` bit of a sample's flags
const NON_SYNC: u32 = 0x0001_0000;
/// `tfhd`: sample data offsets count from the `moof`
const BASE_IS_MOOF: u32 = 0x0002_0000;

/// What the stream holds, from its `moov`
#[derive(Clone, Debug)]
pub(super) enum Media {
    Pictures {
        width: u32,
        height: u32,
        /// SPS and PPS, each with a start code
        parameter_sets: Vec<u8>,
        /// Bytes in each NAL unit's length prefix
        length_size: usize,
    },
    Sound {
        sample_rate: u32,
        channels: u16,
        /// The AudioSpecificConfig
        config: Vec<u8>,
    },
}

/// One fragmented track: what it is, and where its segments are
#[derive(Clone, Debug)]
pub(super) struct Index {
    pub(super) media: Media,
    pub(super) timescale: u32,
    /// The edit list's start, in `timescale` units
    start: i64,
    default_duration: u32,
    default_size: u32,
    default_flags: u32,
    pub(super) segments: Vec<SegmentRef>,
}

/// Where one segment is, in time and in the file
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SegmentRef {
    /// Seconds
    pub(super) start: f64,
    pub(super) end: f64,
    pub(super) offset: u64,
    pub(super) size: u64,
}

/// One coded sample of a segment
#[derive(Clone, Debug)]
pub(super) struct Sample {
    /// Seconds, in presentation order
    pub(super) pts: f64,
    pub(super) sync: bool,
    /// Within the segment's bytes
    pub(super) range: Range<usize>,
}

/// A fetched segment and its samples, in decoding order
pub(super) struct Segment {
    pub(super) bytes: Bytes,
    pub(super) samples: Vec<Sample>,
}

/// A box's type, and where its body and its end are
struct BoxAt {
    name: [u8; 4],
    body: usize,
    end: usize,
}

/// The box at `at`, if it is whole within `bytes`
fn box_at(bytes: &[u8], at: usize) -> Option<BoxAt> {
    let header = bytes.get(at..at + 8)?;
    let size = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
    let name = header[4..8].try_into().ok()?;
    let (size, body) = match size {
        0 => (bytes.len() - at, at + 8),
        1 => {
            let large = bytes.get(at + 8..at + 16)?;
            (u64::from_be_bytes(large.try_into().ok()?) as usize, at + 16)
        }
        size => (size, at + 8),
    };
    let end = at.checked_add(size)?;
    (size >= body - at && end <= bytes.len()).then_some(BoxAt { name, body, end })
}

/// Read a box with the `mp4` crate's parser for it
fn read_box<T>(bytes: &[u8], found: &BoxAt) -> Result<T, String>
where
    for<'a> T: mp4::ReadBox<&'a mut Cursor<&'a [u8]>>,
{
    let mut cursor = Cursor::new(&bytes[..found.end]);
    cursor.set_position(found.body as u64);
    let size = (found.end - (found.body - 8)) as u64;
    T::read_box(&mut cursor, size).map_err(|error| error.to_string())
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

impl Index {
    /// Fetch and read the start of `url`: its `moov` (at `init`, else from
    /// the file's start) and its `sidx` (at `index`), in one request.
    pub(super) fn open(
        fetch: &dyn Fetch,
        url: &str,
        init: Option<(u64, u64)>,
        index: (u64, u64),
    ) -> Result<Self, String> {
        let from = init.map_or(0, |(start, _)| start).min(index.0);
        let to = init.map_or(index.1, |(_, end)| end).max(index.1);
        let bytes = fetch.range(url, from, to)?;
        Self::read(&bytes, from)
    }

    /// Read the boxes in `bytes`, which start at `offset` in the file
    fn read(bytes: &[u8], offset: u64) -> Result<Self, String> {
        let mut moov = None;
        let mut segments = None;
        let mut at = 0;
        while let Some(found) = box_at(bytes, at) {
            match &found.name {
                b"moov" => moov = Some(read_box::<mp4::MoovBox>(bytes, &found)?),
                b"sidx" if segments.is_none() => {
                    segments = Some(read_sidx(&bytes[found.body..found.end], offset + found.end as u64)?)
                }
                _ => {}
            }
            at = found.end;
        }
        let moov = moov.ok_or("no moov")?;
        let segments = segments.ok_or("no sidx")?;
        let trak = moov.traks.first().ok_or("no track")?;
        let trex = moov
            .mvex
            .as_ref()
            .map(|mvex| mvex.trex.clone())
            .unwrap_or_default();
        let stsd = &trak.mdia.minf.stbl.stsd;
        let media = if let Some(avc1) = &stsd.avc1 {
            let mut parameter_sets = Vec::new();
            for nal in avc1
                .avcc
                .sequence_parameter_sets
                .iter()
                .chain(&avc1.avcc.picture_parameter_sets)
            {
                parameter_sets.extend_from_slice(&[0, 0, 0, 1]);
                parameter_sets.extend_from_slice(&nal.bytes);
            }
            Media::Pictures {
                width: u32::from(avc1.width),
                height: u32::from(avc1.height),
                parameter_sets,
                length_size: usize::from(avc1.avcc.length_size_minus_one & 3) + 1,
            }
        } else if let Some(mp4a) = &stsd.mp4a {
            let specific = &mp4a
                .esds
                .as_ref()
                .ok_or("no esds")?
                .es_desc
                .dec_config
                .dec_specific;
            let sample_rate = *FREQUENCIES
                .get(usize::from(specific.freq_index))
                .ok_or("unknown sampling frequency")?;
            // AudioSpecificConfig: object type, frequency index, channels
            let config = (u16::from(specific.profile) << 11)
                | (u16::from(specific.freq_index) << 7)
                | (u16::from(specific.chan_conf) << 3);
            Media::Sound {
                sample_rate,
                channels: u16::from(specific.chan_conf).max(1),
                config: config.to_be_bytes().to_vec(),
            }
        } else {
            return Err("neither H.264 nor AAC".into());
        };
        let start = trak
            .edts
            .as_ref()
            .and_then(|edts| edts.elst.as_ref())
            .and_then(|elst| elst.entries.iter().find(|entry| entry.media_time != u64::MAX))
            .map_or(0, |entry| entry.media_time as i64);
        Ok(Self {
            media,
            timescale: trak.mdia.mdhd.timescale.max(1),
            start,
            default_duration: trex.default_sample_duration,
            default_size: trex.default_sample_size,
            default_flags: trex.default_sample_flags,
            segments,
        })
    }

    #[cfg(test)]
    pub(super) fn duration(&self) -> f64 {
        self.segments.last().map_or(0.0, |segment| segment.end)
    }

    /// The segment that holds `seconds` (the last one past the end)
    pub(super) fn segment_at(&self, seconds: f64) -> usize {
        self.segments
            .iter()
            .rposition(|segment| segment.start <= seconds + 1e-6)
            .unwrap_or(0)
    }
}

/// AAC's sampling frequencies, by index
const FREQUENCIES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

/// A `sidx` body: its segments, counted from `anchor` (the file offset just
/// past the box)
fn read_sidx(body: &[u8], anchor: u64) -> Result<Vec<SegmentRef>, String> {
    let bad = || "a broken sidx".to_string();
    let version = *body.first().ok_or_else(bad)?;
    let timescale = f64::from(be_u32(body, 8).ok_or_else(bad)?.max(1));
    let (earliest, first_offset, at) = if version == 0 {
        (
            u64::from(be_u32(body, 12).ok_or_else(bad)?),
            u64::from(be_u32(body, 16).ok_or_else(bad)?),
            20,
        )
    } else {
        (
            be_u64(body, 12).ok_or_else(bad)?,
            be_u64(body, 20).ok_or_else(bad)?,
            28,
        )
    };
    let count = u16::from_be_bytes(
        body.get(at + 2..at + 4)
            .ok_or_else(bad)?
            .try_into()
            .map_err(|_| bad())?,
    );
    let mut segments = Vec::with_capacity(usize::from(count));
    let mut offset = anchor + first_offset;
    let mut time = earliest;
    for reference in 0..usize::from(count) {
        let entry = at + 4 + reference * 12;
        let size = be_u32(body, entry).ok_or_else(bad)?;
        if size & 0x8000_0000 != 0 {
            return Err("a sidx that points at other sidx boxes".into());
        }
        let duration = u64::from(be_u32(body, entry + 4).ok_or_else(bad)?);
        let size = u64::from(size);
        segments.push(SegmentRef {
            start: time as f64 / timescale,
            end: (time + duration) as f64 / timescale,
            offset,
            size,
        });
        offset += size;
        time += duration;
    }
    Ok(segments)
}

impl Index {
    /// Fetch segment `number` and list its samples
    pub(super) fn fetch_segment(
        &self,
        fetch: &dyn Fetch,
        url: &str,
        number: usize,
    ) -> Result<Segment, String> {
        let segment = self.segments.get(number).ok_or("no such segment")?;
        let bytes = fetch.range(url, segment.offset, segment.offset + segment.size - 1)?;
        self.read_segment(bytes, segment)
    }

    /// The samples of a segment's `moof` and `mdat` pairs
    fn read_segment(&self, bytes: Bytes, segment: &SegmentRef) -> Result<Segment, String> {
        let timescale = f64::from(self.timescale);
        let mut samples = Vec::new();
        let mut at = 0;
        // Decoding time where no `tfdt` says, continuing from the last run
        let mut dts = (segment.start * timescale).round() as u64;
        while let Some(found) = box_at(&bytes, at) {
            if &found.name == b"moof" {
                let moof = read_box::<mp4::MoofBox>(&bytes, &found)?;
                let moof_start = found.body - 8;
                for traf in &moof.trafs {
                    let tfhd = &traf.tfhd;
                    let Some(trun) = &traf.trun else { continue };
                    if let Some(tfdt) = &traf.tfdt {
                        dts = tfdt.base_media_decode_time;
                    }
                    let base = match tfhd.base_data_offset {
                        Some(absolute) if tfhd.flags & BASE_IS_MOOF == 0 => {
                            absolute.saturating_sub(segment.offset) as usize
                        }
                        _ => moof_start,
                    };
                    let mut data =
                        (base as i64 + i64::from(trun.data_offset.unwrap_or(0))).max(0) as usize;
                    for sample in 0..trun.sample_count as usize {
                        let size = trun
                            .sample_sizes
                            .get(sample)
                            .copied()
                            .or(tfhd.default_sample_size)
                            .unwrap_or(self.default_size) as usize;
                        let duration = trun
                            .sample_durations
                            .get(sample)
                            .copied()
                            .or(tfhd.default_sample_duration)
                            .unwrap_or(self.default_duration);
                        let flags = trun
                            .first_sample_flags
                            .filter(|_| sample == 0)
                            .or_else(|| trun.sample_flags.get(sample).copied())
                            .or(tfhd.default_sample_flags)
                            .unwrap_or(self.default_flags);
                        // Version 1 offsets are signed; version 0 ones small
                        let offset = trun.sample_cts.get(sample).map_or(0, |cts| *cts as i32);
                        let end = data + size;
                        if end > bytes.len() {
                            return Err("a sample past the segment's end".into());
                        }
                        let pts = dts as i64 + i64::from(offset) - self.start;
                        samples.push(Sample {
                            pts: (pts as f64 / timescale).max(0.0),
                            sync: matches!(self.media, Media::Sound { .. })
                                || flags & NON_SYNC == 0,
                            range: data..end,
                        });
                        data = end;
                        dts += u64::from(duration);
                    }
                }
            }
            at = found.end;
        }
        if samples.is_empty() {
            return Err("a segment without samples".into());
        }
        // The `sidx` gives each segment's earliest presentation time. A file
        // without an edit list (ffmpeg's fragments) has its pictures start
        // later by the B-frames' delay; they are put back on the index's
        // timeline, which seeking and the other stream follow.
        let earliest = samples.iter().map(|sample| sample.pts).fold(f64::MAX, f64::min);
        let shift = segment.start - earliest;
        if shift != 0.0 && shift.abs() < 1.0 {
            for sample in &mut samples {
                sample.pts = (sample.pts + shift).max(0.0);
            }
        }
        Ok(Segment { bytes, samples })
    }
}

impl Segment {
    /// Sample `index`'s bytes
    pub(super) fn data(&self, index: usize) -> &[u8] {
        &self.bytes[self.samples[index].range.clone()]
    }
}
