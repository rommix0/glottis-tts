/*

OUTSIDE INPUT

the DAW's audio for the voice to sing through: a carrier in place of the
glottal pulse, from the main input or the sidechain (some DAWs only feed an
instrument the sidechain), and the sidechain as the noise. each block of it is
brought to the engine's rate and kept a while, so a line can read it from
where the block starts, a little behind for the samples it reads ahead.

*/

use glottis::Outside;
use nice_plug::prelude::Enum;
use crate::resample::{ENGINE_RATE, Resampler};

// engine samples a line reads behind where it sings: more than its resampler reads ahead
pub const BEHIND: i64 = 64;
// engine samples kept at the least, about 3 s: some DAWs send blocks longer than they said they would
const MIN_KEPT: usize = 1 << 17;

// what the voice sings with
#[derive(Enum, Clone, Copy, Debug, Default, PartialEq)]
pub enum Carrier {
	#[default]
	#[id = "glottis"]
	Glottis,
	#[id = "input"]
	Input,
	#[id = "sidechain"]
	Sidechain,
}

// which of the DAW's audio the voice sings through
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sources {
	pub carrier: Carrier,
	pub noise:   bool,		// the sidechain in place of the voice's own noise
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
	main:    Stream,
	side:    Stream,
	written: i64,		// engine samples heard
	block:   i64,		// where the block being sung starts
}
impl Input {
	// for blocks of up to max_block samples at this rate
	pub fn new(rate: f64, max_block: usize) -> Input {
		let wanted = (max_block as f64 * ENGINE_RATE / rate) as usize + 2 * BEHIND as usize;
		let len = wanted.max(MIN_KEPT).next_power_of_two();
		Input { main: Stream::new(rate, len), side: Stream::new(rate, len), written: 0, block: 0 }
	}

	// the next block of n samples: each channel of the main input and of the sidechain, none for one not there
	pub fn hear(&mut self, main: &[&mut [f32]], side: &[&mut [f32]], n: usize) {
		self.block = self.written;
		for i in 0..n {
			// the two resamplers are alike, so they make the same samples ready
			let from = self.written;
			self.written = self.main.feed(mono(main, i), from);
			self.side.feed(mono(side, i), from);
		}
	}

	// where a line starting in this block reads from
	pub fn start(&self) -> i64 { self.block - BEHIND }

	// what the voice sings through at an engine sample. one from before the start, not heard yet, or long gone is
	// silence
	pub fn outside(&self, k: i64, sources: Sources) -> Outside {
		let len = self.main.ring.len() as i64;
		let is_kept = k >= 0 && k < self.written && self.written - k <= len;
		let read = |stream: &Stream| if is_kept { stream.get(k) } else { 0.0 };
		let voice = match sources.carrier {
			Carrier::Glottis => None,
			Carrier::Input => Some(read(&self.main)),
			Carrier::Sidechain => Some(read(&self.side)),
		};
		Outside { voice, noise: sources.noise.then(|| read(&self.side)) }
	}
}

// the channels mixed to one
fn mono(channels: &[&mut [f32]], i: usize) -> f32 {
	if channels.is_empty() { return 0.0; }
	let mut sum = 0.0;
	for channel in channels { sum += channel[i]; }
	sum / channels.len() as f32
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_block_longer_than_promised_is_all_kept() {
		let mut input = Input::new(48000.0, 64);
		let mut block = vec![0.5; 48000];
		input.hear(&[&mut block[..]], &[], 48000);
		let sources = Sources { carrier: Carrier::Input, noise: false };
		// past the resampler's start-up, every sample of the block is there
		for k in input.start() + BEHIND + 64..input.written {
			assert!(input.outside(k, sources).voice.is_some_and(|x| x > 0.4), "sample {}", k);
		}
	}
}
