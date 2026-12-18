/*

THE PIANO ROLL

draws the notes and edits them. a drag only shows where the notes would go;
the song changes once, when the button is let go, so each is one undo step and
one new plan. the right button takes away the notes it is dragged over, also as
one step. undo keeps whole scores: they are small.

the pitch tool shows the pitch the singer will sing as a line over the notes.
the left button draws over it, the right one rubs out what was drawn.

the roll remembers the song as it last saw it. when another one turns up, a
project was loaded, and the selection and the undo steps go.

*/
use std::ops::RangeInclusive;
use egui::{
	Align2, CursorIcon, Event, EventFilter, Frame, Id, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect,
	Response, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use super::{theme, widgets};
use crate::planner::ShownPitch;
use crate::score::{HOLD, MAX_KEY, MIN_KEY, MIN_LEN, NEW_LYRIC, PITCH_STEP, Problem, SavedSong, Score, SongNote};

const ROW:         f32 = 24.0;		// points a semitone
const BEAT_WIDTH:  f32 = 84.0;		// points a beat, before any zooming
const BEAT_WIDTHS: (f32, f32) = (16.0, 600.0);
const KEYS_WIDTH:  f32 = 36.0;
const RULER:       f32 = 18.0;
const EDGE:        f32 = 7.0;		// points from a note's end where a drag changes its length
const LINE:        f32 = 40.0;		// points a step of the wheel scrolls
const ZOOM_STEP:   f32 = 1.15;
const ZOOM_DRAG:   f32 = 20.0;		// points of dragging with the middle button for a step
const ZOOM_CLICK:  f32 = 3.0;		// steps a click of a zoom button takes
const FIRST_KEY:   u8 = 72;			// the top row when the window opens
const NEW_KEY:     u8 = 60;			// for the first notes made from lyrics
const UNDO_STEPS:  usize = 100;
const FREE_STEP:   f64 = 0.25;		// beats a click draws with snap off
const FIELD:       f32 = 90.0;		// the least room to type a lyric in
const LINE_STEP:   f32 = 2.0;		// points between the looks at the pitch, along its line

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
	Select,
	Draw,
	Pitch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Snap {
	Off,
	Quarter,
	Eighth,
	EighthTriplet,
	Sixteenth,
	SixteenthTriplet,
	ThirtySecond,
}
impl Snap {
	const ALL: [Snap; 7] = [
		Snap::Off, Snap::Quarter, Snap::Eighth, Snap::EighthTriplet, Snap::Sixteenth, Snap::SixteenthTriplet,
		Snap::ThirtySecond,
	];

	fn name(self) -> &'static str {
		match self {
			Snap::Off => "Off",
			Snap::Quarter => "1/4",
			Snap::Eighth => "1/8",
			Snap::EighthTriplet => "1/8 triplet",
			Snap::Sixteenth => "1/16",
			Snap::SixteenthTriplet => "1/16 triplet",
			Snap::ThirtySecond => "1/32",
		}
	}

	// steps in a beat, None when off
	fn per_beat(self) -> Option<f64> {
		match self {
			Snap::Off => None,
			Snap::Quarter => Some(1.0),
			Snap::Eighth => Some(2.0),
			Snap::EighthTriplet => Some(3.0),
			Snap::Sixteenth => Some(4.0),
			Snap::SixteenthTriplet => Some(6.0),
			Snap::ThirtySecond => Some(8.0),
		}
	}

	// the nearest step
	pub fn round(self, beat: f64) -> f64 { self.per_beat().map_or(beat, |n| (beat * n).round() / n) }

	// how long a step is, in beats
	fn step(self) -> f64 { self.per_beat().map_or(FREE_STEP, |n| 1.0 / n) }

	// the step this is in
	fn floor(self, beat: f64) -> f64 { self.per_beat().map_or(beat, |n| (beat * n).floor() / n) }

	// how far to move something by, so that it lands on a step. less than half a step is no move
	fn shift(self, from: f64, by: f64) -> f64 {
		match self.per_beat() {
			Some(n) if by.abs() < 0.5 / n => 0.0,
			_ => self.round(from + by) - from,
		}
	}
}

// what a drag does
#[derive(Clone, Copy, PartialEq)]
enum Action {
	Draw,
	Move(usize),	// with the note held
	Resize(usize),
	Frame,			// choose the notes in a box
}

#[derive(Clone, Copy)]
struct Drag {
	action: Action,
	from:   (f64, f64),		// beat and key, as places in the roll rather than on the screen
	to:     (f64, f64),
}

// a drag of the pitch tool
enum PitchDrag {
	Draw { line: Vec<(i64, f32)>, last: (f64, f32) },	// (step, key) every PITCH_STEP; (beat, key)
	RubOut { from: f64, to: f64 },						// beats
}
impl PitchDrag {
	// the pointer is at this beat and key now
	fn reach(&mut self, beat: f64, key: f32) {
		match self {
			PitchDrag::Draw { line, last } => {
				draw_between(line, *last, (beat, key));
				*last = (beat, key);
			}
			PitchDrag::RubOut { from, to } => (*from, *to) = (from.min(beat), to.max(beat)),
		}
	}
}

// the pitch the singer will sing, to show it: the last plan's, with this much expression
#[derive(Clone, Copy)]
pub struct Sung<'a> {
	pub pitch:      &'a ShownPitch,
	pub expression: f32,
}

// copied notes, as text on the clipboard
#[derive(Serialize, Deserialize)]
struct Copied { glottis_notes: Vec<SongNote> }

// a lyric being typed on its note
struct Typing {
	note:   usize,
	text:   String,
	is_new: bool,		// the field isn't on the screen yet
}

// what the DAW says about time
#[derive(Clone, Copy)]
pub struct HostTime {
	pub playhead: Option<f64>,	// beats
	pub bpm:      f64,
	pub bar:      f64,			// beats in a bar
}

pub struct Roll {
	tool:          Tool,
	snap:          Snap,
	pub selected:  Vec<usize>,
	pub seen:      Score,			// the song as of the last frame
	pub edits:     usize,			// made here so far, undone ones too
	left:          f64,				// the beat at the left edge
	top:           f32,				// points scrolled down from the highest key
	beat_width:    f32,
	beats_in_view: f64,
	height:        f32,				// of the rows in view, in points
	drag:          Option<Drag>,
	erased:        Option<Vec<usize>>,	// the notes to take away when the right button is let go
	pitch_drag:    Option<PitchDrag>,
	undo:          Vec<Score>,
	redo:          Vec<Score>,
	typing:        Option<Typing>,
	is_press_spent: bool,			// the button is still down from ending the typing
	playhead:      Option<f64>,		// as of the last frame
}

impl Default for Roll {
	fn default() -> Roll {
		Roll {
			tool: Tool::Draw,
			snap: Snap::Eighth,
			selected: Vec::new(),
			seen: Score::default(),
			edits: 0,
			left: 0.0,
			top: (MAX_KEY - FIRST_KEY) as f32 * ROW,
			beat_width: BEAT_WIDTH,
			beats_in_view: 0.0,
			height: 0.0,
			drag: None,
			erased: None,
			pitch_drag: None,
			undo: Vec::new(),
			redo: Vec::new(),
			typing: None,
			is_press_spent: false,
			playhead: None,
		}
	}
}

impl Roll {
	// what has the keyboard while the roll's own keys work
	pub fn id() -> Id { Id::new("piano roll") }

	// look at the song, before anything is drawn from it
	pub fn refresh(&mut self, song: &RwLock<SavedSong>) {
		let song = song.read();
		if song.score == self.seen { return; }
		self.seen = song.score.clone();
		self.selected.clear();
		self.let_go();
		self.undo.clear();
		self.redo.clear();
	}

