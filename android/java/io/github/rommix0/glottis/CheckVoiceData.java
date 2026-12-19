/* Answers the system's question whether the engine's voices are installed: they are part of the app. */
package io.github.rommix0.glottis;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.speech.tts.TextToSpeech.Engine;
import java.util.ArrayList;
import java.util.Collections;

public final class CheckVoiceData extends Activity {
	@Override
	protected void onCreate(Bundle state) {
		super.onCreate(state);
		Intent answer = new Intent();
		answer.putStringArrayListExtra(
			Engine.EXTRA_AVAILABLE_VOICES,
			new ArrayList<>(Collections.singletonList("eng-USA"))
		);
		answer.putStringArrayListExtra(Engine.EXTRA_UNAVAILABLE_VOICES, new ArrayList<>());
		setResult(Engine.CHECK_VOICE_DATA_PASS, answer);
		finish();
	}
}
