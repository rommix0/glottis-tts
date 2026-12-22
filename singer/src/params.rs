/*

THE PARAMETERS

every voice control is a parameter of the DAW's, so it can be automated while
a note sounds, and so are the switches from singing to rapping and to singing
through the DAW's audio. the voice picked
last is a hidden one: it supplies what has no control, the pitch the voice is
built for.

*/

use std::sync::Arc;
use glottis::{Style, VOICES, Voice};
use nice_plug::prelude::*;
use parking_lot::RwLock;
use crate::input::{Carrier, Sources};
use crate::score::SavedSong;

const SMOOTH_MS:  f32 = 10.0;
const MIN_VOLUME: f32 = -60.0;		// dB, and from here down silence
const MAX_VOLUME: f32 = 6.0;
const MATCH: f32 = 0.001;			// of a control's range: what a saved value can be off by

#[derive(Params)]
pub struct SingerParams {
	#[id = "f1"]
	pub f1:      FloatParam,
	#[id = "f2"]
	pub f2:      FloatParam,
	#[id = "f3"]
	pub f3:      FloatParam,
	#[id = "f4"]
	pub f4:      FloatParam,
	#[id = "lax"]
	pub lax:     FloatParam,	// tongue and mouth together: vowels nearer "uh", and less open
	#[id = "tilt"]
	pub tilt:    FloatParam,
	#[id = "breath"]
	pub breath:  FloatParam,
	#[id = "level"]
	pub level:   FloatParam,
	#[id = "flutter"]
	pub flutter: FloatParam,
	#[id = "jitter"]
	pub jitter:  FloatParam,
	#[id = "shimmer"]
	pub shimmer: FloatParam,
	#[id = "expression"]
	pub expression: FloatParam,	// not part of the voice, so picking one leaves it alone
	#[id = "rap"]
	pub rap:     BoolParam,		// rap the notes instead of singing them
	#[id = "carrier"]
	pub carrier: EnumParam<Carrier>,	// what the voice sings with: its glottis, or the DAW's audio
	#[id = "noise_in"]
	pub noise_in: BoolParam,	// breathe and hiss with the sidechain instead of the voice's own noise
	#[id = "volume"]
	pub volume:  FloatParam,
	#[id = "bypass"]
	pub bypass:  BoolParam,		// the DAW's bypass: it goes on calling the plugin, so a note sent out can be ended
	#[id = "voice"]
	pub voice:   IntParam,		// the number of the voice picked last
	#[id = "edit"]
	pub edit:    BoolParam,		// changes with every edit of the song
	#[persist = "song"]
	pub song:    Arc<RwLock<SavedSong>>,
	#[persist = "window"]
	pub window:  RwLock<Option<(f32, f32)>>,	// the window's size in points, as it was left
}

// a control, and the part of the engine's voice it sets
pub type Control<'a> = (&'a FloatParam, fn(&mut Voice) -> &mut f32);

fn control(name: &str, default: f32, min: f32, max: f32, unit: &'static str, digits: usize) -> FloatParam {
	FloatParam::new(name, default, FloatRange::Linear { min, max })
		.with_smoother(SmoothingStyle::Linear(SMOOTH_MS))
		.with_unit(unit)
		.with_value_to_string(formatters::v2s_f32_rounded(digits))
}

impl Default for SingerParams {
	fn default() -> SingerParams {
		let male = &VOICES[0];
		let last_voice = VOICES.len() as i32 - 1;
		SingerParams {
			f1:      control("F1 scale", male.f1, 60.0, 160.0, " %", 0),
			f2:      control("F2 scale", male.f2, 60.0, 160.0, " %", 0),
			f3:      control("F3 scale", male.f3, 60.0, 160.0, " %", 0),
			f4:      control("F4 and up", male.fhi, 60.0, 160.0, " %", 0),
			lax:     control("Vowel reduction", male.lax, 0.0, 100.0, " %", 0),
			tilt:    control("Tilt", male.rd, 50.0, 300.0, " %", 0),
			breath:  control("Breath", male.br, 0.0, 15.0, " dB", 1),
			level:   control("Level", male.db, -6.0, 6.0, " dB", 1),
			flutter: control("Flutter", male.fl, 0.0, 250.0, "", 0),
			jitter:  control("Jitter", male.jit, 0.0, 2.0, " %", 2),
			shimmer: control("Shimmer", male.shim, 0.0, 1.5, " dB", 2),
			expression: control("Expression", 100.0, 0.0, 150.0, " %", 0),
			rap:     BoolParam::new("Rap", false),
			carrier: EnumParam::new("Voice from", Carrier::Glottis),
			noise_in: BoolParam::new("Noise from sidechain", false),
			volume:  control("Out volume", 0.0, MIN_VOLUME, MAX_VOLUME, " dB", 1),
			bypass:  BoolParam::new("Bypass", false).make_bypass(),
			voice:   IntParam::new("Voice", 0, IntRange::Linear { min: 0, max: last_voice }).non_automatable().hide(),
			edit:    BoolParam::new("Song edit", false).non_automatable().hide(),
			song:    Arc::default(),
			window:  RwLock::new(None),
		}
	}
}

