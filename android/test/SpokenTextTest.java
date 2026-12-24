/* Checks SpokenText and Language on the build machine, after tools/build_android.py has run.

usage: java -cp android/build/classes android/test/SpokenTextTest.java */
import java.lang.reflect.Method;

public class SpokenTextTest {
	public static void main(String[] args) throws Exception {
		for (String language : new String[] { "ENGLISH", "SPANISH" }) {
			checkText(language, " a ", "[[spell a]]");
			checkText(language, "7", "[[spell 7]]");
			checkText(language, "an", "an");
			checkText(language, "one\ntwo\0", "one two ");
			checkText(language, "a [[rate 4]] b", "a \\[[rate 4]] b");
		}
		checkText("SPANISH", "ñ", "[[spell ñ]]");
		checkText("SPANISH", " Á ", "[[spell Á]] con acento");
		checkText("SPANISH", "ü", "[[spell ü]] con diéresis");
		checkText("ENGLISH", "ñ", "ñ");

		check(languageOf("of", "eng"), "ENGLISH");
		check(languageOf("of", "spa"), "SPANISH");
		check(languageOf("of", "es"), "SPANISH");
		check(languageOf("of", "fra"), "null");
		check(languageOf("ofVoice", "en-us-male"), "ENGLISH");
		check(languageOf("ofVoice", "es-mx-default"), "SPANISH");
		check(languageOf("ofVoice", "fr-fr-male"), "null");

		check(endsSentence("One.\nTwo! "), true);
		check(endsSentence("OK"), false);
		check(endsSentence(""), false);
		System.out.println("ok");
	}

	private static void checkText(String language, String text, String wanted) throws Exception {
		Object value = method("Language", "valueOf", String.class).invoke(null, language);
		check(method("SpokenText", "of", String.class, type("Language")).invoke(null, text, value), wanted);
	}

	private static String languageOf(String method, String text) throws Exception {
		return String.valueOf(method("Language", method, String.class).invoke(null, text));
	}

	private static Object endsSentence(String text) throws Exception {
		return method("SpokenText", "endsSentence", String.class).invoke(null, text);
	}

	private static Class<?> type(String name) throws Exception {
		return Class.forName("io.github.rommix0.glottis." + name);
	}

	// a single-file program has its own class loader, so it reaches package-private classes only by reflection
	private static Method method(String type, String name, Class<?>... parameters) throws Exception {
		Method method = type(type).getDeclaredMethod(name, parameters);
		method.setAccessible(true);
		return method;
	}

	private static void check(Object got, Object wanted) {
		if (!got.equals(wanted)) throw new AssertionError("got " + got + ", wanted " + wanted);
	}
}