	pub fn ui(&mut self, ui: &mut Ui, rect: Rect, song: &RwLock<SavedSong>, time: HostTime, sung: Option<Sung>) {
		let below = rect.with_min_y(rect.top() + widgets::CONTROL_HEIGHT + 8.0);
		let grid = Rect::from_min_max(below.min + vec2(KEYS_WIDTH, RULER), below.max);
		self.draw_tools(ui, rect.with_max_y(rect.top() + widgets::CONTROL_HEIGHT), grid);
		let r = ui.interact(grid, Roll::id(), Sense::click_and_drag());
		self.scroll(ui, &r);
		self.follow(time);
		self.point(ui, &r, song);
		if ui.memory(|m| m.has_focus(Roll::id())) {
			self.keys(ui, song, time);
			// or the arrows and tab would move on to a button, for the next space to press
			let own = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
			ui.memory_mut(|m| m.set_focus_lock_filter(Roll::id(), own));
		}
		self.draw_grid(ui, grid, time.bar);
		self.draw_ruler(ui, grid, time.bar);
		self.draw_keys(ui, below.with_min_y(grid.top()).with_max_x(grid.left()));
		self.draw_notes(ui, grid, time.bpm);
		if self.tool == Tool::Pitch { self.draw_pitch(ui, grid, sung); }
		self.type_lyric(ui, grid, song);
		self.explain(&r, time.bpm);
		if let Some(beat) = time.playhead { self.draw_playhead(ui, grid, beat); }
	}

	// EDITS

	// change the song in one undo step. change says which notes to select
	pub fn edit(&mut self, song: &RwLock<SavedSong>, change: impl FnOnce(&mut Score) -> Vec<usize>) {
		let mut now = self.seen.clone();
		self.selected = change(&mut now);
		self.let_go();
		if now == self.seen { return; }
		song.write().score = now.clone();
		self.edits += 1;
		self.undo.push(std::mem::replace(&mut self.seen, now));
		if self.undo.len() > UNDO_STEPS { self.undo.remove(0); }
		self.redo.clear();
	}

	// where notes can be added without touching the others: from the playhead on or after the last note, whichever is
	// later. and the key to put them on
	pub fn free_place(&self, bar: f64) -> (f64, u8) {
		let playhead = self.snap.round(self.playhead.unwrap_or(0.0).max(0.0));
		let Some(last) = self.seen.notes().last() else { return (playhead, NEW_KEY) };
		(playhead.max((last.end() / bar).ceil() * bar), last.key)
	}

	// put new notes in, selected and in view
	pub fn add(&mut self, song: &RwLock<SavedSong>, notes: Vec<SongNote>) {
		self.edit(song, |score| score.replace(&[], notes));
		if let Some(&first) = self.selected.first() { self.reveal(first); }
	}

	fn step_back(&mut self, song: &RwLock<SavedSong>) {
		let Some(score) = self.undo.pop() else { return };
		let was = self.show(song, score);
		self.redo.push(was);
	}

	fn step_forward(&mut self, song: &RwLock<SavedSong>) {
		let Some(score) = self.redo.pop() else { return };
		let was = self.show(song, score);
		self.undo.push(was);
	}

	// put another score in the song's place. returns the one that was there
	fn show(&mut self, song: &RwLock<SavedSong>, score: Score) -> Score {
		song.write().score = score.clone();
		self.edits += 1;
		self.selected.clear();
		self.let_go();
		std::mem::replace(&mut self.seen, score)
	}

	// drop what points at notes by their place in the score, before that changes
	fn let_go(&mut self) {
		self.drag = None;
		self.erased = None;
		self.pitch_drag = None;
		self.typing = None;
	}

	fn selected_notes(&self) -> Vec<SongNote> { self.selected.iter().map(|&i| self.seen.notes()[i].clone()).collect() }

	// PLACES

	fn x(&self, grid: Rect, beat: f64) -> f32 { grid.left() + (beat - self.left) as f32 * self.beat_width }

	// the top of a key's row. it takes a place between keys too
	fn y(&self, grid: Rect, key: f64) -> f32 { grid.top() - self.top + (MAX_KEY as f64 - key) as f32 * ROW }

	// the beat and the pitch at a point: a key is in the middle of its row
	fn pitch_place(&self, grid: Rect, at: Pos2) -> (f64, f32) {
		let (beat, key) = self.place(grid, at);
		(beat, (key - 0.5).clamp(MIN_KEY as f64, MAX_KEY as f64) as f32)
	}

	fn pitch_y(&self, grid: Rect, key: f32) -> f32 { self.y(grid, key as f64 - 0.5) }

	// the beat and key at a point
	fn place(&self, grid: Rect, at: Pos2) -> (f64, f64) {
		let beat = self.left + ((at.x - grid.left()) / self.beat_width) as f64;
		let rows = (at.y - grid.top() + self.top) / ROW;
		(beat.max(0.0), MAX_KEY as f64 + 1.0 - rows as f64)
	}

	fn note_rect(&self, grid: Rect, note: &SongNote) -> Rect {
		let top = self.y(grid, note.key as f64) + 2.0;
		let right = self.x(grid, note.end()) - 2.0;
		Rect::from_min_max(pos2(self.x(grid, note.start), top), pos2(right, top + ROW - 4.0))
	}

	// the note at a point
	fn note_at(&self, grid: Rect, at: Pos2) -> Option<usize> {
		let (beat, key) = self.place(grid, at);
		self.seen.notes().iter().position(|n| n.key == key.floor() as u8 && (n.start..n.end()).contains(&beat))
	}

	// THE MOUSE

