package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Checks what {@link java.util.Properties} accepts silently or reports without a line: a key given
 * twice, a line that continues on the next one, and a malformed {@code \\u} escape.
 *
 * <p>Keys may hold no backslash, since a key could be written in several ways with escapes. White
 * space, comments and separators are read as Properties does.
 */
final class ManifestLineScan {
    private ManifestLineScan() {}

    /**
     * One message for each problem.
     *
     * @param file the manifest, named in each message
     * @param text the manifest's text
     */
    static List<String> scan(File file, String text) {
        List<String> problems = new ArrayList<>();
        Map<String, Integer> firstLineOfKey = new HashMap<>();
        String[] lines = text.split("\r\n|\r|\n", -1);
        boolean continued = false;
        for (int index = 0; index < lines.length; index++) {
            String line = stripLeadingBlanks(lines[index]);
            // The line after a continued one belongs to its value.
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

    /** White space as Properties counts it. */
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

    /** The key as Properties reads it. */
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
     * Whether a {@code \\u} is not followed by four hex digits. In {@code \\\\u} the first
     * backslash escapes the second.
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

    /** Properties reads ASCII digits only, unlike {@link Character#digit}. */
    private static boolean isAsciiHexDigit(char c) {
        return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
    }
}
