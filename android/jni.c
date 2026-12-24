/*

ANDROID BRIDGE

the native methods of Stream.java, over the stream in nvda/src/lib.rs.

*/
#include <jni.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// the same fields as Settings in nvda/src/lib.rs
struct settings {
	uint32_t voice;
	uint32_t language;
	float    rate;
	float    pitch;
	float    inflection;
	float    head_size;
	float    breathiness;
	float    volume;
	bool     whisper;
	bool     keep_pause;
};

uint32_t glottis_sample_rate(void);
size_t   glottis_chunk_size(void);
void    *glottis_open(const uint8_t *text, size_t len, const struct settings *settings);
intptr_t glottis_read(void *stream, int16_t *samples, int64_t *mark);
void     glottis_close(void *stream);

// 5 dB up, to the level of other engines on a phone
#define VOLUME 1.78f

#define NATIVE(type, name) JNIEXPORT type JNICALL Java_io_github_rommix0_glottis_Stream_##name

NATIVE(jint, sampleRate)(JNIEnv *env, jclass cls) {
	return (jint)glottis_sample_rate();
}

NATIVE(jint, chunkBytes)(JNIEnv *env, jclass cls) {
	return (jint)(glottis_chunk_size() * sizeof(int16_t));
}

NATIVE(jlong, open)(JNIEnv *env, jclass cls, jbyteArray text, jint voice, jint language, jfloat rate,
		jfloat pitch, jboolean keep_pause) {
	struct settings settings = {
		.voice = (uint32_t)voice,
		.language = (uint32_t)language,
		.rate = rate,
		.pitch = pitch,
		.inflection = 1,
		.head_size = 1,
		.breathiness = 0,
		.volume = VOLUME,
		.whisper = false,
		.keep_pause = keep_pause,
	};
	jbyte *bytes = (*env)->GetByteArrayElements(env, text, NULL);
	if (!bytes) return 0;		// out of memory, already thrown
	void *stream = glottis_open((const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, text), &settings);
	(*env)->ReleaseByteArrayElements(env, text, bytes, JNI_ABORT);
	return (jlong)(intptr_t)stream;
}

// the bytes read, or -1 at the end
NATIVE(jint, read)(JNIEnv *env, jclass cls, jlong stream, jbyteArray buffer) {
	int16_t samples[glottis_chunk_size()];
	int64_t mark;
	intptr_t count = glottis_read((void *)(intptr_t)stream, samples, &mark);
	if (count < 0) return -1;
	jsize bytes = (jsize)(count * sizeof(int16_t));
	(*env)->SetByteArrayRegion(env, buffer, 0, bytes, (const jbyte *)samples);
	return bytes;
}

NATIVE(void, close)(JNIEnv *env, jclass cls, jlong stream) {
	glottis_close((void *)(intptr_t)stream);
}
