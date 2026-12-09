//! OpenH264, built from source: the decoder where the platform offers none to
//! us. It handles CABAC and B-frames, holding pictures back to give them out
//! in presentation order.

use super::{Picture, PictureInfo};
use openh264::OpenH264API;
use openh264::decoder::{DecodedYUV, Decoder as OpenH264, DecoderConfig, Flush};
use openh264::formats::YUVSource;

pub(super) struct Decoder {
    inner: OpenH264,
    /// The times of the pictures given and not yet out. Pictures come out in
    /// presentation order, so each takes the earliest.
    pending: Vec<f64>,
}

impl Decoder {
    pub(super) fn new(track: &PictureInfo) -> Result<Self, String> {
        let mut decoder = Self {
            inner: open()?,
            pending: Vec::new(),
        };
        decoder
            .inner
            .decode(&track.parameter_sets)
            .map_err(|error| error.to_string())?;
        Ok(decoder)
    }

    /// Decode one access unit (Annex B) shown at `pts`
    pub(super) fn decode(&mut self, data: &[u8], pts: f64) -> Result<Vec<Picture>, String> {
        self.pending.push(pts);
        match self.inner.decode(data) {
            Ok(out) => Ok(out
                .map(|yuv| picture(&yuv, earliest(&mut self.pending)))
                .into_iter()
                .collect()),
            Err(error) => {
                self.pending.pop();
                Err(error.to_string())
            }
        }
    }

    /// Pictures finished since the last call: none, as OpenH264 gives them out
    /// from `decode`
    pub(super) fn poll(&mut self) -> Vec<Picture> {
        Vec::new()
    }

    /// The pictures still held back, at the end of the track
    pub(super) fn finish(&mut self) -> Vec<Picture> {
        let Ok(rest) = self.inner.flush_remaining() else {
            return Vec::new();
        };
        rest.iter()
            .map(|yuv| picture(yuv, earliest(&mut self.pending)))
            .collect()
    }

    /// Forget everything given so far, to start again at a sync sample
    pub(super) fn reset(&mut self, track: &PictureInfo) -> Result<(), String> {
        *self = Self::new(track)?;
        Ok(())
    }
}

fn open() -> Result<OpenH264, String> {
    OpenH264::with_api_config(
        OpenH264API::from_source(),
        // Flushing after each call would give out a picture before the
        // B-frames that come before it
        DecoderConfig::new().flush_after_decode(Flush::NoFlush),
    )
    .map_err(|error| error.to_string())
}

fn earliest(pending: &mut Vec<f64>) -> f64 {
    let Some((index, _)) = pending.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)) else {
        return 0.0;
    };
    pending.swap_remove(index)
}

fn picture(yuv: &DecodedYUV<'_>, pts: f64) -> Picture {
    let (width, height) = yuv.dimensions();
    let mut rgba = vec![0; width * height * 4];
    yuv.write_rgba8(&mut rgba);
    Picture {
        pts,
        width: width as u32,
        height: height as u32,
        rgba,
    }
}
