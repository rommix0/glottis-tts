/*

MIDI OUT

the roll's notes as MIDI, for other instruments to play along: each note on
at its start and off at its end, by the DAW's beats. a note already under way
when playing starts or jumps is started at once, as the voice sings it. a
stop, a jump or a change to the notes ends the one sounding, so none hangs.

*/

use crate::playback::Position;

const JUMP: f64 = 0.01;		// beats a block may start away from where the last one ended before it is a jump

// a note of the roll, in beats
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidiNote {
	pub start: f64,
	pub end:   f64,
	pub key:   u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Midi {
	On(u8),
	Off(u8),
}

#[derive(Default)]
pub struct MidiOut {
	sounding: Option<MidiNote>,
	next:     Option<f64>,		// the beat the last block ended on, while playing
}
impl MidiOut {
	// the events of a block of n samples at this rate, each with its sample in the block. notes are by start
	pub fn block(&mut self, pos: Position, n: usize, rate: f64, notes: &[MidiNote], send: &mut impl FnMut(u32, Midi)) {
		let Some((from, bpm)) = pos.place() else {
			self.end(0, send);
			self.next = None;
			return;
		};
		// some DAWs send blocks of no samples, which have no place for an event
		if n == 0 { return; }
		let per_sample = bpm / 60.0 / rate;
		let to = from + n as f64 * per_sample;
		let is_jump = self.next.is_some_and(|beat| (beat - from).abs() > JUMP);
		self.next = Some(to);
		let first = notes.partition_point(|note| note.end <= from);
		let under_way = notes.get(first).filter(|note| note.start <= from).copied();
		if is_jump || self.sounding != under_way {
			self.end(0, send);
			if let Some(note) = under_way { self.start(note, 0, send); }
		}
		let at = |beat: f64| (((beat - from) / per_sample) as u32).min(n as u32 - 1);
		for &note in notes[first..].iter().take_while(|note| note.start < to) {
			if note.start > from { self.start(note, at(note.start), send); }
			if note.end < to { self.end(at(note.end), send); }
		}
	}

	fn start(&mut self, note: MidiNote, timing: u32, send: &mut impl FnMut(u32, Midi)) {
		send(timing, Midi::On(note.key));
		self.sounding = Some(note);
	}

	fn end(&mut self, timing: u32, send: &mut impl FnMut(u32, Midi)) {
		if let Some(note) = self.sounding.take() { send(timing, Midi::Off(note.key)); }
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const RATE: f64 = 48000.0;
	// at 120 bpm a beat is 24000 samples
	const NOTES: [MidiNote; 2] = [
		MidiNote { start: 0.5, end: 1.0, key: 60 },
		MidiNote { start: 1.0, end: 2.0, key: 62 },
	];

	fn at(beats: f64) -> Position { Position { playing: true, beats: Some(beats), bpm: Some(120.0), offline: false } }

	// the events of blocks of 512 from a beat on, with their sample counted from there
	fn play(out: &mut MidiOut, from: f64, blocks: usize, notes: &[MidiNote]) -> Vec<(u32, Midi)> {
		let mut events = Vec::new();
		for i in 0..blocks {
			let beat = from + (i * 512) as f64 / 24000.0;
			out.block(at(beat), 512, RATE, notes, &mut |t, e| events.push((t + i as u32 * 512, e)));
		}
		events
	}

	#[test]
	fn notes_go_on_and_off_on_their_beats() {
		let events = play(&mut MidiOut::default(), 0.0, 120, &NOTES);
		let wanted = [(12000, Midi::On(60)), (24000, Midi::Off(60)), (24000, Midi::On(62)), (48000, Midi::Off(62))];
		assert_eq!(events, wanted);
	}

	#[test]
	fn a_stop_ends_the_note() {
		let mut out = MidiOut::default();
		play(&mut out, 0.0, 30, &NOTES);
		let mut events = Vec::new();
		let stopped = Position { playing: false, ..at(0.64) };
		out.block(stopped, 512, RATE, &NOTES, &mut |t, e| events.push((t, e)));
		assert_eq!(events, [(0, Midi::Off(60))]);
	}

	#[test]
	fn a_jump_ends_the_note_and_starts_the_one_there() {
		let mut out = MidiOut::default();
		play(&mut out, 0.0, 30, &NOTES);
		assert_eq!(play(&mut out, 1.5, 1, &NOTES), [(0, Midi::Off(60)), (0, Midi::On(62))]);
		// a loop back into the same note starts it again
		assert_eq!(play(&mut out, 1.2, 1, &NOTES), [(0, Midi::Off(62)), (0, Midi::On(62))]);
	}

	#[test]
	fn an_empty_block_sends_nothing() {
		let mut out = MidiOut::default();
		let mut events = Vec::new();
		out.block(at(0.7), 0, RATE, &NOTES, &mut |t, e| events.push((t, e)));
		assert!(events.is_empty());
		assert_eq!(play(&mut out, 0.7, 1, &NOTES), [(0, Midi::On(60))]);
	}

	#[test]
	fn a_changed_note_is_ended() {
		let mut out = MidiOut::default();
		play(&mut out, 0.0, 30, &NOTES);
		let moved = [MidiNote { key: 64, ..NOTES[0] }, NOTES[1]];
		assert_eq!(play(&mut out, 30.0 * 512.0 / 24000.0, 1, &moved), [(0, Midi::Off(60)), (0, Midi::On(64))]);
		assert_eq!(play(&mut out, 31.0 * 512.0 / 24000.0, 1, &[]), [(0, Midi::Off(64))]);
	}
}
