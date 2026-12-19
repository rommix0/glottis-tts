/* Text from an app as the synthesizer is to read it. */
package io.github.rommix0.glottis;

final class SpokenText {
	private SpokenText() {}

	static String of(String text) {
		String letter = text.trim();
		if (letter.matches("[A-Za-z0-9]")) {
			return "[[spell " + letter + "]]";		// "a" by its name, not as the article
		}
		// control characters end the text in the synthesizer, and [[ starts a command
		return text.replaceAll("[\\x00-\\x1f]", " ").replace("[[", "\\[[");
	}

	static boolean endsSentence(String text) {
		String trimmed = text.trim();
		return trimmed.endsWith(".") || trimmed.endsWith("!") || trimmed.endsWith("?");
	}
}
