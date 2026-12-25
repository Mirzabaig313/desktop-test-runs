//! The calls to Windows behind the live updates: the notification area's icon, the bar of the
//! taskbar's button, the window both belong to, and the build of this Windows.
//!
//! Every call is made by the thread that asks and is over when it returns: no window, thread or
//! callback of ours stays, and no message is asked for. Any thread may name the app's window, and
//! none of the calls sends that window a message of its own, so none waits for the UI thread.
//! `Shell_NotifyIconW` and the taskbar's object do wait for Explorer.

use std::time::Duration;

use windows::Win32::Foundation::HWND;

use crate::tray_rules::{Bar, Refusal, raises_balloons};
use crate::tray_surface::{NoButton, Notice, Tray, TraySurface, Window};

mod apartment;
mod build;
mod icon;
mod owner;
mod taskbar;

/// The plugin's surface on Windows.
pub(crate) type WindowsSurface = TraySurface<WindowsTray>;

/// This Windows. It holds nothing.
pub(crate) struct WindowsTray;

impl Window {
    fn handle(self) -> HWND {
        HWND(std::ptr::with_exposed_provenance_mut(
            self.0.cast_unsigned(),
        ))
    }

    fn of(handle: HWND) -> Window {
        Window(handle.0.expose_provenance().cast_signed())
    }
}

impl Tray for WindowsTray {
    fn app_window(&self) -> Option<Window> {
        owner::app_window().map(Window::of)
    }

    fn is_ours(&self, window: Window) -> bool {
        owner::is_ours(window.handle())
    }

    /// The program file's name without its ending. The window's title is not used: it can hold
    /// the user's text, and asking for it waits for the UI thread.
    fn app_name(&self) -> Option<String> {
        let program = std::env::current_exe().ok()?;
        Some(program.file_stem()?.to_string_lossy().into_owned())
    }

    fn raises_balloons(&self) -> bool {
        raises_balloons(build::current_build().as_deref())
    }

    fn add_icon(&self, window: Window, name: &str) -> Result<(), Refusal> {
        icon::add(window.handle(), name)
    }

    fn change_icon(&self, window: Window, notice: &Notice<'_>) -> Result<(), Refusal> {
        icon::change(window.handle(), notice)
    }

    fn find_icon(&self, window: Window) -> Result<(), Refusal> {
        icon::find(window.handle())
    }

    fn pause(&self, ms: u32) {
        std::thread::sleep(Duration::from_millis(ms.into()));
    }

    fn delete_icon(&self, window: Window) -> Result<(), Refusal> {
        icon::delete(window.handle())
    }

    fn set_bar(&self, window: Window, bar: Bar) -> Result<(), NoButton> {
        taskbar::set_bar(window.handle(), bar)
    }
}

#[cfg(test)]
mod tests;
