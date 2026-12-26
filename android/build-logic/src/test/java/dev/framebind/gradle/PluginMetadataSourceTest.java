package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import dev.framebind.gradle.PluginMetadataSource.Plugin;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * The Kotlin the plugin generates from the manifest's plugin entries and the plugin crates'
 * metadata, as a pure function: its text, and the failures before it is written.
 */
public class PluginMetadataSourceTest {
    private static final File MANIFEST = new File("app/framebind-app.properties");
    private static final File LIST = new File("app/build/framebind/plugins.txt");

    private static final Plugin CLOCK =
            new Plugin(
                    "example-clock",
                    "dev.framebind.example.ClockPlugin",
                    "example.clock",
                    true,
                    2048);

    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static String message(Runnable action) {
        return assertThrows(GradleException.class, action::run).getMessage();
    }

    @Test
    public void everyEntryTakesItsCratesMetadata() {
        Map<String, String> classes = new TreeMap<>();
        classes.put("example-clock", "dev.framebind.example.ClockPlugin");
        List<PluginCrate> crates =
                List.of(new PluginCrate("example-clock", "example.clock", true, 2048));
        assertEquals(List.of(CLOCK), PluginMetadataSource.join(MANIFEST, classes, crates));
    }

    @Test
    public void anEntryWithoutAListedCrateFails() {
        Map<String, String> classes = Map.of("example-clock", "a.B");
        assertEquals(
                "framebind-app: app/framebind-app.properties: plugin.example-clock: the list of"
                        + " plugin crates the build wrote has no crate of this name; run"
                        + " checkPluginList",
                message(() -> PluginMetadataSource.join(MANIFEST, classes, List.of())));
    }

    @Test
    public void twoClassesWithOneSimpleNameFailNamingBothKeys() {
        Map<String, String> classes = new TreeMap<>();
        classes.put("example-a", "one.Plugin");
        classes.put("example-b", "two.Plugin");
        List<PluginCrate> crates =
                List.of(
                        new PluginCrate("example-a", "example.a", false, 10),
                        new PluginCrate("example-b", "example.b", false, 10));
        assertEquals(
                "framebind-app: app/framebind-app.properties: plugin.example-b.class: the class has"
                        + " the same simple name as the class of plugin.example-a.class; the"
                        + " generated metadata names each plugin by its simple name, so rename one"
                        + " of the two classes",
                message(() -> PluginMetadataSource.join(MANIFEST, classes, crates)));
    }

    @Test
    public void metadataHoldsOneObjectPerPlugin() {
        String source =
                PluginMetadataSource.metadataSource("dev.framebind.example", List.of(CLOCK));
        assertTrue(source, source.contains("package dev.framebind.example\n"));
        assertTrue(source, source.contains("object FramebindPluginMetadata {"));
        assertTrue(source, source.contains("    object ClockPlugin {"));
        assertTrue(
                source,
                source.contains(
                        "const val CLASS: String = \"dev.framebind.example.ClockPlugin\""));
        assertTrue(source, source.contains("const val CHANNEL: String = \"example.clock\""));
        assertTrue(source, source.contains("const val SENSITIVE: Boolean = true"));
        assertTrue(source, source.contains("const val MAX_MESSAGE_BYTES: Int = 2048"));
    }

    @Test
    public void everyPluginGivesThreeFiles() {
        Map<String, String> sources =
                PluginMetadataSource.sources("dev.framebind.example", List.of(CLOCK));
        assertEquals(
                List.of(
                        "FramebindPluginMetadata",
                        "FramebindPluginMetadataCheck",
                        "FramebindPluginMetadataTest"),
                List.copyOf(new TreeMap<>(sources).keySet()));
    }

    @Test
    public void noPluginGivesNoSource() {
        // A unit-test source set with a file and no test makes Gradle 9's test task fail, so a
        // module without a plugin entry gets no file at all.
        assertNull(PluginMetadataSource.metadataSource("dev.framebind.example", List.of()));
        assertNull(PluginMetadataSource.testSource("dev.framebind.example", List.of()));
        assertNull(PluginMetadataSource.checkSource("dev.framebind.example", List.of()));
        assertTrue(PluginMetadataSource.sources("dev.framebind.example", List.of()).isEmpty());
    }

    @Test
    public void aDollarInAClassNameDoesNotStartAKotlinTemplate() {
        Plugin nested =
                new Plugin(
                        "example-clock",
                        "dev.example.Outer$ClockPlugin",
                        "example.clock",
                        false,
                        1);
        String source = PluginMetadataSource.metadataSource("dev.example", List.of(nested));
        assertTrue(source, source.contains("\"dev.example.Outer\\$ClockPlugin\""));
        // A dollar is not a Kotlin identifier character, so the name is quoted.
        assertTrue(source, source.contains("object `Outer$ClockPlugin` {"));
        String test = PluginMetadataSource.testSource("dev.example", List.of(nested));
        assertTrue(test, test.contains("fun `Outer$ClockPluginMatchesItsCrateMetadata`()"));
        assertTrue(test, test.contains("FramebindPluginMetadata.`Outer$ClockPlugin`.CLASS"));
    }

    @Test
    public void aSimpleNameThatIsAKeywordIsQuoted() {
        Plugin keyword =
                new Plugin("example-clock", "dev.example.object", "example.clock", false, 1);
        String source = PluginMetadataSource.metadataSource("dev.example", List.of(keyword));
        assertTrue(source, source.contains("object `object` {"));
    }

