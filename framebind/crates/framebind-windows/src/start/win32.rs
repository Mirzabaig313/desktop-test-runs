//! The start on Windows (module docs of `start`), and the calls the app's client makes of
//! Windows.

use std::cell::Cell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use framebind_host::AppConfig;
use framebind_host::app_config::START_REFUSED_EXIT_CODE;
use framebind_host::app_folders::with_app_folders;
use framebind_host::driver::BackendChoice;
use framebind_host::driver::check::{CHECK_POLL_MS, CheckRun, check_requested};
#[cfg(any(test, feature = "lab"))]
use framebind_host::driver::lab_channel::LAB_VARIABLE;
use framebind_host::driver::start_core;
use framebind_host::host::Log;
use framebind_render::backend::RenderBackend;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::HSTRING;

use super::known_folder::own_folders;
#[cfg(any(test, feature = "lab"))]
use super::lab_config;
use super::{apartment_entered, name_process, window_title};
use crate::accessibility;
use crate::backend_choice::{Refusal, StartOrder, make_backend};
use crate::check::cpu_ticks_of;
use crate::event_loop::run::run_loop;
use crate::event_loop::waits::{ReleaseEvent, Waits, process_times};
use crate::fonts::system_fonts;
use crate::held_backend::Release;
use crate::input::win32::take_mouse_as_pointer;
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::security::win32::{leave_heap_out_of_crash_dumps, os_build};
use crate::security::{ALLOW_SCREENSHOTS, CRASH_HEAP_LINE, start_lines};
use crate::settings::Readings;
use crate::wake::WakeLatch;
use crate::window::adapter::{ClientCalls, DriverClient};
use crate::window::win32::{Window, WindowRef, declare_dpi_awareness, tell_start_failure};
use crate::window::{LOOP_FAILED_EXIT_CODE, LOOP_FAILED_LINE, WindowClient};

/// This Windows refused per-monitor awareness (version 2): every display is drawn at the scale
/// Windows gives the process, and Windows stretches the window on the others.
const DPI_UNAWARE_LINE: &str = "limit=dpi_awareness";

/// The line when Windows refuses the mouse as a pointer: the mouse then reaches no app.
const MOUSE_NOT_POINTER_LINE: &str = "limit=mouse_in_pointer";

/// The UI thread could not be made a single-threaded COM apartment: it is one of another kind.
const COM_APARTMENT_LINE: &str = "warning=ComApartment";

/// The line when the close's wait for the render thread failed: the close goes on, and its join
/// may wait for a message nobody runs.
const RELEASE_WAIT_FAILED_LINE: &str = "close_error=ReleaseWait";

/// Opens the window for `config`'s app and runs it until it closes; returns the exit code. Each
/// failure writes one fixed line on `errors` and returns its code (module docs of `start`).
pub(crate) fn start(config: AppConfig, errors: &Log) -> i32 {
    // The process's first call of Windows' window functions, before the calls of the shell below
    // and before the apartment: a single-threaded apartment makes a hidden window of its own.
    if !declare_dpi_awareness() {
        errors(DPI_UNAWARE_LINE);
    }
    // At once, since the notifications wait for it, and before any window, as Windows asks.
    name_process(config.window_identity(), set_process_app_id, errors);
    let config = prepared(config, errors);
    let check = check_requested(std::env::args_os()).then(CheckRun::new);
    let checking = check.is_some();
    let title = window_title(
        config.window_identity(),
        std::env::current_exe().ok().as_deref(),
    );
    let ended = run_window(config, errors, &title, check);
    // A box in a check run would wait for a click that never comes.
    if ended.no_backend && !checking {
        tell_start_failure(&title);
    }
    ended.code
}

/// Gives the process its app id; false when Windows refuses it.
pub(crate) fn set_process_app_id(app_id: &str) -> bool {
    // SAFETY: the id is a text with an ending zero that lives past the call, which copies it.
    unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(app_id)) }.is_ok()
}

/// `config` with what this host gives the app before it is built: its own folders, and the decoder
/// of its picture files in a build with the crate's `pictures` feature.
pub(crate) fn prepared(config: AppConfig, errors: &Log) -> AppConfig {
    let config = with_app_folders(config, own_folders, errors);
    #[cfg(any(test, feature = "pictures"))]
    let config = config.__with_image_decoder(Arc::new(framebind_image_decoder::RustDecoder::new()));
    config
}

/// How the window's run ended.
pub(crate) struct Ended {
    /// The process's exit code.
    pub(crate) code: i32,
    /// Whether the window closed because no backend started.
    pub(crate) no_backend: bool,
}

