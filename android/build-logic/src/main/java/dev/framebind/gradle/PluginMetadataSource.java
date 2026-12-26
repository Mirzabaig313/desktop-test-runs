package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.regex.Pattern;
import org.gradle.api.GradleException;

/**
 * The Kotlin that {@code generatePluginMetadata<Variant>} writes into the app's unit-test
 * sources: one object holding, for each plugin entry of the manifest, the class name and the
 * channel, sensitive flag and message limit the plugin's crate declares in its {@code
 * [package.metadata.framebind]}; an object with the comparison, {@code assertMatches}, which
 * reads the three values off the plugin's class as the companion constants {@code CHANNEL},
 * {@code SENSITIVE} and {@code MAX_MESSAGE_BYTES}, without building the plugin; and a JUnit
 * test that calls it for each entry. A module with no plugin entry gets none of the three files.
 * The text is a pure function of the entries, so the tests read it without a build.
 *
 * <p>Every value written comes from the manifest, whose class names the reader checks, or from
 * the plugin list, whose fields {@link PluginCrate#fromListLine} checks, so none needs more than
 * Kotlin's string and identifier escapes, which this class applies.
 */
final class PluginMetadataSource {
    /** The object's name and the test class's prefix. */
    static final String OBJECT_NAME = "FramebindPluginMetadata";

    /** The test class's name. */
    static final String TEST_NAME = OBJECT_NAME + "Test";

    /** The name of the object that holds the comparison. */
    static final String CHECK_NAME = OBJECT_NAME + "Check";

    /** The JUnit the generated test needs, as the line a developer writes. */
    static final String JUNIT_DEPENDENCY = "testImplementation(\"junit:junit:4.13.2\")";

    private static final String JUNIT_MODULE = "junit:junit";
    private static final Pattern PLAIN_IDENTIFIER = Pattern.compile("[A-Za-z_][A-Za-z0-9_]*");
    /** Kotlin's hard keywords: a class named like one needs quoting to be an identifier. */
    private static final Set<String> KEYWORDS =
            Set.of(
                    "as", "break", "class", "continue", "do", "else", "false", "for", "fun", "if",
                    "in", "interface", "is", "null", "object", "package", "return", "super",
                    "this", "throw", "true", "try", "typealias", "typeof", "val", "var", "when",
                    "while");

    /** The test's imports and the comment that says what it compares. */
    private static final String TEST_PREAMBLE =
            """
            import org.junit.Test

            /**
             * Each plugin class of the app's manifest exists, is a plugin, and declares, as its
             * companion constants, the channel, limit and flag its crate's
             * [package.metadata.framebind] has. See [FramebindPluginMetadataCheck].
             */
            """;

    /**
     * The check's text. The dollars in the messages are Kotlin's own templates, so the text block
     * holds them as written.
     */
    private static final String CHECK_BODY =
            """
            import dev.framebind.host.plugin.Plugin
            import java.lang.reflect.Modifier
            import org.junit.Assert.assertEquals

            /**
             * The comparison of a plugin class with its crate's [package.metadata.framebind]. It
             * reads the class's companion constants `CHANNEL`, `SENSITIVE` and `MAX_MESSAGE_BYTES`
             * (`const val`, which Kotlin compiles to public static fields of the class), so it
             * builds no plugin and needs no constructor of a particular shape. Each refusal is an
             * [AssertionError] that names the class.
             */
            object FramebindPluginMetadataCheck {
                /** Fails unless [className] is a [Plugin] whose constants equal the arguments. */
                fun assertMatches(
                    className: String,
                    channel: String,
                    sensitive: Boolean,
                    maxMessage: Int,
                ) {
                    val type = try {
                        Class.forName(className, false, javaClass.classLoader)
                    } catch (e: ClassNotFoundException) {
                        refuse("$className is not on the unit tests' classpath")
                    }
                    if (!Plugin::class.java.isAssignableFrom(type)) {
                        refuse("$className is not a dev.framebind.host.plugin.Plugin")
                    }
                    assertEquals("$className.CHANNEL", channel, constant<String>(type, "CHANNEL"))
                    assertEquals(
                        "$className.SENSITIVE",
                        sensitive,
                        constant<Boolean>(type, "SENSITIVE"),
                    )
                    assertEquals(
                        "$className.MAX_MESSAGE_BYTES",
                        maxMessage,
                        constant<Int>(type, "MAX_MESSAGE_BYTES"),
                    )
                }

                private inline fun <reified T : Any> constant(type: Class<*>, name: String): T {
                    val field = try {
                        type.getField(name)
                    } catch (e: NoSuchFieldException) {
                        refuse(
                            "${type.name} has no public $name; add `const val $name` to its" +
                                " companion object",
                        )
                    }
                    if (!Modifier.isStatic(field.modifiers)) {
                        refuse(
                            "${type.name}.$name is not a static constant; declare it `const val`" +
                                " in its companion object",
                        )
                    }
                    return field.get(null) as? T
                        ?: refuse("${type.name}.$name is not of type ${T::class.simpleName}")
                }

                private fun refuse(message: String): Nothing = throw AssertionError(message)
            }
            """;

