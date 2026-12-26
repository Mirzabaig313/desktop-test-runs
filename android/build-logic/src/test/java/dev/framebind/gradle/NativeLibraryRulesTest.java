package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;
import static org.junit.Assume.assumeFalse;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.time.Duration;
import java.util.List;
import java.util.Set;
import org.gradle.api.GradleException;
import org.gradle.api.Project;
import org.gradle.api.file.Directory;
import org.gradle.testfixtures.ProjectBuilder;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * The parts of the Rust library's build and symbol check that need no Gradle run (task 3): the
 * Cargo arguments, the library's name from {@code cargo metadata}, the NDK's {@code llvm-nm}, the
 * entry point in its output, and {@code app.env.*} values as Java string literals.
 */
public class NativeLibraryRulesTest {
    /** Fake NDK folders. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final File MANIFEST = new File("/a/app/framebind-app.properties");
    private static final File BUILD_FILE = new File("/a/app/build.gradle.kts");
    private static final String ENTRY_POINT = "Java_dev_framebind_host_RustBridge_nativeCreate";
    private static final String KEPT_NM = "; its output is in failures/llvm-nm.txt";
    private static final String FIRST_LINE = " (--stacktrace shows its first error line)";

    @Test
    public void aDebuggableVariantBuildsWithTheAndroidDevProfile() {
        assertEquals(
                List.of(
                        "ndk", "-t", "arm64-v8a", "-t", "x86_64", "--platform", "30", "-o",
                                "/out", "build", "-p", "example-app-android",
                        "--locked", "--offline", "--profile", "android-dev"),
                BuildRustLibraryTask.cargoArguments(
                        List.of("arm64-v8a", "x86_64"), true, "example-app-android", new File(
                                "/out")));
    }

    @Test
    public void aVariantThatIsNotDebuggableBuildsWithTheReleaseProfile() {
        assertEquals(
                List.of("ndk", "-t", "arm64-v8a", "--platform", "30", "-o", "/out", "build", "-p",
                        "app", "--locked", "--offline", "--release"),
                BuildRustLibraryTask.cargoArguments(List.of("arm64-v8a"), false, "app", new File(
                        "/out")));
    }

    @Test
    public void cargoArgumentsNameThePlatformLevel() {
        // cargo-ndk's own option, so before `build`; 30 is the host's minSdk.
        List<String> args =
                BuildRustLibraryTask.cargoArguments(
                        List.of("arm64-v8a"), false, "app", new File("/out"));
        int platform = args.indexOf("--platform");
        assertTrue("--platform is passed", platform > 0);
        assertEquals("30", args.get(platform + 1));
        assertTrue("--platform comes before build", platform < args.indexOf("build"));
    }

    @Test
    public void theLibraryNameIsTheCdylibTargetsName() {
        String json =
                new CargoJson()
                        .member("example-app-android")
                        .pkg("example-app-android", null)
                        .library("example-app-android", "example_app_android", "cdylib")
                        .build();
        assertEquals(
                "example_app_android", CargoMetadata.parse(MANIFEST, json).libraryName(MANIFEST,
                        "example-app-android"));
    }

    @Test
    public void aCrateWithoutACdylibTargetFails() {
        String json =
                new CargoJson()
                        .member("example-app-android")
                        .pkg("example-app-android", null)
                        .library("example-app-android", "example_app_android", "lib")
                        .build();
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () -> CargoMetadata.parse(MANIFEST, json).libraryName(MANIFEST,
                                "example-app-android"));
        assertEquals(
                FailureMessage.of(
                        MANIFEST,
                        "app.rust.crate",
                        "the crate has no cdylib target; an app crate is a cdylib that uses"
                                + " framebind_android::app!"),
                failure.getMessage());
    }

    @Test
    public void aCdylibNameThatIsNotAFileNameFails() {
        String json =
                new CargoJson()
                        .member("example-app-android")
                        .pkg("example-app-android", null)
                        .library("example-app-android", "../x", "cdylib")
                        .build();
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () -> CargoMetadata.parse(MANIFEST, json).libraryName(MANIFEST,
                                "example-app-android"));
        assertEquals(
                FailureMessage.of(
                        MANIFEST,
                        "app.rust.crate",
                        "cargo metadata names the crate's cdylib with characters other than"
                                + " letters, digits and"
                                + " underscores"),
                failure.getMessage());
    }

    @Test
    public void theLibraryNameNeedsTheTargetsCargoPrints() throws IOException {
        // The recorded output keeps no targets: cargo always prints them, so their absence fails.
        String json;
        try (java.io.InputStream in = getClass().getResourceAsStream(
                "/cargo-metadata/framebind.json")) {
            json = new String(in.readAllBytes(), java.nio.charset.StandardCharsets.UTF_8);
        }
        CargoMetadata metadata = CargoMetadata.parse(MANIFEST, json);
        GradleException failure =
                assertThrows(GradleException.class, () -> metadata.libraryName(MANIFEST,
                        "framebind-gallery-android"));
        assertTrue(failure.getMessage(), failure.getMessage().startsWith(FailureMessage.of(MANIFEST,
                "app.rust.workspace", "")));
    }

    @Test
    public void theLibraryNameOfACrateThatIsNoMemberFails() {
        String json = new CargoJson().member("example-app-android").pkg("example-app-android",
                null).build();
        GradleException failure =
                assertThrows(GradleException.class, () -> CargoMetadata.parse(MANIFEST,
                        json).libraryName(MANIFEST, "other"));
        assertEquals(
                FailureMessage.of(MANIFEST, "app.rust.crate",
                        "no member of the workspace at app.rust.workspace has this name"),
                failure.getMessage());
    }

    @Test
    public void aLibraryThatWasNotBuiltIsReported() throws IOException {
        File libraries = folder.newFolder("libs");
        File expected = new File(libraries, "x86_64/libapp.so");
        assertEquals(
                List.of(FailureMessage.of(MANIFEST, "app.rust.crate", expected.getPath() + " was"
                        + " not built")),
                CheckNativeLibraryTask.libraryProblems(
                        MANIFEST, libraries("libs", "x86_64"), tools(fakeNm("exit 0")),
                        Set.of(), failures()));
    }

    @Test
    public void aLibraryWithTheEntryPointPassesAndOneWithoutFails() throws IOException {
        File libraries = folder.newFolder("libs");
        writeLibrary(libraries, "arm64-v8a");
        writeLibrary(libraries, "x86_64");
        // The fake llvm-nm lists the entry point for the arm64-v8a library only.
        File nm = fakeNm(
                "case \"$3\" in *arm64-v8a*) echo \"0000000000001000 T " + ENTRY_POINT + "\" ;;"
                        + " esac");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                MANIFEST,
                                "app.rust.crate",
                                new File(libraries, "x86_64/libapp.so").getPath()
                                        + " exports no "
                                        + ENTRY_POINT
                                        + ": the crate does not use framebind_android::app!")),
                CheckNativeLibraryTask.libraryProblems(
                        MANIFEST, libraries("libs", "arm64-v8a", "x86_64"), tools(nm),
                        Set.of(), failures()));
    }

    @Test
    public void aLibraryLlvmNmCannotReadFails() throws IOException {
        File libraries = folder.newFolder("libs");
        writeLibrary(libraries, "x86_64");
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () ->
                                CheckNativeLibraryTask.libraryProblems(
                                        MANIFEST,
                                        libraries("libs", "x86_64"),
                                        tools(fakeNm("exit 1")), Set.of(), failures()));
        assertEquals(
                FailureMessage.of(
                        MANIFEST, "app.rust.crate", "llvm-nm could not read " + new File(libraries,
                                "x86_64/libapp.so").getPath() + KEPT_NM),
                failure.getMessage());
        assertNull(failure.getCause());
    }

    private CheckNativeLibraryTask.LibrarySet libraries(String name, String... abis) {
        return new CheckNativeLibraryTask.LibrarySet(new File(folder.getRoot(), name), "app",
                List.of(abis));
    }

    private static void writeLibrary(File libraries, String abi) throws IOException {
        File library = new File(libraries, abi + "/libapp.so");
        Files.createDirectories(library.getParentFile().toPath());
        Files.writeString(library.toPath(), "not a real library");
    }

    /** An executable script standing in for llvm-nm; {@code body} sees its arguments. */
    private File fakeNm(String body) throws IOException {
        return fakeTool("llvm-nm", body);
    }

