package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.file.Path;
import java.util.List;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/** Finding {@code cargo} in a {@code PATH} and a home folder, as the Gradle daemon sees them. */
public class ExecutablesTest {
    /** Fake folders holding fake executables. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final File MANIFEST = new File("/ws/app/framebind-app.properties");

    @Test
    public void cargoOnThePathIsFoundFirst() throws IOException {
        File bin = executable("bin/cargo");
        executable("home/.cargo/bin/cargo");
        File home = new File(folder.getRoot(), "home");
        String path =
                new File(folder.getRoot(), "empty").getPath()
                        + File.pathSeparator
                        + bin.getParent();
        assertEquals(bin.getAbsoluteFile(), Executables.cargo(MANIFEST, path, home));
    }

    @Test
    public void cargoInTheHomeFolderIsTheFallback() throws IOException {
        File inHome = executable("home/.cargo/bin/cargo");
        assertEquals(
                inHome.getAbsoluteFile(),
                Executables.cargo(
                        MANIFEST,
                        folder.newFolder("bin").getPath(),
                        new File(folder.getRoot(), "home")));
    }

    @Test
    public void aFileThatCannotRunIsSkipped() throws IOException {
        File notExecutable = new File(folder.newFolder("bin"), "cargo");
        assertTrue(notExecutable.createNewFile());
        File inHome = executable("home/.cargo/bin/cargo");
        assertEquals(
                inHome.getAbsoluteFile(),
                Executables.cargo(
                        MANIFEST, notExecutable.getParent(), new File(folder.getRoot(), "home")));
    }

    @Test
    public void cargoMissing() throws IOException {
        String path = folder.newFolder("bin").getPath();
        File home = folder.newFolder("home");
        GradleException failure =
                assertThrows(GradleException.class, () -> Executables.cargo(MANIFEST, path, home));
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.workspace: cargo not"
                        + " found in the Gradle daemon's PATH or in ~/.cargo/bin; run ./gradlew"
                        + " --stop, then build again from a shell where cargo runs",
                failure.getMessage());
    }

    @Test
    public void aRelativePathEntryIsSkipped() throws IOException {
        // A relative entry resolves against the daemon's working folder, where a committed
        // `cargo` could sit; the entry here reaches a real one from the test's working folder.
        File bin = executable("bin/cargo").getParentFile();
        Path workingFolder = Path.of(System.getProperty("user.dir")).toAbsolutePath();
        String relative = workingFolder.relativize(bin.toPath().toAbsolutePath()).toString();
        assertTrue(new File(relative, "cargo").isFile());
        File home = folder.newFolder("home");
        assertThrows(GradleException.class, () -> Executables.cargo(MANIFEST, relative, home));
    }

    @Test
    public void theChildPathKeepsOnlyAbsoluteEntries() {
        String path = String.join(File.pathSeparator, "/usr/bin", "", "relative", "./bin", "/opt");
        assertEquals(
                String.join(File.pathSeparator, "/x/bin", "/usr/bin", "/opt"),
                Executables.cargoEnvironment(new File("/x/bin/cargo"), path).get("PATH"));
        assertEquals(
                "/x/bin", Executables.cargoEnvironment(new File("/x/bin/cargo"), null).get("PATH"));
    }

    @Test
    public void inheritedBuildFlagsAreNamedForRemoval() {
        for (String name :
                List.of(
                        "RUSTFLAGS",
                        "RUSTDOCFLAGS",
                        "CARGO_ENCODED_RUSTFLAGS",
                        "RUSTC_WRAPPER",
                        "RUSTC_WORKSPACE_WRAPPER",
                        "CARGO_BUILD_RUSTFLAGS",
                        "CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS",
                        "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER",
                        "CARGO_NDK_LINK_LIBCXX_SHARED",
                        "CARGO_NDK_PLATFORM",
                        "LIBRARY_PATH",
                        "CPATH",
                        "C_INCLUDE_PATH",
                        "CPLUS_INCLUDE_PATH",
                        "PKG_CONFIG",
                        "PKG_CONFIG_PATH",
                        "PKG_CONFIG_LIBDIR",
                        "PKG_CONFIG_SYSROOT_DIR",
                        "PKG_CONFIG_ALLOW_CROSS",
                        "BASH_ENV",
                        "OPENSSL_DIR",
                        "OPENSSL_LIB_DIR",
                        "OPENSSL_STATIC",
                        "PKG_CONFIG_PATH_x86_64-linux-android",
                        "PKG_CONFIG_PATH_x86_64_linux_android",
                        "TARGET_PKG_CONFIG",
                        "TARGET_PKG_CONFIG_PATH",
                        "TARGET_PKG_CONFIG_SYSROOT_DIR",
                        "HOST_PKG_CONFIG",
                        "HOST_PKG_CONFIG_PATH")) {
            assertTrue(name, Executables.isInheritedBuildFlag(name));
        }
        for (String name :
                List.of("PATH", "HOME", "CARGO_HOME", "CARGO_TARGET_DIR", "RUSTUP_HOME",
                        "PKG_CONFIGURATION", "OPENSSL", "LIBRARY_PATHS", "TARGET_CC",
                        "HOST_CFLAGS", "TARGET_PKG")) {
            assertFalse(name, Executables.isInheritedBuildFlag(name));
        }
    }

    @Test
    public void cargoNdkBesideCargoIsFound() throws IOException {
        File cargo = executable("bin/cargo");
        File cargoNdk = executable("bin/cargo-ndk");
        assertEquals(cargoNdk.getAbsoluteFile(), Executables.cargoNdk(MANIFEST, cargo));
    }

    @Test
    public void cargoNdkMissingBesideCargoFails() throws IOException {
        File cargo = executable("bin/cargo");
        executable("elsewhere/cargo-ndk");
        GradleException failure =
                assertThrows(GradleException.class, () -> Executables.cargoNdk(MANIFEST, cargo));
        assertEquals(
                "framebind-app: /ws/app/framebind-app.properties: app.rust.workspace: cargo-ndk"
                        + " not found in the folder of cargo, where the Cargo build runs it from;"
                        + " install it there (cargo install cargo-ndk --locked --version 4.1.2)",
                failure.getMessage());
    }

    @Test
    public void noPathAndNoHomeIsMissingToo() {
        assertThrows(GradleException.class, () -> Executables.cargo(MANIFEST, null, null));
    }

    private File executable(String path) throws IOException {
        File file = new File(folder.getRoot(), path);
        assertTrue(file.getParentFile().mkdirs() || file.getParentFile().isDirectory());
        assertTrue(file.createNewFile());
        assertTrue(file.setExecutable(true));
        return file;
    }
}
