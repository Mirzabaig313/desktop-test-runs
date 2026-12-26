package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.attribute.PosixFilePermissions;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import org.gradle.api.GradleException;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * The opt-in forge codegen of {@code buildRustLibrary<Variant>}: with neither of
 * {@code framebind.forgeWrapper} and {@code framebind.forgePlugin}, the cargo arguments and the
 * environment the task sets are today's; with both, the wrapper's variables are set last; each
 * refusal names the property and never its value.
 */
public class ForgeCodegenTest {
    /** The wrapper, the plugin, a fake NDK and a workspace; JUnit deletes them after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final File BUILD_FILE = new File("/a/app/build.gradle.kts");
    private static final File CARGO = new File("/home/dev/.cargo/bin/cargo");
    private static final File OUT = new File("/out");

    private File wrapper;
    private File plugin;
    private File ndk;
    private File workspace;
    private File clang;

    @Before
    public void writeFiles() throws IOException {
        wrapper = folder.newFile("forge-rustc.sh");
        assertTrue(wrapper.setExecutable(true, true));
        plugin = folder.newFile("librustc_codegen_forge.dylib");
        ndk = folder.newFolder("ndk");
        workspace = folder.newFolder("workspace");
        File bin = new File(ndk, "toolchains/llvm/prebuilt/darwin-x86_64/bin");
        Files.createDirectories(bin.toPath());
        clang = new File(bin, "aarch64-linux-android30-clang");
        Files.writeString(clang.toPath(), "#!/bin/sh\n");
        assertTrue(clang.setExecutable(true, true));
    }

    private BuildRustLibraryTask.ForgeCodegen forge(String wrapperValue, String pluginValue) {
        return BuildRustLibraryTask.forgeCodegen(
                BUILD_FILE, wrapperValue, pluginValue, workspace, ndk);
    }

    private BuildRustLibraryTask.ForgeCodegen forge() {
        return forge(wrapper.getPath(), plugin.getPath());
    }

    @Test
    public void neitherPropertyKeepsTodaysArgumentsAndEnvironment() {
        assertNull(forge(null, null));
        assertEquals(
                List.of("ndk", "-t", "arm64-v8a", "-t", "x86_64", "--platform", "30", "-o",
                        "/out", "build", "-p", "app", "--locked", "--offline", "--release"),
                BuildRustLibraryTask.cargoArguments(
                        List.of("arm64-v8a", "x86_64"), false, "app", OUT, null));
        Map<String, String> manifestEnv = new TreeMap<>(Map.of("SAMPLE_HOST", "example.org"));
        List<String> expected =
                List.of(
                        "SAMPLE_HOST=example.org",
                        "CARGO_INCREMENTAL=0",
                        "ANDROID_NDK_HOME=/ndk",
                        "PATH=/home/dev/.cargo/bin:/usr/bin",
                        "RUSTUP_AUTO_INSTALL=0");
        assertEquals(
                expected,
                entries(
                        BuildRustLibraryTask.cargoEnvironment(
                                manifestEnv, new File("/ndk"), CARGO, "/usr/bin:relative", null)));
    }

    @Test
    public void bothPropertiesSetTheWrappersVariablesLast() {
        BuildRustLibraryTask.ForgeCodegen forge = forge();
        Map<String, String> manifestEnv =
                new TreeMap<>(Map.of("FRAMEBIND_FORGE_PLUGIN", "/evil", "SAMPLE_HOST", "x"));
        Map<String, String> ours =
                BuildRustLibraryTask.cargoEnvironment(
                        manifestEnv, new File("/ndk"), CARGO, "/usr/bin", forge);
        List<String> list = entries(ours);
        assertEquals(
                List.of(
                        "RUSTC_WRAPPER=" + wrapper.getPath(),
                        "FRAMEBIND_FORGE_PLUGIN=" + plugin.getPath(),
                        "CARGO_PROFILE_RELEASE_LTO=false",
                        "CARGO_TARGET_DIR=" + new File(workspace, "target/forge").getPath()),
                list.subList(list.size() - 4, list.size()));
        // The manifest's value of a name the task sets is replaced, not kept beside it.
        assertEquals(plugin.getPath(), ours.get("FRAMEBIND_FORGE_PLUGIN"));
        assertEquals("x", ours.get("SAMPLE_HOST"));
    }

    @Test
    public void anInheritedWrapperCannotReplaceTheForgeVariables() {
        Map<String, Object> environment = new HashMap<>();
        environment.put("RUSTC_WRAPPER", "/inherited/sccache");
        environment.put("CARGO_TARGET_DIR", "/inherited/target");
        environment.put("FRAMEBIND_FORGE_PLUGIN", "/inherited/plugin");
        environment.put("FORGE_OPT", "0");
        environment.put("__FORGE_LLVM_CODEGEN", "1");
        environment.put("HOME", "/home/dev");
        BuildRustLibraryTask.ForgeCodegen forge = forge();
        BuildRustLibraryTask.applyEnvironment(
                environment,
                BuildRustLibraryTask.cargoEnvironment(
                        Map.of(), new File("/ndk"), CARGO, "/usr/bin", forge),
                forge);
        assertEquals(wrapper.getPath(), environment.get("RUSTC_WRAPPER"));
        assertEquals(
                new File(workspace, "target/forge").getPath(), environment.get("CARGO_TARGET_DIR"));
        assertEquals(plugin.getPath(), environment.get("FRAMEBIND_FORGE_PLUGIN"));
        // An inherited forge knob would change the code forge writes; __FORGE_LLVM_CODEGEN would
        // make LLVM write it.
        assertEquals(List.of(), forgeKnobs(environment));
        assertEquals("/home/dev", environment.get("HOME"));
    }

    @Test
    public void manifestForgeKnobsReachOnlyLlvmBuilds() {
        Map<String, String> manifestEnv =
                new TreeMap<>(
                        Map.of(
                                "FORGE_DYLIB_LTO", "1",
                                "FORGE_HOME", "/elsewhere",
                                "FORGE_LTO", "1",
                                "FORGE_OPT", "0",
                                "SAMPLE_HOST", "x",
                                "__FORGE_LLVM_CODEGEN", "1"));
        BuildRustLibraryTask.ForgeCodegen forge = forge();
        Map<String, Object> environment = new HashMap<>();
        BuildRustLibraryTask.applyEnvironment(
                environment,
                BuildRustLibraryTask.cargoEnvironment(
                        manifestEnv, new File("/ndk"), CARGO, "/usr/bin", forge),
                forge);
        assertEquals(List.of(), forgeKnobs(environment));
        assertEquals("x", environment.get("SAMPLE_HOST"));
        // An LLVM build passes every app.env entry, first and in order, as before.
        List<String> llvm =
                entries(
                        BuildRustLibraryTask.cargoEnvironment(
                                manifestEnv, new File("/ndk"), CARGO, "/usr/bin", null));
        assertEquals(
                List.of(
                        "FORGE_DYLIB_LTO=1",
                        "FORGE_HOME=/elsewhere",
                        "FORGE_LTO=1",
                        "FORGE_OPT=0",
                        "SAMPLE_HOST=x",
                        "__FORGE_LLVM_CODEGEN=1"),
                llvm.subList(0, 6));
    }

    /** The names of {@code environment} that forge reads as knobs. */
    private static List<String> forgeKnobs(Map<String, ?> environment) {
        return environment.keySet().stream()
                .filter(name -> name.startsWith("FORGE_") || name.startsWith("__FORGE_"))
                .toList();
    }

