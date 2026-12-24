/*

THE PLANNER

turns the score into notes the engine sings, and works them out ahead on a
thread of its own whenever the notes, the lyrics, their language, the drawn
pitch or the tempo change. the pitch of each plan is kept for the window to show. the
audio callback takes each finished plan from one queue and hands it back on
another, so nothing is allocated or freed there. a plan carries the notes too,
for the MIDI out.

*/

use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use atomic_float::AtomicF64;
use crossbeam::queue::ArrayQueue;
use glottis::{Language, Note, Pitch, Plan, Singer};
use parking_lot::RwLock;
use crate::midi::MidiNote;
use crate::score::{SavedSong, Score, SongNote};

pub const DEFAULT_BPM: f64 = 120.0;
const LOOK_EVERY: Duration = Duration::from_millis(20);
const SPENT_PLANS: usize = 4;
const JOIN_MS: f32 = 50.0;		// drawn points closer than this are on one line, across notes that touch

// the pitch of the last plan, to show it
pub struct ShownPitch {
	pub pitch: Pitch,
	pub bpm:   f64,
}

// what the window, the planner and the audio callback have in common
pub struct Shared {
	pub song:     Arc<RwLock<SavedSong>>,
	pub bpm:      AtomicF64,	// the DAW's tempo
	pub playhead: AtomicF64,	// the DAW's position in beats, NaN if it gives none
	pub bar:      AtomicF64,	// beats in a bar of the DAW's
	pub planning: AtomicBool,
	pub failed:   AtomicBool,	// the song as it is can't be planned
	pub done:     AtomicU64,	// the key of the last song planned, or given up on
	pub shown:    RwLock<Option<Arc<ShownPitch>>>,
}
impl Shared {
	pub fn new(song: Arc<RwLock<SavedSong>>) -> Shared {
		Shared {
			song,
			bpm: AtomicF64::new(DEFAULT_BPM),
			playhead: AtomicF64::new(f64::NAN),
			bar: AtomicF64::new(4.0),
			planning: AtomicBool::new(false),
			failed: AtomicBool::new(false),
			done: AtomicU64::new(0),
			shown: RwLock::new(None),
		}
	}
}

// the score as the engine takes it: lengths in ms, rests in the gaps, and notes that have a problem silent
pub fn engine_notes(score: &Score, bpm: f64) -> Vec<Note<'_>> {
	let ms = |beats: f64| (beats * 60000.0 / bpm) as f32;
	let rest = |beats: f64| Note { key: 0, ms: ms(beats), lyric: "" };
	let mut out = Vec::new();
	let mut at = 0.0;
	for (i, note) in score.notes().iter().enumerate() {
		if note.start > at { out.push(rest(note.start - at)); }
		let next = score.notes().get(i + 1).filter(|_| score.rest_before(i + 1, bpm) == 0.0);
		at = next.map_or(note.end(), |n| n.start);
		let lyric = if score.problem(i, bpm).is_some() { "" } else { &note.lyric };
		out.push(Note { key: note.key, ms: ms(at - note.start), lyric });
	}
	out
}

// the pitch lines drawn on the notes, as the engine takes them: in ms and keys
pub fn drawn_lines(score: &Score, bpm: f64) -> Vec<Vec<(f32, f32)>> {
	let mut lines: Vec<Vec<(f32, f32)>> = Vec::new();
	for (beat, key) in score.notes().iter().flat_map(SongNote::drawn_pitch) {
		let ms = (beat * 60000.0 / bpm) as f32;
		let last = lines.last().and_then(|line| line.last()).map(|p| p.0);
		match (lines.last_mut(), last) {
			// where two notes meet, both can have a point
			(Some(line), Some(at)) if ms - at <= JOIN_MS => if ms > at { line.push((ms, key)) },
			_ => lines.push(vec![(ms, key)]),
		}
	}
	lines
}

