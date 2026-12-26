package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * The checks {@link java.util.Properties} cannot make, run on the manifest's lines before it is
 * loaded. Properties keeps the last of two equal keys silently, joins a line ending in a
 * backslash with the next one, and throws an exception with no line or key for a malformed
 * {@code \\u} escape.
 *
 * <p>A key may hold no backslash. Every other spelling of a key in a properties file goes through
 * a backslash escape ({@code app.rust\\.crate}, {@code \\u0061pp...}), so with none allowed the
 * key on the line is the key Properties loads, and the duplicate check compares the real keys.
 * The line rules (white space, comments, separators) are the ones Properties uses.
 */
final class ManifestLineScan {
    private ManifestLineScan() {}

    /**
     * Returns one failure message per key given twice, per key holding a backslash, per line
     * ending in a backslash and per malformed {@code \\u} escape.
     *
     * @param file the manifest, named in each message
     * @param text the manifest's text
     * @return the failure messages, empty when the lines are sound
     */
    static List<String> scan(File file, String text) {
        List<String> problems = new ArrayList<>();
        Map<String, Integer> firstLineOfKey = new HashMap<>();
        String[] lines = text.split("\r\n|\r|\n", -1);
        boolean continued = false;
        for (int index = 0; index < lines.length; index++) {
            String line = stripLeadingBlanks(lines[index]);
            // The line after a continued one is part of its value, not a key of its own.
            boolean skip =
                    continued || line.isEmpty() || line.startsWith("#") || line.startsWith("!");
            continued = !skip && line.endsWith("\\");
            if (!skip) {
                scanLine(file, line, index + 1, continued, firstLineOfKey, problems);
            }
        }
        return problems;
    }

    private static void scanLine(
            File file,
            String line,
            int number,
            boolean continued,
            Map<String, Integer> firstLineOfKey,
            List<String> problems) {
        String key = keyOf(line);
        if (key.indexOf('\\') >= 0) {
            problems.add(
                    FailureMessage.of(
                            file,
                            key,
                            "line "
                                    + number
                                    + " holds a backslash in its key; write the key without"
                                    + " escapes"));
        }
        if (continued) {
            problems.add(
                    FailureMessage.of(
                            file,
                            key,
                            "line "
                                    + number
                                    + " ends in a backslash; a value continued on the next line"
                                    + " is not accepted"));
        } else if (hasMalformedUnicodeEscape(line.substring(key.length()))) {
            problems.add(
                    FailureMessage.of(
                            file, key, "line " + number + " holds a malformed \\u escape"));
        }
        Integer first = firstLineOfKey.putIfAbsent(key, number);
        if (first != null) {
            problems.add(
                    FailureMessage.of(
                            file, key, "given twice, on lines " + first + " and " + number));
        }
    }

    /** White space as Properties counts it: space, tab and form feed. */
    private static boolean isBlank(char c) {
        return c == ' ' || c == '\t' || c == '\f';
    }

    private static String stripLeadingBlanks(String line) {
        int start = 0;
        while (start < line.length() && isBlank(line.charAt(start))) {
            start++;
        }
        return line.substring(start);
    }

    /** The key of a line as Properties reads it: up to the first '=', ':' or blank. */
    private static String keyOf(String line) {
        for (int index = 0; index < line.length(); index++) {
            char c = line.charAt(index);
            if (c == '=' || c == ':' || isBlank(c)) {
                return line.substring(0, index);
            }
        }
        return line;
    }

    /**
     * Whether {@code text} holds a {@code \\u} not followed by four hex digits, the one escape
     * Properties refuses. A backslash escapes the character after it, so {@code \\\\u} is a
     * backslash and a plain {@code u}.
     */
    private static boolean hasMalformedUnicodeEscape(String text) {
        for (int index = 0; index < text.length(); index++) {
            if (text.charAt(index) != '\\') {
                continue;
            }
            index++;
            if (index < text.length() && text.charAt(index) == 'u') {
                int digits = index + 1;
                if (digits + 4 > text.length()) {
                    return true;
                }
                for (int at = digits; at < digits + 4; at++) {
                    if (!isAsciiHexDigit(text.charAt(at))) {
                        return true;
                    }
                }
                index = digits + 3;
            }
        }
        return false;
    }

    /**
     * Properties reads ASCII hex digits only; {@link Character#digit} also takes other scripts'
     * digits.
     */
    private static boolean isAsciiHexDigit(char c) {
        return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
    }
}
