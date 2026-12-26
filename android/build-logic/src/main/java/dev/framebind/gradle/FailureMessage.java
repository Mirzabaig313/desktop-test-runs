package dev.framebind.gradle;

import java.io.File;

/**
 * The one form of every failure the plugin reports: {@code framebind-app: <file>: <key>: <what>}.
 *
 * <p>A message names the file and the key, never the key's value: the manifest holds build
 * values ({@code app.env.*}) that a build log has no reason to repeat. The file and the key come
 * from the manifest's author or, for a component's {@code android:name}, from a library's merged
 * manifest, so each character that could forge a line or reorder the text around it is written as
 * a {@code \\u} escape: a control character, U+2028 and U+2029, every format character
 * (Unicode's {@code Cf} class, which holds the bidirectional overrides and isolates), and a
 * surrogate without its other half. A backslash is doubled, so a name that holds the text
 * {@code \\u000a} does not print as an escaped line feed. A key cannot then start a line of its
 * own in the build log or make one read as something else.
 */
public final class FailureMessage {
    private FailureMessage() {}

    /**
     * Builds a failure message.
     *
     * @param file the file at fault (a manifest or a build file)
     * @param key the key or setting at fault
     * @param what what is wrong, without the key's value
     * @return the message
     */
    public static String of(File file, String key, String what) {
        return "framebind-app: " + printable(file.getPath()) + ": " + printable(key) + ": " + what;
    }

    /**
     * {@code text} with each control, line separator, paragraph separator and format character
     * and each lone surrogate written as a {@code \\u} escape, and each backslash doubled; a
     * character above U+FFFF is written as its two UTF-16 halves.
     */
    static String printable(String text) {
        StringBuilder out = new StringBuilder(text.length());
        int index = 0;
        while (index < text.length()) {
            int codePoint = text.codePointAt(index);
            int length = Character.charCount(codePoint);
            if (codePoint == '\\') {
                out.append("\\\\");
            } else if (canForgeALine(codePoint)) {
                for (int half = index; half < index + length; half++) {
                    out.append("\\u").append(String.format("%04x", (int) text.charAt(half)));
                }
            } else {
                out.append(text, index, index + length);
            }
            index += length;
        }
        return out.toString();
    }

    /**
     * The first {@code max} UTF-16 units of {@code text}, one fewer when the cut would fall
     * between the two halves of a character above U+FFFF; cut before {@link #printable}, so an
     * escape is never cut either.
     *
     * @param text the text
     * @param max the most units to keep, at least 1
     * @return {@code text} when it is no longer than {@code max}, else its start
     */
    static String cut(String text, int max) {
        if (text.length() <= max) {
            return text;
        }
        int end = max;
        if (Character.isHighSurrogate(text.charAt(end - 1))
                && Character.isLowSurrogate(text.charAt(end))) {
            end--;
        }
        return text.substring(0, end);
    }

    /**
     * Whether a terminal or a log viewer may start a line at {@code codePoint} or let it reorder
     * the text around it.
     */
    private static boolean canForgeALine(int codePoint) {
        int type = Character.getType(codePoint);
        return Character.isISOControl(codePoint)
                || type == Character.LINE_SEPARATOR
                || type == Character.PARAGRAPH_SEPARATOR
                || type == Character.FORMAT
                || type == Character.SURROGATE;
    }
}
