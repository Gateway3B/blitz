//! Android's MediaCodec: the device's own H.264 decoder, in hardware where it
//! has one. Pictures are rendered into an `ImageReader` as YUV 4:2:0 (the one
//! output layout every decoder must offer; its own buffers may be tiled
//! vendor formats) and converted to RGBA here.

use super::{Picture, VideoTrack};
use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};
use ndk::media::media_codec::{
    DequeuedInputBufferResult, DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection,
};
use ndk::media::media_format::MediaFormat;
use std::time::{Duration, Instant};

const END_OF_STREAM: u32 = 4;
/// Pictures the reader holds at once: enough that the decoder never waits on
/// a conversion
const READER_IMAGES: i32 = 4;

pub(super) struct Decoder {
    codec: MediaCodec,
    reader: ImageReader,
    /// Kept so the codec's output surface outlives it
    _window: ndk::native_window::NativeWindow,
    bt709: bool,
}

impl Decoder {
    pub(super) fn new(track: &VideoTrack) -> Result<Self, String> {
        let error = |error: ndk::media_error::MediaError| error.to_string();
        let (width, height) = (track.width as i32, track.height as i32);
        let codec = MediaCodec::from_decoder_type("video/avc").ok_or("no H.264 decoder")?;
        let reader = ImageReader::new(width, height, ImageFormat::YUV_420_888, READER_IMAGES)
            .map_err(error)?;
        let window = reader.window().map_err(error)?;
        let mut format = MediaFormat::new();
        format.set_str("mime", "video/avc");
        format.set_i32("width", width);
        format.set_i32("height", height);
        // SPS and PPS together, with their start codes, as `csd-0`
        format.set_buffer("csd-0", &track.parameter_sets);
        codec
            .configure(&format, Some(&window), MediaCodecDirection::Decoder)
            .map_err(error)?;
        codec.start().map_err(error)?;
        Ok(Self {
            codec,
            reader,
            _window: window,
            // HD is BT.709 unless it says otherwise; smaller pictures BT.601
            bt709: height >= 720,
        })
    }

    /// Decode one access unit (Annex B) shown at `pts`
    pub(super) fn decode(&mut self, data: &[u8], pts: f64) -> Result<Vec<Picture>, String> {
        let mut pictures = Vec::new();
        let time = (pts * 1_000_000.0).round() as u64;
        self.queue(data, time, 0, &mut pictures)?;
        self.drain(&mut pictures, false);
        Ok(pictures)
    }

    /// The pictures still held back, at the end of the track
    pub(super) fn finish(&mut self) -> Vec<Picture> {
        let mut pictures = Vec::new();
        if self.queue(&[], 0, END_OF_STREAM, &mut pictures).is_ok() {
            self.drain(&mut pictures, true);
        }
        pictures
    }

    /// Forget everything given so far, to start again at a sync sample
    pub(super) fn reset(&mut self, _track: &VideoTrack) -> Result<(), String> {
        self.codec.flush().map_err(|error| error.to_string())?;
        // Pictures already rendered belong to the old position
        while let Ok(AcquireResult::Image(image)) = self.reader.acquire_next_image() {
            drop(image);
        }
        Ok(())
    }

    /// Hand the codec an input, taking its outputs while it has no room
    fn queue(
        &mut self,
        data: &[u8],
        time: u64,
        flags: u32,
        pictures: &mut Vec<Picture>,
    ) -> Result<(), String> {
        let start = Instant::now();
        loop {
            match self.codec.dequeue_input_buffer(Duration::from_millis(5)) {
                Ok(DequeuedInputBufferResult::Buffer(mut buffer)) => {
                    let target = buffer.buffer_mut();
                    if target.len() < data.len() {
                        return Err("an access unit is larger than the codec's buffer".into());
                    }
                    for (to, from) in target.iter_mut().zip(data) {
                        to.write(*from);
                    }
                    return self
                        .codec
                        .queue_input_buffer(buffer, 0, data.len(), time, flags)
                        .map_err(|error| error.to_string());
                }
                Ok(DequeuedInputBufferResult::TryAgainLater) => {
                    self.drain(pictures, false);
                    if start.elapsed() > Duration::from_secs(2) {
                        return Err("the codec took no input".into());
                    }
                }
                Err(error) => return Err(error.to_string()),
            }
        }
    }

