package dev.framebind.gradle;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.InvalidPathException;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.attribute.PosixFilePermission;
import java.time.Duration;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.inject.Inject;
import org.gradle.api.DefaultTask;
import org.gradle.api.GradleException;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.file.FileSystemOperations;
import org.gradle.api.file.RegularFileProperty;
import org.gradle.api.provider.ListProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Input;
import org.gradle.api.tasks.InputFile;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.Optional;
import org.gradle.api.tasks.OutputDirectory;
import org.gradle.api.tasks.PathSensitive;
import org.gradle.api.tasks.PathSensitivity;
import org.gradle.api.tasks.TaskAction;
import org.gradle.api.tasks.UntrackedTask;
import org.gradle.process.ExecOperations;
import org.gradle.process.ExecResult;

/**
 * {@code buildRustLibrary<Variant>}: builds the app's Rust library with {@code cargo ndk} for each
 * processor type of {@code framebind.abis}. A debuggable variant uses the profile {@code
 * android-dev}, any other {@code --release}. The build never changes {@code Cargo.lock} and never
 * downloads.
 *
 * <p>The Gradle properties {@code framebind.forgeWrapper} and {@code framebind.forgePlugin}, set
 * together, compile the arm64 code with the forge code generator in place of LLVM.
 */
@UntrackedTask(
        because =
                "Cargo decides what to rebuild; its inputs are the whole workspace and its"
                        + " dependencies")
public abstract class BuildRustLibraryTask extends DefaultTask {
    /** Optimised, with debug assertions. */
    static final String DEBUG_PROFILE = "android-dev";

    /**
     * The lowest Android API level an app runs on. cargo-ndk's default is 21, which lacks NDK
     * functions that the framework uses, such as {@code AImageDecoder}. The {@code minSdk} of the
     * host and {@code framebind-cli}'s {@code pins} module have the same value.
     */
    static final int MIN_SDK = 30;

    /**
     * A release build takes minutes. One that takes longer than this has hung, for example on
     * Cargo's lock.
     */
    static final Duration TIMEOUT = Duration.ofMinutes(60);

    /** Called by Gradle. */
    public BuildRustLibraryTask() {
        getTimeout().set(TIMEOUT);
    }

    /** {@return Gradle's process runner} */
    @Inject
    protected abstract ExecOperations getExecOperations();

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

    /**
     * {@return the list from {@code checkPluginList}} Read only so that the build runs after that
     * check.
     */
    @InputFile
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getPluginList();

    /** {@return the processor types to build} */
    @Input
    public abstract ListProperty<String> getAbis();

    /** {@return whether the variant is debuggable} */
    @Input
    public abstract Property<Boolean> getDebuggable();

    /** {@return the folder of the NDK that the module names} */
    @Internal
    public abstract DirectoryProperty getNdkDirectory();

    /** {@return the module's build file} Failures name it. */
    @Internal
    public abstract RegularFileProperty getBuildFile();

    /** {@return the absolute path of {@code scripts/forge-rustc.sh}, or absent} */
    @Input
    @Optional
    public abstract Property<String> getForgeWrapper();

    /** {@return the absolute path of forge's code generator, or absent} */
    @Input
    @Optional
    public abstract Property<String> getForgePlugin();

    /** {@return the folder for the libraries, {@code <abi>/lib<name>.so}} */
    @OutputDirectory
    public abstract DirectoryProperty getOutputDir();

    /** Builds the libraries. */
    @TaskAction
    public void build() {
        File file = getManifest().get().getAsFile();
        AppManifest manifest = AppManifest.read(file);
        File out = getOutputDir().get().getAsFile();
        // A library from another crate or processor type would otherwise be packaged.
        getFileSystemOperations().delete(spec -> spec.delete(out));
        TaskFiles.makeFolder(out, "outputDir");
        File cargo = Executables.cargo(file);
        Executables.cargoNdk(file, cargo);
        File ndk = getNdkDirectory().get().getAsFile();
        ForgeCodegen forge =
                getForgeWrapper().isPresent() || getForgePlugin().isPresent()
                        ? forgeCodegen(
                                getBuildFile().get().getAsFile(),
                                getForgeWrapper().getOrNull(),
                                getForgePlugin().getOrNull(),
                                manifest.getRustWorkspace(),
                                ndk)
                        : null;
        ExecResult result;
        try {
            result =
                    getExecOperations()
                            .exec(
                                    spec -> {
                                        spec.setExecutable(cargo.getPath());
                                        spec.setArgs(
                                                cargoArguments(
                                                        getAbis().get(),
                                                        getDebuggable().get(),
                                                        manifest.getRustCrate(),
                                                        out,
                                                        forge));
                                        spec.setWorkingDir(manifest.getRustWorkspace());
                                        applyEnvironment(
                                                spec.getEnvironment(),
                                                cargoEnvironment(
                                                        manifest.getEnv(),
                                                        ndk,
                                                        cargo,
                                                        System.getenv("PATH"),
                                                        forge),
                                                forge);
                                        spec.setIgnoreExitValue(true);
                                    });
        } catch (GradleException e) {
            throw new GradleException(
                    FailureMessage.of(
                            file, AppManifest.RUST_WORKSPACE, "cargo could not be started"),
                    e);
        }
        if (result.getExitValue() != 0) {
            throw new GradleException(
                    FailureMessage.of(
                            file,
                            AppManifest.RUST_CRATE,
                            "cargo ndk build failed with exit code "
                                    + result.getExitValue()
                                    + "; cargo's errors are above"));
        }
    }

