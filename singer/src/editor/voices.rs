/*

THE VOICE LIST

the engine's voices. picking one sets the ten controls to its numbers; it
stays marked for as long as they match. the switch between singing and
rapping is under it.

*/
use glottis::VOICES;
use nice_plug::prelude::ParamSetter;
use egui::{Align2, Rect, Ui, pos2, vec2};
use super::{theme, widgets};
use crate::params::SingerParams;

const NAMES: [&str; VOICES.len()] =
	["Male", "Large head", "Female", "Child", "Giant", "Deep, tiny head", "Pulled apart", "Shaky"];

pub fn list(ui: &Ui, rect: Rect, setter: &ParamSetter, params: &SingerParams) {
	let colors = theme::colors(ui);
	let picked = params.picked();
	for (i, (name, voice)) in NAMES.iter().zip(&VOICES).enumerate() {
		let top = rect.top() + i as f32 * (widgets::CONTROL_HEIGHT + 4.0);
		let row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), widgets::CONTROL_HEIGHT));
		if widgets::plate(ui, row, name, picked == Some(i)).clicked() { params.pick_voice(setter, i); }
		let numbers = format!("F1 {:.0} · tilt {:.0}", voice.f1, voice.rd);
		let x = row.left() + 12.0;
		ui.painter().text(pos2(x, row.top() + 5.0), Align2::LEFT_TOP, name, theme::bold(14.0), colors.text);
		ui.painter().text(pos2(x, row.bottom() - 5.0), Align2::LEFT_BOTTOM, numbers, theme::mono(11.0), colors.muted);
		let right = pos2(row.right() - 12.0, row.center().y);
		ui.painter().text(right, Align2::RIGHT_CENTER, i, theme::mono(12.0), colors.muted);
	}
}

pub fn style_switch(ui: &Ui, rect: Rect, setter: &ParamSetter, params: &SingerParams) {
	let sing = rect.with_max_x(rect.center().x - 2.0);
	let rap = rect.with_min_x(rect.center().x + 2.0);
	for (half, name, raps) in [(sing, "Sing", false), (rap, "Rap", true)] {
		let is_on = params.rap.value() == raps;
		if widgets::button(ui, half, name, is_on).clicked() && !is_on {
			setter.begin_set_parameter(&params.rap);
			setter.set_parameter(&params.rap, raps);
			setter.end_set_parameter(&params.rap);
		}
	}
}