	fn point(&mut self, ui: &Ui, r: &Response, song: &RwLock<SavedSong>) {
		if self.is_ending_the_typing(ui, r, song) { return; }
		if self.tool == Tool::Pitch { return self.point_pitch(ui, r, song); }
		if self.is_erasing(ui, r, song) { return; }
		// letting go of any button ends it
		if r.drag_stopped() && !r.drag_stopped_by(PointerButton::Primary) { self.drag = None; }
		if r.dragged_by(PointerButton::Middle) { return ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal); }
		let grid = r.rect;
		let is_starting = r.drag_started_by(PointerButton::Primary);
		let (adds, origin) = ui.input(|i| (i.modifiers.shift || i.modifiers.ctrl, i.pointer.press_origin()));
		if let Some(at) = r.hover_pos() { self.set_cursor(ui, grid, at); }
		if r.clicked() || is_starting { r.request_focus(); }
		if let Some(at) = origin.filter(|_| is_starting) { self.start_drag(grid, at, adds); }
		if let (Some(drag), Some(at)) = (self.drag, r.interact_pointer_pos()) {
			self.drag = Some(Drag { to: self.place(grid, at), ..drag });
		}
		if r.drag_stopped_by(PointerButton::Primary) && let Some(drag) = self.drag.take() { self.finish(song, drag, adds); }
		let Some(at) = r.interact_pointer_pos().filter(|_| r.clicked()) else { return };
		self.click(grid, at, adds, song);
		if r.double_clicked() && let Some(i) = self.note_at(grid, at) { self.start_typing(i); }
	}

	// the pitch tool: the left button draws a line, the right one rubs out what is drawn. the song changes when it
	// is let go
	fn point_pitch(&mut self, ui: &Ui, r: &Response, song: &RwLock<SavedSong>) {
		let (draws, rubs_out, is_down, at) = ui.input(|i| {
			let p = &i.pointer;
			let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
			let is_down = p.button_down(left) || p.button_down(right);
			(p.button_pressed(left), p.button_pressed(right), is_down, p.latest_pos())
		});
		if r.hovered() { ui.ctx().set_cursor_icon(CursorIcon::Crosshair); }
		if let Some(at) = at.filter(|_| (draws || rubs_out) && r.hovered() && self.pitch_drag.is_none()) {
			r.request_focus();
			let (beat, key) = self.pitch_place(r.rect, at);
			self.pitch_drag = Some(if draws {
				PitchDrag::Draw { line: Vec::new(), last: (beat, key) }
			} else {
				PitchDrag::RubOut { from: beat, to: beat }
			});
		}
		let Some(mut drag) = self.pitch_drag.take() else { return };
		if let Some(at) = at {
			let (beat, key) = self.pitch_place(r.rect, at);
			drag.reach(beat, key);
		}
		if is_down {
			self.pitch_drag = Some(drag);
			return;
		}
		let selected = self.selected.clone();
		self.edit(song, |score| {
			match drag {
				PitchDrag::Draw { line, .. } => score.draw_pitch(&in_beats(&line)),
				// a click rubs out the points beside it
				PitchDrag::RubOut { from, to } => score.erase_pitch(from - PITCH_STEP, to + PITCH_STEP),
			}
			selected
		});
	}

	// a press beside the lyric being typed keeps the lyric, and does nothing else until it is let go
	fn is_ending_the_typing(&mut self, ui: &Ui, r: &Response, song: &RwLock<SavedSong>) -> bool {
		let is_pressed = r.is_pointer_button_down_on() || r.clicked() || r.drag_started();
		if is_pressed && let Some(typing) = self.typing.take() {
			self.keep_lyric(song, &typing);
			r.request_focus();
			self.is_press_spent = true;
		}
		let is_spent = self.is_press_spent;
		self.is_press_spent &= ui.input(|i| i.pointer.any_down());
		is_spent
	}

	// the right button hides the notes it passes over, and takes them away when it is let go
	fn is_erasing(&mut self, ui: &Ui, r: &Response, song: &RwLock<SavedSong>) -> bool {
		const STEP: f32 = 3.0;		// points between looks for a note, along a fast move
		let (is_pressed, is_down, at, moved) = ui.input(|i| {
			let p = &i.pointer;
			(p.button_pressed(PointerButton::Secondary), p.button_down(PointerButton::Secondary), p.latest_pos(), p.delta())
		});
		if is_pressed && r.hovered() && self.drag.is_none() {
			self.erased = Some(Vec::new());
			r.request_focus();
		}
		let Some(mut erased) = self.erased.take() else { return false };
		if let Some(at) = at {
			let from = if is_pressed { at } else { at - moved };
			let steps = (from.distance(at) / STEP).ceil().max(1.0);
			for k in 0..=steps as i32 {
				let place = from + (at - from) * (k as f32 / steps);
				let note = self.note_at(r.rect, place).filter(|i| r.rect.contains(place) && !erased.contains(i));
				erased.extend(note);
			}
		}
		if is_down {
			self.erased = Some(erased);
		} else if !erased.is_empty() {
			self.edit(song, |score| score.replace(&erased, Vec::new()));
		}
		true
	}

	fn action_at(&self, grid: Rect, at: Pos2) -> Action {
		match self.note_at(grid, at) {
			Some(i) => {
				let note = self.note_rect(grid, &self.seen.notes()[i]);
				let is_at_end = note.right() - at.x < EDGE.min(note.width() / 3.0);
				if is_at_end { Action::Resize(i) } else { Action::Move(i) }
			}
			None if self.tool == Tool::Draw => Action::Draw,
			None => Action::Frame,
		}
	}

	fn set_cursor(&self, ui: &Ui, grid: Rect, at: Pos2) {
		ui.ctx().set_cursor_icon(match self.drag.map_or_else(|| self.action_at(grid, at), |d| d.action) {
			Action::Draw => CursorIcon::Crosshair,
			Action::Move(_) => CursorIcon::Grab,
			Action::Resize(_) => CursorIcon::ResizeHorizontal,
			Action::Frame => CursorIcon::Default,
		});
	}

	fn start_drag(&mut self, grid: Rect, at: Pos2, adds: bool) {
		let action = self.action_at(grid, at);
		match action {
			Action::Move(i) | Action::Resize(i) if !self.selected.contains(&i) => {
				if !adds { self.selected.clear(); }
				self.selected.push(i);
			}
			Action::Draw => self.selected.clear(),
			_ => (),
		}
		let from = self.place(grid, at);
		self.drag = Some(Drag { action, from, to: from });
	}

	fn finish(&mut self, song: &RwLock<SavedSong>, drag: Drag, adds: bool) {
		if drag.action == Action::Frame {
			let mut inside = self.framed(&drag);
			if adds { inside.extend(&self.selected); }
			inside.sort();
			inside.dedup();
			self.selected = inside;
			return;
		}
		let old = if drag.action == Action::Draw { Vec::new() } else { self.selected.clone() };
		let new = self.dragged(&drag);
		self.edit(song, |score| score.replace(&old, new));
	}

	// a click without a drag
	fn click(&mut self, grid: Rect, at: Pos2, adds: bool, song: &RwLock<SavedSong>) {
		match self.note_at(grid, at) {
			Some(i) if adds && self.selected.contains(&i) => self.selected.retain(|&k| k != i),
			Some(i) => {
				if !adds { self.selected.clear(); }
				self.selected.push(i);
				self.selected.sort();
			}
			None if self.tool == Tool::Draw => {
				let here = self.place(grid, at);
				let new = self.drawn(here, here);
				self.edit(song, |score| score.replace(&[], vec![new]));
			}
			None => self.selected.clear(),
		}
	}

	// LYRICS

	fn start_typing(&mut self, i: usize) {
		let text = self.seen.notes()[i].lyric.clone();
		self.selected = vec![i];
		self.reveal(i);
		self.typing = Some(Typing { note: i, text, is_new: true });
	}

	// the field over the note whose lyric is being typed. enter and a click elsewhere, in the DAW too, keep the
	// lyric, escape drops it, tab keeps it and goes on to the next note
	fn type_lyric(&mut self, ui: &mut Ui, grid: Rect, song: &RwLock<SavedSong>) {
		let colors = theme::colors(ui);
		let Some(mut typing) = self.typing.take() else { return };
		let note = self.note_rect(grid, &self.seen.notes()[typing.note]);
		let place = note.with_max_x(note.right().max(note.left() + FIELD));
		ui.painter().with_clip_rect(grid).rect(
			place, 4.0, colors.control, Stroke::new(1.0, colors.accent), StrokeKind::Inside
		);
		// before the field can take it for text
		let (goes_on, is_dropped, is_left) = ui.input_mut(|i| {
			let is_left = i.events.contains(&Event::WindowFocused(false));
			(i.consume_key(Modifiers::NONE, Key::Tab), i.key_pressed(Key::Escape), is_left)
		});
		let mut inside = ui.new_child(UiBuilder::new().max_rect(place.shrink2(vec2(6.0, 1.0))));
		inside.set_clip_rect(place.intersect(grid));
		let id = Roll::id().with("lyric");
		if ui.memory(|m| m.has_focus(id)) { widgets::join_pasted_lines(ui, " "); }
		let field = TextEdit::singleline(&mut typing.text)
			.id(id)
			.font(theme::plain(12.0))
			.frame(Frame::NONE)
			.desired_width(f32::INFINITY)
			.cursor_at_end(true)
			.event_filter(EventFilter { tab: true, horizontal_arrows: true, ..Default::default() });
		let r = inside.add(field);
		if typing.is_new {
			r.request_focus();
			typing.is_new = false;
		} else if goes_on || is_dropped || is_left || !r.has_focus() {
			if !is_dropped { self.keep_lyric(song, &typing); }
			let next = typing.note + 1;
			if goes_on && next < self.seen.notes().len() { self.start_typing(next); }
			// back to the roll's own keys
			ui.memory_mut(|m| m.request_focus(Roll::id()));
			return;
		}
		self.typing = Some(typing);
	}

	fn keep_lyric(&mut self, song: &RwLock<SavedSong>, typing: &Typing) {
		let selected = self.selected.clone();
		self.edit(song, |score| {
			score.set_lyric(typing.note, &typing.text);
			selected
		});
	}

	// say why a note is silent
	fn explain(&self, r: &Response, bpm: f64) {
		let Some(i) = r.hover_pos().and_then(|at| self.note_at(r.rect, at)) else { return };
		let text = match self.seen.problem(i, bpm) {
			Some(Problem::NothingToHold) => "Nothing to hold: put a word before this note, without a gap",
			Some(Problem::InlineCommand) => "[[ ]] commands can't be sung",
			None => return,
		};
		r.clone().on_hover_text_at_pointer(text);
	}

	// the notes a box touches
	fn framed(&self, drag: &Drag) -> Vec<usize> {
		let beats = drag.from.0.min(drag.to.0)..=drag.from.0.max(drag.to.0);
		let keys = drag.from.1.min(drag.to.1).floor()..=drag.from.1.max(drag.to.1).floor();
		let mut inside = Vec::new();
		for (i, n) in self.seen.notes().iter().enumerate() {
			let is_in_time = n.start <= *beats.end() && n.end() > *beats.start();
			if is_in_time && keys.contains(&(n.key as f64)) { inside.push(i); }
		}
		inside
	}

	// the notes a drag would leave: the new one, or the selected ones where they went
	fn dragged(&self, drag: &Drag) -> Vec<SongNote> {
		let mut notes = self.selected_notes();
		let by = drag.to.0 - drag.from.0;
		match drag.action {
			Action::Draw => notes = vec![self.drawn(drag.from, drag.to)],
			Action::Move(held) => {
				let beats = self.snap.shift(self.seen.notes()[held].start, by);
				let keys = drag.to.1.floor() as i32 - drag.from.1.floor() as i32;
				shift_notes(&mut notes, beats, keys);
			}
			Action::Resize(held) => {
				let longer = self.snap.shift(self.seen.notes()[held].end(), by);
				for n in &mut notes { n.len = (n.len + longer).max(MIN_LEN); }
			}
			Action::Frame => (),
		}
		notes
	}

	fn drawn(&self, from: (f64, f64), to: (f64, f64)) -> SongNote {
		let step = self.snap.step();
		let (first, last) = (from.0.min(to.0), from.0.max(to.0));
		let start = self.snap.floor(first);
		let end = if first == last { start + step } else { self.snap.round(last) };
		let shortest = if self.snap == Snap::Off { MIN_LEN } else { step };
		let key = (from.1.floor() as u8).clamp(MIN_KEY, MAX_KEY);
		SongNote::new(start, (end - start).max(shortest), key, NEW_LYRIC)
	}

	// THE VIEW

	fn scroll(&mut self, ui: &Ui, r: &Response) {
		if let Some(at) = r.hover_pos() {
			for event in ui.input(|i| i.events.clone()) {
				let Event::MouseWheel { unit, delta, modifiers, .. } = event else { continue };
				let points = if unit == MouseWheelUnit::Point { delta } else { delta * LINE };
				self.wheel(r.rect, at, points, modifiers);
			}
		}
		// the middle button zooms in to the right and out to the left, around where it was pressed
		let origin = ui.input(|i| i.pointer.press_origin()).filter(|_| r.dragged_by(PointerButton::Middle));
		if let Some(at) = origin { self.zoom(r.rect, at.x, r.drag_delta().x / ZOOM_DRAG); }
		self.left = self.left.max(0.0);
		self.beats_in_view = (r.rect.width() / self.beat_width) as f64;
		self.height = r.rect.height();
		let lowest = (MAX_KEY - MIN_KEY + 1) as f32 * ROW - self.height;
		self.top = self.top.clamp(0.0, lowest.max(0.0));
	}

	fn wheel(&mut self, grid: Rect, at: Pos2, points: Vec2, modifiers: Modifiers) {
		if modifiers.ctrl { return self.zoom(grid, at.x, points.y / LINE); }
		let points = if modifiers.shift { vec2(points.x + points.y, 0.0) } else { points };
		self.left -= (points.x / self.beat_width) as f64;
		self.top -= points.y;
	}

	// make the beats wider by this many steps. the one at x stays there
	fn zoom(&mut self, grid: Rect, x: f32, steps: f32) {
		let across = x - grid.left();
		let beat = self.left + (across / self.beat_width) as f64;
		self.beat_width = (self.beat_width * ZOOM_STEP.powf(steps)).clamp(BEAT_WIDTHS.0, BEAT_WIDTHS.1);
		self.left = (beat - (across / self.beat_width) as f64).max(0.0);
	}

	// scroll to the start of a note, if it is out of view
	fn reveal(&mut self, note: usize) {
		const MARGIN: f64 = 1.0;		// beats
		let note = &self.seen.notes()[note];
		let room = self.beats_in_view - (FIELD / self.beat_width) as f64;
		if !(self.left..self.left + room).contains(&note.start) { self.left = (note.start - MARGIN).max(0.0); }
		let top = (MAX_KEY - note.key) as f32 * ROW;
		if top < self.top || top + ROW > self.top + self.height { self.top = top - self.height / 2.0; }
	}

	// keep a moving playhead in view, a page at a time
	fn follow(&mut self, time: HostTime) {
		let has_moved = time.playhead != self.playhead;
		self.playhead = time.playhead;
		let is_held = self.drag.is_some() || self.erased.is_some();
		let Some(beat) = time.playhead.filter(|&b| has_moved && b >= 0.0 && !is_held) else { return };
		let is_in_view = (self.left..self.left + self.beats_in_view).contains(&beat);
		if is_in_view { return; }
		let bar_start = (beat / time.bar).floor() * time.bar;
		// zoomed in, a bar can be wider than the view
		self.left = if beat < bar_start + self.beats_in_view { bar_start } else { beat };
	}

	// THE KEYBOARD

	fn keys(&mut self, ui: &Ui, song: &RwLock<SavedSong>, time: HostTime) {
		for event in ui.input(|i| i.events.clone()) {
			match event {
				Event::Copy => self.copy(ui),
				Event::Cut => {
					self.copy(ui);
					self.delete(song);
				}
				// pasted text can come as typed text
				Event::Paste(text) | Event::Text(text) => self.paste(&text, song, time),
				Event::Key { key, pressed: true, modifiers, .. } => self.key(key, modifiers, song),
				_ => (),
			}
		}
	}

	fn key(&mut self, key: Key, modifiers: Modifiers, song: &RwLock<SavedSong>) {
		match key {
			Key::Delete | Key::Backspace => self.delete(song),
			Key::A if modifiers.ctrl => self.selected = (0..self.seen.notes().len()).collect(),
			Key::Z if modifiers.ctrl && modifiers.shift => self.step_forward(song),
			Key::Z if modifiers.ctrl => self.step_back(song),
			Key::Y if modifiers.ctrl => self.step_forward(song),
			Key::D if modifiers.ctrl => self.duplicate(song),
			Key::ArrowUp => self.nudge(song, 0.0, if modifiers.shift { 12 } else { 1 }),
			Key::ArrowDown => self.nudge(song, 0.0, if modifiers.shift { -12 } else { -1 }),
			Key::ArrowLeft => self.nudge(song, -self.snap.step(), 0),
			Key::ArrowRight => self.nudge(song, self.snap.step(), 0),
			_ => (),
		}
	}

	// move the selected notes, each press one undo step
	fn nudge(&mut self, song: &RwLock<SavedSong>, beats: f64, keys: i32) {
		let old = self.selected.clone();
		let mut notes = self.selected_notes();
		shift_notes(&mut notes, beats, keys);
		self.edit(song, |score| score.replace(&old, notes));
	}

	// a copy of the selected notes straight after them, selected in their place
	fn duplicate(&mut self, song: &RwLock<SavedSong>) {
		let mut notes = self.selected_notes();
		let first = notes.iter().map(|n| n.start).fold(f64::MAX, f64::min);
		let last = notes.iter().map(|n| n.end()).fold(f64::MIN, f64::max);
		for n in &mut notes { n.start += last - first; }
		self.edit(song, |score| score.replace(&[], notes));
	}

	fn delete(&mut self, song: &RwLock<SavedSong>) {
		let old = self.selected.clone();
		self.edit(song, |score| score.replace(&old, Vec::new()));
	}

	fn copy(&self, ui: &Ui) {
		if self.selected.is_empty() { return; }
		let copied = Copied { glottis_notes: self.selected_notes() };
		if let Ok(text) = serde_json::to_string(&copied) { ui.ctx().copy_text(text); }
	}

	// put copied notes at the playhead, the first of them on a step
	fn paste(&mut self, text: &str, song: &RwLock<SavedSong>, time: HostTime) {
		let Ok(Copied { glottis_notes: mut notes }) = serde_json::from_str(text) else { return };
		let first = notes.iter().map(|n| n.start).fold(f64::MAX, f64::min);
		let to = self.snap.round(time.playhead.unwrap_or(0.0).max(0.0));
		for n in &mut notes { n.start += to - first; }
		self.edit(song, |score| score.replace(&[], notes));
	}

	// DRAWING

	fn draw_tools(&mut self, ui: &Ui, rect: Rect, grid: Rect) {
		const CAPTION: f32 = 130.0;
		let snap_name = format!("Snap {}", self.snap.name());
		let mut right = rect.right();
		let mut button = |width: f32, name: &str, is_on: bool| {
			let place = Rect::from_min_max(pos2(right - width, rect.top()), pos2(right, rect.bottom()));
			right -= width + 6.0;
			widgets::button(ui, place, name, is_on)
		};
		let snap = button(130.0, &snap_name, false);
		let pitch = button(56.0, "Pitch", self.tool == Tool::Pitch)
			.on_hover_text("Draw the pitch over the notes; right-drag to give it back to the singer");
		if pitch.clicked() { self.tool = Tool::Pitch; }
		if button(56.0, "Draw", self.tool == Tool::Draw).clicked() { self.tool = Tool::Draw; }
		if button(56.0, "Select", self.tool == Tool::Select).clicked() { self.tool = Tool::Select; }
		let zoom_in = button(30.0, "+", false).on_hover_text("Zoom in (or drag right with the middle button)");
		let zoom_out = button(30.0, "\u{2212}", false).on_hover_text("Zoom out (or drag left with the middle button)");
		if zoom_in.clicked() { self.zoom(grid, grid.center().x, ZOOM_CLICK); }
		if zoom_out.clicked() { self.zoom(grid, grid.center().x, -ZOOM_CLICK); }
		if right - rect.left() > CAPTION {
			widgets::caption(ui, rect.left_center(), Align2::LEFT_CENTER, "NOTES & LYRICS");
		}
		egui::Popup::menu(&snap).id(Id::new("snap")).show(|ui| {
			for choice in Snap::ALL {
				if ui.selectable_label(choice == self.snap, choice.name()).clicked() { self.snap = choice; }
			}
		});
	}

	fn draw_grid(&self, ui: &Ui, grid: Rect, bar: f64) {
		let colors = theme::colors(ui);
		let painter = ui.painter().with_clip_rect(grid);
		painter.rect_filled(grid, 0.0, colors.roll);
		for key in MIN_KEY..=MAX_KEY {
			let row = Rect::from_min_size(pos2(grid.left(), self.y(grid, key as f64)), vec2(grid.width(), ROW));
			if is_black(key) { painter.rect_filled(row, 0.0, colors.black_row); }
			painter.hline(grid.x_range(), row.bottom(), Stroke::new(1.0, colors.row_line));
		}
		// the steps, unless they are too close to tell apart
		let per_beat = self.snap.per_beat().filter(|n| self.beat_width as f64 / n >= 8.0).unwrap_or(1.0);
		let first = (self.left * per_beat).ceil() as i64;
		let last = ((self.left + self.beats_in_view) * per_beat).floor() as i64;
		for step in first..=last {
			let beat = step as f64 / per_beat;
			let color = if is_whole(beat.rem_euclid(bar)) { colors.beat_line } else { colors.row_line };
			painter.vline(self.x(grid, beat), grid.y_range(), Stroke::new(1.0, color));
		}
		for k in self.bars_in_view(bar) {
			painter.vline(self.x(grid, k as f64 * bar), grid.y_range(), Stroke::new(1.0, colors.bar_line));
		}
	}

	// counted from 0. a bar can start between two beats of the song, as in 7/8
	fn bars_in_view(&self, bar: f64) -> RangeInclusive<i64> {
		(self.left / bar).floor() as i64..=((self.left + self.beats_in_view) / bar).floor() as i64
	}

	fn draw_ruler(&self, ui: &Ui, grid: Rect, bar: f64) {
		let colors = theme::colors(ui);
		const NARROW: f32 = 34.0;		// beats closer than this get a number at each bar only
		let painter = ui.painter().with_clip_rect(grid.with_min_y(grid.top() - RULER));
		let numbers = if self.beat_width < NARROW { 1 } else { bar.ceil() as i64 };
		for k in self.bars_in_view(bar) {
			for beat in 0..numbers {
				let at = pos2(self.x(grid, k as f64 * bar + beat as f64) + 2.0, grid.top() - 4.0);
				let text = format!("{}.{}", k + 1, beat + 1);
				painter.text(at, Align2::LEFT_BOTTOM, text, theme::mono(11.0), colors.muted);
			}
		}
	}

	fn draw_keys(&self, ui: &Ui, rect: Rect) {
		let colors = theme::colors(ui);
		const NAMES: [&str; 12] = ["C", "", "D", "", "E", "F", "", "G", "", "A", "", "B"];
		let painter = ui.painter().with_clip_rect(rect);
		for key in MIN_KEY..=MAX_KEY {
			let row = Rect::from_min_size(pos2(rect.left(), self.y(rect, key as f64)), vec2(rect.width(), ROW - 1.0));
			painter.rect_filled(row, 0.0, if is_black(key) { colors.black_key } else { colors.white_key });
			if is_black(key) { continue; }
			let name = format!("{}{}", NAMES[key as usize % 12], key / 12 - 1);
			let at = row.left_center() + vec2(5.0, 0.0);
			painter.text(at, Align2::LEFT_CENTER, name, theme::mono(11.0), colors.text_2);
		}
	}

	fn draw_notes(&self, ui: &Ui, grid: Rect, bpm: f64) {
		let colors = theme::colors(ui);
		let painter = ui.painter().with_clip_rect(grid);
		let is_editing = self.drag.is_some_and(|d| matches!(d.action, Action::Move(_) | Action::Resize(_)));
		for (i, note) in self.seen.notes().iter().enumerate() {
			let is_selected = self.selected.contains(&i);
			let is_erased = self.erased.as_ref().is_some_and(|erased| erased.contains(&i));
			if is_selected && is_editing || is_erased { continue; }
			self.draw_note(ui, grid, note, is_selected);
			let rect = self.note_rect(grid, note);
			if rect.intersects(grid) && self.seen.problem(i, bpm).is_some() {
				painter.rect_stroke(rect, 4.0, Stroke::new(2.0, colors.warning), StrokeKind::Inside);
			}
		}
		let Some(drag) = &self.drag else { return };
		if drag.action != Action::Frame {
			for note in self.dragged(drag) { self.draw_note(ui, grid, &note, true); }
			return;
		}
		// a key's place is at the bottom of its row
		let corner = |(beat, key): (f64, f64)| pos2(self.x(grid, beat), self.y(grid, key) + ROW);
		let frame = Rect::from_two_pos(corner(drag.from), corner(drag.to));
		painter.rect(frame, 0.0, colors.frame, Stroke::new(1.0, colors.accent), StrokeKind::Inside);
	}

	fn draw_note(&self, ui: &Ui, grid: Rect, note: &SongNote, is_selected: bool) {
		let colors = theme::colors(ui);
		let painter = ui.painter().with_clip_rect(grid);
		let rect = self.note_rect(grid, note);
		if !rect.intersects(grid) { return; }
		let (fill, edge, ink) = if is_selected {
			(colors.accent, colors.selected_edge, colors.on_accent)
		} else {
			(colors.note, colors.note_edge, colors.text)
		};
		painter.rect(rect, 4.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
		let lyric = if note.lyric == HOLD { "\u{2013}" } else { &note.lyric };
		let inside = painter.with_clip_rect(rect.shrink(2.0));
		inside.text(rect.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, lyric, theme::plain(12.0), ink);
	}

	// the pitch the singer will sing, what is drawn of it, and the drag of the pitch tool
	fn draw_pitch(&self, ui: &Ui, grid: Rect, sung: Option<Sung>) {
		let colors = theme::colors(ui);
		let painter = ui.painter().with_clip_rect(grid);
		if let Some(sung) = sung { self.draw_sung(ui, grid, sung); }
		for note in self.seen.notes() {
			let points: Vec<(f64, f32)> = note.drawn_pitch().collect();
			self.draw_line(ui, grid, &points, Stroke::new(2.5, colors.accent));
		}
		match &self.pitch_drag {
			Some(PitchDrag::Draw { line, .. }) => {
				self.draw_line(ui, grid, &in_beats(line), Stroke::new(2.5, colors.selected_edge));
			}
			Some(PitchDrag::RubOut { from, to }) => {
				let (from, to) = (*from, *to);
				let band = Rect::from_x_y_ranges(self.x(grid, from)..=self.x(grid, to), grid.y_range());
				painter.rect_filled(band.expand2(vec2(2.0, 0.0)), 0.0, colors.frame);
			}
			None => (),
		}
	}

	// the line the singer will sing, looked at every LINE_STEP points across the roll
	fn draw_sung(&self, ui: &Ui, grid: Rect, sung: Sung) {
		let colors = theme::colors(ui);
		let painter = ui.painter().with_clip_rect(grid);
		let mut piece = Vec::new();
		let mut x = grid.left();
		while x <= grid.right() + LINE_STEP {
			let beat = self.left + ((x - grid.left()) / self.beat_width) as f64;
			match sung.pitch.pitch.key_at(beat * 60000.0 / sung.pitch.bpm, sung.expression) {
				Some(key) => piece.push(pos2(x, self.pitch_y(grid, key))),
				None => {
					painter.line(std::mem::take(&mut piece), Stroke::new(1.5, colors.text_2));
				}
			}
			x += LINE_STEP;
		}
		painter.line(piece, Stroke::new(1.5, colors.text_2));
	}

	// a drawn line: (beat, key) points, broken where they are further apart than a step
	fn draw_line(&self, ui: &Ui, grid: Rect, points: &[(f64, f32)], stroke: Stroke) {
		let painter = ui.painter().with_clip_rect(grid);
		let mut piece: Vec<Pos2> = Vec::new();
		let mut last = f64::NEG_INFINITY;
		for &(beat, key) in points {
			if beat - last > 1.5 * PITCH_STEP { painter.line(std::mem::take(&mut piece), stroke); }
			piece.push(pos2(self.x(grid, beat), self.pitch_y(grid, key)));
			last = beat;
		}
		// a lone point is a dot
		if let [only] = piece[..] { painter.circle_filled(only, stroke.width, stroke.color); }
		painter.line(piece, stroke);
	}

	fn draw_playhead(&self, ui: &Ui, grid: Rect, beat: f64) {
		let colors = theme::colors(ui);
		let x = self.x(grid, beat);
		if grid.x_range().contains(x) {
			ui.painter().vline(x, grid.top() - 4.0..=grid.bottom(), Stroke::new(1.5, colors.playhead));
		}
	}
}