// tells one song and tempo from another
pub fn plan_key(score: &Score, bpm: f64) -> u64 {
	let mut h = DefaultHasher::new();
	bpm.to_bits().hash(&mut h);
	(score.language == Language::Spanish).hash(&mut h);
	for n in score.notes() {
		(n.start.to_bits(), n.len.to_bits(), n.key, &n.lyric).hash(&mut h);
		for &(beat, bend) in &n.pitch { (beat.to_bits(), bend.to_bits()).hash(&mut h); }
	}
	h.finish()
}

pub struct Planned {
	pub plan:  Plan,
	pub bpm:   f64,
	pub notes: Vec<MidiNote>,	// the score's notes, for the MIDI out
}

pub struct Planner {
	pub plans: Arc<ArrayQueue<Box<Planned>>>,	// the newest plan, until it is taken
	pub spent: Arc<ArrayQueue<Box<Planned>>>,	// plans to free
	quit:      Arc<AtomicBool>,
	thread:    Option<JoinHandle<()>>,
}
impl Planner {
	pub fn start(shared: Arc<Shared>) -> Planner {
		let mut singer = Singer::new();
		Planner::start_with(shared, move |score, bpm| {
			singer.set_language(score.language);
			singer.plan(&engine_notes(score, bpm), &drawn_lines(score, bpm))
		})
	}

	fn start_with(shared: Arc<Shared>, plan: impl FnMut(&Score, f64) -> Plan + Send + 'static) -> Planner {
		// nothing is planned yet, whatever an earlier planner did
		shared.done.store(0, Ordering::Release);
		let plans = Arc::new(ArrayQueue::new(1));
		let spent = Arc::new(ArrayQueue::new(SPENT_PLANS));
		let quit = Arc::new(AtomicBool::new(false));
		let worker = Worker { shared, plans: plans.clone(), spent: spent.clone(), quit: quit.clone() };
		let thread = Some(thread::spawn(move || worker.run(plan)));
		Planner { plans, spent, quit, thread }
	}
}
impl Drop for Planner {
	fn drop(&mut self) {
		// the DAW may unload the plugin next, so its thread has to be gone by then
		self.quit.store(true, Ordering::Relaxed);
		if let Some(thread) = self.thread.take() {
			thread.thread().unpark();
			let _ = thread.join();
		}
	}
}

// the thread's side
struct Worker {
	shared: Arc<Shared>,
	plans:  Arc<ArrayQueue<Box<Planned>>>,
	spent:  Arc<ArrayQueue<Box<Planned>>>,
	quit:   Arc<AtomicBool>,
}
impl Worker {
	fn run(&self, mut plan: impl FnMut(&Score, f64) -> Plan) {
		let mut last = None;
		while !self.quit.load(Ordering::Relaxed) {
			while self.spent.pop().is_some() {}
			let bpm = self.shared.bpm.load(Ordering::Relaxed);
			let key = plan_key(&self.shared.song.read().score, bpm);
			if last == Some(key) {
				thread::park_timeout(LOOK_EVERY);
				continue;
			}
			last = Some(self.plan_song(bpm, &mut plan));
		}
	}