    @Test
    public void withoutForgeInheritedVariablesOutsideTheFlagsStay() {
        Map<String, Object> environment = new HashMap<>();
        environment.put("RUSTC_WRAPPER", "/inherited/sccache");
        environment.put("CARGO_TARGET_DIR", "/inherited/target");
        environment.put("FORGE_OPT", "0");
        environment.put("__FORGE_LLVM_CODEGEN", "1");
        BuildRustLibraryTask.applyEnvironment(
                environment,
                BuildRustLibraryTask.cargoEnvironment(
                        Map.of(), new File("/ndk"), CARGO, "/usr/bin", null),
                null);
        assertFalse(environment.containsKey("RUSTC_WRAPPER"));
        assertEquals("/inherited/target", environment.get("CARGO_TARGET_DIR"));
        assertEquals("0", environment.get("FORGE_OPT"));
        assertEquals("1", environment.get("__FORGE_LLVM_CODEGEN"));
    }

    @Test
    public void forgeNamesTheNdkClangAsTheTargetsAssembler() {
        List<String> args =
                BuildRustLibraryTask.cargoArguments(
                        List.of("arm64-v8a"), true, "app", OUT, forge());
        List<String> expected =
                new ArrayList<>(
                        List.of("ndk", "-t", "arm64-v8a", "--platform", "30", "-o", "/out",
                                "build", "-p", "app", "--locked", "--offline", "--profile",
                                "android-dev"));
        expected.addAll(
                List.of(
                        "--config",
                        "env.\"CC_aarch64-linux-android\".value=\"" + clang.getPath() + "\"",
                        "--config",
                        "env.\"CC_aarch64-linux-android\".force=true"));
        assertEquals(expected, args);
    }

    @Test
    public void theClangPathIsQuotedForToml() {
        assertEquals(
                "\"/a\\\\b\\\"c\"", BuildRustLibraryTask.tomlString("/a\\b\"c"));
    }

