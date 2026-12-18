/*

OUTSIDE INPUT

the DAW's audio for the voice to sing through: the main input as a carrier in
place of the glottal pulse, the sidechain as the noise. each block of it is
brought to the engine's rate and kept a while, so a line can read it from
where the block starts, a little behind for the samples it reads ahead.

*/

use glottis::Outside;
use crate::resample::{ENGINE_RATE, Resampler};

// engine samples a line reads behind where it sings: more than its resampler reads ahead
pub const BEHIND: i64 = 64;

// which of the DAW's audio the voice sings through
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sources {
	pub voice: bool,	// the main input in place of the glottal pulse
	pub noise: bool,	// the sidechain in place of the voice's own noise
}

// one input, at the engine's rate
struct Stream {
	resampler: Resampler,
	ring:      Vec<f32>,
}
impl Stream {
	fn new(rate: f64, len: usize) -> Stream {
		Stream { resampler: Resampler::new(rate, ENGINE_RATE), ring: vec![0.0; len] }
	}

	// take a sample of the DAW's, writing what it makes ready from this place on. returns where that ends
	fn feed(&mut self, x: f32, from: i64) -> i64 {
		let Stream { resampler, ring } = self;
		let mut k = from;
		resampler.feed(x, &mut |y| {
			let len = ring.len() as i64;
			ring[k.rem_euclid(len) as usize] = y;
			k += 1;
		});
		k
	}

	fn get(&self, k: i64) -> f32 { self.ring[k.rem_euclid(self.ring.len() as i64) as usize] }
}

pub struct Input {
	voice:   Stream,
	noise:   Stream,
	written: i64,		// engine samples heard
	block:   i64,		// where the block being sung starts
}
impl Input {
	// for blocks of up to max_block samples at this rate
	pub fn new(rate: f64, max_block: usize) -> Input {
		let len = ((max_block as f64 * ENGINE_RATE / rate) as usize + 2 * BEHIND as usize).next_power_of_two();
		Input { voice: Stream::new(rate, len), noise: Stream::new(rate, len), written: 0, block: 0 }
	}

	// the next block of n samples: each channel of the main input and of the sidechain, none for one not there
	pub fn hear(&mut self, voice: &[&mut [f32]], noise: &[&mut [f32]], n: usize) {
		self.block = self.written;
		for i in 0..n {
			// the two resamplers are alike, so they make the same samples ready
			let from = self.written;
			self.written = self.voice.feed(mono(voice, i), from);
			self.noise.feed(mono(noise, i), from);
		}
	}

	// where a line starting in this block reads from
	pub fn start(&self) -> i64 { self.block - BEHIND }

	// what the voice sings through at an engine sample. one from before the start, not heard yet, or long gone is
	// silence
	pub fn outside(&self, k: i64, sources: Sources) -> Outside {
		let len = self.voice.ring.len() as i64;
		let is_kept = k >= 0 && k < self.written && self.written - k <= len;
		let read = |stream: &Stream| if is_kept { stream.get(k) } else { 0.0 };
		Outside {
			voice: sources.voice.then(|| read(&self.voice)),
			noise: sources.noise.then(|| read(&self.noise)),
		}
	}
}

// the channels mixed to one
fn mono(channels: &[&mut [f32]], i: usize) -> f32 {
	if channels.is_empty() { return 0.0; }
	let mut sum = 0.0;
	for channel in channels { sum += channel[i]; }
	sum / channels.len() as f32
}
