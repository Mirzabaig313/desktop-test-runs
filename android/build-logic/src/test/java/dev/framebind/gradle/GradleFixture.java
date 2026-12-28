package dev.framebind.gradle;

import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import org.gradle.testkit.runner.GradleRunner;

/**
 * A project in a temporary folder with one app module that applies the plugin, built with TestKit
 * and {@code --offline}.
 */
final class GradleFixture {
    /** Passes every check. */
    static final String VALID_MANIFEST =
            String.join(
                    "\n",
                    "app.android.id = dev.framebind.example",
                    "app.android.project = ..",
                    "app.rust.workspace = ..",
                    "app.rust.crate = example-app-android",
                    "");

    /** An {@code <application>} that meets every rule for the merged manifest. */
    static final String APP_APPLICATION =
            String.join(
                    "\n",
                    "    <application android:memtagMode=\"async\"",
                    "        android:allowBackup=\"false\"",
                    "        android:dataExtractionRules=\"@xml/data_extraction_rules\">",
                    "        <activity android:name=\".MainActivity\" android:exported=\"true\"",
                    "            android:hardwareAccelerated=\"false\"",
                    "           "
                            + " android:configChanges=\"orientation|screenSize|smallestScreenSize|s"
                            + "creenLayout\">",
                    "            <intent-filter>",
                    "                <action android:name=\"android.intent.action.MAIN\" />",
                    "                <category"
                            + " android:name=\"android.intent.category.LAUNCHER\" />",
                    "            </intent-filter>",
                    "        </activity>",
                    "    </application>",
                    "");

    /** Relative to android/build-logic, where the tests run. */
    static final File GALLERY_EXTRACTION_RULES =
            new File("../gallery/src/main/res/xml/data_extraction_rules.xml");

    static final String APP_LIBRARY = "\n[lib]\ncrate-type = [\"cdylib\"]\n";

    /** Exports the host's entry point, as {@code framebind_android::app!} does. */
    static final String ENTRY_POINT_SOURCE =
            "#[no_mangle]\npub extern \"C\" fn Java_dev_framebind_host_RustBridge_nativeCreate()"
                    + " {}\n";

    /** Prints from a task, since the Android plugin refuses reads while Gradle configures. */
    private static final String PRINT_VARIANT_SETTINGS =
            String.join(
                    "\n",
                    "androidComponents { onVariants { v ->",
                    "    println(\"applicationId=\" + v.applicationId.get())",
                    "    val versionName = v.outputs.single().versionName",
                    "    val fields = v.buildConfigFields",
                    "    tasks.register(\"printSettings\" + v.name.replaceFirstChar {"
                            + " it.uppercase() }) {",
                    "        doLast {",
                    "            println(v.name + \".versionName=\" + versionName.orNull)",
                    "            println(v.name + \".ALLOW_SCREENSHOTS=\"",
                    "                + fields?.get()?.get(\"ALLOW_SCREENSHOTS\")?.value)",
                    "        }",
                    "    }",
                    "} }",
                    "tasks.register(\"printAbis\") {",
                    "    val filters = android.defaultConfig.ndk.abiFilters.sorted()",
                    "    doLast { println(\"abis=\" + filters) }",
                    "}",
                    "");

    final File root;
    final File app;

    /** Each crate of the workspace with its dependencies, for the lock file. */
    private final Map<String, List<String>> crates = new TreeMap<>();

    /** Writes the project with a valid manifest. */
    GradleFixture(File folder) throws IOException {
        root = folder.getCanonicalFile();
        app = new File(root, "app");
        String sdkDir = System.getProperty("framebind.test.androidSdk");
        assertTrue(
                "the test task passes the Android SDK's folder (ANDROID_HOME or local.properties)",
                sdkDir != null && !sdkDir.isEmpty());
        // Every check of a variant runs `cargo metadata`.
        Executables.cargo(new File(root, "app/framebind-app.properties"));
        writeSettings(false);
        write("build.gradle.kts", "plugins { id(\"dev.framebind.app\") apply false }\n");
        write("local.properties", "sdk.dir=" + sdkDir + "\n");
        // The Android plugin needs more than the daemon's default heap. TestKit has no dependency
        // cache, so no Kotlin library can be added.
        write(
                "gradle.properties",
                "org.gradle.jvmargs=-Xmx1536m\nkotlin.stdlib.default.dependency=false\n");
        // A real Cargo workspace, since cargo runs in it.
        write(
                "Cargo.toml",
                "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n\n"
                        + "[profile.android-dev]\ninherits = \"dev\"\n");
        // Without it cargo uses the default toolchain, which may lack the Android targets.
        Files.copy(
                new File("../../rust-toolchain.toml").toPath(),
                new File(root, "rust-toolchain.toml").toPath());
        writeCrate("example-app-android", APP_LIBRARY);
        writeAppLibrary(ENTRY_POINT_SOURCE);
        write("app/framebind-app.properties", VALID_MANIFEST);
        writeAndroidManifest("app", APP_APPLICATION);
        // A file that an app ships.
        write(
                "app/src/main/res/xml/data_extraction_rules.xml",
                Files.readString(GALLERY_EXTRACTION_RULES.toPath()));
        writeAppBuildFile("", "");
    }

