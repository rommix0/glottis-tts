/*

THE WINDOW

the voices on the left, the piano roll in the middle, the controls on the
right and the lyrics below. it keeps nothing about the song: every frame reads
it from what the planner reads too.

*/
pub mod theme;
mod about;
mod emblem;
mod look;
mod lyrics;
mod roll;
mod voices;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::dpi::{LogicalSize, PhysicalSize};
use nice_plug::editor::{ResizeHint, SizeConstraints};
use nice_plug::prelude::*;
use egui::{Align2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use nice_plug_egui::{
	EguiEditor, EguiEditorState, EguiNiceSettings, Frame, KeyCapture, NiceEguiApp, RepaintNotifier, baseview,
	create_egui_editor,
};
use look::LookMenu;
use lyrics::LyricsBar;
use roll::{HostTime, Roll, Sung};
use crate::params::SingerParams;
use crate::planner::Shared;

const SIZE:     (f32, f32) = (1200.0, 750.0);
const MIN_SIZE: (f32, f32) = (1000.0, 700.0);		// tall enough for the voice and noise switches
const REDRAW: Duration = Duration::from_millis(33);		// for the playhead and automation
const BAR:   f32 = 60.0;
const GAP:   f32 = 12.0;
const INSET: f32 = 16.0;		// of a panel's contents
const LEFT:  f32 = 220.0;
const RIGHT: f32 = 300.0;
const SOURCE_CAPTION: f32 = 56.0;		// room for the caption left of the voice and noise switches

pub struct SingerApp {
	params:  Arc<SingerParams>,
	shared:  Arc<Shared>,
	fonts:   egui::FontDefinitions,
	context: Option<GuiContext>,	// from build() on
	roll:    Roll,
	lyrics:  LyricsBar,
	look:    LookMenu,
}

#[cfg(windows)]
fn system_dpi() -> u32 {
	#[link(name = "user32")]
	unsafe extern "system" {
		safe fn GetDpiForSystem() -> u32;
	}
	GetDpiForSystem()
}

// the desktop's setting, which the window goes by too
#[cfg(target_os = "linux")]
fn system_dpi() -> u32 {
	let setting = || {
		let (display, _) = x11rb::connect(None).ok()?;
		x11rb::resource_manager::new_from_default(&display).ok()?.get_value("Xft.dpi", "").ok()?
	};
	setting().unwrap_or(96)
}

// in pixels: the DAW asks for the size before there is a window to know its display's scale, and makes room for
// that and no more
fn window_size(dpi: u32) -> PhysicalSize<u32> {
	LogicalSize::new(SIZE.0, SIZE.1).to_physical(dpi as f64 / 96.0)
}

pub fn create(params: Arc<SingerParams>, shared: Arc<Shared>) -> Option<EguiEditor<SingerApp>> {
	let app = SingerApp::new(params, shared, look::file())?;
	let state = EguiEditorState::from_size(window_size(system_dpi()), 1.0);
	let min_size = Some(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1));
	let resize = ResizeHint {
		can_resize: true,
		can_resize_horizontally: true,
		can_resize_vertically: true,
		size_constraints: SizeConstraints::Logical { min_size, max_size: None },
		..ResizeHint::default()
	};
	let settings = EguiNiceSettings::new().with_tile("Glottis Singer").with_resize_hint(resize);
	create_egui_editor(state, RepaintNotifier::new(), settings, app)
}

impl NiceEguiApp for SingerApp {
	fn build(
		&mut self, ctx: egui::Context, context: GuiContext, _frame: &mut Frame
	) -> Result<(), baseview::HandlerError> {
		ctx.set_fonts(self.fonts.clone());
		self.look.load(&ctx);
		self.restore_size(&ctx);
		self.context = Some(context);
		Ok(())
	}

	fn resized(&mut self, size: baseview::WindowSize) {
		*self.params.window.write() = Some((size.logical.width as f32, size.logical.height as f32));
	}