    /** {@code nm}, and a fake llvm-readelf that prints 16 KB aligned LOAD segments. */
    private CheckNativeLibraryTask.NdkTools tools(File nm) throws IOException {
        return new CheckNativeLibraryTask.NdkTools(nm, fakeReadelf(ALIGNED_16_KB));
    }

    /** A fake llvm-readelf printing {@code output}, a here-document's text. */
    private File fakeReadelf(String output) throws IOException {
        return fakeTool("llvm-readelf", "cat <<'OUT'\n" + output + "OUT");
    }

    private File fakeTool(String name, String body) throws IOException {
        File tool = new File(folder.getRoot(), name);
        Files.writeString(tool.toPath(), "#!/bin/sh\n" + body + "\n");
        assertTrue(tool.setExecutable(true));
        return tool;
    }

    /** {@code llvm-readelf -lW}'s program headers of a library linked for 16 KB pages. */
    private static final String ALIGNED_16_KB =
            "Program Headers:\n"
                    + "  Type  Offset   VirtAddr           PhysAddr           FileSiz  MemSiz   Flg"
                    + " Align\n"
                    + "  PHDR  0x000040 0x0000000000000040 0x0000000000000040 0x000230 0x000230 R"
                    + "   0x8\n"
                    + "  LOAD  0x000000 0x0000000000000000 0x0000000000000000 0x5ed190 0x5ed190 R E"
                    + " 0x4000\n"
                    + "  LOAD  0x5ed190 0x00000000005f1190 0x00000000005f1190 0x045508 0x045e70 RW "
                    + " 0x4000\n"
                    + "  GNU_STACK 0x0 0x0 0x0 0x0 0x0 RW 0x0\n";

