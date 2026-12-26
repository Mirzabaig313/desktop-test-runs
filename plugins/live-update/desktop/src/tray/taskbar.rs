//! The bar of the taskbar's button (`ITaskbarList3`).

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{ITaskbarList3, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TaskbarList};
use windows::core::Error;

use super::apartment::Apartment;
use crate::tray_rules::Bar;
use crate::tray_surface::NoButton;

/// Shows `bar` on the button of `window`. The object is made for this one call and released before
/// its apartment is left.
///
/// # Errors
///
/// Any failure: there is no button, or not yet.
pub(super) fn set_bar(window: HWND, bar: Bar) -> Result<(), NoButton> {
    // The first value here, so every COM object below is released before it ends.
    let _apartment = Apartment::enter()?;
    // The error can hold a COM object too, and goes here.
    draw(window, bar).map_err(|_| NoButton)
}

fn draw(window: HWND, bar: Bar) -> Result<(), Error> {
    // SAFETY: the thread is in an apartment (`set_bar`), there is no outer object, and the class
    // makes the interface asked for.
    let list: ITaskbarList3 =
        unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: the object is this thread's own. `HrInit` comes before every other method, as its
    // page asks. The methods take any window, and fail for one with no button.
    unsafe {
        list.HrInit()?;
        match bar {
            Bar::None => list.SetProgressState(window, TBPF_NOPROGRESS),
            Bar::Indeterminate => list.SetProgressState(window, TBPF_INDETERMINATE),
            // Its page: the call takes the button out of the indeterminate state.
            Bar::At { value, max } => list.SetProgressValue(window, value, max),
        }
    }
}
