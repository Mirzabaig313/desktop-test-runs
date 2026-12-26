package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.stream.Stream;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * The app's Rust library built by the plugin (task 3): {@code buildRustLibrary<Variant>} runs
 * {@code cargo ndk} after {@code checkPluginList}, {@code checkNativeLibrary<Variant>} refuses a
 * library without the host's entry point before the variant's jniLibs are merged, only the built
 * library is packaged, and {@code app.env.*} reaches both Cargo and {@code BuildConfig}. Each case
 * builds the fixture's tiny crate for {@code x86_64}.
 */
public class NativeLibraryBuildTest {
    /** The fixture project; JUnit deletes it after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String X86_64 = "-Pframebind.abis=x86_64";
    private static final String ENTRY_POINT = "Java_dev_framebind_host_RustBridge_nativeCreate";

    private GradleFixture fixture;

    @Before
    public void writeFixture() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
    }

    @Test
    public void aLibraryWithoutTheEntryPointFailsBeforeTheJniLibsAreMerged() throws IOException {
        fixture.writeAppLibrary("pub fn unused() {}\n");
        BuildResult result = fixture.runner(":app:mergeDebugJniLibFolders", X86_64).buildAndFail();
        File library = new File(fixture.app,
                "build/jniLibs/debug/x86_64/libexample_app_android.so");
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.manifest(),
                                        "app.rust.crate",
                                        library.getPath()
                                                + " exports no "
                                                + ENTRY_POINT
                                                + ": the crate does not use"
                                                + " framebind_android::app!")));
        assertEquals(TaskOutcome.FAILED, result.task(":app:checkNativeLibraryDebug").getOutcome());
        assertNull(result.task(":app:mergeDebugJniLibFolders"));
    }

    @Test
    public void aLibraryLinkedFor4KbPagesFailsBeforeTheJniLibsAreMerged() throws IOException {
        // The last max-page-size the linker gets wins over the NDK's 16 KB default.
        fixture.write(
                ".cargo/config.toml",
                "[target.x86_64-linux-android]\n"
                        + "rustflags = [\"-C\", \"link-arg=-Wl,-z,max-page-size=4096\"]\n");
        BuildResult result = fixture.runner(":app:mergeDebugJniLibFolders", X86_64).buildAndFail();
        File library =
                new File(fixture.app, "build/jniLibs/debug/x86_64/libexample_app_android.so");
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.manifest(),
                                        "app.rust.crate",
                                        library.getPath()
                                                + " is not aligned for 16 KB memory pages:"
                                                + " llvm-readelf -lW shows no LOAD segment, or one"
                                                + " aligned to less than 0x4000; link it with"
                                                + " -Wl,-z,max-page-size=16384")));
        assertEquals(TaskOutcome.FAILED, result.task(":app:checkNativeLibraryDebug").getOutcome());
        assertNull(result.task(":app:mergeDebugJniLibFolders"));
    }

    @Test
    public void aCargoFailureFailsTheBuildInThePluginsForm() throws IOException {
        fixture.writeAppLibrary("compile_error!(\"the fixture does not compile\");\n");
        BuildResult result = fixture.runner(":app:checkNativeLibraryDebug", X86_64).buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.manifest(), "app.rust.crate",
                                                "cargo ndk build failed with exit code ")));
        assertEquals(TaskOutcome.FAILED, result.task(":app:buildRustLibraryDebug").getOutcome());
        assertNull(result.task(":app:checkNativeLibraryDebug"));
    }

    @Test
    public void aCargoThatCannotStartFailsTheCargoBuildInThePluginsForm() throws IOException {
        // The plugin list from a run with the real cargo: the second run skips that check, which
        // would fail first on the cargo below.
        fixture.runner(":app:checkPluginList").build();
        File bin = new File(fixture.root, "fake-home/.cargo/bin");
        assertTrue(bin.mkdirs());
        // Executable, but its interpreter does not exist, so the system refuses to start it. (A
        // file with no #! line is no good: the JVM then runs it with /bin/sh.)
        File cargo = new File(bin, "cargo");
        Files.writeString(cargo.toPath(), "#!/framebind-no-such-interpreter\n");
        assertTrue(cargo.setExecutable(true));
        File cargoNdk = new File(bin, "cargo-ndk");
        Files.writeString(cargoNdk.toPath(), "#!/bin/sh\nexit 0\n");
        assertTrue(cargoNdk.setExecutable(true));
        Map<String, String> environment = GradleFixture.environment();
        environment.put("PATH", "/usr/bin:/bin");
        environment.put("HOME", new File(fixture.root, "fake-home").getPath());
        BuildResult result =
                fixture.runner(":app:buildRustLibraryDebug", "-x", "checkPluginList", X86_64)
                        .withEnvironment(environment)
                        .buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.manifest(),
                                        "app.rust.workspace",
                                        "cargo could not be started")));
        assertEquals(TaskOutcome.FAILED, result.task(":app:buildRustLibraryDebug").getOutcome());
    }

    @Test
    public void onlyTheBuiltLibraryIsPackaged() throws IOException {
        // Libraries an older build left in a source set's own jniLibs folder are never packaged.
        fixture.write("app/src/main/jniLibs/x86_64/libstale_main.so", "stale");
        fixture.write("app/src/debug/jniLibs/x86_64/libstale_debug.so", "stale");
        // The merged native libraries are what AGP packages into the APK. A real assembleDebug
        // needs aapt2, which TestKit's offline Gradle home does not hold.
        fixture.runner(":app:mergeDebugNativeLibs", X86_64).build();
        File merged = new File(fixture.app, "build/intermediates/merged_native_libs/debug");
        try (Stream<Path> files = Files.walk(merged.toPath())) {
            List<String> libraries =
                    files.filter(Files::isRegularFile)
                            .map(file -> merged.toPath().relativize(file).toString())
                            .filter(name -> name.endsWith(".so"))
                            .map(name -> name.substring(name.indexOf("lib/")))
                            .sorted()
                            .toList();
            assertEquals(List.of("lib/x86_64/libexample_app_android.so"), libraries);
        }
    }

    /**
     * The packaged library is AGP's stripped copy of the merged one the check reads; stripping
     * keeps the {@code LOAD} alignment both ways. The 4 KB case is the app's real library with
     * each {@code LOAD} alignment rewritten to 0x1000, packaged through a library module, as the
     * app's own library cannot pass its check misaligned.
     */
    @Test
    public void theStrippedLibraryKeepsItsCheckedAlignment() throws IOException {
        fixture.runner(":app:stripDebugDebugSymbols", X86_64).build();
        File built = new File(fixture.app, "build/jniLibs/debug/x86_64/libexample_app_android.so");
        assertTrue(CheckNativeLibraryTask.alignedFor16KbPages(readelf(built)));
        assertTrue(CheckNativeLibraryTask.alignedFor16KbPages(
                readelf(strippedLibrary("libexample_app_android.so"))));
        byte[] misaligned = withLoadAlignment(Files.readAllBytes(built.toPath()), 0x1000);
        fixture.addLibrary("");
        fixture.write("lib/src/main/jniLibs/x86_64/libmisaligned.so", misaligned);
        fixture.runner(":app:stripDebugDebugSymbols", X86_64).build();
        File stripped = strippedLibrary("libmisaligned.so");
        assertTrue(stripped.length() < misaligned.length);
        assertFalse(CheckNativeLibraryTask.alignedFor16KbPages(readelf(stripped)));
    }

