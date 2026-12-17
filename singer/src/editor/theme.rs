/*

THE LOOK

colours, fonts and sizes of the window. the fonts are the ones Windows has.

*/
use std::path::PathBuf;
use egui::{
	Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Stroke, Visuals,
};

const fn rgb(hex: u32) -> Color32 { Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8) }

pub const BACKGROUND: Color32 = rgb(0x101116);
pub const BAR:        Color32 = rgb(0x14161d);
pub const PANEL:      Color32 = rgb(0x181a22);
pub const CONTROL:    Color32 = rgb(0x1d1f27);
pub const BORDER:     Color32 = rgb(0x272a35);
pub const EDGE:       Color32 = rgb(0x2d3140);		// a stronger border
pub const TRACK:      Color32 = rgb(0x2a2e3b);
pub const TEXT:       Color32 = rgb(0xe8e9ee);
pub const TEXT_2:     Color32 = rgb(0xc9cdd9);
pub const MUTED:      Color32 = rgb(0x9aa0b2);
pub const ACCENT:     Color32 = rgb(0xffb347);
pub const ACCENT_TINT: Color32 = rgb(0x2a2112);
pub const WARNING:    Color32 = rgb(0xff7a70);
pub const ON_ACCENT:  Color32 = rgb(0x1a1204);
pub const ROLL:       Color32 = rgb(0x13151b);
pub const BLACK_ROW:  Color32 = rgb(0x101218);
pub const ROW_LINE:   Color32 = rgb(0x20232c);
pub const BAR_LINE:   Color32 = rgb(0x454b60);
pub const NOTE:       Color32 = rgb(0x343a52);
pub const NOTE_EDGE:  Color32 = rgb(0x4a5173);
pub const NOTE_SELECTED_EDGE: Color32 = rgb(0xffd08a);
pub const FRAME:      Color32 = Color32::from_rgba_premultiplied(0x26, 0x1b, 0x0b, 0x26);	// the accent, thinly
pub const PLAYHEAD:   Color32 = rgb(0x4fd1c5);
pub const KNOB:       Color32 = rgb(0x232632);
pub const KNOB_EDGE:  Color32 = rgb(0x343949);
pub const POINTER:    Color32 = rgb(0xf3f4f8);

const BOLD: &str = "bold";

pub fn plain(size: f32) -> FontId { FontId::new(size, FontFamily::Proportional) }

pub fn bold(size: f32) -> FontId { FontId::new(size, FontFamily::Name(BOLD.into())) }

pub fn mono(size: f32) -> FontId { FontId::new(size, FontFamily::Monospace) }

// the fonts, None if Windows has neither the plain nor the fixed-width one
pub fn fonts() -> Option<FontDefinitions> {
	let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
	let folder = PathBuf::from(windows).join("Fonts");
	let mut fonts = FontDefinitions::empty();
	let families = [
		(FontFamily::Proportional, ["segoeui.ttf", "consola.ttf"]),
		(FontFamily::Monospace, ["consola.ttf", "segoeui.ttf"]),
		(FontFamily::Name(BOLD.into()), ["seguisb.ttf", "segoeui.ttf"]),
	];
	for (family, files) in families {
		let mut found = Vec::new();
		for file in files {
			if !fonts.font_data.contains_key(file) {
				let Ok(data) = std::fs::read(folder.join(file)) else { continue };
				fonts.font_data.insert(file.into(), FontData::from_owned(data).into());
			}
			found.push(file.to_string());
		}
		if found.is_empty() { return None; }
		fonts.families.insert(family, found);
	}
	Some(fonts)
}

pub fn apply(ctx: &Context, fonts: FontDefinitions) {
	ctx.set_fonts(fonts);
	let mut visuals = Visuals::dark();
	visuals.panel_fill = BACKGROUND;
	visuals.window_fill = PANEL;
	visuals.window_stroke = Stroke::new(1.0, EDGE);
	visuals.override_text_color = Some(TEXT);
	visuals.selection.bg_fill = ACCENT.gamma_multiply(0.35);
	visuals.selection.stroke = Stroke::new(1.0, ACCENT);
	ctx.set_visuals(visuals);
}
