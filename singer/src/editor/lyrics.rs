/*

THE LYRICS BAR

the lyrics of the selected notes, or of all of them, in one line. Apply puts
one word on each note in order. what is typed stays until it is applied, so
notes can be selected for it meanwhile; escape brings the notes' own lyrics
back.

*/
use egui::{Align, Align2, Frame, Key, Rect, Sense, TextEdit, Ui, pos2, vec2};
use parking_lot::RwLock;
use super::roll::Roll;
use super::{theme, widgets};
use crate::score::SavedSong;

const APPLY_WIDTH: f32 = 130.0;
const HINT: &str = "word = new word  \u{b7}  - = next syllable or hold";

#[derive(Default)]
pub struct LyricsBar {
	text:     String,
	is_typed: bool,			// not the notes' own lyrics
	left:     usize,		// words the last Apply had no notes for
}
impl LyricsBar {
	pub fn ui(&mut self, ui: &mut Ui, rect: Rect, roll: &mut Roll, song: &RwLock<SavedSong>) {
		let colors = theme::colors(ui);
		let notes = if roll.selected.is_empty() { (0..roll.seen.notes().len()).collect() } else { roll.selected.clone() };
		if !self.is_typed { self.text = lyrics(roll, &notes); }

		let name = widgets::caption(ui, rect.left_center(), Align2::LEFT_CENTER, "LYRICS");
		let apply = rect.with_min_x(rect.right() - APPLY_WIDTH);
		let hint = match self.left {
			0 => HINT.to_string(),
			1 => "1 word left over: add a note for it".to_string(),
			n => format!("{} words left over: add notes for them", n),
		};
		let color = if self.left > 0 { colors.accent_text } else { colors.muted };
		let right = pos2(apply.left() - 16.0, rect.center().y);
		let hint = ui.painter().text(right, Align2::RIGHT_CENTER, hint, theme::plain(12.0), color);

		let place = Rect::from_min_max(pos2(name.right() + 12.0, rect.top()), pos2(hint.left() - 16.0, rect.bottom()));
		let is_entered = self.field(ui, place);
		if widgets::plate(ui, apply, "Apply to notes", false).clicked() || is_entered { self.apply(ui, roll, song, &notes); }
		ui.painter().rect_filled(apply, 8.0, colors.accent);
		let ink = colors.on_accent;
		ui.painter().text(apply.center(), Align2::CENTER_CENTER, "Apply to notes", theme::bold(13.0), ink);
	}

	// true when enter was pressed in it
	fn field(&mut self, ui: &mut Ui, place: Rect) -> bool {
		let colors = theme::colors(ui);
		// the whole plate takes a click, not just the line of text in it
		let plate = ui.interact(place, ui.id().with("lyrics plate"), Sense::click());
		ui.painter().rect_filled(place, 8.0, colors.control);
		let line = Rect::from_center_size(place.center(), vec2(place.width() - 24.0, 20.0));
		let field = TextEdit::singleline(&mut self.text).font(theme::mono(14.0)).frame(Frame::NONE).margin(0.0);
		let r = ui.put(line, field.vertical_align(Align::Center).min_size(line.size()));
		if plate.clicked() { r.request_focus(); }
		if r.changed() {
			self.is_typed = true;
			self.left = 0;
		}
		if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) { *self = LyricsBar::default(); }
		r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
	}

	fn apply(&mut self, ui: &Ui, roll: &mut Roll, song: &RwLock<SavedSong>, notes: &[usize]) {
		let selected = roll.selected.clone();
		let mut left = Vec::new();
		roll.edit(song, |score| {
			left = score.apply_lyrics(notes, &self.text);
			selected
		});
		// an undo right after is the roll's
		ui.memory_mut(|m| m.request_focus(Roll::id()));
		self.text = left.join(" ");
		self.is_typed = !left.is_empty();
		self.left = left.len();
	}
}

fn lyrics(roll: &Roll, notes: &[usize]) -> String {
	let words: Vec<&str> = notes.iter().map(|&i| roll.seen.notes()[i].lyric.as_str()).collect();
	words.join(" ")
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::score::SongNote;
	use crate::test_screen::Screen;

	const RECT: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(900.0, 44.0));

	struct Bench {
		bar:    LyricsBar,
		roll:   Roll,
		song:   RwLock<SavedSong>,
		screen: Screen,
	}
	impl Bench {
		fn new(lyrics: &[&str]) -> Bench {
			let mut song = SavedSong::default();
			let mut notes = Vec::new();
			for (i, lyric) in lyrics.iter().enumerate() {
				notes.push(SongNote { start: i as f64, len: 1.0, key: 60, lyric: lyric.to_string() });
			}
			song.score.replace(&[], notes);
			let screen = Screen::new(900.0, 44.0, 1.0);
			let mut b = Bench { bar: LyricsBar::default(), roll: Roll::default(), song: RwLock::new(song), screen };
			b.with(|screen, draw| screen.frame(vec![], draw));
			b
		}

		fn with(&mut self, act: impl FnOnce(&mut Screen, &mut dyn FnMut(&mut Ui))) {
			let (bar, roll, song) = (&mut self.bar, &mut self.roll, &self.song);
			act(&mut self.screen, &mut |ui| {
				roll.refresh(song);
				bar.ui(ui, RECT, roll, song);
			});
		}

		fn type_text(&mut self, text: &str) {
			self.with(|screen, draw| {
				screen.click(pos2(300.0, 22.0), draw);
				screen.hold(egui::Modifiers { ctrl: true, command: true, ..Default::default() });
				screen.key(Key::A, draw);
				screen.hold(egui::Modifiers::NONE);
				screen.type_text(text, draw);
			});
		}

		fn apply(&mut self) { self.with(|screen, draw| screen.click(pos2(850.0, 22.0), draw)); }

		fn lyrics(&self) -> Vec<String> { self.song.read().score.notes().iter().map(|n| n.lyric.clone()).collect() }
	}

	#[test]
	fn the_bar_shows_the_selected_lyrics() {
		let mut b = Bench::new(&["morning", "-", "light"]);
		assert_eq!(b.bar.text, "morning - light");
		b.roll.selected = vec![0, 2];
		b.with(|screen, draw| screen.frame(vec![], draw));
		assert_eq!(b.bar.text, "morning light");
	}

	#[test]
	fn apply_puts_the_words_on_the_notes() {
		let mut b = Bench::new(&["la", "la", "la"]);
		b.type_text("morning - light");
		b.apply();
		assert_eq!(b.lyrics(), ["morning", "-", "light"]);
		assert!(!b.bar.is_typed);
	}

	#[test]
	fn typed_words_wait_for_a_selection() {
		let mut b = Bench::new(&["la", "la", "la"]);
		b.type_text("new");
		b.roll.selected = vec![1];
		b.with(|screen, draw| screen.key(Key::Enter, draw));
		assert_eq!(b.lyrics(), ["la", "new", "la"]);
	}

	#[test]
	fn leftover_words_stay_in_the_bar() {
		let mut b = Bench::new(&["la", "la"]);
		b.type_text("one two three four");
		b.apply();
		assert_eq!((b.lyrics(), b.bar.text.as_str()), (vec!["one".to_string(), "two".into()], "three four"));
		let message = "2 words left over: add notes for them";
		assert!(b.screen.texts().iter().any(|t| t == message), "{:?}", b.screen.texts());
	}
}
