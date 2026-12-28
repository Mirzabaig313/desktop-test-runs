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
use crate::window::sizing::AskedSizes;
use crate::window::win32::{Window, WindowRef, declare_dpi_awareness, tell_start_failure};
use crate::window::{LOOP_FAILED_EXIT_CODE, LOOP_FAILED_LINE, WindowClient};

/// Windows refused per-monitor awareness, so it stretches the window on displays with another
/// scale.
const DPI_UNAWARE_LINE: &str = "limit=dpi_awareness";

/// Windows refused to send the mouse as a pointer, so the app gets no mouse input.
const MOUSE_NOT_POINTER_LINE: &str = "limit=mouse_in_pointer";

/// The UI thread is already in a COM apartment of another kind.
const COM_APARTMENT_LINE: &str = "warning=ComApartment";

/// The close could not wait for the render thread. Its join may then wait for a message that nobody
/// handles.
const RELEASE_WAIT_FAILED_LINE: &str = "close_error=ReleaseWait";

/// Runs the app's window until it closes and returns the exit code. Each failure logs one line.
pub(crate) fn start(config: AppConfig, errors: &Log) -> i32 {
    // Has to be the first call of Windows' window functions.
    if !declare_dpi_awareness() {
        errors(DPI_UNAWARE_LINE);
    }
    // Before any window, as Windows asks.
    name_process(config.window_identity(), set_process_app_id, errors);
    let config = prepared(config, errors);
    let check = check_requested(std::env::args_os()).then(CheckRun::new);
    let checking = check.is_some();
    let title = window_title(
        config.window_identity(),
        std::env::current_exe().ok().as_deref(),
    );
    let ended = run_window(config, errors, &title, check);
    // Nobody would click a message box away in a check run.
    if ended.no_backend && !checking {
        tell_start_failure(&title);
    }
    ended.code
}

pub(crate) fn set_process_app_id(app_id: &str) -> bool {
    // SAFETY: the id is NUL-terminated and outlives the call, which copies it.
    unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(app_id)) }.is_ok()
}

/// `config` with the app's folders and the decoder of its picture files.
pub(crate) fn prepared(config: AppConfig, errors: &Log) -> AppConfig {
    let config = with_app_folders(config, own_folders, errors);
    #[cfg(any(test, feature = "pictures"))]
    let config = config.__with_image_decoder(Arc::new(framebind_image_decoder::RustDecoder::new()));
    config
}

pub(crate) struct Ended {
    /// The process's exit code.
    pub(crate) code: i32,
    /// The window closed because no backend started.
    pub(crate) no_backend: bool,
}

/// [`start`] after the DPI awareness and without the message box.
pub(crate) fn run_window(
    config: AppConfig,
    errors: &Log,
    title: &str,
    check: Option<CheckRun>,
) -> Ended {
    // Before any window.
    if !take_mouse_as_pointer() {
        errors(MOUSE_NOT_POINTER_LINE);
    }
    for line in start_lines(os_build(), ALLOW_SCREENSHOTS) {
        errors(line);
    }
    // Before the app is built, so its secret buffers are locked and no crash dump has the heap.
    framebind_host::page_lock::install(&**errors);
    if !leave_heap_out_of_crash_dumps() {
        errors(CRASH_HEAP_LINE);
    }
    // Declared first, so it is dropped last.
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
    let sizes = AskedSizes::of(&config);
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
    // Do not open a second window. Two live Vulkan backends can crash in Vulkan loaders before
    // 1.4.345, and the lock against that can block this thread while it does not answer sent
    // messages.
    let Ok(window) = Window::open(title, sizes, &waits, errors, client) else {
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

/// The thread's single-threaded COM apartment, until it is dropped.
pub(crate) struct Apartment(PhantomData<*const ()>);

impl Apartment {
    /// `None` when the thread is in an apartment of another kind.
    pub(crate) fn enter(errors: &Log) -> Option<Apartment> {
        // SAFETY: the reserved pointer is not passed. `Apartment` is not `Send`, so its drop ends
        // the apartment on this thread.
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
    /// Every COM object of the thread has to be released before this.
    fn drop(&mut self) {
        // SAFETY: one call for the one successful `CoInitializeEx` in `enter`, on the same thread.
        unsafe { CoUninitialize() };
    }
}

/// Waits until the backend is gone and answers the messages sent to this thread meanwhile.
pub(crate) fn wait_for_release(event: &ReleaseEvent, release: &Release, errors: &Log) {
    while !release.is_released() {
        if !event.wait_sent() {
            errors(RELEASE_WAIT_FAILED_LINE);
            return;
        }
    }
}

struct Win32Calls {
    /// Set by the release of each backend.
    release: ReleaseEvent,
    errors: Log,
    /// Read by `start` after the window has closed.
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
        // SAFETY: the window outlives the backend: the client's `close` waits until its backend is
        // dropped, and the window is destroyed only after that. The module is the program's own.
        let surface = unsafe { window.surface() };
        make_backend(choice, &surface, size, config, &*self.errors)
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

/// `None` when the variable is unset. Units that are not UTF-16 are replaced, and the parser
/// refuses the replacement.
#[cfg(any(test, feature = "lab"))]
pub(crate) fn read_lab_variable() -> Option<Vec<u8>> {
    std::env::var_os(LAB_VARIABLE).map(|value| value.to_string_lossy().into_owned().into_bytes())
}
