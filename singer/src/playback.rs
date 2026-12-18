/*

PLAYBACK

sings the newest plan along with the DAW. it runs on by itself while the DAW
plays, and goes to the DAW's position when that is somewhere else. a start, a
stop, a jump and a new plan each cross over in FADE_S from one line to
another, so none of them clicks. changes are looked for at the start of each
block and wait for a fade to finish.

while the tempo moves, the plan there is goes on at the DAW's speed. a new one
for the new tempo comes once it has settled: a plan for every step on the way
would be a cross-over for every step.

the DAW's audio can stand in for the voice's pulse and noise. each line reads
it from where it starts, so a fade hears the same audio in both.

render() never allocates or locks. only an export may wait, for the song to be
planned as it is now.

*/

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use glottis::{Plan, Player, Style, VOICES, Voice};
use crate::input::{Input, Sources};
use crate::midi::MidiNote;
use crate::planner::{Planned, Planner, Shared, plan_key};
use crate::resample::{ENGINE_RATE, Resampler};

pub const VOICE_EVERY: usize = 64;		// samples between looks at the voice controls
const FADE_S:     f64 = 0.005;
const MAX_DRIFT:  f64 = 0.005 * ENGINE_RATE;	// further than this from the DAW is a jump
const SAME_TEMPO: f64 = 1e-6;			// relative
const MOVING_DRIFT: f64 = 0.05 * ENGINE_RATE;	// the same as MAX_DRIFT while the tempo moves ...
const CATCH_UP:     f64 = 0.1 * ENGINE_RATE;	// ... and less than it is made up over this long
const SETTLED_S:    f64 = 0.25;			// a tempo that stays this long is there to stay
const FAR_TEMPO:    f64 = 0.2;			// relative. further than this from the plan's it can't wait to settle
const EXPORT_WAIT: Duration = Duration::from_secs(30);

// where the DAW is at the start of a block
#[derive(Clone, Copy, Debug)]
pub struct Position {
	pub playing: bool,
	pub beats:   Option<f64>,	// from the start of its song
	pub bpm:     Option<f64>,
	pub offline: bool,			// an export, which can be kept waiting
}
impl Position {
	// the beat and tempo to sing at, if there is anything to sing
	pub fn place(&self) -> Option<(f64, f64)> {
		let beats = self.beats.filter(|b| self.playing && b.is_finite())?;
		Some((beats, self.tempo()?))
	}

	fn tempo(&self) -> Option<f64> { self.bpm.filter(|b| b.is_finite() && *b > 0.0) }
}

// how to sing, as the controls have it
#[derive(Clone, Copy)]
pub struct Delivery {
	pub voice:      Voice,
	pub expression: f32,
	pub style:      Style,
	pub sources:    Sources,
}
impl Delivery {
	fn give(&self, player: &mut Player) {
		player.set_voice(self.voice);
		player.set_expression(self.expression);
		player.set_style(self.style);
	}
}

fn is_same_tempo(a: f64, b: f64) -> bool { (a / b - 1.0).abs() < SAME_TEMPO }

fn fade_len(rate: f64) -> usize { (FADE_S * rate) as usize + 1 }

// the next sample of a line's player, through the DAW's audio at that sample
fn sing(player: &mut Player, plan: &Plan, input: &Input, sources: Sources, heard: &mut i64) -> f32 {
	let outside = input.outside(*heard, sources);
	*heard += 1;
	player.next_fed(plan, outside)
}

// one singing of a plan
struct Line {
	player:    Player,
	resampler: Resampler,
	at:        f64,		// the next sample's place in the plan
	speed:     f64,		// plan samples to one of the engine's
	heard:     i64,		// the input's sample the player sings through next
	on:        bool,
}
impl Line {
	fn new(rate: f64) -> Line {
		let resampler = Resampler::new(ENGINE_RATE, rate);
		Line { player: Player::new(), resampler, at: 0.0, speed: 1.0, heard: 0, on: false }
	}

	fn start(&mut self, plan: &Planned, at: f64, speed: f64, input: &Input, sources: Sources) {
		self.set_speed(speed);
		let first = self.resampler.start(at);
		self.player.seek(&plan.plan, first);
		self.heard = input.start();
		let (player, heard) = (&mut self.player, &mut self.heard);
		self.resampler.prime(&mut || sing(player, &plan.plan, input, sources, heard));
		self.at = at;
		self.on = true;
	}

	fn set_speed(&mut self, speed: f64) {
		self.speed = speed;
		self.player.set_speed(speed as f32);
	}

