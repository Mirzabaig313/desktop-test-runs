//! The start order on a real window: the default order starts Direct3D 11 on the GPU's adapter,
//! and an app that prefers Vulkan starts Vulkan; each draws cleared frames into the window. On
//! GitHub's Windows machine the adapter is the Basic Render Driver, which draws on the CPU, and
//! Vulkan is SwiftShader, a Vulkan driver on the CPU, under the system's Vulkan loader. A build
//! with no Direct3D bytecode fails the Direct3D test (`render_error` names `Unsupported`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use framebind_host::host::Log;
use framebind_host::host::viewport::Viewport;
use framebind_host::testing::{lines, recording_log};
use framebind_host::vsync_arm::NextWake;
use framebind_render::backend::{FramePacket, RenderBackend};
use framebind_render::color::Rgba;
use framebind_render::scene::Scene;

use super::*;
use crate::event_loop::waits::Waits;
use crate::window::win32::{Window, declare_dpi_awareness};
use crate::window::{Answer, WindowAsk, WindowClient, WindowEvent};

/// How many frames the test presents before the window closes.
const FRAMES: u64 = 3;

/// What the client saw, for the test to read after the close.
#[derive(Default)]
struct Seen {
    /// The first size the window told.
    size: Option<Viewport>,
    /// The frame drawn in `close`, just before the backend was dropped: a window already gone
    /// would make it fail with `SurfaceLost`.
    last_frame: Option<Result<u64, &'static str>>,
}

/// A client that holds the backend once the test made it, and drops it when the window closes.
struct Client {
    seen: Rc<RefCell<Seen>>,
    backend: Rc<RefCell<Option<Box<dyn RenderBackend>>>>,
}

impl WindowClient for Client {
    fn event(&mut self, event: WindowEvent, _now_ns: i64) -> Answer {
        if let WindowEvent::Sized(viewport) = event {
            self.seen.borrow_mut().size.get_or_insert(viewport);
        }
        let ask = match event {
            WindowEvent::CloseAsked => WindowAsk::Close,
            _ => WindowAsk::Nothing,
        };
        Answer::new(NextWake::Nothing, ask)
    }

    fn close(self: Box<Self>) -> i32 {
        // The duty of `Win32Surface::new`: the backend goes while the window is still there.
        let backend = self.backend.borrow_mut().take();
        if let Some(mut backend) = backend {
            let drawn = backend
                .draw(cleared())
                .map_err(|error| Refusal::Render(error).kind());
            self.seen.borrow_mut().last_frame = Some(drawn.map(|_| backend.presented_frames()));
            drop(backend);
        }
        0
    }
}

fn cleared() -> FramePacket {
    FramePacket::new(Scene::default(), Vec::new(), Rgba(32, 96, 160, 255))
}

#[test]
fn vulkan_presents_cleared_frames_in_a_window() {
    let order = StartOrder::new(BackendPreference::Vulkan, None);
    let lines = ["render_backend=Vulkan"];
    presents_cleared_frames("framebind-vulkan", order, BackendChoice::Vulkan, &lines);
}

#[test]
fn direct3d_presents_cleared_frames_in_a_window() {
    let order = StartOrder::new(BackendPreference::Default, None);
    let lines = ["render_backend=Direct3D11"];
    presents_cleared_frames(
        "framebind-direct3d",
        order,
        BackendChoice::Direct3D11,
        &lines,
    );
}

/// Opens a window titled `title`, starts a backend for it with `order`, which must start `choice`
/// and log `expected` (its `render_` lines), and presents cleared frames until the window closes.
#[expect(
    unsafe_code,
    reason = "the window's surface, for a backend the client drops"
)]
fn presents_cleared_frames(
    title: &str,
    mut order: StartOrder,
    choice: BackendChoice,
    expected: &[&str],
) {
    let _alone = crate::window::one_at_a_time::real_window();
    assert!(declare_dpi_awareness(), "the process has another awareness");
    let waits = Rc::new(Waits::new().unwrap_or_else(|| panic!("no event or no timer")));
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    // As the start does: the window's thread is a single-threaded apartment (COM and WinRT).
    let _apartment = crate::start::win32::Apartment::enter(&log).expect("an apartment");
    let seen = Rc::new(RefCell::new(Seen::default()));
    let slot = Rc::new(RefCell::new(None));
    let (client_seen, client_slot) = (Rc::clone(&seen), Rc::clone(&slot));
    let window = Window::open(title, &waits, &log, |_| {
        Box::new(Client {
            seen: client_seen,
            backend: client_slot,
        })
    });
    let window = window.unwrap_or_else(|failure| panic!("no window: {failure:?}"));
    window.start();
    let size = seen.borrow().size.unwrap_or_else(|| panic!("no size"));
    let size = Size {
        w: size.width_px,
        h: size.height_px,
    };

    // SAFETY: the backend made with it goes into the client, which drops it in `close`, and the
    // window is destroyed only after `close` returned (`WindowState::close`).
    let surface = unsafe { window.window_ref().surface() };
    let config = RendererConfig::new();
    // Each refusal's full error goes into the failure message only (never into a line), so a run on
    // a machine without a working driver says which part refused.
    let refusals = RefCell::new(Vec::new());
    let made = order.start(
        |choice| {
            let made = make_backend(choice, &surface, size, &config);
            if let Err(refusal) = &made {
                refusals
                    .borrow_mut()
                    .push(format!("{choice:?}: {refusal:?}"));
            }
            made
        },
        &*log,
    );
    let started = made.unwrap_or_else(|refusal| {
        panic!(
            "no backend: {}; refusals {:?}; lines {:?}",
            refusal.kind(),
            refusals.borrow(),
            lines(&recorded)
        )
    });
    assert_eq!(started.choice, choice);
    let mut backend = started.backend;
    for _ in 0..FRAMES {
        let drawn = backend.draw(cleared());
        assert!(drawn.is_ok(), "{:?}", drawn.map(|_| ()));
    }
    let presented = backend.presented_frames();
    let warnings = backend.take_warnings();
    *slot.borrow_mut() = Some(backend);
    window.close();

    // What a run on GitHub's machine shows: the order's lines and the frames on screen.
    println!("lines {:?} presented {presented}", lines(&recorded));
    assert_eq!(
        lines(&recorded)
            .into_iter()
            .filter(|line| line.starts_with("render_"))
            .collect::<Vec<_>>(),
        expected
    );
    // Every frame is presented. A draw skips its present only on a fence or acquire timeout,
    // which warns (no warning is allowed below), or for a window of no size or a new one, which
    // this window never has.
    assert_eq!(presented, FRAMES, "frames on screen");
    assert!(warnings.is_empty(), "{warnings:?}");
    let last = seen.borrow().last_frame;
    // `SurfaceLost` here would mean the window went before the backend.
    assert!(
        matches!(last, Some(Ok(_))),
        "the last frame before the drop: {last:?}"
    );
    assert_eq!(window.exit_code(), Some(0));
}