    File manifest() {
        return new File(app, "framebind-app.properties");
    }

    File buildFile() {
        return new File(app, "build.gradle.kts");
    }

    /**
     * Writes the app module's build file, with {@code insideAndroid} in its {@code android {}}
     * block and {@code after} after it.
     */
    void writeAppBuildFile(String insideAndroid, String after) throws IOException {
        write(
                "app/build.gradle.kts",
                "plugins { id(\"dev.framebind.app\") }\n"
                        + "android {\n"
                        + "    namespace = \"dev.framebind.example\"\n"
                        + "    compileSdk = 36\n"
                        + "    defaultConfig { minSdk = 30; versionName = \"0.1.0\" }\n"
                        // Without a signature the Android plugin has no installRelease task.
                        + "    buildTypes { getByName(\"release\") {"
                        + " signingConfig = signingConfigs.getByName(\"debug\") } }\n"
                        + insideAndroid
                        + "}\n"
                        + PRINT_VARIANT_SETTINGS
                        + after);
    }

    /** Adds the library module {@code :lib}, whose Android manifest holds {@code manifestBody}. */
    void addLibrary(String manifestBody) throws IOException {
        addLibrary(manifestBody, "implementation");
    }

    /**
     * The app depends on the library through {@code configuration}, such as {@code
     * androidTestImplementation}.
     */
    void addLibrary(String manifestBody, String configuration) throws IOException {
        writeSettings(true);
        write(
                "lib/build.gradle.kts",
                "plugins { id(\"com.android.library\") }\n"
                        + "android { namespace = \"dev.framebind.example.lib\"; compileSdk = 36;"
                        + " defaultConfig { minSdk = 30 } }\n");
        writeAndroidManifest("lib", manifestBody);
        writeAppBuildFile("", "dependencies { " + configuration + "(project(\":lib\")) }\n");
    }

    /**
     * Writes {@code crates/<name>} with an empty {@code src/lib.rs}.
     *
     * @param name the package name
     * @param metadata TOML to follow {@code [package]}, or an empty text
     * @param dependencies other crates of the workspace
     */
    void writeCrate(String name, String metadata, String... dependencies) throws IOException {
        StringBuilder toml =
                new StringBuilder("[package]\nname = \"" + name + "\"\nversion = \"0.1.0\"\nedition"
                        + " = \"2021\"\n");
        toml.append(metadata).append("\n[dependencies]\n");
        for (String dependency : dependencies) {
            toml.append(dependency).append(" = { path = \"../").append(dependency).append("\" }\n");
        }
        write("crates/" + name + "/Cargo.toml", toml.toString());
        write("crates/" + name + "/src/lib.rs", "");
        crates.put(name, List.of(dependencies));
        writeLockFile();
    }

    /** Writes {@code Cargo.lock} as cargo does, so that {@code --locked} accepts it. */
    private void writeLockFile() throws IOException {
        StringBuilder lock =
                new StringBuilder(
                        "# This file is automatically @generated by Cargo.\n"
                                + "# It is not intended for manual editing.\nversion = 4\n");
        crates.forEach(
                (name, dependencies) -> {
                    lock.append("\n[[package]]\nname = \"").append(name).append(
                            "\"\nversion = \"0.1.0\"\n");
                    if (!dependencies.isEmpty()) {
                        lock.append("dependencies = [\n");
                        dependencies.stream().sorted().forEach(dep -> lock.append(" \"").append(
                                dep).append("\",\n"));
                        lock.append("]\n");
                    }
                });
        write("Cargo.lock", lock.toString());
    }

    void writeAppLibrary(String source) throws IOException {
        write("crates/example-app-android/src/lib.rs", source);
    }

    /** Writes a module's manifest with {@code body} inside the root tag. */
    void writeAndroidManifest(String module, String body) throws IOException {
        write(
                module + "/src/main/AndroidManifest.xml",
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n"
                        + body
                        + "</manifest>\n");
    }

