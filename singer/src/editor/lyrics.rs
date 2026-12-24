/*

THE LYRICS BAR

the lyrics of the selected notes, or of all of them, in one line. Apply puts
one word on each note in order, and Make notes adds new notes for them. what
is typed stays until it is used, so notes can be selected for it meanwhile;
escape brings the notes' own lyrics back. the switch says which language the
song is in.

*/
use egui::{Align, Align2, Frame, Key, Rect, Sense, TextEdit, Ui, pos2, vec2};
use parking_lot::RwLock;
use glottis::{Language, Singer};
use super::roll::{HostTime, Roll};
use super::{theme, widgets};
use crate::draft;
use crate::score::{LINE_END, SPACE, SavedSong};

const APPLY_WIDTH: f32 = 130.0;
const MAKE_WIDTH:  f32 = 100.0;
const LANGUAGE_WIDTH: f32 = 140.0;
const LANGUAGES: [(&str, Language); 2] = [("English", Language::English), ("Spanish", Language::Spanish)];
const HINT: &str = "word = new word  \u{b7}  - = next syllable or hold";

#[derive(Default)]
pub struct LyricsBar {
	text:     String,
	is_typed: bool,			// not the notes' own lyrics
	left:     usize,		// words the last Apply had no notes for
}
impl LyricsBar {
	pub fn ui(&mut self, ui: &mut Ui, rect: Rect, roll: &mut Roll, song: &RwLock<SavedSong>, time: HostTime) {
		let colors = theme::colors(ui);
		let notes = if roll.selected.is_empty() { (0..roll.seen.notes().len()).collect() } else { roll.selected.clone() };
		if !self.is_typed { self.text = lyrics(roll, &notes); }

		let name = widgets::caption(ui, rect.left_center(), Align2::LEFT_CENTER, "LYRICS");
		let apply = rect.with_min_x(rect.right() - APPLY_WIDTH);
		let make = Rect::from_min_max(pos2(apply.left() - 8.0 - MAKE_WIDTH, rect.top()), apply.left_bottom() - vec2(8.0, 0.0));
		let hint = match self.left {
			0 => HINT.to_string(),
			1 => "1 word left over: Make notes adds one".to_string(),
			n => format!("{} words left over: Make notes adds them", n),
		};
		let color = if self.left > 0 { colors.accent_text } else { colors.muted };
		let right = pos2(make.left() - 16.0, rect.center().y);
		let hint = ui.painter().text(right, Align2::RIGHT_CENTER, hint, theme::plain(12.0), color);

		let switch = Rect::from_min_size(pos2(name.right() + 12.0, rect.top()), vec2(LANGUAGE_WIDTH, rect.height()));
		self.language(ui, switch, roll, song);
		let place = Rect::from_min_max(pos2(switch.right() + 8.0, rect.top()), pos2(hint.left() - 16.0, rect.bottom()));
		let is_entered = self.field(ui, place);
		let tip = "Add a note for each syllable of the typed lyrics, after the last note or at the playhead. \
			A / or a punctuation mark ends a phrase.";
		let is_made = widgets::button(ui, make, "Make notes", false).on_hover_text(tip).clicked();
		// without notes there is nothing to apply lyrics to
		if is_made || is_entered && notes.is_empty() {
			self.make(ui, roll, song, time.bar);
		} else if widgets::plate(ui, apply, "Apply to notes", false).clicked() || is_entered {
			self.apply(ui, roll, song, &notes);
		}
		ui.painter().rect_filled(apply, 8.0, colors.accent);
		let ink = colors.on_accent;
		ui.painter().text(apply.center(), Align2::CENTER_CENTER, "Apply to notes", theme::bold(13.0), ink);
	}

	fn language(&self, ui: &mut Ui, place: Rect, roll: &mut Roll, song: &RwLock<SavedSong>) {
		let on = LANGUAGES.iter().position(|l| l.1 == roll.seen.language).unwrap_or(0);
		let (r, clicked) = widgets::buttons(ui, place, "Language", &LANGUAGES.map(|l| l.0), on);
		r.on_hover_text("The language the whole song is sung in. In Spanish, vowels that meet in words joined with _ \
			share a note: te_amo takes two.");
		let Some(i) = clicked else { return };
		let selected = roll.selected.clone();
		roll.edit(song, |score| {
			score.language = LANGUAGES[i].1;
			selected
		});
		// an undo right after is the roll's
		ui.memory_mut(|m| m.request_focus(Roll::id()));
	}

