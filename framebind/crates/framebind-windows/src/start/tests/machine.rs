//! On Windows: the gallery in a real window on Vulkan and on Direct3D 11, each run alone in a
//! process of its own, a close whose render thread sends the window a message, and what the start
//! gives the process and the app: the app id, the folders and the picture decoder.

use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use framebind_core::FlingCurve;
use framebind_host::AppConfig;
use framebind_host::driver::BackendChoice;
use framebind_host::driver::start_core;
use framebind_host::host::Log;
use framebind_host::testing::{FakeBackend, WAIT, lines, recording_log};
use framebind_render::backend::{
    Backend, FramePacket, FrameStats, Purge, RenderBackend, RenderError, Warning,
};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::{BackendPreference, RendererConfig};

use super::super::known_folder::own_folders;
use super::super::win32::{Apartment, prepared, run_window, set_process_app_id, wait_for_release};
use crate::backend_choice::{Refusal, StartOrder};
use crate::event_loop::waits::{ReleaseEvent, Waits};
use crate::held_backend::Release;
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::test_support::fonts;
use crate::window::WindowClient;
use crate::window::adapter::{ClientCalls, DriverClient};
use crate::window::win32::{Window, WindowRef, declare_dpi_awareness, send_null};
use framebind_host::driver::check::CheckRun;

/// Marks the run of one test of this binary in a process of its own (`run_alone`): there the test
/// runs the gallery, and nothing else of the binary runs beside it.
const ALONE_VARIABLE: &str = "FRAMEBIND_TEST_ALONE";

/// What starts each log line the run alone prints, so the parent picks them out of the harness's
/// output.
const LOG_PREFIX: &str = "log| ";

/// How long the parent waits for the run alone: the start, the first frame, the check's 10 s at
/// rest and the close, with room. Past it the test fails, as a hang.
const ALONE_WAIT: Duration = Duration::from_secs(90);

/// The gallery on GitHub's machine with an app's Vulkan preference: SwiftShader's Vulkan, found
/// through the loader in System32.
#[test]
fn the_gallery_presents_on_vulkan_and_rests() {
    let name = "the_gallery_presents_on_vulkan_and_rests";
    presents_and_rests(name, BackendPreference::Vulkan, "render_backend=Vulkan");
}

/// The gallery on GitHub's machine in the default order, which starts Direct3D 11 on the adapter
/// DXGI ranks first: there the Basic Render Driver.
#[test]
fn the_gallery_presents_on_direct3d_and_rests() {
    let name = "the_gallery_presents_on_direct3d_and_rests";
    presents_and_rests(
        name,
        BackendPreference::Default,
        "render_backend=Direct3D11",
    );
}

/// Runs test `name` again alone and checks its log: the line `started`, a `presented=` count of 1 or
/// more, and `rest_frames=0 rest_cpu_ticks=0`. The CPU time at rest is the process's
/// (`GetProcessTimes`), which every test running beside the window adds to, so it is judged only in
/// a process of its own. There (`ALONE_VARIABLE` set) it runs the gallery's check run with the app's
/// backend `preference`.
fn presents_and_rests(name: &str, preference: BackendPreference, started: &str) {
    if std::env::var_os(ALONE_VARIABLE).is_some() {
        run_gallery_check(preference);
        return;
    }
    // No other real window of this binary meanwhile: one in front of the gallery's would take its
    // focus.
    let _alone = crate::window::one_at_a_time::real_window();
    let logged = run_alone(name);
    assert!(logged.iter().any(|line| line == started), "{logged:?}");
    let presented = logged
        .iter()
        .find_map(|line| line.strip_prefix("presented="));
    let presented: u64 = presented
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no presented line: {logged:?}"));
    assert!(presented >= 1, "{logged:?}");
    assert!(
        logged
            .iter()
            .any(|line| line == "rest_frames=0 rest_cpu_ticks=0"),
        "{logged:?}"
    );
}

