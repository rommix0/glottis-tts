/*

THE SCORE

the notes in the piano roll, in beats from the start of the DAW's song: one
line of them, by start, never overlapping. every edit goes through replace(),
which keeps it that way. the gaps are rests.

a note can carry a pitch line drawn by hand, kept from its start and key so
that it goes where the note goes.

the language the lyrics are sung in is the whole song's.

it is saved as JSON inside the plugin's state. text that can't be read is kept
and saved again, so opening a project can't destroy it.

*/

use glottis::Language;
use serde::{Deserialize, Serialize};

pub const MIN_LEN: f64 = 1.0 / 32.0;		// beats
pub const MIN_KEY: u8 = 36;			// C2
pub const MAX_KEY: u8 = 84;			// C6
pub const NEW_LYRIC: &str = "la";
pub const HOLD: &str = "-";			// the word's next syllable, or more of its vowel
pub const LINE_END: &str = "/";		// ends a line of typed lyrics. it takes no note
pub const SPACE: &str = "_";			// in typed lyrics, between two words for the same note
pub const PITCH_STEP: f64 = 1.0 / 64.0;	// beats between the points of a drawn pitch line
const MAX_BEND: f32 = 24.0;			// semitones a drawn line can go from its note
const MAX_LEN: f64 = 64.0;
const MAX_START: f64 = 10000.0;
const CLOSE_GAP_MS: f64 = 30.0;		// a shorter gap is an unsteady hand, not a rest
const VERSION: u32 = 1;
const SPANISH: &str = "es";		// as saved

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SongNote {
	pub start: f64,		// beats
	pub len:   f64,		// beats
	pub key:   u8,		// MIDI key
	pub lyric: String,
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub pitch: Vec<(f64, f32)>,	// drawn by hand: (beats from its start, semitones from its key), by beat
}
impl SongNote {
	pub fn new(start: f64, len: f64, key: u8, lyric: &str) -> SongNote {
		SongNote { start, len, key, lyric: lyric.to_string(), pitch: Vec::new() }
	}
	pub fn end(&self) -> f64 { self.start + self.len }
	fn in_range(self) -> SongNote {
		// max() first: it also turns a NaN into the lowest value
		let mut note = SongNote {
			start: self.start.max(0.0).min(MAX_START),
			len: self.len.max(MIN_LEN).min(MAX_LEN),
			key: self.key.clamp(MIN_KEY, MAX_KEY),
			lyric: tidy_lyric(&self.lyric).unwrap_or(NEW_LYRIC).to_string(),
			pitch: self.pitch,
		};
		for point in &mut note.pitch { point.1 = point.1.max(-MAX_BEND).min(MAX_BEND); }
		note.pitch.sort_by(|a, b| a.0.total_cmp(&b.0));
		note.trim_pitch(0.0);
		note
	}
	// make room for another note on top of this one. false if nothing is left
	fn give_way(&mut self, on_top: &SongNote) -> bool {
		if self.end() <= on_top.start || self.start >= on_top.end() { return true; }
		let end = if self.start < on_top.start { on_top.start } else { self.end() };
		let start = if self.start < on_top.start { self.start } else { on_top.end() };
		let moved = start - self.start;
		(self.start, self.len) = (start, end - start);
		self.trim_pitch(moved);
		self.len >= MIN_LEN
	}
	// keep the drawn line where it was when the start moves this far, and only the part over the note
	fn trim_pitch(&mut self, moved: f64) {
		for point in &mut self.pitch { point.0 -= moved; }
		let len = self.len;
		self.pitch.retain(|p| (0.0..=len).contains(&p.0));
	}
	// the drawn line as (beat, key) points
	pub fn drawn_pitch(&self) -> impl Iterator<Item = (f64, f32)> + '_ {
		self.pitch.iter().map(|&(beat, bend)| (self.start + beat, self.key as f32 + bend))
	}
}

fn tidy_lyric(text: &str) -> Option<&str> {
	let text = text.trim();
	if text.is_empty() { None } else { Some(text) }
}

// why a note is left silent
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
	NothingToHold,		// a hold with no word right before it
	InlineCommand,		// a [[command]], which speech understands and songs don't
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
	notes:        Vec<SongNote>,	// by start, never overlapping
	pub language: Language,
}
impl Score {
	pub fn notes(&self) -> &[SongNote] { &self.notes }

