//! Starts a backend on a real window and draws into it. GitHub's Windows machine has only software
//! drivers: the Basic Render Driver for Direct3D and SwiftShader for Vulkan.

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
use crate::window::sizing::AskedSizes;
use crate::window::win32::{Window, declare_dpi_awareness};
use crate::window::{Answer, WindowAsk, WindowClient, WindowEvent};

const FRAMES: u64 = 3;

#[derive(Default)]
struct Seen {
    /// The first size the window told.
    size: Option<Viewport>,
    /// A frame drawn in `close`, just before the backend's drop. It fails with `SurfaceLost` if the
    /// window is gone already.
    last_frame: Option<Result<u64, &'static str>>,
}

/// Holds the backend and drops it when the window closes.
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
        // The backend has to go while the window exists.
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
    let on_cpu = Some(false);
    presents_cleared_frames(
        "framebind-vulkan",
        order,
        BackendChoice::Vulkan,
        &lines,
        on_cpu,
    );
}

#[test]
fn direct3d_presents_cleared_frames_in_a_window() {
    let order = StartOrder::new(BackendPreference::Default, None);
    let lines = ["render_backend=Direct3D11"];
    // On the GPU's driver no CPU line, on the Basic Render Driver (GitHub's machine) one: the run
    // prints which.
    let on_cpu = None;
    presents_cleared_frames(
        "framebind-direct3d",
        order,
        BackendChoice::Direct3D11,
        &lines,
        on_cpu,
    );
}

#[test]
fn warp_presents_cleared_frames_and_says_it_draws_on_the_cpu() {
    let order = StartOrder::new(BackendPreference::Default, Some(BackendChoice::Warp));
    let lines = ["render_backend=Warp"];
    let on_cpu = Some(true);
    presents_cleared_frames("framebind-warp", order, BackendChoice::Warp, &lines, on_cpu);
}

/// `order` has to start `choice` and log `expected` (its `render_` lines but the CPU line), and
/// [`RENDER_CPU_LINE`] once when `on_cpu` is `Some(true)`, never when it is `Some(false)`. Then it
/// presents cleared frames until the window closes.
#[expect(
    unsafe_code,
    reason = "the window's surface, for a backend the client drops"
)]
fn presents_cleared_frames(
    title: &str,
    mut order: StartOrder,
    choice: BackendChoice,
    expected: &[&str],
    on_cpu: Option<bool>,
) {
    let _alone = crate::window::one_at_a_time::real_window();
    assert!(declare_dpi_awareness(), "the process has another awareness");
    let waits = Rc::new(Waits::new().unwrap_or_else(|| panic!("no event or no timer")));
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    // The window's thread needs an apartment, as in the real start.
    let _apartment = crate::start::win32::Apartment::enter(&log).expect("an apartment");
    let seen = Rc::new(RefCell::new(Seen::default()));
    let slot = Rc::new(RefCell::new(None));
    let (client_seen, client_slot) = (Rc::clone(&seen), Rc::clone(&slot));
    let window = Window::open(title, AskedSizes::UNASKED, &waits, &log, |_| {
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

    // SAFETY: the client drops the backend in `close`, and the window is destroyed only after that
    // (`WindowState::close`).
    let surface = unsafe { window.window_ref().surface() };
    let config = RendererConfig::new();
    // Collected for the failure message, so a run on a machine without a working driver shows what
    // refused.
    let refusals = RefCell::new(Vec::new());
    let made = order.start(
        |choice| {
            let made = make_backend(choice, &surface, size, &config, &*log);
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

    // Shows in the log of a run on GitHub's machine.
    println!("lines {:?} presented {presented}", lines(&recorded));
    assert_eq!(
        lines(&recorded)
            .into_iter()
            .filter(|line| line.starts_with("render_") && line != RENDER_CPU_LINE)
            .collect::<Vec<_>>(),
        expected
    );
    let cpu_lines = lines(&recorded)
        .iter()
        .filter(|line| *line == RENDER_CPU_LINE)
        .count();
    assert!(cpu_lines <= 1, "{RENDER_CPU_LINE} {cpu_lines} times");
    if let Some(on_cpu) = on_cpu {
        assert_eq!(cpu_lines == 1, on_cpu, "{RENDER_CPU_LINE} logged");
    }
    // A draw skips its present only after a timeout, which warns, or for a window without a size or
    // with a new one.
    assert_eq!(presented, FRAMES, "frames on screen");
    assert!(warnings.is_empty(), "{warnings:?}");
    let last = seen.borrow().last_frame;
    // `SurfaceLost` would mean that the window went before the backend.
    assert!(
        matches!(last, Some(Ok(_))),
        "the last frame before the drop: {last:?}"
    );
    assert_eq!(window.exit_code(), Some(0));
}