    private static final String NOT_16_KB =
            " is not aligned for 16 KB memory pages: llvm-readelf -lW shows no LOAD segment, or one"
                    + " aligned to less than 0x4000; link it with -Wl,-z,max-page-size=16384";

    @Test
    public void every16KbAlignedLoadSegmentPasses() {
        assertTrue(CheckNativeLibraryTask.alignedFor16KbPages(ALIGNED_16_KB));
        assertTrue(
                CheckNativeLibraryTask.alignedFor16KbPages(
                        "  LOAD 0x0 0x0 0x0 0x10 0x10 R E 0x10000\n"));
    }

    @Test
    public void aLoadSegmentAlignedTo4KbFails() {
        assertFalse(
                CheckNativeLibraryTask.alignedFor16KbPages(
                        ALIGNED_16_KB + "  LOAD 0x0 0x0 0x0 0x10 0x10 RW  0x1000\n"));
    }

    @Test
    public void noLoadSegmentOrAnUnreadableAlignmentFails() {
        assertFalse(CheckNativeLibraryTask.alignedFor16KbPages("Program Headers:\n"));
        assertFalse(CheckNativeLibraryTask.alignedFor16KbPages(""));
        assertFalse(
                CheckNativeLibraryTask.alignedFor16KbPages(
                        "  LOAD 0x0 0x0 0x0 0x10 0x10 R E 16384\n"));
        assertFalse(
                CheckNativeLibraryTask.alignedFor16KbPages(
                        "  LOAD 0x0 0x0 0x0 0x10 0x10 R E 0xzz\n"));
    }