	fn ui(&mut self, ui: &mut Ui, frame: &mut Frame) {
		let Some(context) = self.context.clone() else { return };
		self.draw(ui, &context.param_setter());
		frame.set_key_capture(captured_keys(ui.memory(|m| m.focused())));
		ui.ctx().request_repaint_after(REDRAW);
	}
}

// the keys the DAW doesn't get: all of them while text is typed, else only those the roll uses, so that space still
// plays
fn captured_keys(focused: Option<egui::Id>) -> KeyCapture {
	// the letters go with ctrl, with shift or caps lock or not
	const ROLL_KEYS: [&str; 20] = [
		"Delete", "Backspace", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight",
		"a", "c", "d", "v", "x", "y", "z", "A", "C", "D", "V", "X", "Y", "Z",
	];
	match focused {
		Some(id) if id == Roll::id() => {
			KeyCapture::CaptureKeys(ROLL_KEYS.iter().filter_map(|key| key.parse().ok()).collect())
		}
		Some(_) => KeyCapture::CaptureAll,
		None => KeyCapture::IgnoreAll,
	}
}

// a panel. returns where its contents go
fn panel(ui: &Ui, rect: Rect) -> Rect {
	let colors = theme::colors(ui);
	ui.painter().rect(rect, 10.0, colors.panel, Stroke::new(1.0, colors.border), StrokeKind::Inside);
	rect.shrink(INSET)
}

fn named_panel(ui: &Ui, rect: Rect, name: &str) -> Rect {
	let inside = panel(ui, rect);
	widgets::caption(ui, inside.left_top(), Align2::LEFT_TOP, name);
	inside.with_min_y(inside.top() + 26.0)
}

impl SingerApp {
	fn new(params: Arc<SingerParams>, shared: Arc<Shared>, look_file: Option<PathBuf>) -> Option<SingerApp> {
		Some(SingerApp {
			params,
			shared,
			fonts: theme::fonts()?,
			context: None,
			roll: Roll::default(),
			lyrics: LyricsBar::default(),
			look: LookMenu::new(look_file),
		})
	}

	// the DAW opens the window at the size it had before the project was loaded: ask for the one saved with it. one
	// saved by an older version can be under today's smallest
	fn restore_size(&self, ctx: &egui::Context) {
		if let Some((width, height)) = *self.params.window.read() {
			let size = vec2(width.max(MIN_SIZE.0), height.max(MIN_SIZE.1));
			ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
		}
	}

	fn draw(&mut self, ui: &mut Ui, setter: &ParamSetter) {
		let colors = theme::colors(ui);
		let edits = self.roll.edits;
		self.roll.refresh(&self.shared.song);
		let all = ui.ctx().content_rect();
		ui.painter().rect_filled(all, 0.0, colors.background);
		let top = all.with_max_y(all.top() + BAR);
		let bottom = all.with_min_y(all.bottom() - BAR);
		let body = Rect::from_min_max(top.left_bottom(), bottom.right_top()).shrink(GAP);
		let left = body.with_max_x(body.left() + LEFT);
		let right = body.with_min_x(body.right() - RIGHT);
		let middle = Rect::from_min_max(pos2(left.right() + GAP, body.top()), pos2(right.left() - GAP, body.bottom()));

		self.draw_top(ui, top, setter);
		let voice = named_panel(ui, left, "VOICE");
		voices::list(ui, voice, setter, &self.params);
		let style = voice.with_min_y(voice.bottom() - widgets::CONTROL_HEIGHT);
		widgets::switch(ui, style, setter, &self.params.rap, ["Sing", "Rap"]);
		// rapping goes by the speech's pitch, which drawing doesn't change
		let shown = self.shared.shown.read().clone().filter(|_| !self.params.rap.value());
		let sung = shown.as_deref().map(|pitch| Sung { pitch, expression: self.params.expression.value() / 100.0 });
		self.roll.ui(ui, panel(ui, middle), &self.shared.song, self.time(), sung);
		let controls = named_panel(ui, right, "VOCAL TRACT & SOURCE");
		self.draw_controls(ui, controls, setter);
		bar(ui, bottom, bottom.top());
		let time = self.time();
		self.lyrics.ui(ui, bottom.shrink2(vec2(20.0, 8.0)), &mut self.roll, &self.shared.song, time);
		if self.roll.edits != edits { self.params.note_edit(setter); }
	}

