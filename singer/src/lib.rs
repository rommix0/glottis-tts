/*

GLOTTIS SINGER

the singing plugin, as VST3 and CLAP.

*/
mod playback;
mod planner;
mod resample;
mod score;
#[cfg(test)]
mod test_alloc;

use std::num::NonZeroU32;
use std::sync::Arc;
use nice_plug::prelude::*;

#[derive(Params, Default)]
struct SingerParams {}

#[derive(Default)]
pub struct GlottisSinger {
	params: Arc<SingerParams>,
}

impl Plugin for GlottisSinger {
	const NAME: &'static str = "Glottis Singer";
	const VENDOR: &'static str = "Anthony C. Bartman";
	const URL: &'static str = "https://github.com/rommix0/glottis-tts";
	const EMAIL: &'static str = "";
	const VERSION: &'static str = env!("CARGO_PKG_VERSION");
	const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
		main_input_channels: None,
		main_output_channels: NonZeroU32::new(2),
		..AudioIOLayout::const_default()
	}];
	const SAMPLE_ACCURATE_AUTOMATION: bool = true;

	type Editor = ();
	type SysExMessage = ();
	type BackgroundTask = ();

	fn params(&self) -> Arc<dyn Params> { self.params.clone() }

	fn process(
		&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, _context: &mut impl ProcessContext<Self>
	) -> ProcessStatus {
		for channel in buffer.as_slice() { channel.fill(0.0); }
		ProcessStatus::KeepAlive
	}
}

impl ClapPlugin for GlottisSinger {
	const CLAP_ID: &'static str = "com.glottis.singer";
	const CLAP_DESCRIPTION: Option<&'static str> = Some("Sings the notes and lyrics you draw");
	const CLAP_MANUAL_URL: Option<&'static str> = None;
	const CLAP_SUPPORT_URL: Option<&'static str> = None;
	const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Synthesizer];
}

impl Vst3Plugin for GlottisSinger {
	const VST3_CLASS_ID: [u8; 16] = *b"GlottisSingerV1_";
	const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth];
}

nice_export_clap!(GlottisSinger);
nice_export_vst3!(GlottisSinger);