	// true when enter was pressed in it
	fn field(&mut self, ui: &mut Ui, place: Rect) -> bool {
		let colors = theme::colors(ui);
		// the whole plate takes a click, not just the line of text in it
		let plate = ui.interact(place, ui.id().with("lyrics plate"), Sense::click());
		ui.painter().rect_filled(place, 8.0, colors.control);
		let line = Rect::from_center_size(place.center(), vec2(place.width() - 24.0, 20.0));
		let id = ui.id().with("lyrics field");
		if ui.memory(|m| m.has_focus(id)) { widgets::join_pasted_lines(ui, &format!(" {} ", LINE_END)); }
		let field = TextEdit::singleline(&mut self.text).id(id).font(theme::mono(14.0)).frame(Frame::NONE).margin(0.0);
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
		self.left = left.iter().filter(|word| *word != LINE_END).count();
		self.is_typed = self.left > 0;
	}

	// only for what is typed: the notes' own lyrics have their notes
	fn make(&mut self, ui: &Ui, roll: &mut Roll, song: &RwLock<SavedSong>, bar: f64) {
		if !self.is_typed { return; }
		let (start, key) = roll.free_place(bar);
		let mut singer = Singer::new();
		singer.set_language(roll.seen.language);
		let notes = draft::notes(&self.text, start, bar, key, |word| singer.syllables(word));
		if notes.is_empty() { return; }
		roll.add(song, notes);
		ui.memory_mut(|m| m.request_focus(Roll::id()));
		*self = LyricsBar::default();
	}
}

fn lyrics(roll: &Roll, notes: &[usize]) -> String {
	let mut lyrics = Vec::new();
	for &i in notes {
		let words: Vec<&str> = roll.seen.notes()[i].lyric.split_whitespace().collect();
		lyrics.push(words.join(SPACE));
	}
	lyrics.join(" ")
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
				notes.push(SongNote::new(i as f64, 1.0, 60, lyric));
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
				bar.ui(ui, RECT, roll, song, HostTime { playhead: None, bpm: 120.0, bar: 4.0 });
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

		fn make(&mut self) {
			let place = self.screen.place_of("Make notes").unwrap();
			self.with(|screen, draw| screen.click(place, draw));
		}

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
	fn applying_unchanged_lyrics_changes_nothing() {
		let mut b = Bench::new(&["good morning", "light"]);
		assert_eq!(b.bar.text, "good_morning light");
		b.apply();
		assert_eq!((b.lyrics(), b.bar.left), (vec!["good morning".to_string(), "light".into()], 0));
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
		let message = "2 words left over: Make notes adds them";
		assert!(b.screen.texts().iter().any(|t| t == message), "{:?}", b.screen.texts());
		b.make();
		assert_eq!(b.lyrics(), ["one", "two", "three", "four"]);
		// after the last note, on the next bar
		assert_eq!((b.song.read().score.notes()[2].start, b.roll.selected.clone()), (4.0, vec![2, 3]));
		assert!(!b.bar.is_typed && b.bar.left == 0);
	}

	#[test]
	fn pasted_lines_become_phrases() {
		let mut b = Bench::new(&[]);
		b.type_text("Twinkle, star\r\n\r\nhow I\n");
		assert_eq!(b.bar.text, "Twinkle, star / how I");
		// enter makes the notes when there are none to apply it to
		b.with(|screen, draw| screen.key(Key::Enter, draw));
		assert_eq!(b.lyrics(), ["Twinkle", "-", "star", "how", "I"]);
		let starts: Vec<f64> = b.song.read().score.notes().iter().map(|n| n.start).collect();
		assert_eq!(starts, [0.0, 0.5, 2.0, 4.0, 4.5]);
	}

	#[test]
	fn spanish_lyrics_make_spanish_notes() {
		let mut b = Bench::new(&["la"]);
		b.roll.selected = vec![0];
		let place = b.screen.place_of("Spanish").unwrap();
		b.with(|screen, draw| screen.click(place, draw));
		assert_eq!((b.song.read().score.language, b.roll.selected.clone()), (Language::Spanish, vec![0]));
		b.type_text("te_amo niña");
		b.make();
		assert_eq!(b.lyrics(), ["la", "te amo", "-", "niña", "-"]);
	}

	#[test]
	fn the_notes_own_lyrics_make_no_notes() {
		let mut b = Bench::new(&["morning", "-"]);
		b.make();
		assert_eq!(b.lyrics(), ["morning", "-"]);
	}
}
