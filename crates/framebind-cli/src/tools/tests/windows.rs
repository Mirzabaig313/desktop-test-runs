use std::cell::RefCell;
use std::path::{Path, PathBuf};

use crate::system::fake::FakeSystem;
use crate::system::{Captured, Os};
use crate::tools::windows::{
    Lookup, Processor, Registry, WindowsSdk, build_tools, signtool, system_file, windows_sdk,
};

const ROOT: &str = r"D:\Kits\10\";
const NO_REGISTRY: &str = "not checked: reg.exe cannot be run";

/// Read first, to see whether the registry can be read.
const BUILD: &str = "    CurrentBuildNumber    REG_SZ    26100\r\n";

fn machine() -> FakeSystem {
    let mut fake = FakeSystem::new(Os::Windows);
    fake.variable("SystemRoot", r"C:\Windows")
        .variable("ProgramFiles(x86)", r"C:\Program Files (x86)")
        .executable(&Path::new(r"C:\Windows").join("System32").join("reg.exe"));
    fake
}

fn printed(text: &str) -> Option<Captured> {
    Some(Captured::exited(0, text, ""))
}

fn failed() -> Option<Captured> {
    Some(Captured::exited(1, "", ""))
}

fn version_folder(root: &str, version: &str) -> PathBuf {
    Path::new(root).join("Lib").join(version)
}

fn library(root: &str, version: &str, processor: &str) -> PathBuf {
    version_folder(root, version)
        .join("um")
        .join(processor)
        .join("kernel32.lib")
}

fn runtime(root: &str, version: &str, processor: &str) -> PathBuf {
    version_folder(root, version)
        .join("ucrt")
        .join(processor)
        .join("libucrt.lib")
}

