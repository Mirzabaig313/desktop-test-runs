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
 * {@code buildRustLibrary<Variant>}: builds the app's Rust library with
 * {@code cargo ndk} into {@code build/jniLibs/<variant>/<abi>/}, one {@code -t} per processor type
 * of {@code framebind.abis}, after {@code checkPluginList}. A debuggable variant builds with the
 * {@code android-dev} profile, any other with {@code --release}. Cargo runs with
 * {@code --locked --offline}: the build never rewrites {@code Cargo.lock} and never downloads
 * ({@code scripts/build-android.sh} runs {@code cargo fetch --locked} first). Its environment holds
 * every {@code app.env.<NAME>}, then {@code CARGO_INCREMENTAL=0}, {@code ANDROID_NDK_HOME} (the NDK
 * of the module's {@code ndkVersion}), a {@code PATH} with {@code cargo}'s folder first, so
 * {@code cargo-ndk} beside it is found, and {@code RUSTUP_AUTO_INSTALL=0}
 * ({@link Executables#cargoEnvironment}); the inherited variables that change how rustc builds and
 * links are removed first ({@link Executables#isInheritedBuildFlag}). It fails when
 * {@code cargo-ndk} is not beside {@code cargo}, and Gradle stops it after {@link #TIMEOUT}.
 * Cargo's own output is passed through to the build's output.
 *
 * <p>With the Gradle properties {@code framebind.forgeWrapper} and {@code framebind.forgePlugin}
 * (both or neither; absent for every app unless its build passes them), the build runs on forge
 * ({@link #forgeCodegen}): the wrapper's variables are set last, every forge knob
 * ({@link #isForgeKnob}), inherited or from {@code app.env.*}, is removed, and two {@code --config}
 * arguments name the NDK's clang as forge's assembler
 * ({@link #cargoArguments(List, boolean, String, File, ForgeCodegen)}). Without them,
 * the arguments and the environment are the ones described above.
 */
@UntrackedTask(
        because =
                "Cargo decides what to rebuild; its inputs are the whole workspace and its"
                        + " dependencies")
public abstract class BuildRustLibraryTask extends DefaultTask {
    /** The Cargo profile of a debuggable variant: optimised, with debug assertions. */
    static final String DEBUG_PROFILE = "android-dev";

    /**
     * The lowest Android API level an app runs on, which the library links against
     * ({@code cargo ndk --platform}): {@code minSdk} in {@code android/host/build.gradle.kts} and
     * {@code android/gallery/build.gradle.kts}, and {@code MIN_SDK} in {@code framebind-cli}'s
     * {@code pins} module. cargo-ndk's own default is 21, whose link stubs lack the NDK functions
     * added in API 22 to 30 ({@code AImageDecoder} among them).
     */
    static final int MIN_SDK = 30;

    /**
     * How long the Cargo build may take: a full release build of the framework and its
     * dependencies takes minutes, and a run that waits on Cargo's lock for longer than this has
     * hung. It is the task's Gradle timeout: past it Gradle fails the task.
     */
    static final Duration TIMEOUT = Duration.ofMinutes(60);

    /** Creates the task; Gradle instantiates it. */
    public BuildRustLibraryTask() {
        getTimeout().set(TIMEOUT);
    }

    /**
     * Runs {@code cargo}.
     *
     * @return Gradle's process runner
     */
    @Inject
    protected abstract ExecOperations getExecOperations();

    /**
     * Empties the output folder.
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
     * {@code checkPluginList}'s list, read only so the build runs after that check passes.
     *
     * @return the list's file
     */
    @InputFile
    @PathSensitive(PathSensitivity.NONE)
    public abstract RegularFileProperty getPluginList();

    /**
     * The processor types to build, from {@code framebind.abis}.
     *
     * @return the ABIs
     */
    @Input
    public abstract ListProperty<String> getAbis();

    /**
     * Whether the variant is debuggable, which picks the Cargo profile.
     *
     * @return the setting
     */
    @Input
    public abstract Property<Boolean> getDebuggable();

    /**
     * The NDK of the module's {@code ndkVersion}, from AGP.
     *
     * @return the NDK's folder
     */
    @Internal
    public abstract DirectoryProperty getNdkDirectory();

    /**
     * The module's build file, named by a failure of the forge properties.
     *
     * @return the build file
     */
    @Internal
    public abstract RegularFileProperty getBuildFile();

    /**
     * {@code framebind.forgeWrapper}: the absolute path of {@code scripts/forge-rustc.sh}, or
     * absent (every app's default).
     *
     * @return the property's value
     */
    @Input
    @Optional
    public abstract Property<String> getForgeWrapper();

    /**
     * {@code framebind.forgePlugin}: the absolute path of forge's codegen plugin, or absent.
     *
     * @return the property's value
     */
    @Input
    @Optional
    public abstract Property<String> getForgePlugin();

    /**
     * The libraries, {@code <abi>/lib<name>.so}; emptied before each build.
     *
     * @return the folder
     */
    @OutputDirectory
    public abstract DirectoryProperty getOutputDir();

    /** Empties the output folder and runs {@code cargo ndk ... build}. */
    @TaskAction
    public void build() {
        File file = getManifest().get().getAsFile();
        AppManifest manifest = AppManifest.read(file);
        File out = getOutputDir().get().getAsFile();
        // A library a build of another crate or ABI left here would be packaged.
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

    /**
     * The arguments of {@code cargo}: {@code ndk -t <abi>... --platform <MIN_SDK> -o <out> build -p
     * <crate> --locked --offline} and the profile.
     *
     * @param abis the processor types
     * @param debuggable whether the variant is debuggable
     * @param crate {@code app.rust.crate}
     * @param out the output folder
     * @return the arguments
     */
    static List<String> cargoArguments(
            List<String> abis, boolean debuggable, String crate, File out) {
        return cargoArguments(abis, debuggable, crate, out, null);
    }

    /**
     * {@link #cargoArguments(List, boolean, String, File)}, and with {@code forge} two
     * {@code --config} arguments after them that set {@code CC_aarch64-linux-android} to the NDK's
     * {@code aarch64-linux-android<MIN_SDK>-clang} for every rustc call. forge assembles the
     * assembly it writes for {@code asm!} (zeroize's barrier among them) with the C compiler that
     * variable names, and cargo-ndk sets it to the NDK's {@code clang} with the target only in
     * {@code CFLAGS_}, which forge does not read: that clang writes Mach-O on a Mac. cargo-ndk
     * sets the variable in cargo's environment, so only cargo's own {@code [env]} with
     * {@code force} replaces it.
     *
     * @param abis the processor types
     * @param debuggable whether the variant is debuggable
     * @param crate {@code app.rust.crate}
     * @param out the output folder
     * @param forge the forge build's settings, or null for an LLVM build
     * @return the arguments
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

    /** The Gradle property that names the forge build's rustc wrapper. */
    static final String FORGE_WRAPPER_PROPERTY = "framebind.forgeWrapper";

    /** The Gradle property that names forge's codegen plugin. */
    static final String FORGE_PLUGIN_PROPERTY = "framebind.forgePlugin";

    /** The one Android target whose units the wrapper compiles with forge. */
    static final String FORGE_TRIPLE = "aarch64-linux-android";

    /**
     * A forge build's settings, all absolute: the wrapper ({@code RUSTC_WRAPPER}), the plugin
     * ({@code FRAMEBIND_FORGE_PLUGIN}), its own target folder ({@code <workspace>/target/forge},
     * so no forge unit shares a folder with an LLVM one) and the NDK's clang for the target.
     *
     * @param wrapper the rustc wrapper
     * @param plugin the codegen plugin
     * @param targetDir the forge target folder
     * @param clang the NDK's {@code aarch64-linux-android<MIN_SDK>-clang}
     */
    record ForgeCodegen(File wrapper, File plugin, File targetDir, File clang) {}

    /**
     * The forge settings from the two properties: null when neither is set, so the build is
     * today's. Each path must be absolute and name a regular file, not a symbolic link, owned by
     * the user or root and writable by neither its group nor others; the wrapper must be
     * executable. A failure names the property, never its value (the path).
     *
     * @param buildFile the module's build file, named in a failure
     * @param wrapper {@code framebind.forgeWrapper}'s value, or null
     * @param plugin {@code framebind.forgePlugin}'s value, or null
     * @param workspace the app's Cargo workspace
     * @param ndk the NDK's folder
     * @return the settings, or null
     * @throws GradleException when one is set without the other or a check fails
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

    /** {@code value} as a file that passes the ownership rule, or the failure. */
    private static File forgeFile(File buildFile, String property, String value) {
        Path path;
        try {
            path = Path.of(value);
        } catch (InvalidPathException e) {
            // Its message quotes the value; the failure names the property only.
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
            // No cause: an IOException's message holds the path, which --stacktrace would print.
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

    /**
     * Whether a file owned by {@code owner} may be run or loaded by {@code user}'s build: the
     * user's own or root's, as {@code forge-pin.sh} requires of the plugin.
     *
     * @param owner the file's owner
     * @param user the user the build runs as
     * @return whether the owner passes
     */
    static boolean ownedByUserOrRoot(String owner, String user) {
        return owner.equals(user) || owner.equals("root");
    }

    private static GradleException forgeFailure(File buildFile, String property, String what) {
        return new GradleException(FailureMessage.of(buildFile, property, what));
    }

    /**
     * {@code text} as a TOML basic string: in quotes, with each backslash and quote escaped.
     *
     * @param text the text, a path
     * @return the TOML string
     */
    static String tomlString(String text) {
        return "\"" + text.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }

    /**
     * The variables the task sets, in the order it sets them: every {@code app.env.<NAME>} but, with
     * {@code forge}, a forge knob ({@link #isForgeKnob}), then
     * {@code CARGO_INCREMENTAL=0}, {@code ANDROID_NDK_HOME}, {@link Executables#cargoEnvironment}'s
     * {@code PATH} and {@code RUSTUP_AUTO_INSTALL}, and with {@code forge}, last, so neither the
     * manifest nor the daemon's environment replaces them: {@code RUSTC_WRAPPER},
     * {@code FRAMEBIND_FORGE_PLUGIN}, {@code CARGO_PROFILE_RELEASE_LTO=false} (forge refuses
     * {@code -C lto} on a {@code cdylib}) and {@code CARGO_TARGET_DIR}, each in place of a value
     * the manifest gave the same name.
     *
     * @param manifestEnv the manifest's {@code app.env.*}
     * @param ndk the NDK's folder
     * @param cargo the absolute path of {@code cargo}
     * @param path the inherited {@code PATH}, or null
     * @param forge the forge build's settings, or null
     * @return the variables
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

    /**
     * Removes the inherited build flags ({@link Executables#removeInheritedBuildFlags}) and, in a
     * forge build, every inherited forge knob ({@link #isForgeKnob}); then sets {@code variables}.
     *
     * @param environment the run's environment, changed in place
     * @param variables {@link #cargoEnvironment}'s variables
     * @param forge the forge build's settings, or null
     */
    static void applyEnvironment(
            Map<String, Object> environment, Map<String, String> variables, ForgeCodegen forge) {
        Executables.removeInheritedBuildFlags(environment);
        if (forge != null) {
            environment.keySet().removeIf(BuildRustLibraryTask::isForgeKnob);
        }
        environment.putAll(variables);
    }

    /**
     * Whether forge reads {@code name} as a knob: {@code FORGE_*} ({@code FORGE_OPT},
     * {@code FORGE_LTO}, {@code FORGE_HOME}, {@code FORGE_DYLIB_LTO} among them) or
     * {@code __FORGE_*} (forge 0.2.1's {@code __FORGE_LLVM_CODEGEN=1} makes LLVM write the code).
     * Each changes the code a forge build writes with no error, so a forge build passes none.
     *
     * @param name a variable's name
     * @return whether it is a forge knob
     */
    static boolean isForgeKnob(String name) {
        return name.startsWith("FORGE_") || name.startsWith("__FORGE_");
    }
}
