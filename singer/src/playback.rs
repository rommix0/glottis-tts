/*

PLAYBACK

sings the newest plan along with the DAW. it runs on by itself while the DAW
plays, and goes to the DAW's position when that is somewhere else. a start, a
stop, a jump and a new plan each cross over in FADE_S from one line to
another, so none of them clicks. changes are looked for at the start of each
block and wait for a fade to finish.

render() never allocates or locks. only an export may wait, for the song to be
planned as it is now.

*/

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use glottis::{Player, VOICES, Voice};
use crate::planner::{Planned, Planner, Shared, plan_key};
use crate::resample::{ENGINE_RATE, Resampler};

pub const VOICE_EVERY: usize = 64;		// samples between looks at the voice controls
const FADE_S:     f64 = 0.005;
const MAX_DRIFT:  f64 = 0.005 * ENGINE_RATE;	// further than this from the DAW is a jump
const SAME_TEMPO: f64 = 1e-6;			// relative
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
	fn place(&self) -> Option<(f64, f64)> {
		let beats = self.beats.filter(|b| self.playing && b.is_finite())?;
		Some((beats, self.tempo()?))
	}

	fn tempo(&self) -> Option<f64> { self.bpm.filter(|b| b.is_finite() && *b > 0.0) }
}

fn fade_len(rate: f64) -> usize { (FADE_S * rate) as usize + 1 }

// one singing of a plan
struct Line {
	player:    Player,
	resampler: Resampler,
	on:        bool,
}
impl Line {
	fn new(rate: f64) -> Line { Line { player: Player::new(), resampler: Resampler::new(rate), on: false } }