/// The gallery in a real window with the check run, its backend chosen with the app's
/// `preference`; prints the log, each line after [`LOG_PREFIX`].
fn run_gallery_check(preference: BackendPreference) {
    let _alone = crate::window::one_at_a_time::real_window();
    assert!(declare_dpi_awareness(), "the process has another awareness");
    let (recorded, log) = recording_log();
    let errors: Log = Arc::new(log);
    let renderer = RendererConfig::new().with_backend_preference(preference);
    let config = AppConfig::new(framebind_gallery::gallery).with_renderer(renderer);
    let ended = run_window(config, &errors, "framebind-test", Some(CheckRun::new()));
    let logged = lines(&recorded);
    for line in &logged {
        println!("{LOG_PREFIX}{line}");
    }
    assert!(!ended.no_backend, "{logged:?}");
    assert_eq!(ended.code, 0, "{logged:?}");
}

/// Runs test `name` of this binary in a process of its own, with [`ALONE_VARIABLE`] set and one
/// test thread, and returns the log lines it printed. The child's failure fails the test with its
/// output; a child that runs past [`ALONE_WAIT`] fails it too.
fn run_alone(name: &str) -> Vec<String> {
    let binary = std::env::current_exe().expect("the test binary's path");
    // The harness names a test by its path inside the crate.
    let module = module_path!().split_once("::").map_or("", |(_, path)| path);
    let test = format!("{module}::{name}");
    let child = Command::new(binary)
        .args([test.as_str(), "--exact", "--nocapture", "--test-threads=1"])
        .env(ALONE_VARIABLE, "1")
        .stdout(Stdio::piped())
        .spawn()
        .expect("the test binary runs again");
    let (sent, got) = channel();
    std::thread::spawn(move || {
        let _ = sent.send(child.wait_with_output());
    });
    let output = got
        .recv_timeout(ALONE_WAIT)
        .expect("the run alone ends")
        .expect("its output is read");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "the run alone failed:\n{printed}");
    printed
        .lines()
        .filter_map(|line| line.strip_prefix(LOG_PREFIX))
        .map(str::to_owned)
        .collect()
}

/// A backend whose drop sends its window a message and waits for the answer, as a graphics
/// driver may.
struct SendingBackend {
    window: WindowRef,
    _fake: FakeBackend,
}

impl Drop for SendingBackend {
    fn drop(&mut self) {
        send_null(self.window);
    }
}

impl Backend for SendingBackend {
    fn resize(&mut self, _size: Size) -> Result<(), RenderError> {
        Ok(())
    }

    fn draw(&mut self, _frame: FramePacket) -> Result<FrameStats, RenderError> {
        Ok(FrameStats::default())
    }

    fn purge(&mut self, _purge: Purge) -> Result<(), RenderError> {
        Ok(())
    }
}

impl RenderBackend for SendingBackend {
    fn take_warnings(&mut self) -> Vec<Warning> {
        Vec::new()
    }

    fn stale(&self) -> bool {
        false
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        Ok(FrameStats::default())
    }

    fn presented_frames(&self) -> u64 {
        0
    }
}

/// The calls of the start but the backend: one [`SendingBackend`] for Vulkan.
struct SendingCalls {
    release: ReleaseEvent,
    errors: Log,
    made: Mutex<bool>,
}

impl ClientCalls<WindowRef> for SendingCalls {
    fn make_backend(
        &self,
        choice: BackendChoice,
        window: &WindowRef,
        _size: Size,
        _config: &RendererConfig,
    ) -> Result<Box<dyn RenderBackend>, Refusal> {
        let mut made = self.made.lock().expect("lock");
        if choice != BackendChoice::Vulkan || *made {
            return Err(Refusal::NotBuilt);
        }
        *made = true;
        let (fake, _) = FakeBackend::new();
        Ok(Box::new(SendingBackend {
            window: *window,
            _fake: fake,
        }))
    }

    fn no_backend(&self) {}

    fn release_signal(&self) -> Box<dyn Fn() + Send + Sync> {
        self.release.signal()
    }

    fn wait_released(&self, release: &Release) {
        wait_for_release(&self.release, release, &self.errors);
    }

    fn cpu_ticks(&self) -> Option<u64> {
        None
    }
}

