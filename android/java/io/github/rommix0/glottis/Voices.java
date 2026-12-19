/* The voices by name, and the one chosen in the app, which speaks for apps that don't ask for another. */
package io.github.rommix0.glottis;

import android.content.Context;
import android.content.SharedPreferences;
import android.speech.tts.Voice;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Locale;

final class Voices {
	/** The voice chosen in the app. Apps hold on to a name, so it stays the same when the choice changes. */
	static final String DEFAULT = "en-us-default";

	// in the synthesizer's order, the same as voice_names in strings.xml
	private static final List<String> NAMES = Arrays.asList(
		"en-us-male",
		"en-us-large-head",
		"en-us-female",
		"en-us-child",
		"en-us-giant",
		"en-us-deep-tiny-head",
		"en-us-pulled-apart",
		"en-us-shaky"
	);
	private static final String CHOSEN = "voice";

	private Voices() {}

	static List<Voice> all() {
		List<Voice> voices = new ArrayList<>();
		voices.add(describe(DEFAULT));
		for (String name : NAMES) {
			voices.add(describe(name));
		}
		return voices;
	}

	static boolean exists(String name) {
		return DEFAULT.equals(name) || NAMES.contains(name);
	}

	/** The synthesizer's number for a voice; the chosen one for DEFAULT and unknown names. */
	static int number(Context context, String name) {
		int number = NAMES.indexOf(name);
		return number >= 0 ? number : chosen(context);
	}

	static int chosen(Context context) {
		return preferences(context).getInt(CHOSEN, 0);
	}

	static void choose(Context context, int number) {
		preferences(context).edit().putInt(CHOSEN, number).apply();
	}

	private static Voice describe(String name) {
		return new Voice(name, Locale.US, Voice.QUALITY_NORMAL, Voice.LATENCY_VERY_LOW, false, Collections.emptySet());
	}

	// readable before the first unlock too, so a screen reader can speak on the lock screen
	private static SharedPreferences preferences(Context context) {
		return context.createDeviceProtectedStorageContext().getSharedPreferences("glottis", Context.MODE_PRIVATE);
	}
}
