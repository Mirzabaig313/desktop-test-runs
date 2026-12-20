//! The start on Windows (module docs of `start`), and the calls the app's client makes of
//! Windows.

use std::rc::Rc;
use std::sync::Arc;

use framebind_host::AppConfig;
use framebind_host::app_config::START_REFUSED_EXIT_CODE;
use framebind_host::driver::Driver;
use framebind_host::host::init::init_guarded;
use framebind_host::host::{HostCore, Log};
use framebind_host::lab_property::BackendChoice;
use framebind_render::backend::RenderBackend;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;

use super::{lab_config, window_title};
use crate::backend_choice::{Refusal, StartOrder, make_backend};
use crate::check::{CHECK_POLL_MS, CheckRun, check_requested, cpu_ticks_of};
use crate::event_loop::run::run_loop;
use crate::event_loop::waits::{ReleaseEvent, Waits, process_times};
use crate::fonts::system_fonts;
use crate::held_backend::Release;
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::wake::WakeLatch;
use crate::window::adapter::{ClientCalls, DriverClient, NO_DEVICE_EXIT_CODE};
use crate::window::win32::{Window, WindowRef, declare_dpi_awareness, tell_start_failure};
use crate::window::{LOOP_FAILED_EXIT_CODE, LOOP_FAILED_LINE, WindowClient};

/// The environment variable that carries the lab channel on the desktops (desktop spec §4.4), as
/// on Linux: at most 91 bytes of printable ASCII, known keys only, and a refused pair is counted
/// on the `warning=RendererProp count=<n>` line, never quoted.
pub(crate) const LAB_VARIABLE: &str = "FRAMEBIND_RENDERER";

/// This Windows refused per-monitor awareness (version 2): every display is drawn at the scale
/// Windows gives the process, and Windows stretches the window on the others.
const DPI_UNAWARE_LINE: &str = "limit=dpi_awareness";

/// The line when the close's wait for the render thread failed: the close goes on, and its join
/// may wait for a message nobody runs.
const RELEASE_WAIT_FAILED_LINE: &str = "close_error=ReleaseWait";

/// Opens the window for `config`'s app and runs it until it closes; returns the exit code. Each
/// failure writes one fixed line on `errors` and returns its code (module docs of `start`).
pub(crate) fn start(config: AppConfig, errors: &Log) -> i32 {
    let check = check_requested(std::env::args_os()).then(CheckRun::new);
    let checking = check.is_some();
    let title = window_title(std::env::current_exe().ok().as_deref());
    let code = run_window(config, errors, &title, check);
    // A box in a check run would wait for a click that never comes.
    if code == NO_DEVICE_EXIT_CODE && !checking {
        tell_start_failure(&title);
    }
    code
}

/// [`start`] with the window's `title` and the check run given: steps 1 to 7 of the module docs
/// but the message box.
pub(crate) fn run_window(
    config: AppConfig,
    errors: &Log,
    title: &str,
    check: Option<CheckRun>,
) -> i32 {
    if !declare_dpi_awareness() {
        errors(DPI_UNAWARE_LINE);
    }
    let fonts = match system_fonts(errors) {
        Ok(fonts) => fonts,
        Err(code) => return code,
    };
    let (config, lab_backend) = lab_config(config, read_lab_variable, &**errors);
    let (Some(waits), Some(release)) = (Waits::new(), ReleaseEvent::new()) else {
        errors(LOOP_FAILED_LINE);
        return LOOP_FAILED_EXIT_CODE;
    };
    let waits = Rc::new(waits);
    let order = StartOrder::new(config.renderer().backend_preference(), lab_backend);
    let fling = config.fling_curve();
    let Some(core) = init_guarded(errors, || HostCore::new(fonts, errors.clone(), config)) else {
        return START_REFUSED_EXIT_CODE;
    };
    let mut driver = Driver::new(core, fling, FIELD_KEYS, WindowsInput::new(), errors.clone());
    let latch = Arc::new(WakeLatch::new(waits.wake_signal()));
    let hook = Arc::clone(&latch);
    driver.set_wake(Arc::new(move || hook.wake()));
    let checking = check.is_some();
    let calls = Win32Calls {
        release,
        errors: errors.clone(),
    };
    let client = |at: WindowRef| -> Box<dyn WindowClient> {
        Box::new(DriverClient::new(driver, at, calls, order, check))
    };
    let Ok(window) = Window::open(title, &waits, errors, client) else {
        errors(LOOP_FAILED_LINE);
        return LOOP_FAILED_EXIT_CODE;
    };
    if checking {
        window.check_in(CHECK_POLL_MS);
    }
    window.start();
    run_loop(&window, &waits, &latch)
}

/// Waits until `release`'s backend is gone, through `event`, letting the messages sent to this
/// thread run; a failed wait writes its line on `errors` and returns.
pub(crate) fn wait_for_release(event: &ReleaseEvent, release: &Release, errors: &Log) {
    while !release.is_released() {
        if !event.wait_sent() {
            errors(RELEASE_WAIT_FAILED_LINE);
            return;
        }
    }
}

/// What the app's client asks of Windows.
struct Win32Calls {
    /// Set once by each backend's release.
    release: ReleaseEvent,
    errors: Log,
}

impl ClientCalls<WindowRef> for Win32Calls {
    fn make_backend(
        &self,
        choice: BackendChoice,
        window: &WindowRef,
        size: Size,
        config: &RendererConfig,
    ) -> Result<Box<dyn RenderBackend>, Refusal> {
        // SAFETY: the window outlives every backend made with its surface: the client hands each
        // backend to its `Release`, and its `WindowClient::close` waits until the backend is
        // dropped before it returns; the window is destroyed only after that (`state`'s close
        // path), and the module is the program's own.
        let surface = unsafe { window.surface() };
        make_backend(choice, &surface, size, config)
    }

    fn release_signal(&self) -> Box<dyn Fn() + Send + Sync> {
        self.release.signal()
    }

    fn wait_released(&self, release: &Release) {
        wait_for_release(&self.release, release, &self.errors);
    }

    fn cpu_ticks(&self) -> Option<u64> {
        let (kernel_100ns, user_100ns) = process_times()?;
        cpu_ticks_of(kernel_100ns, user_100ns)
    }
}

/// The lab variable's bytes, `None` when it is unset. A value that is not UTF-16 text is read with
/// its bad units replaced, which the parser refuses outside printable ASCII.
pub(crate) fn read_lab_variable() -> Option<Vec<u8>> {
    std::env::var_os(LAB_VARIABLE).map(|value| value.to_string_lossy().into_owned().into_bytes())
}