	fn draw_top(&mut self, ui: &Ui, rect: Rect, setter: &ParamSetter) {
		let colors = theme::colors(ui);
		bar(ui, rect, rect.bottom());
		let middle = rect.center().y;
		about::button(ui, rect);

		let mut right = rect.right() - 20.0;
		let look = Rect::from_min_size(
			pos2(right - look::BUTTON_WIDTH, middle - widgets::CONTROL_HEIGHT / 2.0),
			vec2(look::BUTTON_WIDTH, widgets::CONTROL_HEIGHT),
		);
		self.look.button(ui, look);
		right = look.left() - 24.0;
		for (name, param, home) in [("OUT", &self.params.volume, 0.0), ("EXPRESSION", &self.params.expression, 100.0)] {
			let slider = Rect::from_min_size(
				pos2(right - 130.0, middle - widgets::CONTROL_HEIGHT / 2.0), vec2(130.0, widgets::CONTROL_HEIGHT)
			);
			widgets::small_slider(ui, slider, setter, param, home);
			let caption = widgets::caption(ui, pos2(slider.left() - 8.0, middle), Align2::RIGHT_CENTER, name);
			right = caption.left() - 24.0;
		}
		if let Some((text, color)) = self.status(&colors) {
			let at = pos2(right, middle);
			ui.painter().text(at, Align2::RIGHT_CENTER, text, theme::plain(13.0), color);
		}
	}

	fn time(&self) -> HostTime {
		HostTime {
			playhead: Some(self.shared.playhead.load(Ordering::Relaxed)).filter(|beat| beat.is_finite()),
			bpm: self.shared.bpm.load(Ordering::Relaxed),
			bar: self.shared.bar.load(Ordering::Relaxed),
		}
	}

	// what the person should know about the song
	fn status(&self, colors: &theme::Colors) -> Option<(&'static str, egui::Color32)> {
		if self.shared.failed.load(Ordering::Relaxed) {
			Some(("The song could not be planned", colors.warning))
		} else if self.shared.song.read().unread.is_some() {
			Some(("Part of this project could not be read", colors.warning))
		} else if self.shared.planning.load(Ordering::Relaxed) {
			Some(("planning...", colors.muted))
		} else {
			None
		}
	}

	fn draw_controls(&self, ui: &mut Ui, rect: Rect, setter: &ParamSetter) {
		const KNOBS_IN_A_ROW: usize = 3;
		const SLIDER_HEIGHT: f32 = 40.0;		// all of them fit over the switches in the smallest window
		let mut made = self.params.made_voice();
		let controls = self.params.controls();
		let (sliders, knobs) = controls.split_at(5);
		let mut y = rect.top();
		for (param, field) in sliders {
			let row = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), SLIDER_HEIGHT));
			widgets::slider(ui, row, setter, param, *field(&mut made));
			y = row.bottom();
		}
		y += 8.0;
		let size = vec2(rect.width() / KNOBS_IN_A_ROW as f32, widgets::KNOB_HEIGHT);
		for (i, (param, field)) in knobs.iter().enumerate() {
			let (column, row) = ((i % KNOBS_IN_A_ROW) as f32, (i / KNOBS_IN_A_ROW) as f32);
			let cell = Rect::from_min_size(pos2(rect.left() + column * size.x, y + row * (size.y + 10.0)), size);
			widgets::knob(ui, cell, setter, param, *field(&mut made));
		}
		// what the voice sings through, at the foot of the panel
		let noise = rect.with_min_y(rect.bottom() - widgets::CONTROL_HEIGHT);
		let voice = noise.translate(vec2(0.0, -widgets::CONTROL_HEIGHT - 4.0));
		for (row, name) in [(voice, "VOICE"), (noise, "NOISE")] {
			widgets::caption(ui, pos2(row.left(), row.center().y), Align2::LEFT_CENTER, name);
		}
		let buttons = |row: Rect| row.with_min_x(row.left() + SOURCE_CAPTION);
		widgets::choice(ui, buttons(voice), setter, &self.params.carrier)
			.on_hover_text("Sing with the glottis, or through the audio on the main input or the sidechain");
		widgets::switch(ui, buttons(noise), setter, &self.params.noise_in, ["Own", "Sidechain"])
			.on_hover_text("Breathe and hiss with the voice's own noise, or with the audio on the sidechain");
	}
}