// move notes together, stopping them all where the first one meets the end of the roll
fn shift_notes(notes: &mut [SongNote], beats: f64, keys: i32) {
	let earliest = notes.iter().map(|n| n.start).fold(f64::MAX, f64::min);
	let lowest = notes.iter().map(|n| n.key).min().unwrap_or(MIN_KEY);
	let highest = notes.iter().map(|n| n.key).max().unwrap_or(MAX_KEY);
	let beats = beats.max(-earliest);
	let keys = keys.clamp(MIN_KEY as i32 - lowest as i32, MAX_KEY as i32 - highest as i32);
	for n in notes {
		n.start += beats;
		n.key = (n.key as i32 + keys) as u8;
	}
}

// paint a straight line from one (beat, key) to another over the steps between them, over what was there
fn draw_between(line: &mut Vec<(i64, f32)>, from: (f64, f32), to: (f64, f32)) {
	let (first, last) = ((from.0 / PITCH_STEP).round() as i64, (to.0 / PITCH_STEP).round() as i64);
	for step in first.min(last)..=first.max(last) {
		let way = if first == last { 1.0 } else { (step - first) as f32 / (last - first) as f32 };
		let key = from.1 + (to.1 - from.1) * way;
		match line.binary_search_by_key(&step, |p| p.0) {
			Ok(i) => line[i].1 = key,
			Err(i) => line.insert(i, (step, key)),
		}
	}
}

