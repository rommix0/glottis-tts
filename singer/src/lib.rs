/*

GLOTTIS SINGER

the singing plugin, as VST3 and CLAP: notes and lyrics from its own window,
sung along with the DAW, and sent out as MIDI for other instruments to play
along. it can sing through the DAW's audio too, the main
input or the sidechain in place of its glottal pulse and the sidechain in place
of its noise. it comes as two plugins, the same but for how a DAW files them: an
instrument, and an effect for DAWs that feed audio only to effects.

*/
mod draft;
mod editor;
mod input;
mod midi;
mod params;
mod planner;
mod playback;
mod resample;
mod score;
#[cfg(test)]
mod test_alloc;
#[cfg(test)]
mod test_host;
#[cfg(test)]
mod test_screen;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use nice_plug::midi::{Channel, Key, VoiceID};
use nice_plug::prelude::*;
use nice_plug_egui::EguiEditor;
use editor::SingerApp;
use midi::{Midi, MidiOut};
use params::{SingerParams, gain};
use planner::{Planner, Shared};
use playback::{Delivery, Playback, Position};

// EFFECT picks which of the two plugins it is
pub struct GlottisSinger<const EFFECT: bool> {
	params:   Arc<SingerParams>,
	shared:   Arc<Shared>,
	playback: Option<Playback>,		// from activate() on
	offline:  bool,
	midi:     MidiOut,
	rate:     f64,
}

type Instrument = GlottisSinger<false>;
type Effect = GlottisSinger<true>;

impl<const EFFECT: bool> Default for GlottisSinger<EFFECT> {
	fn default() -> Self {
		let params = Arc::new(SingerParams::default());
		let shared = Arc::new(Shared::new(params.song.clone()));
		GlottisSinger {
			params,
			shared,
			playback: None,
			offline: false,
			midi: MidiOut::default(),
			rate: 44100.0,
		}
	}
}

