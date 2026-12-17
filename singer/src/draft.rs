/*

DRAFTS

a first set of notes for typed lyrics, all on one key: a note a syllable, a
longer one at the end of each phrase, and the next phrase on the next strong
beat. a phrase ends at a line's end or at a punctuation mark.

*/
use crate::score::{HOLD, LINE_END, SPACE, SongNote};

const SYLLABLE:   f64 = 0.5;		// beats
const PHRASE_END: f64 = 1.0;		// beats its last syllable gets
const PAUSES: [char; 7] = ['.', ',', ';', ':', '!', '?', '\u{2026}'];
const QUOTES: [char; 5] = ['"', '\u{201c}', '\u{201d}', '(', ')'];

// the notes for these lyrics from a beat on. a "-" after a word is one more note for it, as on the roll. syllables
// counts a word's
pub fn notes(text: &str, start: f64, bar: f64, key: u8, mut syllables: impl FnMut(&str) -> usize) -> Vec<SongNote> {
	let mut notes: Vec<SongNote> = Vec::new();
	let mut at = start;
	let mut words = text.split_whitespace().peekable();
	while let Some(word) = words.next() {
		let lyric = word.trim_matches(|c| PAUSES.contains(&c) || QUOTES.contains(&c)).replace(SPACE, " ");
		let mut holds = 0;
		while words.next_if(|&next| next == HOLD).is_some() { holds += 1; }
		// a dash or a smiley by itself isn't sung
		let count = if lyric.contains(char::is_alphanumeric) { syllables(&lyric) } else { 0 };
		if count > 0 {
			for i in 0..count.max(1 + holds) {
				let lyric = if i == 0 { &lyric } else { HOLD };
				notes.push(SongNote { start: at, len: SYLLABLE, key, lyric: lyric.to_string() });
				at += SYLLABLE;
			}
		}
		let is_phrase_end = word == LINE_END || word.trim_end_matches(QUOTES).ends_with(PAUSES) || words.peek().is_none();
		if let Some(last) = notes.last_mut().filter(|n| is_phrase_end && n.len < PHRASE_END) {
			last.len = PHRASE_END;
			at = next_strong_beat(last.end(), bar);
		}
	}
	notes
}

// the first one at or after a beat. a bar of four has one in its middle too
fn next_strong_beat(beat: f64, bar: f64) -> f64 {
	let every = if bar == 4.0 { 2.0 } else { bar };
	(beat / every).ceil() * every
}

#[cfg(test)]
mod tests {
	use super::*;

	// (start, length, lyric) of the notes, from beat 8 on
	fn draft(text: &str, bar: f64) -> Vec<(f64, f64, String)> {
		let mut singer = glottis::Singer::new();
		let notes = notes(text, 8.0, bar, 60, |word| singer.syllables(word));
		notes.into_iter().map(|n| (n.start, n.len, n.lyric)).collect()
	}

	fn lyrics(text: &str) -> Vec<String> { draft(text, 4.0).into_iter().map(|n| n.2).collect() }

	#[test]
	fn every_syllable_gets_a_note() {
		assert_eq!(lyrics("twinkle little star"), ["twinkle", "-", "little", "-", "star"]);
		// more notes than syllables when asked for
		assert_eq!(lyrics("morning - - star -"), ["morning", "-", "-", "star", "-"]);
	}

	#[test]
	fn a_phrase_ends_long_and_the_next_starts_on_a_strong_beat() {
		let note = |start: f64, len: f64, lyric: &str| (start, len, lyric.to_string());
		let wanted = [note(8.0, 0.5, "one"), note(8.5, 1.0, "two"), note(10.0, 1.0, "three")];
		assert_eq!(draft("one two, three", 4.0), wanted);
		assert_eq!(draft("\"one two.\" / three!", 4.0), wanted);
		assert_eq!(draft("one two / three", 3.0)[2], note(12.0, 1.0, "three"));
	}

	#[test]
	fn marks_alone_make_no_notes() {
		for text in ["", " / ", "- -", "... / ,", "\u{1f600} \u{2014}"] { assert_eq!(draft(text, 4.0), [], "{:?}", text); }
		assert_eq!(lyrics("/ - don't ... stop / /"), ["don't", "stop"]);
	}
}
