//! The handler's COM object on Windows, with no viewport: its interfaces, its count and its news.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use framebind_host::host::Log;
use framebind_host::testing::recording_log;
use windows::Win32::Foundation::E_NOINTERFACE;
use windows::Win32::Graphics::DirectManipulation::{
    IDirectManipulationContent, IDirectManipulationViewportEventHandler,
};
use windows::core::{IUnknown, Interface};

use super::super::handler::{LIVE_HANDLERS, new_handler, take};
use super::super::{ManipulationNews, Status};

fn handler() -> IDirectManipulationViewportEventHandler {
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    new_handler(&log)
}

#[test]
fn query_interface_answers_no_interface_for_another() {
    let _alone = crate::window::one_at_a_time::real_window();
    let handler = handler();
    let refused = handler.cast::<IDirectManipulationContent>();
    assert_eq!(refused.err().map(|error| error.code()), Some(E_NOINTERFACE));
    assert!(handler.cast::<IUnknown>().is_ok());
}

#[test]
#[expect(
    unsafe_code,
    reason = "the handler's methods called as DirectManipulation calls them"
)]
fn the_handler_keeps_the_newest_status_and_transform() {
    // The count is the process's: no real window makes a handler meanwhile.
    let _alone = crate::window::one_at_a_time::real_window();
    let live = LIVE_HANDLERS.load(Ordering::Relaxed);
    let handler = handler();
    // SAFETY: the handler is live, and no viewport or content is passed: the status method reads
    // neither.
    unsafe {
        let methods = Interface::vtable(&handler);
        let raw = handler.as_raw();
        let ready = windows::Win32::Graphics::DirectManipulation::DIRECTMANIPULATION_STATUS(5);
        let running = windows::Win32::Graphics::DirectManipulation::DIRECTMANIPULATION_STATUS(3);
        let first = (methods.OnViewportStatusChanged)(raw, std::ptr::null_mut(), running, ready);
        let second = (methods.OnViewportStatusChanged)(raw, std::ptr::null_mut(), ready, running);
        assert!(first.is_ok() && second.is_ok());
        let refused = (methods.OnContentUpdated)(raw, std::ptr::null_mut(), std::ptr::null_mut());
        assert!(refused.is_err(), "no content is refused");
    }
    assert_eq!(
        take(&handler),
        ManipulationNews {
            status: Some(Status::Idle),
            transform: None,
        },
        "the newest status"
    );
    assert_eq!(take(&handler), ManipulationNews::default(), "taken");
    drop(handler);
    assert_eq!(
        LIVE_HANDLERS.load(Ordering::Relaxed),
        live,
        "freed at its last release"
    );
}
