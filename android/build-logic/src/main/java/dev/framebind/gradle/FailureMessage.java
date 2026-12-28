package dev.framebind.gradle;

import java.io.File;

/**
 * The form of every failure that the plugin reports: {@code framebind-app: <file>: <key>: <what>}.
 *
 * <p>A message never holds the key's value. File names and keys can come from a library's manifest,
 * so control, format and separator characters in them are escaped, and backslashes doubled. They
 * cannot forge a line in the build log or reorder it.
 */
public final class FailureMessage {
    private FailureMessage() {}

    /**
     * Builds a failure message.
     *
     * @param file the file at fault, a manifest or a build file
     * @param key the key or setting at fault
     * @param what what is wrong, without the key's value
     * @return the message
     */
    public static String of(File file, String key, String what) {
        return "framebind-app: " + printable(file.getPath()) + ": " + printable(key) + ": " + what;
    }

    /** {@code text} with the characters escaped that {@link #canForgeALine} names. */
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
     * At most {@code max} UTF-16 units of {@code text}, without cutting a character in half. Cut
     * before {@link #printable}, so that no escape is cut.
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

    /** Whether a log viewer may start a line at the character or reorder the text around it. */
    private static boolean canForgeALine(int codePoint) {
        int type = Character.getType(codePoint);
        return Character.isISOControl(codePoint)
                || type == Character.LINE_SEPARATOR
                || type == Character.PARAGRAPH_SEPARATOR
                || type == Character.FORMAT
                || type == Character.SURROGATE;
    }
}
