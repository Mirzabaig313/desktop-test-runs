//! The surface under the plugin's engine, run as a host runs a half.

use framebind_core::plugin::Writer;
use framebind_plugin_live_update::platform::{ACCESS, END, LiveUpdateEngine, SHOW};
use framebind_test::plugin::half::HalfDriver;

use super::*;

fn driver(tray: &FakeTray) -> HalfDriver {
    let surface = TraySurface::new(tray.clone());
    HalfDriver::new(Arc::new(LiveUpdateEngine::new(surface)))
}

/// A show of live update `id`: a title, the text "Text", progress 40 of 100, `Shown`.
fn show(id: u32, title: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id).str(title).some().str("Text").none();
    w.u8(2).u32(40).u32(100).none().u8(2).u32(120_000);
    w.finish()
}

#[test]
fn a_show_and_its_end_run_on_the_wire() {
    let tray = FakeTray::new();
    let driver = driver(&tray);
    let shown = driver.call(SHOW, show(1, "Upload"));
    driver.wait_for_calls();
    assert_eq!(tray.balloons(), ["App"]);
    assert_eq!(tray.desktop().bar, at(40));
    let end = driver.call(END, 1_u32.to_le_bytes().to_vec());
    assert_eq!(end.answer(), Ok(Vec::new()));
    assert_nothing_on_screen(&tray);
    // Shown, and promotion unsupported.
    assert_eq!(shown.answer(), Ok(vec![0, 3]));
    let access = driver.call(ACCESS, Vec::new()).answer();
    assert_eq!(access, Ok(vec![1, 2, 0, 0, 0, 0]));
}

#[test]
fn a_close_removes_what_is_on_screen() {
    let tray = FakeTray::new();
    let driver = driver(&tray);
    let _shown = driver.call(SHOW, show(1, "Upload"));
    driver.wait_for_calls();
    assert_eq!(tray.tip().as_deref(), Some("Upload"));
    driver.close();
    driver.wait_for_hooks();
    assert_nothing_on_screen(&tray);
}

/// The shell answers nothing; the close comes back all the same, and what the stuck show then
/// does is taken back.
#[test]
fn a_close_returns_while_the_shell_blocks() {
    let tray = FakeTray::new();
    let driver = driver(&tray);
    let (entered, open) = park(&tray, "add");
    let _shown = driver.call(SHOW, show(1, "Upload"));
    entered.recv_timeout(LONG).expect("the icon is asked for");
    driver.close();
    driver.wait_for_hooks();
    open.send(()).expect("the shell still blocks");
    driver.wait_for_calls();
    assert_nothing_on_screen(&tray);
}
