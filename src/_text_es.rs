/*

SPANISH TEXT NORMALIZER

turns spanish text into words and pause marks with a space after each, in
the form the english normalizer gives: an inline command goes on between
its command marks. accents and ñ are kept.

a mark is only written after a word, so "¿?" or "..." alone says nothing.

*/
use alloc::string::String;
use crate::_text::{COMMAND_START, COMMAND_END};

pub fn normalize(text: &str) -> String {
	let mut out = String::new();
	let mut word = String::new();
	let mut spoken = false;			// a word since the last mark
	let mut rest = text;
	while let Some(c) = rest.chars().next() {
		if let Some((command, after)) = rest.strip_prefix("[[").and_then(|r| r.split_once("]]")) {
			spoken |= end_word(&mut out, &mut word);
			out.push(COMMAND_START as char);
			out.push_str(command);
			out.push(COMMAND_END as char);
			// phones given in a command are words too
			spoken |= command.trim_start().starts_with("ph ");
			rest = after;
			continue;
		}
		rest = &rest[c.len_utf8()..];
		if c.is_alphabetic() {
			word.push(c);
			continue;
		}
		spoken |= end_word(&mut out, &mut word);
		if let Some(mark) = mark(c, rest) && spoken {
			out.push(mark);
			out.push(' ');
			spoken = false;
		}
	}
	end_word(&mut out, &mut word);
	out
}

// write the word gathered so far; false if there was none
fn end_word(out: &mut String, word: &mut String) -> bool {
	if word.is_empty() { return false; }
	out.push_str(word);
	out.push(' ');
	word.clear();
	true
}

// the pause mark for a character that isn't part of a word
fn mark(c: char, rest: &str) -> Option<char> {
	let ends_here = rest.chars().next().is_none_or(|n| !n.is_alphanumeric());
	match c {
		'.' if ends_here => Some('.'),		// not inside "www.ejemplo.com"
		'?' | '!' => Some(c),
		'…' => Some('.'),
		// ¿ and ¡ start a phrase of their own inside a sentence ("Hola, ¿cómo estás?")
		',' | ';' | ':' | '(' | ')' | '—' | '¿' | '¡' => Some(','),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn words_and_marks_are_set_apart() {
		assert_eq!(normalize("Hola, ¿cómo estás?"), "Hola , cómo estás ? ");
		assert_eq!(normalize("¡Qué día! El niño (Juan) ríe..."), "Qué día ! El niño , Juan , ríe . ");
		assert_eq!(normalize("Bien ¿y tú?"), "Bien , y tú ? ");
	}

	#[test]
	fn marks_without_words_are_left_out() {
		assert_eq!(normalize("¿? ... ¡!"), "");
	}

	#[test]
	fn a_command_is_passed_on() {
		assert_eq!(normalize("uno [[rate 1.5]] dos"), "uno \u{1}rate 1.5\u{2}dos ");
		assert_eq!(normalize("[[ph o1 l a0]]."), "\u{1}ph o1 l a0\u{2}. ");
	}
}