    /** {@code elf}, a 64-bit little-endian ELF, with each {@code LOAD}'s {@code p_align} set. */
    private static byte[] withLoadAlignment(byte[] elf, long align) {
        ByteBuffer buffer = ByteBuffer.wrap(elf).order(ByteOrder.LITTLE_ENDIAN);
        long phoff = buffer.getLong(32);
        int phentsize = Short.toUnsignedInt(buffer.getShort(54));
        int phnum = Short.toUnsignedInt(buffer.getShort(56));
        for (int i = 0; i < phnum; i++) {
            int header = (int) phoff + i * phentsize;
            if (buffer.getInt(header) == 1) {
                buffer.putLong(header + 48, align);
            }
        }
        return elf;
    }

    private File strippedLibrary(String name) throws IOException {
        File stripped =
                new File(fixture.app, "build/intermediates/stripped_native_libs/debug");
        try (Stream<Path> files = Files.walk(stripped.toPath())) {
            return files.filter(file -> file.endsWith("x86_64/" + name))
                    .findFirst()
                    .orElseThrow()
                    .toFile();
        }
    }

    private static String readelf(File library) throws IOException {
        File ndk = new File(System.getProperty("framebind.test.androidSdk"),
                "ndk/" + FramebindAppPlugin.NDK_VERSION);
        File tool = Executables.llvmReadelf(new File("build.gradle.kts"), ndk);
        Process process = new ProcessBuilder(tool.getPath(), "-lW", library.getPath())
                .redirectErrorStream(true).start();
        String output = new String(process.getInputStream().readAllBytes(),
                StandardCharsets.UTF_8);
        try {
            assertEquals(output, 0, process.waitFor());
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new IOException(e);
        }
        return output;
    }