	// plan the song as it is at this moment. returns its key
	fn plan_song(&self, bpm: f64, plan: &mut impl FnMut(&Score, f64) -> Plan) -> u64 {
		self.shared.planning.store(true, Ordering::Relaxed);
		// a copy, so the window can go on editing
		let score = self.shared.song.read().score.clone();
		let key = plan_key(&score, bpm);
		let planned = catch_unwind(AssertUnwindSafe(|| plan(&score, bpm)));
		self.shared.failed.store(planned.is_err(), Ordering::Relaxed);
		if let Ok(plan) = planned {
			*self.shared.shown.write() = Some(Arc::new(ShownPitch { pitch: plan.pitch(), bpm }));
			let notes = score.notes().iter().map(|n| MidiNote { start: n.start, end: n.end(), key: n.key }).collect();
			self.plans.force_push(Box::new(Planned { plan, bpm, notes }));
		}
		self.shared.done.store(key, Ordering::Release);
		self.shared.planning.store(false, Ordering::Relaxed);
		key
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::score::{PITCH_STEP, SongNote};
	use std::time::Instant;

	// (start, length, lyric) in beats
	fn score(notes: &[(f64, f64, &str)]) -> Score {
		let notes = notes.iter().map(|&(start, len, lyric)| SongNote::new(start, len, 60, lyric));
		let mut score = Score::default();
		score.replace(&[], notes.collect());
		score
	}

	fn lengths(score: &Score, bpm: f64) -> Vec<(&str, f32)> {
		engine_notes(score, bpm).iter().map(|n| (n.lyric, n.ms.round())).collect()
	}

	fn shared(score: Score) -> Arc<Shared> {
		let shared = Shared::new(Arc::default());
		shared.song.write().score = score;
		Arc::new(shared)
	}

	// the plan of the song as it is now
	fn next_plan(shared: &Shared, planner: &Planner) -> Box<Planned> {
		let key = plan_key(&shared.song.read().score, shared.bpm.load(Ordering::Relaxed));
		let start = Instant::now();
		while shared.done.load(Ordering::Acquire) != key {
			assert!(start.elapsed().as_secs() < 5, "not planned in 5 s");
			thread::sleep(Duration::from_millis(1));
		}
		planner.plans.pop().expect("no plan")
	}

	#[test]
	fn gaps_become_rests() {
		let score = score(&[(1.0, 1.0, "la"), (3.0, 1.0, "lo")]);
		assert_eq!(lengths(&score, 120.0), [("", 500.0), ("la", 500.0), ("", 500.0), ("lo", 500.0)]);
	}

	#[test]
	fn a_tiny_gap_is_closed() {
		// 20 ms at 120 BPM is 0.04 beats, 40 ms 0.08
		let close = score(&[(0.0, 1.0, "la"), (1.04, 1.0, "lo")]);
		assert_eq!(lengths(&close, 120.0), [("la", 520.0), ("lo", 500.0)]);
		let apart = score(&[(0.0, 1.0, "la"), (1.08, 1.0, "lo")]);
		assert_eq!(lengths(&apart, 120.0), [("la", 500.0), ("", 40.0), ("lo", 500.0)]);
	}

	// where the sound starts for good at or after from, in samples
	fn onset(plan: &Plan, from: usize) -> usize {
		let mut player = glottis::Player::new();
		player.seek(plan, from as i64);
		let x: Vec<f32> = (from..plan.len()).map(|_| player.next(plan)).collect();
		let loud = x.chunks(44).position(|c| c.iter().any(|s| s.abs() > 0.02));
		from + loud.expect("the plan is silent") * 44
	}

	#[test]
	fn odd_lyrics_do_not_stop_the_song() {
		let long = "a".repeat(500);
		let mut singer = Singer::new();
		let mut onset_after = |lyric: &str| {
			let score = score(&[(0.0, 1.0, lyric), (4.0, 1.0, "ma")]);
			onset(&singer.plan(&engine_notes(&score, 120.0), &[]), 44100 * 3 / 2)
		};
		let plain = onset_after("la");
		for lyric in ["42", "don't", "...", "\u{1f600}", "[[rate 2]]", "-", "[[", &long] {
			let at = onset_after(lyric);
			assert!(at.abs_diff(plain) <= 44, "{:?}: {} for {}", lyric, at, plain);
		}
	}

	#[test]
	fn drawn_lines_join_where_notes_touch() {
		let mut score = score(&[(0.0, 1.0, "la"), (1.0, 1.0, "lo"), (3.0, 1.0, "la")]);
		// at 120 BPM, a step on each side of the notes' meeting
		score.draw_pitch(&[(0.96875, 60.0), (1.0, 61.0), (1.03125, 62.0)]);
		score.draw_pitch(&[(3.5, 63.0)]);
		let lines = [vec![(484.375, 60.0), (500.0, 61.0), (515.625, 62.0)], vec![(1750.0, 63.0)]];
		assert_eq!(drawn_lines(&score, 120.0), lines);
	}

	#[test]
	fn a_drawn_pitch_is_planned_and_shown() {
		let shared = shared(score(&[(0.0, 1.0, "la")]));
		let planner = Planner::start(shared.clone());
		next_plan(&shared, &planner);
		let line: Vec<(f64, f32)> = (16..=48).map(|step| (step as f64 * PITCH_STEP, 64.0)).collect();
		shared.song.write().score.draw_pitch(&line);
		next_plan(&shared, &planner);
		let shown = shared.shown.read().clone().expect("nothing shown");
		assert_eq!(shown.pitch.key_at(250.0, 1.0), Some(64.0));
	}

	#[test]
	fn an_edit_is_planned() {
		let shared = shared(score(&[(0.0, 1.0, "la")]));
		let planner = Planner::start(shared.clone());
		next_plan(&shared, &planner);
		shared.song.write().score.set_lyric(0, "lo");
		next_plan(&shared, &planner);
	}

	#[test]
	fn a_song_is_planned_in_its_language() {
		let shared = shared(score(&[(0.0, 1.0, "jota")]));
		let planner = Planner::start(shared.clone());
		let sung = |planned: Box<Planned>| {
			let mut player = glottis::Player::new();
			(0..planned.plan.len()).map(|_| player.next(&planned.plan)).collect::<Vec<f32>>()
		};
		let english = sung(next_plan(&shared, &planner));
		shared.song.write().score.language = Language::Spanish;
		assert_ne!(sung(next_plan(&shared, &planner)), english);
		shared.song.write().score.language = Language::English;
		assert_eq!(sung(next_plan(&shared, &planner)), english);
	}

	#[test]
	fn a_replaced_song_is_planned() {
		let shared = shared(score(&[(0.0, 1.0, "la")]));
		let planner = Planner::start(shared.clone());
		next_plan(&shared, &planner);
		*shared.song.write() = SavedSong { score: score(&[(0.0, 2.0, "new")]), unread: None };
		next_plan(&shared, &planner);
	}

	#[test]
	fn a_new_tempo_is_planned() {
		let shared = shared(score(&[(0.0, 1.0, "la")]));
		let planner = Planner::start(shared.clone());
		next_plan(&shared, &planner);
		shared.bpm.store(90.0, Ordering::Relaxed);
		assert_eq!(next_plan(&shared, &planner).bpm, 90.0);
	}

	#[test]
	fn a_song_that_cannot_be_planned_is_reported() {
		let shared = shared(score(&[(0.0, 1.0, "la")]));
		let planner = Planner::start_with(shared.clone(), |score, bpm| {
			let notes = engine_notes(score, bpm);
			assert!(notes.len() > 1, "made to fail");
			Singer::new().plan(&notes, &[])
		});
		while shared.done.load(Ordering::Acquire) == 0 { thread::sleep(Duration::from_millis(1)); }
		assert!(shared.failed.load(Ordering::Relaxed) && planner.plans.is_empty());
		*shared.song.write() = SavedSong { score: score(&[(1.0, 1.0, "la")]), unread: None };
		next_plan(&shared, &planner);
		assert!(!shared.failed.load(Ordering::Relaxed));
	}

	#[test]
	fn a_new_planner_starts_over() {
		let shared = shared(score(&[(0.0, 1.0, "la")]));
		next_plan(&shared, &Planner::start(shared.clone()));
		// done must not speak for a plan the new one hasn't made
		next_plan(&shared, &Planner::start(shared.clone()));
	}

	#[test]
	fn dropping_the_planner_ends_its_thread() {
		let shared = shared(Score::default());
		let planner = Planner::start(shared.clone());
		assert_eq!(Arc::strong_count(&shared), 2);
		drop(planner);
		assert_eq!(Arc::strong_count(&shared), 1);
	}
}
