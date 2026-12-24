/* Gives the system's text-to-speech settings a sentence to try the engine with. */
package io.github.rommix0.glottis;

import android.app.Activity;
import android.content.Intent;
import android.content.res.Configuration;
import android.os.Bundle;
import android.speech.tts.TextToSpeech;

public final class GetSampleText extends Activity {
	@Override
	protected void onCreate(Bundle state) {
		super.onCreate(state);
		Intent answer = new Intent();
		answer.putExtra(TextToSpeech.Engine.EXTRA_SAMPLE_TEXT, sampleText());
		setResult(TextToSpeech.LANG_AVAILABLE, answer);
		finish();
	}

	/** The sentence in the language asked for, whatever the phone's own is. */
	private String sampleText() {
		Language language = Language.of(getIntent().getStringExtra("language"));
		if (language == null) return getString(R.string.sample_text);
		Configuration configuration = new Configuration(getResources().getConfiguration());
		configuration.setLocale(language.locale);
		return createConfigurationContext(configuration).getString(R.string.sample_text);
	}
}