/// A close whose render thread sends the window a message while it drops the backend ends: the
/// UI thread answers it while it waits. A close that waited without answering would never end,
/// so after [`WAIT`] another thread ends the test binary with a line that says so.
#[test]
fn a_message_from_the_render_thread_does_not_hang_the_close() {
    let _alone = crate::window::one_at_a_time::real_window();
    assert!(declare_dpi_awareness(), "the process has another awareness");
    let (recorded, log) = recording_log();
    let errors: Log = Arc::new(log);
    let waits = Rc::new(Waits::new().expect("an event and a timer"));
    let config = AppConfig::new(framebind_gallery::gallery);
    let core = start_core(fonts(), &errors, config).expect("the app builds");
    let driver = crate::accessibility::driver(
        core,
        FlingCurve::Host,
        FIELD_KEYS,
        WindowsInput::new(),
        Arc::clone(&errors),
    );
    let calls = SendingCalls {
        release: ReleaseEvent::new().expect("an event"),
        errors: Arc::clone(&errors),
        made: Mutex::new(false),
    };
    let order = StartOrder::new(BackendPreference::Vulkan, None);
    let client = |at: WindowRef| -> Box<dyn WindowClient> {
        Box::new(DriverClient::new(driver, at, calls, order, None))
    };
    let window = Window::open("framebind-test", &waits, &errors, client).expect("a window");
    window.start();
    let (ended, end) = channel::<()>();
    let guard = std::thread::spawn(move || {
        if end.recv_timeout(WAIT) == Err(RecvTimeoutError::Timeout) {
            eprintln!("the close waited for the render thread, which waited for the window");
            std::process::abort();
        }
    });
    window.close();
    drop(ended);
    guard.join().expect("the guard thread");
    assert_eq!(window.exit_code(), Some(0), "{:?}", lines(&recorded));
}

/// The process's app id as the notifications plugin's half reads it.
#[test]
#[expect(
    unsafe_code,
    reason = "the read of the process's app id and the free of its text"
)]
fn the_process_answers_with_its_app_id() {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::GetCurrentProcessExplicitAppUserModelID;

    assert!(set_process_app_id("dev.framebind.hosttest"));
    // SAFETY: the call takes nothing but the place for its answer.
    let id = unsafe { GetCurrentProcessExplicitAppUserModelID() }.expect("one is set");
    // SAFETY: the call succeeded, so the text ends in a zero and is this test's alone.
    let read = unsafe { id.to_string() }.expect("UTF-16");
    // SAFETY: the text is freed once, with the function its page names, and not used again.
    unsafe { CoTaskMemFree(Some(id.0.cast_const().cast())) };
    assert_eq!(read, "dev.framebind.hosttest");
}

/// The folders of an app of this test's own, removed when the value drops.
struct OwnFolders(framebind_core::AppFolders);

impl OwnFolders {
    /// The app's one folder, above the three.
    fn app(&self) -> &std::path::Path {
        self.0.files().parent().expect("three below one")
    }
}

impl Drop for OwnFolders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.app());
    }
}

/// Everyone, and the PC's users, as Windows numbers them in every language.
const OPEN_TO: [&str; 2] = ["S-1-1-0", "S-1-5-32-545"];

/// Prints the number of each account the access list of the folder in the variable
/// `FRAMEBIND_FOLDER` names, one on a line.
const READ_ACCESS: &str = "$ErrorActionPreference = 'Stop'; \
    (Get-Acl -LiteralPath $env:FRAMEBIND_FOLDER).GetAccessRules($true, $true, \
    [System.Security.Principal.SecurityIdentifier]) | ForEach-Object { $_.IdentityReference.Value }";

/// The accounts in `folder`'s access list. A failure prints nothing of the machine.
fn accounts_with_access(folder: &std::path::Path) -> Vec<String> {
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", READ_ACCESS])
        .env("FRAMEBIND_FOLDER", folder)
        .stdin(Stdio::null())
        .output()
        .expect("PowerShell runs");
    assert!(output.status.success(), "the access list was not read");
    let listed = String::from_utf8(output.stdout).expect("numbers");
    listed.lines().map(|line| line.trim().to_owned()).collect()
}

