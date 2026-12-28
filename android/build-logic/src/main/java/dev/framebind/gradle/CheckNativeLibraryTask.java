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
 * {@code checkNativeLibrary<Variant>}: checks the library that {@code buildRustLibrary<Variant>}
 * built. It has to
 * - export the host's entry point, without which it loads and then fails at its first call;
 * - be aligned for phones with 16 KB memory pages;
 * - agree with the manifest about every protection that is turned off ({@link SecurityOptOut}).
 *
 * <p>Its output is an empty folder that belongs to the variant's jniLibs, so that every task that
 * packages the libraries runs after it.
 */
@UntrackedTask(
        because =
                "It reads cargo metadata and the library the untracked Cargo task builds on every"
                        + " run")
public abstract class CheckNativeLibraryTask extends DefaultTask
        implements FailureOutput.Keeper {
    /** The function that {@code framebind_android::app!} exports. */
    static final String ENTRY_POINT = "Java_dev_framebind_host_RustBridge_nativeCreate";

    static final Duration TOOL_TIMEOUT = Duration.ofSeconds(300);

    static final BoundedProcess.Limits TOOL_LIMITS =
            new BoundedProcess.Limits(
                    TOOL_TIMEOUT, CargoRun.MAX_OUTPUT_BYTES, BoundedProcess.MAX_ERROR_BYTES);

    /** 16 KB. Google Play requires it. */
    static final long MIN_LOAD_ALIGNMENT = 0x4000;

    /** Called by Gradle. */
    public CheckNativeLibraryTask() {}

    /** {@return Gradle's file operations} */
    @Inject
    protected abstract FileSystemOperations getFileSystemOperations();

    /**
     * {@return the app's manifest} Failures name its path, so the absolute path is part of the
     * input.
     */
    @InputFile
    @PathSensitive(PathSensitivity.ABSOLUTE)
    public abstract RegularFileProperty getManifest();

    /** {@return the folder with the built libraries, {@code <abi>/lib<name>.so}} */
    @InputDirectory
    @PathSensitive(PathSensitivity.RELATIVE)
    public abstract DirectoryProperty getLibraries();

    /** {@return the processor types that were built} */
    @Input
    public abstract ListProperty<String> getAbis();

    /** {@return the folder of the NDK that the module names} */
    @Internal
    public abstract DirectoryProperty getNdkDirectory();

    /** {@return the module's build file} Failures name it. */
    @Internal
    public abstract RegularFileProperty getBuildFile();

    /** {@return an empty folder, part of the variant's jniLibs} */
    @OutputDirectory
    public abstract DirectoryProperty getGate();

    /** Checks the library of each processor type. */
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

    /** The libraries {@code <folder>/<abi>/lib<name>.so}. */
    record LibrarySet(File folder, String name, List<String> abis) {}

    record NdkTools(File nm, File readelf) {}

    /**
     * One message for each problem, empty when every library passes.
     *
     * @param manifest the app's manifest, named in each message
     * @param libraries the libraries to check
     * @param tools the tools to check them with
     * @param acknowledged the manifest's {@code security.off.*} keys
     * @param failures where a failed tool's output is kept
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

    /** Nothing but the checked libraries may be in the folder, since all of it is packaged. */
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
     * Whether every {@code LOAD} segment has an alignment of {@link #MIN_LOAD_ALIGNMENT} or more.
     * False when there is none, or when an alignment cannot be read.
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

    static boolean exportsEntryPoint(String nmOutput) {
        return exportsFunction(nmOutput, ENTRY_POINT);
    }

    /**
     * Whether {@code llvm-nm} lists {@code name} as a function (type {@code T} or {@code t}). Data
     * of that name cannot be called.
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
     * What {@code <tool> <arguments> <library>} prints. A failure names the file and key of {@code
     * blame} and does not quote the tool. {@code failures} keeps the output.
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

    /** The file and key that a tool's failure names. */
    record Blame(File file, String key) {
        GradleException failure(String what, Exception cause) {
            return new GradleException(FailureMessage.of(file, key, what), cause);
        }
    }
}