impl SingerParams {
	pub fn controls(&self) -> [Control<'_>; 11] {
		[
			(&self.f1, |v| &mut v.f1),
			(&self.f2, |v| &mut v.f2),
			(&self.f3, |v| &mut v.f3),
			(&self.f4, |v| &mut v.fhi),
			(&self.lax, |v| &mut v.lax),
			(&self.tilt, |v| &mut v.rd),
			(&self.breath, |v| &mut v.br),
			(&self.level, |v| &mut v.db),
			(&self.flutter, |v| &mut v.fl),
			(&self.jitter, |v| &mut v.jit),
			(&self.shimmer, |v| &mut v.shim),
		]
	}

	// the voice picked last, as it was made
	pub fn made_voice(&self) -> Voice { VOICES[self.voice.value() as usize] }

	// the voice the controls ask for, this many samples on
	pub fn voice_at(&self, samples: u32) -> Voice {
		let mut voice = self.made_voice();
		for (param, field) in self.controls() { *field(&mut voice) = param.smoothed.next_step(samples); }
		voice
	}

	// how much expression to sing with, 1 for all of it, this many samples on
	pub fn expression_at(&self, samples: u32) -> f32 { self.expression.smoothed.next_step(samples) / 100.0 }

	pub fn style(&self) -> Style { if self.rap.value() { Style::Rap } else { Style::Sing } }

	pub fn sources(&self) -> Sources { Sources { carrier: self.carrier.value(), noise: self.noise_in.value() } }

	// the DAW only learns of changes to parameters, and the song isn't one. without this it could close the project
	// without asking to save it
	pub fn note_edit(&self, setter: &ParamSetter) {
		setter.begin_set_parameter(&self.edit);
		setter.set_parameter(&self.edit, !self.edit.value());
		setter.end_set_parameter(&self.edit);
	}

	pub fn pick_voice(&self, setter: &ParamSetter, n: usize) {
		let mut voice = VOICES[n];
		setter.begin_set_parameter(&self.voice);
		setter.set_parameter(&self.voice, n as i32);
		setter.end_set_parameter(&self.voice);
		for (param, field) in self.controls() {
			setter.begin_set_parameter(param);
			setter.set_parameter(param, *field(&mut voice));
			setter.end_set_parameter(param);
		}
	}

	// the voice picked last, while the controls still match it
	pub fn picked(&self) -> Option<usize> {
		let mut voice = self.made_voice();
		for (param, field) in self.controls() {
			let made = param.preview_normalized(*field(&mut voice));
			if (param.unmodulated_normalized_value() - made).abs() > MATCH { return None; }
		}
		Some(self.voice.value() as usize)
	}
}

pub fn gain(db: f32) -> f32 { if db <= MIN_VOLUME { 0.0 } else { util::db_to_gain(db) } }

#[cfg(test)]
mod tests {
	use super::*;
	use crate::test_host::{TestHost, settle};

	fn fields(v: &Voice) -> [f32; 13] {
		[v.f0, v.range, v.f1, v.f2, v.f3, v.fhi, v.rd, v.br, v.db, v.fl, v.jit, v.shim, v.lax]
	}

	#[track_caller]
	fn assert_same(a: &Voice, b: &Voice) {
		for (x, y) in fields(a).iter().zip(fields(b)) { assert!((x - y).abs() < 0.01, "{:?}\n{:?}", a, b); }
	}

	#[test]
	fn the_defaults_are_the_male_voice() {
		let params = SingerParams::default();
		settle(&params);
		assert_same(&params.voice_at(64), &VOICES[0]);
		assert_eq!((params.picked(), params.volume.value()), (Some(0), 0.0));
	}

	#[test]
	fn every_built_in_voice_fits_the_ranges() {
		for mut voice in VOICES {
			for (param, field) in SingerParams::default().controls() {
				let FloatRange::Linear { min, max } = param.range() else { panic!("not linear") };
				let x = *field(&mut voice);
				assert!((min..=max).contains(&x), "{} {}", param.name(), x);
			}
		}
	}

	#[test]
	fn a_picked_voice_is_the_engine_voice() {
		let params = SingerParams::default();
		let host = TestHost::new();
		for (n, voice) in VOICES.iter().enumerate() {
			params.pick_voice(&ParamSetter::new(&*host), n);
			settle(&params);
			assert_same(&params.voice_at(64), voice);
			assert_eq!(params.picked(), Some(n));
		}
	}

	#[test]
	fn moving_a_control_unmarks_the_voice() {
		let params = SingerParams::default();
		let host = TestHost::new();
		let setter = ParamSetter::new(&*host);
		params.pick_voice(&setter, 2);
		setter.set_parameter(&params.f1, 140.0);
		assert_eq!(params.picked(), None);
		setter.set_parameter(&params.f1, VOICES[2].f1);
		assert_eq!(params.picked(), Some(2));
	}

	#[test]
	fn expression_is_full_by_default_and_not_part_of_the_voice() {
		let params = SingerParams::default();
		let host = TestHost::new();
		let setter = ParamSetter::new(&*host);
		settle(&params);
		assert_eq!(params.expression_at(64), 1.0);
		setter.set_parameter(&params.expression, 0.0);
		settle(&params);
		assert_eq!((params.expression_at(64), params.picked()), (0.0, Some(0)));
		params.pick_voice(&setter, 2);
		assert_eq!(params.expression.value(), 0.0);
	}

	#[test]
	fn the_lowest_volume_is_silence() {
		assert_eq!((gain(MIN_VOLUME), gain(0.0)), (0.0, 1.0));
	}
}