	fn next(&mut self, plan: Option<&Planned>, input: &Input, sources: Sources) -> f32 {
		match plan {
			Some(planned) if self.on => {
				self.at += self.resampler.step() * self.speed;
				let (player, heard) = (&mut self.player, &mut self.heard);
				self.resampler.next(&mut || sing(player, &planned.plan, input, sources, heard))
			}
			_ => 0.0,
		}
	}
}

pub struct Playback {
	planner:   Planner,
	shared:    Arc<Shared>,
	plan:      Option<Box<Planned>>,
	old_plan:  Option<Box<Planned>>,	// the one before, until the line that sings it is gone and it is handed back
	now:       Line,
	old:       Line,					// what is fading out
	input:     Input,
	fade:      usize,					// samples left of the fade
	fade_len:  usize,
	delivery:  Delivery,
	voice_due: usize,					// samples until the next look at the voice controls
	bpm:       f64,						// the DAW's, as of the last block
	steady:    usize,					// samples it has stayed the same
	settled:   usize,					// samples it takes to count as settled
}
impl Playback {
	// for blocks of up to max_block samples at this rate
	pub fn new(planner: Planner, shared: Arc<Shared>, rate: f64, max_block: usize) -> Playback {
		Playback {
			planner,
			shared,
			plan: None,
			old_plan: None,
			now: Line::new(rate),
			old: Line::new(rate),
			input: Input::new(rate, max_block),
			fade: 0,
			fade_len: fade_len(rate),
			delivery: Delivery {
				voice: VOICES[0],
				expression: 1.0,
				style: Style::Sing,
				sources: Sources::default(),
			},
			voice_due: 0,
			bpm: 0.0,
			steady: 0,
			settled: (SETTLED_S * rate) as usize,
		}
	}

	// sing at another sample rate. the plan is the same at any
	pub fn set_rate(&mut self, rate: f64, max_block: usize) {
		self.now = Line::new(rate);
		self.old = Line::new(rate);
		self.input = Input::new(rate, max_block);
		self.fade_len = fade_len(rate);
		self.settled = (SETTLED_S * rate) as usize;
		self.reset();
	}

	// silent until the next block
	pub fn reset(&mut self) {
		self.now.on = false;
		self.old.on = false;
		self.fade = 0;
		self.voice_due = 0;
	}

	// the notes of the plan being sung, for the MIDI out
	pub fn notes(&self) -> &[MidiNote] { self.plan.as_ref().map_or(&[], |planned| &planned.notes) }

	// the DAW's audio for the next block, before it is rendered: each channel of the main input and the sidechain
	pub fn hear(&mut self, main: &[&mut [f32]], side: &[&mut [f32]], n: usize) { self.input.hear(main, side, n); }

	// fill a block. delivery gives the controls as they are after that many more samples
	pub fn render(&mut self, pos: Position, out: &mut [f32], mut delivery: impl FnMut(usize) -> Delivery) {
		if self.voice_due == 0 { self.set_delivery(&mut delivery); }
		self.follow(pos, out.len());
		self.steady += out.len();
		for x in out.iter_mut() {
			if self.voice_due == 0 { self.set_delivery(&mut delivery); }
			self.voice_due -= 1;
			*x = self.next();
		}
	}

	fn set_delivery(&mut self, delivery: &mut impl FnMut(usize) -> Delivery) {
		self.delivery = delivery(VOICE_EVERY);
		for line in [&mut self.now, &mut self.old] { self.delivery.give(&mut line.player); }
		self.voice_due = VOICE_EVERY;
	}

	fn next(&mut self) -> f32 {
		let sources = self.delivery.sources;
		let x = self.now.next(self.plan.as_deref(), &self.input, sources);
		if self.fade == 0 { return x; }
		let old = self.old.next(self.old_plan.as_deref().or(self.plan.as_deref()), &self.input, sources);
		let left = self.fade as f32 / self.fade_len as f32;
		self.fade -= 1;
		if self.fade == 0 { self.old.on = false; }
		x + (old - x) * left
	}

