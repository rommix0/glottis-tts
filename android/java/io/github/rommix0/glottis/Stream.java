/* The speech of one text, made only as it is read. The native side is in jni.c. */
package io.github.rommix0.glottis;

import java.nio.charset.StandardCharsets;

final class Stream implements AutoCloseable {
	static {
		System.loadLibrary("glottis");
	}

	static final int SAMPLE_RATE = sampleRate();
	static final int CHUNK_BYTES = chunkBytes();

	private final long handle;

	/** rate and pitch are factors, 1 is the voice's own. */
	Stream(String text, int voice, Language language, float rate, float pitch) {
		byte[] utf8 = SpokenText.of(text, language).getBytes(StandardCharsets.UTF_8);
		handle = open(utf8, voice, language.ordinal(), rate, pitch, SpokenText.endsSentence(text));
	}

	/** Fill a buffer of CHUNK_BYTES with 16-bit samples; returns the bytes read, or -1 at the end. */
	int read(byte[] buffer) {
		return read(handle, buffer);
	}

	@Override
	public void close() {
		close(handle);
	}

	private static native int sampleRate();
	private static native int chunkBytes();
	private static native long open(
		byte[] text, int voice, int language, float rate, float pitch, boolean keepPause);
	private static native int read(long stream, byte[] buffer);
	private static native void close(long stream);
}