    @Test
    public void aLibraryNotAlignedFor16KbPagesIsReported() throws IOException {
        File libraries = folder.newFolder("libs");
        writeLibrary(libraries, "arm64-v8a");
        writeLibrary(libraries, "x86_64");
        File nm = fakeNm("echo \"0000000000001000 T " + ENTRY_POINT + "\"");
        // The fake llvm-readelf prints 4 KB segments for the x86_64 library only.
        File readelf =
                fakeTool(
                        "llvm-readelf",
                        "case \"$2\" in *x86_64*) echo '  LOAD 0x0 0x0 0x0 0x10 0x10 R E 0x1000' ;;"
                                + " *) echo '  LOAD 0x0 0x0 0x0 0x10 0x10 R E 0x4000' ;; esac");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                MANIFEST,
                                "app.rust.crate",
                                new File(libraries, "x86_64/libapp.so").getPath() + NOT_16_KB)),
                CheckNativeLibraryTask.libraryProblems(
                        MANIFEST,
                        libraries("libs", "arm64-v8a", "x86_64"),
                        new CheckNativeLibraryTask.NdkTools(nm, readelf), Set.of(), failures()));
    }

    @Test
    public void aLibraryLlvmReadelfCannotReadFails() throws IOException {
        File libraries = folder.newFolder("libs");
        writeLibrary(libraries, "x86_64");
        CheckNativeLibraryTask.NdkTools tools =
                new CheckNativeLibraryTask.NdkTools(
                        fakeNm("echo \"0000000000001000 T " + ENTRY_POINT + "\""),
                        fakeTool("llvm-readelf", "exit 1"));
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () ->
                                CheckNativeLibraryTask.libraryProblems(
                                        MANIFEST,
                                        libraries("libs", "x86_64"),
                                        tools, Set.of(), failures()));
        assertEquals(
                FailureMessage.of(
                        MANIFEST,
                        "app.rust.crate",
                        "llvm-readelf could not read "
                                + new File(libraries, "x86_64/libapp.so").getPath()
                                + "; its output is in failures/llvm-readelf.txt"),
                failure.getMessage());
    }

    @Test
    public void llvmReadelfIsFoundUnderTheNdk() throws IOException {
        File ndk = folder.newFolder("ndk");
        File readelf = new File(ndk, "toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-readelf");
        Files.createDirectories(readelf.getParentFile().toPath());
        Files.writeString(readelf.toPath(), "#!/bin/sh\n");
        assertTrue(readelf.setExecutable(true));
        assertEquals(readelf.getAbsoluteFile(), Executables.llvmReadelf(BUILD_FILE, ndk));
    }

    @Test
    public void llvmReadelfMissingFails() throws IOException {
        File ndk = folder.newFolder("ndk");
        File bin = new File(ndk, "toolchains/llvm/prebuilt/darwin-x86_64/bin");
        Files.createDirectories(bin.toPath());
        // llvm-nm alone is not enough.
        File nm = new File(bin, "llvm-nm");
        Files.writeString(nm.toPath(), "#!/bin/sh\n");
        assertTrue(nm.setExecutable(true));
        GradleException failure =
                assertThrows(GradleException.class, () -> Executables.llvmReadelf(BUILD_FILE, ndk));
        assertEquals(
                FailureMessage.of(
                        BUILD_FILE,
                        "ndkVersion",
                        "no llvm-readelf under the NDK's toolchains/llvm/prebuilt/*/bin, which the"
                                + " build needs to check the library's alignment for 16 KB memory"
                                + " pages; install NDK "
                                + FramebindAppPlugin.NDK_VERSION),
                failure.getMessage());
    }

    @Test
    public void llvmNmIsFoundUnderTheNdk() throws IOException {
        File ndk = folder.newFolder("ndk");
        File nm = new File(ndk, "toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-nm");
        Files.createDirectories(nm.getParentFile().toPath());
        Files.writeString(nm.toPath(), "#!/bin/sh\n");
        assertTrue(nm.setExecutable(true));
        assertEquals(nm.getAbsoluteFile(), Executables.llvmNm(BUILD_FILE, ndk));
    }

    @Test
    public void llvmNmMissingFails() throws IOException {
        File ndk = folder.newFolder("ndk");
        Files.createDirectories(new File(ndk,
                "toolchains/llvm/prebuilt/darwin-x86_64/bin").toPath());
        GradleException failure = assertThrows(GradleException.class, () -> Executables.llvmNm(
                BUILD_FILE, ndk));
        assertEquals(
                FailureMessage.of(
                        BUILD_FILE,
                        "ndkVersion",
                        "no llvm-nm under the NDK's toolchains/llvm/prebuilt/*/bin, which the build"
                                + " needs to check the"
                                + " library's JNI entry point; install NDK "
                                + FramebindAppPlugin.NDK_VERSION),
                failure.getMessage());
    }

    @Test
    public void theEntryPointIsFoundAsAWholeSymbol() {
        assertTrue(CheckNativeLibraryTask.exportsEntryPoint(
                "0000000000012340 T " + ENTRY_POINT + "\n"));
        assertTrue(
                CheckNativeLibraryTask.exportsEntryPoint(
                        "0000000000001000 T JNI_OnLoad\r\n0000000000012340 T " + ENTRY_POINT));
    }

    @Test
    public void aSymbolThatOnlyStartsOrEndsWithTheEntryPointIsNotIt() {
        assertFalse(CheckNativeLibraryTask.exportsEntryPoint(
                "0000000000012340 T " + ENTRY_POINT + "X\n"));
        assertFalse(CheckNativeLibraryTask.exportsEntryPoint(
                "0000000000012340 T X" + ENTRY_POINT + "\n"));
        assertFalse(CheckNativeLibraryTask.exportsEntryPoint(""));
    }

    @Test
    public void aDataSymbolWithTheEntryPointsNameIsNotIt() {
        for (String type : List.of("D", "d", "B", "R", "U", "W", "V")) {
            assertFalse(type, CheckNativeLibraryTask.exportsEntryPoint(
                    "0000000000012340 " + type + " " + ENTRY_POINT + "\n"));
        }
        assertTrue(CheckNativeLibraryTask.exportsEntryPoint(
                "0000000000012340 t " + ENTRY_POINT + "\n"));
    }

    @Test
    public void aToolFailureKeepsItsErrorsInAFileAndItsFirstErrorLineAsTheCause()
            throws IOException {
        File libraries = folder.newFolder("libs");
        writeLibrary(libraries, "x86_64");
        File nm = fakeNm("printf '\\n  bad file\\033[2J\\nsecond\\n' >&2; exit 1");
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () ->
                                CheckNativeLibraryTask.libraryProblems(
                                        MANIFEST,
                                        libraries("libs", "x86_64"),
                                        tools(nm), Set.of(), failures()));
        assertEquals(
                FailureMessage.of(
                        MANIFEST,
                        "app.rust.crate",
                        "llvm-nm could not read "
                                + new File(libraries, "x86_64/libapp.so").getPath()
                                + KEPT_NM
                                + FIRST_LINE),
                failure.getMessage());
        assertFalse(failure.getMessage(), failure.getMessage().contains("bad file"));
        assertEquals("bad file\\u001b[2J", failure.getCause().getMessage());
        assertEquals(
                "error output:\n\n  bad file\033[2J\nsecond\n\noutput:\n",
                Files.readString(new File(folder.getRoot(), "failures/llvm-nm.txt").toPath()));
    }

    @Test
    public void aToolOutputPastTheCapStopsTheToolWhileItRuns() throws IOException {
        // The tool would sleep past the time limit: only the cap ends it early.
        assertToolFails(
                "printf '%02000d' 0; exec sleep 60",
                new BoundedProcess.Limits(Duration.ofSeconds(30), 1000, 1000),
                "llvm-nm printed more than 1000 bytes reading ");
    }

    @Test
    public void aToolPastTheTimeLimitIsStopped() throws IOException {
        assertToolFails(
                "exec sleep 60",
                new BoundedProcess.Limits(Duration.ofSeconds(5), 1000, 1000),
                "llvm-nm did not finish reading ");
    }

    @Test
    public void aToolOutputThatIsNotUtf8SaysSo() throws IOException {
        assertToolFails(
                "printf 'a\\377'",
                CheckNativeLibraryTask.TOOL_LIMITS,
                "llvm-nm printed output that is not UTF-8 reading ");
    }

    @Test
    public void aToolErrorOutputThatIsNotUtf8IsQuotedWithAReplacementCharacter()
            throws IOException {
        File library = new File(folder.getRoot(), "libapp.so");
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () -> runTool("printf 'bad \\377\\n' >&2; exit 1",
                                CheckNativeLibraryTask.TOOL_LIMITS, library));
        assertEquals(
                FailureMessage.of(
                        MANIFEST,
                        "app.rust.crate",
                        "llvm-nm could not read " + library.getPath() + KEPT_NM + FIRST_LINE),
                failure.getMessage());
        assertEquals("bad \ufffd", failure.getCause().getMessage());
    }

    @Test
    public void aToolThatCannotStartFails() throws IOException {
        File notExecutable = folder.newFile("llvm-nm");
        CheckNativeLibraryTask.Blame blame =
                new CheckNativeLibraryTask.Blame(MANIFEST, "app.rust.crate");
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () ->
                                CheckNativeLibraryTask.toolOutput(
                                        blame,
                                        notExecutable,
                                        List.of(),
                                        new File(folder.getRoot(), "libapp.so"),
                                        CheckNativeLibraryTask.TOOL_LIMITS,
                                        failures()));
        assertEquals(
                FailureMessage.of(MANIFEST, "app.rust.crate", "llvm-nm could not be run"),
                failure.getMessage());
    }

    @Test
    public void anInterruptedToolRunFails() throws IOException {
        File library = new File(folder.getRoot(), "libapp.so");
        Thread.currentThread().interrupt();
        try {
            GradleException failure =
                    assertThrows(
                            GradleException.class,
                            () -> runTool("exec sleep 60", CheckNativeLibraryTask.TOOL_LIMITS,
                                    library));
            assertEquals(
                    FailureMessage.of(MANIFEST, "app.rust.crate", "llvm-nm was interrupted"),
                    failure.getMessage());
            // The run keeps the interrupt for the caller.
            assertTrue(Thread.currentThread().isInterrupted());
        } finally {
            Thread.interrupted();
        }
    }

    @Test
    public void aCargoOutputFolderThatCannotBeListedFails() throws IOException {
        File libraries = folder.newFolder("libs");
        writeLibrary(libraries, "x86_64");
        File locked = new File(libraries, "locked");
        assertTrue(new File(locked, "inside").mkdirs());
        assertTrue(locked.setReadable(false));
        try {
            // A user who can read every folder (root) cannot run this case.
            assumeFalse(locked.canRead());
            GradleException failure =
                    assertThrows(
                            GradleException.class,
                            () ->
                                    CheckNativeLibraryTask.libraryProblems(
                                            MANIFEST,
                                            libraries("libs", "x86_64"),
                                            tools(fakeNm("echo \"0000000000001000 T "
                                                    + ENTRY_POINT + "\"")),
                                            Set.of(),
                                            failures()));
            assertEquals(
                    FailureMessage.of(
                            MANIFEST,
                            "app.rust.crate",
                            "the Cargo build's output folder cannot be listed"),
                    failure.getMessage());
        } finally {
            assertTrue(locked.setReadable(true));
        }
    }

    @Test
    public void aMissingMergedFolderHoldsNoLibrary() throws IOException {
        File missing = new File(folder.getRoot(), "missing");
        assertEquals(
                List.of(),
                CheckPackagedLibrariesTask.problems(
                        missing, fakeReadelf(ALIGNED_16_KB), failures(), true));
    }

    @Test
    public void aMissingMergedFolderOfTheAppFails() throws IOException {
        File missing = new File(folder.getRoot(), "missing");
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () ->
                                CheckPackagedLibrariesTask.problems(
                                        missing, fakeReadelf(ALIGNED_16_KB), failures(), false));
        assertEquals(
                FailureMessage.of(
                        missing,
                        CheckPackagedLibrariesTask.KEY,
                        "the merged native libraries cannot be listed"),
                failure.getMessage());
    }

    @Test
    public void anUnlistableMergedLibrariesFolderFails() throws IOException {
        File merged = folder.newFolder("merged");
        File locked = new File(merged, "lib");
        assertTrue(new File(locked, "x86_64").mkdirs());
        assertTrue(locked.setReadable(false));
        try {
            // A user who can read every folder (root) cannot run this case.
            assumeFalse(locked.canRead());
            GradleException failure =
                    assertThrows(
                            GradleException.class,
                            () ->
                                    CheckPackagedLibrariesTask.problems(
                                            merged, fakeReadelf(ALIGNED_16_KB), failures(), false));
            assertEquals(
                    FailureMessage.of(
                            merged,
                            CheckPackagedLibrariesTask.KEY,
                            "the merged native libraries cannot be listed"),
                    failure.getMessage());
        } finally {
            assertTrue(locked.setReadable(true));
        }
    }

    /** {@code body} as llvm-nm fails with {@code whatBeforeTheLibrary} and the library's path. */
    private void assertToolFails(
            String body, BoundedProcess.Limits limits, String whatBeforeTheLibrary)
            throws IOException {
        File library = new File(folder.getRoot(), "libapp.so");
        GradleException failure =
                assertThrows(GradleException.class, () -> runTool(body, limits, library));
        assertEquals(
                FailureMessage.of(
                        MANIFEST, "app.rust.crate", whatBeforeTheLibrary + library.getPath()),
                failure.getMessage());
    }

    private String runTool(String body, BoundedProcess.Limits limits, File library)
            throws IOException {
        return CheckNativeLibraryTask.toolOutput(
                new CheckNativeLibraryTask.Blame(MANIFEST, "app.rust.crate"),
                fakeNm(body),
                List.of("-D", "--defined-only"),
                library,
                limits,
                failures());
    }

    /** Where the cases keep a failed tool's output: {@code failures/} in the case's folder. */
    private FailureOutput failures() {
        return new FailureOutput(new File(folder.getRoot(), "failures"), folder.getRoot());
    }

    @Test
    public void aFileBesideTheBuiltLibrariesIsReported() throws IOException {
        File libraries = folder.newFolder("libs");
        writeLibrary(libraries, "x86_64");
        writeLibrary(libraries, "arm64-v8a");
        Files.writeString(new File(libraries, "x86_64/libc++_shared.so").toPath(), "x");
        Files.writeString(new File(libraries, "notes.txt").toPath(), "x");
        File nm = fakeNm("echo \"0000000000001000 T " + ENTRY_POINT + "\"");
        String beside =
                " is not lib<name>.so of the crate for a requested ABI; the Cargo build's output"
                        + " folder holds only those, so nothing the checks did not read is"
                        + " packaged";
        assertEquals(
                List.of(
                        FailureMessage.of(
                                MANIFEST,
                                "app.rust.crate",
                                new File(libraries, "arm64-v8a/libapp.so").getPath() + beside),
                        FailureMessage.of(
                                MANIFEST,
                                "app.rust.crate",
                                new File(libraries, "notes.txt").getPath() + beside),
                        FailureMessage.of(
                                MANIFEST,
                                "app.rust.crate",
                                new File(libraries, "x86_64/libc++_shared.so").getPath() + beside)),
                CheckNativeLibraryTask.libraryProblems(
                        MANIFEST, libraries("libs", "x86_64"), tools(nm),
                        Set.of(), failures()));
    }

    @Test
    public void theCargoBuildHasATimeout() {
        Project project = ProjectBuilder.builder().withProjectDir(folder.getRoot()).build();
        BuildRustLibraryTask task =
                project.getTasks().register("build", BuildRustLibraryTask.class).get();
        assertEquals(Duration.ofMinutes(60), BuildRustLibraryTask.TIMEOUT);
        assertEquals(BuildRustLibraryTask.TIMEOUT, task.getTimeout().get());
    }

    @Test
    public void anEnvValueBecomesAJavaStringLiteral() {
        assertEquals("\"example.org\"", AndroidSettings.javaStringLiteral("example.org"));
        // A backslash and a quote are escaped; "\\u" then stays text, not a Unicode escape.
        assertEquals("\"a\\\\u0022b\\\"c\"", AndroidSettings.javaStringLiteral("a\\u0022b\"c"));
    }

    @Test
    public void onlyThePluginsOwnFoldersAreIgnored() {
        File a = new File(folder.getRoot(), "a");
        File b = new File(folder.getRoot(), "b");
        List<File> plugins = List.of(a, b);
        assertFalse(CheckPackagedLibrariesTask.holdsOwnFolder(
                List.of(a.getAbsolutePath(), b.getAbsolutePath()), plugins));
        assertFalse(CheckPackagedLibrariesTask.holdsOwnFolder(List.of(), List.of()));
        assertTrue(CheckPackagedLibrariesTask.holdsOwnFolder(
                List.of(a.getAbsolutePath(), new File(a, "x86_64").getAbsolutePath()), plugins));
        assertTrue(CheckPackagedLibrariesTask.holdsOwnFolder(
                List.of(new File(b, "../a").getAbsolutePath()), plugins));
        assertTrue(CheckPackagedLibrariesTask.holdsOwnFolder(
                List.of(a.getAbsolutePath()), List.of()));
        assertTrue(CheckPackagedLibrariesTask.holdsOwnFolder(
                List.of(b.getAbsolutePath()), List.of()));
    }

    /** Every jniLibs folder of every layer, absolute, as Gradle spells a directory. */
    @Test
    public void theFolderPathsListEveryLayersFolders() throws IOException {
        Project project = ProjectBuilder.builder().withProjectDir(folder.newFolder()).build();
        Directory root = project.getLayout().getProjectDirectory();
        Directory alias = project.getObjects().directoryProperty()
                .fileValue(new File(root.getAsFile(), "b/../a")).get();
        assertEquals(
                List.of(root.dir("a").getAsFile().getAbsolutePath(),
                        root.dir("a").getAsFile().getAbsolutePath(),
                        root.dir("c").getAsFile().getAbsolutePath()),
                new RustLibraryTasks.FolderPaths().transform(
                        List.of(List.of(root.dir("a")), List.of(), List.of(alias, root.dir("c")))));
    }
}