	// start, stop, jump, change speed or change plans, if the DAW or the song asks for it. the block is n samples
	fn follow(&mut self, pos: Position, n: usize) {
		// while stopped too, so the plan is ready when it starts
		if let Some(bpm) = pos.tempo() { self.ask_for_tempo(bpm); }
		let place = pos.place();
		if place.is_some() && pos.offline { self.wait_for_plan(); }
		if self.fade > 0 { return; }
		self.hand_back();
		let is_new = self.old_plan.is_none() && self.take_plan();
		let wanted = place.zip(self.plan.as_ref()).map(|((beats, bpm), planned)| {
			(beats * 60.0 / planned.bpm * ENGINE_RATE, if is_same_tempo(bpm, planned.bpm) { 1.0 } else { bpm / planned.bpm })
		});
		match wanted {
			Some((at, speed)) => {
				let behind = at - self.now.at;
				let is_off = behind.abs() > if speed == 1.0 { MAX_DRIFT } else { MOVING_DRIFT };
				if is_new || !self.now.on || is_off {
					self.cross_to(Some((at, speed)));
				} else if speed == 1.0 {
					self.now.set_speed(1.0);
				} else {
					// a long block makes it all up by its end, rather than too much
					let block = n as f64 * self.now.resampler.step();
					self.now.set_speed((speed + behind / block.max(CATCH_UP)).max(speed / 2.0));
				}
			}
			None if self.now.on => self.cross_to(None),
			None => (),
		}
	}

	// the planner hears of a tempo once it has settled, or is too far from the last one to wait
	fn ask_for_tempo(&mut self, bpm: f64) {
		if !is_same_tempo(bpm, self.bpm) { (self.bpm, self.steady) = (bpm, 0); }
		let asked = self.shared.bpm.load(Ordering::Relaxed);
		let is_far = (self.bpm / asked - 1.0).abs() > FAR_TEMPO;
		let is_due = !self.now.on || self.steady >= self.settled || is_far;
		if is_due && self.bpm != asked { self.shared.bpm.store(self.bpm, Ordering::Relaxed); }
	}

	// cross over to singing from a place in the plan, at a speed, or to silence
	fn cross_to(&mut self, to: Option<(f64, f64)>) {
		std::mem::swap(&mut self.now, &mut self.old);
		self.fade = self.fade_len;
		self.now.on = false;
		if let (Some((at, speed)), Some(planned)) = (to, &self.plan) {
			self.delivery.give(&mut self.now.player);
			self.now.start(planned, at, speed, &self.input, self.delivery.sources);
		}
	}

	fn take_plan(&mut self) -> bool {
		let Some(new) = self.planner.plans.pop() else { return false; };
		self.old_plan = self.plan.replace(new);
		true
	}

	// freeing a plan takes too long for the audio callback. if the queue is full, the next block tries again
	fn hand_back(&mut self) {
		if let Some(plan) = self.old_plan.take() { self.old_plan = self.planner.spent.push(plan).err(); }
	}

