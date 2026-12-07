/*

BROWSER DEMO MODULE

the synthesizer for a web page, with no bindings library: the page writes
UTF-8 text (or a score) into text_buf, calls speak, sing or rap, and reads
the float samples at out_ptr, SAMPLE_RATE of them a second. a bad score
returns -1 and leaves the reason at message_ptr.

build it and copy it next to the page:

	cargo build --release --target wasm32-unknown-unknown
	copy target\wasm32-unknown-unknown\release\glottis_web.wasm to the site's glottis\ folder

*/
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use tts_synth::{_vtm::VOICES, SAMPLE_RATE, Singer, Speaker, SpeechSink, Style, parse_score};

// what the page and the module pass each other
struct Buffers {
	text:    Vec<u8>,	// text or score from the page
	out:     Vec<f32>,	// samples for the page
	message: String,	// why a score was refused
}

static mut BUFFERS: Buffers = Buffers { text: Vec::new(), out: Vec::new(), message: String::new() };

fn buffers() -> &'static mut Buffers {
	// a wasm module runs one call at a time on one thread, and no call keeps the reference past its return
	unsafe { &mut *(&raw mut BUFFERS) }
}

// collects the speech for the page
struct Collect<'a>(&'a mut Vec<f32>);

impl SpeechSink for Collect<'_> {
	type Error = core::convert::Infallible;
	async fn sample(&mut self, x: f32, _seg: usize) -> Result<(), Self::Error> {
		self.0.push(x);
		Ok(())
	}
}

// run the synthesis to its end; nothing here makes it wait, so this never spins
fn block_on<F: Future>(f: F) -> F::Output {
	let mut f = pin!(f);
	let mut cx = Context::from_waker(Waker::noop());
	loop {
		if let Poll::Ready(r) = f.as_mut().poll(&mut cx) { return r; }
	}
}

fn voice(n: usize) -> tts_synth::_vtm::Voice { VOICES[n.min(VOICES.len() - 1)] }

#[unsafe(no_mangle)]
pub extern "C" fn sample_rate() -> u32 { SAMPLE_RATE }

// room for len bytes of text from the page
#[unsafe(no_mangle)]
pub extern "C" fn text_buf(len: usize) -> *mut u8 {
	let text = &mut buffers().text;
	text.clear();
	text.resize(len, 0);
	text.as_mut_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn out_ptr() -> *const f32 { buffers().out.as_ptr() }

#[unsafe(no_mangle)]
pub extern "C" fn message_ptr() -> *const u8 { buffers().message.as_ptr() }

#[unsafe(no_mangle)]
pub extern "C" fn message_len() -> usize { buffers().message.len() }

// speak the text; returns the number of samples
#[unsafe(no_mangle)]
pub extern "C" fn speak(voice_n: usize, rate: f32, whisper: bool) -> usize {
	let b = buffers();
	let text = String::from_utf8_lossy(&b.text).into_owned();
	b.out.clear();
	let mut sp = Speaker::new();
	sp.synth.set_voice(voice(voice_n));
	sp.synth.whisper = whisper;
	sp.rate = rate;
	let mut sink = Collect(&mut b.out);
	let Ok(()) = block_on(async {
		sp.speak(&text, &mut sink).await?;
		sp.finish(&mut sink).await
	});
	b.out.len()
}

// sing the score; returns the number of samples, or -1 for a bad score
#[unsafe(no_mangle)]
pub extern "C" fn sing(voice_n: usize, whisper: bool, humanize: f32, seed: u32) -> isize {
	perform(Style::Sing, voice_n, whisper, humanize, seed)
}

// rap the score; returns the number of samples, or -1 for a bad score
#[unsafe(no_mangle)]
pub extern "C" fn rap(voice_n: usize, whisper: bool, humanize: f32, seed: u32) -> isize {
	perform(Style::Rap, voice_n, whisper, humanize, seed)
}

fn perform(style: Style, voice_n: usize, whisper: bool, humanize: f32, seed: u32) -> isize {
	let b = buffers();
	b.out.clear();
	let score = String::from_utf8_lossy(&b.text).into_owned();
	let notes = match parse_score(&score) {
		Ok(n) => n,
		Err(e) => {
			b.message = e;
			return -1;
		}
	};
	let mut singer = Singer::new();
	singer.synth.set_voice(voice(voice_n));
	singer.synth.whisper = whisper;
	singer.style = style;
	singer.humanize = humanize.clamp(0.0, 4.0);
	singer.seed = seed;
	let mut sink = Collect(&mut b.out);
	let Ok(()) = block_on(async {
		singer.sing(&notes, &mut sink).await?;
		singer.finish(&mut sink).await
	});
	b.out.len() as isize
}
