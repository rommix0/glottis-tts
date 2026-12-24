/* The languages the synthesizer reads, in its order. */
package io.github.rommix0.glottis;

import java.util.Locale;

enum Language {
	ENGLISH("eng", "USA", "en-US"),
	SPANISH("spa", "MEX", "es-MX");

	// Android asks for a language by its three-letter codes
	final String code;
	final String country;
	final Locale locale;
	/** What the names of its voices start with. */
	final String voicePrefix;

	Language(String code, String country, String tag) {
		this.code = code;
		this.country = country;
		locale = Locale.forLanguageTag(tag);
		voicePrefix = tag.toLowerCase(Locale.ROOT) + "-";
	}

	/** The language of a two- or three-letter code, or null if it is not one of these. */
	static Language of(String code) {
		for (Language language : values()) {
			if (language.code.equals(code) || language.locale.getLanguage().equals(code)) return language;
		}
		return null;
	}

	/** The language a voice's name starts with, or null. */
	static Language ofVoice(String name) {
		if (name == null) return null;
		for (Language language : values()) {
			if (name.startsWith(language.voicePrefix)) return language;
		}
		return null;
	}
}