	fn wait_for_plan(&self) {
		let key = plan_key(&self.shared.song.read().score, self.shared.bpm.load(Ordering::Relaxed));
		let start = Instant::now();
		while self.shared.done.load(Ordering::Acquire) != key && start.elapsed() < EXPORT_WAIT {
			std::thread::sleep(Duration::from_millis(1));
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::input::Carrier;
	use crate::planner::DEFAULT_BPM;
	use crate::score::{PITCH_STEP, Score, SongNote};
	use glottis::VOICES;

	fn score(notes: &[(f64, f64, &str)]) -> Score {
		let notes = notes.iter().map(|&(start, len, lyric)| SongNote::new(start, len, 60, lyric));
		let mut score = Score::default();
		score.replace(&[], notes.collect());
		score
	}

	// a playback of these notes, which an offline render waits for
	fn playback(notes: &[(f64, f64, &str)], rate: f64) -> (Playback, Arc<Shared>) {
		let shared = Arc::new(Shared::new(Arc::default()));
		shared.song.write().score = score(notes);
		(Playback::new(Planner::start(shared.clone()), shared.clone(), rate, 8192), shared)
	}

	fn sung(voice: Voice, expression: f32) -> Delivery {
		Delivery { voice, expression, style: Style::Sing, sources: Sources::default() }
	}

	const SONG: [(f64, f64, &str); 3] = [(0.5, 1.0, "sing"), (1.5, 1.0, "-"), (3.0, 2.0, "morning")];

	fn at(sample: i64, rate: f64) -> Position {
		let beats = sample as f64 / rate * DEFAULT_BPM / 60.0;
		Position { playing: true, beats: Some(beats), bpm: Some(DEFAULT_BPM), offline: true }
	}

	// play these samples of the song in blocks of these sizes, over and over
	fn play(p: &mut Playback, rate: f64, from: i64, n: usize, blocks: &[usize]) -> Vec<f32> {
		let mut out = vec![0.0; n];
		let mut done = 0;
		for &size in blocks.iter().cycle() {
			let end = (done + size).min(n);
			let pos = at(from + done as i64, rate);
			p.render(pos, &mut out[done..end], |_| sung(VOICES[0], 1.0));
			done = end;
			if done == n { break; }
		}
		out
	}

	fn largest_step(x: &[f32]) -> f32 { x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max) }

	fn loudest(x: &[f32]) -> f32 { x.iter().fold(0.0, |m, s| s.abs().max(m)) }

	// seconds until the sound starts
	fn onset(x: &[f32], rate: f64) -> f64 {
		let i = x.iter().position(|s| s.abs() > 0.05).expect("silent");
		i as f64 / rate
	}

	#[test]
	fn playback_is_on_the_beat() {
		let mut singer = glottis::Singer::new();
		let plan = singer.plan(&crate::planner::engine_notes(&score(&[(4.0, 2.0, "ah")]), DEFAULT_BPM), &[]);
		let mut player = Player::new();
		let direct: Vec<f32> = (0..44100 * 3).map(|_| player.next(&plan)).collect();
		let wanted = onset(&direct, 44100.0);
		assert!((wanted - 2.0).abs() < 0.03, "{}", wanted);
		for rate in [44100.0, 48000.0, 96000.0] {
			let (mut p, _) = playback(&[(4.0, 2.0, "ah")], rate);
			let got = onset(&play(&mut p, rate, 0, rate as usize * 3, &[512]), rate);
			assert!((got - wanted).abs() < 0.003, "{} at {}", got, rate);
		}
	}

	// play the song through audio on the main input or the sidechain, in blocks of these sizes
	fn play_through(audio: &[f32], from: Carrier, rate: f64, blocks: &[usize]) -> Vec<f32> {
		let (mut p, _) = playback(&SONG, rate);
		let through = Delivery { sources: Sources { carrier: from, noise: false }, ..sung(VOICES[0], 1.0) };
		let mut out = vec![0.0; audio.len()];
		let mut done = 0;
		for &size in blocks.iter().cycle() {
			let end = (done + size).min(out.len());
			let mut heard = audio[done..end].to_vec();
			let mut silent = vec![0.0; end - done];
			let (main, side) = if from == Carrier::Input { (&mut heard, &mut silent) } else { (&mut silent, &mut heard) };
			p.hear(&[&mut main[..]], &[&mut side[..]], end - done);
			p.render(at(done as i64, rate), &mut out[done..end], |_| through);
			done = end;
			if done == out.len() { break; }
		}
		out
	}

	fn saw(hz: f64, rate: f64, n: usize) -> Vec<f32> {
		(0..n).map(|i| ((i as f64 * hz / rate).fract() * 2.0 - 1.0) as f32 * 0.5).collect()
	}

	// the period, in samples, of a stretch: the shortest lag it repeats at nearly as closely as at its best
	fn period(x: &[f32], shortest: usize, longest: usize) -> usize {
		let n = x.len() - longest;
		let dot = |lag: usize| x[..n].iter().zip(&x[lag..lag + n]).map(|(a, b)| a * b).sum::<f32>();
		let best = (shortest..longest).map(dot).fold(0.0, f32::max);
		(shortest..longest).find(|&lag| dot(lag) > 0.9 * best).unwrap_or(0)
	}

	#[test]
	fn the_voice_sings_at_the_inputs_pitch() {
		// the notes are middle C; the carrier is an octave and a bit below
		let rate = 48000.0;
		for from in [Carrier::Input, Carrier::Sidechain] {
			let out = play_through(&saw(110.0, rate, 48000 * 2), from, rate, &[512]);
			let vowel = &out[33000..33000 + 4800];
			assert!(loudest(vowel) > 0.05, "{:?}", from);
			let wanted = rate / 110.0;
			let got = period(vowel, 100, 1000) as f64;
			// the notes' own would be 184 samples
			assert!((got / wanted - 1.0).abs() < 0.02, "{:?}: {} samples against {}", from, got, wanted);
		}
	}

	#[test]
	fn the_input_is_heard_the_same_in_any_block_size() {
		let carrier = saw(110.0, 48000.0, 48000 * 2);
		let whole = play_through(&carrier, Carrier::Input, 48000.0, &[512]);
		for blocks in [&[1][..], &[64], &[5, 900, 1, 64, 333, 4096, 2]] {
			assert!(play_through(&carrier, Carrier::Input, 48000.0, blocks) == whole, "{:?}", blocks);
		}
	}

	#[test]
	fn block_size_does_not_matter() {
		let sing = |blocks: &[usize]| {
			let (mut p, _) = playback(&SONG, 48000.0);
			play(&mut p, 48000.0, 0, 48000 * 3, blocks)
		};
		let whole = sing(&[512]);
		assert!(loudest(&whole) > 0.1);
		for blocks in [&[1][..], &[37], &[64], &[8192], &[5, 900, 1, 64, 333, 4096, 2]] {
			assert!(sing(blocks) == whole, "{:?}", blocks);
		}
	}

	#[test]
	fn a_jump_is_heard_at_once() {
		let (mut p, _) = playback(&SONG, 48000.0);
		let straight = play(&mut p, 48000.0, 0, 48000 * 3, &[512]);
		p.reset();
		let before = play(&mut p, 48000.0, 0, 24576, &[512]);
		let after = play(&mut p, 48000.0, 48000 * 2, 24000, &[512]);
		// past the fade it is where it would have been. not to the sample: an output sample can fall between two of
		// the engine's
		let there = &straight[48000 * 2 + 240..48000 * 2 + 24000];
		let error: f32 = after[240..].iter().zip(there).map(|(a, b)| (a - b) * (a - b)).sum();
		let power: f32 = there.iter().map(|s| s * s).sum();
		assert!(error < power * 0.01, "{} of {}", error, power);
		let joined = [before, after].concat();
		assert!(largest_step(&joined) < 1.2 * largest_step(&straight));
	}

	#[test]
	fn a_stop_fades_out() {
		let (mut p, _) = playback(&SONG, 48000.0);
		let mut x = play(&mut p, 48000.0, 0, 36864, &[512]);
		let straight = largest_step(&x);
		assert!(loudest(&x[36000..]) > 0.05);
		let mut out = [0.0; 512];
		p.render(Position { playing: false, ..at(36864, 48000.0) }, &mut out, |_| sung(VOICES[0], 1.0));
		x.extend(out);
		assert!(largest_step(&x) < 1.2 * straight);
		assert_eq!(loudest(&out[288..]), 0.0);
	}

	#[test]
	fn no_position_is_silence() {
		let (mut p, _) = playback(&SONG, 48000.0);
		let here = at(24000, 48000.0);
		let nowhere = [
			Position { beats: None, ..here }, Position { bpm: None, ..here }, Position { bpm: Some(0.0), ..here },
			Position { beats: Some(f64::NAN), ..here }, Position { beats: Some(-8.0), ..here },
		];
		for pos in nowhere {
			let mut out = [1.0; 4096];
			p.render(pos, &mut out, |_| sung(VOICES[0], 1.0));
			assert_eq!(loudest(&out[512..]), 0.0, "{:?}", pos);
		}
	}

	#[test]
	fn a_new_tempo_lines_up_again() {
		let (mut p, _) = playback(&[(4.0, 2.0, "ah")], 48000.0);
		play(&mut p, 48000.0, 0, 4096, &[512]);
		// the same beat comes at twice the time
		let mut x = vec![0.0; 48000 * 5];
		for (i, block) in x.chunks_mut(512).enumerate() {
			let beats = i as f64 * 512.0 / 48000.0;
			let pos = Position { playing: true, beats: Some(beats), bpm: Some(60.0), offline: true };
			p.render(pos, block, |_| sung(VOICES[0], 1.0));
		}
		let got = onset(&x, 48000.0);
		assert!((got - 4.0).abs() < 0.03, "{}", got);
	}

	// play a song of one tempo after another, each the tempo of a block. returns the beat it ended on too
	fn play_tempos(p: &mut Playback, bpms: impl Iterator<Item = f64>) -> (Vec<f32>, f64) {
		let mut x = Vec::new();
		let mut beats = 0.0;
		for bpm in bpms {
			let mut block = [0.0; 512];
			let pos = Position { playing: true, beats: Some(beats), bpm: Some(bpm), offline: true };
			p.render(pos, &mut block, |_| sung(VOICES[0], 0.0));
			x.extend(block);
			beats += 512.0 / 48000.0 * bpm / 60.0;
		}
		(x, beats)
	}

	// how unlike the one before it the most uneven pulse of a steady tone is, 0 to 1
	fn roughest_pulse(x: &[f32], hz: f64) -> f32 {
		let period = 48000.0 / hz;
		let mut worst = 0.0f32;
		for start in (0..x.len() - 3 * period as usize).step_by(100) {
			let mut best = 0.0f32;
			let n = period as usize;
			for lag in (period * 0.94) as usize..(period * 1.06) as usize {
				let (a, b) = (&x[start..start + n], &x[start + lag..start + lag + n]);
				let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
				best = best.max(dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-9));
			}
			worst = worst.max(1.0 - best);
		}
		worst
	}

