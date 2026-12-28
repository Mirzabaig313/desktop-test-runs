//! A healthy machine for each system. Every test breaks one part of it.

mod apple;
mod apple_fix;
mod fix;
mod hints;
mod linux;
mod platforms;
mod rows;
mod windows;

use std::path::{Path, PathBuf};

use super::checks::report;
use super::{Check, Level, Report, Row};
use crate::pins::{APPLE_TARGETS, FRAMEWORK_VERSION, NDK_VERSION};
use crate::system::fake::FakeSystem;
use crate::system::{Captured, Os};
use crate::tools::{batch_name, exe_name};

/// Must never appear in the report.
const SERIAL: &str = "emulator-5554";

pub(super) const XCODE_TOOLS: [&str; 4] = ["swiftc", "actool", "codesign", "lipo"];

pub(super) const APPLE_SDKS: [&str; 3] = ["iphoneos", "iphonesimulator", "macosx"];

pub(super) const IDENTITY_ARGUMENTS: [&str; 4] = ["find-identity", "-v", "-p", "codesigning"];

pub(super) const TARGET_LIST: [&str; 5] =
    ["target", "list", "--installed", "--toolchain", "1.101.0"];

pub(super) const XCODE_DEVELOPER: &str = "/Applications/Xcode.app/Contents/Developer";

const ANDROID_TARGETS_LINES: &str = "aarch64-linux-android\nx86_64-linux-android";

pub(super) const IDENTITIES: &str = "  1) 0A1B2C3D4E5F60718293A4B5C6D7E8F901234567 \
\"Apple Development: Jane Doe (TEAM123456)\"\n  2) FEDCBA9876543210FEDCBA9876543210FEDCBA98 \
\"Developer ID Application: Doe Software Ltd (TEAM123456)\"\n     2 valid identities found\n";

pub(super) const RUNTIMES: &str = "== Runtimes ==\niOS 26.1 (26.1 - 23B80) - \
com.apple.CoreSimulator.SimRuntime.iOS-26-1\n";

pub(super) const LINUX_SONAMES: [&str; 4] = [
    "libwayland-client.so.0",
    "libxkbcommon.so.0",
    "libfontconfig.so.1",
    "libvulkan.so.1",
];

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

pub(super) struct Machine {
    pub(super) os: Os,
    pub(super) fake: FakeSystem,
    pub(super) cargo_bin: PathBuf,
    pub(super) tools_bin: PathBuf,
    pub(super) sdk: PathBuf,
}