// the bar at the top or bottom, with a line on the side of the body
fn bar(ui: &Ui, rect: Rect, line: f32) {
	let colors = theme::colors(ui);
	ui.painter().rect_filled(rect, 0.0, colors.bar);
	ui.painter().hline(rect.x_range(), line, Stroke::new(1.0, colors.border));
}

#[cfg(test)]
mod tests {
	use super::*;
	use glottis::Style;
	use nice_plug::editor::{Editor, EditorHandle};
	use crate::input::Carrier;
	use crate::score::SongNote;
	use crate::test_host::{Gesture, TestHost};
	use crate::test_screen::Screen;

	fn app() -> SingerApp {
		let params = Arc::new(SingerParams::default());
		let shared = Arc::new(Shared::new(params.song.clone()));
		SingerApp::new(params, shared, None).unwrap()
	}

	#[test]
	fn fonts_load() {
		let fonts = theme::fonts().unwrap();
		assert_eq!((fonts.families.len(), fonts.font_data.len()), (3, 3));
	}

	#[test]
	fn the_window_is_as_large_as_its_display_scales_it() {
		assert_eq!(window_size(96), PhysicalSize::new(1200, 750));
		assert_eq!(window_size(144), PhysicalSize::new(1800, 1125));
	}

	#[test]
	fn a_click_picks_a_voice() {
		let mut app = app();
		let host = TestHost::new();
		let mut screen = Screen::new(1200.0, 750.0, 1.0);
		// the third row of the list
		screen.click(pos2(100.0, 232.0), &mut |ui| app.draw(ui, &ParamSetter::new(&*host)));
		assert_eq!(app.params.picked(), Some(2));
	}

	#[test]
	fn the_switch_changes_between_singing_and_rapping() {
		let mut app = app();
		let host = TestHost::new();
		let mut screen = Screen::new(1200.0, 750.0, 1.0);
		screen.frame(vec![], &mut |ui| app.draw(ui, &ParamSetter::new(&*host)));
		let (sing, rap) = (screen.place_of("Sing").unwrap(), screen.place_of("Rap").unwrap());
		// the half that is on already does nothing
		let mut styles = Vec::new();
		for half in [sing, rap, rap, sing] {
			screen.click(half, &mut |ui| app.draw(ui, &ParamSetter::new(&*host)));
			styles.push((app.params.style(), host.gestures.lock().unwrap().len()));
		}
		assert_eq!(styles, [(Style::Sing, 0), (Style::Rap, 3), (Style::Rap, 3), (Style::Sing, 6)]);
	}