	// take the notes at old away and put new in. notes already there make room. returns where the new ones ended up
	pub fn replace(&mut self, old: &[usize], new: Vec<SongNote>) -> Vec<usize> {
		let mut kept: Vec<(SongNote, bool)> = Vec::new();		// with whether it is new
		for (i, note) in self.notes.drain(..).enumerate() {
			if !old.contains(&i) { kept.push((note, false)); }
		}
		let mut new: Vec<SongNote> = new.into_iter().map(SongNote::in_range).collect();
		new.sort_by(|a, b| a.start.total_cmp(&b.start));
		for note in new {
			kept.retain_mut(|(under, _)| under.give_way(&note));
			kept.push((note, true));
		}
		kept.sort_by(|a, b| a.0.start.total_cmp(&b.0.start));
		let mut at = Vec::new();
		for (i, (note, is_new)) in kept.into_iter().enumerate() {
			if is_new { at.push(i); }
			self.notes.push(note);
		}
		at
	}

	pub fn set_lyric(&mut self, i: usize, lyric: &str) {
		if let (Some(note), Some(lyric)) = (self.notes.get_mut(i), tidy_lyric(lyric)) { note.lyric = lyric.to_string(); }
	}

	// draw a pitch line over the notes it crosses: (beat, key) points by beat. it takes the place of what was drawn
	// there before
	pub fn draw_pitch(&mut self, line: &[(f64, f32)]) {
		let (Some(&(first, _)), Some(&(last, _))) = (line.first(), line.last()) else { return };
		for note in &mut self.notes {
			if note.end() < first || note.start > last { continue; }
			let start = note.start;
			note.pitch.retain(|p| !(first..=last).contains(&(start + p.0)));
			for &(beat, key) in line {
				if (note.start..=note.end()).contains(&beat) { note.pitch.push((beat - start, key - note.key as f32)); }
			}
			note.pitch.sort_by(|a, b| a.0.total_cmp(&b.0));
		}
	}

	// take away what is drawn between two beats, so the singer works the pitch out there again
	pub fn erase_pitch(&mut self, from: f64, to: f64) {
		for note in &mut self.notes {
			let start = note.start;
			note.pitch.retain(|p| !(from..=to).contains(&(start + p.0)));
		}
	}

	// one word of the text to each of these notes. returns the words left over, with the line ends among them
	pub fn apply_lyrics(&mut self, to: &[usize], text: &str) -> Vec<String> {
		let mut words = text.split_whitespace();
		for &i in to {
			let Some(word) = words.find(|&word| word != LINE_END) else { break };
			self.set_lyric(i, &word.replace(SPACE, " "));
		}
		words.map(str::to_string).collect()
	}

	// the rest before this note, in ms: 0 if it is too short to be meant
	pub fn rest_before(&self, i: usize, bpm: f64) -> f64 {
		let from = if i == 0 { 0.0 } else { self.notes[i - 1].end() };
		let ms = (self.notes[i].start - from) * 60000.0 / bpm;
		if ms < CLOSE_GAP_MS { 0.0 } else { ms }
	}

	pub fn problem(&self, i: usize, bpm: f64) -> Option<Problem> {
		// back to the word this note holds
		let mut word = i;
		while self.notes[word].lyric == HOLD {
			if word == 0 || self.rest_before(word, bpm) > 0.0 { return Some(Problem::NothingToHold); }
			word -= 1;
		}
		if !self.notes[word].lyric.contains("[[") { return None; }
		Some(if word == i { Problem::InlineCommand } else { Problem::NothingToHold })
	}
}

// what is saved with the DAW's project
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct SavedSong {
	pub score:  Score,
	pub unread: Option<String>,		// a saved song that couldn't be read
}

// its JSON
#[derive(Serialize, Deserialize)]
struct SongFile {
	version:  u32,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	language: Option<String>,		// none for English
	notes:    Vec<SongNote>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	unread:   Option<String>,
}

impl From<String> for SavedSong {
	fn from(text: String) -> SavedSong {
		match serde_json::from_str::<SongFile>(&text) {
			Ok(file) if file.version == VERSION => {
				let mut score = Score::default();
				score.replace(&[], file.notes);
				if file.language.as_deref() == Some(SPANISH) { score.language = Language::Spanish; }
				SavedSong { score, unread: file.unread }
			}
			_ => SavedSong { score: Score::default(), unread: Some(text) },
		}
	}
}