    private PluginMetadataSource() {}

    /**
     * One plugin: the manifest's class and its crate's metadata.
     *
     * @param crate the plugin crate's name
     * @param className the Kotlin class, from {@code plugin.<crate>.class}
     * @param channel the crate's {@code channel}
     * @param sensitive the crate's {@code sensitive} flag
     * @param maxMessage the crate's {@code max-message}, in bytes
     */
    record Plugin(
            String crate, String className, String channel, boolean sensitive, int maxMessage) {
        /** The class's name without its package; a nested class keeps its outer class's name. */
        String simpleName() {
            return className.substring(className.lastIndexOf('.') + 1);
        }
    }

    /**
     * Joins the manifest's entries with the plugin list.
     *
     * @param manifest the manifest, named in failures
     * @param classes the Kotlin class of each entry, by crate, in the order to generate
     * @param crates the plugin crates {@code checkPluginList} wrote
     * @return one plugin per entry, in the entries' order
     * @throws GradleException when an entry has no listed crate, or two entries' classes have one
     *     simple name
     */
    static List<Plugin> join(File manifest, Map<String, String> classes, List<PluginCrate> crates) {
        Map<String, PluginCrate> byName = new HashMap<>();
        crates.forEach(crate -> byName.put(crate.name(), crate));
        List<Plugin> plugins = new ArrayList<>();
        Map<String, String> firstCrateOfName = new HashMap<>();
        for (Map.Entry<String, String> entry : classes.entrySet()) {
            PluginCrate crate = byName.get(entry.getKey());
            if (crate == null) {
                throw new GradleException(
                        FailureMessage.of(
                                manifest,
                                AppManifest.PLUGIN_PREFIX + entry.getKey(),
                                "the list of plugin crates the build wrote has no crate of this"
                                        + " name; run checkPluginList"));
            }
            Plugin plugin =
                    new Plugin(
                            crate.name(),
                            entry.getValue(),
                            crate.channel(),
                            crate.sensitive(),
                            crate.maxMessage());
            String other = firstCrateOfName.putIfAbsent(plugin.simpleName(), plugin.crate());
            if (other != null) {
                throw new GradleException(
                        FailureMessage.of(
                                manifest,
                                classKey(plugin.crate()),
                                "the class has the same simple name as the class of "
                                        + classKey(other)
                                        + "; the generated metadata names each plugin by its simple"
                                        + " name, so rename one of the two classes"));
            }
            plugins.add(plugin);
        }
        return plugins;
    }

    /**
     * Refuses an app that has plugin entries but no JUnit for the generated test: a silent skip
     * would leave the two halves able to drift.
     *
     * @param manifest the manifest, named in the failure
     * @param module the app module's Gradle path
     * @param plugins the plugins to generate for
     * @param unitTestDependencies {@code group:name} of every module on the unit tests' classpath
     * @throws GradleException when there are plugins and JUnit is not among the dependencies
     */
    static void requireJunit(
            File manifest,
            String module,
            List<Plugin> plugins,
            Collection<String> unitTestDependencies) {
        if (plugins.isEmpty() || unitTestDependencies.contains(JUNIT_MODULE)) {
            return;
        }
        throw new GradleException(
                FailureMessage.of(
                        manifest,
                        AppManifest.PLUGIN_PREFIX + plugins.get(0).crate(),
                        "the generated metadata test needs "
                                + JUNIT_DEPENDENCY
                                + " in "
                                + module));
    }