// a line of (step, key) points as (beat, key)
fn in_beats(line: &[(i64, f32)]) -> Vec<(f64, f32)> {
	line.iter().map(|&(step, key)| (step as f64 * PITCH_STEP, key)).collect()
}

fn is_black(key: u8) -> bool { [1, 3, 6, 8, 10].contains(&(key % 12)) }

fn is_whole(beat: f64) -> bool { (beat - beat.round()).abs() < 1e-6 }

#[cfg(test)]
mod tests {
	use super::*;
	use crate::test_screen::Screen;

	const RECT: Rect = Rect::from_min_max(Pos2::ZERO, pos2(720.0, 480.0));
	const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

	// a roll on a screen of its own, with its song
	struct Bench {
		roll:     Roll,
		song:     RwLock<SavedSong>,
		screen:   Screen,
		playhead: Option<f64>,
		bar:      f64,
	}
	impl Bench {
		// (start, length, key, lyric)
		fn new(notes: &[(f64, f64, u8, &str)]) -> Bench {
			let mut song = SavedSong::default();
			let note = |&(start, len, key, lyric): &(f64, f64, u8, &str)| SongNote::new(start, len, key, lyric);
			song.score.replace(&[], notes.iter().map(note).collect());
			let screen = Screen::new(RECT.width(), RECT.height(), 1.0);
			Bench { roll: Roll::default(), song: RwLock::new(song), screen, playhead: None, bar: 4.0 }
		}