impl From<SavedSong> for String {
	fn from(song: SavedSong) -> String {
		let language = (song.score.language == Language::Spanish).then(|| SPANISH.to_string());
		let file = SongFile { version: VERSION, language, notes: song.score.notes, unread: song.unread };
		// every number in a score is finite and every key a string, so this can't fail
		serde_json::to_string(&file).unwrap_or_default()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn note(start: f64, len: f64, lyric: &str) -> SongNote { SongNote::new(start, len, 60, lyric) }

	fn score(notes: &[SongNote]) -> Score {
		let mut s = Score::default();
		s.replace(&[], notes.to_vec());
		s
	}

	fn spans(s: &Score) -> Vec<(f64, f64)> { s.notes().iter().map(|n| (n.start, n.start + n.len)).collect() }

	fn lyrics(s: &Score) -> Vec<&str> { s.notes().iter().map(|n| n.lyric.as_str()).collect() }

	#[test]
	fn a_note_dropped_on_another_shortens_it() {
		let mut s = score(&[note(0.0, 2.0, "a")]);
		assert_eq!(s.replace(&[], vec![note(1.0, 2.0, "b")]), [1]);
		assert_eq!(spans(&s), [(0.0, 1.0), (1.0, 3.0)]);
	}

	#[test]
	fn a_note_dropped_over_the_start_of_another_moves_that_start() {
		let mut s = score(&[note(1.0, 2.0, "a")]);
		assert_eq!(s.replace(&[], vec![note(0.0, 2.0, "b")]), [0]);
		assert_eq!(spans(&s), [(0.0, 2.0), (2.0, 3.0)]);
	}

	#[test]
	fn a_note_dropped_over_a_whole_note_removes_it() {
		let mut s = score(&[note(1.0, 1.0, "a")]);
		s.replace(&[], vec![note(0.0, 3.0, "b")]);
		assert_eq!(lyrics(&s), ["b"]);
	}

	#[test]
	fn a_note_dropped_inside_a_longer_one_cuts_its_end() {
		let mut s = score(&[note(0.0, 4.0, "a")]);
		s.replace(&[], vec![note(1.0, 1.0, "b")]);
		assert_eq!(spans(&s), [(0.0, 1.0), (1.0, 2.0)]);
	}

	#[test]
	fn a_moved_note_leaves_its_old_place() {
		let mut s = score(&[note(0.0, 1.0, "a"), note(1.0, 1.0, "b")]);
		let moved = note(5.0, 1.0, "a");
		assert_eq!(s.replace(&[0], vec![moved]), [1]);
		assert_eq!(lyrics(&s), ["b", "a"]);
	}

	#[test]
	fn a_note_stays_in_range() {
		let wild = [(-1.0, 0.0, 10), (1e300, 1e300, 120), (f64::NAN, f64::INFINITY, 60)];
		for (start, len, key) in wild {
			let mut s = Score::default();
			s.replace(&[], vec![SongNote::new(start, len, key, " ")]);
			let n = &s.notes()[0];
			assert!((0.0..MAX_START + 1.0).contains(&n.start) && (MIN_LEN..=MAX_LEN).contains(&n.len), "{:?}", n);
			assert!((MIN_KEY..=MAX_KEY).contains(&n.key) && n.lyric == NEW_LYRIC, "{:?}", n);
		}
	}

	#[test]
	fn lyrics_go_on_in_order() {
		let four: Vec<SongNote> = (0..4).map(|i| note(i as f64, 1.0, "la")).collect();
		let mut s = score(&four);
		assert_eq!(s.apply_lyrics(&[0, 1], "morning - light"), ["light"]);
		assert_eq!(lyrics(&s), ["morning", "-", "la", "la"]);
		assert!(s.apply_lyrics(&[0, 1, 2, 3], "morning - light").is_empty());
		assert_eq!(lyrics(&s), ["morning", "-", "light", "la"]);
		assert_eq!(s.apply_lyrics(&[0, 1], "one / two / three"), ["/", "three"]);
		assert_eq!(lyrics(&s)[..2], ["one", "two"]);
	}

	#[test]
	fn a_note_can_take_several_words() {
		let mut s = score(&[note(0.0, 1.0, "la"), note(1.0, 1.0, "la")]);
		s.apply_lyrics(&[0, 1], "good_morning light");
		assert_eq!(lyrics(&s), ["good morning", "light"]);
	}

	#[test]
	fn a_blank_lyric_changes_nothing() {
		let mut s = score(&[note(0.0, 1.0, "sing")]);
		s.set_lyric(0, "  ");
		assert_eq!(lyrics(&s), ["sing"]);
		s.set_lyric(0, " ring ");
		assert_eq!(lyrics(&s), ["ring"]);
	}

	#[test]
	fn a_hold_after_a_gap_is_a_problem() {
		// at 120 BPM: a gap of 100 ms is 0.2 beats, of 20 ms 0.04
		let s = score(&[note(0.0, 1.0, "-"), note(1.0, 1.0, "go"), note(2.2, 1.0, "-"), note(3.2, 1.0, "-"),
			note(4.2, 1.0, "go"), note(5.24, 1.0, "-")]);
		let problems: Vec<bool> = (0..6).map(|i| s.problem(i, 120.0) == Some(Problem::NothingToHold)).collect();
		assert_eq!(problems, [true, false, true, true, false, false]);
	}

	#[test]
	fn an_inline_command_is_a_problem() {
		let s = score(&[note(0.0, 1.0, "[[rate 2]]"), note(1.0, 1.0, "-")]);
		assert_eq!(s.problem(0, 120.0), Some(Problem::InlineCommand));
		// it is left silent, so there is nothing to hold after it
		assert_eq!(s.problem(1, 120.0), Some(Problem::NothingToHold));
	}

	fn pitch(s: &Score, i: usize) -> Vec<(f64, f32)> { s.notes()[i].pitch.clone() }

	#[test]
	fn a_drawn_line_goes_onto_the_notes_it_crosses() {
		let mut s = score(&[note(0.0, 1.0, "a"), note(1.0, 1.0, "b"), note(3.0, 1.0, "c")]);
		s.draw_pitch(&[(0.5, 61.0), (1.5, 59.0), (2.5, 62.0)]);
		assert_eq!((pitch(&s, 0), pitch(&s, 1), pitch(&s, 2)), (vec![(0.5, 1.0)], vec![(0.5, -1.0)], vec![]));
		// drawn again over it, in place of what was there
		s.draw_pitch(&[(1.25, 60.0), (1.75, 60.0)]);
		assert_eq!(pitch(&s, 1), [(0.25, 0.0), (0.75, 0.0)]);
	}

	#[test]
	fn a_drawn_line_goes_with_its_note() {
		let mut s = score(&[note(0.0, 2.0, "a")]);
		s.draw_pitch(&[(0.5, 61.0), (1.5, 62.0)]);
		let mut moved = s.notes()[0].clone();
		(moved.start, moved.key) = (4.0, 65);
		s.replace(&[0], vec![moved]);
		assert_eq!(s.notes()[0].drawn_pitch().collect::<Vec<_>>(), [(4.5, 66.0), (5.5, 67.0)]);
	}

	#[test]
	fn a_cut_note_keeps_its_line_in_place() {
		let mut s = score(&[note(0.0, 2.0, "a")]);
		s.draw_pitch(&[(0.5, 61.0), (1.5, 62.0)]);
		// its start goes under a new note, and its line stays where it was over the song
		s.replace(&[], vec![note(0.0, 1.0, "b")]);
		assert_eq!(s.notes()[1].drawn_pitch().collect::<Vec<_>>(), [(1.5, 62.0)]);
		s.erase_pitch(1.0, 2.0);
		assert!(pitch(&s, 1).is_empty());
	}

	fn reload(song: &SavedSong) -> SavedSong { serde_json::from_str(&serde_json::to_string(song).unwrap()).unwrap() }

	#[test]
	fn a_saved_song_reads_back_the_same() {
		let mut song = SavedSong { score: score(&[note(0.5, 1.25, "morning"), note(1.75, 1.0, "-")]), unread: None };
		song.score.draw_pitch(&[(1.0, 60.5), (1.5, 61.0)]);
		assert_eq!(reload(&song), song);
	}

	#[test]
	fn the_language_is_saved_with_the_song() {
		let mut song = SavedSong { score: score(&[note(0.0, 1.0, "mañana")]), unread: None };
		// an English song is saved as it was before there were languages
		assert!(!String::from(song.clone()).contains("language"));
		song.score.language = Language::Spanish;
		assert_eq!(reload(&song), song);
	}

	#[test]
	fn a_song_without_a_language_is_english() {
		let song: SavedSong = r#"{"version":1,"notes":[]}"#.to_string().into();
		assert_eq!((song.score.language, song.unread), (Language::English, None));
	}

	#[test]
	fn unreadable_data_is_kept() {
		for text in ["{nope", r#"{"version":9,"notes":[]}"#, r#"{"version":1}"#] {
			let mut song: SavedSong = text.to_string().into();
			assert!(song.score.notes().is_empty());
			assert_eq!(song.unread.as_deref(), Some(text));
			song.score.replace(&[], vec![note(0.0, 1.0, "la")]);
			let again = reload(&reload(&song));
			assert_eq!(again, song);
		}
	}
}
