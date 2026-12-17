/*

PLANNED SONGS

Singer::plan works a whole song out ahead as a Plan: the phones to load, the
melody and restart points. a Player then sings it a sample at a time, from
any place in it. the player never allocates, so it can run in an audio
callback while the plan is made on another thread.

a restart point is a copy of the player itself, taken every POINT_EVERY_MS
and at every phone. a seek takes the one before it and runs on from there.
they are always sung with the first voice, so a seek lands the same way
whatever voice the player has.

a long rest is sung as its start and its end, with silence between them, so a
note far along costs nothing to reach.

*/
use alloc::{vec, vec::Vec};
use crate::_f0::REF_HZ;
use crate::_phone::{PAU, SIL};
use crate::_sing::{Load, Melody, Note, Passage, Singer, Stream, arrange, singing_engine};
use crate::_synth;
use crate::_vtm::{Voice, m_sr};

const POINT_EVERY_MS: i32 = 100;
const LONG_REST_MS:   i32 = 1000;	// a rest over this is sung as its start and its end ...
const REST_HEAD_MS:   i32 = 400;	// ... this much, enough for the voice to have died away ...
const REST_TAIL_MS:   i32 = 200;	// ... and this much, enough to move to the next phone

fn samples(ms: i32) -> usize { ms as usize * m_sr as usize / 1000 }

// a phone to load, and the silence left out of it if it is a long rest
struct Step {
	load: Load,
	gap:  usize,	// samples
}

impl Step {
	fn new(mut load: Load) -> Step {
		if load.phone != PAU || load.ms <= LONG_REST_MS { return Step { load, gap: 0 }; }
		let whole = _synth::samples(load.ms as f32);
		load.ms = REST_HEAD_MS + REST_TAIL_MS;
		Step { gap: (whole - _synth::samples(load.ms as f32)) as usize, load }
	}
}

/// A song worked out ahead by [`Singer::plan`], for a [`Player`] to sing from any place in it.
pub struct Plan {
	steps:  Vec<Step>,
	melody: Melody,
	points: Vec<Player>,	// restart points, the first at sample 0
	len:    usize,
}

impl Plan {
	/// The song's length in samples, with the voice dying away after its last note.
	pub fn len(&self) -> usize { self.len }
	/// Whether there is nothing to sing.
	pub fn is_empty(&self) -> bool { self.len == 0 }

	fn new(steps: Vec<Step>, melody: Melody) -> Plan {
		let mut plan = Plan { steps, melody, points: Vec::new(), len: 0 };
		let mut player = Player::new();
		let mut points = vec![player.clone()];
		let (mut last_at, mut last_step) = (0, 0);
		while !player.is_done(&plan) {
			player.next(&plan);
			// right after a gap too: it can be too long to run through
			let due = player.at - last_at >= samples(POINT_EVERY_MS) as i64 || player.next_step != last_step;
			if due && player.gap == 0 {
				points.push(player.clone());
				(last_at, last_step) = (player.at, player.next_step);
			}
			player.skip_gap(i64::MAX);
		}
		(plan.len, plan.points) = (player.at as usize, points);
		plan
	}
}

impl core::fmt::Debug for Plan {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.debug_struct("Plan").field("len", &self.len).finish_non_exhaustive()
	}
}

impl Singer {
	/// Work out a whole song ahead, its release after the last note included, with this singer's `humanize` and
	/// `seed`. It is sung, whatever the `style`, by the voice of the [`Player`]. What this singer is singing
	/// itself is left alone.
	pub fn plan(&mut self, notes: &[Note<'_>]) -> Plan {
		let mut stream = Stream::new();
		let (mut melody, spans) = arrange(notes, &mut self.dict, stream.clock, self.humanize, self.seed);
		// an engine that is only loaded, for what it leaves out of the phones' lengths
		let mut timer = singing_engine();
		let mut passage = Passage::new(spans);
		let mut steps = Vec::new();
		let mut add = |load: Load, timer: &mut _synth::engine| {
			load.start(timer);
			if load.ms > 0 { melody.segs.push((load.seg, load.start, load.ms as f32)); }
			steps.push(Step::new(load));
		};
		while let Some(load) = passage.next(&mut stream, &mut timer) { add(load, &mut timer); }
		let mut phone = PAU;
		while timer.is_not_last() {
			add(stream.flush(phone), &mut timer);
			phone = SIL;
		}
		Plan::new(steps, melody)
	}
}

/// Sings a [`Plan`] one sample at a time, from any place in it, with a voice that can change as it goes. It never
/// allocates. Give it the same plan on every call, or [`seek`](Player::seek) when the plan changes.
#[derive(Clone)]
pub struct Player {
	synth:     _synth::engine,
	f0:        f32,		// the pitch the synthesizer read at its last frame
	at:        i64,		// the next sample's place in the song
	next_step: usize,
	loaded:    usize,	// the step loaded last, which plays once the next one is loaded
	until_gap: usize,	// samples of the playing rest before its gap, 0 if it has none
	gap_next:  usize,	// that gap's length
	gap:       usize,	// silence left to play
}

impl Default for Player {
	fn default() -> Player { Player::new() }
}

impl core::fmt::Debug for Player {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.debug_struct("Player").field("at", &self.at).finish_non_exhaustive()
	}
}