		fn with(&mut self, act: impl FnOnce(&mut Screen, &mut dyn FnMut(&mut Ui))) {
			let time = HostTime { playhead: self.playhead, bpm: 120.0, bar: self.bar };
			let (roll, song) = (&mut self.roll, &self.song);
			act(&mut self.screen, &mut |ui| {
				roll.refresh(song);
				roll.ui(ui, RECT, song, time, None);
			});
		}

		// where a beat and key are on the screen, in the middle of the row
		fn at(&self, beat: f64, key: u8) -> Pos2 {
			let grid = RECT.with_min_y(widgets::CONTROL_HEIGHT + 8.0 + RULER).with_min_x(KEYS_WIDTH);
			pos2(self.roll.x(grid, beat), self.roll.y(grid, key as f64) + ROW / 2.0)
		}

		fn drag(&mut self, from: (f64, u8), to: (f64, u8)) {
			let (from, to) = (self.at(from.0, from.1), self.at(to.0, to.1));
			self.with(|screen, draw| screen.drag(from, to, draw));
		}

		fn click(&mut self, beat: f64, key: u8) {
			let at = self.at(beat, key);
			self.with(|screen, draw| screen.click(at, draw));
		}

		fn press(&mut self, modifiers: Modifiers, key: Key) {
			self.with(|screen, draw| {
				screen.hold(modifiers);
				screen.key(key, draw);
				screen.hold(Modifiers::NONE);
			});
		}

		fn notes(&self) -> Vec<(f64, f64, u8)> {
			self.song.read().score.notes().iter().map(|n| (n.start, n.len, n.key)).collect()
		}
	}