	#[test]
	fn each_sidechain_button_sets_only_its_own_source() {
		let clicked = |caption: &str| {
			let app = app();
			let host = TestHost::new();
			let mut screen = Screen::new(1200.0, 750.0, 1.0);
			let draw: &mut dyn FnMut(&mut Ui) = &mut |ui| {
				let rect = ui.max_rect();
				app.draw_controls(ui, rect, &ParamSetter::new(&*host));
			};
			screen.frame(vec![], draw);
			// the last button of the row
			let row = screen.place_of(caption).unwrap().y;
			screen.click(pos2(1190.0, row), draw);
			(app.params.carrier.value() == Carrier::Sidechain, app.params.noise_in.value())
		};
		assert_eq!((clicked("VOICE"), clicked("NOISE")), ((true, false), (false, true)));
	}

	#[test]
	fn an_arrow_key_in_the_roll_stays_there() {
		let mut app = app();
		let host = TestHost::new();
		let mut screen = Screen::new(1200.0, 750.0, 1.0);
		let draw: &mut dyn FnMut(&mut Ui) = &mut |ui| app.draw(ui, &ParamSetter::new(&*host));
		screen.click(pos2(500.0, 400.0), draw);
		for key in [egui::Key::ArrowLeft, egui::Key::Tab, egui::Key::ArrowUp, egui::Key::Space] { screen.key(key, draw); }
		// the note the click drew can still be deleted
		screen.key(egui::Key::Delete, draw);
		assert_eq!((app.params.style(), app.shared.song.read().score.notes().len()), (Style::Sing, 0));
	}

	#[test]
	fn the_host_hears_of_every_edit() {
		let mut app = app();
		let host = TestHost::new();
		let mut screen = Screen::new(1200.0, 750.0, 1.0);
		let edits = || host.gestures.lock().unwrap().iter().filter(|(_, gesture)| *gesture == Gesture::Set).count();
		let draw: &mut dyn FnMut(&mut Ui) = &mut |ui| app.draw(ui, &ParamSetter::new(&*host));
		screen.click(pos2(500.0, 400.0), draw);
		assert_eq!(edits(), 1);
		screen.frame(vec![], draw);
		assert_eq!(edits(), 1);
		screen.key(egui::Key::Delete, draw);
		assert_eq!(edits(), 2);
	}

	#[test]
	fn the_window_size_is_kept_and_asked_for_again() {
		let mut app = app();
		let ctx = egui::Context::default();
		app.restore_size(&ctx);
		let asked = |ctx: &egui::Context| {
			let mut output = ctx.run_ui(egui::RawInput::default(), |_| ());
			output.textures_delta.clear();
			let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
			// egui sends commands of its own too
			let sizes = commands.iter().filter(|c| matches!(c, egui::ViewportCommand::InnerSize(_)));
			sizes.cloned().collect::<Vec<_>>()
		};
		assert!(asked(&ctx).is_empty());
		let logical = LogicalSize::new(1400.0, 900.0);
		app.resized(baseview::WindowSize { physical: logical.to_physical(1.5), logical, scale_factor: 1.5 });
		assert_eq!(*app.params.window.read(), Some((1400.0, 900.0)));
		app.restore_size(&ctx);
		assert_eq!(asked(&ctx), [egui::ViewportCommand::InnerSize(vec2(1400.0, 900.0))]);
		*app.params.window.write() = Some((1000.0, 640.0));
		app.restore_size(&ctx);
		assert_eq!(asked(&ctx), [egui::ViewportCommand::InnerSize(vec2(MIN_SIZE.0, MIN_SIZE.1))]);
	}

	#[test]
	fn the_logo_opens_the_about_box_and_its_link() {
		let mut app = app();
		let host = TestHost::new();
		let mut screen = Screen::new(1200.0, 750.0, 1.0);
		let draw: &mut dyn FnMut(&mut Ui) = &mut |ui| app.draw(ui, &ParamSetter::new(&*host));
		screen.frame(vec![], draw);
		assert!(screen.place_of("Source on GitHub").is_none());
		screen.click(screen.place_of("GLOTTIS SINGER").unwrap(), draw);
		let link = screen.place_of("Source on GitHub").unwrap();
		// the link opens as the button comes up, so look at that frame
		screen.press(link, true, draw);
		screen.press(link, false, draw);
		assert_eq!(screen.opened().as_deref(), Some(env!("CARGO_PKG_REPOSITORY")));
	}

