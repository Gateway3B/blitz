//! Playing sound faster or slower without changing its pitch: WSOLA
//! (waveform-similarity overlap-add). Windows of the input are taken a little
//! further apart (or closer) than they are laid down, each nudged to where it
//! best continues the last, and cross-faded.

/// The window, in seconds: long enough to hold a voice's pitch period
const WINDOW_SECONDS: f64 = 0.04;
/// How far a window may move to match the last, in seconds
const SEEK_SECONDS: f64 = 0.012;
/// Every how many frames the match is measured (it is smooth enough)
const MATCH_STEP: usize = 4;

pub(super) struct Stretch {
    channels: usize,
    rate: f64,
    /// Window length and output hop, in frames
    window: usize,
    hop: usize,
    seek: usize,
    /// Hann window, `window` long
    weights: Vec<f32>,
    /// Interleaved input not yet passed
    input: Vec<f32>,
    /// Where, in `input` frames, the next window ideally starts
    next: f64,
    /// Where the last window taken started (in `input` frames), if any
    last: Option<usize>,
    /// The second half of the last window, weighted, to add to the next
    tail: Vec<f32>,
}

impl Stretch {
    pub(super) fn new(sample_rate: u32, channels: usize, rate: f64) -> Self {
        let window = ((WINDOW_SECONDS * f64::from(sample_rate)) as usize).max(64) & !1;
        let hop = window / 2;
        let weights = (0..window)
            .map(|i| {
                let phase = std::f64::consts::TAU * i as f64 / window as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        Self {
            channels: channels.max(1),
            rate,
            window,
            hop,
            seek: (SEEK_SECONDS * f64::from(sample_rate)) as usize,
            weights,
            input: Vec::new(),
            next: 0.0,
            last: None,
            tail: vec![0.0; hop * channels.max(1)],
        }
    }

    /// Take `samples` (interleaved), adding what can be played to `out`
    pub(super) fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        if self.rate == 1.0 {
            out.extend_from_slice(samples);
            return;
        }
        self.input.extend_from_slice(samples);
        let channels = self.channels;
        loop {
            let frames = self.input.len() / channels;
            let ideal = self.next.round() as usize;
            // Enough input for the window wherever it may move to
            if ideal + self.seek + self.window > frames {
                break;
            }
            let start = self.best_start(ideal);
            let at = start * channels;
            // The first half joins the last window's tail; the second waits
            for i in 0..self.hop * channels {
                let weight = self.weights[i / channels];
                out.push(self.tail[i] + self.input[at + i] * weight);
            }
            for i in 0..self.hop * channels {
                let frame = self.hop + i / channels;
                self.tail[i] = self.input[at + self.hop * channels + i] * self.weights[frame];
            }
            self.last = Some(start);
            self.next += self.hop as f64 * self.rate;
            // Drop what no window can reach any more
            let keep_from = (self.next as usize)
                .saturating_sub(self.seek)
                .min(start + self.hop);
            if keep_from > 0 {
                self.input.drain(..keep_from * channels);
                self.next -= keep_from as f64;
                self.last = self.last.map(|last| last.saturating_sub(keep_from));
            }
        }
    }

    /// Near `ideal`, the start whose first half best continues the last
    /// window (what followed it in the input), by correlation of channel sums
    fn best_start(&self, ideal: usize) -> usize {
        let Some(last) = self.last else {
            return ideal;
        };
        let channels = self.channels;
        let follow = last + self.hop;
        let sum = |frame: usize| -> f32 {
            self.input[frame * channels..(frame + 1) * channels]
                .iter()
                .sum()
        };
        let from = ideal.saturating_sub(self.seek);
        let to = ideal + self.seek;
        let mut best = (f32::MIN, ideal);
        let mut candidate = from;
        while candidate <= to {
            let mut score = 0.0;
            let mut i = 0;
            while i < self.hop {
                score += sum(candidate + i) * sum(follow + i);
                i += MATCH_STEP;
            }
            if score > best.0 {
                best = (score, candidate);
            }
            candidate += MATCH_STEP / 2;
        }
        best.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frequency: f64, seconds: f64) -> Vec<f32> {
        (0..(seconds * 44_100.0) as usize)
            .map(|i| (std::f64::consts::TAU * frequency * i as f64 / 44_100.0).sin() as f32 * 0.5)
            .collect()
    }

    fn crossings(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count()
    }

    #[test]
    fn faster_and_slower_keep_the_pitch() {
        let input = tone(440.0, 4.0);
        for rate in [0.5, 1.5, 2.0] {
            let mut stretch = Stretch::new(44_100, 1, rate);
            let mut out = Vec::new();
            for chunk in input.chunks(1000) {
                stretch.push(chunk, &mut out);
            }
            let expected = input.len() as f64 / rate;
            let length = out.len() as f64;
            assert!(
                (length - expected).abs() / expected < 0.05,
                "rate {rate}: {length} for {expected}"
            );
            // 440 Hz still: about 880 sign changes a second of output
            let middle = &out[out.len() / 4..out.len() * 3 / 4];
            let per_second = crossings(middle) as f64 / (middle.len() as f64 / 44_100.0);
            assert!((per_second - 880.0).abs() < 25.0, "rate {rate}: {per_second}");
            // No dips where windows meet: a steady tone stays steady
            let peak = middle
                .chunks(441)
                .map(|block| block.iter().fold(0f32, |m, s| m.max(s.abs())))
                .fold(f32::MAX, f32::min);
            assert!(peak > 0.4, "rate {rate}: quietest block peaks at {peak}");
        }
    }

    #[test]
    fn at_the_recorded_speed_it_passes_through() {
        let input = tone(440.0, 0.1);
        let mut stretch = Stretch::new(44_100, 2, 1.0);
        let mut out = Vec::new();
        stretch.push(&input, &mut out);
        assert_eq!(out, input);
    }
}