	#[test]
	fn snap_rounds() {
		let rounded = [Snap::Eighth, Snap::Sixteenth, Snap::EighthTriplet, Snap::Off].map(|s| s.round(1.13));
		assert_eq!(rounded, [1.0, 1.25, 1.0, 1.13]);
	}

	#[test]
	fn drawing_makes_a_note() {
		let mut b = Bench::new(&[]);
		b.drag((1.1, 64), (2.1, 64));
		assert_eq!(b.notes(), [(1.0, 1.0, 64)]);
		assert_eq!(b.song.read().score.notes()[0].lyric, "la");
		assert_eq!(b.roll.selected, [0]);
	}

	#[test]
	fn arrow_keys_move_the_selection() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a"), (2.0, 1.0, 64, "b")]);
		b.click(1.5, 60);
		b.press(CTRL, Key::A);
		b.press(Modifiers::NONE, Key::ArrowUp);
		b.press(Modifiers::SHIFT, Key::ArrowDown);
		b.press(Modifiers::NONE, Key::ArrowRight);
		assert_eq!(b.notes(), [(1.5, 1.0, 49), (2.5, 1.0, 53)]);
		assert_eq!(b.roll.selected, [0, 1]);
		b.press(CTRL, Key::Z);
		assert_eq!(b.notes(), [(1.0, 1.0, 49), (2.0, 1.0, 53)]);
	}

	#[test]
	fn ctrl_d_puts_a_copy_after_the_selection() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a"), (2.0, 0.5, 62, "b")]);
		b.click(1.5, 60);
		b.press(CTRL, Key::A);
		b.press(CTRL, Key::D);
		assert_eq!(b.notes(), [(1.0, 1.0, 60), (2.0, 0.5, 62), (2.5, 1.0, 60), (3.5, 0.5, 62)]);
		assert_eq!(b.roll.selected, [2, 3]);
	}

	#[test]
	fn a_click_draws_a_note_one_step_long() {
		let mut b = Bench::new(&[]);
		b.click(1.6, 64);
		assert_eq!(b.notes(), [(1.5, 0.5, 64)]);
	}

	#[test]
	fn dragging_moves_the_selection() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a"), (2.0, 1.0, 62, "b"), (6.0, 1.0, 64, "c")]);
		b.roll.tool = Tool::Select;
		b.drag((3.5, 66), (0.1, 58));
		assert_eq!(b.roll.selected, [0, 1]);
		b.drag((1.5, 60), (3.6, 63));
		assert_eq!(b.notes(), [(3.0, 1.0, 63), (4.0, 1.0, 65), (6.0, 1.0, 64)]);
	}

	#[test]
	fn a_moved_group_keeps_its_shape_at_the_start() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a"), (2.0, 1.0, 62, "b")]);
		b.click(1.5, 60);
		b.press(CTRL, Key::A);
		b.drag((2.5, 62), (0.2, 62));
		assert_eq!(b.notes(), [(0.0, 1.0, 60), (1.0, 1.0, 62)]);
	}

	#[test]
	fn a_sideways_wobble_does_not_snap_a_note() {
		let mut b = Bench::new(&[(1.1, 1.0, 60, "a")]);
		b.drag((1.5, 60), (1.55, 63));
		assert_eq!(b.notes(), [(1.1, 1.0, 63)]);
	}

	#[test]
	fn a_right_click_removes_a_note() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a"), (2.0, 1.0, 62, "b")]);
		let at = b.at(1.5, 60);
		b.with(|screen, draw| screen.right_drag(at, at, draw));
		assert_eq!(b.notes(), [(2.0, 1.0, 62)]);
		// the roll has the keyboard, so it can be taken back
		b.press(CTRL, Key::Z);
		assert_eq!(b.notes().len(), 2);
		// beside the notes it does nothing
		let at = b.at(4.5, 60);
		b.with(|screen, draw| screen.right_drag(at, at, draw));
		assert_eq!(b.notes().len(), 2);
	}

	#[test]
	fn a_right_drag_removes_what_it_passes_over_in_one_step() {
		let mut b = Bench::new(&[
			(1.0, 0.25, 60, "a"), (1.25, 0.25, 60, "b"), (1.5, 0.25, 60, "c"), (1.75, 0.25, 62, "d"), (6.0, 1.0, 60, "e"),
		]);
		// fast: the pointer moves further than a note from one frame to the next
		let (from, to) = (b.at(0.5, 60), b.at(5.0, 60));
		b.with(|screen, draw| screen.right_drag(from, to, draw));
		assert_eq!(b.notes(), [(1.75, 0.25, 62), (6.0, 1.0, 60)]);
		b.press(CTRL, Key::Z);
		assert_eq!(b.notes().len(), 5);
	}

	fn drawn(b: &Bench, i: usize) -> Vec<(f64, f32)> { b.song.read().score.notes()[i].drawn_pitch().collect() }

	#[test]
	fn the_pitch_tool_draws_on_the_notes_it_crosses() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a"), (2.0, 1.0, 62, "b")]);
		b.roll.tool = Tool::Pitch;
		b.drag((1.5, 61), (2.5, 61));
		let (first, second) = (drawn(&b, 0), drawn(&b, 1));
		assert!(first.len() > 10 && second.len() > 10, "{} and {} points", first.len(), second.len());
		assert!(first.iter().chain(&second).all(|p| (p.1 - 61.0).abs() < 0.01), "{:?}", first);
		assert_eq!(b.notes(), [(1.0, 1.0, 60), (2.0, 1.0, 62)]);
		// in one step
		b.press(CTRL, Key::Z);
		assert!(drawn(&b, 0).is_empty() && drawn(&b, 1).is_empty());
	}

	#[test]
	fn the_pitch_tool_rubs_out_with_the_right_button() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a")]);
		b.roll.tool = Tool::Pitch;
		b.drag((1.25, 63), (1.75, 63));
		let (from, to) = (b.at(1.4, 60), b.at(1.6, 60));
		b.with(|screen, draw| screen.right_drag(from, to, draw));
		let left = drawn(&b, 0);
		assert!(!left.is_empty() && left.iter().all(|p| p.0 < 1.4 || p.0 > 1.6), "{:?}", left);
		assert_eq!(b.notes(), [(1.0, 1.0, 60)]);
	}

	#[test]
	fn the_middle_button_zooms_around_where_it_was_pressed() {
		let mut b = Bench::new(&[(2.0, 1.0, 60, "a")]);
		b.roll.left = 1.0;
		let from = b.at(3.0, 60);
		b.with(|screen, draw| screen.middle_drag(from, from + vec2(100.0, 30.0), draw));
		assert!(b.roll.beat_width > 1.5 * BEAT_WIDTH, "{}", b.roll.beat_width);
		assert!((b.at(3.0, 60).x - from.x).abs() < 0.5, "the beat went to {}", b.at(3.0, 60).x);
		b.with(|screen, draw| screen.middle_drag(from, from - vec2(100.0, 0.0), draw));
		assert!((b.roll.beat_width - BEAT_WIDTH).abs() < 0.5, "{}", b.roll.beat_width);
		// and it neither draws nor moves a note
		assert_eq!(b.notes(), [(2.0, 1.0, 60)]);
	}

	#[test]
	fn the_zoom_buttons_zoom() {
		let mut b = Bench::new(&[]);
		b.with(|screen, draw| screen.frame(vec![], draw));
		let place = b.screen.place_of("+").unwrap();
		b.with(|screen, draw| screen.click(place, draw));
		assert!(b.roll.beat_width > 1.4 * BEAT_WIDTH);
		let place = b.screen.place_of("\u{2212}").unwrap();
		b.with(|screen, draw| screen.click(place, draw));
		assert!((b.roll.beat_width - BEAT_WIDTH).abs() < 0.01);
	}

	#[test]
	fn an_edge_drag_changes_the_length() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a")]);
		b.drag((1.95, 60), (3.05, 60));
		assert_eq!(b.notes(), [(1.0, 2.0, 60)]);
	}

	#[test]
	fn undo_and_redo_bring_back_the_notes() {
		let mut b = Bench::new(&[(0.0, 1.0, 60, "a")]);
		b.drag((0.5, 60), (2.5, 62));
		b.press(Modifiers::NONE, Key::Delete);
		assert_eq!(b.notes(), []);
		b.press(CTRL, Key::Z);
		assert_eq!(b.notes(), [(2.0, 1.0, 62)]);
		b.press(CTRL, Key::Z);
		assert_eq!(b.notes(), [(0.0, 1.0, 60)]);
		b.press(CTRL, Key::Y);
		b.press(CTRL, Key::Y);
		assert_eq!(b.notes(), []);
	}

	#[test]
	fn copy_and_paste_goes_to_the_playhead() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a"), (2.0, 1.0, 62, "b")]);
		b.click(1.5, 60);
		b.press(CTRL, Key::A);
		b.with(|screen, draw| screen.frame(vec![Event::Copy], draw));
		let text = b.screen.copied().expect("nothing copied");
		b.playhead = Some(5.1);
		// the window gets pasted text as if it was typed
		b.with(|screen, draw| screen.type_text(&text, draw));
		assert_eq!(b.notes()[2..], [(5.0, 1.0, 60), (6.0, 1.0, 62)]);
		assert_eq!(b.roll.selected, [2, 3]);
	}

	#[test]
	fn double_click_edits_a_lyric() {
		let notes = [(0.0, 1.0, 60, "a"), (2.0, 1.0, 62, "b")];
		let typed = |end: Key| {
			let mut b = Bench::new(&notes);
			let at = b.at(0.5, 60);
			b.with(|screen, draw| {
				screen.double_click(at, draw);
				screen.type_text("h", draw);
				screen.key(end, draw);
			});
			b
		};
		let lyrics = |b: &Bench| b.song.read().score.notes().iter().map(|n| n.lyric.clone()).collect::<Vec<_>>();
		let mut b = typed(Key::Enter);
		assert_eq!((lyrics(&b), b.roll.typing.is_none()), (vec!["ah".to_string(), "b".into()], true));
		// the roll's keys are back
		b.press(CTRL, Key::Z);
		assert_eq!(lyrics(&b), ["a", "b"]);
		let b = typed(Key::Escape);
		assert_eq!((lyrics(&b), b.roll.typing.is_none()), (vec!["a".to_string(), "b".into()], true));
		let mut b = typed(Key::Tab);
		assert_eq!(b.roll.typing.as_ref().map(|t| t.note), Some(1));
		b.with(|screen, draw| {
			screen.type_text("e", draw);
			screen.key(Key::Enter, draw);
		});
		assert_eq!(lyrics(&b), ["ah", "be"]);
	}

	#[test]
	fn a_click_away_keeps_the_lyric_and_does_nothing_else() {
		// with the second note gone under a drawn one, and with one drawn before it
		for (notes, away) in [
			([(2.0, 0.25, 60, "a"), (2.25, 0.25, 60, "b")], (2.1, 61)),
			([(2.0, 1.0, 60, "a"), (4.0, 1.0, 60, "b")], (0.6, 60)),
		] {
			let mut b = Bench::new(&notes);
			let at = b.at(notes[1].0 + 0.05, 60);
			b.with(|screen, draw| {
				screen.double_click(at, draw);
				screen.type_text("x", draw);
			});
			b.click(away.0, away.1);
			let song = b.song.read();
			let lyrics: Vec<&str> = song.score.notes().iter().map(|n| n.lyric.as_str()).collect();
			assert_eq!((lyrics, b.roll.typing.is_none()), (vec!["a", "bx"], true));
		}
	}

	#[test]
	fn leaving_the_window_keeps_the_lyric() {
		let mut b = Bench::new(&[(0.0, 1.0, 60, "a")]);
		let at = b.at(0.5, 60);
		b.with(|screen, draw| {
			screen.double_click(at, draw);
			screen.type_text("h", draw);
			screen.frame(vec![Event::WindowFocused(false)], draw);
		});
		assert_eq!(b.song.read().score.notes()[0].lyric, "ah");
	}

	#[test]
	fn another_button_ends_a_drag_without_a_trace() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a")]);
		let (from, to) = (b.at(1.5, 60), b.at(3.5, 62));
		let right = |pressed| Event::PointerButton {
			pos: to, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE
		};
		b.with(|screen, draw| {
			screen.frame(vec![], draw);
			screen.press(from, true, draw);
			screen.frame(vec![Event::PointerMoved(to)], draw);
			screen.frame(vec![right(true)], draw);
			screen.frame(vec![right(false)], draw);
			screen.press(to, false, draw);
		});
		assert_eq!((b.notes(), b.roll.drag.is_none()), (vec![(1.0, 1.0, 60)], true));
	}

	#[test]
	fn deleting_a_note_drops_its_drag() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a")]);
		let (from, to) = (b.at(1.5, 60), b.at(3.5, 62));
		b.with(|screen, draw| {
			screen.frame(vec![], draw);
			screen.press(from, true, draw);
			screen.frame(vec![Event::PointerMoved(to)], draw);
			screen.key(Key::Delete, draw);
			screen.press(to, false, draw);
		});
		assert_eq!(b.notes(), []);
	}

	#[test]
	fn the_playhead_stays_in_view_zoomed_in() {
		let mut b = Bench::new(&[]);
		b.roll.beat_width = BEAT_WIDTHS.1;
		// a bar is wider than the window
		for beat in [0.5, 2.5, 3.5, 6.9] {
			b.playhead = Some(beat);
			for _ in 0..2 { b.with(|screen, draw| screen.frame(vec![], draw)); }
			assert!((b.roll.left..b.roll.left + b.roll.beats_in_view).contains(&beat), "{} from {}", beat, b.roll.left);
		}
	}

	#[test]
	fn the_ruler_counts_bars_of_any_length() {
		let mut b = Bench::new(&[]);
		b.bar = 3.5;
		b.with(|screen, draw| screen.frame(vec![], draw));
		let texts = b.screen.texts();
		// 7/8: the second bar starts in the middle of a beat
		for name in ["1.1", "1.4", "2.1", "3.1"] { assert!(texts.iter().any(|t| t == name), "no {} in {:?}", name, texts); }
		let (first, second) = (b.screen.place_of("1.1").unwrap(), b.screen.place_of("2.1").unwrap());
		assert!((second.x - first.x - 3.5 * BEAT_WIDTH).abs() < 2.0);
	}

	#[test]
	fn tab_brings_the_next_note_into_view() {
		let mut b = Bench::new(&[(0.0, 1.0, 60, "a"), (40.0, 1.0, 84, "b")]);
		let at = b.at(0.5, 60);
		b.with(|screen, draw| {
			screen.double_click(at, draw);
			screen.key(Key::Tab, draw);
		});
		let grid = RECT.with_min_y(widgets::CONTROL_HEIGHT + 8.0 + RULER).with_min_x(KEYS_WIDTH);
		assert!(grid.contains(b.at(40.0, 84)), "{:?}", b.at(40.0, 84));
	}

	#[test]
	fn keys_are_left_alone_without_focus() {
		let mut b = Bench::new(&[(1.0, 1.0, 60, "a")]);
		b.press(CTRL, Key::A);
		b.press(Modifiers::NONE, Key::Delete);
		assert_eq!((b.notes().len(), b.roll.selected.len()), (1, 0));
	}

	#[test]
	fn a_loaded_song_clears_the_undo_steps() {
		let mut b = Bench::new(&[]);
		b.click(1.6, 64);
		*b.song.write() = Bench::new(&[(3.0, 1.0, 70, "new")]).song.into_inner();
		b.press(CTRL, Key::Z);
		assert_eq!((b.notes(), b.roll.selected.len()), (vec![(3.0, 1.0, 70)], 0));
	}
}