	#[test]
	fn a_moving_tempo_keeps_the_voice_smooth() {
		const NOTE: [(f64, f64, &str); 1] = [(0.0, 60.0, "ah")];
		let hz = 440.0 * 2f64.powf(-9.0 / 12.0);
		let (mut p, _) = playback(&NOTE, 48000.0);
		let (still, _) = play_tempos(&mut p, (0..300).map(|_| 120.0));
		let (mut p, _) = playback(&NOTE, 48000.0);
		// up by a fifth in a second, as a drag of the DAW's tempo
		let (moved, _) = play_tempos(&mut p, (0..300).map(|i| 120.0 + 22.0 * ((i as f64 - 100.0) / 94.0).clamp(0.0, 1.0)));
		let part = 48000..48000 * 2;
		let (still, moved) = (roughest_pulse(&still[part.clone()], hz), roughest_pulse(&moved[part], hz));
		assert!(moved < 2.0 * still + 0.02, "{} for {}", moved, still);
	}

	#[test]
	fn a_moving_tempo_stays_on_the_beat() {
		let (mut p, _) = playback(&[(0.0, 1.0, "ah"), (8.0, 2.0, "ah")], 48000.0);
		// down and up again, all the way to the second note
		let bpms: Vec<f64> = (0..600).map(|i| 120.0 + 60.0 * (i as f64 * 0.02).sin()).collect();
		let (x, _) = play_tempos(&mut p, bpms.iter().copied());
		let mut beat = 0.0;
		let due = bpms.iter().position(|bpm| {
			beat += 512.0 / 48000.0 * bpm / 60.0;
			beat >= 8.0
		});
		let due = due.unwrap() as f64 * 512.0 / 48000.0;
		let from = 48000;
		let got = 1.0 + onset(&x[from..], 48000.0);
		assert!((got - due).abs() < 0.04, "{} for {}", got, due);
	}

