package dev.framebind.gradle;

import java.io.File;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.charset.CharacterCodingException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.stream.Stream;
import javax.inject.Inject;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.FileSystemOperations;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.ListProperty;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputDirectory;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.OutputDirectory;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.api.tasks.UntrackedTask;

/**
 * {@code checkNativeLibrary<Variant>}: for each processor type, the library
 * {@code buildRustLibrary<Variant>} built, {@code lib<name>.so} with {@code <name>} the
 * {@code cdylib} target of {@code app.rust.crate} in {@code cargo metadata}, must exist and export
 * {@code Java_dev_framebind_host_RustBridge_nativeCreate} (the NDK's
 * {@code llvm-nm -D --defined-only}). A crate without {@code framebind_android::app!} builds a
 * library that loads and then fails at its first native call. Each library's {@code LOAD}
 * segments must also be aligned to 16 KB or more (the NDK's {@code llvm-readelf -lW}), so it loads
 * on phones with 16 KB memory pages; {@code scripts/build-android.sh} checks the APK's own 16 KB
 * zip alignment with {@code zipalign -c -P 16}. A library that exports the marker of a
 * protection the app turned off ({@link SecurityOptOut}) needs that protection's
 * {@code security.off.*} key in the manifest, and the key needs the marker.
 *
 * <p>Its output is an empty folder that the plugin adds to the variant's jniLibs, so the jniLibs
 * merge, and every task that packages the libraries, runs after this check, whatever AGP names
 * those tasks.
 */
@UntrackedTask(
        because =
                "It reads cargo metadata and the library the untracked Cargo task builds on every"
                        + " run")
