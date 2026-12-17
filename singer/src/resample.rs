/*

RESAMPLER

the engine sings at 44100 Hz; this reads a player at any other rate, through
a windowed sinc. a player can be read ahead, so it adds no delay. at 44100 Hz
the samples pass untouched.

*/

use std::f64::consts::PI;
use glottis::{Plan, Player};

pub const ENGINE_RATE: f64 = 44100.0;
const TAPS:    usize = 32;
const BEFORE:  usize = TAPS / 2 - 1;		// samples read before the one wanted
const PHASES:  usize = 256;			// rows between two samples, read between the two nearest
const CUTOFF:  f64 = 0.92;			// of half the lower rate: the window's slope ends where the images start
const KAISER_BETA: f64 = 8.0;		// images 80 dB down

// the window's Bessel function
fn bessel_i0(x: f64) -> f64 {
	let mut term = 1.0;
	let mut sum = 1.0;
	for k in 1..30 {
		term *= (x / (2.0 * k as f64)).powi(2);
		sum += term;
	}
	sum
}

// the weights for a point this far (0 to 1) past the sample it is after
fn row(past: f64, cutoff: f64) -> [f32; TAPS] {
	let mut weights = [0.0; TAPS];
	for (i, w) in weights.iter_mut().enumerate() {
		let x = i as f64 - BEFORE as f64 - past;
		let sinc = if x == 0.0 { 1.0 } else { (PI * cutoff * x).sin() / (PI * cutoff * x) };
		let edge = (2.0 * x / TAPS as f64).powi(2).min(1.0);
		*w = sinc * bessel_i0(KAISER_BETA * (1.0 - edge).sqrt());
	}
	let sum: f64 = weights.iter().sum();
	weights.map(|w| (w / sum) as f32)
}

pub struct Resampler {
	rows:    Vec<[f32; TAPS]>,	// none when the rates are the same
	step:    f64,				// engine samples per sample out
	at:      f64,				// the next sample's place in the engine's
	history: [f32; 2 * TAPS],	// the samples around it, written twice so any TAPS of them are in one piece
	newest:  usize,
}
impl Resampler {
	pub fn new(out_rate: f64) -> Resampler {
		let cutoff = CUTOFF * (out_rate / ENGINE_RATE).min(1.0);
		let rows = if out_rate == ENGINE_RATE {
			Vec::new()
		} else {
			(0..=PHASES).map(|i| row(i as f64 / PHASES as f64, cutoff)).collect()
		};
		Resampler { rows, step: ENGINE_RATE / out_rate, at: 0.0, history: [0.0; 2 * TAPS], newest: 0 }
	}

	// the next sample's place in the plan
	pub fn at(&self) -> f64 { self.at }

	// read from a place in the plan on
	pub fn start(&mut self, player: &mut Player, plan: &Plan, at: f64) {
		// the engine's own rate is never read between two samples
		let at = if self.rows.is_empty() { at.round() } else { at };
		player.seek(plan, at.floor() as i64 - BEFORE as i64);
		self.fill(at, &mut || player.next(plan));
	}

	pub fn next(&mut self, player: &mut Player, plan: &Plan) -> f32 { self.read(&mut || player.next(plan)) }

	fn fill(&mut self, at: f64, next: &mut impl FnMut() -> f32) {
		self.at = at;
		for _ in 0..TAPS { self.push(next()); }
	}

	fn push(&mut self, x: f32) {
		self.newest = (self.newest + 1) % TAPS;
		self.history[self.newest] = x;
		self.history[self.newest + TAPS] = x;
	}

	fn read(&mut self, next: &mut impl FnMut() -> f32) -> f32 {
		let around = &self.history[self.newest + 1..=self.newest + TAPS];
		let whole = self.at.floor();
		let y = if self.rows.is_empty() { around[BEFORE] } else { self.between(around, self.at - whole) };
		self.at += self.step;
		for _ in 0..(self.at.floor() - whole) as usize { self.push(next()); }
		y
	}

	fn between(&self, around: &[f32], past: f64) -> f32 {
		let phase = past * PHASES as f64;
		let k = (phase as usize).min(PHASES - 1);
		let part = (phase - k as f64) as f32;
		let mut y = 0.0;
		for ((x, a), b) in around.iter().zip(&self.rows[k]).zip(&self.rows[k + 1]) { y += x * (a + part * (b - a)); }
		y
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::f64::consts::TAU;

	// a tone at 44100 Hz read at another rate
	fn tone(hz: f64, rate: f64, n: usize) -> Vec<f32> {
		let mut r = Resampler::new(rate);
		let mut fed = -(BEFORE as i64);
		let mut next = || {
			fed += 1;
			(TAU * hz * (fed - 1) as f64 / ENGINE_RATE).sin() as f32
		};
		r.fill(0.0, &mut next);
		(0..n).map(|_| r.read(&mut next)).collect()
	}

	// how strong a frequency is in x, in dB of a full-scale sine, through a window that hides its neighbours
	fn level(x: &[f32], hz: f64, rate: f64) -> f64 {
		let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
		for (i, &s) in x.iter().enumerate() {
			let t = TAU * i as f64 / x.len() as f64;
			let w = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
			let p = TAU * hz * i as f64 / rate;
			re += w * s as f64 * p.cos();
			im += w * s as f64 * p.sin();
			sum += w;
		}
		20.0 * (2.0 * re.hypot(im) / sum).log10()
	}

	#[test]
	fn a_tone_survives_resampling() {
		for rate in [48000.0, 96000.0] {
			let x = tone(1000.0, rate, 9600);
			let mut error = 0.0;
			for (i, &s) in x.iter().enumerate() { error += (s as f64 - (TAU * 1000.0 * i as f64 / rate).sin()).powi(2); }
			let db = 10.0 * (error / x.len() as f64 / 0.5).log10();
			assert!(db < -80.0, "{} dB of error at {}", db, rate);
		}
	}

	#[test]
	fn images_are_gone() {
		for hz in [1000.0, 8000.0, 15000.0, 19000.0] {
			let image = level(&tone(hz, 96000.0, 9600), ENGINE_RATE - hz, 96000.0);
			assert!(image < -70.0, "{} Hz: {} dB", hz, image);
		}
	}

	#[test]
	fn at_its_own_rate_nothing_changes() {
		let x = tone(1000.0, ENGINE_RATE, 500);
		for (i, &s) in x.iter().enumerate() { assert_eq!(s, (TAU * 1000.0 * i as f64 / ENGINE_RATE).sin() as f32); }
	}
}
