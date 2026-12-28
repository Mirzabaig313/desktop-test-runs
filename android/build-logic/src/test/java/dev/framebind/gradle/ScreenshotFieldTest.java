package dev.framebind.gradle;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import java.util.List;
import org.junit.Test;

public class ScreenshotFieldTest {
    @Test
    public void anAbsentFieldBlocksScreenshots() {
        assertTrue(CheckAppVariantTask.blocksScreenshots(List.of()));
    }

    @Test
    public void theTextFalseBlocksScreenshots() {
        assertTrue(CheckAppVariantTask.blocksScreenshots(List.of("false")));
        assertTrue(CheckAppVariantTask.blocksScreenshots(List.of(" false\t")));
    }

    @Test
    public void everyOtherValueCountsAsAllowing() {
        for (String value :
                List.of(
                        "true",
                        "true ",
                        "!false",
                        "Boolean.TRUE",
                        "(true)",
                        "true && true",
                        "FALSE",
                        "",
                        "false;")) {
            assertFalse(value, CheckAppVariantTask.blocksScreenshots(List.of(value)));
        }
    }
}