    @Test
    public void theTestCallsTheSharedCheckForEachPlugin() {
        String source = PluginMetadataSource.testSource("dev.framebind.example", List.of(CLOCK));
        assertTrue(source, source.contains("class FramebindPluginMetadataTest {"));
        assertTrue(source, source.contains("fun ClockPluginMatchesItsCrateMetadata()"));
        assertTrue(
                source,
                source.contains(
                        "FramebindPluginMetadataCheck.assertMatches(\n"
                                + "            FramebindPluginMetadata.ClockPlugin.CLASS,\n"
                                + "            FramebindPluginMetadata.ClockPlugin.CHANNEL,\n"
                                + "            FramebindPluginMetadata.ClockPlugin.SENSITIVE,\n"
                                + "            FramebindPluginMetadata.ClockPlugin."
                                + "MAX_MESSAGE_BYTES,\n"
                                + "        )"));
    }

    @Test
    public void noPluginClassIsBuiltOrSkipped() {
        // The check reads constants off the class, so a constructor with parameters is no reason
        // to skip a plugin and no plugin is instantiated.
        for (String source :
                List.of(
                        PluginMetadataSource.testSource("dev.framebind.example", List.of(CLOCK)),
                        PluginMetadataSource.checkSource(
                                "dev.framebind.example", List.of(CLOCK)))) {
            assertFalse(source, source.contains("assumeTrue"));
            assertFalse(source, source.contains("newInstance"));
            assertFalse(source, source.contains("constructors"));
        }
    }

    @Test
    public void theCheckReadsTheConstantsOffTheClass() {
        String source = PluginMetadataSource.checkSource("dev.framebind.example", List.of(CLOCK));
        assertTrue(source, source.contains("package dev.framebind.example\n"));
        assertTrue(source, source.contains("object FramebindPluginMetadataCheck {"));
        assertTrue(
                source,
                source.contains(
                        "fun assertMatches(\n"
                                + "        className: String,\n"
                                + "        channel: String,\n"
                                + "        sensitive: Boolean,\n"
                                + "        maxMessage: Int,\n"
                                + "    ) {"));
        assertTrue(source, source.contains("Class.forName(className, false,"));
        assertTrue(source, source.contains("Plugin::class.java.isAssignableFrom(type)"));
        for (String name : new String[] {"CHANNEL", "SENSITIVE", "MAX_MESSAGE_BYTES"}) {
            assertTrue(name, source.contains("constant<"));
            assertTrue(name, source.contains("\"" + name + "\""));
        }
        assertTrue(source, source.contains("add `const val $name` to its"));
    }

    @Test
    public void entriesWithoutJunitFailNamingTheFirstCrate() {
        assertEquals(
                "framebind-app: app/framebind-app.properties: plugin.example-clock: the generated"
                        + " metadata test needs testImplementation(\"junit:junit:4.13.2\") in"
                        + " :app",
                message(
                        () ->
                                PluginMetadataSource.requireJunit(
                                        MANIFEST, ":app", List.of(CLOCK), List.of("other:lib"))));
    }

    @Test
    public void junitOnTheClasspathPasses() {
        PluginMetadataSource.requireJunit(
                MANIFEST, ":app", List.of(CLOCK), List.of("other:lib", "junit:junit"));
    }

    @Test
    public void noEntryNeedsNoJunit() {
        PluginMetadataSource.requireJunit(MANIFEST, ":app", List.of(), List.of());
    }

    @Test
    public void aListLineGivesItsCrate() {
        assertEquals(
                new PluginCrate("example-clock", "example.clock", true, 2048),
                PluginCrate.fromListLine(
                        LIST,
                        "example-clock channel=example.clock sensitive=true max-message=2048"));
    }

    @Test
    public void aMalformedListLineFailsNamingTheList() {
        for (String line :
                new String[] {
                    "",
                    "example-clock",
                    "example-clock channel=a.b sensitive=maybe max-message=1",
                    "example-clock channel=a.b sensitive=true max-message=x",
                    "example-clock channel=a.b sensitive=true max-message=99999999999",
                    "example-clock channel=a.b sensitive=true max-message=1 extra=1",
                }) {
            assertEquals(
                    line,
                    "framebind-app: app/build/framebind/plugins.txt: pluginList: a line is not"
                            + " a plugin crate's name, channel, sensitive flag and message limit;"
                            + " run checkPluginList again",
                    message(() -> PluginCrate.fromListLine(LIST, line)));
        }
    }

    @Test
    public void aListThatIsMissingFailsNamingTheList() throws IOException {
        File list = new File(folder.getRoot(), "plugins.txt");
        assertEquals(
                "framebind-app: " + list.getPath() + ": pluginList: cannot be read",
                message(() -> GeneratePluginMetadataTask.readPluginList(list)));
    }

    @Test
    public void aListThatIsNotUtf8FailsNamingTheList() throws IOException {
        File list = folder.newFile("plugins.txt");
        Files.write(list.toPath(), new byte[] {'a', ' ', (byte) 0xff, '\n'});
        assertEquals(
                "framebind-app: " + list.getPath() + ": pluginList: cannot be read",
                message(() -> GeneratePluginMetadataTask.readPluginList(list)));
    }

    @Test
    public void aReadableListGivesItsCrates() throws IOException {
        File list = folder.newFile("plugins.txt");
        Files.writeString(
                list.toPath(),
                "example-clock channel=example.clock sensitive=true max-message=2048\n");
        assertEquals(
                List.of(new PluginCrate("example-clock", "example.clock", true, 2048)),
                GeneratePluginMetadataTask.readPluginList(list));
    }
}