fn with_registry<T>(
    machine: &FakeSystem,
    answer: impl Fn(&[&str]) -> Option<Captured>,
    read: impl FnOnce(&Registry<'_>) -> T,
) -> T {
    let run = |_: &Path, words: &[&str]| {
        if words.contains(&"CurrentBuildNumber") {
            printed(BUILD)
        } else {
            answer(words)
        }
    };
    let registry = Registry::open(machine, &run);
    read(registry.as_ref().expect("the registry opens"))
}

fn sdk_in(
    machine: &FakeSystem,
    (root, runtime_root): (&str, &str),
    processor: Processor,
) -> Lookup<WindowsSdk> {
    let answer = |words: &[&str]| {
        let name = words[3];
        let folder = if name == "InstallationFolder" {
            root
        } else {
            runtime_root
        };
        printed(&format!("    {name}    REG_SZ    {folder}\r\n"))
    };
    with_registry(machine, answer, |registry| {
        windows_sdk(machine, registry, processor)
    })
}

fn found(sdk: &Lookup<WindowsSdk>) -> (u32, bool) {
    match sdk {
        Lookup::Found(sdk) => (sdk.build, sdk.links),
        other => panic!("{other:?}"),
    }
}

fn whole(machine: &mut FakeSystem, version: &str, processor: &str) {
    machine
        .file(&library(ROOT, version, processor), b"")
        .file(&runtime(ROOT, version, processor), b"");
}

#[test]
fn a_host_names_the_processor() {
    for (host, processor) in [
        ("x86_64-pc-windows-msvc", Some(Processor::X64)),
        ("x86_64-pc-windows-gnu", Some(Processor::X64)),
        ("aarch64-pc-windows-msvc", Some(Processor::Arm64)),
        ("i686-pc-windows-msvc", None),
        ("arm64ec-pc-windows-msvc", None),
        ("", None),
    ] {
        assert_eq!(Processor::of_host(host), processor, "{host}");
    }
    assert_eq!(Processor::X64.target(), "x86_64-pc-windows-msvc");
    assert_eq!(Processor::Arm64.target(), "aarch64-pc-windows-msvc");
}

#[test]
fn a_value_is_read_by_its_whole_name() {
    let machine = machine();
    for (line, found) in [
        ("    CurrentBuildNumber    REG_SZ    26100", Some(26100)),
        // The blanks between the columns are not documented.
        ("CurrentBuildNumber\tREG_SZ\t26100  ", Some(26100)),
        ("    CurrentBuildNumberOld    REG_SZ    26100", None),
        ("    CurrentBuildNumber    REG_SZ_X    26100", None),
        ("    CurrentBuildNumber    REG_SZ26100", None),
        ("    CurrentBuildNumberREG_SZ    26100", None),
        ("    CurrentBuildNumber    REG_DWORD    0x1", None),
        ("    CurrentBuildNumber    REG_SZ    ", None),
        ("    CurrentBuildNumber    REG_SZ    -1", None),
        ("", None),
    ] {
        let run = |_: &Path, _: &[&str]| printed(line);
        let build = Registry::open(&machine, &run).map(|registry| registry.windows_build());
        let refused = "not checked: reg.exe reads nothing here; a policy of this PC may forbid it";
        assert_eq!(build, found.ok_or(refused), "{line}");
    }
}

#[test]
fn a_program_that_cannot_start_is_unread() {
    let machine = machine();
    let run = |_: &Path, _: &[&str]| None;
    assert_eq!(Registry::open(&machine, &run).err(), Some(NO_REGISTRY));
    // `reg.exe` cannot start any more after the first query.
    let nothing = |_: &[&str]| None;
    with_registry(&machine, nothing, |registry| {
        assert_eq!(registry.long_paths(), Err(NO_REGISTRY));
        assert_eq!(registry.vulkan_drivers(), Err(NO_REGISTRY));
        let sdk = windows_sdk(&machine, registry, Processor::X64);
        assert_eq!(sdk, Lookup::Unread(NO_REGISTRY));
    });
}

#[test]
fn a_relative_system_root_names_no_file() {
    let mut machine = machine();
    for root in ["", r"Windows", r"\Windows"] {
        machine.variable("SystemRoot", root);
        let file = Path::new(root).join("System32").join("reg.exe");
        machine.executable(&file);
        assert_eq!(system_file(&machine, "reg.exe"), None, "{root}");
    }
}

#[test]
fn a_relative_program_files_is_unread() {
    let mut machine = machine();
    machine.variable("ProgramFiles(x86)", "Programs");
    let answer = build_tools(&machine, &|_, _| panic!("nothing runs"), Processor::X64);
    let why = "not checked: ProgramFiles(x86) names no folder";
    assert_eq!(answer, Lookup::Unread(why));
}

#[test]
fn a_driver_path_may_hold_blanks() {
    let machine = machine();
    let text = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Khronos\\Vulkan\\Drivers\r\n    \
                C:\\a b\\0x0 REG_DWORD x.json    REG_DWORD    0x0\r\n    \
                C:\\off.json    REG_DWORD    0x1\r\n    C:\\text.json    REG_SZ    0x0\r\n    \
                REG_DWORD    0x0\r\n\r\n";
    let answer = |words: &[&str]| match words.last() {
        Some(&"VulkanDriverName") => failed(),
        _ => printed(text),
    };
    let count = with_registry(&machine, answer, |registry| registry.vulkan_drivers());
    assert_eq!(count, Ok(1));
}

/// Some keys of a class are closed to the user. The lines before the failure count.
#[test]
fn a_failed_device_query_keeps_its_lines() {
    let machine = machine();
    let text = "\r\nHKEY_LOCAL_MACHINE\\Class\\0000\r\n    VulkanDriverName    REG_SZ    \
                C:\\a b\\x.json\r\n\r\nHKEY_LOCAL_MACHINE\\Class\\0001\r\n    \
                VulkanDriverName    REG_MULTI_SZ    C:\\y.json\r\n    \
                VulkanDriverName    REG_SZ    \r\n    VulkanDriverName    REG_DWORD    0x0\r\n    \
                VulkanDriverNameWow    REG_SZ    C:\\z.json\r\n\r\nEnd of search: 5 match(es) \
                found.\r\n";
    let asked = RefCell::new(Vec::new());
    let answer = |words: &[&str]| {
        if words.len() == 2 {
            return failed();
        }
        asked.borrow_mut().push(words.join(" "));
        Some(Captured::exited(1, text, "ERROR: Access is denied.\r\n"))
    };
    let count = with_registry(&machine, answer, |registry| registry.vulkan_drivers());
    assert_eq!(count, Ok(4));
    let class = r"HKLM\SYSTEM\CurrentControlSet\Control\Class";
    assert_eq!(
        asked.into_inner(),
        [
            "{4d36e968-e325-11ce-bfc1-08002be10318}",
            "{5c4c3332-344d-483c-8739-259e934c9cc8}",
        ]
        .map(|id| format!(r"query {class}\{id} /s /v VulkanDriverName"))
    );
}

#[test]
fn the_sdk_has_two_roots() {
    let other = r"E:\Runtime\10\";
    let mut machine = machine();
    machine
        .file(&library(ROOT, "10.0.22621.0", "x64"), b"")
        .file(&runtime(other, "10.0.22621.0", "x64"), b"");
    let sdk = WindowsSdk {
        libraries: version_folder(ROOT, "10.0.22621.0"),
        runtime: version_folder(other, "10.0.22621.0"),
        build: 22621,
        links: true,
    };
    let answer = sdk_in(&machine, (ROOT, other), Processor::X64);
    assert_eq!(answer, Lookup::Found(sdk));
    let swapped = sdk_in(&machine, (other, ROOT), Processor::X64);
    assert_eq!(swapped, Lookup::Missing);

    let asked = RefCell::new(Vec::new());
    let answer = |words: &[&str]| {
        asked.borrow_mut().push(words.join(" "));
        failed()
    };
    let none = with_registry(&machine, answer, |registry| {
        windows_sdk(&machine, registry, Processor::X64)
    });
    assert_eq!(none, Lookup::Missing);
    let microsoft = r"query HKLM\SOFTWARE\Microsoft";
    assert_eq!(
        asked.into_inner(),
        [
            format!(r"{microsoft}\Microsoft SDKs\Windows\v10.0 /v InstallationFolder /reg:32"),
            format!(r"{microsoft}\Windows Kits\Installed Roots /v KitsRoot10 /reg:32"),
        ]
    );
}

#[test]
fn the_newest_whole_sdk_is_found() {
    let mut machine = machine();
    for (version, processor) in [
        ("10.0.22000.0", "x64"),
        ("10.0.22621.0", "x64"),
        ("10.0.22621.0", "arm64"),
        ("10.0.99999", "x64"),
        ("wdf", "x64"),
    ] {
        whole(&mut machine, version, processor);
    }
    let roots = (ROOT, ROOT);
    let x64 = sdk_in(&machine, roots, Processor::X64);
    assert_eq!(found(&x64).0, 22621);
    // A newer version without the C runtime.
    machine.file(&library(ROOT, "10.0.26100.0", "arm64"), b"");
    let arm64 = sdk_in(&machine, roots, Processor::Arm64);
    assert_eq!(found(&arm64).0, 22621);
}

/// rustc sorts the versions as text and looks for the x64 library only.
#[test]
fn rustc_may_link_with_another_sdk() {
    let roots = (ROOT, ROOT);
    let mut sdks = machine();
    whole(&mut sdks, "10.0.19041.0", "x64");
    whole(&mut sdks, "10.0.19041.0", "arm64");
    for processor in [Processor::X64, Processor::Arm64] {
        assert_eq!(found(&sdk_in(&sdks, roots, processor)), (19041, true));
    }
    // The newer version has the x64 system library only.
    whole(&mut sdks, "10.0.26100.0", "x64");
    sdks.file(&runtime(ROOT, "10.0.26100.0", "arm64"), b"");
    let x64 = sdk_in(&sdks, roots, Processor::X64);
    assert_eq!(found(&x64), (26100, true));
    let arm64 = sdk_in(&sdks, roots, Processor::Arm64);
    assert_eq!(found(&arm64), (19041, false));

    // The newer version has only the C runtime, for ARM64.
    let mut sdks = machine();
    whole(&mut sdks, "10.0.19041.0", "x64");
    sdks.file(&runtime(ROOT, "10.0.26100.0", "arm64"), b"");
    let x64 = sdk_in(&sdks, roots, Processor::X64);
    assert_eq!(found(&x64), (19041, false));
}

#[test]
fn a_developer_prompt_names_the_sdk() {
    let prompt = r"F:\Prompt\10\";
    let mut machine = machine();
    for version in ["10.0.19041.0", "10.0.26100.0"] {
        machine
            .file(&library(prompt, version, "x64"), b"")
            .file(&runtime(ROOT, version, "x64"), b"");
    }
    let roots = (r"G:\Nothing\", ROOT);
    for (version, links) in [(r"10.0.19041.0\", true), (r"10.0.22000.0\", false)] {
        machine
            .variable("WindowsSdkDir", prompt)
            .variable("WindowsSDKVersion", version);
        let sdk = sdk_in(&machine, roots, Processor::X64);
        assert_eq!(found(&sdk), (26100, links), "{version}");
    }
    // An incomplete prompt is ignored.
    for (root, version) in [(prompt, r"\"), ("Prompt", r"10.0.19041.0\")] {
        machine
            .variable("WindowsSdkDir", root)
            .variable("WindowsSDKVersion", version);
        let sdk = sdk_in(&machine, roots, Processor::X64);
        assert_eq!(sdk, Lookup::Missing, "{root} {version}");
    }
}

#[test]
fn a_root_with_a_lost_character_is_unread() {
    let machine = machine();
    for root in ["C:\\Pro\u{fffd}\\10\\", r"C:\???\10\", r"Kits\10\"] {
        let why = "not checked: the Windows SDK's folder cannot be read";
        for roots in [(root, ROOT), (ROOT, root)] {
            let sdk = sdk_in(&machine, roots, Processor::X64);
            assert_eq!(sdk, Lookup::Unread(why), "{roots:?}");
        }
    }
}

/// The `?` of a long path is not a lost letter.
#[test]
fn a_long_path_is_whole() {
    let root = r"\\?\D:\Kits\10\";
    let mut machine = machine();
    machine
        .file(&library(root, "10.0.22621.0", "x64"), b"")
        .file(&runtime(root, "10.0.22621.0", "x64"), b"");
    let sdk = sdk_in(&machine, (root, root), Processor::X64);
    assert_eq!(found(&sdk), (22621, true));
}

fn signtool_file(version: &str, processor: &str) -> PathBuf {
    Path::new(ROOT)
        .join("bin")
        .join(version)
        .join(processor)
        .join("signtool.exe")
}

fn signtool_in(machine: &FakeSystem, processor: Processor) -> Lookup<PathBuf> {
    let answer = |_: &[&str]| printed(&format!("    InstallationFolder    REG_SZ    {ROOT}\r\n"));
    with_registry(machine, answer, |registry| {
        signtool(machine, registry, processor)
    })
}

#[test]
fn the_newest_signtool_of_the_sdk_is_found() {
    let mut machine = machine();
    machine
        .variable("PATH", r"C:\elsewhere")
        .executable(&Path::new(r"C:\elsewhere").join("signtool.exe"));
    assert_eq!(signtool_in(&machine, Processor::X64), Lookup::Missing);
    for (version, processor) in [
        ("10.0.9999.0", "x64"),
        ("10.0.22621.0", "x64"),
        ("10.0.22621.0", "arm64"),
        ("10.0.26100.0", "arm64"),
        ("10.0.26100.0", "x86"),
        ("wdf", "x64"),
    ] {
        machine.executable(&signtool_file(version, processor));
    }
    assert_eq!(
        signtool_in(&machine, Processor::X64),
        Lookup::Found(signtool_file("10.0.22621.0", "x64"))
    );
    assert_eq!(
        signtool_in(&machine, Processor::Arm64),
        Lookup::Found(signtool_file("10.0.26100.0", "arm64"))
    );
}

#[test]
fn a_developer_prompt_names_the_signtool() {
    let mut machine = machine();
    machine
        .variable("WindowsSdkDir", ROOT)
        .variable("WindowsSDKVersion", r"10.0.22621.0\")
        .executable(&signtool_file("10.0.22621.0", "x64"));
    let found = with_registry(
        &machine,
        |words| panic!("{words:?}"),
        |registry| signtool(&machine, registry, Processor::X64),
    );
    assert_eq!(found, Lookup::Found(signtool_file("10.0.22621.0", "x64")));
}
