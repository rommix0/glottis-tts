/* The text-to-speech engine: other apps' speech requests come in here. */
package io.github.rommix0.glottis;

import android.media.AudioFormat;
import android.speech.tts.SynthesisCallback;
import android.speech.tts.SynthesisRequest;
import android.speech.tts.TextToSpeech;
import android.speech.tts.TextToSpeechService;
import android.speech.tts.Voice;
import java.util.List;

public final class GlottisService extends TextToSpeechService {
	private static final String LANGUAGE = "eng";
	private static final String COUNTRY = "USA";

	// a request's rate and pitch are percentages
	private static final float NORMAL = 100;
	private static final float MIN_PITCH = 0.5f;
	private static final float MAX_PITCH = 2;

	private static final int WAKE_CHUNKS = 6;		// 300 ms

	@Override
	protected int onIsLanguageAvailable(String language, String country, String variant) {
		if (!LANGUAGE.equals(language)) return TextToSpeech.LANG_NOT_SUPPORTED;
		return COUNTRY.equals(country) ? TextToSpeech.LANG_COUNTRY_AVAILABLE : TextToSpeech.LANG_AVAILABLE;
	}

	@Override
	protected int onLoadLanguage(String language, String country, String variant) {
		return onIsLanguageAvailable(language, country, variant);
	}

	@Override
	protected String[] onGetLanguage() {
		return new String[] { LANGUAGE, COUNTRY, "" };
	}

	@Override
	public List<Voice> onGetVoices() {
		return Voices.all();
	}

	@Override
	public String onGetDefaultVoiceNameFor(String language, String country, String variant) {
		return LANGUAGE.equals(language) ? Voices.DEFAULT : null;
	}

	@Override
	public int onIsValidVoiceName(String name) {
		return Voices.exists(name) ? TextToSpeech.SUCCESS : TextToSpeech.ERROR;
	}

	@Override
	public int onLoadVoice(String name) {
		return onIsValidVoiceName(name);
	}

	// nothing to do: once stopped, the callback refuses the next chunk and speak() ends
	@Override
	protected void onStop() {}

	@Override
	protected void onSynthesizeText(SynthesisRequest request, SynthesisCallback callback) {
		String text = request.getCharSequenceText().toString();
		int voice = Voices.number(this, request.getVoiceName());
		float rate = request.getSpeechRate() / NORMAL;
		float pitch = Math.min(Math.max(request.getPitch() / NORMAL, MIN_PITCH), MAX_PITCH);

		callback.start(Stream.SAMPLE_RATE, AudioFormat.ENCODING_PCM_16BIT, 1);
		if (!Output.isAwake()) wakeOutput(callback);
		try (Stream stream = new Stream(text, voice, rate, pitch)) {
			speak(stream, callback);
		}
		callback.done();
		Output.used();
	}

	/** Play silence, so the output wakes before the first sound. */
	private static void wakeOutput(SynthesisCallback callback) {
		byte[] silence = new byte[Stream.CHUNK_BYTES];
		for (int i = 0; i < WAKE_CHUNKS; i++) {
			if (callback.audioAvailable(silence, 0, silence.length) != TextToSpeech.SUCCESS) return;
		}
	}

	private static void speak(Stream stream, SynthesisCallback callback) {
		byte[] buffer = new byte[Stream.CHUNK_BYTES];
		int most = callback.getMaxBufferSize();
		int count;
		while ((count = stream.read(buffer)) >= 0) {
			for (int at = 0; at < count; at += most) {
				int result = callback.audioAvailable(buffer, at, Math.min(most, count - at));
				if (result != TextToSpeech.SUCCESS) return;
			}
		}
	}
}