	#[test]
	fn the_window_says_what_is_wrong() {
		let mut app = app();
		let host = TestHost::new();
		let mut screen = Screen::new(1200.0, 750.0, 1.0);
		let unread = "Part of this project could not be read";
		screen.frame(vec![], &mut |ui| app.draw(ui, &ParamSetter::new(&*host)));
		assert!(!screen.texts().iter().any(|t| t == unread));
		// a project loaded while the window is open
		*app.shared.song.write() = "{nope".to_string().into();
		screen.frame(vec![], &mut |ui| app.draw(ui, &ParamSetter::new(&*host)));
		assert!(screen.texts().iter().any(|t| t == unread));
	}

	// writes images of the window to target/: cargo test picture -- --ignored
	#[test]
	#[ignore]
	fn picture_of_the_window() {
		let mut app = app();
		let host = TestHost::new();
		app.params.pick_voice(&ParamSetter::new(&*host), 2);
		let notes = [
			(0.5, 1.0, 63, "morning"), (1.5, 1.0, 64, "-"), (2.5, 1.0, 65, "light"), (3.5, 1.5, 63, "-"),
			(5.0, 1.0, 66, "sing"), (7.0, 1.0, 60, "-"), (8.0, 0.5, 59, "[[x]]"),
		];
		let note = |&(start, len, key, lyric): &(f64, f64, u8, &str)| SongNote::new(start, len, key, lyric);
		app.shared.song.write().score.replace(&[], notes.iter().map(note).collect());
		app.shared.playhead.store(4.3, Ordering::Relaxed);
		let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
		for (width, height, ppp) in [(1200.0, 750.0, 1.0), (1200.0, 750.0, 1.5), (1000.0, 700.0, 1.0)] {
			let mut screen = Screen::new(width, height, ppp);
			for _ in 0..3 { screen.frame(vec![], &mut |ui| app.draw(ui, &ParamSetter::new(&*host))); }
			screen.save(&folder.join(format!("window_{}_{}.ppm", width, ppp)));
		}
		let mut screen = Screen::new(1200.0, 750.0, 1.0);
		let draw: &mut dyn FnMut(&mut Ui) = &mut |ui| app.draw(ui, &ParamSetter::new(&*host));
		screen.click(pos2(1158.0, 30.0), draw);
		screen.click(screen.place_of("Light").unwrap(), draw);
		// the menu fades in
		for _ in 0..30 { screen.frame(vec![], draw); }
		screen.save(&folder.join("window_light.ppm"));
		screen.click(pos2(38.0, 30.0), draw);
		for _ in 0..30 { screen.frame(vec![], draw); }
		screen.save(&folder.join("window_about.ppm"));
	}

