/* The phone's audio output. It sleeps when nothing plays, and can break up for a moment as it wakes. */
package io.github.rommix0.glottis;

import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioTrack;
import android.os.SystemClock;

final class Output {
	private static final long SLEEPS_AFTER_MS = 2500;	// phones wait 3 s
	private static final long WAKES_IN_MS = 500;		// Bluetooth takes about 300
	private static final int FOREVER = -1;

	private static AudioTrack silence;		// null when the output may sleep
	private static long silentSince;
	private static long lastUsed = -SLEEPS_AFTER_MS;

	private Output() {}

	/** Play silence until letSleep, so that speech can start at once. */
	static synchronized void keepAwake() {
		if (silence != null) return;
		AudioTrack track;
		try {
			track = silentTrack();
		} catch (UnsupportedOperationException e) {
			return;		// the phone has none to give: speech then wakes the output itself
		}
		track.play();
		silence = track;
		silentSince = SystemClock.elapsedRealtime();
	}

	private static AudioTrack silentTrack() {
		byte[] quiet = new byte[Stream.CHUNK_BYTES];
		// the same kind of sound as speech, so it goes to the same output
		AudioTrack track = new AudioTrack.Builder()
			.setAudioAttributes(new AudioAttributes.Builder()
				.setUsage(AudioAttributes.USAGE_MEDIA)
				.setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
				.build())
			.setAudioFormat(new AudioFormat.Builder()
				.setSampleRate(Stream.SAMPLE_RATE)
				.setEncoding(AudioFormat.ENCODING_PCM_16BIT)
				.setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
				.build())
			.setTransferMode(AudioTrack.MODE_STATIC)
			.setBufferSizeInBytes(quiet.length)
			.build();
		track.write(quiet, 0, quiet.length);
		track.setLoopPoints(0, quiet.length / 2, FOREVER);
		return track;
	}

	static synchronized void letSleep() {
		if (silence == null) return;
		if (isAwake()) used();
		silence.release();
		silence = null;
	}

	static synchronized boolean isAwake() {
		long now = SystemClock.elapsedRealtime();
		return now - lastUsed < SLEEPS_AFTER_MS || (silence != null && now - silentSince >= WAKES_IN_MS);
	}

	/** Something has just played. */
	static synchronized void used() {
		lastUsed = SystemClock.elapsedRealtime();
	}
}
