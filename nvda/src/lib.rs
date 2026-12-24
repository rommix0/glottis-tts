/*

SCREEN READER DLL

the synthesizer behind a small C interface that is read like a file:

	glottis_open    start a text with its settings; returns a stream
	glottis_read    the next 16-bit samples, up to CHUNK of them
	glottis_close   free the stream, finished or not

speech is made only as it is read, so a cancel is just a close. a chunk ends
early where the text has a [[mark n]], and glottis_read then gives that n: the
caller knows the mark is reached once the chunk has played.

a stream may be used from any thread, but only one at a time.

*/
use std::cell::RefCell;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use glottis::{Language, SAMPLE_RATE, Speaker, SpeechSink, VOICES, Voice, to_i16};

const CHUNK:    usize = SAMPLE_RATE as usize / 20;	// 50 ms
const NO_MARK:  i64 = -1;
const FINISHED: isize = -1;
const SPANISH:  u32 = 1;			// Settings::language; anything else is English
const PEAK_FROM: f32 = 0.9;		// peaks over this are rounded off; the voices stay under it at volume 1
const SILENT:   i16 = 8;			// samples no louder than this are silence, about -72 dB

// breathiness at its most: the source this much softer, and this much more breath noise. at its least, the reverse
const BREATHY_TILT: f32 = 2.0;
const BREATHY_DB:   f32 = 12.0;
const BREATHY_GAIN: f32 = 4.0;		// dB back for the level a softer source loses

// how to say a text; the structures in glottis.py and android/jni.c have the same fields
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Settings {
	voice:       u32,
	language:    u32,		// 0 is English, 1 is Spanish
	rate:        f32,		// 1 is normal
	pitch:       f32,		// factor on the voice's pitch
	inflection:  f32,		// factor on the voice's pitch range
	head_size:   f32,		// factor on the voice's head size
	breathiness: f32,		// -1 (tense) to 1 (breathy), 0 is the voice's own
	volume:      f32,		// 1 is the voice's own; over 1 its peaks are rounded off
	whisper:     bool,
	keep_pause:  bool,		// end with the sentence's pause, not at its last sound
}

impl Settings {
	fn voice(&self) -> Voice {
		let mut voice = VOICES[(self.voice as usize).min(VOICES.len() - 1)];
		voice.f0 *= self.pitch;
		voice.range *= self.inflection;
		// a bigger head resonates lower
		for formant in [&mut voice.f1, &mut voice.f2, &mut voice.f3, &mut voice.fhi] { *formant /= self.head_size; }
		voice.rd *= BREATHY_TILT.powf(self.breathiness);
		voice.br += BREATHY_DB * self.breathiness;
		voice.db += BREATHY_GAIN * self.breathiness;
		voice
	}

	fn language(&self) -> Language {
		if self.language == SPANISH { Language::Spanish } else { Language::English }
	}
}

// bend what is over PEAK_FROM toward full scale, which it never reaches
fn round_peak(x: f32) -> f32 {
	let over = x.abs() - PEAK_FROM;
	if over <= 0.0 { return x; }
	let room = 1.0 - PEAK_FROM;
	(PEAK_FROM + room * over / (over + room)).copysign(x)
}

// what the synthesis hands to the reader
struct Chunk {
	samples: Vec<i16>,
	mark:    Option<u32>,	// the mark this chunk ends at
}

impl Chunk {
	fn is_full(&self) -> bool { self.samples.len() >= CHUNK || self.mark.is_some() }
}

type SharedChunk = Rc<RefCell<Chunk>>;

struct Output {
	chunk:  SharedChunk,
	marks:  VecDeque<(u32, usize)>,	// marks to come, each with the segment it stands before
	quiet:  VecDeque<i16>,			// silence held back until more speech follows it
	volume: f32,
}

impl Output {
	// wait until the reader has taken a full chunk
	async fn make_room(&self) {
		poll_fn(|_| if self.chunk.borrow().is_full() { Poll::Pending } else { Poll::Ready(()) }).await
	}

	async fn push(&mut self, s: i16) {
		self.make_room().await;
		self.chunk.borrow_mut().samples.push(s);
	}

	async fn play_quiet(&mut self) {
		while let Some(s) = self.quiet.pop_front() { self.push(s).await; }
	}

