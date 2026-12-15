//! `doctor`'s checks through the fake system: a healthy machine per OS, built once here, with
//! one part broken per test.

mod hints;
mod rows;

use std::path::{Path, PathBuf};

use super::checks::report;
use super::{Check, Level, Report, Row};
use crate::pins::{FRAMEWORK_VERSION, NDK_VERSION};
use crate::system::fake::FakeSystem;
use crate::system::{Captured, Os};
use crate::tools::{batch_name, exe_name};

/// The serial of the fake device; it never reaches the report.
const SERIAL: &str = "emulator-5554";

/// The three registry URLs, at the tool's version.
fn registry_urls() -> [String; 3] {
    let v = FRAMEWORK_VERSION;
    [
        "https://index.crates.io/fr/am/framebind-core".to_owned(),
        format!("https://repo1.maven.org/maven2/dev/framebind/host/{v}/host-{v}.pom"),
        format!(
            "https://plugins.gradle.org/m2/dev/framebind/app/dev.framebind.app.gradle.plugin/\
             {v}/dev.framebind.app.gradle.plugin-{v}.pom"
        ),
    ]
}

/// The places of a healthy machine on one OS, in that OS's own form.
pub(super) struct Machine {
    pub(super) os: Os,
    pub(super) fake: FakeSystem,
    /// `<home>/.cargo/bin`, where cargo, cargo-ndk and rustup sit.
    pub(super) cargo_bin: PathBuf,
    /// The one absolute `PATH` folder, with java and curl.
    pub(super) tools_bin: PathBuf,
    pub(super) sdk: PathBuf,
}

impl Machine {
    /// A machine on `os` where every row passes, outside an app.
    pub(super) fn healthy(os: Os) -> Self {
        let (home, tools, sdk) = match os {
            Os::MacOs => (
                "/Users/me",
                "/usr/local/bin",
                "/Users/me/Library/Android/sdk",
            ),
            Os::Linux => ("/home/me", "/usr/bin", "/home/me/Android/Sdk"),
            Os::Windows => (
                r"C:\Users\me",
                r"C:\Tools\bin",
                r"C:\Users\me\AppData\Local\Android\Sdk",
            ),
        };
        let mut machine = Self {
            os,
            fake: FakeSystem::new(os),
            cargo_bin: Path::new(home).join(".cargo").join("bin"),
            tools_bin: PathBuf::from(tools),
            sdk: PathBuf::from(sdk),
        };
        machine
            .fake
            .variable("HOME", home)
            .variable("PATH", tools)
            .variable("ANDROID_HOME", sdk)
            .current_folder(if os == Os::Windows {
                r"C:\work"
            } else {
                "/work"
            });
        machine.install_rust();
        machine.install_tools();
        machine.install_sdk();
        machine.attach_device("arm64-v8a", "36");
        machine
    }

    /// The path of tool `name` in `folder`, with the OS's executable name.
    pub(super) fn tool(&self, folder: &Path, name: &str) -> PathBuf {
        folder.join(exe_name(self.os, name))
    }

    pub(super) fn cargo(&self) -> PathBuf {
        self.tool(&self.cargo_bin, "cargo")
    }

    pub(super) fn rustup(&self) -> PathBuf {
        self.tool(&self.cargo_bin, "rustup")
    }

    pub(super) fn adb(&self) -> PathBuf {
        self.tool(&self.sdk.join("platform-tools"), "adb")
    }

    /// Queues `output` (and `error`) with exit `code` for a run of `program` with `arguments`,
    /// replacing the healthy answer.
    pub(super) fn answer(
        &mut self,
        program: &Path,
        arguments: &[&str],
        code: i32,
        output: &str,
        error: &str,
    ) {
        let program = program.to_str().expect("a test path is UTF-8").to_owned();
        self.fake
            .replace_answer(&program, arguments, Captured::exited(code, output, error));
    }

    fn install_rust(&mut self) {
        for name in ["cargo", "cargo-ndk", "rustup"] {
            let path = self.tool(&self.cargo_bin, name);
            self.fake.executable(&path);
        }
        let rustup = self.rustup();
        let cargo = self.cargo();
        self.answer(
            &rustup,
            &["--version"],
            0,
            "rustup 1.29.3 (edbc831ce 2026-11-02)\n",
            "info: This is the version for the rustup toolchain manager\n",
        );
        self.answer(
            &rustup,
            &["toolchain", "list"],
            0,
            "stable-aarch64-apple-darwin (active, default)\n1.100.1-aarch64-apple-darwin\n",
            "",
        );
        self.answer(
            &rustup,
            &["target", "list", "--installed", "--toolchain", "1.100.1"],
            0,
            "aarch64-apple-darwin\naarch64-linux-android\nx86_64-linux-android\n",
            "",
        );
        self.answer(&cargo, &["ndk", "--version"], 0, "cargo-ndk 4.1.2\n", "");
    }