    /** The arguments of {@code cargo} for an LLVM build. */
    static List<String> cargoArguments(
            List<String> abis, boolean debuggable, String crate, File out) {
        return cargoArguments(abis, debuggable, crate, out, null);
    }

    /**
     * The arguments of {@code cargo}. For forge, {@code --config} also names the NDK's clang for
     * the target, which assembles the code that forge writes for {@code asm!}. cargo-ndk names a
     * clang without the target, and on a Mac that one writes Mach-O files. Only {@code force}
     * replaces the variable that cargo-ndk sets.
     *
     * @param forge the forge settings, or null for LLVM
     */
    static List<String> cargoArguments(
            List<String> abis, boolean debuggable, String crate, File out, ForgeCodegen forge) {
        List<String> args = new ArrayList<>(List.of("ndk"));
        for (String abi : abis) {
            args.add("-t");
            args.add(abi);
        }
        args.addAll(List.of("--platform", Integer.toString(MIN_SDK)));
        args.addAll(List.of("-o", out.getPath(), "build", "-p", crate, "--locked", "--offline"));
        args.addAll(debuggable ? List.of("--profile", DEBUG_PROFILE) : List.of("--release"));
        if (forge != null) {
            String variable = "env.\"CC_" + FORGE_TRIPLE + "\"";
            args.addAll(
                    List.of(
                            "--config",
                            variable + ".value=" + tomlString(forge.clang().getPath()),
                            "--config",
                            variable + ".force=true"));
        }
        return args;
    }

    static final String FORGE_WRAPPER_PROPERTY = "framebind.forgeWrapper";

    static final String FORGE_PLUGIN_PROPERTY = "framebind.forgePlugin";

    /** The only target that forge compiles. */
    static final String FORGE_TRIPLE = "aarch64-linux-android";

    /**
     * The settings of a forge build, all absolute paths.
     *
     * @param wrapper the {@code RUSTC_WRAPPER}
     * @param plugin forge's code generator
     * @param targetDir a target folder of its own, so that forge and LLVM output never mix
     * @param clang the NDK's clang for the target
     */
    record ForgeCodegen(File wrapper, File plugin, File targetDir, File clang) {}

    /**
     * The forge settings, or null when neither property is set. Both paths have to be absolute and
     * name a regular file that belongs to the user or root and that nobody else can write. A
     * failure names the property and not its value.
     *
     * @throws GradleException when only one is set or a check fails
     */
    static ForgeCodegen forgeCodegen(
            File buildFile, String wrapper, String plugin, File workspace, File ndk) {
        if (wrapper == null && plugin == null) {
            return null;
        }
        if (wrapper == null || plugin == null) {
            String missing = wrapper == null ? FORGE_WRAPPER_PROPERTY : FORGE_PLUGIN_PROPERTY;
            String set = wrapper == null ? FORGE_PLUGIN_PROPERTY : FORGE_WRAPPER_PROPERTY;
            throw new GradleException(
                    FailureMessage.of(
                            buildFile,
                            missing,
                            "is not set while " + set + " is: set both or neither"));
        }
        File wrapperFile = forgeFile(buildFile, FORGE_WRAPPER_PROPERTY, wrapper);
        if (!wrapperFile.canExecute()) {
            throw forgeFailure(
                    buildFile, FORGE_WRAPPER_PROPERTY, "names a file that is not executable");
        }
        File pluginFile = forgeFile(buildFile, FORGE_PLUGIN_PROPERTY, plugin);
        File targetDir =
                workspace.toPath().resolve("target/forge").toAbsolutePath().normalize().toFile();
        File clang =
                Executables.ndkTool(
                        buildFile,
                        FORGE_WRAPPER_PROPERTY,
                        ndk,
                        FORGE_TRIPLE + MIN_SDK + "-clang",
                        "a forge build needs to assemble forge's assembly for arm64");
        return new ForgeCodegen(wrapperFile, pluginFile, targetDir, clang);
    }