	#[test]
	fn the_tempo_is_learned_while_stopped() {
		let (mut p, shared) = playback(&SONG, 48000.0);
		let stopped = Position { playing: false, beats: Some(0.0), bpm: Some(90.0), offline: false };
		p.render(stopped, &mut [0.0; 64], |_| sung(VOICES[0], 1.0));
		assert_eq!(shared.bpm.load(Ordering::Relaxed), 90.0);
	}

	#[test]
	fn a_new_rate_keeps_the_plan() {
		let (mut p, _) = playback(&SONG, 48000.0);
		play(&mut p, 48000.0, 0, 48000, &[512]);
		p.set_rate(96000.0, 8192);
		// a live block, which doesn't wait for a plan
		let mut out = [0.0; 8192];
		p.render(Position { offline: false, ..at(96000, 96000.0) }, &mut out, |_| sung(VOICES[0], 1.0));
		assert!(loudest(&out) > 0.05);
	}

	#[test]
	fn an_export_waits_for_the_song() {
		let (mut p, shared) = playback(&SONG, 48000.0);
		play(&mut p, 48000.0, 0, 48000, &[512]);
		let edited = [(0.0, 1.0, "new"), (1.0, 2.0, "day")];
		shared.song.write().score = score(&edited);
		p.reset();
		let first = play(&mut p, 48000.0, 0, 96000, &[512]);
		p.reset();
		assert!(play(&mut p, 48000.0, 0, 96000, &[512]) == first);
		let (mut fresh, _) = playback(&edited, 48000.0);
		assert!(play(&mut fresh, 48000.0, 0, 96000, &[512]) == first);
	}

	#[test]
	fn expression_can_move_while_it_sings() {
		const NOTE: [(f64, f64, &str); 1] = [(0.5, 8.0, "ah")];
		let take = |expression: &dyn Fn(usize) -> f32| {
			let (mut p, _) = playback(&NOTE, 48000.0);
			let mut x = vec![0.0; 48000 * 4];
			for (i, block) in x.chunks_mut(512).enumerate() {
				p.render(at(i as i64 * 512, 48000.0), block, |_| sung(VOICES[0], expression(i * 512)));
			}
			x
		};
		let (flat, full) = (take(&|_| 0.0), take(&|_| 1.0));
		let moved = take(&|sample| if sample < 96000 { 0.0 } else { 1.0 });
		assert!(flat != full);
		// the same as without any until it moves, and then as loud as with all of it
		assert!(moved[..95000] == flat[..95000]);
		let power = |x: &[f32]| x[110000..130000].iter().map(|s| s * s).sum::<f32>();
		assert!((power(&moved) / power(&full) - 1.0).abs() < 0.05);
		assert!((power(&flat) / power(&full) - 1.0).abs() > 0.1);
	}

