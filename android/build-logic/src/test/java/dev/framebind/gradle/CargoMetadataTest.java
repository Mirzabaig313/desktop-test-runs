package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Set;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.function.ThrowingRunnable;
import org.junit.rules.TemporaryFolder;

/**
 * The walk of {@code cargo metadata}'s output from the app's crate, the plugin crates' metadata,
 * and the comparison with the manifest's {@code plugin.*} entries.
 */
public class CargoMetadataTest {
    private static final File MANIFEST = new File("/ws/app/framebind-app.properties");

    /** Where a failed run's output is kept. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();
    private static final String DEMO = CargoJson.plugin("example.demo");
    private static final String CHANNEL_FORM =
            "channel: must be two or more parts joined by dots, each of lower-case letters, digits,"
                    + " '_' or '-',"
                    + " at most 128 characters";

    /** The app depends on a widget crate that depends on the plugin crate: the transitive case. */
    private static CargoJson transitive() {
        return new CargoJson()
                .member("example-app")
                .pkg("example-app", null, "example-widgets")
                .pkg("example-widgets", null, "example-plugin")
                .pkg("example-plugin", DEMO);
    }

    @Test
    public void pluginsMatch() {
        CargoMetadata.Tree tree = walk(transitive().build());
        assertEquals(Set.of("example-plugin"), tree.plugins().keySet());
        assertTrue(problems(tree, "example-plugin").isEmpty());
        assertEquals(
                "example-plugin channel=example.demo sensitive=false max-message=1048576",
                tree.plugins().get("example-plugin").listLine());
    }

    @Test
    public void pluginWithoutEntry() {
        assertEquals(
                List.of(
                        "framebind-app: /ws/app/framebind-app.properties: plugin.example-plugin:"
                                + " is a plugin crate in the dependencies of the crate"
                                + " app.rust.crate names; add this key's .module and .class"
                                + " entries"),
                problems(walk(transitive().build())));
    }

    @Test
    public void entryWithoutCrate() {
        assertEquals(
                List.of(
                        "framebind-app: /ws/app/framebind-app.properties: plugin.other-plugin: no"
                                + " crate of this name is in the normal dependencies of the"
                                + " crate app.rust.crate names; remove the entry or add the"
                                + " dependency"),
                problems(walk(transitive().build()), "example-plugin", "other-plugin"));
    }

    @Test
    public void entryForANonPluginCrate() {
        assertEquals(
                List.of(
                        "framebind-app: /ws/app/framebind-app.properties: plugin.example-widgets:"
                                + " is in the dependencies of the crate app.rust.crate names,"
                                + " but its Cargo.toml has no [package.metadata.framebind]"
                                + " kind = \"plugin\""),
                problems(walk(transitive().build()), "example-plugin", "example-widgets"));
    }