    fn install_tools(&mut self) {
        let java = self.tool(&self.tools_bin, "java");
        let curl = self.tool(&self.tools_bin, "curl");
        self.fake.executable(&java).executable(&curl);
        self.answer(
            &java,
            &["-version"],
            0,
            "",
            "openjdk version \"17.0.21.1\" 2026-11-17\nOpenJDK Runtime Environment\n",
        );
        for url in registry_urls() {
            self.answer(
                &curl,
                &["--head", "--fail", "--max-time", "10", &url],
                0,
                "HTTP/2 200\n",
                "",
            );
        }
    }

    /// The SDK of this Mac on 2026-12-11: the NDK's file has spaces around `=`, the
    /// build-tools' has none and a commented second revision, the platform's revision is 2.
    fn install_sdk(&mut self) {
        let sdk = self.sdk.clone();
        let adb = self.adb();
        self.fake
            .file(
                &sdk.join("platforms")
                    .join("android-36")
                    .join("source.properties"),
                b"Pkg.Desc=Android SDK Platform 36\nPkg.Revision=2\n",
            )
            .file(
                &sdk.join("build-tools")
                    .join("36.0.0")
                    .join("source.properties"),
                b"Pkg.Revision=36.0.0\n#Pkg.Revision=36.0.0 rc5\n",
            )
            .file(
                &sdk.join("platform-tools").join("source.properties"),
                b"Pkg.Revision=36.0.0\r\n",
            )
            .file(
                &sdk.join("ndk").join(NDK_VERSION).join("source.properties"),
                format!("Pkg.Desc = Android NDK\nPkg.Revision = {NDK_VERSION}\n").as_bytes(),
            )
            .file(&sdk.join("licenses").join("android-sdk-license"), b"\n")
            .executable(&adb)
            .executable(
                &sdk.join("cmdline-tools")
                    .join("latest")
                    .join("bin")
                    .join(batch_name(self.os, "sdkmanager")),
            );
    }

    /// One device in state `device` with `abi` and API level `api`.
    pub(super) fn attach_device(&mut self, abi: &str, api: &str) {
        let adb = self.adb();
        self.answer(
            &adb,
            &["devices"],
            0,
            &format!("List of devices attached\n{SERIAL}\tdevice\n\n"),
            "",
        );
        self.answer(
            &adb,
            &["-s", SERIAL, "shell", "getprop", "ro.product.cpu.abi"],
            0,
            &format!("{abi}\n"),
            "",
        );
        self.answer(
            &adb,
            &["-s", SERIAL, "shell", "getprop", "ro.build.version.sdk"],
            0,
            &format!("{api}\n"),
            "",
        );
    }

    /// Makes `/work/hello` an app of this tool's version, run from `crates/hello` in it. The
    /// paths are in Unix form on every OS, as the fake's parents are (`fake.rs`).
    pub(super) fn enter_app(&mut self) -> PathBuf {
        let app = PathBuf::from("/work/hello");
        let cargo = self.cargo();
        self.fake
            .current_folder("/work/hello/crates/hello")
            .file(
                &app.join("framebind-app.properties"),
                b"app.android.id = com.example.hello\napp.android.project = android\n\
                  app.android.module = :app\napp.rust.workspace = .\n",
            )
            .file(
                &app.join("rust-toolchain.toml"),
                b"[toolchain]\nchannel = \"1.100.1\"\ntargets = [\"aarch64-linux-android\"]\n",
            )
            .file(
                &app.join("android").join("build.gradle.kts"),
                format!(
                    "plugins {{\n    id(\"dev.framebind.app\") version \"{FRAMEWORK_VERSION}\" \
                     apply false\n}}\n"
                )
                .as_bytes(),
            )
            .executable(&app.join("android").join(batch_name(self.os, "gradlew")));
        self.answer(
            &cargo,
            &["pkgid", "--locked", "--offline", "framebind-android"],
            0,
            &format!(
                "registry+https://github.com/rust-lang/crates.io-index#framebind-android@\
                 {FRAMEWORK_VERSION}\n"
            ),
            "",
        );
        app
    }

    /// The report of this machine, with or without the registries.
    pub(super) fn report(&self, offline: bool) -> Report {
        report(&self.fake, false, offline).expect("the report is made")
    }
}

impl Report {
    /// The row of `check`; the test fails when there is none.
    pub(super) fn row(&self, check: Check) -> &Row {
        self.rows
            .iter()
            .find(|row| row.check == check)
            .unwrap_or_else(|| panic!("no {check:?} row in {}", self.render()))
    }
}

/// Asserts `row` fails with `fix` under it.
pub(super) fn assert_fails_with(row: &Row, fix: &str) {
    assert_eq!(row.level, Level::Fail, "{row:?}");
    assert_eq!(row.fix.as_deref(), Some(fix), "{row:?}");
}

#[test]
fn a_healthy_machine_passes_every_row() {
    for os in Os::ALL {
        let report = Machine::healthy(os).report(false);
        for row in &report.rows {
            assert_eq!(row.level, Level::Ok, "{os:?}: {}", report.render());
            assert_eq!(row.fix, None, "{os:?}");
        }
        assert!(report.verdict().is_ok(), "{os:?}");
    }
}