    /**
     * A minimal x86_64 library: an ELF header and one {@code LOAD} segment aligned to {@code
     * align}.
     */
    static byte[] elfLibrary(long align) {
        ByteBuffer elf = ByteBuffer.allocate(120).order(ByteOrder.LITTLE_ENDIAN);
        elf.put(new byte[] {0x7f, 'E', 'L', 'F', 2, 1, 1, 0}).put(new byte[8]);
        // e_type DYN, e_machine x86_64, e_version, e_entry, e_phoff, e_shoff, e_flags.
        elf.putShort((short) 3).putShort((short) 62).putInt(1).putLong(0).putLong(64).putLong(0);
        elf.putInt(0);
        // e_ehsize, e_phentsize, e_phnum, e_shentsize, e_shnum, e_shstrndx.
        elf.putShort((short) 64).putShort((short) 56).putShort((short) 1).putShort((short) 64);
        elf.putShort((short) 0).putShort((short) 0);
        // PT_LOAD, R E, offset, vaddr, paddr, filesz, memsz, align.
        elf.putInt(1).putInt(5).putLong(0).putLong(0).putLong(0).putLong(120).putLong(120);
        elf.putLong(align);
        return elf.array();
    }

    void write(String path, byte[] bytes) throws IOException {
        File file = new File(root, path);
        Files.createDirectories(file.getParentFile().toPath());
        Files.write(file.toPath(), bytes);
    }

    void write(String path, String text) throws IOException {
        File file = new File(root, path);
        Files.createDirectories(file.getParentFile().toPath());
        Files.writeString(file.toPath(), text);
    }

    GradleRunner runner(String... arguments) {
        List<String> all = new ArrayList<>(List.of("--offline", "--stacktrace"));
        all.addAll(List.of(arguments));
        return testKit().withProjectDir(root).withPluginClasspath().withArguments(all);
    }

    /**
     * The only variables that a TestKit build gets. Gradle writes the names of all variables to its
     * daemon log and passes the values to every tool, so the developer's keys must not be among
     * them.
     */
    static final List<String> TESTKIT_ENVIRONMENT =
            List.of(
                    "PATH",
                    "HOME",
                    "JAVA_HOME",
                    "ANDROID_HOME",
                    "TMPDIR",
                    "CARGO_HOME",
                    "RUSTUP_HOME");

    /**
     * Use this for every TestKit build. A case that needs another variable adds it to {@link
     * #environment()}.
     */
    static GradleRunner testKit() {
        return GradleRunner.create().withEnvironment(environment());
    }

    /**
     * The test's own values of {@link #TESTKIT_ENVIRONMENT}, in a map that the caller can change.
     */
    static Map<String, String> environment() {
        return environment(System.getenv());
    }

    /** The variables of {@code source} that are in {@link #TESTKIT_ENVIRONMENT}. */
    static Map<String, String> environment(Map<String, String> source) {
        Map<String, String> environment = new HashMap<>();
        for (String name : TESTKIT_ENVIRONMENT) {
            String value = source.get(name);
            if (value != null) {
                environment.put(name, value);
            }
        }
        return environment;
    }

    /**
     * A cargo that writes the variables in {@code recorded} to {@code env-<first argument>.txt} and
     * its arguments to {@code args-<first argument>.txt}. It runs the real cargo for metadata and
     * builds nothing. A name in {@code recorded} can be a pattern, such as {@code
     * FORGE_[A-Z0-9_]*}. Never record the whole environment, which holds the developer's own
     * variables.
     *
     * @return its folder, to put first in {@code PATH}
     */
    File fakeCargo(List<String> recorded) throws IOException {
        File bin = new File(root, "fake-bin");
        Files.createDirectories(bin.toPath());
        File realCargo = Executables.cargo(manifest());
        Path cargo = bin.toPath().resolve("cargo");
        Files.writeString(cargo, "#!/bin/sh\nenv | grep -E '^(" + String.join("|", recorded)
                + ")=' > \"" + bin + "/env-$1.txt\"\n"
                + "printf '%s\\n' \"$@\" > \"" + bin + "/args-$1.txt\"\n"
                + "if [ \"$1\" = metadata ]; then exec \"" + realCargo + "\" \"$@\"; fi\nexit 0\n");
        assertTrue(cargo.toFile().setExecutable(true));
        Files.createSymbolicLink(bin.toPath().resolve("cargo-ndk"),
                new File(realCargo.getParentFile(), "cargo-ndk").toPath());
        return bin;
    }

    private void writeSettings(boolean withLibrary) throws IOException {
        write(
                "settings.gradle.kts",
                "dependencyResolutionManagement { repositories { google(); mavenCentral() } }\n"
                        + "rootProject.name = \"fixture\"\n"
                        + "include(\":app\")\n"
                        + (withLibrary ? "include(\":lib\")\n" : ""));
    }
}