    @Test
    public void pluginOnlyAsDevOrBuildDependencyIsNotInTheLibrary() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-plugin:dev", "build-plugin:build")
                        .pkg("example-plugin", DEMO)
                        .pkg("build-plugin", CargoJson.plugin("framebind.build"))
                        .build();
        CargoMetadata.Tree tree = walk(json);
        assertTrue(tree.plugins().isEmpty());
        assertTrue(problems(tree).isEmpty());
    }

    @Test
    public void pluginForOnePlatformIsInTheTree() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-plugin@cfg(target_os = \\\"android\\\")")
                        .pkg("example-plugin", DEMO)
                        .build();
        assertEquals(Set.of("example-plugin"), walk(json).plugins().keySet());
    }

    @Test
    public void metadataSensitiveNotBool() {
        assertMetadataFails(
                "\"kind\":\"plugin\",\"channel\":\"example.x\",\"sensitive\":\"no\",\"max-message\""
                        + ":1",
                "sensitive: must be true or false");
    }

    @Test
    public void metadataMaxMessageZero() {
        assertMetadataFails(plugin("0"),
                "max-message: must be a whole number from 1 to 2147483647");
    }

    @Test
    public void metadataMaxMessageTooBig() {
        assertMetadataFails(plugin("3000000000"),
                "max-message: must be a whole number from 1 to 2147483647");
    }

    @Test
    public void metadataMaxMessageFraction() {
        assertMetadataFails(plugin("1.5"),
                "max-message: must be a whole number from 1 to 2147483647");
    }

    @Test
    public void metadataMaxMessageAsText() {
        assertMetadataFails(plugin("\"1048576\""),
                "max-message: must be a whole number from 1 to 2147483647");
    }

    @Test
    public void metadataMaxMessageAtTheLimitPasses() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-plugin")
                        .pkg("example-plugin", CargoJson.framebind(plugin("2147483647")))
                        .build();
        assertEquals(2147483647, walk(json).plugins().get("example-plugin").maxMessage());
    }

    @Test
    public void metadataChannelEmpty() {
        assertMetadataFails(
                "\"kind\":\"plugin\",\"channel\":\"\",\"sensitive\":false,\"max-message\":1",
                CHANNEL_FORM);
    }

    @Test
    public void metadataChannelMissing() {
        assertMetadataFails(
                "\"kind\":\"plugin\",\"sensitive\":false,\"max-message\":1",
                CHANNEL_FORM);
    }

    @Test
    public void metadataKindNotAString() {
        assertMetadataFails(
                "\"kind\":1,\"channel\":\"example.x\",\"sensitive\":false,\"max-message\":1",
                "kind: must be a string");
    }

    @Test
    public void metadataUnknownKey() {
        assertMetadataFails(plugin("1") + ",\"channels\":\"x\"", "channels: unknown key");
    }

    @Test
    public void anUnknownKeyIsWrittenAsAKeyWithItsControlCharactersEscaped() {
        // A key holding ": " and a newline: before, the text after ": " went into the message raw.
        assertMetadataFails(plugin("1") + ",\"a: \\nb\":1", "a: \\u000ab: unknown key");
    }

    @Test
    public void anUnknownKeyAtTheLengthLimitIsWrittenWhole() {
        String key = "k".repeat(PluginCrate.MAX_KEY_SHOWN);
        assertMetadataFails(plugin("1") + ",\"" + key + "\":1", key + ": unknown key");
    }

    @Test
    public void anUnknownKeyPastTheLengthLimitIsCut() {
        String key = "k".repeat(PluginCrate.MAX_KEY_SHOWN + 1);
        assertMetadataFails(
                plugin("1") + ",\"" + key + "\":1",
                "k".repeat(PluginCrate.MAX_KEY_SHOWN) + "...: unknown key");
    }

    @Test
    public void everyMalformedValueIsReported() {
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () -> walk(withPluginMetadata(
                                "\"kind\":\"plugin\",\"sensitive\":1,\"max-message\":0")));
        assertEquals(
                String.join(
                        "\n",
                        prefix(CHANNEL_FORM),
                        prefix("max-message: must be a whole number from 1 to 2147483647"),
                        prefix("sensitive: must be true or false")),
                failure.getMessage());
    }

    @Test
    public void crateNotInWorkspace() {
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () -> CargoMetadata.parse(MANIFEST, transitive().build()).walk(MANIFEST,
                                "other-app"));
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.crate: no member of the"
                        + " workspace at"
                        + " app.rust.workspace has this name",
                failure.getMessage());
    }

    @Test
    public void metadataOutputNotJson() {
        GradleException failure =
                assertThrows(GradleException.class, () -> CargoMetadata.parse(MANIFEST,
                        "warning: not json\n"));
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.workspace: cargo"
                        + " metadata printed"
                        + " output that does not parse as JSON",
                failure.getMessage());
    }

    @Test
    public void aCrateWithoutATargetListIsOfAnotherShape() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null)
                        .build()
                        .replace("\"targets\":[]", "\"targets\":7");
        assertShape(() -> CargoMetadata.parse(MANIFEST, json).libraryName(MANIFEST, "example-app"));
    }

    @Test
    public void aReachedPackageWithoutAGraphNodeIsOfAnotherShape() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "ghost")
                        .pkg("ghost", null)
                        .build()
                        .replace(",{\"id\":\"path+file:///ws/ghost#ghost@0.1.0\",\"deps\":[]}", "");
        assertShape(() -> walk(json));
    }

    @Test
    public void aDependencyOnNoPackageIsOfAnotherShape() {
        // The graph has a node for the dependency, but no package: only the package check
        // catches it, not the missing-node check.
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "ghost")
                        .pkg("ghost", null)
                        .build()
                        .replaceFirst(",\\{\"name\":\"ghost\"[^}]*\\}", "");
        assertShape(() -> walk(json));
    }

    @Test
    public void aDependencyWithoutItsKindsIsOfAnotherShape() {
        String json =
                transitive()
                        .build()
                        .replaceFirst(
                                "\"dep_kinds\":\\[\\{\"kind\":null,\"target\":null\\}\\]",
                                "\"dep_kinds\":7");
        assertShape(() -> walk(json));
    }

    @Test
    public void aDependencyKindWithoutItsKindIsOfAnotherShape() {
        String json =
                transitive()
                        .build()
                        .replaceFirst(
                                "\\{\"kind\":null,\"target\":null\\}", "{\"target\":null}");
        assertShape(() -> walk(json));
    }

    @Test
    public void aFramebindTableThatIsNoTableFails() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-plugin")
                        .pkg("example-plugin", "{\"framebind\":7}")
                        .build();
        GradleException failure = assertThrows(GradleException.class, () -> walk(json));
        assertEquals(
                FailureMessage.of(
                        new File("/ws/example-plugin/Cargo.toml"),
                        "package.metadata.framebind",
                        "must be a table"),
                failure.getMessage());
    }

    private static void assertShape(ThrowingRunnable run) {
        GradleException failure = assertThrows(GradleException.class, run);
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.workspace: cargo"
                        + " metadata printed JSON without the fields of format version 1"
                        + " (packages, workspace_members, resolve.nodes)",
                failure.getMessage());
    }

    @Test
    public void metadataOutputOfAnotherShape() {
        GradleException failure =
                assertThrows(GradleException.class, () -> CargoMetadata.parse(MANIFEST,
                        "{\"packages\":7}"));
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.workspace: cargo"
                        + " metadata printed JSON"
                        + " without the fields of format version 1 (packages, workspace_members,"
                        + " resolve.nodes)",
                failure.getMessage());
    }

    @Test
    public void cargoFailureRepeatsItsFirstErrorLine() {
        BoundedProcess.Result run =
                new BoundedProcess.Result(
                        BoundedProcess.Ending.EXITED,
                        101,
                        new byte[0],
                        ("    Updating index\nerror: failed to parse manifest at"
                                        + " `/ws/Cargo.toml`\nCaused by:\n")
                                .getBytes(StandardCharsets.UTF_8),
                        false);
        GradleException failure =
                CargoRun.cargoFailed(
                        MANIFEST,
                        run,
                        new FailureOutput(new File(folder.getRoot(), "kept"), folder.getRoot()));
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.workspace: cargo"
                        + " metadata failed; its output is in kept/cargo-metadata.txt"
                        + " (--stacktrace shows its first error line)",
                failure.getMessage());
        assertEquals(
                "error: failed to parse manifest at `/ws/Cargo.toml`",
                failure.getCause().getMessage());
    }

    @Test
    public void theRecordedGalleryWorkspaceHoldsTheDemoPlugin() throws IOException {
        String json;
        try (InputStream in = getClass().getResourceAsStream("/cargo-metadata/framebind.json")) {
            if (in == null) {
                throw new IOException("no recorded output");
            }
            json = new String(in.readAllBytes(), StandardCharsets.UTF_8);
        }
        CargoMetadata.Tree tree = walk(json, "framebind-gallery-android");
        assertEquals(Set.of("framebind-plugin-demo"), tree.plugins().keySet());
        assertEquals(
                "framebind-plugin-demo channel=framebind.demo sensitive=false max-message=1048576",
                tree.plugins().get("framebind-plugin-demo").listLine());
        assertTrue(tree.packageNames().contains("framebind-widget-pack-example"));
        assertTrue(problems(tree, "framebind-plugin-demo").isEmpty());
    }

    @Test
    public void channelsOutsideTheFormFail() {
        for (String channel : List.of(
                "framebind.x\\nevil channel=framebind.demo",
                "my channel",
                "a=b.c",
                "caf\u00e9.x",
                "a..b",
                ".a.b",
                "a.b.",
                "demo",
                "Framebind.Demo",
                "a.b\\\"c",
                "a." + "b".repeat(127))) {
            assertMetadataFails(
                    "\"kind\":\"plugin\",\"channel\":\"" + channel + "\",\"sensitive\":false,\"max-"
                            + "message\":1",
                    "channel: must be two or more parts joined by dots, each of lower-case letters,"
                            + " digits,"
                            + " '_' or '-', at most 128 characters");
        }
    }

    @Test
    public void theFrameworksChannelPrefixIsRefusedOutsideItsCrates() {
        assertMetadataFails(
                "\"kind\":\"plugin\",\"channel\":\"framebind.x\",\"sensitive\":false,"
                        + "\"max-message\":1",
                "channel: " + RESERVED_PREFIX);
    }

    @Test
    public void aCrateWhoseNameOnlyStartsWithTheWordFramebindCannotUseTheFrameworksPrefix() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "framebindx-clock")
                        .pkg("framebindx-clock", CargoJson.plugin("framebind.clock"))
                        .build();
        GradleException failure = assertThrows(GradleException.class, () -> walk(json));
        assertEquals(
                "framebind-app: /ws/framebindx-clock/Cargo.toml:"
                        + " package.metadata.framebind.channel: "
                        + RESERVED_PREFIX,
                failure.getMessage());
    }

    /** The rule of this check, the only one on the prefix since the Kotlin host's was removed. */
    private static final String RESERVED_PREFIX =
            "the prefix framebind. is reserved for the framework's own crates, whose names start"
                    + " with framebind-; choose a channel with your own prefix";

    @Test
    public void aFrameworkPluginCrateUsesTheFrameworksPrefix() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "framebind-plugin-clock")
                        .pkg("framebind-plugin-clock", CargoJson.plugin("framebind.clock"))
                        .build();
        assertEquals("framebind.clock", walk(json).plugins().get(
                "framebind-plugin-clock").channel());
    }

    @Test
    public void aChannelThatOnlyStartsWithTheWordFramebindPasses() {
        for (String channel : List.of("framebindx.clock", "framebind-tools.clock",
                "example.framebind")) {
            String json =
                    new CargoJson()
                            .member("example-app")
                            .pkg("example-app", null, "example-plugin")
                            .pkg("example-plugin", CargoJson.plugin(channel))
                            .build();
            assertEquals(channel, walk(json).plugins().get("example-plugin").channel());
        }
    }

    @Test
    public void aChannelAtTheLengthLimitPasses() {
        String channel = "a." + "b".repeat(126);
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-plugin")
                        .pkg("example-plugin", CargoJson.plugin(channel))
                        .build();
        assertEquals(channel, walk(json).plugins().get("example-plugin").channel());
    }

    @Test
    public void twoPluginCratesWithOneChannelFail() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-plugin", "other-plugin")
                        .pkg("example-plugin", DEMO)
                        .pkg("other-plugin", DEMO)
                        .build();
        GradleException failure = assertThrows(GradleException.class, () -> walk(json));
        assertEquals(
                "framebind-app: /ws/other-plugin/Cargo.toml: package.metadata.framebind.channel:"
                        + " the same channel"
                        + " as the plugin crate example-plugin; each plugin needs its own",
                failure.getMessage());
    }

    @Test
    public void aPackageNameOutsideTheListsCharacterSetFails() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "bad name")
                        .pkg("bad name", DEMO)
                        .build();
        GradleException failure = assertThrows(GradleException.class, () -> walk(json));
        assertEquals(
                "framebind-app: /ws/bad name/Cargo.toml: package.name: must be letters, digits, '_'"
                        + " or '-'",
                failure.getMessage());
    }

    @Test
    public void anUnknownKindFails() {
        assertMetadataFails(
                "\"kind\":\"plugn\",\"channel\":\"example.x\"",
                "kind: must be one of: plugin");
    }

    @Test
    public void twoVersionsOfOnePluginCrateFail() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-plugin", "example-plugin#2.0.0")
                        .pkg("example-plugin", DEMO)
                        .pkgVersion("example-plugin", "2.0.0", CargoJson.plugin("example.other"))
                        .build();
        GradleException failure = assertThrows(GradleException.class, () -> walk(json));
        assertEquals(
                "framebind-app: /ws/example-plugin-2.0.0/Cargo.toml: package.metadata.framebind:"
                        + " example-plugin is"
                        + " in the graph twice, also at /ws/example-plugin/Cargo.toml; keep one"
                        + " version",
                failure.getMessage());
    }

    @Test
    public void theOtherPathInTheTwiceMessageHasItsControlCharactersEscaped() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-plugin", "example-plugin#2.0.0")
                        .pkg("example-plugin", DEMO)
                        .pkgVersion("example-plugin", "2.0.0", CargoJson.plugin("example.other"))
                        .build()
                        .replace("\"/ws/example-plugin/Cargo.toml\"",
                                "\"/ws/example\\nplugin/Cargo.toml\"");
        GradleException failure = assertThrows(GradleException.class, () -> walk(json));
        assertEquals(
                "framebind-app: /ws/example-plugin-2.0.0/Cargo.toml: package.metadata.framebind:"
                        + " example-plugin is"
                        + " in the graph twice, also at /ws/example\\u000aplugin/Cargo.toml; keep"
                        + " one version",
                failure.getMessage());
    }

    @Test
    public void aCycleEnds() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null, "example-a")
                        .pkg("example-a", null, "example-b")
                        .pkg("example-b", null, "example-a", "example-app", "example-plugin")
                        .pkg("example-plugin", DEMO)
                        .build();
        assertEquals(Set.of("example-plugin"), walk(json).plugins().keySet());
    }

    @Test
    public void wrongTypesAtEveryLevelFail() {
        String good = transitive().build();
        for (String json : List.of(
                good.replace("\"packages\":[", "\"packages\":{\"x\":[")
                        .replace("],\"workspace_members\"", "]},\"workspace_members\""),
                good.replaceFirst("\\{\"name\":\"example-app\"", "7,{\"name\":\"example-app\""),
                good.replaceFirst(
                        "\"id\":\"path\\+file:///ws/example-app#example-app@0.1.0\",\"manifest",
                                "\"id\":1,\"manifest"),
                good.replaceFirst("\"name\":\"example-app\"", "\"name\":null"),
                good.replaceFirst(",\"manifest_path\":\"/ws/example-app/Cargo.toml\"", ""),
                good.replace("\"workspace_members\":[", "\"workspace_members\":[1,"),
                good.replace("\"resolve\":{\"nodes\":[", "\"resolve\":[{\"nodes\":[")
                        .replace("]},\"version\"", "]}],\"version\""),
                good.replace("{\"nodes\":[", "{\"nodes\":{\"x\":[").replace("]},\"version\"",
                        "]}},\"version\""),
                good.replaceFirst("\"deps\":\\[", "\"deps\":7,\"x\":["),
                good.replaceFirst("\"deps\":\\[", "\"deps\":[7,"),
                good.replaceFirst(",\"dep_kinds\":\\[\\{\"kind\":null,\"target\":null\\}\\]", ""),
                good.replaceFirst("\"dep_kinds\":\\[", "\"dep_kinds\":[7,"),
                good.replaceFirst("\"pkg\":\"[^\"]*\"", "\"pkg\":7"))) {
            assertTrue("the case changes the JSON", !json.equals(good));
            GradleException failure = assertThrows(json, GradleException.class, () -> walk(json));
            assertTrue(json + "\n" + failure.getMessage(), failure.getMessage().endsWith(
                    "app.rust.workspace: cargo metadata printed JSON without the fields of format"
                            + " version 1"
                            + " (packages, workspace_members, resolve.nodes)"));
        }
    }

    @Test
    public void aDuplicatePackageIdFails() {
        String json =
                new CargoJson()
                        .member("example-app")
                        .pkg("example-app", null)
                        .pkg("example-app", null)
                        .build();
        GradleException failure = assertThrows(GradleException.class, () -> walk(json));
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.workspace: cargo"
                        + " metadata printed two"
                        + " packages with one id",
                failure.getMessage());
    }

    @Test
    public void nestingTooDeepToParseFails() {
        String json = "[".repeat(100_000) + "]".repeat(100_000);
        GradleException failure = assertThrows(GradleException.class, () -> CargoMetadata.parse(
                MANIFEST, json));
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.workspace: cargo"
                        + " metadata printed JSON"
                        + " nested too deeply to parse",
                failure.getMessage());
    }

    private static String plugin(String maxMessage) {
        return "\"kind\":\"plugin\",\"channel\":\"example.x\",\"sensitive\":false,"
                + "\"max-message\":"
                + maxMessage;
    }

    private static String withPluginMetadata(String fields) {
        return new CargoJson()
                .member("example-app")
                .pkg("example-app", null, "example-plugin")
                .pkg("example-plugin", CargoJson.framebind(fields))
                .build();
    }

    private static void assertMetadataFails(String fields, String keyAndWhat) {
        GradleException failure = assertThrows(GradleException.class, () -> walk(withPluginMetadata(
                fields)));
        assertEquals(prefix(keyAndWhat), failure.getMessage());
    }

    private static String prefix(String keyAndWhat) {
        return "framebind-app: /ws/example-plugin/Cargo.toml: package.metadata.framebind."
                + keyAndWhat;
    }

    private static CargoMetadata.Tree walk(String json) {
        return walk(json, "example-app");
    }

    private static CargoMetadata.Tree walk(String json, String appCrate) {
        return CargoMetadata.parse(MANIFEST, json).walk(MANIFEST, appCrate);
    }

    private static List<String> problems(CargoMetadata.Tree tree, String... entries) {
        return CheckPluginListTask.listProblems(MANIFEST, Set.of(entries), tree);
    }
}