	#[test]
	fn rap_can_be_switched_while_it_sings() {
		let take = |style_at: &dyn Fn(usize) -> Style| {
			let (mut p, _) = playback(&[(0.5, 8.0, "ah")], 48000.0);
			let mut x = vec![0.0; 48000 * 4];
			for (i, block) in x.chunks_mut(512).enumerate() {
				let delivery = Delivery { style: style_at(i * 512), ..sung(VOICES[0], 1.0) };
				p.render(at(i as i64 * 512, 48000.0), block, |_| delivery);
			}
			x
		};
		let (song, rap) = (take(&|_| Style::Sing), take(&|_| Style::Rap));
		let switched = take(&|sample| if sample < 96000 { Style::Sing } else { Style::Rap });
		assert!(switched[..95000] == song[..95000]);
		assert!(switched[97000..] != song[97000..]);
		assert!(largest_step(&switched) < 1.2 * largest_step(&song).max(largest_step(&rap)));
	}

	#[test]
	fn rendering_does_not_allocate() {
		let (mut p, shared) = playback(&SONG, 48000.0);
		play(&mut p, 48000.0, 0, 512, &[512]);
		shared.song.write().score.set_lyric(0, "ring");
		let key = crate::planner::plan_key(&shared.song.read().score, DEFAULT_BPM);
		while shared.done.load(std::sync::atomic::Ordering::Acquire) != key { std::thread::yield_now(); }
		let mut out = [0.0; 512];
		let live = |sample: i64| Position { offline: false, ..at(sample, 48000.0) };
		let before = crate::test_alloc::count();
		assert!(before > 0, "the counter is off");
		for i in 1..40 { p.render(live(i * 512), &mut out, |_| sung(VOICES[0], 1.0)); }
		for i in 0..40 { p.render(live(96000 + i * 512), &mut out, |_| sung(VOICES[2], 1.0)); }
		let rapped = Delivery { style: Style::Rap, ..sung(VOICES[0], 1.0) };
		for i in 40..80 { p.render(live(96000 + i * 512), &mut out, |_| rapped); }
		for _ in 0..4 { p.render(Position { playing: false, ..live(0) }, &mut out, |_| sung(VOICES[0], 1.0)); }
		assert_eq!(crate::test_alloc::count() - before, 0);
		// and it did change plans on the way
		assert!(p.planner.plans.is_empty());
	}

	const BIRTHDAY: [(u8, f64, &str); 25] = [
		(60, 0.75, "happy"), (60, 0.25, "-"), (62, 1.0, "birthday"), (60, 1.0, "-"), (65, 1.0, "to"), (64, 2.0, "you"),
		(60, 0.75, "happy"), (60, 0.25, "-"), (62, 1.0, "birthday"), (60, 1.0, "-"), (67, 1.0, "to"), (65, 2.0, "you"),
		(60, 0.75, "happy"), (60, 0.25, "-"), (72, 1.0, "birthday"), (69, 1.0, "-"), (65, 1.0, "dear"),
		(64, 1.0, "glottis"), (62, 1.0, "-"),
		(70, 0.75, "happy"), (70, 0.25, "-"), (69, 1.0, "birthday"), (65, 1.0, "-"), (67, 1.0, "to"), (65, 3.0, "you"),
	];

	fn write_wav(path: &std::path::Path, x: &[f32]) {
		let data: Vec<u8> = x.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
		let mut wav = b"RIFF".to_vec();
		wav.extend((36 + data.len() as u32).to_le_bytes());
		wav.extend(b"WAVEfmt ");
		for n in [16u32, 1 | 1 << 16, 48000, 96000, 2 | 16 << 16] { wav.extend(n.to_le_bytes()); }
		wav.extend(b"data");
		wav.extend((data.len() as u32).to_le_bytes());
		wav.extend(data);
		std::fs::write(path, wav).unwrap();
	}

	// the tune while the DAW's tempo is dragged up and down, in real time: cargo test tempo_drag -- --ignored
	#[test]
	#[ignore]
	fn render_a_tempo_drag_for_listening() {
		let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../experiments/singer");
		std::fs::create_dir_all(&dir).unwrap();
		let mut beat = 1.0;
		let mut notes = Vec::new();
		for (key, len, lyric) in BIRTHDAY {
			notes.push(SongNote::new(beat, len, key, lyric));
			beat += len;
		}
		let shared = Arc::new(Shared::new(Arc::default()));
		shared.song.write().score.replace(&[], notes);
		let mut p = Playback::new(Planner::start(shared.clone()), shared, 48000.0, 8192);
		let mut x = vec![0.0; 48000 * 16];
		let mut beats = 0.0;
		for (i, block) in x.chunks_mut(512).enumerate() {
			let t = i as f64 * 512.0 / 48000.0;
			// still, a drag over 3 s, still again
			let bpm = 120.0 + 50.0 * (std::f64::consts::TAU * ((t - 3.0) / 3.0).clamp(0.0, 1.0)).sin();
			p.render(Position { playing: true, beats: Some(beats), bpm: Some(bpm), offline: i == 0 }, block, |_| {
				sung(VOICES[0], 1.0)
			});
			beats += 512.0 / 48000.0 * bpm / 60.0;
			std::thread::sleep(Duration::from_secs_f64(512.0 / 48000.0));
		}
		write_wav(&dir.join("tempo_drag.wav"), &x);
	}

