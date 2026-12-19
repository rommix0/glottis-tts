/* Checks SpokenText on the build machine, after tools/build_android.py has run.

usage: java -cp android/build/classes android/test/SpokenTextTest.java */
import java.lang.reflect.Method;

public class SpokenTextTest {
	public static void main(String[] args) throws Exception {
		checkText(" a ", "[[spell a]]");
		checkText("7", "[[spell 7]]");
		checkText("an", "an");
		checkText("one\ntwo\0", "one two ");
		checkText("a [[rate 4]] b", "a \\[[rate 4]] b");
		check(call("endsSentence", "One.\nTwo! "), true);
		check(call("endsSentence", "OK"), false);
		check(call("endsSentence", ""), false);
		System.out.println("ok");
	}

	private static void checkText(String text, String wanted) throws Exception {
		check(call("of", text), wanted);
	}

	// a single-file program has its own class loader, so it reaches package-private classes only by reflection
	private static Object call(String name, String text) throws Exception {
		Method method = Class.forName("io.github.rommix0.glottis.SpokenText").getDeclaredMethod(name, String.class);
		method.setAccessible(true);
		return method.invoke(null, text);
	}

	private static void check(Object got, Object wanted) {
		if (!got.equals(wanted)) throw new AssertionError("got " + got + ", wanted " + wanted);
	}
}
