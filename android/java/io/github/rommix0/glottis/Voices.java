/* The voices by name, and the one chosen in the app, which speaks for apps that don't ask for another. */
package io.github.rommix0.glottis;

import android.content.Context;
import android.content.SharedPreferences;
import android.speech.tts.Voice;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

final class Voices {
	/** The voice chosen in the app. Apps hold on to a name, so it stays the same when the choice changes. */
	private static final String DEFAULT = "default";

	// each after its language's prefix, in the synthesizer's order, the same as voice_names in strings.xml
	private static final List<String> NAMES = Arrays.asList(
		"male",
		"large-head",
		"female",
		"child",
		"giant",
		"deep-tiny-head",
		"pulled-apart",
		"shaky"
	);
	private static final String CHOSEN = "voice";

	private Voices() {}

	static List<Voice> all() {
		List<Voice> voices = new ArrayList<>();
		for (Language language : Language.values()) {
			voices.add(describe(language, DEFAULT));
			for (String name : NAMES) {
				voices.add(describe(language, name));
			}
		}
		return voices;
	}

	static String defaultFor(Language language) {
		return language.voicePrefix + DEFAULT;
	}

	static boolean exists(String name) {
		Language language = Language.ofVoice(name);
		return language != null && (defaultFor(language).equals(name) || indexOf(language, name) >= 0);
	}

	/** The synthesizer's number for a voice; the chosen one for a default voice and unknown names. */
	static int number(Context context, String name) {
		Language language = Language.ofVoice(name);
		int number = language == null ? -1 : indexOf(language, name);
		return number >= 0 ? number : chosen(context);
	}

	static int chosen(Context context) {
		return preferences(context).getInt(CHOSEN, 0);
	}

	static void choose(Context context, int number) {
		preferences(context).edit().putInt(CHOSEN, number).apply();
	}

	// the name starts with the language's prefix
	private static int indexOf(Language language, String name) {
		return NAMES.indexOf(name.substring(language.voicePrefix.length()));
	}

	private static Voice describe(Language language, String name) {
		return new Voice(
			language.voicePrefix + name,
			language.locale,
			Voice.QUALITY_NORMAL,
			Voice.LATENCY_VERY_LOW,
			false,
			Collections.emptySet()
		);
	}

	// readable before the first unlock too, so a screen reader can speak on the lock screen
	private static SharedPreferences preferences(Context context) {
		return context.createDeviceProtectedStorageContext().getSharedPreferences("glottis", Context.MODE_PRIVATE);
	}
}