    @Test
    public void anEnvValueReachesCargoAndBuildConfig() throws IOException {
        fixture.write(
                "app/framebind-app.properties", GradleFixture.VALID_MANIFEST + "app.env.SAMPLE_HOST"
                        + " = example.org\n");
        // Compiles only when the variable reaches cargo.
        fixture.writeAppLibrary(GradleFixture.ENTRY_POINT_SOURCE + "const _: &str ="
                + " env!(\"SAMPLE_HOST\");\n");
        BuildResult result =
                fixture.runner(":app:checkNativeLibraryDebug", ":app:generateDebugBuildConfig",
                        X86_64).build();
        assertEquals(TaskOutcome.SUCCESS, result.task(":app:checkNativeLibraryDebug").getOutcome());
        File buildConfig =
                new File(fixture.app,
                        "build/generated/source/buildConfig/debug/dev/framebind/example/BuildConfig"
                                + ".java");
        String text = Files.readString(buildConfig.toPath());
        assertTrue(text, text.contains(
                "public static final String SAMPLE_HOST = \"example.org\";"));
    }

    @Test
    public void rustupMayNotInstallAToolchainDuringTheCargoBuild() throws IOException {
        // Compiles only when RUSTUP_AUTO_INSTALL=0 reaches rustc through cargo ndk and cargo.
        fixture.writeAppLibrary(
                GradleFixture.ENTRY_POINT_SOURCE
                        + "const _: () = assert!(matches!(env!(\"RUSTUP_AUTO_INSTALL\").as_bytes(),"
                        + " b\"0\"));\n");
        BuildResult result = fixture.runner(":app:buildRustLibraryDebug", X86_64).build();
        assertEquals(TaskOutcome.SUCCESS, result.task(":app:buildRustLibraryDebug").getOutcome());
    }

    @Test
    public void aPluginListFailureStopsTheCargoBuild() throws IOException {
        fixture.write(
                "app/framebind-app.properties",
                GradleFixture.VALID_MANIFEST
                        + "plugin.missing-plugin.module = :missing\n"
                        + "plugin.missing-plugin.class = dev.framebind.example.Missing\n");
        BuildResult result = fixture.runner(":app:buildRustLibraryDebug", X86_64).buildAndFail();
        assertEquals(TaskOutcome.FAILED, result.task(":app:checkPluginList").getOutcome());
        assertNull(result.task(":app:buildRustLibraryDebug"));
    }