/// [`start`] with the window's `title` and the check run given: steps 4 to 10 of the module docs
/// but the message box. The caller declared the DPI awareness.
pub(crate) fn run_window(
    config: AppConfig,
    errors: &Log,
    title: &str,
    check: Option<CheckRun>,
) -> Ended {
    // Before any window, as the awareness: the process has one answer.
    if !take_mouse_as_pointer() {
        errors(MOUSE_NOT_POINTER_LINE);
    }
    for line in start_lines(os_build(), ALLOW_SCREENSHOTS) {
        errors(line);
    }
    // Before the app is built, so every secret buffer is locked and no crash dump has the heap.
    framebind_host::page_lock::install(&**errors);
    if !leave_heap_out_of_crash_dumps() {
        errors(CRASH_HEAP_LINE);
    }
    // The first value here, so it ends after everything else.
    let _apartment = Apartment::enter(errors);
    let failed = |code| Ended {
        code,
        no_backend: false,
    };
    let fonts = match system_fonts(errors) {
        Ok(fonts) => fonts,
        Err(code) => return failed(code),
    };
    #[cfg(any(test, feature = "lab"))]
    let (config, lab_backend) = lab_config(config, read_lab_variable, &**errors);
    #[cfg(not(any(test, feature = "lab")))]
    let lab_backend = None;
    let (Some(waits), Some(release)) = (Waits::new(), ReleaseEvent::new()) else {
        errors(LOOP_FAILED_LINE);
        return failed(LOOP_FAILED_EXIT_CODE);
    };
    let waits = Rc::new(waits);
    let order = StartOrder::new(config.renderer().backend_preference(), lab_backend);
    let fling = config.fling_curve();
    let masks_on_focus_loss = config.masks_on_focus_loss();
    let Some(core) = start_core(fonts, errors, config) else {
        return failed(START_REFUSED_EXIT_CODE);
    };
    let mut driver =
        accessibility::driver(core, fling, FIELD_KEYS, WindowsInput::new(), errors.clone());
    let latch = Arc::new(WakeLatch::new(waits.wake_signal()));
    let hook = Arc::clone(&latch);
    driver.set_wake(Arc::new(move || hook.wake()));
    let checking = check.is_some();
    let no_backend = Rc::new(Cell::new(false));
    let calls = Win32Calls {
        release,
        errors: errors.clone(),
        no_backend: Rc::clone(&no_backend),
    };
    let client = |at: WindowRef| -> Box<dyn WindowClient> {
        Box::new(DriverClient::new(driver, at, calls, order, check))
    };
    // The process's one window. Before a second: two Vulkan backends alive at once can crash in the
    // Vulkan loader before 1.4.345, and the lock against it can stop this thread for ever when it
    // waits without answering sent messages.
    let Ok(window) = Window::open(title, &waits, errors, client) else {
        errors(LOOP_FAILED_LINE);
        return failed(LOOP_FAILED_EXIT_CODE);
    };
    window.mask_on_focus_loss(masks_on_focus_loss);
    if checking {
        window.check_in(CHECK_POLL_MS);
    }
    window.start();
    let code = run_loop(&window, &waits, &latch);
    Ended {
        code,
        no_backend: no_backend.get(),
    }
}

/// The UI thread's COM apartment, single-threaded, from its entry to its drop on the same thread.
pub(crate) struct Apartment(PhantomData<*const ()>);

impl Apartment {
    /// Makes the calling thread a single-threaded apartment, or writes [`COM_APARTMENT_LINE`]
    /// on `errors` when it is an apartment of another kind.
    pub(crate) fn enter(errors: &Log) -> Option<Apartment> {
        // SAFETY: no reserved pointer is passed. The apartment is this thread's, and its drop
        // ends it on this thread: `Apartment` is not `Send`.
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if apartment_entered(result.0) {
            Some(Apartment(PhantomData))
        } else {
            errors(COM_APARTMENT_LINE);
            None
        }
    }
}

impl Drop for Apartment {
    /// Ends the apartment, after every COM object of the thread was released: the window, the
    /// client and the fonts' DirectWrite objects go before it.
    fn drop(&mut self) {
        // SAFETY: one `CoUninitialize` for the one successful `CoInitializeEx` of `enter`, on its
        // thread.
        unsafe { CoUninitialize() };
    }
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
    /// Whether no backend started, which `start` tells the user of.
    no_backend: Rc<Cell<bool>>,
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

    fn no_backend(&self) {
        self.no_backend.set(true);
    }

    fn wait_released(&self, release: &Release) {
        wait_for_release(&self.release, release, &self.errors);
    }

    fn cpu_ticks(&self) -> Option<u64> {
        let (kernel_100ns, user_100ns) = process_times()?;
        cpu_ticks_of(kernel_100ns, user_100ns)
    }

    fn read_settings(&self) -> Readings {
        crate::settings::win32::read()
    }
}

/// The lab variable's bytes, `None` when it is unset. A value that is not UTF-16 text is read with
/// its bad units replaced, which the parser refuses outside printable ASCII.
#[cfg(any(test, feature = "lab"))]
pub(crate) fn read_lab_variable() -> Option<Vec<u8>> {
    std::env::var_os(LAB_VARIABLE).map(|value| value.to_string_lossy().into_owned().into_bytes())
}
