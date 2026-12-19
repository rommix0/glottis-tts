/* Gives the system's text-to-speech settings a sentence to try the engine with. */
package io.github.rommix0.glottis;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.speech.tts.TextToSpeech;

public final class GetSampleText extends Activity {
	@Override
	protected void onCreate(Bundle state) {
		super.onCreate(state);
		Intent answer = new Intent();
		answer.putExtra(TextToSpeech.Engine.EXTRA_SAMPLE_TEXT, getString(R.string.sample_text));
		setResult(TextToSpeech.LANG_AVAILABLE, answer);
		finish();
	}
}