	fn next(&mut self, plan: Option<&Planned>) -> f32 {
		match plan {
			Some(planned) if self.on => self.resampler.next(&mut self.player, &planned.plan),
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
	fade:      usize,					// samples left of the fade
	fade_len:  usize,
	voice:     Voice,
	expression: f32,
	voice_due: usize,					// samples until the next look at the voice controls
}
impl Playback {
	pub fn new(planner: Planner, shared: Arc<Shared>, rate: f64) -> Playback {
		Playback {
			planner,
			shared,
			plan: None,
			old_plan: None,
			now: Line::new(rate),
			old: Line::new(rate),
			fade: 0,
			fade_len: fade_len(rate),
			voice: VOICES[0],
			expression: 1.0,
			voice_due: 0,
		}
	}

	// sing at another sample rate. the plan is the same at any
	pub fn set_rate(&mut self, rate: f64) {
		self.now = Line::new(rate);
		self.old = Line::new(rate);
		self.fade_len = fade_len(rate);
		self.reset();
	}

	// silent until the next block
	pub fn reset(&mut self) {
		self.now.on = false;
		self.old.on = false;
		self.fade = 0;
		self.voice_due = 0;
	}

	// fill a block. voice gives the controls, the voice's and the expression, as they are after that many more samples
	pub fn render(&mut self, pos: Position, out: &mut [f32], mut voice: impl FnMut(usize) -> (Voice, f32)) {
		if self.voice_due == 0 { self.set_voice(&mut voice); }
		self.follow(pos);
		for x in out.iter_mut() {
			if self.voice_due == 0 { self.set_voice(&mut voice); }
			self.voice_due -= 1;
			*x = self.next();
		}
	}

	fn set_voice(&mut self, voice: &mut impl FnMut(usize) -> (Voice, f32)) {
		(self.voice, self.expression) = voice(VOICE_EVERY);
		for line in [&mut self.now, &mut self.old] {
			line.player.set_voice(self.voice);
			line.player.set_expression(self.expression);
		}
		self.voice_due = VOICE_EVERY;
	}

	fn next(&mut self) -> f32 {
		let x = self.now.next(self.plan.as_deref());
		if self.fade == 0 { return x; }
		let old = self.old.next(self.old_plan.as_deref().or(self.plan.as_deref()));
		let left = self.fade as f32 / self.fade_len as f32;
		self.fade -= 1;
		if self.fade == 0 { self.old.on = false; }
		x + (old - x) * left
	}

	// start, stop, jump or change plans, if the DAW or the song asks for it
	fn follow(&mut self, pos: Position) {
		// while stopped too, so the plan is ready when it starts
		if let Some(bpm) = pos.tempo() { self.shared.bpm.store(bpm, Ordering::Relaxed); }
		let place = pos.place();
		if let Some((_, bpm)) = place.filter(|_| pos.offline) { self.wait_for_plan(bpm); }
		if self.fade > 0 { return; }
		self.hand_back();
		let is_new = self.old_plan.is_none() && self.take_plan();
		let wanted = place.zip(self.plan.as_ref()).map(|((beats, bpm), planned)| {
			(beats * 60.0 / planned.bpm * ENGINE_RATE, (bpm / planned.bpm - 1.0).abs() < SAME_TEMPO)
		});
		match wanted {
			Some((at, same_tempo)) => {
				// at another tempo than the plan's it can only run on until the new plan is there
				let is_off = same_tempo && (at - self.now.resampler.at()).abs() > MAX_DRIFT;
				if is_new || !self.now.on || is_off { self.cross_to(Some(at)); }
			}
			None if self.now.on => self.cross_to(None),
			None => (),
		}
	}

	// cross over to singing from a place in the plan, or to silence
	fn cross_to(&mut self, at: Option<f64>) {
		std::mem::swap(&mut self.now, &mut self.old);
		self.fade = self.fade_len;
		self.now.on = false;
		if let (Some(at), Some(planned)) = (at, &self.plan) {
			self.now.player.set_voice(self.voice);
			self.now.player.set_expression(self.expression);
			self.now.resampler.start(&mut self.now.player, &planned.plan, at);
			self.now.on = true;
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

	fn wait_for_plan(&self, bpm: f64) {
		let key = plan_key(&self.shared.song.read().score, bpm);
		let start = Instant::now();
		while self.shared.done.load(Ordering::Acquire) != key && start.elapsed() < EXPORT_WAIT {
			std::thread::sleep(Duration::from_millis(1));
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::planner::DEFAULT_BPM;
	use crate::score::{Score, SongNote};
	use glottis::VOICES;

	fn score(notes: &[(f64, f64, &str)]) -> Score {
		let notes = notes.iter().map(|&(start, len, lyric)| SongNote { start, len, key: 60, lyric: lyric.into() });
		let mut score = Score::default();
		score.replace(&[], notes.collect());
		score
	}

	// a playback of these notes, which an offline render waits for
	fn playback(notes: &[(f64, f64, &str)], rate: f64) -> (Playback, Arc<Shared>) {
		let shared = Arc::new(Shared::new(Arc::default()));
		shared.song.write().score = score(notes);
		(Playback::new(Planner::start(shared.clone()), shared.clone(), rate), shared)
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
			p.render(pos, &mut out[done..end], |_| (VOICES[0], 1.0));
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
		let plan = singer.plan(&crate::planner::engine_notes(&score(&[(4.0, 2.0, "ah")]), DEFAULT_BPM));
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
		p.render(Position { playing: false, ..at(36864, 48000.0) }, &mut out, |_| (VOICES[0], 1.0));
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
			p.render(pos, &mut out, |_| (VOICES[0], 1.0));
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
			p.render(pos, block, |_| (VOICES[0], 1.0));
		}
		let got = onset(&x, 48000.0);
		assert!((got - 4.0).abs() < 0.03, "{}", got);
	}

	#[test]
	fn the_tempo_is_learned_while_stopped() {
		let (mut p, shared) = playback(&SONG, 48000.0);
		let stopped = Position { playing: false, beats: Some(0.0), bpm: Some(90.0), offline: false };
		p.render(stopped, &mut [0.0; 64], |_| (VOICES[0], 1.0));
		assert_eq!(shared.bpm.load(Ordering::Relaxed), 90.0);
	}

	#[test]
	fn a_new_rate_keeps_the_plan() {
		let (mut p, _) = playback(&SONG, 48000.0);
		play(&mut p, 48000.0, 0, 48000, &[512]);
		p.set_rate(96000.0);
		// a live block, which doesn't wait for a plan
		let mut out = [0.0; 8192];
		p.render(Position { offline: false, ..at(96000, 96000.0) }, &mut out, |_| (VOICES[0], 1.0));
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
		let sung = |expression: &dyn Fn(usize) -> f32| {
			let (mut p, _) = playback(&NOTE, 48000.0);
			let mut x = vec![0.0; 48000 * 4];
			for (i, block) in x.chunks_mut(512).enumerate() {
				p.render(at(i as i64 * 512, 48000.0), block, |_| (VOICES[0], expression(i * 512)));
			}
			x
		};
		let (flat, full) = (sung(&|_| 0.0), sung(&|_| 1.0));
		let moved = sung(&|sample| if sample < 96000 { 0.0 } else { 1.0 });
		assert!(flat != full);
		// the same as without any until it moves, and then as loud as with all of it
		assert!(moved[..95000] == flat[..95000]);
		let power = |x: &[f32]| x[110000..130000].iter().map(|s| s * s).sum::<f32>();
		assert!((power(&moved) / power(&full) - 1.0).abs() < 0.05);
		assert!((power(&flat) / power(&full) - 1.0).abs() > 0.1);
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
		for i in 1..40 { p.render(live(i * 512), &mut out, |_| (VOICES[0], 1.0)); }
		for i in 0..40 { p.render(live(96000 + i * 512), &mut out, |_| (VOICES[2], 1.0)); }
		for _ in 0..4 { p.render(Position { playing: false, ..live(0) }, &mut out, |_| (VOICES[0], 1.0)); }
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

	// writes WAV files to experiments/singer: cargo test listening -- --ignored
	#[test]
	#[ignore]
	fn render_for_listening() {
		const SAMPLES: usize = 48000 * 17;
		let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../experiments/singer");
		std::fs::create_dir_all(&dir).unwrap();
		let mut beat = 1.0;
		let mut notes = Vec::new();
		for (key, len, lyric) in BIRTHDAY {
			notes.push(SongNote { start: beat, len, key, lyric: lyric.into() });
			beat += len;
		}
		let render = |name: &str, voice_at: &dyn Fn(f32) -> (Voice, f32)| {
			let shared = Arc::new(Shared::new(Arc::default()));
			shared.song.write().score.replace(&[], notes.clone());
			let mut p = Playback::new(Planner::start(shared.clone()), shared, 48000.0);
			let mut x = vec![0.0; SAMPLES];
			let mut seconds = 0.0;
			for (i, block) in x.chunks_mut(512).enumerate() {
				p.render(at(i as i64 * 512, 48000.0), block, |n| {
					seconds += n as f32 / 48000.0;
					voice_at(seconds)
				});
			}
			write_wav(&dir.join(name), &x);
		};
		for (n, voice) in VOICES.iter().enumerate() { render(&format!("voice_{}.wav", n), &|_| (*voice, 1.0)); }
		let sweep = |t: f32, seconds: f32| 0.5 - 0.5 * (t / seconds * std::f32::consts::TAU).cos();
		let moved = |change: &dyn Fn(&mut Voice, f32), t: f32| {
			let mut v = VOICES[0];
			change(&mut v, t);
			(v, 1.0)
		};
		render("automated_f1.wav", &|t| moved(&|v, t| v.f1 = 80.0 + 60.0 * sweep(t, 1.0), t));
		render("automated_tilt.wav", &|t| moved(&|v, t| v.rd = 50.0 + 200.0 * sweep(t, 2.0), t));
		render("automated_all_formants.wav", &|t| moved(&|v, t| {
			for f in [&mut v.f1, &mut v.f2, &mut v.f3, &mut v.fhi] { *f = 80.0 + 50.0 * sweep(t, 4.0); }
		}, t));
	}
}