    /**
     * The object of constants, or null when there is no plugin: a unit-test source set with a
     * file and no test makes Gradle 9's test task fail, so a module without a plugin entry gets
     * no file.
     *
     * @param packageName the package of the generated files, the module's namespace
     * @param plugins the plugins
     * @return the Kotlin source, or null for none
     */
    static String metadataSource(String packageName, List<Plugin> plugins) {
        if (plugins.isEmpty()) {
            return null;
        }
        StringBuilder source = header(packageName);
        source.append(
                "/** What each plugin crate's [package.metadata.framebind] declares. */\n");
        source.append("object ").append(OBJECT_NAME).append(" {\n");
        for (Plugin plugin : plugins) {
            source.append("    object ").append(identifier(plugin.simpleName())).append(" {\n");
            source.append("        const val CLASS: String = ")
                    .append(literal(plugin.className()))
                    .append('\n');
            source.append("        const val CHANNEL: String = ")
                    .append(literal(plugin.channel()))
                    .append('\n');
            source.append("        const val SENSITIVE: Boolean = ")
                    .append(plugin.sensitive())
                    .append('\n');
            source.append("        const val MAX_MESSAGE_BYTES: Int = ")
                    .append(plugin.maxMessage())
                    .append('\n');
            source.append("    }\n");
        }
        return source.append("}\n").toString();
    }

    /**
     * The JUnit test, or null when there is no plugin.
     *
     * @param packageName the package of the generated files
     * @param plugins the plugins
     * @return the Kotlin source, or null for none
     */
    static String testSource(String packageName, List<Plugin> plugins) {
        if (plugins.isEmpty()) {
            return null;
        }
        StringBuilder source = header(packageName);
        source.append(TEST_PREAMBLE);
        source.append("class ").append(TEST_NAME).append(" {\n");
        for (int i = 0; i < plugins.size(); i++) {
            source.append(i == 0 ? "" : "\n").append(matchesTest(plugins.get(i)));
        }
        return source.append("}\n").toString();
    }

    /**
     * The object that compares a plugin class with its crate's values, or null when there is no
     * plugin. It is the same text for every app apart from the package line; a unit test of the
     * app can call it with classes of its own to see each refusal.
     *
     * @param packageName the package of the generated files
     * @param plugins the plugins
     * @return the Kotlin source, or null for none
     */
    static String checkSource(String packageName, List<Plugin> plugins) {
        if (plugins.isEmpty()) {
            return null;
        }
        return header(packageName).append(CHECK_BODY).toString();
    }

    /**
     * Every file to write, by name without the extension; empty when there is no plugin.
     *
     * @param packageName the package of the generated files
     * @param plugins the plugins
     * @return the Kotlin sources by file name
     */
    static Map<String, String> sources(String packageName, List<Plugin> plugins) {
        Map<String, String> sources = new LinkedHashMap<>();
        if (!plugins.isEmpty()) {
            sources.put(OBJECT_NAME, metadataSource(packageName, plugins));
            sources.put(CHECK_NAME, checkSource(packageName, plugins));
            sources.put(TEST_NAME, testSource(packageName, plugins));
        }
        return sources;
    }

    private static String matchesTest(Plugin plugin) {
        return "    @Test\n"
                + "    fun "
                + identifier(plugin.simpleName() + "MatchesItsCrateMetadata")
                + "() {\n"
                + "        "
                + CHECK_NAME
                + ".assertMatches(\n"
                + "            "
                + constant(plugin, "CLASS")
                + ",\n"
                + "            "
                + constant(plugin, "CHANNEL")
                + ",\n"
                + "            "
                + constant(plugin, "SENSITIVE")
                + ",\n"
                + "            "
                + constant(plugin, "MAX_MESSAGE_BYTES")
                + ",\n"
                + "        )\n"
                + "    }\n";
    }

    private static String constant(Plugin plugin, String name) {
        return OBJECT_NAME + "." + identifier(plugin.simpleName()) + "." + name;
    }

    private static StringBuilder header(String packageName) {
        return new StringBuilder(
                "// Written by the Gradle plugin dev.framebind.app from framebind-app.properties"
                        + " and the plugin crates'\n// Cargo.toml files. Do not edit.\npackage "
                        + packageName
                        + "\n\n");
    }

    /** A Kotlin string literal; a dollar is escaped so it does not start a template. */
    private static String literal(String text) {
        return "\"" + text.replace("\\", "\\\\").replace("\"", "\\\"").replace("$", "\\$") + "\"";
    }

    /** {@code name} as a Kotlin identifier: quoted when it is a keyword or has a dollar. */
    private static String identifier(String name) {
        if (PLAIN_IDENTIFIER.matcher(name).matches() && !KEYWORDS.contains(name)) {
            return name;
        }
        return "`" + name + "`";
    }

    private static String classKey(String crate) {
        return AppManifest.PLUGIN_PREFIX + crate + ".class";
    }
}