impl<const EFFECT: bool> Plugin for GlottisSinger<EFFECT> {
	const NAME: &'static str = if EFFECT { "Glottis Singer FX" } else { "Glottis Singer" };
	const VENDOR: &'static str = env!("CARGO_PKG_AUTHORS");
	const URL: &'static str = env!("CARGO_PKG_REPOSITORY");
	const EMAIL: &'static str = "";
	const VERSION: &'static str = env!("CARGO_PKG_VERSION");
	// the inputs to sing through
	const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
		AudioIOLayout {
			main_input_channels: NonZeroU32::new(2),
			main_output_channels: NonZeroU32::new(2),
			aux_input_ports: &[new_nonzero_u32(2)],
			names: PortNames {
				aux_inputs: &["Noise"],
				..PortNames::const_default()
			},
			..AudioIOLayout::const_default()
		},
	];
	const SAMPLE_ACCURATE_AUTOMATION: bool = true;
	const MIDI_OUTPUT: MidiConfig = MidiConfig::Basic;

	type Editor = EguiEditor<SingerApp>;
	type SysExMessage = ();
	type BackgroundTask = ();

	fn params(&self) -> Arc<dyn Params> { self.params.clone() }

	fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<EguiEditor<SingerApp>> {
		editor::create(self.params.clone(), self.shared.clone())
	}

	fn activate(
		&mut self, _layout: &AudioIOLayout, config: &BufferConfig, _context: &mut impl ActivateContext<Self>
	) -> bool {
		let rate = config.sample_rate as f64;
		let max_block = config.max_buffer_size as usize;
		match &mut self.playback {
			// the plan is kept: a DAW may do this right before an export
			Some(playback) => playback.set_rate(rate, max_block),
			None => {
				let planner = Planner::start(self.shared.clone());
				self.playback = Some(Playback::new(planner, self.shared.clone(), rate, max_block));
			}
		}
		self.rate = rate;
		self.offline = config.process_mode == ProcessMode::Offline;
		true
	}

	fn reset(&mut self) {
		if let Some(playback) = &mut self.playback { playback.reset(); }
	}

	fn process(
		&mut self, buffer: &mut Buffer, aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>
	) -> ProcessStatus {
		let Some(playback) = &mut self.playback else { return ProcessStatus::Error("not activated"); };
		// the main input comes in the buffer the voice is written to: heard before it is
		let main = buffer.as_slice_immutable();
		let side = aux.inputs.first().map_or(&[][..], |sidechain| sidechain.as_slice_immutable());
		playback.hear(main, side, buffer.samples());
		let Some((mono, others)) = buffer.as_slice().split_first_mut() else { return ProcessStatus::Normal; };
		let transport = context.transport();
		// bypassed, it stops as if the DAW had: the voice fades out and the note sent out ends
		let pos = Position {
			playing: transport.playing && !self.params.bypass.value(),
			beats: transport.pos_beats(),
			bpm: transport.tempo,
			offline: self.offline,
		};
		self.shared.playhead.store(pos.beats.unwrap_or(f64::NAN), Ordering::Relaxed);
		self.shared.bar.store(beats_in_bar(transport), Ordering::Relaxed);
		let params = &self.params;
		playback.render(pos, mono, |samples| Delivery {
			voice: params.voice_at(samples as u32),
			expression: params.expression_at(samples as u32),
			style: params.style(),
			sources: params.sources(),
		});
		self.midi.block(pos, mono.len(), self.rate, playback.notes(), &mut |timing, event| {
			let (voice_id, channel) = (VoiceID::Wildcard, Channel::Number(0));
			let event = match event {
				Midi::On(key) => NoteEvent::NoteOn { timing, voice_id, channel, key: Key::Number(key), velocity: VELOCITY },
				Midi::Off(key) => NoteEvent::NoteOff { timing, voice_id, channel, key: Key::Number(key), velocity: 0.0 },
			};
			// a DAW that takes no MIDI from it has nowhere to put it, and that is fine
			let _ = context.try_send_event(event);
		});
		for x in mono.iter_mut() { *x *= gain(params.volume.smoothed.next()); }
		for other in others { other.copy_from_slice(mono); }
		ProcessStatus::KeepAlive
	}
}

// the score has no loudness for a note: all are sent alike
const VELOCITY: f32 = 0.8;

// a beat is a quarter note, whatever the time signature counts in
fn beats_in_bar(transport: &Transport) -> f64 {
	match (transport.time_sig_numerator, transport.time_sig_denominator) {
		(Some(count), Some(unit)) if count > 0 && unit > 0 => count as f64 * 4.0 / unit as f64,
		_ => 4.0,
	}
}

impl<const EFFECT: bool> ClapPlugin for GlottisSinger<EFFECT> {
	const CLAP_ID: &'static str = if EFFECT { "com.glottis.singer.fx" } else { "com.glottis.singer" };
	const CLAP_DESCRIPTION: Option<&'static str> = Some(env!("CARGO_PKG_DESCRIPTION"));
	const CLAP_MANUAL_URL: Option<&'static str> = None;
	const CLAP_SUPPORT_URL: Option<&'static str> = None;
	const CLAP_FEATURES: &'static [ClapFeature] = if EFFECT {
		&[ClapFeature::AudioEffect, ClapFeature::Synthesizer]
	} else {
		&[ClapFeature::Instrument, ClapFeature::Synthesizer]
	};
}

impl<const EFFECT: bool> Vst3Plugin for GlottisSinger<EFFECT> {
	const VST3_CLASS_ID: [u8; 16] = if EFFECT { *b"GlottisSingerFx1" } else { *b"GlottisSingerV1_" };
	// a DAW files a plugin with Instrument among its categories as an instrument only
	const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = if EFFECT {
		&[Vst3SubCategory::Fx, Vst3SubCategory::Synth]
	} else {
		&[Vst3SubCategory::Instrument, Vst3SubCategory::Synth]
	};
}

nice_export_clap!(Instrument, Effect);
nice_export_vst3!(Instrument, Effect);