public abstract class CheckNativeLibraryTask extends DefaultTask
        implements FailureOutput.Keeper {
    /** The host's entry point that {@code framebind_android::app!} exports. */
    static final String ENTRY_POINT = "Java_dev_framebind_host_RustBridge_nativeCreate";

    /** How long one {@code llvm-nm} or {@code llvm-readelf} run may take: 300 seconds. */
    static final Duration TOOL_TIMEOUT = Duration.ofSeconds(300);

    /**
     * The bounds of one {@code llvm-nm} or {@code llvm-readelf} run: {@link #TOOL_TIMEOUT}, the
     * output cap of {@code cargo metadata}, and {@link BoundedProcess#MAX_ERROR_BYTES} of error
     * output.
     */
    static final BoundedProcess.Limits TOOL_LIMITS =
            new BoundedProcess.Limits(
                    TOOL_TIMEOUT, CargoRun.MAX_OUTPUT_BYTES, BoundedProcess.MAX_ERROR_BYTES);

    /**
     * The smallest alignment of a {@code LOAD} segment: 16 KB, so the library loads on phones
     * with 16 KB memory pages. Google Play requires 16 KB support for app updates from
     * 2027-02-01.
     */
    static final long MIN_LOAD_ALIGNMENT = 0x4000;

    /** Creates the task; Gradle instantiates it. */
    public CheckNativeLibraryTask() {}

    /**
     * Empties the gate folder.
     *
     * @return Gradle's file operations
     */
    @Inject
    protected abstract FileSystemOperations getFileSystemOperations();

    /**
     * The app's manifest. Absolute paths matter: the failures name the file.
     *
     * @return the manifest
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getManifest();

    /**
     * The libraries the Cargo task built, {@code <abi>/lib<name>.so}.
     *
     * @return the folder
     */
    @InputDirectory
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract DirectoryProperty getLibraries();

    /**
     * The processor types built, from {@code framebind.abis}.
     *
     * @return the ABIs
     */
    @Input
    public abstract ListProperty<String> getAbis();

    /**
     * The NDK of the module's {@code ndkVersion}, from AGP, which holds {@code llvm-nm} and
     * {@code llvm-readelf}.
     *
     * @return the NDK's folder
     */
    @Internal
    public abstract DirectoryProperty getNdkDirectory();

    /**
     * The module's build file, named with {@code ndkVersion} when the NDK lacks a tool. Only its
     * path is used.
     *
     * @return the build file
     */
    @Internal
    public abstract RegularFileProperty getBuildFile();

    /**
     * An empty folder, added to the variant's jniLibs so that their merge runs after the check.
     *
     * @return the folder
     */
    @OutputDirectory
    public abstract DirectoryProperty getGate();

    /**
     * Checks each processor type's library: the entry point, the alignment for 16 KB memory pages
     * and the security opt-out markers against the manifest's {@code security.off.*} keys.
     */
    @TaskAction
    public void check() {
        File gate = getGate().get().getAsFile();
        getFileSystemOperations().delete(spec -> spec.delete(gate));
        FailureOutput failures = clearFailureOutput();
        File file = getManifest().get().getAsFile();
        AppManifest manifest = AppManifest.read(file);
        String json =
                CargoRun.metadata(
                        file,
                        Executables.cargo(file),
                        manifest.getRustWorkspace(),
                        CargoRun.LIMITS,
                        failures);
        String name = CargoMetadata.parse(file, json).libraryName(file, manifest.getRustCrate());
        File ndk = getNdkDirectory().get().getAsFile();
        File buildFile = getBuildFile().get().getAsFile();
        NdkTools tools =
                new NdkTools(
                        Executables.llvmNm(buildFile, ndk),
                        Executables.llvmReadelf(buildFile, ndk));
        List<String> problems =
                libraryProblems(
                        file,
                        new LibrarySet(getLibraries().get().getAsFile(), name, getAbis().get()),
                        tools,
                        manifest.getSecurityOffKeys(),
                        failures);
        if (!problems.isEmpty()) {
            throw new GradleException(String.join("\n", problems));
        }
        TaskFiles.makeFolder(gate, "gate");
    }

    /**
     * The libraries to check: {@code <folder>/<abi>/lib<name>.so} for each ABI.
     *
     * @param folder the Cargo task's output folder
     * @param name the library's name, from {@code cargo metadata}
     * @param abis the processor types built
     */
    record LibrarySet(File folder, String name, List<String> abis) {}

    /**
     * The NDK tools the check runs.
     *
     * @param nm {@code llvm-nm}, for the entry point
     * @param readelf {@code llvm-readelf}, for the {@code LOAD} segments' alignment
     */
    record NdkTools(File nm, File readelf) {}

    /**
     * One failure per library that is missing, lacks the entry point, or is not aligned for 16 KB
     * memory pages, and one per protection whose marker and {@code security.off.*} key disagree.
     *
     * @param manifest the app's manifest, named in each message
     * @param libraries the libraries to check
     * @param tools the NDK's {@code llvm-nm} and {@code llvm-readelf}
     * @param acknowledged the manifest's {@code security.off.*} keys
     * @param failures where a failed tool's output is kept
     * @return the messages, empty when every library passes
     */
    static List<String> libraryProblems(
            File manifest,
            LibrarySet libraries,
            NdkTools tools,
            Set<String> acknowledged,
            FailureOutput failures) {
        List<String> problems = new ArrayList<>();
        Blame blame = new Blame(manifest, AppManifest.RUST_CRATE);
        for (String abi : libraries.abis()) {
            File library = libraryFile(libraries, abi);
            String shown = FailureMessage.printable(library.getPath());
            if (!library.isFile()) {
                problems.add(
                        FailureMessage.of(
                                manifest, AppManifest.RUST_CRATE, shown + " was not built"));
                continue;
            }
            String symbols =
                    toolOutput(
                            blame,
                            tools.nm(),
                            List.of("-D", "--defined-only"),
                            library,
                            TOOL_LIMITS,
                            failures);
            if (!exportsEntryPoint(symbols)) {
                problems.add(
                        FailureMessage.of(
                                manifest,
                                AppManifest.RUST_CRATE,
                                shown
                                        + " exports no "
                                        + ENTRY_POINT
                                        + ": the crate does not use"
                                        + " framebind_android::app!"));
            }
            problems.addAll(SecurityOptOut.problems(manifest, shown, symbols, acknowledged));
            String headers =
                    toolOutput(
                            blame, tools.readelf(), List.of("-lW"), library, TOOL_LIMITS, failures);
            if (!alignedFor16KbPages(headers)) {
                problems.add(
                        FailureMessage.of(
                                manifest,
                                AppManifest.RUST_CRATE,
                                shown
                                        + " is not aligned for 16 KB memory pages: llvm-readelf -lW"
                                        + " shows no LOAD segment, or one aligned to less than"
                                        + " 0x4000; link it with -Wl,-z,max-page-size=16384"));
            }
        }
        problems.addAll(filesBesideTheLibraries(manifest, libraries));
        return problems;
    }

    /**
     * One failure per file in the Cargo build's output folder other than
     * {@code <abi>/lib<name>.so} for a requested ABI. {@code cargo ndk -o} copies the crate's
     * {@code cdylib} only; it adds {@code libc++_shared.so} only when asked to with
     * {@code --link-libcxx-shared}, which the plugin never passes, so no other file is allowed.
     */
    private static List<String> filesBesideTheLibraries(
            File manifest, LibrarySet libraries) {
        List<String> problems = new ArrayList<>();
        if (!libraries.folder().isDirectory()) {
            return problems;
        }
        Set<Path> expected = new HashSet<>();
        for (String abi : libraries.abis()) {
            expected.add(libraryFile(libraries, abi).toPath());
        }
        String what =
                " is not lib<name>.so of the crate for a requested ABI; the Cargo build's output"
                        + " folder holds only those,"
                        + " so nothing the checks did not read is packaged";
        try (Stream<Path> files = Files.walk(libraries.folder().toPath())) {
            files.filter(path -> !Files.isDirectory(path, LinkOption.NOFOLLOW_LINKS))
                    .filter(path -> !expected.contains(path))
                    .sorted()
                    .forEach(
                            path ->
                                    problems.add(
                                            FailureMessage.of(
                                                    manifest,
                                                    AppManifest.RUST_CRATE,
                                                    FailureMessage.printable(path.toString())
                                                            + what)));
        } catch (IOException | UncheckedIOException e) {
            throw new GradleException(
                    FailureMessage.of(
                            manifest,
                            AppManifest.RUST_CRATE,
                            "the Cargo build's output folder cannot be listed"),
                    e);
        }
        return problems;
    }

    private static File libraryFile(LibrarySet libraries, String abi) {
        return new File(libraries.folder(), abi + "/lib" + libraries.name() + ".so");
    }

    /**
     * Whether {@code llvm-readelf -lW}'s program headers hold at least one {@code LOAD} segment
     * and every one is aligned to {@link #MIN_LOAD_ALIGNMENT} or more. It fails closed: an
     * alignment that is not a {@code 0x} hexadecimal number counts as too small.
     *
     * @param readelfOutput the output of {@code llvm-readelf -lW}
     * @return whether the library loads on phones with 16 KB memory pages
     */
    static boolean alignedFor16KbPages(String readelfOutput) {
        int loads = 0;
        for (String line : readelfOutput.split("\r\n|\r|\n")) {
            String[] fields = line.strip().split("\\s+");
            if (!fields[0].equals("LOAD")) {
                continue;
            }
            loads++;
            String align = fields[fields.length - 1];
            if (!align.matches("0x[0-9a-fA-F]{1,15}")
                    || Long.parseLong(align.substring(2), 16) < MIN_LOAD_ALIGNMENT) {
                return false;
            }
        }
        return loads > 0;
    }

    /**
     * Whether {@code llvm-nm}'s output lists the entry point as a whole symbol, the last field of
     * a line, of type {@code T} or {@code t}: code in the text section. A data symbol of that name
     * ({@code D}, {@code B}, {@code R}) is not a function the host can call.
     *
     * @param nmOutput the output of {@code llvm-nm -D --defined-only}
     * @return whether the entry point is defined
     */
    static boolean exportsEntryPoint(String nmOutput) {
        return exportsFunction(nmOutput, ENTRY_POINT);
    }

    /**
     * Whether {@code llvm-nm}'s output lists {@code name} as a whole symbol, the last field of a
     * line, of type {@code T} or {@code t}.
     *
     * @param nmOutput the output of {@code llvm-nm -D --defined-only}
     * @param name the function's symbol
     * @return whether the function is defined
     */
    static boolean exportsFunction(String nmOutput, String name) {
        for (String line : nmOutput.split("\r\n|\r|\n")) {
            String[] fields = line.strip().split("\\s+");
            if (fields.length >= 2
                    && fields[fields.length - 1].equals(name)
                    && (fields[fields.length - 2].equals("T")
                            || fields[fields.length - 2].equals("t"))) {
                return true;
            }
        }
        return false;
    }

    /**
     * The output of the NDK tool {@code tool} run as {@code <tool> <arguments> <library>}, read
     * while it runs within {@code limits} ({@link BoundedProcess}). A failure names the blamed
     * file and key; when the tool exits with an error, the message says where {@code failures}
     * keeps its output, and the first line of its error output, cut and escaped as
     * {@link CargoRun} does cargo's, is the cause (rule 76: no message repeats a tool's output).
     */
    static String toolOutput(
            Blame blame,
            File tool,
            List<String> arguments,
            File library,
            BoundedProcess.Limits limits,
            FailureOutput failures) {
        String name = tool.getName();
        String shown = FailureMessage.printable(library.getPath());
        List<String> command = new ArrayList<>();
        command.add(tool.getPath());
        command.addAll(arguments);
        command.add(library.getPath());
        Process process;
        try {
            process = new ProcessBuilder(command).start();
        } catch (IOException e) {
            throw blame.failure(name + " could not be run", e);
        }
        BoundedProcess.Result result;
        try {
            result = BoundedProcess.run(process, limits);
        } catch (IOException e) {
            // No test reaches this: reading a pipe the JVM opened fails only on a broken system;
            // BoundedProcessTest covers that run() then throws and kills the tool.
            throw blame.failure("the output of " + name + " could not be read", e);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw blame.failure(name + " was interrupted", e);
        }
        if (result.ending() == BoundedProcess.Ending.TIMED_OUT) {
            throw blame.failure(name + " did not finish reading " + shown, null);
        }
        if (result.ending() == BoundedProcess.Ending.OUTPUT_PAST_CAP) {
            throw blame.failure(
                    name + " printed more than " + limits.maxOutputBytes() + " bytes reading "
                            + shown,
                    null);
        }
        if (result.exitCode() != 0) {
            throw failures.failed(
                    blame.file(), blame.key(), name, name + " could not read " + shown, result);
        }
        try {
            return BoundedProcess.utf8(result.output());
        } catch (CharacterCodingException e) {
            throw blame.failure(name + " printed output that is not UTF-8 reading " + shown, e);
        }
    }

    /**
     * The file and key a tool's failure names.
     *
     * @param file the file at fault
     * @param key the key at fault
     */
    record Blame(File file, String key) {
        GradleException failure(String what, Exception cause) {
            return new GradleException(FailureMessage.of(file, key, what), cause);
        }
    }
}
