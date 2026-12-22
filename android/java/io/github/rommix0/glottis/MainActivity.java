/* The app's screen, which is also the engine's settings: choose the voice and hear it say something. */
package io.github.rommix0.glottis;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.os.Bundle;
import android.provider.Settings;
import android.speech.tts.TextToSpeech;
import android.view.View;
import android.widget.AdapterView;
import android.widget.EditText;
import android.widget.Spinner;
import android.widget.Toast;

public final class MainActivity extends Activity {
	private TextToSpeech tts;
	private EditText text;

	@Override
	protected void onCreate(Bundle state) {
		super.onCreate(state);
		setContentView(R.layout.main);
		text = findViewById(R.id.text);
		findViewById(R.id.speak).setOnClickListener(v -> speak());
		findViewById(R.id.stop).setOnClickListener(v -> tts.stop());
		findViewById(R.id.system_settings).setOnClickListener(v -> openSystemSettings());
		setUpVoices(findViewById(R.id.voice));
		// through the engine's service, so what is heard here is what other apps get
		tts = new TextToSpeech(this, this::onEngineReady, getPackageName());
	}

	@Override
	protected void onResume() {
		super.onResume();
		Output.keepAwake();
	}

	@Override
	protected void onPause() {
		Output.letSleep();
		super.onPause();
	}

	@Override
	protected void onDestroy() {
		tts.shutdown();
		super.onDestroy();
	}

	private void onEngineReady(int status) {
		if (status == TextToSpeech.SUCCESS) {
			findViewById(R.id.speak).setEnabled(true);
		} else {
			reportFailure();
		}
	}

	private void setUpVoices(Spinner voices) {
		voices.setSelection(Voices.chosen(this));
		voices.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
			@Override
			public void onItemSelected(AdapterView<?> parent, View view, int position, long id) {
				Voices.choose(MainActivity.this, position);
			}

			@Override
			public void onNothingSelected(AdapterView<?> parent) {}
		});
	}

	private void speak() {
		int result = tts.speak(text.getText(), TextToSpeech.QUEUE_FLUSH, null, "typed");
		if (result != TextToSpeech.SUCCESS) reportFailure();
	}

	private void reportFailure() {
		Toast.makeText(this, R.string.engine_failed, Toast.LENGTH_LONG).show();
	}

	private void openSystemSettings() {
		try {
			startActivity(new Intent("com.android.settings.TTS_SETTINGS"));
		} catch (ActivityNotFoundException e) {
			startActivity(new Intent(Settings.ACTION_SETTINGS));		// some phones lack the direct screen
		}
	}
}