	const LISTENING_SAMPLES: usize = 48000 * 17;

	fn birthday() -> Score {
		let mut beat = 1.0;
		let mut notes = Vec::new();
		for (key, len, lyric) in BIRTHDAY {
			notes.push(SongNote::new(beat, len, key, lyric));
			beat += len;
		}
		let mut score = Score::default();
		score.replace(&[], notes);
		score
	}

	// a score sung from its start, the voice at each block given by the seconds sung
	fn sung_score(score: Score, voice_at: &dyn Fn(f32) -> Delivery) -> Vec<f32> {
		let shared = Arc::new(Shared::new(Arc::default()));
		shared.song.write().score = score;
		let mut p = Playback::new(Planner::start(shared.clone()), shared, 48000.0, 8192);
		let mut x = vec![0.0; LISTENING_SAMPLES];
		let mut seconds = 0.0;
		for (i, block) in x.chunks_mut(512).enumerate() {
			p.render(at(i as i64 * 512, 48000.0), block, |n| {
				seconds += n as f32 / 48000.0;
				voice_at(seconds)
			});
		}
		x
	}

	fn listening_dir(name: &str) -> std::path::PathBuf {
		let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../experiments/singer").join(name);
		std::fs::create_dir_all(&dir).unwrap();
		dir
	}

	// the tune as the singer works the pitch out, and with an arch drawn over two of its notes:
	// cargo test drawn_pitch_for -- --ignored
	#[test]
	#[ignore]
	fn render_drawn_pitch_for_listening() {
		let dir = listening_dir("ab_drawn_pitch");
		let plain = birthday();
		let mut drawn = plain.clone();
		for note in plain.notes().iter().filter(|n| n.lyric == "dear" || n.lyric == "you") {
			let steps = (note.len / PITCH_STEP) as i64;
			let arch = |step: i64| 3.0 * (step as f32 / steps as f32 * std::f32::consts::PI).sin();
			let line: Vec<(f64, f32)> =
				(0..=steps).map(|step| (note.start + step as f64 * PITCH_STEP, note.key as f32 + arch(step))).collect();
			drawn.draw_pitch(&line);
		}
		write_wav(&dir.join("0_worked_out.wav"), &sung_score(plain, &|_| sung(VOICES[0], 1.0)));
		write_wav(&dir.join("1_drawn.wav"), &sung_score(drawn, &|_| sung(VOICES[0], 1.0)));
	}

	// writes WAV files to experiments/singer: cargo test listening -- --ignored
	#[test]
	#[ignore]
	fn render_for_listening() {
		let dir = listening_dir("");
		let render = |name: &str, voice_at: &dyn Fn(f32) -> Delivery| {
			write_wav(&dir.join(name), &sung_score(birthday(), voice_at));
		};
		for (n, voice) in VOICES.iter().enumerate() { render(&format!("voice_{}.wav", n), &|_| sung(*voice, 1.0)); }
		let sweep = |t: f32, seconds: f32| 0.5 - 0.5 * (t / seconds * std::f32::consts::TAU).cos();
		let moved = |change: &dyn Fn(&mut Voice, f32), t: f32| {
			let mut v = VOICES[0];
			change(&mut v, t);
			sung(v, 1.0)
		};
		render("rap_male.wav", &|_| Delivery { style: Style::Rap, ..sung(VOICES[0], 1.0) });
		render("rap_female.wav", &|_| Delivery { style: Style::Rap, ..sung(VOICES[2], 1.0) });
		// the third line starts at 8.5 s
		render("sing_then_rap.wav", &|t| {
			Delivery { style: if t < 8.45 { Style::Sing } else { Style::Rap }, ..sung(VOICES[0], 1.0) }
		});
		render("automated_f1.wav", &|t| moved(&|v, t| v.f1 = 80.0 + 60.0 * sweep(t, 1.0), t));
		render("automated_tilt.wav", &|t| moved(&|v, t| v.rd = 50.0 + 200.0 * sweep(t, 2.0), t));
		render("automated_all_formants.wav", &|t| moved(&|v, t| {
			for f in [&mut v.f1, &mut v.f2, &mut v.f3, &mut v.fhi] { *f = 80.0 + 50.0 * sweep(t, 4.0); }
		}, t));
	}
}