impl Player {
	/// A player at the start of a song, with the default voice.
	pub fn new() -> Player {
		Player {
			synth: singing_engine(), f0: REF_HZ, at: 0, next_step: 0, loaded: 0, until_gap: 0, gap_next: 0, gap: 0
		}
	}

	/// Sing with this voice from the next sample on.
	pub fn set_voice(&mut self, v: Voice) { self.synth.set_voice(v); }

	/// Go to a sample of the song. Before its start and after its end there is silence.
	pub fn seek(&mut self, plan: &Plan, sample: i64) {
		let voice = self.synth.voice();
		let k = plan.points.partition_point(|p| p.at <= sample).saturating_sub(1);
		*self = plan.points[k].clone();
		self.synth.set_voice(voice);
		if sample < 0 { self.at = sample; }
		while self.at < sample && !self.is_done(plan) {
			self.next(plan);
			self.skip_gap(sample);
		}
	}

	/// The next sample, -1 to 1; 0 after the end.
	pub fn next(&mut self, plan: &Plan) -> f32 {
		if self.at < 0 {
			self.at += 1;
			return 0.0;
		}
		if self.gap > 0 {
			self.gap -= 1;
			self.at += 1;
			return 0.0;
		}
		while !self.synth.is_running() {
			if !self.load_next(plan) { return 0.0; }
		}
		if self.synth.wants_frame() {
			let (seg, frac) = self.synth.position();
			self.f0 = plan.melody.hz_at(seg, frac, &self.synth.voice());
		}
		self.at += 1;
		if self.until_gap > 0 {
			self.until_gap -= 1;
			if self.until_gap == 0 { self.gap = self.gap_next; }
		}
		self.synth.sample(self.f0)
	}

	fn is_done(&self, plan: &Plan) -> bool {
		self.next_step >= plan.steps.len() && !self.synth.is_running() && self.gap == 0
	}

	fn load_next(&mut self, plan: &Plan) -> bool {
		let Some(step) = plan.steps.get(self.next_step) else { return false; };
		let playing = step.load.start(&mut self.synth);
		if step.load.ms > 0 {
			if playing {
				self.gap_next = plan.steps[self.loaded].gap;
				self.until_gap = if self.gap_next > 0 { samples(REST_HEAD_MS) } else { 0 };
			}
			self.loaded = self.next_step;
		}
		self.next_step += 1;
		true
	}