	async fn reach_mark(&mut self, mark: u32) {
		self.make_room().await;
		self.chunk.borrow_mut().mark = Some(mark);
	}

	// the marks after the last sound
	async fn reach_the_rest(&mut self) {
		while let Some((mark, _)) = self.marks.pop_front() { self.reach_mark(mark).await; }
	}
}

impl SpeechSink for Output {
	type Error = Infallible;

	async fn sample(&mut self, x: f32, seg: usize) -> Result<(), Infallible> {
		while let Some(&(mark, at)) = self.marks.front() && at <= seg {
			self.marks.pop_front();
			self.play_quiet().await;
			self.reach_mark(mark).await;
		}
		let s = to_i16(round_peak(x * self.volume));
		if s.abs() <= SILENT {
			self.quiet.push_back(s);
		} else {
			self.play_quiet().await;
			self.push(s).await;
		}
		Ok(())
	}

	fn mark(&mut self, mark: u32, seg: usize) { self.marks.push_back((mark, seg)); }
}

async fn say(text: String, settings: Settings, mut out: Output) {
	let mut sp = Speaker::new();
	sp.rate = settings.rate;
	sp.set_language(settings.language());
	sp.set_voice(settings.voice());
	sp.set_whisper(settings.whisper);
	let Ok(()) = sp.speak(&text, &mut out).await;
	let Ok(()) = sp.finish(&mut out).await;
	out.reach_the_rest().await;
	if settings.keep_pause { out.play_quiet().await; }
}

pub struct Stream {
	chunk:  SharedChunk,
	speech: Option<Pin<Box<dyn Future<Output = ()>>>>,	// None once it is finished
}

impl Stream {
	fn open(text: String, settings: Settings) -> Stream {
		let chunk = Rc::new(RefCell::new(Chunk { samples: Vec::with_capacity(CHUNK), mark: None }));
		let out = Output { chunk: chunk.clone(), marks: VecDeque::new(), quiet: VecDeque::new(), volume: settings.volume };
		Stream { chunk, speech: Some(Box::pin(say(text, settings, out))) }
	}

	// the next chunk, or None after the last
	fn read(&mut self) -> Option<Chunk> {
		if let Some(speech) = &mut self.speech {
			let mut cx = Context::from_waker(Waker::noop());
			if speech.as_mut().poll(&mut cx).is_ready() { self.speech = None; }
		}
		let mut chunk = self.chunk.borrow_mut();
		if self.speech.is_none() && chunk.samples.is_empty() && chunk.mark.is_none() { return None; }
		Some(Chunk { samples: std::mem::take(&mut chunk.samples), mark: chunk.mark.take() })
	}
}

#[unsafe(no_mangle)]
pub extern "C" fn glottis_sample_rate() -> u32 { SAMPLE_RATE }

/// The most samples one glottis_read gives.
#[unsafe(no_mangle)]
pub extern "C" fn glottis_chunk_size() -> usize { CHUNK }

/// Start saying `len` bytes of UTF-8 text.
///
/// # Safety
/// `text` must point to `len` readable bytes, and `settings` to a `Settings`. Both are copied.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glottis_open(text: *const u8, len: usize, settings: *const Settings) -> *mut Stream {
	let (bytes, settings) = unsafe { (std::slice::from_raw_parts(text, len), *settings) };
	let text = String::from_utf8_lossy(bytes).into_owned();
	Box::into_raw(Box::new(Stream::open(text, settings)))
}

/// Put the next samples in `samples`, and in `mark` the mark they end at (-1: none). Returns how many samples,
/// which can be 0 at a mark, or -1 when the text is finished.
///
/// # Safety
/// `stream` must be open, `samples` must have room for `glottis_chunk_size` samples, and `mark` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glottis_read(stream: *mut Stream, samples: *mut i16, mark: *mut i64) -> isize {
	let stream = unsafe { &mut *stream };
	// a panic must not take the screen reader down: the text ends there instead
	let chunk = catch_unwind(AssertUnwindSafe(|| stream.read())).unwrap_or_else(|_| {
		stream.speech = None;
		None
	});
	let Some(chunk) = chunk else { return FINISHED };
	unsafe {
		std::ptr::copy_nonoverlapping(chunk.samples.as_ptr(), samples, chunk.samples.len());
		*mark = chunk.mark.map_or(NO_MARK, i64::from);
	}
	chunk.samples.len() as isize
}

