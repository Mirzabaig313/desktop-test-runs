//! The settings' readings on Windows (`super::Readings`): the registry's theme and
//! transparency (`RegGetValueW`), `SystemParametersInfoW` for high contrast and the client
//! area's animations, `UISettings.TextScaleFactor` (WinRT, on the UI thread's apartment) and
//! `GetSystemPowerStatus`. Each read that fails gives `None`, which keeps that setting's default.
//!
//! The text size has no `WM_SETTINGCHANGE` of its own: [`TextScaleWatch`] registers for
//! `UISettings.TextScaleFactorChanged`, whose handler runs on a thread of WinRT's pool. The
//! handler touches nothing of the window's state: it posts [`super::WM_TEXT_SCALE`], which
//! carries nothing, to the window, and the window reads every setting again on its own thread.

use std::ffi::c_void;
use std::mem::size_of;

use framebind_host::boundary::guard_callback;
use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::UISettings;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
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

/// The registry key of the theme's two values.
const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

/// The entry name of a panic in the text size's handler: `panic=text_scale_changed`.
const TEXT_SCALE_ENTRY: &str = "text_scale_changed";

/// `HIGHCONTRASTW` (`winuser.h`), laid out here: the crate's bindings have it only with the
/// accessibility feature. The scheme's name is not read.
#[repr(C)]
struct HighContrast {
    size: u32,
    flags: u32,
    default_scheme: *mut u16,
}

/// What the system says now.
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

/// A `DWORD` of [`PERSONALIZE`] under the user's hive; `None` when it is missing or not a
/// `DWORD` (`RRF_RT_REG_DWORD` refuses any other type).
fn registry_dword(name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the key and the names are constants; the value and its size outlive the call,
    // which writes at most `size` bytes, the size of the one `DWORD` it accepts.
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

/// `UISettings.TextScaleFactor`; `None` where WinRT has no `UISettings` or refuses.
fn text_scale() -> Option<f64> {
    ui_settings()?.TextScaleFactor().ok()
}

/// A `UISettings`, on the calling thread's apartment. Not `UISettings::new`: where Windows says
/// that it has no such class, that goes on to load `Windows.UI.dll` and two names like it from the
/// folder of the program among others, where a downloaded file can wait (`windows-core` 0.62.2,
/// `imp/factory_cache.rs`).
fn ui_settings() -> Option<UISettings> {
    let class = HSTRING::from(UISettings::NAME);
    // SAFETY: the name outlives the call, and the interface asked for is the type's own.
    let factory: IActivationFactory = unsafe { RoGetActivationFactory(&class) }.ok()?;
    // SAFETY: the factory is live; the call takes nothing and hands over one reference.
    let made = unsafe { factory.ActivateInstance() }.ok()?;
    made.cast().ok()
}

fn system_status_flag() -> Option<u8> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the record outlives the call, which writes only it.
    unsafe { GetSystemPowerStatus(&raw mut status) }
        .ok()
        .map(|()| status.SystemStatusFlag)
}

/// The registration of the text size's event for one window, revoked on its drop.
pub(crate) struct TextScaleWatch {
    settings: UISettings,
    token: i64,
}

impl TextScaleWatch {
    /// Has WinRT post [`WM_TEXT_SCALE`] to the window `hwnd` (a number: the handler holds no
    /// handle) at each change of the text size; `None` where `UISettings` or its event is
    /// refused, and the text size is then read at start and on `WM_SETTINGCHANGE` only.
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

/// Posts [`WM_TEXT_SCALE`] from any thread; a window that is gone refuses it.
pub(crate) fn post_text_scale(hwnd: isize) {
    let hwnd = HWND(std::ptr::with_exposed_provenance_mut(hwnd.cast_unsigned()));
    // SAFETY: the message carries nothing; `PostMessageW` takes any thread and refuses a
    // handle that names no window.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_TEXT_SCALE, WPARAM(0), LPARAM(0)) };
}

fn high_contrast_flags() -> Option<u32> {
    let mut record = HighContrast {
        size: size_of::<HighContrast>() as u32,
        flags: 0,
        default_scheme: std::ptr::null_mut(),
    };
    // SAFETY: the record is `HIGHCONTRASTW`'s layout, carries its own size in the first field
    // and in `uiparam`, and outlives the call. Windows writes the flags and a pointer to its
    // own text, which is never followed.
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

/// `GUID_POWER_SAVING_STATUS` (`winnt.h`): the energy saver on or off. Written here, since the
/// bindings have it only with `Win32_System_SystemServices`.
static GUID_POWER_SAVING_STATUS: GUID = GUID::from_u128(0xe00958c0_c213_4ace_ac77_fecced2eeea5);

/// The energy saver's notification for one window: Windows sends it `WM_POWERBROADCAST` with
/// `PBT_POWERSETTINGCHANGE` at each change, on the window's own thread. Unregistered on its drop.
pub(crate) struct PowerWatch(HPOWERNOTIFY);

impl PowerWatch {
    /// Registers the window `hwnd` (a number); `None` when Windows refuses.
    pub(crate) fn new(hwnd: isize) -> Option<PowerWatch> {
        let recipient = HANDLE(std::ptr::with_exposed_provenance_mut(hwnd.cast_unsigned()));
        // SAFETY: the window is this thread's and not destroyed (the caller's); the GUID is a
        // constant that outlives the call.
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
        // SAFETY: the handle is the one registration `new` made, unregistered once.
        let _ = unsafe { UnregisterPowerSettingNotification(self.0) };
    }
}

/// The watches that post to one window, ended together before it is destroyed
/// (`super::end_watches_then`).
pub(crate) struct WindowWatches {
    _text_scale: Option<TextScaleWatch>,
    _power: Option<PowerWatch>,
}

impl WindowWatches {
    /// Both watches for the window `hwnd`; each refusal writes its line on `errors`.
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