    private static File forgeFile(File buildFile, String property, String value) {
        Path path;
        try {
            path = Path.of(value);
        } catch (InvalidPathException e) {
            // The exception's message quotes the value.
            throw forgeFailure(buildFile, property, "is not an absolute path");
        }
        if (value.isEmpty() || !path.isAbsolute()) {
            throw forgeFailure(buildFile, property, "is not an absolute path");
        }
        if (!Files.isRegularFile(path, LinkOption.NOFOLLOW_LINKS)) {
            throw forgeFailure(
                    buildFile,
                    property,
                    "names no regular file (a missing file, a folder or a symbolic link)");
        }
        String owner;
        Set<PosixFilePermission> permissions;
        try {
            owner = Files.getOwner(path, LinkOption.NOFOLLOW_LINKS).getName();
            permissions = Files.getPosixFilePermissions(path, LinkOption.NOFOLLOW_LINKS);
        } catch (IOException | UnsupportedOperationException e) {
            // Without the cause, whose message holds the path.
            throw forgeFailure(buildFile, property, "names a file whose owner cannot be read");
        }
        if (!ownedByUserOrRoot(owner, System.getProperty("user.name"))) {
            throw forgeFailure(buildFile, property, "names a file owned by another user");
        }
        if (permissions.contains(PosixFilePermission.GROUP_WRITE)
                || permissions.contains(PosixFilePermission.OTHERS_WRITE)) {
            throw forgeFailure(
                    buildFile, property, "names a file writable by its group or others");
        }
        return path.toFile();
    }

    static boolean ownedByUserOrRoot(String owner, String user) {
        return owner.equals(user) || owner.equals("root");
    }

    private static GradleException forgeFailure(File buildFile, String property, String what) {
        return new GradleException(FailureMessage.of(buildFile, property, what));
    }

    /** {@code text} as a TOML string. */
    static String tomlString(String text) {
        return "\"" + text.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }

    /**
     * The variables that the task sets. Those of forge come last, so that {@code app.env.*} cannot
     * replace them.
     *
     * @param manifestEnv the manifest's {@code app.env.*}
     * @param ndk the NDK's folder
     * @param cargo the absolute path of {@code cargo}
     * @param path the inherited {@code PATH}, or null
     * @param forge the forge settings, or null for LLVM
     */
    static Map<String, String> cargoEnvironment(
            Map<String, String> manifestEnv,
            File ndk,
            File cargo,
            String path,
            ForgeCodegen forge) {
        Map<String, String> environment = new LinkedHashMap<>(manifestEnv);
        if (forge != null) {
            environment.keySet().removeIf(BuildRustLibraryTask::isForgeKnob);
        }
        environment.put("CARGO_INCREMENTAL", "0");
        environment.put("ANDROID_NDK_HOME", ndk.getPath());
        environment.putAll(Executables.cargoEnvironment(cargo, path));
        if (forge != null) {
            Map<String, String> last = new LinkedHashMap<>();
            last.put("RUSTC_WRAPPER", forge.wrapper().getPath());
            last.put("FRAMEBIND_FORGE_PLUGIN", forge.plugin().getPath());
            last.put("CARGO_PROFILE_RELEASE_LTO", "false");
            last.put("CARGO_TARGET_DIR", forge.targetDir().getPath());
            environment.keySet().removeAll(last.keySet());
            environment.putAll(last);
        }
        return environment;
    }

    /** Removes the inherited variables that change what is built, then sets {@code variables}. */
    static void applyEnvironment(
            Map<String, Object> environment, Map<String, String> variables, ForgeCodegen forge) {
        Executables.removeInheritedBuildFlags(environment);
        if (forge != null) {
            environment.keySet().removeIf(BuildRustLibraryTask::isForgeKnob);
        }
        environment.putAll(variables);
    }

    /**
     * Whether forge reads the variable {@code name}. Each of them silently changes the code that
     * forge writes, so a forge build removes them all.
     */
    static boolean isForgeKnob(String name) {
        return name.startsWith("FORGE_") || name.startsWith("__FORGE_");
    }
}
