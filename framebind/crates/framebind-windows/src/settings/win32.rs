//! Reads the settings from Windows, and watches the two that have no `WM_SETTINGCHANGE`: the text
//! size and the energy saver.

use std::ffi::c_void;
use std::mem::size_of;

use framebind_host::boundary::guard_callback;
use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::UISettings;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, HPOWERNOTIFY, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS,
    UnregisterPowerSettingNotification,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::WinRT::{IActivationFactory, RoGetActivationFactory};
use windows::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_WINDOW_HANDLE, PostMessageW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, GUID, HSTRING, IInspectable, Interface, PCWSTR, RuntimeName, w};

use super::{Readings, WM_TEXT_SCALE};
use crate::log_sink::write_line;
use crate::window::win32::hwnd_of;

const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

const TEXT_SCALE_ENTRY: &str = "text_scale_changed";

/// `HIGHCONTRASTW` from `winuser.h`. The bindings have it only with their accessibility feature.
#[repr(C)]
struct HighContrast {
    size: u32,
    flags: u32,
    default_scheme: *mut u16,
}

pub(crate) fn read() -> Readings {
    Readings {
        apps_use_light_theme: registry_dword(w!("AppsUseLightTheme")),
        enable_transparency: registry_dword(w!("EnableTransparency")),
        high_contrast_flags: high_contrast_flags(),
        client_area_animation: client_area_animation(),
        text_scale: text_scale(),
        system_status_flag: system_status_flag(),
    }
}

/// A `DWORD` of [`PERSONALIZE`]. `RRF_RT_REG_DWORD` refuses any other type.
fn registry_dword(name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the key and the name are NUL-terminated constants. The value and its size outlive the
    // call, which writes at most `size` bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    read.is_ok().then_some(value)
}

fn text_scale() -> Option<f64> {
    ui_settings()?.TextScaleFactor().ok()
}

/// Does not use `UISettings::new`: if Windows does not know the class, the `windows` crate searches
/// for DLLs named after it, also in the program's folder, where a downloaded file could wait
/// (`imp/factory_cache.rs` in `windows-core` 0.62.2).
fn ui_settings() -> Option<UISettings> {
    let class = HSTRING::from(UISettings::NAME);
    // SAFETY: the name outlives the call, and the interface asked for is the type's own.
    let factory: IActivationFactory = unsafe { RoGetActivationFactory(&class) }.ok()?;
    // SAFETY: the factory is live. The call takes nothing and returns one reference.
    let made = unsafe { factory.ActivateInstance() }.ok()?;
    made.cast().ok()
}

fn system_status_flag() -> Option<u8> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the record outlives the call.
    unsafe { GetSystemPowerStatus(&raw mut status) }
        .ok()
        .map(|()| status.SystemStatusFlag)
}

/// Posts [`WM_TEXT_SCALE`] to a window when the text size changes, until it is dropped.
pub(crate) struct TextScaleWatch {
    settings: UISettings,
    token: i64,
}

impl TextScaleWatch {
    /// `hwnd` is a number, since the handler runs on a thread of WinRT's pool. It only posts a
    /// message, and a panic must not unwind into WinRT. `None` when Windows refuses.
    pub(crate) fn new(hwnd: isize) -> Option<TextScaleWatch> {
        let settings = ui_settings()?;
        let handler = TypedEventHandler::<UISettings, IInspectable>::new(move |_, _| {
            guard_callback(&write_line, TEXT_SCALE_ENTRY, (), || post_text_scale(hwnd));
            Ok(())
        });
        let token = settings.TextScaleFactorChanged(&handler).ok()?;
        Some(TextScaleWatch { settings, token })
    }
}

impl Drop for TextScaleWatch {
    fn drop(&mut self) {
        let _ = self.settings.RemoveTextScaleFactorChanged(self.token);
    }
}

/// Callable from any thread.
pub(crate) fn post_text_scale(hwnd: isize) {
    // SAFETY: the message carries no pointer. Any thread may post it, and a handle that names no
    // window is refused.
    let _ = unsafe { PostMessageW(Some(hwnd_of(hwnd)), WM_TEXT_SCALE, WPARAM(0), LPARAM(0)) };
}

fn high_contrast_flags() -> Option<u32> {
    let mut record = HighContrast {
        size: size_of::<HighContrast>() as u32,
        flags: 0,
        default_scheme: std::ptr::null_mut(),
    };
    // SAFETY: the record has `HIGHCONTRASTW`'s layout, carries its own size, and outlives the call.
    // The pointer that Windows writes into it is never followed.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size_of::<HighContrast>() as u32,
            Some((&raw mut record).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()
    .map(|()| record.flags)
}

fn client_area_animation() -> Option<bool> {
    let mut on = BOOL(0);
    // SAFETY: the action writes one `BOOL`, which outlives the call.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()
    .map(|()| on.as_bool())
}

/// From `winnt.h`. The bindings have it only with `Win32_System_SystemServices`.
static GUID_POWER_SAVING_STATUS: GUID = GUID::from_u128(0xe00958c0_c213_4ace_ac77_fecced2eeea5);

/// Sends a window `WM_POWERBROADCAST` when the energy saver changes, until it is dropped.
pub(crate) struct PowerWatch(HPOWERNOTIFY);

impl PowerWatch {
    /// `None` when Windows refuses.
    pub(crate) fn new(hwnd: isize) -> Option<PowerWatch> {
        let recipient = HANDLE(std::ptr::with_exposed_provenance_mut(hwnd.cast_unsigned()));
        // SAFETY: the caller passes a live window of this thread. The GUID is a static.
        unsafe {
            RegisterPowerSettingNotification(
                recipient,
                &raw const GUID_POWER_SAVING_STATUS,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        }
        .ok()
        .map(PowerWatch)
    }
}

impl Drop for PowerWatch {
    fn drop(&mut self) {
        // SAFETY: `new` made this registration, and it ends once.
        let _ = unsafe { UnregisterPowerSettingNotification(self.0) };
    }
}

/// The watches that post to one window. They are dropped before it is destroyed
/// ([`super::end_watches_then`]).
pub(crate) struct WindowWatches {
    _text_scale: Option<TextScaleWatch>,
    _power: Option<PowerWatch>,
}

impl WindowWatches {
    /// Logs a line for each watch that Windows refuses.
    pub(crate) fn new(hwnd: isize, errors: &dyn Fn(&str)) -> WindowWatches {
        let text_scale = TextScaleWatch::new(hwnd);
        if text_scale.is_none() {
            errors(super::TEXT_SCALE_LIMIT_LINE);
        }
        let power = PowerWatch::new(hwnd);
        if power.is_none() {
            errors(super::POWER_LIMIT_LINE);
        }
        WindowWatches {
            _text_scale: text_scale,
            _power: power,
        }
    }
}