/// An id whose first part is a device's name gets a real folder in the user's local app data, which
/// inherits an access list that lets in neither everyone nor the PC's other users.
#[test]
fn the_folder_is_the_local_one() {
    let folders = OwnFolders(own_folders("com1.framebind.hosttest").expect("made"));
    for folder in [folders.0.files(), folders.0.no_backup(), folders.0.cache()] {
        assert!(folder.is_dir());
    }
    let local = std::env::var_os("LOCALAPPDATA").expect("every user's program has it");
    let expected = std::path::Path::new(&local).join("_com1.framebind.hosttest");
    // No `assert_eq`: a failure would print the user's folder.
    assert!(
        folders.app() == expected,
        "another folder than the local one"
    );
    let accounts = accounts_with_access(folders.app());
    assert!(
        accounts
            .iter()
            .any(|account| account.starts_with("S-1-5-21-")),
        "the user has access"
    );
    for open in OPEN_TO {
        assert!(!accounts.iter().any(|account| account == open), "{open}");
    }
}

/// The settings of an app with an id open in the folder the host found and are saved there.
#[test]
fn settings_open_in_the_hosts_folder() {
    use std::cell::RefCell;

    use framebind_core::BuildCx;
    use framebind_host::app_config::WindowIdentity;
    use framebind_settings::Settings;

    const APP_ID: &str = "dev.framebind.hosttest.settings";
    let folders = OwnFolders(own_folders(APP_ID).expect("made"));
    let opened = Rc::new(RefCell::new(None));
    let out = Rc::clone(&opened);
    let config = AppConfig::new(move || {
        *out.borrow_mut() = Some(Settings::open("app"));
        |cx: &mut BuildCx| cx.element()
    })
    .with_window_identity(WindowIdentity::new("Notes", APP_ID));
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let config = prepared(config, &log);
    drop(start_core(fonts(), &log, config).expect("the app builds"));
    let settings = opened.take().expect("the root ran").expect("opened");
    settings.set_bool("dark", true).expect("a good key");
    std::thread::spawn(move || settings.flush())
        .join()
        .expect("no panic")
        .expect("saved");
    let file = folders
        .0
        .no_backup()
        .join("framebind-settings/app.settings");
    assert!(file.is_file());
    assert!(lines(&recorded).is_empty(), "{:?}", lines(&recorded));
}

/// A whole PNG shows, and one cut by a byte is refused.
#[test]
fn the_host_decodes_picture_files() {
    use framebind_core::image::ImageError;
    use framebind_core::{Image, ImageState};
    use framebind_host::driver::testing::pictures;

    let images = [PNG, &PNG[..PNG.len() - 1]]
        .map(|png| Image::from_static(png).expect("not empty"))
        .into();
    let errors: Log = Arc::new(|_: &str| {});
    let adjust = |config| prepared(config, &errors);
    let (_, states) = pictures(fonts(), images, WindowsInput::new(), adjust);
    let cut = ImageState::Failed(ImageError::Malformed);
    assert_eq!(states, [ImageState::Shown, cut]);
}

/// The smallest whole PNG: one white pixel.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0:~\x9bU\0\0\0\nIDATx\x9cc\xf8\x0f\0\x01\x01\x01\0\xb18\xf6\x14\0\0\0\0IEND\xaeB`\x82";

/// A thread enters its apartment, enters it again (`S_FALSE`), and ends it once for each, with no
/// line written.
#[test]
fn a_thread_enters_its_apartment_twice_and_ends_it() {
    std::thread::spawn(|| {
        let (recorded, log) = recording_log();
        let errors: Log = Arc::new(log);
        let first = Apartment::enter(&errors);
        let second = Apartment::enter(&errors);
        assert!(
            first.is_some() && second.is_some(),
            "{:?}",
            lines(&recorded)
        );
        drop(second);
        drop(first);
        assert!(lines(&recorded).is_empty());
    })
    .join()
    .expect("no panic on the apartment's thread");
}
