/* Text from an app as the synthesizer is to read it. */
package io.github.rommix0.glottis;

final class SpokenText {
	private SpokenText() {}

	static String of(String text, Language language) {
		String letter = text.trim();
		if (letter.matches("[A-Za-z0-9]")) {
			return "[[spell " + letter + "]]";		// "a" by its name, not as the article
		}
		if (language == Language.SPANISH) {
			// an accented vowel's name alone sounds like the plain one's
			if (letter.matches("[áéíóúÁÉÍÓÚ]")) return "[[spell " + letter + "]] con acento";
			if (letter.matches("[üÜ]")) return "[[spell " + letter + "]] con diéresis";
			if (letter.matches("[ñÑ]")) return "[[spell " + letter + "]]";
		}
		// control characters end the text in the synthesizer, and [[ starts a command
		return text.replaceAll("[\\x00-\\x1f]", " ").replace("[[", "\\[[");
	}

	static boolean endsSentence(String text) {
		String trimmed = text.trim();
		return trimmed.endsWith(".") || trimmed.endsWith("!") || trimmed.endsWith("?");
	}
}