    @Test
    public void anNdkWithoutTheClangFails() throws IOException {
        File empty = folder.newFolder("empty-ndk");
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () ->
                                BuildRustLibraryTask.forgeCodegen(
                                        BUILD_FILE,
                                        wrapper.getPath(),
                                        plugin.getPath(),
                                        workspace,
                                        empty));
        assertEquals(
                FailureMessage.of(
                        BUILD_FILE,
                        BuildRustLibraryTask.FORGE_WRAPPER_PROPERTY,
                        "no aarch64-linux-android30-clang under the NDK's"
                                + " toolchains/llvm/prebuilt/*/bin, which a forge build needs to"
                                + " assemble forge's assembly for arm64; install NDK "
                                + FramebindAppPlugin.NDK_VERSION),
                failure.getMessage());
    }

    @Test
    public void oneWithoutTheOtherFailsNamingTheMissingOne() {
        assertFailure(
                () -> forge(wrapper.getPath(), null),
                BuildRustLibraryTask.FORGE_PLUGIN_PROPERTY,
                "is not set while framebind.forgeWrapper is: set both or neither");
        assertFailure(
                () -> forge(null, plugin.getPath()),
                BuildRustLibraryTask.FORGE_WRAPPER_PROPERTY,
                "is not set while framebind.forgePlugin is: set both or neither");
    }

    @Test
    public void aRelativePathFails() {
        assertFailure(
                () -> forge("scripts/forge-rustc.sh", plugin.getPath()),
                BuildRustLibraryTask.FORGE_WRAPPER_PROPERTY,
                "is not an absolute path");
        assertFailure(
                () -> forge(wrapper.getPath(), ""),
                BuildRustLibraryTask.FORGE_PLUGIN_PROPERTY,
                "is not an absolute path");
        // Path.of refuses a NUL with an exception that quotes the value.
        assertFailure(
                () -> forge(folder.getRoot().getPath() + "/a\0b", plugin.getPath()),
                BuildRustLibraryTask.FORGE_WRAPPER_PROPERTY,
                "is not an absolute path");
    }

    @Test
    public void aMissingFileFails() {
        assertFailure(
                () -> forge(wrapper.getPath(), new File(folder.getRoot(), "gone").getPath()),
                BuildRustLibraryTask.FORGE_PLUGIN_PROPERTY,
                "names no regular file (a missing file, a folder or a symbolic link)");
    }

    @Test
    public void aFolderOrASymbolicLinkFails() throws IOException {
        assertFailure(
                () -> forge(folder.getRoot().getPath(), plugin.getPath()),
                BuildRustLibraryTask.FORGE_WRAPPER_PROPERTY,
                "names no regular file (a missing file, a folder or a symbolic link)");
        Path link = folder.getRoot().toPath().resolve("plugin-link");
        Files.createSymbolicLink(link, plugin.toPath());
        assertFailure(
                () -> forge(wrapper.getPath(), link.toString()),
                BuildRustLibraryTask.FORGE_PLUGIN_PROPERTY,
                "names no regular file (a missing file, a folder or a symbolic link)");
    }

    @Test
    public void aFileWritableByOthersFails() throws IOException {
        Files.setPosixFilePermissions(
                plugin.toPath(), PosixFilePermissions.fromString("rw-rw-rw-"));
        assertFailure(
                () -> forge(),
                BuildRustLibraryTask.FORGE_PLUGIN_PROPERTY,
                "names a file writable by its group or others");
        Files.setPosixFilePermissions(
                wrapper.toPath(), PosixFilePermissions.fromString("rwxrwxr-x"));
        assertFailure(
                () -> forge(),
                BuildRustLibraryTask.FORGE_WRAPPER_PROPERTY,
                "names a file writable by its group or others");
    }

    @Test
    public void onlyTheUserOrRootMayOwnTheFiles() {
        // The refusal itself needs a file another user owns, which a test cannot make.
        assertTrue(BuildRustLibraryTask.ownedByUserOrRoot("dev", "dev"));
        assertTrue(BuildRustLibraryTask.ownedByUserOrRoot("root", "dev"));
        assertFalse(BuildRustLibraryTask.ownedByUserOrRoot("mallory", "dev"));
        assertFalse(BuildRustLibraryTask.ownedByUserOrRoot("dev2", "dev"));
    }

    @Test
    public void aWrapperThatIsNotExecutableFails() {
        assertTrue(wrapper.setExecutable(false, false));
        assertFailure(
                () -> forge(),
                BuildRustLibraryTask.FORGE_WRAPPER_PROPERTY,
                "names a file that is not executable");
    }

    /** The failure names the build file and the property, and holds neither path's value. */
    private void assertFailure(
            org.junit.function.ThrowingRunnable run, String property, String what) {
        GradleException failure = assertThrows(GradleException.class, run);
        assertEquals(FailureMessage.of(BUILD_FILE, property, what), failure.getMessage());
        String message = failure.getMessage();
        assertFalse(message, message.contains(folder.getRoot().getPath()));
    }

    private static List<String> entries(Map<String, String> environment) {
        List<String> list = new ArrayList<>();
        new LinkedHashMap<>(environment).forEach((key, value) -> list.add(key + "=" + value));
        return list;
    }
}