	// the pitch tool over a planned song, with a line being drawn: cargo test picture -- --ignored
	#[test]
	#[ignore]
	fn picture_of_the_pitch_tool() {
		let mut app = app();
		let host = TestHost::new();
		let notes = [(0.5, 1.0, 63, "morning"), (1.5, 1.0, 64, "-"), (2.5, 1.0, 65, "light"), (3.5, 2.5, 63, "sing")];
		let note = |&(start, len, key, lyric): &(f64, f64, u8, &str)| SongNote::new(start, len, key, lyric);
		app.shared.song.write().score.replace(&[], notes.iter().map(note).collect());
		let _planner = crate::planner::Planner::start(app.shared.clone());
		while app.shared.shown.read().is_none() { std::thread::sleep(Duration::from_millis(5)); }
		let mut screen = Screen::new(1200.0, 750.0, 1.0);
		let draw: &mut dyn FnMut(&mut Ui) = &mut |ui| app.draw(ui, &ParamSetter::new(&*host));
		screen.frame(vec![], draw);
		screen.click(screen.place_of("Pitch").unwrap(), draw);
		let light = screen.place_of("light").unwrap();
		screen.drag(light + vec2(20.0, -30.0), light + vec2(90.0, 10.0), draw);
		for _ in 0..3 { screen.frame(vec![], draw); }
		screen.save(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/window_pitch.ppm"));
	}

	#[test]
	fn ctrl_z_takes_back_the_language() {
		let mut app = app();
		let shared = app.shared.clone();
		let language = || shared.song.read().score.language;
		let host = TestHost::new();
		let mut screen = Screen::new(SIZE.0, SIZE.1, 1.0);
		let draw: &mut dyn FnMut(&mut Ui) = &mut |ui| app.draw(ui, &ParamSetter::new(&*host));
		screen.frame(vec![], draw);
		screen.click(screen.place_of("Spanish").unwrap(), draw);
		assert_eq!(language(), glottis::Language::Spanish);
		// the DAW is told the project changed
		assert!(!host.gestures.lock().unwrap().is_empty());
		screen.hold(egui::Modifiers { ctrl: true, command: true, ..Default::default() });
		screen.key(egui::Key::Z, draw);
		assert_eq!(language(), glottis::Language::English);
	}

	#[test]
	fn ctrl_z_takes_back_applied_lyrics() {
		let params = Arc::new(SingerParams::default());
		let shared = Arc::new(Shared::new(params.song.clone()));
		let note = SongNote::new(0.0, 1.0, 60, "la");
		shared.song.write().score.replace(&[], vec![note]);
		let lyric = || shared.song.read().score.notes()[0].lyric.clone();
		let mut app = SingerApp::new(params, shared.clone(), None).unwrap();
		let host = TestHost::new();
		let mut screen = Screen::new(SIZE.0, SIZE.1, 1.0);
		let draw: &mut dyn FnMut(&mut Ui) = &mut |ui| app.draw(ui, &ParamSetter::new(&*host));
		screen.frame(vec![], draw);
		screen.click(pos2(500.0, SIZE.1 - BAR / 2.0), draw);
		screen.type_text("st", draw);
		screen.key(egui::Key::Enter, draw);
		assert_ne!(lyric(), "la");
		screen.hold(egui::Modifiers { ctrl: true, command: true, ..Default::default() });
		screen.key(egui::Key::Z, draw);
		assert_eq!(lyric(), "la");
	}

	#[test]
	fn the_roll_takes_only_its_own_keys() {
		let has = |keys: &[&str]| {
			let KeyCapture::CaptureKeys(taken) = captured_keys(Some(Roll::id())) else { panic!("not a list") };
			keys.iter().all(|k| taken.contains(&k.parse().unwrap()))
		};
		assert!(has(&["Delete", "Backspace", "z", "Z", "c", "v", "d", "ArrowUp", "ArrowRight"]));
		assert!(!has(&[" "]) && !has(&["Enter"]) && !has(&["F5"]));
		assert!(matches!(captured_keys(None), KeyCapture::IgnoreAll));
		assert!(matches!(captured_keys(Some(egui::Id::new("a text field"))), KeyCapture::CaptureAll));
	}

	// the real window, with the graphics driver behind it: cargo test real_window -- --ignored
	#[test]
	#[ignore]
	fn real_window_until_it_is_closed() {
		let params = Arc::new(SingerParams::default());
		let shared = Arc::new(Shared::new(params.song.clone()));
		let editor = create(params, shared.clone()).unwrap();
		let _planner = crate::planner::Planner::start(shared);
		let spawned = editor.spawn(None, false, None, GuiContext::new(TestHost::new()), None).unwrap();
		spawned.handle.show(&spawned.window).unwrap();
		nice_plug_egui::EguiEditorHandle::run_until_closed(spawned.window).unwrap();
	}
}
