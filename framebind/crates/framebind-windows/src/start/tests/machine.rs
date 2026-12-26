//! On Windows: the gallery in a real window on Vulkan, and a close whose render thread sends the
//! window a message.

use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};

use framebind_core::FlingCurve;
use framebind_host::AppConfig;
use framebind_host::driver::{Driver, start_core};
use framebind_host::host::Log;
use framebind_host::lab_property::BackendChoice;
use framebind_host::testing::{FakeBackend, WAIT, lines, recording_log};
use framebind_render::backend::{
    Backend, FramePacket, FrameStats, Purge, RenderBackend, RenderError, Warning,
};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::{BackendPreference, RendererConfig};

use super::super::win32::{Apartment, run_window, wait_for_release};
use crate::backend_choice::{Refusal, StartOrder};
use crate::event_loop::waits::{ReleaseEvent, Waits};
use crate::held_backend::Release;
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::test_support::fonts;
use crate::window::WindowClient;
use crate::window::adapter::{ClientCalls, DriverClient};
use crate::window::win32::{Window, WindowRef, declare_dpi_awareness, send_null};
use framebind_host::driver::check::CheckRun;

/// The gallery on GitHub's machine: SwiftShader's Vulkan, found through the loader in System32.
/// It prints its log, which holds `render_backend=Vulkan`, `presented=<n>` with n of 1 or more,
/// and `rest_frames=0 rest_cpu_ticks=<n>`; the CPU time is the whole test binary's, whose other
/// tests run beside it, so it is printed and not judged.
#[test]
fn the_gallery_presents_on_vulkan_and_rests() {
    let _alone = crate::window::one_at_a_time::real_window();
    let (recorded, log) = recording_log();
    let errors: Log = Arc::new(log);
    let config = AppConfig::new(framebind_gallery::gallery);
    let ended = run_window(config, &errors, "framebind-test", Some(CheckRun::new()));
    let code = ended.code;
    assert!(!ended.no_backend);
    let logged = lines(&recorded);
    println!("{}", logged.join("\n"));
    assert_eq!(code, 0, "{logged:?}");
    assert!(
        logged.iter().any(|line| line == "render_backend=Vulkan"),
        "{logged:?}"
    );
    let presented = logged
        .iter()
        .find_map(|line| line.strip_prefix("presented="));
    let presented: u64 = presented
        .and_then(|n| n.parse().ok())
        .expect("a presented line");
    assert!(presented >= 1);
    let rest = logged.iter().find(|line| line.starts_with("rest_frames="));
    assert!(
        rest.is_some_and(|line| line.starts_with("rest_frames=0 ")),
        "{logged:?}"
    );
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
    let driver = Driver::new(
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