impl Machine {
    /// Every row passes. Outside an app.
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
        machine.install_apple();
        machine.install_linux();
        machine.install_windows();
        machine
    }

    pub(super) fn tool(&self, folder: &Path, name: &str) -> PathBuf {
        folder.join(exe_name(self.os, name))
    }

    pub(super) fn cargo(&self) -> PathBuf {
        self.tool(&self.cargo_bin, "cargo")
    }

    pub(super) fn rustup(&self) -> PathBuf {
        self.tool(&self.cargo_bin, "rustup")
    }

    pub(super) fn rustc(&self) -> PathBuf {
        self.tool(&self.cargo_bin, "rustc")
    }

    pub(super) fn adb(&self) -> PathBuf {
        self.tool(&self.sdk.join("platform-tools"), "adb")
    }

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
            "stable-aarch64-apple-darwin (active, default)\n1.101.0-aarch64-apple-darwin\n",
            "",
        );
        self.answer(
            &rustup,
            &["target", "list", "--installed", "--toolchain", "1.101.0"],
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
                &["--head", "--fail", "--location", "--max-time", "10", &url],
                0,
                "HTTP/2 200\n",
                "",
            );
        }
    }

    /// The three files write their revision in different ways, as the real packages do.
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

    /// The outputs are written from the tools' documentation, not recorded.
    fn install_apple(&mut self) {
        if self.os != Os::MacOs {
            return;
        }
        self.fake.folder(Path::new(XCODE_DEVELOPER));
        let select = self.apple_tool("xcode-select");
        let build = self.apple_tool("xcodebuild");
        let xcrun = self.apple_tool("xcrun");
        let security = self.apple_tool("security");
        self.answer(&select, &["-p"], 0, &format!("{XCODE_DEVELOPER}\n"), "");
        self.answer(
            &build,
            &["-version"],
            0,
            "Xcode 26.1\nBuild version 17B55\n",
            "",
        );
        for tool in XCODE_TOOLS {
            let path = format!("{XCODE_DEVELOPER}/usr/bin/{tool}\n");
            self.answer(&xcrun, &["--find", tool], 0, &path, "");
        }
        for sdk in APPLE_SDKS {
            let path = format!("{XCODE_DEVELOPER}/SDKs/{sdk}.sdk\n");
            self.answer(&xcrun, &["--sdk", sdk, "--show-sdk-path"], 0, &path, "");
        }
        self.answer(&security, &IDENTITY_ARGUMENTS, 0, IDENTITIES, "");
        self.answer(&xcrun, &["simctl", "list", "runtimes"], 0, RUNTIMES, "");
        let rustup = self.rustup();
        let installed = format!("{ANDROID_TARGETS_LINES}\n{}\n", APPLE_TARGETS.join("\n"));
        self.answer(&rustup, &TARGET_LIST, 0, &installed, "");
    }

    /// `ldconfig -p` also lists a 32-bit library of the same name.
    fn install_linux(&mut self) {
        if self.os != Os::Linux {
            return;
        }
        let rustc = self.rustc();
        let ldconfig = PathBuf::from("/sbin/ldconfig");
        let fonts = PathBuf::from("/usr/bin/fc-list");
        for tool in [&rustc, &ldconfig, &fonts, &PathBuf::from("/usr/bin/cc")] {
            self.fake.executable(tool);
        }
        self.fake
            .variable("WAYLAND_DISPLAY", "wayland-0")
            .variable("XDG_RUNTIME_DIR", "/run/user/1000")
            .variable("XDG_CURRENT_DESKTOP", "ubuntu:GNOME")
            .file(Path::new("/run/user/1000/wayland-0"), b"")
            .file(Path::new("/dev/dri/renderD128"), b"");
        for driver in ["intel_icd.json", "radeon_icd.json", "lvp_icd.json"] {
            let file = Path::new("/usr/share/vulkan/icd.d").join(driver);
            self.fake.file(&file, b"{}");
        }
        self.answer(
            &rustc,
            &["-vV"],
            0,
            "rustc 1.101.0 (stub)\nbinary: rustc\nhost: x86_64-unknown-linux-gnu\n",
            "",
        );
        let libraries: String = LINUX_SONAMES
            .iter()
            .flat_map(|name| {
                [("libc6,x86-64", "x86_64"), ("libc6", "i386")].map(|(flags, folder)| {
                    format!("\t{name} ({flags}) => /lib/{folder}-linux-gnu/{name}\n")
                })
            })
            .collect();
        self.answer(&ldconfig, &["-p"], 0, &libraries, "");
        self.answer(
            &fonts,
            &[],
            0,
            "/f/a.ttf: A:style=Regular\n/f/b.ttf: B:style=Bold\n/f/c.ttf: C:style=Regular\n",
            "",
        );
    }

    /// The lines of `reg.exe` and `vswhere.exe` were not recorded on a Windows machine.
    fn install_windows(&mut self) {
        if self.os != Os::Windows {
            return;
        }
        let rustc = self.rustc();
        let rustup = self.rustup();
        self.fake
            .executable(&rustc)
            .variable("SystemRoot", r"C:\Windows")
            .variable("ProgramFiles(x86)", windows::PROGRAM_FILES);
        self.answer(
            &rustc,
            &["-vV"],
            0,
            "rustc 1.101.0 (stub)\r\nbinary: rustc\r\nhost: x86_64-pc-windows-msvc\r\n",
            "",
        );
        let installed = format!("{ANDROID_TARGETS_LINES}\nx86_64-pc-windows-msvc\n");
        self.answer(&rustup, &TARGET_LIST, 0, &installed, "");
        for name in ["reg.exe", "tar.exe", "d3d11.dll", "vulkan-1.dll"] {
            self.fake.executable(&windows::system32(name));
        }
        self.fake
            .executable(&windows::vswhere())
            .folder(Path::new(windows::VISUAL_STUDIO));
        windows::build_tools_answer(self, windows::X64_TOOLS, windows::VISUAL_STUDIO);
        for version in ["10.0.19041.0", "10.0.26100.0"] {
            for processor in ["x64", "arm64"] {
                windows::add_sdk(self, version, processor);
            }
        }
        windows::healthy_registry(self);
    }

    pub(super) fn apple_tool(&mut self, name: &str) -> PathBuf {
        let program = self.tool(&self.tools_bin.clone(), name);
        self.fake.executable(&program);
        program
    }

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

    /// The paths have Unix form on every system, since the fake looks for parent folders.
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
                b"[toolchain]\nchannel = \"1.101.0\"\ntargets = [\"aarch64-linux-android\"]\n",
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

    pub(super) fn add_apple_file(&mut self, apple: &str) {
        let settings = format!(
            "apple.platforms = {apple}\napple.id = com.example.hello\napple.name = Hello\n\
             apple.team =\napple.crate = hello-apple\n"
        );
        self.fake.file(
            Path::new("/work/hello/framebind-apple.properties"),
            settings.as_bytes(),
        );
    }

    pub(super) fn add_desktop_file(&mut self, platforms: &str) {
        let settings = format!(
            "desktop.platforms = {platforms}\ndesktop.crate = hello-desktop\n\
             desktop.title = Hello\ndesktop.id = com.example.hello\n"
        );
        self.fake.file(
            Path::new("/work/hello/framebind-desktop.properties"),
            settings.as_bytes(),
        );
    }

    pub(super) fn report(&self, offline: bool) -> Report {
        report(&self.fake, false, offline).expect("the report is made")
    }
}

impl Report {
    pub(super) fn row(&self, check: Check) -> &Row {
        self.rows
            .iter()
            .find(|row| row.check == check)
            .unwrap_or_else(|| panic!("no {check:?} row in {}", self.render()))
    }
}

pub(super) fn assert_fails_with(row: &Row, fix: &str) {
    assert_eq!(row.level, Level::Fail, "{row:?}");
    assert_eq!(row.fix.as_deref(), Some(fix), "{row:?}");
}

#[test]
fn a_healthy_machine_passes_every_row() {
    for os in Os::ALL {
        let report = Machine::healthy(os).report(false);
        for row in &report.rows {
            let elsewhere = (row.check.is_apple() && os != Os::MacOs)
                || (row.check.is_linux() && os != Os::Linux)
                || (row.check.is_windows() && os != Os::Windows);
            let wanted = if elsewhere {
                Level::NotApplicable
            } else {
                Level::Ok
            };
            assert_eq!(row.level, wanted, "{os:?}: {}", report.render());
            assert_eq!(row.fix, None, "{os:?}");
        }
        assert!(report.verdict().is_ok(), "{os:?}");
    }
}