	// jump over silence, as far as a sample
	fn skip_gap(&mut self, to: i64) {
		let n = (self.gap as i64).min(to.saturating_sub(self.at)).max(0);
		self.gap -= n as usize;
		self.at += n;
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::{Singer, SpeechSink, VOICES, parse_score};
	use core::{convert::Infallible, future::Future, pin::pin, task::{Context, Poll, Waker}};

	const BIRTHDAY: &str = "r:300 67:300:happy 67:150:- 69:450:birthday 67:450:- 72:450:to 71:900:you r:300";

	struct Samples(Vec<f32>);
	impl SpeechSink for Samples {
		type Error = Infallible;
		async fn sample(&mut self, x: f32, _seg: usize) -> Result<(), Infallible> {
			self.0.push(x);
			Ok(())
		}
	}

	fn block_on<F: Future>(f: F) -> F::Output {
		let mut f = pin!(f);
		let mut cx = Context::from_waker(Waker::noop());
		loop {
			if let Poll::Ready(r) = f.as_mut().poll(&mut cx) { return r; }
		}
	}

	fn plan(score: &str) -> Plan { Singer::new().plan(&parse_score(score).unwrap()) }

	// n samples from a place in the plan
	fn played(plan: &Plan, voice: usize, from: i64, n: usize) -> Vec<f32> {
		let mut player = Player::new();
		player.set_voice(VOICES[voice]);
		player.seek(plan, from);
		(0..n).map(|_| player.next(plan)).collect()
	}

	fn rms_db(x: &[f32]) -> f32 {
		let e: f32 = x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
		10.0 * libm::log10f(e + 1e-12)
	}

	fn ms(n: usize) -> usize { n * m_sr as usize / 1000 }

	#[test]
	fn a_plan_and_a_player_can_move_between_threads() {
		fn shared<T: Send + Sync>() {}
		shared::<Plan>();
		shared::<Player>();
	}

	#[test]
	fn a_plan_plays_what_the_singer_sings() {
		let notes = parse_score(BIRTHDAY).unwrap();
		let plan = plan(BIRTHDAY);
		for voice in [0, 2] {
			let mut singer = Singer::new();
			singer.set_voice(VOICES[voice]);
			let mut sung = Samples(Vec::new());
			let Ok(()) = block_on(singer.sing(&notes, &mut sung));
			let Ok(()) = block_on(singer.finish(&mut sung));
			assert_eq!(plan.len(), sung.0.len());
			let mut player = Player::new();
			player.set_voice(VOICES[voice]);
			let x: Vec<f32> = (0..plan.len()).map(|_| player.next(&plan)).collect();
			assert!(x == sung.0, "voice {} differs", voice);
		}
	}

	#[test]
	fn a_seek_lands_on_the_same_samples() {
		let plan = plan(&format!("{BIRTHDAY} r:3000 60:500:la"));
		let all = played(&plan, 0, 0, plan.len());
		for k in 0..40 {
			let at = k * (plan.len() - 2000) / 40;
			assert!(played(&plan, 0, at as i64, 2000) == all[at..at + 2000], "differs from {}", at);
		}
	}

	#[test]
	fn a_seek_in_another_voice_matches_in_level() {
		let plan = plan(BIRTHDAY);
		let all = played(&plan, 2, 0, plan.len());
		// into the long vowel of "you"
		let at = ms(300 + 1800 + 200);
		let x = played(&plan, 2, at as i64, ms(500));
		for w in (ms(200)..ms(480)).step_by(ms(20)) {
			let (a, b) = (rms_db(&x[w..w + ms(20)]), rms_db(&all[at + w..at + w + ms(20)]));
			assert!((a - b).abs() < 1.0, "{} dB for {} at {}", a, b, w);
		}
	}

	#[test]
	fn a_seek_outside_the_song_is_silent() {
		let plan = plan(BIRTHDAY);
		let x = played(&plan, 0, -5000, 5000 + plan.len());
		assert!(x[..5000].iter().all(|&v| v == 0.0));
		assert!(x[5000..] == played(&plan, 0, 0, plan.len()));
		assert!(played(&plan, 0, plan.len() as i64 + 10, 1000).iter().all(|&v| v == 0.0));
	}

	#[test]
	fn a_long_rest_keeps_few_restart_points() {
		let plan = plan("60:500:la r:6000000 60:500:la");
		assert!(plan.points.len() < 40, "{} points", plan.points.len());
		// the second note is sung in its place
		let at = ms(6_000_500);
		assert!(rms_db(&played(&plan, 0, at as i64 + ms(100) as i64, ms(200))) > -40.0);
		assert!(plan.len().abs_diff(ms(6_001_000)) < ms(150), "{} samples", plan.len());
	}

	#[test]
	fn a_long_rest_is_silent_around_its_gap() {
		let plan = plan("60:500:mean r:3000 60:500:seen");
		let x = played(&plan, 2, 0, plan.len());
		let quiet = &x[ms(800)..ms(3100)];
		assert!(quiet.iter().all(|v| v.abs() < 1e-4), "peak {}", quiet.iter().fold(0.0f32, |m, v| m.max(v.abs())));
	}
}