    @Test
    public void aReleaseVariantBuildsAndChecksItsOwnLibrary() throws IOException {
        BuildResult result = fixture.runner(":app:checkNativeLibraryRelease", X86_64).build();
        assertEquals(TaskOutcome.SUCCESS, result.task(
                ":app:checkNativeLibraryRelease").getOutcome());
        assertTrue(new File(fixture.app,
                "build/jniLibs/release/x86_64/libexample_app_android.so").isFile());
        assertFalse(new File(fixture.app, "build/jniLibs/debug").exists());
    }

    @Test
    public void anExtraFileInTheCargoOutputFolderFailsBeforeTheJniLibsAreMerged()
            throws IOException {
        // Stands in for a second library that cargo ndk -o or a build script leaves beside the
        // app's; the Cargo task empties the folder before it runs, so it is written after.
        fixture.writeAppBuildFile(
                "",
                "val strayLibrary ="
                        + " layout.buildDirectory.file(\"jniLibs/debug/x86_64/libextra.so\")\n"
                        + "tasks.configureEach { if (name == \"buildRustLibraryDebug\") {"
                        + " doLast { strayLibrary.get().asFile.writeText(\"x\") } } }\n");
        BuildResult result = fixture.runner(":app:mergeDebugJniLibFolders", X86_64).buildAndFail();
        File extra = new File(fixture.app, "build/jniLibs/debug/x86_64/libextra.so");
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.manifest(),
                                        "app.rust.crate",
                                        extra.getPath()
                                                + " is not lib<name>.so of the crate"
                                                + " for a requested ABI")));
        assertEquals(TaskOutcome.FAILED, result.task(":app:checkNativeLibraryDebug").getOutcome());
        assertNull(result.task(":app:mergeDebugJniLibFolders"));
    }

    @Test
    public void aJniLibsFolderAddedAfterThePluginFails() throws IOException {
        fixture.writeAppBuildFile(
                "    sourceSets { getByName(\"main\") { jniLibs.srcDir(\"extra-libs\") } }\n", "");
        BuildResult result = fixture.runner("help").buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.buildFile(),
                                        "android.sourceSets.jniLibs",
                                        "the debug variant has a jniLibs folder of its own")));
    }

    @Test
    public void aCallbackJniLibsFolderFailsBeforePackaging() throws IOException {
        // The build file's onVariants callback runs after the plugin's.
        fixture.write("app/extra-libs/x86_64/libextra.so", GradleFixture.elfLibrary(0x4000));
        fixture.writeAppBuildFile(
                "",
                "androidComponents { onVariants { v ->"
                        + " v.sources.jniLibs?.addStaticSourceDirectory(\"extra-libs\") } }\n");
        assertOwnJniLibsFolderFails(":app:checkPackagedLibrariesDebug",
                "the debug variant has a jniLibs folder of its own");
    }

    @Test
    public void aGeneratedJniLibsFolderFailsBeforePackaging()
            throws IOException {
        fixture.writeAppBuildFile("", EXTRA_LIBS_TASK
                + "androidComponents { onVariants { v ->"
                + " v.sources.jniLibs?.addGeneratedSourceDirectory(extraLibs, ExtraLibs::out)"
                + " } }\n");
        assertOwnJniLibsFolderFails(":app:checkPackagedLibrariesDebug",
                "the debug variant has a jniLibs folder of its own");
    }

    @Test
    public void aBuildDirectoryChangeKeepsThePluginsFolders()
            throws IOException {
        // The build file's afterEvaluate runs after AGP's, which runs the variant callbacks.
        fixture.writeAppBuildFile(
                "",
                "afterEvaluate {"
                        + " layout.buildDirectory.set(layout.projectDirectory.dir(\"out\")) }\n");
        BuildResult result = fixture.runner(":app:checkPackagedLibrariesDebug", X86_64).build();
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkPackagedLibrariesDebug").getOutcome());
        assertTrue(new File(fixture.app, "out/jniLibs/debug/x86_64/libexample_app_android.so")
                .isFile());
    }

    @Test
    public void aTestJniLibsFolderAddedLaterFails() throws IOException {
        fixture.write("app/extra-libs/x86_64/libextra.so", GradleFixture.elfLibrary(0x4000));
        fixture.writeAppBuildFile(
                "    sourceSets { getByName(\"androidTest\") {"
                        + " jniLibs.srcDir(\"extra-libs\") } }\n",
                "");
        assertOwnJniLibsFolderFails(":app:checkTestApkLibrariesDebug",
                "the debug AndroidTest APK has a jniLibs folder of its own");
    }

    @Test
    public void aGeneratedTestJniLibsFolderFails() throws IOException {
        fixture.writeAppBuildFile("", EXTRA_LIBS_TASK
                + "androidComponents { onVariants { v -> v.androidTest?.sources?.jniLibs"
                + "?.addGeneratedSourceDirectory(extraLibs, ExtraLibs::out) } }\n");
        assertOwnJniLibsFolderFails(":app:checkTestApkLibrariesDebug",
                "the debug AndroidTest APK has a jniLibs folder of its own");
    }

    /**
     * A task whose output folder holds one file named like a library, {@code x86_64/libextra.so},
     * that is not an ELF file: the folder refusal comes before {@code llvm-readelf} reads it.
     */
    private static final String EXTRA_LIBS_TASK =
            String.join(
                    "\n",
                    "abstract class ExtraLibs : DefaultTask() {",
                    "    @get:OutputDirectory abstract val out: DirectoryProperty",
                    "    @TaskAction fun write() {",
                    "        val abi = out.get().asFile.resolve(\"x86_64\")",
                    "        abi.mkdirs()",
                    "        abi.resolve(\"libextra.so\").writeText(\"x\")",
                    "    }",
                    "}",
                    "val extraLibs = tasks.register<ExtraLibs>(\"extraLibs\") {",
                    "    out.set(layout.buildDirectory.dir(\"extra-libs\"))",
                    "}",
                    "");

    private void assertOwnJniLibsFolderFails(String task, String what) throws IOException {
        BuildResult result = fixture.runner(task, X86_64).buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.buildFile(), "android.sourceSets.jniLibs", what)));
        assertEquals(TaskOutcome.FAILED, result.task(task).getOutcome());
    }

    @Test
    public void anExternalNativeBuildFails() throws IOException {
        fixture.write("app/CMakeLists.txt", "cmake_minimum_required(VERSION 3.22)\n");
        fixture.writeAppBuildFile(
                "    externalNativeBuild { cmake { path = file(\"CMakeLists.txt\") } }\n", "");
        BuildResult result = fixture.runner("help").buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.buildFile(),
                                        "android.externalNativeBuild",
                                        "CMake and ndk-build are not supported")));
    }

    @Test
    public void anNdkBuildAloneFails() throws IOException {
        fixture.write("app/Android.mk", "LOCAL_PATH := $(call my-dir)\n");
        fixture.writeAppBuildFile(
                "    externalNativeBuild { ndkBuild { path = file(\"Android.mk\") } }\n", "");
        BuildResult result = fixture.runner("help").buildAndFail();
        assertTrue(
                result.getOutput(),
                result.getOutput()
                        .contains(
                                FailureMessage.of(
                                        fixture.buildFile(),
                                        "android.externalNativeBuild",
                                        "CMake and ndk-build are not supported")));
    }

    @Test
    public void aDependencysLibraryAlignedFor4KbPagesFails() throws IOException {
        fixture.addLibrary("");
        fixture.write("lib/src/main/jniLibs/x86_64/libdependency.so",
                GradleFixture.elfLibrary(0x1000));
        BuildResult result =
                fixture.runner(":app:checkPackagedLibrariesDebug", X86_64).buildAndFail();
        String output = result.getOutput();
        assertTrue(output, output.contains("/lib/x86_64/libdependency.so: LOAD segments: not"
                + " aligned for 16 KB memory pages"));
        assertFalse(output, output.contains("libexample_app_android.so: LOAD segments"));
        assertEquals(
                TaskOutcome.FAILED, result.task(":app:checkPackagedLibrariesDebug").getOutcome());
    }

    @Test
    public void aDependencysLibraryAlignedFor16KbPagesPasses() throws IOException {
        fixture.addLibrary("");
        fixture.write("lib/src/main/jniLibs/x86_64/libdependency.so",
                GradleFixture.elfLibrary(0x4000));
        BuildResult result = fixture.runner(":app:checkPackagedLibrariesDebug", X86_64).build();
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkPackagedLibrariesDebug").getOutcome());
    }

    @Test
    public void aTestLibraryAlignedFor4KbFails() throws IOException {
        // Only the AndroidTest APK has the library: AGP leaves out of it what the app already has.
        fixture.addLibrary("", "androidTestImplementation");
        fixture.write("lib/src/main/jniLibs/x86_64/libdependency.so",
                GradleFixture.elfLibrary(0x1000));
        BuildResult result =
                fixture.runner(":app:assembleDebugAndroidTest", X86_64).buildAndFail();
        String output = result.getOutput();
        assertTrue(output, output.contains("/lib/x86_64/libdependency.so: LOAD segments: not"
                + " aligned for 16 KB memory pages: llvm-readelf -lW shows no LOAD segment, or one"
                + " aligned to less than 0x4000; the library comes from a test dependency of the"
                + " AndroidTest APK"));
        assertEquals(
                TaskOutcome.FAILED, result.task(":app:checkTestApkLibrariesDebug").getOutcome());
        assertNull(result.task(":app:packageDebugAndroidTest"));
    }

    @Test
    public void aTestLibraryAlignedFor16KbPasses()
            throws IOException {
        fixture.addLibrary("", "androidTestImplementation");
        fixture.write("lib/src/main/jniLibs/x86_64/libdependency.so",
                GradleFixture.elfLibrary(0x4000));
        BuildResult result =
                fixture.runner(":app:checkTestApkLibrariesDebug",
                        ":app:checkPackagedLibrariesDebug", X86_64).build();
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkTestApkLibrariesDebug").getOutcome());
    }

    @Test
    public void theTestJniLibsFolderIsNotPackaged() throws IOException {
        fixture.write("app/src/androidTest/jniLibs/x86_64/libstale_test.so",
                GradleFixture.elfLibrary(0x1000));
        fixture.write("app/src/androidTestDebug/jniLibs/x86_64/libstale_test_debug.so",
                GradleFixture.elfLibrary(0x1000));
        BuildResult result = fixture.runner(":app:checkTestApkLibrariesDebug", X86_64).build();
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkTestApkLibrariesDebug").getOutcome());
        File merged =
                new File(fixture.app, "build/intermediates/merged_native_libs/debugAndroidTest");
        if (merged.exists()) {
            try (Stream<Path> files = Files.walk(merged.toPath())) {
                assertEquals(List.of(), files.filter(Files::isRegularFile)
                        .map(Path::toString).filter(name -> name.endsWith(".so")).toList());
            }
        }
    }

    @Test
    public void aMovedLibraryIsCheckedInTestApk() throws IOException {
        // packaging.jniLibs.testOnly takes the library out of the app's merged libraries and puts
        // it in the AndroidTest APK's.
        fixture.addLibrary("");
        fixture.writeAppBuildFile(
                "    packaging { jniLibs { testOnly += \"**/libdependency.so\" } }\n",
                "dependencies { implementation(project(\":lib\")) }\n");
        fixture.write("lib/src/main/jniLibs/x86_64/libdependency.so",
                GradleFixture.elfLibrary(0x1000));
        BuildResult result =
                fixture.runner("--continue", ":app:checkPackagedLibrariesDebug",
                        ":app:checkTestApkLibrariesDebug", X86_64).buildAndFail();
        String output = result.getOutput();
        assertTrue(output, output.contains("/lib/x86_64/libdependency.so: LOAD segments: not"
                + " aligned for 16 KB memory pages"));
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkPackagedLibrariesDebug").getOutcome());
        assertEquals(
                TaskOutcome.FAILED, result.task(":app:checkTestApkLibrariesDebug").getOutcome());
    }

    @Test
    public void inheritedBuildFlagsAndRelativePathEntriesDoNotReachCargo() throws IOException {
        List<String> recorded = new ArrayList<>(INHERITED_FLAGS);
        recorded.add("PATH");
        File bin = fixture.fakeCargo(recorded);
        Map<String, String> environment = GradleFixture.environment();
        environment.put("PATH", bin + File.pathSeparator + "relative-bin" + File.pathSeparator
                + File.pathSeparator + System.getenv("PATH"));
        for (String name : INHERITED_FLAGS) {
            environment.put(name, "-C link-arg=-Wl,-z,max-page-size=4096");
        }
        fixture.runner(":app:buildRustLibraryDebug", X86_64).withEnvironment(environment).build();
        for (String run : List.of("metadata", "ndk")) {
            List<String> lines = Files.readAllLines(bin.toPath().resolve("env-" + run + ".txt"));
            for (String name : INHERITED_FLAGS) {
                assertFalse(run + " " + name, lines.stream().anyMatch(
                        line -> line.startsWith(name + "=")));
            }
            String path = lines.stream().filter(line -> line.startsWith("PATH=")).findFirst()
                    .orElseThrow();
            assertTrue(path, path.startsWith("PATH=" + bin + File.pathSeparator));
            for (String entry : path.substring("PATH=".length()).split(File.pathSeparator, -1)) {
                assertTrue(path, new File(entry).isAbsolute());
            }
        }
    }

    private static final List<String> INHERITED_FLAGS =
            List.of(
                    "RUSTFLAGS",
                    "RUSTDOCFLAGS",
                    "CARGO_ENCODED_RUSTFLAGS",
                    "RUSTC_WRAPPER",
                    "RUSTC_WORKSPACE_WRAPPER",
                    "CARGO_BUILD_RUSTFLAGS",
                    "CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS",
                    "CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER",
                    "CARGO_NDK_LINK_LIBCXX_SHARED",
                    "CARGO_NDK_PLATFORM",
                    "LIBRARY_PATH",
                    "CPATH",
                    "C_INCLUDE_PATH",
                    "CPLUS_INCLUDE_PATH",
                    "PKG_CONFIG",
                    "PKG_CONFIG_PATH",
                    "PKG_CONFIG_SYSROOT_DIR",
                    "BASH_ENV",
                    "OPENSSL_DIR",
                    "OPENSSL_LIB_DIR",
                    "TARGET_PKG_CONFIG_PATH",
                    "HOST_PKG_CONFIG");

    @Test
    public void theForgePropertiesReachCargoOnlyWhenSet() throws IOException {
        List<String> recorded = new ArrayList<>(FORGE_VARIABLES);
        recorded.addAll(List.of("PATH", "(__)?FORGE_[A-Z0-9_]*"));
        File bin = fixture.fakeCargo(recorded);
        // A manifest's forge knob reaches an LLVM build as any app.env name does, and never a
        // forge build.
        fixture.write("app/framebind-app.properties",
                GradleFixture.VALID_MANIFEST + "app.env.FORGE_OPT = 0\n");
        File wrapper = new File(folder.getRoot(), "forge-rustc.sh");
        Files.writeString(wrapper.toPath(), "#!/bin/sh\nexec \"$@\"\n");
        assertTrue(wrapper.setExecutable(true, true));
        File plugin = new File(folder.getRoot(), "librustc_codegen_forge.dylib");
        Files.writeString(plugin.toPath(), "");
        Map<String, String> environment = GradleFixture.environment();
        environment.put("PATH", bin + File.pathSeparator + System.getenv("PATH"));
        environment.put("RUSTC_WRAPPER", "/inherited/sccache");
        environment.put("FORGE_LTO", "1");
        environment.put("__FORGE_LLVM_CODEGEN", "1");
        String[] absent = {"--configuration-cache", ":app:buildRustLibraryDebug", X86_64};
        fixture.runner(absent).withEnvironment(environment).build();
        BuildResult absentAgain = fixture.runner(absent).withEnvironment(environment).build();
        assertTrue(absentAgain.getOutput(), absentAgain.getOutput().contains(
                "Configuration cache entry reused."));
        List<String> lines = Files.readAllLines(bin.toPath().resolve("env-ndk.txt"));
        for (String name : FORGE_VARIABLES) {
            assertFalse(name, lines.stream().anyMatch(line -> line.startsWith(name + "=")));
        }
        assertTrue("FORGE_OPT", lines.contains("FORGE_OPT=0"));
        assertTrue("FORGE_LTO", lines.contains("FORGE_LTO=1"));
        assertTrue("__FORGE_LLVM_CODEGEN", lines.contains("__FORGE_LLVM_CODEGEN=1"));
        assertFalse(Files.readAllLines(bin.toPath().resolve("args-ndk.txt")).contains("--config"));
        String[] present = {
            "--configuration-cache",
            ":app:buildRustLibraryDebug",
            X86_64,
            "-Pframebind.forgeWrapper=" + wrapper,
            "-Pframebind.forgePlugin=" + plugin
        };
        fixture.runner(present).withEnvironment(environment).build();
        BuildResult presentAgain = fixture.runner(present).withEnvironment(environment).build();
        assertTrue(presentAgain.getOutput(), presentAgain.getOutput().contains(
                "Configuration cache entry reused."));
        // The messages name the variable only: the environment holds the developer's own.
        lines = Files.readAllLines(bin.toPath().resolve("env-ndk.txt"));
        assertTrue("RUSTC_WRAPPER", lines.contains("RUSTC_WRAPPER=" + wrapper));
        assertTrue("FRAMEBIND_FORGE_PLUGIN", lines.contains("FRAMEBIND_FORGE_PLUGIN=" + plugin));
        assertTrue("CARGO_PROFILE_RELEASE_LTO", lines.contains("CARGO_PROFILE_RELEASE_LTO=false"));
        String targetDir = lines.stream().filter(line -> line.startsWith("CARGO_TARGET_DIR="))
                .findFirst().orElseThrow().substring("CARGO_TARGET_DIR=".length());
        assertEquals("CARGO_TARGET_DIR",
                new File(folder.getRoot(), "target/forge").getCanonicalFile(),
                new File(targetDir).getCanonicalFile());
        assertTrue(Files.readAllLines(bin.toPath().resolve("args-ndk.txt")).contains("--config"));
        // Neither the manifest's nor the daemon's forge knobs reach a forge build.
        assertFalse("FORGE_* or __FORGE_*", lines.stream().anyMatch(
                line -> line.startsWith("FORGE_") || line.startsWith("__FORGE_")));
    }

    private static final List<String> FORGE_VARIABLES =
            List.of(
                    "RUSTC_WRAPPER",
                    "FRAMEBIND_FORGE_PLUGIN",
                    "CARGO_PROFILE_RELEASE_LTO",
                    "CARGO_TARGET_DIR");

    @Test
    public void theConfigurationCacheIsReused() throws IOException {
        String[] tasks = {
            "--configuration-cache",
            ":app:checkNativeLibraryDebug",
            ":app:checkPackagedLibrariesDebug",
            ":app:checkTestApkLibrariesDebug",
            X86_64
        };
        fixture.runner(tasks).build();
        BuildResult second = fixture.runner(tasks).build();
        assertTrue(second.getOutput(), second.getOutput().contains(
                "Configuration cache entry reused."));
        assertEquals(TaskOutcome.SUCCESS, second.task(":app:buildRustLibraryDebug").getOutcome());
        assertEquals(TaskOutcome.SUCCESS, second.task(":app:checkNativeLibraryDebug").getOutcome());
    }
}