    /// Render what the codec has finished into the reader, and take what the
    /// reader has. At the end of the stream, wait for the last picture.
    fn drain(&mut self, pictures: &mut Vec<Picture>, to_end: bool) {
        let start = Instant::now();
        let wait = if to_end {
            Duration::from_millis(10)
        } else {
            Duration::ZERO
        };
        loop {
            match self.codec.dequeue_output_buffer(wait) {
                Ok(DequeuedOutputBufferInfoResult::Buffer(buffer)) => {
                    let ended = buffer.info().flags() & END_OF_STREAM != 0;
                    let rendered = buffer.info().size() > 0;
                    let _ = self.codec.release_output_buffer(buffer, rendered);
                    if ended {
                        // The rendered pictures reach the reader a moment later
                        std::thread::sleep(Duration::from_millis(20));
                        self.take_images(pictures);
                        return;
                    }
                }
                Ok(DequeuedOutputBufferInfoResult::TryAgainLater) => {
                    if !to_end || start.elapsed() > Duration::from_secs(1) {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
            self.take_images(pictures);
        }
        self.take_images(pictures);
    }

    fn take_images(&mut self, pictures: &mut Vec<Picture>) {
        while let Ok(AcquireResult::Image(image)) = self.reader.acquire_next_image() {
            if let Some(picture) = to_picture(&image, self.bt709) {
                pictures.push(picture);
            }
        }
    }
}

/// A YUV 4:2:0 image (any strides, planar or interleaved chroma) as RGBA,
/// cropped to its visible rectangle. The image's timestamp is the
/// presentation time the codec was given, in nanoseconds.
fn to_picture(image: &Image, bt709: bool) -> Option<Picture> {
    let crop = image.crop_rect().ok()?;
    let (left, top) = (crop.left.max(0) as usize, crop.top.max(0) as usize);
    let width = (crop.right - crop.left).max(0) as usize;
    let height = (crop.bottom - crop.top).max(0) as usize;
    let y = image.plane_data(0).ok()?;
    let u = image.plane_data(1).ok()?;
    let v = image.plane_data(2).ok()?;
    let y_row = image.plane_row_stride(0).ok()? as usize;
    let uv_row = image.plane_row_stride(1).ok()? as usize;
    let uv_step = image.plane_pixel_stride(1).ok()? as usize;
    let mut rgba = vec![255u8; width * height * 4];
    let (rv, gu, gv, bu) = if bt709 {
        (1.793, 0.213, 0.533, 2.112)
    } else {
        (1.596, 0.391, 0.813, 2.018)
    };
    // Fixed point (x 1024), so a row converts without floats
    let [rv, gu, gv, bu] = [rv, gu, gv, bu].map(|k: f64| (k * 1024.0) as i32);
    for row in 0..height {
        let y_line = &y[(top + row) * y_row..];
        let uv_line = (top + row) / 2 * uv_row;
        let out = &mut rgba[row * width * 4..(row + 1) * width * 4];
        for col in 0..width {
            let luma = (i32::from(*y_line.get(left + col)?) - 16) * 1192;
            let at = uv_line + (left + col) / 2 * uv_step;
            let cb = i32::from(*u.get(at)?) - 128;
            let cr = i32::from(*v.get(at)?) - 128;
            let pixel = &mut out[col * 4..col * 4 + 3];
            pixel[0] = ((luma + rv * cr) >> 10).clamp(0, 255) as u8;
            pixel[1] = ((luma - gu * cb - gv * cr) >> 10).clamp(0, 255) as u8;
            pixel[2] = ((luma + bu * cb) >> 10).clamp(0, 255) as u8;
        }
    }
    Some(Picture {
        pts: image.timestamp().ok()? as f64 / 1e9,
        width: width as u32,
        height: height as u32,
        rgba,
    })
}