/// Free a stream, finished or not.
///
/// # Safety
/// `stream` must come from `glottis_open` and not be used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glottis_close(stream: *mut Stream) { drop(unsafe { Box::from_raw(stream) }); }

#[cfg(test)]
mod tests {
	use super::*;

	const PLAIN: Settings = Settings {
		voice: 0, language: 0, rate: 1.0, pitch: 1.0, inflection: 1.0, head_size: 1.0, breathiness: 0.0,
		volume: 1.0, whisper: false, keep_pause: false,
	};

	// the samples, and each mark with the number of samples before it
	fn read_all(text: &str, settings: Settings) -> (Vec<i16>, Vec<(u32, usize)>) {
		let mut stream = Stream::open(text.to_string(), settings);
		let (mut samples, mut marks) = (Vec::new(), Vec::new());
		while let Some(chunk) = stream.read() {
			assert!(chunk.samples.len() <= CHUNK);
			samples.extend(chunk.samples);
			if let Some(mark) = chunk.mark { marks.push((mark, samples.len())); }
		}
		(samples, marks)
	}

	#[test]
	fn marks_come_in_order_at_their_words() {
		let (samples, marks) = read_all("[[mark 7]] One [[mark 8]] two. [[mark 9]] Three. [[mark 10]]", PLAIN);
		assert_eq!(marks.iter().map(|m| m.0).collect::<Vec<_>>(), [7, 8, 9, 10]);
		assert!(marks.windows(2).all(|m| m[0].1 < m[1].1), "{:?}", marks);
		assert_eq!(marks[3].1, samples.len());
	}

	#[test]
	fn marks_do_not_change_the_sound() {
		let plain = read_all("One two. Three.", PLAIN).0;
		let marked = read_all("One [[mark 1]] two. [[mark 2]] Three.", PLAIN).0;
		assert_eq!(plain, marked);
	}

	#[test]
	fn marks_without_words_are_still_reached() {
		assert_eq!(read_all("[[mark 3]] [[mark 4]]", PLAIN), (vec![], vec![(3, 0), (4, 0)]));
	}

	#[test]
	fn the_closing_silence_is_dropped() {
		let (samples, _) = read_all("button", PLAIN);
		assert!(samples.last().unwrap().abs() > SILENT);
	}

	#[test]
	fn a_kept_pause_follows_the_last_sound() {
		let cut = read_all("Done.", PLAIN).0;
		let kept = read_all("Done.", Settings { keep_pause: true, ..PLAIN }).0;
		assert_eq!(kept[..cut.len()], cut);
		assert!(kept.len() - cut.len() > SAMPLE_RATE as usize / 4);
	}

	#[test]
	fn a_raised_volume_does_not_clip() {
		let text = "Nobody knew where the old map had gone.";
		let plain = read_all(text, PLAIN).0;
		let raised = read_all(text, Settings { volume: 2.0, ..PLAIN }).0;
		let peak = |samples: &[i16]| samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
		assert!(peak(&plain) > i16::MAX as u16 / 2, "too quiet to show it: {}", peak(&plain));
		assert!(peak(&raised) > peak(&plain) && peak(&raised) < i16::MAX as u16, "{}", peak(&raised));
	}

	#[test]
	fn a_spanish_text_is_read_in_spanish() {
		let spanish = Settings { language: SPANISH, ..PLAIN };
		assert_ne!(read_all("Hola, son 5.", spanish), read_all("Hola, son 5.", PLAIN));
		assert_eq!(read_all("Hola, son 5.", spanish), read_all("Hola, son cinco.", spanish));
	}

	#[test]
	fn a_spanish_letter_is_read_by_its_name() {
		let spanish = Settings { language: SPANISH, ..PLAIN };
		assert_eq!(read_all("[[spell ñ]]", spanish), read_all("eñe", spanish));
		assert_eq!(read_all("[[spell Á]] con acento", spanish), read_all("á con acento", spanish));
	}

	#[test]
	fn a_stream_can_close_early() {
		let mut stream = Stream::open("A long sentence that is cut off.".to_string(), PLAIN);
		assert_eq!(stream.read().unwrap().samples.len(), CHUNK);
	}
}
