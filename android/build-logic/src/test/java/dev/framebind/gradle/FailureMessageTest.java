package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;

import java.io.File;
import org.junit.Test;

/**
 * A file or key that could forge a line of the build output is written escaped: a library's
 * component {@code android:name} reaches a key from the merged manifest (rule 76).
 */
public class FailureMessageTest {
    private static final String WHAT = "is wrong";

    @Test
    public void aControlCharacterIsEscaped() {
        assertEscaped("\n", "\\u000a");
    }

    @Test
    public void theLineSeparatorIsEscaped() {
        assertEscaped(" ", "\\u2028");
    }

    @Test
    public void theParagraphSeparatorIsEscaped() {
        assertEscaped(" ", "\\u2029");
    }

    @Test
    public void theRightToLeftOverrideIsEscaped() {
        assertEscaped("‮", "\\u202e");
    }

    @Test
    public void theLeftToRightIsolateIsEscaped() {
        assertEscaped("⁦", "\\u2066");
    }

    @Test
    public void theNextLineCharacterIsEscaped() {
        assertEscaped("\u0085", "\\u0085");
    }

    @Test
    public void theZeroWidthSpaceIsEscaped() {
        assertEscaped("\u200b", "\\u200b");
    }

    @Test
    public void theByteOrderMarkIsEscaped() {
        assertEscaped("\ufeff", "\\ufeff");
    }

    @Test
    public void aBackslashIsDoubledSoATextEscapeCannotPassForARealOne() {
        assertEscaped("\\", "\\\\");
        assertEquals("a\\\\u000ab", FailureMessage.printable("a\\u000ab"));
    }

    @Test
    public void aLoneHighSurrogateIsEscaped() {
        assertEscaped("\ud800", "\\ud800");
    }

    @Test
    public void aLoneLowSurrogateIsEscaped() {
        assertEscaped("\udc00", "\\udc00");
    }

    @Test
    public void aCutKeepsTheTextWithinTheLimit() {
        assertEquals("abc", FailureMessage.cut("abcdef", 3));
        assertEquals("abc", FailureMessage.cut("abc", 3));
    }

    @Test
    public void aCutThatFallsInsideAPairDropsTheWholePair() {
        String pair = new String(Character.toChars(0x1D400));
        assertEquals("ab", FailureMessage.cut("ab" + pair + "c", 3));
        assertEquals("ab" + pair, FailureMessage.cut("ab" + pair + "c", 4));
    }

    @Test
    public void aFormatCharacterAboveTheBasicPlaneIsEscapedAsItsTwoHalves() {
        // U+E0001, LANGUAGE TAG: of the FORMAT class, written in UTF-16 as two surrogates.
        assertEscaped(new String(Character.toChars(0xE0001)), "\\udb40\\udc01");
    }

    @Test
    public void lettersAboveTheBasicPlaneStayAsTheyAre() {
        String text = "a." + new String(Character.toChars(0x1D400)) + "é";
        assertEquals(text, FailureMessage.printable(text));
    }

    /** {@code raw} inside a file's path and a key is written as {@code escaped} in both. */
    private static void assertEscaped(String raw, String escaped) {
        File file = new File("/a/app" + raw + "/framebind-app.properties");
        String key = "com.example" + raw + ".Receiver";
        assertEquals(
                "framebind-app: /a/app"
                        + escaped
                        + "/framebind-app.properties: com.example"
                        + escaped
                        + ".Receiver: "
                        + WHAT,
                FailureMessage.of(file, key, WHAT));
        assertEquals("x" + escaped + "y", FailureMessage.printable("x" + raw + "y"));
    }
}
