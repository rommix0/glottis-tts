/*

INLINE COMMANDS

commands written in the text as [[name args]]. the normalizer passes each
one on between its command marks ([[spell ...]] it reads itself); this
reads them, and the speaker applies them where they stand.

	[[pause 300]]           silence in ms; inside a sentence it is a phrase break
	[[rate 1.5]]            speaking rate, 0.5 to 2, from the next word on
	[[voice 2]]             voice 0 to 7, from the next word on
	[[f1 110]] to [[f4 90]] a formant (f4: F4 and up) at this percent of the table voice's, 50 to 200

*/
use alloc::{format, string::String};
use crate::_dur::{MIN_RATE, MAX_RATE};
use crate::_vtm::VOICES;

pub enum Command {
	Pause(f32),					// ms
	Rate(f32),
	Voice(usize),
	Formant(usize, f32),		// formant 1 to 4 (4: F4 and up), percent of the table voice's
}

const MAX_PAUSE_MS: f32 = 60_000.0;
const MIN_FORMANT:  f32 = 50.0;
const MAX_FORMANT:  f32 = 200.0;

// read one command's text
pub fn parse(text: &str) -> Result<Command, String> {
	let mut args = text.split_whitespace();
	let name = args.next().ok_or("an empty command")?.to_ascii_lowercase();
	let command = match name.as_str() {
		"pause" => Command::Pause(one_number(&mut args, 0.0, MAX_PAUSE_MS)?),
		"rate"  => Command::Rate(one_number(&mut args, MIN_RATE, MAX_RATE)?),
		"voice" => Command::Voice(voice_number(&mut args)?),
		"f1" | "f2" | "f3" | "f4" => {
			let formant = (name.as_bytes()[1] - b'0') as usize;
			Command::Formant(formant, one_number(&mut args, MIN_FORMANT, MAX_FORMANT)?)
		},
		_ => return Err(format!("no command named {}", name)),
	};
	Ok(command)
}

// the command's only argument
fn only_arg<'a>(args: &mut impl Iterator<Item = &'a str>) -> Result<&'a str, String> {
	let arg = args.next().ok_or("an argument is missing")?;
	if args.next().is_some() { return Err(String::from("too many arguments")); }
	Ok(arg)
}

// the command's only argument, a number from lo to hi
fn one_number<'a>(args: &mut impl Iterator<Item = &'a str>, lo: f32, hi: f32) -> Result<f32, String> {
	number(only_arg(args)?, lo, hi)
}

fn number(arg: &str, lo: f32, hi: f32) -> Result<f32, String> {
	match arg.parse::<f32>() {
		Ok(x) if (lo..=hi).contains(&x) => Ok(x),
		Ok(_) => Err(format!("{} is outside {} to {}", arg, lo, hi)),
		Err(_) => Err(format!("{} is not a number", arg)),
	}
}

fn voice_number<'a>(args: &mut impl Iterator<Item = &'a str>) -> Result<usize, String> {
	let arg = only_arg(args)?;
	match arg.parse::<usize>() {
		Ok(n) if n < VOICES.len() => Ok(n),
		_ => Err(format!("{} is not a voice from 0 to {}", arg, VOICES.len() - 1)),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_a_setting() {
		assert!(matches!(parse("rate 1.5").unwrap(), Command::Rate(r) if r == 1.5));
		assert!(matches!(parse("Voice 2").unwrap(), Command::Voice(2)));
		assert!(matches!(parse("f4 90").unwrap(), Command::Formant(4, f) if f == 90.0));
		assert!(matches!(parse("pause 300").unwrap(), Command::Pause(ms) if ms == 300.0));
	}

	#[test]
	fn rejects_a_bad_setting() {
		for bad in ["", "raet 2", "rate", "rate 3", "rate fast", "rate 1 2", "voice 8", "voice 1.5", "f1 20", "f5 100"] {
			assert!(parse(bad).is_err(), "{:?} was read", bad);
		}
	}
}
